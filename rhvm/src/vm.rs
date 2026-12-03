//! Script VM interpreter for `.scb` bytecode (`VMCore` / `SBSimpleVirtualMachine`).

use crate::error::VmError;
use crate::host::NativeHost;
use crate::natives_table::{ThunkReturn, native_sig};
use crate::scb::{Instruction, Operand, Script, ScriptClass, Storage};
use crate::sequence::{RecordedAction, SequenceBuilder};
use crate::value::{NativeArg, Value};

const DEFAULT_MAX_CALL_DEPTH: usize = 256;

/// Summary of executing a single script handler or function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionResult {
    pub return_value: Option<Value>,
    pub steps: usize,
}

/// Summary of running a mission's startup sequence (`StartUp.Initialize`, object `Initialize`,
/// `StartUp.PostInitialize`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupReport {
    pub handlers_run: usize,
    pub total_steps: usize,
}

/// Engine-called event handlers recovered from `Game.exe` (`notes/scripts.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventHandler {
    Initialize,
    PostInitialize,
    Hourglass,
    CheckVictoryCondition,
    Finalize,
    ProcessMessage,
    ActionChange,
    FilterAIEvent,
    EnterZone,
    ExitZone,
    ReachPoint,
    IsTaken,
    ActivatedByArrow,
    ActivatedBySword,
    ActivatedByHand,
    ActivatedByLever,
    ActivatedBySearch,
    ActivatedByStone,
    ActivatedByApple,
    ActivatedByHeal,
    ActivatedByMoney,
    ActivatedByListenable,
    Debrief,
}

impl EventHandler {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Initialize => "Initialize",
            Self::PostInitialize => "PostInitialize",
            Self::Hourglass => "Hourglass",
            Self::CheckVictoryCondition => "CheckVictoryCondition",
            Self::Finalize => "Finalize",
            Self::ProcessMessage => "ProcessMessage",
            Self::ActionChange => "ActionChange",
            Self::FilterAIEvent => "FilterAIEvent",
            Self::EnterZone => "EnterZone",
            Self::ExitZone => "ExitZone",
            Self::ReachPoint => "ReachPoint",
            Self::IsTaken => "IsTaken",
            Self::ActivatedByArrow => "ActivatedByArrow",
            Self::ActivatedBySword => "ActivatedBySword",
            Self::ActivatedByHand => "ActivatedByHand",
            Self::ActivatedByLever => "ActivatedByLever",
            Self::ActivatedBySearch => "ActivatedBySearch",
            Self::ActivatedByStone => "ActivatedByStone",
            Self::ActivatedByApple => "ActivatedByApple",
            Self::ActivatedByHeal => "ActivatedByHeal",
            Self::ActivatedByMoney => "ActivatedByMoney",
            Self::ActivatedByListenable => "ActivatedByListenable",
            Self::Debrief => "Debrief",
        }
    }
}

/// Per-class-instance persistent VM state (`H` variable block).
#[derive(Clone, Debug)]
pub struct VmInstance {
    pub class_index: usize,
    pub h_vars: Vec<u32>,
}

impl VmInstance {
    pub fn new(class_index: usize, cls: &ScriptClass) -> Self {
        let slots = (cls.var_block_size as usize).div_ceil(4);
        Self { class_index, h_vars: vec![0; slots] }
    }

    pub fn read_var(&self, name: &str, cls: &ScriptClass) -> Option<Value> {
        let var = cls.vars.iter().find(|v| v.name == name)?;
        let idx = (var.offset / 4) as usize;
        self.h_vars.get(idx).copied().map(Value)
    }
}

#[derive(Clone, Debug)]
struct Frame {
    params: Vec<u32>,
    locals: Vec<u32>,
    temps: Vec<u32>,
    return_pc: Option<usize>,
    last_call_return: Value,
}

impl Frame {
    fn new(params: Vec<u32>, locals_size: usize, temps_size: usize, return_pc: Option<usize>) -> Self {
        Self {
            params,
            locals: vec![0; locals_size.div_ceil(4)],
            temps: vec![0; temps_size.div_ceil(4)],
            return_pc,
            last_call_return: Value::ZERO,
        }
    }

    fn resize_blocks(&mut self, locals_size: u16, temps_size: u16) {
        let l_slots = (locals_size as usize).div_ceil(4);
        let t_slots = (temps_size as usize).div_ceil(4);
        if self.locals.len() != l_slots {
            self.locals.resize(l_slots, 0);
        }
        self.locals.fill(0);
        if self.temps.len() != t_slots {
            self.temps.resize(t_slots, 0);
        }
        self.temps.fill(0);
    }
}

/// Runtime holding a parsed [`Script`] and one [`VmInstance`] per class in the script.
#[derive(Clone, Debug)]
pub struct MissionVm {
    pub script: Script,
    pub instances: Vec<VmInstance>,
    pub g_vars: Vec<u32>,
    pub max_call_depth: usize,
}

impl MissionVm {
    /// Instantiates every class in `script` (`StartUp` plus every level object class).
    pub fn new(script: Script) -> Self {
        let instances = script
            .classes
            .iter()
            .enumerate()
            .map(|(idx, cls)| VmInstance::new(idx, cls))
            .collect();
        Self {
            script,
            instances,
            g_vars: Vec::new(),
            max_call_depth: DEFAULT_MAX_CALL_DEPTH,
        }
    }

    pub fn startup_index(&self) -> Option<usize> {
        self.script.class_index("StartUp")
    }

    pub fn instance_index_by_name(&self, name: &str) -> Option<usize> {
        self.script.class_index(name)
    }

    pub fn instance_index_by_object_id(&self, object_id: u32) -> Option<usize> {
        self.script.object_ids.get(&object_id).copied()
    }

    pub fn instance(&self, index: usize) -> Option<&VmInstance> {
        self.instances.get(index)
    }

    /// Executes `StartUp.Initialize(0)`, `Initialize()` on every object class,
    /// and `StartUp.PostInitialize()` using `budget` instructions per handler.
    pub fn run_startup(
        &mut self,
        host: &mut dyn NativeHost,
        budget_per_handler: usize,
    ) -> Result<StartupReport, VmError> {
        let mut handlers_run = 0usize;
        let mut total_steps = 0usize;

        if let Some(startup_idx) = self.startup_index()
            && let Some(func) = self.script.classes[startup_idx].func("Initialize")
        {
            let args = vec![Value::ZERO; func.nparams()];
            let res = self.call_handler(startup_idx, "Initialize", &args, host, budget_per_handler)?;
            handlers_run += 1;
            total_steps += res.steps;
        }

        let startup_idx = self.startup_index();
        for idx in 0..self.script.classes.len() {
            if Some(idx) == startup_idx {
                continue;
            }
            if let Some(func) = self.script.classes[idx].func("Initialize") {
                let args = vec![Value::ZERO; func.nparams()];
                let res = self.call_handler(idx, "Initialize", &args, host, budget_per_handler)?;
                handlers_run += 1;
                total_steps += res.steps;
            }
        }

        if let Some(startup_idx) = startup_idx
            && let Some(func) = self.script.classes[startup_idx].func("PostInitialize")
        {
            let args = vec![Value::ZERO; func.nparams()];
            let res =
                self.call_handler(startup_idx, "PostInitialize", &args, host, budget_per_handler)?;
            handlers_run += 1;
            total_steps += res.steps;
        }

        Ok(StartupReport { handlers_run, total_steps })
    }

    /// Calls an [`EventHandler`] on `instance_idx` if present; returns `Ok(None)` if the class
    /// does not define that handler.
    pub fn dispatch_event(
        &mut self,
        instance_idx: usize,
        event: EventHandler,
        args: &[Value],
        host: &mut dyn NativeHost,
        budget: usize,
    ) -> Result<Option<ExecutionResult>, VmError> {
        let cls = self
            .script
            .classes
            .get(instance_idx)
            .ok_or_else(|| VmError::ClassNotFound(format!("index {instance_idx}")))?;
        if cls.func(event.as_str()).is_none() {
            return Ok(None);
        }
        self.call_handler(instance_idx, event.as_str(), args, host, budget).map(Some)
    }

    /// Calls a named function/handler on `instance_idx`, executing up to `budget` quads.
    pub fn call_handler(
        &mut self,
        instance_idx: usize,
        func_name: &str,
        args: &[Value],
        host: &mut dyn NativeHost,
        budget: usize,
    ) -> Result<ExecutionResult, VmError> {
        let cls = self
            .script
            .classes
            .get(instance_idx)
            .ok_or_else(|| VmError::ClassNotFound(format!("index {instance_idx}")))?;
        let func = cls.func(func_name).ok_or_else(|| VmError::FunctionNotFound {
            class_name: cls.name.clone(),
            func_name: func_name.to_string(),
        })?;
        let expected_args = func.nparams();
        if args.len() != expected_args {
            return Err(VmError::WrongArgCount {
                class_name: cls.name.clone(),
                func_name: func_name.to_string(),
                expected: expected_args,
                got: args.len(),
            });
        }

        host.enter_handler(&cls.name, cls.object_id(), func_name);

        let initial_frame = Frame::new(
            args.iter().map(|v| v.as_u32()).collect(),
            func.locals_size as usize,
            func.temps_size as usize,
            None,
        );
        let mut pc = func.start as usize;
        let mut frames = vec![initial_frame];
        let mut pending_params: Vec<u32> = Vec::new();
        let mut pending_native_params: Vec<u32> = Vec::new();
        let mut last_native_return = Value::ZERO;
        let mut active_sequence: Option<SequenceBuilder> = None;
        let mut steps = 0usize;

        let h_vars = &mut self.instances[instance_idx].h_vars;
        let g_vars = &mut self.g_vars;
        let max_depth = self.max_call_depth;

        loop {
            if steps >= budget {
                return Err(VmError::BudgetExceeded {
                    class_name: cls.name.clone(),
                    pc,
                    budget,
                });
            }
            steps += 1;

            let quad = cls.quads.get(pc).ok_or_else(|| VmError::PcOutOfBounds {
                class_name: cls.name.clone(),
                pc,
                quad_count: cls.quads.len(),
            })?;

            match quad.instr {
                Instruction::Empty => {
                    return Err(VmError::EmptyOpcode { class_name: cls.name.clone(), pc });
                }
                Instruction::Nop => {
                    pc += 1;
                }
                Instruction::Param(op) => {
                    let frame = frames.last().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let val = read_op(&cls.name, pc, op, g_vars, h_vars, frame)?;
                    pending_params.push(val);
                    pc += 1;
                }
                Instruction::BeginFunc { locals_size, temps_size } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    frame.resize_blocks(locals_size, temps_size);
                    pc += 1;
                }
                Instruction::EndFunc => {
                    return Err(VmError::EndFuncReached { class_name: cls.name.clone(), pc });
                }
                Instruction::Call(target) => {
                    if frames.len() >= max_depth {
                        return Err(VmError::CallDepthExceeded {
                            class_name: cls.name.clone(),
                            pc,
                            max_depth,
                        });
                    }
                    let target_pc = target as usize;
                    if target_pc >= cls.quads.len() {
                        return Err(VmError::PcOutOfBounds {
                            class_name: cls.name.clone(),
                            pc: target_pc,
                            quad_count: cls.quads.len(),
                        });
                    }
                    let called_params = core::mem::take(&mut pending_params);
                    let (locals_size, temps_size) = match cls.func_at(target) {
                        Some(f) => (f.locals_size as usize, f.temps_size as usize),
                        None => (0, 0),
                    };
                    frames.push(Frame::new(called_params, locals_size, temps_size, Some(pc + 1)));
                    pc = target_pc;
                }
                Instruction::Return => {
                    let frame = frames.pop().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    match frame.return_pc {
                        Some(next_pc) => pc = next_pc,
                        None => return Ok(ExecutionResult { return_value: None, steps }),
                    }
                }
                Instruction::ReturnV(op) => {
                    let val = {
                        let frame = frames.last().ok_or_else(|| VmError::CallStackEmpty {
                            class_name: cls.name.clone(),
                            pc,
                        })?;
                        Value(read_op(&cls.name, pc, op, g_vars, h_vars, frame)?)
                    };
                    let frame = frames.pop().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    match frame.return_pc {
                        Some(next_pc) => {
                            if let Some(caller) = frames.last_mut() {
                                caller.last_call_return = val;
                            }
                            pc = next_pc;
                        }
                        None => return Ok(ExecutionResult { return_value: Some(val), steps }),
                    }
                }
                Instruction::GetParam { dst, offset } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    if offset % 4 != 0 {
                        return Err(VmError::InvalidParamOffset {
                            class_name: cls.name.clone(),
                            pc,
                            offset,
                        });
                    }
                    let slot = (offset / 4) as usize;
                    let val = *frame.params.get(slot).ok_or_else(|| {
                        VmError::InvalidParamOffset { class_name: cls.name.clone(), pc, offset }
                    })?;
                    write_op(&cls.name, pc, dst, val, g_vars, h_vars, frame)?;
                    pc += 1;
                }
                Instruction::SetParam { src, offset } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    if offset % 4 != 0 {
                        return Err(VmError::InvalidParamOffset {
                            class_name: cls.name.clone(),
                            pc,
                            offset,
                        });
                    }
                    let val = read_op(&cls.name, pc, src, g_vars, h_vars, frame)?;
                    let slot = (offset / 4) as usize;
                    if slot >= frame.params.len() {
                        frame.params.resize(slot + 1, 0);
                    }
                    frame.params[slot] = val;
                    pc += 1;
                }
                Instruction::GetReturn(dst) => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let val = frame.last_call_return.as_u32();
                    write_op(&cls.name, pc, dst, val, g_vars, h_vars, frame)?;
                    pc += 1;
                }
                Instruction::NativeParam(op) => {
                    let frame = frames.last().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let val = read_op(&cls.name, pc, op, g_vars, h_vars, frame)?;
                    pending_native_params.push(val);
                    pc += 1;
                }
                Instruction::NativeCall(raw_idx) => {
                    let idx = u16::try_from(raw_idx).ok();
                    let sig = idx.and_then(native_sig).ok_or_else(|| VmError::UnknownNative {
                        class_name: cls.name.clone(),
                        pc,
                        index: raw_idx,
                    })?;
                    let idx = sig.index;
                    let pushed = pending_native_params.len();
                    if pushed != sig.args.len() {
                        pending_native_params.clear();
                        return Err(VmError::NativeArgCountMismatch {
                            class_name: cls.name.clone(),
                            pc,
                            index: idx,
                            expected: sig.args.len(),
                            got: pushed,
                        });
                    }

                    let typed_args: Vec<NativeArg> = pending_native_params
                        .drain(..)
                        .zip(sig.args.iter().copied())
                        .map(|(raw, kind)| NativeArg::from_raw(kind, raw))
                        .collect();

                    let raw_ret = host.call(idx, &typed_args).map_err(|error| VmError::Host {
                        class_name: cls.name.clone(),
                        pc,
                        index: idx,
                        error,
                    })?;

                    last_native_return = match sig.thunk_return {
                        ThunkReturn::Void => Value::ZERO,
                        ThunkReturn::Bool => Value::from_u32(raw_ret.as_u32() & 0xff),
                        ThunkReturn::Int => raw_ret,
                    };

                    match idx {
                        30 => {
                            active_sequence = Some(SequenceBuilder::new());
                        }
                        32 => {
                            if let Some(seq) = &mut active_sequence {
                                seq.increment_level();
                            }
                        }
                        31 => {
                            if let Some(seq) = active_sequence.take() {
                                host.submit_sequence(seq.finish()).map_err(|error| VmError::Host {
                                    class_name: cls.name.clone(),
                                    pc,
                                    index: idx,
                                    error,
                                })?;
                            }
                        }
                        _ => {
                            if let Some(action) = RecordedAction::from_native(idx, &typed_args) {
                                if let Some(seq) = &mut active_sequence {
                                    seq.push(action);
                                } else {
                                    host.on_unsequenced_record(action).map_err(|error| {
                                        VmError::Host {
                                            class_name: cls.name.clone(),
                                            pc,
                                            index: idx,
                                            error,
                                        }
                                    })?;
                                }
                            }
                        }
                    }

                    pc += 1;
                }
                Instruction::NativeGetReturn(dst) => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    write_op(
                        &cls.name,
                        pc,
                        dst,
                        last_native_return.as_u32(),
                        g_vars,
                        h_vars,
                        frame,
                    )?;
                    pc += 1;
                }
                Instruction::Goto(target) => {
                    if target == u32::MAX {
                        // Compiler-emitted unresolved jump (`GOTO -1` in H10_Yor_VL.scb);
                        // treat as stopping execution of the current handler cleanly.
                        return Ok(ExecutionResult { return_value: None, steps });
                    }
                    pc = target as usize;
                }
                Instruction::IfNz { cond, target } => {
                    let frame = frames.last().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let v = read_op(&cls.name, pc, cond, g_vars, h_vars, frame)?;
                    if v != 0 {
                        pc = target as usize;
                    } else {
                        pc += 1;
                    }
                }
                Instruction::IfZ { cond, target } => {
                    let frame = frames.last().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let v = read_op(&cls.name, pc, cond, g_vars, h_vars, frame)?;
                    if v == 0 {
                        pc = target as usize;
                    } else {
                        pc += 1;
                    }
                }
                Instruction::MovI { dst, src } | Instruction::MovF { dst, src } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let v = read_op(&cls.name, pc, src, g_vars, h_vars, frame)?;
                    write_op(&cls.name, pc, dst, v, g_vars, h_vars, frame)?;
                    pc += 1;
                }
                Instruction::LdI { dst, value } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    write_op(&cls.name, pc, dst, value as u32, g_vars, h_vars, frame)?;
                    pc += 1;
                }
                Instruction::LdF { dst, value } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    write_op(&cls.name, pc, dst, value.to_bits(), g_vars, h_vars, frame)?;
                    pc += 1;
                }
                Instruction::NegI { dst, src } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let v = read_op(&cls.name, pc, src, g_vars, h_vars, frame)? as i32;
                    write_op(&cls.name, pc, dst, v.wrapping_neg() as u32, g_vars, h_vars, frame)?;
                    pc += 1;
                }
                Instruction::NegF { dst, src } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let f = f32::from_bits(read_op(&cls.name, pc, src, g_vars, h_vars, frame)?);
                    write_op(&cls.name, pc, dst, (-f).to_bits(), g_vars, h_vars, frame)?;
                    pc += 1;
                }
                Instruction::FtoI { dst, src } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let f = f32::from_bits(read_op(&cls.name, pc, src, g_vars, h_vars, frame)?);
                    write_op(&cls.name, pc, dst, (f as i32) as u32, g_vars, h_vars, frame)?;
                    pc += 1;
                }
                Instruction::ItoF { dst, src } => {
                    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
                        class_name: cls.name.clone(),
                        pc,
                    })?;
                    let i = read_op(&cls.name, pc, src, g_vars, h_vars, frame)? as i32;
                    write_op(&cls.name, pc, dst, (i as f32).to_bits(), g_vars, h_vars, frame)?;
                    pc += 1;
                }
                Instruction::AddI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        Ok(a.wrapping_add(b) as u32)
                    })?;
                    pc += 1;
                }
                Instruction::SubI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        Ok(a.wrapping_sub(b) as u32)
                    })?;
                    pc += 1;
                }
                Instruction::MulI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        Ok(a.wrapping_mul(b) as u32)
                    })?;
                    pc += 1;
                }
                Instruction::DivI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        if b == 0 {
                            Err(VmError::DivisionByZero { class_name: cls.name.clone(), pc })
                        } else {
                            Ok(a.wrapping_div(b) as u32)
                        }
                    })?;
                    pc += 1;
                }
                Instruction::OrI { dst, lhs, rhs } => {
                    bin_u32(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        a | b
                    })?;
                    pc += 1;
                }
                Instruction::AndI { dst, lhs, rhs } => {
                    bin_u32(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        a & b
                    })?;
                    pc += 1;
                }
                Instruction::XorI { dst, lhs, rhs } => {
                    bin_u32(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        a ^ b
                    })?;
                    pc += 1;
                }
                Instruction::AddF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        (a + b).to_bits()
                    })?;
                    pc += 1;
                }
                Instruction::SubF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        (a - b).to_bits()
                    })?;
                    pc += 1;
                }
                Instruction::MulF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        (a * b).to_bits()
                    })?;
                    pc += 1;
                }
                Instruction::DivF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        (a / b).to_bits()
                    })?;
                    pc += 1;
                }
                Instruction::LeI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        Ok(u32::from(a <= b))
                    })?;
                    pc += 1;
                }
                Instruction::LtI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        Ok(u32::from(a < b))
                    })?;
                    pc += 1;
                }
                Instruction::GeI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        Ok(u32::from(a >= b))
                    })?;
                    pc += 1;
                }
                Instruction::GtI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        Ok(u32::from(a > b))
                    })?;
                    pc += 1;
                }
                Instruction::NeI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        Ok(u32::from(a != b))
                    })?;
                    pc += 1;
                }
                Instruction::EqI { dst, lhs, rhs } => {
                    bin_int(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        Ok(u32::from(a == b))
                    })?;
                    pc += 1;
                }
                // Per notes/scripts.md, float comparisons store float 1.0 or 0.0 (`fild`/`fstp`),
                // whose raw bits (0x3f800000 / 0) also work with IFNZ/IFZ.
                Instruction::LeF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        if a <= b { 1.0f32.to_bits() } else { 0.0f32.to_bits() }
                    })?;
                    pc += 1;
                }
                Instruction::LtF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        if a < b { 1.0f32.to_bits() } else { 0.0f32.to_bits() }
                    })?;
                    pc += 1;
                }
                Instruction::GeF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        if a >= b { 1.0f32.to_bits() } else { 0.0f32.to_bits() }
                    })?;
                    pc += 1;
                }
                Instruction::GtF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        if a > b { 1.0f32.to_bits() } else { 0.0f32.to_bits() }
                    })?;
                    pc += 1;
                }
                Instruction::NeF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        if a != b { 1.0f32.to_bits() } else { 0.0f32.to_bits() }
                    })?;
                    pc += 1;
                }
                Instruction::EqF { dst, lhs, rhs } => {
                    bin_float(&cls.name, pc, dst, lhs, rhs, g_vars, h_vars, &mut frames, |a, b| {
                        if a == b { 1.0f32.to_bits() } else { 0.0f32.to_bits() }
                    })?;
                    pc += 1;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn bin_int(
    class_name: &str,
    pc: usize,
    dst: Operand,
    lhs: Operand,
    rhs: Operand,
    g_vars: &mut Vec<u32>,
    h_vars: &mut [u32],
    frames: &mut [Frame],
    op: impl FnOnce(i32, i32) -> Result<u32, VmError>,
) -> Result<(), VmError> {
    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
        class_name: class_name.to_string(),
        pc,
    })?;
    let a = read_op(class_name, pc, lhs, g_vars, h_vars, frame)? as i32;
    let b = read_op(class_name, pc, rhs, g_vars, h_vars, frame)? as i32;
    let res = op(a, b)?;
    write_op(class_name, pc, dst, res, g_vars, h_vars, frame)
}

#[allow(clippy::too_many_arguments)]
fn bin_u32(
    class_name: &str,
    pc: usize,
    dst: Operand,
    lhs: Operand,
    rhs: Operand,
    g_vars: &mut Vec<u32>,
    h_vars: &mut [u32],
    frames: &mut [Frame],
    op: impl FnOnce(u32, u32) -> u32,
) -> Result<(), VmError> {
    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
        class_name: class_name.to_string(),
        pc,
    })?;
    let a = read_op(class_name, pc, lhs, g_vars, h_vars, frame)?;
    let b = read_op(class_name, pc, rhs, g_vars, h_vars, frame)?;
    write_op(class_name, pc, dst, op(a, b), g_vars, h_vars, frame)
}

#[allow(clippy::too_many_arguments)]
fn bin_float(
    class_name: &str,
    pc: usize,
    dst: Operand,
    lhs: Operand,
    rhs: Operand,
    g_vars: &mut Vec<u32>,
    h_vars: &mut [u32],
    frames: &mut [Frame],
    op: impl FnOnce(f32, f32) -> u32,
) -> Result<(), VmError> {
    let frame = frames.last_mut().ok_or_else(|| VmError::CallStackEmpty {
        class_name: class_name.to_string(),
        pc,
    })?;
    let a = f32::from_bits(read_op(class_name, pc, lhs, g_vars, h_vars, frame)?);
    let b = f32::from_bits(read_op(class_name, pc, rhs, g_vars, h_vars, frame)?);
    write_op(class_name, pc, dst, op(a, b), g_vars, h_vars, frame)
}

fn read_op(
    class_name: &str,
    pc: usize,
    op: Operand,
    g_vars: &[u32],
    h_vars: &[u32],
    frame: &Frame,
) -> Result<u32, VmError> {
    if !op.offset.is_multiple_of(4) {
        return Err(VmError::InvalidStorageOffset {
            class_name: class_name.to_string(),
            pc,
            storage: op.storage.letter(),
            offset: op.offset,
        });
    }
    let idx = (op.offset / 4) as usize;
    match op.storage {
        Storage::Global => Ok(g_vars.get(idx).copied().unwrap_or(0)),
        Storage::Class => h_vars.get(idx).copied().ok_or_else(|| VmError::InvalidStorageOffset {
            class_name: class_name.to_string(),
            pc,
            storage: "H",
            offset: op.offset,
        }),
        Storage::Local => {
            frame.locals.get(idx).copied().ok_or_else(|| VmError::InvalidStorageOffset {
                class_name: class_name.to_string(),
                pc,
                storage: "S",
                offset: op.offset,
            })
        }
        Storage::Temp => {
            frame.temps.get(idx).copied().ok_or_else(|| VmError::InvalidStorageOffset {
                class_name: class_name.to_string(),
                pc,
                storage: "T",
                offset: op.offset,
            })
        }
    }
}

fn write_op(
    class_name: &str,
    pc: usize,
    op: Operand,
    val: u32,
    g_vars: &mut Vec<u32>,
    h_vars: &mut [u32],
    frame: &mut Frame,
) -> Result<(), VmError> {
    if !op.offset.is_multiple_of(4) {
        return Err(VmError::InvalidStorageOffset {
            class_name: class_name.to_string(),
            pc,
            storage: op.storage.letter(),
            offset: op.offset,
        });
    }
    let idx = (op.offset / 4) as usize;
    match op.storage {
        Storage::Global => {
            if idx >= g_vars.len() {
                g_vars.resize(idx + 1, 0);
            }
            g_vars[idx] = val;
            Ok(())
        }
        Storage::Class => {
            let slot = h_vars.get_mut(idx).ok_or_else(|| VmError::InvalidStorageOffset {
                class_name: class_name.to_string(),
                pc,
                storage: "H",
                offset: op.offset,
            })?;
            *slot = val;
            Ok(())
        }
        Storage::Local => {
            let slot = frame.locals.get_mut(idx).ok_or_else(|| VmError::InvalidStorageOffset {
                class_name: class_name.to_string(),
                pc,
                storage: "S",
                offset: op.offset,
            })?;
            *slot = val;
            Ok(())
        }
        Storage::Temp => {
            let slot = frame.temps.get_mut(idx).ok_or_else(|| VmError::InvalidStorageOffset {
                class_name: class_name.to_string(),
                pc,
                storage: "T",
                offset: op.offset,
            })?;
            *slot = val;
            Ok(())
        }
    }
}
