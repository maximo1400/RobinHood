//! The VM's 4-byte value and the typed argument of a native.

use core::fmt;

use crate::natives_table::ArgKind;

/// Raw 4-byte VM slot: an `i32`, a `bool` (`0`/`1`), the bits of an `f32`, or an engine handle (`0` = NULL).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value(pub u32);

impl Value {
    pub const NULL: Self = Self(0);
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(1);

    pub const fn from_u32(v: u32) -> Self {
        Self(v)
    }

    pub const fn from_i32(v: i32) -> Self {
        Self(v as u32)
    }

    pub const fn from_bool(v: bool) -> Self {
        Self(v as u32)
    }

    pub const fn as_u32(self) -> u32 {
        self.0
    }

    pub const fn as_i32(self) -> i32 {
        self.0 as i32
    }

    pub const fn as_bool(self) -> bool {
        self.0 != 0
    }
}

/// Argument passed to [`crate::NativeHost::call`]: a VM value with the [`ArgKind`] of its parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NativeArg {
    Int(i32),
    Bool(bool),
    Float(f32),
    /// Engine handle (`actor`, `location`, `gate`, ...); `0` = NULL.
    Handle(ArgKind, u32),
    /// Domain code (`text`, `msg`, `anim_id`, `action`, `dir`, `posture`, `style`).
    Code(ArgKind, i32),
    Any(u32),
}

impl NativeArg {
    pub fn from_raw(kind: ArgKind, raw: u32) -> Self {
        match kind {
            ArgKind::Int => Self::Int(raw as i32),
            ArgKind::Bool => Self::Bool(raw != 0),
            ArgKind::Float => Self::Float(f32::from_bits(raw)),
            ArgKind::Any => Self::Any(raw),
            k if k.is_handle() => Self::Handle(k, raw),
            k => Self::Code(k, raw as i32),
        }
    }

    pub fn raw_u32(self) -> u32 {
        match self {
            Self::Int(v) | Self::Code(_, v) => v as u32,
            Self::Bool(b) => u32::from(b),
            Self::Float(f) => f.to_bits(),
            Self::Handle(_, h) | Self::Any(h) => h,
        }
    }
}

impl fmt::Display for NativeArg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "int:{v}"),
            Self::Bool(b) => write!(f, "bool:{b}"),
            Self::Float(v) => write!(f, "float:{v}"),
            Self::Handle(k, 0) => write!(f, "{k}:null"),
            Self::Handle(k, h) => write!(f, "{k}:{h:#010x}"),
            Self::Code(k, v) => write!(f, "{k}:{v}"),
            Self::Any(v) => write!(f, "any:{v:#010x}"),
        }
    }
}
