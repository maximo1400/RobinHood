//! In-game HUD: leafy frame, hero portrait bar, minimap, action buttons, objectives, and context cursors.
//!
//! Layout coordinates combine direct `Game.exe` interface dimensions with `DEFAULT.RES` sprite sizes:
//! - Screen corners & bottom foliage: `PIC 0x2e` (46x63), `0x2f` (46x63), `0x30` (320x165),
//!   `0x31` (320x165), `0x33` (384x110), `0x32` (160x110 filler for viewport widths > 1024).
//! - Hero portraits (`112x50` `BTTN` + KO `PIC`) centered in the bottom 80px HUD tray, with
//!   `PIC 0x46` (`1x18`) darkening missing health on the right-hand green plate.
//! - Action-slot buttons of the lead selected hero above his portrait (`PICC 0xf3` icons, ammunition,
//!   armed slot pressed; [`Hud::sync_action_slots`], `UiAction::ArmActionSlot`).
//! - Level `.min` minimap (`DATA/Levels/{Day,Fog,Night}/{level}.min`) docked in the top-right
//!   corner below the action buttons, leaving the top-center 496px clear for [`crate::text::Popups`].

use crate::formats::backdrop::{Image565, read_images};
use crate::formats::sres::{ResBody, ResImage};
use crate::gamedata::{GameData, mode_dir};
use crate::render::Camera;
use crate::scene::{Scene, SpriteKind};
use crate::script::world::Objective;
use crate::text::{TextRenderer, TextSystem, mission_to_red_code, wrap_text};
use crate::ui::UiAction;
use crate::ui::assets::{
    BTN_CROUCH, BTN_FOV, BTN_HORN, BTN_MENU, BTN_MINIMAP_TOGGLE, BTN_OBJECTIVES, BTN_SELECT_ALL,
    BTN_STAND, BTN_ZOOM_IN, BTN_ZOOM_OUT, CUR_ATTACK, CUR_ATTACK_RED, CUR_BLOCKED, CUR_JUMP_DOWN, CUR_JUMP_UP,
    CUR_CANCEL_X, CUR_DEFAULT, CUR_DOOR, CUR_HAND, CUR_HOVER_UI, CUR_KO, CUR_LOCKED, CUR_RUN,
    CUR_SELECT_HEROES, CUR_TALK, CUR_TARGET_GREEN, CUR_TARGET_RED, CUR_WALK, HUD_BOTTOM_CENTER,
    HUD_BOTTOM_FILLER, HUD_BOTTOM_LEFT, HUD_BOTTOM_RIGHT, HUD_TOP_LEFT, HUD_TOP_RIGHT, PIC_HP_DARK,
    PICC_ACTION_ICONS, PIC_ITEM_MARKER_ARROW,
    PORTRAIT_JOHN, PORTRAIT_MARIAN, PORTRAIT_MERRY_A, PORTRAIT_MERRY_B, PORTRAIT_MERRY_C,
    PORTRAIT_ROBIN, PORTRAIT_STUTELEY, PORTRAIT_TUCK, PORTRAIT_WILL, RectI, UiTextures, WidgetState,
    bttn_size, menu_text,
};
use anyhow::Result;
use sdl3::event::Event;
use sdl3::keyboard::Keycode;
use sdl3::mouse::MouseButton;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FPoint, FRect, RenderTarget};
use std::path::PathBuf;

/// Context-sensitive mouse cursor states mapped to `DEFAULT.RES` `CUR ` entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorKind {
    #[default]
    Default,
    HoverUi,
    SelectHero(u8),
    Walk,
    Run,
    Blocked,
    Attack,
    AttackRed,
    Knockout,
    Bow,
    Interact,
    Talk,
    Door,
    Locked,
    Target,
    TargetRed,
    Cancel,
    /// A jump / ladder the lead hero can take up (`CUR 0x42`) or down (`CUR 0x43`).
    JumpUp,
    JumpDown,
}

impl CursorKind {
    /// `DEFAULT.RES` `CUR ` ID representing this context cursor.
    pub fn cur_id(self) -> u32 {
        match self {
            Self::Default => CUR_DEFAULT,
            Self::HoverUi => CUR_HOVER_UI,
            Self::SelectHero(slot) => CUR_SELECT_HEROES[(slot as usize).min(4)],
            Self::Walk => CUR_WALK,
            Self::Run => CUR_RUN,
            Self::Blocked => CUR_BLOCKED,
            Self::Attack => CUR_ATTACK,
            Self::AttackRed => CUR_ATTACK_RED,
            Self::Knockout => CUR_KO,
            Self::Bow => CUR_TARGET_GREEN,
            Self::Interact => CUR_HAND,
            Self::Talk => CUR_TALK,
            Self::Door => CUR_DOOR,
            Self::Locked => CUR_LOCKED,
            Self::Target => CUR_TARGET_GREEN,
            Self::TargetRed => CUR_TARGET_RED,
            Self::Cancel => CUR_CANCEL_X,
            Self::JumpUp => CUR_JUMP_UP,
            Self::JumpDown => CUR_JUMP_DOWN,
        }
    }
}

/// One hero entry displayed in the bottom portrait bar and on the minimap.
#[derive(Debug, Clone)]
pub struct HudHero {
    pub sprite_idx: usize,
    pub stem: String,
    pub display_name: String,
    pub bttn_id: u32,
    pub ko_pic_id: u32,
    pub hp: f32,
    pub max_hp: f32,
    pub selected: bool,
    pub world_pos: (f32, f32),
}

/// One action-slot button of the lead selected hero, drawn above his portrait (G/H/J).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudActionSlot {
    /// Slot index 0..=2 (profile `+0x48 + slot * 4`).
    pub slot: usize,
    /// Item / action number in the slot (1 bow, 3 strong punch, 16 heal, ...).
    pub item: u32,
    /// Ammunition or charges left, for items that are used up (arrows, heal charges, ...).
    pub count: Option<u16>,
    /// The engine implements this slot's order (`Scene::slot_order`); others are drawn disabled.
    pub usable: bool,
    /// The slot's order is the armed one.
    pub armed: bool,
}

/// Action slot button size: one `PICC 0xf3` frame.
const SLOT_W: i32 = 40;
const SLOT_H: i32 = 50;
/// Pale-yellow border of the action icons (`PICC 0xf3`): x 3..=36, y 7..=42 inside the 40x50 frame.
const SLOT_BORDER: RectI = RectI::new(3, 7, 34, 36);

/// `TEXT 0xF443B` tooltip of an action item (`FUN_00492d30`: "Use bow", "Knock out an enemy", ...).
pub fn action_item_tooltip(item: u32) -> Option<(usize, &'static str)> {
    Some(match item {
        1 => (304, "Use bow"),
        2 | 3 => (309, "Knock out an enemy"),
        4 => (305, "Throw a money purse"),
        5 => (308, "Use the catapult"),
        6 | 7 => (314, "Protect with the shield"),
        8 => (310, "Strangle an enemy"),
        10 => (317, "Give someone a leg-up"),
        11 => (307, "Throw an apple"),
        12 => (313, "Put down a goatskin of beer"),
        13 | 14 => (312, "Eat a leg of lamb"),
        15 => (316, "Spy"),
        16 => (311, "Heal a character"),
        17 => (306, "Throw a net"),
        18 => (318, "Imitate a beggar"),
        19 => (315, "Throw a wasps' nest"),
        20 => (319, "Whistle"),
        _ => return None,
    })
}

/// `PICC 0xf3` frame showing an action item (`FUN_005dcb10`, the requirement-icon mapping).
fn action_item_frame(item: u32) -> Option<usize> {
    match item {
        1 => Some(1),
        2 | 3 => Some(7),
        9 => Some(5),
        13 | 14 => Some(9),
        _ => None,
    }
}

/// 30x38 item marker for items without an action frame (the order of `0x11c..` follows the
/// `TEXT 0xF443B` [89..97] counters: arrows, purses, stones, apples, wasps' nests, meat, herbs, nets) **[inf]**.
fn action_item_marker(item: u32) -> Option<u32> {
    let k = match item {
        1 => 0,
        4 => 1,
        5 => 2,
        11 => 3,
        19 => 4,
        13 | 14 => 5,
        16 => 6,
        17 => 7,
        _ => return None,
    };
    Some(PIC_ITEM_MARKER_ARROW + k)
}

/// Items used up as they are used, whose slot shows the ammunition left (`TEXT 0xF443B` [89..97]).
fn action_item_counted(item: u32) -> bool {
    matches!(item, 1 | 4 | 5 | 11 | 12 | 13 | 14 | 16 | 17 | 19)
}

/// Objective line shown in the HUD objectives scroll panel.
#[derive(Debug, Clone)]
pub struct HudObjective {
    pub text: String,
    pub primary: bool,
    pub done: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HudBtnId {
    Crouch,
    Stand,
    SelectAll,
    Menu,
    Objectives,
    MinimapToggle,
    EnemyFov,
    WalkOverlay,
    ZoomIn,
    ZoomOut,
    Horn,
}

#[derive(Debug, Clone, Copy)]
struct HudButtonLayout {
    id: HudBtnId,
    res_id: Option<u32>,
    rect: RectI,
    tooltip_idx: Option<usize>,
    fallback_tip: &'static str,
}

/// In-game HUD overlay and mouse/keyboard UI router.
pub struct Hud {
    pub mission_name: String,
    pub map_size: (u32, u32),
    pub minimap: Option<Image565>,
    minimap_key: String,
    pub heroes: Vec<HudHero>,
    /// Action slots of [`Self::action_owner`] ([`Self::sync_action_slots`]).
    pub action_slots: Vec<HudActionSlot>,
    /// Hero sprite whose action slots are shown (above his portrait).
    pub action_owner: Option<usize>,
    pub actor_dots: Vec<((f32, f32), bool)>, // (world_pos, is_ally)
    pub objectives: Vec<HudObjective>,
    pub show_objectives: bool,
    pub show_minimap: bool,
    pub crouching: bool,
    pub show_enemy_fov: bool,
    /// Whether the accessible walk-areas & pathing-graph overlay is toggled on.
    pub show_walk_overlay: bool,
    /// Whether a QuickAction is saved or pending save (shows ready ring on Horn button).
    pub quick_action_ready: bool,
    /// Whether a QuickAction sequence is currently playing.
    pub quick_action_playing: bool,
    /// Whether gameplay is currently paused (shows a top-center `"PAUSED"` badge).
    pub paused: bool,
    /// Whether Robin's purse (`Order::ThrowPurse`) can be armed (`FUN_00456d20`: requires `£50` in
    /// campaign missions; unrestricted in standalone missions).
    pub purse_available: bool,
    pub cursor: CursorKind,
    pub draw_cursor: bool,
    pub mouse_pos: (f32, f32),
    last_view: (i32, i32),
    dragging_minimap: bool,
    pressed_btn: Option<HudBtnId>,
    pressed_hero: Option<usize>,
    hovered_btn: Option<HudBtnId>,
    hovered_hero: Option<usize>,
    pressed_slot: Option<usize>,
    hovered_slot: Option<usize>,
}

impl Hud {
    /// Construct a HUD for `scene`, loading its level `.min` minimap and initial `.red` objectives.
    pub fn new(gd: &GameData, sys: &TextSystem, scene: &Scene) -> Result<Self> {
        let minimap_path = find_minimap_path(gd, &scene.mission_name, scene.mission.mode, &scene.mission.level);
        let minimap = minimap_path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| read_images(&bytes).ok())
            .and_then(|mut imgs| (!imgs.is_empty()).then(|| imgs.swap_remove(0)));

        let mut hud = Self {
            mission_name: scene.mission_name.clone(),
            map_size: (scene.backdrop.width.max(1), scene.backdrop.height.max(1)),
            minimap,
            minimap_key: format!("minimap:{}:{}:{}", scene.mission_name, scene.mission.level, scene.mission.mode),
            heroes: Vec::new(),
            actor_dots: Vec::new(),
            objectives: default_objectives_from_briefing(sys, &scene.mission_name),
            show_objectives: true,
            show_minimap: true,
            crouching: false,
            show_enemy_fov: false,
            show_walk_overlay: false,
            quick_action_ready: false,
            quick_action_playing: false,
            paused: false,
            purse_available: true,
            cursor: CursorKind::Default,
            draw_cursor: true,
            mouse_pos: (512.0, 384.0),
            last_view: (1024, 768),
            dragging_minimap: false,
            pressed_btn: None,
            pressed_hero: None,
            hovered_btn: None,
            hovered_hero: None,
            action_slots: Vec::new(),
            action_owner: None,
            pressed_slot: None,
            hovered_slot: None,
        };
        hud.sync_from_scene(scene, &[], 0);
        if let Some(first) = hud.heroes.first_mut() {
            first.selected = true;
        }
        Ok(hud)
    }

    /// Set the viewport dimensions used for hit-testing before the first [`Self::draw`].
    pub fn set_view_size(&mut self, width: u32, height: u32) {
        self.last_view = (width.max(1) as i32, height.max(1) as i32);
    }

    /// Explicitly override the active context cursor.
    pub fn set_cursor(&mut self, cursor: CursorKind) {
        self.cursor = cursor;
    }

    /// Set a hero's current and maximum HP (matched by portrait slot index).
    pub fn set_hero_health(&mut self, hero_slot: usize, hp: f32, max_hp: f32) {
        if let Some(h) = self.heroes.get_mut(hero_slot) {
            h.max_hp = max_hp.max(1.0);
            h.hp = hp.clamp(0.0, h.max_hp);
        }
    }

    /// Synchronize hero positions, selection state, and actor blips from `scene`.
    pub fn sync_from_scene(&mut self, scene: &Scene, selected_sprites: &[usize], tick: u64) {
        self.map_size = (scene.backdrop.width.max(1), scene.backdrop.height.max(1));
        let prev_hp: Vec<(usize, f32, f32)> = self
            .heroes
            .iter()
            .map(|h| (h.sprite_idx, h.hp, h.max_hp))
            .collect();

        self.heroes.clear();
        for sprite_idx in scene.heroes() {
            let s = &scene.sprites[sprite_idx];
            if s.kind != SpriteKind::Hero {
                continue;
            }
            let (bttn_id, ko_pic_id, default_name) = hero_portrait_spec(&s.label);
            let (hp, max_hp) = prev_hp
                .iter()
                .find(|(id, _, _)| *id == sprite_idx)
                .map_or((100.0, 100.0), |&(_, hp, max_hp)| (hp, max_hp));
            let pos = s
                .walk_state(tick)
                .map_or((s.pos.0 as f32, s.pos.1 as f32), |w| (w.pos.0 as f32, w.pos.1 as f32));
            let selected = selected_sprites.contains(&sprite_idx);
            self.heroes.push(HudHero {
                sprite_idx,
                stem: s.label.clone(),
                display_name: default_name.to_string(),
                bttn_id,
                ko_pic_id,
                hp,
                max_hp,
                selected,
                world_pos: pos,
            });
        }

        self.actor_dots.clear();
        for actor in &scene.actors {
            let is_ally = actor.ally;
            let pos = (actor.x as f32, actor.y as f32);
            self.actor_dots.push((pos, is_ally));
        }
    }

    /// Show the action slots of the lead `selected` hero: the first one with an implemented slot (as
    /// G/H/J arm it), else the first selected. `armed` marks the slot holding the armed order.
    pub fn sync_action_slots(&mut self, scene: &Scene, selected: &[usize], armed: Option<crate::actions::Order>) {
        self.action_slots.clear();
        let lead = selected
            .iter()
            .copied()
            .find(|&h| (0..3).any(|k| scene.slot_order(h, k).is_some()))
            .or_else(|| selected.first().copied());
        self.action_owner = lead;
        let Some(h) = lead else { return };
        let Some(hero) = scene.actions.heroes.get(&h) else { return };
        let Some(stats) = hero.stats.as_ref() else { return };
        if hero.down() {
            return;
        }
        for (k, &item) in stats.slots.iter().enumerate() {
            if item == 0 {
                continue;
            }
            let order = scene.slot_order(h, k);
            let usable = order.is_some()
                && (order != Some(crate::actions::Order::ThrowPurse) || self.purse_available);
            self.action_slots.push(HudActionSlot {
                slot: k,
                item,
                count: action_item_counted(item).then(|| hero.ammo[k]),
                usable,
                armed: usable && order == armed,
            });
        }
    }

    /// Screen rectangle of the action-slot button for `slot` (0..=2), if shown.
    pub fn action_slot_rect(&self, slot: usize) -> Option<RectI> {
        self.action_slot_rects().into_iter().find(|(s, _)| s.slot == slot).map(|(_, r)| r)
    }

    /// Slot buttons in a row centered just above the owner's portrait card (the tutorial: "click on
    /// the arrow drawn above his picture", `TEXT` of `H01` [22]) **[inf: exact offsets]**.
    fn action_slot_rects(&self) -> Vec<(HudActionSlot, RectI)> {
        let Some(owner) = self.action_owner else { return Vec::new() };
        let Some((_, card)) = self
            .portrait_rects()
            .into_iter()
            .find(|&(i, _)| self.heroes[i].sprite_idx == owner)
        else {
            return Vec::new();
        };
        let n = self.action_slots.len() as i32;
        let gap = 0;
        let total = n * SLOT_W + (n - 1).max(0) * gap;
        let x0 = card.x + (card.w - total) / 2;
        // The icon's border starts 7px down its frame: let it sit 2px above the card.
        let y = card.y - SLOT_H + 4;
        self.action_slots
            .iter()
            .enumerate()
            .map(|(i, &s)| (s, RectI::new(x0 + i as i32 * (SLOT_W + gap), y, SLOT_W, SLOT_H)))
            .collect()
    }

    fn slot_hit(&self, x: f32, y: f32) -> Option<HudActionSlot> {
        self.action_slot_rects()
            .into_iter()
            .find(|(_, r)| {
                let b = RectI::new(r.x + SLOT_BORDER.x, r.y + SLOT_BORDER.y, SLOT_BORDER.w, SLOT_BORDER.h);
                b.contains(x, y)
            })
            .map(|(s, _)| s)
    }

    /// Replace displayed objectives from live VM state (`ScriptRuntime::host.objectives`).
    pub fn sync_objectives(&mut self, objectives: &[Objective], sys: &TextSystem) {
        if objectives.is_empty() {
            return;
        }
        let code = mission_to_red_code(&self.mission_name);
        self.objectives = objectives
            .iter()
            .map(|o| {
                let text = code
                    .and_then(|c| sys.briefing(c))
                    .and_then(|b| sys.text(b.objectives.text_id, o.text as usize))
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("Objective #{}", o.text));
                HudObjective {
                    text,
                    primary: o.primary,
                    done: o.done,
                }
            })
            .collect();
    }

    /// Update the context cursor from what sits under [`Self::mouse_pos`]: the HUD, else the live
    /// scene target for the `selected` heroes and the `armed` order ([`crate::game::context_cursor`]).
    pub fn update_cursor_for_scene(
        &mut self,
        scene: &Scene,
        cam: &Camera,
        tick: u64,
        selected: &[usize],
        armed: Option<crate::actions::Order>,
    ) {
        let (mx, my) = self.mouse_pos;
        // Slots come and go with the selection: keep their hover current under a still mouse.
        self.hovered_slot = self.slot_hit(mx, my).map(|s| s.slot);
        if self.hits_ui(mx, my) || self.hovered_btn.is_some() {
            self.cursor = CursorKind::HoverUi;
            return;
        }
        let p = (cam.x + mx / cam.zoom.max(0.01), cam.y + my / cam.zoom.max(0.01));
        self.cursor = crate::game::context_cursor(scene, self, selected, armed, p, tick);
    }

    pub fn cancel_mouse_press(&mut self) {
        self.pressed_hero = None;
        self.pressed_btn = None;
        self.pressed_slot = None;
        self.dragging_minimap = false;
    }

    /// Screen rectangle of the minimap panel `(x, y, w, h)`. Returns zero-sized if hidden/missing.
    pub fn minimap_rect(&self) -> RectI {
        if !self.show_minimap {
            return RectI::default();
        }
        let Some(mm) = &self.minimap else {
            return RectI::default();
        };
        let (vw, _) = self.last_view;
        let mw = mm.width as i32;
        let mh = mm.height as i32;
        RectI::new(vw - mw - 16, 66, mw, mh)
    }

    /// True if screen coordinates `(x, y)` hit any interactive HUD control, minimap, or bottom tray.
    pub fn hits_ui(&self, x: f32, y: f32) -> bool {
        let (_vw, vh) = self.last_view;
        if y >= (vh - 80) as f32 {
            return true;
        }
        let mm = self.minimap_rect();
        if mm.w > 0 && RectI::new(mm.x - 4, mm.y - 4, mm.w + 8, mm.h + 8).contains(x, y) {
            return true;
        }
        // Check portrait cards & action buttons (some extend above vh - 80)
        if self.portrait_rects().iter().any(|(_, r)| r.contains(x, y)) {
            return true;
        }
        self.slot_hit(x, y).is_some()
    }

    /// True if `(x, y)` hits the minimap, a portrait card, or any HUD action button (using `sys` sizes).
    pub fn hits_interactive(&self, sys: &TextSystem, x: f32, y: f32) -> bool {
        if self.hits_ui(x, y) {
            return true;
        }
        self.button_layouts(sys).iter().any(|b| b.rect.contains(x, y))
    }

    /// Process an SDL3 event and emit a [`UiAction`] when the player interacts with the HUD.
    pub fn handle_event(&mut self, event: &Event, sys: &TextSystem) -> Option<UiAction> {
        match *event {
            Event::Window { win_event: sdl3::event::WindowEvent::Resized(w, h), .. } => {
                self.last_view = (w.max(1), h.max(1));
                None
            }
            Event::KeyDown { keycode: Some(Keycode::Escape), repeat: false, .. } => {
                Some(UiAction::OpenPauseMenu)
            }
            Event::MouseMotion { x, y, .. } => {
                self.mouse_pos = (x, y);
                self.refresh_hover(sys, x, y);
                if self.dragging_minimap {
                    return self.minimap_click_action(x, y);
                }
                None
            }
            Event::MouseButtonDown { mouse_btn: MouseButton::Left, x, y, .. } => {
                self.mouse_pos = (x, y);
                self.refresh_hover(sys, x, y);

                let mm = self.minimap_rect();
                if mm.w > 0 && mm.contains(x, y) {
                    self.dragging_minimap = true;
                    return self.minimap_click_action(x, y);
                }
                if let Some(s) = self.slot_hit(x, y) {
                    self.pressed_slot = Some(s.slot);
                    return None;
                }
                if let Some((slot, _)) = self.portrait_rects().into_iter().find(|(_, r)| r.contains(x, y)) {
                    self.pressed_hero = Some(slot);
                    return None;
                }
                if let Some(btn) = self.button_layouts(sys).into_iter().find(|b| b.rect.contains(x, y)) {
                    self.pressed_btn = Some(btn.id);
                }
                None
            }
            Event::MouseButtonUp { mouse_btn: MouseButton::Left, x, y, .. } => {
                self.mouse_pos = (x, y);
                self.refresh_hover(sys, x, y);
                let was_dragging_mm = std::mem::take(&mut self.dragging_minimap);
                let pressed_hero = self.pressed_hero.take();
                let pressed_btn = self.pressed_btn.take();
                let pressed_slot = self.pressed_slot.take();

                if was_dragging_mm {
                    return None;
                }
                if let Some(k) = pressed_slot
                    && let Some(s) = self.slot_hit(x, y)
                    && s.slot == k
                    && s.usable
                {
                    return Some(UiAction::ArmActionSlot(k));
                }
                if let Some(slot) = pressed_hero
                    && let Some((_, rect)) = self.portrait_rects().into_iter().find(|(i, _)| *i == slot)
                    && rect.contains(x, y)
                    && let Some(h) = self.heroes.get(slot)
                {
                    return Some(UiAction::SelectHero(h.sprite_idx));
                }
                if let Some(bid) = pressed_btn
                    && self
                        .button_layouts(sys)
                        .into_iter()
                        .any(|b| b.id == bid && b.rect.contains(x, y))
                {
                    return Some(self.activate_button(bid));
                }
                None
            }
            _ => None,
        }
    }

    fn activate_button(&mut self, id: HudBtnId) -> UiAction {
        match id {
            HudBtnId::Crouch => {
                self.crouching = true;
                UiAction::SetCrouch(true)
            }
            HudBtnId::Stand => {
                self.crouching = false;
                UiAction::SetCrouch(false)
            }
            HudBtnId::SelectAll => UiAction::SelectAllHeroes,
            HudBtnId::Menu => UiAction::OpenPauseMenu,
            HudBtnId::Objectives => {
                self.show_objectives = !self.show_objectives;
                UiAction::ToggleObjectives
            }
            HudBtnId::MinimapToggle => {
                self.show_minimap = !self.show_minimap;
                UiAction::ToggleMinimap
            }
            HudBtnId::EnemyFov => {
                self.show_enemy_fov = !self.show_enemy_fov;
                UiAction::ToggleEnemyFov
            }
            HudBtnId::WalkOverlay => {
                self.show_walk_overlay = !self.show_walk_overlay;
                UiAction::ToggleWalkOverlay
            }
            HudBtnId::ZoomIn => UiAction::ZoomDelta(0.1),
            HudBtnId::ZoomOut => UiAction::ZoomDelta(-0.1),
            HudBtnId::Horn => UiAction::SoundHorn,
        }
    }

    fn refresh_hover(&mut self, sys: &TextSystem, x: f32, y: f32) {
        self.hovered_slot = self.slot_hit(x, y).map(|s| s.slot);
        self.hovered_hero = self
            .portrait_rects()
            .into_iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(slot, _)| slot);
        self.hovered_btn = self
            .button_layouts(sys)
            .into_iter()
            .find(|b| b.rect.contains(x, y))
            .map(|b| b.id);
    }

    fn minimap_click_action(&self, mx: f32, my: f32) -> Option<UiAction> {
        let mm = self.minimap_rect();
        if mm.w <= 0 || mm.h <= 0 {
            return None;
        }
        let inner = minimap_inner_rect(mm);
        let u = ((mx - inner.x as f32) / inner.w.max(1) as f32).clamp(0.0, 1.0);
        let v = ((my - inner.y as f32) / inner.h.max(1) as f32).clamp(0.0, 1.0);
        Some(UiAction::MoveCamera(
            u * self.map_size.0 as f32,
            v * self.map_size.1 as f32,
        ))
    }

    fn portrait_rects(&self) -> Vec<(usize, RectI)> {
        let (vw, vh) = self.last_view;
        let n = self.heroes.len();
        if n == 0 {
            return Vec::new();
        }
        let card_w = 112i32;
        let card_h = 50i32;
        let n_i = n as i32;
        let avail = (vw - 270).max(card_w);
        let gap = if n_i * card_w + (n_i - 1) * 8 <= avail {
            8
        } else {
            ((avail - (n_i * card_w)) / (n_i - 1).max(1)).clamp(2, 8)
        };
        let total_w = n_i * card_w + (n_i - 1) * gap;
        // Nudge slightly right of exact center when wide enough so Select All never clips portrait 0.
        let min_x = 198;
        let start_x = ((vw - total_w) / 2).max(min_x);
        let y = vh - 58;
        (0..n)
            .map(|i| (i, RectI::new(start_x + i as i32 * (card_w + gap), y, card_w, card_h)))
            .collect()
    }

    /// Screen rectangle of the walkable-areas & pathing-graph toggle button beside `EnemyFov`.
    pub fn walk_overlay_button_rect(&self) -> RectI {
        let (vw, _) = self.last_view;
        RectI::new(vw - 304, 10, 44, 42)
    }

    fn button_layouts(&self, sys: &TextSystem) -> Vec<HudButtonLayout> {
        let (vw, vh) = self.last_view;
        let mut out = Vec::new();
        let mut push = |id: HudBtnId, res_id: u32, x: i32, y: i32, tip: Option<usize>, fb: &'static str| {
            let (bw, bh) = bttn_size(sys, res_id);
            if bw > 0 && bh > 0 {
                out.push(HudButtonLayout {
                    id,
                    res_id: Some(res_id),
                    rect: RectI::new(x, y, bw, bh),
                    tooltip_idx: tip,
                    fallback_tip: fb,
                });
            }
        };

        // Bottom-left stance & group controls
        push(HudBtnId::Crouch, BTN_CROUCH, 18, vh - 104, Some(283), "Crouch");
        push(HudBtnId::Stand, BTN_STAND, 64, vh - 112, Some(284), "Stand");
        push(HudBtnId::SelectAll, BTN_SELECT_ALL, 114, vh - 68, Some(294), "Select all");

        // Bottom-right horn
        let (hw, hh) = bttn_size(sys, BTN_HORN);
        push(HudBtnId::Horn, BTN_HORN, vw - hw - 10, vh - hh - 10, Some(286), "Launch a QuickAction");

        // Top-right HUD bar (aligned to top-right leaf corner 0x2f)
        push(HudBtnId::Menu, BTN_MENU, vw - 42, 12, Some(12), "Options / Menu");
        push(HudBtnId::Objectives, BTN_OBJECTIVES, vw - 92, 10, Some(269), "Objectives");
        push(HudBtnId::MinimapToggle, BTN_MINIMAP_TOGGLE, vw - 172, 6, None, "Toggle minimap");
        push(HudBtnId::EnemyFov, BTN_FOV, vw - 252, 4, Some(288), "Enemy field of vision");

        // Zoom controls sit cleanly alongside minimap when visible, or top-right margin when hidden
        let mm = self.minimap_rect();
        let zoom_x = if mm.w > 0 { mm.x - 34 } else { vw - 36 };
        push(HudBtnId::ZoomIn, BTN_ZOOM_IN, zoom_x, 68, Some(289), "Zoom in");
        push(HudBtnId::ZoomOut, BTN_ZOOM_OUT, zoom_x, 118, Some(290), "Zoom out");

        drop(push);
        out.push(HudButtonLayout {
            id: HudBtnId::WalkOverlay,
            res_id: None,
            rect: self.walk_overlay_button_rect(),
            tooltip_idx: None,
            fallback_tip: "Walkable areas & pathing graph",
        });

        out
    }

    /// Render the complete HUD overlay over the active game scene.
    pub fn draw<T: RenderTarget<Context = C>, C>(
        &mut self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        cam: &Camera,
        tick: u64,
    ) -> Result<()> {
        let (vw, vh) = canvas.output_size().map_err(|e| anyhow::anyhow!("{e}"))?;
        let (vw, vh) = (vw as i32, vh as i32);
        self.last_view = (vw, vh);

        // 1. Leafy border frame
        self.draw_frame(canvas, tex, sys, vw, vh)?;

        // 2. Hero portraits + HP bars
        self.draw_portraits(canvas, tex, sys)?;

        // 2b. Action slots of the lead selected hero, above his portrait
        self.draw_action_slots(canvas, tex, tr, sys)?;

        // 3. Minimap (top-right)
        self.draw_minimap(canvas, tex, cam, vw, vh)?;

        // 4. Objectives scroll (top-left)
        if self.show_objectives {
            self.draw_objectives(canvas, tr, sys, vw)?;
        }

        // 5. Action buttons
        for btn in self.button_layouts(sys) {
            let active = matches!(
                btn.id,
                HudBtnId::Crouch if self.crouching
            ) || matches!(btn.id, HudBtnId::Stand if !self.crouching)
                || matches!(btn.id, HudBtnId::Objectives if self.show_objectives)
                || matches!(btn.id, HudBtnId::MinimapToggle if self.show_minimap)
                || matches!(btn.id, HudBtnId::EnemyFov if self.show_enemy_fov)
                || matches!(btn.id, HudBtnId::WalkOverlay if self.show_walk_overlay)
                || matches!(btn.id, HudBtnId::Horn if self.quick_action_playing);

            let state = if self.pressed_btn == Some(btn.id) || active {
                WidgetState::Pressed
            } else if self.hovered_btn == Some(btn.id) {
                WidgetState::Hover
            } else {
                WidgetState::Normal
            };
            if let Some(res_id) = btn.res_id {
                let _ = tex.draw_bttn(canvas, sys, res_id, state, btn.rect.x, btn.rect.y)?;
                if btn.id == HudBtnId::Horn && (self.quick_action_ready || self.quick_action_playing) {
                    canvas.set_blend_mode(BlendMode::Blend);
                    canvas.set_draw_color(if self.quick_action_playing {
                        Color::RGBA(246, 214, 102, 230)
                    } else {
                        Color::RGBA(205, 175, 92, 180)
                    });
                    let _ = canvas.draw_rect(FRect::new(
                        btn.rect.x as f32 - 2.0,
                        btn.rect.y as f32 - 2.0,
                        btn.rect.w as f32 + 4.0,
                        btn.rect.h as f32 + 4.0,
                    ));
                }
            } else if btn.id == HudBtnId::WalkOverlay {
                draw_walk_overlay_button(canvas, btn.rect, state, self.show_walk_overlay)?;
            }
        }

        // 5b. PAUSED indicator badge near top-center when gameplay is paused
        if self.paused {
            self.draw_paused_badge(canvas, tr, sys, vw)?;
        }

        // 6. Hover tooltip pill
        self.draw_tooltip(canvas, tr, sys, vw, vh)?;

        // 7. Context cursor last (on top of everything)
        if self.draw_cursor {
            let (mx, my) = (self.mouse_pos.0.round() as i32, self.mouse_pos.1.round() as i32);
            let _ = tex.draw_cursor(canvas, sys, self.cursor.cur_id(), mx, my, tick)?;
        }
        Ok(())
    }

    fn draw_frame<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        sys: &TextSystem,
        vw: i32,
        vh: i32,
    ) -> Result<()> {
        // Fillers for viewports wider than 1024px go under corner/center foliage
        if vw > 1024
            && let Some(filler) = sys.pic(HUD_BOTTOM_FILLER)
        {
            let left_w = 320;
            let right_w = 320;
            let center_w = 384;
            let center_x = (vw - center_w) / 2;
            draw_tiled_horizontal(canvas, tex, HUD_BOTTOM_FILLER, filler, left_w, center_x, vh - 110)?;
            draw_tiled_horizontal(
                canvas,
                tex,
                HUD_BOTTOM_FILLER,
                filler,
                center_x + center_w,
                vw - right_w,
                vh - 110,
            )?;
        }

        let _ = tex.draw_pic(canvas, sys, HUD_BOTTOM_CENTER, (vw - 384) / 2, vh - 110)?;
        let _ = tex.draw_pic(canvas, sys, HUD_BOTTOM_LEFT, 0, vh - 165)?;
        let _ = tex.draw_pic(canvas, sys, HUD_BOTTOM_RIGHT, vw - 320, vh - 165)?;
        let _ = tex.draw_pic(canvas, sys, HUD_TOP_LEFT, 0, 0)?;
        let _ = tex.draw_pic(canvas, sys, HUD_TOP_RIGHT, vw - 46, 0)?;
        Ok(())
    }

    fn draw_portraits<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        sys: &TextSystem,
    ) -> Result<()> {
        canvas.set_blend_mode(BlendMode::Blend);
        for (slot, rect) in self.portrait_rects() {
            let hero = &self.heroes[slot];
            if hero.hp <= 0.0 {
                let _ = tex.draw_pic(canvas, sys, hero.ko_pic_id, rect.x, rect.y)?;
            } else {
                let state = if self.pressed_hero == Some(slot) || hero.selected {
                    WidgetState::Pressed
                } else if self.hovered_hero == Some(slot) {
                    WidgetState::Hover
                } else {
                    WidgetState::Normal
                };
                let _ = tex.draw_bttn(canvas, sys, hero.bttn_id, state, rect.x, rect.y)?;

                // Darken depleted portion of the green HP bar (x + 50..106, y + 12..40) with PIC 0x46.
                let frac = (hero.hp / hero.max_hp.max(1.0)).clamp(0.0, 1.0);
                if frac < 0.999
                    && let Some(dark) = sys.pic(PIC_HP_DARK)
                {
                    let bar_x = rect.x + 50;
                    let bar_w = 56;
                    let filled_w = ((frac * bar_w as f32).round() as i32).clamp(0, bar_w);
                    let missing_w = bar_w - filled_w;
                    if missing_w > 0 {
                        tex.draw_res_rect(
                            canvas,
                            PIC_HP_DARK,
                            0,
                            dark,
                            None,
                            FRect::new((bar_x + filled_w) as f32, (rect.y + 11) as f32, missing_w as f32, 29.0),
                        )?;
                    }
                }
            }

            if hero.selected {
                canvas.set_draw_color(Color::RGBA(246, 214, 102, 235));
                let _ = canvas.draw_rect(FRect::new(
                    rect.x as f32 - 1.0,
                    rect.y as f32 - 1.0,
                    rect.w as f32 + 2.0,
                    rect.h as f32 + 2.0,
                ));
            }
        }
        Ok(())
    }

    fn draw_action_slots<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
    ) -> Result<()> {
        let frames = match sys.default_res.get(PICC_ACTION_ICONS).map(|e| &e.body) {
            Some(ResBody::Picc(v)) => v.as_slice(),
            _ => &[],
        };
        let count_font = sys.font("Tooltips").or_else(|| sys.font("PopupScroll"));
        canvas.set_blend_mode(BlendMode::Blend);
        for (s, r) in self.action_slot_rects() {
            let b = FRect::new(
                (r.x + SLOT_BORDER.x) as f32,
                (r.y + SLOT_BORDER.y) as f32,
                SLOT_BORDER.w as f32,
                SLOT_BORDER.h as f32,
            );
            let pressed = s.armed || self.pressed_slot == Some(s.slot);
            // Pressed: the icon sinks one pixel.
            let d = i32::from(pressed);
            match action_item_frame(s.item).and_then(|f| frames.get(f).map(|img| (f, img))) {
                Some((f, img)) => {
                    tex.draw_res_at(canvas, PICC_ACTION_ICONS, f as u8, img, r.x + d, r.y + d)?;
                }
                None => {
                    // The "?" plate (frame 0); with a marker icon, the "?" covered by the item's marker.
                    if let Some(img) = frames.first() {
                        tex.draw_res_at(canvas, PICC_ACTION_ICONS, 0, img, r.x, r.y)?;
                    }
                    if let Some(id) = action_item_marker(s.item)
                        && let Some(img) = sys.pic(id)
                    {
                        if !frames.is_empty() {
                            canvas.set_draw_color(Color::RGBA(82, 121, 57, 255));
                            let _ = canvas.fill_rect(FRect::new(b.x + 1.0, b.y + 1.0, b.w - 2.0, b.h - 2.0));
                        }
                        // The marker without its pointer triangle (bottom 8 rows).
                        let h = (img.height as u32).saturating_sub(8).max(1);
                        tex.draw_res_rect(
                            canvas,
                            id,
                            0,
                            img,
                            Some(sdl3::rect::Rect::new(0, 0, img.width as u32, h)),
                            FRect::new((r.x + 5 + d) as f32, (r.y + 10 + d) as f32, img.width as f32, h as f32),
                        )?;
                    }
                }
            }
            if pressed {
                canvas.set_draw_color(Color::RGBA(0, 0, 0, 70));
                let _ = canvas.fill_rect(b);
                canvas.set_draw_color(Color::RGBA(246, 214, 102, 255));
                let _ = canvas.draw_rect(FRect::new(b.x - 1.0, b.y - 1.0, b.w + 2.0, b.h + 2.0));
                let _ = canvas.draw_rect(FRect::new(b.x - 2.0, b.y - 2.0, b.w + 4.0, b.h + 4.0));
            } else if self.hovered_slot == Some(s.slot) && s.usable {
                canvas.set_draw_color(Color::RGBA(255, 243, 156, 90));
                let _ = canvas.fill_rect(b);
            }
            if !s.usable || s.count == Some(0) {
                canvas.set_draw_color(Color::RGBA(30, 30, 30, 150));
                let _ = canvas.fill_rect(b);
            }
            if let (Some(n), Some(font)) = (s.count, count_font) {
                let text = n.to_string();
                let tw = font.measure_line(&text);
                let tx = r.x + SLOT_BORDER.x + SLOT_BORDER.w - tw - 2;
                let ty = r.y + SLOT_BORDER.y + SLOT_BORDER.h - font.height as i32 - 1;
                canvas.set_draw_color(Color::RGBA(20, 17, 12, 190));
                let _ = canvas.fill_rect(FRect::new((tx - 2) as f32, ty as f32, (tw + 3) as f32, font.height as f32 + 1.0));
                tr.draw_line(canvas, font, &text, tx, ty)?;
            }
        }
        Ok(())
    }

    fn draw_minimap<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        cam: &Camera,
        vw: i32,
        vh: i32,
    ) -> Result<()> {
        let mm_rect = self.minimap_rect();
        if mm_rect.w <= 0 {
            return Ok(());
        }
        let Some(mm_img) = &self.minimap else {
            return Ok(());
        };

        canvas.set_blend_mode(BlendMode::Blend);
        tex.draw_img565_keyed(canvas, &self.minimap_key, mm_img, mm_rect.to_frect())?;

        let inner = minimap_inner_rect(mm_rect);
        let sx = inner.w as f32 / self.map_size.0.max(1) as f32;
        let sy = inner.h as f32 / self.map_size.1.max(1) as f32;

        // Actor dots (soldiers red, allies blue-green)
        for &((wx, wy), is_ally) in &self.actor_dots {
            let mx = inner.x as f32 + (wx * sx).clamp(1.0, (inner.w - 3) as f32);
            let my = inner.y as f32 + (wy * sy).clamp(1.0, (inner.h - 3) as f32);
            canvas.set_draw_color(if is_ally {
                Color::RGBA(96, 198, 224, 210)
            } else {
                Color::RGBA(212, 54, 42, 215)
            });
            let _ = canvas.fill_rect(FRect::new(mx - 1.0, my - 1.0, 3.0, 3.0));
        }

        // Hero dots
        for hero in &self.heroes {
            let mx = inner.x as f32 + (hero.world_pos.0 * sx).clamp(2.0, (inner.w - 4) as f32);
            let my = inner.y as f32 + (hero.world_pos.1 * sy).clamp(2.0, (inner.h - 4) as f32);
            canvas.set_draw_color(Color::RGBA(12, 12, 12, 240));
            let _ = canvas.fill_rect(FRect::new(mx - 3.0, my - 3.0, 6.0, 6.0));
            canvas.set_draw_color(if hero.hp <= 0.0 {
                Color::RGBA(150, 70, 70, 240)
            } else if hero.selected {
                Color::RGBA(252, 224, 96, 255)
            } else {
                Color::RGBA(96, 232, 88, 255)
            });
            let _ = canvas.fill_rect(FRect::new(mx - 2.0, my - 2.0, 4.0, 4.0));
        }

        // Camera viewport rectangle
        let view_w = (vw as f32 / cam.zoom.max(0.01)) * sx;
        let view_h = (vh as f32 / cam.zoom.max(0.01)) * sy;
        let rx0 = (inner.x as f32 + cam.x * sx).clamp(inner.x as f32, (inner.x + inner.w - 2) as f32);
        let ry0 = (inner.y as f32 + cam.y * sy).clamp(inner.y as f32, (inner.y + inner.h - 2) as f32);
        let rx1 = (inner.x as f32 + cam.x * sx + view_w).clamp(rx0 + 2.0, (inner.x + inner.w) as f32);
        let ry1 = (inner.y as f32 + cam.y * sy + view_h).clamp(ry0 + 2.0, (inner.y + inner.h) as f32);

        canvas.set_draw_color(Color::RGBA(250, 226, 98, 235));
        let _ = canvas.draw_rect(FRect::new(rx0, ry0, rx1 - rx0, ry1 - ry0));
        Ok(())
    }

    fn draw_objectives<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        vw: i32,
    ) -> Result<()> {
        if self.objectives.is_empty() {
            return Ok(());
        }
        let Some(body_font) = sys
            .font("ActiveShortBriefing")
            .or_else(|| sys.font("PopupScroll"))
        else {
            return Ok(());
        };
        let header_font = sys
            .font("MenuButtonEnabled")
            .or_else(|| sys.font("PopupScroll"))
            .unwrap_or(body_font);

        // Keep right edge clear of centered Popups (x = (vw - 496)/2 => 264 at 1024px)
        let box_w = if vw <= 1120 { 232 } else { 276 };
        let pad_x = 12;
        let text_w = box_w - pad_x * 2 - 14;
        let mut wrapped: Vec<(bool, Vec<String>)> = Vec::new();
        let mut lines_total = 0usize;
        for obj in self.objectives.iter().take(5) {
            let lines = wrap_text(body_font, &obj.text, text_w);
            lines_total += lines.len().max(1);
            wrapped.push((obj.done, lines));
        }

        let header_h = header_font.height as i32 + 8;
        let row_h = body_font.height as i32 + 3;
        let box_h = 12 + header_h + (lines_total as i32 * row_h) + (wrapped.len() as i32 * 4) + 8;
        let bx = 18;
        let by = 68;

        canvas.set_blend_mode(BlendMode::Blend);
        canvas.set_draw_color(Color::RGBA(26, 22, 15, 205));
        let _ = canvas.fill_rect(FRect::new(bx as f32, by as f32, box_w as f32, box_h as f32));
        canvas.set_draw_color(Color::RGBA(146, 120, 68, 220));
        let _ = canvas.draw_rect(FRect::new(bx as f32, by as f32, box_w as f32, box_h as f32));

        let raw_hdr = menu_text(sys, 272);
        let hdr = if raw_hdr.is_empty() { "Main goals:" } else { raw_hdr };
        tr.draw_line(canvas, header_font, hdr, bx + pad_x, by + 6)?;

        let mut cy = by + 8 + header_h;
        for (done, lines) in wrapped {
            canvas.set_draw_color(if done {
                Color::RGBA(88, 212, 92, 240)
            } else {
                Color::RGBA(224, 186, 86, 230)
            });
            let _ = canvas.fill_rect(FRect::new((bx + pad_x) as f32, (cy + 3) as f32, 6.0, 6.0));
            for line in lines {
                tr.draw_line(canvas, body_font, &line, bx + pad_x + 12, cy)?;
                cy += row_h;
            }
            cy += 4;
        }
        Ok(())
    }

    fn draw_tooltip<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        vw: i32,
        vh: i32,
    ) -> Result<()> {
        let label: Option<String> = if let Some(s) = self
            .hovered_slot
            .and_then(|k| self.action_slots.iter().find(|s| s.slot == k))
        {
            action_item_tooltip(s.item).map(|(i, fb)| {
                let name = menu_text(sys, i);
                let name = if name.is_empty() { fb } else { name };
                if s.item == crate::actions::ITEM_PURSE && !self.purse_available {
                    format!("{name} (< £{})", crate::actions::PURSE_COST)
                } else {
                    match s.count {
                        Some(n) => format!("{name} ({n})"),
                        None => name.to_string(),
                    }
                }
            })
        } else if let Some(slot) = self.hovered_hero {
            self.heroes
                .get(slot)
                .map(|h| format!("{} ({:.0}/{:.0})", h.display_name, h.hp.ceil(), h.max_hp.ceil()))
        } else if let Some(bid) = self.hovered_btn {
            self.button_layouts(sys)
                .into_iter()
                .find(|b| b.id == bid)
                .map(|b| {
                    let s = b.tooltip_idx.map(|i| menu_text(sys, i)).unwrap_or("");
                    if s.is_empty() {
                        b.fallback_tip.to_string()
                    } else {
                        s.to_string()
                    }
                })
        } else {
            None
        };
        let Some(text) = label else {
            return Ok(());
        };
        let Some(font) = sys
            .font("MenuButtonEnabled")
            .or_else(|| sys.font("Tooltips"))
            .or_else(|| sys.font("PopupScroll"))
        else {
            return Ok(());
        };

        let tw = font.measure_line(&text);
        let bw = tw + 20;
        let bh = font.height as i32 + 10;
        let bx = ((self.mouse_pos.0 as i32 - bw / 2).clamp(16, vw - bw - 16)).max(0);
        let by = (vh - 118 - bh).max(68);

        canvas.set_blend_mode(BlendMode::Blend);
        canvas.set_draw_color(Color::RGBA(20, 17, 12, 220));
        let _ = canvas.fill_rect(FRect::new(bx as f32, by as f32, bw as f32, bh as f32));
        canvas.set_draw_color(Color::RGBA(156, 128, 72, 220));
        let _ = canvas.draw_rect(FRect::new(bx as f32, by as f32, bw as f32, bh as f32));
        tr.draw_line(canvas, font, &text, bx + 10, by + 5)?;
        Ok(())
    }

    fn draw_paused_badge<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        vw: i32,
    ) -> Result<()> {
        let label = "PAUSED";
        let font = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
            .or_else(|| sys.font("PopupScroll"));
        let icon_w = 12i32;
        let icon_gap = 10i32;
        let pad_x = 20i32;
        let pad_y = 8i32;
        let (tw, th) = match font {
            Some(f) => (f.measure_line(label), f.height as i32),
            None => (label.len() as i32 * 8, 12),
        };
        let content_w = icon_w + icon_gap + tw;
        let bw = (content_w + pad_x * 2).max(140);
        let bh = (th + pad_y * 2).max(34);
        let bx = ((vw - bw) / 2).max(8);
        let by = 14;

        canvas.set_blend_mode(BlendMode::Blend);
        // Drop shadow
        canvas.set_draw_color(Color::RGBA(0, 0, 0, 145));
        let _ = canvas.fill_rect(FRect::new((bx + 2) as f32, (by + 2) as f32, bw as f32, bh as f32));
        // Dark parchment / wood plate
        canvas.set_draw_color(Color::RGBA(24, 18, 12, 232));
        let _ = canvas.fill_rect(FRect::new(bx as f32, by as f32, bw as f32, bh as f32));
        // Outer gold border + inner brass trim
        canvas.set_draw_color(Color::RGBA(246, 214, 102, 245));
        let _ = canvas.draw_rect(FRect::new(bx as f32, by as f32, bw as f32, bh as f32));
        canvas.set_draw_color(Color::RGBA(156, 128, 72, 210));
        let _ = canvas.draw_rect(FRect::new((bx + 2) as f32, (by + 2) as f32, (bw - 4) as f32, (bh - 4) as f32));

        // Two gold pause bars ("||") to the left of the label
        let cx0 = bx + (bw - content_w) / 2;
        let bar_h = 14.min(bh - 12);
        let bar_y = by + (bh - bar_h) / 2;
        canvas.set_draw_color(Color::RGBA(246, 214, 102, 250));
        let _ = canvas.fill_rect(FRect::new(cx0 as f32, bar_y as f32, 4.0, bar_h as f32));
        let _ = canvas.fill_rect(FRect::new((cx0 + 8) as f32, bar_y as f32, 4.0, bar_h as f32));

        let tx = cx0 + icon_w + icon_gap;
        let ty = by + (bh - th) / 2;
        if let Some(f) = font {
            tr.draw_line(canvas, f, label, tx, ty)?;
        } else {
            canvas.set_draw_color(Color::RGBA(252, 236, 178, 255));
            let _ = canvas.draw_debug_text(label, FPoint::new(tx as f32, ty as f32));
        }
        Ok(())
    }
}

/// Draw the walkable-areas & pathing-graph toggle button beside `EnemyFov`, matching the dark wood
/// and gold HUD aesthetic with a miniature polygon + connected waypoint icon.
fn draw_walk_overlay_button<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    rect: RectI,
    state: WidgetState,
    active: bool,
) -> Result<()> {
    let sink = i32::from(state == WidgetState::Pressed) as f32;
    let x = rect.x as f32;
    let y = rect.y as f32 + sink;
    let w = rect.w as f32;
    let h = rect.h as f32;

    canvas.set_blend_mode(BlendMode::Blend);
    // Drop shadow
    canvas.set_draw_color(Color::RGBA(0, 0, 0, 130));
    let _ = canvas.fill_rect(FRect::new(x + 2.0, rect.y as f32 + 2.0, w, h));

    // Plate fill
    let fill = if active || state == WidgetState::Pressed {
        Color::RGBA(22, 74, 62, 240)
    } else if state == WidgetState::Hover {
        Color::RGBA(44, 72, 46, 235)
    } else {
        Color::RGBA(28, 38, 24, 225)
    };
    canvas.set_draw_color(fill);
    let _ = canvas.fill_rect(FRect::new(x, y, w, h));

    // Outer & inner brass/gold border
    let outer = if active || state == WidgetState::Hover || state == WidgetState::Pressed {
        Color::RGBA(246, 214, 102, 250)
    } else {
        Color::RGBA(156, 128, 72, 230)
    };
    canvas.set_draw_color(outer);
    let _ = canvas.draw_rect(FRect::new(x, y, w, h));
    let inner = if active {
        Color::RGBA(72, 245, 200, 235)
    } else {
        Color::RGBA(96, 82, 48, 200)
    };
    canvas.set_draw_color(inner);
    let _ = canvas.draw_rect(FRect::new(x + 2.0, y + 2.0, w - 4.0, h - 4.0));

    // Miniature walkable polygon outline
    let poly_pts = [
        FPoint::new(x + 11.0, y + 11.0),
        FPoint::new(x + w - 10.0, y + 9.0),
        FPoint::new(x + w - 8.0, y + h - 13.0),
        FPoint::new(x + 15.0, y + h - 9.0),
        FPoint::new(x + 8.0, y + h - 18.0),
        FPoint::new(x + 11.0, y + 11.0),
    ];
    canvas.set_draw_color(if active {
        Color::RGBA(56, 238, 192, 130)
    } else {
        Color::RGBA(96, 196, 160, 80)
    });
    let _ = canvas.fill_rect(FRect::new(x + 11.0, y + 12.0, w - 21.0, h - 23.0));
    canvas.set_draw_color(if active {
        Color::RGBA(84, 250, 208, 240)
    } else {
        Color::RGBA(160, 224, 195, 210)
    });
    let _ = canvas.draw_lines(poly_pts.as_slice());

    // Pathing graph edges & waypoint nodes inside the polygon
    let n0 = FPoint::new(x + 13.0, y + h - 14.0);
    let n1 = FPoint::new(x + w * 0.52, y + h * 0.48);
    let n2 = FPoint::new(x + w - 12.0, y + 13.0);
    let n3 = FPoint::new(x + 15.0, y + 14.0);
    canvas.set_draw_color(if active {
        Color::RGBA(235, 255, 255, 240)
    } else {
        Color::RGBA(225, 215, 175, 205)
    });
    let _ = canvas.draw_line(n0, n1);
    let _ = canvas.draw_line(n1, n2);
    let _ = canvas.draw_line(n1, n3);

    canvas.set_draw_color(if active {
        Color::RGBA(255, 226, 92, 255)
    } else {
        Color::RGBA(240, 200, 108, 235)
    });
    for p in [n0, n1, n2, n3] {
        let _ = canvas.fill_rect(FRect::new(p.x - 2.0, p.y - 2.0, 4.0, 4.0));
    }
    Ok(())
}

fn minimap_inner_rect(mm: RectI) -> RectI {
    RectI::new(
        mm.x + 14,
        mm.y + 12,
        (mm.w - 28).max(16),
        (mm.h - 24).max(16),
    )
}

fn draw_tiled_horizontal<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    id: u32,
    img: &ResImage,
    x_start: i32,
    x_end: i32,
    y: i32,
) -> Result<()> {
    let mut x = x_start;
    let tw = img.width as i32;
    let th = img.height as u32;
    if tw <= 0 {
        return Ok(());
    }
    while x < x_end {
        let w = (x_end - x).min(tw) as u32;
        tex.draw_res_rect(
            canvas,
            id,
            0,
            img,
            Some(sdl3::rect::Rect::new(0, 0, w, th)),
            FRect::new(x as f32, y as f32, w as f32, th as f32),
        )?;
        x += w as i32;
    }
    Ok(())
}

/// Find the level minimap `.min` file following the same directory precedence as [`GameData::backdrop_path`].
pub fn find_minimap_path(gd: &GameData, mission: &str, mode: u32, level_name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<&str> = mode_dir(mode).into_iter().collect();
    if !dirs.contains(&"Day") {
        dirs.push("Day");
    }
    let mut names = vec![format!("{level_name}.min")];
    if let Some(code) = mission_to_red_code(mission) {
        let alt = match code.get(3..6) {
            Some("Lin") => "lincoln",
            Some("Lei") => "leicester",
            Some("Not") => "Nottingham",
            Some("Der") => "Derby",
            Some("Yor") => "york",
            Some("She") => "sherwood",
            _ => "",
        };
        if !alt.is_empty() && !alt.eq_ignore_ascii_case(level_name) {
            names.push(format!("{alt}.min"));
        }
    }
    for name in &names {
        if let Some(p) = dirs
            .iter()
            .find_map(|d| gd.find(&["DATA", "Levels", d, name]))
            .or_else(|| gd.find(&["DATA", "Levels", name]))
        {
            return Some(p);
        }
    }
    None
}

/// Map a hero SCOT/sprite label to `(portrait BTTN id, KO PIC id, display name)`.
pub fn hero_portrait_spec(stem: &str) -> (u32, u32, &'static str) {
    let lower = stem.to_ascii_lowercase();
    if lower.contains("robin") {
        (PORTRAIT_ROBIN.0, PORTRAIT_ROBIN.1, "Robin Hood")
    } else if lower.contains("tuck") {
        (PORTRAIT_TUCK.0, PORTRAIT_TUCK.1, "Friar Tuck")
    } else if lower.contains("marian") {
        (PORTRAIT_MARIAN.0, PORTRAIT_MARIAN.1, "Lady Marian")
    } else if lower.contains("john") {
        (PORTRAIT_JOHN.0, PORTRAIT_JOHN.1, "Little John")
    } else if lower.contains("scarlet") || lower.contains("will") {
        (PORTRAIT_WILL.0, PORTRAIT_WILL.1, "Will Scarlet")
    } else if lower.contains("stute") {
        (PORTRAIT_STUTELEY.0, PORTRAIT_STUTELEY.1, "Stuteley")
    } else if lower.ends_with('b') {
        (PORTRAIT_MERRY_B.0, PORTRAIT_MERRY_B.1, "Merry Man")
    } else if lower.ends_with('c') {
        (PORTRAIT_MERRY_C.0, PORTRAIT_MERRY_C.1, "Merry Man")
    } else {
        (PORTRAIT_MERRY_A.0, PORTRAIT_MERRY_A.1, "Merry Man")
    }
}

fn default_objectives_from_briefing(sys: &TextSystem, mission: &str) -> Vec<HudObjective> {
    let Some(code) = mission_to_red_code(mission) else {
        return Vec::new();
    };
    let Some(red) = sys.briefing(code) else {
        return Vec::new();
    };
    let Some(lines) = sys.text_strings(red.objectives.text_id) else {
        return Vec::new();
    };
    lines
        .iter()
        .filter(|s| !s.trim().is_empty())
        .take(4)
        .map(|s| HudObjective {
            text: s.trim().to_string(),
            primary: true,
            done: false,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{ITEM_PURSE, Order};
    use crate::gamedata::test_game_data;

    #[test]
    fn purse_slot_disables_and_blocks_click_when_purse_unavailable() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let robin = *scene
            .actions
            .heroes
            .keys()
            .find(|&&h| scene.sprites[h].label.starts_with("RobinHood"))
            .expect("Robin in H01");
        let purse_slot = (0..3)
            .find(|&k| scene.slot_order(robin, k) == Some(Order::ThrowPurse))
            .expect("Robin has purse slot");

        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        hud.set_view_size(1280, 720);
        hud.sync_from_scene(&scene, &[robin], 0);

        // Unrestricted by default (standalone / sufficient money).
        hud.purse_available = true;
        hud.sync_action_slots(&scene, &[robin], Some(Order::ThrowPurse));
        let slot_ok = hud
            .action_slots
            .iter()
            .find(|s| s.slot == purse_slot)
            .copied()
            .expect("purse slot shown");
        assert_eq!(slot_ok.item, ITEM_PURSE);
        assert!(slot_ok.usable);
        assert!(slot_ok.armed);

        let r = hud.action_slot_rect(purse_slot).unwrap();
        let cx = r.x as f32 + r.w as f32 / 2.0;
        let cy = r.y as f32 + r.h as f32 / 2.0;
        let down = Event::MouseButtonDown {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: cx,
            y: cy,
        };
        let up = Event::MouseButtonUp {
            timestamp: 1,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: cx,
            y: cy,
        };
        assert_eq!(hud.handle_event(&down, &sys), None);
        assert_eq!(hud.handle_event(&up, &sys), Some(UiAction::ArmActionSlot(purse_slot)));

        // Disabled when campaign money < £50 (`FUN_00456d20`): not usable, not armed, click ignored.
        hud.purse_available = false;
        hud.sync_action_slots(&scene, &[robin], Some(Order::ThrowPurse));
        let slot_off = hud
            .action_slots
            .iter()
            .find(|s| s.slot == purse_slot)
            .copied()
            .expect("purse slot still rendered disabled");
        assert!(!slot_off.usable);
        assert!(!slot_off.armed);
        assert_eq!(hud.handle_event(&down, &sys), None);
        assert_eq!(hud.handle_event(&up, &sys), None);
    }

    #[test]
    fn walk_overlay_button_hits_and_toggles_cleanly() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        hud.set_view_size(1280, 720);

        assert!(!hud.paused);
        assert!(!hud.show_walk_overlay);

        let layouts = hud.button_layouts(&sys);
        let fov = layouts.iter().find(|b| b.id == HudBtnId::EnemyFov).expect("EnemyFov button");
        let walk = layouts.iter().find(|b| b.id == HudBtnId::WalkOverlay).expect("WalkOverlay button");
        // WalkOverlay sits cleanly to the left of EnemyFov without overlapping it.
        assert!(walk.rect.x + walk.rect.w < fov.rect.x);
        assert_eq!(walk.rect, hud.walk_overlay_button_rect());

        let cx = walk.rect.x as f32 + walk.rect.w as f32 * 0.5;
        let cy = walk.rect.y as f32 + walk.rect.h as f32 * 0.5;
        assert!(hud.hits_interactive(&sys, cx, cy));

        let down = Event::MouseButtonDown {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: cx,
            y: cy,
        };
        let up = Event::MouseButtonUp {
            timestamp: 1,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: cx,
            y: cy,
        };
        assert_eq!(hud.handle_event(&down, &sys), None);
        assert_eq!(hud.handle_event(&up, &sys), Some(UiAction::ToggleWalkOverlay));
        assert!(hud.show_walk_overlay);

        assert_eq!(hud.handle_event(&down, &sys), None);
        assert_eq!(hud.handle_event(&up, &sys), Some(UiAction::ToggleWalkOverlay));
        assert!(!hud.show_walk_overlay);
    }

    #[test]
    fn paused_badge_renders_top_center_when_paused() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        hud.draw_cursor = false;

        let cam = Camera::centered_on(
            (scene.backdrop.width as f32 / 2.0, scene.backdrop.height as f32 / 2.0),
            (1024, 768),
            1.0,
        );
        let mut render_top_center = |paused: bool, show_walk: bool| -> Vec<u8> {
            let mut canvas = Canvas::from_surface(
                sdl3::surface::Surface::new(1024, 768, sdl3::pixels::PixelFormat::ABGR8888).unwrap(),
            )
            .unwrap();
            let tc = canvas.texture_creator();
            let mut tex = UiTextures::new(&tc);
            let mut tr = TextRenderer::new(&tc);
            hud.paused = paused;
            hud.show_walk_overlay = show_walk;
            canvas.set_draw_color(Color::RGBA(0, 0, 0, 255));
            canvas.clear();
            hud.draw(&mut canvas, &mut tex, &mut tr, &sys, &cam, 0).unwrap();
            let shot = canvas
                .read_pixels(Some(sdl3::rect::Rect::new(400, 0, 224, 64)))
                .unwrap()
                .convert_format(sdl3::pixels::PixelFormat::RGBA32)
                .unwrap();
            let (w, h, pitch) = (shot.width() as usize, shot.height() as usize, shot.pitch() as usize);
            shot.with_lock(|px| {
                (0..h).flat_map(|y| px[y * pitch..y * pitch + w * 4].to_vec()).collect()
            })
        };

        let unpaused_px = render_top_center(false, false);
        let paused_px = render_top_center(true, true);
        assert_ne!(unpaused_px, paused_px, "paused=true should render a visible top-center PAUSED badge");
    }
}
