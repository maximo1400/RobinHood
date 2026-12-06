//! Menus: Main Menu, Pause Menu, Options Menu, and Mission-Select Screen.
//!
//! Uses `DEFAULT.RES` widgets (`BTTN 0xbe`, `NPTF 0xbf`, `SLID 0xc9`, `RDO 0xd3`, `PIC 0x93`/`0xa2`/`0x135`/`0x7b`/`0x11b`),
//! `Start.sxt` (`2047/data/Interface/Start.sxt`) for the Main Menu backdrop, `Level.res TEXT 0xF443B`
//! localized strings, `.red` mission briefings, and `menu.fxg` SFX via [`Audio::play_menu_sfx`].

use crate::audio::Audio;
use crate::formats::backdrop::{Image565, read_images};
use crate::formats::sres::ResBody;
use crate::gamedata::GameData;
use crate::save::{SaveSlot, SaveSlotInfo, delete_slot, format_timestamp, list_slots};
use crate::text::{TextRenderer, TextSystem, mission_to_red_code, wrap_text};
use crate::ui::UiAction;
use crate::ui::assets::{
    BTN_SCROLL_DOWN, BTN_SCROLL_UP, BTTN_MENU, CUR_DEFAULT, CUR_HOVER_UI, NPTF_BAR,
    PIC_CAMPAIGN_SCROLL, PIC_DIVIDER, PIC_MENU_COLUMN, PIC_PAUSE_SCROLL, PIC_WIDE_SCROLL,
    RDO_WAX, RectI, SFX_CLICK, SFX_CONFIRM, SFX_HOVER, SFX_MISSION_SLIDER, SLID_OPTIONS,
    UiTextures, WidgetState, draw_centered_in_rect, find_slot, menu_text,
};
use anyhow::Result;
use sdl3::event::Event;
use sdl3::keyboard::Keycode;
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

/// Keyboard control preset exposed in the Options menu (`Default 1` = QWERTY/arrows, `Default 2` = numpad).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeySet {
    #[default]
    Wasd,
    Default1,
    Default2,
}

/// Default PC comments frequency notch (`0..=9`, `Game.exe` `RHSoundConfig::ctor` `0x5b2138`) **[obs]**.
pub const DEFAULT_COMMENTS_FREQUENCY: u8 = 5;
/// Maximum PC comments frequency notch (`Game.exe` `RHMenuSound` `0x542d1b`, 10 steps `0..=9`) **[obs]**.
pub const MAX_COMMENTS_FREQUENCY: u8 = 9;

/// Persistent audio/graphics/difficulty/keyset settings edited in [`MenuScreen::Options`].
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
    pub display_outlines: bool,
    pub auto_continue_melee: bool,
    pub upscale_mode: crate::render::UpscaleMode,
    pub difficulty: Difficulty,
    pub key_set: KeySet,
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
            display_outlines: true,
            auto_continue_melee: true,
            upscale_mode: crate::render::UpscaleMode::Linear,
            difficulty: Difficulty::Medium,
            key_set: KeySet::Wasd,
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
    QuitGame,
    ResumeGame,
    RestartMission,
    ReturnFromPause,
    ConfirmOptions,
    CancelOptions,
    SetDifficulty(Difficulty),
    SetUpscaleMode(crate::render::UpscaleMode),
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmKind {
    Delete(usize),
    Overwrite(usize),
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
    DisplayOutlines,
    AutoContinueMelee,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    Button(usize),
    Slider(SliderId),
    Toggle(ToggleId),
    MissionRow(usize),
    SaveSlotRow(usize),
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
}

/// Interactive Main, Pause, Options, Mission-Select, and Save/Load menus.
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
    pub start_backdrop: Option<Image565>,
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
            start_backdrop,
            mouse_pos: (512.0, 384.0),
            draw_cursor: true,
            last_view: (1024, 768),
            hover: None,
            pressed_btn: None,
            dragging_slider: None,
            confirm: None,
        })
    }

    /// Replace active and saved settings (used at startup when loading from disk).
    pub fn set_settings(&mut self, settings: MenuSettings) {
        self.settings = settings;
        self.saved_settings = settings;
    }

    /// Re-scan save slot headers from the platform save directory.
    pub fn refresh_save_slots(&mut self) {
        self.save_slots = list_slots();
        if self.selected_slot >= self.save_slots.len() {
            self.selected_slot = 0;
        }
    }

    pub fn has_any_save(&self) -> bool {
        self.save_slots.iter().any(|s| s.header.is_some())
    }

    /// Switch to `screen`, saving settings when entering [`MenuScreen::Options`].
    pub fn open(&mut self, screen: MenuScreen) {
        if screen == MenuScreen::Options && self.screen != MenuScreen::Options {
            self.return_screen = self.screen;
            self.saved_settings = self.settings;
        }
        if matches!(screen, MenuScreen::Main | MenuScreen::Pause | MenuScreen::SaveLoad) {
            self.refresh_save_slots();
        }
        self.screen = screen;
        self.hover = None;
        self.pressed_btn = None;
        self.dragging_slider = None;
        self.confirm = None;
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
        match *event {
            Event::Window { win_event: sdl3::event::WindowEvent::Resized(w, h), .. } => {
                self.last_view = (w.max(1), h.max(1));
                None
            }
            Event::KeyDown { keycode: Some(key), repeat: false, .. } => {
                self.handle_key(key, audio.as_deref_mut())
            }
            Event::MouseWheel { y, .. } => {
                if self.screen == MenuScreen::MissionSelect && y != 0.0 {
                    self.scroll_missions(if y > 0.0 { -2 } else { 2 });
                    play_sfx(&mut audio, SFX_HOVER);
                }
                None
            }
            Event::MouseMotion { x, y, .. } => {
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
            Event::MouseButtonDown { mouse_btn: MouseButton::Left, x, y, clicks, .. } => {
                self.mouse_pos = (x, y);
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
                            ToggleId::DisplayOutlines => {
                                self.settings.display_outlines = !self.settings.display_outlines
                            }
                            ToggleId::AutoContinueMelee => {
                                self.settings.auto_continue_melee =
                                    !self.settings.auto_continue_melee
                            }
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
                    None => None,
                }
            }
            Event::MouseButtonUp { mouse_btn: MouseButton::Left, x, y, .. } => {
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
        self.confirm.is_some()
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
            BtnAction::SetUpscaleMode(m) => {
                play_sfx(&mut audio, SFX_CLICK);
                self.settings.upscale_mode = m;
                Some(UiAction::UpdateSettings(self.settings))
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
                        if entry.header.is_some() {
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
                    && entry.header.is_some()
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
                            && entry.header.is_some()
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

        match self.screen {
            MenuScreen::Main => {
                let bw = 228;
                let bx = (vw - bw) / 2;
                let start_y = (vh as f32 * 0.56).round() as i32;
                let can_play = !self.missions.is_empty();
                let can_load = self.has_any_save();
                let (bh, gap, defs): (i32, i32, Vec<(String, BtnAction, bool)>) = if self.has_campaign_progress {
                    (
                        36,
                        7,
                        vec![
                            (self.label_or(sys, 9, "Continue"), BtnAction::QuickPlay, can_play),
                            ("New game".to_string(), BtnAction::NewGame, can_play),
                            (self.label_or(sys, 297, "Select mission"), BtnAction::OpenMissionSelect, can_play),
                            (self.label_or(sys, 10, "Load"), BtnAction::LoadGame, can_load),
                            (self.label_or(sys, 12, "Options"), BtnAction::OpenOptions, true),
                            (self.label_or(sys, 4, "Exit to windows"), BtnAction::QuitGame, true),
                        ],
                    )
                } else {
                    (
                        39,
                        10,
                        vec![
                            (self.label_or(sys, 0, "Play!"), BtnAction::QuickPlay, can_play),
                            (self.label_or(sys, 297, "Select mission"), BtnAction::OpenMissionSelect, can_play),
                            (self.label_or(sys, 10, "Load"), BtnAction::LoadGame, can_load),
                            (self.label_or(sys, 12, "Options"), BtnAction::OpenOptions, true),
                            (self.label_or(sys, 4, "Exit to windows"), BtnAction::QuitGame, true),
                        ],
                    )
                };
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
                let pw = 520;
                let ph = 676;
                let px = (vw - pw) / 2;
                let py = (vh - ph) / 2;
                let sx = px + 244;
                let sw = 210;

                sliders.push(SliderSpec {
                    id: SliderId::Fx,
                    label: self.label_or(sys, 56, "FX volume"),
                    rect: RectI::new(sx, py + 100, sw, 26),
                    value: self.settings.fx_volume,
                });
                sliders.push(SliderSpec {
                    id: SliderId::Music,
                    label: self.label_or(sys, 58, "Music volume"),
                    rect: RectI::new(sx, py + 130, sw, 26),
                    value: self.settings.music_volume,
                });
                sliders.push(SliderSpec {
                    id: SliderId::Dialogue,
                    label: self.label_or(sys, 57, "Dialogue volume"),
                    rect: RectI::new(sx, py + 160, sw, 26),
                    value: self.settings.dialogue_volume,
                });
                sliders.push(SliderSpec {
                    id: SliderId::CommentsVolume,
                    label: self.label_or(sys, 59, "Comments volume"),
                    rect: RectI::new(sx, py + 190, sw, 26),
                    value: self.settings.comments_volume,
                });
                sliders.push(SliderSpec {
                    id: SliderId::CommentsFrequency,
                    label: self.label_or(sys, 60, "Comments frequency"),
                    rect: RectI::new(sx, py + 220, sw, 26),
                    value: (self.settings.comments_frequency.min(MAX_COMMENTS_FREQUENCY) as f32)
                        / MAX_COMMENTS_FREQUENCY as f32,
                });

                toggles.push(ToggleSpec {
                    id: ToggleId::TransparentShadows,
                    label: self.label_or(sys, 48, "Transparent shadows"),
                    rect: RectI::new(sx + 162, py + 278, 44, 34),
                    checked: self.settings.transparent_shadows,
                });
                toggles.push(ToggleSpec {
                    id: ToggleId::AlphaFov,
                    label: self.label_or(sys, 47, "Alpha field of vision"),
                    rect: RectI::new(sx + 162, py + 312, 44, 34),
                    checked: self.settings.alpha_fov,
                });
                toggles.push(ToggleSpec {
                    id: ToggleId::DisplayOutlines,
                    label: self.label_or(sys, 168, "Display outlines"),
                    rect: RectI::new(sx + 162, py + 346, 44, 34),
                    checked: self.settings.display_outlines,
                });
                toggles.push(ToggleSpec {
                    id: ToggleId::AutoContinueMelee,
                    label: "Auto-continue melee".to_string(),
                    rect: RectI::new(sx + 162, py + 380, 44, 34),
                    checked: self.settings.auto_continue_melee,
                });

                let diff_y = py + 422;
                let dbw = 128;
                let dx0 = px + (pw - (dbw * 3 + 20)) / 2;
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

                let filter_y = py + 464;
                let fbw = 88;
                let fgap = 6;
                let fx0 = px + 460 - (fbw * 3 + fgap * 2);
                for (i, (label, mode)) in [
                    ("Nearest", crate::render::UpscaleMode::Nearest),
                    ("Smooth", crate::render::UpscaleMode::Linear),
                    ("Sharp 2x", crate::render::UpscaleMode::Sharp2x),
                ]
                .into_iter()
                .enumerate()
                {
                    buttons.push(BtnSpec {
                        rect: RectI::new(fx0 + i as i32 * (fbw + fgap), filter_y, fbw, 34),
                        label: label.to_string(),
                        action: BtnAction::SetUpscaleMode(mode),
                        enabled: true,
                        selected: self.settings.upscale_mode == mode,
                    });
                }

                let ks_y = py + 506;
                let kbw = 150;
                let gap = 5;
                let kx0 = px + pw - 20 - (kbw * 3 + gap * 2);
                for (i, (idx, fb, ks)) in [
                    (0, "Modern", KeySet::Wasd),
                    (0, "Original", KeySet::Default1),
                    (0, "Original numpad", KeySet::Default2),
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

                let act_y = py + 550;
                buttons.push(BtnSpec {
                    rect: RectI::new(px + 78, act_y, 168, 39),
                    label: self.label_or(sys, 15, "OK"),
                    action: BtnAction::ConfirmOptions,
                    enabled: true,
                    selected: false,
                });
                buttons.push(BtnSpec {
                    rect: RectI::new(px + pw - 246, act_y, 168, 39),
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

                    let occupied = self.save_slots.get(self.selected_slot).is_some_and(|s| s.header.is_some());
                    let valid_sel = self.selected_slot < self.save_slots.len();
                    let btn_y = py + panel_h - 56;
                    let (confirm_label, confirm_ok) = match self.save_load_mode {
                        SaveLoadMode::Load => (self.label_or(sys, 10, "Load"), occupied),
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
        }

        ScreenLayout {
            buttons,
            sliders,
            toggles,
            mission_rows,
            slot_rows,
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
        }

        if self.draw_cursor {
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
            let row = RectI::new(px + 50, tg.rect.y - 4, tg.rect.x + tg.rect.w - (px + 50), tg.rect.h);
            if row.contains(mx, my) {
                return Some(OptionHelp::Toggle(tg.id));
            }
        }
        for b in &layout.buttons {
            if b.rect.contains(mx, my) {
                return match b.action {
                    BtnAction::SetDifficulty(d) => Some(OptionHelp::Difficulty(d)),
                    BtnAction::SetUpscaleMode(m) => Some(OptionHelp::Filtering(m)),
                    BtnAction::SetKeySet(k) => Some(OptionHelp::Keys(k)),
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

        let pw = 520;
        let ph = 676;
        let px = (vw - pw) / 2;
        let py = (vh - ph) / 2;
        // Stretch wide scroll 0xa2 (496x200) cleanly to 520x676 (or 496 centered)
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
                RectI::new(px + 40, py + 24, pw - 80, 38),
            )?;
        }
        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + 64)?;

        let label_font = sys
            .font("PopupScroll")
            .or_else(|| sys.font("Tooltips"));
        let sec_font = sys
            .font("MenuButtonEnabled")
            .or(label_font);

        if let Some(sf) = sec_font {
            let sounds_hdr = self.label_or(sys, 19, "Sounds");
            tr.draw_line(canvas, sf, &sounds_hdr, px + 56, py + 74)?;
        }
        for sl in &layout.sliders {
            if let Some(lf) = label_font {
                tr.draw_line(canvas, lf, &sl.label, px + 60, sl.rect.y + 4)?;
            }
            let active = self.dragging_slider == Some(sl.id)
                || self.hover == Some(HoverTarget::Slider(sl.id));
            tex.draw_slider(canvas, sys, SLID_OPTIONS, sl.rect, sl.value, active)?;
        }

        let _ = tex.draw_pic(canvas, sys, PIC_DIVIDER, (vw - 422) / 2, py + 250)?;
        if let Some(sf) = sec_font {
            let gfx_hdr = self.label_or(sys, 18, "Graphics");
            tr.draw_line(canvas, sf, &gfx_hdr, px + 56, py + 258)?;
        }
        for tg in &layout.toggles {
            if let Some(lf) = label_font {
                tr.draw_line(canvas, lf, &tg.label, px + 60, tg.rect.y + 8)?;
            }
            let state = if self.hover == Some(HoverTarget::Toggle(tg.id)) {
                WidgetState::Hover
            } else {
                WidgetState::Normal
            };
            let _ = tex.draw_rdo(canvas, sys, RDO_WAX, tg.checked, state, (tg.rect.x, tg.rect.y - 4))?;
        }
        if let Some(lf) = label_font {
            tr.draw_line(canvas, lf, "Filtering", px + 60, py + 472)?;
            let ks_lbl = self.label_or(sys, 20, "Shortcuts");
            tr.draw_line(canvas, lf, &ks_lbl, px + 60, py + 514)?;
        }

        self.draw_buttons(canvas, tex, tr, sys, &layout.buttons)?;

        // Help line at the foot of the scroll for the option under the mouse.
        if let Some(lf) = label_font {
            let help = self.options_help_target(layout, px).map(option_help).filter(|t| !t.is_empty());
            let text = help.unwrap_or("Point at an option for a short explanation.");
            let lines = crate::text::wrap_text(lf, text, pw - 120);
            let y0 = py + 598;
            for (i, line) in lines.iter().take(2).enumerate() {
                let w = lf.measure_line(line);
                tr.draw_line(canvas, lf, line, px + (pw - w) / 2, y0 + i as i32 * (lf.height as i32 + 1))?;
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
                None => format!("{}: (Empty)", entry.slot.display_name()),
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
        OptionHelp::Toggle(ToggleId::DisplayOutlines) => {
            "Show the outline of characters hidden behind walls, roofs and trees."
        }
        OptionHelp::Toggle(ToggleId::AutoContinueMelee) => {
            "After a sword blow, your hero keeps fighting the same enemy until you order otherwise."
        }
        OptionHelp::Difficulty(Difficulty::Easy) => {
            "Easy: more of the spared soldiers join your band after a victory."
        }
        OptionHelp::Difficulty(Difficulty::Medium) => "Medium: the normal campaign balance.",
        OptionHelp::Difficulty(Difficulty::Hard) => {
            "Hard: every soldier you kill costs you more recruits after a victory."
        }
        OptionHelp::Filtering(crate::render::UpscaleMode::Nearest) => {
            "Nearest: crisp square pixels when zoomed, no smoothing."
        }
        OptionHelp::Filtering(crate::render::UpscaleMode::Linear) => {
            "Smooth: soft bilinear filtering when zoomed (default)."
        }
        OptionHelp::Filtering(crate::render::UpscaleMode::Sharp2x) => {
            "Sharp 2x: edge-preserving 2x upscale of the art, then smoothing."
        }
        OptionHelp::Keys(KeySet::Wasd) => {
            "Modern keys: WASD moves the camera, E stands up, X deselects, Z saves a QuickAction."
        }
        OptionHelp::Keys(KeySet::Default1) => "Original keys: the game's first key set (keyset1.cfg).",
        OptionHelp::Keys(KeySet::Default2) => {
            "Original numpad keys: the game's second key set (keyset2.cfg)."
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
    Filtering(crate::render::UpscaleMode),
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

    fn sample_slot(slot: SaveSlot, occupied: bool) -> SaveSlotInfo {
        SaveSlotInfo {
            slot,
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
        assert_eq!(menu_text(&sys, 33).trim(), "Are you sure to want to overwrite this saved game ?");
        assert_eq!(menu_text(&sys, 32).trim(), "Are you sure to want to delete this saved game ?");

        // Cancelling with Escape/No keeps SaveLoad open and emits no SaveSlot.
        assert_eq!(menu.handle_key(Keycode::Escape, None), None);
        assert!(!menu.pending_confirm());
        assert_eq!(menu.screen, MenuScreen::SaveLoad);

        // Confirming overwrite with Return/Yes emits SaveSlot(Manual(1)).
        assert_eq!(menu.trigger_button(BtnAction::ConfirmSlotAction, None), None);
        assert!(menu.pending_confirm());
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
        assert_eq!(menu.handle_key(Keycode::N, None), None);
        assert!(!menu.pending_confirm());
    }
}
