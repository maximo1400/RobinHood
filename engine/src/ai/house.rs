//! Guards inside houses: the search flag 0x100 that sends a searcher through a house door, the sight of
//! people in the same building and what happens when they meet there. Addresses: Game.exe.
//!
//! - Flag 0x100 (`FUN_0043a220` end → `0x43afc0`) **[bin]**: the last stop of a directed search (flag 2)
//!   moves into the nearest house whose type-1 door opens on the spot's own area, lies toward the searched
//!   direction (one 16th either way) within 300 px, lets the guard in (`0x51abe0`) and is not the building
//!   he is in. Only the lost-enemy search carries it (0x102).
//! - Same-building sight (`FUN_00489680`) **[bin]**: 0.5, whatever the target does, for somebody in the
//!   observer's building and not in the middle of a doorway.
//! - EVENT-VIEW while indoors (`FUN_00433060` / `FUN_0042e450` → `0x41b220` → `0x41b5c0`) **[bin]**: both
//!   sides come out by the nearest house door open to heroes and soldiers (`+0x8c`, `+0x8d` clear; none:
//!   nothing happens), spread over `outward + rand % 7 − 3` sixteenths, 30 + `rand & 63` px, up to ten tries
//!   for a free straight line, and the soldiers attack. A civilian on the sheriff's side who meets a hero
//!   indoors runs out ([`super::informer`]).

use super::{Ai, Npc, Role, SEEKING, SeekStep, Vec2, filter};
use crate::nav::{LinkKind, NavMesh};
use crate::scene::Scene;

/// Reach of the house door from the search spot (`0x43afc0`: distance < 300) [bin].
const DOOR_REACH: f32 = 300.0;
/// Sight score of somebody in the same building (`FUN_00489680`) [bin].
const INDOOR_SCORE: f32 = 0.5;
/// Tries for a free place in front of the house (`0x41b5c0`) [bin].
const PLACE_TRIES: usize = 10;

fn gap(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Building node character `s` is in, unless it is in a doorway (order 0x13).
fn house_of(scene: &Scene, s: usize) -> Option<usize> {
    let m = scene.sprites[s].motion.as_deref()?;
    (m.climb.inside && m.climb.transit.is_none()).then_some(m.area?)
}

impl Ai {
    /// Flag 0x100: the directed look at `at` becomes one inside the house the lost hero may have entered.
    pub(super) fn house_search_step(&self, scene: &Scene, i: usize, at: Vec2, layer: u16, pref: u8) -> Option<SeekStep> {
        let nav = scene.nav.as_ref()?;
        let si = self.npcs[i].sprite;
        let here = scene.sprites[si].motion.as_deref().and_then(|m| m.area);
        let user = crate::scene::door_user(&scene.actions, self, si);
        let (area, _) = nav.resolve(at, Some(layer), 48)?;
        let (_, l) = nav
            .links
            .iter()
            .enumerate()
            .filter(|(li, l)| {
                l.kind == LinkKind::BuildingDoor
                    && l.stop == 1
                    && l.start_ok[0]
                    && l.a.area == area
                    && Some(l.b.area) != here
                    && nav.is_link_open(*li, user)
            })
            .filter(|(_, l)| {
                let (dx, dy) = match l.door {
                    Some(door) if gap(door, at) <= gap(door, l.a.pos) + 2.0 => (door.0 - l.a.pos.0, door.1 - l.a.pos.1),
                    _ if gap(l.a.pos, at) <= 1.0 => (l.b.pos.0 - l.a.pos.0, l.b.pos.1 - l.a.pos.1),
                    _ => (l.a.pos.0 - at.0, l.a.pos.1 - at.1),
                };
                let d = crate::anim::dir_from_vector(dx, dy);
                matches!((d + 16 - (pref & 15)) % 16, 0 | 1 | 15)
            })
            .map(|(_, l)| (gap(l.a.pos, at), l))
            .filter(|&(d, _)| d < DOOR_REACH)
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some(SeekStep {
            pos: l.b.pos,
            layer: nav.areas[l.b.area].layer,
            dirs: [pref & 15].into(),
            point: None,
            active: false,
            house: Some(l.b.area),
        })
    }

    /// Sight of a guard indoors: only the heroes in the same building. True when they met and left.
    pub(super) fn perceive_indoors(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        if !self.sheriff_side(scene, i) {
            return false;
        }
        let Some(house) = house_of(scene, self.npcs[i].sprite) else { return false };
        let heroes: Vec<usize> = (0..scene.sprites.len())
            .filter(|&h| {
                scene.sprites[h].kind == crate::scene::SpriteKind::Hero
                    && house_of(scene, h) == Some(house)
                    && !scene.hero_down(h)
                    && !self.invisible.contains(&h)
            })
            .collect();
        let input: f32 = heroes
            .iter()
            .map(|&h| {
                let vis = super::hero_visibility(&scene.sprites[h].label, self.forest);
                (vis * 2.0 * INDOOR_SCORE / 100.0 * super::PERCEPTION_MULT).floor()
            })
            .sum();
        if self.npcs[i].role == Role::Civilian {
            let before = self.npcs[i].sub;
            self.informer_sight(scene, i, &heroes, input, tick);
            return self.npcs[i].sub != before;
        }
        if input <= 0.0 {
            return false;
        }
        let n = &mut self.npcs[i];
        n.meter += input;
        if n.meter < super::METER_VIEW && n.main != SEEKING {
            return false;
        }
        n.meter = 0.0;
        if !self.allow(i, Some(heroes[0]), filter::event::VIEW) {
            return false;
        }
        self.leave_house_fighting(scene, i, house, &heroes, tick)
    }

    /// `0x41b5c0`: everybody in the house comes out in front of its door; the guards attack. The original
    /// lets pair after pair out, 10 ticks apart; here all come out at once, the heroes run to their places
    /// and each guard starts from the doorstep **[eng]**. Civilians inside flee, they do not know from where
    /// (`0x41b423`: 8 runs, no enemy) [bin].
    fn leave_house_fighting(&mut self, scene: &mut Scene, i: usize, house: usize, heroes: &[usize], tick: u64) -> bool {
        let me = self.pos(scene, i);
        let Some(nav) = scene.nav.as_ref() else { return false };
        let Some(door) = exit_door(nav, house, me) else { return false };
        let l = nav.links[door].clone();
        let guards: Vec<usize> = (0..self.npcs.len())
            .filter(|&j| {
                let n: &Npc = &self.npcs[j];
                n.role == Role::Guard && !n.locked && house_of(scene, n.sprite) == Some(house) && !scene.npc_disabled(n.sprite)
            })
            .collect();
        let out = crate::anim::dir_from_vector(l.a.pos.0 - l.b.pos.0, l.a.pos.1 - l.b.pos.1);
        let (layer, half) = (nav.areas[l.a.area].layer, nav.half);
        let mut places = Vec::new();
        for _ in heroes {
            let mut place = l.a.pos;
            for _ in 0..PLACE_TRIES {
                let dir = (i32::from(out) + i32::from(self.next_rand() % 7) - 3).rem_euclid(16) as u8;
                let off = crate::actions::items::dir_offset(dir, 30.0 + f32::from(self.next_rand() & 0x3f));
                let p = (l.a.pos.0 + off.0, l.a.pos.1 + off.1);
                let area = &scene.nav.as_ref().unwrap().areas[l.a.area];
                if area.point_free(p, half) && area.segment_free(l.a.pos, p, half) {
                    place = p;
                    break;
                }
            }
            places.push(place);
        }
        for s in heroes.iter().copied().chain(guards.iter().map(|&j| self.npcs[j].sprite)) {
            let sp = &mut scene.sprites[s];
            let rhs = sp.rhs.clone();
            let obj = &rhs.objects[sp.object];
            let table = crate::anim::AnimTable::new(obj);
            let Some(m) = sp.motion.as_deref_mut() else { continue };
            m.stop(obj, &table);
            (m.pos, m.area, m.layer) = (l.a.pos, Some(l.a.area), layer);
            m.climb.inside = false;
            m.climb.vis_change = None;
            sp.hidden = false;
            super::sync(sp);
        }
        for j in 0..self.npcs.len() {
            let n = &self.npcs[j];
            if n.role == Role::Civilian && !n.locked && house_of(scene, n.sprite) == Some(house) && !scene.npc_disabled(n.sprite) {
                self.flee_from(scene, j, None, super::flee::RUNS, tick);
            }
        }
        for (&h, &p) in heroes.iter().zip(&places) {
            scene.order_move_into(&[h], l.a.area, p, true);
        }
        for (k, &j) in guards.iter().enumerate() {
            self.release_seek_sprite(self.npcs[j].sprite);
            self.npcs[j].meter = 0.0;
            self.engage(scene, j, heroes[k % heroes.len()], tick);
        }
        true
    }
}

/// Nearest house door of building node `house` open to heroes and soldiers (`+0x8c`, `+0x8d` clear).
fn exit_door(nav: &NavMesh, house: usize, from: Vec2) -> Option<usize> {
    nav.links
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            l.kind == LinkKind::BuildingDoor
                && l.b.area == house
                && l.enabled
                && l.door_active
                && l.start_ok[1]
                && !l.door_flags[0]
                && !l.door_flags[1]
        })
        .min_by(|a, b| gap(a.1.b.pos, from).total_cmp(&gap(b.1.b.pos, from)))
        .map(|(li, _)| li)
}
