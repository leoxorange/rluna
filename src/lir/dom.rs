//! Dominators over the entry-reachable CFG, using reverse postorder
//! intersection. The DFS walks are iterative even for large generated CFGs.
use super::*;

pub struct Dominators {
    pub idom: Vec<Option<usize>>,
    pub children: Vec<Vec<usize>>,
    pub preds: Vec<Vec<usize>>,
    pub order: Vec<usize>,
    enter: Vec<usize>,
    exit: Vec<usize>,
}

impl Dominators {
    pub fn compute(f: &Function) -> Result<Self, String> {
        let n = f.blocks.len();
        if n == 0 {
            return Err("function has no blocks".into());
        }
        let mut succ = vec![vec![]; n];
        let mut preds = succ.clone();
        for (i, b) in f.blocks.iter().enumerate() {
            let mut edge = |t: BlockId| -> Result<(), String> {
                let j = t.0 as usize;
                if j >= n {
                    return Err("branch to unknown block".into());
                }
                if j == 0 {
                    return Err("cannot branch to the entry block".into());
                }
                succ[i].push(j);
                preds[j].push(i);
                Ok(())
            };
            match &b.term {
                Some(Terminator::Jmp(t, _)) => edge(*t)?,
                Some(Terminator::Br(_, t, _, e, _)) => {
                    edge(*t)?;
                    edge(*e)?;
                }
                None => return Err(format!("block {} has no terminator", b.name)),
                _ => {}
            }
        }
        let mut seen = vec![false; n];
        let mut work = vec![(0usize, false)];
        let mut order = vec![];
        while let Some((i, done)) = work.pop() {
            if done {
                order.push(i);
            } else if !std::mem::replace(&mut seen[i], true) {
                work.push((i, true));
                work.extend(succ[i].iter().map(|&j| (j, false)));
            }
        }
        order.reverse();
        let mut rank = vec![0; n];
        for (i, &j) in order.iter().enumerate() {
            rank[j] = i;
        }
        let mut idom = vec![None; n];
        idom[0] = Some(0);
        loop {
            let mut changed = false;
            for &i in &order[1..] {
                let mut ps = preds[i].iter().copied().filter(|&p| idom[p].is_some());
                let mut a = ps.next().unwrap();
                for mut b in ps {
                    while a != b {
                        if rank[a] > rank[b] {
                            a = idom[a].unwrap()
                        } else {
                            b = idom[b].unwrap()
                        }
                    }
                }
                if idom[i] != Some(a) {
                    idom[i] = Some(a);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        idom[0] = None;
        let mut children = vec![vec![]; n];
        for &i in &order[1..] {
            children[idom[i].unwrap()].push(i);
        }
        let mut enter = vec![0; n];
        let mut exit = vec![0; n];
        let mut tick = 0;
        work.push((0, false));
        while let Some((i, done)) = work.pop() {
            tick += 1;
            if done {
                exit[i] = tick;
            } else {
                enter[i] = tick;
                work.push((i, true));
                work.extend(children[i].iter().map(|&j| (j, false)));
            }
        }
        Ok(Self {
            idom,
            children,
            preds,
            order,
            enter,
            exit,
        })
    }
    pub fn reachable(&self, i: usize) -> bool {
        self.enter[i] != 0
    }
    pub fn dominates(&self, a: usize, b: usize) -> bool {
        a == b
            || (self.reachable(a) && self.enter[a] <= self.enter[b] && self.exit[b] <= self.exit[a])
    }
}

pub(super) fn verify_ssa(f: &Function) -> Result<(), String> {
    let dom = Dominators::compute(f)?;
    let mut defs = vec![None; f.values.len()];
    let mut define = |v: Value, block: usize, pos: usize| -> Result<(), String> {
        let slot = defs
            .get_mut(v.0 as usize)
            .ok_or_else(|| format!("unknown value %{}", v.0))?;
        if slot.replace((block, pos)).is_some() {
            return Err(format!("value %{} defined twice", v.0));
        }
        Ok(())
    };
    for (i, b) in f.blocks.iter().enumerate() {
        for &p in &b.params {
            define(p, i, 0)?;
        }
        for (j, inst) in b.insts.iter().enumerate() {
            if let Some(v) = inst.result {
                define(v, i, j + 1)?;
            }
        }
    }
    for (i, b) in f.blocks.iter().enumerate() {
        let check = |v: Value, pos: usize| -> Result<(), String> {
            let Some(&(source, at)) = defs.get(v.0 as usize).and_then(Option::as_ref) else {
                return Err(format!(
                    "value %{} used without definition in {}",
                    v.0, b.name
                ));
            };
            if source == i && at >= pos {
                return Err(format!(
                    "value %{} used before its definition in {}",
                    v.0, b.name
                ));
            }
            if dom.reachable(i) && !dom.dominates(source, i) {
                return Err(format!(
                    "definition of %{} in {} does not dominate use in {}",
                    v.0, f.blocks[source].name, b.name
                ));
            }
            Ok(())
        };
        for (j, inst) in b.insts.iter().enumerate() {
            for v in opt::operands(&inst.op) {
                check(v, j + 1)?;
            }
        }
        let mut term = b.term.clone().unwrap();
        let mut result = Ok(());
        local::map_term(&mut term, |v| {
            if result.is_ok() {
                result = check(*v, b.insts.len() + 1)
            }
        });
        result?;
    }
    Ok(())
}
