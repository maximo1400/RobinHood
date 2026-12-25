//! Locating files in the game installation (case-insensitive, since the GOG data mixes cases,
//! e.g. `DATA/Levels/Day/croisement01.min` next to `Croisement01.map`).

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// Lighting-mode bits of `FOOT.mode` and their directory names (`FUN_004c28c0`, strings 0x6af54c..).
pub const MODE_DIRS: [(u32, &str); 8] = [
    (0x01, "Day"),
    (0x02, "Fog"),
    (0x04, "Night"),
    (0x08, "Attack"),
    (0x10, "Custom1"),
    (0x20, "Custom2"),
    (0x40, "Custom3"),
    (0x80, "Custom4"),
];

/// Directory name for a mode mask (lowest set bit wins), `None` when no known bit is set.
pub fn mode_dir(mode: u32) -> Option<&'static str> {
    MODE_DIRS.iter().find(|(bit, _)| mode & bit != 0).map(|(_, d)| *d)
}

/// Language folders the launcher tries, in its order (`0x40910a..0x4091a5`, strings `0x6a6d34..0x6a6dac`):
/// Windows LANGIDs in decimal, `2047` for English; the table ends with `0000` **[bin]**.
pub const LANGUAGE_DIRS: [&str; 15] = [
    "1031", "2047", "1036", "1040", "2070", "3082", "1049", "1041", "1029", "1045", "1046", "1028", "1042", "2052", "1054",
];

#[derive(Debug, Clone)]
pub struct GameData {
    /// Installation root (the directory that contains `DATA/`).
    pub root: PathBuf,
    /// The language folder under the root (`2047` in the English edition), see [`GameData::lang`].
    lang: String,
}

impl GameData {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self> {
        let mut gd = GameData { root: root.into(), lang: "2047".into() };
        if gd.find(&["DATA"]).is_none() {
            bail!("{} does not look like a game directory (no DATA/)", gd.root.display());
        }
        gd.lang = gd.pick_language(std::env::var("RH_LANG").ok().as_deref());
        Ok(gd)
    }

    /// The language folder: `wanted` (`$RH_LANG`, standing in for the registry value
    /// `HKLM\Software\Spellbound Software\Robin Hood 1.0\Language` that `0x4091a5..0x4092ef` reads first)
    /// when that folder exists, else the first folder of [`LANGUAGE_DIRS`] that holds a `data` folder
    /// (`0x4092f4..0x409439`) **[bin]**, else `2047`.
    fn pick_language(&self, wanted: Option<&str>) -> String {
        let has_data = |d: &str| self.find(&[d, "data"]).is_some_and(|p| p.is_dir());
        wanted
            .filter(|w| has_data(w))
            .or_else(|| LANGUAGE_DIRS.into_iter().find(|d| has_data(d)))
            .unwrap_or("2047")
            .to_string()
    }

    /// The language folder name (`2047`, `1036`, ...).
    pub fn lang(&self) -> &str {
        &self.lang
    }

    /// `<lang>/data/<parts>`, the language overlay of the data.
    pub fn find_lang(&self, parts: &[&str]) -> Option<PathBuf> {
        let mut full = vec![self.lang(), "data"];
        full.extend_from_slice(parts);
        self.find(&full)
    }

    /// Resolve a relative path component by component, ignoring ASCII case.
    pub fn find(&self, parts: &[&str]) -> Option<PathBuf> {
        let mut cur = self.root.clone();
        for part in parts {
            let exact = cur.join(part);
            if exact.exists() {
                cur = exact;
                continue;
            }
            let found = std::fs::read_dir(&cur).ok()?.flatten().find(|e| {
                e.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(part))
            })?;
            cur = found.path();
        }
        Some(cur)
    }

    pub fn require(&self, parts: &[&str]) -> Result<PathBuf> {
        self.find(parts).with_context(|| format!("{} not found under {}", parts.join("/"), self.root.display()))
    }

    pub fn read(&self, parts: &[&str]) -> Result<Vec<u8>> {
        let p = self.require(parts)?;
        std::fs::read(&p).with_context(|| format!("reading {}", p.display()))
    }

    /// Backdrop for a level under a lighting mode: `Levels/<modeDir>/<level>.map`, then
    /// `Levels/Day/`, then `Levels/` (as in `FUN_004c28c0`).
    pub fn backdrop_path(&self, level: &str, mode: u32) -> Option<PathBuf> {
        let file = format!("{level}.map");
        let mut dirs: Vec<&str> = mode_dir(mode).into_iter().collect();
        if !dirs.contains(&"Day") {
            dirs.push("Day");
        }
        dirs.iter()
            .find_map(|d| self.find(&["DATA", "Levels", d, &file]))
            .or_else(|| self.find(&["DATA", "Levels", &file]))
    }

    /// Map animation file `Animations/<modeDir>/<stem>.rhs`, falling back to `Day/` as `Game.exe` does
    /// (`0x5bf46e..0x5bf8ac`) **[bin]**; so a Day-only object keeps its daylight colours in fog and at night.
    pub fn animation_path(&self, stem: &str, mode: u32) -> Option<PathBuf> {
        let file = format!("{stem}.rhs");
        let mut dirs: Vec<&str> = mode_dir(mode).into_iter().collect();
        if !dirs.contains(&"Day") {
            dirs.push("Day");
        }
        dirs.iter().find_map(|d| self.find(&["DATA", "Animations", d, &file]))
    }

    pub fn character_path(&self, stem: &str) -> Option<PathBuf> {
        self.find(&["DATA", "Characters", &format!("{stem}.rhs")])
    }
}

/// Default data directory for tests: `$RH_GAME_DIR` or `<crate>/../game`. `None` if missing.
pub fn test_game_data() -> Option<GameData> {
    let root = std::env::var_os("RH_GAME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../game"));
    GameData::new(root).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn language_folder_is_found_like_the_launcher() {
        let gd = game_data!();
        assert_eq!(gd.lang(), "2047", "the English edition");
        assert_eq!(gd.pick_language(Some("1036")), "2047", "a missing folder is passed over");
        assert_eq!(gd.pick_language(Some("2047")), "2047");
        assert!(gd.find_lang(&["Text", "Level.res"]).is_some());
    }

    #[test]
    fn backdrop_fallbacks() {
        let gd = game_data!();
        // Fog Leicester has no Fog map: falls back to Day.
        let p = gd.backdrop_path("leicester", 2).unwrap();
        assert!(p.to_string_lossy().contains("/Day/"), "{}", p.display());
        let p = gd.backdrop_path("Nottingham", 0x10).unwrap();
        assert!(p.to_string_lossy().contains("/Custom1/"));
        let p = gd.backdrop_path("lincoln", 4).unwrap();
        assert!(p.to_string_lossy().contains("/Night/"));
    }
}
