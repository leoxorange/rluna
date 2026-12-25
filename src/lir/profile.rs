//! Optional instrumentation after optimization. Only the calling thread
//! touches these counters. Worker kernels are generated separately.
use super::*;

pub fn instrument(m: &mut Module) {
    let mut slots = Vec::new();
    for (i, f) in m.funcs.iter_mut().enumerate() {
        if f.name == "luna.main" || f.name.starts_with("rt.") {
            continue;
        }
        let name = format!("prof.slot.{i}");
        slots.push(name.clone());
        m.data.push(Data {
            name,
            items: vec![
                DataItem::Zero(16),
                DataItem::I64(f.name.len() as i64),
                DataItem::Bytes(f.name.as_bytes().to_vec()),
            ],
        });
        let start = Value(f.values.len() as u32);
        let slot = Value(start.0 + 1);
        f.values.extend([
            ValueInfo {
                ty: Type::I64,
                name: None,
            },
            ValueInfo {
                ty: Type::I64,
                name: None,
            },
        ]);
        f.blocks[0].insts.splice(
            0..0,
            [
                Inst {
                    result: Some(slot),
                    op: Op::Addr(slots.last().unwrap().clone()),
                },
                Inst {
                    result: Some(start),
                    op: Op::Call("rt.clock_us".into(), vec![]),
                },
            ],
        );
        for b in &mut f.blocks {
            if matches!(b.term, Some(Terminator::Ret(_))) {
                b.insts.push(Inst {
                    result: None,
                    op: Op::Call("rt.profile_leave".into(), vec![slot, start]),
                });
            }
        }
    }
    let title = b"function\tcalls\tinclusive_us\n";
    m.data.push(Data {
        name: "prof.title".into(),
        items: vec![
            DataItem::I64(title.len() as i64),
            DataItem::Bytes(title.to_vec()),
        ],
    });
    let mut report = FunctionBuilder::new("prof.report", &[], None);
    let title = report.addr("prof.title");
    report.call("rt.err_str", vec![title], None);
    for slot in slots {
        let p = report.addr(&slot);
        report.call("rt.profile_row", vec![p], None);
    }
    report.ret(None);
    m.funcs.push(report.finish());
    let main = m.funcs.iter_mut().find(|f| f.name == "luna.main").unwrap();
    main.blocks[0].insts.push(Inst {
        result: None,
        op: Op::Call("prof.report".into(), vec![]),
    });
}
