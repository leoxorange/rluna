//! Pattern matching only on generated Luna control flow, before backend
//! lowering. Reject mismatches rather than relying on the callee's spelling.
use super::*;
use std::collections::{HashMap, HashSet};

/// Recognize the two arms of an integer min/max, including the comparisons
/// against true and false introduced by the pattern matcher.
pub fn bounds(m: &mut Module) {
    for f in &mut m.funcs {
        let [entry, end, yes, next, no, fail] = f.blocks.as_slice() else {
            continue;
        };
        let [a, b] = entry.params.as_slice() else {
            continue;
        };
        let [cmp, one, test] = entry.insts.as_slice() else {
            continue;
        };
        let [zero, other] = next.insts.as_slice() else {
            continue;
        };
        let Op::Icmp(ICond::Slt, x, y) = cmp.op else {
            continue;
        };
        let Some(flag) = cmp.result else { continue };
        let [ret] = end.params.as_slice() else {
            continue;
        };
        if !(one.op == Op::Iconst(1)
            && zero.op == Op::Iconst(0)
            && test.op == Op::Icmp(ICond::Eq, flag, one.result.unwrap())
            && other.op == Op::Icmp(ICond::Eq, flag, zero.result.unwrap())
            && entry.term
                == Some(Terminator::Br(
                    test.result.unwrap(),
                    BlockId(2),
                    vec![],
                    BlockId(3),
                    vec![],
                ))
            && next.term
                == Some(Terminator::Br(
                    other.result.unwrap(),
                    BlockId(4),
                    vec![],
                    BlockId(5),
                    vec![],
                ))
            && yes.term == Some(Terminator::Jmp(BlockId(1), vec![*b]))
            && no.term == Some(Terminator::Jmp(BlockId(1), vec![*a]))
            && end.term == Some(Terminator::Ret(Some(*ret)))
            && fail.term == Some(Terminator::Unreachable)
            && [end, yes, no, fail].iter().all(|b| b.insts.is_empty()))
        {
            continue;
        }
        let op = if (x, y) == (*a, *b) {
            IBinOp::SMax
        } else if (x, y) == (*b, *a) {
            IBinOp::SMin
        } else {
            continue;
        };
        let mut builder = FunctionBuilder::new(&f.name, &f.params, f.ret);
        builder.func.comment = f.comment.clone();
        let v = builder.ibin(op, builder.param(0), builder.param(1));
        builder.ret(Some(v));
        *f = builder.finish();
    }
}

/// A primitive array access has no clone or conversion on the success path.
fn primitive_at(f: &Function) -> Option<MemTy> {
    let [entry, hit, miss] = f.blocks.as_slice() else {
        return None;
    };
    let [array, index] = entry.params.as_slice() else {
        return None;
    };
    let [length, check] = entry.insts.as_slice() else {
        return None;
    };
    let [three, shift, ptr, load] = hit.insts.as_slice() else {
        return None;
    };
    let Op::Load(t, p, 8) = load.op else {
        return None;
    };
    if length.op == Op::Load(MemTy::I64, *array, 0)
        && check.op == Op::Icmp(ICond::Ult, *index, length.result?)
        && entry.term
            == Some(Terminator::Br(
                check.result?,
                BlockId(1),
                vec![],
                BlockId(2),
                vec![],
            ))
        && three.op == Op::Iconst(3)
        && shift.op == Op::IBin(IBinOp::Shl, *index, three.result?)
        && ptr.op == Op::IBin(IBinOp::Add, *array, shift.result?)
        && p == ptr.result?
        && hit.term == Some(Terminator::Ret(load.result))
        && matches!(miss.insts.as_slice(),[Inst{op:Op::Call(n,_),..}] if n=="rt.index_error")
    {
        Some(t)
    } else {
        None
    }
}

fn fresh(values: &mut Vec<ValueInfo>, ty: Type) -> Value {
    let v = Value(values.len() as u32);
    values.push(ValueInfo { ty, name: None });
    v
}

pub fn optimize(m: &mut Module) {
    let at: HashMap<_, _> = m
        .funcs
        .iter()
        .filter_map(|f| Some((f.name.clone(), primitive_at(f)?)))
        .collect();
    for f in &mut m.funcs {
        // Unreachable filter continuations must not count as loop backedges.
        clear_dead_blocks(f);
        let mut defs: HashMap<_, _> = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(|i| Some((i.result?, i.op.clone())))
            .collect();
        let mut edges = vec![vec![]; f.blocks.len()];
        for (bi, b) in f.blocks.iter().enumerate() {
            let mut edge =
                |id: BlockId, args: &Vec<Value>| edges[id.0 as usize].push((bi, args.clone()));
            match b.term.as_ref().unwrap() {
                Terminator::Jmp(to, args) => edge(*to, args),
                Terminator::Br(_, a, x, b, y) => {
                    edge(*a, x);
                    edge(*b, y);
                }
                _ => {}
            }
        }
        let mut columns = Vec::new();
        for h in 0..f.blocks.len() {
            let head = &f.blocks[h];
            let Some(Terminator::Br(cond, body, _, _, _)) = head.term else {
                continue;
            };
            let Some(&Op::Icmp(ICond::Slt, idx, len)) = defs.get(&cond) else {
                continue;
            };
            let body = body.0 as usize;
            if head.params.first() != Some(&idx) || edges[body].len() != 1 || body == h {
                continue;
            }
            let mut pre = None;
            let counted = edges[h].iter().all(|(p, args)| {
                let Some(start) = args.first() else {
                    return false;
                };
                match defs.get(start) {
                    Some(Op::Iconst(0)) if pre.is_none() => {
                        pre = Some(*p);
                        true
                    }
                    Some(Op::IBin(IBinOp::Add, v, one)) => {
                        *v == idx && defs.get(one) == Some(&Op::Iconst(1))
                    }
                    _ => false,
                }
            });
            let Some(pre) = pre else { continue };
            if !counted
                || pre == body
                || pre == h
                || !matches!(f.blocks[pre].term, Some(Terminator::Jmp(..)))
            {
                continue;
            }
            if let Some(&Op::Load(MemTy::I64, array, 0)) = defs.get(&len) {
                // The header proves 0 <= idx < len for this exact SSA array.
                let mut out = vec![];
                for mut i in std::mem::take(&mut f.blocks[body].insts) {
                    if let Op::Call(n, args) = &i.op
                        && let Some(&t) = at.get(n)
                        && args == &[array, idx]
                    {
                        let mut emit = |op| {
                            let v = fresh(&mut f.values, Type::I64);
                            out.push(Inst {
                                op,
                                result: Some(v),
                            });
                            v
                        };
                        let three = emit(Op::Iconst(3));
                        defs.insert(three, Op::Iconst(3));
                        let offset = emit(Op::IBin(IBinOp::Shl, idx, three));
                        let ptr = emit(Op::IBin(IBinOp::Add, array, offset));
                        i.op = Op::Load(t, ptr, 8);
                    }
                    out.push(i);
                }
                f.blocks[body].insts = out;
            }
            // LICM on a single-block body. Only pure, non-trapping arithmetic
            // whose inputs dominate the preheader may run for a zero-trip loop.
            if !matches!(f.blocks[body].term,Some(Terminator::Jmp(id,_)) if id.0 as usize==h) {
                continue;
            }
            let mut varying: HashSet<Value> = f.blocks[h]
                .params
                .iter()
                .copied()
                .chain(f.blocks[h].insts.iter().filter_map(|i| i.result))
                .collect();
            let mut hoist = vec![];
            f.blocks[body].insts.retain(|i| {
                if matches!(
                    i.op,
                    Op::Iconst(_)
                        | Op::Fconst(_)
                        | Op::Sitofp(_)
                        | Op::FBin(..)
                        | Op::IBin(IBinOp::Add | IBinOp::Mul | IBinOp::Sub, ..)
                ) && opt::operands(&i.op).iter().all(|v| !varying.contains(v))
                {
                    hoist.push(i.clone());
                    return false;
                }
                varying.extend(i.result);
                true
            });
            f.blocks[pre].insts.extend(hoist);
            if let Some((kernel, end)) = vector_loop(f, pre, h, body, len, &defs) {
                f.blocks[pre].insts.push(Inst {
                    result: None,
                    op: Op::Kernel(kernel),
                });
                f.blocks[pre].term = Some(Terminator::Jmp(end, vec![]));
            } else if edges[h].len() == 2
                && let Some(column) = column_loop(f, pre, h, body, len, &defs)
            {
                columns.push(column);
            }
        }
        fuse_columns(f, &columns, |id| edges[id].len() == 1);
        clear_dead_blocks(f);
        opt::dead_code_elimination(f);
        fuse(f);
    }
}

/// A single field projection such as [p.x | p in @points]. Record arrays
/// store pointers, so separate projections would chase each pointer twice.
#[derive(Clone, Copy)]
struct Column {
    pre: usize,
    head: usize,
    body: usize,
    end: BlockId,
    src: Value,
    dst: Value,
    record: Value,
    offset: Value,
    field: i32,
}

fn column_loop(
    f: &Function,
    pre: usize,
    h: usize,
    body: usize,
    len: Value,
    defs: &HashMap<Value, Op>,
) -> Option<Column> {
    let head = &f.blocks[h];
    let [i, pos] = head.params.as_slice() else {
        return None;
    };
    let Terminator::Br(_, _, yes, end, no) = head.term.as_ref()? else {
        return None;
    };
    let Terminator::Jmp(_, init) = f.blocks[pre].term.as_ref()? else {
        return None;
    };
    let Terminator::Jmp(_, next) = f.blocks[body].term.as_ref()? else {
        return None;
    };
    let &Op::Load(MemTy::I64, src, 0) = defs.get(&len)? else {
        return None;
    };
    let [shift, addr, row, inc, field, offset, out, store, step] = f.blocks[body].insts.as_slice()
    else {
        return None;
    };
    let Op::Load(MemTy::F64, record, off) = field.op else {
        return None;
    };
    let Op::IBin(IBinOp::Add, dst, delta) = out.op else {
        return None;
    };
    let scaled = |op: &Op, index| matches!(op, Op::IBin(IBinOp::Shl,v,k) if *v == index && defs.get(k)==Some(&Op::Iconst(3)));
    let increment = |op: &Op, index| matches!(op, Op::IBin(IBinOp::Add,v,k) if *v == index && defs.get(k)==Some(&Op::Iconst(1)));
    if !head.name.starts_with("each")
        || head.insts.len() != 1
        || !yes.is_empty()
        || !no.is_empty()
        || init.len() != 2
        || defs.get(&init[1]) != Some(&Op::Iconst(0))
        || next != &[inc.result?, step.result?]
        || !scaled(&shift.op, *i)
        || !increment(&inc.op, *i)
        || addr.op != Op::IBin(IBinOp::Add, src, shift.result?)
        || row.op != Op::Load(MemTy::I64, addr.result?, 8)
        || row.result? != record
        || !scaled(&offset.op, *pos)
        || !increment(&step.op, *pos)
        || offset.result? != delta
        || store.op != Op::Store(MemTy::F64, out.result?, 8, field.result?)
        || !f.blocks[pre].insts.iter().any(|inst| {
            inst.result == Some(dst)
                && matches!(&inst.op, Op::Call(n,a) if n=="rt.array_new" && a==&[len])
        })
    {
        return None;
    }
    Some(Column {
        pre,
        head: h,
        body,
        end: *end,
        src,
        dst,
        record,
        offset: delta,
        field: off,
    })
}

/// Materialize adjacent Float columns in one pass. Only move a fresh
/// destination allocation and loop setup across the first pure projection.
/// Neither shared record storage nor the layout of escaping arrays changes.
fn fuse_columns(f: &mut Function, columns: &[Column], single_entry: impl Fn(usize) -> bool) {
    if columns.len() < 2 {
        return;
    }
    let mut by_pre: HashMap<_, _> = columns.iter().map(|c| (c.pre, c)).collect();
    for first in columns {
        if !by_pre.contains_key(&first.pre) {
            continue;
        }
        let mut end = first.end;
        while let Some(&other) = by_pre.get(&(end.0 as usize)) {
            let setup = &f.blocks[other.pre];
            if !single_entry(other.pre)
                || other.src != first.src
                || other.pre <= first.pre
                || other.end.0 <= end.0
                || !setup.params.is_empty()
                || !setup.insts.iter().all(|i| match &i.op {
                    Op::Iconst(_) => true,
                    Op::Load(MemTy::I64, src, 0) => *src == first.src,
                    Op::Call(name, _) => name == "rt.array_new" && i.result == Some(other.dst),
                    _ => false,
                })
            {
                break;
            }
            by_pre.remove(&other.pre);
            let setup = std::mem::take(&mut f.blocks[other.pre].insts);
            f.blocks[first.pre].insts.extend(setup);
            let field = fresh(&mut f.values, Type::F64);
            let ptr = fresh(&mut f.values, Type::I64);
            f.blocks[first.body].insts.extend([
                Inst {
                    result: Some(field),
                    op: Op::Load(MemTy::F64, first.record, other.field),
                },
                Inst {
                    result: Some(ptr),
                    op: Op::IBin(IBinOp::Add, other.dst, first.offset),
                },
                Inst {
                    result: None,
                    op: Op::Store(MemTy::F64, ptr, 8, field),
                },
            ]);
            end = other.end;
            if let Some(Terminator::Br(_, _, _, exit, _)) = &mut f.blocks[first.head].term {
                *exit = end;
            }
        }
    }
}

fn clear_dead_blocks(f: &mut Function) {
    let mut live = HashSet::new();
    let mut todo = vec![BlockId(0)];
    while let Some(id) = todo.pop() {
        if !live.insert(id) {
            continue;
        }
        match f.blocks[id.0 as usize].term {
            Some(Terminator::Jmp(to, _)) => todo.push(to),
            Some(Terminator::Br(_, a, _, b, _)) => todo.extend([a, b]),
            _ => {}
        }
    }
    for (id, b) in f.blocks.iter_mut().enumerate() {
        if !live.contains(&BlockId(id as u32)) {
            b.insts.clear();
            b.term = Some(Terminator::Unreachable);
        }
    }
}

/// Extract a pure expression from an unguarded, single-source comprehension.
/// Require one store into a fresh result at the same index and no other effects.
fn vector_loop(
    f: &Function,
    pre: usize,
    h: usize,
    body: usize,
    len: Value,
    defs: &HashMap<Value, Op>,
) -> Option<(Kernel, BlockId)> {
    let head = &f.blocks[h];
    let [idx, pos] = head.params.as_slice() else {
        return None;
    };
    let Terminator::Br(_, _, _, end, exit_args) = head.term.as_ref()? else {
        return None;
    };
    let Terminator::Jmp(_, initial) = f.blocks[pre].term.as_ref()? else {
        return None;
    };
    let Terminator::Jmp(_, next) = f.blocks[body].term.as_ref()? else {
        return None;
    };
    if !head.name.starts_with("each")
        || !exit_args.is_empty()
        || initial.len() != 2
        || next.len() != 2
        || defs.get(&initial[1]) != Some(&Op::Iconst(0))
    {
        return None;
    }
    let &Op::Load(MemTy::I64, src, 0) = defs.get(&len)? else {
        return None;
    };
    let code = &f.blocks[body].insts;
    let locals: HashMap<_, _> = code
        .iter()
        .filter_map(|i| Some((i.result?, &i.op)))
        .collect();
    let Op::IBin(IBinOp::Add, old, one) = locals.get(&next[1])? else {
        return None;
    };
    if old != pos || defs.get(one) != Some(&Op::Iconst(1)) {
        return None;
    }
    let base = |p: &Value, index: &Value| {
        let Op::IBin(IBinOp::Add, base, off) = locals.get(p)? else {
            return None;
        };
        let Op::IBin(IBinOp::Shl, i, three) = locals.get(off)? else {
            return None;
        };
        (i == index && defs.get(three) == Some(&Op::Iconst(3))).then_some(*base)
    };
    let mut output = None;
    let mut inputs = HashSet::new();
    for i in code {
        match &i.op {
            Op::Load(MemTy::F64, p, 8) if base(p, idx) == Some(src) => {
                inputs.insert(i.result?);
            }
            Op::Store(MemTy::F64, p, 8, v) if output.is_none() => {
                output = Some((base(p, pos)?, *v))
            }
            Op::IBin(IBinOp::Shl | IBinOp::Add, ..) | Op::FBin(..) | Op::FSqrt(_) => {}
            _ => return None,
        }
    }
    let (dst, value) = output?;
    if !f.blocks[pre]
        .insts
        .iter()
        .any(|i| i.result == Some(dst) && matches!(&i.op,Op::Call(n,_) if n=="rt.array_new"))
    {
        return None;
    }
    let mut ops = vec![];
    let mut pending = vec![Ok(value)];
    while let Some(item) = pending.pop() {
        if ops.len() + pending.len() > 48 {
            return None;
        }
        let v = match item {
            Ok(v) => v,
            Err(op) => {
                ops.push(op);
                continue;
            }
        };
        match locals.get(&v) {
            Some(Op::FBin(op, a, b)) => pending.extend([Err(Lane::Bin(*op)), Ok(*b), Ok(*a)]),
            Some(Op::FSqrt(x)) => pending.extend([Err(Lane::Sqrt), Ok(*x)]),
            _ if inputs.contains(&v) => ops.push(Lane::Input),
            None if f.value_ty(v) == Type::F64 => ops.push(Lane::Scalar(v)),
            _ => return None,
        }
    }
    let k = Kernel { dst, src, len, ops };
    k.fits().then_some((k, *end))
}

fn expression(f: &Function, op: &Op) -> Option<Kernel> {
    match op {
        Op::Kernel(k) => Some(k.clone()),
        Op::FMap(m) if f.value_ty(m.rhs) == Type::F64 || m.rhs == m.src => {
            let rhs = if m.rhs == m.src {
                Lane::Input
            } else {
                Lane::Scalar(m.rhs)
            };
            let mut ops = vec![Lane::Input, rhs, Lane::Bin(m.op)];
            if let Some(b) = m.bias {
                ops.extend([Lane::Scalar(b), Lane::Bin(FBinOp::Add)]);
            }
            Some(Kernel {
                dst: m.dst,
                src: m.src,
                len: m.len,
                ops,
            })
        }
        _ => None,
    }
}

/// Fuse only if the first map's destination is created here and its only
/// readers are the second map and its length load. Do not cross calls.
fn fuse(f: &mut Function) {
    for bi in 0..f.blocks.len() {
        let mut cursor = 0;
        while cursor < f.blocks[bi].insts.len() {
            let code = &f.blocks[bi].insts;
            let first = cursor;
            cursor += 1;
            let Some(a) = expression(f, &code[first].op) else {
                continue;
            };
            let Some(alloc) = code[..first].iter().rposition(|i| {
                i.result == Some(a.dst) && matches!(&i.op,Op::Call(n,_) if n=="rt.array_new")
            }) else {
                continue;
            };
            let Some(len) = code
                .get(cursor)
                .filter(|i| i.op == Op::Load(MemTy::I64, a.dst, 0))
                .and_then(|i| i.result)
            else {
                continue;
            };
            let Some(make) = code.get(cursor + 1) else {
                continue;
            };
            if !matches!(&make.op,Op::Call(n,args) if n=="rt.array_new" && args==&[len]) {
                continue;
            }
            let mut second = cursor + 2;
            while code
                .get(second)
                .is_some_and(|i| matches!(i.op, Op::Iconst(_) | Op::Fconst(_) | Op::Sitofp(_)))
            {
                second += 1;
            }
            let Some(b) = code.get(second).and_then(|i| expression(f, &i.op)) else {
                continue;
            };
            if b.src != a.dst
                || b.len != len
                || Some(b.dst) != make.result
                || !matches!(code.get(second+1).map(|i|&i.op),Some(Op::Call(n,args)) if n=="rt.free" && args==&[a.dst])
            {
                continue;
            }
            let mut safe = true;
            for (j, block) in f.blocks.iter().enumerate() {
                for (k, i) in block.insts.iter().enumerate() {
                    if j == bi && [first, cursor, cursor + 1, second, second + 1].contains(&k) {
                        continue;
                    }
                    if opt::operands(&i.op)
                        .iter()
                        .any(|v| *v == a.dst || *v == len)
                    {
                        safe = false;
                    }
                }
                super::local::map_term(&mut block.term.clone().unwrap(), |v| {
                    if *v == a.dst || *v == len {
                        safe = false;
                    }
                });
            }
            if !safe {
                continue;
            }
            let mut k = Kernel {
                dst: b.dst,
                src: a.src,
                len: a.len,
                ops: vec![],
            };
            for op in b.ops {
                if op == Lane::Input {
                    k.ops.extend(&a.ops);
                } else {
                    k.ops.push(op);
                }
            }
            if !k.fits() {
                continue;
            }
            let code = &mut f.blocks[bi].insts;
            code[cursor + 1].op = Op::Call("rt.array_new".into(), vec![a.len]);
            code[second].op = Op::Kernel(k);
            for pos in [second + 1, cursor, first, alloc] {
                code.remove(pos);
            }
            cursor = second - 3;
        }
    }
}
