//! Persistence: `settings.toml`, `campaign.toml` and mission saves (`saves/*.rhsav`); see `notes/save-format.md`.

//! ## Changing the save format
//! Fields are positional: bump `SAVE_VERSION`, describe it in `mission.rs` and write only the current layout,
//! through `w.since(N, ..)` so tests can still write older ones. Read with `r.since(N, ..)?.unwrap_or(default)` or
//! branch on `r.version()`. Keep tag numbers. Never default a read error. Test the previous layout and a round
//! trip. Raise `MIN_SAVE_VERSION` only when old state cannot be rebuilt.

pub mod campaign;
pub mod codec;
pub mod mission;
pub mod paths;
pub mod settings;

#[cfg(test)]
mod tests;

pub use campaign::{
    CAMPAIGN_VERSION, CampaignProgress, decode_campaign, delete_campaign_progress, encode_campaign,
    load_campaign_from, load_campaign_progress, save_campaign_progress, save_campaign_to,
};
pub use mission::{
    DecodedSave, MIN_SAVE_VERSION, SAVE_MAGIC, SAVE_VERSION, SaveHeader, SaveSlotInfo, SessionState, decode_mission_save,
    decode_save_header, delete_slot, encode_mission_save, encode_mission_save_with_team,
    format_timestamp, list_slots, load_from_slot, load_mission_from, now_unix_secs,
    save_mission_to, save_mission_to_with_team, save_to_slot, save_to_slot_with_team,
};
pub use paths::{
    DEFAULT_PROFILE_NAME, MAX_PROFILE_NAME_LEN, MAX_PROFILES, PROFILES_VERSION, PlayerProfile,
    ProfileStore, SaveSlot, active_profile_id, campaign_path, campaign_progress_pct, config_dir,
    data_dir, decode_profiles, encode_profiles, profile_dir, profile_folder_name,
    profiles_index_path, profiles_root, sanitize_profile_name, saves_dir, set_active_profile,
    settings_path, slot_path,
};
pub use settings::{
    SETTINGS_VERSION, decode_settings, encode_settings, load_settings, load_settings_from,
    save_settings, save_settings_to,
};
