//! Functions generated per type: freeing, copying, printing and comparing
//! values whose layout depends on their type.
//!
//! Freeing a string is one call to `rt.free`. Freeing an array of strings
//! must also free every string in it, and freeing an array of arrays of
//! strings must do that for every inner array. The runtime cannot do this on
//! its own, because an array does not record what its elements are: only the
//! compiler knows the types. So for every type that needs it, the compiler
//! writes a small LIR function (`drop.[string]`, `print.[[int]]`, ...) once,
//! and the program calls it. This is what C++ templates and Rust's
//! monomorphized `Drop` and `Clone` implementations do too.
//!
//! Layouts (see `runtime/core.lir`):
//!
//! ```text
//!   string  { len, bytes... }
//!   array   { len, elements... }   8 bytes per element, as `lower::repr`
//!   box     { tag, payload }        a value of a union type
//!   record  { fields... }           8 bytes per field, in the trail's order
//! ```
//!
//! Every object starts after an allocator header, so freeing a box of the
//! shared void, or a string literal, is a harmless no-op.

use std::collections::HashMap;

use crate::lir::{BlockId, FunctionBuilder, IBinOp, ICond, MemTy, Module, Type, Value};
use crate::lower::repr;
use crate::typeck::TTrail;
use crate::types::{FnRef, Kind, Ty};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Helper {
    Drop,
    Clone,
    Print { quoted: bool },
    Eq,
}

#[derive(Default)]
pub struct TypeFns {
    funcs: Vec<crate::lir::Function>,
    names: HashMap<(Helper, Ty), String>,
    /// The fields of every trail, which say how to free, copy and print
    /// its values.
    pub trails: HashMap<String, TTrail>,
    /// The program prints values into strings (see `lower::out_hook`).
    pub captures: bool,
    /// The id of every function used as a value, which its objects hold
    /// (`{ id, captures... }`). Ids start at 1: the placeholder left where
    /// a value was moved out of an array reads as 0, no function.
    fn_ids: HashMap<FnRef, i64>,
}

/// Load field `k` of a record, of type `ty`.
pub fn load_field(b: &mut FunctionBuilder, record: Value, k: usize, ty: Ty) -> Value {
    b.load(mem_ty(ty), record, (k * 8) as i32)
}

/// Store `v` as field `k` of a record.
pub fn store_field(b: &mut FunctionBuilder, record: Value, k: usize, ty: Ty, v: Value) {
    b.store(mem_ty(ty), record, (k * 8) as i32, v);
}

/// A new record with room for `n` fields.
pub fn new_record(b: &mut FunctionBuilder, n: usize) -> Value {
    let size = b.iconst((n.max(1) * 8) as i64);
    b.call("rt.alloc", vec![size], Some(Type::I64)).unwrap()
}

/// Load element `i` of an array of `elem`.
pub fn load_elem(b: &mut FunctionBuilder, array: Value, i: Value, elem: Ty) -> Value {
    let p = elem_addr(b, array, i);
    b.load(mem_ty(elem), p, 8)
}

/// Store `v` as element `i` of an array of `elem`.
pub fn store_elem(b: &mut FunctionBuilder, array: Value, i: Value, elem: Ty, v: Value) {
    let p = elem_addr(b, array, i);
    b.store(mem_ty(elem), p, 8, v);
}

/// Address of element `i`, minus the 8 bytes of the length field.
fn elem_addr(b: &mut FunctionBuilder, array: Value, i: Value) -> Value {
    let three = b.iconst(3);
    let offset = b.ibin(IBinOp::Shl, i, three);
    b.ibin(IBinOp::Add, array, offset)
}

fn mem_ty(t: Ty) -> MemTy {
    match repr(t) {
        Type::F64 => MemTy::F64,
        Type::I64 => MemTy::I64,
        t => MemTy::Typed(t),
    }
}

/// `for i in 0..len(array)`: calls `body` in the loop body with `i`, then
/// continues after the loop.
fn for_each(
    b: &mut FunctionBuilder,
    array: Value,
    mut body: impl FnMut(&mut FunctionBuilder, Value),
) {
    let len = b.load(MemTy::I64, array, 0);
    let zero = b.iconst(0);
    let header = b.new_block("each");
    let i = b.block_param(header, Type::I64);
    let inner = b.new_block("each_body");
    let done = b.new_block("each_end");
    b.jmp(header, vec![zero]);
    b.switch_to(header);
    let more = b.icmp(ICond::Slt, i, len);
    b.br(more, inner, vec![], done, vec![]);
    b.switch_to(inner);
    body(b, i);
    let one = b.iconst(1);
    let next = b.ibin(IBinOp::Add, i, one);
    b.jmp(header, vec![next]);
    b.switch_to(done);
}

/// For a value of a union type: a block per kind, entered when the box's
/// tag is that kind. Returns (kind, block) pairs and the block after them;
/// each case block must jump to it (or return).
fn switch_tag(b: &mut FunctionBuilder, boxed: Value, ty: Ty) -> (Vec<(Kind, BlockId)>, BlockId) {
    let tag = b.load(MemTy::I64, boxed, 0);
    let end = b.new_block("tag_end");
    let mut cases = Vec::new();
    for kind in ty.kinds() {
        let case = b.new_block(&format!("tag_{}", kind.name()));
        let next = b.new_block("tag_next");
        let k = b.iconst(kind.tag());
        let is = b.icmp(ICond::Eq, tag, k);
        b.br(is, case, vec![], next, vec![]);
        b.switch_to(next);
        cases.push((kind, case));
    }
    b.jmp(end, vec![]);
    (cases, end)
}

fn payload(b: &mut FunctionBuilder, boxed: Value, piece: Ty) -> Value {
    b.load(mem_ty(piece), boxed, 8)
}

/// For a function value: a block per function of its type that captured
/// something, entered when the object's id is that function's. Returns
/// (function, block) pairs and the block after them; each case block must
/// jump to it (or return).
fn switch_fn(
    fns: &mut TypeFns,
    b: &mut FunctionBuilder,
    v: Value,
    ty: Ty,
) -> (Vec<(FnRef, BlockId)>, BlockId) {
    let id = b.load(MemTy::I64, v, 0);
    let end = b.new_block("fn_end");
    let mut cases = Vec::new();
    for f in ty.funcs().into_iter().flatten() {
        if f.captures.is_empty() {
            continue;
        }
        let case = b.new_block("fn");
        let next = b.new_block("fn_next");
        let k = b.iconst(fns.fn_id(*f));
        let is = b.icmp(ICond::Eq, id, k);
        b.br(is, case, vec![], next, vec![]);
        b.switch_to(next);
        cases.push((*f, case));
    }
    b.jmp(end, vec![]);
    (cases, end)
}

impl TypeFns {
    /// The id of the function `f` in function values.
    pub fn fn_id(&mut self, f: FnRef) -> i64 {
        let next = self.fn_ids.len() as i64 + 1;
        *self.fn_ids.entry(f).or_insert(next)
    }

    /// Add the generated functions to the module.
    pub fn generated(&mut self, f: crate::lir::Function) {
        self.funcs.push(f);
    }

    pub fn finish(self, module: &mut Module) {
        module.funcs.extend(self.funcs);
    }

    /// The fields of the trail of the record type `ty`.
    fn fields(&self, ty: Ty) -> Vec<Ty> {
        let trail = ty.trail().expect("a record type");
        self.trails[trail].fields.iter().map(|(_, t)| *t).collect()
    }

    /// The name of the helper for `ty`, generating it on first use.
    fn helper(
        &mut self,
        helper: Helper,
        ty: Ty,
        params: &[Type],
        ret: Option<Type>,
        body: impl FnOnce(&mut Self, &mut FunctionBuilder),
    ) -> String {
        if let Some(name) = self.names.get(&(helper, ty)) {
            return name.clone();
        }
        let prefix = match helper {
            Helper::Drop => "drop",
            Helper::Clone => "clone",
            Helper::Print { quoted: false } => "print",
            Helper::Print { quoted: true } => "print_quoted",
            Helper::Eq => "eq",
        };
        let name = format!("{prefix}.{}", self.names.len());
        // Registered before the body is generated, so a type may refer to
        // itself while its helper is being written.
        self.names.insert((helper, ty), name.clone());
        let mut b = FunctionBuilder::new(name.clone(), params, ret);
        b.func.comment = Some(format!("{prefix} a value of type {ty}"));
        body(self, &mut b);
        self.funcs.push(b.finish());
        name
    }

    /// Free `v` of type `ty`, and everything it owns.
    pub fn drop(&mut self, b: &mut FunctionBuilder, v: Value, ty: Ty) {
        if !ty.needs_drop() {
            return;
        }
        if ty.as_kind() == Some(Kind::Sequence) {
            b.call("rt.sequence_drop", vec![v], None);
            return;
        }
        if ty == Ty::STR {
            b.call("rt.free", vec![v], None);
            return;
        }
        let name = self.helper(Helper::Drop, ty, &[Type::I64], None, |fns, f| {
            let v = f.param(0);
            if ty.is_union() {
                let (cases, end) = switch_tag(f, v, ty);
                for (kind, case) in cases {
                    f.switch_to(case);
                    let piece = ty.only(kind);
                    if piece.needs_drop() {
                        let p = payload(f, v, piece);
                        fns.drop(f, p, piece);
                    }
                    f.jmp(end, vec![]);
                }
                f.switch_to(end);
            } else if ty.as_kind() == Some(Kind::Record) {
                // An immortal object stands in for a record that was moved
                // out of an array (see `lower::FnLower::placeholder`): it
                // owns nothing.
                let header = f.load(MemTy::I64, v, -8);
                let zero = f.iconst(0);
                let immortal = f.icmp(ICond::Slt, header, zero);
                let skip = f.new_block("immortal");
                let fields = f.new_block("fields");
                f.br(immortal, skip, vec![], fields, vec![]);
                f.switch_to(skip);
                f.ret(None);
                f.switch_to(fields);
                for (k, fty) in fns.fields(ty).into_iter().enumerate() {
                    if fty.needs_drop() {
                        let x = load_field(f, v, k, fty);
                        fns.drop(f, x, fty);
                    }
                }
            } else if ty.as_kind() == Some(Kind::Func) {
                // What the function captured. (The object of one that
                // captured nothing is immortal: freeing it does nothing.)
                let (cases, end) = switch_fn(fns, f, v, ty);
                for (fr, case) in cases {
                    f.switch_to(case);
                    for (j, &c) in fr.captures.iter().enumerate() {
                        if c.needs_drop() {
                            let x = load_field(f, v, 1 + j, c);
                            fns.drop(f, x, c);
                        }
                    }
                    f.jmp(end, vec![]);
                }
                f.switch_to(end);
            } else if let Some(elem) = ty.elem().filter(|e| e.needs_drop()) {
                for_each(f, v, |f, i| {
                    let e = load_elem(f, v, i, elem);
                    fns.drop(f, e, elem);
                });
            }
            f.call("rt.free", vec![v], None);
            f.ret(None);
        });
        b.call(&name, vec![v], None);
    }

    /// A copy of `v` of type `ty` that the caller owns. Numbers are values
    /// already; strings, arrays and boxes are copied, with their contents.
    pub fn clone(&mut self, b: &mut FunctionBuilder, v: Value, ty: Ty) -> Value {
        if !ty.needs_drop() {
            return v;
        }
        if ty.as_kind() == Some(Kind::Sequence) {
            return b
                .call("rt.sequence_copy", vec![v], Some(Type::I64))
                .unwrap();
        }
        if ty == Ty::STR {
            return b.call("rt.str_copy", vec![v], Some(Type::I64)).unwrap();
        }
        let name = self.helper(
            Helper::Clone,
            ty,
            &[Type::I64],
            Some(Type::I64),
            |fns, f| {
                let v = f.param(0);
                if ty.is_union() {
                    let (cases, end) = switch_tag(f, v, ty);
                    for (kind, case) in cases {
                        f.switch_to(case);
                        let piece = ty.only(kind);
                        if kind == Kind::Void {
                            f.ret(Some(v)); // the one shared void
                            continue;
                        }
                        let p = f.load(MemTy::I64, v, 8);
                        let p = if piece.needs_drop() {
                            fns.clone(f, p, piece)
                        } else {
                            p
                        };
                        let tag = f.iconst(kind.tag());
                        let copy = f.call("rt.box", vec![tag, p], Some(Type::I64)).unwrap();
                        f.ret(Some(copy));
                    }
                    f.switch_to(end);
                    f.unreachable();
                } else if ty.as_kind() == Some(Kind::Record) {
                    let fields = fns.fields(ty);
                    let copy = new_record(f, fields.len());
                    for (k, fty) in fields.into_iter().enumerate() {
                        let x = load_field(f, v, k, fty);
                        let x = fns.clone(f, x, fty);
                        store_field(f, copy, k, fty, x);
                    }
                    f.ret(Some(copy));
                } else if ty.as_kind() == Some(Kind::Func) {
                    // A new object with copies of what the function
                    // captured; one that captured nothing is shared.
                    let (cases, end) = switch_fn(fns, f, v, ty);
                    for (fr, case) in cases {
                        f.switch_to(case);
                        let copy = new_record(f, 1 + fr.captures.len());
                        let id = f.load(MemTy::I64, v, 0);
                        store_field(f, copy, 0, Ty::INT, id);
                        for (j, &c) in fr.captures.iter().enumerate() {
                            let x = load_field(f, v, 1 + j, c);
                            let x = fns.clone(f, x, c);
                            store_field(f, copy, 1 + j, c, x);
                        }
                        f.ret(Some(copy));
                    }
                    f.switch_to(end);
                    f.ret(Some(v));
                } else {
                    let elem = ty.elem().unwrap_or(Ty::NEVER);
                    let len = f.load(MemTy::I64, v, 0);
                    let copy = f.call("rt.array_new", vec![len], Some(Type::I64)).unwrap();
                    for_each(f, v, |f, i| {
                        let e = load_elem(f, v, i, elem);
                        let e = fns.clone(f, e, elem);
                        store_elem(f, copy, i, elem, e);
                    });
                    f.ret(Some(copy));
                }
            },
        );
        b.call(&name, vec![v], Some(Type::I64)).unwrap()
    }

    /// Print `v` of type `ty`. Inside arrays (`quoted`), strings are shown
    /// in quotes so that `["a", "b"]` reads as an array of two strings.
    pub fn print(&mut self, b: &mut FunctionBuilder, v: Value, ty: Ty, quoted: bool) {
        match ty {
            Ty::INT => {
                b.call("rt.print_int", vec![v], None);
            }
            Ty::FLOAT => {
                b.call("rt.print_float", vec![v], None);
            }
            Ty::BOOL => {
                b.call("rt.print_bool", vec![v], None);
            }
            Ty::VOID => {
                b.call("rt.print_void", vec![], None);
            }
            Ty::STR if quoted => {
                b.call("rt.print_quoted", vec![v], None);
            }
            Ty::STR => {
                b.call("rt.print_str", vec![v], None);
            }
            _ if ty.is_never() => {}
            _ => {
                let params = [repr(ty)];
                let name = self.helper(Helper::Print { quoted }, ty, &params, None, |fns, f| {
                    let v = f.param(0);
                    if ty.is_union() {
                        let (cases, end) = switch_tag(f, v, ty);
                        for (kind, case) in cases {
                            f.switch_to(case);
                            let piece = ty.only(kind);
                            let p = payload(f, v, piece);
                            fns.print(f, p, piece, quoted);
                            f.jmp(end, vec![]);
                        }
                        f.switch_to(end);
                    } else if matches!(ty.as_kind(), Some(Kind::Func | Kind::Sequence)) {
                        for byte in ty.as_kind().unwrap().name().bytes() {
                            let c = f.iconst(byte as i64);
                            f.call("rt.out_byte", vec![c], None);
                        }
                    } else if let Some(trail) = ty.trail() {
                        let t = &fns.trails[trail];
                        let textualize = t.fields.iter().position(|(n, _)| n == "textualize");
                        match textualize {
                            // A trail that follows Show prints its textualize.
                            Some(k) if t.shows => {
                                let text = load_field(f, v, k, Ty::STR);
                                f.call("rt.print_str", vec![text], None);
                            }
                            // Any other prints its name.
                            _ => {
                                let name = t.name.clone();
                                for byte in name.bytes() {
                                    let c = f.iconst(byte as i64);
                                    f.call("rt.out_byte", vec![c], None);
                                }
                            }
                        }
                    } else {
                        let elem = ty.elem().unwrap_or(Ty::NEVER);
                        let open = f.iconst('[' as i64);
                        f.call("rt.out_byte", vec![open], None);
                        for_each(f, v, |f, i| {
                            // ", " before every element but the first
                            let zero = f.iconst(0);
                            let later = f.icmp(ICond::Sgt, i, zero);
                            let sep = f.new_block("sep");
                            let item = f.new_block("item");
                            f.br(later, sep, vec![], item, vec![]);
                            f.switch_to(sep);
                            let comma = f.iconst(',' as i64);
                            f.call("rt.out_byte", vec![comma], None);
                            let space = f.iconst(' ' as i64);
                            f.call("rt.out_byte", vec![space], None);
                            f.jmp(item, vec![]);
                            f.switch_to(item);
                            let e = load_elem(f, v, i, elem);
                            fns.print(f, e, elem, true);
                        });
                        let close = f.iconst(']' as i64);
                        f.call("rt.out_byte", vec![close], None);
                    }
                    f.ret(None);
                });
                b.call(&name, vec![v], None);
            }
        }
    }

    /// 1 if `x` and `y` (both of type `ty`) are equal, else 0. Arrays are
    /// equal when they have the same length and equal elements; values of
    /// a union type when they have the same kind and equal payloads.
    pub fn eq(&mut self, b: &mut FunctionBuilder, x: Value, y: Value, ty: Ty) -> Value {
        match ty {
            Ty::INT | Ty::BOOL => return b.icmp(ICond::Eq, x, y),
            Ty::FLOAT => return b.fcmp(crate::lir::FCond::Eq, x, y),
            Ty::VOID => return b.boolean(true),
            Ty::STR => {
                return b.call("rt.str_eq", vec![x, y], Some(Type::I1)).unwrap();
            }
            _ if ty.is_never() => return b.boolean(true),
            _ => {}
        }
        let params = [repr(ty), repr(ty)];
        let name = self.helper(Helper::Eq, ty, &params, Some(Type::I1), |fns, f| {
            let (x, y) = (f.param(0), f.param(1));
            let zero = f.boolean(false);
            let differ = f.new_block("differ");
            if ty.is_union() {
                let tx = f.load(MemTy::I64, x, 0);
                let ty_tag = f.load(MemTy::I64, y, 0);
                let same = f.icmp(ICond::Eq, tx, ty_tag);
                let compare = f.new_block("compare");
                f.br(same, compare, vec![], differ, vec![]);
                f.switch_to(compare);
                let (cases, end) = switch_tag(f, x, ty);
                for (kind, case) in cases {
                    f.switch_to(case);
                    let piece = ty.only(kind);
                    let px = payload(f, x, piece);
                    let py = payload(f, y, piece);
                    let r = fns.eq(f, px, py, piece);
                    f.ret(Some(r));
                }
                f.switch_to(end);
                f.unreachable();
            } else if ty.as_kind() == Some(Kind::Record) {
                // `typeck` rejects comparing values of trails (until Compare
                // exists); the same value is equal to itself.
                let same = f.icmp(ICond::Eq, x, y);
                f.ret(Some(same));
            } else if ty.as_kind() == Some(Kind::Func) {
                // (`typeck` rejects comparing functions.) The same function.
                let ix = f.load(MemTy::I64, x, 0);
                let iy = f.load(MemTy::I64, y, 0);
                let same = f.icmp(ICond::Eq, ix, iy);
                f.ret(Some(same));
            } else {
                let elem = ty.elem().unwrap_or(Ty::NEVER);
                let lx = f.load(MemTy::I64, x, 0);
                let ly = f.load(MemTy::I64, y, 0);
                let same_len = f.icmp(ICond::Eq, lx, ly);
                let elements = f.new_block("elements");
                f.br(same_len, elements, vec![], differ, vec![]);
                f.switch_to(elements);
                for_each(f, x, |f, i| {
                    let ex = load_elem(f, x, i, elem);
                    let ey = load_elem(f, y, i, elem);
                    let same = fns.eq(f, ex, ey, elem);
                    let next = f.new_block("next_elem");
                    f.br(same, next, vec![], differ, vec![]);
                    f.switch_to(next);
                });
                let one = f.boolean(true);
                f.ret(Some(one));
            }
            f.switch_to(differ);
            f.ret(Some(zero));
        });
        b.call(&name, vec![x, y], Some(Type::I1)).unwrap()
    }
}
