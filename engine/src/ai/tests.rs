//! Tests on the shipped game data (skipped when `game/` is missing).

use super::*;
use crate::gamedata::test_game_data;

fn missions(gd: &crate::gamedata::GameData) -> Vec<String> {
    let dir = gd.find(&["DATA", "Levels"]).expect("Levels dir");
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter_map(|n| n.strip_suffix(".rhm").map(str::to_string))
        .collect();
    v.sort();
    v
}

/// Every patrolling NPC walks its RAIL path and stays on walk areas for 60 s (perception off).
#[test]
fn patrols_follow_rails_on_walk_areas() {
    let Some(gd) = test_game_data() else { return };
    let (mut total, mut along) = (0, 0);
    for m in missions(&gd) {
        let Ok(mut s) = Scene::load(&gd, &m) else { continue };
        if s.nav.is_none() {
            continue;
        }
        s.ai.perception = false;
        let patrol: Vec<usize> = (0..s.ai.npcs.len())
            .filter(|&i| s.ai.npcs[i].path.is_some_and(|p| s.ai.rails[p].len() >= 2))
            .collect();
        let start: Vec<Vec2> = patrol.iter().map(|&i| s.ai.pos(&s, i)).collect();
        let mut visited: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); patrol.len()];
        let mut off = vec![0u32; patrol.len()];
        for t in 1..=60 * 25 {
            s.step(t);
            for (k, &i) in patrol.iter().enumerate() {
                let n = &s.ai.npcs[i];
                if n.goal.is_none() && matches!(n.sub, sub::ONPOST | sub::ONPOST_LOOKING_SIDEWARDS | sub::ENROUTE) {
                    visited[k].insert(n.cursor.index);
                }
                let p = s.ai.pos(&s, i);
                let nav = s.nav.as_ref().unwrap();
                // Crossing a link (door, lift, stairs) leaves the areas on purpose.
                let m = s.sprites[n.sprite].motion.as_deref().unwrap();
                let on_link = m.is_moving() && m.next > 0 && m.path[m.next - 1].link.is_some();
                if !on_link && nav.areas_at(p).is_empty() && nav.resolve(p, None, 4).is_none() {
                    off[k] += 1;
                    if std::env::var_os("AI_DEBUG").is_some() {
                        eprintln!("{} {t} {p:?} next={:?}", s.mission_name, m.path.get(m.next));
                    }
                }
            }
        }
        for (k, &i) in patrol.iter().enumerate() {
            let n = &s.ai.npcs[i];
            let path = n.path.unwrap();
            let moved = super::dist(start[k], s.ai.pos(&s, i)) > 1.0 || visited[k].len() >= 2;
            let label = &s.sprites[n.sprite].label;
            assert!(off[k] < 5, "{m}: {label} left the walk areas for {} ticks", off[k]);
            // Posted guards (a `Post` command) may stop for good once they got there.
            assert!(moved || n.posted, "{m}: {label} on path {path} never moved ({:?})", n.sub);
            total += 1;
            if visited[k].len() >= 2 {
                along += 1;
            } else if std::env::var_os("AI_DEBUG").is_some() {
                eprintln!("{m}: {label} path {path} visited {:?} posted={} sub={:x} fails={} start={:?} now={:?} goal={:?} until={} prog={:?} rail={:?}", visited[k], n.posted, n.sub, n.fails, start[k], s.ai.pos(&s, i), n.goal, n.until, n.prog, s.ai.rails[path].iter().map(|p| (p.pos, &p.program)).collect::<Vec<_>>());
            }
        }
    }
    eprintln!("{along}/{total} patrol NPCs reached two or more waypoints");
    assert!(total > 500, "only {total} patrol NPCs checked");
    assert!(along * 100 >= total * 95, "only {along}/{total} patrol NPCs walked along their RAIL");
}

/// A hero standing in front of a guard in daylight is seen; behind a sight obstacle he is not.
#[test]
fn guard_sees_hero_in_front_not_behind_wall() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
    s.ai.perception = false;
    let g = (0..s.ai.npcs.len()).find(|&i| s.ai.npcs[i].role == Role::Guard).expect("a guard");
    let h = s.heroes()[0];
    // Put the hero 120 ground px in front of the guard.
    let v = s.ai.view(&s, g);
    let f = v.forward();
    let gp = s.ai.pos(&s, g);
    let front = (gp.0 + 120.0 * f.0, gp.1 + 120.0 * f.1 / Y_STRETCH);
    s.sprites[h].motion.as_deref_mut().unwrap().pos = front;
    s.sprites[h].motion.as_deref_mut().unwrap().area = None;
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let score = s.ai.visibility(&s, g, h);
    assert!(score > 0.5, "hero in front scored {score}");
    // A walking hero there fills the meter up to EVENT-VIEW within a few seconds.
    s.ai.perception = true;
    let (mut detected, mut t) = (false, 0);
    let m = s.sprites[h].motion.as_deref_mut().unwrap();
    m.path = vec![crate::nav::PathPoint { pos: front, area: 0, layer: 0, link: None }; 2];
    m.next = 0;
    while t < 25 * 20 && !detected {
        t += 1;
        let mv = s.sprites[h].motion.as_deref_mut().unwrap();
        (mv.pos, mv.next) = (front, 0);
        s.ai.npcs[g].locked = false;
        let mut ai = std::mem::take(&mut s.ai);
        ai.step(&mut s, t);
        detected = ai.events.iter().any(|e| matches!(e, AiEvent::Detected { npc, hero } if *npc == g && *hero == h));
        s.ai = ai;
    }
    assert!(detected, "walking hero in front not detected in {t} ticks");
    // A 100-px-tall wall between them blocks the view.
    s.ai.npcs[g].tracking = false;
    let v = s.ai.view(&s, g);
    let mid = (gp.0 + 60.0 * f.0, gp.1 + 60.0 * f.1);
    let (px, py) = (f.1, -f.0);
    let corner = |a: f32, b: f32| [mid.0 + a * px * 80.0 + b * f.0 * 5.0, mid.1 + (a * py * 80.0 + b * f.1 * 5.0) / Y_STRETCH, 0.0, 200.0];
    let o = crate::formats::level::SightObstacle {
        points: vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)],
        min: [0.0; 3],
        max: [0.0; 3],
        areas: vec![],
    };
    s.ai.prisms = vec![Prism::new(&o)];
    let _ = v;
    assert_eq!(s.ai.visibility(&s, g, h), 0.0, "hero behind the wall is seen");
}

/// Real WOAW obstacles block some lines between characters of the mission.
#[test]
fn real_obstacles_block_lines() {
    let Some(gd) = test_game_data() else { return };
    let s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
    assert!(!s.ai.prisms.is_empty());
    // The middle of each tall prism, seen from 100 px on either side at eye height, is blocked.
    let mut blocked = 0;
    for p in s.ai.prisms.iter().filter(|p| p.zmax > 60.0) {
        let (x0, y0, x1, y1) = p.bbox;
        let c = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        if !perception::point_in_poly(c, &p.ground) {
            continue;
        }
        let a = [c.0, c.1 - 200.0, 45.0];
        let b = [c.0, c.1 + 200.0, 30.0];
        if p.bottom.at(c.0, c.1) < 30.0 && p.blocks(a, b) {
            blocked += 1;
        }
    }
    assert!(blocked > 0);
}

#[test]
fn materials_parse() {
    let Some(gd) = test_game_data() else { return };
    let mut any = 0;
    for m in missions(&gd).iter().take(40) {
        let Ok(s) = Scene::load(&gd, m) else { continue };
        if let Some(c) = s.level.raw_chunk("TEXT") {
            let mut r = crate::formats::reader::Reader::new(&c.data);
            let ok = r.list(|r| {
                r.u8()?;
                crate::formats::level::read_poly(r)
            });
            assert!(ok.is_ok() && r.remaining() == 0, "{m}: TEXT layout");
            any += 1;
        }
    }
    assert!(any > 0);
}

