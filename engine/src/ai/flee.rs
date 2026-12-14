//! Running away: into a house, or in short panic runs, then hiding. Civilians mostly; soldiers without
//! arrows and script `SetAIState(npc, 5)` use the same code. Addresses: Game.exe.
//!
//! - Start `FUN_004132d0(runs, known, music)` **[bin]**: the nearest house door he may use
//!   (`FUN_00417ed0`), first one on the side away from the enemy, else any; then he forgets where the enemy
//!   was (`+0xfd` = 0). He runs inside, `(6, 0xdd) RUN-TO-DOOR`. Civilians and calling soldiers pass 8 runs,
//!   the script 7 and no enemy.
//! - No door, or no way to it: `(6, 0xe0) PANIC`, `runs + 1` runs (`0x411502..0x4118d1`). Each goes
//!   50..169 px straight away from the enemy, up to 2/16 to either side; after a run that was blocked he turns 4/16
//!   aside (which side depends on him) and up to 3/16 around that. Enemy unknown: any direction.
//! - The straight line must be free (path flag 0x10). Else he runs to the nearest search spot
//!   (`FUN_004137a0`: +1000 px on another area, +5000 toward the enemy).
//! - In the house or after the last run: `(6, 0xde) HIDING` for 500..999 ticks (`0x4114ba`), facing the
//!   enemy, then back to duty; from a house he comes out again by himself.
//! - An enemy coming into sight (EVENT-VIEW, civilian `0x40d244`, soldier `0x42e4f7`) starts it anew: always
//!   while hiding, else up to 7 times for a civilian and 20 for a soldier. For a civilian on the heroes' side the
//!   "enemy" is a hero with melee opponents; one just walking by does not matter. One on the sheriff's side
//!   ([`super::informer`]) runs from every hero. While he runs in panic and no
//!   door is left he starts over only when the enemy is in front of him, else he just gets his runs back.
//!
//! Saves: the counters live in [`Npc::lost`], unused outside a chase ([`Panic`]).

use super::{Ai, FLEEING, Npc, Role, Vec2, dist, sub};
use crate::anim::dir_from_vector;
use crate::scene::{Scene, SpriteKind};

/// Runs of a civilian or a soldier without arrows (`FUN_00413240(8, 2)`), and of the script (`0x416a3b`) [bin].
pub(super) const RUNS: u32 = 8;
pub(super) const SCRIPT_RUNS: u32 = 7;
/// Hiding lasts this + `rand % HIDE_TICKS` ticks (`0x4114c0`) [bin].
const HIDE_TICKS: u64 = 500;
/// Length of a panic run: 50 + `rand % 120` px (`0x411682`) [bin].
const RUN_MIN: u16 = 50;
const RUN_SPAN: u16 = 120;
/// Costs of `FUN_00417ed0` (doors) and `FUN_004137a0` (search spots) [bin].
const DOOR_OTHER_AREA: f32 = 500.0;
const DOOR_OTHER_LAYER: f32 = 300.0;
const SPOT_OTHER_AREA: f32 = 1000.0;
const SPOT_TOWARD: f32 = 5000.0;
/// Times an enemy in sight starts the flight anew (`0x40d244`: `< 7`, `0x42e519`: `< 0x14`) [bin].
const SCARES_CIVILIAN: u32 = 7;
const SCARES_SOLDIER: u32 = 20;

/// Counters of a man in main state FLEEING, packed into [`Npc::lost`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Panic {
    /// Runs left (`+0xfc`).
    pub runs: u32,
    /// He knows where the enemy is, at `last_seen` (`+0xfd`).
    pub known: bool,
    /// The last run was not blocked (`+0xf0`).
    pub clear: bool,
    /// The enemy was in sight at the last tick (a sighting counts once).
    pub seen: bool,
    /// Times he was frightened anew (`+0x16`; soldiers `+0x2a4`).
    pub scares: u32,
}

impl Panic {
    pub fn of(n: &Npc) -> Panic {
        let v = n.lost;
        Panic { runs: v & 15, known: v & 16 != 0, clear: v & 32 != 0, seen: v & 64 != 0, scares: v >> 8 & 0xff }
    }

    pub fn store(self, n: &mut Npc) {
        n.lost = self.runs & 15
            | u32::from(self.known) << 4
            | u32::from(self.clear) << 5
            | u32::from(self.seen) << 6
            | (self.scares & 0xff) << 8;
    }
}

/// A house door somebody may use: the place in front of it and the one inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HouseDoor {
    pub outside: Vec2,
    pub layer: u16,
    pub inside: Vec2,
    /// Building interior node.
    pub house: usize,
}

fn can_fight(scene: &Scene, i: usize) -> bool {
    scene.sprites.get(i).is_some_and(|s| !s.hidden) && !scene.is_down(i) && scene.net_of(i).is_none()
}

impl Ai {
    /// Opponent list `+0x264` / `+0x268` of hero `h` not empty. `FUN_0047c600` puts both men on each other's
    /// list when one has come up to the other sword in hand, whoever began; fists and the way there do not
    /// count [bin]. Pairs stay in [`Ai::fights`] until the two are apart ([`Ai::update_fights`]).
    pub(super) fn has_opponents(&self, scene: &Scene, h: usize) -> bool {
        // Hidden and downed NPCs can keep their last AI state indefinitely.
        let active = |g| can_fight(scene, g);
        can_fight(scene, h)
            && (scene.hero_sword_opponent(h).is_some_and(active)
                || self.npcs.iter().any(|n| n.sub == sub::SWORDFIGHT && n.target == Some(h) && active(n.sprite))
                || self.fights.iter().any(|&(x, g)| x == h && active(g)))
    }

    /// Keeps the opponent lists. A pair begins when a soldier is in the sword fight state against the hero, or
    /// the hero strikes at somebody in front of him **[eng]**. It ends when one of them is down (`0x47ca50`),
    /// or when they are further apart than the reach (sword record `+0x06`) of both (`FUN_0047cb00`) [bin].
    pub(super) fn update_fights(&mut self, scene: &Scene) {
        let heroes = (0..scene.sprites.len()).filter(|&i| scene.sprites[i].kind == SpriteKind::Hero);
        self.fights.extend(heroes.filter_map(|h| Some((h, scene.hero_sword_opponent(h)?))));
        self.fights.extend(self.npcs.iter().filter(|n| n.sub == sub::SWORDFIGHT).filter_map(|n| Some((n.target?, n.sprite))));
        let reach = |i: usize| scene.sword_of(i).map_or(0.0, |p| f32::from(p.dist[3]));
        self.fights.retain(|&(h, g)| {
            can_fight(scene, h) && can_fight(scene, g) && dist(scene.feet_of(h), scene.feet_of(g)) <= reach(h).max(reach(g))
        });
    }

    /// `FUN_00417ed0`: nearest house door open to NPC `i` that does not lead to the building he is in;
    /// with `away`, only doors on the side away from that point; with `stocked`, only houses with an arrow
    /// reserve. Nobody on the sheriff's side enters a house with a hero in it. Distance +500 px on another area, +300 on
    /// another layer; whether there is a way is not checked [bin].
    pub(super) fn house_door(&self, scene: &Scene, i: usize, away: Option<Vec2>, stocked: bool) -> Option<HouseDoor> {
        let nav = scene.nav.as_ref()?;
        let si = self.npcs[i].sprite;
        let me = self.pos(scene, i);
        let (area, layer, here) = scene.sprites[si].motion.as_deref().map_or((None, 0, None), |m| {
            (m.area, m.layer, m.climb.inside.then_some(m.area).flatten())
        });
        let user = crate::scene::door_user(&scene.actions, self, si);
        let enemy = self.sheriff_side(scene, i);
        let (mut door, mut building) = (0, 0);
        let mut best: Option<(f32, HouseDoor)> = None;
        for x in &scene.level.buildings {
            let usable = x.is_building && (!stocked || self.reserves.contains(&building));
            building += usize::from(x.is_building);
            for di in door..door + x.doors.len() {
                let Some(link) = nav.door_links.get(di).copied().flatten().filter(|_| usable) else { continue };
                let l = &nav.links[link];
                let house = l.b.area;
                if here == Some(house) || !nav.is_link_open(link, user) {
                    continue;
                }
                if away.is_some_and(|e| toward(me, l.a.pos, e) >= 0.0) {
                    continue;
                }
                let hero_inside = |(h, sp): (usize, &crate::scene::Sprite)| {
                    sp.kind == SpriteKind::Hero
                        && !scene.hero_down(h)
                        && sp.motion.as_deref().is_some_and(|m| m.climb.inside && m.area == Some(house))
                };
                if enemy && scene.sprites.iter().enumerate().any(hero_inside) {
                    continue;
                }
                let door_layer = nav.areas[l.a.area].layer;
                let d = dist(me, l.a.pos)
                    + if area == Some(l.a.area) { 0.0 } else { DOOR_OTHER_AREA }
                    + if door_layer == layer { 0.0 } else { DOOR_OTHER_LAYER };
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, HouseDoor { outside: l.a.pos, layer: door_layer, inside: l.b.pos, house }));
                }
            }
            door += x.doors.len();
        }
        best.map(|b| b.1)
    }

    /// Run away from `enemy` (`FUN_004132d0`), or just away (`None`).
    pub(super) fn flee_from(&mut self, scene: &mut Scene, i: usize, enemy: Option<Vec2>, runs: u32, tick: u64) {
        let si = self.npcs[i].sprite;
        let old = self.npcs[i].sub;
        let running = matches!(old, sub::FLEEING_PANIC | sub::RUN_TO_DOOR);
        let mut p = if self.npcs[i].main == FLEEING && (running || old == sub::HIDING) {
            Panic::of(&self.npcs[i])
        } else {
            Panic::default()
        };
        p.known = enemy.is_some();
        if let Some(e) = enemy {
            self.npcs[i].last_seen = e;
        }
        self.release_seek_sprite(si);
        let n = &mut self.npcs[i];
        (n.target, n.tracking, n.head, n.body) = (None, false, 0.0, None);
        let mut door = self.house_door(scene, i, enemy, false);
        if door.is_none() && p.known {
            door = self.house_door(scene, i, None, false);
            p.known = false;
        }
        if let Some(d) = door {
            let start = p;
            p.runs = 0;
            p.store(&mut self.npcs[i]);
            if self.run_into(scene, i, d, tick) {
                return;
            }
            // No way to the nearest door away from the enemy: the nearest of all, once (`0x413431`).
            if start.known
                && let Some(d) = self.house_door(scene, i, None, false)
            {
                p.known = false;
                p.store(&mut self.npcs[i]);
                if self.run_into(scene, i, d, tick) {
                    return;
                }
            }
        }
        let facing = scene.sprites[si].motion.as_deref().map_or(0, |m| m.dir);
        let ahead = enemy.is_some_and(|e| {
            let f = crate::actions::items::dir_offset(facing, 100.0);
            let me = self.pos(scene, i);
            toward(me, (me.0 + f.0, me.1 + f.1), e) > 0.0
        });
        if running && !ahead {
            p.runs = p.runs.max(runs);
            p.store(&mut self.npcs[i]);
            if old == sub::FLEEING_PANIC {
                return; // he runs on
            }
        }
        p.runs = runs + 1;
        self.set(i, FLEEING, sub::FLEEING_PANIC, u64::MAX);
        p.store(&mut self.npcs[i]);
        self.panic_run(scene, i, tick);
    }

    fn run_into(&mut self, scene: &mut Scene, i: usize, d: HouseDoor, tick: u64) -> bool {
        if !self.go_into(scene, i, d.inside, Some(d.layer), Some(d.house), true) {
            return false;
        }
        self.set(i, FLEEING, sub::RUN_TO_DOOR, u64::MAX);
        if !self.moving(scene, i) {
            self.hide(scene, i, tick);
        }
        true
    }

    /// End of a panic run: the next one, or hiding (`0x411502`, events REACHPOINT 3 and 4).
    fn panic_run(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        loop {
            let mut p = Panic::of(&self.npcs[i]);
            if p.runs == 0 {
                p.scares = 0; // `0x40d05f`, `0x40c7dd`
                p.store(&mut self.npcs[i]);
                self.hide(scene, i, tick);
                return;
            }
            p.runs -= 1;
            let (me, enemy) = (self.pos(scene, i), self.npcs[i].last_seen);
            let roll = i32::from(self.next_rand());
            let dir = if !p.known {
                roll & 15
            } else {
                let away = i32::from(dir_from_vector(me.0 - enemy.0, me.1 - enemy.1));
                if p.clear {
                    away + roll % 5 - 2
                } else {
                    away + if si & 1 != 0 { 4 } else { -4 } + roll % 7 - 3
                }
            };
            let len = f32::from(RUN_MIN + self.next_rand() % RUN_SPAN);
            let off = crate::actions::items::dir_offset(dir.rem_euclid(16) as u8, len);
            let to = (me.0 + off.0, me.1 + off.1);
            p.clear = true;
            p.store(&mut self.npcs[i]);
            let (area, layer) = scene.sprites[si].motion.as_deref().map_or((None, 0), |m| (m.area, m.layer));
            let free = scene.nav.as_ref().zip(area).is_some_and(|(nav, a)| {
                let a = &nav.areas[a];
                !a.interior && a.point_free(to, nav.half) && a.segment_free(me, to, nav.half)
            });
            if free && self.go_to(scene, i, to, Some(layer), true) && self.moving(scene, i) {
                return;
            }
            // The way is blocked (event 4).
            p.clear = false;
            p.store(&mut self.npcs[i]);
            if p.runs == 0 {
                continue;
            }
            if let Some((at, layer)) = self.escape_spot(scene, me, area, p.known.then_some(enemy))
                && self.go_to(scene, i, at, Some(layer), true)
            {
                if self.moving(scene, i) {
                    return;
                }
            } else {
                p.runs -= 1;
                p.store(&mut self.npcs[i]);
            }
        }
    }

    /// `FUN_004137a0`: the nearest search spot, those toward the enemy last [bin].
    fn escape_spot(&self, scene: &Scene, me: Vec2, area: Option<usize>, enemy: Option<Vec2>) -> Option<(Vec2, u16)> {
        let nav = scene.nav.as_ref()?;
        self.seek_points
            .iter()
            .map(|s| {
                let there = nav.area_of(s.pos, i32::from(s.area), s.layer);
                let d = dist(me, s.pos)
                    + if area.is_some() && there == area { 0.0 } else { SPOT_OTHER_AREA }
                    + if enemy.is_some_and(|e| toward(me, s.pos, e) > 0.0) { SPOT_TOWARD } else { 0.0 };
                (d, (s.pos, s.layer))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    }

    /// `(6, 0xde)` HIDING, turned to the enemy, or anywhere when he is unknown.
    fn hide(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.halt(scene, i);
        if Panic::of(&self.npcs[i]).known {
            let at = self.npcs[i].last_seen;
            self.face_point(scene, i, at);
        } else {
            let dir = (self.next_rand() & 15) as u8;
            self.face(scene, i, dir);
        }
        let wait = HIDE_TICKS + u64::from(self.next_rand()) % HIDE_TICKS;
        self.set(i, FLEEING, sub::HIDING, tick + wait);
    }

    /// The flight substates in `behave`; true when handled.
    pub(super) fn behave_flee(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let arrived = !self.moving(scene, i);
        match self.npcs[i].sub {
            sub::RUN_TO_DOOR if arrived => {
                let inside = scene.sprites[self.npcs[i].sprite].motion.as_deref().is_some_and(|m| m.climb.inside);
                if inside {
                    self.hide(scene, i, tick);
                } else {
                    // Pushed off his way, or the door was shut in front of him.
                    let enemy = Panic::of(&self.npcs[i]).known.then_some(self.npcs[i].last_seen);
                    Panic { runs: RUNS + 1, known: enemy.is_some(), ..Panic::of(&self.npcs[i]) }.store(&mut self.npcs[i]);
                    self.set(i, FLEEING, sub::FLEEING_PANIC, u64::MAX);
                    self.panic_run(scene, i, tick);
                }
            }
            sub::FLEEING_PANIC if arrived => self.panic_run(scene, i, tick),
            sub::HIDING if tick >= self.npcs[i].until => {
                self.npcs[i].lost = 0;
                self.npcs[i].body = None;
                self.resume(scene, i);
            }
            sub::RUN_TO_DOOR | sub::FLEEING_PANIC | sub::HIDING => {}
            _ => return false,
        }
        true
    }

    /// EVENT-VIEW of a fleeing man: `enemy` in sight at this tick, or nobody.
    pub(super) fn sight_in_flight(&mut self, scene: &mut Scene, i: usize, enemy: Option<Vec2>, tick: u64) {
        let s = self.npcs[i].sub;
        if !matches!(s, sub::RUN_TO_DOOR | sub::FLEEING_PANIC | sub::HIDING) {
            return;
        }
        let mut p = Panic::of(&self.npcs[i]);
        let new = enemy.is_some() && !p.seen;
        p.seen = enemy.is_some();
        let most = if self.npcs[i].role == Role::Civilian { SCARES_CIVILIAN } else { SCARES_SOLDIER };
        let again = new && (s == sub::HIDING || p.scares < most);
        p.scares += u32::from(again && p.scares < 0xff);
        p.store(&mut self.npcs[i]);
        if again {
            self.flee_from(scene, i, enemy, RUNS, tick);
        }
    }

    /// The same for a civilian on the sheriff's side, who runs from any hero that comes into sight.
    pub(super) fn scare(&mut self, scene: &mut Scene, i: usize, enemy: Vec2, tick: u64) {
        let mut p = Panic::of(&self.npcs[i]);
        p.seen = false;
        p.store(&mut self.npcs[i]);
        self.sight_in_flight(scene, i, Some(enemy), tick);
    }
}

/// Positive when `p` lies on the same side of `me` as `enemy`.
fn toward(me: Vec2, p: Vec2, enemy: Vec2) -> f32 {
    (p.0 - me.0) * (enemy.0 - me.0) + (p.1 - me.1) * (enemy.1 - me.1)
}
