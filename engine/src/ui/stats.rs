//! End-of-mission debrief & statistics screen (`RHMissionStat.cpp`, `0x54cf60..0x54e45b`,
//! `0x528e00..0x52a340`).
//!
//! Decoded from `Game.exe` **[bin]**:
//! - `RHMissionStat` (`engine + 0x4a5c`, vtable `0x679bc4` → `vfunc[0] = 0x54e090` `BuildSummary`):
//!   - `+0x04 money_raised`: gold collected during the mission (`AddCampaignValue(1, delta)`).
//!   - `+0x08 money_in_coffers`: initial sum of `ZORG` money bonuses (`BonusEffect::AddMoney`).
//!   - `+0x0c money_on_characters`: initial sum of `wealth` on `Civilian` + `Soldier` actors.
//!   - `+0x10 lives_spared`: hostile enemy soldiers still alive (`health > 0`) at mission end.
//!   - `+0x14 total_enemies`: hostile enemy soldiers loaded in the mission.
//!   - `+0x18 new_men_recruited`: victory recruits computed by `FUN_004e3260` (0 on defeat).
//!   - `+0x1c merry_men_lost`: player characters killed in combat (`0x493cc6`).
//!   - `+0x20 allied_soldiers_lost`: allied soldiers killed in combat (`0x4a2577`).
//!   - `+0x24 mission_score`: accumulated via `AddCampaignValue(2, delta)` (`0x450b60`):
//!     - `+50` per hostile enemy soldier killed (`0x4a5a3d`);
//!     - `+70` per living hostile enemy soldier KO'd or tied at mission victory (`0x4e3315`);
//!     - `+1000` on winning a non-ambush mission (`mission_type != 3`, `0x4e33be`);
//!     - `+(amount * 10) / 100` per money coffer bonus picked up (`0x497a68`);
//!     - `+1000` per royal treasure / relic bonus picked up (`0x497ae6`);
//!     - `+100` per hero experience level-up (`0x49fcbb`).
//!   - `+0x28 joined_names`: named PCs added by `#232 AddPCToGang` (`0x57b066`), removed if killed.
//! - Duration is stored in seconds (`0x50e824`) and formatted as `HH:MM` (`%02i:%02i`, `0x5e2bf0`).
//! - End-of-mission UI (`0x529ab0`) runs two sequential modal screens on `DEFAULT.RES PIC 0x93`
//!   (`496×463`, `PIC_PAUSE_SCROLL`):
//!   1. Debrief scroll (`0x529e60`): `.red` victory/defeat text.
//!   2. Statistics scroll (`0x52a090` → `0x528e00`): `BuildSummary` lines from `Level.res TEXT 0xf443b`
//!      `[73..=85]`, using `"MissionTitle"` (`Title.bfn`) and `"Debrief"` (`Debrief.bfn`).

use crate::game::{OutcomeChoice, PanelButton};
use crate::script::host::Outcome;
use crate::text::{TextRenderer, TextSystem};
use crate::ui::assets::{
    BTTN_MENU, PIC_DIVIDER, PIC_PAUSE_SCROLL, RectI, UiTextures, WidgetState,
    draw_centered_in_rect, menu_text,
};
use anyhow::{Result, anyhow};
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget};

// ---------------------------------------------------------------------------
// Exact score constants (`AddCampaignValue(2, delta)` at `0x450b60`) [bin]
// ---------------------------------------------------------------------------

/// Score awarded per hostile enemy soldier killed (`0x4a5a3d`: `0x32`) **[bin]**.
pub const SCORE_ENEMY_KILLED: i32 = 50;
/// Score awarded per living hostile enemy soldier KO'd or tied at victory (`0x4e3315`: `0x46`) **[bin]**.
pub const SCORE_ENEMY_NEUTRALIZED: i32 = 70;
/// Score awarded on winning a non-ambush mission (`0x4e33be`: `0x3e8`, `mission_type != 3`) **[bin]**.
pub const SCORE_MISSION_WIN_BONUS: i32 = 1000;
/// Score awarded per royal treasure / relic collected (`0x497ae6`: `0x3e8`) **[bin]**.
pub const SCORE_RELIC_BONUS: i32 = 1000;
/// Score awarded per hero experience level-up (`0x49fcbb`: `0x64`) **[bin]**.
pub const SCORE_LEVEL_UP_BONUS: i32 = 100;

/// Score awarded for collecting a money coffer of `amount` gold (`0x497a68..0x497a83`) **[bin]**.
#[inline]
pub const fn coffer_score(amount: i32) -> i32 {
    (amount * 10) / 100
}

// ---------------------------------------------------------------------------
// `Level.res TEXT 0xf443b` string indices (`0x54e090`, `0x52a300`, `0x55d370`) [bin]
// ---------------------------------------------------------------------------

pub const TXT_MISSION_WON: usize = 24;
pub const TXT_MISSION_LOST: usize = 25;
pub const TXT_MONEY_RAISED: usize = 73;
pub const TXT_LIVES_SPARED: usize = 74;
pub const TXT_NEW_MEN: usize = 75;
pub const TXT_JOINED_BAND: usize = 76;
pub const TXT_MERRY_MEN_LOST: usize = 77;
pub const TXT_MISSION_SCORE: usize = 78;
pub const TXT_TOTAL_SCORE: usize = 79;
pub const TXT_MISSION_DURATION: usize = 80;
pub const TXT_TOTAL_SPARED_PCT: usize = 81;
pub const TXT_TOTAL_DURATION: usize = 83;
pub const TXT_ALLIED_LOST: usize = 84;
pub const TXT_MONEY_IN_LEVEL: usize = 85;
pub const TXT_MERRY_MAN: usize = 98;
pub const TXT_CONTINUE: usize = 9;

/// `PC_PROFILES` (`0..=6`) display name index in `Level.res TEXT 0xf443b` **[data]**.
pub fn pc_profile_display_name(sys: &TextSystem, profile: u32) -> String {
    let idx = match profile {
        0 => 144, // Robin Hood
        1 => 145, // Robin Town
        2 => 147, // Little John
        3 => 148, // Friar Tuck
        4 => 150, // Stuteley
        5 => 146, // Will Scarlet
        6 => 149, // Maid Marian
        _ => TXT_MERRY_MAN,
    };
    let s = menu_text(sys, idx).trim();
    if !s.is_empty() {
        return s.to_string();
    }
    match profile {
        0 => "Robin Hood",
        1 => "Robin Town",
        2 => "Little John",
        3 => "Friar Tuck",
        4 => "Stuteley",
        5 => "Will Scarlet",
        6 => "Maid Marian",
        _ => "Merry Man",
    }
    .to_string()
}

/// Format duration in seconds as `HH:MM` (`%02i:%02i`, `Game.exe` `0x5e2bf0`) **[bin]**.
pub fn format_duration_hhmm(secs: u32) -> String {
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    format!("{hours:02}:{mins:02}")
}

/// Replace `%i` / `%d` placeholders in a `Level.res` template string left-to-right.
fn format_printf_ints(template: &str, args: &[i64]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut arg_i = 0usize;
    while let Some(pos) = rest.find('%') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(ch) = after.chars().next() {
            if (ch == 'i' || ch == 'd') && arg_i < args.len() {
                out.push_str(&args[arg_i].to_string());
                arg_i += 1;
                rest = &after[ch.len_utf8()..];
                continue;
            }
            if ch == '%' {
                out.push('%');
                rest = &after[1..];
                continue;
            }
        }
        out.push('%');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Replace the first `%s` placeholder in a `Level.res` template string.
fn format_printf_str(template: &str, value: &str) -> String {
    if let Some(pos) = template.find("%s") {
        let mut out = String::with_capacity(template.len() + value.len());
        out.push_str(&template[..pos]);
        out.push_str(value);
        out.push_str(&template[pos + 2..]);
        out
    } else {
        format!("{template} {value}")
    }
}

/// End-of-mission statistics snapshot mirroring `RHMissionStat` (`0x54cf60..0x54e45b`) **[bin]**.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionStats {
    pub outcome: Outcome,
    /// Gold collected during the mission (`RHMissionStat +0x04`).
    pub money_raised: i32,
    /// Initial gold in `ZORG` money coffers (`RHMissionStat +0x08`).
    pub money_in_coffers: u32,
    /// Initial gold carried by civilians and soldiers (`RHMissionStat +0x0c`).
    pub money_on_characters: u32,
    /// Hostile enemy soldiers alive at mission end (`RHMissionStat +0x10`).
    pub lives_spared: u32,
    /// Total hostile enemy soldiers in the mission (`RHMissionStat +0x14`).
    pub total_enemies: u32,
    /// Hostile enemy soldiers killed in the mission (for score breakdown & campaign totals).
    pub enemies_killed: u32,
    /// Living hostile enemy soldiers knocked out or tied at mission end (`+70` score on victory).
    pub enemies_neutralized: u32,
    /// Generic recruits earned on victory (`RHMissionStat +0x18`, 0 on defeat).
    pub new_men_recruited: u32,
    /// Player characters killed during the mission (`RHMissionStat +0x1c`).
    pub merry_men_lost: u32,
    /// Allied soldiers killed during the mission (`RHMissionStat +0x20`).
    pub allied_soldiers_lost: u32,
    /// Final score for this mission (`RHMissionStat +0x24`).
    pub mission_score: i32,
    /// Elapsed mission duration in whole seconds (campaign value 6, `0x50e824`).
    pub duration_secs: u32,
    /// Named PC profiles recruited via `#232 AddPCToGang` who survived (`RHMissionStat +0x28`).
    pub joined_profiles: Vec<u32>,
    /// Running campaign total score (`TEXT[79]`), when played in campaign mode.
    pub campaign_total_score: Option<i32>,
    /// Running campaign percentage of spared lives (`TEXT[81]`), when played in campaign mode.
    pub campaign_spared_pct: Option<u32>,
    /// Running campaign total mission time in seconds (`TEXT[83]`), when played in campaign mode.
    pub campaign_total_duration_secs: Option<u32>,
}

impl Default for MissionStats {
    fn default() -> Self {
        Self {
            outcome: Outcome::Victory,
            money_raised: 0,
            money_in_coffers: 0,
            money_on_characters: 0,
            lives_spared: 0,
            total_enemies: 0,
            enemies_killed: 0,
            enemies_neutralized: 0,
            new_men_recruited: 0,
            merry_men_lost: 0,
            allied_soldiers_lost: 0,
            mission_score: 0,
            duration_secs: 0,
            joined_profiles: Vec::new(),
            campaign_total_score: None,
            campaign_spared_pct: None,
            campaign_total_duration_secs: None,
        }
    }
}

impl MissionStats {
    /// Total gold available in the level (`money_in_coffers + money_on_characters`).
    pub fn total_money_in_level(&self) -> u32 {
        self.money_in_coffers.saturating_add(self.money_on_characters)
    }

    /// Build the localized summary lines matching `RHMissionStat::BuildSummary` (`0x54e090`) **[bin]**,
    /// followed by campaign running totals (`0x55d370`, `TEXT[79]/[81]/[83]`) when present.
    pub fn format_summary_lines(&self, sys: &TextSystem) -> Vec<String> {
        let mut lines = Vec::new();
        let tmpl = |idx: usize, fallback: &'static str| -> &str {
            let s = menu_text(sys, idx);
            if s.is_empty() { fallback } else { s }
        };

        // 1. Money raised (only if non-zero, `0x54e0a0`).
        if self.money_raised != 0 {
            lines.push(format_printf_ints(
                tmpl(TXT_MONEY_RAISED, "You have raised: £%i."),
                &[i64::from(self.money_raised)],
            ));
        }

        // 2. Money in this level (only if coffers + characters > 0, `0x54e0d8`).
        let total_money = self.total_money_in_level();
        if total_money > 0 {
            let formatted = format_printf_ints(
                tmpl(
                    TXT_MONEY_IN_LEVEL,
                    "Money in this level: £%i\n(£%i in the coffers, £%i on characters).",
                ),
                &[
                    i64::from(total_money),
                    i64::from(self.money_in_coffers),
                    i64::from(self.money_on_characters),
                ],
            );
            for part in formatted.split('\n') {
                lines.push(part.to_string());
            }
        }

        if !lines.is_empty() {
            lines.push(String::new());
        }

        // 3. Lives spared (`0x54e120`).
        lines.push(format_printf_ints(
            tmpl(TXT_LIVES_SPARED, "Lives spared: %i (%i)."),
            &[i64::from(self.lives_spared), i64::from(self.total_enemies)],
        ));

        // 4. New men (`new_men_recruited + joined_profiles.len()`, `0x54e148`).
        let new_men_total = self.new_men_recruited.saturating_add(self.joined_profiles.len() as u32);
        lines.push(format_printf_ints(
            tmpl(TXT_NEW_MEN, "New Men: %i."),
            &[i64::from(new_men_total)],
        ));

        // 5. Named characters who joined the band (`0x54e172`).
        let joined_suffix = tmpl(TXT_JOINED_BAND, "has joined the band!");
        for &prof in &self.joined_profiles {
            let name = pc_profile_display_name(sys, prof);
            lines.push(format!("{name} {joined_suffix}"));
        }

        // 6. Merry Men lost in combat (`0x54e1ac`).
        lines.push(format_printf_ints(
            tmpl(TXT_MERRY_MEN_LOST, "Merry Men lost in combat: %i."),
            &[i64::from(self.merry_men_lost)],
        ));

        // 7. Allied soldiers lost in combat (only if > 0, `0x54e1ce`).
        if self.allied_soldiers_lost > 0 {
            lines.push(format_printf_ints(
                tmpl(TXT_ALLIED_LOST, "Allied soldiers lost in combat: %i."),
                &[i64::from(self.allied_soldiers_lost)],
            ));
        }

        lines.push(String::new());

        // 8. Mission score (`0x54e1f9`).
        lines.push(format_printf_ints(
            tmpl(TXT_MISSION_SCORE, "Score for this mission: %i."),
            &[i64::from(self.mission_score)],
        ));

        // 9. Mission duration (`0x54e21a` -> `HH:MM`).
        let dur = format_duration_hhmm(self.duration_secs);
        lines.push(format_printf_str(
            tmpl(TXT_MISSION_DURATION, "Duration of the mission: %s."),
            &dur,
        ));

        // 10. Campaign running totals (`0x55d370`: TEXT[79], TEXT[81], TEXT[83]).
        if self.campaign_total_score.is_some()
            || self.campaign_spared_pct.is_some()
            || self.campaign_total_duration_secs.is_some()
        {
            lines.push(String::new());
            if let Some(total_score) = self.campaign_total_score {
                lines.push(format_printf_ints(
                    tmpl(TXT_TOTAL_SCORE, "Your total score is %i."),
                    &[i64::from(total_score)],
                ));
            }
            if let Some(pct) = self.campaign_spared_pct {
                lines.push(format_printf_ints(
                    tmpl(TXT_TOTAL_SPARED_PCT, "Total percentage of spared lives : %i."),
                    &[i64::from(pct)],
                ));
            }
            if let Some(total_secs) = self.campaign_total_duration_secs {
                let tdur = format_duration_hhmm(total_secs);
                lines.push(format_printf_str(
                    tmpl(TXT_TOTAL_DURATION, "Total time spent on missions: %s."),
                    &tdur,
                ));
            }
        }

        lines
    }
}

/// Outcome title string from `Level.res TEXT 0xf443b[24]` / `[25]` (`0x52a300`) **[bin]**.
pub fn outcome_title(sys: &TextSystem, outcome: Outcome) -> String {
    let (idx, fallback) = match outcome {
        Outcome::Victory => (TXT_MISSION_WON, "Mission won"),
        Outcome::Defeat => (TXT_MISSION_LOST, "Mission lost"),
    };
    let s = menu_text(sys, idx).trim();
    if s.is_empty() {
        fallback.to_string()
    } else {
        s.to_string()
    }
}

/// Compute the centered `PIC 0x93` (`496×463`) modal scroll rectangle inside `view`.
fn scroll_rect(sys: &TextSystem, view: (u32, u32)) -> RectI {
    let (w, h) = sys
        .pic(PIC_PAUSE_SCROLL)
        .map_or((496, 463), |p| (p.width as i32, p.height as i32));
    let x = (view.0 as i32 - w) / 2;
    let y = (view.1 as i32 - h) / 2;
    RectI::new(x, y, w, h)
}

/// Draw the dimmed backdrop, centered `PIC 0x93` scroll, title, optional mission subtitle,
/// and `PIC 0x11b` divider. Returns the `y` coordinate where body text should begin.
#[allow(clippy::too_many_arguments)]
fn draw_scroll_chrome<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    panel: RectI,
    title: &str,
    subtitle: &str,
) -> Result<i32> {
    let view = canvas.output_size().map_err(|e| anyhow!("{e}"))?;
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
    let sub_font = sys
        .font("Debrief")
        .or_else(|| sys.font("PopupScroll"))
        .or_else(|| sys.font("ActiveShortBriefing"));

    // Retail title rect starts near top of `PIC 0x93` (`0x528e00`) [bin].
    let mut y = panel.y + 30;
    if let Some(f) = title_font {
        let tw = f.measure_line(title);
        tr.draw_line(canvas, f, title, panel.x + (panel.w - tw) / 2, y)?;
        y += f.height as i32 + 2;
    }
    if !subtitle.trim().is_empty()
        && let Some(f) = sub_font
    {
        let sw = f.measure_line(subtitle);
        tr.draw_line(canvas, f, subtitle, panel.x + (panel.w - sw) / 2, y)?;
        y += f.height as i32 + 3;
    }
    if let Some(div) = sys.pic(PIC_DIVIDER) {
        let dx = panel.x + (panel.w - div.width as i32) / 2;
        tex.draw_pic(canvas, sys, PIC_DIVIDER, dx, y)?;
        y += div.height as i32 + 5;
    } else {
        y += 4;
    }
    Ok(y)
}

/// Lay out and draw a horizontal row of `BTTN 0xbe` buttons along the bottom of `panel`
/// (`y = panel.y + 388`, matching retail button strip `y = 384` on `PIC 0x93`).
#[allow(clippy::too_many_arguments)]
fn draw_scroll_buttons<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    panel: RectI,
    items: &[(OutcomeChoice, String)],
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<OutcomeChoice>>> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let btn_font = sys
        .font("MenuButtonEnabled")
        .or_else(|| sys.font("Debrief"))
        .or_else(|| sys.font("PopupScroll"));
    let bh = 36i32;
    let gap = 8i32;
    let max_row_w = panel.w - 48; // 448px inside 496px scroll

    // Measure natural width for each button and shrink proportionally if total exceeds `max_row_w`.
    let mut widths: Vec<i32> = items
        .iter()
        .map(|(_, label)| {
            let tw = btn_font.map_or(label.len() as i32 * 8, |f| f.measure_line(label));
            (tw + 28).max(112)
        })
        .collect();
    let total_gaps = gap * (items.len().saturating_sub(1) as i32);
    let sum_w: i32 = widths.iter().sum();
    if sum_w + total_gaps > max_row_w && sum_w > 0 {
        let avail = (max_row_w - total_gaps).max(60);
        for w in &mut widths {
            *w = ((*w as i64 * avail as i64) / sum_w as i64).max(70) as i32;
        }
    }
    let row_w: i32 = widths.iter().sum::<i32>() + total_gaps;
    let mut x = panel.x + (panel.w - row_w) / 2;
    let y = panel.y + panel.h - bh - 38; // y = panel.y + 389 on 463px scroll

    let mut out = Vec::with_capacity(items.len());
    for ((action, label), bw) in items.iter().zip(widths) {
        let rect = RectI::new(x, y, bw, bh);
        let hovered = rect.contains(mouse.0, mouse.1);
        let state = if hovered {
            WidgetState::Hover
        } else {
            WidgetState::Normal
        };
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
            let f_draw = if hovered {
                sys.font("MenuButtonOver").unwrap_or(f)
            } else {
                f
            };
            draw_centered_in_rect(canvas, tr, f_draw, label, rect)?;
        }
        out.push(PanelButton {
            rect: rect.to_frect(),
            action: *action,
        });
        x += bw + gap;
    }
    Ok(out)
}

/// Draw page 1 of the end-of-mission sequence: the `.red` debrief text on `PIC 0x93` (`0x529e60`),
/// with a "Continue" button that advances to the statistics screen.
#[allow(clippy::too_many_arguments)]
pub fn draw_debrief_scroll<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    outcome: Outcome,
    subtitle: &str,
    body: &str,
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<OutcomeChoice>>> {
    let view = canvas.output_size().map_err(|e| anyhow!("{e}"))?;
    let panel = scroll_rect(sys, view);
    let title = outcome_title(sys, outcome);
    let mut y = draw_scroll_chrome(canvas, tex, tr, sys, panel, &title, subtitle)?;

    let body_font = sys
        .font("Debrief")
        .or_else(|| sys.font("PopupScroll"))
        .or_else(|| sys.font("ActiveShortBriefing"));
    let body_x = panel.x + 38;
    let body_w = (panel.w - 76).max(80) as u32;
    let body_bottom = panel.y + panel.h - 78;

    if let Some(f) = body_font {
        for para in body.split('\n') {
            if y >= body_bottom {
                break;
            }
            if para.trim().is_empty() {
                y += (f.height as i32 / 2).max(5);
                continue;
            }
            let drawn_h = tr.draw_wrapped(
                canvas,
                f,
                para,
                (body_x, y, body_w, (body_bottom - y).max(0) as u32),
                1,
            )?;
            y += drawn_h.max(f.height as i32) + 4;
        }
    }

    let cont = menu_text(sys, TXT_CONTINUE).trim();
    let label = if cont.is_empty() { "Continue" } else { cont };
    draw_scroll_buttons(
        canvas,
        tex,
        tr,
        sys,
        panel,
        &[(OutcomeChoice::Continue, label.to_string())],
        mouse,
    )
}

/// Draw page 2 of the end-of-mission sequence: the `RHMissionStat` statistics scroll on
/// `PIC 0x93` (`0x52a090` → `0x528e00`), with the mission's post-outcome navigation buttons.
#[allow(clippy::too_many_arguments)]
pub fn draw_stats_screen<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    stats: &MissionStats,
    subtitle: &str,
    choices: &[OutcomeChoice],
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<OutcomeChoice>>> {
    let view = canvas.output_size().map_err(|e| anyhow!("{e}"))?;
    let panel = scroll_rect(sys, view);
    let title = outcome_title(sys, stats.outcome);
    let mut y = draw_scroll_chrome(canvas, tex, tr, sys, panel, &title, subtitle)?;

    let body_font = sys
        .font("Debrief")
        .or_else(|| sys.font("PopupScroll"))
        .or_else(|| sys.font("ActiveShortBriefing"));
    let body_x = panel.x + 50;
    let body_w = (panel.w - 100).max(80) as u32;
    let body_bottom = panel.y + panel.h - 82;

    if let Some(f) = body_font {
        let lines = stats.format_summary_lines(sys);
        // Adapt line spacing slightly when campaign totals + joined names add extra lines so
        // everything fits cleanly inside the native 496×463 scroll (`y = 90..381`).
        let blank_h = if lines.len() > 12 { 5 } else { 8 };
        let line_gap = if lines.len() > 12 { 1 } else { 2 };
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

    let items: Vec<(OutcomeChoice, String)> = choices
        .iter()
        .map(|&c| {
            let label = match c {
                OutcomeChoice::Continue => {
                    let s = menu_text(sys, TXT_CONTINUE).trim();
                    if s.is_empty() { "Continue" } else { s }
                }
                OutcomeChoice::Next if stats.outcome == Outcome::Defeat => "Return to Sherwood",
                OutcomeChoice::Next => "Next mission",
                OutcomeChoice::Retry => "Retry",
                OutcomeChoice::Menu => "Main menu",
            };
            (c, label.to_string())
        })
        .collect();

    draw_scroll_buttons(canvas, tex, tr, sys, panel, &items, mouse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::text::write_rgba_png;
    use sdl3::pixels::PixelFormat;
    use sdl3::surface::Surface;

    #[test]
    fn score_constants_and_duration_formatting_match_binary() {
        assert_eq!(SCORE_ENEMY_KILLED, 50);
        assert_eq!(SCORE_ENEMY_NEUTRALIZED, 70);
        assert_eq!(SCORE_MISSION_WIN_BONUS, 1000);
        assert_eq!(SCORE_RELIC_BONUS, 1000);
        assert_eq!(SCORE_LEVEL_UP_BONUS, 100);
        assert_eq!(coffer_score(100), 10);
        assert_eq!(coffer_score(500), 50);
        assert_eq!(coffer_score(2500), 250);
        assert_eq!(coffer_score(5000), 500);

        assert_eq!(format_duration_hhmm(0), "00:00");
        assert_eq!(format_duration_hhmm(59), "00:00");
        assert_eq!(format_duration_hhmm(60), "00:01");
        assert_eq!(format_duration_hhmm(3665), "01:01");
        assert_eq!(format_duration_hhmm(12 * 3600 + 34 * 60 + 56), "12:34");
    }

    #[test]
    fn summary_lines_use_retail_level_res_strings() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let stats = MissionStats {
            outcome: Outcome::Victory,
            money_raised: 750,
            money_in_coffers: 500,
            money_on_characters: 320,
            lives_spared: 14,
            total_enemies: 18,
            enemies_killed: 4,
            enemies_neutralized: 6,
            new_men_recruited: 2,
            merry_men_lost: 0,
            allied_soldiers_lost: 1,
            mission_score: 1670,
            duration_secs: 425,
            joined_profiles: vec![2], // Little John
            campaign_total_score: Some(2670),
            campaign_spared_pct: Some(77),
            campaign_total_duration_secs: Some(900),
        };

        let lines = stats.format_summary_lines(&sys);
        let joined = lines.join("\n");
        assert!(joined.contains("750"), "money_raised missing:\n{joined}");
        assert!(joined.contains("820"), "total money in level missing:\n{joined}");
        assert!(joined.contains("500") && joined.contains("320"), "coffer/char split missing:\n{joined}");
        assert!(joined.contains("14 (18)"), "lives spared missing:\n{joined}");
        assert!(joined.contains("New Men: 3"), "new men (2 + 1 joined) missing:\n{joined}");
        assert!(joined.contains("Little John"), "joined hero name missing:\n{joined}");
        assert!(joined.contains("1670"), "mission score missing:\n{joined}");
        assert!(joined.contains("00:07"), "duration HH:MM missing:\n{joined}");
        assert!(joined.contains("2670"), "campaign total score missing:\n{joined}");
        assert!(joined.contains("77"), "campaign spared pct missing:\n{joined}");
        assert!(joined.contains("00:15"), "campaign total time missing:\n{joined}");
    }

    #[test]
    fn headless_stats_and_debrief_screens_render_to_png() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let surf = Surface::new(1024, 768, PixelFormat::ABGR8888).unwrap();
        let mut canvas = Canvas::from_surface(surf).unwrap();
        let tc = canvas.texture_creator();
        let mut tex = UiTextures::new(&tc);
        let mut tr = TextRenderer::new(&tc);

        let stats = MissionStats {
            outcome: Outcome::Victory,
            money_raised: 600,
            money_in_coffers: 500,
            money_on_characters: 200,
            lives_spared: 12,
            total_enemies: 15,
            enemies_killed: 3,
            enemies_neutralized: 5,
            new_men_recruited: 1,
            merry_men_lost: 0,
            allied_soldiers_lost: 0,
            mission_score: 1550,
            duration_secs: 615,
            joined_profiles: vec![3], // Friar Tuck
            campaign_total_score: Some(1550),
            campaign_spared_pct: Some(80),
            campaign_total_duration_secs: Some(615),
        };

        let debrief_btns = draw_debrief_scroll(
            &mut canvas,
            &mut tex,
            &mut tr,
            &sys,
            Outcome::Victory,
            "Lincoln",
            "You have rescued Stuteley and escaped Lincoln.",
            (512.0, 560.0),
        )
        .unwrap();
        assert_eq!(debrief_btns.len(), 1);
        assert_eq!(debrief_btns[0].action, OutcomeChoice::Continue);

        let stats_btns = draw_stats_screen(
            &mut canvas,
            &mut tex,
            &mut tr,
            &sys,
            &stats,
            "Lincoln",
            &[OutcomeChoice::Next, OutcomeChoice::Retry, OutcomeChoice::Menu],
            (512.0, 560.0),
        )
        .unwrap();
        assert_eq!(stats_btns.len(), 3);

        let shot = canvas.read_pixels(None).unwrap();
        let shot = shot.convert_format(PixelFormat::RGBA32).unwrap();
        let (w, h, pitch) = (shot.width(), shot.height(), shot.pitch() as usize);
        let rgba: Vec<u8> = shot.with_lock(|px| {
            (0..h as usize)
                .flat_map(|y| px[y * pitch..y * pitch + w as usize * 4].to_vec())
                .collect()
        });
        assert!(rgba.chunks_exact(4).any(|p| p[0] > 40 || p[1] > 40 || p[2] > 40));
        let png = std::env::temp_dir().join("rh_test_stats.png");
        write_rgba_png(&png, w, h, &rgba).unwrap();
        assert!(std::fs::metadata(&png).unwrap().len() > 10_000);
        let _ = std::fs::remove_file(&png);
    }
}
