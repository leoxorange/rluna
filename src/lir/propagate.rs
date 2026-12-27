//! Interprocedural conditional constant propagation over executable edges.
//! Facts grow monotonically: unknown -> one literal -> varying. Function
//! parameters meet all live call sites, including recursive calls. Exports
//! and address-taken functions always admit unknown external callers.
use super::*;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Fact {
    #[default]
    Unknown,
    Int(i64),
    Float(u64),
    Varying,
}
use Fact::*;
impl Fact {
    fn join(&mut self, other: Self) -> bool {
        if *self == other || other == Unknown || *self == Varying {
            return false;
        }
        *self = if *self == Unknown { other } else { Varying };
        true
    }
    fn literal(self) -> Option<Op> {
        match self {
            Int(v) => Some(Op::Iconst(v)),
            Float(bits) => Some(Op::Fconst(f64::from_bits(bits))),
            _ => None,
        }
    }
}

fn bits(v: i64, t: Type) -> i64 {
    v & (-1i64 as u64 >> (64 - t.bits())) as i64
}
fn signed(v: i64, t: Type) -> i64 {
    let s = 64 - t.bits();
    (v << s) >> s
}
fn float(v: f64, t: Type) -> Fact {
    let v = if t == Type::F32 { (v as f32) as f64 } else { v };
    if v.is_finite() {
        Float(v.to_bits())
    } else {
        Varying
    }
}
fn eval(f: &Function, op: &Op, t: Type, facts: &[Fact]) -> Fact {
    let get = |v: Value| facts[v.0 as usize];
    if t.lanes() != 1 {
        return Varying;
    }
    match *op {
        Op::Iconst(n) => Int(bits(n, t)),
        Op::Fconst(n) => float(n, t),
        Op::Cast(kind, x) => match (kind, get(x)) {
            (_, Unknown) => Unknown,
            (Cast::Sext, Int(v)) => Int(bits(signed(v, f.value_ty(x)), t)),
            (_, Int(v)) => Int(bits(v, t)),
            (_, Float(v)) => float(f64::from_bits(v), t),
            _ => Varying,
        },
        Op::IBin(_, a, b) | Op::Icmp(_, a, b) | Op::FBin(_, a, b) | Op::Fcmp(_, a, b) => {
            let src = f.value_ty(a);
            match (get(a), get(b)) {
                (Varying, _) | (_, Varying) => Varying,
                (Unknown, _) | (_, Unknown) => Unknown,
                (Int(x), Int(y)) => {
                    let (sx, sy) = (signed(x, src), signed(y, src));
                    if let Op::Icmp(c, ..) = *op {
                        return Int(
                            if matches!(c, ICond::Slt | ICond::Sle | ICond::Sgt | ICond::Sge) {
                                opt::constant_comparison(c, sx, sy)
                            } else {
                                opt::constant_comparison(c, x, y)
                            },
                        );
                    }
                    let Op::IBin(k, ..) = *op else { return Varying };
                    use IBinOp::*;
                    let shift = y as u32 & (src.bits() as u32 - 1);
                    Int(bits(
                        match k {
                            Add => x.wrapping_add(y),
                            Sub => x.wrapping_sub(y),
                            Mul => x.wrapping_mul(y),
                            And => x & y,
                            Or => x | y,
                            Xor => x ^ y,
                            Shl => x << shift,
                            Shr => ((x as u64) >> shift) as i64,
                            Sar => sx >> shift,
                            SMin => sx.min(sy),
                            SMax => sx.max(sy),
                            SDiv | UDiv | SRem | URem => return Varying,
                        },
                        t,
                    ))
                }
                (Float(x), Float(y)) => {
                    let (x, y) = (f64::from_bits(x), f64::from_bits(y));
                    match *op {
                        Op::FBin(k, ..) => float(
                            match k {
                                FBinOp::Add => x + y,
                                FBinOp::Sub => x - y,
                                FBinOp::Mul => x * y,
                                FBinOp::Div => x / y,
                            },
                            t,
                        ),
                        Op::Fcmp(k, ..) => Int(i64::from(match k {
                            FCond::Eq => x == y,
                            FCond::Ne => x != y,
                            FCond::Lt => x < y,
                            FCond::Le => x <= y,
                            FCond::Gt => x > y,
                            FCond::Ge => x >= y,
                        })),
                        _ => Varying,
                    }
                }
                _ => Varying,
            }
        }
        _ => Varying,
    }
}

/// These functions always return, perform no observable effects and cannot
/// trap. A known return value alone does not establish those properties.
fn removable_call(f: &Function) -> bool {
    let [block] = f.blocks.as_slice() else {
        return false;
    };
    matches!(block.term, Some(Terminator::Ret(Some(_))))
        && block.insts.iter().all(|i| {
            use IBinOp::*;
            matches!(
                i.op,
                Op::Iconst(_)
                    | Op::Fconst(_)
                    | Op::Icmp(..)
                    | Op::Fcmp(..)
                    | Op::Cast(..)
                    | Op::FBin(..)
                    | Op::IBin(Add | Sub | Mul | And | Or | Xor, ..)
            )
        })
}

struct State {
    facts: Vec<Fact>,
    live: Vec<bool>,
    result: Fact,
    callers: Vec<usize>,
    queued: bool,
}
fn enqueue(states: &mut [State], queue: &mut VecDeque<usize>, i: usize) {
    if !std::mem::replace(&mut states[i].queued, true) {
        queue.push_back(i);
    }
}

pub fn run(m: &mut Module, roots: &[&str]) {
    let ids: HashMap<_, _> = m
        .funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let mut states: Vec<_> = m
        .funcs
        .iter()
        .map(|f| State {
            facts: vec![Unknown; f.values.len()],
            live: vec![false; f.blocks.len()],
            result: Unknown,
            callers: vec![],
            queued: false,
        })
        .collect();
    let mut queue = VecDeque::new();
    let mut expose = |name: &str| {
        if let Some(&j) = ids.get(name) {
            let s = &mut states[j];
            s.live[0] = true;
            for v in &m.funcs[j].blocks[0].params {
                s.facts[v.0 as usize] = Varying
            }
            enqueue(&mut states, &mut queue, j);
        }
    };
    for name in roots {
        expose(name)
    }
    for f in &m.funcs {
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            if let Op::Addr(name) = &i.op {
                expose(name);
            }
        }
    }
    while let Some(i) = queue.pop_front() {
        states[i].queued = false;
        let f = &m.funcs[i];
        let mut changed = false;
        for (k, b) in f.blocks.iter().enumerate() {
            if !states[i].live[k] {
                continue;
            }
            for inst in &b.insts {
                let val = if let Op::Call(name, args) = &inst.op
                    && let Some(&j) = ids.get(name.as_str())
                {
                    if !states[j].callers.contains(&i) {
                        states[j].callers.push(i);
                    }
                    let mut schedule = !std::mem::replace(&mut states[j].live[0], true);
                    for (&p, &a) in m.funcs[j].blocks[0].params.iter().zip(args) {
                        let value = states[i].facts[a.0 as usize];
                        schedule |= states[j].facts[p.0 as usize].join(value);
                    }
                    if schedule {
                        enqueue(&mut states, &mut queue, j);
                    }
                    states[j].result
                } else if let Some(v) = inst.result {
                    eval(f, &inst.op, f.value_ty(v), &states[i].facts)
                } else {
                    continue;
                };
                if let Some(v) = inst.result {
                    changed |= states[i].facts[v.0 as usize].join(val);
                }
            }
            let s = &mut states[i];
            let follow = |s: &mut State, t: BlockId, args: &[Value]| {
                let j = t.0 as usize;
                let mut diff = !std::mem::replace(&mut s.live[j], true);
                for (&p, &a) in f.blocks[j].params.iter().zip(args) {
                    let val = s.facts[a.0 as usize];
                    diff |= s.facts[p.0 as usize].join(val);
                }
                diff
            };
            match b.term.as_ref().unwrap() {
                Terminator::Jmp(t, a) => changed |= follow(s, *t, a),
                Terminator::Br(c, t, a, e, z) => match s.facts[c.0 as usize] {
                    Unknown => {}
                    Int(0) => changed |= follow(s, *e, z),
                    Int(_) => changed |= follow(s, *t, a),
                    _ => {
                        changed |= follow(s, *e, z);
                        changed |= follow(s, *t, a);
                    }
                },
                Terminator::Ret(Some(v)) => {
                    let val = s.facts[v.0 as usize];
                    if s.result.join(val) {
                        for caller in s.callers.clone() {
                            enqueue(&mut states, &mut queue, caller)
                        }
                    }
                }
                _ => {}
            }
        }
        if changed {
            enqueue(&mut states, &mut queue, i);
        }
    }
    // Replace known values. Calls with effects still execute exactly once.
    let pure: HashSet<_> = m
        .funcs
        .iter()
        .filter(|f| removable_call(f))
        .map(|f| f.name.clone())
        .collect();
    for (f, s) in m.funcs.iter_mut().zip(states) {
        let mut aliases = HashMap::new();
        for (k, b) in f.blocks.iter_mut().enumerate() {
            if !s.live[k] {
                continue;
            }
            let mut literal = |v: Value, code: &mut Vec<Inst>| {
                if let Some(op) = s.facts[v.0 as usize].literal() {
                    let id = Value(f.values.len() as u32);
                    f.values.push(ValueInfo {
                        ty: f.values[v.0 as usize].ty,
                        name: None,
                    });
                    code.push(Inst {
                        op,
                        result: Some(id),
                    });
                    aliases.insert(v, id);
                }
            };
            let mut code = vec![];
            for &v in &b.params {
                literal(v, &mut code);
            }
            for mut inst in std::mem::take(&mut b.insts) {
                if let Some(v) = inst.result
                    && let Some(op) = s.facts[v.0 as usize].literal()
                {
                    if matches!(&inst.op, Op::Call(name, _) if !pure.contains(name)) {
                        code.push(inst);
                        literal(v, &mut code);
                        continue;
                    }
                    inst.op = op;
                }
                code.push(inst);
            }
            b.insts = code;
        }
        // Substitution only: keep the original parameter lists and effectful calls.
        if !aliases.is_empty() {
            let resolve = |v: Value| aliases.get(&v).copied().unwrap_or(v);
            for b in &mut f.blocks {
                for inst in &mut b.insts {
                    local::map_op(&mut inst.op, resolve)
                }
                local::map_term(b.term.as_mut().unwrap(), |v| *v = resolve(*v));
            }
        }
    }
}
