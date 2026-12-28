//! Luna's type lattice.
//!
//! Every runtime value has one of nine concrete *kinds*: int, float,
//! string, boolean, void, array, lazy sequence, record (a value of a trail the program
//! defines, such as `Fruit`) and function. A static type is a set of kinds:
//! `Numeric` = {int, float}, `Any` = all kinds, and the empty set (`Never`)
//! is the type of expressions that never produce a value. An array type also
//! says what its elements are: `[Int]` is an array of ints. All elements of
//! an array have that one type. A record type says which trail it is:
//! `Fruit`. A function type says which functions its values may be (see
//! `FnRef`): `double`, or a lambda together with the types of the values it
//! captured.
//!
//! The readme calls all of these *trails*; this module is where they are
//! sets of kinds.
//!
//! `void` is the "nothing" of Luna: there is exactly one void, and it marks
//! code that produces nothing. A type that is "something or nothing", such
//! as `int` plus void, is written `int?`: it arises when one branch of a
//! function or `check` gives void and another gives a value (`head []` is
//! void, `head [1, 2]` is 1, so `head` gives `int?`). Operators let the
//! nothing flow through (`int? + 1` is `int?`); places that need a real
//! value make the program handle it first (see `typeck`).
//!
//! Thinking of types as *sets of possible kinds* makes the type rules simple
//! set operations:
//!
//! - "can this value be passed where `numeric` is expected?" is a subset test;
//! - "what does `check` return when one arm gives int and another string?"
//!   is the union, `int|string`;
//! - "which kinds survive a runtime check against `numeric`?" is the
//!   intersection.
//!
//! The sets form a *lattice*: `never` at the bottom, `any` at the top, and
//! union/intersection to move up and down. Type inference (see `typeck`)
//! starts low and only moves up, which is why it always terminates.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Mutex, OnceLock};

use crate::ast::TypeName;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Int,
    Float,
    Str,
    Bool,
    Void,
    Array,
    /// A value of a trail the program defines (`Fruit {name = "kiwi"}`).
    Record,
    /// A function used as a value: `double` in `map double xs`, or a lambda
    /// `\x -> x * 2`.
    Func,
    Sequence,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Int,
        Kind::Float,
        Kind::Str,
        Kind::Bool,
        Kind::Void,
        Kind::Array,
        Kind::Record,
        Kind::Func,
        Kind::Sequence,
    ];

    /// Runtime tag stored in boxed values. When a value's kind is only known
    /// at run time, the program carries this number with it so it can ask
    /// "is this an int?" while running. The numbering must match the comment
    /// at the top of `runtime/core.lir`, which reads the same tags.
    pub fn tag(self) -> i64 {
        match self {
            Kind::Int => 1,
            Kind::Float => 2,
            Kind::Str => 3,
            Kind::Bool => 4,
            Kind::Void => 5,
            Kind::Array => 6,
            Kind::Record => 7,
            Kind::Func => 8,
            Kind::Sequence => 9,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Int => "Int",
            Kind::Float => "Float",
            Kind::Str => "String",
            Kind::Bool => "Boolean",
            Kind::Void => "Void",
            Kind::Array => "Array",
            Kind::Record => "Record",
            Kind::Func => "Function",
            Kind::Sequence => "Sequence",
        }
    }

    fn bit(self) -> u16 {
        1 << (self.tag() - 1)
    }
}

/// A set of kinds stored as a bit set (bit `tag - 1` is set when the kind is
/// in the set), plus the element type when the set contains arrays, and the
/// trail when it contains records.
///
/// `elem` points to an element type stored once for the whole compilation
/// (see `intern`), so a `Ty` stays a small value that can be copied freely,
/// even though array types nest (`[[int]]`). `None` with the array kind
/// means "an array of anything", as in the declared types `array` and
/// `iterable`.
///
/// `trail` is the global name of the trail (`Fruit`, or `food.Fruit` for one
/// from a linked file), stored once like `elem`. `None` with the record kind
/// means "a value of any trail", as in `Any`. A type holds values of at most
/// one trail: `typeck` reports a mix as an error (see `Ty::clashes`).
///
/// `funcs` lists the functions a value with the function kind may be,
/// stored once like `elem` and kept sorted, so equal sets are equal types.
/// `None` with the function kind means "any function", as in the declared
/// trail `Function`: such a type only constrains, since a value always
/// knows which functions it may be.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ty {
    kinds: u16,
    elem: Option<&'static Ty>,
    seq: Option<&'static Ty>,
    trail: Option<&'static str>,
    funcs: Option<&'static FnSet>,
}

/// A set of functions, sorted (behind one thin pointer, which keeps `Ty`
/// small: every typed expression carries one).
#[derive(PartialEq, Eq, Hash)]
struct FnSet(Vec<FnRef>);

/// One function a function value may be: a function group of the program
/// (`double`: calling the value calls `double`, choosing among its
/// definitions as a call by name would), or a lambda (its group, made by
/// `hir`), with the types of the values it captured. Two lambdas made by the
/// same `\` with captures of other types are different functions, compiled
/// separately, as a function is for arguments of other types.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FnRef {
    /// The global name of the function group.
    pub group: &'static str,
    /// The types of the captured values, which the value carries along.
    pub captures: &'static [Ty],
}

impl FnRef {
    pub fn new(group: &str, captures: &[Ty]) -> FnRef {
        FnRef {
            group: intern_name(group),
            captures: intern_tys(captures),
        }
    }

    /// A text that tells function references apart, to keep sets sorted.
    fn key(&self) -> String {
        let caps: Vec<String> = self.captures.iter().map(|t| t.key()).collect();
        format!("{}({})", self.group, caps.join(","))
    }
}

impl fmt::Debug for FnRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.key())
    }
}

/// The one shared copy of each list of capture types.
fn intern_tys(tys: &[Ty]) -> &'static [Ty] {
    static LISTS: OnceLock<Mutex<HashSet<&'static [Ty]>>> = OnceLock::new();
    let mut lists = LISTS.get_or_init(Default::default).lock().unwrap();
    if let Some(&known) = lists.get(tys) {
        return known;
    }
    let stored: &'static [Ty] = Box::leak(tys.to_vec().into_boxed_slice());
    lists.insert(stored);
    stored
}

/// The one shared copy of each set of functions, sorted.
fn intern_fns(mut fns: Vec<FnRef>) -> &'static FnSet {
    static SETS: OnceLock<Mutex<HashSet<&'static FnSet>>> = OnceLock::new();
    fns.sort_by_cached_key(|f| f.key());
    fns.dedup();
    let set = FnSet(fns);
    let mut sets = SETS.get_or_init(Default::default).lock().unwrap();
    if let Some(&known) = sets.get(&set) {
        return known;
    }
    let stored: &'static FnSet = Box::leak(Box::new(set));
    sets.insert(stored);
    stored
}

/// The one shared copy of each element type.
fn intern(t: Ty) -> &'static Ty {
    static TYPES: OnceLock<Mutex<HashSet<&'static Ty>>> = OnceLock::new();
    let mut types = TYPES.get_or_init(Default::default).lock().unwrap();
    if let Some(&known) = types.get(&t) {
        return known;
    }
    let stored: &'static Ty = Box::leak(Box::new(t));
    types.insert(stored);
    stored
}

/// The one shared copy of each trail name.
fn intern_name(name: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut names = NAMES.get_or_init(Default::default).lock().unwrap();
    if let Some(&known) = names.get(name) {
        return known;
    }
    let stored: &'static str = Box::leak(name.to_string().into_boxed_str());
    names.insert(stored);
    stored
}

const SEQUENCE_BIT: u16 = 256;
const ARRAY_BIT: u16 = 32;
const RECORD_BIT: u16 = 64;
const FUNC_BIT: u16 = 128;

impl Ty {
    pub const NEVER: Ty = Ty::bits(0);
    pub const INT: Ty = Ty::bits(1);
    pub const FLOAT: Ty = Ty::bits(2);
    pub const STR: Ty = Ty::bits(4);
    pub const BOOL: Ty = Ty::bits(8);
    pub const VOID: Ty = Ty::bits(16);
    pub const NUMERIC: Ty = Ty::bits(1 | 2);
    /// Any array.
    pub const ARRAY: Ty = Ty::bits(ARRAY_BIT);
    /// Values that a loop can consume.
    pub const ITERABLE: Ty = Ty::bits(4 | ARRAY_BIT | SEQUENCE_BIT);
    pub const ANY: Ty = Ty::bits(511);
    pub const SEQUENCE: Ty = Ty::bits(SEQUENCE_BIT);
    /// A value of any trail the program defines.
    pub const ANY_RECORD: Ty = Ty::bits(RECORD_BIT);
    /// Any function: the trail `Function`.
    pub const FUNC: Ty = Ty::bits(FUNC_BIT);

    const fn bits(kinds: u16) -> Ty {
        Ty {
            kinds,
            elem: None,
            seq: None,
            trail: None,
            funcs: None,
        }
    }

    /// An array whose elements are of type `elem`.
    pub fn array(elem: Ty) -> Ty {
        Ty {
            kinds: ARRAY_BIT,
            elem: Some(intern(elem)),
            seq: None,
            trail: None,
            funcs: None,
        }
    }

    pub fn sequence(elem: Ty) -> Ty {
        Self {
            seq: Some(intern(elem)),
            ..Self::SEQUENCE
        }
    }

    // Pull callbacks write exactly the element representation they were
    // compiled for. Joining incompatible sequences would require an adapter.
    pub fn sequence_conflict(self, other: Ty) -> bool {
        match (self.seq, other.seq) {
            (Some(a), Some(b)) if a != b && !a.is_never() && !b.is_never() => true,
            _ => matches!((self.elem, other.elem), (Some(a), Some(b)) if a.sequence_conflict(*b)),
        }
    }

    pub fn holds_sequences(self) -> bool {
        self.contains(Kind::Sequence) || self.elem.is_some_and(|t| t.holds_sequences())
    }

    pub fn sequence_elem(self) -> Option<Ty> {
        self.contains(Kind::Sequence)
            .then(|| self.seq.copied().unwrap_or(Ty::ANY))
    }

    /// A value of the trail with this global name.
    pub fn record(trail: &str) -> Ty {
        Ty {
            kinds: RECORD_BIT,
            elem: None,
            seq: None,
            trail: Some(intern_name(trail)),
            funcs: None,
        }
    }

    /// The function `f`, as a value.
    pub fn func(f: FnRef) -> Ty {
        Ty {
            kinds: FUNC_BIT,
            elem: None,
            seq: None,
            trail: None,
            funcs: Some(intern_fns(vec![f])),
        }
    }

    /// The functions the function values in this type may be: `None` if it
    /// has no function kind, or takes any function.
    pub fn funcs(self) -> Option<&'static [FnRef]> {
        if self.contains(Kind::Func) {
            self.funcs.map(|s| &s.0[..])
        } else {
            None
        }
    }

    fn func_set(self) -> Option<&'static FnSet> {
        if self.contains(Kind::Func) {
            self.funcs
        } else {
            None
        }
    }

    /// The type with "any function" where it names functions (at its top
    /// and in its elements): what a field declared `Function` accepts.
    pub fn erase_funcs(self) -> Ty {
        let elem = self.elem.map(|e| intern(e.erase_funcs()));
        Ty::make(self.kinds, elem, self.trail, None, self.seq)
    }

    /// The type with the functions of `stored` added where it names
    /// functions (at its top and in its elements): a field's type, given
    /// every value stored in it. A field declared `Function` holds the
    /// functions given to it anywhere in the program.
    pub fn fill_funcs(self, stored: Ty) -> Ty {
        let funcs = if !self.contains(Kind::Func) {
            None
        } else {
            match (self.func_set(), stored.func_set()) {
                (Some(a), Some(b)) => Some(intern_fns(a.0.iter().chain(&b.0).copied().collect())),
                (a, b) => a.or(b),
            }
        };
        let elem = match (self.elem, stored.elem) {
            (Some(e), Some(s)) => Some(intern(e.fill_funcs(*s))),
            (e, _) => e,
        };
        Ty::make(self.kinds, elem, self.trail, funcs, self.seq.or(stored.seq))
    }

    /// How deeply function types nest in this type, through the values
    /// lambdas capture and the elements of arrays. A function that keeps
    /// wrapping its argument in a new lambda (`f g = f (\x -> g x)`) would
    /// make deeper and deeper types forever; `typeck` stops it.
    pub fn depth(self) -> usize {
        let elem = self.elem.map_or(0, |e| e.depth());
        let funcs = self
            .funcs()
            .into_iter()
            .flatten()
            .flat_map(|f| f.captures.iter())
            .map(|t| t.depth() + 1)
            .max()
            .unwrap_or(0);
        elem.max(funcs).max(self.seq.map_or(0, |t| 1 + t.depth()))
    }

    /// A text that tells all types apart (`Display` shows every function
    /// type as `Function`).
    fn key(self) -> String {
        let mut s = format!("{:x}", self.kinds);
        if let Some(e) = self.elem {
            s += &format!("[{}]", e.key());
        }
        if let Some(t) = self.seq {
            s += &format!("seq[{}]", t.key());
        }
        if let Some(t) = self.trail {
            s += &format!("<{t}>");
        }
        if let Some(fs) = self.funcs {
            let fs: Vec<String> = fs.0.iter().map(|f| f.key()).collect();
            s += &format!("{{{}}}", fs.join(";"));
        }
        s
    }

    /// The trail of the records in this type, if it has records of one.
    pub fn trail(self) -> Option<&'static str> {
        if self.contains(Kind::Record) {
            self.trail
        } else {
            None
        }
    }

    /// Joining `self` and `other` would mix values of two trails, which a
    /// type cannot hold (an array of fruits and warehouses, a `check` giving
    /// one or the other).
    pub fn clashes(self, other: Ty) -> bool {
        match (self.trail(), other.trail()) {
            (Some(a), Some(b)) if a != b => true,
            _ => match (self.elem, other.elem) {
                (Some(a), Some(b)) => a.clashes(*b),
                _ => false,
            },
        }
    }

    /// The trails named anywhere in this type: its own, and its elements'.
    pub fn trails(self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = self.trail().into_iter().collect();
        if let Some(e) = self.elem {
            out.extend(e.trails());
        }
        out
    }

    /// The element type of the arrays in this type: `None` if it has no
    /// arrays, `Some(ANY)` for "any array".
    pub fn elem(self) -> Option<Ty> {
        self.contains(Kind::Array)
            .then(|| self.elem.copied().unwrap_or(Ty::ANY))
    }

    /// A type with the given kinds, array element type, trail and functions.
    fn make(
        kinds: u16,
        elem: Option<&'static Ty>,
        trail: Option<&'static str>,
        funcs: Option<&'static FnSet>,
        seq: Option<&'static Ty>,
    ) -> Ty {
        Ty {
            kinds,
            // Keep only metadata for kinds present in the result.
            seq: if kinds & SEQUENCE_BIT != 0 { seq } else { None },
            elem: if kinds & ARRAY_BIT != 0 { elem } else { None },
            trail: if kinds & RECORD_BIT != 0 { trail } else { None },
            funcs: if kinds & FUNC_BIT != 0 { funcs } else { None },
        }
    }

    /// The function part of `self`, as its own type (never, if none).
    fn func_part(self) -> Ty {
        Ty::make(self.kinds & FUNC_BIT, None, None, self.funcs, None)
    }

    pub fn of(kind: Kind) -> Ty {
        Ty::bits(kind.bit())
    }

    pub fn from_name(name: TypeName) -> Ty {
        match name {
            TypeName::Numeric => Ty::NUMERIC,
            TypeName::Int => Ty::INT,
            TypeName::Float => Ty::FLOAT,
            TypeName::String => Ty::STR,
            TypeName::Boolean => Ty::BOOL,
            TypeName::Void => Ty::VOID,
            TypeName::Array => Ty::ARRAY,
            TypeName::Sequence => Ty::SEQUENCE,
            TypeName::Iterable => Ty::ITERABLE,
            TypeName::Any => Ty::ANY,
            TypeName::Function => Ty::FUNC,
        }
    }

    pub fn union(self, other: Ty) -> Ty {
        let both_arrays = self.contains(Kind::Array) && other.contains(Kind::Array);
        let elem = match (self.elem, other.elem) {
            (Some(a), Some(b)) => Some(intern(a.union(*b))),
            // "any array" absorbs every element type
            _ if both_arrays => None,
            (a, b) => a.or(b),
        };
        let both_records = self.contains(Kind::Record) && other.contains(Kind::Record);
        let trail = match (self.trail(), other.trail()) {
            // "any trail" absorbs every trail (a clash is `typeck`'s to report)
            (Some(a), Some(_)) => Some(a),
            _ if both_records => None,
            (a, b) => a.or(b),
        };
        let both_funcs = self.contains(Kind::Func) && other.contains(Kind::Func);
        let funcs = match (self.func_set(), other.func_set()) {
            (Some(a), Some(b)) => Some(intern_fns(a.0.iter().chain(&b.0).copied().collect())),
            // "any function" absorbs every set of functions
            _ if both_funcs => None,
            (a, b) => a.or(b),
        };
        let seq = match (self.seq, other.seq) {
            (Some(a), Some(b)) => Some(intern(a.union(*b))),
            _ if self.contains(Kind::Sequence) && other.contains(Kind::Sequence) => None,
            (a, b) => a.or(b),
        };
        Ty::make(self.kinds | other.kinds, elem, trail, funcs, seq)
    }

    pub fn intersect(self, other: Ty) -> Ty {
        let elem = match (self.elem, other.elem) {
            (Some(a), Some(b)) => Some(intern(a.intersect(*b))),
            (a, b) => a.or(b),
        };
        let mut kinds = self.kinds & other.kinds;
        if self.sequence_conflict(other) {
            kinds &= !SEQUENCE_BIT;
        }
        // Records of two different trails have nothing in common.
        if matches!((self.trail(), other.trail()), (Some(a), Some(b)) if a != b) {
            kinds &= !RECORD_BIT;
        }
        let funcs = match (self.func_set(), other.func_set()) {
            (Some(a), Some(b)) => {
                let common: Vec<FnRef> = a.0.iter().filter(|f| b.0.contains(f)).copied().collect();
                if common.is_empty() {
                    kinds &= !FUNC_BIT;
                    None
                } else {
                    Some(intern_fns(common))
                }
            }
            (a, b) => a.or(b),
        };
        Ty::make(
            kinds,
            elem,
            self.trail().or(other.trail()),
            funcs,
            self.seq.or(other.seq),
        )
    }

    /// The kinds of `self` that are not in `other`. An array part is removed
    /// only if `other` accepts every array `self` may hold.
    pub fn without(self, other: Ty) -> Ty {
        let mut kinds = self.kinds & !other.kinds;
        if self.contains(Kind::Sequence)
            && other.contains(Kind::Sequence)
            && !self
                .only(Kind::Sequence)
                .is_subset(other.only(Kind::Sequence))
        {
            kinds |= SEQUENCE_BIT;
        }
        if self.contains(Kind::Array)
            && other.contains(Kind::Array)
            && !self.array_part().is_subset(other.array_part())
        {
            kinds |= ARRAY_BIT;
        }
        if self.contains(Kind::Record)
            && other.contains(Kind::Record)
            && !self.only(Kind::Record).is_subset(other.only(Kind::Record))
        {
            kinds |= RECORD_BIT;
        }
        if self.contains(Kind::Func)
            && other.contains(Kind::Func)
            && !self.func_part().is_subset(other.func_part())
        {
            kinds |= FUNC_BIT;
        }
        Ty::make(kinds, self.elem, self.trail, self.funcs, self.seq)
    }

    fn array_part(self) -> Ty {
        Ty::make(self.kinds & ARRAY_BIT, self.elem, None, None, None)
    }

    /// Every value of `self` is also a value of `other`: no kind of `self`
    /// is outside `other`, and arrays hold elements `other` accepts.
    pub fn is_subset(self, other: Ty) -> bool {
        if self.kinds & !other.kinds != 0 {
            return false;
        }
        if self.contains(Kind::Sequence)
            && let Some(expected) = other.seq
            && self.seq.is_none_or(|actual| !actual.is_subset(*expected))
        {
            return false;
        }
        // Records fit if `other` takes any trail, or theirs.
        if self.contains(Kind::Record) {
            match (self.trail(), other.trail()) {
                (_, None) => {}
                (Some(a), Some(b)) if a == b => {}
                _ => return false,
            }
        }
        // Functions fit if `other` takes any function, or all of them.
        if self.contains(Kind::Func) {
            match (self.funcs(), other.funcs()) {
                (_, None) => {}
                (None, Some(_)) => return false,
                (Some(a), Some(b)) if a.iter().all(|f| b.contains(f)) => {}
                _ => return false,
            }
        }
        match (self.elem, other.elem) {
            _ if !self.contains(Kind::Array) => true,
            (_, None) => true,
            (None, Some(_)) => false,
            (Some(a), Some(b)) => a.is_subset(*b),
        }
    }

    pub fn is_never(self) -> bool {
        self.kinds == 0
    }

    pub fn contains(self, kind: Kind) -> bool {
        self.kinds & kind.bit() != 0
    }

    /// May be void, along with other kinds: a "maybe" type like `int?`.
    pub fn is_maybe(self) -> bool {
        self.contains(Kind::Void) && self.is_union()
    }

    /// The single kind of this type, if it has exactly one.
    pub fn as_kind(self) -> Option<Kind> {
        let mut it = self.kinds();
        match (it.next(), it.next()) {
            (Some(k), None) => Some(k),
            _ => None,
        }
    }

    /// A type with two or more kinds is represented as a boxed value at runtime.
    /// A value of type `int` is known to be an int, so it can be kept as a
    /// raw 64-bit number. A value of type `int|string` could be either, so
    /// it must carry its tag along with it: a "box".
    pub fn is_union(self) -> bool {
        self.kinds.count_ones() > 1
    }

    /// The part of this type of one kind: `Ty::of(kind)`, but keeping the
    /// element type of arrays.
    pub fn only(self, kind: Kind) -> Ty {
        Ty::make(kind.bit(), self.elem, self.trail, self.funcs, self.seq)
    }

    pub fn kinds(self) -> impl Iterator<Item = Kind> {
        Kind::ALL.into_iter().filter(move |k| self.contains(*k))
    }

    /// Values of this type live on the heap and must be freed: strings,
    /// arrays, and boxes of union types. `int`, `float` and `boolean` are
    /// plain numbers in a register or stack slot, and `void` is no value at
    /// all.
    ///
    /// A function value is an object `{ id, captures... }`: one made by a
    /// lambda that captured something is on the heap; any other is in the
    /// program's data, never freed.
    pub fn needs_drop(self) -> bool {
        self == Ty::STR
            || matches!(
                self.as_kind(),
                Some(Kind::Array | Kind::Record | Kind::Sequence)
            )
            || (self.as_kind() == Some(Kind::Func) && !self.funcs_copy())
            || self.is_union()
    }

    /// The function values of this type capture nothing, so they are only
    /// the shared objects in the program's data: copying one is free.
    fn funcs_copy(self) -> bool {
        self.funcs()
            .is_some_and(|fs| fs.iter().all(|f| f.captures.is_empty()))
    }

    /// Values of this type follow the `Copy` trail: they are copied where
    /// other values move, and a borrowed one can be given away (as a copy).
    /// These are the types whose values are only numbers: `int`, `float`,
    /// `boolean`, `void`, and unions of them such as `numeric` or `int?`.
    /// Copying one costs no more than moving it (a register, or a 16-byte
    /// box), unlike a string or an array, whose copy grows with its size and
    /// must be asked for with `copy`.
    ///
    /// So are functions that capture nothing (see `needs_drop`).
    pub fn is_copy(self) -> bool {
        !self.contains(Kind::Str)
            && !self.contains(Kind::Array)
            && !self.contains(Kind::Sequence)
            && !self.contains(Kind::Record)
            && (!self.contains(Kind::Func) || self.funcs_copy())
    }

    /// Whether functions are among the values of this type, or of its
    /// elements: values that cannot be compared.
    pub fn has_funcs(self) -> bool {
        self.contains(Kind::Func) || self.elem.is_some_and(|e| e.has_funcs())
    }

    /// Whether a value stored where this type is declared would forget
    /// something about itself: the trail of a record (`Any`, a bound such
    /// as `Show`), the elements of an array (`Array`), or which function it
    /// is (`Function`), here or in the elements (`[Any]`). A field declared
    /// so has as type what the program stores in it (see `typeck`).
    pub fn is_open(self) -> bool {
        (self.contains(Kind::Sequence) && self.seq.is_none())
            || (self.contains(Kind::Record) && self.trail.is_none())
            || (self.contains(Kind::Array) && self.elem.is_none())
            || (self.contains(Kind::Func) && self.funcs.is_none())
            || self.elem.is_some_and(|e| e.is_open())
    }

    /// Whether this type names functions a value may be (at its top or in
    /// its elements): a function value, which cannot be compared. (`Any`
    /// may be a function too, but says nothing about which: values of it
    /// are tested while the program runs.)
    pub fn holds_funcs(self) -> bool {
        self.funcs().is_some() || self.elem.is_some_and(|e| e.holds_funcs())
    }

    /// Bit mask of the kinds, as used by runtime type checks.
    pub fn mask(self) -> i64 {
        self.kinds as i64
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == Ty::ANY {
            return f.write_str("Any");
        }
        if self.is_maybe() {
            // "something or nothing": `int?`, `(int|string)?`
            let base = self.without(Ty::VOID);
            return if base.is_union() && base != Ty::NUMERIC && base != Ty::ITERABLE {
                write!(f, "({base})?")
            } else {
                write!(f, "{base}?")
            };
        }
        match *self {
            Ty::NEVER => f.write_str("Never"),
            Ty::NUMERIC => f.write_str("Numeric"),
            Ty::ITERABLE => f.write_str("Iterable"),
            t => {
                let names: Vec<String> = t
                    .kinds()
                    .map(|k| match (k, t.elem, t.trail) {
                        (Kind::Array, Some(e), _) => format!("[{e}]"),
                        (Kind::Sequence, _, _) if t.seq.is_some() => {
                            format!("Sequence[{}]", t.seq.unwrap())
                        }
                        (Kind::Record, _, Some(name)) => name.to_string(),
                        _ => k.name().to_string(),
                    })
                    .collect();
                f.write_str(&names.join("|"))
            }
        }
    }
}

impl fmt::Debug for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lattice() {
        assert!(Ty::INT.is_subset(Ty::NUMERIC));
        assert!(!Ty::STR.is_subset(Ty::NUMERIC));
        assert!(Ty::NEVER.is_subset(Ty::INT));
        assert_eq!(Ty::INT.union(Ty::FLOAT), Ty::NUMERIC);
        assert_eq!(Ty::ANY.intersect(Ty::STR), Ty::STR);
        assert_eq!(Ty::NUMERIC.as_kind(), None);
        assert_eq!(Ty::FLOAT.as_kind(), Some(Kind::Float));
        assert_eq!(Ty::INT.union(Ty::STR).to_string(), "Int|String");
        assert_eq!(Ty::ANY.to_string(), "Any");
    }

    #[test]
    fn maybe_types() {
        let maybe_int = Ty::INT.union(Ty::VOID);
        assert!(maybe_int.is_maybe());
        assert!(!Ty::VOID.is_maybe());
        assert_eq!(maybe_int.to_string(), "Int?");
        assert_eq!(
            Ty::INT.union(Ty::STR).union(Ty::VOID).to_string(),
            "(Int|String)?"
        );
        assert_eq!(maybe_int.without(Ty::VOID), Ty::INT);
    }

    #[test]
    fn arrays() {
        let ints = Ty::array(Ty::INT);
        let strs = Ty::array(Ty::STR);
        let nested = Ty::array(ints);
        assert_eq!(ints.to_string(), "[Int]");
        assert_eq!(nested.to_string(), "[[Int]]");
        assert_eq!(ints, Ty::array(Ty::INT));
        assert!(ints.is_subset(Ty::ARRAY));
        assert!(ints.is_subset(Ty::ITERABLE));
        assert!(!ints.is_subset(strs));
        assert!(!Ty::ARRAY.is_subset(ints));
        // an empty array literal fits any array type
        assert!(Ty::array(Ty::NEVER).is_subset(ints));
        assert_eq!(ints.union(strs), Ty::array(Ty::INT.union(Ty::STR)));
        assert_eq!(ints.union(Ty::ARRAY), Ty::ARRAY);
        assert_eq!(Ty::ARRAY.intersect(ints), ints);
        assert_eq!(ints.elem(), Some(Ty::INT));
        assert_eq!(Ty::ARRAY.elem(), Some(Ty::ANY));
        assert_eq!(Ty::INT.elem(), None);
        assert!(ints.needs_drop());
        assert_eq!(ints.union(Ty::VOID).to_string(), "[Int]?");
        assert_eq!(ints.union(Ty::INT).without(Ty::ARRAY), Ty::INT);
        assert_eq!(ints.union(Ty::INT).only(Kind::Array), ints);
    }

    #[test]
    fn sequences() {
        let ints = Ty::sequence(Ty::INT);
        let floats = Ty::sequence(Ty::FLOAT);
        assert!(ints.is_subset(Ty::ITERABLE) && !ints.is_subset(Ty::ARRAY));
        assert!(ints.is_subset(Ty::ANY) && ints.needs_drop());
        assert!(ints.intersect(floats).is_never());
        assert_eq!(Ty::SEQUENCE.intersect(ints), ints);
        assert_eq!(ints.union(Ty::VOID).without(Ty::VOID), ints);
        assert_eq!(ints.union(Ty::ANY), Ty::ANY);
        assert_eq!(ints.without(floats), ints);
        assert!(Ty::array(ints).sequence_conflict(Ty::array(floats)));
    }

    #[test]
    fn functions() {
        let double = Ty::func(FnRef::new("double", &[]));
        let adder = Ty::func(FnRef::new("main$lambda1", &[Ty::INT]));
        let either = double.union(adder);
        assert_eq!(double.to_string(), "Function");
        assert!(double.is_subset(Ty::FUNC) && double.is_subset(Ty::ANY));
        assert!(!Ty::FUNC.is_subset(double));
        assert!(double.is_subset(either) && !either.is_subset(double));
        assert_eq!(either, adder.union(double), "sets are kept sorted");
        assert_eq!(either.funcs().unwrap().len(), 2);
        assert_eq!(Ty::FUNC.intersect(double), double);
        assert!(double.intersect(adder).is_never());
        assert_eq!(either.intersect(double), double);
        // only a function that captured something lives on the heap
        assert!(double.is_copy() && !double.needs_drop());
        assert!(!adder.is_copy() && adder.needs_drop());
        assert!(!either.is_copy());
        assert!(double.union(Ty::VOID).is_maybe());
        assert_eq!(double.union(Ty::VOID).without(Ty::VOID), double);
        assert!(Ty::array(double).has_funcs() && !Ty::array(Ty::INT).has_funcs());
        assert!(Ty::array(double).holds_funcs() && !Ty::ANY.holds_funcs());
        let nested = Ty::func(FnRef::new("main$lambda2", &[adder]));
        assert_eq!(nested.depth(), 2);
        assert_eq!(Ty::func(FnRef::new("main$lambda1", &[Ty::INT])), adder);
    }

    #[test]
    fn records() {
        let fruit = Ty::record("Fruit");
        let shop = Ty::record("Shop");
        assert_eq!(fruit, Ty::record("Fruit"));
        assert_eq!(fruit.to_string(), "Fruit");
        assert_eq!(fruit.union(Ty::VOID).to_string(), "Fruit?");
        assert!(fruit.is_subset(Ty::ANY));
        assert!(!fruit.is_subset(shop));
        assert!(!Ty::ANY.is_subset(fruit));
        assert_eq!(Ty::ANY.intersect(fruit), fruit);
        assert!(fruit.intersect(shop).is_never());
        assert!(fruit.clashes(shop) && !fruit.clashes(fruit));
        assert!(Ty::array(fruit).clashes(Ty::array(shop)));
        assert_eq!(fruit.union(Ty::VOID).without(Ty::VOID), fruit);
        assert_eq!(fruit.union(Ty::INT).without(fruit), Ty::INT);
        assert_eq!(fruit.union(Ty::INT).without(shop), fruit.union(Ty::INT));
        assert!(fruit.needs_drop() && !fruit.is_copy());
        assert_eq!(fruit.union(Ty::ANY), Ty::ANY);
        assert_eq!(Ty::array(fruit).trails(), vec!["Fruit"]);
    }
}
