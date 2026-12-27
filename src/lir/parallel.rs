//! Automatic parallelism for compiler-proven independent numeric maps.
//! Worker functions contain only arithmetic and bounded element loads/stores.
//! The owner thread allocates, profiles, joins and drops. No runtime heap,
//! I/O, closures or shared counters are accessed from workers.
use super::*;
use crate::target::Target;
use std::collections::HashMap;

pub fn split(m: &mut Module, target: Target, workers: usize) {
    let mut helpers = vec![];
    let mut shapes: Vec<(Op, Vec<Type>, String)> = vec![];
    for f in &mut m.funcs {
        for inst in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if !matches!(inst.op, Op::FMap(_) | Op::Kernel(_)) {
                continue;
            }
            // Normalize SSA ids to allow repeated kernels to share a dispatcher.
            let mut args = vec![];
            let mut ty = vec![];
            let mut ids = HashMap::new();
            for v in opt::operands(&inst.op) {
                if ids.contains_key(&v) {
                    continue;
                }
                ids.insert(v, Value(args.len() as u32));
                args.push(v);
                ty.push(f.values[v.0 as usize].ty);
            }
            let mut shape = inst.op.clone();
            local::map_op(&mut shape, |v| ids[&v]);
            let name = if let Some((_, _, n)) =
                shapes.iter().find(|(op, t, _)| op == &shape && *t == ty)
            {
                n.clone()
            } else {
                let name = format!("rt.map.{}", shapes.len());
                helpers.extend(dispatch(&name, &ty, &shape, workers, target));
                shapes.push((shape, ty, name.clone()));
                name
            };
            inst.op = Op::Call(name, args);
        }
    }
    m.funcs.extend(helpers);
}

fn memory(t: Type) -> MemTy {
    match t {
        Type::I64 => MemTy::I64,
        Type::F64 => MemTy::F64,
        t => MemTy::Typed(t),
    }
}

fn dispatch(name: &str, ty: &[Type], shape: &Op, workers: usize, target: Target) -> [Function; 2] {
    let callback = format!("{name}.worker");
    let mut b = FunctionBuilder::new(name, ty, None);
    let launch = b.new_block("launch");
    let serial = b.new_block("serial");
    let done = b.new_block("done");
    // The first parameters of a normalized map are dst, src, count.
    let threshold = b.iconst((workers * 65536).max(262144) as i64);
    let large = b.icmp(ICond::Sge, b.param(2), threshold);
    b.br(large, launch, vec![], serial, vec![]);
    b.switch_to(launch);
    let shared = b.alloca((8 * ty.len()) as u32);
    for (i, t) in ty.iter().enumerate() {
        b.store(memory(*t), shared, (8 * i) as i32, b.param(i));
    }
    let proc = b.addr(&callback);
    let n = b.iconst(workers as i64);
    let ok = b
        .call("rt.parallel", vec![proc, shared, n], Some(Type::I64))
        .unwrap();
    let zero = b.iconst(0);
    let success = b.icmp(ICond::Ne, ok, zero);
    b.br(success, done, vec![], serial, vec![]);
    b.switch_to(serial);
    b.push(shape.clone(), None);
    b.jmp(done, vec![]);
    b.switch_to(done);
    b.ret(None);

    let win = target == Target::WindowsX64;
    let mut w = FunctionBuilder::new(callback, &vec![Type::I64; if win { 3 } else { 2 }], None);
    let (ctx, index) = if win {
        let job = w.param(1);
        (w.load(MemTy::I64, job, 0), w.load(MemTy::I64, job, 8))
    } else {
        (w.param(0), w.param(1))
    };
    let len = w.load(MemTy::I64, ctx, 16);
    let count = w.iconst(workers as i64);
    let one = w.iconst(1);
    let next = w.ibin(IBinOp::Add, index, one);
    // n < 2^60 doubles, at most 16 jobs. Adjacent half-open ranges
    // meet exactly, including odd sizes and partial final vectors.
    let lo = w.ibin(IBinOp::Mul, len, index);
    let hi = w.ibin(IBinOp::Mul, len, next);
    let start = w.ibin(IBinOp::UDiv, lo, count);
    let stop = w.ibin(IBinOp::UDiv, hi, count);
    let span = w.ibin(IBinOp::Sub, stop, start);
    let stride = w.iconst(8);
    let offset = w.ibin(IBinOp::Mul, start, stride);
    let mut values = vec![];
    for (i, &t) in ty.iter().enumerate() {
        if i == 2 {
            values.push(span);
            continue;
        }
        let v = w.load(memory(t), ctx, (8 * i) as i32);
        // Other than the count, all integer operands are array pointers.
        // The backend adds 8 for the length word, never reads it here.
        values.push(if t == Type::I64 {
            w.ibin(IBinOp::Add, v, offset)
        } else {
            v
        });
    }
    let mut op = shape.clone();
    local::map_op(&mut op, |v| values[v.0 as usize]);
    w.push(op, None);
    w.ret(None);
    [b.finish(), w.finish()]
}
