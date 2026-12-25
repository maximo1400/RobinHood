//! Persistent options (`settings.toml` in the platform config directory).

use crate::input::gamepad::clamp_speed;
use crate::input::{BindAction, InputBindings, dik_from_toml, dik_to_scancode, dik_to_toml, is_reserved_dik};
use crate::save::paths::{settings_path, write_atomic};
use crate::ui::menu::MAX_COMMENTS_FREQUENCY;
use crate::ui::{ColorPalette, Difficulty, KeySet, MenuSettings, UiScale};
use anyhow::{Context, Result, bail};
use std::path::Path;

/// 2: WASD default; 3: comment volume / frequency; 4: user-defined keys; 5: animation toggles; 6: `upscale_mode`
/// dropped; 7: `wide_zoom`, `ui_scale`, `hd_backgrounds`; 8: `hd_characters`; 9: accessibility (`color_palette`,
/// `voice_captions`, `fov_toggle`, `reduced_flashes`), all off in older files;
/// 10: `gamepad`, `gamepad_cursor_speed` (on and 1.0 in older files); 11: `remade_art` (on in older files) [eng].
pub const SETTINGS_VERSION: u32 = 11;

/// Serialize [`MenuSettings`] to a human-readable TOML string.
pub fn encode_settings(s: &MenuSettings) -> String {
    let diff = match s.difficulty {
        Difficulty::Easy => "easy",
        Difficulty::Medium => "medium",
        Difficulty::Hard => "hard",
    };
    let key_set = match s.key_set {
        KeySet::Wasd => "wasd",
        KeySet::Default1 => "default1",
        KeySet::Default2 => "default2",
        KeySet::UserDefined => "user_defined",
    };
    let mut out = format!(
        "# robinhood-rs settings\n\
         version = {SETTINGS_VERSION}\n\
         fx_volume = {:.4}\n\
         music_volume = {:.4}\n\
         dialogue_volume = {:.4}\n\
         comments_volume = {:.4}\n\
         comments_frequency = {}\n\
         transparent_shadows = {}\n\
         stronger_shadows = {}\n\
         alpha_fov = {}\n\
         background_animations = {}\n\
         effect_animations = {}\n\
         display_outlines = {}\n\
         auto_continue_melee = {}\n\
         wide_zoom = {}\n\
         ui_scale = \"{}\"\n\
         hd_backgrounds = {}\n\
         hd_characters = {}\n\
         remade_art = {}\n\
         color_palette = \"{}\"\n\
         voice_captions = {}\n\
         fov_toggle = {}\n\
         reduced_flashes = {}\n\
         gamepad = {}\n\
         gamepad_cursor_speed = {:.2}\n\
         difficulty = \"{diff}\"\n\
         key_set = \"{key_set}\"\n",
        s.fx_volume.clamp(0.0, 1.0),
        s.music_volume.clamp(0.0, 1.0),
        s.dialogue_volume.clamp(0.0, 1.0),
        s.comments_volume.clamp(0.0, 1.0),
        s.comments_frequency.min(MAX_COMMENTS_FREQUENCY),
        s.transparent_shadows,
        s.stronger_shadows,
        s.alpha_fov,
        s.background_animations,
        s.effect_animations,
        s.display_outlines,
        s.auto_continue_melee,
        s.wide_zoom,
        s.ui_scale.config_str(),
        s.hd_backgrounds,
        s.hd_characters,
        s.remade_art,
        s.color_palette.config_str(),
        s.voice_captions,
        s.fov_toggle,
        s.reduced_flashes,
        s.gamepad,
        clamp_speed(s.gamepad_cursor_speed),
    );
    if s.has_custom_keys() {
        out.push_str("\n[custom_keys]\n");
        for action in BindAction::ALL {
            let dik = s.custom_keys[action.slot()];
            out.push_str(&format!("{} = \"{}\"\n", action.config_key(), dik_to_toml(dik)));
        }
    }
    out
}

/// Parse [`MenuSettings`] from TOML text, starting from defaults for any omitted field.
pub fn decode_settings(text: &str) -> Result<MenuSettings> {
    let mut out = MenuSettings::default();
    let mut version: Option<u32> = None;
    let mut in_custom_keys = false;
    let mut custom_seeded = false;
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let sec = line[1..line.len() - 1].trim();
            in_custom_keys = sec == "custom_keys";
            // A partial `[custom_keys]` keeps the base preset for omitted slots.
            if in_custom_keys && !custom_seeded {
                out.custom_keys = InputBindings::preset_diks(KeySet::UserDefined);
                custom_seeded = true;
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            bail!("settings line {}: expected key = value", line_no + 1);
        };
        let key = k.trim();
        let val = v.trim();
        let unquoted = val
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| val.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(val);
        if in_custom_keys {
            if let Some(action) = BindAction::from_config_key(key) {
                let dik = dik_from_toml(unquoted)
                    .with_context(|| format!("settings line {}: invalid custom key {unquoted:?}", line_no + 1))?;
                // As the Shortcuts editor: reserved (`0x5ce660`) or unknown keys are ignored, a moved key leaves
                // its old slot.
                if dik != 0 && (is_reserved_dik(dik) || dik_to_scancode(dik).is_none()) {
                    eprintln!("warning: settings line {}: ignoring reserved/unknown key {unquoted:?}", line_no + 1);
                    continue;
                }
                let slot = action.slot();
                if dik != 0 {
                    for (i, k) in out.custom_keys.iter_mut().enumerate() {
                        if i != slot && *k == dik {
                            *k = 0;
                        }
                    }
                }
                out.custom_keys[slot] = dik;
            }
            continue;
        }
        match key {
            "version" => {
                let ver: u32 = val.parse().with_context(|| format!("settings line {}: invalid version", line_no + 1))?;
                if ver > SETTINGS_VERSION {
                    bail!("unsupported settings version {ver} (expected <= {SETTINGS_VERSION})");
                }
                version = Some(ver);
            }
            "fx_volume" => {
                out.fx_volume = parse_unit_f32(val, line_no + 1, "fx_volume")?;
            }
            "music_volume" => {
                out.music_volume = parse_unit_f32(val, line_no + 1, "music_volume")?;
            }
            "dialogue_volume" => {
                out.dialogue_volume = parse_unit_f32(val, line_no + 1, "dialogue_volume")?;
            }
            "comments_volume" => {
                out.comments_volume = parse_unit_f32(val, line_no + 1, "comments_volume")?;
            }
            "comments_frequency" => {
                let n: u8 = val
                    .parse()
                    .with_context(|| format!("settings line {}: invalid comments_frequency", line_no + 1))?;
                out.comments_frequency = n.min(MAX_COMMENTS_FREQUENCY);
            }
            "transparent_shadows" => {
                out.transparent_shadows = parse_bool(val, line_no + 1, "transparent_shadows")?;
            }
            "stronger_shadows" => {
                out.stronger_shadows = parse_bool(val, line_no + 1, "stronger_shadows")?;
            }
            "alpha_fov" => {
                out.alpha_fov = parse_bool(val, line_no + 1, "alpha_fov")?;
            }
            "background_animations" => {
                out.background_animations = parse_bool(val, line_no + 1, "background_animations")?;
            }
            "effect_animations" => {
                out.effect_animations = parse_bool(val, line_no + 1, "effect_animations")?;
            }
            "display_outlines" => {
                out.display_outlines = parse_bool(val, line_no + 1, "display_outlines")?;
            }
            "auto_continue_melee" => {
                out.auto_continue_melee = parse_bool(val, line_no + 1, "auto_continue_melee")?;
            }
            "hd_backgrounds" => {
                out.hd_backgrounds = parse_bool(val, line_no + 1, "hd_backgrounds")?;
            }
            "hd_characters" => {
                out.hd_characters = parse_bool(val, line_no + 1, "hd_characters")?;
            }
            "remade_art" => {
                out.remade_art = parse_bool(val, line_no + 1, "remade_art")?;
            }
            "color_palette" => {
                out.color_palette = ColorPalette::from_config_str(&unquoted.to_ascii_lowercase())
                    .with_context(|| format!("settings line {}: unknown color_palette {unquoted:?}", line_no + 1))?;
            }
            "voice_captions" => {
                out.voice_captions = parse_bool(val, line_no + 1, "voice_captions")?;
            }
            "fov_toggle" => {
                out.fov_toggle = parse_bool(val, line_no + 1, "fov_toggle")?;
            }
            "reduced_flashes" => {
                out.reduced_flashes = parse_bool(val, line_no + 1, "reduced_flashes")?;
            }
            "gamepad" => {
                out.gamepad = parse_bool(val, line_no + 1, "gamepad")?;
            }
            "gamepad_cursor_speed" => {
                let f: f32 = val
                    .parse()
                    .with_context(|| format!("settings line {}: invalid gamepad_cursor_speed", line_no + 1))?;
                out.gamepad_cursor_speed = clamp_speed(f);
            }
            "wide_zoom" => {
                out.wide_zoom = parse_bool(val, line_no + 1, "wide_zoom")?;
            }
            "ui_scale" => {
                out.ui_scale = UiScale::from_config_str(&unquoted.to_ascii_lowercase())
                    .with_context(|| format!("settings line {}: unknown ui_scale {unquoted:?}", line_no + 1))?;
            }
            // Versions <= 5 stored the texture filter; it is fixed now (see `SETTINGS_VERSION`).
            "upscale_mode" => {}
            "difficulty" => {
                out.difficulty = match unquoted.to_ascii_lowercase().as_str() {
                    "easy" => Difficulty::Easy,
                    "medium" => Difficulty::Medium,
                    "hard" => Difficulty::Hard,
                    other => bail!("settings line {}: unknown difficulty {other:?}", line_no + 1),
                };
            }
            "key_set" => {
                out.key_set = match unquoted.to_ascii_lowercase().as_str() {
                    "wasd" => KeySet::Wasd,
                    "default1" | "keyset1" | "1" => KeySet::Default1,
                    "default2" | "keyset2" | "2" => KeySet::Default2,
                    "user_defined" | "user" | "custom" => KeySet::UserDefined,
                    other => bail!("settings line {}: unknown key_set {other:?}", line_no + 1),
                };
            }
            _ => {}
        }
    }
    // Version-1 and unversioned files never chose "default1": move them to WASD.
    if version.unwrap_or(1) < 2 && out.key_set == KeySet::Default1 {
        out.key_set = KeySet::Wasd;
    }
    // Files before version 5 keep both animation toggles on.
    if version.unwrap_or(1) < 5 {
        out.background_animations = true;
        out.effect_animations = true;
    }
    if version.unwrap_or(1) < 7 {
        out.wide_zoom = true;
        out.ui_scale = UiScale::Auto;
    }
    if version.unwrap_or(1) < 8 {
        out.color_palette = ColorPalette::Standard;
        out.voice_captions = false;
        out.fov_toggle = false;
        out.reduced_flashes = false;
    }
    // Files before version 10 predate the gamepad: it is on, at the normal speed [eng].
    if version.unwrap_or(1) < 10 {
        out.gamepad = true;
        out.gamepad_cursor_speed = 1.0;
    }
    Ok(out)
}

fn parse_unit_f32(val: &str, line: usize, name: &str) -> Result<f32> {
    let f: f32 = val.parse().with_context(|| format!("settings line {line}: invalid {name}"))?;
    if f.is_nan() {
        bail!("settings line {line}: {name} is NaN");
    }
    Ok(f.clamp(0.0, 1.0))
}

fn parse_bool(val: &str, line: usize, name: &str) -> Result<bool> {
    val.parse().with_context(|| format!("settings line {line}: invalid {name}"))
}

pub fn load_settings_from(path: &Path) -> Result<MenuSettings> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    decode_settings(&text)
}

pub fn save_settings_to(path: &Path, s: &MenuSettings) -> Result<()> {
    let text = encode_settings(s);
    write_atomic(path, text.as_bytes()).with_context(|| format!("writing {}", path.display()))
}

/// Load settings from the platform config file, falling back to defaults if absent or invalid.
pub fn load_settings() -> MenuSettings {
    let Some(path) = settings_path() else {
        return MenuSettings::default();
    };
    if !path.exists() {
        return MenuSettings::default();
    }
    match load_settings_from(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("warning: settings ({}): {e:#}", path.display());
            MenuSettings::default()
        }
    }
}

/// Save settings to the platform config file.
pub fn save_settings(s: &MenuSettings) -> Result<()> {
    let path = settings_path().context("cannot determine config directory")?;
    save_settings_to(&path, s)
}
