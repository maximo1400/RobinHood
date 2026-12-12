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
    s.ai.area_prism.insert(area, 0);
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
    for (arc, g) in [(false, GRAVITY_DIRECT), (true, GRAVITY_ARC)] {
        let f = Flight { vel: (10.0, -3.0, 40.0), arc };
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
}
