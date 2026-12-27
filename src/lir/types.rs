use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scalar {
    I1,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Ptr,
}

/// A scalar or a fixed-width vector. A pointer is always a scalar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Type {
    kind: Scalar,
    lanes: u8,
}

impl Type {
    const fn new(kind: Scalar) -> Self {
        Self { kind, lanes: 1 }
    }
    pub const I1: Self = Self::new(Scalar::I1);
    pub const I8: Self = Self::new(Scalar::I8);
    pub const I16: Self = Self::new(Scalar::I16);
    pub const I32: Self = Self::new(Scalar::I32);
    pub const I64: Self = Self::new(Scalar::I64);
    pub const F32: Self = Self::new(Scalar::F32);
    pub const F64: Self = Self::new(Scalar::F64);
    pub const PTR: Self = Self::new(Scalar::Ptr);
    pub fn scalar(self) -> Self {
        Self::new(self.kind)
    }
    pub fn lanes(self) -> usize {
        self.lanes as usize
    }
    pub fn vector(self, n: u8) -> Option<Self> {
        (self.lanes == 1
            && self != Self::PTR
            && matches!(n, 2 | 4 | 8 | 16 | 32 | 64)
            && self.bits() * n as usize <= 512)
            .then_some(Self { lanes: n, ..self })
    }
    pub fn mask(self) -> Self {
        Self {
            kind: Scalar::I1,
            ..self
        }
    }
    pub fn bits(self) -> usize {
        match self.kind {
            Scalar::I1 => 1,
            Scalar::I8 => 8,
            Scalar::I16 => 16,
            Scalar::I32 | Scalar::F32 => 32,
            _ => 64,
        }
    }
    pub fn bytes(self) -> usize {
        self.bits().div_ceil(8) * self.lanes()
    }
    pub fn float(self) -> bool {
        matches!(self.kind, Scalar::F32 | Scalar::F64)
    }
    pub fn integer(self) -> bool {
        !self.float() && self != Self::PTR
    }
    pub fn parse(name: &str) -> Option<Self> {
        let (n, kind) = if let Some(rest) = name.strip_prefix('v') {
            let pos = rest.find(['i', 'f'])?;
            (Some(rest[..pos].parse::<u8>().ok()?), &rest[pos..])
        } else {
            (None, name)
        };
        let t = match kind {
            "i1" => Self::I1,
            "i8" => Self::I8,
            "i16" => Self::I16,
            "i32" => Self::I32,
            "i64" => Self::I64,
            "f32" => Self::F32,
            "f64" => Self::F64,
            "ptr" => Self::PTR,
            _ => return None,
        };
        if let Some(n) = n {
            t.vector(n)
        } else {
            Some(t)
        }
    }
}
impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.lanes > 1 {
            write!(f, "v{}", self.lanes)?;
        }
        if *self == Self::PTR {
            return f.write_str("ptr");
        }
        write!(f, "{}{}", if self.float() { "f" } else { "i" }, self.bits())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cast {
    Trunc,
    Zext,
    Sext,
    Fptrunc,
    Fpext,
}
impl Cast {
    pub fn name(self) -> &'static str {
        match self {
            Self::Trunc => "trunc",
            Self::Zext => "zext",
            Self::Sext => "sext",
            Self::Fptrunc => "fptrunc",
            Self::Fpext => "fpext",
        }
    }
}
