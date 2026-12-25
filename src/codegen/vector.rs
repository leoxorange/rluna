//! Instruction selection shared by the packed and scalar map loops.
use crate::lir::{FBinOp, FloatMap, Inst, Kernel, Lane, MemTy, Op, Value};

/// Two independent operations on the first two adjacent Float fields of
/// records. Keep both scalar results in their original SSA homes.
pub struct Pair {
    pub left: Value,
    pub right: Value,
    pub op: FBinOp,
    pub low: Value,
    pub high: Value,
}

/// Only pack consecutive loads with single uses. No intervening stores,
/// calls or branches can change the values or make either access conditional.
pub fn pair(code: &[Inst], uses: &[u8]) -> Option<Pair> {
    let [a, b, lo, c, d, hi, ..] = code else {
        return None;
    };
    let Op::Load(MemTy::F64, left, 0) = a.op else {
        return None;
    };
    let Op::Load(MemTy::F64, right, 0) = b.op else {
        return None;
    };
    let Op::FBin(op, x, y) = lo.op else {
        return None;
    };
    if x != a.result?
        || y != b.result?
        || c.op != Op::Load(MemTy::F64, left, 8)
        || d.op != Op::Load(MemTy::F64, right, 8)
        || hi.op != Op::FBin(op, c.result?, d.result?)
        || [x, y, c.result?, d.result?]
            .iter()
            .any(|v| uses[v.0 as usize] != 1)
    {
        return None;
    }
    Some(Pair {
        left,
        right,
        op,
        low: lo.result?,
        high: hi.result?,
    })
}

#[derive(Clone, Copy)]
pub enum Step {
    Input(u8),
    Other,
    Copy(u8, u8),
    Binary(FBinOp, u8, u8),
    Sqrt(u8),
    Fma,
}

pub struct Plan {
    pub src: Value,
    pub dst: Value,
    pub len: Value,
    pub other: Option<Value>,
    pub constants: Vec<(u8, Value)>,
    pub steps: Vec<Step>,
}
impl Plan {
    pub fn simple(m: FloatMap, array: bool, contract: bool) -> Self {
        let mut constants = vec![];
        let mut steps = vec![Step::Input(0)];
        if array {
            steps.push(Step::Other);
        } else {
            constants.push((1, m.rhs));
        }
        if let Some(b) = m.bias {
            constants.push((2, b));
        }
        if contract && m.bias.is_some() {
            steps.push(Step::Fma);
        } else {
            steps.push(Step::Binary(m.op, 0, 1));
            if m.bias.is_some() {
                steps.push(Step::Binary(FBinOp::Add, 0, 2));
            }
        }
        Self {
            src: m.src,
            dst: m.dst,
            len: m.len,
            other: array.then_some(m.rhs),
            constants,
            steps,
        }
    }
    pub fn expression(k: &Kernel) -> Self {
        debug_assert!(k.fits());
        let mut constants: Vec<(u8, Value)> = vec![];
        let mut steps = vec![];
        let mut sp = 0;
        for &op in &k.ops {
            match op {
                Lane::Input => {
                    steps.push(Step::Input(sp));
                    sp += 1;
                }
                Lane::Scalar(v) => {
                    let r = if let Some(&(r, _)) = constants.iter().find(|(_, s)| *s == v) {
                        r
                    } else {
                        let r = 5 - constants.len() as u8;
                        constants.push((r, v));
                        r
                    };
                    steps.push(Step::Copy(sp, r));
                    sp += 1;
                }
                Lane::Bin(op) => {
                    sp -= 1;
                    let rhs = if let Some(&Step::Copy(dst, r)) = steps.last()
                        && dst == sp
                    {
                        steps.pop();
                        r
                    } else {
                        sp
                    };
                    steps.push(Step::Binary(op, sp - 1, rhs));
                }
                Lane::Sqrt => steps.push(Step::Sqrt(sp - 1)),
            }
        }
        Self {
            src: k.src,
            dst: k.dst,
            len: k.len,
            other: None,
            steps,
            constants,
        }
    }
}
