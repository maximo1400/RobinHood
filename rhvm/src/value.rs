//! VM 4-byte value representation and typed native argument wrapper.

use core::fmt;

use crate::natives_table::ArgKind;

/// Raw 32-bit VM slot value.
///
/// Inside the VM, every register (`G`, `H`, `S`, `T`), parameter slot, and return slot
/// holds a 4-byte value representing an `i32`, `bool` (`0`/`1`), `f32` bit pattern,
/// or engine handle (`0` = NULL).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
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
        Self(if v { 1 } else { 0 })
    }

    pub fn from_f32(v: f32) -> Self {
        Self(v.to_bits())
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

    pub fn as_f32(self) -> f32 {
        f32::from_bits(self.0)
    }
}

impl From<u32> for Value {
    fn from(v: u32) -> Self {
        Self(v)
    }
}

impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Self(v as u32)
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::from_bool(v)
    }
}

impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Self::from_f32(v)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({:#010x})", self.as_i32(), self.0)
    }
}

/// Typed argument passed to [`crate::NativeHost::call`], pairing a 4-byte VM value
/// with the parameter [`ArgKind`] from `notes/natives.json`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NativeArg {
    Int(i32),
    Bool(bool),
    Float(f32),
    /// Typed engine handle (`actor`, `pc`, `npc`, `location`, `gate`, `patch`, `path`, ...);
    /// `0` denotes NULL.
    Handle(ArgKind, u32),
    /// Typed domain code (`text`, `msg`, `anim_id`, `action`, `dir`, `posture`, `style`).
    Code(ArgKind, i32),
    /// Untyped 32-bit value (`any`).
    Any(u32),
}

impl NativeArg {
    /// Constructs a [`NativeArg`] from a parameter [`ArgKind`] and raw 32-bit VM word.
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

    pub const fn kind(self) -> ArgKind {
        match self {
            Self::Int(_) => ArgKind::Int,
            Self::Bool(_) => ArgKind::Bool,
            Self::Float(_) => ArgKind::Float,
            Self::Handle(k, _) | Self::Code(k, _) => k,
            Self::Any(_) => ArgKind::Any,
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

    pub fn as_i32(self) -> i32 {
        self.raw_u32() as i32
    }

    pub fn as_bool(self) -> bool {
        self.raw_u32() != 0
    }

    pub fn as_f32(self) -> f32 {
        f32::from_bits(self.raw_u32())
    }

    pub fn as_handle(self) -> u32 {
        self.raw_u32()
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
