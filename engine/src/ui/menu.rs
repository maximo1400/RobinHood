//! Menus: main, pause, options, mission select, saves, players, movies, credits, shortcuts, cheats.
//! Art from `DEFAULT.RES` and `Start.sxt`, labels from `Level.res TEXT 0xF443B`, sounds from `menu.fxg`.

use super::UiAction;
use super::assets::*;
use super::cheats::CHEAT_INFO;
use super::paint::{Rgba, Ui};
use crate::accessibility::ColorPalette;
use crate::audio::Audio;
use crate::formats::backdrop::{Image565, load_images};
use crate::formats::bfn::BitmapFont;
use crate::gamedata::GameData;
use crate::input::{BindAction, InputBindings, NUM_ACTIVE_KEYS, RebindOutcome, key_display_name};
use crate::save::{
    DEFAULT_PROFILE_NAME, MAX_PROFILE_NAME_LEN, MAX_PROFILES, PlayerProfile, SaveSlot, SaveSlotInfo, delete_slot,
    format_timestamp, list_slots, sanitize_profile_name,
};
use crate::text::{TextSystem, mission_to_red_code};
use anyhow::Result;
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::{Keycode, Mod, Scancode};
use sdl3::mouse::MouseButton;
use sdl3::render::{FPoint, RenderTarget};
use std::ops::Range;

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
    /// Every cheat code as a button, in a mission only **[eng]**.
    Cheats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaveLoadMode {
    #[default]
    Load,
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Difficulty {
    Easy,
    #[default]
    Medium,
    Hard,
}

impl Difficulty {
    fn label(self, sys: &TextSystem) -> &str {
        let (idx, english) = [(34, "Easy"), (35, "Medium"), (36, "Hard")][self as usize];
        label(sys, idx, english)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeySet {
    #[default]
    Wasd,
    Default1,
    Default2,
    UserDefined,
}

/// Size of the HUD and menus **[eng]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiScale {
    /// 1x up to 1440p; larger only on very tall windows.
    #[default]
    Auto,
    X1,
    X1_25,
    X1_5,
    X2,
}

impl UiScale {
    pub const ALL: [UiScale; 5] = [UiScale::Auto, UiScale::X1, UiScale::X1_25, UiScale::X1_5, UiScale::X2];

    /// UI magnification for a `view`-sized window: never so large that the logical UI screen drops
    /// under the 800x600 layout minimum, and one of the offered steps, which keep the pixel art sharp.
    pub fn factor(self, view: (u32, u32)) -> f32 {
        let want: f32 = match self {
            UiScale::Auto if view.1 >= 2000 => 1.5,
            UiScale::Auto if view.1 >= 1600 => 1.25,
            UiScale::Auto | UiScale::X1 => 1.0,
            UiScale::X1_25 => 1.25,
            UiScale::X1_5 => 1.5,
            UiScale::X2 => 2.0,
        };
        let room = (view.0 as f32 / 800.0).min(view.1 as f32 / 600.0);
        want.min([2.0, 1.5, 1.25].into_iter().find(|&s| room >= s).unwrap_or(1.0))
    }

    pub fn config_str(self) -> &'static str {
        ["auto", "1", "1.25", "1.5", "2"][self as usize]
    }

    pub fn from_config_str(s: &str) -> Option<UiScale> {
        Self::ALL.into_iter().find(|u| u.config_str() == s)
    }
}

/// Default comments frequency (`RHSoundConfig::ctor` `0x5b2138`) **[obs]**.
pub const DEFAULT_COMMENTS_FREQUENCY: u8 = 5;
/// Highest comments frequency (`RHMenuSound` `0x542d1b`) **[obs]**.
pub const MAX_COMMENTS_FREQUENCY: u8 = 9;
/// Credits speed in px/s (`0x52fcf7`: 1 px per 20 ms) **[obs]**.
const CREDITS_SCROLL_PX_PER_SEC: f32 = 50.0;
/// Credits step of the arrow keys and the wheel, in pixels.
const CREDITS_STEP: f32 = 48.0;

/// Size of the Cheats scroll: the original's `PIC 0xa2` is sliced to 592 px, which fits an 800x600
/// window. The offsets below count from its top **[eng: rows packed to fit]**.
const OPT_W: i32 = 520;
const OPT_H: i32 = 592;
const OPT_ACTIONS_Y: i32 = 482;
const OPT_HELP_Y: i32 = 524;
/// The Options screen: one tab per subject and one option per row, the label on the left and its
/// control in a column on the right **[eng: the original has a single sheet]**.
const TAB_SOUND: usize = 0;
const TAB_GRAPHICS: usize = 1;
const TAB_GAME: usize = 2;
const TAB_ACCESSIBILITY: usize = 3;
const TABS: usize = TAB_ACCESSIBILITY + 1;
const ROW_Y: i32 = 124;
const ROW_STEP: i32 = 35;
const ROW_H: i32 = 32;
/// Left edge and width of the controls.
const CONTROL_X: i32 = 272;
const CONTROL_W: i32 = 420;
const SLIDER_W: i32 = 330;
/// Volume step of the arrow keys.
const VOLUME_STEP: f32 = 0.05;
/// First row, row pitch and button width of the Cheats screen.
const CHEAT_ROW_Y: i32 = 72;
const CHEAT_ROW_STEP: i32 = 37;
const CHEAT_BTN_W: i32 = 150;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuSettings {
    pub fx_volume: f32,
    pub music_volume: f32,
    pub dialogue_volume: f32,
    /// Volume of the actors' barks (`RHSoundConfig+0x06`) **[obs]**.
    pub comments_volume: f32,
    /// How often heroes bark, `0..=9` (`RHSoundConfig+0x08`) **[obs]**.
    pub comments_frequency: u8,
    pub transparent_shadows: bool,
    pub stronger_shadows: bool,
    pub alpha_fov: bool,
    /// Animate the scenery (`RHGraphicConfig+0x00`) **[obs]**.
    pub background_animations: bool,
    /// Animate effects (`RHGraphicConfig+0x03`) **[obs]**.
    pub effect_animations: bool,
    pub display_outlines: bool,
    pub auto_continue_melee: bool,
    pub difficulty: Difficulty,
    pub key_set: KeySet,
    /// User-defined DirectInput scan codes (`RHPlayerProfile+0x3c`, `0` = unbound) **[obs]**.
    pub custom_keys: [u16; NUM_ACTIVE_KEYS],
    /// Zoom out to 0.4x instead of the classic 0.75x **[eng]**.
    pub wide_zoom: bool,
    pub ui_scale: UiScale,
    /// Use the player's upscaled backdrops (`rhhdpack`) when zoomed in **[eng]**.
    pub hd_backgrounds: bool,
    pub hd_characters: bool,
    /// Draw our repainted trees instead of the originals (`render::remade`) **[eng]**.
    pub remade_art: bool,
    /// Gameplay signal colour palette (standard or deuteranopia/protanopia-safe) **[eng]**.
    pub color_palette: ColorPalette,
    /// Show concise situational closed captions for spoken guard alerts and hero cues **[eng]**.
    pub voice_captions: bool,
    /// Press Display FOV (Alt) once to toggle enemy sight cones instead of holding it **[eng]**.
    pub fov_toggle: bool,
    /// Replace blinking HUD alerts, informer eyes and full-screen fades with steady cues **[eng]**.
    pub reduced_flashes: bool,
    /// Play with a gamepad (`input::gamepad`) **[eng]**.
    pub gamepad: bool,
    /// Gamepad cursor speed factor, `0.25..=3.0` **[eng]**.
    pub gamepad_cursor_speed: f32,
}

impl MenuSettings {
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
            stronger_shadows: false,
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
            hd_characters: false,
            remade_art: true,
            color_palette: ColorPalette::Standard,
            voice_captions: false,
            fov_toggle: false,
            reduced_flashes: false,
            gamepad: true,
            gamepad_cursor_speed: 1.0,
        }
    }
}

/// An option `T` on the Options screen: string index and English label, setting, help line.
struct OptionRow<T: 'static>(usize, &'static str, fn(&mut MenuSettings) -> &mut T, &'static str);

/// String index of labels the original does not have.
const NO_TEXT: usize = usize::MAX;
const VOLUME_HELP: &str = "Drag the knob or click the end buttons to change the volume.";
/// The volume sliders; one more slider sets the comments frequency.
const VOLUMES: [OptionRow<f32>; 4] = [
    OptionRow(56, "FX volume", |s| &mut s.fx_volume, VOLUME_HELP),
    OptionRow(58, "Music volume", |s| &mut s.music_volume, VOLUME_HELP),
    OptionRow(57, "Dialogue volume", |s| &mut s.dialogue_volume, VOLUME_HELP),
    OptionRow(
        59, "Comments volume", |s| &mut s.comments_volume, "Volume of character voice barks (guards, civilians and heroes).",
    ),
];
const FREQUENCY_HELP: &str = "How often heroes speak comments: 0 = silent, 5 = combat/status, 9 = all clicks and orders.";
/// The Graphics switches, then Game, then Accessibility.
const GRAPHICS_TOGGLES: usize = 8;
const GAME_TOGGLES_END: usize = 9;
/// The Game tab's gamepad switch, on row [`GAMEPAD_ROW`]; its cursor speed is the row below **[eng]**.
const GAMEPAD_TOGGLE: usize = GAME_TOGGLES_END + 2;
const GAMEPAD_ROW: usize = 5;
/// The repainted trees' switch: on the Game tab, the Graphics one is full.
const REMADE_TOGGLE: usize = GAMEPAD_TOGGLE + 1;
/// Gamepad cursor speed presets on the Game tab **[eng]**.
const CURSOR_SPEEDS: [(f32, &str); 4] = [(0.6, "Slow"), (1.0, "Normal"), (1.5, "Fast"), (2.2, "Faster")];
const TOGGLES: [OptionRow<bool>; 13] = [
    OptionRow(
        48, "Transparent shadows", |s| &mut s.transparent_shadows,
        "Shadows darken the ground under them. Off: shadows are drawn solid.",
    ),
    OptionRow(NO_TEXT, "Stronger shadows", |s| &mut s.stronger_shadows, "Increase the contrast of transparent shadows."),
    OptionRow(
        47, "Alpha field of vision", |s| &mut s.alpha_fov,
        "Enemy vision cones are filled see-through. Off: only their outlines are drawn.",
    ),
    OptionRow(
        168, "Display outlines", |s| &mut s.display_outlines,
        "Show the outline of characters hidden behind walls, roofs and trees.",
    ),
    OptionRow(
        NO_TEXT, "HD scenery and menus", |s| &mut s.hd_backgrounds,
        "Upscaled scenery when zoomed in, menus above UI size 1x, and cutscenes, from packs you build (see README).",
    ),
    OptionRow(
        NO_TEXT, "HD characters", |s| &mut s.hd_characters,
        "Use character packs built with rhhdpack when zoomed in. Missing poses use the original art.",
    ),
    OptionRow(
        50, "Background animations", |s| &mut s.background_animations,
        "Show flowing rivers, water ripples and chimney smoke. Off: they are left out.",
    ),
    OptionRow(
        49, "Effect animations", |s| &mut s.effect_animations,
        "Animate torches, candles, flames, butterflies and overhead status effects.",
    ),
    OptionRow(
        NO_TEXT, "Auto-continue melee", |s| &mut s.auto_continue_melee,
        "After a sword blow, your hero keeps fighting the same enemy until you order otherwise.",
    ),
    OptionRow(
        NO_TEXT, "Voice captions", |s| &mut s.voice_captions,
        "Show short captions for spoken guard alerts and hero cues (the game files have no bark transcripts).",
    ),
    OptionRow(
        NO_TEXT, "Reduced flashes", |s| &mut s.reduced_flashes,
        "Replace blinking HUD alerts, informer eyes and full-screen fades with steady indicators.",
    ),
    OptionRow(
        NO_TEXT, "Gamepad", |s| &mut s.gamepad,
        "Play with a controller: left stick cursor, A select, X or RT order, B cancel (see README). Off: pads are ignored.",
    ),
    OptionRow(
        NO_TEXT, "Repainted trees", |s| &mut s.remade_art,
        "Newly painted trees in Sherwood, and smooth instead of dotted leaves at the crossroads. Needs no HD packs.",
    ),
];

#[derive(Debug, Clone)]
pub struct MissionEntry {
    pub stem: String,
    pub title: String,
    pub subtitle: String,
    pub briefing_preview: String,
}

#[derive(Debug, Clone, PartialEq)]
enum BtnAction {
    Open(MenuScreen),
    /// [`Self::Open`] with the confirming sound.
    Go(MenuScreen),
    Do(UiAction),
    Set(MenuSettings),
    /// Show a tab of the Options screen.
    Tab(usize),
    Ask(Modal),
    /// Scroll the list by rows.
    Scroll(isize),
    RunCheat(&'static str),
    OpenSaves(SaveLoadMode),
    QuitMission,
    OkOptions,
    CancelOptions,
    StartSelectedMission,
    /// Load or save the selected slot.
    UseSlot,
    LeaveSaves,
    UseProfile,
    NewProfileDifficulty(Difficulty),
    Yes,
    No,
    ShortcutPreset(KeySet),
    Unbind,
    OkShortcuts,
    CancelShortcuts,
}
use BtnAction::*;

/// A question over the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Modal {
    DeleteSave(SaveSlot),
    Overwrite(SaveSlot),
    NewProfile { name: String, difficulty: Difficulty },
    RenameProfile { id: u32, name: String },
    DeleteProfile(u32),
}

impl Modal {
    fn size(&self) -> (i32, i32) {
        match self {
            Modal::NewProfile { .. } => (480, 280),
            Modal::RenameProfile { .. } => (460, 210),
            _ => (460, 180),
        }
    }

    /// The name being typed.
    fn name(&mut self) -> Option<&mut String> {
        match self {
            Modal::NewProfile { name, .. } | Modal::RenameProfile { name, .. } => Some(name),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Button(usize),
    Slider(usize),
    Toggle(usize),
    Row(usize),
    /// The name being typed.
    Field,
}

struct Btn {
    rect: RectI,
    label: String,
    action: BtnAction,
    enabled: bool,
    selected: bool,
    /// Help line on the Options screen.
    help: &'static str,
}

impl Btn {
    fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    fn selected(self, selected: bool) -> Self {
        Self { selected, ..self }
    }

    fn help(self, help: &'static str) -> Self {
        Self { help, ..self }
    }
}

fn btn(rect: RectI, label: impl Into<String>, action: BtnAction) -> Btn {
    Btn { rect, label: label.into(), action, enabled: true, selected: false, help: "" }
}

/// Where the widgets of a screen are.
#[derive(Default)]
struct Layout {
    buttons: Vec<Btn>,
    /// The [`VOLUMES`] and the comments frequency.
    sliders: Vec<RectI>,
    /// Rows of the [`TOGGLES`] in view, with their index.
    toggles: Vec<(usize, RectI)>,
    /// The visible rows of the list, with their index.
    rows: Vec<(usize, RectI)>,
    /// The name box of a [`Modal`].
    field: Option<RectI>,
}

#[derive(Debug, Clone, Copy, Default)]
struct List {
    selected: usize,
    scroll: usize,
}

// Index of the lists in `Menu::lists`.
const MISSIONS: usize = 0;
const SLOTS: usize = 1;
const PROFILES: usize = 2;
const KEYS: usize = 3;

#[derive(Default)]
pub struct Menu {
    pub screen: MenuScreen,
    pub return_screen: MenuScreen,
    pub settings: MenuSettings,
    saved_settings: MenuSettings,
    pub missions: Vec<MissionEntry>,
    has_campaign_progress: bool,
    /// Won to the end: nothing left to continue.
    campaign_over: bool,
    save_load_mode: SaveLoadMode,
    save_slots: Vec<SaveSlotInfo>,
    /// Never empty.
    profiles: Vec<PlayerProfile>,
    active_profile_id: u32,
    lists: [List; 4],
    modal: Option<Modal>,
    pub credits_scroll: f32,
    credits_max_scroll: f32,
    shortcuts_keys: [u16; NUM_ACTIVE_KEYS],
    shortcuts_key_set: KeySet,
    /// The user-defined set while the Shortcuts screen is open: presets keep edits here, and only
    /// `OK` copies it into the settings.
    shortcuts_custom_draft: [u16; NUM_ACTIVE_KEYS],
    shortcuts_listening: Option<usize>,
    shortcuts_status: Option<String>,
    start_backdrop: Option<Image565>,
    /// State of the toggle codes, set by the game each frame.
    pub cheat_toggles: Vec<(super::cheats::Cheat, bool)>,
    /// What the last code answered.
    pub cheat_status: Vec<String>,
    pub mouse_pos: (f32, f32),
    pub draw_cursor: bool,
    last_view: (i32, i32),
    hover: Option<Target>,
    options_tab: usize,
    /// Button held or slider dragged.
    pressed: Option<Target>,
    /// Sounds to play after the current event.
    sounds: Vec<MenuSfx>,
    /// The held slider has played its sound: a widget plays once per state (`0x5d5790`) **[bin]**.
    drag_sounded: bool,
}

impl Menu {
    pub fn new(gd: &GameData, sys: &TextSystem) -> Result<Self> {
        Self::with_screen(gd, sys, MenuScreen::Main)
    }

    pub fn with_screen(gd: &GameData, sys: &TextSystem, screen: MenuScreen) -> Result<Self> {
        let start = gd.find_lang(&["Interface", "Start.sxt"]);
        let start = start.or_else(|| gd.find(&["DATA", "Interface", "Start.sxt"]));
        Ok(Self {
            screen,
            missions: discover_missions(gd, sys),
            save_slots: list_slots(),
            profiles: vec![PlayerProfile::new(0, DEFAULT_PROFILE_NAME, 1)],
            credits_max_scroll: sys.pic(PIC_CREDITS_ROLL).map_or(0.0, |p| p.height as f32),
            shortcuts_keys: InputBindings::preset_diks(KeySet::Wasd),
            start_backdrop: start.and_then(|path| load_images(&path).ok()?.into_iter().next()),
            mouse_pos: (512.0, 384.0),
            draw_cursor: true,
            last_view: (1024, 768),
            ..Self::default()
        })
    }

    pub fn set_settings(&mut self, settings: MenuSettings) {
        self.settings = settings;
        self.saved_settings = settings;
    }

    pub fn set_campaign(&mut self, c: Option<&crate::campaign::Campaign>) {
        self.has_campaign_progress = c.is_some_and(|c| c.has_progress());
        self.campaign_over = c.is_some_and(|c| c.over());
    }

    pub fn set_profiles(&mut self, profiles: Vec<PlayerProfile>, active_id: u32) {
        self.profiles = profiles;
        if self.profiles.is_empty() {
            self.profiles.push(PlayerProfile::new(0, DEFAULT_PROFILE_NAME, 1));
        }
        self.active_profile_id = active_id;
        self.lists[PROFILES].selected = self.active_profile();
    }

    /// Index of the active profile, else the first.
    fn active_profile(&self) -> usize {
        self.profiles.iter().position(|p| p.id == self.active_profile_id).unwrap_or(0)
    }

    /// Modal prompts and key binding capture suppress global hotkeys.
    pub fn is_capturing_input(&self) -> bool {
        self.modal.is_some() || self.shortcuts_listening.is_some()
    }

    /// Run the credits (`0x52fcf7`).
    pub fn update(&mut self, dt: f64) {
        if self.screen == MenuScreen::Credits {
            self.scroll_credits(dt.max(0.0) as f32 * CREDITS_SCROLL_PX_PER_SEC);
        }
    }

    fn scroll_credits(&mut self, by: f32) {
        self.credits_scroll = (self.credits_scroll + by).clamp(0.0, self.credits_max_scroll);
    }

    pub fn refresh_save_slots(&mut self) {
        self.save_slots = list_slots();
        if self.lists[SLOTS].selected >= self.save_slots.len() {
            self.lists[SLOTS].selected = 0;
        }
    }

    fn has_any_save(&self) -> bool {
        self.save_slots.iter().any(SaveSlotInfo::occupied)
    }

    pub fn open(&mut self, screen: MenuScreen) {
        use MenuScreen::*;
        match screen {
            Options if !matches!(self.screen, Options | Shortcuts | Cheats) => {
                self.return_screen = self.screen;
                self.saved_settings = self.settings;
            }
            Main | Pause | SaveLoad => self.refresh_save_slots(),
            Credits => self.credits_scroll = 0.0,
            Cheats => self.cheat_status.clear(),
            Shortcuts => {
                self.shortcuts_key_set = self.settings.key_set;
                self.shortcuts_custom_draft = self.settings.custom_keys;
                self.load_shortcut_preset();
                self.lists[KEYS] = List::default();
            }
            _ => {}
        }
        self.screen = screen;
        self.hover = None;
        self.pressed = None;
        self.modal = None;
        self.shortcuts_listening = None;
        self.shortcuts_status = None;
    }

    fn load_shortcut_preset(&mut self) {
        let custom = self.shortcuts_key_set == KeySet::UserDefined && self.shortcuts_custom_draft.iter().any(|&k| k != 0);
        self.shortcuts_keys =
            if custom { self.shortcuts_custom_draft } else { InputBindings::preset_diks(self.shortcuts_key_set) };
    }

    /// Open the Options screen at a tab (sounds, graphics, game).
    pub fn open_options(&mut self, tab: usize) {
        self.open(MenuScreen::Options);
        self.options_tab = tab.min(TABS - 1);
    }

    pub fn open_save_load(&mut self, mode: SaveLoadMode) {
        if self.screen != MenuScreen::SaveLoad {
            self.return_screen = self.screen;
        }
        self.save_load_mode = mode;
        self.open(MenuScreen::SaveLoad);
        if mode == SaveLoadMode::Save && matches!(self.selected_slot().slot, SaveSlot::Quicksave | SaveSlot::Autosave) {
            self.lists[SLOTS].selected = self.save_slots.iter().position(|s| matches!(s.slot, SaveSlot::Manual(_))).unwrap_or(0);
        }
    }

    fn selected_slot(&self) -> &SaveSlotInfo {
        &self.save_slots[self.lists[SLOTS].selected]
    }

    pub fn set_view_size(&mut self, width: u32, height: u32) {
        self.last_view = (width.max(1) as i32, height.max(1) as i32);
    }

    pub fn handle_event(&mut self, event: &Event, sys: &TextSystem, audio: Option<&mut Audio>) -> Option<UiAction> {
        let action = self.event(event, sys);
        let sounds = std::mem::take(&mut self.sounds);
        if let Some(audio) = audio {
            for (group, child) in sounds {
                let _ = audio.play_menu_sfx(group, child);
            }
        }
        action
    }

    fn event(&mut self, event: &Event, sys: &TextSystem) -> Option<UiAction> {
        match *event {
            Event::Window { win_event: WindowEvent::Resized(w, h), .. } => {
                let view = (w.max(1) as u32, h.max(1) as u32);
                let scale = self.settings.ui_scale.factor(view);
                self.set_view_size((view.0 as f32 / scale).round() as u32, (view.1 as f32 / scale).round() as u32);
            }
            Event::Window { win_event: WindowEvent::FocusLost, .. } => {
                self.pressed = None;
                self.hover = None;
            }
            Event::TextInput { ref text, .. } => {
                if let Some(name) = self.modal.as_mut().and_then(Modal::name) {
                    let room = MAX_PROFILE_NAME_LEN.saturating_sub(name.chars().count());
                    name.extend(text.chars().filter(|ch| !ch.is_control()).take(room));
                }
            }
            Event::KeyDown { keycode, scancode, keymod, repeat: false, .. } => {
                if let Some(slot) = self.shortcuts_listening {
                    self.bind_shortcut(slot, scancode?, sys);
                } else if self.modal.is_some() {
                    return self.modal_key(keycode?, keymod);
                } else if self.screen == MenuScreen::Options && keycode != Some(Keycode::Escape) {
                    return self.options_key(keycode?, sys);
                } else {
                    return self.handle_key(keycode?);
                }
            }
            Event::KeyDown { keycode: Some(key @ (Keycode::Left | Keycode::Right)), repeat: true, .. }
                if self.screen == MenuScreen::Options && matches!(self.hover, Some(Target::Slider(_))) =>
            {
                return self.options_key(key, sys);
            }
            Event::MouseWheel { y, .. } if y != 0.0 => match self.screen {
                MenuScreen::Credits => self.scroll_credits(if y > 0.0 { -CREDITS_STEP } else { CREDITS_STEP }),
                MenuScreen::MissionSelect | MenuScreen::Shortcuts if self.shortcuts_listening.is_none() => {
                    return self.trigger(Scroll(if y > 0.0 { -2 } else { 2 }));
                }
                _ => {}
            },
            Event::MouseMotion { x, y, .. } => {
                self.mouse_pos = (x, y);
                if let Some(Target::Slider(i)) = self.pressed {
                    return self.drag_slider(i, sys);
                }
                let prev = self.hover;
                self.hover = self.hit_test(sys);
                if let Some(target) = self.hover.filter(|_| self.hover != prev) {
                    self.sounds.extend(self.hover_sound(target, sys));
                }
            }
            Event::MouseButtonDown { mouse_btn: MouseButton::Right, x, y, .. } => {
                self.mouse_pos = (x, y);
                if self.screen == MenuScreen::Shortcuts
                    && let Some(Target::Row(idx)) = self.hit_test(sys)
                {
                    self.lists[KEYS].selected = idx;
                    self.trigger(Unbind);
                    self.shortcuts_status = Some(label(sys, 233, "Empty!").into());
                }
            }
            Event::MouseButtonDown { mouse_btn: MouseButton::Left, x, y, clicks, .. } => {
                self.mouse_pos = (x, y);
                if self.screen == MenuScreen::Credits {
                    return self.trigger(Go(MenuScreen::Main));
                }
                self.shortcuts_listening = None;
                self.hover = self.hit_test(sys);
                match self.hover? {
                    hit @ Target::Button(i) => self.pressed = self.layout(sys).buttons[i].enabled.then_some(hit),
                    hit @ Target::Slider(i) => {
                        self.pressed = Some(hit);
                        self.drag_sounded = false;
                        return self.drag_slider(i, sys);
                    }
                    Target::Toggle(i) => return self.flip(i),
                    Target::Row(idx) => {
                        let (list, ..) = self.list()?;
                        self.lists[list].selected = idx;
                        if list == KEYS {
                            self.sounds.push(SFX_LIST_PICK);
                            self.listen();
                            return None;
                        }
                        let used = match list {
                            SLOTS if clicks >= 2 && self.save_load_mode == SaveLoadMode::Load => Some(UseSlot),
                            PROFILES if clicks >= 2 => Some(UseProfile),
                            _ => None,
                        };
                        let Some(used) = used else {
                            self.sounds.push(SFX_LIST_PICK);
                            return None;
                        };
                        let action = self.trigger(used);
                        self.sounds = vec![SFX_LIST_USE];
                        return action;
                    }
                    Target::Field => {}
                }
            }
            Event::MouseButtonUp { mouse_btn: MouseButton::Left, x, y, .. } => {
                self.mouse_pos = (x, y);
                self.hover = self.hit_test(sys);
                match self.pressed.take()? {
                    Target::Slider(_) => {
                        self.sounds.push(SFX_SLIDER_RELEASE);
                        return Some(UiAction::UpdateSettings(self.settings));
                    }
                    hit @ Target::Button(i) if self.hover == Some(hit) => {
                        let button = self.layout(sys).buttons.swap_remove(i);
                        return button.enabled.then(|| self.trigger(button.action)).flatten();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }

    fn flip(&mut self, toggle: usize) -> Option<UiAction> {
        let on = TOGGLES[toggle].2(&mut self.settings);
        *on = !*on;
        self.trigger(Set(self.settings))
    }

    /// The Options screen by keyboard **[eng]**: Tab shows the next tab, the arrows move between the
    /// widgets and change a slider, Enter or Space uses the widget; Enter with none picked is OK.
    fn options_key(&mut self, key: Keycode, sys: &TextSystem) -> Option<UiAction> {
        let l = self.layout(sys);
        match key {
            Keycode::Tab => return self.trigger(Tab((self.options_tab + 1) % TABS)),
            Keycode::Return | Keycode::KpEnter | Keycode::Space => match self.hover {
                Some(Target::Button(i)) => {
                    let b = l.buttons.into_iter().nth(i)?;
                    return b.enabled.then(|| self.trigger(b.action)).flatten();
                }
                Some(Target::Toggle(i)) => return self.flip(i),
                None if key != Keycode::Space => return self.trigger(OkOptions),
                _ => {}
            },
            Keycode::Left | Keycode::Right if matches!(self.hover, Some(Target::Slider(_))) => {
                let Some(Target::Slider(i)) = self.hover else { return None };
                let up = key == Keycode::Right;
                let before = self.settings;
                match VOLUMES.get(i) {
                    Some(volume) => {
                        let v = volume.2(&mut self.settings);
                        let steps = (*v / VOLUME_STEP).round() + if up { 1.0 } else { -1.0 };
                        *v = (steps * VOLUME_STEP).clamp(0.0, 1.0);
                    }
                    None => {
                        let f = &mut self.settings.comments_frequency;
                        *f = if up { (*f + 1).min(MAX_COMMENTS_FREQUENCY) } else { f.saturating_sub(1) };
                    }
                }
                if self.settings != before {
                    self.sounds.push(SFX_SLIDER_MOVE);
                }
                return Some(UiAction::UpdateSettings(self.settings));
            }
            Keycode::Up | Keycode::Down | Keycode::Left | Keycode::Right => {
                let buttons = l.buttons.iter().enumerate().filter(|(_, b)| b.enabled);
                let spots: Vec<(Target, RectI)> = l.sliders.iter().enumerate().map(|(i, &r)| (Target::Slider(i), r))
                    .chain(l.toggles.iter().map(|&(i, r)| (Target::Toggle(i), r)))
                    .chain(buttons.map(|(i, b)| (Target::Button(i), b.rect)))
                    .collect();
                let mid = |r: RectI| (r.x + r.w / 2, r.y + r.h / 2);
                let next = match spots.iter().find(|s| Some(s.0) == self.hover) {
                    // First the widgets of the tab, from its top.
                    None => spots.iter().filter(|s| s.1.y >= self.panel().y + ROW_Y).min_by_key(|s| (s.1.y, s.1.x)),
                    Some(&(_, from)) => {
                        let (x, y) = mid(from);
                        spots.iter().filter(|s| {
                            let same_row = s.1.y < from.y + from.h && from.y < s.1.y + s.1.h;
                            match key {
                                Keycode::Up => !same_row && mid(s.1).1 < y,
                                Keycode::Down => !same_row && mid(s.1).1 > y,
                                Keycode::Left => same_row && mid(s.1).0 < x,
                                _ => same_row && mid(s.1).0 > x,
                            }
                        }).min_by_key(|s| {
                            let (dx, dy) = ((mid(s.1).0 - x).abs(), (mid(s.1).1 - y).abs());
                            if matches!(key, Keycode::Up | Keycode::Down) { (dy, dx) } else { (dx, dy) }
                        })
                    }
                };
                if let Some(&(target, _)) = next {
                    self.hover = Some(target);
                    self.sounds.extend(self.hover_sound(target, sys));
                }
            }
            _ => {}
        }
        None
    }

    /// Set slider `i` from the pointer.
    fn drag_slider(&mut self, i: usize, sys: &TextSystem) -> Option<UiAction> {
        const PAD: f32 = 16.0;
        let r = *self.layout(sys).sliders.get(i)?;
        let span = (r.w as f32 - PAD * 2.0).max(1.0);
        let v = ((self.mouse_pos.0 - (r.x as f32 + PAD)) / span).clamp(0.0, 1.0);
        let before = self.settings;
        match VOLUMES.get(i) {
            Some(volume) => *volume.2(&mut self.settings) = v,
            None => self.settings.comments_frequency = (v * MAX_COMMENTS_FREQUENCY as f32).round() as u8,
        }
        if self.settings != before && !self.drag_sounded {
            self.drag_sounded = true;
            self.sounds.push(SFX_SLIDER_MOVE);
        }
        Some(UiAction::UpdateSettings(self.settings))
    }

    /// Whether a question waits for yes or no.
    pub fn pending_confirm(&self) -> bool {
        self.modal.clone().is_some_and(|mut m| m.name().is_none())
    }

    fn listen(&mut self) {
        self.shortcuts_listening = Some(self.lists[KEYS].selected);
        self.shortcuts_status = Some("Press a key to bind (Esc to cancel)".into());
    }

    fn bind_shortcut(&mut self, slot: usize, key: Scancode, sys: &TextSystem) {
        self.shortcuts_listening = None;
        self.shortcuts_status = None;
        if key == Scancode::Escape {
            return;
        }
        match InputBindings::rebind_slot(&mut self.shortcuts_keys, slot, key) {
            RebindOutcome::Bound { cleared_slot } => {
                self.shortcuts_key_set = KeySet::UserDefined;
                self.shortcuts_status = cleared_slot.and_then(BindAction::from_slot).map(|act| {
                    format!("{}: {}", label(sys, act.text_index(), "action"), label(sys, 233, "Empty!"))
                });
                self.sounds.push(SFX_LIST_USE);
            }
            RebindOutcome::Reserved => self.shortcuts_status = Some(label(sys, 234, "Reserved!").into()),
            RebindOutcome::Unsupported => self.shortcuts_status = Some("Key not supported".into()),
        }
    }

    fn modal_key(&mut self, key: Keycode, keymod: Mod) -> Option<UiAction> {
        let name = self.modal.as_mut()?.name();
        match (key, name) {
            (Keycode::Return | Keycode::KpEnter, _) | (Keycode::Y, None) => return self.trigger(Yes),
            (Keycode::Escape, _) | (Keycode::N, None) => return self.trigger(No),
            (Keycode::Backspace, Some(name)) => {
                name.pop();
            }
            (_, Some(name)) if name.chars().count() < MAX_PROFILE_NAME_LEN => name.push(typed_char(key, keymod)?),
            _ => return None,
        }
        None
    }

    fn handle_key(&mut self, key: Keycode) -> Option<UiAction> {
        use MenuScreen::*;
        let enter = matches!(key, Keycode::Return | Keycode::KpEnter);
        match (self.screen, key) {
            (Pause, Keycode::Escape) => return self.trigger(Do(UiAction::ResumeGame)),
            (Options, Keycode::Escape) => {
                self.sounds.push(SFX_BUTTON_CLICK);
                return self.cancel_options();
            }
            (Cheats, Keycode::Escape) => return self.trigger(Go(Options)),
            (MissionSelect, Keycode::Escape) => {
                self.screen = Main;
                self.sounds.push(SFX_BUTTON_CLICK);
            }
            (MissionSelect, Keycode::Return) => return self.trigger(StartSelectedMission),
            (SaveLoad, Keycode::Escape) => return self.trigger(LeaveSaves),
            (SaveLoad, Keycode::Return) => return self.trigger(UseSlot),
            (Profiles, _) if enter => return self.trigger(UseProfile),
            (Profiles | Movies | Credits, Keycode::Escape) | (Credits, Keycode::Space) => return self.trigger(Go(Main)),
            (Movies | Credits, _) if enter => return self.trigger(Go(Main)),
            (Credits, Keycode::Up) => self.scroll_credits(-CREDITS_STEP),
            (Credits, Keycode::Down) => self.scroll_credits(CREDITS_STEP),
            (Shortcuts, Keycode::Escape) => return self.trigger(CancelShortcuts),
            (Shortcuts, _) if enter => {
                self.sounds.push(SFX_LIST_PICK);
                self.listen();
            }
            (_, Keycode::Up | Keycode::Down) => {
                let (list, len, visible) = self.list()?;
                let List { selected, scroll } = &mut self.lists[list];
                let next = if key == Keycode::Up { selected.checked_sub(1)? } else { *selected + 1 };
                if next < len {
                    *selected = next;
                    *scroll = (*scroll).min(next).max((next + 1).saturating_sub(visible));
                    self.sounds.push(SFX_LIST_PICK);
                }
            }
            _ => {}
        }
        None
    }

    /// The list of this screen: its index, length and number of rows in view.
    fn list(&self) -> Option<(usize, usize, usize)> {
        Some(match self.screen {
            MenuScreen::MissionSelect => (MISSIONS, self.missions.len(), 10),
            MenuScreen::SaveLoad => (SLOTS, self.save_slots.len(), usize::MAX),
            MenuScreen::Profiles => (PROFILES, self.profiles.len(), usize::MAX),
            MenuScreen::Shortcuts => (KEYS, NUM_ACTIVE_KEYS, ((self.panel().h - 256) / 39).clamp(1, 10) as usize),
            _ => return None,
        })
    }

    fn cancel_options(&mut self) -> Option<UiAction> {
        self.settings = self.saved_settings;
        self.screen = self.return_screen;
        self.pressed = None;
        self.hover = None;
        Some(UiAction::UpdateSettings(self.settings))
    }

    /// Run a button, with its sound.
    fn trigger(&mut self, action: BtnAction) -> Option<UiAction> {
        let overwrite = self.save_load_mode == SaveLoadMode::Save
            && action == UseSlot
            && self.selected_slot().occupied();
        self.sounds.extend(match action {
            UseSlot if self.save_load_mode == SaveLoadMode::Load && self.selected_slot().header.is_none() => None,
            // List scrolling sends codes 0xd / 0xc, which no widget maps to a sound.
            Scroll(_) => None,
            _ => Some(SFX_BUTTON_CLICK),
        });
        match action {
            Open(screen) | Go(screen) => self.open(screen),
            Do(action) => return Some(action),
            Set(settings) => {
                self.settings = settings;
                return Some(UiAction::UpdateSettings(settings));
            }
            Ask(modal) => self.modal = Some(modal),
            Scroll(by) => {
                let (list, len, visible) = self.list()?;
                let scroll = &mut self.lists[list].scroll;
                *scroll = scroll.saturating_add_signed(by).min(len.saturating_sub(visible));
            }
            RunCheat(code) => return Some(UiAction::RunCheat(code.into())),
            OpenSaves(mode) => self.open_save_load(mode),
            QuitMission => {
                self.open(MenuScreen::Main);
                return Some(UiAction::QuitToMainMenu);
            }
            Tab(i) => {
                self.options_tab = i;
                self.pressed = None;
                // The tab under the pointer keeps the hover (it does not sound again); the controls below change.
                self.hover = self.hover.filter(|&t| matches!(t, Target::Button(b) if b < TABS));
            }
            OkOptions => {
                self.saved_settings = self.settings;
                return self.cancel_options();
            }
            CancelOptions => return self.cancel_options(),
            StartSelectedMission => {
                let mission = self.missions.get(self.lists[MISSIONS].selected)?;
                return Some(UiAction::StartMission(mission.stem.clone()));
            }
            UseSlot => {
                let SaveSlotInfo { slot, ref header, .. } = *self.selected_slot();
                if self.save_load_mode == SaveLoadMode::Load {
                    return header.is_some().then_some(UiAction::LoadSlot(slot));
                }
                // The engine's own slot **[eng]**.
                if slot == SaveSlot::Autosave {
                    return None;
                }
                if overwrite {
                    self.modal = Some(Modal::Overwrite(slot));
                } else {
                    self.screen = self.return_screen;
                    return Some(UiAction::SaveSlot(slot));
                }
            }
            LeaveSaves => self.screen = self.return_screen,
            UseProfile => {
                let id = self.profiles[self.lists[PROFILES].selected].id;
                self.active_profile_id = id;
                self.open(MenuScreen::Main);
                return Some(UiAction::SelectProfile(id));
            }
            NewProfileDifficulty(d) => {
                if let Some(Modal::NewProfile { difficulty, .. }) = &mut self.modal {
                    *difficulty = d;
                }
            }
            Yes => return Some(match self.modal.take()? {
                Modal::DeleteSave(slot) => {
                    let _ = delete_slot(slot);
                    self.refresh_save_slots();
                    return None;
                }
                Modal::Overwrite(slot) => {
                    self.screen = self.return_screen;
                    UiAction::SaveSlot(slot)
                }
                Modal::NewProfile { name, difficulty } => {
                    UiAction::CreateProfile { name: sanitize_profile_name(&name), difficulty }
                }
                Modal::RenameProfile { id, name } => UiAction::RenameProfile { id, name: sanitize_profile_name(&name) },
                Modal::DeleteProfile(id) => UiAction::DeleteProfile(id),
            }),
            No => self.modal = None,
            ShortcutPreset(key_set) => {
                self.shortcuts_listening = None;
                self.shortcuts_status = None;
                // Keep the edits when another set is chosen (`0x54054d`, `0x54059d`).
                if self.shortcuts_key_set == KeySet::UserDefined {
                    self.shortcuts_custom_draft = self.shortcuts_keys;
                }
                self.shortcuts_key_set = key_set;
                self.load_shortcut_preset();
            }
            Unbind => {
                self.shortcuts_listening = None;
                self.shortcuts_keys[self.lists[KEYS].selected] = 0;
                self.shortcuts_key_set = KeySet::UserDefined;
                self.shortcuts_status = None;
            }
            OkShortcuts => {
                self.shortcuts_listening = None;
                self.settings.key_set = self.shortcuts_key_set;
                if self.shortcuts_key_set == KeySet::UserDefined {
                    self.shortcuts_custom_draft = self.shortcuts_keys;
                }
                self.settings.custom_keys = self.shortcuts_custom_draft;
                self.screen = MenuScreen::Options;
                return Some(UiAction::UpdateSettings(self.settings));
            }
            CancelShortcuts => {
                self.shortcuts_listening = None;
                self.screen = MenuScreen::Options;
            }
        }
        None
    }

    /// The widget under the pointer.
    fn hit_test(&self, sys: &TextSystem) -> Option<Target> {
        let l = self.layout(sys);
        let hit = |r: &RectI| r.contains(self.mouse_pos.0, self.mouse_pos.1);
        let button = l.buttons.iter().position(|b| hit(&b.rect)).map(Target::Button);
        button
            .or_else(|| l.sliders.iter().position(hit).map(Target::Slider))
            .or_else(|| l.toggles.iter().find(|(_, r)| hit(r)).map(|&(i, _)| Target::Toggle(i)))
            .or_else(|| l.rows.iter().find(|(_, r)| hit(r)).map(|&(i, _)| Target::Row(i)))
            .or_else(|| l.field.filter(hit).map(|_| Target::Field))
    }

    /// The sound of the pointer or keyboard coming on `target`. A disabled button and the list's scroll arrows are
    /// silent.
    fn hover_sound(&self, target: Target, sys: &TextSystem) -> Option<MenuSfx> {
        match target {
            Target::Button(i) => {
                let button = self.layout(sys).buttons.into_iter().nth(i)?;
                (button.enabled && !matches!(button.action, Scroll(_))).then_some(SFX_BUTTON_HOVER)
            }
            Target::Toggle(_) => Some(SFX_BUTTON_HOVER),
            Target::Slider(_) => Some(SFX_SLIDER_MOVE),
            Target::Row(_) => Some(SFX_LIST_PICK),
            Target::Field => Some(SFX_FIELD_HOVER),
        }
    }

    /// The name box of the modal `m`.
    fn name_field(m: RectI) -> RectI {
        RectI::new(m.x + 28, m.y + 84, m.w - 56, 36)
    }

    fn view(&self) -> RectI {
        RectI::new(0, 0, self.last_view.0, self.last_view.1)
    }

    /// The scroll or box the screen is on.
    fn panel(&self) -> RectI {
        let view = self.view();
        let (w, h) = match self.screen {
            MenuScreen::Options => return view.centre((view.w - 64).min(736), (view.h - 24).min(571)),
            MenuScreen::Cheats => {
                let r = view.centre(OPT_W, OPT_H);
                return RectI { y: r.y.max(0), ..r };
            }
            MenuScreen::Pause => return view.centre(496, 463),
            MenuScreen::MissionSelect => (960, 640),
            MenuScreen::SaveLoad => (760, 560),
            MenuScreen::Profiles => (820, 560),
            MenuScreen::Movies => (680, 380),
            MenuScreen::Shortcuts => (780, 620),
            MenuScreen::Main | MenuScreen::Credits => return view,
        };
        view.centre((view.w - 64).min(w), (view.h - 64).min(h))
    }

    /// Left and right part of the panel: the list and the details of its selected row.
    fn columns(&self) -> (RectI, RectI) {
        let p = self.panel();
        if self.screen == MenuScreen::MissionSelect {
            let left = p.w * 46 / 100;
            let y = p.y + 76;
            (RectI::new(p.x + 24, y, left - 42, p.h - 144), RectI::new(p.x + left + 26, y, p.w - left - 50, p.h - 144))
        } else {
            let left = p.w * 52 / 100;
            let y = p.y + 76;
            (RectI::new(p.x + 24, y, left - 32, p.h - 144), RectI::new(p.x + left + 16, y, p.w - left - 40, p.h - 150))
        }
    }

    fn layout(&self, sys: &TextSystem) -> Layout {
        let p = self.panel();
        let text = |idx, english| label(sys, idx, english);
        let (ok, cancel, back) = (text(15, "OK"), text(16, "Cancel"), text(17, "Back"));
        let footer = p.y + p.h - 56;
        // `n` cells of `r`'s size beside each other, centred in `outer`.
        let centred = |outer: RectI, n: i32, r: RectI, gap: i32| RectI { x: outer.x + (outer.w - (r.w * n + gap * (n - 1))) / 2, ..r };
        let across = |r: RectI, gap: i32| (0..).map(move |i| r.at(i * (r.w + gap), 0));
        let below = |r: RectI, gap: i32| (0..).map(move |i| r.at(0, i * (r.h + gap)));
        let mut l = Layout::default();
        let rows = |range: Range<usize>, r, gap| range.zip(below(r, gap)).collect();

        if let Some(modal) = &self.modal {
            let (w, h) = modal.size();
            let m = self.view().centre(w, h);
            let asks_name = !self.pending_confirm();
            l.field = asks_name.then(|| Self::name_field(m));
            if let Modal::NewProfile { difficulty, .. } = modal {
                let cells = across(centred(m, 3, RectI::new(0, m.y + 166, 126, 34), 12), 12);
                l.buttons.extend(cells.zip([Difficulty::Easy, Difficulty::Medium, Difficulty::Hard]).map(|(r, d)| {
                    btn(r, d.label(sys), NewProfileDifficulty(d)).selected(*difficulty == d)
                }));
            }
            let labels = if asks_name { [ok, cancel] } else { [text(330, "Yes"), text(331, "No")] };
            let y = m.y + m.h - 38 - if asks_name { 18 } else { 20 };
            let cells = across(centred(m, 2, RectI::new(0, y, 152, 38), 24), 24);
            l.buttons.extend(cells.zip(labels.into_iter().zip([Yes, No])).map(|(r, (label, action))| btn(r, label, action)));
            return l;
        }

        match self.screen {
            MenuScreen::Main => {
                let can_play = !self.missions.is_empty();
                let select = btn(p, text(297, "Select mission"), Open(MenuScreen::MissionSelect)).enabled(can_play);
                let play = |label| btn(p, label, Do(UiAction::PlayCampaign)).enabled(can_play);
                let mut left = if self.has_campaign_progress {
                    vec![play(text(9, "Continue")).enabled(can_play && !self.campaign_over), btn(p, "New game", Do(UiAction::NewCampaign)).enabled(can_play)]
                } else {
                    vec![play(text(0, "Play!"))]
                };
                left.extend([
                    select,
                    btn(p, text(10, "Load"), OpenSaves(SaveLoadMode::Load)).enabled(self.has_any_save()),
                    btn(p, text(4, "Exit to windows"), Do(UiAction::QuitGame)),
                ]);
                let right = vec![
                    btn(p, text(1, "Select player"), Open(MenuScreen::Profiles)),
                    btn(p, text(12, "Options"), Open(MenuScreen::Options)),
                    btn(p, text(2, "Show movies"), Open(MenuScreen::Movies)),
                    btn(p, text(3, "Credits"), Open(MenuScreen::Credits)),
                ];
                let first = centred(p, 2, RectI::new(0, (p.h as f32 * 0.54).round() as i32, 216, 36), 16);
                for (top, column) in across(first, 16).zip([left, right]) {
                    l.buttons.extend(below(top, 8).zip(column).map(|(rect, b)| Btn { rect, ..b }));
                }
            }
            MenuScreen::Pause => {
                let buttons = [
                    btn(p, text(9, "Continue"), Do(UiAction::ResumeGame)),
                    btn(p, text(10, "Load"), OpenSaves(SaveLoadMode::Load)).enabled(self.has_any_save()),
                    btn(p, text(11, "Save"), OpenSaves(SaveLoadMode::Save)),
                    btn(p, text(12, "Options"), Open(MenuScreen::Options)),
                    btn(p, text(13, "Restart"), Do(UiAction::RestartMission)),
                    btn(p, text(14, "Quit"), QuitMission),
                ];
                let first = RectI::new(p.x + 138, p.y + 96, 220, 39);
                l.buttons.extend(below(first, 12).zip(buttons).map(|(rect, b)| Btn { rect, ..b }));
            }
            MenuScreen::Options => {
                let s = self.settings;
                let tabs = [text(19, "Sounds"), text(18, "Graphics"), "Game", "Accessibility"];
                let first = centred(p, TABS as i32, RectI::new(0, p.y + 72, 164, 34), 10);
                l.buttons.extend(across(first, 10).zip(tabs).enumerate().map(|(i, (r, name))| {
                    btn(r, name, Tab(i)).selected(self.options_tab == i)
                }));
                let row = |i: usize| option_row(p, i);
                let control = |i: usize| RectI { x: p.x + CONTROL_X, w: CONTROL_W, ..row(i) };
                // `n` equal buttons over the control column.
                let cells = |i, n: i32| across(RectI { w: (CONTROL_W - 8 * (n - 1)) / n, ..control(i) }, 8);
                match self.options_tab {
                    TAB_SOUND => {
                        l.sliders = (0..=VOLUMES.len())
                            .map(|i| RectI { y: control(i).y + 3, w: SLIDER_W, h: 26, ..control(i) })
                            .collect();
                    }
                    TAB_GRAPHICS => {
                        l.toggles = (0..GRAPHICS_TOGGLES).map(|i| (i, row(i))).collect();
                        l.buttons.extend(cells(GRAPHICS_TOGGLES, UiScale::ALL.len() as i32).zip(UiScale::ALL).map(|(r, size)| {
                            let name = if size == UiScale::Auto { "Auto".into() } else { format!("{}x", size.config_str()) };
                            btn(r, name, Set(MenuSettings { ui_scale: size, ..s })).selected(s.ui_scale == size).help(
                                "Size of the HUD and menus. Auto keeps 1x up to 1440p (1.25x from 1600 px tall, 1.5x on 4K).",
                            )
                        }));
                        let zooms = [
                            (true, "Far", "Far: zoom out to 0.4x (mouse wheel, +/-). 0 resets the zoom."),
                            (false, "Classic", "Classic: stop zooming out at 0.75x, like the original. 0 resets the zoom."),
                        ];
                        l.buttons.extend(cells(GRAPHICS_TOGGLES + 1, 2).zip(zooms).map(|(r, (far, name, help))| {
                            btn(r, name, Set(MenuSettings { wide_zoom: far, ..s })).selected(s.wide_zoom == far).help(help)
                        }));
                    }
                    TAB_GAME => {
                        let difficulties = [
                            (Difficulty::Easy, "Easy: more of the spared soldiers join your band after a victory."),
                            (Difficulty::Medium, "Medium: the normal campaign balance."),
                            (Difficulty::Hard, "Hard: every soldier you kill costs you more recruits after a victory."),
                        ];
                        l.buttons.extend(cells(0, 3).zip(difficulties).map(|(r, (d, help))| {
                            let set = Set(MenuSettings { difficulty: d, ..s });
                            btn(r, d.label(sys), set).selected(s.difficulty == d).help(help)
                        }));
                        l.toggles = vec![(GRAPHICS_TOGGLES, row(1)), (GAMEPAD_TOGGLE, row(GAMEPAD_ROW)), (REMADE_TOGGLE, row(GAMEPAD_ROW + 2))];
                        let key_sets = [
                            (KeySet::Wasd, "Modern", "Modern keys: WASD moves the camera, E stands up, X deselects, Z saves a QuickAction."),
                            (KeySet::Default1, "Original", "Original keys: the game's first key set (keyset1.cfg)."),
                            (KeySet::Default2, "Numpad", "Original numpad keys: the game's second key set (keyset2.cfg)."),
                        ];
                        l.buttons.extend(cells(2, 3).zip(key_sets).map(|(r, (k, label, help))| {
                            btn(r, label, Set(MenuSettings { key_set: k, ..s })).selected(s.key_set == k).help(help)
                        }));
                        l.buttons.extend([
                            btn(control(3), text(20, "Shortcuts"), Open(MenuScreen::Shortcuts))
                                .selected(s.key_set == KeySet::UserDefined)
                                .help("Customize individual key bindings on top of any key set."),
                            btn(control(4), "Cheats...", Go(MenuScreen::Cheats))
                                .enabled(self.return_screen == MenuScreen::Pause)
                                .help("Every cheat code as a button (only during a mission)."),
                        ]);
                        let nearest = CURSOR_SPEEDS
                            .iter()
                            .map(|&(v, _)| v)
                            .min_by(|a, b| (a - s.gamepad_cursor_speed).abs().total_cmp(&(b - s.gamepad_cursor_speed).abs()));
                        l.buttons.extend(cells(GAMEPAD_ROW + 1, CURSOR_SPEEDS.len() as i32).zip(CURSOR_SPEEDS).map(|(r, (v, name))| {
                            btn(r, name, Set(MenuSettings { gamepad_cursor_speed: v, ..s }))
                                .selected(nearest == Some(v))
                                .enabled(s.gamepad)
                                .help("How fast the left stick moves the gamepad cursor (L3 toggles a slow, precise mode).")
                        }));
                    }
                    _ => {
                        let palettes = [
                            (
                                ColorPalette::Standard,
                                "Standard",
                                "Standard gameplay colours for sight cones, overlays, blips, rings and cursors.",
                            ),
                            (
                                ColorPalette::ColorBlind,
                                "Colour-blind safe",
                                "Blue/orange/yellow palette with extra shapes for deuteranopia and protanopia.",
                            ),
                        ];
                        l.buttons.extend(cells(0, 2).zip(palettes).map(|(r, (p, name, help))| {
                            btn(r, name, Set(MenuSettings { color_palette: p, ..s })).selected(s.color_palette == p).help(help)
                        }));
                        let fov_modes = [
                            (false, "Hold", "Hold the enemy field-of-vision key (Alt) to show sight cones."),
                            (true, "Toggle", "Press the enemy field-of-vision key (Alt) once to toggle sight cones on or off."),
                        ];
                        l.buttons.extend(cells(2, 2).zip(fov_modes).map(|(r, (toggle, name, help))| {
                            btn(r, name, Set(MenuSettings { fov_toggle: toggle, ..s })).selected(s.fov_toggle == toggle).help(help)
                        }));
                        l.toggles = vec![(GAME_TOGGLES_END, row(1)), (GAME_TOGGLES_END + 1, row(3))];
                    }
                }
                let first = centred(p, 2, RectI::new(0, footer, 166, 39), 16);
                l.buttons.extend(across(first, 16).zip([(ok, OkOptions), (cancel, CancelOptions)]).map(|(r, (name, action))| {
                    btn(r, name, action)
                }));
            }
            MenuScreen::MissionSelect => {
                let (list, detail) = self.columns();
                let scroll = self.lists[MISSIONS].scroll;
                let end = (scroll + (list.h / 44).clamp(1, 11) as usize).min(self.missions.len());
                l.rows = rows(scroll..end, RectI { h: 38, ..list }, 6);
                let up = RectI::new(list.x + list.w + 8, list.y, 26, 26);
                l.buttons.extend([
                    btn(up, "", Scroll(-3)).enabled(scroll > 0),
                    btn(up.at(0, list.h - 26), "", Scroll(3)).enabled(end < self.missions.len()),
                    btn(
                        RectI::new(detail.x, footer, (detail.w - 14).min(238), 39), text(323, "Play this mission"),
                        StartSelectedMission,
                    )
                    .enabled(!self.missions.is_empty()),
                    btn(RectI::new(p.x + p.w - 190, footer, 166, 39), back, Go(MenuScreen::Main)),
                ]);
            }
            MenuScreen::SaveLoad => {
                l.rows = rows(0..self.save_slots.len(), RectI::new(p.x + 28, p.y + 76, p.w - 56, 38), 6);
                l.rows.retain(|(_, r)| r.y + r.h <= footer - 12);
                let slot = self.selected_slot();
                let (label, usable) = match self.save_load_mode {
                    SaveLoadMode::Load => (text(10, "Load"), slot.header.is_some()),
                    SaveLoadMode::Save => (text(11, "Save"), true),
                };
                l.buttons.extend([
                    btn(RectI::new(p.x + 28, footer, 176, 39), label, UseSlot).enabled(usable),
                    btn(RectI::new(p.x + 216, footer, 160, 39), text(8, "Delete"), Ask(Modal::DeleteSave(slot.slot)))
                        .enabled(slot.occupied()),
                    btn(RectI::new(p.x + p.w - 194, footer, 166, 39), back, LeaveSaves),
                ]);
            }
            MenuScreen::Profiles => {
                let (list, _) = self.columns();
                l.rows = rows(0..self.profiles.len().min(MAX_PROFILES), RectI { h: 36, ..list }, 5);
                l.rows.retain(|(_, r)| r.y + r.h <= footer - 12);
                let PlayerProfile { id, ref name, .. } = self.profiles[self.lists[PROFILES].selected];
                let new = Modal::NewProfile { name: String::new(), difficulty: Difficulty::Medium };
                let buttons = [
                    btn(p, text(5, "Select"), UseProfile),
                    btn(p, text(6, "New"), Ask(new)).enabled(self.profiles.len() < MAX_PROFILES),
                    btn(p, text(7, "Rename"), Ask(Modal::RenameProfile { id, name: name.clone() })),
                    btn(p, text(8, "Delete"), Ask(Modal::DeleteProfile(id))).enabled(self.profiles.len() > 1),
                    btn(p, back, Go(MenuScreen::Main)),
                ];
                let first = centred(p, 5, RectI::new(0, footer, 136, 39), 12);
                l.buttons.extend(across(first, 12).zip(buttons).map(|(rect, b)| Btn { rect, ..b }));
            }
            MenuScreen::Movies => {
                let first = centred(p, 2, RectI::new(0, p.y + 104, 264, 134), 36);
                let outro = self.profiles[self.active_profile()].outro_unlocked();
                l.buttons.extend(across(first, 36).zip([("Intro", true), ("Outro", outro)]).map(|(r, (name, on))| {
                    btn(r, name, Do(UiAction::PlayMovie(name.into()))).enabled(on)
                }));
                l.buttons.push(btn(RectI::new(p.x + (p.w - 180) / 2, footer - 2, 180, 39), ok, Go(MenuScreen::Main)));
            }
            MenuScreen::Cheats => {
                let cells = below(RectI::new(p.x + 52, p.y + CHEAT_ROW_Y, CHEAT_BTN_W, 34), CHEAT_ROW_STEP - 34);
                l.buttons.extend(cells.zip(&CHEAT_INFO).map(|(r, info)| {
                    let state = self.cheat_toggles.iter().find(|t| t.0 == info.cheat).map(|t| t.1);
                    let on = state.or(info.cheat.is_toggle().then_some(false));
                    let state = on.map_or("", |on| if on { ": ON" } else { ": OFF" });
                    btn(r, format!("{}{state}", info.code), RunCheat(info.code)).selected(on == Some(true))
                }));
                l.buttons.push(btn(
                    RectI::new(p.x + (p.w - 132) / 2, p.y + OPT_ACTIONS_Y, 132, 39), ok, Go(MenuScreen::Options),
                ));
            }
            // A click anywhere ends them (`FUN_0052f540`).
            MenuScreen::Credits => {}
            MenuScreen::Shortcuts => {
                let presets = [
                    (KeySet::Wasd, "Modern"),
                    (KeySet::Default1, text(21, "Default 1")),
                    (KeySet::Default2, text(22, "Default 2")),
                    (KeySet::UserDefined, text(23, "User defined")),
                ];
                let cells = across(centred(p, 4, RectI::new(0, p.y + 72, 166, 34), 10), 10);
                l.buttons.extend(cells.zip(presets).map(|(r, (key_set, label))| {
                    btn(r, label, ShortcutPreset(key_set)).selected(self.shortcuts_key_set == key_set)
                }));
                let scroll = self.lists[KEYS].scroll;
                let end = (scroll + self.list().map_or(0, |l| l.2)).min(NUM_ACTIVE_KEYS);
                let row = RectI::new(p.x + 28, p.y + 118, p.w - 92, 34);
                l.rows = rows(scroll..end, row, 5);
                let up = RectI::new(row.x + row.w + 10, row.y, 26, 26);
                l.buttons.extend([
                    btn(up, "", Scroll(-3)).enabled(scroll > 0),
                    btn(up.at(0, p.h - 256 - 26), "", Scroll(3)).enabled(end < NUM_ACTIVE_KEYS),
                ]);
                let first = centred(p, 3, RectI::new(0, footer, 166, 39), 16);
                let buttons = [(ok, OkShortcuts), ("Unbind", Unbind), (cancel, CancelShortcuts)];
                l.buttons.extend(across(first, 16).zip(buttons).map(|(r, (label, action))| btn(r, label, action)));
            }
        }
        l
    }

    pub fn draw<T: RenderTarget>(&mut self, ui: &mut Ui<T>, tick: u64) -> Result<()> {
        self.last_view = ui.view();
        let sys = ui.sys;
        let l = self.layout(sys);
        let p = self.panel();
        self.draw_background(ui)?;

        // Title with its offset and height, and the offset of the line under it.
        let title = |idx, english| label(sys, idx, english).to_string();
        let save_title = || if self.save_load_mode == SaveLoadMode::Load { title(10, "Load") } else { title(11, "Save") };
        let (title, dy, h, line) = match self.screen {
            MenuScreen::Main | MenuScreen::Credits => (String::new(), 0, 0, 0),
            MenuScreen::Pause => ("Pause".into(), 30, 40, 76),
            MenuScreen::Options => (title(27, "Options"), 12, 38, 56),
            MenuScreen::Cheats => ("Cheats".into(), 20, 38, 60),
            MenuScreen::MissionSelect => (format!("{} ({})", title(297, "Select mission"), self.missions.len()), 14, 40, 60),
            MenuScreen::SaveLoad => (save_title(), 14, 40, 60),
            MenuScreen::Profiles => (title(1, "Select player"), 14, 40, 60),
            MenuScreen::Movies => (title(2, "Show movies"), 16, 40, 64),
            MenuScreen::Shortcuts => (title(20, "Shortcuts"), 12, 38, 56),
        };
        match self.screen {
            MenuScreen::Main | MenuScreen::Credits => {}
            MenuScreen::Pause => ui.pic(PIC_PAUSE_SCROLL, p.x, p.y)?,
            MenuScreen::Cheats => ui.parchment((ui.view().0 - 496) / 2, p.y, OPT_H)?,
            screen => {
                let alpha = match screen {
                    MenuScreen::MissionSelect => 228,
                    MenuScreen::Shortcuts => 236,
                    _ => 232,
                };
                ui.panel(p, (20, 16, 11, alpha), (154, 126, 72, 235))?;
                ui.frame(p.shrink(3), (82, 66, 38, 220))?;
            }
        }
        if !title.is_empty() {
            ui.centered(sys.font("MissionTitle"), &title, RectI { y: p.y + dy, h, ..p })?;
            ui.pic(PIC_DIVIDER, (ui.view().0 - 422) / 2, p.y + line)?;
        }

        for &(i, r) in &l.rows {
            self.draw_row(ui, i, r)?;
        }
        match self.screen {
            MenuScreen::Main => self.draw_profile_strip(ui)?,
            MenuScreen::Options => self.draw_options(ui, &l)?,
            MenuScreen::MissionSelect => self.draw_mission(ui)?,
            MenuScreen::Profiles => self.draw_profile(ui)?,
            MenuScreen::Credits => {
                let width = sys.pic(PIC_CREDITS_ROLL).map_or(0, |p| p.width as i32);
                ui.tall_pic(PIC_CREDITS_ROLL, (p.w - width) / 2, p.h - self.credits_scroll.round() as i32)?;
                let (font, hint) = (sys.font("ActiveShortBriefing"), "Click or press Esc to return");
                ui.text(font, hint, p.w - font.measure_line(hint) - 16, p.h - font.height as i32 - 10)?;
            }
            MenuScreen::Shortcuts => {
                let font = sys.font("ActiveShortBriefing");
                let y = p.y + p.h;
                for (i, text) in [
                    "V + right click queues an order. Double left click empty ground to deselect.",
                    "Drag ground with a group for a line. Shift + drag selects a box.",
                    "Heal: click a portrait. Shield: press again to lower. Finish off: Ctrl + right click.",
                ].into_iter().enumerate() {
                    ui.centered(font, text, RectI { y: y - 141 + 18 * i as i32, h: 18, ..p })?;
                }
                let status = self.shortcuts_status.as_deref();
                let status = status.unwrap_or("Click an action and press a key to rebind (right-click to unbind).");
                ui.centered(font, &fit_line(font, status, p.w - 56), RectI { y: y - 86, h: 24, ..p })?;
            }
            MenuScreen::Cheats => {
                let font = sys.font("PopupScroll");
                for (b, info) in l.buttons.iter().zip(&CHEAT_INFO) {
                    let text = if info.cheat.is_engine() { format!("{} (engine extra)", info.help) } else { info.help.into() };
                    let x = b.rect.x + CHEAT_BTN_W + 14;
                    ui.text(font, &fit_line(font, &text, p.x + p.w - 50 - x), x, b.rect.y + 9)?;
                }
                let hint = "Click a cheat to use it now.";
                let status = self.cheat_status.join("  ");
                draw_foot(ui, if status.is_empty() { hint } else { &status }, p, 120)?;
            }
            _ => {}
        }
        if let Some(modal) = &self.modal {
            self.draw_modal(ui, modal.clone(), tick)?;
        }

        for (i, b) in l.buttons.iter().enumerate() {
            self.draw_button(ui, i, b)?;
        }
        if self.draw_cursor && self.screen != MenuScreen::Credits {
            let id = if self.hover.is_some() { CUR_HOVER_UI } else { CUR_DEFAULT };
            ui.cursor(id, self.mouse_pos.0.round() as i32, self.mouse_pos.1.round() as i32, tick)?;
        }
        Ok(())
    }

    fn draw_background<T: RenderTarget>(&self, ui: &mut Ui<T>) -> Result<()> {
        use MenuScreen::*;
        let view = self.view();
        // A picture of `w` x `h` in the middle, scaled to the height `to`.
        let scaled = |w, h, to: i32| view.centre((to as f32 * (w as f32 / h as f32)).round() as i32, to);
        let in_view = view.h.min((view.w as f32 * 0.75).round() as i32);
        let start = self.start_backdrop.as_ref();
        match self.screen {
            Main => {
                ui.canvas.set_draw_color((8, 8, 6));
                ui.canvas.clear();
                start.map_or(Ok(()), |s| ui.image565("start.sxt", s, scaled(s.width, s.height, in_view)))
            }
            Credits => {
                ui.canvas.set_draw_color((0, 0, 0));
                ui.canvas.clear();
                let Some(bg) = ui.sys.pic(PIC_MAIN_SPLASH) else { return Ok(()) };
                ui.image(PIC_MAIN_SPLASH, 0, bg, scaled(bg.width.into(), bg.height.into(), in_view))
            }
            Pause => ui.fill(view, (6, 5, 4, 155)),
            Options | SaveLoad | Shortcuts if self.return_screen == Pause => ui.fill(view, (6, 5, 4, 165)),
            Cheats => ui.fill(view, (6, 5, 4, 165)),
            _ => {
                ui.canvas.set_draw_color((12, 15, 10));
                ui.canvas.clear();
                if let Some(s) = start {
                    ui.image565("start.sxt", s, scaled(s.width, s.height, view.h))?;
                    ui.fill(view, (10, 12, 8, 165))?;
                }
                let Some(column) = ui.sys.pic(PIC_MENU_COLUMN) else { return Ok(()) };
                ui.image(PIC_MENU_COLUMN, 0, column, view)
            }
        }
    }

    /// Row `i` of the screen's list.
    fn draw_row<T: RenderTarget>(&self, ui: &mut Ui<T>, i: usize, r: RectI) -> Result<()> {
        let sys = ui.sys;
        let Some((list, ..)) = self.list() else { return Ok(()) };
        let listening = list == KEYS && self.shortcuts_listening == Some(i);
        let selected = i == self.lists[list].selected;
        let hovered = self.hover == Some(Target::Row(i));
        // The text at the left, the space kept free beside it, and the text at the right.
        let (text, margin, right) = match list {
            MISSIONS => (format!("{}. {}", i + 1, self.missions[i].title), 22, String::new()),
            SLOTS => (slot_label(&self.save_slots[i]), 24, String::new()),
            PROFILES => {
                let p = &self.profiles[i];
                let marker = if p.id == self.active_profile_id { "* " } else { "" };
                (format!("{marker}{} ({}%)", p.name, p.progress_pct), 22, String::new())
            }
            _ => {
                let action = BindAction::from_slot(i).map_or("", |a| label(sys, a.text_index(), a.config_key()));
                let key = if listening { "[ Press a key... ]".into() } else { key_display_name(self.shortcuts_keys[i], sys) };
                (action.into(), 190, key)
            }
        };
        let art = if listening || selected { 2 } else { hovered as u8 };
        if let Some((slot, img)) = sys.default_res.get(NPTF_BAR).and_then(|e| slot_for_rdo_index(e, art)) {
            ui.image(NPTF_BAR, slot, img, r)?;
        }
        if listening {
            ui.frame(r, (255, 228, 110, 255))?;
        } else if selected {
            ui.frame(r, (246, 212, 98, if list == KEYS { 230 } else { 240 }))?;
        } else if hovered {
            ui.frame(r, (175, 146, 86, 190))?;
        }
        let font = sys.font(if listening || selected { "MenuButtonEnabled" } else { "ActiveShortBriefing" });
        let y = r.y + (r.h - font.height as i32) / 2;
        ui.text(font, &fit_line(font, &text, r.w - margin), r.x + 12, y)?;
        ui.text(font, &right, r.x + r.w - font.measure_line(&right) - 14, y).map(drop)
    }

    /// The active profile at the foot of the main menu (`RHMenuMain` `0x52f180..0x52f372`).
    fn draw_profile_strip<T: RenderTarget>(&self, ui: &mut Ui<T>) -> Result<()> {
        let sys = ui.sys;
        let view = self.view();
        let p = &self.profiles[self.active_profile()];
        let w = (view.w - 48).min(660);
        let r = RectI::new((view.w - w) / 2, view.h - 48, w, 34);
        ui.panel(r, (18, 14, 10, 205), (154, 126, 72, 210))?;
        let [_, money, score, _, progress, ..] = profile_lines(p, sys);
        let summary = format!("{}  |  {}  |  {progress}  |  {money}  |  {score}", p.name, profile_difficulty(p, sys));
        let font = sys.font("ActiveShortBriefing");
        ui.centered(font, &fit_line(font, &summary, w - 20), r)
    }

    /// Details of the highlighted profile.
    fn draw_profile<T: RenderTarget>(&self, ui: &mut Ui<T>) -> Result<()> {
        let sys = ui.sys;
        let (_, r) = self.columns();
        ui.panel(r, (28, 23, 16, 215), (138, 112, 64, 210))?;
        let p = &self.profiles[self.lists[PROFILES].selected];
        let (head, body) = (sys.font("MenuButtonEnabled"), sys.font("ActiveShortBriefing"));
        ui.text(head, &fit_line(head, &p.name, r.w - 24), r.x + 14, r.y + 16)?;
        let mut y = r.y + 16 + head.height as i32 + 12;
        for line in profile_lines(p, sys) {
            ui.text(body, &fit_line(body, &line, r.w - 24), r.x + 14, y)?;
            y += body.height as i32 + 8;
        }
        Ok(())
    }

    /// The question over the screen; the profile ones are `RHMenuNewPlayer` (`0x537a00`).
    fn draw_modal<T: RenderTarget>(&self, ui: &mut Ui<T>, mut modal: Modal, tick: u64) -> Result<()> {
        let sys = ui.sys;
        let (w, h) = modal.size();
        let m = self.view().centre(w, h);
        ui.fill(self.view(), (0, 0, 0, if self.screen == MenuScreen::SaveLoad { 150 } else { 160 }))?;
        ui.panel(m, (26, 21, 14, 245), (198, 162, 86, 245))?;
        let (strong, body) = (sys.font("MenuButtonEnabled"), sys.font("ActiveShortBriefing"));
        let is_new = matches!(modal, Modal::NewProfile { .. });
        if let Some(name) = modal.name() {
            let title = if is_new { label(sys, 30, "New player") } else { label(sys, 7, "Rename") };
            ui.centered(sys.font("MissionTitle"), title, m.at(0, 14).with_h(34))?;
            ui.text(body, label(sys, 61, "Name"), m.x + 28, m.y + 60)?;
            let field = Self::name_field(m);
            ui.panel(field, (16, 13, 9, 245), (246, 212, 98, 240))?;
            let caret = if (tick / 12).is_multiple_of(2) { "_" } else { "" };
            let shown = if name.is_empty() { label(sys, 62, "Anonymous") } else { name };
            let font = sys.font("EditField");
            let y = field.y + (field.h - font.height as i32) / 2;
            ui.text(font, &fit_line(font, &format!("{shown}{caret}"), field.w - 16), field.x + 10, y)?;
            if is_new {
                ui.text(body, label(sys, 67, "Difficulty level"), m.x + 28, m.y + 138)?;
            }
            return Ok(());
        }
        let (question, dy) = match modal {
            Modal::DeleteSave(_) => (label(sys, 32, "Are you sure you want to delete this saved game ?"), 26),
            Modal::Overwrite(_) => (label(sys, 33, "Are you sure you want to overwrite this saved game ?"), 26),
            _ => (label(sys, 254, "Do you want to erase this Player Profile?"), 28),
        };
        for (line, y) in ui.wrap(strong, question, m.w - 40, None).iter().take(3).zip((m.y + dy..).step_by(strong.height as usize + 4)) {
            ui.centered_at(strong, line, m, y)?;
        }
        Ok(())
    }

    fn draw_options<T: RenderTarget>(&self, ui: &mut Ui<T>, l: &Layout) -> Result<()> {
        let sys = ui.sys;
        let p = self.panel();
        let font = sys.font("ActiveShortBriefing");
        let mut settings = self.settings;
        let pointed = |r: RectI| r.contains(self.mouse_pos.0, self.mouse_pos.1);
        let text_y = |r: RectI| r.y + (r.h - font.height as i32) / 2;
        // The help of the picked option, or of the row under the pointer.
        let mut help = match self.hover {
            Some(Target::Button(i)) => l.buttons.get(i).map_or("", |b| b.help),
            _ => "",
        };
        // Label of row `i` on its band, lit while its option is picked.
        let row = |ui: &mut Ui<T>, i: usize, name: &str, lit: bool| -> Result<RectI> {
            let r = option_row(p, i);
            ui.fill(r, if lit { (126, 100, 52, 150) } else { (74, 60, 38, 110) })?;
            ui.text(font, &fit_line(font, name, CONTROL_X - 48), r.x + 12, text_y(r))?;
            Ok(r)
        };

        for (i, &r) in l.sliders.iter().enumerate() {
            let target = Some(Target::Slider(i));
            let lit = self.pressed == target || self.hover == target;
            let (idx, english, value, shown, text) = match VOLUMES.get(i) {
                Some(&OptionRow(idx, english, volume, text)) => {
                    let v = *volume(&mut settings);
                    (idx, english, v, format!("{:.0}%", v * 100.0), text)
                }
                None => {
                    let steps = settings.comments_frequency.min(MAX_COMMENTS_FREQUENCY);
                    let share = steps as f32 / MAX_COMMENTS_FREQUENCY as f32;
                    (60, "Comments frequency", share, format!("{steps} / {MAX_COMMENTS_FREQUENCY}"), FREQUENCY_HELP)
                }
            };
            let lit = lit || self.hover.is_none() && pointed(option_row(p, i));
            let band = row(ui, i, label(sys, idx, english), lit)?;
            ui.slider(r, value, lit)?;
            ui.text(font, &shown, band.x + band.w - 12 - font.measure_line(&shown), text_y(band))?;
            if lit || help.is_empty() && pointed(band) {
                help = text;
            }
        }
        for &(i, r) in &l.toggles {
            let OptionRow(idx, english, value, text) = &TOGGLES[i];
            let (on, lit) = (*value(&mut settings), self.hover == Some(Target::Toggle(i)));
            row(ui, ((r.y - p.y - ROW_Y) / ROW_STEP) as usize, label(sys, *idx, english), lit)?;
            // The original wax seal is taller than one row: a plain box **[eng]**.
            let b = RectI::new(p.x + CONTROL_X, r.y + 6, 20, 20);
            ui.panel(b, if on { (51, 87, 60, 255) } else { (30, 24, 16, 255) }, if lit { HOT } else { (198, 162, 86, 255) })?;
            if on {
                ui.canvas.set_draw_color((255, 228, 135, 255));
                for d in [0, 1] {
                    let pt = |x, y| FPoint::new((b.x + x) as f32, (b.y + y + d) as f32);
                    ui.canvas.draw_line(pt(4, 9), pt(8, 13))?;
                    ui.canvas.draw_line(pt(8, 13), pt(15, 5))?;
                }
            }
            ui.text(font, if on { "On" } else { "Off" }, b.x + 32, text_y(r))?;
            if lit {
                help = text;
            }
        }
        let rows: &[(usize, &str)] = match self.options_tab {
            TAB_SOUND => &[],
            TAB_GRAPHICS => &[(GRAPHICS_TOGGLES, "UI size"), (GRAPHICS_TOGGLES + 1, "Zoom")],
            TAB_GAME => &[(0, "Difficulty"), (2, "Keys"), (3, "Key bindings"), (4, "Cheats"), (GAMEPAD_ROW + 1, "Cursor speed")],
            _ => &[(0, "Colours"), (2, "Field of vision key")],
        };
        for &(i, name) in rows {
            let r = option_row(p, i);
            let lit = matches!(self.hover, Some(Target::Button(b)) if l.buttons.get(b).is_some_and(|b| b.rect.overlaps(r)));
            row(ui, i, name, lit)?;
        }
        let help = if help.is_empty() { "Arrow keys pick and change an option, Tab shows the next page." } else { help };
        let y = p.y + p.h - 56 - 2 * (font.height as i32 + 1) - 4;
        for (i, line) in ui.wrap(font, help, p.w - 60, None).iter().take(2).enumerate() {
            ui.centered_at(font, line, p, y + i as i32 * (font.height as i32 + 1))?;
        }
        Ok(())
    }

    /// The campaign picture over the briefing of the selected mission.
    fn draw_mission<T: RenderTarget>(&self, ui: &mut Ui<T>) -> Result<()> {
        let sys = ui.sys;
        let (_, r) = self.columns();
        let picture = RectI { h: (r.h / 2).max(200), ..r };
        if let Some(img) = sys.pic(PIC_CAMPAIGN_SCROLL) {
            ui.image(PIC_CAMPAIGN_SCROLL, 0, img, picture)?;
        }
        let top = picture.y + picture.h + 10;
        let card = RectI { y: top, h: (r.y + r.h - top).max(80), ..r };
        ui.panel(card, (28, 23, 16, 215), (138, 112, 64, 210))?;
        let Some(m) = self.missions.get(self.lists[MISSIONS].selected) else { return Ok(()) };
        let (head, body) = (sys.font("MenuButtonEnabled"), sys.font("ActiveShortBriefing"));
        ui.text(head, &fit_line(head, &m.title, r.w - 24), r.x + 12, top + 10)?;
        let y = top + 10 + head.height as i32 + 6;
        let named = !m.subtitle.is_empty() && m.subtitle != m.title;
        let stem = if named { format!("{} ({})", m.subtitle, m.stem) } else { m.stem.clone() };
        let six_lines = 6 * (body.height as i32 + 3) - 3;
        let area = RectI::new(r.x + 12, y, r.w - 24, six_lines.min(card.y + card.h - 8 - y));
        ui.wrapped(body, &format!("{stem}\n{}", m.briefing_preview), area, 3).map(drop)
    }

    fn draw_button<T: RenderTarget>(&self, ui: &mut Ui<T>, i: usize, b: &Btn) -> Result<()> {
        const SELECTED: Rgba = (246, 214, 102, 235);
        let target = Some(Target::Button(i));
        let state = if !b.enabled {
            WidgetState::Disabled
        } else if self.pressed == target || b.selected {
            WidgetState::Pressed
        } else if self.hover == target {
            WidgetState::Hover
        } else {
            WidgetState::Normal
        };
        let r = b.rect;
        let strong = ui.sys.font("MenuButtonEnabled");
        match &b.action {
            Scroll(by) => ui.bttn(if *by < 0 { BTN_SCROLL_UP } else { BTN_SCROLL_DOWN }, state, r.x, r.y),
            Do(UiAction::PlayMovie(name)) => {
                ui.bttn(if name == "Intro" { BTTN_MOVIE_INTRO } else { BTTN_MOVIE_OUTRO }, state, r.x, r.y)?;
                if !b.enabled {
                    ui.fill(r, (12, 10, 8, 175))?;
                    let font = ui.sys.font("ActiveShortBriefing");
                    ui.centered(font, "Complete the campaign to unlock", r.at(0, r.h + 36).with_h(22))?;
                } else if state != WidgetState::Normal {
                    ui.frame(r, SELECTED)?;
                }
                ui.centered(strong, &b.label, r.at(0, r.h + 10).with_h(26))
            }
            _ => {
                ui.bttn_in(BTTN_MENU, state, r)?;
                if b.selected {
                    ui.frame(r, SELECTED)?;
                }
                let font = if b.enabled { strong } else { ui.sys.font("MenuButtonDisabled") };
                ui.centered(font, &fit_line(font, &b.label, r.w - 18), r)
            }
        }
    }
}

/// Frame of a toggle box under the pointer.
const HOT: Rgba = (255, 238, 173, 255);

/// Row `i` of the Options panel `p`.
fn option_row(p: RectI, i: usize) -> RectI {
    RectI::new(p.x + 24, p.y + ROW_Y + i as i32 * ROW_STEP, p.w - 48, ROW_H)
}

/// Two lines at the foot of the Cheats scroll, `margin` narrower than it.
fn draw_foot<T: RenderTarget>(ui: &mut Ui<T>, text: &str, p: RectI, margin: i32) -> Result<()> {
    let font = ui.sys.font("PopupScroll");
    for (i, line) in ui.wrap(font, text, p.w - margin, None).iter().take(2).enumerate() {
        ui.centered_at(font, line, p, p.y + OPT_HELP_Y + i as i32 * (font.height as i32 + 1))?;
    }
    Ok(())
}

/// Menu string `idx` without the spaces around it, or the `english` one when the data has none.
fn label<'a>(sys: &'a TextSystem, idx: usize, english: &'a str) -> &'a str {
    Some(menu_text(sys, idx).trim()).filter(|s| !s.is_empty()).unwrap_or(english)
}

fn slot_label(entry: &SaveSlotInfo) -> String {
    let slot = entry.slot.display_name();
    let Some(h) = &entry.header else { return format!("{slot}: {}", entry.error.as_deref().unwrap_or("(Empty)")) };
    let secs = h.sim_tick / crate::anim::TICKS_PER_SECOND;
    let title = if h.mission_title.is_empty() { &h.mission_name } else { &h.mission_title };
    let tag = if h.in_campaign { " [Campaign]" } else { "" };
    format!("{slot}: {title}{tag} ({:02}:{:02}) - {}", secs / 60, secs % 60, format_timestamp(h.timestamp_secs))
}

fn profile_difficulty<'a>(p: &PlayerProfile, sys: &'a TextSystem) -> &'a str {
    let difficulty = match p.difficulty {
        0 => Difficulty::Easy,
        2 => Difficulty::Hard,
        _ => Difficulty::Medium,
    };
    difficulty.label(sys)
}

/// What the menus tell about a profile.
fn profile_lines(p: &PlayerProfile, sys: &TextSystem) -> [String; 8] {
    let (hours, minutes) = (p.duration_secs / 3600, p.duration_secs % 3600 / 60);
    [
        format!("{}: {}", label(sys, 67, "Difficulty level"), profile_difficulty(p, sys)),
        label(sys, 63, "Money: £%i").replace("%i", &p.money.to_string()),
        format!("{}: {}", label(sys, 64, "Score"), p.score),
        format!("{}: {}%", label(sys, 65, "Spared lives"), p.spared_pct),
        format!("{}: {}%", label(sys, 66, "Progress"), p.progress_pct),
        format!("{}: {hours:02}:{minutes:02}", label(sys, 258, "Game length")),
        format!("Folder: {}", p.folder_name()),
        format!("Outro movie: {}", if p.outro_unlocked() { "Unlocked" } else { "Locked" }),
    ]
}

/// The character a key types into a name.
fn typed_char(key: Keycode, keymod: Mod) -> Option<char> {
    let shift = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
    match char::from_u32(key as u32)? {
        '-' if shift => Some('_'),
        ch if ch.is_ascii_lowercase() && shift => Some(ch.to_ascii_uppercase()),
        ch => (ch.is_ascii_lowercase() || ch.is_ascii_digit() || " -.'".contains(ch)).then_some(ch),
    }
}

/// `s` cut to `max_w` pixels, with two dots at the cut.
fn fit_line(font: &BitmapFont, s: &str, max_w: i32) -> String {
    if font.measure_line(s) <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut width = font.measure_line("..");
    for ch in s.chars() {
        width += font.advance(ch);
        if width > max_w {
            out.push_str("..");
            break;
        }
        out.push(ch);
    }
    out
}

/// The missions of `DATA/Levels`: tutorial, main, ambushes, sieges, the rest.
fn discover_missions(gd: &GameData, sys: &TextSystem) -> Vec<MissionEntry> {
    let files = gd.find(&["DATA", "Levels"]).and_then(|dir| std::fs::read_dir(dir).ok());
    let mut stems: Vec<(u8, String, String)> = Vec::new();
    for path in files.into_iter().flatten().flatten().map(|entry| entry.path()) {
        if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("rhm")) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        let upper = stem.to_ascii_uppercase();
        let group = match () {
            _ if upper.starts_with("EMBTUT") => 0,
            _ if upper.starts_with('H') => 1,
            _ if upper.starts_with("EMB") => 2,
            _ if upper.starts_with('S') && !upper.starts_with("SHERWOOD") => 3,
            _ => 4,
        };
        stems.push((group, upper, stem.to_string()));
    }
    stems.sort();
    stems.into_iter().map(|(.., stem)| mission_entry(stem, sys)).collect()
}

fn mission_entry(stem: String, sys: &TextSystem) -> MissionEntry {
    let text = |id, idx| sys.text(id, idx).unwrap_or("").trim();
    let or = |a: &str, b: &str| if a.is_empty() { b.to_string() } else { a.to_string() };
    let Some(b) = sys.briefing(mission_to_red_code(&stem).unwrap_or(&stem)) else {
        return MissionEntry { title: stem.replace('_', " "), subtitle: String::new(), briefing_preview: String::new(), stem };
    };
    let id = b.title_text_id;
    MissionEntry {
        title: or(text(id, 0), &stem),
        subtitle: text(id, 1).into(),
        briefing_preview: or(text(id, 2), text(b.objectives.text_id, 0)),
        stem,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::SaveHeader;
    use crate::ui::cheats::Cheat;

    fn menu(screen: MenuScreen, view: (u32, u32)) -> Option<(TextSystem, Menu)> {
        let gd = crate::gamedata::test_game_data()?;
        let sys = TextSystem::load(&gd).unwrap();
        let mut menu = Menu::with_screen(&gd, &sys, screen).unwrap();
        menu.set_view_size(view.0, view.1);
        Some((sys, menu))
    }

    /// Run the button `label`; `None` when it is disabled.
    fn click(menu: &mut Menu, sys: &TextSystem, label: &str) -> Option<UiAction> {
        let b = menu.layout(sys).buttons.into_iter().find(|b| b.label == label).expect(label);
        b.enabled.then(|| menu.trigger(b.action)).flatten()
    }

    fn press(menu: &mut Menu, sys: &TextSystem, keycode: Keycode, scancode: Scancode) -> Option<UiAction> {
        let (keycode, scancode) = (Some(keycode), Some(scancode));
        let event = Event::KeyDown {
            timestamp: 0, window_id: 0, keycode, scancode, keymod: Mod::NOMOD, repeat: false, which: 0, raw: 0,
        };
        menu.handle_event(&event, sys, None)
    }

    #[test]
    fn ui_scale_factor_steps_and_respects_the_layout_minimum() {
        for (scale, view, factor) in [
            (UiScale::Auto, (1280, 720), 1.0),
            (UiScale::Auto, (1920, 1080), 1.0),
            (UiScale::Auto, (1920, 1200), 1.0),
            (UiScale::Auto, (2560, 1440), 1.0),
            (UiScale::Auto, (2560, 1600), 1.25),
            (UiScale::Auto, (3840, 2160), 1.5),
            (UiScale::X1_25, (1280, 720), 1.0),
            (UiScale::X1_25, (1920, 1080), 1.25),
            (UiScale::X2, (1280, 720), 1.0),
            (UiScale::X2, (1920, 1080), 1.5),
            (UiScale::X1, (3840, 2160), 1.0),
        ] {
            assert_eq!(scale.factor(view), factor, "{scale:?} {view:?}");
        }
        for u in UiScale::ALL {
            assert_eq!(UiScale::from_config_str(u.config_str()), Some(u));
            for view in [(800, 600), (1366, 768), (1920, 1200), (3840, 2160)] {
                let f = u.factor(view);
                assert!(view.0 as f32 / f >= 800.0 && view.1 as f32 / f >= 600.0, "{u:?} {view:?}");
            }
        }
    }

    #[test]
    fn menu_window_events_keep_logical_size_and_cancel_presses() {
        let Some((sys, mut menu)) = menu(MenuScreen::Main, (1024, 768)) else { return };
        menu.open(MenuScreen::Options);
        menu.settings.ui_scale = UiScale::X2;
        let window = |win_event| Event::Window { timestamp: 0, window_id: 0, win_event };
        menu.handle_event(&window(WindowEvent::Resized(1920, 1200)), &sys, None);
        assert_eq!(menu.last_view, (960, 600));
        menu.pressed = Some(Target::Slider(0));
        menu.handle_event(&window(WindowEvent::FocusLost), &sys, None);
        assert!(menu.pressed.is_none());
        menu.modal = Some(Modal::DeleteProfile(1));
        assert!(menu.is_capturing_input());
    }

    #[test]
    fn menu_widgets_sound_on_hover_and_release_not_on_press() {
        let Some((sys, mut menu)) = menu(MenuScreen::Main, (1024, 768)) else { return };
        menu.open(MenuScreen::Options);
        let sounds = |menu: &mut Menu, event: Event| {
            menu.event(&event, &sys);
            std::mem::take(&mut menu.sounds)
        };
        let at = |r: RectI, dx: i32| ((r.x + dx) as f32, (r.y + r.h / 2) as f32);
        let motion = |(x, y)| Event::MouseMotion {
            timestamp: 0, window_id: 0, which: 0, mousestate: sdl3::mouse::MouseState::from_sdl_state(0), x, y,
            xrel: 0.0, yrel: 0.0,
        };
        let down = |(x, y)| Event::MouseButtonDown {
            timestamp: 0, window_id: 0, which: 0, mouse_btn: MouseButton::Left, clicks: 1, x, y,
        };
        let up = |(x, y)| Event::MouseButtonUp {
            timestamp: 0, window_id: 0, which: 0, mouse_btn: MouseButton::Left, clicks: 1, x, y,
        };
        let layout = menu.layout(&sys);
        let button = at(layout.buttons[TAB_SOUND].rect, 10);
        assert_eq!(sounds(&mut menu, motion(button)), [SFX_BUTTON_HOVER]);
        assert_eq!(sounds(&mut menu, down(button)), []);
        assert_eq!(sounds(&mut menu, up(button)), [SFX_BUTTON_CLICK]);
        assert_eq!(sounds(&mut menu, motion(button)), []);
        // A drag changes the value many times and sounds once.
        let slider = layout.sliders[0];
        assert_eq!(sounds(&mut menu, motion(at(slider, 20))), [SFX_SLIDER_MOVE]);
        assert_eq!(sounds(&mut menu, down(at(slider, 20))), [SFX_SLIDER_MOVE]);
        assert_eq!(sounds(&mut menu, motion(at(slider, 100))), []);
        assert_eq!(sounds(&mut menu, motion(at(slider, 200))), []);
        assert_eq!(sounds(&mut menu, up(at(slider, 200))), [SFX_SLIDER_RELEASE]);
    }

    #[test]
    fn save_overwrite_and_delete_confirmation_flow() {
        let Some((sys, mut menu)) = menu(MenuScreen::Pause, (1024, 768)) else { return };
        let slots = [(SaveSlot::Quicksave, false), (SaveSlot::Manual(1), true), (SaveSlot::Manual(2), false)];
        let slots = slots.map(|(slot, occupied)| {
            let header = occupied.then(|| SaveHeader {
                version: 1,
                mission_name: "H01_Lin_VL".into(),
                mission_title: "Lincoln".into(),
                timestamp_secs: 1_700_000_000,
                sim_tick: 50,
                in_campaign: true,
                difficulty: Difficulty::Medium,
            });
            SaveSlotInfo { slot, error: None, header }
        });
        let show = |menu: &mut Menu, mode, selected| {
            menu.open_save_load(mode);
            menu.save_slots = slots.to_vec();
            menu.lists[SLOTS].selected = selected;
        };
        show(&mut menu, SaveLoadMode::Save, 2);
        assert_eq!(click(&mut menu, &sys, "Save"), Some(UiAction::SaveSlot(SaveSlot::Manual(2))));
        assert!(!menu.pending_confirm());

        show(&mut menu, SaveLoadMode::Save, 1);
        assert_eq!(click(&mut menu, &sys, "Save"), None);
        assert!(menu.pending_confirm() && menu.is_capturing_input());
        assert_eq!(label(&sys, 33, ""), "Are you sure to want to overwrite this saved game ?");
        assert_eq!(label(&sys, 32, ""), "Are you sure to want to delete this saved game ?");
        assert_eq!(press(&mut menu, &sys, Keycode::Escape, Scancode::Escape), None);
        assert!(!menu.pending_confirm() && menu.screen == MenuScreen::SaveLoad);
        assert_eq!(click(&mut menu, &sys, "Save"), None);
        assert!(menu.pending_confirm());
        let save = press(&mut menu, &sys, Keycode::Return, Scancode::Return);
        assert_eq!(save, Some(UiAction::SaveSlot(SaveSlot::Manual(1))));
        assert!(!menu.pending_confirm());

        show(&mut menu, SaveLoadMode::Load, 1);
        assert_eq!(click(&mut menu, &sys, "Delete"), None);
        assert!(menu.pending_confirm() && menu.is_capturing_input());
        assert_eq!(press(&mut menu, &sys, Keycode::N, Scancode::N), None);
        assert!(!menu.pending_confirm());
    }

    /// On every tab the Options widgets are inside an 800x600 window, overlap no other and show their whole label.
    #[test]
    fn options_fit_the_minimum_window() {
        let Some((sys, mut menu)) = menu(MenuScreen::Main, (800, 600)) else { return };
        menu.open(MenuScreen::Options);
        let font = sys.font("MenuButtonEnabled");
        let mut toggles = 0;
        for tab in 0..TABS {
            menu.trigger(Tab(tab));
            let (l, p) = (menu.layout(&sys), menu.panel());
            assert_eq!(l.sliders.len(), if tab == TAB_SOUND { 5 } else { 0 });
            toggles += l.toggles.len();
            for b in &l.buttons {
                assert!(font.measure_line(&b.label) <= b.rect.w - 18, "clipped label {}", b.label);
            }
            assert!(p.y >= 0 && p.y + p.h <= 600);
            let rects: Vec<RectI> = l.sliders.iter().copied()
                .chain(l.toggles.iter().map(|t| t.1))
                .chain(l.buttons.iter().map(|b| b.rect))
                .collect();
            for (i, r) in rects.iter().enumerate() {
                assert!(r.x >= p.x && r.y >= p.y && r.x + r.w <= p.x + p.w && r.y + r.h <= p.y + p.h, "{r:?} off the panel");
                assert!(rects[i + 1..].iter().all(|o| !r.overlaps(*o)), "tab {tab}: {r:?} overlaps");
            }
            // The rows end above the two help lines.
            let foot = p.y + p.h - 56;
            let rows = rects.iter().filter(|r| r.y < foot).map(|r| r.y + r.h).max().unwrap();
            assert!(rows <= foot - 2 * (sys.font("ActiveShortBriefing").height as i32 + 1) - 4, "tab {tab}: {rows}");
        }
        assert_eq!(toggles, TOGGLES.len());
    }

    #[test]
    fn options_keyboard_navigation_cancels_old_mouse_presses() {
        let Some((sys, mut menu)) = menu(MenuScreen::Pause, (1024, 768)) else { return };
        menu.open_options(TAB_SOUND);
        menu.pressed = Some(Target::Button(TABS)); // OK on Sound, first scale on Graphics
        press(&mut menu, &sys, Keycode::Tab, Scancode::Tab);
        assert_eq!(menu.pressed, None);
        menu.pressed = Some(Target::Button(0));
        press(&mut menu, &sys, Keycode::Escape, Scancode::Escape);
        assert_eq!(menu.pressed, None);
    }

    /// The gamepad works the menus **[eng]**: A clicks under its cursor, the D-pad is the arrows, Back is Tab, B is Esc;
    /// the Game tab switches it off and sets its speed.
    #[test]
    fn a_gamepad_works_the_menus() {
        use crate::input::gamepad::{GamepadMapper, PadContext, PadOutput};
        use sdl3::gamepad::Button;
        let Some((sys, mut menu)) = menu(MenuScreen::Main, (1024, 768)) else { return };
        let mut pad = GamepadMapper::new(true, 1.0);
        pad.added(1);
        let tap = |menu: &mut Menu, pad: &mut GamepadMapper, b: Button| {
            let mut actions = Vec::new();
            for down in [true, false] {
                let which = sdl3::joystick::JoystickId::new(1);
                let ev = if down {
                    Event::GamepadButtonDown { timestamp: 0, which, button: b }
                } else {
                    Event::GamepadButtonUp { timestamp: 0, which, button: b }
                };
                for o in pad.handle(&ev, PadContext::Menu).unwrap() {
                    if let PadOutput::Event { ev, .. } = o {
                        actions.extend(menu.handle_event(&ev, &sys, None));
                    }
                }
            }
            pad.update(1.0, (1024, 768), PadContext::Menu);
            actions
        };
        let options = menu.layout(&sys).buttons.into_iter().find(|b| b.label == label(&sys, 12, "Options")).unwrap().rect;
        pad.mouse_moved((options.x + options.w / 2) as f32, (options.y + options.h / 2) as f32);
        tap(&mut menu, &mut pad, Button::South);
        assert_eq!(menu.screen, MenuScreen::Options);
        let start = menu.settings;
        tap(&mut menu, &mut pad, Button::DPadDown);
        assert_eq!(menu.hover, Some(Target::Slider(0)));
        tap(&mut menu, &mut pad, Button::DPadLeft);
        assert!(menu.settings.fx_volume < start.fx_volume);
        tap(&mut menu, &mut pad, Button::Back);
        assert_eq!(menu.options_tab, TAB_GRAPHICS);
        tap(&mut menu, &mut pad, Button::Back);
        assert_eq!(menu.options_tab, TAB_GAME);
        // The gamepad switch and the speed presets are on the Game tab.
        let l = menu.layout(&sys);
        assert!(l.toggles.iter().any(|&(i, _)| i == GAMEPAD_TOGGLE));
        let fast = l.buttons.iter().position(|b| b.label == "Fast").unwrap();
        menu.hover = Some(Target::Button(fast));
        tap(&mut menu, &mut pad, Button::North);
        assert_eq!(menu.settings.gamepad_cursor_speed, 1.5);
        menu.hover = Some(Target::Toggle(GAMEPAD_TOGGLE));
        tap(&mut menu, &mut pad, Button::North);
        assert!(!menu.settings.gamepad);
        assert!(!menu.layout(&sys).buttons.iter().find(|b| b.label == "Fast").unwrap().enabled);
        // B cancels the screen and its changes.
        tap(&mut menu, &mut pad, Button::East);
        assert_eq!(menu.screen, MenuScreen::Main);
        assert_eq!(menu.settings, start);
    }

    /// Every option can be reached and changed with the keyboard alone.
    #[test]
    fn options_work_from_the_keyboard() {
        let Some((sys, mut menu)) = menu(MenuScreen::Pause, (1024, 768)) else { return };
        menu.open(MenuScreen::Options);
        let key = |menu: &mut Menu, k| press(menu, &sys, k, Scancode::Unknown);
        let start = menu.settings;

        key(&mut menu, Keycode::Down);
        assert_eq!(menu.hover, Some(Target::Slider(0)));
        key(&mut menu, Keycode::Left);
        assert!((menu.settings.fx_volume - (start.fx_volume - VOLUME_STEP)).abs() < 1e-4);
        for _ in 0..4 {
            key(&mut menu, Keycode::Down);
        }
        assert_eq!(menu.hover, Some(Target::Slider(4)));
        for _ in 0..12 {
            key(&mut menu, Keycode::Right);
        }
        assert_eq!(menu.settings.comments_frequency, MAX_COMMENTS_FREQUENCY);

        for tab in [TAB_GRAPHICS, TAB_GAME, TAB_ACCESSIBILITY] {
            key(&mut menu, Keycode::Tab);
            assert_eq!((menu.options_tab, menu.hover), (tab, None));
            // Arrows from the first widget reach every enabled one.
            key(&mut menu, Keycode::Down);
            let mut seen = vec![menu.hover.unwrap()];
            let mut at = 0;
            while at < seen.len() {
                for k in [Keycode::Up, Keycode::Down, Keycode::Left, Keycode::Right] {
                    menu.hover = Some(seen[at]);
                    key(&mut menu, k);
                    let h = menu.hover.unwrap();
                    if !seen.contains(&h) {
                        seen.push(h);
                    }
                }
                at += 1;
            }
            let l = menu.layout(&sys);
            assert_eq!(seen.len(), l.toggles.len() + l.buttons.iter().filter(|b| b.enabled).count(), "tab {tab}");
        }

        menu.hover = Some(Target::Toggle(GAME_TOGGLES_END));
        key(&mut menu, Keycode::Space);
        assert_ne!(menu.settings.voice_captions, start.voice_captions);
        menu.trigger(Tab(TAB_GAME));
        menu.hover = Some(Target::Toggle(GRAPHICS_TOGGLES));
        key(&mut menu, Keycode::Space);
        assert_ne!(menu.settings.auto_continue_melee, start.auto_continue_melee);
        // Escape undoes everything; Enter keeps it.
        assert_eq!(key(&mut menu, Keycode::Escape), Some(UiAction::UpdateSettings(start)));
        assert_eq!(menu.screen, MenuScreen::Pause);
        menu.open_options(TAB_GAME);
        menu.hover = Some(Target::Toggle(GRAPHICS_TOGGLES));
        key(&mut menu, Keycode::Return);
        menu.hover = None;
        let changed = menu.settings;
        assert_eq!(key(&mut menu, Keycode::Return), Some(UiAction::UpdateSettings(changed)));
        assert_ne!(changed, start);
        assert_eq!((menu.screen, menu.settings), (MenuScreen::Pause, changed));
    }

    #[test]
    fn profiles_movies_credits_and_shortcuts_flows() {
        let Some((sys, mut menu)) = menu(MenuScreen::Main, (1280, 720)) else { return };
        let movie = |name: &str| Some(UiAction::PlayMovie(name.into()));
        menu.open(MenuScreen::Movies);
        assert_eq!(click(&mut menu, &sys, "Intro"), movie("Intro"));
        assert_eq!(click(&mut menu, &sys, "Outro"), None);
        let mut completed = PlayerProfile::new(0, "Robin", 1);
        completed.progress_pct = 100;
        menu.set_profiles(vec![completed], 0);
        assert_eq!(click(&mut menu, &sys, "Outro"), movie("Outro"));

        menu.open(MenuScreen::Credits);
        assert_eq!(menu.credits_scroll, 0.0);
        menu.update(2.0);
        assert!((menu.credits_scroll - 100.0).abs() < 1e-3);
        press(&mut menu, &sys, Keycode::Escape, Scancode::Escape);
        assert_eq!(menu.screen, MenuScreen::Main);

        menu.open(MenuScreen::Profiles);
        assert_eq!(click(&mut menu, &sys, label(&sys, 6, "New")), None);
        assert!(menu.is_capturing_input());
        assert_eq!(click(&mut menu, &sys, label(&sys, 36, "Hard")), None);
        let typed = Event::TextInput { timestamp: 0, window_id: 0, text: "Will".into() };
        assert_eq!(menu.handle_event(&typed, &sys, None), None);
        let create = click(&mut menu, &sys, label(&sys, 15, "OK"));
        assert_eq!(create, Some(UiAction::CreateProfile { name: "Will".into(), difficulty: Difficulty::Hard }));
        assert!(!menu.is_capturing_input());

        menu.open(MenuScreen::Options);
        menu.open(MenuScreen::Shortcuts);
        let crouch = BindAction::CrouchDown.slot();
        let bind = |menu: &mut Menu, keycode, scancode| {
            menu.shortcuts_listening = Some(crouch);
            assert!(menu.is_capturing_input());
            assert_eq!(press(menu, &sys, keycode, scancode), None);
        };
        bind(&mut menu, Keycode::Home, Scancode::Home);
        assert_eq!(menu.shortcuts_status.as_deref(), Some("Reserved!"));
        bind(&mut menu, Keycode::V, Scancode::V);
        assert_eq!(menu.shortcuts_key_set, KeySet::UserDefined);
        let act = menu.trigger(OkShortcuts);
        assert!(matches!(act, Some(UiAction::UpdateSettings(s)) if s.key_set == KeySet::UserDefined && s.custom_keys[crouch] == 0x2f));
        assert_eq!(menu.screen, MenuScreen::Options);

        let before = menu.settings;
        menu.open(MenuScreen::Shortcuts);
        bind(&mut menu, Keycode::B, Scancode::B);
        assert_eq!(menu.shortcuts_key_set, KeySet::UserDefined);
        // Another set and back keeps the edit; cancel drops it.
        menu.trigger(ShortcutPreset(KeySet::Default1));
        menu.trigger(ShortcutPreset(KeySet::UserDefined));
        assert_eq!(menu.shortcuts_keys[crouch], 0x30);
        menu.trigger(ShortcutPreset(KeySet::Default1));
        menu.trigger(CancelShortcuts);
        assert_eq!(menu.settings, before);
    }

    /// The Cheats button opens, only in a mission, a screen with one button per cheat code.
    #[test]
    fn options_cheats_screen_lists_every_code() {
        let Some((sys, mut main)) = menu(MenuScreen::Main, (1024, 768)) else { return };
        main.open_options(TAB_GAME);
        click(&mut main, &sys, "Cheats...");
        assert_eq!(main.screen, MenuScreen::Options, "no cheats from the main menu");

        let Some((sys, mut menu)) = menu(MenuScreen::Pause, (1024, 768)) else { return };
        menu.open_options(TAB_GAME);
        menu.settings.fx_volume = 0.1; // an unconfirmed edit
        assert_eq!(click(&mut menu, &sys, "Cheats..."), None);
        assert_eq!(menu.screen, MenuScreen::Cheats);
        menu.cheat_toggles = vec![(Cheat::Timeless, true)];
        let buttons = menu.layout(&sys).buttons;
        assert_eq!(buttons.iter().filter(|b| matches!(b.action, RunCheat(_))).count(), CHEAT_INFO.len());
        assert!(buttons.iter().any(|b| b.label == "TIMELESS: ON" && b.selected));
        assert!(buttons.iter().any(|b| b.label == "PAM: OFF"));
        assert!(buttons.iter().all(|b| b.rect.y + b.rect.h <= (768 + OPT_H) / 2));
        assert_eq!(click(&mut menu, &sys, "UNLOCK"), Some(UiAction::RunCheat("UNLOCK".into())));
        assert_eq!(click(&mut menu, &sys, "OK"), None);
        assert_eq!((menu.screen, menu.return_screen), (MenuScreen::Options, MenuScreen::Pause));
        assert_eq!(menu.settings.fx_volume, 0.1);
        assert_ne!(menu.saved_settings.fx_volume, 0.1);
    }
}
