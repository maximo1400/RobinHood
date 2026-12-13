//! Isolated player orders, with the mission VM running but patrols and auto-repeat off.
use super::{
    Caps, DecodedSave, Difficulty, GameData, LAST_PANIC, Order, SAVE_VERSION, SaveHeader, Scene, ScriptRuntime,
    SessionState, Vec2, decode_mission_save, encode_mission_save,
};
use anyhow::{Context, Result, bail};
use rhviewer::actions::{self, ActionEvent as E, Hit, Missile, NpcState, Order::*, ids};
use rhviewer::anim::AnimTable;
use rhviewer::nav::{LinkEnd, LinkKind};
use std::{path::Path, sync::Mutex, time::Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ability {
    Act(Order),
    SelfHeal,
    Drop,
    Pick,
    Climb,
    Jump,
    Crouch,
    Stand,
    Mount,
    Escort,
}
use Ability::*;

fn abilities(s: &Scene, h: usize) -> Vec<Ability> {
    let mut out = vec![Crouch, Stand];
    let table = AnimTable::new(s.sprites[h].object());
    for slot in 0..3 {
        if let Some(o) = s.slot_order(h, slot) {
            out.push(Act(o));
            if o == Heal {
                out.push(SelfHeal)
            }
            if o == Shield {
                out.push(Escort)
            }
        }
    }
    for (o, id) in [
        (Search, ids::SEARCH_BODY),
        (Pickpocket, ids::PICKPOCKET),
        (Punch, ids::PUNCH),
    ] {
        if table.has(id) && !out.contains(&Act(o)) {
            out.push(Act(o))
        }
    }
    if !s.hero_strikes(h).is_empty() {
        out.push(Act(Sword))
    }
    if let Some(st) = &s.actions.heroes[&h].stats {
        for (id, a) in [
            (21, Climb),
            (22, Jump),
            (actions::SKILL_REVIVE, Act(Revive)),
            (actions::SKILL_TIE, Act(Tie)),
            (28, Pick),
            (actions::SKILL_FINISH, Act(Finish)),
        ] {
            if st.has_skill(id) {
                out.push(a)
            }
        }
        if st.has_skill(22) && table.has(actions::legup::anims::RIDER_MOUNT) {
            out.push(Mount)
        }
        if st.has_skill(actions::legup::SKILL_CARRY) || st.has_skill(actions::legup::SKILL_CARRY_HANG) {
            out.extend([Act(Carry), Drop])
        }
    }
    out
}

struct World {
    s: Scene,
    rt: Option<ScriptRuntime>,
    tick: u64,
}
impl World {
    fn save(&self) -> Result<DecodedSave> {
        let hdr = SaveHeader {
            version: SAVE_VERSION,
            mission_name: self.s.mission_name.clone(),
            mission_title: String::new(),
            timestamp_secs: 0,
            sim_tick: self.tick,
            in_campaign: false,
            difficulty: Difficulty::Medium,
        };
        decode_mission_save(&encode_mission_save(
            &hdr,
            &SessionState::default(),
            &self.s,
            self.rt.as_ref(),
        )?)
    }
    fn load(&mut self, d: &DecodedSave) -> Result<()> {
        d.restore(&mut self.s, self.rt.as_mut())?;
        self.tick = d.header.sim_tick;
        self.s.ai.enabled = false;
        self.s.actions.auto_continue_melee = false;
        Ok(())
    }
    fn step(&mut self) -> (Vec<E>, usize) {
        self.tick += 1;
        rhviewer::script::runtime::step_scene(&mut self.s, self.rt.as_mut(), self.tick);
        let events = self.s.drain_action_events();
        let reveals = self.s.actions.disguise.reveals.len();
        if let Some(rt) = &mut self.rt {
            while rt.tick <= self.tick {
                rt.tick(&mut self.s)
            }
            rt.host.dialog_boxes.clear();
            let _ = rt.take_ui_events();
            let _ = rt.take_sound_events();
        }
        (events, reveals)
    }
    fn scripted(&self, h: usize) -> bool {
        self.rt.as_ref().is_some_and(|r| {
            r.host.world.entity_of_sprite(h).is_some_and(|i| {
                let e = &r.host.world.entities[i];
                e.scripted || e.moving.is_some()
            })
        })
    }
    fn place(&mut self, i: usize, p: LinkEnd) {
        let s = &mut self.s;
        s.order_stop(&[i]);
        let sp = &mut s.sprites[i];
        let m = sp.motion.as_deref_mut().unwrap();
        m.pos = p.pos;
        m.area = Some(p.area);
        m.layer = s.nav.as_ref().unwrap().areas[p.area].layer;
        m.path.clear();
        m.next = 0;
        m.climb = Default::default();
        m.crouched = false;
        sp.pos = m.feet();
        sp.hidden = false;
        if let Some(rt) = &mut self.rt {
            rt.player_ordered(i);
            if let Some(k) = rt.host.world.entity_of_sprite(i) {
                let e = &mut rt.host.world.entities[k];
                e.pos = p.pos;
                e.anim = None;
                e.posture = 1;
            }
        }
    }
}

// Keep both actors and the replacement move on one open patch of the same floor.
fn patch(s: &Scene, occupied: &[Vec2]) -> Option<LinkEnd> {
    let nav = s.nav.as_ref()?;
    // A walkable strip can still be under an overhang, or in another actor's way.
    let clear = |x: f32, y: f32| {
        !s.ai.prisms.iter().any(|p| {
            let (l, t, r, b) = p.bbox;
            p.zmax > 0. && r > x - 24. && l < x + 132. && b > y - 32. && t < y + 32.
        }) && !occupied.iter().any(|&p| actions::ground_dist(p, (x + 50., y)) < 130.)
    };
    for radius in [65., 32., 12.] {
        for (area, a) in nav.areas.iter().enumerate().filter(|(_, a)| !a.interior && a.lift == 0) {
            let (x, y, r, b) = a.bbox;
            for j in ((y as i32 + radius as i32)..b as i32).step_by(22) {
                for i in (x as i32..r as i32).step_by(48) {
                    let pos = (i as f32, j as f32);
                    if a.point_free((pos.0 + 25., pos.1), (72., radius))
                        && a.layer == 0
                        && clear(pos.0, pos.1)
                        && nav.locate((pos.0 + 90., pos.1), None) == Some(area)
                        && nav.locate(pos, None) == Some(area)
                    {
                        return Some(LinkEnd { area, pos });
                    }
                }
            }
        }
    }
    None
}

#[derive(Clone, Copy)]
struct Case {
    h: usize,
    a: Ability,
    t: usize,
    from: LinkEnd,
    to: LinkEnd,
    link: Option<usize>,
    slot: Option<usize>,
}
impl Case {
    fn new(s: &Scene, h: usize, a: Ability, p: LinkEnd) -> Result<Self> {
        let nav = s.nav.as_ref().unwrap();
        let mut c = Case {
            h,
            a,
            t: h,
            from: p,
            to: LinkEnd {
                pos: (p.pos.0 + 90., p.pos.1),
                ..p
            },
            link: None,
            slot: None,
        };
        if matches!(a, Pick | Climb | Jump) {
            let caps = Caps::from_skills(&s.actions.heroes[&h].stats.as_ref().unwrap().skills);
            for (li, l) in nav.links.iter().enumerate() {
                if !matches!(
                    (a, l.kind),
                    (Pick, LinkKind::BuildingDoor | LinkKind::Door)
                        | (Climb, LinkKind::Lift { kind: 3 })
                        | (Jump, LinkKind::Jump { .. })
                ) || !l.enabled
                    || !l.door_active
                {
                    continue;
                }
                for (side, (from, mut to)) in [(l.a, l.b), (l.b, l.a)].into_iter().enumerate() {
                    if nav.areas[from.area].interior || nav.areas[from.area].lift != 0 || !caps.can_enter(l, side) {
                        continue;
                    }
                    if a == Climb {
                        let Some(exit) = nav.links.iter().enumerate().find_map(|(j, e)| {
                            if j == li || !nav.is_link_open(j, caps.user) {
                                return None;
                            }
                            if e.a.area == to.area && caps.can_enter(e, 0) {
                                Some(e.b)
                            } else if e.b.area == to.area && caps.can_enter(e, 1) {
                                Some(e.a)
                            } else {
                                None
                            }
                        }) else {
                            continue;
                        };
                        to = exit;
                    }
                    if a != Pick
                        && !nav
                            .find_path_caps(from.area, from.pos, to.area, to.pos, caps)
                            .is_some_and(|path| path.iter().any(|pt| pt.link == Some(li)))
                    {
                        continue;
                    }
                    return Ok(Case {
                        from,
                        to,
                        link: Some(li),
                        ..c
                    });
                }
            }
            bail!("no usable link")
        }
        if matches!(a, Crouch | Stand) {
            return Ok(c);
        }
        if matches!(a, Mount | Escort) {
            c.t = s
                .heroes()
                .into_iter()
                .find(|&i| {
                    i != h
                        && !s.hero_down(i)
                        && !s.sprites[i].hidden
                        && (a == Escort || (0..3).any(|k| s.slot_order(i, k) == Some(LegUp)))
                })
                .context("no eligible teammate")?;
            c.to.pos.0 = p.pos.0 + 20.;
            return Ok(c);
        }
        let o = match a {
            Act(o) => o,
            Drop => Carry,
            SelfHeal => Heal,
            _ => unreachable!(),
        };
        if matches!(
            o,
            Shoot | Heal | ThrowApple | Catapult | ThrowPurse | EatMeat | ThrowNet | ThrowWasps | SetAle
        ) {
            c.slot = (0..3).find(|&k| s.slot_order(h, k) == Some(o));
        }
        if a == SelfHeal || o.on_self() || matches!(o, Shield | ThrowPurse) {
            return Ok(c);
        }
        c.t = if matches!(o, Heal | Revive) {
            s.heroes()
                .into_iter()
                .find(|&i| i != h && !s.hero_down(i) && !s.sprites[i].hidden)
                .context("no teammate")?
        } else {
            (0..s.sprites.len())
                .find(|&i| {
                    let sp = &s.sprites[i];
                    !sp.hidden
                        && sp.motion.is_some()
                        && s.is_hostile_npc(i)
                        && s.actions
                            .npcs
                            .get(&i)
                            .is_some_and(|n| !n.armoured && !n.rider && !n.down() && !n.tied && n.netted.is_none())
                        && (o != Carry || AnimTable::new(sp.object()).has(ids::BODY_CARRIED))
                })
                .context("no standing unarmoured guard")?
        };
        if !matches!(o, Shoot | ThrowApple | Catapult | ThrowNet | ThrowWasps) {
            c.to.pos.0 = p.pos.0 + 20.
        }
        Ok(c)
    }
    fn prepare(self, w: &mut World) -> Result<()> {
        let Self { h, t, a, from, to, .. } = self;
        w.place(h, from);
        if t != h {
            w.place(t, to)
        }
        let s = &mut w.s;
        if let Some(k) = self.slot {
            let x = s.actions.heroes.get_mut(&h).unwrap();
            x.ammo[k] = x.ammo[k].max(1);
            if a == Act(Shoot)
                && let Some(r) = &mut w.rt
                && let Some(i) = r.host.world.entity_of_sprite(h)
            {
                r.host.world.entities[i].properties.insert(0, x.ammo[k] as i32);
            }
        }
        match a {
            Pick => {
                let d = s.nav.as_ref().unwrap().door_of_link(self.link.unwrap()).unwrap();
                s.world.patches.set_gate_flags(d, [true; 4], s.nav.as_mut());
            }
            Act(Heal | EatMeat) | SelfHeal => s.actions.heroes.get_mut(&t).unwrap().health = 10,
            Act(Revive) => {
                s.on_hero_hit(t, None, KO);
            }
            Act(Tie | Search | Finish | Carry) | Drop => {
                s.on_npc_hit(t, None, KO);
            }
            _ => {}
        }
        if matches!(a, Act(Search | Pickpocket)) {
            s.actions.npcs.get_mut(&t).unwrap().money = 25;
            if let Some(r) = &mut w.rt
                && let Some(i) = r.host.world.entity_of_sprite(t)
            {
                r.host.world.entities[i].money = 25
            }
        }
        s.drain_action_events();
        // Set up compound orders through the same state transitions as play.
        match a {
            Mount => s.order_action(t, LegUp, t),
            Stand => s.order_crouch(h, true),
            Drop => s.order_action(h, Carry, t),
            _ => return Ok(()),
        }
        .map_err(anyhow::Error::msg)?;
        for _ in 0..150 {
            w.step();
            if w.scripted(h) || w.scripted(t) {
                bail!("script moved a participant during setup")
            }
            if self.idle(&w.s) && !w.s.hero_transitioning(t) {
                break;
            }
        }
        match a {
            Mount => anyhow::ensure!(
                w.s.legup_rider_for(&[h], t) == Some(h) && w.s.legup_headroom(t),
                "no ready base with headroom"
            ),
            Stand => anyhow::ensure!(w.s.crouched(h), "could not crouch"),
            Drop => anyhow::ensure!(w.s.actions.heroes[&h].carrying == Some(t), "could not lift body"),
            _ => unreachable!(),
        }
        Ok(())
    }
    fn issue(self, s: &mut Scene) -> Result<()> {
        let Self { h, t, a, to, .. } = self;
        match a {
            Act(o) if o.targets_ground() => s.order_at(h, o, to.pos),
            Act(o) => s.order_action(h, o, t),
            SelfHeal => s.order_action(h, Heal, h),
            Drop => s.order_drop(h),
            Mount => s.order_legup_mount(h, t),
            Escort => s.order_action(h, Shield, t),
            Crouch | Stand => s.order_crouch(h, a == Crouch),
            _ => {
                if s.order_move_into(&[h], to.area, to.pos, false) == 1 {
                    Ok(())
                } else {
                    Err("no path")
                }
            }
        }
        .map_err(anyhow::Error::msg)
    }
}
const KO: Hit = Hit { health: 0, ko: 400 };

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Normal,
    Move,
    Knockout,
    Gone,
    Reload,
}
use Mode::*;

#[derive(Debug, PartialEq)]
struct End {
    unlock: Option<u64>,
    sounds: usize,
    damage: usize,
    landings: usize,
    ko: u16,
    target_pos: Vec2,
    target_money: Option<i32>,
    anim: u16,
    effects: usize,
    ammo: [u16; 3],
    hp: i32,
    target_hp: Option<i32>,
    state: Option<NpcState>,
    money: i32,
    carrying: Option<usize>,
    tied: bool,
    net: bool,
    marked: bool,
    pose: bool,
    area: Option<usize>,
    pos: Vec2,
    ales: usize,
    wasps: usize,
    coins: usize,
    finished: u64,
}
impl Case {
    fn pose(self, s: &Scene) -> bool {
        match self.a {
            Crouch => s.crouched(self.h),
            Stand => !s.crouched(self.h),
            Act(Shield) => s.shield_raised(self.h),
            Escort => s.shield_protege(self.h) == Some(self.t),
            Mount => s.on_legup_hands(self.h),
            Act(LegUp) => s.in_legup_stance(self.h) && !s.legup_transitioning(self.h),
            Act(Disguise) => s.is_disguised(self.h),
            Pick => s.nav.as_ref().unwrap().links[self.link.unwrap()].door_flags == [false; 4],
            Climb | Jump => s.sprites[self.h].motion.as_ref().unwrap().area == Some(self.to.area),
            _ => false,
        }
    }
    fn event(self, e: &E) -> bool {
        let Self { h, t, a, .. } = self;
        match (a, e.clone()) {
            (Stand | Crouch, E::Crouched { hero, crouched, .. }) => hero == h && crouched == (a == Crouch),
            (Act(Punch | Strangle | Finish), E::Hit { target, source, .. }) => target == t && source == Some(h),
            (Act(Sword), E::Strike { target, by, .. })
            | (Act(Carry), E::PickedUp { target, by, .. })
            | (Drop, E::Dropped { target, by, .. })
            | (Act(Tie), E::Tied { target, by, .. })
            | (Act(Revive), E::Awakened { target, by, .. })
            | (
                Act(Search | Pickpocket),
                E::Stole {
                    target, by, amount: 25, ..
                },
            )
            | (SelfHeal | Act(Heal | EatMeat), E::Healed { target, by, .. })
            | (Act(Shoot), E::ArrowShot { target, by, .. }) => target == t && by == h,
            (Act(Whistle), E::Whistled { by, .. }) => by == h,
            (
                Act(ThrowApple),
                E::MissileLanded {
                    kind: Missile::Apple,
                    hit,
                    ..
                },
            )
            | (
                Act(Catapult),
                E::MissileLanded {
                    kind: Missile::Stone,
                    hit,
                    ..
                },
            ) => hit == Some(t),
            (Act(ThrowNet), E::MissileLanded { kind: Missile::Net, .. })
            | (
                Act(ThrowWasps),
                E::MissileLanded {
                    kind: Missile::Nest, ..
                },
            )
            | (
                Act(ThrowPurse),
                E::MissileLanded {
                    kind: Missile::Purse, ..
                },
            ) => true,
            _ => false,
        }
    }
    fn idle(self, s: &Scene) -> bool {
        let m = s.sprites[self.h].motion.as_ref().unwrap();
        !s.actions.heroes[&self.h].busy()
            && !s.hero_transitioning(self.h)
            && !m.is_moving()
            && m.climb.transit.is_none()
            && m.climb.pick.is_none()
    }
    fn walk(self, s: &mut Scene) -> Result<LinkEnd> {
        let m = s.sprites[self.h].motion.as_ref().unwrap();
        let (area, pos) = m.plan_from();
        let mut goal = self.from;
        if self.link.is_none() {
            if actions::ground_dist(pos, goal.pos) < 20. {
                goal.pos.0 -= 40.
            }
        } else {
            let nav = s.nav.as_ref().unwrap();
            let area = area.context("no floor")?;
            let ar = &nav.areas[area];
            if ar.interior {
                goal = self.from
            } else {
                let start = if ar.lift != 0 { self.to } else { LinkEnd { pos, area } };
                let ar = &nav.areas[start.area];
                goal = (0..16)
                    .find_map(|d| {
                        let v = actions::items::dir_offset(d, 32.);
                        let q = (start.pos.0 + v.0, start.pos.1 + v.1);
                        ar.point_free(q, nav.half).then_some(LinkEnd { pos: q, ..start })
                    })
                    .unwrap_or(if area == self.from.area { self.to } else { self.from });
            }
        }
        anyhow::ensure!(
            s.order_move_into(&[self.h], goal.area, goal.pos, false) == 1,
            "move refused {goal:?} from {area:?} {pos:?}"
        );
        Ok(goal)
    }
    fn test(self, w: &mut World, mode: Mode, mid: u64, start: &DecodedSave) -> Result<Option<End>> {
        let Self { h, t, a, slot, .. } = self;
        let mut ammo = w.s.actions.heroes[&h].ammo;
        let purse = w.s.actions.purse;
        let mut ales = w.s.actions.items.ales.len();
        let mut last = self.pose(&w.s);
        let mut unlock = None;
        self.issue(&mut w.s)?;
        let mut effects = 0;
        let mut expected = 1;
        let mut finished = 0;
        let mut crossed = false;
        let mut destination = None;
        let mut sounds = 0;
        let mut damage = 0;
        let mut landings = 0;
        for elapsed in 1..=600 {
            if elapsed == mid + 1 && mode != Normal {
                let s = &mut w.s;
                if !matches!(mode, Reload) {
                    // A released missile continues in flight. KO also drops a carried body.
                    expected = effects.max(usize::from(s.actions.heroes[&h].ammo != ammo));
                    // on_hero_hit clears crouch immediately and emits Crouched(false).
                    if mode == Knockout && matches!(a, Drop | Stand) {
                        expected = 1
                    }
                    if mode == Gone && matches!(a, Act(ThrowNet | ThrowWasps)) {
                        expected = 1
                    }
                    // A new path may finish the current link first. KO snaps to the nearest
                    // valid floor, which can also be the far side.
                    if matches!(a, Climb | Jump) {
                        expected = usize::from(self.pose(s))
                    }
                }
                match mode {
                    Move => destination = Some(self.walk(s)?),
                    Knockout => {
                        s.on_hero_hit(h, None, KO);
                        anyhow::ensure!(s.hero_down(h), "KO failed");
                    }
                    Gone if a == Pick => {
                        let door = s.nav.as_ref().unwrap().door_of_link(self.link.unwrap()).unwrap();
                        s.world.patches.set_gate_flag(door, 3, false, s.nav.as_mut());
                    }
                    Gone => {
                        if let Some(rt) = &mut w.rt
                            && let Some(i) = rt.host.world.entity_of_sprite(t)
                        {
                            rt.host.world.entities[i].removed = true;
                        }
                        s.sprites[t].hidden = true;
                        s.script_absent.insert(t);
                    }
                    Reload => {
                        let save = w.save()?;
                        w.load(start)?;
                        w.load(&save)?;
                    }
                    Normal => unreachable!(),
                }
            }
            let (events, reveals) = w.step();
            if mode == Gone && a == Act(Carry) && elapsed > mid {
                anyhow::ensure!(
                    !events.iter().any(|e| matches!(e,
                        E::Noise { kind: actions::NoiseKind::BodyDrop, source, .. } if *source == h
                    )),
                    "removed body made a drop noise"
                );
            }
            if w.scripted(h) {
                return Ok(None);
            }
            let s = &w.s;
            let m = s.sprites[h].motion.as_ref().unwrap();
            crossed |= m.climb.transit.as_ref().is_some_and(|x| Some(x.link) == self.link) || m.climb.pick.is_some();
            effects += events.iter().filter(|e| self.event(e)).count();
            sounds += s
                .actions
                .stimuli
                .heard
                .iter()
                .filter(|v| {
                    v.source == h
                        && match a {
                            Act(ThrowApple | Catapult) => v.kind == actions::HeardKind::Apple && v.to == Some(t),
                            Act(Whistle) => {
                                v.kind == actions::HeardKind::Whistle && v.radius == actions::WHISTLE_RADIUS
                            }
                            Act(ThrowPurse) => v.kind == actions::HeardKind::Purse && v.radius == actions::PURSE_RADIUS,
                            _ => false,
                        }
                })
                .count();
            damage += events
                .iter()
                .filter(
                    |e| matches!(e, E::Hit { target, source: Some(i), hit, .. } if *target == t && *i == h && *hit == actions::STONE_HIT),
                )
                .count();
            landings += events
                .iter()
                .filter(|e| matches!(e, E::ArrowLanded { pos, .. } if actions::ground_dist(*pos, self.to.pos) < 120.))
                .count();
            if a == Act(Spy) {
                effects += reveals
            }
            if a == Act(SetAle) {
                effects += s.actions.items.ales.len().saturating_sub(ales);
                ales = s.actions.items.ales.len();
            }
            let pose = self.pose(s);
            if a == Pick && pose && !last {
                unlock = Some(elapsed)
            }
            if elapsed > mid && matches!(mode, Move | Knockout) && matches!(a, Climb | Jump) {
                anyhow::ensure!(m.climb.transit.is_none() || mode == Move, "KO left a crossing active");
            } else if !matches!(a, Stand | Crouch) {
                effects += usize::from(pose && !last);
            }
            last = pose;
            if self.idle(s) {
                if finished == 0 {
                    finished = elapsed
                }
                if elapsed >= finished + 8
                    && elapsed > mid
                    && ((effects >= expected && (a != Act(Shoot) || landings == expected)) || elapsed >= finished + 60)
                {
                    break;
                }
            } else {
                finished = 0
            }
        }
        let s = &mut w.s;
        let x = &s.actions.heroes[&h];
        let n = s.actions.npcs.get(&t);
        let m = s.sprites[h].motion.as_ref().unwrap();
        let end = End {
            unlock,
            sounds,
            damage,
            landings,
            ko: n.map_or(x.ko_meter, |n| n.ko_meter),
            target_pos: s.feet_of(t),
            target_money: n.map(|n| n.money),
            anim: s.sprites[h].anim,
            effects,
            ammo: x.ammo,
            hp: x.health,
            target_hp: s.health_of(t),
            state: s
                .npc_state(t)
                .or_else(|| s.actions.heroes.get(&t).and_then(|v| v.state)),
            money: s.actions.purse - purse,
            carrying: x.carrying,
            tied: n.is_some_and(|v| v.tied),
            net: s.net_of(t).is_some(),
            marked: n.is_some_and(|v| v.apple_until > w.tick),
            pose: last,
            area: m.area,
            pos: m.pos,
            ales,
            wasps: s.actions.items.wasps.len(),
            coins: s.actions.items.coins.len(),
            finished,
        };
        anyhow::ensure!(finished > 0 && self.idle(s), "still busy at 600 ticks");
        if let Some(k) = slot {
            ammo[k] -= expected as u16
        }
        anyhow::ensure!(
            effects == expected && end.ammo == ammo,
            "expected {expected} effects, ammo {ammo:?}, got {effects}, {:?} finish={finished} area={:?} from {:?} to {:?}",
            end.ammo,
            end.area,
            self.from,
            self.to
        );
        if mode == Knockout {
            anyhow::ensure!(
                s.hero_down(h)
                    && !s.shield_raised(h)
                    && !s.in_legup_stance(h)
                    && !s.is_disguised(h)
                    && x.carrying.is_none(),
                "KO left active state {end:?}"
            );
        } else {
            anyhow::ensure!(!s.hero_down(h), "hero down");
            if mode == Gone && matches!(a, Act(Carry) | Drop) {
                anyhow::ensure!(
                    end.carrying.is_none() && n.unwrap().carried_by.is_none(),
                    "still carrying removed target"
                );
            }
            if mode == Gone && a == Pick {
                anyhow::ensure!(
                    end.area == Some(self.from.area) && !end.pose,
                    "picked or crossed disabled lock"
                );
            }
            if mode == Gone && matches!(a, Mount | Escort) {
                anyhow::ensure!(!last, "retained missing teammate");
            }
            if mode == Gone && matches!(a, Act(ThrowNet | ThrowWasps)) {
                anyhow::ensure!(!end.net && s.sprites[t].hidden, "ground throw caught absent target");
            }
            if matches!(mode, Normal | Reload) {
                let ok = match a {
                    Act(Heal) | SelfHeal => end.target_hp == Some(85),
                    Act(EatMeat) => {
                        end.hp
                            == if x.stats.as_ref().unwrap().has_item(actions::ITEM_FOOD) {
                                50
                            } else {
                                90
                            }
                    }
                    Act(Tie) => end.tied,
                    Act(Carry) => end.carrying == Some(t) && n.unwrap().carried_by == Some(h),
                    Drop => end.carrying.is_none() && n.unwrap().carried_by.is_none(),
                    Act(Search | Pickpocket) => end.money == 25 && n.unwrap().money == 0,
                    Act(Finish | Strangle) => end.state == Some(NpcState::Dead),
                    Act(Revive) => !s.hero_down(t),
                    Act(ThrowPurse) => end.money == -actions::PURSE_COST && sounds == 1,
                    Act(Whistle) => sounds == 1,
                    Act(Shoot) => landings == 1,
                    Act(ThrowNet) => end.net,
                    Act(ThrowApple) => end.marked && sounds == 1,
                    Act(ThrowWasps) => end.wasps > 0,
                    // A successful dodge sends EVENT-APPLE instead of damage [bin].
                    Act(Catapult) => damage + sounds == 1,
                    Act(Shield | LegUp | Disguise) | Crouch | Stand | Mount | Escort => last,
                    Pick | Climb | Jump => crossed && last && end.area == Some(self.to.area),
                    _ => true,
                };
                anyhow::ensure!(ok, "wrong result {end:?}");
            }
            if let Some(goal) = destination {
                anyhow::ensure!(
                    end.area == Some(goal.area) && actions::ground_dist(end.pos, goal.pos) < 5.,
                    "move missed {goal:?}: {end:?}"
                );
            }
            self.walk(s).context("follow-up move")?;
        }
        Ok(Some(end))
    }
}

#[derive(Default)]
struct Report {
    checks: usize,
    notes: Vec<String>,
    issues: Vec<String>,
}
fn mission(gd: &GameData, name: &str, r: &mut Report) -> Result<()> {
    let mut s = Scene::load(gd, name)?;
    let mut rt = ScriptRuntime::load(gd, &s)?;
    if let Some(vm) = &mut rt {
        vm.popup_auto_close = Some(5);
        vm.start(&s);
        vm.apply(&mut s)
    }
    let mut w = World { s, rt, tick: 0 };
    while w.tick < 1200 {
        w.step();
        if w.tick >= 40
            && w.rt.as_ref().is_none_or(|vm| !vm.host.user_locked)
            && w.s.heroes().iter().all(|&h| !w.scripted(h))
        {
            break;
        }
    }
    let heroes = w.s.heroes();
    if heroes.is_empty() {
        r.notes.push("no heroes in play".into());
        return Ok(());
    }
    // Patrols may still have paths from the intro, and the VM may spawn a
    // convoy right across the range. Sample their positions before choosing it.
    let base = w.save()?;
    w.load(&base)?;
    let mut occupied = Vec::new();
    for tick in 0..=100 {
        if tick % 10 == 0 {
            occupied.extend(
                w.s.sprites
                    .iter()
                    .filter(|sp| !sp.hidden)
                    .filter_map(|sp| sp.motion.as_ref().map(|m| m.pos)),
            );
        }
        w.step();
    }
    w.load(&base)?;
    let Some(p) = patch(&w.s, &occupied) else {
        r.notes.push("no open floor".into());
        return Ok(());
    };
    let mut seen = std::collections::HashSet::new();
    for h in heroes {
        w.load(&base)?;
        let label = w.s.sprites[h].label.split(" (").next().unwrap().to_string();
        if w.scripted(h) || w.s.hero_down(h) || w.s.sprites[h].hidden {
            r.notes.push(format!("{label} scripted, down or hidden"));
            continue;
        }
        if !seen.insert(label.clone()) {
            continue;
        }
        for a in abilities(&w.s, h) {
            let tag = format!("{label} {a:?}");
            w.load(&base)?;
            let c = match Case::new(&w.s, h, a, p) {
                Ok(c) => c,
                Err(e) => {
                    r.notes.push(format!("{tag} {e}"));
                    continue;
                }
            };
            if let Err(e) = c.prepare(&mut w) {
                r.notes.push(format!("{tag} {e}"));
                continue;
            }
            let start = w.save()?;
            let mut baseline = None;
            let mut mid = 0;
            for mode in [Normal, Move, Knockout, Gone, Reload] {
                if mode == Gone && c.t == h && a != Pick {
                    r.notes.push(format!("{tag} no removable target"));
                    continue;
                }
                if mode != Normal && baseline.is_none() {
                    r.notes.push(format!("{tag} {mode:?} no uninterrupted baseline"));
                    continue;
                }
                w.load(&start)?;
                r.checks += 1;
                match c.test(&mut w, mode, mid, &start) {
                    Ok(None) => r.notes.push(format!("{tag} {mode:?} script moved hero")),
                    Err(e) => r.issues.push(format!("{tag} {mode:?} {e}")),
                    Ok(Some(end)) if mode == Normal => {
                        mid = (end.unlock.unwrap_or(end.finished) / 2).max(1);
                        baseline = Some(end)
                    }
                    Ok(Some(end)) if mode == Reload && baseline.as_ref().is_some_and(|b| *b != end) => {
                        r.issues.push(format!("{tag} reload {end:?} vs {baseline:?}"))
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}
pub fn run(data: &Path, missions: &[String], verbose: bool) -> Result<usize> {
    let now = Instant::now();
    let queue = Mutex::new(missions.iter());
    let results = Mutex::new(vec![]);
    let threads = std::thread::available_parallelism()?.get().min(8);
    std::thread::scope(|scope| -> Result<()> {
        for _ in 0..threads {
            let gd = GameData::new(data)?;
            let (q, out) = (&queue, &results);
            scope.spawn(move || {
                loop {
                    let Some(name) = q.lock().unwrap().next() else { break };
                    let mut r = Report::default();
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mission(&gd, name, &mut r))) {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => r.issues.push(format!("{e:#}")),
                        Err(_) => r.issues.push(format!("panic {:?}", LAST_PANIC.with(|x| x.take()))),
                    }
                    eprintln!(
                        "{name} checks={} notes={} issues={}",
                        r.checks,
                        r.notes.len(),
                        r.issues.len()
                    );
                    out.lock().unwrap().push((name, r));
                }
            });
        }
        Ok(())
    })?;
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|x| x.0);
    let (mut checks, mut notes, mut issues) = (0, 0, 0);
    let mut targetless = 0;
    for (name, r) in results {
        checks += r.checks;
        notes += r.notes.len();
        issues += r.issues.len();
        for n in r.notes {
            if n.ends_with("no removable target") {
                targetless += 1;
                if !verbose {
                    continue;
                }
            }
            println!("note {name} {n}")
        }
        for e in r.issues {
            println!("FAIL {name} {e}")
        }
    }
    println!(
        "abilities missions={} checks={checks} notes={notes} (no removable target={targetless}, details with -v) issues={issues} elapsed={:.1}s",
        missions.len(),
        now.elapsed().as_secs_f32()
    );
    Ok(issues)
}
