//! Combat-relevant numbers from `DATA/Configuration/profile.cpf` (record layouts: `FUN_00565490`
//! for player characters, section 4 for soldier types; see `notes/actions.md`).
//!
//! The record walk mirrors [`crate::formats::profile::Profiles::parse`], but keeps the numeric fields
//! that parser skips.

use crate::formats::reader::Reader;
use anyhow::Result;

/// A player character's action slots, ammunition, skills and health.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcStats {
    /// Character `.rhs` stem.
    pub rhs: String,
    /// Action slots `+0x48`, `+0x4c`, `+0x50` (item / action numbers; 0 = empty). The punch checks
    /// for item 3 in these slots (`FUN_0049d4f0(3)`), which only Little John has.
    pub slots: [u32; 3],
    /// Ammunition of each slot (`+0x54`, `+0x56`, `+0x58`); Robin: 12 arrows in slot 1.
    pub ammo: [u16; 3],
    /// Skill ids `+0x5c..+0x68` (21 = climb, held by every climber) **[inf for the others]**.
    pub skills: [u32; 4],
    /// `+0x92`: Robin 100, Will 200. This is the forest visibility factor of the AI (`notes/ai.md`), not
    /// health; kept for reference.
    pub health: u16,
    /// `+0x40`: fighting profile (index into `profile.cpf` section 1, see [`super::sword`]).
    pub sword: u32,
}

impl PcStats {
    pub fn has_item(&self, item: u32) -> bool {
        self.slots.contains(&item)
    }
    /// Ammunition of the slot holding `item`.
    pub fn ammo_of(&self, item: u32) -> u16 {
        self.slots
            .iter()
            .position(|&s| s == item)
            .map_or(0, |i| self.ammo[i])
    }
}

/// Numbers needed by the actions module.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub pcs: Vec<PcStats>,
    /// Soldier `.rhs` stem (lower case) → health (first u16 after the three strings of a section-4 record).
    pub soldier_health: Vec<(String, u16)>,
    /// Soldier `.rhs` stem (lower case) → fighting profile (u32 at byte 36 after the strings).
    pub soldier_sword: Vec<(String, u32)>,
    /// `profile.cpf` section 1.
    pub swords: Vec<super::sword::SwordProfile>,
}

impl Stats {
    pub fn parse(d: &[u8]) -> Result<Stats> {
        let swords = super::sword::SwordProfile::parse_all(d)?;
        let mut r = Reader::new(d);
        let n = r.u32()? as usize;
        r.skip(n * 348)?;
        let n = r.u32()? as usize;
        r.skip(n * 81)?;
        let mut pcs = Vec::new();
        for _ in 0..r.u32()? {
            let rhs = r.str16()?;
            r.str16()?;
            r.str16()?;
            r.skip(1 + 1 + 6 + 4)?; // u8 +0x34, hero u8, u16 ×3, class code
            let sword = r.u32()?; // +0x40
            r.skip(4)?; // u32 +0x44
            let mut slots = [0; 3];
            let mut ammo = [0; 3];
            for i in 0..3 {
                slots[i] = r.u32()?;
                ammo[i] = r.u16()?;
            }
            let mut skills = [0; 4];
            for s in &mut skills {
                *s = r.u32()?;
            }
            r.skip(1 + 17 + 8)?; // u8 +0x6c, bound (4 f32 + u8), point (2 f32)
            r.skip(2 + 4 + 4)?; // u16 +0x8e, u32 +0x94, u32 +0x98
            let health = r.u16()?; // +0x92
            r.skip(2)?; // +0x90
            pcs.push(PcStats {
                rhs,
                slots,
                ammo,
                skills,
                health,
                sword,
            });
        }
        let mut soldier_health = Vec::new();
        let mut soldier_sword = Vec::new();
        for _ in 0..r.u32()? {
            let rhs = r.str16()?;
            r.str16()?;
            r.str16()?;
            let health = r.u16()?;
            r.skip(8 + 1 + 6 + 4 + 4)?; // rest of the head, class code
            r.skip(2 + 1 + 8)?;
            let sword = r.u32()?; // byte 36
            r.skip(4 + 1 + 17 + 8 + 10)?;
            soldier_health.push((rhs.to_ascii_lowercase(), health));
            soldier_sword.push((rhs.to_ascii_lowercase(), sword));
        }
        Ok(Stats {
            pcs,
            soldier_health,
            soldier_sword,
            swords,
        })
    }

    pub fn pc(&self, rhs: &str) -> Option<&PcStats> {
        self.pcs.iter().find(|p| p.rhs.eq_ignore_ascii_case(rhs))
    }

    /// Fighting profile of a soldier type.
    pub fn soldier_sword(&self, rhs: &str) -> Option<u32> {
        let k = rhs.to_ascii_lowercase();
        self.soldier_sword.iter().find(|s| s.0 == k).map(|s| s.1)
    }

    pub fn soldier(&self, rhs: &str) -> Option<u16> {
        let k = rhs.to_ascii_lowercase();
        self.soldier_health.iter().find(|s| s.0 == k).map(|s| s.1)
    }
}
