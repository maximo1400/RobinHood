//! Engine accessibility options **[eng]**: colour-blind-safe gameplay palette (deuteranopia /
//! protanopia) with extra shape cues, situational closed captions for spoken voice barks, and
//! helpers shared across the renderer, overlays and HUD.

use crate::ai::{Role, main_state};
use crate::audio::triggers::{npc_sit, pc_sit};
use crate::occlusion::rgb565;
use crate::render::stroke;
use crate::scene::Scene;
use crate::text::TextSystem;
use crate::ui::assets::RectI;
use crate::ui::hud::{MinimapDotKind, pc_name};
use crate::ui::paint::{Rgba, Ui};
use anyhow::Result;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FPoint, FRect, RenderTarget};
use std::collections::VecDeque;

/// Gameplay signal colour palette **[eng]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ColorPalette {
    /// Original red/green gameplay colours.
    #[default]
    Standard,
    /// Deuteranopia/protanopia-safe blue/orange/yellow palette with extra shape/pattern cues.
    ColorBlind,
}

impl ColorPalette {
    pub const ALL: [Self; 2] = [Self::Standard, Self::ColorBlind];

    pub const fn is_colorblind(self) -> bool {
        matches!(self, Self::ColorBlind)
    }

    pub const fn config_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::ColorBlind => "colorblind",
        }
    }

    pub fn from_config_str(s: &str) -> Option<Self> {
        match s {
            "standard" => Some(Self::Standard),
            "colorblind" | "color_blind" | "colorblind_safe" => Some(Self::ColorBlind),
            _ => None,
        }
    }

    /// Guard/civilian sight-cone fill and border colour (`ai/overlay.rs`).
    /// Standard matches the original colours byte-for-byte.
    pub const fn cone_color(self, main: u8, role: Role) -> Color {
        match self {
            Self::Standard => match (role, main) {
                (_, main_state::ATTACKING) => Color::RGBA(255, 40, 40, 70),
                (_, main_state::SEEKING) => Color::RGBA(255, 140, 0, 60),
                (_, main_state::WONDERING) => Color::RGBA(255, 230, 0, 55),
                (Role::Civilian, _) => Color::RGBA(120, 200, 255, 40),
                _ => Color::RGBA(60, 255, 60, 45),
            },
            // Okabe-Ito-inspired blue / yellow / orange / vermilion separation.
            Self::ColorBlind => match (role, main) {
                (_, main_state::ATTACKING) => Color::RGBA(213, 94, 0, 82),
                (_, main_state::SEEKING) => Color::RGBA(230, 159, 0, 70),
                (_, main_state::WONDERING) => Color::RGBA(240, 228, 66, 65),
                (Role::Civilian, _) => Color::RGBA(205, 218, 238, 42),
                _ => Color::RGBA(0, 158, 230, 55),
            },
        }
    }

    /// Suspicion meter bar colour in the F1 AI overlay (`high` = above `METER_SHADOW`).
    pub const fn suspicion_bar(self, high: bool) -> Color {
        match self {
            Self::Standard => Color::RGB(255, if high { 120 } else { 255 }, 0),
            Self::ColorBlind => if high { Color::RGB(230, 95, 0) } else { Color::RGB(240, 228, 66) },
        }
    }

    /// Walk-overlay area fills `[reachable, unreachable]`.
    pub const fn walk_area_fills(self) -> [Color; 2] {
        match self {
            Self::Standard => [Color::RGBA(36, 214, 168, 56), Color::RGBA(230, 158, 42, 48)],
            Self::ColorBlind => [Color::RGBA(48, 162, 238, 58), Color::RGBA(230, 145, 18, 52)],
        }
    }

    /// Walk-overlay outline colours `[reachable, unreachable, holes]`.
    pub const fn walk_area_lines(self) -> [Color; 3] {
        match self {
            Self::Standard => [
                Color::RGBA(64, 245, 198, 185),
                Color::RGBA(240, 172, 60, 170),
                Color::RGBA(240, 62, 62, 210),
            ],
            Self::ColorBlind => [
                Color::RGBA(86, 195, 255, 195),
                Color::RGBA(245, 165, 35, 185),
                Color::RGBA(213, 94, 0, 225),
            ],
        }
    }

    /// Walk-overlay door colour (`usable`: open/pickable vs locked/blocked).
    pub const fn walk_door(self, usable: bool) -> Color {
        match (self, usable) {
            (Self::Standard, true) => Color::RGBA(72, 240, 96, 235),
            (Self::Standard, false) => Color::RGBA(245, 64, 64, 235),
            (Self::ColorBlind, true) => Color::RGBA(56, 185, 255, 245),
            (Self::ColorBlind, false) => Color::RGBA(230, 95, 0, 245),
        }
    }

    /// Walk-overlay jump colour.
    pub const fn walk_jump(self, blocked_here: bool, usable: bool) -> Color {
        match self {
            Self::Standard => {
                if blocked_here {
                    Color::RGBA(245, 64, 64, 235)
                } else if usable {
                    Color::RGBA(255, 216, 64, 235)
                } else {
                    Color::RGBA(210, 120, 48, 190)
                }
            }
            Self::ColorBlind => {
                if blocked_here {
                    Color::RGBA(230, 95, 0, 245)
                } else if usable {
                    Color::RGBA(245, 230, 66, 240)
                } else {
                    Color::RGBA(190, 110, 30, 200)
                }
            }
        }
    }

    /// Walk-overlay lift (stairs/ladder/climbing wall) colour.
    pub const fn walk_lift(self, usable: bool, kind: u8) -> Color {
        match self {
            Self::Standard => {
                if usable {
                    match kind {
                        1 => Color::RGBA(110, 230, 255, 235),
                        2 => Color::RGBA(48, 215, 255, 235),
                        _ => Color::RGBA(120, 245, 210, 235),
                    }
                } else {
                    Color::RGBA(200, 125, 58, 190)
                }
            }
            Self::ColorBlind => {
                if usable {
                    match kind {
                        1 => Color::RGBA(110, 210, 255, 240),
                        2 => Color::RGBA(56, 180, 255, 240),
                        _ => Color::RGBA(165, 225, 255, 240),
                    }
                } else {
                    Color::RGBA(213, 94, 0, 200)
                }
            }
        }
    }

    /// Remap a standard character outline RGB565 colour (enemy red, PC green, civilian cyan, special purple).
    pub const fn outline_rgb565(self, standard: u16) -> u16 {
        if !self.is_colorblind() {
            return standard;
        }
        const ENEMY: u16 = rgb565(0xff, 0, 0);
        const PC: u16 = rgb565(0xa5, 0xff, 0x52);
        const CIVILIAN: u16 = rgb565(0, 0xbe, 0xff);
        const SPECIAL: u16 = rgb565(0x73, 0x28, 0xcb);
        match standard {
            ENEMY => rgb565(0xe8, 0x5d, 0x00),
            PC => rgb565(0x40, 0xc8, 0xff),
            CIVILIAN => rgb565(0xe8, 0xf0, 0xff),
            SPECIAL => rgb565(0xcc, 0x60, 0xb8),
            other => other,
        }
    }

    /// Informer eye colours `(calm, alarmed, alarmed_dim)`.
    pub const fn informer_eye(self) -> (Color, Color, Color) {
        match self {
            Self::Standard => (
                Color::RGB(255, 205, 60),
                Color::RGB(255, 60, 40),
                Color::RGB(150, 25, 20),
            ),
            Self::ColorBlind => (
                Color::RGB(86, 185, 245),
                Color::RGB(235, 95, 0),
                Color::RGB(245, 215, 65),
            ),
        }
    }

    /// Net / item throw arc colour (`warn` = net catches nobody).
    pub const fn throw_arc(self, warn: bool) -> (u8, u8, u8) {
        match (self, warn) {
            (Self::Standard, true) => (255, 100, 150),
            (Self::Standard, false) => (0, 231, 191),
            (Self::ColorBlind, true) => (235, 105, 0),
            (Self::ColorBlind, false) => (56, 190, 255),
        }
    }

    /// Selection ellipse and hero movement order path colour.
    pub const fn order_path(self) -> Color {
        match self {
            Self::Standard => Color::RGB(80, 255, 80),
            Self::ColorBlind => Color::RGB(64, 195, 255),
        }
    }

    /// Invalid formation drag line colour.
    pub const fn invalid_line(self) -> Color {
        match self {
            Self::Standard => Color::RGB(255, 80, 60),
            Self::ColorBlind => Color::RGB(235, 95, 0),
        }
    }

    /// Hover ring under a picked character while zoomed out.
    pub const fn hover_ring(self, hostile: bool) -> Color {
        match (self, hostile) {
            (Self::Standard, true) => Color::RGBA(255, 90, 60, 220),
            (Self::Standard, false) => Color::RGBA(255, 255, 255, 200),
            (Self::ColorBlind, true) => Color::RGBA(235, 95, 0, 240),
            (Self::ColorBlind, false) => Color::RGBA(255, 255, 255, 225),
        }
    }

    /// Off-screen hero edge arrow RGB `(r, g, b)` in `0.0..=1.0`.
    pub const fn offscreen_arrow(self) -> (f32, f32, f32) {
        match self {
            Self::Standard => (0.45, 1.0, 0.35),
            Self::ColorBlind => (0.25, 0.78, 1.0),
        }
    }

    /// Walk-to-range bow shot preview line colour.
    pub const fn bow_shot_line(self) -> Color {
        match self {
            Self::Standard => Color::RGBA(120, 230, 110, 150),
            Self::ColorBlind => Color::RGBA(86, 195, 255, 195),
        }
    }

    /// Minimap NPC dot colour.
    pub const fn minimap_dot(self, kind: MinimapDotKind) -> Rgba {
        match self {
            Self::Standard => match kind {
                MinimapDotKind::Blipped => (128, 128, 128, 220),
                MinimapDotKind::Enemy => (212, 54, 42, 215),
                MinimapDotKind::Boss => (168, 72, 220, 225),
                MinimapDotKind::Ally => (80, 200, 96, 215),
                MinimapDotKind::Civilian => (64, 176, 224, 215),
            },
            Self::ColorBlind => match kind {
                MinimapDotKind::Blipped => (138, 138, 138, 220),
                MinimapDotKind::Enemy => (225, 88, 0, 240),
                MinimapDotKind::Boss => (215, 95, 185, 245),
                MinimapDotKind::Ally => (48, 180, 255, 235),
                MinimapDotKind::Civilian => (230, 240, 255, 225),
            },
        }
    }

    /// Minimap hero dot colour (`dead`, `selected`).
    pub const fn minimap_hero(self, dead: bool, selected: bool) -> Rgba {
        match self {
            Self::Standard => {
                if dead {
                    (150, 70, 70, 240)
                } else if selected {
                    (252, 224, 96, 255)
                } else {
                    (96, 232, 88, 255)
                }
            }
            Self::ColorBlind => {
                if dead {
                    (120, 120, 120, 245)
                } else if selected {
                    (255, 235, 70, 255)
                } else {
                    (56, 195, 255, 255)
                }
            }
        }
    }

    /// Objectives panel completion bullet colour.
    pub const fn objective_dot(self, done: bool) -> Rgba {
        match (self, done) {
            (Self::Standard, true) => (88, 212, 92, 240),
            (Self::Standard, false) => (224, 186, 86, 230),
            (Self::ColorBlind, true) => (64, 195, 255, 245),
            (Self::ColorBlind, false) => (245, 185, 45, 240),
        }
    }

    /// Team-select wounded portrait tint (`campaign_map.rs`).
    pub const fn team_wounded_tint(self) -> Rgba {
        match self {
            Self::Standard => (160, 0, 0, 70),
            Self::ColorBlind => (210, 95, 0, 80),
        }
    }

    /// Team-select health bar fill (`campaign_map.rs`).
    pub const fn team_health_bar(self, full: bool) -> Rgba {
        match (self, full) {
            (Self::Standard, true) => (70, 170, 60, 255),
            (Self::Standard, false) => (200, 50, 30, 255),
            (Self::ColorBlind, true) => (56, 180, 245, 255),
            (Self::ColorBlind, false) => (235, 110, 0, 255),
        }
    }

    /// Portrait health-bar strip colour used only in colour-blind mode (`frac` in `0.0..=1.0`).
    pub fn portrait_health_strip(self, frac: f32) -> Option<Rgba> {
        self.is_colorblind().then(|| {
            if frac > 0.5 {
                (56, 190, 255, 255)
            } else if frac > 0.25 {
                (245, 225, 65, 255)
            } else {
                (235, 95, 0, 255)
            }
        })
    }
}

/// Remap strongly green or red pixels in an RGBA cursor image to sky blue / vermilion-orange
/// so paired `DEFAULT.RES` cursors (green ok vs red cannot) stay distinguishable under
/// deuteranopia and protanopia **[eng]**.
pub fn remap_cursor_rgba(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        if px[3] == 0 {
            continue;
        }
        let (r, g, b) = (px[0], px[1], px[2]);
        // Strongly green pixel -> sky blue.
        if g > r.saturating_add(36) && g > b.saturating_add(36) {
            let nr = (u16::from(r) / 2) as u8;
            let ng = ((u16::from(g) * 3) / 4).min(255) as u8;
            let nb = g.max(b);
            px[0] = nr;
            px[1] = ng;
            px[2] = nb;
        } else if r > g.saturating_add(45) && r > b.saturating_add(45) {
            // Strongly red pixel -> vivid vermilion-orange.
            let ng = ((u16::from(r) * 11) / 24).max(u16::from(g)).min(255) as u8;
            let nb = (u16::from(b) / 2) as u8;
            px[1] = ng;
            px[2] = nb;
        }
    }
}

/// Draw a small `×` mark centred at `(cx, cy)` with half-size `r` (used for colour-blind blocked
/// doors/jumps and net-warning throw arcs).
pub fn draw_cross<T: RenderTarget>(canvas: &mut Canvas<T>, cx: f32, cy: f32, r: f32) -> Result<()> {
    stroke(canvas, &[FPoint::new(cx - r, cy - r), FPoint::new(cx + r, cy + r)])?;
    stroke(canvas, &[FPoint::new(cx - r, cy + r), FPoint::new(cx + r, cy - r)])?;
    Ok(())
}

/// Draw a crisp dark-outlined vermilion `×` badge next to a refused ("red / cannot") cursor when
/// colour-blind mode is active **[eng]**.
pub fn draw_cursor_refused_badge<T: RenderTarget>(ui: &mut Ui<T>, mx: i32, my: i32) -> Result<()> {
    let bx = mx + 12;
    let by = (my - 14).max(2);
    let r = RectI::new(bx, by, 11, 11);
    ui.panel(r, (20, 14, 10, 235), (235, 105, 0, 255))?;
    ui.canvas.set_blend_mode(BlendMode::Blend);
    ui.canvas.set_draw_color(Color::RGBA(255, 180, 70, 255));
    let (cx, cy) = (bx as f32 + 5.5, by as f32 + 5.5);
    draw_cross(ui.canvas, cx, cy, 3.0)
}

/// Who spoke a caption line (controls the colour of the tiny indicator bullet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptionKind {
    Hero,
    Ally,
    Hostile,
    Civilian,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptionEntry {
    pub speaker: String,
    pub text: String,
    pub kind: CaptionKind,
    pub ticks_left: u32,
}

/// Default caption lifetime: 3.2 seconds at 25 Hz.
pub const CAPTION_TICKS: u32 = 80;
/// Maximum simultaneous caption lines shown above the portrait bar.
const MAX_CAPTIONS: usize = 3;

/// Queue of active closed-caption voice cues **[eng]**.
///
/// Shipped `actors.res` contains only 34 `WAVE` tables (0 `TEXT` entries) and `Level.res` has no
/// transcripts for actor barks (its 31 `WAVE` entries are all `.red` mission dialogues, which
/// already show on-screen text in `RHMenuDialogue`). This queue displays concise, honest
/// situational cues for gameplay-important audible barks so deaf and hard-of-hearing players do
/// not miss guard alerts, civilian calls, or hero status warnings.
#[derive(Debug, Clone, Default)]
pub struct VoiceCaptions {
    entries: VecDeque<CaptionEntry>,
}

impl VoiceCaptions {
    pub fn entries(&self) -> &VecDeque<CaptionEntry> {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Push a caption line, refreshing an identical active entry instead of duplicating it.
    pub fn push(&mut self, speaker: impl Into<String>, text: impl Into<String>, kind: CaptionKind) {
        let speaker = speaker.into();
        let text = text.into();
        if text.trim().is_empty() {
            return;
        }
        if let Some(pos) = self.entries.iter().position(|e| e.speaker == speaker && e.text == text) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= MAX_CAPTIONS {
            self.entries.pop_front();
        }
        self.entries.push_back(CaptionEntry { speaker, text, kind, ticks_left: CAPTION_TICKS });
    }

    /// Record a spoken gameplay bark if it carries a gameplay-relevant cue.
    pub fn push_bark(
        &mut self,
        scene: &Scene,
        sys: &TextSystem,
        sprite: usize,
        actor_code: &str,
        global_sit: usize,
        is_hero: bool,
    ) {
        let Some(cue) = bark_caption_text(is_hero, global_sit) else {
            return;
        };
        let (speaker, kind) = speaker_label(scene, sys, sprite, actor_code, is_hero);
        self.push(speaker, cue, kind);
    }

    /// Advance by one simulation tick (40 ms), expiring finished captions.
    pub fn tick(&mut self) {
        for e in &mut self.entries {
            e.ticks_left = e.ticks_left.saturating_sub(1);
        }
        self.entries.retain(|e| e.ticks_left > 0);
    }
}

/// Concise situational closed caption for a spoken bark situation, or `None` for repetitive
/// combat grunts / selection acknowledgements / beggar replies (which have their own caption).
pub fn bark_caption_text(is_hero: bool, global_sit: usize) -> Option<&'static str> {
    if is_hero {
        return match global_sit {
            pc_sit::WOUNDED => Some("Heavily wounded!"),
            pc_sit::DYING => Some("Down!"),
            pc_sit::IMPOSSIBLE => Some("Can't reach that."),
            crate::game::PC_BARK_CLOVER_LUCKY => Some("Saved by a four-leaved clover!"),
            pc_sit::HEALED => Some("Healed."),
            pc_sit::REVIVED => Some("Woken up."),
            pc_sit::OUT_OF_AMMO => Some("Out of ammunition!"),
            _ => None,
        };
    }
    match global_sit {
        // Soldiers (0..=77)
        npc_sit::SD_CHECK_BODY => Some("Checking a body."),
        npc_sit::SD_WAKE_BODY => Some("Waking a comrade!"),
        npc_sit::SD_BODY_DEAD => Some("Found a dead body!"),
        npc_sit::SD_IDENTIFY => Some("Challenges disguise!"),
        npc_sit::SD_HALT | npc_sit::SD_OFFICER_SPOT => Some("Spotted a hero!"),
        npc_sit::SD_DEFEND | npc_sit::SD_ATTACK => Some("Attacks!"),
        npc_sit::SD_HERO_DOWN => Some("Downed a hero!"),
        13..=17 => Some("Reports to officer."),
        npc_sit::SD_WHERE => Some("Searching the area..."),
        npc_sit::SD_NOT_FOUND => Some("Gives up searching."),
        npc_sit::SD_WASPS => Some("Stung by wasps!"),
        npc_sit::SD_NETTED => Some("Caught in a net!"),
        npc_sit::SD_ARROW => Some("Noticed an arrow!"),
        npc_sit::SD_DIE => Some("Defeated."),
        npc_sit::SD_WHAT_IS_IT => Some("Suspicious..."),
        npc_sit::SD_ALE_NOTICE => Some("Spotted ale."),
        npc_sit::SD_ALE_DRINK => Some("Drinking ale."),
        npc_sit::SD_GOLD => Some("Spotted coins."),
        npc_sit::SD_RETURN_POST => Some("Returning to post."),
        npc_sit::SD_GET_HELP => Some("Running for help!"),
        npc_sit::SD_WHO_GOES => Some("Heard a noise!"),
        npc_sit::SD_ALARM | npc_sit::SD_OFFICER_ALARM | 68 | 69 => Some("Raises the alarm!"),
        // Civilians (78..=105); beggar replies 99..=102 already use `Hud::beggar_caption`.
        npc_sit::CV_POOR_BODY => Some("Found a downed body!"),
        npc_sit::CV_DEAD_BODY => Some("Found a dead body!"),
        npc_sit::CV_CALL_GUARD | 81 => Some("Calls a guard!"),
        npc_sit::CV_ADMIRE => Some("Spotted a hero."),
        npc_sit::CV_HELP => Some("Cries for help!"),
        npc_sit::CV_NETTED => Some("Caught in a net!"),
        npc_sit::CV_WASPS => Some("Stung by wasps!"),
        // VIPs (106..=119)
        npc_sit::VP_ATTACK | npc_sit::VP_PUSH_ASIDE => Some("Spotted a hero!"),
        npc_sit::VP_CRUSH => Some("Engages in combat!"),
        npc_sit::VP_DIE => Some("Defeated!"),
        npc_sit::VP_HERO_DOWN => Some("Downed a hero!"),
        npc_sit::VP_ALE => Some("Spotted ale."),
        npc_sit::VP_WASPS => Some("Stung by wasps!"),
        npc_sit::VP_GOLD => Some("Spotted coins."),
        _ => None,
    }
}

/// Speaker name and allegiance for a caption line.
pub fn speaker_label(
    scene: &Scene,
    sys: &TextSystem,
    sprite: usize,
    actor_code: &str,
    is_hero: bool,
) -> (String, CaptionKind) {
    if is_hero {
        let label = scene.sprites.get(sprite).map_or("Hero", |s| s.label.as_str());
        let man = scene.actions.heroes.get(&sprite).and_then(|h| h.name);
        return (pc_name(sys, label, man), CaptionKind::Hero);
    }
    let upper = actor_code.to_ascii_uppercase();
    let ally = scene.actor_of_sprite(sprite).is_some_and(|a| a.ally);
    let (name, kind) = match upper.as_str() {
        "SDOF" => ("Officer", if ally { CaptionKind::Ally } else { CaptionKind::Hostile }),
        "SDBW" => ("Archer", if ally { CaptionKind::Ally } else { CaptionKind::Hostile }),
        "SDCB" => ("Crossbowman", if ally { CaptionKind::Ally } else { CaptionKind::Hostile }),
        "SDRD" => ("Knight", if ally { CaptionKind::Ally } else { CaptionKind::Hostile }),
        "SDMD" | "SDTM" => ("Ally", CaptionKind::Ally),
        s if s.starts_with("SD") => ("Guard", if ally { CaptionKind::Ally } else { CaptionKind::Hostile }),
        "CVMT" => ("Beggar", CaptionKind::Civilian),
        "CVCH" => ("Child", CaptionKind::Civilian),
        "CVTC" => ("Tax collector", CaptionKind::Civilian),
        s if s.starts_with("CV") => ("Civilian", CaptionKind::Civilian),
        "VPSN" => ("Sheriff", CaptionKind::Hostile),
        "VPGG" => ("Guisbourne", CaptionKind::Hostile),
        "VPGL" => ("Longchamp", CaptionKind::Hostile),
        "VPSK" => ("Scathlock", CaptionKind::Hostile),
        "VPPJ" => ("Prince John", CaptionKind::Hostile),
        "VPGD" => ("Godwin", CaptionKind::Ally),
        "VPRA" => ("Ranulph", CaptionKind::Ally),
        _ => ("Voice", CaptionKind::Civilian),
    };
    (name.to_string(), kind)
}

/// Draw active voice captions neatly stacked above the bottom portrait bar **[eng]**.
pub fn draw_voice_captions<T: RenderTarget>(
    ui: &mut Ui<T>,
    captions: &VoiceCaptions,
    view: (i32, i32),
    above_beggar_caption: bool,
    palette: ColorPalette,
) -> Result<()> {
    if captions.is_empty() {
        return Ok(());
    }
    let font = ui.sys.font("ActiveShortBriefing");
    let line_h = font.height as i32 + 5;
    let lines: Vec<(String, Rgba)> = captions
        .entries()
        .iter()
        .map(|e| {
            let dot = match e.kind {
                CaptionKind::Hero | CaptionKind::Ally => {
                    if palette.is_colorblind() { (64, 195, 255, 255) } else { (96, 232, 88, 255) }
                }
                CaptionKind::Hostile => {
                    if palette.is_colorblind() { (235, 105, 0, 255) } else { (245, 78, 62, 255) }
                }
                CaptionKind::Civilian => (180, 215, 245, 255),
            };
            (format!("{}: {}", e.speaker, e.text), dot)
        })
        .collect();
    let max_w = lines.iter().map(|(s, _)| font.measure_line(s)).max().unwrap_or(0);
    let w = (max_w + 34).min(view.0 - 32).max(120);
    let h = lines.len() as i32 * line_h + 12;
    let bottom_pad = if above_beggar_caption { 208 } else { 154 };
    let r = RectI::new((view.0 - w) / 2, (view.1 - bottom_pad - h).max(68), w, h);
    ui.panel(r, (18, 15, 11, 224), (176, 146, 78, 235))?;
    let mut y = r.y + 7;
    for (text, dot) in &lines {
        ui.fill(FRect::new((r.x + 10) as f32, (y + (font.height as i32 - 6) / 2) as f32, 6.0, 6.0), *dot)?;
        ui.text(font, text, r.x + 22, y)?;
        y += line_h;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn palette_config_roundtrip_and_distinct_colorblind_signals() {
        for p in ColorPalette::ALL {
            assert_eq!(ColorPalette::from_config_str(p.config_str()), Some(p));
        }
        assert_eq!(ColorPalette::from_config_str("unknown"), None);

        let std = ColorPalette::Standard;
        let cb = ColorPalette::ColorBlind;
        // Standard guard calm cone is green; colour-blind calm cone is sky blue (blue > green > red).
        let std_calm = std.cone_color(main_state::DEFAULT, Role::Guard);
        let cb_calm = cb.cone_color(main_state::DEFAULT, Role::Guard);
        assert!(std_calm.g > std_calm.b && std_calm.g > std_calm.r);
        assert!(cb_calm.b > cb_calm.g && cb_calm.b > cb_calm.r);

        // Colour-blind enemy vs ally minimap dots use opposing warm/cool channels.
        let enemy = cb.minimap_dot(MinimapDotKind::Enemy);
        let ally = cb.minimap_dot(MinimapDotKind::Ally);
        assert!(enemy.0 > enemy.2 + 150, "enemy dot should be warm orange: {enemy:?}");
        assert!(ally.2 > ally.0 + 150, "ally dot should be cool blue: {ally:?}");

        // Walk overlay usable vs blocked doors differ cleanly on blue vs orange channels.
        let open = cb.walk_door(true);
        let shut = cb.walk_door(false);
        assert!(open.b > open.r + 150 && shut.r > shut.b + 150);

        // Net throw arc normal vs warn swap from cyan/pink to blue/orange.
        let (ok, warn) = (cb.throw_arc(false), cb.throw_arc(true));
        assert!(ok.2 > ok.0 + 150 && warn.0 > warn.2 + 150);

        // Team health bar swaps green/red to blue/orange.
        let (full, hurt) = (cb.team_health_bar(true), cb.team_health_bar(false));
        assert!(full.2 > full.0 + 150 && hurt.0 > hurt.2 + 150);
    }

    #[test]
    fn cursor_rgba_remap_shifts_green_to_blue_and_red_to_orange() {
        let mut px = vec![
            30, 220, 30, 255, // pure green -> sky blue
            220, 25, 25, 255, // pure red -> vermilion-orange
            180, 180, 180, 255, // grey -> unchanged
            0, 255, 0, 0, // transparent -> untouched
        ];
        remap_cursor_rgba(&mut px);
        assert!(px[2] > px[0] + 150, "green remapped to blue: {:?}", &px[0..4]);
        assert!(px[4] == 220 && px[5] >= 95 && px[6] < 30, "red remapped to orange: {:?}", &px[4..8]);
        assert_eq!(&px[8..12], &[180, 180, 180, 255]);
        assert_eq!(&px[12..16], &[0, 255, 0, 0]);
    }

    #[test]
    fn voice_captions_dedup_cap_and_expire() {
        let mut cap = VoiceCaptions::default();
        cap.push("Guard", "Raises the alarm!", CaptionKind::Hostile);
        cap.push("Guard", "Raises the alarm!", CaptionKind::Hostile);
        assert_eq!(cap.entries().len(), 1);
        cap.push("Robin Hood", "Out of ammunition!", CaptionKind::Hero);
        cap.push("Civilian", "Calls a guard!", CaptionKind::Civilian);
        cap.push("Officer", "Spotted a hero!", CaptionKind::Hostile);
        assert_eq!(cap.entries().len(), MAX_CAPTIONS);
        assert_eq!(cap.entries().front().unwrap().speaker, "Robin Hood");
        for _ in 0..CAPTION_TICKS {
            cap.tick();
        }
        assert!(cap.is_empty());
    }

    #[test]
    fn voice_captions_cover_alerts_and_skip_noisy_grunts_and_beggars() {
        assert_eq!(bark_caption_text(false, npc_sit::SD_ALARM), Some("Raises the alarm!"));
        assert_eq!(bark_caption_text(false, npc_sit::CV_CALL_GUARD), Some("Calls a guard!"));
        assert_eq!(bark_caption_text(true, pc_sit::OUT_OF_AMMO), Some("Out of ammunition!"));
        assert_eq!(bark_caption_text(true, pc_sit::SELECTED), None);
        assert_eq!(bark_caption_text(true, pc_sit::STRIKE_LOW), None);
        // Beggar replies 99..=102 are already captioned by `Hud::beggar_caption`.
        for sit in 99..=102 {
            assert_eq!(bark_caption_text(false, sit), None);
        }
    }

    #[test]
    fn voice_captions_render_headless() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut cap = VoiceCaptions::default();
        let robin = scene.heroes()[0];
        cap.push_bark(&scene, &sys, robin, "PCRH", pc_sit::OUT_OF_AMMO, true);
        cap.push("Guard", "Raises the alarm!", CaptionKind::Hostile);
        assert_eq!(cap.entries().len(), 2);
        let (_, empty) = crate::ui::paint::headless(&sys, (1024, 768), |_| Ok(()));
        let (_, drawn) = crate::ui::paint::headless(&sys, (1024, 768), |ui| {
            draw_voice_captions(ui, &cap, (1024, 768), false, ColorPalette::ColorBlind)
        });
        assert_ne!(empty, drawn);
    }
}
