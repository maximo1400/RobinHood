//! Interpreter of the 48 opcodes (`VMCore` / `SBSimpleVirtualMachine`, `notes/scripts.md`).

use crate::error::{Fault, VmError};
use crate::host::{NativeHost, NestedCall};
use crate::natives_table::native_sig;
use crate::scb::{Instruction, Operand, Script, Storage};
use crate::sequence::{RecordedAction, Sequence, SequenceStep};
use crate::value::{NativeArg, Value};

/// Outcome of one handler.
#[derive(Clone, Copy, Debug)]
pub struct ExecutionResult {
    pub return_value: Option<Value>,
    pub steps: usize,
}

/// Persistent variables (`H`) of one class.
#[derive(Clone, Debug)]
pub struct VmInstance {
    pub h_vars: Vec<u32>,
}

#[derive(Default)]
struct Frame {
    params: Vec<u32>,
    locals: Vec<u32>,
    temps: Vec<u32>,
    last_call_return: u32,
}

/// A [`Script`] with one [`VmInstance`] per class.
#[derive(Clone, Debug, Default)]
pub struct MissionVm {
    pub script: Script,
    pub instances: Vec<VmInstance>,
    pub g_vars: Vec<u32>,
    pub max_call_depth: usize,
    /// Handlers run by a native of a running handler ([`NativeHost::nested_call`]).
    nesting: usize,
}

/// Handlers a native may run inside each other (#108 `CallFilterAIEvent` of a `FilterAIEvent`, ...) **[eng]**:
/// Game.exe recurses without a limit.
const MAX_NESTING: usize = 8;

impl MissionVm {
    pub fn new(script: Script) -> Self {
        let instances = script
            .classes
            .iter()
            .map(|cls| VmInstance { h_vars: vec![0; (cls.var_block_size as usize).div_ceil(4)] })
            .collect();
        Self { script, instances, g_vars: Vec::new(), max_call_depth: 256, nesting: 0 }
    }

    pub fn startup_index(&self) -> Option<usize> {
        self.script.class_index("StartUp")
    }

    /// Runs `StartUp.Initialize`, `Initialize` of every object class and `StartUp.PostInitialize`,
    /// with zero arguments and `budget` instructions each; returns the number of handlers and instructions.
    pub fn run_startup(&mut self, host: &mut dyn NativeHost, budget: usize) -> Result<(usize, usize), VmError> {
        let startup = self.startup_index();
        let objects = (0..self.script.classes.len()).filter(|&i| Some(i) != startup);
        let order = startup
            .into_iter()
            .chain(objects)
            .map(|i| (i, "Initialize"))
            .chain(startup.map(|i| (i, "PostInitialize")));
        let (mut handlers, mut steps) = (0, 0);
        for (idx, name) in order {
            if let Some(func) = self.script.classes[idx].func(name) {
                let args = vec![Value::ZERO; func.nparams()];
                steps += self.call_handler(idx, name, &args, host, budget)?.steps;
                handlers += 1;
            }
        }
        Ok((handlers, steps))
    }

    /// Calls function `func_name` of class `class_index`, executing up to `budget` instructions.
    pub fn call_handler(
        &mut self,
        class_index: usize,
        func_name: &str,
        args: &[Value],
        host: &mut dyn NativeHost,
        budget: usize,
    ) -> Result<ExecutionResult, VmError> {
        let cls = self.script.classes.get(class_index).ok_or(VmError::ClassNotFound(class_index))?;
        let names = || (cls.name.clone(), func_name.to_string());
        let func = cls.func(func_name).ok_or_else(|| {
            let (class_name, func_name) = names();
            VmError::FunctionNotFound { class_name, func_name }
        })?;
        if args.len() != func.nparams() {
            let (class_name, func_name) = names();
            return Err(VmError::WrongArgCount { class_name, func_name, expected: func.nparams(), got: args.len() });
        }
        host.enter_handler(&cls.name, cls.object_id(), func_name);
        let start = func.start as usize;

        // The run owns the variables, so that a nested handler (`run.nested`) can have them back for a while.
        let mut run = Run {
            g_vars: std::mem::take(&mut self.g_vars),
            h_vars: std::mem::take(&mut self.instances[class_index].h_vars),
            max_depth: self.max_call_depth,
            pc: start,
            frame: Frame { params: args.iter().map(|v| v.0).collect(), ..Frame::default() },
            callers: Vec::new(),
            params: Vec::new(),
            native_params: Vec::new(),
            native_return: Value::ZERO,
            sequence: None,
            nested: None,
        };
        let mut steps = 0;
        let result = loop {
            if steps >= budget {
                break Err(Fault::BudgetExceeded { budget });
            }
            steps += 1;
            let quads = &self.script.classes[class_index].quads;
            let Some(&instruction) = quads.get(run.pc) else {
                break Err(Fault::PcOutOfBounds { quad_count: quads.len() });
            };
            match run.step(instruction, host) {
                Ok(None) => {}
                Ok(Some(return_value)) => break Ok(ExecutionResult { return_value, steps }),
                Err(fault) => break Err(fault),
            }
            if let Some((index, call)) = run.nested.take() {
                if self.nesting >= MAX_NESTING {
                    break Err(Fault::CallDepthExceeded { max_depth: MAX_NESTING });
                }
                self.g_vars = std::mem::take(&mut run.g_vars);
                self.instances[class_index].h_vars = std::mem::take(&mut run.h_vars);
                self.nesting += 1;
                let result = self.call_nested(call, host, budget - steps);
                self.nesting -= 1;
                run.g_vars = std::mem::take(&mut self.g_vars);
                run.h_vars = std::mem::take(&mut self.instances[class_index].h_vars);
                if let Ok(r) = &result {
                    steps += r.steps;
                }
                let sig = native_sig(index).expect("nested native has a signature");
                run.native_return = sig.mask(host.nested_return(index, result.map(|r| r.return_value)));
            }
        };
        self.g_vars = run.g_vars;
        self.instances[class_index].h_vars = run.h_vars;
        result.map_err(|fault| VmError::Fault {
            class_name: self.script.classes[class_index].name.clone(),
            pc: run.pc,
            fault,
        })
    }

    /// A handler run by a native; arguments padded or cut to the function's parameters, as the engine calls
    /// handlers.
    fn call_nested(&mut self, call: NestedCall, host: &mut dyn NativeHost, budget: usize) -> Result<ExecutionResult, VmError> {
        let NestedCall { class_index, func_name, mut args } = call;
        let cls = self.script.classes.get(class_index).ok_or(VmError::ClassNotFound(class_index))?;
        if let Some(func) = cls.func(func_name) {
            args.resize(func.nparams(), Value::ZERO);
        }
        self.call_handler(class_index, func_name, &args, host, budget)
    }
}

/// State of one running handler.
struct Run {
    g_vars: Vec<u32>,
    h_vars: Vec<u32>,
    max_depth: usize,
    pc: usize,
    frame: Frame,
    /// Suspended frames with the instruction they continue at.
    callers: Vec<(Frame, usize)>,
    params: Vec<u32>,
    native_params: Vec<u32>,
    native_return: Value,
    /// Level and content of the sequence being recorded.
    sequence: Option<(u32, Sequence)>,
    /// A handler the last native asked to run ([`NativeHost::nested_call`]), with the native's number.
    nested: Option<(u16, NestedCall)>,
}

impl Run {
    fn slot(&mut self, op: Operand) -> Result<&mut u32, Fault> {
        let index = usize::from(op.offset / 4);
        let bank = match op.storage {
            Storage::Global => {
                // Grows on demand, like `VMArray`.
                if index >= self.g_vars.len() {
                    self.g_vars.resize(index + 1, 0);
                }
                &mut self.g_vars
            }
            Storage::Class => &mut self.h_vars,
            Storage::Local => &mut self.frame.locals,
            Storage::Temp => &mut self.frame.temps,
        };
        bank.get_mut(index).filter(|_| op.offset.is_multiple_of(4)).ok_or(Fault::InvalidOperand(op))
    }

    fn get(&mut self, op: Operand) -> Result<u32, Fault> {
        self.slot(op).copied()
    }

    /// Executes one instruction; `Some` = the handler ended, with its return value.
    fn step(&mut self, instruction: Instruction, host: &mut dyn NativeHost) -> Result<Option<Option<Value>>, Fault> {
        let mut next = self.pc + 1;
        match instruction {
            Instruction::Empty => return Err(Fault::EmptyOpcode),
            Instruction::EndFunc => return Err(Fault::EndFuncReached),
            Instruction::Nop => {}
            Instruction::Param(op) => {
                let v = self.get(op)?;
                self.params.push(v);
            }
            Instruction::BeginFunc { locals_size, temps_size } => {
                self.frame.locals = vec![0; usize::from(locals_size).div_ceil(4)];
                self.frame.temps = vec![0; usize::from(temps_size).div_ceil(4)];
            }
            Instruction::Call(target) => {
                if self.callers.len() + 1 >= self.max_depth {
                    return Err(Fault::CallDepthExceeded { max_depth: self.max_depth });
                }
                let called = Frame { params: std::mem::take(&mut self.params), ..Frame::default() };
                self.callers.push((std::mem::replace(&mut self.frame, called), next));
                next = target as usize;
            }
            Instruction::Return | Instruction::ReturnV(_) => {
                let value = match instruction {
                    Instruction::ReturnV(op) => Some(self.get(op)?),
                    _ => None,
                };
                let Some((caller, return_pc)) = self.callers.pop() else { return Ok(Some(value.map(Value))) };
                self.frame = caller;
                // A plain RETURN leaves the last value.
                if let Some(v) = value {
                    self.frame.last_call_return = v;
                }
                next = return_pc;
            }
            Instruction::GetParam { dst, offset } => {
                let fault = Fault::InvalidParamOffset(offset);
                let param = self.frame.params.get(offset as usize / 4).filter(|_| offset.is_multiple_of(4));
                *self.slot(dst)? = *param.ok_or(fault)?;
            }
            Instruction::SetParam { src, offset } => {
                if !offset.is_multiple_of(4) {
                    return Err(Fault::InvalidParamOffset(offset));
                }
                let value = self.get(src)?;
                let index = offset as usize / 4;
                if index >= self.frame.params.len() {
                    self.frame.params.resize(index + 1, 0);
                }
                self.frame.params[index] = value;
            }
            Instruction::GetReturn(dst) => *self.slot(dst)? = self.frame.last_call_return,
            Instruction::NativeParam(op) => {
                let v = self.get(op)?;
                self.native_params.push(v);
            }
            Instruction::NativeCall(index) => self.native_call(index, host)?,
            Instruction::NativeGetReturn(dst) => *self.slot(dst)? = self.native_return.0,
            // Unresolved jump of the compiler (H10_Yor_VL): `VMCore::Run` stops at pc -1.
            Instruction::Goto(u32::MAX) => return Ok(Some(None)),
            Instruction::Goto(target) => next = target as usize,
            Instruction::If { when, cond, target } => {
                if (self.get(cond)? != 0) == when {
                    next = target as usize;
                }
            }
            Instruction::Mov { dst, src } => *self.slot(dst)? = self.get(src)?,
            Instruction::LdI { dst, value } => *self.slot(dst)? = value as u32,
            Instruction::LdF { dst, value } => *self.slot(dst)? = value.to_bits(),
            Instruction::Unary { op, dst, src } => *self.slot(dst)? = unary(op, self.get(src)?),
            Instruction::Binary { op, dst, lhs, rhs } => {
                *self.slot(dst)? = binary(op, self.get(lhs)?, self.get(rhs)?).ok_or(Fault::DivisionByZero)?;
            }
        }
        self.pc = next;
        Ok(None)
    }

    fn native_call(&mut self, raw_index: u32, host: &mut dyn NativeHost) -> Result<(), Fault> {
        let sig = u16::try_from(raw_index).ok().and_then(native_sig).ok_or(Fault::UnknownNative(raw_index))?;
        let index = sig.index;
        let (expected, got) = (sig.args.len(), self.native_params.len());
        if got != expected {
            return Err(Fault::NativeArgCountMismatch { index, expected, got });
        }
        let args: Vec<NativeArg> =
            self.native_params.drain(..).zip(sig.args).map(|(raw, &kind)| NativeArg::from_raw(kind, raw)).collect();
        let fault = |error| Fault::Host { index, error };
        match host.nested_call(index, &args) {
            Some(call) => {
                self.native_return = Value::ZERO;
                self.nested = Some((index, call));
            }
            None => self.native_return = sig.mask(host.call(index, &args).map_err(fault)?),
        }

        match (index, &mut self.sequence) {
            (30, _) => self.sequence = Some((0, Sequence::default())),
            (31, recorded) => {
                if let Some((_, sequence)) = recorded.take() {
                    host.submit_sequence(sequence).map_err(fault)?;
                }
            }
            (32, Some((level, _))) => *level += 1,
            (_, recorded) => {
                if let Some(action) = RecordedAction::from_native(index, &args) {
                    match recorded {
                        Some((level, sequence)) => sequence.steps.push(SequenceStep { level: *level, action }),
                        None => host.on_unsequenced_record(action).map_err(fault)?,
                    }
                }
            }
        }
        Ok(())
    }
}

fn unary(op: u8, a: u32) -> u32 {
    match op {
        0x15 => (a as i32).wrapping_neg() as u32,
        0x16 => (-f32::from_bits(a)).to_bits(),
        0x17 => f32::from_bits(a) as i32 as u32,
        _ => (a as i32 as f32).to_bits(),
    }
}

/// `None` = integer division by zero.
fn binary(op: u8, a: u32, b: u32) -> Option<u32> {
    let (ia, ib) = (a as i32, b as i32);
    let (fa, fb) = (f32::from_bits(a), f32::from_bits(b));
    let int = |v: i32| v as u32;
    // Float comparisons give 1.0 or 0.0 (`fild`/`fstp`).
    let float_test = |t: bool| f32::from(t).to_bits();
    Some(match op {
        0x19 => int(ia.wrapping_add(ib)),
        0x1a => int(ia.wrapping_sub(ib)),
        0x1b => int(ia.wrapping_mul(ib)),
        0x1c if b == 0 => return None,
        0x1c => int(ia.wrapping_div(ib)),
        0x1d => a | b,
        0x1e => a & b,
        0x1f => a ^ b,
        0x20 => (fa + fb).to_bits(),
        0x21 => (fa - fb).to_bits(),
        0x22 => (fa * fb).to_bits(),
        0x23 => (fa / fb).to_bits(),
        0x24 => u32::from(ia <= ib),
        0x25 => u32::from(ia < ib),
        0x26 => u32::from(ia >= ib),
        0x27 => u32::from(ia > ib),
        0x28 => u32::from(ia != ib),
        0x29 => u32::from(ia == ib),
        0x2a => float_test(fa <= fb),
        0x2b => float_test(fa < fb),
        0x2c => float_test(fa >= fb),
        0x2d => float_test(fa > fb),
        0x2e => float_test(fa != fb),
        _ => float_test(fa == fb),
    })
}
