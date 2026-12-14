//! Round 55 part C: headless audit and regression tests for vision between floors,
//! towers, wall walks, stairs, ladders, platforms, building interiors, and view cones.

use rhviewer::ai::overlay::cone_strips;
use rhviewer::ai::perception::{
    self, EYE_STANDING, HALF_ANGLE, NEAR2, Prism, TARGET_CROUCHED, TARGET_HEIGHT, TOUCH2, View, Y_STRETCH,
};
use rhviewer::gamedata::test_game_data;
use rhviewer::nav::NavMesh;
use rhviewer::scene::{Scene, SpriteKind};

/// Reference implementation of `Game.exe` `FUN_00489680` + `FUN_0048db80` + `FUN_00489eb0`
/// + `FUN_004eff80(…, 2)` + `FUN_004ef63c` (`flags & 4` area prisms).
///
/// Key differences from the pre-fix engine checked here:
/// 1. `area_prisms`: `Game.exe` `0x4ef63c` registers every WOAW with `has_area` (bit 2, `o.area.is_some()`),
///    not requiring `WOAW_PROJECTION` (bit 0).
/// 2. `FUN_00489680` `0x489936..0x48994c`: compares **2D** ground squared distance (`dx² + (dy·Y_STRETCH)²`)
///    against `reach²` (`FUN_0048db80`), NOT 3D distance squared!
/// 3. `FUN_00489680` `0x4898d2..0x489922`: `d2_3d < 400` returns `1.0` unconditionally (no LOS),
///    and `d2_2d <= 3600` lets `dot < 0` pass into `FUN_00489eb0`, which then uses `d2_3d <= 3600`
///    for the ±4-sector near check vs cone half-planes.
struct GameRef {
    prisms: Vec<Prism>,
    area_prisms: std::collections::HashMap<usize, Vec<usize>>,
}

impl GameRef {
    fn new(scene: &Scene) -> Self {
        let prisms: Vec<Prism> = scene.level.obstacles.iter().map(Prism::new).collect();
        let mut area_prisms: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
        if let Some(nav) = scene.nav.as_ref() {
            for (k, o) in scene.level.obstacles.iter().enumerate() {
                if let Some((flat, _)) = o.area
                    && let Some(Some(a)) = nav.flat.get(usize::from(flat))
                {
                    area_prisms.entry(*a).or_default().push(k);
                }
            }
        }
        Self { prisms, area_prisms }
    }

    fn prism_under(&self, area: Option<usize>, p: (f32, f32), elevated: bool) -> Option<usize> {
        let list = self.area_prisms.get(&area?)?;
        if let Some(hit) = list
            .iter()
            .copied()
            .filter(|&k| perception::point_in_poly(p, &self.prisms[k].screen))
            .max_by(|&a, &b| self.prisms[a].zmax.total_cmp(&self.prisms[b].zmax))
        {
            return Some(hit);
        }
        if elevated {
            return list
                .iter()
                .copied()
                .filter(|&k| !self.prisms[k].screen.is_empty())
                .min_by(|&a, &b| {
                    perception::dist_sq_to_poly(p, &self.prisms[a].screen)
                        .total_cmp(&perception::dist_sq_to_poly(p, &self.prisms[b].screen))
                        .then_with(|| self.prisms[b].zmax.total_cmp(&self.prisms[a].zmax))
                });
        }
        None
    }

    fn lift(&self, nav: &NavMesh, area: Option<usize>, p: (f32, f32)) -> [f32; 3] {
        let elev = area.is_some_and(|a| nav.areas[a].layer > 0);
        self.prism_under(area, p, elev)
            .map_or([p.0, p.1, 0.0], |k| self.prisms[k].lift(p))
    }

    /// `FUN_00489680` geometry score (before posture/movement multipliers).
    #[allow(clippy::too_many_arguments)]
    fn visibility(
        &self,
        scene: &Scene,
        g_area: usize,
        g_pos: (f32, f32),
        g_angle: f32,
        h_area: usize,
        h_pos: (f32, f32),
        crouched: bool,
        mode: u32,
    ) -> f32 {
        let base_range = if mode & 6 != 0 { 300.0 } else { 400.0 };
        let nav = scene.nav.as_ref().unwrap();
        let gf = self.lift(nav, Some(g_area), g_pos);
        let hf = self.lift(nav, Some(h_area), h_pos);
        let eye = [gf[0], gf[1], gf[2] + EYE_STANDING];
        let tz = if crouched { TARGET_CROUCHED } else { TARGET_HEIGHT };
        let target = [hf[0], hf[1], hf[2] + tz];
        let d = [target[0] - eye[0], (target[1] - eye[1]) * Y_STRETCH, target[2] - eye[2]];
        let d2_2d = d[0] * d[0] + d[1] * d[1];
        if d2_2d > base_range * base_range {
            return 0.0;
        }
        let fwd = (g_angle.sin(), -g_angle.cos());
        let front = fwd.0 * d[0] + fwd.1 * d[1];
        if front < 0.0 && d2_2d > NEAR2 {
            return 0.0;
        }
        let d2_3d = d2_2d + d[2] * d[2];
        if d2_3d < TOUCH2 {
            return 1.0;
        }
        let enabled = |k: usize| scene.world.patches.is_obstacle_enabled(k);
        let plane = self
            .prism_under(Some(h_area), h_pos, nav.areas[h_area].layer > 0)
            .map(|k| &self.prisms[k]);
        let eye_h = plane.map_or(eye[2], |p| p.height_above_top(eye));
        let mut reach = perception::plane_reach(base_range, eye_h);
        let view = View { eye, angle: g_angle, half_angle: HALF_ANGLE, range: base_range };
        if matches!(mode, 2 | 4) && reach > 0.0 && reach < 400.0 {
            let layer = plane
                .and_then(|_| scene.nav.as_ref().map(|n| n.areas[h_area].layer))
                .unwrap_or(0);
            let probes = perception::light_probes(&view, reach, |x, y| plane.map_or(0.0, |p| p.top.at(x, y)));
            let lit = |c: (f32, f32)| {
                let mut at = self.lift(nav, nav.locate(c, Some(layer)), c);
                at[2] += 0.1;
                perception::line_of_sight(&self.prisms, enabled, &[], eye, at)
            };
            reach = perception::lit_effective_range(
                &probes,
                perception::lamps(&scene.level, mode, layer),
                lit,
                reach,
                400.0,
            );
        }
        if d2_2d > reach * reach {
            return 0.0;
        }
        // FUN_00489eb0 cone check (uses d2_3d <= 3600 for near vs half-planes)
        if d2_3d <= NEAR2 {
            if front < 0.0 {
                return 0.0;
            }
        } else {
            let g = d2_2d.sqrt().max(1e-6);
            if front / g < HALF_ANGLE.cos() {
                return 0.0;
            }
        }
        if !perception::line_of_sight(&self.prisms, enabled, &[], eye, target) {
            return 0.0;
        }
        if d2_2d <= NEAR2 {
            1.0
        } else {
            perception::distance_score(d2_3d.sqrt(), base_range)
        }
    }
}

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

/// Original flat wedge, retained as a baseline for the audit.
fn in_drawn_flat_cone(g_pos: (f32, f32), angle: f32, range: f32, target_map: (f32, f32)) -> bool {
    let dx = target_map.0 - g_pos.0;
    let dy = (target_map.1 - g_pos.1) * Y_STRETCH;
    let d = dx.hypot(dy);
    if d > range || d < 1e-3 {
        return d <= range;
    }
    let fwd = (angle.sin(), -angle.cos());
    (fwd.0 * dx + fwd.1 * dy) / d >= HALF_ANGLE.cos()
}

struct PlaceSpec {
    id: &'static str,
    mission: &'static str,
    desc: &'static str,
    flat_a: u16,
    flat_b: u16,
    /// Optional patch index to also test activated (cutaway open).
    cutaway_patch: Option<usize>,
}

#[test]
#[ignore] // Diagnostic audit probe: run with `cargo test --release --test tower_vision audit_places -- --ignored --nocapture`
fn audit_places() {
    let Some(gd) = test_game_data() else { return };
    let places = [
        // Leicester (S02_Lei_MP)
        PlaceSpec { id: "P01", mission: "S02_Lei_MP", desc: "Leicester Prison Tower L2(62) vs L4(84)", flat_a: 62, flat_b: 84, cutaway_patch: Some(0) },
        PlaceSpec { id: "P02", mission: "S02_Lei_MP", desc: "Leicester Prison Tower L4(84) vs L6 roof(103)", flat_a: 84, flat_b: 103, cutaway_patch: Some(13) },
        PlaceSpec { id: "P03", mission: "S02_Lei_MP", desc: "Leicester East Gatehouse L0(33) vs L4(82)", flat_a: 33, flat_b: 82, cutaway_patch: None },
        PlaceSpec { id: "P04", mission: "S02_Lei_MP", desc: "Leicester East Gatehouse L4(82) vs L6(97)", flat_a: 82, flat_b: 97, cutaway_patch: None },
        PlaceSpec { id: "P05", mission: "S02_Lei_MP", desc: "Leicester Drawbridge Courtyard L0(33) vs Wall L2(56)", flat_a: 33, flat_b: 56, cutaway_patch: None },
        PlaceSpec { id: "P06", mission: "S02_Lei_MP", desc: "Leicester Drawbridge Wall L2(56) vs Tower L4(78)", flat_a: 56, flat_b: 78, cutaway_patch: None },
        PlaceSpec { id: "P07", mission: "S02_Lei_MP", desc: "Leicester Ranulph Great Hall L2(64) vs Tower L4(86)", flat_a: 64, flat_b: 86, cutaway_patch: Some(6) },
        // Lincoln (H01_Lin_VL, H05_Lin_EC)
        PlaceSpec { id: "P08", mission: "H01_Lin_VL", desc: "Lincoln Keep L2(54) vs L6(78)", flat_a: 54, flat_b: 78, cutaway_patch: None },
        PlaceSpec { id: "P09", mission: "H01_Lin_VL", desc: "Lincoln Keep L6(79) vs L8(90)", flat_a: 79, flat_b: 90, cutaway_patch: None },
        PlaceSpec { id: "P10", mission: "H01_Lin_VL", desc: "Lincoln Drawbridge Courtyard L0(24) vs Wall L4(64)", flat_a: 24, flat_b: 64, cutaway_patch: None },
        PlaceSpec { id: "P11", mission: "H05_Lin_EC", desc: "Lincoln Night L0(27) vs Wall L4(67)", flat_a: 27, flat_b: 67, cutaway_patch: None },
        // Derby (H03_Der_MK, S04_Der_EC)
        PlaceSpec { id: "P12", mission: "H03_Der_MK", desc: "Derby Keep L6(38) vs L10(49)", flat_a: 38, flat_b: 49, cutaway_patch: None },
        PlaceSpec { id: "P13", mission: "H03_Der_MK", desc: "Derby Keep L10(49) vs L11(50)", flat_a: 49, flat_b: 50, cutaway_patch: None },
        PlaceSpec { id: "P14", mission: "H03_Der_MK", desc: "Derby South Gate L0(0) vs L2(21) via ladder", flat_a: 0, flat_b: 21, cutaway_patch: None },
        PlaceSpec { id: "P15", mission: "S04_Der_EC", desc: "Derby Night Keep L6(38) vs NO_PROJ L11(51)", flat_a: 38, flat_b: 51, cutaway_patch: None },
        // Nottingham (H02_Not_EC, H12_Not_MP)
        PlaceSpec { id: "P16", mission: "H02_Not_EC", desc: "Nottingham Night Keep L4(103) vs L6(112)", flat_a: 103, flat_b: 112, cutaway_patch: None },
        PlaceSpec { id: "P17", mission: "H12_Not_MP", desc: "Nottingham Day Keep L4(104) vs NO_PROJ L5(107)", flat_a: 104, flat_b: 107, cutaway_patch: None },
        PlaceSpec { id: "P18", mission: "H12_Not_MP", desc: "Nottingham Day South Wall L0(0) vs L2(87)", flat_a: 0, flat_b: 87, cutaway_patch: None },
        // York (H10_Yor_VL, S05_Yrk_EC)
        PlaceSpec { id: "P19", mission: "H10_Yor_VL", desc: "York Night Citadel L2(106) vs L4(148)", flat_a: 106, flat_b: 148, cutaway_patch: None },
        PlaceSpec { id: "P20", mission: "S05_Yrk_EC", desc: "York Day NO_PROJ L1(49) vs L2(74)", flat_a: 49, flat_b: 74, cutaway_patch: None },
        // Forest & Sherwood
        PlaceSpec { id: "P21", mission: "Emb03_FoC_MP", desc: "Forest Ambush L0(0) vs Rock Platform L1(24)", flat_a: 0, flat_b: 24, cutaway_patch: None },
        PlaceSpec { id: "P22", mission: "Sherwood", desc: "Sherwood Camp L0(0) vs Treehouse L2(31)", flat_a: 0, flat_b: 31, cutaway_patch: None },
    ];

    for p in &places {
        let mut scene = Scene::load(&gd, p.mission).unwrap();
        let gref = GameRef::new(&scene);
        let nav = scene.nav.as_ref().unwrap().clone();
        let Some(a_idx) = nav.flat.get(usize::from(p.flat_a)).copied().flatten() else {
            println!("{} {}: flat_a={} missing", p.id, p.desc, p.flat_a);
            continue;
        };
        let Some(b_idx) = nav.flat.get(usize::from(p.flat_b)).copied().flatten() else {
            println!("{} {}: flat_b={} missing", p.id, p.desc, p.flat_b);
            continue;
        };
        let mut pts_a = sample_area(&nav, a_idx, 16);
        let pts_b = sample_area(&nav, b_idx, 16);
        // For huge layer-0 areas (flat 0), restrict to points within 420 px of area B's bbox.
        let bb = nav.areas[b_idx].bbox;
        if p.flat_a == 0 {
            pts_a.clear();
            let mut y = (bb.1 - 350.0).max(0.0);
            while y <= bb.3 + 350.0 && pts_a.len() < 24 {
                let mut x = (bb.0 - 350.0).max(0.0);
                while x <= bb.2 + 350.0 && pts_a.len() < 24 {
                    if nav.areas[a_idx].contains((x, y)) {
                        pts_a.push((x, y));
                    }
                    x += 65.0;
                }
                y += 65.0;
            }
        }
        let za: Vec<f32> = pts_a.iter().map(|&pt| gref.lift(&nav, Some(a_idx), pt)[2]).collect();
        let zb: Vec<f32> = pts_b.iter().map(|&pt| gref.lift(&nav, Some(b_idx), pt)[2]).collect();
        let eng_za: Vec<f32> = pts_a.iter().map(|&pt| scene.ai.lift_in(Some(a_idx), pt)[2]).collect();
        let eng_zb: Vec<f32> = pts_b.iter().map(|&pt| scene.ai.lift_in(Some(b_idx), pt)[2]).collect();

        // Pick one guard (non-rider, non-drunk, normal view) and one hero
        let g = scene.ai.npcs.iter().position(|n| {
            n.role == rhviewer::ai::Role::Guard
                && !scene.actions.npcs.get(&n.sprite).is_some_and(|x| x.rider || x.drunk > 0)
        }).unwrap();
        let gs = scene.ai.npcs[g].sprite;
        let h = scene.sprites.iter().position(|s| s.kind == SpriteKind::Hero).unwrap();
        scene.ai.npcs[g].head = 0.0;
        scene.ai.npcs[g].tracking = false;
        scene.ai.npcs[g].sub = rhviewer::ai::sub::ONPOST;

        println!(
            "\n{} [{}] {} | A(L{},f{}) z_ref={:.0}..{:.0} z_eng={:.0}..{:.0} ({} pts) | B(L{},f{}) z_ref={:.0}..{:.0} z_eng={:.0}..{:.0} ({} pts)",
            p.id,
            p.mission,
            p.desc,
            nav.areas[a_idx].layer,
            p.flat_a,
            za.iter().copied().fold(f32::MAX, f32::min),
            za.iter().copied().fold(f32::MIN, f32::max),
            eng_za.iter().copied().fold(f32::MAX, f32::min),
            eng_za.iter().copied().fold(f32::MIN, f32::max),
            pts_a.len(),
            nav.areas[b_idx].layer,
            p.flat_b,
            zb.iter().copied().fold(f32::MAX, f32::min),
            zb.iter().copied().fold(f32::MIN, f32::max),
            eng_zb.iter().copied().fold(f32::MAX, f32::min),
            eng_zb.iter().copied().fold(f32::MIN, f32::max),
            pts_b.len(),
        );

        let patch_states: Vec<(&str, bool)> = if p.cutaway_patch.is_some() {
            vec![("closed", false), ("cutaway_open", true)]
        } else {
            vec![("default", false)]
        };

        for (plabel, open) in patch_states {
            if let Some(pi) = p.cutaway_patch {
                let mut nv = scene.nav.take();
                scene.world.patches.set_patch_active(pi, open, 0, &mut scene.sprites, nv.as_mut());
                scene.nav = nv;
            }
            for &(mode_label, mode) in &[("day", 1u32), ("night", 4u32)] {
                scene.mission.mode = mode;
                scene.ai.range = if mode & 6 != 0 { 300.0 } else { 400.0 };
                for &(dir_label, g_a, g_pts, h_a, h_pts) in &[
                    ("A->B", a_idx, &pts_a, b_idx, &pts_b),
                    ("B->A", b_idx, &pts_b, a_idx, &pts_a),
                ] {
                    for &(posture, crouched) in &[("stand", false), ("crouch", true)] {
                        let (mut total, mut ref_see, mut eng_see, mut ref_only, mut eng_only, mut flat_lies, mut clipped_lies) =
                            (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
                        let mut sample_diff = None;
                        for &gp in g_pts {
                            for &hp in h_pts {
                                // Only consider pairs within 420 iso px horizontally
                                let d2d = (hp.0 - gp.0).hypot((hp.1 - gp.1) * Y_STRETCH);
                                if d2d > 420.0 {
                                    continue;
                                }
                                total += 1;
                                let (dir, ang) = facing_toward(gp, hp);
                                place(&mut scene, gs, g_a, gp, dir, false);
                                place(&mut scene, h, h_a, hp, 0, crouched);
                                let ev = scene.ai.visibility(&scene, g, h) > 0.0;
                                let rv = gref.visibility(&scene, g_a, gp, ang, h_a, hp, crouched, mode) > 0.0;
                                let flat_cone = in_drawn_flat_cone(gp, ang, scene.ai.range, hp);
                                let floor = scene.ai.prism_under(Some(h_a), hp);
                                let clip_cone = cone_strips(&scene, &scene.ai, g).iter()
                                    .any(|s| s.prism == floor && s.contains(hp));
                                if rv { ref_see += 1; }
                                if ev { eng_see += 1; }
                                if rv && !ev {
                                    ref_only += 1;
                                    if sample_diff.is_none() {
                                        sample_diff = Some(("REF_ONLY", gp, hp, gref.lift(&nav, Some(g_a), gp)[2], gref.lift(&nav, Some(h_a), hp)[2], d2d));
                                    }
                                }
                                if ev && !rv {
                                    eng_only += 1;
                                    if sample_diff.is_none() {
                                        sample_diff = Some(("ENG_ONLY", gp, hp, gref.lift(&nav, Some(g_a), gp)[2], gref.lift(&nav, Some(h_a), hp)[2], d2d));
                                    }
                                }
                                if flat_cone && !rv {
                                    flat_lies += 1;
                                }
                                if clip_cone && !rv {
                                    clipped_lies += 1;
                                }
                            }
                        }
                        if total > 0 && (ref_only > 0 || eng_only > 0 || (posture == "stand" && (ref_see > 0 || flat_lies > 0))) {
                            print!(
                                "  [{plabel:12} {mode_label:5} {dir_label} {posture:6}] n={total:3} ref={ref_see:3} eng={eng_see:3} diff(r={ref_only:2},e={eng_only:2}) cone_lies(flat={flat_lies:3},clip={clipped_lies:3})"
                            );
                            if let Some((tag, gp, hp, zg, zh, d2d)) = sample_diff {
                                print!(" ex={tag} g=({:.0},{:.0},z={:.0})->h=({:.0},{:.0},z={:.0}) d2d={:.0}", gp.0, gp.1, zg, hp.0, hp.1, zh, d2d);
                            }
                            println!();
                        }
                    }
                }
            }
        }
    }
}

/// Deep cross-floor audit: for every pair of different-layer (or different-height) areas within
/// 350 px in S02_Lei_MP and the 5 big castles + Emb03 + Sherwood, find where `Game.exe` sees
/// between floors, classify WHY (floor without WOAW_SIGHT, cutaway patch, open stairs/parapet),
/// and check shadow revealing + building interiors + sees_around.
#[test]
#[ignore]
fn audit_cross_floor_sightlines() {
    let Some(gd) = test_game_data() else { return };
    for &mission in &[
        "S02_Lei_MP",
        "H01_Lin_VL",
        "H05_Lin_EC",
        "H03_Der_MK",
        "H02_Not_EC",
        "H12_Not_MP",
        "H10_Yor_VL",
        "S05_Yrk_EC",
        "Emb03_FoC_MP",
        "Sherwood",
    ] {
        let scene = Scene::load(&gd, mission).unwrap();
        let gref = GameRef::new(&scene);
        let nav = scene.nav.as_ref().unwrap();
        // Sample every non-interior area (12 pts each, or more for big L0 areas near elevated areas).
        let mut area_pts: Vec<Vec<(f32, f32)>> = Vec::with_capacity(nav.areas.len());
        let mut area_z: Vec<(f32, f32)> = Vec::with_capacity(nav.areas.len());
        for a in 0..nav.areas.len() {
            if nav.areas[a].interior {
                area_pts.push(Vec::new());
                area_z.push((0.0, 0.0));
                continue;
            }
            let pts = sample_area(nav, a, 24);
            let mut zmin = f32::MAX;
            let mut zmax = f32::MIN;
            for &pt in &pts {
                let z = gref.lift(nav, Some(a), pt)[2];
                zmin = zmin.min(z);
                zmax = zmax.max(z);
            }
            if pts.is_empty() {
                zmin = 0.0;
                zmax = 0.0;
            }
            area_pts.push(pts);
            area_z.push((zmin, zmax));
        }

        // Check every guard at their real mission position against sampled points on ALL OTHER layers!
        let mut guard_cross_hits = 0usize;
        let mut same_xy_floor_see = Vec::new();
        let enabled = |k: usize| scene.world.patches.is_obstacle_enabled(k);

        for (ni, n) in scene.ai.npcs.iter().enumerate() {
            if n.role != rhviewer::ai::Role::Guard {
                continue;
            }
            let sp = &scene.sprites[n.sprite];
            if sp.hidden {
                continue;
            }
            let Some(m) = sp.motion.as_deref() else { continue };
            let Some(ga) = m.area else { continue };
            let glayer = nav.areas[ga].layer;
            let gf = gref.lift(nav, Some(ga), m.pos);
            let eye = [gf[0], gf[1], gf[2] + EYE_STANDING];

            for ha in 0..nav.areas.len() {
                if nav.areas[ha].interior || nav.areas[ha].layer == glayer {
                    continue;
                }
                let hlayer = nav.areas[ha].layer;
                // Quick bbox check
                let bb = nav.areas[ha].bbox;
                if m.pos.0 + 420.0 < bb.0 || m.pos.0 - 420.0 > bb.2 || m.pos.1 + 420.0 < bb.1 || m.pos.1 - 420.0 > bb.3 {
                    continue;
                }
                let mut seen_pts = 0usize;
                let mut direct_vertical = 0usize;
                let mut non_sight_floor_hit = false;
                for &hp in &area_pts[ha] {
                    let hf = gref.lift(nav, Some(ha), hp);
                    let dz = (hf[2] - gf[2]).abs();
                    if dz < 35.0 {
                        continue;
                    }
                    let d2d = (hf[0] - gf[0]).hypot((hf[1] - gf[1]) * Y_STRETCH);
                    let range = if scene.mission.mode & 6 != 0 { 300.0 } else { 400.0 };
                    if d2d > range {
                        continue;
                    }
                    let target = [hf[0], hf[1], hf[2] + TARGET_HEIGHT];
                    if perception::line_of_sight(&gref.prisms, enabled, &[], eye, target) {
                        seen_pts += 1;
                        // Check if this LOS segment actually passes through a NON-SIGHT prism (flags & 2 == 0)!
                        let passes_non_sight = gref.prisms.iter().enumerate().any(|(k, pr)| {
                            !pr.blocks_sight() && enabled(k) && pr.blocks(eye, target)
                        });
                        if passes_non_sight {
                            non_sight_floor_hit = true;
                        }
                        if d2d < 120.0 {
                            direct_vertical += 1;
                        }
                    }
                }
                if seen_pts > 0 {
                    guard_cross_hits += 1;
                    if direct_vertical > 0 || non_sight_floor_hit {
                        same_xy_floor_see.push((
                            ni,
                            glayer,
                            nav.areas[ga].flat,
                            gf[2].round() as i32,
                            hlayer,
                            nav.areas[ha].flat,
                            area_z[ha].0.round() as i32,
                            seen_pts,
                            direct_vertical,
                            non_sight_floor_hit,
                        ));
                    }
                }
            }
        }
        println!(
            "\n=== {mission} (mode={}) : guard->other-layer LOS area-pairs={guard_cross_hits}, close/through-non-sight={}",
            scene.mission.mode,
            same_xy_floor_see.len()
        );
        for row in same_xy_floor_see.iter().take(18) {
            println!(
                "  guard#{:3} L{}(f{},z={:3}) -> L{}(f{},z={:3}): seen={} close(<120px)={} through_non_sight_prism={}",
                row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9
            );
        }
    }
}

// =========================================================================
// Regression tests reproducing each Round 55 part C defect against Game.exe
// =========================================================================

/// Defect 1 (`FUN_00489680` `0x489936..0x48994c` [bin]): `FUN_0048db80` already shrinks the
/// horizontal reach to `sqrt(range² − h²)`, and `FUN_00489680` compares the **2D** ground distance
/// squared (`dx² + (dy·Y_STRETCH)²`) against `reach²` — not the 3D distance squared.
/// Subtracting vertical separation twice blinded guards on elevated towers/platforms at mid-long
/// diagonal range (e.g. Derby Keep L10->L6 crouched, York Citadel L4->L2, Emb03 rock platform).
#[test]
fn cross_floor_visibility_uses_2d_distance_against_plane_reach() {
    let Some(gd) = test_game_data() else { return };
    // Derby Keep (H03_Der_MK): guard on L10 (fa=49, z=530) looking down at crouched hero on L6
    // (fa=38, z=470), horizontal 3D-ground distance ~267 px, vertical drop h=105 px.
    let mut scene = Scene::load(&gd, "H03_Der_MK").unwrap();
    let nav = scene.nav.as_ref().unwrap().clone();
    let a_l6 = nav.flat[38].unwrap();
    let a_l10 = nav.flat[49].unwrap();
    let g = scene
        .ai
        .npcs
        .iter()
        .position(|n| {
            n.role == rhviewer::ai::Role::Guard
                && !scene.actions.npcs.get(&n.sprite).is_some_and(|x| x.rider || x.drunk > 0)
        })
        .unwrap();
    let gs = scene.ai.npcs[g].sprite;
    let h = scene.sprites.iter().position(|s| s.kind == SpriteKind::Hero).unwrap();
    scene.ai.npcs[g].head = 0.0;
    scene.ai.npcs[g].tracking = false;
    scene.ai.npcs[g].sub = rhviewer::ai::sub::ONPOST;
    // Stand hero on Derby L6 (fa=38, z=445..470) outside any HIRN/BUSH spot, guard on L10 (fa=49, z=530)
    // in day mode: d2d ≈ 376..390, vertical h = 575 - 445 = 130, plane_reach = sqrt(400² - 130²) = 378.3.
    // With 3D distance against plane_reach (the old double-subtraction bug), d2_3d = d2_2d + 85² > reach²!
    scene.mission.mode = 1; // day: base range 400
    scene.ai.range = 400.0;
    let gp = (871.0, 377.0);
    let hp = (503.0, 484.0);
    let (dir, _) = facing_toward(gp, hp);
    place(&mut scene, gs, a_l10, gp, dir, false);
    place(&mut scene, h, a_l6, hp, 0, false);
    assert!(
        scene.ai.visibility(&scene, g, h) > 0.0,
        "Derby L10 (z=530) guard must see standing hero on L6 (z=445) within plane_reach"
    );

    // York Citadel (H10_Yor_VL): L4 (fa=148, z=225) <-> L2 (fa=106, z=90) in day mode.
    let mut yscene = Scene::load(&gd, "H10_Yor_VL").unwrap();
    let ynav = yscene.nav.as_ref().unwrap().clone();
    let ya_l2 = ynav.flat[106].unwrap();
    let ya_l4 = ynav.flat[148].unwrap();
    let yg = yscene
        .ai
        .npcs
        .iter()
        .position(|n| {
            n.role == rhviewer::ai::Role::Guard
                && !yscene.actions.npcs.get(&n.sprite).is_some_and(|x| x.rider || x.drunk > 0)
        })
        .unwrap();
    let ygs = yscene.ai.npcs[yg].sprite;
    let yh = yscene.sprites.iter().position(|s| s.kind == SpriteKind::Hero).unwrap();
    yscene.ai.npcs[yg].head = 0.0;
    yscene.ai.npcs[yg].tracking = false;
    yscene.ai.npcs[yg].sub = rhviewer::ai::sub::ONPOST;
    yscene.mission.mode = 1; // day: base range 400
    yscene.ai.range = 400.0;

    let ygp = (2523.0, 620.0);
    let yhp = (2593.0, 834.0);
    let (ydir, _) = facing_toward(ygp, yhp);
    place(&mut yscene, ygs, ya_l4, ygp, ydir, false);
    place(&mut yscene, yh, ya_l2, yhp, 0, false);
    assert!(
        yscene.ai.visibility(&yscene, yg, yh) > 0.0,
        "York L4 (z=225) guard must see standing hero on L2 (z=90) in day within plane_reach"
    );
}

/// Defect 2 (`FUN_004ef63c` [bin]): `Game.exe` registers every WOAW obstacle with `has_area`
/// (bit 2, `o.area.is_some()`) on its walk area, without requiring `WOAW_PROJECTION` (bit 0).
/// Three elevated castle areas (Derby L11 fa=51 obs 270 z=269, Nottingham L5 fa=107 obs 379 z=292,
/// York L1 fa=49 obs 372 z=195) lack bit 0 and previously dropped to z=0.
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

/// Defect 3 (`FUN_0046d6a4` / `FUN_00462aa0` [bin]): in `Game.exe`, `sprite+0xec` stays on the
/// area's projection obstacle across doorways, stairs, ladders, climbing walls, and elevated floor
/// edges. Stateless strict `point_in_poly` previously dropped characters to `z = 0` mid-climb
/// (Lincoln climbing wall fa=77, York climbing wall fa=55, Sherwood ladder fa=26), at elevated
/// doorways (142/171 AZ stops, 75/81 FARM doors), and on elevated walk edges (Lincoln L4 fa=75).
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

/// Defect 4 (`FUN_00487df5`, `FUN_00489680`, `FUN_0048a130` [bin]): a character hidden inside a
/// closed FARM building interior (`climb.inside`, `hidden`) must neither reveal outside grey-shadow
/// guards, be revealed from outside, nor be seen by `Ai::visibility` or `Ai::sees_around`.
#[test]
fn closed_building_interior_blocks_sight_and_shadow_reveals() {
    let Some(gd) = test_game_data() else { return };
    let mut scene = Scene::load(&gd, "S02_Lei_MP").unwrap();
    let mut rt = rhviewer::script::ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
    let nav = scene.nav.as_ref().unwrap().clone();
    // Pick a courtyard guard on L0 fa=33 and a hero standing right next to him, then put the hero
    // inside a building (`climb.inside = true`, `hidden = true`).
    let g = scene
        .ai
        .npcs
        .iter()
        .position(|n| {
            n.role == rhviewer::ai::Role::Guard
                && !scene.sprites[n.sprite].hidden
                && scene.sprites[n.sprite].motion.as_deref().is_some_and(|m| m.area == nav.flat[33])
        })
        .unwrap();
    let gs = scene.ai.npcs[g].sprite;
    let ga = scene.sprites[gs].motion.as_deref().unwrap().area.unwrap();
    let h = scene.sprites.iter().position(|s| s.kind == SpriteKind::Hero).unwrap();
    scene.ai.npcs[g].head = 0.0;
    scene.ai.npcs[g].tracking = false;
    scene.ai.npcs[g].sub = rhviewer::ai::sub::ONPOST;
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

    // Put hero inside building while guard is blipped (grey shadow) right beside him; stepping
    // the script runtime for 16 ticks must NOT reveal the guard!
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

/// Defect 5 (`rhshadowpolygon.cpp` `0x58e7f0` [bin]): the drawn green FOV cone must be clipped by
/// enabled `WOAW_SIGHT` walls/tower obstacles instead of painting an unoccluded flat wedge through
/// solid tower walls.
#[test]
fn drawn_view_cone_is_clipped_by_tower_walls() {
    let Some(gd) = test_game_data() else { return };
    let mut scene = Scene::load(&gd, "S02_Lei_MP").unwrap();
    let nav = scene.nav.as_ref().unwrap().clone();
    // Place a guard inside Leicester Prison Tower L4 (fa=84, z=120) facing the solid tower wall.
    let area = nav.flat[84].unwrap();
    let pts = sample_area(&nav, area, 8);
    let gp = pts[0];
    let g = scene
        .ai
        .npcs
        .iter()
        .position(|n| {
            n.role == rhviewer::ai::Role::Guard
                && !scene.actions.npcs.get(&n.sprite).is_some_and(|x| x.rider || x.drunk > 0)
        })
        .unwrap();
    let gs = scene.ai.npcs[g].sprite;
    scene.ai.npcs[g].head = 0.0;
    scene.ai.npcs[g].tracking = false;
    scene.ai.npcs[g].sub = rhviewer::ai::sub::ONPOST;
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

/// Include every mission, even when the viewport would normally cull distant guards.
#[test]
#[ignore]
fn time_cones() {
    use std::time::Instant;
    let Some(gd) = test_game_data() else { return };
    // Use the game's renderer. Set SDL_VIDEO_DRIVER=offscreen on a headless host.
    let sdl = sdl3::init().unwrap();
    let video = sdl.video().unwrap();
    let mut canvas = video.window("Cone benchmark", 1920, 1080).hidden().build().unwrap().into_canvas();
    println!("mission guards first_ms turning_ms cached_ms cached_draw_ms turning_draw_ms");
    for file in std::fs::read_dir(gd.find(&["DATA", "Levels"]).unwrap())
        .unwrap()
        .flatten()
    {
        let name = file.file_name();
        let Some(mission) = name.to_str().unwrap().strip_suffix(".rhm") else {
            continue;
        };
        let mut scene = Scene::load(&gd, mission).unwrap();
        let guards: Vec<_> = scene
            .ai
            .npcs
            .iter()
            .enumerate()
            .filter(|(_, n)| n.role == rhviewer::ai::Role::Guard && !scene.sprites[n.sprite].hidden)
            .map(|(i, _)| i)
            .take(60)
            .collect();
        if guards.is_empty() {
            continue;
        }
        let mut measure = |delta: f32, frames: usize| {
            let mut times = Vec::with_capacity(frames);
            for _ in 0..frames {
                let start = Instant::now();
                for &i in &guards {
                    scene.ai.npcs[i].head += delta;
                    std::hint::black_box(cone_strips(&scene, &scene.ai, i));
                }
                times.push(start.elapsed());
            }
            times.sort_unstable();
            times[frames / 2].as_secs_f64() * 1000.
        };
        let cold = measure(0., 1);
        let fresh = measure(0.001, 11);
        let cached = measure(0., 51);
        // Time the full overlay separately, with the whole map fitted in the viewport.
        let cam = rhviewer::render::Camera {
            x: 0.,
            y: 0.,
            zoom: (1920. / scene.backdrop.width as f32).min(1080. / scene.backdrop.height as f32),
        };
        for (i, npc) in scene.ai.npcs.iter().enumerate() {
            if !guards.contains(&i) {
                scene.sprites[npc.sprite].hidden = true;
            }
        }
        let mut draw = |delta: f32| {
            let mut times = Vec::new();
            for _ in 0..11 {
                for &i in &guards {
                    scene.ai.npcs[i].head += delta;
                }
                let start = Instant::now();
                rhviewer::ai::overlay::draw_with_alpha(&mut canvas, &scene, &scene.ai, &cam, true).unwrap();
                assert!(canvas.present());
                times.push(start.elapsed());
            }
            times.sort_unstable();
            times[5].as_secs_f64() * 1000.
        };
        let still = draw(0.);
        let turning = draw(0.001);
        println!("{mission} {} {cold:.3} {fresh:.3} {cached:.3} {still:.3} {turning:.3}", guards.len());
    }
}

#[test]
fn lower_floor_cones_follow_surface_sightlines() {
    let Some(gd) = test_game_data() else { return };
    for (id, mission, low, high) in [
        ("P09", "H01_Lin_VL", 79, 90),
        ("P13", "H03_Der_MK", 49, 50),
        ("P22", "Sherwood", 0, 31),
    ] {
        let mut scene = Scene::load(&gd, mission).unwrap();
        let nav = scene.nav.as_ref().unwrap().clone();
        let (a, b) = (nav.flat[low].unwrap(), nav.flat[high].unwrap());
        let g = scene
            .ai
            .npcs
            .iter()
            .position(|n| {
                scene.sprites[n.sprite].motion.is_some()
                    && !scene
                        .actions
                        .npcs
                        .get(&n.sprite)
                        .is_some_and(|x| x.rider || x.drunk > 0)
            })
            .unwrap();
        let gs = scene.ai.npcs[g].sprite;
        scene.ai.range = 400.;
        scene.ai.npcs[g].head = 0.;
        scene.ai.npcs[g].tracking = false;
        scene.ai.npcs[g].sub = rhviewer::ai::sub::ONPOST;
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
                        && perception::line_of_sight(&scene.ai.prisms, enabled, &carts, eye, [hx, hy, hz + 0.1]);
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
