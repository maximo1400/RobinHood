//! Errors of loading a `.scb`, running it, and the native host.

use core::fmt;

use crate::scb::Operand;

macro_rules! display {
    ($ty:ident, $self:ident, $f:ident, $body:expr) => {
        impl fmt::Display for $ty {
            fn fmt(&$self, $f: &mut fmt::Formatter<'_>) -> fmt::Result {
                $body
            }
        }

        impl std::error::Error for $ty {}
    };
}

#[derive(Debug)]
pub enum LoadError {
    UnexpectedEof { pos: usize, need: usize, end: usize },
    BadMagic([u8; 8]),
    UnsupportedVersion(u32),
    TrailingBytes { remaining: usize, pos: usize },
    UnknownOpcode { class_name: String, quad_index: usize, op: u8 },
}

display!(LoadError, self, f, match self {
    Self::UnexpectedEof { pos, need, end } => {
        write!(f, "unexpected EOF at {pos:#x} (need {need} bytes, end {end:#x})")
    }
    Self::BadMagic(magic) => write!(f, "bad .scb magic {magic:?} (expected b\"SBSCRIPT\")"),
    Self::UnsupportedVersion(bits) => {
        write!(f, "unsupported .scb version {} (expected 1.5)", f32::from_bits(*bits))
    }
    Self::TrailingBytes { remaining, pos } => write!(f, "{remaining} trailing unparsed bytes at {pos:#x}"),
    Self::UnknownOpcode { class_name, quad_index, op } => {
        write!(f, "unknown opcode {op:#04x} in {class_name} quad {quad_index}")
    }
});

/// Error returned by a [`crate::NativeHost`].
#[derive(Debug)]
pub struct HostError(pub String);

display!(HostError, self, f, f.write_str(&self.0));

/// Error of one script run.
#[derive(Debug)]
pub enum VmError {
    ClassNotFound(usize),
    FunctionNotFound { class_name: String, func_name: String },
    WrongArgCount { class_name: String, func_name: String, expected: usize, got: usize },
    Fault { class_name: String, pc: usize, fault: Fault },
}

display!(VmError, self, f, match self {
    Self::ClassNotFound(index) => write!(f, "script class not found: index {index}"),
    Self::FunctionNotFound { class_name, func_name } => {
        write!(f, "function {func_name} not found in class {class_name}")
    }
    Self::WrongArgCount { class_name, func_name, expected, got } => {
        write!(f, "{class_name}.{func_name}: expected {expected} args, got {got}")
    }
    Self::Fault { class_name, pc, fault } => write!(f, "{fault} in {class_name} at quad {pc}"),
});

/// What went wrong at one instruction.
#[derive(Debug)]
pub enum Fault {
    EmptyOpcode,
    EndFuncReached,
    PcOutOfBounds { quad_count: usize },
    CallDepthExceeded { max_depth: usize },
    BudgetExceeded { budget: usize },
    DivisionByZero,
    InvalidParamOffset(u32),
    InvalidOperand(Operand),
    UnknownNative(u32),
    NativeArgCountMismatch { index: u16, expected: usize, got: usize },
    Host { index: u16, error: HostError },
}

display!(Fault, self, f, match self {
    Self::EmptyOpcode => write!(f, "VMCore::Empty executed"),
    Self::EndFuncReached => write!(f, "EndFunction reached without Return"),
    Self::PcOutOfBounds { quad_count } => write!(f, "pc out of bounds (len {quad_count})"),
    Self::CallDepthExceeded { max_depth } => write!(f, "call stack depth exceeded {max_depth}"),
    Self::BudgetExceeded { budget } => write!(f, "instruction budget ({budget}) exceeded"),
    Self::DivisionByZero => write!(f, "integer division by zero"),
    Self::InvalidParamOffset(offset) => write!(f, "invalid param offset {offset}"),
    Self::InvalidOperand(op) => write!(f, "invalid operand {op:?}"),
    Self::UnknownNative(index) => write!(f, "unknown native #{index}"),
    Self::NativeArgCountMismatch { index, expected, got } => {
        write!(f, "native #{index} expected {expected} args, got {got}")
    }
    Self::Host { index, error } => write!(f, "native #{index} host error ({error})"),
});
