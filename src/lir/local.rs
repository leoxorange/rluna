//! Local object optimization on compiler-generated SSA only. A record
//! pointer must never flow into a block argument, return, or unknown call.
use super::opt::operands;
use super::*;
use std::collections::{HashMap, HashSet};

pub fn map_op(op: &mut Op, mut remap: impl FnMut(Value) -> Value) {
    let mut change = |v: &mut Value| *v = remap(*v);
    match op {
        Op::IBin(_, a, b)
        | Op::FBin(_, a, b)
        | Op::Icmp(_, a, b)
        | Op::Fcmp(_, a, b)
        | Op::Store(_, a, _, b) => {
            change(a);
            change(b);
        }
        Op::Pack(args) => args.iter_mut().for_each(change),
        Op::Cast(_, a)
        | Op::Extract(a, _)
        | Op::FSqrt(a)
        | Op::FloorInt(a)
        | Op::Sitofp(a)
        | Op::Fptosi(a)
        | Op::Bitcast(a)
        | Op::Load(_, a, _) => change(a),
        Op::FMadd(a, b, c) => {
            change(a);
            change(b);
            change(c);
        }
        Op::Kernel(k) => {
            change(&mut k.dst);
            change(&mut k.src);
            change(&mut k.len);
            for x in &mut k.ops {
                if let Lane::Scalar(s) = x {
                    change(s);
                }
            }
        }
        Op::FMap(m) => {
            change(&mut m.dst);
            change(&mut m.src);
            change(&mut m.len);
            change(&mut m.rhs);
            if let Some(b) = &mut m.bias {
                change(b);
            }
        }
        Op::CallPtr(p, args) => {
            change(p);
            args.iter_mut().for_each(change);
        }
        Op::Call(_, args) => args.iter_mut().for_each(change),
        Op::Iconst(_) | Op::Fconst(_) | Op::Alloca(_) | Op::Addr(_) => {}
    }
}

pub fn map_term(t: &mut Terminator, mut change: impl FnMut(&mut Value)) {
    match t {
        Terminator::Jmp(_, a) => a.iter_mut().for_each(change),
        Terminator::Br(v, _, a, _, b) => {
            change(v);
            a.iter_mut().chain(b).for_each(change);
        }
        Terminator::Ret(Some(v)) => change(v),
        _ => {}
    }
}

pub fn replace(f: &mut Function, aliases: &HashMap<Value, Value>) {
    if aliases.is_empty() {
        return;
    }
    let resolve = |mut v: Value| {
        while let Some(&to) = aliases.get(&v) {
            v = to;
        }
        v
    };
    for b in &mut f.blocks {
        b.insts
            .retain(|i| !i.result.is_some_and(|r| aliases.contains_key(&r)));
        for i in &mut b.insts {
            map_op(&mut i.op, resolve);
        }
        map_term(b.term.as_mut().unwrap(), |v| *v = resolve(*v));
    }
}

fn uses(f: &Function) -> HashMap<Value, Vec<(usize, usize)>> {
    let mut uses = HashMap::<_, Vec<_>>::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (k, i) in b.insts.iter().enumerate() {
            for v in operands(&i.op) {
                uses.entry(v).or_default().push((bi, k));
            }
        }
        map_term(&mut b.term.clone().unwrap(), |v| {
            uses.entry(*v).or_default().push((bi, usize::MAX))
        });
    }
    uses
}

pub fn promote(m: &mut Module) {
    let mut drops = HashSet::from(["rt.free".to_string()]);
    let mut reads = HashSet::new();
    for f in &m.funcs {
        // Only generated destructors without owned children can be erased.
        if f.name.starts_with("drop.")
            && f.comment
                .as_deref()
                .is_some_and(|s| s.starts_with("drop a value of type "))
            && f.ret.is_none()
            && f.params.len() == 1
            && f.blocks.iter().flat_map(|b| &b.insts).all(|i| match &i.op {
                Op::Call(name, args) => name == "rt.free" && args == &f.blocks[0].params,
                Op::Store(..) | Op::CallPtr(..) | Op::FMap(_) | Op::Kernel(_) => false,
                _ => true,
            })
        {
            drops.insert(f.name.clone());
        }
        let u = uses(f);
        for (index, p) in f.blocks[0].params.iter().enumerate() {
            let Some(list) = u.get(p) else { continue };
            if list.iter().all(|&(b, k)| {
                let op = f.blocks[b].insts.get(k).map(|i| &i.op);
                matches!(op, Some(Op::Load(_, _, off)) if *off >= 0)
            }) {
                reads.insert((f.name.clone(), index));
            }
        }
    }
    for f in &mut m.funcs {
        let u = uses(f);
        let mut erase = HashSet::new();
        let mut aliases = HashMap::new();
        let mut stack = Vec::new();
        let mut budget = 512;
        for (bi, b) in f.blocks.iter().enumerate() {
            let mut sizes = HashMap::new();
            'object: for (at, i) in b.insts.iter().enumerate() {
                if let Op::Iconst(n @ 8..=256) = i.op {
                    sizes.insert(i.result.unwrap(), n as u32);
                }
                let Op::Call(name, args) = &i.op else {
                    continue;
                };
                if name != "rt.alloc" {
                    continue;
                }
                let Some(&size) = sizes.get(&args[0]) else {
                    continue;
                };
                let obj = i.result.unwrap();
                let mut fields = HashMap::new();
                let mut loads = Vec::new();
                let mut deletions = Vec::new();
                let mut stack_only = false;
                let mut first_read = usize::MAX;
                for &(bb, k) in u.get(&obj).into_iter().flatten() {
                    let Some(user) = f.blocks[bb].insts.get(k) else {
                        continue 'object;
                    };
                    match &user.op {
                        Op::Store(t, p, off, v)
                            if *p == obj
                                && *v != obj
                                && bb == bi
                                && *off >= 0
                                && *off % 8 == 0
                                && (*off as u32) + 8 <= size
                                && *t != MemTy::U8 =>
                        {
                            if fields.insert(*off, (*t, *v, k)).is_some() {
                                continue 'object;
                            }
                        }
                        Op::Load(t, _, off) => {
                            if bb == bi {
                                first_read = first_read.min(k);
                            }
                            loads.push((*t, *off, user.result.unwrap()));
                        }
                        Op::Call(n, a) if a.len() == 1 && drops.contains(n) => {
                            deletions.push((bb, k))
                        }
                        Op::Call(n, a)
                            if a.iter()
                                .enumerate()
                                .all(|(j, v)| *v != obj || reads.contains(&(n.clone(), j))) =>
                        {
                            stack_only = true;
                            if bb == bi {
                                first_read = first_read.min(k);
                            }
                        }
                        _ => continue 'object,
                    }
                }
                if deletions.is_empty() || fields.values().any(|&(_, _, k)| k >= first_read) {
                    continue;
                }
                let mut replacements = Vec::new();
                for (t, off, r) in loads {
                    let Some(&(stored, v, _)) = fields.get(&off) else {
                        continue 'object;
                    };
                    if t != stored {
                        continue 'object;
                    }
                    replacements.push((r, v));
                }
                if stack_only {
                    if size > budget {
                        continue;
                    }
                    budget -= size;
                    stack.push((bi, at, size));
                } else {
                    erase.insert((bi, at));
                    erase.extend(fields.values().map(|&(_, _, k)| (bi, k)));
                }
                erase.extend(deletions);
                aliases.extend(replacements);
            }
        }
        for (bi, k, size) in stack {
            f.blocks[bi].insts[k].op = Op::Alloca(size);
        }
        for (bi, b) in f.blocks.iter_mut().enumerate() {
            let mut k = 0;
            b.insts.retain(|_| {
                let keep = !erase.contains(&(bi, k));
                k += 1;
                keep
            });
        }
        replace(f, &aliases);
    }
}
