//! RHMenuCampaignMap.cpp (FUN_00525de0 constructor, FUN_00527d20 open). Positions relative
//! to PIC 0x7b. Locations 1..9 except Sherwood 8 (FUN_00527c00), last turn FUN_00527c00.
//! Won towns FUN_00527ae0. Army arrows +0x1a74 (FUN_00527a70 / FUN_00527cc0)
//! require an offered Attack or Defence at the corresponding town.
//! Select team 0x5358d0 sets +0x57, return to camp 0x535910 clears it. Team panel [eng]
//! replaces the HQ deployment zone (Level.res TEXT 0xf443b [298]–[303]).
//! Strategic missions FUN_00534770 distinguish mission-only coats (+0x6a) from those
//! available via purchase 0x146, exchange 0x145 or ambush 0x147. The purse is the mission
//! table's renown (+0x40/+0x44). Missing BlazonBar drawn locally [eng].

use super::assets::{PICC_ACTION_ICONS, RectI, WidgetState, bttn_size, format_text, menu_text};
use super::hud::{hero_portrait, pc_name};
use super::paint::{Rgba, Ui};
use crate::campaign::{
    Campaign, LOCATION_NAMES, MapMark, MemberState, MissionType, pc_display_name, required_portrait_frame, skill_icon_frame,
    skill_name,
};
use crate::formats::bfn::BitmapFont as Font;
use crate::game::{NOTICE_EMPTY, PanelButton, briefing_text};
use crate::text::TextSystem;
use anyhow::Result;
use sdl3::render::{FPoint, FRect, RenderTarget};

/// Map picture (`DEFAULT.RES PIC 0x7b`).
const MAP_PIC: u32 = 0x7b;
const MAP_SIZE: (i32, i32) = (629, 480);

const GOLD: Rgba = (230, 200, 120, 255);
const YELLOW: Rgba = (255, 224, 72, 255);
const DARK_EDGE: Rgba = (28, 16, 6, 245);
const HOVER_EDGE: Rgba = (36, 22, 8, 220);

/// Marker shield scale when hovered (not selected) **[eng]**.
const HOVER_MARKER_SCALE: f32 = 1.16;

/// Gentle pulse factor in `[-1.0, 1.0]` for the selected mission cue **[eng]**.
fn selection_pulse(tick: u64) -> f32 {
    (tick as f32 * 0.16).sin()
}

/// Enlarged, gently pulsing shield scale for the selected mission **[eng]**.
pub fn selected_marker_scale(tick: u64) -> f32 {
    1.45 + 0.08 * selection_pulse(tick)
}

/// One location of the map: button and position, marker and position, position of Richard's banner.
#[derive(Debug, Clone, Copy)]
struct MapSlot {
    bttn: u32,
    at: (i32, i32),
    marker: (u32, i32, i32),
    banner: Option<(i32, i32)>,
}

/// Slot of a location id; 0 and 8 have none (`FUN_00527d20` skips them).
fn slot(location: u32) -> Option<MapSlot> {
    let (bttn, at, marker, banner) = match location {
        1 => (0x82, (214, 145), (0xee, 220, 178), None),
        2 => (0x83, (240, 298), (0xee, 246, 331), None),
        3 => (0x84, (349, 137), (0xee, 355, 170), None),
        4 => (0x80, (70, 198), (0xef, 102, 260), Some((109, 176))),
        5 => (0x81, (413, 339), (0xef, 443, 369), Some((452, 316))),
        6 => (0x7e, (427, 57), (0xef, 474, 106), Some((486, 33))),
        7 => (0x7f, (307, 238), (0xef, 349, 299), Some((319, 217))),
        9 => (0x7d, (126, 48), (0xef, 171, 89), Some((173, 33))),
        _ => return None,
    };
    Some(MapSlot { bttn, at, marker, banner })
}

/// Richard's banner `PIC 0xe1`.
const BANNER_PIC: u32 = 0xe1;

/// The army arrows of strategic levels `1..=8`: picture, position, and the town whose offered Attack
/// or Defence shows it (`+0x1a74`, stride `0xcc`, `FUN_00525de0` `0x526e93..0x52756c`). Levels 0 and 9
/// (`PIC 0xeb`, `0xec`) have no town in `FUN_00527cc0`.
const ARMY_OVERLAYS: [(u32, (i32, i32), u32); 8] = [
    (0xe3, (144, 173), 5), // Leicester
    (0xe4, (493, 159), 6), // Lincoln
    (0xe5, (255, 26), 6),
    (0xe6, (141, 322), 4), // Derby
    (0xe7, (65, 106), 4),
    (0xe8, (77, 24), 9), // York
    (0xe9, (250, 123), 9),
    (0xea, (179, 115), 7), // Nottingham
];

/// Picture and position of the army arrow shown with `marks` (`FUN_00527a70` + `FUN_00527cc0`).
fn active_army_overlay(c: &Campaign, marks: &[MapMark]) -> Option<(u32, (i32, i32))> {
    let (pic, at, town) = *ARMY_OVERLAYS.get(usize::from(c.level?).checked_sub(1)?)?;
    let offered = |mk: &MapMark| mk.location == town && c.missions.get(mk.mission).is_some_and(|m| m.kind.strategic());
    marks.iter().any(offered).then_some((pic, at))
}

/// Towns showing Richard's banner at strategic level `level` (`FUN_00527ae0`).
fn banner_towns(level: Option<u8>) -> &'static [u32] {
    let n = level.filter(|l| *l <= 9).map_or(0, |l| l.div_ceil(2));
    &[5, 6, 4, 9, 7][..n.into()]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapHit {
    /// An offered mission (index into `Campaign::missions`).
    Mission(usize),
    SelectTeam,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamHit {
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

pub type Hit<A> = PanelButton<A>;

/// The topmost part at `(x, y)`.
pub fn hit_test<A: Copy>(hits: &[Hit<A>], x: f32, y: f32) -> Option<A> {
    hits.iter().rev().find(|h| inside(h.rect, (x, y))).map(|h| h.action)
}

fn inside(r: FRect, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

fn map_origin(view: (i32, i32)) -> (i32, i32) {
    (((view.0 - MAP_SIZE.0) / 2).max(0), ((view.1 - MAP_SIZE.1 - 190) / 2).max(8))
}

fn info_panel(view: (i32, i32)) -> RectI {
    let (x, y) = map_origin(view);
    let y = (y + MAP_SIZE.1 + 6).min((view.1 - 8).max(0));
    RectI::new(x, y, MAP_SIZE.0, (view.1 - y - 8).clamp(0, 240))
}

/// Location button rect on a map drawn into `view`.
fn bttn_rect(sys: &TextSystem, view: (i32, i32), location: u32) -> Option<RectI> {
    let s = slot(location)?;
    let (x, y) = map_origin(view);
    let (w, h) = bttn_size(sys, s.bttn);
    Some(RectI::new(x + s.at.0, y + s.at.1, w, h))
}

/// Shield marker rect on a map drawn into `view`, scaled about its centre by `scale`.
pub fn marker_pic_rect(sys: &TextSystem, view: (i32, i32), location: u32, scale: f32) -> Option<RectI> {
    let s = slot(location)?;
    let (ox, oy) = map_origin(view);
    let img = sys.pic(s.marker.0)?;
    let (pw, ph) = (i32::from(img.width), i32::from(img.height));
    let (sw, sh) = ((pw as f32 * scale).round() as i32, (ph as f32 * scale).round() as i32);
    let cx = ox + s.marker.1 + pw / 2;
    let cy = oy + s.marker.2 + ph / 2;
    Some(RectI::new(cx - sw / 2, cy - sh / 2, sw, sh))
}

/// Full clickable rect of `location` on a map drawn into `view`: union of its button and shield
/// marker (forest shields hang below their crossroads arrow) **[eng]**.
pub fn mark_rect(sys: &TextSystem, view: (i32, i32), location: u32) -> Option<RectI> {
    let br = bttn_rect(sys, view, location)?;
    Some(marker_pic_rect(sys, view, location, 1.0).map_or(br, |mr| br.union(mr)))
}

/// Dark-edged gold frame so hover and selection stay readable on light parchment **[eng]**.
fn draw_location_frame<T: RenderTarget>(ui: &mut Ui<T>, bounds: RectI, picked: bool) -> Result<()> {
    let pad = if picked { 5 } else { 3 };
    let outline = bounds.shrink(-pad);
    if picked {
        ui.frame(outline.shrink(-1), DARK_EDGE)?;
        ui.frame(outline, YELLOW)?;
        ui.frame(outline.shrink(1), GOLD)?;
        ui.frame(outline.shrink(2), (28, 16, 6, 205))?;
    } else {
        ui.frame(outline.shrink(-1), HOVER_EDGE)?;
        ui.frame(outline, (242, 204, 96, 250))?;
        ui.frame(outline.shrink(1), (36, 22, 8, 165))?;
    }
    Ok(())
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

/// Fill and border of a button.
fn button_colours(enabled: bool, hover: bool) -> (Rgba, Rgba) {
    match (enabled, hover) {
        (false, _) => ((60, 50, 40, 200), (120, 105, 80, 255)),
        (true, true) => ((120, 80, 30, 235), GOLD),
        (true, false) => ((80, 52, 22, 225), GOLD),
    }
}

fn button<T: RenderTarget>(ui: &mut Ui<T>, r: FRect, label: &str, mouse: (f32, f32), enabled: bool) -> Result<()> {
    let (fill, border) = button_colours(enabled, inside(r, mouse));
    let font = ui.sys.font(if enabled { "MenuButtonEnabled" } else { "MenuButtonDisabled" });
    ui.box_button(r, label, font, fill, border)
}

/// Buttons side by side, each wide enough for its label, in as many rows as that takes; the last row ends at
/// `(left, bottom)`.
fn button_rows(font: &Font, labels: &[&str], (left, bottom): (i32, i32), width: i32) -> Vec<RectI> {
    const GAP: i32 = 8;
    const PAD: i32 = 20;
    let mut rows: Vec<Vec<i32>> = Vec::new();
    for l in labels {
        let w = font.measure_line(l) + PAD;
        match rows.last_mut() {
            Some(row) if row.iter().map(|x| x + GAP).sum::<i32>() + w <= width => row.push(w),
            _ => rows.push(vec![w]),
        }
    }
    let h = if rows.len() > 1 { 26 } else { 30 };
    let mut out = Vec::with_capacity(labels.len());
    for (k, row) in rows.iter().enumerate() {
        let y = bottom - h - (rows.len() - 1 - k) as i32 * (h + 5);
        let n = row.len() as i32;
        let spare = (width - row.iter().sum::<i32>() - (n - 1) * GAP).max(0) / n;
        let mut x = left;
        for w in row {
            out.push(RectI::new(x, y, w + spare, h));
            x += w + spare + GAP;
        }
    }
    out
}

/// Title and text of mission `i`.
fn mission_title(sys: &TextSystem, c: &Campaign, i: usize) -> (String, String) {
    let m = &c.missions[i];
    let Some((title, sub, body)) = briefing_text(sys, &m.file) else { return (m.name.clone(), String::new()) };
    let title = if title.is_empty() { m.name.clone() } else { title };
    (title, if sub.is_empty() { body } else { format!("{sub}\n{body}") })
}

/// Where running text goes: its left edge, width and lower limit; `y` moves down with each paragraph.
struct Column {
    x: i32,
    y: i32,
    w: i32,
    bottom: i32,
}

impl Column {
    fn draw<T: RenderTarget>(&mut self, ui: &mut Ui<T>, font: &Font, text: &str, line_gap: i32, after: i32) -> Result<()> {
        for line in ui.wrap(font, text, self.w, Some(((self.bottom - self.y).max(0), line_gap))).iter() {
            ui.text(font, line, self.x, self.y)?;
            self.y += font.height as i32 + line_gap;
        }
        self.y += after;
        Ok(())
    }
}

/// Draw the map with mission `pick` described under it; returns the clickable parts. `can_camp`: the
/// player may go back to Sherwood; `report`: there is a production report (`true` = unread).
pub fn draw_campaign_map<T: RenderTarget>(
    ui: &mut Ui<T>,
    c: &Campaign,
    pick: Option<usize>,
    can_camp: bool,
    report: Option<bool>,
    mouse: (f32, f32),
    tick: u64,
) -> Result<Vec<Hit<MapHit>>> {
    let sys = ui.sys;
    let view = ui.view();
    let (ox, oy) = map_origin(view);
    // One second each way (`0x527c57`, `0x528ad4`) [bin]; steady when reduced_flashes is on [eng].
    let steady = ui.tex.reduced_flashes;
    let blink = !steady && (tick / 25) % 2 == 1;
    let mut hits = Vec::new();
    ui.dim(170)?;
    ui.pic(MAP_PIC, ox, oy)?;
    let marks = if c.ambush_view { c.tactical_marks() } else { c.map_marks() };
    // Arrow, banners, buttons, markers: in the order of their registration (0x527e03..0x527e68).
    if let Some((pic, (x, y))) = active_army_overlay(c, &marks) {
        ui.pic(pic, ox + x, oy + y)?;
    }
    for (x, y) in banner_towns(c.level).iter().filter_map(|&town| slot(town)?.banner) {
        ui.pic(BANNER_PIC, ox + x, oy + y)?;
    }
    let pulse = if steady { 0.5 } else { selection_pulse(tick) };
    let pick_scale = if steady { 1.12 } else { selected_marker_scale(tick) };
    let glow_alpha = (220.0 + 28.0 * pulse).round() as u8;
    let shine_alpha = (135.0 + 30.0 * pulse).round() as u8;
    // Draw unselected markers first, then hovered, then selected so the active glow and enlarged
    // shield always sit cleanly on top.
    let mut ordered: Vec<(u8, &MapMark, MapSlot, RectI, bool, bool)> = Vec::with_capacity(marks.len());
    for mk in &marks {
        let (Some(s), Some(br)) = (slot(mk.location), bttn_rect(sys, view, mk.location)) else { continue };
        let picked = pick == Some(mk.mission);
        let base_mr = marker_pic_rect(sys, view, mk.location, if picked { pick_scale } else { 1.0 });
        let test_rect = base_mr.map_or(br, |mr| br.union(mr));
        let hover = test_rect.contains(mouse.0, mouse.1);
        let priority = if picked { 2 } else if hover { 1 } else { 0 };
        ordered.push((priority, mk, s, br, picked, hover));
    }
    ordered.sort_by_key(|(priority, ..)| *priority);
    for (_, mk, s, br, picked, hover) in ordered {
        let m_scale = if picked { pick_scale } else if hover { HOVER_MARKER_SCALE } else { 1.0 };
        let drawn_mr = marker_pic_rect(sys, view, mk.location, m_scale);
        let bounds = drawn_mr.map_or(br, |mr| br.union(mr));
        // On the last turn of an offer the town lights up every other second (`0x527c68`, `0x528bfc`) [bin].
        let bttn_state = WidgetState::of(picked || hover || (mk.last_turn && blink), picked);
        let town = ui.sys.remade() && s.banner.is_some();
        if town {
            let lit = mk.last_turn && blink;
            let shine = if picked { shine_alpha } else if hover || lit { 70 } else { 0 };
            ui.town(s.bttn, s.at, (br.x, br.y), shine)?;
        } else if picked {
            ui.bttn_glow(s.bttn, WidgetState::Pressed, br.x, br.y, 12, glow_alpha)?;
        } else if hover {
            ui.bttn_glow(s.bttn, WidgetState::Hover, br.x, br.y, 8, 155)?;
        }
        if !town {
            ui.bttn(s.bttn, bttn_state, br.x, br.y)?;
        }
        if town {
            // Lit above.
        } else if picked {
            ui.bttn_shine(s.bttn, WidgetState::Pressed, br.x, br.y, shine_alpha)?;
        } else if hover {
            ui.bttn_shine(s.bttn, WidgetState::Hover, br.x, br.y, 60)?;
        }
        if picked || hover {
            draw_location_frame(ui, bounds, picked)?;
        }
        if let Some(mr) = drawn_mr {
            if picked {
                ui.pic_glow(s.marker.0, mr, 8, glow_alpha)?;
            } else if hover {
                ui.pic_glow(s.marker.0, mr, 5, 135)?;
            }
            ui.pic_scaled(s.marker.0, mr)?;
        }
        hits.push(Hit { rect: bounds.into(), action: MapHit::Mission(mk.mission) });
    }
    if let Some(unread) = report.filter(|_| can_camp) {
        let label = if unread { "Production report (new)" } else { "Production report" };
        let w = (sys.font("MenuButtonEnabled").measure_line(label) + 24).max(150);
        let r = RectI::new(ox + MAP_SIZE.0 - w - 8, oy + 8, w, 28);
        button(ui, r.into(), label, mouse, true)?;
        if unread && (steady || blink) {
            ui.frame(r.shrink(-2), YELLOW)?;
        }
        hits.push(Hit { rect: r.into(), action: MapHit::Report });
    }

    let panel = info_panel(view);
    ui.panel(panel, (40, 28, 14, 225), (200, 160, 90, 255))?;
    let (title_font, font) = (sys.font("MissionTitle"), sys.font("ActiveShortBriefing"));
    const BUTTON_W: i32 = 190;
    let (left, right) = (panel.x + 14, panel.x + panel.w - 14);
    let buttons_y = panel.y + panel.h - 38;
    let money = format_text(menu_text(sys, 244), &[&c.money]);
    let money_w = font.measure_line(&money);
    ui.text(font, &money, right - money_w, panel.y + 8)?;
    let full_w = right - left;
    let title_w = (full_w - money_w - 12).max(120);
    let mut col = Column { x: left, y: panel.y + 8, w: title_w, bottom: (buttons_y - 6).max(panel.y + 8) };

    let pick = pick.filter(|i| marks.iter().any(|m| m.mission == *i));
    let strategic = pick.is_some() && !c.ambush_view && c.active_strategic() == pick;
    let mut line = String::new();
    if let Some(i) = pick {
        let m = &c.missions[i];
        col.draw(ui, title_font, &mission_title(sys, c, i).0, 2, 2)?;
        line = format!("{} - {}", kind_label(m.kind), LOCATION_NAMES.get(m.location_id as usize).unwrap_or(&"?"));
    } else {
        let msg = if marks.is_empty() { "No mission is accessible." } else { "Choose the next mission on the map." };
        col.draw(ui, font, msg, 1, 4)?;
    }
    col.w = full_w;

    let button_at = |x, w| FRect::from(RectI::new(x, buttons_y, w, 30));
    let mut buttons: Vec<(FRect, MapHit, &str, bool)> = Vec::new();
    match pick {
        Some(i) if strategic => {
            let m = &c.missions[i];
            let st = m.strategy;
            let mut row = vec![
                (MapHit::Buy, menu_text(sys, 326), c.can_buy(i)),
                (MapHit::SendMen, menu_text(sys, 325), c.can_send_men(i)),
                (MapHit::Ambush, menu_text(sys, 327), c.can_ambush(i)),
            ];
            if m.kind == MissionType::Attack {
                row.push((MapHit::SelectTeam, menu_text(sys, 323), true));
            }
            if can_camp {
                row.push((MapHit::Camp, "Return to Sherwood", true));
            }
            let labels: Vec<&str> = row.iter().map(|b| b.1).collect();
            let rects = button_rows(sys.font("MenuButtonEnabled"), &labels, (left, buttons_y + 30), full_w);
            col.bottom = rects.iter().fold(col.bottom, |y, r| y.min(r.y - 6));
            buttons.extend(rects.into_iter().zip(row).map(|(r, (hit, label, enabled))| (r.into(), hit, label, enabled)));
            let left_turns = m.lifetime.saturating_sub(c.age.get(&m.id).copied().unwrap_or(0));
            col.draw(ui, font, &format!("{line}  ({left_turns} turn(s) left)"), 1, 4)?;
            const COAT: i32 = 22;
            if let Some((k, reserved)) = blazon_boxes(ui, (left, col.y), COAT, st.goal, st.reserve, c.blazons, mouse)? {
                let x = left + i32::from(st.goal) * (COAT + 4) + 10;
                if right - x >= 60 {
                    let text = if i32::from(k) < c.blazons { 322 } else if reserved { 321 } else { 320 };
                    let y = col.y + ((COAT - font.height as i32) / 2).max(0);
                    let mut tip = Column { x, y, w: right - x, bottom: (col.y + COAT + 6).min(col.bottom) };
                    tip.draw(ui, font, menu_text(sys, text), 1, 0)?;
                }
            }
            col.y += COAT + 6;
            col.draw(ui, font, &format_text(menu_text(sys, 240), &[&c.coat_price(i)]), 1, 1)?;
            let per_coat = format_text(menu_text(sys, 242), &[&st.men_per_coat]);
            col.draw(ui, font, &format!("{per_coat}  ({}: {})", menu_text(sys, 99), c.merry_men()), 1, 1)?;
            status_lines(ui, font, c, &mut col)?;
        }
        Some(i) => {
            let m = &c.missions[i];
            if marks.iter().any(|mk| mk.mission == i && mk.last_turn) {
                line += "  (last chance!)";
            }
            let mut pcs: Vec<&str> = m.pcs.iter().map(|&p| pc_display_name(p)).collect();
            pcs.dedup();
            if !pcs.is_empty() {
                line += &format!("  Required: {}", pcs.join(", "));
            }
            if !m.required_skills.is_empty() {
                let skills: Vec<&str> = m.required_skills.iter().map(|&k| skill_name(k)).collect();
                line += &format!("  Needed actions: {}", skills.join(", "));
            }
            col.draw(ui, font, &line, 1, 4)?;
            status_lines(ui, font, c, &mut col)?;
            col.draw(ui, font, &mission_title(sys, c, i).1, 1, 0)?;
            buttons.push((button_at(right - BUTTON_W, BUTTON_W), MapHit::SelectTeam, menu_text(sys, 299), true));
        }
        None => status_lines(ui, font, c, &mut col)?,
    }
    if c.ambush_view {
        let w = if pick.is_some() { full_w - BUTTON_W - 12 } else { full_w };
        buttons.push((button_at(left, w), MapHit::BackToMap, menu_text(sys, 324), true));
    } else if can_camp && !strategic {
        let x = if pick.is_some() { right - 2 * BUTTON_W - 12 } else { right - BUTTON_W };
        buttons.push((button_at(x, BUTTON_W), MapHit::Camp, "Return to Sherwood", true));
    }
    for (r, hit, label, enabled) in buttons {
        button(ui, r, label, mouse, enabled)?;
        if enabled {
            hits.push(Hit { rect: r, action: hit });
        }
    }
    Ok(hits)
}

/// The coats of arms to win, the last `reserve` of them struck through (only the mission gives
/// them); returns the one under the mouse and whether it is such a one.
fn blazon_boxes<T: RenderTarget>(
    ui: &mut Ui<T>,
    at: (i32, i32),
    size: i32,
    goal: u16,
    reserve: u16,
    won: i32,
    mouse: (f32, f32),
) -> Result<Option<(u16, bool)>> {
    let mut hovered = None;
    for k in 0..goal {
        let r = FRect::from(RectI::new(at.0 + i32::from(k) * (size + 4), at.1, size, size));
        let reserved = k >= goal.saturating_sub(reserve);
        let has = i32::from(k) < won;
        let fill = if has { (210, 170, 40, 255) } else if reserved { (90, 40, 30, 220) } else { (70, 55, 35, 220) };
        ui.panel(r, fill, GOLD)?;
        if reserved && !has {
            ui.canvas.draw_line((r.x, r.y), (r.x + r.w, r.y + r.h))?;
        }
        if inside(r, mouse) {
            hovered = Some((k, reserved));
        }
    }
    Ok(hovered)
}

fn status_lines<T: RenderTarget>(ui: &mut Ui<T>, font: &Font, c: &Campaign, col: &mut Column) -> Result<()> {
    let mut lines: Vec<String> = c.map_message.iter().cloned().collect();
    if let Some((_, won)) = &c.defence_result {
        lines.push(menu_text(ui.sys, if *won { 260 } else { 259 }).to_string());
    }
    if let Some((id, need)) = c.money_needed() {
        let name = c.missions.iter().position(|m| m.id == id).map(|i| mission_title(ui.sys, c, i).0);
        lines.push(format!("{}: £{need} needed", name.unwrap_or(id)));
    }
    for l in lines {
        col.draw(ui, font, &l, 1, 2)?;
        if col.y >= col.bottom {
            break;
        }
    }
    Ok(())
}

/// Band indices in the order shown: heroes, then the best trained **[eng]**. Hits and saved teams keep band indices.
fn team_display(c: &Campaign) -> Vec<usize> {
    let mut display: Vec<_> = (0..c.band.len()).collect();
    display.sort_by_key(|&b| {
        let named = c.band[b].is_hero();
        (!named, std::cmp::Reverse(if named { 0 } else { c.training_level(b) }))
    });
    display
}

/// Team grid portrait (the HUD's `112×50` portrait buttons).
const PORTRAIT: (i32, i32) = (112, 50);

/// One requirement of the chosen mission, as the camp's "Requirements" widget lists them
/// (`FUN_005db920`: required characters `PICC 0xf2`, then required actions `PICC 0xf3`, each
/// with a tick / cross `PICC 0x8e` for "in the team") **[bin]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Requirement {
    /// A required PC profile.
    Pc(u32),
    /// A required action / skill id.
    Skill(u32),
}

/// The requirements and whether the team meets them; both Robins are one.
fn team_requirements(c: &Campaign) -> Vec<(Requirement, bool)> {
    let (missing_pcs, missing_skills) = (c.missing_required(), c.missing_skills());
    let mut pcs: Vec<u32> = Vec::new();
    for p in c.required() {
        if !pcs.iter().any(|&q| q == p || (q <= 1 && p <= 1)) {
            pcs.push(p);
        }
    }
    let pcs = pcs.into_iter().map(|p| (Requirement::Pc(p), !missing_pcs.contains(&p)));
    pcs.chain(c.required_skills().into_iter().map(|s| (Requirement::Skill(s), !missing_skills.contains(&s)))).collect()
}

fn requirement_text(sys: &TextSystem, c: &Campaign, r: Requirement, met: bool) -> String {
    let s = match r {
        Requirement::Pc(p) => {
            let state = if met { "in the team" } else { "not selected yet" };
            return format!("Required character: {} - {state}", pc_display_name(p));
        }
        Requirement::Skill(s) => s,
    };
    let names = |band: &mut dyn Iterator<Item = usize>| -> Vec<String> {
        band.filter(|&b| c.member_has_skill(b, s)).map(|b| member_name(sys, c, b)).collect()
    };
    let (who, can) = (names(&mut c.team.iter().copied()), names(&mut (0..c.band.len())));
    let answer = match (&who[..], &can[..]) {
        ([], []) => "nobody in the band can do it".to_string(),
        ([], _) => format!("take {}", can.join(" or ")),
        _ => who.join(", "),
    };
    format!("Required action: {} - {answer}", skill_name(s))
}

/// What the player still has to do before "Send" works, or that the team is ready **[eng]**.
fn team_status_line(c: &Campaign) -> String {
    if c.team.is_empty() {
        return NOTICE_EMPTY.to_string();
    }
    let pcs = c.missing_required().into_iter().map(|p| pc_display_name(p).to_string());
    let skills = c.missing_skills().into_iter().map(|s| format!("someone who can {}", skill_name(s).to_ascii_lowercase()));
    let missing: Vec<String> = pcs.chain(skills).collect();
    if missing.is_empty() {
        "Team ready: click \"Send\" (or press Enter) to start the mission.".to_string()
    } else {
        format!("Still needed: {}.", missing.join("; "))
    }
}

/// The name of band member `b`.
fn member_name(sys: &TextSystem, c: &Campaign, b: usize) -> String {
    pc_name(sys, c.band[b].rhs(), c.band[b].name)
}

/// Hover description of band member `b` **[eng]**: health, experience levels, actions.
pub fn member_details(sys: &TextSystem, c: &Campaign, b: usize) -> Vec<String> {
    let Some(m) = c.band.get(b) else { return Vec::new() };
    let must = if c.member_required(b) { " (must take part)" } else { "" };
    let wounded = if m.state == MemberState::Wounded { " (wounded, can still go)" } else { "" };
    let archery = if c.member_can_archery(b) { format!(", archery {}/100", m.exp[1]) } else { String::new() };
    let mut out = vec![
        format!("{}{must}: health {}%{wounded}", member_name(sys, c, b), m.health),
        format!("Fighting {}/100{archery} - raised by Sherwood training", m.exp[0]),
    ];
    let mut acts: Vec<&str> = Vec::new();
    for n in c.profile_skills(m.profile).iter().filter(|&&s| s != 0).map(|&s| skill_name(s)) {
        if n != "Special action" && !acts.contains(&n) {
            acts.push(n);
        }
    }
    if !acts.is_empty() {
        out.push(format!("Can: {}", acts.join(", ")));
    }
    out
}

/// Draw the team selection screen **[eng]** (Game.exe sends the team across the camp's river
/// instead: `Zone_de_deployement`, TEXT 0xf4364 [1]); returns the clickable parts. `scroll` is the
/// first visible portrait row (clamped here); the scroll hits appear only when they can move.
pub fn draw_team_select<T: RenderTarget>(
    ui: &mut Ui<T>,
    c: &Campaign,
    notice: Option<&str>,
    mouse: (f32, f32),
    scroll: usize,
) -> Result<Vec<Hit<TeamHit>>> {
    let sys = ui.sys;
    let view = ui.view();
    let mut hits = Vec::new();
    ui.dim(150)?;
    let (title_font, font, small) = (sys.font("MissionTitle"), sys.font("PopupScroll"), sys.font("Tooltips"));
    let (line_h, small_h) = (font.height as i32 + 2, small.height as i32 + 1);
    let chosen = c.chosen.as_deref().and_then(|id| c.missions.iter().position(|m| m.id == id));
    let sending = c.sending_men.then(|| c.active_strategic()).flatten();
    let reqs = if sending.is_none() { team_requirements(c) } else { Vec::new() };
    const MSG_LINES: i32 = 3;
    let check_h = if sending.is_none() { line_h.max(16) + 4 } else { 0 };
    let cols = 3;
    let ch = PORTRAIT.1 + 6 + line_h + small_h + 8;
    // The scroll grows with the window until every portrait row fits **[eng]**.
    let header = 24
        + if chosen.or(sending).is_some() { title_font.height as i32 + 4 } else { 0 }
        + if sending.is_some() { 2 * (font.height as i32 + 4) + 4 } else { font.height as i32 + 6 }
        + if reqs.is_empty() { 0 } else { 56 };
    let footer = 106 + 6 + MSG_LINES * line_h + 6 + check_h;
    let rows_wanted = (c.band.len() as i32 + cols - 1) / cols;
    let want_h = header + rows_wanted.max(1) * ch + footer;
    let page = RectI::new(0, 0, view.0, view.1).centre(520.min(view.0 - 16), want_h.max(640).min(view.1 - 16));
    let RectI { x, y, w, h } = page;
    ui.parchment(x, y, h)?;
    // Text stays inside the parchment's painted area.
    let text_x = x + 52;
    let mut cy = y + 24;
    if let Some(i) = chosen.or(sending) {
        ui.centered_at(title_font, &mission_title(sys, c, i).0, page, cy)?;
        cy += title_font.height as i32 + 4;
    }
    if let Some(i) = sending {
        let per = format_text(menu_text(sys, 242), &[&c.missions[i].strategy.men_per_coat]);
        for s in [menu_text(sys, 241), &format!("{per}  ({})", c.team.len())] {
            ui.centered_at(font, s, page, cy)?;
            cy += font.height as i32 + 4;
        }
        cy += 4;
    } else {
        let cap = c.team_cap();
        let s = format!("{}: {} of {cap} places taken", menu_text(sys, 299), c.team.len());
        ui.centered_at(font, &s, page, cy)?;
        cy += font.height as i32 + 6;
    }
    let mut hover_lines: Vec<String> = Vec::new();
    // Requirement icons, the camp widget's assets (`FUN_005db920`) [bin; layout eng].
    if !reqs.is_empty() {
        const STEP: i32 = 46;
        let label_w = small.measure_line("Needed:") + 8;
        let left = x + (w - label_w - reqs.len() as i32 * STEP) / 2;
        ui.text(small, "Needed:", left, cy + (50 - small.height as i32) / 2)?;
        for (&(req, met), k) in reqs.iter().zip(0..) {
            let r = RectI::new(left + label_w + k * STEP, cy, 40, 50);
            let (id, frame, hint) = match req {
                Requirement::Pc(p) => (0xf2, required_portrait_frame(p), 301),
                Requirement::Skill(s) => (PICC_ACTION_ICONS, skill_icon_frame(s), 302),
            };
            ui.picc(id, frame, r.x, r.y)?;
            if met {
                // "You will only be able to start once all these icons have been greyed out" (TEXT 0xf4364 [3]).
                ui.fill(r, (60, 60, 60, 120))?;
            }
            ui.picc(0x8e, usize::from(!met), r.x + 28, r.y + 38)?;
            if r.contains(mouse.0, mouse.1) {
                hover_lines = vec![requirement_text(ui.sys, c, req, met), menu_text(sys, hint).to_string()];
            }
        }
        cy += 50 + 6;
    }

    let [send, back] = [106, 70].map(|dy| RectI::new(x + 55, y + h - dy, w - 110, 30));
    let msg_y = send.y - 6 - MSG_LINES * line_h;
    // "Auto-assign camp jobs" checkbox above the message lines (not when swapping men for coats).
    if sending.is_none() {
        let label = "Auto-assign camp jobs to those who stay";
        let top = msg_y - check_h;
        let area = RectI::new(text_x - 2, top - 2, font.measure_line(label) + 24, check_h);
        let hover = area.contains(mouse.0, mouse.1);
        let b = RectI::new(text_x, top + (check_h - 14) / 2 - 2, 14, 14);
        ui.panel(b, if hover { (250, 235, 190, 230) } else { (235, 215, 165, 200) }, (70, 45, 20, 255))?;
        if c.auto_jobs {
            // A drawn tick (two strokes), crisp at any UI scale.
            for d in [0, 1] {
                let p = |dx, dy| FPoint::new((b.x + dx) as f32, (b.y + dy + d) as f32);
                ui.canvas.draw_line(p(3, 7), p(6, 10))?;
                ui.canvas.draw_line(p(6, 10), p(11, 3))?;
            }
        }
        ui.text(font, label, b.x + 20, b.y + (14 - font.height as i32) / 2)?;
        if hover {
            hover_lines = vec![
                "When the team leaves, band members who stay and are not standing in a workplace get a job:".to_string(),
                "wounded to the infirmary, the strongest to training, the others to the emptiest reserves.".to_string(),
            ];
        }
        hits.push(Hit { rect: area.into(), action: TeamHit::AutoJobs });
    }

    // Portrait grid **[eng]**: as many 3+ columns as fit, scrolling rows.
    let (inner_x, inner_w) = (x + 40, w - 80);
    let grid_top = cy;
    let cw = (inner_w - 24) / cols;
    let n = c.band.len() as i32;
    let rows = (n + cols - 1) / cols;
    let visible = ((msg_y - 6 - check_h - grid_top) / ch).max(1);
    let max_scroll = (rows - visible).max(0);
    let scroll = (scroll as i32).min(max_scroll);
    let gx = inner_x + (inner_w - 24 - cols * cw) / 2;
    for (b, k) in team_display(c).into_iter().zip(0..) {
        let (col, row) = (k % cols, k / cols - scroll);
        if !(0..visible).contains(&row) {
            continue;
        }
        let m = &c.band[b];
        let cell = RectI::new(gx + col * cw, grid_top + row * ch, cw, ch - 4);
        let r = RectI::new(cell.x + (cw - PORTRAIT.0) / 2, cell.y, PORTRAIT.0, PORTRAIT.1);
        let in_team = c.team.contains(&b);
        let wounded = m.state == MemberState::Wounded;
        let name = member_name(ui.sys, c, b);
        ui.bttn(hero_portrait(m.rhs()).bttn, WidgetState::of(in_team || r.contains(mouse.0, mouse.1), in_team), r.x, r.y)?;
        let palette = ui.tex.color_palette;
        if wounded {
            ui.fill(r, palette.team_wounded_tint())?;
        }
        if in_team {
            ui.frame(r.shrink(-2), YELLOW)?;
            ui.frame(r.shrink(-1), YELLOW)?;
            ui.picc(0x8e, 0, r.x + r.w - 14, r.y + 2)?;
        }
        let bar = FRect::from(RectI::new(r.x, r.y + r.h + 2, r.w, 4));
        ui.fill(bar, (40, 25, 10, 200))?;
        let left = FRect { w: bar.w * f32::from(m.health.min(100)) / 100.0, ..bar };
        ui.fill(left, palette.team_health_bar(m.health >= 100))?;
        let mark = if c.member_required(b) { " *" } else { "" };
        ui.centered_at(font, &format!("{name}{mark}"), r, r.y + r.h + 7)?;
        // Experience levels (`[combat, archery]`, `0x51d4e0`) **[eng: Game.exe shows none]**.
        let health = if wounded { format!("{}%  ", m.health) } else { String::new() };
        let bow = if c.member_can_archery(b) { format!("  Bow {}", m.exp[1]) } else { String::new() };
        ui.centered_at(small, &format!("{health}Fight {}{bow}", m.exp[0]), r, r.y + r.h + 7 + line_h)?;
        if cell.contains(mouse.0, mouse.1) {
            hover_lines = member_details(ui.sys, c, b);
        }
        hits.push(Hit { rect: cell.into(), action: TeamHit::Member(b) });
    }
    if max_scroll > 0 {
        const ARROW: i32 = 22;
        let grid_h = visible * ch - 4;
        let up = RectI::new(inner_x + inner_w - ARROW, grid_top, ARROW, ARROW);
        let track = FRect::from(RectI::new(up.x + 7, up.y + ARROW + 3, 8, grid_h - 2 * ARROW - 6));
        ui.fill(track, (70, 50, 25, 120))?;
        let thumb_h = (track.h * visible as f32 / rows as f32).max(12.0);
        let thumb_y = track.y + (track.h - thumb_h) * scroll as f32 / max_scroll as f32;
        ui.fill(FRect::new(track.x, thumb_y, track.w, thumb_h), (150, 100, 40, 255))?;
        let down = up.at(0, grid_h - ARROW);
        for (r, enabled, action) in [(up, scroll > 0, TeamHit::ScrollUp), (down, scroll < max_scroll, TeamHit::ScrollDown)] {
            arrow_button(ui, r, action == TeamHit::ScrollUp, enabled, r.contains(mouse.0, mouse.1))?;
            if enabled {
                hits.push(Hit { rect: r.into(), action });
            }
        }
        if scroll < max_scroll {
            let s = format!("{} more", n - ((scroll + visible) * cols).min(n));
            ui.text(small, &s, inner_x + inner_w - small.measure_line(&s), grid_top + grid_h + 1)?;
        }
    }

    // Message lines: hover details, else the last refusal, else what is still missing.
    let lines = if !hover_lines.is_empty() {
        hover_lines
    } else if let Some(n) = notice {
        vec![n.to_string()]
    } else if sending.is_some() {
        vec!["Click the Merry Men to swap for Coats of Arms.".to_string()]
    } else {
        vec![team_status_line(c), "Click a portrait to add or remove it. * = must take part.".to_string()]
    };
    let mut col = Column { x: text_x, y: msg_y, w: w - 104, bottom: msg_y + MSG_LINES * line_h };
    for l in lines {
        col.draw(ui, font, &l, 2, 0)?;
    }
    let (send_text, back_text, ready) = match sending {
        Some(i) => (325, 324, c.team.len() >= usize::from(c.missions[i].strategy.men_per_coat).max(1)),
        None => (298, 300, c.team_complete()),
    };
    for (r, text, ready, action) in [(send, send_text, ready, TeamHit::Send), (back, back_text, true, TeamHit::Back)] {
        button(ui, r.into(), menu_text(sys, text), mouse, ready)?;
        hits.push(Hit { rect: r.into(), action });
    }
    Ok(hits)
}

/// A small up / down arrow button (filled triangle) for the team grid's scroll bar **[eng]**.
fn arrow_button<T: RenderTarget>(ui: &mut Ui<T>, r: RectI, up: bool, enabled: bool, hover: bool) -> Result<()> {
    let (mut fill, border) = button_colours(enabled, hover);
    if !enabled {
        fill.3 = 160;
    }
    ui.panel(r, fill, border)?;
    let r = FRect::from(r);
    let (cx, h) = (r.x + r.w / 2.0, (r.h * 0.4).round());
    let top = r.y + (r.h - h) / 2.0;
    for k in 0..h as i32 {
        let k = k as f32;
        let half = if up { k } else { h - 1.0 - k } * 0.9;
        ui.canvas.draw_line((cx - half, top + k), (cx + half, top + k))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::text::block_height;
    use crate::ui::paint::headless;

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
        for (level, towns) in [(None, &[][..]), (Some(0), &[]), (Some(2), &[5]), (Some(3), &[5, 6]), (Some(9), &[5, 6, 4, 9, 7]), (Some(10), &[])] {
            assert_eq!(banner_towns(level), towns, "{level:?}");
        }
        assert!((0..10).all(|i| slot(i).is_some() == !matches!(i, 0 | 8)));
    }

    #[test]
    fn info_panel_stays_inside_the_viewport() {
        for height in [480, 600, 720, 1080] {
            let panel = info_panel((1280, height));
            assert!(panel.y >= 0 && panel.y + panel.h <= height - 8);
        }
    }

    /// The campaign at strategic level 3 with `DB` (defence of Lincoln, location 6) on offer.
    fn level_3() -> Option<(TextSystem, Campaign)> {
        let gd = test_game_data()?;
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;
        c.done.extend(["HA", "SA", "EZ", "HB", "SB", "HC", "SC", "HD", "HE", "SD", "HF"].map(String::from));
        c.level = Some(3);
        c.refresh();
        Some((TextSystem::load(&gd).unwrap(), c))
    }

    /// The same at level 4, with `AB` (attack on Derby, location 4) on offer.
    fn to_level_4(c: &mut Campaign) {
        c.done.insert("DB".into());
        c.level = Some(4);
        c.refresh();
    }

    #[test]
    fn strategic_panel_includes_return_to_sherwood_button() {
        let Some((sys, mut c)) = level_3() else { return };
        let has = |c: &Campaign, can_camp, hit| {
            let pick = c.active_strategic();
            assert!(pick.is_some());
            let (hits, _) = headless(&sys, (1280, 720), |ui| draw_campaign_map(ui, c, pick, can_camp, None, (0.0, 0.0), 0));
            hits.iter().any(|h| h.action == hit)
        };
        assert!(has(&c, true, MapHit::Camp) && !has(&c, false, MapHit::Camp));
        to_level_4(&mut c);
        assert!(has(&c, true, MapHit::Camp) && has(&c, true, MapHit::SelectTeam));
    }

    #[test]
    fn strategic_buttons_hold_their_labels() {
        let Some((sys, _)) = level_3() else { return };
        let font = sys.font("MenuButtonEnabled");
        let labels = [326, 325, 327, 323].map(|t| menu_text(&sys, t)).into_iter().chain(["Return to Sherwood"]).collect::<Vec<_>>();
        for view in [(800, 600), (1280, 720)] {
            let panel = info_panel(view);
            let rects = button_rows(font, &labels, (panel.x + 14, panel.y + panel.h - 8), panel.w - 28);
            for (i, (r, l)) in rects.iter().zip(&labels).enumerate() {
                assert!(r.w >= font.measure_line(l) + 8 && r.x + r.w <= panel.x + panel.w && r.y > panel.y, "{l}: {r:?}");
                let clear = |o: &RectI| r.x + r.w <= o.x || r.y + r.h <= o.y;
                assert!(rects[i + 1..].iter().all(clear), "{l} overlaps");
            }
            assert!(panel.y + panel.h - rects[0].y < 110, "{rects:?}");
        }
    }

    #[test]
    fn army_overlays_follow_strategic_level_and_require_strategic_mark() {
        let Some((sys, mut c)) = level_3() else { return };
        for (pic, at, _) in ARMY_OVERLAYS {
            let im = sys.pic(pic).unwrap();
            let inside = at.0 + im.width as i32 <= MAP_SIZE.0 && at.1 + im.height as i32 <= MAP_SIZE.1;
            assert!(inside, "PIC {pic:#x} overflows the map");
        }
        assert_eq!(active_army_overlay(&c, &c.map_marks()), Some((0xe5, (255, 26))));
        assert_eq!(active_army_overlay(&c, &c.tactical_marks()), None, "ambush view");
        to_level_4(&mut c);
        assert_eq!(active_army_overlay(&c, &c.map_marks()), Some((0xe6, (141, 322))));
        let render = |c: &Campaign| headless(&sys, (1280, 720), |ui| draw_campaign_map(ui, c, None, true, Some(true), (0.0, 0.0), 0)).1;
        let with_arrow = render(&c);
        for level in [None, Some(0), Some(9)] {
            c.level = level;
            assert_eq!(active_army_overlay(&c, &c.map_marks()), None);
        }
        c.level = None;
        assert!(with_arrow != render(&c), "arrow and banners are drawn");
    }

    #[test]
    fn mission_descriptions_wrap_within_campaign_panel_bounds() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let c = Campaign::load(&gd, 1).unwrap();
        let font = sys.font("ActiveShortBriefing");
        let max_w = info_panel((1280, 720)).w - 28;
        let wrap = |text: &str, max_h| {
            let lines = crate::text::layout::wrap_panel_lines(font, text, max_w, max_h, 1);
            assert!(lines.iter().all(|l| font.measure_line(l) <= max_w), "{lines:?}");
            assert!(block_height(font, lines.len(), 1) <= max_h, "{lines:?}");
            lines
        };
        for i in 0..c.missions.len() {
            wrap(&mission_title(&sys, &c, i).1, 80);
        }
        let long = "Robin Hood and his Merry Men ride across Sherwood Forest toward Nottingham Castle. ".repeat(12);
        let clipped = wrap(&long, font.height as i32 * 2 + 1);
        assert!(clipped.len() == 2 && clipped[1].ends_with("..."), "{clipped:?}");
    }

    #[test]
    fn campaign_map_hitboxes_cover_whole_drawn_marker_and_selection_changes_render() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.offer.clear();
        for loc in [1u32, 2, 3, 4, 5, 6, 7, 9] {
            let br = bttn_rect(&sys, (1024, 768), loc).unwrap();
            let mr = marker_pic_rect(&sys, (1024, 768), loc, 1.0).unwrap();
            let full = mark_rect(&sys, (1024, 768), loc).unwrap();
            assert!(full.x <= br.x && full.y <= br.y && full.x + full.w >= br.x + br.w && full.y + full.h >= br.y + br.h);
            assert!(full.x <= mr.x && full.y <= mr.y && full.x + full.w >= mr.x + mr.w && full.y + full.h >= mr.y + mr.h);
            if matches!(loc, 1..=3) {
                assert!(mr.y + mr.h > br.y + br.h, "forest loc {loc} shield hangs below button");
            }
        }
        for town in [7, 1, 3] {
            if let Some(i) = c.missions.iter().position(|m| m.location_id == town) {
                c.offer.push(i);
            }
        }
        let forest_m = c.map_marks().into_iter().find(|m| m.location == 1).unwrap().mission;
        let city_m = c.map_marks().into_iter().find(|m| m.location == 7).unwrap().mission;

        let (hits_none, px_none) = headless(&sys, (1024, 768), |ui| {
            draw_campaign_map(ui, &c, None, true, Some(false), (0.0, 0.0), 12)
        });
        // Clicking the bottom pixel of the forest shield (below the button) hits the forest mission.
        let forest_shield = marker_pic_rect(&sys, (1024, 768), 1, 1.0).unwrap();
        let shield_bottom = ((forest_shield.x + forest_shield.w / 2) as f32, (forest_shield.y + forest_shield.h - 1) as f32);
        assert_eq!(hit_test(&hits_none, shield_bottom.0, shield_bottom.1), Some(MapHit::Mission(forest_m)));

        let (_, px_hover) = headless(&sys, (1024, 768), |ui| {
            draw_campaign_map(ui, &c, None, true, Some(false), shield_bottom, 12)
        });
        let (hits_sel, px_sel_forest) = headless(&sys, (1024, 768), |ui| {
            draw_campaign_map(ui, &c, Some(forest_m), true, Some(false), (0.0, 0.0), 12)
        });
        let (_, px_sel_city) = headless(&sys, (1024, 768), |ui| {
            draw_campaign_map(ui, &c, Some(city_m), true, Some(false), (0.0, 0.0), 12)
        });
        // Selected enlarged shield is also completely covered by its hit box.
        let big_shield = marker_pic_rect(&sys, (1024, 768), 1, selected_marker_scale(12)).unwrap();
        let big_bottom = ((big_shield.x + big_shield.w / 2) as f32, (big_shield.y + big_shield.h - 1) as f32);
        assert_eq!(hit_test(&hits_sel, big_bottom.0, big_bottom.1), Some(MapHit::Mission(forest_m)));

        assert_ne!(px_none, px_hover, "hover must visibly change the map");
        assert_ne!(px_none, px_sel_forest, "selecting forest must visibly change the map");
        assert_ne!(px_hover, px_sel_forest, "selected forest must differ from hovered forest");
        assert_ne!(px_none, px_sel_city, "selecting city must visibly change the map");
    }
}
