//! Tests on the shipped game data (skipped when `game/` is missing).

use super::*;
use crate::actions::bush::{HIDE_ENTER, HIDE_EXIT, HIDE_START, IN_BUSH};
use crate::actions::items::{PROP_LYING, PROP_STAND, Placed, Prop};
use crate::actions::{ActionEvent, ArrowHit, Heard, Hit, Noise, NoiseKind, Order, ids};
use crate::anim::dir_vector;
use crate::anim::ids::STAND;
use crate::audio::{Audio, triggers::GameplayAudio};
use crate::formats::level::{SightObstacle, WOAW_PROJECTION, WOAW_SIGHT, point_in_poly};
use crate::gamedata::{GameData, test_game_data};
use noise_type as nt;
use std::ops::{Deref, DerefMut};

const H01: &str = "H01_Lin_VL";
const S02: &str = "S02_Lei_MP";
const H07: &str = "H07_Not_MK";
const EMB01: &str = "Emb01_FoA_EC";
const NOBODY: usize = usize::MAX;

/// A mission and its clock. NPCs are named by their index in `Ai::npcs`, everybody else by sprite.
struct Play {
    s: Scene,
    t: u64,
}

impl Deref for Play {
    type Target = Scene;
    fn deref(&self) -> &Scene {
        &self.s
    }
}

impl DerefMut for Play {
    fn deref_mut(&mut self) -> &mut Scene {
        &mut self.s
    }
}

impl Play {
    fn step(&mut self) {
        self.t += 1;
        self.s.step(self.t);
    }

    fn run(&mut self, ticks: u64) {
        self.until(ticks, |_| false);
    }

    /// Steps until `done`, at most `ticks` times; did it come to that?
    fn until(&mut self, ticks: u64, mut done: impl FnMut(&mut Play) -> bool) -> bool {
        (0..ticks).any(|_| {
            self.step();
            done(self)
        })
    }

    /// Substates of `i` in the order he goes through them, until `stop`, at most `ticks`.
    fn subs(&mut self, i: usize, ticks: u64, mut stop: impl FnMut(&mut Play) -> bool) -> Vec<u8> {
        let mut subs = vec![self.sub(i)];
        self.until(ticks, |s| {
            note(&mut subs, s.sub(i));
            stop(s)
        });
        subs
    }

    fn ai<T>(&mut self, f: impl FnOnce(&mut Ai, &mut Scene) -> T) -> T {
        with_ai(&mut self.s, f)
    }

    fn npc(&mut self, i: usize) -> &mut Npc {
        &mut self.s.ai.npcs[i]
    }

    fn sp(&self, i: usize) -> usize {
        self.ai.npcs[i].sprite
    }

    fn main(&self, i: usize) -> u8 {
        self.ai.npcs[i].main
    }

    fn sub(&self, i: usize) -> u8 {
        self.ai.npcs[i].sub
    }

    fn state(&self, i: usize) -> (u8, u8) {
        (self.main(i), self.sub(i))
    }

    fn set(&mut self, i: usize, main: u8, sub: u8) {
        self.s.ai.set(i, main, sub, u64::MAX);
    }

    fn pos(&self, i: usize) -> Vec2 {
        self.ai.pos(self, i)
    }

    /// The point `d` ground px in front of `i`.
    fn ahead(&self, i: usize, d: f32) -> Vec2 {
        off(self.pos(i), self.forward(i), d)
    }

    fn forward(&self, i: usize) -> Vec2 {
        self.ai.view(self, i).forward()
    }

    fn sees(&self, i: usize, sprite: usize) -> f32 {
        self.ai.visibility(self, i, sprite)
    }

    fn height(&self, sprite: usize) -> f32 {
        self.ai.point3(self, sprite)[2]
    }

    fn m(&self, sprite: usize) -> &Mover {
        self.sprites[sprite].motion.as_deref().unwrap()
    }

    fn mover(&mut self, sprite: usize) -> &mut Mover {
        self.sprites[sprite].motion.as_deref_mut().unwrap()
    }

    fn npcs(&self, f: impl Fn(&Npc) -> bool) -> Vec<usize> {
        let up = |n: &Npc| {
            let s = &self.sprites[n.sprite];
            !s.hidden && s.motion.as_deref().is_some_and(|m| m.area.is_some())
        };
        (0..self.ai.npcs.len()).filter(|&i| f(&self.ai.npcs[i]) && up(&self.ai.npcs[i])).collect()
    }

    fn guards(&self) -> Vec<usize> {
        self.npcs(|n| n.role == Role::Guard)
    }

    fn other_guard(&self, not: &[usize]) -> usize {
        self.guards().into_iter().find(|i| !not.contains(i)).unwrap()
    }

    fn hero(&self) -> usize {
        self.heroes()[0]
    }

    fn named(&self, name: &str) -> usize {
        self.actions.heroes.keys().copied().find(|&h| self.sprites[h].label.starts_with(name)).unwrap()
    }

    fn hide_heroes(&mut self) {
        for h in self.heroes() {
            self.sprites[h].hidden = true;
        }
    }

    fn no_walls(&mut self) {
        self.ai.prisms.clear();
        self.ai.area_prism.clear();
    }

    /// The script holds every NPC but `keep`.
    fn hold_others(&mut self, keep: &[usize]) {
        for (k, n) in self.ai.npcs.iter_mut().enumerate() {
            if !keep.contains(&k) {
                (n.locked, n.locks) = (true, LockOwner::Script as u8);
            }
        }
    }

    fn free(&mut self, i: usize) {
        (self.npc(i).locked, self.npc(i).locks) = (false, 0);
    }

    /// S02's guard on path 4 starts napping. Return him to duty for the route tests.
    fn wake_patrollers(&mut self) {
        for i in self.npcs(|n| n.sub == SLEEPING_NAPPING && n.path.is_some()) {
            let sprite = self.sp(i);
            assert!(self.ai(|ai, scene| ai.script_set_state(scene, sprite, 1, 0)));
        }
    }

    fn post(&mut self, g: usize) {
        let home = (self.pos(g), self.m(self.sp(g)).dir);
        // Alone: a patrol man would walk to his chief (`FUN_00411a00`).
        self.ai.npcs.iter_mut().for_each(|n| n.squad.retain(|&j| j != g));
        self.ai.patrols.chief.remove(&g);
        (self.npc(g).posted, self.npc(g).home) = (true, home);
        self.set(g, DEFAULT, ONPOST);
    }

    fn place(&mut self, sprite: usize, pos: Vec2, layer: u16) {
        let found = self.nav.as_ref().and_then(|nv| nv.resolve(pos, Some(layer), 32));
        self.put(sprite, found.map_or(pos, |r| r.1), found.map(|r| r.0), layer);
    }

    fn put(&mut self, sprite: usize, pos: Vec2, area: Option<usize>, layer: u16) {
        let sp = &mut self.sprites[sprite];
        let a = sp.object().anchor;
        let m = sp.motion.as_deref_mut().unwrap();
        m.path.clear();
        (m.next, m.pos, m.area, m.layer) = (0, pos, area, layer);
        sp.pos = m.feet();
        sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
        sp.sort_y = sp.pos.1;
    }

    /// Puts `sprite` `d` ground px from the sprite `by` in direction `dir`.
    fn beside(&mut self, sprite: usize, by: usize, d: f32, dir: Vec2) {
        let (at, area, layer) = (off(self.feet_of(by), dir, d), self.m(by).area, self.m(by).layer);
        let nav = self.nav.as_ref().unwrap();
        let (pos, area, layer) =
            nav.resolve(at, Some(layer), 32).map_or((at, area, layer), |(a, p)| (p, Some(a), nav.areas[a].layer));
        self.put(sprite, pos, area, layer);
    }

    fn pose(&mut self, sprite: usize, anim: u16) {
        self.sprites[sprite].anim = anim;
        self.mover(sprite).anim = anim;
    }

    /// Takes hero `h` out of a mission-start ambush pose (134 / 136 = posture 0x15 / 0x16, unseen).
    fn stand(&mut self, h: usize) {
        if self.ambush_posture(h) {
            self.pose(h, STAND);
        }
    }

    fn crouch(&mut self, h: usize) {
        self.order_crouch(h, true).unwrap();
        self.run(25);
        assert!(self.crouched(h));
    }

    /// Hero `h` walks or runs without leaving `pos`.
    fn tread(&mut self, h: usize, pos: Vec2, running: bool) {
        let m = self.mover(h);
        (m.pos, m.next, m.running) = (pos, 0, running);
        m.path = vec![PathPoint { pos, area: m.area.unwrap_or(0), layer: m.layer, link: None }; 2];
    }

    fn attack(&mut self, g: usize, foe: usize) {
        let at = self.feet_of(foe);
        self.ai(|ai, s| ai.face_point(s, g, at));
        self.free(g);
        self.set(g, ATTACKING, RUNNING_TO_ENEMY);
        let n = self.npc(g);
        (n.target, n.last_seen, n.lost, n.tracking) = (Some(foe), at, 0, true);
    }

    /// `g` stands in a sword fight with `h`; his next blow at tick `next`.
    fn fight(&mut self, g: usize, h: usize, next: u64) {
        let at = self.feet_of(h);
        let n = self.npc(g);
        (n.main, n.sub, n.target) = (ATTACKING, SWORDFIGHT, Some(h));
        (n.last_seen, n.lost, n.next_act, n.weapon_wanted) = (at, 0, next, true);
        let sprite = n.sprite;
        self.mover(sprite).weapon_ready = true;
    }

    fn rank(&mut self, i: usize, rank: u32) {
        let sp = self.sp(i);
        self.set_soldier_profile_for_test(sp, Some(rank), None);
    }

    fn hit(&mut self, sprite: usize, health: u16, ko: u16) {
        self.on_npc_hit(sprite, None, Hit { health, ko });
    }

    fn knocked_out(&self, sprite: usize) -> bool {
        matches!(self.npc_state(sprite), Some(NpcState::KnockedOut { .. }))
    }

    fn heal(&mut self, h: usize) {
        self.actions.heroes.get_mut(&h).unwrap().health = 10_000;
    }

    fn noise(&mut self, pos: Vec2, z: f32, radius: f32, game_type: u8) {
        self.actions.stimuli.noises.push(Noise { pos, z, radius, source: NOBODY, game_type });
    }

    fn event(&mut self, i: usize, ev: QueuedEvent) {
        let tick = self.t + 1;
        self.ai(|ai, s| ai.handle_event(s, i, ev, false, tick));
    }

    fn detected(&self, g: usize, h: usize) -> bool {
        self.ai.events.iter().any(|e| matches!(e, AiEvent::Detected { npc, hero } if *npc == g && *hero == h))
    }

    fn count(&mut self, f: impl Fn(&ActionEvent) -> bool) -> usize {
        self.drain_action_events().iter().filter(|e| f(e)).count()
    }

    fn strikes(&mut self, from: usize, at: usize) -> usize {
        self.count(|e| matches!(e, ActionEvent::Strike { by, target, .. } if (*by, *target) == (from, at)))
    }

    fn shots(&mut self, from: usize) -> usize {
        self.count(|e| matches!(e, ActionEvent::ArrowShot { by, .. } if *by == from))
    }

    fn lay(&mut self, prop: Prop, pos: Vec2) -> usize {
        let ale = matches!(prop, Prop::Ale);
        let sprite = self.take_prop(prop).unwrap();
        self.show_prop(sprite, if ale { PROP_STAND } else { PROP_LYING }, 0, pos, 0.0, true);
        let items = &mut self.actions.items;
        let list = if ale { &mut items.ales } else { &mut items.coins };
        list.push(Placed { sprite, pos, beggar_ignored: false });
        sprite
    }

    fn reload_watch(&mut self) {
        let mut w = BinWriter::new();
        self.ai.serialize_script_watch(&mut w);
        self.ai.attention.clear();
        self.ai.queued_events.clear();
        self.ai.restore_script_watch(&mut BinReader::new(&w.into_bytes())).unwrap();
    }

    fn saved(&self) -> Vec<u8> {
        let header = crate::save::SaveHeader {
            version: crate::save::SAVE_VERSION,
            mission_name: self.mission_name.clone(),
            mission_title: String::new(),
            timestamp_secs: 0,
            sim_tick: self.t,
            in_campaign: false,
            difficulty: Default::default(),
        };
        crate::save::encode_mission_save(&header, &Default::default(), self, None).unwrap()
    }

    fn reloaded(&self) -> Play {
        let mut back = load(&self.mission_name).unwrap();
        crate::save::decode_mission_save(&self.saved()).unwrap().restore(&mut back, None).unwrap();
        back.t = self.t;
        back
    }

    /// A melee guard with open ground around him: walkable 50..150 px in front (and in sight there), 120 px
    /// behind and 80 px to both sides of the 120 px point.
    fn open_guard(&self) -> Option<usize> {
        let nav = self.nav.as_ref()?;
        self.npcs(|n| n.role == Role::Guard && !n.ranged && !n.locked && !self.usable_strikes(n.sprite).is_empty())
            .into_iter()
            .find(|&i| {
                let (v, f, p) = (self.ai.view(self, i), self.forward(i), self.pos(i));
                let layer = self.m(self.sp(i)).layer;
                let at = |d: f32, side: f32| off(off(p, f, d), left(f), side);
                let walkable = |p| on_ground(nav, p, layer);
                [50.0, 100.0, 120.0, 150.0].iter().all(|&d| {
                    let p = at(d, 0.0);
                    let g = self.ai.lift_in(nav.resolve(p, Some(layer), 4).map(|r| r.0), p);
                    let body = [g[0], g[1], g[2] + TARGET_HEIGHT];
                    walkable(p) && v.sees_point(&self.ai.prisms, |_| true, &[], body, v.range).is_some()
                }) && walkable(at(120.0, 80.0))
                    && walkable(at(120.0, -80.0))
                    && walkable(at(-120.0, 0.0))
            })
    }
}

fn play(gd: &GameData, mission: &str) -> Option<Play> {
    Some(Play { s: Scene::load(gd, mission).ok()?, t: 0 })
}

fn load(mission: &str) -> Option<Play> {
    Some(play(&test_game_data()?, mission).unwrap())
}

fn missions(gd: &GameData) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(gd.find(&["DATA", "Levels"]).unwrap())
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".rhm").map(str::to_string))
        .collect();
    v.sort();
    v
}

/// The point `d` ground px from `p` in direction `dir`.
fn off(p: Vec2, dir: Vec2, d: f32) -> Vec2 {
    (p.0 + d * dir.0, p.1 + d * dir.1 / Y_STRETCH)
}

fn back(f: Vec2) -> Vec2 {
    (-f.0, -f.1)
}

fn left(f: Vec2) -> Vec2 {
    (-f.1, f.0)
}

fn on_ground(nav: &NavMesh, p: Vec2, layer: u16) -> bool {
    nav.resolve(p, Some(layer), 4).is_some_and(|(a, q)| nav.areas[a].layer == layer && dist(p, q) < 4.0)
}

fn note<T: PartialEq>(list: &mut Vec<T>, x: T) {
    if list.last() != Some(&x) {
        list.push(x);
    }
}

/// A sight obstacle over the parallelogram `mid` ± `a` ± `b`, from 0 up to `top`.
fn wall(mid: Vec2, a: Vec2, b: Vec2, top: f32) -> SightObstacle {
    let corner = |(i, j): (f32, f32)| [mid.0 + i * a.0 + j * b.0, mid.1 + i * a.1 + j * b.1, 0.0, top];
    let points = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(corner).to_vec();
    SightObstacle { area: None, points, min: [0.0; 3], max: [0.0; 3], areas: vec![], flags: WOAW_SIGHT }
}

/// The open melee guard of `mission` on his post (NPC and sprite); the script holds everybody else.
fn guard_in(mission: &str) -> Option<(Play, usize, usize)> {
    let mut s = load(mission)?;
    let g = s.open_guard().unwrap();
    s.hold_others(&[g]);
    s.post(g);
    let gs = s.sp(g);
    Some((s, g, gs))
}

/// The guard of H01, a plain soldier, and no heroes.
fn lone_guard() -> Option<(Play, usize, usize)> {
    let (mut s, g, gs) = guard_in(H01)?;
    s.hide_heroes();
    s.actions.set_soldier_rank(gs, 0);
    Some((s, g, gs))
}

fn at_waypoint(n: &Npc) -> bool {
    n.goal.is_none() && matches!(n.sub, ONPOST | ONPOST_LOOKING_SIDEWARDS | ENROUTE)
}

#[test]
fn initial_npc_actions_match_the_level_poses() {
    let gd = game_data!();
    let mut counts = [0; 4];
    for name in missions(&gd) {
        let s = Scene::load(&gd, &name).unwrap();
        for n in &s.ai.npcs {
            let a = &s.actors[n.actor];
            let (slot, main, substate, state) = match a.action {
                0x30 => {
                    let n = &s.actions.npcs[&n.sprite];
                    assert_eq!((n.ko_meter, n.ko_countdown), (crate::actions::KO_METER_MAX, n.ko_period));
                    let until = u64::from(n.ko_period) + 1
                        + u64::from(crate::actions::KO_METER_MAX - crate::actions::KO_UP_THRESHOLD)
                            * (u64::from(n.ko_period) + 1);
                    (0, NONE, SLEEPING_UNCONSCIOUS, NpcState::KnockedOut { until })
                }
                0x9f => (1, DEFAULT, ONPOST, NpcState::Active),
                0xa2 => (2, NONE, SLEEPING_NAPPING, NpcState::Active),
                0x10e => (3, DEFAULT, ONPOST, NpcState::Active),
                _ => continue,
            };
            counts[slot] += 1;
            let i = n.sprite;
            assert_eq!((n.main, n.sub), (main, substate), "{name} sprite {i}");
            assert_eq!(s.npc_state(i), Some(state), "{name} sprite {i}");
            assert_eq!(u32::from(s.sprites[i].anim), a.action, "{name} sprite {i}");
        }
    }
    assert_eq!(counts, [1, 95, 26, 110]);
}

#[test]
fn napper_stays_asleep_in_sight_but_hears_a_sword_behind_him() {
    let Some(mut s) = load(S02) else { return };
    let g = s.npcs(|n| n.napping() && n.path.is_some())[0];
    let (gs, h) = (s.sp(g), s.hero());
    s.hold_others(&[g]);
    s.hide_heroes();
    s.no_walls();
    s.stand(h);
    s.sprites[h].hidden = false;
    let (area, layer) = (s.m(gs).area, s.m(gs).layer);
    let ahead = s.ahead(g, 80.);
    s.put(h, ahead, area, layer);
    s.run(400);
    assert_eq!((s.sub(g), s.sprites[gs].anim), (SLEEPING_NAPPING, 162));
    assert_eq!(sub::name(s.sub(g)), "NAPPING");
    assert_eq!((s.sees(g, h), s.npc(g).meter), (0., 0.));
    assert!(overlay::cone_strips(&s, &s.ai, g).is_empty());
    s.event(g, QueuedEvent::LookThere { pos: ahead });
    s.event(g, QueuedEvent::CombatAlert { pos: ahead });
    s.noise(ahead, 0., 100., nt::NET_LANDING);
    s.step();
    assert!(s.npc(g).napping());

    let behind = s.ahead(g, -160.);
    s.put(h, behind, area, layer);
    assert!(s.play_hero_action(h, 67, None));
    for _ in 0..3 {
        s.step();
        if !s.npc(g).napping() {
            break;
        }
    }
    assert_eq!(s.state(g), (SEEKING, SEEKING_HEARDSTEPS_PRE_REACTIONTIME));
    assert_eq!(s.ai.npcs[g].until, s.t + 1);
    assert_ne!(s.sprites[gs].anim, 162);
    assert!(!overlay::cone_strips(&s, &s.ai, g).is_empty(), "mode 1 already in 0xf8");
    assert_eq!(s.npc(g).target, None);
    assert!(s.until(40, |s| s.detected(g, h)), "turning toward the sound restores sight");
}

#[test]
fn naps_end_on_running_cry_and_whistle() {
    for ty in [nt::FOOTSTEPS, nt::CRY, nt::WHISTLE] {
        let Some(mut s) = load(S02) else { return };
        let g = s.npcs(|n| n.napping())[0];
        let (gs, h) = (s.sp(g), s.hero());
        s.hold_others(&[g]);
        s.hide_heroes();
        s.no_walls();
        let pos = s.ahead(g, 35.);
        if ty == nt::FOOTSTEPS {
            s.sprites[h].hidden = false;
            s.stand(h);
            let (area, layer) = (s.m(gs).area, s.m(gs).layer);
            s.put(h, pos, area, layer);
            for _ in 0..3 {
                s.tread(h, pos, true);
                s.step();
                if !s.npc(g).napping() { break; }
            }
            assert!(s.detected(g, h), "sight runs on the HEAR tick");
        } else {
            s.noise(pos, 0., 70., ty);
            s.step();
        }
        assert_ne!(s.main(g), NONE, "noise {ty}");
        assert_ne!(s.sprites[gs].anim, 162, "noise {ty}");
    }
}

#[test]
fn hearing_uses_creation_id_and_the_low_word_of_the_sum() {
    let Some(mut s) = load(H01) else { return };
    // 31 initial objects + 38 FLIM + 12 patches + 7 OILE. SCOT has not spawned yet.
    let g = s.npcs(|n| n.role == Role::Guard && s.actors[n.actor].index == 0)[0];
    let (gs, h) = (s.sp(g), s.hero());
    s.post(g);
    let (area, layer) = (s.m(gs).area, s.m(gs).layer);
    let pos = s.ahead(g, -100.);
    s.put(h, pos, area, layer);
    assert!(s.play_hero_action(h, 67, None));
    s.pose(h, STAND); // the order, not the displayed frame, supplies the sound
    s.ai(|ai, scene| {
        let hero = ai.hero_stimulus(scene, h, 0);
        for (tick, expected) in [(1, 0), (2, 1), (65536 - 88, 1)] {
            ai.npcs[g].heard = 0;
            ai.hear_steps(scene, g, std::slice::from_ref(&hero), tick);
            assert_eq!(ai.npcs[g].heard, expected, "tick {tick}");
        }
    });
}

/// Each PC carries his own hearing edge in FUN_00488a40.
#[test]
fn second_hero_can_be_heard_while_the_first_is_still_audible() {
    let Some(mut s) = load(EMB01) else { return };
    let g = s.guards()[0];
    let gs = s.sp(g);
    s.hold_others(&[g]);
    s.post(g);
    s.no_walls();
    let heroes = s.heroes();
    let (area, layer) = (s.m(gs).area, s.m(gs).layer);
    for (&h, d) in heroes.iter().zip([100., 170.]) {
        let pos = s.ahead(g, -d);
        s.put(h, pos, area, layer);
        assert!(s.play_hero_action(h, 67, None));
    }
    let sample = |s: &mut Play, count: usize| {
        s.ai(|ai, scene| {
            let pcs: Vec<_> = heroes.iter().take(count).enumerate()
                .map(|(k, &h)| ai.hero_stimulus(scene, h, k)).collect();
            for tick in 1..=3 {
                ai.hear_steps(scene, g, &pcs, tick);
            }
        });
    };
    sample(&mut s, 1);
    assert_eq!(s.ai.npcs[g].last_seen, s.feet_of(heroes[0]));
    s.post(g);
    sample(&mut s, 1);
    assert_eq!(s.sub(g), ONPOST);
    sample(&mut s, 2);
    assert_eq!(s.sub(g), SEEKING_HEARDSTEPS_PRE_REACTIONTIME);
    assert_eq!(s.ai.npcs[g].last_seen, s.feet_of(heroes[1]));
}

/// Every patrolling NPC walks its RAIL path and stays on walk areas for 60 s (perception off). Men
/// with a chief walk with him instead of their own path (`FUN_00411a00`).
#[test]
fn patrols_follow_rails_on_walk_areas() {
    const TICKS: u64 = 60 * 25;
    struct Walk {
        i: usize,
        start: Vec2,
        visited: BTreeSet<usize>,
        astray: u32,
        /// The first way to the rail: goal and length.
        first: Option<(Vec2, f32)>,
        /// Blind (perception off), a `CheckFor` never sees the comrade: he goes looking for him (`FUN_004444a0`).
        checked: bool,
    }
    let gd = game_data!();
    let names = missions(&gd);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let total = std::sync::atomic::AtomicUsize::new(0);
    let along = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, usize::from).min(6).min(names.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(m) = names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let Some(mut s) = play(&gd, m).filter(|s| s.nav.is_some()) else { continue };
                    s.ai.perception = false;
                    s.wake_patrollers();
                    let mut walks: Vec<Walk> = (0..s.ai.npcs.len())
                        .filter(|&i| s.ai.npcs[i].path.is_some_and(|p| s.ai.rails[p].len() >= 2))
                        .filter(|&i| !s.ai.npcs.iter().any(|c| c.squad.contains(&i)))
                        .map(|i| Walk { i, start: s.pos(i), visited: BTreeSet::new(), astray: 0, first: None, checked: false })
                        .collect();
                    for _ in 0..TICKS {
                        s.step();
                        for w in &mut walks {
                            let (n, nav) = (&s.ai.npcs[w.i], s.nav.as_ref().unwrap());
                            let (m, p) = (s.m(n.sprite), s.pos(w.i));
                            if s.t == 1 && m.is_moving() {
                                let rest = crate::nav::path_length(&m.path[m.next..]) + dist(m.pos, m.path[m.next].pos);
                                w.first = n.goal.map(|g| (g, rest));
                            }
                            if at_waypoint(n) {
                                w.visited.insert(n.cursor.index);
                            }
                            w.checked |= n.charly != Default::default() || n.main == SEEKING;
                            // Crossing a link (door, lift, stairs) or a building interior leaves the areas on purpose.
                            let on_link = m.is_moving() && m.next > 0 && m.path[m.next - 1].link.is_some();
                            let indoors = m.climb.inside && m.area.is_some_and(|a| nav.areas[a].interior);
                            let on_area = || {
                                m.area.is_some_and(|a| nav.areas[a].contains(p))
                                    || nav.areas.iter().any(|a| a.contains(p))
                                    || nav.resolve(p, None, 4).is_some()
                            };
                            w.astray += u32::from(!on_link && !indoors && !on_area());
                        }
                    }
                    let (mut local_total, mut local_along) = (0usize, 0usize);
                    for Walk { i, start, visited, astray, first, checked } in walks {
                        let n = &s.ai.npcs[i];
                        let who = format!(
                            "{m}: {} on path {:?}, visited {visited:?}, sub {:x}, fails {}, until {}",
                            s.sprites[n.sprite].label, n.path, n.sub, n.fails, n.until
                        );
                        assert!(astray < 5, "{who}: {astray} ticks off the walk areas");
                        // Posted guards (`Cmd::Post`) stop for good at their post; the others reach two waypoints, or wait
                        // on a timer, or are on a first walk to the rail that is longer than the test lasts (H05 SDBW
                        // Archer05: ~3.4k px round the walls to rail 48's point in front of building 25, the only way
                        // down from its layer-4 end).
                        // A walk that ends with the test (it reached that first point only just now) counts too.
                        let long_first = first.is_some_and(|(g, len)| len > 2500.0 && (n.goal == Some(g) || !visited.is_empty()));
                        let waits = n.until > TICKS && n.until < u64::MAX;
                        let busy = checked || n.fails == 0 && (waits || long_first && s.m(n.sprite).is_moving());
                        assert!(n.posted || visited.len() >= 2 || busy, "{who}: stalled");
                        // A first program longer than the test (H12 path 12: its turns take a tick a sector) holds him.
                        let held = checked || waits;
                        assert!(n.posted || visited.len() >= 2 || held || dist(start, s.pos(i)) > 1.0, "{who}: never moved");
                        local_total += 1;
                        local_along += usize::from(visited.len() >= 2);
                    }
                    total.fetch_add(local_total, std::sync::atomic::Ordering::Relaxed);
                    along.fetch_add(local_along, std::sync::atomic::Ordering::Relaxed);
                }
            });
        }
    });
    let (total, along) = (total.into_inner(), along.into_inner());
    assert!(total > 500 && along * 100 >= total * 95, "{along}/{total} patrol NPCs walked along their RAIL");
}

#[test]
fn guard_sees_hero_in_front_not_behind_wall() {
    let Some(mut s) = load(EMB01) else { return };
    s.ai.perception = false;
    let (g, h) = ((0..s.ai.npcs.len()).find(|&i| s.ai.npcs[i].role == Role::Guard).unwrap(), s.hero());
    s.stand(h);
    let (f, mid, front) = (s.forward(g), s.ahead(g, 60.0), s.ahead(g, 120.0));
    (s.mover(h).pos, s.mover(h).area) = (front, None);
    s.no_walls();
    assert!(s.sees(g, h) > 0.5, "{}", s.sees(g, h));
    // A walking hero there fills the meter up to EVENT-VIEW within a few seconds.
    s.ai.perception = true;
    let detected = (1..=25 * 20).any(|t| {
        s.tread(h, front, false);
        s.npc(g).locked = false;
        s.ai(|ai, s| ai.step(s, t));
        s.detected(g, h)
    });
    assert!(detected);
    s.npc(g).tracking = false;
    let across = (f.1 * 80.0, -f.0 * 80.0 / Y_STRETCH);
    s.ai.prisms = vec![Prism::new(&wall(mid, across, (f.0 * 5.0, f.1 * 5.0 / Y_STRETCH), 200.0))];
    assert_eq!(s.sees(g, h), 0.0);
}

/// Real WOAW obstacles block some lines between characters of the mission: the middle of a tall prism
/// between two points 200 px to either side.
#[test]
fn real_obstacles_block_lines() {
    let Some(s) = load(EMB01) else { return };
    assert!(s.ai.prisms.iter().filter(|p| p.zmax > 60.0).any(|p| {
        let (x0, y0, x1, y1) = p.bbox;
        let c = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        perception::point_in_poly(c, &p.ground)
            && p.bottom.at(c.0, c.1) < 30.0
            && p.blocks([c.0, c.1 - 200.0, 45.0], [c.0, c.1 + 200.0, 30.0])
    }));
}

#[test]
fn materials_parse() {
    let gd = game_data!();
    let dir = gd.require(&["DATA", "Levels"]).unwrap();
    let mut any = false;
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let path = e.path();
        if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("rhp")) {
            continue;
        }
        let level = crate::formats::level::Level::parse(&std::fs::read(&path).unwrap()).unwrap();
        let Some(c) = level.raw_chunk("TEXT") else { continue };
        let mut r = crate::formats::reader::Reader::new(&c.data);
        let ok = r.list(|r| {
            r.u8()?;
            crate::formats::level::read_poly(r)
        });
        assert!(ok.is_ok() && r.remaining() == 0, "{}: TEXT layout", path.display());
        any = true;
    }
    assert!(any);
}

/// The weapon change is a one-shot, even with a path pending when the game is saved.
/// The ready walk has its own stride. A run still uses the moving cycle, not turn 150.
#[test]
fn soldier_weapon_changes_finish_before_the_next_gait() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    s.set(g, SEEKING, BODY_REACTIONTIME);
    let to = s.ahead(g, 120.0);
    s.ai(|ai, scene| assert!(ai.go_direct(scene, g, to, false)));
    let origin = s.pos(g);
    s.step();
    assert_eq!(s.sprites[gs].anim, 141);
    let len = crate::anim::group_ticks(s.sprites[gs].group());
    let mut s = s.reloaded();
    s.run(len - 1);
    assert_eq!(s.pos(g), origin);
    assert!(!s.m(gs).weapon_ready);
    s.step();
    assert!(s.m(gs).weapon_ready);
    assert_eq!(s.sprites[gs].anim, 144);
    assert!(s.until(10, |s| s.sprites[gs].anim == 143));
    s.ai(|ai, scene| assert!(ai.go_direct(scene, g, to, true)));
    assert_eq!(s.m(gs).anim, 149);
    assert!(s.until(10, |s| s.sprites[gs].anim == 10));
    assert!(s.until(60, |s| s.sprites[gs].anim == 140));
    assert_eq!(s.pos(g), to);
    s.set(g, DEFAULT, ONPOST);
    s.step();
    assert_eq!(s.sprites[gs].anim, 142);
    assert!(s.m(gs).weapon_ready);
    assert!(s.until(50, |s| !s.m(gs).weapon_ready));
    assert!(matches!(s.sprites[gs].anim, 0 | STAND));
}

#[test]
fn attentive_soldier_keeps_weapon_for_reports_but_drops_it_on_ko() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    s.ai.set_attentive(gs, true);
    assert!(s.until(50, |s| s.m(gs).weapon_ready));
    s.set(g, SEEKING, dispatch::CALLED_BY_OFFICER);
    assert!(s.npc(g).weapon_wanted);
    s.ai.set_attentive(gs, false);
    assert!(s.npc(g).weapon_wanted);
    s.set(g, SEEKING, dispatch::GO_TO_OFFICER);
    assert!(!s.npc(g).weapon_wanted);
    let tick = s.t + 1;
    s.ai(|ai, scene| ai.npcs[g].step_weapon(scene, tick));
    assert_eq!(s.sprites[gs].anim, 233);
    assert!(s.m(gs).weapon_ready);
    s.hit(gs, 0, 1000);
    assert!(!s.m(gs).weapon_ready && !s.npc(g).weapon_wanted);
}

#[test]
fn guard_detects_standing_hero_chases_and_hits() {
    let hits = |s: &mut Play, from: usize, at: usize| {
        s.count(|e| matches!(e, ActionEvent::Hit { target, source, .. } if (*target, *source) == (at, Some(from))))
    };
    for mission in [H01, "H03_Der_MK"] {
        let Some((mut s, g, gs)) = guard_in(mission) else { return };
        let (h, f) = (s.hero(), s.forward(g));
        s.stand(h);
        s.beside(h, gs, 100.0, f);
        assert!(s.sees(g, h) > 0.7, "{mission}");
        assert!(s.until(1200, |s| s.sub(g) == LOOKING_SHADOW), "{mission}: no shadow look");
        assert!(s.until(1050 - s.t, |s| s.detected(g, h)), "{mission}: detection too slow");
        assert!(s.until(1200 - s.t, |s| hits(s, gs, h) > 0), "{mission}: never hit");
    }

    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    s.no_walls();
    let (h, f) = (s.hero(), s.forward(g));
    s.beside(h, gs, 110.0, f);
    s.attack(g, h);
    assert!(s.until(300, |s| s.sub(g) == SWORDFIGHT));
    let (gp, hp) = (s.feet_of(gs), s.feet_of(h));
    let d = dist(gp, hp).max(1.0);
    s.mover(h).pos = off(hp, ((hp.0 - gp.0) / d, (hp.1 - gp.1) / d), 12.0);
    s.sprites[h].pos = s.m(h).feet();
    let n = s.actions.npcs.get_mut(&gs).unwrap();
    (n.health, n.ko_scale) = (500, 500); // Robin hits back by himself
    let mut landed = 0;
    s.until(600, |s| {
        landed += hits(s, gs, h);
        false
    });
    assert!(landed >= 2, "{landed}");
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Gait {
    Stand,
    Walk,
    Run,
    Crouch,
    Sneak,
}

/// What guard and hero do with the hero `d` px from the guard of `mission`, `dir` from his view direction:
/// visibility, meter per tick and the ticks at which he looks at a shadow and detects the hero, within
/// `limit`; and whether he heard steps.
struct Sighting {
    score: f32,
    value: f32,
    shadow: Option<u64>,
    detected: Option<u64>,
    heard: bool,
}

fn sighting(mission: &str, gait: Gait, d: f32, dir: Vec2, limit: u64) -> Option<Sighting> {
    let (mut s, g, gs) = guard_in(mission)?;
    s.no_walls();
    let (h, f) = (s.hero(), s.forward(g));
    s.stand(h);
    s.beside(h, gs, d, (f.0 * dir.0 - f.1 * dir.1, f.1 * dir.0 + f.0 * dir.1));
    let pos = s.feet_of(h);
    if matches!(gait, Gait::Crouch | Gait::Sneak) {
        s.crouch(h);
        s.npc(g).meter = 0.0;
        s.set(g, DEFAULT, ONPOST);
    }
    let score = s.sees(g, h);
    let mult = match gait {
        Gait::Walk => 3.0,
        Gait::Run => 20.0,
        Gait::Crouch => 0.5,
        _ => 1.0,
    };
    let v = hero_visibility(&s.sprites[h].label, s.ai.forest);
    let value = (v * 2.0 * score * mult / 100.0 * PERCEPTION_MULT).floor();
    let mut seen = Sighting { score, value, shadow: None, detected: None, heard: false };
    for step in 1..=limit {
        if !matches!(gait, Gait::Stand | Gait::Crouch) {
            s.tread(h, pos, gait == Gait::Run);
        }
        s.step();
        if s.sub(g) == LOOKING_SHADOW {
            seen.shadow.get_or_insert(step);
        }
        seen.heard |= s.sub(g) == SEEKING_HEARDSTEPS_PRE_REACTIONTIME;
        if s.detected(g, h) {
            seen.detected = Some(step);
            break;
        }
    }
    Some(seen)
}

#[test]
fn stealth_cone_crouch_forest_and_bushes() {
    if test_game_data().is_none() {
        return;
    }
    let ticks = |gait, d, dir| sighting(EMB01, gait, d, dir, 600).unwrap().detected;
    let [run, walk, sneak] = [Gait::Run, Gait::Walk, Gait::Sneak].map(|g| ticks(g, 150.0, (1.0, 0.0)).unwrap());
    assert!(run < 60 && run < walk && walk < sneak, "{run}, {walk}, {sneak}");
    for dir in [(0.0, 1.0), (-1.0, 0.0)] {
        assert_eq!(ticks(Gait::Walk, 120.0, dir), None);
    }

    for who in ["Marian", "FriarTuck"] {
        assert_eq!([true, false].map(|forest| hero_visibility(who, forest)), [50.0, 100.0]);
    }
    let mut s = load(EMB01).unwrap();
    assert!(s.ai.forest);
    if let Some(bush) = s.world.bushes.bushes.first().copied() {
        let (g, h) = (s.open_guard().unwrap(), s.hero());
        let (gs, bp) = (s.sp(g), (bush.x as f32, bush.y as f32));
        let m = s.mover(h);
        (m.pos, m.layer, m.crouched, m.running) = (bp, bush.layer, true, false);
        (s.mover(gs).pos, s.mover(gs).dir) = (off(bp, (0.0, 1.0), 80.0), 0);
        assert_eq!(s.sees(g, h), 0.0);
        s.mover(h).crouched = false;
        assert!(s.sees(g, h) > 0.0, "a standing hero in a bush is still visible");
    }
}

#[test]
fn hero_running_behind_guard_is_heard() {
    for running in [true, false] {
        let Some((mut s, g, gs)) = guard_in(H01) else { return };
        let (h, f) = (s.hero(), s.forward(g));
        s.beside(h, gs, 60.0, back(f));
        if !running {
            s.crouch(h);
        }
        let to = off(s.feet_of(h), left(f), 80.0);
        assert!(s.order_move(&[h], to, running) > 0);
        let (mut heard, mut detected) = (false, false);
        s.until(400, |s| {
            heard |= s.sub(g) == SEEKING_HEARDSTEPS_PRE_REACTIONTIME || s.main(g) >= SEEKING;
            detected |= s.detected(g, h);
            false
        });
        assert_eq!((heard, detected), (running, running));
    }
}

/// A guard notices a knocked-out man, calls an alert and wakes him. A net landing (type 1) nearby makes him
/// look for 50 ticks without leaving his post (`FUN_00433830`, `FUN_00424d50` case 0x19).
#[test]
fn guard_notices_body_and_noises() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    let (bs, f) = (s.sp(s.other_guard(&[g])), s.forward(g));
    s.beside(bs, gs, 120.0, f);
    s.hit(bs, 0, 1000);
    let (mut saw, mut woke, mut alerted) = (false, false, false);
    let done = s.until(500, |s| {
        saw |= s.sub(g) == BODY_REACTIONTIME;
        alerted |= s.ai.events.iter().any(|e| matches!(e, AiEvent::Alert { npc, .. } if *npc == g));
        woke |= s.count(|e| matches!(e, ActionEvent::Awakened { target, .. } if *target == bs)) > 0;
        saw && woke && alerted && s.npc_state(bs) == Some(NpcState::Active)
    });
    assert!(done, "saw {saw}, woke {woke}, alerted {alerted}");

    let Some((mut s, g, gs)) = lone_guard() else { return };
    let (at, z) = (s.ahead(g, -70.0), s.height(gs));
    let post = s.pos(g);
    s.noise(at, z, 100.0, nt::NET_LANDING);
    let mut looked = false;
    s.until(100, |s| {
        looked |= s.sub(g) == WONDERING_WATCHING;
        assert!(dist(s.pos(g), post) < 5.0);
        false
    });
    assert!(looked && s.sub(g) == ONPOST);
}

/// Spotting a hero makes the comrades within 100 px look there (`FUN_00439cb0(hero, 100)`) and no one else;
/// a guard who only *sees* a comrade fighting does not join in (Game.exe never posts
/// `EVENT-SEESFRIENDINTROUBLE` 0xc and its soldier router ignores it [bin]); a guard knocked out in one hit
/// does not shout an alert.
#[test]
fn alerts_spread_across_guards() {
    // g2 stands `g2_at` px behind g1 with his back to him, g3 350 px behind g1 and looks at him; a hero runs on
    // the spot in front of g1. Returns (g2 alerted, g3 alerted, g3 saw g1 attacking).
    let melee = |s: &Play| s.npcs(|n| n.role == Role::Guard && !n.ranged);
    let run = |g2_at: Option<f32>| {
        let mut s = load(H01)?;
        s.no_walls();
        let [g1, g2, g3] = melee(&s)[..3] else { unreachable!() };
        let (gs1, h, f, dir) = (s.sp(g1), s.hero(), s.forward(g1), s.m(s.sp(g1)).dir);
        s.hold_others(&if g2_at.is_some() { vec![g1, g2, g3] } else { vec![g1, g3] });
        s.post(g1);
        for (g, d, dir) in [(g2, g2_at, (dir + 8) & 15), (g3, Some(350.0), dir)] {
            let Some(d) = d else { continue };
            let gs = s.sp(g);
            s.beside(gs, gs1, d, back(f));
            s.mover(gs).dir = dir;
            s.post(g);
        }
        s.npc(g3).squad.clear();
        s.beside(h, gs1, 100.0, f);
        let hp = s.feet_of(h);
        let alerted = |s: &Play, g| s.sub(g) == WONDERING_WATCHING || s.main(g) == ATTACKING;
        let mut seen = (false, false, false);
        for _ in 0..200 {
            s.tread(h, hp, true);
            s.step();
            seen.0 |= alerted(&s, g2);
            seen.1 |= alerted(&s, g3);
            seen.2 |= s.main(g1) == ATTACKING && s.sees(g3, gs1) > 0.0;
        }
        Some(seen)
    };
    let Some(near) = run(Some(80.0)) else { return };
    assert!(near.0, "the comrade next to g1 did not look there");
    assert!(!run(Some(200.0)).unwrap().0, "a comrade 200 px away was called");
    let (_, alerted, saw) = run(None).unwrap();
    assert!(saw && !alerted, "g3 saw the fight: {saw}, joined it: {alerted}");

    let mut s = load(H01).unwrap();
    let [g1, g2] = melee(&s)[..2] else { unreachable!() };
    let (gs1, gs2, h, f) = (s.sp(g1), s.sp(g2), s.hero(), s.forward(g1));
    s.hold_others(&[g1, g2]);
    s.beside(gs2, gs1, 100.0, back(f));
    s.on_npc_hit(gs1, Some(h), Hit { health: 0, ko: 1000 });
    s.step();
    assert!(!s.ai.events.iter().any(|e| matches!(e, AiEvent::Alert { npc, .. } if *npc == g1)));
}

#[test]
fn sight_call_uses_unstretched_xyz_and_only_turns_the_listener() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let j = s.other_guard(&[g]);
    let js = s.sp(j);
    s.no_walls();
    s.free(j);
    s.post(j);
    let (x, y) = s.pos(g);
    let (area, layer) = (s.m(gs).area, s.m(gs).layer);
    let at = (x + 250., y);
    for (dy, expected) in [(100., ONPOST), (90., WONDERING_WATCHING)] {
        s.put(js, (x, y + dy), area, layer);
        s.ai(|ai, scene| ai.call_look_there(scene, g, at, SIGHT_CALL_RADIUS, 1));
        assert_eq!(s.sub(j), expected);
    }
    assert_eq!(s.npc(j).target, None);
    assert_eq!(s.npc(j).until, 1 + LOOK_THERE_TICKS);
    let v = s.ai.view(&s, j);
    assert_eq!((v.range, v.half_angle), (s.ai.range * TRACK_RANGE, HALF_ANGLE * TRACK_ANGLE));
    assert!(!within_call([x, y, 0.], [x, y + 90., 60.], 100.));
}

#[test]
fn officer_orders_visible_soldiers_to_investigate_once() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let men: Vec<_> = s.guards().into_iter().filter(|&j| j != g).take(5).collect();
    let [man, blocked, another_officer, asleep, fighting] = men[..] else { unreachable!() };
    let (x, y) = s.pos(g);
    let (area, layer) = (s.m(gs).area, s.m(gs).layer);
    let at = (x, y - 100.);
    s.no_walls();
    s.ai.prisms.push(Prism::new(&wall((x - 50., y), (3., 0.), (0., 80.), 90.)));
    for &j in &men {
        let js = s.sp(j);
        s.free(j);
        s.post(j);
        s.put(js, (x + if j == blocked { -200. } else { 200. }, y), area, layer);
        s.mover(js).dir = 4; // faces away from officer
        s.rank(j, u32::from(j == another_officer));
    }
    s.set(asleep, NONE, SLEEPING_NAPPING);
    s.set(fighting, ATTACKING, SWORDFIGHT);
    s.set(g, ATTACKING, ATTACKING_REACTIONTIME);
    assert!(!s.ai(|ai, scene| ai.give_combat_orders(scene, g, at, 10)));
    s.rank(g, 1);
    assert!(s.ai(|ai, scene| ai.give_combat_orders(scene, g, at, 10)));
    assert_eq!(s.state(g), (ATTACKING, OFFICER_GIVING_ORDERS));
    assert_eq!(s.state(man), (SEEKING, 0x8c));
    assert_eq!(s.npc(man).target, None);
    assert_eq!(s.npc(man).last_seen, at);
    let until = 10 + s.ai.reaction_ticks(&s, man, 50);
    assert_eq!(s.npc(man).until, until);
    assert_eq!((s.sub(blocked), s.sub(another_officer)), (ONPOST, ONPOST));
    assert_eq!((s.sub(asleep), s.sub(fighting)), (SLEEPING_NAPPING, SWORDFIGHT));
    assert!(!s.ai(|ai, scene| ai.give_combat_orders(scene, g, at, 80)));
}

#[test]
fn officer_turns_to_his_men_only_for_far_orders_then_points_and_waits() {
    for (distance, far) in [(150., false), (151., true)] {
        let Some(mut s) = load(H01) else { return };
        // H01 BORG 14 is a placed officer with the original command and point groups.
        let g = s.npcs(|n| n.role == Role::Guard && s.actors[n.actor].index == 14)[0];
        let man = s.other_guard(&[g]);
        s.hold_others(&[g, man]);
        s.hide_heroes();
        s.no_walls();
        s.post(g);
        s.post(man);
        s.rank(man, 0);
        let (gs, ms) = (s.sp(g), s.sp(man));
        let (x, y) = s.pos(g);
        let (area, layer) = (s.m(gs).area, s.m(gs).layer);
        s.put(ms, (x + 100., y), area, layer);
        s.mover(gs).dir = 0;
        s.set(g, ATTACKING, ATTACKING_REACTIONTIME);
        assert!(s.ai(|ai, scene| ai.give_combat_orders(scene, g, (x, y - distance), 0)));
        if far {
            assert_eq!(s.npc_action(gs), Some(150));
            s.run(4);
            assert_eq!(s.m(gs).dir, 4);
            s.step();
            assert_eq!(s.npc_action(gs), Some(216));
            s = s.reloaded();
            s.run(30);
        }
        assert_eq!(s.npc_action(gs), Some(206));
        s.run(22);
        assert_eq!((s.sub(g), s.m(gs).dir), (OFFICER_GIVING_ORDERS, 0));
        s.step();
        assert_eq!(s.sub(g), OFFICER_GIVING_ORDERS_WAITING);
        assert_eq!(s.ai.npcs[g].until, s.t + 20);
        s.run(19);
        assert_eq!(s.sub(g), OFFICER_GIVING_ORDERS_WAITING);
        s.step();
        assert_eq!(s.main(g), SEEKING);
        assert_eq!(s.ai.seek_flags[&gs], SEEK_FLAG_LOOK_DIRECTED);
    }
}

#[test]
fn losing_a_hero_behind_a_wall_starts_the_directional_search_at_once() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    s.no_walls();
    let h = s.hero();
    s.stand(h);
    s.beside(h, gs, 110., s.forward(g));
    s.attack(g, h);
    assert!(s.sees(g, h) > 0.);
    let mid = s.ahead(g, 55.);
    s.ai.prisms.push(Prism::new(&wall(mid, (15., 0.), (0., 15.), 200.)));
    s.step();
    assert_eq!(s.main(g), SEEKING);
    assert_eq!(s.ai.seek_flags[&gs], SEEK_FLAG_LOST_ENEMY);
}

/// `0x42ca66..0x42cb8b`: he knows where an enemy behind him is; there is no time limit.
#[test]
fn soldier_runs_on_to_an_enemy_he_lost_behind_him() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    s.no_walls();
    let h = s.hero();
    s.stand(h);
    s.beside(h, gs, 110., s.forward(g));
    s.attack(g, h);
    let back = (s.m(gs).dir + 8) & 15;
    s.mover(gs).dir = back;
    let mid = off(s.feet_of(h), s.forward(g), 30.);
    s.ai.prisms.push(Prism::new(&wall(mid, (60., 0.), (0., 15.), 200.)));
    s.step();
    assert_eq!((s.main(g), s.npc(g).target), (ATTACKING, Some(h)));
    assert!(s.until(200, |s| s.sub(g) == SWORDFIGHT));
}

/// `0x42cc75..0x42cd2c`: only a hero is searched for.
#[test]
fn soldier_who_loses_a_merry_man_goes_back_to_duty() {
    let Some(mut s) = load(EMB01) else { return };
    let (a, g) = (s.npcs(|n| n.role == Role::Friendly && !n.ranged)[0], s.guards()[0]);
    let (fs, gs) = (s.sp(a), s.sp(g));
    s.hold_others(&[g]);
    s.no_walls();
    s.beside(fs, gs, 110., s.forward(g));
    s.attack(g, fs);
    let mid = s.ahead(g, 55.);
    s.ai.prisms.push(Prism::new(&wall(mid, (15., 0.), (0., 15.), 200.)));
    s.step();
    assert_eq!((s.main(g), s.npc(g).target), (DEFAULT, None));
}

#[test]
fn alerted_guard_loses_hero_searches_then_returns() {
    let Some(mut s) = load(H01) else { return };
    let g = s.npcs(|n| n.role == Role::Guard && !n.ranged && n.path.is_some())[0];
    let (gs, h) = (s.sp(g), s.hero());
    s.hold_others(&[g]);
    // Straight ahead of him no path leads to the hero; he would go back to duty at once.
    let reachable = |s: &Play| {
        let user = crate::scene::door_user(&s.actions, &s.ai, gs);
        plan(s.nav.as_ref().unwrap(), s.m(gs), s.feet_of(h), None, None, user).is_some()
    };
    assert!((0..16).any(|k| {
        s.beside(h, gs, 100.0, dir_vector(k));
        reachable(&s)
    }));
    s.attack(g, h);
    s.run(20);
    s.sprites[h].hidden = true;
    let home = |s: &mut Play| s.main(g) == DEFAULT && matches!(s.sub(g), ONPOST | ENROUTE | GOTOROUTE);
    let subs = s.subs(g, 4000, home);
    assert!(home(&mut s), "{subs:x?}");
    for want in [SEEKPOINT_WATCHING, SEEKPOINT_LOOKING_LEFT_OR_RIGHT] {
        assert!(subs.contains(&want), "{subs:x?}");
    }
}

#[test]
fn ranged_guard_retires_turns_and_shoots() {
    let gd = game_data!();
    let (mut s, g) = [H01, "H02_Not_EC", "H03_Der_MK"]
        .iter()
        .find_map(|m| {
            let s = play(&gd, m)?;
            let nav = s.nav.as_ref()?;
            let g = s.npcs(|n| n.ranged && n.role == Role::Guard).into_iter().find(|&i| {
                let (m, gp) = (s.m(s.sp(i)), s.pos(i));
                [(50.0, 40.0), (-120.0, 90.0)].iter().all(|&(d, min)| {
                    nav.resolve(s.ahead(i, d), Some(m.layer), 8).is_some_and(|(a, p)| {
                        dist(gp, p) > min
                            && nav.find_path_caps(m.area.unwrap(), gp, a, p, crate::nav::Caps::NPC).is_some()
                    })
                })
            })?;
            Some((s, g))
        })
        .expect("archer on open ground");
    s.no_walls();
    let (gs, h, f) = (s.sp(g), s.hero(), s.forward(g));
    s.stand(h);
    s.hold_others(&[g]);
    s.beside(h, gs, 50.0, f);
    s.attack(g, h);
    let (mut retired, mut shot, mut hit) = (false, false, false);
    let done = s.until(300, |s| {
        retired |= s.sub(g) == ARCHER_RETIRE;
        for e in s.drain_action_events() {
            shot |= matches!(e, ActionEvent::ArrowShot { by, target, .. } if by == gs && target == h);
            hit |= matches!(e, ActionEvent::Hit { target, source: Some(src), .. } if target == h && src == gs);
        }
        retired && shot && hit
    });
    assert!(done, "retired {retired}, shot {shot}, hit {hit}, sub {}", sub::name(s.sub(g)));
}

/// Detection times follow the decoded meter (`FUN_00487d00`, `FUN_00488f60`, `FUN_00489680`): per tick
/// `floor(V × 2 × s / 100)` with `s` = distance score × movement (idle 1, walk 3, run 20) or × 0.5 crouched;
/// `EVENT-SEES-SHADOW` once the meter is ≥ 100 and `EVENT-VIEW` at 1000.
#[test]
fn guard_detection_times_match_game_formula() {
    const FRONT: Vec2 = (1.0, 0.0);
    if test_game_data().is_none() {
        return;
    }
    // Is `at` the tick at which the meter reaches `level`?
    let on_time = |at: Option<u64>, level: f32, value: f32| at.unwrap().abs_diff((level / value).ceil() as u64) <= 1;
    for mission in [H01, "H03_Der_MK"] {
        for (d, gait) in [(100.0, Gait::Stand), (150.0, Gait::Walk), (150.0, Gait::Run)] {
            let Sighting { score, value, shadow, detected, heard } = sighting(mission, gait, d, FRONT, 1100).unwrap();
            let case = format!("{mission} {gait:?}: {score}, {value}/tick, shadow {shadow:?}, detected {detected:?}");
            assert!(score > 0.5 && value >= 1.0, "{case}");
            if heard {
                // HEARDSTEPS is main state 3, and a guard in a state > 2 posts EVENT-VIEW on the first
                // non-zero sum (`FUN_004887a0`), before the meter fills.
                assert!(detected.unwrap() <= (METER_VIEW / value).ceil() as u64 + 1, "{case}");
                continue;
            }
            assert!(on_time(detected, METER_VIEW, value), "{case}");
            // The shadow test reads the meter of the previous tick.
            assert!(value >= METER_SHADOW || on_time(shadow.map(|t| t - 1), METER_SHADOW, value), "{case}");
        }
        // Inside 60 px the score is 1.
        let near = sighting(mission, Gait::Crouch, 50.0, FRONT, 1100).unwrap();
        assert!(near.score == 1.0 && near.value > 0.0 && on_time(near.detected, METER_VIEW, near.value), "{mission}");
        let far = sighting(mission, Gait::Crouch, 150.0, FRONT, 600).unwrap();
        if far.value > 0.0 {
            assert!(on_time(far.detected, METER_VIEW, far.value) && far.detected > near.detected, "{mission}");
        } else {
            assert_eq!(far.detected, None, "{mission}");
        }
        for gait in [Gait::Stand, Gait::Walk] {
            let s = sighting(mission, gait, 120.0, (-1.0, 0.0), 400).unwrap();
            assert_eq!((s.score, s.shadow, s.detected), (0.0, None, None), "{mission} {gait:?} behind him");
        }
    }
}

#[test]
fn only_an_arrow_impact_gets_the_arrow_bark() {
    for ty in [nt::PURSE, nt::NET_LANDING, nt::SCRIPT_400, nt::ARROW_IMPACT] {
        let Some((mut s, g, gs)) = lone_guard() else { return };
        let pos = s.ahead(g, -40.0);
        s.event(g, QueuedEvent::Noise { pos, ty, radius: 200.0 });
        assert_eq!(s.sub(g), WONDERING_WATCHING);
        let arrow = s.ai.radio_barks.iter().any(|b| b.sprite == gs && b.bark == BARK_ARROW);
        assert_eq!(arrow, ty == nt::ARROW_IMPACT, "noise {ty}");
    }
}

/// Use the open ground from lone_guard, with a real H01 soldier of the desired profile.
fn coin_guard(takes: bool) -> Option<(Play, usize, usize)> {
    let (mut s, orig, sp) = lone_guard()?;
    let g = s.guards().into_iter().find(|&j| s.soldier_takes_money(s.sp(j)) == takes).unwrap();
    let gs = s.sp(g);
    let (pos, area, layer, dir) = (s.pos(orig), s.m(sp).area, s.m(sp).layer, s.m(sp).dir);
    s.hold_others(&[g]);
    s.free(g);
    s.put(gs, pos, area, layer);
    s.mover(gs).dir = dir;
    s.post(g);
    Some((s, g, gs))
}

#[test]
fn purse_turns_a_guard_then_he_collects_the_scatter_without_returning_to_post() {
    let Some((mut s, g, gs)) = coin_guard(true) else { return };
    let at = s.ahead(g, 120.0);
    let dir = s.m(gs).dir;
    s.mover(gs).dir = (dir + 8) % 16;
    let z = s.height(gs);
    s.actions.stimuli.heard.push(Heard {
        pos: at, z, radius: crate::actions::PURSE_RADIUS, source: NOBODY, kind: HeardKind::Purse, to: None,
    });
    s.step();
    assert_eq!(s.sub(g), WONDERING_WATCHING);
    // Half a turn, one sector a tick (`0x55f0f0`).
    s.run(7);
    assert_ne!(s.m(gs).dir, dir);
    s.step();
    assert_eq!(s.m(gs).dir, dir);
    assert!(s.ai.radio_barks.is_empty());
    let money = s.actions.npcs[&gs].money;
    for d in [140.0, 120.0, 110.0, 100.0, 90.0] {
        let p = s.ahead(g, d);
        s.lay(Prop::Coin, p);
    }
    assert!(s.until(4, |s| s.sub(g) == MONEY_REACTIONTIME));
    assert_eq!(s.ai.npcs[g].until - s.t, 30);
    assert_eq!(s.ai.npcs[g].known.len(), 5);
    s.run(30);
    assert_eq!(s.sub(g), APPROACHING_MONEY);
    assert!(s.until(200, |s| s.sub(g) == TAKING_MONEY));
    assert_eq!(s.sprites[gs].anim, ids::SEARCH_BODY);
    assert_eq!(s.actions.npcs[&gs].money, money);
    let mut s = s.reloaded();
    assert!(s.until(500, |s| {
        assert_eq!(s.main(g), WONDERING);
        s.actions.items.coins.is_empty()
    }));
    assert_eq!(s.actions.npcs[&gs].money, money + 50);
    assert!(s.until(300, |s| s.sub(g) == ONPOST));
}

#[test]
fn h01_guards_race_for_a_thrown_purse_and_only_credit_each_coin_once() {
    let Some((mut s, g, gs)) = coin_guard(true) else { return };
    let j = s.guards().into_iter().find(|&j| j != g && s.soldier_takes_money(s.sp(j))).unwrap();
    let js = s.sp(j);
    let h = s.named("RobinHood");
    s.sprites[h].hidden = false;
    s.stand(h);
    s.ai.set_invisible(h, true);
    let f = s.forward(g);
    s.beside(h, gs, 120.0, back(f));
    s.beside(js, gs, 16.0, left(f));
    s.free(j);
    s.post(j);
    let money = |s: &Play| s.actions.npcs[&gs].money + s.actions.npcs[&js].money;
    let before = money(&s);
    let at = s.ahead(g, 140.0);
    s.order_at(h, Order::ThrowPurse, at).unwrap();
    let mut ran = false;
    let mut took = [false; 2];
    let mut approached = [false; 2];
    s.until(600, |s| {
        for (k, guard) in [g, j].into_iter().enumerate() {
            approached[k] |= s.sub(guard) == APPROACHING_MONEY;
            ran |= s.sub(guard) == RUNNING_FOR_MONEY;
            took[k] |= s.sub(guard) == TAKING_MONEY;
        }
        assert!(!s.ai.radio_barks.iter().any(|b| b.bark == BARK_ARROW));
        money(s) == before + 50
    });
    assert_eq!(approached, [true; 2]);
    assert!(ran);
    assert_eq!(took, [true; 2]);
    assert_eq!(money(&s), before + 50);
    assert!(s.actions.items.coins.is_empty());
}

#[test]
fn coin_sight_and_refusal_follow_the_soldier_profile() {
    let Some((mut s, g, gs)) = coin_guard(false) else { return };
    s.actions.set_soldier_rank(gs, 1);
    let behind = s.ahead(g, -100.0);
    s.lay(Prop::Coin, behind);
    s.run(60);
    assert_eq!(s.sub(g), ONPOST);
    let at = s.ahead(g, 100.0);
    s.lay(Prop::Coin, at);
    // Not before the meter is full: 80 × distance score a tick (`0x4894f8`), 1000 at 13 or later.
    s.run(12);
    assert!(s.sub(g) == ONPOST && s.npc(g).object_meter > 500.0);
    assert!(s.until(8, |s| s.sub(g) == MONEY_REACTIONTIME));
    assert_eq!(s.ai.npcs[g].until - s.t, 60);
    s.run(60);
    assert!(s.ai.radio_barks.iter().any(|b| b.sprite == gs && b.bark == 41));
    assert_eq!(s.main(g), DEFAULT);
    assert_eq!(s.actions.items.coins.len(), 2);
}

/// Item stimuli (`Actions::stimuli.heard`, `FUN_00433830`): a purse landing in earshot makes a posted guard look
/// at it for 50 ticks and no more; a whistle only turns the head of a soldier without curiosity, but a
/// curious one goes and searches around the spot; a whistle beyond 400 px is not heard; an apple only
/// blinds the guard it hit.
#[test]
fn guards_react_to_item_stimuli() {
    use crate::actions::{PURSE_RADIUS, WHISTLE_RADIUS};
    let hear = |s: &mut Play, g, d, radius, kind, to| {
        let (pos, z) = (s.ahead(g, d), s.height(s.sp(g)));
        s.actions.stimuli.heard.push(Heard { pos, z, radius, source: NOBODY, kind, to });
        pos
    };
    let Some((mut s, g, _)) = lone_guard() else { return };
    let post = s.pos(g);
    hear(&mut s, g, 100.0, PURSE_RADIUS, HeardKind::Purse, None);
    let mut watched = 0;
    s.until(300, |s| {
        watched += u32::from(s.state(g) == (WONDERING, WONDERING_WATCHING));
        assert!(dist(s.pos(g), post) < 5.0);
        false
    });
    assert!((45..=55).contains(&watched) && s.sub(g) == ONPOST, "{watched}");

    for curiosity in [0, 60] {
        let (mut s, g, gs) = lone_guard().unwrap();
        s.actions.set_soldier_curiosity(gs, curiosity);
        let at = hear(&mut s, g, 150.0, WHISTLE_RADIUS, HeardKind::Whistle, None);
        let (mut subs, mut closest) = (Vec::new(), f32::MAX);
        s.until(3000, |s| {
            note(&mut subs, s.sub(g));
            closest = closest.min(dist(s.pos(g), at));
            s.sub(g) == ONPOST
        });
        if curiosity == 0 {
            assert_eq!(subs, [SEEKING_JUST_WATCHING, SEEKING_JUST_WATCHING_SIDEWARDS, ONPOST]);
            assert!(closest > 100.0);
        } else {
            assert_eq!(subs[..2], [HEARD_WHISTLING, WATCHING_WHISTLING]);
            assert!(subs.contains(&SEEKPOINT) && closest < 100.0, "{subs:x?}, {closest}");
        }
    }

    let (mut s, g, gs) = lone_guard().unwrap();
    hear(&mut s, g, -450.0, WHISTLE_RADIUS, HeardKind::Whistle, None);
    assert_eq!(s.subs(g, 20, |_| false), [ONPOST]);

    hear(&mut s, g, 150.0, 0.0, HeardKind::Apple, Some(gs + 1));
    s.step();
    assert_eq!(s.sub(g), ONPOST);
    let from = hear(&mut s, g, 150.0, 0.0, HeardKind::Apple, Some(gs));
    s.step();
    assert_eq!(s.state(g), (WONDERING, APPLE_SAUCE_IN_THE_VISOR));
    assert!(s.npc(g).sight_regrow().is_some_and(|r| r < 30));
    s.run(68);
    assert_eq!((s.sub(g), s.npc(g).sight_regrow()), (ONPOST, None), "sees again");
    assert!(dist(s.npc(g).last_seen, from) < 1.0);
}

#[test]
fn dynamic_los_toggled_patch_and_moving_cart() {
    // H01: TUPO[2] (closed gate) enables its first WOAW list, obstacle 462, while inactive; activation disables
    // it (`FUN_0054fe50(on)`: first list = `!on`). The obstacle is moved between an open guard and a hero.
    const GATE: usize = 462;
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    assert!(!s.is_patch_active(2) && s.world.patches.is_obstacle_enabled(GATE));
    let (h, f, mid, z) = (s.hero(), s.forward(g), s.ahead(g, 60.0), s.height(gs));
    s.stand(h);
    let across = (f.1 * 60.0, -f.0 * 60.0 / Y_STRETCH);
    let along = (f.0 * 5.0, f.1 * 5.0 / Y_STRETCH);
    s.ai.prisms[GATE] = Prism::new(&wall((mid.0, mid.1 + z), across, along, z + 200.0));
    s.beside(h, gs, 120.0, f);
    assert_eq!(s.sees(g, h), 0.0);
    assert!(s.set_patch_active(2, true, 1));
    assert!(s.sees(g, h) > 0.0);
    assert!(s.set_patch_active(2, false, 2));
    assert_eq!(s.sees(g, h), 0.0);

    let mut s = load(EMB01).unwrap();
    s.no_walls();
    let (g, h) = (s.guards()[0], s.hero());
    let gs = s.sp(g);
    s.stand(h);
    let at = s.world.carts.carts[0].pos;
    let cart = &mut s.world.carts.carts[0];
    if cart.base_obstacles.is_empty() {
        cart.base_obstacles.push(wall(cart.initial_pos, (30.0, 0.0), (0.0, 30.0), 120.0));
    }
    for (sprite, d) in [(gs, 80.0), (h, -80.0)] {
        let m = s.mover(sprite);
        (m.pos, m.area, m.crouched) = (off(at, (0.0, 1.0), d), None, false);
    }
    s.mover(gs).dir = 0;
    assert_eq!(s.sees(g, h), 0.0);
    for t in 1..=60 {
        let Play { s, .. } = &mut s;
        s.world.carts.step(t, &mut s.sprites);
    }
    assert!(dist(s.world.carts.carts[0].pos, at) > 80.0);
    assert!(s.sees(g, h) > 0.0, "the cart has rolled past");
}

/// Meter after one recomputed tick of looking at hero `h`, who stands at `pos` 100 px in front of `g` in pose `anim`.
fn meter_after_a_look(s: &mut Play, g: usize, h: usize, pos: Vec2, layer: u16, anim: u16) -> f32 {
    let gs = s.sp(g);
    for (sprite, at) in [(gs, off(pos, (0.0, 1.0), 100.0)), (h, pos)] {
        let m = s.mover(sprite);
        (m.pos, m.area, m.layer, m.crouched, m.running, m.next) = (at, None, layer, false, false, 0);
        m.path.clear();
    }
    s.mover(gs).dir = 0;
    s.sprites[h].anim = anim;
    s.set(g, DEFAULT, ONPOST);
    (s.npc(g).meter, s.npc(g).head) = (0.0, 0.0);
    s.ai(|ai, s| {
        ai.sight_cache.clear();
        let sample_tick = u64::from(ai.actor_id(s, g));
        ai.perceive(s, g, &[ai.hero_stimulus(s, h, 0)], sample_tick);
    });
    s.npc(g).meter
}

/// `FUN_00489680` (`0x48997b..0x489acc`): no `HIRN/BUSH` ×0.25 factor and no ×4 carry multiplier exist in
/// `Game.exe`; sword stance (`{7, 10, 11}`, incl. parries 76..=79 and finish 100) gets ×1.5, bow stance
/// (`{4, 5, 6}`) gets ×2.0, carry idle (`186`, `+0x144 = 0`) gets ×1.0.
#[test]
fn bush_stance_and_carry_multipliers() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    s.no_walls();
    let (h, bush, open) = (s.hero(), s.world.bushes.bushes[0], (100.0, 100.0));
    let (bp, layer) = ((bush.x as f32, bush.y as f32), bush.layer);
    assert!(s.is_in_bush(bp, Some(layer)) && !s.is_in_bush(open, Some(layer)));
    let idle = meter_after_a_look(&mut s, g, h, open, layer, STAND);
    assert!(idle >= 20.0, "{idle}");
    assert_eq!(meter_after_a_look(&mut s, g, h, bp, layer, STAND), idle);
    let [ready, strike, parry, finish, bow] = [54, ids::SWORD_STRIKE_FIRST, 76, 100, ids::BOW_SHOOT]
        .map(|anim| meter_after_a_look(&mut s, g, h, open, layer, anim));
    assert_eq!(ready, strike);
    assert_eq!(ready, parry);
    assert_eq!(ready, finish);
    assert!((strike - (idle * 1.5).floor()).abs() <= 2.0 && strike < bow && bow >= idle * 2.0, "{strike}, {bow}");
    s.actions.heroes.get_mut(&h).unwrap().carrying = Some(gs);
    assert_eq!(meter_after_a_look(&mut s, g, h, open, layer, STAND), idle);
}

/// `FUN_00488f60`: side-1 PC sight recomputes every 2 ticks (`(tick + id) & 1 == 0`) and reuses cached
/// `item+0x10` on the other tick; tracking or `alert_level != 0` forces recompute every tick (`0x488fd9`).
#[test]
fn perception_recompute_cadence_and_cache() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    s.no_walls();
    let (h, pos) = (s.hero(), (100.0, 100.0));
    let layer = s.m(h).layer;
    let even_tick = s.ai(|ai, s| u64::from(ai.actor_id(s, g)));
    for (sprite, at) in [(gs, off(pos, (0.0, 1.0), 100.0)), (h, pos)] {
        let m = s.mover(sprite);
        (m.pos, m.area, m.layer, m.crouched, m.running, m.next) = (at, None, layer, false, false, 0);
        m.path.clear();
    }
    s.mover(gs).dir = 0;
    s.sprites[h].anim = STAND;
    s.set(g, DEFAULT, ONPOST);
    (s.npc(g).meter, s.npc(g).head) = (0.0, 0.0);
    s.ai.sight_cache.clear();
    // On an odd tick with empty cache, no sample is taken yet.
    s.ai(|ai, s| ai.perceive(s, g, &[ai.hero_stimulus(s, h, 0)], even_tick + 1));
    assert_eq!(s.npc(g).meter, 0.0);
    // On the even tick, sight is computed and cached.
    s.ai(|ai, s| ai.perceive(s, g, &[ai.hero_stimulus(s, h, 0)], even_tick));
    let first = s.npc(g).meter;
    assert!(first >= 20.0, "{first}");
    // Move hero behind the guard on the odd tick: cached `item+0x10` is still added once before clearing.
    s.mover(h).pos = off(pos, (0.0, 1.0), 200.0);
    s.ai(|ai, s| ai.perceive(s, g, &[ai.hero_stimulus(s, h, 0)], even_tick + 1));
    assert_eq!(s.npc(g).meter, first * 2.0);
    // Next even tick recomputes and sees nothing (cache cleared).
    s.ai(|ai, s| ai.perceive(s, g, &[ai.hero_stimulus(s, h, 0)], even_tick + 2));
    assert_eq!(s.npc(g).meter, first * 2.0);
    // With alert > 0 (WONDERING, not UNDER_NET), recompute is forced even on odd ticks.
    s.mover(h).pos = pos;
    s.set(g, WONDERING, WONDERING_WATCHING);
    s.npc(g).meter = 0.0;
    s.ai(|ai, s| ai.perceive(s, g, &[ai.hero_stimulus(s, h, 0)], even_tick + 1));
    assert_eq!(s.npc(g).meter, first);
}

/// `FUN_0047ef70`: special movement orders 187 (carry walk), 201 (leg-up walk), 305 (shield walk) and
/// held scripted poses (`NULL` order `0x11b`) are silent; stale sword/strangle/finish anims do not emit 200 px.
#[test]
fn hero_stimulus_silent_for_special_movement_and_scripted_poses() {
    let Some((mut s, _, gs)) = guard_in(H01) else { return };
    let h = s.hero();
    // Stale sword / strangle / finish anims without an active Hero::action fall back to idle (15 px).
    for anim in [59u16, 76, 96, 100] {
        s.sprites[h].anim = anim;
        s.sprites[h].anim_hold = false;
        let noise = s.ai(|ai, s| ai.hero_stimulus(s, h, 0).noise);
        assert_eq!(noise, 15.0, "stale anim {anim}");
    }
    // Held scripted pose (no RHorder -> 0x11b) is silent.
    s.sprites[h].anim = STAND;
    s.sprites[h].anim_hold = true;
    assert_eq!(s.ai(|ai, s| ai.hero_stimulus(s, h, 0).noise), 0.0);
    s.sprites[h].anim_hold = false;
    // Moving while carrying a body (order 187) is silent instead of regular walk noise.
    let at = s.feet_of(h);
    s.mover(h).path = vec![crate::nav::PathPoint { pos: (at.0 + 40.0, at.1), area: 0, layer: 0, link: None }];
    s.mover(h).next = 0;
    s.actions.heroes.get_mut(&h).unwrap().carrying = Some(gs);
    assert_eq!(s.ai(|ai, s| ai.hero_stimulus(s, h, 0).noise), 0.0);
    s.actions.heroes.get_mut(&h).unwrap().carrying = None;
    // Shield walk anim (order 305) and leg-up walk (order 201) are silent.
    for anim in [crate::actions::ids::LEGUP_WALK, crate::actions::shield::SHIELD_WALK_FWD] {
        s.sprites[h].anim = anim;
        assert_eq!(s.ai(|ai, s| ai.hero_stimulus(s, h, 0).noise), 0.0, "anim {anim}");
    }
}

/// `0x42bd52..0x42bdb1` & `0x4351be..0x435309`: menacing re-checks every 20 ticks while target is KO & < 100 px,
/// and `script_state` matches `human+0x658` (0 NONE/DEFAULT/UNDER_NET, 1 WONDERING/SEEKING/MENACING/FLEEING, 2 ATTACKING).
#[test]
fn menacing_rechecks_every_20_ticks_and_script_alert_matches_binary() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    s.hold_others(&[g]);
    let h = s.hero();
    let f = s.forward(g);
    s.beside(h, gs, 30.0, f);
    // Check script_state mapping across main/sub states.
    for (main, sub, expected_alert) in [
        (NONE, SLEEPING_NAPPING, 0),
        (DEFAULT, ONPOST, 0),
        (DEFAULT, LOOKING_SHADOW, 0),
        (WONDERING, UNDER_NET, 0),
        (WONDERING, WONDERING_WATCHING, 1),
        (SEEKING, SEEKPOINT, 1),
        (MENACING, MENACING_PC_IN_COMA, 1),
        (FLEEING, RUN_TO_ALERT_SOLDIERS, 1),
        (ATTACKING, SWORDFIGHT, 2),
    ] {
        s.set(g, main, sub);
        assert_eq!(s.ai.script_state(gs), Some((expected_alert, i32::from(main))), "{main}/{sub}");
    }
    // Menacing holds indefinitely beyond 100 ticks while KO hero stays within 100 px.
    let hero = s.actions.heroes.get_mut(&h).unwrap();
    hero.state = Some(crate::actions::NpcState::KnockedOut { until: u64::MAX });
    hero.ko_meter = crate::actions::KO_METER_MAX;
    hero.health = 50;
    s.attack(g, h);
    s.run(140);
    assert_eq!(s.state(g), (MENACING, MENACING_PC_IN_COMA));
    // Moving the KO hero >= 100 px away ends menacing on the next 20-tick check.
    s.beside(h, gs, 120.0, f);
    assert!(s.until(25, |s| s.sub(g) != MENACING_PC_IN_COMA));
}

#[test]
fn known_clears_for_recycled_items_and_renetted_redowned_comrades() {
    let Some(mut s) = load("H02_Not_EC") else { return };
    let g = s
        .guards()
        .into_iter()
        .find(|&i| {
            let (v, at) = (s.ai.view(&s, i), s.ahead(i, 45.0));
            (1..100).contains(&s.actions.npcs[&s.sp(i)].ale_drunk)
                && s.m(s.sp(i)).layer == 0
                && s.nav.as_ref().unwrap().locate(at, Some(0)).is_some()
                && v.sees_point(&s.ai.prisms, |_| true, &[], [at.0, at.1, 30.0], v.range).is_some()
        })
        .unwrap();
    let (gs, at, tuck) = (s.sp(g), s.ahead(g, 45.0), s.named("Friar Tuck"));
    s.hold_others(&[g]);
    s.post(g);
    s.sprites[tuck].hidden = true;
    let first = s.lay(Prop::Ale, at);
    assert!(s.until(400, |s| s.actions.items.ales.is_empty() && s.main(g) == DEFAULT));
    let drunk = s.actions.npcs[&gs].drunk;
    assert!(drunk > 0 && !s.npc(g).known.contains(&first));
    assert_eq!(s.lay(Prop::Ale, at), first);
    assert!(s.until(400, |s| s.actions.items.ales.is_empty()));
    assert!(s.actions.npcs[&gs].drunk > drunk);

    // The guard turns to his comrade on a new post where he stands.
    let face = |s: &mut Play, g: usize, bs: usize| {
        let gs = s.sp(g);
        let (b, m) = (s.feet_of(bs), s.mover(gs));
        m.path.clear();
        (m.next, m.dir) = (0, dir_from_vector(b.0 - m.pos.0, b.1 - m.pos.1));
        s.post(g);
        assert!(!s.npc(g).known.contains(&bs));
    };
    let (mut s, g, gs) = lone_guard().unwrap();
    s.no_walls();
    let (bs, f) = (s.sp(s.other_guard(&[g])), s.forward(g));
    s.beside(bs, gs, 100.0, f);
    for round in 1..=2 {
        s.hit(bs, 0, 1000);
        assert!(s.knocked_out(bs));
        let woke = s.until(10_000, |s| s.npc_state(bs) == Some(NpcState::Active) && s.main(g) == DEFAULT);
        assert!(woke, "round {round}");
        face(&mut s, g, bs);
    }

    let (mut s, g, gs) = guard_in("H02_Not_EC").unwrap();
    s.no_walls();
    let (st, f) = (s.named("Stuteley"), s.forward(g));
    let b = s.guards().into_iter().find(|&i| i != g && !s.actions.npcs[&s.sp(i)].armoured && !rides(&s, s.sp(i)));
    let bs = s.sp(b.unwrap());
    s.sprites[st].hidden = true;
    s.beside(bs, gs, 100.0, f);
    s.beside(st, bs, 120.0, back(f));
    let (post, layer) = (s.pos(g), s.m(gs).layer);
    for round in 1..=2 {
        let at = s.feet_of(bs);
        s.order_at(st, Order::ThrowNet, at).unwrap();
        assert!(s.until(500, |s| s.net_of(bs).is_some()), "round {round}: not caught");
        assert!(s.until(500, |s| s.net_of(bs).is_none() && s.main(g) == DEFAULT), "round {round}: not freed");
        // The ready run can leave the rescuer inside the next throw's radius.
        // Restore the original separation so only the intended victim is caught.
        s.place(gs, post, layer);
        face(&mut s, g, bs);
    }
}

#[test]
fn unreachable_items_and_bodies_are_left_alone() {
    let Some((mut s, g, gs)) = guard_in("H02_Not_EC") else { return };
    s.no_walls();
    s.hide_heroes();
    let far = (-9000.0, -9000.0);
    let mind = |s: &mut Play, main, sub, what| {
        s.set(g, main, sub);
        (s.npc(g).until, s.npc(g).body, s.npc(g).last_seen) = (s.t + 1, Some(what), far);
    };
    let has = |s: &Play| (s.actions.npcs[&gs].drunk, s.actions.npcs[&gs].money);
    let before = has(&s);
    for (prop, reaction) in [(Prop::Ale, ALE_REACTIONTIME), (Prop::Coin, MONEY_REACTIONTIME)] {
        let item = s.lay(prop, far);
        mind(&mut s, WONDERING, reaction, item);
        s.run(10);
        assert_eq!((has(&s), s.main(g)), (before, DEFAULT), "{prop:?}");
        assert!(s.item_present(item), "{prop:?}");
    }
    let bs = s.sp(s.other_guard(&[g]));
    s.hit(bs, 0, 1000);
    (s.mover(bs).pos, s.mover(bs).area) = (far, None);
    s.sprites[bs].pos = s.m(bs).feet();
    mind(&mut s, SEEKING, BODY_REACTIONTIME, bs);
    s.run(20);
    assert!(s.knocked_out(bs));
    // The search spot cannot be reached either: it is skipped (`0x42cdc8`) and the guard goes back.
    assert_eq!((s.main(g), s.npc(g).body), (DEFAULT, None));
}

#[test]
fn civilian_does_not_alert_a_busy_guard() {
    for case in 0..3 {
        let Some(mut s) = load(H01) else { return };
        let (civ, g, h) = (s.npcs(|n| n.role == Role::Civilian)[0], s.guards()[0], s.hero());
        let (cs, gs) = (s.sp(civ), s.sp(g));
        s.hold_others(&[civ, g]);
        s.hide_heroes();
        let (gp, layer) = (s.pos(g), s.m(gs).layer);
        s.place(cs, (gp.0 + 10.0, gp.1), layer);
        s.set(civ, FLEEING, RUN_TO_ALERT_SOLDIERS);
        (s.npc(civ).target, s.npc(civ).last_seen) = (Some(gs), (gp.0 + 100.0, gp.1));
        s.free(g);
        s.set(g, DEFAULT, ONPOST);
        match case {
            0 => {
                s.sprites[h].hidden = false;
                s.fight(g, h, 0);
            }
            1 => {
                s.ai.set_lock(gs, LockOwner::Script, true);
                s.npc(g).sub = SCRIPT_DRIVEN;
            }
            _ => s.hit(gs, 0, 1000),
        }
        s.step();
        assert!(matches!(s.sub(civ), RUN_TO_DOOR | FLEEING_PANIC), "case {case}: {:#x}", s.sub(civ));
        assert_ne!(s.sub(g), SEEKING_COMBAT_ALERT_REACTIONTIME, "case {case}");
        assert!(case > 0 || s.main(g) == ATTACKING);
    }
}

#[test]
fn ai_detours_around_script_repulsive_point() {
    let gd = game_data!();
    // A guard with 140 free px in some direction and room beside the middle of that way.
    let (mut s, g, start, dest, mid) = [H01, "H02_Not_EC", EMB01]
        .iter()
        .find_map(|m| {
            let s = play(&gd, m)?;
            let nav = s.nav.as_ref()?;
            let (g, start, dest, mid) = s.guards().into_iter().find_map(|g| {
                let m = s.m(s.sp(g));
                let (area, start) = (&nav.areas[m.area?], m.pos);
                let free = |a: Vec2, b: Vec2| area.point_free(b, nav.half) && area.segment_free(a, b, nav.half);
                if area.lift != 0 || !area.point_free(start, nav.half) {
                    return None;
                }
                [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)].into_iter().find_map(|(x, y): Vec2| {
                    let at = |d: f32, side: f32| (start.0 + x * d - y * side, start.1 + y * d + x * side);
                    let room = |side| free(start, at(70.0, side)) && area.segment_free(at(70.0, side), at(140.0, 0.0), nav.half);
                    (free(start, at(140.0, 0.0)) && (room(-46.0) || room(46.0)))
                        .then_some((g, start, at(140.0, 0.0), at(70.0, 0.0)))
                })
            })?;
            Some((s, g, start, dest, mid))
        })
        .expect("a guard with room for a detour");
    let gs = s.sp(g);
    // Debut marks a covered pit for PCs only. Once uncovered it also repels NPCs.
    s.repulsive_points = vec![(mid, 30.0, 1.0, 1)];
    s.npc(g).main = DEFAULT;
    assert!(s.ai(|ai, s| ai.go(s, g, dest, false)));
    assert_eq!(s.m(gs).path.len(), 2);
    s.mover(gs).path.clear();
    s.repulsive_points.push((mid, 30.0, 1.0, 2 | 4));
    assert!(s.ai(|ai, s| ai.go(s, g, dest, false)));
    let path = &s.m(gs).path;
    assert!(path.len() >= 3, "{path:?}");
    for p in &path[1..path.len() - 1] {
        assert!((p.pos.0 - mid.0).hypot(p.pos.1 - mid.1) >= 30.0, "{p:?}");
    }

    // A charge ignores the zones.
    let m = s.mover(gs);
    m.path.clear();
    (m.pos, m.next, m.climb.transit) = (start, 0, None);
    s.npc(g).main = ATTACKING;
    assert!(s.ai(|ai, s| ai.go(s, g, dest, true)));
    assert_eq!(s.m(gs).path.len(), 2);
}

#[test]
fn dark_lit_zone_extends_night_sight_range() {
    use crate::formats::level::{DarkZone, Level};
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");
    // Lamp curve `0x48e050..0x48e2ca` and blend towards the day range.
    for (d, light) in [(9.0, 1.0), (60.0, 0.75), (111.0, 0.5)] {
        near(perception::lamp_light(d), light);
    }
    let mut lv = Level::default();
    lv.dark_zones.push(DarkZone { layer: 0, poly: vec![(0, 0), (40, 0), (40, 40), (0, 40)], modes: 4 });
    // The last two: a lamp of another mode, a lamp behind a wall.
    for (x, mode, seen, reach) in
        [(20.0, 4, true, 400.0), (80.0, 4, true, 350.0), (140.0, 4, true, 300.0), (20.0, 2, true, 300.0), (20.0, 4, false, 300.0)]
    {
        let probes = [(x, 20.0), (x + 500.0, 20.0), (x - 500.0, 20.0)];
        near(perception::lit_effective_range(&probes, perception::lamps(&lv, mode, 0), |_| seen, 300.0, 400.0), reach);
    }
    near(perception::plane_reach(50.0, 30.0), 40.0);
    assert_eq!(perception::plane_reach(5.0, 45.0), 0.0);

    // A real night mission (`S04_Der_EC` / `H05_Lin_EC`): the lamp lies at the middle probe of the guard's cone
    // (half the reach), the hero in the dark 340 ground px ahead of him.
    let gd = game_data!();
    let find = |s: &Play| {
        let nav = s.nav.as_ref()?;
        let g = s.guards().into_iter().find(|&g| s.m(s.sp(g)).layer == 0)?;
        let zones = s.level.dark_zones.iter().filter(|z| z.layer == 0 && z.modes & s.mission.mode != 0 && !z.poly.is_empty());
        zones.flat_map(|z| (0..16u8).map(move |dir| (z, dir))).find_map(|(z, dir)| {
            let n = z.poly.len() as f32;
            let c = z.poly.iter().fold((0.0, 0.0), |c, p| (c.0 + p.0 as f32 / n, c.1 + p.1 as f32 / n));
            let (x, y) = (f32::from(dir) * std::f32::consts::TAU / 16.0).sin_cos();
            let at = (c.0 - x * 148.0, c.1 + y * 148.0);
            let hero = off(at, (x, -y), 340.0);
            let flat = |p| nav.locate(p, Some(0)).is_some_and(|a| !s.ai.area_prism.contains_key(&a));
            let clear = |p: Vec2, z| {
                let eye = [at.0, at.1, EYE_STANDING];
                perception::line_of_sight(&s.ai.prisms, |_| true, &[], eye, [p.0, p.1, z])
            };
            let ok = point_in_poly(&z.poly, c.0, c.1) && [at, hero, c].into_iter().all(flat);
            (ok && clear(hero, TARGET_HEIGHT) && clear(c, 0.1)).then_some((g, at, hero, dir))
        })
    };
    let (mut s, (g, at, hero, dir)) = missions(&gd)
        .iter()
        .filter_map(|m| play(&gd, m))
        .filter(|s| s.mission.mode & 6 != 0)
        .find_map(|s| find(&s).map(|f| (s, f)))
        .expect("a lamp in the cone of a guard with 340 px of clear view");
    let (gs, h) = (s.sp(g), s.hero());
    for (sprite, pos) in [(gs, at), (h, hero)] {
        let area = s.nav.as_ref().unwrap().locate(pos, Some(0));
        let m = s.mover(sprite);
        (m.pos, m.area, m.layer, m.crouched) = (pos, area, 0, false);
    }
    s.mover(gs).dir = dir;
    s.sprites[h].hidden = false;
    (s.npc(g).head, s.npc(g).tracking) = (0.0, false);
    assert!(s.sees(g, h) > 0.0, "{}", s.mission_name);
    s.level.dark_zones.clear();
    assert_eq!(s.sees(g, h), 0.0, "{}", s.mission_name);
}

/// Guard 109 of H01 and Robin with the sword 30 px from him, both fighting on by themselves.
fn sword_duel() -> Option<(Play, usize, usize)> {
    let mut s = load(H01)?;
    let (g, gs, h) = (s.ai.npc_of(109)?, 109, s.named("RobinHood"));
    s.hold_others(&[g]);
    s.actions.auto_continue_melee = true;
    s.beside(h, gs, 30.0, (1.0, 0.0));
    s.order_action(h, Order::Sword, gs).unwrap();
    Some((s, gs, h))
}

#[test]
fn normal_strikes_require_positive_scores_and_wide_strikes_need_two_hits() {
    let Some((mut s, guard, h)) = sword_duel() else { return };
    let i = s.ai.npc_of(guard).unwrap();
    let mut foe = Melee { h, skill: 100, drunk: 0 };
    s.ai(|ai, scene| {
        assert_eq!(ai.pick_strike(scene, i, &foe, &[0]), Some(0));
        ai.strike_fatigue.insert(guard, [200; 9]);
        assert_eq!(ai.pick_strike(scene, i, &foe, &[0]), None);
        assert_eq!(ai.strike_fatigue[&guard][0], 190);
        foe.drunk = 90;
        foe.skill = 0;
        assert!(!foe.permits(0) && foe.permits(7));
        assert_eq!(ai.pick_strike(scene, i, &foe, &[7, 8]), None);
    });
}

/// The sword-stance turn taking (`FUN_0047dc00`) lets Robin answer every blow, so he knocks a sturdy guard out
/// instead of being stun-locked.
#[test]
fn auto_melee_duel_turn_taking_hero_wins() {
    let Some((mut s, gs, h)) = sword_duel() else { return };
    s.actions.npcs.get_mut(&gs).unwrap().health = 400;
    let (mut by_hero, mut by_guard, mut won) = (0, 0, false);
    s.until(1500, |s| {
        for e in s.drain_action_events() {
            match e {
                ActionEvent::Strike { by, target, .. } if (by, target) == (h, gs) => by_hero += 1,
                ActionEvent::Strike { by, target, .. } if (by, target) == (gs, h) => by_guard += 1,
                ActionEvent::KnockedOut { target, .. } | ActionEvent::Died { target, .. } => won |= target == gs,
                _ => {}
            }
        }
        won || s.hero_down(h)
    });
    assert!(won && !s.hero_down(h) && by_hero > by_guard, "won {won}, hero {by_hero}, guard {by_guard}");
}

/// A soldier keeps the last blows he met, more of them with more skill (`FUN_0044d400`).
#[test]
fn soldier_remembers_the_last_blows_by_skill() {
    let Some((mut s, gs, _)) = sword_duel() else { return };
    let g = s.ai.npc_of(gs).unwrap();
    for (skill, kept) in [(30, [1, 0, 0]), (60, [1, 3, 0]), (90, [1, 3, 2])] {
        s.actions.soldier_skills.insert(gs, skill);
        s.npc(g).blows = [0; 3];
        s.actions.difficulty = 1;
        for slot in [0, 1, 2, 0] {
            s.ai(|ai, scene| ai.meet_blow(scene, g, slot));
        }
        assert_eq!(s.ai.npcs[g].blows, kept, "skill {skill}");
    }
}

/// A blow he knows is answered: with his own, with the guard, on which it does nothing, or by a step out of its
/// reach (`FUN_00442190`). An unknown one is not.
#[test]
fn soldier_answers_only_a_blow_he_knows() {
    let Some((s, gs, h)) = sword_duel() else { return };
    let slots = s.hero_strikes(h);
    drop(s);
    let mut seen = [0; 3];
    for (k, &slot) in slots.iter().enumerate() {
        for seed in 0..5 {
            let known = seed > 0;
            let mut s = load(H01).unwrap();
            let g = s.ai.npc_of(gs).unwrap();
            s.hold_others(&[g]);
            s.beside(h, gs, 30.0, (1.0, 0.0));
            s.actions.soldier_skills.insert(gs, 60);
            s.fight(g, h, u64::MAX - 1);
            s.npc(g).blows = if known { [slot as u8 + 1, 0, 0] } else { [0; 3] };
            s.ai.rng = (k * 10 + seed) as u32 * 7919;
            s.order_sword_strike(h, gs, slot).unwrap();
            let mut answer = None;
            s.until(30, |s| {
                let anim = s.sprites[gs].anim;
                if anim == ids::PARRY_HOLD {
                    answer = Some(0);
                } else if s.ai.npcs[g].sub == STEP_BACK {
                    answer = Some(1);
                } else if crate::actions::sword::strike_of_anim(anim).is_some_and(|k| k < 9) {
                    answer = Some(2);
                }
                let hurt = s.drain_action_events().iter().any(|e| {
                    matches!(e, ActionEvent::Strike { target, health, ko, .. } if *target == gs && *health + *ko > 0)
                });
                assert!(!hurt || anim != ids::PARRY_HOLD, "hurt behind his guard");
                false
            });
            assert!(known || answer.is_none(), "answer {answer:?} to the unknown blow {slot}");
            answer.into_iter().for_each(|k: usize| seen[k] += 1);
        }
    }
    assert!(seen[0] > 0 && seen[1] > 0, "{seen:?}");
}

/// Order 54 (`FUN_0047dc00`): between the blows the two take turns at low strikes the other ducks under. They do no
/// harm, the blades clash; and each of them is a rest.
#[test]
fn two_men_sword_in_hand_take_turns_at_harmless_low_strikes() {
    let Some((mut s, gs, h)) = sword_duel() else { return };
    let g = s.ai.npc_of(gs).unwrap();
    s.beside(h, gs, 40.0, (1.0, 0.0));
    s.actions.auto_continue_melee = false;
    s.cancel_actions(&[h]);
    s.fight(g, h, u64::MAX - 1);
    s.set_melee_fatigue(gs, 90);
    let (health, mut anims, mut clashes) = (s.health_of(h), [vec![], vec![]], [0, 0]);
    s.until(400, |s| {
        for (k, i) in [gs, h].into_iter().enumerate() {
            let a = s.sprites[i].anim;
            if !anims[k].contains(&a) {
                anims[k].push(a);
            }
        }
        for e in s.drain_action_events() {
            match e {
                ActionEvent::Clash { by, .. } => clashes[usize::from(by == h)] += 1,
                ActionEvent::Strike { .. } => panic!("a real blow"),
                _ => {}
            }
        }
        false
    });
    assert!(clashes[0] > 2 && clashes[1] > 2, "{clashes:?}");
    for a in &anims {
        assert!([54, 59, 60, 61, 62].iter().all(|x| a.contains(x)), "{anims:?}");
    }
    assert_eq!(s.health_of(h), health);
    assert!(s.melee_fatigue(gs) < 90);
}

/// `0x476c34..0x476d71`: the low strike of a man behind his enemy is a real blow of one point.
#[test]
fn a_low_strike_in_the_back_hurts() {
    let Some((mut s, gs, h)) = sword_duel() else { return };
    let guards = s.npcs(|n| n.role == Role::Guard && !n.ranged);
    let b = guards.into_iter().find(|&k| s.sp(k) != gs).unwrap();
    let (g, bs) = (s.ai.npc_of(gs).unwrap(), s.sp(b));
    s.no_walls();
    s.actions.auto_continue_melee = false;
    s.cancel_actions(&[h]);
    s.hold_others(&[g, b]);
    s.free(b);
    s.beside(h, gs, 40.0, (1.0, 0.0));
    s.beside(bs, h, 40.0, (1.0, 0.0));
    s.fight(g, h, u64::MAX - 1);
    s.fight(b, h, u64::MAX - 1);
    assert!(s.until(600, |s| s.drain_action_events().iter().any(|e| {
        matches!(e, ActionEvent::Strike { by, target, health: 1, .. } if *by != h && *target == h)
    })));
}

/// `FUN_0047e1e0`: nearer than `dist[0]` a soldier steps back, his face to the enemy.
#[test]
fn a_soldier_steps_back_from_an_enemy_too_near() {
    let Some((mut s, gs, h)) = sword_duel() else { return };
    let g = s.ai.npc_of(gs).unwrap();
    s.actions.auto_continue_melee = false;
    s.cancel_actions(&[h]);
    let near = f32::from(s.sword_of(gs).unwrap().dist[0]);
    s.beside(h, gs, near - 6.0, (1.0, 0.0));
    s.fight(g, h, u64::MAX - 1);
    let gap = |s: &Play| s.blow_dist(gs, h);
    let mut back = false;
    assert!(s.until(300, |s| {
        back |= s.sprites[gs].anim == 56;
        gap(s) >= near
    }), "{} of {near}", gap(&s));
    assert!(back);
}

/// `0x473311..0x47332e`: the raised guard takes the damage off a blow, a sweep floors him all the same. And he breaks
/// his own blow off to answer one he knows (`0x41a3e0`).
#[test]
fn a_sweep_floors_a_man_behind_his_guard_and_an_answer_breaks_his_blow_off() {
    let Some((s, gs, h)) = sword_duel() else { return };
    let slots = s.hero_strikes(h);
    let sword = s.sword_of(h).unwrap().clone();
    drop(s);
    let (mut floored, mut held, mut broken) = (0, 0, 0);
    for (k, &slot) in slots.iter().enumerate() {
        for seed in 0..12 {
            let mut s = load(H01).unwrap();
            let g = s.ai.npc_of(gs).unwrap();
            s.hold_others(&[g]);
            s.beside(h, gs, 30.0, (1.0, 0.0));
            s.actions.soldier_skills.insert(gs, 49); // guard or counter-blow, no step back
            s.fight(g, h, u64::MAX - 1);
            s.npc(g).blows = [slot as u8 + 1, 0, 0];
            s.ai.rng = (k * 100 + seed) as u32 * 7919;
            let own = s.npc_strike(gs, h, 8) && s.npc_striking(gs);
            s.order_sword_strike(h, gs, slot).unwrap();
            let mut guard = false;
            s.until(40, |s| {
                let anim = s.sprites[gs].anim;
                broken += u32::from(own && !guard && anim == ids::PARRY_HOLD);
                guard |= anim == ids::PARRY_HOLD;
                let met = s.drain_action_events().iter().any(|e| {
                    matches!(e, ActionEvent::Strike { target, parried: true, health: 0, .. } if *target == gs)
                });
                if met && guard {
                    let sweeps = crate::actions::sword::knocks_down(&sword, slot);
                    assert_eq!(s.npc_floored(gs), sweeps, "blow {slot}");
                    (floored, held) = (floored + u32::from(sweeps), held + u32::from(!sweeps));
                }
                met
            });
        }
    }
    assert!(floored > 0 && held > 0 && broken > 0, "floored {floored}, held {held}, broke off {broken}");
}

/// `FUN_00441650`: while a comrade holds Robin, a clever soldier leaves Robin's front.
#[test]
fn a_clever_soldier_leaves_the_front_of_a_man_his_comrade_holds() {
    let Some(mut s) = load(H01) else { return };
    let h = s.named("RobinHood");
    let guards = s.npcs(|n| n.role == Role::Guard && !n.ranged);
    let (a, b) = (guards[0], guards[1]);
    let (sa, sb) = (s.sp(a), s.sp(b));
    s.no_walls();
    s.hold_others(&[a, b]);
    s.beside(h, sa, 40.0, (1.0, 0.0));
    s.beside(sb, h, 45.0, (-0.6, 0.8));
    s.mover(h).dir = crate::anim::dir_from_vector(-1.0, 0.0);
    s.actions.soldier_intel_skills.insert(sb, 90);
    s.actions.line_guards.clear();
    s.rank(b, 0);
    s.fight(a, h, u64::MAX - 1);
    s.fight(b, h, 0);
    s.ai.fights.extend([(h, sa), (h, sb)]);
    assert!(s.until(400, |s| {
        s.npc(b).next_act = s.npc(b).next_act.min(s.t + 1);
        s.ai.strike_fatigue.insert(sb, [9999; 9]); // his own blow would turn Robin to him
        s.npc(b).placing != 0
    }));
    s.until(100, |s| s.npc(b).placing == 0);
    let (at, me) = (s.feet_of(h), s.feet_of(sb));
    assert!(me.0 > at.0 - 1.0, "Robin looks west from {at:?}, he stands at {me:?}");
}

/// `0x4404a1..0x44051a`: guards stand in line, 30 px beside a comrade or midway between two.
#[test]
fn guards_form_a_line() {
    let Some(mut s) = load(H01) else { return };
    let guards: Vec<usize> = s.npcs(|n| n.role == Role::Guard && !n.ranged).into_iter()
        .filter(|&i| s.actions.line_guards.contains(&s.ai.npcs[i].sprite)).take(3).collect();
    let [a, b, c] = guards[..] else { panic!("{guards:?}") };
    let (sa, sb, sc) = (s.sp(a), s.sp(b), s.sp(c));
    s.no_walls();
    for i in [a, b, c] {
        s.rank(i, 0);
    }
    s.beside(sb, sa, 40.0, (1.0, 0.0));
    s.beside(sc, sa, 80.0, (1.0, 0.0));
    for x in [sa, sb, sc] {
        s.mover(x).dir = 0;
    }
    let (pa, pb) = (s.feet_of(sa), s.feet_of(sb));
    let place = s.ai(|ai, scene| ai.line_place(scene, b, &[sa, sc])).unwrap().0;
    assert!(dist(place, pb) < 1.0, "midway: {place:?}, not {pb:?}");
    let place = s.ai(|ai, scene| ai.line_place(scene, c, &[sa, sb])).unwrap().0;
    assert!(dist(place, off(pa, (1.0, 0.0), 70.0)) < 1.0, "30 px beside the nearest: {place:?}");
    // `0x43f74e`: the neighbour he has stays his, also when another comes nearer; a fight's end parts them.
    s.ai.stand_beside(c, 0, Some(sa));
    assert_eq!(s.npc(a).beside, [None, Some(sc)]);
    let place = s.ai(|ai, scene| ai.line_place(scene, c, &[sa, sb])).unwrap().0;
    assert!(dist(place, off(pa, (1.0, 0.0), 30.0)) < 1.0, "beside his neighbour: {place:?}");
    s.ai.stand_beside(b, 0, Some(sa));
    assert_eq!((s.npc(a).beside[1], s.npc(c).beside[0]), (Some(sb), None));
    s.ai.leave_line(b);
    assert_eq!(s.npc(a).beside, [None; 2]);
}

/// A sword order has continuous noise. A landed blow posts only the victim's cry.
#[test]
fn sword_strikes_post_no_noise_only_victim_cries() {
    let Some((mut s, gs, h)) = sword_duel() else { return };
    let (mut landed, mut cries) = (0, 0);
    s.until(600, |s| {
        for e in s.drain_action_events() {
            match e {
                ActionEvent::Noise { kind: NoiseKind::Sword, .. } => panic!("sword-blow noise"),
                ActionEvent::Noise { kind: NoiseKind::Cry, source, .. } => cries += u32::from(source == gs),
                ActionEvent::Strike { by, target, health, ko, parried: false, .. } => {
                    landed += u32::from(by == h && target == gs && (health > 0 || ko > 0));
                }
                _ => {}
            }
        }
        s.npc_disabled(gs) || s.hero_down(h)
    });
    assert!(landed > 0 && cries > 0, "landed {landed}, cries {cries}");
}

/// `FUN_0044cf00`: a second body seen on the way to the first waits its turn; `0x434586`: a searching man goes to a
/// body at once, without the 20 ticks of surprise.
#[test]
fn a_guard_goes_from_body_to_body() {
    let Some(mut s) = load(H01) else { return };
    let guards = s.npcs(|n| n.role == Role::Guard && !n.ranged);
    let (g, a, b) = (guards[0], guards[1], guards[2]);
    let (gs, sa, sb) = (s.sp(g), s.sp(a), s.sp(b));
    s.hide_heroes();
    s.hold_others(&[g]);
    s.beside(sa, gs, 60.0, (1.0, 0.0));
    s.beside(sb, gs, 60.0, (-1.0, 0.0));
    for x in [sa, sb] {
        s.hit(x, 9999, 0);
    }
    s.npc(g).known = vec![sa, sb];
    let t = s.t;
    s.set(g, SEEKING, SEEKPOINT);
    s.ai(|ai, s| ai.on_body_seen(s, g, sa, t));
    assert_eq!((s.sub(g), s.npc(g).body), (SEEKING_BODY, Some(sa)));
    s.ai(|ai, s| ai.on_body_seen(s, g, sb, t));
    assert_eq!((s.npc(g).body, s.npc(g).bodies.clone()), (Some(sa), vec![sb]));
    assert!(s.until(300, |s| s.npc(g).body == Some(sb)));
    assert!(s.until(300, |s| s.sub(g) == LOOKING_DEAD_BODY));
}

/// H01: a guard on the raised walkway sees a knocked-out comrade 120 px away, walks over and wakes him. The
/// guard stands west of the body: due east, the sight line runs 0.8 px inside the corner of wall prism 289, and
/// `FUN_004f0230` (no chord tolerance) blocks that graze too [bin].
#[test]
fn guard_sees_body_on_raised_walkway_and_wakes_it() {
    let Some(mut s) = load(H01) else { return };
    let (bs, gs) = (109, 115);
    let (b, g, h) = (s.ai.npc_of(bs).unwrap(), s.ai.npc_of(gs).unwrap(), s.named("RobinHood"));
    s.hold_others(&[b, g]);
    s.beside(h, bs, 30.0, (1.0, 0.0));
    s.order_action(h, Order::Punch, bs).unwrap();
    assert!(s.until(200, |s| s.is_down(bs)));
    s.hold_others(&[g]);
    s.beside(gs, bs, 120.0, (-1.0, 0.0));
    s.mover(gs).dir = 4;
    s.post(g);
    s.beside(h, bs, 400.0, (-1.0, 0.0));
    assert!(s.until(400, |s| s.npc(g).body == Some(bs)));
    assert!(s.until(400, |s| s.sub(g) == AWAKENING_SLEEPER), "sub {}", sub::name(s.sub(g)));
}

/// The sight of a merry man fills the meter like that of a hero, 16 x 20 a tick (`0x489082..0x489094`).
#[test]
fn guard_needs_a_moment_to_notice_a_merry_man() {
    let Some(mut s) = load("EmbTut_FoC_EC") else { return };
    let m = s.ai.npcs.iter().position(|n| n.role == Role::Friendly).unwrap();
    let g = s.open_guard().unwrap();
    let (ms, gs) = (s.sp(m), s.sp(g));
    s.hide_heroes();
    s.hold_others(&[g]);
    s.sprites[ms].hidden = false;
    s.free(m);
    s.post(g);
    let f = s.forward(g);
    s.beside(ms, gs, 200.0, f);
    assert!(s.until(100, |s| s.npc(g).meter > 0.0), "never seen");
    assert!(s.main(g) < ATTACKING, "attacked at first sight");
    assert!(s.until(200, |s| s.main(g) == ATTACKING));
}

/// Only a man felled by a hero is a body to the guards (`+0x4ee`, `0x48da14..0x48da29`).
#[test]
fn guard_ignores_a_body_felled_by_a_merry_man() {
    for by_npc in [true, false] {
        let Some(mut s) = load(H01) else { return };
        let (bs, gs) = (109, 115);
        let (g, h) = (s.ai.npc_of(gs).unwrap(), s.named("RobinHood"));
        s.hold_others(&[g]);
        let by = if by_npc { s.ai.npcs.iter().map(|n| n.sprite).find(|&x| x != bs && x != gs).unwrap() } else { h };
        s.on_npc_hit(bs, Some(by), Hit { health: 0, ko: 1000 });
        s.beside(gs, bs, 120.0, (-1.0, 0.0));
        s.mover(gs).dir = 4;
        s.post(g);
        s.beside(h, bs, 400.0, (-1.0, 0.0));
        assert_eq!(s.until(200, |s| s.npc(g).body == Some(bs)), !by_npc);
    }
}

/// H07: `SetInvisible(Robin, 1)` in `InitializePCs` hides him from the AI's sight (`FUN_00488f60`).
#[test]
fn script_invisible_hero_is_not_seen() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    let (h, f) = (s.hero(), s.forward(g));
    s.stand(h);
    s.beside(h, gs, 100.0, f);
    s.ai.set_invisible(h, true);
    s.run(200);
    assert!(s.main(g) < ATTACKING && s.npc(g).meter == 0.0);
    s.ai.set_invisible(h, false);
    assert!(s.until(400, |s| s.main(g) >= SEEKING));
}

/// A free merry man (SDMD) and a free guard in sight of each other fight (`FUN_00488f60` kind 0: other-side
/// soldier-type humans are seen like PCs).
#[test]
fn merry_man_and_guard_fight_each_other() {
    let Some(mut s) = load("EmbTut_FoC_EC") else { return };
    let m = (0..s.ai.npcs.len())
        .find(|&k| {
            let n = &s.ai.npcs[k];
            n.role == Role::Friendly && !n.ranged && !s.usable_strikes(n.sprite).is_empty()
        })
        .unwrap();
    let melee = |n: &Npc| n.role == Role::Guard && !n.ranged;
    let g = s.open_guard().or_else(|| s.ai.npcs.iter().position(melee)).unwrap();
    let (ms, gs) = (s.sp(m), s.sp(g));
    s.hide_heroes();
    s.hold_others(&[]);
    for sprite in s.ai.npcs.iter().map(|n| n.sprite).collect::<Vec<_>>() {
        s.sprites[sprite].hidden = true; // else they go for others too
    }
    for k in [m, g] {
        let sprite = s.sp(k);
        s.sprites[sprite].hidden = false;
        s.free(k);
    }
    s.post(g);
    let f = s.forward(g);
    s.beside(ms, gs, 120.0, f);
    s.post(m);
    for sprite in [ms, gs] {
        s.actions.npcs.get_mut(&sprite).unwrap().health = 400; // neither falls to the first blow
    }
    let (mut by_m, mut by_g) = (false, false);
    let fought = s.until(800, |s| {
        for e in s.drain_action_events() {
            if let ActionEvent::Strike { by, target, .. } = e {
                by_m |= (by, target) == (ms, gs);
                by_g |= (by, target) == (gs, ms);
            }
        }
        by_m && by_g
    });
    assert!(fought, "merry man {by_m} {}, guard {by_g} {}", sub::name(s.sub(m)), sub::name(s.sub(g)));
}

/// Script `SetPatrolPath` (H01: shooting a straw target re-routes the soldiers away): the guard
/// leaves his route and walks the new RAIL.
#[test]
fn set_patrol_path_reroutes_guard() {
    let Some(mut s) = load(H01) else { return };
    s.ai.perception = false;
    // A rail that starts far enough to see the walk and that he can reach: gates locked for soldiers (`+0x8d`)
    // cut some rails off.
    let nav = s.nav.clone().unwrap();
    let gap = |s: &Play, g: usize, p: usize| {
        let here = s.pos(g);
        let points = s.ai.rails[p].iter().map(|w| (dist(w.pos, here), w.pos, w.layer));
        points.min_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
    };
    let (g, p, before) = s
        .npcs(|n| n.role == Role::Guard && !n.locked)
        .into_iter()
        .find_map(|g| {
            let m = s.m(s.sp(g));
            let caps = crate::nav::Caps::npc(s.door_user_of(s.sp(g)));
            (0..s.ai.rails.len()).filter(|&p| Some(p) != s.ai.npcs[g].path && s.ai.rails[p].len() >= 2).find_map(|p| {
                let (d, at, layer) = gap(&s, g, p);
                let (a, q) = nav.resolve(at, Some(layer), 48)?;
                (d > 150.0 && nav.find_path_caps(m.area?, m.pos, a, q, caps).is_some()).then_some((g, p, d))
            })
        })
        .unwrap();
    let gs = s.sp(g);
    assert!(s.ai(|ai, s| ai.set_patrol_path(s, gs, p)));
    s.run(400);
    assert_eq!(s.npc(g).path, Some(p));
    let after = gap(&s, g, p).0;
    assert!(after < before - 50.0, "{before} -> {after}");
}

/// The first sight of a body calls the guards within 100 px (`FUN_00439cb0(body_pos, 100)` -> `CALL-LOOKTHERE` ->
/// `WONDERING_WATCHING`); then the guard inspects it and searches around.
#[test]
fn body_sighting_calls_nearby_guards_and_searches() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    let [b, near, far] = s.guards().into_iter().filter(|&i| i != g).collect::<Vec<_>>()[..3] else { unreachable!() };
    let (bs, f) = (s.sp(b), s.forward(g));
    s.hide_heroes();
    s.beside(bs, gs, 90.0, f);
    // Both look away from the body.
    for (i, d, dir) in [(near, 60.0, back(f)), (far, 160.0, left(f))] {
        let sprite = s.sp(i);
        s.free(i);
        s.beside(sprite, gs, d, dir);
        s.mover(sprite).dir = dir_from_vector(-f.0, -f.1);
        s.post(i);
    }
    s.hit(bs, 500, 0);
    assert!(s.until(80, |s| s.sub(g) == BODY_REACTIONTIME));
    assert_eq!(s.state(near), (WONDERING, WONDERING_WATCHING));
    assert_eq!(s.main(far), DEFAULT);

    for i in [near, far] {
        let sprite = s.sp(i);
        s.ai.set_lock(sprite, LockOwner::Script, true);
    }
    assert!(s.until(300, |s| s.sub(g) == LOOKING_DEAD_BODY));
    assert!(s.until(300, |s| s.sub(g) != LOOKING_DEAD_BODY && s.main(g) == SEEKING && s.npc(g).body.is_none()));
    assert!(s.ai.seek_queue.get(&gs).is_some_and(|q| !q.is_empty()));
    let start = s.t;
    let subs = s.subs(g, 5000, |s| s.main(g) == DEFAULT);
    assert!(s.main(g) == DEFAULT && s.t - start >= SEEK_LOOK_TICKS * 2, "{subs:x?}");
    assert!(subs.contains(&SEEKPOINT_WATCHING) && subs.contains(&SEEKPOINT_LOOKING_LEFT_OR_RIGHT), "{subs:x?}");
}

/// `HIRN/HOLE` → `RHSeekPoint` (`FUN_0043a220` / `FUN_0043d530`): records within 10 px are merged (`0x522070`); a
/// search walks the points within 300 px with 20-tick looks; without any it is a 4-way look at the spot (`0x521d50`).
#[test]
fn seek_points_walk_level_hole_points_and_fallback_when_none() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    assert_eq!((s.mission.seek_points.len(), s.ai.seek_points.len()), (95, 42));
    let spot = s.ai.seek_points.iter().find(|p| p.layer == 0 && !p.dirs.is_empty()).unwrap().clone();
    s.place(gs, spot.pos, spot.layer);
    s.npc(g).home.0 = spot.pos;
    let search = |s: &mut Play, at: Vec2| {
        let t = s.t;
        s.ai(|ai, s| ai.start_seek_search(s, g, at, BODY_SEARCH_RADIUS, t));
        assert_eq!((s.sub(g), s.npc(g).until), (SEEKPOINT_WATCHING, t + SEEK_LOOK_TICKS));
        s.ai.seek_queue[&gs].clone()
    };
    assert!(!search(&mut s, spot.pos).is_empty());
    let subs = s.subs(g, 2000, |s| s.main(g) == DEFAULT);
    assert!(s.main(g) == DEFAULT && subs[1..].contains(&SEEKPOINT_WATCHING), "{subs:x?}");

    s.ai.seek_points.clear();
    let here = s.feet_of(gs);
    let q = search(&mut s, here);
    // Its first direction is already active.
    assert_eq!((q.len(), q[0].point), (1, None));
    let dirs = &q[0].dirs;
    assert!(SEEK_FALLBACK_DIRS.iter().any(|d| d.len() > dirs.len() && dirs.iter().all(|x| d.contains(x))));
    assert!(s.until(300, |s| s.main(g) == DEFAULT));
}

/// Open melee guard of H01 (health 500) with the hero 32 px in front of him, who is exhausted after the blow he
/// is about to strike.
fn tired_hero() -> Option<(Play, usize, usize, usize)> {
    let (mut s, g, gs) = guard_in(H01)?;
    let (h, f) = (s.hero(), s.forward(g));
    s.beside(h, gs, 32.0, f);
    let n = s.actions.npcs.get_mut(&gs).unwrap();
    (n.health, n.ko_scale) = (500, 500);
    s.set_melee_fatigue(h, crate::actions::sword::FATIGUE_LIMIT - 1);
    s.order_action(h, Order::Sword, gs).unwrap();
    Some((s, g, gs, h))
}

/// Exhaustion shows titbit 2 (`RHtitbit.cpp` → `PICC 0x0d`) and raises `EVENT-ADVERSARY-WEAK` (`0x38`): the guard
/// strikes at once (`FUN_0042c9c0` `0x42df51` → `FUN_0043db20(1)`) and barks (`0x09` / `0x70`).
#[test]
fn exhaustion_titbit_and_adversary_weak_reaction_and_bark() {
    let Some((mut s, g, gs, h)) = tired_hero() else { return };
    s.fight(g, h, 500);
    let mut audio = GameplayAudio::new(&test_game_data().unwrap(), &s);
    let mut titbit = false;
    let weak = s.until(80, |s| {
        let events = s.drain_action_events();
        audio.observe_tick(s, s.t, &events);
        if s.is_exhausted(h) {
            assert!(crate::render::exhausted_titbit_targets(s).contains(&h));
            titbit = true;
        }
        s.ai.events.iter().any(|e| matches!(e, AiEvent::AdversaryWeak { npc, target } if (*npc, *target) == (gs, h)))
    });
    assert_eq!(crate::render::EXHAUSTED_TITBIT_PICC, 0x0d);
    assert!(titbit && weak, "titbit {titbit}, event {weak}");
    assert!(s.npc(g).next_act <= s.t + 25);
    assert!(audio.pending_count() > 0);
}

/// The turns of the stance tick (`FUN_0047dc00`) do not hold back the strikes of the 20-tick decision
/// (`FUN_0043db20` → `0x485240(0)`).
#[test]
fn normal_strikes_do_not_wait_for_the_turn() {
    let Some((mut s, g, gs, h)) = tired_hero() else { return };
    assert!(s.until(80, |s| s.is_exhausted(h)));
    assert_eq!(s.hero_melee_target(h), Some(gs));
    s.fight(g, h, 0);
    s.actions.auto_continue_melee = false;
    s.drain_action_events();
    assert!(s.until(200, |s| s.strikes(gs, h) > 0));
}

/// `0x4333be..0x43349b`, `0x42a39e..0x42a448`: he turns to the enemy (a sector a tick), 10 ticks later he decides;
/// nearer than 50 px at once.
#[test]
fn soldier_turns_and_waits_ten_ticks_before_he_attacks() {
    for (d, sectors, wait) in [(90.0, 4, 10), (40.0, 4, 0)] {
        let Some((mut s, g, gs)) = guard_in(H01) else { return };
        s.no_walls();
        let (h, f) = (s.hero(), s.forward(g));
        s.beside(h, gs, d, f);
        s.mover(gs).dir = (s.m(gs).dir + sectors) % 16;
        let t = s.t;
        s.ai(|ai, s| ai.engage(s, g, h, t));
        let mut steps = false;
        assert!(s.until(40, |s| {
            steps |= matches!(s.sprites[gs].anim, 50 | 150);
            s.sub(g) == RUNNING_TO_ENEMY || s.sub(g) == SWORDFIGHT
        }));
        assert!(steps || wait == 0, "he slides round");
        let took = s.t - t;
        let want = if wait > 0 { u64::from(sectors) + wait } else { 0 };
        assert!((want..=want + 2).contains(&took), "{d} px: {took}, not {want}");
    }
}

/// The approach ends `dist[1]` before the enemy (`0x42f8cd`..`0x42fc80`) with 20 ticks to the first decision
/// (`0x42ff68`). Out of `dist[2]` of both he steps up again (`0x43e69b..0x43e769`, `FUN_0047e1e0`), beyond `dist[3]`
/// he leaves the fight and runs (`0x47dcc7..0x47dd7a`).
#[test]
fn soldier_keeps_the_distances_of_his_sword_record() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    s.no_walls();
    let (h, f) = (s.hero(), s.forward(g));
    s.beside(h, gs, 140.0, f);
    s.attack(g, h);
    s.ai.stupid_melee = true;
    let [_, stop, step, leave] = s.sword_of(gs).unwrap().dist.map(f32::from);
    let gap = |s: &Play| dist(s.feet_of(gs), s.feet_of(h));
    assert!(s.until(200, |s| s.sub(g) == SWORDFIGHT));
    assert!((stop - 5.0..=stop + 10.0).contains(&gap(&s)), "{}", gap(&s));
    let t = s.t;
    assert_eq!(s.npc(g).next_act, t + SWORDFIGHT_INTERVAL_TICKS);

    s.ai.stupid_melee = false;
    let at = s.feet_of(gs);
    s.beside(h, gs, step - 2.0, f);
    s.run(1);
    assert_eq!((s.sub(g), s.feet_of(gs)), (SWORDFIGHT, at));
    s.beside(h, gs, step + 10.0, f);
    assert!(s.until(120, |s| gap(s) <= step), "{}", gap(&s));
    assert_eq!(s.sub(g), SWORDFIGHT);

    s.beside(h, gs, leave + 12.0, f);
    assert!(s.until(60, |s| s.sub(g) == RUNNING_TO_ENEMY));
}

/// `0x43dfcc..0x43e2fe`: two on Robin while a third soldier faces two of the player's men: the one of the two who
/// stands nearest takes one over.
#[test]
fn soldier_relieves_a_comrade_with_two_opponents() {
    let Some(mut s) = load(EMB01) else { return };
    let heroes = s.heroes();
    let guards = s.npcs(|n| n.role == Role::Guard && !n.ranged);
    let ([a, b, ..], [x, y, z, w, ..]) = (&heroes[..], &guards[..]) else { panic!("{} {}", heroes.len(), guards.len()) };
    let [near, far, pressed] = [*x, *y, *z];
    let sp = |s: &Play, i: usize| s.ai.npcs[i].sprite;
    let (n, o, p, c) = (sp(&s, near), sp(&s, far), sp(&s, pressed), sp(&s, *w));
    let at = s.feet_of(n);
    for (who, dx) in [(*a, 40.0), (o, -60.0), (p, 200.0), (*b, 160.0), (c, 240.0)] {
        s.mover(who).pos = off(at, (1.0, 0.0), dx);
    }
    s.ai.fights = [(*a, n), (*a, o), (*b, p), (c, p)].into();
    assert_eq!(s.ai.comrades_enemy(&s.s, near, *a), Some(*b));
    assert_eq!(s.ai.comrades_enemy(&s.s, far, *a), None);
    s.ai.fights.remove(&(c, p));
    assert_eq!(s.ai.comrades_enemy(&s.s, near, *a), None);
}

/// A paid beggar plays `BEGGAR_THANKS_ANIM` (265) and returns to his idle anim: H12 beggars sit, they have no anim 3.
#[test]
fn beggar_paid_plays_anim_265_and_returns_to_idle() {
    use crate::world::{BEGGAR_THANKS_ANIM, BeggarEvent};
    let Some(mut s) = load("H12_Not_MP") else { return };
    let named = |s: &Play, h| s.actions.heroes[&h].stats.as_ref().is_some_and(|st| st.named);
    let h = s.heroes().into_iter().find(|&h| named(&s, h)).unwrap();
    // A beggar with something left to sell: paid-out ones refuse payment.
    let beggar = s.world.beggars.beggars.iter().map(|b| b.sprite).find(|&b| s.beggar_for(h, b)).unwrap();
    (s.ai.enabled, s.ai.perception, s.actions.purse) = (true, false, 200);
    let (at, layer, idle) = (s.feet_of(beggar), s.m(h).layer, s.sprites[beggar].anim);
    let area = s.m(h).area;
    s.put(h, (at.0 + 24.0, at.1), area, layer);
    assert!(!AnimTable::new(s.sprites[beggar].object()).has(STAND));
    s.beggar_paid(h, beggar);
    let paid = |e: &BeggarEvent| matches!(e, BeggarEvent::Paid { hero, beggar: b, .. } if (*hero, *b) == (h, beggar));
    assert!(s.world.beggars.events.iter().any(paid));
    assert!(s.until(150, |s| s.sprites[beggar].anim == BEGGAR_THANKS_ANIM));
    assert!(s.until(150, |s| !s.npc_busy(beggar) && s.sprites[beggar].anim == idle));
}

/// `FUN_00522330(0x32)` / `FUN_005222e0`: a visit halves a seek point's availability, a second
/// visit hits the 10000-tick cap (0 %), and it recovers linearly to 100 %.
#[test]
fn seek_point_availability_decays_on_visit_and_recovers() {
    let mut sp = SeekPoint { pos: (0.0, 0.0), area: 0, layer: 0, dirs: vec![0], busy: 0, taken: false };
    assert_eq!(sp.availability(100), 100);
    sp.visit(100);
    assert_eq!((sp.busy, sp.availability(100)), (5100, 50));
    sp.visit(100);
    assert_eq!(sp.busy, 10_100);
    assert_eq!([100, 5100, 10_100].map(|t| sp.availability(t)), [0, 50, 100]);
}

/// H04 without perception, a guard with at least `n` seek points within 350 px; everybody else is held.
fn searcher(n: usize) -> Option<(Play, usize, usize)> {
    let mut s = load("H04_Lei_VL")?;
    (s.ai.enabled, s.ai.perception) = (true, false);
    let close = |s: &Play, i| {
        let p = s.feet_of(s.sp(i));
        s.ai.seek_points.iter().filter(|q| (q.pos.0 - p.0).hypot(q.pos.1 - p.1) <= 350.0).count()
    };
    let g = s.guards().into_iter().find(|&i| close(&s, i) >= n).unwrap();
    s.hold_others(&[g]);
    let gs = s.sp(g);
    Some((s, g, gs))
}

#[test]
fn seek_point_reservation_released_on_death_ko_and_script_lock() {
    for case in 0..3 {
        let Some((mut s, g, gs)) = searcher(1) else { return };
        let at = s.feet_of(gs);
        s.ai(|ai, s| ai.start_seek_search(s, g, at, BODY_SEARCH_RADIUS, 1));
        let point = s.ai.seek_queue[&gs].front().filter(|q| q.active).unwrap().point.unwrap();
        assert!(s.ai.seek_points[point].taken);
        match case {
            0 => s.hit(gs, 10_000, 0),
            1 => s.hit(gs, 0, 1000),
            _ => s.ai.set_locked(gs, true),
        }
        s.t = 1;
        s.step();
        assert_eq!((s.npc_state(gs) == Some(NpcState::Dead), s.knocked_out(gs)), (case == 0, case == 1));
        assert!(!s.ai.seek_points[point].taken && !s.ai.seek_queue.contains_key(&gs), "case {case}");
    }
}

/// `FUN_0043a220` quick search (flag 8): fewer points (`lo + 50 * (hi - lo) / 100`, `lo = floor(n * 0.1)`); the flag
/// goes when the nearest point's availability is < 90 (`0x43a807`) or a searcher (`0x49..=0x51`) within 500 px holds
/// it already (`0x43a957`). Only a normal search ends with the bark `0x2d` (`FUN_0043d530`).
#[test]
fn seek_quick_search_shrinks_clears_and_controls_nothing_found_bark() {
    let Some((mut s, g, gs)) = searcher(4) else { return };
    let at = s.feet_of(gs);
    // Queue and flags of a search on untouched points, but the one visited before.
    let search = |s: &mut Play, flags: u16, visited: Option<usize>| {
        s.ai(|ai, s| {
            ai.release_seek_sprite(gs);
            ai.seek_points.iter_mut().for_each(|p| (p.busy, p.taken) = (0, false));
            if let Some(k) = visited {
                ai.seek_points[k].visit(10);
            }
            ai.start_seek_search_with_flags(s, g, at, 350.0, flags, 10);
            (ai.seek_queue[&gs].clone(), ai.seek_flags[&gs])
        })
    };
    let (normal, flags) = search(&mut s, SEEK_FLAG_DEFAULT, None);
    assert_eq!(flags, SEEK_FLAG_DEFAULT);
    let (quick, flags) = search(&mut s, SEEK_FLAG_QUICK_DEFAULT, None);
    assert_eq!(flags, SEEK_FLAG_QUICK_DEFAULT);
    assert!(normal.len() >= 4 && quick.len() < normal.len(), "{} {}", normal.len(), quick.len());
    let nearest = quick[0].point;
    assert_eq!(search(&mut s, SEEK_FLAG_QUICK_DEFAULT, nearest).1 & SEEK_FLAG_QUICK, 0);

    let peer = s.guards().into_iter().find(|&i| i != g && dist(at, s.feet_of(s.sp(i))) <= 500.0).unwrap();
    let ps = s.sp(peer);
    s.set(peer, SEEKING, SEEKPOINT);
    s.ai.seek_flags.insert(ps, SEEK_FLAG_QUICK_DEFAULT);
    assert_eq!(search(&mut s, SEEK_FLAG_QUICK_DEFAULT, None).1 & SEEK_FLAG_QUICK, 0);
    s.ai.seek_flags.remove(&ps);
    s.set(peer, DEFAULT, ONPOST);

    for (flags, tick) in [(SEEK_FLAG_DEFAULT, 20), (SEEK_FLAG_QUICK_DEFAULT, 21)] {
        s.ai.release_seek_sprite(gs);
        s.ai.events.clear();
        s.ai.seek_flags.insert(gs, flags);
        s.set(g, SEEKING, SEEKPOINT_WATCHING);
        s.ai(|ai, s| ai.advance_seek(s, g, tick));
        let said = s.ai.events.iter().any(|e| matches!(e, AiEvent::SearchNothingFound { npc } if *npc == gs));
        assert_eq!(said, flags == SEEK_FLAG_DEFAULT);
        if said {
            let gd = test_game_data().unwrap();
            let (mut barks, mut audio) = (GameplayAudio::new(&gd, &s), Audio::new_offline(&gd).unwrap());
            barks.observe_tick(&s, tick, &[]);
            audio.set_camera_center(at);
            assert!(barks.flush(&mut audio) > 0);
        }
    }
}

/// `0x427cc0` / `0x427cf6` / `FUN_0043d890`: the side glance plays a pair of animations (204 / 205 alert, 202 / 203
/// calm) and ends with them after 26 or 46 ticks, not after the 20 of a look.
#[test]
fn seek_side_glance_ends_on_animation_finish() {
    let Some((mut s, _, _)) = searcher(0) else { return };
    let glances = |s: &Play, i| {
        let t = AnimTable::new(s.sprites[s.sp(i)].object());
        t.has(204) && t.has(205)
    };
    let g = s.guards().into_iter().find(|&i| glances(&s, i)).unwrap();
    let gs = s.sp(g);
    s.free(g);
    s.hold_others(&[g]);
    s.ai.seek_points.clear();
    let at = s.feet_of(gs);
    s.ai(|ai, s| ai.start_seek_search(s, g, at, BODY_SEARCH_RADIUS, 1));
    s.t = 1;
    assert!(s.until(119, |s| s.sub(g) == SEEKPOINT_LOOKING_LEFT_OR_RIGHT));
    let start = s.t;
    let (mut untimed, mut played) = (false, false);
    let ended = s.until(60, |s| {
        untimed |= s.npc(g).until == 0;
        played |= matches!(s.sprites[gs].anim, 202..=205);
        s.sub(g) != SEEKPOINT_LOOKING_LEFT_OR_RIGHT
    });
    assert!(ended && untimed && played && (24..=52).contains(&(s.t - start)), "{}", s.t - start);
}

/// `FUN_0043a220` (`0x43a2cf..0x43a391`) + `FUN_0043d530` (`0x43d593..0x43d6ae`): a searching soldier with intel `>= 30`
/// walks up to a beggar he sees (`0x4f`) and looks at him (`0x50`), one with less does not.
#[test]
fn seek_intel_soldier_inspects_visible_beggar() {
    for clever in [true, false] {
        let Some(mut s) = load("H12_Not_MP") else { return };
        (s.ai.enabled, s.ai.perception) = (true, true);
        let beggar = s.world.beggars.beggars.iter().find(|b| !s.sprites[b.sprite].hidden).unwrap().sprite;
        let at = s.feet_of(beggar);
        let found = s.guards().into_iter().find(|&i| (s.soldier_intel(s.sp(i)) >= SEEK_INTEL_BEGGAR_MIN) == clever);
        let Some(g) = found else {
            assert!(!clever);
            return;
        };
        let gs = s.sp(g);
        s.set_blipped(beggar, false);
        s.set_blipped(gs, false);
        s.hold_others(&[g]);
        s.hide_heroes();
        let near = spot_near(&s, at, 80.0);
        let layer = s.m(gs).layer;
        s.put(gs, near, None, layer);
        s.mover(gs).dir = dir_from_vector(at.0 - near.0, at.1 - near.1);
        s.post(g);
        s.npc(g).head = 0.0;
        s.ai(|ai, s| ai.start_seek_search_with_flags(s, g, near, BODY_SEARCH_RADIUS, SEEK_FLAG_DEFAULT, 1));
        s.t = 1;
        let subs = s.subs(g, 199, |s| s.sub(g) == SEEKPOINT_IDENTIFYING_BEGGAR_1);
        assert_eq!(subs.last() == Some(&SEEKPOINT_IDENTIFYING_BEGGAR_1), clever, "{subs:x?}");
        assert!(clever || !subs.contains(&SEEKPOINT_APPROACHING_BEGGAR), "{subs:x?}");
        if clever {
            // He stoops to the beggar (element 0x8a: 153, idle 152) and straightens up (0x8b: 154) when done.
            let mut anims = vec![s.sprites[gs].anim];
            s.until(150, |s| {
                note(&mut anims, s.sprites[gs].anim);
                false
            });
            let pos = |a| anims.iter().position(|&x| x == a);
            let (down, hold, up) = (pos(ids::STOOP_DOWN), pos(ids::STOOP_HOLD), pos(ids::STOOP_UP));
            assert!(down < hold && hold < up && down.is_some() && up.is_some(), "{anims:?}");
        }
    }
}

/// `FUN_0048c620` (`0x49aa51`, end of 246): a searching intel `>= 30` soldier gets a hero whose disguise has just
/// set in queued at once, before his next 4-tick beggar scan; an older disguise is left to that scan.
#[test]
fn new_disguise_is_queued_on_searching_soldiers_at_once() {
    use crate::actions::disguise::{DisguisePhase, DisguiseState};
    let Some(mut s) = load("H12_Not_MP") else { return };
    (s.ai.enabled, s.ai.perception) = (true, true);
    let Some(g) = s.guards().into_iter().find(|&i| s.soldier_intel(s.sp(i)) >= SEEK_INTEL_BEGGAR_MIN) else { return };
    let gs = s.sp(g);
    let h = s.heroes()[0];
    s.set_blipped(gs, false);
    let at = s.feet_of(gs);
    let near = spot_near(&s, at, 60.0);
    let layer = s.m(gs).layer;
    s.put(h, near, None, layer);
    s.mover(gs).dir = dir_from_vector(near.0 - at.0, near.1 - at.1);
    s.npc(g).head = 0.0;
    for (since, queued) in [(8, false), (9, true)] {
        s.ai.seek_beggars.clear();
        s.ai.npcs[g].known.clear();
        s.ai.set(g, SEEKING, SEEKPOINT_WATCHING, u64::MAX);
        s.actions.disguise.heroes.insert(h, DisguiseState { phase: DisguisePhase::Held, since, after: None });
        s.ai(|ai, s| ai.register_new_disguises(s, 10));
        let got = s.ai.seek_beggars.get(&gs).is_some_and(|q| q.contains(&h));
        assert_eq!(got, queued, "since {since}");
    }
}

/// A walkable spot about `d` px from `at`.
fn spot_near(s: &Scene, at: Vec2, d: f32) -> Vec2 {
    let nav = s.nav.as_ref().unwrap();
    [(d, 0.0), (-d, 0.0), (0.0, d), (0.0, -d), (d * 0.8, d * 0.8)]
        .into_iter()
        .map(|o| (at.0 + o.0, at.1 + o.1))
        .find(|&p| nav.resolve(p, None, 4).is_some())
        .unwrap()
}

/// Scroll hand-over (`FUN_0048be40`): a walking civilian stops and faces the hero who comes for it.
#[test]
fn scroll_handover_stops_and_faces_npc() {
    let Some(mut s) = load(H01) else { return };
    (s.ai.enabled, s.ai.perception) = (true, false);
    assert!(!s.world.scrolls.scrolls.is_empty());
    let robin = s.named("RobinHood");
    let c = s.npcs(|n| n.role == Role::Civilian).into_iter().find(|&i| !s.actions.npcs[&s.sp(i)].down()).unwrap();
    let cs = s.sp(c);
    s.set_blipped(cs, false);
    s.hold_others(&[c]);
    let at = s.feet_of(cs);
    let from = spot_near(&s, at, 95.0);
    let layer = s.m(robin).layer;
    s.put(robin, from, None, layer);
    let dir = dir_from_vector(from.0 - at.0, from.1 - at.1);
    s.mover(cs).dir = (dir + 8) & 15;
    s.order_move(&[cs], (2.0 * at.0 - from.0, 2.0 * at.1 - from.1), false);
    s.world.beggars.held.push((cs, 0));

    assert_eq!(s.npc_scroll_for(robin, cs), Some(0));
    s.order_take_npc_scroll(robin, cs).unwrap();
    assert_eq!(s.world.beggars.take_pending, Some((robin, cs)));
    s.step();
    assert!(!s.m(cs).is_moving());
    assert!(s.until(9, |s| s.m(cs).dir == dir));
    assert!(s.until(119, |s| s.world.beggars.take_pending.is_none()));
    assert!(s.world.scrolls.scrolls[0].collected);
}

/// Soldiers holding a scroll (vfuncs `0x4a4aa0` / `0x4a4c30`) can be talked to once made out (`0x48b1ba`,
/// `0x4a4d51`) and while on their feet (`0x4860b0`); armoured bosses (`+0xf8`) talk to Robin only (`+0x168`, `0x4a4c4f`).
#[test]
fn soldiers_with_a_scroll_can_be_talked_to() {
    let Some(mut s) = load("H04_Lei_VL") else { return };
    let robin = s.named("RobinHood");
    let other = s.heroes().into_iter().find(|&h| h != robin).unwrap();
    let up = |s: &Play, i| !s.actions.npcs[&i].down() && !s.actions.npcs[&i].armoured;
    let gs = s.guards().into_iter().map(|g| s.sp(g)).find(|&gs| up(&s, gs)).unwrap();
    s.world.beggars.held.push((gs, 0));
    let talks = |s: &Play| [robin, other].map(|h| s.npc_scroll_for(h, gs) == Some(0));
    s.set_blipped(gs, true);
    assert_eq!(talks(&s), [false; 2]);
    s.set_blipped(gs, false);
    assert_eq!(talks(&s), [true; 2]);
    s.actions.npcs.get_mut(&gs).unwrap().armoured = true;
    assert_eq!(talks(&s), [true, false]);
    s.actions.npcs.get_mut(&gs).unwrap().armoured = false;
    s.hit(gs, 0, 1000);
    assert_eq!(talks(&s), [false; 2]);
}

fn radio_busy(s: &Play, i: usize) -> bool {
    use radio::*;
    s.main(i) == SEEKING
        && matches!(s.sub(i), OFFICER_GET_ALERTING_REPORT
            | OFFICER_WAIT_FOR_GROUP
            | GIVE_ALERTING_REPORT_START..=OFFICER_CALL_GROUP
            | OFFICER_INSTRUCT_GROUP..=GROUP_GET_INSTRUCTED
            | RUNNING_TO_OFFICER..=OFFICER_WAIT_FOR_ALERTING_SOLDIER)
}

/// P2-4 (`FUN_0043c960` → `0x79/0x7a/0x60..0x62`, officer `0x7b/0x5a` → `FUN_0043b1b0` → `0x64/0x67/0x68`, members
/// `0x6a..0x6c`): a soldier runs to the officer and reports; the officer gathers the soldiers around him (the
/// reporter included), sends them searching with flag `0x10` (+`2` when the point is over 100 px from him) and
/// waits until the soldier is back (`0x428f03`, `0x5e`).
#[test]
fn soldier_reports_to_officer_who_sends_the_group_searching() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let o = s.other_guard(&[g]);
    let (os, f) = (s.sp(o), s.forward(g));
    s.free(o);
    s.beside(os, gs, 120.0, f);
    s.post(o);
    s.rank(g, 0);
    s.rank(o, 1);
    let at = s.ahead(g, -200.0);
    assert!(s.ai(|ai, s| ai.report_to_officer(s, g, at, radio::REPORT_BODY, None, 0)));
    assert_eq!(s.state(g), (SEEKING, radio::RUNNING_TO_OFFICER));

    let (mut man, mut officer) = (Vec::new(), Vec::new());
    // `FUN_004130b0` → element 0x77 → anim 206 in `0x61` / `0x68`.
    let has_point = |s: &Play, sprite: usize| AnimTable::new(s.sprites[sprite].object()).has(radio::POINT_ANIM);
    let mut pointed = [!has_point(&s, gs), !has_point(&s, os)];
    let sent = s.until(1500, |s| {
        note(&mut man, s.sub(g));
        note(&mut officer, s.sub(o));
        pointed[0] |= s.sub(g) == radio::GIVE_ALERTING_REPORT_POINT && s.sprites[gs].anim == radio::POINT_ANIM;
        pointed[1] |= s.sub(o) == radio::OFFICER_INSTRUCT_GROUP_POINTING && s.sprites[os].anim == radio::POINT_ANIM;
        s.ai.seek_flags.contains_key(&gs)
    });
    assert!(sent && pointed == [true; 2], "soldier {man:x?}, officer {officer:x?}, {pointed:?}");
    let flags = s.ai.seek_flags[&gs];
    assert_eq!(flags & radio::GROUP_SEARCH_FLAGS, radio::GROUP_SEARCH_FLAGS);
    assert_eq!(flags & SEEK_FLAG_LOOK_DIRECTED != 0, dist(s.pos(o), at) > radio::GROUP_LOOK_DIST);
    let free = |s: &mut Play| s.sub(o) != radio::OFFICER_WAIT_FOR_INSTRUCTED_GROUP && !radio_busy(s, o);
    // The officer waits through the whole search, also while the man looks inside a house.
    man.extend(s.subs(g, 7500, |s| {
        assert!(s.sub(o) == radio::OFFICER_WAIT_FOR_INSTRUCTED_GROUP || s.sub(g) == dispatch::GIVE_REPORT, "officer left");
        s.sub(g) == dispatch::GIVE_REPORT
    }));
    s.until(1500, free);
    assert!(free(&mut s), "officer still waits: {man:x?}");
    use radio::*;
    for want in [RUNNING_TO_OFFICER, GIVE_ALERTING_REPORT_START, GROUP_GET_INSTRUCTED] {
        assert!(man.contains(&want), "soldier skipped {want:#x}: {man:x?}");
    }
    for want in [dispatch::RETURN_TO_OFFICER, dispatch::GIVE_REPORT] {
        assert!(man.contains(&want), "soldier skipped {want:#x}: {man:x?}");
    }
    for want in [
        OFFICER_WAIT_FOR_ALERTING_SOLDIER,
        OFFICER_GET_ALERTING_REPORT,
        OFFICER_WAIT_FOR_GROUP,
        OFFICER_INSTRUCT_GROUP_POINTING,
    ] {
        assert!(officer.contains(&want), "officer skipped {want:#x}: {officer:x?}");
    }
    s.run(200);
    assert!(!radio_busy(&s, g) && !radio_busy(&s, o));

    s.rank(o, 0);
    s.npc(g).main = DEFAULT;
    let t = s.t;
    assert!(!s.ai(|ai, s| ai.report_to_officer(s, g, at, REPORT_BODY, None, t)));
}

/// Two seek points 60..250 px apart on one layer, the first satisfying `f`.
fn seek_pair(s: &Scene, f: impl Fn(Vec2) -> bool) -> (SeekPoint, SeekPoint) {
    let pts = &s.ai.seek_points;
    pts.iter()
        .filter(|p| f(p.pos))
        .flat_map(|p| pts.iter().map(move |q| (p.clone(), q.clone())))
        .find(|(p, q)| p.layer == q.layer && (60.0..250.0).contains(&dist(p.pos, q.pos)))
        .unwrap()
}

/// P2-5 (`FUN_0043a220` with a preferred direction): the nearest same-layer point ahead
/// (`((dir − pref) + 16) % 15 ∈ {0, 1}`, `dx² + dy² < 65432`) joins the route, and flag 2 ends it with one look that
/// way from the search spot; without a direction that is the 4-way look.
#[test]
fn directional_seek_search_adds_point_ahead_and_directed_look() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let (a, b) = seek_pair(&s, |_| true);
    let at = a.pos;
    let dir = |p: Vec2| dir_from_vector(p.0 - at.0, p.1 - at.1);
    let pref = dir(b.pos);
    let pick = |bins: [i32; 2]| {
        let d2 = |p: &SeekPoint| (p.pos.0 - at.0).powi(2) + (p.pos.1 - at.1).powi(2);
        let ahead = |p: &SeekPoint| bins.contains(&((i32::from(dir(p.pos)) - i32::from(pref) + 16) % 15));
        let pts = s.ai.seek_points.iter().enumerate();
        pts.filter(|(_, p)| p.layer == a.layer && d2(p) < SEEK_DIR_SCORE && ahead(p))
            .min_by(|x, y| d2(x.1).total_cmp(&d2(y.1)))
            .map(|x| x.0)
    };
    let expected = pick([0, 1]).or_else(|| pick([2, 14]));
    assert!(expected.is_some());
    // Stand away from the spot so nothing is popped yet.
    let away = s.pos(g);
    s.place(gs, away, a.layer);
    for pref in [Some(pref), None] {
        let flags = SEEK_FLAG_LOOK_DIRECTED | if pref.is_some() { SEEK_FLAG_QUIET } else { 0 };
        s.ai(|ai, s| ai.start_seek_search_dir(s, g, at, 10.0, flags, pref, 0));
        let q = &s.ai.seek_queue[&gs];
        let last = q.back().unwrap();
        let dirs: Vec<u8> = last.dirs.iter().copied().collect();
        assert_eq!((last.point, last.pos), (None, at));
        match pref {
            Some(p) => {
                assert!(q.iter().any(|st| st.point == expected), "{expected:?} missing: {q:?}");
                assert_eq!(dirs, [p]);
            }
            None => assert!(SEEK_FALLBACK_DIRS.iter().any(|d| d.ends_with(&dirs)), "{dirs:?}"),
        }
    }
}

/// `FUN_0043a220` `param_5`: the searched place's layer counts, not the searcher's.
#[test]
fn search_uses_the_layer_of_the_searched_place() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let nav = s.nav.as_ref().unwrap();
    let one_layer = |p: Vec2| {
        let on: BTreeSet<u16> = nav.areas_at(p).into_iter().map(|a| nav.areas[a].layer).collect();
        on.len() == 1
    };
    let (SeekPoint { pos: at, layer, .. }, b) = seek_pair(&s, one_layer);
    let away = s.pos(g);
    s.place(gs, away, layer + 1);
    assert_eq!(s.ai.place_layer(&s, g, at), layer);
    let pref = Some(dir_from_vector(b.pos.0 - at.0, b.pos.1 - at.1));
    s.ai(|ai, s| ai.start_seek_search_dir(s, g, at, 10.0, SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_QUIET, pref, 0));
    let q = &s.ai.seek_queue[&gs];
    assert!(q.iter().any(|st| st.point.is_some_and(|k| s.ai.seek_points[k].layer == layer)), "{q:?}");
    let last = q.back().unwrap();
    assert_eq!((last.point, last.pos, last.layer), (None, at, layer));
}

/// A merry man the mission starts in ambush (action 134 / 136, standing) has posture 0x15 / 0x16 (`FUN_004a1450`):
/// `FUN_00489680` returns 0, so even a guard fighting him does not see him; once he stands up he is seen [bin].
#[test]
fn mission_ambush_pose_is_unseen_by_everyone() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    let (h, f) = (s.hero(), s.forward(g));
    s.beside(h, gs, 60.0, f);
    assert_eq!(s.sprites[h].anim, HIDE_START);
    assert!(s.ambush_posture(h) && s.sees(g, h) == 0.0);
    s.pose(h, STAND);
    assert!(s.sees(g, h) > 0.0);
    s.npc(g).main = ATTACKING;
    s.npc(g).target = Some(h);
    for pose in [HIDE_START, IN_BUSH] {
        s.pose(h, pose);
        assert!(s.ambush_posture(h) && s.sees(g, h) == 0.0, "{pose}");
    }
    // Crouched (the engine's own dive) is not the mission posture.
    s.mover(h).crouched = true;
    assert!(!s.ambush_posture(h));
}

/// P2-1: a crouched hero idling in a `BUSH` spot dives in (135 → 136), cannot be seen even close by and comes out
/// (137) before walking away; a searching guard with intel ≥ 31 who looks at that bush (`0x4e`) finds him.
#[test]
fn hero_hides_in_bush_and_checking_guard_finds_him() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    s.hold_others(&[]);
    let (h, nav) = (s.hero(), s.nav.as_ref().unwrap());
    // A bush whose spot reaches a walk area of its layer.
    let (at, layer) = s
        .world
        .bushes
        .bushes
        .iter()
        .find_map(|b| {
            let (a, p) = nav.resolve((f32::from(b.x), f32::from(b.y)), Some(b.layer), 24)?;
            let same = nav.areas[a].layer == b.layer && s.world.bushes.bush_at(p, Some(b.layer)).is_some();
            same.then_some((p, b.layer))
        })
        .unwrap();
    s.place(h, at, layer);
    s.order_crouch(h, true).unwrap();
    let anims = |s: &mut Play, ticks| {
        let mut seen = Vec::new();
        s.until(ticks, |s| {
            note(&mut seen, s.sprites[h].anim);
            false
        });
        seen
    };
    let seen = anims(&mut s, 80);
    assert!(seen.contains(&HIDE_ENTER) && seen.last() == Some(&IN_BUSH), "{seen:?}");
    let bush = s.bush_hidden(h);
    assert!(bush.is_some());

    let watch_from = |s: &mut Play, d| {
        s.place(gs, off(at, (0.0, 1.0), d), layer);
        s.mover(gs).dir = 0;
    };
    watch_from(&mut s, 15.0);
    assert_eq!(s.sees(g, h), 0.0);

    s.order_move(&[h], (at.0 + 60.0, at.1), false);
    assert_eq!(anims(&mut s, 60)[0], HIDE_EXIT);
    assert!(s.bush_hidden(h).is_none());
    s.order_move(&[h], at, false);
    s.run(150);
    assert_eq!(s.bush_hidden(h), bush, "did not hide again ({})", s.sprites[h].anim);

    watch_from(&mut s, 70.0);
    s.set_soldier_profile_for_test(gs, None, Some(100));
    s.free(g);
    s.set(g, SEEKING, ambush::CHECKING_AMBUSH_POINT);
    (s.npc(g).until, s.npc(g).last_seen) = (s.t + 25, at);
    assert_eq!(s.ai.checked_bush(&s, g), bush);
    s.step();
    assert_eq!(s.npc(g).target, Some(h));
}

#[test]
fn patrols_cross_buildings_and_ignore_the_outside_there() {
    let mut crossed = false;
    for (noisy, ticks) in [(false, 600), (true, 900)] {
        for (mission, path) in [("H02_Not_EC", 16), (S02, 4)] {
            let Some(mut s) = load(mission) else { return };
            s.ai.perception = noisy;
            s.wake_patrollers();
            let men: Vec<usize> = (0..s.ai.npcs.len()).filter(|&i| s.ai.npcs[i].path == Some(path)).collect();
            assert!(!men.is_empty());
            let mut visited = vec![BTreeSet::new(); men.len()];
            let mut indoors = vec![false; men.len()];
            for _ in 0..ticks {
                let shut_in: Vec<bool> = men
                    .iter()
                    .map(|&i| {
                        let sprite = s.sp(i);
                        let shut_in = s.m(sprite).climb.inside && s.sprites[sprite].hidden && s.main(i) == DEFAULT;
                        if noisy && shut_in {
                            // As loud as `MakeNoise(loc, 1)`, right at his feet.
                            let (at, z) = (s.feet_of(sprite), s.height(sprite));
                            s.noise(at, z, 500.0, nt::SCRIPT_500);
                        }
                        shut_in
                    })
                    .collect();
                s.step();
                for (k, &i) in men.iter().enumerate() {
                    indoors[k] |= shut_in[k];
                    if noisy || at_waypoint(&s.ai.npcs[i]) {
                        visited[k].insert(s.npc(i).cursor.index);
                    }
                    assert!(!noisy || !shut_in[k] || s.main(i) == DEFAULT, "{mission} {i} reacts at {}", s.t);
                }
            }
            for k in 0..men.len() {
                crossed |= noisy && indoors[k];
                assert!(visited[k].len() >= 2 || noisy && !indoors[k], "{mission} {}: {:?}", men[k], visited[k]);
            }
        }
    }
    assert!(crossed);
}

fn soldier_voice(s: &Scene, audio: &GameplayAudio, i: usize) -> bool {
    let code = audio.actor_code(s.ai.npcs[i].sprite).unwrap_or_default().to_ascii_uppercase();
    ["SDHL", "SDLN", "SDSW", "SDBW", "SDCB"].contains(&code.as_str())
}

/// WP-3 / P2-1: the barks of a report (`0x0d..=0x11`, `0x43..=0x45`) depend on its kind and are played.
#[test]
fn radio_barks_emit_and_play_through_gameplay_audio() {
    use radio::*;
    for (kind, bark) in [
        (0, Some(BARK_REPORT_PROBLEM)),
        (1, Some(BARK_REPORT_PROBLEM)),
        (2, Some(BARK_REPORT_BODY)),
        (REPORT_BODY, Some(BARK_REPORT_BODY)),
        (REPORT_MISSING, Some(BARK_REPORT_MISSING)),
        (REPORT_ENEMY, Some(BARK_REPORT_ENEMY)),
        (6, None),
    ] {
        assert_eq!(report_start_bark(kind), bark);
    }

    let gd = game_data!();
    for (kind, start, instruct) in [
        (REPORT_BODY, BARK_REPORT_BODY, BARK_OFFICER_SEARCH),
        (REPORT_MISSING, BARK_REPORT_MISSING, BARK_OFFICER_FIND_MISSING),
    ] {
        assert_eq!(officer_instruct_bark(kind), instruct);
        // A mission with a real officer (`SDOF`), so that all the WAVs exist.
        let (mut s, o, g) = [H01, "H02_Not_EC", "H03_Der_MK", "Str01_Lin_EC"]
            .iter()
            .find_map(|m| {
                let s = play(&gd, m)?;
                let audio = GameplayAudio::new(&gd, &s);
                let officer = |i: usize| audio.actor_code(s.sp(i)).is_some_and(|c| c.eq_ignore_ascii_case("SDOF"));
                let o = s.guards().into_iter().find(|&i| officer(i))?;
                let g = s.guards().into_iter().find(|&i| soldier_voice(&s, &audio, i))?;
                Some((s, o, g))
            })
            .expect("mission with an officer and a soldier");
        let (gs, os) = (s.sp(g), s.sp(o));
        s.hold_others(&[g, o]);
        s.hide_heroes();
        let (op, layer) = (s.pos(o), s.m(os).layer);
        s.place(gs, (op.0 + 40.0, op.1), layer);
        s.post(g);
        s.post(o);
        s.rank(g, 0);
        s.rank(o, 1);

        let (mut audio, mut barks) = (Audio::new_offline(&gd).unwrap(), GameplayAudio::new(&gd, &s));
        audio.set_camera_center(op);
        s.ai.bark_end_feedback = true;
        assert!(s.ai(|ai, s| ai.report_to_officer(s, g, (op.0 + 180.0, op.1), kind, None, 0)));
        let (mut said, mut played) = (Vec::new(), 0);
        s.until(600, |s| {
            let events = s.drain_action_events();
            said.extend(s.ai.radio_barks.iter().map(|b| (b.sprite, b.bark)));
            let silent = s.ai.radio_barks.is_empty();
            let n = barks.step(s, s.t, &events, &mut audio);
            played += if silent { 0 } else { n };
            for (sprite, end) in barks.drain_bark_ends() {
                s.ai.radio_bark_ended(sprite, end);
            }
            audio.render_frames(crate::audio::FRAMES_PER_TICK);
            s.ai.seek_flags.contains_key(&gs)
        });
        for want in [(gs, start), (gs, BARK_REPORT_THERE), (os, BARK_OFFICER_CALL), (os, instruct)] {
            assert!(said.contains(&want), "kind {kind}: {want:?} missing in {said:x?}");
        }
        assert!(played >= 4, "kind {kind}: {played} played");
    }
}

/// A report bark that never starts (no soldier voice, or dropped) ends the `0x60` wait
/// at once; one that plays ends at its start tick plus the WAV length in ticks (not the mixer's wall-clock
/// playback), within the 150-tick timeout.
#[test]
fn report_bark_end_is_a_sim_tick_deadline() {
    let Some(mut s) = load(H01) else { return };
    let gd = test_game_data().unwrap();
    let mut barks = GameplayAudio::new(&gd, &s);
    let bark = |sprite| vec![radio::RadioBark { sprite, bark: radio::BARK_REPORT_BODY, flags: radio::BARK_FLAGS_REPORT }];
    let h = s.hero();
    s.ai.radio_barks = bark(h);
    barks.observe_tick(&s, 7, &[]);
    assert_eq!(barks.drain_bark_ends(), [(h, 7)]);

    let g = s.guards().into_iter().find(|&i| soldier_voice(&s, &barks, i)).unwrap();
    let gs = s.sp(g);
    let mut audio = Audio::new_offline(&gd).unwrap();
    audio.set_camera_center(s.pos(g));
    s.ai.radio_barks = bark(gs);
    barks.observe_tick(&s, 20, &[]);
    barks.discard_pending();
    assert_eq!(barks.drain_bark_ends(), [(gs, 20)]);
    barks.observe_tick(&s, 40, &[]);
    barks.flush(&mut audio);
    let [(sprite, end)] = barks.drain_bark_ends()[..] else { panic!() };
    assert!(sprite == gs && (41..=40 + radio::REPORT_BARK_TIMEOUT).contains(&end), "end {end}");
    audio.render_frames(crate::audio::FRAMES_PER_TICK * 400);
    assert!(barks.drain_bark_ends().is_empty());

    // Too far to be heard: he still speaks for as long (`0x5a9749..0x5a97ab`).
    let mut barks = GameplayAudio::new(&gd, &s);
    audio.set_camera_center((s.pos(g).0 + 5000.0, s.pos(g).1));
    barks.observe_tick(&s, 40, &[]);
    assert_eq!(barks.flush(&mut audio), 0);
    let [(sprite, end)] = barks.drain_bark_ends()[..] else { panic!() };
    assert!(sprite == gs && end > 41, "end {end}");
}

/// WP-3 / P2-1: the search for a missing comrade (kind 3) spreads the officer's group along the comrade's `RAIL`.
#[test]
fn missing_comrade_report_spreads_searchers_along_comrade_rail() {
    let point = |k: u8| RailPoint {
        pos: (f32::from(k) * 100.0, 0.0),
        area: 0,
        layer: 0,
        program: Program::Script(String::new()),
    };
    let route: Vec<RailPoint> = (0..6).map(point).collect();
    // `step = (n - 1) / (count - 1)` [bin]: with 7 men on 6 points all go to the first one.
    for (men, xs) in [(3, vec![0.0, 200.0, 400.0]), (7, vec![0.0; 7]), (2, vec![0.0, 500.0]), (1, vec![0.0])] {
        assert_eq!(radio::spread_route_targets(&route, men), xs.into_iter().map(|x| (x, 0.0)).collect::<Vec<_>>());
    }

    let Some(mut s) = load(H01) else { return };
    let distinct = |pts: &[Vec2], d: f32| {
        let mut far: Vec<Vec2> = Vec::new();
        for &p in pts {
            if far.iter().all(|&q| dist(p, q) >= d) {
                far.push(p);
            }
        }
        far.len()
    };
    let points = |r: &[RailPoint]| r.iter().map(|p| p.pos).collect::<Vec<_>>();
    let rail = s.ai.rails.iter().position(|r| distinct(&points(r), 30.0) >= 4).unwrap();
    let [o, g1, g2, g3, missing] = s.guards()[..5] else { unreachable!() };
    s.hold_others(&[o, g1, g2, g3]);
    s.hide_heroes();
    // On the comrade's route: a stop out of reach would be skipped.
    let (at, layer) = (s.ai.rails[rail][0].pos, s.ai.rails[rail][0].layer);
    for (k, i) in [o, g1, g2, g3].into_iter().enumerate() {
        let sprite = s.sp(i);
        s.place(sprite, (at.0 + k as f32 * 25.0, at.1), layer);
        s.post(i);
        s.rank(i, u32::from(k == 0));
    }
    // A squad mate of g1 who walked that rail is gone.
    let ms = s.sp(missing);
    s.npc(missing).path = Some(rail);
    s.sprites[ms].hidden = true;
    let last_seen = s.npc(missing).home.0;
    let n = s.npc(g1);
    (n.squad, n.last_seen) = (vec![missing], last_seen);
    n.known.push(ms);
    s.ai(|ai, s| ai.missing_comrade_search(s, g1, 0));

    let mut sent: BTreeMap<usize, (u16, Vec2)> = BTreeMap::new();
    s.until(800, |s| {
        for i in [g1, g2, g3] {
            let sprite = s.sp(i);
            if let (false, Some(&flags)) = (sent.contains_key(&i), s.ai.seek_flags.get(&sprite)) {
                // The look without a point is at the place he was sent to.
                let place = s.ai.seek_queue.get(&sprite).and_then(|q| q.iter().rev().find(|st| st.point.is_none()));
                sent.insert(i, (flags, place.map_or(s.ai.npcs[i].last_seen, |st| st.pos)));
            }
        }
        sent.len() == 3
    });
    assert_eq!(sent.len(), 3, "{sent:?}");
    let want = radio::GROUP_SEARCH_FLAGS | radio::GROUP_MISSING_FLAG | SEEK_FLAG_LOOK_DIRECTED;
    for (flags, at) in sent.values() {
        assert_eq!(flags & want, want);
        assert!(points(&s.ai.rails[rail]).iter().any(|&p| dist(p, *at) < 1.0), "{at:?}");
    }
    assert!(distinct(&sent.values().map(|v| v.1).collect::<Vec<_>>(), 20.0) >= 2, "{sent:?}");
}

/// WP-3 / P2-5: an archer runs to an authored `NLIP` shooting point that covers the target's zone and fires there.
#[test]
fn archer_moves_to_nlip_shooting_point_and_fires() {
    let gd = game_data!();
    let xy = |p: &crate::formats::mission::ArcheryPoint| (f32::from(p.x), f32::from(p.y));
    // The hero stands in the middle of a zone, more than 160 px from all its points and less than 390 px from the
    // shooting ones, the archer at another point of it.
    let find = |s: &Play| {
        let nav = s.nav.as_ref()?;
        s.world.bushes.archery.iter().find_map(|zone| {
            let n = zone.poly.len() as f32;
            let (shoot, other): (Vec<_>, Vec<_>) = zone.points.iter().partition(|p| p.shoot);
            let c = zone.poly.iter().fold((0.0, 0.0), |c, p| (c.0 + p.0 as f32, c.1 + p.1 as f32));
            let c = (c.0 / n, c.1 / n);
            if shoot.is_empty() || zone.poly.is_empty() || !point_in_poly(&zone.poly, c.0, c.1) {
                return None;
            }
            let (_, hero) = nav.resolve(c, Some(zone.u), 32)?;
            let fits = point_in_poly(&zone.poly, hero.0, hero.1)
                && zone.points.iter().all(|q| dist(xy(q), hero) > 160.0)
                && shoot.iter().all(|q| dist(xy(q), hero) < 390.0);
            let from = other.into_iter().filter(|_| fits).find(|p| {
                shoot.iter().all(|q| dist(xy(p), xy(q)) > 40.0) && nav.resolve(xy(p), Some(p.u), 32).is_some()
            })?;
            Some(((hero, zone.u), (xy(&from), from.u)))
        })
    };
    let (mut s, g, hero, from) = ["Str01_Lin_EC", "Str03_Yor_MK", "S03_FoB_MP", "Tac01_FoA_MP", "Tac18_FoA_EC", "Emb04_FoA_MP"]
        .iter()
        .find_map(|m| {
            let s = play(&gd, m)?;
            let g = *s.npcs(|n| n.ranged && n.role == Role::Guard).first()?;
            let (hero, from) = find(&s)?;
            Some((s, g, hero, from))
        })
        .expect("archer and a zone with room");
    let (gs, h) = (s.sp(g), s.hero());
    s.stand(h);
    s.hold_others(&[g]);
    s.no_walls();
    s.place(h, hero.0, hero.1);
    s.place(gs, from.0, from.1);
    s.attack(g, h);
    let mut sprinted = false;
    let shot = s.until(600, |s| {
        sprinted |= s.sub(g) == ARCHER_FINAL_SPRINT;
        let there = s.ai.archery.posts.get(&gs).is_some_and(|p| {
            let pt = &s.world.bushes.archery[p.path].points[p.point];
            p.holding && pt.shoot && dist(s.pos(g), xy(pt)) < 24.0
        });
        s.count(|e| matches!(e, ActionEvent::ArrowShot { by, target, .. } if (*by, *target) == (gs, h))) > 0 && there
    });
    assert!(shot && sprinted, "sprinted {sprinted}, {:?}, sub {}", s.pos(g), sub::name(s.sub(g)));
}

/// Cheat `PAM` (`FUN_0045dce0` → `DAT_006c07de`): the soldier swordfight decision `FUN_0043db20` returns at `0x43e329`,
/// so a guard in melee contact never picks a strike.
#[test]
fn pam_cheat_stops_guard_strikes() {
    for stupid in [false, true] {
        let Some((mut s, g, gs)) = guard_in(H01) else { return };
        let (h, f) = (s.hero(), s.forward(g));
        s.beside(h, gs, 32.0, f);
        s.ai.stupid_melee = stupid;
        s.fight(g, h, 0);
        assert_eq!(s.until(200, |s| s.strikes(gs, h) > 0), !stupid);
        assert_eq!(s.strike_flash.contains_key(&gs), !stupid, "he flashes when he decides to strike");
    }
}

// shields and the phalanx

/// A mission with shield soldiers (and an archer when `archer`), the first shield soldier facing
/// open ground: walkable 60..300 px in front and 80 px to both sides of the 250 px point.
fn shield_mission(archer: bool) -> Option<(Play, Vec<usize>, Option<usize>)> {
    let gd = test_game_data()?;
    let mut list = missions(&gd);
    list.sort_by_key(|m| !m.starts_with("Emb01"));
    let found = list.iter().filter_map(|m| play(&gd, m)).find_map(|s| {
        let nav = s.nav.as_ref()?;
        let mut bearers = s.npcs(|_| true);
        bearers.retain(|&i| s.ai.can_bear_shield(&s, i));
        let arch = s.npcs(|n| n.ranged && n.role == Role::Guard).first().copied();
        if bearers.len() < 2 || archer && arch.is_none() {
            return None;
        }
        let open = bearers.iter().position(|&g| {
            let (p, f, layer) = (s.pos(g), s.forward(g), s.m(s.sp(g)).layer);
            let front = [60.0, 100.0, 150.0, 200.0, 250.0, 300.0, -40.0].map(|d| (d, 0.0));
            front
                .into_iter()
                .chain([(250.0, 80.0), (250.0, -80.0), (0.0, 60.0)])
                .all(|(d, side)| on_ground(nav, off(off(p, f, d), left(f), side), layer))
        })?;
        bearers[..=open].rotate_right(1);
        Some((s, bearers, arch))
    });
    Some(found.expect("a shield soldier on open ground"))
}

/// The hero at `d` px in front of NPC `g`, who attacks him; no obstacles in sight.
fn face_off(s: &mut Play, g: usize, d: f32) -> usize {
    s.no_walls();
    let (h, gs, f) = (s.hero(), s.sp(g), s.forward(g));
    s.stand(h);
    s.beside(h, gs, d, f);
    s.attack(g, h);
    h
}

/// `FUN_00447070`: a shield soldier facing a PC in the bow stance 200 px away stops and raises his
/// shield (0xb7, anim 170 → 171); when the PC leaves the bow stance he lowers it and goes back to
/// the melee chase (`FUN_00430300(0)`).
#[test]
fn shield_soldier_shields_against_a_bow_and_lowers_it_for_melee() {
    let Some((mut s, b, _)) = shield_mission(false) else { return };
    let (g, gs) = (b[0], s.sp(b[0]));
    let h = face_off(&mut s, g, 200.0);
    s.hold_others(&[g]);
    let aim = |s: &mut Play| {
        s.pose(h, ids::BOW_DRAW);
        s.step();
    };
    while !(s.sub(g) == PROTECTING_WITH_SHIELD && s.shield_raised(gs)) {
        assert!(s.t < 60, "{}: no shield (sub {})", s.mission_name, sub::name(s.sub(g)));
        aim(&mut s);
    }
    assert!(s.ai.phalanx.prev.is_empty() && s.ai.phalanx.next.is_empty(), "alone: no line");
    let mut held = false;
    for _ in 0..30 {
        aim(&mut s);
        held |= s.sprites[gs].anim == crate::actions::shield::SHIELD_HOLD;
        assert_eq!(s.npc(g).target, Some(h));
    }
    assert!(held && dist(s.feet_of(gs), s.feet_of(h)) > 120.0);
    // If the shield went up before he drew, the advance now includes the draw and first strides.
    let down = (0..75).any(|_| {
        s.stand(h);
        s.sprites[h].anim = STAND;
        s.step();
        !s.shield_raised(gs) && !matches!(s.sub(g), PROTECTING_WITH_SHIELD | ADVANCING_WITH_SHIELD)
    });
    assert!(down, "{}", sub::name(s.sub(g)));
}

/// `FUN_004477c0` / `FUN_00447e50`: a second shield soldier joins the first one's line 25 px to
/// his side (0xbc → 0xbb), both shields up and linked; an enemy within 100 px breaks the line
/// (`FUN_00449940`) and neither joins a line again (`+0x22e`).
#[test]
fn shield_soldiers_form_a_phalanx_and_break_it_up_close() {
    let Some((mut s, b, _)) = shield_mission(false) else { return };
    let (g1, g2) = (b[0], b[1]);
    let (s1, s2) = (s.sp(g1), s.sp(g2));
    let h = face_off(&mut s, g1, 250.0);
    let f = s.forward(g1);
    s.beside(s2, s1, 60.0, left(f));
    s.attack(g2, h);
    s.hold_others(&[g1, g2]);
    for _ in 0..3 {
        s.pose(h, ids::BOW_DRAW);
        (s.npc(g2).until, s.npc(g2).sub) = (u64::MAX, ONPOST);
        s.step();
    }
    s.attack(g2, h);
    let mut ran = false;
    let formed = (0..297).any(|_| {
        s.pose(h, ids::BOW_DRAW);
        s.step();
        ran |= [g1, g2].iter().any(|&g| s.sub(g) == RUNNING_TO_PHALANX);
        let line = s.ai.phalanx.line(g1);
        line.len() == 2
            && line.contains(&g2)
            && [g1, g2].iter().all(|&g| s.sub(g) == PHALANX && s.shield_raised(s.sp(g)))
    });
    assert!(formed && ran, "{}: {} / {}", s.mission_name, sub::name(s.sub(g1)), sub::name(s.sub(g2)));
    let gap = dist(s.feet_of(s1), s.feet_of(s2));
    assert!((15.0..=45.0).contains(&gap), "side by side ~25 px: {gap}");
    s.beside(h, s1, 60.0, f);
    let broken = s.until(60, |s| {
        let p = &s.ai.phalanx;
        p.prev.is_empty() && p.next.is_empty() && p.retired.contains(&g1)
    });
    assert!(broken, "{:?}", s.ai.phalanx);
    assert!(s.ai.phalanx_slot(&s, g2).is_none());
}

/// `FUN_00449170` + `FUN_004303e0` code 0xe: an archer without cover makes a shield soldier raise
/// his shield; the archer pairs with him and runs 30 px behind him (0xb9) before shooting.
#[test]
fn archer_runs_behind_a_shield_bearer() {
    let Some((mut s, b, Some(a))) = shield_mission(true) else { return };
    let (g, gs, asp) = (b[0], s.sp(b[0]), s.sp(a));
    let h = face_off(&mut s, g, 250.0);
    let f = s.forward(g);
    s.beside(asp, gs, 60.0, left(f));
    s.hold_others(&[g, a]);
    s.attack(a, h);
    s.npc(a).sub = ONPOST;
    while !s.shield_raised(gs) {
        assert!(s.t < 40, "the uncovered archer needs a shield: {}", sub::name(s.sub(g)));
        s.npc(a).until = u64::MAX;
        s.step();
    }
    s.attack(a, h);
    let running = |s: &Play| s.sub(a) == BOW_RUNNING_BEHIND_SHIELD_BEARER;
    assert!(s.until(300, |s| running(s)), "{}", sub::name(s.sub(a)));
    assert_eq!(s.ai.phalanx.bearer_of.get(&a), Some(&g));
    assert!(s.until(300, |s| !running(s)));
    let [bearer, archer, hero] = [gs, asp, h].map(|i| s.feet_of(i));
    let gap = dist(bearer, archer);
    assert!(gap <= phalanx::ARCHER_BEHIND + phalanx::ARCHER_SLACK + 5.0, "{gap}");
    assert!(dist(archer, hero) > dist(bearer, hero));
}

// noises

/// Game.exe has no sword-blow noise: what draws nearby soldiers to a fight is the victim's hit cry
/// (`0x48ec70`, noise type 7, 70 px), which `FUN_00433830` answers with SEEKING HEARDSTEPS (0xf8) at
/// the cry [bin].
#[test]
fn hit_cry_draws_only_guards_within_70px() {
    for (away, expect) in [(50.0, true), (110.0, false)] {
        let Some((mut s, g, gs)) = lone_guard() else { return };
        let (bs, f) = (s.sp(s.other_guard(&[g])), s.forward(g));
        s.beside(bs, gs, away, back(f));
        s.hit(bs, 1, 0);
        let cry = |n: &Noise| (n.source, n.game_type, n.radius) == (bs, nt::CRY, 70.0);
        assert!(s.actions.stimuli.noises.iter().any(cry), "{:?}", s.actions.stimuli.noises);
        let heard = s.until(5, |s| {
            let seeks = [SEEKING_HEARDSTEPS_PRE_REACTIONTIME, SEEKING_HEARDSTEPS_REACTIONTIME, SEEKING_JUST_WATCHING];
            s.main(g) == SEEKING && seeks.contains(&s.sub(g))
        });
        assert_eq!(heard, expect, "{away} px");
    }
}

/// `FUN_00433830` has no case for noise types 0 (projectile impact) and 4 / 5 / 6 (the startled
/// animal calls of `0x46f290`): a soldier ignores them even at its feet [bin].
#[test]
fn soldiers_ignore_projectile_and_animal_noise_types() {
    for ty in [nt::PROJECTILE_IMPACT, nt::ANIMAL_1, nt::ANIMAL_5, nt::ANIMAL_3, nt::NONE] {
        let Some((mut s, g, gs)) = lone_guard() else { return };
        let (at, z) = (s.feet_of(gs), s.height(gs));
        s.noise(at, z, 500.0, ty);
        s.run(5);
        assert_eq!(s.main(g), DEFAULT, "noise type {ty}");
    }
}

/// Footsteps (`FUN_00433830` types 3 / 0xd): a soldier with profile flag 0x10 only looks, side
/// glance included, and stays on his post; the others wait `T(60)` ticks scaled by intelligence
/// (`FUN_00438620`), face the noise, walk towards it and look around where they end up.
#[test]
fn footsteps_send_only_soldiers_free_to_leave_their_post() {
    for (flags, way) in [
        (0xf1, &[SEEKING_HEARDSTEPS_PRE_REACTIONTIME, SEEKING_JUST_WATCHING, SEEKING_JUST_WATCHING_SIDEWARDS, ONPOST]),
        (0xe1, &[SEEKING_HEARDSTEPS_PRE_REACTIONTIME, SEEKING_HEARDSTEPS_REACTIONTIME, SEEKING_HEARDSTEPS, SEEKPOINT_WATCHING]),
    ] {
        let Some((mut s, g, gs)) = guard_in(H01) else { return };
        s.actions.set_soldier_flags(gs, flags);
        s.actions.set_soldier_rank(gs, 0);
        let at = s.ahead(g, 100.0);
        s.ai(|ai, s| ai.hear_noise(s, g, at, nt::FOOTSTEPS, 0));
        let intel = u64::from(s.soldier_raw_intel(gs));
        assert_eq!(s.npc(g).until, (60 * (100 - intel)) / 100 + 1, "T(60) with intel {intel}");
        let mut closest = f32::MAX;
        let subs = s.subs(g, 900, |s| {
            closest = closest.min(dist(s.pos(g), at));
            false
        });
        assert_eq!(subs[..4], *way, "{subs:x?}");
        assert_eq!(subs.last(), Some(&ONPOST), "{subs:x?}");
        if flags == 0xf1 {
            assert!(subs.len() == 4 && closest > 50.0, "{subs:x?}, {closest}");
        } else {
            assert!(!subs.contains(&SEEKPOINT) && closest < 20.0, "{subs:x?}, {closest}");
        }
    }
}

// archers

/// An archer alone in the open (no shield bearer, no shooting path), with the hero `d` px ahead of him.
fn archer_duel(d: f32) -> Option<(Play, usize, usize)> {
    let gd = test_game_data()?;
    let found = [H01, "H02_Not_EC", "H03_Der_MK"].iter().find_map(|m| {
        let mut s = play(&gd, m)?;
        s.no_walls();
        s.world.bushes.archery.clear();
        let h = s.hero();
        s.stand(h);
        let g = s.npcs(|n| n.ranged && n.role == Role::Guard).into_iter().find(|&g| {
            let layer = s.m(s.sp(g)).layer;
            let nav = s.nav.as_ref().unwrap();
            s.ai.walk_ok(&s, g, s.pos(g), s.ahead(g, -120.0)) && nav.locate(s.ahead(g, d), Some(layer)).is_some()
        })?;
        let (at, layer) = (s.ahead(g, d), s.m(s.sp(g)).layer);
        s.place(h, at, layer);
        s.hold_others(&[g]);
        s.attack(g, h);
        Some((s, g, h))
    });
    Some(found.expect("archer in the open"))
}

/// `FUN_004303e0` code 0xa: the first arrow leaves after the aim time `(110 − skill) / 2` (`0x42af45`),
/// and the following ones are an aim time plus the shot apart; the archer never comes closer.
#[test]
fn archer_aims_before_each_shot() {
    let Some((mut s, g, h)) = archer_duel(250.0) else { return };
    let (gs, start) = (s.sp(g), s.pos(g));
    let aim = u64::from((110 - s.ranged_skill(gs)) / 2);
    let (mut shots, mut anims) = (Vec::new(), Vec::new());
    s.until(600, |s| {
        s.heal(h);
        note(&mut anims, s.sprites[gs].anim);
        shots.extend((0..s.shots(gs)).map(|_| s.t));
        shots.len() == 3
    });
    assert_eq!(shots.len(), 3, "{shots:?}, sub {}", sub::name(s.sub(g)));
    assert!(shots[0] > aim && shots.windows(2).all(|w| w[1] - w[0] >= aim), "{shots:?} (aim {aim})");
    assert!(dist(s.pos(g), start) < 5.0);

    // The bow goes up once and comes down when he has to run (elements 0x1d, 0x23, 0x20).
    let up = anims.iter().position(|&a| a == ids::BOW_DRAW).unwrap();
    let round = [ids::BOW_STRETCH, ids::BOW_HOLD, ids::BOW_SHOOT];
    assert!(anims[up + 1..].iter().zip(round.iter().cycle()).all(|(a, b)| a == b), "{anims:?}");
    assert!(s.until(100, |s| s.sprites[gs].anim == ids::BOW_HOLD) && s.reloaded().npc_bow_up(gs));
    let at = s.ahead(g, 60.0);
    s.mover(h).pos = at;
    anims.clear();
    s.until(200, |s| {
        s.heal(h);
        note(&mut anims, s.sprites[gs].anim);
        dist(s.pos(g), start) > 5.0
    });
    let down = anims.iter().position(|&a| a == ids::BOW_RELAX).unwrap_or_else(|| panic!("{anims:?}"));
    assert!(anims[down + 1] == ids::BOW_PUT_AWAY && !s.npc_bow_up(gs), "{anims:?}");
}

/// Code 0x14: every shot of a soldier takes an arrow; with none left and no reserve in the mission he
/// flees (`FUN_00433680` → code 3).
#[test]
fn archer_without_arrows_flees() {
    let Some((mut s, g, h)) = archer_duel(250.0) else { return };
    assert!(s.ai.reserves.is_empty());
    let gs = s.sp(g);
    s.ai.archery.quiver.insert(gs, 2);
    let mut shots = 0;
    let fled = s.until(900, |s| {
        s.heal(h);
        shots += s.shots(gs);
        s.main(g) == FLEEING
    });
    assert!(fled && shots == 2, "{shots} shots, sub {}", sub::name(s.sub(g)));
    assert_eq!(s.ai.archery.quiver[&gs], 0);
    assert_ne!(s.sub(g), RUN_FOR_ARROWS);
}

/// `(6, 0xdf)`: an archer out of arrows runs to the house with the reserve, whatever he sees, and comes
/// away with 20 arrows, searching for the enemy.
#[test]
fn archer_fetches_arrows_from_the_reserve() {
    let gd = game_data!();
    // Shipped reserves (last byte of the `CAVE` records, `0x4c2078`); one record per enterable house.
    let mut fetched = false;
    for (m, houses) in [("H07", vec![34]), ("S01", vec![7, 19, 37]), ("Str03", vec![2, 45, 67])] {
        let name = missions(&gd).into_iter().find(|n| n.starts_with(m)).unwrap();
        let mut s = play(&gd, &name).unwrap();
        assert_eq!(s.ai.reserves, houses, "{name}");
        let cave = &s.mission.raw.iter().find(|c| c.tag == "CAVE").unwrap().data;
        let n = u16::from_le_bytes([cave[0], cave[1]]) as usize;
        assert_eq!(n, s.level.buildings.iter().filter(|b| b.is_building).count(), "{name}");
        let h = s.hero();
        for g in s.npcs(|n| n.ranged && n.role == Role::Guard) {
            if fetched {
                break;
            }
            let (gs, p) = (s.sp(g), s.pos(g));
            let layer = s.m(gs).layer;
            s.hold_others(&[g]);
            s.place(h, (p.0 + 60.0, p.1), layer);
            s.stand(h);
            s.attack(g, h);
            s.npc(g).sub = BOW_LOADING;
            s.ai.archery.quiver.insert(gs, 0);
            let runs = |s: &Play| s.sub(g) == RUN_FOR_ARROWS;
            let full = |s: &Play| s.ai.archery.quiver[&gs] == archery::QUIVER;
            let ran = s.until(300, |s| {
                s.heal(h);
                runs(s)
            });
            s.until(if ran { 6000 } else { 0 }, |s| {
                s.heal(h);
                full(s) || !runs(s)
            });
            if full(&s) {
                assert_eq!(s.main(g), SEEKING);
                fetched = true;
            }
        }
    }
    assert!(fetched, "nobody fetched arrows");
}

/// Codes 0xb and 0x12: a hero walking up to an archer drives him back sooner than one standing
/// still at the same distance (`FUN_00445510`), and one out of bow range is only watched.
#[test]
fn archer_retires_by_gait_and_watches_out_of_range() {
    for (d, away, gait, retires) in [
        (170.0, false, None, false),
        (140.0, false, None, true),
        (170.0, false, Some(false), true),
        (260.0, false, Some(true), true),
        (90.0, true, Some(true), false),
    ] {
        let Some((mut s, g, h)) = archer_duel(d) else { return };
        let (gp, hp) = (s.pos(g), s.feet_of(h));
        let m = s.mover(h);
        m.dir = (dir_from_vector(gp.0 - hp.0, gp.1 - hp.1) + if away { 8 } else { 0 }) & 15;
        if let Some(running) = gait {
            (m.running, m.next) = (running, 0);
            m.path = vec![PathPoint { pos: gp, area: 0, layer: 0, link: None }];
        }
        assert_eq!(Ai::archer_in_danger(&s, gp, h), retires, "{d} {away} {gait:?}");
    }

    let Some((mut s, g, h)) = archer_duel(300.0) else { return };
    let (gs, far) = (s.sp(g), s.ahead(g, 450.0));
    s.mover(h).pos = far;
    let layer = Some(s.m(h).layer);
    assert!(s.ai(|ai, s| ai.chase_archer(s, g, h, far, layer, 1)));
    assert_eq!((s.sub(g), s.npc(g).next_act), (BOW_OBSERVING, 51));
    assert!(!s.npc_busy(gs) && !s.m(gs).is_moving());
}

/// Noise heights (`FUN_0048cca0` `noise+0x16` and `FUN_0048cec0` `(x, y + z, z)`): a guard on a raised wall hears a
/// 70 px cry on his own level but not one on the ground below; pending noise heights survive a save (v30).
#[test]
fn guard_on_wall_hears_same_level_noise_with_its_height() {
    let wall_guard = || {
        let mut s = load("H02_Not_EC")?;
        let g = s.guards().into_iter().find(|&g| s.height(s.sp(g)) >= 80.0).unwrap();
        let gs = s.sp(g);
        s.hold_others(&[g]);
        s.post(g);
        s.hide_heroes();
        Some((s, g, gs))
    };
    let Some((mut s, g, gs)) = wall_guard() else { return };
    let bs = s.sp(s.other_guard(&[g]));
    let (at, area, layer, z) = (s.m(gs).pos, s.m(gs).area, s.m(gs).layer, s.height(gs));
    s.put(bs, (at.0 + 35.0, at.1), area, layer);
    let cry_z = s.height(bs);
    assert!((cry_z - z).abs() < 15.0, "{z} {cry_z}");
    s.hit(bs, 1, 0);
    let cry = s.actions.stimuli.noises.iter().find(|n| n.source == bs && n.game_type == nt::CRY).unwrap();
    assert!((cry.z - cry_z).abs() < 1e-3, "{cry:?}");
    assert!(s.until(5, |s| s.main(g) == SEEKING));

    let (mut s, g, gs) = wall_guard().unwrap();
    let [x, y, _] = s.ai.point3(&s, gs);
    s.noise((x, y), 0.0, 70.0, nt::CRY);
    s.run(5);
    assert_eq!(s.main(g), DEFAULT);

    let mut s = load("H02_Not_EC").unwrap();
    s.noise(at, z, 70.0, nt::CRY);
    s.actions.stimuli.noises[0].source = gs;
    s.actions.stimuli.heard.push(Heard { pos: at, z, radius: 400.0, source: gs, kind: HeardKind::Whistle, to: None });
    let back = s.reloaded();
    assert_eq!(back.actions.stimuli.noises, s.actions.stimuli.noises);
    assert_eq!(back.actions.stimuli.heard, s.actions.stimuli.heard);
}

/// The first reserve of S01, the only one left: an archer, and the link of its door.
fn one_reserve() -> Option<(Play, usize, usize)> {
    let mut s = load("S01_Not_VL")?;
    s.ai.perception = false;
    let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard && n.ranged).unwrap();
    s.ai.reserves.truncate(1);
    let houses = s.level.buildings.iter().enumerate().filter(|(_, b)| b.is_building);
    let (k, house) = houses.clone().nth(s.ai.reserves[0]).unwrap();
    let door: usize = s.level.buildings[..k].iter().map(|b| b.doors.len()).sum();
    let links = &s.nav.as_ref().unwrap().door_links;
    let link = (door..door + house.doors.len()).find_map(|d| *links.get(d)?).unwrap();
    Some((s, g, link))
}

/// An archer whose reserve door cannot be approached within `ARRIVED` (24 px), e.g. because `nav.resolve` snaps it
/// 30 px short, flees instead of looping in `RUN_FOR_ARROWS`; one right under an `NLIP` point of the layer above him
/// does not hold it; `FUN_00417ed0`: doors locked for soldiers and houses with a hero inside are no reserves.
#[test]
fn archer_reserve_and_post_do_not_loop_or_match_wrong_layer() {
    let Some((mut s, g, link)) = one_reserve() else { return };
    let (gs, h) = (s.sp(g), s.hero());
    let nav = s.nav.as_ref().unwrap();
    let door = nav.links[link].a.area;
    let area = &nav.areas[door];
    // A door point outside its area that snaps back more than 25 px.
    let (outside, snapped) = area
        .outline
        .iter()
        .flat_map(|&v| (0..16).map(move |d| crate::actions::items::dir_offset(d, 32.0)).map(move |o| (v.0 + o.0, v.1 + o.1)))
        .filter(|&p| !area.contains(p))
        .find_map(|p| {
            let (a, q) = nav.resolve(p, Some(area.layer), 48)?;
            (a == door && (q.0 - p.0).hypot(q.1 - p.1) > 25.0).then_some((p, q))
        })
        .unwrap();
    let layer = area.layer;
    s.nav.as_mut().unwrap().links[link].a.pos = outside;
    s.put(gs, snapped, Some(door), layer);
    s.ai.archery.quiver.insert(gs, 0);
    s.set(g, FLEEING, RUN_FOR_ARROWS);
    s.npc(g).target = Some(h);
    s.run(20);
    assert_ne!(s.sub(g), RUN_FOR_ARROWS);

    let (at, upper, path) = (s.m(gs).pos, s.m(gs).layer + 1, s.world.bushes.archery.len());
    let (x, y) = (at.0.round() as u16, at.1.round() as u16);
    let point = crate::formats::mission::ArcheryPoint { x, y, area: 0, u: upper, shoot: true, u2: 0 };
    let zone = crate::formats::mission::ArcheryPath { area: 0, u: upper, poly: Vec::new(), points: vec![point] };
    s.world.bushes.archery.push(zone);
    s.ai.archery.posts.insert(gs, archery::Post { path, point: 0, dir: 1, holding: false });
    s.set(g, ATTACKING, ARCHER_FINAL_SPRINT);
    s.ai(|ai, s| ai.archer_running(s, g, at));
    assert!(!s.ai.holds_shooting_point(g));

    let (mut s, g, link) = one_reserve().unwrap();
    let (h, house) = (s.hero(), s.nav.as_ref().unwrap().links[link].b.area);
    assert!(s.ai.arrow_reserve(&s, g).is_some());
    s.mover(h).area = Some(house);
    s.mover(h).climb.inside = true;
    assert!(s.ai.arrow_reserve(&s, g).is_none(), "a hero inside");
    s.mover(h).climb.inside = false;
    s.nav.as_mut().unwrap().links[link].door_flags[1] = true;
    assert!(s.ai.arrow_reserve(&s, g).is_none(), "locked for soldiers");
}

// officers and their men

/// The officer of [`lone_guard`], `n` other guards of whom the first is a free soldier 60 px behind him.
fn officer_and_man(n: usize) -> Option<(Play, usize, Vec<usize>)> {
    let (mut s, o, os) = lone_guard()?;
    let others: Vec<usize> = s.guards().into_iter().filter(|&i| i != o).take(n).collect();
    let (m, f) = (others[0], s.forward(o));
    let ms = s.sp(m);
    s.free(m);
    s.rank(o, 1);
    s.rank(m, 0);
    s.beside(ms, os, 60.0, back(f));
    s.post(m);
    Some((s, o, others))
}

/// Case 0x69 (`0x4272e3`): an officer without initiative sends a man to a body more than 150 px off, who finds
/// it himself; he goes himself to a nearer one, and so does one with initiative. A man who has looked at that body
/// before reports at once (`0x428799`).
#[test]
fn officer_sends_a_man_to_a_far_body() {
    for (d, initiative, examined, sends) in
        [(220.0, 0, false, true), (100.0, 0, false, false), (220.0, 60, false, false), (220.0, 0, true, true)]
    {
        let Some((mut s, o, others)) = officer_and_man(2) else { return };
        let (m, os, body, f) = (others[0], s.sp(o), s.sp(others[1]), s.forward(o));
        s.actions.set_soldier_quick_skill(os, initiative);
        s.beside(body, os, d, f);
        s.hit(body, 500, 0);
        s.npc(m).known.push(body);
        if examined {
            s.ai.examined.insert((m, body));
        }
        s.ai(|ai, s| ai.on_body_seen(s, o, body, 0));
        let (mut officer, mut man, mut found) = (Vec::new(), Vec::new(), false);
        s.until(900, |s| {
            note(&mut officer, s.sub(o));
            note(&mut man, s.sub(m));
            found |= s.npc(m).body == Some(body);
            false
        });
        let case = format!("{d} px, initiative {initiative}, {examined}: officer {officer:x?}, man {man:x?}");
        if examined {
            assert!(officer.contains(&dispatch::GET_REPORT) && man.contains(&dispatch::GIVE_REPORT), "{case}");
            assert!(!man.contains(&SEEKING_BODY), "{case}");
            assert!(!radio_busy(&s, o) && !radio_busy(&s, m), "{case}");
        } else {
            assert_eq!(officer.contains(&dispatch::WAIT_FOR_INSTRUCTED_SOLDIER), sends, "{case}");
            assert_eq!((officer.contains(&SEEKING_BODY), found), (!sends, sends), "{case}");
        }
    }
}

/// `0x43c995`: a man on an errand reports a body to the officer who sent him, who then calls a group
/// (`0x58`); a member of a group runs back to him, who calls again only after a missing comrade (`0x69`).
#[test]
fn man_sent_out_reports_a_body_to_his_officer() {
    use radio::{REPORT_BODY, REPORT_ENEMY, REPORT_MISSING, Radio};
    let (alone, grouped) = (dispatch::WAIT_FOR_INSTRUCTED_SOLDIER, radio::OFFICER_WAIT_FOR_INSTRUCTED_GROUP);
    for (state, kind, calls) in [(alone, 2, true), (grouped, REPORT_MISSING, true), (grouped, REPORT_ENEMY, false)] {
        let Some((mut s, o, others)) = officer_and_man(1) else { return };
        let (m, os, f) = (others[0], s.sp(o), s.forward(o));
        let ms = s.sp(m);
        s.beside(ms, os, 100.0, f);
        s.post(m);
        let at = s.pos(m);
        s.ai(|ai, s| {
            ai.set(m, SEEKING, SEEKPOINT, u64::MAX);
            let link = (state == alone).then_some(m);
            ai.radio.insert(o, Radio { link, group: vec![m], kind, ..Default::default() });
            ai.set(o, SEEKING, state, 30);
            assert_eq!(ai.officer_waiting_for(m), Some(o));
            assert!(ai.report_to_officer(s, m, at, REPORT_BODY, None, 0));
        });
        assert_eq!(s.sub(m), if state == alone { radio::RUNNING_TO_OFFICER } else { dispatch::RETURN_TO_OFFICER });
        assert_eq!(s.until(600, |s| s.sub(o) == radio::OFFICER_GET_ALERTING_REPORT), calls, "{state:#x}, kind {kind}");
    }
}

/// The reporter points only when the officer does not deal with something as important (`0x42c664`).
#[test]
fn reporter_points_unless_the_officer_knows_worse() {
    use radio::{REPORT_BODY, REPORT_ENEMY, REPORT_MISSING, points_for};
    for k in [REPORT_MISSING, REPORT_BODY, REPORT_ENEMY] {
        assert!(points_for(k, 0) && !points_for(k, REPORT_ENEMY));
    }
    assert!(points_for(REPORT_ENEMY, REPORT_BODY) && !points_for(REPORT_BODY, REPORT_MISSING));
}

/// A soldier leaves a body to an officer he sees who knows of it too (`0x443c40`).
#[test]
fn soldier_leaves_a_body_to_the_officer_who_saw_it() {
    for knows in [true, false] {
        let Some((mut s, g, gs)) = lone_guard() else { return };
        let o = s.other_guard(&[g]);
        let (os, body, f) = (s.sp(o), s.sp(s.other_guard(&[g, o])), s.forward(g));
        s.free(o);
        s.rank(o, 1);
        s.beside(os, gs, 80.0, f);
        s.beside(body, gs, 160.0, f);
        s.hit(body, 500, 0);
        if knows {
            s.npc(o).known.push(body);
        }
        let left = s.ai(|ai, s| {
            ai.on_body_seen(s, g, body, 0);
            ai.delegate_body(s, g, 20)
        });
        assert_eq!((left, s.sub(g) == dispatch::ASKING_OFFICER), (knows, knows));
    }
}

/// Are the lone guard and the hero `d` px from him opponents, with the guard in substate `sub`?
fn opponents(s: &mut Play, g: usize, h: usize, d: f32, sub: u8) -> bool {
    let gs = s.sp(g);
    s.beside(h, gs, d, (1.0, 0.0));
    (s.npc(g).sub, s.npc(g).target) = (sub, Some(h));
    s.ai(|ai, s| {
        ai.update_fights(s);
        ai.has_opponents(s, h)
    })
}

/// `FUN_0047cb00`: two who crossed swords stay opponents up to the longer reach of the two, whatever the
/// guard does; not beyond, and not when one is down, netted or gone.
#[test]
fn sword_opponents_last_up_to_the_reach() {
    let Some((mut s, g, gs)) = guard_in(H01) else { return };
    let h = s.hero();
    let reach = [h, gs].into_iter().filter_map(|i| s.sword_of(i)).map(|p| p.dist[3]).max().unwrap();
    let reach = f32::from(reach);
    for (d, sub, fight) in [
        (60.0, RUNNING_TO_ENEMY, false),
        (60.0, SWORDFIGHT, true),
        (reach - 5.0, RUNNING_TO_ENEMY, true),
        (reach + 5.0, RUNNING_TO_ENEMY, false),
        (60.0, RUNNING_TO_ENEMY, false),
        (60.0, SWORDFIGHT, true),
    ] {
        assert_eq!(opponents(&mut s, g, h, d, sub), fight, "{d} {sub:#x}");
    }
    for hidden in [true, false] {
        s.sprites[gs].hidden = hidden;
        assert_eq!(opponents(&mut s, g, h, 60.0, SWORDFIGHT), !hidden);
    }
    s.actions.npcs.get_mut(&gs).unwrap().netted = Some(0);
    s.ai.set_item_state(gs, WONDERING, UNDER_NET, u64::MAX);
    assert!(!opponents(&mut s, g, h, 60.0, UNDER_NET) && !s.ai.fights.contains(&(h, gs)));
    s.actions.npcs.get_mut(&gs).unwrap().netted = None;
    assert!(opponents(&mut s, g, h, 60.0, SWORDFIGHT));
    s.hit(gs, 500, 0);
    assert!(!opponents(&mut s, g, h, 60.0, SWORDFIGHT));
}

// searching and being shot at

/// `FUN_0043d530` → `FUN_00412240(pos, !flags >> 2 & 1)`: a searcher runs from stop to stop, with flag
/// 4 he walks.
#[test]
fn searcher_runs_between_stops_unless_flag_4() {
    for (flags, run) in [(SEEK_FLAG_LOST_ENEMY, true), (SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_WALK, false)] {
        let Some((mut s, g, gs)) = lone_guard() else { return };
        let at = s.pos(g);
        s.ai(|ai, s| ai.start_seek_search_with_flags(s, g, at, 400.0, flags, 0));
        let mut left = false;
        s.until(600, |s| {
            if s.sub(g) == SEEKPOINT && s.m(gs).is_moving() {
                assert_eq!(s.m(gs).running, run, "flags {flags:#x}");
                left = true;
            }
            false
        });
        assert!(left, "flags {flags:#x}");
    }
}

/// `0x427bb0..0x427c61`: on arrival the looks back to where he came from are dropped.
#[test]
fn searcher_does_not_look_back_the_way_he_came() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let at = s.pos(g);
    s.mover(gs).dir = 3;
    s.ai(|ai, s| {
        ai.start_seek_search_with_flags(s, g, at, 0.0, SEEK_FLAG_LOOK_DIRECTED, 0);
        ai.seek_queue.get_mut(&gs).unwrap()[0].dirs = (0..16).collect();
        ai.arrive_at_seek(s, g, 0);
    });
    let mut looks: Vec<u8> = s.ai.seek_queue[&gs][0].dirs.iter().copied().chain([s.actions.turning.get(&gs).copied().unwrap_or(3)]).collect();
    looks.sort_unstable();
    assert_eq!(looks, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 13, 14, 15], "facing 3, so 10..=12 are behind him");
}

/// An unreachable search spot is skipped like any other stop (`0x42cdc8`): back to duty.
#[test]
fn unreachable_search_spot_is_skipped() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    s.ai(|ai, s| ai.start_seek_search_with_flags(s, g, (-9000.0, -9000.0), 0.0, SEEK_FLAG_LOOK_DIRECTED, 0));
    assert_eq!(s.main(g), DEFAULT);
    assert!(!s.ai.seek_queue.contains_key(&gs));
}

/// `FUN_00438cb0(0xf)`: busy guards in WONDERING / SEEKING only mind what matters more than what they
/// are doing. Searching is rank 5, a noise 2, the steps of a fighting hero 9, a shot 10.
#[test]
fn busy_guard_is_deaf_to_lesser_noises() {
    let Some((mut s, g, _)) = lone_guard() else { return };
    let me = s.pos(g);
    let hear = |s: &mut Play, ty| {
        s.ai(|ai, s| ai.hear_noise(s, g, (me.0 + 60.0, me.1), ty, 0));
        s.sub(g)
    };
    for ty in [nt::FOOTSTEPS, nt::CRY, nt::WHISTLE, nt::NET_WRIGGLE] {
        s.ai(|ai, s| ai.start_seek_search_with_flags(s, g, me, 0.0, SEEK_FLAG_LOOK_DIRECTED, 0));
        assert_eq!(s.state(g), (SEEKING, SEEKPOINT_WATCHING));
        assert_eq!(hear(&mut s, ty), SEEKPOINT_WATCHING, "a searcher minded noise {ty}");
    }
    assert_eq!(hear(&mut s, nt::FIGHT_STEPS), SEEKING_HEARDSTEPS_REACTIONTIME);
    // Now only a fight or more gets through, and that survives a save.
    s.reload_watch();
    assert!(!s.ai.attends(g, attention::BODY) && s.ai.attends(g, attention::FIGHT_STEPS));
    s.ai(|ai, s| ai.resume(s, g));
    assert_eq!(hear(&mut s, nt::FOOTSTEPS), SEEKING_HEARDSTEPS_PRE_REACTIONTIME);
    // After a noise of rank 2 another one is heard.
    s.npc(g).sub = SEEKING_HEARDSTEPS;
    assert_eq!(hear(&mut s, nt::CRY), SEEKING_HEARDSTEPS_REACTIONTIME);
}

fn post_arrow_hit(s: &mut Play, victim: usize, from: Vec2) {
    let shooter = *s.actions.heroes.keys().min().unwrap();
    s.actions.stimuli.arrow_hits.push(ArrowHit { victim, shooter, from, layer: 0 });
    s.actions.stimuli.hits.push((victim, Some(shooter)));
}

/// `EVENT-GET-ARROW` (`FUN_00433f90`): the soldier does not know who shot him. He turns to a spot near
/// where the arrow came from, his neighbours look there too, he runs there, looks around, goes back.
#[test]
fn shot_soldier_runs_to_where_the_arrow_came_from() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let (mate, f) = (s.other_guard(&[g]), s.forward(g));
    let ms = s.sp(mate);
    s.free(mate);
    s.beside(ms, gs, 120.0, back(f));
    s.post(mate);
    let from = s.ahead(g, 150.0);
    s.ai.seek_points.clear(); // no better guess than the place itself
    post_arrow_hit(&mut s, gs, from);
    let (mut subs, mut closest, mut looked) = (Vec::new(), f32::MAX, false);
    let back = s.until(1500, |s| {
        assert!(s.main(g) < ATTACKING && s.npc(g).target.is_none(), "he knows who shot him");
        note(&mut subs, s.sub(g));
        assert!(s.sub(g) != SEEKING_ARROW || !s.m(gs).is_moving() || s.m(gs).running);
        looked |= s.sub(mate) == WONDERING_WATCHING && s.npc(mate).last_seen == from;
        closest = closest.min(dist(s.pos(g), from));
        s.main(g) == DEFAULT
    });
    assert_eq!(subs[..3], [ARROW_REACTIONTIME, SEEKING_ARROW, SEEKPOINT_WATCHING], "{subs:x?}");
    assert!(back && looked && closest < 20.0, "back {back}, mate looked {looked}, {closest} px short");
}

/// The rest of `FUN_00433f90`: a searching soldier runs at once, an officer stays and calls his men, a
/// fighting soldier and a civilian do nothing; a script's queue keeps the event.
#[test]
fn shot_reaction_depends_on_rank_and_state() {
    let Some((mut s, o, others)) = officer_and_man(1) else { return };
    let (g, gs, mate, me) = (o, s.sp(o), others[0], s.pos(o));
    let from = (me.0 + 150.0, me.1);
    s.actions.set_soldier_rank(gs, 0);
    s.ai(|ai, s| {
        ai.start_seek_search_with_flags(s, g, me, 0.0, SEEK_FLAG_LOOK_DIRECTED, 10);
        ai.on_shot(s, g, from, 0, 10);
        assert_eq!((ai.npcs[g].sub, ai.npcs[g].until), (ARROW_REACTIONTIME, 11));
        ai.hear_noise(s, g, me, nt::FIGHT_STEPS, 10);
        assert_eq!(ai.npcs[g].sub, ARROW_REACTIONTIME);
        ai.set(g, ATTACKING, SWORDFIGHT, 50);
        ai.handle_event(s, g, QueuedEvent::Shot { pos: from, layer: 0 }, false, 20);
        assert_eq!(ai.npcs[g].sub, SWORDFIGHT);
    });

    s.actions.set_soldier_rank(gs, 1);
    s.ai(|ai, s| {
        ai.resume(s, g);
        ai.on_shot(s, g, from, 0, 100);
        assert_eq!((ai.npcs[g].sub, ai.npcs[g].until), (ARROW_JUST_WATCHING, 100 + SHOT_OFFICER_TICKS));
        assert_eq!(ai.npcs[mate].sub, WONDERING_WATCHING);
        assert!(ai.behave_shot(s, g, 100 + SHOT_OFFICER_TICKS));
    });
    assert_eq!((s.sub(g), s.sub(mate)), (radio::OFFICER_WAIT_FOR_GROUP, radio::GROUP_CALLED_BY_OFFICER));

    let c = s.npcs(|n| n.role == Role::Civilian)[0];
    let (cs, before) = (s.sp(c), s.state(c));
    post_arrow_hit(&mut s, cs, from);
    s.ai(|ai, s| ai.stimuli(s, 100));
    assert_eq!(s.state(c), before);

    let ev = QueuedEvent::Shot { pos: from, layer: 2 };
    s.ai.script_watch.insert(gs, ScriptWatch::Queue);
    s.ai.queue_event(gs, ev, false);
    s.reload_watch();
    assert_eq!(s.ai.queued_events[&gs], [ev]);
}

/// The guess of `FUN_004139d0(pos, 0.3, 0)`: a seek point within 30 % of the distance, else the spot.
#[test]
fn shot_soldier_guesses_a_seek_point_near_the_archer() {
    let Some((mut s, g, _)) = lone_guard() else { return };
    let me = s.pos(g);
    let from = (me.0 + 200.0, me.1);
    let at = |(dx, layer)| SeekPoint { pos: (from.0 + dx, from.1), area: 0, layer, dirs: vec![0], busy: 0, taken: false };
    s.ai(|ai, s| {
        ai.seek_points = [(70.0, 0), (50.0, 0), (10.0, 1)].map(at).to_vec();
        for _ in 0..20 {
            assert_eq!(ai.shot_guess(s, g, from, 0), (from.0 + 50.0, from.1));
        }
        ai.seek_points.truncate(1);
        assert_eq!(ai.shot_guess(s, g, from, 0), from);
    });
}

// patrols (`ai::patrol`)

/// `mission` after `ticks` calm ticks, when every patrol walks in formation, with the men of chief `c`.
fn patrol_scene(mission: &str, c: usize, ticks: u64) -> Option<(Play, Vec<usize>)> {
    let mut s = load(mission)?;
    s.ai.perception = false;
    s.run(ticks);
    s.ai.perception = true;
    let men = s.ai.patrol_men(c).to_vec();
    Some((s, men))
}

fn steps(pos: Vec2) -> QueuedEvent {
    QueuedEvent::Noise { pos, ty: nt::FOOTSTEPS, radius: 15.0 }
}

fn steps_at(s: &mut Play, i: usize) -> Vec2 {
    let sprite = s.sp(i);
    let (pos, z) = (s.feet_of(sprite), s.height(sprite));
    s.noise(pos, z, 15.0, nt::FOOTSTEPS);
    s.step();
    s.actions.stimuli.noises.clear();
    pos
}

fn mains(s: &Play, who: &[usize]) -> Vec<u8> {
    who.iter().map(|&j| s.main(j)).collect()
}

/// A guard outside the patrol of `all`, knocked out `d` px in front of NPC `i`.
fn body_before(s: &mut Play, all: &[usize], i: usize, d: f32) -> usize {
    let victim = s.npcs(|n| n.role == Role::Guard && n.squad.is_empty()).into_iter().find(|i| !all.contains(i)).unwrap();
    let body = s.sp(victim);
    let (at, layer) = (s.ahead(i, d), s.m(s.sp(i)).layer);
    s.hit(body, 1, 1000);
    s.place(body, at, layer);
    body
}

/// `FUN_0041a530` / `FUN_00551530` / `FUN_0041be60`: on real patrols the men keep their two files on
/// the chief's trail all the way round his route.
#[test]
fn patrol_men_follow_their_chief_in_files() {
    let cases = [(S02, 46), (H07, 150), ("H03_Der_MK", 42), ("H12_Not_MP", 165)];
    let Some(_) = test_game_data() else { return };
    std::thread::scope(|scope| {
        for (m, c) in cases {
            scope.spawn(move || {
                let mut s = load(m).unwrap();
                s.ai.perception = false;
                let men = s.npc(c).squad.clone();
                assert!(men.len() >= 4, "{m}: patrol of {c}");
                let (start, mut far, mut worst) = (s.pos(c), 0.0f32, 0.0f32);
                s.until(3000, |s| {
                    // Blind men would miss their relief and raise the alarm.
                    s.ai.npcs.iter_mut().for_each(|n| n.charly.acc = 0);
                    let cp = s.pos(c);
                    far = far.max(dist(cp, start));
                    if s.t >= 300 && s.t % 10 == 0 {
                        assert_eq!(s.ai.patrol_men(c).len(), men.len(), "{m} {}: nobody lost", s.t);
                        let reach = 30.0 * men.len().div_ceil(2) as f32;
                        for &j in &men {
                            assert!(matches!(s.sub(j), patrol::ENROUTE | patrol::WAITING | patrol::RUNNING), "{m} {}: {j}", s.t);
                            worst = worst.max(dist(s.pos(j), cp) - reach);
                        }
                    }
                    false
                });
                assert!(far > 150.0 && worst < 70.0, "{m}: chief walked {far}, a man {worst} px behind his rank");
            });
        }
    });
}

/// `FUN_0044d750`: what one man hears goes to his chief and from him to all his men, in one tick. The
/// same noise again is swallowed (`FUN_0040f840`); a chief who is busy passes nothing on.
#[test]
fn patrol_passes_a_noise_through_the_chief() {
    let c = 30;
    let Some((mut s, men)) = patrol_scene(S02, c, 400) else { return };
    let all = [vec![c], men.clone()].concat();
    assert_eq!(all.len(), 5);
    let at = steps_at(&mut s, men[3]);
    for &j in &all {
        assert_eq!((s.state(j), s.npc(j).last_seen), ((SEEKING, SEEKING_HEARDSTEPS_PRE_REACTIONTIME), at), "{j}");
    }
    assert_eq!(s.ai.patrols.last_event[&c], steps(at));

    let calm = |s: &mut Play| all.iter().for_each(|&j| s.set(j, DEFAULT, patrol::WAITING));
    let other = |dx: f32| steps((at.0 + dx, at.1));
    for (ev, main) in [(steps(at), DEFAULT), (other(1.0), SEEKING)] {
        calm(&mut s);
        s.event(men[1], ev);
        assert_eq!(mains(&s, &all), [main; 5]);
    }

    // The man reacts by himself when the chief is searching, when he runs after the others, and when he does not
    // see the chief.
    calm(&mut s);
    s.set(c, SEEKING, SEEKPOINT_WATCHING);
    s.event(men[1], other(2.0));
    assert_eq!(mains(&s, &men), [1, 3, 1, 1]);
    for lost in [false, true] {
        calm(&mut s);
        if lost {
            let sprite = s.sp(men[1]);
            s.mover(sprite).pos.0 += 3000.0;
        } else {
            s.set(men[1], DEFAULT, patrol::RUNNING);
        }
        s.event(men[1], other(3.0));
        assert_eq!(mains(&s, &all), [1, 1, 3, 1, 1], "lost {lost}");
    }
    // What the chief notices himself reaches the men he sees, not the lost one.
    calm(&mut s);
    s.event(c, other(4.0));
    assert_eq!(mains(&s, &all), [3, 3, 1, 3, 3]);

    // The patrol in the raised courtyard: all see the chief there.
    let (mut s, men) = patrol_scene(S02, 46, 400).unwrap();
    steps_at(&mut s, men[3]);
    assert_eq!((mains(&s, &men), s.main(46)), (vec![3; 4], SEEKING));
}

/// `FUN_0042e450`: sightings, bodies, shots, shadows and "look there" calls take the same way, an
/// apple in the visor does not.
#[test]
fn patrol_passes_sightings_bodies_and_shots() {
    let c = 150;
    let Some((fresh, men)) = patrol_scene(H07, c, 400) else { return };
    let all = [vec![c], men.clone()].concat();
    assert_eq!(all.len(), 5);
    let pos = fresh.pos(men[0]);
    let hero = fresh.heroes().into_iter().find(|&h| !fresh.sprites[h].hidden).unwrap();
    let after = |ev| {
        let (mut s, men) = patrol_scene(H07, c, 400).unwrap();
        s.event(men[2], ev);
        s
    };
    let s = after(QueuedEvent::View(hero));
    assert!(all.iter().all(|&j| (s.main(j), s.ai.npcs[j].target) == (ATTACKING, Some(hero))));
    let s = after(QueuedEvent::Shot { pos: (pos.0 + 200.0, pos.1), layer: 0 });
    assert_eq!(mains(&s, &all), [SEEKING; 5]);
    for (ev, sub) in
        [(QueuedEvent::Shadow { hero, pos }, LOOKING_SHADOW), (QueuedEvent::LookThere { pos }, WONDERING_WATCHING)]
    {
        let s = after(ev);
        assert!(all.iter().all(|&j| s.sub(j) == sub), "{ev:?}");
    }
    assert_eq!(mains(&after(QueuedEvent::Apple { pos }), &all), [1, 1, 1, 2, 1]);

    let mut s = fresh;
    let body = body_before(&mut s, &all, men[0], 0.0);
    s.event(men[2], QueuedEvent::Body(body));
    assert!(all.iter().all(|&j| (s.sub(j), s.ai.npcs[j].body) == (BODY_REACTIONTIME, Some(body))));
}

fn script_hold(s: &mut Play, i: usize, watch: Option<ScriptWatch>) {
    let sprite = s.sp(i);
    s.ai.set_lock(sprite, LockOwner::Script, watch.is_some());
    s.ai.set_script_watch(sprite, watch);
}

#[test]
fn script_held_patrol_man_queues_or_drops_relayed_events() {
    let c = 30;
    for watch in [ScriptWatch::Queue, ScriptWatch::Drop] {
        let Some((mut s, men)) = patrol_scene(S02, c, 400) else { return };
        let held = s.sp(men[0]);
        script_hold(&mut s, men[0], Some(watch));
        let at = steps_at(&mut s, men[3]);
        assert_eq!(mains(&s, &men), [1, 3, 3, 3]);
        if watch == ScriptWatch::Drop {
            assert!(!s.ai.queued_events.contains_key(&held));
            continue;
        }
        assert_eq!(s.ai.queued_events[&held], [Queued { ev: steps(at), relayed: true }]);
        for &j in men.iter().skip(1).chain([&c]) {
            s.set(j, DEFAULT, patrol::WAITING);
        }
        script_hold(&mut s, men[0], None);
        s.step();
        assert_eq!(mains(&s, &men), [3, 1, 1, 1], "only he reacts");
    }
}

/// The alarm breaks the formation up; afterwards everybody finds back to the chief (`FUN_00411a00`,
/// GOTOCHIEF) and the files form again.
#[test]
fn patrol_forms_again_after_an_alarm() {
    let c = 30;
    let Some((mut s, men)) = patrol_scene(S02, c, 400) else { return };
    s.hide_heroes();
    steps_at(&mut s, men[3]);
    assert_eq!(mains(&s, &men), [SEEKING; 4]);
    let formed = s.until(5600, |s| {
        let in_file = |&j: &usize| {
            matches!(s.sub(j), patrol::ENROUTE | patrol::WAITING) && dist(s.pos(j), s.pos(c)) < 130.0
        };
        s.main(c) == DEFAULT && s.ai.patrol_men(c).len() == 4 && men.iter().all(in_file)
    });
    assert!(formed, "{:x?}", men.iter().chain([&c]).map(|&j| s.state(j)).collect::<Vec<_>>());
}

/// Natives 218 / 219 (`0x57aa70`, `FUN_0041b0e0`): a new man falls in, a dissolved patrol goes back to
/// its posts.
#[test]
fn script_subordinates_join_and_leave_the_patrol() {
    let c = 46;
    let Some((mut s, men)) = patrol_scene(S02, c, 400) else { return };
    let (chief, first) = (s.sp(c), s.sp(men[0]));
    s.ai(|ai, s| ai.remove_subordinates(s, chief));
    assert!(s.ai.patrol_men(c).is_empty());
    for &j in &men {
        assert!(s.ai.patrol_chief(j).is_none());
        assert!(!matches!(s.sub(j), patrol::ENROUTE | patrol::WAITING | patrol::GOTOCHIEF));
    }
    s.ai(|ai, s| ai.add_subordinate(s, chief, first));
    assert_eq!(s.ai.patrol_men(c), [men[0]]);
    s.ai.perception = false;
    s.run(800);
    assert!(matches!(s.sub(men[0]), patrol::ENROUTE | patrol::WAITING), "{:x}", s.sub(men[0]));
    assert!(men[1..].iter().all(|&j| dist(s.pos(j), s.ai.npcs[j].home.0) < 5.0), "at their posts again");
}

/// `FUN_004334b0` (AI `+0x285`): an archer above his enemy bends over the parapet (85, 87, 234),
/// aims bent (236) and shoots straight down (237); with the enemy gone he waits bent for 500 ticks
/// (`(4, 0xd5)`) and stands up again (235). The pose survives a save (v36).
#[test]
fn archer_bends_over_the_parapet_and_stands_up_again() {
    let gd = game_data!();
    for name in missions(&gd) {
        let Some(mut s) = play(&gd, &name) else { continue };
        let Some(&h) = s.heroes().first() else { continue };
        for g in s.npcs(|n| n.role == Role::Guard && n.ranged) {
            let gs = s.sp(g);
            let (z, p) = (s.height(gs), s.m(gs).pos);
            // The hero on lower ground in his sight, far enough for him not to retire.
            let spots = [200.0, 260.0, 160.0, 320.0].into_iter().flat_map(|d| (0..16).map(move |k| (d, k)));
            let seen = z >= 80.0
                && spots.into_iter().any(|(d, k)| {
                    let v = dir_vector(k);
                    let at = (p.0 + v.0 * d, p.1 + v.1 * d);
                    let nav = s.nav.as_ref().unwrap();
                    let Some(area) = nav.locate(at, Some(0)) else { return false };
                    let layer = nav.areas[area].layer;
                    s.put(h, at, Some(area), layer);
                    s.mover(gs).dir = k;
                    s.height(h) < z - 60.0 && s.sees(g, h) > 0.0
                });
            if !seen {
                continue;
            }
            s.hold_others(&[g]);
            s.post(g);
            for o in s.heroes() {
                s.sprites[o].hidden = o != h;
            }
            s.attack(g, h);
            s.ai.archery.barred.insert(gs); // stays where he is
            let mut anims = Vec::new();
            let shot = s.until(400, |s| {
                s.heal(h);
                note(&mut anims, s.sprites[gs].anim);
                s.sprites[gs].anim == ids::BOW_SHOOT_DOWN
            });
            if !shot {
                continue;
            }
            let order = [ids::BOW_STRETCH, ids::BOW_BEND, ids::BOW_BENT, ids::BOW_SHOOT_DOWN];
            assert!(order.map(|a| anims.iter().position(|&x| x == a)).is_sorted(), "{anims:?}");
            assert!(!anims.contains(&ids::BOW_SHOOT), "{anims:?}");
            assert!(s.npc_bent(gs) && s.reloaded().npc_bent(gs));
            assert_eq!(s.ai.view(&s, g).half_angle, archery::BENT_HALF_ANGLE);

            s.mover(h).pos = (-5000.0, -5000.0);
            let gone = s.t;
            assert!(s.until(700, |s| s.sprites[gs].anim == ids::BOW_STRAIGHTEN));
            assert!((500..560).contains(&(s.t - gone)), "stood up after {} ticks", s.t - gone);
            s.run(700 - (s.t - gone));
            assert!(!s.npc_bent(gs) && s.main(g) != ATTACKING);
            return;
        }
    }
    panic!("no archer above a hero found");
}

/// `FUN_004334b0`: more than 50 below always, less only close by, never level or uphill.
#[test]
fn bends_over_by_depth_and_distance() {
    for (foe, bends) in [
        ([300.0, 0.0, 49.0], true),
        ([300.0, 0.0, 50.0], false),
        ([30.0, 40.0, 50.0], true),
        ([10.0, 0.0, 100.0], false),
        ([10.0, 0.0, 120.0], false),
    ] {
        assert_eq!(archery::bends_over([0.0, 0.0, 100.0], foe), bends, "{foe:?}");
    }
}

#[test]
fn patrol_men_recover_when_chief_removed_netted_indoors_or_stationary() {
    let c = 30;
    let scene = || {
        let (mut s, men) = patrol_scene(S02, c, 400)?;
        assert_eq!(men.len(), 4);
        s.ai.perception = false;
        let cs = s.sp(c);
        Some((s, men, cs))
    };
    for case in ["removed", "indoors", "netted"] {
        let Some((mut s, mut men, cs)) = scene() else { return };
        match case {
            "removed" => s.sprites[cs].hidden = true,
            "indoors" => s.mover(cs).climb.inside = true,
            _ => {
                // He does not swallow what a man tells him: that one reacts alone.
                s.ai.set_item_state(cs, WONDERING, UNDER_NET, u64::MAX);
                s.ai.perception = true;
                steps_at(&mut s, men[0]);
                assert_eq!(mains(&s, &men[..2]), [SEEKING, DEFAULT]);
                s.ai.perception = false;
                men.remove(0);
            }
        }
        s.run(1400 - s.t);
        for j in men {
            assert_eq!(s.sub(j), ONPOST, "{case}: {j}");
        }
    }

    let (mut s, men, _) = scene().unwrap();
    (s.npc(c).path, s.npc(c).posted, s.npc(c).sub) = (None, true, ONPOST);
    let group = s.ai.patrols.groups.get_mut(&c).unwrap();
    group.absent = std::mem::take(&mut group.men);
    s.run(50);
    assert_eq!(s.ai.patrol_men(c).len(), men.len());

    let (mut s, men, _) = scene().unwrap();
    let indoors = s.sp(men[0]);
    s.mover(indoors).climb.inside = true;
    s.ai(|ai, s| ai.regroup(s, c));
    assert!(!s.ai.patrol_men(c).contains(&men[0]));
    s.mover(indoors).climb.inside = false;
    s.run(40);
    assert!(s.ai.patrol_men(c).contains(&men[0]));

    // A place in the files he cannot reach does not stop a man on the way to his post.
    let (mut s, men, _) = scene().unwrap();
    let (j, sprite) = (men[0], s.sp(men[0]));
    s.ai(|ai, s| ai.go_to_post(s, j));
    assert!(s.sub(j) == GOTOROUTE && s.m(sprite).is_moving());
    s.ai(|ai, s| ai.patrol_coordinate(s, c, j, (-9999.0, -9999.0), 0));
    assert!(s.sub(j) == GOTOROUTE && s.m(sprite).is_moving());
}

#[test]
fn shot_patrol_soldier_with_combat_lock_reacts_to_arrow() {
    let c = 30;
    let Some((mut s, men)) = patrol_scene(S02, c, 400) else { return };
    let (victim, at) = (s.sp(men[1]), s.pos(men[1]));
    s.ai.set_lock(victim, LockOwner::Combat, true);
    post_arrow_hit(&mut s, victim, (at.0 + 180.0, at.1));
    s.step();
    assert_eq!((s.sub(men[1]), s.sub(c)), (ARROW_REACTIONTIME, ARROW_JUST_WATCHING));
}

#[test]
fn relayed_look_there_does_not_interrupt_fighting_man_or_clobber_body_repeat() {
    let c = 150;
    let Some((mut s, men)) = patrol_scene(H07, c, 400) else { return };
    let hero = s.heroes().into_iter().find(|&h| !s.sprites[h].hidden);
    s.npc(men[0]).target = hero;
    s.set(men[0], ATTACKING, SWORDFIGHT);
    let at = s.pos(men[1]);
    s.event(men[1], QueuedEvent::LookThere { pos: (at.0 + 40.0, at.1) });
    assert_eq!((s.state(men[0]), s.npc(men[0]).target), ((ATTACKING, SWORDFIGHT), hero));
    assert_eq!(s.sub(men[1]), WONDERING_WATCHING);

    let (mut s, men) = patrol_scene(H07, c, 400).unwrap();
    let body = body_before(&mut s, &[vec![c], men.clone()].concat(), c, 0.0);
    s.event(men[0], QueuedEvent::Body(body));
    assert_eq!(s.ai.patrols.last_event.get(&c), Some(&QueuedEvent::Body(body)));
}

#[test]
fn woken_body_is_noticed_again_and_empty_chief_last_event_not_poisoned() {
    let c = 30;
    let Some((mut s, men)) = patrol_scene(S02, c, 400) else { return };
    let all = [vec![c], men.clone()].concat();
    let body = body_before(&mut s, &all, c, 0.0);
    for _ in 0..2 {
        s.event(men[0], QueuedEvent::Body(body));
        assert_eq!(s.sub(c), BODY_REACTIONTIME);
        s.ai.forget_known(body);
        for &j in &all {
            s.set(j, DEFAULT, patrol::WAITING);
            s.npc(j).body = None;
        }
    }

    let (mut s, men) = patrol_scene(S02, c, 400).unwrap();
    s.ai.patrols.groups.get_mut(&c).unwrap().men.clear();
    let ev = steps(s.pos(c));
    s.event(men[0], ev);
    assert_eq!(mains(&s, &[men[0], c]), [SEEKING, DEFAULT]);
    s.event(c, ev);
    assert_eq!(s.main(c), SEEKING);
}

#[test]
fn script_queue_preserves_order_and_relayed_flag() {
    let Some((mut s, men)) = patrol_scene(S02, 30, 400) else { return };
    let (held, p) = (s.sp(men[0]), s.pos(men[0]));
    let apple = |dx| QueuedEvent::Apple { pos: (p.0 + dx, p.1) };
    let whistle = QueuedEvent::Noise { pos: (p.0 + 10.0, p.1), ty: nt::WHISTLE, radius: 400.0 };
    script_hold(&mut s, men[0], Some(ScriptWatch::Queue));
    for ev in [apple(0.0), whistle, apple(20.0)] {
        s.ai.queue_event(held, ev, false);
    }
    assert_eq!(s.ai.queued_events[&held], [whistle, apple(20.0)]);
    script_hold(&mut s, men[0], None);
    s.step();
    assert_eq!(s.sub(men[0]), APPLE_SAUCE_IN_THE_VISOR);

    script_hold(&mut s, men[0], Some(ScriptWatch::Queue));
    for relayed in [false, true] {
        s.ai.queue_event(held, QueuedEvent::View(0), relayed);
    }
    assert!(s.ai.queued_events[&held][0].relayed);
}

/// `FUN_0057d800`: a person stands on the highest obstacle of his walk area whose screen outline holds
/// him; the level files store the same obstacle for every placed person (`sight_area`).
#[test]
fn surface_under_a_person_matches_the_level_files() {
    let (mut same, mut all) = (0, 0);
    for m in [H01, S02, "H10_Yor_VL", EMB01] {
        let Some(s) = load(m) else { return };
        let nav = s.nav.as_ref().unwrap();
        for a in s.actors.iter().filter(|a| a.poly.is_empty() && a.area >= 0) {
            let area = nav.flat.get(a.area as usize).copied().flatten();
            let rule = s.ai.prism_under(area, (f32::from(a.x), f32::from(a.y)));
            all += 1;
            same += usize::from(rule.map_or(-1, |k| k as i16) == a.sight_area);
        }
    }
    // Two targets (S02 0, H10 9) store another obstacle.
    assert!(all > 300 && same + 2 >= all, "{same} of {all}");
}

/// Playtest B3: the chief of a patrol is shot while the men have the shooter in view. Every man who
/// sees him attacks, except those sent to an officer (`0x79`).
#[test]
fn patrol_attacks_the_shooter_it_sees_when_the_chief_falls() {
    let mut attacked = 0;
    for c in [27, 30] {
        let Some((mut s, men)) = patrol_scene(S02, c, 200) else { return };
        let (h, cs, at) = (s.hero(), s.sp(c), s.ahead(c, 200.0));
        let layer = s.m(cs).layer;
        s.stand(h);
        s.place(h, at, layer);
        s.no_walls();
        let from = s.feet_of(h);
        s.actions.stimuli.arrow_hits.push(ArrowHit { victim: cs, shooter: h, from, layer });
        s.on_npc_hit(cs, Some(h), Hit { health: 30_000, ko: 0 });
        let mut saw = vec![0; men.len()];
        let mut fought = vec![false; men.len()];
        s.until(150, |s| {
            s.heal(h);
            for (j, &m) in men.iter().enumerate() {
                saw[j] += u32::from(s.sees(m, h) > 0.0);
                fought[j] |= s.main(m) == ATTACKING || s.sub(m) == radio::RUNNING_TO_OFFICER;
            }
            false
        });
        assert!(saw.iter().zip(&fought).all(|(&n, &f)| n < 25 || f), "chief {c}: saw {saw:?}, fought {fought:?}");
        attacked += fought.iter().filter(|f| **f).count();
    }
    assert!(attacked >= 4, "{attacked}");
}

/// Playtest B5: a patrol reports a dead man in its way like a knocked-out one; and a man it knows as
/// knocked out is news again once he is dead (`0x48b510` sets `+0x4ee` like `0x48d990`).
#[test]
fn patrol_notices_dead_men_like_knocked_out_ones() {
    let c = 27;
    for dead in [true, false] {
        let Some((mut s, men)) = patrol_scene(S02, c, 200) else { return };
        let all = [vec![c], men].concat();
        s.hide_heroes();
        let body = body_before(&mut s, &all, c, 150.0);
        if dead {
            s.hit(body, 30_000, 0);
        }
        assert!(s.until(60, |s| all.iter().any(|&i| s.npc(i).body == Some(body))), "dead {dead}");
        if !dead {
            let known = |s: &Play| s.ai.npcs.iter().any(|n| n.known.contains(&body));
            assert!(known(&s));
            s.hit(body, 30_000, 0);
            assert!(!known(&s));
        }
    }
}

/// Playtest B9 (`FUN_004303e0`): an archer whose enemy goes out of sight does not run after him: he
/// watches the spot for 50 ticks and then begins a search.
#[test]
fn archer_watches_before_he_searches() {
    let Some((mut s, g, h)) = archer_duel(250.0) else { return };
    s.until(100, |s| {
        s.heal(h);
        false
    });
    assert_eq!((s.main(g), s.npc(g).target), (ATTACKING, Some(h)));
    let start = s.pos(g);
    s.mover(h).pos.0 += 3000.0;
    let left = s.until(300, |s| {
        let left = s.main(g) != ATTACKING;
        assert!(left || dist(start, s.pos(g)) < 5.0, "he ran off at {}", s.t);
        left
    });
    assert!(left && s.t - 100 >= archery::OBSERVE_TICKS && s.main(g) == SEEKING, "{}", s.t);
}

/// `FUN_00488f60` case 0: a soldier the player has not revealed yet does not notice heroes in the open.
#[test]
fn unrevealed_guard_does_not_notice_heroes() {
    for blipped in [true, false] {
        let Some((mut s, g, gs)) = guard_in(H01) else { return };
        s.no_walls();
        let (h, f) = (s.hero(), s.forward(g));
        s.stand(h);
        s.beside(h, gs, 120.0, f);
        s.set_blipped(gs, blipped);
        s.ai.reveals = true;
        assert_eq!(s.until(100, |s| s.main(g) == ATTACKING), !blipped);
    }
}

#[test]
fn friendly_archer_lost_sight_does_not_target_heroes() {
    let Some(mut s) = load(EMB01) else { return };
    let (a, g, h) = (s.npcs(|n| n.role == Role::Friendly && n.ranged)[0], s.guards()[0], s.hero());
    let (sprite, gs) = (s.sp(a), s.sp(g));
    s.no_walls();
    s.world.bushes.bushes.clear();
    let (at, area) = (s.feet_of(sprite), s.m(sprite).area);
    s.put(h, (at.0 + 120.0, at.1), area, 0);
    s.mover(h).crouched = false;
    (s.sprites[h].hidden, s.sprites[h].anim) = (false, STAND);
    s.ai.set_locked(sprite, false);
    let layer = s.m(gs).layer;
    s.put(gs, (-5000.0, -5000.0), None, layer);
    s.set(a, ATTACKING, BOW_OBSERVING);
    (s.npc(a).target, s.npc(a).last_seen, s.npc(a).lost) = (Some(gs), (at.0 - 100.0, at.1), 49);
    s.step();
    assert!(s.npc(a).target != Some(h) && s.main(a) != ATTACKING);
}

#[test]
fn archer_lost_sight_respects_crouched_cover() {
    let Some(mut s) = load(H01) else { return };
    let (g, h) = (s.npcs(|n| n.role == Role::Guard && n.ranged)[0], s.hero());
    s.hold_others(&[g]);
    s.hide_heroes();
    let at = s.feet_of(s.sp(g));
    let hp = (at.0 + 150.0, at.1);
    s.put(h, hp, None, 0);
    s.mover(h).crouched = true;
    s.sprites[h].hidden = false;
    let mut low = wall((at.0 + 75.0, at.1), (5.0, 0.0), (0.0, 50.0), 35.0);
    low.flags |= WOAW_PROJECTION;
    s.no_walls();
    s.ai.prisms = vec![Prism::new(&low)];
    s.set(g, ATTACKING, BOW_OBSERVING);
    (s.npc(g).target, s.npc(g).last_seen, s.npc(g).lost) = (Some(h), hp, 0);
    assert_eq!(s.sees(g, h), 0.0);
    assert!(s.until(120, |s| s.main(g) != ATTACKING), "lost {}", s.npc(g).lost);
}

/// `FUN_00488b80` case 0: an allied soldier who sees an enemy soldier the player has not made out yet reveals him,
/// also while a script holds the ally; with a wall between them he does not.
#[test]
fn allied_soldier_reveals_the_enemy_he_sees() {
    for (walled, held) in [(false, false), (false, true), (true, false)] {
        let Some(mut s) = load(EMB01) else { return };
        let allies = s.npcs(|n| n.role == Role::Friendly);
        let (a, g) = (allies[0], s.guards()[0]);
        let (sprite, gs, f, p) = (s.sp(a), s.sp(g), s.forward(a), s.pos(a));
        let layer = s.m(sprite).layer;
        s.no_walls();
        for &i in &allies[1..] {
            let other = s.sp(i);
            s.sprites[other].hidden = true;
        }
        s.place(gs, (p.0 + f.0 * 120.0, p.1 + f.1 * 120.0), layer);
        s.ai.set_locked(sprite, held);
        if walled {
            let mid = (p.0 + f.0 * 60.0, p.1 + f.1 * 60.0);
            s.ai.prisms = vec![Prism::new(&wall(mid, (30.0, 0.0), (0.0, 30.0), 300.0))];
        }
        assert_eq!(s.ai.ally_sees(&s, gs), !walled, "walled {walled}, held {held}");
        assert!(!s.ai.ally_sees(&s, sprite), "he does not reveal his own side");
    }
}

// civilians

/// H01 with one free civilian of the heroes' side.
fn civilian_alone() -> Option<(Play, usize)> {
    let mut s = load(H01)?;
    let mut all = s.npcs(|n| n.role == Role::Civilian);
    all.retain(|&i| !s.world.beggars.is_beggar(s.sp(i)));
    let c = all[0];
    let a = s.npc(c).actor;
    s.actors[a].sheriff_civilian = false;
    s.hide_heroes();
    s.hold_others(&[c]);
    Some((s, c))
}

/// `FUN_004132d0`, `0x411462`: a frightened civilian runs into a house, hides there 500..999 ticks and comes out again.
#[test]
fn civilian_flees_into_a_house_and_comes_out_again() {
    let Some((mut s, c)) = civilian_alone() else { return };
    let (cs, me) = (s.sp(c), s.pos(c));
    let door = s.ai.house_door(&s, c, None, false).unwrap().outside;
    let enemy = (me.0 - (door.0 - me.0).signum() * 80.0, me.1 - (door.1 - me.1).signum() * 80.0);
    let house = s.ai.house_door(&s, c, Some(enemy), false).unwrap().house;
    s.ai(|ai, s| ai.flee_from(s, c, Some(enemy), flee::RUNS, 0));
    assert_eq!(s.state(c), (FLEEING, RUN_TO_DOOR));
    assert!(s.until(5000, |s| s.sub(c) == HIDING));
    assert!(s.m(cs).climb.inside && s.sprites[cs].hidden && s.m(cs).area == Some(house));
    let hid = s.t;
    assert!(s.until(1000, |s| s.main(c) == DEFAULT));
    assert!((500..1000).contains(&(s.t - hid)), "hid for {} ticks", s.t - hid);
    assert!(!s.sprites[cs].hidden || s.until(1000, |s| !s.sprites[cs].hidden));
}

/// `0x411502..0x4118d1`: without a door he runs in short straight lines away from the enemy, then hides where he is. A
/// hero walking by does not bother him, a fighting one sends him off again.
#[test]
fn civilian_without_a_house_runs_in_panic() {
    let Some(h) = load(H01).map(|s| s.hero()) else { return };
    let (mut s, c) = civilian_alone().unwrap();
    s.level.buildings.clear();
    assert_eq!(s.ai.house_door(&s, c, None, false), None);
    let (cs, me) = (s.sp(c), s.pos(c));
    let enemy = (me.0 + 40.0, me.1);
    s.ai(|ai, s| ai.flee_from(s, c, Some(enemy), flee::RUNS, 0));
    let mut far = 0.0f32;
    let hides = s.until(3000, |s| {
        far = far.max(dist(s.pos(c), enemy));
        assert!(s.sub(c) == HIDING || s.sub(c) == FLEEING_PANIC && s.m(cs).running);
        s.sub(c) == HIDING
    });
    assert!(hides && far > 150.0, "hides {hides}, {far} px away");

    s.no_walls();
    s.sprites[h].hidden = false;
    s.stand(h);
    // Back on open ground: where he ended up he may have nowhere to run.
    let layer = s.m(cs).layer;
    s.place(cs, me, layer);
    s.run(8); // the end of his turn
    let (p, f) = (s.pos(c), s.forward(c));
    s.place(h, (p.0 + f.0 * 40.0, p.1 + f.1 * 40.0), layer);
    // Side-0 sight recomputes every 16 ticks (`0x4895b9..0x489609`); step a full window so `c` samples the
    // peaceful hero and confirms he stays `HIDING`.
    s.run(16);
    assert!(s.sees(c, h) > 0.0);
    assert_eq!(s.sub(c), HIDING, "a hero at peace");
    let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard).unwrap();
    s.fight(g, h, 0);
    s.npc(g).locks = LockOwner::Combat as u8; // keeps his state
    s.step();
    assert_eq!(s.sub(c), FLEEING_PANIC, "a hero in a fight");
}

/// EVENT-STOP (0x46) goes through the event entry `FUN_00410620`: lost while locked, kept for the unlock with the
/// queue flag, and it stops a man whom a sequence merely walks about.
#[test]
fn event_stop_passes_the_script_lock_like_other_events() {
    for watch in [ScriptWatch::Drop, ScriptWatch::Queue, ScriptWatch::Walk, ScriptWatch::React] {
        let Some((mut s, _)) = patrol_scene(H07, 150, 400) else { return };
        s.hide_heroes();
        let i = s.npcs(|n| n.role == Role::Guard && !n.locked)[0];
        let sprite = s.sp(i);
        script_hold(&mut s, i, Some(watch));
        s.step();
        s.ai(|ai, s| ai.on_event_stop(s, sprite));
        assert_eq!(s.sub(i), SCRIPT_DRIVEN, "{watch:?}: the lock still holds");
        let breaks = matches!(watch, ScriptWatch::Walk | ScriptWatch::React);
        assert_eq!(s.ai.take_script_breaks().contains(&sprite), breaks, "{watch:?}");
        s.reload_watch();
        s.ai.set_locked(sprite, false);
        s.step();
        assert_eq!(s.sub(i) == SEEKING_GOT_STOP_EVENT, watch != ScriptWatch::Drop, "{watch:?}");
    }
}

/// `0x42ed93..0x42edc5`: it stops a man running up to his enemy too, but nobody sword in hand.
#[test]
fn event_stop_stops_an_attacker_until_he_fights() {
    for (sub, stops) in [(RUNNING_TO_ENEMY, true), (SWORDFIGHT, false)] {
        let Some((mut s, g, gs)) = lone_guard() else { return };
        s.set(g, ATTACKING, sub);
        s.ai(|ai, s| ai.on_event_stop(s, gs));
        assert_eq!(s.sub(g) == SEEKING_GOT_STOP_EVENT, stops, "{sub:#x}");
    }
}

/// `0x428a6a`, `0x4285d8`, `0x427280`: with sound a talk goes on at the end of each bark (event 0x3b).
#[test]
fn talks_wait_for_the_end_of_the_barks() {
    let Some((mut s, o, others)) = officer_and_man(1) else { return };
    let (m, os) = (others[0], s.sp(o));
    let ms = s.sp(m);
    s.ai.bark_end_feedback = true;
    s.ai(|ai, s| {
        ai.radio.insert(o, radio::Radio { link: Some(m), ..Default::default() });
        ai.radio.insert(m, radio::Radio { link: Some(o), ..Default::default() });
        ai.set(o, SEEKING, dispatch::WAIT_FOR_INSTRUCTED_SOLDIER, 1000);
        ai.give_report(s, m, o, 0);
    });
    s.run(20);
    assert_eq!((s.sub(m), s.sub(o)), (dispatch::GIVE_REPORT, dispatch::GET_REPORT));
    let end = s.t + 5;
    s.ai.radio_bark_ended(ms, end);
    assert!(s.until(6, |s| s.ai.radio_barks.iter().any(|b| (b.sprite, b.bark) == (os, 0x40))));
    s.run(20);
    assert!(s.sub(m) != dispatch::GIVE_REPORT && s.sub(o) == dispatch::GET_REPORT);
    let end = s.t + 1;
    s.ai.radio_bark_ended(os, end);
    s.run(2);
    assert!(s.sub(o) != dispatch::GET_REPORT);

    s.post(m);
    s.actions.set_soldier_rank(os, 1);
    let from = s.ahead(o, 200.);
    let t = s.t;
    s.ai(|ai, s| ai.on_shot(s, o, from, 0, t));
    s.run(SHOT_OFFICER_TICKS + 20);
    assert_eq!(s.sub(o), ARROW_JUST_WATCHING);
    let end = s.t + 1;
    s.ai.radio_bark_ended(os, end);
    s.run(2);
    assert_eq!(s.sub(o), radio::OFFICER_WAIT_FOR_GROUP);
}

/// `0x43cb8a..0x43cb9b`: only another reporter he sees keeps a man from running to the officer.
#[test]
fn a_reporter_out_of_sight_does_not_count() {
    for seen in [true, false] {
        let Some((mut s, o, others)) = officer_and_man(2) else { return };
        let (m, r) = (others[0], others[1]);
        let (ms, rs) = (s.sp(m), s.sp(r));
        s.free(r);
        s.rank(r, 0);
        s.no_walls();
        s.beside(rs, ms, 40.0, s.forward(m));
        s.post(o);
        s.set(r, SEEKING, radio::RUNNING_TO_OFFICER);
        if !seen {
            let mid = off(s.feet_of(ms), s.forward(m), 20.0);
            s.ai.prisms.push(Prism::new(&wall(mid, (15., 0.), (0., 5.), 200.)));
        }
        let at = s.pos(m);
        assert_eq!(s.ai(|ai, s| ai.report_to_officer(s, m, at, radio::REPORT_BODY, None, 0)), !seen);
    }
}

/// `FUN_0046e2e0`: whatever sends a bent archer running, he first steps back from the parapet (208) on the spot; a
/// mere walk needs no such step.
#[test]
fn bent_archer_steps_back_before_any_run() {
    for run in [true, false] {
        let Some(mut s) = load("H09_Not_VL") else { return };
        s.hide_heroes();
        let nav = s.nav.as_ref().unwrap();
        let (g, to) = s
            .npcs(|n| n.ranged && AnimTable::new(s.sprites[n.sprite].object()).has(ids::LEAVE_PARAPET))
            .into_iter()
            .find_map(|g| {
                let m = s.m(s.sp(g));
                let a = &nav.areas[m.area?];
                let ways = (0..16).map(dir_vector).map(|v| (m.pos.0 + v.0 * 60.0, m.pos.1 + v.1 * 60.0));
                let mut free = ways.filter(|&to| a.point_free(to, nav.half) && a.segment_free(m.pos, to, nav.half));
                Some((g, free.next()?))
            })
            .unwrap();
        let gs = s.sp(g);
        s.hold_others(&[g]);
        s.step();
        s.actions.npcs.get_mut(&gs).unwrap().bent = true;
        let from = s.pos(g);
        s.npc(g).prog.clear();
        s.set(g, FLEEING, FLEEING_PANIC);
        assert!(s.ai(|ai, s| ai.go_to(s, g, to, None, run)));
        let mut back = 0;
        let left = s.until(200, |s| {
            let steps_back = s.sprites[gs].anim == ids::LEAVE_PARAPET;
            assert!(!steps_back || s.pos(g) == from);
            back += u32::from(steps_back);
            !steps_back && dist(s.pos(g), from) > 20.0
        });
        assert!(left && !s.npc_bent(gs) && (back > 3) == run, "run {run}: 208 for {back} ticks");
    }
}

/// H01 with the guard on open ground looking away, a rich civilian of the sheriff's side 120 px behind him looking
/// the other way, and the hero 60 px further on. Everybody else is held. Returns (guard, civilian, hero).
fn informer_scene() -> Option<(Play, usize, usize, usize)> {
    let (mut s, g, gs) = guard_in(H01)?;
    let c = (0..s.ai.npcs.len()).find(|&i| s.is_sheriff_civilian(s.sp(i))).unwrap();
    let (cs, h, f, dir) = (s.sp(c), s.hero(), s.forward(g), s.m(gs).dir);
    assert!(!s.is_hostile_npc(cs));
    s.hide_heroes();
    s.free(c);
    s.no_walls();
    s.beside(cs, gs, -120.0, f);
    s.mover(cs).dir = (dir + 8) & 15;
    s.post(c);
    s.npc(c).path = None;
    s.stand(h);
    s.beside(h, gs, -180.0, f);
    s.sprites[h].hidden = false;
    Some((s, g, c, h))
}

/// Steps until NPC `i` is in substate `sub`, at most `ticks`; returns his substates on the way.
fn way_to(s: &mut Play, i: usize, ticks: u64, sub: u8) -> Vec<u8> {
    let subs = s.subs(i, ticks, |s| s.sub(i) == sub);
    assert_eq!(s.sub(i), sub, "{subs:x?}");
    subs
}

/// `0x40d440`, `0x40e290`, `0x40c140`, `0x42c9c0`: a rich civilian sees a hero, looks for 30 ticks, runs to the guard,
/// tells him where the hero stood, points there and flees; the guard goes searching.
#[test]
fn sheriffs_civilian_tells_a_soldier_about_a_hero() {
    let Some((mut s, g, c, h)) = informer_scene() else { return };
    let spot = s.feet_of(h);
    assert_eq!(way_to(&mut s, c, 600, CIVILIAN_ENEMY_REACTIONTIME).len(), 2);
    s.sprites[h].hidden = true;
    let way = [
        CIVILIAN_ENEMY_REACTIONTIME,
        CIVILIAN_RUNNING_TO_SOLDIER,
        CIVILIAN_RUNNING_TO_SOLDIER_SEEN,
        CIVILIAN_REPORT_START,
        CIVILIAN_REPORT_POINT,
    ];
    assert_eq!(way_to(&mut s, c, 1500, CIVILIAN_REPORT_POINT), way);
    assert!(dist(s.pos(c), s.pos(g)) <= radio::REPORT_DIST + 1.0);
    assert_eq!((s.sub(g), s.npc(g).last_seen), (GET_ALERTING_REPORT_FROM_CIVILIAN, spot));
    let searches = |s: &mut Play| [SEEKPOINT, radio::RUNNING_TO_OFFICER, SEEKPOINT_WATCHING].contains(&s.sub(g));
    let subs = s.subs(g, 200, searches);
    assert_eq!(subs[..2], [GET_ALERTING_REPORT_FROM_CIVILIAN, GET_ALERTING_REPORT_LOOK]);
    assert!(searches(&mut s), "{subs:x?}");
    assert!(matches!(s.main(c), FLEEING | SEEKING), "he hides after that");
}

/// Without a free soldier he runs away (`0x40c28b`); a soldier already fighting near him has the same effect
/// (`0x48a130` in `0x40e290`); and with a hero fighting in front of him he does not wait at all (`0x40d457`).
#[test]
fn sheriffs_civilian_flees_when_nobody_can_help() {
    for case in 0..3 {
        let Some((mut s, g, c, h)) = informer_scene() else { return };
        if case == 0 {
            s.hold_others(&[c]);
        }
        if case < 2 {
            way_to(&mut s, c, 600, CIVILIAN_ENEMY_REACTIONTIME);
            s.sprites[h].hidden = true;
        }
        if case > 0 {
            let target = (case == 2).then_some(h);
            (s.npc(g).main, s.npc(g).sub, s.npc(g).target) = (ATTACKING, SWORDFIGHT, target);
            s.npc(g).locks = LockOwner::Combat as u8; // keeps his state
        }
        let subs = s.subs(c, 600, |s| s.main(c) == FLEEING);
        assert!(s.main(c) == FLEEING && subs.len() == 2, "case {case}: {subs:x?}");
        assert!(!subs.contains(&CIVILIAN_RUNNING_TO_SOLDIER), "case {case}: {subs:x?}");
    }
}

/// A soldier who is busy when the civilian comes into his sight does not listen (`0x22` only in DEFAULT): the
/// civilian flees. Knocked out on the way, he forgets everything (EVENT 0xd, `0x40d0ac`).
#[test]
fn sheriffs_civilian_refused_or_stopped() {
    for knocked in [false, true] {
        let Some((mut s, g, c, h)) = informer_scene() else { return };
        way_to(&mut s, c, 600, CIVILIAN_RUNNING_TO_SOLDIER);
        s.sprites[h].hidden = true;
        let cs = s.sp(c);
        if knocked {
            s.hit(cs, 0, 100);
            assert!(s.until(10, |s| s.main(c) == DEFAULT));
            assert!(!s.until(6000, |s| s.main(c) != DEFAULT), "he has no errand left");
            // A civilian loses one KO point per 501 ticks (`0x470450`): 71 × 501 ticks, still out here.
            assert!(s.npc_disabled(cs), "still knocked out");
            assert_eq!(s.main(g), DEFAULT);
        } else {
            s.set(g, WONDERING, WONDERING_WATCHING);
            assert!(s.until(600, |s| s.sub(c) != CIVILIAN_RUNNING_TO_SOLDIER));
            assert!(matches!(s.sub(c), RUN_TO_DOOR | FLEEING_PANIC), "{:x}", s.sub(c));
            assert_eq!(s.sub(g), WONDERING_WATCHING);
        }
    }
}

/// `0x40d690`: civilians react to a victim's cry only. The sheriff's one fetches a soldier, who shrugs (nothing
/// to report: `(3, 0x94)`), the others run away from it.
#[test]
fn civilians_mind_only_cries() {
    let Some((mut s, g, c, h)) = informer_scene() else { return };
    s.sprites[h].hidden = true;
    let pos = s.feet_of(h);
    for ty in [
        nt::NET_LANDING,
        nt::ARROW_IMPACT,
        nt::FOOTSTEPS,
        nt::NET_WRIGGLE,
        nt::PURSE,
        nt::WHISTLE,
        nt::SCRIPT_500,
        nt::FIGHT_STEPS,
    ] {
        s.event(c, QueuedEvent::Noise { pos, ty, radius: 500.0 });
        assert_eq!(s.main(c), DEFAULT, "noise {ty}");
    }
    s.event(c, QueuedEvent::Noise { pos, ty: nt::CRY, radius: 70.0 });
    assert_eq!(s.sub(c), CIVILIAN_RUNNING_TO_SOLDIER);
    s.t = 1;
    let way = [ONPOST, WAIT_FOR_ALERTING_CIVILIAN, GET_REPORT_FROM_CIVILIAN];
    assert_eq!(way_to(&mut s, g, 599, GET_REPORT_FROM_CIVILIAN), way);
    assert!(s.until(40, |s| s.main(g) == DEFAULT));

    let (mut s, c) = civilian_alone().unwrap();
    let at = s.pos(c);
    s.event(c, QueuedEvent::Noise { pos: (at.0 + 50.0, at.1), ty: nt::CRY, radius: 70.0 });
    assert_eq!(s.main(c), FLEEING);
}

/// Kinds 1..5 of `FUN_00488f60` give 0 for side 0: friendly civilians never notice a body, the sheriff's do
/// (`(2, 0x3d)`, 60 ticks, then a soldier).
#[test]
fn only_the_sheriffs_civilians_notice_bodies() {
    for sheriff in [true, false] {
        let Some((mut s, g, c, h)) = informer_scene() else { return };
        s.sprites[h].hidden = true;
        let (actor, body) = (s.npc(c).actor, s.sp(s.other_guard(&[g])));
        s.actors[actor].sheriff_civilian = sheriff;
        s.hit(body, 10_000, 0);
        let (at, layer) = (s.feet_of(h), s.m(h).layer);
        s.place(body, at, layer);
        if sheriff {
            way_to(&mut s, c, 100, CIVILIAN_BODY_REACTIONTIME);
            let t = s.t;
            way_to(&mut s, c, 100, CIVILIAN_RUNNING_TO_SOLDIER);
            assert_eq!(s.t - t, 60);
        } else {
            assert!(!s.until(300, |s| s.main(c) != DEFAULT));
        }
    }
}

/// He is fooled like a soldier: an invisible hero is not seen. A hero who stays in sight counts once (`FUN_00488b80`).
#[test]
fn sheriffs_civilian_sight_rules() {
    let Some((mut s, _, c, h)) = informer_scene() else { return };
    s.ai.set_invisible(h, true);
    assert!(!s.until(600, |s| s.main(c) != DEFAULT));
    s.ai.set_invisible(h, false);
    way_to(&mut s, c, 600, CIVILIAN_ENEMY_REACTIONTIME);
    assert!(s.npc(c).known.contains(&h));
    let until = s.npc(c).until;
    s.npc(c).meter = METER_VIEW;
    s.step();
    assert_eq!(s.npc(c).until, until);
}

#[test]
fn sheriffs_civilian_errand_survives_a_save() {
    for stop in [CIVILIAN_RUNNING_TO_SOLDIER, CIVILIAN_REPORT_POINT] {
        let Some((mut a, g, c, h)) = informer_scene() else { return };
        way_to(&mut a, c, 600, CIVILIAN_ENEMY_REACTIONTIME);
        a.sprites[h].hidden = true;
        way_to(&mut a, c, 900, stop);
        let mut b = a.reloaded();
        b.no_walls();
        let mut heard = false;
        for _ in 0..400 {
            a.step();
            b.step();
            heard |= b.sub(g) == GET_ALERTING_REPORT_LOOK;
        }
        assert!(heard, "the guard got the news after the reload");
        assert!(a.saved() == b.saved(), "stop {stop:#x}");
    }
}

/// `0x40d690` type 10 + `0x470cc0`: children (`profile+0x30 == 3`) turn toward a whistle for 70
/// ticks (`(2, 0x43)`), bark `0x5e`, run to within 50 px (`(2, 0x44)`), wait 100 ticks
/// (`(1, 0x1a)`), and return to duty; adult civilians ignore whistles [bin].
#[test]
fn child_comes_to_a_whistle_adults_ignore_it() {
    let Some(mut s) = load("H02_Not_EC") else { return };
    let source = s.hero();
    s.hide_heroes();
    let civilians = s.npcs(|n| n.role == Role::Civilian && !n.locked);
    let of_age = |child| civilians.iter().copied().find(|&i| s.ai.is_child(&s, i) == child).unwrap();
    let (child, adult) = (of_age(true), of_age(false));
    let (cs, adult_sprite, at) = (s.sp(child), s.sp(adult), s.pos(child));
    let (layer, nav) = (s.m(cs).layer, s.nav.as_ref().unwrap());
    let pos = [(110.0, 0.0), (-110.0, 0.0), (0.0, 90.0), (0.0, -90.0)]
        .iter()
        .filter_map(|d| nav.areas[s.m(cs).area?].nearest_free((at.0 + d.0, at.1 + d.1), nav.half, 16))
        .find(|&p| dist(p, at) > 70.0)
        .unwrap();
    s.place(adult_sprite, at, layer);
    let z = s.height(cs);
    s.actions.stimuli.heard.push(Heard { pos, z, radius: 400.0, source, kind: HeardKind::Whistle, to: None });
    s.step();
    assert_eq!((s.state(child), s.npc(child).until), ((WONDERING, WATCHING_WHISTLING), 1 + 70));
    assert_eq!(s.main(adult), DEFAULT);

    let mut barked = false;
    let subs = s.subs(child, 600, |s| {
        barked |= s.ai.radio_barks.iter().any(|b| (b.sprite, b.bark) == (cs, 0x5e));
        s.sub(child) == CHILD_APPROACHED_WHISTLING
    });
    assert!(barked && subs.contains(&CHILD_APPROACHING_WHISTLING), "barked {barked}, {subs:x?}");
    assert!(dist(s.pos(child), pos) <= 55.0);
    assert!(s.until(200, |s| s.sub(child) != CHILD_APPROACHED_WHISTLING));
}

/// `FUN_00489680` (`0x4897aa..0x489809`) → `FUN_0048a350`: side-0 observers (friendly civilians
/// and merry men) in forest levels use a 0 / 1 sight test: front 180° half-plane (not 60° cone),
/// close bypass within 50 px, plane reach and LOS, returning exact 1.0 or 0.0 [bin].
#[test]
fn forest_friendly_civilian_uses_simpler_zero_one_sight() {
    let Some(mut s) = load("Emb02_FoC_MK") else { return };
    assert!(s.ai.forest);
    let c = (0..s.ai.npcs.len()).find(|&i| s.ai.npcs[i].role == Role::Civilian).unwrap();
    let (actor, cs, h) = (s.npc(c).actor, s.sp(c), s.hero());
    s.actors[actor].sheriff_civilian = false;
    s.stand(h);
    s.sprites[h].hidden = false;
    s.no_walls();
    let (layer, at) = (s.m(cs).layer, s.pos(c));
    s.mover(cs).dir = 4; // forward = (1, 0)
    s.npc(c).head = 0.0;
    let (y, x) = 75.0f32.to_radians().sin_cos();
    let range = s.ai.view(&s, c).range;
    for (case, dir, d, seen) in [
        ("75° off his view", (x, y), 150.0, 1.0),
        ("behind him", (-1.0, 0.0), 100.0, 0.0),
        ("close behind him", (-1.0, 0.0), 30.0, 1.0),
        ("out of range", (1.0, 0.0), range + 40.0, 0.0),
    ] {
        s.place(h, off(at, dir, d), layer);
        assert_eq!(s.sees(c, h), seen, "{case}");
    }
}

/// The forest missions with an exit and a merry archer on foot, who is the only free NPC (`0x435d6e`).
fn forest_archers(gd: &GameData) -> impl Iterator<Item = (Play, usize, usize)> {
    missions(gd).into_iter().filter_map(move |m| {
        let rhm = gd.read(&["DATA", "Levels", &format!("{m}.rhm")]).ok()?;
        let mission = crate::formats::mission::Mission::parse(&rhm).ok()?;
        if mission.exits.is_empty() {
            return None;
        }
        let mut s = play(gd, &m).filter(|s| s.ai.forest)?;
        let i = s.npcs(|_| true).into_iter().find(|&i| s.ai.is_forest_merry_archer(&s, i))?;
        // The scripts open the blinds the archers wait behind (`ActivatePatch`, no script here).
        let blinds: Vec<_> = s.world.patches.patches.iter().filter_map(|p| Some((p.index, p.hole?))).collect();
        for (patch, (area, n)) in blinds {
            let nav = s.nav.as_ref().unwrap();
            if nav.areas[nav.flat[area as usize].unwrap()].switch_holes.iter().any(|h| h.0 == 1 << (2 * n)) {
                s.activate_patch(patch, 0);
            }
        }
        s.hold_others(&[i]);
        s.free(i);
        let sprite = s.sp(i);
        Some((s, i, sprite))
    })
}

/// Merry men on foot in the forest have 3 arrows (`0x435d6e`) and then leave the map through the nearest exit
/// (`FUN_0044d1d0`, `(6, 0xe8)` / `(6, 0xe9)`), with a save and load on the way, off the map and afterwards.
#[test]
fn forest_merry_archer_leaves_the_map_without_arrows() {
    let gd = game_data!();
    let mut tried = 0;
    for (mut s, i, sprite) in forest_archers(&gd) {
        if !s.ai(|ai, s| ai.start_leave_map(s, i, 0)) {
            continue;
        }
        tried += 1;
        let m = s.mission_name.clone();
        assert_eq!(s.sub(i), MERRY_MAN_RUN_TO_LEAVE_MAP, "{m}");
        s.run(20);
        s = s.reloaded();
        assert!(s.until(6000, |s| s.sub(i) == MERRY_MAN_LEAVE_MAP && !s.ai.has_left_map(sprite)), "{m}");
        s = s.reloaded();
        assert!(s.until(6000, |s| s.ai.has_left_map(sprite)), "{m}: sub {}", sub::name(s.sub(i)));
        let (at, w, h) = (s.feet_of(sprite), s.backdrop.width as f32, s.backdrop.height as f32);
        assert!(at.0 < 0.0 || at.1 < 0.0 || at.0 > w || at.1 > h, "{m}: vanished on the map at {at:?}");
        s = s.reloaded();
        s.run(100);
        assert!(s.sprites[sprite].hidden && s.ai.has_left_map(sprite), "{m}: he came back");
        assert!(s.ai.npcs.iter().all(|n| n.target != Some(sprite)), "{m}: somebody still fights him");
    }
    assert!(tried >= 2, "only {tried} missions");
}

#[test]
fn forest_merry_archer_shoots_three_arrows_and_goes() {
    let gd = game_data!();
    let mut done = false;
    for (mut s, i, sprite) in forest_archers(&gd) {
        let Some(&g) = s.npcs(|n| n.role == Role::Guard && !n.ranged).first() else { continue };
        let (gs, at, to, layer) = (s.sp(g), s.pos(i), s.ahead(i, 220.0), s.m(sprite).layer);
        s.no_walls();
        if !s.ai.walk_ok(&s, i, at, to) {
            continue;
        }
        s.place(gs, to, layer);
        s.attack(i, gs);
        let mut shots = 0;
        let left = s.until(6000, |s| {
            s.actions.npcs.get_mut(&gs).unwrap().health = 10_000;
            shots += s.shots(sprite);
            s.ai.has_left_map(sprite)
        });
        assert!(shots <= 3, "{}: {shots} shots", s.mission_name);
        done |= left && shots == 3;
    }
    assert!(done, "nobody shot three arrows and left");
}

/// BORG `path2` is the alert route (`0x44cae0`): a soldier takes it on coming round from a knockout
/// (`0x42d5b6`, `0x424db6`), once, so a later `SwitchToAlertPath` changes nothing.
#[test]
fn woken_soldier_takes_his_alert_path_for_good() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let alert = (0..s.ai.rails.len()).find(|&p| !s.ai.rails[p].is_empty()).unwrap();
    s.npc(g).path2 = Some(alert);
    s.hit(gs, 0, 1000);
    assert!(s.knocked_out(gs));
    let subs = s.subs(g, 20_000, |s| s.sub(g) == WONDERING_LOOKING_1);
    assert!(subs.contains(&SLEEPING_AWAKENING), "{subs:?}");
    assert_eq!(s.state(g), (WONDERING, WONDERING_LOOKING_1), "{subs:?}");
    assert_eq!((s.npc(g).path, s.npc(g).path2), (Some(alert), None));
    assert!(!s.ai(|ai, s| ai.switch_to_alert_path(s, gs)));
    assert_eq!(s.npc(g).path, Some(alert));
    assert!(s.until(2000, |s| s.main(g) == DEFAULT), "back on duty");
    assert_eq!(s.npc(g).path, Some(alert));
}

#[test]
fn claiming_a_seen_coin_starts_a_brawl_and_the_winner_loots_once() {
    let Some((mut s, g, gs)) = coin_guard(true) else { return };
    let j = s.guards().into_iter().find(|&j| j != g && s.soldier_takes_money(s.sp(j))).unwrap();
    let js = s.sp(j);
    s.free(j);
    let f = s.forward(g);
    s.beside(js, gs, 25.0, f);
    s.post(j);
    let at = s.ahead(g, 32.0);
    let coin = s.lay(Prop::Coin, at);
    let before = s.actions.npcs[&gs].money + s.actions.npcs[&js].money;
    s.ai(|ai, scene| {
        ai.on_item(scene, g, coin, 0);
        ai.on_item(scene, j, coin, 0);
    });
    assert!(s.until(40, |s| s.sub(g) == BRAWL_REACTIONTIME));
    assert_eq!(s.ai.npcs[g].until, s.t + 30);
    assert!(s.until(60, |s| s.sub(g) == BRAWL_HITTING));
    let mut s = s.reloaded();
    let mut seen = Vec::new();
    assert!(s.until(600, |s| {
        note(&mut seen, (s.sub(g), s.sub(j)));
        s.sub(g) == LOOTING || s.sub(j) == LOOTING
    }), "{seen:x?}");
    let (winner, loser) = if s.sub(g) == LOOTING { (g, js) } else { (j, gs) };
    assert!(knocked_out(&s, loser));
    let bark = if s.actions.npcs[&loser].money > 0 { 0x2b } else { 0x2c };
    let mut s = s.reloaded();
    assert!(s.until(100, |s| s.main(winner) == DEFAULT));
    assert!(s.ai.radio_barks.iter().any(|b| b.sprite == s.sp(winner) && b.bark == bark));
    assert_eq!(s.actions.npcs[&loser].money, 0);
    assert_eq!(s.actions.npcs[&s.sp(winner)].money, before + 10);
}

#[test]
fn missing_man_walks_back_after_the_last_searcher_leaves() {
    use radio::*;
    let Some((mut s, o, men)) = officer_and_man(2) else { return };
    let (m, j) = (men[0], men[1]);
    let (js, ms, at) = (s.sp(j), s.sp(m), s.pos(o));
    s.free(j);
    s.rank(j, 0);
    let f = s.forward(m);
    s.beside(js, ms, 50.0, f);
    s.post(j);
    s.no_walls();
    s.set(o, SEEKING, OFFICER_WAIT_FOR_INSTRUCTED_GROUP);
    s.npc(o).until = 30;
    s.ai.radio.insert(o, Radio { group: vec![m], missing: Some(j), kind: REPORT_MISSING, ..Radio::default() });
    s.ai.radio.insert(m, Radio { link: Some(o), missing: Some(j), meeting: Some(at), ..Radio::default() });
    let flags = GROUP_SEARCH_FLAGS | GROUP_MISSING_FLAG | SEEK_FLAG_LOOK_DIRECTED;
    let goal = s.ahead(m, 120.0);
    s.ai(|ai, scene| ai.start_seek_search_with_flags(scene, m, goal, 0.0, flags, 0));
    s.ai.bark_end_feedback = true;
    assert!(s.until(50, |s| s.sub(m) == SEND_CHARLY));
    let end = s.t + 8;
    s.ai.radio_bark_ended(ms, end);
    s.run(8);
    assert_eq!(s.sub(j), CHARLY_SENT);
    let mut s = s.reloaded();
    s.npc(o).until = s.t + 1;
    s.step();
    assert!(s.ai.radio[&o].group.is_empty());
    assert_eq!(s.sub(o), OFFICER_WAIT_FOR_INSTRUCTED_GROUP);
    assert!(s.until(40, |s| s.sub(j) == CHARLY_RETURNING));
    assert_eq!(s.sub(o), OFFICER_WAIT_FOR_INSTRUCTED_GROUP);
    assert!(s.until(60, |s| s.sub(o) == OFFICER_WAIT_CHARLY));
    assert!(s.until(300, |s| s.main(o) == DEFAULT && s.main(j) == DEFAULT));
}

#[test]
fn soldier_checks_the_place_of_dispatch_even_if_his_officer_has_left() {
    use dispatch::*;
    let Some((mut s, o, men)) = officer_and_man(1) else { return };
    let (m, at) = (men[0], s.pos(o));
    s.ai.range = 90.0;
    let goal = s.ahead(o, 150.0);
    let (ms, layer) = (s.sp(m), s.m(s.sp(o)).layer);
    s.place(ms, goal, layer);
    s.ai.radio.insert(m, radio::Radio { link: Some(o), meeting: Some(at), ..Default::default() });
    s.ai(|ai, scene| assert!(ai.return_to_officer(scene, m, 0)));
    s.run(19);
    assert_eq!(s.sub(m), RETURN_TO_OFFICER);
    assert!(s.until(80, |s| s.main(m) == DEFAULT));
    assert!(dist(s.pos(m), at) < s.ai.range);
    assert_eq!(s.main(o), DEFAULT);
}

/// Waypoint ops 0xb / 0xc (`0x4103c9`, `0x41040f`): the look `FUN_0043d890` (anim 203 left / 202 right) in
/// (DEFAULT, INMACRO-WAITING-FOR-DONE); the program goes on at its DONE, not after a fixed pause.
#[test]
fn waypoint_look_plays_the_glance_and_waits_for_its_end() {
    for (cmd, anim) in [(Cmd::LookLeft, 203), (Cmd::LookRight, 202)] {
        let Some((mut s, g, gs)) = lone_guard() else { return };
        s.run(2);
        if !s.sprites[gs].object().anim_table().has(anim) {
            continue;
        }
        s.npc(g).prog = VecDeque::from([cmd, Cmd::Wait(500)]);
        let t = s.t;
        s.ai(|ai, s| ai.run_program(s, g, t));
        assert_eq!(s.sprites[gs].anim, anim, "{cmd:?}");
        assert_eq!(s.sub(g), ONPOST_LOOKING_SIDEWARDS);
        let mut looked = 0;
        let ended = s.until(400, |s| {
            looked += u32::from(s.sprites[gs].anim == anim);
            s.sub(g) == ONPOST
        });
        assert!(ended && looked > 1, "{cmd:?}: look {looked} ticks");
        assert_ne!(s.sprites[gs].anim, anim, "{cmd:?}: the Wait starts after the glance");
        assert!(s.npc(g).prog.is_empty(), "{cmd:?}");
    }
}

/// Posture 24: a bowing man straightens up (269) before he walks (`0x475750`), and bows again (268, then 270) once
/// back at his post (`0x412240`).
#[test]
fn bowing_man_straightens_up_to_walk_and_bows_again_at_his_post() {
    let Some(mut s) = load("H09_Not_VL") else { return };
    s.hide_heroes();
    let nav = s.nav.as_ref().unwrap();
    let (i, to) = s
        .npcs(|n| n.path.is_none())
        .into_iter()
        .filter(|&i| s.sprites[s.sp(i)].anim == ids::BOWING_LOW)
        .find_map(|i| {
            let m = s.m(s.sp(i));
            let a = &nav.areas[m.area?];
            let ways = (0..16).map(dir_vector).map(|v| (m.pos.0 + v.0 * 60.0, m.pos.1 + v.1 * 60.0));
            let mut free = ways.filter(|&to| a.point_free(to, nav.half) && a.segment_free(m.pos, to, nav.half));
            Some((i, free.next()?))
        })
        .unwrap();
    let si = s.sp(i);
    s.hold_others(&[i]);
    s.step();
    let home = s.pos(i);
    s.post(i);
    assert!(s.ai(|ai, s| ai.go_to(s, i, to, None, false)));
    let mut up = 0;
    let left = s.until(200, |s| {
        let rising = s.sprites[si].anim == ids::BOW_UP;
        assert!(!rising || s.pos(i) == home, "he walks while still straightening up");
        up += u32::from(rising);
        !rising && dist(s.pos(i), home) > 20.0
    });
    assert!(left && up > 0, "no 269 before the walk");
    s.ai(|ai, s| ai.go_to_post(s, i));
    assert!(s.until(400, |s| s.sprites[si].anim == ids::BOWING_LOW), "does not bow again: {}", s.sprites[si].anim);
    assert!(dist(s.pos(i), home) <= 4.0);
}

/// `FUN_0044b940`: a mounted knight runs at his man, passes him at the charge (156) striking him, rides straight on
/// and turns back.
#[test]
fn knight_charges_past_rides_on_and_turns_back() {
    let Some(mut s) = load("H07_Not_MK") else { return };
    let h = s.hero();
    for o in s.heroes().into_iter().filter(|&o| o != h) {
        s.sprites[o].hidden = true;
    }
    let nav = s.nav.as_ref().unwrap();
    let (i, at, layer) = s
        .npcs(|_| true)
        .into_iter()
        .filter(|&i| s.actions.npcs[&s.sp(i)].rider)
        .find_map(|i| {
            let m = s.m(s.sp(i));
            let a = &nav.areas[m.area?];
            let way = |v: Vec2, d: f32| (m.pos.0 + v.0 * d, m.pos.1 + v.1 * d);
            let at = (0..16).map(|d| way(dir_vector(d), 250.0)).find(|&at| {
                let facing = crate::anim::dir_from_vector(at.0 - m.pos.0, at.1 - m.pos.1);
                let v = super::charge::pass(m.pos, facing, at).unwrap();
                let r = super::charge::ride(v);
                let end = (m.pos.0 + r.0, m.pos.1 + r.1);
                a.point_free(at, nav.half) && a.segment_free(m.pos, end, nav.half)
            })?;
            Some((i, at, m.layer))
        })
        .expect("a knight with room to ride");
    let ks = s.sp(i);
    s.hold_others(&[i]);
    s.actions.soldier_spirit.insert(ks, (100, 0)); // not too proud to charge
    s.place(h, at, layer);
    let from = s.pos(i);
    s.mover(ks).dir = crate::anim::dir_from_vector(at.0 - from.0, at.1 - from.1);
    s.npc(i).target = Some(h);
    s.set(i, ATTACKING, ATTACKING_REACTIONTIME);
    s.npc(i).until = 0;
    let health = s.health_of(h).unwrap();
    let mut gallop = false;
    let subs = s.subs(i, 600, |s| {
        gallop |= s.sprites[ks].anim == ids::CHARGE;
        s.sub(i) == RIDER_RETURNING
    });
    let charge = [RIDER_APPROACHING, RIDER_PASSING, RIDER_GETTING_DISTANCE, RIDER_RETURNING];
    assert!(subs.ends_with(&charge), "{subs:x?}");
    assert!(gallop && s.health_of(h).unwrap() < health, "gallop {gallop}, health {health}");
    // The turn back is the turn element, a sector a tick (`FUN_00412d60`); its end decides again (`FUN_0044ca90`).
    let start = s.m(ks).dir;
    s.step();
    let turned = s.m(ks).dir;
    assert!(s.npc_busy(ks) && turned != start && (turned.wrapping_sub(start) & 15).min(start.wrapping_sub(turned) & 15) == 1);
    assert!(s.until(20, |s| s.sub(i) != RIDER_RETURNING), "still turning");
}

/// Waypoint op 3 (`FUN_00412f70` → element 0x1a → order 0x32): anim 50 turns him one sector a tick (`0x4657fc`), and
/// the program goes on only at the turn's end.
#[test]
fn waypoint_face_turns_a_sector_a_tick_before_the_program_goes_on() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    s.run(2);
    if !s.sprites[gs].object().anim_table().has(50) || s.m(gs).weapon_ready {
        return;
    }
    let from = s.m(gs).dir;
    let to = (from + 4) & 15;
    s.npc(g).prog = VecDeque::from([Cmd::Face(u16::from(to)), Cmd::Wait(500)]);
    let t = s.t;
    s.ai(|ai, s| ai.run_program(s, g, t));
    assert_eq!(s.sprites[gs].anim, 50);
    let mut dirs = vec![s.m(gs).dir];
    let turned = s.until(20, |s| {
        note(&mut dirs, s.m(s.sp(g)).dir);
        s.npc(g).prog.is_empty()
    });
    assert!(turned);
    assert_eq!(dirs, (0..=4).map(|k| (from + k) & 15).collect::<Vec<_>>(), "one sector a tick");
    assert_eq!(s.m(gs).dir, to);
    // Already facing that way: no turn, on at once.
    s.npc(g).prog = VecDeque::from([Cmd::Face(u16::from(to)), Cmd::Wait(500)]);
    let t = s.t;
    s.ai(|ai, s| ai.run_program(s, g, t));
    assert!(s.npc(g).prog.is_empty());
}

/// A second guard of H01 placed `d` px in front of `g` (NPC, sprite, BORG id).
fn comrade_ahead(s: &mut Play, g: usize, d: f32) -> (usize, usize, u16) {
    let c = s.other_guard(&[g]);
    let (cs, layer, at) = (s.sp(c), s.m(s.sp(g)).layer, s.ahead(g, d));
    s.place(cs, at, layer);
    (c, cs, s.actors[s.ai.npcs[c].actor].index as u16)
}

/// Waypoint op 5 (`FUN_00439080`): he glances round (0x14), then waits (0x13); seeing the man (sight kind 4, meter
/// 1000) he calls (remark 0x17) and stands 50 ticks in DETECTED-CHARLY (`0x444fd5..0x44507e`) before his program
/// goes on (`0x4250b6`).
#[test]
fn check_for_sees_the_comrade_and_goes_on() {
    let Some((mut s, g, _)) = lone_guard() else { return };
    let (_, cs, id) = comrade_ahead(&mut s, g, 100.0);
    s.run(2);
    assert!(s.sees(g, cs) > 0.0);
    s.npc(g).prog = VecDeque::from([Cmd::CheckFor(id, 250), Cmd::Wait(500)]);
    let t = s.t;
    s.ai(|ai, s| ai.run_program(s, g, t));
    assert_eq!(s.state(g), (DEFAULT, LOOKING_SIDEWARDS_FOR_CHARLY));
    let mut called = false;
    let subs = s.subs(g, 300, |s| {
        called |= s.ai.radio_barks.iter().any(|b| b.bark == 0x17);
        s.npc(g).prog.is_empty()
    });
    assert!(subs.contains(&DETECTED_CHARLY) && called, "{subs:x?}");
    assert!(!subs.iter().any(|&x| x == SEEKING_CHARLY), "{subs:x?}");
}

/// The man is out of sight behind him: the timeout meter runs past 1000 (`1000 / (50 / 10 + 1)` a 10-tick timer), the soldier asks
/// where he is (remark 0x15) and runs his route or to his post in SEEKING-CHARLY (`FUN_004444a0`). Within 3000 ticks
/// of that report the check is skipped (`0x439394`).
#[test]
fn check_for_misses_a_comrade_out_of_sight() {
    let Some((mut s, g, _)) = lone_guard() else { return };
    let (c, cs, id) = comrade_ahead(&mut s, g, -150.0);
    // He has no route of his own: the search runs to his post, here.
    (s.npc(c).path, s.npc(c).home.0) = (None, s.m(cs).pos);
    s.run(2);
    assert_eq!(s.sees(g, cs), 0.0);
    s.npc(g).prog = VecDeque::from([Cmd::CheckFor(id, 50), Cmd::Wait(500)]);
    let t = s.t;
    s.ai(|ai, s| ai.run_program(s, g, t));
    let mut asked = false;
    let subs = s.subs(g, 400, |s| {
        asked |= s.ai.radio_barks.iter().any(|b| b.bark == 0x15);
        s.state(g) == (SEEKING, SEEKING_CHARLY)
    });
    assert!(subs.ends_with(&[SEEKING_CHARLY]) && asked, "{subs:x?} role {} asked {asked}", s.soldier_ai_role(s.sp(g)));
    assert!(s.t - t >= 70, "seven timers at least: {}", s.t - t);
    s.npc(g).alarmed_at = Some(s.t);
    s.set(g, DEFAULT, ONPOST);
    s.npc(g).prog = VecDeque::from([Cmd::CheckFor(id, 50), Cmd::Wait(500)]);
    let t = s.t;
    s.ai(|ai, s| ai.run_program(s, g, t));
    assert!(s.npc(g).prog.is_empty(), "skipped within 3000 ticks");
}

#[test]
fn head_icons_follow_the_state_and_the_sight_meter() {
    use super::marker::{EXCLAMATION, HeadIcon, QUESTION};
    let Some(mut p) = load("H05_Lin_EC") else { return };
    let g = p.guards()[0];
    let icon = |p: &mut Play, tick| p.npc(g).head_icon(tick);
    // A "?" stays until another state replaces it, and returning to the post removes it.
    p.set(g, 2, 0x1d);
    p.ai(|ai, _| ai.step_markers(100));
    assert_eq!(icon(&mut p, 10_000), Some(HeadIcon::Marker(QUESTION)));
    p.set(g, 4, 0xbd);
    p.ai(|ai, _| ai.step_markers(101));
    assert_eq!(icon(&mut p, 120), Some(HeadIcon::Marker(EXCLAMATION)));
    assert_eq!(p.reloaded().npc(g).head_icon(120), Some(HeadIcon::Marker(EXCLAMATION)));
    assert_eq!(icon(&mut p, 121), None, "a timed marker lasts 20 ticks");
    // The suspicion indicator: hidden while attacking, over a calm man at 16 sizes.
    p.npc(g).meter = 500.0;
    assert_eq!(icon(&mut p, 121), Some(HeadIcon::Suspicion(8)));
    p.npc(g).meter = 0.0;
    // Running at an enemy shows "!", the fight itself nothing; drawn into one from a calm state, 30 ticks.
    p.set(g, 4, 0x9b);
    p.ai(|ai, _| ai.step_markers(122));
    assert_eq!(icon(&mut p, 122), Some(HeadIcon::Marker(EXCLAMATION)));
    p.set(g, 4, 0xa0);
    p.ai(|ai, _| ai.step_markers(123));
    assert_eq!(icon(&mut p, 123), None);
    p.set(g, 1, 1);
    p.ai(|ai, _| ai.step_markers(124));
    p.set(g, 4, 0xa0);
    p.ai(|ai, _| ai.step_markers(125));
    assert_eq!(icon(&mut p, 154), Some(HeadIcon::Marker(EXCLAMATION)));
    assert_eq!(icon(&mut p, 155), None);
    p.set(g, 1, 1);
    p.npc(g).meter = 1000.0;
    assert_eq!(icon(&mut p, 122), Some(HeadIcon::Suspicion(15)));
}

#[test]
fn a_soldier_who_cannot_get_drunk_refuses_ale_under_a_rain_cloud() {
    use super::marker::{HeadIcon, RAIN_CLOUD};
    let Some(mut s) = load("H02_Not_EC") else { return };
    let g = s
        .guards()
        .into_iter()
        .find(|&i| {
            let (v, at) = (s.ai.view(&s, i), s.ahead(i, 45.0));
            s.m(s.sp(i)).layer == 0
                && s.nav.as_ref().unwrap().locate(at, Some(0)).is_some()
                && v.sees_point(&s.ai.prisms, |_| true, &[], [at.0, at.1, 30.0], v.range).is_some()
        })
        .unwrap();
    let (gs, at, tuck) = (s.sp(g), s.ahead(g, 45.0), s.named("Friar Tuck"));
    s.hold_others(&[g]);
    s.post(g);
    s.sprites[tuck].hidden = true;
    s.actions.npcs.get_mut(&gs).unwrap().ale_drunk = 0;
    s.lay(Prop::Ale, at);
    assert!(s.until(20, |s| s.sub(g) == ALE_REACTIONTIME));
    assert!(s.until(64, |s| s.ai.radio_barks.iter().any(|b| b.sprite == gs && b.bark == 35)));
    assert_eq!(s.actions.items.ales.len(), 1, "the ale is left");
    assert_eq!(s.main(g), DEFAULT);
    let t = s.t;
    assert_eq!(s.npc(g).head_icon(t), Some(HeadIcon::Marker(RAIN_CLOUD)));
}

/// Two guards and an enemy in front of the first, for the decision before a fight.
fn facing_robin(gap: f32) -> Option<(Play, usize, usize, usize)> {
    let (mut s, g, gs) = guard_in(H01)?;
    let h = s.hero();
    let f = s.forward(g);
    s.no_walls();
    s.stand(h);
    s.beside(h, gs, gap, f);
    s.heal(h);
    s.attack(g, h);
    s.set(g, ATTACKING, ATTACKING_REACTIONTIME);
    s.npc(g).until = 0;
    Some((s, g, gs, h))
}

/// `FUN_00432d30` [bin]: alone against one hero he fights unless he is badly hurt; then he runs for an officer once
/// (`+0x172`), later he flees. Courage 100 always fights.
#[test]
fn wounded_guard_gives_way() {
    let outcome = |health: i32, courage: u16, ran: bool| {
        let (mut s, g, gs, _) = facing_robin(150.0)?;
        s.actions.soldier_spirit.insert(gs, (courage, 0));
        let n = s.actions.npcs.get_mut(&gs).unwrap();
        n.health = (i32::from(n.max_health) * health / 100).max(1) as _;
        // An officer at his post behind him: his presence counts thirtyfold, but not for a man half dead.
        let o = s.ai.npcs.iter().position(|n| n.role == Role::Guard && n.sprite != gs)?;
        let os = s.sp(o);
        s.rank(o, 1);
        s.rank(g, 0);
        s.free(o);
        s.post(o);
        s.sprites[os].hidden = false;
        let f = s.forward(g);
        s.beside(os, gs, 250.0, (-f.0, -f.1));
        s.npc(g).idle_ticks = if ran { GAVE_ORDERS } else { 0 };
        s.ai(|ai, s| ai.decide(s, g, &[], 1));
        Some((s.main(g), s.sub(g)))
    };
    let Some(sound) = outcome(100, 40, false) else { return };
    assert_eq!(sound.0, ATTACKING);
    assert_eq!(outcome(1, 1, false).unwrap(), (SEEKING, radio::RUNNING_TO_OFFICER));
    assert_eq!(outcome(1, 1, true).unwrap().0, FLEEING);
    assert_eq!(outcome(1, 100, false).unwrap().0, ATTACKING);
}

/// `FUN_0044a090`, code 0xf [bin]: a man of worth lets the lesser ones fight and keeps 100 to 200 px away, but takes
/// up his sword when nobody else has the enemy and he comes near.
#[test]
fn proud_man_lets_lesser_men_fight() {
    let Some((mut s, g, gs, h)) = facing_robin(150.0) else { return };
    let o = s.ai.npcs.iter().position(|n| n.role == Role::Guard && !n.ranged && n.sprite != gs).unwrap();
    let os = s.sp(o);
    let f = s.forward(g);
    s.sprites[os].hidden = false;
    s.beside(os, gs, 60.0, f);
    s.actions.soldier_spirit.insert(gs, (100, 50));
    s.actions.soldier_spirit.insert(os, (100, 0));
    s.ai(|ai, s| ai.decide(s, g, &[], 1));
    assert_eq!(s.sub(g), PROUD);
    s.npc(g).sub = PROUD_OVERVIEW;
    s.beside(h, gs, 60.0, f);
    s.ai(|ai, s| ai.decide(s, g, &[], 1));
    assert!(matches!(s.sub(g), RUNNING_TO_ENEMY | SWORDFIGHT), "{:x}", s.sub(g));
    // Too near while another man has him: back.
    s.set(g, ATTACKING, PROUD_OVERVIEW);
    s.fight(o, h, u64::MAX);
    s.ai.fights.insert((h, os));
    s.ai(|ai, s| ai.decide(s, g, &[], 1));
    assert_eq!(s.sub(g), PROUD_RETIRE);
}

/// `0x42a797..0x42a7c8`, `0x42a848` [bin]: one time in 16 he looks to both sides, then waits 5 ticks more.
#[test]
fn proud_man_looks_round_now_and_then() {
    let Some((mut s, g, gs, _)) = facing_robin(150.0) else { return };
    let mut looks = 0;
    for tick in 1..=320u64 {
        s.set(g, ATTACKING, PROUD);
        s.npc(g).until = 0;
        s.ai(|ai, s| ai.behave_aside(s, g, &[], tick));
        assert_eq!(s.sub(g), PROUD_OVERVIEW);
        if s.npc(g).until != 0 {
            assert_eq!(s.npc(g).until, tick + 20);
            continue;
        }
        looks += 1;
        assert!(s.npc_busy(gs) && s.npc(g).head != 0.0);
        s.npc_cancel_glance(gs);
        s.ai(|ai, s| ai.behave_aside(s, g, &[], tick));
        assert_eq!((s.sub(g), s.npc(g).until, s.npc(g).head), (PROUD_OVERVIEW, tick + 5, 0.0));
    }
    assert!((8..36).contains(&looks), "{looks}");
}

/// `FUN_00442470` [bin]: with a comrade at the enemy the observer keeps his distance (200 px less his courage) with
/// 50 px of slack, and strikes once the enemy turns his back or nobody has him.
#[test]
fn observer_keeps_his_ring_and_waits_for_a_chance() {
    let run = |gap: f32, back: bool, fought: bool| {
        let (mut s, g, gs, h) = facing_robin(gap)?;
        let o = s.ai.npcs.iter().position(|n| n.role == Role::Guard && !n.ranged && n.sprite != gs)?;
        let os = s.sp(o);
        let f = s.forward(g);
        s.sprites[os].hidden = false;
        s.beside(os, h, 40.0, f);
        s.actions.soldier_spirit.insert(gs, (50, 0));
        if fought {
            s.fight(o, h, u64::MAX);
            s.ai.fights.insert((h, os));
        }
        let (a, b) = (s.pos(g), s.feet_of(h));
        let to_him = crate::anim::dir_from_vector(b.0 - a.0, b.1 - a.1);
        s.mover(h).dir = if back { to_him } else { (to_him + 8) & 15 };
        s.set(g, ATTACKING, OBSERVE);
        s.ai(|ai, s| ai.observe(s, g, &[], 1));
        let to = s.npc(g).goal;
        Some((s.sub(g), to.map(|p| dist(p, b) - dist(a, b))))
    };
    let Some(near) = run(60.0, false, true) else { return };
    assert!(near.0 == OBSERVE_AND_MOVE && near.1.unwrap() > 20.0, "{near:?}");
    let far = run(260.0, false, true).unwrap();
    assert!(far.0 == OBSERVE_AND_MOVE && far.1.unwrap() < -20.0, "{far:?}");
    for (back, fought) in [(true, true), (false, false)] {
        assert_eq!(run(150.0, back, fought).unwrap().0, RUNNING_TO_ENEMY, "{back} {fought}");
    }
}

/// A guard and Robin with open sight; the others stand still.
fn chaser(mission: &str) -> Option<(Play, usize, usize, usize)> {
    let mut s = load(mission)?;
    let h = s.named("RobinHood");
    let g = s.npcs(|n| n.role == Role::Guard && !n.ranged)[0];
    let gs = s.sp(g);
    s.no_walls();
    s.hold_others(&[g]);
    s.stand(h);
    s.heal(h);
    Some((s, g, gs, h))
}

/// Places to fight across a low jump: a spot 90 px from the own end of it, and the enemy's place at the other end.
fn low_jump_spots(nav: &NavMesh, reach: f32) -> Vec<(usize, Vec2, usize, Vec2)> {
    let spots: Vec<_> = nav.links.iter()
        .filter(|l| matches!(l.kind, crate::nav::LinkKind::Jump { .. }))
        .flat_map(|l| [(l.a, l.b), (l.b, l.a)])
        .filter_map(|(a, b)| {
            let his = nav.areas[b.area].nearest_free(b.pos, nav.half, 16)?;
            let line = nav.strike_line(a.area, b.area, his, reach)?;
            let mine = nav.areas[a.area].nearest_free(line, nav.half, 16)?;
            let from = (0..16).map(|d| off(mine, crate::anim::dir_vector(d), 90.0))
                .find(|&p| nav.areas[a.area].point_free(p, nav.half) && nav.areas[a.area].segment_free(p, mine, nav.half))?;
            Some((a.area, from, b.area, his))
        })
        .take(6)
        .collect();
    assert!(!spots.is_empty());
    spots
}

/// `FUN_00484870`, `0x42f978..0x42fad2` [bin]: an enemy across a low jump is fought from the own end of it.
#[test]
fn soldier_fights_across_a_low_jump() {
    let Some((s, _, gs, _)) = chaser(H07) else { return };
    let nav = s.nav.clone().unwrap();
    let mut struck = 0;
    for (area, from, his_area, his) in low_jump_spots(&nav, f32::from(s.sword_of(gs).unwrap().dist[2])) {
        let (mut s, g, gs, h) = chaser(H07).unwrap();
        s.actions.auto_continue_melee = false;
        s.put(gs, from, Some(area), nav.areas[area].layer);
        s.put(h, his, Some(his_area), nav.areas[his_area].layer);
        s.attack(g, h);
        s.npc(g).next_repath = 0;
        let fights = s.until(200, |s| s.sub(g) == SWORDFIGHT);
        assert!(fights, "from {from:?} to {his:?}: {:x?}", s.state(g));
        assert_eq!(s.m(gs).area, Some(area));
        s.drain_action_events();
        struck += usize::from(s.until(200, |s| s.strikes(gs, h) > 0));
    }
    assert!(struck > 0);
}

/// `0x4a4d70..0x4a4f5e` [bin]: a hero ordered at an enemy across a low jump strikes from his own end of it.
#[test]
fn hero_strikes_across_a_low_jump() {
    let Some((s, _, _, h)) = chaser(H07) else { return };
    let nav = s.nav.clone().unwrap();
    for (area, from, his_area, his) in low_jump_spots(&nav, f32::from(s.sword_of(h).unwrap().dist[2])) {
        let (mut s, g, gs, h) = chaser(H07).unwrap();
        s.put(h, from, Some(area), nav.areas[area].layer);
        s.put(gs, his, Some(his_area), nav.areas[his_area].layer);
        s.hold_others(&[]);
        let line = s.ai.strike_line(&s, h, gs).unwrap();
        s.order_action(h, Order::Sword, gs).unwrap();
        s.drain_action_events();
        assert!(s.until(200, |s| s.strikes(h, gs) > 0), "from {from:?} to {his:?} ({:x?})", s.state(g));
        assert_eq!(s.m(h).area, Some(area));
        assert!(dist(s.feet_of(h), line) < 12.0, "{:?} {line:?}", s.feet_of(h));
    }
}

/// `0x42f4ca..0x42f588`, `0x42bb88..0x42bc4c` [bin]: a man on a ladder is waited for at its foot, and chased again
/// once he is off it.
#[test]
fn soldier_waits_at_the_foot_of_the_ladder() {
    let Some((mut s, g, gs, h)) = chaser(S02) else { return };
    let nav = s.nav.clone().unwrap();
    let (shaft, foot, from) = nav.areas.iter().enumerate().filter(|(_, a)| a.lift > 1)
        .flat_map(|(k, a)| a.links.iter().map(move |&l| (k, l)))
        .find_map(|(k, l)| {
            let l = &nav.links[l];
            let foot = if l.a.area == k { l.b } else { l.a };
            let free = |p: &Vec2| nav.areas[foot.area].point_free(*p, nav.half);
            Some((k, foot, (0..16).map(|d| off(foot.pos, crate::anim::dir_vector(d), 120.0)).find(free)?))
        })
        .unwrap();
    let layer = nav.areas[foot.area].layer;
    s.put(gs, from, Some(foot.area), layer);
    s.put(h, nav.areas[shaft].outline[0], Some(shaft), nav.areas[shaft].layer);
    s.attack(g, h);
    s.npc(g).next_repath = 0;
    s.run(2);
    assert_eq!(s.sub(g), RUNNING_TO_LADDER);
    assert!(s.until(400, |s| s.sub(g) == WAITING_AT_LADDER), "{:x?}", s.state(g));
    assert!(dist(s.pos(g), foot.pos) < 60.0);
    s.run(100);
    assert_eq!(s.sub(g), WAITING_AT_LADDER);
    s.put(h, from, Some(foot.area), layer);
    assert!(s.until(30, |s| matches!(s.sub(g), RUNNING_TO_ENEMY | SWORDFIGHT)), "{:x?}", s.state(g));
}

/// `FUN_0044dd70`, `0x42bc51..0x42bd4d` [bin]: a soldier follows the way of a climber as far as he can, watches him
/// from there, and searches once he has lost sight of him.
#[test]
fn soldier_follows_a_climber_as_far_as_he_can() {
    let Some((mut s, g, gs, h)) = chaser(H07) else { return };
    let nav = s.nav.clone().unwrap();
    let npc = crate::nav::Caps::npc(s.door_user_of(gs));
    let start = s.m(gs).plan_from();
    let start = (start.0.unwrap(), start.1);
    let (area, at) = nav.areas.iter().enumerate().filter(|(_, a)| !a.interior && a.lift == 0)
        .find_map(|(k, a)| {
            let l = &nav.links[*a.links.first()?];
            let e = if l.a.area == k { l.a.pos } else { l.b.pos };
            let p = a.nearest_free(e, nav.half, 16)?;
            let limit = nav.last_reach(start, (k, p), s.caps_of(h), npc)?;
            (nav.find_path_caps(start.0, start.1, k, p, npc).is_none() && dist(limit.1, start.1) > 100.0).then_some((k, p))
        })
        .unwrap();
    s.put(h, at, Some(area), nav.areas[area].layer);
    s.attack(g, h);
    (s.npc(g).next_repath, s.npc(g).lost) = (0, 2);
    s.run(2);
    assert_eq!(s.sub(g), RUNNING_TO_LIMIT);
    assert!(s.until(4000, |s| s.sub(g) == WAITING_AT_LIMIT), "{:x?}", s.state(g));
    let limit = nav.last_reach(start, (area, at), s.caps_of(h), npc).unwrap().1;
    assert!(dist(s.pos(g), limit) < 80.0);
    s.sprites[h].hidden = true;
    s.beside(h, gs, 3000.0, (1.0, 0.0));
    assert!(s.until(200, |s| s.main(g) == SEEKING), "{:x?}", s.state(g));
}

/// `FUN_0044afa0`, `0x4310b6` [bin]: a boss in full armour attacks nobody but Robin and keeps his distance from others;
/// `0x42f1c8..0x42f4c0`: two runners swap enemies when that makes their ways shorter.
#[test]
fn a_boss_fights_only_robin_and_runners_swap_enemies() {
    let Some((mut s, g, gs, h)) = facing_robin(150.0) else { return };
    s.actions.npcs.get_mut(&gs).unwrap().armoured = true;
    s.actions.soldier_spirit.insert(gs, (100, 0));
    s.ai(|ai, s| ai.decide(s, g, &[], 1));
    assert_eq!(s.sub(g), RUNNING_TO_ENEMY);
    assert!(s.ai.may_attack(&s, g, h));
    // Any man who is not Robin will do.
    let o = s.other_guard(&[g]);
    let os = s.sp(o);
    assert!(!s.ai.may_attack(&s, g, os) && !s.ai.may_attack(&s, o, gs));

    let mut n = [g, o].map(|i| s.npc(i).clone());
    let f = s.forward(g);
    s.sprites[os].hidden = false;
    s.beside(os, gs, 60.0, f);
    s.beside(h, gs, 90.0, f);
    let back = s.guards().into_iter().find(|&k| k != g && k != o).unwrap();
    let bs = s.sp(back);
    s.beside(bs, gs, 30.0, (-f.0, -f.1));
    (n[0].target, n[1].target) = (Some(h), Some(bs));
    for (k, i) in [g, o].into_iter().enumerate() {
        (n[k].main, n[k].sub) = (ATTACKING, RUNNING_TO_ENEMY);
        *s.npc(i) = n[k].clone();
    }
    s.ai(|ai, s| ai.swap_enemies(s, g));
    assert_eq!((s.npc(g).target, s.npc(o).target), (Some(bs), Some(h)));
}

/// `0x47e660..0x47e712` [bin]: with a wall behind him he steps back beside it.
#[test]
fn no_room_to_step_back_sends_him_along_the_wall() {
    let Some((mut s, g, gs, h)) = chaser(H01) else { return };
    let nav = s.nav.clone().unwrap();
    let a = s.m(gs).area.unwrap();
    let area = &nav.areas[a];
    // A wall that runs askew, he with his back to it.
    let (at, back) = area.outline.iter().zip(area.outline.iter().cycle().skip(1))
        .filter(|(p, q)| dist(**p, **q) > 80.0)
        .flat_map(|(p, q)| (0..16).map(move |d| (((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0), crate::anim::dir_vector(d))))
        .find_map(|(m, v)| {
            let at = area.nearest_free(m, nav.half, 20)?;
            let front = (at.0 - 12.0 * v.0, at.1 - 12.0 * v.1);
            let behind = (at.0 + 25.0 * v.0, at.1 + 25.0 * v.1);
            let blocked = !area.segment_free(at, behind, nav.half) && area.point_free(front, nav.half);
            let spot = crate::actions::legup::PushOut::new(&nav, area.layer, at).spot(behind, nav.half)?;
            (blocked && dist(spot, at) > 8.0 && area.point_free(spot, nav.half)).then_some((at, v))
        })
        .unwrap();
    s.put(gs, at, Some(a), area.layer);
    s.put(h, (at.0 - 12.0 * back.0, at.1 - 12.0 * back.1), Some(a), area.layer);
    s.fight(g, h, u64::MAX - 1);
    s.ai.fights.insert((h, gs));
    assert!(s.until(300, |s| dist(s.feet_of(gs), at) > 5.0), "still at {:?}", s.feet_of(gs));
}

/// `FUN_00449af0`, `0x42bde6`: an officer who loses heart runs once to a house with three ordinary soldiers inside; those
/// on duty come out with him, with frightened ones he hides.
#[test]
fn an_officer_fetches_the_soldiers_in_a_house() {
    for (men, state, end) in [
        (3, (DEFAULT, ONPOST), radio::OFFICER_WAIT_INSIDE),
        (3, (FLEEING, HIDING), HIDING),
        (2, (DEFAULT, ONPOST), RUN_TO_DOOR),
    ] {
        let Some((mut s, o, os, h)) = facing_robin(150.0) else { return };
        s.rank(o, 1);
        let door = s.ai.house_door(&s, o, None, false).unwrap();
        let inside = s.guards().into_iter().filter(|&i| i != o && !s.npc(i).ranged).take(men).collect::<Vec<_>>();
        assert_eq!(inside.len(), men);
        let layer = s.nav.as_ref().unwrap().areas[door.house].layer;
        for &j in &inside {
            let js = s.sp(j);
            s.rank(j, 0);
            s.free(j);
            s.place(js, door.inside, layer);
            let m = s.mover(js);
            (m.area, m.climb.inside) = (Some(door.house), true);
            s.sprites[js].hidden = true;
        }
        s.actions.soldier_spirit.insert(os, (1, 0));
        s.actions.npcs.get_mut(&os).unwrap().health = 1;
        s.npc(o).idle_ticks = 0;
        s.ai(|ai, s| ai.decide(s, o, &[], 1));
        if men < 3 {
            assert_eq!(s.state(o), (FLEEING, end));
            continue;
        }
        assert_eq!(s.state(o), (FLEEING, RUN_TO_ALERT_SOLDIERS));
        s.hold_others(&[o]);
        s.sprites[h].hidden = true;
        assert!(s.until(3000, |s| s.m(os).climb.inside && !s.ai.moving(s, o) || s.sub(o) != RUN_TO_ALERT_SOLDIERS));
        for &j in &inside {
            s.free(j);
            s.set(j, state.0, state.1);
        }
        s.set(o, FLEEING, RUN_TO_ALERT_SOLDIERS);
        s.ai(|ai, s| ai.alert_the_house(s, o, 5000));
        assert_eq!(s.sub(o), end, "{:#x}", s.sub(o));
    }
}

/// `0x43d6cc`: a patrol chief who left his men for ale and dealt with a report meanwhile ends his search in silence.
#[test]
fn a_chief_away_from_his_patrol_ends_a_reported_search_silently() {
    for (away, quiet) in [(true, true), (false, false)] {
        let Some((mut s, men)) = patrol_scene(S02, 30, 400) else { return };
        assert!(!men.is_empty());
        let (c, cs) = (30, s.sp(30));
        let at = s.feet_of(s.sp(men[0]));
        s.ai.patrols.groups.get_mut(&c).unwrap().back = away.then_some(at);
        s.ai.keep_report(c);
        s.set(c, SEEKING, SEEKPOINT_WATCHING);
        s.ai.seek_flags.insert(cs, SEEK_FLAG_DEFAULT);
        s.ai.events.clear();
        s.ai(|ai, s| ai.advance_seek(s, c, 500));
        assert_eq!(s.sub(c) == patrol::RETURN_TO_PATROL, away);
        let said = s.ai.events.iter().any(|e| matches!(e, AiEvent::SearchNothingFound { npc } if *npc == cs));
        assert_eq!(said, !quiet);
        s.ai(|ai, s| ai.resume(s, c));
        assert!(!s.ai.patrols.groups[&c].reported);
    }
}

/// `0x42f008`: a swordsman goes for the man who holds the other up.
#[test]
fn a_soldier_attacks_the_man_below() {
    use crate::actions::legup::LegUp;
    let Some((mut s, g, gs, h)) = facing_robin(150.0) else { return };
    let base = s.other_guard(&[g]); // anybody will do
    let bs = s.sp(base);
    s.beside(bs, gs, 150.0, (0.0, 1.0));
    s.mover(h).climb.legup = Some(LegUp::Rider { phase: RiderPhase::OnHands, base: bs, since: 0, after: None });
    s.npc(g).target = Some(h);
    s.set(g, ATTACKING, RUNNING_TO_ENEMY);
    s.ai(|ai, s| ai.chase(s, g, 1));
    assert_eq!(s.npc(g).target, Some(bs));
}
