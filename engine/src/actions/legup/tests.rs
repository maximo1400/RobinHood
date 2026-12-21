//! Leg-up tests on real mission data (skipped without the game files).

use super::*;
use crate::gamedata::test_game_data;
use crate::nav::{Caps, Link, LinkKind};
use crate::scene::Scene;

use super::super::tests::{MISSION, hero_named, watch_until as run};

fn caps(s: &Scene, h: usize) -> Caps {
    Caps::from_skills(&s.actions.heroes[&h].stats.as_ref().unwrap().skills)
}

fn legup_ledge(s: &Scene) -> Option<(Link, usize)> {
    let nav = s.nav.as_ref()?;
    nav.links.iter().find_map(|l| {
        let side = (0..2).find(|&k| matches!(l.kind, LinkKind::Jump { .. }) && l.legup[k])?;
        // The raw map allows a detour via the wall. StartUp locks that route.
        Some((l.clone(), side))
    })
}

fn put(s: &mut Scene, h: usize, area: usize, p: (f32, f32)) {
    let layer = s.nav.as_ref().unwrap().areas[area].layer;
    let sp = &mut s.sprites[h];
    let m = sp.motion.as_deref_mut().unwrap();
    m.path.clear();
    m.next = 0;
    (m.pos, m.area, m.layer) = (p, Some(area), layer);
    let a = sp.rhs.objects[sp.object].anchor;
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    sp.sort_y = sp.pos.1;
}


struct Setup {
    s: Scene,
    john: usize,
    robin: usize,
    ledge: Link,
    side: usize,
    t: u64,
}

fn setup() -> Option<Setup> {
    setup_in(MISSION)
}

fn setup_in(mission: &str) -> Option<Setup> {
    let gd = test_game_data()?;
    let mut s = Scene::load(&gd, mission).ok()?;
    s.ai.enabled = false;
    let john = hero_named(&s, "LittleJohn").expect("Little John in the team");
    let robin = hero_named(&s, "RobinHood").expect("Robin in the team");
    let (ledge, side) = legup_ledge(&s).expect("a ledge that needs a leg-up");
    let lo = if side == 0 { ledge.a } else { ledge.b };
    let nav = s.nav.as_ref().unwrap();
    let foot = nav.areas[lo.area].nearest_free(lo.pos, nav.half, 16).unwrap();
    let away = nav.areas[lo.area].nearest_free((foot.0, foot.1 + 60.0), nav.half, 24).unwrap();
    put(&mut s, john, lo.area, foot);
    put(&mut s, robin, lo.area, away);
    let mut t = 0;
    s.order_action(john, Order::LegUp, john).expect("Little John takes the stance");
    let seq = run(&mut s, &mut t, 40, &[john], |s| matches!(s.legup_of(john), Some(LegUp::Base { phase: BasePhase::Ready, .. })));
    assert_eq!(&seq[0][..2], &[anims::STANCE_UP, anims::STANCE_IDLE], "stance anims {seq:?}");
    Some(Setup { s, john, robin, ledge, side, t })
}

fn mount(x: &mut Setup) {
    let (john, robin) = (x.john, x.robin);
    assert_eq!(x.s.legup_rider_for(&[robin], john), Some(robin));
    assert_eq!(x.s.legup_rider_for(&[john], john), None);
    x.s.order_legup_mount(robin, john).unwrap();
    let seq = run(&mut x.s, &mut x.t, 400, &[robin, john], |s| s.on_legup_hands(robin));
    assert!(x.s.on_legup_hands(robin), "Robin on the hands: {seq:?}");
    assert!(seq[0].ends_with(&[anims::RIDER_MOUNT, anims::RIDER_ON_HANDS]), "rider anims {:?}", seq[0]);
    assert!(seq[1].ends_with(&[anims::BASE_MOUNT, anims::BASE_HOLD]), "base anims {:?}", seq[1]);
    assert_eq!(x.s.feet_of(robin), x.s.feet_of(john));
    assert!(x.s.sprites[robin].sort_y > x.s.sprites[john].sort_y);
}

#[test]
fn legup_ledge_is_closed_without_little_john() {
    let Some(s) = Scene::test_load(MISSION) else { return };
    let robin = hero_named(&s, "RobinHood").unwrap();
    let (l, side) = legup_ledge(&s).expect("nottingham has a ledge that needs a leg-up");
    let (lo, hi) = if side == 0 { (l.a, l.b) } else { (l.b, l.a) };
    let nav = s.nav.as_ref().unwrap();
    assert!(!l.start_ok[side] && l.start_ok[1 - side], "only the jump up is closed: {:?}", l.start_ok);
    let up = l.heights.1 as i32 - l.heights.0 as i32;
    assert!(if side == 0 { up } else { -up } > 100, "a big jump up: {:?}", l.heights);
    let path = |boost| nav.find_path_caps(lo.area, lo.pos, hi.area, hi.pos, caps(&s, robin).with_legup(boost)).unwrap();
    assert!(path(false).iter().filter_map(|p| p.link).all(|li| !nav.links[li].legup[side]));
    assert_eq!(path(true).iter().filter_map(|p| p.link).count(), 1);
    assert!(nav.find_path_caps(hi.area, hi.pos, lo.area, lo.pos, caps(&s, robin)).is_some());
    // Guards never jump.
    assert!(nav.find_path_caps(lo.area, lo.pos, hi.area, hi.pos, Caps::NPC.with_legup(true)).is_none());
}

#[test]
fn robin_jumps_up_the_ledge_from_little_johns_hands() {
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    let hi = if x.side == 0 { x.ledge.b } else { x.ledge.a };
    let nav = x.s.nav.as_ref().unwrap();
    let goal = nav.areas[hi.area].nearest_free(hi.pos, nav.half, 24).unwrap();
    assert_eq!(x.s.order_move_into(&[robin], hi.area, goal, false), 1);
    let seq = run(&mut x.s, &mut x.t, 400, &[robin, john], |s| {
        s.sprites[robin].motion.as_deref().is_some_and(|m| !m.is_moving()) && s.legup_of(john).is_none()
    });
    let m = x.s.sprites[robin].motion.as_deref().unwrap();
    assert_eq!(m.area, Some(hi.area), "Robin on the ledge: {seq:?}");
    let ix = |a: u16| seq[0].iter().position(|&x| x == a);
    let (l, f, p) = (ix(anims::RIDER_LAUNCH), ix(26), ix(27));
    assert!(l.is_some() && l < f && f < p, "rider anims {:?}", seq[0]);
    assert!(!seq[0].contains(&25), "no ground take-off: {:?}", seq[0]);
    assert!(seq[1].contains(&anims::BASE_RECOVER), "Little John recovers with 249: {:?}", seq[1]);
    assert!(x.s.legup_of(robin).is_none() && x.s.legup_of(john).is_none());
    assert!(!x.s.sprites[robin].motion.as_deref().unwrap().climb.from_hands);
}

#[test]
fn robin_hops_onto_the_forest_ledge_from_the_hands() {
    let Some(mut x) = setup_in("Tac02_FoB_EC") else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    let hi = if x.side == 0 { x.ledge.b } else { x.ledge.a };
    let nav = x.s.nav.as_ref().unwrap();
    let goal = nav.areas[hi.area].nearest_free(hi.pos, nav.half, 24).unwrap();
    assert_eq!(x.s.order_move_into(&[robin], hi.area, goal, false), 1);
    let seq = run(&mut x.s, &mut x.t, 400, &[robin, john], |s| {
        s.sprites[robin].motion.as_deref().is_some_and(|m| !m.is_moving()) && s.legup_of(john).is_none()
    });
    assert_eq!(x.s.sprites[robin].motion.as_deref().unwrap().area, Some(hi.area), "{seq:?}");
    let ix = |a: u16| seq[0].iter().position(|&x| x == a);
    let (l, f, p) = (ix(anims::RIDER_HOP), ix(32), ix(33));
    assert!(l.is_some() && l < f && f < p, "rider anims {:?}", seq[0]);
    assert!(!seq[0].contains(&anims::RIDER_LAUNCH) && !seq[0].contains(&31), "{:?}", seq[0]);
}

#[test]
fn walking_away_from_the_hands_gets_off_first() {
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    let lo = if x.side == 0 { x.ledge.a } else { x.ledge.b };
    let jp = x.s.feet_of(john);
    let nav = x.s.nav.as_ref().unwrap();
    let goal = nav.areas[lo.area].nearest_free((jp.0 + 30.0, jp.1 + 120.0), nav.half, 32).unwrap();
    assert_eq!(x.s.order_move_into(&[robin], lo.area, goal, false), 1);
    let seq = run(&mut x.s, &mut x.t, 400, &[robin, john], |s| {
        s.legup_of(robin).is_none() && s.sprites[robin].motion.as_deref().is_some_and(|m| !m.is_moving())
    });
    assert!(seq[0].contains(&anims::RIDER_GET_OFF), "129 first: {:?}", seq[0]);
    assert!(seq[1].contains(&anims::BASE_GET_OFF), "Little John drives 200: {:?}", seq[1]);
    assert!(!seq[0].contains(&anims::RIDER_LAUNCH));
    let rp = x.s.feet_of(robin);
    assert!((rp.0 - goal.0).hypot(rp.1 - goal.1) < 8.0, "walked on to {goal:?}, at {rp:?}");
    assert!(matches!(x.s.legup_of(john), Some(LegUp::Base { phase: BasePhase::Ready, rider: None, .. })));
}

#[test]
fn second_click_drops_the_stance_and_the_rider() {
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    x.s.order_action(john, Order::LegUp, john).unwrap();
    let seq = run(&mut x.s, &mut x.t, 200, &[robin, john], |s| s.legup_of(john).is_none() && s.legup_of(robin).is_none());
    assert!(seq[0].contains(&anims::RIDER_GET_OFF), "{:?}", seq[0]);
    assert!(seq[1].ends_with(&[anims::BASE_GET_OFF, anims::STANCE_DOWN, *seq[1].last().unwrap()]) || seq[1].contains(&anims::STANCE_DOWN), "{:?}", seq[1]);
    assert!(x.s.legup_of(john).is_none() && x.s.legup_of(robin).is_none());
    // FUN_004f5e50 [bin]
    let (rp, jp) = (x.s.feet_of(robin), x.s.feet_of(john));
    let d = (rp.0 - jp.0).hypot(rp.1 - jp.1);
    assert!(d <= 26.0, "Robin stepped off near Little John: {rp:?} vs {jp:?} (d={d})");
    assert!(x.s.sprites[robin].motion.as_deref().is_some_and(|m| !m.is_moving()));
}

/// FUN_004f5e50
#[test]
fn get_off_push_clears_the_box_of_walls() {
    use super::get_off_spot;
    assert_eq!(get_off_spot(&[((100.0, 0.0), (100.0, 50.0))], (-6.0, -4.0), (6.0, 4.0), (0.0, 0.0)), Some((0.0, 0.0)));
    let wall = [((3.0, -50.0), (3.0, 50.0))];
    let c = get_off_spot(&wall, (-6.0, -4.0), (6.0, 4.0), (-10.0, 0.0)).unwrap();
    assert!((c.0 - (2.0 - 6.0)).abs() < 1e-4 && c.1.abs() < 1e-4, "{c:?}");
    let c = get_off_spot(&wall, (-6.0, -4.0), (6.0, 4.0), (10.0, 0.0)).unwrap();
    assert!((c.0 - (4.0 + 6.0)).abs() < 1e-4, "{c:?}");
    let walls = [((3.0, -50.0), (3.0, 50.0)), ((-50.0, 2.0), (50.0, 2.0))];
    let c = get_off_spot(&walls, (-6.0, -4.0), (6.0, 4.0), (-10.0, -10.0)).unwrap();
    assert!(c.0 + 6.0 < 3.0 && c.1 + 4.0 < 2.0, "{c:?}");
    // A closed box narrower than the footprint never clears: 50 passes, then `None`.
    let cell = [((-2.0, -2.0), (2.0, -2.0)), ((2.0, -2.0), (2.0, 2.0)), ((2.0, 2.0), (-2.0, 2.0)), ((-2.0, 2.0), (-2.0, -2.0))];
    assert_eq!(get_off_spot(&cell, (-6.0, -4.0), (6.0, 4.0), (0.0, 0.0)), None);
    // A wall collinear with `pos` or of zero length cannot push: it no longer stalls the search.
    let degenerate = [((0.0, -50.0), (0.0, 50.0)), ((1.0, 1.0), (1.0, 1.0)), ((3.0, -50.0), (3.0, 50.0))];
    let c = get_off_spot(&degenerate, (-6.0, -4.0), (6.0, 4.0), (0.0, 0.0)).unwrap();
    assert!(c.0 + 6.0 < 3.0, "{c:?}");
}

#[test]
fn get_off_walls_skip_shared_area_seams() {
    use super::solid_walls;
    let left = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
    let right = [(10.0, 2.0), (20.0, 2.0), (20.0, 8.0), (10.0, 8.0)];
    let mut edges = Vec::new();
    for (ai, poly) in [(0usize, &left[..]), (1, &right[..])] {
        for i in 0..poly.len() {
            edges.push((ai, (poly[i], poly[(i + 1) % poly.len()])));
        }
    }
    let walls = solid_walls(&edges);
    assert!(!walls.contains(&((10.0, 8.0), (10.0, 2.0))));
    assert!(walls.contains(&((0.0, 0.0), (10.0, 0.0))));
    assert!(walls.contains(&((20.0, 2.0), (20.0, 8.0))));
}

#[test]
fn knocked_out_little_john_drops_the_rider() {
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    x.s.actions.heroes.get_mut(&john).unwrap().state = Some(NpcState::KnockedOut { until: u64::MAX });
    x.t += 1;
    x.s.step(x.t);
    assert!(x.s.legup_of(john).is_none() && x.s.legup_of(robin).is_none());
}

#[test]
fn legup_state_survives_a_save() {
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    for h in [x.john, x.robin] {
        let c = &x.s.sprites[h].motion.as_deref().unwrap().climb;
        let mut w = crate::save::codec::BinWriter::new();
        c.serialize_state(&mut w);
        let bytes = w.into_bytes();
        let mut r = crate::save::codec::BinReader::new(&bytes);
        let back = crate::climb::ClimbState::restore_state(&mut r).unwrap();
        assert_eq!(&back, c);
        assert!(back.legup.is_some());
    }
}

#[test]
fn only_jumpers_climb_onto_the_hands() {
    let Some(x) = setup() else { return };
    let tuck = hero_named(&x.s, "Friar Tuck").or_else(|| hero_named(&x.s, "FriarTuck"));
    if let Some(tuck) = tuck {
        assert_eq!(x.s.legup_rider_for(&[tuck], x.john), None);
    }
    assert_eq!(x.s.legup_rider_for(&[x.robin], x.robin), None);
}

#[test]
fn shield_bearer_climbs_onto_the_hands() {
    for offset in [60.0, 4.0] {
        let Some(mut x) = setup() else { return };
        let john = x.john;
        let will = hero_named(&x.s, "WillScarlet").expect("Will in H02");
        let (area, foot) = {
            let m = x.s.sprites[john].motion.as_deref().unwrap();
            (m.area.unwrap(), m.pos)
        };
        let nav = x.s.nav.as_ref().unwrap();
        let spot = nav.areas[area].nearest_free((foot.0 + offset, foot.1), nav.half, 24).unwrap();
        put(&mut x.s, will, area, spot);
        x.s.order_shield(will, Some((foot.0 + 300.0, foot.1)), None).unwrap();
        run(&mut x.s, &mut x.t, 40, &[will], |s| s.shield_raised(will) && s.sprites[will].anim == crate::actions::shield::SHIELD_HOLD);
        assert!(x.s.shield_raised(will));
        assert_eq!(x.s.legup_rider_for(&[will], john), Some(will));
        x.s.order_legup_mount(will, john).unwrap();
        let seq = run(&mut x.s, &mut x.t, 400, &[will, john], |s| s.on_legup_hands(will));
        assert!(x.s.on_legup_hands(will), "Will on the hands (offset {offset}): {seq:?}");
        assert!(!x.s.shield_raised(will));
        assert!(seq[0].contains(&crate::actions::shield::SHIELD_LOWER), "{seq:?}");
        assert!(seq[0].ends_with(&[anims::RIDER_MOUNT, anims::RIDER_ON_HANDS]), "rider anims {:?}", seq[0]);
        run(&mut x.s, &mut x.t, 30, &[will], |_| false);
        assert!(x.s.on_legup_hands(will));
    }
}

/// FUN_0049ff70 [bin]
#[test]
fn low_ceiling_refuses_the_mount() {
    use crate::ai::perception::{Plane, Prism};
    let Some(mut x) = setup() else { return };
    let (john, robin) = (x.john, x.robin);
    assert!(x.s.legup_headroom(john));
    let p = x.s.ai.point3(&x.s, john);
    let ground = vec![(p[0] - 20.0, p[1] - 20.0), (p[0] + 20.0, p[1] - 20.0), (p[0] + 20.0, p[1] + 20.0), (p[0] - 20.0, p[1] + 20.0)];
    let ceiling = Prism {
        screen: ground.iter().map(|&(x, y)| (x, y - p[2] - 200.0)).collect(),
        screen_bbox: (p[0] - 20.0, p[1] - 20.0 - p[2] - 200.0, p[0] + 20.0, p[1] + 20.0 - p[2] - 200.0),
        ground,
        bottom: Plane { p: 0.0, q: 0.0, r: p[2] + 70.0 },
        top: Plane { p: 0.0, q: 0.0, r: p[2] + 200.0 },
        bbox: (p[0] - 20.0, p[1] - 20.0, p[0] + 20.0, p[1] + 20.0),
        zmax: p[2] + 200.0,
        flat: false,
        flags: crate::formats::level::WOAW_PROJECTION | crate::formats::level::WOAW_SIGHT,
    };
    let low = Prism { bottom: Plane { p: 0.0, q: 0.0, r: p[2] + 40.0 }, ..ceiling.clone() };
    assert!(!low.blocks_vertical(p[0], p[1], p[2] + 90.0, p[2] + 50.0));
    assert!(ceiling.blocks_vertical(p[0], p[1], p[2] + 90.0, p[2] + 50.0));
    assert!(!ceiling.blocks_vertical(p[0] + 30.0, p[1], p[2] + 90.0, p[2] + 50.0));
    x.s.ai.prisms.push(ceiling);
    assert!(!x.s.legup_headroom(john));
    x.s.order_legup_mount(robin, john).unwrap();
    let seq = run(&mut x.s, &mut x.t, 400, &[robin, john], |s| s.legup_of(john).is_none());
    assert!(!x.s.on_legup_hands(robin), "{seq:?}");
    assert!(!seq[0].contains(&anims::RIDER_MOUNT), "Robin did not climb: {:?}", seq[0]);
    assert!(seq[1].contains(&anims::STANCE_DOWN), "Little John drops the stance: {:?}", seq[1]);
    assert!(x.s.legup_of(robin).is_none());
}

/// FUN_00468f40
#[test]
fn little_john_walks_with_the_rider_on_his_hands() {
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    let lo = if x.side == 0 { x.ledge.a } else { x.ledge.b };
    let jp = x.s.feet_of(john);
    let nav = x.s.nav.as_ref().unwrap();
    let goal = [(40.0, 0.0), (-40.0, 0.0), (0.0, 40.0), (0.0, -40.0)]
        .iter()
        .filter_map(|d| nav.areas[lo.area].nearest_free((jp.0 + d.0, jp.1 + d.1), nav.half, 8))
        .find(|&g| (g.0 - jp.0).hypot(g.1 - jp.1) > 20.0 && nav.find_path_caps(lo.area, jp, lo.area, g, caps(&x.s, john)).is_some_and(|p| p.iter().all(|q| q.link.is_none())))
        .expect("a free spot near Little John");
    assert_eq!(x.s.order_move_into(&[john], lo.area, goal, true), 1);
    let mut rode = false;
    let seq = run(&mut x.s, &mut x.t, 300, &[john, robin], |s| {
        if s.sprites[john].anim == ids::LEGUP_WALK {
            rode = true;
            assert_eq!(s.feet_of(robin), s.feet_of(john));
            assert_eq!(sprite_dir(&s.sprites[robin]), (sprite_dir(&s.sprites[john]) + 8) & 15);
            assert_eq!(s.sprites[robin].anim, anims::RIDER_ON_HANDS);
        }
        rode && s.sprites[john].motion.as_deref().is_some_and(|m| !m.is_moving()) && s.sprites[john].anim == anims::BASE_HOLD
    });
    assert!(rode, "walked with 201: {seq:?}");
    assert!(!seq[1].contains(&anims::RIDER_GET_OFF), "the rider stays on: {:?}", seq[1]);
    let jp2 = x.s.feet_of(john);
    assert!((jp2.0 - goal.0).hypot(jp2.1 - goal.1) < 4.0, "arrived at {goal:?}: {jp2:?}");
    assert!(x.s.on_legup_hands(robin));
    assert!(matches!(x.s.legup_of(john), Some(LegUp::Base { phase: BasePhase::Hold, rider: Some(r), .. }) if r == robin));
    assert_eq!(x.s.feet_of(robin), jp2);
}

/// 0x496510 [bin]
#[test]
fn little_john_carries_with_his_own_anims() {
    let Some(mut s) = Scene::test_load(MISSION) else { return };
    s.ai.enabled = false;
    let john = hero_named(&s, "LittleJohn").unwrap();
    let robin = hero_named(&s, "RobinHood").unwrap();
    assert_eq!(s.carry_anims(john), Some(CarryAnims::new(true)));
    assert_eq!(s.carry_anims(robin), None, "Robin keeps 101 / 102");
    let mut guards: Vec<usize> = s.actions.npcs.iter().filter(|(_, n)| !n.is_civilian).map(|(&i, _)| i).collect();
    guards.sort_unstable();
    let v = *guards.iter().find(|&&g| s.sprites[g].motion.as_deref().is_some_and(|m| m.area.is_some()) && AnimTable::new(s.sprites[g].object()).has(ids::BODY_CARRIED)).unwrap();
    let (area, vp) = {
        let m = s.sprites[v].motion.as_deref().unwrap();
        (m.area.unwrap(), m.pos)
    };
    put(&mut s, john, area, (vp.0 + 20.0, vp.1));
    s.on_npc_hit(v, Some(john), Hit { health: 0, ko: 1000 });
    let mut t = 0;
    run(&mut s, &mut t, 60, &[], |_| false);
    s.order_action(john, Order::Carry, v).unwrap();
    let seq = run(&mut s, &mut t, 60, &[john, v], |s| s.sprites[john].anim == ids::CARRY_HOLD);
    assert_eq!(s.actions.heroes[&john].carrying, Some(v));
    assert!(seq[0].contains(&ids::CARRY_LIFT) && !seq[0].contains(&ids::TAKE_BODY), "{:?}", seq[0]);
    assert!(seq[1].contains(&ids::BODY_LIFTED), "{:?}", seq[1]);
    assert_eq!(s.sprites[john].anim, ids::CARRY_HOLD, "holds with 186");
    run(&mut s, &mut t, 20, &[], |_| false);
    assert_eq!(s.sprites[v].anim, ids::BODY_CARRIED);
    assert_eq!(sprite_dir(&s.sprites[v]), (sprite_dir(&s.sprites[john]) + 12) & 15, "body turned by −4");
    let jp = s.feet_of(john);
    let nav = s.nav.as_ref().unwrap();
    let goal = [(60.0, 0.0), (-60.0, 0.0), (0.0, 50.0), (0.0, -50.0)]
        .iter()
        .filter_map(|d| nav.areas[area].nearest_free((jp.0 + d.0, jp.1 + d.1), nav.half, 8))
        .find(|&g| (g.0 - jp.0).hypot(g.1 - jp.1) > 30.0)
        .unwrap();
    assert_eq!(s.order_move_into(&[john], area, goal, true), 1);
    let mut walked = false;
    run(&mut s, &mut t, 200, &[john], |s| {
        if s.sprites[john].motion.as_deref().is_some_and(|m| m.is_moving()) && s.sprites[john].anim == ids::CARRY_WALK {
            walked = true;
            assert_eq!(sprite_dir(&s.sprites[v]), (sprite_dir(&s.sprites[john]) + 12) & 15);
        }
        walked && s.sprites[john].motion.as_deref().is_some_and(|m| !m.is_moving())
    });
    assert!(walked);
    run(&mut s, &mut t, 5, &[], |_| false);
    assert_eq!(s.sprites[john].anim, ids::CARRY_HOLD, "186 again after the walk");
    s.order_drop(john).unwrap();
    let seq = run(&mut s, &mut t, 40, &[john, v], |s| s.actions.heroes[&john].carrying.is_none() && !s.actions.heroes[&john].busy());
    assert!(seq[0].contains(&ids::CARRY_PUT_DOWN), "{:?}", seq[0]);
    assert!(seq[1].contains(&ids::BODY_DROPPED), "{:?}", seq[1]);
    assert_eq!(s.actions.heroes[&john].carrying, None);
}

/// 0x483500 FUN_0049d560 [bin]
#[test]
fn merrymanc_carries_a_body_hanging() {
    let Some(gd) = test_game_data() else { return };
    let team: Vec<String> = ["RobinHood", "MerryManC"].iter().map(|s| s.to_string()).collect();
    let mut s = Scene::load_with_team(&gd, MISSION, Some(&team)).unwrap();
    s.ai.enabled = false;
    let mc = hero_named(&s, "MerryManC").expect("MerryManC deployed");
    let st = s.actions.heroes[&mc].stats.as_ref().unwrap();
    assert!(st.skills.contains(&SKILL_CARRY_HANG) && !st.skills.contains(&SKILL_CARRY));
    assert_eq!(s.carry_anims(mc), Some(CarryAnims::new(false)));
    let mut guards: Vec<usize> = s.actions.npcs.iter().filter(|(_, n)| !n.is_civilian).map(|(&i, _)| i).collect();
    guards.sort_unstable();
    let v = *guards
        .iter()
        .find(|&&g| s.sprites[g].motion.as_deref().is_some_and(|m| m.area.is_some()) && AnimTable::new(s.sprites[g].object()).has(120))
        .unwrap();
    let (area, vp) = {
        let m = s.sprites[v].motion.as_deref().unwrap();
        (m.area.unwrap(), m.pos)
    };
    put(&mut s, mc, area, (vp.0 + 20.0, vp.1));
    s.on_npc_hit(v, Some(mc), Hit { health: 0, ko: 1000 });
    let mut t = 0;
    run(&mut s, &mut t, 60, &[], |_| false);
    assert_eq!(s.can_order(mc, Order::Carry, v), Ok(()));
    s.order_action(mc, Order::Carry, v).unwrap();
    let seq = run(&mut s, &mut t, 60, &[mc, v], |s| s.sprites[mc].anim == ids::CARRY_HOLD);
    assert_eq!(s.actions.heroes[&mc].carrying, Some(v));
    assert!(seq[0].contains(&ids::CARRY_LIFT), "{:?}", seq[0]);
    assert!(seq[1].contains(&120), "{:?}", seq[1]);
    run(&mut s, &mut t, 20, &[], |_| false);
    assert_eq!(s.sprites[v].anim, 121, "hangs with 121");
    assert_eq!(sprite_dir(&s.sprites[v]), (sprite_dir(&s.sprites[mc]) + 12) & 15, "body turned by −4");
    s.order_drop(mc).unwrap();
    let seq = run(&mut s, &mut t, 40, &[mc, v], |s| s.actions.heroes[&mc].carrying.is_none() && !s.actions.heroes[&mc].busy());
    assert!(seq[0].contains(&ids::CARRY_PUT_DOWN), "{:?}", seq[0]);
    assert!(seq[1].contains(&179), "{:?}", seq[1]);
}

#[test]
fn walk_while_raising_hands_lowers_them_and_reaches_the_goal() {
    let Some(Setup { mut s, mut t, john, robin, .. }) = setup() else { return };
    let m = s.sprites[robin].motion.as_deref().unwrap();
    let (area, goal) = (m.area.unwrap(), m.pos);
    s.order_legup(john).unwrap();
    run(&mut s, &mut t, 40, &[john], |s| s.legup_of(john).is_none());
    s.order_legup(john).unwrap();
    run(&mut s, &mut t, 2, &[john], |_| false);
    assert!(s.legup_transitioning(john));
    assert_eq!(s.order_move_into(&[john], area, goal, false), 1);
    run(&mut s, &mut t, 150, &[john], |_| false);
    assert!(s.legup_of(john).is_none());
    assert!(crate::actions::ground_dist(s.feet_of(john), goal) < 3.0);
}

#[test]
fn removing_the_base_mid_mount_releases_both_heroes() {
    let Some(mut x) = setup() else { return };
    let (r, b) = (x.robin, x.john);
    x.s.order_legup_mount(r, b).unwrap();
    run(&mut x.s, &mut x.t, 100, &[r], |s| s.sprites[r].anim == anims::RIDER_MOUNT);
    assert_eq!(x.s.sprites[r].anim, anims::RIDER_MOUNT);
    x.s.sprites[b].hidden = true;
    x.s.script_absent.insert(b);
    run(&mut x.s, &mut x.t, 40, &[r], |_| false);
    assert!(x.s.legup_of(r).is_none() && x.s.legup_of(b).is_none());
    assert!(!x.s.hero_transitioning(r));
}

/// 0x4d797e 0x49bf1e [bin]
#[test]
fn rider_ordered_across_far_jump_is_carried_to_takeoff_then_launches() {
    let Some(mut x) = setup() else { return };
    let (john, robin) = (x.john, x.robin);
    let (lo, hi) = if x.side == 0 { (x.ledge.a, x.ledge.b) } else { (x.ledge.b, x.ledge.a) };
    let nav = x.s.nav.as_ref().unwrap();
    let far = nav.areas[lo.area].nearest_free((lo.pos.0, lo.pos.1 + 90.0), nav.half, 32).unwrap();
    assert!((far.0 - lo.pos.0).hypot(far.1 - lo.pos.1) > 60.0, "well past old 40 px guess: {far:?} vs {:?}", lo.pos);
    let robin_start = nav.areas[lo.area].nearest_free((far.0, far.1 + 20.0), nav.half, 24).unwrap();
    put(&mut x.s, john, lo.area, far);
    put(&mut x.s, robin, lo.area, robin_start);
    mount(&mut x);
    let nav = x.s.nav.as_ref().unwrap();
    let goal = nav.areas[hi.area].nearest_free(hi.pos, nav.half, 24).unwrap();
    assert_eq!(x.s.order_move_into(&[robin], hi.area, goal, false), 1);
    let seq = run(&mut x.s, &mut x.t, 500, &[robin, john], |s| {
        s.sprites[robin].motion.as_deref().is_some_and(|m| !m.is_moving()) && s.legup_of(john).is_none()
    });
    assert!(seq[1].contains(&ids::LEGUP_WALK), "Little John carried him with 201: {:?}", seq[1]);
    assert!(seq[1].contains(&anims::BASE_RECOVER), "Little John recovered with 249: {:?}", seq[1]);
    assert!(seq[0].contains(&anims::RIDER_LAUNCH), "Robin launched with 131: {:?}", seq[0]);
    assert!(!seq[0].contains(&anims::RIDER_GET_OFF), "did not get off: {:?}", seq[0]);
    assert_eq!(x.s.sprites[robin].motion.as_deref().unwrap().area, Some(hi.area));
}

/// FUN_0049e8f0 0x49519b 0x498faa [bin]
#[test]
fn light_hit_on_either_partner_knocks_both_flat() {
    for hit_rider in [false, true] {
        let Some(mut x) = setup() else { return };
        mount(&mut x);
        let (john, robin) = (x.john, x.robin);
        let victim = if hit_rider { robin } else { john };
        x.s.on_hero_hit(victim, None, Hit { health: 5, ko: 0 });
        assert!(x.s.legup_of(john).is_none() && x.s.legup_of(robin).is_none());
        assert_eq!(x.s.sprites[john].anim, ids::FALL_KO, "hit_rider={hit_rider}");
        assert_eq!(x.s.sprites[robin].anim, ids::FALL_KO, "hit_rider={hit_rider}");
        let lift0 = x.s.sprites[robin].motion.as_deref().unwrap().climb.lift;
        assert!((lift0 - HANDS_HEIGHT).abs() < 0.01, "rider starts 40 px up: {lift0}");
        let seq = run(&mut x.s, &mut x.t, 120, &[robin, john], |s| {
            !s.hero_floored(robin) && !s.hero_floored(john)
        });
        assert_eq!(x.s.sprites[robin].motion.as_deref().unwrap().climb.lift, 0.0);
        assert!(seq[0].contains(&ids::GET_UP), "rider got up (hit_rider={hit_rider}): {:?}", seq[0]);
        assert!(seq[1].contains(&ids::GET_UP), "Little John got up (hit_rider={hit_rider}): {:?}", seq[1]);
    }
}

/// 0x496270 [bin]
#[test]
fn non_move_action_gets_off_or_lowers_stance_first() {
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    x.s.order_crouch(robin, true).unwrap();
    let seq = run(&mut x.s, &mut x.t, 120, &[robin, john], |s| s.crouched(robin));
    assert!(x.s.crouched(robin));
    assert!(seq[0].contains(&anims::RIDER_GET_OFF), "rider played 129 first: {:?}", seq[0]);
    assert!(seq[1].contains(&anims::BASE_GET_OFF), "base drove 200: {:?}", seq[1]);
    assert!(matches!(x.s.legup_of(john), Some(LegUp::Base { phase: BasePhase::Ready, rider: None, .. })));

    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    x.s.order_crouch(john, true).unwrap();
    let seq = run(&mut x.s, &mut x.t, 150, &[robin, john], |s| s.crouched(john));
    assert!(x.s.crouched(john));
    assert!(x.s.legup_of(john).is_none() && x.s.legup_of(robin).is_none());
    assert!(seq[0].contains(&anims::RIDER_GET_OFF), "rider played 129: {:?}", seq[0]);
    let i200 = seq[1].iter().position(|&a| a == anims::BASE_GET_OFF);
    let i181 = seq[1].iter().position(|&a| a == anims::STANCE_DOWN);
    let icr = seq[1].iter().position(|&a| a == ids::CROUCH_DOWN);
    assert!(i200.is_some() && i200 < i181 && i181 < icr, "Little John 200 -> 181 -> crouch: {:?}", seq[1]);
}

/// `0x490f61`, `0x49105e`, `0x496147`: a crouched rider sneaks up, turns to Little John and stands up before he climbs.
/// `0x498181`, `0x4980af`: with him on the hands Little John turns to where he came from.
#[test]
fn crouched_rider_stands_up_first_and_little_john_turns_to_him() {
    let Some(mut x) = setup() else { return };
    let (john, robin) = (x.john, x.robin);
    x.s.order_crouch(robin, true).unwrap();
    run(&mut x.s, &mut x.t, 40, &[robin], |s| s.crouched(robin));
    let (a, b) = (x.s.feet_of(john), x.s.feet_of(robin));
    let toward_robin = dir_from_vector(b.0 - a.0, b.1 - a.1);
    x.s.face_dir(john, (toward_robin + 5) & 15);
    x.s.order_legup_mount(robin, john).unwrap();
    let seq = run(&mut x.s, &mut x.t, 400, &[robin], |s| s.on_legup_hands(robin));
    let at = |a: u16| seq[0].iter().position(|&x| x == a).unwrap_or_else(|| panic!("no {a}: {:?}", seq[0]));
    assert!(at(ids::CROUCH_WALK) < at(ids::STAND_UP) && at(ids::STAND_UP) < at(anims::RIDER_MOUNT));
    assert!(!x.s.crouched(robin));
    let mut turned = Vec::new();
    for _ in 0..8 {
        turned.push(sprite_dir(&x.s.sprites[john]));
        assert_eq!(sprite_dir(&x.s.sprites[robin]), (turned.last().unwrap() + 8) & 15);
        x.t += 1;
        x.s.step(x.t);
    }
    let off = (turned.last().unwrap().wrapping_sub(toward_robin)) & 15;
    assert!(matches!(off, 0 | 1 | 15), "{turned:?} towards {toward_robin}");
    assert!(turned[0] != turned[2] && turned[6] == turned[7], "{turned:?}");
}

/// `0x46b045` / `0x4962fb`: Little John carries the rider to the foot of a wall or ladder and sets him down there.
#[test]
fn little_john_carries_the_rider_to_the_ladder() {
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    let from = x.s.feet_of(john);
    let nav = x.s.nav.as_ref().unwrap();
    let area = x.s.sprites[john].motion.as_deref().unwrap().area.unwrap();
    let (goal, foot) = nav
        .links
        .iter()
        .filter(|l| l.enabled && !Scene::link_ok_with_rider(l.kind))
        .flat_map(|l| [l.a, l.b])
        .find_map(|e| {
            let path = nav.find_path_caps(area, from, e.area, e.pos, caps(&x.s, john))?;
            let k = path.iter().position(|p| p.link.is_some_and(|i| !Scene::link_ok_with_rider(nav.links[i].kind)))?;
            let walk = (path[k].pos.0 - from.0).hypot(path[k].pos.1 - from.1);
            (walk > 60.0 && walk < 600.0).then(|| (e, path[k].pos))
        })
        .expect("a ladder, wall or jump on Little John's way");
    assert_eq!(x.s.order_move_into(&[john], goal.area, goal.pos, false), 1);
    let mut off_at = None;
    run(&mut x.s, &mut x.t, 3000, &[john], |s| {
        if off_at.is_none() && s.sprites[john].anim == anims::BASE_GET_OFF {
            off_at = Some(s.feet_of(john));
        }
        off_at.is_some() && s.legup_of(john).is_none() && s.sprites[john].motion.as_deref().is_some_and(|m| m.is_moving())
    });
    let at = off_at.expect("the rider got off");
    assert!((at.0 - foot.0).hypot(at.1 - foot.1) <= MOUNT_REACH, "got off at {at:?}, the foot is {foot:?}");
    assert!(x.s.legup_of(robin).is_none());
}
