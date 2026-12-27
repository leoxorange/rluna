//! LIR optimization passes.
//!
//! An optimization pass rewrites the IR into an equivalent but cheaper form.
//! Passes run on LIR rather than on machine code because the IR is simple
//! and target-independent: one pass here speeds up every backend.
//!
//! Lowering is written to be simple, not efficient, and leaves leftovers
//! (constants it ended up not using, loads whose result is ignored).
//! Cleaning up afterwards is the usual compiler strategy: it is much easier
//! than making every lowering rule produce perfect code.

use std::collections::{HashMap, HashSet};

use super::*;

pub fn optimize_module(m: &mut Module) {
    super::loops::bounds(m);
    // A constructor wrapper (e.g. vec) often sits inside a second
    // arithmetic helper. Expose both layers before analyzing escapes.
    inline_leaves(m);
    inline_leaves(m);
    super::local::promote(m);
    super::loops::optimize(m);
    for f in &mut m.funcs {
        dead_code_elimination(f);
    }
}

/// Find scalar products consumed by a sum within the same block.
/// Only called for opted-in programs, never for runtime formatting code.
/// DCE removes the original multiplication if it has no other uses.
pub fn contract_products(m: &mut Module) {
    for f in &mut m.funcs {
        for block in &mut f.blocks {
            let mut products = HashMap::new();
            for i in &mut block.insts {
                match i.op {
                    Op::FBin(FBinOp::Mul, a, b) => {
                        products.insert(i.result.unwrap(), (a, b));
                    }
                    Op::FBin(FBinOp::Add, a, b) => {
                        for (product, addend) in [(a, b), (b, a)] {
                            if let Some(&(x, y)) = products.get(&product) {
                                i.op = Op::FMadd(x, y, addend);
                                break;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        dead_code_elimination(f);
    }
}

/// Inline small, straight-line value producers in generated Luna code.
/// Each invocation uses a snapshot. Only a later pass can expand new calls.
/// Reuse the call's result id so even uses in successor blocks stay valid.
fn inline_leaves(m: &mut Module) {
    let leaves: HashMap<_, _> = m
        .funcs
        .iter()
        .filter(|f| {
            let [b] = f.blocks.as_slice() else {
                return false;
            };
            let Some(Terminator::Ret(Some(v))) = b.term else {
                return false;
            };
            b.insts.len() <= 32
                && b.insts.iter().any(|i| i.result == Some(v))
                && b.insts.iter().all(|i| match &i.op {
                    Op::Call(name, _) => name == "rt.alloc" && i.result == Some(v),
                    Op::Store(_, p, _, _) => *p == v,
                    Op::Alloca(_) | Op::Kernel(_) | Op::FMap(_) | Op::CallPtr(..) => false,
                    _ => true,
                })
        })
        .map(|f| (f.name.clone(), f.clone()))
        .collect();
    for f in &mut m.funcs {
        let mut budget = 256usize;
        for block in &mut f.blocks {
            let mut out = Vec::with_capacity(block.insts.len());
            for inst in std::mem::take(&mut block.insts) {
                let Op::Call(name, args) = &inst.op else {
                    out.push(inst);
                    continue;
                };
                let Some(leaf) = leaves
                    .get(name)
                    .filter(|b| b.blocks[0].insts.len() <= budget)
                else {
                    out.push(inst);
                    continue;
                };
                let b = &leaf.blocks[0];
                budget -= b.insts.len();
                let mut ids: HashMap<Value, Value> =
                    b.params.iter().copied().zip(args.iter().copied()).collect();
                let Some(Terminator::Ret(Some(ret))) = b.term else {
                    unreachable!()
                };
                for i in &b.insts {
                    let mut op = i.op.clone();
                    super::local::map_op(&mut op, |v| ids[&v]);
                    let result = i.result.map(|orig| {
                        let id = if orig == ret {
                            inst.result.unwrap()
                        } else {
                            let id = Value(f.values.len() as u32);
                            f.values.push(ValueInfo {
                                ty: leaf.value_ty(orig),
                                name: None,
                            });
                            id
                        };
                        ids.insert(orig, id);
                        id
                    });
                    out.push(Inst { result, op });
                }
            }
            block.insts = out;
        }
    }
}

pub(crate) fn operands(op: &Op) -> Vec<Value> {
    match op {
        Op::Iconst(_) | Op::Fconst(_) | Op::Alloca(_) | Op::Addr(_) => vec![],
        Op::IBin(_, a, b) | Op::FBin(_, a, b) | Op::Icmp(_, a, b) | Op::Fcmp(_, a, b) => {
            vec![*a, *b]
        }
        Op::FloorInt(a)
        | Op::FSqrt(a)
        | Op::Sitofp(a)
        | Op::Fptosi(a)
        | Op::Bitcast(a)
        | Op::Load(_, a, _) => {
            vec![*a]
        }
        Op::FMadd(a, b, c) => vec![*a, *b, *c],
        Op::Kernel(k) => [k.dst, k.src, k.len]
            .into_iter()
            .chain(k.ops.iter().filter_map(|op| match op {
                Lane::Scalar(v) => Some(*v),
                _ => None,
            }))
            .collect(),
        Op::FMap(m) => [m.dst, m.src, m.len, m.rhs]
            .into_iter()
            .chain(m.bias)
            .collect(),
        Op::Store(_, p, _, v) => vec![*p, *v],
        Op::Call(_, args) => args.clone(),
        Op::CallPtr(p, args) => std::iter::once(*p).chain(args.iter().copied()).collect(),
    }
}

fn constant_comparison(cond: ICond, a: i64, b: i64) -> i64 {
    let (ua, ub) = (a as u64, b as u64);
    i64::from(match cond {
        ICond::Eq => a == b,
        ICond::Ne => a != b,
        ICond::Slt => a < b,
        ICond::Sle => a <= b,
        ICond::Sgt => a > b,
        ICond::Sge => a >= b,
        ICond::Ult => ua < ub,
        ICond::Ule => ua <= ub,
        ICond::Ugt => ua > ub,
        ICond::Uge => ua >= ub,
    })
}

/// Once the runtime is linked, even platform queries can be constant.
/// Only propagate calls whose entire body returns a literal. Calls with
/// side effects and indirect calls must survive even if their result is dead.
pub fn simplify_branches(m: &mut Module) {
    let mut literals = HashMap::new();
    for f in &m.funcs {
        if let [b] = f.blocks.as_slice()
            && let [
                Inst {
                    result,
                    op: Op::Iconst(n),
                },
            ] = b.insts.as_slice()
            && b.term == Some(Terminator::Ret(*result))
            && result.is_some()
        {
            literals.insert(f.name.clone(), *n);
        }
    }
    for f in &mut m.funcs {
        let mut constants = vec![None; f.values.len()];
        for inst in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let Op::Call(name, _) = &inst.op
                && let Some(&n) = literals.get(name)
            {
                inst.op = Op::Iconst(n);
            }
            if let (Some(id), Op::Iconst(n)) = (inst.result, &inst.op) {
                constants[id.0 as usize] = Some(*n);
            }
        }
        // Luna lowers "if" to a check against true. Blocks need not be
        // stored in dominance order, so repeat for dependent comparisons.
        loop {
            let mut changed = false;
            for inst in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
                if let Op::Icmp(cond, a, b) = inst.op
                    && let (Some(x), Some(y)) = (constants[a.0 as usize], constants[b.0 as usize])
                {
                    let n = constant_comparison(cond, x, y);
                    inst.op = Op::Iconst(n);
                    constants[inst.result.unwrap().0 as usize] = Some(n);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // A block that cannot execute must not keep its callees alive.
        let mut live = vec![false; f.blocks.len()];
        let mut pending = vec![BlockId(0)];
        while let Some(BlockId(id)) = pending.pop() {
            let i = id as usize;
            if std::mem::replace(&mut live[i], true) {
                continue;
            }
            let term = &mut f.blocks[i].term;
            match term {
                Some(Terminator::Br(c, yes, a, no, b)) => {
                    if let Some(n) = constants[c.0 as usize] {
                        let (target, args) = if n == 0 { (*no, b) } else { (*yes, a) };
                        pending.push(target);
                        *term = Some(Terminator::Jmp(target, std::mem::take(args)));
                    } else {
                        pending.extend([*yes, *no]);
                    }
                }
                Some(Terminator::Jmp(to, _)) => pending.push(*to),
                _ => {}
            }
        }
        if live.contains(&false) {
            let mut remap = vec![BlockId(0); live.len()];
            for (old, block) in std::mem::take(&mut f.blocks).into_iter().enumerate() {
                if live[old] {
                    remap[old] = BlockId(f.blocks.len() as u32);
                    f.blocks.push(block);
                }
            }
            for b in &mut f.blocks {
                match &mut b.term {
                    Some(Terminator::Jmp(t, _)) => *t = remap[t.0 as usize],
                    Some(Terminator::Br(_, t, _, e, _)) => {
                        *t = remap[t.0 as usize];
                        *e = remap[e.0 as usize];
                    }
                    _ => {}
                }
            }
        }
        // Also discard unused address-takes before tracing function pointers.
        dead_code_elimination(f);
    }
}

/// Remove functions, data and imports that cannot be reached from `root`.
///
/// Every program is compiled together with the whole runtime, but `hello`
/// never prints a float, so `rt.print_float` and everything only it uses
/// would be dead weight in the executable. This pass walks the "uses" graph
/// from the entry point: a function uses what it calls (`call @f`) and what
/// it takes the address of (`addr @s`). Whatever the walk never reaches is
/// dropped. Linkers do the same at the end of a build (`ld -dead_strip`,
/// `--gc-sections`); bundlers for JavaScript call it "tree shaking".
///
/// It must run on the complete module (program + runtime): only then is
/// every possible caller known.
pub fn remove_unreachable(m: &mut Module, root: &str) {
    retain_roots(m, &[root]);
}

pub fn retain_roots(m: &mut Module, roots: &[&str]) {
    let reached = reachable_symbols(m, roots);
    m.funcs.retain(|f| reached.contains(&f.name));
    m.data.retain(|d| reached.contains(&d.name));
    m.externs.retain(|e| reached.contains(&e.name));
}

pub(crate) fn reachable_symbols(m: &Module, roots: &[&str]) -> HashSet<String> {
    let funcs: HashMap<&str, &Function> = m.funcs.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut reached: HashSet<String> = roots.iter().map(|s| s.to_string()).collect();
    let mut work = roots.to_vec();
    while let Some(name) = work.pop() {
        let Some(f) = funcs.get(name) else {
            continue; // data or an import: nothing further to follow
        };
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            let used = match &inst.op {
                Op::Call(callee, _) => callee,
                Op::Addr(symbol) => symbol,
                _ => continue,
            };
            if reached.insert(used.clone()) {
                work.push(used);
            }
        }
    }
    reached
}

/// Does the instruction do something besides computing its result? Such an
/// instruction must stay even if its result is unused: deleting a
/// `call @rt.print_int` because it returns nothing would delete the output.
/// Calls are conservatively assumed to have effects, since the pass does
/// not look inside the callee.
fn has_side_effects(op: &Op) -> bool {
    matches!(
        op,
        Op::Store(..) | Op::Call(..) | Op::CallPtr(..) | Op::FMap(_) | Op::Kernel(_)
    )
}

/// Remove instructions without side effects whose results are never used.
///
/// SSA makes this easy: a value has one definition, so "never used" just
/// means "never appears as an operand". Removing an instruction can make
/// *its* operands unused (in `%a = iconst 1; %b = iadd %a, %a` with `%b`
/// unused, `%a` becomes dead only after `%b` is gone), so the pass repeats
/// until nothing changes: another fixpoint.
pub fn dead_code_elimination(f: &mut Function) {
    loop {
        let mut used: HashSet<Value> = HashSet::new();
        for b in &f.blocks {
            for i in &b.insts {
                used.extend(operands(&i.op));
            }
            match &b.term {
                Some(Terminator::Jmp(_, args)) => used.extend(args),
                Some(Terminator::Br(c, _, a, _, e)) => {
                    used.insert(*c);
                    used.extend(a);
                    used.extend(e);
                }
                Some(Terminator::Ret(Some(v))) => {
                    used.insert(*v);
                }
                _ => {}
            }
        }
        let mut removed = false;
        for b in &mut f.blocks {
            b.insts.retain(|i| {
                let dead = !has_side_effects(&i.op) && i.result.is_some_and(|r| !used.contains(&r));
                removed |= dead;
                !dead
            });
        }
        if !removed {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lir::parse::parse_module;

    #[test]
    fn dead_branch_and_unused_pointer_do_not_retain_callees() {
        let mut m = parse_module(
            r#"
extern @lib.unused()
extern @lib.handler()
func @enabled() -> i64 {
entry:
  %off = iconst 0
  ret %off
}
func @root() {
entry:
  %unused = addr @lib.unused
  %test = call i64 @enabled()
  %cb = addr @callback
  br %test, dead, live(%cb)
dead:
  call void @lib.unused()
  ret
live(%fn: i64):
  callptr void %fn()
  ret
}
func @callback() {
entry:
  call void @lib.handler()
  ret
}
"#,
        )
        .unwrap();
        super::super::verify::verify_module(&m).unwrap();
        simplify_branches(&mut m);
        remove_unreachable(&mut m, "root");
        super::super::verify::verify_module(&m).unwrap();
        assert_eq!(m.funcs.len(), 2);
        assert_eq!(m.funcs[0].blocks.len(), 2);
        assert_eq!(m.funcs[1].name, "callback");
        assert_eq!(m.externs.len(), 1);
        assert_eq!(m.externs[0].name, "lib.handler");
    }

    #[test]
    fn removes_what_the_root_cannot_reach() {
        let mut m = parse_module(
            r#"extern @lib.used(i64)
extern @lib.unused(i64)
data @kept = { i64 1 }
data @dropped = { i64 2 }

func @root() {
entry:
  call void @a()
  ret
}

func @a() {
entry:
  %p = addr @kept
  call void @lib.used(%p)
  ret
}

func @b() {
entry:
  %p = addr @dropped
  call void @lib.unused(%p)
  call void @a()
  ret
}
"#,
        )
        .unwrap();
        remove_unreachable(&mut m, "root");
        let names = |v: Vec<&String>| v.into_iter().cloned().collect::<Vec<_>>();
        assert_eq!(
            names(m.funcs.iter().map(|f| &f.name).collect()),
            ["root", "a"]
        );
        assert_eq!(names(m.data.iter().map(|d| &d.name).collect()), ["kept"]);
        assert_eq!(
            names(m.externs.iter().map(|e| &e.name).collect()),
            ["lib.used"]
        );
    }
}
