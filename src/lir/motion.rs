//! Dominance-scoped value numbering and natural-loop invariant motion.
//! Only expressions independent of memory, calls and the FP environment
//! (the language uses default rounding) are eligible.
use super::*;
use dom::Dominators;
use std::collections::{HashMap, HashSet};

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Int(i64),
    Float(u64),
    Addr(String),
    Binary(IBinOp, Value, Value),
    FloatBinary(FBinOp, Value, Value),
    Cmp(ICond, Value, Value),
    FloatCmp(FCond, Value, Value),
    Cast(Cast, Value),
    Bits(Value),
    Sqrt(Value),
    ToFloat(Value),
    Pack(Vec<Value>),
    Extract(Value, u8),
}
fn key(op: &Op) -> Option<Key> {
    Some(match *op {
        Op::Iconst(n) => Key::Int(n),
        Op::Fconst(n) => Key::Float(n.to_bits()),
        Op::Addr(ref s) => Key::Addr(s.clone()),
        Op::IBin(k, mut a, mut b) => {
            use IBinOp::*;
            if matches!(k, SDiv | SRem | UDiv | URem) {
                return None;
            }
            if matches!(k, Add | Mul | And | Or | Xor | SMin | SMax) && a > b {
                std::mem::swap(&mut a, &mut b)
            }
            Key::Binary(k, a, b)
        }
        Op::FBin(k, a, b) => Key::FloatBinary(k, a, b),
        Op::Icmp(k, a, b) => Key::Cmp(k, a, b),
        Op::Fcmp(k, a, b) => Key::FloatCmp(k, a, b),
        Op::Cast(k, a) => Key::Cast(k, a),
        Op::Bitcast(a) => Key::Bits(a),
        Op::FSqrt(a) => Key::Sqrt(a),
        Op::Sitofp(a) => Key::ToFloat(a),
        Op::Pack(ref vs) => Key::Pack(vs.clone()),
        Op::Extract(a, n) => Key::Extract(a, n),
        _ => return None,
    })
}

fn gvn(f: &mut Function, dom: &Dominators) {
    let mut available = HashMap::new();
    let mut aliases = HashMap::new();
    let mut undo = vec![];
    let mut stack = vec![(0, None)];
    while let Some((idx, mark)) = stack.pop() {
        if let Some(mark) = mark {
            while undo.len() > mark {
                available.remove(&undo.pop().unwrap());
            }
            continue;
        }
        stack.push((idx, Some(undo.len())));
        for i in &mut f.blocks[idx].insts {
            let Some(v) = i.result else { continue };
            local::map_op(&mut i.op, |x| aliases.get(&x).copied().unwrap_or(x));
            let Some(k) = key(&i.op) else { continue };
            let k = (f.values[v.0 as usize].ty, k);
            if let Some(&prev) = available.get(&k) {
                aliases.insert(v, prev);
            } else {
                undo.push(k.clone());
                available.insert(k, v);
            }
        }
        stack.extend(dom.children[idx].iter().map(|&i| (i, None)));
    }
    local::replace(f, &aliases);
}

fn licm(f: &mut Function, dom: &Dominators) {
    let mut def = vec![usize::MAX; f.values.len()];
    for (i, b) in f.blocks.iter().enumerate() {
        for v in b
            .params
            .iter()
            .copied()
            .chain(b.insts.iter().filter_map(|x| x.result))
        {
            def[v.0 as usize] = i;
        }
    }
    // Inner loops first. All latches with the same header form one loop.
    for &header in dom.order.iter().rev() {
        let Some(pre) = dom.idom[header] else {
            continue;
        };
        if !matches!(&f.blocks[pre].term, Some(Terminator::Jmp(t, _)) if t.0 as usize == header) {
            continue;
        }
        let mut stack: Vec<_> = dom.preds[header]
            .iter()
            .copied()
            .filter(|&p| dom.dominates(header, p))
            .collect();
        if stack.is_empty() {
            continue;
        }
        let mut members = HashSet::from([header]);
        while let Some(i) = stack.pop() {
            if dom.dominates(header, i) && members.insert(i) {
                stack.extend(&dom.preds[i]);
            }
        }
        for &i in &dom.order {
            if !members.contains(&i) {
                continue;
            }
            let mut moved = vec![];
            f.blocks[i].insts.retain(|x| {
                let Some(result) = x.result else { return true };
                if key(&x.op).is_none()
                    || !opt::operands(&x.op)
                        .iter()
                        .all(|v| dom.dominates(def[v.0 as usize], pre))
                {
                    return true;
                }
                def[result.0 as usize] = pre;
                moved.push(x.clone());
                false
            });
            f.blocks[pre].insts.extend(moved);
        }
    }
}
pub fn optimize(m: &mut Module) -> Result<(), String> {
    for f in &mut m.funcs {
        let dom = Dominators::compute(f)?;
        licm(f, &dom);
        gvn(f, &dom);
        opt::dead_code_elimination(f);
    }
    Ok(())
}
