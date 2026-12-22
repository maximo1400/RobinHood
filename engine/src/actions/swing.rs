//! Whom a sword blow hits, and when: the arcs of `0x481ef0`, `0x4801d0`, `0x4808f0`, `0x47faf0`, `0x47f520` and
//! `0x480e90` [bin]. See "Strikes" in notes/actions.md.

use super::{Effect, NpcEffect, Scene, hero_stem, sword};
use crate::anim::dir_vector;
use crate::save::codec::{Bin, BinReader, BinWriter, record};
use anyhow::Result;

/// `0x6774c8`: height window of a thrust.
const THRUST_HEIGHT: f32 = 40.0;
const SECTOR: f32 = 22.5;
/// `0x5fcdf0` adds 0.1 rad to the angle of a facing.
const SECTOR_BIAS: f32 = 0.1 * 180.0 / std::f32::consts::PI;

/// A blow whose blade still travels.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Swing {
    by: usize,
    slot: usize,
    start: u64,
    /// The victims not reached yet, with the tick of their blow.
    pending: Vec<(usize, u64)>,
    /// Types 3 and 4: facing at the key frame, signed degrees per tick and the end of the turn.
    spin: Option<(u8, i32, i32)>,
}
record!(Swing { by, slot, start, pending, spin });

fn sector(dir: u8, turned: f32) -> u8 {
    ((f32::from(dir) * SECTOR + SECTOR_BIAS + turned) / SECTOR).floor().rem_euclid(16.0) as u8
}

/// `0x5fcd70`: `s` lies in `lo..=hi`, going round when `lo > hi`.
fn within(s: u8, lo: u8, hi: u8) -> bool {
    if lo <= hi { (lo..=hi).contains(&s) } else { s >= lo || s <= hi }
}

/// How the blade travels: degrees per tick (signed), the degrees from the facing back to where the arc starts and on to
/// where it ends, and after how many ticks it stops.
struct Sweep {
    step: f32,
    back: f32,
    ahead: f32,
    ticks: u32,
}

impl Sweep {
    fn of(st: &sword::Strike) -> Option<Sweep> {
        let (back, step) = (f32::from(st.arc), f32::from(st.extra[1]).max(1.0));
        let ahead = match st.kind {
            1 => f32::from(st.extra[0]),
            3 | 5 => 180.0 - back,
            4 | 6 => 360.0,
            _ => return None,
        };
        // Types 5 and 6 move the blade only on the key tick (`0x480e90` with `0x5b8050`).
        let ticks = if matches!(st.kind, 5 | 6) { 1 } else { (ahead / step).ceil().max(1.0) as u32 };
        let sign = if st.side == 1 { -1.0 } else { 1.0 };
        Some(Sweep { step: step * sign, back: back * -sign, ahead: ahead * sign, ticks })
    }

    fn turned(&self, tick: u32) -> f32 {
        let a = self.step * tick as f32;
        if a.abs() < self.ahead.abs() { a } else { self.ahead }
    }

    /// Ticks after the key frame at which the blade reaches sector `s`. On the key frame itself the arc is only set up; the
    /// blade strikes from the next tick on (`0x480506`, `0x47f723`, `0x47fdfd`) [bin].
    fn reaches(&self, dir: u8, s: u8) -> Option<u32> {
        let start = sector(dir, self.back);
        (1..=self.ticks).find(|&n| {
            let end = sector(dir, self.turned(n));
            if self.step < 0.0 { within(s, end, start) } else { within(s, start, end) }
        })
    }
}

impl Scene {
    /// `0x482003..0x48202f` [bin]: plain 3D length, without the isometric stretch.
    pub(crate) fn blow_dist(&self, a: usize, b: usize) -> f32 {
        let (p, q) = (self.foot3(a), self.foot3(b));
        ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2) + (p.2 - q.2).powi(2)).sqrt()
    }

    /// Vfunc `+0x130`: on the sheriff's side.
    pub(crate) fn sheriff_side(&self, i: usize) -> bool {
        self.is_hostile_npc(i) || self.is_sheriff_civilian(i)
    }

    /// The skill that raises the damage of `a`, `FUN_005c1dd0` (`0x5c1dd7..0x5c1e11`) [bin].
    pub(crate) fn strike_skill(&self, a: usize) -> Option<u16> {
        (self.actions.soldier_tier.get(&a) == Some(&0)).then(|| self.melee_skill(a))
    }

    /// `PC +0x5f5` (`0x48f280`) [bin].
    pub(crate) fn is_robin(&self, i: usize) -> bool {
        self.actions.heroes.contains_key(&i) && matches!(hero_stem(&self.sprites[i]), "RobinHood" | "RobinTown")
    }

    /// `FUN_00483070` [bin].
    fn sweepable(&self, a: usize, t: usize) -> bool {
        let netted = self.hero_netted(t) || self.actions.npcs.get(&t).is_some_and(|n| n.netted.is_some());
        let armoured = self.actions.npcs.get(&t).is_some_and(|n| n.armoured && !n.is_civilian);
        t != a
            && self.sprites.get(t).is_some_and(|s| !s.hidden)
            && !self.is_down(t)
            && !netted
            && !(armoured
                && self.actions.heroes.contains_key(&a)
                && !self.is_robin(a))
            && !self.line_blocked(self.arrow_aim(a), self.arrow_aim(t))
    }

    /// Everyone strike `slot` of `a` would hit when he faces `dir`, with the delay in ticks after the key frame.
    /// `engaged` is the opponent, the only victim of a plain blow. Friends are not spared [bin].
    pub(crate) fn strike_victims(&self, a: usize, slot: usize, engaged: usize, dir: u8) -> Vec<(usize, u32)> {
        let Some(p) = self.sword_of(a) else { return Vec::new() };
        let (lo, hi) = p.reach(slot);
        let lo = if sword::LOW_STRIKES.contains(&slot) { 0.0 } else { lo };
        let in_reach = |t: usize| (lo..=hi).contains(&self.blow_dist(a, t));
        let Some(st) = p.strikes.get(slot).filter(|s| s.kind != 0) else {
            return if in_reach(engaged) { vec![(engaged, 0)] } else { Vec::new() };
        };
        let me = self.foot3(a);
        let others = self.actions.heroes.keys().chain(self.actions.npcs.keys()).copied();
        if st.kind == 2 {
            let f = dir_vector(dir);
            let n = f.0.hypot(f.1);
            let f = (f.0 / n, f.1 / n);
            let half = f32::from(st.extra[2] / 2);
            return others
                .filter(|&t| {
                    let q = self.foot3(t);
                    let v = (q.0 - me.0, q.1 - me.1);
                    (lo..=hi).contains(&(v.0 * f.0 + v.1 * f.1))
                        && (v.0 * f.1 - v.1 * f.0).abs().trunc() <= half
                        && (q.2 - me.2).abs().trunc() <= THRUST_HEIGHT
                        && self.sweepable(a, t)
                })
                .map(|t| (t, 0))
                .collect();
        }
        let Some(sweep) = Sweep::of(st) else { return Vec::new() };
        let mut hit: Vec<(usize, u32)> = others
            .filter(|&t| t != a && in_reach(t))
            .filter_map(|t| {
                let q = self.foot3(t);
                let angle = (q.0 - me.0).atan2(me.1 - q.1).to_degrees(); // `0x5fcc50(1.0)`: not corrected
                let s = (angle / SECTOR).round().rem_euclid(16.0) as u8;
                sweep.reaches(dir, s).map(|n| (t, n))
            })
            .filter(|&(t, _)| self.sweepable(a, t))
            .collect();
        hit.sort_by_key(|v| v.1);
        hit
    }

    /// Strike `slot` of `a` would also hit somebody on his own side, or a bystander if `a` is a hero.
    pub(crate) fn strike_hits_friend(&self, a: usize, slot: usize, engaged: usize, dir: u8) -> bool {
        let spared = |t: usize| {
            if self.sheriff_side(a) { self.sheriff_side(t) } else { !self.is_hostile_npc(t) }
        };
        self.strike_victims(a, slot, engaged, dir).iter().any(|&(t, _)| t != engaged && spared(t))
    }

    /// The key frame of strike `slot`: a plain blow or a thrust hits now, a sweep as the blade comes round.
    pub(super) fn strike(&mut self, a: usize, t: usize, slot: usize) {
        let Some(ap) = self.sword_of(a).cloned() else {
            return;
        };
        let (now, dir) = (self.actions.now, self.dir_of(a));
        self.actions.swings.retain(|s| s.by != a);
        let mut pending = Vec::new();
        // [eng] Without a key frame the blow comes at the end of the anim: whom the first step reaches is hit at once.
        let swinging = self.swinging(a, slot);
        for (v, delay) in self.strike_victims(a, slot, t, dir) {
            if delay > u32::from(!swinging) {
                pending.push((v, now + u64::from(delay)));
            } else if !self.is_down(v) && !self.sprites[v].hidden {
                self.land_strike(a, v, slot, &ap);
            }
        }
        let swung = ap.strikes.get(slot);
        let spin = swung.filter(|s| matches!(s.kind, 3 | 4)).and_then(Sweep::of);
        if !swinging || (pending.is_empty() && spin.is_none()) {
            return;
        }
        if let Some(s) = &spin {
            self.hold_strike(a, u64::from(s.ticks - 1));
        }
        let spin = spin.map(|s| (dir, s.step as i32, s.ahead as i32));
        self.actions.swings.push(Swing { by: a, slot, start: now, pending, spin });
    }

    /// `a` still plays the anim of strike `slot`.
    fn swinging(&self, a: usize, slot: usize) -> bool {
        !self.is_down(a)
            && (self.actions.heroes.get(&a).and_then(|h| h.running)
                .is_some_and(|r| r.fired && r.key.is_some() && matches!(r.effect, Effect::Sword(_, s) if s == slot))
                || self.actions.npcs.get(&a).and_then(|n| n.running).is_some_and(|r| {
                    r.fired && r.key.is_some() && matches!(r.effect, NpcEffect::Strike { slot: s, .. } if s == slot)
                }))
    }

    /// The strike anim of `a` ends `ticks` later: the key frame stays up while he turns (`0x481050`) [bin].
    fn hold_strike(&mut self, a: usize, ticks: u64) {
        if let Some(r) = self.actions.heroes.get_mut(&a).and_then(|h| h.running.as_mut()) {
            r.start += ticks;
        }
        if let Some(r) = self.actions.npcs.get_mut(&a).and_then(|n| n.running.as_mut()) {
            r.start += ticks;
        }
    }

    pub(super) fn step_swings(&mut self) {
        let now = self.actions.now;
        let mut left = Vec::new();
        for mut w in std::mem::take(&mut self.actions.swings) {
            let Some(ap) = self.sword_of(w.by).cloned().filter(|_| self.swinging(w.by, w.slot)) else { continue };
            if let Some((from, step, end)) = w.spin {
                let turned = |n: u64| {
                    let a = step * n as i32;
                    if a.abs() < end.abs() { a } else { end }
                };
                let n = now - w.start;
                if n > 0 {
                    self.turn_blade(w.by, sector(from, turned(n) as f32), turned(n) != end);
                    if turned(n) == end {
                        w.spin = None;
                    }
                }
            }
            for &(v, _) in w.pending.iter().filter(|p| p.1 <= now) {
                if !self.is_down(v) && !self.sprites[v].hidden {
                    self.land_strike(w.by, v, w.slot, &ap);
                }
            }
            w.pending.retain(|p| p.1 > now);
            if w.spin.is_some() || !w.pending.is_empty() {
                left.push(w);
            }
        }
        self.actions.swings.append(&mut left);
    }

    fn turn_blade(&mut self, i: usize, dir: u8, hold: bool) {
        self.face_dir(i, dir);
        if let Some(n) = self.actions.npcs.get_mut(&i) {
            n.dir = dir;
        }
        let s = &mut self.sprites[i];
        if hold {
            s.anim_start += 1;
            if let Some(m) = s.motion.as_deref_mut() {
                m.anim_start += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strike(kind: i32, side: i32, arc: u16, ahead: u16, step: u16) -> Sweep {
        Sweep::of(&sword::Strike { kind, side, arc, extra: [ahead, step, 0, 0, 0], ..Default::default() }).unwrap()
    }

    #[test]
    fn blades_travel_their_arcs() {
        let order = |s: &Sweep| (0..16).map(|k| s.reaches(4, k)).collect::<Vec<_>>();
        // A slash 45° back and 45° on: both ways round, in steps of 22°.
        let left = order(&strike(1, 0, 45, 45, 22));
        assert_eq!(left[2..=6], [Some(1), Some(1), Some(1), Some(1), Some(2)]);
        assert!(left[7..].iter().chain(&left[..2]).all(Option::is_none));
        let right = order(&strike(1, 1, 45, 45, 22));
        assert_eq!((right[6], right[4], right[1]), (Some(1), Some(1), None));
        assert!(right[2].is_some());
        // Half a turn from 45° behind the facing, and the full circle.
        let half = order(&strike(3, 0, 45, 0, 45));
        assert_eq!((half[2], half[10], half[11], half[1]), (Some(1), Some(3), None, None));
        // Eight steps of 45° leave out the sector just before the start: the range wraps onto itself.
        let full = order(&strike(4, 0, 45, 0, 45));
        assert_eq!((0..16).filter(|&k| full[k].is_none()).collect::<Vec<_>>(), [1]);
        // The short sweeps stop after one step.
        let short = order(&strike(6, 0, 45, 0, 45));
        assert_eq!(short.iter().filter(|s| s.is_some()).count(), 5);
    }
}
