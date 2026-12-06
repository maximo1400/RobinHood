//! Platform configuration, per-profile data directories, and profile registry for `robinhood-rs`.
//!
//! Original layout (`RHPlayerProfileManager` `0x55dea0`, `RHPlayerProfile` `0x55cf73`):
//! - Profile index: `<data_dir>/profiles.toml` (retail `\Profiles`, magic `'PROF'` v6)
//! - Per-profile folder: `<data_dir>/profiles/Profile_%03i/`
//!   - `settings.toml` (per-profile sound, graphics, difficulty, key bindings)
//!   - `campaign.toml` (per-profile campaign progression)
//!   - `saves/<slot>.rhsav` (+ `.campaign.toml` sidecars)
//!
//! When no active profile has been activated via [`set_active_profile`] (e.g. unit tests),
//! [`settings_path`], [`campaign_path`], and [`saves_dir`] fall back to the legacy root paths:
//! `$XDG_CONFIG_HOME/robinhood-rs/settings.toml`, `$XDG_DATA_HOME/robinhood-rs/campaign.toml`,
//! and `$XDG_DATA_HOME/robinhood-rs/saves/`.

use crate::campaign::{Campaign, MissionType};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const APP_DIR: &str = "robinhood-rs";

/// Maximum number of player profiles (`RHMenuSelectPlayer` `0x53f9a6`: `cmp [eax+0xc], 0xa`) **[obs]**.
pub const MAX_PROFILES: usize = 10;
/// Maximum display length for a player profile name.
pub const MAX_PROFILE_NAME_LEN: usize = 24;
/// Default player profile name (`Level.res TEXT 0xf443b[62]`, `0x538330`) **[obs]**.
pub const DEFAULT_PROFILE_NAME: &str = "Anonymous";
/// Profile registry format version.
pub const PROFILES_VERSION: u32 = 1;

const NO_ACTIVE_PROFILE: u32 = u32::MAX;
static ACTIVE_PROFILE_ID: AtomicU32 = AtomicU32::new(NO_ACTIVE_PROFILE);

/// Activate per-profile save/settings routing (`Some(id)` -> `profiles/Profile_{id:03}/`,
/// `None` -> legacy root directories).
pub fn set_active_profile(id: Option<u32>) {
    ACTIVE_PROFILE_ID.store(id.unwrap_or(NO_ACTIVE_PROFILE), Ordering::Release);
}

/// Currently active player profile ID, if initialized.
pub fn active_profile_id() -> Option<u32> {
    let raw = ACTIVE_PROFILE_ID.load(Ordering::Acquire);
    (raw != NO_ACTIVE_PROFILE).then_some(raw)
}

/// Per-profile folder name (`Game.exe` `0x6b17bc` `"%s\\Profile_%03i"`) **[obs]**.
pub fn profile_folder_name(id: u32) -> String {
    format!("Profile_{id:03}")
}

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

/// Root directory containing `Profile_000`, `Profile_001`, …
pub fn profiles_root() -> Option<PathBuf> {
    data_dir().map(|d| d.join("profiles"))
}

/// Path to the profile registry file (`profiles.toml`).
pub fn profiles_index_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("profiles.toml"))
}

/// Directory for profile `id` (`<data_dir>/profiles/Profile_{id:03}`).
pub fn profile_dir(id: u32) -> Option<PathBuf> {
    profiles_root().map(|d| d.join(profile_folder_name(id)))
}

pub fn settings_path() -> Option<PathBuf> {
    if let Some(id) = active_profile_id() {
        profile_dir(id).map(|d| d.join("settings.toml"))
    } else {
        config_dir().map(|d| d.join("settings.toml"))
    }
}

pub fn campaign_path() -> Option<PathBuf> {
    if let Some(id) = active_profile_id() {
        profile_dir(id).map(|d| d.join("campaign.toml"))
    } else {
        data_dir().map(|d| d.join("campaign.toml"))
    }
}

pub fn saves_dir() -> Option<PathBuf> {
    if let Some(id) = active_profile_id() {
        profile_dir(id).map(|d| d.join("saves"))
    } else {
        data_dir().map(|d| d.join("saves"))
    }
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

/// Player profile metadata matching `RHPlayerProfile` (`0x55d1a0`, displayed in `RHMenuMain`
/// `0x52f180..0x52f372` and `RHMenuSelectPlayer` `0x53e900..0x53f9ef`) **[obs]**.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerProfile {
    /// Numeric folder ID (`RHPlayerProfile+0x18`, folder `Profile_%03i`).
    pub id: u32,
    /// Player name (`RHPlayerProfile+0x5c`, default `"Anonymous"` `TEXT[62]`).
    pub name: String,
    /// Difficulty level (`RHPlayerProfile+0x1c`: 0 = Easy, 1 = Medium, 2 = Hard).
    pub difficulty: u8,
    /// Total campaign score (`RHPlayerProfile+0x20`, `TEXT[64]`).
    pub score: i32,
    /// Campaign purse in pounds (`RHPlayerProfile+0x24`, `TEXT[63]`).
    pub money: i32,
    /// Total percentage of enemy lives spared (`RHPlayerProfile+0x28`, `TEXT[65]`).
    pub spared_pct: u32,
    /// Campaign completion percentage `0..=100` (`RHPlayerProfile+0x2c`, `TEXT[66]`;
    /// `>= 100` unlocks `Outro.vid` in `RHMenuMovies` `0x5371da`).
    pub progress_pct: u32,
    /// Total play duration in seconds (`RHPlayerProfile+0x30`, `TEXT[258]`, formatted `HH:MM`).
    pub duration_secs: u32,
}

impl PlayerProfile {
    pub fn new(id: u32, name: impl Into<String>, difficulty: u8) -> Self {
        Self {
            id,
            name: sanitize_profile_name(&name.into()),
            difficulty: difficulty.min(2),
            score: 0,
            money: 0,
            spared_pct: 0,
            progress_pct: 0,
            duration_secs: 0,
        }
    }

    /// Whether `Outro.vid` is unlocked in `Show movies` (`0x5371da: cmp [profile+0x2c], 0x64`) **[obs]**.
    pub fn outro_unlocked(&self) -> bool {
        self.progress_pct >= 100
    }

    pub fn folder_name(&self) -> String {
        profile_folder_name(self.id)
    }
}

/// Sanitize a user-entered profile name, trimming whitespace, stripping control characters,
/// truncating to [`MAX_PROFILE_NAME_LEN`], and falling back to [`DEFAULT_PROFILE_NAME`].
pub fn sanitize_profile_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        DEFAULT_PROFILE_NAME.to_string()
    } else {
        trimmed.chars().take(MAX_PROFILE_NAME_LEN).collect()
    }
}

/// Compute campaign progress percentage `0..=100` (`FUN_00456db0` `0x456db0..0x456e3c`) **[obs]**.
///
/// Counts all campaign missions except `Ambush` (kind 3) and `Tactical` (kind 6). Completing
/// `"HI"` (the final mission) yields `100` (unlocking `Outro.vid`); completing `"DD"` yields `95`;
/// otherwise `done * 100 / total`.
pub fn campaign_progress_pct(c: &Campaign) -> u32 {
    let mut total = 0u32;
    let mut done = 0u32;
    let mut hi_done = false;
    let mut dd_done = false;
    for m in &c.missions {
        if matches!(m.kind, MissionType::Ambush | MissionType::Tactical) {
            continue;
        }
        total += 1;
        if c.done.contains(&m.id) {
            done += 1;
            if m.id == "HI" {
                hi_done = true;
            } else if m.id == "DD" {
                dd_done = true;
            }
        }
    }
    if hi_done {
        100
    } else if dd_done {
        95
    } else if total == 0 {
        0
    } else {
        ((done * 100) / total).min(100)
    }
}

/// Collection of player profiles and active selection (`profiles.toml`, analogous to retail
/// `RHPlayerProfileManager` `\Profiles` `0x55dea0`) **[obs]**.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileStore {
    pub next_id: u32,
    pub active_id: u32,
    pub profiles: Vec<PlayerProfile>,
}

impl Default for ProfileStore {
    fn default() -> Self {
        Self {
            next_id: 1,
            active_id: 0,
            profiles: vec![PlayerProfile::new(0, DEFAULT_PROFILE_NAME, 1)],
        }
    }
}

impl ProfileStore {
    pub fn active(&self) -> Option<&PlayerProfile> {
        self.profiles.iter().find(|p| p.id == self.active_id).or_else(|| self.profiles.first())
    }

    pub fn active_mut(&mut self) -> Option<&mut PlayerProfile> {
        let id = self.active_id;
        if let Some(pos) = self.profiles.iter().position(|p| p.id == id) {
            return self.profiles.get_mut(pos);
        }
        self.profiles.first_mut()
    }

    pub fn by_id(&self, id: u32) -> Option<&PlayerProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// Select profile `id` as active. Returns `true` if `id` exists.
    pub fn select(&mut self, id: u32) -> bool {
        if self.profiles.iter().any(|p| p.id == id) {
            self.active_id = id;
            true
        } else {
            false
        }
    }

    /// Create a new profile inside `profiles_root` (up to [`MAX_PROFILES`]) and make it active.
    pub fn create_in(
        &mut self,
        profiles_root: &Path,
        name: &str,
        difficulty: u8,
    ) -> Result<&PlayerProfile> {
        if self.profiles.len() >= MAX_PROFILES {
            bail!("maximum of {MAX_PROFILES} player profiles reached");
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let dir = profiles_root.join(profile_folder_name(id));
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("creating profile folder {}", dir.display()))?;
        let profile = PlayerProfile::new(id, name, difficulty);
        let diff_str = match profile.difficulty {
            0 => "easy",
            2 => "hard",
            _ => "medium",
        };
        // Seed initial per-profile settings with the chosen difficulty.
        let initial_settings = format!(
            "# robinhood-rs settings\nversion = {}\ndifficulty = \"{diff_str}\"\n",
            crate::save::SETTINGS_VERSION
        );
        let _ = write_atomic(&dir.join("settings.toml"), initial_settings.as_bytes());
        self.profiles.push(profile);
        self.active_id = id;
        Ok(self.profiles.last().unwrap())
    }

    /// Rename profile `id`. Returns `true` if found.
    pub fn rename(&mut self, id: u32, new_name: &str) -> bool {
        if let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) {
            p.name = sanitize_profile_name(new_name);
            true
        } else {
            false
        }
    }

    /// Delete profile `id` and its `Profile_%03i` folder. Refuses to delete the last remaining
    /// profile so an active profile always exists.
    pub fn delete_in(&mut self, profiles_root: &Path, id: u32) -> Result<bool> {
        if self.profiles.len() <= 1 {
            return Ok(false);
        }
        let Some(pos) = self.profiles.iter().position(|p| p.id == id) else {
            return Ok(false);
        };
        self.profiles.remove(pos);
        let dir = profiles_root.join(profile_folder_name(id));
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        if self.active_id == id
            && let Some(first) = self.profiles.first()
        {
            self.active_id = first.id;
        }
        Ok(true)
    }

    /// Update the active profile's summary stats from the live campaign (`FUN_0055d370`).
    pub fn update_active_from_campaign(
        &mut self,
        c: &Campaign,
        score: i32,
        spared_pct: u32,
        duration_secs: u32,
    ) {
        let progress = campaign_progress_pct(c);
        if let Some(p) = self.active_mut() {
            p.difficulty = c.difficulty.min(2);
            p.money = c.money;
            p.progress_pct = p.progress_pct.max(progress);
            if score > 0 || p.score == 0 {
                p.score = score;
            }
            if spared_pct > 0 || p.spared_pct == 0 {
                p.spared_pct = spared_pct.min(100);
            }
            if duration_secs > 0 {
                p.duration_secs = p.duration_secs.max(duration_secs);
            }
        }
    }

    /// Load profiles from `index_path`, or create the default `"Anonymous"` profile (`Profile_000`)
    /// and migrate any legacy root `campaign.toml`, `saves/`, and `settings.toml` into it.
    pub fn load_or_create_in(
        index_path: &Path,
        profiles_root: &Path,
        legacy_data_dir: Option<&Path>,
        legacy_config_dir: Option<&Path>,
    ) -> Result<Self> {
        if index_path.exists() {
            match std::fs::read_to_string(index_path).and_then(|t| {
                decode_profiles(&t).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
            }) {
                Ok(mut store) if !store.profiles.is_empty() => {
                    if !store.profiles.iter().any(|p| p.id == store.active_id) {
                        store.active_id = store.profiles[0].id;
                    }
                    return Ok(store);
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("warning: profiles ({}): {e}; recreating default profile", index_path.display());
                }
            }
        }
        let store = Self::default();
        let p0 = profiles_root.join(profile_folder_name(0));
        std::fs::create_dir_all(&p0)?;
        migrate_legacy_profile(&p0, legacy_data_dir, legacy_config_dir);
        store.save_to(index_path)?;
        Ok(store)
    }

    pub fn save_to(&self, index_path: &Path) -> Result<()> {
        let text = encode_profiles(self);
        write_atomic(index_path, text.as_bytes())
            .with_context(|| format!("writing {}", index_path.display()))
    }

    /// Load (or initialize + migrate) profiles in the platform data directory and activate the
    /// active profile in [`set_active_profile`].
    pub fn load_or_init() -> Self {
        let (Some(idx), Some(root)) = (profiles_index_path(), profiles_root()) else {
            return Self::default();
        };
        let legacy_data = data_dir();
        let legacy_cfg = config_dir();
        let store = Self::load_or_create_in(&idx, &root, legacy_data.as_deref(), legacy_cfg.as_deref())
            .unwrap_or_else(|e| {
                eprintln!("warning: profiles init: {e:#}");
                Self::default()
            });
        set_active_profile(Some(store.active_id));
        store
    }

    pub fn save(&self) -> Result<()> {
        let idx = profiles_index_path().context("cannot determine data directory")?;
        self.save_to(&idx)
    }
}

/// Copy any pre-profiles `campaign.toml`, `saves/*`, and `settings.toml` into `Profile_000/`.
fn migrate_legacy_profile(
    profile_dir: &Path,
    legacy_data_dir: Option<&Path>,
    legacy_config_dir: Option<&Path>,
) {
    if let Some(cfg) = legacy_config_dir {
        let src = cfg.join("settings.toml");
        let dst = profile_dir.join("settings.toml");
        if src.exists() && !dst.exists() {
            let _ = std::fs::copy(&src, &dst);
        }
    }
    if let Some(data) = legacy_data_dir {
        let src_camp = data.join("campaign.toml");
        let dst_camp = profile_dir.join("campaign.toml");
        if src_camp.exists() && !dst_camp.exists() {
            let _ = std::fs::copy(&src_camp, &dst_camp);
        }
        let src_saves = data.join("saves");
        let dst_saves = profile_dir.join("saves");
        if src_saves.is_dir() && !dst_saves.exists()
            && std::fs::create_dir_all(&dst_saves).is_ok()
            && let Ok(rd) = std::fs::read_dir(&src_saves)
        {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file()
                    && let Some(name) = p.file_name()
                {
                    let _ = std::fs::copy(&p, dst_saves.join(name));
                }
            }
        }
    }
}

pub fn encode_profiles(store: &ProfileStore) -> String {
    let mut out = format!(
        "# robinhood-rs player profiles\n\
         version = {PROFILES_VERSION}\n\
         next_id = {}\n\
         active_id = {}\n",
        store.next_id, store.active_id
    );
    for p in &store.profiles {
        let escaped = p.name.replace('\\', "\\\\").replace('"', "\\\"");
        out.push_str(&format!(
            "\n[[profile]]\n\
             id = {}\n\
             name = \"{escaped}\"\n\
             difficulty = {}\n\
             score = {}\n\
             money = {}\n\
             spared_pct = {}\n\
             progress_pct = {}\n\
             duration_secs = {}\n",
            p.id,
            p.difficulty.min(2),
            p.score,
            p.money,
            p.spared_pct.min(100),
            p.progress_pct.min(100),
            p.duration_secs,
        ));
    }
    out
}

pub fn decode_profiles(text: &str) -> Result<ProfileStore> {
    let mut next_id = 0u32;
    let mut active_id = 0u32;
    let mut profiles: Vec<PlayerProfile> = Vec::new();
    let mut cur: Option<PlayerProfile> = None;

    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line == "[[profile]]" {
            if let Some(p) = cur.take() {
                profiles.push(p);
            }
            cur = Some(PlayerProfile::new(0, DEFAULT_PROFILE_NAME, 1));
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            bail!("profiles line {}: expected key = value", line_no + 1);
        };
        let key = k.trim();
        let val = v.trim();
        let unquoted = val
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .map(|s| s.replace("\\\"", "\"").replace("\\\\", "\\"))
            .unwrap_or_else(|| val.to_string());

        if let Some(p) = cur.as_mut() {
            match key {
                "id" => p.id = val.parse().with_context(|| format!("profiles line {}: invalid id", line_no + 1))?,
                "name" => p.name = sanitize_profile_name(&unquoted),
                "difficulty" => {
                    let d: u8 = val.parse().with_context(|| format!("profiles line {}: invalid difficulty", line_no + 1))?;
                    p.difficulty = d.min(2);
                }
                "score" => p.score = val.parse().with_context(|| format!("profiles line {}: invalid score", line_no + 1))?,
                "money" => p.money = val.parse().with_context(|| format!("profiles line {}: invalid money", line_no + 1))?,
                "spared_pct" => {
                    let n: u32 = val.parse().with_context(|| format!("profiles line {}: invalid spared_pct", line_no + 1))?;
                    p.spared_pct = n.min(100);
                }
                "progress_pct" => {
                    let n: u32 = val.parse().with_context(|| format!("profiles line {}: invalid progress_pct", line_no + 1))?;
                    p.progress_pct = n.min(100);
                }
                "duration_secs" => p.duration_secs = val.parse().with_context(|| format!("profiles line {}: invalid duration_secs", line_no + 1))?,
                _ => {}
            }
        } else {
            match key {
                "version" => {
                    let ver: u32 = val.parse().with_context(|| format!("profiles line {}: invalid version", line_no + 1))?;
                    if ver > PROFILES_VERSION {
                        bail!("unsupported profiles version {ver}");
                    }
                }
                "next_id" => next_id = val.parse().with_context(|| format!("profiles line {}: invalid next_id", line_no + 1))?,
                "active_id" => active_id = val.parse().with_context(|| format!("profiles line {}: invalid active_id", line_no + 1))?,
                _ => {}
            }
        }
    }
    if let Some(p) = cur.take() {
        profiles.push(p);
    }
    if profiles.is_empty() {
        return Ok(ProfileStore::default());
    }
    let max_next = profiles.iter().map(|p| p.id.saturating_add(1)).max().unwrap_or(1);
    if next_id < max_next {
        next_id = max_next;
    }
    if !profiles.iter().any(|p| p.id == active_id) {
        active_id = profiles[0].id;
    }
    Ok(ProfileStore { next_id, active_id, profiles })
}
