//! Hiding in a bush: hero orders 134–137 (`notes/actions.md` §8b, `notes/ai.md` "Bush hiding").
//!
//! Decoded from Game.exe [bin]:
//! * PC dispatcher `0x496510` (jump table `0x49ae18`, index byte table `0x49af28`, `order − 0xe`):
//!   order 134 → `0x497289` plays anim 134 with flag 1 (`FUN_005b8050(order, 0x86, 1, 0)`); order 136
//!   → `0x49729f` plays anim 136 with flag 1; orders 135 and 137 share `0x4972b1`: they play their
//!   anim with flag 0, and when it ends (`FUN_005b8050` returns 0) go back to the idle posture
//!   (`FUN_0046bcf0(1, 0)`) and post message `0xf` to the mission (`FUN_005c8120(0xf, pc)`).
//! * The anims [data]: 134 one frame (the crouched "about to dive" pose), 135 five frames / 17
//!   ticks (dive in), 136 one frame (inside the bush), 137 five frames / 8 ticks (come out), on every
//!   hero and merry man `.rhs`. Missions start some merry men in action 134 or 136 (ambushes).
//! * Postures: the map's start action goes through `FUN_004a1450` (from the spawn code `0x492251`
//!   and `0x4a1424`): action 134 → posture **0x15**, 136 → posture **0x16** (`0x4a14d9`, `0x4a152e`),
//!   each with mission message 0xf. The sight value `FUN_00489680` returns 0 for postures
//!   0x15..0x17 (`0x4896e3..0x4896f4`), so a merry man waiting in ambush is unseen by everybody,
//!   with no distance or combat exception, until 135 / 137 end with posture 1 [bin]. No order case
//!   sets 0x15 / 0x16, so a hero who dives in during play has no such posture.
//! * `0x4bcec0` (once read here as a "flush out") is the **wasp** tick (projectile kind 0xa, vtable
//!   `0x678a0c`, 20 spawned by the nest kind 0xb at `0x4be0e0`): it targets soldiers (`type & 0x1f
//!   == 0x14`, `FUN_004bcba0`), and element `0x89` is posted to that soldier, not to a hidden PC.
//!
//! Engine model **[inf]** (the player-side trigger was not found in Game.exe): a crouched hero that
//! stands idle inside a `HIRN/BUSH` spot dives in (135, held on its last frame), then stays hidden
//! (136). The next move order keeps the pose (`Mover::follow`), plays the way out (137) on the
//! spot (the hook in [`crate::orders::Mover::step`]) and then walks. Poses the mission sets on
//! merry men who are not crouched walk off directly. The state is read from the hero's anim, so it
//! needs no save data. How the AI treats a hidden hero is in `crate::ai` (`Scene::bush_hidden`).

use super::*;
use crate::orders::Mover;

/// Crouched "about to dive" pose (order 134, one frame, looped) [bin + data].
pub const HIDE_START: u16 = 134;
/// Dive into the bush (order 135, 5 frames / 17 ticks, played once) [bin + data].
pub const HIDE_ENTER: u16 = 135;
/// Hidden inside the bush (order 136, one frame, looped) [bin + data].
pub const IN_BUSH: u16 = 136;
/// Come out of the bush (order 137, 5 frames / 8 ticks, played once) [bin + data].
pub const HIDE_EXIT: u16 = 137;

/// True for the anims of a hero inside (or diving into) a bush.
pub fn is_hidden_anim(anim: u16) -> bool {
    matches!(anim, HIDE_START | HIDE_ENTER | IN_BUSH)
}

/// True when a new path must start with the way out (137): the hero dove in himself (crouched).
/// A pose set by the mission (merry men waiting in ambush, 134 / 136 standing) walks off directly
/// as before **[inf]**.
pub fn holds_pose(m: &Mover) -> bool {
    m.crouched && is_hidden_anim(m.anim)
}

/// The hook in [`Mover::step`] (called once a new path exists): a hero inside a bush first plays
/// the way out (137) on the spot. Returns true while it holds the hero in place [inf: order 137 is
/// what Game.exe posts to bring a hidden character out, `0x4bcf86`].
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
    /// Index of the `BUSH` hiding spot hero `h` is hidden in (orders 134 / 135 / 136 on a bush spot
    /// of his layer), else `None`.
    pub fn bush_hidden(&self, h: usize) -> Option<usize> {
        let s = self.sprites.get(h)?;
        let m = s.motion.as_deref()?;
        if !is_hidden_anim(s.anim) || m.is_moving() {
            return None;
        }
        self.bush_at_layer(m.pos, m.layer)
    }

    /// Hero `h` holds a mission-start ambush pose (134 / 136 while not crouched): posture 0x15 /
    /// 0x16, unseen by every observer (`FUN_004a1450`, `FUN_00489680`) [bin].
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
