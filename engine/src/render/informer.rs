//! Eye above the head of a civilian on the sheriff's side (`ai::informer`): he reports heroes to the
//! soldiers. Yellow while he minds his own business, blinking red from the moment he has noticed
//! something until his report is done. The original shows nothing **[eng, user choice]**.

use super::Camera;
use crate::ai::{main_state, sub};
use crate::scene::Scene;
use anyhow::Result;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget};

const CALM: Color = Color::RGB(255, 205, 60);
const ALARMED: Color = Color::RGB(255, 60, 40);
const ALARMED_DIM: Color = Color::RGB(150, 25, 20);
const DARK: Color = Color::RGB(20, 12, 8);
const BLINK_TICKS: u64 = 6;
/// Centre above the head point, and half the size of the eye, in pixels at zoom 1.
const LIFT: f32 = 14.0;
const HALF_W: f32 = 10.0;
const HALF_H: f32 = 6.0;

/// Sprites to mark, with `true` for those who have noticed something or are reporting it. Nobody the
/// player does not see (absent, inside a house, grey silhouette), and nobody who cannot report.
pub fn informer_targets(scene: &Scene) -> Vec<(usize, bool)> {
    (0..scene.ai.npcs.len())
        .filter(|&i| scene.ai.is_informer(scene, i))
        .map(|i| &scene.ai.npcs[i])
        .filter(|n| {
            // Townspeople only: Friar Tuck (H02) has the sheriff's side in the data too.
            scene.sprites.get(n.sprite).is_some_and(|s| !s.hidden && s.label.starts_with("CV"))
                && !scene.is_blipped(n.sprite)
                && !scene.npc_disabled(n.sprite)
                && scene.net_of(n.sprite).is_none()
        })
        .map(|n| {
            let noticed = n.main == main_state::WONDERING
                && matches!(n.sub, sub::CIVILIAN_ENEMY_REACTIONTIME | sub::CIVILIAN_BODY_REACTIONTIME);
            let reporting = n.main == main_state::SEEKING
                && (sub::CIVILIAN_RUNNING_TO_SOLDIER..=sub::CIVILIAN_REPORT_END).contains(&n.sub);
            (n.sprite, noticed || reporting)
        })
        .collect()
}

pub fn draw_informer_marks<T: RenderTarget>(canvas: &mut Canvas<T>, scene: &Scene, cam: &Camera, tick: u64) -> Result<()> {
    let (vw, vh) = canvas.output_size()?;
    canvas.set_blend_mode(BlendMode::None);
    let k = cam.marker_scale();
    for (i, alarmed) in informer_targets(scene) {
        let Some(head) = scene.head_point(i, tick) else { continue };
        let c = cam.to_screen(head.0, head.1);
        let (x, y) = (c.x, c.y - LIFT * k);
        let (w, h) = (HALF_W * k, HALF_H * k);
        if x + w < 0.0 || y + h < 0.0 || x - w > vw as f32 || y - h > vh as f32 {
            continue;
        }
        let color = match alarmed {
            false => CALM,
            true if (tick / BLINK_TICKS).is_multiple_of(2) => ALARMED,
            true => ALARMED_DIM,
        };
        let rim = 1.5 * k;
        lens(canvas, x, y, w + rim, h + rim, DARK)?;
        lens(canvas, x, y, w, h, color)?;
        disc(canvas, x, y, h * 0.62, DARK)?;
    }
    Ok(())
}

/// Almond: the half height falls off with the square of the distance from the middle.
fn lens<T: RenderTarget>(canvas: &mut Canvas<T>, x: f32, y: f32, w: f32, h: f32, color: Color) -> Result<()> {
    columns(canvas, x, y, w, color, |t| h * (1.0 - t * t))
}

fn disc<T: RenderTarget>(canvas: &mut Canvas<T>, x: f32, y: f32, r: f32, color: Color) -> Result<()> {
    columns(canvas, x, y, r, color, |t| r * (1.0 - t * t).max(0.0).sqrt())
}

fn columns<T: RenderTarget>(canvas: &mut Canvas<T>, x: f32, y: f32, w: f32, color: Color, half: impl Fn(f32) -> f32) -> Result<()> {
    canvas.set_draw_color(color);
    let (from, to) = ((x - w).round() as i32, (x + w).round() as i32);
    for px in from..to {
        let h = half(((px as f32 + 0.5 - x) / w).clamp(-1.0, 1.0));
        canvas.fill_rect(FRect::new(px as f32, y - h, 1.0, 2.0 * h))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::Role;
    use crate::gamedata::test_game_data;
    use sdl3::pixels::PixelFormat;
    use sdl3::surface::Surface;

    #[test]
    fn only_civilians_who_report_get_the_eye() {
        let Some(gd) = test_game_data() else { return };
        let mut s = Scene::load(&gd, "Emb02_FoC_MK").unwrap();
        for a in &mut s.actors {
            a.sheriff_civilian = false;
        }
        assert!(informer_targets(&s).is_empty());
        let c = s.ai.npcs.iter().position(|n| n.role == Role::Civilian && !s.sprites[n.sprite].hidden).unwrap();
        let (cs, actor) = (s.ai.npcs[c].sprite, s.ai.npcs[c].actor);
        s.actors[actor].sheriff_civilian = true;
        s.set_blipped(cs, false);
        assert_eq!(informer_targets(&s), [(cs, false)]);

        let yellow = |s: &Scene, color: Color| {
            let cam = Camera::centered_on(s.feet_of(cs), (400, 300), 1.0);
            let mut canvas = Canvas::from_surface(Surface::new(400, 300, PixelFormat::RGBA32).unwrap()).unwrap();
            draw_informer_marks(&mut canvas, s, &cam, 0).unwrap();
            let shot = canvas.read_pixels(None).unwrap().convert_format(PixelFormat::RGBA32).unwrap();
            shot.with_lock(|px| px.chunks_exact(4).filter(|p| p[..3] == [color.r, color.g, color.b]).count())
        };
        assert!(yellow(&s, CALM) > 50);

        (s.ai.npcs[c].main, s.ai.npcs[c].sub) = (main_state::SEEKING, sub::CIVILIAN_RUNNING_TO_SOLDIER);
        assert_eq!(informer_targets(&s), [(cs, true)]);
        assert!(yellow(&s, ALARMED) > 50 && yellow(&s, CALM) == 0);

        s.actions.npcs.get_mut(&cs).unwrap().netted = Some(0);
        assert!(informer_targets(&s).is_empty(), "trapped civilians cannot report");
        s.actions.npcs.get_mut(&cs).unwrap().netted = None;
        assert_eq!(informer_targets(&s), [(cs, true)]);
        s.set_blipped(cs, true);
        assert!(informer_targets(&s).is_empty(), "a silhouette gives nothing away");
        s.set_blipped(cs, false);
        s.sprites[cs].hidden = true;
        assert!(informer_targets(&s).is_empty());
    }
}
