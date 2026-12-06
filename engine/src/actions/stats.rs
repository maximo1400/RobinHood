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
    /// `+0x35`: named hero (Robin, RobinTown, Little John, Tuck, Stuteley, Will, Marian; not the Merry
    /// Men). PC vfunc `+0xf8` (`0x48f9e0`) returns it; only these are saved by a four-leaved clover
    /// (`0x49fa20`) [bin + data].
    pub named: bool,
    /// `+0x8e`: knock-out recovery period, returned by the PC vfunc `+0xc0` (`0x49ff60`, profile record
    /// `[+0x5fc]+0x8e`). 64 for every PC in the shipped file [bin + data].
    pub ko_period: u16,
}

impl PcStats {
    pub fn has_item(&self, item: u32) -> bool {
        self.slots.contains(&item)
    }
    /// Skill check `FUN_0049d560` (the four ids at `+0x5c`).
    pub fn has_skill(&self, skill: u32) -> bool {
        self.skills.contains(&skill)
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
    /// Soldier health by section-4 profile record index (the BORG `type_idx`).
    pub soldier_health: Vec<u16>,
    /// Knock-out recovery period (`+0x7c`) by section-4 profile record index.
    pub soldier_ko_period: Vec<u16>,
    /// Soldier fighting profile by section-4 record index (the BORG `type_idx`).
    pub soldier_sword: Vec<u32>,
    /// Soldier wasp sting loop count (`+0x42`) by section-4 record index [bin].
    pub soldier_wasp_stings: Vec<u16>,
    /// Soldier drunkenness added per ale (`+0x50`) by section-4 record index [bin].
    pub soldier_ale_drunk: Vec<u16>,
    /// Soldier flags byte (`+0x5c`: bit 1 = rider `vfunc 0xf4`, bit 3 = armoured `vfunc 0xf8`) [bin].
    pub soldier_flags: Vec<u8>,
    /// Civilian kind (`+0x30` in section 6: 0 man, 1 woman, 3 child, 4 beggar, 5 VIP; `FUN_00470ce0`) [bin].
    pub civilian_kind: Vec<u32>,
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
            r.skip(1)?; // u8 +0x34
            let named = r.u8()? != 0; // +0x35
            r.skip(6 + 4)?; // u16 ×3, class code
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
            let ko_period = r.u16()?; // +0x8e
            r.skip(4 + 4)?; // u32 +0x94, u32 +0x98
            let health = r.u16()?; // +0x92
            r.skip(2)?; // +0x90
            pcs.push(PcStats {
                rhs,
                slots,
                ammo,
                skills,
                health,
                sword,
                ko_period,
                named,
            });
        }
        let mut soldier_health = Vec::new();
        let mut soldier_ko_period = Vec::new();
        let mut soldier_sword = Vec::new();
        let mut soldier_wasp_stings = Vec::new();
        let mut soldier_ale_drunk = Vec::new();
        let mut soldier_flags = Vec::new();
        for _ in 0..r.u32()? {
            r.str16()?;
            r.str16()?;
            r.str16()?;
            let health = r.u16()?; // +0x30
            r.skip(8 + 1 + 6 + 4 + 4)?; // +0x32..+0x40, +0x58, class code +0x44
            let wasp_stings = r.u16()?; // +0x42 (FUN_0056a7d0)
            let flags = r.u8()?; // +0x5c (bit 1 = vfunc 0xf4 rider, bit 3 = vfunc 0xf8 armoured)
            r.skip(2 + 2)?; // +0x54, +0x52
            let ale_drunk = r.u16()?; // +0x50 (FUN_0056a7d0)
            r.skip(2)?; // +0x56
            let sword = r.u32()?; // +0x48 (byte 36)
            r.skip(4 + 1 + 17 + 8)?; // u32 +0x4c, u8 +0x5d, bound (4 f32 + u8), point (2 f32)
            let ko_period = r.u16()?; // profile record +0x7c (FUN_0056a7d0)
            r.skip(4 + 4)?; // u32 +0x80, u32 +0x84
            soldier_health.push(health);
            soldier_ko_period.push(ko_period);
            soldier_sword.push(sword);
            soldier_wasp_stings.push(wasp_stings);
            soldier_ale_drunk.push(ale_drunk);
            soldier_flags.push(flags);
        }
        let civilian_kind = crate::formats::profile::Profiles::parse(d)
            .map(|p| p.civilians.into_iter().map(|c| c.kind).collect())
            .unwrap_or_default();
        Ok(Stats {
            pcs,
            soldier_health,
            soldier_ko_period,
            soldier_sword,
            soldier_wasp_stings,
            soldier_ale_drunk,
            soldier_flags,
            civilian_kind,
            swords,
        })
    }

    pub fn pc(&self, rhs: &str) -> Option<&PcStats> {
        self.pcs.iter().find(|p| p.rhs.eq_ignore_ascii_case(rhs))
    }

    /// Fighting profile of a soldier section-4 record (`BORG.type_idx`).
    pub fn soldier_sword(&self, profile_index: u32) -> Option<u32> {
        self.soldier_sword
            .get(usize::try_from(profile_index).ok()?)
            .copied()
    }

    /// Health of a soldier section-4 record (`BORG.type_idx`).
    pub fn soldier(&self, profile_index: u32) -> Option<u16> {
        self.soldier_health
            .get(usize::try_from(profile_index).ok()?)
            .copied()
    }

    /// KO recovery period of a soldier section-4 record (`BORG.type_idx`).
    pub fn soldier_ko_period(&self, profile_index: u32) -> Option<u16> {
        self.soldier_ko_period
            .get(usize::try_from(profile_index).ok()?)
            .copied()
    }

    /// Wasp sting flail count (`+0x42`) of a soldier section-4 record (`BORG.type_idx`).
    pub fn soldier_wasp_stings(&self, profile_index: u32) -> Option<u16> {
        self.soldier_wasp_stings
            .get(usize::try_from(profile_index).ok()?)
            .copied()
    }

    /// Drunkenness added per ale (`+0x50`) of a soldier section-4 record (`BORG.type_idx`).
    pub fn soldier_ale_drunk(&self, profile_index: u32) -> Option<u16> {
        self.soldier_ale_drunk
            .get(usize::try_from(profile_index).ok()?)
            .copied()
    }

    /// Flags byte (`+0x5c`) of a soldier section-4 record (`BORG.type_idx`):
    /// bit 1 = rider (`vfunc 0xf4`), bit 3 = armoured (`vfunc 0xf8`).
    pub fn soldier_flags(&self, profile_index: u32) -> Option<u8> {
        self.soldier_flags
            .get(usize::try_from(profile_index).ok()?)
            .copied()
    }

    /// True if civilian section-6 record (`OILE.type_idx`) is a VIP (`kind == 5`, `FUN_00470ce0`:
    /// `[profile + 0x30] == 5`), which tears Stuteley's net (`0x4b0fa1`) [bin].
    pub fn civilian_is_vip(&self, profile_index: u32) -> bool {
        usize::try_from(profile_index)
            .ok()
            .and_then(|i| self.civilian_kind.get(i))
            .is_some_and(|&k| k == 5)
    }
}
