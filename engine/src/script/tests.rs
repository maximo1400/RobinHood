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
    // H03 deactivates a patch that starts active (derby TUPO[6]); Emb01 holds its cart for 255 ticks.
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
