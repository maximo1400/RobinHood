//! The host interface of the natives, and a host that logs them.

use core::fmt;
use std::collections::HashMap;

use crate::error::{HostError, VmError};
use crate::natives_table::native_sig;
use crate::sequence::{RecordedAction, Sequence};
use crate::value::{NativeArg, Value};

/// Implemented by the game engine, and by [`TraceHost`] for runs without it.
pub trait NativeHost {
    /// Runs native `index` (0..265).
    fn call(&mut self, index: u16, args: &[NativeArg]) -> Result<Value, HostError>;

    /// `EndSequence` (#31) completed a [`Sequence`].
    fn submit_sequence(&mut self, _sequence: Sequence) -> Result<(), HostError> {
        Ok(())
    }

    /// A `Record*` native was called outside `BeginSequence` .. `EndSequence`.
    fn on_unsequenced_record(&mut self, _action: RecordedAction) -> Result<(), HostError> {
        Ok(())
    }

    /// The VM enters a handler.
    fn enter_handler(&mut self, _class_name: &str, _object_id: Option<u32>, _handler_name: &str) {}

    /// `Some`: native `index` runs that script handler instead of [`Self::call`] (#108 `CallFilterAIEvent`,
    /// `0x578690` → `FUN_004032a0`). The VM runs it before the calling handler goes on and hands its outcome to
    /// [`Self::nested_return`].
    fn nested_call(&mut self, _index: u16, _args: &[NativeArg]) -> Option<NestedCall> {
        None
    }

    /// The result of native `index` from the handler [`Self::nested_call`] asked for.
    fn nested_return(&mut self, _index: u16, _result: Result<Option<Value>, VmError>) -> Value {
        Value::ZERO
    }
}

/// A script handler run by a native: class, function and arguments (padded or cut to its parameters).
#[derive(Debug, Clone)]
pub struct NestedCall {
    pub class_index: usize,
    pub func_name: &'static str,
    pub args: Vec<Value>,
}

/// One native call logged by [`TraceHost`].
#[derive(Debug)]
pub struct TraceEntry {
    /// `Class.Handler`.
    pub caller: String,
    pub index: u16,
    pub args: Vec<NativeArg>,
    pub ret: Value,
}

impl fmt::Display for TraceEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sig = native_sig(self.index).ok_or(fmt::Error)?;
        let args: Vec<String> = self.args.iter().map(ToString::to_string).collect();
        write!(f, "[{}] #{:03} {}({})", self.caller, self.index, sig.name, args.join(", "))?;
        match sig.returns {
            Some(kind) => write!(f, " -> {}", NativeArg::from_raw(kind, self.ret.0)),
            None => Ok(()),
        }
    }
}

/// Made-up handles of [`TraceHost`]: `tag << 24 | sub | index`.
const ACTOR: u32 = 0x0100_0000;
const REPULSOR: u32 = 0x0800_0000;
const TEMP_LOCATION: u32 = 0x0900_0000;
const PC: u32 = ACTOR | 0x0010_0000;
const SPECIAL: u32 = ACTOR | 0x0020_0000;
const GANG: u32 = ACTOR | 0x0030_0000;
const TEAM: u32 = ACTOR | 0x0040_0000;

fn handle(base: u32, index: u32) -> u32 {
    if (index as i32) < 0 { 0 } else { base | (index & 0xffff) }
}

/// [`NativeHost`] that logs every call and answers with what the script set before, or a plain default.
#[derive(Debug, Default)]
pub struct TraceHost {
    pub log: Vec<TraceEntry>,
    pub sequences: Vec<Sequence>,
    pub unsequenced_records: Vec<RecordedAction>,
    /// Value of the native that reads it, by that native's number and its first two arguments.
    state: HashMap<(u16, u32, u32), u32>,
    caller: String,
    object_id: Option<u32>,
    level: u32,
    handles_made: [u32; 2],
}

impl TraceHost {
    fn set(&mut self, reader: u16, key: (u32, u32), value: u32) -> u32 {
        self.state.insert((reader, key.0, key.1), value);
        1
    }

    fn new_handle(&mut self, base: u32) -> u32 {
        let count = &mut self.handles_made[usize::from(base == REPULSOR)];
        *count += 1;
        handle(base, *count)
    }

    fn dispatch(&mut self, index: u16, args: &[NativeArg]) -> u32 {
        let arg = |i: usize| args.get(i).map_or(0, |a| a.raw_u32());
        let (a, b, c) = (arg(0), arg(1), arg(2));
        let got = |index: u16, b: u32| self.state.get(&(index, a, b)).copied();
        match index {
            0 | 1 => self.set(2, (a, 0), b),
            92 | 94 | 260 => self.set(index - 1, (a, 0), b),
            123 | 125 => self.set(index + 1, (a, 0), b),
            143 => self.set(142, (a, 0), b),
            175 => self.set(201, (a, 0), b),
            180 => self.set(181, (a, 0), b),
            186..=189 => self.set(index - 4, (a, 0), b),
            194 | 196 => self.set(index - 1, (a, 0), b),
            117 => self.set(118, (a, b), c),
            198 => self.set(197, (a, b), c),
            237 => self.set(236, (0, 0), a),
            99 => self.set(222, (a, 0), 1),
            113 | 114 => self.set(240, (a, 0), u32::from(index == 114)),
            145 | 146 => self.set(144, (a, 0), u32::from(index == 145)),
            178 | 179 => self.set(223, (a, 0), u32::from(index == 178)),

            2 | 91 | 93 | 124 | 126 | 142 | 144 | 181..=185 | 193 | 195 | 201 | 222 | 223 | 236 | 259 => {
                got(index, 0).unwrap_or(0)
            }
            118 | 197 => got(index, b).unwrap_or(0),
            240 => u32::from(a != 0 && got(240, 0) != Some(0)),
            234 => {
                let mut won = self.state.iter().filter(|(k, _)| k.0 == 223).map(|(_, &v)| v != 0).peekable();
                u32::from(won.peek().is_some() && won.all(|w| w))
            }

            3..=9 => handle(u32::from(index - 2) << 24, a),
            10..=16 if a >> 16 == u32::from(index - 9) << 8 => a & 0xffff,
            10..=16 => u32::MAX,
            74 | 211 => self.object_id.filter(|_| index == 74).unwrap_or(PC),
            192 => self.object_id.unwrap_or(ACTOR),
            164 => handle(GANG, a),
            168 => handle(TEAM, a),
            215 => handle(SPECIAL, a),
            217 | 250 => handle(PC, a),
            95 | 213 => self.new_handle(TEMP_LOCATION),
            224 => self.new_handle(REPULSOR),

            30 => {
                self.level = 0;
                1
            }
            32 => {
                self.level += 1;
                self.level
            }
            79 => u32::from(a & 0xffff_0000 == PC),
            80..=82 => u32::from(a & 0xffff_0000 == ACTOR),
            85 => u32::from(a == 0),
            86 => u32::from(a == b),
            206 => a & b,
            207 => a | b,
            208 => a ^ b,
            18..=22 | 31 | 33..=57 | 59..=66 | 69..=71 | 96 | 115 | 116 | 147..=154 | 163 | 212 | 216 | 243 | 245
            | 249 => 1,
            _ => 0,
        }
    }
}

impl NativeHost for TraceHost {
    fn call(&mut self, index: u16, args: &[NativeArg]) -> Result<Value, HostError> {
        let sig = native_sig(index).ok_or_else(|| HostError(format!("unknown native #{index}")))?;
        let ret = sig.mask(Value(self.dispatch(index, args)));
        self.log.push(TraceEntry { caller: self.caller.clone(), index, args: args.to_vec(), ret });
        Ok(ret)
    }

    fn submit_sequence(&mut self, sequence: Sequence) -> Result<(), HostError> {
        self.sequences.push(sequence);
        Ok(())
    }

    fn on_unsequenced_record(&mut self, action: RecordedAction) -> Result<(), HostError> {
        self.unsequenced_records.push(action);
        Ok(())
    }

    fn enter_handler(&mut self, class_name: &str, object_id: Option<u32>, handler_name: &str) {
        self.caller = format!("{class_name}.{handler_name}");
        self.object_id = object_id;
    }
}
