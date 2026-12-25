//! F1 overlay of the AI: sight cones (coloured by main state), suspicion meter, substate and route target.

mod cones;

use super::perception::Y_STRETCH;
use super::{Ai, METER_SHADOW, METER_VIEW, Npc, Role, main_state, sub};
use crate::accessibility::ColorPalette;
use crate::actions::NpcState;
use crate::render::Camera;
use crate::render::stroke;
use crate::scene::Scene;
use anyhow::Result;
pub(crate) use cones::ConeCache;
pub use cones::{Strip, cone_strips};
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FPoint, FRect, RenderTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConePattern {
    Plain,
    /// Colour-blind seeking cue: draw centre ray and mid-range arc over the fill.
    Seeking,
    /// Colour-blind attacking cue: centre ray, mid-range arc, and horizontal hatch lines.
    Attacking,
}

fn cone_pattern(main: u8, palette: ColorPalette) -> ConePattern {
    if !palette.is_colorblind() {
        return ConePattern::Plain;
    }
    match main {
        main_state::ATTACKING => ConePattern::Attacking,
        main_state::SEEKING => ConePattern::Seeking,
        _ => ConePattern::Plain,
    }
}

fn draw_strips<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    cam: &Camera,
    strips: &[Strip],
    color: Color,
    fill: bool,
    pattern: ConePattern,
) -> Result<()> {
    let mut faces = Vec::with_capacity(strips.len());
    let mut lines = Vec::with_capacity(4 * strips.len());
    let draw_guides = !fill || pattern != ConePattern::Plain;
    for strip in strips {
        let Strip { y, left, right, arc, center_line, .. } = *strip;
        let a = cam.to_screen(left, y - cones::STEP / 2.);
        let b = cam.to_screen(right, y + cones::STEP / 2.);
        if b.y <= a.y || b.x <= a.x {
            continue;
        }
        if fill {
            faces.push(FRect::new(a.x, a.y, b.x - a.x, b.y - a.y));
        }
        if draw_guides {
            let l = cam.to_screen(left.max(center_line.0), y).x;
            let r = cam.to_screen(right.min(center_line.1), y).x;
            if l < r {
                lines.push(FRect::new(l, a.y, r - l, b.y - a.y));
            }
            for x in arc {
                if x >= left && x < right {
                    lines.push(FRect::new(cam.to_screen(x, y).x, a.y, 1., b.y - a.y));
                }
            }
        }
        if pattern == ConePattern::Attacking && ((y / cones::STEP).round() as i32).rem_euclid(3) == 0 {
            lines.push(FRect::new(a.x, a.y, b.x - a.x, 1.));
        }
        for x in [a.x, b.x - 1.] {
            lines.push(FRect::new(x, a.y, 1., b.y - a.y));
        }
        // Only draw horizontal edges where the neighbouring row leaves a gap.
        for (other, edge) in [(y - cones::STEP, a.y), (y + cones::STEP, b.y - 1.)] {
            let mut l = a.x;
            let start = strips.partition_point(|s| s.y < other);
            for s in &strips[start..] {
                if s.y != other || s.left >= right {
                    break;
                }
                if s.right <= left || s.prism != strip.prism {
                    continue;
                }
                let x = cam.to_screen(s.left, other).x;
                if x > l {
                    lines.push(FRect::new(l, edge, x - l, 1.));
                }
                l = cam.to_screen(s.right, other).x;
            }
            if l < b.x {
                lines.push(FRect::new(l, edge, b.x - l, 1.));
            }
        }
    }
    if !faces.is_empty() {
        canvas.set_blend_mode(BlendMode::Blend);
        canvas.set_draw_color(color);
        canvas.fill_rects(&faces)?;
    }
    canvas.set_blend_mode(BlendMode::None);
    canvas.set_draw_color(Color::RGB(color.r, color.g, color.b));
    if !lines.is_empty() {
        canvas.fill_rects(&lines)?;
    }
    Ok(())
}

/// Draws the cones of every active NPC: filled (`alpha_fov`), or as outline, mid-range arc and centre ray.
/// `debug` (the F1 overlay) adds goal lines, meter bars and state names.
pub fn draw_with_alpha<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    scene: &Scene,
    ai: &Ai,
    cam: &Camera,
    alpha_fov: bool,
    debug: bool,
) -> Result<()> {
    draw_with_palette(canvas, scene, ai, cam, alpha_fov, debug, ColorPalette::Standard)
}

/// [`draw_with_alpha`] using the requested gameplay colour palette **[eng]**.
pub fn draw_with_palette<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    scene: &Scene,
    ai: &Ai,
    cam: &Camera,
    alpha_fov: bool,
    debug: bool,
    palette: ColorPalette,
) -> Result<()> {
    let (vw, vh) = canvas.output_size().map_or((4096.0, 4096.0), |(w, h)| (w as f32, h as f32));
    for (i, n) in ai.npcs.iter().enumerate() {
        let s = &scene.sprites[n.sprite];
        if s.hidden {
            continue;
        }
        let feet = s.motion.as_deref().map_or((s.pos.0 as f32, s.pos.1 as f32), |m| m.pos);
        if n.role != Role::Friendly
            && n.sub != sub::SCRIPT_DRIVEN
            && !n.helpless()
            && !cone_suppressed(scene, n)
        {
            let v = ai.view(scene, i);
            // A lower floor can project below the old feet-centred bounding box.
            let bound = v.bound(scene);
            let pad = bound * (1. + Y_STRETCH.recip().powi(2)).sqrt();
            let y = v.eye[1] - v.eye[2];
            let tl = cam.to_screen(v.eye[0] - bound, y - pad);
            let br = cam.to_screen(v.eye[0] + bound, y + pad);
            if br.x >= 0.0 && br.y >= 0.0 && tl.x <= vw && tl.y <= vh {
                let color = palette.cone_color(n.main, n.role);
                let pattern = cone_pattern(n.main, palette);
                ai.cone_cache.with_strips(scene, ai, i, v, |strips| {
                    draw_strips(canvas, cam, strips, color, alpha_fov, pattern)
                })?;
            }
        }
        if !debug {
            continue;
        }
        if let Some(g) = n.goal {
            canvas.set_draw_color(Color::RGB(0, 200, 255));
            stroke(canvas, &[cam.to_screen(feet.0, feet.1), cam.to_screen(g.0, g.1)])?;
        }
        let head = cam.to_screen(feet.0, feet.1 - 80.0);
        if n.role != Role::Friendly {
            canvas.set_draw_color(Color::RGB(0, 0, 0));
            canvas.fill_rect(FRect::new(head.x - 16.0, head.y - 1.0, 32.0, 5.0))?;
            let f = (n.meter / METER_VIEW).clamp(0.0, 1.0);
            canvas.set_draw_color(palette.suspicion_bar(n.meter >= METER_SHADOW));
            canvas.fill_rect(FRect::new(head.x - 15.0, head.y, 30.0 * f, 3.0))?;
        }
        let label = match scene.npc_state(n.sprite) {
            Some(NpcState::Dead) => "DEAD".to_string(),
            Some(NpcState::KnockedOut { .. }) => "KO".to_string(),
            _ if scene.actions.npcs.get(&n.sprite).is_some_and(|a| a.tied) => "TIED".to_string(),
            _ => format!("{} {}", n.main, sub::name(n.sub)),
        };
        canvas.set_draw_color(Color::RGB(255, 255, 255));
        canvas.draw_debug_text(&label, FPoint::new(head.x - 4.0 * label.len() as f32, head.y - 10.0))?;
    }
    Ok(())
}

/// No sight cone for an NPC that cannot see: disabled, or asleep (main state 0, substates 1..=4): view mode 0
/// (`0x487bc0..0x487bdc`, `0x410b25`) [bin].
fn cone_suppressed(scene: &Scene, n: &Npc) -> bool {
    scene.npc_disabled(n.sprite) || (n.main == 0 && (1..=4).contains(&n.sub))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use sdl3::pixels::PixelFormat;
    use sdl3::surface::Surface;

    /// H01 and the first guard in play.
    fn guard() -> Option<(Scene, usize)> {
        let scene = Scene::load(&test_game_data()?, "H01_Lin_VL").unwrap();
        let active = |n: &Npc| n.role == Role::Guard && !scene.sprites[n.sprite].hidden && n.sub != sub::SCRIPT_DRIVEN;
        let i = scene.ai.npcs.iter().position(active).expect("H01 has a guard");
        Some((scene, i))
    }

    #[test]
    fn alpha_fov_toggle_switches_between_filled_and_wireframe_cones() {
        let Some((scene, i)) = guard() else { return };
        let s = &scene.sprites[scene.ai.npcs[i].sprite];
        let cam = Camera::centered_on((s.pos.0 as f32, s.pos.1 as f32), (640, 480), 1.0);
        let painted = |alpha_fov: bool| -> usize {
            let mut canvas = Canvas::from_surface(Surface::new(640, 480, PixelFormat::RGBA32).unwrap()).unwrap();
            canvas.set_draw_color(Color::RGB(0, 0, 0));
            canvas.clear();
            draw_with_alpha(&mut canvas, &scene, &scene.ai, &cam, alpha_fov, true).unwrap();
            let shot = canvas.read_pixels(None).unwrap().convert_format(PixelFormat::RGBA32).unwrap();
            let (row, pitch) = (shot.width() as usize * 4, shot.pitch() as usize);
            shot.with_lock(|px| {
                let rows = px.chunks(pitch).flat_map(|r| r[..row].chunks_exact(4));
                rows.filter(|c| c[..3] != [0, 0, 0]).count()
            })
        };
        let (filled, wireframe) = (painted(true), painted(false));
        assert!(filled > wireframe * 2 && wireframe > 100, "filled {filled} px, wireframe {wireframe} px");
    }

    #[test]
    fn colorblind_cones_swap_green_to_blue_and_add_attack_pattern() {
        let Some((mut scene, i)) = guard() else { return };
        let s = &scene.sprites[scene.ai.npcs[i].sprite];
        let cam = Camera::centered_on((s.pos.0 as f32, s.pos.1 as f32), (640, 480), 1.0);
        let render = |scene: &Scene, palette: ColorPalette| {
            let mut canvas = Canvas::from_surface(Surface::new(640, 480, PixelFormat::RGBA32).unwrap()).unwrap();
            canvas.set_draw_color(Color::RGB(0, 0, 0));
            canvas.clear();
            draw_with_palette(&mut canvas, scene, &scene.ai, &cam, true, false, palette).unwrap();
            let shot = canvas.read_pixels(None).unwrap().convert_format(PixelFormat::RGBA32).unwrap();
            let (row, pitch) = (shot.width() as usize * 4, shot.pitch() as usize);
            shot.with_lock(|px| {
                px.chunks(pitch).flat_map(|r| r[..row].chunks_exact(4)).map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>()
            })
        };
        let std_calm = render(&scene, ColorPalette::Standard);
        let cb_calm = render(&scene, ColorPalette::ColorBlind);
        assert!(std_calm.iter().any(|c| c[1] > c[2] + 30), "standard calm cone has green pixels");
        assert!(cb_calm.iter().any(|c| c[2] > c[0] + 30), "colour-blind calm cone has blue pixels");
        assert_ne!(std_calm, cb_calm);

        scene.ai.npcs[i].main = main_state::ATTACKING;
        let cb_atk = render(&scene, ColorPalette::ColorBlind);
        let bright_border = |px: &[[u8; 3]]| px.iter().filter(|c| c[0] > 180 && c[1] > 70 && c[2] < 20).count();
        assert!(bright_border(&cb_atk) > 50, "attacking cone draws vermilion hatch/border lines");
    }

    #[test]
    fn no_cone_for_dead_knocked_out_tied_or_sleeping_npcs() {
        let Some((mut scene, i)) = guard() else { return };
        let sp = scene.ai.npcs[i].sprite;
        let awake = (scene.ai.npcs[i].main, scene.ai.npcs[i].sub);
        for (state, tied, (main, sub), suppressed) in [
            (NpcState::Active, false, awake, false),
            (NpcState::Dead, false, awake, true),
            (NpcState::KnockedOut { until: u64::MAX }, false, awake, true),
            (NpcState::Active, true, awake, true),
            (NpcState::Active, false, (0, 1), true),
        ] {
            let a = scene.actions.npcs.get_mut(&sp).unwrap();
            (a.state, a.tied) = (state, tied);
            (scene.ai.npcs[i].main, scene.ai.npcs[i].sub) = (main, sub);
            assert_eq!(cone_suppressed(&scene, &scene.ai.npcs[i]), suppressed, "{state:?} {tied} {main} {sub}");
        }
    }
}
