//! Error types for `.scb` loading, VM execution, and native host dispatch.

use core::fmt;

/// Error returned while parsing or validating a `.scb` bytecode file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    Io(String),
    UnexpectedEof { pos: usize, need: usize, end: usize },
    BadMagic([u8; 8]),
    UnsupportedVersion(u32),
    TrailingBytes { remaining: usize, pos: usize },
    UnknownOpcode { class_name: String, quad_index: usize, op: u8 },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::UnexpectedEof { pos, need, end } => {
                write!(f, "unexpected EOF at {pos:#x} (need {need} bytes, end {end:#x})")
            }
            Self::BadMagic(magic) => {
                write!(f, "bad .scb magic {magic:?} (expected b\"SBSCRIPT\")")
            }
            Self::UnsupportedVersion(bits) => {
                write!(f, "unsupported .scb version {} (expected 1.5)", f32::from_bits(*bits))
            }
            Self::TrailingBytes { remaining, pos } => {
                write!(f, "{remaining} trailing unparsed bytes at {pos:#x}")
            }
            Self::UnknownOpcode { class_name, quad_index, op } => {
                write!(f, "unknown opcode {op:#04x} in {class_name} quad {quad_index}")
            }
        }
    }
}

impl std::error::Error for LoadError {}

impl From<std::io::Error> for LoadError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// Error returned by a [`crate::NativeHost`] implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostError {
    pub message: String,
}

impl HostError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HostError {}

/// Error returned by the VM interpreter during execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmError {
    ClassNotFound(String),
    ObjectNotFound(u32),
    FunctionNotFound { class_name: String, func_name: String },
    WrongArgCount { class_name: String, func_name: String, expected: usize, got: usize },
    EmptyOpcode { class_name: String, pc: usize },
    EndFuncReached { class_name: String, pc: usize },
    PcOutOfBounds { class_name: String, pc: usize, quad_count: usize },
    CallStackEmpty { class_name: String, pc: usize },
    CallDepthExceeded { class_name: String, pc: usize, max_depth: usize },
    BudgetExceeded { class_name: String, pc: usize, budget: usize },
    DivisionByZero { class_name: String, pc: usize },
    InvalidParamOffset { class_name: String, pc: usize, offset: u32 },
    InvalidStorageOffset { class_name: String, pc: usize, storage: &'static str, offset: u16 },
    UnknownNative { class_name: String, pc: usize, index: u32 },
    NativeArgCountMismatch { class_name: String, pc: usize, index: u16, expected: usize, got: usize },
    Host { class_name: String, pc: usize, index: u16, error: HostError },
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClassNotFound(name) => write!(f, "script class not found: {name}"),
            Self::ObjectNotFound(id) => write!(f, "script object not found: {id:#010x}"),
            Self::FunctionNotFound { class_name, func_name } => {
                write!(f, "function {func_name} not found in class {class_name}")
            }
            Self::WrongArgCount { class_name, func_name, expected, got } => {
                write!(f, "{class_name}.{func_name}: expected {expected} args, got {got}")
            }
            Self::EmptyOpcode { class_name, pc } => {
                write!(f, "VMCore::Empty executed in {class_name} at quad {pc}")
            }
            Self::EndFuncReached { class_name, pc } => {
                write!(f, "EndFunction reached without Return in {class_name} at quad {pc}")
            }
            Self::PcOutOfBounds { class_name, pc, quad_count } => {
                write!(f, "pc {pc} out of bounds (len {quad_count}) in {class_name}")
            }
            Self::CallStackEmpty { class_name, pc } => {
                write!(f, "empty call stack in {class_name} at quad {pc}")
            }
            Self::CallDepthExceeded { class_name, pc, max_depth } => {
                write!(f, "call stack depth exceeded {max_depth} in {class_name} at quad {pc}")
            }
            Self::BudgetExceeded { class_name, pc, budget } => {
                write!(f, "instruction budget ({budget}) exceeded in {class_name} at quad {pc}")
            }
            Self::DivisionByZero { class_name, pc } => {
                write!(f, "integer division by zero in {class_name} at quad {pc}")
            }
            Self::InvalidParamOffset { class_name, pc, offset } => {
                write!(f, "invalid param offset {offset} in {class_name} at quad {pc}")
            }
            Self::InvalidStorageOffset { class_name, pc, storage, offset } => {
                write!(f, "invalid {storage}{offset} offset in {class_name} at quad {pc}")
            }
            Self::UnknownNative { class_name, pc, index } => {
                write!(f, "unknown native #{index} in {class_name} at quad {pc}")
            }
            Self::NativeArgCountMismatch { class_name, pc, index, expected, got } => {
                write!(
                    f,
                    "native #{index} expected {expected} args, got {got} in {class_name} at quad {pc}"
                )
            }
            Self::Host { class_name, pc, index, error } => {
                write!(f, "native #{index} host error in {class_name} at quad {pc}: {error}")
            }
        }
    }
}

impl std::error::Error for VmError {}
