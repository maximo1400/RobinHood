//! Script VM for the `.scb` mission scripts (`SBSCRIPT` v1.5): loader, interpreter, native table,
//! recorded sequences.

pub mod error;
pub mod host;
pub mod natives_table;
pub mod reader;
pub mod scb;
pub mod sequence;
pub mod value;
pub mod vm;

pub use error::{Fault, HostError, LoadError, VmError};
pub use host::{NativeHost, NestedCall, TraceHost};
pub use natives_table::{ArgKind, NATIVES, native_sig};
pub use scb::{Instruction, Operand, Script};
pub use sequence::{RecordedAction, Sequence, SequenceStep};
pub use value::{NativeArg, Value};
pub use vm::{ExecutionResult, MissionVm, VmInstance};
