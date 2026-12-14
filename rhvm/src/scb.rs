//! `.scb` bytecode loader (`SBSCRIPT` v1.5, `SCSerialize::OpenSCB`; `notes/scripts.md`).

use std::collections::HashMap;

use crate::error::LoadError;
use crate::reader::Reader;

/// Operand storage bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Storage {
    /// `G`, `VMCore+0x08`; unused in the shipped files.
    Global,
    /// `H`, the variables of a class, `VMCore+0x1c`.
    Class,
    /// `S`, function locals, `frame+0x0c`.
    Local,
    /// `T`, compiler temporaries, `frame+0x14`.
    Temp,
}

/// 16-bit operand: `storage << 14 | byte_offset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Operand {
    pub storage: Storage,
    pub offset: u16,
}

impl Operand {
    const fn decode(raw: u16) -> Self {
        let storage = match raw >> 14 {
            0 => Storage::Global,
            1 => Storage::Class,
            2 => Storage::Local,
            _ => Storage::Temp,
        };
        Self { storage, offset: raw & 0x3fff }
    }
}

/// Decoded 9-byte instruction (`VMQuad`).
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
    /// Jump if `(cond != 0) == when`.
    If { when: bool, cond: Operand, target: u32 },
    Mov { dst: Operand, src: Operand },
    LdI { dst: Operand, value: i32 },
    LdF { dst: Operand, value: f32 },
    /// Opcodes `0x15..=0x18`.
    Unary { op: u8, dst: Operand, src: Operand },
    /// Opcodes `0x19..=0x2f`.
    Binary { op: u8, dst: Operand, lhs: Operand, rhs: Operand },
}

impl Instruction {
    fn decode(op: u8, raw: [u8; 8]) -> Option<Self> {
        let half = |i: usize| u16::from_le_bytes([raw[i], raw[i + 1]]);
        let word = |i: usize| u32::from(half(i)) | u32::from(half(i + 2)) << 16;
        let [a, b, c] = [0, 2, 4].map(|i| Operand::decode(half(i)));
        let (target, value) = (word(0), word(4));
        Some(match op {
            0x00 => Self::Empty,
            0x01 => Self::Nop,
            0x02 => Self::Param(a),
            0x03 => Self::BeginFunc { locals_size: half(0), temps_size: half(2) },
            0x04 => Self::EndFunc,
            0x05 => Self::Call(target),
            0x06 => Self::Return,
            0x07 => Self::ReturnV(a),
            0x08 => Self::GetParam { dst: a, offset: value },
            0x09 => Self::SetParam { src: a, offset: value },
            0x0a => Self::GetReturn(a),
            0x0b => Self::NativeParam(a),
            0x0c => Self::NativeCall(target),
            0x0d => Self::NativeGetReturn(a),
            0x0e => Self::Goto(target),
            0x0f | 0x10 => Self::If { when: op == 0x0f, cond: a, target: value },
            0x11 | 0x12 => Self::Mov { dst: a, src: b },
            0x13 => Self::LdI { dst: a, value: value as i32 },
            0x14 => Self::LdF { dst: a, value: f32::from_bits(value) },
            0x15..=0x18 => Self::Unary { op, dst: a, src: b },
            0x19..=0x2f => Self::Binary { op, dst: a, lhs: b, rhs: c },
            _ => return None,
        })
    }
}

/// Function or event handler of a [`ScriptClass`]: the instructions `start..end`.
#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub start: u32,
    pub end: u32,
    ret_size: u32,
    param_size: u32,
}

impl Func {
    pub fn nparams(&self) -> usize {
        (self.param_size.saturating_sub(self.ret_size) / 4) as usize
    }
}

/// Script class: `"StartUp"` or `"<object>_<8 hex digits of the object id>"`.
#[derive(Clone, Debug)]
pub struct ScriptClass {
    pub name: String,
    pub var_block_size: u32,
    pub funcs: Vec<Func>,
    pub quads: Vec<Instruction>,
}

impl ScriptClass {
    /// Level object id at the end of the name (e.g. `0x800000c1`).
    pub fn object_id(&self) -> Option<u32> {
        let (_, tail) = self.name.rsplit_once('_')?;
        u32::from_str_radix(tail, 16).ok().filter(|_| tail.len() == 8)
    }

    pub fn func(&self, name: &str) -> Option<&Func> {
        self.funcs.iter().find(|f| f.name == name)
    }

    fn read(r: &mut Reader) -> Result<Self, LoadError> {
        let _source_path = r.str32()?;
        let name = r.str32()?;
        let var_count = r.u32()?;
        let var_block_size = r.u32()?;
        for _ in 0..var_count {
            let _type = r.u8()?;
            let type_name_len = r.u8()?;
            r.text(type_name_len.into())?;
            let _name = r.str32()?;
            let _offset = r.u32()?;
        }

        let mut funcs = Vec::new();
        for _ in 0..r.u32()? {
            let name = r.str32()?;
            // The last two are the sizes of locals and temporaries, which BEGINFUNC repeats.
            let [start, _, ret_size, param_size, _, _] = [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?];
            funcs.push(Func { name, start, end: 0, ret_size, param_size });
        }

        let quad_count = r.u32()?;
        let mut quads = Vec::new();
        for quad_index in 0..quad_count as usize {
            let op = r.u8()?;
            quads.push(Instruction::decode(op, r.bytes()?).ok_or_else(|| LoadError::UnknownOpcode {
                class_name: name.clone(),
                quad_index,
                op,
            })?);
        }

        let starts: Vec<u32> = funcs.iter().map(|f| f.start).collect();
        for f in &mut funcs {
            f.end = starts.iter().copied().filter(|&s| s > f.start).min().unwrap_or(quad_count);
        }
        Ok(Self { name, var_block_size, funcs, quads })
    }
}

/// Parsed `.scb` mission script.
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub classes: Vec<ScriptClass>,
    /// Object id → index into `classes`.
    pub object_ids: HashMap<u32, usize>,
}

impl Script {
    pub fn from_bytes(data: &[u8]) -> Result<Self, LoadError> {
        let mut r = Reader::new(data);
        let magic = r.bytes()?;
        if &magic != b"SBSCRIPT" {
            return Err(LoadError::BadMagic(magic));
        }
        let version = r.u32()?;
        if version != 1.5f32.to_bits() {
            return Err(LoadError::UnsupportedVersion(version));
        }
        let class_count = r.u32()?;
        let classes = (0..class_count).map(|_| ScriptClass::read(&mut r)).collect::<Result<Vec<_>, _>>()?;
        r.expect_end()?;
        let object_ids = classes.iter().enumerate().filter_map(|(i, c)| Some((c.object_id()?, i))).collect();
        Ok(Self { classes, object_ids })
    }

    pub fn class_index(&self, name: &str) -> Option<usize> {
        self.classes.iter().position(|c| c.name == name)
    }
}
