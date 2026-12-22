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
/// Ordinary soldiers in a house that make it worth an officer's run (`0x449bae`) [bin].
const HOUSE_GUARDS: usize = 3;
/// Tries for a free place in front of the house (`0x41b5c0`) [bin].
const PLACE_TRIES: usize = 10;

/// One scheduled emergence (0x41ba2e, 0x41bcb4). Keys and opponents are sprite indices.
#[derive(Debug, Clone)]
pub struct Exit {
    pub door: usize,
    pub at: u64,
    pub place: Vec2,
    pub opponent: Option<usize>,
}

pub(super) struct Formation {
    pub officer: Vec2,
    pub dir: u8,
    pub places: Vec<Vec2>,
}

fn gap(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Building node character `s` is in, unless it is in a doorway (order 0x13).
fn house_of(scene: &Scene, s: usize) -> Option<usize> {
    let m = scene.sprites[s].motion.as_deref()?;
    (m.climb.inside && m.climb.transit.is_none()).then_some(m.area?)
}

impl Ai {
    /// Starts the mission indoors (`0x4145ae..0x4145bb`) [bin]: he stays there until something alerts him.
    pub fn stay_home(&mut self, sprite: usize) {
        if let Some(i) = self.npc_of(sprite) {
            let n = &mut self.npcs[i];
            (n.main, n.sub, n.until, n.goal) = (DEFAULT, HOME_SWEET_HOME, u64::MAX, None);
        }
    }

    /// The end of `UnlockAI` (`0x418bc0`): event 0x15 sends him back to his route or post (`0x424ca4`) [bin], here
    /// for people indoors, who come out by the door; outdoors the engine lets them carry on [eng].
    pub fn unlocked_indoors(&mut self, scene: &mut Scene, sprite: usize) {
        let Some(i) = self.npc_of(sprite) else { return };
        if self.npcs[i].main == DEFAULT && house_of(scene, sprite).is_some() && !scene.npc_disabled(sprite) {
            self.resume(scene, i);
        }
    }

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

    /// `FUN_00449af0` [bin]: officer `i` runs to the house door with the least way per ordinary soldier inside, three at
    /// least; 1000 px more for one on another layer.
    pub(super) fn run_for_house_guards(&mut self, scene: &mut Scene, i: usize) -> bool {
        let Some(nav) = scene.nav.as_ref() else { return false };
        let si = self.npcs[i].sprite;
        let (me, layer) = (self.pos(scene, i), scene.sprites[si].motion.as_deref().map(|m| m.layer));
        let user = door_user(&scene.actions, self, si);
        let guards = |house: usize| {
            (0..self.npcs.len())
                .filter(|&j| j != i && self.npcs[j].role == Role::Guard && self.same_side(scene, i, j))
                .filter(|&j| self.rank(scene, j) == 0 && self.able_indoors(scene, j) && house_of(scene, self.npcs[j].sprite) == Some(house))
                .count()
        };
        let best = nav.links.iter().enumerate()
            .filter(|&(k, l)| l.kind == LinkKind::BuildingDoor && nav.is_link_open(k, user))
            .filter_map(|(_, l)| {
                let (n, outside) = (guards(l.b.area), nav.areas[l.a.area].layer);
                let way = gap(me, l.a.pos) + if Some(outside) == layer { 0.0 } else { 1000.0 };
                (n >= HOUSE_GUARDS).then(|| (way / n as f32, l.b.pos, l.b.area, outside))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, at, house, outside)) = best else { return false };
        if !self.go_into(scene, i, at, Some(outside), Some(house), true) {
            return false;
        }
        self.set(i, FLEEING, RUN_TO_ALERT_SOLDIERS, u64::MAX);
        true
    }

    /// `(6, 0xe5)` at its end (`0x42bde6..0x42be46`) [bin]: he calls the men and leads them out; if none is free he hides
    /// there.
    pub(super) fn alert_the_house(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let (at, si) = (self.npcs[i].last_seen, self.npcs[i].sprite);
        if house_of(scene, si).is_none() {
            self.flee_from(scene, i, Some(at), flee::RUNS, tick); // pushed off his way
        } else if !self.officer_call_group(scene, i, at, 0, None, tick) {
            self.hide(scene, i, tick);
        }
    }

    /// 0x43ba21..0x43bc3c: try all 16 headings at the door, then at 30 px intervals
    /// outwards. The engine does not keep the door he came by (+0x1d0): the nearest open soldier
    /// exit [eng].
    pub(super) fn house_formation(&self, scene: &Scene, i: usize, count: usize) -> Option<Formation> {
        let house = house_of(scene, self.npcs[i].sprite)?;
        let nav = scene.nav.as_ref()?;
        let me = self.pos(scene, i);
        let (_, door) = nav.links.iter().enumerate()
            .filter(|(k, l)| l.kind == LinkKind::BuildingDoor && l.b.area == house && l.start_ok[1]
                && nav.is_link_open(*k, crate::nav::DoorUser::Soldier))
            .min_by(|(_, a), (_, b)| gap(a.b.pos, me).total_cmp(&gap(b.b.pos, me)))?;
        let through = door.door.unwrap_or(door.b.pos);
        let out = dir_from_vector(door.a.pos.0 - through.0, door.a.pos.1 - through.1);
        let area = &nav.areas[door.a.area];
        // 0x44401d..0x4440bc: avoid a lone soldier in the last row.
        let mut width = 3;
        while count > 1 && count % width == 1 {
            width += 1;
        }
        let mut officer = door.a.pos;
        for _ in 0..PLACE_TRIES {
            let step = dir_offset(out, 30.0);
            let next = (officer.0 + step.0, officer.1 + step.1);
            if !area.segment_free(door.a.pos, next, nav.half) {
                break;
            }
            for k in 0..16 {
                let dir = (out + k) & 15;
                let mut places = Vec::with_capacity(count);
                for n in 0..count {
                    let col = n % width;
                    let side = if col % 2 == 0 { -(col as f32) / 2.0 } else { (col + 1) as f32 / 2.0 };
                    let f = dir_offset(dir, 50.0 + 30.0 * (n / width) as f32);
                    let r = dir_offset(dir + 4, side * 50.0);
                    let p = (officer.0 + f.0 + r.0, officer.1 + f.1 + r.1);
                    if !area.segment_free(officer, p, nav.half) {
                        break;
                    }
                    places.push(p);
                }
                if places.len() == count {
                    return Some(Formation { officer: next, dir, places });
                }
            }
            officer = next;
        }
        None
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
                    && !self.house_exits.contains_key(&h)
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
    /// (`0x41b423`) [bin]. Smaller party first (heroes on ties), then the other from
    /// (smaller count + 2) × 10 ticks (0x41b42c, 0x41b7b2, 0x41ba5f, 0x41bc85..0x41bcc3).
    fn leave_house_fighting(&mut self, scene: &mut Scene, i: usize, house: usize, heroes: &[usize], tick: u64) -> bool {
        let me = self.pos(scene, i);
        let Some(nav) = scene.nav.as_ref() else { return false };
        let Some(door) = exit_door(nav, house, me) else { return false };
        let l = nav.links[door].clone();
        let inside = |n: &Npc, role: Role| {
            n.role == role && !n.locked && !self.house_exits.contains_key(&n.sprite)
                && house_of(scene, n.sprite) == Some(house) && !scene.npc_disabled(n.sprite)
        };
        let guards: Vec<usize> = (0..self.npcs.len()).filter(|&j| inside(&self.npcs[j], Role::Guard)).collect();
        if guards.is_empty() {
            return false;
        }
        let civilians: Vec<usize> = (0..self.npcs.len()).filter(|&j| inside(&self.npcs[j], Role::Civilian)).collect();
        let out = dir_from_vector(l.a.pos.0 - l.b.pos.0, l.a.pos.1 - l.b.pos.1);
        let half = nav.half;
        let mut places = Vec::new();
        for _ in 0..heroes.len().max(guards.len()) {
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
        for j in civilians {
            self.flee_from(scene, j, None, flee::RUNS, tick);
        }
        let guards: Vec<_> = guards.into_iter().map(|j| {
            self.halt(scene, j);
            self.release_seek_sprite(self.npcs[j].sprite);
            self.npcs[j].meter = 0.0;
            self.npcs[j].sprite
        }).collect();
        let (first, second) = if heroes.len() <= guards.len() {
            (heroes, guards.as_slice())
        } else {
            (guards.as_slice(), heroes)
        };
        for (k, &s) in first.iter().enumerate() {
            self.house_exits.insert(s, Exit { door, at: tick + 10 * (k as u64 + 1), place: places[k], opponent: None });
        }
        for (k, &s) in second.iter().enumerate() {
            let j = if k < first.len() { k } else { self.next_rand() as usize % first.len() };
            let at = tick + 10 * (first.len() + k + 2) as u64;
            self.house_exits.insert(s, Exit { door, at, place: places[k], opponent: Some(first[j]) });
        }
        true
    }

    pub(super) fn step_house_exits(&mut self, scene: &mut Scene, tick: u64) {
        if self.house_exits.is_empty() {
            return;
        }
        let due: Vec<_> = self.house_exits.iter().filter(|(_, e)| tick >= e.at).map(|(&s, _)| s).collect();
        for s in due {
            let Exit { door, place, opponent, .. } = self.house_exits.remove(&s).unwrap();
            let Some(nav) = scene.nav.as_ref() else { continue };
            let Some(l) = nav.links.get(door) else { continue };
            if s >= scene.sprites.len() || house_of(scene, s) != Some(l.b.area) || scene.is_down(s)
                || self.is_locked(s) || !l.enabled || !l.door_active || l.door_flags[0] || l.door_flags[1]
            {
                continue;
            }
            let (a, layer) = (l.a, nav.areas[l.a.area].layer);
            let sp = &mut scene.sprites[s];
            let rhs = sp.rhs.clone();
            let obj = &rhs.objects[sp.object];
            let Some(m) = sp.motion.as_deref_mut() else { continue };
            m.stop(obj, obj.anim_table());
            (m.pos, m.area, m.layer) = (a.pos, Some(a.area), layer);
            m.climb.inside = false;
            m.climb.vis_change = None;
            sp.hidden = false;
            sync(sp);
            if let Some(j) = self.npc_of(s) {
                if let Some(h) = opponent.filter(|&h| h < scene.sprites.len() && hero_up(scene, h)) {
                    self.engage(scene, j, h, tick);
                } else {
                    self.resume(scene, j);
                }
            } else {
                scene.order_move_into(&[s], a.area, place, true);
                if let Some(j) = opponent.and_then(|o| self.npc_of(o))
                    && self.able(scene, j) && self.npcs[j].main != ATTACKING
                {
                    self.engage(scene, j, s, tick);
                }
            }
        }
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
