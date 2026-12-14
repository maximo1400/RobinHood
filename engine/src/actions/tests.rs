use super::*;
use crate::formats::rhs::RhsFrame;
use crate::gamedata::test_game_data;

pub(super) const MISSION: &str = "H02_Not_EC";

fn frame(duration: u16) -> RhsFrame {
    RhsFrame {
        bank_frame: 0,
        duration,
        extra: 0,
        x: 0,
        y: 0,
        flags: 0,
    }
}

fn group(unk: u16, durs: &[u16]) -> RhsGroup {
    RhsGroup {
        unk,
        point: (0, 0),
        anim_id: 0,
        frames: durs.iter().map(|&d| frame(d)).collect(),
    }
}

#[test]
fn key_frame_rule() {
    // Normal: frame `unk`, tick 0.
    assert_eq!(key_tick(&group(2, &[1, 2, 0, 3])), Some(2 + 3));
    // unk 0: frame 1 if frame 0 lasts one tick, else tick 1 of frame 0.
    assert_eq!(key_tick(&group(0, &[0, 4, 4])), Some(1));
    assert_eq!(key_tick(&group(0, &[3, 4, 4])), Some(1));
    // unk at the last frame (n > 2): last tick of frame n−2.
    assert_eq!(key_tick(&group(3, &[1, 1, 2, 5])), Some(2 + 2 + 2));
    // One short frame: no key frame.
    assert_eq!(key_tick(&group(0, &[1])), None);
}

/// Scene with the AI switched off (deterministic), and the clock at `t`.
fn scene() -> Option<(Scene, u64)> {
    let gd = test_game_data()?;
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    Some((s, 1))
}

pub(super) fn hero(s: &Scene, stem: &str) -> usize {
    *s.actions
        .heroes
        .keys()
        .find(|&&h| hero_stem(&s.sprites[h]) == stem)
        .unwrap_or_else(|| panic!("no {stem}"))
}

/// An enemy soldier with all the reaction animations, standing on a walk area.
pub(super) fn soldier(s: &Scene, skip: usize) -> usize {
    let mut v: Vec<usize> = s
        .actions
        .npcs
        .keys()
        .copied()
        .filter(|&i| {
            let sp = &s.sprites[i];
            let a = s.actors.iter().find(|a| {
                a.kind == ActorKind::Soldier && !a.ally && (a.x as i32, a.y as i32) == sp.pos
            });
            let t = AnimTable::new(sp.object());
            a.is_some()
                && s.actions.npcs.get(&i).is_some_and(|n| n.ko_period > 0)
                && !sp.hidden
                && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
                && [
                    ids::HIT,
                    ids::HIT_DEAD,
                    ids::FALL_KO,
                    ids::GET_UP,
                    ids::BODY_LIFTED,
                    ids::BODY_CARRIED,
                    ids::BODY_DROPPED,
                ]
                .iter()
                .all(|&x| t.has(x))
        })
        .collect();
    v.sort_unstable();
    v[skip]
}

/// Put hero `h` `dx` ground pixels to the right of sprite `t` (same walk area).
pub(super) fn place_near(s: &mut Scene, h: usize, t: usize, dx: f32) {
    let tp = s.feet_of(t);
    let (area, layer) = s.sprites[t]
        .motion
        .as_deref()
        .map(|m| (m.area, m.layer))
        .unwrap();
    let p = (tp.0 + dx, tp.1);
    let sp = &mut s.sprites[h];
    let a = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    m.pos = p;
    m.area = area;
    m.layer = layer;
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
}

/// Step `n` ticks, recording the animation changes of `watch`.
pub(super) fn run(s: &mut Scene, t: &mut u64, n: u64, watch: &[usize], seen: &mut [Vec<u16>]) {
    for _ in 0..n {
        *t += 1;
        s.step(*t);
        for (k, &i) in watch.iter().enumerate() {
            let a = s.sprites[i].anim;
            if seen[k].last() != Some(&a) {
                seen[k].push(a);
            }
        }
    }
}

fn contains_seq(v: &[u16], seq: &[u16]) -> bool {
    let mut it = v.iter();
    seq.iter().all(|x| it.any(|y| y == x))
}

#[test]
fn profile_stats() {
    let Some(gd) = test_game_data() else { return };
    let st = Stats::parse(&gd.read(&["DATA", "Configuration", "profile.cpf"]).unwrap()).unwrap();
    let robin = st.pc("RobinHood").unwrap();
    assert_eq!(robin.slots, [1, 2, 4]);
    assert_eq!(robin.ammo[0], 12);
    assert_eq!(robin.health, 100);
    let john = st.pc("LittleJohn").unwrap();
    assert!(john.has_item(ITEM_STRONG_PUNCH));
    assert!(!robin.has_item(ITEM_STRONG_PUNCH));
    assert!(!john.has_item(ITEM_BOW));
    let hp = &st.soldier_health;
    assert!(hp.iter().all(|&h| (20..=400).contains(&h)), "{hp:?}");
    assert_eq!(st.soldier(45), Some(90));
    assert_eq!(st.soldier_sword(45), Some(21));
    assert_eq!(st.soldier(51), Some(90));
    assert_eq!(st.soldier_sword(51), Some(27));
    assert_eq!(st.soldier(54), Some(125));
    // KO recovery period, record +0x7c (FUN_0056a7d0): 64 for ordinary soldiers.
    assert_eq!(st.soldier_ko_period(0), Some(64));
    assert_eq!(st.soldier_ko_period(6), Some(64));
    assert_eq!(st.soldier_ko_period(12), Some(64));
    assert_eq!(st.soldier_ko_period(52), Some(3));
    assert_eq!(st.soldier_ko_period(59), Some(10));
    assert_eq!(st.soldier(65), Some(150));
    assert_eq!(st.soldier_sword(6), Some(15));
    // The "Mechant" crossbowman's 27 is the last record (1-based).
    assert_eq!(sword_index(st.soldier_sword(51), st.swords.len()), Some(26));
}

#[test]
fn crouch_sneak_and_stand() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    for stem in ["RobinHood", "LittleJohn"] {
        let h = hero(&s, stem);
        let mut seen = vec![vec![]];
        s.order_crouch(h, true).unwrap();
        run(&mut s, &mut t, 40, &[h], &mut seen);
        assert!(s.crouched(h));
        assert_eq!(s.sprites[h].anim, ids::CROUCH_IDLE, "{stem}");
        // Sneak: a walk order while crouched uses 16, then idles crouched.
        let p = s.feet_of(h);
        assert!(
            s.order_move(&[h], (p.0 + 40.0, p.1 + 10.0), false) > 0
                || s.order_move(&[h], (p.0 - 40.0, p.1 - 10.0), false) > 0
        );
        run(&mut s, &mut t, 200, &[h], &mut seen);
        assert!(s.crouched(h));
        s.order_crouch(h, false).unwrap();
        run(&mut s, &mut t, 40, &[h], &mut seen);
        assert!(!s.crouched(h));
        assert!(
            contains_seq(
                &seen[0],
                &[
                    ids::CROUCH_DOWN,
                    ids::CROUCH_IDLE,
                    ids::CROUCH_WALK,
                    ids::CROUCH_IDLE,
                    ids::STAND_UP
                ]
            ),
            "{stem}: {:?}",
            seen[0]
        );
        assert!(
            matches!(seen[0].last(), Some(0 | 3)),
            "{stem}: {:?}",
            seen[0]
        );
    }
}

#[test]
fn punches_knock_out_and_soldier_gets_up() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    for (k, stem) in ["LittleJohn", "RobinHood"].into_iter().enumerate() {
        let h = hero(&s, stem);
        let v = soldier(&s, k);
        place_near(&mut s, h, v, 20.0);
        let mut seen = vec![vec![], vec![]];
        let mut punches = 0;
        while s.npc_state(v) == Some(NpcState::Active) && punches < 3 {
            s.order_action(h, Order::Punch, v).unwrap();
            run(&mut s, &mut t, 40, &[h, v], &mut seen);
            punches += 1;
        }
        assert!(
            matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })),
            "{stem}"
        );
        assert!(seen[0].contains(&ids::PUNCH), "{stem}: {:?}", seen[0]);
        assert_eq!(s.sprites[v].anim, ids::FALL_KO);
        assert!(s.sprites[v].anim_hold);
        assert!(s.npc_disabled(v));
        // Little John's strong punch (item 3, 150) drops anyone in one blow.
        if stem == "LittleJohn" {
            assert_eq!(punches, 1);
        }
        let ev = s.drain_action_events();
        assert!(
            ev.iter()
                .any(|e| matches!(e, ActionEvent::KnockedOut { target, .. } if *target == v))
        );
        assert!(ev.iter().any(|e| matches!(
            e,
            ActionEvent::Noise {
                kind: NoiseKind::Punch,
                ..
            }
        )));
        // A knocked-out character can no longer be punched; wake-up follows its KO meter.
        assert!(s.can_order(h, Order::Punch, v).is_err());
        let until = match s.npc_state(v).unwrap() {
            NpcState::KnockedOut { until } => until,
            state => panic!("{state:?}"),
        };
        let remaining = until.saturating_sub(t);
        assert!(remaining > 1, "{stem}: wake tick {until}, now {t}");
        run(&mut s, &mut t, remaining - 1, &[h, v], &mut seen);
        assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })));
        run(&mut s, &mut t, 1, &[h, v], &mut seen);
        assert_eq!(s.npc_state(v), Some(NpcState::Active));
        run(&mut s, &mut t, 40, &[h, v], &mut seen);
        assert!(
            contains_seq(&seen[1], &[ids::FALL_KO, ids::GET_UP, anim::ids::STAND]),
            "{:?}",
            seen[1]
        );
        assert!(
            s.drain_action_events()
                .iter()
                .any(|e| matches!(e, ActionEvent::WokeUp { target, .. } if *target == v))
        );
    }
}

#[test]
fn soldier_punch_duration_matches_profile_meter() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    let h = hero(&s, "RobinHood");
    let v = soldier(&s, 0);
    place_near(&mut s, h, v, 20.0);
    assert_eq!(s.actions.npcs[&v].ko_period, 64);
    // Decoded duration: a health-80 soldier punched for 80 sits at 100 and loses one point per 65 ticks
    // until it is below 30: 71 × 65 = 4615 ticks (184.6 s); the strong punch (150 → 187) takes 10270.
    assert_eq!(ko_recovery_ticks(100, 64, 64), 4_615);
    assert_eq!(ko_recovery_ticks(187, 64, 64), 10_270);
    let expected_meter =
        (u32::from(PUNCH_KO) * 100 / u32::from(s.actions.npcs[&v].ko_scale)) as u16;
    assert!(expected_meter > KO_DOWN_THRESHOLD);

    s.order_action(h, Order::Punch, v).unwrap();
    let mut seen = vec![vec![], vec![]];
    for _ in 0..40 {
        run(&mut s, &mut t, 1, &[h, v], &mut seen);
        if matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })) {
            break;
        }
    }
    assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })));
    assert_eq!(s.actions.npcs[&v].ko_meter, expected_meter);
    assert_eq!(s.actions.npcs[&v].ko_countdown, 64);

    let expected = ko_recovery_ticks(
        expected_meter,
        s.actions.npcs[&v].ko_period,
        s.actions.npcs[&v].ko_period,
    );
    let (knocked_out_tick, until) = s
        .drain_action_events()
        .into_iter()
        .find_map(|e| match e {
            ActionEvent::KnockedOut {
                tick,
                target,
                until,
            } if target == v => Some((tick, until)),
            _ => None,
        })
        .expect("one knock-out event");
    assert_eq!(until - knocked_out_tick, expected);
    run(&mut s, &mut t, expected - 1, &[h, v], &mut seen);
    assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })));
    run(&mut s, &mut t, 1, &[h, v], &mut seen);
    assert_eq!(s.npc_state(v), Some(NpcState::Active));
}

#[test]
fn downed_character_takes_additional_ko_damage() {
    let Some((mut s, _)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    let v = soldier(&s, 0);
    s.on_npc_hit(v, Some(h), Hit { health: 0, ko: 80 });
    assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })));
    let before = s.actions.npcs[&v].ko_meter;
    s.on_npc_hit(v, Some(h), Hit { health: 0, ko: 40 });
    assert!(s.actions.npcs[&v].ko_meter > before);
    assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })));
}

#[test]
fn downed_pc_recovers_at_pc_rate() {
    let Some((mut s, _)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    // Profile `+0x8e` = 64 for every PC (PC vfunc `+0xc0`, `0x49ff60`).
    assert_eq!(s.actions.heroes[&h].ko_period, 64);
    assert_eq!(s.actions.heroes[&h].stats.as_ref().unwrap().ko_period, 64);
    // Scale = current health (100): KO 80 → meter 80.
    s.on_hero_hit(h, None, Hit { health: 0, ko: 80 });
    assert_eq!(s.actions.heroes[&h].ko_meter, 80);
    let duration = ko_recovery_ticks(80, 64, 64);
    assert_eq!(duration, 3_315);
    for tick in 1..duration {
        s.hero_timers(h, tick);
        assert!(s.hero_down(h), "woke early at tick {tick}");
    }
    s.hero_timers(h, duration);
    assert!(!s.hero_down(h));
    assert!(
        s.drain_action_events()
            .iter()
            .any(|e| matches!(e, ActionEvent::WokeUp { target, .. } if *target == h))
    );
}

/// The PC KO scale is the hero's health before the blow (`+0xcc` = `0x49f500`, band member `+0x14`):
/// a wounded hero goes down from a blow a healthy one shrugs off.
#[test]
fn pc_ko_scales_with_current_health() {
    let Some((mut s, _)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    s.on_hero_hit(h, None, Hit { health: 0, ko: 40 });
    assert_eq!(s.actions.heroes[&h].ko_meter, 40);
    assert!(!s.hero_down(h));
    s.actions.heroes.get_mut(&h).unwrap().ko_meter = 0;
    s.actions.heroes.get_mut(&h).unwrap().health = 50;
    // KO applied before the health damage: 40 × 100 / 50 = 80 > 69.
    s.on_hero_hit(h, None, Hit { health: 10, ko: 40 });
    assert_eq!(s.actions.heroes[&h].ko_meter, 80);
    assert_eq!(s.actions.heroes[&h].health, 40);
    assert!(matches!(s.actions.heroes[&h].state, Some(NpcState::KnockedOut { .. })));
}

#[test]
fn ko_meter_state_round_trips_save() {
    let Some((mut s, _)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    let v = soldier(&s, 0);
    let npc_config = &s.actions.npcs[&v];
    let (npc_period, npc_scale) = (npc_config.ko_period, npc_config.ko_scale);
    {
        let hero = s.actions.heroes.get_mut(&h).unwrap();
        hero.ko_meter = 177;
        hero.ko_countdown = 1;
    }
    {
        let npc = s.actions.npcs.get_mut(&v).unwrap();
        npc.ko_meter = 123;
        npc.ko_countdown = 2;
    }
    let mut w = crate::save::codec::BinWriter::new();
    s.actions.serialize_state(&mut w);
    let bytes = w.into_bytes();
    let mut r = crate::save::codec::BinReader::new(&bytes);
    let mut restored = Actions::default();
    restored.restore_state(&mut r).unwrap();

    let hero = &restored.heroes[&h];
    assert_eq!(
        (hero.ko_meter, hero.ko_countdown, hero.ko_period),
        (177, 1, PC_KO_PERIOD)
    );
    let npc = &restored.npcs[&v];
    assert_eq!(
        (npc.ko_meter, npc.ko_countdown, npc.ko_period, npc.ko_scale),
        (123, 2, npc_period, npc_scale)
    );
}

#[test]
fn punch_walks_to_the_target_first() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    let h = hero(&s, "LittleJohn");
    let v = soldier(&s, 2);
    // A start point 90 px away from which the soldier can be reached.
    let started = [90.0, -90.0, 70.0, -70.0].into_iter().any(|dx| {
        place_near(&mut s, h, v, dx);
        s.order_action(h, Order::Punch, v).is_ok() && s.actions.heroes[&h].busy()
    });
    assert!(started);
    let p0 = s.feet_of(h);
    let mut seen = vec![vec![]];
    run(&mut s, &mut t, 200, &[h], &mut seen);
    assert!(
        contains_seq(&seen[0], &[anim::ids::WALK, ids::PUNCH]),
        "{:?}",
        seen[0]
    );
    assert!(ground_dist(p0, s.feet_of(h)) > 30.0);
    assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })));
}

#[test]
fn arrow_flies_and_hits_a_soldier() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    let h = hero(&s, "RobinHood");
    let v = soldier(&s, 0);
    place_near(&mut s, h, v, 220.0);
    // Robin's `profile.cpf` section 2 direct arrow damage is 100 (`0x4502e0`, file +0x26).
    let dmg = s.arrow_damage_of(h);
    assert_eq!(dmg, 100);
    // Give the soldier >100 HP first so we verify exact damage, HIT flinch, and a lethal 2nd arrow.
    s.actions.npcs.get_mut(&v).unwrap().health = 150;
    let hp0 = s.actions.npcs[&v].health;
    assert_eq!(s.actions.heroes[&h].arrows(), 12);
    s.order_action(h, Order::Shoot, v).unwrap();
    let mut seen = vec![vec![], vec![]];
    // Until the arrow leaves.
    let mut flight = Vec::new();
    for _ in 0..120 {
        run(&mut s, &mut t, 1, &[h, v], &mut seen);
        if let Some(p) = s.actions.projectiles.first() {
            let sp = &s.sprites[p.sprite];
            assert!(!sp.hidden);
            flight.push(sp.pos);
        }
        if s.drain_action_events()
            .iter()
            .any(|e| matches!(e, ActionEvent::ArrowLanded { hit: Some(x), .. } if *x == v))
        {
            break;
        }
    }
    // `FUN_0047bb60` + `FUN_004b4260` + `0x4b52b2`: direct shot at 220 px (`< 333.33`) = 1 segment × 4 ticks [bin].
    assert_eq!(flight.len(), 4, "arrow flew {} ticks", flight.len());
    assert!(
        flight.windows(2).all(|w| w[0] != w[1]),
        "arrow moves every tick"
    );
    assert_eq!(s.actions.heroes[&h].arrows(), 11);
    assert_eq!(s.actions.npcs[&v].health, hp0 - dmg as i32);
    // `0x4739cb..0x4739e4`: the blow turns him to where the arrow came from.
    let (hp, vp) = (s.feet_of(h), s.feet_of(v));
    let back = crate::anim::dir_from_vector(hp.0 - vp.0, hp.1 - vp.1);
    let dir = s.sprites[v].motion.as_deref().unwrap().dir;
    assert!(matches!(dir.wrapping_sub(back) & 15, 0 | 1 | 15), "faces {dir}, arrow from {back}");
    run(&mut s, &mut t, 40, &[h, v], &mut seen);
    assert!(
        contains_seq(
            &seen[0],
            &[ids::BOW_DRAW, ids::BOW_SHOOT, ids::BOW_PUT_AWAY]
        ),
        "{:?}",
        seen[0]
    );
    assert!(seen[1].contains(&ids::HIT), "{:?}", seen[1]);
    // Second arrow kills him outright.
    s.order_action(h, Order::Shoot, v).unwrap();
    run(&mut s, &mut t, 60, &[h, v], &mut seen);
    assert_eq!(s.npc_state(v), Some(NpcState::Dead));
    assert_eq!(s.sprites[v].anim, ids::HIT_DEAD);
    assert!(s.actions.projectiles.iter().all(|p| p.landed.is_some()));
    // A fresh light soldier (<= 100 HP) dies in a single Robin arrow.
    let v2 = soldier(&s, 1);
    assert!(s.actions.npcs[&v2].health <= dmg as i32);
    place_near(&mut s, h, v2, 200.0);
    s.order_action(h, Order::Shoot, v2).unwrap();
    let mut seen2 = vec![vec![], vec![]];
    run(&mut s, &mut t, 80, &[h, v2], &mut seen2);
    assert_eq!(s.npc_state(v2), Some(NpcState::Dead));
}

#[test]
fn little_john_has_no_bow() {
    let Some((s, _)) = scene() else { return };
    let h = hero(&s, "LittleJohn");
    let v = soldier(&s, 0);
    assert_eq!(s.can_order(h, Order::Shoot, v), Err("no bow"));
}

#[test]
fn carry_and_drop_a_body() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    for (k, stem) in ["RobinHood", "LittleJohn"].into_iter().enumerate() {
        let h = hero(&s, stem);
        let v = soldier(&s, k);
        place_near(&mut s, h, v, 20.0);
        s.on_npc_hit(
            v,
            Some(h),
            Hit {
                health: 0,
                ko: 1000,
            },
        );
        let frame = s.sprites[v].placement_at(t).unwrap();
        let (w, height) = s.frame_sizes[frame.bank_frame as usize];
        let centre = (
            frame.x as f32 + w as f32 / 2.0,
            frame.y as f32 + height as f32 / 2.0,
        );
        s.sprites[h].hidden = true;
        assert_eq!(
            s.npc_at(centre, t),
            Some(v),
            "body frame centre was not pickable"
        );
        s.sprites[h].hidden = false;
        if stem == "RobinHood" {
            // Only skill-25/26 heroes (Little John, MerryManC) may take a body [bin].
            assert_eq!(s.can_order(h, Order::Carry, v), Err("cannot carry"));
            continue;
        }
        s.can_order(h, Order::Carry, v).unwrap();
        s.order_action(h, Order::Carry, v).unwrap();
        let mut seen = vec![vec![], vec![]];
        run(&mut s, &mut t, 40, &[h, v], &mut seen);
        assert_eq!(s.actions.heroes[&h].carrying, Some(v), "{stem}");
        // Little John lifts with 185 (element 0x65 → order 185, `legup.rs`).
        assert!(seen[0].contains(&s.take_body_anim(h)), "{:?}", seen[0]);
        assert!(
            contains_seq(&seen[1], &[ids::BODY_LIFTED, ids::BODY_CARRIED]),
            "{:?}",
            seen[1]
        );
        // The body rides along.
        let p = s.feet_of(h);
        let n = s.order_move(&[h], (p.0 + 50.0, p.1), false)
            + s.order_move(&[h], (p.0 - 50.0, p.1), false);
        assert!(n > 0);
        let meter_before = s.actions.npcs[&v].ko_meter;
        run(&mut s, &mut t, 80, &[h, v], &mut seen);
        assert!(s.actions.npcs[&v].ko_meter < meter_before);
        assert_eq!(s.sprites[v].pos, s.sprites[h].pos);
        assert_ne!(s.feet_of(h), p);
        // A carried body never wakes: put the meter on the wake edge and keep carrying it.
        {
            let n = s.actions.npcs.get_mut(&v).unwrap();
            n.ko_meter = KO_UP_THRESHOLD;
            n.ko_countdown = 0;
        }
        run(&mut s, &mut t, 3 * 65, &[h, v], &mut seen);
        assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })));
        assert_eq!(s.actions.npcs[&v].ko_meter, KO_UP_THRESHOLD);
        s.order_drop(h).unwrap();
        run(&mut s, &mut t, 30, &[h, v], &mut seen);
        assert!(seen[0].contains(&s.leave_body_anim(h)), "{:?}", seen[0]);
        assert!(seen[1].contains(&ids::BODY_DROPPED));
        assert_eq!(s.actions.heroes[&h].carrying, None);
        assert_eq!(s.actions.npcs[&v].carried_by, None);
        let ev = s.drain_action_events();
        assert!(ev.iter().any(|e| matches!(e, ActionEvent::PickedUp { .. })));
        assert!(ev.iter().any(|e| matches!(e, ActionEvent::Dropped { .. })));
    }
}

/// Little John knocks him out, Tuck (skill 27) ties him: element 0x72 → order 240 (`0x495cfa`), the
/// body lies tied (219) from the key frame on (`0x49a6a6`) [bin].
#[test]
fn tied_soldier_stays_down() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    let john = hero(&s, "LittleJohn");
    let h = hero(&s, "Friar Tuck");
    let v = soldier(&s, 1);
    place_near(&mut s, john, v, 20.0);
    s.order_action(john, Order::Punch, v).unwrap();
    let mut seen = vec![vec![], vec![]];
    run(&mut s, &mut t, 40, &[h, v], &mut seen);
    s.actions.npcs.get_mut(&v).unwrap().money = 0;
    assert_eq!(s.can_order(john, Order::Tie, v), Err("cannot tie"), "no skill 27");
    place_near(&mut s, h, v, 60.0);
    // The plain click offers it, with or without the modifier.
    assert_eq!(s.npc_context_order(h, v, false), Ok(Order::Tie));
    assert_eq!(s.order_context(h, v, true), Ok(Order::Tie));
    // 43 ticks, key frame at 33 [data].
    let mut started = None;
    for _ in 0..200 {
        run(&mut s, &mut t, 1, &[h, v], &mut seen);
        if started.is_none() && s.sprites[h].anim == ids::TIE_UP {
            started = Some(t);
            assert!(ground_dist(s.feet_of(h), s.feet_of(v)) < 30.0, "hands over the body");
        }
        if s.actions.npcs[&v].tied {
            break;
        }
    }
    let d = t - started.expect("order 240");
    assert!((32..=34).contains(&d), "tied {d} ticks into order 240");
    assert!(s.actions.npcs[&v].tied);
    assert_eq!(s.sprites[v].anim, ids::TIED_LIE);
    assert!(!seen[0].contains(&ids::TAKE_BODY), "{:?}", seen[0]);
    // A tied body never wakes: put the meter on the wake edge.
    {
        let n = s.actions.npcs.get_mut(&v).unwrap();
        n.ko_meter = KO_UP_THRESHOLD;
        n.ko_countdown = 0;
    }
    run(&mut s, &mut t, 3 * 65, &[h, v], &mut seen);
    assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })));
    assert_eq!(s.actions.npcs[&v].ko_meter, KO_UP_THRESHOLD);
    assert!(s.npc_disabled(v));
    assert!(
        s.drain_action_events()
            .iter()
            .any(|e| matches!(e, ActionEvent::Tied { target, .. } if *target == v))
    );
}

/// Will (skill 29) finishes off a knocked-out enemy soldier: the plain click offers it after the loot
/// (`0x48c065`, `0x48c1c4`); element 0x45 → order 100, dead at the key frame without a noise (`0x477166`,
/// `0x4737fe`) [bin]. Nobody on his feet, tied, in full armour or of the player's side (`0x48af40`).
#[test]
fn finishing_blow_kills_a_knocked_out_soldier() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    let h = hero(&s, "WillScarlet");
    let robin = hero(&s, "RobinHood");
    let v = soldier(&s, 1);
    place_near(&mut s, h, v, 120.0);
    assert_eq!(s.can_order(h, Order::Finish, v), Err("not knocked out"));
    assert_ne!(s.npc_context_order(h, v, false), Ok(Order::Finish));
    {
        let n = s.actions.npcs.get_mut(&v).unwrap();
        n.ko_meter = 300;
        n.state = NpcState::KnockedOut { until: u64::MAX };
        n.money = 0;
    }
    assert_eq!(s.can_order(robin, Order::Finish, v), Err("cannot finish off"));
    // The plain click never kills: Ctrl is needed (`game::finish_target`).
    assert_ne!(s.npc_context_order(h, v, false), Ok(Order::Finish));
    let set = |s: &mut Scene, tied: bool, armoured: bool| {
        let n = s.actions.npcs.get_mut(&v).unwrap();
        (n.tied, n.armoured) = (tied, armoured);
    };
    set(&mut s, true, false);
    assert_eq!(s.can_order(h, Order::Finish, v), Err("tied"));
    set(&mut s, false, true);
    assert_eq!(s.can_order(h, Order::Finish, v), Err("in full armour"));
    set(&mut s, false, false);
    // What can be looted goes first.
    s.actions.npcs.get_mut(&v).unwrap().money = 10;
    if s.can_order(h, Order::Search, v).is_ok() {
        assert_eq!(s.npc_context_order(h, v, false), Ok(Order::Search));
    }
    s.actions.npcs.get_mut(&v).unwrap().money = 0;
    s.drain_action_events();
    s.order_action(h, Order::Finish, v).unwrap();
    let mut seen = vec![vec![], vec![]];
    let (mut started, mut noises) = (None, 0);
    while s.npc_state(v) != Some(NpcState::Dead) {
        run(&mut s, &mut t, 1, &[h, v], &mut seen);
        assert!(t < 400, "{:?}", seen[0]);
        if s.sprites[h].anim == ids::FINISH_OFF {
            started.get_or_insert(t);
            noises += s.actions.stimuli.noises.iter().filter(|n| n.source == v).count();
        }
    }
    // 15 ticks, key frame at 10 [data].
    let d = t - started.expect("order 100");
    assert!((9..=11).contains(&d), "dead {d} ticks into order 100");
    assert_eq!(noises, 0);
    let evs = s.drain_action_events();
    assert!(evs.iter().any(|e| matches!(e, ActionEvent::Hit { target, source, .. } if *target == v && *source == Some(h))));
    assert!(evs.iter().any(|e| matches!(e, ActionEvent::Died { target, .. } if *target == v)));
    // The body lies on as it was: no death fall.
    run(&mut s, &mut t, 60, &[h, v], &mut seen);
    assert!(!seen[1].contains(&ids::HIT_DEAD), "{:?}", seen[1]);
}

/// A soldier who comes round before the key frame is not finished off (check `0x47708f`) [bin].
#[test]
fn finishing_blow_needs_him_still_out() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    let h = hero(&s, "WillScarlet");
    let v = soldier(&s, 1);
    place_near(&mut s, h, v, 20.0);
    let n = s.actions.npcs.get_mut(&v).unwrap();
    n.ko_meter = 300;
    n.money = 0;
    n.state = NpcState::KnockedOut { until: u64::MAX };
    let health = n.health;
    s.order_action(h, Order::Finish, v).unwrap();
    let mut seen = vec![vec![], vec![]];
    while s.sprites[h].anim != ids::FINISH_OFF {
        run(&mut s, &mut t, 1, &[h, v], &mut seen);
        assert!(t < 100, "{:?}", seen[0]);
    }
    s.wake_character(v, h);
    run(&mut s, &mut t, 60, &[h, v], &mut seen);
    assert_eq!(s.actions.npcs[&v].health, health);
}

/// A soldier who comes round while being tied is not tied (check `0x49cf79` at the key frame) [bin].
#[test]
fn tie_needs_a_body_out_cold() {
    let Some((mut s, mut t)) = scene() else {
        return;
    };
    let h = hero(&s, "Stuteley");
    let v = soldier(&s, 1);
    place_near(&mut s, h, v, 20.0);
    let n = s.actions.npcs.get_mut(&v).unwrap();
    n.ko_meter = 300;
    n.state = NpcState::KnockedOut { until: u64::MAX };
    s.order_action(h, Order::Tie, v).unwrap();
    let mut seen = vec![vec![], vec![]];
    while s.sprites[h].anim != ids::TIE_UP {
        run(&mut s, &mut t, 1, &[h, v], &mut seen);
        assert!(t < 100, "{:?}", seen[0]);
    }
    s.wake_character(v, h);
    run(&mut s, &mut t, 120, &[h, v], &mut seen);
    assert!(!s.actions.npcs[&v].tied);
    assert!(seen[1].contains(&ids::GET_UP), "{:?}", seen[1]);
}

/// `0x48af40` case 3 (`0x48b2e6..0x48b313`) and QuickAction mode 0x10 (`0x4833ef..0x483409`):
/// tying refuses riders (`vfunc +0xf4`), armoured bosses (`vfunc +0xf8`) and forest friendlies
/// on foot (`FUN_0048efa0`) [bin].
#[test]
fn cannot_tie_rider_armoured_boss_or_forest_friendly() {
    let Some((mut s, _)) = scene() else {
        return;
    };
    let h = hero(&s, "Stuteley");
    let v = soldier(&s, 1);
    place_near(&mut s, h, v, 20.0);
    {
        let n = s.actions.npcs.get_mut(&v).unwrap();
        n.ko_meter = 300;
        n.state = NpcState::KnockedOut { until: u64::MAX };
        n.tied = false;
        n.money = 0;
    }
    assert_eq!(s.can_order(h, Order::Tie, v), Ok(()));

    // Rider: refused for tying and context click.
    s.actions.npcs.get_mut(&v).unwrap().rider = true;
    assert_eq!(s.can_order(h, Order::Tie, v), Err("cannot tie a rider"));
    assert_eq!(s.order_context(h, v, false), Err("cannot tie a rider"));
    assert_eq!(s.order_context(h, v, true), Err("cannot tie a rider"));
    s.actions.npcs.get_mut(&v).unwrap().rider = false;

    // Armoured boss: refused for tying and context click.
    s.actions.npcs.get_mut(&v).unwrap().armoured = true;
    assert_eq!(s.can_order(h, Order::Tie, v), Err("in full armour"));
    assert_eq!(s.order_context(h, v, false), Err("in full armour"));
    assert_eq!(s.order_context(h, v, true), Err("in full armour"));
    s.actions.npcs.get_mut(&v).unwrap().armoured = false;

    // Forest friendly on foot (`FUN_0048efa0`: side 0, forest, !rider): refused only in forest levels.
    let k = s.ai.npc_of(v).unwrap();
    s.ai.npcs[k].role = crate::ai::Role::Friendly;
    s.level.forest = false;
    assert_eq!(s.can_order(h, Order::Tie, v), Ok(()));
    s.level.forest = true;
    assert_eq!(s.can_order(h, Order::Tie, v), Err("friendly in the forest"));
    assert_eq!(s.order_context(h, v, false), Err("friendly in the forest"));
}

/// Element 0xa1 (`FUN_00464630`) after waking a teammate or healing him: the idle of the lying posture
/// with the KO flag cleared is the get-up 49 (`0x47245c`, `0x4724e7`); a healed hero on his feet plays
/// nothing (0x16 / 0x17 are barks, vfunc `+0x104` = `0x49bfd0`) [bin].
#[test]
fn healed_or_woken_hero_only_gets_up() {
    for ko in [true, false] {
        let Some((mut s, mut t)) = scene() else {
            return;
        };
        let by = hero(&s, "LittleJohn");
        let r = hero(&s, "RobinHood");
        let x = s.actions.heroes.get_mut(&r).unwrap();
        x.health = 20;
        if ko {
            x.ko_meter = 300;
            x.state = Some(NpcState::KnockedOut { until: u64::MAX });
        }
        let mut seen = vec![vec![]];
        s.heal(by, r);
        run(&mut s, &mut t, 60, &[r], &mut seen);
        assert_eq!(s.actions.heroes[&r].health, 95);
        assert!(!s.hero_down(r));
        assert_eq!(seen[0].contains(&ids::GET_UP), ko, "{:?}", seen[0]);
    }
}

#[test]
fn ai_leaves_a_knocked_out_soldier_alone() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    let mut t = 1;
    let h = hero(&s, "LittleJohn");
    let v = soldier(&s, 3);
    place_near(&mut s, h, v, 20.0);
    s.order_action(h, Order::Punch, v).unwrap();
    let mut seen = vec![vec![], vec![]];
    run(&mut s, &mut t, 30, &[h, v], &mut seen);
    assert!(
        matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })),
        "{:?}",
        seen
    );
    let p = s.feet_of(v);
    run(&mut s, &mut t, 200, &[h, v], &mut seen);
    assert_eq!(s.feet_of(v), p);
    assert_eq!(s.sprites[v].anim, ids::FALL_KO);
}

#[test]
fn search_body_wins_emb02_steal_mission() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "Emb02_FoC_MK").unwrap();
    let mut rt = crate::script::ScriptRuntime::load(&gd, &s)
        .unwrap()
        .unwrap();
    rt.popup_auto_close = Some(10);
    rt.start(&s);

    let robin = hero(&s, "RobinHood");
    let tc = s
        .actions
        .npcs
        .iter()
        .find(|(_, n)| n.money == 4000)
        .map(|(&i, _)| i)
        .expect("Emb02 TaxeCollector with 4000 wealth");

    // Step 1: order Robin to knock out the Tax Collector (walks via pathfinding if needed).
    s.ai.enabled = false;
    s.order_action(robin, Order::Punch, tc).unwrap();
    for t in 1..=800 {
        s.step(t);
        rt.tick(&mut s);
        if matches!(s.npc_state(tc), Some(NpcState::KnockedOut { .. })) {
            break;
        }
    }
    assert!(matches!(s.npc_state(tc), Some(NpcState::KnockedOut { .. })));

    // Step 2: right-click context on the downed body with money picks Order::Search, steals the
    // 4000 purse into EngineHost::purse, zeroes property 1, and triggers CheckVictoryCondition == 1.
    assert_eq!(s.order_context(robin, tc, false), Ok(Order::Search));
    let mut stole = false;
    for t in (s.actions.now + 1)..=(s.actions.now + 200) {
        s.step(t);
        rt.tick(&mut s);
        if s.drain_action_events()
            .iter()
            .any(|e| matches!(e, ActionEvent::Stole { target, amount: 4000, .. } if *target == tc))
        {
            stole = true;
        }
        if rt.outcome().is_some() {
            break;
        }
    }
    assert!(stole, "expected ActionEvent::Stole");
    assert_eq!(s.actions.npcs[&tc].money, 0);
    assert_eq!(rt.host.purse, 4000);
    assert_eq!(rt.outcome(), Some(crate::script::host::Outcome::Victory));
    // Now that the body has been searched, Robin has nothing left to do with it: only
    // Little John / MerryManC may carry bodies [bin].
    assert_ne!(s.order_context(robin, tc, false), Ok(Order::Search));
    assert_eq!(s.can_order(robin, Order::Carry, tc), Err("cannot carry"));
}

#[test]
fn pickpocket_unaware_npc_and_crouched_search() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "Emb08_FoA_JMS").unwrap();
    s.ai.enabled = false;
    let mut rt = crate::script::ScriptRuntime::load(&gd, &s)
        .unwrap()
        .unwrap();
    rt.popup_auto_close = Some(10);
    rt.start(&s);

    let robin = hero(&s, "RobinHood");
    let tc = s
        .actions
        .npcs
        .iter()
        .find(|(_, n)| n.money == 3000)
        .map(|(&i, _)| i)
        .expect("Emb08 TaxeCollector with 3000 wealth");

    // Standing unaware civilian with money: context picks Order::Pickpocket (anim 124).
    assert_eq!(s.order_context(robin, tc, false), Ok(Order::Pickpocket));
    let mut seen_pickpocket = false;
    for t in 1..=800 {
        s.step(t);
        rt.tick(&mut s);
        if s.sprites[robin].anim == ids::PICKPOCKET {
            seen_pickpocket = true;
        }
        if rt.outcome().is_some() {
            break;
        }
    }
    assert!(seen_pickpocket, "expected anim 124 (PICKPOCKET)");
    assert_eq!(rt.host.purse, 3000);
    assert_eq!(s.actions.npcs[&tc].money, 0);
    assert_eq!(rt.outcome(), Some(crate::script::host::Outcome::Victory));

    // Alerted NPC cannot be pickpocketed; crouched Robin uses SEARCH_BODY_CROUCHED (282).
    let mut s2 = Scene::load(&gd, "Emb07_FoB_JMS").unwrap();
    let robin2 = hero(&s2, "RobinHood");
    let tc2 = s2
        .actions
        .npcs
        .iter()
        .find(|(_, n)| n.money == 4500)
        .map(|(&i, _)| i)
        .unwrap();
    if let Some(k) = s2.ai.npc_of(tc2) {
        s2.ai.npcs[k].main = crate::ai::main_state::SEEKING;
    }
    assert_eq!(
        s2.can_order(robin2, Order::Pickpocket, tc2),
        Err("target is alerted")
    );

    s2.ai.enabled = false;
    place_near(&mut s2, robin2, tc2, 20.0);
    s2.on_npc_hit(
        tc2,
        Some(robin2),
        Hit {
            health: 0,
            ko: 1000,
        },
    );
    s2.order_crouch(robin2, true).unwrap();
    let mut t = 1;
    let mut seen = vec![vec![]];
    run(&mut s2, &mut t, 30, &[robin2], &mut seen);
    assert!(s2.crouched(robin2));
    s2.order_action(robin2, Order::Search, tc2).unwrap();
    run(&mut s2, &mut t, 50, &[robin2], &mut seen);
    assert!(
        seen[0].contains(&ids::SEARCH_BODY_CROUCHED),
        "{:?}",
        seen[0]
    );
    assert_eq!(s2.actions.purse, 4500);
}

/// A visible shootable `BOOM` target sprite (a clone of `h`'s sprite) placed at map point `tp`;
/// returns its sprite and `targets` index.
fn spawn_bow_target(s: &mut Scene, h: usize, tp: (i32, i32)) -> (usize, usize) {
    let mut sp = s.sprites[h].clone();
    sp.kind = SpriteKind::Target;
    sp.hidden = false;
    sp.motion = None;
    sp.walk = None;
    sp.pos = tp;
    sp.origin = tp;
    let si = s.sprites.len();
    s.sprites.push(sp);
    let ti = s.world.targets.targets.len();
    s.world.targets.targets.push(crate::world::TargetItem {
        index: ti,
        sprite: Some(si),
        initial_flags: crate::world::TARGET_FLAG_ARROW,
        flags: crate::world::TARGET_FLAG_ARROW,
        x: tp.0 as i16,
        y: tp.1 as i16,
        z: 0,
        sight_area: -1,
        facing: 0,
        anim: 0,
        area: 0,
        layer: 0,
        rhs: String::new(),
        object: String::new(),
        poly: Vec::new(),
        script: None,
        active: true,
    });
    (si, ti)
}

/// Playtest R43 ("the targets that trigger the traps are too permissive in the distance"): a bow
/// shot at a `BOOM` target is taken only from within range, measured as `FUN_0047b8a0` does
/// (`|(dx, 1.33·dy)|² < range²`), and out of range it is refused (`FUN_004df070` posts nothing)
/// instead of walking the hero over. Town mission: the plain 400 px.
#[test]
fn bow_target_range_is_checked_not_walked() {
    let Some((mut s, mut t)) = scene() else { return };
    assert!(!s.level.forest);
    let h = hero(&s, "RobinHood");
    // Only the range matters here: no walls in the way of the shot below.
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let range = s.shoot_range_of(h);
    assert_eq!(range, 400.0);
    let hp = s.feet_of(h);
    let at = |dx: f32, dy: f32| ((hp.0 + dx).round() as i32, (hp.1 + dy).round() as i32);
    // The target's own point lies 25 under the bow hand: the downhill bonus is tan(0.3) · 25 = 7.7.
    let (far, _) = spawn_bow_target(&mut s, h, at(range + 9.0, 0.0));
    let (near, _) = spawn_bow_target(&mut s, h, at(range - 2.0, 0.0));
    // 266 px down: 1.33 · 266 = 354 < 400, but 1 / ISO_Y · 266 = 464 (the ground metric) would refuse.
    let (below, below_ti) = spawn_bow_target(&mut s, h, at(0.0, 266.0));
    assert!(ground_dist(hp, s.feet_of(below)) > range);
    assert_eq!(s.can_shoot_target(h, far), Err("out of range"));
    assert_eq!(s.order_shoot_target(h, far), Err("out of range"));
    assert!(s.actions.heroes[&h].steps.is_empty(), "no walk-up queued");
    let mut seen = vec![vec![]];
    run(&mut s, &mut t, 30, &[h], &mut seen);
    assert_eq!(s.feet_of(h), hp, "Robin stays put");
    assert!(s.target_in_bow_range(h, near));
    assert!(s.target_in_bow_range(h, below), "y stretched by 1.33, not 1 / ISO_Y");
    s.order_shoot_target(h, below).expect("in range below");
    run(&mut s, &mut t, 200, &[h], &mut seen);
    assert_eq!(s.feet_of(h), hp, "shot where he stood");
    assert_eq!(
        s.world.targets.drain_events(),
        vec![crate::world::TargetEvent::Arrow { target: below_ti, hero: h }]
    );
}

/// `order_shoot_target` shoots `SpriteKind::Target` (`BOOM` objects) and records the hit in
/// `drain_target_arrow_hits`, and `Step::Play { effect: Effect::Shoot }` approaching back inside
/// `SHOOT_RANGE` stops cleanly instead of self-cancelling.
#[test]
fn shoot_target_records_hit_and_approach_does_not_self_cancel() {
    let Some((mut s, mut t)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    // Spawn a visible `SpriteKind::Target` (`BOOM`) 180 px from Robin.
    let mut target_sp = s.sprites[h].clone();
    let hp = s.feet_of(h);
    let tp = ((hp.0 + 180.0).round() as i32, hp.1.round() as i32);
    target_sp.kind = SpriteKind::Target;
    target_sp.hidden = false;
    target_sp.motion = None;
    target_sp.walk = None;
    target_sp.pos = tp;
    target_sp.origin = tp;
    let target_idx = s.sprites.len();
    s.sprites.push(target_sp);
    let ti = s.world.targets.targets.len();
    s.world.targets.targets.push(crate::world::TargetItem {
        index: ti,
        sprite: Some(target_idx),
        initial_flags: crate::world::TARGET_FLAG_ARROW,
        flags: crate::world::TARGET_FLAG_ARROW,
        x: tp.0 as i16,
        y: tp.1 as i16,
        z: 0,
        sight_area: -1,
        facing: 0,
        anim: 0,
        area: 0,
        layer: 0,
        rhs: String::new(),
        object: String::new(),
        poly: Vec::new(),
        script: None,
        active: true,
    });

    let arrows0 = s.actions.heroes[&h].arrows();
    s.order_shoot_target(h, target_idx).unwrap();
    let mut seen = vec![vec![]];
    run(&mut s, &mut t, 120, &[h], &mut seen);
    assert_eq!(s.actions.heroes[&h].arrows(), arrows0 - 1);
    assert!(s.drain_target_arrow_hits().is_empty());
    assert_eq!(
        s.world.targets.drain_events(),
        vec![crate::world::TargetEvent::Arrow { target: ti, hero: h }]
    );

    // Simulate `Step::Play { effect: Effect::Shoot }` when target drifts past SHOOT_RANGE during
    // `BOW_DRAW`, triggers an approach, and then comes back inside `SHOOT_RANGE`: must shoot, not cancel.
    let v = soldier(&s, 0);
    let nav = s.nav.clone().unwrap();
    let ha = s.sprites[h].motion.as_deref().unwrap().area.unwrap();
    let hp0 = s.feet_of(h);
    // Pick walkable, reachable near (< SHOOT_RANGE) and far (> SHOOT_RANGE) spots for `v`.
    let place_char = |s: &mut Scene, idx: usize, area: usize, pos: (f32, f32)| {
        let layer = nav.areas[area].layer;
        let sp = &mut s.sprites[idx];
        let a = sp.object().anchor;
        if let Some(m) = sp.motion.as_deref_mut() {
            m.pos = pos;
            m.area = Some(area);
            m.layer = layer;
            m.path.clear();
            m.next = 0;
        }
        sp.pos = (pos.0.round() as i32, pos.1.round() as i32);
        sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    };
    let all_wps: Vec<(usize, (f32, f32))> = nav
        .areas
        .iter()
        .enumerate()
        .flat_map(|(ai, area)| area.waypoints.iter().map(move |&wp| (ai, wp)))
        .collect();
    let (near_a, near_p) = all_wps
        .iter()
        .copied()
        .filter(|&(ai, p)| {
            let d = ground_dist(hp0, p);
            d > 120.0
                && d < SHOOT_RANGE - 100.0
                && nav.find_path_caps(ha, hp0, ai, p, crate::nav::Caps::ALL).is_some()
        })
        .min_by(|a, b| ground_dist(hp0, a.1).total_cmp(&ground_dist(hp0, b.1)))
        .expect("reachable near waypoint for shoot approach test");
    let (far_a, far_p) = all_wps
        .iter()
        .copied()
        .filter(|&(ai, p)| {
            let d = ground_dist(hp0, p);
            d > SHOOT_RANGE + 40.0
                && d < SHOOT_RANGE + 220.0
                && nav.find_path_caps(ha, hp0, ai, p, crate::nav::Caps::ALL).is_some()
        })
        .min_by(|a, b| ground_dist(hp0, a.1).total_cmp(&ground_dist(hp0, b.1)))
        .expect("reachable far waypoint for shoot approach test");
    place_char(&mut s, v, near_a, near_p);
    s.drain_action_events();
    s.order_action(h, Order::Shoot, v).unwrap();
    // Step until `BOW_DRAW` starts, then pull target onto walkable `far_p` beyond `SHOOT_RANGE`
    // so `Step::Play` enters its shoot-approach, walks back in range, and shoots without cancelling.
    let mut fired = false;
    let mut cancelled = false;
    let mut pulled = false;
    for _ in 0..400 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if !pulled && s.sprites[h].anim == ids::BOW_DRAW {
            pulled = true;
            place_char(&mut s, v, far_a, far_p);
        }
        for e in s.drain_action_events() {
            fired |= matches!(e, ActionEvent::ArrowShot { by, target, .. } if by == h && target == v);
            cancelled |= matches!(e, ActionEvent::Cancelled { hero, .. } if hero == h);
        }
        if fired {
            break;
        }
    }
    assert!(pulled, "BOW_DRAW never started");
    assert!(fired && !cancelled, "shoot approach self-cancelled: fired={fired} cancelled={cancelled}");
}

/// `is_hostile_npc` distinguishes hostile enemy guards from civilians, allies, and heroes;
/// `order_context` never punches or sword-attacks standing non-hostile NPCs.
#[test]
fn is_hostile_npc_and_order_context_skip_non_hostiles() {
    let Some((mut s, _)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    let guard = soldier(&s, 0);
    assert!(s.is_hostile_npc(guard));
    assert!(!s.is_hostile_npc(h));

    // Any civilian in the mission is non-hostile and cannot be punched by `order_context`.
    if let Some((&civ, _)) = s.actions.npcs.iter().find(|(_, n)| n.is_civilian) {
        assert!(!s.is_hostile_npc(civ));
        s.actions.npcs.get_mut(&civ).unwrap().money = 0;
        assert_eq!(s.order_context(h, civ, false), Err("not hostile"));
        // The armed punch (element 0x56, `0x47ac90`) works on the sheriff's civilians only, the strangle
        // and the bow on none (the sword gesture only takes enemies in `main.rs`).
        let k = s.ai.npc_of(civ).unwrap();
        let a = s.ai.npcs[k].actor;
        for sheriff in [true, false] {
            s.actors[a].sheriff_civilian = sheriff;
            assert_eq!(s.can_order(h, Order::Punch, civ).is_ok(), sheriff);
            for o in [Order::Strangle, Order::Shoot] {
                assert!(s.can_order(h, o, civ).is_err(), "{o:?}");
            }
            assert_eq!(s.order_context(h, civ, false), Err("not hostile"));
        }
    }
    // A friendly (ally) AI role is also non-hostile and rejected by `order_context`.
    if let Some(k) = s.ai.npc_of(guard) {
        s.ai.npcs[k].role = crate::ai::Role::Friendly;
        assert!(!s.is_hostile_npc(guard));
        assert_eq!(s.order_context(h, guard, false), Err("not hostile"));
        // Restoring Guard role allows normal context punch/sword again.
        s.ai.npcs[k].role = crate::ai::Role::Guard;
        assert!(s.is_hostile_npc(guard));
        assert!(matches!(s.order_context(h, guard, false), Ok(Order::Punch | Order::Sword)));
    }
}

/// Melee fatigue (`human +0x1cc`, element `0x44` -> order `0x65` / anim `101`, `FUN_00481d40`):
/// rises by `strike.fatigue_cost()` (`FUN_005c1fb0`), exhausts at `>= 100` draining `-5/tick`
/// until `0`, and recovers `endurance / 10` every 64 stationary out-of-combat ticks (`FUN_00471b00`).
#[test]
fn melee_fatigue_rises_exhausts_and_decays_for_hero_and_soldier() {
    let Some((mut s, _)) = scene() else { return };
    s.ai.enabled = false;
    s.actions.auto_continue_melee = false;
    let robin = hero(&s, "RobinHood");
    let john = hero(&s, "LittleJohn");
    let guard = (0..16)
        .map(|k| soldier(&s, k))
        .find(|&i| !s.usable_strikes(i).is_empty())
        .expect("melee guard in H02");

    // Profile.cpf combat extras: PC melee skill (+0x38) and endurance (+0x3a).
    assert_eq!(s.melee_skill(robin), 20);
    assert_eq!(s.endurance(robin), 50);
    assert_eq!(s.melee_skill(john), 30);
    assert_eq!(s.endurance(john), 70);
    assert!(s.endurance(guard) > 0, "soldier endurance should be parsed");

    // Place Robin next to a tough guard so he can land two heavy 50-fatigue sweeps (slots 7 & 8).
    let gp = s.feet_of(guard);
    {
        let m = s.sprites[robin].motion.as_deref_mut().unwrap();
        m.pos = (gp.0 + 30.0, gp.1);
        m.path.clear();
        m.next = 0;
        s.sprites[robin].pos = m.feet();
    }
    s.actions.npcs.get_mut(&guard).unwrap().health = 500;
    s.actions.npcs.get_mut(&guard).unwrap().ko_scale = 500;

    let mut t = 0u64;
    s.order_sword_strike(robin, guard, 7).expect("first sweep");
    for _ in 0..80 {
        t += 1;
        s.step(t);
        if !s.actions.heroes[&robin].busy() {
            break;
        }
    }
    assert_eq!(s.melee_fatigue(robin), 50, "sweep slot 7 should add 50 fatigue");
    assert!(!s.is_exhausted(robin));

    // Second 50-fatigue sweep reaches 100 -> triggers order 0x65 (anim 101) exhaustion.
    s.actions.npcs.get_mut(&guard).unwrap().state = NpcState::Active;
    s.actions.npcs.get_mut(&guard).unwrap().ko_meter = 0;
    s.order_sword_strike(robin, guard, 8).expect("second sweep");
    let mut saw_exhausted = false;
    let mut saw_pant_anim = false;
    for _ in 0..80 {
        t += 1;
        s.step(t);
        if s.is_exhausted(robin) {
            saw_exhausted = true;
            saw_pant_anim |= s.sprites[robin].anim == crate::actions::sword::FATIGUE_EXHAUSTED_ANIM;
            assert_eq!(s.can_order(robin, Order::Sword, guard), Err("exhausted"));
            break;
        }
    }
    assert!(saw_exhausted, "hero should exhaust at fatigue >= 100");
    assert!(saw_pant_anim, "exhausted hero should play anim 101");

    // Stepping drains fatigue by -5/tick down to 0 and exits exhaustion once the anim completes.
    for _ in 0..60 {
        t += 1;
        s.step(t);
        if !s.is_exhausted(robin) {
            break;
        }
    }
    assert!(!s.is_exhausted(robin), "hero should recover from exhaustion");
    assert_eq!(s.melee_fatigue(robin), 0);

    // Out-of-combat stationary recovery (`FUN_00471b00`): -endurance/10 (-5 for Robin) per 64 ticks.
    s.set_melee_fatigue(robin, 30);
    for _ in 0..64 {
        t += 1;
        s.step(t);
    }
    assert_eq!(s.melee_fatigue(robin), 25, "stationary Robin should recover 5 fatigue over 64 ticks");

    // Soldier exhaustion: pushing a guard to fatigue >= 100 via a sword strike makes them pant too.
    s.actions.npcs.get_mut(&guard).unwrap().recover_at = None;
    s.actions.npcs.get_mut(&guard).unwrap().state = NpcState::Active;
    s.actions.npcs.get_mut(&guard).unwrap().ko_meter = 0;
    let guard_slot = s.usable_strikes(guard).into_iter().next().expect("guard has a melee strike");
    let cost = s.sword_of(guard).unwrap().fatigue_cost(guard_slot);
    s.set_melee_fatigue(guard, crate::actions::sword::FATIGUE_LIMIT.saturating_sub(cost).max(95));
    assert!(s.npc_strike(guard, robin, guard_slot));
    let mut guard_exhausted = false;
    for _ in 0..80 {
        t += 1;
        s.step(t);
        if s.is_exhausted(guard) {
            guard_exhausted = true;
            assert!(s.npc_busy(guard));
            assert_eq!(s.sprites[guard].anim, crate::actions::sword::FATIGUE_EXHAUSTED_ANIM);
            break;
        }
    }
    assert!(guard_exhausted, "soldier should exhaust at fatigue >= 100");
    for _ in 0..60 {
        t += 1;
        s.step(t);
        if !s.is_exhausted(guard) {
            break;
        }
    }
    assert!(!s.is_exhausted(guard), "soldier should recover from exhaustion");
    assert_eq!(s.melee_fatigue(guard), 0);
}

/// Difficulty scaling (`0x438710`): scales enemy soldiers' melee skill (`0x4a1cc0`, ×0.5/1.0/2.0
/// capped at 100), ranged skill (`0x4a5ba0`, ×0.5/1.0/2.0 capped at 100), tactical/intel skill
/// (`0x438600`, ×0.5/1.0/2.0 capped at 100), and non-armoured health (`0x4a1d00`/`0x435ec6`,
/// ×0.5/1.0/1.5), leaving PCs and allied soldiers (`vfunc +0x130 == 0`) untouched.
#[test]
fn difficulty_scaling_scales_enemy_soldier_stats_only() {
    let Some(gd) = test_game_data() else { return };
    // Emb01 has PCs, enemy melee guards, enemy archers, and allied Merry Men (`SDMD`).
    let mut s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
    let robin = hero(&s, "RobinHood");
    let enemy_melee = s
        .ai
        .npcs
        .iter()
        .find(|n| n.role == crate::ai::Role::Guard && !n.ranged && s.melee_skill(n.sprite) > 0 && !s.actions.npcs[&n.sprite].armoured)
        .expect("enemy melee guard")
        .sprite;
    let ally = s
        .ai
        .npcs
        .iter()
        .find(|n| n.role == crate::ai::Role::Friendly && s.melee_skill(n.sprite) > 0)
        .expect("allied merry man")
        .sprite;

    // Normal (difficulty 1): baseline values.
    assert_eq!(s.difficulty(), 1);
    let robin_normal = s.melee_skill(robin);
    let ally_normal = s.melee_skill(ally);
    let ally_hp_normal = s.actions.npcs[&ally].max_health;
    let guard_skill_normal = s.melee_skill(enemy_melee);
    let guard_intel_normal = s.soldier_intel(enemy_melee);
    let guard_hp_normal = s.actions.npcs[&enemy_melee].max_health;

    // Easy (difficulty 0): enemy melee/intel ×0.5, non-armoured enemy health ×0.5; PC & ally unchanged.
    s.set_difficulty(0);
    assert_eq!(s.melee_skill(robin), robin_normal);
    assert_eq!(s.melee_skill(ally), ally_normal);
    assert_eq!(s.actions.npcs[&ally].max_health, ally_hp_normal);
    assert_eq!(s.melee_skill(enemy_melee), guard_skill_normal / 2);
    assert_eq!(s.soldier_skill(enemy_melee), guard_skill_normal / 2);
    assert_eq!(s.soldier_intel(enemy_melee), guard_intel_normal / 2);
    assert_eq!(s.actions.npcs[&enemy_melee].max_health, guard_hp_normal / 2);
    assert_eq!(s.actions.npcs[&enemy_melee].health, i32::from(guard_hp_normal / 2));

    // Hard (difficulty 2): enemy melee/intel ×2.0 capped at 100, non-armoured enemy health ×1.5.
    s.set_difficulty(2);
    assert_eq!(s.melee_skill(robin), robin_normal);
    assert_eq!(s.melee_skill(ally), ally_normal);
    assert_eq!(s.actions.npcs[&ally].max_health, ally_hp_normal);
    assert_eq!(s.melee_skill(enemy_melee), (guard_skill_normal * 2).min(100));
    assert_eq!(s.soldier_intel(enemy_melee), (guard_intel_normal * 2).min(100));
    let expected_hard_hp = (f32::from(guard_hp_normal) * 1.5) as u16;
    assert_eq!(s.actions.npcs[&enemy_melee].max_health, expected_hard_hp);
    assert_eq!(s.actions.npcs[&enemy_melee].health, i32::from(expected_hard_hp));

    // Ranged skill (`0x4a5ba0`) on an enemy archer in H02_Not_EC: ×0.5 / ×1.0 / ×2.0 capped at 100 + drunk.
    let mut s2 = Scene::load(&gd, "H02_Not_EC").unwrap();
    let archer = s2
        .ai
        .npcs
        .iter()
        .find(|n| n.role == crate::ai::Role::Guard && s2.ranged_skill(n.sprite) > 0)
        .expect("enemy archer in H02")
        .sprite;
    let r_norm = s2.ranged_skill(archer);
    s2.set_difficulty(0);
    assert_eq!(s2.ranged_skill(archer), r_norm / 2);
    s2.set_difficulty(2);
    assert_eq!(s2.ranged_skill(archer), (r_norm * 2).min(100));
    s2.set_difficulty(1);
    s2.actions.npcs.get_mut(&archer).unwrap().drunk = 50;
    assert_eq!(s2.ranged_skill(archer), (f32::from(r_norm) * 0.5) as u16);
}

/// P1-2 regression: Friar Tuck and Will Scarlet lack punch anim 123, so right-clicking an
/// unalerted hostile guard via `order_context` falls back to `Order::Sword` (matching
/// `context_cursor`).
#[test]
fn sword_only_heroes_attack_unalerted_guard_via_order_context() {
    let Some(gd) = test_game_data() else { return };
    for stem in ["Friar Tuck", "WillScarlet"] {
        let mut s = Scene::load(&gd, "H04_Lei_VL").unwrap();
        let h = hero(&s, stem);
        let guard = s
            .ai
            .npcs
            .iter()
            .find(|n| {
                n.role == crate::ai::Role::Guard
                    && !s.npc_alerted(n.sprite)
                    && !s.sprites[n.sprite].hidden
                    && s.actions.npcs.get(&n.sprite).is_some_and(|a| !a.down())
            })
            .expect("unalerted hostile guard in H04")
            .sprite;
        assert_eq!(s.can_order(h, Order::Punch, guard), Err("cannot punch"), "{stem}");
        assert_eq!(s.can_order(h, Order::Sword, guard), Ok(()), "{stem}");
        assert_eq!(s.npc_context_order(h, guard, false), Ok(Order::Sword), "{stem}");
        assert_eq!(s.order_context(h, guard, false), Ok(Order::Sword), "{stem}");
    }
}

#[test]
fn heroes_and_soldiers_get_profile_experience() {
    let Some((s, _)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    // `0x51d480`: combat = section 3 `+0x38` (20), archery = `+0x36` (100); vfunc `+0x128` = `+0x36`.
    assert_eq!(s.actions.experience[&h].level, [20, 100]);
    assert_eq!(s.ranged_skill(h), 100);
    let v = soldier(&s, 0);
    let e = s.actions.experience[&v];
    assert_eq!(e.level[0], i32::from(s.actions.soldier_skills[&v]));
    assert_eq!(e.level[1], i32::from(s.actions.soldier_ranged_skills[&v]));
}

#[test]
fn missed_arrows_scatter_by_archery_level() {
    let Some((mut s, _)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    // At 400 px Robin's hit chance is 50% (`FUN_004500c0`).
    assert_eq!(s.ranged_profile_of(h).unwrap().hit_chance(100, 400), 50);
    s.actions.rng = 7;
    s.actions.experience.get_mut(&h).unwrap().level[1] = 0;
    let mut moved = 0;
    for _ in 0..200 {
        let j = s.arrow_scatter(h, 400.0);
        for c in [j.0, j.1, j.2] {
            // `rand() % 5 − 2` per velocity component.
            assert!(c.abs() <= 2.0 && c.fract() == 0.0, "{c}");
        }
        moved += usize::from(j != (0.0, 0.0, 0.0));
    }
    assert!(moved > 40, "only {moved} of 200 shots scattered");
    // Deterministic for a given RNG state.
    s.actions.rng = 7;
    let a = s.arrow_scatter(h, 400.0);
    s.actions.rng = 7;
    assert_eq!(s.arrow_scatter(h, 400.0), a);
    // A master archer (level 100) never scatters (`1 − 0.01 · 100 = 0`).
    s.actions.experience.get_mut(&h).unwrap().level[1] = 100;
    for _ in 0..50 {
        assert_eq!(s.arrow_scatter(h, 400.0), (0.0, 0.0, 0.0));
    }
}

#[test]
fn arrow_kill_gives_the_shooter_archery_experience() {
    let Some((mut s, mut t)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    let v = soldier(&s, 1);
    place_near(&mut s, h, v, 200.0);
    s.actions.npcs.get_mut(&v).unwrap().health = 50;
    s.actions.experience.insert(h, stats::Experience { level: [20, 100], progress: [0, 0] });
    s.order_action(h, Order::Shoot, v).unwrap();
    let mut seen = vec![vec![], vec![]];
    run(&mut s, &mut t, 80, &[h, v], &mut seen);
    assert_eq!(s.npc_state(v), Some(NpcState::Dead));
    // `0x4739af`: +20 archery points; level 100 only accumulates progress, no level-up score.
    assert_eq!(s.actions.experience[&h].progress, [0, stats::ARROW_KILL_XP]);
    assert_eq!(s.actions.level_ups, 0);
    // Experience survives a save round trip (mission save v16).
    let mut w = crate::save::codec::BinWriter::new();
    s.actions.serialize_state(&mut w);
    let bytes = w.into_bytes();
    let mut r = crate::save::codec::BinReader::new(&bytes);
    let mut restored = Actions::default();
    restored.restore_state(&mut r).unwrap();
    assert_eq!(restored.experience, s.actions.experience);
}

/// Round 49 review of commit 443d870: `Order::Finish` cancelled before key frame leaves the
/// soldier alive, a body picked up or tied by another hero is not killed, and a full mission
/// save/load mid-animation completes the kill cleanly once.
#[test]
fn finishing_blow_edge_cases_and_save_load() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let will = hero(&s, "WillScarlet");
    let john = hero(&s, "LittleJohn");
    let v = soldier(&s, 1);
    place_near(&mut s, will, v, 20.0);
    place_near(&mut s, john, v, 20.0);
    let set_ko = |s: &mut Scene, v: usize| {
        let n = s.actions.npcs.get_mut(&v).unwrap();
        n.ko_meter = 300;
        n.money = 0;
        n.tied = false;
        n.state = NpcState::KnockedOut { until: u64::MAX };
    };
    set_ko(&mut s, v);

    // 1) Cancelled before key frame: soldier stays alive and knocked out.
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    s.order_action(will, Order::Finish, v).unwrap();
    while s.sprites[will].anim != ids::FINISH_OFF {
        run(&mut s, &mut t, 1, &[will, v], &mut seen);
        assert!(t < 80);
    }
    let p = s.feet_of(will);
    assert!(
        s.order_move(&[will], (p.0 + 40.0, p.1), false) > 0
            || s.order_move(&[will], (p.0 - 40.0, p.1), false) > 0
    );
    run(&mut s, &mut t, 40, &[will, v], &mut seen);
    assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })), "cancelled finish killed target");

    // 2) Another hero picks up the body during FINISH_OFF: key frame refuses to kill a carried body.
    place_near(&mut s, will, v, 20.0);
    s.order_action(will, Order::Finish, v).unwrap();
    while s.sprites[will].anim != ids::FINISH_OFF {
        run(&mut s, &mut t, 1, &[will, v], &mut seen);
        assert!(t < 200);
    }
    s.actions.npcs.get_mut(&v).unwrap().carried_by = Some(john);
    run(&mut s, &mut t, 30, &[will, v], &mut seen);
    assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })), "carried body was killed");
    s.actions.npcs.get_mut(&v).unwrap().carried_by = None;

    // 3) Target dies during FINISH_OFF (e.g. shot/finished by a second hero): no second Died event.
    s.order_action(will, Order::Finish, v).unwrap();
    while s.sprites[will].anim != ids::FINISH_OFF {
        run(&mut s, &mut t, 1, &[will, v], &mut seen);
        assert!(t < 300);
    }
    s.on_npc_hit(v, Some(john), Hit { health: 500, ko: 0 });
    s.drain_action_events();
    run(&mut s, &mut t, 30, &[will, v], &mut seen);
    let extra_died = s
        .drain_action_events()
        .into_iter()
        .filter(|e| matches!(e, ActionEvent::Died { target, .. } if *target == v))
        .count();
    assert_eq!(extra_died, 0, "dead target should not be killed again");

    // 4) Save/load mid-FINISH_OFF animation completes the kill cleanly once.
    let v2 = soldier(&s, 2);
    set_ko(&mut s, v2);
    place_near(&mut s, will, v2, 20.0);
    s.order_action(will, Order::Finish, v2).unwrap();
    while s.sprites[will].anim != ids::FINISH_OFF {
        run(&mut s, &mut t, 1, &[will, v2], &mut seen);
        assert!(t < 400);
    }
    let header = crate::save::SaveHeader {
        version: crate::save::SAVE_VERSION,
        mission_name: s.mission_name.clone(),
        mission_title: s.mission_name.clone(),
        timestamp_secs: 0,
        sim_tick: t,
        in_campaign: false,
        difficulty: crate::ui::Difficulty::Medium,
    };
    let bytes = crate::save::encode_mission_save(&header, &Default::default(), &s, None).unwrap();
    let mut s2 = Scene::load(&gd, MISSION).unwrap();
    s2.ai.enabled = false;
    crate::save::decode_mission_save(&bytes).unwrap().restore(&mut s2, None).unwrap();
    s2.drain_action_events();
    let mut t2 = t;
    let mut seen2 = vec![vec![], vec![]];
    run(&mut s2, &mut t2, 40, &[will, v2], &mut seen2);
    assert_eq!(s2.npc_state(v2), Some(NpcState::Dead), "reloaded finish did not kill");
    let died = s2
        .drain_action_events()
        .into_iter()
        .filter(|e| matches!(e, ActionEvent::Died { target, .. } if *target == v2))
        .count();
    assert_eq!(died, 1);
}

#[test]
fn removed_guard_cannot_be_shot_or_searched_during_windup() {
    for order in [Order::Shoot, Order::Search] {
        let Some((mut s, mut tick)) = scene() else { return };
        let h = hero(&s, "RobinHood");
        let t = soldier(&s, 0);
        place_near(&mut s, h, t, if order == Order::Shoot { 90.0 } else { 20.0 });
        if order == Order::Search {
            s.on_npc_hit(t, None, Hit { health: 0, ko: 300 });
            s.actions.npcs.get_mut(&t).unwrap().money = 25;
        }
        let ammo = s.actions.heroes[&h].ammo;
        let money = s.actions.npcs[&t].money;
        s.order_action(h, order, t).unwrap();
        s.step(tick);
        assert!(s.actions.heroes[&h].action().is_some());
        s.sprites[t].hidden = true;
        s.script_absent.insert(t);
        for _ in 0..150 {
            tick += 1;
            s.step(tick);
        }
        assert!(!s.actions.heroes[&h].busy());
        assert_eq!(s.actions.heroes[&h].ammo, ammo);
        assert_eq!(s.actions.npcs[&t].money, money);
        assert!(!s.drain_action_events().iter().any(|e| matches!(e,
            ActionEvent::ArrowShot { by, .. } | ActionEvent::Stole { by, .. } if *by == h)));
    }
}

#[test]
fn removed_body_frees_the_carrier_after_lift() {
    let Some((mut s, mut tick)) = scene() else { return };
    let h = hero(&s, "LittleJohn");
    let t = soldier(&s, 0);
    place_near(&mut s, h, t, 20.0);
    s.on_npc_hit(t, None, Hit { health: 0, ko: 300 });
    s.order_action(h, Order::Carry, t).unwrap();
    run(&mut s, &mut tick, 5, &[], &mut []);
    assert_eq!(s.actions.heroes[&h].carrying, Some(t));
    s.sprites[t].hidden = true;
    s.script_absent.insert(t);
    run(&mut s, &mut tick, 60, &[], &mut []);
    assert_eq!(s.actions.heroes[&h].carrying, None);
    assert_eq!(s.actions.npcs[&t].carried_by, None);
    assert!(!s.drain_action_events().iter().any(|e| matches!(e, ActionEvent::Dropped { .. })));
    s.order_crouch(h, true).unwrap();
}

/// Playtest B1 (`FUN_004e0550` → `FUN_004a0020`): a crouching hero sneaks up to his victim and only
/// gets up beside him for the blow.
#[test]
fn crouched_hero_sneaks_up_to_punch() {
    let Some((mut s, mut t)) = scene() else { return };
    let h = hero(&s, "LittleJohn");
    let v = soldier(&s, 2);
    let started = [90.0, -90.0, 70.0, -70.0].into_iter().any(|dx| {
        place_near(&mut s, h, v, dx);
        s.sprites[h].motion.as_deref_mut().unwrap().crouched = true;
        s.order_action(h, Order::Punch, v).is_ok() && s.actions.heroes[&h].busy()
    });
    assert!(started);
    let mut seen = vec![vec![]];
    run(&mut s, &mut t, 300, &[h], &mut seen);
    let punch = seen[0].iter().position(|&a| a == ids::PUNCH).unwrap_or_else(|| panic!("no blow: {:?}", seen[0]));
    let before = &seen[0][..punch];
    assert!(contains_seq(before, &[ids::CROUCH_WALK, ids::STAND_UP]), "{:?}", seen[0]);
    assert!(!before.contains(&anim::ids::WALK), "{:?}", seen[0]);
}

/// C1 (`Game.exe` `FUN_004a66f0` + `FUN_004a6cb0`): arrow pitch frame follows the unstretched
/// trajectory angle (`0` = −60° down, `4` = level, `8` = +60° up) and stays frozen on the impact
/// frame while stuck in the ground instead of cycling through all 9 pitch frames.
#[test]
fn arrow_pitch_matches_flight_slope_and_freezes_when_stuck() {
    use crate::actions::flight::{Flight, arrow_pose};
    use crate::actions::{Missile, Projectile};

    let make = |vel: (f32, f32, f32), g: f32, ticks: u64, landed: Option<u64>| Projectile {
        kind: Missile::Arrow,
        shooter: 0,
        target: 0,
        sprite: 0,
        from: (0.0, 0.0, 40.0),
        to: (200.0, 0.0, 0.0),
        peak: 0.0,
        start: 100,
        ticks,
        landed,
        origin: ((0.0, 0.0), 0),
        flight: Some(Flight { vel, g, arc: g < -5.0, free: false, steps: 0 }),
        beggar_ignored: false,
    };

    // Level shot east: dir = 4, pitch frame = 4 (horizontal).
    assert_eq!(arrow_pose(&make((20.0, 0.0, 0.0), -1.602, 20, None), 100), (4, 4));
    // Climbing arc shot (+45°): pitch > 4 (pointing up, frame 7).
    let (dir_up, f_up) = arrow_pose(&make((10.0, 0.0, 10.0), -14.418, 20, None), 100);
    assert_eq!(dir_up, 4);
    assert_eq!(f_up, 7, "climbing +45° arrow must point up (frame 7)");
    // Falling arrow (-45°): pitch < 4 (pointing down, frame 2).
    let (dir_dn, f_dn) = arrow_pose(&make((10.0, 0.0, -10.0), -14.418, 20, None), 100);
    assert_eq!(dir_dn, 4);
    assert_eq!(f_dn, 2, "falling -45° arrow must point down (frame 2)");
    // Steep climb (> 60°) clamps to 60° (frame 8).
    assert_eq!(arrow_pose(&make((1.0, 0.0, 100.0), -14.418, 20, None), 100).1, 8);
    // Landed arrow keeps its impact pitch frame across every stuck tick.
    let stuck = make((10.0, 0.0, -10.0), -14.418, 20, Some(120));
    let at_land = arrow_pose(&stuck, 120);
    assert_eq!(arrow_pose(&stuck, 150), at_land);

    // End-to-end: fire an actual arrow in a scene and verify it does not cycle frames while stuck.
    let Some((mut s, mut tick)) = scene() else { return };
    let h = hero(&s, "RobinHood");
    let t = soldier(&s, 0);
    place_near(&mut s, h, t, 140.0);
    s.order_action(h, Order::Shoot, t).unwrap();
    let mut stuck_sprite = None;
    let mut stuck_frame = None;
    for _ in 0..160 {
        tick += 1;
        s.step(tick);
        if let Some(p) = s.actions.projectiles.iter().find(|p| p.kind == Missile::Arrow) {
            if p.landed.is_none() {
                // Move the target aside right after launch so the arrow misses and sticks in the ground.
                if let Some(m) = s.sprites[t].motion.as_deref_mut() {
                    m.pos.1 += 80.0;
                }
            }
            if p.landed.is_some() {
                let sp = &s.sprites[p.sprite];
                let f = crate::anim::frame_index_at(sp.group(), tick.saturating_sub(sp.anim_start));
                match stuck_frame {
                    None => {
                        stuck_sprite = Some(p.sprite);
                        stuck_frame = Some(f);
                    }
                    Some(prev) => {
                        assert_eq!(f, prev, "stuck arrow must hold its impact pitch frame (tick {tick})");
                    }
                }
            }
        } else if stuck_sprite.is_some() {
            break;
        }
    }
    assert!(stuck_frame.is_some(), "arrow should have stuck in the ground");
}
