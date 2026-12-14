use super::super::tests::{hero, place_near, run, soldier};
use super::*;
use crate::gamedata::test_game_data;

/// Robin, a master archer, 200 px east of a lone-standing soldier on an empty flat map.
fn range() -> Option<(Scene, usize, usize)> {
    let gd = test_game_data()?;
    let mut s = Scene::load(&gd, "H02_Not_EC").unwrap();
    s.ai.enabled = false;
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let (h, v) = (hero(&s, "RobinHood"), soldier(&s, 0));
    s.actions.npcs.get_mut(&v).unwrap().sword = Some(14); // turns no arrow aside
    place_near(&mut s, h, v, 200.0);
    s.actions.experience.get_mut(&h).unwrap().level[1] = 100;
    Some((s, h, v))
}

/// Box of height `top` between ground x `x0..x1`, 200 px deep around `y`.
fn wall(s: &mut Scene, x0: f32, x1: f32, y: f32, top: f32) {
    let ground = vec![(x0, y - 100.0), (x1, y - 100.0), (x1, y + 100.0), (x0, y + 100.0)];
    let plane = |r| crate::ai::perception::Plane { p: 0.0, q: 0.0, r };
    s.ai.prisms.push(Prism {
        screen: ground.iter().map(|&(x, y)| (x, y - top)).collect(),
        bbox: (x0, y - 100.0, x1, y + 100.0),
        ground,
        bottom: plane(0.0),
        top: plane(top),
        zmax: top,
        flat: true,
        flags: WOAW_SIGHT | WOAW_PROJECTION,
    });
}

/// Order the shot and run until the arrow is down; the events and Robin's animations.
fn shoot(s: &mut Scene, h: usize, v: usize) -> (Vec<ActionEvent>, Vec<u16>) {
    s.order_action(h, Order::Shoot, v).unwrap();
    let (mut t, mut seen, mut evs) = (1, vec![vec![]], Vec::new());
    for _ in 0..400 {
        run(s, &mut t, 1, &[h], &mut seen);
        evs.extend(s.drain_action_events());
        if evs.iter().any(|e| matches!(e, ActionEvent::ArrowLanded { .. })) && !s.actions.heroes[&h].busy() {
            break;
        }
    }
    (evs, seen.remove(0))
}

fn landed(evs: &[ActionEvent]) -> ((f32, f32), Option<usize>) {
    evs.iter()
        .find_map(|e| match e {
            ActionEvent::ArrowLanded { pos, hit, .. } => Some((*pos, *hit)),
            _ => None,
        })
        .expect("the arrow never landed")
}

/// The `.rhm` missions, sorted.
fn missions(gd: &crate::gamedata::GameData) -> Vec<String> {
    let dir = gd.find(&["DATA", "Levels"]).expect("Levels dir");
    let names = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string());
    let mut v: Vec<String> = names.filter_map(|n| n.strip_suffix(".rhm").map(str::to_string)).collect();
    v.sort();
    v
}

#[test]
fn clear_line_is_shot_flat_and_hits() {
    let Some((mut s, h, v)) = range() else { return };
    let (evs, seen) = shoot(&mut s, h, v);
    assert!(seen.contains(&ids::BOW_SHOOT) && !seen.contains(&ids::BOW_SHOOT_ARC), "{seen:?}");
    assert_eq!(landed(&evs).1, Some(v));
}

#[test]
fn low_wall_is_shot_over_in_an_arc() {
    let Some((mut s, h, v)) = range() else { return };
    let p = s.feet_of(v);
    wall(&mut s, p.0 + 95.0, p.0 + 105.0, p.1, 45.0);
    assert!(s.shoots_arc(h, v));
    let (evs, seen) = shoot(&mut s, h, v);
    let at = seen.iter().position(|&a| a == ids::BOW_RAISE).expect("bow not raised");
    assert_eq!(seen[at + 1], ids::BOW_SHOOT_ARC, "{seen:?}");
    assert!(!seen.contains(&ids::BOW_SHOOT));
    assert_eq!(landed(&evs).1, Some(v));
}

#[test]
fn high_wall_stops_the_arrow() {
    let Some((mut s, h, v)) = range() else { return };
    let (p, hp) = (s.feet_of(v), s.health_of(v));
    wall(&mut s, p.0 + 95.0, p.0 + 105.0, p.1, 400.0);
    let (evs, _) = shoot(&mut s, h, v);
    let (at, hit) = landed(&evs);
    assert_eq!(hit, None);
    assert!((at.0 - (p.0 + 105.0)).abs() < 2.0, "{at:?} {p:?}");
    assert_eq!(s.health_of(v), hp);
}

#[test]
fn crouched_archer_stands_up_to_shoot() {
    let Some((mut s, h, v)) = range() else { return };
    s.sprites[h].motion.as_deref_mut().unwrap().crouched = true;
    let (_, seen) = shoot(&mut s, h, v);
    let pos = |a| seen.iter().position(|&x| x == a).unwrap_or_else(|| panic!("no {a}: {seen:?}"));
    assert!(pos(ids::STAND_UP) < pos(ids::BOW_DRAW) && pos(ids::BOW_DRAW) < pos(ids::BOW_SHOOT));
}

/// Foot knights and riders (swordprofile `+0x14` = 100) turn every arrow aside; full armour is
/// flown through, and whoever stands behind is hit.
#[test]
fn knights_turn_arrows_aside_and_armour_lets_them_pass() {
    let Some((mut s, h, v)) = range() else { return };
    let hp = s.health_of(v);
    s.actions.npcs.get_mut(&v).unwrap().sword = Some(16);
    for _ in 0..5 {
        let (evs, _) = shoot(&mut s, h, v);
        assert_eq!(landed(&evs), (s.feet_of(v), None));
    }
    assert_eq!(s.health_of(v), hp);
    // Each tumbles from the man to the ground by him, turning, and lies still there.
    let p = *s.actions.projectiles.last().unwrap();
    let at = p.landed.unwrap();
    let poses: Vec<_> = (at..at + 30).map(|t| tumble(&p, t).unwrap()).collect();
    assert_eq!(poses[0].0, p.from);
    assert_eq!((poses[0].1 + 14) % 16, poses[1].1);
    assert!(poses[0].0.2 > poses[29].0.2 + 10.0, "{poses:?}");
    assert!(poses[10..].iter().all(|q| *q == poses[29]) && poses[29].0 == p.to);
    let feet = s.feet_of(v);
    assert!((p.to.0 - feet.0).hypot(p.to.1 - feet.1) < 31.0);

    let behind = soldier(&s, 1);
    place_near(&mut s, behind, v, -40.0);
    s.actions.npcs.get_mut(&behind).unwrap().sword = Some(14);
    let n = s.actions.npcs.get_mut(&v).unwrap();
    (n.armoured, n.sword) = (true, Some(14));
    s.actions.projectiles.clear();
    s.launch_arrow(h, v);
    let (mut t, mut evs) = (s.actions.now, Vec::new());
    for _ in 0..60 {
        run(&mut s, &mut t, 1, &[h], &mut [vec![]]);
        evs.extend(s.drain_action_events());
    }
    assert_eq!(landed(&evs).1, Some(behind));
    assert_eq!(s.health_of(v), hp);
}

#[test]
fn range_grows_downhill_only() {
    let Some((mut s, h, v)) = range() else { return };
    let r = s.shoot_range_at(h, v);
    let area = s.sprites[h].motion.as_deref().unwrap().area.unwrap();
    // Robin on a 100 px high roof, just past the flat range from the soldier.
    place_near(&mut s, h, v, r + 10.0);
    assert!(!s.target_in_bow_range(h, v));
    let p = s.feet_of(v);
    wall(&mut s, p.0 + r - 50.0, p.0 + r + 50.0, p.1 + 100.0, 100.0);
    s.ai.area_prism.insert(area, vec![0]);
    // Same area, so both stand up there: no bonus.
    assert!(!s.target_in_bow_range(h, v));
    s.sprites[v].motion.as_deref_mut().unwrap().area = None;
    let q = s.foot3(h);
    assert_eq!(q.2, 100.0);
    // Level in ground coordinates: the roof lifts Robin's feet 100 px up the screen.
    s.sprites[h].motion.as_deref_mut().unwrap().pos.1 -= 100.0;
    let sp = &mut s.sprites[h];
    sp.pos = sp.motion.as_deref().unwrap().feet();
    assert!(s.target_in_bow_range(h, v), "no downhill bonus");
    assert!(!s.target_in_bow_range(v, h), "bonus uphill");
}

#[test]
fn moving_targets_are_led() {
    let Some((mut s, h, v)) = range() else { return };
    let still = s.arrow_path(h, v).0.vel;
    s.actions.npcs.get_mut(&v).unwrap().vel = (1.0, 2.0);
    let moving = s.arrow_path(h, v).0.vel;
    assert!((moving.0 - still.0 - 2.0).abs() < 1e-3 && (moving.1 - still.1 - 4.0).abs() < 1e-3);
}

/// The closed form equals `FUN_004b44b0`'s loop.
#[test]
fn flight_follows_the_original_steps() {
    for (gravity, g) in [(G_DIRECT, -1.602), (G_ARC, -14.418)] {
        let f = Flight::new((10.0, -3.0, 40.0), gravity);
        let (mut p, mut v) = ((5.0f32, 6.0f32, 50.0f32), f.vel);
        for n in 0..10 {
            let q = f.node((5.0, 6.0, 50.0), n);
            assert!(len(sub(p, q)) < 0.01, "{n}: {p:?} {q:?}");
            p = (p.0 + 2.0 * v.0, p.1 + 2.0 * v.1, p.2 + 2.0 * v.2);
            v.2 += g;
        }
    }
}

#[test]
fn orders_refuse_the_targets_the_original_refuses() {
    let Some((mut s, r, v)) = range() else { return };
    let w = hero(&s, "WillScarlet");
    let john = hero(&s, "LittleJohn");
    assert_eq!(s.can_order(r, Order::Shoot, v), Ok(()));
    assert_eq!(s.can_order(w, Order::Strangle, v), Ok(()));
    let set = |s: &mut Scene, f: fn(&mut Npc)| f(s.actions.npcs.get_mut(&v).unwrap());
    set(&mut s, |n| n.rider = true);
    assert_eq!(s.can_order(r, Order::Punch, v), Err("on horseback"));
    assert_eq!(s.can_order(w, Order::Strangle, v), Err("on horseback"));
    assert_eq!(s.can_order(r, Order::Shoot, v), Ok(()));
    set(&mut s, |n| (n.rider, n.armoured) = (false, true));
    for (h, o) in [(r, Order::Punch), (r, Order::Shoot), (w, Order::Strangle), (w, Order::Catapult)] {
        assert_eq!(s.can_order(h, o, v), Err("in full armour"), "{o:?}");
    }
    assert_eq!(s.can_order(r, Order::Sword, v), Ok(()));
    assert_eq!(s.can_order(john, Order::Sword, v), Err("only Robin can fight this one"));
    set(&mut s, |n| (n.armoured, n.state) = (false, NpcState::KnockedOut { until: 9999 }));
    assert_eq!(s.can_order(r, Order::Shoot, v), Err("already down"));
    let civ = s.actions.npcs.iter().find(|(_, n)| n.is_civilian && !n.down()).map(|(&i, _)| i);
    if let Some(c) = civ {
        assert_eq!(s.can_order(r, Order::Shoot, c), Err("not an enemy soldier"));
        assert_eq!(s.can_order(w, Order::Strangle, c), Err("not a soldier"));
        assert_eq!(s.can_order(w, Order::Catapult, c), Err("not an enemy soldier"));
    }
}

#[test]
fn missiles_aim_by_posture() {
    let Some((mut s, _, v)) = range() else { return };
    assert_eq!(s.throw_aim_height(v), 45.0);
    assert_eq!(s.arrow_aim(v).2, 25.0);
    s.actions.npcs.get_mut(&v).unwrap().rider = true;
    assert_eq!(s.throw_aim_height(v), 60.0);
    s.actions.npcs.get_mut(&v).unwrap().tied = true;
    assert_eq!(s.throw_aim_height(v), 5.0);
}

#[test]
fn arrow_in_flight_survives_a_save() {
    let Some((mut s, h, v)) = range() else { return };
    s.launch_arrow(h, v);
    let mut w = crate::save::codec::BinWriter::new();
    s.actions.serialize_state(&mut w);
    let bytes = w.into_bytes();
    let mut back = Actions::default();
    back.restore_state(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
    assert!(back.projectiles[0].flight.is_some());
    assert_eq!(back.projectiles[0].flight, s.actions.projectiles[0].flight);
    assert_eq!(back.projectiles[0].origin, s.actions.projectiles[0].origin);
    assert_eq!(back.projectiles[0].origin.0, s.feet_of(h));
}

/// Steps until every missile but stuck arrows is down; the events.
fn fly_out(s: &mut Scene) -> Vec<ActionEvent> {
    let (mut t, mut evs) = (s.actions.now, Vec::new());
    for _ in 0..400 {
        run(s, &mut t, 1, &[], &mut []);
        evs.extend(s.drain_action_events());
        if s.actions.projectiles.iter().all(|p| p.landed.is_some()) {
            break;
        }
    }
    evs
}

fn came_down(evs: &[ActionEvent], k: Missile) -> Option<((f32, f32), Option<usize>)> {
    evs.iter().find_map(|e| match e {
        ActionEvent::MissileLanded { kind, pos, hit, .. } if *kind == k => Some((*pos, *hit)),
        _ => None,
    })
}

fn zone(s: &mut Scene, material: u8, p: (f32, f32), r: f32) {
    s.ai.materials.push(material, vec![(p.0 - r, p.1 - r), (p.0 + r, p.1 - r), (p.0 + r, p.1 + r), (p.0 - r, p.1 + r)]);
}

fn give(s: &mut Scene, h: usize, o: Order) {
    assert!((0..3).any(|k| s.slot_order(h, k) == Some(o)), "{} has no {o:?}", s.sprites[h].label);
}

/// A wall stops every throw; without it the stone and the apple hit (`FUN_004b44b0`).
#[test]
fn walls_stop_throws() {
    let Some((mut s, h, v)) = range() else { return };
    let p = s.feet_of(v);
    for k in [Missile::Apple, Missile::Stone] {
        s.launch_missile(h, k, v, p);
        assert_eq!(came_down(&fly_out(&mut s), k).expect("no hit").1, Some(v), "{k:?}");
    }
    wall(&mut s, p.0 + 95.0, p.0 + 105.0, p.1, 400.0);
    let hp = s.health_of(v);
    for k in [Missile::Stone, Missile::Apple, Missile::Purse, Missile::Net, Missile::Nest] {
        let to = if matches!(k, Missile::Stone | Missile::Apple) { v } else { usize::MAX };
        s.launch_missile(h, k, to, p);
        let start = s.actions.now;
        let (at, hit) = came_down(&fly_out(&mut s), k).unwrap_or_else(|| panic!("{k:?} never landed"));
        assert_eq!(hit, None, "{k:?}");
        assert!(at.0 >= p.0 + 104.0, "{k:?} at {at:?}, wall at {}", p.0 + 105.0);
        // Nets and nests bounce off and fall to the ground (`FUN_004f3510`).
        if matches!(k, Missile::Net | Missile::Nest) {
            assert!(s.actions.now > start + 8 && (at.1 - p.1).abs() < 40.0, "{k:?} at {at:?}");
        }
    }
    assert_eq!(s.health_of(v), hp);
    assert!(s.actions.npcs[&v].netted.is_none());
    for c in &s.actions.items.coins {
        assert!(c.pos.0 >= p.0 + 60.0, "a coin flew through the wall: {:?}", c.pos);
    }
}

/// Water (material 5) swallows missiles with a splash, and a purse is not thrown there
/// (`FUN_004b8860(…, 1)`, `FUN_004dd410`).
#[test]
fn water_swallows_missiles() {
    let Some((mut s, h, v)) = range() else { return };
    give(&mut s, h, Order::ThrowPurse);
    let p = s.feet_of(v);
    let at = (p.0 + 80.0, p.1);
    assert_eq!(s.can_throw_at(h, Order::ThrowPurse, at), Ok(()));
    zone(&mut s, 5, at, 60.0);
    assert!(s.can_throw_at(h, Order::ThrowPurse, at).is_err());
    for k in [Missile::Purse, Missile::Net, Missile::Nest] {
        s.launch_missile(h, k, usize::MAX, at);
        let evs = fly_out(&mut s);
        assert!(evs.iter().any(|e| matches!(e, ActionEvent::Splash { .. })), "{k:?}: {evs:?}");
        assert!(came_down(&evs, k).is_none(), "{k:?}");
    }
    assert!(s.actions.items.coins.is_empty() && s.actions.items.nets.is_empty() && s.actions.items.wasps.is_empty());
}

/// An arrow that misses over water is gone, and a void (material 8) takes missiles without a splash.
#[test]
fn arrows_sink_and_voids_are_silent() {
    let Some((mut s, h, v)) = range() else { return };
    let p = s.feet_of(v);
    let path = |s: &Scene| s.missile_path(Missile::Stone, (p.0 + 150.0, p.1, 25.0), (p.0 + 100.0, p.1, 0.0), (0.0, 0.0));
    for (m, splash) in [(5, true), (8, false)] {
        s.ai.materials = Default::default();
        zone(&mut s, m, (p.0 + 100.0, p.1), 60.0);
        for k in [Missile::Arrow, Missile::Stone] {
            let f = path(&s);
            s.launch_flight(h, k, usize::MAX, f);
            let evs = fly_out(&mut s);
            assert_eq!(evs.iter().any(|e| matches!(e, ActionEvent::Splash { .. })), splash, "{k:?} {m}: {evs:?}");
            assert!(s.actions.projectiles.is_empty(), "{k:?} is left");
        }
    }
}

/// The purse is refused out of range and where its flight ends against a wall (an obstacle without a
/// walk area); the net is thrown at the wall all the same.
#[test]
fn purse_refusals() {
    let Some((mut s, h, v)) = range() else { return };
    let p = s.feet_of(v);
    let at = (p.0 + 120.0, p.1);
    assert_eq!(s.can_throw_at(h, Order::ThrowPurse, at), Ok(()));
    assert_eq!(s.can_throw_at(h, Order::ThrowPurse, (1.0, 1.0)), Err("out of range"));
    wall(&mut s, p.0 + 155.0, p.0 + 165.0, p.1, 400.0);
    assert_eq!(s.can_throw_at(h, Order::ThrowPurse, at), Err("it would be lost"));
    let net = hero(&s, "Stuteley");
    place_near(&mut s, net, v, 200.0);
    assert_eq!(s.can_throw_at(net, Order::ThrowNet, at), Ok(()));
}

/// Neither bow nor throws on a ladder or a climbing wall (stairs are fine), nor in a building.
#[test]
fn no_missiles_from_ladders_and_buildings() {
    let Some((mut s, h, v)) = range() else { return };
    let at = s.feet_of(v);
    let at = (at.0 + 120.0, at.1);
    let shaft = |s: &mut Scene, kind| {
        s.sprites[h].motion.as_deref_mut().unwrap().climb.shaft = Some(crate::climb::Shaft { kind, up_dir: 0 });
    };
    for kind in [2, 3] {
        shaft(&mut s, kind);
        assert_eq!(s.can_throw_at(h, Order::ThrowPurse, at), Err("on a ladder"));
        assert_eq!(s.can_order(h, Order::Shoot, v), Err("on a ladder"));
    }
    shaft(&mut s, 1);
    assert_eq!(s.can_throw_at(h, Order::ThrowPurse, at), Ok(()));
    assert_eq!(s.can_order(h, Order::Shoot, v), Ok(()));
    s.sprites[h].motion.as_deref_mut().unwrap().climb.inside = true;
    assert_eq!(s.can_throw_at(h, Order::ThrowPurse, at), Err("inside a building"));
    assert_eq!(s.can_order(h, Order::Shoot, v), Err("inside a building"));
}

/// A wasp looks 7 ticks ahead: ten blocked headings in a row kill it (`FUN_004bc660`), so nobody is
/// stung through a wall.
#[test]
fn wasps_do_not_cross_walls() {
    let Some((mut s, h, v)) = range() else { return };
    let p = s.feet_of(v);
    for walled in [false, true] {
        if walled {
            wall(&mut s, p.0 + 60.0, p.0 + 70.0, p.1, 400.0);
        }
        s.launch_missile(h, Missile::Nest, usize::MAX, (p.0 + 120.0, p.1));
        let mut t = s.actions.now;
        for _ in 0..200 {
            run(&mut s, &mut t, 1, &[], &mut []);
            if !s.actions.items.wasps.is_empty() {
                break;
            }
        }
        assert!(!s.actions.items.wasps.is_empty(), "no wasps");
        for w in &mut s.actions.items.wasps {
            (w.pos, w.target, w.landed, w.retarget_at) = ((p.0 + 85.0, p.1, 45.0), Some(v), None, 0);
            w.nest = (p.0 + 85.0, p.1, 45.0);
        }
        s.actions.npcs.get_mut(&v).unwrap().apple_until = u64::MAX; // kept from farther away
        run(&mut s, &mut t, 1, &[], &mut []);
        assert_eq!(s.actions.items.wasps.is_empty(), walled);
        s.actions.items.wasps.clear();
    }
}

/// A bouncing missile and a splash survive a save.
#[test]
fn bounced_net_survives_a_save() {
    let Some((mut s, h, v)) = range() else { return };
    let p = s.feet_of(v);
    wall(&mut s, p.0 + 95.0, p.0 + 105.0, p.1, 400.0);
    s.launch_missile(h, Missile::Net, usize::MAX, p);
    let mut t = s.actions.now;
    while s.actions.projectiles[0].flight.unwrap().steps == 0 {
        run(&mut s, &mut t, 1, &[], &mut []);
        assert!(!s.actions.projectiles.is_empty(), "it never bounced");
    }
    s.actions.push(ActionEvent::Splash { tick: 3, pos: (1.0, 2.0) });
    let mut w = crate::save::codec::BinWriter::new();
    s.actions.serialize_state(&mut w);
    let bytes = w.into_bytes();
    let mut back = Actions::default();
    back.restore_state(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
    assert_eq!(back.projectiles[0].flight, s.actions.projectiles[0].flight);
    assert!(back.events.iter().any(|e| matches!(e, ActionEvent::Splash { tick: 3, .. })));
}

/// Put hero `h` on walk area `area` at `p`.
fn put(s: &mut Scene, h: usize, p: (f32, f32), area: usize) {
    let layer = s.nav.as_ref().unwrap().areas[area].layer;
    let sp = &mut s.sprites[h];
    let a = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    (m.pos, m.area, m.layer) = (p, Some(area), layer);
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
}

/// Whether `h`'s arrow from where he stands meets `BOOM` target sprite `t`.
fn arrow_meets(s: &mut Scene, h: usize, t: usize) -> bool {
    s.sprites[h].anim = if s.shoots_arc(h, t) { ids::BOW_SHOOT_ARC } else { ids::BOW_SHOOT };
    let (from, to) = (s.sprites[h].pos, s.sprites[t].pos);
    s.sprites[h].group = 0;
    let dir = dir_from_vector((to.0 - from.0) as f32, (to.1 - from.1) as f32);
    s.play(h, s.sprites[h].anim, dir, false);
    let (f, from, end, ticks) = s.arrow_path(h, t);
    let aim = s.target_aim(t);
    (1..=ticks).any(|k| Scene::on_line(f.at(from, end, ticks, k - 1), f.at(from, end, ticks, k), aim).is_some())
}

/// Every shipped `BOOM` target with the arrow flag can be hit from a spot in range the hero can walk
/// to from his start.
#[test]
fn shipped_arrow_targets_can_be_hit() {
    let Some(gd) = test_game_data() else { return };
    let (mut tested, mut bad) = (0, Vec::new());
    for m in missions(&gd) {
        let Ok(mut s) = Scene::load(&gd, &m) else { continue };
        let mask = crate::world::TARGET_FLAG_ARROW;
        let targets: Vec<(usize, usize)> =
            s.world.targets.targets.iter().enumerate().filter(|(_, t)| t.flags & mask != 0).filter_map(|(k, t)| Some((k, t.sprite?))).collect();
        let archer = s.heroes().into_iter().find(|&h| {
            AnimTable::new(s.sprites[h].object()).has(ids::BOW_SHOOT) && s.actions.heroes.get(&h).is_some_and(|x| x.stats.as_ref().is_some_and(|x| x.has_item(ITEM_BOW)))
        });
        let Some(h) = archer else {
            if !targets.is_empty() {
                println!("{m}: {} targets, no archer in the start band", targets.len());
            }
            continue;
        };
        let nav = s.nav.clone().unwrap();
        let start = s.sprites[h].motion.as_deref().map(|m| (m.area, m.pos)).unwrap();
        for (k, t) in targets {
            tested += 1;
            let c = (s.sprites[t].pos.0 as f32, s.sprites[t].pos.1 as f32);
            let (mut hits, mut tries) = (0, 0);
            'grid: for ring in 1..24 {
                for d in 0..16u8 {
                    let o = items::dir_offset(d, ring as f32 * 40.0);
                    let p = (c.0 + o.0, c.1 + o.1);
                    let Some(area) = nav.locate(p, None).filter(|&a| nav.areas[a].lift == 0 && nav.areas[a].building.is_none()) else { continue };
                    put(&mut s, h, p, area);
                    if !s.target_in_bow_range(h, t) {
                        continue;
                    }
                    tries += 1;
                    if arrow_meets(&mut s, h, t) {
                        let way = start.0.is_none_or(|a| nav.find_path_caps(a, start.1, area, p, crate::nav::Caps::ALL).is_some());
                        if way {
                            hits += 1;
                            break 'grid;
                        }
                    }
                }
            }
            if hits == 0 {
                bad.push(format!("{m} T{k} ({tries} spots in range)"));
            }
        }
    }
    println!("{tested} targets");
    assert!(bad.is_empty(), "{bad:#?}");
    assert!(tested > 20, "{tested}");
}

/// H07's man in the pillory (flags 0x44) is hit by apples, not by stones (`FUN_004b8000`).
#[test]
fn apples_hit_flagged_targets() {
    use crate::world::TARGET_FLAG_APPLE;
    let Some(gd) = test_game_data() else { return };
    let m = missions(&gd).into_iter().find(|m| m.starts_with("H07")).expect("H07");
    let mut s = Scene::load(&gd, &m).unwrap();
    s.ai.enabled = false;
    let k = s.world.targets.targets.iter().position(|t| t.flags & TARGET_FLAG_APPLE != 0).expect("a target for apples");
    let t = s.world.targets.targets[k].sprite.unwrap();
    s.world.targets.targets[k].active = true;
    s.sprites[t].hidden = false;
    let h = s.heroes()[0];
    // The man himself stands on the same spot and is tested first (`FUN_004b7b30` before `FUN_004b8000`).
    let man = s.actions.npcs.keys().copied().find(|&n| s.sprites[n].pos == s.sprites[t].pos).expect("the man");
    s.sprites[man].hidden = true;
    let aim = s.target_aim(t);
    let from = (0..16u8)
        .map(|d| items::dir_offset(d, 60.0))
        .map(|o| (aim.0 + o.0, aim.1 + o.1, aim.2 + 5.0))
        .find(|&f| !s.line_blocked(f, aim))
        .expect("a free line to it");
    for (kind, met) in [(Missile::Stone, false), (Missile::Apple, true)] {
        let path = s.missile_path(kind, from, aim, (0.0, 0.0));
        s.launch_flight(h, kind, t, path);
        let (_, hit) = came_down(&fly_out(&mut s), kind).unwrap();
        assert_eq!(hit, met.then_some(t), "{kind:?}");
    }
}

/// A purse whose trajectory slams into the vertical side of an obstacle with `WOAW_HAS_AREA` (e.g. a
/// castle wall with a walkway on top) must be refused; and coins scattered from a purse landing on the
/// ground underneath an elevated walk area must stay on the ground rather than flying up onto the overhang.
#[test]
fn purse_refuses_side_of_walkable_wall_and_coins_stay_on_ground_under_overhang() {
    let Some((mut s, h, v)) = range() else { return };
    let p = s.feet_of(v);
    let at = (p.0 + 120.0, p.1);
    assert_eq!(s.can_throw_at(h, Order::ThrowPurse, at), Ok(()));
    // Wall with WOAW_HAS_AREA (walkway on top) just in front of `at`: the purse hits the
    // vertical side over walkable ground (`patched == true` so `end.obstacle == Some(k)`).
    let mid = (p.0 + 125.0, p.1);
    wall(&mut s, mid.0 - 5.0, mid.0 + 5.0, mid.1, 400.0);
    s.ai.prisms[0].flags |= WOAW_HAS_AREA;
    // Match `level.obstacles.len()` so `obstacles()` reports `Some(0)` like a real level.
    s.level.obstacles.truncate(1);
    let (f, from, ..) = s.throw_path(h, Missile::Purse, usize::MAX, at);
    let end = s.flight_end(&f, from);
    assert!(end.obstacle == Some(0) && matches!(end.face, Face::Side(..)), "expected side hit: {end:?}");
    let screen = (end.at.0, end.at.1 - end.at.2);
    assert!(!s.nav.as_ref().unwrap().areas_at(screen).is_empty(), "side hit projects onto a walk area: {screen:?}");
    assert_eq!(
        s.can_throw_at(h, Order::ThrowPurse, at),
        Err("it would be lost"),
        "purse hitting side of a walkable wall must be refused"
    );

    // Coins under an overhang: add a layer-1 walk area directly over `at` mapped to a z=100 prism.
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let spot = (p.0 + 120.0, p.1);
    wall(&mut s, spot.0 - 80.0, spot.0 + 80.0, spot.1 + 100.0, 100.0);
    s.ai.prisms[0].flags = WOAW_HAS_AREA;
    let upper_area = {
        let nav = s.nav.as_mut().unwrap();
        let base = nav.locate(spot, Some(0)).expect("ground walk area at spot");
        let mut upper = nav.areas[base].clone();
        upper.layer = 1;
        let idx = nav.areas.len();
        nav.areas.push(upper);
        idx
    };
    s.ai.area_prism.insert(upper_area, vec![0]);
    // Land a purse on the ground (`z = 0`) right under the overhang.
    let purse = Projectile {
        kind: Missile::Purse,
        sprite: usize::MAX,
        shooter: h,
        target: usize::MAX,
        from: (spot.0, spot.1, 10.0),
        to: (spot.0, spot.1, 0.0),
        start: s.actions.now,
        ticks: 1,
        peak: 0.0,
        flight: None,
        landed: None,
        beggar_ignored: false,
            origin: (spot, 0),
    };
    s.purse_landed(&purse, (spot.0, spot.1, 0.0));
    fly_out(&mut s);
    assert_eq!(s.actions.items.coins.len(), 5, "all 5 coins landed");
    for c in &s.actions.items.coins {
        assert!(
            (c.pos.1 - spot.1).abs() < 60.0,
            "coin flew up onto the overhang instead of staying on the ground: coin={:?} spot={:?}",
            c.pos,
            spot
        );
    }
}

#[test]
fn ground_throw_does_not_extend_a_distant_platform_across_the_street() {
    let Some((mut s, h, _)) = range() else { return };
    let area = s.nav.as_ref().unwrap().areas.iter().position(|a| a.layer == 0).unwrap();
    s.sprites[h].motion.as_mut().unwrap().area = Some(area);
    let p = s.feet_of(h);
    wall(&mut s, p.0 + 500.0, p.0 + 600.0, p.1, 40.0);
    s.ai.area_prism.insert(area, vec![0]);
    assert_eq!(s.foot3(h), (p.0, p.1, 0.0));
    assert_eq!(s.flight_ground((p.0 + 90.0, p.1), Some(area)).2, 0.0);
    assert_eq!(s.flight_ground((p.0 + 550.0, p.1), Some(area)).2, 40.0);
}

/// Playtest B7 **[eng, user choice]**: a teammate near the shooter lets the arrow pass; one far down
/// the line is hit as in `FUN_004b7b30`.
#[test]
fn teammate_beside_the_shooter_lets_the_arrow_pass() {
    for (d, passes) in [(50.0, true), (170.0, false)] {
        let Some((mut s, h, v)) = range() else { return };
        place_near(&mut s, h, v, 220.0);
        let mate = s.heroes().into_iter().find(|&o| o != h).expect("second hero");
        place_near(&mut s, mate, v, 220.0 - d);
        let (pos, _) = landed(&shoot(&mut s, h, v).0);
        // Will may turn the arrow aside with his sword; it stops at him either way.
        assert_eq!(pos, s.feet_of(if passes { v } else { mate }), "{d} px ahead");
    }
}
