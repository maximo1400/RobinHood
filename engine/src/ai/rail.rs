//! RAIL patrol paths with their waypoint programs (`.rhm` RAIL; formats and addresses in `notes/ai.md`, "RAIL patrol
//! paths"). Cart paths (TING) use other commands and are not decoded here.

use crate::formats::chunk;
use crate::formats::reader::{Reader, latin1};
use anyhow::{Context, Result};

/// One waypoint command (opcode in brackets), run by `FUN_00410010`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    /// [0] flip the walking direction.
    Reverse,
    /// [1] skip the next waypoint, end of program.
    Skip,
    /// [2] continue at waypoint n (`FUN_005505b0`), end of program.
    Goto(u16),
    /// [3] turn to facing n (0..15, `FUN_00412f70`).
    Face(u16),
    /// [4] wait n ticks.
    Wait(u16),
    /// [5] `(npc, ticks)` / [6] `(npc, ticks, wp)`: check on another soldier, by BORG index (`FUN_00439080`, `ai::charly`).
    CheckFor(u16, u16),
    CheckForSync(u16, u16, u16),
    /// [7] leave the path and stand guard here (`FUN_00418600(0xffff)`).
    Post,
    /// [8] switch to RAIL path n (`FUN_00418600(n)`).
    SetPath(u16),
    /// [9] / [0xa] from now on.
    Run,
    Walk,
    /// [0xb] / [0xc] head turn (soldiers only).
    LookLeft,
    LookRight,
    /// [0xd] bend down for n ticks (soldiers only).
    Bend(u16),
    /// [0xe] / [0xf] / [0x10] (`super::patrol`).
    PatrolStop,
    PatrolDirection(u16),
    PatrolStart,
    /// Any other opcode ends the program.
    End(u8),
}

impl Cmd {
    /// Commands that make the NPC stop at the waypoint (`FUN_00419cc0`).
    fn stops(&self) -> bool {
        matches!(
            self,
            Cmd::Face(_)
                | Cmd::Wait(_)
                | Cmd::CheckFor(..)
                | Cmd::CheckForSync(..)
                | Cmd::Post
                | Cmd::LookLeft
                | Cmd::LookRight
                | Cmd::Bend(_)
        )
    }
}

fn decode_cmds(b: &[u8]) -> Vec<Cmd> {
    let mut r = Reader::new(b);
    let mut out = Vec::new();
    while let Ok(op) = r.u8() {
        let mut u = || r.u16().unwrap_or(0);
        out.push(match op {
            0 => Cmd::Reverse,
            1 => Cmd::Skip,
            2 => Cmd::Goto(u()),
            3 => Cmd::Face(u()),
            4 => Cmd::Wait(u()),
            5 => Cmd::CheckFor(u(), u()),
            6 => Cmd::CheckForSync(u(), u(), u()),
            7 => Cmd::Post,
            8 => Cmd::SetPath(u()),
            9 => Cmd::Run,
            10 => Cmd::Walk,
            0xb => Cmd::LookLeft,
            0xc => Cmd::LookRight,
            0xd => Cmd::Bend(u()),
            0xe => Cmd::PatrolStop,
            0xf => Cmd::PatrolDirection(u()),
            0x10 => Cmd::PatrolStart,
            x => {
                out.push(Cmd::End(x));
                break;
            }
        });
    }
    out
}

/// One alternative of a branch: chosen with probability `percent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opt {
    pub percent: u8,
    pub cmds: Vec<Cmd>,
}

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
    /// The commands run on arrival: first branch for this direction (`FUN_00550660`), option by `roll` (1..=100,
    /// `FUN_00419c50`).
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

    /// `FUN_00419cc0`.
    pub fn stops(&self) -> bool {
        let Program::Branches(bs) = &self.program else { return false };
        bs.iter().flat_map(|b| &b.options).flat_map(|o| &o.cmds).any(Cmd::stops)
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
            let pos = (r.s16()? as f32, r.s16()? as f32);
            let (area, layer) = (r.u16()?, r.u16()?);
            let is_script = r.u8()? != 0;
            let n = r.u16()? as usize;
            let b = r.bytes(n)?;
            let program = if n == 0 {
                Program::None
            } else if is_script {
                Program::Script(latin1(b))
            } else {
                decode_program(b).map_or(Program::None, Program::Branches)
            };
            Ok(RailPoint { pos, area, layer, program })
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

    /// On to the next waypoint of a path with `len` points, back and forth.
    pub fn advance(&mut self, len: usize) {
        self.prev = self.index;
        if len < 2 {
            return;
        }
        self.forward = if self.forward { self.index + 1 < len } else { self.index == 0 };
        self.index = if self.forward { self.index + 1 } else { self.index.saturating_sub(1) };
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
        for index in [1, 2, 1, 0, 1, 2, 1, 0] {
            c.advance(3);
            assert_eq!(c.index, index);
        }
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
