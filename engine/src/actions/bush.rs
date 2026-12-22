//! Bush hiding, orders 134–137. See notes/actions.md §8b and notes/ai.md.
//! No player order starts it in Game.exe; diving in crouched is the engine's [eng].
//! Orders — [bin] 0x496510 0x49ae18 0x49af28 0x497289 FUN_005b8050 0x49729f 0x4972b1 FUN_0046bcf0
//!   FUN_005c8120
//! Starting posture and sight — [data] FUN_004a1450 0x492251 0x4a1424 0x4a14d9 0x4a152e FUN_00489680
//!   0x4896e3..0x4896f4
//! Wasp tick — 0x4bcec0 0x678a0c 0x4be0e0 FUN_004bcba0

use super::*;
use crate::orders::Mover;

/// [bin + data]
pub const HIDE_START: u16 = 134;
/// Dive into the bush (order 135, 5 frames / 17 ticks, played once) [bin + data].
pub const HIDE_ENTER: u16 = 135;
/// [bin + data]
pub const IN_BUSH: u16 = 136;
/// Come out of the bush (order 137, 5 frames / 8 ticks, played once) [bin + data].
pub const HIDE_EXIT: u16 = 137;

pub fn is_hidden_anim(anim: u16) -> bool {
    matches!(anim, HIDE_START | HIDE_ENTER | IN_BUSH)
}

/// True when a new path must start with the way out (137): the hero dove in himself (crouched).
pub fn holds_pose(m: &Mover) -> bool {
    m.crouched && is_hidden_anim(m.anim)
}

/// 0x4bcf86
pub fn exit_before_move(m: &mut Mover, obj: &crate::formats::rhs::RhsObject, table: &AnimTable) -> bool {
    if holds_pose(m) {
        if !table.has(HIDE_EXIT) {
            return false;
        }
        m.set_anim(HIDE_EXIT, obj, table);
    }
    if m.anim != HIDE_EXIT {
        return false;
    }
    m.group = table.group(obj, HIDE_EXIT, m.dir).unwrap_or(m.group);
    m.play_tick(obj, true);
    let Some(g) = obj.groups.get(m.group) else { return false };
    let last = g.frames.len().saturating_sub(1);
    let done = g.frames.is_empty() || (m.frame >= last && m.frame_tick >= g.frames[last].duration);
    !done
}

impl Scene {
    pub fn bush_hidden(&self, h: usize) -> Option<usize> {
        let s = self.sprites.get(h)?;
        let m = s.motion.as_deref()?;
        if !is_hidden_anim(s.anim) || m.is_moving() {
            return None;
        }
        self.bush_at_layer(m.pos, m.layer)
    }

    /// FUN_004a1450 FUN_00489680 [bin]
    pub fn ambush_posture(&self, h: usize) -> bool {
        let Some(s) = self.sprites.get(h) else { return false };
        let Some(m) = s.motion.as_deref() else { return false };
        matches!(s.anim, HIDE_START | IN_BUSH) && !m.crouched && !m.is_moving() && self.actions.heroes.contains_key(&h)
    }

    /// Sprite posture 0x17, set by `SetPosture(pc, 100)` (`0x5765ec`): H07 puts the disguised Robin of the archery
    /// contest in it. Its readers [bin]: `FUN_00489680` (nobody sees him, like the ambush postures 0x15 / 0x16),
    /// the bow click on a soldier (`0x4df183`: bark E14, no shot), and the bow elements 0x1d / 0x20..0x23 / 0xb2
    /// (`FUN_00472070` `0x472606..0x472cbb`), which pick anims 272..=281 (85..=94 + 187) instead of 85..=94; the
    /// bow cases keep the posture (`0x475f42`: `FUN_0046bcf0(0x17, 4)`). The head and target points treat it as
    /// standing. Only RobinTown has 272..=281 [data]; the engine's H07 Robin is RobinHood, so the bow keeps its
    /// usual anims here.
    pub fn contest_posture(&self, h: usize) -> bool {
        self.actions.contest_posture.contains(&h)
    }

    /// `SetPosture` (#92): 100 enters posture 0x17, any other value leaves it (`0x576440` jump table) [bin].
    pub fn set_script_posture(&mut self, h: usize, posture: i32) {
        if posture == 100 && self.actions.heroes.contains_key(&h) {
            self.actions.contest_posture.insert(h);
        } else {
            self.actions.contest_posture.remove(&h);
        }
    }

    /// Posture 0x17 lasts while the hero stands (anims 0..=4) or uses the bow (85..=94, 234..=237, 272..=281); a walk,
    /// crouch, blow or any other action sets another posture. Of the 178 calls of `FUN_0046bcf0` only the bow shots
    /// (`0x475f53`, `0x47608d`) and `SetPosture` write 0x17, and the idle orders for it (`0x494b45`) write none [bin].
    fn step_contest_posture(&mut self) {
        let keeps = |s: &Scene, h: usize| {
            let Some(sp) = s.sprites.get(h) else { return false };
            let moving = sp.motion.as_deref().is_some_and(|m| m.is_moving() || m.crouched);
            !moving
                && !sp.hidden
                && !s.hero_down(h)
                && !s.hero_netted(h)
                && matches!(sp.anim, 0..=4 | 85..=94 | 234..=237 | 272..=281)
        };
        let gone: Vec<usize> = self.actions.contest_posture.iter().copied().filter(|&h| !keeps(self, h)).collect();
        for h in gone {
            self.actions.contest_posture.remove(&h);
        }
    }

    /// Dive in / stay hidden (see the module docs). Runs after the hero actions each tick.
    pub(crate) fn step_bush(&mut self, tick: u64) {
        self.step_contest_posture();
        let mut heroes: Vec<usize> = self.actions.heroes.keys().copied().collect();
        heroes.sort_unstable();
        for h in heroes {
            let Some(s) = self.sprites.get(h) else { continue };
            let Some(m) = s.motion.as_deref() else { continue };
            if s.hidden || m.is_moving() || m.climb.transit.is_some() {
                continue;
            }
            let free = !self.hero_down(h)
                && !self.hero_netted(h)
                && self.actions.heroes.get(&h).is_some_and(|x| !x.busy() && x.carrying.is_none());
            let in_bush = self.bush_at_layer(m.pos, m.layer).is_some();
            let (anim, start, dir) = (s.anim, s.anim_start, m.dir);
            let has = |a: u16| AnimTable::new(s.object()).has(a);
            match anim {
                ids::CROUCH_IDLE if m.crouched && free && in_bush && has(HIDE_ENTER) && has(IN_BUSH) => {
                    self.play(h, HIDE_ENTER, dir, true);
                }
                HIDE_ENTER | IN_BUSH if m.crouched && free && !in_bush => {
                    // Moved out of the bush without walking (script placement): plain idle.
                    self.hero_idle(h);
                }
                HIDE_ENTER => {
                    let len = anim::group_ticks(&s.object().groups[s.group]);
                    if tick.saturating_sub(start) >= len {
                        self.play(h, IN_BUSH, dir, false);
                    }
                }
                HIDE_EXIT if free => {
                    // The way out finished without a walk (the order was cancelled): idle again.
                    let len = anim::group_ticks(&s.object().groups[s.group]);
                    if tick.saturating_sub(start) >= len {
                        self.hero_idle(h);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
impl Scene {
    /// Test hook: override a soldier's profile rank (`+0x58`) and intel (`+0x32`).
    pub fn set_soldier_profile_for_test(&mut self, i: usize, rank: Option<u32>, intel: Option<u16>) {
        if let Some(r) = rank {
            self.actions.soldier_ai_roles.insert(i, r);
        }
        if let Some(v) = intel {
            self.actions.soldier_intel_skills.insert(i, v);
        }
    }
}
