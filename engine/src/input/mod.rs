//! Keyboard bindings parsed from `DATA/Configuration/keyset{1,2}.cfg` (`RHKeyConfig`).
//!
//! See `notes/keys.md` for the binary format (`MD5("RHKeyConfig") + u16 keyset_id + u16[29]`),
//! DirectInput `DIK_*` scan codes, and the 1-to-1 slot mapping against `Level.res TEXT 0xF443B[151..=178]`.

use crate::formats::reader::Reader;
use crate::gamedata::GameData;
use crate::text::TextSystem;
use crate::ui::{KeySet, MenuSettings};
use anyhow::{Result, bail};
use sdl3::keyboard::{KeyboardState, Scancode};
use std::collections::HashMap;

/// `MD5("RHKeyConfig")` class-tag header written by `FUN_0051ec40` / `FUN_005e1b70`.
pub const KEYCONFIG_MD5: [u8; 16] = [
    0xee, 0x9f, 0x90, 0xea, 0x50, 0x36, 0xd5, 0xc6,
    0x3d, 0x4d, 0xbb, 0x30, 0xe4, 0x0d, 0x7b, 0xe0,
];

/// Total `u16` scan-code slots stored in `keyset*.cfg` (`0x3a` bytes).
pub const NUM_RAW_KEYS: usize = 29;
/// Active slots enumerated by `FUN_0051ebb0` (`0x1c`) and `TEXT 0xF443B[151..=178]`.
pub const NUM_ACTIVE_KEYS: usize = 28;
/// Starting index in `Level.res TEXT 0xF443B` for key action names.
pub const TEXT_KEY_ACTION_BASE: usize = 151;

/// All 28 configurable gameplay actions in `keyset*.cfg` slot order (`0..=27`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindAction {
    ZoomIn,
    ZoomOut,
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
    ToggleMinimap,
    SelectHero1,
    SelectHero2,
    SelectHero3,
    SelectHero4,
    SelectHero5,
    SelectAll,
    UnselectAll,
    CrouchDown,
    GetUp,
    GoBehindHouse,
    DisplayOutlines,
    Action1,
    Action2,
    Action3,
    MoveDuringAction,
    SaveQuickAction,
    StartQuickActions,
    ClearQuickActions,
    DisplayFov,
    QuickSave,
    QuickLoad,
}

impl BindAction {
    /// All 28 active actions in exact `keyset*.cfg` slot order (`0..=27`).
    pub const ALL: [BindAction; NUM_ACTIVE_KEYS] = [
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ScrollUp,
        Self::ScrollDown,
        Self::ScrollLeft,
        Self::ScrollRight,
        Self::ToggleMinimap,
        Self::SelectHero1,
        Self::SelectHero2,
        Self::SelectHero3,
        Self::SelectHero4,
        Self::SelectHero5,
        Self::SelectAll,
        Self::UnselectAll,
        Self::CrouchDown,
        Self::GetUp,
        Self::GoBehindHouse,
        Self::DisplayOutlines,
        Self::Action1,
        Self::Action2,
        Self::Action3,
        Self::MoveDuringAction,
        Self::SaveQuickAction,
        Self::StartQuickActions,
        Self::ClearQuickActions,
        Self::DisplayFov,
        Self::QuickSave,
        Self::QuickLoad,
    ];

    pub fn from_slot(slot: usize) -> Option<Self> {
        Self::ALL.get(slot).copied()
    }

    pub fn slot(self) -> usize {
        Self::ALL.iter().position(|&a| a == self).expect("BindAction::ALL is exhaustive")
    }

    /// Corresponding string index in `Level.res TEXT 0xF443B` (`151..=178`).
    pub fn text_index(self) -> usize {
        TEXT_KEY_ACTION_BASE + self.slot()
    }

    /// Hero slot index (`0..=4`) for `SelectHero1..=SelectHero5`.
    pub fn hero_index(self) -> Option<usize> {
        match self {
            Self::SelectHero1 => Some(0),
            Self::SelectHero2 => Some(1),
            Self::SelectHero3 => Some(2),
            Self::SelectHero4 => Some(3),
            Self::SelectHero5 => Some(4),
            _ => None,
        }
    }

    /// Action slot index (`0..=2`) for `Action1..=Action3`.
    pub fn action_slot(self) -> Option<usize> {
        match self {
            Self::Action1 => Some(0),
            Self::Action2 => Some(1),
            Self::Action3 => Some(2),
            _ => None,
        }
    }

    /// Stable snake_case identifier used under `[custom_keys]` in `settings.toml` (v4+).
    pub fn config_key(self) -> &'static str {
        match self {
            Self::ZoomIn => "zoom_in",
            Self::ZoomOut => "zoom_out",
            Self::ScrollUp => "scroll_up",
            Self::ScrollDown => "scroll_down",
            Self::ScrollLeft => "scroll_left",
            Self::ScrollRight => "scroll_right",
            Self::ToggleMinimap => "toggle_minimap",
            Self::SelectHero1 => "select_hero_1",
            Self::SelectHero2 => "select_hero_2",
            Self::SelectHero3 => "select_hero_3",
            Self::SelectHero4 => "select_hero_4",
            Self::SelectHero5 => "select_hero_5",
            Self::SelectAll => "select_all",
            Self::UnselectAll => "unselect_all",
            Self::CrouchDown => "crouch_down",
            Self::GetUp => "get_up",
            Self::GoBehindHouse => "go_behind_house",
            Self::DisplayOutlines => "display_outlines",
            Self::Action1 => "action_1",
            Self::Action2 => "action_2",
            Self::Action3 => "action_3",
            Self::MoveDuringAction => "move_during_action",
            Self::SaveQuickAction => "save_quick_action",
            Self::StartQuickActions => "start_quick_actions",
            Self::ClearQuickActions => "clear_quick_actions",
            Self::DisplayFov => "display_fov",
            Self::QuickSave => "quick_save",
            Self::QuickLoad => "quick_load",
        }
    }

    pub fn from_config_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|a| a.config_key() == key)
    }
}

/// Outcome of attempting to bind a key to an action slot (`0x5cebc3..0x5cec55`) **[obs]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebindOutcome {
    /// Key was accepted and assigned; `cleared_slot` is any other slot that previously held it.
    Bound { cleared_slot: Option<usize> },
    /// Key is reserved by the engine (`FUN_005ce660`) and cannot be bound (`TEXT[234]` `"Reserved!"`).
    Reserved,
    /// Key could not be mapped to a DirectInput scan code.
    Unsupported,
}

/// Raw parsed contents of a `keyset{1,2}.cfg` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyConfig {
    pub keyset_id: u16,
    pub keys: [u16; NUM_RAW_KEYS],
}

impl KeyConfig {
    pub fn parse(data: &[u8]) -> Result<Self> {
        const EXPECTED_LEN: usize = 16 + 2 + NUM_RAW_KEYS * 2;
        if data.len() != EXPECTED_LEN {
            bail!("keyset file size {} != expected {}", data.len(), EXPECTED_LEN);
        }
        let mut r = Reader::new(data);
        let hash = r.bytes(16)?;
        if hash != KEYCONFIG_MD5 {
            bail!("invalid RHKeyConfig MD5 header");
        }
        let keyset_id = r.u16()?;
        let mut keys = [0u16; NUM_RAW_KEYS];
        for slot in &mut keys {
            *slot = r.u16()?;
        }
        r.expect_end("keyset")?;
        Ok(Self { keyset_id, keys })
    }

    /// Serialize to the exact 76-byte `RHKeyConfig` binary format (`FUN_0051ec40`) **[obs]**.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + 2 + NUM_RAW_KEYS * 2);
        out.extend_from_slice(&KEYCONFIG_MD5);
        out.extend_from_slice(&self.keyset_id.to_le_bytes());
        for &k in &self.keys {
            out.extend_from_slice(&k.to_le_bytes());
        }
        out
    }

    pub fn load(gd: &GameData, key_set: KeySet) -> Result<Self> {
        let filename = match key_set {
            KeySet::Wasd | KeySet::Default1 | KeySet::UserDefined => "keyset1.cfg",
            KeySet::Default2 => "keyset2.cfg",
        };
        let bytes = gd.read(&["DATA", "Configuration", filename])?;
        Self::parse(&bytes)
    }

    pub fn dik_for(&self, action: BindAction) -> u16 {
        self.keys[action.slot()]
    }

    /// Built-in fallback matching `keyset1.cfg` / `keyset2.cfg` when game data is absent.
    pub fn fallback(key_set: KeySet) -> Self {
        match key_set {
            KeySet::Wasd | KeySet::UserDefined => Self::fallback(KeySet::Default1),
            KeySet::Default1 => Self {
                keyset_id: 2,
                keys: [
                    0x4e, 0x4a, 0xc8, 0xd0, 0xcb, 0xcd, 0x27, 0x02, 0x03, 0x04, 0x05, 0x06,
                    0x10, 0x20, 0x2e, 0x1f, 0x2a, 0x3a, 0x22, 0x23, 0x24, 0x1d, 0x1e, 0x39,
                    0x0e, 0x38, 0x3b, 0x3f, 0x3f,
                ],
            },
            KeySet::Default2 => Self {
                keyset_id: 3,
                keys: [
                    0x4e, 0x4a, 0xc8, 0xd0, 0xcb, 0xcd, 0x37, 0x4f, 0x50, 0x51, 0x4b, 0x4c,
                    0x4d, 0x52, 0xd1, 0xc9, 0x36, 0x3a, 0x47, 0x48, 0x49, 0x9d, 0x1c, 0x39,
                    0x0e, 0xb8, 0x3b, 0x3f, 0x3f,
                ],
            },
        }
    }
}

/// Active SDL3 scancode binding table built from a [`KeyConfig`].
#[derive(Debug, Clone)]
pub struct InputBindings {
    pub config: KeyConfig,
    action_to_sc: [Option<Scancode>; NUM_ACTIVE_KEYS],
    sc_to_action: HashMap<Scancode, BindAction>,
}

impl InputBindings {
    /// Build bindings from a parsed [`KeyConfig`].
    ///
    /// Note: in the shipped `.cfg` files, slot 26 ("Quick Savegame") is `F1` and slot 27
    /// ("Quick Load") is `F5`. `rhviewer` uses `F5` for Quicksave and `F9` for Quickload
    /// (`notes/save-format.md`) and reserves `F1` for the debug overlay, so `QuickSave` /
    /// `QuickLoad` are overridden to `F5` / `F9` here while `config.keys` keeps the raw `.cfg` codes.
    pub fn from_config(config: KeyConfig) -> Self {
        let mut action_to_sc = [None; NUM_ACTIVE_KEYS];
        let mut sc_to_action = HashMap::new();
        for action in BindAction::ALL {
            let slot = action.slot();
            let sc = match action {
                BindAction::QuickSave => Some(Scancode::F5),
                BindAction::QuickLoad => Some(Scancode::F9),
                _ => dik_to_scancode(config.keys[slot]),
            };
            action_to_sc[slot] = sc;
            if let Some(sc) = sc {
                sc_to_action.insert(sc, action);
            }
        }
        Self { config, action_to_sc, sc_to_action }
    }

    /// Build user-defined bindings from 28 DirectInput scan codes (`0` = unbound/empty).
    /// Unlike [`Self::from_config`], explicit bindings on `QuickSave` / `QuickLoad` are honoured.
    pub fn from_dik_slots(slots: &[u16; NUM_ACTIVE_KEYS]) -> Self {
        let mut keys = [0u16; NUM_RAW_KEYS];
        keys[..NUM_ACTIVE_KEYS].copy_from_slice(slots);
        keys[NUM_ACTIVE_KEYS] = slots[BindAction::QuickLoad.slot()];
        let config = KeyConfig { keyset_id: 1, keys };
        let mut action_to_sc = [None; NUM_ACTIVE_KEYS];
        let mut sc_to_action = HashMap::new();
        for action in BindAction::ALL {
            let slot = action.slot();
            let dik = slots[slot];
            let sc = if dik == 0 { None } else { dik_to_scancode(dik) };
            action_to_sc[slot] = sc;
            if let Some(sc) = sc {
                sc_to_action.insert(sc, action);
            }
        }
        Self { config, action_to_sc, sc_to_action }
    }

    /// Export the effective bindings as 28 DIK scan codes (`0` = unbound).
    pub fn to_dik_slots(&self) -> [u16; NUM_ACTIVE_KEYS] {
        let mut out = [0u16; NUM_ACTIVE_KEYS];
        for action in BindAction::ALL {
            let slot = action.slot();
            out[slot] = self.action_to_sc[slot].and_then(scancode_to_dik).unwrap_or(0);
        }
        out
    }

    /// Built-in WASD camera controls with non-conflicting defaults for gameplay actions.
    pub fn wasd() -> Self {
        let mut bindings = Self::from_config(KeyConfig::fallback(KeySet::Default1));
        bindings.bind(BindAction::GetUp, Scancode::E);
        bindings.bind(BindAction::UnselectAll, Scancode::X);
        bindings.bind(BindAction::SaveQuickAction, Scancode::Z);
        bindings.bind(BindAction::ScrollUp, Scancode::W);
        bindings.bind(BindAction::ScrollDown, Scancode::S);
        bindings.bind(BindAction::ScrollLeft, Scancode::A);
        bindings.bind(BindAction::ScrollRight, Scancode::D);
        bindings
    }

    /// Default 28 DIK codes for a built-in preset (`Wasd`, `Default1`, `Default2`).
    pub fn preset_diks(key_set: KeySet) -> [u16; NUM_ACTIVE_KEYS] {
        match key_set {
            KeySet::Wasd | KeySet::UserDefined => Self::wasd().to_dik_slots(),
            KeySet::Default1 => Self::from_config(KeyConfig::fallback(KeySet::Default1)).to_dik_slots(),
            KeySet::Default2 => Self::from_config(KeyConfig::fallback(KeySet::Default2)).to_dik_slots(),
        }
    }

    /// Assign SDL3 `sc` to `slot` inside a 28-slot DIK array, rejecting reserved keys
    /// (`FUN_005ce660`) and clearing any conflicting slot (`0x5cec03..0x5cec34`) **[obs]**.
    pub fn rebind_slot(slots: &mut [u16; NUM_ACTIVE_KEYS], slot: usize, sc: Scancode) -> RebindOutcome {
        if slot >= NUM_ACTIVE_KEYS {
            return RebindOutcome::Unsupported;
        }
        let Some(dik) = scancode_to_dik(sc) else {
            return RebindOutcome::Unsupported;
        };
        if is_reserved_dik(dik) {
            return RebindOutcome::Reserved;
        }
        let mut cleared_slot = None;
        for (i, existing) in slots.iter_mut().enumerate() {
            if i != slot && *existing == dik {
                *existing = 0;
                cleared_slot = Some(i);
            }
        }
        slots[slot] = dik;
        RebindOutcome::Bound { cleared_slot }
    }

    fn bind(&mut self, action: BindAction, sc: Scancode) {
        let slot = action.slot();
        if let Some(old) = self.action_to_sc[slot] {
            self.sc_to_action.remove(&old);
        }
        self.action_to_sc[slot] = Some(sc);
        self.sc_to_action.insert(sc, action);
    }

    pub fn load(gd: &GameData, key_set: KeySet) -> Self {
        let cfg = KeyConfig::load(gd, key_set).unwrap_or_else(|e| {
            eprintln!("warning: keyset {key_set:?}: {e:#}; using built-in table");
            KeyConfig::fallback(key_set)
        });
        Self::from_config(cfg)
    }

    pub fn scancode_for(&self, action: BindAction) -> Option<Scancode> {
        self.action_to_sc[action.slot()]
    }

    pub fn action_for(&self, sc: Scancode) -> Option<BindAction> {
        self.sc_to_action.get(&sc).copied()
    }

    pub fn is_pressed(&self, ks: &KeyboardState, action: BindAction) -> bool {
        self.scancode_for(action).is_some_and(|sc| ks.is_scancode_pressed(sc))
    }
}

/// Both preset tables (`Default1` = `keyset1.cfg`, `Default2` = `keyset2.cfg`) plus `Wasd`.
#[derive(Debug, Clone)]
pub struct KeyBindingSet {
    pub wasd: InputBindings,
    pub default1: InputBindings,
    pub default2: InputBindings,
}

impl KeyBindingSet {
    pub fn load(gd: &GameData) -> Self {
        Self {
            wasd: InputBindings::wasd(),
            default1: InputBindings::load(gd, KeySet::Default1),
            default2: InputBindings::load(gd, KeySet::Default2),
        }
    }

    pub fn fallback() -> Self {
        Self {
            wasd: InputBindings::wasd(),
            default1: InputBindings::from_config(KeyConfig::fallback(KeySet::Default1)),
            default2: InputBindings::from_config(KeyConfig::fallback(KeySet::Default2)),
        }
    }

    pub fn get(&self, key_set: KeySet) -> &InputBindings {
        match key_set {
            KeySet::Wasd | KeySet::UserDefined => &self.wasd,
            KeySet::Default1 => &self.default1,
            KeySet::Default2 => &self.default2,
        }
    }

    /// Resolve active bindings for `settings`, applying `settings.custom_keys` when
    /// `KeySet::UserDefined` is active (or any preset otherwise).
    pub fn resolve(&self, settings: &MenuSettings) -> InputBindings {
        match settings.key_set {
            KeySet::Wasd => self.wasd.clone(),
            KeySet::Default1 => self.default1.clone(),
            KeySet::Default2 => self.default2.clone(),
            KeySet::UserDefined => {
                if settings.has_custom_keys() {
                    InputBindings::from_dik_slots(&settings.custom_keys)
                } else {
                    self.wasd.clone()
                }
            }
        }
    }
}

/// Convert a DirectInput `DIK_*` scan code (`u16`) to an SDL3 [`Scancode`].
pub fn dik_to_scancode(dik: u16) -> Option<Scancode> {
    Some(match dik {
        0x01 => Scancode::Escape,
        0x02 => Scancode::_1,
        0x03 => Scancode::_2,
        0x04 => Scancode::_3,
        0x05 => Scancode::_4,
        0x06 => Scancode::_5,
        0x07 => Scancode::_6,
        0x08 => Scancode::_7,
        0x09 => Scancode::_8,
        0x0a => Scancode::_9,
        0x0b => Scancode::_0,
        0x0c => Scancode::Minus,
        0x0d => Scancode::Equals,
        0x0e => Scancode::Backspace,
        0x0f => Scancode::Tab,
        0x10 => Scancode::Q,
        0x11 => Scancode::W,
        0x12 => Scancode::E,
        0x13 => Scancode::R,
        0x14 => Scancode::T,
        0x15 => Scancode::Y,
        0x16 => Scancode::U,
        0x17 => Scancode::I,
        0x18 => Scancode::O,
        0x19 => Scancode::P,
        0x1a => Scancode::LeftBracket,
        0x1b => Scancode::RightBracket,
        0x1c => Scancode::Return,
        0x1d => Scancode::LCtrl,
        0x1e => Scancode::A,
        0x1f => Scancode::S,
        0x20 => Scancode::D,
        0x21 => Scancode::F,
        0x22 => Scancode::G,
        0x23 => Scancode::H,
        0x24 => Scancode::J,
        0x25 => Scancode::K,
        0x26 => Scancode::L,
        0x27 => Scancode::Semicolon,
        0x28 => Scancode::Apostrophe,
        0x29 => Scancode::Grave,
        0x2a => Scancode::LShift,
        0x2b => Scancode::Backslash,
        0x2c => Scancode::Z,
        0x2d => Scancode::X,
        0x2e => Scancode::C,
        0x2f => Scancode::V,
        0x30 => Scancode::B,
        0x31 => Scancode::N,
        0x32 => Scancode::M,
        0x33 => Scancode::Comma,
        0x34 => Scancode::Period,
        0x35 => Scancode::Slash,
        0x36 => Scancode::RShift,
        0x37 => Scancode::KpMultiply,
        0x38 => Scancode::LAlt,
        0x39 => Scancode::Space,
        0x3a => Scancode::CapsLock,
        0x3b => Scancode::F1,
        0x3c => Scancode::F2,
        0x3d => Scancode::F3,
        0x3e => Scancode::F4,
        0x3f => Scancode::F5,
        0x40 => Scancode::F6,
        0x41 => Scancode::F7,
        0x42 => Scancode::F8,
        0x43 => Scancode::F9,
        0x44 => Scancode::F10,
        0x45 => Scancode::NumLockClear,
        0x46 => Scancode::ScrollLock,
        0x47 => Scancode::Kp7,
        0x48 => Scancode::Kp8,
        0x49 => Scancode::Kp9,
        0x4a => Scancode::KpMinus,
        0x4b => Scancode::Kp4,
        0x4c => Scancode::Kp5,
        0x4d => Scancode::Kp6,
        0x4e => Scancode::KpPlus,
        0x4f => Scancode::Kp1,
        0x50 => Scancode::Kp2,
        0x51 => Scancode::Kp3,
        0x52 => Scancode::Kp0,
        0x53 => Scancode::KpPeriod,
        0x57 => Scancode::F11,
        0x58 => Scancode::F12,
        0x9c => Scancode::KpEnter,
        0x9d => Scancode::RCtrl,
        0xb5 => Scancode::KpDivide,
        0xb7 => Scancode::PrintScreen,
        0xb8 => Scancode::RAlt,
        0xc5 => Scancode::Pause,
        0xc7 => Scancode::Home,
        0xc8 => Scancode::Up,
        0xc9 => Scancode::PageUp,
        0xcb => Scancode::Left,
        0xcd => Scancode::Right,
        0xcf => Scancode::End,
        0xd0 => Scancode::Down,
        0xd1 => Scancode::PageDown,
        0xd2 => Scancode::Insert,
        0xd3 => Scancode::Delete,
        0xdb => Scancode::LGui,
        0xdc => Scancode::RGui,
        0xdd => Scancode::Application,
        _ => return None,
    })
}

/// Convert an SDL3 [`Scancode`] back to a DirectInput `DIK_*` scan code (`u16`).
pub fn scancode_to_dik(sc: Scancode) -> Option<u16> {
    Some(match sc {
        Scancode::Escape => 0x01,
        Scancode::_1 => 0x02,
        Scancode::_2 => 0x03,
        Scancode::_3 => 0x04,
        Scancode::_4 => 0x05,
        Scancode::_5 => 0x06,
        Scancode::_6 => 0x07,
        Scancode::_7 => 0x08,
        Scancode::_8 => 0x09,
        Scancode::_9 => 0x0a,
        Scancode::_0 => 0x0b,
        Scancode::Minus => 0x0c,
        Scancode::Equals => 0x0d,
        Scancode::Backspace => 0x0e,
        Scancode::Tab => 0x0f,
        Scancode::Q => 0x10,
        Scancode::W => 0x11,
        Scancode::E => 0x12,
        Scancode::R => 0x13,
        Scancode::T => 0x14,
        Scancode::Y => 0x15,
        Scancode::U => 0x16,
        Scancode::I => 0x17,
        Scancode::O => 0x18,
        Scancode::P => 0x19,
        Scancode::LeftBracket => 0x1a,
        Scancode::RightBracket => 0x1b,
        Scancode::Return => 0x1c,
        Scancode::LCtrl => 0x1d,
        Scancode::A => 0x1e,
        Scancode::S => 0x1f,
        Scancode::D => 0x20,
        Scancode::F => 0x21,
        Scancode::G => 0x22,
        Scancode::H => 0x23,
        Scancode::J => 0x24,
        Scancode::K => 0x25,
        Scancode::L => 0x26,
        Scancode::Semicolon => 0x27,
        Scancode::Apostrophe => 0x28,
        Scancode::Grave => 0x29,
        Scancode::LShift => 0x2a,
        Scancode::Backslash => 0x2b,
        Scancode::Z => 0x2c,
        Scancode::X => 0x2d,
        Scancode::C => 0x2e,
        Scancode::V => 0x2f,
        Scancode::B => 0x30,
        Scancode::N => 0x31,
        Scancode::M => 0x32,
        Scancode::Comma => 0x33,
        Scancode::Period => 0x34,
        Scancode::Slash => 0x35,
        Scancode::RShift => 0x36,
        Scancode::KpMultiply => 0x37,
        Scancode::LAlt => 0x38,
        Scancode::Space => 0x39,
        Scancode::CapsLock => 0x3a,
        Scancode::F1 => 0x3b,
        Scancode::F2 => 0x3c,
        Scancode::F3 => 0x3d,
        Scancode::F4 => 0x3e,
        Scancode::F5 => 0x3f,
        Scancode::F6 => 0x40,
        Scancode::F7 => 0x41,
        Scancode::F8 => 0x42,
        Scancode::F9 => 0x43,
        Scancode::F10 => 0x44,
        Scancode::NumLockClear => 0x45,
        Scancode::ScrollLock => 0x46,
        Scancode::Kp7 => 0x47,
        Scancode::Kp8 => 0x48,
        Scancode::Kp9 => 0x49,
        Scancode::KpMinus => 0x4a,
        Scancode::Kp4 => 0x4b,
        Scancode::Kp5 => 0x4c,
        Scancode::Kp6 => 0x4d,
        Scancode::KpPlus => 0x4e,
        Scancode::Kp1 => 0x4f,
        Scancode::Kp2 => 0x50,
        Scancode::Kp3 => 0x51,
        Scancode::Kp0 => 0x52,
        Scancode::KpPeriod => 0x53,
        Scancode::F11 => 0x57,
        Scancode::F12 => 0x58,
        Scancode::KpEnter => 0x9c,
        Scancode::RCtrl => 0x9d,
        Scancode::KpDivide => 0xb5,
        Scancode::PrintScreen => 0xb7,
        Scancode::RAlt => 0xb8,
        Scancode::Pause => 0xc5,
        Scancode::Home => 0xc7,
        Scancode::Up => 0xc8,
        Scancode::PageUp => 0xc9,
        Scancode::Left => 0xcb,
        Scancode::Right => 0xcd,
        Scancode::End => 0xcf,
        Scancode::Down => 0xd0,
        Scancode::PageDown => 0xd1,
        Scancode::Insert => 0xd2,
        Scancode::Delete => 0xd3,
        Scancode::LGui => 0xdb,
        Scancode::RGui => 0xdc,
        Scancode::Application => 0xdd,
        _ => return None,
    })
}

/// Keys that `Game.exe` `FUN_005ce660` (`0x5ce660..0x5ce6a8`) rejects as reserved (`TEXT[234]`) **[obs]**:
/// `Escape` (`0x01`), `F10` (`0x44`), `ScrollLock` (`0x46`), `F11` (`0x57`), `KpEnter` (`0x9c`),
/// `PrintScreen` (`0xb7`), `Home` (`0xc7`), `LWin` (`0xdb`), `RWin` (`0xdc`), `Apps` (`0xdd`).
pub fn is_reserved_dik(dik: u16) -> bool {
    matches!(dik, 0x01 | 0x44 | 0x46 | 0x57 | 0x9c | 0xb7 | 0xc7 | 0xdb | 0xdc | 0xdd)
}

pub fn is_reserved_scancode(sc: Scancode) -> bool {
    scancode_to_dik(sc).is_some_and(is_reserved_dik)
}

/// Format a DirectInput scan code for the Shortcuts UI using `Level.res TEXT 0xF443B[179..=233]`
/// (`FUN_005cd010`) **[obs]**.
pub fn key_display_name(dik: u16, sys: &TextSystem) -> String {
    let text_idx: Option<(usize, &str)> = match dik {
        0 => Some((233, "Empty!")),
        0xc8 => Some((179, "Up Arrow")),
        0xd0 => Some((180, "Down Arrow")),
        0xcb => Some((181, "Left Arrow")),
        0xcd => Some((182, "Right Arrow")),
        0x2a => Some((183, "Left Shift")),
        0x36 => Some((184, "Right Shift")),
        0x3a => Some((185, "Caps Lock")),
        0x1d => Some((186, "Left Ctrl")),
        0x9d => Some((187, "Right Ctrl")),
        0x39 => Some((188, "Space")),
        0x0e => Some((189, "Backspace")),
        0x01 => Some((190, "Escape")),
        0x3b => Some((191, "F1")),
        0x3c => Some((192, "F2")),
        0x3d => Some((193, "F3")),
        0x3e => Some((194, "F4")),
        0x3f => Some((195, "F5")),
        0x40 => Some((196, "F6")),
        0x41 => Some((197, "F7")),
        0x42 => Some((198, "F8")),
        0x43 => Some((199, "F9")),
        0x44 => Some((200, "F10")),
        0x57 => Some((201, "F11")),
        0x58 => Some((202, "F12")),
        0x1c => Some((203, "Return")),
        0x45 => Some((204, "Num Lock")),
        0xb5 => Some((205, "Num /")),
        0x37 => Some((206, "Num *")),
        0x4a => Some((207, "Num -")),
        0x4e => Some((208, "Num +")),
        0x9c => Some((209, "Num Return")),
        0x47 => Some((210, "Num 7")),
        0x48 => Some((211, "Num 8")),
        0x49 => Some((212, "Num 9")),
        0x4b => Some((213, "Num 4")),
        0x4c => Some((214, "Num 5")),
        0x4d => Some((215, "Num 6")),
        0x4f => Some((216, "Num 1")),
        0x50 => Some((217, "Num 2")),
        0x51 => Some((218, "Num 3")),
        0x52 => Some((219, "Num 0")),
        0x53 => Some((220, "Num Delete")),
        0xd2 => Some((221, "Insert")),
        0xd3 => Some((222, "Delete")),
        0x38 => Some((223, "Alt")),
        0xb8 => Some((224, "Alt Gr")),
        0x0f => Some((225, "Tab")),
        0xc9 => Some((226, "Prev. Page")),
        0xd1 => Some((227, "Next Page")),
        0xc7 => Some((228, "Home")),
        0xcf => Some((229, "End")),
        0xb7 => Some((230, "Screen Print")),
        0x46 => Some((231, "Scroll Lock")),
        0xc5 => Some((232, "Pause")),
        _ => None,
    };
    if let Some((idx, fb)) = text_idx {
        let s = sys.text(0xf_443b, idx).unwrap_or("").trim();
        return if s.is_empty() { fb.to_string() } else { s.to_string() };
    }
    let ch = match dik {
        0x02 => "1",
        0x03 => "2",
        0x04 => "3",
        0x05 => "4",
        0x06 => "5",
        0x07 => "6",
        0x08 => "7",
        0x09 => "8",
        0x0a => "9",
        0x0b => "0",
        0x0c => "-",
        0x0d => "=",
        0x10 => "Q",
        0x11 => "W",
        0x12 => "E",
        0x13 => "R",
        0x14 => "T",
        0x15 => "Y",
        0x16 => "U",
        0x17 => "I",
        0x18 => "O",
        0x19 => "P",
        0x1a => "[",
        0x1b => "]",
        0x1e => "A",
        0x1f => "S",
        0x20 => "D",
        0x21 => "F",
        0x22 => "G",
        0x23 => "H",
        0x24 => "J",
        0x25 => "K",
        0x26 => "L",
        0x27 => ";",
        0x28 => "'",
        0x29 => "`",
        0x2b => "\\",
        0x2c => "Z",
        0x2d => "X",
        0x2e => "C",
        0x2f => "V",
        0x30 => "B",
        0x31 => "N",
        0x32 => "M",
        0x33 => ",",
        0x34 => ".",
        0x35 => "/",
        other => return format!("0x{other:02x}"),
    };
    ch.to_string()
}

/// Format a DIK code as a compact hex/token string for `settings.toml` (`"none"` for 0).
pub fn dik_to_toml(dik: u16) -> String {
    if dik == 0 {
        "none".to_string()
    } else {
        format!("0x{dik:02x}")
    }
}

/// Parse a DIK code from `settings.toml` (`"none"` -> `0`, `0x..` hex, or decimal).
pub fn dik_from_toml(val: &str) -> Option<u16> {
    let t = val.trim();
    if t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("empty") {
        return Some(0);
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u16>().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::text::TextSystem;

    #[test]
    fn wasd_preset_reserves_camera_keys() {
        let set = KeyBindingSet::fallback();
        let bindings = set.get(KeySet::Wasd);
        assert_eq!(bindings.action_for(Scancode::W), Some(BindAction::ScrollUp));
        assert_eq!(bindings.action_for(Scancode::A), Some(BindAction::ScrollLeft));
        assert_eq!(bindings.action_for(Scancode::S), Some(BindAction::ScrollDown));
        assert_eq!(bindings.action_for(Scancode::D), Some(BindAction::ScrollRight));
        assert_eq!(bindings.action_for(Scancode::E), Some(BindAction::GetUp));
        assert_eq!(bindings.action_for(Scancode::X), Some(BindAction::UnselectAll));
        assert_eq!(bindings.action_for(Scancode::Z), Some(BindAction::SaveQuickAction));
    }

    #[test]
    fn parses_both_keyset_configs_and_maps_text_labels() {
        let Some(gd) = test_game_data() else { return };
        let k1 = KeyConfig::load(&gd, KeySet::Default1).unwrap();
        let k2 = KeyConfig::load(&gd, KeySet::Default2).unwrap();
        assert_eq!(k1.keyset_id, 2);
        assert_eq!(k2.keyset_id, 3);
        assert_eq!(k1, KeyConfig::fallback(KeySet::Default1));
        assert_eq!(k2, KeyConfig::fallback(KeySet::Default2));

        // Every active slot 0..28 has a valid DIK -> SDL Scancode and a TEXT 0xF443B label.
        let sys = TextSystem::load(&gd).unwrap();
        for action in BindAction::ALL {
            assert!(dik_to_scancode(k1.dik_for(action)).is_some(), "k1 {action:?}");
            assert!(dik_to_scancode(k2.dik_for(action)).is_some(), "k2 {action:?}");
            let label = sys.text(0xf_443b, action.text_index()).unwrap_or("");
            assert!(!label.is_empty(), "missing TEXT 0xF443B[{}]", action.text_index());
        }

        // Verify keyset1 vs keyset2 differences in InputBindings.
        let set = KeyBindingSet::load(&gd);
        let b1 = set.get(KeySet::Default1);
        let b2 = set.get(KeySet::Default2);

        assert_eq!(b1.action_for(Scancode::_1), Some(BindAction::SelectHero1));
        assert_eq!(b1.action_for(Scancode::Q), Some(BindAction::SelectAll));
        assert_eq!(b1.action_for(Scancode::D), Some(BindAction::UnselectAll));
        assert_eq!(b1.action_for(Scancode::C), Some(BindAction::CrouchDown));
        assert_eq!(b1.action_for(Scancode::S), Some(BindAction::GetUp));
        assert_eq!(b1.action_for(Scancode::G), Some(BindAction::Action1));
        assert_eq!(b1.action_for(Scancode::H), Some(BindAction::Action2));
        assert_eq!(b1.action_for(Scancode::J), Some(BindAction::Action3));
        assert_eq!(b1.action_for(Scancode::Semicolon), Some(BindAction::ToggleMinimap));
        assert_eq!(b1.action_for(Scancode::CapsLock), Some(BindAction::DisplayOutlines));
        assert_eq!(b1.action_for(Scancode::LAlt), Some(BindAction::DisplayFov));
        assert_eq!(b1.action_for(Scancode::F5), Some(BindAction::QuickSave));
        assert_eq!(b1.action_for(Scancode::F9), Some(BindAction::QuickLoad));

        assert_eq!(b2.action_for(Scancode::Kp1), Some(BindAction::SelectHero1));
        assert_eq!(b2.action_for(Scancode::Kp6), Some(BindAction::SelectAll));
        assert_eq!(b2.action_for(Scancode::Kp0), Some(BindAction::UnselectAll));
        assert_eq!(b2.action_for(Scancode::PageDown), Some(BindAction::CrouchDown));
        assert_eq!(b2.action_for(Scancode::PageUp), Some(BindAction::GetUp));
        assert_eq!(b2.action_for(Scancode::Kp7), Some(BindAction::Action1));
        assert_eq!(b2.action_for(Scancode::Kp8), Some(BindAction::Action2));
        assert_eq!(b2.action_for(Scancode::Kp9), Some(BindAction::Action3));
        assert_eq!(b2.action_for(Scancode::KpMultiply), Some(BindAction::ToggleMinimap));
        assert_eq!(b2.action_for(Scancode::RAlt), Some(BindAction::DisplayFov));

        let wasd = set.get(KeySet::Wasd);
        assert_eq!(wasd.action_for(Scancode::W), Some(BindAction::ScrollUp));
        assert_eq!(wasd.action_for(Scancode::A), Some(BindAction::ScrollLeft));
        assert_eq!(wasd.action_for(Scancode::S), Some(BindAction::ScrollDown));
        assert_eq!(wasd.action_for(Scancode::D), Some(BindAction::ScrollRight));
        assert_eq!(wasd.action_for(Scancode::E), Some(BindAction::GetUp));
        assert_eq!(wasd.action_for(Scancode::X), Some(BindAction::UnselectAll));
        assert_eq!(wasd.action_for(Scancode::Z), Some(BindAction::SaveQuickAction));

        // Reject corrupt header/size.
        assert!(KeyConfig::parse(&[0u8; 10]).is_err());
        let mut bad = gd.read(&["DATA", "Configuration", "keyset1.cfg"]).unwrap();
        bad[0] ^= 0xff;
        assert!(KeyConfig::parse(&bad).is_err());

        // Binary RHKeyConfig encode/parse round-trip matches shipped bytes exactly.
        let raw1 = gd.read(&["DATA", "Configuration", "keyset1.cfg"]).unwrap();
        assert_eq!(k1.encode(), raw1);
        let raw2 = gd.read(&["DATA", "Configuration", "keyset2.cfg"]).unwrap();
        assert_eq!(k2.encode(), raw2);
    }

    #[test]
    fn custom_key_rebinding_conflict_and_reserved_rules() {
        let mut slots = InputBindings::preset_diks(KeySet::Wasd);
        // Reserved keys (`FUN_005ce660`) are rejected without mutating the slot.
        let prev = slots[BindAction::CrouchDown.slot()];
        assert_eq!(
            InputBindings::rebind_slot(&mut slots, BindAction::CrouchDown.slot(), Scancode::Escape),
            RebindOutcome::Reserved
        );
        assert_eq!(
            InputBindings::rebind_slot(&mut slots, BindAction::CrouchDown.slot(), Scancode::Home),
            RebindOutcome::Reserved
        );
        assert_eq!(
            InputBindings::rebind_slot(&mut slots, BindAction::CrouchDown.slot(), Scancode::F10),
            RebindOutcome::Reserved
        );
        assert_eq!(slots[BindAction::CrouchDown.slot()], prev);

        // Binding an already-assigned key clears the previous holder (`0x5cec03..0x5cec34`).
        let scroll_up_slot = BindAction::ScrollUp.slot();
        assert_eq!(dik_to_scancode(slots[scroll_up_slot]), Some(Scancode::W));
        assert_eq!(
            InputBindings::rebind_slot(&mut slots, BindAction::CrouchDown.slot(), Scancode::W),
            RebindOutcome::Bound { cleared_slot: Some(scroll_up_slot) }
        );
        assert_eq!(slots[scroll_up_slot], 0);
        assert_eq!(dik_to_scancode(slots[BindAction::CrouchDown.slot()]), Some(Scancode::W));

        // Binding a fresh key (V) leaves all other slots intact and resolves through KeyBindingSet.
        assert_eq!(
            InputBindings::rebind_slot(&mut slots, BindAction::Action1.slot(), Scancode::V),
            RebindOutcome::Bound { cleared_slot: None }
        );
        let set = KeyBindingSet::fallback();
        let settings = MenuSettings {
            key_set: KeySet::UserDefined,
            custom_keys: slots,
            ..MenuSettings::default()
        };
        let resolved = set.resolve(&settings);
        assert_eq!(resolved.action_for(Scancode::W), Some(BindAction::CrouchDown));
        assert_eq!(resolved.action_for(Scancode::V), Some(BindAction::Action1));
        assert_eq!(resolved.scancode_for(BindAction::ScrollUp), None);

        // Every DIK code mapped by dik_to_scancode round-trips through scancode_to_dik.
        for dik in 1u16..=0xff {
            if let Some(sc) = dik_to_scancode(dik) {
                assert_eq!(scancode_to_dik(sc), Some(dik), "round-trip failed for DIK 0x{dik:02x}");
            }
        }
    }
}
