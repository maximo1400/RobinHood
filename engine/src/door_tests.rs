//! Door locks per character, lock picking and guards inside houses (Game.exe `0x51abe0`, element 10,
//! `0x43afc0`, `0x41b5c0`).

use crate::ai::{Role, main_state, sub};
use crate::gamedata::test_game_data;
use crate::nav::{Caps, DoorUser, LinkKind};
use crate::scene::Scene;

const PICKER: DoorUser = DoorUser::Pc { pick: true };
const HERO: DoorUser = DoorUser::Pc { pick: false };

fn scene(mission: &str, team: &[&str]) -> Option<Scene> {
    let gd = test_game_data()?;
    let team: Vec<String> = team.iter().map(|t| t.to_string()).collect();
    let mut s = Scene::load_with_team(&gd, mission, Some(&team)).unwrap();
    s.ai.perception = false;
    Some(s)
}

/// Links of `kind` whose ends can be joined on foot, every lock open.
fn doors(s: &Scene, kind: LinkKind) -> Vec<usize> {
    let nav = s.nav.as_ref().unwrap();
    (0..nav.links.len())
        .filter(|&i| {
            let l = &nav.links[i];
            l.kind == kind && l.enabled && l.door_active && l.start_ok[0] && l.start_ok[1] && nav.door_of_link(i).is_some()
        })
        .collect()
}

fn set_flags(s: &mut Scene, link: usize, flags: [bool; 4]) {
    let di = s.nav.as_ref().unwrap().door_of_link(link).unwrap();
    s.world.patches.set_gate_flags(di, flags, s.nav.as_mut());
}

/// Put character `i` on end `a` (`side` 0) or `b` of link `li`.
fn put(s: &mut Scene, i: usize, li: usize, side: usize) {
    let nav = s.nav.as_ref().unwrap();
    let l = &nav.links[li];
    let e = if side == 0 { l.a } else { l.b };
    let (layer, inside) = (nav.areas[e.area].layer, nav.areas[e.area].interior);
    let sp = &mut s.sprites[i];
    let m = sp.motion.as_deref_mut().unwrap();
    (m.pos, m.area, m.layer, m.path, m.next) = (e.pos, Some(e.area), layer, Vec::new(), 0);
    m.climb = Default::default();
    m.climb.inside = inside;
    sp.hidden = inside;
    sp.pos = m.feet();
}

#[test]
fn each_kind_of_character_has_its_own_lock() {
    let Some(mut s) = scene("H01_Lin_VL", &["RobinHood"]) else { return };
    let house = *doors(&s, LinkKind::BuildingDoor).iter().find(|&&i| s.nav.as_ref().unwrap().links[i].stop == 1).unwrap();
    let gate = doors(&s, LinkKind::Door)[0];
    let users = [HERO, PICKER, DoorUser::Soldier, DoorUser::Rider, DoorUser::Civilian];
    for (li, flags, want) in [
        (gate, [false; 4], [true; 5]),
        (gate, [true, false, false, false], [false, false, true, true, true]),
        (gate, [true, true, true, true], [false, true, false, false, false]),
        (gate, [false, true, false, false], [true, true, false, false, true]),
        (gate, [false, false, true, false], [true, true, true, true, false]),
        // A rider never enters a house.
        (house, [false; 4], [true, true, true, false, true]),
    ] {
        set_flags(&mut s, li, flags);
        let nav = s.nav.as_ref().unwrap();
        assert_eq!(users.map(|u| nav.is_link_open(li, u)), want, "door {li} flags {flags:?}");
    }
    let nav = s.nav.as_ref().unwrap();
    for (li, l) in nav.links.iter().enumerate().filter(|(_, l)| l.enabled && l.door_active) {
        if let LinkKind::Lift { kind } = l.kind {
            assert!(!nav.is_link_open(li, DoorUser::Rider));
            assert_eq!(nav.is_link_open(li, DoorUser::Civilian), kind == 1, "lift kind {kind}");
        }
    }
}

/// A door locked for soldiers while one is walking to it stops him there (order 0x13 asks `+0x8d` again);
/// locking it for heroes does not.
#[test]
fn soldier_stops_at_a_door_locked_for_soldiers_only() {
    for (flags, crosses) in [([true, false, true, false], true), ([false, true, false, false], false)] {
        let Some(mut s) = scene("H01_Lin_VL", &["RobinHood"]) else { return };
        let li = *doors(&s, LinkKind::BuildingDoor).iter().find(|&&i| s.nav.as_ref().unwrap().links[i].stop == 1).unwrap();
        set_flags(&mut s, li, [false; 4]);
        let g = s.ai.npcs.iter().find(|n| n.role == Role::Guard && s.door_user_of(n.sprite) == DoorUser::Soldier).unwrap().sprite;
        s.ai.enabled = false;
        put(&mut s, g, li, 0);
        let nav = s.nav.as_ref().unwrap();
        let (a, b) = (nav.links[li].a, nav.links[li].b);
        let path = nav.find_path_caps(a.area, a.pos, b.area, b.pos, Caps::npc(DoorUser::Soldier)).unwrap();
        let rhs = s.sprites[g].rhs.clone();
        let obj = &rhs.objects[s.sprites[g].object];
        let m = s.sprites[g].motion.as_deref_mut().unwrap();
        assert!(m.follow(path, false, obj, &crate::anim::AnimTable::new(obj)));
        set_flags(&mut s, li, flags);
        for t in 1..=400 {
            s.step(t);
        }
        let m = s.sprites[g].motion.as_deref().unwrap();
        assert!(!m.is_moving());
        assert_eq!(m.area, Some(if crosses { b.area } else { a.area }), "flags {flags:?}");
    }
}

/// Friar Tuck picks the lock of a door with `+0x8f`: anim 239 once, then the door is open for everybody.
/// Robin gets no path, and a new order in the middle leaves the door locked.
#[test]
fn lock_picker_opens_a_locked_door() {
    let Some(mut s) = scene("S01_Not_VL", &["RobinHood", "Friar Tuck"]) else { return };
    s.ai.enabled = false;
    let hero = |s: &Scene, u: DoorUser| s.heroes().into_iter().find(|&h| s.actions.heroes.contains_key(&h) && s.door_user_of(h) == u).unwrap();
    let (robin, tuck) = (hero(&s, HERO), hero(&s, PICKER));
    let li = *doors(&s, LinkKind::BuildingDoor).iter().find(|&&i| s.nav.as_ref().unwrap().links[i].stop == 1).unwrap();
    let house = s.nav.as_ref().unwrap().links[li].b.area;
    // Every way into the house is locked; only this one can be picked.
    for d in doors(&s, LinkKind::BuildingDoor) {
        if s.nav.as_ref().unwrap().links[d].b.area == house {
            set_flags(&mut s, d, [true, true, true, d == li]);
        }
    }
    put(&mut s, robin, li, 0);
    put(&mut s, tuck, li, 0);
    // Cursor: padlock for Robin and for a group, lock pick for Tuck alone.
    {
        use crate::game::context_cursor;
        use crate::ui::hud::{CursorKind, Hud};
        let gd = crate::gamedata::test_game_data().unwrap();
        let hud = Hud::new(&gd, &crate::text::TextSystem::load(&gd).unwrap(), &s).unwrap();
        let feet = s.nav.as_ref().unwrap().links[li].door.unwrap();
        let free = |s: &Scene, p| s.door_at(p) == Some(li) && s.hero_at(p, 0).is_none() && s.npc_at(p, 0).is_none() && s.target_at_tick(p, 0).is_none();
        let p = (0..60).map(|k| (feet.0, feet.1 - 60.0 + k as f32)).find(|&p| free(&s, p)).expect("a free spot on the door");
        let cur = |s: &Scene, sel: &[usize]| context_cursor(s, &hud, sel, None, p, 0);
        assert_eq!(cur(&s, &[robin]), CursorKind::Locked);
        assert_eq!(cur(&s, &[robin, tuck]), CursorKind::Locked);
        assert_eq!(cur(&s, &[tuck]), CursorKind::PickLock);
        set_flags(&mut s, li, [true, true, true, false]);
        assert_eq!(cur(&s, &[tuck]), CursorKind::PickLockNo);
        set_flags(&mut s, li, [true, true, true, true]);
    }
    let far = s.nav.as_ref().unwrap().links[li].b;
    assert_eq!(s.order_move_into(&[robin], far.area, far.pos, false), 0);
    assert_eq!(s.order_move_into(&[tuck], far.area, far.pos, false), 1);
    let mut t = 0;
    while s.sprites[tuck].anim != 239 {
        t += 1;
        assert!(t < 200, "never started on the lock");
        s.step(t);
    }
    // Interrupted: still locked.
    s.order_stop(&[tuck]);
    s.step(t + 1);
    assert!(!s.sprites[tuck].motion.as_deref().unwrap().is_moving());
    assert!(s.nav.as_ref().unwrap().is_door_lockpickable(li));
    // To the end.
    assert_eq!(s.order_move_into(&[tuck], far.area, far.pos, false), 1);
    let mut picking = 0;
    for k in t + 2..t + 600 {
        s.step(k);
        picking += u32::from(s.sprites[tuck].anim == 239);
    }
    assert!(picking > 10, "pick anim shown for {picking} ticks");
    let m = s.sprites[tuck].motion.as_deref().unwrap();
    assert!(m.climb.inside && m.area == Some(house), "Tuck is in the house");
    let nav = s.nav.as_ref().unwrap();
    assert_eq!(nav.links[li].door_flags, [false; 4]);
    assert_eq!(s.world.patches.door_flags[nav.door_of_link(li).unwrap()], [false; 4]);
    assert_eq!(s.order_move_into(&[robin], far.area, far.pos, false), 1, "open for Robin too");
}

/// A lock being picked survives a save.
#[test]
fn half_picked_lock_is_saved() {
    use crate::save::codec::{BinReader, BinWriter};
    let c = crate::climb::ClimbState {
        at_link: Some(3),
        pick: Some(crate::climb::Pick { link: 7, elapsed: 12 }),
        ..Default::default()
    };
    let mut w = BinWriter::new();
    c.serialize_state(&mut w);
    let bytes = w.into_bytes();
    assert_eq!(crate::climb::ClimbState::restore_state(&mut BinReader::new(&bytes)).unwrap(), c);
}

/// Flag 0x100: a guard who lost a hero walks on into the house behind the spot, finds him there, and both
/// end up fighting in front of the door. Without the flag, or with the door locked for soldiers, he does
/// not go in.
#[test]
fn lost_hero_is_searched_for_in_the_house() {
    use crate::ai::{SEEK_FLAG_LOOK_DIRECTED, SEEK_FLAG_LOST_ENEMY};
    for (flags, locked, found) in [(SEEK_FLAG_LOST_ENEMY, false, true), (SEEK_FLAG_LOST_ENEMY, true, false), (SEEK_FLAG_LOOK_DIRECTED, false, false)] {
        let Some(mut s) = scene("H01_Lin_VL", &["RobinHood"]) else { return };
        let h = s.heroes()[0];
        let li = *doors(&s, LinkKind::BuildingDoor).iter().find(|&&i| s.nav.as_ref().unwrap().links[i].stop == 1).unwrap();
        let (a, b) = (s.nav.as_ref().unwrap().links[li].a, s.nav.as_ref().unwrap().links[li].b);
        for d in doors(&s, LinkKind::BuildingDoor) {
            set_flags(&mut s, d, if d == li { [false, locked, false, false] } else { [true; 4] });
        }
        let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard && !n.ranged && s.door_user_of(n.sprite) == DoorUser::Soldier).unwrap();
        let gs = s.ai.npcs[g].sprite;
        for k in 0..s.ai.npcs.len() {
            let sp = s.ai.npcs[k].sprite;
            s.ai.set_lock(sp, crate::ai::LockOwner::Script, k != g);
        }
        s.ai.restore_seek_point_states(&vec![(u64::MAX / 2, true); s.ai.seek_points.len()]);
        put(&mut s, h, li, 1);
        put(&mut s, gs, li, 0);
        s.ai.perception = true;
        let dir = crate::anim::dir_from_vector(b.pos.0 - a.pos.0, b.pos.1 - a.pos.1);
        // The spot lies a little before the door, the door straight ahead of it.
        let nav = s.nav.as_ref().unwrap();
        let off = crate::actions::items::dir_offset((dir + 8) & 15, 30.0);
        let spot = nav.areas[a.area].nearest_free((a.pos.0 + off.0, a.pos.1 + off.1), nav.half, 8).unwrap();
        let dir = crate::anim::dir_from_vector(a.pos.0 - spot.0, a.pos.1 - spot.1);
        let mut ai = std::mem::take(&mut s.ai);
        ai.start_seek_search_dir(&mut s, g, spot, 0.0, flags, Some(dir), 1);
        s.ai = ai;
        let (mut went_in, mut attacked) = (false, false);
        for t in 1..=900 {
            s.step(t);
            went_in |= s.sprites[gs].motion.as_deref().unwrap().climb.inside;
            if s.ai.npcs[g].main == main_state::ATTACKING {
                attacked = true;
                break;
            }
        }
        assert_eq!((went_in, attacked), (found, found), "flags {flags:#x} locked {locked} sub {}", sub::name(s.ai.npcs[g].sub));
        if found {
            for c in [h, gs] {
                assert!(!s.sprites[c].hidden, "out of the house");
                assert_eq!(s.sprites[c].motion.as_deref().unwrap().area, Some(a.area));
            }
            assert_eq!(s.ai.npcs[g].target, Some(h));
        }
    }
}

/// A soldier and an officer hear a whistle. The soldier sees the officer and waits for orders `(1, 0x12)`; the
/// officer looks round, calls him, points, and the soldier searches the spot and reports back.
#[test]
fn officer_sends_the_soldier_who_asks_him() {
    use crate::ai::dispatch as d;
    use crate::actions::{Heard, HeardKind};
    let Some(mut s) = scene("H01_Lin_VL", &["RobinHood"]) else { return };
    // Robin out of everybody's sight.
    s.ai.perception = true;
    let robin = s.heroes()[0];
    s.ai.set_invisible(robin, true);
    let nav = s.nav.clone().unwrap();
    // Flat ground: a noise has no height of its own, so raised listeners hear it badly.
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let foot = |s: &Scene, k: usize| {
        let n = &s.ai.npcs[k];
        n.role == Role::Guard && !n.ranged && s.door_user_of(n.sprite) == DoorUser::Soldier && !s.sprites[n.sprite].hidden
    };
    // A man with 300 px of open ground beside him.
    let (a, at) = (0..s.ai.npcs.len())
        .filter(|&k| foot(&s, k))
        .find_map(|k| {
            let m = s.sprites[s.ai.npcs[k].sprite].motion.as_deref()?;
            let area = m.area?;
            let p = m.pos;
            [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)].into_iter().find_map(|(x, y)| {
                let q = (p.0 + x * 90.0, p.1 + y * 90.0);
                let r = (p.0 + x * 180.0, p.1 + y * 180.0);
                (nav.areas[area].point_free(q, nav.half) && nav.areas[area].segment_free(p, r, nav.half)).then_some((k, (p, q, r)))
            })
        })
        .expect("open ground");
    let b = (0..s.ai.npcs.len()).find(|&k| k != a && foot(&s, k)).unwrap();
    let (sa, sb) = (s.ai.npcs[a].sprite, s.ai.npcs[b].sprite);
    let (area, layer) = { let m = s.sprites[sa].motion.as_deref().unwrap(); (m.area, m.layer) };
    for k in 0..s.ai.npcs.len() {
        let sp = s.ai.npcs[k].sprite;
        s.ai.set_lock(sp, crate::ai::LockOwner::Script, k != a && k != b);
    }
    for (sp, p) in [(sa, at.1), (sb, at.0)] {
        let m = s.sprites[sp].motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer, m.path, m.next) = (p, area, layer, Vec::new(), 0);
        s.sprites[sp].pos = s.sprites[sp].motion.as_deref().unwrap().feet();
    }
    for k in [a, b] {
        let m = s.sprites[s.ai.npcs[k].sprite].motion.as_deref().unwrap();
        let home = (m.pos, m.dir);
        let n = &mut s.ai.npcs[k];
        (n.path, n.posted, n.home, n.main, n.sub, n.until, n.squad) = (None, true, home, main_state::DEFAULT, sub::ONPOST, u64::MAX, Vec::new());
    }
    // Whistled at, the officer only looks `(3, 0x52)`, the soldier is curious.
    s.actions.set_soldier_curiosity(sa, 0);
    s.actions.set_soldier_curiosity(sb, 60);
    // `a` is the officer, `b` the soldier: the soldier, the officer and then the noise in a line.
    s.actions.set_soldier_rank(sa, 1);
    s.actions.set_soldier_rank(sb, 0);
    s.ai.restore_seek_point_states(&vec![(u64::MAX / 2, true); s.ai.seek_points.len()]);
    s.actions.stimuli.heard.push(Heard { pos: at.2, z: 0.0, radius: 400.0, source: usize::MAX, kind: HeardKind::Whistle, to: None });
    let (mut soldier, mut officer) = (Vec::new(), Vec::new());
    for t in 1..=2500 {
        s.step(t);
        for (log, k) in [(&mut officer, a), (&mut soldier, b)] {
            if log.last() != Some(&s.ai.npcs[k].sub) {
                log.push(s.ai.npcs[k].sub);
            }
        }
        if soldier.contains(&d::GIVE_REPORT) && officer.last() == Some(&sub::ONPOST) && soldier.last() == Some(&sub::ONPOST) {
            break;
        }
    }
    let in_order = |log: &[u8], want: &[u8]| {
        let mut it = log.iter();
        assert!(want.iter().all(|w| it.any(|x| x == w)), "{log:x?} lacks {want:x?}; officer {officer:x?} soldier {soldier:x?}");
    };
    in_order(&officer, &[sub::SEEKING_JUST_WATCHING, d::LOOK_FOR_MAN_1, d::CALL_SOLDIER, d::WAIT_FOR_SOLDIER, d::INSTRUCT_SOLDIER, d::WAIT_FOR_INSTRUCTED_SOLDIER, d::GET_REPORT, sub::ONPOST]);
    in_order(&soldier, &[d::ASKING_OFFICER, d::CALLED_BY_OFFICER, d::GO_TO_OFFICER, d::GET_INSTRUCTED, sub::SEEKPOINT, d::RETURN_TO_OFFICER, d::GIVE_REPORT, sub::ONPOST]);
}

/// Real chase into a house: Robin runs through an unlocked house door while chased by a guard > 20 px
/// behind. The guard must preserve the lost-enemy house search and follow him inside, bringing both out
/// to fight.
#[test]
fn chased_hero_fleeing_into_house_is_searched_for_indoors() {
    let Some(mut s) = scene("H01_Lin_VL", &["RobinHood"]) else { return };
    let h = s.heroes()[0];
    let li = *doors(&s, LinkKind::BuildingDoor).iter().find(|&&i| s.nav.as_ref().unwrap().links[i].stop == 1).unwrap();
    let (a, b) = (s.nav.as_ref().unwrap().links[li].a, s.nav.as_ref().unwrap().links[li].b);
    for d in doors(&s, LinkKind::BuildingDoor) {
        set_flags(&mut s, d, if d == li { [false; 4] } else { [true; 4] });
    }
    let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard && !n.ranged && s.door_user_of(n.sprite) == DoorUser::Soldier).unwrap();
    let gs = s.ai.npcs[g].sprite;
    for k in 0..s.ai.npcs.len() {
        let sp = s.ai.npcs[k].sprite;
        s.ai.set_lock(sp, crate::ai::LockOwner::Script, k != g);
    }
    s.ai.restore_seek_point_states(&vec![(u64::MAX / 2, true); s.ai.seek_points.len()]);
    // Place Robin just outside the door and the guard ~80 px behind him, already chasing.
    let nav = s.nav.clone().unwrap();
    let into_dir = crate::anim::dir_from_vector(b.pos.0 - a.pos.0, b.pos.1 - a.pos.1);
    let back = crate::actions::items::dir_offset((into_dir + 8) & 15, 70.0);
    let gpos = nav.areas[a.area].nearest_free((a.pos.0 + back.0, a.pos.1 + back.1), nav.half, 24).unwrap();
    put(&mut s, h, li, 0);
    put(&mut s, gs, li, 0);
    {
        let m = s.sprites[gs].motion.as_deref_mut().unwrap();
        m.pos = gpos;
        s.sprites[gs].pos = m.feet();
    }
    s.ai.perception = true;
    {
        let n = &mut s.ai.npcs[g];
        (n.main, n.sub, n.target, n.last_seen, n.lost) = (main_state::ATTACKING, sub::RUNNING_TO_ENEMY, Some(h), a.pos, 0);
    }
    assert_eq!(s.order_move_into(&[h], b.area, b.pos, true), 1);
    let (mut robin_in, mut guard_in, mut fought_out) = (false, false, false);
    for t in 1..=1200 {
        s.step(t);
        if s.sprites[h].motion.as_deref().unwrap().climb.inside {
            robin_in = true;
        }
        if s.sprites[gs].motion.as_deref().unwrap().climb.inside {
            guard_in = true;
        }
        if robin_in && guard_in && !s.sprites[h].hidden && !s.sprites[gs].hidden && s.ai.npcs[g].main == main_state::ATTACKING {
            fought_out = true;
            break;
        }
    }
    assert!(robin_in, "Robin entered the house");
    assert!(guard_in, "chasing guard searched inside the house (sub={})", sub::name(s.ai.npcs[g].sub));
    assert!(fought_out, "guard found Robin inside and pulled him out");
}

/// A posted guard who ends a search inside a house must still walk out to his outside post even if his
/// post happens to lie within 4 px of the interior node's 2D coordinates.
#[test]
fn posted_guard_inside_house_walks_out_on_resume() {
    let Some(mut s) = scene("H01_Lin_VL", &["RobinHood"]) else { return };
    let li = *doors(&s, LinkKind::BuildingDoor).iter().find(|&&i| s.nav.as_ref().unwrap().links[i].stop == 1).unwrap();
    let (a, b) = (s.nav.as_ref().unwrap().links[li].a, s.nav.as_ref().unwrap().links[li].b);
    set_flags(&mut s, li, [false; 4]);
    let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard && !n.ranged && s.door_user_of(n.sprite) == DoorUser::Soldier).unwrap();
    let gs = s.ai.npcs[g].sprite;
    for k in 0..s.ai.npcs.len() {
        let sp = s.ai.npcs[k].sprite;
        s.ai.set_lock(sp, crate::ai::LockOwner::Script, k != g);
    }
    put(&mut s, gs, li, 1);
    // Home is outside (doorway `a.pos` or interior 2D coords), within 4 px of `b.pos` in 2D.
    {
        let n = &mut s.ai.npcs[g];
        (n.path, n.posted, n.home, n.main, n.sub, n.until) = (None, true, (b.pos, 0), main_state::WONDERING, sub::WONDERING_WATCHING, 5);
    }
    // Wait: make sure `home` resolves to the outside area `a.area`, even though `dist(b.pos, home) <= 4.0`.
    let nav = s.nav.clone().unwrap();
    let near_out = nav.areas[a.area].nearest_free(b.pos, nav.half, 32).unwrap();
    s.ai.npcs[g].home.0 = near_out;
    // Put guard's interior pos within 3 px of `near_out` to hit the `dist <= 4.0` edge case.
    s.sprites[gs].motion.as_deref_mut().unwrap().pos = near_out;
    s.sprites[gs].pos = s.sprites[gs].motion.as_deref().unwrap().feet();
    for t in 1..=500 {
        s.step(t);
    }
    let m = s.sprites[gs].motion.as_deref().unwrap();
    assert!(!m.climb.inside && !s.sprites[gs].hidden, "guard stayed inside the house on post");
}

/// Lock picking: clicking the hero's own position cancels the pick and returns him to idle (not stuck in
/// anim 239); damage restarts the pick after the hit reaction; KO cancels it; and a full scene save/load
/// mid-pick finishes unlocking the door and walks him inside.
#[test]
fn lock_pick_handles_inplace_order_damage_ko_and_save_load() {
    let Some(mut s) = scene("S01_Not_VL", &["RobinHood", "Friar Tuck"]) else { return };
    s.ai.enabled = false;
    let tuck = s.heroes().into_iter().find(|&h| s.actions.heroes.contains_key(&h) && s.door_user_of(h) == PICKER).unwrap();
    let li = *doors(&s, LinkKind::BuildingDoor).iter().find(|&&i| s.nav.as_ref().unwrap().links[i].stop == 1).unwrap();
    let house = s.nav.as_ref().unwrap().links[li].b.area;
    for d in doors(&s, LinkKind::BuildingDoor) {
        if s.nav.as_ref().unwrap().links[d].b.area == house {
            set_flags(&mut s, d, [true, true, true, d == li]);
        }
    }
    put(&mut s, tuck, li, 0);
    let far = s.nav.as_ref().unwrap().links[li].b;

    // 1) In-place click while picking: cancels pick, clears at_link, leaves anim 239.
    assert_eq!(s.order_move_into(&[tuck], far.area, far.pos, false), 1);
    let mut t = 0u64;
    while s.sprites[tuck].anim != 239 {
        t += 1;
        assert!(t < 200);
        s.step(t);
    }
    let here = s.sprites[tuck].motion.as_deref().unwrap().pos;
    let here_area = s.sprites[tuck].motion.as_deref().unwrap().area.unwrap();
    s.order_move_into(&[tuck], here_area, here, false);
    t += 1;
    s.step(t);
    let m = s.sprites[tuck].motion.as_deref().unwrap();
    assert!(m.climb.pick.is_none(), "pick cancelled by in-place order");
    assert!(m.climb.at_link.is_none(), "at_link cleared by in-place order");
    assert_ne!(s.sprites[tuck].anim, 239, "hero must not stay frozen in pick-lock anim 239");
    assert!(s.nav.as_ref().unwrap().is_door_lockpickable(li), "door still locked");

    // 2) Non-lethal damage mid-pick: hit reaction plays, then pick resumes and unlocks.
    assert_eq!(s.order_move_into(&[tuck], far.area, far.pos, false), 1);
    let start = t;
    while s.sprites[tuck].anim != 239 {
        t += 1;
        assert!(t < start + 200);
        s.step(t);
    }
    s.on_hero_hit(tuck, None, crate::actions::Hit { health: 5, ko: 0 });
    assert!(s.sprites[tuck].motion.as_deref().unwrap().climb.pick.is_none());
    for _ in 0..600 {
        t += 1;
        s.step(t);
        if s.sprites[tuck].motion.as_deref().unwrap().climb.inside {
            break;
        }
    }
    assert!(s.sprites[tuck].motion.as_deref().unwrap().climb.inside, "resumed pick and entered after non-lethal hit");
    assert_eq!(s.nav.as_ref().unwrap().links[li].door_flags, [false; 4]);

    // 3) KO mid-pick: pick & at_link cleared, door stays locked.
    set_flags(&mut s, li, [true, true, true, true]);
    put(&mut s, tuck, li, 0);
    assert_eq!(s.order_move_into(&[tuck], far.area, far.pos, false), 1);
    let start = t;
    while s.sprites[tuck].anim != 239 {
        t += 1;
        assert!(t < start + 200);
        s.step(t);
    }
    s.on_hero_hit(tuck, None, crate::actions::Hit { health: 0, ko: 400 });
    t += 1;
    s.step(t);
    let m = s.sprites[tuck].motion.as_deref().unwrap();
    assert!(m.climb.pick.is_none() && m.climb.at_link.is_none(), "KO clears pick and at_link");
    assert!(s.nav.as_ref().unwrap().is_door_lockpickable(li), "door stays locked on KO");

    // 4) Save and load mid-pick: restored hero finishes unlocking the door and enters the house.
    let team: Vec<String> = ["RobinHood", "Friar Tuck"].iter().map(|t| t.to_string()).collect();
    let mut s2 = scene("S01_Not_VL", &["RobinHood", "Friar Tuck"]).unwrap();
    s2.ai.enabled = false;
    let tuck2 = s2.heroes().into_iter().find(|&h| s2.actions.heroes.contains_key(&h) && s2.door_user_of(h) == PICKER).unwrap();
    for d in doors(&s2, LinkKind::BuildingDoor) {
        if s2.nav.as_ref().unwrap().links[d].b.area == house {
            set_flags(&mut s2, d, [true, true, true, d == li]);
        }
    }
    put(&mut s2, tuck2, li, 0);
    assert_eq!(s2.order_move_into(&[tuck2], far.area, far.pos, false), 1);
    let mut t2 = 0u64;
    while s2.sprites[tuck2].motion.as_deref().and_then(|m| m.climb.pick).is_none_or(|p| p.elapsed < 5) {
        t2 += 1;
        assert!(t2 < 200);
        s2.step(t2);
    }
    let header = crate::save::SaveHeader {
        version: crate::save::SAVE_VERSION,
        mission_name: "S01_Not_VL".into(),
        mission_title: "S01".into(),
        timestamp_secs: 0,
        sim_tick: t2,
        difficulty: crate::ui::Difficulty::default(),
        in_campaign: false,
    };
    let blob = crate::save::encode_mission_save_with_team(&header, &crate::save::SessionState::default(), &s2, None, &team).unwrap();
    let decoded = crate::save::decode_mission_save(&blob).unwrap();
    let mut loaded = scene("S01_Not_VL", &["RobinHood", "Friar Tuck"]).unwrap();
    decoded.restore(&mut loaded, None).unwrap();
    assert!(loaded.sprites[tuck2].motion.as_deref().unwrap().climb.pick.is_some());
    for _ in 0..600 {
        t2 += 1;
        loaded.step(t2);
        if loaded.sprites[tuck2].motion.as_deref().unwrap().climb.inside {
            break;
        }
    }
    assert!(loaded.sprites[tuck2].motion.as_deref().unwrap().climb.inside, "reloaded picker unlocked and entered");
    assert_eq!(loaded.nav.as_ref().unwrap().links[li].door_flags, [false; 4]);
}

fn place_at(s: &mut Scene, i: usize, pos: (f32, f32), area: usize, layer: u16) {
    let sp = &mut s.sprites[i];
    sp.hidden = false;
    let m = sp.motion.as_deref_mut().unwrap();
    m.pos = pos;
    m.area = Some(area);
    m.layer = layer;
    m.path.clear();
    m.next = 0;
    m.climb = Default::default();
}

/// C4 (`S02_Lei_MP`, Leicester building 18 gates 25 & 26): after freeing Will Scarlet, a plain
/// click on the sacristy secret-passage door takes the selected merry men straight through to the
/// southeast exit instead of leaving them hidden inside the building interior.
#[test]
fn s02_sacristy_secret_door_takes_merry_men_through() {
    use crate::script::ScriptRuntime;

    let Some(gd) = crate::gamedata::test_game_data() else { return };
    let mut s = Scene::load_with_team(&gd, "S02_Lei_MP", Some(&["RobinHood".into()])).unwrap();
    let mut rt = ScriptRuntime::load(&gd, &s).unwrap().unwrap();
    rt.popup_auto_close = Some(1);
    rt.start(&s);
    rt.apply(&mut s);
    // Run PostInitialize on tick 1 (deactivates & PC-locks gates 25 and 26).
    s.step(1);
    rt.tick(&mut s);
    rt.apply(&mut s);

    // Gates 25 (SE city) and 26 (sacristy) start deactivated & PC-locked.
    let l25 = s.nav.as_ref().unwrap().door_links[25].expect("gate 25 link");
    let l26 = s.nav.as_ref().unwrap().door_links[26].expect("gate 26 link");
    assert!(!s.nav.as_ref().unwrap().links[l26].trigger_active);

    // Move Robin into Prison_800001ba (area 62, layer 2, inside polygon) to free Will Scarlet.
    let robin = s.heroes()[0];
    let prison_area = s.nav.as_ref().unwrap().resolve((255.0, 1045.0), Some(2), 32).unwrap().0;
    place_at(&mut s, robin, (255.0, 1045.0), prison_area, 2);
    for t in 2..=15 {
        s.step(t);
        rt.tick(&mut s);
        rt.apply(&mut s);
    }
    let open_pc = DoorUser::Pc { pick: false };
    assert!(
        s.nav.as_ref().unwrap().links[l25].trigger_active
            && s.nav.as_ref().unwrap().is_link_open(l25, open_pc)
    );
    assert!(
        s.nav.as_ref().unwrap().links[l26].trigger_active
            && s.nav.as_ref().unwrap().is_link_open(l26, open_pc)
    );

    // Place Robin and Will in the sacristy near gate 26 (1501, 797) and click gate 26.
    let will = s
        .heroes()
        .into_iter()
        .find(|&h| s.sprites[h].label.starts_with("WillScarlet"))
        .expect("Will Scarlet active");
    let sacristy_area = s.nav.as_ref().unwrap().links[l26].a.area;
    let sacristy_layer = s.nav.as_ref().unwrap().areas[sacristy_area].layer;
    place_at(&mut s, robin, (1450.0, 820.0), sacristy_area, sacristy_layer);
    place_at(&mut s, will, (1470.0, 835.0), sacristy_area, sacristy_layer);
    let clicked = s.door_at((1505.0, 770.0));
    assert_eq!(clicked, Some(l26), "clicking the sacristy door polygon picks gate 26");
    let moved = s.order_through_door(&[robin, will], l26, true);
    assert_eq!(moved, 2, "both Robin and Will must receive a through-passage order");

    for t in 11..=400 {
        s.step(t);
    }
    let exit_a = s.nav.as_ref().unwrap().links[l25].a;
    for h in [robin, will] {
        let sp = &s.sprites[h];
        let m = sp.motion.as_deref().unwrap();
        assert!(!sp.hidden && !m.climb.inside, "{} must emerge outside, not stay hidden inside", sp.label);
        assert_eq!(m.area, Some(exit_a.area), "{} must emerge in the SE exit area", sp.label);
        let d = (m.pos.0 - exit_a.pos.0).hypot(m.pos.1 - exit_a.pos.1);
        assert!(d < 80.0, "{} emerged too far from gate 25: dist={d}", sp.label);
    }
}

/// C7 (`sherwood.rhp` + `sherwood.scb`): the stream water is blocked in `STAT`, the fallen tree
/// trunk at `(1396..1556, 392..486)` is a walkable crossing onto the east bank, and crossing into
/// `Zone_de_deployement_8000002d` bounces heroes back via `SendAway` only when no mission is chosen.
#[test]
fn sherwood_stream_blocked_except_fallen_trunk_crossing() {
    use crate::script::ScriptRuntime;

    let Some(gd) = crate::gamedata::test_game_data() else { return };
    let mut s = Scene::load_with_team(&gd, "Sherwood", Some(&["RobinHood".into()])).unwrap();
    let nav = s.nav.as_ref().unwrap();
    // Stream water north of the fallen trunk is outside the walkable STAT polygon.
    assert!(!nav.areas[0].contains((1415.0, 380.0)), "stream water must be blocked in STAT");
    // The fallen trunk itself is walkable and connects west bank (1376, 486) to east bank (1624, 336).
    assert!(nav.areas[0].contains((1480.0, 440.0)), "fallen trunk midpoint must be walkable");
    let path = nav.find_path(0, (1376.0, 486.0), 0, (1624.0, 336.0));
    assert!(path.is_some(), "pathfinder must route across the fallen trunk");

    // Walk Robin across the fallen trunk with no mission chosen -> Zone_de_deployement SendAway.
    let mut rt = ScriptRuntime::load(&gd, &s).unwrap().unwrap();
    rt.host.hq.in_hq = true;
    rt.host.hq.chosen = 0;
    rt.host.hq.band_profiles = vec![0];
    rt.start(&s);
    rt.apply(&mut s);

    let robin = s.heroes()[0];
    place_at(&mut s, robin, (1376.0, 486.0), 0, 0);
    assert_eq!(s.order_move(&[robin], (1624.0, 336.0), true), 1);
    let mut crossed = false;
    for t in 1..=350 {
        s.step(t);
        rt.tick(&mut s);
        rt.apply(&mut s);
        if s.feet_of(robin).0 > 1545.0 {
            crossed = true;
        }
    }
    assert!(crossed, "Robin must cross the fallen trunk onto the east bank");
    // With no mission chosen (#172 == 0), SendAway sends Robin back to GULP point 10 (1376, 486).
    let back = s.feet_of(robin);
    assert!(back.0 < 1450.0, "with no mission chosen, SendAway returns Robin west of the log (got {back:?})");

    // With a mission chosen, Robin crosses and stays in the deployment zone (joins next mission team).
    let mut s2 = Scene::load_with_team(&gd, "Sherwood", Some(&["RobinHood".into()])).unwrap();
    let mut rt2 = ScriptRuntime::load(&gd, &s2).unwrap().unwrap();
    let chosen = crate::campaign::id_value("HB");
    rt2.host.hq.in_hq = true;
    rt2.host.hq.chosen = chosen;
    rt2.host.campaign_current = chosen;
    rt2.host.hq.hq_method = 5;
    rt2.host.hq.band_profiles = vec![0];
    rt2.start(&s2);
    rt2.apply(&mut s2);
    let robin2 = s2.heroes()[0];
    place_at(&mut s2, robin2, (1376.0, 486.0), 0, 0);
    assert_eq!(s2.order_move(&[robin2], (1624.0, 336.0), true), 1);
    for t in 1..=250 {
        s2.step(t);
        rt2.tick(&mut s2);
        rt2.apply(&mut s2);
    }
    let east = s2.feet_of(robin2);
    assert!(east.0 > 1550.0, "with a mission chosen, Robin stays across the stream (got {east:?})");
    assert!(rt2.host.hq.team.contains(&0), "crossing into Zone_de_deployement adds Robin to the team");
}
