//! Sherwood production report screen (`Game.exe` `0x57b160` `#239 Debrief` → `0x5a1c30`
//! `BuildProductionReport` → `0x53a000` → `0x539530` modal scroll dialog).
//!
//! Decoded from `Game.exe` **[bin]**:
//! - Background: `DEFAULT.RES PIC 0x93` (`496×463`, `PIC_PAUSE_SCROLL`), centered on screen.
//! - Fonts: `"Debrief"` (passed by `0x57b184`, with `"PopupScroll"` fallback `0x53964e`) and
//!   `"MissionTitle"` for the heading (`0x6b0a50`).
//! - Report text (`0x5a1c30`, `Level.res TEXT 0xf443b`):
//!   - Header: `[72]` `"We have produced:"`.
//!   - Item sectors `0..=8` (`0x5a1550`, `0x5a1370` jump table `0x5a152c`):
//!     - `[89]` Arrows (`0`), `[97]` Purses (`1`), `[94]` Stones (`2`), `[90]` Apples (`3`),
//!       `[95]` Ale (`4`), `[92]` Legs of Meat (`5`), `[93]` Medicinal Herbs (`6`),
//!       `[96]` Nets (`7`), `[91]` Wasps Nests (`8`), skipped when `produced == 0`.
//!     - Worker attribution: `" %s %i %s"` with `[86]` `"thanks to"`, `workers`, `[98]` `"Merry Man"`
//!       (`workers == 1`) or `[99]` `"Merry Men"` (`workers != 1`).
//!     - Leader attribution (`0x5a168b`): if `leader.is_some() && workers > 1`, append `[87]`
//!       `" under the leadership of %s"`.
//!     - Reserve-full suffix (`0x5a1749`): if `reserve_full`, append `" "` + `[71]`
//!       `"(the reserve is full)"`.
//!   - Training / healing sectors `9..=11` (`0x5a1f80`):
//!     - `[69]` Archery (`9`), `[68]` Combat (`10`), `[70]` Healing (`11`), with worker count
//!       excluding the leader (`0x5a1fd6..0x5a1fda`), plus `" "` + `[87]` `" under the leadership
//!       of %s"` when the sector leader is present.
//!   - Empty production (`0x5a1d0d`): `" "` + `[329]` `"Nothing"`.
//!   - Campaign running totals (`0x5a1900`): `[79]` total score, `[81]` total spared percentage,
//!     `[83]` total time spent on missions (`HH:MM`).

use crate::campaign::{ProductionKind, ProductionReport};
use crate::game::PanelButton;
use crate::text::{TextRenderer, TextSystem};
use crate::ui::assets::{
    BTTN_MENU, PIC_DIVIDER, PIC_PAUSE_SCROLL, RectI, UiTextures, WidgetState,
    draw_centered_in_rect, menu_text,
};
use crate::ui::stats::{
    TXT_TOTAL_DURATION, TXT_TOTAL_SCORE, TXT_TOTAL_SPARED_PCT, format_duration_hhmm,
    pc_profile_display_name,
};
use anyhow::{Result, anyhow};
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget};

// ---------------------------------------------------------------------------
// `Level.res TEXT 0xf443b` string indices (`0x5a1370`, `0x5a1550`, `0x5a1c30`, `0x5a1f80`) [bin]
// ---------------------------------------------------------------------------

pub const TXT_TRAINED_COMBAT: usize = 68;
pub const TXT_TRAINED_ARCHERY: usize = 69;
pub const TXT_TREATED: usize = 70;
pub const TXT_RESERVE_FULL: usize = 71;
pub const TXT_WE_HAVE_PRODUCED: usize = 72;
pub const TXT_THANKS_TO: usize = 86;
pub const TXT_UNDER_LEADERSHIP: usize = 87;
pub const TXT_ARROWS: usize = 89;
pub const TXT_APPLES: usize = 90;
pub const TXT_WASPS: usize = 91;
pub const TXT_MEAT: usize = 92;
pub const TXT_HERBS: usize = 93;
pub const TXT_STONES: usize = 94;
pub const TXT_ALE: usize = 95;
pub const TXT_NETS: usize = 96;
pub const TXT_PURSES: usize = 97;
pub const TXT_MERRY_MAN: usize = 98;
pub const TXT_MERRY_MEN: usize = 99;
pub const TXT_NOTHING: usize = 329;
pub const TXT_OK: usize = 332;

/// Button action of the production report modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionReportChoice {
    Close,
}

/// `Level.res TEXT 0xf443b` string index for item sector `kind` (`0x5a1370` jump table `0x5a152c`) **[bin]**.
pub fn item_text_index(kind: ProductionKind) -> Option<(usize, &'static str)> {
    Some(match kind {
        ProductionKind::Arrows => (TXT_ARROWS, "Arrows: %i"),
        ProductionKind::Purses => (TXT_PURSES, "Purses: %i"),
        ProductionKind::Stones => (TXT_STONES, "Stones: %i"),
        ProductionKind::Apples => (TXT_APPLES, "Apples: %i"),
        ProductionKind::Ale => (TXT_ALE, "Ale: %i"),
        ProductionKind::Meat => (TXT_MEAT, "Legs of Meat: %i"),
        ProductionKind::Herbs => (TXT_HERBS, "Medicinal Herbs: %i"),
        ProductionKind::Nets => (TXT_NETS, "Nets: %i"),
        ProductionKind::Wasps => (TXT_WASPS, "Wasps Nests: %i"),
        ProductionKind::Archery
        | ProductionKind::Combat
        | ProductionKind::Healing
        | ProductionKind::Trophies => return None,
    })
}

/// `Level.res TEXT 0xf443b` string index for training/healing sector `kind` (`0x5a1fb2..0x5a1fd0`) **[bin]**.
pub fn activity_text_index(kind: ProductionKind) -> Option<(usize, &'static str)> {
    Some(match kind {
        ProductionKind::Archery => (TXT_TRAINED_ARCHERY, "Merry Men trained in archery: %i"),
        ProductionKind::Combat => (TXT_TRAINED_COMBAT, "Merry Men trained in combat: %i"),
        ProductionKind::Healing => (TXT_TREATED, "Merry Men treated: %i"),
        _ => return None,
    })
}

fn fmt_int(template: &str, value: i64) -> String {
    if let Some(pos) = template.find("%i").or_else(|| template.find("%d")) {
        format!("{}{}{}", &template[..pos], value, &template[pos + 2..])
    } else {
        format!("{template} {value}")
    }
}

fn fmt_str(template: &str, value: &str) -> String {
    if let Some(pos) = template.find("%s") {
        format!("{}{}{}", &template[..pos], value, &template[pos + 2..])
    } else {
        format!("{template} {value}")
    }
}

fn tmpl<'a>(sys: &'a TextSystem, idx: usize, fallback: &'static str) -> &'a str {
    let s = menu_text(sys, idx);
    if s.is_empty() { fallback } else { s }
}

/// Format the localized Sherwood production report lines matching `Game.exe` `0x5a1c30` + `0x5a1900` **[bin]**.
pub fn format_report_lines(report: &ProductionReport, sys: &TextSystem) -> Vec<String> {
    let mut lines = Vec::new();
    let header = tmpl(sys, TXT_WE_HAVE_PRODUCED, "We have produced:");
    let thanks_to = tmpl(sys, TXT_THANKS_TO, "thanks to");
    let leadership = tmpl(sys, TXT_UNDER_LEADERSHIP, " under the leadership of %s");
    let reserve_full = tmpl(sys, TXT_RESERVE_FULL, "(the reserve is full)");
    let man_sg = tmpl(sys, TXT_MERRY_MAN, "Merry Man");
    let man_pl = tmpl(sys, TXT_MERRY_MEN, "Merry Men");

    if report.is_empty() {
        let nothing = tmpl(sys, TXT_NOTHING, "Nothing");
        lines.push(format!("{header} {nothing}"));
    } else {
        lines.push(header.to_string());
        for entry in &report.items {
            let Some((idx, fb)) = item_text_index(entry.kind) else { continue };
            let mut line = fmt_int(tmpl(sys, idx, fb), i64::from(entry.produced));
            if entry.workers >= 1 {
                let noun = if entry.workers == 1 { man_sg } else { man_pl };
                line.push_str(&format!(" {thanks_to} {} {noun}", entry.workers));
            }
            if let Some(leader) = entry.leader
                && entry.workers > 1
            {
                let name = pc_profile_display_name(sys, leader);
                line.push_str(&fmt_str(leadership, &name));
            }
            if entry.reserve_full {
                line.push(' ');
                line.push_str(reserve_full);
            }
            line.push('.');
            lines.push(line);
        }
        for act in &report.activities {
            let Some((idx, fb)) = activity_text_index(act.kind) else { continue };
            let mut line = fmt_int(tmpl(sys, idx, fb), act.men as i64);
            if let Some(leader) = act.leader {
                let name = pc_profile_display_name(sys, leader);
                let suffix = fmt_str(leadership, &name);
                if !suffix.starts_with(' ') {
                    line.push(' ');
                }
                line.push_str(&suffix);
            }
            line.push('.');
            lines.push(line);
        }
    }

    if let Some(line) = auto_jobs_line(report, |p| pc_profile_display_name(sys, p)) {
        lines.push(line);
    }

    lines.push(String::new());
    lines.push(fmt_int(
        tmpl(sys, TXT_TOTAL_SCORE, "Your total score is %i."),
        i64::from(report.total_score),
    ));
    lines.push(fmt_int(
        tmpl(sys, TXT_TOTAL_SPARED_PCT, "Total percentage of spared lives : %i."),
        i64::from(report.spared_pct),
    ));
    let dur = format_duration_hhmm(report.total_duration_secs);
    lines.push(fmt_str(
        tmpl(sys, TXT_TOTAL_DURATION, "Total time spent on missions: %s."),
        &dur,
    ));
    lines
}

/// Short name of a workplace for the camp-job line and the Sherwood hover label **[eng]**.
pub fn workplace_name(kind: ProductionKind) -> &'static str {
    match kind {
        ProductionKind::Arrows => "Arrows",
        ProductionKind::Purses => "Purses",
        ProductionKind::Stones => "Stones",
        ProductionKind::Apples => "Apples",
        ProductionKind::Ale => "Ale",
        ProductionKind::Meat => "Legs of meat",
        ProductionKind::Herbs => "Medicinal herbs",
        ProductionKind::Nets => "Nets",
        ProductionKind::Wasps => "Wasps' nests",
        ProductionKind::Archery => "Archery training",
        ProductionKind::Combat => "Combat training",
        ProductionKind::Healing => "Infirmary",
        ProductionKind::Trophies => "Royal treasures",
    }
}

/// The automatic camp jobs of the last departure as one report line **[eng]**: "Jobs given out
/// when the team left: Infirmary: Robin Hood; Arrows: 2 Merry Men." (`None` when there were none).
pub fn auto_jobs_line(report: &ProductionReport, name: impl Fn(u32) -> String) -> Option<String> {
    if report.auto_jobs.is_empty() {
        return None;
    }
    let groups: Vec<String> = report
        .auto_jobs
        .iter()
        .map(|(k, who)| {
            let men = who.iter().filter(|&&p| p >= crate::campaign::FIRST_MERRY_MAN).count();
            let mut names: Vec<String> = who.iter().filter(|&&p| p < crate::campaign::FIRST_MERRY_MAN).map(|&p| name(p)).collect();
            match men {
                0 => {}
                1 => names.push("1 Merry Man".to_string()),
                n => names.push(format!("{n} Merry Men")),
            }
            format!("{}: {}", workplace_name(*k), names.join(", "))
        })
        .collect();
    Some(format!("Jobs given out when the team left: {}.", groups.join("; ")))
}

fn scroll_rect(sys: &TextSystem, view: (u32, u32)) -> RectI {
    let (w, h) = sys
        .pic(PIC_PAUSE_SCROLL)
        .map_or((496, 463), |p| (p.width as i32, p.height as i32));
    RectI::new((view.0 as i32 - w) / 2, (view.1 as i32 - h) / 2, w, h)
}

/// Draw the Sherwood production report modal on `PIC 0x93` (`496×463`, `0x539530` / `0x5a1c30`) **[bin]**.
#[allow(clippy::too_many_arguments)]
pub fn draw_production_report<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    report: &ProductionReport,
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<ProductionReportChoice>>> {
    let view = canvas.output_size().map_err(|e| anyhow!("{e}"))?;
    let panel = scroll_rect(sys, view);

    canvas.set_blend_mode(BlendMode::Blend);
    canvas.set_draw_color(Color::RGBA(0, 0, 0, 145));
    canvas
        .fill_rect(FRect::new(0.0, 0.0, view.0 as f32, view.1 as f32))
        .map_err(|e| anyhow!("{e}"))?;

    let drawn = tex
        .draw_pic(canvas, sys, PIC_PAUSE_SCROLL, panel.x, panel.y)?
        .is_some();
    if !drawn {
        canvas.set_draw_color(Color::RGBA(196, 168, 112, 240));
        canvas.fill_rect(panel.to_frect()).map_err(|e| anyhow!("{e}"))?;
        canvas.set_draw_color(Color::RGB(70, 45, 20));
        canvas.draw_rect(panel.to_frect()).map_err(|e| anyhow!("{e}"))?;
    }

    let title_font = sys
        .font("MissionTitle")
        .or_else(|| sys.font("MenuButtonEnabled"))
        .or_else(|| sys.font("Debrief"))
        .or_else(|| sys.font("PopupScroll"));
    let body_font = sys
        .font("Debrief")
        .or_else(|| sys.font("PopupScroll"))
        .or_else(|| sys.font("ActiveShortBriefing"));

    let mut y = panel.y + 30;
    let heading = "Sherwood";
    if let Some(f) = title_font {
        let tw = f.measure_line(heading);
        tr.draw_line(canvas, f, heading, panel.x + (panel.w - tw) / 2, y)?;
        y += f.height as i32 + 4;
    }
    if let Some(div) = sys.pic(PIC_DIVIDER) {
        let dx = panel.x + (panel.w - div.width as i32) / 2;
        tex.draw_pic(canvas, sys, PIC_DIVIDER, dx, y)?;
        y += div.height as i32 + 6;
    } else {
        y += 4;
    }

    let body_x = panel.x + 44;
    let body_w = (panel.w - 88).max(80) as u32;
    let body_bottom = panel.y + panel.h - 82;

    if let Some(f) = body_font {
        let lines = format_report_lines(report, sys);
        let blank_h = if lines.len() > 11 { 5 } else { 8 };
        let line_gap = if lines.len() > 11 { 1 } else { 2 };
        for line in &lines {
            if y >= body_bottom {
                break;
            }
            if line.is_empty() {
                y += blank_h;
                continue;
            }
            let drawn_h = tr.draw_wrapped(
                canvas,
                f,
                line,
                (body_x, y, body_w, (body_bottom - y).max(0) as u32),
                line_gap,
            )?;
            y += drawn_h.max(f.height as i32) + line_gap;
        }
    }

    // Single OK button centered at the bottom of the scroll (`BTTN 0xbe`, `y = panel.y + 389`).
    let btn_font = sys
        .font("MenuButtonEnabled")
        .or_else(|| sys.font("Debrief"))
        .or_else(|| sys.font("PopupScroll"));
    let ok_label = {
        let s = menu_text(sys, TXT_OK).trim();
        if s.is_empty() { "OK" } else { s }
    };
    let bw = btn_font
        .map_or(120, |f| (f.measure_line(ok_label) + 40).max(120))
        .min(panel.w - 60);
    let bh = 36i32;
    let rect = RectI::new(panel.x + (panel.w - bw) / 2, panel.y + panel.h - bh - 38, bw, bh);
    let hovered = rect.contains(mouse.0, mouse.1);
    let state = if hovered { WidgetState::Hover } else { WidgetState::Normal };
    if !tex.draw_bttn_in_rect(canvas, sys, BTTN_MENU, state, rect)? {
        canvas.set_draw_color(if hovered {
            Color::RGBA(120, 80, 30, 230)
        } else {
            Color::RGBA(80, 52, 22, 220)
        });
        canvas.fill_rect(rect.to_frect()).map_err(|e| anyhow!("{e}"))?;
        canvas.set_draw_color(Color::RGB(230, 200, 120));
        canvas.draw_rect(rect.to_frect()).map_err(|e| anyhow!("{e}"))?;
    }
    if let Some(f) = btn_font {
        let f_draw = if hovered { sys.font("MenuButtonOver").unwrap_or(f) } else { f };
        draw_centered_in_rect(canvas, tr, f_draw, ok_label, rect)?;
    }

    Ok(vec![PanelButton { rect: rect.to_frect(), action: ProductionReportChoice::Close }])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::{ProductionActivityEntry, ProductionItemEntry};
    use crate::gamedata::test_game_data;
    use sdl3::pixels::PixelFormat;
    use sdl3::surface::Surface;

    #[test]
    fn report_formatting_matches_binary_templates() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();

        // Empty production -> "We have produced: Nothing" + campaign totals.
        let empty = ProductionReport {
            items: Vec::new(),
            activities: Vec::new(),
            total_score: 2500,
            spared_pct: 92,
            total_duration_secs: 3720,
            auto_jobs: Vec::new(),
        };
        let lines = format_report_lines(&empty, &sys);
        assert!(lines[0].contains("We have produced:") && lines[0].contains("Nothing"), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("2500")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("92")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("01:02")), "{lines:?}");

        // Populated report: singular/plural workers, leadership, reserve full, training & healing.
        let full = ProductionReport {
            items: vec![
                ProductionItemEntry {
                    kind: ProductionKind::Arrows,
                    produced: 13,
                    stock: 50,
                    workers: 3,
                    leader: Some(0),
                    reserve_full: true,
                },
                ProductionItemEntry {
                    kind: ProductionKind::Herbs,
                    produced: 3,
                    stock: 3,
                    workers: 1,
                    leader: Some(6),
                    reserve_full: false,
                },
            ],
            activities: vec![
                ProductionActivityEntry { kind: ProductionKind::Archery, men: 2, leader: Some(0), amount: 2040 },
                ProductionActivityEntry { kind: ProductionKind::Combat, men: 1, leader: None, amount: 2040 },
                ProductionActivityEntry { kind: ProductionKind::Healing, men: 1, leader: Some(3), amount: 180 },
            ],
            total_score: 4800,
            spared_pct: 88,
            total_duration_secs: 5400,
            auto_jobs: Vec::new(),
        };
        let lines = format_report_lines(&full, &sys);
        assert_eq!(lines[0], "We have produced:");
        assert!(
            lines[1].contains("Arrows: 13")
                && lines[1].contains("3 Merry Men")
                && lines[1].contains("Robin Hood")
                && lines[1].contains("(the reserve is full)"),
            "{}",
            lines[1]
        );
        // Single worker with leader: binary `0x5a1693` skips "under the leadership of" when workers <= 1.
        assert!(
            lines[2].contains("Medicinal Herbs: 3")
                && lines[2].contains("1 Merry Man")
                && !lines[2].contains("leadership"),
            "{}",
            lines[2]
        );
        assert!(lines[3].contains("trained in archery: 2") && lines[3].contains("Robin Hood"), "{}", lines[3]);
        assert!(lines[4].contains("trained in combat: 1") && !lines[4].contains("leadership"), "{}", lines[4]);
        assert!(lines[5].contains("treated: 1") && lines[5].contains("Friar Tuck"), "{}", lines[5]);
        assert!(lines.iter().any(|l| l.contains("01:30")), "{lines:?}");
    }

    #[test]
    fn headless_production_report_renders_without_error() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let report = ProductionReport {
            items: vec![ProductionItemEntry {
                kind: ProductionKind::Arrows,
                produced: 9,
                stock: 20,
                workers: 2,
                leader: Some(0),
                reserve_full: false,
            }],
            activities: vec![ProductionActivityEntry {
                kind: ProductionKind::Combat,
                men: 2,
                leader: Some(2),
                amount: 4080,
            }],
            total_score: 3000,
            spared_pct: 95,
            total_duration_secs: 1800,
            auto_jobs: Vec::new(),
        };
        let surf = Surface::new(1024, 768, PixelFormat::ABGR8888).unwrap();
        let mut canvas = Canvas::from_surface(surf).unwrap();
        let tc = canvas.texture_creator();
        let mut tex = UiTextures::new(&tc);
        let mut tr = TextRenderer::new(&tc);
        let buttons = draw_production_report(&mut canvas, &mut tex, &mut tr, &sys, &report, (512.0, 560.0)).unwrap();
        assert_eq!(buttons.len(), 1);
        assert_eq!(buttons[0].action, ProductionReportChoice::Close);
    }
}
