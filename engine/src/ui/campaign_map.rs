//! Campaign map and team selection screens (round 8, `notes/campaign.md`).
//!
//! The map is `RHMenuCampaignMap.cpp` (constructor `FUN_00525de0`, open `FUN_00527d20`): the
//! parchment `PIC 0x7b` (629×480) with one button slot per location id 1..9 (8 = Sherwood has
//! none). An offered mission shows its location button (forest crossroads `BTTN 0x82..0x84`, towns
//! `BTTN 0x7d..0x81`, `FUN_00527c00`) and a shield marker (`PIC 0xee` forest / `0xef` town) that
//! blinks on the mission's last turn (slot +0x9a). Richard's banner `PIC 0xe1` flies over the towns
//! the strategic level has won (`FUN_00527ae0`: level 1–2 Leicester, 3–4 + Lincoln, 5–6 + Derby,
//! 7–8 + York, 9 + Nottingham), and army-arrow overlays `PIC 0xe3..0xec` (slots at `+0x1a74`,
//! `FUN_00527a70` / `FUN_00527cc0`) illustrate the active strategic push at levels 1..=8 when the
//! corresponding town slot carries an offered Attack or Defence mission. All positions below are
//! the constructor's, relative to the map.
//!
//! The pick is confirmed with "Select team" (Game.exe 0x5358d0, game flag +0x57 = 1) or by going
//! back to the camp (0x535910, flag 0). The team screen stands in for the HQ deployment zone: band
//! members (portraits = HUD `BTTN`s) toggle in and out of the next mission team; strings are
//! `Level.res TEXT 0xf443b` [298]–[303]. Panel layout and colours are the engine's **[inf]**.
//!
//! A strategic mission (attack / defence, `FUN_00534770`) shows its coats of arms — won [322], still
//! to win on the map [320], only winnable in the mission itself (+0x6a) [321] — the price
//! [240] and the men per coat [242], and the three buttons: [326] buy a blazon (0x146), [325] swap
//! companions for blazons (0x145, the team screen picks the merry men) and [327] play a mission
//! which earns blazons (0x147: the map then shows the ambush list, [324] returns). An attack can
//! also be played ([299]). The purse ([244] `Money: £%i`) is the "renown" of the mission table's
//! window (+0x40/+0x44): the panel names the money the next story mission waits for. The blazon
//! bar is drawn by the engine (its `BlazonBar` resource was not found) **[eng]**.

use crate::campaign::{
    Campaign, LOCATION_NAMES, MAX_TEAM, MapMark, MemberState, MissionType, pc_display_name, required_portrait_frame, skill_icon_frame,
    skill_name,
};
use crate::formats::sres::ResBody;
use crate::formats::bfn::BitmapFont as Font;
use crate::text::{TextRenderer, TextSystem, wrap_text};
use crate::ui::assets::{PICC_ACTION_ICONS, menu_text};
use crate::ui::{UiTextures, WidgetState, hero_portrait_spec};
use anyhow::Result;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget};

/// Map picture (`DEFAULT.RES PIC 0x7b`).
pub const MAP_PIC: u32 = 0x7b;
pub const MAP_SIZE: (i32, i32) = (629, 480);

/// One location slot of the map: button id and position, marker id and position, banner position.
#[derive(Debug, Clone, Copy)]
pub struct MapSlot {
    pub bttn: u32,
    pub bttn_pos: (i32, i32),
    pub marker: u32,
    pub marker_pos: (i32, i32),
    pub banner_pos: Option<(i32, i32)>,
}

/// Slots by location id (index); 0 and 8 have none (`FUN_00527d20` skips them).
pub const SLOTS: [Option<MapSlot>; 10] = [
    None,
    Some(MapSlot { bttn: 0x82, bttn_pos: (214, 145), marker: 0xee, marker_pos: (220, 178), banner_pos: None }),
    Some(MapSlot { bttn: 0x83, bttn_pos: (240, 298), marker: 0xee, marker_pos: (246, 331), banner_pos: None }),
    Some(MapSlot { bttn: 0x84, bttn_pos: (349, 137), marker: 0xee, marker_pos: (355, 170), banner_pos: None }),
    Some(MapSlot { bttn: 0x80, bttn_pos: (70, 198), marker: 0xef, marker_pos: (102, 260), banner_pos: Some((109, 176)) }),
    Some(MapSlot { bttn: 0x81, bttn_pos: (413, 339), marker: 0xef, marker_pos: (443, 369), banner_pos: Some((452, 316)) }),
    Some(MapSlot { bttn: 0x7e, bttn_pos: (427, 57), marker: 0xef, marker_pos: (474, 106), banner_pos: Some((486, 33)) }),
    Some(MapSlot { bttn: 0x7f, bttn_pos: (307, 238), marker: 0xef, marker_pos: (349, 299), banner_pos: Some((319, 217)) }),
    None,
    Some(MapSlot { bttn: 0x7d, bttn_pos: (126, 48), marker: 0xef, marker_pos: (171, 89), banner_pos: Some((173, 33)) }),
];

/// Richard's banner `PIC 0xe1`.
pub const BANNER_PIC: u32 = 0xe1;

/// One army-arrow overlay slot of `RHMenuCampaignMap` (`+0x1a74`, stride `0xcc`, `FUN_00525de0`
/// `0x526e93..0x52756c`), toggled by `FUN_00527a70` using the town lookup `FUN_00527cc0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmyOverlay {
    pub pic: u32,
    pub pos: (i32, i32),
    /// Town location id checked for an offered Attack/Defence mission (`FUN_00527cc0`), or `0` (none).
    pub location: u32,
}

/// Army-arrow overlays `PIC 0xe3..0xec` indexed by strategic level `0..=9` (`FUN_00525de0`).
/// Levels 0 and 9 map to location 0 in `FUN_00527cc0` (unused slot), so only levels `1..=8` display.
pub const ARMY_OVERLAYS: [ArmyOverlay; 10] = [
    ArmyOverlay { pic: 0xeb, pos: (0, 0), location: 0 },     // level 0 (inactive)
    ArmyOverlay { pic: 0xe3, pos: (144, 173), location: 5 }, // level 1 -> Leicester
    ArmyOverlay { pic: 0xe4, pos: (493, 159), location: 6 }, // level 2 -> Lincoln
    ArmyOverlay { pic: 0xe5, pos: (255, 26), location: 6 },  // level 3 -> Lincoln
    ArmyOverlay { pic: 0xe6, pos: (141, 322), location: 4 }, // level 4 -> Derby
    ArmyOverlay { pic: 0xe7, pos: (65, 106), location: 4 },  // level 5 -> Derby
    ArmyOverlay { pic: 0xe8, pos: (77, 24), location: 9 },   // level 6 -> York
    ArmyOverlay { pic: 0xe9, pos: (250, 123), location: 9 }, // level 7 -> York
    ArmyOverlay { pic: 0xea, pos: (179, 115), location: 7 }, // level 8 -> Nottingham
    ArmyOverlay { pic: 0xec, pos: (0, 0), location: 0 },     // level 9 (inactive)
];

/// Active army-arrow overlay for `c`'s strategic level and the currently displayed `marks`
/// (`FUN_00527a70` + `FUN_00527cc0`). Shown only when `level` is `1..=8` and its town slot carries
/// a displayed strategic (`Attack` or `Defence`) mission.
pub fn active_army_overlay(c: &Campaign, marks: &[MapMark]) -> Option<ArmyOverlay> {
    let lvl = usize::from(c.level?);
    let ov = *ARMY_OVERLAYS.get(lvl)?;
    if ov.location == 0 {
        return None;
    }
    let has_strategic = marks.iter().any(|mk| {
        mk.location == ov.location
            && c.missions
                .get(mk.mission)
                .is_some_and(|m| m.kind.strategic())
    });
    has_strategic.then_some(ov)
}

/// Towns showing Richard's banner at strategic level `level` (`FUN_00527ae0`, table 5, 6, 4, 9, 7).
pub fn banner_towns(level: Option<u8>) -> Vec<u32> {
    let n = match level {
        Some(1 | 2) => 1,
        Some(3 | 4) => 2,
        Some(5 | 6) => 3,
        Some(7 | 8) => 4,
        Some(9) => 5,
        _ => 0,
    };
    [5, 6, 4, 9, 7][..n].to_vec()
}

/// What a click on the map screen hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapHit {
    /// An offered mission (index into `Campaign::missions`).
    Mission(usize),
    /// "Select team" (confirm, flag +0x57 = 1).
    SelectTeam,
    /// Back to the camp with the pick confirmed (flag 0).
    Camp,
    /// [326] "Buy a blazon" (button 0x146).
    Buy,
    /// [325] "Swap companions for blazons" (button 0x145).
    SendMen,
    /// [327] "Play a mission which will earn you blazons" (button 0x147): show the ambush list.
    Ambush,
    /// [324] "Return to the mission selection map" (leave the ambush list).
    BackToMap,
    /// Open the last Sherwood production report **[eng]** (Game.exe: the camp's scroll, #239).
    Report,
}

/// What a click on the team screen hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamHit {
    /// Band member index.
    Member(usize),
    /// [298] "Send the selected characters on a mission".
    Send,
    /// [300] "Select another mission".
    Back,
    /// Scroll the portrait grid one row up / down **[eng]**.
    ScrollUp,
    ScrollDown,
    /// The "Auto-assign camp jobs" checkbox (`Campaign::auto_jobs`) **[eng]**.
    AutoJobs,
}

#[derive(Debug, Clone, Copy)]
pub struct Hit<A> {
    pub rect: FRect,
    pub action: A,
}

/// The action under `(x, y)` (last drawn on top wins).
pub fn hit_test<A: Copy>(hits: &[Hit<A>], x: f32, y: f32) -> Option<A> {
    hits.iter().rev().find(|h| inside(&h.rect, x, y)).map(|h| h.action)
}

fn inside(r: &FRect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// Map origin on a `view`-sized screen: centred horizontally, near the top.
pub fn map_origin(view: (u32, u32)) -> (i32, i32) {
    let x = (view.0 as i32 - MAP_SIZE.0) / 2;
    let y = ((view.1 as i32 - MAP_SIZE.1 - 190) / 2).max(8);
    (x.max(0), y)
}

fn info_panel(view: (u32, u32), origin: (i32, i32)) -> FRect {
    let y = (origin.1 + MAP_SIZE.1 + 6).min((view.1 as i32 - 8).max(0));
    let h = (view.1 as i32 - y - 8).clamp(0, 240);
    FRect::new(origin.0 as f32, y as f32, MAP_SIZE.0 as f32, h as f32)
}

/// Screen rectangle of the location button of `mark`.
pub fn mark_rect(sys: &TextSystem, view: (u32, u32), location: u32) -> Option<FRect> {
    let s = SLOTS.get(location as usize).copied().flatten()?;
    let (ox, oy) = map_origin(view);
    let (w, h) = crate::ui::assets::bttn_size(sys, s.bttn);
    let (w, h) = if w == 0 { (40, 40) } else { (w, h) };
    Some(FRect::new((ox + s.bttn_pos.0) as f32, (oy + s.bttn_pos.1) as f32, w as f32, h as f32))
}

fn kind_label(k: MissionType) -> &'static str {
    match k {
        MissionType::Story => "Story mission",
        MissionType::Attack => "Attack",
        MissionType::Ambush => "Ambush",
        MissionType::Headquarters => "Sherwood",
        MissionType::Defence => "Defence",
        MissionType::Tactical => "Tactical mission",
        MissionType::Other(_) => "Mission",
    }
}

fn button<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    r: FRect,
    label: &str,
    mouse: (f32, f32),
    enabled: bool,
) -> Result<()> {
    let hover = enabled && inside(&r, mouse.0, mouse.1);
    canvas.set_draw_color(match (enabled, hover) {
        (false, _) => Color::RGBA(60, 50, 40, 200),
        (true, true) => Color::RGBA(120, 80, 30, 235),
        (true, false) => Color::RGBA(80, 52, 22, 225),
    });
    canvas.fill_rect(r)?;
    canvas.set_draw_color(if enabled { Color::RGB(230, 200, 120) } else { Color::RGB(120, 105, 80) });
    canvas.draw_rect(r)?;
    let font = if enabled { sys.font("MenuButtonEnabled") } else { sys.font("MenuButtonDisabled").or_else(|| sys.font("MenuButtonEnabled")) };
    if let Some(f) = font.or_else(|| sys.font("PopupScroll")) {
        let w = f.measure_line(label);
        tr.draw_line(canvas, f, label, (r.x + (r.w - w as f32) / 2.0) as i32, (r.y + (r.h - f.height as f32) / 2.0) as i32)?;
    }
    Ok(())
}

/// Mission title for the info panel: the `.red` title, else the table name.
fn mission_title(sys: &TextSystem, c: &Campaign, i: usize) -> (String, String) {
    let m = &c.missions[i];
    match crate::game::briefing_text(sys, &m.file) {
        Some((t, sub, body)) => {
            let t = if t.is_empty() { m.name.clone() } else { t };
            let text = if sub.is_empty() { body } else { format!("{sub}\n{body}") };
            (t, text)
        }
        None => (m.name.clone(), String::new()),
    }
}

/// Wrap `text` cleanly inside a `(max_width, max_height)` campaign map text box.
///
/// Every returned line fits within `max_width` pixels and the stacked lines fit within
/// `max_height` pixels. If text exceeds the vertical budget, the last fitting line is cleanly
/// truncated with `"..."` so descriptions never overflow the panel or collide with buttons.
pub fn wrap_panel_lines(
    font: &Font,
    text: &str,
    max_width: i32,
    max_height: i32,
    line_gap: i32,
) -> Vec<String> {
    let lh = font.height as i32;
    if max_width <= 0 || max_height < lh || lh <= 0 {
        return Vec::new();
    }
    let step = (lh + line_gap).max(1);
    let max_lines = ((max_height - lh) / step + 1) as usize;
    let normalized = text
        .split('\n')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if normalized.is_empty() {
        return Vec::new();
    }
    let mut lines = wrap_text(font, &normalized, max_width);
    if lines.len() <= max_lines {
        return lines;
    }
    lines.truncate(max_lines);
    if let Some(last) = lines.last_mut() {
        let ell = "...";
        let ell_w = font.measure_line(ell);
        if ell_w <= max_width {
            let mut trimmed = last.trim_end().to_string();
            while !trimmed.is_empty() && font.measure_line(&format!("{trimmed}{ell}")) > max_width {
                trimmed.pop();
                trimmed = trimmed.trim_end().to_string();
            }
            if !trimmed.is_empty() {
                trimmed.push_str(ell);
                *last = trimmed;
            } else {
                *last = ell.to_string();
            }
        }
    }
    lines
}

/// Draw wrapped lines bounded by `max_width` and `max_y`, returning the next `y` position.
#[allow(clippy::too_many_arguments)]
fn draw_panel_wrapped<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tr: &mut TextRenderer<'_, C>,
    font: &Font,
    text: &str,
    x: i32,
    y: i32,
    max_width: i32,
    max_y: i32,
    line_gap: i32,
) -> Result<i32> {
    let max_h = (max_y - y).max(0);
    let lines = wrap_panel_lines(font, text, max_width, max_h, line_gap);
    let step = font.height as i32 + line_gap;
    let mut cy = y;
    for line in &lines {
        if !line.is_empty() {
            tr.draw_line(canvas, font, line, x, cy)?;
        }
        cy += step;
    }
    Ok(cy)
}

/// Draw the campaign map over whatever is on screen; returns the clickable parts.
#[allow(clippy::too_many_arguments)]
pub fn draw_campaign_map<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    c: &Campaign,
    pick: Option<usize>,
    can_camp: bool,
    report: Option<bool>,
    mouse: (f32, f32),
    tick: u64,
) -> Result<Vec<Hit<MapHit>>> {
    let view = canvas.output_size()?;
    let mut hits = Vec::new();
    canvas.set_blend_mode(BlendMode::Blend);
    canvas.set_draw_color(Color::RGBA(0, 0, 0, 170));
    canvas.fill_rect(FRect::new(0.0, 0.0, view.0 as f32, view.1 as f32))?;
    let (ox, oy) = map_origin(view);
    if tex.draw_pic(canvas, sys, MAP_PIC, ox, oy)?.is_none() {
        canvas.set_draw_color(Color::RGB(200, 170, 110));
        canvas.fill_rect(FRect::new(ox as f32, oy as f32, MAP_SIZE.0 as f32, MAP_SIZE.1 as f32))?;
    }
    let marks: Vec<MapMark> = if c.ambush_view { c.tactical_marks() } else { c.map_marks() };
    // Army-arrow overlay (FUN_00527a70) sits directly over PIC 0x7b and beneath banners/buttons/markers
    // (child registration order in FUN_00527d20 0x527e03..0x527e68).
    if let Some(ov) = active_army_overlay(c, &marks) {
        tex.draw_pic(canvas, sys, ov.pic, ox + ov.pos.0, oy + ov.pos.1)?;
    }
    for town in banner_towns(c.level) {
        if let Some((bx, by)) = SLOTS[town as usize].and_then(|s| s.banner_pos) {
            tex.draw_pic(canvas, sys, BANNER_PIC, ox + bx, oy + by)?;
        }
    }
    for mk in &marks {
        let Some(s) = SLOTS.get(mk.location as usize).copied().flatten() else { continue };
        let Some(r) = mark_rect(sys, view, mk.location) else { continue };
        let state = if pick == Some(mk.mission) {
            WidgetState::Pressed
        } else if inside(&r, mouse.0, mouse.1) {
            WidgetState::Hover
        } else {
            WidgetState::Normal
        };
        tex.draw_bttn(canvas, sys, s.bttn, state, r.x as i32, r.y as i32)?;
        // Last turn on offer: the marker blinks (half a second on, half off) **[inf: rate]**.
        if !mk.last_turn || (tick / 12).is_multiple_of(2) {
            tex.draw_pic(canvas, sys, s.marker, ox + s.marker_pos.0, oy + s.marker_pos.1)?;
        }
        hits.push(Hit { rect: r, action: MapHit::Mission(mk.mission) });
    }
    // Last production report (`report` = Some(unread)) **[eng]**: top right on the map.
    if let Some(unread) = report.filter(|_| can_camp) {
        let label = if unread { "Production report (new)" } else { "Production report" };
        let bw = sys
            .font("MenuButtonEnabled")
            .or_else(|| sys.font("PopupScroll"))
            .map_or(190, |f| f.measure_line(label) + 24)
            .max(150) as f32;
        let r = FRect::new((ox + MAP_SIZE.0) as f32 - bw - 8.0, oy as f32 + 8.0, bw, 28.0);
        button(canvas, tr, sys, r, label, mouse, true)?;
        if unread && (tick / 12).is_multiple_of(2) {
            canvas.set_draw_color(Color::RGB(250, 210, 60));
            canvas.draw_rect(FRect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0))?;
        }
        hits.push(Hit { rect: r, action: MapHit::Report });
    }
    // Info panel under the map.
    let panel = info_panel(view, (ox, oy));
    canvas.set_draw_color(Color::RGBA(40, 28, 14, 225));
    canvas.fill_rect(panel)?;
    canvas.set_draw_color(Color::RGB(200, 160, 90));
    canvas.draw_rect(panel)?;
    let title_font = sys.font("MissionTitle").or_else(|| sys.font("MenuButtonEnabled"));
    let body_font = sys.font("ActiveShortBriefing").or_else(|| sys.font("PopupScroll"));
    let (px, mut py) = (panel.x as i32 + 14, panel.y as i32 + 8);
    let panel_text_w = (panel.w as i32 - 28).max(1);
    let bw = 190.0f32;
    let by = panel.y + panel.h - 38.0;
    let text_max_y = (by as i32 - 6).max(py);
    // The purse, top right ([244]).
    let money_w = if let Some(f) = body_font {
        let money = fmt_i(menu_text(sys, 244), c.money);
        let w = f.measure_line(&money);
        tr.draw_line(canvas, f, &money, (panel.x + panel.w) as i32 - 14 - w, py)?;
        w
    } else {
        0
    };
    let title_max_w = (panel_text_w - money_w - 12).max(120);
    let strategic = pick.filter(|&i| !c.ambush_view && c.active_strategic() == Some(i));
    match pick.filter(|i| marks.iter().any(|m| m.mission == *i)) {
        Some(i) if strategic.is_some() => {
            let m = &c.missions[i];
            let (title, _) = mission_title(sys, c, i);
            if let Some(f) = title_font {
                py = draw_panel_wrapped(canvas, tr, f, &title, px, py, title_max_w, text_max_y, 2)? + 2;
            }
            if let Some(f) = body_font {
                let age = c.age.get(&m.id).copied().unwrap_or(0);
                let left = m.lifetime.saturating_sub(age);
                let line = format!("{} - {}  ({left} turn(s) left)", kind_label(m.kind), LOCATION_NAMES.get(m.location_id as usize).copied().unwrap_or("?"));
                py = draw_panel_wrapped(canvas, tr, f, &line, px, py, panel_text_w, text_max_y, 1)? + 4;
            }
            // Coat-of-arms boxes.
            let st = m.strategy;
            let (bx, bs) = (px, 22);
            let box_y = py;
            let hovered = blazon_boxes(canvas, (bx, box_y), bs, st.goal, st.reserve, c.blazons, mouse)?;
            py += bs + 6;
            if let Some(f) = body_font {
                if let Some(k) = hovered {
                    let t = if (k as i32) < c.blazons { 322 } else if k >= st.goal.saturating_sub(st.reserve) { 321 } else { 320 };
                    let tip_x = bx + i32::from(st.goal) * (bs + 4) + 10;
                    let tip_w = (panel.x as i32 + panel.w as i32 - 14 - tip_x).max(0);
                    if tip_w >= 60 {
                        let tip_y = box_y + ((bs - f.height as i32) / 2).max(0);
                        draw_panel_wrapped(canvas, tr, f, menu_text(sys, t), tip_x, tip_y, tip_w, (box_y + bs + 6).min(text_max_y), 1)?;
                    }
                }
                let lines = [
                    fmt_i(menu_text(sys, 240), c.coat_price(i)),
                    format!("{}  ({}: {})", fmt_i(menu_text(sys, 242), i32::from(st.men_per_coat)), menu_text(sys, 99), c.merry_men()),
                ];
                for l in lines {
                    py = draw_panel_wrapped(canvas, tr, f, &l, px, py, panel_text_w, text_max_y, 1)? + 1;
                }
                status_lines(canvas, tr, sys, f, c, px, py, panel_text_w, text_max_y)?;
            }
            let mut buttons: Vec<(MapHit, String, bool)> = vec![
                (MapHit::Buy, menu_text(sys, 326).to_string(), c.can_buy(i)),
                (MapHit::SendMen, menu_text(sys, 325).to_string(), c.can_send_men(i)),
                (MapHit::Ambush, menu_text(sys, 327).to_string(), c.can_ambush(i)),
            ];
            if m.kind == MissionType::Attack {
                buttons.push((MapHit::SelectTeam, menu_text(sys, 323).to_string(), true));
            }
            if can_camp {
                buttons.push((MapHit::Camp, "Return to Sherwood".to_string(), true));
            }
            let n = buttons.len() as f32;
            let w = (panel.w - 28.0 - (n - 1.0) * 8.0) / n;
            for (k, (hit, label, enabled)) in buttons.into_iter().enumerate() {
                let r = FRect::new(panel.x + 14.0 + k as f32 * (w + 8.0), by, w, 30.0);
                button(canvas, tr, sys, r, &label, mouse, enabled)?;
                if enabled {
                    hits.push(Hit { rect: r, action: hit });
                }
            }
        }
        Some(i) => {
            let m = &c.missions[i];
            let mk = marks.iter().find(|x| x.mission == i).copied();
            let (title, text) = mission_title(sys, c, i);
            if let Some(f) = title_font {
                py = draw_panel_wrapped(canvas, tr, f, &title, px, py, title_max_w, text_max_y, 2)? + 2;
            }
            if let Some(f) = body_font {
                let mut line = format!("{} - {}", kind_label(m.kind), LOCATION_NAMES.get(m.location_id as usize).copied().unwrap_or("?"));
                if mk.is_some_and(|k| k.last_turn) {
                    line.push_str("  (last chance!)");
                }
                let mut req: Vec<&str> = m.pcs.iter().map(|&p| pc_display_name(p)).collect();
                req.dedup();
                if !req.is_empty() {
                    line.push_str(&format!("  Required: {}", req.join(", ")));
                }
                if !m.required_skills.is_empty() {
                    let skills = m.required_skills.iter().map(|&k| skill_name(k)).collect::<Vec<_>>().join(", ");
                    line.push_str(&format!("  Needed actions: {skills}"));
                }
                py = draw_panel_wrapped(canvas, tr, f, &line, px, py, panel_text_w, text_max_y, 1)? + 4;
                py = status_lines(canvas, tr, sys, f, c, px, py, panel_text_w, text_max_y)?;
                draw_panel_wrapped(canvas, tr, f, &text, px, py, panel_text_w, text_max_y, 1)?;
            }
            let r = FRect::new(panel.x + panel.w - bw - 14.0, by, bw, 30.0);
            button(canvas, tr, sys, r, menu_text(sys, 299), mouse, true)?;
            hits.push(Hit { rect: r, action: MapHit::SelectTeam });
            if c.ambush_view {
                let r = FRect::new(panel.x + 14.0, by, panel.w - bw - 40.0, 30.0);
                button(canvas, tr, sys, r, menu_text(sys, 324), mouse, true)?;
                hits.push(Hit { rect: r, action: MapHit::BackToMap });
            } else if can_camp {
                let r = FRect::new(panel.x + panel.w - 2.0 * bw - 26.0, by, bw, 30.0);
                button(canvas, tr, sys, r, "Return to Sherwood", mouse, true)?;
                hits.push(Hit { rect: r, action: MapHit::Camp });
            }
        }
        None => {
            if let Some(f) = body_font {
                let msg = if marks.is_empty() { "No mission is accessible." } else { "Choose the next mission on the map." };
                py = draw_panel_wrapped(canvas, tr, f, msg, px, py, title_max_w, text_max_y, 1)? + 4;
                status_lines(canvas, tr, sys, f, c, px, py, panel_text_w, text_max_y)?;
            }
            if c.ambush_view {
                let r = FRect::new(panel.x + 14.0, by, panel.w - 28.0, 30.0);
                button(canvas, tr, sys, r, menu_text(sys, 324), mouse, true)?;
                hits.push(Hit { rect: r, action: MapHit::BackToMap });
            } else if can_camp {
                let r = FRect::new(panel.x + panel.w - bw - 14.0, by, bw, 30.0);
                button(canvas, tr, sys, r, "Return to Sherwood", mouse, true)?;
                hits.push(Hit { rect: r, action: MapHit::Camp });
            }
        }
    }
    Ok(hits)
}

/// A `%i` menu string with its number.
fn fmt_i(template: &str, v: i32) -> String {
    template.replacen("%i", &v.to_string(), 1)
}

/// Coat-of-arms boxes of a strategic mission: `won` filled, the last `reserve` hatched (only the
/// mission itself wins them). Returns the box under the mouse.
fn blazon_boxes<T: RenderTarget>(canvas: &mut Canvas<T>, at: (i32, i32), size: i32, goal: u16, reserve: u16, won: i32, mouse: (f32, f32)) -> Result<Option<u16>> {
    let mut hovered = None;
    for k in 0..goal {
        let r = FRect::new((at.0 + i32::from(k) * (size + 4)) as f32, at.1 as f32, size as f32, size as f32);
        let only_mission = k >= goal.saturating_sub(reserve);
        canvas.set_draw_color(if i32::from(k) < won {
            Color::RGB(210, 170, 40)
        } else if only_mission {
            Color::RGBA(90, 40, 30, 220)
        } else {
            Color::RGBA(70, 55, 35, 220)
        });
        canvas.fill_rect(r)?;
        canvas.set_draw_color(Color::RGB(230, 200, 120));
        canvas.draw_rect(r)?;
        if only_mission && i32::from(k) >= won {
            canvas.draw_line((r.x, r.y), (r.x + r.w, r.y + r.h))?;
        }
        if inside(&r, mouse.0, mouse.1) {
            hovered = Some(k);
        }
    }
    Ok(hovered)
}

/// Messages under a mission: the last map action, the last defence ([260] / [259]) and the money
/// the next story mission waits for. Returns the next line's y.
#[allow(clippy::too_many_arguments)]
fn status_lines<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    f: &Font,
    c: &Campaign,
    x: i32,
    mut y: i32,
    max_width: i32,
    max_y: i32,
) -> Result<i32> {
    let mut lines = Vec::new();
    if let Some(m) = &c.map_message {
        lines.push(m.clone());
    }
    if let Some((_, won)) = &c.defence_result {
        lines.push(menu_text(sys, if *won { 260 } else { 259 }).to_string());
    }
    if let Some((id, need)) = c.money_needed() {
        let name = c.by_id(&id).map_or(id.clone(), |m| mission_title(sys, c, c.missions.iter().position(|x| x.id == m.id).unwrap_or(0)).0);
        lines.push(format!("{name}: £{need} needed"));
    }
    for l in lines {
        y = draw_panel_wrapped(canvas, tr, f, &l, x, y, max_width, max_y, 1)? + 2;
        if y >= max_y {
            break;
        }
    }
    Ok(y)
}

/// Draw one frame of a `DEFAULT.RES` `PICC` at `(x, y)`; false when it is missing.
#[allow(clippy::too_many_arguments)]
fn draw_picc<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    sys: &TextSystem,
    id: u32,
    frame: usize,
    x: i32,
    y: i32,
) -> Result<bool> {
    let Some(ResBody::Picc(frames)) = sys.default_res.get(id).map(|e| &e.body) else { return Ok(false) };
    let Some(img) = frames.get(frame) else { return Ok(false) };
    tex.draw_res_at(canvas, id, frame as u8, img, x, y)?;
    Ok(true)
}

/// A small up / down arrow button (filled triangle) for the team grid's scroll bar **[eng]**.
fn arrow_button<T: RenderTarget>(canvas: &mut Canvas<T>, r: FRect, up: bool, enabled: bool, hover: bool) -> Result<()> {
    canvas.set_draw_color(match (enabled, hover) {
        (false, _) => Color::RGBA(60, 50, 40, 160),
        (true, true) => Color::RGBA(120, 80, 30, 235),
        (true, false) => Color::RGBA(80, 52, 22, 225),
    });
    canvas.fill_rect(r)?;
    canvas.set_draw_color(if enabled { Color::RGB(230, 200, 120) } else { Color::RGB(120, 105, 80) });
    canvas.draw_rect(r)?;
    let (cx, h) = (r.x + r.w / 2.0, (r.h * 0.4).round());
    let top = r.y + (r.h - h) / 2.0;
    for k in 0..h as i32 {
        let half = if up { k as f32 } else { h - 1.0 - k as f32 } * 0.9;
        let yy = top + k as f32;
        canvas.draw_line((cx - half, yy), (cx + half, yy))?;
    }
    Ok(())
}

fn team_display(c: &Campaign) -> Vec<usize> {
    // Stable display permutation only [eng]. Hits and saved teams keep band indices.
    let mut display: Vec<_> = (0..c.band.len()).collect();
    display.sort_by_key(|&b| {
        let named = c.band[b].is_hero();
        (!named, std::cmp::Reverse(if named { 0 } else { c.training_level(b) }))
    });
    display
}

/// Height of one portrait cell of the team grid: portrait, health bar, name, levels.
fn team_cell_height(name_h: i32, small_h: i32) -> i32 {
    TEAM_PORTRAIT.1 + 6 + name_h + small_h + 8
}

/// Team grid portrait (the HUD's `112×50` portrait buttons).
const TEAM_PORTRAIT: (i32, i32) = (112, 50);

/// One requirement of the chosen mission, as the camp's "Requirements" widget lists them
/// (`FUN_005db920`: required characters `PICC 0xf2`, then required actions `PICC 0xf3`, each
/// with a tick / cross `PICC 0x8e` for "in the team") **[bin]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requirement {
    /// A required PC profile.
    Pc(u32),
    /// A required action / skill id.
    Skill(u32),
}

/// Requirements of the chosen mission and whether the team meets each.
pub fn team_requirements(c: &Campaign) -> Vec<(Requirement, bool)> {
    let missing_pcs = c.missing_required();
    let missing_skills = c.missing_skills();
    let mut out: Vec<(Requirement, bool)> = Vec::new();
    for p in c.required() {
        if !out.iter().any(|(r, _)| matches!(r, Requirement::Pc(q) if *q == p || (*q <= 1 && p <= 1))) {
            out.push((Requirement::Pc(p), !missing_pcs.contains(&p)));
        }
    }
    for s in c.required_skills() {
        out.push((Requirement::Skill(s), !missing_skills.contains(&s)));
    }
    out
}

/// Text for a requirement (hover line and the "still needed" summary).
fn requirement_text(c: &Campaign, r: Requirement, met: bool) -> String {
    match r {
        Requirement::Pc(p) => format!(
            "Required character: {} - {}",
            pc_display_name(p),
            if met { "in the team" } else { "not selected yet" }
        ),
        Requirement::Skill(s) => {
            let who: Vec<&str> = c
                .team
                .iter()
                .copied()
                .filter(|&b| c.member_has_skill(b, s))
                .filter_map(|b| c.band.get(b))
                .map(|m| hero_portrait_spec(m.rhs()).2)
                .collect();
            if who.is_empty() {
                let can: Vec<&str> = (0..c.band.len())
                    .filter(|&b| c.member_has_skill(b, s))
                    .map(|b| hero_portrait_spec(c.band[b].rhs()).2)
                    .collect();
                if can.is_empty() {
                    format!("Required action: {} - nobody in the band can do it", skill_name(s))
                } else {
                    format!("Required action: {} - take {}", skill_name(s), can.join(" or "))
                }
            } else {
                format!("Required action: {} - {}", skill_name(s), who.join(", "))
            }
        }
    }
}

/// What the player still has to do before "Send" works, or that the team is ready **[eng]**.
pub fn team_status_line(c: &Campaign) -> String {
    if c.team.is_empty() {
        return menu_text_fallback(303);
    }
    let mut missing: Vec<String> = c.missing_required().into_iter().map(|p| pc_display_name(p).to_string()).collect();
    missing.extend(c.missing_skills().into_iter().map(|s| format!("someone who can {}", skill_name(s).to_ascii_lowercase())));
    if missing.is_empty() {
        "Team ready: click \"Send\" (or press Enter) to start the mission.".to_string()
    } else {
        format!("Still needed: {}.", missing.join("; "))
    }
}

/// `Level.res TEXT 0xf443b` team-screen strings for code without a `TextSystem`.
fn menu_text_fallback(idx: usize) -> String {
    match idx {
        301 => crate::game::NOTICE_REQUIRED,
        302 => crate::game::NOTICE_SKILL,
        _ => crate::game::NOTICE_EMPTY,
    }
    .to_string()
}

/// Hover description of band member `b` **[eng]**: health, experience levels, actions.
pub fn member_details(c: &Campaign, b: usize) -> Vec<String> {
    let Some(m) = c.band.get(b) else { return Vec::new() };
    let (_, _, name) = hero_portrait_spec(m.rhs());
    let mut head = name.to_string();
    if c.member_required(b) {
        head.push_str(" (must take part)");
    }
    head.push_str(&format!(": health {}%", m.health));
    if m.state == MemberState::Wounded {
        head.push_str(" (wounded, can still go)");
    }
    let mut levels = format!("Fighting {}/100", m.exp[0]);
    if c.member_can_archery(b) {
        levels.push_str(&format!(", archery {}/100", m.exp[1]));
    }
    levels.push_str(" - raised by Sherwood training");
    let mut acts: Vec<&str> = Vec::new();
    for &s in c.profile_skills(m.profile) {
        let n = skill_name(s);
        if s != 0 && n != "Special action" && !acts.contains(&n) {
            acts.push(n);
        }
    }
    let mut out = vec![head, levels];
    if !acts.is_empty() {
        out.push(format!("Can: {}", acts.join(", ")));
    }
    out
}

/// Draw the team selection screen **[eng]** (Game.exe sends the team across the camp's river
/// instead: `Zone_de_deployement`, TEXT 0xf4364 [1]); returns the clickable parts. `scroll` is the
/// first visible portrait row (clamped here); the scroll hits appear only when they can move.
#[allow(clippy::too_many_arguments)]
pub fn draw_team_select<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    c: &Campaign,
    notice: Option<&str>,
    mouse: (f32, f32),
    scroll: usize,
) -> Result<Vec<Hit<TeamHit>>> {
    let view = canvas.output_size()?;
    let mut hits = Vec::new();
    canvas.set_blend_mode(BlendMode::Blend);
    canvas.set_draw_color(Color::RGBA(0, 0, 0, 150));
    canvas.fill_rect(FRect::new(0.0, 0.0, view.0 as f32, view.1 as f32))?;
    let w = sys.pic(0xa2).map_or(520, |p| p.width as i32).max(520).min(view.0 as i32 - 16);
    let h = 640.min(view.1 as i32 - 16);
    let (x, y) = ((view.0 as i32 - w) / 2, (view.1 as i32 - h) / 2);
    if tex.draw_vertical_parchment(canvas, sys, 0xa2, x, y, h as u32)?.is_none() {
        canvas.set_draw_color(Color::RGBA(196, 168, 112, 240));
        canvas.fill_rect(FRect::new(x as f32, y as f32, w as f32, h as f32))?;
    }
    let title_font = sys.font("MissionTitle").or_else(|| sys.font("MenuButtonEnabled"));
    let body_font = sys.font("PopupScroll").or_else(|| sys.font("ActiveShortBriefing"));
    let small_font = sys.font("Tooltips").or(body_font);
    let (inner_x, inner_w) = (x + 40, w - 80);
    // Text stays inside the parchment's painted area.
    let (text_x, text_w) = (x + 52, w - 104);
    let mut cy = y + 24;
    let chosen = c.chosen.as_deref().and_then(|id| c.missions.iter().position(|m| m.id == id));
    let sending = c.sending_men.then(|| c.active_strategic()).flatten();
    if let (Some(f), Some(i)) = (title_font, chosen.or(sending)) {
        let t = mission_title(sys, c, i).0;
        let tw = f.measure_line(&t);
        tr.draw_line(canvas, f, &t, x + (w - tw) / 2, cy)?;
        cy += f.height as i32 + 4;
    }
    let mut hover_lines: Vec<String> = Vec::new();
    if let (Some(f), Some(i)) = (body_font, sending) {
        let per = i32::from(c.missions[i].strategy.men_per_coat);
        for s in [menu_text(sys, 241).to_string(), format!("{}  ({})", fmt_i(menu_text(sys, 242), per), c.team.len())] {
            let tw = f.measure_line(&s);
            tr.draw_line(canvas, f, &s, x + (w - tw) / 2, cy)?;
            cy += f.height as i32 + 4;
        }
        cy += 4;
    } else if let Some(f) = body_font {
        let s = format!("{}: {} of {} places taken", menu_text(sys, 299), c.team.len(), MAX_TEAM);
        let tw = f.measure_line(&s);
        tr.draw_line(canvas, f, &s, x + (w - tw) / 2, cy)?;
        cy += f.height as i32 + 6;
    }
    // Requirement icons, the camp widget's assets (`FUN_005db920`) [bin; layout eng].
    if sending.is_none() {
        let reqs = team_requirements(c);
        if !reqs.is_empty() {
            let label = "Needed:";
            let lw = small_font.map_or(0, |f| f.measure_line(label));
            let step = 46;
            let total = lw + 8 + reqs.len() as i32 * step;
            let mut rx = x + (w - total) / 2;
            if let Some(f) = small_font {
                tr.draw_line(canvas, f, label, rx, cy + (50 - f.height as i32) / 2)?;
            }
            rx += lw + 8;
            for (r, met) in &reqs {
                let (id, frame) = match *r {
                    Requirement::Pc(p) => (0xf2, required_portrait_frame(p)),
                    Requirement::Skill(s) => (PICC_ACTION_ICONS, skill_icon_frame(s)),
                };
                if !draw_picc(canvas, tex, sys, id, frame, rx, cy)? {
                    canvas.set_draw_color(Color::RGB(90, 120, 60));
                    canvas.fill_rect(FRect::new(rx as f32, cy as f32, 40.0, 50.0))?;
                }
                if *met {
                    // "You will only be able to start once all these icons have been greyed out" (TEXT 0xf4364 [3]).
                    canvas.set_draw_color(Color::RGBA(60, 60, 60, 120));
                    canvas.fill_rect(FRect::new(rx as f32, cy as f32, 40.0, 50.0))?;
                }
                draw_picc(canvas, tex, sys, 0x8e, if *met { 0 } else { 1 }, rx + 28, cy + 38)?;
                let rr = FRect::new(rx as f32, cy as f32, 40.0, 50.0);
                if inside(&rr, mouse.0, mouse.1) {
                    hover_lines = vec![
                        requirement_text(c, *r, *met),
                        match r {
                            Requirement::Pc(_) => menu_text(sys, 301).to_string(),
                            Requirement::Skill(_) => menu_text(sys, 302).to_string(),
                        },
                    ];
                }
                rx += step;
            }
            cy += 50 + 6;
        }
    }
    // Buttons and the two message lines above them stay put; the grid scrolls between.
    let send = FRect::new((x + 55) as f32, (y + h - 106) as f32, (w - 110) as f32, 30.0);
    let back = FRect::new((x + 55) as f32, (y + h - 70) as f32, (w - 110) as f32, 30.0);
    let lh = body_font.map_or(16, |f| f.height as i32 + 2);
    let sh = small_font.map_or(14, |f| f.height as i32 + 1);
    let msg_lines = 3;
    let msg_y = send.y as i32 - 6 - msg_lines * lh;
    // "Auto-assign camp jobs" checkbox above the message lines (not when swapping men for coats).
    let check_h = if sending.is_none() { lh.max(16) + 4 } else { 0 };
    let grid_top = cy;
    let grid_bottom = msg_y - 6 - check_h;
    if sending.is_none() {
        let label = "Auto-assign camp jobs to those who stay";
        let box_y = msg_y - check_h + (check_h - 14) / 2 - 2;
        let bx = text_x;
        let lw = body_font.map_or(200, |f| f.measure_line(label));
        let area = FRect::new(bx as f32 - 2.0, (msg_y - check_h - 2) as f32, (20 + lw + 4) as f32, check_h as f32);
        let hover = inside(&area, mouse.0, mouse.1);
        let b = FRect::new(bx as f32, box_y as f32, 14.0, 14.0);
        canvas.set_draw_color(if hover { Color::RGBA(250, 235, 190, 230) } else { Color::RGBA(235, 215, 165, 200) });
        canvas.fill_rect(b)?;
        canvas.set_draw_color(Color::RGB(70, 45, 20));
        canvas.draw_rect(b)?;
        if c.auto_jobs {
            // A drawn tick (two strokes), crisp at any UI scale.
            for d in 0..2 {
                let d = d as f32;
                canvas.draw_line((b.x + 3.0, b.y + 7.0 + d), (b.x + 6.0, b.y + 10.0 + d))?;
                canvas.draw_line((b.x + 6.0, b.y + 10.0 + d), (b.x + 11.0, b.y + 3.0 + d))?;
            }
        }
        if let Some(f) = body_font {
            tr.draw_line(canvas, f, label, bx + 20, box_y + (14 - f.height as i32) / 2)?;
        }
        if hover {
            hover_lines = vec![
                "When the team leaves, band members who stay and are not standing in a workplace get a job:".to_string(),
                "wounded to the infirmary, the strongest to training, the others to the emptiest reserves.".to_string(),
            ];
        }
        hits.push(Hit { rect: area, action: TeamHit::AutoJobs });
    }
    // Portrait grid **[eng]**: as many 3+ columns as fit, scrolling rows.
    let cols = ((inner_w - 24) / 128).clamp(3, 4);
    let cw = (inner_w - 24) / cols;
    let ch = team_cell_height(lh, sh);
    let n = c.band.len() as i32;
    let total_rows = (n + cols - 1) / cols;
    let visible_rows = ((grid_bottom - grid_top) / ch).max(1);
    let max_scroll = (total_rows - visible_rows).max(0) as usize;
    let scroll = scroll.min(max_scroll);
    let gx = inner_x + (inner_w - 24 - cols * cw) / 2;
    for (cell, b) in team_display(c).into_iter().enumerate() {
        let m = &c.band[b];
        let (col, row) = (cell as i32 % cols, cell as i32 / cols - scroll as i32);
        if row < 0 || row >= visible_rows {
            continue;
        }
        let (px, py) = (gx + col * cw + (cw - TEAM_PORTRAIT.0) / 2, grid_top + row * ch);
        let r = FRect::new(px as f32, py as f32, TEAM_PORTRAIT.0 as f32, TEAM_PORTRAIT.1 as f32);
        let in_team = c.team.contains(&b);
        let hover = inside(&r, mouse.0, mouse.1);
        let state = if in_team { WidgetState::Pressed } else if hover { WidgetState::Hover } else { WidgetState::Normal };
        let (bttn, _, name) = hero_portrait_spec(m.rhs());
        if tex.draw_bttn(canvas, sys, bttn, state, px, py)?.is_none() {
            canvas.set_draw_color(Color::RGB(90, 70, 40));
            canvas.fill_rect(r)?;
        }
        if m.state == MemberState::Wounded {
            canvas.set_draw_color(Color::RGBA(160, 0, 0, 70));
            canvas.fill_rect(r)?;
        }
        if in_team {
            canvas.set_draw_color(Color::RGB(250, 210, 60));
            canvas.draw_rect(FRect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0))?;
            canvas.draw_rect(FRect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0))?;
            draw_picc(canvas, tex, sys, 0x8e, 0, px + TEAM_PORTRAIT.0 - 14, py + 2)?;
        }
        // Health bar under the portrait (red when wounded).
        let hb = FRect::new(px as f32, (py + TEAM_PORTRAIT.1 + 2) as f32, TEAM_PORTRAIT.0 as f32, 4.0);
        canvas.set_draw_color(Color::RGBA(40, 25, 10, 200));
        canvas.fill_rect(hb)?;
        canvas.set_draw_color(if m.health >= 100 { Color::RGB(70, 170, 60) } else { Color::RGB(200, 50, 30) });
        canvas.fill_rect(FRect::new(hb.x, hb.y, hb.w * f32::from(m.health.min(100)) / 100.0, hb.h))?;
        let mut ty = py + TEAM_PORTRAIT.1 + 7;
        if let Some(f) = body_font {
            let label = if c.member_required(b) { format!("{name} *") } else { name.to_string() };
            let tw = f.measure_line(&label);
            tr.draw_line(canvas, f, &label, px + (TEAM_PORTRAIT.0 - tw) / 2, ty)?;
            ty += lh;
        }
        if let Some(f) = small_font {
            // Experience levels (`[combat, archery]`, `0x51d4e0`) **[eng: Game.exe shows none]**.
            let mut lv = format!("Fight {}", m.exp[0]);
            if c.member_can_archery(b) {
                lv.push_str(&format!("  Bow {}", m.exp[1]));
            }
            if m.state == MemberState::Wounded {
                lv = format!("{}%  {lv}", m.health);
            }
            let tw = f.measure_line(&lv);
            tr.draw_line(canvas, f, &lv, px + (TEAM_PORTRAIT.0 - tw) / 2, ty)?;
        }
        let cell = FRect::new((gx + col * cw) as f32, py as f32, cw as f32, (ch - 4) as f32);
        if inside(&cell, mouse.0, mouse.1) {
            hover_lines = member_details(c, b);
        }
        hits.push(Hit { rect: cell, action: TeamHit::Member(b) });
    }
    // Scroll bar (arrows, track, thumb) and the wheel when the band overflows the grid.
    if max_scroll > 0 {
        let (aw, ah) = (22, 22);
        let ax = inner_x + inner_w - aw;
        let grid_h = visible_rows * ch - 4;
        let up = FRect::new(ax as f32, grid_top as f32, aw as f32, ah as f32);
        let down = FRect::new(ax as f32, (grid_top + grid_h - ah) as f32, aw as f32, ah as f32);
        let track = FRect::new(ax as f32 + 7.0, up.y + up.h + 3.0, 8.0, (grid_h - 2 * ah - 6) as f32);
        canvas.set_draw_color(Color::RGBA(70, 50, 25, 120));
        canvas.fill_rect(track)?;
        let thumb_h = (track.h * visible_rows as f32 / total_rows as f32).max(12.0);
        let thumb_y = track.y + (track.h - thumb_h) * scroll as f32 / max_scroll as f32;
        canvas.set_draw_color(Color::RGB(150, 100, 40));
        canvas.fill_rect(FRect::new(track.x, thumb_y, track.w, thumb_h))?;
        for (rect, enabled, hit) in [(up, scroll > 0, TeamHit::ScrollUp), (down, scroll < max_scroll, TeamHit::ScrollDown)] {
            arrow_button(canvas, rect, hit == TeamHit::ScrollUp, enabled, inside(&rect, mouse.0, mouse.1))?;
            if enabled {
                hits.push(Hit { rect, action: hit });
            }
        }
        if let Some(f) = small_font {
            let s = format!("{} more", n - ((scroll as i32 + visible_rows) * cols).min(n));
            if scroll < max_scroll {
                let tw = f.measure_line(&s);
                tr.draw_line(canvas, f, &s, inner_x + inner_w - tw, grid_top + grid_h + 1)?;
            }
        }
    }
    // Message lines: hover details, else the last refusal, else what is still missing.
    if let Some(f) = body_font {
        let lines: Vec<String> = if !hover_lines.is_empty() {
            hover_lines
        } else if let Some(n) = notice {
            vec![n.to_string()]
        } else if sending.is_some() {
            vec!["Click the Merry Men to swap for Coats of Arms.".to_string()]
        } else {
            vec![
                team_status_line(c),
                "Click a portrait to add or remove a character. * = must take part.".to_string(),
            ]
        };
        let mut ly = msg_y;
        let bottom = msg_y + msg_lines * lh;
        for l in lines {
            if ly + f.height as i32 > bottom {
                break;
            }
            ly = draw_panel_wrapped(canvas, tr, f, &l, text_x, ly, text_w, bottom, 2)?;
        }
    }
    match sending {
        Some(i) => {
            let per = usize::from(c.missions[i].strategy.men_per_coat).max(1);
            button(canvas, tr, sys, send, menu_text(sys, 325), mouse, c.team.len() >= per)?;
            button(canvas, tr, sys, back, menu_text(sys, 324), mouse, true)?;
        }
        None => {
            button(canvas, tr, sys, send, menu_text(sys, 298), mouse, c.team_complete())?;
            button(canvas, tr, sys, back, menu_text(sys, 300), mouse, true)?;
        }
    }
    hits.push(Hit { rect: send, action: TeamHit::Send });
    hits.push(Hit { rect: back, action: TeamHit::Back });
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_display_keeps_band_indices_and_stable_ties() {
        use crate::campaign::Member;
        let mut c = Campaign::new(vec![], 1);
        c.band = [7, 2, 8, 0, 7].map(Member::new).to_vec();
        c.band[0].exp = [1, 10];
        c.band[2].exp = [20, 0];
        c.band[4].exp = [10, 0];
        for team in [vec![], vec![4, 3]] {
            c.team = team;
            assert_eq!(team_display(&c), [1, 3, 2, 0, 4]);
        }
    }

    #[test]
    fn banners_follow_the_strategic_level() {
        assert!(banner_towns(None).is_empty());
        assert_eq!(banner_towns(Some(2)), vec![5]);
        assert_eq!(banner_towns(Some(9)), vec![5, 6, 4, 9, 7]);
        // Every location but 0 and Sherwood has a map slot.
        assert!(SLOTS.iter().enumerate().all(|(i, s)| s.is_some() == !matches!(i, 0 | 8)));
    }

    #[test]
    fn info_panel_stays_inside_the_viewport() {
        for height in [480, 600, 720, 1080] {
            let view = (1280, height);
            let panel = info_panel(view, map_origin(view));
            assert!(panel.y >= 0.0);
            assert!(panel.y + panel.h <= height as f32 - 8.0);
        }
    }

    #[test]
    fn strategic_panel_includes_return_to_sherwood_button() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut canvas = Canvas::from_surface(
            sdl3::surface::Surface::new(1280, 720, sdl3::pixels::PixelFormat::RGBA32).unwrap(),
        )
        .unwrap();
        let creator = canvas.texture_creator();
        let mut tex = UiTextures::new(&creator);
        let mut tr = TextRenderer::new(&creator);

        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;
        c.done.extend(["HA", "SA", "EZ", "HB", "SB", "HC", "SC", "HD", "HE", "SD", "HF"].map(String::from));
        c.level = Some(3);
        c.refresh();
        let db = c.active_strategic().expect("DB active at level 3");
        let hits = draw_campaign_map(&mut canvas, &mut tex, &mut tr, &sys, &c, Some(db), true, None, (0.0, 0.0), 0).unwrap();
        assert!(hits.iter().any(|h| h.action == MapHit::Camp), "expected Return to Sherwood button on Defence panel");
        let hits_no_camp = draw_campaign_map(&mut canvas, &mut tex, &mut tr, &sys, &c, Some(db), false, None, (0.0, 0.0), 0).unwrap();
        assert!(!hits_no_camp.iter().any(|h| h.action == MapHit::Camp));

        c.done.insert("DB".into());
        c.level = Some(4);
        c.refresh();
        let ab = c.active_strategic().expect("AB active at level 4");
        let hits_attack = draw_campaign_map(&mut canvas, &mut tex, &mut tr, &sys, &c, Some(ab), true, None, (0.0, 0.0), 0).unwrap();
        assert!(hits_attack.iter().any(|h| h.action == MapHit::Camp), "expected Return to Sherwood button on Attack panel");
        assert!(hits_attack.iter().any(|h| h.action == MapHit::SelectTeam));
    }

    #[test]
    fn army_overlays_follow_strategic_level_and_require_strategic_mark() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;

        // Every army-arrow PIC 0xe3..0xec exists in DEFAULT.RES and fits inside the 629x480 map.
        let sys = TextSystem::load(&gd).unwrap();
        for ov in ARMY_OVERLAYS {
            let pic = sys.pic(ov.pic).unwrap_or_else(|| panic!("missing PIC {:#x}", ov.pic));
            assert!(
                ov.pos.0 + pic.width as i32 <= MAP_SIZE.0 && ov.pos.1 + pic.height as i32 <= MAP_SIZE.1,
                "PIC {:#x} at {:?} ({}x{}) overflows map",
                ov.pic,
                ov.pos,
                pic.width,
                pic.height
            );
        }

        // Level None, 0, and 9 never display an army arrow (FUN_00527a70 / FUN_00527cc0).
        c.level = None;
        assert_eq!(active_army_overlay(&c, &c.map_marks()), None);
        c.level = Some(0);
        assert_eq!(active_army_overlay(&c, &c.map_marks()), None);
        c.level = Some(9);
        assert_eq!(active_army_overlay(&c, &c.map_marks()), None);

        // Level 3 with DB (Defence of Lincoln, loc 6) offered shows PIC 0xe5 at (255, 26).
        c.done.extend(["HA", "SA", "EZ", "HB", "SB", "HC", "SC", "HD", "HE", "SD", "HF"].map(String::from));
        c.level = Some(3);
        c.refresh();
        let marks = c.map_marks();
        let ov3 = active_army_overlay(&c, &marks).expect("level 3 DB should show army overlay 0xe5");
        assert_eq!(ov3, ARMY_OVERLAYS[3]);
        assert_eq!((ov3.pic, ov3.pos, ov3.location), (0xe5, (255, 26), 6));

        // In ambush view (tactical marks only), no army arrow is shown.
        assert_eq!(active_army_overlay(&c, &c.tactical_marks()), None);

        // Level 4 with AB (Attack on Derby, loc 4) offered shows PIC 0xe6 at (141, 322).
        c.done.insert("DB".into());
        c.level = Some(4);
        c.refresh();
        let ov4 = active_army_overlay(&c, &c.map_marks()).expect("level 4 AB should show army overlay 0xe6");
        assert_eq!((ov4.pic, ov4.pos, ov4.location), (0xe6, (141, 322), 4));

        // Headless pixel check: drawing level 3 with DB draws PIC 0xe5 onto the map.
        let render = |camp: &Campaign| -> Vec<u8> {
            let mut canvas = Canvas::from_surface(
                sdl3::surface::Surface::new(1280, 720, sdl3::pixels::PixelFormat::RGBA32).unwrap(),
            )
            .unwrap();
            let creator = canvas.texture_creator();
            let mut tex = UiTextures::new(&creator);
            let mut tr = TextRenderer::new(&creator);
            draw_campaign_map(&mut canvas, &mut tex, &mut tr, &sys, camp, None, true, Some(true), (0.0, 0.0), 0).unwrap();
            let shot = canvas.read_pixels(None).unwrap().convert_format(sdl3::pixels::PixelFormat::RGBA32).unwrap();
            let (w, h, pitch) = (shot.width() as usize, shot.height() as usize, shot.pitch() as usize);
            shot.with_lock(|px| (0..h).flat_map(|y| px[y * pitch..y * pitch + w * 4].to_vec()).collect())
        };
        let with_arrow = render(&c);
        c.level = None;
        let without_arrow = render(&c);
        assert_ne!(with_arrow, without_arrow, "army overlay / banners should render onto the map");
    }

    #[test]
    fn mission_descriptions_wrap_within_campaign_panel_bounds() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let c = Campaign::load(&gd, 1).unwrap();
        let body_font = sys.font("ActiveShortBriefing").or_else(|| sys.font("PopupScroll")).unwrap();
        let panel = info_panel((1280, 720), map_origin((1280, 720)));
        let max_w = panel.w as i32 - 28;
        let max_h = 80;

        for i in 0..c.missions.len() {
            let (_title, body) = mission_title(&sys, &c, i);
            let lines = wrap_panel_lines(body_font, &body, max_w, max_h, 1);
            for line in &lines {
                assert!(
                    body_font.measure_line(line) <= max_w,
                    "mission {} line {:?} exceeded {max_w}px",
                    c.missions[i].id,
                    line
                );
            }
            assert!(
                crate::text::layout::block_height(body_font, lines.len(), 1) <= max_h,
                "mission {} wrapped lines exceeded {max_h}px",
                c.missions[i].id
            );
        }

        // Long synthetic text triggers vertical truncation with "..." still within max_w.
        let long = "Robin Hood and his Merry Men ride across Sherwood Forest toward Nottingham Castle. ".repeat(12);
        let clipped = wrap_panel_lines(body_font, &long, max_w, (body_font.height as i32) * 2 + 1, 1);
        assert_eq!(clipped.len(), 2);
        assert!(clipped[1].ends_with("..."), "expected ellipsis on clipped line, got {:?}", clipped[1]);
        for line in &clipped {
            assert!(body_font.measure_line(line) <= max_w);
        }
    }
}
