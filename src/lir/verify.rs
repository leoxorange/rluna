//! Structural and type checks for LIR modules.
//!
//! The verifier is a safety net between the stages. A bug in lowering, or a
//! typo in a hand-written `.lir` file such as the runtime, would otherwise
//! become wrong machine code that crashes mysteriously at run time. The
//! verifier turns it into a clear compile-time message naming the
//! function, the value and the rule broken. LLVM and Cranelift do the same.
//!
//! It also lets the backends trust their input: code generation assumes
//! every operand has the right type and every block ends in a terminator,
//! without checking again.

use std::collections::{HashMap, HashSet};

use super::*;

pub fn verify_module(m: &Module) -> Result<(), String> {
    let mut sigs: HashMap<&str, (&[Type], Option<Type>)> = HashMap::new();
    let mut symbols: HashSet<&str> = HashSet::new();
    for f in &m.funcs {
        if !symbols.insert(&f.name) {
            return Err(format!("symbol @{} is defined more than once", f.name));
        }
        sigs.insert(&f.name, (&f.params, f.ret));
    }
    for e in &m.externs {
        if e.params.iter().chain(e.ret.iter()).any(|t| t.lanes() > 1) {
            return Err(format!("extern @{} requires a scalar ABI", e.name));
        }
        if !symbols.insert(&e.name) {
            return Err(format!("symbol @{} is defined more than once", e.name));
        }
        sigs.insert(&e.name, (&e.params, e.ret));
    }
    for d in &m.data {
        if !symbols.insert(&d.name) {
            return Err(format!("symbol @{} is defined more than once", d.name));
        }
    }
    for f in &m.funcs {
        verify_function(f, &sigs, &symbols).map_err(|e| format!("in function @{}: {e}", f.name))?;
    }
    Ok(())
}

fn verify_function(
    f: &Function,
    sigs: &HashMap<&str, (&[Type], Option<Type>)>,
    symbols: &HashSet<&str>,
) -> Result<(), String> {
    let ty = |v: Value| -> Result<Type, String> {
        f.values
            .get(v.0 as usize)
            .map(|i| i.ty)
            .ok_or_else(|| format!("unknown value %{}", v.0))
    };
    let expect = |v: Value, t: Type, what: &str| -> Result<(), String> {
        let actual = ty(v)?;
        if actual != t {
            Err(format!("{what}: expected {t}, found {actual} (%{})", v.0))
        } else {
            Ok(())
        }
    };
    dom::verify_ssa(f)?;
    let entry_tys: Vec<Type> = f.blocks[0].params.iter().map(|&p| f.value_ty(p)).collect();
    if entry_tys != f.params {
        return Err("entry block parameters do not match the signature".into());
    }

    let check_args = |target: BlockId, args: &[Value]| -> Result<(), String> {
        let tb = f
            .blocks
            .get(target.0 as usize)
            .ok_or("branch to unknown block")?;
        // The entry block's parameters are the function's arguments, which
        // arrive in calling-convention registers. Jumping back to it would
        // need a second way to set them; loops use a separate block.
        if target.0 == 0 {
            return Err("cannot branch to the entry block".into());
        }
        if tb.params.len() != args.len() {
            return Err(format!(
                "block {} takes {} argument(s), got {}",
                tb.name,
                tb.params.len(),
                args.len()
            ));
        }
        for (&p, &a) in tb.params.iter().zip(args) {
            expect(a, f.value_ty(p), &format!("argument to block {}", tb.name))?;
        }
        Ok(())
    };

    for b in &f.blocks {
        for inst in &b.insts {
            let res_ty = inst.result.map(|r| f.value_ty(r));
            let want = |t: Type| -> Result<(), String> {
                if res_ty == Some(t) {
                    Ok(())
                } else {
                    Err(format!("result of {:?} must be {t}", inst.op))
                }
            };
            match &inst.op {
                Op::Iconst(x) => {
                    let t = res_ty.ok_or("missing integer result")?;
                    if !t.integer() || t.lanes() != 1 || (t == Type::I1 && !matches!(x, 0 | 1)) {
                        return Err("invalid integer literal or type".into());
                    }
                }
                Op::Alloca(_) => {
                    if !matches!(res_ty, Some(Type::I64 | Type::PTR)) {
                        return Err("alloca requires ptr or i64".into());
                    }
                }
                Op::IBin(IBinOp::Add | IBinOp::Sub, a, c) if ty(*a)? == Type::PTR => {
                    expect(*c, Type::I64, "byte offset")?;
                    want(Type::PTR)?;
                }
                Op::Fconst(_) => {
                    if !matches!(res_ty, Some(Type::F32 | Type::F64)) {
                        return Err("expected scalar floating result".into());
                    }
                }
                Op::IBin(_, a, c) | Op::FBin(_, a, c) | Op::Icmp(_, a, c) | Op::Fcmp(_, a, c) => {
                    let t = ty(*a)?;
                    expect(*c, t, "binary operand")?;
                    let cmp = matches!(inst.op, Op::Icmp(..) | Op::Fcmp(..));
                    if matches!(inst.op, Op::FBin(..) | Op::Fcmp(..)) != t.float()
                        || (t == Type::PTR && !cmp)
                    {
                        return Err(format!("invalid binary operand type {t}"));
                    }
                    want(if cmp { t.mask() } else { t })?;
                }
                Op::Pack(vs) => {
                    let t = res_ty.ok_or("missing vector type")?;
                    if t.lanes() == 1 || vs.len() != t.lanes() {
                        return Err(format!("wrong number of lanes for {t}"));
                    }
                    for v in vs {
                        expect(*v, t.scalar(), "vector element")?;
                    }
                }
                Op::Extract(v, lane) => {
                    let t = ty(*v)?;
                    if t.lanes() == 1 || *lane as usize >= t.lanes() {
                        return Err("invalid vector lane".into());
                    }
                    want(t.scalar())?;
                }
                Op::Cast(kind, v) => {
                    let a = ty(*v)?;
                    let b = res_ty.ok_or("missing cast result")?;
                    if a.lanes() != b.lanes()
                        || !match kind {
                            Cast::Trunc => a.integer() && b.integer() && a.bits() > b.bits(),
                            Cast::Zext | Cast::Sext => {
                                a.integer() && b.integer() && a.bits() < b.bits()
                            }
                            Cast::Fptrunc => a.scalar() == Type::F64 && b.scalar() == Type::F32,
                            Cast::Fpext => a.scalar() == Type::F32 && b.scalar() == Type::F64,
                        }
                    {
                        return Err(format!("invalid {} from {a} to {b}", kind.name()));
                    }
                }
                Op::FMadd(a, b, c) => {
                    let t = ty(*a)?;
                    if !t.float() {
                        return Err("fmadd requires floating operands".into());
                    }
                    expect(*b, t, "fmadd operand")?;
                    expect(*c, t, "fmadd operand")?;
                    want(t)?;
                }
                Op::Kernel(k) => {
                    if !k.fits() || res_ty.is_some() {
                        return Err("invalid vector expression or register demand".into());
                    }
                    for v in [k.dst, k.src, k.len] {
                        expect(v, Type::I64, "kernel pointer/count")?;
                    }
                    for op in &k.ops {
                        if let Lane::Scalar(v) = op {
                            expect(*v, Type::F64, "kernel scalar")?;
                        }
                    }
                }
                Op::FMap(m) => {
                    for a in [m.dst, m.src, m.len] {
                        expect(a, Type::I64, "fmap pointer or count")?;
                    }
                    if !matches!(ty(m.rhs)?, Type::I64 | Type::F64) {
                        return Err("invalid fmap operand".into());
                    }
                    if let Some(b) = m.bias {
                        if m.op != FBinOp::Mul {
                            return Err("fmap bias requires multiplication".into());
                        }
                        expect(b, Type::F64, "fmap bias")?;
                    }
                    if res_ty.is_some() {
                        return Err("fmap returns no value".into());
                    }
                }
                Op::FSqrt(a) => {
                    let t = ty(*a)?;
                    if !t.float() {
                        return Err("fsqrt requires floating operands".into());
                    }
                    want(t)?;
                }
                Op::Sitofp(a) | Op::FloorInt(a) | Op::Fptosi(a) => {
                    let t = ty(*a)?;
                    let result = res_ty.ok_or("missing conversion result")?;
                    let ok = if matches!(inst.op, Op::Sitofp(_)) {
                        t.integer() && result.float()
                    } else {
                        t.float() && result.integer()
                    };
                    if !ok || t.lanes() != result.lanes() {
                        return Err(format!("invalid numeric conversion from {t} to {result}"));
                    }
                }
                Op::Bitcast(a) => {
                    let from = ty(*a)?;
                    if res_ty.is_none_or(|t| {
                        t == from || t.bits() != from.bits() || t.lanes() != from.lanes()
                    }) {
                        return Err(
                            "bitcast requires different types of equal width and lane count".into(),
                        );
                    }
                }
                Op::Load(t, p, _) => {
                    if !matches!(ty(*p)?, Type::I64 | Type::PTR) {
                        return Err("invalid pointer".into());
                    }
                    want(t.value_type())?;
                }
                Op::Store(t, p, _, v) => {
                    if res_ty.is_some() {
                        return Err("store has no result".into());
                    }
                    if !matches!(ty(*p)?, Type::I64 | Type::PTR) {
                        return Err("invalid pointer".into());
                    }
                    expect(*v, t.value_type(), "stored value")?;
                }
                Op::Addr(s) => {
                    if !symbols.contains(s.as_str()) {
                        return Err(format!("unknown symbol @{s}"));
                    }
                    if !matches!(res_ty, Some(Type::I64 | Type::PTR)) {
                        return Err("address requires ptr or i64".into());
                    }
                }
                Op::CallPtr(p, args) => {
                    if !matches!(ty(*p)?, Type::I64 | Type::PTR) {
                        return Err("invalid function pointer".into());
                    }
                    if args
                        .iter()
                        .map(|v| f.value_ty(*v))
                        .chain(res_ty)
                        .any(|t| t.lanes() > 1)
                    {
                        return Err("callptr requires a scalar ABI".into());
                    }
                    for arg in args {
                        ty(*arg)?;
                    }
                }
                Op::Call(callee, args) => {
                    let (params, ret) = sigs
                        .get(callee.as_str())
                        .ok_or_else(|| format!("call to unknown function @{callee}"))?;
                    if params.len() != args.len() {
                        return Err(format!(
                            "@{callee} takes {} argument(s), got {}",
                            params.len(),
                            args.len()
                        ));
                    }
                    for (a, p) in args.iter().zip(params.iter()) {
                        expect(*a, *p, &format!("argument to @{callee}"))?;
                    }
                    if res_ty != *ret {
                        return Err(format!(
                            "result type of call to @{callee} does not match its signature"
                        ));
                    }
                }
            }
        }
        match &b.term {
            None => return Err(format!("block {} has no terminator", b.name)),
            Some(Terminator::Jmp(t, args)) => check_args(*t, args)?,
            Some(Terminator::Br(c, t, ta, e, ea)) => {
                expect(*c, Type::I1, "branch condition")?;
                check_args(*t, ta)?;
                check_args(*e, ea)?;
            }
            Some(Terminator::Ret(v)) => match (v, f.ret) {
                (Some(v), Some(t)) => expect(*v, t, "return value")?,
                (None, None) => {}
                _ => {
                    return Err(format!(
                        "return in block {} does not match the function's return type",
                        b.name
                    ));
                }
            },
            Some(Terminator::Unreachable) => {}
        }
    }
    Ok(())
}
