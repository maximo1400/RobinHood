//! Vision between floors, towers, stairs, ladders, building interiors and view cones.

use rhviewer::ai::Role;
use rhviewer::ai::overlay::cone_strips;
use rhviewer::ai::perception::{self, EYE_STANDING, Prism, Y_STRETCH};
use rhviewer::gamedata::test_game_data;
use rhviewer::nav::NavMesh;
use rhviewer::scene::{Scene, SpriteKind};

/// Sample walkable points inside `nav.areas[area]` (grid + centroid).
fn sample_area(nav: &NavMesh, area: usize, max_pts: usize) -> Vec<(f32, f32)> {
    let a = &nav.areas[area];
    let (x0, y0, x1, y1) = a.bbox;
    let w = (x1 - x0).max(1.0);
    let h = (y1 - y0).max(1.0);
    let step = ((w * h / (max_pts as f32 * 2.5)).sqrt()).clamp(18.0, 90.0);
    let mut pts = Vec::new();
    let mut y = y0 + step * 0.5;
    while y < y1 && pts.len() < max_pts {
        let mut x = x0 + step * 0.5;
        while x < x1 && pts.len() < max_pts {
            if nav.areas[area].contains((x, y)) {
                pts.push((x, y));
            }
            x += step;
        }
        y += step;
    }
    if pts.is_empty() && !a.outline.is_empty() {
        let n = a.outline.len() as f32;
        let cx = a.outline.iter().map(|p| p.0).sum::<f32>() / n;
        let cy = a.outline.iter().map(|p| p.1).sum::<f32>() / n;
        if nav.areas[area].contains((cx, cy)) {
            pts.push((cx, cy));
        } else if let Some(&w) = a.waypoints.first() {
            pts.push(w);
        }
    }
    pts
}

/// Put sprite `si` on `(area, pos)` facing `dir`, crouched or standing.
fn place(scene: &mut Scene, si: usize, area: usize, pos: (f32, f32), dir: u8, crouched: bool) {
    let layer = scene.nav.as_ref().unwrap().areas[area].layer;
    let s = &mut scene.sprites[si];
    s.hidden = false;
    s.anim = rhviewer::anim::ids::STAND;
    s.pos = (pos.0.round() as i32, pos.1.round() as i32);
    if let Some(m) = s.motion.as_deref_mut() {
        m.pos = pos;
        m.area = Some(area);
        m.layer = layer;
        m.dir = dir;
        m.crouched = crouched;
        m.path.clear();
        m.next = 0;
        m.running = false;
        m.climb.inside = false;
        m.climb.transit = None;
    }
}

/// Facing index (0..16) and angle pointing from `from` to `to` in ground-stretched space.
fn facing_toward(from: (f32, f32), to: (f32, f32)) -> (u8, f32) {
    let dx = to.0 - from.0;
    let dy = (to.1 - from.1) * Y_STRETCH;
    let ang = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
    let dir = ((ang * 16.0 / std::f32::consts::TAU).round() as i32).rem_euclid(16) as u8;
    let quant = dir as f32 * std::f32::consts::TAU / 16.0;
    (dir, quant)
}

/// Guard (or with `any`, any walking NPC) neither mounted nor drunk, head level and on post. `(npc, sprite)`.
fn watcher(scene: &mut Scene, any: bool) -> (usize, usize) {
    let fit = |n: &rhviewer::ai::Npc| {
        let kind = if any { scene.sprites[n.sprite].motion.is_some() } else { n.role == Role::Guard };
        kind && !scene.actions.npcs.get(&n.sprite).is_some_and(|x| x.rider || x.drunk > 0)
    };
    let g = scene.ai.npcs.iter().position(fit).unwrap();
    let npc = &mut scene.ai.npcs[g];
    (npc.head, npc.tracking, npc.sub) = (0.0, false, rhviewer::ai::sub::ONPOST);
    (g, npc.sprite)
}

fn hero(scene: &Scene) -> usize {
    scene.sprites.iter().position(|s| s.kind == SpriteKind::Hero).unwrap()
}

#[test]
fn cross_floor_visibility_uses_2d_distance_against_plane_reach() {
    let Some(gd) = test_game_data() else { return };
    // In day mode (base range 400) the reach is sqrt(400² - h²) and compared with the 2D distance.
    // Derby: L10 (fa 49, z 530) down to L6 (fa 38, z 470), where the 3D distance would exceed the reach.
    // York Citadel: L4 (fa 148, z 225) down to L2 (fa 106, z 90).
    for (mission, high, low, gp, hp) in [
        ("H03_Der_MK", 49, 38, (871.0, 377.0), (503.0, 484.0)),
        ("H10_Yor_VL", 148, 106, (2523.0, 620.0), (2593.0, 834.0)),
    ] {
        let mut scene = Scene::load(&gd, mission).unwrap();
        let nav = scene.nav.as_ref().unwrap().clone();
        let (g, gs) = watcher(&mut scene, false);
        let h = hero(&scene);
        scene.mission.mode = 1;
        scene.ai.range = 400.0;
        let (dir, _) = facing_toward(gp, hp);
        place(&mut scene, gs, nav.flat[high].unwrap(), gp, dir, false);
        place(&mut scene, h, nav.flat[low].unwrap(), hp, 0, false);
        assert!(scene.ai.visibility(&scene, g, h) > 0.0, "{mission}");
    }
}

/// `0x4ef63c` [bin]: a WOAW with an area needs no `WOAW_PROJECTION` to raise its floor (three castle areas dropped
/// to z=0).
#[test]
fn area_prisms_registers_has_area_obstacles_without_projection_bit() {
    let Some(gd) = test_game_data() else { return };
    for &(mission, flat_id, obs_idx, min_z) in &[
        ("H12_Not_MP", 107usize, 379usize, 250.0f32),
        ("S04_Der_EC", 51usize, 270usize, 250.0f32),
        ("S05_Yrk_EC", 49usize, 372usize, 180.0f32),
    ] {
        let scene = Scene::load(&gd, mission).unwrap();
        let nav = scene.nav.as_ref().unwrap();
        let area = nav.flat[flat_id].unwrap();
        let list = scene
            .ai
            .area_prism
            .get(&area)
            .unwrap_or_else(|| panic!("{mission} flat {flat_id} missing from area_prism"));
        assert!(
            list.contains(&obs_idx),
            "{mission} flat {flat_id} must include has_area obstacle {obs_idx}"
        );
        // Centroid of obstacle's screen polygon lifts to elevated height, not z=0.
        let scr = &scene.ai.prisms[obs_idx].screen;
        let cx = scr.iter().map(|p| p.0).sum::<f32>() / scr.len() as f32;
        let cy = scr.iter().map(|p| p.1).sum::<f32>() / scr.len() as f32;
        let z = scene.ai.lift_in(Some(area), (cx, cy))[2];
        assert!(
            z >= min_z,
            "{mission} flat {flat_id} obs {obs_idx} lifted to z={z:.1}, expected >= {min_z}"
        );
    }
}

/// `0x46d6a4` / `0x462aa0` [bin]: height follows the area's projection obstacle across doorways, stairs, ladders,
/// climbing walls and floor edges.
#[test]
fn elevated_stairs_ladders_and_floor_edges_never_drop_to_ground_zero() {
    let Some(gd) = test_game_data() else { return };
    // 1. Mid-climb points on climbing walls / tree ladders that graze outside narrow prism.screen.
    for &(mission, flat_id, p0, p1, min_z) in &[
        ("H05_Lin_EC", 77usize, (1862.0f32, 650.0f32), (1859.0f32, 540.0f32), 300.0f32),
        ("Sherwood", 26usize, (1245.0f32, 616.0f32), (1240.0f32, 345.0f32), 10.0f32),
    ] {
        let scene = Scene::load(&gd, mission).unwrap();
        let nav = scene.nav.as_ref().unwrap();
        let area = nav.flat[flat_id].unwrap();
        // Sample 11 points between the shaft's actual lift stops.
        let stops: Vec<(f32, f32)> = nav.areas[area]
            .links
            .iter()
            .map(|&li| {
                let l = &nav.links[li];
                if l.b.area == area { l.b.pos } else { l.a.pos }
            })
            .collect();
        let (a, b) = if stops.len() >= 2 { (stops[0], *stops.last().unwrap()) } else { (p0, p1) };
        for s in 0..=10 {
            let t = s as f32 / 10.0;
            let pt = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            let z = scene.ai.lift_in(Some(area), pt)[2];
            assert!(
                z >= min_z,
                "{mission} shaft fa={flat_id} step {s}/10 at ({:.1},{:.1}) dropped to z={z:.1}",
                pt.0,
                pt.1
            );
        }
    }
    // 2. Elevated floor edge (Lincoln L4 fa=75 at (1681, 1011), z~472).
    let lin = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let lin_area = lin.nav.as_ref().unwrap().flat[75].unwrap();
    let z_edge = lin.ai.lift_in(Some(lin_area), (1681.0, 1011.0))[2];
    assert!(
        z_edge > 400.0,
        "Lincoln L4 fa=75 edge point dropped to z={z_edge:.1} instead of ~472"
    );
    // 3. Elevated stair doorway in S02 Leicester (L4 fa=84 <-> L6 fa=103 via az 0 fa=96).
    let lei = Scene::load(&gd, "S02_Lei_MP").unwrap();
    let lei_nav = lei.nav.as_ref().unwrap();
    let stair_area = lei_nav.flat[96].unwrap();
    for &li in &lei_nav.areas[stair_area].links {
        let link = &lei_nav.links[li];
        if let Some(door) = link.door {
            let z_a = lei.ai.lift_in(Some(link.a.area), door)[2];
            let z_b = lei.ai.lift_in(Some(link.b.area), door)[2];
            assert!(
                z_a > 100.0 && z_b > 100.0,
                "Leicester prison tower stair doorway ({:.0},{:.0}) dropped to z_a={z_a:.1}, z_b={z_b:.1}",
                door.0,
                door.1
            );
        }
    }
}

/// `0x487df5`, `0x48a130` [bin]: a hero inside a closed building neither reveals nor is seen.
#[test]
fn closed_building_interior_blocks_sight_and_shadow_reveals() {
    let Some(gd) = test_game_data() else { return };
    let mut scene = Scene::load(&gd, "S02_Lei_MP").unwrap();
    let mut rt = rhviewer::script::ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
    let nav = scene.nav.as_ref().unwrap().clone();
    // A courtyard guard and a hero next to him who goes inside.
    let g = scene
        .ai
        .npcs
        .iter()
        .position(|n| {
            n.role == Role::Guard
                && !scene.sprites[n.sprite].hidden
                && scene.sprites[n.sprite].motion.as_deref().is_some_and(|m| m.area == nav.flat[33])
        })
        .unwrap();
    let gs = scene.ai.npcs[g].sprite;
    let ga = scene.sprites[gs].motion.as_deref().unwrap().area.unwrap();
    let h = hero(&scene);
    let npc = &mut scene.ai.npcs[g];
    (npc.head, npc.tracking, npc.sub) = (0.0, false, rhviewer::ai::sub::ONPOST);
    scene.sprites[h].anim = rhviewer::anim::ids::STAND;
    // Stand guard & hero 40 px apart on open courtyard (fa=33, z=50).
    let gp = (1000.0, 1050.0);
    let hp = (1040.0, 1050.0);
    let (dir, _) = facing_toward(gp, hp);
    place(&mut scene, gs, ga, gp, dir, false);
    place(&mut scene, h, ga, hp, 0, false);
    assert!(scene.ai.visibility(&scene, g, h) > 0.0, "outdoors baseline visible");

    scene.sprites[h].hidden = true;
    scene.sprites[h].motion.as_deref_mut().unwrap().climb.inside = true;
    assert_eq!(
        scene.ai.visibility(&scene, g, h),
        0.0,
        "guard outdoors must not see a hero inside a building"
    );

    // Inside, he must not reveal the grey shadow beside him.
    for e in &mut rt.host.world.entities {
        if e.sprite == Some(gs) {
            e.blipped = true;
        }
    }
    scene.set_blipped(gs, true);
    // Move ALL other heroes far away behind walls / hide them inside a building too so only `h`
    // could possibly reveal `gs`.
    for s in &mut scene.sprites {
        if s.kind == SpriteKind::Hero {
            s.hidden = true;
            if let Some(m) = s.motion.as_deref_mut() {
                m.climb.inside = true;
                m.pos = hp;
                m.area = Some(ga);
            }
        }
    }
    for _ in 0..20 {
        rt.tick(&mut scene);
    }
    assert!(
        scene.is_blipped(gs),
        "a hero hidden inside a building must not reveal an outside blipped guard"
    );
}

/// `0x58e7f0` [bin]: the view cone is clipped by sight walls.
#[test]
fn drawn_view_cone_is_clipped_by_tower_walls() {
    let Some(gd) = test_game_data() else { return };
    let mut scene = Scene::load(&gd, "S02_Lei_MP").unwrap();
    // Sight geometry only: the FACE masks that hide cone pixels afterwards are tested in `ai/overlay/cones.rs`.
    scene.world.patches.mask_enabled.fill(false);
    let nav = scene.nav.as_ref().unwrap().clone();
    // Place a guard inside Leicester Prison Tower L4 (fa=84, z=120) facing the solid tower wall.
    let area = nav.flat[84].unwrap();
    let pts = sample_area(&nav, area, 8);
    let gp = pts[0];
    let (g, gs) = watcher(&mut scene, false);
    place(&mut scene, gs, area, gp, 4, false); // facing east into tower wall

    let strips = cone_strips(&scene, &scene.ai, g);
    assert!(!strips.is_empty());
    let max_reach = strips.iter()
        .flat_map(|s| [(s.left, s.y), (s.right, s.y)])
        .map(|(x, y)| (x - gp.0).hypot((y - gp.1) * Y_STRETCH))
        .fold(0.0f32, f32::max);
    let unclipped = scene.ai.view(&scene, g).range;
    assert!(
        max_reach < unclipped * 0.75,
        "cone inside Leicester Prison Tower L4 must clip against walls (got max_reach={max_reach:.1} vs unclipped={unclipped:.1})"
    );
}

#[test]
fn lower_floor_cones_follow_standing_target_sightlines() {
    let Some(gd) = test_game_data() else { return };
    for (id, mission, low, high) in [
        ("P09", "H01_Lin_VL", 79, 90),
        ("P13", "H03_Der_MK", 49, 50),
        ("P22", "Sherwood", 0, 31),
    ] {
        let mut scene = Scene::load(&gd, mission).unwrap();
        // Sight geometry only, without the FACE masks that hide cone pixels on screen.
        scene.world.patches.mask_enabled.fill(false);
        let nav = scene.nav.as_ref().unwrap().clone();
        let (a, b) = (nav.flat[low].unwrap(), nav.flat[high].unwrap());
        let (g, gs) = watcher(&mut scene, true);
        scene.ai.range = 400.;
        let mut total = 0;
        let mut visible = 0;
        let mut misses = 0;
        let mut extra = 0;
        let mut covered = 0;
        let bb = nav.areas[a].bbox;
        let carts: Vec<_> = scene.world.carts.sight_obstacles().iter().map(Prism::new).collect();
        for gp in sample_area(&nav, b, 8) {
            let [gx, gy, gz] = scene.ai.lift_in(Some(b), gp);
            let eye = [gx, gy, gz + EYE_STANDING];
            let mut cones = Vec::new();
            for dir in 0..16 {
                place(&mut scene, gs, b, gp, dir, false);
                cones.push(cone_strips(&scene, &scene.ai, g));
            }
            for y in ((bb.1.max(gy - gz - 465.) as i32)..(bb.3.min(gy - gz + 465.) as i32)).step_by(7) {
                for x in ((bb.0.max(gx - 400.) as i32)..(bb.2.min(gx + 400.) as i32)).step_by(9) {
                    let pt = (x as f32 + 0.35, y as f32 + 0.45);
                    if !nav.areas[a].contains(pt) {
                        continue;
                    }
                    let [hx, hy, hz] = scene.ai.lift_in(Some(a), pt);
                    // Aim at the lifted target. Rounding to the nearest of 16 directions
                    // leaves it within the half-angle, even across a large drop.
                    let (dir, _) = facing_toward((gx, gy), (hx, hy));
                    let prism = scene.ai.prism_under(Some(a), pt);
                    let drawn = cones[dir as usize]
                        .iter()
                        .any(|s| s.prism == prism && s.contains(pt));
                    let enabled = |k| scene.world.patches.is_obstacle_enabled(k);
                    let hidden = scene.ai.area_prism.iter().any(|(&area, ks)| {
                        nav.areas[area].contains(pt)
                            && ks.iter().any(|&k| {
                                let p = &scene.ai.prisms[k];
                                enabled(k)
                                    && p.zmax > hz + 0.1
                                    && Some(k) != prism
                                    && perception::point_in_poly(pt, &p.screen)
                            })
                    });
                    let reach = perception::plane_reach(400., eye[2] - hz);
                    let distance = (hx - gx).hypot((hy - gy) * Y_STRETCH);
                    let truth = !hidden
                        && distance <= reach
                        && perception::line_of_sight(&scene.ai.prisms, enabled, &carts, eye, [hx, hy, hz + perception::TARGET_HEIGHT]);
                    total += 1;
                    covered += usize::from(hidden);
                    visible += usize::from(truth);
                    misses += usize::from(truth && !drawn);
                    extra += usize::from(!truth && drawn);
                }
            }
        }
        println!("{id} total={total} visible={visible} covered={covered} missed={misses} extra={extra}");
        assert!(total > 0 && (misses + extra) * 100 <= total * 2);
        if id == "P22" {
            assert!(visible > 1000 && misses * 50 < visible && extra * 50 < visible);
        } else {
            assert_eq!(visible + extra, 0, "{id} has a solid floor between the two levels");
        }
    }
}
