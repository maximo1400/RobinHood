//! Sword fights, bodies and ranged soldiers on the shipped data (skipped when `game/` is missing).

use super::sword::{self, StrikeCtx, SwordProfile};
use super::tests::{MISSION, hero, place_near, run, soldier};
use super::*;
use crate::ai::{AiEvent, Role, sub};
use crate::gamedata::test_game_data;

fn strike_anim(a: u16) -> bool {
    sword::strike_of_anim(a).is_some()
}

#[test]
fn punch_retargets_a_moving_target_and_player_movement_cancels() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let h = hero(&s, "LittleJohn");
    let v = soldier(&s, 2);
    let started = [90.0, -90.0, 70.0, -70.0].into_iter().any(|dx| {
        place_near(&mut s, h, v, dx);
        s.order_action(h, Order::Punch, v).is_ok() && s.actions.heroes[&h].busy()
    });
    assert!(started, "could not start a walk-in punch");
    s.drain_action_events();
    for t in 2..=6 {
        s.step(t);
    }
    let p = s.feet_of(v);
    let away = if s.feet_of(h).0 >= p.0 { -40.0 } else { 40.0 };
    let sp = &mut s.sprites[v];
    let anchor = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    m.pos = (p.0 + away, p.1);
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - anchor.0 as i32, sp.pos.1 - anchor.1 as i32);
    sp.sort_y = sp.pos.1;
    let mut t = 6;
    let mut seen = vec![vec![]];
    for _ in 0..500 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if s.is_down(v) {
            break;
        }
    }
    assert!(
        matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })),
        "hero gave up after target moved: hero={:?} target={:?} busy={} mover={:?} events={:?}",
        s.feet_of(h),
        s.feet_of(v),
        s.actions.heroes[&h].busy(),
        s.sprites[h].motion.as_deref().map(|m| (
            m.pos,
            m.is_moving(),
            m.path.last().map(|p| p.pos)
        )),
        s.drain_action_events()
    );
    assert!(seen[0].contains(&ids::PUNCH));

    let v2 = soldier(&s, 3);
    let started = [90.0, -90.0, 70.0, -70.0].into_iter().any(|dx| {
        place_near(&mut s, h, v2, dx);
        s.order_action(h, Order::Punch, v2).is_ok() && s.actions.heroes[&h].busy()
    });
    assert!(started, "could not start second walk-in punch");
    s.drain_action_events();
    let p = s.feet_of(h);
    let moved = [50.0, -50.0]
        .into_iter()
        .any(|dx| s.order_move(&[h], (p.0 + dx, p.1), false) > 0);
    assert!(moved, "could not replace attack with a move");
    let mut t = s.actions.now;
    run(&mut s, &mut t, 30, &[h], &mut seen);
    assert_eq!(s.npc_state(v2), Some(NpcState::Active));
    assert!(
        s.drain_action_events()
            .iter()
            .any(|e| matches!(e, ActionEvent::Cancelled { hero, .. } if *hero == h))
    );
}

#[test]
fn distant_shot_walks_into_range_before_playing_the_bow_attack() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let h = hero(&s, "RobinHood");
    let hero_mover = s.sprites[h].motion.as_deref().unwrap();
    let nav = s.nav.as_ref().unwrap();
    let v = s
        .actions
        .npcs
        .iter()
        .filter(|(_, n)| !n.down())
        .filter_map(|(&i, _)| {
            let mover = s.sprites[i].motion.as_deref()?;
            // Out of bow range = the `bow_dist` metric (`Scene::target_in_bow_range`, R43).
            let distance = bow_dist(hero_mover.pos, mover.pos);
            (distance >= s.shoot_range_at(h, i)
                && nav
                    .find_path(hero_mover.area?, hero_mover.pos, mover.area?, mover.pos)
                    .is_some())
            .then_some((distance, i))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i)| i)
        .expect("mission has no reachable target beyond bow range");
    assert!(!s.target_in_bow_range(h, v));
    let preview = s.shoot_walk_stop(h, v).expect("reachable clear firing spot");
    s.order_action(h, Order::Shoot, v).unwrap();
    assert!(
        s.actions.heroes[&h].busy(),
        "far shot was ignored instead of walking into range"
    );
    assert!(
        matches!(s.actions.heroes[&h].steps.front(), Some(Step::Approach { target, .. }) if *target == v)
    );

    let mut t = 0;
    let mut seen = vec![vec![]];
    let mut shot = false;
    for _ in 0..800 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        shot |= s.drain_action_events().iter().any(
            |e| matches!(e, ActionEvent::ArrowShot { by, target, .. } if *by == h && *target == v),
        );
        if shot {
            break;
        }
    }
    assert!(shot, "bow never fired after approaching");
    assert!(
        seen[0].contains(&ids::BOW_DRAW)
            && (seen[0].contains(&ids::BOW_SHOOT) || seen[0].contains(&ids::BOW_SHOOT_ARC)),
        "{:?}",
        seen[0]
    );
    // The bow uses 1.33 for y, not the steeper walking metric.
    assert!(s.target_in_bow_range(h, v));
    assert!(bow_dist(s.feet_of(h), preview) < 1., "stopped at {:?}, preview {preview:?}", s.feet_of(h));
    assert!(bow_dist(s.feet_of(h), s.feet_of(v)) > 0.95 * s.shoot_range_at(h, v));
}

#[test]
fn punch_retries_if_target_leaves_reach_during_the_animation() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let h = hero(&s, "LittleJohn");
    let v = soldier(&s, 4);
    place_near(&mut s, h, v, 20.0);
    s.order_action(h, Order::Punch, v).unwrap();
    let mut t = 0;
    let mut seen = vec![vec![]];
    for _ in 0..100 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if seen[0].contains(&ids::PUNCH) {
            break;
        }
    }
    assert!(seen[0].contains(&ids::PUNCH));
    let p = s.feet_of(v);
    let sp = &mut s.sprites[v];
    let anchor = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    m.pos = (p.0 - 50.0, p.1);
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - anchor.0 as i32, sp.pos.1 - anchor.1 as i32);
    sp.sort_y = sp.pos.1;
    for _ in 0..600 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if s.is_down(v) {
            break;
        }
    }
    assert!(
        matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })),
        "punch did not reacquire the fleeing target"
    );
    assert!(
        seen[0].iter().filter(|&&a| a == ids::PUNCH).count() >= 2,
        "{:?}",
        seen[0]
    );
}

#[test]
fn sword_profiles_and_resolution() {
    let Some(gd) = test_game_data() else { return };
    let d = gd.read(&["DATA", "Configuration", "profile.cpf"]).unwrap();
    let st = Stats::parse(&d).unwrap();
    assert_eq!(st.swords.len(), 27);
    // Profile numbers are 1-based (`FUN_0047ab00(number - 1)`): Robin (forest) 1 → record 0, Robin
    // in town 2 → record 1, Will 4 → record 3 (sweeps of type 6), a sword soldier 15 → record 14.
    assert_eq!(st.pc("RobinHood").unwrap().sword, 1);
    assert_eq!(st.pc("RobinTown").unwrap().sword, 2);
    assert_eq!(st.pc("WillScarlet").unwrap().sword, 4);
    assert_eq!(st.soldier_sword(6), Some(15));
    assert_eq!(sword_index(Some(1), st.swords.len()), Some(0));
    assert_eq!(sword_index(Some(0), st.swords.len()), None);
    let robin = &st.swords[1];
    assert_eq!(robin.dist, [25, 50, 70, 150]);
    assert_eq!(
        (robin.strikes[1].damage, robin.strikes[1].reach_max),
        (50, 70)
    );
    assert!(st.swords[3].strikes[7].kind == 6 && st.swords[3].strikes[8].side == 1);
    // Every strike action maps to a slot and back.
    for a in 67..=75 {
        assert_eq!(
            sword::anim_of_strike(sword::strike_of_anim(a).unwrap()),
            Some(a)
        );
    }
    // A soldier (profile 15: front / back parry 30) turns a frontal blow when the roll is ≤ 30.
    let soldier: &SwordProfile = &st.swords[15];
    let ctx = StrikeCtx {
        slot: 1,
        attack_dir: 4,
        victim_dir: 4,
        from_above: false,
        victim_crouched: false,
        pc_skill: Some(0),
    };
    let o = sword::resolve(robin, Some(soldier), ctx, || 30);
    assert!(o.parried && o.health == 0);
    let o = sword::resolve(robin, Some(soldier), ctx, || 31);
    assert_eq!((o.health, o.ko, o.parried), (50, 0, false));
    // From the side (sector 2..5: +0x10 = 0) it always lands.
    let o = sword::resolve(
        robin,
        Some(soldier),
        StrikeCtx {
            attack_dir: 8,
            ..ctx
        },
        || 1,
    );
    assert_eq!(o.health, 50);
    // A crouched victim is only reached by the low strikes 0xc / 0xd.
    assert!(
        sword::resolve(
            robin,
            Some(soldier),
            StrikeCtx {
                victim_crouched: true,
                ..ctx
            },
            || 99
        )
        .missed
    );
}

/// Robin attacks an alerted soldier with the sword; the soldier fights back (strikes 67..75, hit
/// reactions 40) until one of them is down.
#[test]
fn sword_fight_robin_vs_soldier() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let h = hero(&s, "RobinHood");
    let v = soldier(&s, 2);
    place_near(&mut s, h, v, 45.0);
    let g = s.ai.npc_of(v).unwrap();
    // The soldier has spotted Robin and attacks; Robin answers once the soldier has swung.
    let hp = s.feet_of(h);
    let n = &mut s.ai.npcs[g];
    (
        n.locked,
        n.locks,
        n.target,
        n.main,
        n.sub,
        n.lost,
        n.last_seen,
    ) = (false, 0, Some(h), 4, sub::RUNNING_TO_ENEMY, 0, hp);
    let mut t = 1;
    let mut seen = vec![vec![], vec![]];
    let (mut by_hero, mut by_soldier, mut swordfight) = (0, 0, false);
    for _ in 0..1500 {
        run(&mut s, &mut t, 1, &[h, v], &mut seen);
        swordfight |= s.ai.npcs[g].sub == sub::SWORDFIGHT;
        for e in s.drain_action_events() {
            if let ActionEvent::Strike { by, .. } = e {
                if by == h {
                    by_hero += 1;
                } else if by == v {
                    by_soldier += 1;
                }
            }
        }
        if s.is_down(h) || s.is_down(v) {
            break;
        }
        if by_soldier > 0 && !s.actions.heroes[&h].busy() && s.can_order(h, Order::Sword, v).is_ok()
        {
            s.order_action(h, Order::Sword, v).unwrap();
        }
    }
    assert!(
        s.is_down(h) || s.is_down(v),
        "nobody went down: hero {:?} soldier {:?}",
        s.actions.heroes[&h].health,
        s.actions.npcs[&v].health
    );
    assert!(
        by_hero > 0 && by_soldier > 0,
        "strikes: hero {by_hero}, soldier {by_soldier}"
    );
    assert!(swordfight, "soldier never entered SWORDFIGHT");
    assert!(
        seen[0].iter().any(|&a| strike_anim(a)),
        "hero anims {:?}",
        seen[0]
    );
    assert!(
        seen[1].iter().any(|&a| strike_anim(a)),
        "soldier anims {:?}",
        seen[1]
    );
    let loser = if s.is_down(v) { 1 } else { 0 };
    let last = *seen[loser].last().unwrap();
    assert!(
        [ids::HIT_DEAD, ids::FALL_KO].contains(&last),
        "loser ends in {last}: {:?}",
        seen[loser]
    );
    assert!(seen[loser].contains(&ids::HIT) || seen[loser].len() > 2);
}

/// A guard sees a knocked-out comrade, runs to him, kneels and wakes him, and raises the alarm.
#[test]
fn guard_finds_body_and_raises_the_alarm() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let body = soldier(&s, 3);
    let guard = soldier(&s, 4);
    s.on_npc_hit(
        body,
        None,
        Hit {
            health: 0,
            ko: 1000,
        },
    );
    let g = s.ai.npc_of(guard).unwrap();
    // The guard stands 90..120 px from the body on a connected walk area, facing it.
    let bp = s.feet_of(body);
    let b_area = s.sprites[body].motion.as_deref().and_then(|m| m.area).unwrap();
    let b_layer = s.sprites[body].motion.as_deref().map_or(0, |m| m.layer);
    let (gp, g_area, g_layer) = [
        (120.0, 0.0),
        (-120.0, 0.0),
        (0.0, 90.0),
        (0.0, -90.0),
        (80.0, 0.0),
        (-80.0, 0.0),
    ]
    .into_iter()
    .find_map(|(dx, dy)| {
        let nav = s.nav.as_ref()?;
        let cand = (bp.0 + dx, bp.1 + dy);
        let (a, p) = nav.resolve(cand, Some(b_layer), 16)?;
        // On the body's own walk area: a spot 120 px away behind a wall can be a long walk
        // round (H02: through a building from area 2).
        if ground_dist(p, bp) >= 60.0
            && a == b_area
            && nav
                .find_path_caps(a, p, b_area, bp, crate::nav::Caps::NPC)
                .is_some()
        {
            Some((p, Some(a), nav.areas[a].layer))
        } else {
            None
        }
    })
    .expect("reachable spot near body for guard");
    let dir = anim::dir_from_vector(bp.0 - gp.0, bp.1 - gp.1);
    {
        let sp = &mut s.sprites[guard];
        let a = sp.object().anchor;
        let m = sp.motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer, m.dir) = (gp, g_area, g_layer, dir);
        m.path.clear();
        m.next = 0;
        sp.pos = m.feet();
        sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    }
    let n = &mut s.ai.npcs[g];
    (n.locked, n.locks, n.sub, n.main, n.posted, n.home) =
        (false, 0, sub::ONPOST, 1, true, (gp, dir));
    n.until = u64::MAX;
    let mut t = 1;
    let (mut subs, mut alert, mut woke) = (vec![], false, false);
    let mut seen = vec![vec![]];
    for _ in 0..600 {
        run(&mut s, &mut t, 1, &[guard], &mut seen);
        let sb = s.ai.npcs[g].sub;
        if subs.last() != Some(&sb) {
            subs.push(sb);
        }
        alert |=
            s.ai.events
                .iter()
                .any(|e| matches!(e, AiEvent::Alert { npc, .. } if *npc == g));
        woke |= s.drain_action_events().iter().any(|e| matches!(e, ActionEvent::Awakened { target, by, .. } if *target == body && *by == guard));
        if alert && woke {
            break;
        }
    }
    let names: Vec<&str> = subs.iter().map(|&x| sub::name(x)).collect();
    assert!(
        subs.contains(&sub::BODY_REACTIONTIME) && subs.contains(&sub::AWAKENING_SLEEPER),
        "{names:?}"
    );
    assert!(woke, "body not woken: {names:?}");
    assert!(alert, "no alarm: {names:?}");
    assert!(
        seen[0].contains(&ids::WAKE_COMRADE),
        "guard anims {:?}",
        seen[0]
    );
    // The woken soldier gets up.
    run(&mut s, &mut t, 40, &[], &mut []);
    assert_eq!(s.npc_state(body), Some(NpcState::Active));
}

/// A crossbowman who has spotted a hero shoots him from range: draw, shoot (arrow), the hero is hit.
#[test]
fn crossbowman_shoots_a_hero() {
    let Some(gd) = test_game_data() else { return };
    let dir = gd.find(&["DATA", "Levels"]).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| {
            e.ok()?
                .file_name()
                .to_str()?
                .strip_suffix(".rhm")
                .map(str::to_string)
        })
        .collect();
    names.sort();
    let mut found = None;
    for m in &names {
        let Ok(s) = Scene::load(&gd, m) else { continue };
        let pick = (0..s.ai.npcs.len()).find(|&i| {
            let n = &s.ai.npcs[i];
            let sp = &s.sprites[n.sprite];
            n.ranged
                && n.role == Role::Guard
                && !sp.hidden
                && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
                && s.actors[n.actor]
                    .rhs
                    .as_deref()
                    .is_some_and(|r| r.to_ascii_lowercase().starts_with("crossbow"))
        });
        if let (Some(g), false) = (pick, s.heroes().is_empty()) {
            found = Some((s, g));
            break;
        }
    }
    let Some((mut s, g)) = found else {
        panic!("no mission with a crossbowman")
    };
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let cb = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    // Out of a mission-start ambush pose (posture 0x15 / 0x16 is unseen).
    if s.ambush_posture(h) {
        s.sprites[h].anim = crate::anim::ids::STAND;
        s.sprites[h].motion.as_deref_mut().unwrap().anim = crate::anim::ids::STAND;
    }
    place_near(&mut s, h, cb, 200.0);
    let hp = s.feet_of(h);
    let n = &mut s.ai.npcs[g];
    (
        n.locked,
        n.locks,
        n.target,
        n.main,
        n.sub,
        n.lost,
        n.last_seen,
    ) = (false, 0, Some(h), 4, sub::RUNNING_TO_ENEMY, 0, hp);
    let mut t = 1;
    let mut seen = vec![vec![]];
    let (mut shot, mut hit) = (false, false);
    for _ in 0..400 {
        run(&mut s, &mut t, 1, &[cb], &mut seen);
        for e in s.drain_action_events() {
            shot |=
                matches!(e, ActionEvent::ArrowShot { by, target, .. } if by == cb && target == h);
            hit |= matches!(e, ActionEvent::Hit { target, source: Some(src), .. } if target == h && src == cb);
        }
        if hit {
            break;
        }
    }
    assert!(
        shot,
        "no shot; anims {:?}, sub {}",
        seen[0],
        sub::name(s.ai.npcs[g].sub)
    );
    assert!(
        seen[0].contains(&ids::BOW_DRAW) && seen[0].contains(&ids::BOW_SHOOT),
        "{:?}",
        seen[0]
    );
    assert!(hit, "arrow missed the hero");
    // Crossbowman direct damage in `profile.cpf` section 2 record 3 (`0x4502e0`, file +0x26) is 20.
    assert_eq!(s.arrow_damage_of(cb), 20);
    assert_eq!(
        s.actions.heroes[&h].health,
        HERO_HEALTH as i32 - s.arrow_damage_of(cb) as i32
    );
}

/// A carrier remains visible to guards and can be attacked while carrying a body.
#[test]
fn guard_sees_and_attacks_hero_carrying_a_body() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let h = hero(&s, "LittleJohn");
    let body = soldier(&s, 0);
    let guard = soldier(&s, 1);
    place_near(&mut s, h, body, 20.0);
    s.order_action(h, Order::Punch, body).unwrap();
    let mut t = 0;
    let mut seen = vec![vec![], vec![]];
    for _ in 0..200 {
        run(&mut s, &mut t, 1, &[h, body], &mut seen);
        if s.is_down(body) {
            break;
        }
    }
    assert!(s.is_down(body), "Little John did not knock out the guard");
    assert_eq!(s.order_context(h, body, false), Ok(Order::Carry));
    s.order_action(h, Order::Carry, body).unwrap();
    run(&mut s, &mut t, 40, &[h, body], &mut seen);
    assert_eq!(s.actions.heroes[&h].carrying, Some(body));
    assert!(!s.hero_down(h));
    assert!(!s.sprites[h].hidden);

    let g = s.ai.npc_of(guard).unwrap();
    let gp = s.feet_of(guard);
    let area = s.sprites[guard].motion.as_deref().unwrap().area.unwrap();
    let layer = s.sprites[guard].motion.as_deref().unwrap().layer;
    let (front, dir) = (0..16)
        .filter_map(|dir| {
            let gm = s.sprites[guard].motion.as_deref_mut()?;
            gm.dir = dir;
            let view = s.ai.view(&s, g);
            let f = view.forward();
            let p = (
                gp.0 + f.0 * 35.0,
                gp.1 + f.1 * 35.0 / crate::ai::perception::Y_STRETCH,
            );
            let hm = s.sprites[h].motion.as_deref_mut()?;
            (hm.pos, hm.area, hm.layer) = (p, Some(area), layer);
            let score = s.ai.visibility(&s, g, h);
            (score > 0.0).then_some((score, p, dir))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, p, dir)| (p, dir))
        .expect("guard has a visible position near its feet");
    let sp = &mut s.sprites[h];
    let anchor = sp.object().anchor;
    let hm = sp.motion.as_deref_mut().unwrap();
    hm.pos = front;
    hm.area = Some(area);
    hm.layer = layer;
    hm.dir = dir;
    sp.pos = hm.feet();
    sp.origin = (sp.pos.0 - anchor.0 as i32, sp.pos.1 - anchor.1 as i32);
    s.sprites[guard].motion.as_deref_mut().unwrap().dir = dir;

    let gp = s.feet_of(guard);
    let n = &mut s.ai.npcs[g];
    (n.locked, n.locks, n.sub, n.main, n.posted, n.home) =
        (false, 0, sub::ONPOST, 1, true, (gp, dir));
    n.until = u64::MAX;
    s.ai.enabled = true;
    let mut detected = false;
    for _ in 0..125 {
        let hm = s.sprites[h].motion.as_deref_mut().unwrap();
        hm.path = vec![crate::nav::PathPoint {
            pos: front,
            area,
            layer,
            link: None,
        }];
        hm.next = 0;
        hm.running = false;
        t += 1;
        s.step(t);
        detected |=
            s.ai.events
                .iter()
                .any(|e| matches!(e, AiEvent::Detected { npc, hero } if *npc == g && *hero == h));
        if detected {
            break;
        }
    }
    assert!(detected, "guard did not see the hero carrying a body");
    assert!(
        s.ai.npcs[g].main == 4 || s.ai.npcs[g].main == 3,
        "guard did not attack or seek: {} / {}",
        s.ai.npcs[g].main,
        sub::name(s.ai.npcs[g].sub)
    );

    let (mut hit, mut dropped) = (false, false);
    for _ in 0..500 {
        t += 1;
        s.step(t);
        for e in s.drain_action_events() {
            hit |= matches!(e, ActionEvent::Hit { target, source: Some(src), .. } if target == h && src == guard);
            dropped |=
                matches!(e, ActionEvent::Dropped { target, by, .. } if target == body && by == h);
        }
        if hit {
            break;
        }
    }
    assert!(hit, "guard never hit the carrier");
    assert!(s.actions.heroes[&h].health < HERO_HEALTH as i32);
    assert!(dropped, "the hit did not drop the carried body");
    assert_eq!(s.actions.heroes[&h].carrying, None);
    assert_eq!(s.actions.npcs[&body].carried_by, None);
    assert_eq!(s.sprites[body].anim, ids::BODY_DROPPED);
}

/// Little John (skill 24) wakes a punched-out Robin with the context action: walk to 40 px, play 189,
/// Robin's KO meter goes to 0 at the key frame and he gets up (49). Robin cannot do it for John.
#[test]
fn hero_revives_a_knocked_out_teammate() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let robin = hero(&s, "RobinHood");
    let john = hero(&s, "LittleJohn");
    let anchor = soldier(&s, 0);
    place_near(&mut s, robin, anchor, 60.0);
    place_near(&mut s, john, anchor, 140.0);
    s.on_hero_hit(robin, None, Hit { health: 0, ko: PUNCH_KO });
    assert!(matches!(s.actions.heroes[&robin].state, Some(NpcState::KnockedOut { .. })));
    // Without help Robin would lie for (80 − 29) × 65 ticks ≈ 2.2 minutes (PC period 64).
    assert_eq!(ko_recovery_ticks(s.actions.heroes[&robin].ko_meter, PC_KO_PERIOD, PC_KO_PERIOD), 3_315);
    assert_eq!(s.can_order(robin, Order::Revive, john), Err("hero is down"));
    assert_eq!(s.can_order(john, Order::Revive, john), Err("cannot revive oneself"));
    assert_eq!(s.order_context(john, robin, false), Ok(Order::Revive));
    s.drain_action_events();
    let mut t = 1;
    let mut seen = vec![vec![], vec![]];
    let mut woke = (false, false);
    for _ in 0..400 {
        run(&mut s, &mut t, 1, &[john, robin], &mut seen);
        for e in s.drain_action_events() {
            woke.0 |= matches!(e, ActionEvent::Awakened { target, by, .. } if target == robin && by == john);
            woke.1 |= matches!(e, ActionEvent::WokeUp { target, .. } if target == robin);
        }
        if woke.1 && !s.actions.heroes[&john].busy() {
            break;
        }
    }
    assert!(woke.0 && woke.1, "not revived: {woke:?} john {:?} robin {:?}", seen[0], seen[1]);
    assert!(seen[0].contains(&ids::WAKE_COMRADE), "john anims {:?}", seen[0]);
    assert!(seen[1].contains(&ids::GET_UP), "robin anims {:?}", seen[1]);
    assert!(!s.hero_down(robin));
    assert!(ground_dist(s.feet_of(john), s.feet_of(robin)) <= REVIVE_REACH + 1.0);

    // Robin has no skill 24: he cannot wake John.
    s.on_hero_hit(john, None, Hit { health: 0, ko: 300 });
    assert!(s.hero_down(john));
    assert_eq!(s.can_order(robin, Order::Revive, john), Err("cannot revive"));
}

/// A guard wakes a knocked-out (and a tied) comrade with anim 189: meter to 0, the body gets up.
#[test]
fn guard_wakes_a_knocked_out_comrade() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let body = soldier(&s, 3);
    let guard = soldier(&s, 4);
    for tied in [false, true] {
        s.on_npc_hit(body, None, Hit { health: 0, ko: 1000 });
        assert!(matches!(s.npc_state(body), Some(NpcState::KnockedOut { .. })));
        s.actions.npcs.get_mut(&body).unwrap().tied = tied;
        place_near(&mut s, guard, body, 30.0);
        assert!(s.npc_kneel(guard, body, true));
        s.drain_action_events();
        let mut t = s.actions.now;
        let mut seen = vec![vec![], vec![]];
        let mut woke = (false, false);
        for _ in 0..200 {
            run(&mut s, &mut t, 1, &[guard, body], &mut seen);
            for e in s.drain_action_events() {
                woke.0 |= matches!(e, ActionEvent::Awakened { target, by, .. } if target == body && by == guard);
                woke.1 |= matches!(e, ActionEvent::WokeUp { target, .. } if target == body);
            }
            if woke.1 && !s.npc_busy(guard) && s.npc_state(body) == Some(NpcState::Active) {
                break;
            }
        }
        assert!(woke.0 && woke.1, "tied={tied}: {woke:?} guard {:?} body {:?}", seen[0], seen[1]);
        assert!(seen[0].contains(&ids::WAKE_COMRADE), "guard anims {:?}", seen[0]);
        assert!(seen[1].contains(&ids::GET_UP), "body anims {:?}", seen[1]);
        assert!(!s.actions.npcs[&body].tied);
        assert_eq!(s.actions.npcs[&body].ko_meter, 0);
        run(&mut s, &mut t, 60, &[], &mut []);
        assert_eq!(s.npc_state(body), Some(NpcState::Active));
    }
}

/// H01_Lin_VL with the AI off, Robin, and a visible "Guard A00" (halberd, profile number 12 → record 11).
fn h01_guard_a00() -> Option<(Scene, usize, usize)> {
    let gd = test_game_data()?;
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    s.ai.enabled = false;
    let h = hero(&s, "RobinHood");
    let g = *s
        .actions
        .npcs
        .keys()
        .filter(|&&i| {
            let sp = &s.sprites[i];
            !sp.hidden
                && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
                && s.actors.iter().any(|a| {
                    a.kind == ActorKind::Soldier
                        && a.type_idx == Some(0)
                        && (a.x as i32, a.y as i32) == sp.pos
                })
        })
        .min()
        .expect("no Guard A00 in H01_Lin_VL");
    Some((s, h, g))
}

/// Guard A00 has damage on his strikes once the 1-based profile number is honoured, and hurts Robin.
#[test]
fn guard_a00_hurts_robin_in_h01() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    assert_eq!(s.actions.npcs[&g].sword, Some(11));
    assert_eq!(s.actions.heroes[&h].sword, Some(0));
    let strikes = s.usable_strikes(g);
    assert!(!strikes.is_empty(), "Guard A00 has no usable strike");
    place_near(&mut s, h, g, 40.0);
    let before = s.actions.heroes[&h].health;
    let (mut t, mut seen) = (1, vec![vec![]]);
    let (mut landed, mut k) = (0, 0);
    for _ in 0..600 {
        if !s.npc_busy(g) && s.npc_strike(g, h, strikes[k % strikes.len()]) {
            k += 1;
        }
        run(&mut s, &mut t, 1, &[g], &mut seen);
        for e in s.drain_action_events() {
            if let ActionEvent::Strike { by, health, ko, .. } = e
                && by == g
                && (health > 0 || ko > 0)
            {
                landed += 1;
            }
        }
        if landed > 0 {
            break;
        }
    }
    assert!(landed > 0, "no damaging strike, anims {:?}", seen[0]);
    let hero = &s.actions.heroes[&h];
    assert!(hero.health < before || hero.ko_meter > 0 || s.is_down(h));
}

/// Against a crouched Robin the guard is offered his normal strikes plus the low strikes 59 / 60
/// (`FUN_00485240(0)` ignores the crouch; each stance turn posts 0x37 / 0x38). A low strike connects
/// (code 0 of `FUN_0047e7d0`) but a crouched victim takes nothing; the same slot at a standing target posts
/// nothing.
#[test]
fn guard_low_strike_reaches_crouched_robin() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    place_near(&mut s, h, g, 40.0);
    let mut t = 1;
    s.order_crouch(h, true).unwrap();
    let mut seen = vec![vec![], vec![]];
    run(&mut s, &mut t, 60, &[h, g], &mut seen);
    assert!(s.crouched(h), "Robin did not crouch: {:?}", seen[0]);
    let all = s.strikes_against(g, h);
    let normal = s.usable_strikes(g);
    assert!(normal.iter().all(|k| all.contains(k)), "{all:?} vs {normal:?}");
    let low: Vec<usize> = all.iter().copied().filter(|k| sword::LOW_STRIKES.contains(k)).collect();
    assert!(!low.is_empty(), "{all:?}");
    s.drain_action_events();
    let before = s.actions.heroes[&h].health;
    assert!(s.npc_strike(g, h, low[0]));
    let mut events = vec![];
    for _ in 0..120 {
        run(&mut s, &mut t, 1, &[h, g], &mut seen);
        events.extend(s.drain_action_events());
        if !s.npc_busy(g) {
            break;
        }
    }
    assert!(
        seen[1].iter().any(|a| sword::LOW_STRIKE_ANIMS.iter().any(|l| l.0 == *a)),
        "guard anims {:?}",
        seen[1]
    );
    let hit = events.iter().find_map(|e| match *e {
        ActionEvent::Strike { by, target, slot, health, ko, .. } if by == g && target == h => {
            Some((slot, health, ko))
        }
        _ => None,
    });
    let (slot, health, ko) = hit.expect("the low strike did not reach Robin");
    assert!(sword::LOW_STRIKES.contains(&slot));
    assert_eq!((health, ko), (0, 0));
    assert_eq!(s.actions.heroes[&h].health, before);
    assert!(s.crouched(h), "a low strike must not floor Robin");
    // Resolution rules: a low strike on a crouched victim connects without effect, a normal strike
    // misses, and a low strike on a standing victim deals 1.
    let p = s.sword_of(g).unwrap().clone();
    let ctx = StrikeCtx {
        slot: 0xc,
        attack_dir: 0,
        victim_dir: 8,
        from_above: false,
        victim_crouched: true,
        pc_skill: None,
    };
    let o = sword::resolve(&p, None, ctx, || 50);
    assert!(o.low_blocked && !o.missed && o.health == 0);
    let o = sword::resolve(&p, None, StrikeCtx { slot: 1, ..ctx }, || 50);
    assert!(o.missed && !o.low_blocked);
    let o = sword::resolve(&p, None, StrikeCtx { victim_crouched: false, ..ctx }, || 50);
    assert_eq!((o.health, o.ko), (1, 0));
}

/// Knock-down strikes (`sword::knocks_down`: types 2 / 4 / 6, slot 9) on the shipped profiles: every melee
/// soldier record has them in slots 7 and 8, the ranged records have none with any effect.
#[test]
fn soldier_profiles_have_knock_down_sweeps() {
    let Some(gd) = test_game_data() else { return };
    let d = gd.read(&["DATA", "Configuration", "profile.cpf"]).unwrap();
    let all = SwordProfile::parse_all(&d).unwrap();
    // Records (number − 1) of the halberd, sword, officer, knight, rider and boss soldiers.
    for r in [11, 13, 14, 15, 16, 17] {
        let p = &all[r];
        assert!(
            sword::knocks_down(p, 7) && sword::knocks_down(p, 8),
            "record {r}: {:?}",
            p.strikes.map(|s| s.kind)
        );
        assert!(!sword::knocks_down(p, 2));
    }
    assert!(sword::knocks_down(&all[16], 0), "knight thrust (type 2)");
    assert!(sword::knocks_down(&all[0], 9) && !sword::knocks_down(&all[0], 0));
}

/// A crouched Robin is not invulnerable: a guard's sweep (slot 7 / 8, type 4) connects without damage
/// but knocks him flat (`FUN_00483d90`: anim 46, posture 3). He is no longer crouched and lies until
/// an order (pseudo-order 283, the get-up partner of 318, is handled by neither dispatcher); S gets him
/// up (103), and the next blow hurts him.
#[test]
fn guard_sweep_floors_crouched_robin() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    place_near(&mut s, h, g, 40.0);
    let mut t = 1;
    s.order_crouch(h, true).unwrap();
    let mut seen = vec![vec![], vec![]];
    run(&mut s, &mut t, 60, &[h, g], &mut seen);
    assert!(s.crouched(h));
    let p = s.sword_of(g).unwrap().clone();
    let sweep = s
        .strikes_against(g, h)
        .into_iter()
        .find(|&k| sword::knocks_down(&p, k))
        .expect("Guard A00 has no knock-down strike");
    s.drain_action_events();
    let before = s.actions.heroes[&h].health;
    let mut floored = false;
    for _ in 0..12 {
        if !s.npc_busy(g) {
            assert!(s.npc_strike(g, h, sweep));
        }
        for _ in 0..120 {
            run(&mut s, &mut t, 1, &[h, g], &mut seen);
            floored |= s.hero_floored(h);
            if !s.npc_busy(g) {
                break;
            }
        }
        if floored {
            break;
        }
        place_near(&mut s, h, g, 40.0);
    }
    let events = s.drain_action_events();
    assert!(floored, "Robin was never floored; anims {:?} events {events:?}", seen[0]);
    assert!(!s.crouched(h));
    assert!(
        seen[0].contains(&ids::KNOCKED_FLAT) || seen[0].contains(&ids::FALL_KO),
        "Robin anims {:?}",
        seen[0]
    );
    let blow = events.iter().find_map(|e| match *e {
        ActionEvent::Strike { by, target, slot, health, ko, .. } if by == g && target == h && slot == sweep => {
            Some((health, ko))
        }
        _ => None,
    });
    assert_eq!(blow, Some((0, 0)), "the sweep itself deals nothing");
    assert_eq!(s.actions.heroes[&h].health, before);
    assert!(events.iter().any(|e| matches!(e, ActionEvent::Crouched { hero, crouched: false, .. } if *hero == h)));
    // No get-up is queued: he still lies 200 ticks later.
    run(&mut s, &mut t, 200, &[h, g], &mut seen);
    assert!(s.hero_lying(h), "Robin anims {:?}", seen[0]);
    // S (get up) stands him up with 103.
    s.order_crouch(h, false).unwrap();
    for _ in 0..200 {
        run(&mut s, &mut t, 1, &[h, g], &mut seen);
        if !s.hero_floored(h) {
            break;
        }
    }
    assert!(!s.hero_floored(h) && !s.crouched(h) && !s.hero_down(h), "anims {:?}", seen[0]);
    assert!(seen[0].contains(&ids::GET_UP_FLAT) || seen[0].contains(&ids::GET_UP), "anims {:?}", seen[0]);
    // Standing again, he is hit normally.
    let strikes = s.usable_strikes(g);
    let mut hurt = false;
    for k in 0..40 {
        place_near(&mut s, h, g, 40.0);
        if !s.npc_busy(g) {
            s.npc_strike(g, h, strikes[k % strikes.len()]);
        }
        run(&mut s, &mut t, 30, &[h, g], &mut seen);
        let hero = &s.actions.heroes[&h];
        if hero.health < before || hero.ko_meter > 0 {
            hurt = true;
            break;
        }
    }
    assert!(hurt, "Robin was not hurt after getting up");
}

/// With the AI on, a guard fighting a crouched Robin eventually floors and hurts him: crouching is no
/// melee immunity.
#[test]
fn ai_guard_beats_crouched_robin() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    s.ai.enabled = true;
    place_near(&mut s, h, g, 40.0);
    let mut t = 1;
    s.order_crouch(h, true).unwrap();
    let mut seen = vec![vec![], vec![]];
    run(&mut s, &mut t, 20, &[h, g], &mut seen);
    assert!(s.crouched(h));
    // The guard already fights him (a crouched hero next to an unaware guard is not seen).
    let ai = s.ai.npcs.iter().position(|n| n.sprite == g).expect("guard AI");
    let hp = s.feet_of(h);
    {
        let n = &mut s.ai.npcs[ai];
        (n.target, n.main, n.sub, n.last_seen, n.tracking) =
            (Some(h), crate::ai::main_state::ATTACKING, sub::RUNNING_TO_ENEMY, hp, true);
    }
    let before = s.actions.heroes[&h].health;
    let (mut floored, mut hurt) = (false, false);
    for _ in 0..3000 {
        // The player keeps him crouched whenever he can.
        if !s.hero_floored(h) && !s.crouched(h) && !s.actions.heroes[&h].busy() && !s.hero_down(h) {
            let _ = s.order_crouch(h, true);
        }
        run(&mut s, &mut t, 1, &[h, g], &mut seen);
        floored |= s.hero_floored(h);
        let hero = &s.actions.heroes[&h];
        if hero.health < before || hero.ko_meter > 0 || s.hero_down(h) {
            hurt = true;
            break;
        }
    }
    assert!(floored, "never floored; guard anims {:?}", seen[1]);
    assert!(hurt, "crouched Robin never hurt; guard anims {:?}", seen[1]);
}

/// A sweep on a *standing* hero floors him too (`FUN_00483d90`, sprite posture 1 → pseudo-order 315 =
/// anim 44). With KO points landed and no knock-out the get-up 49 follows on its own; without them he
/// lies until an order, and a walk order first gets him up, then he walks on.
#[test]
fn sweep_floors_standing_hero() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    // Guard A00's own sweep deals no KO points; a shipped profile with a knock-down strike worth
    // 1..69 KO points (no knock-out on a fresh hero) covers the other case.
    let own = s.actions.npcs[&g].sword.unwrap();
    let own_sweep = (0..9).find(|&k| sword::knocks_down(&s.actions.swords[own], k)).expect("no sweep");
    let ko_case = s.actions.swords.iter().enumerate().find_map(|(i, p)| {
        (0..9)
            .find(|&k| sword::knocks_down(p, k) && (1..=69).contains(&p.strikes[k].ko) && p.strikes[k].reach_max > 0)
            .map(|k| (i, k))
    });
    let mut t = 1;
    let mut seen = vec![vec![]];
    let (mut with_ko, mut without_ko) = (false, false);
    for n in 0..400 {
        if without_ko && (with_ko || ko_case.is_none()) {
            break;
        }
        let (prof, slot) = match ko_case {
            Some(c) if n % 2 == 1 && !with_ko => c,
            _ => (own, own_sweep),
        };
        s.actions.npcs.get_mut(&g).unwrap().sword = Some(prof);
        // Fresh, standing, healthy Robin within reach.
        {
            let x = s.actions.heroes.get_mut(&h).unwrap();
            (x.health, x.ko_meter, x.state) = (100, 0, Some(NpcState::Active));
            (x.flat, x.rising, x.recover_at, x.resume) = (None, None, None, None);
            (x.knock_grace_until, x.auto_counter) = (0, None);
        }
        s.cancel_actions(&[h]);
        s.hero_idle(h);
        let st = s.actions.swords[prof].strikes[slot];
        place_near(&mut s, h, g, (st.reach_min as f32 + st.reach_max as f32) / 2.0);
        s.drain_action_events();
        seen[0].clear();
        s.strike(g, h, slot);
        let ev = s.drain_action_events();
        let Some((health, ko)) = ev.iter().find_map(|e| match *e {
            ActionEvent::Strike { by, target, health, ko, .. } if by == g && target == h => Some((health, ko)),
            _ => None,
        }) else {
            panic!("the sweep did not reach Robin: {ev:?}")
        };
        if s.hero_down(h) {
            continue; // knocked out or killed: his own fall (44 / 41), no get-up
        }
        if health == 0 && ko == 0 {
            // Fully parried blow must NOT floor a standing hero.
            assert!(!s.hero_floored(h), "parried sweep floored standing Robin");
            assert_ne!(s.sprites[h].anim, ids::FALL_KO);
            continue;
        }
        assert_eq!(s.sprites[h].anim, ids::FALL_KO, "health {health} ko {ko}");
        assert!(s.hero_floored(h));
        if ko > 0 && !with_ko {
            with_ko = true;
            run(&mut s, &mut t, 150, &[h], &mut seen);
            assert!(seen[0].contains(&ids::GET_UP), "anims {:?}", seen[0]);
            assert!(!s.hero_floored(h), "anims {:?}", seen[0]);
        } else if ko == 0 && !without_ko {
            without_ko = true;
            run(&mut s, &mut t, 150, &[h], &mut seen);
            assert!(s.hero_lying(h), "anims {:?}", seen[0]);
            assert!(!seen[0].contains(&ids::GET_UP));
            // A walk order: get up first, then walk.
            let from = s.feet_of(h);
            let to = (from.0 + 60.0, from.1);
            let walked = s.order_move(&[h], to, false) > 0;
            if !walked {
                s.order_crouch(h, false).unwrap();
            }
            run(&mut s, &mut t, 150, &[h], &mut seen);
            assert!(seen[0].contains(&ids::GET_UP), "anims {:?}", seen[0]);
            assert!(!s.hero_floored(h));
            if walked {
                assert!(ground_dist(s.feet_of(h), from) > 20.0, "anims {:?}", seen[0]);
            }
        }
    }
    assert!(without_ko, "the sweep never floored Robin without KO points");
    assert!(ko_case.is_some() && with_ko, "the sweep never floored Robin with KO points");
}

/// An NPC is floored by a hero's knock-down strike as well (the soldier and generic-human vtables hold
/// `FUN_00483d90` at `+0xb4`): 44, then up again (49).
#[test]
fn sweep_floors_standing_soldier() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    let p = s.sword_of(g).unwrap().clone();
    let sweep = (0..9).find(|&k| sword::knocks_down(&p, k)).expect("no sweep");
    // Robin uses the guard's own profile here (the NPC's reaction is what is checked).
    let sw = s.actions.npcs[&g].sword;
    s.actions.heroes.get_mut(&h).unwrap().sword = sw;
    let mut t = 1;
    let mut seen = vec![vec![]];
    for _ in 0..50 {
        {
            let n = s.actions.npcs.get_mut(&g).unwrap();
            (n.health, n.ko_meter, n.state) = (1000, 0, NpcState::Active);
        }
        place_near(&mut s, h, g, 30.0);
        s.strike(h, g, sweep);
        if !s.is_down(g) && s.sprites[g].anim == ids::FALL_KO {
            break;
        }
    }
    assert!(!s.is_down(g));
    assert_eq!(s.sprites[g].anim, ids::FALL_KO);
    assert!(s.npc_busy(g));
    run(&mut s, &mut t, 150, &[g], &mut seen);
    assert!(seen[0].contains(&ids::GET_UP), "anims {:?}", seen[0]);
    assert!(!s.npc_busy(g), "anims {:?}", seen[0]);
}

/// H09_Not_VL with the AI off: Marian (heal item 16 in slot 2, 12 charges, anims 217 / 238) and Robin.
fn h09_marian() -> Option<(Scene, usize, usize)> {
    let gd = test_game_data()?;
    let mut s = Scene::load(&gd, "H09_Not_VL").unwrap();
    s.ai.enabled = false;
    let m = hero(&s, "LadyMarian");
    let r = hero(&s, "RobinHood");
    place_near(&mut s, r, m, 120.0);
    Some((s, m, r))
}

fn run_until_idle(s: &mut Scene, h: usize, t: &mut u64, seen: &mut [Vec<u16>], watch: &[usize]) {
    for _ in 0..600 {
        run(s, t, 1, watch, seen);
        if !s.actions.heroes[&h].busy() {
            break;
        }
    }
}

/// Marian heals a wounded, knocked-out Robin: walk to 45 px, play 217, +75 health capped at 100, KO
/// meter 0 (he gets up), one charge used. Armed through her action slot (G/H/J).
#[test]
fn healer_heals_a_wounded_teammate() {
    let Some((mut s, m, r)) = h09_marian() else { return };
    assert_eq!(s.slot_order(m, 1), Some(Order::Heal));
    assert_eq!(s.armed_hero(&[r, m], Order::Heal), Some(m));
    let charges = s.actions.heroes[&m].heal_charges();
    assert_eq!(charges, 12);
    s.on_hero_hit(r, None, Hit { health: 60, ko: 300 });
    assert!(s.hero_down(r));
    assert_eq!(s.actions.heroes[&r].health, 40);
    s.order_action(m, Order::Heal, r).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    let mut healed = None;
    for _ in 0..600 {
        run(&mut s, &mut t, 1, &[m, r], &mut seen);
        for e in s.drain_action_events() {
            if let ActionEvent::Healed { target, by, amount, .. } = e
                && target == r
                && by == m
            {
                healed = Some(amount);
            }
        }
        if healed.is_some() && !s.actions.heroes[&m].busy() && !s.hero_down(r) {
            break;
        }
    }
    assert_eq!(healed, Some(60), "marian {:?} robin {:?}", seen[0], seen[1]);
    assert!(seen[0].contains(&ids::HEAL), "marian anims {:?}", seen[0]);
    assert!(ground_dist(s.feet_of(m), s.feet_of(r)) <= HEAL_REACH + 1.0);
    assert_eq!(s.actions.heroes[&r].health, 100, "capped at 100");
    assert!(!s.hero_down(r), "the KO meter went to 0; robin anims {:?}", seen[1]);
    assert_eq!(s.actions.heroes[&m].heal_charges(), charges - 1);
    // A smaller wound: + 75 exactly.
    s.actions.heroes.get_mut(&r).unwrap().health = 10;
    s.order_action(m, Order::Heal, r).unwrap();
    run_until_idle(&mut s, m, &mut t, &mut seen, &[m, r]);
    assert_eq!(s.actions.heroes[&r].health, 85);
    assert_eq!(s.actions.heroes[&m].heal_charges(), charges - 2);
    // No charges left: refused.
    let slot = 1;
    s.actions.heroes.get_mut(&m).unwrap().ammo[slot] = 0;
    assert_eq!(s.can_order(m, Order::Heal, r), Err("no charges"));
}

/// Marian heals herself: the same order on herself plays 238 in place.
#[test]
fn healer_heals_herself() {
    let Some((mut s, m, _r)) = h09_marian() else { return };
    s.actions.heroes.get_mut(&m).unwrap().health = 30;
    let at = s.feet_of(m);
    s.order_action(m, Order::Heal, m).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    run_until_idle(&mut s, m, &mut t, &mut seen, &[m]);
    assert!(seen[0].contains(&ids::HEAL_SELF), "anims {:?}", seen[0]);
    assert!(!seen[0].contains(&ids::HEAL));
    assert_eq!(s.actions.heroes[&m].health, 100);
    assert_eq!(s.feet_of(m), at);
    assert_eq!(s.actions.heroes[&m].heal_charges(), 11);
}

/// Robin has no heal item: he cannot heal, and no slot of his arms a heal.
#[test]
fn non_healer_cannot_heal() {
    let Some((mut s, m, r)) = h09_marian() else { return };
    s.actions.heroes.get_mut(&m).unwrap().health = 30;
    assert_eq!(s.can_order(r, Order::Heal, m), Err("cannot heal"));
    assert_eq!(s.can_order(r, Order::Heal, r), Err("cannot heal"));
    assert!((0..3).all(|k| s.slot_order(r, k) != Some(Order::Heal)));
    assert!(s.order_action(r, Order::Heal, m).is_err());
    assert_eq!(s.actions.heroes[&m].health, 30);
}

/// Robin walking at least 80 px on the H01 map near Guard A00, or None if no such walk is found.
fn walking_robin(s: &mut Scene, h: usize, g: usize) -> Option<(f32, f32)> {
    place_near(s, h, g, 120.0);
    let from = s.feet_of(h);
    for (dx, dy) in [(150.0, 0.0), (-150.0, 0.0), (0.0, 150.0), (0.0, -150.0), (100.0, 100.0), (-100.0, -100.0)] {
        if s.order_move(&[h], (from.0 + dx, from.1 + dy), false) > 0 {
            let m = s.sprites[h].motion.as_deref().unwrap();
            let end = m.path.last().unwrap().pos;
            if ground_dist(end, from) >= 80.0 {
                return Some(end);
            }
        }
        s.order_stop(&[h]);
    }
    None
}

/// A blow on a walking hero pauses the walk: the hit reaction 40 plays, then he walks on (the damage
/// element, class 5, suspends the move element, class 8: `FUN_0046ad00` code 2) [bin].
#[test]
fn hit_reaction_pauses_the_walk() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    let Some(end) = walking_robin(&mut s, h, g) else { return };
    let mut t = 1;
    let mut seen = vec![vec![]];
    run(&mut s, &mut t, 5, &[h], &mut seen);
    s.on_hero_hit(h, Some(g), Hit { health: 5, ko: 0 });
    assert_eq!(s.sprites[h].anim, ids::HIT);
    assert!(s.hero_walk_pending(h));
    let at = s.feet_of(h);
    let mut resumed = false;
    for _ in 0..400 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        resumed |= s.sprites[h].motion.as_deref().is_some_and(|m| m.is_moving());
        if resumed && ground_dist(s.feet_of(h), end) < 5.0 {
            break;
        }
    }
    assert!(resumed, "anims {:?}", seen[0]);
    assert!(!s.hero_walk_pending(h));
    assert!(ground_dist(s.feet_of(h), at) > 20.0, "anims {:?}", seen[0]);
}

/// A new order during the hit reaction replaces the paused walk.
#[test]
fn new_order_replaces_the_paused_walk() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    let Some(_) = walking_robin(&mut s, h, g) else { return };
    let mut t = 1;
    let mut seen = vec![vec![]];
    s.on_hero_hit(h, Some(g), Hit { health: 5, ko: 0 });
    assert!(s.hero_walk_pending(h));
    let from = s.feet_of(h);
    if s.order_move(&[h], (from.0 + 1.0, from.1), false) == 0 {
        return;
    }
    run(&mut s, &mut t, 200, &[h], &mut seen);
    assert!(!s.hero_walk_pending(h));
    assert!(ground_dist(s.feet_of(h), from) < 10.0, "anims {:?}", seen[0]);
}

/// A sweep floors a walking hero; once the fall ends he gets up and walks on (S05: a crouched Little
/// John given a walk order was swept and then lay forever).
#[test]
fn swept_walker_gets_up_and_walks_on() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    let Some(end) = walking_robin(&mut s, h, g) else { return };
    let mut t = 1;
    let mut seen = vec![vec![]];
    run(&mut s, &mut t, 3, &[h], &mut seen);
    s.knock_flat(h, g, false);
    assert!(s.hero_floored(h) && s.hero_walk_pending(h));
    let at = s.feet_of(h);
    for _ in 0..600 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if !s.hero_floored(h) && ground_dist(s.feet_of(h), end) < 5.0 {
            break;
        }
    }
    assert!(seen[0].contains(&ids::GET_UP), "anims {:?}", seen[0]);
    assert!(!s.hero_floored(h));
    assert!(ground_dist(s.feet_of(h), at) > 20.0, "anims {:?}", seen[0]);
}

/// The knock-down state (fall, get-up, paused walk) survives a save / load.
#[test]
fn knock_down_state_round_trips_save() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    let Some(_) = walking_robin(&mut s, h, g) else { return };
    s.knock_flat(h, g, true);
    let x = &s.actions.heroes[&h];
    let before = (x.flat, x.get_up, x.rising, x.resume.as_ref().map(|r| (r.0.len(), r.1)));
    assert!(before.0.is_some() && before.1 && before.3.is_some());
    let mut w = crate::save::codec::BinWriter::new();
    s.actions.serialize_state(&mut w);
    let bytes = w.into_bytes();
    let mut r = crate::save::codec::BinReader::new(&bytes);
    let mut restored = Actions::default();
    restored.restore_state(&mut r).unwrap();
    let y = &restored.heroes[&h];
    assert_eq!((y.flat, y.get_up, y.rising, y.resume.as_ref().map(|r| (r.0.len(), r.1))), before);
    assert_eq!(y.resume.as_ref().unwrap().0[0].pos, x.resume.as_ref().unwrap().0[0].pos);
}

/// A parried knockdown strike (`health == 0 && ko == 0`) must NOT floor a standing hero.
#[test]
fn parried_sweep_does_not_floor_standing_victim() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    let own = s.actions.npcs[&g].sword.unwrap();
    let sweep = (0..9)
        .find(|&k| sword::knocks_down(&s.actions.swords[own], k))
        .expect("guard sweep");
    // Give Robin 100% parry so the blow is guaranteed to be parried.
    let hp = s.actions.heroes[&h].sword.unwrap();
    let p = &mut s.actions.swords[hp];
    (p.parry_front, p.parry_left, p.parry_back, p.parry_right, p.ko_resist) =
        (100, 100, 100, 100, 100);
    let st = s.actions.swords[own].strikes[sweep];
    place_near(&mut s, h, g, (st.reach_min as f32 + st.reach_max as f32) / 2.0);
    s.drain_action_events();
    s.strike(g, h, sweep);
    let ev = s.drain_action_events();
    let parried = ev.iter().any(|e| {
        matches!(*e, ActionEvent::Strike { by, target, health: 0, ko: 0, parried: true, .. } if by == g && target == h)
    });
    assert!(parried, "expected parried strike event: {ev:?}");
    assert!(!s.hero_floored(h), "parried sweep floored standing hero");
    assert_ne!(s.sprites[h].anim, ids::FALL_KO);
}

/// Ordering moves while knocked down next to an attacking knight (and while knocked out) never
/// causes an infinite fall/get-up loop or overwrites `FALL_KO` with `WALK`.
#[test]
fn move_while_floored_or_knocked_out_never_loops_fall_getup() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    let Some(end) = walking_robin(&mut s, h, g) else { return };
    let from = s.feet_of(h);
    s.order_stop(&[h]);
    let own = s.actions.npcs[&g].sword.unwrap();
    let sweep = (0..9)
        .find(|&k| sword::knocks_down(&s.actions.swords[own], k))
        .expect("sweep");
    let mut t = 1u64;
    let mut seen = vec![vec![]];

    // Part A: Hero is knocked flat; repeatedly spam move orders while down AND have the guard keep
    // swinging sweeps at him while he rises. The grace window lets him rise once and walk away.
    s.knock_flat(h, g, false);
    assert!(s.hero_floored(h));
    let mut get_up_starts = 0usize;
    let mut prev_anim = s.sprites[h].anim;
    for step in 0..120 {
        if step % 4 == 0 && s.hero_floored(h) {
            let _ = s.order_move(&[h], end, false);
            assert!(
                !matches!(s.sprites[h].anim, anim::ids::WALK | anim::ids::RUN),
                "order_move flashed walk anim {} while floored at step {step}",
                s.sprites[h].anim
            );
        }
        // Guard tries to sweep right as Robin finishes getting up: grace period prevents re-flooring.
        if step > 10 && !s.hero_floored(h) && step % 5 == 0 {
            s.knock_flat(h, g, false);
            let _ = sweep;
        }
        run(&mut s, &mut t, 1, &[h], &mut seen);
        let cur = s.sprites[h].anim;
        if cur == ids::GET_UP && prev_anim != ids::GET_UP {
            get_up_starts += 1;
        }
        prev_anim = cur;
        if !s.hero_floored(h) && ground_dist(s.feet_of(h), from) > 15.0 {
            break;
        }
    }
    assert_eq!(get_up_starts, 1, "hero looped GET_UP ({get_up_starts} times): {:?}", seen[0]);
    assert!(!s.hero_floored(h), "hero never stood up: {:?}", seen[0]);
    assert!(
        ground_dist(s.feet_of(h), from) > 15.0,
        "hero failed to walk away after rising: {:?}",
        seen[0]
    );

    // Part B: Knocked-out hero ordered to move must never overwrite `FALL_KO` with `WALK`.
    s.on_hero_hit(h, Some(g), Hit { health: 0, ko: 200 });
    assert!(matches!(s.actions.heroes[&h].state, Some(NpcState::KnockedOut { .. })));
    let _ = s.order_move(&[h], end, false);
    assert_eq!(s.sprites[h].anim, ids::FALL_KO, "move overwrote KO FALL_KO anim");
    run(&mut s, &mut t, 10, &[h], &mut seen);
    assert_eq!(s.sprites[h].anim, ids::FALL_KO, "KO hero left FALL_KO after stepping");
}

/// An idle standing hero attacked in melee by a hostile guard immediately turns to face the
/// attacker (so frontal parry applies) and automatically counterattacks; crouched heroes do not.
#[test]
fn idle_standing_hero_auto_faces_and_counterattacks_hostile_melee() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    // Place Robin standing idle, facing directly AWAY from the guard.
    place_near(&mut s, h, g, 35.0);
    let (pa, pt) = (s.feet_of(g), s.feet_of(h));
    let toward_guard = dir_from_vector(pa.0 - pt.0, pa.1 - pt.1);
    let away_dir = (toward_guard + 8) & 15;
    s.face_dir(h, away_dir);
    assert_eq!(s.dir_of(h), away_dir);

    // Guard swings a non-knockdown melee strike (slot 0).
    s.drain_action_events();
    s.strike(g, h, 0);
    // Robin immediately turned to face the guard before/on the blow.
    assert_eq!(s.dir_of(h), toward_guard, "idle hero did not turn to face attacker");

    // Step forward and confirm Robin automatically swings back at the guard.
    let mut t = 1u64;
    let mut seen = vec![vec![]];
    let mut countered = false;
    for _ in 0..80 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        for e in s.drain_action_events() {
            if matches!(e, ActionEvent::Strike { by, target, .. } if by == h && target == g) {
                countered = true;
            }
        }
        if countered {
            break;
        }
    }
    assert!(countered, "idle hero did not auto-counterattack: anims {:?}", seen[0]);

    // A crouched hero does NOT auto-counterattack when struck.
    s.cancel_actions(&[h]);
    s.order_crouch(h, true).unwrap();
    run(&mut s, &mut t, 30, &[h], &mut seen);
    assert!(s.crouched(h));
    s.actions.npcs.get_mut(&g).unwrap().health = 200;
    s.actions.npcs.get_mut(&g).unwrap().state = NpcState::Active;
    s.drain_action_events();
    s.strike(g, h, 0);
    let mut crouched_counter = false;
    for _ in 0..60 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        for e in s.drain_action_events() {
            if matches!(e, ActionEvent::Strike { by, target, .. } if by == h && target == g) {
                crouched_counter = true;
            }
        }
    }
    assert!(!crouched_counter, "crouched hero should not auto-counterattack");
}

#[test]
fn auto_continue_melee_keeps_swinging_sword_and_punch_with_natural_cadence() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    // High health + zero AI intervention keeps the guard standing across multiple swings.
    s.actions.npcs.get_mut(&g).unwrap().health = 800;
    place_near(&mut s, h, g, 28.0);
    s.drain_action_events();

    // Safeguard 2 + 4: Order::Sword continues swinging as Sword at >= AUTO_MELEE_CADENCE_TICKS gap.
    s.order_action(h, Order::Sword, g).unwrap();
    let mut t = 1u64;
    let mut seen = vec![vec![]];
    let mut strike_ticks = Vec::new();
    for _ in 0..160 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        for e in s.drain_action_events() {
            if let ActionEvent::Strike { tick, by, target, .. } = e
                && by == h
                && target == g
            {
                strike_ticks.push(tick);
            }
        }
        if strike_ticks.len() >= 3 {
            break;
        }
    }
    assert!(
        strike_ticks.len() >= 2,
        "Sword did not auto-continue against active hostile: ticks={strike_ticks:?} lock={:?}",
        s.actions.heroes[&h].melee_lock
    );
    assert!(
        strike_ticks[1] - strike_ticks[0] > AUTO_MELEE_CADENCE_TICKS,
        "Auto-continue Sword swung faster than natural cadence: {strike_ticks:?}"
    );
    assert!(
        seen[0].iter().all(|&a| a != ids::PUNCH),
        "Sword lock switched to Punch: {:?}",
        seen[0]
    );

    // Safeguard 2: Order::Punch preserves Punch (never upgrades to Sword kills) and repeats on
    // still-conscious enemies. High guard health makes KO scale slowly so 2+ punches happen.
    s.cancel_actions(&[h]);
    let n = s.actions.npcs.get_mut(&g).unwrap();
    n.health = 2000;
    n.ko_meter = 0;
    n.state = NpcState::Active;
    n.recover_at = None;
    seen[0].clear();
    s.drain_action_events();
    s.order_action(h, Order::Punch, g).unwrap();
    let mut punch_hits = 0usize;
    let mut sword_strikes = 0usize;
    for _ in 0..180 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        for e in s.drain_action_events() {
            match e {
                ActionEvent::Hit { target, source, hit, .. }
                    if target == g && source == Some(h) && hit.ko > 0 && hit.health == 0 =>
                {
                    punch_hits += 1;
                }
                ActionEvent::Strike { by, target, .. } if by == h && target == g => {
                    sword_strikes += 1;
                }
                _ => {}
            }
        }
        if punch_hits >= 2 {
            break;
        }
    }
    assert!(
        punch_hits >= 2,
        "Punch did not auto-continue against sturdy enemy: hits={punch_hits} anims={:?}",
        seen[0]
    );
    assert_eq!(sword_strikes, 0, "Punch order must never auto-escalate into Sword strikes");
}

#[test]
fn auto_continue_melee_respects_range_cap_cancels_and_toggle() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    s.actions.npcs.get_mut(&g).unwrap().health = 800;
    place_near(&mut s, h, g, 28.0);
    s.drain_action_events();

    // Safeguard 1: Enemy moves out past AUTO_MELEE_MAX_RANGE (70px) after first swing -> stop,
    // no chase into ambushes.
    s.order_action(h, Order::Sword, g).unwrap();
    let mut t = 1u64;
    let mut seen = vec![vec![]];
    for _ in 0..60 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if matches!(s.actions.heroes[&h].melee_lock, Some((_, _, r)) if r > 0) {
            break;
        }
    }
    assert!(matches!(s.actions.heroes[&h].melee_lock, Some((_, Order::Sword, r)) if r > 0));
    let hp = s.feet_of(h);
    let sp = &mut s.sprites[g];
    let anchor = sp.object().anchor;
    let far = (hp.0 as i32 + 120, hp.1 as i32);
    sp.pos = far;
    if let Some(m) = sp.motion.as_deref_mut() {
        m.pos = (far.0 as f32, far.1 as f32);
    }
    sp.origin = (far.0 - anchor.0 as i32, far.1 - anchor.1 as i32);
    sp.sort_y = far.1;
    s.drain_action_events();
    run(&mut s, &mut t, 40, &[h], &mut seen);
    assert!(s.actions.heroes[&h].melee_lock.is_none(), "melee_lock survived past 70px");
    assert!(!s.hero_moving(h), "hero chased fleeing enemy past AUTO_MELEE_MAX_RANGE");
    assert!(
        !s.drain_action_events()
            .iter()
            .any(|e| matches!(e, ActionEvent::Strike { by, .. } if *by == h)),
        "hero swung at enemy beyond AUTO_MELEE_MAX_RANGE"
    );

    // Safeguard 3: Instant cancel on move / crouch / cancel during the cadence pause.
    place_near(&mut s, h, g, 28.0);
    s.order_action(h, Order::Sword, g).unwrap();
    for _ in 0..60 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if matches!(s.actions.heroes[&h].melee_lock, Some((_, _, r)) if r > 0) {
            break;
        }
    }
    assert!(s.actions.heroes[&h].melee_lock.is_some());
    let cur = s.feet_of(h);
    let moved = [40.0, -40.0]
        .into_iter()
        .any(|dx| s.order_move(&[h], (cur.0 + dx, cur.1), false) > 0);
    assert!(moved);
    assert!(s.actions.heroes[&h].melee_lock.is_none(), "move order did not clear melee_lock");

    // Re-arm and cancel via crouch.
    place_near(&mut s, h, g, 28.0);
    s.order_action(h, Order::Sword, g).unwrap();
    for _ in 0..60 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if matches!(s.actions.heroes[&h].melee_lock, Some((_, _, r)) if r > 0) {
            break;
        }
    }
    assert!(s.actions.heroes[&h].melee_lock.is_some());
    s.order_crouch(h, true).unwrap();
    assert!(s.actions.heroes[&h].melee_lock.is_none(), "crouch did not clear melee_lock");
    s.order_crouch(h, false).unwrap();
    run(&mut s, &mut t, 30, &[h], &mut seen);

    // Options toggle off (`auto_continue_melee = false`): executes single swing only.
    s.actions.auto_continue_melee = false;
    place_near(&mut s, h, g, 28.0);
    s.drain_action_events();
    s.order_action(h, Order::Sword, g).unwrap();
    let mut strikes = 0usize;
    for _ in 0..80 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        strikes += s
            .drain_action_events()
            .into_iter()
            .filter(|e| matches!(e, ActionEvent::Strike { by, target, .. } if *by == h && *target == g))
            .count();
    }
    assert_eq!(strikes, 1, "disabled auto_continue_melee swung {strikes} times");
    assert!(s.actions.heroes[&h].melee_lock.is_none());
}

#[test]
fn sword_gesture_selects_and_fires_matching_strike_slot() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    s.actions.auto_continue_melee = false;
    s.actions.npcs.get_mut(&g).unwrap().health = 800;
    place_near(&mut s, h, g, 28.0);

    let mut t = 1u64;
    let mut seen = vec![vec![]];
    for (gesture, expected_slot, expected_anim) in [
        (sword::CombatGesture::HeavyThrust, 2usize, 75u16),
        (sword::CombatGesture::SlashLeft, 3usize, 70u16),
        (sword::CombatGesture::SweepRight, 8usize, 71u16),
    ] {
        seen[0].clear();
        s.drain_action_events();
        let slot = s.order_sword_gesture(h, g, gesture).unwrap();
        assert_eq!(slot, expected_slot);
        let mut fired_slot = None;
        for _ in 0..40 {
            run(&mut s, &mut t, 1, &[h], &mut seen);
            for e in s.drain_action_events() {
                if let ActionEvent::Strike { by, target, slot: ev_slot, .. } = e
                    && by == h
                    && target == g
                {
                    fired_slot = Some(ev_slot);
                }
            }
            if fired_slot.is_some() {
                break;
            }
        }
        assert_eq!(fired_slot, Some(expected_slot), "gesture {gesture:?}");
        assert!(
            seen[0].contains(&expected_anim),
            "expected anim {expected_anim} for {gesture:?}: {:?}",
            seen[0]
        );
    }
}



/// A sword-stance knock-down with a KO meter over 40 gets up with 110 and then staggers dazed with
/// 103 before he can act again (`FUN_00483d90` `0x483f1e..0x483f77`, review R26 P3-2); at 40 or
/// under, 110 alone.
#[test]
fn sword_knock_down_with_ko_over_40_is_dazed_after_getting_up() {
    for (ko, dazed) in [(60u16, true), (40, false)] {
        let Some((mut s, h, g)) = h01_guard_a00() else { return };
        let t0 = AnimTable::new(s.sprites[h].object());
        if ![ids::FALL_KO_SWORD, ids::GET_UP_SWORD, ids::SWORD_DAZED].iter().all(|&a| t0.has(a)) {
            return;
        }
        let dir = sprite_dir(&s.sprites[h]);
        s.play(h, 70, dir, false); // sword stance strike: posture Sword
        s.actions.heroes.get_mut(&h).unwrap().ko_meter = ko;
        s.knock_flat(h, g, true);
        assert_eq!(s.sprites[h].anim, ids::FALL_KO_SWORD);
        let (mut t, mut seen) = (s.actions.now, vec![vec![]]);
        let mut floored_in_daze = true;
        for _ in 0..300 {
            run(&mut s, &mut t, 1, &[h], &mut seen);
            if s.sprites[h].anim == ids::SWORD_DAZED {
                floored_in_daze &= s.hero_floored(h);
            }
            if !s.hero_floored(h) {
                break;
            }
        }
        assert!(!s.hero_floored(h), "up again: {:?}", seen[0]);
        let i = seen[0].iter().position(|&a| a == ids::GET_UP_SWORD).expect("110");
        assert_eq!(seen[0].get(i + 1) == Some(&ids::SWORD_DAZED), dazed, "ko {ko}: {:?}", seen[0]);
        assert!(floored_in_daze, "cannot act while dazed");
    }
}

/// `FUN_0047ac90` measures the blow in plain map pixels: a guard 36 px up the screen is hit, though
/// he is further than the reach on the ground.
#[test]
fn punch_reach_is_measured_on_the_map() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let h = hero(&s, "LittleJohn");
    let v = soldier(&s, 4);
    place_near(&mut s, h, v, 20.0);
    s.order_action(h, Order::Punch, v).unwrap();
    let mut t = 0;
    let mut seen = vec![vec![]];
    for _ in 0..100 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if seen[0].contains(&ids::PUNCH) {
            break;
        }
    }
    let p = s.feet_of(h);
    s.sprites[v].motion.as_deref_mut().unwrap().pos = (p.0, p.1 - 36.0);
    s.sprites[v].pos = s.sprites[v].motion.as_deref().unwrap().feet();
    assert!(crate::actions::ground_dist(s.feet_of(h), s.feet_of(v)) > crate::actions::PUNCH_EXEC_REACH);
    run(&mut s, &mut t, 30, &[h], &mut seen);
    assert!(s.is_down(v), "the blow fell short");
}

/// Regression (round 49): punching a guard walking away must close/lead instead of stopping at
/// `PUNCH_REACH` and whiffing every key frame.
#[test]
fn punch_pursues_and_lands_on_walking_guard() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H09_Not_VL").unwrap();
    // Step 40 ticks (same warmup as `rhsmoke --hunt`) and pick a patrolling guard walking a
    // straight segment > 80 px (`H09_Not_VL` npc 115 was a hunt case).
    let h = hero(&s, "RobinHood");
    let mut t = 0u64;
    let mut seen = vec![vec![]];
    run(&mut s, &mut t, 40, &[h], &mut seen);
    let Some(g) = s.ai.npcs.iter().position(|n| {
        n.role == Role::Guard
            && !s.sprites[n.sprite].hidden
            && !s.npc_disabled(n.sprite)
            && s.actions.npcs.get(&n.sprite).is_some_and(|a| !a.armoured && !a.rider)
            && s.sprites[n.sprite].motion.as_deref().is_some_and(|m| {
                m.is_moving()
                    && !m.running
                    && m.path
                        .get(m.next)
                        .is_some_and(|next| (next.pos.0 - m.pos.0).hypot(next.pos.1 - m.pos.1) > 80.0)
            })
    }) else {
        panic!("no walking guard found in H09_Not_VL after warmup");
    };
    let v = s.ai.npcs[g].sprite;
    // Hide other NPCs so they don't interfere.
    for j in 0..s.ai.npcs.len() {
        if j != g {
            let os = s.ai.npcs[j].sprite;
            s.sprites[os].hidden = true;
            s.ai.set_locked(os, true);
        }
    }
    // Place hero ~28 px directly behind the walking guard (the exact distance that used to whiff forever).
    let (gp, gdir, glayer) = {
        let m = s.sprites[v].motion.as_deref().unwrap();
        (m.pos, m.dir, m.layer)
    };
    let back = items::dir_offset((gdir + 8) & 15, 28.0);
    let hp = (gp.0 + back.0, gp.1 + back.1);
    let area = s.nav.as_ref().unwrap().resolve(hp, Some(glayer), 32).unwrap().0;
    {
        let m = s.sprites[h].motion.as_deref_mut().unwrap();
        m.pos = hp;
        m.area = Some(area);
        m.layer = glayer;
        m.dir = gdir;
        m.path.clear();
        m.next = 0;
        m.running = false;
        s.sprites[h].pos = m.feet();
    }
    s.order_action(h, Order::Punch, v).unwrap();
    for _ in 0..80 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if s.is_down(v) {
            break;
        }
    }
    assert!(s.is_down(v), "punch whiffed endlessly behind walking guard");
}

/// Regression (round 49): retiring archers turn back over multiple ticks in `(4, 0xb6)` instead of
/// snapping 180° in 0 ticks, and a sword-capable hero running after a retiring crossbowman closes
/// in and finishes the fight.
#[test]
fn sword_pursues_retiring_crossbowman_and_retire_turn_steps_facing() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "Tac06_FoB_EC").unwrap();
    let Some(g) = s.ai.npcs.iter().position(|n| {
        n.role == Role::Guard
            && n.ranged
            && !s.sprites[n.sprite].hidden
            && !s.npc_disabled(n.sprite)
    }) else {
        return;
    };
    let v = s.ai.npcs[g].sprite;
    for j in 0..s.ai.npcs.len() {
        if j != g {
            let os = s.ai.npcs[j].sprite;
            s.sprites[os].hidden = true;
            s.ai.set_locked(os, true);
        }
    }
    let h = s.heroes()[0];
    place_near(&mut s, h, v, 38.0);
    s.sprites[h].motion.as_deref_mut().unwrap().running = true;
    s.order_action(h, Order::Sword, v).unwrap();
    let mut t = 0u64;
    let mut seen = vec![vec![]];
    let mut saw_retire_turn = false;
    for step in 0..550 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if s.ai.npcs[g].sub == sub::ARCHER_RETIRE_TURN {
            saw_retire_turn = true;
        }
        if s.npc_disabled(v) {
            break;
        }
        if step % 40 == 39 && s.hero_melee_target(h).is_none() {
            s.sprites[h].motion.as_deref_mut().unwrap().running = true;
            let _ = s.order_action(h, Order::Sword, v);
        }
    }
    assert!(s.npc_disabled(v), "hero failed to defeat retiring ranged guard (saw_retire_turn={saw_retire_turn})");
}

/// Round 51: `FUN_0046dae0` / `FUN_0046bea0` (walk element 0x15 with a target): he aims again every
/// 25 ticks at the place where the target is now, steps 1.2 times as far on the way, and within
/// 2 x the stop distance the walking target gets `EVENT-STOP`: (3, 0xfc), standing, for 100 ticks.
#[test]
fn punch_walk_stops_a_walking_guard() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H09_Not_VL").unwrap();
    let h = hero(&s, "RobinHood");
    let (mut t, mut seen) = (0u64, vec![vec![]]);
    run(&mut s, &mut t, 40, &[h], &mut seen);
    let g = s
        .ai
        .npcs
        .iter()
        .position(|n| {
            n.role == Role::Guard
                && !s.sprites[n.sprite].hidden
                && !s.npc_disabled(n.sprite)
                && s.actions.npcs.get(&n.sprite).is_some_and(|a| !a.armoured && !a.rider)
                && s.sprites[n.sprite].motion.as_deref().is_some_and(|m| {
                    m.is_moving()
                        && !m.running
                        && m.path.get(m.next).is_some_and(|p| (p.pos.0 - m.pos.0).hypot(p.pos.1 - m.pos.1) > 80.0)
                })
        })
        .expect("walking guard");
    let v = s.ai.npcs[g].sprite;
    for j in (0..s.ai.npcs.len()).filter(|&j| j != g) {
        let os = s.ai.npcs[j].sprite;
        s.sprites[os].hidden = true;
        s.ai.set_locked(os, true);
    }
    // 120 px behind him: Robin is not there before the second aim.
    let (gp, gdir, glayer) = s.sprites[v].motion.as_deref().map(|m| (m.pos, m.dir, m.layer)).unwrap();
    let back = items::dir_offset((gdir + 8) & 15, 120.0);
    let hp = (gp.0 + back.0, gp.1 + back.1);
    let area = s.nav.as_ref().unwrap().resolve(hp, Some(glayer), 32).unwrap().0;
    let m = s.sprites[h].motion.as_deref_mut().unwrap();
    (m.pos, m.area, m.layer, m.dir, m.next, m.running) = (hp, Some(area), glayer, gdir, 0, false);
    m.path.clear();
    s.sprites[h].pos = m.feet();
    s.order_action(h, Order::Punch, v).unwrap();
    let start = t;
    let mut aims: Vec<u64> = Vec::new();
    let mut goal = (0.0, 0.0); // reaching it allows an early aim
    let (mut stopped, mut fast) = (None, false);
    for _ in 0..200 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if let Some(a) = s.actions.heroes[&h].approaching
            && aims.last() != Some(&a.aimed_tick)
        {
            let at = s.sprites[h].motion.as_deref().unwrap().pos;
            let ended = (at.0 - goal.0).hypot(at.1 - goal.1) < 6.0;
            assert!(ended || aims.last().is_none_or(|&l| a.aimed_tick >= l + 25), "aimed at {} after {aims:?}", a.aimed_tick);
            aims.push(a.aimed_tick);
            goal = a.goal;
        }
        fast |= s.sprites[h].motion.as_deref().unwrap().speed > crate::orders::SPEED * 1.19;
        if stopped.is_none() && s.ai.npcs[g].sub == sub::SEEKING_GOT_STOP_EVENT {
            stopped = Some(t - start);
            assert!(!s.sprites[v].motion.as_deref().unwrap().is_moving(), "he stands");
        }
        if s.is_down(v) {
            break;
        }
    }
    assert!(aims.len() >= 2 && stopped.is_some_and(|x| x + start >= aims[1]), "stopped after {stopped:?}, aims {aims:?}");
    assert!(fast, "the chase is no faster than a walk");
    assert!(s.is_down(v), "never hit");
}

/// `EVENT-STOP` (`0x42ed93`): 100 ticks in (3, 0xfc), then a look around; not for a man a script
/// holds or one who fights.
#[test]
fn event_stop_holds_a_guard_for_100_ticks() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H09_Not_VL").unwrap();
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard && !s.sprites[n.sprite].hidden).unwrap();
    let v = s.ai.npcs[g].sprite;
    for j in (0..s.ai.npcs.len()).filter(|&j| j != g) {
        s.ai.set_locked(s.ai.npcs[j].sprite, true);
    }
    let (mut t, mut seen) = (0u64, vec![vec![]]);
    run(&mut s, &mut t, 5, &[v], &mut seen);

    s.ai.set_locked(v, true);
    s.npc_event_stop(v);
    assert_ne!(s.ai.npcs[g].sub, sub::SEEKING_GOT_STOP_EVENT, "held by a script");
    s.ai.set_locked(v, false);
    run(&mut s, &mut t, 1, &[v], &mut seen);
    let calm = (s.ai.npcs[g].main, s.ai.npcs[g].sub);
    (s.ai.npcs[g].main, s.ai.npcs[g].sub) = (crate::ai::main_state::ATTACKING, sub::SWORDFIGHT);
    s.npc_event_stop(v);
    assert_eq!(s.ai.npcs[g].sub, sub::SWORDFIGHT);
    (s.ai.npcs[g].main, s.ai.npcs[g].sub) = calm;

    let at = t;
    s.npc_event_stop(v);
    while s.ai.npcs[g].sub == sub::SEEKING_GOT_STOP_EVENT {
        run(&mut s, &mut t, 1, &[v], &mut seen);
        assert!(t < at + 200);
    }
    assert!((99..=101).contains(&(t - at)), "{} ticks", t - at);
    assert_eq!(s.ai.npcs[g].sub, sub::WONDERING_LOOKING_1);
}

/// Round 54: `Scene::pursue` must not engage a guard standing on a wall high above the hero
/// (`FUN_0047c600`: same area or height difference <= 40 px).
#[test]
fn pursue_does_not_engage_guard_across_wall_height() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H09_Not_VL").unwrap();
    let h = s.heroes()[0];
    let nav = s.nav.as_ref().unwrap();
    let (gi, gs, a0, p0) = s
        .ai
        .npcs
        .iter()
        .enumerate()
        .find_map(|(gi, n)| {
            if n.role != Role::Guard || s.sprites[n.sprite].hidden || s.npc_disabled(n.sprite) {
                return None;
            }
            let gm = s.sprites[n.sprite].motion.as_deref()?;
            if gm.layer == 0 || s.ai.point3(&s, n.sprite)[2] < 60.0 {
                return None;
            }
            let (a0, p0) = nav.resolve(gm.pos, Some(0), 20)?;
            let z0 = s.ai.lift_in(Some(a0), p0)[2];
            (nav.areas[a0].layer == 0 && (p0.0 - gm.pos.0).hypot(p0.1 - gm.pos.1) < 25.0 && (s.ai.point3(&s, n.sprite)[2] - z0).abs() > 50.0)
                .then_some((gi, n.sprite, a0, p0))
        })
        .expect("wall guard above ground");
    for (j, n) in s.ai.npcs.iter().enumerate() {
        if j != gi {
            s.sprites[n.sprite].hidden = true;
        }
    }
    s.sprites[gs].anim = crate::anim::ids::WALK;
    let hm = s.sprites[h].motion.as_deref_mut().unwrap();
    (hm.pos, hm.area, hm.layer) = (p0, Some(a0), 0);
    hm.path.clear();
    s.sprites[h].pos = hm.feet();
    let _ = s.order_action(h, Order::Sword, gs);
    s.step(1);
    assert_ne!(
        s.ai.npcs[gi].sub,
        sub::SWORDFIGHT,
        "hero at ground level pulled a wall guard into a swordfight through the wall"
    );
}

/// Round 54: a crouched bow hero on raised ground stands up before walking into range and fires
/// instead of cancelling at the firing spot (where crouched aim height is 15 px lower).
#[test]
fn crouched_bow_hero_on_raised_ground_stands_up_and_shoots() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H09_Not_VL").unwrap();
    let h = s.heroes().into_iter().find(|&h| s.shoot_range_of(h) == 250.0).expect("Marian");
    let g = s
        .ai
        .npcs
        .iter()
        .position(|n| n.role == Role::Guard && !s.sprites[n.sprite].hidden && !s.npc_disabled(n.sprite) && s.can_order(h, Order::Shoot, n.sprite).is_ok())
        .expect("shootable guard");
    let gs = s.ai.npcs[g].sprite;
    s.ai.enabled = false;
    let nav = s.nav.as_ref().unwrap();
    let mut tested = false;
    'areas: for (ai, a) in nav.areas.iter().enumerate() {
        if a.interior || a.outline.is_empty() {
            continue;
        }
        let n = a.outline.len() as f32;
        let c = a.outline.iter().fold((0.0, 0.0), |acc, p| (acc.0 + p.0 / n, acc.1 + p.1 / n));
        let Some(hp) = a.nearest_free(c, nav.half, 16) else { continue };
        let hw = s.ai.lift_in(Some(ai), hp);
        if hw[2] < 50.0 {
            continue;
        }
        for dist_x in [310.0, -310.0, 320.0, -320.0, 340.0, -340.0] {
            let Some((ga, gp)) = s.nav.as_ref().unwrap().resolve((hw[0] + dist_x, hw[1]), Some(0), 24) else {
                continue;
            };
            if s.ai.lift_in(Some(ga), gp)[2] >= 5.0 {
                continue;
            }
            let alayer = s.nav.as_ref().unwrap().areas[ai].layer;
            let glayer = s.nav.as_ref().unwrap().areas[ga].layer;
            let m = s.sprites[h].motion.as_deref_mut().unwrap();
            (m.pos, m.area, m.layer, m.crouched) = (hp, Some(ai), alayer, true);
            m.path.clear();
            s.sprites[h].pos = m.feet();
            let gm = s.sprites[gs].motion.as_deref_mut().unwrap();
            (gm.pos, gm.area, gm.layer) = (gp, Some(ga), glayer);
            s.sprites[gs].pos = gm.feet();
            if s.target_in_bow_range(h, gs) || s.shoot_walk_stop(h, gs).is_none() {
                continue;
            }
            s.order_action(h, Order::Shoot, gs).unwrap();
            let (mut stood_early, mut fired, mut cancelled) = (false, false, false);
            for t in 1..=300 {
                s.step(t);
                if t == 20 && !s.crouched(h) {
                    stood_early = true;
                }
                if matches!(s.sprites[h].anim, ids::BOW_SHOOT | ids::BOW_SHOOT_ARC) {
                    fired = true;
                }
                for ev in s.drain_action_events() {
                    if matches!(ev, ActionEvent::Cancelled { hero, .. } if hero == h) {
                        cancelled = true;
                    }
                }
                if fired || cancelled {
                    break;
                }
            }
            assert!(stood_early, "bow hero should stand up before walking into range");
            assert!(fired && !cancelled, "crouched bow hero on raised ground failed to shoot (fired={fired}, cancelled={cancelled})");
            tested = true;
            break 'areas;
        }
    }
    assert!(tested, "no raised-ground spot found");
}

/// Round 54: `firing_spot` evaluates sloped/ramped ground (e.g. Leicester bridge `S02_Lei_MP`) instead
/// of discarding both height-refinement iterations when `q.2` shifts with `y`.
#[test]
fn shoot_walk_finds_spot_on_sloped_ramp() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "S02_Lei_MP").unwrap();
    s.ai.enabled = false;
    let h = hero(&s, "RobinHood");
    // Place Robin at the SW end of Leicester's sloped bridge ramp (area 16) and a guard in the
    // courtyard NE of it so the firing range circle crosses the sloped ramp.
    let ramp_pt = (659.0, 1500.0);
    let (ra, rp) = s.nav.as_ref().unwrap().resolve(ramp_pt, Some(0), 16).unwrap();
    let rz = s.ai.lift_in(Some(ra), rp)[2];
    assert!(rz > 10.0, "expected sloped ramp height, got {rz}");
    let (ha, hp) = s.nav.as_ref().unwrap().resolve((589.0, 1574.0), Some(0), 32).unwrap();
    let (ga, gp) = s.nav.as_ref().unwrap().resolve((rp.0 + 230.0, rp.1 - 250.0), Some(0), 48).unwrap();
    let hlayer = s.nav.as_ref().unwrap().areas[ha].layer;
    let glayer = s.nav.as_ref().unwrap().areas[ga].layer;
    let m = s.sprites[h].motion.as_deref_mut().unwrap();
    (m.pos, m.area, m.layer, m.climb.inside) = (hp, Some(ha), hlayer, false);
    m.path.clear();
    let feet = m.feet();
    s.sprites[h].pos = feet;
    s.sprites[h].hidden = false;
    let g = s
        .ai
        .npcs
        .iter()
        .position(|n| n.role == Role::Guard && !s.sprites[n.sprite].hidden && !s.npc_disabled(n.sprite) && s.can_order(h, Order::Shoot, n.sprite).is_ok())
        .expect("guard");
    let gs = s.ai.npcs[g].sprite;
    let gm = s.sprites[gs].motion.as_deref_mut().unwrap();
    (gm.pos, gm.area, gm.layer) = (gp, Some(ga), glayer);
    s.sprites[gs].pos = gm.feet();
    assert!(!s.target_in_bow_range(h, gs), "hero should start out of bow range");
    let stop = s.shoot_walk_stop(h, gs).expect("spot on or near sloped ramp");
    assert!(bow_dist(stop, s.feet_of(gs)) > 200.0, "stop {stop:?} should not collapse close to target");
}

/// Round 55 (`FUN_0047ac90`): a punch that finds nobody in reach does nothing and ends the order. Only
/// "Auto-continue melee" makes the hero try again.
#[test]
fn missed_punch_ends_the_order() {
    for auto in [false, true] {
        let Some((mut s, h, g)) = h01_guard_a00() else { return };
        s.actions.auto_continue_melee = auto;
        s.actions.npcs.get_mut(&g).unwrap().health = 2000;
        place_near(&mut s, h, g, 20.0);
        s.drain_action_events();
        s.order_action(h, Order::Punch, g).unwrap();
        let (mut t, mut seen) = (1u64, vec![vec![]]);
        while s.sprites[h].anim != ids::PUNCH {
            run(&mut s, &mut t, 1, &[h], &mut seen);
            assert!(t < 60, "never punched");
        }
        assert!(s.hero_sword_opponent(h).is_none(), "fists are no sword fight");
        place_near(&mut s, h, g, 60.0); // out of reach, inside the range of another try
        seen[0].clear();
        let mut punches = 0;
        let mut hits = 0;
        let mut last = ids::PUNCH;
        for _ in 0..120 {
            run(&mut s, &mut t, 1, &[h], &mut seen);
            let a = s.sprites[h].anim;
            punches += u32::from(a == ids::PUNCH && last != ids::PUNCH);
            last = a;
            hits += s.drain_action_events().iter().filter(|e| matches!(e, ActionEvent::Hit { target, .. } if *target == g)).count();
            if !auto {
                assert!(s.actions.heroes[&h].melee_lock.is_none() && !s.hero_moving(h));
            }
        }
        assert_eq!((punches > 0, hits > 0), (auto, auto), "auto-continue {auto}: {:?}", seen[0]);
    }
}

/// Round 55 (`FUN_0047c600`): a hero has a melee opponent once he strikes at him sword in hand, not on the
/// way there.
#[test]
fn sword_opponent_counts_from_arrival() {
    let Some((mut s, h, g)) = h01_guard_a00() else { return };
    s.actions.npcs.get_mut(&g).unwrap().health = 2000;
    place_near(&mut s, h, g, 110.0);
    assert_eq!(s.hero_sword_opponent(h), None);
    s.order_action(h, Order::Sword, g).unwrap();
    let (mut t, mut seen) = (1u64, vec![vec![]]);
    let mut walked = false;
    for _ in 0..80 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if s.hero_moving(h) {
            walked = true;
            assert_eq!(s.hero_sword_opponent(h), None);
        } else if s.hero_sword_opponent(h) == Some(g) {
            assert!(walked);
            return;
        }
    }
    panic!("he never got there");
}
