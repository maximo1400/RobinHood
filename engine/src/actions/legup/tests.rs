//! Leg-up tests on real mission data (skipped without the game files).

use super::*;
use crate::gamedata::test_game_data;
use crate::nav::{Caps, Link, LinkKind};
use crate::scene::Scene;

/// Nottingham (H02_Not_EC: Robin, Will, Little John, Tuck, Stuteley): the PPPP jump of link 83 from
/// the street (h 160) up to a ledge 129 higher, flagged in its zone. Its high area has no other way
/// in, even for a jumper.
const MISSION: &str = "H02_Not_EC";

fn hero_named(s: &Scene, stem: &str) -> Option<usize> {
    s.heroes().into_iter().find(|&h| s.actions.heroes.get(&h).and_then(|x| x.stats.as_ref()).is_some_and(|st| st.rhs == stem))
}

fn caps(s: &Scene, h: usize) -> Caps {
    Caps::from_skills(&s.actions.heroes[&h].stats.as_ref().unwrap().skills)
}

/// The flagged jump with no other route to its high end: (link, low end side 0 = a).
fn legup_ledge(s: &Scene, jumper: usize) -> Option<(Link, usize)> {
    let nav = s.nav.as_ref()?;
    nav.links.iter().find_map(|l| {
        let side = (0..2).find(|&k| matches!(l.kind, LinkKind::Jump { .. }) && l.legup[k])?;
        let (lo, hi) = if side == 0 { (l.a, l.b) } else { (l.b, l.a) };
        nav.find_path_caps(lo.area, lo.pos, hi.area, hi.pos, caps(s, jumper)).is_none().then(|| (l.clone(), side))
    })
}

/// Put hero `h` on map point `p` of walk area `area`, standing.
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

/// Step until `done` (or `max` ticks); returns the distinct anims of `watch` in play order.
fn run(s: &mut Scene, t: &mut u64, max: u64, watch: &[usize], mut done: impl FnMut(&Scene) -> bool) -> Vec<Vec<u16>> {
    let mut seq: Vec<Vec<u16>> = vec![Vec::new(); watch.len()];
    for _ in 0..max {
        *t += 1;
        s.step(*t);
        for (k, &h) in watch.iter().enumerate() {
            let a = s.sprites[h].anim;
            if seq[k].last() != Some(&a) {
                seq[k].push(a);
            }
        }
        if done(s) {
            break;
        }
    }
    seq
}

struct Setup {
    s: Scene,
    john: usize,
    robin: usize,
    ledge: Link,
    side: usize,
    t: u64,
}

/// Little John standing at the foot of the leg-up ledge with his hands cupped, Robin 60 px away.
fn setup() -> Option<Setup> {
    setup_in(MISSION)
}

fn setup_in(mission: &str) -> Option<Setup> {
    let gd = test_game_data()?;
    let mut s = Scene::load(&gd, mission).ok()?;
    // No guards in the way.
    s.ai.enabled = false;
    let john = hero_named(&s, "LittleJohn").expect("Little John in the team");
    let robin = hero_named(&s, "RobinHood").expect("Robin in the team");
    let (ledge, side) = legup_ledge(&s, robin).expect("a ledge that needs a leg-up");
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

/// Robin walks to Little John and climbs onto his hands.
fn mount(x: &mut Setup) {
    let (john, robin) = (x.john, x.robin);
    assert_eq!(x.s.legup_rider_for(&[robin], john), Some(robin));
    assert_eq!(x.s.legup_rider_for(&[john], john), None, "Little John cannot climb on himself");
    x.s.order_legup_mount(robin, john).unwrap();
    let seq = run(&mut x.s, &mut x.t, 400, &[robin, john], |s| s.on_legup_hands(robin));
    assert!(x.s.on_legup_hands(robin), "Robin on the hands: {seq:?}");
    assert!(seq[0].ends_with(&[anims::RIDER_MOUNT, anims::RIDER_ON_HANDS]), "rider anims {:?}", seq[0]);
    assert!(seq[1].ends_with(&[anims::BASE_MOUNT, anims::BASE_HOLD]), "base anims {:?}", seq[1]);
    assert_eq!(x.s.feet_of(robin), x.s.feet_of(john), "the rider stands on Little John's feet position");
    assert!(x.s.sprites[robin].sort_y > x.s.sprites[john].sort_y, "drawn in front of him");
}

#[test]
fn legup_ledge_is_closed_without_little_john() {
    let Some(gd) = test_game_data() else { return };
    let s = Scene::load(&gd, MISSION).unwrap();
    let robin = hero_named(&s, "RobinHood").unwrap();
    let (l, side) = legup_ledge(&s, robin).expect("nottingham has a ledge that needs a leg-up");
    let (lo, hi) = if side == 0 { (l.a, l.b) } else { (l.b, l.a) };
    let nav = s.nav.as_ref().unwrap();
    assert!(!l.start_ok[side] && l.start_ok[1 - side], "only the jump up is closed: {:?}", l.start_ok);
    let up = l.heights.1 as i32 - l.heights.0 as i32;
    assert!(if side == 0 { up } else { -up } > 100, "a big jump up: {:?}", l.heights);
    // From the hands the jump is open; the drop down is free for everyone with the skill.
    assert!(nav.find_path_caps(lo.area, lo.pos, hi.area, hi.pos, caps(&s, robin).with_legup(true)).is_some());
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
    // 131 from the hands (Δh ≥ 100), then the usual flight and pull-up.
    let ix = |a: u16| seq[0].iter().position(|&x| x == a);
    let (l, f, p) = (ix(anims::RIDER_LAUNCH), ix(26), ix(27));
    assert!(l.is_some() && l < f && f < p, "rider anims {:?}", seq[0]);
    assert!(!seq[0].contains(&25), "no ground take-off: {:?}", seq[0]);
    assert!(seq[1].contains(&anims::BASE_RECOVER), "Little John recovers with 249: {:?}", seq[1]);
    assert!(x.s.legup_of(robin).is_none() && x.s.legup_of(john).is_none());
    assert!(!x.s.sprites[robin].motion.as_deref().unwrap().climb.from_hands);
}

/// Sherwood crossing 02 (Tac02_FoB_EC; also Emb05/07/09, S03, Tac06/19/21): a flagged jump only
/// 54 higher, so from the hands it is a hop: 132, 32 along the arc, 33.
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
    // Little John keeps his hands cupped for the next one.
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
    // `FUN_004f5e50` from his footprint box centred at Little John's anim-200 group `point`
    // (~12..25 px ahead of his feet), pushed clear of walls toward Little John's feet [bin].
    let (rp, jp) = (x.s.feet_of(robin), x.s.feet_of(john));
    let d = (rp.0 - jp.0).hypot(rp.1 - jp.1);
    assert!(d <= 26.0, "Robin stepped off near Little John: {rp:?} vs {jp:?} (d={d})");
    assert!(x.s.sprites[robin].motion.as_deref().is_some_and(|m| !m.is_moving()));
}

/// `FUN_004f5e50`: a wall through the box pushes it, corner by corner, to 1 px past the wall line on
/// `pos`'s side; walls away from the box and the centre→pos segment are ignored.
#[test]
fn get_off_push_clears_the_box_of_walls() {
    use super::get_off_spot;
    // Free: the centre comes back unchanged.
    assert_eq!(get_off_spot(&[((100.0, 0.0), (100.0, 50.0))], (-6.0, -4.0), (6.0, 4.0), (0.0, 0.0)), Some((0.0, 0.0)));
    // A vertical wall at x = 3 through the box, `pos` on its left: the box ends with max.x = 2.
    let wall = [((3.0, -50.0), (3.0, 50.0))];
    let c = get_off_spot(&wall, (-6.0, -4.0), (6.0, 4.0), (-10.0, 0.0)).unwrap();
    assert!((c.0 - (2.0 - 6.0)).abs() < 1e-4 && c.1.abs() < 1e-4, "{c:?}");
    // `pos` on the right side: pushed right, min.x = 4.
    let c = get_off_spot(&wall, (-6.0, -4.0), (6.0, 4.0), (10.0, 0.0)).unwrap();
    assert!((c.0 - (4.0 + 6.0)).abs() < 1e-4, "{c:?}");
    // A corner: two walls, the box is pushed out of both.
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

/// The open seam shared by two adjacent walk areas is not a wall; their outer edges are.
#[test]
fn get_off_walls_skip_shared_area_seams() {
    use super::solid_walls;
    let left = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
    // Right area: its left edge runs along part of the left area's right edge (T-junction).
    let right = [(10.0, 2.0), (20.0, 2.0), (20.0, 8.0), (10.0, 8.0)];
    let mut edges = Vec::new();
    for (ai, poly) in [(0usize, &left[..]), (1, &right[..])] {
        for i in 0..poly.len() {
            edges.push((ai, (poly[i], poly[(i + 1) % poly.len()])));
        }
    }
    let walls = solid_walls(&edges);
    assert!(!walls.contains(&((10.0, 8.0), (10.0, 2.0))), "right area's seam edge kept as a wall");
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
        assert_eq!(x.s.legup_rider_for(&[tuck], x.john), None, "Tuck has no jump skill");
    }
    assert_eq!(x.s.legup_rider_for(&[x.robin], x.robin), None, "Robin is not in a stance");
}

/// A shield bearer (Will: item 7 and the jump skill) sent onto the hands puts his shield away
/// first; `step_shields` no longer replays 171 over the mount (review R26 P2-4). Both the walk-up
/// and the already-at-the-hands cases.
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
        // Will by Little John (Robin waits 60 px away).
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
        assert!(!x.s.shield_raised(will), "shield put away");
        assert!(seq[0].ends_with(&[anims::RIDER_MOUNT, anims::RIDER_ON_HANDS]), "rider anims {:?}", seq[0]);
        // Still on the hands a while later (no 171 replayed over him).
        run(&mut x.s, &mut x.t, 30, &[will], |_| false);
        assert!(x.s.on_legup_hands(will));
    }
}

/// `FUN_0049ff70`: a ceiling 70 px above Little John (inside a sight prism's footprint) leaves no
/// headroom: Robin does not climb on, and Little John drops the stance (element 0x5e → 181) [bin].
#[test]
fn low_ceiling_refuses_the_mount() {
    use crate::ai::perception::{Plane, Prism};
    let Some(mut x) = setup() else { return };
    let (john, robin) = (x.john, x.robin);
    assert!(x.s.legup_headroom(john), "open sky at the ledge foot");
    let p = x.s.ai.point3(&x.s, john);
    let ground = vec![(p[0] - 20.0, p[1] - 20.0), (p[0] + 20.0, p[1] - 20.0), (p[0] + 20.0, p[1] + 20.0), (p[0] - 20.0, p[1] + 20.0)];
    let ceiling = Prism {
        screen: ground.iter().map(|&(x, y)| (x, y - p[2] - 200.0)).collect(),
        ground,
        bottom: Plane { p: 0.0, q: 0.0, r: p[2] + 70.0 },
        top: Plane { p: 0.0, q: 0.0, r: p[2] + 200.0 },
        bbox: (p[0] - 20.0, p[1] - 20.0, p[0] + 20.0, p[1] + 20.0),
        zmax: p[2] + 200.0,
        flat: false,
        flags: crate::formats::level::WOAW_PROJECTION | crate::formats::level::WOAW_SIGHT,
    };
    // Wholly inside the slab (ceiling at 40) does not block: only a plane crossing does.
    let low = Prism { bottom: Plane { p: 0.0, q: 0.0, r: p[2] + 40.0 }, ..ceiling.clone() };
    assert!(!low.blocks_vertical(p[0], p[1], p[2] + 90.0, p[2] + 50.0));
    assert!(ceiling.blocks_vertical(p[0], p[1], p[2] + 90.0, p[2] + 50.0));
    assert!(!ceiling.blocks_vertical(p[0] + 30.0, p[1], p[2] + 90.0, p[2] + 50.0), "outside the footprint");
    x.s.ai.prisms.push(ceiling);
    assert!(!x.s.legup_headroom(john));
    x.s.order_legup_mount(robin, john).unwrap();
    let seq = run(&mut x.s, &mut x.t, 400, &[robin, john], |s| s.legup_of(john).is_none());
    assert!(!x.s.on_legup_hands(robin), "{seq:?}");
    assert!(!seq[0].contains(&anims::RIDER_MOUNT), "Robin did not climb: {:?}", seq[0]);
    assert!(seq[1].contains(&anims::STANCE_DOWN), "Little John drops the stance: {:?}", seq[1]);
    assert!(x.s.legup_of(robin).is_none());
}

/// Order 201 (`FUN_00468f40`, posture 0xf): a move order to Little John holding a rider walks with
/// 201, the rider riding on his position with 130 facing his dir − 8; back to 199 on arrival.
#[test]
fn little_john_walks_with_the_rider_on_his_hands() {
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    let lo = if x.side == 0 { x.ledge.a } else { x.ledge.b };
    let jp = x.s.feet_of(john);
    let nav = x.s.nav.as_ref().unwrap();
    // A short straight walk on the same area (no doors / ladders on the way).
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
            assert_eq!(s.feet_of(robin), s.feet_of(john), "the rider rides on Little John's position");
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

/// Little John (skill 25) carries a body with 185 / 186 / 187 / 188 and draws it with 118 / 119 /
/// 178 turned to his dir − 4 (cases 0x24..0x27 of 0x496510) [bin].
#[test]
fn little_john_carries_with_his_own_anims() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let john = hero_named(&s, "LittleJohn").unwrap();
    let robin = hero_named(&s, "RobinHood").unwrap();
    assert_eq!(s.carry_anims(john), Some(CarryAnims::new(true)));
    assert_eq!(s.carry_anims(robin), None, "Robin keeps 101 / 102");
    // A soldier knocked out next to him.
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
    // Walking (even when told to run) uses 187.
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

#[test]
fn hanging_carry_uses_120_121_179() {
    let c = CarryAnims::new(false);
    assert_eq!((c.take, c.hold, c.walk, c.put_down), (185, 186, 187, 188));
    assert_eq!((c.body_lift, c.body_hold, c.body_drop), (120, 121, 179));
    let c = CarryAnims::new(true);
    assert_eq!((c.body_lift, c.body_hold, c.body_drop), (118, 119, 178));
}

/// Review R33 M5: MerryManC (skill 26, not 25) may take a body too (`0x483500`: `FUN_0049d560(0x19)`
/// or `(0x1a)`); he lifts with 185 / holds with 186 and the body hangs with 120 / 121 / 179,
/// turned to his dir − 4 (`CARRY_BODY_TURN`) [bin].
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

/// `0x4d797e` / `0x49bf1e`: there is no fixed launch reach; when the rider on the hands is ordered
/// across a jump more than 40 px away, Little John walks (order 201) carrying him to the take-off
/// and the rider launches from there [bin].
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

/// `FUN_0049e8f0` + element `0x2d` (`0x49519b`) + order `301` (`0x498faa`): any blow on Little John
/// or his rider knocks both flat (`FALL_KO` 44 → `GET_UP` 49); the rider drops 40 px over 4 ticks
/// onto Little John's feet [bin].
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

/// `0x496270`: ordering a non-move action on either hero leaves the leg-up cleanly first
/// (rider plays 129 / 200 leaving Little John in 0xe; Little John plays 200 / 129 then 181) [bin].
#[test]
fn non_move_action_gets_off_or_lowers_stance_first() {
    // Rider ordered to crouch: gets off first (129 / 200), Little John stays in posture 0xe.
    let Some(mut x) = setup() else { return };
    mount(&mut x);
    let (john, robin) = (x.john, x.robin);
    x.s.order_crouch(robin, true).unwrap();
    let seq = run(&mut x.s, &mut x.t, 120, &[robin, john], |s| s.crouched(robin));
    assert!(x.s.crouched(robin));
    assert!(seq[0].contains(&anims::RIDER_GET_OFF), "rider played 129 first: {:?}", seq[0]);
    assert!(seq[1].contains(&anims::BASE_GET_OFF), "base drove 200: {:?}", seq[1]);
    assert!(matches!(x.s.legup_of(john), Some(LegUp::Base { phase: BasePhase::Ready, rider: None, .. })));

    // Little John ordered to crouch while holding a rider: rider gets off, 181 lowers stance, then crouches.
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
