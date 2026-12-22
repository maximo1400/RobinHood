//! Two men stand sword in hand (order 54, `0x4761b4`): they take turns at harmless low strikes and ducks and keep
//! their distance (`FUN_0047dc00`, `FUN_0047d560`, `FUN_0047e1e0`) [bin]. Nobody counts as busy meanwhile, so an
//! order or a decision of the AI breaks it off like Game.exe's order priorities do.

use super::shield::{SHIELD_WALK_FWD, ShieldWalk, walk_anim};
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
        if acts && mine && self.gives_ground(i, foe, pairs) && self.step_back(i, &mut s, tick) {
        } else if acts && mine {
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

    /// A hero the player has not selected gives ground instead of a low strike when too many come at him
    /// (`FUN_0047ec10`): the skills of those before him and in reach, 1 for each farther off, against the skills of
    /// all who fight his first opponent [bin].
    fn gives_ground(&mut self, i: usize, foe: usize, pairs: &BTreeMap<usize, usize>) -> bool {
        if !self.actions.heroes.contains_key(&i) || self.actions.selected.contains(&i) {
            return false;
        }
        let me = self.feet_of(i);
        let ahead = dir_vector(self.dir_of(i));
        let reach = |k: usize| self.sword_of(k).map_or(0.0, |p| f32::from(p.dist[2]));
        let against = pairs.keys().copied().filter(|&k| k != i && (k == foe || pairs[&k] == i)).fold(0u32, |n, k| {
            let at = self.feet_of(k);
            let (x, y) = (at.0 - me.0, at.1 - me.1);
            match () {
                () if x * ahead.0 + y * ahead.1 < 0.0 => n,
                () if self.blow_dist(i, k) <= reach(i).max(reach(k)) => n + u32::from(self.melee_skill(k)),
                () => n + 1,
            }
        });
        let with = pairs.iter().filter(|p| *p.1 == foe).fold(0u32, |n, p| n + u32::from(self.melee_skill(*p.0)));
        u32::from(self.actions.roll100()) * against > with * 100
    }

    /// One step straight back if the way is free (`0x47ee82..0x47ef0c`) [bin].
    fn step_back(&mut self, i: usize, s: &mut Stance, tick: u64) -> bool {
        let (me, ahead, len) = (self.feet_of(i), dir_vector(self.dir_of(i)), self.step_length(i));
        let to = (me.0 - ahead.0 * len, me.1 - ahead.1 * len);
        let free = self.way_free(i, to);
        if free {
            self.step_to(i, to, Some(STEP_BACKWARD), s, tick);
        }
        free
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
    /// combat trainer (`+0xa39`), and not a hero the player has selected (`0x47e221..0x47e252`) [bin].
    fn keep_distance(&mut self, i: usize, foe: usize, d: f32, in_reach: bool, s: &mut Stance, tick: u64) {
        if self.actions.selected.contains(&i) || self.actions.invulnerable.contains(&i) {
            return;
        }
        let near = self.sword_of(i).map_or(0.0, |p| f32::from(p.dist[0]));
        if let Some(walk) = self.line_step(i, foe) {
            if let Some(to) = walk {
                self.step_to(i, to, None, s, tick);
            }
            return;
        }
        let area = |k: usize| self.sprites[k].motion.as_deref().and_then(|m| m.area);
        let (sign, anim) = match () {
            () if !in_reach => (1.0, STEP_FORWARD),
            () if d < near && area(i) == area(foe) => (-1.0, STEP_BACKWARD),
            () => return,
        };
        let (me, at) = (self.feet_of(i), self.feet_of(foe));
        let v = (at.0 - me.0, at.1 - me.1);
        let far = v.0.hypot(v.1);
        // He stands on the very same spot: anywhere (`0x47e5dd..0x47e5f8`).
        let u = if far > 0.0 { (v.0 / far, v.1 / far) } else { dir_vector((self.actions.roll100() % 16) as u8) };
        let len = self.step_length(i);
        let to = (me.0 + u.0 * len * sign, me.1 + u.1 * len * sign);
        if self.way_free(i, to) {
            self.step_to(i, to, Some(anim), s, tick);
        } else if sign < 0.0
            && let Some((nav, m)) = self.nav.as_ref().zip(self.sprites[i].motion.as_deref())
            && let Some(p) = super::legup::PushOut::new(nav, m.layer, me).spot(to, nav.half)
        {
            // No room behind him: the nearest place beside the wall (`0x47e660..0x47e712`) [bin].
            self.step_to(i, p, Some(anim), s, tick);
        }
    }

    /// Across a low jump nobody steps back or forward, each keeps his place on his end of it (`0x47e2ae..0x47e35a`)
    /// [bin]. `None`: they are not across one; the place, if he is not there yet and the way is free.
    fn line_step(&self, i: usize, foe: usize) -> Option<Option<(f32, f32)>> {
        let place = |k: usize| self.sprites[k].motion.as_deref().and_then(|m| Some((m.area?, m.pos)));
        let (me, his) = (place(i)?, place(foe)?);
        let reach = f32::from(self.sword_of(i)?.dist[2]);
        self.ai.strike_line(self, foe, i)?; // it takes both (`0x47d23e..0x47d25d`)
        let others: Vec<(f32, f32)> = self.ai.sword_pairs(self).iter()
            .filter(|&(&k, &t)| k != i && t == foe)
            .filter_map(|(&k, _)| place(k).filter(|p| p.0 == me.0).map(|p| p.1))
            .collect();
        self.ai.strike_line(self, i, foe)?;
        let to = self.nav.as_ref()?.place_on_line(me, his, reach, &others);
        Some(to.filter(|&p| (p.0 - me.1.0).hypot(p.1 - me.1.1) > 1.0 && self.way_free(i, p)))
    }

    fn way_free(&self, i: usize, to: (f32, f32)) -> bool {
        self.nav.as_ref().zip(self.sprites[i].motion.as_deref())
            .is_some_and(|(nav, m)| m.area.is_some_and(|a| nav.areas[a].segment_free(m.pos, to, nav.half)))
    }

    /// One round of the step back is the length of every step (`0x5bddb0(0x38)`).
    fn step_length(&self, i: usize) -> f32 {
        let obj = self.sprites[i].object();
        let g = obj.anim_table().group(obj, STEP_BACKWARD, self.dir_of(i));
        g.map_or(0.0, |g| obj.groups[g].frames.iter().map(|f| f32::from(f.extra).abs()).sum())
    }

    /// At most one round towards `to`, with the face to the enemy; without `anim` the step that suits the way.
    fn step_to(&mut self, i: usize, to: (f32, f32), anim: Option<u16>, s: &mut Stance, tick: u64) {
        let (me, dir, len) = (self.feet_of(i), self.dir_of(i), self.step_length(i));
        let v = (to.0 - me.0, to.1 - me.1);
        let far = v.0.hypot(v.1);
        let obj = self.sprites[i].object();
        let table = obj.anim_table();
        let Some(g) = table.group(obj, STEP_BACKWARD, dir) else { return };
        if len == 0.0 || far < 1.0 || self.ai.npc_of(i).is_some_and(|k| self.ai.npcs[k].script_locked()) {
            return;
        }
        let anim = anim.unwrap_or_else(|| {
            let a = walk_anim(dir_vector(dir), v) - SHIELD_WALK_FWD + STEP_FORWARD;
            if table.has(a) { a } else { STEP_FORWARD }
        });
        let share = (len / far).min(1.0);
        let ticks = ((anim::group_ticks(&obj.groups[g]).max(1) as f32 * far * share / len).ceil() as u64).max(1);
        self.play(i, anim, dir, false);
        s.until = tick + ticks;
        s.step = Some((v.0 * share / ticks as f32, v.1 * share / ticks as f32));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::tests::place_near;

    /// `FUN_0047ec10`, `0x47ee82..0x47ef0c` [bin]: against three men the hero steps back now and then, straight away from
    /// them; not while the player has him selected, and not from one man no better than he.
    #[test]
    fn unselected_hero_gives_ground_to_a_crowd() {
        let Some(mut s) = Scene::test_load("H02_Not_EC") else { return };
        let h = s.heroes()[0];
        let skill = s.melee_skill(h);
        let men: Vec<usize> = s.ai.npcs.iter().map(|n| n.sprite).filter(|&i| s.sword_of(i).is_some() && s.melee_skill(i) >= skill).take(3).collect();
        place_near(&mut s, h, men[0], -45.0);
        place_near(&mut s, men[1], men[0], 3.0);
        place_near(&mut s, men[2], men[0], -3.0);
        s.face_dir(h, dir_from_vector(1.0, 0.0));
        let yields = |s: &mut Scene, men: &[usize]| {
            let pairs: BTreeMap<usize, usize> = men.iter().map(|&m| (m, h)).chain([(h, men[0])]).collect();
            (0..200).filter(|_| s.gives_ground(h, men[0], &pairs)).count()
        };
        s.actions.selected = vec![h];
        assert_eq!(yields(&mut s, &men), 0);
        s.actions.selected.clear();
        assert!((60..200).contains(&yields(&mut s, &men)));
        let from = s.feet_of(h);
        let mut st = Stance::default();
        assert!(s.step_back(h, &mut st, 10));
        assert!(s.sprites[h].anim == STEP_BACKWARD && st.until > 10);
        let step = st.step.unwrap();
        assert!(step.0 < 0.0 && step.1.abs() < 0.01, "{step:?} from {from:?}");
    }
}
