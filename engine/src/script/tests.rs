//! Script runtime tests against the real game data (skipped when it is missing).

use super::host::{UiEvent, is_real};
use super::runtime::ScriptRuntime;
use super::world::EntityKind;
use crate::gamedata::{GameData, test_game_data};
use crate::scene::Scene;
use std::collections::BTreeMap;

fn missions(gd: &GameData) -> Vec<String> {
    let dir = gd.require(&["DATA", "Levels"]).unwrap();
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".scb").map(str::to_string))
        .collect();
    v.sort();
    v
}

fn runtime(gd: &GameData, name: &str) -> (Scene, ScriptRuntime) {
    let scene = Scene::load(gd, name).unwrap();
    let rt = ScriptRuntime::load(gd, &scene).unwrap().expect("mission has a script");
    (scene, rt)
}

#[test]
fn h01_intro_sequence() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H01_Lin_VL");
    rt.start(&scene);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    // StartUp.Initialize deactivates actors 19..32 (FLIM elements) and 99 (a BOOM target).
    for i in (19..=32).chain([99]) {
        assert!(!rt.host.world.entities[i].active, "actor {i}");
    }
    assert_eq!(rt.host.world.entities[99].kind, EntityKind::Target);
    assert_eq!(rt.host.world.entities[126].kind, EntityKind::Hero);
    assert_eq!(rt.player.running.len(), 1);

    let mut popups = Vec::new();
    for _ in 0..200 {
        rt.tick(&mut scene);
        for ev in rt.take_ui_events() {
            if let UiEvent::Popup { text } = ev {
                popups.push(text);
            }
        }
        // Popups block the sequence until closed: one at a time.
        assert!(rt.host.popups.len() <= 1);
        if rt.popup().is_some() && rt.tick % 10 == 0 {
            assert_eq!(rt.camera_focus(), None, "camera jumps only after the third popup");
            rt.close_popup();
        }
    }
    assert_eq!(popups, [0, 1, 2]);
    assert_eq!(rt.host.camera.jumps, 1);
    let hero = &rt.host.world.entities[126];
    assert_eq!(rt.camera_focus(), Some(hero.pos));
    assert!(rt.player.is_idle());
    assert_eq!(rt.host.objectives.first().map(|o| (o.text, o.primary)), Some((0, true)));
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);

    // Deactivated actors with a sprite are hidden in the scene.
    rt.apply(&mut scene);
    let hidden = rt.host.world.entities.iter().filter(|e| !e.active).filter_map(|e| e.sprite).collect::<Vec<_>>();
    assert!(!hidden.is_empty());
    assert!(hidden.iter().all(|&s| scene.sprites[s].hidden));
    let n = scene.placements(0).count();
    assert_eq!(n, scene.sprites.iter().filter(|s| !s.hidden && s.placement_at(0).is_some()).count());
}

/// Startup plus 60 s of ticks on every mission: no VM errors, handles of the right kind.
#[test]
fn all_missions_run() {
    let Some(gd) = test_game_data() else { return };
    let mut total_calls: BTreeMap<u16, u64> = BTreeMap::new();
    let mut report = Vec::new();
    let mut mismatches = 0;
    let mut unbound = 0;
    for name in missions(&gd) {
        let (mut scene, mut rt) = runtime(&gd, &name);
        rt.popup_auto_close = Some(50);
        rt.start(&scene);
        for _ in 0..25 * 60 {
            rt.tick(&mut scene);
        }
        assert!(rt.errors.is_empty(), "{name}: {:?}", &rt.errors[..rt.errors.len().min(5)]);
        for (k, v) in &rt.host.calls {
            *total_calls.entry(*k).or_default() += v;
        }
        // #229 ConfiscateMoney is passed BOOM targets by Tac03/Tac21 (a script error in Game.exe too,
        // ignored there); anything else means a wrong index space.
        mismatches += rt.host.kind_mismatches.iter().filter(|m| m.0 != 229).count();
        unbound += rt.unbound_classes().len();
        report.push(format!(
            "{name}: {} handlers, {} sequences done, {} running, {} diag, {} kind mismatches {:?}",
            rt.handler_calls,
            rt.player.finished,
            rt.player.running.len(),
            rt.host.diagnostic_count,
            rt.host.kind_mismatches.len(),
            &rt.host.kind_mismatches[..rt.host.kind_mismatches.len().min(3)],
        ));
    }
    eprintln!("{}", report.join("\n"));
    let stubs: Vec<_> = total_calls.iter().filter(|(k, _)| !is_real(**k)).collect();
    eprintln!("stub natives hit: {stubs:?}");
    // The actor/location index spaces are right if typed handles almost always match.
    eprintln!("classes without an entity or zone: {unbound}");
    assert_eq!(mismatches, 0);
}

/// Every script class is bound to an actor, a script sector or a RAIL waypoint.
#[test]
fn all_classes_bound() {
    let Some(gd) = test_game_data() else { return };
    for name in missions(&gd) {
        let (_s, rt) = runtime(&gd, &name);
        assert!(rt.unbound_classes().is_empty(), "{name}: {:?}", rt.unbound_classes());
    }
}

/// Natives still stubbed that a shipped script may reach (each is justified in
/// `notes/script-runtime.md`, "Native coverage"); any other stub hit fails the regression test.
const ALLOWED_STUB_HITS: &[u16] = &[17, 165, 166, 167, 168, 169, 170, 171, 174, 199, 200, 241, 258, 262];

/// Every mission headless for 3 minutes of game time with every system on (scene step: AI, hero
/// actions, world objects; then the script tick, as `main.rs` does): no VM errors, no stub hits
/// outside [`ALLOWED_STUB_HITS`], typed handles of the right kind. Prints which missions end on
/// their own (victory / defeat).
#[test]
fn all_missions_full_systems() {
    let Some(gd) = test_game_data() else { return };
    const TICKS: u64 = 25 * 180;
    let mut outcomes = Vec::new();
    let mut hits: BTreeMap<u16, u64> = BTreeMap::new();
    let mut ops = 0usize;
    for name in missions(&gd) {
        let (mut scene, mut rt) = runtime(&gd, &name);
        rt.popup_auto_close = Some(50);
        for t in 0..TICKS {
            if t > 0 {
                scene.step(t);
            }
            rt.tick(&mut scene);
            ops += rt.take_sound_events().len();
            if rt.outcome().is_some() {
                break;
            }
        }
        assert!(rt.errors.is_empty(), "{name}: {:?}", &rt.errors[..rt.errors.len().min(5)]);
        for (k, v) in &rt.host.stub_calls {
            *hits.entry(*k).or_default() += v;
        }
        let bad: Vec<_> = rt.host.kind_mismatches.iter().filter(|m| !matches!(m.0, 229)).collect();
        assert!(bad.is_empty(), "{name}: {bad:?}");
        outcomes.push(format!("{name}: {:?} after {} s", rt.outcome(), rt.tick / 25));
    }
    eprintln!("{}", outcomes.join("\n"));
    eprintln!("stub natives hit: {hits:?}; sound events: {ops}");
    let unexpected: Vec<_> = hits.keys().filter(|k| !ALLOWED_STUB_HITS.contains(k)).collect();
    assert!(unexpected.is_empty(), "stub natives hit: {unexpected:?}");
}

/// A hero picking up each scroll runs the scroll's `IsTaken(hero)`; its return value decides
/// whether the scroll leaves the map.
#[test]
fn scrolls_run_is_taken() {
    let Some(gd) = test_game_data() else { return };
    let (mut taken, mut kept, mut calls) = (0, 0, 0);
    for name in missions(&gd) {
        let (mut scene, mut rt) = runtime(&gd, &name);
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        let Some(hero) = scene.heroes().first().copied() else { continue };
        for k in 0..scene.world.scrolls.scrolls.len() {
            let before = rt.handler_calls;
            scene.world.scrolls.collect_now(hero, k, &mut scene.sprites);
            rt.tick(&mut scene);
            assert!(rt.errors.is_empty(), "{name} scroll {k}: {:?}", rt.errors);
            let s = &scene.world.scrolls.scrolls[k];
            let hidden = s.sprite.is_some_and(|i| scene.sprites[i].hidden);
            if rt.handler_calls > before {
                calls += 1;
            }
            if s.collected {
                assert!(hidden, "{name}: a taken scroll stays drawn");
                taken += 1;
            } else {
                kept += 1;
            }
            for _ in 0..30 {
                scene.step(rt.tick);
                rt.tick(&mut scene);
            }
        }
    }
    eprintln!("scrolls: {calls} with IsTaken calls, {taken} taken, {kept} left on the map");
    assert!(calls > 200 && taken > 100, "{calls} {taken}");
}

/// Script-driven world objects reach the scene: patches, doors, carts.
#[test]
fn world_natives_reach_scene() {
    let Some(gd) = test_game_data() else { return };
    // H03 toggles derby TUPO[6] (the repeatable patch; all start inactive); Emb01 holds its cart
    // for 255 ticks.
    let (mut scene, mut rt) = runtime(&gd, "H03_Der_MK");
    rt.popup_auto_close = Some(5);
    for t in 0..25 * 30 {
        if t > 0 {
            scene.step(t);
        }
        rt.tick(&mut scene);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    for (i, p) in rt.host.world.patches.iter().enumerate() {
        assert_eq!(p.active, scene.is_patch_active(i), "patch {i}");
    }
    let (mut scene, mut rt) = runtime(&gd, "Emb01_FoA_EC");
    rt.popup_auto_close = Some(5);
    let start = scene.world.carts.carts[0].pos;
    let mut held = 0;
    for t in 0..25 * 60 {
        if t > 0 {
            scene.step(t);
        }
        rt.tick(&mut scene);
        if !scene.world.carts.carts[0].active {
            held += 1;
        }
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    eprintln!("Emb01 cart held {held} ticks, moved {:?} -> {:?}", start, scene.world.carts.carts[0].pos);
}

/// `ActivatePatch` (#145, `0x550150`) / `DeactivatePatch` (#146, `0x550220`) on real data: all
/// patches start inactive; one-shot patches ignore a repeated activation, repeatable ones (derby
/// TUPO[6], lincoln TUPO[9]) toggle off; neither native emits a sound (`0x94`/`0x95` are anim ids).
#[test]
fn patch_natives_follow_game_semantics() {
    use super::host::{SoundEvent, WorldOp};
    use super::world::{handle, tag};
    use rhvm::{ArgKind, NativeArg, NativeHost};

    let Some(gd) = test_game_data() else { return };
    for (mission, repeatable) in [("H03_Der_MK", 6usize), ("H01_Lin_VL", 9)] {
        let (mut scene, mut rt) = runtime(&gd, mission);
        assert!(rt.host.world.patches.iter().all(|p| !p.active), "{mission}: a patch starts active");
        let rep: Vec<usize> = (0..rt.host.world.patches.len()).filter(|&i| rt.host.world.patch_repeatable[i]).collect();
        assert_eq!(rep, vec![repeatable], "{mission}");
        let one = (0..rt.host.world.patches.len()).find(|&i| i != repeatable).unwrap();
        let call = |rt: &mut ScriptRuntime, native: u16, p: usize| {
            rt.host.call(native, &[NativeArg::Handle(ArgKind::Patch, handle(tag::PATCH, p))]).unwrap();
            let op = rt.host.world_ops.pop();
            assert!(matches!(op, Some(WorldOp::Patch { patch, .. }) if patch == p), "{op:?}");
            rt.host.world.patches[p].active
        };
        rt.host.sound_events.clear();
        assert!(call(&mut rt, 145, one));
        assert!(call(&mut rt, 145, one), "one-shot patch toggled off");
        assert!(!call(&mut rt, 146, one));
        assert!(call(&mut rt, 145, one));
        assert!(call(&mut rt, 145, repeatable));
        assert!(!call(&mut rt, 145, repeatable), "repeatable patch not toggled off");
        assert!(call(&mut rt, 145, repeatable));
        assert!(!call(&mut rt, 146, repeatable));
        assert!(!call(&mut rt, 146, repeatable));
        assert!(
            !rt.host.sound_events.iter().any(|e| matches!(e, SoundEvent::Effect { id: 0x94 | 0x95, .. })),
            "patch anim ids played as sounds"
        );
        // The scene follows the host.
        rt.host.call(145, &[NativeArg::Handle(ArgKind::Patch, handle(tag::PATCH, one))]).unwrap();
        rt.tick(&mut scene);
        assert!(scene.is_patch_active(one));
    }
}

#[test]
fn repulsive_points_recorded_and_removed() {
    use rhvm::{ArgKind, NativeArg, NativeHost};
    use super::world::{handle, tag};

    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "Emb01_FoA_EC");
    rt.popup_auto_close = Some(5);
    rt.tick(&mut scene);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(
        rt.host.repulsive_points().len() >= 3,
        "Emb01 StartUp.Initialize should create repulsive points: {:?}",
        rt.host.repulsive_points()
    );
    let first_id = *rt.host.repulsive_points().keys().next().unwrap();
    let count_before = rt.host.repulsive_points().len();
    let h = handle(tag::REPULSOR, first_id);
    rt.host
        .call(227, &[NativeArg::Handle(ArgKind::Repulsor, h)])
        .unwrap();
    assert_eq!(rt.host.repulsive_points().len(), count_before - 1);
    assert!(!rt.host.repulsive_points().contains_key(&first_id));
}

#[test]
fn bonus_pickup_completes_emb01_objective() {
    use rhvm::{ArgKind, NativeArg, NativeHost};
    use super::world::{handle, tag};

    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "Emb01_FoA_EC");
    rt.popup_auto_close = Some(5);
    for t in 0..50 {
        if t > 0 {
            scene.step(t);
        }
        rt.tick(&mut scene);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(!rt.host.objectives.is_empty() && !rt.host.objectives[0].done);
    let hero = scene.heroes()[0];
    for (bi, id) in (0..3).zip(73..=75) {
        let h = handle(tag::ACTOR, id);
        let picked = rt
            .host
            .call(235, &[NativeArg::Handle(ArgKind::Object, h)])
            .unwrap()
            .as_bool();
        assert!(!picked, "bonus {id} should start unpicked");
        scene
            .world
            .bonuses
            .collect_now(hero, bi, &mut scene.sprites)
            .expect("bonus collected");
    }
    for t in 50..80 {
        scene.step(t);
        rt.tick(&mut scene);
    }
    for id in 73..=75 {
        let h = handle(tag::ACTOR, id);
        let picked_now = rt
            .host
            .call(235, &[NativeArg::Handle(ArgKind::Object, h)])
            .unwrap()
            .as_bool();
        assert!(picked_now, "bonus {id} should report picked up");
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(
        rt.host.objectives[0].done,
        "Emb01 Hourglass should complete objective 0 once bonus items 73..=75 are picked up"
    );
}

#[test]
fn play_jingle_6_emits_sound_event() {
    use rhvm::NativeHost;
    use super::host::SoundEvent;

    let Some(gd) = test_game_data() else { return };
    let (_scene, mut rt) = runtime(&gd, "H01_Lin_VL");
    assert!(is_real(251));
    rt.host.call(251, &[]).unwrap();
    assert_eq!(rt.take_sound_events(), vec![SoundEvent::Jingle(6)]);
}

#[test]
fn pc_actions_and_skills_reflect_profile_stats() {
    use rhvm::{ArgKind, NativeArg, NativeHost};
    use super::world::{handle, tag};

    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "S04_Der_EC");
    rt.popup_auto_close = Some(5);
    rt.tick(&mut scene);
    let pc0 = rt.host.world.pcs[0];
    assert!(rt.host.has_pc_table(pc0), "PC 0 should have profile stats loaded");
    let h = handle(tag::ACTOR, pc0);
    // Find an action present on PC 0 (all heroes have basic actions in 0..=29).
    let sample = (0..30)
        .find(|&a| rt.host.pc_has_action(pc0, a))
        .expect("PC 0 should have at least one action from profile.cpf");
    assert!(rt
        .host
        .call(209, &[NativeArg::Handle(ArgKind::Pc, h), NativeArg::Code(ArgKind::Action, sample)])
        .unwrap()
        .as_bool());
    assert!(rt
        .host
        .call(210, &[NativeArg::Code(ArgKind::Action, sample)])
        .unwrap()
        .as_bool());
    // #115 SetActionAvailable(pc, action, false) disables the action on that PC.
    rt.host
        .call(
            115,
            &[
                NativeArg::Handle(ArgKind::Pc, h),
                NativeArg::Code(ArgKind::Action, sample),
                NativeArg::Bool(false),
            ],
        )
        .unwrap();
    assert!(!rt
        .host
        .call(209, &[NativeArg::Handle(ArgKind::Pc, h), NativeArg::Code(ArgKind::Action, sample)])
        .unwrap()
        .as_bool());
    rt.host
        .call(
            115,
            &[
                NativeArg::Handle(ArgKind::Pc, h),
                NativeArg::Code(ArgKind::Action, sample),
                NativeArg::Bool(true),
            ],
        )
        .unwrap();
    assert!(rt
        .host
        .call(209, &[NativeArg::Handle(ArgKind::Pc, h), NativeArg::Code(ArgKind::Action, sample)])
        .unwrap()
        .as_bool());

    // H02_Not_EC tests #253 TestPCActionTable253 for Tuck/Stuteley; must not defeat immediately.
    let (mut scene, mut rt) = runtime(&gd, "H02_Not_EC");
    rt.popup_auto_close = Some(5);
    for t in 0..50 {
        if t > 0 {
            scene.step(t);
        }
        rt.tick(&mut scene);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(rt.host.outcome.is_none(), "H02 should stay active with starting heroes");
}

#[test]
fn pc_selection_and_action_state_sync() {
    use rhvm::{ArgKind, NativeArg, NativeHost};
    use super::world::{handle, tag};

    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "S05_Yrk_EC");
    rt.popup_auto_close = Some(5);
    rt.tick(&mut scene);
    assert!(rt.host.world.pcs.len() >= 2);
    let pc0 = rt.host.world.pcs[0];
    let pc1 = rt.host.world.pcs[1];
    let initial_selected = rt
        .host
        .world
        .pcs
        .iter()
        .enumerate()
        .filter(|&(slot, &e)| {
            slot < 32
                && (rt.host.selected_mask() & (1 << slot)) != 0
                && rt.host.world.entities[e].present()
        })
        .count() as i32;
    assert_eq!(rt.host.call(249, &[]).unwrap().as_i32(), initial_selected);

    rt.host.set_selected_mask(1 << 1);
    assert!(!rt
        .host
        .call(248, &[NativeArg::Handle(ArgKind::Pc, handle(tag::ACTOR, pc0))])
        .unwrap()
        .as_bool());
    assert!(rt
        .host
        .call(248, &[NativeArg::Handle(ArgKind::Pc, handle(tag::ACTOR, pc1))])
        .unwrap()
        .as_bool());
    assert_eq!(rt.host.call(249, &[]).unwrap().as_i32(), 1);
    assert_eq!(
        rt.host.call(250, &[NativeArg::Int(0)]).unwrap().as_u32(),
        handle(tag::ACTOR, pc1)
    );
    assert_eq!(rt.host.call(250, &[NativeArg::Int(1)]).unwrap().as_u32(), 0);

    // #258 HasAnyActionSelected reflects armed PCs.
    assert!(!rt
        .host
        .call(258, &[NativeArg::Handle(ArgKind::Pc, handle(tag::ACTOR, pc0))])
        .unwrap()
        .as_bool());
    rt.host.set_armed_mask(1);
    assert!(rt
        .host
        .call(258, &[NativeArg::Handle(ArgKind::Pc, handle(tag::ACTOR, pc0))])
        .unwrap()
        .as_bool());

    // #259 GetActionState / #100 GetMovementStyle / #101 GetAction sync from Scene.
    let sprite = rt.host.world.entities[pc0].sprite.unwrap();
    let h_pc0 = handle(tag::ACTOR, pc0);
    scene.order_crouch(sprite, true).expect("hero can crouch");
    for t in 1..=20 {
        scene.step(t);
        rt.tick(&mut scene);
    }
    assert_eq!(
        rt.host
            .call(259, &[NativeArg::Handle(ArgKind::Human, h_pc0)])
            .unwrap()
            .as_i32(),
        10
    );
    assert!(!rt
        .host
        .call(100, &[NativeArg::Handle(ArgKind::Actor, h_pc0)])
        .unwrap()
        .as_bool());
    assert_eq!(
        rt.host
            .call(101, &[NativeArg::Handle(ArgKind::Actor, h_pc0)])
            .unwrap()
            .as_i32(),
        0
    );

    scene.order_crouch(sprite, false).expect("hero can stand");
    for t in 21..=40 {
        scene.step(t);
        rt.tick(&mut scene);
    }
    let p = rt.host.world.entities[pc0].pos;
    let moved = [(40.0, 0.0), (-40.0, 0.0), (0.0, 40.0), (0.0, -40.0)]
        .into_iter()
        .any(|(dx, dy)| scene.order_move(&[sprite], (p.0 + dx, p.1 + dy), true) == 1);
    assert!(moved, "hero should find a short runnable destination");
    scene.step(41);
    rt.tick(&mut scene);
    assert_eq!(
        rt.host
            .call(259, &[NativeArg::Handle(ArgKind::Human, h_pc0)])
            .unwrap()
            .as_i32(),
        3
    );
    assert!(rt
        .host
        .call(100, &[NativeArg::Handle(ArgKind::Actor, h_pc0)])
        .unwrap()
        .as_bool());
}

#[test]
fn record_action_and_stub_logging() {
    use rhvm::{NativeHost, RecordedAction, Sequence, SequenceStep};
    use super::world::{handle, tag};

    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H02_Not_EC");
    rt.popup_auto_close = Some(5);
    let pc0 = rt.host.world.pcs[0];
    let h = handle(tag::ACTOR, pc0);

    // Sequence: face dir 5 (#59 action 1) and override anim 3 -> 5 (#60).
    rt.host.new_sequences.push(Sequence {
        steps: vec![
            SequenceStep {
                level: 1,
                action: RecordedAction::Action { actor: h, action: 1, arg: 5 },
            },
            SequenceStep {
                level: 1,
                action: RecordedAction::ReplaceAnim {
                    actor: h,
                    old_anim_id: 3,
                    new_anim_id: 5,
                },
            },
        ],
    });
    for t in 1..=5 {
        scene.step(t);
        rt.tick(&mut scene);
    }
    assert_eq!(rt.host.world.entities[pc0].dir, 5);
    assert_eq!(rt.host.resolve_anim(pc0, 3), 5);

    // Restore anim 3 (#61).
    rt.host.new_sequences.push(Sequence {
        steps: vec![SequenceStep {
            level: 1,
            action: RecordedAction::RestoreAnim { actor: h, anim_id: 3 },
        }],
    });
    for t in 6..=10 {
        scene.step(t);
        rt.tick(&mut scene);
    }
    assert_eq!(rt.host.resolve_anim(pc0, 3), 3);

    // An unresolved stub native logs a diagnostic only once across repeated calls.
    let diags_before = rt.host.diagnostics.len();
    rt.host.call(238, &[]).unwrap();
    rt.host.call(238, &[]).unwrap();
    assert_eq!(rt.host.stub_calls.get(&238), Some(&2));
    assert_eq!(rt.host.diagnostics.len(), diags_before + 1);
}

/// Playtest #1 / #14: shooting hay target `Cible1` in `H01_Lin_VL` triggers `ActivatedByArrow`
/// with Robin's handle and switches the target to its hit animation (210) with zero VM errors.
#[test]
fn h01_hay_target_activated_by_arrow() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H01_Lin_VL");
    rt.popup_auto_close = Some(5);
    for t in 0..80 {
        scene.step(t);
        rt.tick(&mut scene);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);

    let cible_slot = scene
        .world
        .targets
        .targets
        .iter()
        .position(|t| t.script.as_deref().is_some_and(|n| n.starts_with("Cible1_")))
        .expect("H01 Cible1 BOOM target");
    assert!(scene.world.targets.is_shootable(cible_slot));
    let cible_sprite = scene.world.targets.targets[cible_slot].sprite.expect("Cible1 sprite");
    let robin_sprite = rt.host.world.entities[rt.host.world.pcs[0]].sprite.expect("Robin sprite");

    assert!(scene.world.targets.on_arrow_hit_sprite(cible_sprite, robin_sprite));
    for t in 80..95 {
        scene.step(t);
        rt.tick(&mut scene);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let cible_ent = rt
        .host
        .world
        .slot_entity(EntityKind::Target, cible_slot)
        .expect("Cible1 entity");
    assert_eq!(
        rt.host.world.entities[cible_ent].anim.map(|a| a.id),
        Some(210),
        "Cible1 should switch to hit anim 210"
    );
}

/// Playtest #7: `H07_Not_MK` Nottingham archery contest.
/// 1. `SetInvisible(RobinHood, 1)` is AI stealth only (`actor+0x23e` at `0x489021`), so Robin
///    remains visible on screen (`!sp.hidden`).
/// 2. Intro sequence completes into `iMissionPhase == 1` with `iNumberOfArrowAtTheBeginning == 12`.
/// 3. Shooting `Target_concours_01` triggers `ActivatedByArrow`, plays anim 211 freeze, sends
///    message 3, advances `iMissionPhase` to 2, marks objective 0 done, and adds objective 1.
#[test]
fn h07_archery_contest_robin_visible_and_target_advances_phase() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H07_Not_MK");
    rt.popup_auto_close = Some(5);
    let startup_ci = rt.vm.startup_index().expect("StartUp class");

    let robin_ent = rt.host.world.pcs[0];
    let robin_sprite = rt.host.world.entities[robin_ent].sprite.expect("Robin sprite");

    // Run until the intro cutscene finishes and hands control back to the player (iMissionPhase == 1).
    let mut reached_phase_1 = false;
    for t in 0..800 {
        scene.step(t);
        rt.tick(&mut scene);
        if rt.vm.instances[startup_ci].h_vars[2] == 1 && !rt.host.user_locked {
            reached_phase_1 = true;
            break;
        }
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(reached_phase_1, "H07_Not_MK did not reach archery contest phase 1");
    // Robin is disguised via SetInvisible(Robin, 1) -> invisible flag is true, sprite is NOT hidden.
    assert!(rt.host.world.entities[robin_ent].invisible);
    assert!(
        !scene.sprites[robin_sprite].hidden,
        "SetInvisible must NOT hide Robin's sprite"
    );
    // Arrow count synced to property 0 (`iNumberOfArrowAtTheBeginning` = H76 = h_vars[19]).
    assert_eq!(rt.vm.instances[startup_ci].h_vars[19], 12);

    // Shoot Target_concours_01 (BOOM target) with Robin after consuming 1 arrow (12 -> 11).
    let target_slot = scene
        .world
        .targets
        .targets
        .iter()
        .position(|t| t.script.as_deref().is_some_and(|n| n.starts_with("Target_concours_01")))
        .expect("H07 Target_concours_01");
    assert!(scene.world.targets.is_shootable(target_slot));
    let target_sprite = scene.world.targets.targets[target_slot].sprite.expect("Target sprite");
    if let Some(h) = scene.actions.heroes.get_mut(&robin_sprite)
        && let Some(slot) = h.stats.as_ref().and_then(|st| st.slots.iter().position(|&id| id == 1))
    {
        h.ammo[slot] = h.ammo[slot].saturating_sub(1);
    }
    assert!(scene.world.targets.on_arrow_hit_sprite(target_sprite, robin_sprite));

    let base_tick = rt.tick;
    for dt in 0..40 {
        scene.step(base_tick + dt);
        rt.tick(&mut scene);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let target_ent = rt
        .host
        .world
        .slot_entity(EntityKind::Target, target_slot)
        .expect("Target_concours_01 entity");
    assert_eq!(
        rt.host.world.entities[target_ent].anim.map(|a| a.id),
        Some(211),
        "Target_concours_01 should freeze on hit anim 211"
    );
    assert_eq!(
        rt.vm.instances[startup_ci].h_vars[2], 2,
        "shooting Target_concours_01 must advance iMissionPhase to 2"
    );
    assert!(
        rt.host.objectives.iter().any(|o| o.text == 0 && o.done),
        "objective 0 (archery contest) should be marked done"
    );
    assert!(
        rt.host.objectives.iter().any(|o| o.text == 1),
        "objective 1 should be added after winning the archery contest"
    );
}

/// Playtest #3 & #16: `#186 SetGateFlag8c` updates `NavMesh::is_door_open_for_pc` (blocking /
/// unblocking PC pathfinding), and `#247 TransformHandleTargetToTakeTarget` toggles `TargetSystem`
/// flags (`0x0004` -> `0x0400`).
#[test]
fn gate_flag_8c_and_transform_take_target_sync_to_world() {
    use rhvm::{ArgKind, NativeArg, NativeHost};
    use super::world::{handle, tag};

    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H07_Not_MK");
    rt.popup_auto_close = Some(5);

    // Before startup runs, Fleche_d_argent starts with raw BOOM flag 0x0004 (Search/Handle).
    // H07_Not_MK's own StartUp.Initialize calls #247 TransformHandleTargetToTakeTarget on it!
    let silver_slot = scene
        .world
        .targets
        .targets
        .iter()
        .position(|t| t.script.as_deref().is_some_and(|n| n.starts_with("Fleche_d_argent")))
        .expect("H07 Fleche_d_argent target");
    assert_eq!(scene.world.targets.targets[silver_slot].flags, crate::world::TARGET_FLAG_SEARCH);

    scene.step(0);
    rt.tick(&mut scene);

    assert_eq!(scene.world.targets.targets[silver_slot].flags, crate::world::TARGET_FLAG_TAKE);
    assert_eq!(
        scene.world.targets.interact_kind(silver_slot, |_| false, false),
        Some(crate::world::TargetInteractKind::Take)
    );

    // Find an open PC-passable gate connecting two distinct areas.
    let (gate_idx, link_idx) = {
        let nav = scene.nav.as_ref().unwrap();
        (0..scene.world.patches.door_enabled.len())
            .find_map(|d| {
                let li = nav.door_links[d]?;
                (nav.is_door_open_for_pc(li) && nav.links[li].a.area != nav.links[li].b.area)
                    .then_some((d, li))
            })
            .expect("open door on nottingham")
    };
    let h_gate = handle(tag::GATE, gate_idx);
    // #186 SetGateFlag8c(gate, true) locks the door for PCs.
    rt.host
        .call(186, &[NativeArg::Handle(ArgKind::Gate, h_gate), NativeArg::Bool(true)])
        .unwrap();
    scene.step(1);
    rt.tick(&mut scene);
    assert!(!scene.nav.as_ref().unwrap().is_door_open_for_pc(link_idx));
    assert!(scene.world.patches.gate_flag(gate_idx, 0));

    // #186 SetGateFlag8c(gate, false) unlocks the door for PCs again.
    rt.host
        .call(186, &[NativeArg::Handle(ArgKind::Gate, h_gate), NativeArg::Bool(false)])
        .unwrap();
    scene.step(2);
    rt.tick(&mut scene);
    assert!(scene.nav.as_ref().unwrap().is_door_open_for_pc(link_idx));
    assert!(!scene.world.patches.gate_flag(gate_idx, 0));

    // A second #247 TransformHandleTargetToTakeTarget toggles Fleche_d_argent back to 0x0004.
    let silver_ent = rt
        .host
        .world
        .slot_entity(EntityKind::Target, silver_slot)
        .expect("Fleche_d_argent entity");
    rt.host
        .call(
            247,
            &[NativeArg::Handle(ArgKind::Target, handle(tag::ACTOR, silver_ent))],
        )
        .unwrap();
    scene.step(3);
    rt.tick(&mut scene);
    assert_eq!(scene.world.targets.targets[silver_slot].flags, crate::world::TARGET_FLAG_SEARCH);
    assert_eq!(
        scene.world.targets.interact_kind(silver_slot, |_| false, false),
        Some(crate::world::TargetInteractKind::Search)
    );
}

/// Playtest #15: collecting a `ZORG` `BONUS_GoldBagsRansom` (kind 9) credits `rt.host.purse`
/// AND leaves the event available in `BonusSystem::drain_action_effects()`.
#[test]
fn bonus_gold_credits_purse_and_preserves_action_effect_queue() {
    let Some(gd) = test_game_data() else { return };
    // Find a mission with a GoldBagsRansom (kind 9) bonus.
    let dir = gd.require(&["DATA", "Levels"]).unwrap();
    let mut found = None;
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x == "rhm") {
            let stem = e.path().file_stem().unwrap().to_str().unwrap().to_string();
            let s = Scene::load(&gd, &stem).unwrap();
            if let Some(b) = s.world.bonuses.bonuses.iter().find(|b| b.kind == 9) {
                found = Some((stem, b.index, b.value));
                break;
            }
        }
    }
    let (stem, bonus_idx, value) = found.expect("at least one mission has a GoldBagsRansom bonus");
    let (mut scene, mut rt) = runtime(&gd, &stem);
    let hero = scene.heroes()[0];
    let purse_before = rt.host.purse;
    let actions_purse_before = scene.actions.purse;
    let expected = match crate::world::bonus_effect(9, value) {
        Some(crate::world::BonusEffect::AddMoney(m)) => m,
        other => panic!("unexpected bonus_effect(9, {value}): {other:?}"),
    };
    assert!(scene.world.bonuses.collect_now(hero, bonus_idx, &mut scene.sprites).is_some());
    // ScriptRuntime drains `events` and credits `rt.host.purse`, while leaving `pending_action_effects` intact.
    rt.tick(&mut scene);
    assert_eq!(rt.host.purse, purse_before + expected);
    let expected_ev = crate::world::BonusEvent::Collected {
        bonus: bonus_idx,
        hero,
        kind: 9,
        value,
    };
    assert_eq!(scene.world.bonuses.pending_action_effects(), std::slice::from_ref(&expected_ev));
    // Scene::step drains `drain_action_effects()` and applies it to `scene.actions.purse`.
    scene.step(0);
    assert_eq!(scene.actions.purse, actions_purse_before + expected);
    assert!(scene.world.bonuses.drain_action_effects().is_empty());
}

#[test]
fn link_target_to_patch_activates_linked_patch_on_target_activation() {
    use rhvm::{ArgKind, NativeArg, NativeHost};
    use super::world::{handle, tag};

    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H01_Lin_VL");
    rt.popup_auto_close = Some(5);
    rt.tick(&mut scene);

    let (te, target_slot) = rt
        .host
        .world
        .entities
        .iter()
        .enumerate()
        .find_map(|(i, e)| (e.kind == EntityKind::Target).then_some((i, e.slot)))
        .expect("H01 target entity");
    let (pe, patch_slot) = rt
        .host
        .world
        .entities
        .iter()
        .enumerate()
        .find_map(|(i, e)| (e.kind == EntityKind::Patch).then_some((i, e.slot)))
        .expect("H01 patch entity");

    scene.set_patch_active(patch_slot, false, rt.tick);
    rt.host.world.entities[pe].active = false;
    assert!(!scene.is_patch_active(patch_slot));

    rt.host
        .call(
            263,
            &[
                NativeArg::Handle(ArgKind::Actor, handle(tag::ACTOR, te)),
                NativeArg::Handle(ArgKind::Actor, handle(tag::ACTOR, pe)),
            ],
        )
        .unwrap();

    scene.world.targets.set_active(target_slot, true);
    scene
        .world
        .targets
        .set_flags(target_slot, crate::world::TARGET_FLAG_ARROW);
    let hero = scene.heroes()[0];
    assert!(scene.world.targets.on_arrow_hit(target_slot, hero));
    rt.tick(&mut scene);

    assert!(
        scene.is_patch_active(patch_slot),
        "LinkTargetToPatch (#263) should activate linked scene patch"
    );
    assert!(rt.host.world.entities[pe].active);
}

#[test]
fn record_action_handles_all_shipped_order_ids_without_unknown_diag() {
    use rhvm::{RecordedAction, Sequence, SequenceStep};
    use super::world::{handle, tag};

    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H02_Not_EC");
    rt.popup_auto_close = Some(5);
    let pc0 = rt.host.world.pcs[0];
    let h = handle(tag::ACTOR, pc0);

    let steps = (0..=20)
        .enumerate()
        .map(|(lvl, action)| SequenceStep {
            level: lvl as u32,
            action: RecordedAction::Action {
                actor: h,
                action,
                arg: 0,
            },
        })
        .collect();
    rt.host.new_sequences.push(Sequence { steps });
    for t in 1..=600 {
        scene.step(t);
        rt.tick(&mut scene);
        if rt.player.is_idle() {
            break;
        }
    }
    assert!(rt.player.is_idle(), "sequence of RecordAction 0..=20 should finish cleanly");
    assert!(
        !rt.host
            .diagnostics
            .iter()
            .any(|d| d.contains("unmodelled script action")),
        "unexpected unknown RecordAction diagnostics: {:?}",
        rt.host.diagnostics
    );

    // Unknown action id (99) should still report an unmodelled diagnostic once.
    rt.host.new_sequences.push(Sequence {
        steps: vec![SequenceStep {
            level: 0,
            action: RecordedAction::Action {
                actor: h,
                action: 99,
                arg: 0,
            },
        }],
    });
    scene.step(601);
    rt.tick(&mut scene);
    assert!(
        rt.host
            .diagnostics
            .iter()
            .any(|d| d.contains("unmodelled script action 99")),
        "expected unknown action 99 diagnostic: {:?}",
        rt.host.diagnostics
    );
}
