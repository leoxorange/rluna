//! Register allocation for both backends: which LIR values live in a
//! machine register for their whole life, and which in a stack slot.
//!
//! A CPU has a few dozen registers, but a function may have thousands of
//! values; most of them are only alive for a few instructions, so values
//! whose lives do not overlap can share a register. This is the classic
//! *linear scan* allocator (Poletto and Sarkar, 1999):
//!
//! 1. Number every point of the function in the order the backend emits it
//!    (each block's entry, each instruction, each terminator).
//! 2. Find which values are alive where (*liveness*): a value is alive from
//!    its definition until its last use, and through every block it is
//!    still needed after (around a loop, for instance). This is a backward
//!    data-flow fixpoint over the blocks. Each value gets one *interval*,
//!    from the first point it is alive to the last (a simplification: holes
//!    in its life are kept).
//! 3. Walk the intervals by start. A free register is given to each; when
//!    none is free, the interval that ends last (the current one, or one
//!    holding a register) goes to a stack slot instead, since it would keep
//!    a register busy the longest.
//!
//! Only *callee-saved* registers are handed out: a function that uses one
//! saves it on entry and restores it on return, so it survives every call.
//! Luna programs call the runtime constantly (allocation, printing), and
//! values in caller-saved registers would have to be saved around each of
//! those calls. The backends keep their scratch registers for computing.

use crate::lir::{Function, Op, Terminator, Type, Value};

/// Where each value lives.
pub struct Allocation {
    /// For each value, its register: an index into the target's integer
    /// or float register list (by the value's type), or `None` for a stack
    /// slot.
    pub regs: Vec<Option<usize>>,
    /// How many registers of each list are used (the first ones), which the
    /// prologue saves and the epilogue restores.
    pub used_int: usize,
    pub used_float: usize,
}

impl Allocation {
    pub fn reg(&self, v: Value) -> Option<usize> {
        self.regs[v.0 as usize]
    }
}

/// The values an instruction reads.
fn op_uses(op: &Op) -> Vec<Value> {
    match op {
        Op::Iconst(_) | Op::Fconst(_) | Op::Alloca(_) | Op::Addr(_) => Vec::new(),
        Op::IBin(_, a, b) | Op::FBin(_, a, b) | Op::Icmp(_, a, b) | Op::Fcmp(_, a, b) => {
            vec![*a, *b]
        }
        Op::Sitofp(a) | Op::Fptosi(a) | Op::Bitcast(a) | Op::Load(_, a, _) => vec![*a],
        Op::Store(_, p, _, v) => vec![*p, *v],
        Op::Call(_, args) => args.clone(),
    }
}

/// The values a terminator reads, and the blocks it may go to.
fn term_uses(t: &Terminator) -> (Vec<Value>, Vec<usize>) {
    match t {
        Terminator::Jmp(b, args) => (args.clone(), vec![b.0 as usize]),
        Terminator::Br(c, t, ta, e, ea) => {
            let mut u = vec![*c];
            u.extend(ta);
            u.extend(ea);
            (u, vec![t.0 as usize, e.0 as usize])
        }
        Terminator::Ret(v) => (v.iter().copied().collect(), Vec::new()),
        Terminator::Unreachable => (Vec::new(), Vec::new()),
    }
}

/// Allocate `f`'s values to `int_regs` integer and `float_regs` float
/// registers.
pub fn allocate(f: &Function, int_regs: usize, float_regs: usize) -> Allocation {
    let n = f.values.len();
    let nb = f.blocks.len();
    // 1. Points, in emission order.
    let mut entry = vec![0usize; nb];
    let mut exit = vec![0usize; nb];
    let mut at = 0usize;
    for (b, block) in f.blocks.iter().enumerate() {
        entry[b] = at;
        at += 1 + block.insts.len();
        exit[b] = at;
        at += 1;
    }
    // 2. Liveness. Per block: what it reads before writing (`gen`), what it
    // writes (`kill`: its parameters and results), and its successors.
    let words = n.div_ceil(64);
    let set = |s: &mut [u64], v: Value| s[v.0 as usize / 64] |= 1 << (v.0 % 64);
    let has = |s: &[u64], i: usize| s[i / 64] >> (i % 64) & 1 == 1;
    let mut gen_ = vec![vec![0u64; words]; nb];
    let mut kill = vec![vec![0u64; words]; nb];
    let mut succs = vec![Vec::new(); nb];
    for (b, block) in f.blocks.iter().enumerate() {
        for &p in &block.params {
            set(&mut kill[b], p);
        }
        let uses = block
            .insts
            .iter()
            .map(|i| (op_uses(&i.op), i.result))
            .chain(block.term.iter().map(|t| {
                let (u, s) = term_uses(t);
                succs[b] = s;
                (u, None)
            }))
            .collect::<Vec<_>>();
        for (used, result) in uses {
            for u in used {
                if !has(&kill[b], u.0 as usize) {
                    set(&mut gen_[b], u);
                }
            }
            if let Some(r) = result {
                set(&mut kill[b], r);
            }
        }
    }
    let mut live_in = vec![vec![0u64; words]; nb];
    let mut live_out = vec![vec![0u64; words]; nb];
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..nb).rev() {
            let mut out = vec![0u64; words];
            for &s in &succs[b] {
                for (o, i) in out.iter_mut().zip(&live_in[s]) {
                    *o |= i;
                }
            }
            let inn: Vec<u64> = (0..words)
                .map(|w| gen_[b][w] | (out[w] & !kill[b][w]))
                .collect();
            if inn != live_in[b] || out != live_out[b] {
                changed = true;
                live_in[b] = inn;
                live_out[b] = out;
            }
        }
    }
    // Each value's interval: from its first point to its last.
    let mut start = vec![usize::MAX; n];
    let mut end = vec![0usize; n];
    let mut touch = |v: usize, p: usize| {
        start[v] = start[v].min(p);
        end[v] = end[v].max(p);
    };
    for (b, block) in f.blocks.iter().enumerate() {
        for &p in &block.params {
            touch(p.0 as usize, entry[b]);
        }
        for (k, inst) in block.insts.iter().enumerate() {
            let p = entry[b] + 1 + k;
            for u in op_uses(&inst.op) {
                touch(u.0 as usize, p);
            }
            if let Some(r) = inst.result {
                touch(r.0 as usize, p);
            }
        }
        if let Some(t) = &block.term {
            for u in term_uses(t).0 {
                touch(u.0 as usize, exit[b]);
            }
        }
        for v in 0..n {
            if has(&live_in[b], v) {
                touch(v, entry[b]);
            }
            if has(&live_out[b], v) {
                touch(v, exit[b]);
            }
        }
    }
    // 3. Linear scan, one register list per type.
    let mut regs: Vec<Option<usize>> = vec![None; n];
    let mut used = [0usize; 2];
    let mut order: Vec<usize> = (0..n).filter(|&v| start[v] != usize::MAX).collect();
    order.sort_by_key(|&v| (start[v], end[v]));
    let class = |v: usize| match f.values[v].ty {
        Type::I64 => 0,
        Type::F64 => 1,
    };
    let limits = [int_regs, float_regs];
    // The intervals holding a register, per class.
    let mut active: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
    for v in order {
        let c = class(v);
        if limits[c] == 0 {
            continue;
        }
        active[c].retain(|&w| end[w] >= start[v]);
        let taken: Vec<usize> = active[c].iter().filter_map(|&w| regs[w]).collect();
        if let Some(r) = (0..limits[c]).find(|r| !taken.contains(r)) {
            regs[v] = Some(r);
            active[c].push(v);
        } else if let Some(&last) = active[c].iter().max_by_key(|&&w| end[w])
            && end[last] > end[v]
        {
            // The one that ends last gives its register up.
            regs[v] = regs[last].take();
            active[c].retain(|&w| w != last);
            active[c].push(v);
        }
        if let Some(r) = regs[v] {
            used[c] = used[c].max(r + 1);
        }
    }
    Allocation {
        regs,
        used_int: used[0],
        used_float: used[1],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lir::parse::parse_module;

    fn function(src: &str) -> Function {
        parse_module(src).unwrap().funcs.remove(0)
    }

    #[test]
    fn spills_when_registers_run_out() {
        // %0, %1 and %2 are all alive at the first add: with two registers
        // one of them is in a stack slot, and %4 reuses a register freed by
        // the values that ended before it.
        let f = function(
            "func @f(%0: i64, %1: i64, %2: i64) -> i64 {
entry:
  %3 = iadd %0, %1
  %4 = iadd %3, %2
  ret %4
}",
        );
        let a = allocate(&f, 2, 0);
        let in_regs = (0..3).filter(|&v| a.regs[v].is_some()).count();
        assert_eq!(in_regs, 2, "{:?}", a.regs);
        assert!(a.regs[4].is_some(), "{:?}", a.regs);
        assert_eq!(a.used_int, 2);
    }

    #[test]
    fn values_alive_around_a_loop_keep_their_register() {
        // %1 is used after the loop, so it must not share a register with
        // the loop's counter %2, which is alive in between.
        let f = function(
            "func @f(%0: i64) -> i64 {
entry:
  %1 = iconst 7
  jmp head(%0)
head(%2: i64):
  %3 = iconst 0
  %4 = icmp eq %2, %3
  br %4, done, body
body:
  %5 = iconst 1
  %6 = isub %2, %5
  jmp head(%6)
done:
  %7 = iadd %1, %2
  ret %7
}",
        );
        let a = allocate(&f, 8, 0);
        assert!(a.regs[1].is_some() && a.regs[2].is_some());
        assert_ne!(a.regs[1], a.regs[2]);
    }
}
