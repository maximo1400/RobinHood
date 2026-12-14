//! F1 overlay of the AI: sight cones (coloured by main state), suspicion meter, substate name,
//! hearing ring and current route target.

use crate::render::stroke;
use super::perception::Y_STRETCH;
use super::{Ai, Role, main_state, sub};
use crate::render::Camera;
use crate::scene::Scene;
use anyhow::Result;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FPoint, RenderTarget};

fn state_color(main: u8, role: Role) -> Color {
    match (role, main) {
        (_, main_state::ATTACKING) => Color::RGBA(255, 40, 40, 70),
        (_, main_state::SEEKING) => Color::RGBA(255, 140, 0, 60),
        (_, main_state::WONDERING) => Color::RGBA(255, 230, 0, 55),
        (Role::Civilian, _) => Color::RGBA(120, 200, 255, 40),
        _ => Color::RGBA(60, 255, 60, 45),
    }
}

/// Draw cones and states of every active NPC (with alpha-blended FOV cones).
pub fn draw<T: RenderTarget>(canvas: &mut Canvas<T>, scene: &Scene, ai: &Ai, cam: &Camera) -> Result<()> {
    draw_with_alpha(canvas, scene, ai, cam, true)
}

/// Draw cones and states of every active NPC. When `alpha_fov` is `true`, cones are filled with
/// semi-transparent alpha blending (`MenuSettings::alpha_fov`); when `false`, cones render as
/// non-blended wireframes (outer contour, mid-range arc, and center ray).
pub fn draw_with_alpha<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    scene: &Scene,
    ai: &Ai,
    cam: &Camera,
    alpha_fov: bool,
) -> Result<()> {
    for (i, n) in ai.npcs.iter().enumerate() {
        let s = &scene.sprites[n.sprite];
        if s.hidden {
            continue;
        }
        let feet = s.motion.as_deref().map_or((s.pos.0 as f32, s.pos.1 as f32), |m| m.pos);
        if n.role != Role::Friendly
            && !matches!(n.sub, sub::SCRIPT_DRIVEN | sub::WASP_IN_ARMOUR | sub::UNDER_NET)
            && !cone_suppressed(scene, n)
        {
            let v = ai.view(scene, i);
            let c = state_color(n.main, n.role);
            // Cone on the ground plane (drawn at the feet), y de-stretched back to screen.
            let steps = 40;
            let mut pts = vec![cam.to_screen(feet.0, feet.1)];
            for k in 0..=steps {
                let a = v.angle - v.half_angle + 2.0 * v.half_angle * k as f32 / steps as f32;
                pts.push(cam.to_screen(feet.0 + v.range * a.sin(), feet.1 - v.range * a.cos() / Y_STRETCH));
            }
            if alpha_fov {
                canvas.set_blend_mode(BlendMode::Blend);
                canvas.set_draw_color(c);
                for w in pts[1..].windows(2) {
                    fill_triangle(canvas, pts[0], w[0], w[1])?;
                }
            }
            canvas.set_blend_mode(BlendMode::None);
            canvas.set_draw_color(Color::RGB(c.r, c.g, c.b));
            let mut outline = pts.clone();
            outline.push(pts[0]);
            stroke(canvas, outline.as_slice())?;
            if !alpha_fov {
                // Non-alpha mode: mid-range arc and center sight line so cone depth stays legible
                // without alpha-blending the interior.
                let mut mid_arc = Vec::with_capacity(steps + 1);
                for k in 0..=steps {
                    let a = v.angle - v.half_angle + 2.0 * v.half_angle * k as f32 / steps as f32;
                    mid_arc.push(cam.to_screen(
                        feet.0 + 0.5 * v.range * a.sin(),
                        feet.1 - 0.5 * v.range * a.cos() / Y_STRETCH,
                    ));
                }
                stroke(canvas, mid_arc.as_slice())?;
                let center_tip = cam.to_screen(
                    feet.0 + v.range * v.angle.sin(),
                    feet.1 - v.range * v.angle.cos() / Y_STRETCH,
                );
                stroke(canvas, &[pts[0], center_tip])?;
            }
        }
        // Route target.
        if let Some(g) = n.goal {
            canvas.set_draw_color(Color::RGB(0, 200, 255));
            stroke(canvas, &[cam.to_screen(feet.0, feet.1), cam.to_screen(g.0, g.1)])?;
        }
        // Meter bar and substate above the head.
        let head = cam.to_screen(feet.0, feet.1 - 80.0);
        if n.role != Role::Friendly {
            let w = 30.0;
            canvas.set_draw_color(Color::RGB(0, 0, 0));
            canvas.fill_rect(sdl3::render::FRect::new(head.x - w / 2.0 - 1.0, head.y - 1.0, w + 2.0, 5.0))?;
            let f = (n.meter / super::METER_VIEW).clamp(0.0, 1.0);
            canvas.set_draw_color(if n.meter >= super::METER_SHADOW { Color::RGB(255, 120, 0) } else { Color::RGB(255, 255, 0) });
            canvas.fill_rect(sdl3::render::FRect::new(head.x - w / 2.0, head.y, w * f, 3.0))?;
        }
        // A dead / KO'd / tied NPC keeps its last AI state: label its condition instead.
        let tied = scene.actions.npcs.get(&n.sprite).is_some_and(|a| a.tied);
        let label = if scene.npc_state(n.sprite) == Some(crate::actions::NpcState::Dead) {
            "DEAD".to_string()
        } else if matches!(scene.npc_state(n.sprite), Some(crate::actions::NpcState::KnockedOut { .. })) {
            "KO".to_string()
        } else if tied {
            "TIED".to_string()
        } else {
            format!("{} {}", n.main, sub::name(n.sub))
        };
        canvas.set_draw_color(Color::RGB(255, 255, 255));
        canvas.draw_debug_text(&label, FPoint::new(head.x - 4.0 * label.len() as f32, head.y - 10.0))?;
    }
    Ok(())
}

/// Scanline fill of a triangle with the current draw colour.
/// No sight cone for an NPC that cannot see: dead, knocked out, tied or carried
/// (`Scene::npc_disabled`), or in a `SUBSTATE-SLEEPING-*` state (main state 0, substates 1..=4 in
/// the name table). Such NPCs run no perception in `Game.exe` either (the sight check
/// `FUN_00486fa0` is only reached from the active-AI tick `0x48aa2c`) [inf].
pub fn cone_suppressed(scene: &Scene, n: &super::Npc) -> bool {
    scene.npc_disabled(n.sprite) || (n.main == 0 && (1..=4).contains(&n.sub))
}

fn fill_triangle<T: RenderTarget>(canvas: &mut Canvas<T>, a: FPoint, b: FPoint, c: FPoint) -> Result<()> {
    let mut v = [a, b, c];
    v.sort_by(|p, q| p.y.total_cmp(&q.y));
    let [p0, p1, p2] = v;
    let x_at = |p: FPoint, q: FPoint, y: f32| if (q.y - p.y).abs() < 1e-6 { p.x } else { p.x + (q.x - p.x) * (y - p.y) / (q.y - p.y) };
    let mut y = p0.y.ceil();
    while y <= p2.y {
        let xa = x_at(p0, p2, y);
        let xb = if y < p1.y { x_at(p0, p1, y) } else { x_at(p1, p2, y) };
        let (l, r) = if xa < xb { (xa, xb) } else { (xb, xa) };
        canvas.draw_line(FPoint::new(l, y), FPoint::new(r, y))?;
        y += 1.0;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use sdl3::pixels::PixelFormat;
    use sdl3::surface::Surface;

    #[test]
    fn alpha_fov_toggle_switches_between_filled_and_wireframe_cones() {
        let Some(gd) = test_game_data() else { return };
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let guard_idx = scene
            .ai
            .npcs
            .iter()
            .position(|n| {
                n.role == Role::Guard
                    && !scene.sprites[n.sprite].hidden
                    && !matches!(n.sub, sub::SCRIPT_DRIVEN | sub::WASP_IN_ARMOUR | sub::UNDER_NET)
            })
            .expect("H01 has at least one active guard");
        let s = &scene.sprites[scene.ai.npcs[guard_idx].sprite];
        let feet = (s.pos.0 as f32, s.pos.1 as f32);
        let cam = Camera::centered_on(feet, (640, 480), 1.0);

        let count_non_black = |alpha_fov: bool| -> usize {
            let mut canvas =
                Canvas::from_surface(Surface::new(640, 480, PixelFormat::RGBA32).unwrap()).unwrap();
            canvas.set_draw_color(Color::RGB(0, 0, 0));
            canvas.clear();
            draw_with_alpha(&mut canvas, &scene, &scene.ai, &cam, alpha_fov).unwrap();
            let shot = canvas.read_pixels(None).unwrap().convert_format(PixelFormat::RGBA32).unwrap();
            let (w, h, pitch) = (shot.width() as usize, shot.height() as usize, shot.pitch() as usize);
            shot.with_lock(|px| {
                let mut n = 0usize;
                for y in 0..h {
                    let row = &px[y * pitch..y * pitch + w * 4];
                    for chunk in row.chunks_exact(4) {
                        if chunk[0] != 0 || chunk[1] != 0 || chunk[2] != 0 {
                            n += 1;
                        }
                    }
                }
                n
            })
        };

        let filled_pixels = count_non_black(true);
        let wireframe_pixels = count_non_black(false);
        assert!(
            filled_pixels > wireframe_pixels * 2,
            "expected alpha_fov=true ({filled_pixels} px) to fill significantly more cone interior than wireframe ({wireframe_pixels} px)"
        );
        assert!(wireframe_pixels > 100, "wireframe cone should still draw visible outline/guides");
    }

    #[test]
    fn no_cone_for_dead_knocked_out_or_tied_npcs() {
        let Some(gd) = test_game_data() else { return };
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let i = scene
            .ai
            .npcs
            .iter()
            .position(|n| n.role == Role::Guard && scene.actions.npcs.contains_key(&n.sprite))
            .expect("H01 has a guard");
        let sp = scene.ai.npcs[i].sprite;
        assert!(!cone_suppressed(&scene, &scene.ai.npcs[i]));
        for st in [crate::actions::NpcState::Dead, crate::actions::NpcState::KnockedOut { until: u64::MAX }] {
            scene.actions.npcs.get_mut(&sp).unwrap().state = st;
            assert!(cone_suppressed(&scene, &scene.ai.npcs[i]), "{st:?}");
        }
        let a = scene.actions.npcs.get_mut(&sp).unwrap();
        a.state = crate::actions::NpcState::Active;
        a.tied = true;
        assert!(cone_suppressed(&scene, &scene.ai.npcs[i]));
        scene.actions.npcs.get_mut(&sp).unwrap().tied = false;
        let (m, s) = (scene.ai.npcs[i].main, scene.ai.npcs[i].sub);
        scene.ai.npcs[i].main = 0;
        scene.ai.npcs[i].sub = 1; // SUBSTATE-SLEEPING-FOREVER
        assert!(cone_suppressed(&scene, &scene.ai.npcs[i]));
        scene.ai.npcs[i].main = m;
        scene.ai.npcs[i].sub = s;
        assert!(!cone_suppressed(&scene, &scene.ai.npcs[i]));
    }
}
