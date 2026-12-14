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

/// Every patrolling NPC walks its RAIL path and stays on walk areas for 60 s (perception off). Men
/// with a chief walk with him instead of their own path (`FUN_00411a00`).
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
            .filter(|&i| !s.ai.npcs.iter().any(|c| c.squad.contains(&i)))
            .collect();
        let start: Vec<Vec2> = patrol.iter().map(|&i| s.ai.pos(&s, i)).collect();
        let mut visited: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); patrol.len()];
        let mut off = vec![0u32; patrol.len()];
        // First route to the rail (goal, length): set on the first tick.
        let mut first: Vec<Option<(Vec2, f32)>> = vec![None; patrol.len()];
        for t in 1..=60 * 25 {
            s.step(t);
            for (k, &i) in patrol.iter().enumerate() {
                let n = &s.ai.npcs[i];
                if t == 1
                    && let (Some(g), Some(m)) = (n.goal, s.sprites[n.sprite].motion.as_deref())
                    && m.is_moving()
                {
                    let rest = crate::nav::path_length(&m.path[m.next..]) + super::dist(m.pos, m.path[m.next].pos);
                    first[k] = Some((g, rest));
                }
                if n.goal.is_none() && matches!(n.sub, sub::ONPOST | sub::ONPOST_LOOKING_SIDEWARDS | sub::ENROUTE) {
                    visited[k].insert(n.cursor.index);
                }
                let p = s.ai.pos(&s, i);
                let nav = s.nav.as_ref().unwrap();
                // Crossing a link (door, lift, stairs) leaves the areas on purpose.
                let m = s.sprites[n.sprite].motion.as_deref().unwrap();
                let on_link = m.is_moving() && m.next > 0 && m.path[m.next - 1].link.is_some();
                // So does walking through a building interior (hidden, `NavMesh::add_interior`).
                let in_building = m.climb.inside && m.area.is_some_and(|a| nav.areas[a].interior);
                if !on_link && !in_building && nav.areas_at(p).is_empty() && nav.resolve(p, None, 4).is_none() {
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
            // Posted guards (`Cmd::Post`) stop for good once they reach their post; every other
            // multi-point patroller must reach at least two waypoints, or still be actively
            // walking/waiting on a finite waypoint timer with zero nav failures. A patroller
            // still on its first walk to the rail is let off only when that walk is longer than
            // the test lasts (H05 SDBW Archer05: ~3.4k px round the walls to rail 48's point in
            // front of building 25, the only way down from its layer-4 end).
            let walking = s.sprites[n.sprite].motion.as_deref().is_some_and(|m| m.is_moving());
            let long_first = first[k].is_some_and(|(g, len)| n.goal == Some(g) && len > 2500.0);
            assert!(
                n.posted
                    || visited[k].len() >= 2
                    || (long_first && walking && n.fails == 0)
                    || (n.until > 60 * 25 && n.until < u64::MAX && n.fails == 0),
                "{m}: {label} on path {path} stalled (visited={:?}, sub={:x}, fails={}, until={})",
                visited[k],
                n.sub,
                n.fails,
                n.until,
            );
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
    stand(&mut s, h);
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
            area: None,
        points: vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)],
        min: [0.0; 3],
        max: [0.0; 3],
        areas: vec![],
        flags: crate::formats::level::WOAW_SIGHT,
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

fn find_open_melee_guard(s: &Scene) -> Option<usize> {
    let nav = s.nav.as_ref()?;
    (0..s.ai.npcs.len()).find(|&i| {
        let n = &s.ai.npcs[i];
        let sp = &s.sprites[n.sprite];
        n.role == Role::Guard
            && !n.ranged
            && !sp.hidden
            && !n.locked
            && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
            && !s.usable_strikes(n.sprite).is_empty()
            && {
                // Open ground in front: walkable at 50..150 px, on the guard's layer, in sight, and
                // walkable 80 px to both sides of the 120 px point (the hearing test walks there).
                let v = s.ai.view(s, i);
                let f = v.forward();
                let gp = s.ai.pos(s, i);
                let layer = sp.motion.as_deref().unwrap().layer;
                let at = |d: f32, side: f32| (gp.0 + d * f.0 - side * f.1, gp.1 + (d * f.1 + side * f.0) / Y_STRETCH);
                let walkable = |p: Vec2| nav.resolve(p, Some(layer), 4).is_some_and(|(a, q)| nav.areas[a].layer == layer && dist(p, q) < 4.0);
                [50.0, 100.0, 120.0, 150.0].iter().all(|&d| {
                    let p = at(d, 0.0);
                    let g = s.ai.lift_in(nav.resolve(p, Some(layer), 4).map(|r| r.0), p);
                    walkable(p) && v.sees_point(&s.ai.prisms, [g[0], g[1], g[2] + perception::TARGET_HEIGHT]).is_some()
                }) && walkable(at(120.0, 80.0))
                    && walkable(at(120.0, -80.0))
                    && walkable(at(-120.0, 0.0))
            }
    })
}

fn lock_other_npcs(s: &mut Scene, keep: &[usize]) {
    for (k, npc) in s.ai.npcs.iter_mut().enumerate() {
        if !keep.contains(&k) {
            npc.locked = true;
            npc.locks = LockOwner::Script as u8;
        }
    }
}

fn post_guard_here(s: &mut Scene, g: usize) {
    let gs = s.ai.npcs[g].sprite;
    let dir = s.sprites[gs].motion.as_deref().unwrap().dir;
    let gp = s.ai.pos(s, g);
    // Alone: a patrol man would walk to his chief (`FUN_00411a00`).
    s.ai.npcs.iter_mut().for_each(|n| n.squad.retain(|&j| j != g));
    s.ai.patrols.chief.remove(&g);
    let n = &mut s.ai.npcs[g];
    (n.posted, n.home, n.main, n.sub, n.until) = (true, (gp, dir), main_state::DEFAULT, sub::ONPOST, u64::MAX);
}

fn place_rel(s: &mut Scene, sprite: usize, ref_sprite: usize, dist_px: f32, forward_dir: (f32, f32)) {
    let gp = s.feet_of(ref_sprite);
    let target = (gp.0 + dist_px * forward_dir.0, gp.1 + dist_px * forward_dir.1 / Y_STRETCH);
    let area = s.sprites[ref_sprite].motion.as_deref().and_then(|m| m.area);
    let layer = s.sprites[ref_sprite].motion.as_deref().map_or(0, |m| m.layer);
    let resolved = s.nav.as_ref().and_then(|nv| nv.resolve(target, Some(layer), 32));
    let (pos, ar, ly) = match resolved {
        Some((a, p)) => (p, Some(a), s.nav.as_ref().unwrap().areas[a].layer),
        None => (target, area, layer),
    };
    let sp = &mut s.sprites[sprite];
    let a = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    m.path.clear();
    m.next = 0;
    m.pos = pos;
    m.area = ar;
    m.layer = ly;
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    sp.sort_y = sp.pos.1;
}

/// Standing hero in front of a guard on real missions (H01_Lin_VL, H03_Der_MK): crosses shadow,
/// detects (≤ 1000 ticks at 100 px, `guard_detection_times_match_game_formula`), chases, strikes,
/// hits, and keeps closing if hero steps back.
#[test]
fn guard_detects_standing_hero_chases_and_hits() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::ActionEvent;

    for mission in ["H01_Lin_VL", "H03_Der_MK"] {
        let mut s = Scene::load(&gd, mission).unwrap();
        let g = find_open_melee_guard(&s).expect("melee guard");
        let gs = s.ai.npcs[g].sprite;
        let h = s.heroes()[0];
        stand(&mut s, h);
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        let f = s.ai.view(&s, g).forward();
        place_rel(&mut s, h, gs, 100.0, f);
        assert!(s.ai.visibility(&s, g, h) > 0.7, "{mission}: guard cannot see standing hero");

        let (mut shadow, mut det, mut strike, mut hit) = (None, None, None, None);
        for t in 1..=1200u64 {
            s.step(t);
            if shadow.is_none() && s.ai.npcs[g].sub == sub::LOOKING_SHADOW {
                shadow = Some(t);
            }
            if det.is_none()
                && s.ai.events.iter().any(|e| matches!(e, AiEvent::Detected { npc, hero } if *npc == g && *hero == h))
            {
                det = Some(t);
            }
            for e in s.drain_action_events() {
                if strike.is_none() && matches!(e, ActionEvent::Strike { by, .. } if by == gs) {
                    strike = Some(t);
                }
                if hit.is_none() && matches!(e, ActionEvent::Hit { target, source: Some(src), .. } if target == h && src == gs) {
                    hit = Some(t);
                }
            }
            if hit.is_some() {
                break;
            }
        }
        assert!(shadow.is_some(), "{mission}: guard never entered LOOKING_SHADOW");
        assert!(det.is_some_and(|t| t <= 1050), "{mission}: detection too slow ({det:?})");
        assert!(strike.is_some(), "{mission}: guard never struck after detection");
        assert!(hit.is_some(), "{mission}: guard never hit hero");
    }

    // If hero steps back slightly (12 px, previously frozen in SWORDFIGHT hysteresis), guard closes in and hits.
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let g = find_open_melee_guard(&s).expect("melee guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    lock_other_npcs(&mut s, &[g]);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, h, gs, 110.0, f);
    let hp = s.feet_of(h);
    {
        let n = &mut s.ai.npcs[g];
        (n.target, n.main, n.sub, n.last_seen, n.tracking) = (Some(h), main_state::ATTACKING, sub::RUNNING_TO_ENEMY, hp, true);
    }
    let (mut stepped, mut hits) = (false, 0);
    for t in 1..=300u64 {
        s.step(t);
        if !stepped && s.ai.npcs[g].sub == sub::SWORDFIGHT {
            stepped = true;
            let hp = s.feet_of(h);
            let gp = s.feet_of(gs);
            let d = super::dist(gp, hp).max(1.0);
            let away = (hp.0 + (hp.0 - gp.0) / d * 12.0, hp.1 + (hp.1 - gp.1) / d * 12.0 / Y_STRETCH);
            let m = s.sprites[h].motion.as_deref_mut().unwrap();
            m.pos = away;
            s.sprites[h].pos = m.feet();
        }
        for e in s.drain_action_events() {
            if matches!(e, ActionEvent::Hit { target, source: Some(src), .. } if target == h && src == gs) {
                hits += 1;
            }
        }
    }
    assert!(stepped && hits >= 2, "guard froze on 12px step-back: stepped={stepped} hits={hits}");
}

/// Closer and faster-moving heroes are detected faster; behind/outside cone is unseen;
/// crouching, forests and bushes reduce visibility.
#[test]
fn stealth_cone_crouch_forest_and_bushes() {
    let Some(gd) = test_game_data() else { return };

    let measure_ticks = |mission: &str, hero_idx: usize, dist_px: f32, mode: &str, angle_dir: (f32, f32)| -> Option<u64> {
        let mut s = Scene::load(&gd, mission).unwrap();
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        let g = find_open_melee_guard(&s).expect("guard");
        let gs = s.ai.npcs[g].sprite;
        let h = s.heroes()[hero_idx.min(s.heroes().len() - 1)];
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        let f = s.ai.view(&s, g).forward();
        let dir = (f.0 * angle_dir.0 - f.1 * angle_dir.1, f.1 * angle_dir.0 + f.0 * angle_dir.1);
        place_rel(&mut s, h, gs, dist_px, dir);
        let pos = s.feet_of(h);
        let mut t = 0u64;
        if mode == "crouch_walk" || mode == "crouch_stand" {
            s.order_crouch(h, true).unwrap();
            for _ in 0..25 {
                t += 1;
                s.step(t);
            }
            assert!(s.crouched(h), "hero did not crouch");
        }
        for step in 1..=600u64 {
            t += 1;
            if mode == "walk" || mode == "run" || mode == "crouch_walk" {
                let m = s.sprites[h].motion.as_deref_mut().unwrap();
                m.pos = pos;
                m.path = vec![crate::nav::PathPoint { pos, area: m.area.unwrap_or(0), layer: m.layer, link: None }; 2];
                m.next = 0;
                m.running = mode == "run";
            }
            s.step(t);
            if s.ai.events.iter().any(|e| matches!(e, AiEvent::Detected { npc, hero } if *npc == g && *hero == h)) {
                return Some(step);
            }
        }
        None
    };

    let t_run = measure_ticks("Emb01_FoA_EC", 0, 150.0, "run", (1.0, 0.0)).expect("run detected");
    let t_walk = measure_ticks("Emb01_FoA_EC", 0, 150.0, "walk", (1.0, 0.0)).expect("walk detected");
    assert!(t_run < 60, "running too slow: {t_run} ticks");
    assert!(t_run < t_walk, "expected run ({t_run}) < walk ({t_walk})");
    // Crouched (posture 10): score × 0.5 with no movement factor (`FUN_00489680`), still slower than
    // walking/running even with the 20× perception multiplier (`FUN_00487d00` `0x488258`).
    let t_crouch = measure_ticks("Emb01_FoA_EC", 0, 150.0, "crouch_walk", (1.0, 0.0))
        .expect("crouch in open eventually detected");
    assert!(t_walk < t_crouch, "expected walk ({t_walk}) < crouch ({t_crouch})");

    // Outside cone (90° right) or behind (-forward) at 120 px is never detected.
    assert_eq!(measure_ticks("Emb01_FoA_EC", 0, 120.0, "walk", (0.0, 1.0)), None);
    assert_eq!(measure_ticks("Emb01_FoA_EC", 0, 120.0, "walk", (-1.0, 0.0)), None);

    // Forest reduces visibility for Tuck/Marian (V=50 in forest vs V=100 in town).
    let mut s_for = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
    assert!(s_for.ai.forest);
    assert_eq!(hero_visibility("Marian", true), 50.0);
    assert_eq!(hero_visibility("Marian", false), 100.0);
    assert_eq!(hero_visibility("FriarTuck", true), 50.0);
    assert_eq!(hero_visibility("FriarTuck", false), 100.0);

    // Crouching inside a HIRN/BUSH hiding spot hides the hero from a guard at > 20 px.
    if let Some(bush) = s_for.world.bushes.bushes.first().copied() {
        let g = find_open_melee_guard(&s_for).expect("guard");
        let gs = s_for.ai.npcs[g].sprite;
        let h = s_for.heroes()[0];
        let bp = (bush.x as f32, bush.y as f32);
        let m = s_for.sprites[h].motion.as_deref_mut().unwrap();
        (m.pos, m.layer, m.crouched, m.running) = (bp, bush.layer, true, false);
        let gm = s_for.sprites[gs].motion.as_deref_mut().unwrap();
        gm.pos = (bp.0, bp.1 + 80.0 / Y_STRETCH);
        gm.dir = 0; // facing up (-y) toward the bush
        assert_eq!(s_for.ai.visibility(&s_for, g, h), 0.0, "crouched hero in bush should be hidden");
        s_for.sprites[h].motion.as_deref_mut().unwrap().crouched = false;
        assert!(s_for.ai.visibility(&s_for, g, h) > 0.0, "standing hero in bush is still visible");
    }
}

/// Running behind a guard is heard and triggers SEEKING_HEARDSTEPS; crouch-sneaking behind is silent.
#[test]
fn hero_running_behind_guard_is_heard() {
    let Some(gd) = test_game_data() else { return };

    for (running, crouched, expect_heard) in [(true, false, true), (false, true, false)] {
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let g = find_open_melee_guard(&s).expect("guard");
        let gs = s.ai.npcs[g].sprite;
        let h = s.heroes()[0];
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        let f = s.ai.view(&s, g).forward();
        place_rel(&mut s, h, gs, 60.0, (-f.0, -f.1));
        let mut t = 0u64;
        if crouched {
            s.order_crouch(h, true).unwrap();
            for _ in 0..25 {
                t += 1;
                s.step(t);
            }
            assert!(s.crouched(h));
        }
        let hp = s.feet_of(h);
        let move_to = (hp.0 - f.1 * 80.0, hp.1 + f.0 * 80.0 / Y_STRETCH);
        assert!(s.order_move(&[h], move_to, running) > 0);
        let mut heard = false;
        let mut detected = false;
        for _ in 0..400 {
            t += 1;
            s.step(t);
            heard |= s.ai.npcs[g].sub == sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME || s.ai.npcs[g].main >= main_state::SEEKING;
            detected |= s.ai.events.iter().any(|e| matches!(e, AiEvent::Detected { npc, hero } if *npc == g && *hero == h));
        }
        assert_eq!(heard, expect_heard, "running={running} crouched={crouched} heard={heard}");
        assert_eq!(detected, expect_heard, "running={running} crouched={crouched} detected={detected}");
    }
}

/// Guard notices a knocked-out body, wakes it, calls an alert, and is not permanently locked out if interrupted.
#[test]
fn guard_notices_body_and_noises() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::{ActionEvent, Hit, NpcState};

    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("guard");
    let b_idx = (0..s.ai.npcs.len())
        .find(|&i| i != g && s.ai.npcs[i].role == Role::Guard && !s.sprites[s.ai.npcs[i].sprite].hidden && s.sprites[s.ai.npcs[i].sprite].motion.as_deref().is_some_and(|m| m.area.is_some()))
        .expect("second guard");
    let gs = s.ai.npcs[g].sprite;
    let bs = s.ai.npcs[b_idx].sprite;
    lock_other_npcs(&mut s, &[g]);
    post_guard_here(&mut s, g);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, bs, gs, 120.0, f);
    s.on_npc_hit(bs, None, Hit { health: 0, ko: 1000 });
    let (mut saw_body, mut woke, mut alerted) = (false, false, false);
    for t in 1..=500u64 {
        s.step(t);
        saw_body |= s.ai.npcs[g].sub == sub::BODY_REACTIONTIME;
        alerted |= s.ai.events.iter().any(|e| matches!(e, AiEvent::Alert { npc, .. } if *npc == g));
        for e in s.drain_action_events() {
            woke |= matches!(e, ActionEvent::Awakened { target, .. } if target == bs);
        }
        if saw_body && woke && alerted && s.npc_state(bs) == Some(NpcState::Active) {
            break;
        }
    }
    assert!(saw_body && woke && alerted, "saw_body={saw_body} woke={woke} alerted={alerted}");
    assert_eq!(s.npc_state(bs), Some(NpcState::Active));

    // A net landing (type 1) nearby: an on-post guard watches for 50 ticks, then goes back to duty
    // without walking to it (`FUN_00433830`, `FUN_00424d50` case 0x19).
    let mut s2 = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g2 = find_open_melee_guard(&s2).expect("guard");
    lock_other_npcs(&mut s2, &[g2]);
    post_guard_here(&mut s2, g2);
    for h in s2.heroes() {
        s2.sprites[h].hidden = true;
    }
    let f2 = s2.ai.view(&s2, g2).forward();
    let gp2 = s2.ai.pos(&s2, g2);
    let gz2 = s2.ai.point3(&s2, s2.ai.npcs[g2].sprite)[2];
    let noise_pt = (gp2.0 - f2.0 * 70.0, gp2.1 - f2.1 * 70.0 / Y_STRETCH);
    s2.actions.stimuli.noises.push(crate::actions::Noise {
        pos: noise_pt,
        z: gz2,
        radius: 100.0,
        source: usize::MAX,
        game_type: crate::actions::noise_type::NET_LANDING,
    });
    let mut wondered = false;
    for t in 1..=100u64 {
        s2.step(t);
        wondered |= s2.ai.npcs[g2].sub == sub::WONDERING_WATCHING;
        assert!(dist(s2.ai.pos(&s2, g2), gp2) < 5.0, "the guard walked to the noise");
    }
    assert!(wondered && s2.ai.npcs[g2].sub == sub::ONPOST, "wondered={wondered}");
}

/// Spotting a hero makes the comrades within 100 px look there (`FUN_00439cb0(hero, 100)`) and no
/// one else (one 200 px away stays on post); a guard who only *sees* a
/// comrade fighting does not join in (Game.exe never posts `EVENT-SEESFRIENDINTROUBLE` 0xc and its
/// soldier router ignores it [bin]); a guard knocked out in one hit does not shout an alert.
#[test]
fn alerts_spread_across_guards() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::Hit;

    // `g2_at`: g2 stands that far behind g1 with his back to him. g3 is 350px behind g1 (out of
    // every squad) facing g1; the hero stays 100px in front of g1.
    // Returns (g2 alerted, g3 alerted, g3 saw g1 attacking).
    let run = |g2_at: Option<f32>| {
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        let guards: Vec<usize> = (0..s.ai.npcs.len())
            .filter(|&i| {
                let n = &s.ai.npcs[i];
                n.role == Role::Guard && !n.ranged && !s.sprites[n.sprite].hidden && s.sprites[n.sprite].motion.as_deref().is_some_and(|m| m.area.is_some())
            })
            .collect();
        let (g1, g2, g3) = (guards[0], guards[1], guards[2]);
        let (gs1, gs2, gs3) = (s.ai.npcs[g1].sprite, s.ai.npcs[g2].sprite, s.ai.npcs[g3].sprite);
        let h = s.heroes()[0];
        let active = if g2_at.is_some() { vec![g1, g2, g3] } else { vec![g1, g3] };
        lock_other_npcs(&mut s, &active);
        post_guard_here(&mut s, g1);
        post_guard_here(&mut s, g3);
        let f = s.ai.view(&s, g1).forward();
        let dir1 = s.sprites[gs1].motion.as_deref().unwrap().dir;
        if let Some(away) = g2_at {
            post_guard_here(&mut s, g2);
            place_rel(&mut s, gs2, gs1, away, (-f.0, -f.1));
            let back = (dir1 + 8) & 15;
            s.sprites[gs2].motion.as_deref_mut().unwrap().dir = back;
            let gp2 = s.ai.pos(&s, g2);
            let n2 = &mut s.ai.npcs[g2];
            n2.home = (gp2, back);
        }
        place_rel(&mut s, gs3, gs1, 350.0, (-f.0, -f.1));
        s.sprites[gs3].motion.as_deref_mut().unwrap().dir = dir1; // facing g1
        let gp3 = s.ai.pos(&s, g3);
        s.ai.npcs[g3].home = (gp3, dir1);
        for n in s.ai.npcs.iter_mut() {
            n.squad.retain(|&k| k != g3);
        }
        s.ai.npcs[g3].squad.clear();
        place_rel(&mut s, h, gs1, 100.0, f);
        let hp = s.feet_of(h);
        let alerted = |s: &Scene, g: usize| {
            s.ai.npcs[g].sub == sub::WONDERING_WATCHING || s.ai.npcs[g].main == main_state::ATTACKING
        };
        let (mut g2_alerted, mut g3_alerted, mut g3_saw_fight) = (false, false, false);
        for t in 1..=200u64 {
            let m = s.sprites[h].motion.as_deref_mut().unwrap();
            m.pos = hp;
            m.path = vec![crate::nav::PathPoint { pos: hp, area: m.area.unwrap_or(0), layer: m.layer, link: None }; 2];
            m.next = 0;
            m.running = true;
            s.step(t);
            g2_alerted |= alerted(&s, g2);
            g3_alerted |= alerted(&s, g3);
            g3_saw_fight |= s.ai.npcs[g1].main == main_state::ATTACKING && s.ai.visibility(&s, g3, gs1) > 0.0;
        }
        (g2_alerted, g3_alerted, g3_saw_fight)
    };
    let (g2_alerted, _, _) = run(Some(80.0));
    assert!(g2_alerted, "the comrade next to g1 did not look there");
    let (g2_alerted, _, _) = run(Some(200.0));
    assert!(!g2_alerted, "a comrade 200 px away was called");
    // Only g1 and g3: g3 watches g1 fight but hears no call, so it stays out (Game.exe raises no
    // SEESFRIENDINTROUBLE).
    let (_, g3_alerted, g3_saw_fight) = run(None);
    assert!(g3_saw_fight, "setup: g3 never saw g1 attacking");
    assert!(!g3_alerted, "guard g3 joined the fight by only seeing g1 attacking (no SEESFRIENDINTROUBLE in Game.exe)");

    // Silent one-hit KO does not cause the disabled victim to shout call_help.
    let mut s2 = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let guards: Vec<usize> = (0..s2.ai.npcs.len())
        .filter(|&i| {
            let n = &s2.ai.npcs[i];
            n.role == Role::Guard && !n.ranged && !s2.sprites[n.sprite].hidden && s2.sprites[n.sprite].motion.as_deref().is_some_and(|m| m.area.is_some())
        })
        .collect();
    let (g1, g2) = (guards[0], guards[1]);
    let (gs1, gs2) = (s2.ai.npcs[g1].sprite, s2.ai.npcs[g2].sprite);
    let h = s2.heroes()[0];
    let f = s2.ai.view(&s2, g1).forward();
    lock_other_npcs(&mut s2, &[g1, g2]);
    place_rel(&mut s2, gs2, gs1, 100.0, (-f.0, -f.1));
    s2.on_npc_hit(gs1, Some(h), Hit { health: 0, ko: 1000 });
    s2.step(1);
    assert!(
        !s2.ai.events.iter().any(|e| matches!(e, AiEvent::Alert { npc, .. } if *npc == g1)),
        "knocked-out guard should not shout call_help"
    );
}

/// An alerted guard losing the hero runs to last_seen, walks the `RHSeekPoint` route there
/// (SEEKPOINT -> SEEKPOINT_WATCHING -> SEEKPOINT_LOOKING per direction), then returns to his patrol/post.
#[test]
fn alerted_guard_loses_hero_searches_then_returns() {
    let Some(gd) = test_game_data() else { return };

    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = (0..s.ai.npcs.len())
        .find(|&i| {
            let n = &s.ai.npcs[i];
            n.role == Role::Guard && !n.ranged && n.path.is_some() && !s.sprites[n.sprite].hidden && s.sprites[n.sprite].motion.as_deref().is_some_and(|m| m.area.is_some())
        })
        .expect("patrolling guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    lock_other_npcs(&mut s, &[g]);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, h, gs, 100.0, f);
    {
        let hp = s.feet_of(h);
        let n = &mut s.ai.npcs[g];
        (n.target, n.main, n.sub, n.last_seen, n.tracking) = (Some(h), main_state::ATTACKING, sub::RUNNING_TO_ENEMY, hp, true);
    }
    for t in 1..=20u64 {
        s.step(t);
    }
    s.sprites[h].hidden = true;
    let mut subs = Vec::new();
    let mut returned = false;
    for t in 21..=4000u64 {
        s.step(t);
        let sb = s.ai.npcs[g].sub;
        if subs.last() != Some(&sb) {
            subs.push(sb);
        }
        if s.ai.npcs[g].main == main_state::DEFAULT && matches!(sb, sub::ONPOST | sub::ENROUTE | sub::GOTOROUTE) {
            returned = true;
            break;
        }
    }
    let names: Vec<&str> = subs.iter().map(|&x| sub::name(x)).collect();
    assert!(subs.contains(&sub::SEEKPOINT_WATCHING), "did not search: {names:?}");
    assert!(subs.contains(&sub::SEEKPOINT_LOOKING_LEFT_OR_RIGHT), "did not look sidewards: {names:?}");
    assert!(returned, "did not return to patrol: {names:?}");
}

/// Ranged guard shoots at range, and retires when hero gets inside RANGED_MIN, turns back to face hero, and shoots.
#[test]
fn ranged_guard_retires_turns_and_shoots() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::ActionEvent;

    // Pick a ranged guard with open walk-area space behind and in front.
    let mut picked = None;
    for m in ["H01_Lin_VL", "H02_Not_EC", "H03_Der_MK"] {
        let Ok(s) = Scene::load(&gd, m) else { continue };
        let Some(nav) = s.nav.as_ref() else { continue };
        let g = (0..s.ai.npcs.len()).find(|&i| {
            let n = &s.ai.npcs[i];
            let sp = &s.sprites[n.sprite];
            if !(n.ranged && n.role == Role::Guard && !sp.hidden && sp.motion.as_deref().is_some_and(|m| m.area.is_some())) {
                return false;
            }
            let gm = sp.motion.as_deref().unwrap();
            let f = s.ai.view(&s, i).forward();
            let gp = s.ai.pos(&s, i);
            let front = (gp.0 + 50.0 * f.0, gp.1 + 50.0 * f.1 / Y_STRETCH);
            let back = (gp.0 - 120.0 * f.0, gp.1 - 120.0 * f.1 / Y_STRETCH);
            let Some((fa, fp)) = nav.resolve(front, Some(gm.layer), 8) else { return false };
            let Some((ba, bp)) = nav.resolve(back, Some(gm.layer), 8) else { return false };
            super::dist(gp, fp) > 40.0
                && super::dist(gp, bp) > 90.0
                && nav.find_path_caps(gm.area.unwrap(), gp, fa, fp, crate::nav::Caps::NPC).is_some()
                && nav.find_path_caps(gm.area.unwrap(), gp, ba, bp, crate::nav::Caps::NPC).is_some()
        });
        if let Some(g) = g {
            picked = Some((s, g));
            break;
        }
    }
    let (mut s, g) = picked.expect("open-ground ranged guard");
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    stand(&mut s, h);
    lock_other_npcs(&mut s, &[g]);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, h, gs, 50.0, f);
    let hp = s.feet_of(h);
    {
        let n = &mut s.ai.npcs[g];
        (n.target, n.main, n.sub, n.last_seen, n.tracking) = (Some(h), main_state::ATTACKING, sub::RUNNING_TO_ENEMY, hp, true);
    }
    let (mut retired, mut shot, mut hit) = (false, false, false);
    for t in 1..=300u64 {
        s.step(t);
        retired |= s.ai.npcs[g].sub == sub::ARCHER_RETIRE;
        for e in s.drain_action_events() {
            shot |= matches!(e, ActionEvent::ArrowShot { by, target, .. } if by == gs && target == h);
            hit |= matches!(e, ActionEvent::Hit { target, source: Some(src), .. } if target == h && src == gs);
        }
        if retired && shot && hit {
            break;
        }
    }
    assert!(
        retired && shot && hit,
        "ranged guard failed to retire, turn, and hit: retired={retired} shot={shot} hit={hit} final=({}, {}) d={:.1}",
        s.ai.npcs[g].main,
        sub::name(s.ai.npcs[g].sub),
        super::dist(s.feet_of(gs), s.feet_of(h)),
    );
}


/// Detection times on H01_Lin_VL / H03_Der_MK follow the decoded meter (`FUN_00487d00`,
/// `FUN_00488f60`, `FUN_00489680`): per tick `floor(V × 2 × s / 100)` with `s` = distance score ×
/// movement (idle 1, walk 3, run 20) or × 0.5 crouched; `EVENT-SEES-SHADOW` once the meter is
/// ≥ 100 and `EVENT-VIEW` at 1000. A hero behind the guard is never seen.
#[test]
fn guard_detection_times_match_game_formula() {
    let Some(gd) = test_game_data() else { return };

    // (score, value per tick, LOOKING_SHADOW tick, detection tick) within `limit` ticks.
    let run = |mission: &str, dist_px: f32, mode: &str, back: bool, limit: u64| {
        let mut s = Scene::load(&gd, mission).unwrap();
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        let g = find_open_melee_guard(&s).expect("melee guard");
        let gs = s.ai.npcs[g].sprite;
        let h = s.heroes()[0];
        stand(&mut s, h);
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        let f = s.ai.view(&s, g).forward();
        let dir = if back { (-f.0, -f.1) } else { f };
        place_rel(&mut s, h, gs, dist_px, dir);
        let pos = s.feet_of(h);
        let mut t = 0u64;
        if mode == "crouch" {
            s.order_crouch(h, true).unwrap();
            for _ in 0..25 {
                t += 1;
                s.step(t);
            }
            assert!(s.crouched(h), "hero did not crouch");
            let n = &mut s.ai.npcs[g];
            (n.meter, n.main, n.sub, n.until) = (0.0, main_state::DEFAULT, sub::ONPOST, u64::MAX);
        }
        let score = s.ai.visibility(&s, g, h);
        let mult = match mode {
            "walk" => 3.0,
            "run" => 20.0,
            "crouch" => 0.5,
            _ => 1.0,
        };
        let v = hero_visibility(&s.sprites[h].label, s.ai.forest);
        let value = (v * 2.0 * score * mult / 100.0 * PERCEPTION_MULT).floor();
        let (mut shadow, mut det, mut heard) = (None, None, false);
        for step in 1..=limit {
            t += 1;
            if mode == "walk" || mode == "run" {
                let m = s.sprites[h].motion.as_deref_mut().unwrap();
                m.pos = pos;
                m.path = vec![crate::nav::PathPoint { pos, area: m.area.unwrap_or(0), layer: m.layer, link: None }; 2];
                m.next = 0;
                m.running = mode == "run";
            }
            s.step(t);
            if shadow.is_none() && s.ai.npcs[g].sub == sub::LOOKING_SHADOW {
                shadow = Some(step);
            }
            heard |= s.ai.npcs[g].sub == sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME;
            if s.ai.events.iter().any(|e| matches!(e, AiEvent::Detected { npc, hero } if *npc == g && *hero == h)) {
                det = Some(step);
                break;
            }
        }
        (score, value, shadow, det, heard)
    };
    // Ticks for the meter to reach `level` at `value` per tick (the shadow test reads the meter of
    // the previous tick, so it lands one tick later).
    let ticks = |level: f32, value: f32| (level / value).ceil() as u64;

    for mission in ["H01_Lin_VL", "H03_Der_MK"] {
        for (dist, mode) in [(100.0, "stand"), (150.0, "walk"), (150.0, "run")] {
            let (score, value, shadow, det, heard) = run(mission, dist, mode, false, 1100);
            assert!(score > 0.5 && value >= 1.0, "{mission} {mode}: score {score} value {value}");
            let want = ticks(METER_VIEW, value);
            let det = det.unwrap_or_else(|| panic!("{mission} {mode}: not detected (want {want})"));
            eprintln!("{mission} {mode} {dist}px: score {score:.3}, {value}/tick, shadow {shadow:?}, heard {heard}, detected {det}");
            if heard {
                // Footsteps heard first: HEARDSTEPS is main state 3, and a state > 2 guard posts
                // EVENT-VIEW on the first non-zero sum (`FUN_004887a0`), before the meter fills.
                assert!(det <= want + 1, "{mission} {mode}: heard but detected late ({det} > {want})");
                continue;
            }
            assert!(det.abs_diff(want) <= 1, "{mission} {mode} {dist}px: detected at {det}, decoded {want} (value {value}/tick)");
            if value < METER_SHADOW {
                let want_shadow = ticks(METER_SHADOW, value) + 1;
                let shadow = shadow.unwrap_or_else(|| panic!("{mission} {mode}: no shadow look"));
                assert!(shadow.abs_diff(want_shadow) <= 1, "{mission} {mode}: shadow at {shadow}, decoded {want_shadow}");
            }
        }
        // Crouched at 50 px (inside 60 px: score 1): floor(V × 2 × 0.5 / 100 × 20) per tick.
        let (score, value, _, det, _) = run(mission, 50.0, "crouch", false, 1100);
        assert_eq!(score, 1.0, "{mission} crouch: score");
        assert!(value > 0.0, "{mission} crouch 50px: expected positive rate, got {value}");
        let want = ticks(METER_VIEW, value);
        let det = det.unwrap_or_else(|| panic!("{mission} crouch: not detected (want {want})"));
        assert!(det.abs_diff(want) <= 1, "{mission} crouch 50px: detected at {det}, decoded {want}");
        eprintln!("{mission} crouch 50px: {value}/tick, detected {det:?}");
        // Crouched at 150 px: score < 1, × 0.5 × 20 → detected slower than 50 px.
        let (_, value150, _, det150, _) = run(mission, 150.0, "crouch", false, 600);
        if value150 > 0.0 {
            let want150 = ticks(METER_VIEW, value150);
            let det150 = det150.unwrap_or_else(|| panic!("{mission} crouch 150px: not detected (want {want150})"));
            assert!(det150.abs_diff(want150) <= 1, "{mission} crouch 150px: detected at {det150}, decoded {want150}");
            assert!(det150 > det, "{mission}: crouched at 150px ({det150}) should be slower than 50px ({det})");
        } else {
            assert_eq!(det150, None, "{mission}: crouched hero at 150 px detected");
        }
        // Behind the guard (120 px, standing or walking): never seen.
        for mode in ["stand", "walk"] {
            let (score, _, shadow, det, _) = run(mission, 120.0, mode, true, 400);
            assert_eq!((score, shadow, det), (0.0, None, None), "{mission}: hero behind the guard ({mode}) seen");
        }
    }
}

/// Item stimuli (`Actions::stimuli.heard`, `FUN_00433830`): a purse landing in earshot makes a
/// posted guard look at it for 50 ticks and no more; a whistle only turns the head of a soldier
/// without curiosity, but a curious one goes and searches around the spot; a whistle beyond 400 px
/// is not heard; an apple only blinds the guard it hit.
#[test]
fn guards_react_to_item_stimuli() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::{Heard, HeardKind, PURSE_RADIUS, WHISTLE_RADIUS};

    let setup = || {
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let g = find_open_melee_guard(&s).expect("guard");
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        // Robin hides in a bush on the only way soldiers have to the far seek points (the short cut, gate 1,
        // is locked for them, `+0x8d`): a searcher passing him would hear him and stay there.
        for h in s.heroes() {
            s.sprites[h].hidden = true;
        }
        let f = s.ai.view(&s, g).forward();
        let gp = s.ai.pos(&s, g);
        let gz = s.ai.point3(&s, s.ai.npcs[g].sprite)[2];
        (s, g, f, gp, gz)
    };
    let heard = |pos, z, radius, kind, to| Heard { pos, z, radius, source: usize::MAX, kind, to };

    // Purse 100 px in front: (2, 0x1d) for 50 ticks, then back on post without a step.
    let (mut s, g, f, gp, gz) = setup();
    let at = (gp.0 + f.0 * 100.0, gp.1 + f.1 * 100.0 / Y_STRETCH);
    s.actions.stimuli.heard.push(heard(at, gz, PURSE_RADIUS, HeardKind::Purse, None));
    let mut watched = 0;
    for t in 1..=300u64 {
        s.step(t);
        let n = &s.ai.npcs[g];
        watched += u32::from(n.main == main_state::WONDERING && n.sub == sub::WONDERING_WATCHING);
        assert!(dist(s.ai.pos(&s, g), gp) < 5.0, "purse: the guard left his post");
    }
    assert!((45..=55).contains(&watched), "purse: watched {watched} ticks");
    assert_eq!(s.ai.npcs[g].sub, sub::ONPOST);

    // Whistle 150 px away, by curiosity (profile +0x56).
    let whistle = |curiosity: u16| {
        let (mut s, g, f, gp, gz) = setup();
        s.actions.set_soldier_curiosity(s.ai.npcs[g].sprite, curiosity);
        s.actions.set_soldier_rank(s.ai.npcs[g].sprite, 0);
        let at = (gp.0 + f.0 * 150.0, gp.1 + f.1 * 150.0 / Y_STRETCH);
        s.actions.stimuli.heard.push(heard(at, gz, WHISTLE_RADIUS, HeardKind::Whistle, None));
        let (mut subs, mut closest) = (Vec::new(), f32::MAX);
        for t in 1..=3000u64 {
            s.step(t);
            if subs.last() != Some(&s.ai.npcs[g].sub) {
                subs.push(s.ai.npcs[g].sub);
            }
            closest = closest.min(dist(s.ai.pos(&s, g), at));
            if subs.last() == Some(&sub::ONPOST) {
                break;
            }
        }
        (subs, closest)
    };
    let (subs, closest) = whistle(0);
    assert_eq!(subs, [sub::SEEKING_JUST_WATCHING, sub::SEEKING_JUST_WATCHING_SIDEWARDS, sub::ONPOST], "whistle, not curious");
    assert!(closest > 100.0);
    let (subs, closest) = whistle(60);
    assert_eq!(subs[..2], [sub::HEARD_WHISTLING, sub::WATCHING_WHISTLING], "whistle, curious");
    assert!(subs.contains(&sub::SEEKPOINT) && closest < 100.0, "whistle: {subs:x?}, closest {closest}");

    // Whistle 450 px away: out of earshot.
    let (mut s, g, f, gp, gz) = setup();
    let at = (gp.0 - f.0 * 450.0, gp.1);
    s.actions.stimuli.heard.push(heard(at, gz, WHISTLE_RADIUS, HeardKind::Whistle, None));
    for t in 1..=20u64 {
        s.step(t);
        assert_eq!(s.ai.npcs[g].sub, sub::ONPOST, "whistle out of earshot");
    }

    // Apple message for another sprite: ignored; for this guard: he looks at the thrower.
    let (mut s, g, f, gp, gz) = setup();
    let gs = s.ai.npcs[g].sprite;
    let from = (gp.0 + f.0 * 150.0, gp.1 + f.1 * 150.0 / Y_STRETCH);
    s.actions.stimuli.heard.push(heard(from, gz, 0.0, HeardKind::Apple, Some(gs + 1)));
    s.step(1);
    assert_eq!(s.ai.npcs[g].sub, sub::ONPOST, "apple for someone else");
    s.actions.stimuli.heard.push(heard(from, gz, 0.0, HeardKind::Apple, Some(gs)));
    s.step(2);
    assert_eq!((s.ai.npcs[g].main, s.ai.npcs[g].sub), (main_state::WONDERING, sub::APPLE_SAUCE_IN_THE_VISOR));
    assert!(s.ai.sight_regrow_range(gs).is_some_and(|r| r < 30), "blinded by the apple");
    for t in 3..=70u64 {
        s.step(t);
    }
    assert_eq!((s.ai.npcs[g].sub, s.ai.sight_regrow_range(gs)), (sub::ONPOST, None), "sees again");
    assert!(dist(s.ai.npcs[g].last_seen, from) < 1.0);
}

/// Toggled patches (`world.patches.is_obstacle_enabled`) and moving carts (`world.carts.sight_obstacles`)
/// dynamically block and unblock guard line-of-sight in `Ai::visibility`.
#[test]
fn dynamic_los_toggled_patch_and_moving_cart() {
    let Some(gd) = test_game_data() else { return };

    // 1. Toggled patch on H01_Lin_VL: TUPO[2] (closed gate) enables its first WOAW list, obstacle
    //    462, while inactive; activation disables it (`FUN_0054fe50(on)`: first list = `!on`).
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let obs_idx = 462usize;
    assert!(!s.is_patch_active(2));
    assert!(s.world.patches.is_obstacle_enabled(obs_idx));
    let prism = s.ai.prisms[obs_idx].clone();
    let cx = (prism.bbox.0 + prism.bbox.2) / 2.0;
    let cy = (prism.bbox.1 + prism.bbox.3) / 2.0;
    let g = (0..s.ai.npcs.len()).find(|&i| s.ai.npcs[i].role == Role::Guard).expect("guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    stand(&mut s, h);
    // Position guard south of the obstacle facing north (dir 0) and hero north of it, on ground Z=0,
    // clearing other obstacles by disabling them or checking that only obs_idx separates them.
    let base_z = prism.bottom.at(cx, cy).max(0.0);
    // Pick a prism whose vertical span intersects eye/target height, else lift via the obstacle's bottom.
    assert!(prism.zmax > base_z + 10.0, "obs 462 has no height");
    // Place guard and hero symmetrically across (cx, cy) along N-S, at height where the prism blocks.
    let guard_pos = (cx, cy + 70.0 / Y_STRETCH);
    let hero_pos = (cx, cy - 70.0 / Y_STRETCH);
    // Disable every other patch-less prism? No — check that with patch 2 inactive vs active,
    // the obstacle flips visibility directly (using real prisms from level.obstacles).
    // Temporarily lift `obs_idx` to ground Z=0..200 if its real Z is above eye height so the guard
    // at Z=0 tests the exact `is_obstacle_enabled(462)` gate in `Ai::visibility`.
    let orig_prism = s.ai.prisms[obs_idx].clone();
    let other_blocks = s.ai.prisms.iter().enumerate().any(|(k, p)| {
        k != obs_idx
            && s.world.patches.is_obstacle_enabled(k)
            && p.blocks([guard_pos.0, guard_pos.1, EYE_STANDING], [hero_pos.0, hero_pos.1, TARGET_HEIGHT])
    });
    if other_blocks || !orig_prism.blocks([guard_pos.0, guard_pos.1, EYE_STANDING], [hero_pos.0, hero_pos.1, TARGET_HEIGHT]) {
        // Put guard & hero in an open patch-free spot using a copy of `obs_idx` geometry placed there
        // while keeping `s.ai.prisms.len() == s.level.obstacles.len()` so patch filtering is live.
        let g0 = find_open_melee_guard(&s).expect("open guard");
        let gs0 = s.ai.npcs[g0].sprite;
        let f = s.ai.view(&s, g0).forward();
        let gp = s.ai.pos(&s, g0);
        let mid = (gp.0 + 60.0 * f.0, gp.1 + 60.0 * f.1 / Y_STRETCH);
        let (px, py) = (f.1, -f.0);
        let z = s.ai.point3(&s, gs0)[2];
        let corner = |a: f32, b: f32| {
            [mid.0 + a * px * 60.0 + b * f.0 * 5.0, mid.1 + z + (a * py * 60.0 + b * f.1 * 5.0) / Y_STRETCH, 0.0, z + 200.0]
        };
        s.ai.prisms[obs_idx] = Prism::new(&crate::formats::level::SightObstacle {
            area: None,
            points: vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)],
            min: [0.0; 3],
            max: [0.0; 3],
            areas: vec![],
            flags: crate::formats::level::WOAW_SIGHT,
        });
        place_rel(&mut s, h, gs0, 120.0, f);
        assert_eq!(s.ai.visibility(&s, g0, h), 0.0, "inactive patch obstacle 462 must block LOS");
        assert!(s.set_patch_active(2, true, 1));
        assert!(s.ai.visibility(&s, g0, h) > 0.0, "active patch disables obstacle 462");
        assert!(s.set_patch_active(2, false, 2));
        assert_eq!(s.ai.visibility(&s, g0, h), 0.0, "deactivated patch obstacle 462 blocks again");
    } else {
        let gm = s.sprites[gs].motion.as_deref_mut().unwrap();
        (gm.pos, gm.dir, gm.area) = (guard_pos, 0, None);
        let hm = s.sprites[h].motion.as_deref_mut().unwrap();
        (hm.pos, hm.area, hm.crouched) = (hero_pos, None, false);
        assert_eq!(s.ai.visibility(&s, g, h), 0.0, "inactive patch obstacle 462 must block LOS");
        assert!(s.set_patch_active(2, true, 1));
        assert!(s.ai.visibility(&s, g, h) > 0.0, "active patch disables obstacle 462");
        assert!(s.set_patch_active(2, false, 2));
        assert_eq!(s.ai.visibility(&s, g, h), 0.0, "deactivated patch obstacle 462 blocks again");
    }

    // 2. Moving cart on Emb01_FoA_EC: cart's translated WOAW obstacle blocks LOS when between guard
    //    and hero, and stops blocking after the cart rolls past.
    let mut s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let g = (0..s.ai.npcs.len()).find(|&i| s.ai.npcs[i].role == Role::Guard).expect("guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    stand(&mut s, h);
    let cart_pos = s.world.carts.carts[0].pos;
    // Ensure the cart carries a tall WOAW box centered on its start position (real carts that ship
    // with nested WOAW already populate `obstacles`; if this mission's cart has none, attach one
    // centered on `cart.start_pos` so the cart's live translation pipeline is exercised end-to-end).
    if s.world.carts.carts[0].base_obstacles.is_empty() {
        let (x, y) = s.world.carts.carts[0].initial_pos;
        s.world.carts.carts[0].base_obstacles.push(crate::formats::level::SightObstacle {
            area: None,
            points: vec![
                [x - 30.0, y - 30.0, 0.0, 120.0],
                [x + 30.0, y - 30.0, 0.0, 120.0],
                [x + 30.0, y + 30.0, 0.0, 120.0],
                [x - 30.0, y + 30.0, 0.0, 120.0],
            ],
            min: [x - 30.0, y - 30.0, 0.0],
            max: [x + 30.0, y + 30.0, 120.0],
            areas: vec![],
            flags: crate::formats::level::WOAW_SIGHT,
        });
    }
    let gm = s.sprites[gs].motion.as_deref_mut().unwrap();
    (gm.pos, gm.dir, gm.area) = ((cart_pos.0, cart_pos.1 + 80.0 / Y_STRETCH), 0, None);
    let hm = s.sprites[h].motion.as_deref_mut().unwrap();
    (hm.pos, hm.area, hm.crouched) = ((cart_pos.0, cart_pos.1 - 80.0 / Y_STRETCH), None, false);
    assert_eq!(s.ai.visibility(&s, g, h), 0.0, "cart between guard and hero must block LOS");
    // Step the cart until it moves > 100 px away from the sight line.
    for t in 1..=60u64 {
        s.world.carts.step(t, &mut s.sprites);
    }
    assert!(
        dist(s.world.carts.carts[0].pos, cart_pos) > 80.0,
        "cart did not move away"
    );
    assert!(
        s.ai.visibility(&s, g, h) > 0.0,
        "LOS should clear after cart rolls past"
    );
}

/// Standing hero in a `HIRN/BUSH` spot gets ×0.25 suspicion beyond 40 px; bow stance (`BOW_SHOOT`)
/// gets ×2; carrying a body gets ×4.
#[test]
fn bush_standing_bow_stance_and_carry_multipliers() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let bush = s.world.bushes.bushes[0];
    let bp = (bush.x as f32, bush.y as f32);
    let g = (0..s.ai.npcs.len()).find(|&i| s.ai.npcs[i].role == Role::Guard).expect("guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    lock_other_npcs(&mut s, &[g]);
    post_guard_here(&mut s, g);

    let step_meter = |s: &mut Scene, pos: Vec2, layer: u16, anim: u16, carrying: Option<usize>| -> f32 {
        let gm = s.sprites[gs].motion.as_deref_mut().unwrap();
        (gm.pos, gm.dir, gm.area, gm.layer) = ((pos.0, pos.1 + 100.0 / Y_STRETCH), 0, None, layer);
        let hm = s.sprites[h].motion.as_deref_mut().unwrap();
        (hm.pos, hm.area, hm.layer, hm.crouched, hm.running) = (pos, None, layer, false, false);
        hm.path.clear();
        hm.next = 0;
        s.sprites[h].anim = anim;
        s.actions.heroes.get_mut(&h).unwrap().carrying = carrying;
        s.ai.npcs[g].meter = 0.0;
        s.ai.npcs[g].main = main_state::DEFAULT;
        s.ai.npcs[g].sub = sub::ONPOST;
        s.ai.npcs[g].head = 0.0;
        let mut ai = std::mem::take(&mut s.ai);
        ai.perceive(s, g, &[h], 1);
        let m = ai.npcs[g].meter;
        s.ai = ai;
        m
    };

    // Open ground (far from bushes): find a point not in any bush.
    let open = (100.0, 100.0);
    assert!(!s.is_in_bush(open, Some(bush.layer)));
    assert!(s.is_in_bush(bp, Some(bush.layer)));

    // Use a hero with V=100 (or boost Robin's standing score via distance 100 px where score≈0.96):
    // open idle: floor(2 * 0.96) = 1; bow stance (×2): floor(4 * 0.96) = 3; carry (×4): floor(8 * 0.96) = 7;
    // standing in bush (×0.25): floor(2 * 0.96 * 0.25) = 0 (vs 1 on open ground).
    let m_open = step_meter(&mut s, open, bush.layer, crate::anim::ids::STAND, None);
    let m_bush = step_meter(&mut s, bp, bush.layer, crate::anim::ids::STAND, None);
    let m_bow = step_meter(&mut s, open, bush.layer, crate::actions::ids::BOW_SHOOT, None);
    let m_carry = step_meter(&mut s, open, bush.layer, crate::anim::ids::STAND, Some(gs));
    assert!(m_open >= 1.0, "expected open idle meter >= 1, got {m_open}");
    assert!(m_bush < m_open, "standing in bush ({m_bush}) should build less suspicion than open ({m_open})");
    assert!(m_bow >= m_open * 2.0, "bow stance ({m_bow}) should be >= 2× idle ({m_open})");
    assert!(m_carry >= m_open * 4.0, "carrying ({m_carry}) should be >= 4× idle ({m_open})");
}

/// `Npc::known` forgets consumed/recycled pooled props and freed/woken comrades so guards notice
/// a second ale reusing the same sprite, a re-downed comrade, and a re-netted comrade.
#[test]
fn known_clears_for_recycled_items_and_renetted_redowned_comrades() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::{Hit, NpcState, Order};

    // 1. Recycled ale sprite: guard drinks ale #1, then notices & drinks ale #2 on the same sprite.
    let mut s = Scene::load(&gd, "H02_Not_EC").unwrap();
    let tuck = s
        .actions
        .heroes
        .keys()
        .copied()
        .find(|&h| s.sprites[h].label.starts_with("Friar Tuck"))
        .expect("Tuck");
    let g = (0..s.ai.npcs.len())
        .find(|&i| {
            let n = &s.ai.npcs[i];
            let sp = &s.sprites[n.sprite];
            n.role == Role::Guard
                && !sp.hidden
                && s.actions.npcs.get(&n.sprite).is_some_and(|x| x.ale_drunk > 0 && x.ale_drunk < 100)
                && sp.motion.as_deref().is_some_and(|m| m.layer == 0 && m.area.is_some())
                && {
                    let v = s.ai.view(&s, i);
                    let f = v.forward();
                    let gp = s.ai.pos(&s, i);
                    let pos = (gp.0 + 45.0 * f.0, gp.1 + 45.0 * f.1 / Y_STRETCH);
                    s.nav.as_ref().is_some_and(|nv| nv.locate(pos, Some(0)).is_some())
                        && v.sees_point(&s.ai.prisms, [pos.0, pos.1, 30.0]).is_some()
                }
        })
        .expect("open guard for ale");
    let gs = s.ai.npcs[g].sprite;
    lock_other_npcs(&mut s, &[g]);
    post_guard_here(&mut s, g);
    let f = s.ai.view(&s, g).forward();
    let gp = s.ai.pos(&s, g);
    let ale_pos = (gp.0 + 45.0 * f.0, gp.1 + 45.0 * f.1 / Y_STRETCH);
    s.sprites[tuck].hidden = true;
    // Place ale #1 on the first ale pool sprite.
    let ale_sprite = s.take_prop(crate::actions::items::Prop::Ale).expect("ale sprite");
    s.show_prop(ale_sprite, crate::actions::items::PROP_STAND, 0, ale_pos, 0.0, true);
    s.actions.items.ales.push(crate::actions::items::Placed { sprite: ale_sprite, pos: ale_pos, beggar_ignored: false });
    let mut t = 0u64;
    for _ in 0..400 {
        t += 1;
        s.step(t);
        if s.actions.items.ales.is_empty() && s.ai.npcs[g].main == main_state::DEFAULT {
            break;
        }
    }
    assert!(s.actions.items.ales.is_empty(), "guard did not drink ale #1");
    let drunk_after_1 = s.actions.npcs[&gs].drunk;
    assert!(drunk_after_1 > 0);
    assert!(!s.ai.npcs[g].known.contains(&ale_sprite), "consumed ale sprite stayed in known");

    // Place ale #2 reusing the exact same sprite index.
    let ale_sprite_2 = s.take_prop(crate::actions::items::Prop::Ale).expect("ale sprite 2");
    assert_eq!(ale_sprite_2, ale_sprite, "expected pool sprite reuse");
    s.show_prop(ale_sprite_2, crate::actions::items::PROP_STAND, 0, ale_pos, 0.0, true);
    s.actions.items.ales.push(crate::actions::items::Placed { sprite: ale_sprite_2, pos: ale_pos, beggar_ignored: false });
    for _ in 0..400 {
        t += 1;
        s.step(t);
        if s.actions.items.ales.is_empty() {
            break;
        }
    }
    assert!(s.actions.items.ales.is_empty(), "guard ignored recycled ale sprite");
    assert!(s.actions.npcs[&gs].drunk > drunk_after_1);

    // 2. Re-downed comrade: guard wakes comrade once, then notices and wakes him a second time.
    let mut s2 = Scene::load(&gd, "H01_Lin_VL").unwrap();
    s2.ai.prisms.clear();
    s2.ai.area_prism.clear();
    let g2 = find_open_melee_guard(&s2).expect("guard");
    let b2 = (0..s2.ai.npcs.len())
        .find(|&i| {
            i != g2
                && s2.ai.npcs[i].role == Role::Guard
                && !s2.sprites[s2.ai.npcs[i].sprite].hidden
                && s2.sprites[s2.ai.npcs[i].sprite].motion.as_deref().is_some_and(|m| m.area.is_some())
        })
        .expect("second guard");
    let (gs2, bs2) = (s2.ai.npcs[g2].sprite, s2.ai.npcs[b2].sprite);
    lock_other_npcs(&mut s2, &[g2]);
    post_guard_here(&mut s2, g2);
    // The seek-point route can lead far from the post; keep the heroes out of it.
    for h in s2.heroes() {
        s2.sprites[h].hidden = true;
    }
    let f2 = s2.ai.view(&s2, g2).forward();
    place_rel(&mut s2, bs2, gs2, 100.0, f2);
    let mut t2 = 0u64;
    for round in 1..=2 {
        s2.on_npc_hit(bs2, None, Hit { health: 0, ko: 1000 });
        assert!(matches!(s2.npc_state(bs2), Some(NpcState::KnockedOut { .. })));
        let mut woke = false;
        for _ in 0..10_000 {
            t2 += 1;
            s2.step(t2);
            if s2.npc_state(bs2) == Some(NpcState::Active) && s2.ai.npcs[g2].main == main_state::DEFAULT {
                woke = true;
                break;
            }
        }
        assert!(woke, "guard failed to wake comrade on round {round}");
        assert!(!s2.ai.npcs[g2].known.contains(&bs2), "woken comrade stayed in known after round {round}");
        // Stop and re-post guard facing the comrade for round 2.
        let bp2 = s2.feet_of(bs2);
        if let Some(m) = s2.sprites[gs2].motion.as_deref_mut() {
            m.path.clear();
            m.next = 0;
            m.dir = dir_from_vector(bp2.0 - m.pos.0, bp2.1 - m.pos.1);
        }
        post_guard_here(&mut s2, g2);
    }

    // 3. Re-netted comrade: guard frees netted comrade, then notices & frees him a second time.
    let mut s3 = Scene::load(&gd, "H02_Not_EC").unwrap();
    s3.ai.prisms.clear();
    s3.ai.area_prism.clear();
    let st = s3
        .actions
        .heroes
        .keys()
        .copied()
        .find(|&h| s3.sprites[h].label.starts_with("Stuteley"))
        .expect("Stuteley");
    let g3 = find_open_melee_guard(&s3).expect("guard");
    let b3 = (0..s3.ai.npcs.len())
        .find(|&i| {
            i != g3
                && s3.ai.npcs[i].role == Role::Guard
                && !s3.sprites[s3.ai.npcs[i].sprite].hidden
                && s3.actions.npcs.get(&s3.ai.npcs[i].sprite).is_some_and(|n| !n.armoured && !n.rider)
                && s3.sprites[s3.ai.npcs[i].sprite].motion.as_deref().is_some_and(|m| m.area.is_some())
        })
        .expect("second guard");
    let (gs3, bs3) = (s3.ai.npcs[g3].sprite, s3.ai.npcs[b3].sprite);
    lock_other_npcs(&mut s3, &[g3]);
    post_guard_here(&mut s3, g3);
    s3.sprites[st].hidden = true;
    let f3 = s3.ai.view(&s3, g3).forward();
    place_rel(&mut s3, bs3, gs3, 100.0, f3);
    place_rel(&mut s3, st, bs3, 120.0, (-f3.0, -f3.1));
    let mut t3 = 0u64;
    for round in 1..=2 {
        let bp = s3.feet_of(bs3);
        s3.order_at(st, Order::ThrowNet, bp).unwrap();
        let mut caught = false;
        let mut freed = false;
        for _ in 0..500 {
            t3 += 1;
            s3.step(t3);
            if s3.net_of(bs3).is_some() {
                caught = true;
            } else if caught && s3.ai.npcs[g3].main == main_state::DEFAULT {
                freed = true;
                break;
            }
        }
        assert!(caught && freed, "re-net round {round}: caught={caught} freed={freed}");
        assert!(!s3.ai.npcs[g3].known.contains(&bs3), "freed comrade stayed in known after round {round}");
        let bp3 = s3.feet_of(bs3);
        if let Some(m) = s3.sprites[gs3].motion.as_deref_mut() {
            m.path.clear();
            m.next = 0;
            m.dir = dir_from_vector(bp3.0 - m.pos.0, bp3.1 - m.pos.1);
        }
        post_guard_here(&mut s3, g3);
    }
}

/// Guards do not telepathically drink unreachable ales, take unreachable coins, or wake unreachable
/// bodies; civilians in `RUN_TO_ALERT_SOLDIERS` flee without overwriting disabled/locked/attacking guards.
#[test]
fn unreachable_item_body_checks_and_civilian_alert_guard() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::{Hit, NpcState};

    let mut s = Scene::load(&gd, "H02_Not_EC").unwrap();
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let g = find_open_melee_guard(&s).expect("guard");
    let gs = s.ai.npcs[g].sprite;
    lock_other_npcs(&mut s, &[g]);
    post_guard_here(&mut s, g);
    // Hide heroes so guard only runs item/body behaviour.
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    // An off-map coordinate with no nav path (far beyond 40 px).
    let far = (-9000.0f32, -9000.0f32);
    let mut t = 0u64;

    // 1. Unreachable ale: guard resumes instead of telepathically drinking it.
    let ale = s.take_prop(crate::actions::items::Prop::Ale).expect("ale");
    s.show_prop(ale, crate::actions::items::PROP_STAND, 0, far, 0.0, true);
    s.actions.items.ales.push(crate::actions::items::Placed { sprite: ale, pos: far, beggar_ignored: false });
    {
        let n = &mut s.ai.npcs[g];
        (n.main, n.sub, n.until, n.body, n.last_seen) = (main_state::WONDERING, sub::ALE_REACTIONTIME, 1, Some(ale), far);
    }
    for _ in 0..10 {
        t += 1;
        s.step(t);
    }
    assert_eq!(s.actions.npcs[&gs].drunk, 0, "guard drank unreachable ale telepathically");
    assert!(s.item_present(ale), "unreachable ale was consumed");
    assert_eq!(s.ai.npcs[g].main, main_state::DEFAULT);

    // 2. Unreachable coin: guard resumes instead of telepathically picking it up.
    let coin = s.take_prop(crate::actions::items::Prop::Coin).expect("coin");
    s.show_prop(coin, crate::actions::items::PROP_LYING, 0, far, 0.0, true);
    s.actions.items.coins.push(crate::actions::items::Placed { sprite: coin, pos: far, beggar_ignored: false });
    let money_before = s.actions.npcs[&gs].money;
    {
        let n = &mut s.ai.npcs[g];
        (n.main, n.sub, n.until, n.body, n.last_seen) = (main_state::WONDERING, sub::MONEY_REACTIONTIME, t + 1, Some(coin), far);
    }
    for _ in 0..10 {
        t += 1;
        s.step(t);
    }
    assert_eq!(s.actions.npcs[&gs].money, money_before, "guard took unreachable coin telepathically");
    assert!(s.item_present(coin), "unreachable coin was consumed");
    assert_eq!(s.ai.npcs[g].main, main_state::DEFAULT);

    // 3. Unreachable knocked-out body: guard resumes instead of telepathically waking it.
    let b = (0..s.ai.npcs.len())
        .find(|&i| i != g && s.ai.npcs[i].role == Role::Guard)
        .expect("second guard");
    let bs = s.ai.npcs[b].sprite;
    s.on_npc_hit(bs, None, Hit { health: 0, ko: 1000 });
    {
        let bm = s.sprites[bs].motion.as_deref_mut().unwrap();
        (bm.pos, bm.area) = (far, None);
        s.sprites[bs].pos = bm.feet();
    }
    {
        let n = &mut s.ai.npcs[g];
        (n.main, n.sub, n.until, n.body, n.last_seen) = (main_state::SEEKING, sub::BODY_REACTIONTIME, t + 1, Some(bs), far);
    }
    for _ in 0..20 {
        t += 1;
        s.step(t);
    }
    assert!(matches!(s.npc_state(bs), Some(NpcState::KnockedOut { .. })), "guard woke unreachable body telepathically");
    // The search spot cannot be reached either: it is skipped (`0x42cdc8`) and the guard goes back.
    assert_eq!(s.ai.npcs[g].main, main_state::DEFAULT);
    assert_eq!(s.ai.npcs[g].body, None);

    // 4. Civilian in RUN_TO_ALERT_SOLDIERS must not overwrite a target guard that became ATTACKING, locked, or disabled.
    let mut s2 = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let civ = (0..s2.ai.npcs.len())
        .find(|&i| s2.ai.npcs[i].role == Role::Civilian && !s2.sprites[s2.ai.npcs[i].sprite].hidden)
        .expect("civilian");
    let guard = (0..s2.ai.npcs.len())
        .find(|&i| s2.ai.npcs[i].role == Role::Guard && !s2.sprites[s2.ai.npcs[i].sprite].hidden)
        .expect("guard");
    let (cs, gs2) = (s2.ai.npcs[civ].sprite, s2.ai.npcs[guard].sprite);
    let hero0 = s2.heroes()[0];
    lock_other_npcs(&mut s2, &[civ, guard]);
    for h in s2.heroes() {
        s2.sprites[h].hidden = true;
    }
    // Place civilian right next to guard (< 50 px).
    let gp = s2.ai.pos(&s2, guard);
    let gl = s2.sprites[gs2].motion.as_deref().unwrap().layer;
    place_at(&mut s2, cs, (gp.0 + 10.0, gp.1), gl);
    let mut tc = 0u64;
    for case in 0..3 {
        // Reset civilian to RUN_TO_ALERT_SOLDIERS pointing at guard.
        {
            let cn = &mut s2.ai.npcs[civ];
            (cn.main, cn.sub, cn.until, cn.target, cn.last_seen) =
                (main_state::FLEEING, sub::RUN_TO_ALERT_SOLDIERS, u64::MAX, Some(gs2), (gp.0 + 100.0, gp.1));
        }
        // Reset guard to clean state, then put into the guarded condition.
        {
            let gn = &mut s2.ai.npcs[guard];
            (gn.locked, gn.locks, gn.main, gn.sub, gn.until) = (false, 0, main_state::DEFAULT, sub::ONPOST, u64::MAX);
            s2.actions.npcs.get_mut(&gs2).unwrap().state = NpcState::Active;
        }
        match case {
            0 => {
                // Guard already ATTACKING an active hero.
                s2.sprites[hero0].hidden = false;
                let hp = s2.feet_of(hero0);
                let gn = &mut s2.ai.npcs[guard];
                (gn.main, gn.sub, gn.target, gn.last_seen, gn.lost) =
                    (main_state::ATTACKING, sub::SWORDFIGHT, Some(hero0), hp, 0);
            }
            1 => {
                // Guard script-locked.
                s2.sprites[hero0].hidden = true;
                s2.ai.set_lock(gs2, LockOwner::Script, true);
                s2.ai.npcs[guard].sub = sub::SCRIPT_DRIVEN;
            }
            _ => {
                // Guard knocked out / disabled.
                s2.sprites[hero0].hidden = true;
                s2.on_npc_hit(gs2, None, Hit { health: 0, ko: 1000 });
            }
        }
        tc += 1;
        s2.step(tc);
        assert!(
            matches!(s2.ai.npcs[civ].sub, sub::RUN_TO_DOOR | sub::FLEEING_PANIC),
            "case {case}: civilian did not flee: {:#x}",
            s2.ai.npcs[civ].sub
        );
        assert_ne!(
            s2.ai.npcs[guard].sub,
            sub::SEEKING_COMBAT_ALERT_REACTIONTIME,
            "case {case}: civilian overwrote guard state"
        );
        if case == 0 {
            assert_eq!(s2.ai.npcs[guard].main, main_state::ATTACKING);
        }
    }
}

#[test]
fn ai_detours_around_script_repulsive_point() {
    let Some(gd) = test_game_data() else { return };
    let mut found = None;
    'outer: for m in ["H01_Lin_VL", "H02_Not_EC", "Emb01_FoA_EC"] {
        let Ok(s) = Scene::load(&gd, m) else { continue };
        let Some(nav) = s.nav.as_ref() else { continue };
        for g in 0..s.ai.npcs.len() {
            if s.ai.npcs[g].role != Role::Guard {
                continue;
            }
            let gs = s.ai.npcs[g].sprite;
            if s.sprites[gs].hidden {
                continue;
            }
            let Some(mtn) = s.sprites[gs].motion.as_deref() else { continue };
            let Some(ai_idx) = mtn.area else { continue };
            let Some(area) = nav.areas.get(ai_idx) else { continue };
            if area.lift != 0 || !area.point_free(mtn.pos, nav.half) {
                continue;
            }
            let start = mtn.pos;
            for (dx, dy) in [(140.0, 0.0), (0.0, 140.0), (-140.0, 0.0), (0.0, -140.0)] {
                let dest = (start.0 + dx, start.1 + dy);
                let mid = ((start.0 + dest.0) * 0.5, (start.1 + dest.1) * 0.5);
                if area.point_free(dest, nav.half) && area.segment_free(start, dest, nav.half) {
                    let perp = (-dy / 140.0, dx / 140.0);
                    let has_room = [-1.0f32, 1.0].into_iter().any(|side| {
                        let cand = (mid.0 + side * perp.0 * 46.0, mid.1 + side * perp.1 * 46.0);
                        area.point_free(cand, nav.half)
                            && area.segment_free(start, cand, nav.half)
                            && area.segment_free(cand, dest, nav.half)
                    });
                    if has_room {
                        found = Some((m, g, gs, start, dest, mid));
                        break 'outer;
                    }
                }
            }
        }
    }
    let (mission, g, gs, start, dest, mid) = found.expect("guard with open 140px segment for repulsive detour");
    let mut s = Scene::load(&gd, mission).unwrap();
    s.repulsive_points = vec![(mid, 30.0, 1.0, 0)];
    s.ai.npcs[g].main = main_state::DEFAULT;

    let mut ai = std::mem::take(&mut s.ai);
    assert!(ai.go(&mut s, g, dest, false), "detoured path should succeed");
    s.ai = ai;

    let path = &s.sprites[gs].motion.as_deref().unwrap().path;
    assert!(path.len() >= 3, "expected intermediate detour point around repulsor, got {path:?}");
    for pt in &path[1..path.len() - 1] {
        let d = (pt.pos.0 - mid.0).hypot(pt.pos.1 - mid.1);
        assert!(d >= 30.0, "detour point {pt:?} landed inside repulsor radius 30 (d={d:.1})");
    }

    // Combat charge (`ATTACKING`) ignores repulsive zones and takes the direct line.
    {
        let m = s.sprites[gs].motion.as_deref_mut().unwrap();
        m.pos = start;
        m.path.clear();
        m.next = 0;
        m.climb.transit = None;
    }
    s.ai.npcs[g].main = main_state::ATTACKING;
    let mut ai = std::mem::take(&mut s.ai);
    assert!(ai.go(&mut s, g, dest, true));
    s.ai = ai;
    let combat_path = &s.sprites[gs].motion.as_deref().unwrap().path;
    assert_eq!(combat_path.len(), 2, "ATTACKING NPC should ignore repulsor, got {combat_path:?}");
}

#[test]
fn dark_lit_zone_extends_night_sight_range() {
    use crate::formats::level::{DarkZone, Level};

    // Lamp curve `0x48e050..0x48e2ca` and blend towards the day range.
    assert_eq!(perception::lamp_light(9.0), 1.0);
    assert!((perception::lamp_light(60.0) - 0.75).abs() < 1e-5);
    assert_eq!(perception::lamp_light(111.0), 0.5);
    let mut lv = Level::default();
    lv.dark_zones.push(DarkZone { layer: 0, poly: vec![(0, 0), (40, 0), (40, 40), (0, 40)], modes: 4 });
    let reach = |x: f32, mode: u32, seen: bool| {
        let probes = [(x, 20.0), (x + 500.0, 20.0), (x - 500.0, 20.0)];
        perception::lit_effective_range(&probes, perception::lamps(&lv, mode, 0), |_| seen, 300.0, 400.0)
    };
    assert!((reach(20.0, 4, true) - 400.0).abs() < 1e-3);
    assert!((reach(80.0, 4, true) - 350.0).abs() < 1e-3);
    assert!((reach(140.0, 4, true) - 300.0).abs() < 1e-3);
    assert!((reach(20.0, 2, true) - 300.0).abs() < 1e-3, "lamp of another mode");
    assert!((reach(20.0, 4, false) - 300.0).abs() < 1e-3, "lamp behind a wall");
    assert!((perception::plane_reach(50.0, 30.0) - 40.0).abs() < 1e-4);
    assert_eq!(perception::plane_reach(5.0, 45.0), 0.0);

    // Real night mission with an active DARK zone (`S04_Der_EC` / `H05_Lin_EC`).
    let Some(gd) = test_game_data() else { return };
    let mut found = None;
    'search: for m in missions(&gd) {
        let Ok(s) = Scene::load(&gd, &m) else { continue };
        if s.mission.mode & 6 == 0 || s.level.dark_zones.is_empty() {
            continue;
        }
        let Some(nav) = s.nav.as_ref() else { continue };
        for g in 0..s.ai.npcs.len() {
            if s.ai.npcs[g].role != Role::Guard {
                continue;
            }
            let gs = s.ai.npcs[g].sprite;
            if s.sprites[gs].hidden {
                continue;
            }
            let Some(gm) = s.sprites[gs].motion.as_deref() else { continue };
            if gm.layer != 0 {
                continue;
            }
            for dz in &s.level.dark_zones {
                if dz.layer != gm.layer || dz.modes & s.mission.mode == 0 || dz.poly.is_empty() {
                    continue;
                }
                let n = dz.poly.len() as f32;
                let center = dz.poly.iter().fold((0.0f32, 0.0f32), |acc, &(x, y)| {
                    (acc.0 + x as f32 / n, acc.1 + y as f32 / n)
                });
                if !crate::formats::level::point_in_poly(&dz.poly, center.0, center.1) {
                    continue;
                }
                for dir in 0..16u8 {
                    let ang = f32::from(dir) * std::f32::consts::TAU / 16.0;
                    let (fx, fy) = (ang.sin(), -ang.cos());
                    // The lamp lies at the middle probe of the guard's cone (half the reach), the
                    // hero in the dark 340 ground px ahead of the guard.
                    let (gx, gy) = (center.0 - fx * 148.0, center.1 - fy * 148.0);
                    let h = (gx + fx * 340.0, gy + fy * 340.0 / Y_STRETCH);
                    let flat = |p: (f32, f32)| {
                        nav.locate(p, Some(gm.layer)).is_some_and(|a| !s.ai.area_prism.contains_key(&a))
                    };
                    let eye = [gx, gy, perception::EYE_STANDING];
                    if flat((gx, gy))
                        && flat(h)
                        && flat(center)
                        && perception::line_of_sight(&s.ai.prisms, eye, [h.0, h.1, perception::TARGET_HEIGHT])
                        && perception::line_of_sight(&s.ai.prisms, eye, [center.0, center.1, 0.1])
                    {
                        found = Some((m, g, gs, h, (gx, gy), dir));
                        break 'search;
                    }
                }
            }
        }
    }
    let (mission, g, gs, hero_pos, guard_pos, dir) =
        found.expect("night mission guard with a lamp in his cone and 340 px of clear view");
    let mut s = Scene::load(&gd, &mission).unwrap();
    let hero = s.heroes()[0];
    let guard_layer = s.sprites[gs].motion.as_deref().unwrap().layer;
    {
        let hm = s.sprites[hero].motion.as_deref_mut().unwrap();
        hm.pos = hero_pos;
        hm.area = s.nav.as_ref().unwrap().locate(hero_pos, Some(guard_layer));
        hm.layer = guard_layer;
        hm.crouched = false;
        s.sprites[hero].hidden = false;
    }
    {
        let gm = s.sprites[gs].motion.as_deref_mut().unwrap();
        gm.pos = guard_pos;
        gm.area = s.nav.as_ref().unwrap().locate(guard_pos, Some(guard_layer));
        gm.layer = guard_layer;
        gm.dir = dir;
    }
    s.ai.npcs[g].head = 0.0;
    s.ai.npcs[g].tracking = false;

    assert!(
        s.ai.visibility(&s, g, hero) > 0.0,
        "{mission}: a lamp in the cone lets the guard see 340 px away"
    );
    s.level.dark_zones.clear();
    assert_eq!(
        s.ai.visibility(&s, g, hero),
        0.0,
        "{mission}: guard at 340px should NOT see hero in unlit darkness (> 300px)"
    );
}

/// 1v1 sword duel with auto-continue melee (H01 Guard 109, sturdy): the sword-stance turn taking
/// (`FUN_0047dc00`) lets Robin answer every blow, so he KOs the guard instead of being stun-locked.
#[test]
fn auto_melee_duel_turn_taking_hero_wins() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::{ActionEvent, Order};
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let Some(g) = s.ai.npc_of(109).filter(|&g| s.ai.npcs[g].role == Role::Guard) else { return };
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes().into_iter().find(|&h| s.sprites[h].label.starts_with("RobinHood")).unwrap();
    lock_other_npcs(&mut s, &[g]);
    s.actions.auto_continue_melee = true;
    s.actions.npcs.get_mut(&gs).unwrap().health = 400;
    place_rel(&mut s, h, gs, 30.0, (1.0, 0.0));
    s.order_action(h, Order::Sword, gs).unwrap();
    let (mut by_hero, mut by_guard, mut ko) = (0, 0, false);
    for t in 1..=1500 {
        s.step(t);
        for e in s.drain_action_events() {
            match e {
                ActionEvent::Strike { by, target, .. } if by == h && target == gs => by_hero += 1,
                ActionEvent::Strike { by, target, .. } if by == gs && target == h => by_guard += 1,
                ActionEvent::KnockedOut { target, .. } | ActionEvent::Died { target, .. } if target == gs => ko = true,
                _ => {}
            }
        }
        if ko || s.hero_down(h) {
            break;
        }
    }
    assert!(ko && !s.hero_down(h), "duel lost: hero strikes {by_hero}, guard strikes {by_guard}");
    assert!(by_hero > by_guard, "no turn taking: hero {by_hero} vs guard {by_guard}");
}

/// H01: a guard on the raised walkway sees a knocked-out comrade 120 px away, walks over, wakes him
/// and searches. The guard stands west of the body: due east, the sight line runs 0.8 px inside the
/// corner of wall prism 289, and `FUN_004f0230` (no chord tolerance) blocks that graze too [bin].
#[test]
fn guard_sees_body_on_raised_walkway_and_wakes_it() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::Order;
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let (Some(b), Some(g)) = (s.ai.npc_of(109), s.ai.npc_of(115)) else { return };
    let (bs, gs) = (109, 115);
    lock_other_npcs(&mut s, &[b, g]);
    let h = s.heroes().into_iter().find(|&h| s.sprites[h].label.starts_with("RobinHood")).unwrap();
    place_rel(&mut s, h, bs, 30.0, (1.0, 0.0));
    s.order_action(h, Order::Punch, bs).unwrap();
    let mut t = 0;
    while t < 200 && !s.is_down(bs) {
        t += 1;
        s.step(t);
    }
    assert!(s.is_down(bs), "punch did not knock the guard out");
    s.ai.npcs[b].locked = true;
    s.ai.npcs[b].locks = LockOwner::Script as u8;
    place_rel(&mut s, gs, bs, 120.0, (-1.0, 0.0));
    s.sprites[gs].motion.as_deref_mut().unwrap().dir = 4;
    post_guard_here(&mut s, g);
    place_rel(&mut s, h, bs, 400.0, (-1.0, 0.0));
    let (mut seen, mut woke) = (false, false);
    for _ in 0..400 {
        t += 1;
        s.step(t);
        seen |= s.ai.npcs[g].body == Some(bs);
        woke |= s.ai.npcs[g].sub == sub::AWAKENING_SLEEPER;
        if woke {
            break;
        }
    }
    assert!(seen, "guard never noticed the body");
    assert!(woke, "guard did not go and wake the body: sub {}", sub::name(s.ai.npcs[g].sub));
}

/// H07: `SetInvisible(Robin, 1)` in `InitializePCs` hides him from the AI's sight (`FUN_00488f60`).
#[test]
fn script_invisible_hero_is_not_seen() {
    let Some(gd) = test_game_data() else { return };
    let Ok(mut s) = Scene::load(&gd, "H01_Lin_VL") else { return };
    let g = find_open_melee_guard(&s).expect("melee guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    stand(&mut s, h);
    lock_other_npcs(&mut s, &[g]);
    post_guard_here(&mut s, g);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, h, gs, 100.0, f);
    s.ai.set_invisible(h, true);
    for t in 1..=200 {
        s.step(t);
    }
    assert!(s.ai.npcs[g].main < ATTACKING && s.ai.npcs[g].meter == 0.0, "invisible hero was seen");
    s.ai.set_invisible(h, false);
    for t in 201..=600 {
        s.step(t);
    }
    assert!(s.ai.npcs[g].main >= SEEKING, "visible hero was not seen");
}

/// EmbTut ("debut"): a free merry man (SDMD) and a free guard in sight of each other fight
/// (`FUN_00488f60` kind 0: other-side soldier-type humans are seen like PCs).
#[test]
fn merry_man_and_guard_fight_each_other() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::ActionEvent;
    let Ok(mut s) = Scene::load(&gd, "EmbTut_FoC_EC") else { return };
    let Some(m) = (0..s.ai.npcs.len()).find(|&k| s.ai.npcs[k].role == Role::Friendly && !s.ai.npcs[k].ranged && !s.usable_strikes(s.ai.npcs[k].sprite).is_empty()) else { return };
    let Some(g) = find_open_melee_guard(&s).or_else(|| (0..s.ai.npcs.len()).find(|&k| s.ai.npcs[k].role == Role::Guard && !s.ai.npcs[k].ranged)) else { return };
    let (ms, gs) = (s.ai.npcs[m].sprite, s.ai.npcs[g].sprite);
    lock_other_npcs(&mut s, &[m, g]);
    for k in [m, g] {
        let n = &mut s.ai.npcs[k];
        (n.locked, n.locks) = (false, 0);
        s.sprites[n.sprite].hidden = false;
    }
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    post_guard_here(&mut s, g);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, ms, gs, 120.0, f);
    post_guard_here(&mut s, m);
    let (mut by_m, mut by_g) = (0, 0);
    for t in 1..=800 {
        s.step(t);
        for e in s.drain_action_events() {
            if let ActionEvent::Strike { by, target, .. } = e {
                by_m += usize::from(by == ms && target == gs);
                by_g += usize::from(by == gs && target == ms);
            }
        }
        if std::env::var("MMDBG").is_ok() && t % 10 == 0 { eprintln!("t={t} g anim={} m anim={} gst={:?} gsub={} mko={} gko={}", s.sprites[gs].anim, s.sprites[ms].anim, s.actions.npcs[&gs].state, sub::name(s.ai.npcs[g].sub), s.actions.npcs[&ms].ko_meter, s.actions.npcs[&gs].ko_meter); }
        if by_m > 0 && by_g > 0 && std::env::var("MMDBG").is_err() {
            break;
        }
    }
    assert!(by_m > 0 && by_g > 0, "no fight: merry man strikes {by_m}, guard strikes {by_g}; m {:?}/{} g {:?}/{}", s.ai.npcs[m].target, sub::name(s.ai.npcs[m].sub), s.ai.npcs[g].target, sub::name(s.ai.npcs[g].sub));
}

/// Script `SetPatrolPath` (H01: shooting a straw target re-routes the soldiers away): the guard
/// leaves its post/route and walks the new RAIL.
#[test]
fn set_patrol_path_reroutes_guard() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    s.ai.perception = false;
    // A guard and a different rail whose nearest waypoint is far enough to see the walk, and which
    // he can reach: gates locked for soldiers (`+0x8d`) cut some rails off.
    let nav = s.nav.clone().unwrap();
    let (g, p) = (0..s.ai.npcs.len())
        .filter(|&k| {
            let n = &s.ai.npcs[k];
            n.role == Role::Guard && !n.locked && !s.sprites[n.sprite].hidden
        })
        .find_map(|k| {
            let gs = s.ai.npcs[k].sprite;
            let m = s.sprites[gs].motion.as_deref()?;
            let (area, here) = (m.area?, s.ai.pos(&s, k));
            let caps = crate::nav::Caps::npc(s.door_user_of(gs));
            (0..s.ai.rails.len())
                .filter(|&p| Some(p) != s.ai.npcs[k].path && s.ai.rails[p].len() >= 2)
                .find(|&p| {
                    let near = s.ai.rails[p].iter().min_by(|a, b| dist(a.pos, here).total_cmp(&dist(b.pos, here))).unwrap();
                    dist(near.pos, here) > 150.0
                        && nav
                            .resolve(near.pos, Some(near.layer), 48)
                            .and_then(|(a, q)| nav.find_path_caps(area, m.pos, a, q, caps))
                            .is_some()
                })
                .map(|p| (k, p))
        })
        .expect("a guard with a rail he can reach");
    let gs = s.ai.npcs[g].sprite;
    let here = s.ai.pos(&s, g);
    let mut ai = std::mem::take(&mut s.ai);
    assert!(ai.set_patrol_path(&s, gs, p));
    s.ai = ai;
    let d0 = s.ai.rails[p].iter().map(|w| dist(w.pos, here)).fold(f32::MAX, f32::min);
    for t in 1..=400 {
        s.step(t);
    }
    let now = s.ai.pos(&s, g);
    let d1 = s.ai.rails[p].iter().map(|w| dist(w.pos, now)).fold(f32::MAX, f32::min);
    assert_eq!(s.ai.npcs[g].path, Some(p));
    assert!(d1 < d0 - 50.0, "guard did not head for the new path: {d0} -> {d1}");
}

/// First body sighting calls nearby guards within radius 100 (`FUN_00439cb0(body_pos, 100)` ->
/// `CALL-LOOKTHERE` -> `WONDERING_WATCHING` for 100 ticks), and post-body search lasts 666 ticks.
#[test]
fn body_sighting_calls_nearby_guards_and_searches_666_ticks() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::Hit;
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("guard A");
    let others: Vec<usize> = (0..s.ai.npcs.len())
        .filter(|&i| {
            i != g
                && s.ai.npcs[i].role == Role::Guard
                && !s.sprites[s.ai.npcs[i].sprite].hidden
                && s.sprites[s.ai.npcs[i].sprite]
                    .motion
                    .as_deref()
                    .is_some_and(|m| m.area.is_some())
        })
        .take(3)
        .collect();
    assert!(others.len() >= 3, "need 3 extra guards");
    let (body_i, near_i, far_i) = (others[0], others[1], others[2]);
    let (gs, bs, ns, fs) = (
        s.ai.npcs[g].sprite,
        s.ai.npcs[body_i].sprite,
        s.ai.npcs[near_i].sprite,
        s.ai.npcs[far_i].sprite,
    );
    lock_other_npcs(&mut s, &[g, near_i, far_i]);
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    post_guard_here(&mut s, g);
    let f = s.ai.view(&s, g).forward();
    let back = (-f.0, -f.1);
    let side = (-f.1, f.0);
    // Body 90 px in front of Guard A; Guard B 60 px behind Guard A (within 100 px, facing away);
    // Guard C 160 px to the side (beyond 100 px, facing away).
    place_rel(&mut s, bs, gs, 90.0, f);
    place_rel(&mut s, ns, gs, 60.0, back);
    place_rel(&mut s, fs, gs, 160.0, side);
    post_guard_here(&mut s, near_i);
    post_guard_here(&mut s, far_i);
    // Face B and C away from the body so neither sees the body directly before A's call.
    let away_dir = crate::anim::dir_from_vector(back.0, back.1);
    for (idx, sp) in [(near_i, ns), (far_i, fs)] {
        if let Some(m) = s.sprites[sp].motion.as_deref_mut() {
            m.dir = away_dir;
        }
        s.ai.npcs[idx].home.1 = away_dir;
    }
    // Kill the body so Guard A does LOOKING_DEAD_BODY -> post-body search without waking it.
    s.on_npc_hit(bs, None, Hit { health: 500, ko: 0 });

    let mut t = 0u64;
    let mut saw_body_tick = None;
    for _ in 0..80 {
        t += 1;
        s.step(t);
        if s.ai.npcs[g].sub == sub::BODY_REACTIONTIME {
            saw_body_tick = Some(t);
            break;
        }
    }
    assert!(saw_body_tick.is_some(), "guard A never saw body");
    // Guard B (60 px < 100) received CALL-LOOKTHERE -> WONDERING_WATCHING for 100 ticks.
    assert_eq!(s.ai.npcs[near_i].main, main_state::WONDERING);
    assert_eq!(s.ai.npcs[near_i].sub, sub::WONDERING_WATCHING);
    // Guard C (160 px > 100) was outside the 100 px first-sighting call radius.
    assert_eq!(s.ai.npcs[far_i].main, main_state::DEFAULT);

    // Lock B & C now so only Guard A's post-body search runs cleanly.
    s.ai.set_lock(ns, LockOwner::Script, true);
    s.ai.set_lock(fs, LockOwner::Script, true);

    // Wait for Guard A to reach and inspect the dead body, then enter the post-body `RHSeekPoint` search.
    let mut search_start = None;
    let mut inspected = false;
    for _ in 0..300 {
        t += 1;
        s.step(t);
        if s.ai.npcs[g].sub == sub::LOOKING_DEAD_BODY {
            inspected = true;
        } else if inspected && s.ai.npcs[g].main == main_state::SEEKING && s.ai.npcs[g].body.is_none() {
            search_start = Some(t);
            break;
        }
    }
    let start = search_start.expect("guard A never started post-body search");
    assert!(
        s.ai.seek_queue_of(gs).is_some_and(|q| !q.is_empty()),
        "post-body search should queue RHSeekPoint steps"
    );
    // Guard A visits the queued seek points with 20-tick look pauses and eventually resumes DEFAULT.
    let mut saw_watching = false;
    let mut saw_side_look = false;
    let mut resumed_at = None;
    for _ in 0..5000 {
        t += 1;
        s.step(t);
        if s.ai.npcs[g].sub == sub::SEEKPOINT_WATCHING {
            saw_watching = true;
        }
        if s.ai.npcs[g].sub == sub::SEEKPOINT_LOOKING_LEFT_OR_RIGHT {
            saw_side_look = true;
        }
        if s.ai.npcs[g].main == main_state::DEFAULT {
            resumed_at = Some(t - start);
            break;
        }
    }
    assert!(saw_watching, "guard A never paused in SEEKPOINT_WATCHING");
    assert!(saw_side_look, "guard A never glanced in SEEKPOINT_LOOKING_LEFT_OR_RIGHT");
    let elapsed = resumed_at.expect("guard A never resumed after RHSeekPoint search");
    assert!(elapsed >= SEEK_LOOK_TICKS * 2, "search resumed too quickly at {elapsed} ticks");
}

/// `HIRN/HOLE` → `RHSeekPoint` (`FUN_0043a220` / `FUN_0043d530`):
/// - shipped mission `H01_Lin_VL` parses `HOLE` records and merges them within 10 px (`0x522070`);
/// - `start_seek_search` walks level `RHSeekPoint`s within 300 px with 20-tick look pauses;
/// - when no level `RHSeekPoint`s lie within 300 px, it falls back to a 4-way look at the search spot.
#[test]
fn seek_points_walk_level_hole_points_and_fallback_when_none() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    assert_eq!(s.mission.seek_points.len(), 95, "H01_Lin_VL HOLE record count");
    assert_eq!(s.ai.seek_points.len(), 42, "H01_Lin_VL merged RHSeekPoint count");

    let g = find_open_melee_guard(&s).expect("melee guard");
    let gs = s.ai.npcs[g].sprite;
    lock_other_npcs(&mut s, &[g]);
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    post_guard_here(&mut s, g);

    // Pick a level RHSeekPoint cluster on layer 0 and place the guard right at it.
    let anchor = s
        .ai
        .seek_points
        .iter()
        .find(|sp| sp.layer == 0 && !sp.dirs.is_empty())
        .expect("layer-0 seek point")
        .clone();
    {
        let m = s.sprites[gs].motion.as_deref_mut().unwrap();
        m.pos = anchor.pos;
        m.layer = anchor.layer;
        m.area = s.nav.as_ref().and_then(|nv| nv.resolve(anchor.pos, Some(anchor.layer), 48).map(|r| r.0));
        m.path.clear();
        m.next = 0;
        s.sprites[gs].pos = m.feet();
    }
    s.ai.npcs[g].home.0 = anchor.pos;

    let mut ai = std::mem::take(&mut s.ai);
    ai.start_seek_search(&mut s, g, anchor.pos, BODY_SEARCH_RADIUS, 0);
    s.ai = ai;
    let queued = s.ai.seek_queue_of(gs).expect("level seek queue").len();
    assert!(queued >= 1, "expected at least one level RHSeekPoint within 300 px");
    // Verify 20-tick look pause (`SEEK_LOOK_TICKS = 20`) on SEEKPOINT_WATCHING.
    assert_eq!(s.ai.npcs[g].sub, sub::SEEKPOINT_WATCHING);
    assert_eq!(s.ai.npcs[g].until, SEEK_LOOK_TICKS);

    let mut t = 0u64;
    let mut visited_watching = 0usize;
    let mut prev_sub = s.ai.npcs[g].sub;
    let mut resumed = false;
    for _ in 0..2000 {
        t += 1;
        s.step(t);
        let cur_sub = s.ai.npcs[g].sub;
        if cur_sub == sub::SEEKPOINT_WATCHING && prev_sub != sub::SEEKPOINT_WATCHING {
            visited_watching += 1;
        }
        prev_sub = cur_sub;
        if s.ai.npcs[g].main == main_state::DEFAULT {
            resumed = true;
            break;
        }
    }
    assert!(resumed, "guard never resumed after walking level RHSeekPoints");
    assert!(visited_watching >= 1, "guard should look at queued seek-point directions");

    // 4-way fallback (`0x521d50`) when no level RHSeekPoint lies within 300 px.
    s.ai.seek_points.clear();
    let here = s.feet_of(gs);
    let mut ai = std::mem::take(&mut s.ai);
    ai.start_seek_search(&mut s, g, here, BODY_SEARCH_RADIUS, t);
    s.ai = ai;
    // Only the look at the search spot is queued; its first direction is already active.
    let q = s.ai.seek_queue_of(gs).expect("fallback queue");
    assert_eq!(q.len(), 1);
    let st = q.front().unwrap();
    assert_eq!(st.point, None);
    assert!(SEEK_FALLBACK_DIRS.iter().any(|d| d.len() > st.dirs.len() && st.dirs.iter().all(|x| d.contains(x))));
    assert_eq!(s.ai.npcs[g].sub, sub::SEEKPOINT_WATCHING);
    assert_eq!(s.ai.npcs[g].until, t + SEEK_LOOK_TICKS);
    let mut fallback_resumed = false;
    for _ in 0..300 {
        t += 1;
        s.step(t);
        if s.ai.npcs[g].main == main_state::DEFAULT {
            fallback_resumed = true;
            break;
        }
    }
    assert!(fallback_resumed, "4-way fallback search should finish cleanly and resume DEFAULT");
}

/// Exhaustion visuals (`RHtitbit.cpp` type 2 → `PICC 0x0d`), `EVENT-ADVERSARY-WEAK` (`0x38`),
/// AI reaction (`FUN_0042c9c0` `0x42df51` → `FUN_0043db20(1)`), and combat bark (`0x09` / `0x70`).
#[test]
fn exhaustion_titbit_and_adversary_weak_reaction_and_bark() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::Order;
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("melee guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    lock_other_npcs(&mut s, &[g]);
    post_guard_here(&mut s, g);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, h, gs, 32.0, f);
    s.actions.npcs.get_mut(&gs).unwrap().health = 500;
    s.actions.npcs.get_mut(&gs).unwrap().ko_scale = 500;
    let hp = s.feet_of(h);
    {
        let n = &mut s.ai.npcs[g];
        (n.main, n.sub, n.target, n.last_seen, n.lost, n.next_act) =
            (main_state::ATTACKING, sub::SWORDFIGHT, Some(h), hp, 0, 500);
    }
    s.ai.turn_wait.insert(gs, 500);

    let mut trig = crate::audio::triggers::GameplayAudio::new(&gd, &s);
    s.set_melee_fatigue(h, crate::actions::sword::FATIGUE_LIMIT - 1);
    assert!(s.order_action(h, Order::Sword, gs).is_ok());

    let mut t = 0u64;
    let mut saw_titbit = false;
    let mut saw_weak_event = false;
    for _ in 0..80 {
        t += 1;
        s.step(t);
        let aev = s.drain_action_events();
        trig.observe_tick(&s, t, &aev);
        if s.is_exhausted(h) {
            let targets = crate::render::exhausted_titbit_targets(&s);
            assert!(targets.contains(&h), "exhausted hero should be in titbit 2 target list");
            assert_eq!(crate::render::EXHAUSTED_TITBIT_PICC, 0x0d);
            saw_titbit = true;
        }
        if s.ai.events.iter().any(|e| matches!(e, AiEvent::AdversaryWeak { npc, target } if *npc == gs && *target == h)) {
            saw_weak_event = true;
            assert!(!s.ai.turn_wait.contains_key(&gs), "EVENT-ADVERSARY-WEAK should clear turn_wait");
            assert!(s.ai.npcs[g].next_act <= t + 25, "EVENT-ADVERSARY-WEAK should clear strike cooldown");
            break;
        }
    }
    assert!(saw_titbit, "exhausted fighter should show titbit 2");
    assert!(saw_weak_event, "guard should receive EVENT-ADVERSARY-WEAK (0x38)");
    assert!(trig.pending_count() > 0, "EVENT-ADVERSARY-WEAK should queue a guard attack bark");
}

/// Paying a beggar (`Scene::beggar_paid` + `BeggarEvent::Paid`) plays `BEGGAR_THANKS_ANIM` (265)
/// facing the hero and returns the beggar to its idle anim on completion.
#[test]
fn beggar_paid_plays_anim_265_and_returns_to_idle() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H12_Not_MP").unwrap();
    let beggar = s.world.beggars.beggars.first().expect("H12 beggar").sprite;
    let h = s
        .heroes()
        .into_iter()
        .find(|&hi| s.actions.heroes.get(&hi).and_then(|x| x.stats.as_ref()).is_some_and(|st| st.named))
        .expect("named hero");
    s.ai.enabled = true;
    s.ai.perception = false;
    // Place hero right next to the beggar and give enough gold.
    let bp = s.feet_of(beggar);
    {
        let m = s.sprites[h].motion.as_deref_mut().unwrap();
        m.pos = (bp.0 + 24.0, bp.1);
        m.path.clear();
        m.next = 0;
        s.sprites[h].pos = m.feet();
    }
    s.actions.purse = 200;
    // H12 beggars sit: no anim 3, idle is anim 0.
    let idle = s.sprites[beggar].anim;
    assert!(!crate::anim::AnimTable::new(s.sprites[beggar].object()).has(crate::anim::ids::STAND));
    s.beggar_paid(h, beggar);
    assert!(
        s.world
            .beggars
            .events
            .iter()
            .any(|e| matches!(e, crate::world::BeggarEvent::Paid { hero, beggar: b, .. } if *hero == h && *b == beggar))
    );
    let mut t = 0u64;
    let mut saw_265 = false;
    let mut returned_idle = false;
    for _ in 0..150 {
        t += 1;
        s.step(t);
        if s.sprites[beggar].anim == crate::world::BEGGAR_THANKS_ANIM {
            saw_265 = true;
        } else if saw_265 && !s.npc_busy(beggar) && s.sprites[beggar].anim == idle {
            returned_idle = true;
            break;
        }
    }
    assert!(saw_265, "paid beggar should play anim 265");
    assert!(returned_idle, "beggar should return to its idle anim {idle} after anim 265");
}

/// Turn taking (`FUN_0047dc00` + `0x481d93`): an exhausted opponent immediately yields the turn back
/// to the soldier without waiting on a fixed timeout.
#[test]
fn melee_turn_taking_reclaims_turn_on_exhausted_opponent() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::{ActionEvent, Order};
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("melee guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    lock_other_npcs(&mut s, &[g]);
    post_guard_here(&mut s, g);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, h, gs, 32.0, f);
    // Arm mutual melee lock via an actual sword order, then exhaust Robin on strike completion.
    s.actions.npcs.get_mut(&gs).unwrap().health = 500;
    s.actions.npcs.get_mut(&gs).unwrap().ko_scale = 500;
    s.set_melee_fatigue(h, crate::actions::sword::FATIGUE_LIMIT - 1);
    assert!(s.order_action(h, Order::Sword, gs).is_ok());
    let mut t = 0u64;
    for _ in 0..80 {
        t += 1;
        s.step(t);
        if s.is_exhausted(h) {
            break;
        }
    }
    assert!(s.is_exhausted(h), "hero should be exhausted after completing sword strike");
    assert_eq!(s.hero_melee_target(h), Some(gs));
    // Give guard a pending turn wait: seeing Robin exhausted clears it immediately (`0x481d93`).
    let hp = s.feet_of(h);
    {
        let n = &mut s.ai.npcs[g];
        (n.main, n.sub, n.target, n.last_seen, n.lost, n.next_act) =
            (main_state::ATTACKING, sub::SWORDFIGHT, Some(h), hp, 0, 0);
    }
    s.ai.turn_wait.insert(gs, t + 500);
    let mut guard_struck = false;
    for _ in 0..40 {
        t += 1;
        s.step(t);
        if s.drain_action_events()
            .iter()
            .any(|e| matches!(e, ActionEvent::Strike { by, target, .. } if *by == gs && *target == h))
        {
            guard_struck = true;
            break;
        }
    }
    assert!(guard_struck, "guard did not reclaim turn immediately against exhausted hero");
}

/// `FUN_00522330(0x32)` / `FUN_005222e0`: a visit halves a seek point's availability, a second
/// visit hits the 10000-tick cap (0 %), and it recovers linearly to 100 %.
#[test]
fn seek_point_availability_decays_on_visit_and_recovers() {
    let mut sp = SeekPoint { pos: (0.0, 0.0), area: 0, layer: 0, dirs: vec![0], busy: 0, taken: false };
    assert_eq!(sp.availability(100), 100);
    sp.visit(100);
    assert_eq!(sp.busy, 5100);
    assert_eq!(sp.availability(100), 50);
    sp.visit(100);
    assert_eq!(sp.busy, 10_100);
    assert_eq!(sp.availability(100), 0);
    assert_eq!(sp.availability(5100), 50);
    assert_eq!(sp.availability(10_100), 100);
}

/// P2-1 regression: a searcher who dies, is knocked out, or enters a script lock must release its
/// `RHSeekPoint` `taken` reservation and drop its seek queue so other guards can search that point.
#[test]
fn seek_point_reservation_released_on_death_ko_and_script_lock() {
    let Some(gd) = test_game_data() else { return };

    let start_search = |s: &mut Scene| -> (usize, usize) {
        s.ai.enabled = true;
        s.ai.perception = false;
        let g = (0..s.ai.npcs.len())
            .find(|&idx| {
                s.ai.npcs[idx].role == Role::Guard
                    && !s.sprites[s.ai.npcs[idx].sprite].hidden
                    && s.ai.seek_points.iter().any(|sp| {
                        let p = s.feet_of(s.ai.npcs[idx].sprite);
                        (sp.pos.0 - p.0).hypot(sp.pos.1 - p.1) < 350.0
                    })
            })
            .expect("guard near a seek point in H04");
        let gs = s.ai.npcs[g].sprite;
        lock_other_npcs(s, &[g]);
        let at = s.feet_of(gs);
        let mut ai = std::mem::take(&mut s.ai);
        ai.start_seek_search(s, g, at, BODY_SEARCH_RADIUS, 1);
        s.ai = ai;
        let sp_idx = s
            .ai
            .seek_queue_of(gs)
            .and_then(|q| q.front())
            .filter(|step| step.active)
            .and_then(|step| step.point)
            .expect("guard reserved a level seek point");
        assert!(s.ai.seek_points[sp_idx].taken);
        (gs, sp_idx)
    };

    // 1. Killing the searcher frees the seek point.
    {
        let mut s = Scene::load(&gd, "H04_Lei_VL").unwrap();
        let (gs, sp_idx) = start_search(&mut s);
        s.on_npc_hit(gs, None, crate::actions::Hit { health: 10_000, ko: 0 });
        s.step(2);
        assert_eq!(s.npc_state(gs), Some(crate::actions::NpcState::Dead));
        assert!(!s.ai.seek_points[sp_idx].taken, "dead searcher leaked seek point {sp_idx}");
        assert!(s.ai.seek_queue_of(gs).is_none(), "dead searcher kept seek queue");
    }

    // 2. Knocking out the searcher frees the seek point.
    {
        let mut s = Scene::load(&gd, "H04_Lei_VL").unwrap();
        let (gs, sp_idx) = start_search(&mut s);
        s.on_npc_hit(gs, None, crate::actions::Hit { health: 0, ko: 1000 });
        s.step(2);
        assert!(matches!(s.npc_state(gs), Some(crate::actions::NpcState::KnockedOut { .. })));
        assert!(!s.ai.seek_points[sp_idx].taken, "KO'd searcher leaked seek point {sp_idx}");
        assert!(s.ai.seek_queue_of(gs).is_none(), "KO'd searcher kept seek queue");
    }

    // 3. Script-locking the searcher into SCRIPT_DRIVEN frees the seek point.
    {
        let mut s = Scene::load(&gd, "H04_Lei_VL").unwrap();
        let (gs, sp_idx) = start_search(&mut s);
        s.ai.set_locked(gs, true);
        s.step(2);
        assert!(!s.ai.seek_points[sp_idx].taken, "script-locked searcher leaked seek point {sp_idx}");
        assert!(s.ai.seek_queue_of(gs).is_none(), "script-locked searcher kept seek queue");
    }
}

/// `FUN_0043a220` quick-search mode (flag 8) and end-of-search bark `0x2d` (`FUN_0043d530`):
/// - flag 8 shrinks the candidate count via `lo + 50 * (hi - lo) / 100` (`lo = floor(n * 0.1)`);
/// - flag 8 clears when nearest candidate availability `< 90` or a nearby searcher (`0x49..=0x51`)
///   within 500 px already holds flag 8;
/// - normal search (`(flags & 0x18) == 0`) emits `AiEvent::SearchNothingFound` (`0x2d`) on finish
///   and queues `npc_sit::SD_RETURN_POST` in `GameplayAudio`; quick search suppresses it.
#[test]
fn seek_quick_search_shrinks_clears_and_controls_nothing_found_bark() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H04_Lei_VL").unwrap();
    s.ai.enabled = true;
    s.ai.perception = false;

    // Pick a guard with at least 4 seek points within 350 px so quick-search shrinking is visible.
    let g = (0..s.ai.npcs.len())
        .find(|&idx| {
            if s.ai.npcs[idx].role != Role::Guard || s.sprites[s.ai.npcs[idx].sprite].hidden {
                return false;
            }
            let p = s.feet_of(s.ai.npcs[idx].sprite);
            s.ai.seek_points
                .iter()
                .filter(|sp| (sp.pos.0 - p.0).hypot(sp.pos.1 - p.1) <= 350.0)
                .count()
                >= 4
        })
        .expect("guard surrounded by >= 4 seek points in H04");
    let gs = s.ai.npcs[g].sprite;
    let at = s.feet_of(gs);
    lock_other_npcs(&mut s, &[g]);

    // 1. Compare normal vs quick search queue length from the same point.
    let mut ai = std::mem::take(&mut s.ai);
    ai.start_seek_search_with_flags(&mut s, g, at, 350.0, SEEK_FLAG_DEFAULT, 10);
    let normal_len = ai.seek_queue_of(gs).map_or(0, |q| q.len());
    assert_eq!(ai.seek_flags_of(gs), Some(SEEK_FLAG_DEFAULT));
    ai.release_seek_sprite(gs);
    for sp in &mut ai.seek_points {
        sp.busy = 0;
        sp.taken = false;
    }
    ai.start_seek_search_with_flags(&mut s, g, at, 350.0, SEEK_FLAG_QUICK_DEFAULT, 10);
    let quick_len = ai.seek_queue_of(gs).map_or(0, |q| q.len());
    assert_eq!(ai.seek_flags_of(gs), Some(SEEK_FLAG_QUICK_DEFAULT));
    assert!(
        normal_len >= 4 && quick_len < normal_len,
        "quick search should shrink target count (normal={normal_len}, quick={quick_len})"
    );

    // 2. Nearest seek point availability < 90 (`0x43a807`) clears flag 8.
    let nearest_sp = ai.seek_queue_of(gs).and_then(|q| q.front()).and_then(|st| st.point).unwrap();
    ai.release_seek_sprite(gs);
    for sp in &mut ai.seek_points {
        sp.busy = 0;
        sp.taken = false;
    }
    ai.seek_points[nearest_sp].visit(10); // availability(10) = 50 < 90
    ai.start_seek_search_with_flags(&mut s, g, at, 350.0, SEEK_FLAG_QUICK_DEFAULT, 10);
    assert_eq!(
        ai.seek_flags_of(gs).unwrap_or(0) & SEEK_FLAG_QUICK,
        0,
        "low availability on nearest seek point must clear quick flag 8"
    );

    // 3. Peer within 500 px in seek substate holding flag 8 (`0x43a957`) clears flag 8.
    ai.release_seek_sprite(gs);
    for sp in &mut ai.seek_points {
        sp.busy = 0;
        sp.taken = false;
    }
    let peer = (0..ai.npcs.len())
        .find(|&idx| {
            idx != g
                && ai.npcs[idx].role == Role::Guard
                && !s.sprites[ai.npcs[idx].sprite].hidden
                && dist(at, s.feet_of(ai.npcs[idx].sprite)) <= 500.0
        })
        .expect("nearby peer guard in H04");
    let ps = ai.npcs[peer].sprite;
    ai.npcs[peer].main = main_state::SEEKING;
    ai.npcs[peer].sub = sub::SEEKPOINT;
    ai.seek_flags.insert(ps, SEEK_FLAG_QUICK_DEFAULT);
    ai.start_seek_search_with_flags(&mut s, g, at, 350.0, SEEK_FLAG_QUICK_DEFAULT, 10);
    assert_eq!(
        ai.seek_flags_of(gs).unwrap_or(0) & SEEK_FLAG_QUICK,
        0,
        "nearby quick-searching peer must clear quick flag 8"
    );
    ai.seek_flags.remove(&ps);
    ai.npcs[peer].main = main_state::DEFAULT;
    ai.npcs[peer].sub = sub::ONPOST;

    // 4. End-of-search bark 0x2d: normal search emits `SearchNothingFound`, quick suppresses it.
    ai.release_seek_sprite(gs);
    ai.events.clear();
    ai.seek_flags.insert(gs, SEEK_FLAG_DEFAULT);
    ai.npcs[g].main = main_state::SEEKING;
    ai.npcs[g].sub = sub::SEEKPOINT_WATCHING;
    ai.advance_seek(&mut s, g, 20);
    assert!(
        ai.events.iter().any(|e| matches!(e, AiEvent::SearchNothingFound { npc } if *npc == gs)),
        "normal search end must emit SearchNothingFound (bark 0x2d)"
    );
    s.ai = ai;

    let mut ga = crate::audio::triggers::GameplayAudio::new(&gd, &s);
    ga.observe_tick(&s, 20, &[]);
    let mut audio = crate::audio::Audio::new_offline(&gd).unwrap();
    audio.set_camera_center(s.feet_of(gs));
    let fired = ga.flush(&mut audio);
    assert!(fired > 0, "SearchNothingFound should trigger SD_RETURN_POST bark audio");

    let mut ai = std::mem::take(&mut s.ai);
    ai.events.clear();
    ai.seek_flags.insert(gs, SEEK_FLAG_QUICK_DEFAULT);
    ai.npcs[g].main = main_state::SEEKING;
    ai.npcs[g].sub = sub::SEEKPOINT_WATCHING;
    ai.advance_seek(&mut s, g, 21);
    assert!(
        !ai.events.iter().any(|e| matches!(e, AiEvent::SearchNothingFound { npc } if *npc == gs)),
        "quick search (flag 8) must suppress bark 0x2d"
    );
    s.ai = ai;
}

/// `0x427cc0` / `0x427cf6` / `FUN_0043d890`: side glance (`SEEKPOINT_LOOKING_LEFT_OR_RIGHT`) plays
/// the pair of soldier side-glance animations (`204`/`205` alert or `202`/`203` calm) and exits on
/// animation completion rather than a fixed 20-tick timer.
#[test]
fn seek_side_glance_ends_on_animation_finish() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H04_Lei_VL").unwrap();
    s.ai.enabled = true;
    s.ai.perception = false;

    let g = (0..s.ai.npcs.len())
        .find(|&idx| {
            let sp = &s.sprites[s.ai.npcs[idx].sprite];
            let t = crate::anim::AnimTable::new(sp.object());
            s.ai.npcs[idx].role == Role::Guard
                && !sp.hidden
                && t.has(204)
                && t.has(205)
        })
        .expect("guard with side-glance anims 204/205 in H04");
    let gs = s.ai.npcs[g].sprite;
    lock_other_npcs(&mut s, &[g]);

    // Clear level seek points so the guard enters the 4-way spot search immediately.
    s.ai.seek_points.clear();
    let at = s.feet_of(gs);
    let mut ai = std::mem::take(&mut s.ai);
    ai.start_seek_search(&mut s, g, at, BODY_SEARCH_RADIUS, 1);
    s.ai = ai;

    let mut glance_start: Option<u64> = None;
    let mut glance_end: Option<u64> = None;
    let mut saw_glance_anim = false;
    let mut saw_until_zero = false;
    for t in 2..=120 {
        s.step(t);
        let sub_now = s.ai.npcs[g].sub;
        if sub_now == sub::SEEKPOINT_LOOKING_LEFT_OR_RIGHT {
            if glance_start.is_none() {
                glance_start = Some(t);
            }
            if s.ai.npcs[g].until == 0 {
                saw_until_zero = true;
            }
            if matches!(s.sprites[gs].anim, 202..=205) {
                saw_glance_anim = true;
            }
        } else if glance_start.is_some() && glance_end.is_none() {
            glance_end = Some(t);
            break;
        }
    }
    let start = glance_start.expect("guard never entered SEEKPOINT_LOOKING_LEFT_OR_RIGHT");
    let end = glance_end.expect("guard never exited SEEKPOINT_LOOKING_LEFT_OR_RIGHT");
    let duration = end - start;
    assert!(saw_until_zero, "animation-driven side glance should leave until == 0");
    assert!(saw_glance_anim, "side glance must play soldier glance animations 202..=205");
    assert_ne!(
        duration, 20,
        "side glance must end with its animation pair (26 or 46 ticks), not a fixed 20-tick timer"
    );
    assert!(
        (24..=52).contains(&duration),
        "unexpected side-glance animation duration {duration} ticks"
    );
}

/// `FUN_0043a220` (`0x43a2cf..0x43a391`) + `FUN_0043d530` (`0x43d593..0x43d6ae`): a searching
/// soldier with intel skill `>= 30` registers visible beggars and walks up to inspect them
/// (`0x4f SEEKPOINT_APPROACHING_BEGGAR` → `0x50 SEEKPOINT_IDENTIFYING_BEGGAR_1`), whereas a
/// low-intel soldier (`< 30`) does not.
#[test]
fn seek_intel_soldier_inspects_visible_beggar() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H12_Not_MP").unwrap();
    s.ai.enabled = true;
    s.ai.perception = true;

    let beggar = s
        .world
        .beggars
        .beggars
        .iter()
        .find(|b| !s.sprites[b.sprite].hidden)
        .expect("visible beggar in H12")
        .sprite;
    let bpos = s.feet_of(beggar);
    s.set_blipped(beggar, false);

    // Find a high-intel (`>= 30`) guard and a low-intel (`< 30`) guard (if present).
    let hi_g = (0..s.ai.npcs.len())
        .find(|&idx| {
            let sp = s.ai.npcs[idx].sprite;
            s.ai.npcs[idx].role == Role::Guard
                && !s.sprites[sp].hidden
                && s.soldier_intel(sp) >= SEEK_INTEL_BEGGAR_MIN
        })
        .expect("soldier with intel >= 30 in H12");
    let gs = s.ai.npcs[hi_g].sprite;
    s.set_blipped(gs, false);
    lock_other_npcs(&mut s, &[hi_g]);

    // Place the guard nearby facing the beggar on a walkable cell.
    let near = s
        .nav
        .as_ref()
        .and_then(|nav| {
            [(80.0, 0.0), (-80.0, 0.0), (0.0, 80.0), (0.0, -80.0), (60.0, 60.0)]
                .into_iter()
                .map(|(dx, dy)| (bpos.0 + dx, bpos.1 + dy))
                .find(|&p| nav.resolve(p, None, 4).is_some())
        })
        .expect("walkable spot near beggar");
    let face = dir_from_vector(bpos.0 - near.0, bpos.1 - near.1);
    if let Some(m) = s.sprites[gs].motion.as_deref_mut() {
        m.pos = near;
        m.area = None;
        m.dir = face;
    }
    s.sprites[gs].pos = (near.0.round() as i32, near.1.round() as i32);
    s.ai.npcs[hi_g].home = (near, face);
    s.ai.npcs[hi_g].head = 0.0;

    // Hide heroes so the guard doesn't attack a hero instead of searching.
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }

    let mut ai = std::mem::take(&mut s.ai);
    ai.start_seek_search_with_flags(&mut s, hi_g, near, BODY_SEARCH_RADIUS, SEEK_FLAG_DEFAULT, 1);
    s.ai = ai;

    let mut saw_approach = false;
    let mut saw_identify = false;
    for t in 2..=200 {
        s.step(t);
        match s.ai.npcs[hi_g].sub {
            sub::SEEKPOINT_APPROACHING_BEGGAR => saw_approach = true,
            sub::SEEKPOINT_IDENTIFYING_BEGGAR_1 => {
                saw_identify = true;
                break;
            }
            _ => {}
        }
    }
    assert!(
        saw_approach || saw_identify,
        "intel >= 30 searcher did not inspect visible beggar (final sub={:#x})",
        s.ai.npcs[hi_g].sub
    );
    assert!(saw_identify, "intel >= 30 searcher never reached SEEKPOINT_IDENTIFYING_BEGGAR_1");

    // Verify a soldier with intel < 30 does NOT queue the beggar.
    let mut s2 = Scene::load(&gd, "H12_Not_MP").unwrap();
    if let Some(lo_g) = (0..s2.ai.npcs.len()).find(|&idx| {
        let sp = s2.ai.npcs[idx].sprite;
        s2.ai.npcs[idx].role == Role::Guard
            && !s2.sprites[sp].hidden
            && s2.soldier_intel(sp) < SEEK_INTEL_BEGGAR_MIN
    }) {
        let lo_sp = s2.ai.npcs[lo_g].sprite;
        s2.set_blipped(beggar, false);
        s2.set_blipped(lo_sp, false);
        if let Some(m) = s2.sprites[lo_sp].motion.as_deref_mut() {
            m.pos = near;
            m.area = None;
            m.dir = face;
        }
        s2.sprites[lo_sp].pos = (near.0.round() as i32, near.1.round() as i32);
        for h in s2.heroes() {
            s2.sprites[h].hidden = true;
        }
        lock_other_npcs(&mut s2, &[lo_g]);
        let mut ai2 = std::mem::take(&mut s2.ai);
        ai2.start_seek_search_with_flags(&mut s2, lo_g, near, BODY_SEARCH_RADIUS, SEEK_FLAG_DEFAULT, 1);
        s2.ai = ai2;
        for t in 2..=80 {
            s2.step(t);
            assert_ne!(s2.ai.npcs[lo_g].sub, sub::SEEKPOINT_APPROACHING_BEGGAR);
            assert_ne!(s2.ai.npcs[lo_g].sub, sub::SEEKPOINT_IDENTIFYING_BEGGAR_1);
        }
    }
}

/// Scroll hand-over (`FUN_0048be40` + soldier vfuncs `0x4a4aa0` / `0x4a4c30`):
/// 1. When a hero orders `order_take_npc_scroll` on a walking friendly NPC, the NPC stops and faces
///    the hero during the hand-over.
/// 2. Live, unblipped soldiers holding a scroll (`AttachScrollToNPC`) are talkable via
///    `npc_scroll_for` / `order_take_npc_scroll`; blipped or downed soldiers are rejected, and
///    armoured bosses (`vfunc +0xf8`) refuse non-Robin heroes (`vfunc +0x168`) while admitting Robin.
#[test]
fn scroll_handover_stops_and_faces_npc_and_allows_soldiers() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    s.ai.enabled = true;
    s.ai.perception = false;

    let heroes = s.heroes();
    let robin = heroes
        .iter()
        .copied()
        .find(|&h| s.sprites[h].label.starts_with("RobinHood"))
        .expect("RobinHood in H01");
    let scroll = 0usize;
    assert!(!s.world.scrolls.scrolls.is_empty());

    // 1. Friendly/civilian NPC stops and faces hero during scroll hand-over.
    let civ = (0..s.ai.npcs.len())
        .find(|&idx| {
            let sp = s.ai.npcs[idx].sprite;
            s.ai.npcs[idx].role == Role::Civilian
                && !s.sprites[sp].hidden
                && s.actions.npcs.get(&sp).is_some_and(|n| !n.down())
        })
        .expect("visible civilian in H01");
    let cs = s.ai.npcs[civ].sprite;
    s.set_blipped(cs, false);
    lock_other_npcs(&mut s, &[civ]);

    let cpos = s.feet_of(cs);
    // Place hero ~90 px away on a reachable walkable tile so take_pending is active for several ticks.
    let hpos = s
        .nav
        .as_ref()
        .and_then(|nav| {
            [(95.0, 0.0), (-95.0, 0.0), (0.0, 95.0), (0.0, -95.0), (80.0, 80.0)]
                .into_iter()
                .map(|(dx, dy)| (cpos.0 + dx, cpos.1 + dy))
                .find(|&p| nav.resolve(p, None, 4).is_some())
        })
        .expect("walkable hero spot near civilian");
    if let Some(m) = s.sprites[robin].motion.as_deref_mut() {
        m.pos = hpos;
        m.area = None;
    }
    s.sprites[robin].pos = (hpos.0.round() as i32, hpos.1.round() as i32);
    let expected_dir = dir_from_vector(hpos.0 - cpos.0, hpos.1 - cpos.1);
    let away_dir = (expected_dir + 8) & 15;
    if let Some(m) = s.sprites[cs].motion.as_deref_mut() {
        m.dir = away_dir;
    }

    // Give the civilian an active walk away from the hero first.
    let walk_dst = (cpos.0 + (cpos.0 - hpos.0), cpos.1 + (cpos.1 - hpos.1));
    let _ = s.order_move(&[cs], walk_dst, false);
    s.world.beggars.held.push((cs, scroll));

    assert_eq!(s.npc_scroll_for(robin, cs), Some(scroll));
    s.order_take_npc_scroll(robin, cs).expect("take scroll order on civilian");
    assert_eq!(s.world.beggars.take_pending, Some((robin, cs)));

    // Step while pending: NPC must stay halted and facing the hero.
    s.step(1);
    let halted = s.sprites[cs].motion.as_deref().is_none_or(|m| !m.is_moving());
    assert!(halted, "NPC should halt during scroll hand-over");
    let cur_dir = s.sprites[cs].motion.as_deref().map_or(away_dir, |m| m.dir);
    assert_eq!(cur_dir, expected_dir, "NPC should turn to face the hero during scroll hand-over");

    // Step until the hero reaches the NPC and takes the scroll.
    for t in 2..=120 {
        s.step(t);
        if s.world.beggars.take_pending.is_none() {
            break;
        }
    }
    assert!(s.world.beggars.take_pending.is_none(), "scroll hand-over did not complete");
    assert!(s.world.beggars.held_scroll(cs).is_none(), "NPC still holds scroll after hand-over");

    // 2. Soldier click handler (`0x4a4aa0` + `0x4a4c30` → `0x48be40`): soldiers holding scrolls
    //    can be talked to once unblipped; blipped/downed are rejected; armoured bosses require Robin.
    let mut s2 = Scene::load(&gd, "H04_Lei_VL").unwrap();
    let heroes2 = s2.heroes();
    let robin2 = heroes2
        .iter()
        .copied()
        .find(|&h| s2.sprites[h].label.starts_with("RobinHood"))
        .expect("RobinHood in H04");
    let other_hero = heroes2
        .iter()
        .copied()
        .find(|&h| !s2.sprites[h].label.starts_with("RobinHood"))
        .expect("non-Robin hero in H04");
    let guard = s2
        .ai
        .npcs
        .iter()
        .find(|n| {
            n.role == Role::Guard
                && !s2.sprites[n.sprite].hidden
                && s2.actions.npcs.get(&n.sprite).is_some_and(|st| !st.down() && !st.armoured)
        })
        .expect("unarmoured enemy guard in H07")
        .sprite;
    s2.world.beggars.held.push((guard, 0));

    // Blipped soldier is rejected (`0x48b1ba`), unblipped enemy soldier is talkable (`0x4a4d51`).
    s2.set_blipped(guard, true);
    assert_eq!(s2.npc_scroll_for(robin2, guard), None, "blipped soldier must not be talkable");
    s2.set_blipped(guard, false);
    assert_eq!(
        s2.npc_scroll_for(robin2, guard),
        Some(0),
        "unblipped soldier holding a scroll must be talkable"
    );
    assert_eq!(
        s2.npc_scroll_for(other_hero, guard),
        Some(0),
        "non-Robin hero can talk to unarmoured soldier holding a scroll"
    );

    // Armoured boss (`vfunc +0xf8`) refuses non-Robin (`vfunc +0x168`) before `+0x500` (`0x4a4c4f`).
    s2.actions.npcs.get_mut(&guard).unwrap().armoured = true;
    assert_eq!(
        s2.npc_scroll_for(other_hero, guard),
        None,
        "armoured soldier holding a scroll must refuse non-Robin hero"
    );
    assert_eq!(
        s2.npc_scroll_for(robin2, guard),
        Some(0),
        "Robin can talk to armoured soldier holding a scroll"
    );

    // Downed soldier is rejected (`0x4860b0`).
    s2.actions.npcs.get_mut(&guard).unwrap().armoured = false;
    s2.on_npc_hit(guard, None, crate::actions::Hit { health: 0, ko: 1000 });
    assert_eq!(s2.npc_scroll_for(robin2, guard), None, "KO'd soldier must not be talkable");
}


/// Take hero `h` out of a mission-start ambush pose (134 / 136 = posture 0x15 / 0x16, unseen):
/// standing idle.
fn stand(s: &mut Scene, h: usize) {
    if s.ambush_posture(h) {
        s.sprites[h].anim = crate::anim::ids::STAND;
        s.sprites[h].motion.as_deref_mut().unwrap().anim = crate::anim::ids::STAND;
    }
}
fn place_at(s: &mut Scene, sprite: usize, pos: Vec2, layer: u16) {
    let resolved = s.nav.as_ref().and_then(|nv| nv.resolve(pos, Some(layer), 32));
    let sp = &mut s.sprites[sprite];
    let a = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    m.path.clear();
    m.next = 0;
    (m.pos, m.layer) = (resolved.map_or(pos, |r| r.1), layer);
    m.area = resolved.map(|r| r.0);
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    sp.sort_y = sp.pos.1;
}

/// P2-4 (`FUN_0043c960` → `0x79/0x7a/0x60..0x62`, officer `0x7b/0x5a` → `FUN_0043b1b0` →
/// `0x64/0x67/0x68`, members `0x6a..0x6c`): a soldier runs to the officer, reports, the officer
/// gathers the soldiers around him (the reporter included) and sends them searching with flag
/// `0x10` (+`2` when the point is over 100 px from him).
#[test]
fn soldier_reports_to_officer_who_sends_the_group_searching() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("melee guard");
    let gs = s.ai.npcs[g].sprite;
    let o = (0..s.ai.npcs.len())
        .find(|&j| j != g && s.ai.npcs[j].role == Role::Guard && !s.sprites[s.ai.npcs[j].sprite].hidden)
        .expect("second guard");
    let os = s.ai.npcs[o].sprite;
    lock_other_npcs(&mut s, &[g, o]);
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, os, gs, 120.0, f);
    post_guard_here(&mut s, g);
    post_guard_here(&mut s, o);
    s.set_soldier_profile_for_test(gs, Some(0), None);
    s.set_soldier_profile_for_test(os, Some(1), None);
    // The point to report lies 200 px behind the soldier.
    let gp = s.ai.pos(&s, g);
    let at = (gp.0 - 200.0 * f.0, gp.1 - 200.0 * f.1 / Y_STRETCH);

    let mut ai = std::mem::take(&mut s.ai);
    assert!(ai.report_to_officer(&mut s, g, at, radio::REPORT_BODY, 0));
    s.ai = ai;
    assert_eq!((s.ai.npcs[g].main, s.ai.npcs[g].sub), (main_state::SEEKING, radio::RUNNING_TO_OFFICER));

    let (mut g_subs, mut o_subs) = (Vec::new(), Vec::new());
    let (mut g_pointed, mut o_pointed) = (false, false);
    let mut searched = None;
    for t in 1..=1500u64 {
        s.step(t);
        // `FUN_004130b0` → element 0x77 → anim 206 in `0x61` / `0x68`.
        g_pointed |= s.ai.npcs[g].sub == radio::GIVE_ALERTING_REPORT_POINT && s.sprites[gs].anim == radio::POINT_ANIM;
        o_pointed |= s.ai.npcs[o].sub == radio::OFFICER_INSTRUCT_GROUP_POINTING && s.sprites[os].anim == radio::POINT_ANIM;
        for (k, subs) in [(g, &mut g_subs), (o, &mut o_subs)] {
            let sb = s.ai.npcs[k].sub;
            if subs.last() != Some(&sb) {
                subs.push(sb);
            }
        }
        if let Some(fl) = s.ai.seek_flags_of(gs) {
            searched = Some(fl);
            break;
        }
    }
    let fl = searched.unwrap_or_else(|| panic!("soldier never searched: soldier {g_subs:x?}, officer {o_subs:x?}"));
    for sb in [radio::RUNNING_TO_OFFICER, radio::GIVE_ALERTING_REPORT_START, radio::GROUP_GET_INSTRUCTED] {
        assert!(g_subs.contains(&sb), "soldier skipped {sb:#x}: {g_subs:x?}");
    }
    for sb in [radio::OFFICER_WAIT_FOR_ALERTING_SOLDIER, radio::OFFICER_GET_ALERTING_REPORT, radio::OFFICER_WAIT_FOR_GROUP, radio::OFFICER_INSTRUCT_GROUP_POINTING] {
        assert!(o_subs.contains(&sb), "officer skipped {sb:#x}: {o_subs:x?}");
    }
    let has206 = |sp: usize| crate::anim::AnimTable::new(s.sprites[sp].object()).has(radio::POINT_ANIM);
    assert!(g_pointed || !has206(gs), "the reporter never played the pointing anim 206");
    assert!(o_pointed || !has206(os), "the officer never played the pointing anim 206");
    assert_eq!(fl & radio::GROUP_SEARCH_FLAGS, radio::GROUP_SEARCH_FLAGS);
    assert_eq!(fl & SEEK_FLAG_LOOK_DIRECTED != 0, dist(s.ai.pos(&s, o), at) > radio::GROUP_LOOK_DIST);
    // The report chain survives a save round trip mid-way and leaves no state behind once done.
    // The officer waits until the soldier is back from his search (`0x428f03`, `0x5e`).
    let mut t = 1500;
    while s.ai.npcs[o].sub == radio::OFFICER_WAIT_FOR_INSTRUCTED_GROUP || radio_busy(&s, o) {
        t += 1;
        assert!(t < 9000, "officer still waits: {:x?}", s.ai.npcs[g].sub);
        s.step(t);
        if g_subs.last() != Some(&s.ai.npcs[g].sub) {
            g_subs.push(s.ai.npcs[g].sub);
        }
    }
    for sb in [dispatch::RETURN_TO_OFFICER, dispatch::GIVE_REPORT] {
        assert!(g_subs.contains(&sb), "soldier skipped {sb:#x}: {g_subs:x?}");
    }
    for k in t + 1..=t + 200 {
        s.step(k);
    }
    assert!(!radio_busy(&s, g) && !radio_busy(&s, o), "report state left behind");

    // No officer in reach: the soldier does not run.
    s.set_soldier_profile_for_test(os, Some(0), None);
    let mut ai = std::mem::take(&mut s.ai);
    ai.npcs[g].main = main_state::DEFAULT;
    assert!(!ai.report_to_officer(&mut s, g, at, radio::REPORT_BODY, 1600));
    s.ai = ai;
}

fn radio_busy(s: &Scene, i: usize) -> bool {
    let sb = s.ai.npcs[i].sub;
    s.ai.npcs[i].main == main_state::SEEKING
        && (matches!(sb, radio::OFFICER_GET_ALERTING_REPORT | radio::OFFICER_WAIT_FOR_GROUP)
            || (radio::GIVE_ALERTING_REPORT_START..=radio::OFFICER_CALL_GROUP).contains(&sb)
            || (radio::OFFICER_INSTRUCT_GROUP..=radio::GROUP_GET_INSTRUCTED).contains(&sb)
            || (radio::RUNNING_TO_OFFICER..=radio::OFFICER_WAIT_FOR_ALERTING_SOLDIER).contains(&sb))
}

/// P2-5 (`FUN_0043a220` with a preferred direction): the nearest same-layer point ahead
/// (`((dir − pref) + 16) % 15 ∈ {0, 1}`, `dx² + dy² < 65432`) joins the route, and flag 2 ends it
/// with one look that way from the search spot.
#[test]
fn directional_seek_search_adds_point_ahead_and_directed_look() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("melee guard");
    let gs = s.ai.npcs[g].sprite;
    lock_other_npcs(&mut s, &[g]);
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    // A pair of seek points on one layer 60..250 px apart: search from the first toward the second.
    let sps = s.ai.seek_points.clone();
    let (a, b) = sps
        .iter()
        .enumerate()
        .flat_map(|(x, p)| sps.iter().enumerate().map(move |(y, q)| (x, p, y, q)))
        .find(|(x, p, y, q)| x != y && p.layer == q.layer && (60.0..250.0).contains(&dist(p.pos, q.pos)))
        .map(|(x, _, y, _)| (x, y))
        .expect("two close seek points");
    let at = sps[a].pos;
    let pref = crate::anim::dir_from_vector(sps[b].pos.0 - at.0, sps[b].pos.1 - at.1);
    // Expected pick, by the same rule.
    let pick = |bins: &[i32]| {
        sps.iter()
            .enumerate()
            .filter(|(_, p)| p.layer == sps[a].layer)
            .map(|(k, p)| (k, (p.pos.0 - at.0).powi(2) + (p.pos.1 - at.1).powi(2), p))
            .filter(|&(_, d2, p)| {
                d2 < SEEK_DIR_SCORE
                    && bins.contains(&((i32::from(crate::anim::dir_from_vector(p.pos.0 - at.0, p.pos.1 - at.1)) - i32::from(pref) + 16) % 15))
            })
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|x| x.0)
    };
    let expected = pick(&[0, 1]).or_else(|| pick(&[2, 14])).expect("a point ahead");
    // Stand away from the spot so nothing is popped yet.
    let far = s.ai.pos(&s, g);
    place_at(&mut s, gs, far, sps[a].layer);
    let mut ai = std::mem::take(&mut s.ai);
    ai.start_seek_search_dir(&mut s, g, at, 10.0, SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_QUIET, Some(pref), 0);
    s.ai = ai;
    let q = s.ai.seek_queue_of(gs).expect("queue");
    assert!(q.iter().any(|st| st.point == Some(expected)), "directional point {expected} missing: {:?}", q.iter().map(|st| st.point).collect::<Vec<_>>());
    let last = q.back().unwrap();
    assert_eq!((last.point, last.pos), (None, at));
    assert_eq!(last.dirs.iter().copied().collect::<Vec<_>>(), vec![pref]);

    // Without a direction flag 2 is the 4-way look.
    let mut ai = std::mem::take(&mut s.ai);
    ai.start_seek_search_dir(&mut s, g, at, 10.0, SEEK_FLAG_LOOK_DIRECTED, None, 0);
    s.ai = ai;
    let last = s.ai.seek_queue_of(gs).unwrap().back().unwrap();
    assert_eq!(last.point, None);
    assert!(SEEK_FALLBACK_DIRS.iter().any(|d| d.len() >= last.dirs.len() && d.ends_with(&last.dirs.iter().copied().collect::<Vec<_>>())));
}

/// A merry man the mission starts in ambush (action 134 / 136, standing) has posture 0x15 / 0x16
/// (`FUN_004a1450`): `FUN_00489680` returns 0, so even a guard fighting him at 15 px does not see
/// him; once he stands up he is seen [bin].
#[test]
fn mission_ambush_pose_is_unseen_by_everyone() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    lock_other_npcs(&mut s, &[g]);
    post_guard_here(&mut s, g);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, h, gs, 60.0, f);
    // H01 starts Robin in 134 (posture 0x15): unseen until he leaves it.
    assert_eq!(s.sprites[h].anim, crate::actions::bush::HIDE_START);
    assert!(s.ambush_posture(h));
    assert_eq!(s.ai.visibility(&s, g, h), 0.0, "mission ambush pose seen");
    s.sprites[h].anim = crate::anim::ids::STAND;
    s.sprites[h].motion.as_deref_mut().unwrap().anim = crate::anim::ids::STAND;
    assert!(s.ai.visibility(&s, g, h) > 0.0, "standing hero in front of him is seen");
    for pose in [crate::actions::bush::HIDE_START, crate::actions::bush::IN_BUSH] {
        s.sprites[h].anim = pose;
        s.sprites[h].motion.as_deref_mut().unwrap().anim = pose;
        assert!(s.ambush_posture(h));
        s.ai.npcs[g].main = ATTACKING;
        s.ai.npcs[g].target = Some(h);
        assert_eq!(s.ai.visibility(&s, g, h), 0.0, "pose {pose} seen in combat at 60 px");
    }
    // Crouched (the engine's own dive) is not the mission posture.
    s.sprites[h].motion.as_deref_mut().unwrap().crouched = true;
    assert!(!s.ambush_posture(h));
}

/// P2-1: a crouched hero idling in a `BUSH` spot dives in (135 → 136), cannot be seen even up
/// close, comes out (137) before walking away; a searching guard with intel ≥ 31 that stops to
/// look at that bush (`0x4e`) finds him.
#[test]
fn hero_hides_in_bush_and_checking_guard_finds_him() {
    use crate::actions::bush;
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("guard");
    let gs = s.ai.npcs[g].sprite;
    lock_other_npcs(&mut s, &[]);
    let h = s.heroes()[0];
    let nav = s.nav.as_ref().unwrap();
    // A bush whose spot reaches a walk area of its layer; the hero stands on that point.
    let (bush, bp) = s
        .world
        .bushes
        .bushes
        .iter()
        .copied()
        .find_map(|b| {
            let r = nav.resolve((f32::from(b.x), f32::from(b.y)), Some(b.layer), 24)?;
            (nav.areas[r.0].layer == b.layer && s.world.bushes.bush_at(r.1, Some(b.layer)).is_some()).then_some((b, r.1))
        })
        .expect("bush on a walk area");
    place_at(&mut s, h, bp, bush.layer);
    s.order_crouch(h, true).unwrap();
    let mut t = 0u64;
    let mut seen = Vec::new();
    for _ in 0..80 {
        t += 1;
        s.step(t);
        if seen.last() != Some(&s.sprites[h].anim) {
            seen.push(s.sprites[h].anim);
        }
    }
    assert!(seen.contains(&bush::HIDE_ENTER), "no dive: {seen:?}");
    assert_eq!(s.sprites[h].anim, bush::IN_BUSH, "not hidden: {seen:?}");
    let b = s.bush_hidden(h).expect("hidden in a bush");

    // A guard 15 px away does not see him.
    place_at(&mut s, gs, (bp.0, bp.1 + 15.0 / Y_STRETCH), bush.layer);
    s.sprites[gs].motion.as_deref_mut().unwrap().dir = 0;
    assert_eq!(s.ai.visibility(&s, g, h), 0.0, "hidden hero seen at 15 px");

    // Walking away first plays the way out; coming back crouched dives in again.
    let away = (bp.0 + 60.0, bp.1);
    s.order_move(&[h], away, false);
    let mut anims = Vec::new();
    for _ in 0..60 {
        t += 1;
        s.step(t);
        let a = s.sprites[h].anim;
        if anims.last() != Some(&a) {
            anims.push(a);
        }
    }
    assert_eq!(anims.first(), Some(&bush::HIDE_EXIT), "no way out: {anims:?}");
    assert!(s.bush_hidden(h).is_none());
    s.order_move(&[h], bp, false);
    for _ in 0..150 {
        t += 1;
        s.step(t);
    }
    assert_eq!(s.bush_hidden(h), Some(b), "did not hide again ({})", s.sprites[h].anim);

    // A searching guard with intel >= 31 looking at that bush (`0x4e`) finds him.
    place_at(&mut s, gs, (bp.0, bp.1 + 70.0 / Y_STRETCH), bush.layer);
    s.sprites[gs].motion.as_deref_mut().unwrap().dir = 0;
    s.set_soldier_profile_for_test(gs, None, Some(100));
    s.ai.npcs[g].locked = false;
    s.ai.npcs[g].locks = 0;
    let n = &mut s.ai.npcs[g];
    (n.main, n.sub, n.until, n.last_seen) = (main_state::SEEKING, ambush::CHECKING_AMBUSH_POINT, t + 25, bp);
    assert_eq!(s.ai.checked_bush(&s, g), Some(b));
    t += 1;
    s.step(t);
    assert_eq!(s.ai.npcs[g].target, Some(h), "checking guard did not find the hidden hero");
}

/// Patrols that cross a `BuildingDoor` (where `climb.inside == true` hides the sprite while
/// traversing the interior) must keep stepping their AI and advance along their RAIL.
/// Regression for `H02_Not_EC` path 16 and `S02_Lei_MP` path 4.
#[test]
fn building_door_patrols_do_not_stall() {
    let Some(gd) = test_game_data() else { return };
    for (mission, target_path) in [("H02_Not_EC", 16usize), ("S02_Lei_MP", 4usize)] {
        let mut s = Scene::load(&gd, mission).unwrap();
        s.ai.perception = false;
        let nis: Vec<usize> = (0..s.ai.npcs.len())
            .filter(|&i| s.ai.npcs[i].path == Some(target_path))
            .collect();
        assert!(!nis.is_empty(), "{mission}: no NPC on path {target_path}");
        let mut visited: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); nis.len()];
        for t in 1..=600 {
            s.step(t);
            for (k, &ni) in nis.iter().enumerate() {
                let n = &s.ai.npcs[ni];
                if n.goal.is_none() && matches!(n.sub, sub::ONPOST | sub::ONPOST_LOOKING_SIDEWARDS | sub::ENROUTE) {
                    visited[k].insert(n.cursor.index);
                }
            }
        }
        for (k, &ni) in nis.iter().enumerate() {
            assert!(
                visited[k].len() >= 2,
                "{mission} path {target_path} npc {ni} stalled after BuildingDoor: visited {:?}",
                visited[k],
            );
        }
    }
}

#[test]
fn npcs_inside_buildings_ignore_the_outside() {
    // A patroller crossing a `BuildingDoor` interior (hidden, `climb.inside`) must not hear or see
    // anything outside: loud noises right next to it leave its patrol untouched (it keeps walking).
    let Some(gd) = test_game_data() else { return };
    let mut checked = 0;
    for (mission, target_path) in [("H02_Not_EC", 16usize), ("S02_Lei_MP", 4usize)] {
        let mut s = Scene::load(&gd, mission).unwrap();
        let nis: Vec<usize> = (0..s.ai.npcs.len()).filter(|&i| s.ai.npcs[i].path == Some(target_path)).collect();
        let mut inside_ticks = vec![0u32; nis.len()];
        let mut visited: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); nis.len()];
        for t in 1..=900 {
            let mut shut_in = vec![false; nis.len()];
            for (k, &ni) in nis.iter().enumerate() {
                let si = s.ai.npcs[ni].sprite;
                let inside = s.sprites[si].motion.as_deref().is_some_and(|m| m.climb.inside);
                if inside && s.sprites[si].hidden && s.ai.npcs[ni].main == DEFAULT {
                    // A loud script noise (`MakeNoise(loc, 1)`, type 0xc) right at the guard's feet, every tick.
                    let at = s.feet_of(si);
                    let z = s.ai.point3(&s, si)[2];
                    s.actions.stimuli.noises.push(crate::actions::Noise {
                        pos: at,
                        z,
                        radius: 500.0,
                        source: usize::MAX,
                        game_type: crate::actions::noise_type::SCRIPT_500,
                    });
                    inside_ticks[k] += 1;
                    shut_in[k] = true;
                }
            }
            s.step(t);
            for (k, &ni) in nis.iter().enumerate() {
                let n = &s.ai.npcs[ni];
                // Inside a building interior only for the crossing; the patrol goes on afterwards.
                visited[k].insert(n.cursor.index);
                if shut_in[k] {
                    assert_eq!(n.main, DEFAULT, "{mission} npc {ni} reacted to a noise from inside a building (tick {t})");
                }
            }
        }
        for k in 0..nis.len() {
            if inside_ticks[k] > 0 {
                checked += 1;
                assert!(visited[k].len() >= 2, "{mission} npc {} stopped patrolling after a building: {:?}", nis[k], visited[k]);
            }
        }
    }
    assert!(checked > 0, "no patroller ever entered a building");
}

#[test]
fn lost_enemy_search_gate_matches_438cb0_case_2() {
    use super::lost_enemy_search_allowed as ok;
    assert!(ok(0, false, 0), "constructor values always pass");
    assert!(ok(1, false, 99));
    assert!(!ok(2, false, 0), "base mode > 1 fails");
    assert!(!ok(0, true, 0), "+0x351 set fails");
    assert!(!ok(0, false, 100), "+0x338 == 100 fails");
}

/// WP-3 / P2-1: radio/officer barks (`0x0d..=0x11`, `0x43..=0x45`) are emitted from `ai/radio.rs`
/// and play through `GameplayAudio` for both body reports and missing-comrade reports.
#[test]
fn radio_barks_emit_and_play_through_gameplay_audio() {
    assert_eq!(radio::report_start_bark(0), Some(radio::BARK_REPORT_PROBLEM));
    assert_eq!(radio::report_start_bark(1), Some(radio::BARK_REPORT_PROBLEM));
    assert_eq!(radio::report_start_bark(2), Some(radio::BARK_REPORT_BODY));
    assert_eq!(radio::report_start_bark(radio::REPORT_BODY), Some(radio::BARK_REPORT_BODY));
    assert_eq!(radio::report_start_bark(radio::REPORT_MISSING), Some(radio::BARK_REPORT_MISSING));
    assert_eq!(radio::report_start_bark(radio::REPORT_ENEMY), Some(radio::BARK_REPORT_ENEMY));
    assert_eq!(radio::report_start_bark(radio::REPORT_GROUP), None);
    assert_eq!(radio::officer_instruct_bark(radio::REPORT_BODY), radio::BARK_OFFICER_SEARCH);
    assert_eq!(radio::officer_instruct_bark(radio::REPORT_MISSING), radio::BARK_OFFICER_FIND_MISSING);

    let Some(gd) = test_game_data() else { return };
    // Pick a mission with a real `SDOF` officer (so E67/E68/E69 WAVs exist) and a rank-0 guard (E13..E17).
    let mut picked = None;
    for m in ["H01_Lin_VL", "H02_Not_EC", "H03_Der_MK", "Str01_Lin_EC"] {
        let Ok(s) = Scene::load(&gd, m) else { continue };
        let ga = crate::audio::triggers::GameplayAudio::new(&gd, &s);
        let officer = (0..s.ai.npcs.len()).find(|&j| {
            let n = &s.ai.npcs[j];
            n.role == Role::Guard
                && !s.sprites[n.sprite].hidden
                && ga.actor_code(n.sprite).is_some_and(|c| c.eq_ignore_ascii_case("SDOF"))
        });
        let soldier = (0..s.ai.npcs.len()).find(|&j| {
            let n = &s.ai.npcs[j];
            n.role == Role::Guard
                && !s.sprites[n.sprite].hidden
                && ga.actor_code(n.sprite).is_some_and(|c| {
                    matches!(c.to_ascii_uppercase().as_str(), "SDHL" | "SDLN" | "SDSW" | "SDBW" | "SDCB")
                })
        });
        if let (Some(o), Some(g)) = (officer, soldier) {
            picked = Some((m, o, g));
            break;
        }
    }
    let (mission, o, g) = picked.expect("mission with SDOF officer and reporting soldier");

    for (kind, expect_start, expect_instruct) in [
        (radio::REPORT_BODY, radio::BARK_REPORT_BODY, radio::BARK_OFFICER_SEARCH),
        (radio::REPORT_MISSING, radio::BARK_REPORT_MISSING, radio::BARK_OFFICER_FIND_MISSING),
    ] {
        let mut s = Scene::load(&gd, mission).unwrap();
        let (gs, os) = (s.ai.npcs[g].sprite, s.ai.npcs[o].sprite);
        lock_other_npcs(&mut s, &[g, o]);
        for h in s.heroes() {
            s.sprites[h].hidden = true;
        }
        // Place officer and soldier close together on open ground so report & group call complete quickly.
        let op = s.ai.pos(&s, o);
        let olayer = s.sprites[os].motion.as_deref().map_or(0, |m| m.layer);
        place_at(&mut s, gs, (op.0 + 40.0, op.1), olayer);
        post_guard_here(&mut s, g);
        post_guard_here(&mut s, o);
        s.set_soldier_profile_for_test(gs, Some(0), None);
        s.set_soldier_profile_for_test(os, Some(1), None);

        let mut audio = crate::audio::Audio::new_offline(&gd).unwrap();
        audio.set_camera_center(op);
        let mut trig = crate::audio::triggers::GameplayAudio::new(&gd, &s);

        let at = (op.0 + 180.0, op.1);
        s.ai.bark_end_feedback = true;
        let mut ai = std::mem::take(&mut s.ai);
        assert!(ai.report_to_officer(&mut s, g, at, kind, 0));
        s.ai = ai;

        let mut emitted: Vec<(usize, u8)> = Vec::new();
        let mut played_barks = 0usize;
        for t in 1..=600u64 {
            s.step(t);
            let aev = s.drain_action_events();
            let had_radio = !s.ai.radio_barks.is_empty();
            for rb in &s.ai.radio_barks {
                emitted.push((rb.sprite, rb.bark));
            }
            let n = trig.step(&s, t, &aev, &mut audio);
            if had_radio {
                played_barks += n;
            }
            for (sp, end) in trig.drain_bark_ends() {
                s.ai.radio_bark_ended(sp, end);
            }
            let _ = audio.render_frames(crate::audio::FRAMES_PER_TICK);
            if s.ai.seek_flags_of(gs).is_some() {
                break;
            }
        }
        for expected in [
            (gs, expect_start),
            (gs, radio::BARK_REPORT_THERE),
            (os, radio::BARK_OFFICER_CALL),
            (os, expect_instruct),
        ] {
            assert!(
                emitted.contains(&expected),
                "kind {kind}: missing bark {expected:?} in {emitted:x?}"
            );
        }
        assert!(
            played_barks >= 4,
            "kind {kind}: expected all 4 radio/officer barks to play through Audio, got {played_barks}"
        );
    }
}

/// WP-3 / P2-1: kind-3 missing-comrade search spreads officer's group along the missing comrade's
/// `RAIL` route instead of sending every searcher to the same point.
#[test]
fn missing_comrade_report_spreads_searchers_along_comrade_rail() {
    // Pure unit check on route distribution (runs even without game data).
    let dummy_pts: Vec<rail::RailPoint> = (0..6)
        .map(|k| rail::RailPoint {
            pos: (k as f32 * 100.0, 0.0),
            area: 0,
            layer: 0,
            program: rail::Program::Script(String::new()),
        })
        .collect();
    let targets = radio::spread_route_targets(&dummy_pts, 3);
    assert_eq!(targets, vec![(0.0, 0.0), (200.0, 0.0), (400.0, 0.0)]);
    // `step = (n - 1) / (count - 1)` [bin]: 7 members on 6 points -> step 0 (all on the first point);
    // 2 members -> first and last point; 1 member -> first point.
    assert!(radio::spread_route_targets(&dummy_pts, 7).iter().all(|&p| p == (0.0, 0.0)));
    assert_eq!(radio::spread_route_targets(&dummy_pts, 2), vec![(0.0, 0.0), (500.0, 0.0)]);
    assert_eq!(radio::spread_route_targets(&dummy_pts, 1), vec![(0.0, 0.0)]);

    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    // Find a multi-waypoint RAIL with at least 4 distinct positions.
    let rail_idx = s
        .ai
        .rails
        .iter()
        .position(|r| {
            let mut uniq: Vec<Vec2> = Vec::new();
            for p in r {
                if !uniq.iter().any(|&q| dist(q, p.pos) < 30.0) {
                    uniq.push(p.pos);
                }
            }
            uniq.len() >= 4
        })
        .expect("multi-waypoint RAIL in H01");
    let guards: Vec<usize> = (0..s.ai.npcs.len())
        .filter(|&i| s.ai.npcs[i].role == Role::Guard && !s.sprites[s.ai.npcs[i].sprite].hidden)
        .take(5)
        .collect();
    assert!(guards.len() >= 5, "need officer + 3 searchers + missing comrade");
    let (o, g1, g2, g3, missing) = (guards[0], guards[1], guards[2], guards[3], guards[4]);
    let (os, g1s, g2s, g3s, ms) = (
        s.ai.npcs[o].sprite,
        s.ai.npcs[g1].sprite,
        s.ai.npcs[g2].sprite,
        s.ai.npcs[g3].sprite,
        s.ai.npcs[missing].sprite,
    );
    lock_other_npcs(&mut s, &[o, g1, g2, g3]);
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    // On the comrade's route: a stop out of reach would be skipped.
    let wp = &s.ai.rails[rail_idx][0];
    let (anchor, olayer) = (wp.pos, wp.layer);
    for (idx, sp) in [(0, os), (1, g1s), (2, g2s), (3, g3s)] {
        place_at(&mut s, sp, (anchor.0 + idx as f32 * 25.0, anchor.1), olayer);
    }
    for &ni in &[o, g1, g2, g3] {
        post_guard_here(&mut s, ni);
    }
    s.set_soldier_profile_for_test(os, Some(1), None);
    for &sp in &[g1s, g2s, g3s] {
        s.set_soldier_profile_for_test(sp, Some(0), None);
    }
    // Set up `missing` as a gone squad mate of `g1` patrolling `rail_idx`.
    s.ai.npcs[missing].path = Some(rail_idx);
    s.sprites[ms].hidden = true;
    s.ai.npcs[g1].squad = vec![missing];
    s.ai.npcs[g1].known.push(ms);
    s.ai.npcs[g1].last_seen = s.ai.npcs[missing].home.0;

    let mut ai = std::mem::take(&mut s.ai);
    ai.missing_comrade_search(&mut s, g1, 0);
    s.ai = ai;

    let mut assigned: HashMap<usize, (u16, Vec2)> = HashMap::new();
    for t in 1..=800u64 {
        s.step(t);
        for &(ni, sp) in &[(g1, g1s), (g2, g2s), (g3, g3s)] {
            if !assigned.contains_key(&sp)
                && let Some(fl) = s.ai.seek_flags_of(sp)
            {
                // The fallback step (point == None) records the exact search origin assigned to this member.
                let origin = s
                    .ai
                    .seek_queue_of(sp)
                    .and_then(|q| q.iter().rev().find(|st| st.point.is_none()).map(|st| st.pos))
                    .unwrap_or(s.ai.npcs[ni].last_seen);
                assigned.insert(sp, (fl, origin));
            }
        }
        if assigned.len() == 3 {
            break;
        }
    }
    assert_eq!(assigned.len(), 3, "all 3 searchers should be instructed by officer: {assigned:?}");
    let rail_positions: Vec<Vec2> = s.ai.rails[rail_idx].iter().map(|p| p.pos).collect();
    let mut distinct: Vec<Vec2> = Vec::new();
    for (&sp, &(fl, origin)) in &assigned {
        assert_eq!(
            fl & (radio::GROUP_SEARCH_FLAGS | radio::GROUP_MISSING_FLAG | SEEK_FLAG_LOOK_DIRECTED),
            radio::GROUP_SEARCH_FLAGS | radio::GROUP_MISSING_FLAG | SEEK_FLAG_LOOK_DIRECTED,
            "searcher {sp} missing kind-3 flags: {fl:#x}"
        );
        assert!(
            rail_positions.iter().any(|&rp| dist(rp, origin) < 1.0),
            "searcher {sp} origin {origin:?} is not a waypoint on missing comrade's RAIL {rail_idx}"
        );
        if !distinct.iter().any(|&d| dist(d, origin) < 20.0) {
            distinct.push(origin);
        }
    }
    assert!(
        distinct.len() >= 2,
        "kind-3 searchers clustered on one point instead of spreading along RAIL {rail_idx}: {assigned:?}"
    );
}

/// WP-3 / P2-5: archers move to authored `NLIP` shooting vantage points covering the target's zone
/// before firing.
#[test]
fn archer_moves_to_nlip_shooting_point_and_fires() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::ActionEvent;

    let mut picked = None;
    for m in ["Str01_Lin_EC", "Str03_Yor_MK", "S03_FoB_MP", "Tac01_FoA_MP", "Tac18_FoA_EC", "Emb04_FoA_MP"] {
        let Ok(s) = Scene::load(&gd, m) else { continue };
        let Some(g) = (0..s.ai.npcs.len()).find(|&i| {
            s.ai.npcs[i].ranged && s.ai.npcs[i].role == Role::Guard && !s.sprites[s.ai.npcs[i].sprite].hidden
        }) else {
            continue;
        };
        let Some(nav) = s.nav.as_ref() else { continue };
        let mut found = None;
        for nlip in &s.world.bushes.archery {
            let shoot_pts: Vec<Vec2> = nlip
                .points
                .iter()
                .filter(|p| p.shoot)
                .map(|p| (p.x as f32, p.y as f32))
                .collect();
            if shoot_pts.is_empty() || nlip.poly.is_empty() {
                continue;
            }
            let cx = nlip.poly.iter().map(|p| p.0 as f32).sum::<f32>() / nlip.poly.len() as f32;
            let cy = nlip.poly.iter().map(|p| p.1 as f32).sum::<f32>() / nlip.poly.len() as f32;
            if !crate::formats::level::point_in_poly(&nlip.poly, cx, cy) {
                continue;
            }
            let Some((_, hero_pos)) = nav.resolve((cx, cy), Some(nlip.u), 32) else { continue };
            if !crate::formats::level::point_in_poly(&nlip.poly, hero_pos.0, hero_pos.1) {
                continue;
            }
            let start_pt = nlip.points.iter().find(|p| {
                !p.shoot
                    && shoot_pts
                        .iter()
                        .all(|&sp| dist((p.x as f32, p.y as f32), sp) > 40.0 && dist(hero_pos, sp) < 390.0)
                    && nlip.points.iter().all(|q| dist((f32::from(q.x), f32::from(q.y)), hero_pos) > 160.0)
                    && nav.resolve((p.x as f32, p.y as f32), Some(p.u), 32).is_some()
            });
            if let Some(&start_pt) = start_pt {
                found = Some((nlip.clone(), hero_pos, start_pt));
                break;
            }
        }
        if let Some((nlip, hero_pos, start_pt)) = found {
            picked = Some((s, g, nlip, hero_pos, start_pt));
            break;
        }
    }
    let (mut s, g, nlip, hero_pos, start_pt) = picked.expect("mission with visible archer and reachable NLIP vantage");
    let start_pos = (start_pt.x as f32, start_pt.y as f32);
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    stand(&mut s, h);
    lock_other_npcs(&mut s, &[g]);
    s.ai.prisms.clear();
    s.ai.area_prism.clear();

    place_at(&mut s, h, hero_pos, nlip.u);
    place_at(&mut s, gs, start_pos, start_pt.u);
    attack(&mut s, g, h);

    let mut reached_vantage = false;
    let mut shot_from_vantage = false;
    let mut sprinted = false;
    for t in 1..=600u64 {
        s.step(t);
        let gp = s.ai.pos(&s, g);
        sprinted |= s.ai.npcs[g].sub == sub::ARCHER_FINAL_SPRINT;
        let at_sp = s.ai.archery.posts.get(&gs).is_some_and(|p| {
            let pt = s.world.bushes.archery[p.path].points[p.point];
            p.holding && pt.shoot && dist(gp, (f32::from(pt.x), f32::from(pt.y))) < 24.0
        });
        reached_vantage |= at_sp;
        for ev in s.drain_action_events() {
            if matches!(ev, ActionEvent::ArrowShot { by, target, .. } if by == gs && target == h) && at_sp {
                shot_from_vantage = true;
            }
        }
        if reached_vantage && shot_from_vantage {
            break;
        }
    }
    assert!(
        sprinted && reached_vantage && shot_from_vantage,
        "archer should move to an NLIP shooting point and shoot from it: reached={reached_vantage} shot={shot_from_vantage} sprinted={sprinted} final_pos={:?} sub={:x} {:?}",
        s.ai.pos(&s, g),
        s.ai.npcs[g].sub,
        s.ai.archery
    );
}

/// WP-3 / P2-5: sword-stance visibility multiplier (`×1.5`, `FUN_00489680` sub-posture `{7, 10, 11}`)
/// sits strictly between standing unarmed idle (`×1.0`) and bow stance (`×2.0`).
#[test]
fn sword_stance_visibility_multiplier_is_one_point_five() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let g = (0..s.ai.npcs.len())
        .find(|&i| s.ai.npcs[i].role == Role::Guard)
        .expect("guard");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    lock_other_npcs(&mut s, &[g]);
    post_guard_here(&mut s, g);

    let open = (100.0, 100.0);
    let step_meter = |s: &mut Scene, anim: u16| -> f32 {
        let gm = s.sprites[gs].motion.as_deref_mut().unwrap();
        (gm.pos, gm.dir, gm.area, gm.layer) = ((open.0, open.1 + 100.0 / Y_STRETCH), 0, None, 0);
        let hm = s.sprites[h].motion.as_deref_mut().unwrap();
        (hm.pos, hm.area, hm.layer, hm.crouched, hm.running) = (open, None, 0, false, false);
        hm.path.clear();
        hm.next = 0;
        s.sprites[h].anim = anim;
        s.ai.npcs[g].meter = 0.0;
        s.ai.npcs[g].main = main_state::DEFAULT;
        s.ai.npcs[g].sub = sub::ONPOST;
        s.ai.npcs[g].head = 0.0;
        let mut ai = std::mem::take(&mut s.ai);
        ai.perceive(s, g, &[h], 1);
        let m = ai.npcs[g].meter;
        s.ai = ai;
        m
    };

    let m_idle = step_meter(&mut s, crate::anim::ids::STAND);
    let m_sword_idle = step_meter(&mut s, 54);
    let m_sword_strike = step_meter(&mut s, crate::actions::ids::SWORD_STRIKE_FIRST);
    let m_bow = step_meter(&mut s, crate::actions::ids::BOW_SHOOT);
    assert!(m_idle >= 20.0, "expected standing idle meter >= 20, got {m_idle}");
    assert_eq!(m_sword_idle, m_sword_strike, "sword stance idle & strike should share ×1.5");
    assert!(
        m_sword_strike > m_idle && m_sword_strike < m_bow,
        "expected idle ({m_idle}) < sword ({m_sword_strike}) < bow ({m_bow})"
    );
    let expected = (m_idle * perception::SWORD_VIS_MULT).floor();
    assert!(
        (m_sword_strike - expected).abs() <= 2.0,
        "sword meter ({m_sword_strike}) should be ~1.5× idle ({m_idle}, expected ~{expected})"
    );
}

/// Cheat `PAM` (`FUN_0045dce0` → `DAT_006c07de`): the soldier swordfight decision `FUN_0043db20`
/// returns at `0x43e329`, so a guard in melee contact never picks a strike.
#[test]
fn pam_cheat_stops_guard_strikes() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::ActionEvent;
    let strikes = |stupid: bool| {
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let g = find_open_melee_guard(&s).expect("melee guard");
        let gs = s.ai.npcs[g].sprite;
        let h = s.heroes()[0];
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        let f = s.ai.view(&s, g).forward();
        place_rel(&mut s, h, gs, 32.0, f);
        s.ai.stupid_melee = stupid;
        let hp = s.feet_of(h);
        {
            let n = &mut s.ai.npcs[g];
            (n.main, n.sub, n.target, n.last_seen, n.lost, n.next_act) =
                (main_state::ATTACKING, sub::SWORDFIGHT, Some(h), hp, 0, 0);
        }
        let mut n = 0;
        for t in 1..=200 {
            s.step(t);
            n += s
                .drain_action_events()
                .iter()
                .filter(|e| matches!(e, ActionEvent::Strike { by, .. } if *by == gs))
                .count();
        }
        n
    };
    assert!(strikes(false) > 0, "a normal guard strikes");
    assert_eq!(strikes(true), 0, "PAM: the guard never strikes");
}

// ------------------------------------------------------------------ shields and the phalanx

/// A mission with shield soldiers (and an archer when `archer`), the first shield soldier facing
/// open ground: walkable 60..300 px in front and 80 px to both sides of the 250 px point.
fn shield_mission(gd: &crate::gamedata::GameData, archer: bool) -> Option<(Scene, Vec<usize>, Option<usize>)> {
    let mut list = missions(gd);
    list.sort_by_key(|m| !m.starts_with("Emb01"));
    for m in list {
        let Ok(s) = Scene::load(gd, &m) else { continue };
        let Some(nav) = s.nav.as_ref() else { continue };
        let ok = |i: usize| {
            let sp = &s.sprites[s.ai.npcs[i].sprite];
            !sp.hidden && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
        };
        let bearers: Vec<usize> = (0..s.ai.npcs.len()).filter(|&i| ok(i) && s.ai.can_bear_shield(&s, i)).collect();
        let arch = (0..s.ai.npcs.len()).find(|&i| ok(i) && s.ai.npcs[i].ranged && s.ai.npcs[i].role == Role::Guard);
        if bearers.len() < 2 || (archer && arch.is_none()) {
            continue;
        }
        let open = bearers.iter().copied().find(|&g| {
            let sp = &s.sprites[s.ai.npcs[g].sprite];
            let layer = sp.motion.as_deref().unwrap().layer;
            let f = s.ai.view(&s, g).forward();
            let gp = s.ai.pos(&s, g);
            let at = |d: f32, side: f32| (gp.0 + d * f.0 - side * f.1, gp.1 + (d * f.1 + side * f.0) / Y_STRETCH);
            let walkable = |p: Vec2| nav.resolve(p, Some(layer), 4).is_some_and(|(a, q)| nav.areas[a].layer == layer && dist(p, q) < 4.0);
            [60.0, 100.0, 150.0, 200.0, 250.0, 300.0].iter().all(|&d| walkable(at(d, 0.0)))
                && walkable(at(250.0, 80.0))
                && walkable(at(250.0, -80.0))
                && walkable(at(0.0, 60.0))
                && walkable(at(-40.0, 0.0))
        });
        if let Some(g) = open {
            let mut b = vec![g];
            b.extend(bearers.into_iter().filter(|&x| x != g));
            return Some((s, b, arch));
        }
    }
    None
}

/// Robin at `d` px in front of NPC `g`, the soldier attacking him; no obstacles in sight.
fn face_off(s: &mut Scene, g: usize, d: f32) -> usize {
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let h = s.heroes()[0];
    stand(s, h);
    let gs = s.ai.npcs[g].sprite;
    let f = s.ai.view(s, g).forward();
    place_rel(s, h, gs, d, f);
    attack(s, g, h);
    h
}

fn attack(s: &mut Scene, g: usize, h: usize) {
    let hp = s.feet_of(h);
    let mut ai = std::mem::take(&mut s.ai);
    ai.face_point(s, g, hp);
    s.ai = ai;
    let n = &mut s.ai.npcs[g];
    (n.target, n.main, n.sub, n.until, n.last_seen, n.lost, n.tracking, n.locked, n.locks) =
        (Some(h), main_state::ATTACKING, sub::RUNNING_TO_ENEMY, u64::MAX, hp, 0, true, false, 0);
}

/// Hold hero `h` in the bow stance (posture 4..6, anim 85).
fn bow_stance(s: &mut Scene, h: usize) {
    s.sprites[h].anim = crate::actions::ids::BOW_DRAW;
    if let Some(m) = s.sprites[h].motion.as_deref_mut() {
        m.anim = crate::actions::ids::BOW_DRAW;
    }
}

/// `FUN_00447070`: a shield soldier facing a PC in the bow stance 200 px away stops and raises his
/// shield (0xb7, anim 170 → 171); when the PC leaves the bow stance he lowers it and goes back to
/// the melee chase (`FUN_00430300(0)`).
#[test]
fn shield_soldier_shields_against_a_bow_and_lowers_it_for_melee() {
    let Some(gd) = test_game_data() else { return };
    let Some((mut s, b, _)) = shield_mission(&gd, false) else { return };
    let g = b[0];
    let gs = s.ai.npcs[g].sprite;
    let h = face_off(&mut s, g, 200.0);
    lock_other_npcs(&mut s, &[g]);
    let mut up = None;
    for t in 1..=60u64 {
        bow_stance(&mut s, h);
        s.step(t);
        if s.ai.npcs[g].sub == sub::PROTECTING_WITH_SHIELD && s.shield_raised(gs) {
            up = Some(t);
            break;
        }
    }
    let t0 = up.unwrap_or_else(|| panic!("{}: no shield (sub {})", s.mission_name, sub::name(s.ai.npcs[g].sub)));
    assert!(s.ai.phalanx.prev.is_empty() && s.ai.phalanx.next.is_empty(), "alone: no line");
    let mut anims = vec![];
    for t in t0 + 1..=t0 + 30 {
        bow_stance(&mut s, h);
        s.step(t);
        anims.push(s.sprites[gs].anim);
        assert_eq!(s.ai.npcs[g].target, Some(h));
    }
    assert!(anims.contains(&crate::actions::shield::SHIELD_HOLD), "holds the stance: {anims:?}");
    assert!(dist(s.feet_of(gs), s.feet_of(h)) > 120.0, "stood still behind the shield");
    // Bow put away: the next timer drops the shield business.
    let mut down = false;
    for t in t0 + 31..=t0 + 80 {
        stand(&mut s, h);
        s.sprites[h].anim = crate::anim::ids::STAND;
        s.step(t);
        if !s.shield_raised(gs) && !matches!(s.ai.npcs[g].sub, sub::PROTECTING_WITH_SHIELD | sub::ADVANCING_WITH_SHIELD) {
            down = true;
            break;
        }
    }
    assert!(down, "shield still up: {}", sub::name(s.ai.npcs[g].sub));
}

/// `FUN_004477c0` / `FUN_00447e50`: a second shield soldier joins the first one's line 25 px to
/// his side (0xbc → 0xbb), both shields up and linked; an enemy within 100 px breaks the line
/// (`FUN_00449940`) and neither joins a line again (`+0x22e`).
#[test]
fn shield_soldiers_form_a_phalanx_and_break_it_up_close() {
    let Some(gd) = test_game_data() else { return };
    let Some((mut s, b, _)) = shield_mission(&gd, false) else { return };
    let (g1, g2) = (b[0], b[1]);
    let (s1, s2) = (s.ai.npcs[g1].sprite, s.ai.npcs[g2].sprite);
    let h = face_off(&mut s, g1, 250.0);
    let f = s.ai.view(&s, g1).forward();
    place_rel(&mut s, s2, s1, 60.0, (-f.1, f.0));
    attack(&mut s, g2, h);
    lock_other_npcs(&mut s, &[g1, g2]);
    // The first one raises his shield alone.
    for t in 1..=3u64 {
        bow_stance(&mut s, h);
        s.ai.npcs[g2].until = u64::MAX;
        s.ai.npcs[g2].sub = sub::ONPOST;
        s.step(t);
    }
    attack(&mut s, g2, h);
    let mut formed = None;
    let mut seen_run = false;
    for t in 4..=300u64 {
        bow_stance(&mut s, h);
        s.step(t);
        seen_run |= s.ai.npcs[g2].sub == sub::RUNNING_TO_PHALANX || s.ai.npcs[g1].sub == sub::RUNNING_TO_PHALANX;
        let line = s.ai.phalanx.line(g1);
        if line.len() == 2
            && line.contains(&g2)
            && s.ai.npcs[g1].sub == sub::PHALANX
            && s.ai.npcs[g2].sub == sub::PHALANX
            && s.shield_raised(s1)
            && s.shield_raised(s2)
        {
            formed = Some(t);
            break;
        }
    }
    let t0 = formed.unwrap_or_else(|| {
        panic!(
            "{}: no phalanx ({} / {}, line {:?})",
            s.mission_name,
            sub::name(s.ai.npcs[g1].sub),
            sub::name(s.ai.npcs[g2].sub),
            s.ai.phalanx.line(g1)
        )
    });
    assert!(seen_run, "the second one ran to his slot");
    let gap = ground_gap(s.feet_of(s1), s.feet_of(s2));
    assert!((15.0..=45.0).contains(&gap), "side by side ~25 px: {gap}");
    // Up close: the line breaks.
    place_rel(&mut s, h, s1, 60.0, f);
    let mut broken = false;
    for t in t0 + 1..=t0 + 60 {
        s.step(t);
        if s.ai.phalanx.prev.is_empty() && s.ai.phalanx.next.is_empty() && s.ai.phalanx.retired.contains(&g1) {
            broken = true;
            break;
        }
    }
    assert!(broken, "line not broken: {:?}", s.ai.phalanx);
    assert!(s.ai.phalanx_slot(&s, g2).is_none(), "+0x22e: never again");
}

fn ground_gap(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot((a.1 - b.1) * Y_STRETCH)
}

/// `FUN_00449170` + `FUN_004303e0` code 0xe: an archer without cover makes a shield soldier raise
/// his shield; the archer pairs with him and runs 30 px behind him (0xb9) before shooting.
#[test]
fn archer_runs_behind_a_shield_bearer() {
    let Some(gd) = test_game_data() else { return };
    let Some((mut s, b, Some(a))) = shield_mission(&gd, true) else { return };
    let g = b[0];
    let (gs, asp) = (s.ai.npcs[g].sprite, s.ai.npcs[a].sprite);
    let h = face_off(&mut s, g, 250.0);
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, asp, gs, 60.0, (-f.1, f.0));
    lock_other_npcs(&mut s, &[g, a]);
    attack(&mut s, a, h);
    s.ai.npcs[a].sub = sub::ONPOST;
    s.ai.npcs[a].main = main_state::ATTACKING;
    // The bearer goes first (the archer still waits).
    let mut t = 1u64;
    while t <= 40 && !s.shield_raised(gs) {
        s.ai.npcs[a].until = u64::MAX;
        s.step(t);
        t += 1;
    }
    assert!(s.shield_raised(gs), "the uncovered archer needs a shield: {}", sub::name(s.ai.npcs[g].sub));
    attack(&mut s, a, h);
    let (mut ran, mut paired) = (false, false);
    for tt in t..=t + 300 {
        s.step(tt);
        ran |= s.ai.npcs[a].sub == sub::BOW_RUNNING_BEHIND_SHIELD_BEARER;
        paired |= s.ai.phalanx.bearer_of.get(&a) == Some(&g);
        if ran && paired && s.ai.npcs[a].sub != sub::BOW_RUNNING_BEHIND_SHIELD_BEARER {
            break;
        }
    }
    assert!(paired && ran, "archer: paired={paired} ran={ran} sub={}", sub::name(s.ai.npcs[a].sub));
    let (bp, ap) = (s.feet_of(gs), s.feet_of(asp));
    let gap = ground_gap(bp, ap);
    assert!(gap <= phalanx::ARCHER_BEHIND + phalanx::ARCHER_SLACK + 5.0, "behind the bearer: {gap}");
    assert!(ground_gap(ap, s.feet_of(h)) > ground_gap(bp, s.feet_of(h)), "on the far side of the shield");
}

/// Review R33 M2: with audio attached, a report bark that never starts (speaker without a soldier
/// voice, or dropped) ends the `0x60` wait at once; one that plays ends at its start tick plus the
/// WAV length in ticks (not the mixer's wall-clock playback), within the 150-tick timeout.
#[test]
fn report_bark_end_is_a_sim_tick_deadline() {
    let Some(gd) = test_game_data() else { return };
    let s0 = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let mut trig = crate::audio::triggers::GameplayAudio::new(&gd, &s0);
    let mut s = s0;
    let hero = s.heroes()[0];
    s.ai.radio_barks = vec![radio::RadioBark { sprite: hero, bark: radio::BARK_REPORT_BODY, flags: radio::BARK_FLAGS_REPORT }];
    trig.observe_tick(&s, 7, &[]);
    assert_eq!(trig.drain_bark_ends(), vec![(hero, 7)], "a bark that cannot start ends at once");

    let Some(g) = (0..s.ai.npcs.len()).find(|&j| {
        let n = &s.ai.npcs[j];
        n.role == Role::Guard
            && trig.actor_code(n.sprite).is_some_and(|c| matches!(c.to_ascii_uppercase().as_str(), "SDHL" | "SDLN" | "SDSW" | "SDBW" | "SDCB"))
    }) else {
        return;
    };
    let gs = s.ai.npcs[g].sprite;
    let mut audio = crate::audio::Audio::new_offline(&gd).unwrap();
    audio.set_camera_center(s.ai.pos(&s, g));
    s.ai.radio_barks = vec![radio::RadioBark { sprite: gs, bark: radio::BARK_REPORT_BODY, flags: radio::BARK_FLAGS_REPORT }];
    trig.observe_tick(&s, 20, &[]);
    // Dropped without flushing (audio discarded): ended at once.
    trig.discard_pending();
    assert_eq!(trig.drain_bark_ends(), vec![(gs, 20)]);
    trig.observe_tick(&s, 40, &[]);
    trig.flush(&mut audio);
    let ends = trig.drain_bark_ends();
    assert_eq!(ends.len(), 1);
    let (sp, end) = ends[0];
    assert_eq!(sp, gs);
    assert!((41..=40 + radio::REPORT_BARK_TIMEOUT).contains(&end), "end {end}");
    // Same input, same deadline: no dependence on playback progress.
    let _ = audio.render_frames(crate::audio::FRAMES_PER_TICK * 400);
    assert!(trig.drain_bark_ends().is_empty());
}

/// Game.exe has no sword-blow noise: what draws nearby soldiers to a fight is the victim's hit cry
/// (`0x48ec70`, noise type 7, 70 px), which `FUN_00433830` answers with SEEKING HEARDSTEPS (0xf8) at
/// the cry. A soldier farther than 70 px does not hear it [bin].
#[test]
fn hit_cry_draws_only_guards_within_70px() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::{Hit, noise_type};
    for (away, expect) in [(50.0f32, true), (110.0, false)] {
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let g = find_open_melee_guard(&s).expect("guard");
        let b = (0..s.ai.npcs.len())
            .find(|&i| {
                i != g
                    && s.ai.npcs[i].role == Role::Guard
                    && !s.sprites[s.ai.npcs[i].sprite].hidden
                    && s.sprites[s.ai.npcs[i].sprite].motion.as_deref().is_some_and(|m| m.area.is_some())
            })
            .expect("second guard");
        let (gs, bs) = (s.ai.npcs[g].sprite, s.ai.npcs[b].sprite);
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        for h in s.heroes() {
            s.sprites[h].hidden = true;
        }
        // Behind the guard, so only hearing can tell it.
        let f = s.ai.view(&s, g).forward();
        place_rel(&mut s, bs, gs, away, (-f.0, -f.1));
        let d = dist(s.feet_of(gs), s.feet_of(bs));
        s.on_npc_hit(bs, None, Hit { health: 1, ko: 0 });
        assert!(
            s.actions.stimuli.noises.iter().any(|n| n.source == bs && n.game_type == noise_type::CRY && n.radius == 70.0),
            "the hit NPC cries (type 7, 70): {:?}",
            s.actions.stimuli.noises
        );
        let mut heard = false;
        for t in 1..=5u64 {
            s.step(t);
            let n = &s.ai.npcs[g];
            heard |= n.main == main_state::SEEKING
                && matches!(n.sub, sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME | sub::SEEKING_HEARDSTEPS_REACTIONTIME | sub::SEEKING_JUST_WATCHING);
        }
        assert_eq!(heard, expect, "guard {d:.0} px from the cry: heard={heard}");
    }
}

/// `FUN_00433830` has no case for noise types 0 (projectile impact) and 4 / 5 / 6 (the startled
/// animal calls of `0x46f290`): a soldier ignores them even at its feet [bin].
#[test]
fn soldiers_ignore_projectile_and_animal_noise_types() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::noise_type as nt;
    for ty in [nt::PROJECTILE_IMPACT, nt::ANIMAL_1, nt::ANIMAL_5, nt::ANIMAL_3, nt::NONE] {
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let g = find_open_melee_guard(&s).expect("guard");
        let gs = s.ai.npcs[g].sprite;
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        for h in s.heroes() {
            s.sprites[h].hidden = true;
        }
        let at = s.feet_of(gs);
        let z = s.ai.point3(&s, gs)[2];
        s.actions.stimuli.noises.push(crate::actions::Noise {
            pos: at,
            z,
            radius: 500.0,
            source: usize::MAX,
            game_type: ty,
        });
        for t in 1..=5u64 {
            s.step(t);
        }
        assert_eq!(s.ai.npcs[g].main, main_state::DEFAULT, "noise type {ty} moved the guard");
    }
}

/// A sword duel posts no sword-blow noise (Game.exe has none); landed blows make the victim cry.
#[test]
fn sword_strikes_post_no_noise_only_victim_cries() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::{ActionEvent, NoiseKind, Order};
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let Some(g) = s.ai.npc_of(109).filter(|&g| s.ai.npcs[g].role == Role::Guard) else { return };
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes().into_iter().find(|&h| s.sprites[h].label.starts_with("RobinHood")).unwrap();
    lock_other_npcs(&mut s, &[g]);
    s.actions.auto_continue_melee = true;
    place_rel(&mut s, h, gs, 30.0, (1.0, 0.0));
    s.order_action(h, Order::Sword, gs).unwrap();
    let (mut landed, mut cries) = (0, 0);
    for t in 1..=600 {
        s.step(t);
        for e in s.drain_action_events() {
            match e {
                ActionEvent::Noise { kind: NoiseKind::Sword, .. } => panic!("sword-blow noise at tick {t}"),
                ActionEvent::Noise { kind: NoiseKind::Cry, source, .. } if source == gs => cries += 1,
                ActionEvent::Strike { by, target, health, ko, parried: false, .. }
                    if by == h && target == gs && (health > 0 || ko > 0) =>
                {
                    landed += 1
                }
                _ => {}
            }
        }
        if s.npc_disabled(gs) || s.hero_down(h) {
            break;
        }
    }
    assert!(landed > 0, "no blow landed");
    assert!(cries > 0, "{landed} blows landed but the guard never cried");
}

/// Footsteps (`FUN_00433830` types 3 / 0xd): a soldier with profile flag 0x10 only looks, side
/// glance included, and stays on his post; the others wait `T(60)` ticks scaled by intelligence
/// (`FUN_00438620`), face the noise, walk towards it and look around where they end up.
#[test]
fn footsteps_send_only_soldiers_free_to_leave_their_post() {
    let Some(gd) = test_game_data() else { return };
    let run = |flags: u8| {
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let g = find_open_melee_guard(&s).expect("guard");
        let gs = s.ai.npcs[g].sprite;
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        s.actions.set_soldier_flags(gs, flags);
        s.actions.set_soldier_rank(gs, 0);
        let (f, gp) = (s.ai.view(&s, g).forward(), s.ai.pos(&s, g));
        let at = (gp.0 + f.0 * 100.0, gp.1 + f.1 * 100.0 / Y_STRETCH);
        let mut ai = std::mem::take(&mut s.ai);
        ai.hear_noise(&mut s, g, at, crate::actions::noise_type::FOOTSTEPS, 0);
        let wait = ai.npcs[g].until;
        s.ai = ai;
        let intel = u64::from(s.soldier_raw_intel(gs));
        assert_eq!(wait, (60 * (100 - intel)) / 100 + 1, "T(60) with intel {intel}");
        let (mut subs, mut closest) = (vec![s.ai.npcs[g].sub], f32::MAX);
        for t in 1..=900u64 {
            s.step(t);
            if subs.last() != Some(&s.ai.npcs[g].sub) {
                subs.push(s.ai.npcs[g].sub);
            }
            closest = closest.min(dist(s.ai.pos(&s, g), at));
        }
        (subs, closest)
    };
    let (subs, closest) = run(0xf1);
    assert_eq!(
        subs,
        [
            sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME,
            sub::SEEKING_JUST_WATCHING,
            sub::SEEKING_JUST_WATCHING_SIDEWARDS,
            sub::ONPOST
        ]
    );
    assert!(closest > 50.0, "left his post (closest {closest})");
    let (subs, closest) = run(0xe1);
    assert_eq!(
        subs[..4],
        [
            sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME,
            sub::SEEKING_HEARDSTEPS_REACTIONTIME,
            sub::SEEKING_HEARDSTEPS,
            sub::SEEKPOINT_WATCHING
        ],
        "{subs:x?}"
    );
    assert!(!subs.contains(&sub::SEEKPOINT), "no seek point is visited: {subs:x?}");
    assert!(closest < 20.0 && subs.last() == Some(&sub::ONPOST), "closest {closest}, {subs:x?}");
}

/// An archer alone in the open (no shield bearer, no shooting path), with the hero `d` px ahead of
/// him.
fn archer_duel(gd: &crate::gamedata::GameData, d: f32) -> Option<(Scene, usize, usize)> {
    for m in ["H01_Lin_VL", "H02_Not_EC", "H03_Der_MK"] {
        let Ok(mut s) = Scene::load(gd, m) else { continue };
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        s.world.bushes.archery.clear();
        let h = s.heroes()[0];
        stand(&mut s, h);
        for g in 0..s.ai.npcs.len() {
            let gs = s.ai.npcs[g].sprite;
            if !s.ai.npcs[g].ranged || s.ai.npcs[g].role != Role::Guard || s.sprites[gs].hidden {
                continue;
            }
            let gp = s.ai.pos(&s, g);
            let f = s.ai.view(&s, g).forward();
            let Some(layer) = s.sprites[gs].motion.as_deref().map(|m| m.layer) else { continue };
            let at = (gp.0 + f.0 * d, gp.1 + f.1 * d / Y_STRETCH);
            let back = (gp.0 - f.0 * 120.0, gp.1 - f.1 * 120.0 / Y_STRETCH);
            if !s.ai.walk_ok(&s, g, gp, back) || s.nav.as_ref()?.locate(at, Some(layer)).is_none() {
                continue;
            }
            place_at(&mut s, h, at, layer);
            lock_other_npcs(&mut s, &[g]);
            attack(&mut s, g, h);
            return Some((s, g, h));
        }
    }
    None
}

/// `FUN_004303e0` code 0xa: the first arrow leaves after the aim time `(110 − skill) / 2` (`0x42af45`),
/// and the following ones are an aim time plus the shot apart; the archer never comes closer.
#[test]
fn archer_aims_before_each_shot() {
    use crate::actions::ActionEvent;
    let Some(gd) = test_game_data() else { return };
    let (mut s, g, h) = archer_duel(&gd, 250.0).expect("archer in the open");
    let gs = s.ai.npcs[g].sprite;
    let aim = u64::from((110 - s.ranged_skill(gs)) / 2);
    let start = s.ai.pos(&s, g);
    let mut shots = Vec::new();
    for t in 1..=600u64 {
        s.step(t);
        if let Some(x) = s.actions.heroes.get_mut(&h) {
            x.health = 10_000;
        }
        for e in s.drain_action_events() {
            if matches!(e, ActionEvent::ArrowShot { by, .. } if by == gs) {
                shots.push(t);
            }
        }
        if shots.len() == 3 {
            break;
        }
    }
    assert_eq!(shots.len(), 3, "{shots:?}, sub {}", sub::name(s.ai.npcs[g].sub));
    assert!(shots[0] > aim, "first shot at {} (aim {aim})", shots[0]);
    assert!(shots.windows(2).all(|w| w[1] - w[0] >= aim), "{shots:?} (aim {aim})");
    assert!(dist(s.ai.pos(&s, g), start) < 5.0, "the archer moved");
}

/// Code 0x14: every shot of a soldier takes an arrow; with none left and no reserve in the mission he
/// flees (`FUN_00433680` → code 3).
#[test]
fn archer_without_arrows_flees() {
    let Some(gd) = test_game_data() else { return };
    let (mut s, g, h) = archer_duel(&gd, 250.0).expect("archer in the open");
    assert!(s.ai.reserves.is_empty());
    let gs = s.ai.npcs[g].sprite;
    s.ai.archery.quiver.insert(gs, 2);
    let (mut shots, mut fled) = (0, None);
    for t in 1..=900u64 {
        s.step(t);
        s.actions.heroes.get_mut(&h).unwrap().health = 10_000;
        let shot = |e: &crate::actions::ActionEvent| matches!(e, crate::actions::ActionEvent::ArrowShot { by, .. } if *by == gs);
        shots += s.drain_action_events().iter().filter(|e| shot(e)).count();
        if s.ai.npcs[g].main == main_state::FLEEING {
            fled = Some(t);
            break;
        }
    }
    assert_eq!(shots, 2, "sub {}", sub::name(s.ai.npcs[g].sub));
    assert!(fled.is_some(), "still there with sub {}", sub::name(s.ai.npcs[g].sub));
    assert_eq!(s.ai.archery.quiver[&gs], 0);
    assert_ne!(s.ai.npcs[g].sub, sub::RUN_FOR_ARROWS);
}

/// `(6, 0xdf)`: an archer out of arrows runs to the house with the reserve, whatever he sees, and comes
/// away with 20 arrows, searching for the enemy.
#[test]
fn archer_fetches_arrows_from_the_reserve() {
    let Some(gd) = test_game_data() else { return };
    // Shipped reserves (last byte of the `CAVE` records, `0x4c2078`); one record per enterable house.
    let mut found = None;
    for (m, houses) in [("H07", vec![34]), ("S01", vec![7, 19, 37]), ("Str03", vec![2, 45, 67])] {
        let dir = gd.find(&["DATA", "Levels"]).unwrap();
        let name = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".rhm").map(str::to_string))
            .find(|n| n.starts_with(m))
            .unwrap();
        let mut s = Scene::load(&gd, &name).unwrap();
        assert_eq!(s.ai.reserves, houses, "{name}");
        let cave = &s.mission.raw.iter().find(|c| c.tag == "CAVE").unwrap().data;
        let n = u16::from_le_bytes([cave[0], cave[1]]) as usize;
        assert_eq!(n, s.level.buildings.iter().filter(|b| b.is_building).count(), "{name}");
        if found.is_some() {
            continue;
        }
        let h = s.heroes()[0];
        for g in 0..s.ai.npcs.len() {
            let gs = s.ai.npcs[g].sprite;
            if !s.ai.npcs[g].ranged || s.ai.npcs[g].role != Role::Guard || s.sprites[gs].hidden {
                continue;
            }
            lock_other_npcs(&mut s, &[g]);
            let p = s.ai.pos(&s, g);
            let layer = s.sprites[gs].motion.as_deref().unwrap().layer;
            place_at(&mut s, h, (p.0 + 60.0, p.1), layer);
            stand(&mut s, h);
            attack(&mut s, g, h);
            s.ai.npcs[g].sub = sub::BOW_LOADING;
            s.ai.archery.quiver.insert(gs, 0);
            let (mut ran, mut full) = (None, None);
            for t in 1..=6000u64 {
                s.step(t);
                s.actions.heroes.get_mut(&h).unwrap().health = 10_000;
                if ran.is_none() && s.ai.npcs[g].sub == sub::RUN_FOR_ARROWS {
                    ran = Some(t);
                }
                if s.ai.archery.quiver[&gs] == crate::ai::archery::QUIVER {
                    full = Some((t, s.ai.npcs[g].main));
                    break;
                }
                if ran.is_none() && t > 300 || ran.is_some() && s.ai.npcs[g].sub != sub::RUN_FOR_ARROWS {
                    break;
                }
            }
            if let Some((t, main)) = full {
                assert!(ran.is_some_and(|r| r < t));
                assert_eq!(main, main_state::SEEKING);
                found = Some((name.clone(), g));
                break;
            }
        }
    }
    assert!(found.is_some(), "nobody fetched arrows");
}

/// Codes 0xb and 0x12: a hero walking up to an archer drives him back sooner than one standing
/// still at the same distance (`FUN_00445510`), and one out of bow range is only watched.
#[test]
fn archer_retires_by_gait_and_watches_out_of_range() {
    let Some(gd) = test_game_data() else { return };
    let retires = |d: f32, away: bool, gait: Option<bool>| {
        let (mut s, g, h) = archer_duel(&gd, d).expect("archer in the open");
        let gp = s.ai.pos(&s, g);
        let hp = s.feet_of(h);
        let m = s.sprites[h].motion.as_deref_mut().unwrap();
        let to = crate::anim::dir_from_vector(gp.0 - hp.0, gp.1 - hp.1);
        m.dir = if away { (to + 8) & 15 } else { to };
        if let Some(run) = gait {
            m.running = run;
            m.path = vec![crate::nav::PathPoint { pos: gp, area: 0, layer: 0, link: None }];
            m.next = 0;
        }
        Ai::archer_in_danger(&s, gp, h)
    };
    assert!(!retires(170.0, false, None), "standing at 170 px");
    assert!(retires(140.0, false, None), "standing at 140 px");
    assert!(retires(170.0, false, Some(false)), "walking at 170 px");
    assert!(retires(260.0, false, Some(true)), "running at 260 px");
    assert!(!retires(90.0, true, Some(true)), "running away");

    let (mut s, g, h) = archer_duel(&gd, 300.0).expect("archer in the open");
    let gs = s.ai.npcs[g].sprite;
    let start = s.ai.pos(&s, g);
    // Same place, but out of a shorter bow's range.
    let f = s.ai.view(&s, g).forward();
    let far = (start.0 + f.0 * 450.0, start.1 + f.1 * 450.0 / Y_STRETCH);
    s.sprites[h].motion.as_deref_mut().unwrap().pos = far;
    let hp = far;
    let layer = s.sprites[h].motion.as_deref().map(|m| m.layer);
    let mut ai = std::mem::take(&mut s.ai);
    assert!(ai.chase_archer(&mut s, g, h, hp, layer, 1));
    assert_eq!((ai.npcs[g].sub, ai.npcs[g].next_act), (sub::BOW_OBSERVING, 51));
    s.ai = ai;
    assert!(!s.npc_busy(gs) && !s.sprites[gs].motion.as_deref().unwrap().is_moving());
}

/// Noise heights (`FUN_0048cca0` `noise+0x16` and `FUN_0048cec0` `(x, y + z, z)`): a guard on a
/// raised wall hears a cry on his own level 40 px away (previously `y` was not lifted by `z`, so
/// a 70 px cry on a high wall was unheard), ignores a 70 px cry on the ground directly below the
/// wall, and pending noise heights survive mission save/load (save v30).
#[test]
fn guard_on_wall_hears_same_level_noise_with_its_height() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::{Hit, Noise, noise_type};
    use crate::save::{SAVE_VERSION, SaveHeader, SessionState, decode_mission_save, encode_mission_save};

    // Find a raised guard (wall / parapet, z >= 80) in H02_Not_EC (Nottingham castle walls).
    let find_raised = |s: &Scene| {
        (0..s.ai.npcs.len()).find(|&k| {
            let n = &s.ai.npcs[k];
            n.role == Role::Guard
                && !s.sprites[n.sprite].hidden
                && s.ai.point3(s, n.sprite)[2] >= 80.0
        })
    };
    let setup = |mission: &str| {
        let mut s = Scene::load(&gd, mission).unwrap();
        let g = find_raised(&s).expect("raised guard on wall");
        let gs = s.ai.npcs[g].sprite;
        let other = (0..s.ai.npcs.len()).find(|&k| k != g && s.ai.npcs[k].role == Role::Guard).unwrap();
        let bs = s.ai.npcs[other].sprite;
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        for h in s.heroes() {
            s.sprites[h].hidden = true;
        }
        s.sprites[bs].hidden = false;
        let m = s.sprites[gs].motion.as_deref().unwrap().clone();
        let gz = s.ai.point3(&s, gs)[2];
        assert!(gz >= 80.0);
        (s, g, gs, bs, m, gz)
    };

    // 1. A hit cry from another NPC on the SAME wall 35 px away carries the wall's height and is heard.
    let (mut s, g, _gs, bs, m, gz) = setup("H02_Not_EC");
    let same_level = (m.pos.0 + 35.0, m.pos.1);
    {
        let bm = s.sprites[bs].motion.as_deref_mut().unwrap();
        (bm.pos, bm.area, bm.layer, bm.path, bm.next) = (same_level, m.area, m.layer, Vec::new(), 0);
        s.sprites[bs].pos = (same_level.0 as i32, same_level.1 as i32);
    }
    let cry_z = s.ai.point3(&s, bs)[2];
    assert!((cry_z - gz).abs() < 15.0, "cry source on same wall: gz={gz}, cry_z={cry_z}");
    s.on_npc_hit(bs, None, Hit { health: 1, ko: 0 });
    let cry = s
        .actions
        .stimuli
        .noises
        .iter()
        .find(|n| n.source == bs && n.game_type == noise_type::CRY)
        .copied()
        .expect("cry stimulus posted");
    assert!((cry.z - cry_z).abs() < 1e-3, "cry carries source height: {cry:?}");
    let mut heard = false;
    for t in 1..=5u64 {
        s.step(t);
        heard |= s.ai.npcs[g].main == main_state::SEEKING;
    }
    assert!(heard, "wall guard at z={gz:.1} should hear same-level cry at 35 px");

    // 2. A 70 px cry on the ground (z = 0) directly below the guard (same 3D X/Y footprint) is > 80 px away vertically -> unheard.
    let (mut s, g, gs, _bs, m, gz) = setup("H02_Not_EC");
    let g3 = s.ai.point3(&s, gs);
    let ground_below = (g3[0], g3[1]); // z = 0 -> noise_point3 = [g3[0], g3[1], 0]
    s.actions.stimuli.noises.push(Noise {
        pos: ground_below,
        z: 0.0,
        radius: 70.0,
        source: usize::MAX,
        game_type: noise_type::CRY,
    });
    for t in 1..=5u64 {
        s.step(t);
    }
    assert_eq!(s.ai.npcs[g].main, main_state::DEFAULT, "ground cry {gz:.1} px below wall must not be heard");

    // 3. Save v30 round-trip preserves pending noise height `z` and `Heard::z`.
    let mut s = Scene::load(&gd, "H02_Not_EC").unwrap();
    let expected_noise = Noise { pos: m.pos, z: gz, radius: 70.0, source: gs, game_type: noise_type::CRY };
    let expected_heard = crate::actions::Heard {
        pos: m.pos,
        z: gz,
        radius: 400.0,
        source: gs,
        kind: crate::actions::HeardKind::Whistle,
        to: None,
    };
    s.actions.stimuli.noises.push(expected_noise);
    s.actions.stimuli.heard.push(expected_heard);
    let hdr = SaveHeader {
        version: SAVE_VERSION,
        mission_name: "H02_Not_EC".into(),
        mission_title: "Test".into(),
        timestamp_secs: 0,
        sim_tick: 1,
        in_campaign: false,
        difficulty: crate::ui::Difficulty::default(),
    };
    let bytes = encode_mission_save(&hdr, &SessionState::default(), &s, None).unwrap();
    let decoded = decode_mission_save(&bytes).unwrap();
    let mut back = Scene::load(&gd, "H02_Not_EC").unwrap();
    decoded.restore(&mut back, None).unwrap();
    assert_eq!(back.actions.stimuli.noises, [expected_noise]);
    assert_eq!(back.actions.stimuli.heard, [expected_heard]);
}

/// An empty-quiver archer whose reserve door cannot be approached within `ARRIVED` (24 px) — e.g.
/// because `nav.resolve` snaps it 30 px short — must flee instead of looping forever in `RUN_FOR_ARROWS`.
/// Likewise, an archer on layer 0 directly under a layer-1 `NLIP` point must not claim `holding` there.
#[test]
fn archer_reserve_and_post_do_not_loop_or_match_wrong_layer() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "S01_Not_VL").unwrap();
    s.ai.perception = false;
    let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard && n.ranged).expect("an archer in S01");
    let gs = s.ai.npcs[g].sprite;
    let h = s.heroes()[0];
    // Find a reserve door and shift its `a.pos` 32 px off the walk area (still within `nav.resolve`'s
    // 48 px snap radius, so `go_to` succeeds and walks to the snapped point > 24 px away!).
    let (link_idx, door_area) = {
        let nav = s.nav.as_ref().unwrap();
        let mut door = 0;
        let mut building = 0;
        let mut found = None;
        for b in &s.level.buildings {
            let stocked = b.is_building && s.ai.reserves.contains(&building);
            building += usize::from(b.is_building);
            for di in door..door + b.doors.len() {
                if stocked && let Some(li) = nav.door_links.get(di).copied().flatten() {
                    found = Some((li, nav.links[li].a.area));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
            door += b.doors.len();
        }
        found.expect("reserve door in S01")
    };
    let nav = s.nav.as_ref().unwrap();
    // Pick a point outside `door_area` (32 px from an outline vertex) whose `resolve` snaps back > 25 px away.
    let shifted = nav.areas[door_area]
        .outline
        .iter()
        .find_map(|&v| {
            (0..16u8).find_map(|d| {
                let o = crate::actions::items::dir_offset(d, 32.0);
                let p = (v.0 + o.0, v.1 + o.1);
                (!nav.areas[door_area].contains(p)
                    && nav.resolve(p, Some(nav.areas[door_area].layer), 48).is_some_and(|(a, rp)| {
                        a == door_area && (rp.0 - p.0).hypot(rp.1 - p.1) > 25.0
                    }))
                .then_some(p)
            })
        })
        .expect("a point 32 px outside the door area");
    let (_, snapped) = nav.resolve(shifted, Some(nav.areas[door_area].layer), 48).unwrap();
    // Keep only this single reserve building and move its door point to `shifted`.
    s.ai.reserves.truncate(1);
    s.nav.as_mut().unwrap().links[link_idx].a.pos = shifted;
    // Place archer at `snapped` (so `go_to` returns true without moving, while `dist(snapped, shifted) > 24`!).
    {
        let m = s.sprites[gs].motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer, m.path, m.next) = (snapped, Some(door_area), s.nav.as_ref().unwrap().areas[door_area].layer, Vec::new(), 0);
        s.sprites[gs].pos = m.feet();
    }
    s.ai.archery.quiver.insert(gs, 0);
    {
        let n = &mut s.ai.npcs[g];
        (n.main, n.sub, n.target, n.until) = (main_state::FLEEING, sub::RUN_FOR_ARROWS, Some(h), u64::MAX);
    }
    for t in 1..=20 {
        s.step(t);
    }
    assert_ne!(s.ai.npcs[g].sub, sub::RUN_FOR_ARROWS, "archer stuck looping in RUN_FOR_ARROWS");

    // 2) Wrong-layer archery point: archer on layer 0 horizontally at (p.x, p.y) of a layer-1 shooting point
    // must NOT claim `holding: true` on the upper layer.
    let mpos = s.sprites[gs].motion.as_deref().unwrap().pos;
    let mlayer = s.sprites[gs].motion.as_deref().unwrap().layer;
    let upper = mlayer + 1;
    let path_idx = s.world.bushes.archery.len();
    s.world.bushes.archery.push(crate::formats::mission::ArcheryPath {
        area: 0,
        u: upper,
        poly: Vec::new(),
        points: vec![crate::formats::mission::ArcheryPoint {
            x: mpos.0.round() as u16,
            y: mpos.1.round() as u16,
            area: 0,
            u: upper,
            shoot: true,
            u2: 0,
        }],
    });
    let mut ai = std::mem::take(&mut s.ai);
    ai.archery.posts.insert(gs, crate::ai::archery::Post { path: path_idx, point: 0, dir: 1, holding: false });
    ai.npcs[g].main = main_state::ATTACKING;
    ai.npcs[g].sub = sub::ARCHER_FINAL_SPRINT;
    let _ = ai.archer_running(&mut s, g, mpos);
    assert!(!ai.holds_shooting_point(g), "archer on layer {mlayer} claimed holding on layer {upper}");
    s.ai = ai;

    // 3) `FUN_00417ed0`: arrow_reserve skips soldier-locked doors and hero-occupied buildings.
    let mut s2 = Scene::load(&gd, "S01_Not_VL").unwrap();
    s2.ai.perception = false;
    let g2 = s2.ai.npcs.iter().position(|n| n.role == Role::Guard && n.ranged).expect("an archer in S01");
    let h2 = s2.heroes()[0];
    let first_res = s2.ai.reserves[0];
    s2.ai.reserves = vec![first_res];
    let (li2, house2) = {
        let nav = s2.nav.as_ref().unwrap();
        let (mut door, mut bld, mut found) = (0usize, 0usize, None);
        for b in &s2.level.buildings {
            let is_target = b.is_building && bld == first_res;
            bld += usize::from(b.is_building);
            for di in door..door + b.doors.len() {
                if is_target && let Some(li) = nav.door_links.get(di).copied().flatten() {
                    found = Some((li, nav.links[li].b.area));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
            door += b.doors.len();
        }
        found.expect("first reserve door in S01")
    };
    assert!(s2.ai.arrow_reserve_for_test(&s2, g2).is_some(), "open empty reserve is chosen");
    {
        let m = s2.sprites[h2].motion.as_deref_mut().unwrap();
        m.area = Some(house2);
        m.climb.inside = true;
    }
    assert!(s2.ai.arrow_reserve_for_test(&s2, g2).is_none(), "hero-occupied reserve must be skipped");
    {
        let m = s2.sprites[h2].motion.as_deref_mut().unwrap();
        m.climb.inside = false;
    }
    s2.nav.as_mut().unwrap().links[li2].door_flags[1] = true;
    assert!(s2.ai.arrow_reserve_for_test(&s2, g2).is_none(), "soldier-locked reserve door must be skipped");
}

/// Guard `g` of H01 alone on his post, heroes out of the way.
fn lone_guard() -> Option<(Scene, usize, usize)> {
    let gd = test_game_data()?;
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("guard");
    let gs = s.ai.npcs[g].sprite;
    lock_other_npcs(&mut s, &[g]);
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    post_guard_here(&mut s, g);
    s.actions.set_soldier_rank(gs, 0);
    Some((s, g, gs))
}

fn with_ai<R>(s: &mut Scene, f: impl FnOnce(&mut Ai, &mut Scene) -> R) -> R {
    let mut ai = std::mem::take(&mut s.ai);
    let r = f(&mut ai, s);
    s.ai = ai;
    r
}

/// Case 0x69 (`0x4272e3`): an officer without initiative sends a man to a body more than 150 px off, who finds
/// it himself; he goes himself to a nearer one, and so does one with initiative and no men.
#[test]
fn officer_sends_a_man_to_a_far_body() {
    for (d, initiative, sends) in [(220.0, 0, true), (100.0, 0, false), (220.0, 60, false)] {
        let Some((mut s, o, os)) = lone_guard() else { return };
        let mut others = (0..s.ai.npcs.len()).filter(|&j| j != o && s.ai.npcs[j].role == Role::Guard && !s.sprites[s.ai.npcs[j].sprite].hidden);
        let (m, v) = (others.next().unwrap(), others.next().unwrap());
        let (ms, vs) = (s.ai.npcs[m].sprite, s.ai.npcs[v].sprite);
        (s.ai.npcs[m].locked, s.ai.npcs[m].locks) = (false, 0);
        s.set_soldier_profile_for_test(os, Some(1), None);
        s.set_soldier_profile_for_test(ms, Some(0), None);
        s.actions.set_soldier_quick_skill(os, initiative);
        let f = s.ai.view(&s, o).forward();
        place_rel(&mut s, ms, os, 60.0, (-f.0, -f.1));
        post_guard_here(&mut s, m);
        place_rel(&mut s, vs, os, d, f);
        s.on_npc_hit(vs, None, crate::actions::Hit { health: 500, ko: 0 });
        with_ai(&mut s, |ai, s| {
            ai.npcs[m].known.push(vs);
            ai.on_body_seen(s, o, vs, 0);
        });
        let (mut officer, mut man, mut found) = (Vec::new(), Vec::new(), false);
        for t in 1..=900 {
            s.step(t);
            for (k, subs) in [(o, &mut officer), (m, &mut man)] {
                if subs.last() != Some(&s.ai.npcs[k].sub) {
                    subs.push(s.ai.npcs[k].sub);
                }
            }
            found |= s.ai.npcs[m].body == Some(vs);
        }
        let case = format!("{d} px, initiative {initiative}: officer {officer:x?}, man {man:x?}");
        assert_eq!(officer.contains(&dispatch::WAIT_FOR_INSTRUCTED_SOLDIER), sends, "{case}");
        assert_eq!(officer.contains(&sub::SEEKING_BODY), !sends, "{case}");
        assert_eq!(found, sends, "{case}");
    }
}

/// A man sent to a body he has looked at before reports at once (`0x428799`).
#[test]
fn man_who_knows_the_body_reports_at_once() {
    let Some((mut s, o, os)) = lone_guard() else { return };
    let mut others = (0..s.ai.npcs.len()).filter(|&j| j != o && s.ai.npcs[j].role == Role::Guard && !s.sprites[s.ai.npcs[j].sprite].hidden);
    let (m, v) = (others.next().unwrap(), others.next().unwrap());
    let (ms, vs) = (s.ai.npcs[m].sprite, s.ai.npcs[v].sprite);
    (s.ai.npcs[m].locked, s.ai.npcs[m].locks) = (false, 0);
    s.set_soldier_profile_for_test(os, Some(1), None);
    s.set_soldier_profile_for_test(ms, Some(0), None);
    s.actions.set_soldier_quick_skill(os, 0);
    let f = s.ai.view(&s, o).forward();
    place_rel(&mut s, ms, os, 60.0, (-f.0, -f.1));
    post_guard_here(&mut s, m);
    place_rel(&mut s, vs, os, 220.0, f);
    s.on_npc_hit(vs, None, crate::actions::Hit { health: 500, ko: 0 });
    with_ai(&mut s, |ai, s| {
        ai.npcs[m].known.push(vs);
        ai.examined.insert((m, vs));
        ai.on_body_seen(s, o, vs, 0);
    });
    let (mut officer, mut man) = (Vec::new(), Vec::new());
    for t in 1..=900 {
        s.step(t);
        for (k, subs) in [(o, &mut officer), (m, &mut man)] {
            if subs.last() != Some(&s.ai.npcs[k].sub) {
                subs.push(s.ai.npcs[k].sub);
            }
        }
    }
    let case = format!("officer {officer:x?}, man {man:x?}");
    assert!(officer.contains(&dispatch::GET_REPORT) && man.contains(&dispatch::GIVE_REPORT), "{case}");
    assert!(!man.contains(&sub::SEEKING_BODY), "{case}");
    assert!(!radio_busy(&s, o) && !radio_busy(&s, m), "{case}");
}

/// `0x43c995`: a man on an errand reports a body to the officer who sent him, who then calls a group
/// (`0x58`); a member of a group runs back to him, who calls again only after a missing comrade (`0x69`).
#[test]
fn man_sent_out_reports_a_body_to_his_officer() {
    use radio::{REPORT_BODY, REPORT_ENEMY, REPORT_MISSING, Radio};
    let (alone, grouped) = (dispatch::WAIT_FOR_INSTRUCTED_SOLDIER, radio::OFFICER_WAIT_FOR_INSTRUCTED_GROUP);
    for (state, kind, calls) in [(alone, 2, true), (grouped, REPORT_MISSING, true), (grouped, REPORT_ENEMY, false)] {
        let Some((mut s, o, os)) = lone_guard() else { return };
        let m = (0..s.ai.npcs.len())
            .find(|&j| j != o && s.ai.npcs[j].role == Role::Guard && !s.sprites[s.ai.npcs[j].sprite].hidden)
            .unwrap();
        let ms = s.ai.npcs[m].sprite;
        (s.ai.npcs[m].locked, s.ai.npcs[m].locks) = (false, 0);
        s.set_soldier_profile_for_test(os, Some(1), None);
        s.set_soldier_profile_for_test(ms, Some(0), None);
        let f = s.ai.view(&s, o).forward();
        place_rel(&mut s, ms, os, 100.0, f);
        post_guard_here(&mut s, m);
        let at = s.ai.pos(&s, m);
        with_ai(&mut s, |ai, s| {
            ai.set(m, main_state::SEEKING, sub::SEEKPOINT, u64::MAX);
            ai.radio.insert(o, Radio { link: Some(m).filter(|_| state == alone), group: vec![m], kind, ..Default::default() });
            ai.set(o, main_state::SEEKING, state, 30);
            assert_eq!(ai.officer_waiting_for(m), Some(o));
            assert!(ai.report_to_officer(s, m, at, REPORT_BODY, 0));
        });
        assert_eq!(s.ai.npcs[m].sub, if state == alone { radio::RUNNING_TO_OFFICER } else { dispatch::RETURN_TO_OFFICER });
        let mut called = false;
        for t in 1..=600 {
            s.step(t);
            called |= s.ai.npcs[o].sub == radio::OFFICER_GET_ALERTING_REPORT;
        }
        assert_eq!(called, calls, "state {state:#x}, kind {kind}");
    }
}

/// The reporter points only when the officer does not deal with something as important (`0x42c664`).
#[test]
fn reporter_points_unless_the_officer_knows_worse() {
    use radio::{REPORT_BODY, REPORT_ENEMY, REPORT_MISSING, points_for};
    for k in [REPORT_MISSING, REPORT_BODY, REPORT_ENEMY] {
        assert!(points_for(k, 0));
        assert!(!points_for(k, REPORT_ENEMY));
    }
    assert!(points_for(REPORT_ENEMY, REPORT_BODY) && !points_for(REPORT_BODY, REPORT_MISSING));
}

/// A soldier leaves a body to an officer he sees who knows of it too (`0x443c40`).
#[test]
fn soldier_leaves_a_body_to_the_officer_who_saw_it() {
    for knows in [true, false] {
        let Some((mut s, g, gs)) = lone_guard() else { return };
        let mut others = (0..s.ai.npcs.len()).filter(|&j| j != g && s.ai.npcs[j].role == Role::Guard && !s.sprites[s.ai.npcs[j].sprite].hidden);
        let (o, v) = (others.next().unwrap(), others.next().unwrap());
        let (os, vs) = (s.ai.npcs[o].sprite, s.ai.npcs[v].sprite);
        (s.ai.npcs[o].locked, s.ai.npcs[o].locks) = (false, 0);
        s.set_soldier_profile_for_test(os, Some(1), None);
        let f = s.ai.view(&s, g).forward();
        place_rel(&mut s, os, gs, 80.0, f);
        place_rel(&mut s, vs, gs, 160.0, f);
        s.on_npc_hit(vs, None, crate::actions::Hit { health: 500, ko: 0 });
        let left = with_ai(&mut s, |ai, s| {
            if knows {
                ai.npcs[o].known.push(vs);
            }
            ai.on_body_seen(s, g, vs, 0);
            ai.delegate_body(s, g, 20)
        });
        assert_eq!(left, knows);
        assert_eq!(s.ai.npcs[g].sub == dispatch::ASKING_OFFICER, knows);
    }
}

/// `FUN_0047cb00`: two who crossed swords stay opponents up to the longer reach of the two, whatever the
/// guard does; not beyond, and not when one is down.
#[test]
fn sword_opponents_last_up_to_the_reach() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let h = (0..s.sprites.len()).find(|&i| s.sprites[i].kind == SpriteKind::Hero).unwrap();
    s.sprites[h].hidden = false;
    let reach = [h, gs].into_iter().filter_map(|i| s.sword_of(i)).map(|p| p.dist[3]).max().unwrap();
    let at = |s: &mut Scene, d: f32, state: u8| {
        place_rel(s, h, gs, d, (1.0, 0.0));
        (s.ai.npcs[g].sub, s.ai.npcs[g].target) = (state, Some(h));
        with_ai(s, |ai, s| {
            ai.update_fights(s);
            ai.has_opponents(s, h)
        })
    };
    let run = sub::RUNNING_TO_ENEMY;
    assert!(!at(&mut s, 60.0, run));
    assert!(at(&mut s, 60.0, sub::SWORDFIGHT));
    assert!(at(&mut s, f32::from(reach) - 5.0, run));
    assert!(!at(&mut s, f32::from(reach) + 5.0, run));
    assert!(!at(&mut s, 60.0, run), "only a new exchange begins it again");
}

#[test]
fn incapacitated_or_absent_swordsman_stops_counting_even_with_his_last_ai_state() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let h = s.sprites.iter().position(|s| s.kind == SpriteKind::Hero).unwrap();
    s.sprites[h].hidden = false;
    place_rel(&mut s, h, gs, 60.0, (1.0, 0.0));
    (s.ai.npcs[g].sub, s.ai.npcs[g].target) = (sub::SWORDFIGHT, Some(h));
    let fighting = |s: &mut Scene| with_ai(s, |ai, s| {
        ai.update_fights(s);
        ai.has_opponents(s, h)
    });
    assert!(fighting(&mut s));
    s.sprites[gs].hidden = true;
    assert!(!fighting(&mut s));
    s.sprites[gs].hidden = false;
    assert!(fighting(&mut s));
    s.actions.npcs.get_mut(&gs).unwrap().netted = Some(0);
    s.ai.set_item_state(gs, main_state::WONDERING, sub::UNDER_NET, u64::MAX);
    assert!(!fighting(&mut s));
    assert!(!s.ai.fights.contains(&(h, gs)));
    s.actions.npcs.get_mut(&gs).unwrap().netted = None;
    (s.ai.npcs[g].sub, s.ai.npcs[g].target) = (sub::SWORDFIGHT, Some(h));
    assert!(fighting(&mut s));
    s.on_npc_hit(gs, None, crate::actions::Hit { health: 500, ko: 0 });
    assert!(!fighting(&mut s));
}

/// `FUN_0043d530` → `FUN_00412240(pos, !flags >> 2 & 1)`: a searcher runs from stop to stop, with flag
/// 4 he walks.
#[test]
fn searcher_runs_between_stops_unless_flag_4() {
    for (flags, run) in [(SEEK_FLAG_LOST_ENEMY, true), (SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_WALK, false)] {
        let Some((mut s, g, gs)) = lone_guard() else { return };
        let at = s.ai.pos(&s, g);
        with_ai(&mut s, |ai, s| ai.start_seek_search_with_flags(s, g, at, 400.0, flags, 0));
        let mut legs = 0;
        for t in 1..=600u64 {
            s.step(t);
            let m = s.sprites[gs].motion.as_deref().unwrap();
            if s.ai.npcs[g].sub == sub::SEEKPOINT && m.is_moving() {
                assert_eq!(m.running, run, "flags {flags:#x}");
                legs += 1;
            }
        }
        assert!(legs > 0, "flags {flags:#x}: he never left");
    }
}

/// `0x427bb0..0x427c61`: on arrival the looks back to where he came from are dropped.
#[test]
fn searcher_does_not_look_back_the_way_he_came() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let at = s.ai.pos(&s, g);
    with_ai(&mut s, |ai, s| {
        ai.start_seek_search_with_flags(s, g, at, 0.0, SEEK_FLAG_LOOK_DIRECTED, 0);
        ai.face(s, g, 3);
        ai.seek_queue.get_mut(&gs).unwrap().front_mut().unwrap().dirs = (0..16).collect();
        ai.arrive_at_seek(s, g, 0);
    });
    let first = s.sprites[gs].motion.as_deref().unwrap().dir;
    let mut looks: Vec<u8> = s.ai.seek_queue_of(gs).unwrap()[0].dirs.iter().copied().chain([first]).collect();
    looks.sort_unstable();
    assert_eq!(looks, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 13, 14, 15], "facing 3, so 10..=12 are behind him");
}

/// An unreachable search spot is skipped like any other stop (`0x42cdc8`): back to duty.
#[test]
fn unreachable_search_spot_is_skipped() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    with_ai(&mut s, |ai, s| ai.start_seek_search_with_flags(s, g, (-9000.0, -9000.0), 0.0, SEEK_FLAG_LOOK_DIRECTED, 0));
    assert_eq!(s.ai.npcs[g].main, main_state::DEFAULT);
    assert!(s.ai.seek_queue_of(gs).is_none());
}

/// `FUN_00438cb0(0xf)`: busy guards in WONDERING / SEEKING only mind what matters more than what they
/// are doing. Searching is rank 5, a noise 2, the steps of a fighting hero 9, a shot 10.
#[test]
fn busy_guard_is_deaf_to_lesser_noises() {
    use crate::actions::noise_type as nt;
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let me = s.ai.pos(&s, g);
    let at = (me.0 + 60.0, me.1);
    let start = |s: &mut Scene| {
        with_ai(s, |ai, s| ai.start_seek_search_with_flags(s, g, me, 0.0, SEEK_FLAG_LOOK_DIRECTED, 0));
        assert_eq!((s.ai.npcs[g].main, s.ai.npcs[g].sub), (main_state::SEEKING, sub::SEEKPOINT_WATCHING));
    };
    for ty in [nt::FOOTSTEPS, nt::CRY, nt::WHISTLE, nt::NET_WRIGGLE] {
        start(&mut s);
        with_ai(&mut s, |ai, s| ai.hear_noise(s, g, at, ty, 0));
        assert_eq!(s.ai.npcs[g].sub, sub::SEEKPOINT_WATCHING, "a searcher minded noise {ty}");
    }
    with_ai(&mut s, |ai, s| ai.hear_noise(s, g, at, nt::FIGHT_STEPS, 0));
    assert_eq!(s.ai.npcs[g].sub, sub::SEEKING_HEARDSTEPS_REACTIONTIME, "deaf to a fight");
    // Now only a fight or more gets through, and that survives a save.
    let mut w = crate::save::codec::BinWriter::new();
    s.ai.serialize_script_watch(&mut w);
    let bytes = w.into_bytes();
    s.ai.attention.clear();
    s.ai.restore_script_watch(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
    assert!(!s.ai.attends(g, attention::BODY) && s.ai.attends(g, attention::FIGHT_STEPS));
    // Back on duty he hears everything again.
    with_ai(&mut s, |ai, s| {
        ai.resume(s, g);
        ai.hear_noise(s, g, at, nt::FOOTSTEPS, 0);
    });
    assert_eq!(s.ai.npcs[g].sub, sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME);
    // After a noise of rank 2 another one is heard.
    s.actions.set_soldier_rank(gs, 0);
    s.ai.npcs[g].sub = sub::SEEKING_HEARDSTEPS;
    with_ai(&mut s, |ai, s| ai.hear_noise(s, g, at, nt::CRY, 0));
    assert_eq!(s.ai.npcs[g].sub, sub::SEEKING_HEARDSTEPS_REACTIONTIME);
}

fn post_arrow_hit(s: &mut Scene, victim: usize, from: Vec2) {
    let h = *s.actions.heroes.keys().min().unwrap();
    s.actions.stimuli.arrow_hits.push(crate::actions::ArrowHit { victim, shooter: h, from, layer: 0 });
    s.actions.stimuli.hits.push((victim, Some(h)));
}

/// `EVENT-GET-ARROW` (`FUN_00433f90`): the soldier does not know who shot him. He turns to a spot near
/// where the arrow came from, his neighbours look there too, he runs there, looks around, goes back.
#[test]
fn shot_soldier_runs_to_where_the_arrow_came_from() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let mate = (0..s.ai.npcs.len()).find(|&j| j != g && s.ai.npcs[j].role == Role::Guard && !s.sprites[s.ai.npcs[j].sprite].hidden).unwrap();
    let ms = s.ai.npcs[mate].sprite;
    s.ai.npcs[mate].locks = 0;
    s.ai.npcs[mate].locked = false;
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, ms, gs, 120.0, (-f.0, -f.1));
    post_guard_here(&mut s, mate);
    let me = s.ai.pos(&s, g);
    let from = (me.0 + f.0 * 150.0, me.1 + f.1 * 150.0 / Y_STRETCH);
    s.ai.seek_points.clear(); // no better guess than the place itself
    post_arrow_hit(&mut s, gs, from);
    let mut subs = Vec::new();
    let mut closest = f32::MAX;
    let mut mate_looked = false;
    for t in 1..=1500u64 {
        s.step(t);
        let n = &s.ai.npcs[g];
        assert!(n.main < main_state::ATTACKING && n.target.is_none(), "he knows who shot him");
        if subs.last() != Some(&n.sub) {
            subs.push(n.sub);
        }
        if n.sub == sub::SEEKING_ARROW
            && let Some(m) = s.sprites[gs].motion.as_deref().filter(|m| m.is_moving())
        {
            assert!(m.running);
        }
        mate_looked |= s.ai.npcs[mate].sub == sub::WONDERING_WATCHING && s.ai.npcs[mate].last_seen == from;
        closest = closest.min(dist(s.ai.pos(&s, g), from));
        if n.main == main_state::DEFAULT {
            break;
        }
    }
    assert_eq!(subs[..3], [sub::ARROW_REACTIONTIME, sub::SEEKING_ARROW, sub::SEEKPOINT_WATCHING], "{subs:x?}");
    assert!(mate_looked, "the comrade 120 px away did not look");
    assert!(closest < 20.0, "stopped {closest} px short");
    assert_eq!(s.ai.npcs[g].main, main_state::DEFAULT, "{subs:x?}");
}

/// The rest of `FUN_00433f90`: a searching soldier runs at once, an officer stays and calls his men, a
/// fighting soldier and a civilian do nothing; a script's queue keeps the event.
#[test]
fn shot_reaction_depends_on_rank_and_state() {
    let Some((mut s, g, gs)) = lone_guard() else { return };
    let me = s.ai.pos(&s, g);
    let from = (me.0 + 150.0, me.1);
    with_ai(&mut s, |ai, s| {
        ai.start_seek_search_with_flags(s, g, me, 0.0, SEEK_FLAG_LOOK_DIRECTED, 10);
        ai.on_shot(s, g, from, 0, 10);
    });
    assert_eq!((s.ai.npcs[g].sub, s.ai.npcs[g].until), (sub::ARROW_REACTIONTIME, 11));
    // A noise does not distract him now.
    with_ai(&mut s, |ai, s| ai.hear_noise(s, g, me, crate::actions::noise_type::FIGHT_STEPS, 10));
    assert_eq!(s.ai.npcs[g].sub, sub::ARROW_REACTIONTIME);

    with_ai(&mut s, |ai, s| {
        ai.set(g, main_state::ATTACKING, sub::SWORDFIGHT, 50);
        ai.on_shot(s, g, from, 0, 20);
    });
    assert_eq!(s.ai.npcs[g].sub, sub::SWORDFIGHT);

    // Officer with a soldier in reach.
    let mate = (0..s.ai.npcs.len()).find(|&j| j != g && s.ai.npcs[j].role == Role::Guard && !s.sprites[s.ai.npcs[j].sprite].hidden).unwrap();
    let ms = s.ai.npcs[mate].sprite;
    (s.ai.npcs[mate].locks, s.ai.npcs[mate].locked) = (0, false);
    s.actions.set_soldier_rank(ms, 0);
    s.actions.set_soldier_rank(gs, 1);
    place_rel(&mut s, ms, gs, 80.0, (1.0, 0.0));
    post_guard_here(&mut s, mate);
    with_ai(&mut s, |ai, s| {
        ai.resume(s, g);
        ai.on_shot(s, g, from, 0, 100);
        assert_eq!((ai.npcs[g].sub, ai.npcs[g].until), (sub::ARROW_JUST_WATCHING, 100 + SHOT_OFFICER_TICKS));
        assert_eq!(ai.npcs[mate].sub, sub::WONDERING_WATCHING);
        assert!(ai.behave_shot(s, g, 100 + SHOT_OFFICER_TICKS));
    });
    assert_eq!(s.ai.npcs[g].sub, radio::OFFICER_WAIT_FOR_GROUP);
    assert_eq!(s.ai.npcs[mate].sub, radio::GROUP_CALLED_BY_OFFICER);

    let c = (0..s.ai.npcs.len()).find(|&j| s.ai.npcs[j].role == Role::Civilian && !s.sprites[s.ai.npcs[j].sprite].hidden).unwrap();
    let before = (s.ai.npcs[c].main, s.ai.npcs[c].sub);
    with_ai(&mut s, |ai, s| ai.on_shot(s, c, from, 0, 100));
    assert_eq!((s.ai.npcs[c].main, s.ai.npcs[c].sub), before);

    // Script-held with a queue.
    let ev = QueuedEvent::Shot { pos: from, layer: 2 };
    s.ai.script_watch.insert(gs, ScriptWatch::Queue);
    assert!(s.ai.queue_script_event(gs, ev));
    let mut w = crate::save::codec::BinWriter::new();
    s.ai.serialize_script_watch(&mut w);
    let bytes = w.into_bytes();
    s.ai.queued_events.clear();
    s.ai.restore_script_watch(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
    assert_eq!(s.ai.queued_events[&gs], [ev]);
}

/// The guess of `FUN_004139d0(pos, 0.3, 0)`: a seek point within 30 % of the distance, else the spot.
#[test]
fn shot_soldier_guesses_a_seek_point_near_the_archer() {
    let Some((mut s, g, _)) = lone_guard() else { return };
    let me = s.ai.pos(&s, g);
    let from = (me.0 + 200.0, me.1);
    let mk = |dx: f32, layer: u16| SeekPoint { pos: (from.0 + dx, from.1), area: 0, layer, dirs: vec![0], busy: 0, taken: false };
    with_ai(&mut s, |ai, s| {
        ai.seek_points = vec![mk(70.0, 0), mk(50.0, 0), mk(10.0, 1)];
        for _ in 0..20 {
            assert_eq!(ai.shot_guess(s, g, from, 0), (from.0 + 50.0, from.1));
        }
        ai.seek_points.truncate(1);
        assert_eq!(ai.shot_guess(s, g, from, 0), from);
    });
}

// ---------------------------------------------------------------------- patrols (`ai::patrol`)

/// A mission after `ticks` calm ticks: every patrol walks in formation.
fn patrol_scene(gd: &crate::gamedata::GameData, m: &str, ticks: u64) -> Scene {
    let mut s = Scene::load(gd, m).unwrap();
    s.ai.perception = false;
    for t in 1..=ticks {
        s.step(t);
    }
    s.ai.perception = true;
    s
}

/// Let only NPC `i` hear a noise of type `ty` (dropped at their feet) in step `tick`; returns its spot.
fn noise_at(s: &mut Scene, i: usize, ty: u8, tick: u64) -> Vec2 {
    let si = s.ai.npcs[i].sprite;
    let (pos, z) = (s.feet_of(si), s.ai.point3(s, si)[2]);
    s.actions.stimuli.noises.push(crate::actions::Noise { pos, z, radius: 15.0, source: usize::MAX, game_type: ty });
    s.step(tick);
    s.actions.stimuli.noises.clear();
    pos
}

fn mains(s: &Scene, who: &[usize]) -> Vec<u8> {
    who.iter().map(|&j| s.ai.npcs[j].main).collect()
}

/// `FUN_0041a530` / `FUN_00551530` / `FUN_0041be60`: on real patrols the men keep their two files on
/// the chief's trail all the way round his route.
#[test]
fn patrol_men_follow_their_chief_in_files() {
    let Some(gd) = test_game_data() else { return };
    for (m, c) in [("S02_Lei_MP", 46), ("H07_Not_MK", 150), ("H03_Der_MK", 42), ("H12_Not_MP", 165)] {
        let mut s = Scene::load(&gd, m).unwrap();
        s.ai.perception = false;
        let men = s.ai.npcs[c].squad.clone();
        assert!(men.len() >= 4, "{m}: patrol of {c}");
        let (start, mut far, mut worst, mut samples) = (s.ai.pos(&s, c), 0.0f32, 0.0f32, 0);
        for t in 1..=3000 {
            s.step(t);
            let cp = s.ai.pos(&s, c);
            far = far.max(dist(cp, start));
            if t < 300 || t % 10 != 0 {
                continue;
            }
            samples += 1;
            assert_eq!(s.ai.patrol_men(c).len(), men.len(), "{m} {t}: nobody lost");
            let reach = 30.0 * men.len().div_ceil(2) as f32;
            for &j in &men {
                assert!(matches!(s.ai.npcs[j].sub, patrol::ENROUTE | patrol::WAITING | patrol::RUNNING), "{m} {t}: {j} {:x}", s.ai.npcs[j].sub);
                worst = worst.max(dist(s.ai.pos(&s, j), cp) - reach);
            }
        }
        assert!(samples > 200 && far > 150.0, "{m}: the chief walked {far}");
        assert!(worst < 70.0, "{m}: a man {worst} px behind his rank");
    }
}

/// `FUN_0044d750`: what one man hears goes to his chief and from him to all his men, in one tick. The
/// same noise again is swallowed; a chief who is busy passes nothing on.
#[test]
fn patrol_passes_a_noise_through_the_chief() {
    use crate::actions::noise_type as nt;
    let Some(gd) = test_game_data() else { return };
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let c = 30;
    let men = s.ai.patrol_men(c).to_vec();
    assert_eq!(men.len(), 4);
    let all: Vec<usize> = std::iter::once(c).chain(men.iter().copied()).collect();
    let at = noise_at(&mut s, men[3], nt::FOOTSTEPS, 401);
    for &j in &all {
        let n = &s.ai.npcs[j];
        assert_eq!((n.main, n.sub, n.last_seen), (main_state::SEEKING, sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME, at), "{j}");
    }
    assert_eq!(s.ai.patrols.last_event[&c], QueuedEvent::Noise { pos: at, ty: nt::FOOTSTEPS, radius: 15.0 });

    // All calm again, the same noise from the same spot: nobody minds it (`FUN_0040f840`).
    let ev = QueuedEvent::Noise { pos: at, ty: nt::FOOTSTEPS, radius: 15.0 };
    let calm = |s: &mut Scene| {
        for &j in &all {
            s.ai.set(j, main_state::DEFAULT, patrol::WAITING, u64::MAX);
        }
    };
    let tell = |s: &mut Scene, j: usize, ev: QueuedEvent| {
        let mut ai = std::mem::take(&mut s.ai);
        ai.handle_event(s, j, ev, false, 402);
        s.ai = ai;
    };
    calm(&mut s);
    tell(&mut s, men[1], ev);
    assert_eq!(mains(&s, &all), [main_state::DEFAULT; 5]);
    // Another spot counts as another noise.
    tell(&mut s, men[1], QueuedEvent::Noise { pos: (at.0 + 1.0, at.1), ty: nt::FOOTSTEPS, radius: 15.0 });
    assert_eq!(mains(&s, &all), [main_state::SEEKING; 5]);

    // The chief is searching: the man reacts by himself.
    calm(&mut s);
    s.ai.set(c, main_state::SEEKING, sub::SEEKPOINT_WATCHING, u64::MAX);
    tell(&mut s, men[1], QueuedEvent::Noise { pos: (at.0 + 2.0, at.1), ty: nt::FOOTSTEPS, radius: 15.0 });
    assert_eq!(mains(&s, &men), [1, 3, 1, 1]);
    // So does a man who runs after the others, and one who does not see the chief.
    for lost in [false, true] {
        calm(&mut s);
        if lost {
            let m = s.sprites[s.ai.npcs[men[1]].sprite].motion.as_deref_mut().unwrap();
            m.pos.0 += 3000.0;
        } else {
            s.ai.set(men[1], main_state::DEFAULT, patrol::RUNNING, u64::MAX);
        }
        tell(&mut s, men[1], QueuedEvent::Noise { pos: (at.0 + 3.0, at.1), ty: nt::FOOTSTEPS, radius: 15.0 });
        assert_eq!(mains(&s, &all), [1, 1, 3, 1, 1], "lost {lost}");
    }
    // What the chief notices himself reaches the men he sees, not the lost one.
    calm(&mut s);
    tell(&mut s, c, QueuedEvent::Noise { pos: (at.0 + 4.0, at.1), ty: nt::FOOTSTEPS, radius: 15.0 });
    assert_eq!(mains(&s, &all), [3, 3, 1, 3, 3]);

    // The patrol in the raised courtyard of S02: all see the chief there (round 53 heights).
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let men = s.ai.patrol_men(46).to_vec();
    noise_at(&mut s, men[3], nt::FOOTSTEPS, 401);
    assert_eq!((mains(&s, &men), s.ai.npcs[46].main), (vec![3; 4], main_state::SEEKING));
}

/// `FUN_0042e450`: sightings, bodies, shots, shadows and "look there" calls take the same way, an
/// apple in the visor does not.
#[test]
fn patrol_passes_sightings_bodies_and_shots() {
    let Some(gd) = test_game_data() else { return };
    let c = 150;
    let scene = || patrol_scene(&gd, "H07_Not_MK", 400);
    let fresh = scene();
    let men = fresh.ai.patrol_men(c).to_vec();
    let all: Vec<usize> = std::iter::once(c).chain(men.iter().copied()).collect();
    assert_eq!(all.len(), 5);
    let at = fresh.ai.pos(&fresh, men[0]);
    let hero = fresh.heroes().into_iter().find(|&h| !fresh.sprites[h].hidden).unwrap();
    let tell = |ev: QueuedEvent| {
        let mut s = scene();
        let mut ai = std::mem::take(&mut s.ai);
        ai.handle_event(&mut s, men[2], ev, false, 401);
        s.ai = ai;
        s
    };
    let s = tell(QueuedEvent::View(hero));
    for &j in &all {
        assert_eq!((s.ai.npcs[j].main, s.ai.npcs[j].target), (main_state::ATTACKING, Some(hero)), "{j}");
    }
    assert_eq!(mains(&tell(QueuedEvent::Shot { pos: (at.0 + 200.0, at.1), layer: 0 }), &all), [main_state::SEEKING; 5]);
    let s = tell(QueuedEvent::Shadow { hero, pos: at });
    assert!(all.iter().all(|&j| s.ai.npcs[j].sub == sub::LOOKING_SHADOW));
    let s = tell(QueuedEvent::LookThere { pos: at });
    assert!(all.iter().all(|&j| s.ai.npcs[j].sub == sub::WONDERING_WATCHING));
    assert_eq!(mains(&tell(QueuedEvent::Apple { pos: at }), &all), [1, 1, 1, 2, 1]);

    // A real body in front of the last man only.
    let mut s = scene();
    let victim = (0..s.ai.npcs.len())
        .find(|&i| !all.contains(&i) && s.ai.npcs[i].role == Role::Guard && s.ai.npcs[i].squad.is_empty() && !s.sprites[s.ai.npcs[i].sprite].hidden)
        .unwrap();
    let b = s.ai.npcs[victim].sprite;
    s.on_npc_hit(b, None, crate::actions::Hit { health: 1, ko: 1000 });
    let layer = s.sprites[s.ai.npcs[c].sprite].motion.as_deref().unwrap().layer;
    place_at(&mut s, b, at, layer);
    let mut ai = std::mem::take(&mut s.ai);
    ai.handle_event(&mut s, men[2], QueuedEvent::Body(b), false, 401);
    s.ai = ai;
    for &j in &all {
        assert_eq!((s.ai.npcs[j].sub, s.ai.npcs[j].body), (sub::BODY_REACTIONTIME, Some(b)), "{j}");
    }
}

/// A script-held man keeps (or loses) what his chief tells him like any other event and, let go, does
/// not pass it on again.
#[test]
fn script_held_patrol_man_queues_or_drops_relayed_events() {
    use crate::actions::noise_type as nt;
    let Some(gd) = test_game_data() else { return };
    for watch in [ScriptWatch::Queue, ScriptWatch::Drop] {
        let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
        let c = 30;
        let men = s.ai.patrol_men(c).to_vec();
        let held = s.ai.npcs[men[0]].sprite;
        s.ai.set_lock(held, LockOwner::Script, true);
        s.ai.set_script_watch(held, Some(watch));
        let at = noise_at(&mut s, men[3], nt::FOOTSTEPS, 401);
        assert_eq!(mains(&s, &men), [1, 3, 3, 3]);
        let ev = QueuedEvent::Noise { pos: at, ty: nt::FOOTSTEPS, radius: 15.0 };
        if watch == ScriptWatch::Drop {
            assert!(!s.ai.queued_events.contains_key(&held));
            continue;
        }
        assert_eq!(s.ai.queued_events[&held], [Queued { ev, relayed: true }]);
        for &j in men.iter().skip(1).chain([&c]) {
            s.ai.set(j, main_state::DEFAULT, patrol::WAITING, u64::MAX);
        }
        s.ai.set_lock(held, LockOwner::Script, false);
        s.ai.set_script_watch(held, None);
        s.step(402);
        assert_eq!(mains(&s, &men), [3, 1, 1, 1], "only he reacts");
    }
}

/// The alarm breaks the formation up; afterwards everybody finds back to the chief (`FUN_00411a00`,
/// GOTOCHIEF) and the files form again.
#[test]
fn patrol_forms_again_after_an_alarm() {
    let Some(gd) = test_game_data() else { return };
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let c = 30;
    let men = s.ai.patrol_men(c).to_vec();
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    noise_at(&mut s, men[3], crate::actions::noise_type::FOOTSTEPS, 401);
    assert!(mains(&s, &men).iter().all(|&m| m == main_state::SEEKING));
    let mut back = None;
    for t in 402..6000 {
        s.step(t);
        let cp = s.ai.pos(&s, c);
        let formed = s.ai.npcs[c].main == main_state::DEFAULT
            && s.ai.patrol_men(c).len() == 4
            && men.iter().all(|&j| matches!(s.ai.npcs[j].sub, patrol::ENROUTE | patrol::WAITING) && dist(s.ai.pos(&s, j), cp) < 130.0);
        if formed {
            back = Some(t);
            break;
        }
    }
    assert!(back.is_some(), "apart: {:x?}", men.iter().chain([&c]).map(|&j| (j, s.ai.npcs[j].main, s.ai.npcs[j].sub)).collect::<Vec<_>>());
}

/// Natives 218 / 219 (`0x57aa70`, `FUN_0041b0e0`): a new man falls in, a dissolved patrol goes back to
/// its posts.
#[test]
fn script_subordinates_join_and_leave_the_patrol() {
    let Some(gd) = test_game_data() else { return };
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let c = 46;
    let chief = s.ai.npcs[c].sprite;
    let men = s.ai.patrol_men(c).to_vec();
    let mut ai = std::mem::take(&mut s.ai);
    ai.remove_subordinates(&mut s, chief);
    assert!(ai.patrol_men(c).is_empty() && men.iter().all(|&j| ai.patrol_chief(j).is_none()));
    assert!(men.iter().all(|&j| !matches!(ai.npcs[j].sub, patrol::ENROUTE | patrol::WAITING | patrol::GOTOCHIEF)));
    ai.add_subordinate(&s, chief, ai.npcs[men[0]].sprite);
    assert_eq!(ai.patrol_men(c), [men[0]]);
    s.ai = ai;
    s.ai.perception = false;
    for t in 401..1200 {
        s.step(t);
    }
    let d = |j: usize| dist(s.ai.pos(&s, j), s.ai.npcs[j].home.0);
    assert!(matches!(s.ai.npcs[men[0]].sub, patrol::ENROUTE | patrol::WAITING), "{:x}", s.ai.npcs[men[0]].sub);
    assert!(men[1..].iter().all(|&j| d(j) < 5.0), "at their posts again");
}

/// `FUN_004334b0` (AI `+0x285`): an archer above his enemy bends over the parapet (85, 87, 234),
/// aims bent (236) and shoots straight down (237); with the enemy gone he waits bent for 500 ticks
/// (`(4, 0xd5)`) and stands up again (235). The pose survives a save (v36).
#[test]
fn archer_bends_over_the_parapet_and_stands_up_again() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::ids;
    let mut done = false;
    'missions: for name in missions(&gd) {
        let Ok(mut s) = Scene::load(&gd, &name) else { continue };
        let Some(&h) = s.heroes().first() else { continue };
        for g in 0..s.ai.npcs.len() {
            let gs = s.ai.npcs[g].sprite;
            let gz = s.ai.point3(&s, gs)[2];
            if s.ai.npcs[g].role != Role::Guard || !s.ai.npcs[g].ranged || s.sprites[gs].hidden || gz < 80.0 {
                continue;
            }
            let Some(gp) = s.sprites[gs].motion.as_deref().map(|m| m.pos) else { continue };
            // A spot on lower ground, far enough for him not to retire, that he sees.
            let mut spot = None;
            'spots: for d in [200.0f32, 260.0, 160.0, 320.0] {
                for k in 0..16u8 {
                    let v = crate::anim::dir_vector(k);
                    let at = (gp.0 + v.0 * d, gp.1 + v.1 * d);
                    let nav = s.nav.as_ref().unwrap();
                    let Some(area) = nav.locate(at, Some(0)) else { continue };
                    let layer = nav.areas[area].layer;
                    let m = s.sprites[h].motion.as_deref_mut().unwrap();
                    (m.pos, m.area, m.layer) = (at, Some(area), layer);
                    s.sprites[h].pos = m.feet();
                    s.sprites[gs].motion.as_deref_mut().unwrap().dir = k;
                    let low = s.ai.point3(&s, h)[2] < gz - 60.0;
                    if low && s.ai.visibility(&s, g, h) > 0.0 {
                        spot = Some(at);
                        break 'spots;
                    }
                }
            }
            if spot.is_none() {
                continue;
            }
            lock_other_npcs(&mut s, &[g]);
            post_guard_here(&mut s, g);
            s.heroes().into_iter().filter(|&o| o != h).for_each(|o| s.sprites[o].hidden = true);
            let n = &mut s.ai.npcs[g];
            (n.target, n.main, n.sub, n.until) = (Some(h), main_state::ATTACKING, sub::RUNNING_TO_ENEMY, u64::MAX);
            s.ai.archery.barred.insert(gs); // stays where he is
            let mut seen: Vec<u16> = Vec::new();
            let mut t = 0u64;
            while t < 400 && !seen.contains(&ids::BOW_SHOOT_DOWN) {
                t += 1;
                s.step(t);
                s.actions.heroes.get_mut(&h).unwrap().health = 10_000;
                if seen.last() != Some(&s.sprites[gs].anim) {
                    seen.push(s.sprites[gs].anim);
                }
            }
            if !seen.contains(&ids::BOW_SHOOT_DOWN) {
                continue;
            }
            let at = |a: u16| seen.iter().position(|&x| x == a);
            assert!(at(ids::BOW_STRETCH) < at(ids::BOW_BEND) && at(ids::BOW_BEND) < at(ids::BOW_BENT), "{seen:?}");
            assert!(at(ids::BOW_BENT) < at(ids::BOW_SHOOT_DOWN) && !seen.contains(&ids::BOW_SHOOT), "{seen:?}");
            assert!(s.npc_bent(gs));
            assert_eq!(s.ai.view(&s, g).half_angle, crate::ai::archery::BENT_HALF_ANGLE);

            let mut w = crate::save::codec::BinWriter::default();
            s.actions.serialize_state(&mut w);
            let bytes = w.into_bytes();
            let mut back = Scene::load(&gd, &name).unwrap();
            back.actions.restore_state(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
            assert!(back.npc_bent(gs), "the pose is saved");

            // Gone: he waits bent, then stands up.
            let far = s.sprites[h].motion.as_deref_mut().unwrap();
            far.pos = (-5000.0, -5000.0);
            let gone = t;
            let mut up = None;
            while t < gone + 700 {
                t += 1;
                s.step(t);
                if up.is_none() && s.sprites[gs].anim == ids::BOW_STRAIGHTEN {
                    up = Some(t - gone);
                }
            }
            let up = up.expect("never stood up");
            assert!((500..560).contains(&up), "stood up after {up} ticks");
            assert!(!s.npc_bent(gs));
            assert_ne!(s.ai.npcs[g].main, main_state::ATTACKING);
            done = true;
            break 'missions;
        }
    }
    assert!(done, "no archer above a hero found");
}

/// `FUN_004334b0`: more than 50 below always, less only close by, never level or uphill.
#[test]
fn bends_over_by_depth_and_distance() {
    use crate::ai::archery::bends_over;
    let me = [0.0, 0.0, 100.0];
    assert!(bends_over(me, [300.0, 0.0, 49.0]));
    assert!(!bends_over(me, [300.0, 0.0, 50.0]));
    assert!(bends_over(me, [30.0, 40.0, 50.0]));
    assert!(!bends_over(me, [10.0, 0.0, 100.0]));
    assert!(!bends_over(me, [10.0, 0.0, 120.0]));
}

/// Round 51: a patrol chief removed, inside a building, or netted must not leave his men stuck in
/// `patrol::WAITING` forever; a man left behind in `absent` must also return; a stationary chief
/// (`path == None`) must re-admit returning `absent` men into `g.men`.
#[test]
fn patrol_men_recover_when_chief_removed_netted_indoors_or_stationary() {
    let Some(gd) = test_game_data() else { return };

    // 1) Chief removed (`hidden = true`) while men are in formation -> men return to post.
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let c = 30;
    let cs = s.ai.npcs[c].sprite;
    let men = s.ai.patrol_men(c).to_vec();
    assert_eq!(men.len(), 4);
    s.ai.perception = false;
    s.sprites[cs].hidden = true;
    for t in 401..=1400 {
        s.step(t);
    }
    for &j in &men {
        assert_eq!(
            s.ai.npcs[j].sub,
            sub::ONPOST,
            "removed chief left npc {j} stuck in sub={:#x} (d_home={:.1})",
            s.ai.npcs[j].sub,
            dist(s.ai.pos(&s, j), s.ai.npcs[j].home.0)
        );
    }

    // 2) Chief netted (`WONDERING, UNDER_NET`) -> men facing away do not wait in WAITING forever,
    //    and netted chief does not swallow/intercept events relayed by his men.
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let men = s.ai.patrol_men(c).to_vec();
    let cs = s.ai.npcs[c].sprite;
    s.ai.set_item_state(cs, main_state::WONDERING, sub::UNDER_NET, u64::MAX);
    // Man hears footsteps: netted chief must not swallow the event; man reacts alone.
    s.ai.perception = true;
    let _ = noise_at(&mut s, men[0], crate::actions::noise_type::FOOTSTEPS, 401);
    assert_eq!(
        s.ai.npcs[men[0]].main,
        main_state::SEEKING,
        "netted chief swallowed/blocked man's noise reaction"
    );
    assert_eq!(s.ai.npcs[men[1]].main, main_state::DEFAULT, "netted chief should not relay to others");
    // Remaining men in WAITING must leave WAITING and return to their posts when chief stays netted.
    s.ai.perception = false;
    for t in 402..=1400 {
        s.step(t);
    }
    for &j in &men[1..] {
        assert_eq!(
            s.ai.npcs[j].sub,
            sub::ONPOST,
            "netted chief left npc {j} stuck in sub={:#x}",
            s.ai.npcs[j].sub
        );
    }

    // 3) Stationary chief (`path = None`): after an alarm moves men to `absent`, returning men must
    //    rejoin `g.men` instead of leaving `g.men` empty forever.
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let men = s.ai.patrol_men(c).to_vec();
    s.ai.npcs[c].path = None;
    s.ai.npcs[c].posted = true;
    s.ai.npcs[c].sub = sub::ONPOST;
    if let Some(g) = s.ai.patrols.groups.get_mut(&c) {
        g.absent = std::mem::take(&mut g.men);
    }
    for t in 401..=450 {
        s.step(t);
    }
    assert_eq!(
        s.ai.patrol_men(c).len(),
        men.len(),
        "stationary chief never re-admitted absent men: men={:?}",
        s.ai.patrol_men(c)
    );

    // 4) Chief inside a building (`climb.inside = true`) -> men leave WAITING and return to posts.
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let men = s.ai.patrol_men(c).to_vec();
    let cs = s.ai.npcs[c].sprite;
    s.ai.perception = false;
    s.sprites[cs].motion.as_deref_mut().unwrap().climb.inside = true;
    for t in 401..=1400 {
        s.step(t);
    }
    for &j in &men {
        assert_eq!(
            s.ai.npcs[j].sub,
            sub::ONPOST,
            "indoors chief left npc {j} stuck in sub={:#x}",
            s.ai.npcs[j].sub
        );
    }

    // 5) Man temporarily inside a building when chief calls `regroup` -> kept in `absent`, rejoins
    //    `g.men` once back outdoors (instead of being permanently dropped).
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let men = s.ai.patrol_men(c).to_vec();
    let indoor = men[0];
    let indoor_sp = s.ai.npcs[indoor].sprite;
    s.ai.perception = false;
    s.sprites[indoor_sp].motion.as_deref_mut().unwrap().climb.inside = true;
    with_ai(&mut s, |ai, s| ai.regroup(s, c));
    assert!(!s.ai.patrol_men(c).contains(&indoor));
    s.sprites[indoor_sp].motion.as_deref_mut().unwrap().climb.inside = false;
    for t in 401..=440 {
        s.step(t);
    }
    assert!(
        s.ai.patrol_men(c).contains(&indoor),
        "man who was indoors during regroup never rejoined g.men"
    );

    // 6) Unreachable `patrol_coordinate` while a man is in `GOTOROUTE` returning to his post must
    //    not halt his walk back to post.
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let men = s.ai.patrol_men(c).to_vec();
    let walker = men[0];
    let ws = s.ai.npcs[walker].sprite;
    s.ai.perception = false;
    with_ai(&mut s, |ai, s| {
        ai.go_to_post(s, walker);
    });
    assert_eq!(s.ai.npcs[walker].sub, sub::GOTOROUTE);
    let was_moving = s.sprites[ws].motion.as_deref().is_some_and(|m| m.is_moving());
    assert!(was_moving, "expected walker to be walking back to post");
    with_ai(&mut s, |ai, s| {
        ai.patrol_coordinate(s, c, walker, (-9999.0, -9999.0), 0);
    });
    assert_eq!(s.ai.npcs[walker].sub, sub::GOTOROUTE);
    assert!(
        s.sprites[ws].motion.as_deref().is_some_and(|m| m.is_moving()),
        "unreachable patrol_coordinate halted GOTOROUTE walk to post"
    );
}

/// Round 51: a patrol soldier (or chief) hit by an actual arrow (`LockOwner::Combat` set on the
/// victim) must still receive his own relayed `Shot` event instead of `deliver` dropping it.
#[test]
fn shot_patrol_soldier_with_combat_lock_reacts_to_arrow() {
    let Some(gd) = test_game_data() else { return };
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let c = 30;
    let men = s.ai.patrol_men(c).to_vec();
    let victim = men[1];
    let vs = s.ai.npcs[victim].sprite;
    let from = (s.ai.pos(&s, victim).0 + 180.0, s.ai.pos(&s, victim).1);
    // Simulate a surviving arrow hit: `actions` sets LockOwner::Combat on the victim and queues ArrowHit.
    s.ai.set_lock(vs, LockOwner::Combat, true);
    post_arrow_hit(&mut s, vs, from);
    s.step(401);
    assert_eq!(
        s.ai.npcs[victim].sub,
        sub::ARROW_REACTIONTIME,
        "combat-locked shot patrol man dropped his relayed Shot event (main={} sub={:#x})",
        s.ai.npcs[victim].main,
        s.ai.npcs[victim].sub
    );
    assert_eq!(s.ai.npcs[c].sub, sub::ARROW_JUST_WATCHING);
}

/// Round 51: a relayed `LookThere` must not yank an already-fighting (`ATTACKING`) or searching
/// (`SEEKING`) patrol man out of combat/search, and `call_look_there` during a chief's `on_body_seen`
/// must not overwrite `last_event[chief]` or deliver `LookThere` back to the chief.
#[test]
fn relayed_look_there_does_not_interrupt_fighting_man_or_clobber_body_repeat() {
    let Some(gd) = test_game_data() else { return };
    let mut s = patrol_scene(&gd, "H07_Not_MK", 400);
    let c = 150;
    let men = s.ai.patrol_men(c).to_vec();
    let hero = s.heroes().into_iter().find(|&h| !s.sprites[h].hidden).unwrap();
    let fighter = men[0];
    let calm_man = men[1];
    // Put `fighter` into SWORDFIGHT while chief and `calm_man` remain DEFAULT.
    s.ai.npcs[fighter].target = Some(hero);
    s.ai.set(fighter, main_state::ATTACKING, sub::SWORDFIGHT, u64::MAX);
    let at = s.ai.pos(&s, calm_man);
    with_ai(&mut s, |ai, s| {
        ai.handle_event(s, calm_man, QueuedEvent::LookThere { pos: (at.0 + 40.0, at.1) }, false, 401);
    });
    assert_eq!(
        (s.ai.npcs[fighter].main, s.ai.npcs[fighter].sub, s.ai.npcs[fighter].target),
        (main_state::ATTACKING, sub::SWORDFIGHT, Some(hero)),
        "relayed LookThere pulled fighting patrol man out of combat"
    );
    assert_eq!(s.ai.npcs[calm_man].sub, sub::WONDERING_WATCHING);

    // Body seen by chief's patrol: `last_event[c]` must stay `Body(b)` (not overwritten by bounced LookThere).
    let mut s = patrol_scene(&gd, "H07_Not_MK", 400);
    let men = s.ai.patrol_men(c).to_vec();
    let all: Vec<usize> = std::iter::once(c).chain(men.iter().copied()).collect();
    let victim = (0..s.ai.npcs.len())
        .find(|&i| !all.contains(&i) && s.ai.npcs[i].role == Role::Guard && s.ai.npcs[i].squad.is_empty() && !s.sprites[s.ai.npcs[i].sprite].hidden)
        .unwrap();
    let b = s.ai.npcs[victim].sprite;
    s.on_npc_hit(b, None, crate::actions::Hit { health: 1, ko: 1000 });
    let layer = s.sprites[s.ai.npcs[c].sprite].motion.as_deref().unwrap().layer;
    let cp = s.ai.pos(&s, c);
    place_at(&mut s, b, cp, layer);
    with_ai(&mut s, |ai, s| {
        ai.handle_event(s, men[0], QueuedEvent::Body(b), false, 401);
    });
    assert_eq!(
        s.ai.patrols.last_event.get(&c),
        Some(&QueuedEvent::Body(b)),
        "bounced LookThere overwrote chief's last_event"
    );
}

/// Round 51: waking/freeing a downed comrade (`forget_known`) must clear `Body(b)` from
/// `patrols.last_event` so guards react if the same comrade is downed a second time; and relaying
/// through a chief with an empty `men` list must not poison `last_event[chief]`.
#[test]
fn woken_body_is_noticed_again_and_empty_chief_last_event_not_poisoned() {
    let Some(gd) = test_game_data() else { return };
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let c = 30;
    let men = s.ai.patrol_men(c).to_vec();
    let all: Vec<usize> = std::iter::once(c).chain(men.iter().copied()).collect();
    let victim = (0..s.ai.npcs.len())
        .find(|&i| !all.contains(&i) && s.ai.npcs[i].role == Role::Guard && !s.sprites[s.ai.npcs[i].sprite].hidden)
        .unwrap();
    let b = s.ai.npcs[victim].sprite;
    s.on_npc_hit(b, None, crate::actions::Hit { health: 1, ko: 1000 });
    let layer = s.sprites[s.ai.npcs[c].sprite].motion.as_deref().unwrap().layer;
    let cp = s.ai.pos(&s, c);
    place_at(&mut s, b, cp, layer);
    with_ai(&mut s, |ai, s| {
        ai.handle_event(s, men[0], QueuedEvent::Body(b), false, 401);
    });
    assert_eq!(s.ai.npcs[c].sub, sub::BODY_REACTIONTIME);
    // Comrade wakes up -> `forget_known(b)`, patrol returns to DEFAULT, comrade is downed again.
    s.ai.forget_known(b);
    for &j in &all {
        s.ai.set(j, main_state::DEFAULT, patrol::WAITING, u64::MAX);
        s.ai.npcs[j].body = None;
    }
    with_ai(&mut s, |ai, s| {
        ai.handle_event(s, men[0], QueuedEvent::Body(b), false, 402);
    });
    assert_eq!(
        s.ai.npcs[c].sub,
        sub::BODY_REACTIONTIME,
        "stale last_event Body(b) caused patrol to ignore comrade downed a second time"
    );

    // Empty-men chief must not have `last_event[c]` poisoned when subordinate reacts alone.
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let men = s.ai.patrol_men(c).to_vec();
    s.ai.patrols.groups.get_mut(&c).unwrap().men.clear();
    let ev = QueuedEvent::Noise { pos: s.ai.pos(&s, c), ty: crate::actions::noise_type::FOOTSTEPS, radius: 30.0 };
    with_ai(&mut s, |ai, s| {
        ai.handle_event(s, men[0], ev, false, 401);
        assert_eq!(ai.npcs[men[0]].main, main_state::SEEKING);
        assert_eq!(ai.npcs[c].main, main_state::DEFAULT);
        ai.handle_event(s, c, ev, false, 401);
    });
    assert_eq!(
        s.ai.npcs[c].main,
        main_state::SEEKING,
        "empty-men chief ignored noise he never reacted to because last_event[c] was poisoned"
    );
}

/// Round 51: script-held `queue_event` preserves chronological FIFO order on replacement and
/// propagates `relayed = true` onto an existing `View`/`Body`/`Item` entry so it is not re-relayed.
#[test]
fn script_queue_preserves_order_and_relayed_flag() {
    let Some(gd) = test_game_data() else { return };
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let c = 30;
    let men = s.ai.patrol_men(c).to_vec();
    let held = s.ai.npcs[men[0]].sprite;
    s.ai.set_lock(held, LockOwner::Script, true);
    s.ai.set_script_watch(held, Some(ScriptWatch::Queue));
    let p1 = s.ai.pos(&s, men[0]);
    let p2 = (p1.0 + 10.0, p1.1);
    let p3 = (p1.0 + 20.0, p1.1);
    s.ai.queue_event(held, QueuedEvent::Apple { pos: p1 }, false);
    s.ai.queue_event(held, QueuedEvent::Noise { pos: p2, ty: crate::actions::noise_type::WHISTLE, radius: 400.0 }, false);
    s.ai.queue_event(held, QueuedEvent::Apple { pos: p3 }, false);
    // Chronological order: Whistle (p2) then newer Apple (p3), so after replay he ends up blinded by Apple (p3).
    assert_eq!(
        s.ai.queued_events[&held].iter().map(|q| q.ev).collect::<Vec<_>>(),
        vec![
            QueuedEvent::Noise { pos: p2, ty: crate::actions::noise_type::WHISTLE, radius: 400.0 },
            QueuedEvent::Apple { pos: p3 },
        ]
    );
    s.ai.set_lock(held, LockOwner::Script, false);
    s.ai.set_script_watch(held, None);
    s.step(401);
    assert_eq!(s.ai.npcs[men[0]].sub, sub::APPLE_SAUCE_IN_THE_VISOR);

    // Duplicate View arriving with relayed = true must mark the queued entry relayed so unlock won't re-relay.
    let hero = s.heroes().into_iter().find(|&h| !s.sprites[h].hidden).unwrap();
    let mut s = patrol_scene(&gd, "S02_Lei_MP", 400);
    let men = s.ai.patrol_men(c).to_vec();
    let held = s.ai.npcs[men[0]].sprite;
    s.ai.set_lock(held, LockOwner::Script, true);
    s.ai.set_script_watch(held, Some(ScriptWatch::Queue));
    s.ai.queue_event(held, QueuedEvent::View(hero), false);
    s.ai.queue_event(held, QueuedEvent::View(hero), true);
    assert!(s.ai.queued_events[&held][0].relayed, "relayed flag was lost on duplicate View");
}

/// `FUN_0057d800`: a person stands on the highest obstacle of his walk area whose screen outline holds
/// him; the level files store the same obstacle for every placed person (`sight_area`).
#[test]
fn surface_under_a_person_matches_the_level_files() {
    let Some(gd) = test_game_data() else { return };
    let (mut same, mut all) = (0, 0);
    for m in ["H01_Lin_VL", "S02_Lei_MP", "H10_Yor_VL", "Emb01_FoA_EC"] {
        let s = Scene::load(&gd, m).unwrap();
        let nav = s.nav.as_ref().unwrap();
        for a in s.actors.iter().filter(|a| a.poly.is_empty() && a.area >= 0) {
            let rule = s.ai.prism_under(nav.flat.get(a.area as usize).copied().flatten(), (f32::from(a.x), f32::from(a.y)));
            all += 1;
            same += usize::from(rule.map_or(-1, |k| k as i16) == a.sight_area);
        }
    }
    // Two targets (S02 0, H10 9) store another obstacle.
    assert!(all > 300 && same + 2 >= all, "{same} of {all}");
}

/// Playtest B3: the chief of a patrol is shot while the men have the shooter in view. Every man who
/// sees him attacks, except those sent to an officer (`0x79`).
#[test]
fn patrol_attacks_the_shooter_it_sees_when_the_chief_falls() {
    let Some(gd) = test_game_data() else { return };
    let mut attacked = 0;
    for c in [27, 30] {
        let mut s = patrol_scene(&gd, "S02_Lei_MP", 200);
        let men = s.ai.patrol_men(c).to_vec();
        let h = s.heroes()[0];
        stand(&mut s, h);
        let cs = s.ai.npcs[c].sprite;
        let (cp, f) = (s.ai.pos(&s, c), s.ai.view(&s, c).forward());
        let layer = s.sprites[cs].motion.as_deref().unwrap().layer;
        place_at(&mut s, h, (cp.0 + f.0 * 200.0, cp.1 + f.1 * 200.0 / Y_STRETCH), layer);
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        let from = s.feet_of(h);
        s.actions.stimuli.arrow_hits.push(crate::actions::ArrowHit { victim: cs, shooter: h, from, layer });
        s.on_npc_hit(cs, Some(h), crate::actions::Hit { health: 30_000, ko: 0 });
        let mut saw = vec![0; men.len()];
        let mut fought = vec![false; men.len()];
        for t in 201..=350 {
            s.step(t);
            s.actions.heroes.get_mut(&h).unwrap().health = 10_000;
            for (j, &m) in men.iter().enumerate() {
                saw[j] += u32::from(s.ai.visibility(&s, m, h) > 0.0);
                fought[j] |= s.ai.npcs[m].main == main_state::ATTACKING || s.ai.npcs[m].sub == 0x79;
            }
        }
        for j in 0..men.len() {
            assert!(saw[j] < 25 || fought[j], "chief {c}, man {j}: saw {saw:?}, fought {fought:?}");
            attacked += usize::from(fought[j]);
        }
    }
    assert!(attacked >= 4, "{attacked}");
}

/// Playtest B5: a patrol reports a dead man in its way like a knocked-out one; and a man it knows as
/// knocked out is news again once he is dead (`0x48b510` sets `+0x4ee` like `0x48d990`).
#[test]
fn patrol_notices_dead_men_like_knocked_out_ones() {
    let Some(gd) = test_game_data() else { return };
    let c = 27;
    for (health, ko) in [(30_000, 0), (0, 1000)] {
        let mut s = patrol_scene(&gd, "S02_Lei_MP", 200);
        s.heroes().into_iter().for_each(|h| s.sprites[h].hidden = true);
        let men = s.ai.patrol_men(c).to_vec();
        let victim = (0..s.ai.npcs.len())
            .find(|&i| {
                let n = &s.ai.npcs[i];
                i != c && !men.contains(&i) && n.role == Role::Guard && n.squad.is_empty() && !s.sprites[n.sprite].hidden
            })
            .unwrap();
        let b = s.ai.npcs[victim].sprite;
        let h = s.heroes().first().copied();
        let (cp, f) = (s.ai.pos(&s, c), s.ai.view(&s, c).forward());
        let layer = s.sprites[s.ai.npcs[c].sprite].motion.as_deref().unwrap().layer;
        place_at(&mut s, b, (cp.0 + f.0 * 150.0, cp.1 + f.1 * 150.0 / Y_STRETCH), layer);
        s.on_npc_hit(b, h, crate::actions::Hit { health, ko });
        let noticed = (201..=260).find(|&t| {
            s.step(t);
            s.ai.npcs[c].body == Some(b) || men.iter().any(|&m| s.ai.npcs[m].body == Some(b))
        });
        assert!(noticed.is_some(), "health {health}, ko {ko}");
        if ko > 0 {
            let knows = |s: &Scene| s.ai.npcs.iter().filter(|n| n.known.contains(&b)).count();
            assert!(knows(&s) > 0);
            s.on_npc_hit(b, h, crate::actions::Hit { health: 30_000, ko: 0 });
            assert_eq!(knows(&s), 0, "dead now: to be noticed anew");
        }
    }
}

/// Playtest B9 (`FUN_004303e0`): an archer whose enemy goes out of sight does not run after him: he
/// watches the spot for 50 ticks and then begins a search.
#[test]
fn archer_watches_before_he_searches() {
    let Some(gd) = test_game_data() else { return };
    let (mut s, g, h) = archer_duel(&gd, 250.0).expect("archer in the open");
    for t in 1..=100u64 {
        s.step(t);
        s.actions.heroes.get_mut(&h).unwrap().health = 10_000;
    }
    assert_eq!((s.ai.npcs[g].main, s.ai.npcs[g].target), (main_state::ATTACKING, Some(h)));
    let start = s.ai.pos(&s, g);
    s.sprites[h].motion.as_deref_mut().unwrap().pos.0 += 3000.0;
    let mut left = None;
    for t in 101..=400u64 {
        s.step(t);
        if s.ai.npcs[g].main != main_state::ATTACKING {
            left = Some(t - 100);
            break;
        }
        assert!(dist(start, s.ai.pos(&s, g)) < 5.0, "he ran off at {t}");
    }
    assert!(left.is_some_and(|t| t >= archery::OBSERVE_TICKS), "{left:?}");
    assert_eq!(s.ai.npcs[g].main, main_state::SEEKING);
}

/// `FUN_00488f60` case 0: a soldier the player has not revealed yet does not notice heroes in the open.
#[test]
fn unrevealed_guard_does_not_notice_heroes() {
    let Some(gd) = test_game_data() else { return };
    for blipped in [true, false] {
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        let g = find_open_melee_guard(&s).unwrap();
        lock_other_npcs(&mut s, &[g]);
        post_guard_here(&mut s, g);
        let (gs, h) = (s.ai.npcs[g].sprite, s.heroes()[0]);
        stand(&mut s, h);
        let f = s.ai.view(&s, g).forward();
        place_rel(&mut s, h, gs, 120.0, f);
        s.set_blipped(gs, blipped);
        s.ai.reveals = true;
        let noticed = (1..=100).any(|t| {
            s.step(t);
            s.ai.npcs[g].main == main_state::ATTACKING
        });
        assert_eq!(noticed, !blipped);
    }
}

/// Round 54: a friendly merry-man archer who loses sight of an enemy guard must never pick a hero
/// as his next target in `archer_lost_sight`.
#[test]
fn friendly_archer_lost_sight_does_not_target_heroes() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
    let fa = s.ai.npcs.iter().position(|n| n.role == Role::Friendly && n.ranged && !s.sprites[n.sprite].hidden).unwrap();
    let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard && !s.sprites[n.sprite].hidden).unwrap();
    let (fas, gs, h) = (s.ai.npcs[fa].sprite, s.ai.npcs[g].sprite, s.heroes()[0]);
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    s.world.bushes.bushes.clear();
    let fp = s.feet_of(fas);
    let farea = s.sprites[fas].motion.as_deref().unwrap().area;
    let m = s.sprites[h].motion.as_deref_mut().unwrap();
    (m.pos, m.area, m.layer, m.crouched) = ((fp.0 + 120.0, fp.1), farea, 0, false);
    m.path.clear();
    s.sprites[h].pos = m.feet();
    s.sprites[h].hidden = false;
    s.sprites[h].anim = crate::anim::ids::STAND;
    s.ai.set_locked(fas, false);
    let gm = s.sprites[gs].motion.as_deref_mut().unwrap();
    gm.pos = (-5000.0, -5000.0);
    s.sprites[gs].pos = gm.feet();
    let n = &mut s.ai.npcs[fa];
    (n.main, n.sub, n.target, n.last_seen, n.lost, n.until) =
        (main_state::ATTACKING, sub::BOW_OBSERVING, Some(gs), (fp.0 - 100.0, fp.1), 49, u64::MAX);
    s.step(1);
    assert_ne!(s.ai.npcs[fa].target, Some(h), "friendly archer targeted hero {h}");
    assert_ne!(s.ai.npcs[fa].main, main_state::ATTACKING, "friendly archer should resume duty");
}

/// Round 54: `sees_around` uses crouched posture height like `visibility`, so a crouched hero behind
/// a waist-high obstacle does not trap an archer in a 50-tick `lost` reset loop.
#[test]
fn archer_lost_sight_respects_crouched_cover() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard && n.ranged && !s.sprites[n.sprite].hidden).unwrap();
    let (gs, h) = (s.ai.npcs[g].sprite, s.heroes()[0]);
    lock_other_npcs(&mut s, &[g]);
    for &oh in &s.heroes() {
        if oh != h {
            s.sprites[oh].hidden = true;
        }
    }
    let gp = s.feet_of(gs);
    let hp = (gp.0 + 150.0, gp.1);
    let hm = s.sprites[h].motion.as_deref_mut().unwrap();
    (hm.pos, hm.area, hm.layer, hm.crouched) = (hp, None, 0, true);
    s.sprites[h].pos = hm.feet();
    s.ai.area_prism.clear();
    let wall = crate::formats::level::SightObstacle {
        area: None,
        areas: Vec::new(),
        points: vec![
            [gp.0 + 70.0, gp.1 - 50.0, 0.0, 35.0],
            [gp.0 + 80.0, gp.1 - 50.0, 0.0, 35.0],
            [gp.0 + 80.0, gp.1 + 50.0, 0.0, 35.0],
            [gp.0 + 70.0, gp.1 + 50.0, 0.0, 35.0],
        ],
        min: [gp.0 + 70.0, gp.1 - 50.0, 0.0],
        max: [gp.0 + 80.0, gp.1 + 50.0, 35.0],
        flags: crate::formats::level::WOAW_SIGHT | crate::formats::level::WOAW_PROJECTION,
    };
    s.ai.prisms = vec![perception::Prism::new(&wall)];
    let n = &mut s.ai.npcs[g];
    (n.main, n.sub, n.target, n.last_seen, n.lost, n.until) =
        (main_state::ATTACKING, sub::BOW_OBSERVING, Some(h), hp, 0, u64::MAX);
    assert_eq!(s.ai.visibility(&s, g, h), 0.0);
    let left_attacking = (1..=120).any(|t| {
        s.step(t);
        s.ai.npcs[g].main != main_state::ATTACKING
    });
    assert!(left_attacking, "archer stayed stuck in ATTACKING (lost={})", s.ai.npcs[g].lost);
}

/// Round 55 (`FUN_00488b80` case 0): an allied soldier who sees an enemy soldier the player has not made out
/// yet reveals him, also while a script holds the ally; with a wall between them he does not.
#[test]
fn allied_soldier_reveals_the_enemy_he_sees() {
    let Some(gd) = test_game_data() else { return };
    for (walled, held) in [(false, false), (false, true), (true, false)] {
        let mut s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        let f = s.ai.npcs.iter().position(|n| n.role == Role::Friendly && !s.sprites[n.sprite].hidden).unwrap();
        let g = s.ai.npcs.iter().position(|n| n.role == Role::Guard && !s.sprites[n.sprite].hidden).unwrap();
        let (fs, gs) = (s.ai.npcs[f].sprite, s.ai.npcs[g].sprite);
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        let (fwd, layer) = (s.ai.view(&s, f).forward(), s.sprites[fs].motion.as_deref().unwrap().layer);
        for other in s.ai.npcs.iter().filter(|n| n.role == Role::Friendly && n.sprite != fs).map(|n| n.sprite).collect::<Vec<_>>() {
            s.sprites[other].hidden = true;
        }
        let p = s.ai.pos(&s, f);
        place_at(&mut s, gs, (p.0 + fwd.0 * 120.0, p.1 + fwd.1 * 120.0), layer);
        s.ai.set_locked(fs, held);
        if walled {
            let m = (p.0 + fwd.0 * 60.0, p.1 + fwd.1 * 60.0);
            let wall = crate::formats::level::SightObstacle {
                area: None,
                areas: Vec::new(),
                points: [(-30.0, -30.0), (30.0, -30.0), (30.0, 30.0), (-30.0, 30.0)].map(|d: (f32, f32)| [m.0 + d.0, m.1 + d.1, 0.0, 300.0]).to_vec(),
                min: [m.0 - 30.0, m.1 - 30.0, 0.0],
                max: [m.0 + 30.0, m.1 + 30.0, 300.0],
                flags: crate::formats::level::WOAW_SIGHT,
            };
            s.ai.prisms = vec![perception::Prism::new(&wall)];
        }
        assert_eq!(s.ai.ally_sees(&s, gs), !walled, "walled {walled}, held {held}");
        assert!(!s.ai.ally_sees(&s, fs), "he does not reveal his own side");
    }
}

/// Round 55 (`FUN_0043a220` `param_5`): the searched place's layer counts, not the searcher's. A guard on
/// another layer who lost a hero here still picks the spot ahead of the hero on the place's layer, and the
/// looks at the place happen there.
#[test]
fn search_uses_the_layer_of_the_searched_place() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("melee guard");
    let gs = s.ai.npcs[g].sprite;
    lock_other_npcs(&mut s, &[g]);
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    let sps = s.ai.seek_points.clone();
    let nav = s.nav.as_ref().unwrap();
    let one_layer = |p: Vec2| {
        let mut l: Vec<u16> = nav.areas_at(p).into_iter().map(|a| nav.areas[a].layer).collect();
        l.dedup();
        l.len() == 1
    };
    let (a, b) = sps
        .iter()
        .enumerate()
        .filter(|(_, p)| one_layer(p.pos))
        .flat_map(|(x, p)| sps.iter().enumerate().map(move |(y, q)| (x, p, y, q)))
        .find(|(x, p, y, q)| x != y && p.layer == q.layer && (60.0..250.0).contains(&dist(p.pos, q.pos)))
        .map(|(x, _, y, _)| (x, y))
        .expect("two close seek points");
    let (at, layer) = (sps[a].pos, sps[a].layer);
    // The guard stands on another layer than the place.
    let far = s.ai.pos(&s, g);
    place_at(&mut s, gs, far, layer + 1);
    assert_eq!(s.ai.place_layer(&s, g, at), layer);
    let pref = crate::anim::dir_from_vector(sps[b].pos.0 - at.0, sps[b].pos.1 - at.1);
    let mut ai = std::mem::take(&mut s.ai);
    ai.start_seek_search_dir(&mut s, g, at, 10.0, SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_QUIET, Some(pref), 0);
    s.ai = ai;
    let q = s.ai.seek_queue_of(gs).expect("queue");
    assert!(q.iter().any(|st| st.point.is_some_and(|k| sps[k].layer == layer)), "no spot ahead: {q:?}");
    let last = q.back().unwrap();
    assert_eq!((last.point, last.pos, last.layer), (None, at, layer));
}

fn civilian_alone(gd: &crate::gamedata::GameData, level: &str) -> (Scene, usize) {
    let mut s = Scene::load(gd, level).unwrap();
    let c = s
        .ai
        .npcs
        .iter()
        .position(|n| n.role == Role::Civilian && !s.sprites[n.sprite].hidden && !s.world.beggars.is_beggar(n.sprite))
        .expect("civilian");
    // Whatever he is in the mission, here he is on the heroes' side.
    let a = s.ai.npcs[c].actor;
    s.actors[a].sheriff_civilian = false;
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    lock_other_npcs(&mut s, &[c]);
    (s, c)
}

/// Round 55 (`FUN_004132d0`, `0x411462`): a frightened civilian runs into a house, hides there 500..999 ticks
/// and comes out again.
#[test]
fn civilian_flees_into_a_house_and_comes_out_again() {
    let Some(gd) = test_game_data() else { return };
    let (mut s, c) = civilian_alone(&gd, "H01_Lin_VL");
    let cs = s.ai.npcs[c].sprite;
    let me = s.ai.pos(&s, c);
    let door = s.ai.house_door(&s, c, None, false).expect("a house in Lincoln");
    // The enemy stands on the far side from that door.
    let enemy = (me.0 - (door.outside.0 - me.0).signum() * 80.0, me.1 - (door.outside.1 - me.1).signum() * 80.0);
    let away = s.ai.house_door(&s, c, Some(enemy), false).expect("a door away from the enemy");
    let mut ai = std::mem::take(&mut s.ai);
    ai.flee_from(&mut s, c, Some(enemy), flee::RUNS, 0);
    s.ai = ai;
    assert_eq!((s.ai.npcs[c].main, s.ai.npcs[c].sub), (main_state::FLEEING, sub::RUN_TO_DOOR));
    let (mut hid, mut out) = (None, None);
    for t in 1..=6000u64 {
        s.step(t);
        let n = &s.ai.npcs[c];
        let m = s.sprites[cs].motion.as_deref().unwrap();
        if hid.is_none() && n.sub == sub::HIDING {
            assert!(m.climb.inside && s.sprites[cs].hidden, "he hides indoors");
            assert_eq!(m.area, Some(away.house));
            hid = Some(t);
        }
        if let Some(h) = hid
            && n.main == main_state::DEFAULT
            && out.is_none()
        {
            assert!((500..1000).contains(&(t - h)), "hid for {} ticks", t - h);
            out = Some(t);
        }
        if out.is_some() && !s.sprites[cs].hidden {
            return;
        }
    }
    panic!("hid {hid:?}, left {out:?}");
}

/// Round 55 (`0x411502..0x4118d1`): without a door he runs in short straight lines away from the enemy, then
/// hides where he is. A hero walking by does not bother him, a fighting one sends him off again.
#[test]
fn civilian_without_a_house_runs_in_panic() {
    let Some(gd) = test_game_data() else { return };
    let h = Scene::load(&gd, "H01_Lin_VL").unwrap().heroes()[0];
    let (mut s, c) = civilian_alone(&gd, "H01_Lin_VL");
    s.level.buildings.clear();
    assert_eq!(s.ai.house_door(&s, c, None, false), None);
    let cs = s.ai.npcs[c].sprite;
    let me = s.ai.pos(&s, c);
    let enemy = (me.0 + 40.0, me.1);
    let mut ai = std::mem::take(&mut s.ai);
    ai.flee_from(&mut s, c, Some(enemy), flee::RUNS, 0);
    s.ai = ai;
    assert_eq!(s.ai.npcs[c].sub, sub::FLEEING_PANIC);
    let mut far = 0.0f32;
    let mut end = None;
    for t in 1..=3000u64 {
        s.step(t);
        far = far.max(dist(s.ai.pos(&s, c), enemy));
        if s.ai.npcs[c].sub == sub::HIDING {
            end = Some(t);
            break;
        }
        assert_eq!(s.ai.npcs[c].sub, sub::FLEEING_PANIC);
        assert!(s.sprites[cs].motion.as_deref().unwrap().running);
    }
    let end = end.expect("the runs end");
    assert!(far > 150.0, "got only {far} px away");
    // A hero in front of him, first at peace, then in a sword fight.
    let gs = s.ai.npcs.iter().find(|n| n.role == Role::Guard).unwrap().sprite;
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    s.sprites[h].hidden = false;
    stand(&mut s, h);
    // Back on open ground: where he ended up he may have nowhere to run.
    let layer = s.sprites[cs].motion.as_deref().unwrap().layer;
    place_at(&mut s, cs, me, layer);
    let cp = s.ai.pos(&s, c);
    let f = s.ai.view(&s, c).forward();
    place_at(&mut s, h, (cp.0 + f.0 * 40.0, cp.1 + f.1 * 40.0), layer);
    s.step(end + 1);
    let v = s.ai.visibility(&s, c, h);
    assert!(v > 0.0, "{v} at {:?} from {cp:?} facing {f:?}", s.ai.view(&s, c).forward());
    assert_eq!(s.ai.npcs[c].sub, sub::HIDING, "a hero at peace");
    let g = s.ai.npc_of(gs).unwrap();
    (s.ai.npcs[g].sub, s.ai.npcs[g].target) = (sub::SWORDFIGHT, Some(h));
    s.ai.npcs[g].locks = LockOwner::Combat as u8; // keeps his state
    s.step(end + 2);
    assert_eq!(s.ai.npcs[c].sub, sub::FLEEING_PANIC, "a hero in a fight");
}

/// Round 55: EVENT-STOP (0x46) goes through the event entry `FUN_00410620`: lost while locked, kept for
/// the unlock with the queue flag, and it stops a man whom a sequence merely walks about.
#[test]
fn event_stop_passes_the_script_lock_like_other_events() {
    let Some(gd) = test_game_data() else { return };
    for watch in [ScriptWatch::Drop, ScriptWatch::Queue, ScriptWatch::Walk, ScriptWatch::React] {
        let mut s = patrol_scene(&gd, "H07_Not_MK", 400);
        for h in s.heroes() {
            s.sprites[h].hidden = true;
        }
        let i = (0..s.ai.npcs.len())
            .find(|&i| s.ai.npcs[i].role == Role::Guard && !s.ai.npcs[i].locked && !s.sprites[s.ai.npcs[i].sprite].hidden)
            .unwrap();
        let si = s.ai.npcs[i].sprite;
        s.ai.set_locked(si, true);
        s.ai.set_script_watch(si, Some(watch));
        s.step(401);
        with_ai(&mut s, |ai, s| ai.on_event_stop(s, si));
        assert_eq!(s.ai.npcs[i].sub, sub::SCRIPT_DRIVEN, "{watch:?}: the lock still holds");
        let breaks = matches!(watch, ScriptWatch::Walk | ScriptWatch::React);
        assert_eq!(s.ai.take_script_breaks().contains(&si), breaks, "{watch:?}");
        let mut w = crate::save::codec::BinWriter::new();
        s.ai.serialize_script_watch(&mut w);
        let bytes = w.into_bytes();
        s.ai.restore_script_watch(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
        s.ai.set_locked(si, false);
        s.step(402);
        let stopped = s.ai.npcs[i].sub == sub::SEEKING_GOT_STOP_EVENT;
        assert_eq!(stopped, watch != ScriptWatch::Drop, "{watch:?}");
    }
}

/// Round 55 (`FUN_0046e2e0`): whatever sends a bent archer running, he first steps back from the parapet
/// (208) on the spot; a mere walk needs no such step.
#[test]
fn bent_archer_steps_back_before_any_run() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::ids;
    for run in [true, false] {
        let mut s = Scene::load(&gd, "H09_Not_VL").unwrap();
        for h in s.heroes() {
            s.sprites[h].hidden = true;
        }
        let has = |s: &Scene, i: usize| crate::anim::AnimTable::new(s.sprites[i].object()).has(ids::LEAVE_PARAPET);
        let (g, to) = (0..s.ai.npcs.len())
            .filter(|&g| s.ai.npcs[g].ranged && !s.sprites[s.ai.npcs[g].sprite].hidden && has(&s, s.ai.npcs[g].sprite))
            .find_map(|g| {
                let m = s.sprites[s.ai.npcs[g].sprite].motion.as_deref()?;
                let a = &s.nav.as_ref()?.areas[m.area?];
                let half = s.nav.as_ref()?.half;
                (0..16u8).find_map(|k| {
                    let v = crate::anim::dir_vector(k);
                    let to = (m.pos.0 + v.0 * 60.0, m.pos.1 + v.1 * 60.0);
                    (a.point_free(to, half) && a.segment_free(m.pos, to, half)).then_some((g, to))
                })
            })
            .expect("an archer with room");
        let gs = s.ai.npcs[g].sprite;
        let lone: Vec<usize> = vec![g];
        lock_other_npcs(&mut s, &lone);
        s.step(1);
        s.actions.npcs.get_mut(&gs).unwrap().bent = true;
        let from = s.ai.pos(&s, g);
        let tick = s.actions.now;
        with_ai(&mut s, |ai, s| {
            ai.npcs[g].prog.clear();
            ai.set(g, main_state::FLEEING, sub::FLEEING_PANIC, u64::MAX);
            assert!(ai.go_to(s, g, to, None, run));
        });
        let mut back = 0;
        for t in 1..=200u64 {
            s.step(tick + t);
            if s.sprites[gs].anim == ids::LEAVE_PARAPET {
                assert_eq!(s.ai.pos(&s, g), from, "he steps back before he runs");
                back += 1;
            } else if dist(s.ai.pos(&s, g), from) > 20.0 {
                break;
            }
        }
        assert_eq!(back > 3, run, "run {run}: 208 for {back} ticks");
        assert!(!s.npc_bent(gs));
        assert!(dist(s.ai.pos(&s, g), from) > 20.0, "run {run}: he never left");
    }
}

/// H01 with guard `g` on open ground looking away, the rich civilian `c` of the sheriff's side 120 px behind
/// him looking the same way as `hero` would be seen: the hero stands 60 px further on. Everybody else is held.
fn informer_scene(gd: &crate::gamedata::GameData) -> (Scene, usize, usize, usize) {
    let mut s = Scene::load(gd, "H01_Lin_VL").unwrap();
    let g = find_open_melee_guard(&s).expect("melee guard");
    let c = (0..s.ai.npcs.len()).find(|&i| s.is_sheriff_civilian(s.ai.npcs[i].sprite)).expect("a rich civilian");
    let (gs, cs) = (s.ai.npcs[g].sprite, s.ai.npcs[c].sprite);
    assert!(!s.is_hostile_npc(cs));
    let h = s.heroes()[0];
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    lock_other_npcs(&mut s, &[g, c]);
    post_guard_here(&mut s, g);
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let f = s.ai.view(&s, g).forward();
    place_rel(&mut s, cs, gs, -120.0, f);
    let away = (s.sprites[gs].motion.as_deref().unwrap().dir + 8) & 15;
    s.sprites[cs].motion.as_deref_mut().unwrap().dir = away;
    let home = s.ai.pos(&s, c);
    let n = &mut s.ai.npcs[c];
    (n.path, n.posted, n.home, n.main, n.sub, n.until) = (None, true, (home, away), main_state::DEFAULT, sub::ONPOST, u64::MAX);
    stand(&mut s, h);
    place_rel(&mut s, h, gs, -180.0, f);
    s.sprites[h].hidden = false;
    (s, g, c, h)
}

/// Substates of NPC `i` in the order he goes through them, until `stop`.
fn substates(s: &mut Scene, i: usize, from: u64, to: u64, stop: impl Fn(&Npc) -> bool) -> (Vec<u8>, u64) {
    let mut subs = vec![s.ai.npcs[i].sub];
    for t in from..=to {
        s.step(t);
        let n = &s.ai.npcs[i];
        if subs.last() != Some(&n.sub) {
            subs.push(n.sub);
        }
        if stop(n) {
            return (subs, t);
        }
    }
    panic!("he never got there: {subs:x?}");
}

/// Round 56 (`0x40d440`, `0x40e290`, `0x40c140`, `0x42c9c0`): a rich civilian sees a hero, looks for 30 ticks,
/// runs to the guard, tells him where the hero stood, points there and flees; the guard goes searching.
#[test]
fn sheriffs_civilian_tells_a_soldier_about_a_hero() {
    let Some(gd) = test_game_data() else { return };
    let (mut s, g, c, h) = informer_scene(&gd);
    let spot = s.feet_of(h);
    let (subs, seen) = substates(&mut s, c, 1, 600, |n| n.sub == sub::CIVILIAN_ENEMY_REACTIONTIME);
    assert_eq!(subs.len(), 2, "{subs:x?}");
    // The hero is gone: neither the guard nor the civilian sees him again.
    s.sprites[h].hidden = true;
    let (subs, left) = substates(&mut s, c, seen + 1, seen + 1500, |n| n.sub == sub::CIVILIAN_REPORT_POINT);
    use sub::*;
    let way = [CIVILIAN_ENEMY_REACTIONTIME, CIVILIAN_RUNNING_TO_SOLDIER, CIVILIAN_RUNNING_TO_SOLDIER_SEEN, CIVILIAN_REPORT_START, CIVILIAN_REPORT_POINT];
    assert_eq!(subs, way, "{subs:x?}");
    assert!(dist(s.ai.pos(&s, c), s.ai.pos(&s, g)) <= radio::REPORT_DIST + 1.0);
    assert_eq!((s.ai.npcs[g].sub, s.ai.npcs[g].last_seen), (GET_ALERTING_REPORT_FROM_CIVILIAN, spot));
    let (subs, _) = substates(&mut s, g, left + 1, left + 200, |n| matches!(n.sub, SEEKPOINT | RUNNING_TO_OFFICER_SUB | SEEKPOINT_WATCHING));
    assert_eq!(subs[..2], [GET_ALERTING_REPORT_FROM_CIVILIAN, GET_ALERTING_REPORT_LOOK], "{subs:x?}");
    assert!(matches!(s.ai.npcs[c].main, main_state::FLEEING | SEEKING), "he hides after that");
}
const RUNNING_TO_OFFICER_SUB: u8 = radio::RUNNING_TO_OFFICER;

/// Without a free soldier he runs away (`0x40c28b`); a soldier already fighting near him has the same effect
/// (`0x48a130` in `0x40e290`); and with a hero fighting in front of him he does not wait at all (`0x40d457`).
#[test]
fn sheriffs_civilian_flees_when_nobody_can_help() {
    let Some(gd) = test_game_data() else { return };
    for case in 0..3 {
        let (mut s, g, c, h) = informer_scene(&gd);
        match case {
            0 => {
                s.ai.npcs[g].locked = true;
                s.ai.npcs[g].locks = LockOwner::Script as u8;
            }
            1 => {} // below, once he has seen the hero
            _ => {
                (s.ai.npcs[g].main, s.ai.npcs[g].sub, s.ai.npcs[g].target) = (ATTACKING, sub::SWORDFIGHT, Some(h));
                s.ai.npcs[g].locks = LockOwner::Combat as u8; // keeps his state
            }
        }
        let mut t = 1;
        if case < 2 {
            t = substates(&mut s, c, 1, 600, |n| n.sub == sub::CIVILIAN_ENEMY_REACTIONTIME).1 + 1;
            s.sprites[h].hidden = true;
        }
        if case == 1 {
            (s.ai.npcs[g].main, s.ai.npcs[g].sub) = (ATTACKING, sub::SWORDFIGHT);
            s.ai.npcs[g].locks = LockOwner::Combat as u8;
        }
        let (subs, _) = substates(&mut s, c, t, t + 600, |n| n.main == FLEEING);
        assert!(!subs.contains(&sub::CIVILIAN_RUNNING_TO_SOLDIER), "case {case}: {subs:x?}");
        assert_eq!(subs.len(), 2, "case {case}: {subs:x?}");
    }
}

/// A soldier who is busy when the civilian comes into his sight does not listen (`0x22` only in DEFAULT): the
/// civilian flees. Knocked out on the way, he forgets everything (EVENT 0xd, `0x40d0ac`).
#[test]
fn sheriffs_civilian_refused_or_stopped() {
    let Some(gd) = test_game_data() else { return };
    for knocked in [false, true] {
        let (mut s, g, c, h) = informer_scene(&gd);
        let t = substates(&mut s, c, 1, 600, |n| n.sub == sub::CIVILIAN_RUNNING_TO_SOLDIER).1;
        s.sprites[h].hidden = true;
        let cs = s.ai.npcs[c].sprite;
        if knocked {
            s.on_npc_hit(cs, None, crate::actions::Hit { health: 0, ko: 100 });
            let (_, t) = substates(&mut s, c, t + 1, t + 10, |n| n.main == main_state::DEFAULT);
            for t in t + 1..t + 6000 {
                s.step(t);
                assert_eq!(s.ai.npcs[c].main, main_state::DEFAULT, "woken or not, he has no errand left");
            }
            assert!(!s.npc_disabled(cs), "awake again");
            assert_eq!(s.ai.npcs[g].main, main_state::DEFAULT);
        } else {
            let n = &mut s.ai.npcs[g];
            (n.main, n.sub, n.until) = (WONDERING, sub::WONDERING_WATCHING, u64::MAX);
            let (subs, _) = substates(&mut s, c, t + 1, t + 600, |n| n.sub != sub::CIVILIAN_RUNNING_TO_SOLDIER);
            assert!(subs.last().is_some_and(|&x| matches!(x, sub::RUN_TO_DOOR | sub::FLEEING_PANIC)), "{subs:x?}");
            assert_eq!(s.ai.npcs[g].sub, sub::WONDERING_WATCHING);
        }
    }
}

/// `0x40d690`: civilians react to a victim's cry only. The sheriff's one fetches a soldier, who shrugs (nothing
/// to report: `(3, 0x94)`), the others run away from it.
#[test]
fn civilians_mind_only_cries() {
    let Some(gd) = test_game_data() else { return };
    use crate::actions::noise_type as nt;
    let (mut s, g, c, h) = informer_scene(&gd);
    s.sprites[h].hidden = true;
    let at = s.feet_of(h);
    for ty in [nt::NET_LANDING, nt::ARROW_IMPACT, nt::FOOTSTEPS, nt::NET_WRIGGLE, nt::PURSE, nt::WHISTLE, nt::SCRIPT_500, nt::FIGHT_STEPS] {
        with_ai(&mut s, |ai, s| ai.handle_event(s, c, QueuedEvent::Noise { pos: at, ty, radius: 500.0 }, false, 1));
        assert_eq!(s.ai.npcs[c].main, main_state::DEFAULT, "noise {ty}");
    }
    with_ai(&mut s, |ai, s| ai.handle_event(s, c, QueuedEvent::Noise { pos: at, ty: nt::CRY, radius: 70.0 }, false, 1));
    assert_eq!(s.ai.npcs[c].sub, sub::CIVILIAN_RUNNING_TO_SOLDIER);
    let (subs, t) = substates(&mut s, g, 2, 600, |n| n.sub == sub::GET_REPORT_FROM_CIVILIAN);
    assert_eq!(subs, [sub::ONPOST, sub::WAIT_FOR_ALERTING_CIVILIAN, sub::GET_REPORT_FROM_CIVILIAN], "{subs:x?}");
    substates(&mut s, g, t + 1, t + 40, |n| n.main == main_state::DEFAULT);

    let (mut s, c) = civilian_alone(&gd, "H01_Lin_VL");
    let at = s.ai.pos(&s, c);
    with_ai(&mut s, |ai, s| ai.handle_event(s, c, QueuedEvent::Noise { pos: (at.0 + 50.0, at.1), ty: nt::CRY, radius: 70.0 }, false, 1));
    assert_eq!(s.ai.npcs[c].main, FLEEING);
}

/// Kinds 1..5 of `FUN_00488f60` give 0 for side 0: friendly civilians never notice a body, the sheriff's do
/// (`(2, 0x3d)`, 60 ticks, then a soldier).
#[test]
fn only_the_sheriffs_civilians_notice_bodies() {
    let Some(gd) = test_game_data() else { return };
    for sheriff in [true, false] {
        let (mut s, g, c, h) = informer_scene(&gd);
        s.sprites[h].hidden = true;
        if !sheriff {
            let a = s.ai.npcs[c].actor;
            s.actors[a].sheriff_civilian = false;
        }
        let b = (0..s.ai.npcs.len()).find(|&i| i != g && s.ai.npcs[i].role == Role::Guard).unwrap();
        let bs = s.ai.npcs[b].sprite;
        s.on_npc_hit(bs, None, crate::actions::Hit { health: 10_000, ko: 0 });
        let (hp, layer) = (s.feet_of(h), s.sprites[h].motion.as_deref().unwrap().layer);
        place_at(&mut s, bs, hp, layer);
        if sheriff {
            let (_, t) = substates(&mut s, c, 1, 100, |n| n.sub == sub::CIVILIAN_BODY_REACTIONTIME);
            let (_, t2) = substates(&mut s, c, t + 1, t + 100, |n| n.sub == sub::CIVILIAN_RUNNING_TO_SOLDIER);
            assert_eq!(t2 - t, 60);
        } else {
            for t in 1..=300 {
                s.step(t);
                assert_eq!(s.ai.npcs[c].main, main_state::DEFAULT);
            }
        }
    }
}

/// He is fooled like a soldier: an invisible hero and one begging in disguise are not seen. A hero who stays in
/// sight counts once (`FUN_00488b80`).
#[test]
fn sheriffs_civilian_sight_rules() {
    let Some(gd) = test_game_data() else { return };
    let (mut s, _, c, h) = informer_scene(&gd);
    s.ai.set_invisible(h, true);
    for t in 1..=600 {
        s.step(t);
        assert_eq!(s.ai.npcs[c].main, main_state::DEFAULT);
    }
    s.ai.set_invisible(h, false);
    let (_, t) = substates(&mut s, c, 601, 1200, |n| n.sub == sub::CIVILIAN_ENEMY_REACTIONTIME);
    assert!(s.ai.npcs[c].known.contains(&h));
    let until = s.ai.npcs[c].until;
    s.ai.npcs[c].meter = METER_VIEW; // another full meter does not start his reaction time anew
    s.step(t + 1);
    assert_eq!(s.ai.npcs[c].until, until);
}

/// A save in the middle of the errand (running to the guard, and while telling him) goes on the same way: the
/// report table holds soldier, place and kind.
#[test]
fn sheriffs_civilian_errand_survives_a_save() {
    let Some(gd) = test_game_data() else { return };
    use crate::save::{SAVE_VERSION, SaveHeader, SessionState, decode_mission_save, encode_mission_save};
    let save = |s: &Scene, tick: u64| {
        let head = SaveHeader {
            version: SAVE_VERSION,
            mission_name: s.mission_name.clone(),
            mission_title: s.mission_name.clone(),
            timestamp_secs: 0,
            sim_tick: tick,
            in_campaign: false,
            difficulty: crate::ui::Difficulty::Medium,
        };
        let session = SessionState {
            time_bits: 0,
            sim_tick: tick,
            cam_x: 0.0,
            cam_y: 0.0,
            cam_zoom: 1.0,
            selected_heroes: Vec::new(),
            armed: None,
            script_focus: None,
            show_minimap: false,
            show_objectives: false,
            show_enemy_fov: false,
            minimap_reveal: Default::default(),
            music_track: None,
            music_pos_secs: 0.0,
            quick_actions: Default::default(),
        };
        encode_mission_save(&head, &session, s, None).unwrap()
    };
    for stop in [sub::CIVILIAN_RUNNING_TO_SOLDIER, sub::CIVILIAN_REPORT_POINT] {
        let (mut a, g, c, h) = informer_scene(&gd);
        let seen = substates(&mut a, c, 1, 600, |n| n.sub == sub::CIVILIAN_ENEMY_REACTIONTIME).1;
        a.sprites[h].hidden = true;
        let t = substates(&mut a, c, seen + 1, seen + 900, |n| n.sub == stop).1;
        let mut b = Scene::load(&gd, "H01_Lin_VL").unwrap();
        decode_mission_save(&save(&a, t)).unwrap().restore(&mut b, None).unwrap();
        b.ai.prisms.clear();
        b.ai.area_prism.clear();
        let mut heard = false;
        for t in t + 1..=t + 400 {
            a.step(t);
            b.step(t);
            heard |= b.ai.npcs[g].sub == sub::GET_ALERTING_REPORT_LOOK;
        }
        assert!(heard, "the guard got the news after the reload");
        assert_eq!(save(&a, t + 400), save(&b, t + 400), "stop {stop:#x}");
    }
}

/// `0x40d690` type 10 + `0x470cc0`: children (`profile+0x30 == 3`) turn toward a whistle for 70
/// ticks (`(2, 0x43)`), bark `0x5e`, run to within 50 px (`(2, 0x44)`), wait 100 ticks
/// (`(1, 0x1a)`), and return to duty; adult civilians ignore whistles [bin].
#[test]
fn child_comes_to_a_whistle_adults_ignore_it() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H02_Not_EC").unwrap();
    let john = s.heroes()[0];
    for h in s.heroes() {
        s.sprites[h].hidden = true;
    }
    let child = (0..s.ai.npcs.len())
        .find(|&i| s.ai.is_child(&s, i) && !s.sprites[s.ai.npcs[i].sprite].hidden && !s.ai.npcs[i].locked)
        .expect("a child civilian in H02_Not_EC");
    let adult = (0..s.ai.npcs.len())
        .find(|&i| {
            s.ai.npcs[i].role == Role::Civilian
                && !s.ai.is_child(&s, i)
                && !s.sprites[s.ai.npcs[i].sprite].hidden
                && !s.ai.npcs[i].locked
        })
        .expect("an adult civilian in H02_Not_EC");
    let cp = s.ai.pos(&s, child);
    let area = s.sprites[s.ai.npcs[child].sprite].motion.as_deref().and_then(|m| m.area).unwrap();
    let layer = s.sprites[s.ai.npcs[child].sprite].motion.as_deref().unwrap().layer;
    let nav = s.nav.as_ref().unwrap();
    let whistle = [(110.0, 0.0), (-110.0, 0.0), (0.0, 90.0), (0.0, -90.0)]
        .iter()
        .filter_map(|d| nav.areas[area].nearest_free((cp.0 + d.0, cp.1 + d.1), nav.half, 16))
        .find(|&p| dist(p, cp) > 70.0)
        .expect("a walkable spot near the child");
    // Put the adult right next to the child so both hear the same whistle.
    let adult_sp = s.ai.npcs[adult].sprite;
    place_at(&mut s, adult_sp, cp, layer);
    let z = s.ai.point3(&s, s.ai.npcs[child].sprite)[2];
    s.actions.stimuli.heard.push(crate::actions::Heard {
        pos: whistle,
        z,
        radius: 400.0,
        source: john,
        kind: crate::actions::HeardKind::Whistle,
        to: None,
    });
    s.step(1);
    assert_eq!(s.ai.npcs[child].main, main_state::WONDERING);
    assert_eq!(s.ai.npcs[child].sub, sub::WATCHING_WHISTLING);
    assert_eq!(s.ai.npcs[child].until, 1 + 70);
    assert_eq!(s.ai.npcs[adult].main, main_state::DEFAULT, "adults ignore whistles");
    assert_ne!(s.ai.npcs[adult].sub, sub::WATCHING_WHISTLING);

    let mut saw_run = false;
    let mut saw_bark = false;
    let mut saw_wait = false;
    let mut resumed = false;
    for t in 2..=600 {
        s.step(t);
        let n = &s.ai.npcs[child];
        if s.ai.radio_barks.iter().any(|b| b.sprite == n.sprite && b.bark == 0x5e) {
            saw_bark = true;
        }
        if n.sub == sub::CHILD_APPROACHING_WHISTLING {
            saw_run = true;
        }
        if n.sub == sub::CHILD_APPROACHED_WHISTLING {
            if !saw_wait {
                assert!(dist(s.ai.pos(&s, child), whistle) <= 55.0, "stopped within ~50 px of whistle");
            }
            saw_wait = true;
        }
        if saw_wait && n.sub != sub::CHILD_APPROACHED_WHISTLING {
            resumed = true;
            break;
        }
    }
    assert!(saw_bark && saw_run && saw_wait && resumed, "bark={saw_bark} run={saw_run} wait={saw_wait} resumed={resumed}");
}

/// `FUN_00489680` (`0x4897aa..0x489809`) → `FUN_0048a350`: side-0 observers (friendly civilians
/// and merry men) in forest levels use a 0 / 1 sight test: front 180° half-plane (not 60° cone),
/// close bypass within 50 px, plane reach and LOS, returning exact 1.0 or 0.0 [bin].
#[test]
fn forest_friendly_civilian_uses_simpler_zero_one_sight() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "Emb02_FoC_MK").unwrap();
    assert!(s.ai.forest);
    let c = (0..s.ai.npcs.len())
        .find(|&i| s.ai.npcs[i].role == Role::Civilian)
        .expect("a civilian in Emb02_FoC_MK");
    // Make this civilian friendly (side 0) for the test.
    let ca = s.ai.npcs[c].actor;
    s.actors[ca].sheriff_civilian = false;
    let cs = s.ai.npcs[c].sprite;
    let h = s.heroes()[0];
    stand(&mut s, h);
    s.sprites[h].hidden = false;
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let layer = s.sprites[cs].motion.as_deref().unwrap().layer;
    let cp = s.ai.pos(&s, c);
    // Face East (dir 4 -> forward = (1, 0)).
    s.sprites[cs].motion.as_deref_mut().unwrap().dir = 4;
    s.ai.npcs[c].head = 0.0;

    // 1. 75° off-axis in front at 150 px: outside a 60° cone, inside the 180° half-plane -> 1.0!
    let ang = 75.0f32.to_radians();
    let p_wide = (cp.0 + 150.0 * ang.cos(), cp.1 + 150.0 * ang.sin() / Y_STRETCH);
    place_at(&mut s, h, p_wide, layer);
    assert_eq!(s.ai.visibility(&s, c, h), 1.0, "front half-plane returns exact 1.0");

    // 2. Behind at 100 px (beyond 50 px bypass): 0.0.
    place_at(&mut s, h, (cp.0 - 100.0, cp.1), layer);
    assert_eq!(s.ai.visibility(&s, c, h), 0.0, "behind beyond 50 px is unseen");

    // 3. Behind at 30 px (inside 50 px close bypass where perp² >= dot since dot < 0): 1.0.
    place_at(&mut s, h, (cp.0 - 30.0, cp.1), layer);
    assert_eq!(s.ai.visibility(&s, c, h), 1.0, "within 50 px bypass sees behind");

    // 4. Beyond sight range in front: 0.0.
    let range = s.ai.view(&s, c).range;
    place_at(&mut s, h, (cp.0 + range + 40.0, cp.1), layer);
    assert_eq!(s.ai.visibility(&s, c, h), 0.0, "beyond sight range is unseen");
}

fn saved_and_loaded(gd: &crate::gamedata::GameData, s: &Scene) -> Scene {
    let header = crate::save::SaveHeader {
        version: crate::save::SAVE_VERSION,
        mission_name: s.mission_name.clone(),
        mission_title: String::new(),
        timestamp_secs: 0,
        sim_tick: 0,
        in_campaign: false,
        difficulty: Default::default(),
    };
    let bytes = crate::save::encode_mission_save(&header, &Default::default(), s, None).unwrap();
    let mut back = Scene::load(gd, &s.mission_name).unwrap();
    crate::save::decode_mission_save(&bytes).unwrap().restore(&mut back, None).unwrap();
    back
}

/// Merry men on foot in the forest have 3 arrows (`0x435d6e`) and then leave the map through the
/// nearest exit (`FUN_0044d1d0`, `(6, 0xe8)` / `(6, 0xe9)`), with a save and load on the way, off the map and afterwards.
#[test]
fn forest_merry_archer_leaves_the_map_without_arrows() {
    let Some(gd) = test_game_data() else { return };
    let mut tried = 0;
    for m in missions(&gd) {
        let Ok(mut s) = Scene::load(&gd, &m) else { continue };
        if !s.ai.forest || s.mission.exits.is_empty() {
            continue;
        }
        let Some(i) = (0..s.ai.npcs.len()).find(|&i| s.ai.is_forest_merry_archer(&s, i) && !s.sprites[s.ai.npcs[i].sprite].hidden) else {
            continue;
        };
        let si = s.ai.npcs[i].sprite;
        lock_other_npcs(&mut s, &[i]);
        (s.ai.npcs[i].locked, s.ai.npcs[i].locks) = (false, 0);
        if !s.ai_start_leave_map(i, 0) {
            continue;
        }
        tried += 1;
        assert_eq!(s.ai.npcs[i].sub, sub::MERRY_MAN_RUN_TO_LEAVE_MAP, "{m}");
        let mut seen_edge = false;
        for t in 1..=6000u64 {
            s.step(t);
            let off = s.ai.npcs[i].sub == sub::MERRY_MAN_LEAVE_MAP && !s.ai.has_left_map(si);
            if (off && !seen_edge) || t == 20 {
                s = saved_and_loaded(&gd, &s);
            }
            seen_edge |= off;
            if s.ai.has_left_map(si) {
                break;
            }
        }
        let at = s.feet_of(si);
        assert!(seen_edge && s.ai.has_left_map(si), "{m}: still at {at:?} with sub {}", sub::name(s.ai.npcs[i].sub));
        let (w, h) = (s.backdrop.width as f32, s.backdrop.height as f32);
        assert!(at.0 < 0.0 || at.1 < 0.0 || at.0 > w || at.1 > h, "{m}: vanished on the map at {at:?}");
        s = saved_and_loaded(&gd, &s);
        for t in 6001..=6100u64 {
            s.step(t);
        }
        assert!(s.sprites[si].hidden && s.ai.has_left_map(si), "{m}: he came back");
        assert!(s.ai.npcs.iter().all(|n| n.target != Some(si)), "{m}: somebody still fights him");
    }
    assert!(tried >= 2, "only {tried} missions");
}

/// The same through a fight: three shots at a soldier who cannot die, then he goes.
#[test]
fn forest_merry_archer_shoots_three_arrows_and_goes() {
    use crate::actions::ActionEvent;
    let Some(gd) = test_game_data() else { return };
    let mut done = 0;
    for m in missions(&gd) {
        let Ok(mut s) = Scene::load(&gd, &m) else { continue };
        if !s.ai.forest || s.mission.exits.is_empty() {
            continue;
        }
        let Some(i) = (0..s.ai.npcs.len()).find(|&i| s.ai.is_forest_merry_archer(&s, i) && !s.sprites[s.ai.npcs[i].sprite].hidden) else {
            continue;
        };
        let Some(g) = (0..s.ai.npcs.len()).find(|&g| s.ai.npcs[g].role == Role::Guard && !s.ai.npcs[g].ranged && !s.sprites[s.ai.npcs[g].sprite].hidden) else {
            continue;
        };
        let (si, gs) = (s.ai.npcs[i].sprite, s.ai.npcs[g].sprite);
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        let Some(layer) = s.sprites[si].motion.as_deref().map(|m| m.layer) else { continue };
        let (at, f) = (s.ai.pos(&s, i), s.ai.view(&s, i).forward());
        let to = (at.0 + f.0 * 220.0, at.1 + f.1 * 220.0 / Y_STRETCH);
        if !s.ai.walk_ok(&s, i, at, to) {
            continue;
        }
        place_at(&mut s, gs, to, layer);
        lock_other_npcs(&mut s, &[i]);
        (s.ai.npcs[i].locked, s.ai.npcs[i].locks) = (false, 0);
        attack(&mut s, i, gs);
        let mut shots = 0;
        for t in 1..=6000u64 {
            s.step(t);
            if let Some(n) = s.actions.npcs.get_mut(&gs) {
                n.health = 10_000;
            }
            shots += s.drain_action_events().iter().filter(|e| matches!(e, ActionEvent::ArrowShot { by, .. } if *by == si)).count();
            if s.ai.has_left_map(si) {
                break;
            }
        }
        eprintln!("{m}: {shots} shots, left {}, sub {}", s.ai.has_left_map(si), sub::name(s.ai.npcs[i].sub));
        if shots == 3 && s.ai.has_left_map(si) {
            done += 1;
        }
        assert!(shots <= 3, "{m}: {shots} shots");
    }
    assert!(done >= 1, "nobody shot three arrows and left");
}
