//! Campaign map and team selection screens (round 8, `notes/campaign.md`).
//!
//! The map is `RHMenuCampaignMap.cpp` (constructor `FUN_00525de0`, open `FUN_00527d20`): the
//! parchment `PIC 0x7b` (629×480) with one button slot per location id 1..9 (8 = Sherwood has
//! none). An offered mission shows its location button (forest crossroads `BTTN 0x82..0x84`, towns
//! `BTTN 0x7d..0x81`, `FUN_00527c00`) and a shield marker (`PIC 0xee` forest / `0xef` town) that
//! blinks on the mission's last turn (slot +0x9a). Richard's banner `PIC 0xe1` flies over the towns
//! the strategic level has won (`FUN_00527ae0`: level 1–2 Leicester, 3–4 + Lincoln, 5–6 + Derby,
//! 7–8 + York, 9 + Nottingham). All positions below are the constructor's, relative to the map.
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

use crate::campaign::{Campaign, LOCATION_NAMES, MAX_TEAM, MapMark, MemberState, MissionType, pc_profile};
use crate::formats::bfn::BitmapFont as Font;
use crate::text::{TextRenderer, TextSystem};
use crate::ui::assets::menu_text;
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
    canvas.set_draw_color(Color::RGB(230, 200, 120));
    canvas.draw_rect(r)?;
    if let Some(f) = sys.font("MenuButtonEnabled").or_else(|| sys.font("PopupScroll")) {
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
    for town in banner_towns(c.level) {
        if let Some((bx, by)) = SLOTS[town as usize].and_then(|s| s.banner_pos) {
            tex.draw_pic(canvas, sys, BANNER_PIC, ox + bx, oy + by)?;
        }
    }
    let marks: Vec<MapMark> = if c.ambush_view { c.tactical_marks() } else { c.map_marks() };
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
    // Info panel under the map.
    let panel = info_panel(view, (ox, oy));
    canvas.set_draw_color(Color::RGBA(40, 28, 14, 225));
    canvas.fill_rect(panel)?;
    canvas.set_draw_color(Color::RGB(200, 160, 90));
    canvas.draw_rect(panel)?;
    let title_font = sys.font("MissionTitle").or_else(|| sys.font("MenuButtonEnabled"));
    let body_font = sys.font("ActiveShortBriefing").or_else(|| sys.font("PopupScroll"));
    let (px, mut py) = (panel.x as i32 + 14, panel.y as i32 + 8);
    let bw = 190.0f32;
    let by = panel.y + panel.h - 38.0;
    // The purse, top right ([244]).
    if let Some(f) = body_font {
        let money = fmt_i(menu_text(sys, 244), c.money);
        let w = f.measure_line(&money);
        tr.draw_line(canvas, f, &money, (panel.x + panel.w) as i32 - 14 - w, py)?;
    }
    let strategic = pick.filter(|&i| !c.ambush_view && c.active_strategic() == Some(i));
    match pick.filter(|i| marks.iter().any(|m| m.mission == *i)) {
        Some(i) if strategic.is_some() => {
            let m = &c.missions[i];
            let (title, _) = mission_title(sys, c, i);
            if let Some(f) = title_font {
                tr.draw_line(canvas, f, &title, px, py)?;
                py += f.height as i32 + 4;
            }
            if let Some(f) = body_font {
                let age = c.age.get(&m.id).copied().unwrap_or(0);
                let left = m.lifetime.saturating_sub(age);
                let line = format!("{} - {}  ({left} turn(s) left)", kind_label(m.kind), LOCATION_NAMES.get(m.location_id as usize).copied().unwrap_or("?"));
                tr.draw_line(canvas, f, &line, px, py)?;
                py += f.height as i32 + 6;
            }
            // Coat-of-arms boxes.
            let st = m.strategy;
            let (bx, bs) = (px, 22);
            let hovered = blazon_boxes(canvas, (bx, py), bs, st.goal, st.reserve, c.blazons, mouse)?;
            py += bs + 6;
            if let Some(f) = body_font {
                if let Some(k) = hovered {
                    let t = if (k as i32) < c.blazons { 322 } else if k >= st.goal.saturating_sub(st.reserve) { 321 } else { 320 };
                    tr.draw_line(canvas, f, menu_text(sys, t), bx + i32::from(st.goal) * (bs + 4) + 10, py - bs - 6 + (bs - f.height as i32) / 2)?;
                }
                let lines = [
                    fmt_i(menu_text(sys, 240), c.coat_price(i)),
                    format!("{}  ({}: {})", fmt_i(menu_text(sys, 242), i32::from(st.men_per_coat)), menu_text(sys, 99), c.merry_men()),
                ];
                for l in lines {
                    tr.draw_line(canvas, f, &l, px, py)?;
                    py += f.height as i32 + 2;
                }
                status_lines(canvas, tr, sys, f, c, px, py)?;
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
                tr.draw_line(canvas, f, &title, px, py)?;
                py += f.height as i32 + 4;
            }
            if let Some(f) = body_font {
                let mut line = format!("{} - {}", kind_label(m.kind), LOCATION_NAMES.get(m.location_id as usize).copied().unwrap_or("?"));
                if mk.is_some_and(|k| k.last_turn) {
                    line.push_str("  (last chance!)");
                }
                let req: Vec<&str> = m.pcs.iter().filter_map(|&p| pc_profile(p)).collect();
                if !req.is_empty() {
                    line.push_str(&format!("  Required: {}", req.join(", ")));
                }
                if !m.required_skills.is_empty() {
                    let skills = m.required_skills.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
                    line.push_str(&format!("  Skills: {skills}"));
                }
                tr.draw_line(canvas, f, &line, px, py)?;
                py += f.height as i32 + 6;
                py = status_lines(canvas, tr, sys, f, c, px, py)?;
                let h = (by as i32 - 6 - py).max(0) as u32;
                tr.draw_wrapped(canvas, f, &text.replace('\n', " "), (px, py, panel.w as u32 - 28, h), 1)?;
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
                tr.draw_line(canvas, f, msg, px, py)?;
                py += f.height as i32 + 6;
                status_lines(canvas, tr, sys, f, c, px, py)?;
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
fn status_lines<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    f: &Font,
    c: &Campaign,
    x: i32,
    mut y: i32,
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
        tr.draw_line(canvas, f, &l, x, y)?;
        y += f.height as i32 + 2;
    }
    Ok(y)
}

/// Draw the team selection screen; returns the clickable parts.
#[allow(clippy::too_many_arguments)]
pub fn draw_team_select<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    c: &Campaign,
    notice: Option<&str>,
    mouse: (f32, f32),
) -> Result<Vec<Hit<TeamHit>>> {
    let view = canvas.output_size()?;
    let mut hits = Vec::new();
    canvas.set_blend_mode(BlendMode::Blend);
    canvas.set_draw_color(Color::RGBA(0, 0, 0, 150));
    canvas.fill_rect(FRect::new(0.0, 0.0, view.0 as f32, view.1 as f32))?;
    let w = sys.pic(0xa2).map_or(520, |p| p.width as i32).min(view.0 as i32 - 16);
    let h = 470.min(view.1 as i32 - 20);
    let (x, y) = ((view.0 as i32 - w) / 2, (view.1 as i32 - h) / 2);
    if tex.draw_vertical_parchment(canvas, sys, 0xa2, x, y, h as u32)?.is_none() {
        canvas.set_draw_color(Color::RGBA(196, 168, 112, 240));
        canvas.fill_rect(FRect::new(x as f32, y as f32, w as f32, h as f32))?;
    }
    let title_font = sys.font("MissionTitle").or_else(|| sys.font("MenuButtonEnabled"));
    let body_font = sys.font("PopupScroll").or_else(|| sys.font("ActiveShortBriefing"));
    let mut cy = y + 26;
    let chosen = c.chosen.as_deref().and_then(|id| c.missions.iter().position(|m| m.id == id));
    let sending = c.sending_men.then(|| c.active_strategic()).flatten();
    if let (Some(f), Some(i)) = (title_font, chosen.or(sending)) {
        let t = mission_title(sys, c, i).0;
        let tw = f.measure_line(&t);
        tr.draw_line(canvas, f, &t, x + (w - tw) / 2, cy)?;
        cy += f.height as i32 + 6;
    }
    let required = c.required();
    if let (Some(f), Some(i)) = (body_font, sending) {
        let per = i32::from(c.missions[i].strategy.men_per_coat);
        for s in [menu_text(sys, 241).to_string(), format!("{}  ({})", fmt_i(menu_text(sys, 242), per), c.team.len())] {
            let tw = f.measure_line(&s);
            tr.draw_line(canvas, f, &s, x + (w - tw) / 2, cy)?;
            cy += f.height as i32 + 4;
        }
        cy += 6;
    } else if let Some(f) = body_font {
        let s = format!("{}  ({} / {})", menu_text(sys, 299), c.team.len(), MAX_TEAM);
        let tw = f.measure_line(&s);
        tr.draw_line(canvas, f, &s, x + (w - tw) / 2, cy)?;
        cy += f.height as i32 + 10;
    }
    // Portrait grid: 112×50 + name, 3 per row (more for a big band) **[eng]**.
    let cols = ((c.band.len() as i32 + 3) / 4).clamp(3, ((w - 16) / 120).max(3));
    let (cw, ch) = ((w - 16) / cols, 74);
    let gx = x + (w - cols * cw) / 2;
    for (b, m) in c.band.iter().enumerate() {
        let (col, row) = (b as i32 % cols, b as i32 / cols);
        let (px, py) = (gx + col * cw + (cw - 112) / 2, cy + row * ch);
        let r = FRect::new(px as f32, py as f32, 112.0, 50.0);
        let in_team = c.team.contains(&b);
        let state = if in_team { WidgetState::Pressed } else if inside(&r, mouse.0, mouse.1) { WidgetState::Hover } else { WidgetState::Normal };
        let (bttn, _, name) = hero_portrait_spec(m.rhs());
        if tex.draw_bttn(canvas, sys, bttn, state, px, py)?.is_none() {
            canvas.set_draw_color(Color::RGB(90, 70, 40));
            canvas.fill_rect(r)?;
        }
        if in_team {
            canvas.set_draw_color(Color::RGB(250, 210, 60));
            canvas.draw_rect(FRect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0))?;
            canvas.draw_rect(FRect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0))?;
        }
        if m.state == MemberState::Wounded {
            canvas.set_draw_color(Color::RGBA(160, 0, 0, 90));
            canvas.fill_rect(r)?;
        }
        if let Some(f) = body_font {
            let req = required.iter().any(|&p| p == m.profile || (p <= 1 && m.profile <= 1));
            let label = match (req, m.state) {
                (true, _) => format!("{name} *"),
                (false, MemberState::Wounded) => format!("{name} (wounded)"),
                _ => name.to_string(),
            };
            let tw = f.measure_line(&label);
            tr.draw_line(canvas, f, &label, px + (112 - tw) / 2, py + 52)?;
        }
        hits.push(Hit { rect: r, action: TeamHit::Member(b) });
    }
    if let (Some(f), Some(n)) = (body_font, notice) {
        let tw = f.measure_line(n);
        tr.draw_line(canvas, f, n, x + (w - tw) / 2, y + h - 136)?;
    }
    if let Some(f) = body_font {
        let missing = c.missing_skills();
        if !missing.is_empty() {
            let s = format!(
                "Missing skills: {}",
                missing.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
            );
            tr.draw_line(canvas, f, &s, x + 24, y + h - 164)?;
        }
    }
    let bw = (w - 110) as f32;
    let send = FRect::new((x + 55) as f32, (y + h - 112) as f32, bw, 30.0);
    let back = FRect::new((x + 55) as f32, (y + h - 76) as f32, bw, 30.0);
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
        let hits = draw_campaign_map(&mut canvas, &mut tex, &mut tr, &sys, &c, Some(db), true, (0.0, 0.0), 0).unwrap();
        assert!(hits.iter().any(|h| h.action == MapHit::Camp), "expected Return to Sherwood button on Defence panel");
        let hits_no_camp = draw_campaign_map(&mut canvas, &mut tex, &mut tr, &sys, &c, Some(db), false, (0.0, 0.0), 0).unwrap();
        assert!(!hits_no_camp.iter().any(|h| h.action == MapHit::Camp));

        c.done.insert("DB".into());
        c.level = Some(4);
        c.refresh();
        let ab = c.active_strategic().expect("AB active at level 4");
        let hits_attack = draw_campaign_map(&mut canvas, &mut tex, &mut tr, &sys, &c, Some(ab), true, (0.0, 0.0), 0).unwrap();
        assert!(hits_attack.iter().any(|h| h.action == MapHit::Camp), "expected Return to Sherwood button on Attack panel");
        assert!(hits_attack.iter().any(|h| h.action == MapHit::SelectTeam));
    }
}
