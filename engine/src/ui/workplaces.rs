//! Sherwood workplace overlay [eng]. The game gives only hint scrolls (TEXT 0xf4319 [2]–[13]).
//! #199 registers the zones. Occupants work on departure (0x580520), leaders boost output (FUN_005806c0).

use super::assets::RectI;
use super::paint::Ui;
use super::production_report::{with_merry_men, workplace_name};
use crate::campaign::{ProductionKind, pc_display_name, pc_index};
use crate::render::Camera;
use crate::scene::Scene;
use crate::script::runtime::ScriptRuntime;
use crate::script::world::{Location, LocationKind, tag, unhandle};
use anyhow::Result;
use sdl3::render::{FPoint, FRect, RenderTarget};

/// The workplace zone containing map point `p`: its kind, location and number of spawn points.
fn workplace_at(rt: &ScriptRuntime, p: (f32, f32)) -> Option<(ProductionKind, &Location, usize)> {
    if !rt.host.hq.in_hq {
        return None;
    }
    rt.host.production.iter().find_map(|(&sector, (loc, _, spawns))| {
        let kind = ProductionKind::from_index(usize::try_from(sector).ok()?).filter(|&k| k != ProductionKind::Trophies)?;
        let l = rt.host.world.locations.get(unhandle(*loc, tag::LOCATION)?)?;
        (matches!(l.kind, LocationKind::Sector { .. }) && l.contains(p)).then_some((kind, l, spawns.len()))
    })
}

/// The two lines of the label: workplace and leader, then who stands there (sorted names).
fn workplace_lines(kind: ProductionKind, reserve: Option<(u16, usize)>, standing: &[&str]) -> [String; 2] {
    let mut head = format!("Workplace: {}", workplace_name(kind));
    if let Some(p) = kind.leader_profile() {
        head += &format!(" (leader {} {})", pc_display_name(p), if kind.is_training() { "x2" } else { "x1.5" });
    }
    let heroes: Vec<String> = standing.iter().filter(|n| **n != "Merry Man").map(|n| n.to_string()).collect();
    let men = standing.len() - heroes.len();
    let mut second = if standing.is_empty() {
        "Nobody here. Merry Men standing here when the team leaves work here.".to_string()
    } else {
        format!("Here: {}", with_merry_men(heroes, men).join(", "))
    };
    if let Some((stock, cap)) = reserve.filter(|&(_, cap)| kind.is_item() && cap > 0) {
        second += &format!("  -  reserve {stock}/{cap}");
    }
    if kind == ProductionKind::Archery {
        second += "  -  bow users only";
    }
    [head, second]
}

/// Over everybody standing in a workplace, what he will make there (titbit type 16, `0x5c47bf`): `PIC 0x11c` + kind,
/// centred 24 px above his head. Not while the team is being picked (`+0x57`) [bin].
pub fn draw_work_icons<T: RenderTarget>(ui: &mut Ui<T>, cam: &Camera, scene: &Scene, rt: &ScriptRuntime, tick: u64) -> Result<()> {
    if !rt.host.hq.in_hq || rt.host.game_flag_57 {
        return Ok(());
    }
    let ms = cam.marker_scale();
    for h in scene.heroes().into_iter().filter(|&h| !scene.sprites[h].hidden) {
        let Some((kind, ..)) = workplace_at(rt, scene.feet_of(h)) else { continue };
        let id = WORK_ICONS + kind.index() as u32;
        let (Some(head), Some(img)) = (scene.head_point(h, tick), ui.sys.default_res.pic(id)) else { continue };
        let (w, h) = (f32::from(img.width) * ms, f32::from(img.height) * ms);
        let c = cam.to_screen(head.0, head.1);
        ui.image(id, 0, img, FRect::new(c.x - w * 0.5, c.y - 24.0 * ms - h * 0.5, w, h))?;
    }
    Ok(())
}

const WORK_ICONS: u32 = 0x11c;

/// Outline the workplace under map point `map` and describe it next to the pointer.
pub fn draw_workplace_hover<T: RenderTarget>(
    ui: &mut Ui<T>,
    cam: &Camera,
    scene: &Scene,
    rt: &ScriptRuntime,
    map: (f32, f32),
    mouse: (f32, f32),
) -> Result<()> {
    let Some((kind, place, spawns)) = workplace_at(rt, map) else { return Ok(()) };
    let LocationKind::Sector { poly, .. } = &place.kind else { return Ok(()) };
    let pts: Vec<FPoint> = poly.iter().chain(poly.first()).map(|&(x, y)| cam.to_screen(x.into(), y.into())).collect();
    ui.lines(&pts, (255, 226, 140, 150))?;
    let shifted: Vec<FPoint> = pts.iter().map(|p| FPoint::new(p.x + 1.0, p.y + 1.0)).collect();
    ui.lines(&shifted, (40, 25, 5, 110))?;

    let here = scene.heroes().into_iter().filter(|&h| place.contains(scene.feet_of(h)));
    let mut standing: Vec<&str> = here.map(|h| pc_index(&scene.sprites[h].label).map_or("?", pc_display_name)).collect();
    standing.sort_unstable();
    // The reserve as the camp script sees it (`HqLink::reserve`, kept by the `0x580430` recount);
    // cap = 5 per `#200` spawn point (`0x580cf4`) [bin].
    let reserve = rt.host.hq.reserve.get(kind.index()).map(|&stock| (stock, spawns * 5));
    let lines = workplace_lines(kind, reserve, &standing);
    let font = ui.sys.font("Tooltips");
    let line_h = font.height as i32 + 2;
    let (w, h) = (lines.iter().map(|s| font.measure_line(s)).max().unwrap_or(0) + 12, lines.len() as i32 * line_h + 8);
    let view = ui.view();
    let x = (mouse.0 as i32 + 18).min(view.0 - w - 4).max(4);
    let y = (mouse.1 as i32 + 22).min(view.1 - h - 4).max(4);
    ui.panel(RectI::new(x, y, w, h), (20, 14, 6, 200), (200, 160, 80, 200))?;
    for (s, i) in lines.iter().zip(0..) {
        ui.text(font, s, x + 6, y + 4 + i * line_h)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workplace_lines_name_leader_and_crowd() {
        let l = workplace_lines(ProductionKind::Arrows, None, &["Merry Man", "Robin Hood", "Merry Man"]);
        assert_eq!(l, ["Workplace: Arrows (leader Robin Hood x1.5)", "Here: Robin Hood, 2 Merry Men"]);
        let l = workplace_lines(ProductionKind::Combat, None, &[]);
        assert!(l[0].contains("Little John x2") && l[1].starts_with("Nobody here"));
    }
}
