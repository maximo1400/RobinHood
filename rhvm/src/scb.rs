//! `.scb` bytecode loader (`SBSCRIPT` v1.5).
//!
//! Ported from `tools/rhscript.py` and `notes/scripts.md` (`SCSerialize::OpenSCB`).

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::error::LoadError;
use crate::natives_table::native_sig;
use crate::reader::Reader;

/// Variable type tag (`SCType`, Game.exe `0x639f58`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarType {
    Undef,
    Bool,
    Int,
    Float,
    Void,
    Native,
    Unknown(u8),
}

impl VarType {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Undef,
            1 => Self::Bool,
            2 => Self::Int,
            3 => Self::Float,
            4 => Self::Void,
            7 => Self::Native,
            other => Self::Unknown(other),
        }
    }
}

/// VM operand storage bank (top 2 bits of a `u16` operand).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Storage {
    /// Global storage (`G`, `VMCore+0x08`, unused in shipped `.scb` files).
    Global,
    /// Class/object persistent variables (`H`, `VMCore+0x1c`).
    Class,
    /// Function locals ("volatile", `S`, `frame+0x0c`).
    Local,
    /// Compiler temporaries (`T`, `frame+0x14`).
    Temp,
}

impl Storage {
    pub const fn letter(self) -> &'static str {
        match self {
            Self::Global => "G",
            Self::Class => "H",
            Self::Local => "S",
            Self::Temp => "T",
        }
    }
}

/// Decoded 16-bit operand (`storage << 14 | byte_offset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Operand {
    pub storage: Storage,
    pub offset: u16,
}

impl Operand {
    pub const fn decode(raw: u16) -> Self {
        let storage = match raw >> 14 {
            0 => Storage::Global,
            1 => Storage::Class,
            2 => Storage::Local,
            _ => Storage::Temp,
        };
        Self { storage, offset: raw & 0x3fff }
    }
}

/// Decoded 9-byte VM instruction (`VMQuad`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Instruction {
    Empty,
    Nop,
    Param(Operand),
    BeginFunc { locals_size: u16, temps_size: u16 },
    EndFunc,
    Call(u32),
    Return,
    ReturnV(Operand),
    GetParam { dst: Operand, offset: u32 },
    SetParam { src: Operand, offset: u32 },
    GetReturn(Operand),
    NativeParam(Operand),
    NativeCall(u32),
    NativeGetReturn(Operand),
    Goto(u32),
    IfNz { cond: Operand, target: u32 },
    IfZ { cond: Operand, target: u32 },
    MovI { dst: Operand, src: Operand },
    MovF { dst: Operand, src: Operand },
    LdI { dst: Operand, value: i32 },
    LdF { dst: Operand, value: f32 },
    NegI { dst: Operand, src: Operand },
    NegF { dst: Operand, src: Operand },
    FtoI { dst: Operand, src: Operand },
    ItoF { dst: Operand, src: Operand },
    AddI { dst: Operand, lhs: Operand, rhs: Operand },
    SubI { dst: Operand, lhs: Operand, rhs: Operand },
    MulI { dst: Operand, lhs: Operand, rhs: Operand },
    DivI { dst: Operand, lhs: Operand, rhs: Operand },
    OrI { dst: Operand, lhs: Operand, rhs: Operand },
    AndI { dst: Operand, lhs: Operand, rhs: Operand },
    XorI { dst: Operand, lhs: Operand, rhs: Operand },
    AddF { dst: Operand, lhs: Operand, rhs: Operand },
    SubF { dst: Operand, lhs: Operand, rhs: Operand },
    MulF { dst: Operand, lhs: Operand, rhs: Operand },
    DivF { dst: Operand, lhs: Operand, rhs: Operand },
    LeI { dst: Operand, lhs: Operand, rhs: Operand },
    LtI { dst: Operand, lhs: Operand, rhs: Operand },
    GeI { dst: Operand, lhs: Operand, rhs: Operand },
    GtI { dst: Operand, lhs: Operand, rhs: Operand },
    NeI { dst: Operand, lhs: Operand, rhs: Operand },
    EqI { dst: Operand, lhs: Operand, rhs: Operand },
    LeF { dst: Operand, lhs: Operand, rhs: Operand },
    LtF { dst: Operand, lhs: Operand, rhs: Operand },
    GeF { dst: Operand, lhs: Operand, rhs: Operand },
    GtF { dst: Operand, lhs: Operand, rhs: Operand },
    NeF { dst: Operand, lhs: Operand, rhs: Operand },
    EqF { dst: Operand, lhs: Operand, rhs: Operand },
}

/// Raw and decoded representation of one 9-byte `.scb` instruction quad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub op: u8,
    pub raw: [u8; 8],
    pub instr: Instruction,
}

impl Quad {
    fn decode(op: u8, raw: [u8; 8]) -> Option<Instruction> {
        let a = u16::from_le_bytes([raw[0], raw[1]]);
        let b = u16::from_le_bytes([raw[2], raw[3]]);
        let c16 = u16::from_le_bytes([raw[4], raw[5]]);
        let u32a = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
        let u32c = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
        let i32c = i32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
        let f32c = f32::from_bits(u32c);

        let oa = Operand::decode(a);
        let ob = Operand::decode(b);
        let oc = Operand::decode(c16);

        let instr = match op {
            0x00 => Instruction::Empty,
            0x01 => Instruction::Nop,
            0x02 => Instruction::Param(oa),
            0x03 => Instruction::BeginFunc { locals_size: a, temps_size: b },
            0x04 => Instruction::EndFunc,
            0x05 => Instruction::Call(u32a),
            0x06 => Instruction::Return,
            0x07 => Instruction::ReturnV(oa),
            0x08 => Instruction::GetParam { dst: oa, offset: u32c },
            0x09 => Instruction::SetParam { src: oa, offset: u32c },
            0x0a => Instruction::GetReturn(oa),
            0x0b => Instruction::NativeParam(oa),
            0x0c => Instruction::NativeCall(u32a),
            0x0d => Instruction::NativeGetReturn(oa),
            0x0e => Instruction::Goto(u32a),
            0x0f => Instruction::IfNz { cond: oa, target: u32c },
            0x10 => Instruction::IfZ { cond: oa, target: u32c },
            0x11 => Instruction::MovI { dst: oa, src: ob },
            0x12 => Instruction::MovF { dst: oa, src: ob },
            0x13 => Instruction::LdI { dst: oa, value: i32c },
            0x14 => Instruction::LdF { dst: oa, value: f32c },
            0x15 => Instruction::NegI { dst: oa, src: ob },
            0x16 => Instruction::NegF { dst: oa, src: ob },
            0x17 => Instruction::FtoI { dst: oa, src: ob },
            0x18 => Instruction::ItoF { dst: oa, src: ob },
            0x19 => Instruction::AddI { dst: oa, lhs: ob, rhs: oc },
            0x1a => Instruction::SubI { dst: oa, lhs: ob, rhs: oc },
            0x1b => Instruction::MulI { dst: oa, lhs: ob, rhs: oc },
            0x1c => Instruction::DivI { dst: oa, lhs: ob, rhs: oc },
            0x1d => Instruction::OrI { dst: oa, lhs: ob, rhs: oc },
            0x1e => Instruction::AndI { dst: oa, lhs: ob, rhs: oc },
            0x1f => Instruction::XorI { dst: oa, lhs: ob, rhs: oc },
            0x20 => Instruction::AddF { dst: oa, lhs: ob, rhs: oc },
            0x21 => Instruction::SubF { dst: oa, lhs: ob, rhs: oc },
            0x22 => Instruction::MulF { dst: oa, lhs: ob, rhs: oc },
            0x23 => Instruction::DivF { dst: oa, lhs: ob, rhs: oc },
            0x24 => Instruction::LeI { dst: oa, lhs: ob, rhs: oc },
            0x25 => Instruction::LtI { dst: oa, lhs: ob, rhs: oc },
            0x26 => Instruction::GeI { dst: oa, lhs: ob, rhs: oc },
            0x27 => Instruction::GtI { dst: oa, lhs: ob, rhs: oc },
            0x28 => Instruction::NeI { dst: oa, lhs: ob, rhs: oc },
            0x29 => Instruction::EqI { dst: oa, lhs: ob, rhs: oc },
            0x2a => Instruction::LeF { dst: oa, lhs: ob, rhs: oc },
            0x2b => Instruction::LtF { dst: oa, lhs: ob, rhs: oc },
            0x2c => Instruction::GeF { dst: oa, lhs: ob, rhs: oc },
            0x2d => Instruction::GtF { dst: oa, lhs: ob, rhs: oc },
            0x2e => Instruction::NeF { dst: oa, lhs: ob, rhs: oc },
            0x2f => Instruction::EqF { dst: oa, lhs: ob, rhs: oc },
            _ => return None,
        };
        Some(instr)
    }
}

/// Class member variable (`H` storage).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Var {
    pub var_type: VarType,
    pub native_type_name: String,
    pub name: String,
    pub offset: u32,
}

/// Compiled function or event handler within a [`ScriptClass`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Func {
    pub name: String,
    pub start: u32,
    pub end: u32,
    pub f1: u32,
    pub ret_size: u32,
    pub param_size: u32,
    pub locals_size: u32,
    pub temps_size: u32,
}

impl Func {
    pub fn nparams(&self) -> usize {
        (self.param_size.saturating_sub(self.ret_size) / 4) as usize
    }

    pub fn returns_value(&self) -> bool {
        self.ret_size != 0
    }
}

/// Script class (`"StartUp"` or `"<object>_<8-hex-id>"`).
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptClass {
    pub offset: usize,
    pub source_path: String,
    pub name: String,
    pub var_block_size: u32,
    pub vars: Vec<Var>,
    pub funcs: Vec<Func>,
    pub quads: Vec<Quad>,
}

impl ScriptClass {
    /// Extracts the trailing 8-hex-digit level object ID (e.g. `0x800000c1`), if present.
    pub fn object_id(&self) -> Option<u32> {
        let (_, tail) = self.name.rsplit_once('_')?;
        if tail.len() == 8 {
            u32::from_str_radix(tail, 16).ok()
        } else {
            None
        }
    }

    pub fn func(&self, name: &str) -> Option<&Func> {
        self.funcs.iter().find(|f| f.name == name)
    }

    pub fn func_at(&self, start_quad: u32) -> Option<&Func> {
        self.funcs.iter().find(|f| f.start == start_quad)
    }
}

/// Parsed `.scb` compiled mission script.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    pub version: f32,
    pub size: usize,
    pub classes: Vec<ScriptClass>,
    pub object_ids: HashMap<u32, usize>,
}

impl Script {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        let bytes = fs::read(path)?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self, LoadError> {
        let mut r = Reader::new(data);
        let magic_bytes = r.bytes(8)?;
        if magic_bytes != b"SBSCRIPT" {
            let mut magic = [0u8; 8];
            magic.copy_from_slice(magic_bytes);
            return Err(LoadError::BadMagic(magic));
        }

        let version = r.f32()?;
        if version.to_bits() != 1.5f32.to_bits() {
            return Err(LoadError::UnsupportedVersion(version.to_bits()));
        }

        let class_count = r.u32()? as usize;
        let mut classes = Vec::with_capacity(class_count);
        let mut object_ids = HashMap::new();

        for class_idx in 0..class_count {
            let offset = r.pos();
            let source_path = r.str32()?;
            let name = r.str32()?;
            let var_count = r.u32()? as usize;
            let var_block_size = r.u32()?;

            let mut vars = Vec::with_capacity(var_count);
            for _ in 0..var_count {
                let type_id = r.u8()?;
                let native_type_name = r.str8()?;
                let var_name = r.str32()?;
                let var_offset = r.u32()?;
                vars.push(Var {
                    var_type: VarType::from_u8(type_id),
                    native_type_name,
                    name: var_name,
                    offset: var_offset,
                });
            }

            let func_count = r.u32()? as usize;
            let mut funcs = Vec::with_capacity(func_count);
            for _ in 0..func_count {
                let func_name = r.str32()?;
                let start = r.u32()?;
                let f1 = r.u32()?;
                let ret_size = r.u32()?;
                let param_size = r.u32()?;
                let locals_size = r.u32()?;
                let temps_size = r.u32()?;
                funcs.push(Func {
                    name: func_name,
                    start,
                    end: 0,
                    f1,
                    ret_size,
                    param_size,
                    locals_size,
                    temps_size,
                });
            }

            let quad_count = r.u32()? as usize;
            let mut quads = Vec::with_capacity(quad_count);
            for q_idx in 0..quad_count {
                let op = r.u8()?;
                let raw_slice = r.bytes(8)?;
                let mut raw = [0u8; 8];
                raw.copy_from_slice(raw_slice);
                let instr = Quad::decode(op, raw).ok_or_else(|| LoadError::UnknownOpcode {
                    class_name: name.clone(),
                    quad_index: q_idx,
                    op,
                })?;
                quads.push(Quad { op, raw, instr });
            }

            // Compute function end indices from sorted start offsets, matching rhscript.py.
            let mut order: Vec<usize> = (0..funcs.len()).collect();
            order.sort_by_key(|&i| funcs[i].start);
            for pos in 0..order.len() {
                let idx = order[pos];
                let end = if pos + 1 < order.len() {
                    funcs[order[pos + 1]].start
                } else {
                    quad_count as u32
                };
                funcs[idx].end = end;
            }

            let cls = ScriptClass {
                offset,
                source_path,
                name,
                var_block_size,
                vars,
                funcs,
                quads,
            };
            if let Some(oid) = cls.object_id() {
                object_ids.insert(oid, class_idx);
            }
            classes.push(cls);
        }

        r.expect_end()?;

        Ok(Self { version, size: data.len(), classes, object_ids })
    }

    pub fn class(&self, name: &str) -> Option<&ScriptClass> {
        self.classes.iter().find(|c| c.name == name)
    }

    pub fn class_index(&self, name: &str) -> Option<usize> {
        self.classes.iter().position(|c| c.name == name)
    }

    pub fn startup(&self) -> Option<&ScriptClass> {
        self.class("StartUp")
    }

    pub fn class_by_object_id(&self, id: u32) -> Option<&ScriptClass> {
        self.object_ids.get(&id).map(|&idx| &self.classes[idx])
    }

    /// Runs the static semantic checks from `tools/rhscript.py check()`.
    ///
    /// Returns a list of fatal semantic issues (empty on all 39 shipped `.scb` files)
    /// and a list of non-fatal compiler notes (such as `GOTO -1`).
    pub fn verify_semantics(&self) -> (Vec<String>, Vec<String>) {
        let mut problems = Vec::new();
        let mut notes = Vec::new();

        for cls in &self.classes {
            let n = cls.quads.len();
            let mut starts = HashMap::with_capacity(cls.funcs.len());
            for func in &cls.funcs {
                starts.insert(func.start, func);
                let s = func.start as usize;
                if s >= n {
                    problems.push(format!("{}.{}: start {s} out of range ({n})", cls.name, func.name));
                } else {
                    match cls.quads[s].instr {
                        Instruction::BeginFunc { locals_size, temps_size } => {
                            if u32::from(locals_size) != func.locals_size
                                || u32::from(temps_size) != func.temps_size
                            {
                                problems.push(format!(
                                    "{}.{}: BEGINFUNC sizes ({locals_size}, {temps_size}) != header ({}, {})",
                                    cls.name, func.name, func.locals_size, func.temps_size
                                ));
                            }
                        }
                        _ => {
                            problems.push(format!(
                                "{}.{}: does not begin with BEGINFUNC",
                                cls.name, func.name
                            ));
                        }
                    }
                }
            }

            let mut pushed = 0usize;
            for (i, quad) in cls.quads.iter().enumerate() {
                match quad.instr {
                    Instruction::Goto(target) => {
                        if target == u32::MAX {
                            notes.push(format!("{} q{i}: GOTO -1 (unresolved)", cls.name));
                        } else if (target as usize) >= n {
                            problems.push(format!("{} q{i}: GOTO {target} out of range", cls.name));
                        }
                    }
                    Instruction::IfNz { target, .. } | Instruction::IfZ { target, .. } => {
                        if (target as usize) >= n {
                            problems.push(format!("{} q{i}: IF target {target} out of range", cls.name));
                        }
                    }
                    Instruction::Call(target) => {
                        if !starts.contains_key(&target) {
                            problems.push(format!(
                                "{} q{i}: CALL target {target} not a function start",
                                cls.name
                            ));
                        }
                    }
                    Instruction::NativeParam(_) => {
                        pushed += 1;
                    }
                    Instruction::NativeCall(idx) => {
                        match u16::try_from(idx).ok().and_then(native_sig) {
                            None => {
                                problems.push(format!("{} q{i}: native {idx} out of table", cls.name));
                            }
                            Some(sig) => {
                                if sig.args.len() != pushed {
                                    problems.push(format!(
                                        "{} q{i}: native #{idx} ({}) expected {} args, pushed {pushed}",
                                        cls.name,
                                        sig.name,
                                        sig.args.len()
                                    ));
                                }
                            }
                        }
                        pushed = 0;
                    }
                    _ => {}
                }
            }
        }

        (problems, notes)
    }
}
