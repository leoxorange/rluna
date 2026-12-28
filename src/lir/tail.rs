//! Turn mutually tail-recursive Luna functions into a single CFG. A small
//! wrapper at each public entry selects the initial block. Back edges pass
//! the callee's actual parameters directly, without a dispatch or a call.
use super::*;
use std::collections::HashMap;

/// Follow empty joins, including the ones produced by nested check arms.
/// Any intervening instruction (in particular a drop) prevents the rewrite.
fn returns_call(f: &Function, b: &Block, mut result: Option<Value>) -> bool {
    let mut term = &b.term;
    for _ in 0..f.blocks.len() {
        match term {
            Some(Terminator::Ret(v)) => return *v == result,
            Some(Terminator::Jmp(to, args)) => {
                let next = &f.blocks[to.0 as usize];
                if !next.insts.is_empty() {
                    return false;
                }
                if let Some(r) = result {
                    let Some(i) = args.iter().position(|&v| v == r) else {
                        return false;
                    };
                    result = Some(next.params[i]);
                }
                term = &next.term;
            }
            _ => return false,
        }
    }
    false
}

pub(crate) fn merge(funcs: &mut Vec<Function>, names: &mut Vec<String>) {
    let ids: HashMap<_, _> = funcs
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let mut edges = vec![Vec::new(); funcs.len()];
    let mut reverse = vec![Vec::new(); funcs.len()];
    for (i, f) in funcs.iter().enumerate() {
        // A pointer into a stack allocation must not outlive the frame.
        if f.blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|x| matches!(x.op, Op::Alloca(_)))
        {
            continue;
        }
        for (k, b) in f.blocks.iter().enumerate() {
            if let Some(Inst {
                op: Op::Call(name, _),
                result,
            }) = b.insts.last()
                && let Some(&j) = ids.get(name.as_str())
                && funcs[j].ret == f.ret
                && returns_call(f, b, *result)
            {
                edges[i].push((k, j));
                reverse[j].push(i);
            }
        }
    }
    // Iterative Kosaraju traversal. Only tail edges participate, so a
    // non-tail recursive path still receives the usual stack guard.
    let mut seen = vec![false; funcs.len()];
    let mut order = vec![];
    for start in 0..funcs.len() {
        if seen[start] || edges[start].is_empty() {
            continue;
        }
        let mut stack = vec![(start, false)];
        while let Some((i, done)) = stack.pop() {
            if done {
                order.push(i);
            } else if !std::mem::replace(&mut seen[i], true) {
                stack.push((i, true));
                stack.extend(edges[i].iter().map(|&(_, j)| (j, false)));
            }
        }
    }
    for i in order.into_iter().rev() {
        if !seen[i] {
            continue;
        }
        let mut stack = vec![i];
        let mut group = vec![];
        while let Some(j) = stack.pop() {
            if std::mem::take(&mut seen[j]) {
                group.push(j);
                stack.extend(&reverse[j]);
            }
        }
        if group.len() > 1 || edges[i].iter().any(|&(_, j)| j == i) {
            let merged = combine(funcs, &group, &edges);
            names.push(names[i].clone());
            funcs.push(merged);
        }
    }
}

fn combine(funcs: &mut [Function], group: &[usize], edges: &[Vec<(usize, usize)>]) -> Function {
    // Reuse argument slots by type and ordinal. Signatures may differ.
    let mut signature = vec![Type::I64];
    let mut slots = vec![];
    for &i in group {
        let mut used = vec![];
        for &ty in &funcs[i].params {
            let slot = (1..signature.len())
                .find(|k| signature[*k] == ty && !used.contains(k))
                .unwrap_or_else(|| {
                    signature.push(ty);
                    signature.len() - 1
                });
            used.push(slot);
        }
        slots.push(used);
    }
    let name = format!("tail.group.{}", group[0]);
    let ret = funcs[group[0]].ret;
    let mut entry = FunctionBuilder::new(&name, &signature, ret);
    let mut starts = HashMap::new();
    // The first m blocks select among m entry points.
    let mut start = group.len();
    for &i in group {
        starts.insert(i, BlockId(start as u32));
        start += funcs[i].blocks.len();
    }
    for (tag, &i) in group.iter().enumerate() {
        let args = slots[tag].iter().map(|&k| entry.param(k)).collect();
        if tag + 1 == group.len() {
            entry.jmp(starts[&i], args);
        } else {
            let next = entry.new_block("select");
            let n = entry.iconst(tag as i64);
            let is = entry.icmp(ICond::Eq, entry.param(0), n);
            entry.br(is, starts[&i], args, next, vec![]);
            entry.switch_to(next);
        }
    }
    let mut merged = entry.finish();
    for (tag, &i) in group.iter().enumerate() {
        let f = &mut funcs[i];
        let mut wrapper = FunctionBuilder::new(&f.name, &f.params, ret);
        wrapper.func.comment = f.comment.take();
        let mut args = vec![wrapper.iconst(tag as i64)];
        for (k, &ty) in signature.iter().enumerate().skip(1) {
            args.push(match slots[tag].iter().position(|&slot| slot == k) {
                Some(j) => wrapper.param(j),
                None if ty == Type::F64 => wrapper.fconst(0.0),
                None => wrapper.iconst_typed(ty, 0),
            });
        }
        let result = wrapper.call(&name, args, ret);
        wrapper.ret(result);
        let old = std::mem::replace(f, wrapper.finish());
        let offset = merged.values.len() as u32;
        let shift = |v: Value| Value(v.0 + offset);
        merged.values.extend(old.values);
        for (k, mut block) in old.blocks.into_iter().enumerate() {
            block.name = format!("f{tag}_{}", block.name);
            block.params.iter_mut().for_each(|p| *p = shift(*p));
            for x in &mut block.insts {
                x.result = x.result.map(shift);
                local::map_op(&mut x.op, shift);
            }
            if let Some(&target) = edges[i]
                .iter()
                .find(|&&(at, _)| at == k)
                .and_then(|&(_, j)| starts.get(&j))
            {
                let Op::Call(_, args) = block.insts.pop().unwrap().op else {
                    unreachable!()
                };
                block.term = Some(Terminator::Jmp(target, args));
            } else {
                let term = block.term.as_mut().unwrap();
                local::map_term(term, |v| *v = shift(*v));
                match term {
                    Terminator::Jmp(t, _) => t.0 += starts[&i].0,
                    Terminator::Br(_, t, _, e, _) => {
                        t.0 += starts[&i].0;
                        e.0 += starts[&i].0;
                    }
                    _ => {}
                }
            }
            merged.blocks.push(block);
        }
    }
    merged
}
