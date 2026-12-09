//! Sherwood workplaces made discoverable **[eng]** (round 44, open item from round 43).
//!
//! Game.exe marks the camp's workplaces only with hint scrolls (TEXT 0xf4319 [2]–[13]); a Merry
//! Man who stands inside a workplace zone when the team leaves works there (`0x580520`). The
//! engine outlines the zone under the mouse and names it: the workplace, its leader (whose
//! presence multiplies the output, `FUN_005806c0`), who is standing in it now and, for the item
//! workplaces, the reserve against its cap. The zones are the ones `sherwood.scb`
//! `InitializeProductionZones` registers (`#199 SetProductionZone`, `EngineHost::production`).

use crate::campaign::{ProductionKind, pc_display_name};
use crate::render::Camera;
use crate::scene::Scene;
use crate::script::runtime::ScriptRuntime;
use crate::script::world::{LocationKind, tag, unhandle};
use crate::text::{TextRenderer, TextSystem};
use crate::ui::production_report::workplace_name;
use anyhow::Result;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FPoint, FRect, RenderTarget};

/// The workplace zone containing map point `p`: its kind and outline (map pixels).
pub fn workplace_at(rt: &ScriptRuntime, p: (f32, f32)) -> Option<(ProductionKind, Vec<(f32, f32)>)> {
    if !rt.host.hq.in_hq {
        return None;
    }
    rt.host.production.iter().find_map(|(&sec, &(loc, _, _))| {
        let kind = ProductionKind::from_index(usize::try_from(sec).ok()?)?;
        if kind == ProductionKind::Trophies {
            return None;
        }
        let l = rt.host.world.locations.get(unhandle(loc, tag::LOCATION)?)?;
        let LocationKind::Sector { poly, .. } = &l.kind else { return None };
        l.contains(p).then(|| (kind, poly.iter().map(|&(x, y)| (f32::from(x), f32::from(y))).collect()))
    })
}

/// Hover text for workplace `kind`: name and leader, then who stands in it and the reserve.
pub fn workplace_lines(kind: ProductionKind, reserve: Option<(u16, u16)>, standing: &[String]) -> Vec<String> {
    let mut head = format!("Workplace: {}", workplace_name(kind));
    if let Some(p) = kind.leader_profile() {
        let mult = if kind.is_training() { "x2" } else { "x1.5" };
        head.push_str(&format!(" (leader {} {mult})", pc_display_name(p)));
    }
    let mut second = if standing.is_empty() {
        "Nobody here. Merry Men standing here when the team leaves work here.".to_string()
    } else {
        format!("Here: {}", standing.join(", "))
    };
    if let Some((stock, cap)) = reserve.filter(|&(_, cap)| kind.is_item() && cap > 0) {
        second.push_str(&format!("  -  reserve {stock}/{cap}"));
    }
    if kind == ProductionKind::Archery {
        second.push_str("  -  bow users only");
    }
    vec![head, second]
}

/// Outline the workplace under the mouse (`map` = mouse in map pixels, `mouse` = on screen) and
/// label it next to the pointer.
#[allow(clippy::too_many_arguments)]
pub fn draw_workplace_hover<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    cam: &Camera,
    scene: &Scene,
    rt: &ScriptRuntime,
    map: (f32, f32),
    mouse: (f32, f32),
) -> Result<()> {
    let Some((kind, poly)) = workplace_at(rt, map) else { return Ok(()) };
    let pts: Vec<FPoint> = poly.iter().chain(poly.first()).map(|&(x, y)| cam.to_screen(x, y)).collect();
    canvas.set_blend_mode(BlendMode::Blend);
    canvas.set_draw_color(Color::RGBA(255, 226, 140, 150));
    canvas.draw_lines(pts.as_slice())?;
    let shifted: Vec<FPoint> = pts.iter().map(|p| FPoint::new(p.x + 1.0, p.y + 1.0)).collect();
    canvas.set_draw_color(Color::RGBA(40, 25, 5, 110));
    canvas.draw_lines(shifted.as_slice())?;
    let l = rt.host.production.get(&(kind.index() as i32)).and_then(|&(loc, _, _)| rt.host.world.locations.get(unhandle(loc, tag::LOCATION)?));
    let mut standing: Vec<String> = scene
        .heroes()
        .into_iter()
        .filter(|&h| l.is_some_and(|l| l.contains(scene.feet_of(h))))
        .map(|h| crate::campaign::pc_index(&scene.sprites[h].label).map_or("?", pc_display_name).to_string())
        .collect();
    standing.sort();
    // The reserve as the camp script sees it (`HqLink::reserve`, kept by the `0x580430` recount);
    // cap = 5 per `#200` spawn point (`0x580cf4`) [bin].
    let reserve = rt.host.hq.reserve.get(kind.index()).map(|&stock| {
        let pts = rt.host.production.get(&(kind.index() as i32)).map_or(0, |p| p.2.len());
        (stock, (pts * 5).min(usize::from(u16::MAX)) as u16)
    });
    let lines = workplace_lines(kind, reserve, &compact(&standing));
    let Some(f) = sys.font("Tooltips").or_else(|| sys.font("PopupScroll")) else { return Ok(()) };
    let w = lines.iter().map(|s| f.measure_line(s)).max().unwrap_or(0) + 12;
    let lh = f.height as i32 + 2;
    let h = lines.len() as i32 * lh + 8;
    let view = canvas.output_size()?;
    let x = ((mouse.0 as i32) + 18).min(view.0 as i32 - w - 4).max(4);
    let y = ((mouse.1 as i32) + 22).min(view.1 as i32 - h - 4).max(4);
    canvas.set_draw_color(Color::RGBA(20, 14, 6, 200));
    canvas.fill_rect(FRect::new(x as f32, y as f32, w as f32, h as f32))?;
    canvas.set_draw_color(Color::RGBA(200, 160, 80, 200));
    canvas.draw_rect(FRect::new(x as f32, y as f32, w as f32, h as f32))?;
    for (i, s) in lines.iter().enumerate() {
        tr.draw_line(canvas, f, s, x + 6, y + 4 + i as i32 * lh)?;
    }
    Ok(())
}

/// "Merry Man, Merry Man, Robin Hood" → "Robin Hood, 2 Merry Men".
fn compact(names: &[String]) -> Vec<String> {
    let men = names.iter().filter(|n| n.as_str() == "Merry Man").count();
    let mut out: Vec<String> = names.iter().filter(|n| n.as_str() != "Merry Man").cloned().collect();
    match men {
        0 => {}
        1 => out.push("1 Merry Man".into()),
        n => out.push(format!("{n} Merry Men")),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workplace_lines_name_leader_and_crowd() {
        let l = workplace_lines(ProductionKind::Arrows, None, &compact(&["Merry Man".into(), "Robin Hood".into(), "Merry Man".into()]));
        assert_eq!(l[0], "Workplace: Arrows (leader Robin Hood x1.5)");
        assert_eq!(l[1], "Here: Robin Hood, 2 Merry Men");
        let l = workplace_lines(ProductionKind::Combat, None, &[]);
        assert!(l[0].contains("Little John x2") && l[1].starts_with("Nobody here"));
    }
}
