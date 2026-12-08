use rhviewer::scene::Scene;
use rhviewer::script::runtime::{ScriptRuntime, step_scene};
fn main() {
    let gd = rhviewer::gamedata::test_game_data().unwrap();
    for (mission, path) in [("H02_Not_EC", 16usize), ("S02_Lei_MP", 4usize), ("H05_Lin_EC", 0), ("S04_Der_EC", 0), ("H03_Der_MK", 0), ("Str01_Lin_EC", 0), ("H10_Yor_VL", 0)] {
        let mut scene = Scene::load(&gd, mission).unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
        rt.tick(&mut scene);
        let _ = path; let nis: Vec<usize> = (0..scene.ai.npcs.len()).collect();
        let (mut inside_ticks, mut visible_inside) = (0, 0);
        let mut sim = 0u64;
        for _ in 0..1500 {
            let target = rt.tick;
            while sim < target { sim += 1; step_scene(&mut scene, Some(&mut rt), sim);
                for &ni in &nis { let si = scene.ai.npcs[ni].sprite; let m = scene.sprites[si].motion.as_deref();
                    if m.is_some_and(|m| m.climb.inside && m.area.is_some_and(|a| scene.nav.as_ref().unwrap().areas[a].interior)) { inside_ticks += 1; if !scene.sprites[si].hidden { visible_inside += 1; } } } }
            rt.tick(&mut scene);
            for &ni in &nis { let si = scene.ai.npcs[ni].sprite; let m = scene.sprites[si].motion.as_deref();
                if m.is_some_and(|m| m.climb.inside && m.area.is_some_and(|a| scene.nav.as_ref().unwrap().areas[a].interior)) && !scene.sprites[si].hidden { visible_inside += 1; } }
        }
        println!("{mission}: npc ticks inside an interior {inside_ticks}; of which sprite visible {visible_inside}");
    }
}
