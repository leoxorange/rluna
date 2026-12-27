//! AArch64 code generation from LIR (Apple arm64 calling convention).
//!
//! Values live in the callee-saved registers x19-x28 and d8-d15 where
//! `regalloc` puts them, and in 8-byte stack slots otherwise. An
//! instruction reads a value in a register directly and loads one in a
//! slot into a scratch register (x9, x10, d0, d1); it computes into the
//! result's register, or into a scratch register that is then stored.
//!
//! Frame layout:
//!
//! ```text
//!   [x29 + 16 + 8*i]   incoming stack arguments
//!   [x29 + 8]          saved x30 (return address)
//!   [x29]              saved x29
//!   saved x19..., d8..., block-argument scratch, alloca regions, value slots
//!   [sp + 8*i]         outgoing stack arguments
//! ```
//!
//! Integer arguments go in x0-x7 and float arguments in d0-d7, counted
//! separately; the rest go on the stack in 8-byte slots. Results come back
//! in x0 or d0.
//!
//! Why not every value in a register? A CPU has few registers (31 here) but
//! a function can have thousands of values; deciding which values share
//! registers is *register allocation* (see `regalloc`). The callee-saved
//! ones survive calls, so a value in one needs no saving around the
//! function's many calls into the runtime.
//!
//! Why follow the platform's calling convention exactly? Our functions call
//! `write` and `mmap` in libSystem, and dyld calls our `rt.start`. Code
//! compiled by different compilers can only call each other if they agree
//! where arguments, return values and the return address go. Apple
//! documents those rules (the "ABI") and every compiler on the platform
//! follows them.
//!
//! Every AArch64 instruction is exactly 4 bytes, and constants and offsets
//! must fit in a few bits of that word. Much of `asm.rs` deals with values
//! that do not fit (big constants, far stack slots), using the scratch
//! register x16.

pub mod asm;

use std::collections::HashMap;

use super::vector::{Plan, Step};
use crate::codegen::regalloc::{self, Allocation};
use crate::codegen::{CodeFunc, Cpu, Simd, import_symbol};
use crate::lir::{
    BlockId, FBinOp, FCond, Function, IBinOp, ICond, MemTy, Module, Op, Terminator, Type, Value,
};
use asm::*;

impl From<FBinOp> for FAlu {
    fn from(op: FBinOp) -> Self {
        match op {
            FBinOp::Add => FAlu::Add,
            FBinOp::Sub => FAlu::Sub,
            FBinOp::Mul => FAlu::Mul,
            FBinOp::Div => FAlu::Div,
        }
    }
}

pub fn compile_module(m: &Module) -> Vec<CodeFunc> {
    compile_for(m, Cpu::default())
}

pub fn compile_for(m: &Module, cpu: Cpu) -> Vec<CodeFunc> {
    let externs: HashMap<&str, ()> = m.externs.iter().map(|e| (e.name.as_str(), ())).collect();
    m.funcs
        .iter()
        .map(|f| compile_function(&crate::lir::legalize(f), &externs, cpu))
        .collect()
}

/// Where a value in a register lives.
#[derive(Clone, Copy, PartialEq)]
enum Home {
    X(X),
    D(D),
}

/// Where an argument is passed. The same classification is used both for
/// calls we make and for our own parameters, so caller and callee always
/// agree.
#[derive(Clone, Copy)]
enum ArgLoc {
    X(X),
    D(D),
    /// Index of the 8-byte stack slot.
    Stack(i32),
}

fn classify(types: impl Iterator<Item = Type>) -> Vec<ArgLoc> {
    let (mut ints, mut floats, mut stack) = (0u8, 0u8, 0i32);
    types
        .map(|t| match t {
            Type::I64 if ints < 8 => {
                ints += 1;
                ArgLoc::X(X(ints - 1))
            }
            Type::F64 if floats < 8 => {
                floats += 1;
                ArgLoc::D(D(floats - 1))
            }
            _ => {
                stack += 1;
                ArgLoc::Stack(stack - 1)
            }
        })
        .collect()
}

/// The stack frame: the function's private memory, reserved on entry by
/// moving `sp` down and released on return by moving it back.
///
/// All offsets are sp-relative and non-negative. The `ldr`/`str` encodings
/// with a positive scaled offset reach 32 KiB from `sp` in one instruction,
/// while negative offsets from x29 reach only 256 bytes.
struct Frame {
    /// The stack slot of each value that is not in a register.
    slots: Vec<i32>,
    allocas: HashMap<Value, i32>,
    scratch: i32,
    /// Where the callee-saved registers the function uses are saved.
    saved: i32,
    size: i32,
}

/// The registers `regalloc` hands out: callee-saved, so calls keep them.
const INT_REGS: u8 = 10; // x19..x28
const FLOAT_REGS: u8 = 8; // d8..d15

/// Decide the frame layout before emitting any code, because the prologue
/// (the first instructions) must already know the total size.
fn layout(f: &Function, alloc: &Allocation) -> Frame {
    // Outgoing arguments must sit at the very bottom of the frame, at
    // [sp + 0...], because that is where the callee looks for them (just
    // above its own frame). One area sized for the largest call is reused
    // by all calls.
    let mut outgoing = 0i32;
    let mut max_block_args = 0usize;
    for b in &f.blocks {
        for inst in &b.insts {
            if let Op::Call(_, args) | Op::CallPtr(_, args) = &inst.op {
                let stack = classify(args.iter().map(|&a| f.value_ty(a)))
                    .iter()
                    .filter(|l| matches!(l, ArgLoc::Stack(_)))
                    .count();
                outgoing = outgoing.max(8 * stack as i32);
            }
        }
        match &b.term {
            Some(Terminator::Jmp(_, a)) => max_block_args = max_block_args.max(a.len()),
            Some(Terminator::Br(_, _, a, _, c)) => {
                max_block_args = max_block_args.max(a.len().max(c.len()))
            }
            _ => {}
        }
    }
    let mut offset = outgoing;
    let mut slots = Vec::with_capacity(f.values.len());
    for v in 0..f.values.len() {
        slots.push(offset);
        if alloc.regs[v].is_none() {
            offset += 8;
        }
    }
    let mut allocas = HashMap::new();
    for b in &f.blocks {
        for inst in &b.insts {
            if let Op::Alloca(n) = &inst.op {
                allocas.insert(inst.result.unwrap(), offset);
                offset += ((*n as i32) + 7) & !7;
            }
        }
    }
    let scratch = offset;
    offset += 8 * max_block_args as i32;
    let saved = offset;
    offset += 8 * (alloc.used_int + alloc.used_float) as i32;
    Frame {
        slots,
        allocas,
        scratch,
        saved,
        // The ABI requires sp to be a multiple of 16 at all times; on
        // AArch64 the hardware itself faults on a misaligned sp access.
        size: (offset + 15) & !15,
    }
}

struct Emitter<'a> {
    f: &'a Function,
    alloc: Allocation,
    cpu: Cpu,
    frame: Frame,
    a: Asm,
    labels: Vec<Label>,
    externs: &'a HashMap<&'a str, ()>,
}

fn compile_function(f: &Function, externs: &HashMap<&str, ()>, cpu: Cpu) -> CodeFunc {
    let alloc = regalloc::allocate(f, INT_REGS as usize, FLOAT_REGS as usize);
    let frame = layout(f, &alloc);
    let mut e = Emitter {
        f,
        alloc,
        cpu,
        frame,
        a: Asm::default(),
        labels: Vec::new(),
        externs,
    };
    // One label per block, created up front: a jump may target a block that
    // has not been emitted yet (forward jump), so its address is unknown
    // until later. Labels record the jump and patch it in
    // `resolve_labels`, once every block's position is known.
    e.labels = f.blocks.iter().map(|_| e.a.new_label()).collect();
    e.a.comment(format!("func {}", f.name));
    e.prologue();
    for (i, block) in f.blocks.iter().enumerate() {
        e.a.bind(e.labels[i]);
        e.a.comment(format!("block {}", block.name));
        let mut code = block.insts.as_slice();
        while let Some((inst, rest)) = code.split_first() {
            if cpu.simd != Simd::Scalar
                && let Some(p) = super::vector::pair(code, &e.alloc.uses)
            {
                e.ld(X9, p.left);
                e.ld(X10, p.right);
                e.a.neon_mem(0, X9, false);
                e.a.neon_mem(1, X10, false);
                e.a.neon_op(p.op.into(), 0, 1);
                e.std(p.low, D(0));
                e.a.high_double();
                e.std(p.high, D(0));
                code = &code[6..];
            } else {
                e.inst(inst.result, &inst.op);
                code = rest;
            }
        }
        e.terminator(block.term.as_ref().expect("block without terminator"), i);
    }
    e.a.resolve_labels();
    CodeFunc {
        name: f.name.clone(),
        code: e.a.code,
        relocs: e.a.relocs,
        listing: e.a.listing,
    }
}

impl<'a> Emitter<'a> {
    fn slot(&self, v: Value) -> i32 {
        self.frame.slots[v.0 as usize]
    }

    fn ty(&self, v: Value) -> Type {
        self.f.value_ty(v)
    }

    /// Where `v` lives: its register (an integer or a float one, by its
    /// type), or `None` for its stack slot.
    fn home(&self, v: Value) -> Option<Home> {
        self.alloc.reg(v).map(|r| match self.ty(v) {
            Type::F64 => Home::D(D(8 + r as u8)),
            _ => Home::X(X(19 + r as u8)),
        })
    }

    /// The bits of `v` into the integer register `r`.
    fn ld(&mut self, r: X, v: Value) {
        match self.home(v) {
            Some(Home::X(x)) if x != r => self.a.mov(r, x),
            Some(Home::X(_)) => {}
            Some(Home::D(d)) => self.a.fmov_xd(r, d),
            None => {
                let s = self.slot(v);
                self.a.mem(Mem::LdrX, r, SP, s);
            }
        }
    }

    /// The bits of the integer register `r` into `v`.
    fn st(&mut self, v: Value, r: X) {
        match self.home(v) {
            Some(Home::X(x)) if x != r => self.a.mov(x, r),
            Some(Home::X(_)) => {}
            Some(Home::D(d)) => self.a.fmov_dx(d, r),
            None => {
                let s = self.slot(v);
                self.a.mem(Mem::StrX, r, SP, s);
            }
        }
    }

    /// The bits of `v` into the float register `d`.
    fn ldd(&mut self, d: D, v: Value) {
        match self.home(v) {
            Some(Home::D(h)) if h != d => self.a.fmov_dd(d, h),
            Some(Home::D(_)) => {}
            Some(Home::X(x)) => self.a.fmov_dx(d, x),
            None => {
                let s = self.slot(v);
                self.a.ldr_d(d, SP, s);
            }
        }
    }

    /// The bits of the float register `d` into `v`.
    fn std(&mut self, v: Value, d: D) {
        match self.home(v) {
            Some(Home::D(h)) if h != d => self.a.fmov_dd(h, d),
            Some(Home::D(_)) => {}
            Some(Home::X(x)) => self.a.fmov_xd(x, d),
            None => {
                let s = self.slot(v);
                self.a.str_d(d, SP, s);
            }
        }
    }

    /// An integer register holding `v`: its own, or `scratch` loaded with it.
    fn src(&mut self, v: Value, scratch: X) -> X {
        match self.home(v) {
            Some(Home::X(x)) => x,
            _ => {
                self.ld(scratch, v);
                scratch
            }
        }
    }

    /// The register to compute `v` into: its own, or `scratch` (then
    /// stored by `done`).
    fn out(&self, v: Value, scratch: X) -> X {
        match self.home(v) {
            Some(Home::X(x)) => x,
            _ => scratch,
        }
    }

    fn done(&mut self, v: Value, r: X) {
        self.st(v, r);
    }

    /// A float register holding `v`, like `src`.
    fn srcd(&mut self, v: Value, scratch: D) -> D {
        match self.home(v) {
            Some(Home::D(d)) => d,
            _ => {
                self.ldd(scratch, v);
                scratch
            }
        }
    }

    fn outd(&self, v: Value, scratch: D) -> D {
        match self.home(v) {
            Some(Home::D(d)) => d,
            _ => scratch,
        }
    }

    /// Function entry. `bl` put the return address in x30 (the link
    /// register), and our own calls will overwrite x30, so it is saved on
    /// the stack together with the caller's frame pointer x29. x29 then
    /// points at this pair, which forms a linked list of frames that
    /// debuggers and crash reports follow to print a backtrace.
    fn prologue(&mut self) {
        self.a.push_frame();
        self.a.add_imm(FP, SP, 0);
        if self.frame.size > 0 {
            self.a.add_imm(SP, SP, -(self.frame.size as i64));
        }
        // The callee-saved registers this function uses belong to its
        // caller: keep their values, to give back in the epilogue.
        for (k, home) in self.saved_regs().into_iter().enumerate() {
            let at = self.frame.saved + 8 * k as i32;
            match home {
                Home::X(x) => self.a.mem(Mem::StrX, x, SP, at),
                Home::D(d) => self.a.str_d(d, SP, at),
            }
        }
        // Arguments arrive in registers, which the first call would
        // overwrite. Copy them into their slots right away.
        let params = self.f.blocks[0].params.clone();
        let locs = classify(params.iter().map(|&p| self.ty(p)));
        for (&p, loc) in params.iter().zip(locs) {
            match loc {
                ArgLoc::X(r) => self.st(p, r),
                ArgLoc::D(d) => self.std(p, d),
                ArgLoc::Stack(i) => {
                    self.a.mem(Mem::LdrX, X9, FP, 16 + 8 * i);
                    self.st(p, X9);
                }
            }
        }
    }

    /// Undo the prologue: `mov sp, x29` drops the whole frame at once
    /// (whatever its size), then restore x29/x30 and `ret` jumps to x30.
    fn epilogue(&mut self) {
        for (k, home) in self.saved_regs().into_iter().enumerate() {
            let at = self.frame.saved + 8 * k as i32;
            match home {
                Home::X(x) => self.a.mem(Mem::LdrX, x, SP, at),
                Home::D(d) => self.a.ldr_d(d, SP, at),
            }
        }
        self.a.add_imm(SP, FP, 0);
        self.a.pop_frame();
        self.a.ret();
    }

    /// The callee-saved registers the function uses, which it saves.
    fn saved_regs(&self) -> Vec<Home> {
        let ints = (0..self.alloc.used_int).map(|r| Home::X(X(19 + r as u8)));
        let floats = (0..self.alloc.used_float).map(|r| Home::D(D(8 + r as u8)));
        ints.chain(floats).collect()
    }

    // x9..11 point at the first unprocessed doubles. x12 counts
    // the scalar remainder, x13 counts full pairs. All are volatile.
    fn float_map(&mut self, m: Plan) {
        for (reg, val) in [(X9, Some(m.src)), (X10, Some(m.dst)), (X(11), m.other)] {
            if let Some(v) = val {
                self.ld(reg, v);
                self.a.add_imm(reg, reg, 8);
            }
        }
        self.ld(X(12), m.len);
        for &(r, v) in &m.constants {
            self.ldd(D(r), v);
        }
        if self.cpu.simd != Simd::Scalar {
            let head = self.a.new_label();
            let tail = self.a.new_label();
            self.a.mov_imm(X(14), 1);
            self.a.alu(Alu::Lsr, X(13), X(12), X(14));
            self.a.alu(Alu::And, X(12), X(12), X(14));
            self.a.cbz(X(13), false, tail);
            for &(r, _) in &m.constants {
                self.a.neon_dup(r);
            }
            // Consume an odd pair first, then process two pairs per trip.
            let short = m.steps.len() <= 8;
            if short {
                self.a.alu(Alu::And, X(15), X(13), X(14));
                self.a.cbz(X(15), false, head);
                self.map_step(&m, true);
                self.a.add_imm(X(13), X(13), -1);
                self.a.cbz(X(13), false, tail);
            }
            self.a.bind(head);
            self.map_step(&m, true);
            if short {
                self.map_step(&m, true);
            }
            self.a.add_imm(X(13), X(13), if short { -2 } else { -1 });
            self.a.cbz(X(13), true, head);
            self.a.bind(tail);
        }
        let scalar = self.a.new_label();
        let end = self.a.new_label();
        self.a.cbz(X(12), false, end);
        self.a.bind(scalar);
        self.map_step(&m, false);
        self.a.add_imm(X(12), X(12), -1);
        self.a.cbz(X(12), true, scalar);
        self.a.bind(end);
    }

    fn map_step(&mut self, m: &Plan, packed: bool) {
        let mut dst = 0;
        for step in &m.steps {
            match *step {
                Step::Input(r) if packed => self.a.neon_mem(r, X9, false),
                Step::Input(r) => self.a.ldr_d(D(r), X9, 0),
                Step::Other if packed => self.a.neon_mem(1, X(11), false),
                Step::Other => self.a.ldr_d(D(1), X(11), 0),
                Step::Copy(d, r) if packed => self.a.neon_copy(d, r),
                Step::Copy(d, r) => self.a.fmov_dd(D(d), D(r)),
                Step::Fma if packed => {
                    self.a.neon_madd();
                    dst = 3;
                }
                Step::Fma => self.a.scalar_madd(),
                Step::Sqrt(d) if packed => self.a.neon_sqrt(d),
                Step::Sqrt(d) => self.a.fsqrt(D(d), D(d)),
                Step::Binary(op, d, r) => {
                    let op = op.into();
                    if packed {
                        self.a.neon_op(op, d, r);
                    } else {
                        self.a.falu(op, D(d), D(d), D(r));
                    }
                }
            }
        }
        if packed {
            self.a.neon_mem(dst, X10, true);
        } else {
            self.a.str_d(D(dst), X10, 0);
        }
        self.advance_map(m.other.is_some(), if packed { 16 } else { 8 });
    }

    fn advance_map(&mut self, array: bool, bytes: i64) {
        self.a.add_imm(X9, X9, bytes);
        self.a.add_imm(X10, X10, bytes);
        if array {
            self.a.add_imm(X(11), X(11), bytes);
        }
    }

    fn inst(&mut self, result: Option<Value>, op: &Op) {
        let d = result;
        match op {
            Op::Iconst(c) => {
                let r = self.out(d.unwrap(), X9);
                self.a.mov_imm(r, *c);
                self.done(d.unwrap(), r);
            }
            // There is no instruction that loads an arbitrary f64 constant.
            // But the slot is just 8 bytes of memory: store the float's
            // bit pattern as an integer, and later `ldr d0` reads it back
            // as the float.
            Op::Fconst(c) => {
                self.a.mov_imm(X9, c.to_bits() as i64);
                self.st(d.unwrap(), X9);
            }
            Op::IBin(op, x, y) => {
                let (xs, ys) = (self.src(*x, X9), self.src(*y, X10));
                let r = self.out(d.unwrap(), X9);
                let alu = match op {
                    IBinOp::Add => Alu::Add,
                    IBinOp::Sub => Alu::Sub,
                    IBinOp::Mul => Alu::Mul,
                    IBinOp::And => Alu::And,
                    IBinOp::Or => Alu::Orr,
                    IBinOp::Xor => Alu::Eor,
                    IBinOp::Shl => Alu::Lsl,
                    IBinOp::Shr => Alu::Lsr,
                    IBinOp::SMin | IBinOp::SMax => {
                        self.a.cmp(xs, ys);
                        self.a.csel(
                            r,
                            xs,
                            ys,
                            if *op == IBinOp::SMin {
                                Cond::Lt
                            } else {
                                Cond::Gt
                            },
                        );
                        self.done(d.unwrap(), r);
                        return;
                    }
                    IBinOp::Sar => Alu::Asr,
                    IBinOp::SDiv | IBinOp::SRem => Alu::Sdiv,
                    IBinOp::UDiv | IBinOp::URem => Alu::Udiv,
                };
                // AArch64 has no remainder instruction (x86's `idiv` gives
                // both quotient and remainder). Compute it from the
                // quotient: a % b = a - (a / b) * b, which `msub` does in
                // one instruction.
                if matches!(op, IBinOp::SRem | IBinOp::URem) {
                    // x - (x / y) * y
                    self.a.alu(alu, X16, xs, ys);
                    self.a.msub(r, X16, ys, xs);
                } else {
                    self.a.alu(alu, r, xs, ys);
                }
                self.done(d.unwrap(), r);
            }
            Op::FBin(op, x, y) => {
                let (xs, ys) = (self.srcd(*x, D(0)), self.srcd(*y, D(1)));
                let r = self.outd(d.unwrap(), D(0));
                let falu = (*op).into();
                self.a.falu(falu, r, xs, ys);
                self.std(d.unwrap(), r);
            }
            Op::Icmp(c, x, y) => {
                let (xs, ys) = (self.src(*x, X9), self.src(*y, X10));
                // `cmp` subtracts and sets the condition flags (N, Z, C, V);
                // `cset` turns one flag condition into 0 or 1. Signed and
                // unsigned comparisons read different flags, which is why
                // `slt` maps to `lt` but `ult` to `lo`.
                self.a.cmp(xs, ys);
                let cc = match c {
                    ICond::Eq => Cond::Eq,
                    ICond::Ne => Cond::Ne,
                    ICond::Slt => Cond::Lt,
                    ICond::Sle => Cond::Le,
                    ICond::Sgt => Cond::Gt,
                    ICond::Sge => Cond::Ge,
                    ICond::Ult => Cond::Lo,
                    ICond::Ule => Cond::Ls,
                    ICond::Ugt => Cond::Hi,
                    ICond::Uge => Cond::Hs,
                };
                let r = self.out(d.unwrap(), X9);
                self.a.cset(r, cc);
                self.done(d.unwrap(), r);
            }
            Op::Fcmp(c, x, y) => {
                let (xs, ys) = (self.srcd(*x, D(0)), self.srcd(*y, D(1)));
                self.a.fcmp(xs, ys);
                // Unordered (NaN) sets C and V: these conditions are false
                // for it, except `ne`, which is true.
                let cc = match c {
                    FCond::Eq => Cond::Eq,
                    FCond::Ne => Cond::Ne,
                    FCond::Lt => Cond::Mi,
                    FCond::Le => Cond::Ls,
                    FCond::Gt => Cond::Gt,
                    FCond::Ge => Cond::Ge,
                };
                let r = self.out(d.unwrap(), X9);
                self.a.cset(r, cc);
                self.done(d.unwrap(), r);
            }
            Op::FMadd(a, b, c) => {
                self.ldd(D(0), *a);
                self.ldd(D(1), *b);
                self.ldd(D(2), *c);
                if self.cpu.contract {
                    self.a.scalar_madd();
                } else {
                    self.a.falu(FAlu::Mul, D(0), D(0), D(1));
                    self.a.falu(FAlu::Add, D(0), D(0), D(2));
                }
                self.std(d.unwrap(), D(0));
            }
            Op::FMap(m) => self.float_map(Plan::simple(
                *m,
                self.ty(m.rhs) == Type::I64,
                self.cpu.contract,
            )),
            Op::Kernel(k) => self.float_map(Plan::expression(k)),
            Op::FloorInt(x) => {
                let src = self.srcd(*x, D(0));
                self.a.fcvtms(X9, src);
                self.st(d.unwrap(), X9);
            }
            Op::FSqrt(x) => {
                let src = self.srcd(*x, D(0));
                self.a.fsqrt(D(0), src);
                self.std(d.unwrap(), D(0));
            }
            Op::Sitofp(x) => {
                self.ld(X9, *x);
                self.a.scvtf(D(0), X9);
                self.std(d.unwrap(), D(0));
            }
            Op::Fptosi(x) => {
                self.ldd(D(0), *x);
                self.a.fcvtzs(X9, D(0));
                self.st(d.unwrap(), X9);
            }
            // In memory, an i64 and an f64 are both just 8 bytes, so
            // reinterpreting one as the other is a plain copy between slots.
            Op::Cast(crate::lir::Cast::Fptrunc, x) => {
                self.ldd(D(0), *x);
                self.a.convert_single(true);
                self.a.fmov_xd(X9, D(0));
                self.st(d.unwrap(), X9);
            }
            Op::Cast(crate::lir::Cast::Fpext, x) => {
                self.ld(X9, *x);
                self.a.fmov_dx(D(0), X9);
                self.a.convert_single(false);
                self.std(d.unwrap(), D(0));
            }
            Op::Pack(..) | Op::Extract(..) | Op::Cast(..) => unreachable!("unlegalized operation"),
            Op::Bitcast(x) => {
                self.ld(X9, *x);
                self.st(d.unwrap(), X9);
            }
            Op::Load(t, p, off) => {
                let ps = self.src(*p, X9);
                // (An f64 is loaded as its bits, into a float's home below.)
                let r = match self.ty(d.unwrap()) {
                    Type::F64 => X9,
                    _ => self.out(d.unwrap(), X9),
                };
                let m = match t {
                    MemTy::Typed(_) => unreachable!("unlegalized memory type"),
                    MemTy::U8 => Mem::LdrB,
                    MemTy::I64 | MemTy::F64 => Mem::LdrX,
                };
                self.a.mem(m, r, ps, *off);
                self.done(d.unwrap(), r);
            }
            Op::Store(t, p, off, v) => {
                let ps = self.src(*p, X9);
                let vs = match self.ty(*v) {
                    Type::I64 => self.src(*v, X10),
                    Type::F64 => {
                        self.ld(X10, *v);
                        X10
                    }
                    _ => unreachable!("unlegalized argument"),
                };
                let m = match t {
                    MemTy::Typed(_) => unreachable!("unlegalized memory type"),
                    MemTy::U8 => Mem::StrB,
                    MemTy::I64 | MemTy::F64 => Mem::StrX,
                };
                self.a.mem(m, vs, ps, *off);
            }
            Op::Alloca(_) => {
                let r = d.unwrap();
                let off = self.frame.allocas[&r];
                self.a.add_imm(X9, SP, off as i64);
                self.st(r, X9);
            }
            Op::Addr(sym) => {
                let sym = if self.externs.contains_key(sym.as_str()) {
                    import_symbol(sym)
                } else {
                    sym.clone()
                };
                self.a.adr_symbol(X9, &sym);
                self.st(d.unwrap(), X9);
            }
            // A call: put each argument where the convention says, branch,
            // and fetch the result from x0/d0. Every value lives in memory,
            // so filling x0-x7 cannot clobber anything we still need.
            Op::Call(_, args) | Op::CallPtr(_, args) => {
                let locs = classify(args.iter().map(|&a| self.ty(a)));
                for (&arg, loc) in args.iter().zip(&locs) {
                    match *loc {
                        ArgLoc::X(r) => self.ld(r, arg),
                        ArgLoc::D(dr) => self.ldd(dr, arg),
                        ArgLoc::Stack(i) => {
                            self.ld(X9, arg);
                            self.a.mem(Mem::StrX, X9, SP, 8 * i);
                        }
                    }
                }
                // Our own functions are in the same executable, within
                // `bl`'s ±128 MiB reach. A library function may be anywhere
                // in memory, so load its address from the GOT and branch to
                // the register (`blr`).
                match op {
                    Op::CallPtr(ptr, _) => {
                        self.ld(X16, *ptr);
                        self.a.blr(X16);
                    }
                    Op::Call(name, _) if self.externs.contains_key(name.as_str()) => {
                        self.a.load_symbol(X16, &import_symbol(name));
                        self.a.blr(X16);
                    }
                    Op::Call(name, _) => self.a.bl(name),
                    _ => unreachable!(),
                }
                if let Some(r) = d {
                    match self.ty(r) {
                        Type::F64 => self.std(r, D(0)),
                        _ => self.st(r, X0),
                    }
                }
            }
        }
    }

    /// Copy branch arguments into the target block's parameters. Goes through
    /// a scratch area so arguments may freely refer to the parameters.
    ///
    /// Example of the problem: in a block `loop(%x, %y)` that swaps its two
    /// parameters with `jmp loop(%y, %x)`, copying directly would set
    /// %x = %y and then %y = %x, which is now the *new* %x, so the old %x is
    /// lost. Copying all arguments out first, then all in, is the simple
    /// fix. This is the "parallel copy" problem of leaving SSA form.
    fn block_args(&mut self, target: BlockId, args: &[Value]) {
        let params = self.f.blocks[target.0 as usize].params.clone();
        if args.len() == 1 {
            self.ld(X9, args[0]);
            self.st(params[0], X9);
            return;
        }
        for (i, &arg) in args.iter().enumerate() {
            self.ld(X9, arg);
            self.a
                .mem(Mem::StrX, X9, SP, self.frame.scratch + 8 * i as i32);
        }
        for (i, &p) in params.iter().enumerate() {
            self.a
                .mem(Mem::LdrX, X9, SP, self.frame.scratch + 8 * i as i32);
            self.st(p, X9);
        }
    }

    /// Blocks are emitted in order, so a jump to the very next block can be
    /// left out: execution simply "falls through" into it.
    fn jump_to(&mut self, target: BlockId, current: usize) {
        if target.0 as usize != current + 1 {
            self.a.b(self.labels[target.0 as usize]);
        }
    }

    fn terminator(&mut self, t: &Terminator, current: usize) {
        match t {
            Terminator::Jmp(target, args) => {
                self.block_args(*target, args);
                self.jump_to(*target, current);
            }
            // A conditional branch can only jump or fall through; it cannot
            // copy block arguments on the way. So the copying for the edge
            // that has arguments is done on the fall-through path, and when
            // both edges have arguments, an extra label is made for the
            // else-edge's copies.
            Terminator::Br(c, then, then_args, els, else_args) => {
                let cs = self.src(*c, X9);
                if then_args.is_empty() {
                    self.a.cbz(cs, true, self.labels[then.0 as usize]);
                    self.block_args(*els, else_args);
                    self.jump_to(*els, current);
                } else if else_args.is_empty() {
                    self.a.cbz(cs, false, self.labels[els.0 as usize]);
                    self.block_args(*then, then_args);
                    self.jump_to(*then, current);
                } else {
                    let else_edge = self.a.new_label();
                    self.a.cbz(cs, false, else_edge);
                    self.block_args(*then, then_args);
                    self.a.b(self.labels[then.0 as usize]);
                    self.a.bind(else_edge);
                    self.block_args(*els, else_args);
                    self.jump_to(*els, current);
                }
            }
            Terminator::Ret(v) => {
                if let Some(v) = v {
                    match self.ty(*v) {
                        Type::F64 => self.ldd(D(0), *v),
                        _ => self.ld(X0, *v),
                    }
                }
                self.epilogue();
            }
            Terminator::Unreachable => self.a.brk(),
        }
    }
}
