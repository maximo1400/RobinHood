//! Bitmap fonts, .red briefings and timed popups from DEFAULT.RES and Level.res.

pub mod layout;
pub mod lettering;

pub use layout::{block_height, wrap_text};

use crate::formats::bfn::{BitmapFont, parse_manager_cfg};
use crate::formats::reader::latin1;
use crate::formats::red::{BriefingRecord, speaker_name};
use crate::formats::sres::{CursorMeta, ResArchive, ResBody, ResImage};
use crate::gamedata::GameData;
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;
use std::path::{Path, PathBuf};


const HUD_FRAME_IDS: &[(u32, &str)] = &[
    (0x2e, "hud_top_left"),
    (0x2f, "hud_top_right"),
    (0x30, "hud_bottom_left"),
    (0x31, "hud_bottom_right"),
    (0x32, "hud_bottom_filler"),
    (0x33, "hud_bottom_center"),
    (0xbf, "hud_bar_nptf"),
    (0x11b, "hud_divider"),
];

#[derive(Debug, Clone, Copy)]
pub struct CursorEntry<'a> {
    pub id: u32,
    pub meta: CursorMeta,
    pub frames: &'a [ResImage],
}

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

#[derive(Clone)]
pub struct TextSystem {
    pub default_res: ResArchive,
    pub level_res: ResArchive,
    /// Lower-case font role → lower-case file.
    roles: HashMap<String, String>,
    fonts: HashMap<String, BitmapFont>,
    /// New lettering by the file it stands for; empty when switched off **[eng]**.
    remade: HashMap<String, BitmapFont>,
    briefings: HashMap<String, BriefingRecord>,
    pub active_briefing: Option<String>,
}

/// `Level.res`, else the one of a language overlay directory (`<lcid>/data/Text/Level.res`).
fn find_level_res(gd: &GameData) -> Result<PathBuf> {
    let in_overlay = || {
        let dirs = std::fs::read_dir(&gd.root).ok()?.flatten().map(|e| e.path());
        dirs.flat_map(|d| ["data", "DATA"].map(|sub| d.join(sub).join("Text/Level.res"))).find(|p| p.is_file())
    };
    gd.find(&["DATA", "Text", "Level.res"])
        .or_else(|| gd.find_lang(&["Text", "Level.res"]))
        .or_else(in_overlay)
        .map_or_else(|| gd.require(&["DATA", "Text", "Level.res"]), Ok)
}

/// Parse every file of `dir` with one of the extensions `exts`, by its lower-case name.
fn read_all<F>(dir: &Path, exts: &[&str], parse: fn(&[u8]) -> Result<F>) -> Result<Vec<(String, F)>> {
    let mut out = Vec::new();
    for p in std::fs::read_dir(dir)?.flatten().map(|e| e.path()) {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if exts.iter().any(|x| name.ends_with(x)) {
            out.push((name, parse(&std::fs::read(&p)?).with_context(|| format!("parsing {}", p.display()))?));
        }
    }
    Ok(out)
}

fn briefing_key(code_or_stem: &str) -> String {
    code_or_stem.to_ascii_lowercase().trim_start_matches("rhlevel").to_string()
}

impl TextSystem {
    pub fn load(gd: &GameData) -> Result<Self> {
        #[cfg(test)]
        {
            use std::sync::{Mutex, OnceLock};
            static CACHE: OnceLock<Mutex<HashMap<PathBuf, TextSystem>>> = OnceLock::new();
            let lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            if let Some(cached) = lock.lock().unwrap().get(&gd.root) {
                return Ok(cached.clone());
            }
            let sys = Self::load_uncached(gd)?;
            lock.lock().unwrap().entry(gd.root.clone()).or_insert_with(|| sys.clone());
            return Ok(sys);
        }
        #[cfg(not(test))]
        Self::load_uncached(gd)
    }

    fn load_uncached(gd: &GameData) -> Result<Self> {
        let default_res = ResArchive::parse(&gd.read(&["DATA", "Interface", "DEFAULT.RES"])?).context("parsing DEFAULT.RES")?;
        let level_res = ResArchive::parse(&std::fs::read(find_level_res(gd)?)?).context("parsing Level.res")?;
        let mut fonts: HashMap<String, BitmapFont> = read_all(&gd.require(&["DATA", "Interface", "Fonts"])?, &[".bfn", ".fnt"], BitmapFont::parse)?.into_iter().collect();
        // Several files bear the same name inside (the buttons' two), and textures are kept by name.
        fonts.iter_mut().for_each(|(file, font)| font.name.clone_from(file));

        let mut roles = HashMap::new();
        if let Some(cfg) = gd.find(&["DATA", "Interface", "Fonts", "manager.cfg"]) {
            for r in parse_manager_cfg(&latin1(&std::fs::read(cfg)?))? {
                roles.extend(r.bitmap_font.map(|f| (r.role.to_ascii_lowercase(), f.to_ascii_lowercase())));
            }
        }

        let mut briefings = HashMap::new();
        if let Some(dir) = gd.find(&["DATA", "Text"]) {
            for (name, rec) in read_all(&dir, &[".red"], BriefingRecord::parse)? {
                briefings.insert(briefing_key(name.trim_end_matches(".red")), rec);
            }
        }

        let sys = Self { default_res, level_res, roles, fonts, remade: HashMap::new(), briefings, active_briefing: None };
        ensure!(sys.find_font("PopupScroll").is_some(), "no font for PopupScroll");
        Ok(sys)
    }

    fn find_font(&self, role: &str) -> Option<&BitmapFont> {
        let file = self.roles.get(&role.to_ascii_lowercase())?;
        self.remade.get(file).or_else(|| self.fonts.get(file))
    }

    /// Are the new lettering and interface pictures wanted?
    pub fn remade(&self) -> bool {
        !self.remade.is_empty()
    }

    /// Use the new [`lettering`] instead of the original bitmap fonts.
    pub fn set_remade(&mut self, on: bool) {
        if !on {
            self.remade.clear();
        } else if self.remade.is_empty() {
            crate::ui::icons::load_ahead();
            let new = |(file, font): (&String, &BitmapFont)| Some((file.clone(), lettering::Letters::like(file, font)?));
            // A thread for each of the few fonts: all together they take a fifth of a second.
            self.remade = std::thread::scope(|s| {
                let all: Vec<_> = self.fonts.iter().map(|font| s.spawn(move || new(font))).collect();
                all.into_iter().filter_map(|t| t.join().expect("lettering")).collect()
            });
        }
    }

    /// The font of a `manager.cfg` role, else that of `PopupScroll`.
    pub fn font(&self, role: &str) -> &BitmapFont {
        self.find_font(role).or_else(|| self.find_font("PopupScroll")).expect("checked by load")
    }

    pub fn text_strings(&self, id: u32) -> Option<&[String]> {
        self.level_res.text(id).or_else(|| self.default_res.text(id))
    }

    pub fn text(&self, id: u32, index: usize) -> Option<&str> {
        self.text_strings(id)?.get(index).map(String::as_str)
    }

    pub fn pic(&self, id: u32) -> Option<&ResImage> {
        self.default_res.pic(id).or_else(|| self.level_res.pic(id))
    }

    pub fn picc_frame(&self, id: u32, frame: usize) -> Option<&ResImage> {
        self.default_res
            .picc(id)
            .or_else(|| self.level_res.picc(id))
            .and_then(|frames| frames.get(frame))
    }

    pub fn portrait(&self, id: u32) -> Option<&ResImage> {
        self.portrait_frame(id, 0)
    }

    /// [`Self::portrait`] with frame `frame` of a `PICC` strip (frame 0 when it has no such frame).
    pub fn portrait_frame(&self, id: u32, frame: usize) -> Option<&ResImage> {
        self.pic(id).or_else(|| self.picc_frame(id, frame)).or_else(|| self.picc_frame(id, 0))
    }

    /// The briefing of a code (`"HA"`) or file stem (`"RHLevelHA"`).
    pub fn briefing(&self, code_or_stem: &str) -> Option<&BriefingRecord> {
        self.briefings.get(&briefing_key(code_or_stem))
    }

    pub fn set_briefing(&mut self, code_or_stem: &str) -> bool {
        let found = self.briefing(code_or_stem).is_some();
        if found {
            self.active_briefing = Some(briefing_key(code_or_stem));
        }
        found
    }

    /// Make the `.red` briefing of a mission name (such as `"H01_Lin_VL"`) the active one.
    pub fn set_mission(&mut self, mission: &str) -> bool {
        mission_to_red_code(mission).is_some_and(|code| self.set_briefing(code))
    }

    pub fn resolve_popup_entry(&self, popup: &Popup) -> ResolvedPopup {
        let portrait_id = popup.portrait_id;
        if popup.text_override.is_some() {
            return ResolvedPopup { text: popup.text_override.clone(), portrait_id };
        }
        // Script hint indices (< 1000) are lines of the active briefing.
        let index = popup.text_id as usize;
        if index < 1000
            && popup.line_index.is_none()
            && let Some(b) = self.active_briefing.as_ref().and_then(|b| self.briefings.get(b))
            && let Some(line) = self.text(b.hints.text_id, index)
        {
            let portrait_id = portrait_id.or_else(|| b.hints.picture_ids.get(index).copied());
            return ResolvedPopup { text: Some(line.to_string()), portrait_id };
        }
        let Some(strings) = self.text_strings(popup.text_id) else { return ResolvedPopup { text: None, portrait_id } };
        let text = match (popup.line_index, strings) {
            (Some(i), _) => strings.get(i).cloned(),
            (None, [one]) => Some(one.clone()),
            _ => {
                let unused = |s: &str| s.is_empty() || s.eq_ignore_ascii_case("NOTUSED") || s.eq_ignore_ascii_case("not used");
                let parts: Vec<&str> = strings.iter().map(String::as_str).filter(|s| !unused(s)).collect();
                if parts.is_empty() { strings.first().cloned() } else { Some(parts.join("\n")) }
            }
        };
        let of_title = || self.briefings.values().find(|b| b.title_text_id == popup.text_id).map(|b| b.picture_id);
        ResolvedPopup { text, portrait_id: portrait_id.or_else(of_title) }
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

    fn cursors(&self) -> impl Iterator<Item = CursorEntry<'_>> {
        self.default_res.cursors().map(|(id, meta, frames)| CursorEntry { id, meta, frames })
    }

    pub fn cursor(&self, id: u32) -> Option<CursorEntry<'_>> {
        let e = self.default_res.get(id)?;
        match &e.body {
            ResBody::Cur { meta, frames } => Some(CursorEntry { id, meta: *meta, frames }),
            _ => None,
        }
    }

    /// Write every cursor and the [`HUD_FRAME_IDS`] as PNG files.
    pub fn export_cursors_and_hud(&self, out_dir: &Path) -> Result<ExportStats> {
        let mut stats = ExportStats::default();
        let write = |path: String, im: &ResImage| {
            let path = out_dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap_or(out_dir))?;
            write_rgba_png(&path, im.width.into(), im.height.into(), &im.decode_rgba()?)
        };
        for cur in self.cursors() {
            stats.cursor_entries += 1;
            for (i, im) in cur.frames.iter().enumerate() {
                write(format!("cursors/cur_{:03x}_{i}.png", cur.id), im)?;
                stats.cursor_frames += 1;
            }
        }
        for &(id, name) in HUD_FRAME_IDS {
            for (slot, im) in self.default_res.get(id).map_or(Vec::new(), |e| e.body.images()) {
                let suffix = if slot == 0 { String::new() } else { format!("_s{slot}") };
                write(format!("hud/{name}_{id:03x}{suffix}.png"), im)?;
                stats.hud_images += 1;
            }
        }
        Ok(stats)
    }
}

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

#[derive(Debug, Clone, Default)]
pub struct Popup {
    pub text_id: u32,
    pub line_index: Option<usize>,
    pub text_override: Option<String>,
    pub speaker: Option<String>,
    pub portrait_id: Option<u32>,
    /// Frame of a `PICC` portrait (the mouth of a speaker, `ui::dialogue::Mouth`).
    pub portrait_frame: usize,
}

pub fn mission_to_red_code(mission: &str) -> Option<&'static str> {
    const CODES: [[&str; 2]; 39] = [
        ["str01", "aa"], ["str02", "ab"], ["str03", "ac"], ["emb01", "ea"], ["emb02", "eb"], ["emb03", "ec"], ["emb04", "ed"],
        ["emb05", "ee"], ["emb06", "ef"], ["emb07", "eg"], ["emb08", "eh"], ["emb09", "ei"], ["embtut", "ez"], ["h01", "ha"],
        ["h02", "hb"], ["h03", "hc"], ["h04", "hd"], ["h05", "he"], ["h07", "hf"], ["h09", "hg"], ["h10", "hh"], ["h12", "hi"],
        ["sherwood", "hq"], ["sherwoodoutro", "vo"], ["s01", "sa"], ["s02", "sb"], ["s03", "sc"], ["s04", "sd"], ["s05", "se"],
        ["tac01", "ta"], ["tac02", "tb"], ["tac03", "tc"], ["tac04", "td"], ["tac05", "te"], ["tac06", "tf"], ["tac17", "tq"],
        ["tac18", "tr"], ["tac19", "ts"], ["tac21", "tu"],
    ];
    let prefix = mission.split('_').next()?;
    CODES.iter().find(|[m, _]| prefix.eq_ignore_ascii_case(m)).map(|[_, code]| *code)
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
        let roles = [
            "ActiveShortBriefing", "Debrief", "Dialogue", "EditField", "Loading", "MenuButtonDisabled", "MenuButtonEnabled",
            "MissionTitle", "PopupScroll", "Titbits", "Tooltips", "Version",
        ];
        assert!(roles.iter().all(|r| sys.find_font(r).is_some()));

        // Resolve Level.res text directly and via .red hint index
        assert_eq!(sys.text(0xf4240, 0), Some("Free Lincoln"));
        assert!(sys.set_mission("H01_Lin_VL"));
        let res = sys.resolve_popup_entry(&Popup::default());
        assert!(res.text.unwrap().contains("Young Robin of Locksley"));
        assert!(res.portrait_id.is_some());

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
