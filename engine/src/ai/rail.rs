//! RAIL patrol paths with their waypoint programs (`.rhm` RAIL, `RHpath.cpp`), see `notes/ai.md`.
//!
//! Confirmed from Game.exe:
//! * Waypoint record (`FUN_00551bb0`): `s16 x, s16 y` (+0x64/+0x66), `u16 area` (+0x68),
//!   `u16 layer` (+0x6c), `u8 is_script` (+0x6e), `u16 len`, `len` bytes: a script class name
//!   (+0x78, `ReachPoint` handler) or a binary command program (+0x74).
//! * Program (`FUN_00410de0`, `FUN_00419cc0`): `u16 nb` (1 or 2) × `{u8 cond, u16 offset}` branches;
//!   cond 0 = always, 1 = only while walking the path forward, 2 = only backward (`FUN_00550660`).
//!   At the offset: `u16 n` × `{u8 percent, u16 offset}` options, picked with `rand() % 100 + 1`
//!   (`FUN_00419c50`) by subtracting percents; at that offset `u16 len` + `len` command bytes.
//! * Commands (interpreter `FUN_00410010`): see [`Cmd`].
//! * Path cursor (`FUN_005505c0`): `u8 index, u8 previous, u8 forward`. Moving on: forward →
//!   index + 1 until the last waypoint, then turn back; backward → index − 1 until 0, then forward
//!   with index 1. So every path is walked back and forth (ping-pong) unless commands `Goto` /
//!   `Reverse` change it (closed loops are made with a `Goto 0` on the last waypoint).
//! * Paths of carts (TING) use other commands (`0x81`, `0x82` with floats) and are not decoded here.

use crate::formats::chunk;
use crate::formats::reader::Reader;
use anyhow::{Context, Result};

/// One decoded waypoint command (opcode in brackets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    /// [0] flip the walking direction (`cursor[2] ^= 1`), go on.
    Reverse,
    /// [1] move the cursor on once more (the next waypoint is skipped), end of program.
    Skip,
    /// [2] continue at waypoint n (`FUN_005505b0`), end of program.
    Goto(u16),
    /// [3] turn to facing n (0..15, `FUN_00412f70`).
    Face(u16),
    /// [4] wait n ticks (`FUN_0048b450(n, 1)`: timer `+0x540` = mission tick + n).
    Wait(u16),
    /// [5] `CheckFor(npc, wp)`: look at another NPC's post (soldiers only).
    CheckFor(u16, u16),
    /// [6] `CheckForSync(npc, wp, ?)`.
    CheckForSync(u16, u16, u16),
    /// [7] leave the path and stand guard here (`FUN_00418600(0xffff)`: post = current position).
    Post,
    /// [8] switch to RAIL path n (`FUN_00418600(n)`).
    SetPath(u16),
    /// [9] / [10] run / walk from now on (bit 0 of `+0x22c`, the move flags of `FUN_00412c80`).
    Run,
    Walk,
    /// [0xb] / [0xc] look left / right (head turn, view modes 2 / 3; soldiers only).
    LookLeft,
    LookRight,
    /// [0xd] bend down for n ticks (soldiers only).
    Bend(u16),
    /// [0xe] / [0xf] / [0x10] squad patrol control (`PatrolStop`, `PatrolDirection`, `PatrolStart`).
    PatrolStop,
    PatrolDirection(u16),
    PatrolStart,
    /// Opcode above 0x10: the interpreter ends the program (cart paths only).
    End(u8),
}

impl Cmd {
    /// Commands that make the NPC stop at the waypoint (`FUN_00419cc0` returns 1 for 3–7, 0xb–0xd).
    pub fn stops(&self) -> bool {
        matches!(
            self,
            Cmd::Face(_) | Cmd::Wait(_) | Cmd::CheckFor(..) | Cmd::CheckForSync(..) | Cmd::Post | Cmd::LookLeft | Cmd::LookRight | Cmd::Bend(_)
        )
    }
}

/// Decode a command byte string.
pub fn decode_cmds(b: &[u8]) -> Vec<Cmd> {
    let mut r = Reader::new(b);
    let mut out = Vec::new();
    let u = |r: &mut Reader| r.u16().unwrap_or(0);
    while let Ok(op) = r.u8() {
        let c = match op {
            0 => Cmd::Reverse,
            1 => Cmd::Skip,
            2 => Cmd::Goto(u(&mut r)),
            3 => Cmd::Face(u(&mut r)),
            4 => Cmd::Wait(u(&mut r)),
            5 => Cmd::CheckFor(u(&mut r), u(&mut r)),
            6 => Cmd::CheckForSync(u(&mut r), u(&mut r), u(&mut r)),
            7 => Cmd::Post,
            8 => Cmd::SetPath(u(&mut r)),
            9 => Cmd::Run,
            10 => Cmd::Walk,
            0xb => Cmd::LookLeft,
            0xc => Cmd::LookRight,
            0xd => Cmd::Bend(u(&mut r)),
            0xe => Cmd::PatrolStop,
            0xf => Cmd::PatrolDirection(u(&mut r)),
            0x10 => Cmd::PatrolStart,
            x => {
                out.push(Cmd::End(x));
                break;
            }
        };
        out.push(c);
    }
    out
}

/// One alternative of a branch: chosen with probability `percent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opt {
    pub percent: u8,
    pub cmds: Vec<Cmd>,
}

/// Direction condition + alternatives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// 0 always, 1 forward only, 2 backward only.
    pub cond: u8,
    pub options: Vec<Opt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Program {
    None,
    /// Script class with a `ReachPoint` handler.
    Script(String),
    Branches(Vec<Branch>),
}

#[derive(Debug, Clone)]
pub struct RailPoint {
    pub pos: (f32, f32),
    pub area: u16,
    pub layer: u16,
    pub program: Program,
}

impl RailPoint {
    /// The commands run on arrival: first branch whose condition matches the direction, option by
    /// `roll` (1..=100). `None` if no branch applies (the NPC just walks on).
    pub fn pick(&self, forward: bool, roll: u8) -> Option<&[Cmd]> {
        let Program::Branches(bs) = &self.program else { return None };
        let b = bs.iter().take(2).find(|b| match b.cond {
            1 => forward,
            2 => !forward,
            _ => true,
        })?;
        let mut r = roll;
        for o in &b.options {
            if r <= o.percent {
                return Some(&o.cmds);
            }
            r -= o.percent;
        }
        None
    }

    /// Does the NPC stop here (some command of the matching branches stops)? `FUN_00419cc0`.
    pub fn stops(&self) -> bool {
        match &self.program {
            Program::Branches(bs) => bs.iter().flat_map(|b| &b.options).flat_map(|o| &o.cmds).any(Cmd::stops),
            _ => false,
        }
    }
}

fn decode_program(b: &[u8]) -> Result<Vec<Branch>> {
    let rd = |o: usize| -> Result<u16> {
        Ok(u16::from_le_bytes(b.get(o..o + 2).context("program offset out of range")?.try_into().unwrap()))
    };
    let nb = rd(0)? as usize;
    let mut out = Vec::new();
    for i in 0..nb {
        let cond = *b.get(2 + 3 * i).context("branch")?;
        let off = rd(3 + 3 * i)? as usize;
        let no = rd(off)? as usize;
        let mut options = Vec::new();
        for j in 0..no {
            let percent = *b.get(off + 2 + 3 * j).context("option")?;
            let o2 = rd(off + 3 + 3 * j)? as usize;
            let n = rd(o2)? as usize;
            let cmds = decode_cmds(b.get(o2 + 2..o2 + 2 + n).context("commands")?);
            options.push(Opt { percent, cmds });
        }
        out.push(Branch { cond, options });
    }
    Ok(out)
}

/// All RAIL paths of a mission (`.rhm` bytes).
pub fn read_rails(rhm: &[u8]) -> Result<Vec<Vec<RailPoint>>> {
    let (_, chunks) = chunk::read_container(rhm, b"DUTY")?;
    let Some(c) = chunks.iter().find(|c| &c.tag == b"RAIL") else { return Ok(Vec::new()) };
    let mut r = Reader::range(rhm, c.start, c.end);
    r.list(|r| {
        r.list(|r| {
            let x = r.s16()? as f32;
            let y = r.s16()? as f32;
            let area = r.u16()?;
            let layer = r.u16()?;
            let is_script = r.u8()? != 0;
            let n = r.u16()? as usize;
            let b = r.bytes(n)?;
            let program = if n == 0 {
                Program::None
            } else if is_script {
                Program::Script(crate::formats::reader::latin1(b))
            } else {
                // Cart paths use another format; an undecodable program is treated as empty.
                decode_program(b).map(Program::Branches).unwrap_or(Program::None)
            };
            Ok(RailPoint { pos: (x, y), area, layer, program })
        })
    })
}

/// Path cursor of an NPC (`FUN_005505c0`): index, previous index, forward flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub index: usize,
    pub prev: usize,
    pub forward: bool,
}

impl Default for Cursor {
    fn default() -> Cursor {
        Cursor::new(0)
    }
}

impl Cursor {
    pub fn new(index: usize) -> Cursor {
        Cursor { index, prev: index, forward: true }
    }

    /// Move on to the next waypoint of a path with `len` points (ping-pong).
    pub fn advance(&mut self, len: usize) {
        self.prev = self.index;
        if len < 2 {
            return;
        }
        if self.forward {
            if self.index + 1 < len {
                self.index += 1;
            } else {
                self.index = self.index.saturating_sub(1);
                self.forward = false;
            }
        } else if self.index > 0 {
            self.index -= 1;
        } else {
            self.forward = true;
            self.index = 1;
        }
    }

    /// `Goto n` (`FUN_005505b0`).
    pub fn goto(&mut self, n: usize) {
        self.prev = self.index;
        self.index = n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_ping_pongs() {
        let mut c = Cursor::new(0);
        let seq: Vec<usize> = (0..8)
            .map(|_| {
                c.advance(3);
                c.index
            })
            .collect();
        assert_eq!(seq, [1, 2, 1, 0, 1, 2, 1, 0]);
    }

    #[test]
    fn decodes_programs() {
        // 1 branch (always) → 1 option (100 %) → "wait 50".
        let p = decode_program(&hex("01000005000100640a000300043200")).unwrap();
        assert_eq!(p, vec![Branch { cond: 0, options: vec![Opt { percent: 100, cmds: vec![Cmd::Wait(50)] }] }]);
        let p = decode_program(&hex("01000005000100640a000400030d0007")).unwrap();
        assert_eq!(p[0].options[0].cmds, vec![Cmd::Face(13), Cmd::Post]);
        let pt = RailPoint { pos: (0.0, 0.0), area: 0, layer: 0, program: Program::Branches(p) };
        assert!(pt.stops());
        assert_eq!(pt.pick(false, 100), Some(&[Cmd::Face(13), Cmd::Post][..]));
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }
}
