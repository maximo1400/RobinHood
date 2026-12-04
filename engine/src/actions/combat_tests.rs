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
            let distance = ground_dist(hero_mover.pos, mover.pos);
            (distance > SHOOT_RANGE
                && nav
                    .find_path(hero_mover.area?, hero_mover.pos, mover.area?, mover.pos)
                    .is_some())
            .then_some((distance, i))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i)| i)
        .expect("mission has no reachable target beyond bow range");
    assert!(ground_dist(s.feet_of(h), s.feet_of(v)) > SHOOT_RANGE);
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
        seen[0].contains(&ids::BOW_DRAW) && seen[0].contains(&ids::BOW_SHOOT),
        "{:?}",
        seen[0]
    );
    assert!(ground_dist(s.feet_of(h), s.feet_of(v)) <= SHOOT_RANGE);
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
    // The guard stands 120 px from the body, facing it.
    let bp = s.feet_of(body);
    place_near(&mut s, guard, body, 120.0);
    let dir = anim::dir_from_vector(bp.0 - s.feet_of(guard).0, 0.0);
    s.sprites[guard].motion.as_deref_mut().unwrap().dir = dir;
    let gp = s.feet_of(guard);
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
    assert_eq!(
        s.actions.heroes[&h].health,
        HERO_HEALTH as i32 - ARROW_DAMAGE as i32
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
    // Without help Robin would lie for ~17 minutes (PC period 500).
    assert!(ko_recovery_ticks(s.actions.heroes[&robin].ko_meter, PC_KO_PERIOD, PC_KO_PERIOD) > 20_000);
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
    assert!(sword::knocks_down(&all[16], 0), "officer thrust (type 2)");
    assert!(sword::knocks_down(&all[0], 9) && !sword::knocks_down(&all[0], 0));
}

/// A crouched Robin is not invulnerable: a guard's sweep (slot 7 / 8, type 4) connects without damage
/// but knocks him flat (`FUN_00483d90`: anim 46, posture 3). He is no longer crouched, gets up (103
/// [inf]), and the next blow hurts him.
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
    // He gets up and stands.
    for _ in 0..200 {
        run(&mut s, &mut t, 1, &[h, g], &mut seen);
        if !s.hero_floored(h) {
            break;
        }
    }
    assert!(!s.hero_floored(h) && !s.crouched(h) && !s.hero_down(h), "anims {:?}", seen[0]);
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
