//! Guards inside houses: the last look of a search goes through a house door (flag 0x100, `0x43afc0`), and people who
//! see each other in the same building (`FUN_00489680`) come out and fight (`0x41b220` → `0x41b5c0`) [bin].

use super::*;
use crate::actions::items::dir_offset;
use crate::nav::LinkKind;
use crate::scene::door_user;

/// Reach of the house door from the search spot (`0x43afc0`) [bin].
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
    /// `0x43afc0`: the directed look at `at` becomes one inside the nearest house the lost hero may have entered: its
    /// door opens on that area, within one 16th of the direction `pref`, and lets him in [bin].
    pub(super) fn house_search_step(&self, scene: &Scene, i: usize, at: Vec2, layer: u16, pref: u8) -> Option<SeekStep> {
        let nav = scene.nav.as_ref()?;
        let si = self.npcs[i].sprite;
        let here = scene.sprites[si].motion.as_deref().and_then(|m| m.area);
        let user = door_user(&scene.actions, self, si);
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
                matches!((dir_from_vector(dx, dy) + 16 - (pref & 15)) % 16, 0 | 1 | 15)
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
                scene.sprites[h].kind == SpriteKind::Hero
                    && house_of(scene, h) == Some(house)
                    && !scene.hero_down(h)
                    && !self.invisible.contains(&h)
            })
            .collect();
        let input: f32 = heroes
            .iter()
            .map(|&h| {
                let vis = hero_visibility(&scene.sprites[h].label, self.forest);
                (vis * 2.0 * INDOOR_SCORE / 100.0 * PERCEPTION_MULT).floor()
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
        if n.meter < METER_VIEW && n.main != SEEKING {
            return false;
        }
        n.meter = 0.0;
        if !self.allow(i, Some(heroes[0]), event::VIEW) {
            return false;
        }
        self.leave_house_fighting(scene, i, house, &heroes, tick)
    }

    /// `0x41b5c0`: everybody in the house comes out in front of its door; the guards attack, civilians flee
    /// (`0x41b423`) [bin]. Here all come out at once, in the game pair after pair [eng].
    fn leave_house_fighting(&mut self, scene: &mut Scene, i: usize, house: usize, heroes: &[usize], tick: u64) -> bool {
        let me = self.pos(scene, i);
        let Some(nav) = scene.nav.as_ref() else { return false };
        let Some(door) = exit_door(nav, house, me) else { return false };
        let l = nav.links[door].clone();
        let inside = |n: &Npc, role: Role| {
            n.role == role && !n.locked && house_of(scene, n.sprite) == Some(house) && !scene.npc_disabled(n.sprite)
        };
        let guards: Vec<usize> = (0..self.npcs.len()).filter(|&j| inside(&self.npcs[j], Role::Guard)).collect();
        let civilians: Vec<usize> = (0..self.npcs.len()).filter(|&j| inside(&self.npcs[j], Role::Civilian)).collect();
        let out = dir_from_vector(l.a.pos.0 - l.b.pos.0, l.a.pos.1 - l.b.pos.1);
        let (layer, half) = (nav.areas[l.a.area].layer, nav.half);
        let mut places = Vec::new();
        for _ in heroes {
            let mut place = l.a.pos;
            for _ in 0..PLACE_TRIES {
                let dir = (i32::from(out) + i32::from(self.next_rand() % 7) - 3).rem_euclid(16) as u8;
                let off = dir_offset(dir, 30.0 + f32::from(self.next_rand() & 0x3f));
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
            let table = AnimTable::new(obj);
            let Some(m) = sp.motion.as_deref_mut() else { continue };
            m.stop(obj, &table);
            (m.pos, m.area, m.layer) = (l.a.pos, Some(l.a.area), layer);
            m.climb.inside = false;
            m.climb.vis_change = None;
            sp.hidden = false;
            sync(sp);
        }
        for j in civilians {
            self.flee_from(scene, j, None, flee::RUNS, tick);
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

/// Nearest door of building node `house` open to heroes and soldiers (`+0x8c`, `+0x8d` clear) [bin].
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
