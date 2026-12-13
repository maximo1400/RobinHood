//! Beggar disguise and spy tests on real mission data (skipped without the game files).

use super::*;
use crate::ai::{Role, main_state, sub};
use crate::anim::dir_from_vector;
use crate::gamedata::test_game_data;
use crate::scene::Scene;
use crate::script::ScriptRuntime;

/// Nottingham with Stuteley (item 18 in his third slot) and city guards.
const STUTELEY_MISSION: &str = "H02_Not_EC";
/// Nottingham with Lady Marian (item 15) and blipped city actors.
const MARIAN_MISSION: &str = "H09_Not_VL";

fn hero_named(s: &Scene, stem: &str) -> Option<usize> {
    s.heroes().into_iter().find(|&h| s.actions.heroes.get(&h).and_then(|x| x.stats.as_ref()).is_some_and(|st| st.rhs == stem))
}

fn slot_of(s: &Scene, h: usize, item: u32) -> usize {
    s.actions.heroes[&h].stats.as_ref().unwrap().slots.iter().position(|&i| i == item).expect("item in a slot")
}

/// Put sprite `i` on the walkable point nearest `p`, facing `dir`.
fn put(s: &mut Scene, i: usize, p: (f32, f32), dir: u8) -> bool {
    let Some((area, pos)) = s.nav.as_ref().and_then(|n| n.resolve(p, None, 48)) else { return false };
    let layer = s.nav.as_ref().unwrap().areas[area].layer;
    let sp = &mut s.sprites[i];
    let a = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    m.path.clear();
    m.next = 0;
    (m.pos, m.area, m.layer, m.dir) = (pos, Some(area), layer, dir);
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    sp.sort_y = sp.pos.1;
    true
}

fn run(s: &mut Scene, t: &mut u64, max: u64, h: usize, mut done: impl FnMut(&Scene) -> bool) -> Vec<u16> {
    let mut seq = Vec::new();
    for _ in 0..max {
        *t += 1;
        s.step(*t);
        let a = s.sprites[h].anim;
        if seq.last() != Some(&a) {
            seq.push(a);
        }
        if done(s) {
            break;
        }
    }
    seq
}

#[test]
fn stuteley_puts_on_and_takes_off_the_beggar_disguise() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, STUTELEY_MISSION).unwrap();
    s.ai.enabled = false;
    let h = hero_named(&s, "Stuteley").expect("Stuteley in H02");
    let order = s.slot_order(h, slot_of(&s, h, ITEM_BEGGAR));
    assert_eq!(order, Some(Order::Disguise));
    assert!(Order::Disguise.on_self());
    let mut t = 0;
    s.order_action(h, Order::Disguise, h).expect("disguise");
    assert!(s.disguise_changing(h) && !s.is_disguised(h));
    let seq = run(&mut s, &mut t, 40, h, |s| s.is_disguised(h));
    assert!(s.is_disguised(h), "posture 0x14 after 246: {seq:?}");
    assert_eq!(seq, vec![anims::DISGUISE_ON, anims::BEG], "246, then posture 0x14's idle 242");
    assert!(t >= 16, "246 lasts 16 ticks (t = {t})");
    // Sitting still: stays disguised, begging (order 242 loops).
    run(&mut s, &mut t, 50, h, |_| false);
    assert!(s.is_disguised(h));
    assert_eq!(s.sprites[h].anim, anims::BEG);
    // The item again takes it off (element 0x62 → 247).
    s.order_action(h, Order::Disguise, h).expect("undisguise");
    let seq = run(&mut s, &mut t, 40, h, |s| !s.actions.disguise.heroes.contains_key(&h));
    assert!(!s.actions.disguise.heroes.contains_key(&h), "{seq:?}");
    assert_eq!(seq.first(), Some(&anims::DISGUISE_OFF));
    // Others cannot use it.
    let robin = hero_named(&s, "RobinHood").unwrap();
    assert!(s.can_disguise(robin).is_err());
}

#[test]
fn moving_takes_the_disguise_off_first() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, STUTELEY_MISSION).unwrap();
    s.ai.enabled = false;
    let h = hero_named(&s, "Stuteley").unwrap();
    let mut t = 0;
    s.order_action(h, Order::Disguise, h).unwrap();
    run(&mut s, &mut t, 40, h, |s| s.is_disguised(h));
    let start = s.feet_of(h);
    let (area, goal) = {
        let nav = s.nav.as_ref().unwrap();
        let m = s.sprites[h].motion.as_deref().unwrap();
        let a = m.area.unwrap();
        (a, nav.areas[a].nearest_free((start.0 + 60.0, start.1), nav.half, 24).unwrap())
    };
    assert_eq!(s.order_move_into(&[h], area, goal, false), 1);
    let seq = run(&mut s, &mut t, 200, h, |s| s.sprites[h].motion.as_deref().is_some_and(|m| !m.is_moving()) && !s.actions.disguise.heroes.contains_key(&h) && s.feet_of(h) != start);
    assert_eq!(seq.first(), Some(&anims::DISGUISE_OFF), "gets up first: {seq:?}");
    assert!(!s.is_disguised(h));
    let end = s.feet_of(h);
    assert!((end.0 - start.0).hypot(end.1 - start.1) > 20.0, "then walks: {start:?} -> {end:?}");
}

/// A QuickAction `[Move, …]` given to a disguised Stuteley waits for the walk the disguise deferred
/// (247, then the walk) before the next order (review R26 P2-1).
#[test]
fn quick_action_waits_for_the_walk_a_disguise_defers() {
    use crate::actions::quick::{QuickActions, QuickCommand};
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, STUTELEY_MISSION).unwrap();
    s.ai.enabled = false;
    let h = hero_named(&s, "Stuteley").unwrap();
    let mut t = 0;
    s.order_action(h, Order::Disguise, h).unwrap();
    run(&mut s, &mut t, 40, h, |s| s.is_disguised(h));
    let start = s.feet_of(h);
    let goal = {
        let nav = s.nav.as_ref().unwrap();
        let a = s.sprites[h].motion.as_deref().unwrap().area.unwrap();
        nav.areas[a].nearest_free((start.0 + 60.0, start.1), nav.half, 24).unwrap()
    };
    let mut q = QuickActions::default();
    q.plan_slot(0);
    q.plan(QuickCommand::Move { hero: h, target: goal, run: false });
    q.plan(QuickCommand::Crouch { hero: h, crouch: true });
    assert!(q.launch(h, 0, |_| true));
    let first = q.next(&s);
    assert_eq!(first, vec![QuickCommand::Move { hero: h, target: goal, run: false }]);
    assert_eq!(s.order_move(&[h], goal, false), 1);
    assert!(s.hero_transitioning(h), "247 holds the walk");
    let mut second = None;
    for _ in 0..300 {
        t += 1;
        s.step(t);
        if let Some(c) = q.next(&s).pop() {
            second = Some(c);
            break;
        }
    }
    assert_eq!(second, Some(QuickCommand::Crouch { hero: h, crouch: true }));
    let end = s.feet_of(h);
    assert!((end.0 - goal.0).hypot(end.1 - goal.1) < 12.0, "walked to the goal first: {end:?} vs {goal:?}");
}

/// A posted guard 80 px from Stuteley, facing him; the other heroes are hidden.
fn guard_and_stuteley() -> Option<(Scene, usize, usize)> {
    let gd = test_game_data()?;
    let mut s = Scene::load(&gd, STUTELEY_MISSION).ok()?;
    let h = hero_named(&s, "Stuteley")?;
    for o in s.heroes() {
        if o != h {
            s.sprites[o].hidden = true;
        }
    }
    s.ai.enabled = true;
    s.ai.perception = true;
    let g = (0..s.ai.npcs.len()).find(|&k| {
        let sp = s.ai.npcs[k].sprite;
        s.ai.npcs[k].role == Role::Guard && !s.sprites[sp].hidden && s.sprites[sp].motion.is_some()
    })?;
    let gs = s.ai.npcs[g].sprite;
    s.set_blipped(gs, false);
    let gp = s.feet_of(gs);
    let dir = s.sprites[gs].motion.as_deref().unwrap().dir;
    let n = &mut s.ai.npcs[g];
    (n.posted, n.home, n.main, n.sub, n.until, n.path, n.head) = (true, (gp, dir), main_state::DEFAULT, sub::ONPOST, u64::MAX, None, 0.0);
    Some((s, g, h))
}

fn place_in_front(s: &mut Scene, g: usize, h: usize, d: f32) {
    let gs = s.ai.npcs[g].sprite;
    let gp = s.feet_of(gs);
    let dir = s.sprites[gs].motion.as_deref().unwrap().dir;
    let (fx, fy) = crate::anim::dir_vector(dir);
    let p = (gp.0 + fx * d, gp.1 + fy * d);
    assert!(put(s, h, p, dir_from_vector(-fx, -fy)), "walkable spot in front of the guard");
}

fn meter_after(s: &mut Scene, g: usize, t: &mut u64, ticks: u64) -> f32 {
    let mut peak: f32 = 0.0;
    for _ in 0..ticks {
        *t += 1;
        s.step(*t);
        peak = peak.max(s.ai.npcs[g].meter);
        if s.ai.npcs[g].main != main_state::DEFAULT {
            return f32::INFINITY;
        }
    }
    peak
}

#[test]
fn guards_ignore_the_disguise_unless_they_saw_the_change() {
    // Control: undisguised Stuteley in view fills the meter.
    let Some((mut s, g, h)) = guard_and_stuteley() else { return };
    let gs = s.ai.npcs[g].sprite;
    place_in_front(&mut s, g, h, 80.0);
    let mut t = 0;
    assert!(s.ai.visibility(&s, g, h) > 0.0, "the guard sees Stuteley");
    assert!(meter_after(&mut s, g, &mut t, 60) > 0.0, "undisguised: noticed");

    // Disguised out of sight, then put in front of the guard: ignored.
    let Some((mut s, g, h)) = guard_and_stuteley() else { return };
    let gp = s.feet_of(gs);
    let mut t = 0;
    let far = [(900.0, 0.0), (-900.0, 0.0), (0.0, 900.0), (0.0, -900.0)]
        .into_iter()
        .find(|&(dx, dy)| put(&mut s, h, (gp.0 + dx, gp.1 + dy), 0) && s.ai.visibility(&s, g, h) == 0.0);
    assert!(far.is_some(), "a spot out of the guard's sight");
    s.order_action(h, Order::Disguise, h).unwrap();
    run(&mut s, &mut t, 40, h, |s| s.is_disguised(h));
    assert!(s.is_disguised(h));
    assert!(!s.disguise_witnessed(gs, h));
    place_in_front(&mut s, g, h, 80.0);
    assert!(s.ai.visibility(&s, g, h) > 0.0, "in plain view");
    assert_eq!(meter_after(&mut s, g, &mut t, 200), 0.0, "disguised: ignored");

    // Disguising in front of him: he saw the change and keeps seeing Stuteley.
    let Some((mut s, g, h)) = guard_and_stuteley() else { return };
    place_in_front(&mut s, g, h, 80.0);
    let mut t = 0;
    s.order_action(h, Order::Disguise, h).unwrap();
    run(&mut s, &mut t, 40, h, |s| s.is_disguised(h));
    assert!(s.disguise_witnessed(gs, h), "0xf6 seen: flag +0x7e4");
    assert!(meter_after(&mut s, g, &mut t, 60) > 0.0, "witness still notices him");
}

#[test]
fn intel_searcher_inspects_and_unmasks_a_disguised_hero() {
    let Some((mut s, g, h)) = guard_and_stuteley() else { return };
    let gs = s.ai.npcs[g].sprite;
    let mut t = 0;
    let gp = s.feet_of(gs);
    let far = [(900.0, 0.0), (-900.0, 0.0), (0.0, 900.0), (0.0, -900.0)]
        .into_iter()
        .find(|&(dx, dy)| put(&mut s, h, (gp.0 + dx, gp.1 + dy), 0) && s.ai.visibility(&s, g, h) == 0.0);
    assert!(far.is_some());
    s.order_action(h, Order::Disguise, h).unwrap();
    run(&mut s, &mut t, 40, h, |s| s.is_disguised(h));
    place_in_front(&mut s, g, h, 70.0);
    if s.soldier_intel(gs) < crate::ai::SEEK_INTEL_BEGGAR_MIN {
        return; // the first guard of H02 is expected to be clever enough; skip otherwise
    }
    let mut ai = std::mem::take(&mut s.ai);
    ai.start_seek_search_with_flags(&mut s, g, gp, crate::ai::BODY_SEARCH_RADIUS, crate::ai::SEEK_FLAG_DEFAULT, t);
    s.ai = ai;
    let (mut identify_from, mut unmasked) = (None, None);
    for _ in 0..600 {
        t += 1;
        s.step(t);
        let n = &s.ai.npcs[g];
        if n.sub == sub::SEEKPOINT_IDENTIFYING_BEGGAR_1 && identify_from.is_none() {
            identify_from = Some(t);
        }
        if identify_from.is_some() && n.sub != sub::SEEKPOINT_IDENTIFYING_BEGGAR_1 {
            unmasked = Some(t);
            break;
        }
    }
    let (a, b) = (identify_from.expect("the searcher looks at the disguised hero"), unmasked.expect("and stops looking"));
    assert!(b - a >= IDENTIFY_DISGUISED_TICKS, "100-tick look ({a}..{b})");
    assert!(s.disguise_witnessed(gs, h), "seen through");
    assert!(s.ai.npcs[g].main > main_state::DEFAULT, "reacts to him");
}

fn step_sim(s: &mut Scene, rt: &mut Option<ScriptRuntime>, t: u64) {
    s.step(t);
    if let Some(r) = rt.as_mut() {
        while r.tick <= t {
            r.tick(s);
        }
    }
}

#[test]
fn marian_listens_unblips_and_fires_a_listenable_target() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MARIAN_MISSION).unwrap();
    let mut rt = ScriptRuntime::load(&gd, &s).unwrap();
    if let Some(r) = rt.as_mut() {
        r.popup_auto_close = Some(5);
        r.start(&s);
    }
    s.ai.enabled = false;
    let h = hero_named(&s, "LadyMarian").expect("Marian in H09");
    // Let the startup script (de)activate its targets first.
    step_sim(&mut s, &mut rt, 1);
    assert_eq!(s.slot_order(h, slot_of(&s, h, ITEM_SPY)), Some(Order::Spy));
    // No shipped mission flags a target listenable: flag one and stand Marian 200 px from it.
    let k = (0..s.world.targets.targets.len())
        .find(|&k| {
            let t = &s.world.targets.targets[k];
            let p = (f32::from(t.x), f32::from(t.y));
            t.active && [(200.0, 0.0), (-200.0, 0.0), (0.0, 120.0), (0.0, -120.0)].into_iter().any(|(dx, dy)| s.nav.as_ref().unwrap().resolve((p.0 + dx, p.1 + dy), None, 24).is_some())
        })
        .expect("a target in H09 with walkable ground near it");
    let tpos = (f32::from(s.world.targets.targets[k].x), f32::from(s.world.targets.targets[k].y));
    let placed = [(200.0, 0.0), (-200.0, 0.0), (0.0, 120.0), (0.0, -120.0)].into_iter().any(|(dx, dy)| put(&mut s, h, (tpos.0 + dx, tpos.1 + dy), 0));
    assert!(placed);
    let hp = s.ai.point3(&s, h);
    let flags = s.world.targets.targets[k].flags;
    s.world.targets.set_flags(k, flags | crate::world::targets::TARGET_FLAG_LISTENABLE);
    let tp = {
        let t = &s.world.targets.targets[k];
        match t.sprite {
            Some(sp) => s.ai.point3(&s, sp),
            None => [f32::from(t.x), f32::from(t.y), 0.0],
        }
    };
    assert!(crate::ai::perception::within_listen(hp, tp, LISTEN_RANGE), "target within 750 px");
    // Blipped actors 600..750 iso px away (beyond hero sight 600) are revealed by the listen only.
    let blipped_in: Vec<usize> = rt
        .as_ref()
        .map(|r| {
            r.host
                .world
                .entities
                .iter()
                .enumerate()
                .filter(|(_, e)| e.blipped && e.present() && e.sprite.is_some())
                .filter(|(_, e)| {
                    let p = s.ai.point3(&s, e.sprite.unwrap());
                    crate::ai::perception::within_listen(hp, p, LISTEN_RANGE) && !crate::ai::perception::within_listen(hp, p, 620.0)
                })
                .map(|(i, _)| i)
                .collect()
        })
        .unwrap_or_default();
    assert!(rt.is_none() || !blipped_in.is_empty(), "blipped actors 620..750 px from Marian");
    let mut t = 1;
    s.order_action(h, Order::Spy, h).expect("spy");
    let mut seq = Vec::new();
    let mut heard = false;
    for _ in 0..120 {
        t += 1;
        s.step(t);
        heard |= s.world.targets.events.iter().any(|e| matches!(e, crate::world::TargetEvent::Listen { target, hero } if *target == k && *hero == h));
        if let Some(r) = rt.as_mut() {
            while r.tick <= t {
                r.tick(&mut s);
            }
        }
        let a = s.sprites[h].anim;
        if seq.last() != Some(&a) {
            seq.push(a);
        }
        if !s.is_spying(h) {
            break;
        }
    }
    assert!(!s.is_spying(h), "listen over: {seq:?}");
    assert_eq!(&seq[..3], &[anims::LISTEN_DOWN, anims::LISTEN, anims::LISTEN_UP], "{seq:?}");
    assert!(heard, "a listenable target within 750 px fires ActivatedByListenable");
    assert_eq!(s.world.targets.targets[k].flags & crate::world::targets::TARGET_FLAG_LISTENABLE, 0, "one-shot");
    if let Some(r) = rt.as_ref() {
        for &e in &blipped_in {
            assert!(!r.host.world.entities[e].blipped, "actor {e} revealed by the listen");
        }
    }
}

#[test]
fn disguise_and_listen_survive_save_and_load() {
    use crate::save::{SAVE_VERSION, SaveHeader, SessionState, decode_mission_save, encode_mission_save};
    let Some(gd) = test_game_data() else { return };
    let encode = |s: &Scene, t: u64| {
        let hdr = SaveHeader {
            version: SAVE_VERSION,
            mission_name: s.mission_name.clone(),
            mission_title: s.mission_name.clone(),
            timestamp_secs: 0,
            sim_tick: t,
            in_campaign: false,
            difficulty: crate::ui::Difficulty::Medium,
        };
        encode_mission_save(&hdr, &SessionState { sim_tick: t, ..Default::default() }, s, None).unwrap()
    };
    for (mission, stem, order, ticks) in [(STUTELEY_MISSION, "Stuteley", Order::Disguise, 30), ("Sherwood", "LadyMarian", Order::Spy, 20)] {
        let mut a = Scene::load(&gd, mission).unwrap();
        a.ai.enabled = false;
        let h = hero_named(&a, stem).unwrap();
        let mut t = 0;
        a.order_action(h, order, h).unwrap();
        for _ in 0..ticks {
            t += 1;
            a.step(t);
        }
        a.note_disguise_witness(1, h);
        assert!(a.actions.disguise != Disguises::default(), "{mission}: state to save");
        let bytes = encode(&a, t);
        let mut b = Scene::load(&gd, mission).unwrap();
        b.ai.enabled = false;
        decode_mission_save(&bytes).unwrap().restore(&mut b, None).unwrap();
        assert_eq!(b.actions.disguise, a.actions.disguise, "{mission}");
        for _ in 0..40 {
            t += 1;
            a.step(t);
            b.step(t);
        }
        assert_eq!(b.actions.disguise, a.actions.disguise, "{mission}: same afterwards");
        assert_eq!(encode(&a, t), encode(&b, t), "{mission}: identical saves");
    }
}

/// Civilian `OILE` `wealth` (`+0x4f0`, `Game.exe` `0x4705f3`) loads into both `Npc::money` and
/// `ScriptRuntime`'s `Entity::money` on real missions.
#[test]
fn civilian_wealth_loads_from_oile() {
    let Some(gd) = test_game_data() else { return };
    for mission in ["Emb02_FoC_MK", "H07_Not_MK"] {
        let s = Scene::load(&gd, mission).unwrap();
        let rich_npcs: Vec<(usize, i32)> = s
            .actions
            .npcs
            .iter()
            .filter(|(_, n)| n.is_civilian && n.money >= ALMS_MIN_MONEY)
            .map(|(&sp, n)| (sp, n.money))
            .collect();
        assert!(!rich_npcs.is_empty(), "{mission}: expected rich OILE civilian (wealth >= {ALMS_MIN_MONEY})");
        if let Some(rt) = ScriptRuntime::load(&gd, &s).ok().flatten() {
            for (sp, money) in rich_npcs {
                let e = rt
                    .host
                    .world
                    .entities
                    .iter()
                    .find(|e| e.sprite == Some(sp))
                    .expect("script entity for civilian");
                assert_eq!(e.money, money, "{mission}: script entity money matches OILE wealth");
            }
        }
    }
}

/// Walking `npc` from `from` to `to` (both in the same area) by setting a single-step `Mover` path.
fn walk_npc(s: &mut Scene, npc: usize, from: (f32, f32), to: (f32, f32)) {
    let dir = dir_from_vector(to.0 - from.0, to.1 - from.1);
    assert!(put(s, npc, from, dir), "place npc at {from:?}");
    let area = s.sprites[npc].motion.as_deref().unwrap().area.unwrap();
    let nav = s.nav.as_ref().unwrap();
    let path = nav.find_path(area, from, area, to).expect("path for npc");
    assert!(!path.is_empty(), "non-empty path for npc");
    let m = s.sprites[npc].motion.as_deref_mut().unwrap();
    m.path = path;
    m.next = 0;
    m.running = false;
    m.dir = dir;
}

/// `FUN_004a0670` → `FUN_0048e670` / `FUN_0048e870`: a disguised Stuteley in anim 242 gets 10-coin
/// alms from moving non-witness civilians with purse >= 200 walking in front of him, once per
/// civilian; dropped coins can be picked up by heroes for +10 gold.
#[test]
fn beggar_receives_alms_from_rich_passing_civilian_and_hero_collects_coin() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, STUTELEY_MISSION).unwrap();
    s.ai.enabled = false;
    let h = hero_named(&s, "Stuteley").expect("Stuteley");
    let robin = hero_named(&s, "RobinHood").expect("RobinHood");
    let civ = s
        .actions
        .npcs
        .iter()
        .find(|&(sp, n)| n.is_civilian && !n.down() && s.sprites[*sp].motion.is_some())
        .map(|(&sp, _)| sp)
        .expect("civilian with motion");
    let soldier = s
        .actions
        .npcs
        .iter()
        .find(|&(sp, n)| !n.is_civilian && !n.down() && s.sprites[*sp].motion.is_some())
        .map(|(&sp, _)| sp)
        .expect("soldier with motion");

    // Pick an open point on Stuteley's starting area with walkable room East and West.
    let base = s.feet_of(h);
    let area = s.sprites[h].motion.as_deref().unwrap().area.unwrap();
    let nav = s.nav.as_ref().unwrap();
    let east_from = nav.areas[area].nearest_free((base.0 + 35.0, base.1), nav.half, 32).unwrap();
    let east_to = nav.areas[area].nearest_free((base.0 + 90.0, base.1), nav.half, 32).unwrap();
    let west_from = nav.areas[area].nearest_free((base.0 - 35.0, base.1), nav.half, 32).unwrap();
    let west_to = nav.areas[area].nearest_free((base.0 - 90.0, base.1), nav.half, 32).unwrap();
    let face_east = dir_from_vector(east_from.0 - base.0, east_from.1 - base.1);
    assert!(put(&mut s, h, base, face_east));

    let mut t = 0u64;
    s.order_action(h, Order::Disguise, h).unwrap();
    run(&mut s, &mut t, 40, h, |s| s.is_disguised(h));
    assert_eq!(s.sprites[h].anim, anims::BEG);

    // 1. Poor civilian (< 200): no alms.
    s.actions.npcs.get_mut(&civ).unwrap().money = ALMS_MIN_MONEY - 1;
    walk_npc(&mut s, civ, east_from, east_to);
    run(&mut s, &mut t, 5, h, |_| false);
    assert!(s.actions.disguise.alms_given.is_empty(), "purse < 200 must not give alms");

    // 2. Rich but stationary civilian: no alms.
    s.actions.npcs.get_mut(&civ).unwrap().money = 250;
    assert!(put(&mut s, civ, east_from, face_east));
    s.actions.npcs.get_mut(&civ).unwrap().vel = (0.0, 0.0);
    run(&mut s, &mut t, 5, h, |_| false);
    assert!(s.actions.disguise.alms_given.is_empty(), "stationary civilian must not give alms");

    // 3. Rich moving soldier: no alms (`type & 0x1f == 0x14`).
    s.actions.npcs.get_mut(&soldier).unwrap().money = 500;
    walk_npc(&mut s, soldier, east_from, east_to);
    run(&mut s, &mut t, 5, h, |_| false);
    assert!(s.actions.disguise.alms_given.is_empty(), "soldier must not give alms");

    // 4. Rich moving civilian behind Stuteley: no alms.
    if dir_from_vector(west_from.0 - base.0, west_from.1 - base.1) != face_east {
        walk_npc(&mut s, civ, west_from, west_to);
        run(&mut s, &mut t, 5, h, |_| false);
        assert!(s.actions.disguise.alms_given.is_empty(), "civilian behind beggar must not give alms");
    }

    // 5. Rich moving witness civilian: no alms (`+0x7e4`).
    s.note_disguise_witness(civ, h);
    walk_npc(&mut s, civ, east_from, east_to);
    run(&mut s, &mut t, 5, h, |_| false);
    assert!(s.actions.disguise.alms_given.is_empty(), "disguise witness must not give alms");
    s.actions.disguise.witnesses.remove(&(civ, h));

    // 6. Eligible rich moving civilian in front of Stuteley: pays 10 and drops a coin.
    s.actions.npcs.get_mut(&civ).unwrap().money = 250;
    walk_npc(&mut s, civ, east_from, east_to);
    run(&mut s, &mut t, 25, h, |s| !s.actions.items.coins.is_empty());
    assert!(s.actions.disguise.alms_given.contains(&civ), "alms_given recorded");
    assert_eq!(s.actions.npcs[&civ].money, 240, "civilian paid 10 gold");
    assert_eq!(s.actions.items.coins.len(), 1, "one alms coin landed");
    assert!(s.actions.items.coins[0].beggar_ignored, "alms coin has +0xfc set");

    // Does not give a second time even if walking past again.
    walk_npc(&mut s, civ, east_from, east_to);
    run(&mut s, &mut t, 15, h, |_| false);
    assert_eq!(s.actions.npcs[&civ].money, 240, "civilian only gives alms once");
    assert_eq!(s.actions.items.coins.len(), 1);

    // 7. Hero picks up the dropped coin bonus for +10 gold.
    let coin_sp = s.actions.items.coins[0].sprite;
    let coin_bonus = s
        .world
        .bonuses
        .bonuses
        .iter()
        .position(|b| !b.collected && b.sprite == Some(coin_sp))
        .expect("dynamic bonus for alms coin");
    let coin_pos = s.actions.items.coins[0].pos;
    let purse_before = s.actions.purse;
    assert!(put(&mut s, robin, coin_pos, 0));
    assert!(s.order_collect_bonus(robin, coin_bonus), "hero collects alms coin");
    // He has it at the key frame of order 126, 18 ticks in (`0x49795b`) [bin + data].
    let from = s.actions.now;
    for k in 1..=30 {
        s.step(from + k);
    }
    assert_eq!(s.actions.purse, purse_before + items::COIN_VALUE);
    assert!(s.actions.items.coins.is_empty(), "coin removed from ground");
    assert!(s.sprites[coin_sp].hidden, "coin sprite hidden after pickup");
}

/// `FUN_004a06e0`: entering beggar disguise sets `+0xfc` (`beggar_ignored`) on coins within 100 px
/// so guards ignore them (`0x489b30`), while leaving distant coins visible; leaving disguise clears
/// `+0xfc` so guards notice the coins again.
#[test]
fn beggar_disguise_flags_nearby_coins_for_guards_and_clears_on_exit() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, STUTELEY_MISSION).unwrap();
    let h = hero_named(&s, "Stuteley").expect("Stuteley");
    let base = s.feet_of(h);
    let area = s.sprites[h].motion.as_deref().unwrap().area.unwrap();
    let (near_pos, g_pos) = {
        let nav = s.nav.as_ref().unwrap();
        let near = nav.areas[area].nearest_free((base.0 + 30.0, base.1), nav.half, 24).unwrap();
        let g = nav.areas[area].nearest_free((near.0 + 45.0, near.1), nav.half, 32).unwrap();
        (near, g)
    };
    let far_pos = (base.0 + 160.0, base.1);

    // Spawn two ground coins: one within 100 px of Stuteley, one beyond 100 px.
    let near_coin = s.take_prop(items::Prop::Coin).expect("near coin");
    s.show_prop(near_coin, items::PROP_LYING, 0, near_pos, 0.0, true);
    s.actions.items.coins.push(items::Placed {
        sprite: near_coin,
        pos: near_pos,
        beggar_ignored: false,
    });
    let far_coin = s.take_prop(items::Prop::Coin).expect("far coin");
    s.show_prop(far_coin, items::PROP_LYING, 0, far_pos, 0.0, true);
    s.actions.items.coins.push(items::Placed {
        sprite: far_coin,
        pos: far_pos,
        beggar_ignored: false,
    });

    // Place a guard looking straight at `near_coin`, keeping him paused until Stuteley is disguised.
    let g_idx = (0..s.ai.npcs.len())
        .find(|&i| s.ai.npcs[i].role == Role::Guard && !s.npc_disabled(s.ai.npcs[i].sprite))
        .expect("guard");
    let g_sp = s.ai.npcs[g_idx].sprite;
    let g_dir = dir_from_vector(near_pos.0 - g_pos.0, near_pos.1 - g_pos.1);
    assert!(put(&mut s, g_sp, g_pos, g_dir));
    s.ai.enabled = false;

    // Enter beggar disguise (246 → 242).
    let mut t = 0u64;
    s.order_action(h, Order::Disguise, h).unwrap();
    run(&mut s, &mut t, 40, h, |s| s.is_disguised(h));
    assert!(
        s.actions.items.coins.iter().find(|c| c.sprite == near_coin).unwrap().beggar_ignored,
        "coin within 100 px flagged"
    );
    assert!(
        !s.actions.items.coins.iter().find(|c| c.sprite == far_coin).unwrap().beggar_ignored,
        "coin beyond 100 px not flagged"
    );
    assert!(!s.seen_items().iter().any(|&(_, sp, _)| sp == near_coin));
    assert!(s.seen_items().iter().any(|&(_, sp, _)| sp == far_coin));

    // Enable AI for this guard alone (lock all others, hide other heroes and far coin):
    // guard ignores both disguised Stuteley and `near_coin`.
    for oh in s.heroes() {
        if oh != h {
            s.sprites[oh].hidden = true;
        }
    }
    for i in 0..s.ai.npcs.len() {
        s.ai.npcs[i].locked = i != g_idx;
    }
    s.actions.items.coins.retain(|c| c.sprite == near_coin);
    s.ai.npcs[g_idx].main = main_state::DEFAULT;
    s.ai.npcs[g_idx].sub = sub::ONPOST;
    s.ai.npcs[g_idx].until = u64::MAX;
    s.ai.enabled = true;
    for _ in 0..24 {
        t += 1;
        s.step(t);
    }
    assert_eq!(s.ai.npcs[g_idx].main, main_state::DEFAULT, "guard ignored beggar's coin");

    // Leave disguise (247 finishes): `FUN_004a06e0(0)` clears +0xfc and guard notices the coin.
    s.order_action(h, Order::Disguise, h).unwrap();
    run(&mut s, &mut t, 40, h, |s| !s.actions.disguise.heroes.contains_key(&h));
    assert!(
        !s.actions.items.coins.iter().find(|c| c.sprite == near_coin).unwrap().beggar_ignored,
        "leaving disguise clears +0xfc"
    );
    assert!(s.seen_items().iter().any(|&(_, sp, _)| sp == near_coin));
    // Move Stuteley out of sight so the guard reacts to the coin rather than Stuteley.
    s.sprites[h].hidden = true;
    let mut noticed = false;
    for _ in 0..24 {
        t += 1;
        s.step(t);
        if s.ai.npcs[g_idx].sub == sub::MONEY_REACTIONTIME
            || s.ai.npcs[g_idx].sub == sub::APPROACHING_MONEY
            || !s.item_present(near_coin)
        {
            noticed = true;
            break;
        }
    }
    assert!(noticed, "guard noticed coin once Stuteley left disguise");
}

/// Alms state (`alms_given`, dropped coin `+0xfc`, dynamic bonus, civilian money) survives
/// mission save and load identically.
#[test]
fn alms_coins_and_flags_survive_save_and_load() {
    use crate::save::{SAVE_VERSION, SaveHeader, SessionState, decode_mission_save, encode_mission_save};
    let Some(gd) = test_game_data() else { return };
    let encode = |s: &Scene, t: u64| {
        let hdr = SaveHeader {
            version: SAVE_VERSION,
            mission_name: s.mission_name.clone(),
            mission_title: s.mission_name.clone(),
            timestamp_secs: 0,
            sim_tick: t,
            in_campaign: false,
            difficulty: crate::ui::Difficulty::Medium,
        };
        encode_mission_save(&hdr, &SessionState { sim_tick: t, ..Default::default() }, s, None).unwrap()
    };
    let mut a = Scene::load(&gd, STUTELEY_MISSION).unwrap();
    a.ai.enabled = false;
    let h = hero_named(&a, "Stuteley").unwrap();
    let civ = a
        .actions
        .npcs
        .iter()
        .find(|&(sp, n)| n.is_civilian && !n.down() && a.sprites[*sp].motion.is_some())
        .map(|(&sp, _)| sp)
        .unwrap();
    let base = a.feet_of(h);
    let area = a.sprites[h].motion.as_deref().unwrap().area.unwrap();
    let nav = a.nav.as_ref().unwrap();
    let east_from = nav.areas[area].nearest_free((base.0 + 35.0, base.1), nav.half, 32).unwrap();
    let east_to = nav.areas[area].nearest_free((base.0 + 90.0, base.1), nav.half, 32).unwrap();
    let face_east = dir_from_vector(east_from.0 - base.0, east_from.1 - base.1);
    assert!(put(&mut a, h, base, face_east));
    let mut t = 0u64;
    a.order_action(h, Order::Disguise, h).unwrap();
    run(&mut a, &mut t, 40, h, |s| s.is_disguised(h));
    a.actions.npcs.get_mut(&civ).unwrap().money = 300;
    walk_npc(&mut a, civ, east_from, east_to);
    run(&mut a, &mut t, 25, h, |s| !s.actions.items.coins.is_empty());
    assert_eq!(a.actions.items.coins.len(), 1);
    assert!(a.actions.items.coins[0].beggar_ignored);

    let bytes = encode(&a, t);
    let mut b = Scene::load(&gd, STUTELEY_MISSION).unwrap();
    b.ai.enabled = false;
    decode_mission_save(&bytes).unwrap().restore(&mut b, None).unwrap();
    assert_eq!(b.actions.disguise, a.actions.disguise);
    assert_eq!(b.actions.items.coins, a.actions.items.coins);
    assert_eq!(b.actions.npcs[&civ].money, 290);
    assert_eq!(b.world.bonuses.bonuses.len(), a.world.bonuses.bonuses.len());
    assert_eq!(encode(&a, t), encode(&b, t));
}
