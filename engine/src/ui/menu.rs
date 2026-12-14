//! Menus: Main Menu, Pause Menu, Options Menu, and Mission-Select Screen.
//!
//! Uses `DEFAULT.RES` widgets (`BTTN 0xbe`, `NPTF 0xbf`, `SLID 0xc9`, `RDO 0xd3`, `PIC 0x93`/`0xa2`/`0x135`/`0x7b`/`0x11b`),
//! `Start.sxt` (`2047/data/Interface/Start.sxt`) for the Main Menu backdrop, `Level.res TEXT 0xF443B`
//! localized strings, `.red` mission briefings, and `menu.fxg` SFX via [`Audio::play_menu_sfx`].

use crate::audio::Audio;
use crate::formats::backdrop::{Image565, read_images};
use crate::formats::sres::ResBody;
use crate::gamedata::GameData;
use crate::input::{
    BindAction, InputBindings, NUM_ACTIVE_KEYS, RebindOutcome, key_display_name,
};
use crate::save::{
    DEFAULT_PROFILE_NAME, MAX_PROFILE_NAME_LEN, MAX_PROFILES, PlayerProfile, SaveSlot,
    SaveSlotInfo, delete_slot, format_timestamp, list_slots, sanitize_profile_name,
};
use crate::text::{TextRenderer, TextSystem, mission_to_red_code, wrap_text};
use crate::ui::UiAction;
use crate::ui::assets::{
    BTN_SCROLL_DOWN, BTN_SCROLL_UP, BTTN_MENU, BTTN_MOVIE_INTRO, BTTN_MOVIE_OUTRO, CUR_DEFAULT,
    CUR_HOVER_UI, NPTF_BAR, PIC_CAMPAIGN_SCROLL, PIC_CREDITS_ROLL, PIC_DIVIDER, PIC_MAIN_SPLASH,
    PIC_MENU_COLUMN, PIC_PAUSE_SCROLL, PIC_WIDE_SCROLL, RectI, SFX_CLICK, SFX_CONFIRM,
    SFX_HOVER, SFX_MISSION_SLIDER, SLID_OPTIONS, UiTextures, WidgetState, draw_centered_in_rect,
    find_slot, menu_text,
};
use anyhow::Result;
use sdl3::event::Event;
use sdl3::keyboard::{Keycode, Mod, Scancode};
use sdl3::mouse::MouseButton;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget};
use std::path::Path;

/// Visible menu page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuScreen {
    #[default]
    Main,
    Pause,
    Options,
    MissionSelect,
    SaveLoad,
    Profiles,
    Movies,
    Credits,
    Shortcuts,
    /// Options → Cheats **[eng]**: every console code as a button (in a mission only).
    Cheats,
}

/// Whether [`MenuScreen::SaveLoad`] is loading or saving a mission slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaveLoadMode {
    #[default]
    Load,
    Save,
}

/// Gameplay difficulty preset exposed in the Options menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Difficulty {
    Easy,
    #[default]
    Medium,
    Hard,
}

/// Keyboard control preset exposed in the Options menu (`Default 1` = QWERTY/arrows, `Default 2` = numpad,
/// `UserDefined` = custom per-action DIK scan codes stored in [`MenuSettings::custom_keys`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeySet {
    #[default]
    Wasd,
    Default1,
    Default2,
    UserDefined,
}

/// Size of the HUD and menus **[eng]** (Options → "UI size"). `Auto` stays at 1× up to 1440p and
/// only enlarges them on very tall windows, where the original's 800×600-era layout gets tiny:
/// 1.25× from 1600 px of height, 1.5× from 2000 px (4K) ([`UiScale::factor`]). R42 used 1.5× from
/// 1000 px and 2× from 1300 px, which playtesting found far too big.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiScale {
    #[default]
    Auto,
    X1,
    X1_25,
    X1_5,
    X2,
}

impl UiScale {
    pub const ALL: [UiScale; 5] = [UiScale::Auto, UiScale::X1, UiScale::X1_25, UiScale::X1_5, UiScale::X2];

    /// UI magnification for a `view`-sized window: the chosen size, but never so large that the
    /// logical UI screen drops under the 800×600 layout minimum.
    pub fn factor(self, view: (u32, u32)) -> f32 {
        let want: f32 = match self {
            UiScale::Auto if view.1 >= 2000 => 1.5,
            UiScale::Auto if view.1 >= 1600 => 1.25,
            UiScale::Auto | UiScale::X1 => 1.0,
            UiScale::X1_25 => 1.25,
            UiScale::X1_5 => 1.5,
            UiScale::X2 => 2.0,
        };
        let room = (view.0 as f32 / 800.0).min(view.1 as f32 / 600.0).max(1.0);
        // Keep to the offered steps (other fractional steps would blur the pixel art for nothing).
        let fits = if room >= 2.0 {
            2.0
        } else if room >= 1.5 {
            1.5
        } else if room >= 1.25 {
            1.25
        } else {
            1.0
        };
        want.min(fits)
    }

    /// The next size (the Options button cycles).
    pub fn next(self) -> UiScale {
        let i = Self::ALL.iter().position(|&u| u == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    /// `settings.toml` value.
    pub fn config_str(self) -> &'static str {
        match self {
            UiScale::Auto => "auto",
            UiScale::X1 => "1",
            UiScale::X1_25 => "1.25",
            UiScale::X1_5 => "1.5",
            UiScale::X2 => "2",
        }
    }

    pub fn from_config_str(s: &str) -> Option<UiScale> {
        Self::ALL.into_iter().find(|u| u.config_str() == s)
    }

    fn label(self) -> &'static str {
        match self {
            UiScale::Auto => "Auto",
            UiScale::X1 => "1x",
            UiScale::X1_25 => "1.25x",
            UiScale::X1_5 => "1.5x",
            UiScale::X2 => "2x",
        }
    }
}

/// Default PC comments frequency notch (`0..=9`, `Game.exe` `RHSoundConfig::ctor` `0x5b2138`) **[obs]**.
pub const DEFAULT_COMMENTS_FREQUENCY: u8 = 5;
/// Maximum PC comments frequency notch (`Game.exe` `RHMenuSound` `0x542d1b`, 10 steps `0..=9`) **[obs]**.
pub const MAX_COMMENTS_FREQUENCY: u8 = 9;
/// Credits scroll speed in pixels per second (`Game.exe` `0x52fcf7`: 1 px per 20 ms = 50 px/s) **[obs]**.
pub const CREDITS_SCROLL_PX_PER_SEC: f32 = 50.0;

/// Cheats screen geometry (same 592 px scroll as Options): first row, row pitch, Back button.
const CHEAT_ROW_Y: i32 = 72;
const CHEAT_ROW_STEP: i32 = 37;
const CHEAT_BTN_W: i32 = 150;

/// Options scroll geometry (`MenuScreen::Options`): the original's `PIC 0xa2` scroll is 3-sliced
/// to 592 px (`notes/hud-menus.md`), so the whole panel fits the 800x600 minimum window. Offsets
/// are from the panel top [eng: rows packed to fit].
const OPT_W: i32 = 520;
const OPT_H: i32 = 592;
const OPT_SLIDER_Y: i32 = 90;
const OPT_SLIDER_STEP: i32 = 26;
const OPT_GFX_Y: i32 = 230;
/// Graphics toggles: two columns of [`OPT_TOGGLE_ROWS`] (4 rows since "HD backgrounds" [eng]).
const OPT_TOGGLE_Y: i32 = 252;
const OPT_TOGGLE_STEP: i32 = 28;
const OPT_TOGGLE_ROWS: i32 = 4;
const OPT_TOGGLE_X0: i32 = 40;
const OPT_TOGGLE_COL_W: i32 = 220;
const OPT_DIFF_Y: i32 = 368;
/// UI scale and zoom share one row.
const OPT_SCALE_Y: i32 = 406;
const OPT_KEYS_Y: i32 = 444;
const OPT_ACTIONS_Y: i32 = 482;
const OPT_HELP_Y: i32 = 524;

/// Persistent audio/graphics/difficulty/keyset settings edited in [`MenuScreen::Options`] /
/// [`MenuScreen::Shortcuts`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuSettings {
    pub fx_volume: f32,
    pub music_volume: f32,
    pub dialogue_volume: f32,
    /// Actor voice-bark volume (`Level.res TEXT 0xf443b[59]`, `RHSoundConfig+0x06`) **[obs]**.
    pub comments_volume: f32,
    /// Hero voice-bark frequency tier `0..=9` (`Level.res TEXT 0xf443b[60]`, `RHSoundConfig+0x08`) **[obs]**.
    pub comments_frequency: u8,
    pub transparent_shadows: bool,
    pub alpha_fov: bool,
    /// Render ambient background map animations (`Level.res TEXT 0xf443b[50]`, `RHGraphicConfig+0x00`) **[obs]**.
    pub background_animations: bool,
    /// Render effect animations (`Level.res TEXT 0xf443b[49]`, `RHGraphicConfig+0x03`) **[obs]**.
    pub effect_animations: bool,
    pub display_outlines: bool,
    pub auto_continue_melee: bool,
    pub difficulty: Difficulty,
    pub key_set: KeySet,
    /// User-defined 28-slot DirectInput scan codes (`RHPlayerProfile+0x3c`, `0` = unbound) **[obs]**.
    pub custom_keys: [u16; NUM_ACTIVE_KEYS],
    /// Zoom out to 0.4× (default) instead of the classic 0.75× limit **[eng]**.
    pub wide_zoom: bool,
    /// HUD and menu size **[eng]**.
    pub ui_scale: UiScale,
    /// Draw level backdrops from the player's AI-upscaled pack (`rhhdpack`) when zoomed in **[eng]**.
    pub hd_backgrounds: bool,
}

impl MenuSettings {
    /// Whether any custom key binding has been recorded in [`Self::custom_keys`].
    pub fn has_custom_keys(&self) -> bool {
        self.custom_keys.iter().any(|&k| k != 0)
    }
}

impl Default for MenuSettings {
    fn default() -> Self {
        Self {
            fx_volume: 0.85,
            music_volume: 0.70,
            dialogue_volume: 0.90,
            comments_volume: 0.90,
            comments_frequency: DEFAULT_COMMENTS_FREQUENCY,
            transparent_shadows: true,
            alpha_fov: true,
            background_animations: true,
            effect_animations: true,
            display_outlines: true,
            auto_continue_melee: true,
            difficulty: Difficulty::Medium,
            key_set: KeySet::Wasd,
            custom_keys: [0; NUM_ACTIVE_KEYS],
            wide_zoom: true,
            ui_scale: UiScale::Auto,
            hd_backgrounds: false,
        }
    }
}

/// One `.rhm` campaign/skirmish mission entry discovered under `DATA/Levels/`.
#[derive(Debug, Clone)]
pub struct MissionEntry {
    pub stem: String,
    pub code: String,
    pub title: String,
    pub subtitle: String,
    pub briefing_preview: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BtnAction {
    OpenMissionSelect,
    QuickPlay,
    NewGame,
    LoadGame,
    SaveGame,
    OpenOptions,
    OpenProfiles,
    OpenMovies,
    OpenCredits,
    OpenShortcuts,
    QuitGame,
    ResumeGame,
    RestartMission,
    ReturnFromPause,
    ConfirmOptions,
    CancelOptions,
    SetDifficulty(Difficulty),
    OpenCheats,
    CloseCheats,
    CycleUiScale,
    ToggleWideZoom,
    RunCheat(crate::ui::console::Cheat),
    SetKeySet(KeySet),
    StartSelectedMission,
    BackToMain,
    ScrollMissionsUp,
    ScrollMissionsDown,
    ConfirmSlotAction,
    DeleteSelectedSlot,
    BackFromSaveLoad,
    ConfirmYes,
    ConfirmNo,
    // Profiles screen
    SelectHighlightedProfile,
    OpenNewProfile,
    OpenRenameProfile,
    OpenDeleteProfile,
    ProfileModalDifficulty(Difficulty),
    ProfileModalConfirm,
    ProfileModalCancel,
    // Movies screen
    PlayIntroMovie,
    PlayOutroMovie,
    // Shortcuts screen
    ShortcutPreset(KeySet),
    ScrollShortcutsUp,
    ScrollShortcutsDown,
    ClearSelectedShortcut,
    ConfirmShortcuts,
    CancelShortcuts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmKind {
    Delete(usize),
    Overwrite(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ProfileModal {
    New { name: String, difficulty: Difficulty },
    Rename { id: u32, name: String },
    Delete { id: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SliderId {
    Fx,
    Music,
    Dialogue,
    CommentsVolume,
    CommentsFrequency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToggleId {
    TransparentShadows,
    AlphaFov,
    BackgroundAnimations,
    EffectAnimations,
    DisplayOutlines,
    AutoContinueMelee,
    HdBackgrounds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    Button(usize),
    Slider(SliderId),
    Toggle(ToggleId),
    MissionRow(usize),
    SaveSlotRow(usize),
    ProfileRow(usize),
    ShortcutRow(usize),
}

struct BtnSpec {
    rect: RectI,
    label: String,
    action: BtnAction,
    enabled: bool,
    selected: bool,
}

struct SliderSpec {
    id: SliderId,
    label: String,
    rect: RectI,
    value: f32,
}

struct ToggleSpec {
    id: ToggleId,
    label: String,
    rect: RectI,
    checked: bool,
}

struct ScreenLayout {
    buttons: Vec<BtnSpec>,
    sliders: Vec<SliderSpec>,
    toggles: Vec<ToggleSpec>,
    mission_rows: Vec<(usize, RectI)>,
    slot_rows: Vec<(usize, RectI)>,
    profile_rows: Vec<(usize, RectI)>,
    shortcut_rows: Vec<(usize, RectI)>,
}

/// Interactive Main, Pause, Options, Mission-Select, Save/Load, Profiles, Movies, Credits, and
/// Shortcuts menus.
pub struct Menu {
    pub screen: MenuScreen,
    pub return_screen: MenuScreen,
    pub settings: MenuSettings,
    saved_settings: MenuSettings,
    pub missions: Vec<MissionEntry>,
    pub selected_mission: usize,
    pub mission_scroll: usize,
    pub has_campaign_progress: bool,
    pub save_load_mode: SaveLoadMode,
    pub save_slots: Vec<SaveSlotInfo>,
    pub selected_slot: usize,
    pub profiles: Vec<PlayerProfile>,
    pub active_profile_id: u32,
    pub selected_profile: usize,
    profile_modal: Option<ProfileModal>,
    pub outro_unlocked: bool,
    pub credits_scroll: f32,
    credits_max_scroll: f32,
    shortcuts_keys: [u16; NUM_ACTIVE_KEYS],
    shortcuts_key_set: KeySet,
    /// Working copy of the user-defined set while the Shortcuts screen is open: preset switches
    /// stash edits here, and only `OK` copies it into `settings.custom_keys` (Cancel discards).
    shortcuts_custom_draft: [u16; NUM_ACTIVE_KEYS],
    shortcuts_scroll: usize,
    shortcuts_selected: usize,
    shortcuts_listening: Option<usize>,
    shortcuts_status: Option<String>,
    pub start_backdrop: Option<Image565>,
    /// Cheats screen **[eng]**: current state of the toggle codes (set by the game each frame).
    pub cheat_toggles: Vec<(crate::ui::console::Cheat, bool)>,
    /// Cheats screen: what the last code answered (the console's lines).
    pub cheat_status: Vec<String>,
    pub mouse_pos: (f32, f32),
    pub draw_cursor: bool,
    last_view: (i32, i32),
    hover: Option<HoverTarget>,
    pressed_btn: Option<usize>,
    dragging_slider: Option<SliderId>,
    confirm: Option<ConfirmKind>,
}

impl Menu {
    /// Build menus, loading `Start.sxt` (if present) and scanning all `.rhm` missions.
    pub fn new(gd: &GameData, sys: &TextSystem) -> Result<Self> {
        Self::with_screen(gd, sys, MenuScreen::Main)
    }

    /// Build menus starting on `screen`.
    pub fn with_screen(gd: &GameData, sys: &TextSystem, screen: MenuScreen) -> Result<Self> {
        let start_backdrop = gd
            .find(&["2047", "data", "Interface", "Start.sxt"])
            .or_else(|| gd.find(&["DATA", "Interface", "Start.sxt"]))
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| read_images(&bytes).ok())
            .and_then(|mut imgs| (!imgs.is_empty()).then(|| imgs.swap_remove(0)));

        let credits_h = sys.pic(PIC_CREDITS_ROLL).map_or(7659.0, |p| p.height as f32);
        let missions = discover_missions(gd, sys);
        let save_slots = list_slots();
        Ok(Self {
            screen,
            return_screen: MenuScreen::Main,
            settings: MenuSettings::default(),
            saved_settings: MenuSettings::default(),
            missions,
            selected_mission: 0,
            mission_scroll: 0,
            has_campaign_progress: false,
            save_load_mode: SaveLoadMode::Load,
            save_slots,
            selected_slot: 0,
            profiles: vec![PlayerProfile::new(0, DEFAULT_PROFILE_NAME, 1)],
            active_profile_id: 0,
            selected_profile: 0,
            profile_modal: None,
            outro_unlocked: false,
            credits_scroll: 0.0,
            credits_max_scroll: credits_h,
            shortcuts_keys: InputBindings::preset_diks(KeySet::Wasd),
            shortcuts_key_set: KeySet::Wasd,
            shortcuts_custom_draft: [0; NUM_ACTIVE_KEYS],
            shortcuts_scroll: 0,
            shortcuts_selected: 0,
            shortcuts_listening: None,
            shortcuts_status: None,
            start_backdrop,
            cheat_toggles: Vec::new(),
            cheat_status: Vec::new(),
            mouse_pos: (512.0, 384.0),
            draw_cursor: true,
            last_view: (1024, 768),
            hover: None,
            pressed_btn: None,
            dragging_slider: None,
            confirm: None,
        })
    }

    /// Replace active and saved settings (used at startup or when switching player profiles).
    pub fn set_settings(&mut self, settings: MenuSettings) {
        self.settings = settings;
        self.saved_settings = settings;
    }

    /// Sync the profile list and active profile ID into the menu (and update [`Self::outro_unlocked`]).
    pub fn set_profiles(&mut self, profiles: Vec<PlayerProfile>, active_id: u32) {
        self.profiles = if profiles.is_empty() {
            vec![PlayerProfile::new(0, DEFAULT_PROFILE_NAME, 1)]
        } else {
            profiles
        };
        self.active_profile_id = active_id;
        if let Some(pos) = self.profiles.iter().position(|p| p.id == active_id) {
            self.selected_profile = pos;
            self.outro_unlocked = self.profiles[pos].outro_unlocked();
        } else {
            self.selected_profile = 0;
            self.outro_unlocked = self.profiles[0].outro_unlocked();
        }
    }

    /// Active player profile metadata, if present.
    pub fn active_profile(&self) -> Option<&PlayerProfile> {
        self.profiles
            .iter()
            .find(|p| p.id == self.active_profile_id)
            .or_else(|| self.profiles.first())
    }

    /// Modal prompts and key binding capture suppress global hotkeys.
    pub fn is_capturing_input(&self) -> bool {
        self.confirm.is_some() || self.profile_modal.is_some() || self.shortcuts_listening.is_some()
    }

    /// Advance time-driven menu animations (currently the `50 px/s` Credits scroll, `0x52fcf7`).
    pub fn update(&mut self, dt: f64) {
        if self.screen == MenuScreen::Credits {
            self.credits_scroll = (self.credits_scroll + dt.max(0.0) as f32 * CREDITS_SCROLL_PX_PER_SEC)
                .min(self.credits_max_scroll);
        }
    }

    /// Re-scan save slot headers from the platform save directory.
    pub fn refresh_save_slots(&mut self) {
        self.save_slots = list_slots();
        if self.selected_slot >= self.save_slots.len() {
            self.selected_slot = 0;
        }
    }

    pub fn has_any_save(&self) -> bool {
        self.save_slots.iter().any(SaveSlotInfo::occupied)
    }

    /// Switch to `screen`, saving settings when entering [`MenuScreen::Options`].
    pub fn open(&mut self, screen: MenuScreen) {
        if screen == MenuScreen::Options && !matches!(self.screen, MenuScreen::Options | MenuScreen::Shortcuts | MenuScreen::Cheats) {
            self.return_screen = self.screen;
            self.saved_settings = self.settings;
        }
        if matches!(screen, MenuScreen::Main | MenuScreen::Pause | MenuScreen::SaveLoad) {
            self.refresh_save_slots();
        }
        if screen == MenuScreen::Credits {
            self.credits_scroll = 0.0;
        }
        if screen == MenuScreen::Cheats {
            self.cheat_status.clear();
        }
        if screen == MenuScreen::Shortcuts {
            self.init_shortcuts_editor();
        }
        self.screen = screen;
        self.hover = None;
        self.pressed_btn = None;
        self.dragging_slider = None;
        self.confirm = None;
        self.profile_modal = None;
        self.shortcuts_listening = None;
        self.shortcuts_status = None;
    }

    fn init_shortcuts_editor(&mut self) {
        self.shortcuts_key_set = self.settings.key_set;
        self.shortcuts_custom_draft = self.settings.custom_keys;
        self.shortcuts_keys = match self.settings.key_set {
            KeySet::UserDefined if self.settings.has_custom_keys() => self.settings.custom_keys,
            other => InputBindings::preset_diks(other),
        };
        self.shortcuts_scroll = 0;
        self.shortcuts_selected = 0;
        self.shortcuts_listening = None;
        self.shortcuts_status = None;
    }

    /// Open [`MenuScreen::SaveLoad`] in Load or Save mode, remembering `self.screen`.
    pub fn open_save_load(&mut self, mode: SaveLoadMode) {
        if self.screen != MenuScreen::SaveLoad {
            self.return_screen = self.screen;
        }
        self.save_load_mode = mode;
        self.refresh_save_slots();
        if mode == SaveLoadMode::Save && self.save_slots.get(self.selected_slot).is_some_and(|s| s.slot == SaveSlot::Quicksave) {
            // Default manual Save cursor to Slot 1 rather than Quicksave.
            if self.save_slots.len() > 1 {
                self.selected_slot = 1;
            }
        }
        self.screen = MenuScreen::SaveLoad;
        self.hover = None;
        self.pressed_btn = None;
        self.dragging_slider = None;
        self.confirm = None;
        self.profile_modal = None;
    }

    /// Configure the viewport dimensions before the first [`Self::draw`].
    pub fn set_view_size(&mut self, width: u32, height: u32) {
        self.last_view = (width.max(1) as i32, height.max(1) as i32);
    }

    /// Handle an SDL3 event, updating menu state, playing `menu.fxg` SFX, and returning any [`UiAction`].
    pub fn handle_event(
        &mut self,
        event: &Event,
        sys: &TextSystem,
        mut audio: Option<&mut Audio>,
    ) -> Option<UiAction> {
        match event {
            Event::Window { win_event: sdl3::event::WindowEvent::Resized(w, h), .. } => {
                let view = ((*w).max(1) as u32, (*h).max(1) as u32);
                let scale = self.settings.ui_scale.factor(view);
                self.set_view_size((view.0 as f32 / scale).round() as u32, (view.1 as f32 / scale).round() as u32);
                None
            }
            Event::Window { win_event: sdl3::event::WindowEvent::FocusLost, .. } => {
                self.pressed_btn = None;
                self.dragging_slider = None;
                self.hover = None;
                None
            }
            Event::TextInput { text, .. } => {
                if let Some(ProfileModal::New { name, .. } | ProfileModal::Rename { name, .. }) =
                    self.profile_modal.as_mut()
                {
                    for ch in text.chars() {
                        if !ch.is_control() && name.chars().count() < MAX_PROFILE_NAME_LEN {
                            name.push(ch);
                        }
                    }
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            Event::KeyDown { keycode, scancode, keymod, repeat: false, .. } => {
                if let Some(slot) = self.shortcuts_listening {
                    return self.handle_shortcut_capture(slot, *scancode, sys, audio);
                }
                if self.profile_modal.is_some() {
                    return self.handle_profile_modal_key(*keycode, *keymod, audio);
                }
                if let Some(key) = *keycode {
                    return self.handle_key(key, audio.as_deref_mut());
                }
                None
            }
            Event::MouseWheel { y, .. } => {
                if *y != 0.0 {
                    match self.screen {
                        MenuScreen::MissionSelect => {
                            self.scroll_missions(if *y > 0.0 { -2 } else { 2 });
                            play_sfx(&mut audio, SFX_HOVER);
                        }
                        MenuScreen::Shortcuts if self.shortcuts_listening.is_none() => {
                            self.scroll_shortcuts(if *y > 0.0 { -2 } else { 2 });
                            play_sfx(&mut audio, SFX_HOVER);
                        }
                        MenuScreen::Credits => {
                            let step = if *y > 0.0 { -48.0 } else { 48.0 };
                            self.credits_scroll = (self.credits_scroll + step).clamp(0.0, self.credits_max_scroll);
                        }
                        _ => {}
                    }
                }
                None
            }
            Event::MouseMotion { x, y, .. } => {
                let (x, y) = (*x, *y);
                self.mouse_pos = (x, y);
                if let Some(sid) = self.dragging_slider {
                    let layout = self.layout(sys);
                    if let Some(sl) = layout.sliders.iter().find(|s| s.id == sid) {
                        self.set_slider_from_x(sid, sl.rect, x);
                        return Some(UiAction::UpdateSettings(self.settings));
                    }
                    return None;
                }
                let prev = self.hover;
                self.hover = self.hit_test(sys, x, y);
                if self.hover.is_some() && self.hover != prev {
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            Event::MouseButtonDown { mouse_btn: MouseButton::Right, x, y, .. } => {
                let (x, y) = (*x, *y);
                self.mouse_pos = (x, y);
                if self.screen == MenuScreen::Shortcuts
                    && let Some(HoverTarget::ShortcutRow(idx)) = self.hit_test(sys, x, y)
                    && idx < NUM_ACTIVE_KEYS
                {
                    self.shortcuts_selected = idx;
                    self.shortcuts_listening = None;
                    self.shortcuts_keys[idx] = 0;
                    self.shortcuts_key_set = KeySet::UserDefined;
                    self.shortcuts_status = Some(self.label_or(sys, 233, "Empty!"));
                    play_sfx(&mut audio, SFX_CLICK);
                }
                None
            }
            Event::MouseButtonDown { mouse_btn: MouseButton::Left, x, y, clicks, .. } => {
                let (x, y, clicks) = (*x, *y, *clicks);
                self.mouse_pos = (x, y);
                if self.screen == MenuScreen::Credits {
                    play_sfx(&mut audio, SFX_CONFIRM);
                    self.open(MenuScreen::Main);
                    return None;
                }
                if self.shortcuts_listening.is_some() {
                    self.shortcuts_listening = None;
                }
                let hit = self.hit_test(sys, x, y);
                self.hover = hit;
                match hit {
                    Some(HoverTarget::Button(i)) => {
                        let layout = self.layout(sys);
                        if layout.buttons.get(i).is_some_and(|b| b.enabled) {
                            self.pressed_btn = Some(i);
                        }
                        None
                    }
                    Some(HoverTarget::Slider(sid)) => {
                        self.dragging_slider = Some(sid);
                        let layout = self.layout(sys);
                        if let Some(sl) = layout.sliders.iter().find(|s| s.id == sid) {
                            self.set_slider_from_x(sid, sl.rect, x);
                            play_sfx(&mut audio, SFX_MISSION_SLIDER);
                            return Some(UiAction::UpdateSettings(self.settings));
                        }
                        None
                    }
                    Some(HoverTarget::Toggle(tid)) => {
                        match tid {
                            ToggleId::TransparentShadows => {
                                self.settings.transparent_shadows = !self.settings.transparent_shadows
                            }
                            ToggleId::AlphaFov => self.settings.alpha_fov = !self.settings.alpha_fov,
                            ToggleId::BackgroundAnimations => {
                                self.settings.background_animations =
                                    !self.settings.background_animations
                            }
                            ToggleId::EffectAnimations => {
                                self.settings.effect_animations = !self.settings.effect_animations
                            }
                            ToggleId::DisplayOutlines => {
                                self.settings.display_outlines = !self.settings.display_outlines
                            }
                            ToggleId::AutoContinueMelee => {
                                self.settings.auto_continue_melee =
                                    !self.settings.auto_continue_melee
                            }
                            ToggleId::HdBackgrounds => self.settings.hd_backgrounds = !self.settings.hd_backgrounds,
                        }
                        play_sfx(&mut audio, SFX_CLICK);
                        Some(UiAction::UpdateSettings(self.settings))
                    }
                    Some(HoverTarget::MissionRow(idx)) => {
                        if idx < self.missions.len() {
                            self.selected_mission = idx;
                            play_sfx(&mut audio, SFX_MISSION_SLIDER);
                        }
                        None
                    }
                    Some(HoverTarget::SaveSlotRow(idx)) => {
                        if idx < self.save_slots.len() {
                            self.selected_slot = idx;
                            play_sfx(&mut audio, SFX_MISSION_SLIDER);
                            if clicks >= 2 && self.save_load_mode == SaveLoadMode::Load
                                && self.save_slots[idx].header.is_some()
                            {
                                return self.trigger_button(BtnAction::ConfirmSlotAction, audio);
                            }
                        }
                        None
                    }
                    Some(HoverTarget::ProfileRow(idx)) => {
                        if idx < self.profiles.len() {
                            self.selected_profile = idx;
                            play_sfx(&mut audio, SFX_MISSION_SLIDER);
                            if clicks >= 2 {
                                return self.trigger_button(BtnAction::SelectHighlightedProfile, audio);
                            }
                        }
                        None
                    }
                    Some(HoverTarget::ShortcutRow(idx)) => {
                        if idx < NUM_ACTIVE_KEYS {
                            self.shortcuts_selected = idx;
                            self.shortcuts_listening = Some(idx);
                            self.shortcuts_status = Some("Press a key to bind (Esc to cancel)".to_string());
                            play_sfx(&mut audio, SFX_CLICK);
                        }
                        None
                    }
                    None => None,
                }
            }
            Event::MouseButtonUp { mouse_btn: MouseButton::Left, x, y, .. } => {
                let (x, y) = (*x, *y);
                self.mouse_pos = (x, y);
                let was_slider = self.dragging_slider.take();
                let pressed = self.pressed_btn.take();
                let hit = self.hit_test(sys, x, y);
                self.hover = hit;
                if was_slider.is_some() {
                    return Some(UiAction::UpdateSettings(self.settings));
                }
                if let (Some(p_idx), Some(HoverTarget::Button(h_idx))) = (pressed, hit)
                    && p_idx == h_idx
                {
                    let layout = self.layout(sys);
                    if let Some(btn) = layout.buttons.get(p_idx)
                        && btn.enabled
                    {
                        return self.trigger_button(btn.action, audio);
                    }
                }
                None
            }
            _ => None,
        }
    }

    pub fn pending_confirm(&self) -> bool {
        self.confirm.is_some() || matches!(self.profile_modal, Some(ProfileModal::Delete { .. }))
    }

    fn handle_shortcut_capture(
        &mut self,
        slot: usize,
        scancode: Option<Scancode>,
        sys: &TextSystem,
        mut audio: Option<&mut Audio>,
    ) -> Option<UiAction> {
        let Some(sc) = scancode else {
            return None;
        };
        if sc == Scancode::Escape {
            self.shortcuts_listening = None;
            self.shortcuts_status = None;
            play_sfx(&mut audio, SFX_CLICK);
            return None;
        }
        match InputBindings::rebind_slot(&mut self.shortcuts_keys, slot, sc) {
            RebindOutcome::Bound { cleared_slot } => {
                self.shortcuts_key_set = KeySet::UserDefined;
                self.shortcuts_listening = None;
                self.shortcuts_status = cleared_slot.and_then(|c| {
                    BindAction::from_slot(c).map(|act| {
                        let name = self.label_or(sys, act.text_index(), "action");
                        let empty = self.label_or(sys, 233, "Empty!");
                        format!("{name}: {empty}")
                    })
                });
                play_sfx(&mut audio, SFX_CONFIRM);
            }
            RebindOutcome::Reserved => {
                self.shortcuts_listening = None;
                self.shortcuts_status = Some(self.label_or(sys, 234, "Reserved!"));
                play_sfx(&mut audio, SFX_CLICK);
            }
            RebindOutcome::Unsupported => {
                self.shortcuts_listening = None;
                self.shortcuts_status = Some("Key not supported".to_string());
                play_sfx(&mut audio, SFX_CLICK);
            }
        }
        None
    }

    fn handle_profile_modal_key(
        &mut self,
        keycode: Option<Keycode>,
        keymod: Mod,
        mut audio: Option<&mut Audio>,
    ) -> Option<UiAction> {
        let Some(key) = keycode else {
            return None;
        };
        match &self.profile_modal {
            Some(ProfileModal::Delete { .. }) => match key {
                Keycode::Return | Keycode::KpEnter | Keycode::Y => {
                    self.trigger_button(BtnAction::ProfileModalConfirm, audio)
                }
                Keycode::Escape | Keycode::N => {
                    self.trigger_button(BtnAction::ProfileModalCancel, audio)
                }
                _ => None,
            },
            Some(ProfileModal::New { .. } | ProfileModal::Rename { .. }) => match key {
                Keycode::Return | Keycode::KpEnter => {
                    self.trigger_button(BtnAction::ProfileModalConfirm, audio)
                }
                Keycode::Escape => self.trigger_button(BtnAction::ProfileModalCancel, audio),
                Keycode::Backspace => {
                    if let Some(ProfileModal::New { name, .. } | ProfileModal::Rename { name, .. }) =
                        self.profile_modal.as_mut()
                    {
                        name.pop();
                        play_sfx(&mut audio, SFX_HOVER);
                    }
                    None
                }
                other => {
                    if let Some(ch) = keycode_to_profile_char(other, keymod)
                        && let Some(ProfileModal::New { name, .. } | ProfileModal::Rename { name, .. }) =
                            self.profile_modal.as_mut()
                        && name.chars().count() < MAX_PROFILE_NAME_LEN
                    {
                        name.push(ch);
                        play_sfx(&mut audio, SFX_HOVER);
                    }
                    None
                }
            },
            None => None,
        }
    }

    fn handle_key(&mut self, key: Keycode, mut audio: Option<&mut Audio>) -> Option<UiAction> {
        if self.confirm.is_some() {
            return match key {
                Keycode::Return | Keycode::KpEnter | Keycode::Y => {
                    self.trigger_button(BtnAction::ConfirmYes, audio)
                }
                Keycode::Escape | Keycode::N => self.trigger_button(BtnAction::ConfirmNo, audio),
                _ => None,
            };
        }
        match (self.screen, key) {
            (MenuScreen::Pause, Keycode::Escape) => {
                play_sfx(&mut audio, SFX_CONFIRM);
                Some(UiAction::ResumeGame)
            }
            (MenuScreen::Options, Keycode::Escape) => {
                self.settings = self.saved_settings;
                self.screen = self.return_screen;
                play_sfx(&mut audio, SFX_CONFIRM);
                Some(UiAction::UpdateSettings(self.settings))
            }
            (MenuScreen::Cheats, Keycode::Escape) => {
                play_sfx(&mut audio, SFX_CONFIRM);
                self.open(MenuScreen::Options);
                None
            }
            (MenuScreen::MissionSelect, Keycode::Escape) => {
                self.screen = MenuScreen::Main;
                play_sfx(&mut audio, SFX_CONFIRM);
                None
            }
            (MenuScreen::MissionSelect, Keycode::Up) => {
                if self.selected_mission > 0 {
                    self.selected_mission -= 1;
                    self.ensure_mission_visible();
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            (MenuScreen::MissionSelect, Keycode::Down) => {
                if self.selected_mission + 1 < self.missions.len() {
                    self.selected_mission += 1;
                    self.ensure_mission_visible();
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            (MenuScreen::MissionSelect, Keycode::Return) => {
                self.trigger_button(BtnAction::StartSelectedMission, audio)
            }
            (MenuScreen::SaveLoad, Keycode::Escape) => {
                self.screen = self.return_screen;
                play_sfx(&mut audio, SFX_CONFIRM);
                None
            }
            (MenuScreen::SaveLoad, Keycode::Up) => {
                if self.selected_slot > 0 {
                    self.selected_slot -= 1;
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            (MenuScreen::SaveLoad, Keycode::Down) => {
                if self.selected_slot + 1 < self.save_slots.len() {
                    self.selected_slot += 1;
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            (MenuScreen::SaveLoad, Keycode::Return) => {
                self.trigger_button(BtnAction::ConfirmSlotAction, audio)
            }
            (MenuScreen::Profiles, Keycode::Escape) => {
                self.open(MenuScreen::Main);
                play_sfx(&mut audio, SFX_CONFIRM);
                None
            }
            (MenuScreen::Profiles, Keycode::Up) => {
                if self.selected_profile > 0 {
                    self.selected_profile -= 1;
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            (MenuScreen::Profiles, Keycode::Down) => {
                if self.selected_profile + 1 < self.profiles.len() {
                    self.selected_profile += 1;
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            (MenuScreen::Profiles, Keycode::Return | Keycode::KpEnter) => {
                self.trigger_button(BtnAction::SelectHighlightedProfile, audio)
            }
            (MenuScreen::Movies, Keycode::Escape | Keycode::Return | Keycode::KpEnter) => {
                self.open(MenuScreen::Main);
                play_sfx(&mut audio, SFX_CONFIRM);
                None
            }
            (MenuScreen::Credits, Keycode::Escape | Keycode::Space | Keycode::Return | Keycode::KpEnter) => {
                self.open(MenuScreen::Main);
                play_sfx(&mut audio, SFX_CONFIRM);
                None
            }
            (MenuScreen::Credits, Keycode::Up) => {
                self.credits_scroll = (self.credits_scroll - 48.0).max(0.0);
                None
            }
            (MenuScreen::Credits, Keycode::Down) => {
                self.credits_scroll = (self.credits_scroll + 48.0).min(self.credits_max_scroll);
                None
            }
            (MenuScreen::Shortcuts, Keycode::Escape) => {
                self.trigger_button(BtnAction::CancelShortcuts, audio)
            }
            (MenuScreen::Shortcuts, Keycode::Up) => {
                if self.shortcuts_selected > 0 {
                    self.shortcuts_selected -= 1;
                    self.ensure_shortcut_visible();
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            (MenuScreen::Shortcuts, Keycode::Down) => {
                if self.shortcuts_selected + 1 < NUM_ACTIVE_KEYS {
                    self.shortcuts_selected += 1;
                    self.ensure_shortcut_visible();
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            (MenuScreen::Shortcuts, Keycode::Return | Keycode::KpEnter) => {
                self.shortcuts_listening = Some(self.shortcuts_selected);
                self.shortcuts_status = Some("Press a key to bind (Esc to cancel)".to_string());
                play_sfx(&mut audio, SFX_CLICK);
                None
            }
            _ => None,
        }
    }

    fn trigger_button(
        &mut self,
        action: BtnAction,
        mut audio: Option<&mut Audio>,
    ) -> Option<UiAction> {
        match action {
            BtnAction::OpenMissionSelect => {
                play_sfx(&mut audio, SFX_CLICK);
                self.open(MenuScreen::MissionSelect);
                None
            }
            BtnAction::QuickPlay => {
                play_sfx(&mut audio, SFX_CONFIRM);
                Some(UiAction::PlayCampaign)
            }
            BtnAction::NewGame => {
                play_sfx(&mut audio, SFX_CONFIRM);
                Some(UiAction::NewCampaign)
            }
            BtnAction::StartSelectedMission => {
                play_sfx(&mut audio, SFX_CONFIRM);
                self.missions
                    .get(self.selected_mission)
                    .map(|m| UiAction::StartMission(m.stem.clone()))
            }
            BtnAction::LoadGame => {
                play_sfx(&mut audio, SFX_CLICK);
                self.open_save_load(SaveLoadMode::Load);
                None
            }
            BtnAction::SaveGame => {
                play_sfx(&mut audio, SFX_CLICK);
                self.open_save_load(SaveLoadMode::Save);
                None
            }
            BtnAction::OpenOptions => {
                play_sfx(&mut audio, SFX_CLICK);
                self.open(MenuScreen::Options);
                None
            }
            BtnAction::OpenProfiles => {
                play_sfx(&mut audio, SFX_CLICK);
                self.open(MenuScreen::Profiles);
                None
            }
            BtnAction::OpenMovies => {
                play_sfx(&mut audio, SFX_CLICK);
                self.open(MenuScreen::Movies);
                None
            }
            BtnAction::OpenCredits => {
                play_sfx(&mut audio, SFX_CLICK);
                self.open(MenuScreen::Credits);
                None
            }
            BtnAction::OpenShortcuts => {
                play_sfx(&mut audio, SFX_CLICK);
                self.open(MenuScreen::Shortcuts);
                None
            }
            BtnAction::QuitGame => {
                play_sfx(&mut audio, SFX_CONFIRM);
                Some(UiAction::QuitGame)
            }
            BtnAction::ResumeGame => {
                play_sfx(&mut audio, SFX_CONFIRM);
                Some(UiAction::ResumeGame)
            }
            BtnAction::RestartMission => {
                play_sfx(&mut audio, SFX_CONFIRM);
                Some(UiAction::RestartMission)
            }
            BtnAction::ReturnFromPause => {
                play_sfx(&mut audio, SFX_CONFIRM);
                self.open(MenuScreen::Main);
                Some(UiAction::QuitToMainMenu)
            }
            BtnAction::ConfirmOptions => {
                play_sfx(&mut audio, SFX_CONFIRM);
                self.saved_settings = self.settings;
                self.screen = self.return_screen;
                Some(UiAction::UpdateSettings(self.settings))
            }
            BtnAction::CancelOptions => {
                play_sfx(&mut audio, SFX_CLICK);
                self.settings = self.saved_settings;
                self.screen = self.return_screen;
                Some(UiAction::UpdateSettings(self.settings))
            }
            BtnAction::SetDifficulty(d) => {
                play_sfx(&mut audio, SFX_CLICK);
                self.settings.difficulty = d;
                Some(UiAction::UpdateSettings(self.settings))
            }
            BtnAction::OpenCheats => {
                play_sfx(&mut audio, SFX_CONFIRM);
                self.open(MenuScreen::Cheats);
                None
            }
            BtnAction::CycleUiScale => {
                play_sfx(&mut audio, SFX_CLICK);
                self.settings.ui_scale = self.settings.ui_scale.next();
                Some(UiAction::UpdateSettings(self.settings))
            }
            BtnAction::ToggleWideZoom => {
                play_sfx(&mut audio, SFX_CLICK);
                self.settings.wide_zoom = !self.settings.wide_zoom;
                Some(UiAction::UpdateSettings(self.settings))
            }
            BtnAction::CloseCheats => {
                play_sfx(&mut audio, SFX_CONFIRM);
                self.open(MenuScreen::Options);
                None
            }
            BtnAction::RunCheat(c) => {
                play_sfx(&mut audio, SFX_CLICK);
                let code = crate::ui::console::CHEAT_INFO.iter().find(|i| i.cheat == c).map_or("", |i| i.code);
                Some(UiAction::RunCheat(code.to_string()))
            }
            BtnAction::SetKeySet(k) => {
                play_sfx(&mut audio, SFX_CLICK);
                self.settings.key_set = k;
                Some(UiAction::UpdateSettings(self.settings))
            }
            BtnAction::BackToMain => {
                play_sfx(&mut audio, SFX_CONFIRM);
                self.open(MenuScreen::Main);
                None
            }
            BtnAction::ScrollMissionsUp => {
                play_sfx(&mut audio, SFX_HOVER);
                self.scroll_missions(-3);
                None
            }
            BtnAction::ScrollMissionsDown => {
                play_sfx(&mut audio, SFX_HOVER);
                self.scroll_missions(3);
                None
            }
            BtnAction::ConfirmSlotAction => {
                let entry = self.save_slots.get(self.selected_slot)?;
                match self.save_load_mode {
                    SaveLoadMode::Load => {
                        entry.header.as_ref()?;
                        play_sfx(&mut audio, SFX_CONFIRM);
                        Some(UiAction::LoadSlot(entry.slot))
                    }
                    SaveLoadMode::Save => {
                        if entry.occupied() {
                            play_sfx(&mut audio, SFX_CLICK);
                            self.confirm = Some(ConfirmKind::Overwrite(self.selected_slot));
                            None
                        } else {
                            play_sfx(&mut audio, SFX_CONFIRM);
                            let slot = entry.slot;
                            self.screen = self.return_screen;
                            Some(UiAction::SaveSlot(slot))
                        }
                    }
                }
            }
            BtnAction::DeleteSelectedSlot => {
                if let Some(entry) = self.save_slots.get(self.selected_slot)
                    && entry.occupied()
                {
                    play_sfx(&mut audio, SFX_CLICK);
                    self.confirm = Some(ConfirmKind::Delete(self.selected_slot));
                }
                None
            }
            BtnAction::BackFromSaveLoad => {
                play_sfx(&mut audio, SFX_CONFIRM);
                self.screen = self.return_screen;
                None
            }
            BtnAction::ConfirmYes => {
                let kind = self.confirm.take()?;
                match kind {
                    ConfirmKind::Delete(idx) => {
                        if let Some(entry) = self.save_slots.get(idx)
                            && entry.occupied()
                        {
                            let _ = delete_slot(entry.slot);
                            self.refresh_save_slots();
                        }
                        play_sfx(&mut audio, SFX_CONFIRM);
                        None
                    }
                    ConfirmKind::Overwrite(idx) => {
                        let slot = self.save_slots.get(idx)?.slot;
                        play_sfx(&mut audio, SFX_CONFIRM);
                        self.screen = self.return_screen;
                        Some(UiAction::SaveSlot(slot))
                    }
                }
            }
            BtnAction::ConfirmNo => {
                self.confirm = None;
                play_sfx(&mut audio, SFX_CLICK);
                None
            }
            BtnAction::SelectHighlightedProfile => {
                let id = self.profiles.get(self.selected_profile)?.id;
                play_sfx(&mut audio, SFX_CONFIRM);
                self.active_profile_id = id;
                self.open(MenuScreen::Main);
                Some(UiAction::SelectProfile(id))
            }
            BtnAction::OpenNewProfile => {
                if self.profiles.len() < MAX_PROFILES {
                    play_sfx(&mut audio, SFX_CLICK);
                    self.profile_modal = Some(ProfileModal::New {
                        name: String::new(),
                        difficulty: Difficulty::Medium,
                    });
                }
                None
            }
            BtnAction::OpenRenameProfile => {
                if let Some(p) = self.profiles.get(self.selected_profile) {
                    play_sfx(&mut audio, SFX_CLICK);
                    self.profile_modal = Some(ProfileModal::Rename {
                        id: p.id,
                        name: p.name.clone(),
                    });
                }
                None
            }
            BtnAction::OpenDeleteProfile => {
                if self.profiles.len() > 1
                    && let Some(p) = self.profiles.get(self.selected_profile)
                {
                    play_sfx(&mut audio, SFX_CLICK);
                    self.profile_modal = Some(ProfileModal::Delete { id: p.id });
                }
                None
            }
            BtnAction::ProfileModalDifficulty(d) => {
                if let Some(ProfileModal::New { difficulty, .. }) = self.profile_modal.as_mut() {
                    *difficulty = d;
                    play_sfx(&mut audio, SFX_CLICK);
                }
                None
            }
            BtnAction::ProfileModalConfirm => {
                let modal = self.profile_modal.take()?;
                play_sfx(&mut audio, SFX_CONFIRM);
                match modal {
                    ProfileModal::New { name, difficulty } => {
                        let clean = sanitize_profile_name(&name);
                        Some(UiAction::CreateProfile { name: clean, difficulty })
                    }
                    ProfileModal::Rename { id, name } => {
                        let clean = sanitize_profile_name(&name);
                        Some(UiAction::RenameProfile { id, name: clean })
                    }
                    ProfileModal::Delete { id } => Some(UiAction::DeleteProfile(id)),
                }
            }
            BtnAction::ProfileModalCancel => {
                self.profile_modal = None;
                play_sfx(&mut audio, SFX_CLICK);
                None
            }
            BtnAction::PlayIntroMovie => {
                play_sfx(&mut audio, SFX_CONFIRM);
                Some(UiAction::PlayMovie("Intro".to_string()))
            }
            BtnAction::PlayOutroMovie => {
                if self.outro_unlocked {
                    play_sfx(&mut audio, SFX_CONFIRM);
                    Some(UiAction::PlayMovie("Outro".to_string()))
                } else {
                    None
                }
            }
            BtnAction::ShortcutPreset(ks) => {
                play_sfx(&mut audio, SFX_CLICK);
                self.shortcuts_listening = None;
                self.shortcuts_status = None;
                if self.shortcuts_key_set == KeySet::UserDefined {
                    // Save in-progress user edits before switching presets (`0x54054d`, `0x54059d`),
                    // into the draft so Cancel still discards them.
                    self.shortcuts_custom_draft = self.shortcuts_keys;
                }
                self.shortcuts_key_set = ks;
                self.shortcuts_keys = match ks {
                    KeySet::UserDefined if self.shortcuts_custom_draft.iter().any(|&k| k != 0) => {
                        self.shortcuts_custom_draft
                    }
                    other => InputBindings::preset_diks(other),
                };
                None
            }
            BtnAction::ScrollShortcutsUp => {
                play_sfx(&mut audio, SFX_HOVER);
                self.scroll_shortcuts(-3);
                None
            }
            BtnAction::ScrollShortcutsDown => {
                play_sfx(&mut audio, SFX_HOVER);
                self.scroll_shortcuts(3);
                None
            }
            BtnAction::ClearSelectedShortcut => {
                if self.shortcuts_selected < NUM_ACTIVE_KEYS {
                    self.shortcuts_listening = None;
                    self.shortcuts_keys[self.shortcuts_selected] = 0;
                    self.shortcuts_key_set = KeySet::UserDefined;
                    self.shortcuts_status = None;
                    play_sfx(&mut audio, SFX_CLICK);
                }
                None
            }
            BtnAction::ConfirmShortcuts => {
                play_sfx(&mut audio, SFX_CONFIRM);
                self.shortcuts_listening = None;
                self.settings.key_set = self.shortcuts_key_set;
                if self.shortcuts_key_set == KeySet::UserDefined {
                    self.shortcuts_custom_draft = self.shortcuts_keys;
                }
                self.settings.custom_keys = self.shortcuts_custom_draft;
                self.screen = MenuScreen::Options;
                Some(UiAction::UpdateSettings(self.settings))
            }
            BtnAction::CancelShortcuts => {
                play_sfx(&mut audio, SFX_CLICK);
                self.shortcuts_listening = None;
                self.screen = MenuScreen::Options;
                None
            }
        }
    }

    fn scroll_missions(&mut self, delta: isize) {
        let max_rows = 10usize;
        let max_scroll = self.missions.len().saturating_sub(max_rows);
        self.mission_scroll = (self.mission_scroll as isize + delta)
            .clamp(0, max_scroll as isize) as usize;
    }

    fn ensure_mission_visible(&mut self) {
        let max_rows = 10usize;
        if self.selected_mission < self.mission_scroll {
            self.mission_scroll = self.selected_mission;
        } else if self.selected_mission >= self.mission_scroll + max_rows {
            self.mission_scroll = self.selected_mission + 1 - max_rows;
        }
    }

    fn shortcut_rows_visible(&self) -> usize {
        (((self.last_view.1 - 64).min(620) - 256) / 39).clamp(1, 10) as usize
    }

    fn scroll_shortcuts(&mut self, delta: isize) {
        let max_rows = self.shortcut_rows_visible();
        let max_scroll = NUM_ACTIVE_KEYS.saturating_sub(max_rows);
        self.shortcuts_scroll = (self.shortcuts_scroll as isize + delta)
            .clamp(0, max_scroll as isize) as usize;
    }

    fn ensure_shortcut_visible(&mut self) {
        let max_rows = self.shortcut_rows_visible();
        if self.shortcuts_selected < self.shortcuts_scroll {
            self.shortcuts_scroll = self.shortcuts_selected;
        } else if self.shortcuts_selected >= self.shortcuts_scroll + max_rows {
            self.shortcuts_scroll = self.shortcuts_selected + 1 - max_rows;
        }
    }

    fn set_slider_from_x(&mut self, id: SliderId, rect: RectI, mx: f32) {
        let pad = 16.0;
        let span = (rect.w as f32 - pad * 2.0).max(1.0);
        let v = ((mx - (rect.x as f32 + pad)) / span).clamp(0.0, 1.0);
        match id {
            SliderId::Fx => self.settings.fx_volume = v,
            SliderId::Music => self.settings.music_volume = v,
            SliderId::Dialogue => self.settings.dialogue_volume = v,
            SliderId::CommentsVolume => self.settings.comments_volume = v,
            SliderId::CommentsFrequency => {
                self.settings.comments_frequency =
                    ((v * MAX_COMMENTS_FREQUENCY as f32).round() as u8).min(MAX_COMMENTS_FREQUENCY);
            }
        }
    }

    fn hit_test(&self, sys: &TextSystem, x: f32, y: f32) -> Option<HoverTarget> {
        let layout = self.layout(sys);
        for (i, b) in layout.buttons.iter().enumerate() {
            if b.rect.contains(x, y) {
                return Some(HoverTarget::Button(i));
            }
        }
        for s in &layout.sliders {
            if s.rect.contains(x, y) {
                return Some(HoverTarget::Slider(s.id));
            }
        }
        for t in &layout.toggles {
            if t.rect.contains(x, y) {
                return Some(HoverTarget::Toggle(t.id));
            }
        }
        for &(idx, r) in &layout.mission_rows {
            if r.contains(x, y) {
                return Some(HoverTarget::MissionRow(idx));
            }
        }
        for &(idx, r) in &layout.slot_rows {
            if r.contains(x, y) {
                return Some(HoverTarget::SaveSlotRow(idx));
            }
        }
        for &(idx, r) in &layout.profile_rows {
            if r.contains(x, y) {
                return Some(HoverTarget::ProfileRow(idx));
            }
        }
        for &(idx, r) in &layout.shortcut_rows {
            if r.contains(x, y) {
                return Some(HoverTarget::ShortcutRow(idx));
            }
        }
        None
    }

    fn label_or<'a>(&self, sys: &'a TextSystem, idx: usize, fallback: &'a str) -> String {
        let s = menu_text(sys, idx);
        if s.trim().is_empty() {
            fallback.to_string()
        } else {
            s.trim().to_string()
        }
    }

    fn layout(&self, sys: &TextSystem) -> ScreenLayout {
        let (vw, vh) = self.last_view;
        let mut buttons = Vec::new();
        let mut sliders = Vec::new();
        let mut toggles = Vec::new();
        let mut mission_rows = Vec::new();
        let mut slot_rows = Vec::new();
        let mut profile_rows = Vec::new();
        let mut shortcut_rows = Vec::new();

        match self.screen {
            MenuScreen::Main => {
                let bw = 216;
                let bh = 36;
                let gap_x = 16;
                let gap_y = 8;
                let total_w = bw * 2 + gap_x;
                let lx = (vw - total_w) / 2;
                let rx = lx + bw + gap_x;
                let start_y = (vh as f32 * 0.54).round() as i32;
                let can_play = !self.missions.is_empty();
                let can_load = self.has_any_save();
                let left_defs: Vec<(String, BtnAction, bool)> = if self.has_campaign_progress {
                    vec![
                        (self.label_or(sys, 9, "Continue"), BtnAction::QuickPlay, can_play),
                        ("New game".to_string(), BtnAction::NewGame, can_play),
                        (self.label_or(sys, 297, "Select mission"), BtnAction::OpenMissionSelect, can_play),
                        (self.label_or(sys, 10, "Load"), BtnAction::LoadGame, can_load),
                        (self.label_or(sys, 4, "Exit to windows"), BtnAction::QuitGame, true),
                    ]
                } else {
                    vec![
                        (self.label_or(sys, 0, "Play!"), BtnAction::QuickPlay, can_play),
                        (self.label_or(sys, 297, "Select mission"), BtnAction::OpenMissionSelect, can_play),
                        (self.label_or(sys, 10, "Load"), BtnAction::LoadGame, can_load),
                        (self.label_or(sys, 4, "Exit to windows"), BtnAction::QuitGame, true),
                    ]
                };
                let right_defs: Vec<(String, BtnAction, bool)> = vec![
                    (self.label_or(sys, 1, "Select player"), BtnAction::OpenProfiles, true),
                    (self.label_or(sys, 12, "Options"), BtnAction::OpenOptions, true),
                    (self.label_or(sys, 2, "Show movies"), BtnAction::OpenMovies, true),
                    (self.label_or(sys, 3, "Credits"), BtnAction::OpenCredits, true),
                ];
                for (i, (label, action, enabled)) in left_defs.into_iter().enumerate() {
                    buttons.push(BtnSpec {
                        rect: RectI::new(lx, start_y + i as i32 * (bh + gap_y), bw, bh),
                        label,
                        action,
                        enabled,
                        selected: false,
                    });
                }
                for (i, (label, action, enabled)) in right_defs.into_iter().enumerate() {
                    buttons.push(BtnSpec {
                        rect: RectI::new(rx, start_y + i as i32 * (bh + gap_y), bw, bh),
                        label,
                        action,
                        enabled,
                        selected: false,
                    });
                }
            }
            MenuScreen::Pause => {
                let sw = 496;
                let sh = 463;
                let sx = (vw - sw) / 2;
                let sy = (vh - sh) / 2;
                let bw = 220;
                let bh = 39;
                let bx = sx + (sw - bw) / 2;
                let start_y = sy + 96;
                let gap = 12;
                let defs = [
                    (self.label_or(sys, 9, "Continue"), BtnAction::ResumeGame, true),
                    (self.label_or(sys, 10, "Load"), BtnAction::LoadGame, self.has_any_save()),
                    (self.label_or(sys, 11, "Save"), BtnAction::SaveGame, true),
                    (self.label_or(sys, 12, "Options"), BtnAction::OpenOptions, true),
                    (self.label_or(sys, 13, "Restart"), BtnAction::RestartMission, true),
                    (self.label_or(sys, 14, "Quit"), BtnAction::ReturnFromPause, true),
                ];
                for (i, (label, action, enabled)) in defs.into_iter().enumerate() {
                    buttons.push(BtnSpec {
                        rect: RectI::new(bx, start_y + i as i32 * (bh + gap), bw, bh),
                        label,
                        action,
                        enabled,
                        selected: false,
                    });
                }
            }
            MenuScreen::Options => {
                let (pw, ph) = (OPT_W, OPT_H);
                let px = (vw - pw) / 2;
                let py = ((vh - ph) / 2).max(0);
                let sx = px + 244;
                let sw = 210;

                let slider_defs = [
                    (SliderId::Fx, 56, "FX volume", self.settings.fx_volume),
                    (SliderId::Music, 58, "Music volume", self.settings.music_volume),
                    (SliderId::Dialogue, 57, "Dialogue volume", self.settings.dialogue_volume),
                    (SliderId::CommentsVolume, 59, "Comments volume", self.settings.comments_volume),
                    (
                        SliderId::CommentsFrequency,
                        60,
                        "Comments frequency",
                        (self.settings.comments_frequency.min(MAX_COMMENTS_FREQUENCY) as f32) / MAX_COMMENTS_FREQUENCY as f32,
                    ),
                ];
                for (i, (id, idx, fb, value)) in slider_defs.into_iter().enumerate() {
                    sliders.push(SliderSpec {
                        id,
                        label: self.label_or(sys, idx, fb),
                        rect: RectI::new(sx, py + OPT_SLIDER_Y + i as i32 * OPT_SLIDER_STEP, sw, 26),
                        value,
                    });
                }

                // Graphics toggles: two columns of four rows (the original scroll is 592 px tall,
                // which a single column of seven no longer fits next to the 800x600 minimum) [eng].
                let toggle_defs = [
                    (ToggleId::TransparentShadows, self.label_or(sys, 48, "Transparent shadows"), self.settings.transparent_shadows),
                    (ToggleId::AlphaFov, self.label_or(sys, 47, "Alpha field of vision"), self.settings.alpha_fov),
                    (ToggleId::DisplayOutlines, self.label_or(sys, 168, "Display outlines"), self.settings.display_outlines),
                    (ToggleId::HdBackgrounds, "HD backgrounds".to_string(), self.settings.hd_backgrounds),
                    (ToggleId::BackgroundAnimations, self.label_or(sys, 50, "Background animations"), self.settings.background_animations),
                    (ToggleId::EffectAnimations, self.label_or(sys, 49, "Effect animations"), self.settings.effect_animations),
                    (ToggleId::AutoContinueMelee, "Auto-continue melee".to_string(), self.settings.auto_continue_melee),
                ];
                for (i, (id, label, checked)) in toggle_defs.into_iter().enumerate() {
                    let (col, row) = (i as i32 / OPT_TOGGLE_ROWS, i as i32 % OPT_TOGGLE_ROWS);
                    let col_x = px + OPT_TOGGLE_X0 + col * OPT_TOGGLE_COL_W;
                    toggles.push(ToggleSpec {
                        id,
                        label,
                        rect: RectI::new(col_x + OPT_TOGGLE_COL_W - 41, py + OPT_TOGGLE_Y + row * OPT_TOGGLE_STEP + 5, 18, 18),
                        checked,
                    });
                }

                let diff_y = py + OPT_DIFF_Y;
                let dbw = 100;
                let dx0 = px + 148;
                for (i, (idx, fb, d)) in [
                    (34, "Easy", Difficulty::Easy),
                    (35, "Medium", Difficulty::Medium),
                    (36, "Hard", Difficulty::Hard),
                ]
                .into_iter()
                .enumerate()
                {
                    buttons.push(BtnSpec {
                        rect: RectI::new(dx0 + i as i32 * (dbw + 10), diff_y, dbw, 34),
                        label: self.label_or(sys, idx, fb),
                        action: BtnAction::SetDifficulty(d),
                        enabled: true,
                        selected: self.settings.difficulty == d,
                    });
                }

                // UI size and zoom range [eng], then Cheats [eng]: the codes of the F11 console
                // as buttons, while a mission runs. Use the last free graphics cell.
                buttons.push(BtnSpec {
                    rect: RectI::new(dx0, py + OPT_SCALE_Y, 120, 34),
                    label: self.settings.ui_scale.label().to_string(),
                    action: BtnAction::CycleUiScale,
                    enabled: true,
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(px + 348, py + OPT_SCALE_Y, 120, 34),
                    label: if self.settings.wide_zoom { "Far" } else { "Classic" }.to_string(),
                    action: BtnAction::ToggleWideZoom,
                    enabled: true,
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(px + 276, py + OPT_TOGGLE_Y + 3 * OPT_TOGGLE_STEP, 180, 26),
                    label: "Cheats...".to_string(),
                    action: BtnAction::OpenCheats,
                    enabled: self.return_screen == MenuScreen::Pause,
                    selected: false,
                });

                let ks_y = py + OPT_KEYS_Y;
                let kbw = dbw;
                let gap = 10;
                let kx0 = dx0;
                for (i, (idx, fb, ks)) in [
                    (0, "Modern", KeySet::Wasd),
                    (0, "Original", KeySet::Default1),
                    (0, "Numpad", KeySet::Default2),
                ]
                .into_iter()
                .enumerate()
                {
                    buttons.push(BtnSpec {
                        rect: RectI::new(kx0 + i as i32 * (kbw + gap), ks_y, kbw, 34),
                        label: if idx == 0 { fb.to_string() } else { self.label_or(sys, idx, fb) },
                        action: BtnAction::SetKeySet(ks),
                        enabled: true,
                        selected: self.settings.key_set == ks,
                    });
                }

                let act_y = py + OPT_ACTIONS_Y;
                let abw = 132;
                let agap = 10;
                let ax0 = px + (pw - (abw * 3 + agap * 2)) / 2;
                buttons.push(BtnSpec {
                    rect: RectI::new(ax0, act_y, abw, 39),
                    label: self.label_or(sys, 15, "OK"),
                    action: BtnAction::ConfirmOptions,
                    enabled: true,
                    selected: false,
                });
                let custom_lbl = self.label_or(sys, 20, "Shortcuts");
                buttons.push(BtnSpec {
                    rect: RectI::new(ax0 + abw + agap, act_y, abw, 39),
                    label: custom_lbl,
                    action: BtnAction::OpenShortcuts,
                    enabled: true,
                    selected: self.settings.key_set == KeySet::UserDefined,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(ax0 + (abw + agap) * 2, act_y, abw, 39),
                    label: self.label_or(sys, 16, "Cancel"),
                    action: BtnAction::CancelOptions,
                    enabled: true,
                    selected: false,
                });
            }
            MenuScreen::MissionSelect => {
                let panel_w = (vw - 64).min(960);
                let panel_h = (vh - 64).min(640);
                let px = (vw - panel_w) / 2;
                let py = (vh - panel_h) / 2;

                let left_w = (panel_w * 46) / 100;
                let list_rect = RectI::new(px + 24, py + 76, left_w - 42, panel_h - 144);
                let row_h = 38;
                let gap = 6;
                let max_rows = ((list_rect.h / (row_h + gap)).max(1) as usize).min(11);
                let end = (self.mission_scroll + max_rows).min(self.missions.len());
                for (slot, idx) in (self.mission_scroll..end).enumerate() {
                    mission_rows.push((
                        idx,
                        RectI::new(
                            list_rect.x,
                            list_rect.y + slot as i32 * (row_h + gap),
                            list_rect.w,
                            row_h,
                        ),
                    ));
                }

                // Scroll arrows beside mission list
                let arrow_x = list_rect.x + list_rect.w + 8;
                buttons.push(BtnSpec {
                    rect: RectI::new(arrow_x, list_rect.y, 26, 26),
                    label: String::new(),
                    action: BtnAction::ScrollMissionsUp,
                    enabled: self.mission_scroll > 0,
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(arrow_x, list_rect.y + list_rect.h - 26, 26, 26),
                    label: String::new(),
                    action: BtnAction::ScrollMissionsDown,
                    enabled: self.mission_scroll + max_rows < self.missions.len(),
                    selected: false,
                });

                let right_x = px + left_w + 26;
                let right_w = panel_w - left_w - 50;
                let btn_y = py + panel_h - 56;
                buttons.push(BtnSpec {
                    rect: RectI::new(right_x, btn_y, (right_w - 14).min(238), 39),
                    label: self.label_or(sys, 323, "Play this mission"),
                    action: BtnAction::StartSelectedMission,
                    enabled: !self.missions.is_empty(),
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(px + panel_w - 190, btn_y, 166, 39),
                    label: self.label_or(sys, 17, "Back"),
                    action: BtnAction::BackToMain,
                    enabled: true,
                    selected: false,
                });
            }
            MenuScreen::SaveLoad => {
                if self.confirm.is_some() {
                    let mw = 460;
                    let mh = 180;
                    let mx = (vw - mw) / 2;
                    let my = (vh - mh) / 2;
                    let bw = 152;
                    let bh = 38;
                    let gap = 24;
                    let bx = mx + (mw - (bw * 2 + gap)) / 2;
                    let by = my + mh - bh - 20;
                    buttons.push(BtnSpec {
                        rect: RectI::new(bx, by, bw, bh),
                        label: self.label_or(sys, 330, "Yes"),
                        action: BtnAction::ConfirmYes,
                        enabled: true,
                        selected: false,
                    });
                    buttons.push(BtnSpec {
                        rect: RectI::new(bx + bw + gap, by, bw, bh),
                        label: self.label_or(sys, 331, "No"),
                        action: BtnAction::ConfirmNo,
                        enabled: true,
                        selected: false,
                    });
                } else {
                    let panel_w = (vw - 64).min(760);
                    let panel_h = (vh - 64).min(560);
                    let px = (vw - panel_w) / 2;
                    let py = (vh - panel_h) / 2;

                    let list_x = px + 28;
                    let list_w = panel_w - 56;
                    let list_y = py + 76;
                    let row_h = 38;
                    let gap = 6;
                    for (idx, _) in self.save_slots.iter().enumerate() {
                        if list_y + idx as i32 * (row_h + gap) + row_h > py + panel_h - 68 {
                            break;
                        }
                        slot_rows.push((idx, RectI::new(list_x, list_y + idx as i32 * (row_h + gap), list_w, row_h)));
                    }

                    let selected = self.save_slots.get(self.selected_slot);
                    let occupied = selected.is_some_and(SaveSlotInfo::occupied);
                    let valid_sel = self.selected_slot < self.save_slots.len();
                    let btn_y = py + panel_h - 56;
                    let (confirm_label, confirm_ok) = match self.save_load_mode {
                        SaveLoadMode::Load => (self.label_or(sys, 10, "Load"), selected.is_some_and(|s| s.header.is_some())),
                        SaveLoadMode::Save => (self.label_or(sys, 11, "Save"), valid_sel),
                    };
                    buttons.push(BtnSpec {
                        rect: RectI::new(px + 28, btn_y, 176, 39),
                        label: confirm_label,
                        action: BtnAction::ConfirmSlotAction,
                        enabled: confirm_ok,
                        selected: false,
                    });
                    buttons.push(BtnSpec {
                        rect: RectI::new(px + 216, btn_y, 160, 39),
                        label: self.label_or(sys, 8, "Delete"),
                        action: BtnAction::DeleteSelectedSlot,
                        enabled: occupied,
                        selected: false,
                    });
                    buttons.push(BtnSpec {
                        rect: RectI::new(px + panel_w - 194, btn_y, 166, 39),
                        label: self.label_or(sys, 17, "Back"),
                        action: BtnAction::BackFromSaveLoad,
                        enabled: true,
                        selected: false,
                    });
                }
            }
            MenuScreen::Profiles => {
                if let Some(modal) = &self.profile_modal {
                    match modal {
                        ProfileModal::Delete { .. } => {
                            let mw = 460;
                            let mh = 180;
                            let mx = (vw - mw) / 2;
                            let my = (vh - mh) / 2;
                            let bw = 152;
                            let bh = 38;
                            let gap = 24;
                            let bx = mx + (mw - (bw * 2 + gap)) / 2;
                            let by = my + mh - bh - 20;
                            buttons.push(BtnSpec {
                                rect: RectI::new(bx, by, bw, bh),
                                label: self.label_or(sys, 330, "Yes"),
                                action: BtnAction::ProfileModalConfirm,
                                enabled: true,
                                selected: false,
                            });
                            buttons.push(BtnSpec {
                                rect: RectI::new(bx + bw + gap, by, bw, bh),
                                label: self.label_or(sys, 331, "No"),
                                action: BtnAction::ProfileModalCancel,
                                enabled: true,
                                selected: false,
                            });
                        }
                        ProfileModal::New { difficulty, .. } => {
                            let mw = 480;
                            let mh = 280;
                            let mx = (vw - mw) / 2;
                            let my = (vh - mh) / 2;
                            let dbw = 126;
                            let dgap = 12;
                            let dx0 = mx + (mw - (dbw * 3 + dgap * 2)) / 2;
                            let dy = my + 166;
                            for (i, (idx, fb, d)) in [
                                (34, "Easy", Difficulty::Easy),
                                (35, "Medium", Difficulty::Medium),
                                (36, "Hard", Difficulty::Hard),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                buttons.push(BtnSpec {
                                    rect: RectI::new(dx0 + i as i32 * (dbw + dgap), dy, dbw, 34),
                                    label: self.label_or(sys, idx, fb),
                                    action: BtnAction::ProfileModalDifficulty(d),
                                    enabled: true,
                                    selected: *difficulty == d,
                                });
                            }
                            let bw = 152;
                            let bh = 38;
                            let gap = 24;
                            let bx = mx + (mw - (bw * 2 + gap)) / 2;
                            let by = my + mh - bh - 18;
                            buttons.push(BtnSpec {
                                rect: RectI::new(bx, by, bw, bh),
                                label: self.label_or(sys, 15, "OK"),
                                action: BtnAction::ProfileModalConfirm,
                                enabled: true,
                                selected: false,
                            });
                            buttons.push(BtnSpec {
                                rect: RectI::new(bx + bw + gap, by, bw, bh),
                                label: self.label_or(sys, 16, "Cancel"),
                                action: BtnAction::ProfileModalCancel,
                                enabled: true,
                                selected: false,
                            });
                        }
                        ProfileModal::Rename { .. } => {
                            let mw = 460;
                            let mh = 210;
                            let mx = (vw - mw) / 2;
                            let my = (vh - mh) / 2;
                            let bw = 152;
                            let bh = 38;
                            let gap = 24;
                            let bx = mx + (mw - (bw * 2 + gap)) / 2;
                            let by = my + mh - bh - 18;
                            buttons.push(BtnSpec {
                                rect: RectI::new(bx, by, bw, bh),
                                label: self.label_or(sys, 15, "OK"),
                                action: BtnAction::ProfileModalConfirm,
                                enabled: true,
                                selected: false,
                            });
                            buttons.push(BtnSpec {
                                rect: RectI::new(bx + bw + gap, by, bw, bh),
                                label: self.label_or(sys, 16, "Cancel"),
                                action: BtnAction::ProfileModalCancel,
                                enabled: true,
                                selected: false,
                            });
                        }
                    }
                } else {
                    let panel_w = (vw - 64).min(820);
                    let panel_h = (vh - 64).min(560);
                    let px = (vw - panel_w) / 2;
                    let py = (vh - panel_h) / 2;

                    let left_w = (panel_w * 52) / 100;
                    let list_x = px + 24;
                    let list_w = left_w - 32;
                    let list_y = py + 76;
                    let row_h = 36;
                    let gap = 5;
                    for (idx, _) in self.profiles.iter().take(MAX_PROFILES).enumerate() {
                        if list_y + idx as i32 * (row_h + gap) + row_h > py + panel_h - 68 {
                            break;
                        }
                        profile_rows.push((
                            idx,
                            RectI::new(list_x, list_y + idx as i32 * (row_h + gap), list_w, row_h),
                        ));
                    }

                    let has_sel = self.selected_profile < self.profiles.len();
                    let btn_y = py + panel_h - 56;
                    let bw = 136;
                    let bgap = 12;
                    let bx0 = px + (panel_w - (bw * 5 + bgap * 4)) / 2;
                    let defs = [
                        (self.label_or(sys, 5, "Select"), BtnAction::SelectHighlightedProfile, has_sel),
                        (self.label_or(sys, 6, "New"), BtnAction::OpenNewProfile, self.profiles.len() < MAX_PROFILES),
                        (self.label_or(sys, 7, "Rename"), BtnAction::OpenRenameProfile, has_sel),
                        (self.label_or(sys, 8, "Delete"), BtnAction::OpenDeleteProfile, has_sel && self.profiles.len() > 1),
                        (self.label_or(sys, 17, "Back"), BtnAction::BackToMain, true),
                    ];
                    for (i, (label, action, enabled)) in defs.into_iter().enumerate() {
                        buttons.push(BtnSpec {
                            rect: RectI::new(bx0 + i as i32 * (bw + bgap), btn_y, bw, 39),
                            label,
                            action,
                            enabled,
                            selected: false,
                        });
                    }
                }
            }
            MenuScreen::Movies => {
                let panel_w = (vw - 64).min(680);
                let panel_h = (vh - 64).min(380);
                let px = (vw - panel_w) / 2;
                let py = (vh - panel_h) / 2;
                let mw = 264;
                let mh = 134;
                let mgap = 36;
                let mx0 = px + (panel_w - (mw * 2 + mgap)) / 2;
                let my = py + 104;
                buttons.push(BtnSpec {
                    rect: RectI::new(mx0, my, mw, mh),
                    label: "Intro".to_string(),
                    action: BtnAction::PlayIntroMovie,
                    enabled: true,
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(mx0 + mw + mgap, my, mw, mh),
                    label: "Outro".to_string(),
                    action: BtnAction::PlayOutroMovie,
                    enabled: self.outro_unlocked,
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(px + (panel_w - 180) / 2, py + panel_h - 58, 180, 39),
                    label: self.label_or(sys, 15, "OK"),
                    action: BtnAction::BackToMain,
                    enabled: true,
                    selected: false,
                });
            }
            MenuScreen::Cheats => {
                let (pw, ph) = (OPT_W, OPT_H);
                let px = (vw - pw) / 2;
                let py = ((vh - ph) / 2).max(0);
                for (i, info) in crate::ui::console::CHEAT_INFO.iter().enumerate() {
                    let on = self.cheat_toggles.iter().find(|t| t.0 == info.cheat).map(|t| t.1).or(info.toggle.then_some(false));
                    let label = match on {
                        Some(true) => format!("{}: ON", info.code),
                        Some(false) => format!("{}: OFF", info.code),
                        None => info.code.to_string(),
                    };
                    buttons.push(BtnSpec {
                        rect: RectI::new(px + 52, py + CHEAT_ROW_Y + i as i32 * CHEAT_ROW_STEP, CHEAT_BTN_W, 34),
                        label,
                        action: BtnAction::RunCheat(info.cheat),
                        enabled: true,
                        selected: on == Some(true),
                    });
                }
                buttons.push(BtnSpec {
                    rect: RectI::new(px + (pw - 132) / 2, py + OPT_ACTIONS_Y, 132, 39),
                    label: self.label_or(sys, 15, "OK"),
                    action: BtnAction::CloseCheats,
                    enabled: true,
                    selected: false,
                });
            }
            MenuScreen::Credits => {
                // Full-screen scrolling credits (`FUN_0052f540`): click anywhere or press Esc/Space/Enter to exit.
            }
            MenuScreen::Shortcuts => {
                let panel_w = (vw - 64).min(780);
                let panel_h = (vh - 64).min(620);
                let px = (vw - panel_w) / 2;
                let py = (vh - panel_h) / 2;

                // Top preset bar: Modern, Default 1, Default 2, User defined
                let pbw = 166;
                let pgap = 10;
                let px0 = px + (panel_w - (pbw * 4 + pgap * 3)) / 2;
                let preset_y = py + 72;
                for (i, (label, ks)) in [
                    ("Modern".to_string(), KeySet::Wasd),
                    (self.label_or(sys, 21, "Default 1"), KeySet::Default1),
                    (self.label_or(sys, 22, "Default 2"), KeySet::Default2),
                    (self.label_or(sys, 23, "User defined"), KeySet::UserDefined),
                ]
                .into_iter()
                .enumerate()
                {
                    buttons.push(BtnSpec {
                        rect: RectI::new(px0 + i as i32 * (pbw + pgap), preset_y, pbw, 34),
                        label,
                        action: BtnAction::ShortcutPreset(ks),
                        enabled: true,
                        selected: self.shortcuts_key_set == ks,
                    });
                }

                // Scrollable 28-action binding rows (`TEXT 0xF443B[151..=178]`)
                let list_x = px + 28;
                let list_w = panel_w - 92;
                let list_y = py + 118;
                let list_h = panel_h - 256;
                let row_h = 34;
                let gap = 5;
                let max_rows = self.shortcut_rows_visible();
                let end = (self.shortcuts_scroll + max_rows).min(NUM_ACTIVE_KEYS);
                for (slot_i, idx) in (self.shortcuts_scroll..end).enumerate() {
                    shortcut_rows.push((
                        idx,
                        RectI::new(list_x, list_y + slot_i as i32 * (row_h + gap), list_w, row_h),
                    ));
                }

                let arrow_x = list_x + list_w + 10;
                buttons.push(BtnSpec {
                    rect: RectI::new(arrow_x, list_y, 26, 26),
                    label: String::new(),
                    action: BtnAction::ScrollShortcutsUp,
                    enabled: self.shortcuts_scroll > 0,
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(arrow_x, list_y + list_h - 26, 26, 26),
                    label: String::new(),
                    action: BtnAction::ScrollShortcutsDown,
                    enabled: self.shortcuts_scroll + max_rows < NUM_ACTIVE_KEYS,
                    selected: false,
                });

                let btn_y = py + panel_h - 56;
                let bw = 166;
                let bgap = 16;
                let bx0 = px + (panel_w - (bw * 3 + bgap * 2)) / 2;
                buttons.push(BtnSpec {
                    rect: RectI::new(bx0, btn_y, bw, 39),
                    label: self.label_or(sys, 15, "OK"),
                    action: BtnAction::ConfirmShortcuts,
                    enabled: true,
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(bx0 + bw + bgap, btn_y, bw, 39),
                    label: "Unbind".to_string(),
                    action: BtnAction::ClearSelectedShortcut,
                    enabled: self.shortcuts_selected < NUM_ACTIVE_KEYS,
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(bx0 + (bw + bgap) * 2, btn_y, bw, 39),
                    label: self.label_or(sys, 16, "Cancel"),
                    action: BtnAction::CancelShortcuts,
                    enabled: true,
                    selected: false,
                });
            }
        }

        ScreenLayout {
            buttons,
            sliders,
            toggles,
            mission_rows,
            slot_rows,
            profile_rows,
            shortcut_rows,
        }
    }

    /// Render the active menu screen over the full canvas.
    pub fn draw<T: RenderTarget<Context = C>, C>(
        &mut self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        tick: u64,
    ) -> Result<()> {
        let (vw, vh) = canvas.output_size().map_err(|e| anyhow::anyhow!("{e}"))?;
        let (vw, vh) = (vw as i32, vh as i32);
        self.last_view = (vw, vh);

        let layout = self.layout(sys);
        canvas.set_blend_mode(BlendMode::Blend);

        let view = (vw, vh);
        match self.screen {
            MenuScreen::Main => self.draw_main(canvas, tex, tr, sys, &layout, view)?,
            MenuScreen::Pause => self.draw_pause(canvas, tex, tr, sys, &layout, view)?,
            MenuScreen::Options => self.draw_options(canvas, tex, tr, sys, &layout, view)?,
            MenuScreen::MissionSelect => {
                self.draw_mission_select(canvas, tex, tr, sys, &layout, view)?
            }
            MenuScreen::SaveLoad => self.draw_save_load(canvas, tex, tr, sys, &layout, view)?,
            MenuScreen::Profiles => self.draw_profiles(canvas, tex, tr, sys, &layout, view, tick)?,
            MenuScreen::Movies => self.draw_movies(canvas, tex, tr, sys, &layout, view)?,
            MenuScreen::Credits => self.draw_credits(canvas, tex, tr, sys, view)?,
            MenuScreen::Shortcuts => self.draw_shortcuts(canvas, tex, tr, sys, &layout, view)?,
            MenuScreen::Cheats => self.draw_cheats(canvas, tex, tr, sys, &layout, view)?,
        }

        if self.draw_cursor && self.screen != MenuScreen::Credits {
            let cur_id = if self.hover.is_some() { CUR_HOVER_UI } else { CUR_DEFAULT };
            let (mx, my) = (self.mouse_pos.0.round() as i32, self.mouse_pos.1.round() as i32);
            let _ = tex.draw_cursor(canvas, sys, cur_id, mx, my, tick)?;
        }
        Ok(())
    }

    fn draw_full_bg<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        sys: &TextSystem,
        vw: i32,
        vh: i32,
    ) -> Result<()> {
        canvas.set_draw_color(Color::RGB(12, 15, 10));
        canvas.clear();
        if let Some(start) = &self.start_backdrop {
            let target_h = vh;
            let target_w = (target_h as f32 * (start.width as f32 / start.height as f32)).round() as i32;
            tex.draw_img565(
                canvas,
                "start.sxt",
                start,
                FRect::new(((vw - target_w) / 2) as f32, 0.0, target_w as f32, target_h as f32),
            )?;
            canvas.set_draw_color(Color::RGBA(10, 12, 8, 165));
            let _ = canvas.fill_rect(FRect::new(0.0, 0.0, vw as f32, vh as f32));
        }
        if let Some(col) = sys.pic(PIC_MENU_COLUMN) {
            tex.draw_res_rect(
                canvas,
                PIC_MENU_COLUMN,
                0,
                col,
                None,
                FRect::new(0.0, 0.0, vw as f32, vh as f32),
            )?;
        }
        Ok(())
    }

    fn draw_main<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        layout: &ScreenLayout,
        (vw, vh): (i32, i32),
    ) -> Result<()> {
        canvas.set_draw_color(Color::RGB(8, 8, 6));
        canvas.clear();
        if let Some(start) = &self.start_backdrop {
            // Preserve Start.sxt aspect ratio inside the window (1024x768)
            let target_h = vh.min((vw as f32 * 0.75).round() as i32);
            let target_w = (target_h as f32 * (start.width as f32 / start.height as f32)).round() as i32;
            let sx = (vw - target_w) / 2;
            let sy = (vh - target_h) / 2;
            tex.draw_img565(
                canvas,
                "start.sxt",
                start,
                FRect::new(sx as f32, sy as f32, target_w as f32, target_h as f32),
            )?;
        }

        self.draw_buttons(canvas, tex, tr, sys, &layout.buttons)?;

        // Compact active-profile status strip at the bottom (`RHMenuMain` `0x52f180..0x52f372`).
        if let Some(profile) = self.active_profile() {
            let bar_w = (vw - 48).min(660);
            let bar_h = 34;
            let bx = (vw - bar_w) / 2;
            let by = vh - bar_h - 14;
            canvas.set_draw_color(Color::RGBA(18, 14, 10, 205));
            let _ = canvas.fill_rect(FRect::new(bx as f32, by as f32, bar_w as f32, bar_h as f32));
            canvas.set_draw_color(Color::RGBA(154, 126, 72, 210));
            let _ = canvas.draw_rect(FRect::new(bx as f32, by as f32, bar_w as f32, bar_h as f32));

            let diff_label = match profile.difficulty {
                0 => self.label_or(sys, 34, "Easy"),
                2 => self.label_or(sys, 36, "Hard"),
                _ => self.label_or(sys, 35, "Medium"),
            };
            let money_txt = self.label_or(sys, 63, "Money: £%i").replace("%i", &profile.money.to_string());
            let prog_lbl = self.label_or(sys, 66, "Progress");
            let score_lbl = self.label_or(sys, 64, "Score");
            let summary = format!(
                "{}  |  {}  |  {}: {}%  |  {}  |  {}: {}",
                profile.name, diff_label, prog_lbl, profile.progress_pct, money_txt, score_lbl, profile.score
            );
            if let Some(font) = sys.font("ActiveShortBriefing").or_else(|| sys.font("PopupScroll")) {
                let fitted = fit_line(font, &summary, bar_w - 20);
                draw_centered_in_rect(canvas, tr, font, &fitted, RectI::new(bx + 10, by, bar_w - 20, bar_h))?;
            }
        }
        Ok(())
    }

    fn draw_pause<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        layout: &ScreenLayout,
        (vw, vh): (i32, i32),
    ) -> Result<()> {
        canvas.set_draw_color(Color::RGBA(6, 5, 4, 155));
        let _ = canvas.fill_rect(FRect::new(0.0, 0.0, vw as f32, vh as f32));

        let sx = (vw - 496) / 2;
        let sy = (vh - 463) / 2;
        let _ = tex.draw_pic(canvas, sys, PIC_PAUSE_SCROLL, sx, sy)?;
        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, sx + 37, sy + 76)?;

        if let Some(title_font) = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
        {
            draw_centered_in_rect(
                canvas,
                tr,
                title_font,
                "Pause",
                RectI::new(sx + 40, sy + 30, 416, 40),
            )?;
        }

        self.draw_buttons(canvas, tex, tr, sys, &layout.buttons)?;
        Ok(())
    }

    /// Options entry under the mouse: a toggle row (label or wax seal), a difficulty / filtering /
    /// key-set button, or a volume slider.
    fn options_help_target(&self, layout: &ScreenLayout, px: i32) -> Option<OptionHelp> {
        let (mx, my) = self.mouse_pos;
        for tg in &layout.toggles {
            let row = RectI::new(tg.rect.x + 41 - OPT_TOGGLE_COL_W, tg.rect.y, OPT_TOGGLE_COL_W - 6, tg.rect.h);
            if row.contains(mx, my) {
                return Some(OptionHelp::Toggle(tg.id));
            }
        }
        for b in &layout.buttons {
            if b.rect.contains(mx, my) {
                return match b.action {
                    BtnAction::SetDifficulty(d) => Some(OptionHelp::Difficulty(d)),
                    BtnAction::OpenCheats => Some(OptionHelp::Cheats),
                    BtnAction::CycleUiScale => Some(OptionHelp::UiScale),
                    BtnAction::ToggleWideZoom => Some(OptionHelp::WideZoom),
                    BtnAction::SetKeySet(k) => Some(OptionHelp::Keys(k)),
                    BtnAction::OpenShortcuts => Some(OptionHelp::Keys(KeySet::UserDefined)),
                    _ => None,
                };
            }
        }
        for sl in &layout.sliders {
            if RectI::new(px + 50, sl.rect.y, sl.rect.x + sl.rect.w - (px + 50), sl.rect.h)
                .contains(mx, my)
            {
                return Some(match sl.id {
                    SliderId::CommentsVolume => OptionHelp::CommentsVolume,
                    SliderId::CommentsFrequency => OptionHelp::CommentsFrequency,
                    SliderId::Fx | SliderId::Music | SliderId::Dialogue => OptionHelp::Volume,
                });
            }
        }
        None
    }

    fn draw_options<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        layout: &ScreenLayout,
        (vw, vh): (i32, i32),
    ) -> Result<()> {
        if self.return_screen == MenuScreen::Pause {
            canvas.set_draw_color(Color::RGBA(6, 5, 4, 165));
            let _ = canvas.fill_rect(FRect::new(0.0, 0.0, vw as f32, vh as f32));
        } else {
            self.draw_full_bg(canvas, tex, sys, vw, vh)?;
        }

        let (pw, ph) = (OPT_W, OPT_H);
        let px = (vw - pw) / 2;
        let py = ((vh - ph) / 2).max(0);
        // Wide scroll 0xa2 (496 px wide) 3-sliced to the 592 px height
        let scroll_x = (vw - 496) / 2;
        let _ = tex.draw_vertical_parchment(canvas, sys, PIC_WIDE_SCROLL, scroll_x, py, ph as u32)?;

        if let Some(title_font) = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
        {
            let title = self.label_or(sys, 27, "Options");
            draw_centered_in_rect(
                canvas,
                tr,
                title_font,
                &title,
                RectI::new(px + 40, py + 20, pw - 80, 38),
            )?;
        }
        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + 60)?;

        let label_font = sys
            .font("PopupScroll")
            .or_else(|| sys.font("Tooltips"));
        let sec_font = sys
            .font("MenuButtonEnabled")
            .or(label_font);

        if let Some(sf) = sec_font {
            let sounds_hdr = self.label_or(sys, 19, "Sounds");
            tr.draw_line(canvas, sf, &sounds_hdr, px + 56, py + 68)?;
        }
        for sl in &layout.sliders {
            if let Some(lf) = label_font {
                tr.draw_line(canvas, lf, &sl.label, px + 60, sl.rect.y + 4)?;
            }
            let active = self.dragging_slider == Some(sl.id)
                || self.hover == Some(HoverTarget::Slider(sl.id));
            tex.draw_slider(canvas, sys, SLID_OPTIONS, sl.rect, sl.value, active)?;
        }

        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + OPT_GFX_Y - 8)?;
        if let Some(sf) = sec_font {
            let gfx_hdr = self.label_or(sys, 18, "Graphics");
            tr.draw_line(canvas, sf, &gfx_hdr, px + 56, py + OPT_GFX_Y)?;
        }
        for tg in &layout.toggles {
            if let Some(lf) = label_font {
                let label = fit_line(lf, &tg.label, OPT_TOGGLE_COL_W - 58);
                tr.draw_line(canvas, lf, &label, tg.rect.x + 41 - OPT_TOGGLE_COL_W + 4, tg.rect.y + 1)?;
            }
            let state = if self.hover == Some(HoverTarget::Toggle(tg.id)) {
                WidgetState::Hover
            } else {
                WidgetState::Normal
            };
            // [eng] The original wax seal is taller than one row.
            let (x, y) = (tg.rect.x as f32, tg.rect.y as f32);
            let r = FRect::new(x, y, 18., 18.);
            canvas.set_draw_color(if state == WidgetState::Hover {
                Color::RGB(255, 238, 173)
            } else if tg.checked {
                Color::RGB(51, 87, 60)
            } else {
                Color::RGB(226, 197, 144)
            });
            canvas.fill_rect(r)?;
            canvas.set_draw_color(Color::RGB(88, 53, 24));
            canvas.draw_rect(r)?;
            if tg.checked {
                if state != WidgetState::Hover {
                    canvas.set_draw_color(Color::RGB(255, 228, 135));
                }
                for d in [0., 1.] {
                    canvas.draw_line((x+3., y+8.+d), (x+7., y+12.+d))?;
                    canvas.draw_line((x+7., y+12.+d), (x+14., y+4.+d))?;
                }
            }
        }
        if let Some(f) = label_font {
            for (label, x, y) in [("Difficulty", 54, OPT_DIFF_Y), ("UI size", 54, OPT_SCALE_Y),
                ("Zoom", 286, OPT_SCALE_Y), ("Keys", 54, OPT_KEYS_Y)] {
                tr.draw_line(canvas, f, label, px+x, py+y+(34-f.height as i32)/2)?;
            }
        }

        self.draw_buttons(canvas, tex, tr, sys, &layout.buttons)?;

        // Help line at the foot of the scroll for the option under the mouse.
        if let Some(lf) = label_font {
            let help = self.options_help_target(layout, px).map(option_help).filter(|t| !t.is_empty());
            let text = help.unwrap_or("Point at an option for a short explanation.");
            let lines = crate::text::wrap_text(lf, text, pw - 98);
            let y0 = py + OPT_HELP_Y;
            for (i, line) in lines.iter().take(2).enumerate() {
                let w = lf.measure_line(line);
                tr.draw_line(canvas, lf, line, px + (pw - w) / 2, y0 + i as i32 * (lf.height as i32 + 1))?;
            }
        }
        Ok(())
    }

    /// Options → Cheats **[eng]**: one button per code (toggles show ON / OFF) with its effect,
    /// and the console's answer to the last one at the foot of the scroll.
    fn draw_cheats<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        layout: &ScreenLayout,
        (vw, vh): (i32, i32),
    ) -> Result<()> {
        canvas.set_draw_color(Color::RGBA(6, 5, 4, 165));
        let _ = canvas.fill_rect(FRect::new(0.0, 0.0, vw as f32, vh as f32));
        let (pw, ph) = (OPT_W, OPT_H);
        let px = (vw - pw) / 2;
        let py = ((vh - ph) / 2).max(0);
        let scroll_x = (vw - 496) / 2;
        let _ = tex.draw_vertical_parchment(canvas, sys, PIC_WIDE_SCROLL, scroll_x, py, ph as u32)?;
        if let Some(title_font) = sys.font("MissionTitle").or_else(|| sys.font("MenuButtonEnabled")) {
            draw_centered_in_rect(canvas, tr, title_font, "Cheats", RectI::new(px + 40, py + 20, pw - 80, 38))?;
        }
        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + 60)?;
        let label_font = sys.font("PopupScroll").or_else(|| sys.font("Tooltips"));
        if let Some(lf) = label_font {
            let x = px + 52 + CHEAT_BTN_W + 14;
            let w = pw - (x - px) - 50;
            for (i, info) in crate::ui::console::CHEAT_INFO.iter().enumerate() {
                let y = py + CHEAT_ROW_Y + i as i32 * CHEAT_ROW_STEP + 9;
                let text = if info.engine { format!("{} (engine extra)", info.help) } else { info.help.to_string() };
                let line = fit_line(lf, &text, w);
                tr.draw_line(canvas, lf, &line, x, y)?;
            }
        }
        self.draw_buttons(canvas, tex, tr, sys, &layout.buttons)?;
        if let Some(lf) = label_font {
            let text = if self.cheat_status.is_empty() {
                "Click a cheat to use it now. F11 over the Kneel button opens the code console.".to_string()
            } else {
                self.cheat_status.join("  ")
            };
            let lines = crate::text::wrap_text(lf, &text, pw - 120);
            for (i, line) in lines.iter().take(2).enumerate() {
                let w = lf.measure_line(line);
                tr.draw_line(canvas, lf, line, px + (pw - w) / 2, py + OPT_HELP_Y + i as i32 * (lf.height as i32 + 1))?;
            }
        }
        Ok(())
    }

    fn draw_save_load<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        layout: &ScreenLayout,
        (vw, vh): (i32, i32),
    ) -> Result<()> {
        if self.return_screen == MenuScreen::Pause {
            canvas.set_draw_color(Color::RGBA(6, 5, 4, 165));
            let _ = canvas.fill_rect(FRect::new(0.0, 0.0, vw as f32, vh as f32));
        } else {
            self.draw_full_bg(canvas, tex, sys, vw, vh)?;
        }

        let panel_w = (vw - 64).min(760);
        let panel_h = (vh - 64).min(560);
        let px = (vw - panel_w) / 2;
        let py = (vh - panel_h) / 2;

        canvas.set_draw_color(Color::RGBA(20, 16, 11, 232));
        let _ = canvas.fill_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(154, 126, 72, 235));
        let _ = canvas.draw_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(82, 66, 38, 220));
        let _ = canvas.draw_rect(FRect::new(
            (px + 3) as f32,
            (py + 3) as f32,
            (panel_w - 6) as f32,
            (panel_h - 6) as f32,
        ));

        if let Some(title_font) = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
        {
            let title = match self.save_load_mode {
                SaveLoadMode::Load => self.label_or(sys, 10, "Load"),
                SaveLoadMode::Save => self.label_or(sys, 11, "Save"),
            };
            draw_centered_in_rect(canvas, tr, title_font, &title, RectI::new(px, py + 14, panel_w, 40))?;
        }
        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + 60)?;

        let list_font = sys
            .font("ActiveShortBriefing")
            .or_else(|| sys.font("PopupScroll"));
        let row_font_sel = sys
            .font("MenuButtonEnabled")
            .or(list_font);

        for &(idx, rect) in &layout.slot_rows {
            let entry = &self.save_slots[idx];
            let is_sel = idx == self.selected_slot;
            let is_hov = self.hover == Some(HoverTarget::SaveSlotRow(idx));

            let slot = if is_sel { 2 } else if is_hov { 1 } else { 0 };
            if let Some(ResBody::Masked { slots, .. }) = sys.default_res.get(NPTF_BAR).map(|e| &e.body)
                && let Some(img) = find_slot(slots, slot).or_else(|| slots.first().map(|(_, i)| i))
            {
                tex.draw_res_rect(canvas, NPTF_BAR, slot, img, None, rect.to_frect())?;
            } else {
                canvas.set_draw_color(if is_sel {
                    Color::RGBA(72, 58, 32, 235)
                } else if is_hov {
                    Color::RGBA(52, 42, 26, 220)
                } else {
                    Color::RGBA(32, 26, 18, 210)
                });
                let _ = canvas.fill_rect(rect.to_frect());
            }

            if is_sel {
                canvas.set_draw_color(Color::RGBA(246, 212, 98, 240));
                let _ = canvas.draw_rect(rect.to_frect());
            } else if is_hov {
                canvas.set_draw_color(Color::RGBA(175, 146, 86, 190));
                let _ = canvas.draw_rect(rect.to_frect());
            }

            let label = match &entry.header {
                Some(h) => {
                    let secs = h.sim_tick / crate::anim::TICKS_PER_SECOND;
                    let mm = secs / 60;
                    let ss = secs % 60;
                    let tag = if h.in_campaign { " [Campaign]" } else { "" };
                    let title = if h.mission_title.is_empty() { &h.mission_name } else { &h.mission_title };
                    format!(
                        "{}: {title}{tag} ({mm:02}:{ss:02}) - {}",
                        entry.slot.display_name(),
                        format_timestamp(h.timestamp_secs)
                    )
                }
                None => format!("{}: {}", entry.slot.display_name(), entry.error.as_deref().unwrap_or("(Empty)")),
            };
            let f = if is_sel { row_font_sel } else { list_font };
            if let Some(font) = f {
                let fitted = fit_line(font, &label, rect.w - 24);
                let ty = rect.y + (rect.h - font.height as i32) / 2;
                tr.draw_line(canvas, font, &fitted, rect.x + 12, ty)?;
            }
        }

        if let Some(kind) = self.confirm {
            canvas.set_draw_color(Color::RGBA(0, 0, 0, 150));
            let _ = canvas.fill_rect(FRect::new(0.0, 0.0, vw as f32, vh as f32));
            let mw = 460;
            let mh = 180;
            let mx = (vw - mw) / 2;
            let my = (vh - mh) / 2;
            canvas.set_draw_color(Color::RGBA(26, 21, 14, 245));
            let _ = canvas.fill_rect(FRect::new(mx as f32, my as f32, mw as f32, mh as f32));
            canvas.set_draw_color(Color::RGBA(198, 162, 86, 245));
            let _ = canvas.draw_rect(FRect::new(mx as f32, my as f32, mw as f32, mh as f32));
            let prompt = match kind {
                ConfirmKind::Delete(_) => self.label_or(sys, 32, "Are you sure you want to delete this saved game ?"),
                ConfirmKind::Overwrite(_) => self.label_or(sys, 33, "Are you sure you want to overwrite this saved game ?"),
            };
            if let Some(font) = row_font_sel.or(list_font) {
                let mut ty = my + 24;
                for line in wrap_text(font, &prompt, mw - 40).into_iter().take(3) {
                    draw_centered_in_rect(canvas, tr, font, &line, RectI::new(mx + 20, ty, mw - 40, font.height as i32 + 4))?;
                    ty += font.height as i32 + 4;
                }
            }
        }

        self.draw_buttons(canvas, tex, tr, sys, &layout.buttons)?;
        Ok(())
    }

    fn draw_profiles<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        layout: &ScreenLayout,
        (vw, vh): (i32, i32),
        tick: u64,
    ) -> Result<()> {
        self.draw_full_bg(canvas, tex, sys, vw, vh)?;

        let panel_w = (vw - 64).min(820);
        let panel_h = (vh - 64).min(560);
        let px = (vw - panel_w) / 2;
        let py = (vh - panel_h) / 2;

        canvas.set_draw_color(Color::RGBA(20, 16, 11, 232));
        let _ = canvas.fill_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(154, 126, 72, 235));
        let _ = canvas.draw_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(82, 66, 38, 220));
        let _ = canvas.draw_rect(FRect::new(
            (px + 3) as f32,
            (py + 3) as f32,
            (panel_w - 6) as f32,
            (panel_h - 6) as f32,
        ));

        if let Some(title_font) = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
        {
            let title = self.label_or(sys, 1, "Select player");
            draw_centered_in_rect(canvas, tr, title_font, &title, RectI::new(px, py + 14, panel_w, 40))?;
        }
        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + 60)?;

        let list_font = sys
            .font("ActiveShortBriefing")
            .or_else(|| sys.font("PopupScroll"));
        let row_font_sel = sys
            .font("MenuButtonEnabled")
            .or(list_font);

        for &(idx, rect) in &layout.profile_rows {
            let p = &self.profiles[idx];
            let is_sel = idx == self.selected_profile;
            let is_hov = self.hover == Some(HoverTarget::ProfileRow(idx));
            let is_active = p.id == self.active_profile_id;

            let slot = if is_sel { 2 } else if is_hov { 1 } else { 0 };
            if let Some(ResBody::Masked { slots, .. }) = sys.default_res.get(NPTF_BAR).map(|e| &e.body)
                && let Some(img) = find_slot(slots, slot).or_else(|| slots.first().map(|(_, i)| i))
            {
                tex.draw_res_rect(canvas, NPTF_BAR, slot, img, None, rect.to_frect())?;
            } else {
                canvas.set_draw_color(if is_sel {
                    Color::RGBA(72, 58, 32, 235)
                } else if is_hov {
                    Color::RGBA(52, 42, 26, 220)
                } else {
                    Color::RGBA(32, 26, 18, 210)
                });
                let _ = canvas.fill_rect(rect.to_frect());
            }

            if is_sel {
                canvas.set_draw_color(Color::RGBA(246, 212, 98, 240));
                let _ = canvas.draw_rect(rect.to_frect());
            } else if is_hov {
                canvas.set_draw_color(Color::RGBA(175, 146, 86, 190));
                let _ = canvas.draw_rect(rect.to_frect());
            }

            let marker = if is_active { "* " } else { "" };
            let label = format!("{marker}{} ({}%)", p.name, p.progress_pct);
            let f = if is_sel { row_font_sel } else { list_font };
            if let Some(font) = f {
                let fitted = fit_line(font, &label, rect.w - 22);
                let ty = rect.y + (rect.h - font.height as i32) / 2;
                tr.draw_line(canvas, font, &fitted, rect.x + 12, ty)?;
            }
        }

        // Right-hand detail card for the highlighted profile (`RHMenuMain` `0x52f180..0x52f372`).
        let left_w = (panel_w * 52) / 100;
        let rx = px + left_w + 16;
        let rw = panel_w - left_w - 40;
        let ry = py + 76;
        let rh = panel_h - 150;
        canvas.set_draw_color(Color::RGBA(28, 23, 16, 215));
        let _ = canvas.fill_rect(FRect::new(rx as f32, ry as f32, rw as f32, rh as f32));
        canvas.set_draw_color(Color::RGBA(138, 112, 64, 210));
        let _ = canvas.draw_rect(FRect::new(rx as f32, ry as f32, rw as f32, rh as f32));

        if let Some(p) = self.profiles.get(self.selected_profile) {
            let mut cy = ry + 16;
            if let Some(hf) = row_font_sel {
                let hdr = fit_line(hf, &p.name, rw - 24);
                tr.draw_line(canvas, hf, &hdr, rx + 14, cy)?;
                cy += hf.height as i32 + 12;
            }
            if let Some(bf) = list_font {
                let diff = match p.difficulty {
                    0 => self.label_or(sys, 34, "Easy"),
                    2 => self.label_or(sys, 36, "Hard"),
                    _ => self.label_or(sys, 35, "Medium"),
                };
                let hh = p.duration_secs / 3600;
                let mm = (p.duration_secs % 3600) / 60;
                let lines = [
                    format!("{}: {diff}", self.label_or(sys, 67, "Difficulty level")),
                    self.label_or(sys, 63, "Money: £%i").replace("%i", &p.money.to_string()),
                    format!("{}: {}", self.label_or(sys, 64, "Score"), p.score),
                    format!("{}: {}%", self.label_or(sys, 65, "Spared lives"), p.spared_pct),
                    format!("{}: {}%", self.label_or(sys, 66, "Progress"), p.progress_pct),
                    format!("{}: {hh:02}:{mm:02}", self.label_or(sys, 258, "Game length")),
                    format!("Folder: {}", p.folder_name()),
                    if p.outro_unlocked() {
                        "Outro movie: Unlocked".to_string()
                    } else {
                        "Outro movie: Locked".to_string()
                    },
                ];
                for line in lines {
                    let fitted = fit_line(bf, &line, rw - 24);
                    tr.draw_line(canvas, bf, &fitted, rx + 14, cy)?;
                    cy += bf.height as i32 + 8;
                }
            }
        }

        // Modal overlays for New / Rename / Delete (`RHMenuNewPlayer` `0x537a00`, `TEXT[254]`).
        if let Some(modal) = &self.profile_modal {
            canvas.set_draw_color(Color::RGBA(0, 0, 0, 160));
            let _ = canvas.fill_rect(FRect::new(0.0, 0.0, vw as f32, vh as f32));
            match modal {
                ProfileModal::Delete { .. } => {
                    let mw = 460;
                    let mh = 180;
                    let mx = (vw - mw) / 2;
                    let my = (vh - mh) / 2;
                    canvas.set_draw_color(Color::RGBA(26, 21, 14, 245));
                    let _ = canvas.fill_rect(FRect::new(mx as f32, my as f32, mw as f32, mh as f32));
                    canvas.set_draw_color(Color::RGBA(198, 162, 86, 245));
                    let _ = canvas.draw_rect(FRect::new(mx as f32, my as f32, mw as f32, mh as f32));
                    let prompt = self.label_or(sys, 254, "Do you want to erase this Player Profile?");
                    if let Some(font) = row_font_sel.or(list_font) {
                        let mut ty = my + 26;
                        for line in wrap_text(font, &prompt, mw - 40).into_iter().take(3) {
                            draw_centered_in_rect(
                                canvas,
                                tr,
                                font,
                                &line,
                                RectI::new(mx + 20, ty, mw - 40, font.height as i32 + 4),
                            )?;
                            ty += font.height as i32 + 4;
                        }
                    }
                }
                ProfileModal::New { name, .. } | ProfileModal::Rename { name, .. } => {
                    let is_new = matches!(modal, ProfileModal::New { .. });
                    let mw = if is_new { 480 } else { 460 };
                    let mh = if is_new { 280 } else { 210 };
                    let mx = (vw - mw) / 2;
                    let my = (vh - mh) / 2;
                    canvas.set_draw_color(Color::RGBA(26, 21, 14, 245));
                    let _ = canvas.fill_rect(FRect::new(mx as f32, my as f32, mw as f32, mh as f32));
                    canvas.set_draw_color(Color::RGBA(198, 162, 86, 245));
                    let _ = canvas.draw_rect(FRect::new(mx as f32, my as f32, mw as f32, mh as f32));
                    let title = if is_new {
                        self.label_or(sys, 30, "New player")
                    } else {
                        self.label_or(sys, 7, "Rename")
                    };
                    if let Some(tf) = sys.font("MissionTitle").or(row_font_sel) {
                        draw_centered_in_rect(canvas, tr, tf, &title, RectI::new(mx + 20, my + 14, mw - 40, 34))?;
                    }
                    if let Some(lf) = list_font {
                        let name_lbl = self.label_or(sys, 61, "Name");
                        tr.draw_line(canvas, lf, &name_lbl, mx + 28, my + 60)?;
                    }
                    let field_rect = RectI::new(mx + 28, my + 84, mw - 56, 36);
                    canvas.set_draw_color(Color::RGBA(16, 13, 9, 245));
                    let _ = canvas.fill_rect(field_rect.to_frect());
                    canvas.set_draw_color(Color::RGBA(246, 212, 98, 240));
                    let _ = canvas.draw_rect(field_rect.to_frect());
                    let caret = if (tick / 12).is_multiple_of(2) { "_" } else { "" };
                    let display = if name.is_empty() {
                        format!("{}{caret}", self.label_or(sys, 62, "Anonymous"))
                    } else {
                        format!("{name}{caret}")
                    };
                    if let Some(ef) = sys.font("EditField").or(row_font_sel).or(list_font) {
                        let fitted = fit_line(ef, &display, field_rect.w - 16);
                        let ty = field_rect.y + (field_rect.h - ef.height as i32) / 2;
                        tr.draw_line(canvas, ef, &fitted, field_rect.x + 10, ty)?;
                    }
                    if is_new && let Some(lf) = list_font {
                        let dlbl = self.label_or(sys, 67, "Difficulty level");
                        tr.draw_line(canvas, lf, &dlbl, mx + 28, my + 138)?;
                    }
                }
            }
        }

        self.draw_buttons(canvas, tex, tr, sys, &layout.buttons)?;
        Ok(())
    }

    fn draw_movies<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        layout: &ScreenLayout,
        (vw, vh): (i32, i32),
    ) -> Result<()> {
        self.draw_full_bg(canvas, tex, sys, vw, vh)?;

        let panel_w = (vw - 64).min(680);
        let panel_h = (vh - 64).min(380);
        let px = (vw - panel_w) / 2;
        let py = (vh - panel_h) / 2;

        canvas.set_draw_color(Color::RGBA(20, 16, 11, 232));
        let _ = canvas.fill_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(154, 126, 72, 235));
        let _ = canvas.draw_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(82, 66, 38, 220));
        let _ = canvas.draw_rect(FRect::new(
            (px + 3) as f32,
            (py + 3) as f32,
            (panel_w - 6) as f32,
            (panel_h - 6) as f32,
        ));

        if let Some(title_font) = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
        {
            let title = self.label_or(sys, 2, "Show movies");
            draw_centered_in_rect(canvas, tr, title_font, &title, RectI::new(px, py + 16, panel_w, 40))?;
        }
        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + 64)?;

        let cap_font = sys
            .font("MenuButtonEnabled")
            .or_else(|| sys.font("PopupScroll"));
        let hint_font = sys
            .font("ActiveShortBriefing")
            .or_else(|| sys.font("PopupScroll"));

        for (i, b) in layout.buttons.iter().enumerate() {
            let state = btn_state(self.hover, self.pressed_btn, i, b);
            match b.action {
                BtnAction::PlayIntroMovie | BtnAction::PlayOutroMovie => {
                    let res_id = if b.action == BtnAction::PlayIntroMovie {
                        BTTN_MOVIE_INTRO
                    } else {
                        BTTN_MOVIE_OUTRO
                    };
                    let _ = tex.draw_bttn(canvas, sys, res_id, state, b.rect.x, b.rect.y)?;
                    if !b.enabled {
                        canvas.set_draw_color(Color::RGBA(12, 10, 8, 175));
                        let _ = canvas.fill_rect(b.rect.to_frect());
                    } else if state == WidgetState::Hover || state == WidgetState::Pressed {
                        canvas.set_draw_color(Color::RGBA(246, 214, 102, 235));
                        let _ = canvas.draw_rect(b.rect.to_frect());
                    }
                    if let Some(cf) = cap_font {
                        draw_centered_in_rect(
                            canvas,
                            tr,
                            cf,
                            &b.label,
                            RectI::new(b.rect.x, b.rect.y + b.rect.h + 10, b.rect.w, 26),
                        )?;
                    }
                    if !b.enabled && let Some(hf) = hint_font {
                        draw_centered_in_rect(
                            canvas,
                            tr,
                            hf,
                            "Complete the campaign to unlock",
                            RectI::new(b.rect.x, b.rect.y + b.rect.h + 36, b.rect.w, 22),
                        )?;
                    }
                }
                _ => self.draw_single_button(canvas, tex, tr, sys, b, state)?,
            }
        }
        Ok(())
    }

    fn draw_credits<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        (vw, vh): (i32, i32),
    ) -> Result<()> {
        canvas.set_draw_color(Color::RGB(0, 0, 0));
        canvas.clear();
        if let Some(bg) = sys.pic(PIC_MAIN_SPLASH) {
            let target_h = vh.min((vw as f32 * 0.75).round() as i32);
            let target_w = (target_h as f32 * (bg.width as f32 / bg.height as f32)).round() as i32;
            let sx = (vw - target_w) / 2;
            let sy = (vh - target_h) / 2;
            tex.draw_res_rect(
                canvas,
                PIC_MAIN_SPLASH,
                0,
                bg,
                None,
                FRect::new(sx as f32, sy as f32, target_w as f32, target_h as f32),
            )?;
        }
        let roll_w = sys.pic(PIC_CREDITS_ROLL).map_or(400, |p| p.width as i32);
        let x = (vw - roll_w) / 2;
        let top_y = vh - self.credits_scroll.round() as i32;
        let _ = tex.draw_tall_pic(canvas, sys, PIC_CREDITS_ROLL, x, top_y, vh)?;

        if let Some(font) = sys.font("ActiveShortBriefing").or_else(|| sys.font("Tooltips")) {
            let hint = "Click or press Esc to return";
            let hw = font.measure_line(hint);
            tr.draw_line(canvas, font, hint, vw - hw - 16, vh - font.height as i32 - 10)?;
        }
        Ok(())
    }

    fn draw_shortcuts<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        layout: &ScreenLayout,
        (vw, vh): (i32, i32),
    ) -> Result<()> {
        if self.return_screen == MenuScreen::Pause {
            canvas.set_draw_color(Color::RGBA(6, 5, 4, 165));
            let _ = canvas.fill_rect(FRect::new(0.0, 0.0, vw as f32, vh as f32));
        } else {
            self.draw_full_bg(canvas, tex, sys, vw, vh)?;
        }

        let panel_w = (vw - 64).min(780);
        let panel_h = (vh - 64).min(620);
        let px = (vw - panel_w) / 2;
        let py = (vh - panel_h) / 2;

        canvas.set_draw_color(Color::RGBA(20, 16, 11, 236));
        let _ = canvas.fill_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(154, 126, 72, 235));
        let _ = canvas.draw_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(82, 66, 38, 220));
        let _ = canvas.draw_rect(FRect::new(
            (px + 3) as f32,
            (py + 3) as f32,
            (panel_w - 6) as f32,
            (panel_h - 6) as f32,
        ));

        if let Some(title_font) = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
        {
            let title = self.label_or(sys, 20, "Shortcuts");
            draw_centered_in_rect(canvas, tr, title_font, &title, RectI::new(px, py + 12, panel_w, 38))?;
        }
        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + 56)?;

        let list_font = sys
            .font("ActiveShortBriefing")
            .or_else(|| sys.font("PopupScroll"));
        let row_font_sel = sys
            .font("MenuButtonEnabled")
            .or(list_font);

        for &(idx, rect) in &layout.shortcut_rows {
            let is_listen = self.shortcuts_listening == Some(idx);
            let is_sel = idx == self.shortcuts_selected;
            let is_hov = self.hover == Some(HoverTarget::ShortcutRow(idx));

            let slot = if is_listen || is_sel { 2 } else if is_hov { 1 } else { 0 };
            if let Some(ResBody::Masked { slots, .. }) = sys.default_res.get(NPTF_BAR).map(|e| &e.body)
                && let Some(img) = find_slot(slots, slot).or_else(|| slots.first().map(|(_, i)| i))
            {
                tex.draw_res_rect(canvas, NPTF_BAR, slot, img, None, rect.to_frect())?;
            } else {
                canvas.set_draw_color(if is_listen {
                    Color::RGBA(106, 78, 28, 240)
                } else if is_sel {
                    Color::RGBA(72, 58, 32, 235)
                } else if is_hov {
                    Color::RGBA(52, 42, 26, 220)
                } else {
                    Color::RGBA(32, 26, 18, 210)
                });
                let _ = canvas.fill_rect(rect.to_frect());
            }

            if is_listen {
                canvas.set_draw_color(Color::RGBA(255, 228, 110, 255));
                let _ = canvas.draw_rect(rect.to_frect());
            } else if is_sel {
                canvas.set_draw_color(Color::RGBA(246, 212, 98, 230));
                let _ = canvas.draw_rect(rect.to_frect());
            } else if is_hov {
                canvas.set_draw_color(Color::RGBA(175, 146, 86, 190));
                let _ = canvas.draw_rect(rect.to_frect());
            }

            let action_label = BindAction::from_slot(idx)
                .map(|a| self.label_or(sys, a.text_index(), a.config_key()))
                .unwrap_or_default();
            let key_label = if is_listen {
                "[ Press a key... ]".to_string()
            } else {
                key_display_name(self.shortcuts_keys[idx], sys)
            };

            let f = if is_sel || is_listen { row_font_sel } else { list_font };
            if let Some(font) = f {
                let ty = rect.y + (rect.h - font.height as i32) / 2;
                let left_fit = fit_line(font, &action_label, rect.w - 190);
                tr.draw_line(canvas, font, &left_fit, rect.x + 12, ty)?;
                let kw = font.measure_line(&key_label);
                tr.draw_line(canvas, font, &key_label, rect.x + rect.w - kw - 14, ty)?;
            }
        }

        if let Some(sf) = list_font {
            for (i, text) in [
                "V + right click queues an order. Double left click empty ground to deselect.",
                "Drag ground with a group for a line. Shift + drag selects a box.",
                "Heal: click a portrait. Shield: press again to lower. Finish off: Ctrl + right click.",
            ].into_iter().enumerate() {
                draw_centered_in_rect(canvas, tr, sf, text, RectI::new(px + 16, py + panel_h - 141 + 18*i as i32, panel_w - 32, 18))?;
            }
            let status = self
                .shortcuts_status
                .as_deref()
                .unwrap_or("Click an action and press a key to rebind (right-click to unbind).");
            let fitted = fit_line(sf, status, panel_w - 56);
            draw_centered_in_rect(
                canvas,
                tr,
                sf,
                &fitted,
                RectI::new(px + 28, py + panel_h - 86, panel_w - 56, 24),
            )?;
        }

        for (i, b) in layout.buttons.iter().enumerate() {
            let state = btn_state(self.hover, self.pressed_btn, i, b);
            match b.action {
                BtnAction::ScrollShortcutsUp => {
                    let _ = tex.draw_bttn(canvas, sys, BTN_SCROLL_UP, state, b.rect.x, b.rect.y)?;
                }
                BtnAction::ScrollShortcutsDown => {
                    let _ = tex.draw_bttn(canvas, sys, BTN_SCROLL_DOWN, state, b.rect.x, b.rect.y)?;
                }
                _ => self.draw_single_button(canvas, tex, tr, sys, b, state)?,
            }
        }
        Ok(())
    }

    fn draw_mission_select<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        layout: &ScreenLayout,
        (vw, vh): (i32, i32),
    ) -> Result<()> {
        self.draw_full_bg(canvas, tex, sys, vw, vh)?;

        let panel_w = (vw - 64).min(960);
        let panel_h = (vh - 64).min(640);
        let px = (vw - panel_w) / 2;
        let py = (vh - panel_h) / 2;

        // Framed parchment-trimmed wooden board
        canvas.set_draw_color(Color::RGBA(20, 16, 11, 228));
        let _ = canvas.fill_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(154, 126, 72, 235));
        let _ = canvas.draw_rect(FRect::new(px as f32, py as f32, panel_w as f32, panel_h as f32));
        canvas.set_draw_color(Color::RGBA(82, 66, 38, 220));
        let _ = canvas.draw_rect(FRect::new(
            (px + 3) as f32,
            (py + 3) as f32,
            (panel_w - 6) as f32,
            (panel_h - 6) as f32,
        ));

        if let Some(title_font) = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
        {
            let title = format!(
                "{} ({})",
                self.label_or(sys, 297, "Select mission"),
                self.missions.len()
            );
            draw_centered_in_rect(canvas, tr, title_font, &title, RectI::new(px, py + 14, panel_w, 40))?;
        }
        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + 60)?;

        // Left list rows using NPTF 0xbf bar
        let list_font = sys
            .font("ActiveShortBriefing")
            .or_else(|| sys.font("PopupScroll"));
        let row_font_sel = sys
            .font("MenuButtonEnabled")
            .or(list_font);

        for &(idx, rect) in &layout.mission_rows {
            let m = &self.missions[idx];
            let is_sel = idx == self.selected_mission;
            let is_hov = self.hover == Some(HoverTarget::MissionRow(idx));

            let slot = if is_sel { 2 } else if is_hov { 1 } else { 0 };
            if let Some(ResBody::Masked { slots, .. }) = sys.default_res.get(NPTF_BAR).map(|e| &e.body)
                && let Some(img) = find_slot(slots, slot).or_else(|| slots.first().map(|(_, i)| i))
            {
                tex.draw_res_rect(canvas, NPTF_BAR, slot, img, None, rect.to_frect())?;
            } else {
                canvas.set_draw_color(if is_sel {
                    Color::RGBA(72, 58, 32, 235)
                } else if is_hov {
                    Color::RGBA(52, 42, 26, 220)
                } else {
                    Color::RGBA(32, 26, 18, 210)
                });
                let _ = canvas.fill_rect(rect.to_frect());
            }

            if is_sel {
                canvas.set_draw_color(Color::RGBA(246, 212, 98, 240));
                let _ = canvas.draw_rect(rect.to_frect());
            } else if is_hov {
                canvas.set_draw_color(Color::RGBA(175, 146, 86, 190));
                let _ = canvas.draw_rect(rect.to_frect());
            }

            let label = format!("{}. {}", idx + 1, m.title);
            let f = if is_sel { row_font_sel } else { list_font };
            if let Some(font) = f {
                let fitted = fit_line(font, &label, rect.w - 22);
                let ty = rect.y + (rect.h - font.height as i32) / 2;
                tr.draw_line(canvas, font, &fitted, rect.x + 12, ty)?;
            }
        }

        // Right detail pane with campaign scroll 0x7b + selected mission briefing
        let left_w = (panel_w * 46) / 100;
        let rx = px + left_w + 26;
        let rw = panel_w - left_w - 50;
        let ry = py + 76;
        let rh = panel_h - 144;

        if let Some(camp) = sys.pic(PIC_CAMPAIGN_SCROLL) {
            tex.draw_res_rect(
                canvas,
                PIC_CAMPAIGN_SCROLL,
                0,
                camp,
                None,
                FRect::new(rx as f32, ry as f32, rw as f32, (rh / 2).max(200) as f32),
            )?;
        }

        let box_y = ry + (rh / 2).max(200) + 10;
        let box_h = (ry + rh - box_y).max(80);
        canvas.set_draw_color(Color::RGBA(28, 23, 16, 215));
        let _ = canvas.fill_rect(FRect::new(rx as f32, box_y as f32, rw as f32, box_h as f32));
        canvas.set_draw_color(Color::RGBA(138, 112, 64, 210));
        let _ = canvas.draw_rect(FRect::new(rx as f32, box_y as f32, rw as f32, box_h as f32));

        if let Some(m) = self.missions.get(self.selected_mission) {
            let hdr_font = sys
                .font("MenuButtonEnabled")
                .or_else(|| sys.font("PopupScroll"));
            let body_font = sys
                .font("ActiveShortBriefing")
                .or_else(|| sys.font("PopupScroll"));
            let mut cy = box_y + 10;
            if let Some(hf) = hdr_font {
                let hdr = fit_line(hf, &m.title, rw - 24);
                tr.draw_line(canvas, hf, &hdr, rx + 12, cy)?;
                cy += hf.height as i32 + 6;
            }
            if let Some(bf) = body_font {
                let sub = if !m.subtitle.is_empty() && m.subtitle != m.title {
                    format!("{} ({})\n{}", m.subtitle, m.stem, m.briefing_preview)
                } else {
                    format!("{}\n{}", m.stem, m.briefing_preview)
                };
                for line in wrap_text(bf, &sub, rw - 24).into_iter().take(6) {
                    if cy + bf.height as i32 > box_y + box_h - 8 {
                        break;
                    }
                    tr.draw_line(canvas, bf, &line, rx + 12, cy)?;
                    cy += bf.height as i32 + 3;
                }
            }
        }

        // Scroll arrows & action buttons
        for (i, b) in layout.buttons.iter().enumerate() {
            let state = btn_state(self.hover, self.pressed_btn, i, b);
            match b.action {
                BtnAction::ScrollMissionsUp => {
                    let _ = tex.draw_bttn(canvas, sys, BTN_SCROLL_UP, state, b.rect.x, b.rect.y)?;
                }
                BtnAction::ScrollMissionsDown => {
                    let _ = tex.draw_bttn(canvas, sys, BTN_SCROLL_DOWN, state, b.rect.x, b.rect.y)?;
                }
                _ => self.draw_single_button(canvas, tex, tr, sys, b, state)?,
            }
        }
        Ok(())
    }

    fn draw_buttons<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        buttons: &[BtnSpec],
    ) -> Result<()> {
        for (i, b) in buttons.iter().enumerate() {
            let state = btn_state(self.hover, self.pressed_btn, i, b);
            self.draw_single_button(canvas, tex, tr, sys, b, state)?;
        }
        Ok(())
    }

    fn draw_single_button<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        b: &BtnSpec,
        state: WidgetState,
    ) -> Result<()> {
        let _ = tex.draw_bttn_in_rect(canvas, sys, BTTN_MENU, state, b.rect)?;
        if b.selected {
            canvas.set_draw_color(Color::RGBA(246, 214, 102, 235));
            let _ = canvas.draw_rect(b.rect.to_frect());
        }
        let font = if !b.enabled {
            sys.font("MenuButtonDisabled")
                .or_else(|| sys.font("MenuButtonEnabled"))
        } else {
            sys.font("MenuButtonEnabled")
                .or_else(|| sys.font("MenuButtonDisabled"))
        };
        if let Some(f) = font {
            let fitted = fit_line(f, &b.label, b.rect.w - 18);
            draw_centered_in_rect(canvas, tr, f, &fitted, b.rect)?;
        }
        Ok(())
    }
}

/// One-line explanation of an Options entry, shown at the foot of the Options scroll while the
/// mouse is over it (playtest: the new options needed explaining).
fn option_help(target: OptionHelp) -> &'static str {
    match target {
        OptionHelp::Toggle(ToggleId::TransparentShadows) => {
            "Shadows darken the ground under them. Off: shadows are drawn solid."
        }
        OptionHelp::Toggle(ToggleId::AlphaFov) => {
            "Enemy vision cones are filled see-through. Off: only their outlines are drawn."
        }
        OptionHelp::Toggle(ToggleId::BackgroundAnimations) => {
            "Animate ambient scenery such as flowing rivers, water ripples and chimney smoke."
        }
        OptionHelp::Toggle(ToggleId::EffectAnimations) => {
            "Animate torches, candles, flames, butterflies and overhead status effects."
        }
        OptionHelp::Toggle(ToggleId::DisplayOutlines) => {
            "Show the outline of characters hidden behind walls, roofs and trees."
        }
        OptionHelp::Toggle(ToggleId::AutoContinueMelee) => {
            "After a sword blow, your hero keeps fighting the same enemy until you order otherwise."
        }
        OptionHelp::Toggle(ToggleId::HdBackgrounds) => {
            "Sharper backgrounds when zoomed in, from an upscaled pack you build with rhhdpack (see README)."
        }
        OptionHelp::Difficulty(Difficulty::Easy) => {
            "Easy: more of the spared soldiers join your band after a victory."
        }
        OptionHelp::Difficulty(Difficulty::Medium) => "Medium: the normal campaign balance.",
        OptionHelp::Difficulty(Difficulty::Hard) => {
            "Hard: every soldier you kill costs you more recruits after a victory."
        }
        OptionHelp::UiScale => {
            "Size of the HUD and menus. Auto keeps 1x up to 1440p (1.25x from 1600 px tall, 1.5x on 4K)."
        }
        OptionHelp::WideZoom => {
            "Far: zoom out to 0.4x (mouse wheel, +/-). Classic: stop at 0.75x like before. 0 resets the zoom."
        }
        OptionHelp::Cheats => {
            "Every cheat code as a button (only during a mission). The F11 console still works."
        }
        OptionHelp::Keys(KeySet::Wasd) => {
            "Modern keys: WASD moves the camera, E stands up, X deselects, Z saves a QuickAction."
        }
        OptionHelp::Keys(KeySet::Default1) => "Original keys: the game's first key set (keyset1.cfg).",
        OptionHelp::Keys(KeySet::Default2) => {
            "Original numpad keys: the game's second key set (keyset2.cfg)."
        }
        OptionHelp::Keys(KeySet::UserDefined) => {
            "Customize individual key bindings on top of any key set."
        }
        OptionHelp::Volume => "Drag the knob or click the end buttons to change the volume.",
        OptionHelp::CommentsVolume => {
            "Volume of character voice barks (guards, civilians and heroes)."
        }
        OptionHelp::CommentsFrequency => {
            "How often heroes speak comments: 0 = silent, 5 = combat/status, 9 = all clicks and orders."
        }
    }
}

/// Options entry under the mouse, for [`option_help`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptionHelp {
    Toggle(ToggleId),
    Difficulty(Difficulty),
    Cheats,
    UiScale,
    WideZoom,
    Keys(KeySet),
    Volume,
    CommentsVolume,
    CommentsFrequency,
}

fn btn_state(
    hover: Option<HoverTarget>,
    pressed: Option<usize>,
    idx: usize,
    b: &BtnSpec,
) -> WidgetState {
    if !b.enabled {
        WidgetState::Disabled
    } else if pressed == Some(idx) || b.selected {
        WidgetState::Pressed
    } else if hover == Some(HoverTarget::Button(idx)) {
        WidgetState::Hover
    } else {
        WidgetState::Normal
    }
}

fn play_sfx(audio: &mut Option<&mut Audio>, id: u32) {
    if let Some(a) = audio.as_deref_mut() {
        let _ = a.play_menu_sfx(id);
    }
}

fn keycode_to_profile_char(key: Keycode, keymod: Mod) -> Option<char> {
    let shift = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
    Some(match key {
        Keycode::A => if shift { 'A' } else { 'a' },
        Keycode::B => if shift { 'B' } else { 'b' },
        Keycode::C => if shift { 'C' } else { 'c' },
        Keycode::D => if shift { 'D' } else { 'd' },
        Keycode::E => if shift { 'E' } else { 'e' },
        Keycode::F => if shift { 'F' } else { 'f' },
        Keycode::G => if shift { 'G' } else { 'g' },
        Keycode::H => if shift { 'H' } else { 'h' },
        Keycode::I => if shift { 'I' } else { 'i' },
        Keycode::J => if shift { 'J' } else { 'j' },
        Keycode::K => if shift { 'K' } else { 'k' },
        Keycode::L => if shift { 'L' } else { 'l' },
        Keycode::M => if shift { 'M' } else { 'm' },
        Keycode::N => if shift { 'N' } else { 'n' },
        Keycode::O => if shift { 'O' } else { 'o' },
        Keycode::P => if shift { 'P' } else { 'p' },
        Keycode::Q => if shift { 'Q' } else { 'q' },
        Keycode::R => if shift { 'R' } else { 'r' },
        Keycode::S => if shift { 'S' } else { 's' },
        Keycode::T => if shift { 'T' } else { 't' },
        Keycode::U => if shift { 'U' } else { 'u' },
        Keycode::V => if shift { 'V' } else { 'v' },
        Keycode::W => if shift { 'W' } else { 'w' },
        Keycode::X => if shift { 'X' } else { 'x' },
        Keycode::Y => if shift { 'Y' } else { 'y' },
        Keycode::Z => if shift { 'Z' } else { 'z' },
        Keycode::_0 => '0',
        Keycode::_1 => '1',
        Keycode::_2 => '2',
        Keycode::_3 => '3',
        Keycode::_4 => '4',
        Keycode::_5 => '5',
        Keycode::_6 => '6',
        Keycode::_7 => '7',
        Keycode::_8 => '8',
        Keycode::_9 => '9',
        Keycode::Space => ' ',
        Keycode::Minus => if shift { '_' } else { '-' },
        Keycode::Period => '.',
        Keycode::Apostrophe => '\'',
        _ => return None,
    })
}

fn fit_line(font: &crate::formats::bfn::BitmapFont, s: &str, max_w: i32) -> String {
    if font.measure_line(s) <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    for ch in s.chars() {
        let mut next = out.clone();
        next.push(ch);
        next.push_str("..");
        if font.measure_line(&next) > max_w {
            out.push_str("..");
            return out;
        }
        out.push(ch);
    }
    out
}

/// Discover all `.rhm` missions in `DATA/Levels/` and pair them with `.red` titles/briefings.
pub fn discover_missions(gd: &GameData, sys: &TextSystem) -> Vec<MissionEntry> {
    let Some(dir) = gd.find(&["DATA", "Levels"]) else {
        return Vec::new();
    };
    let mut stems = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("rhm"))
                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
            {
                stems.push(stem.to_string());
            }
        }
    }
    stems.sort_by_key(|s| (mission_sort_key(s), s.clone()));
    stems
        .into_iter()
        .map(|stem| mission_entry_for_stem(&stem, sys))
        .collect()
}

fn mission_entry_for_stem(stem: &str, sys: &TextSystem) -> MissionEntry {
    let code = mission_to_red_code(stem).unwrap_or(stem);
    let rec = sys.briefing(code);
    let (title, subtitle, preview) = if let Some(b) = rec {
        let strs = sys.text_strings(b.title_text_id).unwrap_or(&[]);
        let s0 = strs.first().map(|s| s.trim()).unwrap_or("");
        let s1 = strs.get(1).map(|s| s.trim()).unwrap_or("");
        let s2 = strs.get(2).map(|s| s.trim()).unwrap_or("");
        let t = if !s0.is_empty() { s0 } else { stem }.to_string();
        let sub = s1.to_string();
        let p = if !s2.is_empty() {
            s2.to_string()
        } else {
            sys.text_strings(b.objectives.text_id)
                .and_then(|v| v.first())
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        (t, sub, p)
    } else {
        (pretty_stem(stem), String::new(), String::new())
    };
    MissionEntry {
        stem: stem.to_string(),
        code: code.to_string(),
        title,
        subtitle,
        briefing_preview: preview,
    }
}

fn pretty_stem(stem: &str) -> String {
    Path::new(stem)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(stem)
        .replace('_', " ")
}

fn mission_sort_key(stem: &str) -> (u8, String) {
    let u = stem.to_ascii_uppercase();
    let group = if u.starts_with("EMBTUT") {
        0
    } else if u.starts_with('H') {
        1
    } else if u.starts_with("EMB") {
        2
    } else if u.starts_with('S') && !u.starts_with("SHERWOOD") {
        3
    } else {
        4
    };
    (group, u)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::save::SaveHeader;

    /// UI size [eng]: auto stays 1x up to 1440p (playtest R42: 1.5x / 2x there was too big), grows
    /// to 1.25x / 1.5x only on very tall windows, and no choice shrinks the logical UI screen
    /// under the 800x600 layout minimum.
    #[test]
    fn ui_scale_factor_steps_and_respects_the_layout_minimum() {
        assert_eq!(UiScale::Auto.factor((1280, 720)), 1.0);
        assert_eq!(UiScale::Auto.factor((1920, 1080)), 1.0);
        assert_eq!(UiScale::Auto.factor((1920, 1200)), 1.0);
        assert_eq!(UiScale::Auto.factor((2560, 1440)), 1.0);
        assert_eq!(UiScale::Auto.factor((2560, 1600)), 1.25);
        assert_eq!(UiScale::Auto.factor((3840, 2160)), 1.5);
        assert_eq!(UiScale::X1_25.factor((1280, 720)), 1.0, "1024x576 logical would be under 800x600");
        assert_eq!(UiScale::X1_25.factor((1920, 1080)), 1.25);
        assert_eq!(UiScale::X2.factor((1280, 720)), 1.0, "640x360 logical would be under 800x600");
        assert_eq!(UiScale::X2.factor((1920, 1080)), 1.5);
        assert_eq!(UiScale::X1.factor((3840, 2160)), 1.0);
        for u in UiScale::ALL {
            assert_eq!(UiScale::from_config_str(u.config_str()), Some(u));
            for view in [(800, 600), (1366, 768), (1920, 1200), (3840, 2160)] {
                let f = u.factor(view);
                assert!(view.0 as f32 / f >= 800.0 && view.1 as f32 / f >= 600.0, "{u:?} {view:?}");
            }
        }
        assert_eq!(UiScale::X2.next(), UiScale::Auto);
    }

    fn sample_slot(slot: SaveSlot, occupied: bool) -> SaveSlotInfo {
        SaveSlotInfo {
            slot,
            error: None,
            header: occupied.then(|| SaveHeader {
                version: 1,
                mission_name: "H01_Lin_VL".to_string(),
                mission_title: "Lincoln".to_string(),
                timestamp_secs: 1_700_000_000,
                sim_tick: 50,
                in_campaign: true,
                difficulty: Difficulty::Medium,
            }),
        }
    }

    #[test]
    fn menu_window_events_keep_logical_size_and_cancel_presses() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut menu = Menu::new(&gd, &sys).unwrap();
        menu.open(MenuScreen::Options);
        menu.settings.ui_scale = UiScale::X2;
        let window = |win_event| Event::Window { timestamp: 0, window_id: 0, win_event };
        menu.handle_event(&window(sdl3::event::WindowEvent::Resized(1920, 1200)), &sys, None);
        assert_eq!(menu.last_view, (960, 600));
        menu.dragging_slider = Some(menu.layout(&sys).sliders[0].id);
        menu.pressed_btn = Some(0);
        menu.handle_event(&window(sdl3::event::WindowEvent::FocusLost), &sys, None);
        assert!(menu.dragging_slider.is_none() && menu.pressed_btn.is_none());
        menu.profile_modal = Some(ProfileModal::Delete { id: 1 });
        assert!(menu.is_capturing_input());
    }

    #[test]
    fn save_overwrite_and_delete_confirmation_flow() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut menu = Menu::new(&gd, &sys).unwrap();
        menu.set_view_size(1024, 768);
        menu.open_save_load(SaveLoadMode::Save);
        menu.save_slots = vec![
            sample_slot(SaveSlot::Quicksave, false),
            sample_slot(SaveSlot::Manual(1), true),
            sample_slot(SaveSlot::Manual(2), false),
        ];

        // Saving onto an empty slot (slot 2) acts immediately without confirmation.
        menu.selected_slot = 2;
        let act = menu.trigger_button(BtnAction::ConfirmSlotAction, None);
        assert_eq!(act, Some(UiAction::SaveSlot(SaveSlot::Manual(2))));
        assert!(!menu.pending_confirm());

        // Saving onto an occupied slot (slot 1) opens the overwrite confirmation modal (TEXT[33]).
        menu.open_save_load(SaveLoadMode::Save);
        menu.save_slots = vec![
            sample_slot(SaveSlot::Quicksave, false),
            sample_slot(SaveSlot::Manual(1), true),
            sample_slot(SaveSlot::Manual(2), false),
        ];
        menu.selected_slot = 1;
        assert_eq!(menu.trigger_button(BtnAction::ConfirmSlotAction, None), None);
        assert!(menu.pending_confirm());
        assert!(menu.is_capturing_input());
        assert_eq!(menu_text(&sys, 33).trim(), "Are you sure to want to overwrite this saved game ?");
        assert_eq!(menu_text(&sys, 32).trim(), "Are you sure to want to delete this saved game ?");

        // Cancelling with Escape/No keeps SaveLoad open and emits no SaveSlot.
        assert_eq!(menu.handle_key(Keycode::Escape, None), None);
        assert!(!menu.pending_confirm());
        assert_eq!(menu.screen, MenuScreen::SaveLoad);

        // Confirming overwrite with Return/Yes emits SaveSlot(Manual(1)).
        assert_eq!(menu.trigger_button(BtnAction::ConfirmSlotAction, None), None);
        assert!(menu.pending_confirm());
        assert!(menu.is_capturing_input());
        assert_eq!(menu.handle_key(Keycode::Return, None), Some(UiAction::SaveSlot(SaveSlot::Manual(1))));
        assert!(!menu.pending_confirm());

        // Deleting an occupied slot asks for confirmation and cancels cleanly on 'N'.
        menu.open_save_load(SaveLoadMode::Load);
        menu.save_slots = vec![
            sample_slot(SaveSlot::Quicksave, false),
            sample_slot(SaveSlot::Manual(1), true),
        ];
        menu.selected_slot = 1;
        assert_eq!(menu.trigger_button(BtnAction::DeleteSelectedSlot, None), None);
        assert!(menu.pending_confirm());
        assert!(menu.is_capturing_input());
        assert_eq!(menu.handle_key(Keycode::N, None), None);
        assert!(!menu.pending_confirm());
    }

    /// Review R33 L2: every Options widget (toggle hit rows, sliders, buttons) lies inside an
    /// 800x600 window without overlapping, and the help line stays on the scroll.
    #[test]
    fn options_fit_the_minimum_window() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut menu = Menu::new(&gd, &sys).unwrap();
        menu.set_view_size(800, 600);
        menu.open(MenuScreen::Options);
        let l = menu.layout(&sys);
        assert_eq!(l.sliders.len(), 5);
        assert_eq!(l.toggles.len(), 7);
        let font = sys.font("MenuButtonEnabled").unwrap();
        for b in &l.buttons {
            assert!(font.measure_line(&b.label) <= b.rect.w - 18, "clipped label {}", b.label);
        }
        let py = (600 - OPT_H) / 2;
        assert!(py >= 0 && py + OPT_HELP_Y + 30 <= 600);
        let rects: Vec<RectI> = l
            .sliders
            .iter()
            .map(|s| s.rect)
            .chain(l.toggles.iter().map(|t| RectI::new(t.rect.x + 41 - OPT_TOGGLE_COL_W, t.rect.y, OPT_TOGGLE_COL_W - 6, t.rect.h)))
            .chain(l.buttons.iter().map(|b| b.rect))
            .collect();
        for r in &rects {
            assert!(r.x >= 0 && r.y >= 0 && r.x + r.w <= 800 && r.y + r.h <= 600, "{r:?} off screen");
        }
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                let overlap = a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                assert!(!overlap, "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn profiles_movies_credits_and_shortcuts_flows() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut menu = Menu::new(&gd, &sys).unwrap();
        menu.set_view_size(1280, 720);

        // 1. Movies: Intro always unlocked; Outro locked until profile.progress_pct >= 100.
        menu.open(MenuScreen::Movies);
        assert_eq!(
            menu.trigger_button(BtnAction::PlayIntroMovie, None),
            Some(UiAction::PlayMovie("Intro".to_string()))
        );
        assert_eq!(menu.trigger_button(BtnAction::PlayOutroMovie, None), None);
        let mut completed = PlayerProfile::new(0, "Robin", 1);
        completed.progress_pct = 100;
        menu.set_profiles(vec![completed], 0);
        assert!(menu.outro_unlocked);
        assert_eq!(
            menu.trigger_button(BtnAction::PlayOutroMovie, None),
            Some(UiAction::PlayMovie("Outro".to_string()))
        );

        // 2. Credits: scrolls at 50 px/s and returns to Main on Escape.
        menu.open(MenuScreen::Credits);
        assert_eq!(menu.credits_scroll, 0.0);
        menu.update(2.0);
        assert!((menu.credits_scroll - 100.0).abs() < 1e-3);
        menu.handle_key(Keycode::Escape, None);
        assert_eq!(menu.screen, MenuScreen::Main);

        // 3. Profiles: New player modal captures typed name + difficulty and emits CreateProfile.
        menu.open(MenuScreen::Profiles);
        assert_eq!(menu.trigger_button(BtnAction::OpenNewProfile, None), None);
        assert!(menu.is_capturing_input());
        assert_eq!(
            menu.trigger_button(BtnAction::ProfileModalDifficulty(Difficulty::Hard), None),
            None
        );
        let ev = Event::TextInput {
            timestamp: 0,
            window_id: 0,
            text: "Will".to_string(),
        };
        assert_eq!(menu.handle_event(&ev, &sys, None), None);
        assert_eq!(
            menu.trigger_button(BtnAction::ProfileModalConfirm, None),
            Some(UiAction::CreateProfile {
                name: "Will".to_string(),
                difficulty: Difficulty::Hard,
            })
        );
        assert!(!menu.is_capturing_input());

        // 4. Shortcuts: rebind CrouchDown -> V, reject reserved key Home, commit with OK.
        menu.open(MenuScreen::Options);
        menu.open(MenuScreen::Shortcuts);
        let crouch_slot = BindAction::CrouchDown.slot();
        menu.shortcuts_listening = Some(crouch_slot);
        assert!(menu.is_capturing_input());
        let reserved_ev = Event::KeyDown {
            timestamp: 0,
            window_id: 0,
            keycode: Some(Keycode::Home),
            scancode: Some(Scancode::Home),
            keymod: Mod::NOMOD,
            repeat: false,
            which: 0,
            raw: 0,
        };
        assert_eq!(menu.handle_event(&reserved_ev, &sys, None), None);
        assert_eq!(menu.shortcuts_status.as_deref(), Some("Reserved!"));

        menu.shortcuts_listening = Some(crouch_slot);
        let bind_v = Event::KeyDown {
            timestamp: 1,
            window_id: 0,
            keycode: Some(Keycode::V),
            scancode: Some(Scancode::V),
            keymod: Mod::NOMOD,
            repeat: false,
            which: 0,
            raw: 0,
        };
        assert_eq!(menu.handle_event(&bind_v, &sys, None), None);
        assert_eq!(menu.shortcuts_key_set, KeySet::UserDefined);
        let act = menu.trigger_button(BtnAction::ConfirmShortcuts, None);
        assert!(matches!(act, Some(UiAction::UpdateSettings(s)) if s.key_set == KeySet::UserDefined && s.custom_keys[crouch_slot] == 0x2f));
        assert_eq!(menu.screen, MenuScreen::Options);

        // 5. Cancel after a rebind + preset switch leaks nothing into the settings.
        let before = menu.settings;
        menu.open(MenuScreen::Shortcuts);
        menu.shortcuts_listening = Some(crouch_slot);
        let bind_b = Event::KeyDown {
            timestamp: 2,
            window_id: 0,
            keycode: Some(Keycode::B),
            scancode: Some(Scancode::B),
            keymod: Mod::NOMOD,
            repeat: false,
            which: 0,
            raw: 0,
        };
        menu.handle_event(&bind_b, &sys, None);
        assert_eq!(menu.shortcuts_key_set, KeySet::UserDefined);
        menu.trigger_button(BtnAction::ShortcutPreset(KeySet::Default1), None);
        // Switching back to user-defined restores the in-progress edit.
        menu.trigger_button(BtnAction::ShortcutPreset(KeySet::UserDefined), None);
        assert_eq!(menu.shortcuts_keys[crouch_slot], 0x30);
        menu.trigger_button(BtnAction::ShortcutPreset(KeySet::Default1), None);
        menu.trigger_button(BtnAction::CancelShortcuts, None);
        assert_eq!(menu.settings.custom_keys, before.custom_keys, "Cancel leaked custom key edits");
        assert_eq!(menu.settings.key_set, before.key_set);
    }

    /// Options → Cheats [eng]: the texture filter row is gone, the Cheats button opens (only in a
    /// mission) a screen with one button per console code that emits `UiAction::RunCheat`.
    #[test]
    fn options_cheats_screen_lists_every_code() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut menu = Menu::with_screen(&gd, &sys, MenuScreen::Main).unwrap();
        menu.set_view_size(1024, 768);
        menu.open(MenuScreen::Options);
        let cheats_btn = |m: &Menu| m.layout(&sys).buttons.into_iter().find(|b| b.action == BtnAction::OpenCheats).unwrap();
        assert!(!cheats_btn(&menu).enabled, "no cheats from the main menu");
        assert!(menu.layout(&sys).buttons.iter().all(|b| b.label != "Nearest" && b.label != "Sharp 2x"));

        let mut menu = Menu::with_screen(&gd, &sys, MenuScreen::Pause).unwrap();
        menu.set_view_size(1024, 768);
        menu.open(MenuScreen::Options);
        menu.settings.fx_volume = 0.1; // an unconfirmed Options edit
        assert!(cheats_btn(&menu).enabled);
        assert_eq!(menu.trigger_button(BtnAction::OpenCheats, None), None);
        assert_eq!(menu.screen, MenuScreen::Cheats);
        menu.cheat_toggles = vec![(crate::ui::console::Cheat::Timeless, true)];
        let layout = menu.layout(&sys);
        let runs: Vec<_> = layout.buttons.iter().filter(|b| matches!(b.action, BtnAction::RunCheat(_))).collect();
        assert_eq!(runs.len(), crate::ui::console::CHEAT_INFO.len());
        assert!(runs.iter().any(|b| b.label == "TIMELESS: ON" && b.selected));
        assert!(runs.iter().any(|b| b.label == "PAM: OFF"));
        for b in &layout.buttons {
            assert!(b.rect.y + b.rect.h <= (768 + OPT_H) / 2, "{} inside the scroll", b.label);
        }
        assert_eq!(
            menu.trigger_button(BtnAction::RunCheat(crate::ui::console::Cheat::Unlock), None),
            Some(UiAction::RunCheat("UNLOCK".into()))
        );
        // Back keeps the Options draft (not re-saved as the Cancel target).
        assert_eq!(menu.trigger_button(BtnAction::CloseCheats, None), None);
        assert_eq!(menu.screen, MenuScreen::Options);
        assert_eq!(menu.return_screen, MenuScreen::Pause);
        assert!((menu.settings.fx_volume - 0.1).abs() < 1e-6);
        assert!((menu.saved_settings.fx_volume - 0.1).abs() > 1e-3);
    }
}
