//! Script runtime tests against the real game data (skipped when it is missing).

use super::host::{UiEvent, is_real};
use super::runtime::ScriptRuntime;
use super::world::EntityKind;
use crate::gamedata::{GameData, test_game_data};
use crate::scene::Scene;
use std::collections::{BTreeMap, BTreeSet};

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

/// Natives still stubbed that a shipped script may reach (justified in `notes/script-runtime.md`,
/// "Native coverage"); any other stub hit fails the regression test. Every remaining stub
/// (`host::is_stub`) has zero static calls in the shipped `.scb` files, so the list is empty.
const ALLOWED_STUB_HITS: &[u16] = &[];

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
        // #128 on a patch: Emb09's StartUp `ejectage` loops over every actor and `IsCharacterInside`
        // (FUN_00571de0) accepts any element, so `GetAttitude` (FUN_00575f00) sees patches too; Game.exe
        // logs "Trying to get attitude" and returns 0, as the engine does.
        let bad: Vec<_> =
            rt.host.kind_mismatches.iter().filter(|m| !matches!(m.0, 229) && !(m.0 == 128 && m.2 == "Patch")).collect();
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

    // A dropped coin (thrown purse / alms) returns gold but never coffer score.
    let coffer = rt.counters.coffer_score;
    assert!(coffer > 0, "static gold bag scores");
    let coin_sprite = scene.sprites.len() - 1;
    let coin = scene.world.bonuses.spawn_coin_drop(coin_sprite, scene.feet_of(hero), 10);
    let purse_before = rt.host.purse;
    assert!(scene.world.bonuses.collect_now(hero, coin, &mut scene.sprites).is_some());
    rt.tick(&mut scene);
    assert_eq!(rt.host.purse, purse_before + 10);
    assert_eq!(rt.counters.coffer_score, coffer, "dropped coins must not farm coffer score");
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

    // NPCs with live AI start their own sequences (H02 idle animations); wait for ours only.
    let ours_running = |rt: &ScriptRuntime| {
        rt.player.running.iter().any(|r| r.seq.steps.iter().any(|s| matches!(s.action, RecordedAction::Action { actor, .. } if actor == h)))
    };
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
        if !ours_running(&rt) {
            break;
        }
    }
    assert!(!ours_running(&rt), "sequence of RecordAction 0..=20 should finish cleanly");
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

/// Debut (EmbTut): the crashed carriage wreck (BOOM `chariot05`, anchor 400,300) is drawn on the road
/// next to the two ZORG gold bags, msg 2 reveals the "Tresor" scroll, and taking it activates the gold
/// (actors 73/74), whose pickup wins the mission.
#[test]
fn embtut_wreck_tresor_and_gold() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "EmbTut_FoC_EC");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    // The wreck canvas covers the gold spawn points (168,702) / (174,716).
    let wreck = scene.sprites.iter().find(|s| s.label == "chariot05").expect("wreck sprite");
    assert_eq!(wreck.origin, (0, 378));
    for t in 1..400 {
        scene.step(t);
        rt.tick(&mut scene);
        rt.apply(&mut scene);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    for id in [73, 74] {
        assert_eq!(rt.host.world.entities[id].kind, EntityKind::Bonus);
        assert!(!rt.host.world.entities[id].active, "gold {id} starts deactivated");
    }
    assert_eq!(scene.world.scrolls.scrolls[4].script.as_deref(), Some("Tresor_80000134"));
    assert_eq!(scene.world.scrolls.scrolls[4].status, 1, "msg 2 sets the Tresor scroll status");
    let hero = scene.heroes()[0];
    scene.world.scrolls.collect_now(hero, 4, &mut scene.sprites);
    for t in 400..420 {
        scene.step(t);
        rt.tick(&mut scene);
        rt.apply(&mut scene);
    }
    for id in [73, 74] {
        let e = &rt.host.world.entities[id];
        assert!(e.active && e.sprite.is_some_and(|s| !scene.sprites[s].hidden), "gold {id} shown");
    }
    scene.world.bonuses.collect_now(hero, 0, &mut scene.sprites).expect("gold collected");
    for t in 420..600 {
        scene.step(t);
        rt.tick(&mut scene);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert_eq!(rt.outcome(), Some(super::host::Outcome::Victory), "picking up the gold wins Debut");
}

/// Centre of flat `FARM` door `d`'s frame polygon.
fn door_frame_centre(scene: &Scene, d: usize) -> (f32, f32) {
    let door = scene.level.buildings.iter().flat_map(|b| b.doors.iter()).nth(d).unwrap();
    let n = door.poly.len() as f32;
    door.poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 as f32 / n, a.1 + p.1 as f32 / n))
}

/// Put hero sprite `h` at `pos` in walk area `area` (layer `layer`), standing.
fn place_hero(scene: &mut Scene, h: usize, pos: (f32, f32), area: Option<usize>, layer: u16) {
    let sp = &mut scene.sprites[h];
    let a = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    (m.pos, m.area, m.layer) = (pos, area, layer);
    m.path.clear();
    m.next = 0;
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
}

fn run_ticks(scene: &mut Scene, rt: &mut ScriptRuntime, ticks: std::ops::Range<u64>) {
    for t in ticks {
        scene.step(t);
        rt.tick(scene);
        rt.apply(scene);
    }
}

/// H02 (Nottingham) round prison tower: StartUp switches off the trigger sectors of gates 83/84
/// (`SetDoorActivation` #191), so the inner gate 83 shows no door cursor and refuses the
/// click-through order until a PC steps into `prison02_800003cb` (the street-side doorstep of
/// gate 81), whose `EnterZone` turns 83/84 on and the entrance gates 81/82 off. Route planning
/// ignores the trigger flag (`0x51abe0`), so the interior stays reachable through 81 and 83.
#[test]
fn h02_prison_tower_interior_reachable() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H02_Not_EC");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..60);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let nav = scene.nav.as_ref().unwrap();
    let (l81, l83) = (nav.door_links[81].unwrap(), nav.door_links[83].unwrap());
    let street = nav.locate((400.0, 2300.0), Some(0)).expect("street area");
    let floor = nav.links[l83].b.area;
    let floor_pos = (470.0, 2120.0);
    assert!(nav.areas[floor].contains(floor_pos), "floor area {floor}");
    let path = nav.find_path(street, (400.0, 2300.0), floor, floor_pos).expect("tower interior reachable");
    let gates: Vec<_> = path.iter().filter_map(|p| p.link).collect();
    assert!(gates.contains(&l81) && gates.contains(&l83), "through gates 81 and 83: {gates:?}");
    // Closed at start: gate 83's trigger is off, so it is not hot and the door order is refused.
    assert!(nav.links[l81].trigger_active && !nav.links[l83].trigger_active);
    let (c81, c83) = (door_frame_centre(&scene, 81), door_frame_centre(&scene, 83));
    assert_eq!(scene.door_at(c81), Some(l81), "gate 81 hot");
    assert_ne!(scene.door_at(c83), Some(l83), "gate 83 not hot at start");
    let robin = *scene.heroes().iter().find(|&&h| scene.sprites[h].label.starts_with("RobinHood")).unwrap();
    assert_eq!(scene.order_through_door(&[robin], l83, false), 0, "gate 83 order refused");
    // A PC on gate 81's doorstep runs prison02's EnterZone.
    let step = (300.0, 2258.0);
    let area = scene.nav.as_ref().unwrap().locate(step, Some(0));
    place_hero(&mut scene, robin, step, area, 0);
    run_ticks(&mut scene, &mut rt, 60..64);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(scene.is_gate_open(83) && scene.is_gate_open(84), "83/84 on after prison02");
    assert!(!scene.is_gate_open(81) && !scene.is_gate_open(82), "81/82 off after prison02");
    assert_eq!(scene.door_at(c83), Some(l83), "gate 83 hot after prison02");
    assert_ne!(scene.door_at(c81), Some(l81), "gate 81 no longer hot");
}

/// H01 (Lincoln) door state at mission start: StartUp's `SetDoorActivation(0)` leaves gates 8, 20,
/// 21, 23, 25 and 37 without a hot trigger sector (gates 0, 4, 5, 22 are switched off only by a later
/// message), and `SetGateFlag8c` (#186) PC-locks gates 20 and 28. The deactivated gate 8 shows no
/// door cursor; the active, PC-locked, link-less building door 28 shows the padlock.
#[test]
fn h01_gate_start_state() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H01_Lin_VL");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..60);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    for g in [8, 20, 21, 23, 25, 37] {
        assert!(!scene.is_gate_open(g), "gate {g} trigger off at start");
    }
    for g in [0, 4, 5, 6, 22, 28] {
        assert!(scene.is_gate_open(g), "gate {g} trigger on at start");
    }
    let p = &scene.world.patches;
    assert!(p.gate_flag(20, 0) && p.gate_flag(28, 0), "#186 PC locks on gates 20 and 28");
    let nav = scene.nav.as_ref().unwrap();
    let l8 = nav.door_links[8].unwrap();
    assert!(!nav.links[l8].trigger_active);
    assert_eq!(scene.door_at(door_frame_centre(&scene, 8)), None, "deactivated gate 8 is not hot");
    // Gates 20 and 28 are single-door houses: linked to their building's interior (a dead end).
    let l28 = nav.door_links[28].expect("house 28 is enterable");
    assert_eq!(scene.door_at(door_frame_centre(&scene, 28)), Some(l28), "gate 28 hot");
    assert!(!nav.is_door_open_for_pc(l28), "gate 28 padlock");
    assert_eq!(scene.door_at(door_frame_centre(&scene, 20)), None, "gate 20 trigger off");
    assert_eq!(scene.locked_door_frame_at(door_frame_centre(&scene, 20)), None, "gate 20 trigger off");
}

/// H01 drawbridge: the rope mechanism (BOOM target slot 4, actor 99, flag `0x0002`) starts
/// deactivated by StartUp; a PC crossing `ZP01TourPtLevis` on the rampart in front of the tower door
/// (gate 10) activates it (also done by the `Beggarpatch01` scroll). Robin can then cut it from the
/// tower room (Lever order), which activates the bridge patches 4 and 3.
#[test]
fn h01_drawbridge_mechanism_after_tower_zone() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H01_Lin_VL");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..30);
    let ti = rt.host.world.entities[99].slot;
    assert_eq!(rt.host.world.entities[99].name.as_deref(), Some("mecanisme_pont_levis_800001e9"));
    let hot = (1215.0, 1740.0);
    assert!(!scene.world.targets.targets[ti].active);
    assert_eq!(scene.target_at_tick(hot, 30), None, "mechanism not hot before the zone");
    // A PC on the rampart in front of the tower door (gate 10) runs ZP01TourPtLevis's EnterZone.
    let robin = *scene.heroes().iter().find(|&&h| scene.sprites[h].label.starts_with("RobinHood")).unwrap();
    let zone = (1361.0, 1717.0);
    let area16 = scene.nav.as_ref().unwrap().locate(zone, Some(2));
    place_hero(&mut scene, robin, zone, area16, 2);
    run_ticks(&mut scene, &mut rt, 30..34);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(scene.world.targets.targets[ti].active, "ZP01TourPtLevis activated the mechanism");
    assert_eq!(scene.target_at_tick(hot, 34), Some(ti), "mechanism hot");
    assert_eq!(scene.target_interact_kind(robin, ti), Some(crate::world::TargetInteractKind::Lever));
    // From the rampart Robin walks through gate 10 into the tower room: the rope's own BOOM area
    // (flat 51 = area 19, layer 2), where `FUN_004bb3a0` sends him (`FUN_00582640`, reach 6 px).
    assert!(scene.order_interact_target(robin, ti, crate::world::TargetInteractKind::Lever));
    let area19 = scene.nav.as_ref().unwrap().locate((1250.0, 1760.0), Some(2));
    let (wa, wp) = scene.world.targets.approach[ti].expect("rope walk point");
    assert_eq!(Some(wa), area19, "the rope's own area");
    let goal = scene.sprites[robin].motion.as_ref().unwrap().path.last().map(|p| p.area);
    assert_eq!(goal, area19, "approach point in the tower room");
    run_ticks(&mut scene, &mut rt, 34..300);
    assert_eq!(scene.sprites[robin].motion.as_ref().unwrap().layer, 2, "cut from the tower room");
    let f = scene.feet_of(robin);
    assert!((f.0 - wp.0).hypot(f.1 - wp.1) <= crate::world::TARGET_REACH, "cut from {f:?}, walk point {wp:?}");
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(scene.is_patch_active(4) && scene.is_patch_active(3), "drawbridge patches 4 and 3");
}

/// Leicester (H04) drawbridge mechanisms: Robin cutting a `0x0002` (Lever) target plays order/anim
/// 0x70 = 112 and dispatches `ActivatedBySword` without script errors.
#[test]
fn h04_mechanism_cut_plays_robin_action() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H04_Lei_VL");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    for t in 1..10 {
        scene.step(t);
        rt.tick(&mut scene);
        rt.apply(&mut scene);
    }
    let robin = *scene.heroes().iter().find(|&&h| scene.sprites[h].label.starts_with("RobinHood")).unwrap();
    let target = (0..scene.world.targets.targets.len())
        .find(|&t| {
            scene.world.targets.targets[t].active
                && scene.target_interact_kind(robin, t) == Some(crate::world::TargetInteractKind::Lever)
        })
        .expect("an active Lever mechanism");
    scene.world.targets.events.push(crate::world::TargetEvent::Interact {
        target,
        hero: robin,
        kind: crate::world::TargetInteractKind::Lever,
    });
    rt.tick(&mut scene);
    rt.apply(&mut scene);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    scene.step(11);
    assert_eq!(scene.actions.heroes[&robin].action(), Some(112), "Robin plays the cut action");
}

/// Door / padlock cursor (`Scene::door_at`): only FARM doors with a drawn frame polygon (the ones
/// `FUN_0051b2a0` gives a trigger sector) are hot; poly-less connectors (open doorways, bridges) are not.
#[test]
fn door_cursor_only_over_drawn_door_frames() {
    let Some(gd) = test_game_data() else { return };
    let scene = Scene::load(&gd, "H02_Not_EC").unwrap();
    let nav = scene.nav.as_ref().unwrap();
    let doors: Vec<_> = scene.level.buildings.iter().flat_map(|b| b.doors.iter()).collect();
    let g81 = doors[81];
    assert!(g81.poly.len() >= 3);
    let n = g81.poly.len() as f32;
    let c = g81.poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 as f32 / n, a.1 + p.1 as f32 / n));
    assert_eq!(scene.door_at(c), nav.door_links[81], "gate 81 frame is hot");
    let mut checked = 0;
    for (i, d) in doors.iter().enumerate() {
        if d.poly.is_empty() && nav.door_links.get(i).copied().flatten().is_some() {
            let p = (d.door_point.0 as f32, d.door_point.1 as f32);
            if scene.door_at(p).is_none() {
                checked += 1;
            }
        }
    }
    assert!(checked > 0, "some poly-less connector point shows no door cursor");
}

/// H01 "ParchArcherDebut" scroll: its recorded sequence pans to the archer (actor 71), plays his bark
/// (`RecordSpeak` `FUN_00572ef0`: speak id < 0x78, element 0x92) and then hint popups 5 and 22.
#[test]
fn h01_archer_scroll_sequence_speaks_and_hints() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H01_Lin_VL");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    for t in 1..100 {
        scene.step(t);
        rt.tick(&mut scene);
        rt.apply(&mut scene);
    }
    let si = scene.world.scrolls.scrolls.iter()
        .position(|s| s.script.as_deref().is_some_and(|n| n.starts_with("ParchArcherDebut")))
        .expect("archer scroll");
    let hero = scene.heroes()[0];
    scene.world.scrolls.collect_now(hero, si, &mut scene.sprites);
    let mut evs = Vec::new();
    for t in 100..600 {
        scene.step(t);
        rt.tick(&mut scene);
        rt.apply(&mut scene);
        evs.extend(rt.take_ui_events());
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let tail: Vec<_> = evs.into_iter().skip_while(|e| !matches!(e, UiEvent::Speech { .. })).collect();
    assert_eq!(
        tail,
        vec![
            UiEvent::Speech { speaker: Some(71), text: 61 },
            UiEvent::Popup { text: 5 },
            UiEvent::Popup { text: 22 },
        ]
    );
}


/// Debut (EmbTut) plays: `PostInitialize` sends message 0 to every soldier on a timer, each
/// soldier's `ProcessMessage(0)` locks it, marches it in (`RecordMove`) and ends with
/// `RecordUnlockAI` + `SetPatrolPath`, so all 13 soldiers end up under AI control and patrolling.
/// Shooting the `cible_merry_men02` target sends msgs 3003..3005, which place merry men 37..39
/// and `UnlockAI` them. The "Tresor" scroll then shows the gold, whose pickup wins.
#[test]
fn embtut_soldiers_patrol_merry_men_join_and_gold_wins() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "EmbTut_FoC_EC");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    let soldiers: Vec<usize> = (46..=58).collect();
    for &i in &soldiers {
        assert_eq!(rt.host.world.entities[i].kind, EntityKind::Soldier, "actor {i}");
    }
    let mut t = 1;
    let at = |scene: &Scene, rt: &ScriptRuntime, i: usize| scene.sprites[rt.host.world.entities[i].sprite.unwrap()].pos;
    let mut run = |scene: &mut Scene, rt: &mut ScriptRuntime, n: u64| {
        for _ in 0..n {
            scene.step(t);
            rt.tick(scene);
            t += 1;
        }
    };
    // Soldier 58 unlocks around tick 254 on 10-point `Path 11`, walks wp 9 → wp 0, and then
    // executes `[Face(7), Post]` (`op 7` → `Game.exe` `0x41032f` → `0x418600(0xffff)`) at wp 0
    // (`(880, 609)`), finishing around tick 520. Track his visited waypoints during the first
    // 1000 ticks so we verify he walks the full route rather than stalling on a post.
    let mut s58_visited = std::collections::BTreeSet::new();
    for _ in 0..1000 {
        run(&mut scene, &mut rt, 1);
        if let Some(p) = rt.host.world.entities[58].path {
            let pos = at(&scene, &rt, 58);
            for (wi, wp) in scene.mission.paths[p as usize].iter().enumerate() {
                let dx = (pos.0 - wp.x as i32) as f32;
                let dy = (pos.1 - wp.y as i32) as f32;
                if dx.hypot(dy) <= 12.0 {
                    s58_visited.insert(wi);
                }
            }
        }
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let before: Vec<_> = soldiers.iter().map(|&i| at(&scene, &rt, i)).collect();
    for &i in &soldiers {
        let e = &rt.host.world.entities[i];
        assert!(!e.ai_locked && !e.scripted && e.moving.is_none(), "soldier {i} still held by the script");
        assert!(!scene.ai.is_locked(e.sprite.unwrap()), "soldier {i} AI locked");
        assert!(e.path.is_some(), "soldier {i} has a patrol path");
    }
    run(&mut scene, &mut rt, 500);
    // Twelve of the thirteen RAILs are one-point guard posts; 58 marches down ten-point route 11
    // (`wp 9 -> wp 0`) and posts at `wp 0` (`Cmd::Post` + `Face(7)`).
    for (&i, &b) in soldiers.iter().zip(&before) {
        let pts = &scene.mission.paths[rt.host.world.entities[i].path.unwrap() as usize];
        let now = at(&scene, &rt, i);
        if pts.len() == 1 {
            let d = |p: (i32, i32)| (((p.0 - pts[0].x as i32).pow(2) + (p.1 - pts[0].y as i32).pow(2)) as f32).sqrt();
            assert!(d(now) <= 8.0 || d(now) < d(b), "soldier {i} neither on nor walking to its post: {now:?}");
        } else {
            assert_eq!(i, 58, "unexpected multi-point soldier {i}");
            assert!(
                s58_visited.len() >= 8 && s58_visited.contains(&0) && s58_visited.contains(&(pts.len() - 1)),
                "soldier 58 did not walk his 10-point route 11: visited {s58_visited:?}",
            );
            let d0 = (((now.0 - pts[0].x as i32).pow(2) + (now.1 - pts[0].y as i32).pow(2)) as f32).sqrt();
            assert!(d0 <= 8.0, "soldier 58 did not end posted at wp 0 ({:?}): {now:?}", (pts[0].x, pts[0].y));
        }
    }

    // The merry men wait off the map until the arrow target is hit.
    for i in 37..=39 {
        let e = &rt.host.world.entities[i];
        assert!(!e.present() && e.ai_locked, "merry man {i} hidden and locked at start");
    }
    let slot = scene
        .world
        .targets
        .targets
        .iter()
        .position(|t| t.script.as_deref().is_some_and(|n| n.starts_with("cible_merry_men02_")))
        .expect("cible_merry_men02 target");
    let target = scene.world.targets.targets[slot].sprite.expect("target sprite");
    let robin = rt.host.world.entities[rt.host.world.pcs[0]].sprite.unwrap();
    assert!(scene.world.targets.on_arrow_hit_sprite(target, robin));
    // They fight the guards once free, so check them as soon as all three are placed.
    let mut waited = 0;
    while !(37..=39).all(|i| rt.host.world.entities[i].present()) {
        run(&mut scene, &mut rt, 1);
        waited += 1;
        assert!(waited < 25 * 20, "merry men never placed");
    }
    run(&mut scene, &mut rt, 2);
    for i in 37..=39 {
        let e = &rt.host.world.entities[i];
        assert!(!e.ai_locked && !e.scripted && !e.dead, "merry man {i} handed to the AI");
        assert!(!scene.ai.is_locked(e.sprite.unwrap()), "merry man {i} AI locked");
    }

    // Tresor scroll -> gold shown -> pickup wins.
    let hero = scene.heroes()[0];
    scene.world.scrolls.collect_now(hero, 4, &mut scene.sprites);
    run(&mut scene, &mut rt, 20);
    scene.world.bonuses.collect_now(hero, 0, &mut scene.sprites).expect("gold collected");
    run(&mut scene, &mut rt, 150);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert_eq!(rt.outcome(), Some(super::host::Outcome::Victory));
}


/// Beggars sell scroll locations (`crate::world::beggars`): H12's beggar takes 50 gold from a
/// named hero (order 125), reveals list 0 (status 1, mirrored into `GetScrollStatus`) and counts
/// the payment; a purse under 50 shows the refused cursor and cannot pay.
#[test]
fn h12_beggar_sells_scroll_locations() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H12_Not_MP");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    let bi = scene.world.beggars.beggars.iter().position(|b| !b.info[0].is_empty()).expect("H12 beggar with info");
    let b = scene.world.beggars.beggars[bi].clone();
    assert_eq!(b.info.len(), 10);
    let list0: Vec<usize> = b.info[0].iter().map(|&s| s as usize).collect();
    assert!(!list0.is_empty());
    let mut heroes: Vec<usize> = scene.heroes();
    heroes.retain(|h| scene.actions.heroes.get(h).and_then(|x| x.stats.as_ref()).is_some_and(|st| st.named));
    let h = *heroes.first().expect("a named hero");
    // Stand the hero 80 px from the beggar (the guards on the way would knock him out).
    let (bp, area, layer) = {
        let m = scene.sprites[b.sprite].motion.as_deref().unwrap();
        (m.pos, m.area, m.layer)
    };
    let sp = &mut scene.sprites[h];
    let a = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    (m.pos, m.area, m.layer) = ((bp.0 + 80.0, bp.1), area, layer);
    m.path.clear();
    m.next = 0;
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    scene.actions.purse = 30;
    assert_eq!(scene.beggar_cursor(h, b.sprite), Some(false));
    assert!(scene.order_give_money(h, b.sprite).is_err());
    scene.actions.purse = 120;
    assert_eq!(scene.beggar_cursor(h, b.sprite), Some(true));
    scene.order_context(h, b.sprite, false).expect("give money order");
    let mut paid = None;
    for t in 1..1000 {
        scene.step(t);
        rt.tick(&mut scene);
        if let Some(ev) = scene.world.beggars.drain_events().pop() {
            paid = Some(ev);
            break;
        }
    }
    let Some(crate::world::BeggarEvent::Paid { hero, beggar, revealed, bark, priority }) = paid else {
        panic!("the hero never paid the beggar");
    };
    assert_eq!((hero, beggar), (h, b.sprite));
    assert_eq!(priority, crate::world::BEGGAR_BARK_PRIORITY);
    assert_eq!(scene.actions.purse, 70);
    assert_eq!(scene.world.beggars.beggars[bi].paid, 1);
    assert_eq!(revealed, list0);
    assert!([99, 101].contains(&bark), "bark {bark}");
    rt.tick(&mut scene);
    for &s in &list0 {
        assert_eq!(scene.world.scrolls.scrolls[s].status, 1, "scroll {s}");
        let e = rt.host.world.slot_entity(EntityKind::Scroll, s).unwrap();
        assert_eq!(rt.host.world.entities[e].scroll_status, 1, "script mirror of scroll {s}");
    }
}

/// P1-1 regression: beggars check and debit the campaign band money (`FUN_00452030(1)` /
/// `FUN_00450b60(1, -50)`), not the mission-local `actions.purse` alone, and the deduction carries
/// back into `Campaign::money` on mission absorb.
#[test]
fn beggar_uses_campaign_money_and_deducts_back_to_campaign() {
    let Some(gd) = test_game_data() else { return };
    let mut campaign = crate::campaign::Campaign::load(&gd, 1).unwrap();
    campaign.money = 100;
    let mut flow = crate::game::GameFlow::new(Some(campaign));
    flow.in_campaign = true;

    let (mut scene, mut rt) = runtime(&gd, "H12_Not_MP");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    scene.campaign_money = Some(100);
    assert_eq!(scene.actions.purse, 0);

    let b = scene
        .world
        .beggars
        .beggars
        .iter()
        .find(|b| !b.info[0].is_empty())
        .expect("H12 beggar with info")
        .clone();
    let h = scene
        .heroes()
        .into_iter()
        .find(|&hi| scene.actions.heroes.get(&hi).and_then(|x| x.stats.as_ref()).is_some_and(|st| st.named))
        .expect("a named hero");
    let (bp, area, layer) = {
        let m = scene.sprites[b.sprite].motion.as_deref().unwrap();
        (m.pos, m.area, m.layer)
    };
    {
        let sp = &mut scene.sprites[h];
        let a = sp.object().anchor;
        let m = sp.motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer) = ((bp.0 + 30.0, bp.1), area, layer);
        m.path.clear();
        m.next = 0;
        sp.pos = m.feet();
        sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    }

    // With campaign money 100 and mission-local actions.purse == 0, the beggar is payable.
    assert_eq!(scene.beggar_cursor(h, b.sprite), Some(true));
    scene.order_give_money(h, b.sprite).expect("give money order with campaign money");

    let mut paid = false;
    for t in 1..1000 {
        scene.step(t);
        rt.tick(&mut scene);
        if !scene.world.beggars.drain_events().is_empty() {
            paid = true;
            break;
        }
    }
    assert!(paid, "beggar payment should complete using campaign money");
    assert_eq!(scene.actions.purse, -50);
    assert_eq!(scene.band_money(), 50);
    assert_eq!(rt.host.purse, -50);
    // Still 50 left -> can pay once more; after losing another 50 (e.g. a thrown purse) -> refused.
    assert_eq!(scene.beggar_cursor(h, b.sprite), Some(true));
    scene.actions.purse -= 50;
    assert_eq!(scene.band_money(), 0);
    assert_eq!(scene.beggar_cursor(h, b.sprite), Some(false));
    assert!(scene.order_give_money(h, b.sprite).is_err());

    // Deduction carries back to Campaign::money through GameFlow::absorb_script.
    flow.absorb_script(&mut rt, &scene);
    assert_eq!(flow.campaign.as_ref().unwrap().money, 50);
}


/// H01 tower balcony door (gate 22, kind 3, frame at (1739, 1009), the small round turret by the
/// ivy east of the keep; playtest screenshot "used to be locked"). It belongs to `Lincoln - Patch07`
/// (patch 7, single group: the closed roof drawn while inactive). Its file flags `+0x8c..` are
/// `[0, 1, 1, 0]` (open for PCs, shut for soldiers and civilians) and its alternate set `+0x90..` is
/// all clear. Game.exe never swaps at load (`FUN_0054fe10` is only called from the go-active
/// `FUN_00550070` and `DeactivatePatch` `FUN_00550220`), and the kind-3 traversal test (`0x51abe0`)
/// only refuses a PC on `+0x8c` without the lockpick skill, so heroes may walk through it from the
/// start: it is not locked in the original either. A PC entering `ZP07Bas` / `ZP07Haut` sends
/// msg 7: `ActivatePatch(7)` (cutaway; door flags swapped to all-open), gate 23 hot, gate 22 off.
#[test]
fn h01_balcony_door_22_start_state() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H01_Lin_VL");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..60);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let p7 = &scene.world.patches.patches[7];
    assert_eq!((p7.name.as_str(), p7.doors.as_slice(), p7.multi_group), ("Lincoln - Patch07", &[22u16][..], false));
    assert!(!scene.is_patch_active(7));
    let d22 = scene.level.buildings.iter().flat_map(|b| b.doors.iter()).nth(22).unwrap();
    assert_eq!((d22.kind, d22.door_point), (3, (1739, 1009)));
    assert_eq!(scene.world.patches.door_flags[22], [false, true, true, false], "file flags +0x8c.. at start");
    let nav = scene.nav.as_ref().unwrap();
    let l22 = nav.door_links[22].unwrap();
    assert!(nav.is_door_open_for_pc(l22), "heroes pass gate 22 at start");
    assert!(!nav.is_door_lockpickable(l22));
    assert!(nav.links[l22].trigger_active && !scene.is_gate_open(23));
    assert_eq!(scene.door_at(door_frame_centre(&scene, 22)), Some(l22), "door cursor, no padlock");
    assert_eq!(scene.locked_door_frame_at(door_frame_centre(&scene, 22)), None);
    // The balcony (end a) reaches the room behind (end b) through gate 22.
    let (a, b) = (nav.links[l22].a, nav.links[l22].b);
    let path = nav.find_path(a.area, (1727.0, 1013.0), b.area, (1754.0, 1005.0)).expect("room reachable");
    assert!(path.iter().any(|p| p.link == Some(l22)));
    // A PC inside runs ZP07's EnterZone: the cutaway opens and the door's alternate set applies.
    let robin = *scene.heroes().iter().find(|&&h| scene.sprites[h].label.starts_with("RobinHood")).unwrap();
    let zone = rt.host.world.locations.iter().find(|l| l.name() == Some("ZP07Bas_80000178")).expect("ZP07Bas zone");
    let crate::script::world::LocationKind::Sector { poly, .. } = &zone.kind else { panic!("ZP07Bas is a sector") };
    let n = poly.len() as f32;
    let inside = poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 as f32 / n, a.1 + p.1 as f32 / n));
    assert!(zone.contains(inside), "{poly:?}");
    let area = nav.locate(inside, Some(zone.layer));
    place_hero(&mut scene, robin, inside, area, zone.layer);
    run_ticks(&mut scene, &mut rt, 60..64);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(scene.is_patch_active(7), "ZP07 opened the cutaway");
    assert_eq!(scene.world.patches.door_flags[22], [false; 4], "alternate flags +0x90.. swapped in");
    assert!(scene.is_gate_open(23) && !scene.is_gate_open(22), "gate 23 hot, gate 22 off");
}

/// WP-7 / P2-7: an `a1` patch's `ActivatePatch` (`FUN_00550150`) only starts group 149; `patch+0`
/// (`IsPatchActive`), the FACE / WOAW lists and the door flag swap change when it ends
/// (`FUN_004aa2f0` → `FUN_00550070`). A second call while 149 plays completes it at once
/// (`0x550158..0x55016b`) and a one-shot patch then ignores the rest (`0x550179`) [bin].
#[test]
fn patch_activation_waits_for_group_149() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let find = |s: &Scene, name: &str| s.world.patches.patches.iter().position(|p| p.name == name).unwrap();
    let (bridge, mech) = (find(&s, "Lincoln - Pont_levis"), find(&s, "Lincoln - mecanisme"));
    let bs = s.world.patches.patches[bridge].sprite.unwrap();
    let len = crate::anim::group_ticks(&s.sprites[bs].object().groups[1]);
    let masks = s.world.patches.mask_enabled.clone();
    let doors = s.world.patches.door_flags.clone();
    assert_eq!(s.activate_patch(bridge, 10), Some(false), "149 plays first");
    assert!(!s.is_patch_active(bridge) && s.world.patches.patches[bridge].opening);
    assert_eq!(s.world.patches.mask_enabled, masks, "FACE lists wait for 149");
    s.world.step(10 + len - 1, &mut s.sprites, s.nav.as_mut());
    assert!(!s.is_patch_active(bridge), "still opening");
    s.world.step(10 + len, &mut s.sprites, s.nav.as_mut());
    assert!(s.is_patch_active(bridge) && !s.world.patches.patches[bridge].opening);
    assert_ne!(s.world.patches.mask_enabled, masks, "open: drawbridge masks switched");

    // The mechanism owns doors 11..=16: their lock flags only swap once it has opened.
    assert_eq!(s.activate_patch(mech, 20), Some(false));
    assert_eq!(s.world.patches.door_flags, doors, "doors wait for 149");
    assert_eq!(s.activate_patch(mech, 21), Some(true), "second call completes the opening");
    assert!(!s.world.patches.patches[mech].opening);
    let swapped = s.world.patches.door_flags.clone();
    assert_eq!(s.activate_patch(mech, 22), Some(true), "one-shot: ignored");
    assert_eq!(s.world.patches.door_flags, swapped);
    // `DeactivatePatch` (`FUN_00550220`) is immediate and swaps the doors back.
    assert!(s.set_patch_active(mech, false, 30));
    assert!(!s.is_patch_active(mech));
    assert_eq!(s.world.patches.door_flags, doors);
}

/// WP-7 / P2-8: entering Sherwood lays each item sector's reserve on its `#200` points in piles of
/// `min(5, left)` (`0x580b70`); what heroes pick up leaves the reserve (`0x580430` recount) [bin].
#[test]
fn sherwood_reserve_piles_and_recount() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "Sherwood");
    rt.host.hq.in_hq = true;
    rt.host.hq.reserve = vec![12, 0, 0, 0, 0, 0, 0, 0, 3];
    rt.host.messages.push_back(super::host::Message { target: None, msg: 1001, a1: 0, a2: 0 });
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..5);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let b = &scene.world.bonuses;
    let piles: Vec<(u16, u16)> = b.bonuses[b.base_count()..].iter().map(|p| (p.kind, p.value)).collect();
    assert_eq!(piles, vec![(0, 5), (0, 5), (0, 2), (7, 3)], "arrows 5+5+2, wasps' nests 3 (sector 8)");
    for p in &b.bonuses[b.base_count()..] {
        let si = p.sprite.unwrap();
        assert!(!scene.sprites[si].hidden);
        assert_eq!(scene.sprites[si].pos, (i32::from(p.x), i32::from(p.y)));
    }
    let left = rt.host.hq.reserve_left.clone().unwrap();
    assert_eq!((left[0], left[1], left[8]), (12, 0, 3));
    // A hero takes the first arrow pile: 7 arrows stay in the reserve.
    let hero = scene.heroes()[0];
    let first = scene.world.bonuses.base_count();
    scene.world.bonuses.collect_now(hero, first, &mut scene.sprites);
    run_ticks(&mut scene, &mut rt, 5..7);
    assert_eq!(rt.host.hq.reserve_left.as_ref().unwrap()[0], 7);
    // Already laid out: a later tick does not lay out another set.
    assert_eq!(scene.world.bonuses.bonuses.len(), first + 4);
}

/// WP-7 / P2-8: entering Sherwood lays the collected relics (`campaign+0x84`, in order) one per
/// sector-12 `#200` point (`0x580e80`) [bin]; the engine shows a relic listed twice once and keeps
/// the trophies out of reach (picking one up would push it again, `0x497ade`) [eng].
#[test]
fn sherwood_lays_collected_relics_as_trophies() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "Sherwood");
    rt.host.hq.in_hq = true;
    rt.host.hq.reserve = vec![0; 9];
    rt.host.hq.relics = vec![3, 0, 3];
    rt.host.messages.push_back(super::host::Message { target: None, msg: 1001, a1: 0, a2: 0 });
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..5);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let pts: Vec<(f32, f32)> = rt.host.production[&12]
        .2
        .iter()
        .filter_map(|&h| rt.host.world.locations.get(super::world::unhandle(h, super::world::tag::LOCATION)?).map(|l| l.pos))
        .collect();
    assert_eq!(pts.len(), 7, "sherwood.scb names 7 trophy points");
    let base = scene.world.bonuses.base_count();
    let laid: Vec<(u16, u16, u16)> = scene.world.bonuses.bonuses[base..].iter().map(|b| (b.kind, b.x, b.y)).collect();
    let at = |i: usize| (pts[i].0.round() as u16, pts[i].1.round() as u16);
    assert_eq!(laid, vec![(15, at(0).0, at(0).1), (12, at(1).0, at(1).1)], "RELIC_Stamp then RELIC_Ampulla");
    for i in base..base + 2 {
        let b = &scene.world.bonuses.bonuses[i];
        let si = b.sprite.unwrap();
        assert!(!scene.sprites[si].hidden);
        assert!(scene.world.bonuses.is_trophy(i));
        assert_eq!(scene.bonus_at((f32::from(b.x), f32::from(b.y) - 4.0)), None, "display only");
    }
    let hero = scene.heroes()[0];
    assert!(scene.world.bonuses.collect_now(hero, base, &mut scene.sprites).is_none());
    run_ticks(&mut scene, &mut rt, 5..7);
    assert_eq!(scene.world.bonuses.bonuses.len(), base + 2, "laid once");
}

/// WP-7 / P2-7: `DeclareAsCombatTrainer` (#214, `FUN_00579160`) sets the soldier's `+0x496`
/// (blows leave health and KO meter: `0x471e54`, `0x482203`) and `+0xa39` [bin]. Sherwood declares
/// actor 21.
#[test]
fn sherwood_combat_trainer_is_invulnerable() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "Sherwood");
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..3);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let e = &rt.host.world.entities[21];
    assert!(e.combat_trainer, "StartUp declares actor 21");
    let si = e.sprite.unwrap();
    assert!(scene.actions.invulnerable.contains(&si));
    let (hp, ko) = scene.actions.npcs.get(&si).map(|n| (n.health, n.ko_meter)).unwrap();
    scene.on_npc_hit(si, None, crate::actions::Hit { health: 40, ko: 200 });
    let n = scene.actions.npcs.get(&si).unwrap();
    assert_eq!((n.health, n.ko_meter), (hp, ko));
}

/// Playtest (Silver Arrow, `H07_Not_MK`): "no dialog, trapped in the start area, I can kill the
/// Sheriff, guards ignore me". Plays the contest with a real bow shot, then the duel:
/// 1. msg 3 → msg 4 → the Sheriff walks path 0; its waypoint 23 (`Sheriff__23___800005a7`
///    `ReachPoint`) sends msg 5: phase 3, `SetInvisible(Robin, 0)` and `RecordPlayDialog(0)`, which is
///    the `.red` dialogue 0 (order 0xc → `FUN_0052b100`, the `ShowDialogBox` menu), not hint popup 0.
/// 2. In the duel the Sheriff's `ActionChange` (`FUN_00403190` ← `0x4644f4`) makes him flee once his
///    health is <= 150 (msg 6: phase 5, dialogue 2, soldiers unlocked) instead of dying; without it
///    the phase stays 3, the arena exit keeps pushing Robin back (msg 16) and the guards stay locked.
#[test]
fn h07_silver_arrow_contest_dialogue_and_sheriff_duel() {
    use crate::actions::Order;
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H07_Not_MK");
    rt.popup_auto_close = Some(5);
    let startup_ci = rt.vm.startup_index().expect("StartUp class");
    let phase = |rt: &ScriptRuntime| rt.vm.instances[startup_ci].h_vars[2];
    let robin_ent = rt.host.world.pcs[0];
    let robin = rt.host.world.entities[robin_ent].sprite.expect("Robin sprite");
    let sheriff_ent = 140usize;
    let sheriff = rt.host.world.entities[sheriff_ent].sprite.expect("Sheriff sprite");
    let mut t = 0u64;
    let mut dialogs: Vec<i32> = Vec::new();
    let step = |scene: &mut Scene, rt: &mut ScriptRuntime, t: &mut u64, dialogs: &mut Vec<i32>| {
        scene.step(*t);
        rt.tick(scene);
        dialogs.extend(rt.host.dialog_boxes.drain(..));
        *t += 1;
    };
    while t < 800 && !(phase(&rt) == 1 && !rt.host.user_locked) {
        step(&mut scene, &mut rt, &mut t, &mut dialogs);
    }
    assert_eq!(phase(&rt), 1, "contest phase");
    assert!(rt.host.world.entities[robin_ent].invisible, "Robin is disguised during the contest");

    // A real bow shot at the contest target.
    let target = scene.world.targets.targets.iter()
        .position(|t| t.script.as_deref().is_some_and(|n| n.starts_with("Target_concours_01")))
        .expect("H07 Target_concours_01");
    let target_sprite = scene.world.targets.targets[target].sprite.expect("target sprite");
    scene.order_shoot_target(robin, target_sprite).expect("shoot the contest target");
    let t0 = t;
    while t < t0 + 1500 && phase(&rt) < 3 {
        step(&mut scene, &mut rt, &mut t, &mut dialogs);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert_eq!(phase(&rt), 3, "the Sheriff's waypoint 23 starts the duel (msg 5)");
    assert!(!rt.host.world.entities[robin_ent].invisible, "msg 5 drops Robin's disguise");
    assert!(dialogs.contains(&0), "RecordPlayDialog(0) opens .red dialogue 0: {dialogs:?}");
    assert!(rt.popup().is_none(), "RecordPlayDialog is not a hint popup");

    // The duel: Robin keeps striking the Sheriff (250 health from msg 5).
    let t1 = t;
    while t < t1 + 4000 && phase(&rt) == 3 {
        if t % 10 == 0 {
            let _ = scene.order_action(robin, Order::Sword, sheriff);
        }
        step(&mut scene, &mut rt, &mut t, &mut dialogs);
    }
    assert_eq!(phase(&rt), 5, "the Sheriff flees at <= 150 health (ActionChange → msg 6)");
    for _ in 0..20 {
        step(&mut scene, &mut rt, &mut t, &mut dialogs);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert!(!rt.host.world.entities[sheriff_ent].dead, "the Sheriff cannot be killed in the duel");
    assert!(dialogs.contains(&2), "msg 6 plays dialogue 2: {dialogs:?}");
    // msg 6 → `LockAllSoldierAI(0)`: the contest guards are no longer held.
    let g = 146usize;
    assert!(!rt.host.world.entities[g].ai_locked, "soldier 146 unlocked after the duel");
}

/// Playtest (S01 "after untying the heroes nothing changes"): S01's Stutely and merry men are TOTO
/// actors, i.e. `RHPC` player characters (`FUN_004d8460` files every type `& 0xf == 0xc` element in
/// the level PC list `+0x4940`). StartUp removes and deactivates them; cutting a merry man loose
/// (`MMaTarget.ActivatedBySword` → sequence → msg 1) puts him back (`SetActorLocation` +
/// `Activate`) and `AddPCToGang`s him. He must then be a hero the player commands.
#[test]
fn s01_untied_merry_man_joins_as_controllable_hero() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "S01_Not_VL");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..20);
    let mm = 100usize;
    assert_eq!(rt.host.world.entities[mm].kind, EntityKind::Pc);
    let s = rt.host.world.entities[mm].sprite.expect("merry man sprite");
    assert_eq!(scene.sprites[s].kind, crate::scene::SpriteKind::Hero, "TOTO PCs load as heroes");
    assert!(scene.sprites[s].hidden && !scene.heroes().contains(&s), "removed at start");
    let robin = scene.heroes()[0];
    let ti = scene.world.targets.targets.iter()
        .position(|t| t.script.as_deref().is_some_and(|n| n.starts_with("MMaTarget")))
        .expect("MMaTarget");
    scene.world.targets.events.push(crate::world::TargetEvent::Interact {
        target: ti,
        hero: robin,
        kind: crate::world::TargetInteractKind::Lever,
    });
    // The prison guards would attack him (Robin clears them first in play): keep them out of it.
    scene.ai.enabled = false;
    run_ticks(&mut scene, &mut rt, 20..220);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let e = &rt.host.world.entities[mm];
    assert!(e.present() && !e.scripted, "freed and handed to the player");
    assert!(scene.heroes().contains(&s), "MerryManA is a selectable hero");
    assert!(scene.actions.heroes.contains_key(&s), "MerryManA has hero combat state");
    assert!(rt.host.hq.gang_added.contains(&crate::campaign::pc_index("MerryManA").unwrap()));
    // He takes a move order and walks.
    let from = scene.feet_of(s);
    // The cell is closed by the portcullis (`mecanisme_herse`), so walk inside it.
    let nav = scene.nav.clone().unwrap();
    let (fa, _) = nav.resolve(from, None, 32).unwrap();
    let goal = [(40.0, 0.0), (-40.0, 0.0), (0.0, 25.0), (0.0, -25.0)]
        .iter()
        .map(|d| (from.0 + d.0, from.1 + d.1))
        .find(|&p| nav.resolve(p, None, 4).is_some_and(|(a, _)| a == fa))
        .expect("walkable spot next to the merry man");
    assert_eq!(scene.order_move(&[s], goal, false), 1, "path from {from:?} to {goal:?}");
    run_ticks(&mut scene, &mut rt, 220..300);
    let to = scene.feet_of(s);
    assert!((to.0 - from.0).hypot(to.1 - from.1) > 15.0, "MerryManA walked: {from:?} -> {to:?}");
}

/// Playtest (Debut "the traps with people require getting too close to shoot them"): `FUN_0047b760`
/// checks a bow shot at a non-human target with `FUN_0047b8a0(.., forest)`, the SPOK forest byte
/// `[level+0x4aa8]` doubling the profile range. Debut (Croisement03) is a forest level, so Robin
/// shoots `cible_merry_men02` from 800 px (y stretched by 1.33), not 400.
///
/// Playtest R43 ("the targets that trigger the traps are too permissive in the distance"): out of
/// that range Game.exe shoots nothing. The bow cursor is the red target (`FUN_004dd410` →
/// `CUR 0x113`) and the click posts no order (`FUN_004df070`); Robin does not walk into range.
/// The zoomed-out pick aid still finds the target, but never extends the range.
#[test]
fn embtut_forest_bow_targets_use_double_range() {
    use crate::actions::{Order, bow_dist};
    use crate::game::context_cursor;
    use crate::ui::CursorKind;
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "EmbTut_FoC_EC");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    assert!(scene.level.forest);
    let sys = crate::text::TextSystem::load(&gd).unwrap();
    let hud = crate::ui::Hud::new(&gd, &sys, &scene).unwrap();
    let robin = rt.host.world.entities[rt.host.world.pcs[0]].sprite.unwrap();
    let slot = scene.world.targets.targets.iter()
        .position(|t| t.script.as_deref().is_some_and(|n| n.starts_with("cible_merry_men02_")))
        .unwrap();
    let target = scene.world.targets.targets[slot].sprite.unwrap();
    let base = scene.shoot_range_of(robin);
    assert_eq!(scene.shoot_range_at(robin, target), 2.0 * base);
    let guard = rt.host.world.entities[46].sprite.unwrap();
    assert_eq!(scene.shoot_range_at(robin, guard), base, "humans keep the plain range");

    let d = |scene: &Scene| bow_dist(scene.feet_of(robin), scene.feet_of(target));
    // A drawn pixel of the board (the frame's centre column, a third of the way down).
    let (fx, fy, fw, fh) = crate::scene::sprite_rect_at(&scene.sprites[target], &scene.frame_sizes, 0).unwrap();
    let on_board = (fx + (fw / 2.0).floor() + 0.5, fy + (fh / 3.0).floor() + 0.5);
    assert_eq!(scene.target_at_tick(on_board, 0), Some(slot));

    // 1. From the start, beyond the doubled range: red cursor, the order is refused, no walk.
    let d0 = d(&scene);
    assert!(d0 > 2.0 * base, "Robin starts beyond the doubled range ({d0})");
    assert!(!scene.target_in_bow_range(robin, target));
    assert_eq!(
        context_cursor(&scene, &hud, &[robin], Some(Order::Shoot), on_board, 0),
        CursorKind::TargetRed
    );
    assert_eq!(scene.order_shoot_target(robin, target), Err("out of range"));
    let p0 = scene.feet_of(robin);
    for t in 1..60 {
        scene.step(t);
    }
    assert_eq!(scene.feet_of(robin), p0, "an out-of-range bow click does not walk Robin");
    // Zoomed out, the pick aid finds the target from off its pixels, but the range still holds.
    scene.pick_slack = crate::scene::PickSlack::for_zoom(0.5);
    let off = (fx + fw + 6.0, fy + fh / 2.0);
    assert_eq!(scene.target_at_tick(off, 0), Some(slot), "zoomed-out pick aid");
    assert_eq!(
        context_cursor(&scene, &hud, &[robin], Some(Order::Shoot), off, 0),
        CursorKind::TargetRed
    );
    scene.pick_slack = crate::scene::PickSlack::for_zoom(1.0);
    assert_eq!(scene.target_at_tick(off, 0), None, "zoom 1: no slack, no frame margin");

    // 2. Walk toward the target and stop just inside the doubled range (beyond the plain one).
    let goal = scene.feet_of(target);
    assert!(scene.order_move(&[robin], goal, false) >= 1);
    let mut t = 60;
    while t < 3000 && d(&scene) >= 2.0 * base - 20.0 {
        t += 1;
        scene.step(t);
        rt.tick(&mut scene);
    }
    scene.order_stop(&[robin]);
    for _ in 0..40 {
        t += 1;
        scene.step(t);
        rt.tick(&mut scene);
    }
    assert!(scene.target_in_bow_range(robin, target), "Robin walked into range: {}", d(&scene));
    assert_eq!(
        context_cursor(&scene, &hud, &[robin], Some(Order::Shoot), on_board, t),
        CursorKind::Target
    );
    let from = scene.feet_of(robin);
    scene.order_shoot_target(robin, target).expect("shoot the cage target");
    let mut hit = false;
    for _ in 0..1500 {
        t += 1;
        scene.step(t);
        if scene.world.targets.events.iter().any(|e| matches!(e, crate::world::TargetEvent::Arrow { target: s, .. } if *s == slot)) {
            hit = true;
            break;
        }
    }
    assert!(hit, "the arrow reached cible_merry_men02");
    let shot_from = bow_dist(from, scene.feet_of(target));
    assert!(shot_from > base, "Robin shot from beyond the plain 400 px range: {shot_from}");
    assert!((scene.feet_of(robin).0 - from.0).abs() < 1.0 && (scene.feet_of(robin).1 - from.1).abs() < 1.0, "shot where he stood");
}

/// Playtest (Debut "the NPCs do nothing"): the hidden archers freed by `cible_hidden_archer02`
/// (`SetActorLocation` + `RecordUnlockAI`) are `MerryManBow` soldiers whose profile has a bow
/// (ranged record 1, 250 px). They are bowmen to the AI and shoot a guard that comes in range.
#[test]
fn embtut_freed_hidden_archers_shoot_guards() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "EmbTut_FoC_EC");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    let slot = scene.world.targets.targets.iter()
        .position(|t| t.script.as_deref().is_some_and(|n| n.starts_with("cible_hidden_archer02_")))
        .unwrap();
    let target = scene.world.targets.targets[slot].sprite.unwrap();
    let robin = rt.host.world.entities[rt.host.world.pcs[0]].sprite.unwrap();
    assert!(scene.world.targets.on_arrow_hit_sprite(target, robin));
    run_ticks(&mut scene, &mut rt, 1..80);
    let archer = rt.host.world.entities[40].sprite.unwrap();
    let n = scene.ai.npc_of(archer).expect("archer NPC");
    assert!(rt.host.world.entities[40].present() && !rt.host.world.entities[40].ai_locked);
    assert!(scene.ai.npcs[n].ranged, "MerryManBow is a bowman");
    // Bring an enemy guard into the archer's bow range.
    let g = rt.host.world.entities[53].sprite.unwrap();
    let ap = scene.feet_of(archer);
    let nav = scene.nav.clone().unwrap();
    let dir = scene.sprites[archer].motion.as_deref().unwrap().dir;
    let v = crate::anim::dir_vector(dir);
    let layer = scene.sprites[archer].motion.as_deref().unwrap().layer;
    let (area, p) = nav.resolve((ap.0 + v.0 * 120.0, ap.1 + v.1 * 120.0), Some(layer), 64).expect("walkable spot facing the archer");
    place_hero(&mut scene, g, p, Some(area), nav.areas[area].layer);
    let mut shot = false;
    for t in 80..600 {
        scene.step(t);
        rt.tick(&mut scene);
        rt.apply(&mut scene);
        let sub = scene.ai.npcs[n].sub;
        if matches!(sub, crate::ai::sub::BOW_LOADING | crate::ai::sub::BOW_AIMING | crate::ai::sub::BOW_SHOOTING) {
            shot = true;
            break;
        }
    }
    assert!(shot, "the freed archer never drew his bow (sub {:#x})", scene.ai.npcs[n].sub);
}

/// Review R36 L2: `SetProperty(_, 3, 0)` is the KO-meter setter `+0xdc(0, 0, 1)` (`0x572300`
/// case 3); `FUN_00471c00` gets a character up once the meter is below 30. H07's Sheriff
/// (actor 140) knocked out, then a script write of 0: he is up on the next tick.
#[test]
fn r36_ko_meter_write_zero_gets_a_knocked_out_npc_up() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H07_Not_MK");
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..3);
    let si = rt.host.world.entities[140].sprite.expect("Sheriff sprite");
    let n = scene.actions.npcs.get_mut(&si).unwrap();
    n.ko_meter = 300;
    n.state = crate::actions::NpcState::KnockedOut { until: u64::MAX };
    rt.host.vital_writes.push((140, 3, 0));
    run_ticks(&mut scene, &mut rt, 3..5);
    let n = &scene.actions.npcs[&si];
    assert!(!matches!(n.state, crate::actions::NpcState::KnockedOut { .. }), "{:?}", n.state);
    assert!(n.ko_meter < 30);
}

// ---------------------------------------------------------------- review B2–B7 (mission audit)

/// Put hero sprite `h` at `pos` on whatever walk area is there (layer hint `layer`).
fn teleport(scene: &mut Scene, h: usize, pos: (f32, f32), layer: u16) {
    let area = scene.nav.as_ref().and_then(|n| n.locate(pos, Some(layer)));
    let layer = area.map_or(layer, |a| scene.nav.as_ref().unwrap().areas[a].layer);
    place_hero(scene, h, pos, area, layer);
}

/// A point inside script location `l` (its anchor, or the centroid of its sector).
fn inside_point(loc: &super::world::Location) -> (f32, f32) {
    if loc.contains(loc.pos) {
        return loc.pos;
    }
    if let super::world::LocationKind::Sector { poly, .. } = &loc.kind {
        let n = poly.len() as f32;
        return poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 as f32 / n, a.1 + p.1 as f32 / n));
    }
    loc.pos
}

/// One game tick the way the game runs it: scene step (with the script filters), then the script.
fn game_tick(scene: &mut Scene, rt: &mut ScriptRuntime, t: u64) {
    rt.step_scene(scene, t);
    rt.tick(scene);
    rt.apply(scene);
    let _ = rt.host.dialog_boxes.drain(..);
    if rt.popup().is_some() {
        rt.close_popup();
    }
}

fn entity_named(rt: &ScriptRuntime, prefix: &str) -> usize {
    rt.host
        .world
        .entities
        .iter()
        .position(|e| e.name.as_deref().is_some_and(|n| n.starts_with(prefix)))
        .unwrap_or_else(|| panic!("no entity {prefix}"))
}

/// Review B2: H10's `DuelZone.EnterZone` makes every PC but the main one unavailable (#38) and
/// `StartUp.CheckVictoryCondition` then tests `#253(26) || #253(25)` (a carrier still standing).
/// #253 (`0x57b800`) has no availability test, so the duel starts without a defeat.
#[test]
fn b2_h10_duel_zone_is_not_a_defeat() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H10_Yor_VL");
    rt.popup_auto_close = Some(1);
    rt.start(&scene);
    for t in 1..30 {
        game_tick(&mut scene, &mut rt, t);
    }
    let zone = rt.host.world.locations.iter().position(|l| l.name().is_some_and(|n| n.starts_with("DuelZone"))).expect("DuelZone");
    // The duel is armed once the story reached stage 2 (global 0).
    rt.host.call_native_for_test(1, &[0, 2]);
    let main = super::world::unhandle(rt.host.call_native_for_test(211, &[]) as u32, super::world::tag::ACTOR).expect("GetMainPC");
    let h = rt.host.world.entities[main].sprite.unwrap();
    let loc = &rt.host.world.locations[zone];
    let (p, layer) = (inside_point(loc), loc.layer);
    teleport(&mut scene, h, p, layer);
    let mut unavailable = false;
    for t in 30..30 + 25 * 8 {
        game_tick(&mut scene, &mut rt, t);
        unavailable |= rt.host.world.pcs.iter().any(|&e| e != main && !rt.host.world.entities[e].character_available);
    }
    assert!(unavailable, "DuelZone.EnterZone did not run");
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert_ne!(rt.outcome(), Some(super::host::Outcome::Defeat), "H10 lost when the duel started");
}

/// #253 (`0x57b800`): a PC is "out" only when dead (PC vtable `+0x48` = `0x470160`, health < 1):
/// a knocked-out carrier still counts, a dead one does not (no reinforcements in the engine).
#[test]
fn pc_action_253_counts_knocked_out_but_not_dead_pcs() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H10_Yor_VL");
    rt.popup_auto_close = Some(1);
    rt.start(&scene);
    for t in 1..10 {
        game_tick(&mut scene, &mut rt, t);
    }
    let action = (0..30)
        .find(|&a| rt.host.call_native_for_test(253, &[a]) != 0)
        .expect("some PC action");
    let with: Vec<usize> = rt
        .host
        .world
        .pcs
        .clone()
        .into_iter()
        .filter(|&e| rt.host.pc_has_action(e, action))
        .collect();
    assert!(!with.is_empty());
    for &e in &with {
        rt.host.world.entities[e].ko = true;
    }
    assert_ne!(rt.host.call_native_for_test(253, &[action]), 0, "knocked-out PCs are not out");
    for &e in &with {
        rt.host.world.entities[e].dead = true;
    }
    assert_eq!(rt.host.call_native_for_test(253, &[action]), 0, "dead PCs are out");
    // #210 has no state test.
    assert_ne!(rt.host.call_native_for_test(210, &[action]), 0);
}

/// Review B3: Tac03's `Officier.FilterAIEvent` answers `EVENT-GOTHIT` (code 13) by sending
/// message 1002 to actors 89/90/99, then 91/98/95, then 97; their `ProcessMessage` brings the
/// reinforcement knights and swordsmen into play (`RecordEnterGame`).
#[test]
fn b3_tac03_officer_hit_calls_reinforcements() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "Tac03_FoC_MP");
    rt.popup_auto_close = Some(1);
    rt.start(&scene);
    for t in 1..10 {
        game_tick(&mut scene, &mut rt, t);
    }
    let wave = [89usize, 90, 99, 91, 98, 95, 97];
    assert!(wave.iter().all(|&e| !rt.host.world.entities[e].present()), "the reinforcements start off the map");
    let officer = entity_named(&rt, "Officier");
    let os = rt.host.world.entities[officer].sprite.unwrap();
    let hero = scene.heroes()[0];
    scene.on_npc_hit(os, Some(hero), crate::actions::Hit { health: 1, ko: 0 });
    let calls = rt.handler_calls;
    // Each soldier counts once it has entered the map: a reinforcement whose patrol crosses one
    // of the mission's pit traps (`trou*` zones, enemy soldiers only) may fall in later.
    let mut entered = std::collections::BTreeSet::new();
    for t in 10..10 + 25 * 40 {
        game_tick(&mut scene, &mut rt, t);
        entered.extend(wave.iter().copied().filter(|&e| rt.host.world.entities[e].present()));
    }
    assert!(rt.handler_calls > calls);
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    let missing: Vec<_> = wave.iter().filter(|e| !entered.contains(*e)).map(|&e| rt.host.world.entities[e].name.clone()).collect();
    assert!(missing.is_empty(), "reinforcements that never entered: {missing:?}");
}

/// Review B3: S04's VIPs (`PrinceJohn`, `Sheriff`, …) drop `EVENT-VIEW` / `HEAR` / `SEES-SHADOW`
/// in `FilterAIEvent`: a hero right in front of Prince John is never "seen" by him. Without the
/// filter the same setup is a sighting.
#[test]
fn b3_s04_vip_is_blind_to_heroes() {
    let Some(gd) = test_game_data() else { return };
    let detections = |filtered: bool| {
        let (mut scene, mut rt) = runtime(&gd, "S04_Der_EC");
        rt.popup_auto_close = Some(1);
        rt.start(&scene);
        for t in 1..5 {
            game_tick(&mut scene, &mut rt, t);
        }
        let vip = entity_named(&rt, "PrinceJohn");
        // The VIPs start deactivated and AI-locked; StartUp's ProcessMessage brings each one in
        // with `Activate` (#114), `UnBlip` (#99), `UnlockAI` (#135).
        let vh = crate::script::world::handle(crate::script::world::tag::ACTOR, vip) as i32;
        for native in [114, 99, 135] {
            rt.host.call_native_for_test(native, &[vh]);
        }
        let vs = rt.host.world.entities[vip].sprite.unwrap();
        let i = scene.ai.npc_of(vs).expect("Prince John has AI");
        // The opening scene keeps re-locking the VIPs: hold his AI free for the comparison.
        let free = |scene: &mut Scene, rt: &mut ScriptRuntime| {
            let e = &mut rt.host.world.entities[vip];
            (e.ai_locked, e.scripted, e.anim) = (false, false, None);
            scene.ai.set_locked(vs, false);
        };
        free(&mut scene, &mut rt);
        let t = 5;
        let h = scene.heroes()[0];
        let layer = scene.sprites[vs].motion.as_deref().map_or(0, |m| m.layer);
        // 45 px straight ahead of him, wherever he faces now.
        let in_front = |scene: &mut Scene| {
            let f = scene.ai.view(scene, i).forward();
            let me = scene.feet_of(vs);
            let at = (me.0 + f.0 * 45.0, me.1 + f.1 * 45.0 / crate::ai::perception::Y_STRETCH);
            teleport(scene, h, at, layer);
        };
        let mut seen = 0;
        for t in t..t + 25 * 4 {
            free(&mut scene, &mut rt);
            in_front(&mut scene);
            if filtered {
                rt.step_scene(&mut scene, t);
            } else {
                scene.step(t);
            }
            seen += scene.ai.events.iter().filter(|e| matches!(e, crate::ai::AiEvent::Detected { npc, .. } if *npc == i)).count();
            rt.tick(&mut scene);
            rt.apply(&mut scene);
            let _ = rt.host.dialog_boxes.drain(..);
            if rt.popup().is_some() {
                rt.close_popup();
            }
        }
        assert!(rt.errors.is_empty(), "{:?}", rt.errors);
        seen
    };
    assert!(detections(false) > 0, "control: without the filter Prince John sees the hero");
    assert_eq!(detections(true), 0, "Prince John's FilterAIEvent drops EVENT-VIEW");
}

/// Review B3: H05's `J_Arbalet01b` passes only `EVENT-GET-ARROW` (code 31): an arrow hitting him
/// sends message 17 to StartUp, which starts the "FuiteGuy" escape scene (`SetNPCCustomValue(53,
/// 1, 1)`, camera to location 11).
#[test]
fn b3_h05_crossbowman_arrow_starts_escape_scene() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H05_Lin_EC");
    rt.popup_auto_close = Some(1);
    rt.start(&scene);
    for t in 1..5 {
        game_tick(&mut scene, &mut rt, t);
    }
    assert_eq!(rt.host.world.entities[53].custom.get(&1), None);
    let xbow = entity_named(&rt, "J_Arbalet01b");
    let xs = rt.host.world.entities[xbow].sprite.unwrap();
    let hero = scene.heroes()[0];
    scene.actions.stimuli.arrow_hits.push(crate::actions::ArrowHit { victim: xs, shooter: hero, from: (0.0, 0.0), layer: 0 });
    for t in 5..30 {
        game_tick(&mut scene, &mut rt, t);
    }
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert_eq!(rt.host.world.entities[53].custom.get(&1), Some(&1), "message 17 ran the FuiteGuy branch");
}

/// Review B4: `SetAIState(soldier, 7)` (`0x575c80` → `vfunc +0x10(1, 0xe)`) puts the soldier in
/// `(DEFAULT, SCRIPT-DRIVEN)`: `GetAIState` reads 1 and he stops walking his route until
/// `SetAIState(soldier, 1)` sends him back to duty.
#[test]
fn b4_set_ai_state_is_respected() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "S04_Der_EC");
    rt.popup_auto_close = Some(1);
    rt.start(&scene);
    for t in 1..60 {
        game_tick(&mut scene, &mut rt, t);
    }
    // A free soldier walking a route.
    let (e, s) = rt
        .host
        .world
        .entities
        .iter()
        .enumerate()
        .filter(|(_, en)| en.kind == EntityKind::Soldier && en.present() && !en.ai_locked && !en.scripted && en.moving.is_none())
        .filter_map(|(ei, en)| Some((ei, en.sprite?)))
        .find(|&(_, s)| scene.ai.npc_of(s).is_some_and(|i| scene.ai.npcs[i].path.is_some()) && scene.sprites[s].motion.as_deref().is_some_and(|m| m.is_moving()))
        .expect("a patrolling soldier");
    let handle = super::world::handle(super::world::tag::ACTOR, e);
    assert_eq!(rt.host.call_native_for_test(125, &[handle as i32, 7]), 1);
    assert_eq!(rt.host.call_native_for_test(125, &[handle as i32, 4]), 0, "4 (menacing) is a script error");
    let mut t = 60;
    for _ in 0..3 {
        game_tick(&mut scene, &mut rt, t);
        t += 1;
    }
    let i = scene.ai.npc_of(s).unwrap();
    assert_eq!(scene.ai.npcs[i].sub, crate::ai::sub::SCRIPT_DRIVEN);
    assert_eq!(rt.host.world.entities[e].ai_state, 1, "GetAIState after SetAIState 7");
    let p0 = scene.feet_of(s);
    for _ in 0..50 {
        game_tick(&mut scene, &mut rt, t);
        t += 1;
    }
    assert_eq!(scene.ai.npcs[i].sub, crate::ai::sub::SCRIPT_DRIVEN, "still waiting for the script");
    let p1 = scene.feet_of(s);
    assert!(crate::ai::dist(p0, p1) < 2.0, "the soldier walked on: {p0:?} -> {p1:?}");
    assert_eq!(rt.host.call_native_for_test(125, &[handle as i32, 1]), 1);
    for _ in 0..3 {
        game_tick(&mut scene, &mut rt, t);
        t += 1;
    }
    assert_ne!(scene.ai.npcs[i].sub, crate::ai::sub::SCRIPT_DRIVEN, "SetAIState 1 sends him back to duty");
}

/// Review B6: completing an objective twice reports it once.
#[test]
fn b6_objective_done_only_on_transition() {
    let Some(gd) = test_game_data() else { return };
    let (_, mut rt) = runtime(&gd, "H02_Not_EC");
    rt.host.call_native_for_test(26, &[7, 1]);
    rt.host.call_native_for_test(27, &[7]);
    rt.host.call_native_for_test(27, &[7]);
    let done = rt.take_ui_events().into_iter().filter(|e| matches!(e, UiEvent::ObjectiveDone { text: 7 })).count();
    assert_eq!(done, 1);
}

/// Review B7: a script defeat runs `StartUp.Finalize(1)` once.
#[test]
fn b7_defeat_runs_finalize() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "Emb01_FoA_EC");
    rt.popup_auto_close = Some(1);
    rt.start(&scene);
    game_tick(&mut scene, &mut rt, 1);
    assert!(!rt.finalized());
    rt.host.mission_end_state = 0;
    rt.finalize(1);
    assert!(rt.finalized());
    assert_eq!(rt.host.mission_end_state, 1, "Emb01 Finalize = SetMissionEndState(1)");
    rt.host.mission_end_state = 5;
    rt.finalize(1);
    assert_eq!(rt.host.mission_end_state, 5, "Finalize runs once");
}

/// Review B5: scripted RAIL waypoints. Every `<path>__<wp>___<id>` class the runtime binds is a
/// `Program::Script` point (so `Ai::at_waypoint` reports it), and an NPC standing on a scripted
/// wp 0 when it is given that path reports `ReachPoint` for wp 0 (it "arrives" where it stands:
/// `head_to_waypoint` → `go`, arrival → `at_waypoint`).
#[test]
fn b5_reach_point_fires_on_first_waypoint() {
    let Some(gd) = test_game_data() else { return };
    let mut checked_wp0 = false;
    for name in missions(&gd) {
        let (mut scene, rt) = runtime(&gd, &name);
        for &(path, wp) in rt.waypoints.keys() {
            let p = scene.ai.rails.get(path).and_then(|r| r.get(wp));
            assert!(
                p.is_some_and(|p| matches!(p.program, crate::ai::rail::Program::Script(_))),
                "{name}: scripted waypoint {path}/{wp} is not a Script rail point"
            );
        }
        if checked_wp0 {
            continue;
        }
        let Some(path) = rt.waypoints.keys().filter(|k| k.1 == 0).map(|k| k.0).min() else { continue };
        // Any free soldier will do: put it on wp 0 and give it the path.
        let Some(s) = (0..scene.sprites.len()).find(|&s| {
            scene.ai.npc_of(s).is_some_and(|i| scene.ai.npcs[i].role == crate::ai::Role::Guard && scene.ai.npcs[i].main == 1)
                && scene.sprites[s].motion.is_some()
                && !scene.sprites[s].hidden
        }) else {
            continue;
        };
        let at = scene.ai.rails[path][0].pos;
        let layer = scene.sprites[s].motion.as_deref().unwrap().layer;
        teleport(&mut scene, s, at, layer);
        let mut ai = std::mem::take(&mut scene.ai);
        ai.set_locked(s, false);
        ai.set_patrol_path(&scene, s, path);
        scene.ai = ai;
        let mut reached = false;
        for t in 1..50 {
            scene.step(t);
            reached |= scene.ai.events.iter().any(|e| matches!(*e, crate::ai::AiEvent::ReachPoint { sprite, path: p, wp: 0 } if sprite == s && p == path));
            if reached {
                break;
            }
        }
        assert!(reached, "{name}: an NPC put on scripted wp 0 of path {path} never reports it");
        checked_wp0 = true;
    }
    assert!(checked_wp0, "no mission with a scripted wp 0 and a free soldier");
}

/// Playtest (Silver Arrow, `H07_Not_MK`): "I shoot and the soldiers start looking for Robin, and the
/// objective doesn't advance until soldiers with shields touch me and I lose". The whole mission
/// with player-level orders only, through the session loop (`step_scene` + `tick`):
/// 1. one bow shot at `Target_concours_01` (msg 3: phase 2, then the Sheriff's walk, msg 5: phase 3);
/// 2. the duel: sword orders at the Sheriff (and whoever engages Robin) until he flees (msg 6: phase 5);
/// 3. Robin runs to Marian's balcony (`DIalogMarianne`, area 53, msg 22). It is only reachable
///    through building 56 (door 93 from the battlement, door 94 onto the balcony), whose inner sides
///    lie off the walk mesh (`NavMesh::add_interior`);
/// 4. Robin and Marian run out of town (`Zone_de_sortie_sud`, msgs 28/30) → victory.
#[test]
fn h07_silver_arrow_won_with_player_orders() {
    use crate::actions::Order;
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H07_Not_MK");
    rt.popup_auto_close = Some(5);
    let startup_ci = rt.vm.startup_index().expect("StartUp class");
    let phase = |rt: &ScriptRuntime| rt.vm.instances[startup_ci].h_vars[2];
    let robin_ent = rt.host.world.pcs[0];
    let robin = rt.host.world.entities[robin_ent].sprite.expect("Robin sprite");
    let sheriff = rt.host.world.entities[140].sprite.expect("Sheriff sprite");
    let marian_ent = 136usize;
    let mut t = 0u64;
    let mut log: Vec<String> = Vec::new();
    let step = |scene: &mut Scene, rt: &mut ScriptRuntime, t: &mut u64| {
        *t += 1;
        super::runtime::step_scene(scene, Some(rt), *t);
        rt.tick(scene);
        rt.host.dialog_boxes.clear();
    };
    // The player answers whoever is fighting `h`: sword at the nearest standing enemy that
    // targets him, when he is not already busy.
    let defend = |scene: &mut Scene, h: usize, prefer: Option<usize>| {
        if scene.hero_down(h) || scene.actions.heroes.get(&h).is_some_and(|x| x.busy()) {
            return;
        }
        let me = scene.feet_of(h);
        let foe = prefer
            .filter(|&v| scene.npc_state(v) == Some(crate::actions::NpcState::Active))
            .or_else(|| {
                scene
                    .ai
                    .npcs
                    .iter()
                    .filter(|n| n.target == Some(h) && scene.npc_state(n.sprite) == Some(crate::actions::NpcState::Active))
                    .map(|n| n.sprite)
                    .min_by_key(|&v| {
                        let p = scene.feet_of(v);
                        (me.0 - p.0).hypot(me.1 - p.1) as i32
                    })
            });
        if let Some(v) = foe {
            let _ = scene.order_action(h, Order::Sword, v);
        }
    };
    let zone = |rt: &ScriptRuntime, prefix: &str| {
        let l = rt.host.world.locations.iter().find(|l| l.name().is_some_and(|n| n.starts_with(prefix))).expect(prefix).clone();
        let super::world::LocationKind::Sector { poly, .. } = &l.kind else { panic!("{prefix}: not a sector") };
        let n = poly.len() as f32;
        let c = poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 as f32 / n, a.1 + p.1 as f32 / n));
        if l.contains(c) {
            return (c, l.layer);
        }
        let p = poly
            .iter()
            .flat_map(|p| (1..10).map(move |k| (c.0 + (p.0 as f32 - c.0) * k as f32 / 10.0, c.1 + (p.1 as f32 - c.1) * k as f32 / 10.0)))
            .find(|&q| l.contains(q))
            .expect(prefix);
        (p, l.layer)
    };

    // 1. The contest: one shot at the first target.
    while t < 800 && !(phase(&rt) == 1 && !rt.host.user_locked) {
        step(&mut scene, &mut rt, &mut t);
    }
    assert_eq!(phase(&rt), 1);
    let target = scene.world.targets.targets.iter()
        .find(|x| x.script.as_deref().is_some_and(|n| n.starts_with("Target_concours_01")))
        .and_then(|x| x.sprite)
        .expect("Target_concours_01");
    scene.order_shoot_target(robin, target).expect("shoot the contest target");
    let t0 = t;
    while t < t0 + 1500 && phase(&rt) < 3 {
        step(&mut scene, &mut rt, &mut t);
        // Game.exe has no bowstring noise: guards by the butts must not come looking for Robin.
        assert!(
            phase(&rt) >= 2 || !scene.actions.stimuli.noises.iter().any(|n| n.source == robin),
            "the contest shot makes a noise at {t}"
        );
    }
    assert_eq!(phase(&rt), 3, "contest won, the duel starts");

    // 2. The duel: Robin fights the Sheriff (and whoever else engages him) until he flees.
    let t1 = t;
    while t < t1 + 4000 && phase(&rt) == 3 && !scene.hero_down(robin) {
        if t % 5 == 0 {
            defend(&mut scene, robin, Some(sheriff));
        }
        step(&mut scene, &mut rt, &mut t);
    }
    log.push(format!("duel over at {t}: phase {} robin hp {}", phase(&rt), scene.actions.heroes[&robin].health));
    assert_eq!(phase(&rt), 5, "the Sheriff flees (msg 6): {log:?}");

    // 3. Marian: walk into `DIalogMarianne` (msg 22 activates and recruits her).
    let (mz, mz_layer) = zone(&rt, "DIalogMarianne");
    let (ma, mp) = scene.nav.as_ref().unwrap().resolve(mz, Some(mz_layer), 32).expect("Marian zone on the walk mesh");
    let t2 = t;
    while t < t2 + 6000 && !rt.host.world.entities[marian_ent].present() {
        if t % 25 == 0 && !scene.hero_down(robin) {
            // The player runs for the balcony rather than fight the unlocked guards.
            let moving = scene.sprites[robin].motion.as_deref().is_some_and(|m| m.is_moving());
            if !moving && !scene.actions.heroes[&robin].busy() {
                scene.order_move_into(&[robin], ma, mp, true);
            }
        }
        step(&mut scene, &mut rt, &mut t);
    }
    log.push(format!("marian at {t}: present {} robin hp {} at {:?}", rt.host.world.entities[marian_ent].present(), scene.actions.heroes[&robin].health, scene.feet_of(robin)));
    assert!(rt.host.world.entities[marian_ent].present(), "Marian joins: {log:?}");
    let marian = rt.host.world.entities[marian_ent].sprite.expect("Marian sprite");

    // 4. Out of town: both heroes run (no fighting) into the nearest exit, `Zone_de_sortie_sud`.
    let (exit, _) = zone(&rt, "Zone_de_sortie_sud");
    let t3 = t;
    while t < t3 + 12000 && rt.outcome().is_none() {
        if t % 25 == 0 && !rt.host.user_locked {
            for h in [robin, marian] {
                if scene.hero_down(h) {
                    continue;
                }
                let moving = scene.sprites[h].motion.as_deref().is_some_and(|m| m.is_moving());
                if !moving && !scene.actions.heroes[&h].busy() {
                    scene.order_move(&[h], exit, true);
                }
            }
        }
        step(&mut scene, &mut rt, &mut t);
    }
    log.push(format!("end at {t}: outcome {:?} robin {:?} marian {:?}", rt.outcome(), scene.feet_of(robin), scene.feet_of(marian)));
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
    assert_eq!(rt.outcome(), Some(super::host::Outcome::Victory), "{log:?}");
}

/// Round 40 review H2: with the script runtime running, a hero who walks into a building interior
/// stays hidden until it comes out (`ScriptRuntime::apply` used to reset `Sprite::hidden` every tick).
#[test]
fn building_interior_stays_hidden_under_the_script_runtime() {
    let Some(gd) = test_game_data() else { return };
    for mission in ["H02_Not_EC", "H03_Der_MK"] {
        let (mut scene, mut rt) = runtime(&gd, mission);
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
        // The scripts lock doors on their first tick (H03).
        run_ticks(&mut scene, &mut rt, 1..2);
        let robin = *scene.heroes().iter().find(|&&h| scene.sprites[h].label.starts_with("RobinHood")).unwrap();
        // The building door closest to Robin that he can reach.
        let nav = scene.nav.as_ref().unwrap();
        let m = scene.sprites[robin].motion.as_deref().unwrap();
        let (fa, from) = (m.area.unwrap(), m.pos);
        let mut doors: Vec<usize> = (0..nav.links.len())
            .filter(|&li| nav.links[li].kind == crate::nav::LinkKind::BuildingDoor && nav.is_door_open_for_pc(li))
            .collect();
        let d = |li: usize| (nav.links[li].a.pos.0 - from.0).hypot(nav.links[li].a.pos.1 - from.1);
        doors.sort_by(|&x, &y| d(x).total_cmp(&d(y)));
        let li = *doors
            .iter()
            .find(|&&li| nav.find_path_caps(fa, from, nav.links[li].b.area, nav.links[li].b.pos, crate::nav::Caps::NPC).is_some())
            .expect("a reachable building door");
        let inside = nav.links[li].b;
        // Keep guards out of the way while Robin walks across Derby's stairs to the door.
        scene.ai.enabled = false;
        assert_eq!(scene.order_move_into(&[robin], inside.area, inside.pos, true), 1, "{mission}");
        let (mut inside_ticks, mut visible) = (0, 0);
        for t in 2..3000u64 {
            crate::script::runtime::step_scene(&mut scene, Some(&mut rt), t);
            rt.tick(&mut scene);
            rt.apply(&mut scene);
            let m = scene.sprites[robin].motion.as_deref().unwrap();
            if m.climb.inside {
                inside_ticks += 1;
                visible += usize::from(!scene.sprites[robin].hidden);
            }
            if inside_ticks > 50 {
                break;
            }
        }
        assert!(inside_ticks > 50, "{mission}: Robin never got inside building door {li}");
        assert_eq!(visible, 0, "{mission}: Robin drawn inside a building on {visible} of {inside_ticks} ticks");
        // `IsActorInBuilding` (#98) reads the building of the area Robin walked into (`0x577cf0`).
        let want = scene.nav.as_ref().unwrap().areas[inside.area].building;
        assert!(want.is_some());
        let e = rt.host.world.entities.iter().find(|e| e.sprite == Some(robin)).unwrap();
        assert_eq!(e.area_building, want, "{mission}: IsActorInBuilding");
        // Review R44: he is still one of the player's heroes (portrait, selection, end tally)...
        assert!(scene.heroes().contains(&robin) && scene.hero_in_play(robin), "{mission}: Robin lost in the house");
        // ... but does not act through the wall: the bow is refused (`FUN_004df070`, area bit 13), and
        // a sword order on an enemy standing right at the wall first takes him out of the house.
        let v = (0..scene.sprites.len())
            .find(|&v| scene.is_hostile_npc(v) && !scene.sprites[v].hidden && scene.can_order(robin, crate::actions::Order::Sword, v).is_ok())
            .expect("an enemy");
        assert_eq!(scene.can_order(robin, crate::actions::Order::Shoot, v), Err("inside a building"));
        let out = scene.nav.as_ref().unwrap().links[li].a;
        let out_layer = scene.nav.as_ref().unwrap().areas[out.area].layer;
        // (At the door when the wall is too far from any walk area to stand there.)
        let wall = (inside.pos.0 + 8.0, inside.pos.1);
        let at = if scene.nav.as_ref().unwrap().resolve(wall, Some(out_layer), 32).is_some() { wall } else { out.pos };
        let m = scene.sprites[v].motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer) = (at, Some(out.area), out_layer);
        (m.path, m.next) = (Vec::new(), 0);
        scene.ai.enabled = false;
        scene.order_action(robin, crate::actions::Order::Sword, v).unwrap();
        let hp = scene.actions.npcs[&v].health;
        let mut came_out = false;
        for t in 3000..3400u64 {
            scene.step(t);
            if !scene.sprites[robin].motion.as_deref().unwrap().climb.inside {
                came_out = true;
                break;
            }
            let anim = scene.sprites[robin].anim;
            assert!(!(59..=75).contains(&anim), "{mission}: sword blow {anim} from inside the house");
            assert_eq!(scene.actions.npcs[&v].health, hp, "{mission}: hit through the wall");
        }
        assert!(came_out, "{mission}: Robin walks out to fight");
    }
}

/// Review R44: a door locked while a hero is on his way to it stops him there, going in and coming out
/// (order 0x13 asks `0x51abe0` again at the crossing). He used to walk through the locked door.
#[test]
fn a_door_locked_on_the_way_stops_the_hero() {
    let Some(gd) = test_game_data() else { return };
    let mut scene = Scene::load(&gd, "H02_Not_EC").unwrap();
    scene.ai.enabled = false;
    let robin = *scene.heroes().iter().find(|&&h| scene.sprites[h].label.starts_with("RobinHood")).unwrap();
    let (fa, from) = { let m = scene.sprites[robin].motion.as_deref().unwrap(); (m.area.unwrap(), m.pos) };
    let nav = scene.nav.as_ref().unwrap();
    let d = |li: &usize| (nav.links[*li].a.pos.0 - from.0).hypot(nav.links[*li].a.pos.1 - from.1);
    // A house with a single door, so that there is no way round.
    let li = (0..nav.links.len())
        .filter(|&li| nav.links[li].kind == crate::nav::LinkKind::BuildingDoor && nav.is_door_open_for_pc(li))
        .filter(|&li| nav.areas[nav.links[li].b.area].links.len() == 1)
        .filter(|&li| nav.find_path_caps(fa, from, nav.links[li].b.area, nav.links[li].b.pos, crate::nav::Caps::NPC).is_some())
        .min_by(|x, y| d(x).total_cmp(&d(y)))
        .expect("a reachable single-door house");
    let (out, inside) = (nav.links[li].a, nav.links[li].b);
    let lock = |scene: &mut Scene, on: bool| scene.nav.as_mut().unwrap().links[li].door_flags[0] = on;
    let mut t = 0u64;
    let mut walk = |scene: &mut Scene| {
        for _ in 0..1500 {
            t += 1;
            scene.step(t);
        }
        let m = scene.sprites[robin].motion.as_deref().unwrap();
        assert!(!m.is_moving(), "still walking at {:?}", m.pos);
        m.climb.inside
    };
    assert_eq!(scene.order_move_into(&[robin], inside.area, inside.pos, true), 1);
    lock(&mut scene, true);
    assert!(!walk(&mut scene), "went in through the locked door");
    lock(&mut scene, false);
    assert_eq!(scene.order_move_into(&[robin], inside.area, inside.pos, true), 1);
    assert!(walk(&mut scene), "the open door lets him in");
    assert_eq!(scene.order_move_into(&[robin], out.area, out.pos, true), 1);
    lock(&mut scene, true);
    assert!(walk(&mut scene), "came out through the locked door");
    lock(&mut scene, false);
    assert_eq!(scene.order_move_into(&[robin], out.area, out.pos, true), 1);
    assert!(!walk(&mut scene), "the open door lets him out");
}

/// Playtest "an NPC to train melee combat": `sherwood.scb` `MakeRandomSwordTraining` (Hourglass,
/// flag57 off) picks an idle, unselected PC in `Entrainement_epee` (location 222) while the trainer
/// (actor 21) is in its sword stance (`GetAction == 54`), and records `RecordAction(pc, 5, trainer)`,
/// a 50-tick timer, `RecordAction(pc, 6)`, `CustomRecordReturnToDuty`. Element 0x32 engages the
/// trainer in the sword stance (`FUN_00472070` → `0x472d6e`) [bin]; the engine plays the bout as
/// strike / duck / trainer-strike animations ([`crate::script::host::Spar`]) and nobody is hurt.
#[test]
fn sherwood_trainer_spars_with_an_idle_pc_in_the_training_zone() {
    let Some(gd) = test_game_data() else { return };
    let team: Vec<String> = vec!["RobinHood".into(), "LittleJohn".into()];
    let mut scene = Scene::load_with_team(&gd, "Sherwood", Some(&team)).unwrap();
    let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
    rt.start(&scene);
    run_ticks(&mut scene, &mut rt, 1..3);
    let trainer = rt.host.world.entities[21].sprite.expect("trainer sprite");
    let zone = rt.host.world.locations[222].clone();
    let tp = scene.sprites[trainer].pos;
    let heroes = scene.campaign_heroes();
    for (k, &h) in heroes.iter().enumerate() {
        let p = (tp.0 as f32 + 30.0 + 10.0 * k as f32, tp.1 as f32 + 10.0);
        assert!(zone.contains(p));
        scene.order_move(&[h], p, true);
    }
    let (mut strikes, mut trainer_strikes, mut started) = (BTreeSet::new(), BTreeSet::new(), false);
    for t in 3..800 {
        rt.host.set_selected_mask(0);
        run_ticks(&mut scene, &mut rt, t..t + 1);
        started |= !rt.host.spars.is_empty();
        for &h in &heroes {
            if (59..=62).contains(&scene.sprites[h].anim) {
                strikes.insert(scene.sprites[h].anim);
            }
            assert_eq!(scene.actions.heroes[&h].health, 100, "sparring hurts nobody");
        }
        if (67..=75).contains(&scene.sprites[trainer].anim) {
            trainer_strikes.insert(scene.sprites[trainer].anim);
        }
    }
    assert!(started, "a bout starts");
    assert!(strikes.iter().any(|a| *a <= 60) && strikes.iter().any(|a| *a >= 61), "PC strikes and ducks: {strikes:?}");
    assert!(!trainer_strikes.is_empty(), "the trainer strikes back");
    assert!(rt.errors.is_empty(), "{:?}", rt.errors);
}
/// S02 (Leicester) "Officier_jaloux" (actor 109): his waypoints lock his AI (`LockAI` / `RecordLockAI`) for a
/// few seconds of gestures. Playtest: a hero next to him was never seen, and a punch left him
/// standing because the gestures went on over the knock-out.
#[test]
fn s02_scripted_officer_sees_and_falls() {
    let Some(gd) = test_game_data() else { return };
    let at = 1000u64; // in the middle of a locked gesture
    for punch in [false, true] {
        let (mut scene, mut rt) = runtime(&gd, "S02_Lei_MP");
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
        run_ticks(&mut scene, &mut rt, 1..at);
        let g = rt.host.world.entities[109].sprite.unwrap();
        assert!(rt.host.world.entities[109].ai_locked);
        let h = *scene.heroes().iter().find(|&&x| scene.can_order(x, crate::actions::Order::Punch, g).is_ok()).unwrap();
        let (gp, area, layer) = {
            let m = scene.sprites[g].motion.as_deref().unwrap();
            (m.pos, m.area, m.layer)
        };
        let m = scene.sprites[h].motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer) = ((gp.0 - 5.0, gp.1 + 20.0), area, layer);
        (m.path, m.next) = (Vec::new(), 0);
        if punch {
            scene.order_action(h, crate::actions::Order::Punch, g).unwrap();
            run_ticks(&mut scene, &mut rt, at..at + 60);
            assert!(scene.is_down(g), "knocked out");
            let lying = scene.sprites[g].anim;
            for t in at + 60..at + 260 {
                run_ticks(&mut scene, &mut rt, t..t + 1);
                assert_eq!(scene.sprites[g].anim, lying, "tick {t}: the body plays a script gesture");
            }
        } else {
            // One locked gesture lasts about 100 ticks; he reacts when it ends at the latest.
            run_ticks(&mut scene, &mut rt, at..at + 220);
            let n = scene.ai.npcs.iter().find(|n| n.sprite == g).unwrap();
            assert!(n.main >= crate::ai::main_state::ATTACKING && n.target.is_some(), "main {} target {:?}", n.main, n.target);
        }
    }
}

/// A guard or hero knocked out (not tied) who wakes up must clear `Entity::ko` so the script
/// runtime unlocks their AI again instead of leaving them permanently blind and frozen.
#[test]
fn woken_npc_and_hero_clear_script_ko_and_resume_ai() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H01_Lin_VL");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    rt.apply(&mut scene);
    run_ticks(&mut scene, &mut rt, 1..40);

    // Pick a free enemy guard and knock him out.
    let (gei, gs) = rt
        .host
        .world
        .entities
        .iter()
        .enumerate()
        .find_map(|(ei, e)| {
            let s = e.sprite?;
            (e.kind == EntityKind::Soldier
                && !e.ally
                && e.present()
                && !e.ai_locked
                && !e.scripted
                && scene.ai.npc_of(s).is_some_and(|k| !scene.ai.npcs[k].locked))
            .then_some((ei, s))
        })
        .expect("free enemy guard");
    scene.on_npc_hit(gs, None, crate::actions::Hit { health: 0, ko: 300 });
    run_ticks(&mut scene, &mut rt, 40..45);
    assert!(rt.host.world.entities[gei].ko, "entity marked KO while unconscious");
    // Fast-forward his KO meter just below the wake-up threshold so he gets up naturally.
    if let Some(n) = scene.actions.npcs.get_mut(&gs) {
        n.ko_meter = 1;
        n.ko_countdown = 1;
    }
    run_ticks(&mut scene, &mut rt, 45..95);
    assert_eq!(scene.npc_state(gs), Some(crate::actions::NpcState::Active), "guard woke up in actions");
    assert!(!rt.host.world.entities[gei].ko, "script entity ko cleared after waking up");
    let k = scene.ai.npc_of(gs).unwrap();
    assert!(!scene.ai.npcs[k].locked, "woken guard AI unlocked again");

    // Same for a hero recovering from KO.
    let (hei, hs) = rt
        .host
        .world
        .entities
        .iter()
        .enumerate()
        .find_map(|(ei, e)| {
            let s = e.sprite?;
            (e.kind.is_pc() && e.present() && scene.actions.heroes.contains_key(&s)).then_some((ei, s))
        })
        .expect("present hero");
    scene.on_hero_hit(hs, None, crate::actions::Hit { health: 0, ko: 300 });
    run_ticks(&mut scene, &mut rt, 95..100);
    assert!(rt.host.world.entities[hei].ko, "hero marked KO while unconscious");
    if let Some(h) = scene.actions.heroes.get_mut(&hs) {
        h.ko_meter = 1;
        h.ko_countdown = 1;
    }
    run_ticks(&mut scene, &mut rt, 100..150);
    assert!(!scene.hero_down(hs), "hero woke up in actions");
    assert!(!rt.host.world.entities[hei].ko, "script hero ko cleared after waking up");
}

/// Script-held guards (`ScriptWatch::React` like Tac04's digging soldiers, and `ScriptWatch::Queue`
/// like S02's gesturing officer) must react when struck from behind rather than ignoring the blow.
#[test]
fn script_held_guards_react_when_struck_from_behind() {
    let Some(gd) = test_game_data() else { return };
    // 1) Tac04 digging soldier (SetAIState 7 + PlayAnimLoop 159 -> ScriptWatch::React).
    {
        let (mut scene, mut rt) = runtime(&gd, "Tac04_FoA_EC");
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
        run_ticks(&mut scene, &mut rt, 1..900);
        let ei = 49usize;
        let g = rt.host.world.entities[ei].sprite.unwrap();
        assert!(rt.host.world.entities[ei].scripted && !rt.host.world.entities[ei].ai_locked);
        let h = scene.heroes()[0];
        let (gp, dir, area, layer) = {
            let m = scene.sprites[g].motion.as_deref().unwrap();
            (m.pos, m.dir, m.area, m.layer)
        };
        // Place hero behind the guard (out of sight cone).
        let back = crate::actions::items::dir_offset((dir + 8) & 15, 35.0);
        let m = scene.sprites[h].motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer) = ((gp.0 + back.0, gp.1 + back.1), area, layer);
        (m.path, m.next) = (Vec::new(), 0);
        scene.on_npc_hit(g, Some(h), crate::actions::Hit { health: 5, ko: 0 });
        run_ticks(&mut scene, &mut rt, 900..940);
        assert!(!rt.host.world.entities[ei].scripted, "digging guard left his scripted loop");
        let n = scene.ai.npcs.iter().find(|n| n.sprite == g).unwrap();
        assert!(n.main >= crate::ai::main_state::ATTACKING && n.target == Some(h), "main={} target={:?}", n.main, n.target);
    }
    // 2) S02 Officier_jaloux (LockAI(1) -> ScriptWatch::Queue): hit from behind queues his attacker.
    {
        let (mut scene, mut rt) = runtime(&gd, "S02_Lei_MP");
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
        run_ticks(&mut scene, &mut rt, 1..1000);
        let ei = 109usize;
        let g = rt.host.world.entities[ei].sprite.unwrap();
        assert!(rt.host.world.entities[ei].ai_locked && rt.host.world.entities[ei].ai_lock_queues);
        let h = scene.heroes()[0];
        let (gp, dir, area, layer) = {
            let m = scene.sprites[g].motion.as_deref().unwrap();
            (m.pos, m.dir, m.area, m.layer)
        };
        let back = crate::actions::items::dir_offset((dir + 8) & 15, 35.0);
        let m = scene.sprites[h].motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer) = ((gp.0 + back.0, gp.1 + back.1), area, layer);
        (m.path, m.next) = (Vec::new(), 0);
        scene.on_npc_hit(g, Some(h), crate::actions::Hit { health: 5, ko: 0 });
        run_ticks(&mut scene, &mut rt, 1000..1220);
        let n = scene.ai.npcs.iter().find(|n| n.sprite == g).unwrap();
        assert!(n.main >= crate::ai::main_state::ATTACKING && n.target == Some(h), "main={} target={:?}", n.main, n.target);
    }
}

/// Script-held `ScriptWatch::React` guards (Tac04's digging soldiers under `SetAIState(7)` +
/// `PlayAnimLoop`) react to noises (whistle, purse, footsteps) and spotted bodies, while ignoring
/// noise type 0 (`PROJECTILE_IMPACT`); `ScriptWatch::Queue` guards (S02's `Officier_jaloux` under
/// `LockAI(1)`) queue noises and bodies across unlock (including across mission save/load).
#[test]
fn script_held_guards_react_to_noises_and_bodies() {
    let Some(gd) = test_game_data() else { return };
    // 1) Tac04 digging soldier (e=49, SetAIState(7) + PlayAnimLoop -> ScriptWatch::React):
    //    ignores noise type 0 (projectile impact), breaks out on a whistle.
    {
        let (mut scene, mut rt) = runtime(&gd, "Tac04_FoA_EC");
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
        run_ticks(&mut scene, &mut rt, 1..900);
        let ei = 49usize;
        let g = rt.host.world.entities[ei].sprite.unwrap();
        assert!(rt.host.world.entities[ei].scripted && !rt.host.world.entities[ei].ai_locked);
        let gp = scene.feet_of(g);
        let gz = scene.ai.point3(&scene, g)[2];
        // Noise type 0 (projectile impact): Game.exe `FUN_00433830` ignores it -> stays digging.
        scene.actions.stimuli.noises.push(crate::actions::Noise {
            pos: (gp.0 + 40.0, gp.1),
            z: gz,
            radius: 300.0,
            source: usize::MAX,
            game_type: crate::actions::noise_type::PROJECTILE_IMPACT,
        });
        run_ticks(&mut scene, &mut rt, 900..910);
        assert!(rt.host.world.entities[ei].scripted, "noise type 0 must not break digging loop");
        // Whistle within range: breaks out of digging loop and enters whistle reaction.
        let h = scene.heroes()[0];
        scene.actions.stimuli.heard.push(crate::actions::Heard {
            kind: crate::actions::HeardKind::Whistle,
            pos: (gp.0 + 60.0, gp.1),
            z: gz,
            radius: 400.0,
            source: h,
            to: None,
        });
        run_ticks(&mut scene, &mut rt, 910..930);
        assert!(!rt.host.world.entities[ei].scripted, "digging guard left loop on whistle");
        let n = scene.ai.npcs.iter().find(|n| n.sprite == g).unwrap();
        assert!(
            matches!(
                n.sub,
                crate::ai::sub::HEARD_WHISTLING
                    | crate::ai::sub::WATCHING_WHISTLING
                    | crate::ai::sub::SEEKING_JUST_WATCHING
                    | crate::ai::sub::SEEKPOINT
            ),
            "unexpected substate after whistle: main={} sub={:#x}",
            n.main,
            n.sub
        );
    }
    // 2) Tac04 digging soldier (e=49): breaks out when a downed comrade lies in his sight cone.
    {
        let (mut scene, mut rt) = runtime(&gd, "Tac04_FoA_EC");
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
        run_ticks(&mut scene, &mut rt, 1..900);
        let ei = 49usize;
        let g = rt.host.world.entities[ei].sprite.unwrap();
        let other = rt.host.world.entities[53].sprite.unwrap();
        let (gp, dir, area, layer) = {
            let m = scene.sprites[g].motion.as_deref().unwrap();
            (m.pos, m.dir, m.area, m.layer)
        };
        let ahead = crate::actions::items::dir_offset(dir, 50.0);
        {
            let m = scene.sprites[other].motion.as_deref_mut().unwrap();
            (m.pos, m.area, m.layer, m.path, m.next) = ((gp.0 + ahead.0, gp.1 + ahead.1), area, layer, Vec::new(), 0);
            scene.sprites[other].pos = m.feet();
        }
        scene.on_npc_hit(other, None, crate::actions::Hit { health: 9999, ko: 0 });
        run_ticks(&mut scene, &mut rt, 900..940);
        assert!(!rt.host.world.entities[ei].scripted, "digging guard left loop on spotted body");
        let n = scene.ai.npcs.iter().find(|n| n.sprite == g).unwrap();
        assert!(
            n.main >= crate::ai::main_state::SEEKING,
            "digging guard should investigate spotted body: main={} sub={:#x}",
            n.main,
            n.sub
        );
    }
    // 3) S02 Officier_jaloux (e=109, LockAI(1) -> ScriptWatch::Queue): queues a whistle while locked,
    //    survives save/load, and reacts once unlocked.
    {
        let (mut scene, mut rt) = runtime(&gd, "S02_Lei_MP");
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
        run_ticks(&mut scene, &mut rt, 1..1000);
        let ei = 109usize;
        let g = rt.host.world.entities[ei].sprite.unwrap();
        assert!(rt.host.world.entities[ei].ai_locked && rt.host.world.entities[ei].ai_lock_queues);
        let gp = scene.feet_of(g);
        let gz = scene.ai.point3(&scene, g)[2];
        let h = scene.heroes()[0];
        scene.actions.stimuli.heard.push(crate::actions::Heard {
            kind: crate::actions::HeardKind::Whistle,
            pos: (gp.0 + 60.0, gp.1),
            z: gz,
            radius: 400.0,
            source: h,
            to: None,
        });
        run_ticks(&mut scene, &mut rt, 1000..1005);
        assert!(rt.host.world.entities[ei].ai_locked, "still locked while gesturing");
        // Round-trip save/load while the whistle is queued.
        let hdr = crate::save::SaveHeader {
            version: crate::save::SAVE_VERSION,
            mission_name: "S02_Lei_MP".into(),
            mission_title: "S02".into(),
            timestamp_secs: 0,
            sim_tick: 1005,
            in_campaign: false,
            difficulty: crate::ui::Difficulty::Medium,
        };
        let bytes = crate::save::encode_mission_save(&hdr, &crate::save::SessionState::default(), &scene, Some(&rt)).unwrap();
        let decoded = crate::save::decode_mission_save(&bytes).unwrap();
        let (mut scene2, mut rt2) = runtime(&gd, "S02_Lei_MP");
        let _ = decoded.restore(&mut scene2, Some(&mut rt2)).unwrap();
        // Run until Officier_jaloux unlocks (~tick 1180) and check he reacts to the queued whistle.
        let mut reacted = false;
        for t in 1005..1220 {
            run_ticks(&mut scene2, &mut rt2, t..t + 1);
            if !rt2.host.world.entities[ei].ai_locked {
                let n = scene2.ai.npcs.iter().find(|n| n.sprite == g).unwrap();
                if n.main >= crate::ai::main_state::WONDERING {
                    reacted = true;
                    break;
                }
            }
        }
        assert!(reacted, "queued whistle did not replay after unlock + save/load");
    }
}

/// H12_Not_MP: actor 156's waypoint sequence plays salute anims (141/142) on actors 154 and 155.
/// A dead or tied guard must not stand back up to play a script animation.
#[test]
fn dead_or_tied_guard_does_not_play_script_anim() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H12_Not_MP");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    rt.apply(&mut scene);
    run_ticks(&mut scene, &mut rt, 1..50);
    let g154 = rt.host.world.entities[154].sprite.unwrap();
    scene.on_npc_hit(g154, None, crate::actions::Hit { health: 9999, ko: 0 });
    run_ticks(&mut scene, &mut rt, 50..80);
    assert!(rt.host.world.entities[154].dead);
    let dead_anim = scene.sprites[g154].anim;
    // Run long enough for actor 156 to reach the waypoint and run the salute sequence on 154.
    for t in 80..2500 {
        run_ticks(&mut scene, &mut rt, t..t + 1);
        assert_eq!(scene.sprites[g154].anim, dead_anim, "tick {t}: dead guard played script anim {}", scene.sprites[g154].anim);
    }
}

/// A guard a comrade untied is free for the script too, not tied for ever.
#[test]
fn untied_guard_is_free_for_the_script() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "H12_Not_MP");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    rt.apply(&mut scene);
    run_ticks(&mut scene, &mut rt, 1..50);
    let g = rt.host.world.entities[154].sprite.unwrap();
    scene.on_npc_hit(g, None, crate::actions::Hit { health: 0, ko: 300 });
    run_ticks(&mut scene, &mut rt, 50..80);
    scene.actions.npcs.get_mut(&g).unwrap().tied = true;
    run_ticks(&mut scene, &mut rt, 80..82);
    assert!(rt.host.world.entities[154].tied);
    scene.actions.npcs.get_mut(&g).unwrap().tied = false;
    run_ticks(&mut scene, &mut rt, 82..84);
    assert!(!rt.host.world.entities[154].tied);
}

/// Playtest B4: the courtyard of the Leicester castle is a raised area (z 50). Measured from height 0,
/// the line from Robin to the guard beside him went through the courtyard's own ground, and the guard
/// stayed a grey shadow.
#[test]
fn guard_beside_robin_on_raised_ground_is_revealed() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "S02_Lei_MP");
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    rt.apply(&mut scene);
    let guard = scene.ai.npcs[22].sprite;
    let (gp, area, layer) = scene.sprites[guard].motion.as_deref().map(|m| (m.pos, m.area, m.layer)).unwrap();
    assert!(scene.is_blipped(guard), "unseen at the start");
    let robin = scene.heroes()[0];
    let m = scene.sprites[robin].motion.as_deref_mut().unwrap();
    (m.pos, m.area, m.layer) = ((gp.0 + 15.0, gp.1 + 26.0), area, layer);
    m.path.clear();
    m.next = 0;
    let (a, b) = (scene.ai.eye_point(&scene, robin), scene.ai.eye_point(&scene, guard));
    assert!(a[2] > 80.0 && b[2] > 80.0, "both stand on the raised courtyard: {a:?} {b:?}");
    let free = |a, b| crate::ai::perception::line_of_sight_if(&scene.ai.prisms, |_| true, &[], a, b);
    assert!(free(a, b));
    let z = scene.ai.point3(&scene, guard)[2];
    let low = |p: [f32; 3]| [p[0], p[1] - z, p[2] - z];
    assert!(!free(low(a), low(b)), "the old heights");
    run_ticks(&mut scene, &mut rt, 1..40);
    assert!(!scene.is_blipped(guard));
}

/// C2 (`S02_Lei_MP`, `SKRO[2]` `ParchmentWill_8000023c` at `(2988, 1179)`): starts hidden
/// (`flag = 0`), is NOT revealed by any timer or guard, and appears immediately when Wielfried the
/// beggar (`OILE[1]` at `(2814, 701)`) is paid (`Game.exe` `FUN_00471090` → `0x4ba7a0`).
#[test]
fn s02_will_parchment_revealed_by_beggar_wielfried() {
    let Some(gd) = test_game_data() else { return };
    let (mut scene, mut rt) = runtime(&gd, "S02_Lei_MP");
    rt.start(&scene);
    rt.apply(&mut scene);

    let scroll = &scene.world.scrolls.scrolls[2];
    assert_eq!(scroll.script.as_deref(), Some("ParchmentWill_8000023c"));
    assert_eq!(scroll.status, 0, "SKRO[2] starts hidden until Wielfried is paid");

    // Ticking the mission without paying Wielfried does not reveal SKRO[2].
    run_ticks(&mut scene, &mut rt, 1..120);
    assert_eq!(scene.world.scrolls.scrolls[2].status, 0, "no timer/guard reveals SKRO[2]");

    // Paying Wielfried (`beggars[0]`) immediately reveals SKRO[2] (`info[0] = [2]`).
    let robin = scene.heroes()[0];
    let wielfried = scene.world.beggars.beggars[0].sprite;
    assert_eq!(scene.world.beggars.beggars[0].info[0], vec![2]);
    let wpos = scene.feet_of(wielfried);
    let warea = scene.nav.as_ref().unwrap().locate(wpos, Some(0));
    place_hero(&mut scene, robin, (wpos.0 + 15.0, wpos.1), warea, 0);
    scene.actions.purse = 100;
    scene.beggar_paid(robin, wielfried);
    assert_eq!(scene.world.scrolls.scrolls[2].status, 1, "paying Wielfried reveals SKRO[2]");
    let skro2_sprite = scene.world.scrolls.scrolls[2].sprite.expect("scroll sprite");
    assert!(!scene.sprites[skro2_sprite].hidden);
}

/// C3 (`S02_Lei_MP` `Prison_800001ba::EnterZone` → `RecordPlayDialog(0)`): freeing Will Scarlet
/// queues all 8 lines (alternating Scarlet / Robin), each with its own `Game.exe` `0x6b0b6c`
/// speaker portrait (`PICC 0x103` Will Scarlet vs `PICC 0x102` Robin) and a playable spoken WAV.
#[test]
fn s02_scarlet_dialogue_has_all_eight_lines_portraits_and_wavs() {
    use crate::audio::{Audio, triggers::resolve_dialog_wav};
    use crate::text::TextSystem;

    let Some(gd) = test_game_data() else { return };
    let sys = TextSystem::load(&gd).unwrap();
    let mut audio = Audio::new_offline(&gd).unwrap();
    let (mut scene, mut rt) = runtime(&gd, "S02_Lei_MP");
    rt.popup_auto_close = Some(1);
    rt.start(&scene);
    rt.apply(&mut scene);
    run_ticks(&mut scene, &mut rt, 1..5);

    // Trigger Prison_800001ba::EnterZone by moving Robin (GetMainPC) into the prison polygon (layer 2).
    let robin = scene
        .heroes()
        .into_iter()
        .find(|&h| scene.sprites[h].label.starts_with("RobinHood"))
        .expect("RobinHood in S02");
    let prison_area = scene.nav.as_ref().unwrap().resolve((255.0, 1045.0), Some(2), 32).unwrap().0;
    place_hero(&mut scene, robin, (255.0, 1045.0), Some(prison_area), 2);
    run_ticks(&mut scene, &mut rt, 5..150);
    assert!(
        rt.host.dialog_boxes.contains(&0),
        "freeing Will Scarlet must queue RecordPlayDialog(0): {:?}",
        rt.host.dialog_boxes
    );

    let dlg = &sys.briefing("SB").unwrap().dialogs[0];
    assert_eq!(dlg.speakers, [3, 0, 3, 0, 3, 0, 3, 0]);
    for line in 0..8 {
        let (sp, text, pid) = sys.dialog_line("SB", 0, line).expect("dialog line");
        let is_robin = line % 2 == 1;
        assert_eq!(sp, if is_robin { "Robin" } else { "Scarlet" });
        assert_eq!(pid, if is_robin { 0x102 } else { 0x103 });
        assert!(sys.portrait(pid).is_some(), "line {line} portrait {pid:#x} must resolve");
        assert!(!text.trim().is_empty(), "line {line} text empty");

        let wav = resolve_dialog_wav(&sys, "S02_Lei_MP", 0, line).expect("dialog wav");
        let vid = audio.play_dialog_wav(&wav).unwrap().expect("dialog voice started");
        assert!(audio.is_voice_playing(vid), "line {line} ({wav}) must play");
        let _ = audio.render_frames(44_100); // 1 second in — every line is > 2.3s long
        assert!(audio.is_voice_playing(vid), "line {line} ({wav}) ended prematurely");
        audio.stop_voice(vid);
    }
}

#[test]
fn standalone_hq_limit_and_redundant_mission_calls() {
    use super::world::{handle, tag};
    let Some(gd) = test_game_data() else { return };
    let actor = |i| handle(tag::ACTOR, i) as i32;
    {
        let (_, mut rt) = runtime(&gd, "Sherwood");
        assert_eq!(rt.host.call_native_for_test(174, &[]), crate::campaign::MAX_TEAM as i32);
        assert_eq!(rt.host.diagnostic_count, 0);
        rt.host.hq.in_hq = true;
        rt.host.hq.hq_method = 2;
        assert_eq!(rt.host.call_native_for_test(174, &[]), 2);
    }
    for (mission, indices) in [("Tac03_FoC_MP", 0x73..=0x75), ("Tac21_FoB_EC", 0x52..=0x53)] {
        let (_, mut rt) = runtime(&gd, mission);
        rt.host.purse = 30;
        for i in indices {
            assert_eq!(rt.host.world.entities[i].kind, EntityKind::Target);
            for _ in 0..3 {
                rt.host.call_native_for_test(229, &[actor(i)]);
            }
        }
        assert_eq!(rt.host.diagnostic_count, 1);
        assert_eq!(rt.host.purse, 30);
        assert_eq!(rt.host.confiscated_purse, 0);
    }
    let (_, mut rt) = runtime(&gd, "Emb09_FoB_JMS");
    let (chief, sub) = (72, 76);
    let entities = &mut rt.host.world.entities;
    // Reproduce the state at the officer's ReachPoint callback.
    if !entities[chief].subordinates.contains(&sub) {
        entities[chief].subordinates.push(sub);
    }
    let before = entities[chief].subordinates.clone();
    for _ in 0..3 {
        rt.host.call_native_for_test(218, &[actor(chief), actor(sub)]);
    }
    assert_eq!(rt.host.world.entities[chief].subordinates, before);
    assert!(rt.host.squad_changes.is_empty());
    assert_eq!(rt.host.diagnostic_count, 1);
}

/// Round 56 (`0x575f00`, vfunc `+0x130`): GetAttitude is the side: 1 for enemy soldiers and for the civilians on
/// the sheriff's side, 0 for everybody else. The pit traps of the ambush missions ask for it.
#[test]
fn get_attitude_is_the_side() {
    let Some(gd) = test_game_data() else { return };
    let (scene, mut rt) = runtime(&gd, "Emb08_FoA_JMS");
    let collector = scene.actors.iter().find(|a| a.sheriff_civilian).expect("tax collector");
    assert_eq!(collector.class_code.as_deref(), Some("CVTC"));
    let mut ones = 0;
    for (ei, e) in rt.host.world.entities.clone().iter().enumerate() {
        let actor = e.kind.is_pc() || matches!(e.kind, EntityKind::Soldier | EntityKind::Civilian);
        if !actor {
            continue;
        }
        let side = rt.host.call_native_for_test(128, &[super::world::handle(super::world::tag::ACTOR, ei) as i32]);
        let want = e.kind == EntityKind::Soldier && !e.ally || e.sheriff_civilian;
        assert_eq!(side != 0, want, "{ei} {:?}", e.kind);
        ones += usize::from(e.sheriff_civilian && side == 1);
    }
    assert_eq!(ones, 1, "the tax collector");
}

/// Round 56: in every mission with civilians on the sheriff's side a hero shows himself to them while the
/// mission script runs. They notice him (unless the script holds them) and the script makes no mistakes.
#[test]
fn sheriffs_civilians_act_in_their_missions() {
    let Some(gd) = test_game_data() else { return };
    use crate::ai::sub;
    let (mut report, mut idle) = (Vec::new(), Vec::new());
    for name in missions(&gd) {
        let (mut scene, mut rt) = runtime(&gd, &name);
        let civs: Vec<usize> = (0..scene.ai.npcs.len()).filter(|&i| scene.is_sheriff_civilian(scene.ai.npcs[i].sprite)).collect();
        if civs.is_empty() {
            continue;
        }
        rt.popup_auto_close = Some(50);
        let mut tick = 0u64;
        let (mut noticed, mut told, mut fled, mut held) = (0, 0, 0, 0);
        for &c in &civs {
            let cs = scene.ai.npcs[c].sprite;
            let mut subs = BTreeSet::new();
            let mut free = false;
            for k in 0..900 {
                tick += 1;
                rt.step_scene(&mut scene, tick);
                rt.tick(&mut scene);
                let n = &scene.ai.npcs[c];
                free |= !n.locked && !scene.sprites[cs].hidden;
                subs.insert(n.sub);
                // Until he has noticed, a hero keeps turning up in front of him.
                if k % 20 == 0
                    && !n.locked
                    && n.main == crate::ai::main_state::DEFAULT
                    && let Some(h) = scene.heroes().into_iter().find(|&h| !scene.hero_down(h))
                    && let Some(layer) = scene.sprites[cs].motion.as_deref().map(|m| m.layer)
                {
                    let (p, f) = (scene.feet_of(cs), scene.ai.view(&scene, c).forward());
                    if let Some((area, pos)) = scene.nav.as_ref().unwrap().resolve((p.0 + f.0 * 50.0, p.1 + f.1 * 28.0), Some(layer), 48) {
                        scene.actions.invulnerable.insert(h);
                        scene.ai.set_invisible(h, false);
                        scene.set_blipped(cs, false);
                        // Out of the ambush posture of the forest missions.
                        scene.sprites[h].anim = crate::anim::ids::STAND;
                        let m = scene.sprites[h].motion.as_deref_mut().unwrap();
                        (m.pos, m.area, m.layer, m.anim) = (pos, Some(area), layer, crate::anim::ids::STAND);
                        m.path.clear();
                        m.next = 0;
                    }
                }
            }
            let saw = subs.contains(&sub::CIVILIAN_ENEMY_REACTIONTIME);
            let ran = [sub::RUN_TO_DOOR, sub::FLEEING_PANIC, sub::HIDING].iter().any(|s| subs.contains(s));
            noticed += usize::from(saw);
            told += usize::from(subs.contains(&sub::CIVILIAN_REPORT_END));
            fled += usize::from(ran);
            // Locked, inside, or still a grey silhouette, which sees nobody.
            let no_chance = !free || scene.is_blipped(cs);
            held += usize::from(no_chance);
            if !saw && !ran && !no_chance {
                idle.push(format!("{name} {c}"));
            }
        }
        assert!(rt.errors.is_empty(), "{name}: {:?}", &rt.errors[..rt.errors.len().min(5)]);
        report.push(format!("{name}: {} civilians, {held} held, {noticed} noticed, {told} told, {fled} fled", civs.len()));
    }
    assert_eq!(report.len(), 15, "{report:#?}");
    // Seen on this data: one man of H07, whose script keeps making the heroes invisible.
    assert!(idle.len() <= 2, "{idle:?}\n{report:#?}");
    eprintln!("{}\nidle: {idle:?}", report.join("\n"));
}

/// Round 56: the pits (`hole*` / `trou*` zones) take whoever GetAttitude puts on the sheriff's side, so the tax
/// collector of the robbery missions falls in, and the script has his money: the mission is won.
#[test]
fn tax_collector_falls_into_the_pit() {
    let Some(gd) = test_game_data() else { return };
    for name in ["Emb02_FoC_MK", "Emb07_FoB_JMS", "Emb08_FoA_JMS"] {
        let (mut scene, mut rt) = runtime(&gd, name);
        rt.popup_auto_close = Some(1);
        for t in 1..50 {
            game_tick(&mut scene, &mut rt, t);
        }
        let e = rt.host.world.entities.iter().position(|e| e.sheriff_civilian).expect("tax collector");
        let s = rt.host.world.entities[e].sprite.unwrap();
        assert!(rt.host.world.entities[e].money > 0, "{name}");
        let pit = rt
            .host
            .world
            .locations
            .iter()
            .find(|l| l.name().is_some_and(|n| n.starts_with("hole") || n.starts_with("trou")))
            .expect("a pit");
        let at = inside_point(pit);
        teleport(&mut scene, s, at, 0);
        for t in 50..1000 {
            game_tick(&mut scene, &mut rt, t);
        }
        assert!(rt.errors.is_empty(), "{name}: {:?}", rt.errors);
        assert_eq!(rt.host.world.entities[e].money, 0, "{name}: his money");
        assert_eq!(rt.outcome(), Some(super::host::Outcome::Victory), "{name}");
    }
}
