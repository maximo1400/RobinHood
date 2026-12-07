//! Combat-relevant numbers from `DATA/Configuration/profile.cpf` (record layouts: `FUN_00569f40`
//! for section 2 ranged profiles, `FUN_00565490` for section 3 player characters, `FUN_0056a7d0`
//! for section 4 soldier types; see `notes/actions.md`).
//!
//! The record walk mirrors [`crate::formats::profile::Profiles::parse`], but keeps the numeric fields
//! that parser skips.

use crate::formats::reader::Reader;
use anyhow::Result;

/// One 81-byte ranged weapon record from `profile.cpf` section 2 (`FUN_00569f40`, `FUN_00450040`).
///
/// Shipped records (`profile.cpf`, 1-based references in PC `+0x44` / soldier `+0x4c`) [bin + data]:
/// - `0` (Robin): direct range 250 / dmg 100, arc enabled, arc range 400 / dmg 100.
/// - `1` (Marian, MerryManA, MerryManBow): direct range 250 / dmg 75, no arc.
/// - `2` (enemy Archer): direct range 250 / dmg 10, arc enabled, arc range 400 / dmg 10.
/// - `3` (enemy Crossbowman): direct range 400 / dmg 20, no arc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangedProfile {
    /// `+0x00`: maximum direct-shot range (`FUN_00450070(0)`).
    pub direct_range: u16,
    /// `+0x04..+0x26`: 6 distance bands (0%, 20%, 40%, 60%, 80%, 100%) × 3 skill columns (0, 50, 100).
    pub direct_accuracy: [[u16; 3]; 6],
    /// `+0x02` (file `+0x26`): direct-shot arrow damage (`0x4502e0(false)`).
    pub direct_damage: u16,
    /// `+0x78` (file `+0x28`): whether arc (lobbed) shots are allowed (`FUN_004500a0`).
    pub has_arc: bool,
    /// `+0x28` (file `+0x29`): maximum arc-shot range (`FUN_00450070(1)`).
    pub arc_range: u16,
    /// `+0x2c..+0x4e`: arc-shot accuracy table (same 6 × 3 layout).
    pub arc_accuracy: [[u16; 3]; 6],
    /// `+0x2a` (file `+0x4f`): arc-shot arrow damage (`0x4502e0(true)`).
    pub arc_damage: u16,
}

impl RangedProfile {
    /// Parse one 81-byte record (`FUN_00569f40` `0x56a056..0x56a150`) [bin].
    pub fn parse(r: &mut Reader) -> Result<RangedProfile> {
        let direct_range = r.u16()?;
        let mut direct_accuracy = [[0u16; 3]; 6];
        for row in &mut direct_accuracy {
            row[0] = r.u16()?;
            row[1] = r.u16()?;
            row[2] = r.u16()?;
        }
        let direct_damage = r.u16()?;
        let has_arc = r.u8()? != 0;
        let arc_range = r.u16()?;
        let mut arc_accuracy = [[0u16; 3]; 6];
        for row in &mut arc_accuracy {
            row[0] = r.u16()?;
            row[1] = r.u16()?;
            row[2] = r.u16()?;
        }
        let arc_damage = r.u16()?;
        Ok(RangedProfile {
            direct_range,
            direct_accuracy,
            direct_damage,
            has_arc,
            arc_range,
            arc_accuracy,
            arc_damage,
        })
    }

    /// Maximum shooting range (`FUN_004500a0`): `arc_range` when `has_arc`, else `direct_range` [bin].
    pub fn max_range(&self) -> u16 {
        if self.has_arc {
            self.arc_range
        } else {
            self.direct_range
        }
    }

    /// Whether a shot at `dist` uses the arc trajectory (`FUN_004504b0` + `has_arc`) [bin].
    pub fn is_arc(&self, dist: f32) -> bool {
        self.has_arc && dist > f32::from(self.direct_range)
    }

    /// Damage dealt by a direct or arc shot (`0x4502e0`) [bin].
    pub fn damage(&self, is_arc: bool) -> u16 {
        if is_arc {
            self.arc_damage
        } else {
            self.direct_damage
        }
    }

    /// Hit chance percentage (`0..=100`) at distance `dist` with ranged skill `skill` (`FUN_004500c0`) [bin].
    pub fn hit_chance(&self, skill: u16, dist: u32) -> u32 {
        let arc = dist > u32::from(self.direct_range);
        let max_r = if arc {
            u32::from(self.arc_range)
        } else {
            u32::from(self.direct_range)
        };
        if max_r == 0 || dist > max_r {
            return 0;
        }
        let pct = ((dist as f32 / max_r as f32) * 100.0) as u32;
        let (r0, r1, lo, hi) = if pct < 20 {
            (0, 1, 0.0f32, 20.0f32)
        } else if pct < 40 {
            (1, 2, 20.0, 40.0)
        } else if pct < 60 {
            (2, 3, 40.0, 60.0)
        } else if pct < 80 {
            (3, 4, 60.0, 80.0)
        } else {
            (4, 5, 80.0, 100.0)
        };
        let (c0, c1) = if skill < 50 { (0, 1) } else { (1, 2) };
        let tbl = if arc {
            &self.arc_accuracy
        } else {
            &self.direct_accuracy
        };
        let lerp_int = |x0: f32, x1: f32, y0: f32, y1: f32, x: f32| -> f32 {
            // `0x450300`: y0 + ((y1 - y0) / |int(x1 - x0)|) * |int(x - x0)|
            let dx = ((x1 - x0) as i32).abs().max(1) as f32;
            let t = ((x - x0) as i32).abs() as f32;
            y0 + ((y1 - y0) / dx) * t
        };
        let v0 = lerp_int(lo, hi, f32::from(tbl[r0][c0]), f32::from(tbl[r1][c0]), pct as f32);
        let v1 = lerp_int(lo, hi, f32::from(tbl[r0][c1]), f32::from(tbl[r1][c1]), pct as f32);
        // `0x4502ac`: interpolates between c0 and c1 across 0..100 with `skill`.
        lerp_int(0.0, 100.0, v0, v1, f32::from(skill)).max(0.0) as u32
    }
}

/// Isometric y-stretch in `FUN_0047b8a0` (`[0x677b68] = 1.33f`, same as throw range) [bin].
pub const BOW_Y_STRETCH: f32 = 1.33;
/// Downhill angle parameter in `FUN_0047b8a0` (`[0x677b60] = 0.3` rad; `r = max_range + dz * tan(0.3)`) [bin].
pub const BOW_DOWNHILL_ANGLE: f32 = 0.3;

/// Arrow flight duration in 40 ms ticks and arc peak height (`FUN_0047bb60` + `FUN_004b4260`) [bin].
///
/// - Direct shots (`!is_arc`): `height = 0.001`, `gravity = 0.1`,
///   `steps = 1 + floor(dist * 0.003)` (`0x47bd5d` / `0x47c04e`: `fmul -0.003f`, `1 - ftol(...)`).
///   In `FUN_004b4260` (`0x4b42c4`), `steps == 1` produces 1 segment (4 ticks); `steps >= 2`
///   produces `steps + 1` segments × 4 ticks (`0x4b52b2`).
/// - Arc shots (`is_arc`): `height = max(1.0, dist * 0.1)` (`0x677b74`), `gravity = 0.9`
///   (`0x47bc1a`), `steps = 2 * n` where `n` is the smallest integer with
///   `sum_{k=1..=n} k * gravity * 16.02 >= height`; `ticks = (steps + 1) * 4`.
pub fn arrow_flight(dist: f32, is_arc: bool) -> (u64, f32) {
    if is_arc {
        let height = (dist * 0.1).max(1.0);
        let step_g = 0.9f32 * 16.02;
        let mut n = 0u32;
        let mut h = 0.0f32;
        while h < height {
            n += 1;
            h += n as f32 * step_g;
        }
        let steps = (n * 2).max(1);
        let segs = if steps == 1 { 1 } else { steps + 1 };
        (u64::from(segs) * 4, height)
    } else {
        // `0x47bd5d`: `1 - (int)(dist * -0.003f)` = `1 + floor(dist * 0.003)` for dist >= 0.
        let neg = (dist.max(0.0) * -0.003) as i32;
        let steps = (1 - neg).max(1) as u32;
        let segs = if steps == 1 { 1 } else { steps + 1 };
        (u64::from(segs) * 4, 0.001)
    }
}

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
    /// Skill ids `+0x5c..+0x68` (21 = climb, 22 = jump, 24 = revive, 25/26 = carry) [bin + data].
    pub skills: [u32; 4],
    /// `+0x92`: Robin 100, Will 200. This is the forest visibility factor of the AI (`notes/ai.md`), not
    /// health; kept for reference.
    pub health: u16,
    /// `+0x40`: fighting profile (1-based index into `profile.cpf` section 1, see [`super::sword`]).
    pub sword: u32,
    /// `+0x44`: ranged profile (1-based index into `profile.cpf` section 2; 0 = none) [bin + data].
    pub ranged: u32,
    /// `+0x36`: ranged skill returned by PC vfunc `+0x128` (`0x48f9c0`: Robin 100, Marian 20,
    /// MerryManA 10) [bin + data].
    pub ranged_skill: u16,
    /// `+0x38`: melee skill returned by PC vfunc `+0x124` (`0x48f9b0`: Little John 30,
    /// Robin/Will/Marian/MerryManB 20, Tuck/Stuteley/MerryManA/C 1) [bin + data].
    pub melee_skill: u16,
    /// `+0x3a`: endurance returned by PC vfunc `+0x12c` (`0x48f9d0`: Will 100, Little John 70,
    /// Robin 50, Marian 30, Stuteley/MerryMen 20, Tuck 10) [bin + data].
    pub endurance: u16,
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
    /// Soldier ranged profile (`+0x4c`, 1-based section-2 index; 0 = none) [bin + data].
    pub soldier_ranged: Vec<u32>,
    /// Soldier melee skill (`+0x3e`, `vfunc +0x124 = 0x4a1cc0`) [bin + data].
    pub soldier_melee_skill: Vec<u16>,
    /// Soldier ranged skill (`+0x3c`, `vfunc +0x128 = 0x4a5ba0`) [bin + data].
    pub soldier_ranged_skill: Vec<u16>,
    /// Soldier endurance (`+0x40`, `vfunc +0x12c = 0x4a1cf0`) [bin + data].
    pub soldier_endurance: Vec<u16>,
    /// Soldier rank/tier (`+0x58`: 0 = regular guard/soldier, 1 = officer, 2 = knight/rider/boss/merryman).
    /// `FUN_005c1dd0` scales melee strike damage by `1 + 0.01 * melee_skill` only when tier == 0 [bin].
    pub soldier_tier: Vec<u32>,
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
    /// `profile.cpf` section 2 (`FUN_00569f40`: ranged range, damage and accuracy tables) [bin + data].
    pub ranged_profiles: Vec<RangedProfile>,
}

impl Stats {
    pub fn parse(d: &[u8]) -> Result<Stats> {
        let swords = super::sword::SwordProfile::parse_all(d)?;
        let mut r = Reader::new(d);
        let n = r.u32()? as usize;
        r.skip(n * 348)?;
        let n_ranged = r.u32()? as usize;
        let mut ranged_profiles = Vec::with_capacity(n_ranged);
        for _ in 0..n_ranged {
            ranged_profiles.push(RangedProfile::parse(&mut r)?);
        }
        let mut pcs = Vec::new();
        for _ in 0..r.u32()? {
            let rhs = r.str16()?;
            r.str16()?;
            r.str16()?;
            r.skip(1)?; // u8 +0x34
            let named = r.u8()? != 0; // +0x35
            let ranged_skill = r.u16()?; // +0x36 (PC vfunc +0x128 = 0x48f9c0)
            let melee_skill = r.u16()?; // +0x38 (PC vfunc +0x124 = 0x48f9b0)
            let endurance = r.u16()?; // +0x3a (PC vfunc +0x12c = 0x48f9d0)
            r.skip(4)?; // class code
            let sword = r.u32()?; // +0x40
            let ranged = r.u32()?; // +0x44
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
                ranged,
                ranged_skill,
                melee_skill,
                endurance,
                ko_period,
                named,
            });
        }
        let mut soldier_health = Vec::new();
        let mut soldier_ko_period = Vec::new();
        let mut soldier_sword = Vec::new();
        let mut soldier_ranged = Vec::new();
        let mut soldier_melee_skill = Vec::new();
        let mut soldier_ranged_skill = Vec::new();
        let mut soldier_endurance = Vec::new();
        let mut soldier_tier = Vec::new();
        let mut soldier_wasp_stings = Vec::new();
        let mut soldier_ale_drunk = Vec::new();
        let mut soldier_flags = Vec::new();
        for _ in 0..r.u32()? {
            r.str16()?;
            r.str16()?;
            r.str16()?;
            let health = r.u16()?; // +0x30
            r.skip(8 + 1)?; // +0x32..+0x38 (4 × u16), u8
            let ranged_skill = r.u16()?; // +0x3c (vfunc +0x128)
            let melee_skill = r.u16()?; // +0x3e (vfunc +0x124)
            let endurance = r.u16()?; // +0x40 (vfunc +0x12c)
            let tier = r.u32()?; // +0x58 (0 = regular, 1 = officer, 2 = knight/boss)
            r.skip(4)?; // class code +0x44
            let wasp_stings = r.u16()?; // +0x42 (FUN_0056a7d0)
            let flags = r.u8()?; // +0x5c (bit 1 = vfunc 0xf4 rider, bit 3 = vfunc 0xf8 armoured)
            r.skip(2 + 2)?; // +0x54, +0x52
            let ale_drunk = r.u16()?; // +0x50 (FUN_0056a7d0)
            r.skip(2)?; // +0x56
            let sword = r.u32()?; // +0x48 (byte 36)
            let ranged = r.u32()?; // +0x4c (1-based section-2 index)
            r.skip(1 + 17 + 8)?; // u8 +0x5d, bound (4 f32 + u8), point (2 f32)
            let ko_period = r.u16()?; // profile record +0x7c (FUN_0056a7d0)
            r.skip(4 + 4)?; // u32 +0x80, u32 +0x84
            soldier_health.push(health);
            soldier_ko_period.push(ko_period);
            soldier_sword.push(sword);
            soldier_ranged.push(ranged);
            soldier_melee_skill.push(melee_skill);
            soldier_ranged_skill.push(ranged_skill);
            soldier_endurance.push(endurance);
            soldier_tier.push(tier);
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
            soldier_ranged,
            soldier_melee_skill,
            soldier_ranged_skill,
            soldier_endurance,
            soldier_tier,
            soldier_wasp_stings,
            soldier_ale_drunk,
            soldier_flags,
            civilian_kind,
            swords,
            ranged_profiles,
        })
    }

    pub fn pc(&self, rhs: &str) -> Option<&PcStats> {
        self.pcs.iter().find(|p| p.rhs.eq_ignore_ascii_case(rhs))
    }

    /// Resolve a 1-based section-2 ranged profile number (`0` = none) [bin].
    pub fn ranged_profile(&self, one_based: u32) -> Option<&RangedProfile> {
        let idx = one_based.checked_sub(1)? as usize;
        self.ranged_profiles.get(idx)
    }

    /// Ranged profile of a soldier section-4 record (`BORG.type_idx`).
    pub fn soldier_ranged(&self, profile_index: u32) -> Option<&RangedProfile> {
        let n = *self.soldier_ranged.get(usize::try_from(profile_index).ok()?)?;
        self.ranged_profile(n)
    }

    /// Rank/tier (`+0x58`) of a soldier section-4 record (`BORG.type_idx`): 0 = regular, 1 = officer,
    /// 2 = knight/rider/boss/merryman [bin].
    pub fn soldier_tier(&self, profile_index: u32) -> Option<u32> {
        self.soldier_tier
            .get(usize::try_from(profile_index).ok()?)
            .copied()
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

/// Experience progress points awarded for an arrow that brings its victim's health to 0
/// (`0x4739a0..0x4739af`: `shooter->vfunc +0xc8(1, 0x14)`, gated by victim `vfunc +0x48` =
/// `0x470160`: `health <= 0`) **[bin]**.
pub const ARROW_KILL_XP: u32 = 20;
/// Base experience points for a sword blow that brings its victim's health to 0
/// (`0x47e89b..0x47e8d1`: `ebp = 0x14`, plus the victim-over-attacker combat level gap) **[bin]**.
pub const MELEE_KILL_XP: u32 = 20;

/// A character's experience object (vtable `0x6790bc`, 0x14 bytes, actor `+0x1c4`) **[bin]**:
/// `[combat, archery]` levels at `+0x8 / +0x10` and sub-level progress at `+0x4 / +0xc`.
///
/// - PCs (`0x51d480`): combat = section 3 `+0x38`, archery = section 3 `+0x36`; in a campaign the
///   PC's `+0x1c4` *is* the band member (`0x55bc90` → `0x51d480`), so Sherwood training and
///   in-mission gains share one object.
/// - Soldiers (`0x51d4b0`, `0x4a20d9`): combat = section 4 `+0x3e`, archery = section 4 `+0x3c`.
///
/// The levels are not the skills of `vfunc +0x124 / +0x128` (those read the static profile record,
/// `0x48f9b0` / `0x48f9c0`): the archery level scales a missed arrow's scatter (`0x47bee9`) and the
/// combat levels set the melee kill award (`0x47e89b`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Experience {
    /// `[combat, archery]` levels (`0..=100`).
    pub level: [i32; 2],
    /// `[combat, archery]` sub-level progress points.
    pub progress: [u32; 2],
}

impl Experience {
    pub fn new(combat: i32, archery: i32) -> Self {
        Self { level: [combat, archery], progress: [0, 0] }
    }

    /// `FUN_0051d4e0(skill, points)` **[bin]**: add `points` to the progress; below level 100 every
    /// 100 points raise the level by one (capped at 100) and the remainder is kept. Returns `true`
    /// when the level changed (PC `0x49fc80` then scores `AddCampaignValue(2, 100)`).
    pub fn add(&mut self, skill: usize, points: u32) -> bool {
        if skill >= 2 {
            return false;
        }
        let before = self.level[skill];
        self.progress[skill] = self.progress[skill].wrapping_add(points);
        let p = self.progress[skill];
        if (self.level[skill] as u32) < 100 && p >= 100 {
            self.level[skill] = (self.level[skill] as u32 + p / 100).min(100) as i32;
            self.progress[skill] = p % 100;
        }
        self.level[skill] != before
    }

    /// Sword-kill award of `0x47e89b` **[bin]**: `20`, plus `victim − attacker` combat levels when
    /// the victim's level is higher.
    pub fn melee_kill_points(attacker_combat: i32, victim_combat: i32) -> u32 {
        // Unsigned compare (`jbe 0x47e8c3`).
        MELEE_KILL_XP + (victim_combat as u32).saturating_sub(attacker_combat as u32)
    }
}

/// Velocity scatter scale of a missed arrow (`0x47bee9..0x47bf08`): `1.0 − 0.01 · archery_level`
/// (`[0x67749c] = 1.0`, `[0x677b6c] = 0.01`) **[bin]**.
pub fn miss_scatter_scale(archery_level: i32) -> f32 {
    1.0 - 0.01 * archery_level as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn experience_mirrors_fun_0051d4e0() {
        let mut e = Experience::new(20, 98);
        assert!(!e.add(1, ARROW_KILL_XP));
        assert_eq!((e.level[1], e.progress[1]), (98, 20));
        // 20 + 250 = 270 points: +2 levels, remainder 70.
        assert!(e.add(1, 250));
        assert_eq!((e.level[1], e.progress[1]), (100, 70));
        // At level 100 the progress only accumulates.
        assert!(!e.add(1, 500));
        assert_eq!((e.level[1], e.progress[1]), (100, 570));
        assert!(!e.add(2, 100));
        assert_eq!(Experience::melee_kill_points(20, 30), 30);
        assert_eq!(Experience::melee_kill_points(30, 20), 20);
        assert_eq!(miss_scatter_scale(100), 0.0);
        assert_eq!(miss_scatter_scale(0), 1.0);
    }

    #[test]
    fn arrow_flight_matches_fun_0047bb60_and_004b4260() {
        // Direct shots: 1 + floor(d * 0.003) steps -> 1 seg (4 ticks) below 333.33, 3 segs (12 ticks) at 334..666.
        assert_eq!(arrow_flight(0.0, false), (4, 0.001));
        assert_eq!(arrow_flight(220.0, false), (4, 0.001));
        assert_eq!(arrow_flight(333.0, false), (4, 0.001));
        assert_eq!(arrow_flight(350.0, false), (12, 0.001));
        // Arc shots: height = max(1, 0.1 * d), g = 0.9 * 16.02 = 14.418 -> n=2 (sum=43.25) for d=250..400 -> 5 segs = 20 ticks.
        assert_eq!(arrow_flight(260.0, true), (20, 26.0));
        assert_eq!(arrow_flight(400.0, true), (20, 40.0));
    }

    #[test]
    fn parses_real_profile_ranged_skills_and_soldier_tiers() {
        let Some(gd) = test_game_data() else { return };
        let raw = gd.read(&["DATA", "Configuration", "profile.cpf"]).unwrap();
        let st = Stats::parse(&raw).unwrap();
        assert_eq!(st.ranged_profiles.len(), 4);

        // Record 0 (Robin): direct 250/100, arc 400/100.
        let r0 = &st.ranged_profiles[0];
        assert_eq!((r0.direct_range, r0.direct_damage, r0.has_arc, r0.arc_range, r0.arc_damage), (250, 100, true, 400, 100));
        assert_eq!(r0.max_range(), 400);
        assert!(!r0.is_arc(250.0));
        assert!(r0.is_arc(251.0));
        assert_eq!(r0.hit_chance(100, 0), 100);
        assert_eq!(r0.hit_chance(100, 250), 75);
        assert_eq!(r0.hit_chance(100, 400), 50);
        assert_eq!(r0.hit_chance(100, 401), 0);

        // Record 1 (Marian / MerryManA / MerryManBow): direct 250/75, no arc.
        let r1 = &st.ranged_profiles[1];
        assert_eq!((r1.direct_range, r1.direct_damage, r1.has_arc), (250, 75, false));
        assert_eq!(r1.max_range(), 250);
        assert!(!r1.is_arc(300.0));

        // Record 2 (enemy Archer): direct 250/10, arc 400/10.
        let r2 = &st.ranged_profiles[2];
        assert_eq!((r2.direct_range, r2.direct_damage, r2.has_arc, r2.arc_range, r2.arc_damage), (250, 10, true, 400, 10));

        // Record 3 (enemy Crossbowman): direct 400/20, no arc.
        let r3 = &st.ranged_profiles[3];
        assert_eq!((r3.direct_range, r3.direct_damage, r3.has_arc), (400, 20, false));

        // PC skills and ranged references (`FUN_00565490`).
        let robin = st.pc("RobinHood").unwrap();
        assert_eq!((robin.ranged, robin.ranged_skill, robin.melee_skill, robin.endurance), (1, 100, 20, 50));
        let marian = st.pc("LadyMarian").unwrap();
        assert_eq!((marian.ranged, marian.ranged_skill, marian.melee_skill, marian.endurance), (2, 20, 20, 30));
        let lj = st.pc("LittleJohn").unwrap();
        assert_eq!((lj.ranged, lj.melee_skill, lj.endurance), (0, 30, 70));

        // Soldier ranged & rank/tier (`+0x58`: 0 regular, 1 officer, 2 knight/merryman).
        assert_eq!(st.soldier_tier(0), Some(0)); // Guard A00
        assert_eq!(st.soldier_tier(18), Some(1)); // Officier B00
        assert_eq!(st.soldier_tier(52), Some(2)); // Knight02
        assert_eq!(st.soldier_ranged(12), Some(r2)); // Archer00
        assert_eq!(st.soldier_ranged(36), Some(r3)); // Crossbowman00
        assert_eq!(st.soldier_ranged(0), None);
    }
}
