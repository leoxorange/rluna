//! x86-64 code generation from LIR (Windows x64 and System V).
//!
//! Persistent values use callee-saved integer registers and xmm6..15.
//! Spills use 8-byte stack slots. Scratch registers are caller-saved.
//!
//! Windows frame layout (rbp-relative, growing down):
//!
//! ```text
//!   [rbp + 16 + 8*i]   incoming stack arguments (i >= 4)
//!   [rbp + 8]          return address
//!   [rbp]              saved rbp
//!   value slots, alloca regions, block-argument scratch, saved registers
//!   outgoing stack arguments, then 32 bytes of shadow space at [rsp]
//! ```
//!
//! Compare with the AArch64 backend: the LIR → machine mapping is the same
//! idea, and the differences come from the CPU and the platform's rules.
//!
//! - x86 instructions mostly have two operands, the first also being the
//!   destination (`add rax, rcx` means rax += rcx), and they vary in length
//!   from 1 to 15 bytes.
//! - `call` pushes the return address on the stack (AArch64 puts it in a
//!   register), which is why incoming arguments start at rbp + 16.
//! - The Windows x64 convention assigns argument registers by *position*
//!   (argument 2 goes in rdx or xmm1, whatever argument 1 was), and the
//!   caller must reserve 32 bytes of "shadow space" where the callee may
//!   spill its four register arguments.

pub mod asm;

use std::collections::HashMap;

use super::vector::{Plan, Step};
use crate::codegen::regalloc::{self, Allocation};
use crate::codegen::{CodeFunc, Cpu, Simd, import_symbol};
use crate::lir::{
    FBinOp, FCond, Function, IBinOp, ICond, MemTy, Module, Op, Terminator, Type, Value,
};
use asm::*;

impl From<FBinOp> for Sse {
    fn from(op: FBinOp) -> Self {
        match op {
            FBinOp::Add => Sse::Add,
            FBinOp::Sub => Sse::Sub,
            FBinOp::Mul => Sse::Mul,
            FBinOp::Div => Sse::Div,
        }
    }
}

pub fn compile_module(m: &Module) -> Vec<CodeFunc> {
    compile_for(m, Cpu::default())
}

pub fn compile_for(m: &Module, cpu: Cpu) -> Vec<CodeFunc> {
    compile_abi(m, cpu, false)
}

pub fn compile_sysv(m: &Module, cpu: Cpu) -> Vec<CodeFunc> {
    compile_abi(m, cpu, true)
}

fn compile_abi(m: &Module, cpu: Cpu, sysv: bool) -> Vec<CodeFunc> {
    let externs: HashMap<&str, ()> = m.externs.iter().map(|e| (e.name.as_str(), ())).collect();
    m.funcs
        .iter()
        .map(|f| compile_function(&crate::lir::legalize(f), &externs, cpu, sysv))
        .collect()
}

// System V counts integer and floating-point arguments independently.
// Only overflow arguments occupy stack slots, in source order.
#[derive(Default)]
struct SysvArgs {
    integer: usize,
    float: u8,
    stack: i32,
}

enum Arg {
    Integer(Reg),
    Float(Xmm),
    Stack(i32),
}

impl SysvArgs {
    fn next(&mut self, ty: Type) -> Arg {
        const REGS: [Reg; 6] = [Reg(7), Reg(6), RDX, RCX, R8, R9];
        if ty == Type::F64 {
            if self.float < 8 {
                self.float += 1;
                return Arg::Float(Xmm(self.float - 1));
            }
        } else if self.integer < REGS.len() {
            self.integer += 1;
            return Arg::Integer(REGS[self.integer - 1]);
        }
        self.stack += 8;
        Arg::Stack(self.stack - 8)
    }
}

struct Frame {
    /// The stack slot of each value that is not in a register.
    slots: Vec<i32>,
    allocas: HashMap<Value, i32>,
    scratch: i32,
    /// Where the callee-saved registers the function uses are saved.
    saved: i32,
    saved_xmm: i32,
    size: i32,
}

/// The registers `regalloc` hands out: callee-saved in the Windows x64
/// convention, so calls keep them.
const SAVED_REGS: [Reg; 7] = [
    Reg(3),  // rbx
    Reg(12), // r12
    Reg(13), // r13
    Reg(14), // r14
    Reg(15), // r15
    Reg(6),  // rsi (Windows only)
    Reg(7),  // rdi (Windows only)
];

fn layout(f: &Function, alloc: &Allocation, sysv: bool) -> Frame {
    let mut offset = 0i32;
    let mut slots = Vec::with_capacity(f.values.len());
    for v in 0..f.values.len() {
        if alloc.regs[v].is_none() {
            offset += 8;
        }
        slots.push(-offset);
    }
    let mut allocas = HashMap::new();
    let mut outgoing = if sysv { 0 } else { 32 };
    let mut max_block_args = 0usize;
    for b in &f.blocks {
        for inst in &b.insts {
            match &inst.op {
                Op::Alloca(n) => {
                    offset += ((*n as i32) + 7) & !7;
                    allocas.insert(inst.result.unwrap(), -offset);
                }
                Op::Call(_, args) | Op::CallPtr(_, args) => {
                    let bytes = if sysv {
                        let mut abi = SysvArgs::default();
                        for &v in args {
                            abi.next(f.value_ty(v));
                        }
                        abi.stack
                    } else {
                        // Windows reserves at least four slots for shadow space.
                        8 * args.len() as i32
                    };
                    outgoing = outgoing.max(bytes);
                }
                _ => {}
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
    offset += 8 * max_block_args as i32;
    let scratch = -offset;
    offset += 8 * alloc.used_int as i32;
    let saved = -offset;
    offset += 16 * alloc.used_float as i32;
    let saved_xmm = -offset;
    // The ABI requires rsp to be 16-byte aligned at every `call`. On entry
    // rsp is 8 off (the return address was pushed); `push rbp` fixes that,
    // so the frame size itself must be a multiple of 16.
    let size = (offset + outgoing + 15) & !15;
    Frame {
        slots,
        allocas,
        scratch,
        saved,
        saved_xmm,
        size,
    }
}

struct Emitter<'a> {
    sysv: bool,
    f: &'a Function,
    alloc: Allocation,
    cpu: Cpu,
    frame: Frame,
    a: Asm,
    labels: Vec<Label>,
    externs: &'a HashMap<&'a str, ()>,
}

fn compile_function(f: &Function, externs: &HashMap<&str, ()>, cpu: Cpu, sysv: bool) -> CodeFunc {
    // SysV has five allocatable nonvolatile GPRs and no nonvolatile XMMs.
    let alloc = if sysv {
        regalloc::allocate(f, 5, 0)
    } else {
        regalloc::allocate(f, SAVED_REGS.len(), 10)
    };
    let frame = layout(f, &alloc, sysv);
    let mut e = Emitter {
        sysv,
        f,
        alloc,
        cpu,
        frame,
        a: Asm::default(),
        labels: Vec::new(),
        externs,
    };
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
                e.ld(RAX, p.left);
                e.ld(RCX, p.right);
                e.a.packed_mem(2, 0, RAX, false);
                e.a.packed_mem(2, 1, RCX, false);
                e.a.packed_op(2, p.op.into(), 0, 1);
                e.stx(p.low, Xmm(0));
                e.a.high_double();
                e.stx(p.high, Xmm(0));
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

    fn xmm(&self, v: Value) -> Option<Xmm> {
        if self.ty(v) == Type::F64 {
            self.alloc.reg(v).map(|i| Xmm(6 + i as u8))
        } else {
            None
        }
    }

    // Block arguments, constants, bitcasts and stack arguments pass raw bits.
    fn ld(&mut self, r: Reg, v: Value) {
        if let Some(x) = self.xmm(v) {
            self.a.movq(x, r, false);
        } else if let Some(i) = self.alloc.reg(v) {
            self.a.mov_rr(r, SAVED_REGS[i]);
        } else {
            self.a.load(r, RBP, self.slot(v));
        }
    }
    fn st(&mut self, v: Value, r: Reg) {
        if let Some(x) = self.xmm(v) {
            self.a.movq(x, r, true);
        } else if let Some(i) = self.alloc.reg(v) {
            self.a.mov_rr(SAVED_REGS[i], r);
        } else {
            self.a.store(RBP, self.slot(v), r);
        }
    }
    fn ldx(&mut self, x: Xmm, v: Value) {
        if let Some(h) = self.xmm(v) {
            self.a.mov_xmm(x, h);
        } else {
            self.a.load_sd(x, RBP, self.slot(v));
        }
    }
    fn stx(&mut self, v: Value, x: Xmm) {
        if let Some(h) = self.xmm(v) {
            self.a.mov_xmm(h, x);
        } else {
            self.a.store_sd(RBP, self.slot(v), x);
        }
    }
    fn srcx(&mut self, v: Value, scratch: Xmm) -> Xmm {
        self.xmm(v).unwrap_or_else(|| {
            self.ldx(scratch, v);
            scratch
        })
    }
    fn preserve_xmm(&mut self, restore: bool) {
        for k in 0..self.alloc.used_float {
            self.a.save_xmm(
                Xmm(6 + k as u8),
                self.frame.saved_xmm + 16 * k as i32,
                restore,
            );
        }
    }

    /// Function entry: save the caller's rbp, make rbp point at our frame
    /// (a fixed reference while rsp moves), reserve the frame, and copy the
    /// register arguments into their slots before any call overwrites them.
    fn prologue(&mut self) {
        self.a.push_rbp();
        self.a.mov_rr(RBP, RSP);
        if self.frame.size > 0 {
            self.a.sub_rsp(self.frame.size);
        }
        // The callee-saved registers this function uses belong to its
        // caller: keep their values, to give back in the epilogue.
        for (k, &r) in SAVED_REGS[..self.alloc.used_int].iter().enumerate() {
            self.a.store(RBP, self.frame.saved + 8 * k as i32, r);
        }
        self.preserve_xmm(false);
        let params = self.f.blocks[0].params.clone();
        let mut sysv = SysvArgs::default();
        for (i, &p) in params.iter().enumerate() {
            if self.sysv {
                match sysv.next(self.ty(p)) {
                    Arg::Integer(r) => self.st(p, r),
                    Arg::Float(x) => self.stx(p, x),
                    Arg::Stack(off) => {
                        self.a.load(RAX, RBP, 16 + off);
                        self.st(p, RAX);
                    }
                }
            } else if i < 4 {
                match self.ty(p) {
                    Type::F64 => self.stx(p, Xmm(i as u8)),
                    _ => self.st(p, ARG_REGS[i]),
                }
            } else {
                self.a.load(RAX, RBP, 16 + 8 * i as i32);
                self.st(p, RAX);
            }
        }
    }

    fn epilogue(&mut self) {
        self.preserve_xmm(true);
        for (k, &r) in SAVED_REGS[..self.alloc.used_int].iter().enumerate() {
            self.a.load(r, RBP, self.frame.saved + 8 * k as i32);
        }
        self.a.mov_rr(RSP, RBP);
        self.a.pop_rbp();
        self.a.ret();
    }

    /// Keep the three pointers and remaining count in volatile GPRs.
    /// Never read a partial vector, even when the array ends at a page boundary.
    fn float_map(&mut self, m: Plan) {
        let lanes = match self.cpu.simd {
            Simd::Scalar => 1,
            Simd::Baseline => 2,
            Simd::Avx2 => 4,
            Simd::Avx512 => 8,
        };
        self.ld(R8, m.len);
        for (r, v) in [(RAX, Some(m.src)), (RCX, Some(m.dst)), (RDX, m.other)] {
            if let Some(v) = v {
                self.ld(r, v);
                self.a.lea(r, r, 8);
            }
        }
        for &(r, v) in &m.constants {
            self.ldx(Xmm(r), v);
        }
        if lanes > 1 {
            for &(r, _) in &m.constants {
                self.a.broadcast(lanes, r);
            }
            let head = self.a.new_label();
            let last = self.a.new_label();
            let tail = self.a.new_label();
            self.a.mov_imm(R9, lanes as i64);
            // Unroll short maps by two, with one possible vector left over.
            if m.steps.len() <= 8 {
                self.a.mov_imm(Reg(10), 2 * lanes as i64);
                self.a.bind(head);
                self.a.alu(Alu::Cmp, R8, Reg(10));
                self.a.jcc(Cond::B, last);
                self.map_step(&m, lanes);
                self.map_step(&m, lanes);
                self.a.jmp(head);
                self.a.bind(last);
            } else {
                self.a.bind(head);
                self.a.bind(last);
            }
            self.a.alu(Alu::Cmp, R8, R9);
            self.a.jcc(Cond::B, tail);
            self.map_step(&m, lanes);
            if m.steps.len() > 8 {
                self.a.jmp(head);
            }
            self.a.bind(tail);
            if lanes > 2 {
                self.a.vzeroupper();
            }
        }
        let scalar = self.a.new_label();
        let end = self.a.new_label();
        self.a.test(R8, R8);
        self.a.jcc(Cond::E, end);
        self.a.mov_imm(R9, 1);
        self.a.bind(scalar);
        self.map_step(&m, 1);
        self.a.jcc(Cond::NE, scalar);
        self.a.bind(end);
    }

    fn map_step(&mut self, m: &Plan, lanes: usize) {
        for step in &m.steps {
            match *step {
                Step::Input(r) if lanes == 1 => self.a.load_sd(Xmm(r), RAX, 0),
                Step::Input(r) => self.a.packed_mem(lanes, r, RAX, false),
                Step::Other if lanes == 1 => self.a.load_sd(Xmm(1), RDX, 0),
                Step::Other => self.a.packed_mem(lanes, 1, RDX, false),
                Step::Copy(d, r) if lanes == 1 => self.a.mov_xmm(Xmm(d), Xmm(r)),
                Step::Copy(d, r) => self.a.packed_copy(lanes, d, r),
                Step::Fma => self.a.fma213(lanes),
                Step::Sqrt(r) if lanes == 1 => self.a.sse(Sse::Sqrt, Xmm(r), Xmm(r)),
                Step::Sqrt(r) => self.a.packed_op(lanes, Sse::Sqrt, r, r),
                Step::Binary(op, d, r) => {
                    let op = op.into();
                    if lanes == 1 {
                        self.a.sse(op, Xmm(d), Xmm(r));
                    } else {
                        self.a.packed_op(lanes, op, d, r);
                    }
                }
            }
        }
        if lanes == 1 {
            self.a.store_sd(RCX, 0, Xmm(0));
        } else {
            self.a.packed_mem(lanes, 0, RCX, true);
        }
        self.advance_map(m.other.is_some(), lanes);
    }

    fn advance_map(&mut self, array: bool, lanes: usize) {
        let stride = lanes as i32 * 8;
        self.a.lea(RAX, RAX, stride);
        self.a.lea(RCX, RCX, stride);
        if array {
            self.a.lea(RDX, RDX, stride);
        }
        self.a.alu(Alu::Sub, R8, R9);
    }

    fn inst(&mut self, result: Option<Value>, op: &Op) {
        let d = result;
        match op {
            Op::Iconst(c) => {
                self.a.mov_imm(RAX, *c);
                self.st(d.unwrap(), RAX);
            }
            Op::Fconst(c) => {
                self.a.mov_imm(RAX, c.to_bits() as i64);
                self.st(d.unwrap(), RAX);
            }
            Op::IBin(op, x, y) => {
                self.ld(RAX, *x);
                self.ld(RCX, *y);
                match op {
                    IBinOp::Add => self.a.alu(Alu::Add, RAX, RCX),
                    IBinOp::Sub => self.a.alu(Alu::Sub, RAX, RCX),
                    IBinOp::And => self.a.alu(Alu::And, RAX, RCX),
                    IBinOp::Or => self.a.alu(Alu::Or, RAX, RCX),
                    IBinOp::Xor => self.a.alu(Alu::Xor, RAX, RCX),
                    IBinOp::Mul => self.a.imul(RAX, RCX),
                    IBinOp::Shl => self.a.shift_cl(Shift::Shl, RAX),
                    IBinOp::Shr => self.a.shift_cl(Shift::Shr, RAX),
                    IBinOp::SMin | IBinOp::SMax => self.a.select_bound(*op == IBinOp::SMin),
                    IBinOp::Sar => self.a.shift_cl(Shift::Sar, RAX),
                    // x86 division divides the 128-bit number rdx:rax and
                    // leaves the quotient in rax and the remainder in rdx.
                    // So rdx must first be filled with rax's sign (`cqo`)
                    // or with zero for unsigned division.
                    IBinOp::SDiv | IBinOp::SRem => {
                        self.a.cqo();
                        self.a.div(RCX, true);
                    }
                    IBinOp::UDiv | IBinOp::URem => {
                        self.a.zero_rdx();
                        self.a.div(RCX, false);
                    }
                }
                let out = if matches!(op, IBinOp::SRem | IBinOp::URem) {
                    RDX
                } else {
                    RAX
                };
                self.st(d.unwrap(), out);
            }
            Op::FBin(op, x, y) => {
                let dst = self.xmm(d.unwrap()).unwrap_or(Xmm(0));
                self.ldx(dst, *x);
                let rhs = self.srcx(*y, Xmm(1));
                let sse = (*op).into();
                self.a.sse(sse, dst, rhs);
                self.stx(d.unwrap(), dst);
            }
            Op::Icmp(c, x, y) => {
                self.ld(RAX, *x);
                self.ld(RCX, *y);
                self.a.alu(Alu::Cmp, RAX, RCX);
                let cc = match c {
                    ICond::Eq => Cond::E,
                    ICond::Ne => Cond::NE,
                    ICond::Slt => Cond::L,
                    ICond::Sle => Cond::LE,
                    ICond::Sgt => Cond::G,
                    ICond::Sge => Cond::GE,
                    ICond::Ult => Cond::B,
                    ICond::Ule => Cond::BE,
                    ICond::Ugt => Cond::A,
                    ICond::Uge => Cond::AE,
                };
                self.a.setcc(cc, RAX);
                self.a.movzx8(RAX, RAX);
                self.st(d.unwrap(), RAX);
            }
            Op::Fcmp(c, x, y) => {
                self.ldx(Xmm(0), *x);
                self.ldx(Xmm(1), *y);
                // ucomisd sets ZF=PF=CF=1 for unordered (NaN) operands.
                // IEEE 754 says every comparison with NaN is false (except
                // `!=`), so the parity flag (PF) has to be checked too.
                // For `<` and `<=` the operands are swapped so the "above"
                // conditions can be used, which are already false when CF=1.
                match c {
                    FCond::Eq | FCond::Ne => {
                        self.a.ucomisd(Xmm(0), Xmm(1));
                        if *c == FCond::Eq {
                            self.a.setcc(Cond::E, RAX);
                            self.a.setcc(Cond::NP, RCX);
                            self.a.alu8(Alu::And, RAX, RCX);
                        } else {
                            self.a.setcc(Cond::NE, RAX);
                            self.a.setcc(Cond::P, RCX);
                            self.a.alu8(Alu::Or, RAX, RCX);
                        }
                    }
                    FCond::Gt => {
                        self.a.ucomisd(Xmm(0), Xmm(1));
                        self.a.setcc(Cond::A, RAX);
                    }
                    FCond::Ge => {
                        self.a.ucomisd(Xmm(0), Xmm(1));
                        self.a.setcc(Cond::AE, RAX);
                    }
                    FCond::Lt => {
                        self.a.ucomisd(Xmm(1), Xmm(0));
                        self.a.setcc(Cond::A, RAX);
                    }
                    FCond::Le => {
                        self.a.ucomisd(Xmm(1), Xmm(0));
                        self.a.setcc(Cond::AE, RAX);
                    }
                }
                self.a.movzx8(RAX, RAX);
                self.st(d.unwrap(), RAX);
            }
            Op::FMadd(a, b, c) => {
                self.ldx(Xmm(0), *a);
                self.ldx(Xmm(1), *b);
                self.ldx(Xmm(2), *c);
                if self.cpu.contract && matches!(self.cpu.simd, Simd::Avx2 | Simd::Avx512) {
                    self.a.fma213(1);
                } else {
                    self.a.sse(Sse::Mul, Xmm(0), Xmm(1));
                    self.a.sse(Sse::Add, Xmm(0), Xmm(2));
                }
                self.stx(d.unwrap(), Xmm(0));
            }
            Op::FMap(m) => self.float_map(Plan::simple(
                *m,
                self.ty(m.rhs) == Type::I64,
                self.cpu.contract && matches!(self.cpu.simd, Simd::Avx2 | Simd::Avx512),
            )),
            Op::Kernel(k) => self.float_map(Plan::expression(k)),
            Op::FloorInt(x) => {
                self.ldx(Xmm(0), *x);
                let round = matches!(self.cpu.simd, Simd::Avx2 | Simd::Avx512);
                if round {
                    self.a.round_down();
                }
                self.a.cvttsd2si(RAX, Xmm(0));
                if !round {
                    // SSE2 truncates toward zero. Subtract one only when
                    // the converted integer lies strictly above the input.
                    let keep = self.a.new_label();
                    self.a.cvtsi2sd(Xmm(1), RAX);
                    self.a.ucomisd(Xmm(1), Xmm(0));
                    self.a.jcc(Cond::BE, keep);
                    self.a.lea(RAX, RAX, -1);
                    self.a.bind(keep);
                }
                self.st(d.unwrap(), RAX);
            }
            Op::FSqrt(x) => {
                let src = self.srcx(*x, Xmm(0));
                let dst = self.xmm(d.unwrap()).unwrap_or(Xmm(1));
                self.a.sse(Sse::Sqrt, dst, src);
                self.stx(d.unwrap(), dst);
            }
            Op::Sitofp(x) => {
                self.ld(RAX, *x);
                self.a.cvtsi2sd(Xmm(0), RAX);
                self.stx(d.unwrap(), Xmm(0));
            }
            Op::Fptosi(x) => {
                self.ldx(Xmm(0), *x);
                self.a.cvttsd2si(RAX, Xmm(0));
                self.st(d.unwrap(), RAX);
            }
            Op::Cast(crate::lir::Cast::Fptrunc, x) => {
                self.ldx(Xmm(0), *x);
                self.a.convert_single(true);
                self.a.movq(Xmm(0), RAX, false);
                self.a.clear_high_eax();
                self.st(d.unwrap(), RAX);
            }
            Op::Cast(crate::lir::Cast::Fpext, x) => {
                self.ld(RAX, *x);
                self.a.movq(Xmm(0), RAX, true);
                self.a.convert_single(false);
                self.stx(d.unwrap(), Xmm(0));
            }
            Op::Pack(..) | Op::Extract(..) | Op::Cast(..) => unreachable!("unlegalized operation"),
            Op::Bitcast(x) => {
                self.ld(RAX, *x);
                self.st(d.unwrap(), RAX);
            }
            Op::Load(MemTy::F64, p, off) => {
                self.ld(RAX, *p);
                let x = self.xmm(d.unwrap()).unwrap_or(Xmm(0));
                self.a.load_sd(x, RAX, *off);
                self.stx(d.unwrap(), x);
            }
            Op::Store(MemTy::F64, p, off, v) => {
                self.ld(RAX, *p);
                let x = self.srcx(*v, Xmm(0));
                self.a.store_sd(RAX, *off, x);
            }
            Op::Load(t, p, off) => {
                self.ld(RAX, *p);
                match t {
                    MemTy::Typed(_) => unreachable!("unlegalized memory type"),
                    MemTy::U8 => self.a.load_u8(RAX, RAX, *off),
                    MemTy::I64 | MemTy::F64 => self.a.load(RAX, RAX, *off),
                }
                self.st(d.unwrap(), RAX);
            }
            Op::Store(t, p, off, v) => {
                self.ld(RAX, *p);
                self.ld(RCX, *v);
                match t {
                    MemTy::Typed(_) => unreachable!("unlegalized memory type"),
                    MemTy::U8 => self.a.store_u8(RAX, *off, RCX),
                    MemTy::I64 | MemTy::F64 => self.a.store(RAX, *off, RCX),
                }
            }
            Op::Alloca(_) => {
                let r = d.unwrap();
                let off = self.frame.allocas[&r];
                self.a.lea(RAX, RBP, off);
                self.st(r, RAX);
            }
            Op::Addr(sym) => {
                let sym = if self.externs.contains_key(sym.as_str()) {
                    import_symbol(sym)
                } else {
                    sym.clone()
                };
                self.a.lea_symbol(RAX, &sym);
                self.st(d.unwrap(), RAX);
            }
            Op::Call(_, args) | Op::CallPtr(_, args) => {
                if self.sysv {
                    let mut abi = SysvArgs::default();
                    for &arg in args {
                        match abi.next(self.ty(arg)) {
                            Arg::Integer(r) => self.ld(r, arg),
                            Arg::Float(x) => self.ldx(x, arg),
                            Arg::Stack(off) => {
                                self.ld(RAX, arg);
                                self.a.store(RSP, off, RAX);
                            }
                        }
                    }
                    // Variadic callees read the number of vector arguments in AL.
                    if matches!(op, Op::CallPtr(..))
                        || matches!(op, Op::Call(name, _) if self.externs.contains_key(name.as_str()))
                    {
                        self.a.mov_imm(RAX, abi.float.into());
                    }
                } else {
                    // Stack arguments first (they use rax), then register arguments.
                    for (i, &arg) in args.iter().enumerate().skip(4) {
                        self.ld(RAX, arg);
                        self.a.store(RSP, 32 + 8 * (i as i32 - 4), RAX);
                    }
                    for (i, &arg) in args.iter().enumerate().take(4) {
                        match self.ty(arg) {
                            Type::F64 => self.ldx(Xmm(i as u8), arg),
                            _ => self.ld(ARG_REGS[i], arg),
                        }
                    }
                }
                match op {
                    Op::CallPtr(ptr, _) if self.sysv => {
                        self.ld(Reg(11), *ptr);
                        self.a.call_r11();
                    }
                    Op::CallPtr(ptr, _) => {
                        self.ld(RAX, *ptr);
                        self.a.call_rax();
                    }
                    Op::Call(name, _) if self.externs.contains_key(name.as_str()) => {
                        self.a.call_indirect(&import_symbol(name))
                    }
                    Op::Call(name, _) => self.a.call(name),
                    _ => unreachable!(),
                }
                if let Some(r) = d {
                    match self.ty(r) {
                        Type::F64 => self.stx(r, Xmm(0)),
                        _ => self.st(r, RAX),
                    }
                }
            }
        }
    }

    /// Copy branch arguments into the target block's parameters. Goes through
    /// a scratch area so arguments may freely refer to the parameters.
    fn block_args(&mut self, target: crate::lir::BlockId, args: &[Value]) {
        let params = self.f.blocks[target.0 as usize].params.clone();
        if args.len() == 1 {
            self.ld(RAX, args[0]);
            self.st(params[0], RAX);
            return;
        }
        for (i, &arg) in args.iter().enumerate() {
            self.ld(RAX, arg);
            self.a.store(RBP, self.frame.scratch + 8 * i as i32, RAX);
        }
        for (i, &p) in params.iter().enumerate() {
            self.a.load(RAX, RBP, self.frame.scratch + 8 * i as i32);
            self.st(p, RAX);
        }
    }

    fn jump_to(&mut self, target: crate::lir::BlockId, current: usize) {
        if target.0 as usize != current + 1 {
            self.a.jmp(self.labels[target.0 as usize]);
        }
    }

    fn terminator(&mut self, t: &Terminator, current: usize) {
        match t {
            Terminator::Jmp(target, args) => {
                self.block_args(*target, args);
                self.jump_to(*target, current);
            }
            Terminator::Br(c, then, then_args, els, else_args) => {
                self.ld(RAX, *c);
                self.a.test(RAX, RAX);
                if then_args.is_empty() {
                    self.a.jcc(Cond::NE, self.labels[then.0 as usize]);
                    self.block_args(*els, else_args);
                    self.jump_to(*els, current);
                } else if else_args.is_empty() {
                    self.a.jcc(Cond::E, self.labels[els.0 as usize]);
                    self.block_args(*then, then_args);
                    self.jump_to(*then, current);
                } else {
                    let else_edge = self.a.new_label();
                    self.a.jcc(Cond::E, else_edge);
                    self.block_args(*then, then_args);
                    self.a.jmp(self.labels[then.0 as usize]);
                    self.a.bind(else_edge);
                    self.block_args(*els, else_args);
                    self.jump_to(*els, current);
                }
            }
            Terminator::Ret(v) => {
                if let Some(v) = v {
                    match self.ty(*v) {
                        Type::F64 => self.ldx(Xmm(0), *v),
                        _ => self.ld(RAX, *v),
                    }
                }
                self.epilogue();
            }
            Terminator::Unreachable => self.a.ud2(),
        }
    }
}
