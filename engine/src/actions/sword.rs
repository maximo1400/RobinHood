//! Sword profiles (section 1 of profile.cpf, 1-based indices) and hit resolution. See notes/actions.md.
//! Game.exe FUN_00568e00 FUN_0048fa30 FUN_004a1e90 FUN_0047ab00 FUN_005c1b20 [bin] [data] FUN_00586270
//! FUN_0047e7d0

use super::ids;
use crate::formats::reader::Reader;
use anyhow::Result;

/// FUN_004820e0
pub const STRIKE_ANIMS: [(u16, usize); 9] = [
    (67, 0),
    (68, 1),
    (69, 4),
    (70, 3),
    (71, 8),
    (72, 7),
    (73, 6),
    (74, 5),
    (75, 2),
];
/// 0x47881c FUN_00475bd0 FUN_0046bcf0 [bin] FUN_005c1dd0 FUN_005c1db0 FUN_00472070 FUN_0047dc00 FUN_0047d560
pub const LOW_STRIKE_ANIMS: [(u16, usize); 4] = [(59, 0xd), (60, 0xc), (63, 0xd), (64, 0xc)];
pub const LOW_STRIKES: [usize; 2] = [0xc, 0xd];
/// Melee fatigue (`human +0x1cc`) threshold triggering element `0x44` (`FUN_0047dc00` `0x47dd80`) [bin].
pub const FATIGUE_LIMIT: u16 = 100;
/// Per-tick fatigue recovery while panting in order `0x65` (`FUN_00481d40` `0x481e60`/`0x481e7b`) [bin].
pub const FATIGUE_PANT_DECAY: u16 = 5;
/// FUN_00472070 0x473f0d FUN_00475bd0 0x477683 FUN_00481d40 [bin]
pub const FATIGUE_EXHAUSTED_ANIM: u16 = 101;
/// Stationary out-of-combat fatigue decay period in ticks (`FUN_00471b00` `0x471b75`: mask `0x3f`) [bin].
pub const FATIGUE_IDLE_PERIOD: u64 = 64;

pub fn strike_of_anim(anim: u16) -> Option<usize> {
    STRIKE_ANIMS
        .iter()
        .chain(&LOW_STRIKE_ANIMS)
        .find(|s| s.0 == anim)
        .map(|s| s.1)
}

pub fn anim_of_strike(slot: usize) -> Option<u16> {
    STRIKE_ANIMS
        .iter()
        .chain(&LOW_STRIKE_ANIMS)
        .find(|s| s.1 == slot)
        .map(|s| s.0)
}

/// One of the ten strikes of a fighting profile (memory `+0x1c + 0x20·i`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Strike {
    /// `+0x1c`: 2 in every record **[unknown]**.
    pub unk: i32,
    /// `+0x28`: knock-out points (`FUN_005c1db0`).
    pub ko: u16,
    /// `+0x2a`: health damage before the attacker bonus (`FUN_005c1dd0`).
    pub damage: u16,
    /// `+0x2c` / `+0x2e`: reach window, distance attacker → victim (`FUN_005c1e80` / `FUN_005c1ea0`).
    pub reach_min: u16,
    pub reach_max: u16,
    /// FUN_005c1d50 FUN_00481ef0 FUN_004801d0 FUN_004808f0 FUN_00480e90 FUN_00475bd0
    pub kind: i32,
    /// FUN_005c1d70
    pub side: i32,
    /// `+0x30`: sweep arc in degrees (`FUN_005c1ed0`, ×2π/360).
    pub arc: u16,
    /// FUN_005c1fb0 0x476f78 [bin]
    pub extra: [u16; 5],
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SwordProfile {
    /// FUN_005c1e80 FUN_005c1ea0 [inf for +2 / +6: preferred and engage distance]
    pub dist: [u16; 4],
    /// `+0x08`: parry chance (percent) against an attacker standing 20+ higher (`FUN_005c1b70`).
    pub parry_above: u16,
    /// [inf: sector names]
    pub parry_front: u16,
    pub parry_left: u16,
    pub parry_back: u16,
    pub parry_right: u16,
    /// `+0x12`: resistance to the knock-out part of a strike (`FUN_0047e7d0`).
    pub ko_resist: u16,
    /// 0x4baa86 [bin] 0x4a5a50 FUN_005a4680 [data]
    pub extra: [u16; 4],
    pub strikes: [Strike; 10],
}

impl SwordProfile {
    /// FUN_00568e00
    pub fn parse(r: &mut Reader) -> Result<SwordProfile> {
        let mut h = [0u16; 11];
        for v in &mut h {
            *v = r.u16()?;
        }
        let _ = (r.u8()?, r.u8()?); // +0x16, +0x17
        let (e2, e3) = (r.u16()?, r.u16()?);
        let mut strikes = [Strike::default(); 10];
        for s in &mut strikes {
            s.unk = r.u32()? as i32;
            s.ko = r.u16()?;
            s.damage = r.u16()?;
            s.reach_min = r.u16()?;
            s.reach_max = r.u16()?;
            s.kind = r.u32()? as i32;
            s.side = r.u32()? as i32;
            s.arc = r.u16()?;
            for e in &mut s.extra {
                *e = r.u16()?;
            }
        }
        Ok(SwordProfile {
            dist: [h[0], h[1], h[2], h[3]],
            parry_above: h[4],
            parry_front: h[5],
            parry_right: h[6],
            parry_back: h[7],
            parry_left: h[8],
            ko_resist: h[9],
            extra: [h[10], 0, e2, e3],
            strikes,
        })
    }

    pub fn parse_all(d: &[u8]) -> Result<Vec<SwordProfile>> {
        let mut r = Reader::new(d);
        let n = r.u32()? as usize;
        (0..n).map(|_| SwordProfile::parse(&mut r)).collect()
    }

    /// FUN_005c1d70
    pub fn side(&self, slot: usize) -> i32 {
        match self.strikes.get(slot) {
            Some(s) if s.kind == 1 || (3..7).contains(&s.kind) => s.side,
            _ => 2,
        }
    }

    pub fn reach(&self, slot: usize) -> (f32, f32) {
        match self.strikes.get(slot) {
            Some(s) => (s.reach_min as f32, s.reach_max as f32),
            None => (self.dist[0] as f32, self.dist[2] as f32),
        }
    }

    /// FUN_005c1fb0 [bin]
    pub fn fatigue_cost(&self, slot: usize) -> u16 {
        match self.strikes.get(slot) {
            Some(s) => s.extra[4],
            None => 1,
        }
    }

    /// 0x4baa86 [bin + data]
    pub fn stone_dodge(&self) -> u16 {
        self.extra[0]
    }

    /// FUN_005c1b70 [inf: the game builds it from two position vectors]
    pub fn parry_chance(&self, attack_dir: u8, victim_dir: u8, side: i32, from_above: bool) -> u16 {
        if from_above {
            return self.parry_above;
        }
        let a = attack_dir as i32
            + if side == 0 {
                4
            } else if side == 1 {
                -4
            } else {
                0
            };
        if !(0..=2).contains(&side) {
            return self.parry_front;
        }
        match (a - victim_dir as i32).rem_euclid(16) {
            0 | 1 | 15 => self.parry_front,
            2..=5 => self.parry_left,
            6..=10 => self.parry_back,
            _ => self.parry_right,
        }
    }

    pub fn pick_gesture_slot(&self, gesture: CombatGesture, usable: &[usize]) -> Option<usize> {
        if usable.is_empty() {
            return None;
        }
        let power = |&k: &usize| {
            self.strikes
                .get(k)
                .map_or(0, |s| u32::from(s.damage) + u32::from(s.ko))
        };
        let pick_by_side = |want_side: i32, heavy: bool| {
            if heavy {
                usable
                    .iter()
                    .copied()
                    .filter(|&k| {
                        self.strikes
                            .get(k)
                            .is_some_and(|s| s.kind == 3 && s.side == want_side)
                    })
                    .max_by_key(power)
                    .or_else(|| {
                        usable
                            .iter()
                            .copied()
                            .filter(|&k| self.strikes.get(k).is_some_and(|s| s.kind == 3))
                            .max_by_key(power)
                    })
                    .or_else(|| {
                        usable.iter().copied().find(|&k| {
                            self.strikes
                                .get(k)
                                .is_some_and(|s| s.kind == 1 && s.side == want_side)
                        })
                    })
                    .or_else(|| usable.iter().copied().max_by_key(power))
            } else {
                usable
                    .iter()
                    .copied()
                    .find(|&k| {
                        self.strikes
                            .get(k)
                            .is_some_and(|s| s.kind == 1 && s.side == want_side)
                    })
                    .or_else(|| {
                        usable
                            .iter()
                            .copied()
                            .find(|&k| self.strikes.get(k).is_some_and(|s| s.kind == 1))
                    })
                    .or_else(|| {
                        usable.iter().copied().find(|&k| {
                            self.strikes
                                .get(k)
                                .is_some_and(|s| s.side == want_side && (1..7).contains(&s.kind))
                        })
                    })
                    .or_else(|| Some(usable[0]))
            }
        };
        let pick_sweep = |want_side: i32| {
            usable
                .iter()
                .copied()
                .filter(|&k| {
                    self.strikes
                        .get(k)
                        .is_some_and(|s| (4..=6).contains(&s.kind) && s.side == want_side)
                })
                .max_by_key(power)
                .or_else(|| {
                    usable
                        .iter()
                        .copied()
                        .filter(|&k| self.strikes.get(k).is_some_and(|s| (4..=6).contains(&s.kind)))
                        .max_by_key(power)
                })
                .or_else(|| {
                    usable
                        .iter()
                        .copied()
                        .filter(|&k| {
                            self.strikes
                                .get(k)
                                .is_some_and(|s| (3..=6).contains(&s.kind) && s.side == want_side)
                        })
                        .max_by_key(power)
                })
                .or_else(|| {
                    usable
                        .iter()
                        .copied()
                        .max_by_key(|&k| self.strikes.get(k).map_or(0, |s| s.arc))
                })
        };
        match gesture {
            CombatGesture::Thrust => usable
                .iter()
                .copied()
                .filter(|&k| self.strikes.get(k).is_some_and(|s| s.kind == 0))
                .min_by_key(power)
                .or_else(|| {
                    usable
                        .iter()
                        .copied()
                        .find(|&k| self.strikes.get(k).is_some_and(|s| s.kind == 2))
                })
                .or_else(|| Some(usable[0])),
            CombatGesture::HeavyThrust => usable
                .iter()
                .copied()
                .filter(|&k| self.strikes.get(k).is_some_and(|s| s.kind == 0))
                .max_by_key(power)
                .or_else(|| {
                    usable
                        .iter()
                        .copied()
                        .find(|&k| self.strikes.get(k).is_some_and(|s| s.kind == 2))
                })
                .or_else(|| usable.iter().copied().max_by_key(power)),
            CombatGesture::SlashLeft => pick_by_side(0, false),
            CombatGesture::SlashRight => pick_by_side(1, false),
            CombatGesture::HeavySlashLeft => pick_by_side(0, true),
            CombatGesture::HeavySlashRight => pick_by_side(1, true),
            CombatGesture::SweepLeft => pick_sweep(0),
            CombatGesture::SweepRight => pick_sweep(1),
        }
    }
}

/// Game.exe 0x547600. A click falls through to picking. An unrecognised
/// stroke consumes the drag without posting an attack (0x4e1b0d).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwordDrag {
    Click,
    Ignore,
    Strike(usize),
}

pub fn combat_drag(points: &[(f32, f32)], facing: (f32, f32)) -> SwordDrag {
    use SwordDrag::*;
    if points.len() < 2 {
        return Click;
    }
    let first = points[0];
    let last = points[points.len() - 1];
    let sub = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0, a.1 - b.1);
    let cross = |a: (f32, f32), b: (f32, f32)| a.0 * b.1 - a.1 * b.0;
    let chord = sub(last, first);
    // 0x547819..0x547924: the four indices are extrema on diagonal axes.
    // Keep the first occurrence on each axis. The bounds use ordinary x/y.
    let (mut min_sum, mut max_sum, mut min_diff, mut max_diff) = (0, 0, 0, 0);
    let mut lo = first;
    let mut hi = first;
    let (mut positive, mut negative) = (0.0f32, 0.0f32);
    let sum = |i: usize| points[i].0 + points[i].1;
    let diff = |i: usize| points[i].0 - points[i].1;
    for (i, &p) in points.iter().enumerate() {
        lo = (lo.0.min(p.0), lo.1.min(p.1));
        hi = (hi.0.max(p.0), hi.1.max(p.1));
        if sum(i) < sum(min_sum) { min_sum = i; }
        if sum(i) > sum(max_sum) { max_sum = i; }
        if diff(i) < diff(min_diff) { min_diff = i; }
        if diff(i) > diff(max_diff) { max_diff = i; }
        let side = cross(chord, sub(p, first));
        positive = positive.max(side);
        negative = negative.max(-side);
    }
    let (width, height) = sub(hi, lo);
    let fallback = if width < 10.0 && height < 10.0 { Click } else { Ignore };
    if points.len() <= 2 {
        return fallback;
    }
    // 0x6107e0 tests non-adjacent segments for an intersection.
    let crossed = points.windows(2).enumerate().any(|(i, a)| {
        points.windows(2).skip(i + 2).any(|b| {
            let v = sub(a[1], a[0]);
            let w = sub(b[1], b[0]);
            let d = cross(v, w);
            if d == 0.0 { return false; }
            let offset = sub(b[0], a[0]);
            (0.0..=1.0).contains(&(cross(offset, w) / d)) && (0.0..=1.0).contains(&(cross(offset, v) / d))
        })
    });
    let cyclic = |a: [usize; 4]| (0..4).filter(|&i| a[i] > a[(i + 1) % 4]).count() <= 1;
    if crossed {
        // 0x5483b0: test the two diagonals in stroke order, starting at
        // the earliest (or latest for the reverse traversal) extremum.
        let mut indices = [min_sum, max_sum, max_diff, min_diff];
        let forward = min_sum < max_sum;
        let start = (0..4).min_by_key(|&i| if forward { indices[i] } else { usize::MAX - indices[i] }).unwrap();
        indices.rotate_left(start);
        if indices.windows(2).all(|w| if forward { w[0] <= w[1] } else { w[0] >= w[1] }) {
            return Strike(2);
        }
    }
    // 0x547f00: endpoints subtend less than a right angle at the box centre.
    let centre = (lo.0 + width * 0.5, lo.1 + height * 0.5);
    let (a, b) = (sub(first, centre), sub(last, centre));
    if a.0 * b.0 + a.1 * b.1 > 0.0 {
        return Strike(if cyclic([min_sum, max_diff, max_sum, min_diff]) { 7 } else { 8 });
    }
    if crossed {
        return fallback;
    }
    // 0x548050: perpendicular distance divided by chord length, on one side only.
    let threshold = 0.3 * (chord.0 * chord.0 + chord.1 * chord.1);
    match (negative > threshold, positive > threshold) {
        (true, false) => return Strike(5),
        (false, true) => return Strike(6),
        _ => {}
    }
    // 0x548280 and 0x548120 use the projected facing, not stroke length.
    let along = facing.0 * chord.0 + facing.1 * chord.1;
    let across = cross(facing, chord);
    if along > across.abs() { Strike(1) }
    else if along < -across.abs() { Strike(0) }
    else if across > along.abs() { Strike(3) }
    else if across < -along.abs() { Strike(4) }
    else { fallback }
}

/// [eng] The viewer also accepts a drag to initiate melee outside a fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatGesture {
    Thrust,
    HeavyThrust,
    SlashLeft,
    SlashRight,
    HeavySlashLeft,
    HeavySlashRight,
    SweepLeft,
    SweepRight,
}

pub fn classify_gesture(points: &[(f32, f32)], hero_to_target: (f32, f32)) -> Option<CombatGesture> {
    if points.len() < 2 {
        return None;
    }
    let mut total_len = 0.0f32;
    let mut prev_dir: Option<(f32, f32)> = None;
    let mut total_turn = 0.0f32;
    for w in points.windows(2) {
        let dx = w[1].0 - w[0].0;
        let dy = w[1].1 - w[0].1;
        let d = dx.hypot(dy);
        total_len += d;
        if d >= 8.0 {
            let dir = (dx / d, dy / d);
            if let Some((px, py)) = prev_dir {
                let cross = px * dir.1 - py * dir.0;
                let dot = px * dir.0 + py * dir.1;
                total_turn += cross.atan2(dot);
            }
            prev_dir = Some(dir);
        }
    }
    if total_len < 28.0 {
        return None;
    }
    if total_turn.abs() >= 2.2 {
        return Some(if total_turn < 0.0 {
            CombatGesture::SweepLeft
        } else {
            CombatGesture::SweepRight
        });
    }
    let vx = points.last().unwrap().0 - points[0].0;
    let vy = points.last().unwrap().1 - points[0].1;
    let fn_len = hero_to_target.0.hypot(hero_to_target.1);
    let fwd = if fn_len > 1e-3 {
        (hero_to_target.0 / fn_len, hero_to_target.1 / fn_len)
    } else {
        (1.0, 0.0)
    };
    let right = (-fwd.1, fwd.0);
    let along = vx * fwd.0 + vy * fwd.1;
    let across = vx * right.0 + vy * right.1;
    let heavy = total_len >= 110.0;
    if along.abs() >= across.abs() {
        Some(if heavy {
            CombatGesture::HeavyThrust
        } else {
            CombatGesture::Thrust
        })
    } else {
        let r = across >= 0.0;
        Some(match (heavy, r) {
            (true, false) => CombatGesture::HeavySlashLeft,
            (true, true) => CombatGesture::HeavySlashRight,
            (false, false) => CombatGesture::SlashLeft,
            (false, true) => CombatGesture::SlashRight,
        })
    }
}

/// FUN_00472070 [bin] FUN_00483d90 FUN_00484050 [data]
pub fn knocks_down(p: &SwordProfile, slot: usize) -> bool {
    slot == 9 || p.strikes.get(slot).is_some_and(|s| matches!(s.kind, 2 | 4 | 6))
}

/// 0x438710 [bin] 0x4a1cc0 0x4a5ba0 0x438600 0x4a1d00 0x435ec6
pub fn scale_by_difficulty(
    base: u16,
    difficulty: u8,
    easy_mult: f32,
    hard_mult: f32,
    max_val: u16,
) -> u16 {
    let mult = match difficulty {
        0 => easy_mult,
        2 => hard_mult,
        _ => return base,
    };
    let scaled = (f32::from(base) * mult).min(f32::from(max_val));
    scaled.max(0.0) as u16
}

/// FUN_0047ebc0 0x47ceda 0x47d2da [bin] 0x48f9b0 0x4a1cc0 FUN_0047ea20
pub fn turn_skill_share(my_skill: u16, opp_skill_sum: u16) -> u16 {
    if my_skill == opp_skill_sum {
        50
    } else {
        ((u32::from(my_skill) * 100) / (u32::from(my_skill) + u32::from(opp_skill_sum))) as u16
    }
}

/// FUN_0047dc00 0x47de8e FUN_0043db20 FUN_00485240 [bin + inf]
pub fn turn_handover_chance(my_skill: u16, opp_skill_sum: u16) -> u16 {
    100 - turn_skill_share(my_skill, opp_skill_sum)
}

/// FUN_005c1dd0 0x5c1dd7..0x5c1e11 [bin]
pub fn strike_damage(p: &SwordProfile, slot: usize, pc_skill: Option<u16>) -> u16 {
    match slot {
        0..=9 => {
            let mult = 1.0 + pc_skill.map_or(0.0, |s| s as f32 * 0.01);
            (p.strikes[slot].damage as f32 * mult) as u16
        }
        0xc | 0xd => 1,
        _ => 0,
    }
}

/// FUN_00475bd0 0x477ba6..0x477bd1 0x677594 [bin]
pub fn punch_ko_for_difficulty(base_ko: u16, difficulty: u8) -> u16 {
    if difficulty == 2 {
        (f32::from(base_ko) * 1.5) as u16
    } else {
        base_ko
    }
}

/// FUN_004748f0 FUN_00474ad0 FUN_00474d60 FUN_00483d90 FUN_00475bd0 [bin]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitPosture {
    Standing,
    Crouched,
    Bow,
    Sword,
}

impl HitPosture {
    /// [bin + inf] FUN_004748f0 FUN_00474ad0 FUN_00474d60 FUN_00483d90 [bin]
    pub fn from_anim(anim: u16, crouched: bool) -> HitPosture {
        if crouched
            || matches!(
                anim,
                ids::CROUCH_DOWN
                    | ids::CROUCH_IDLE
                    | ids::CROUCH_WALK
                    | ids::SEARCH_BODY_CROUCHED
                    | ids::SET_ALE_CROUCHED
                    | ids::HIT_CROUCHED
            )
        {
            return HitPosture::Crouched;
        }
        if matches!(
            anim,
            ids::BOW_DRAW
                | ids::BOW_SHOOT
                | ids::BOW_SHOOT_ARC
                | ids::BOW_RAISE
                | ids::BOW_STRETCH
                | ids::BOW_RELAX
                | ids::BOW_BEND
                | ids::BOW_STRAIGHTEN
                | ids::BOW_BENT
                | ids::BOW_SHOOT_DOWN
                | ids::BOW_PUT_AWAY
                | ids::HIT_BOW
                | ids::FALL_KO_BOW
                | ids::GET_UP_BOW
        ) {
            return HitPosture::Bow;
        }
        if strike_of_anim(anim).is_some()
            || matches!(
                anim,
                59..=66
                    | ids::HIT_SWORD_STAGGER
                    | ids::SWORD_DAZED
                    | ids::HIT_SWORD
                    | ids::FALL_KO_SWORD
                    | ids::GET_UP_SWORD
            )
        {
            return HitPosture::Sword;
        }
        HitPosture::Standing
    }

    /// FUN_004748f0 [bin]
    pub fn hit_anim(self) -> u16 {
        match self {
            HitPosture::Standing => ids::HIT,
            HitPosture::Crouched => ids::HIT_CROUCHED,
            HitPosture::Bow => ids::HIT_BOW,
            HitPosture::Sword => ids::HIT_SWORD,
        }
    }

    /// FUN_004748f0 FUN_00474ad0 FUN_00474d60 [bin]
    pub fn killed_anim(self) -> u16 {
        match self {
            HitPosture::Standing => ids::HIT_DEAD,
            HitPosture::Crouched => ids::HIT_DEAD_CROUCHED,
            HitPosture::Bow => ids::HIT_DEAD_BOW,
            HitPosture::Sword => ids::HIT_DEAD_SWORD,
        }
    }

    /// FUN_00474ad0 FUN_00483d90 [bin]
    pub fn fall_ko_anim(self) -> u16 {
        match self {
            HitPosture::Standing => ids::FALL_KO,
            HitPosture::Crouched => ids::KNOCKED_FLAT,
            HitPosture::Bow => ids::FALL_KO_BOW,
            HitPosture::Sword => ids::FALL_KO_SWORD,
        }
    }

    /// FUN_00474d60 FUN_00483d90 [bin]
    pub fn get_up_anim(self) -> u16 {
        match self {
            HitPosture::Standing | HitPosture::Crouched => ids::GET_UP,
            HitPosture::Bow => ids::GET_UP_BOW,
            HitPosture::Sword => ids::GET_UP_SWORD,
        }
    }
}

/// FUN_00483d90 0x483f1e..0x483f77 [bin]
pub const DAZED_KO_METER: u16 = 40;

/// Pick `preferred` when present in the sprite's `.rhs`, otherwise `fallback`.
pub fn pick_reaction_anim(preferred: u16, fallback: u16, has: impl Fn(u16) -> bool) -> u16 {
    if has(preferred) {
        preferred
    } else {
        fallback
    }
}

/// FUN_00474d60 FUN_00483d90 [bin] [inf] 0x483ee0
pub fn get_up_for_fall(fall: u16) -> u16 {
    match fall {
        ids::FALL_KO_BOW => ids::GET_UP_BOW,
        ids::FALL_KO_SWORD => ids::GET_UP_SWORD,
        _ => ids::GET_UP,
    }
}

/// [bin]
pub fn is_hit_reaction_anim(anim: u16) -> bool {
    matches!(
        anim,
        ids::HIT | ids::HIT_CROUCHED | ids::HIT_SWORD_STAGGER | ids::HIT_SWORD | ids::HIT_BOW
    )
}

/// [bin]
pub fn is_fall_ko_anim(anim: u16) -> bool {
    matches!(
        anim,
        ids::FALL_KO | ids::KNOCKED_FLAT | ids::FALL_KO_SWORD | ids::FALL_KO_BOW
    )
}

/// [bin]
pub fn is_get_up_anim(anim: u16) -> bool {
    matches!(anim, ids::GET_UP | ids::GET_UP_SWORD | ids::GET_UP_BOW)
}

/// [bin]
pub fn is_fall_or_dead_anim(anim: u16) -> bool {
    is_fall_ko_anim(anim)
        || matches!(
            anim,
            ids::HIT_DEAD | ids::HIT_DEAD_CROUCHED | ids::HIT_DEAD_SWORD | ids::HIT_DEAD_BOW
        )
}

/// FUN_0047e7d0
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Outcome {
    pub health: u16,
    pub ko: u16,
    pub parried: bool,
    pub missed: bool,
    /// FUN_005a8220 FUN_00472070
    pub low_blocked: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct StrikeCtx {
    pub slot: usize,
    pub attack_dir: u8,
    pub victim_dir: u8,
    pub from_above: bool,
    pub victim_crouched: bool,
    pub pc_skill: Option<u16>,
}

/// FUN_0047e7d0 0x47e959 0x47e987 FUN_00474d60 [bin]
pub fn resolve(
    attacker: &SwordProfile,
    victim: Option<&SwordProfile>,
    c: StrikeCtx,
    mut roll: impl FnMut() -> u16,
) -> Outcome {
    if c.victim_crouched {
        let low = LOW_STRIKES.contains(&c.slot);
        return Outcome {
            missed: !low,
            low_blocked: low,
            ..Outcome::default()
        };
    }
    let ko_of = |slot: usize| attacker.strikes.get(slot).map_or(0, |s| s.ko);
    let dmg = strike_damage(attacker, c.slot, c.pc_skill);
    let Some(v) = victim else {
        return Outcome {
            health: dmg,
            ko: ko_of(c.slot),
            ..Outcome::default()
        };
    };
    let mut o = Outcome::default();
    let parry = v.parry_chance(
        c.attack_dir,
        c.victim_dir,
        attacker.side(c.slot),
        c.from_above,
    );
    if parry < roll() {
        o.health = dmg;
    } else {
        o.parried = true;
    }
    if v.ko_resist < roll() {
        o.ko = ko_of(c.slot);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::stats::Stats;
    use crate::gamedata::test_game_data;

    #[test]
    fn combat_strokes_dispatch_fixed_slots() {
        use SwordDrag::*;
        let drag = |p: &[(f32, f32)]| combat_drag(p, (1., 0.));
        assert_eq!(drag(&[(0., 0.), (9., 9.)]), Click);
        assert_eq!(drag(&[(0., 0.), (10., 0.)]), Ignore);
        assert_eq!(drag(&[(0., 0.), (5., 0.), (130., 0.)]), Strike(1));
        assert_eq!(drag(&[(0., 0.), (-5., 0.), (-20., 0.)]), Strike(0));
        assert_eq!(drag(&[(0., 0.), (0., 5.), (0., 40.)]), Strike(3));
        assert_eq!(drag(&[(0., 0.), (0., -5.), (0., -40.)]), Strike(4));
        assert_eq!(drag(&[(0., 0.), (20., -13.), (40., 0.)]), Strike(5));
        assert_eq!(drag(&[(0., 0.), (20., 13.), (40., 0.)]), Strike(6));
        assert_eq!(drag(&[(0., 0.), (40., 40.), (40., 0.), (0., 40.)]), Strike(2));
        assert_eq!(drag(&[(0., 0.), (40., 0.), (40., 40.), (0., 40.), (0., 5.)]), Strike(7));
        assert_eq!(drag(&[(0., 0.), (0., 40.), (40., 40.), (40., 0.), (5., 0.)]), Strike(8));
    }

    #[test]
    fn classify_gesture_recognizes_thrusts_slashes_and_sweeps() {
        assert_eq!(classify_gesture(&[(0.0, 0.0), (15.0, 0.0)], (1.0, 0.0)), None);
        assert_eq!(
            classify_gesture(&[(0.0, 0.0), (50.0, 4.0)], (1.0, 0.0)),
            Some(CombatGesture::Thrust)
        );
        assert_eq!(
            classify_gesture(&[(0.0, 0.0), (130.0, 5.0)], (1.0, 0.0)),
            Some(CombatGesture::HeavyThrust)
        );
        assert_eq!(
            classify_gesture(&[(0.0, 0.0), (0.0, -50.0)], (1.0, 0.0)),
            Some(CombatGesture::SlashLeft)
        );
        assert_eq!(
            classify_gesture(&[(0.0, 0.0), (0.0, 50.0)], (1.0, 0.0)),
            Some(CombatGesture::SlashRight)
        );
        assert_eq!(
            classify_gesture(&[(0.0, 0.0), (0.0, -130.0)], (1.0, 0.0)),
            Some(CombatGesture::HeavySlashLeft)
        );
        assert_eq!(
            classify_gesture(&[(0.0, 0.0), (0.0, 130.0)], (1.0, 0.0)),
            Some(CombatGesture::HeavySlashRight)
        );
        let cw: Vec<(f32, f32)> = (0..=8)
            .map(|k| {
                let a = k as f32 * 0.45;
                (40.0 * a.cos(), 40.0 * a.sin())
            })
            .collect();
        assert_eq!(classify_gesture(&cw, (1.0, 0.0)), Some(CombatGesture::SweepRight));
        let ccw: Vec<(f32, f32)> = cw.iter().map(|&(x, y)| (x, -y)).collect();
        assert_eq!(classify_gesture(&ccw, (1.0, 0.0)), Some(CombatGesture::SweepLeft));
    }

    #[test]
    fn pick_gesture_slot_matches_robin_hood_sword_slots() {
        let Some(gd) = test_game_data() else { return };
        let raw = gd.read(&["DATA", "Configuration", "profile.cpf"]).unwrap();
        let stats = Stats::parse(&raw).unwrap();
        let robin = stats
            .pcs
            .iter()
            .find(|p| p.rhs.eq_ignore_ascii_case("RobinHood"))
            .unwrap();
        let profile = &stats.swords[(robin.sword - 1) as usize];
        let usable = [0, 2, 3, 4, 5, 6, 7, 8];
        use CombatGesture::*;
        for (gesture, slot) in [
            (Thrust, 0), (HeavyThrust, 2), (SlashLeft, 3), (SlashRight, 4),
            (HeavySlashLeft, 5), (HeavySlashRight, 6), (SweepLeft, 7), (SweepRight, 8),
        ] {
            assert_eq!(profile.pick_gesture_slot(gesture, &usable), Some(slot), "{gesture:?}");
        }
    }

    #[test]
    fn turn_handover_chance_matches_game_formula() {
        // FUN_0047ebc0
        for (a, b, share) in [
            (0, 0, 50), (20, 20, 50), (20, 5, 80), (5, 20, 20),
            (100, 20, 83), (20, 100, 16), (20, 120, 14),
        ] {
            assert_eq!(turn_skill_share(a, b), share, "{a} vs {b}");
        }
        assert_eq!(turn_handover_chance(20, 20), 50);
        assert_eq!(turn_handover_chance(5, 20), 80);
        assert_eq!(turn_handover_chance(100, 20), 17);
    }

    #[test]
    fn sword_profile_fatigue_costs_from_profile_cpf() {
        let Some(gd) = test_game_data() else { return };
        let raw = gd.read(&["DATA", "Configuration", "profile.cpf"]).unwrap();
        let stats = Stats::parse(&raw).unwrap();
        // FUN_005c1fb0
        let robin_costs: Vec<u16> = (0..9).map(|k| stats.swords[0].fatigue_cost(k)).collect();
        assert_eq!(robin_costs, vec![5, 10, 50, 10, 10, 25, 25, 50, 50]);
        let guard_costs: Vec<u16> = (0..9).map(|k| stats.swords[11].fatigue_cost(k)).collect();
        assert_eq!(guard_costs, vec![5, 10, 20, 10, 10, 15, 15, 20, 20]);
        // 0x5c1fc7
        assert_eq!(stats.swords[0].fatigue_cost(12), 1);
    }

    #[test]
    fn hit_posture_maps_all_four_reaction_families() {
        use HitPosture::*;
        use ids::*;
        for (posture, crouched, animations, hit, killed, fall, up) in [
            (Standing, false, &[0][..], HIT, HIT_DEAD, FALL_KO, GET_UP),
            (Crouched, true, &[CROUCH_IDLE, SEARCH_BODY_CROUCHED], HIT_CROUCHED, HIT_DEAD_CROUCHED, KNOCKED_FLAT, GET_UP),
            (Bow, false, &[BOW_DRAW, BOW_SHOOT, BOW_PUT_AWAY, HIT_BOW, FALL_KO_BOW, GET_UP_BOW],
                HIT_BOW, HIT_DEAD_BOW, FALL_KO_BOW, GET_UP_BOW),
            (Sword, false, &[59, 67, 75, HIT_SWORD, FALL_KO_SWORD, GET_UP_SWORD, SWORD_DAZED],
                HIT_SWORD, HIT_DEAD_SWORD, FALL_KO_SWORD, GET_UP_SWORD),
        ] {
            for &anim in animations {
                assert_eq!(HitPosture::from_anim(anim, crouched), posture, "anim {anim}");
            }
            assert_eq!(posture.hit_anim(), hit);
            assert_eq!(posture.killed_anim(), killed);
            assert_eq!(posture.fall_ko_anim(), fall);
            assert_eq!(posture.get_up_anim(), up);
            // FUN_00474d60 FUN_00483d90
            assert_eq!(get_up_for_fall(fall), up);
        }

        // 0x477ba6
        assert_eq!(punch_ko_for_difficulty(80, 0), 80);
        assert_eq!(punch_ko_for_difficulty(80, 1), 80);
        assert_eq!(punch_ko_for_difficulty(80, 2), 120);
        assert_eq!(punch_ko_for_difficulty(150, 2), 225);
    }

    /// FUN_00475bd0 cases 2–4, 31–44.
    #[test]
    fn hero_hit_reactions_follow_posture_on_real_data() {
        let Some(gd) = test_game_data() else { return };
        use crate::actions::{Hit, Order};
        use crate::scene::Scene;

        let load_h02 = || {
            let mut s = Scene::load(&gd, "H02_Not_EC").unwrap();
            s.ai.perception = false;
            let h = s.heroes().into_iter().find(|&i| s.sprites[i].label.starts_with("RobinHood")).unwrap();
            let v = (0..s.sprites.len()).find(|&i| s.is_hostile_npc(i) && !s.is_down(i)).unwrap();
            (s, h, v)
        };

        let (mut s, h, v) = load_h02();
        s.order_crouch(h, true).unwrap();
        for t in 1..=30 {
            s.step(t);
        }
        assert!(s.crouched(h));
        s.on_hero_hit(h, Some(v), Hit { health: 10, ko: 0 });
        assert_eq!(s.sprites[h].anim, ids::HIT_CROUCHED, "crouched hit plays 42");
        assert!(s.crouched(h), "crouched light hit preserves crouch (FUN_0046bcf0(10, 0))");
        for t in 31..=80 {
            s.step(t);
        }
        assert!(s.crouched(h));
        assert_eq!(s.sprites[h].anim, ids::CROUCH_IDLE);

        let (mut s, h, v) = load_h02();
        s.order_crouch(h, true).unwrap();
        for t in 1..=30 {
            s.step(t);
        }
        s.on_hero_hit(h, Some(v), Hit { health: 0, ko: 250 });
        assert_eq!(s.sprites[h].anim, ids::KNOCKED_FLAT, "crouched KO plays 46");
        assert!(!s.crouched(h));

        let (mut s, h, v) = load_h02();
        s.order_crouch(h, true).unwrap();
        for t in 1..=30 {
            s.step(t);
        }
        s.on_hero_hit(h, Some(v), Hit { health: 500, ko: 0 });
        assert_eq!(s.sprites[h].anim, ids::HIT_DEAD_CROUCHED, "crouched kill plays 43");
        assert!(!s.crouched(h));

        let (mut s, h, v) = load_h02();
        s.sprites[h].anim = ids::BOW_DRAW;
        s.on_hero_hit(h, Some(v), Hit { health: 10, ko: 0 });
        assert_eq!(s.sprites[h].anim, ids::HIT_BOW, "bow hit plays 111");

        let (mut s, h, v) = load_h02();
        s.sprites[h].anim = ids::BOW_SHOOT;
        s.on_hero_hit(h, Some(v), Hit { health: 0, ko: 110 });
        assert_eq!(s.sprites[h].anim, ids::FALL_KO_BOW, "bow KO plays 114");
        s.actions.heroes.get_mut(&h).unwrap().ko_meter = crate::actions::KO_UP_THRESHOLD;
        let mut woke_117 = false;
        for t in 1..=200 {
            s.step(t);
            if s.sprites[h].anim == ids::GET_UP_BOW {
                woke_117 = true;
                break;
            }
        }
        assert!(woke_117, "bow KO wakes with anim 117");

        let (mut s, h, v) = load_h02();
        s.sprites[h].anim = ids::BOW_DRAW;
        s.on_hero_hit(h, Some(v), Hit { health: 500, ko: 0 });
        assert_eq!(s.sprites[h].anim, ids::HIT_DEAD_BOW, "bow kill plays 112");

        let (mut s, h, v) = load_h02();
        s.sprites[h].anim = 67; // sword strike slot 0
        s.on_hero_hit(h, Some(v), Hit { health: 10, ko: 0 });
        assert_eq!(s.sprites[h].anim, ids::HIT_SWORD, "sword hit plays 104");

        let (mut s, h, v) = load_h02();
        s.sprites[h].anim = 70;
        s.on_hero_hit(h, Some(v), Hit { health: 0, ko: 110 });
        assert_eq!(s.sprites[h].anim, ids::FALL_KO_SWORD, "sword KO plays 107");
        s.actions.heroes.get_mut(&h).unwrap().ko_meter = crate::actions::KO_UP_THRESHOLD;
        let mut woke_110 = false;
        for t in 1..=200 {
            s.step(t);
            if s.sprites[h].anim == ids::GET_UP_SWORD {
                woke_110 = true;
                break;
            }
        }
        assert!(woke_110, "sword KO wakes with anim 110");

        let (mut s, h, v) = load_h02();
        s.sprites[h].anim = 70;
        s.on_hero_hit(h, Some(v), Hit { health: 500, ko: 0 });
        assert_eq!(s.sprites[h].anim, ids::HIT_DEAD_SWORD, "sword kill plays 105");

        let (s, h, _) = load_h02();
        assert_eq!(s.shoot_range_of(h), 400.0);
        let _ = Order::Shoot;
        assert_eq!(crate::actions::NoiseKind::Punch.radius(), 70.0);
        assert_eq!(crate::actions::NoiseKind::ArrowImpact.radius(), 50.0);
        assert_eq!(crate::actions::NoiseKind::BodyDrop.radius(), 70.0);
        assert_eq!(crate::actions::ARROW_HIT_RADIUS, 15.0);
        assert_eq!(crate::actions::BODY_REACH, 39.0);
        assert_eq!(crate::actions::PUNCH_EXEC_REACH, 40.0);
        assert_eq!(crate::actions::DEFAULT_HEALTH, 100);
        assert_eq!(crate::actions::STRIKE_SLACK, 0.0);
    }
}
