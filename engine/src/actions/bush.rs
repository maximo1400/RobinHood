//! Bush hiding, orders 134–137. See notes/actions.md §8b and notes/ai.md.
//! The player trigger is inferred [inf].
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
/// [inf]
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

    /// Dive in / stay hidden (see the module docs). Runs after the hero actions each tick.
    pub(crate) fn step_bush(&mut self, tick: u64) {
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
