//! Combat fields of profile.cpf, sections 2–4. See notes/actions.md.
//! Game.exe FUN_00569f40 FUN_00565490 FUN_0056a7d0

use crate::formats::reader::Reader;
use anyhow::Result;

/// FUN_00569f40 FUN_00450040 [bin + data]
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
    /// FUN_00569f40 0x56a056..0x56a150 [bin]
    pub fn parse(r: &mut Reader) -> Result<RangedProfile> {
        fn accuracy(r: &mut Reader) -> Result<[[u16; 3]; 6]> {
            let mut table = [[0; 3]; 6];
            for row in &mut table {
                for value in row {
                    *value = r.u16()?;
                }
            }
            Ok(table)
        }

        let direct_range = r.u16()?;
        let direct_accuracy = accuracy(r)?;
        let direct_damage = r.u16()?;
        let has_arc = r.u8()? != 0;
        let arc_range = r.u16()?;
        let arc_accuracy = accuracy(r)?;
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

    /// FUN_004500a0 [bin]
    pub fn max_range(&self) -> u16 {
        if self.has_arc {
            self.arc_range
        } else {
            self.direct_range
        }
    }

    /// FUN_004504b0 [bin]
    pub fn is_arc(&self, dist: f32) -> bool {
        self.has_arc && dist > f32::from(self.direct_range)
    }

    /// 0x4502e0 [bin]
    pub fn damage(&self, is_arc: bool) -> u16 {
        if is_arc {
            self.arc_damage
        } else {
            self.direct_damage
        }
    }

    /// FUN_004500c0 [bin]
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
            // 0x450300
            let dx = ((x1 - x0) as i32).abs().max(1) as f32;
            let t = ((x - x0) as i32).abs() as f32;
            y0 + ((y1 - y0) / dx) * t
        };
        let v0 = lerp_int(lo, hi, f32::from(tbl[r0][c0]), f32::from(tbl[r1][c0]), pct as f32);
        let v1 = lerp_int(lo, hi, f32::from(tbl[r0][c1]), f32::from(tbl[r1][c1]), pct as f32);
        // 0x4502ac
        lerp_int(0.0, 100.0, v0, v1, f32::from(skill)).max(0.0) as u32
    }
}

/// FUN_0047bb60 FUN_004b4260 [bin] 0x47bd5d 0x47c04e 0x4b42c4 0x4b52b2 0x677b74 0x47bc1a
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
        // 0x47bd5d
        let neg = (dist.max(0.0) * -0.003) as i32;
        let steps = (1 - neg).max(1) as u32;
        let segs = if steps == 1 { 1 } else { steps + 1 };
        (u64::from(segs) * 4, 0.001)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcStats {
    pub rhs: String,
    /// FUN_0049d4f0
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
    /// 0x48f9b0 [bin + data]
    pub melee_skill: u16,
    /// 0x48f9d0 [bin + data]
    pub endurance: u16,
    /// 0x48f9e0 0x49fa20 [bin + data]
    pub named: bool,
    /// 0x49ff60 [bin + data]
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
}

#[derive(Debug, Clone)]
pub struct SoldierStats {
    pub health: u16,
    pub intel: u16,
    /// `+0x34`: holds him in a fight that goes badly (`FUN_00432d30`) [bin].
    pub courage: u16,
    pub quick_skill: u16,
    /// `+0x38`: what he is worth beside others (`FUN_00432d30`, `FUN_0044a090`) [bin].
    pub worth: u16,
    pub ranged_skill: u16,
    pub melee_skill: u16,
    pub endurance: u16,
    pub tier: u32,
    pub wasp_stings: u16,
    pub flags: u8,
    pub greed: u16,
    pub ale_drunk: u16,
    pub curiosity: u16,
    pub sword: u32,
    pub ranged: u32,
    pub ko_period: u16,
    pub line_guard: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub pcs: Vec<PcStats>,
    pub soldiers: Vec<SoldierStats>,
    pub civilian_kind: Vec<u32>,
    pub swords: Vec<super::sword::SwordProfile>,
    /// FUN_00569f40 [bin + data]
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
        let mut soldiers = Vec::new();
        for _ in 0..r.u32()? {
            r.str16()?;
            r.str16()?;
            r.str16()?;
            let health = r.u16()?; // +0x30
            let skills = r.bytes(8 + 1)?; // Keep the record boundary for truncated-file diagnostics.
            let intel = u16::from_le_bytes([skills[0], skills[1]]); // +0x32 (0x438600)
            let courage = u16::from_le_bytes([skills[2], skills[3]]);
            let worth = u16::from_le_bytes([skills[6], skills[7]]);
            let quick_skill = u16::from_le_bytes([skills[4], skills[5]]); // +0x36 (FUN_00438cb0, 0x438eb6)
            let line_guard = skills[8] == 1; // +0x3a (0x4404b0)
            let ranged_skill = r.u16()?; // +0x3c (vfunc +0x128 = 0x4a5ba0)
            let melee_skill = r.u16()?; // +0x3e (vfunc +0x124 = 0x4a1cc0)
            let endurance = r.u16()?; // +0x40 (vfunc +0x12c = 0x4a1cf0)
            let tier = r.u32()?; // +0x58 (0 = regular, 1 = officer, 2 = knight/boss)
            r.skip(4)?; // class code +0x44
            let wasp_stings = r.u16()?; // +0x42 (FUN_0056a7d0)
            let flags = r.u8()?; // +0x5c (bit 1 = vfunc 0xf4 rider, bit 3 = vfunc 0xf8 armoured)
            let greed = r.u16()?; // +0x54 (0x56aaa7, 0x438d80) [bin]
            r.skip(2)?; // +0x52
            let ale_drunk = r.u16()?; // +0x50 (FUN_0056a7d0)
            let curiosity = r.u16()?; // +0x56 (FUN_00438cb0)
            let sword = r.u32()?; // +0x48 (byte 36)
            let ranged = r.u32()?; // +0x4c (1-based section-2 index)
            r.skip(1 + 17 + 8)?; // u8 +0x5d, bound (4 f32 + u8), point (2 f32)
            let ko_period = r.u16()?; // profile record +0x7c (FUN_0056a7d0)
            r.skip(4 + 4)?; // u32 +0x80, u32 +0x84
            soldiers.push(SoldierStats {
                health, intel, courage, quick_skill, worth, ranged_skill, melee_skill, endurance, tier,
                wasp_stings, flags, greed, ale_drunk, curiosity, sword, ranged, ko_period, line_guard,
            });
        }
        let civilian_kind = crate::formats::profile::Profiles::parse(d)
            .map(|p| p.civilians.into_iter().map(|c| c.kind).collect())
            .unwrap_or_default();
        Ok(Stats {
            pcs,
            soldiers,
            civilian_kind,
            swords,
            ranged_profiles,
        })
    }

    pub fn open_game(gd: &crate::gamedata::GameData) -> Result<Stats> {
        #[cfg(test)]
        {
            use std::collections::HashMap;
            use std::path::PathBuf;
            use std::sync::{Mutex, OnceLock};
            static CACHE: OnceLock<Mutex<HashMap<PathBuf, Stats>>> = OnceLock::new();
            let lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            if let Some(cached) = lock.lock().unwrap().get(&gd.root) {
                return Ok(cached.clone());
            }
            let parsed = Self::parse(&gd.read(&["DATA", "Configuration", "profile.cpf"])?)?;
            lock.lock().unwrap().entry(gd.root.clone()).or_insert_with(|| parsed.clone());
            return Ok(parsed);
        }
        #[cfg(not(test))]
        Self::parse(&gd.read(&["DATA", "Configuration", "profile.cpf"])?)
    }

    pub fn pc(&self, rhs: &str) -> Option<&PcStats> {
        self.pcs.iter().find(|p| p.rhs.eq_ignore_ascii_case(rhs))
    }

    /// Resolve a 1-based section-2 ranged profile number (`0` = none) [bin].
    pub fn ranged_profile(&self, one_based: u32) -> Option<&RangedProfile> {
        let idx = one_based.checked_sub(1)? as usize;
        self.ranged_profiles.get(idx)
    }

    /// FUN_00470ce0 0x4b0fa1 [bin]
    pub fn civilian_is_vip(&self, profile_index: u32) -> bool {
        usize::try_from(profile_index)
            .ok()
            .and_then(|i| self.civilian_kind.get(i))
            .is_some_and(|&k| k == 5)
    }
}

/// 0x4739a0..0x4739af 0x470160 [bin]
pub const ARROW_KILL_XP: u32 = 20;
/// 0x47e89b..0x47e8d1 [bin]
pub const MELEE_KILL_XP: u32 = 20;

/// 0x6790bc [bin] 0x51d480 0x55bc90 0x51d4b0 0x4a20d9 0x48f9b0 0x48f9c0 0x47bee9 0x47e89b
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Experience {
    pub level: [i32; 2],
    pub progress: [u32; 2],
}

impl Experience {
    pub fn new(combat: i32, archery: i32) -> Self {
        Self { level: [combat, archery], progress: [0, 0] }
    }

    /// FUN_0051d4e0 [bin] 0x49fc80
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

    /// 0x47e89b [bin]
    pub fn melee_kill_points(attacker_combat: i32, victim_combat: i32) -> u32 {
        // 0x47e8c3
        MELEE_KILL_XP + (victim_combat as u32).saturating_sub(attacker_combat as u32)
    }
}

/// 0x47bee9..0x47bf08 0x67749c 0x677b6c [bin]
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
        assert!(e.add(1, 250));
        assert_eq!((e.level[1], e.progress[1]), (100, 70));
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
        assert_eq!(arrow_flight(0.0, false), (4, 0.001));
        assert_eq!(arrow_flight(220.0, false), (4, 0.001));
        assert_eq!(arrow_flight(333.0, false), (4, 0.001));
        assert_eq!(arrow_flight(350.0, false), (12, 0.001));
        assert_eq!(arrow_flight(260.0, true), (20, 26.0));
        assert_eq!(arrow_flight(400.0, true), (20, 40.0));
    }

    #[test]
    fn parses_real_profile_ranged_skills_and_soldier_tiers() {
        let Some(gd) = test_game_data() else { return };
        let raw = gd.read(&["DATA", "Configuration", "profile.cpf"]).unwrap();
        let st = Stats::parse(&raw).unwrap();
        assert_eq!(st.ranged_profiles.len(), 4);

        let r0 = &st.ranged_profiles[0];
        assert_eq!((r0.direct_range, r0.direct_damage, r0.has_arc, r0.arc_range, r0.arc_damage), (250, 100, true, 400, 100));
        assert_eq!(r0.max_range(), 400);
        assert!(!r0.is_arc(250.0));
        assert!(r0.is_arc(251.0));
        assert_eq!(r0.hit_chance(100, 0), 100);
        assert_eq!(r0.hit_chance(100, 250), 75);
        assert_eq!(r0.hit_chance(100, 400), 50);
        assert_eq!(r0.hit_chance(100, 401), 0);

        let r1 = &st.ranged_profiles[1];
        assert_eq!((r1.direct_range, r1.direct_damage, r1.has_arc), (250, 75, false));
        assert_eq!(r1.max_range(), 250);
        assert!(!r1.is_arc(300.0));

        let r2 = &st.ranged_profiles[2];
        assert_eq!((r2.direct_range, r2.direct_damage, r2.has_arc, r2.arc_range, r2.arc_damage), (250, 10, true, 400, 10));

        let r3 = &st.ranged_profiles[3];
        assert_eq!((r3.direct_range, r3.direct_damage, r3.has_arc), (400, 20, false));

        // FUN_00565490
        let robin = st.pc("RobinHood").unwrap();
        assert_eq!((robin.ranged, robin.ranged_skill, robin.melee_skill, robin.endurance), (1, 100, 20, 50));
        let marian = st.pc("LadyMarian").unwrap();
        assert_eq!((marian.ranged, marian.ranged_skill, marian.melee_skill, marian.endurance), (2, 20, 20, 30));
        let lj = st.pc("LittleJohn").unwrap();
        assert_eq!((lj.ranged, lj.melee_skill, lj.endurance), (0, 30, 70));

        assert_eq!(st.soldiers[0].tier, 0); // Guard A00
        assert_eq!(st.soldiers[18].tier, 1); // Officier B00
        assert_eq!(st.soldiers[52].tier, 2); // Knight02
        assert_eq!(st.ranged_profile(st.soldiers[12].ranged), Some(r2)); // Archer00
        assert_eq!(st.ranged_profile(st.soldiers[36].ranged), Some(r3)); // Crossbowman00
        assert_eq!(st.ranged_profile(st.soldiers[0].ranged), None);
    }
}
