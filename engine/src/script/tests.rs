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
        // #218 AddAsSubordinate also takes civilians and #229 ConfiscateMoney targets (natives.json
        // types are narrower than what scripts pass); anything else means a wrong index space.
        mismatches += rt.host.kind_mismatches.iter().filter(|m| !matches!(m.0, 218 | 229)).count();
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
