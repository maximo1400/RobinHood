//! Two men stand sword in hand (order 54, `0x4761b4`): they take turns at harmless low strikes and ducks and keep
//! their distance (`FUN_0047dc00`, `FUN_0047d560`, `FUN_0047e1e0`) [bin]. Nobody counts as busy meanwhile, so an
//! order or a decision of the AI breaks it off like Game.exe's order priorities do.

use super::shield::ShieldWalk;
use super::*;
use crate::anim::dir_vector;
use crate::orders::step_turn;
use std::collections::BTreeMap;

const STANCE: u16 = 54;
pub const STEP_FORWARD: u16 = 55;
const STEP_BACKWARD: u16 = 56;
/// (low strike, its slot, the duck under it): one of the two at random (`0x47e06f..0x47e1b0`) [bin].
const LOW: [(u16, usize, u16); 2] = [(59, 0xd, 62), (60, 0xc, 61)];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stance {
    foe: usize,
    /// His turn (`+0x288`), and he may not lose it before he acts (`+0x289`).
    turn: bool,
    sure: bool,
    /// Duck to play as soon as he is free (`+0x28c`), 0 = none.
    duck: u16,
    /// Low strike, duck or step he is at: its end, 0 = none; the key frame of a strike with its slot.
    until: u64,
    key: u64,
    slot: usize,
    /// Way per tick of a step.
    step: Option<(f32, f32)>,
}

crate::save::codec::record!(Stance { foe, turn, sure, duck, until, key, slot, step });

impl Scene {
    /// Low strike, duck or step of the stance under way.
    pub(crate) fn stance_acts(&self, i: usize) -> bool {
        self.actions.stances.get(&i).is_some_and(|s| s.until > 0)
    }

    /// Who walks sword in hand with his face to the enemy (AI flag `0x800`, `0x412755`; `FUN_0047c130`) [bin].
    pub(crate) fn sword_walkers(&self) -> BTreeMap<usize, ShieldWalk> {
        let walks = self.ai.facing_walks();
        walks.filter_map(|(i, foe)| {
            let rush = self.sprites[i].motion.as_deref().filter(|m| m.is_moving())?.running;
            let (me, at) = (self.feet_of(i), self.feet_of(foe));
            let face = (at.0 - me.0, at.1 - me.1);
            (face != (0.0, 0.0)).then(|| {
                (i, ShieldWalk { dir: dir_from_vector(face.0, face.1), face, speed: 1.0, base: STEP_FORWARD, rush })
            })
        }).collect()
    }

    /// He may stand in the stance: nothing else holds him.
    fn stands_free(&self, i: usize) -> bool {
        let Some(s) = self.sprites.get(i).filter(|s| !s.hidden) else { return false };
        let Some(m) = s.motion.as_deref() else { return false };
        let t = s.object().anim_table();
        if m.is_moving() || m.crouched || m.climb.transit.is_some() || m.climb.legup.is_some() || !t.has(STANCE)
            || self.is_down(i) || self.is_exhausted(i) || self.shield_raised(i)
        {
            return false;
        }
        let free = match self.actions.heroes.get(&i) {
            Some(h) => {
                !h.busy() && h.carrying.is_none() && h.netted.is_none() && h.flat.is_none() && h.rising.is_none()
                    && h.recover_at.is_none() && !self.is_disguised(i) && !self.disguise_changing(i)
            }
            None => !self.npc_busy(i) && (m.weapon_ready || !t.has(141)),
        };
        free && matches!(s.anim, anim::ids::IDLE_REST | anim::ids::STAND | 140 | STANCE..=62)
    }

    pub(super) fn step_stances(&mut self, tick: u64) {
        let pairs = self.ai.sword_pairs(self);
        let mut stances = std::mem::take(&mut self.actions.stances);
        stances.retain(|&i, _| {
            let stays = pairs.contains_key(&i);
            if !stays && self.stands_free(i) && (STANCE..=62).contains(&self.sprites[i].anim) {
                self.stand_at_ease(i);
            }
            stays
        });
        for (&i, &foe) in &pairs {
            if stances.get(&i).is_none_or(|s| s.foe != foe) {
                // Who joins gets the turn (`FUN_0047d4c0`).
                stances.insert(i, Stance { foe, turn: true, sure: true, ..Stance::default() });
                if let Some(his) = stances.get_mut(&foe).filter(|s| s.foe == i) {
                    his.turn = false;
                }
            }
            if !self.stands_free(i) {
                let s = stances.get_mut(&i).unwrap();
                *s = Stance { foe, turn: s.turn, sure: s.sure, ..Stance::default() };
                continue;
            }
            self.step_stance(i, foe, &pairs, &mut stances, tick);
        }
        self.actions.stances = stances;
    }

    fn stand_at_ease(&mut self, i: usize) {
        if self.actions.heroes.contains_key(&i) {
            self.hero_idle(i);
        } else {
            let dir = self.dir_of(i);
            self.play(i, anim::ids::STAND, dir, false);
        }
    }

    fn step_stance(
        &mut self, i: usize, foe: usize, pairs: &BTreeMap<usize, usize>, stances: &mut BTreeMap<usize, Stance>, tick: u64,
    ) {
        let mut s = stances[&i];
        let mutual = pairs.get(&foe) == Some(&i);
        if s.until > 0 {
            if let Some((x, y)) = s.step {
                let sprite = &mut self.sprites[i];
                if let Some(m) = sprite.motion.as_deref_mut() {
                    m.pos = (m.pos.0 + x, m.pos.1 + y);
                }
                crate::scene::sync_feet(sprite);
            } else if s.key > 0 && tick >= s.key {
                s.key = 0;
                self.low_strike_lands(i, foe, s.slot, mutual, tick);
            }
            if tick >= s.until {
                if s.step.is_none() {
                    // A low strike and a duck are a rest (`0x476bb5..0x476c1f`) [bin].
                    let rest = self.endurance(i) / 10;
                    self.set_melee_fatigue(i, self.melee_fatigue(i).saturating_sub(rest));
                }
                (s.until, s.step) = (0, None);
            }
            stances.insert(i, s);
            return;
        }
        // One sector a tick towards the first opponent (`0x4761b4`).
        let (me, at) = (self.feet_of(i), self.feet_of(foe));
        let dir = step_turn(self.dir_of(i), dir_from_vector(at.0 - me.0, at.1 - me.1));
        if self.sprites[i].anim != STANCE {
            self.play(i, STANCE, dir, false);
        } else if dir != self.dir_of(i) {
            self.face_dir(i, dir);
            if let Some(n) = self.actions.npcs.get_mut(&i) {
                n.dir = dir;
            }
        }
        if self.melee_fatigue(i) >= sword::FATIGUE_LIMIT {
            self.enter_exhausted(i);
            self.pass_turn(&mut s, stances, i);
            stances.insert(i, s);
            return;
        }
        if s.duck > 0 {
            let len = self.play(i, s.duck, dir, true);
            (s.duck, s.until) = (0, tick + len.max(1));
            stances.insert(i, s);
            return;
        }
        let reach = |k: usize| self.sword_of(k).map_or(0.0, |p| f32::from(p.dist[2]));
        let d = self.blow_dist(i, foe);
        let (mine, his) = (d <= reach(i), d <= reach(foe));
        let acts = if !mutual {
            self.actions.roll100() < 10 // `0x47dedf`
        } else if !s.turn {
            false
        } else if std::mem::take(&mut s.sure) {
            true
        } else {
            let foes = pairs.iter().filter(|p| *p.1 == i).fold(0u16, |n, p| n.saturating_add(self.melee_skill(*p.0)));
            let keeps = self.actions.roll100() > sword::turn_handover_chance(self.melee_skill(i), foes) && (mine || !his);
            if !keeps {
                self.pass_turn(&mut s, stances, i);
            }
            keeps
        };
        if acts && mine {
            let (anim, slot, duck) = LOW[usize::from(self.actions.roll100() % 2)];
            let len = self.play(i, anim, dir, true);
            let key = key_tick(self.sprites[i].group()).unwrap_or(len);
            (s.until, s.key, s.slot) = (tick + len.max(1), tick + key.max(1), slot);
            if mutual && let Some(f) = stances.get_mut(&foe) {
                f.duck = duck;
            }
        } else {
            self.keep_distance(i, foe, d, mine || his, &mut s, tick);
        }
        stances.insert(i, s);
    }

    /// `FUN_0047ebc0`, `0x481d93`: his turn is over; the other man's lasts until he has acted.
    fn pass_turn(&self, s: &mut Stance, stances: &mut BTreeMap<usize, Stance>, i: usize) {
        s.turn = false;
        if let Some(f) = stances.get_mut(&s.foe).filter(|f| f.foe == i) {
            (f.turn, f.sure) = (true, true);
        }
    }

    /// Key frame of a low strike (`0x476c34..0x476d71`) [bin]: a real blow in the back of a man sword in hand, else
    /// only the clash of the blades.
    fn low_strike_lands(&mut self, i: usize, foe: usize, slot: usize, mutual: bool, tick: u64) {
        let (me, at) = (self.feet_of(i), self.feet_of(foe));
        let ahead = dir_vector(self.dir_of(foe));
        let behind = ahead.0 * (at.0 - me.0) + ahead.1 * Y_STRETCH * (at.1 - me.1) * Y_STRETCH > 0.0;
        let armed = sword::HitPosture::from_anim(self.sprites[foe].anim, self.crouched_any(foe)) == sword::HitPosture::Sword;
        if behind && armed && !self.is_down(foe) {
            if let Some(p) = self.sword_of(i).cloned() {
                self.land_strike(i, foe, slot, &p);
            }
        } else if mutual {
            self.actions.push(ActionEvent::Clash { tick, by: i, target: foe });
        }
    }

    /// A step towards the enemy out of the reach of both, or away from one who is too near (`FUN_0047e1e0`). Not a
    /// combat trainer (`+0xa39`) [bin], and not a hero: his place is the player's affair [eng].
    fn keep_distance(&mut self, i: usize, foe: usize, d: f32, in_reach: bool, s: &mut Stance, tick: u64) {
        if self.actions.heroes.contains_key(&i) || self.actions.invulnerable.contains(&i) {
            return;
        }
        let near = self.sword_of(i).map_or(0.0, |p| f32::from(p.dist[0]));
        let (sign, anim) = match () {
            () if !in_reach => (1.0, STEP_FORWARD),
            () if d < near => (-1.0, STEP_BACKWARD),
            () => return,
        };
        let (me, at) = (self.feet_of(i), self.feet_of(foe));
        let v = (at.0 - me.0, at.1 - me.1);
        let far = v.0.hypot(v.1);
        let dir = self.dir_of(i);
        let sprite = &self.sprites[i];
        let (obj, table) = (sprite.object(), sprite.object().anim_table());
        // One round of the step back is its length in both directions (`0x5bddb0(0x38)`).
        let Some(g) = table.group(obj, STEP_BACKWARD, dir) else { return };
        let len: f32 = obj.groups[g].frames.iter().map(|f| f32::from(f.extra).abs()).sum();
        let ticks = anim::group_ticks(&obj.groups[g]).max(1);
        if far == 0.0 || len == 0.0 {
            return;
        }
        let way = (v.0 / far * len * sign, v.1 / far * len * sign);
        let free = self.nav.as_ref().zip(sprite.motion.as_deref()).is_some_and(|(nav, m)| {
            m.area.is_some_and(|a| nav.areas[a].segment_free(m.pos, (m.pos.0 + way.0, m.pos.1 + way.1), nav.half))
        });
        if !free || self.ai.npc_of(i).is_some_and(|k| self.ai.npcs[k].script_locked()) {
            return;
        }
        self.play(i, anim, dir, false);
        s.until = tick + ticks;
        s.step = Some((way.0 / ticks as f32, way.1 / ticks as f32));
    }
}
