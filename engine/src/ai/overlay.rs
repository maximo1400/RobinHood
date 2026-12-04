//! F1 overlay of the AI: sight cones (coloured by main state), suspicion meter, substate name,
//! hearing ring and current route target.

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

/// Draw cones and states of every active NPC.
pub fn draw<T: RenderTarget>(canvas: &mut Canvas<T>, scene: &Scene, ai: &Ai, cam: &Camera) -> Result<()> {
    for (i, n) in ai.npcs.iter().enumerate() {
        let s = &scene.sprites[n.sprite];
        if s.hidden {
            continue;
        }
        let feet = s.motion.as_deref().map_or((s.pos.0 as f32, s.pos.1 as f32), |m| m.pos);
        if n.role != Role::Friendly
            && !matches!(n.sub, sub::SCRIPT_DRIVEN | sub::WASP_IN_ARMOUR | sub::UNDER_NET)
        {
            let v = ai.view(scene, i);
            let c = state_color(n.main, n.role);
            // Cone on the ground plane (drawn at the feet), y de-stretched back to screen.
            let steps = 16;
            let mut pts = vec![cam.to_screen(feet.0, feet.1)];
            for k in 0..=steps {
                let a = v.angle - v.half_angle + 2.0 * v.half_angle * k as f32 / steps as f32;
                pts.push(cam.to_screen(feet.0 + v.range * a.sin(), feet.1 - v.range * a.cos() / Y_STRETCH));
            }
            canvas.set_blend_mode(BlendMode::Blend);
            canvas.set_draw_color(c);
            for w in pts[1..].windows(2) {
                fill_triangle(canvas, pts[0], w[0], w[1])?;
            }
            canvas.set_blend_mode(BlendMode::None);
            canvas.set_draw_color(Color::RGB(c.r, c.g, c.b));
            let mut outline = pts.clone();
            outline.push(pts[0]);
            canvas.draw_lines(outline.as_slice())?;
        }
        // Route target.
        if let Some(g) = n.goal {
            canvas.set_draw_color(Color::RGB(0, 200, 255));
            canvas.draw_line(cam.to_screen(feet.0, feet.1), cam.to_screen(g.0, g.1))?;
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
        let label = format!("{} {}", n.main, sub::name(n.sub));
        canvas.set_draw_color(Color::RGB(255, 255, 255));
        canvas.draw_debug_text(&label, FPoint::new(head.x - 4.0 * label.len() as f32, head.y - 10.0))?;
    }
    Ok(())
}

/// Scanline fill of a triangle with the current draw colour.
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
