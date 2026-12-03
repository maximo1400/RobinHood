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

#[derive(Debug, Clone)]
pub struct GameData {
    /// Installation root (the directory that contains `DATA/`).
    pub root: PathBuf,
}

impl GameData {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self> {
        let gd = GameData { root: root.into() };
        if gd.find(&["DATA"]).is_none() {
            bail!("{} does not look like a game directory (no DATA/)", gd.root.display());
        }
        Ok(gd)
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

    /// Map animation file `Animations/<modeDir>/<stem>.rhs`, falling back to `Day/` **[inf]**.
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
    use super::*;

    #[test]
    fn mode_dirs() {
        assert_eq!(mode_dir(1), Some("Day"));
        assert_eq!(mode_dir(4), Some("Night"));
        assert_eq!(mode_dir(0x10), Some("Custom1"));
        assert_eq!(mode_dir(0), None);
    }

    #[test]
    fn backdrop_fallbacks() {
        let Some(gd) = test_game_data() else { return };
        // Fog Leicester has no Fog map: falls back to Day.
        let p = gd.backdrop_path("leicester", 2).unwrap();
        assert!(p.to_string_lossy().contains("/Day/"), "{}", p.display());
        let p = gd.backdrop_path("Nottingham", 0x10).unwrap();
        assert!(p.to_string_lossy().contains("/Custom1/"));
        let p = gd.backdrop_path("lincoln", 4).unwrap();
        assert!(p.to_string_lossy().contains("/Night/"));
    }
}
