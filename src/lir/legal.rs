//! Legalize checked scalar/vector IR to native register classes. Internal
//! vector arguments are flattened, with a caller-owned result buffer. This
//! is private to Luna and independent of platform SIMD calling conventions.
use super::*;
use std::collections::HashMap;

fn native(t: Type) -> Type {
    if t.scalar() == Type::F64 {
        Type::F64
    } else {
        Type::I64
    }
}
fn fresh(values: &mut Vec<ValueInfo>, ty: Type) -> Value {
    let v = Value(values.len() as u32);
    values.push(ValueInfo {
        ty: native(ty),
        name: None,
    });
    v
}
struct Emit<'a> {
    vals: &'a mut Vec<ValueInfo>,
    code: &'a mut Vec<Inst>,
}
impl Emit<'_> {
    fn value(&mut self, t: Type, op: Op) -> Value {
        let v = fresh(self.vals, t);
        self.code.push(Inst {
            result: Some(v),
            op,
        });
        v
    }
    fn int(&mut self, n: i64) -> Value {
        self.value(Type::I64, Op::Iconst(n))
    }
    fn bin(&mut self, op: IBinOp, x: Value, y: Value) -> Value {
        self.value(Type::I64, Op::IBin(op, x, y))
    }
    fn narrow(&mut self, v: Value, t: Type) -> Value {
        if t.bits() == 64 {
            return v;
        }
        let mask = self.int((1i64 << t.bits()) - 1);
        self.bin(IBinOp::And, v, mask)
    }
    fn signed(&mut self, v: Value, t: Type) -> Value {
        if t.bits() == 64 {
            return v;
        }
        let shift = self.int(64 - t.bits() as i64);
        let left = self.bin(IBinOp::Shl, v, shift);
        self.bin(IBinOp::Sar, left, shift)
    }
    fn read(&mut self, t: Type, p: Value, off: i32) -> Value {
        if t.bits() == 64 {
            return self.value(
                t,
                Op::Load(
                    if t == Type::F64 {
                        MemTy::F64
                    } else {
                        MemTy::I64
                    },
                    p,
                    off,
                ),
            );
        }
        let mut v = self.value(Type::I64, Op::Load(MemTy::U8, p, off));
        for j in 1..t.bytes() {
            let next = self.value(
                Type::I64,
                Op::Load(MemTy::U8, p, off.wrapping_add(j as i32)),
            );
            let shift = self.int((8 * j) as i64);
            let hi = self.bin(IBinOp::Shl, next, shift);
            v = self.bin(IBinOp::Or, v, hi);
        }
        if t == Type::I1 { self.narrow(v, t) } else { v }
    }
    fn write(&mut self, t: Type, p: Value, off: i32, v: Value) {
        if t.bits() == 64 {
            let mt = if t == Type::F64 {
                MemTy::F64
            } else {
                MemTy::I64
            };
            self.code.push(Inst {
                result: None,
                op: Op::Store(mt, p, off, v),
            });
            return;
        }
        for j in 0..t.bytes() {
            let byte = if j == 0 {
                v
            } else {
                let shift = self.int((8 * j) as i64);
                self.bin(IBinOp::Shr, v, shift)
            };
            self.code.push(Inst {
                result: None,
                op: Op::Store(MemTy::U8, p, off.wrapping_add(j as i32), byte),
            });
        }
    }
    fn widen(&mut self, v: Value) -> Value {
        self.value(Type::F64, Op::Cast(Cast::Fpext, v))
    }
    fn round(&mut self, v: Value) -> Value {
        self.value(Type::I64, Op::Cast(Cast::Fptrunc, v))
    }
    fn scalar(&mut self, op: Op, src: Type, dst: Type) -> Value {
        match op {
            Op::Iconst(n) if dst.bits() < 64 => self.int(n & ((1i64 << dst.bits()) - 1)),
            Op::Fconst(x) if dst == Type::F32 => self.int((x as f32).to_bits() as i64),
            Op::Cast(Cast::Zext, v) => v,
            Op::Cast(Cast::Trunc, v) => self.narrow(v, dst),
            Op::Cast(Cast::Sext, v) => {
                let a = self.signed(v, src);
                self.narrow(a, dst)
            }
            Op::Bitcast(v) if native(src) == native(dst) => v,
            Op::IBin(k, mut a, mut b) if src.bits() < 64 => {
                if matches!(
                    k,
                    IBinOp::SDiv | IBinOp::SRem | IBinOp::Sar | IBinOp::SMin | IBinOp::SMax
                ) {
                    a = self.signed(a, src);
                    if k != IBinOp::Sar {
                        b = self.signed(b, src);
                    }
                }
                if matches!(k, IBinOp::Shl | IBinOp::Shr | IBinOp::Sar) {
                    let mask = self.int(src.bits() as i64 - 1);
                    b = self.bin(IBinOp::And, b, mask);
                }
                let result = self.bin(k, a, b);
                if matches!(k, IBinOp::And | IBinOp::Or | IBinOp::Xor | IBinOp::Shr) {
                    result
                } else {
                    self.narrow(result, dst)
                }
            }
            Op::Icmp(k, a, b)
                if src.bits() < 64
                    && matches!(k, ICond::Slt | ICond::Sle | ICond::Sgt | ICond::Sge) =>
            {
                let x = self.signed(a, src);
                let y = self.signed(b, src);
                self.value(dst, Op::Icmp(k, x, y))
            }
            Op::FSqrt(a) if src == Type::F32 => {
                let x = self.widen(a);
                let y = self.value(Type::F64, Op::FSqrt(x));
                self.round(y)
            }
            Op::FMadd(a, b, c) if src == Type::F32 => {
                let x = self.widen(a);
                let y = self.widen(b);
                let z = self.widen(c);
                let v = self.value(Type::F64, Op::FMadd(x, y, z));
                self.round(v)
            }
            Op::Sitofp(a) => {
                let x = self.signed(a, src);
                let y = self.value(Type::F64, Op::Sitofp(x));
                if dst == Type::F32 { self.round(y) } else { y }
            }
            Op::Fptosi(a) | Op::FloorInt(a) => {
                let x = if src == Type::F32 { self.widen(a) } else { a };
                let y = self.value(
                    Type::I64,
                    if matches!(op, Op::Fptosi(_)) {
                        Op::Fptosi(x)
                    } else {
                        Op::FloorInt(x)
                    },
                );
                self.narrow(y, dst)
            }
            Op::FBin(k, a, b) if src == Type::F32 => {
                let x = self.widen(a);
                let y = self.widen(b);
                let result = self.value(Type::F64, Op::FBin(k, x, y));
                self.round(result)
            }
            Op::Fcmp(k, a, b) if src == Type::F32 => {
                let x = self.widen(a);
                let y = self.widen(b);
                self.value(dst, Op::Fcmp(k, x, y))
            }
            op => self.value(dst, op),
        }
    }
}

pub fn legalize(f: &Function) -> Function {
    let mut out = f.clone();
    let ty = |v: Value| f.value_ty(v);
    let mut lanes = Vec::with_capacity(f.values.len());
    for (i, info) in f.values.iter().enumerate() {
        let mut ids = vec![Value(i as u32)];
        out.values[i].ty = native(info.ty);
        for _ in 1..info.ty.lanes() {
            ids.push(fresh(&mut out.values, info.ty))
        }
        lanes.push(ids);
    }
    let parts = |v: Value| lanes[v.0 as usize].as_slice();
    let expand = |args: &[Value]| {
        args.iter()
            .flat_map(|&v| parts(v).iter().copied())
            .collect::<Vec<_>>()
    };
    let result_buffer = if f.ret.is_some_and(|t| t.lanes() > 1) {
        out.ret = None;
        Some(fresh(&mut out.values, Type::I64))
    } else {
        out.ret = f.ret.map(|t| if t.float() { Type::F64 } else { Type::I64 });
        None
    };
    let mut aliases = HashMap::new();
    for (idx, block) in out.blocks.iter_mut().enumerate() {
        block.params = expand(&block.params);
        if idx == 0
            && let Some(ptr) = result_buffer
        {
            block.params.insert(0, ptr);
        }
        let old = std::mem::take(&mut block.insts);
        let mut e = Emit {
            vals: &mut out.values,
            code: &mut block.insts,
        };
        // Scalar f32 travels in the low bits of an FP argument register.
        // Inside a function we keep its exact binary32 bits in a word.
        if idx == 0 {
            let mut pos = usize::from(result_buffer.is_some());
            for &p in &f.blocks[0].params {
                let t = ty(p).scalar();
                for &v in parts(p) {
                    if t.bits() < 64 {
                        let raw = fresh(e.vals, if t.float() { Type::F64 } else { Type::I64 });
                        block.params[pos] = raw;
                        let bits = if t.float() {
                            e.value(Type::I64, Op::Bitcast(raw))
                        } else {
                            raw
                        };
                        aliases.insert(v, e.narrow(bits, t));
                    }
                    pos += 1;
                }
            }
        }
        for i in old {
            match i.op {
                Op::Call(_, _) | Op::CallPtr(_, _) => {
                    let mut call = i.op;
                    let (Op::Call(_, args) | Op::CallPtr(_, args)) = &mut call else {
                        unreachable!()
                    };
                    for a in std::mem::take(args) {
                        for &v in parts(a) {
                            args.push(if ty(a).scalar() == Type::F32 {
                                e.value(Type::F64, Op::Bitcast(v))
                            } else {
                                v
                            });
                        }
                    }
                    if let Some(v) = i.result
                        && ty(v).lanes() > 1
                    {
                        let ptr = e.value(Type::I64, Op::Alloca(ty(v).bytes() as u32));
                        args.insert(0, ptr);
                        e.code.push(Inst {
                            result: None,
                            op: call,
                        });
                        let t = ty(v).scalar();
                        for (j, &d) in parts(v).iter().enumerate() {
                            aliases.insert(d, e.read(t, ptr, (j * t.bytes()) as i32));
                        }
                    } else if let Some(v) = i.result
                        && ty(v) == Type::F32
                    {
                        let raw = e.value(Type::F64, call);
                        let bits = e.value(Type::I64, Op::Bitcast(raw));
                        aliases.insert(v, e.narrow(bits, Type::F32));
                    } else if let Some(v) = i.result
                        && ty(v).integer()
                        && ty(v).bits() < 64
                    {
                        let raw = e.value(Type::I64, call);
                        aliases.insert(v, e.narrow(raw, ty(v)));
                    } else {
                        e.code.push(Inst {
                            op: call,
                            result: i.result,
                        })
                    }
                }
                Op::Store(MemTy::Typed(t), p, off, v) => {
                    let t = t.scalar();
                    for (j, &a) in parts(v).iter().enumerate() {
                        e.write(t, p, off.wrapping_add((j * t.bytes()) as i32), a);
                    }
                }
                Op::Load(MemTy::Typed(t), p, off) => {
                    let t = t.scalar();
                    for (j, &d) in parts(i.result.unwrap()).iter().enumerate() {
                        aliases.insert(d, e.read(t, p, off.wrapping_add((j * t.bytes()) as i32)));
                    }
                }
                Op::Pack(args) => {
                    aliases.extend(parts(i.result.unwrap()).iter().copied().zip(args))
                }
                Op::Extract(v, n) => {
                    aliases.insert(i.result.unwrap(), parts(v)[n as usize]);
                }
                _ => {
                    let Some(v) = i.result else {
                        e.code.push(i);
                        continue;
                    };
                    let t = ty(v);
                    let src = opt::operands(&i.op).first().map(|&a| ty(a)).unwrap_or(t);
                    if t.lanes() == 1
                        && src.bits() == 64
                        && t.bits() == 64
                        && !matches!(i.op, Op::Bitcast(_) if native(src) == native(t))
                    {
                        e.code.push(i);
                        continue;
                    }
                    for (j, &d) in parts(v).iter().enumerate() {
                        let mut op = i.op.clone();
                        local::map_op(&mut op, |a| parts(a)[j]);
                        aliases.insert(d, e.scalar(op, src.scalar(), t.scalar()));
                    }
                }
            }
        }
        match block.term.as_mut().unwrap() {
            Terminator::Jmp(_, a) => *a = expand(a),
            Terminator::Br(_, _, a, _, b) => {
                *a = expand(a);
                *b = expand(b);
            }
            Terminator::Ret(r) => {
                if let (Some(ptr), Some(v)) = (result_buffer, *r) {
                    let t = ty(v).scalar();
                    for (j, &a) in parts(v).iter().enumerate() {
                        e.write(t, ptr, (j * t.bytes()) as i32, a);
                    }
                    *r = None;
                } else if let Some(v) = *r
                    && ty(v) == Type::F32
                {
                    *r = Some(e.value(Type::F64, Op::Bitcast(v)));
                }
            }
            _ => {}
        }
    }
    out.params = out.blocks[0]
        .params
        .iter()
        .map(|&v| out.value_ty(v))
        .collect();
    local::replace(&mut out, &aliases);
    out
}
