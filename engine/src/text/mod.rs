//! UI text, bitmap fonts, level briefings, cursors, HUD assets, and popup overlays.
//!
//! Public entry points for engine/script integration:
//! - [`TextSystem::load(&GameData)`] — loads `DEFAULT.RES`, `Level.res`, `.bfn`/`.tfn` fonts,
//!   `manager.cfg` font roles, and all `.red` briefings.
//! - [`Popups`] — queue/overlay of active popup messages (`Popups::push(text_id, speaker, ticks)`
//!   and `Popups::draw(canvas, &mut renderer, &sys)`).
//! - [`TextRenderer`] — SDL3 bitmap font text drawing, word wrapping, and scroll/popup rendering.

pub mod layout;
pub mod render;

pub use layout::wrap_text;
pub use render::TextRenderer;

use crate::formats::bfn::{BitmapFont, FontRole, TtfFont, parse_manager_cfg};
use crate::formats::reader::latin1;
use crate::formats::red::{BriefingRecord, speaker_name};
use crate::formats::sres::{CursorMeta, ResArchive, ResBody, ResImage, ResTag};
use crate::gamedata::GameData;
use anyhow::{Context, Result};
use sdl3::render::{Canvas, RenderTarget};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Default popup duration in game ticks (150 ticks = 6.0 s at 25 ticks/s).
pub const DEFAULT_POPUP_TICKS: u64 = 150;

/// Horizontal rolled parchment scroll in `DEFAULT.RES` (400×200).
pub const SCROLL_PARCHMENT_ID: u32 = 0x26;
/// Wide top-and-bottom rolled parchment scroll in `DEFAULT.RES` (496×200).
pub const WIDE_SCROLL_PARCHMENT_ID: u32 = 0xa2;
/// Tall rolled parchment scroll in `DEFAULT.RES` (496×463).
pub const TALL_SCROLL_PARCHMENT_ID: u32 = 0x93;
/// Torn parchment note in `DEFAULT.RES` (220×100).
pub const NOTE_PARCHMENT_ID: u32 = 0x85;

/// Identifiable in-game HUD frame pieces in `DEFAULT.RES`.
pub const HUD_FRAME_IDS: &[(u32, &str)] = &[
    (0x2e, "hud_top_left"),
    (0x2f, "hud_top_right"),
    (0x30, "hud_bottom_left"),
    (0x31, "hud_bottom_right"),
    (0x32, "hud_bottom_filler"),
    (0x33, "hud_bottom_center"),
    (0xbf, "hud_bar_nptf"),
    (0x11b, "hud_divider"),
];

/// Cursor entry decoded from `DEFAULT.RES` (`CUR ` tag).
#[derive(Debug, Clone, Copy)]
pub struct CursorEntry<'a> {
    pub id: u32,
    pub meta: CursorMeta,
    pub frames: &'a [ResImage],
}

/// Identified HUD frame entry from `DEFAULT.RES`.
#[derive(Debug, Clone, Copy)]
pub struct HudPiece<'a> {
    pub id: u32,
    pub name: &'static str,
    pub slot: u8,
    pub image: &'a ResImage,
}

/// Summary returned by [`TextSystem::export_cursors_and_hud`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ExportStats {
    pub cursor_entries: usize,
    pub cursor_frames: usize,
    pub hud_images: usize,
}

/// Resolved text + optional portrait id for a popup.
pub struct ResolvedPopup {
    pub text: Option<String>,
    pub portrait_id: Option<u32>,
}

/// Loaded text, font, briefing, cursor, and UI image assets.
pub struct TextSystem {
    pub default_res: ResArchive,
    pub level_res: ResArchive,
    pub actors_res: Option<ResArchive>,
    pub roles: HashMap<String, FontRole>,
    pub fonts: HashMap<String, BitmapFont>,
    pub ttf_fonts: HashMap<String, TtfFont>,
    pub briefings: HashMap<String, BriefingRecord>,
    pub active_briefing: Option<String>,
}

fn find_level_res(gd: &GameData) -> Result<PathBuf> {
    if let Some(p) = gd.find(&["DATA", "Text", "Level.res"]) {
        return Ok(p);
    }
    if let Some(p) = gd.find(&["2047", "data", "Text", "Level.res"]) {
        return Ok(p);
    }
    // Fallback: scan any language overlay directory under root (e.g. <lcid>/data/Text/Level.res).
    if let Ok(entries) = std::fs::read_dir(&gd.root) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                for sub in ["data", "DATA"] {
                    let candidate = p.join(sub).join("Text").join("Level.res");
                    if candidate.is_file() {
                        return Ok(candidate);
                    }
                }
            }
        }
    }
    gd.require(&["DATA", "Text", "Level.res"])
}

impl TextSystem {
    /// Load `DEFAULT.RES`, `Level.res`, `actors.res`, fonts + `manager.cfg`, and `.red` briefings.
    pub fn load(gd: &GameData) -> Result<Self> {
        let default_res = ResArchive::parse(&gd.read(&["DATA", "Interface", "DEFAULT.RES"])?)
            .context("parsing DEFAULT.RES")?;
        let level_res_path = find_level_res(gd)?;
        let level_res = ResArchive::parse(
            &std::fs::read(&level_res_path)
                .with_context(|| format!("reading {}", level_res_path.display()))?,
        )
        .context("parsing Level.res")?;
        let actors_res = gd
            .find(&["DATA", "Sounds", "Exclamations", "actors.res"])
            .or_else(|| gd.find(&["DATA", "Text", "actors.res"]))
            .and_then(|p| std::fs::read(&p).ok())
            .and_then(|b| ResArchive::parse(&b).ok());

        let font_dir = gd.require(&["DATA", "Interface", "Fonts"])?;
        let mut fonts = HashMap::new();
        let mut ttf_fonts = HashMap::new();
        for entry in std::fs::read_dir(&font_dir)?.flatten() {
            let p = entry.path();
            let Some(fname) = p.file_name().and_then(|s| s.to_str()) else { continue };
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            let key = fname.to_ascii_lowercase();
            match ext.as_str() {
                "bfn" | "fnt" => {
                    let f = BitmapFont::parse(&std::fs::read(&p)?)
                        .with_context(|| format!("parsing {}", p.display()))?;
                    fonts.insert(key, f);
                }
                "tfn" => {
                    let t = TtfFont::parse(&std::fs::read(&p)?)
                        .with_context(|| format!("parsing {}", p.display()))?;
                    ttf_fonts.insert(key, t);
                }
                _ => {}
            }
        }

        let mut roles = HashMap::new();
        if let Some(cfg_path) = gd.find(&["DATA", "Interface", "Fonts", "manager.cfg"]) {
            let cfg_text = latin1(&std::fs::read(&cfg_path)?);
            for r in parse_manager_cfg(&cfg_text)? {
                roles.insert(r.role.to_ascii_lowercase(), r);
            }
        }

        let mut briefings = HashMap::new();
        if let Some(text_dir) = gd.find(&["DATA", "Text"]) {
            for entry in std::fs::read_dir(&text_dir)?.flatten() {
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("red")) {
                    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                    let rec = BriefingRecord::parse(&std::fs::read(&p)?)
                        .with_context(|| format!("parsing {}", p.display()))?;
                    if let Some(code) = stem.strip_prefix("rhlevel") {
                        briefings.insert(code.to_string(), rec.clone());
                    }
                    briefings.insert(stem, rec);
                }
            }
        }

        Ok(Self {
            default_res,
            level_res,
            actors_res,
            roles,
            fonts,
            ttf_fonts,
            briefings,
            active_briefing: None,
        })
    }

    /// Look up a bitmap font by `manager.cfg` role name (e.g. `"PopupScroll"`) or filename
    /// (e.g. `"Scroll.bfn"`), case-insensitively.
    pub fn font(&self, role_or_file: &str) -> Option<&BitmapFont> {
        let key = role_or_file.to_ascii_lowercase();
        if let Some(role) = self.roles.get(&key)
            && let Some(bfn) = &role.bitmap_font
            && let Some(f) = self.fonts.get(&bfn.to_ascii_lowercase())
        {
            return Some(f);
        }
        self.fonts.get(&key)
    }

    /// Look up a `TEXT` entry's strings by resource id (searches `Level.res` then `DEFAULT.RES`).
    pub fn text_strings(&self, id: u32) -> Option<&[String]> {
        self.level_res.text(id).or_else(|| self.default_res.text(id))
    }

    /// Look up a specific line within a `TEXT` entry.
    pub fn text(&self, id: u32, index: usize) -> Option<&str> {
        self.text_strings(id)?.get(index).map(String::as_str)
    }

    /// Look up a `PIC ` image by resource id (searches `DEFAULT.RES` then `Level.res`).
    pub fn pic(&self, id: u32) -> Option<&ResImage> {
        self.default_res.pic(id).or_else(|| self.level_res.pic(id))
    }

    /// Look up frame `frame` of a `PICC` strip by resource id (searches `DEFAULT.RES` then `Level.res`).
    pub fn picc_frame(&self, id: u32, frame: usize) -> Option<&ResImage> {
        self.default_res
            .picc(id)
            .or_else(|| self.level_res.picc(id))
            .and_then(|frames| frames.get(frame))
    }

    /// Look up a popup / dialogue portrait by resource id (`PIC ` or frame 0 of a `PICC` strip).
    pub fn portrait(&self, id: u32) -> Option<&ResImage> {
        self.portrait_frame(id, 0)
    }

    /// [`Self::portrait`] with frame `frame` of a `PICC` strip (frame 0 when it has no such frame).
    pub fn portrait_frame(&self, id: u32, frame: usize) -> Option<&ResImage> {
        self.pic(id).or_else(|| self.picc_frame(id, frame)).or_else(|| self.picc_frame(id, 0))
    }

    /// Look up a `.red` briefing by two-letter code (`"HA"`) or stem (`"RHLevelHA"`).
    pub fn briefing(&self, code_or_stem: &str) -> Option<&BriefingRecord> {
        self.briefings.get(&code_or_stem.to_ascii_lowercase())
    }

    /// Set the active `.red` briefing used when resolving short hint indices (`id < 1000`).
    pub fn set_briefing(&mut self, code_or_stem: &str) -> bool {
        let key = code_or_stem.to_ascii_lowercase();
        if self.briefings.contains_key(&key) {
            self.active_briefing = Some(key);
            true
        } else {
            false
        }
    }

    /// Best-effort mapping from a mission name (e.g. `"H01_Lin_VL"`, `"Emb01_FoA_EC"`) to its
    /// `.red` briefing code.
    pub fn set_mission(&mut self, mission: &str) -> bool {
        if let Some(code) = mission_to_red_code(mission) {
            return self.set_briefing(code);
        }
        false
    }

    /// Resolve a popup entry into displayable text and an optional portrait `PIC ` id.
    pub fn resolve_popup_entry(&self, popup: &Popup) -> ResolvedPopup {
        if let Some(txt) = &popup.text_override {
            return ResolvedPopup {
                text: Some(txt.clone()),
                portrait_id: popup.portrait_id,
            };
        }

        // Script hint indices (< 1000) resolve via the active .red briefing if set.
        if popup.text_id < 1000
            && popup.line_index.is_none()
            && let Some(bkey) = &self.active_briefing
            && let Some(b) = self.briefings.get(bkey)
            && let Some(hints) = self.text_strings(b.hints.text_id)
            && let Some(line) = hints.get(popup.text_id as usize)
        {
            let pic = popup
                .portrait_id
                .or_else(|| b.hints.picture_ids.get(popup.text_id as usize).copied());
            return ResolvedPopup { text: Some(line.clone()), portrait_id: pic };
        }

        let Some(strings) = self.text_strings(popup.text_id) else {
            return ResolvedPopup { text: None, portrait_id: popup.portrait_id };
        };

        let text = if let Some(idx) = popup.line_index {
            strings.get(idx).cloned()
        } else if strings.len() == 1 {
            Some(strings[0].clone())
        } else {
            let parts: Vec<&str> = strings
                .iter()
                .map(String::as_str)
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("NOTUSED") && !s.eq_ignore_ascii_case("not used"))
                .collect();
            if parts.is_empty() {
                strings.first().cloned()
            } else {
                Some(parts.join("\n"))
            }
        };

        let portrait_id = popup.portrait_id.or_else(|| {
            self.briefings
                .values()
                .find(|b| b.title_text_id == popup.text_id)
                .map(|b| b.picture_id)
        });

        ResolvedPopup { text, portrait_id }
    }

    /// Resolve a `.red` dialogue line `(briefing_code, dialog_idx, line_idx)` into
    /// `(speaker_name, text, portrait_id)`.
    ///
    /// Uses `Game.exe`'s per-speaker `DEFAULT.RES` `PICC` portrait table (`0x6b0b6c`,
    /// `0x52b5dd..0x52b5f6`) **[bin]**, falling back to the briefing's `picture_id` if absent.
    pub fn dialog_line(
        &self,
        briefing_code: &str,
        dialog_idx: usize,
        line_idx: usize,
    ) -> Option<(&'static str, &str, u32)> {
        let b = self.briefing(briefing_code)?;
        let d = b.dialogs.get(dialog_idx)?;
        let txt = self.text(d.text_id, line_idx)?;
        let code = d.speakers.get(line_idx).copied();
        let sp = code.and_then(speaker_name).unwrap_or("Unknown");
        let portrait_id = code
            .map(crate::formats::red::speaker_portrait_id)
            .filter(|&pid| self.portrait(pid).is_some())
            .unwrap_or(b.picture_id);
        Some((sp, txt, portrait_id))
    }

    /// All mouse cursor (`CUR `) entries from `DEFAULT.RES`.
    pub fn cursors(&self) -> impl Iterator<Item = CursorEntry<'_>> {
        self.default_res.cursors().map(|(id, meta, frames)| CursorEntry { id, meta, frames })
    }

    /// Single mouse cursor (`CUR `) entry by resource id.
    pub fn cursor(&self, id: u32) -> Option<CursorEntry<'_>> {
        let e = self.default_res.get(id)?;
        match &e.body {
            ResBody::Cur { meta, frames } => Some(CursorEntry { id, meta: *meta, frames }),
            _ => None,
        }
    }

    /// All identifiable HUD frame pieces in `DEFAULT.RES`.
    pub fn hud_frames(&self) -> Vec<HudPiece<'_>> {
        let mut out = Vec::new();
        for &(id, name) in HUD_FRAME_IDS {
            let Some(e) = self.default_res.get(id) else { continue };
            match e.tag {
                ResTag::Pic => {
                    if let ResBody::Pic(im) = &e.body {
                        out.push(HudPiece { id, name, slot: 0, image: im });
                    }
                }
                ResTag::Nptf => {
                    if let ResBody::Masked { slots, .. } = &e.body {
                        for (slot, im) in slots {
                            out.push(HudPiece { id, name, slot: *slot, image: im });
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Decode and export every cursor frame and HUD frame image as RGBA PNGs under `out_dir`.
    pub fn export_cursors_and_hud(&self, out_dir: &Path) -> Result<ExportStats> {
        let cur_dir = out_dir.join("cursors");
        let hud_dir = out_dir.join("hud");
        std::fs::create_dir_all(&cur_dir)?;
        std::fs::create_dir_all(&hud_dir)?;
        let mut stats = ExportStats::default();

        for cur in self.cursors() {
            stats.cursor_entries += 1;
            for (fi, im) in cur.frames.iter().enumerate() {
                let path = cur_dir.join(format!("cur_{:03x}_{}.png", cur.id, fi));
                write_rgba_png(&path, im.width as u32, im.height as u32, &im.decode_rgba()?)?;
                stats.cursor_frames += 1;
            }
        }

        for piece in self.hud_frames() {
            let suffix = if piece.slot == 0 {
                String::new()
            } else {
                format!("_s{}", piece.slot)
            };
            let path = hud_dir.join(format!("{}_{:03x}{suffix}.png", piece.name, piece.id));
            write_rgba_png(
                &path,
                piece.image.width as u32,
                piece.image.height as u32,
                &piece.image.decode_rgba()?,
            )?;
            stats.hud_images += 1;
        }
        Ok(stats)
    }
}

/// Write an RGBA8888 buffer as a PNG file (pure Rust, no SDL dependency).
pub fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    let file = std::io::BufWriter::new(
        std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?,
    );
    let mut enc = png::Encoder::new(file, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(())
}

/// Active popup overlay item.
#[derive(Debug, Clone)]
pub struct Popup {
    pub text_id: u32,
    pub line_index: Option<usize>,
    pub text_override: Option<String>,
    pub speaker: Option<String>,
    pub portrait_id: Option<u32>,
    /// Frame of a `PICC` portrait (the mouth of a speaker, `ui::dialogue::Mouth`).
    pub portrait_frame: usize,
    pub remaining_ticks: u64,
}

/// Queue of active timed popup messages for the script runtime and viewer overlay.
#[derive(Debug, Clone, Default)]
pub struct Popups {
    entries: Vec<Popup>,
}

impl Popups {
    pub fn new() -> Self {
        Self::default()
    }

    /// Show `text_id` (a `Level.res` / `DEFAULT.RES` id, or a `.red` hint index when `< 1000`)
    /// with optional `speaker` name for `ticks` game ticks (25 ticks = 1 second).
    pub fn push(&mut self, text_id: u32, speaker: Option<&str>, ticks: u64) {
        if ticks == 0 {
            return;
        }
        self.entries.push(Popup {
            text_id,
            line_index: None,
            text_override: None,
            speaker: speaker.map(str::to_string),
            portrait_id: None,
            portrait_frame: 0,
            remaining_ticks: ticks,
        });
    }

    /// Show a specific string `line` within multi-string `TEXT` entry `text_id`.
    pub fn push_line(&mut self, text_id: u32, line: usize, speaker: Option<&str>, ticks: u64) {
        if ticks == 0 {
            return;
        }
        self.entries.push(Popup {
            text_id,
            line_index: Some(line),
            text_override: None,
            speaker: speaker.map(str::to_string),
            portrait_id: None,
            portrait_frame: 0,
            remaining_ticks: ticks,
        });
    }

    /// Show a literal string with optional speaker and portrait `PIC` id.
    pub fn push_custom(
        &mut self,
        text: impl Into<String>,
        speaker: Option<&str>,
        portrait_id: Option<u32>,
        ticks: u64,
    ) {
        if ticks == 0 {
            return;
        }
        self.entries.push(Popup {
            text_id: 0,
            line_index: None,
            text_override: Some(text.into()),
            speaker: speaker.map(str::to_string),
            portrait_id,
            portrait_frame: 0,
            remaining_ticks: ticks,
        });
    }

    /// Show frame `frame` of the portraits that have several.
    pub fn set_portrait_frame(&mut self, frame: usize) {
        self.entries.iter_mut().for_each(|p| p.portrait_frame = frame);
    }

    /// Advance popup timers by 1 tick (40 ms) and remove expired entries.
    pub fn tick(&mut self) {
        self.advance(1);
    }

    /// Advance popup timers by `ticks` and remove expired entries.
    pub fn advance(&mut self, ticks: u64) {
        for p in &mut self.entries {
            p.remaining_ticks = p.remaining_ticks.saturating_sub(ticks);
        }
        self.entries.retain(|p| p.remaining_ticks > 0);
    }

    pub fn active(&self) -> &[Popup] {
        &self.entries
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Draw all active popups onto `canvas`.
    pub fn draw<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        renderer: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
    ) -> Result<()> {
        renderer.draw_popups(canvas, sys, self)
    }
}

pub fn mission_to_red_code(mission: &str) -> Option<&'static str> {
    let prefix = mission.split('_').next().unwrap_or(mission);
    match prefix.to_ascii_lowercase().as_str() {
        "str01" => Some("aa"),
        "str02" => Some("ab"),
        "str03" => Some("ac"),
        "emb01" => Some("ea"),
        "emb02" => Some("eb"),
        "emb03" => Some("ec"),
        "emb04" => Some("ed"),
        "emb05" => Some("ee"),
        "emb06" => Some("ef"),
        "emb07" => Some("eg"),
        "emb08" => Some("eh"),
        "emb09" => Some("ei"),
        "embtut" => Some("ez"),
        "h01" => Some("ha"),
        "h02" => Some("hb"),
        "h03" => Some("hc"),
        "h04" => Some("hd"),
        "h05" => Some("he"),
        "h07" => Some("hf"),
        "h09" => Some("hg"),
        "h10" => Some("hh"),
        "h12" => Some("hi"),
        "sherwood" => Some("hq"),
        "sherwoodoutro" => Some("vo"),
        "s01" => Some("sa"),
        "s02" => Some("sb"),
        "s03" => Some("sc"),
        "s04" => Some("sd"),
        "s05" => Some("se"),
        "tac01" => Some("ta"),
        "tac02" => Some("tb"),
        "tac03" => Some("tc"),
        "tac04" => Some("td"),
        "tac05" => Some("te"),
        "tac06" => Some("tf"),
        "tac17" => Some("tq"),
        "tac18" => Some("tr"),
        "tac19" => Some("ts"),
        "tac21" => Some("tu"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn loads_text_system_and_exports_cursors_and_hud_pngs() {
        let Some(gd) = test_game_data() else { return };
        let mut sys = TextSystem::load(&gd).unwrap();
        assert_eq!(sys.fonts.len(), 11);
        assert_eq!(sys.ttf_fonts.len(), 16);
        assert!(sys.font("PopupScroll").is_some());
        assert!(sys.font("Dialogue").is_some());

        // Resolve Level.res text directly and via .red hint index
        assert_eq!(sys.text(0xf4240, 0), Some("Free Lincoln"));
        assert!(sys.set_mission("H01_Lin_VL"));
        let mut popups = Popups::new();
        popups.push(0, Some("Godwin"), 50);
        assert_eq!(popups.active().len(), 1);
        let res = sys.resolve_popup_entry(&popups.active()[0]);
        assert!(res.text.unwrap().contains("Young Robin of Locksley"));
        assert!(res.portrait_id.is_some());

        popups.advance(50);
        assert!(popups.active().is_empty());

        // Export cursors & HUD frames to a temp directory and check PNG headers
        let out = std::env::temp_dir().join(format!("rh_ui_export_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let stats = sys.export_cursors_and_hud(&out).unwrap();
        assert_eq!(stats.cursor_entries, 79);
        assert_eq!(stats.cursor_frames, 101);
        assert!(stats.hud_images >= 8);
        let sample = std::fs::read(out.join("cursors/cur_011_0.png")).unwrap();
        assert!(sample.starts_with(b"\x89PNG\r\n\x1a\n"));
        let _ = std::fs::remove_dir_all(&out);
    }
}
