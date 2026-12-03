//! Robin Hood: The Legend of Sherwood — `.scb` script VM (`SBSCRIPT` v1.5).
//!
//! Standalone, SDL-free implementation of the mission script loader, 48-opcode VM interpreter,
//! 265-entry native signature table, and `BeginSequence`/`Record*`/`EndSequence` action builder.

pub mod error;
pub mod host;
pub mod natives_table;
pub mod reader;
pub mod scb;
pub mod sequence;
pub mod value;
pub mod vm;

pub use error::{HostError, LoadError, VmError};
pub use host::{NativeHost, TraceEntry, TraceHost};
pub use natives_table::{
    ArgKind, NATIVES, NameSource, NativeSig, PurposeConfidence, ReturnKind, ThunkReturn,
    native_by_name, native_sig,
};
pub use scb::{Func, Instruction, Operand, Quad, Script, ScriptClass, Storage, Var, VarType};
pub use sequence::{RecordedAction, Sequence, SequenceBuilder, SequenceStep};
pub use value::{NativeArg, Value};
pub use vm::{EventHandler, ExecutionResult, MissionVm, StartupReport, VmInstance};
