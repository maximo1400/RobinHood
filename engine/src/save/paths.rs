//! Platform configuration and data directories for `robinhood-rs`.
//!
//! - Settings: `$XDG_CONFIG_HOME/robinhood-rs/settings.toml` (fallback `~/.config/robinhood-rs/settings.toml`)
//! - Campaign: `$XDG_DATA_HOME/robinhood-rs/campaign.toml` (fallback `~/.local/share/robinhood-rs/campaign.toml`)
//! - Mission saves: `$XDG_DATA_HOME/robinhood-rs/saves/<slot>.rhsav`

use std::path::{Path, PathBuf};

const APP_DIR: &str = "robinhood-rs";

/// Save slot identifier (`Quicksave` = `F5`/`F9`, `Manual(1..=8)` = numbered UI slots).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SaveSlot {
    Quicksave,
    Manual(u8),
}

impl SaveSlot {
    /// Number of manual save slots shown in the Save/Load screen.
    pub const MANUAL_COUNT: u8 = 8;

    /// All slots in UI order: Quicksave first, then slots `1..=MANUAL_COUNT`.
    pub fn all() -> Vec<SaveSlot> {
        let mut v = Vec::with_capacity(1 + Self::MANUAL_COUNT as usize);
        v.push(SaveSlot::Quicksave);
        for i in 1..=Self::MANUAL_COUNT {
            v.push(SaveSlot::Manual(i));
        }
        v
    }

    pub fn filename(self) -> String {
        match self {
            SaveSlot::Quicksave => "quicksave.rhsav".to_string(),
            SaveSlot::Manual(n) => format!("slot_{n:02}.rhsav"),
        }
    }

    pub fn display_name(self) -> String {
        match self {
            SaveSlot::Quicksave => "Quicksave".to_string(),
            SaveSlot::Manual(n) => format!("Slot {n}"),
        }
    }
}

fn non_empty_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Platform configuration directory (`$XDG_CONFIG_HOME/robinhood-rs`).
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        non_empty_env("APPDATA").map(|p| p.join(APP_DIR))
    }
    #[cfg(target_os = "macos")]
    {
        non_empty_env("XDG_CONFIG_HOME")
            .or_else(|| non_empty_env("HOME").map(|h| h.join("Library").join("Application Support")))
            .map(|p| p.join(APP_DIR))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        non_empty_env("XDG_CONFIG_HOME")
            .or_else(|| non_empty_env("HOME").map(|h| h.join(".config")))
            .map(|p| p.join(APP_DIR))
    }
}

/// Platform persistent data directory (`$XDG_DATA_HOME/robinhood-rs`).
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        non_empty_env("LOCALAPPDATA")
            .or_else(|| non_empty_env("APPDATA"))
            .map(|p| p.join(APP_DIR))
    }
    #[cfg(target_os = "macos")]
    {
        non_empty_env("XDG_DATA_HOME")
            .or_else(|| non_empty_env("HOME").map(|h| h.join("Library").join("Application Support")))
            .map(|p| p.join(APP_DIR))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        non_empty_env("XDG_DATA_HOME")
            .or_else(|| non_empty_env("HOME").map(|h| h.join(".local").join("share")))
            .map(|p| p.join(APP_DIR))
    }
}

pub fn settings_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.toml"))
}

pub fn campaign_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("campaign.toml"))
}

pub fn saves_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("saves"))
}

pub fn slot_path(slot: SaveSlot) -> Option<PathBuf> {
    saves_dir().map(|d| d.join(slot.filename()))
}

/// Write `bytes` atomically via a sibling temporary file in the same directory.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}
