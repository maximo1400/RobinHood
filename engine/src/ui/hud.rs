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

use crate::actions::Order;
use crate::formats::backdrop::{Image565, read_images};
use crate::formats::bfn::BitmapFont;
use crate::formats::sres::{ResBody, ResImage};
use crate::gamedata::{GameData, mode_dir};
use crate::render::Camera;
use crate::scene::{Scene, SpriteKind};
use crate::script::world::Objective;
use crate::text::{TextRenderer, TextSystem, mission_to_red_code, wrap_text};
use crate::ui::UiAction;
use crate::ui::assets::{
    BTN_CLOVER, BTN_CROUCH, BTN_SCROLL_DOWN, BTN_SCROLL_UP, BTN_FOV, BTN_HORN, BTN_LEAVE_MISSION, BTN_MENU, BTN_MINIMAP_TOGGLE, BTN_OBJECTIVES, BTN_SELECT_TEAM, BTN_PLAN_QUICK,
    BTN_SELECT_ALL, BTN_STAND, BTN_ZOOM_IN, BTN_ZOOM_OUT, CUR_ATTACK, CUR_ATTACK_RED, CUR_BLOCKED,
    CUR_CANCEL_X, CUR_DEFAULT, CUR_DOOR, CUR_GIVE_MONEY, CUR_GIVE_MONEY_SHORT, CUR_HAND, CUR_HAND_DISABLED, CUR_HOVER_UI, CUR_JUMP_DOWN,
    CUR_JUMP_UP, CUR_KO, CUR_LOCKED, CUR_PICK_LOCK, CUR_PICK_LOCK_NO, CUR_RUN, CUR_SELECT_HEROES, CUR_TALK, CUR_TARGET_GREEN,
    CUR_TARGET_HANDLE, CUR_TARGET_KICK, CUR_TARGET_MECHANISM, CUR_TARGET_RED, CUR_TARGET_SKILL, CUR_WALK, HUD_BOTTOM_CENTER, HUD_BOTTOM_FILLER, HUD_BOTTOM_LEFT,
    HUD_BOTTOM_RIGHT, HUD_TOP_LEFT, HUD_TOP_RIGHT, MINIMAP_SCROLL_FRAME, PIC_HP_DARK,
    PIC_ITEM_MARKER_ARROW, PICC_ACTION_ICONS, PICC_MINIMAP, PORTRAIT_JOHN, PORTRAIT_MARIAN, PORTRAIT_MERRY_A, PORTRAIT_MERRY_B,
    PORTRAIT_MERRY_C, PORTRAIT_ROBIN, PORTRAIT_STUTELEY, PORTRAIT_TUCK, PORTRAIT_WILL, RectI,
    UiTextures, WidgetState, bttn_size, menu_text, slot_for_bttn, slot_for_rdo_index,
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
    /// Tie up a knocked-out man (`CUR 0x66`) [bin].
    Tie,
    /// Finishing blow, a bloody dagger ([`super::dagger`]): true with Ctrl held, false (grey) as a hint
    /// that the key is missing **[eng, user choice]**.
    Finish(bool),
    /// Greyed-out hand with red arrow (`CUR 0x5c`): bonus the hero cannot take (`0x4b2a55`).
    InteractDisabled,
    Talk,
    Door,
    Locked,
    /// Locked door the only selected hero, a lock picker (skill 0x1c), can open (`CUR 0x60`).
    PickLock,
    /// Locked door he cannot pick (`CUR 0x61`).
    PickLockNo,
    Target,
    TargetRed,
    /// Armed item, green (true) or red: the item's own cursor (`FUN_004dd410`) [bin].
    Item(Order, bool),
    /// Armed bow over a character out of bow range: the hero walks into range, then shoots
    /// **[eng]** (Game.exe shows `TargetRed` and refuses). The green target `CUR 0x34` with the
    /// walk sandal `CUR 0x3a` shrunk into its lower-left corner ([`Self::badge`]).
    TargetWalk,
    Cancel,
    /// A jump / ladder the lead hero can take up (`CUR 0x42`) or down (`CUR 0x43`).
    JumpUp,
    JumpDown,
    /// Pay a beggar for information (`CUR 0x67`, `FUN_00470f70`) [obs].
    GiveMoney,
    /// Beggar, but the purse holds less than 50 (`CUR 0x68`, `FUN_00470f70`) [obs].
    GiveMoneyShort,
    /// `BOOM` target cursors of `RHElementTarget::vfunc+0x1c` (`0x4bb320` → `FUN_004baff0`, by
    /// `target+0x168` flags in this priority) [bin]: skill-`0x17` target `CUR 0x70`, ...
    TargetSkill,
    /// ... kick target `CUR 0x112` (boot; `CUR 0xb6`, a fist, when `vfunc+0xf8` (armoured) holds),
    TargetKick,
    /// ... lever / drawbridge / portcullis mechanism `CUR 0xc5` (sword: the scripts answer
    /// `ActivatedBySword`, the hero cuts the rope),
    TargetMechanism,
    /// ... handle / search `CUR 0xc6` (cog wheel); a take target keeps `CUR 0x5b` ([`Self::Interact`]).
    TargetHandle,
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
            Self::Tie => super::assets::CUR_TIE,
            Self::Finish(true) => super::dagger::CUR_FINISH,
            Self::Finish(false) => super::dagger::CUR_FINISH_NO_KEY,
            Self::InteractDisabled => CUR_HAND_DISABLED,
            Self::Talk => CUR_TALK,
            Self::Door => CUR_DOOR,
            Self::Locked => CUR_LOCKED,
            Self::PickLock => CUR_PICK_LOCK,
            Self::PickLockNo => CUR_PICK_LOCK_NO,
            Self::Target => CUR_TARGET_GREEN,
            Self::Item(order, ok) => {
                let (green, red) = item_cursor(order).unwrap_or((CUR_HAND, CUR_CANCEL_X));
                if ok { green } else { red }
            }
            Self::TargetRed => CUR_TARGET_RED,
            Self::TargetWalk => CUR_TARGET_GREEN,
            Self::Cancel => CUR_CANCEL_X,
            Self::JumpUp => CUR_JUMP_UP,
            Self::JumpDown => CUR_JUMP_DOWN,
            Self::GiveMoney => CUR_GIVE_MONEY,
            Self::GiveMoneyShort => CUR_GIVE_MONEY_SHORT,
            Self::TargetSkill => CUR_TARGET_SKILL,
            Self::TargetKick => CUR_TARGET_KICK,
            Self::TargetMechanism => CUR_TARGET_MECHANISM,
            Self::TargetHandle => CUR_TARGET_HANDLE,
        }
    }

    /// Second `CUR ` drawn over [`Self::cur_id`] for composite cursors **[eng]**: `(id, scale)`,
    /// drawn with its bottom-left at the main cursor's bottom-left (`UiTextures::draw_cursor_badge`).
    pub fn badge(self) -> Option<(u32, f32)> {
        match self {
            Self::TargetWalk => Some((CUR_WALK, CURSOR_BADGE_SCALE)),
            _ => None,
        }
    }
}

/// Green and red `CUR ` of an armed item (`FUN_004dd410`) [bin].
pub fn item_cursor(order: Order) -> Option<(u32, u32)> {
    Some(match order {
        Order::ThrowPurse => (0x64, 0x65),
        Order::Heal => (0x69, 0x6a),
        Order::Strangle => (0xa9, 0xaa),
        Order::SetAle => (0xab, 0xac),
        Order::ThrowNet => (0xad, 0xae),
        Order::ThrowWasps => (0xaf, 0xb0),
        Order::ThrowApple => (0xb1, 0xb2),
        Order::Catapult => (0xb3, 0xb4),
        Order::EatMeat => (0xb6, 0xb7),
        _ => return None,
    })
}

/// Scale of a composite cursor's badge ([`CursorKind::badge`]): the `22×32` sandal at `0.75`
/// (`16×24`) fills the lower-left corner of the `46×51` target without covering its centre **[eng]**.
pub const CURSOR_BADGE_SCALE: f32 = 0.75;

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
    /// Saved by a four-leaved clover and lying knocked out (`Scene::hero_lucky`).
    pub lucky: bool,
    /// Map position of the enemy holding this lucky hero (`Scene::lucky_captor`): the portrait shows
    /// the "show captor" button instead of the clover button (`0x5d8dfa..0x5d8eb2`).
    pub captor: Option<(f32, f32)>,
    /// Filled QuickAction slots (`FUN_004d2300(pc, 0..=2)`), set by [`Hud::sync_quick_actions`].
    pub quick: [bool; 3],
    /// Icon of each filled slot (`DEFAULT.RES PICC 0x10` frame: the sub-type of the slot's marker
    /// titbit, `0x5c7fb0(+0x538[slot])`) [bin].
    pub quick_icon: [Option<u16>; 3],
    pub world_pos: (f32, f32),
    /// Experience levels `[combat, archery]` (`0x51d4e0`, the PC's member object `+0x1c4`), the
    /// archery one only for a hero with a bow slot; shown in the portrait tooltip **[eng: Game.exe
    /// displays no level]**.
    pub levels: Option<(i32, Option<i32>)>,
}

/// A widget on a portrait card (`RHWidgetPortrait`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PortraitWidget {
    /// Clover / show-captor button of portrait `.0` (`[portrait+0x5fc]` / `[portrait+0x6c8]`).
    Clover(usize),
    /// QuickAction slot button `.1` of portrait `.0` (`[portrait+0x97c + slot * 0x104]`, `TEXT [286]`).
    Quick(usize, usize),
}

/// One action-slot button of a hero, drawn in the strip under his portrait (G/H/J).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudActionSlot {
    /// Hero sprite owning the slot (every portrait carries its own strip of slots).
    pub hero: usize,
    /// Slot index 0..=2 (profile `+0x48 + slot * 4`).
    pub slot: usize,
    /// Item / action number in the slot (1 bow, 3 strong punch, 16 heal, ...).
    pub item: u32,
    /// Ammunition or charges left, for items that are used up (arrows, heal charges, ...).
    pub count: Option<u16>,
    /// Starting ammunition of the slot (profile `+0x54 + slot * 2`), shown as `count/max`.
    pub max: Option<u16>,
    /// The engine implements this slot's order (`Scene::slot_order`) and the hero is up; others are
    /// drawn disabled.
    pub usable: bool,
    /// The slot's order is the armed one.
    pub armed: bool,
    /// `DEFAULT.RES RDO` button showing the slot ([`slot_icon_rdo`]); `None` falls back to the
    /// `PICC 0xf3` requirement icons.
    pub icon: Option<u32>,
    /// `(x offset, width)` of the button inside the 112 px strip ([`slot_tiles`]).
    pub tile: (i32, i32),
}

/// Height of a hero's slot strip: one row of `RDO` buttons (`40×35`, `32×35` or `56×35`) right under
/// his `112×50` portrait. `FUN_005d6940` lays a portrait out at `y = H − 111 .. H − 61` and its slot
/// buttons at `y = H − 61 .. H − 26`, sharing the portrait's `x .. x + 112` **[bin]**.
pub const SLOT_STRIP_H: i32 = 35;
/// Gap between the slot strip and the bottom of the window **[eng]** (the original leaves 26 px for
/// a row of its own there).
const SLOT_STRIP_BOTTOM: i32 = 8;
/// Leftmost portrait card x: right of the bottom-left Select All (`BTTN 0xf0`, `8 + 128`) **[eng]**.
const PORTRAIT_MIN_X: i32 = 144;
/// Space kept right of the portrait row for the bottom-right Horn (`BTTN 0x17`) **[eng]**.
const PORTRAIT_RIGHT_MARGIN: i32 = 72;
/// Portrait card size (`RHWidgetPortrait`, `112×50`, `FUN_005d6940`) [bin].
const PORTRAIT_W: i32 = 112;
const PORTRAIT_H: i32 = 50;
/// Size of the portrait carousel arrows `BTTN 0xb8` / `0xb9` (`31×72`, DEFAULT.RES) [obs].
const PORTRAIT_ARROW_W: i32 = 31;
const PORTRAIT_ARROW_H: i32 = 72;
/// Gap between an arrow and the nearest card, and between cards in carousel mode **[eng]**.
const PORTRAIT_ARROW_GAP: i32 = 4;
const PORTRAIT_CAROUSEL_GAP: i32 = 6;

/// Where the portrait row goes ([`Hud::portrait_layout`]).
#[derive(Debug, Clone, Default)]
struct PortraitLayout {
    /// `(hero index, card rect)` of every shown portrait, left to right.
    cards: Vec<(usize, RectI)>,
    /// `(left, right)` carousel arrow rects, when the band does not fit the row.
    arrows: Option<(RectI, RectI)>,
    /// How many cards the carousel shows (all of them without arrows).
    visible: usize,
}

/// Slot buttons `(x offset, width)` inside the 112 px strip (`FUN_005d6940`): three buttons
/// `0..40 / 40..72 / 72..112`, or two `0..56 / 56..112` when the third slot is empty (`FUN_0048fa30`
/// calls `FUN_005d9920` when `profile+0x50 == 0`, which sets `+0xca8` and re-lays the portrait) **[bin]**.
pub fn slot_tiles(two: bool) -> &'static [(i32, i32)] {
    if two { &[(0, 56), (56, 56)] } else { &[(0, 40), (40, 32), (72, 40)] }
}

/// The `RDO` slot buttons of each character and the profile item each one shows. `FUN_00492f50`
/// picks the button by the profile's name and the slot (`"Robin des bois"` / `"Robin des villes"`
/// `0x4c..0x4e`, `"Petit Jean"` `0x2b..0x2d`, `"Frere Tuck"` `0x4f..0x51`, `"Stutely"` `0x55..0x57`,
/// `"Will Ecarlate"` `0x58..0x5a`, `"Lady Marianne"` `0x52..0x54`, `"Paysan A"` `0xc0, 0xc1`,
/// `"Paysan B"` `0x74, 0x75`, `"Paysan C"` `0xc2, 0xc3`; any other name: none) **[bin]**. Keyed here
/// by the portrait `BTTN`; the items are `profile.cpf` `+0x48..+0x50` of each PC **[data]**, and the
/// art matches them (arrow, fist, purse, whistle, leg-up, wasps' nest, ...) **[obs]**.
const HERO_SLOT_ART: [(u32, [(u32, u32); 3]); 9] = [
    (PORTRAIT_ROBIN.0, [(1, 0x4c), (2, 0x4d), (4, 0x4e)]),
    (PORTRAIT_JOHN.0, [(20, 0x2b), (3, 0x2c), (10, 0x2d)]),
    (PORTRAIT_TUCK.0, [(19, 0x4f), (12, 0x50), (14, 0x51)]),
    (PORTRAIT_MARIAN.0, [(1, 0x52), (16, 0x53), (15, 0x54)]),
    (PORTRAIT_STUTELEY.0, [(17, 0x55), (11, 0x56), (18, 0x57)]),
    (PORTRAIT_WILL.0, [(5, 0x58), (8, 0x59), (7, 0x5a)]),
    (PORTRAIT_MERRY_A.0, [(1, 0xc0), (6, 0xc1), (0, 0)]),
    (PORTRAIT_MERRY_B.0, [(11, 0x74), (16, 0x75), (0, 0)]),
    (PORTRAIT_MERRY_C.0, [(20, 0xc2), (13, 0xc3), (0, 0)]),
];

/// `RDO` button of slot `slot` holding `item` on the hero with portrait `portrait_bttn`: the
/// character's own button (`FUN_00492f50`) **[bin]**, or, when the slot holds an item that character
/// does not carry in `profile.cpf`, the first button showing that item **[inf]**.
pub fn slot_icon_rdo(portrait_bttn: u32, slot: usize, item: u32) -> Option<u32> {
    if item == 0 {
        return None;
    }
    HERO_SLOT_ART
        .iter()
        .find(|(p, _)| *p == portrait_bttn)
        .and_then(|(_, art)| art.get(slot))
        .filter(|&&(it, _)| it == item)
        .or_else(|| HERO_SLOT_ART.iter().flat_map(|(_, art)| art.iter()).find(|&&(it, _)| it == item))
        .map(|&(_, id)| id)
}

/// `RDO` slot-button image (7 states, `mask 0x7f`) for a slot's state **[obs: art]**: `s0` greyed
/// (disabled), `s1` normal, `s2` lit (hover), `s3` armed (green corner arrows), `s4` armed + hover,
/// `s5` armed + pressed, `s6` pressed.
fn slot_rdo_state(usable: bool, armed: bool, hover: bool, pressed: bool) -> u8 {
    match (usable, armed) {
        (false, _) => 0,
        (true, true) if pressed => 5,
        (true, true) if hover => 4,
        (true, true) => 3,
        (true, false) if pressed => 6,
        (true, false) if hover => 2,
        (true, false) => 1,
    }
}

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

/// `PICC 0xf3` frame showing an action item (`FUN_005dcb10`, the requirement-icon mapping); the slot
/// fallback when no `RDO` button shows the item (frame 0 is the "?" plate).
fn action_item_frame(item: u32) -> Option<usize> {
    match item {
        1 => Some(1),
        2 | 3 => Some(7),
        9 => Some(5),
        13 | 14 => Some(9),
        _ => None,
    }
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
    PlanQuickAction,
    MinimapToggle,
    EnemyFov,
    WalkOverlay,
    ZoomIn,
    ZoomOut,
    Horn,
    LeaveMission,
    /// Sherwood HQ campaign button: `+0x22b0` `BTTN 0xfb` "Select mission" `[297]`, or `+0x21e4`
    /// `BTTN 0xf1` "Select team" `[299]` once a mission is chosen.
    Campaign,
    /// Portrait carousel arrows (`hud+0x1c48` `BTTN 0xb8` / `hud+0x1d14` `BTTN 0xb9`): rotate the
    /// portrait row by one (`FUN_0055ed40` / `FUN_0055ed70`) [bin]. Shown only when the band does
    /// not fit ([`Hud::portrait_layout`]).
    PortraitsLeft,
    PortraitsRight,
}

#[derive(Debug, Clone, Copy)]
struct HudButtonLayout {
    id: HudBtnId,
    res_id: Option<u32>,
    rect: RectI,
    tooltip_idx: Option<usize>,
    fallback_tip: &'static str,
}

/// Minimap dot category (`RHminimap.cpp` `0x54b8ee..0x54bb27`, `DEFAULT.RES PICC 0x1e`) [obs].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MinimapDotKind {
    /// Blipped NPC (`actor+8 != 0`, `PICC 0x1e` frame 3 — grey).
    Blipped,
    /// Unblipped enemy soldier (`PICC 0x1e` frame 4 — red).
    Enemy,
    /// Unblipped boss/armoured enemy (`PICC 0x1e` frame 7 — purple).
    Boss,
    /// Unblipped allied soldier or extra PC (`PICC 0x1e` frame 10 — green).
    Ally,
    /// Unblipped civilian (`PICC 0x1e` frame 13 — blue).
    Civilian,
}

/// Reveal delay of one minimap entry (`FUN_0054a440` / `FUN_0054b4c0`: `+0xdc = 0x19`) [obs].
pub const REVEAL_STEP_TICKS: u32 = 25;
/// Delay after the last entry of the queue (`+0xdc = 0x32`) [obs].
pub const REVEAL_LAST_TICKS: u32 = 50;

/// One scroll on the minimap reveal queue (`RHMinimap +0xd0`, 8-byte `(object, shown)` entries).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RevealEntry {
    /// `SKRO` scroll index.
    pub scroll: usize,
    /// Map position (follows an NPC carrying the scroll, `FUN_004ba5d0` marker) [inf].
    pub pos: (f32, f32),
    /// Marker drawn (`entry+4`).
    pub shown: bool,
}

/// Scroll locations a beggar sold, revealed one by one on the minimap (`RHminimap.cpp`).
///
/// `FUN_0054a440` queues each scroll once (`FUN_0054ae90`) and sets the timer to 25 ticks;
/// `FUN_00549f50` opens a hidden minimap in the screen centre (`+0xe0` / `+0xe1`, rect `+0xe4`
/// placed at `(screen - size) / 2`; `FUN_0054b150(1, 0)` = animated show). Each tick
/// (`FUN_0054b4c0`) the timer counts down; at 0 the next hidden entry is shown with 25 ticks
/// (50 for the last one); with all shown, the queue is cleared and a minimap opened for it closes
/// again (`FUN_0054b150(0, 0)`). Shown entries draw `PICC 0x1e` frame `0x12` at their position
/// (`FUN_0054b490` → `FUN_0054b5e0`) [obs]. The original does not move the camera [obs].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MinimapReveal {
    pub entries: Vec<RevealEntry>,
    /// Ticks to the next step (`+0xdc`).
    pub timer: u32,
    /// The minimap was hidden and is shown centred for this reveal (`+0xe0` / `+0xe1`).
    pub popped: bool,
}

impl MinimapReveal {
    /// True while scrolls are queued.
    pub fn active(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Queue `scrolls` (`FUN_0054a440` per scroll); returns true if any was new.
    pub fn push(&mut self, scrolls: &[(usize, (f32, f32))]) -> bool {
        let mut added = false;
        for &(scroll, pos) in scrolls {
            if self.entries.iter().any(|e| e.scroll == scroll) {
                continue;
            }
            self.entries.push(RevealEntry { scroll, pos, shown: false });
            self.timer = REVEAL_STEP_TICKS;
            added = true;
        }
        added
    }

    /// One 40 ms tick (`FUN_0054b4c0`). Returns true when the queue just finished and a minimap
    /// popped open for it must close.
    pub fn tick(&mut self) -> bool {
        let mut close = false;
        if self.timer == 0 && !self.entries.is_empty() {
            match self.entries.iter().position(|e| !e.shown) {
                None => {
                    self.entries.clear();
                    close = std::mem::take(&mut self.popped);
                }
                Some(i) => {
                    self.entries[i].shown = true;
                    self.timer = if i + 1 == self.entries.len() {
                        REVEAL_LAST_TICKS
                    } else {
                        REVEAL_STEP_TICKS
                    };
                }
            }
        }
        self.timer = self.timer.saturating_sub(1);
        close
    }
}

/// In-game HUD overlay and mouse/keyboard UI router.
pub struct Hud {
    pub mission_name: String,
    pub map_size: (u32, u32),
    pub minimap: Option<Image565>,
    minimap_key: String,
    pub heroes: Vec<HudHero>,
    /// Action slots of every hero, the lead's first ([`Self::sync_action_slots`]).
    pub action_slots: Vec<HudActionSlot>,
    /// Lead hero (the one G/H/J arm first); his slots come first.
    pub action_owner: Option<usize>,
    pub actor_dots: Vec<((f32, f32), MinimapDotKind)>,
    pub objectives: Vec<HudObjective>,
    pub show_objectives: bool,
    pub show_minimap: bool,
    /// Beggar scroll reveal on the minimap ([`MinimapReveal`]).
    pub reveal: MinimapReveal,
    pub crouching: bool,
    pub show_enemy_fov: bool,
    /// Whether the accessible walk-areas & pathing-graph overlay is toggled on.
    pub show_walk_overlay: bool,
    /// The leave-the-mission button (`+0x27d0`, `BTTN 0x119`) is shown: enabled after a victory
    /// (`FUN_0050eca0(1)`, `script::host::VictoryGate`).
    pub leave_mission: bool,
    /// In the Sherwood HQ: `Some(chosen)`, `chosen` = a mission was picked on the campaign map
    /// (`campaign+0x17c != 0`). The HUD then shows the campaign button in place of the minimap
    /// toggle: `0x514424` shows `+0x22b0` ("Select mission", `BTTN 0xfb`) with no chosen mission
    /// and `+0x21e4` ("Select team", `BTTN 0xf1`) with one; both share one rect (`0x50d0ae` /
    /// `0x50d259`). `+0x22b0` runs the campaign map (`0x510cc8` → `FUN_0050e880` →
    /// `FUN_00525de0`) [bin]. `None` outside the HQ.
    pub hq_campaign: Option<bool>,
    /// Whether a QuickAction is saved or pending save (shows ready ring on Horn button).
    pub quick_action_ready: bool,
    /// Whether a QuickAction sequence is currently playing.
    pub quick_action_playing: bool,
    /// QuickAction slot being planned (plan mode, `HUD +0x59` / `+0x355c`).
    pub quick_planning: Option<usize>,
    /// Whether gameplay is currently paused (shows a top-center `"PAUSED"` badge).
    pub paused: bool,
    /// Whether Robin's purse (`Order::ThrowPurse`) can be armed (`FUN_00456d20`: requires `£50` in
    /// campaign missions; unrestricted in standalone missions).
    pub purse_available: bool,
    /// Four-leaved clovers held by the band (`Scene::clovers()`, campaign counter 0;
    /// `Game.exe` `FUN_004c8140` formats `Level.res TEXT 0xf443b[245]` `"Clover: %i"`).
    pub clovers: i32,
    /// The band's money (campaign counter 1 plus this mission's takings and thrown purses), shown
    /// with `Level.res TEXT 0xf443b[244]` `"Money: £%i"` (`FUN_004c8140`) **[bin]**; set by the game.
    pub money: i32,
    pub cursor: CursorKind,
    pub draw_cursor: bool,
    /// Pointer in the HUD's logical coordinates (window pixels divided by [`Self::ui_scale`]).
    pub mouse_pos: (f32, f32),
    /// UI magnification **[eng]** (`MenuSettings::ui_scale`): the HUD is laid out and hit-tested
    /// in window pixels divided by this (`UiTextures::with_ui_scale`); map picks multiply back.
    pub ui_scale: f32,
    last_view: (i32, i32),
    dragging_minimap: bool,
    pressed_btn: Option<HudBtnId>,
    pressed_hero: Option<usize>,
    hovered_btn: Option<HudBtnId>,
    hovered_hero: Option<usize>,
    /// `(hero, slot)` of the pressed / hovered action slot.
    pressed_slot: Option<(usize, usize)>,
    hovered_slot: Option<(usize, usize)>,
    pressed_widget: Option<PortraitWidget>,
    hovered_widget: Option<PortraitWidget>,
    /// Portrait carousel rotation (`portrait bar +0x34`, kept `mod` the hero count by
    /// `FUN_0055ed40` / `FUN_0055ed70`) [bin]: hero `i` sits in column `(i - scroll) mod n`.
    pub portrait_scroll: usize,
    /// Heroes selected at the last [`Self::sync_from_scene`], to spot newly selected ones and
    /// scroll the carousel to them **[eng]**.
    portrait_sel_seen: Vec<usize>,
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
            reveal: MinimapReveal::default(),
            crouching: false,
            show_enemy_fov: false,
            show_walk_overlay: false,
            leave_mission: false,
            hq_campaign: None,
            quick_action_ready: false,
            quick_action_playing: false,
            quick_planning: None,
            paused: false,
            purse_available: true,
            clovers: scene.clovers(),
            money: scene.campaign_money.unwrap_or(0).max(0),
            cursor: CursorKind::Default,
            draw_cursor: true,
            mouse_pos: (512.0, 384.0),
            ui_scale: 1.0,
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
            pressed_widget: None,
            hovered_widget: None,
            portrait_scroll: 0,
            portrait_sel_seen: Vec::new(),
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

    /// A beggar sold scroll locations (`BeggarEvent::Paid`): queue them on the minimap and, if the
    /// minimap is hidden, open it centred on the screen until the reveal ends (`FUN_00549f50`).
    pub fn reveal_scrolls(&mut self, scene: &Scene, scrolls: &[usize]) {
        let items: Vec<(usize, (f32, f32))> = scrolls
            .iter()
            .filter_map(|&i| scene.world.scrolls.scrolls.get(i).map(|s| (i, (s.x as f32, s.y as f32))))
            .collect();
        if !self.reveal.push(&items) {
            return;
        }
        if !self.show_minimap {
            self.show_minimap = true;
            self.reveal.popped = true;
        }
    }

    /// Advance the minimap reveal by one simulation tick (`FUN_0054b4c0`).
    pub fn tick_reveal(&mut self) {
        if self.reveal.tick() {
            self.show_minimap = false;
        }
    }

    /// Restore a saved beggar minimap reveal queue (`FUN_00549650` load path).
    pub fn restore_reveal(&mut self, reveal: MinimapReveal) {
        if reveal.popped && reveal.active() {
            self.show_minimap = true;
        }
        self.reveal = reveal;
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

    /// Synchronize hero positions, selection state, clovers, and actor blips from `scene`.
    pub fn sync_from_scene(&mut self, scene: &Scene, selected_sprites: &[usize], tick: u64) {
        self.map_size = (scene.backdrop.width.max(1), scene.backdrop.height.max(1));
        self.clovers = scene.clovers();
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
                lucky: scene.hero_lucky(sprite_idx),
                captor: scene.lucky_captor(sprite_idx).map(|c| scene.feet_of(c)),
                quick: [false; 3],
                quick_icon: [None; 3],
                world_pos: pos,
                levels: scene.actions.experience.get(&sprite_idx).map(|e| {
                    let bow = scene
                        .actions
                        .heroes
                        .get(&sprite_idx)
                        .and_then(|h| h.stats.as_ref())
                        .is_some_and(|st| st.slots.contains(&1));
                    (e.level[0], bow.then_some(e.level[1]))
                }),
            });
        }

        self.follow_selection(selected_sprites);

        for e in &mut self.reveal.entries {
            if let Some(sc) = scene.world.scrolls.scrolls.get(e.scroll) {
                e.pos = (sc.x as f32, sc.y as f32);
            }
        }

        self.actor_dots.clear();
        for (si, s) in scene.sprites.iter().enumerate() {
            if s.kind != SpriteKind::Actor || s.hidden {
                continue;
            }
            let pos = s
                .motion
                .as_deref()
                .map(|m| m.pos)
                .or_else(|| s.walk_state(tick).map(|w| (w.pos.0 as f32, w.pos.1 as f32)))
                .unwrap_or((s.pos.0 as f32, s.pos.1 as f32));
            let kind = if scene.is_blipped(si) {
                MinimapDotKind::Blipped
            } else {
                match scene.actor_of_sprite(si) {
                    Some(a) if a.kind == crate::formats::actors::ActorKind::Civilian => MinimapDotKind::Civilian,
                    Some(a) if a.ally || a.kind == crate::formats::actors::ActorKind::Pc => MinimapDotKind::Ally,
                    Some(a) if a.class_code.as_deref().is_some_and(|c| c.starts_with("VP")) => MinimapDotKind::Boss,
                    _ => MinimapDotKind::Enemy,
                }
            };
            self.actor_dots.push((pos, kind));
        }
    }

    /// Fill the slot strip under every hero's portrait (the slot buttons are children of each
    /// `RHWidgetPortrait`, `FUN_0048fa30`, so every portrait always shows its own) **[bin]**. The lead
    /// (first selected hero with an implemented slot, as G/H/J arm it) is listed first. `armed` marks
    /// the slot holding the armed order (on the hero who would fire it).
    pub fn sync_action_slots(&mut self, scene: &Scene, selected: &[usize], armed: Option<crate::actions::Order>) {
        self.action_slots.clear();
        let lead = selected
            .iter()
            .copied()
            .find(|&h| (0..3).any(|k| scene.slot_order(h, k).is_some()))
            .or_else(|| selected.first().copied());
        self.action_owner = lead;
        let armed_hero = armed.and_then(|o| scene.armed_hero(selected, o));
        let mut order: Vec<(usize, u32)> = self.heroes.iter().map(|h| (h.sprite_idx, h.bttn_id)).collect();
        if let Some(p) = order.iter().position(|&(h, _)| Some(h) == lead) {
            let x = order.remove(p);
            order.insert(0, x);
        }
        for (h, bttn) in order {
            let Some(hero) = scene.actions.heroes.get(&h) else { continue };
            let Some(stats) = hero.stats.as_ref() else { continue };
            let tiles = slot_tiles(stats.slots[2] == 0);
            let down = hero.down();
            for (k, &item) in stats.slots.iter().enumerate() {
                if item == 0 || k >= tiles.len() {
                    continue;
                }
                let o = scene.slot_order(h, k);
                let usable =
                    !down && o.is_some() && (o != Some(crate::actions::Order::ThrowPurse) || self.purse_available);
                let counted = action_item_counted(item);
                self.action_slots.push(HudActionSlot {
                    hero: h,
                    slot: k,
                    item,
                    count: counted.then(|| hero.ammo[k]),
                    max: counted.then(|| stats.ammo[k].max(hero.ammo[k])),
                    usable,
                    armed: usable && ((o == armed && armed_hero == Some(h))
                        || (o == Some(Order::Shield) && scene.shield_raised(h))),
                    icon: slot_icon_rdo(bttn, k, item),
                    tile: tiles[k],
                });
            }
        }
    }

    /// Screen rectangle of the lead hero's action-slot button for `slot` (0..=2), if shown.
    pub fn action_slot_rect(&self, slot: usize) -> Option<RectI> {
        let owner = self.action_owner?;
        self.hero_slot_rect(owner, slot)
    }

    /// Screen rectangle of `hero`'s action-slot button for `slot`, if shown.
    pub fn hero_slot_rect(&self, hero: usize, slot: usize) -> Option<RectI> {
        self.action_slot_rects()
            .into_iter()
            .find(|(s, _)| s.hero == hero && s.slot == slot)
            .map(|(_, r)| r)
    }

    /// Slot buttons: each in the strip right under its hero's portrait card, sharing its `x` and
    /// width (`FUN_005d6940`) **[bin]**.
    fn action_slot_rects(&self) -> Vec<(HudActionSlot, RectI)> {
        let cards = self.portrait_rects();
        self.action_slots
            .iter()
            .filter_map(|s| {
                let i = self.heroes.iter().position(|h| h.sprite_idx == s.hero)?;
                let card = cards.iter().find(|c| c.0 == i)?.1;
                Some((*s, RectI::new(card.x + s.tile.0, card.y + card.h, s.tile.1, SLOT_STRIP_H)))
            })
            .collect()
    }

    fn slot_hit(&self, x: f32, y: f32) -> Option<HudActionSlot> {
        self.action_slot_rects()
            .into_iter()
            .find(|(_, r)| r.contains(x, y))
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
    /// scene target for the `selected` heroes and the `armed` order
    /// ([`crate::game::context_cursor_with_modifier`]).
    pub fn update_cursor_for_scene(
        &mut self,
        scene: &Scene,
        cam: &Camera,
        tick: u64,
        selected: &[usize],
        armed: Option<crate::actions::Order>,
        modifier: bool,
        finish_key: bool,
    ) {
        let (mx, my) = self.mouse_pos;
        // Slots come and go with the selection: keep their hover current under a still mouse.
        self.hovered_slot = self.slot_hit(mx, my).map(|s| (s.hero, s.slot));
        if armed == Some(Order::Heal)
            && self.portrait_widget_at(mx, my).is_none()
            && let Some((slot, _)) = self.portrait_rects().into_iter().find(|(_, r)| r.contains(mx, my))
            && let Some(healer) = scene.armed_hero(selected, Order::Heal)
        {
            let patient = self.heroes[slot].sprite_idx;
            self.cursor = CursorKind::Item(Order::Heal, scene.can_order(healer, Order::Heal, patient).is_ok());
            return;
        }
        if self.hits_ui(mx, my) || self.hovered_btn.is_some() {
            self.cursor = CursorKind::HoverUi;
            return;
        }
        let (mx, my) = (mx * self.ui_scale, my * self.ui_scale);
        let p = (cam.x + mx / cam.zoom.max(0.01), cam.y + my / cam.zoom.max(0.01));
        self.cursor = crate::game::context_cursor_with_modifier(
            scene, self, selected, armed, p, tick, modifier,
        );
        // The dagger, or its grey hint where the plain click has nothing to do.
        if armed.is_none()
            && (finish_key || self.cursor == CursorKind::Cancel)
            && crate::game::finish_target(scene, selected, p, tick).is_some()
        {
            self.cursor = CursorKind::Finish(finish_key);
        }
    }

    /// Follow the pointer of a mouse event (logical UI coordinates) without any other HUD effect:
    /// the drawn cursor keeps moving while a modal popup takes the events **[eng]**.
    pub fn track_pointer(&mut self, event: &Event) {
        match *event {
            Event::MouseMotion { x, y, .. }
            | Event::MouseButtonDown { x, y, .. }
            | Event::MouseButtonUp { x, y, .. } => self.mouse_pos = (x, y),
            _ => {}
        }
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
        let (vw, vh) = self.last_view;
        let mw = mm.width as i32;
        let mh = mm.height as i32;
        if self.reveal.popped {
            // Opened by a beggar's reveal: centred on the screen (`FUN_00549f50`) [obs].
            return RectI::new((vw - mw) / 2, (vh - mh) / 2, mw, mh);
        }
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
        // Check portrait cards, carousel arrows & action buttons (some extend above vh - 80)
        let layout = self.portrait_layout();
        if layout.cards.iter().any(|(_, r)| r.contains(x, y))
            || layout.arrows.is_some_and(|(l, r)| l.contains(x, y) || r.contains(x, y))
        {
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
                let s = self.ui_scale.max(0.01);
                self.last_view = (((w as f32 / s).round() as i32).max(1), ((h as f32 / s).round() as i32).max(1));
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
                    self.pressed_slot = Some((s.hero, s.slot));
                    return None;
                }
                if let Some(w) = self.portrait_widget_at(x, y) {
                    self.pressed_widget = Some(w);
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
            // Right click on a QuickAction slot button clears it (msg 3); on the horn it clears every
            // hero's first QuickAction (`0x510d6e`: event 4 → msg 3, no hero, slot 0) [bin].
            Event::MouseButtonDown { mouse_btn: MouseButton::Right, x, y, .. } => {
                self.mouse_pos = (x, y);
                if let Some(PortraitWidget::Quick(i, s)) = self.portrait_widget_at(x, y)
                    && let Some(h) = self.heroes.get(i)
                    && h.quick[s]
                {
                    return Some(UiAction::ClearQuickAction(Some(h.sprite_idx), s));
                }
                if self.button_layouts(sys).iter().any(|b| b.id == HudBtnId::Horn && b.rect.contains(x, y)) {
                    return Some(UiAction::ClearQuickAction(None, 0));
                }
                None
            }
            Event::MouseButtonUp { mouse_btn: MouseButton::Left, x, y, clicks, .. } => {
                self.mouse_pos = (x, y);
                self.refresh_hover(sys, x, y);
                let was_dragging_mm = std::mem::take(&mut self.dragging_minimap);
                let pressed_hero = self.pressed_hero.take();
                let pressed_btn = self.pressed_btn.take();
                let pressed_slot = self.pressed_slot.take();
                let pressed_widget = self.pressed_widget.take();

                if was_dragging_mm {
                    return None;
                }
                if let Some(w) = pressed_widget {
                    return (self.portrait_widget_at(x, y) == Some(w)).then(|| self.widget_action(w)).flatten();
                }
                if let Some(k) = pressed_slot
                    && let Some(s) = self.slot_hit(x, y)
                    && (s.hero, s.slot) == k
                    && s.usable
                {
                    return Some(UiAction::ArmHeroSlot(s.hero, s.slot));
                }
                if let Some(slot) = pressed_hero
                    && let Some((_, rect)) = self.portrait_rects().into_iter().find(|(i, _)| *i == slot)
                    && rect.contains(x, y)
                    && let Some(h) = self.heroes.get(slot)
                {
                    // Double click on a portrait: centre the camera on that hero.
                    return Some(if clicks >= 2 {
                        UiAction::CenterOnHero(h.sprite_idx)
                    } else {
                        UiAction::SelectHero(h.sprite_idx)
                    });
                }
                if let Some(bid) = pressed_btn
                    && self
                        .button_layouts(sys)
                        .into_iter()
                        .any(|b| b.id == bid && b.rect.contains(x, y))
                {
                    return self.activate_button(bid);
                }
                None
            }
            _ => None,
        }
    }

    fn activate_button(&mut self, id: HudBtnId) -> Option<UiAction> {
        Some(match id {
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
            // `0x510891`: with a PC selected, the "Save QuickAction" key (`FUN_00513ff0`).
            HudBtnId::PlanQuickAction => UiAction::PlanQuickAction(None),
            HudBtnId::MinimapToggle => {
                self.show_minimap = !self.show_minimap;
                self.reveal.popped = false;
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
            HudBtnId::LeaveMission => UiAction::LeaveMission,
            HudBtnId::Campaign => UiAction::OpenCampaignMap,
            // `0x510c49` / `0x510c61` (left click) and `0x510ead` / `0x510ec5` (event 3) [bin].
            HudBtnId::PortraitsLeft => {
                self.rotate_portraits(-1);
                return None;
            }
            HudBtnId::PortraitsRight => {
                self.rotate_portraits(1);
                return None;
            }
        })
    }

    /// The pointer is over the Kneel (Crouch, `BTTN 0x02`) button: the retail console's `F11`
    /// condition (`0x5138da`: `hud+0x1ff8` = hover state 5 / 8) [bin].
    pub fn kneel_hovered(&self) -> bool {
        self.hovered_btn == Some(HudBtnId::Crouch)
    }

    fn refresh_hover(&mut self, sys: &TextSystem, x: f32, y: f32) {
        self.hovered_slot = self.slot_hit(x, y).map(|s| (s.hero, s.slot));
        self.hovered_widget = self.portrait_widget_at(x, y);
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

    pub fn portrait_rects(&self) -> Vec<(usize, RectI)> {
        self.portrait_layout().cards
    }

    /// Lay out the portrait row. A band that fits between Select All and the Horn is centred, the
    /// gap shrinking from 8 to 2 px **[eng]**. A bigger one becomes Game.exe's carousel
    /// (`FUN_0055ea80`): with more than 5 PCs it shows 5 columns, hero `i` in column
    /// `(i - scroll) mod n`, the rest hidden, and the `BTTN 0xb8` / `0xb9` arrows (`hud+0x1c48` at
    /// `x = 10`, `hud+0x1d14` at `x = W − 40`, `FUN_0050a670`) rotate it by one [bin]. The engine
    /// shows as many columns as the window holds and puts the arrows right beside the cards
    /// **[eng]** (Game.exe's fixed 5 columns at 1024 px leave no room for its centred layout here).
    fn portrait_layout(&self) -> PortraitLayout {
        let (vw, vh) = self.last_view;
        let n = self.heroes.len();
        if n == 0 {
            return PortraitLayout::default();
        }
        let (card_w, card_h) = (PORTRAIT_W, PORTRAIT_H);
        let n_i = n as i32;
        let left = PORTRAIT_MIN_X;
        let right = (vw - PORTRAIT_RIGHT_MARGIN).max(left + card_w);
        let avail = right - left;
        // Portrait, then its slot strip flush underneath (`FUN_005d6940`) **[bin]**.
        let y = vh - SLOT_STRIP_BOTTOM - SLOT_STRIP_H - card_h;
        if n_i * card_w + (n_i - 1) * 2 <= avail {
            let gap = if n_i * card_w + (n_i - 1) * 8 <= avail {
                8
            } else {
                ((avail - (n_i * card_w)) / (n_i - 1).max(1)).clamp(2, 8)
            };
            let total_w = n_i * card_w + (n_i - 1) * gap;
            // Nudge right of exact center when needed so Select All never clips portrait 0.
            let start_x = ((vw - total_w) / 2).max(left);
            let cards = (0..n).map(|i| (i, RectI::new(start_x + i as i32 * (card_w + gap), y, card_w, card_h))).collect();
            return PortraitLayout { cards, arrows: None, visible: n };
        }
        let gap = PORTRAIT_CAROUSEL_GAP;
        let side = PORTRAIT_ARROW_W + PORTRAIT_ARROW_GAP;
        let inner = avail - 2 * side;
        let visible = ((inner + gap) / (card_w + gap)).clamp(1, n_i - 1) as usize;
        let total_w = visible as i32 * card_w + (visible as i32 - 1) * gap;
        let start_x = ((vw - total_w) / 2).max(left + side).min(right - side - total_w);
        let scroll = self.portrait_scroll % n;
        let mut cards: Vec<(usize, RectI)> = (0..n)
            .filter_map(|i| {
                let col = (i + n - scroll) % n;
                (col < visible).then(|| (i, RectI::new(start_x + col as i32 * (card_w + gap), y, card_w, card_h)))
            })
            .collect();
        cards.sort_by_key(|(_, r)| r.x);
        // Arrows centred on the card + slot-strip column.
        let ay = y + (card_h + SLOT_STRIP_H - PORTRAIT_ARROW_H) / 2;
        let la = RectI::new(start_x - side, ay, PORTRAIT_ARROW_W, PORTRAIT_ARROW_H);
        let ra = RectI::new(start_x + total_w + PORTRAIT_ARROW_GAP, ay, PORTRAIT_ARROW_W, PORTRAIT_ARROW_H);
        PortraitLayout { cards, arrows: Some((la, ra)), visible }
    }

    /// Rotate the portrait carousel by `step` columns: `-1` = left arrow (`FUN_0055ed40`,
    /// `scroll = (scroll − 1 + n) mod n`), `+1` = right arrow (`FUN_0055ed70`) [bin]. Does nothing
    /// when the whole band fits (Game.exe: 5 PCs or fewer).
    pub fn rotate_portraits(&mut self, step: i32) {
        let n = self.heroes.len();
        if n == 0 || self.portrait_layout().arrows.is_none() {
            return;
        }
        let s = (self.portrait_scroll % n) as i64 + step as i64;
        self.portrait_scroll = s.rem_euclid(n as i64) as usize;
    }

    /// Mouse wheel `dy` at HUD point `(x, y)`: over the portrait row of a carousel it rotates the
    /// portraits (up = left arrow) instead of zooming the map **[eng]**. True when consumed.
    pub fn wheel_portraits(&mut self, x: f32, y: f32, dy: f32) -> bool {
        let layout = self.portrait_layout();
        let Some((la, ra)) = layout.arrows else { return false };
        if dy == 0.0 {
            return false;
        }
        let bar = RectI::new(la.x, la.y.min(layout.cards.first().map_or(la.y, |c| c.1.y)), ra.x + ra.w - la.x, PORTRAIT_ARROW_H.max(PORTRAIT_H + SLOT_STRIP_H));
        if !bar.contains(x, y) {
            return false;
        }
        self.rotate_portraits(if dy > 0.0 { -1 } else { 1 });
        true
    }

    /// Scroll the carousel so a newly selected hero (portrait click, hotkey, click on the map) is
    /// shown, by the fewest columns **[eng]** (Game.exe leaves the rotation to the arrows).
    pub fn follow_selection(&mut self, selected: &[usize]) {
        let fresh = selected.iter().copied().find(|h| !self.portrait_sel_seen.contains(h));
        self.portrait_sel_seen.clear();
        self.portrait_sel_seen.extend_from_slice(selected);
        let Some(h) = fresh else { return };
        let n = self.heroes.len();
        let Some(i) = self.heroes.iter().position(|x| x.sprite_idx == h) else { return };
        let layout = self.portrait_layout();
        if layout.arrows.is_none() || layout.cards.iter().any(|c| c.0 == i) {
            return;
        }
        let cur = self.portrait_scroll % n;
        let dist = |a: usize| {
            let d = (a + n - cur) % n;
            d.min(n - d)
        };
        // Hero in the first column (scroll = i) or in the last one.
        let first = i;
        let last = (i + n - (layout.visible - 1)) % n;
        self.portrait_scroll = if dist(first) <= dist(last) { first } else { last };
    }

    /// Clover (or show-captor) button inside portrait card `rect`, top-right corner.
    fn clover_rect(rect: RectI) -> RectI {
        RectI::new(rect.x + rect.w - 28, rect.y + 4, 24, 28)
    }

    /// The three QuickAction slot buttons of portrait card `rect`, on the lower edge of the health
    /// plate, big enough for a `PICC 0x10` icon (≤ 21×23, drawn fitted) **[eng: layout]**.
    fn quick_rects(rect: RectI) -> [RectI; 3] {
        std::array::from_fn(|i| RectI::new(rect.x + 52 + i as i32 * 19, rect.y + 34, 18, 15))
    }

    /// Interactive portrait widget under `(x, y)`: the clover button of a lucky hero, or a QuickAction
    /// slot button (shown when the slot is filled, `0x5d90c0`, or, while planning, on selected heroes).
    fn portrait_widget_at(&self, x: f32, y: f32) -> Option<PortraitWidget> {
        for (i, rect) in self.portrait_rects() {
            let hero = &self.heroes[i];
            if hero.lucky && Self::clover_rect(rect).contains(x, y) {
                return Some(PortraitWidget::Clover(i));
            }
            for (s, r) in Self::quick_rects(rect).into_iter().enumerate() {
                if (hero.quick[s] || (self.quick_planning.is_some() && hero.selected)) && r.contains(x, y) {
                    return Some(PortraitWidget::Quick(i, s));
                }
            }
        }
        None
    }

    /// Copy the QuickAction state into the HUD: the icon of each filled slot per hero
    /// (`icons(sprite)`, `None` = empty), the slot being planned, whether any hero has a first
    /// QuickAction (horn) and whether one is running.
    pub fn sync_quick_actions(
        &mut self,
        icons: impl Fn(usize) -> [Option<u16>; 3],
        planning: Option<usize>,
        any_first: bool,
        playing: bool,
    ) {
        for h in &mut self.heroes {
            h.quick_icon = icons(h.sprite_idx);
            h.quick = h.quick_icon.map(|i| i.is_some());
        }
        self.quick_planning = planning;
        self.quick_action_ready = any_first || planning.is_some();
        self.quick_action_playing = playing;
    }

    /// QuickAction slot whose markers the pointer asks to see (msg 0xa, `0x5c77f0`) [bin]: a
    /// filled portrait slot button = `(Some(hero sprite), slot)`, the horn = `(None, 0)` (slot 0
    /// of every hero, `0x510d6e` hover event).
    pub fn quick_preview(&self) -> Option<(Option<usize>, usize)> {
        if let Some(PortraitWidget::Quick(i, s)) = self.hovered_widget {
            let h = self.heroes.get(i)?;
            return h.quick[s].then_some((Some(h.sprite_idx), s));
        }
        (self.hovered_btn == Some(HudBtnId::Horn)).then_some((None, 0))
    }

    /// Draw the QuickAction markers (titbit type 3, `FUN_005c3fc0` case 3) over the map: every
    /// slot of the selected heroes, and the hovered slot ([`Self::quick_preview`]) blinking. Icons
    /// are `PICC 0x10` frames, on top of everything (depth `+1000.1`); an icon on a character
    /// has its bottom 50 px above his feet, an icon on a point is centred on it; cross-layer
    /// moves get a copy shifted 3 px (type 0x11) under it [bin].
    #[allow(clippy::too_many_arguments)]
    pub fn draw_quick_markers<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        sys: &TextSystem,
        scene: &Scene,
        quick: &crate::actions::quick::QuickActions,
        selected: &[usize],
        cam: &Camera,
        tick: u64,
    ) -> Result<()> {
        use crate::actions::quick::{MARKER_ABOVE_FEET, MARKER_SHADOW_DX, MarkerAnchor, PICC_QUICK_ICONS};
        let Some(ResBody::Picc(frames)) = sys.default_res.get(PICC_QUICK_ICONS).map(|e| &e.body) else {
            return Ok(());
        };
        let (vw, vh) = canvas.output_size()?;
        canvas.set_blend_mode(BlendMode::Blend);
        for m in quick.markers(scene, selected, self.quick_preview(), tick) {
            let Some(img) = frames.get(m.icon as usize) else { continue };
            // Never smaller than `MARKER_MIN_SCALE` when zoomed out [eng] (`Camera::marker_scale`).
            let ms = cam.marker_scale();
            let (w, h) = (img.width as f32 * ms, img.height as f32 * ms);
            let (x, y) = match m.anchor {
                MarkerAnchor::Point(x, y) => {
                    let p = cam.to_screen(x, y);
                    (p.x - w * 0.5, p.y - h * 0.5)
                }
                MarkerAnchor::Sprite(i) => {
                    let f = scene.feet_of(i);
                    let p = cam.to_screen(f.0, f.1);
                    (p.x - w * 0.5, p.y - MARKER_ABOVE_FEET * ms - h)
                }
            };
            if x > vw as f32 || y > vh as f32 || x + w < 0.0 || y + h < 0.0 {
                continue;
            }
            if m.shadow {
                let dx = MARKER_SHADOW_DX * ms;
                tex.draw_res_rect(canvas, PICC_QUICK_ICONS, m.icon as u8, img, None, FRect::new(x + dx, y, w, h))?;
            }
            tex.draw_res_rect(canvas, PICC_QUICK_ICONS, m.icon as u8, img, None, FRect::new(x, y, w, h))?;
            if let Some(index) = m.sequence {
                let label = index.to_string();
                canvas.set_draw_color(Color::RGBA(32, 24, 12, 215));
                canvas.fill_rect(FRect::new(x + w - 3., y - 4., 8. * label.len() as f32 + 4., 12.))?;
                canvas.set_draw_color(Color::RGB(255, 226, 127));
                canvas.draw_debug_text(&label, sdl3::render::FPoint::new(x + w - 1., y - 2.))?;
            }
        }
        Ok(())
    }

    fn widget_action(&self, w: PortraitWidget) -> Option<UiAction> {
        match w {
            PortraitWidget::Clover(i) => {
                let h = self.heroes.get(i)?;
                Some(match h.captor {
                    // `[portrait+0x6c8]` click: camera on the captor (`FUN_004c8120(pc+0x5e8)`).
                    Some((x, y)) => UiAction::MoveCamera(x, y),
                    None => UiAction::CloverRevive(h.sprite_idx),
                })
            }
            PortraitWidget::Quick(i, s) => {
                let h = self.heroes.get(i)?;
                Some(if self.quick_planning.is_some() {
                    UiAction::PlanQuickAction(Some(s))
                } else {
                    UiAction::LaunchQuickAction(Some(h.sprite_idx), s)
                })
            }
        }
    }

    /// Screen rectangle of the walkable-areas & pathing-graph toggle button beside `EnemyFov`.
    pub fn walk_overlay_button_rect(&self) -> RectI {
        let (vw, _) = self.last_view;
        RectI::new(vw - 304, 10, 44, 42)
    }

    /// Objectives toggle **[eng]**: Game.exe's `BTTN 0x01` at this corner is the QuickAction plan
    /// button, so the toggle uses `BTTN 0x3d` (parchment scrolls) left of the walk-overlay button,
    /// or a drawn plate of the same size when the art is missing.
    pub fn objectives_button_rect(&self, sys: &TextSystem) -> RectI {
        let (w, h) = match bttn_size(sys, BTN_OBJECTIVES) {
            (w, h) if w > 0 && h > 0 => (w, h),
            _ => (44, 42),
        };
        let walk = self.walk_overlay_button_rect();
        RectI::new(walk.x - 4 - w, 31 - h / 2, w, h)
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
        // `BTTN 0xf0` (`128×72`) is Game.exe's Select All [bin]; the stack (Select All in the corner,
        // Crouch / Stand on top of it) is the engine's layout **[eng]**.
        push(HudBtnId::Crouch, BTN_CROUCH, 18, vh - 131, Some(283), "Crouch");
        push(HudBtnId::Stand, BTN_STAND, 64, vh - 148, Some(284), "Stand");
        push(HudBtnId::SelectAll, BTN_SELECT_ALL, 8, vh - 80, Some(294), "Select all");

        // Bottom-right horn
        let (hw, hh) = bttn_size(sys, BTN_HORN);
        // `[287]` "Launch each character's first QuickAction" (`0x50dba0`) [bin]; planning goes
        // through the top-right plan button.
        push(HudBtnId::Horn, BTN_HORN, vw - hw - 10, vh - hh - 10, Some(287), "Launch each character's first QuickAction");

        // Top-right HUD bar (aligned to top-right leaf corner 0x2f). The plan button ("Clock",
        // `BTTN 0x01`, `[285]`) sits at `(W - 60, 13)` (`FUN_0050a670`) [bin]; the rest of the row
        // is the engine's layout **[eng]**.
        push(HudBtnId::PlanQuickAction, BTN_PLAN_QUICK, vw - 60, 13, Some(285), "Plan a QuickAction");
        push(HudBtnId::Menu, BTN_MENU, vw - 100, 12, Some(12), "Options / Menu");
        // `BTTN 0xfb` is the HQ's "Select mission" button in Game.exe, not a minimap toggle: in the
        // HQ the slot holds the campaign button (see `Hud::hq_campaign`) [bin]; elsewhere the
        // engine keeps its minimap toggle there **[eng]**.
        match self.hq_campaign {
            Some(false) => push(HudBtnId::Campaign, BTN_MINIMAP_TOGGLE, vw - 178, 6, Some(297), "Select mission"),
            Some(true) => push(HudBtnId::Campaign, BTN_SELECT_TEAM, vw - 178, 6, Some(299), "Select team"),
            None => push(HudBtnId::MinimapToggle, BTN_MINIMAP_TOGGLE, vw - 178, 6, None, "Toggle minimap"),
        }
        push(HudBtnId::EnemyFov, BTN_FOV, vw - 256, 4, Some(288), "Enemy field of vision");

        // Zoom controls sit cleanly alongside minimap when visible, or top-right margin when hidden
        let mm = self.minimap_rect();
        let zoom_x = if mm.w > 0 { mm.x - 34 } else { vw - 36 };
        push(HudBtnId::ZoomIn, BTN_ZOOM_IN, zoom_x, 68, Some(289), "Zoom in");
        push(HudBtnId::ZoomOut, BTN_ZOOM_OUT, zoom_x, 118, Some(290), "Zoom out");

        // Leave button (`+0x27d0`, `BTTN 0x119`, green check) after a victory: its Game.exe
        // position was not traced, the engine puts it left of the objectives toggle **[eng]**.
        if self.leave_mission {
            let obj = self.objectives_button_rect(sys);
            let (bw, bh) = bttn_size(sys, BTN_LEAVE_MISSION);
            push(HudBtnId::LeaveMission, BTN_LEAVE_MISSION, obj.x - 4 - bw.max(41), 31 - bh.max(41) / 2, None, "Leave the mission");
        }

        drop(push);
        if let Some((l, r)) = self.portrait_layout().arrows {
            for (id, res_id, rect, tip) in [
                (HudBtnId::PortraitsLeft, BTN_SCROLL_UP, l, "Previous characters"),
                (HudBtnId::PortraitsRight, BTN_SCROLL_DOWN, r, "Next characters"),
            ] {
                out.push(HudButtonLayout { id, res_id: Some(res_id), rect, tooltip_idx: None, fallback_tip: tip });
            }
        }
        out.push(HudButtonLayout {
            id: HudBtnId::WalkOverlay,
            res_id: None,
            rect: self.walk_overlay_button_rect(),
            tooltip_idx: None,
            fallback_tip: "Walkable areas & pathing graph",
        });
        out.push(HudButtonLayout {
            id: HudBtnId::Objectives,
            res_id: (bttn_size(sys, BTN_OBJECTIVES).0 > 0).then_some(BTN_OBJECTIVES),
            rect: self.objectives_button_rect(sys),
            tooltip_idx: Some(269),
            fallback_tip: "What I need to do",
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

        // 2b. Each hero's action-slot strip, under his portrait
        self.draw_action_slots(canvas, tex, tr, sys)?;

        // 3. Minimap (top-right)
        self.draw_minimap(canvas, tex, sys, cam, vw, vh)?;

        // 4. Objectives scroll (top-left)
        if self.show_objectives {
            self.draw_objectives(canvas, tr, sys, vw)?;
        }

        // 4b. Band money & clover counters (top-left, right of the ivy corner; `FUN_004c8140`
        //     `TEXT 0xf443b[244]` / `[245]`)
        self.draw_clover_counter(canvas, tex, tr, sys)?;

        // 5. Action buttons
        for btn in self.button_layouts(sys) {
            let active = matches!(
                btn.id,
                HudBtnId::Crouch if self.crouching
            ) || matches!(btn.id, HudBtnId::Stand if !self.crouching)
                || matches!(btn.id, HudBtnId::Objectives if self.show_objectives)
                || matches!(btn.id, HudBtnId::PlanQuickAction if self.quick_planning.is_some())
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
            } else if btn.id == HudBtnId::Objectives {
                draw_objectives_button(canvas, btn.rect, state, self.show_objectives)?;
            }
        }

        // 5b. PAUSED indicator badge near top-center when gameplay is paused
        if self.paused {
            self.draw_paused_badge(canvas, tr, sys)?;
        }

        // 6. Hover tooltip pill
        self.draw_tooltip(canvas, tr, sys, vw, vh)?;

        // 7. Context cursor last (on top of everything)
        if self.draw_cursor {
            let (mx, my) = (self.mouse_pos.0.round() as i32, self.mouse_pos.1.round() as i32);
            let _ = tex.draw_cursor(canvas, sys, self.cursor.cur_id(), mx, my, tick)?;
            if let Some((badge, scale)) = self.cursor.badge() {
                tex.draw_cursor_badge(canvas, sys, self.cursor.cur_id(), badge, scale, mx, my)?;
            }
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

            // Clover button (`RHWidgetPortrait.cpp` `0x48fd19` / `0x5d8e14`: `BTTN 0x0a5`); while an
            // enemy holds the hero it is greyed and shows him instead (`[portrait+0x6c8]`, art not
            // identified **[eng]**).
            let clover_state = if hero.captor.is_some() {
                WidgetState::Disabled
            } else if self.pressed_widget == Some(PortraitWidget::Clover(slot)) {
                WidgetState::Pressed
            } else if self.hovered_widget == Some(PortraitWidget::Clover(slot)) {
                WidgetState::Hover
            } else {
                WidgetState::Normal
            };
            if hero.lucky
                && let Some(entry) = sys.default_res.get(BTN_CLOVER)
                && let Some((sl, img)) = slot_for_bttn(entry, clover_state)
                    .or_else(|| slot_for_bttn(entry, WidgetState::Normal))
            {
                let r = Self::clover_rect(rect);
                tex.draw_res_rect(canvas, BTN_CLOVER, sl, img, None, FRect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32))?;
            }

            // QuickAction slot buttons (`[portrait+0x97c/0xa80/0xb84]`, shown when filled `0x5d90c0`;
            // the slot being planned is highlighted, `0x5d8f20`) **[bin: behaviour] [eng: look]**.
            for (s, r) in Self::quick_rects(rect).into_iter().enumerate() {
                let planned = self.quick_planning == Some(s) && hero.selected;
                if !hero.quick[s] && !planned {
                    continue;
                }
                let fr = FRect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32);
                if hero.quick[s] {
                    let hot = self.hovered_widget == Some(PortraitWidget::Quick(slot, s));
                    canvas.set_draw_color(if hot { Color::RGBA(250, 226, 130, 240) } else { Color::RGBA(205, 165, 70, 230) });
                    let _ = canvas.fill_rect(fr);
                    // The slot's icon (`0x5c7fb0`, `PICC 0x10`), fitted into the button [bin: art].
                    if let Some(icon) = hero.quick_icon[s]
                        && let Some(ResBody::Picc(frames)) = sys.default_res.get(crate::actions::quick::PICC_QUICK_ICONS).map(|e| &e.body)
                        && let Some(img) = frames.get(icon as usize)
                        && img.width > 0
                        && img.height > 0
                    {
                        let k = ((fr.w - 2.0) / img.width as f32).min((fr.h - 2.0) / img.height as f32).min(1.0);
                        let (w, h) = ((img.width as f32 * k).round(), (img.height as f32 * k).round());
                        let dst = FRect::new(fr.x + ((fr.w - w) / 2.0).round(), fr.y + ((fr.h - h) / 2.0).round(), w, h);
                        tex.draw_res_rect(canvas, crate::actions::quick::PICC_QUICK_ICONS, icon as u8, img, None, dst)?;
                    }
                }
                canvas.set_draw_color(if planned { Color::RGBA(255, 250, 210, 255) } else { Color::RGBA(60, 40, 18, 230) });
                let _ = canvas.draw_rect(fr);
            }

            if hero.selected {
                // Around the portrait and its slot strip, so the column reads as one hero.
                let strip = if self.action_slots.iter().any(|a| a.hero == hero.sprite_idx) { SLOT_STRIP_H } else { 0 };
                canvas.set_draw_color(Color::RGBA(246, 214, 102, 235));
                let _ = canvas.draw_rect(FRect::new(
                    rect.x as f32 - 1.0,
                    rect.y as f32 - 1.0,
                    rect.w as f32 + 2.0,
                    (rect.h + strip) as f32 + 2.0,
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
            let key = Some((s.hero, s.slot));
            let pressed = self.pressed_slot == key;
            let hover = self.hovered_slot == key;
            let usable = s.usable && s.count != Some(0);
            let dst = r.to_frect();
            let state = slot_rdo_state(usable, s.armed, hover, pressed);
            let rdo = s
                .icon
                .and_then(|id| sys.default_res.get(id).map(|e| (id, e)))
                .and_then(|(id, e)| slot_for_rdo_index(e, state).map(|(sl, img)| (id, sl, img)));
            if let Some((id, sl, img)) = rdo {
                tex.draw_res_rect(canvas, id, sl, img, None, dst)?;
            } else {
                // No `RDO` button: the requirement icon's bordered square (`PICC 0xf3`, 34×36 at (3, 7)).
                let f = action_item_frame(s.item).unwrap_or(0);
                if let Some(img) = frames.get(f) {
                    let src = sdl3::rect::Rect::new(3, 7, 34, 36);
                    tex.draw_res_rect(canvas, PICC_ACTION_ICONS, f as u8, img, Some(src), dst)?;
                }
                if !usable {
                    canvas.set_draw_color(Color::RGBA(30, 30, 30, 150));
                    let _ = canvas.fill_rect(dst);
                } else if s.armed || pressed {
                    canvas.set_draw_color(Color::RGBA(246, 214, 102, 255));
                    let _ = canvas.draw_rect(dst);
                } else if hover {
                    canvas.set_draw_color(Color::RGBA(255, 243, 156, 90));
                    let _ = canvas.fill_rect(dst);
                }
            }
            if let (Some(n), Some(font)) = (s.count, count_font) {
                let full = match s.max {
                    Some(m) => format!("{n}/{m}"),
                    None => n.to_string(),
                };
                // `n/max` when it fits the button, else just `n`.
                let text = if font.measure_line(&full) <= r.w - 6 { full } else { n.to_string() };
                let tw = font.measure_line(&text);
                let tx = r.x + r.w - tw - 3;
                let ty = r.y + r.h - font.height as i32 - 2;
                canvas.set_draw_color(Color::RGBA(20, 17, 12, 160));
                let _ = canvas.fill_rect(FRect::new((tx - 2) as f32, (ty - 1) as f32, (tw + 4) as f32, font.height as f32 + 1.0));
                tr.draw_line(canvas, font, &text, tx, ty)?;
            }
        }
        Ok(())
    }

    fn draw_minimap<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        sys: &TextSystem,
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

        // Actor dots (`RHminimap.cpp` `0x54b8ee..0x54bb27`, `DEFAULT.RES PICC 0x1e`):
        // blipped NPCs grey (3), enemies red (4), bosses purple (7), allies green (10), civilians blue (13).
        for &((wx, wy), kind) in &self.actor_dots {
            let mx = inner.x as f32 + (wx * sx).clamp(1.0, (inner.w - 3) as f32);
            let my = inner.y as f32 + (wy * sy).clamp(1.0, (inner.h - 3) as f32);
            canvas.set_draw_color(match kind {
                MinimapDotKind::Blipped => Color::RGBA(128, 128, 128, 220),
                MinimapDotKind::Enemy => Color::RGBA(212, 54, 42, 215),
                MinimapDotKind::Boss => Color::RGBA(168, 72, 220, 225),
                MinimapDotKind::Ally => Color::RGBA(80, 200, 96, 215),
                MinimapDotKind::Civilian => Color::RGBA(64, 176, 224, 215),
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

        // Scrolls a beggar revealed (`FUN_0054b490` → `FUN_0054b5e0`: `PICC 0x1e` frame `0x12`,
        // centred on the scroll and clipped to the minimap) [obs].
        let marker = match sys.default_res.get(PICC_MINIMAP).map(|e| &e.body) {
            Some(ResBody::Picc(v)) => v.get(MINIMAP_SCROLL_FRAME),
            _ => None,
        };
        for e in self.reveal.entries.iter().filter(|e| e.shown) {
            let mx = inner.x as f32 + (e.pos.0 * sx).clamp(0.0, inner.w as f32);
            let my = inner.y as f32 + (e.pos.1 * sy).clamp(0.0, inner.h as f32);
            match marker {
                Some(img) => {
                    let (w, h) = (img.width as f32, img.height as f32);
                    let dst = FRect::new((mx - w / 2.0).round(), (my - h / 2.0).round(), w, h);
                    tex.draw_res_rect(canvas, PICC_MINIMAP, MINIMAP_SCROLL_FRAME as u8, img, None, dst)?;
                }
                None => {
                    canvas.set_draw_color(Color::RGBA(236, 208, 120, 255));
                    let _ = canvas.fill_rect(FRect::new(mx - 4.0, my - 3.0, 8.0, 6.0));
                }
            }
        }

        // Camera viewport rectangle
        // The map view covers the whole window, `ui_scale` times the HUD's logical view.
        let view_w = (vw as f32 * self.ui_scale / cam.zoom.max(0.01)) * sx;
        let view_h = (vh as f32 * self.ui_scale / cam.zoom.max(0.01)) * sy;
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
            .and_then(|k| self.action_slots.iter().find(|s| (s.hero, s.slot) == k))
        {
            action_item_tooltip(s.item).map(|(i, fb)| {
                let name = menu_text(sys, i);
                let name = if name.is_empty() { fb } else { name };
                if matches!(s.item, 6 | 7) {
                    format!("{name} - press again to lower")
                } else if s.item == crate::actions::ITEM_PURSE && !self.purse_available {
                    format!("{name} (< £{})", crate::actions::PURSE_COST)
                } else {
                    let who = self
                        .heroes
                        .iter()
                        .find(|h| h.sprite_idx == s.hero)
                        .map(|h| h.display_name.as_str())
                        .filter(|n| !n.is_empty());
                    let base = match (s.count, s.max) {
                        (Some(n), Some(m)) => format!("{name} ({n}/{m})"),
                        (Some(n), None) => format!("{name} ({n})"),
                        _ => name.to_string(),
                    };
                    match who {
                        Some(w) if self.action_slots.iter().any(|x| x.hero != s.hero) => format!("{w}: {base}"),
                        _ => base,
                    }
                }
            })
        } else if let Some(w) = self.hovered_widget {
            Some(match w {
                PortraitWidget::Clover(i) if self.heroes.get(i).is_some_and(|h| h.captor.is_some()) => {
                    "Show the enemy holding him".to_string()
                }
                PortraitWidget::Clover(_) => "Use the four-leaved clover".to_string(),
                PortraitWidget::Quick(..) => {
                    let (i, fb) = if self.quick_planning.is_some() {
                        (285, "Plan a QuickAction")
                    } else {
                        (286, "Launch a QuickAction")
                    };
                    let t = menu_text(sys, i);
                    if t.is_empty() { fb } else { t }.to_string()
                }
            })
        } else if let Some(slot) = self.hovered_hero {
            self.heroes
                .get(slot)
                .map(|h| {
                    let mut t = format!("{} ({:.0}/{:.0})", h.display_name, h.hp.ceil(), h.max_hp.ceil());
                    match h.levels {
                        Some((fight, Some(bow))) => t.push_str(&format!("  Fighting {fight}  Archery {bow}")),
                        Some((fight, None)) => t.push_str(&format!("  Fighting {fight}")),
                        None => {}
                    }
                    t
                })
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
        // Never `clamp(min > max)`: a tooltip wider than the window pins to the left edge.
        let bx = (self.mouse_pos.0 as i32 - bw / 2).min(vw - bw - 16).max(16.min((vw - bw).max(0)));
        let by = (vh - 118 - bh).max(68);

        canvas.set_blend_mode(BlendMode::Blend);
        canvas.set_draw_color(Color::RGBA(20, 17, 12, 220));
        let _ = canvas.fill_rect(FRect::new(bx as f32, by as f32, bw as f32, bh as f32));
        canvas.set_draw_color(Color::RGBA(156, 128, 72, 220));
        let _ = canvas.draw_rect(FRect::new(bx as f32, by as f32, bw as f32, bh as f32));
        tr.draw_line(canvas, font, &text, bx + 10, by + 5)?;
        Ok(())
    }

    /// Fill the `%i` of `TEXT 0xf443b[idx]` with `count` (`fallback` when the text is missing).
    fn format_counter(sys: &TextSystem, idx: usize, fallback: &str, count: i32) -> String {
        let tmpl = menu_text(sys, idx);
        if tmpl.contains("%i") {
            tmpl.replacen("%i", &count.to_string(), 1)
        } else if tmpl.contains("%d") {
            tmpl.replacen("%d", &count.to_string(), 1)
        } else if !tmpl.trim().is_empty() {
            format!("{} {count}", tmpl.trim())
        } else {
            format!("{fallback} {count}")
        }
    }

    /// Format the band's clover counter label from `Level.res TEXT 0xf443b[245]` (`"Clover: %i"`,
    /// used by `FUN_004c8140` at `0x4c825f`).
    pub fn format_clover_label(sys: &TextSystem, count: i32) -> String {
        Self::format_counter(sys, 245, "Clover:", count)
    }

    /// Format the band's money from `Level.res TEXT 0xf443b[244]` (`"Money: £%i"`, campaign
    /// counter 1, drawn by `FUN_004c8140` every frame).
    pub fn format_money_label(sys: &TextSystem, money: i32) -> String {
        Self::format_counter(sys, 244, "Money: £", money)
    }

    /// The counters' font: `"Titbits"` (`tooltips.bfn`), as `FUN_004c8140` draws them via `0x5c8570`.
    fn counter_font(sys: &TextSystem) -> Option<&BitmapFont> {
        sys.font("Titbits")
            .or_else(|| sys.font("Tooltips"))
            .or_else(|| sys.font("PopupScroll"))
    }

    /// Height of one row of the counters badge.
    fn counter_row_h(sys: &TextSystem) -> i32 {
        (Self::counter_font(sys).map_or(14, |f| f.height as i32) + 6).max(22)
    }

    /// Screen rectangle of the top-left counters badge: the band's money over its clovers, as the
    /// original's two `FUN_004c8140` lines (`"Money: £%i"` at `(0, 0)`, `"Clover: %i"` at `(0, 15)`)
    /// **[bin: content] [eng: plate]**. It sits right of `HUD_TOP_LEFT` (`46x63`) and above the
    /// Objectives panel at `y = 68`.
    pub fn clover_counter_rect(&self, sys: &TextSystem) -> RectI {
        let font = Self::counter_font(sys);
        let labels = [
            Self::format_money_label(sys, self.money),
            Self::format_clover_label(sys, self.clovers),
        ];
        let tw = labels
            .iter()
            .map(|l| font.map_or(l.chars().count() as i32 * 8, |f| f.measure_line(l)))
            .max()
            .unwrap_or(0);
        let icon_w = 22;
        let gap = 7;
        let pad_x = 10;
        let bw = (pad_x * 2 + icon_w + gap + tw).max(112);
        let bh = 2 * Self::counter_row_h(sys) + 4;
        RectI::new(52, 8, bw, bh)
    }

    fn draw_clover_counter<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tex: &mut UiTextures<'_, C>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
    ) -> Result<()> {
        let rect = self.clover_counter_rect(sys);
        let font = Self::counter_font(sys);
        let row_h = Self::counter_row_h(sys);

        canvas.set_blend_mode(BlendMode::Blend);
        // Dark parchment plate matching the objectives panel and paused badge
        canvas.set_draw_color(Color::RGBA(22, 19, 13, 210));
        let _ = canvas.fill_rect(rect.to_frect());
        canvas.set_draw_color(Color::RGBA(156, 128, 72, 230));
        let _ = canvas.draw_rect(rect.to_frect());

        let icon_w = 22i32;
        let ix = rect.x + 10;
        let tx = ix + icon_w + 7;
        let label_at = |tr: &mut TextRenderer<'_, C>, canvas: &mut Canvas<T>, label: &str, row_y: i32| -> Result<()> {
            if let Some(f) = font {
                tr.draw_line(canvas, f, label, tx, row_y + (row_h - f.height as i32) / 2)?;
            } else {
                canvas.set_draw_color(Color::RGBA(240, 224, 176, 255));
                let _ = canvas.draw_debug_text(label, FPoint::new(tx as f32, (row_y + (row_h - 10) / 2) as f32));
            }
            Ok(())
        };

        // Row 1: money, with the purse marker (`PIC 0x11d`, 30x38, without its pointer triangle).
        let y0 = rect.y + 2;
        let purse = PIC_ITEM_MARKER_ARROW + 1;
        if let Some(img) = sys.pic(purse) {
            let h = (img.height as u32).saturating_sub(8).max(1);
            let k = (icon_w as f32 / img.width as f32).min((row_h - 4) as f32 / h as f32);
            let (w, hh) = (img.width as f32 * k, h as f32 * k);
            let dst = FRect::new(ix as f32 + (icon_w as f32 - w) / 2.0, y0 as f32 + (row_h as f32 - hh) / 2.0, w, hh);
            tex.draw_res_rect(canvas, purse, 0, img, Some(sdl3::rect::Rect::new(0, 0, img.width as u32, h)), dst)?;
        }
        label_at(tr, canvas, &Self::format_money_label(sys, self.money), y0)?;

        // Row 2: four-leaved clover (`DEFAULT.RES BTTN 0x0a5`, 33x39 scaled to fit).
        let y1 = y0 + row_h;
        let state = if self.clovers > 0 { WidgetState::Normal } else { WidgetState::Disabled };
        if let Some(entry) = sys.default_res.get(BTN_CLOVER)
            && let Some((sl, img)) = slot_for_bttn(entry, state)
        {
            let ih = row_h - 2;
            let iw = (ih * 33 / 39).min(icon_w);
            let dst = FRect::new((ix + (icon_w - iw) / 2) as f32, (y1 + 1) as f32, iw as f32, ih as f32);
            tex.draw_res_rect(canvas, BTN_CLOVER, sl, img, None, dst)?;
        }
        label_at(tr, canvas, &Self::format_clover_label(sys, self.clovers), y1)?;
        Ok(())
    }

    /// Screen rectangle of the top-center `PAUSED` badge: at `y = 14`, or dropped just below the
    /// top HUD row when a narrow window (e.g. 800x600) would make it overlap a top button.
    pub fn paused_badge_rect(&self, sys: &TextSystem) -> RectI {
        let (vw, _) = self.last_view;
        let (bw, bh) = Self::paused_badge_size(sys);
        let bx = ((vw - bw) / 2).max(8);
        let mut r = RectI::new(bx, 14, bw, bh);
        let overlaps = |a: RectI, b: RectI| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
        let top: Vec<RectI> = self
            .button_layouts(sys)
            .into_iter()
            .map(|b| b.rect)
            .filter(|b| b.y < 64)
            .chain(std::iter::once(self.clover_counter_rect(sys)))
            .collect();
        if top.iter().any(|&b| overlaps(r, b)) {
            r.y = top.iter().filter(|&&b| b.x < r.x + r.w && r.x < b.x + b.w).map(|b| b.y + b.h).max().unwrap_or(14) + 8;
        }
        r
    }

    fn paused_badge_size(sys: &TextSystem) -> (i32, i32) {
        let font = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
            .or_else(|| sys.font("PopupScroll"));
        let (tw, th) = match font {
            Some(f) => (f.measure_line("PAUSED"), f.height as i32),
            None => (6 * 8, 12),
        };
        ((12 + 10 + tw + 20 * 2).max(140), (th + 8 * 2).max(34))
    }

    fn draw_paused_badge<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
    ) -> Result<()> {
        let label = "PAUSED";
        let font = sys
            .font("MissionTitle")
            .or_else(|| sys.font("MenuButtonEnabled"))
            .or_else(|| sys.font("PopupScroll"));
        let icon_w = 12i32;
        let icon_gap = 10i32;
        let th = font.map_or(12, |f| f.height as i32);
        let tw = font.map_or(label.len() as i32 * 8, |f| f.measure_line(label));
        let content_w = icon_w + icon_gap + tw;
        let RectI { x: bx, y: by, w: bw, h: bh } = self.paused_badge_rect(sys);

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
/// Dark plate with a brass border for the engine's own HUD toggles; returns the sunk `(x, y, w, h)`.
fn draw_engine_plate<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    rect: RectI,
    state: WidgetState,
    active: bool,
) -> Result<(f32, f32, f32, f32)> {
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
    Ok((x, y, w, h))
}

fn draw_walk_overlay_button<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    rect: RectI,
    state: WidgetState,
    active: bool,
) -> Result<()> {
    let (x, y, w, h) = draw_engine_plate(canvas, rect, state, active)?;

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

/// Objectives toggle **[eng]**: the engine plate with a written-list glyph.
fn draw_objectives_button<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    rect: RectI,
    state: WidgetState,
    active: bool,
) -> Result<()> {
    let (x, y, w, _) = draw_engine_plate(canvas, rect, state, active)?;
    canvas.set_draw_color(if active {
        Color::RGBA(255, 226, 92, 255)
    } else {
        Color::RGBA(240, 200, 108, 235)
    });
    for row in 0..4 {
        let ry = y + 11.0 + row as f32 * 6.0;
        let _ = canvas.fill_rect(FRect::new(x + 10.0, ry, 3.0, 3.0));
        let _ = canvas.fill_rect(FRect::new(x + 16.0, ry + 1.0, w - 26.0 - (row % 2) as f32 * 6.0, 1.5));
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

    /// `FUN_0054a440` / `FUN_0054b4c0` timing: 25 ticks before the first marker, one marker per 25
    /// ticks, 50 after the last; then the queue clears and a popped-open minimap closes.
    #[test]
    fn minimap_reveal_queue_timing() {
        let mut r = MinimapReveal::default();
        assert!(r.push(&[(4, (10.0, 10.0)), (5, (20.0, 20.0)), (4, (0.0, 0.0))]));
        assert!(!r.push(&[(5, (0.0, 0.0))]));
        assert_eq!(r.entries.len(), 2);
        r.popped = true;
        let mut shown_at = Vec::new();
        let mut closed_at = None;
        for t in 1..=200 {
            let before = r.entries.iter().filter(|e| e.shown).count();
            if r.tick() {
                closed_at = Some(t);
                break;
            }
            if r.entries.iter().filter(|e| e.shown).count() > before {
                shown_at.push(t);
            }
        }
        assert_eq!(shown_at, vec![26, 51]);
        assert_eq!(closed_at, Some(101));
        assert!(!r.active() && !r.popped);
    }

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
        assert_eq!(hud.handle_event(&up, &sys), Some(UiAction::ArmHeroSlot(robin, purse_slot)));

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
    fn plan_quick_action_button_is_bttn_1_at_decoded_spot() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        hud.set_view_size(1280, 720);
        let layouts = hud.button_layouts(&sys);
        let plan = layouts.iter().find(|b| b.id == HudBtnId::PlanQuickAction).expect("plan button");
        // `FUN_0050a670`: "Clock" at `(W - 60, 13)`, `BTTN 0x01`, tooltip `[285]`.
        assert_eq!((plan.rect.x, plan.rect.y), (1280 - 60, 13));
        assert_eq!(plan.res_id, Some(0x01));
        assert_eq!(plan.tooltip_idx, Some(285));
        assert_eq!(menu_text(&sys, 285), "Plan a QuickAction");
        // The top-right row does not overlap.
        let row: Vec<_> = layouts.iter().filter(|b| b.rect.y < 60 && b.rect.x > 1280 - 400).collect();
        for (i, a) in row.iter().enumerate() {
            for b in &row[i + 1..] {
                let apart = a.rect.x + a.rect.w <= b.rect.x || b.rect.x + b.rect.w <= a.rect.x;
                assert!(apart, "{:?} overlaps {:?}", a.id, b.id);
            }
        }
        let (cx, cy) = (plan.rect.x as f32 + 10.0, plan.rect.y as f32 + 10.0);
        let ev = |down: bool| {
            let (mouse_btn, clicks, which, window_id) = (MouseButton::Left, 1, 0, 0);
            if down {
                Event::MouseButtonDown { timestamp: 0, window_id, which, mouse_btn, clicks, x: cx, y: cy }
            } else {
                Event::MouseButtonUp { timestamp: 1, window_id, which, mouse_btn, clicks, x: cx, y: cy }
            }
        };
        assert_eq!(hud.handle_event(&ev(true), &sys), None);
        assert_eq!(hud.handle_event(&ev(false), &sys), Some(UiAction::PlanQuickAction(None)));
    }

    /// Playtest "the button to select the next mission toggles the minimap": `BTTN 0xfb` is the
    /// HQ's "Select mission" (`hud+0x22b0`, tooltip `[297]`, click → `FUN_0050e880` campaign map),
    /// swapped for `BTTN 0xf1` "Select team" (`+0x21e4`, `[299]`) once a mission is chosen
    /// (`0x514424`) [bin]. In Sherwood the slot opens the campaign map; elsewhere it stays the
    /// engine's minimap toggle.
    #[test]
    fn hq_campaign_button_opens_the_map_not_the_minimap() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "Sherwood").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        hud.set_view_size(1280, 720);
        assert!(hud.button_layouts(&sys).iter().any(|b| b.id == HudBtnId::MinimapToggle));
        for (chosen, res, tip, text) in [(false, 0xfb, 297, "Select mission"), (true, 0xf1, 299, "Select team")] {
            hud.hq_campaign = Some(chosen);
            let layouts = hud.button_layouts(&sys);
            assert!(!layouts.iter().any(|b| b.id == HudBtnId::MinimapToggle));
            let b = layouts.iter().find(|b| b.id == HudBtnId::Campaign).expect("campaign button");
            assert_eq!((b.res_id, b.tooltip_idx), (Some(res), Some(tip)));
            assert_eq!(menu_text(&sys, tip), text);
            let (cx, cy) = (b.rect.x as f32 + 10.0, b.rect.y as f32 + 10.0);
            let ev = |down: bool| {
                let (mouse_btn, clicks, which, window_id) = (MouseButton::Left, 1, 0, 0);
                if down {
                    Event::MouseButtonDown { timestamp: 0, window_id, which, mouse_btn, clicks, x: cx, y: cy }
                } else {
                    Event::MouseButtonUp { timestamp: 1, window_id, which, mouse_btn, clicks, x: cx, y: cy }
                }
            };
            let shown = hud.show_minimap;
            assert_eq!(hud.handle_event(&ev(true), &sys), None);
            assert_eq!(hud.handle_event(&ev(false), &sys), Some(UiAction::OpenCampaignMap));
            assert_eq!(hud.show_minimap, shown, "the minimap is left alone");
        }
    }

    #[test]
    fn top_hud_row_never_overlaps_paused_badge_or_clover() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        let overlaps = |a: RectI, b: RectI| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
        for (w, h) in [(800, 600), (1024, 768), (1280, 720), (1920, 1080)] {
            hud.set_view_size(w, h);
            let layouts = hud.button_layouts(&sys);
            let obj = layouts.iter().find(|b| b.id == HudBtnId::Objectives).unwrap();
            assert_eq!(obj.res_id, Some(BTN_OBJECTIVES), "objectives uses original button art");
            let top: Vec<RectI> = layouts.iter().map(|b| b.rect).filter(|r| r.y < 64).collect();
            for (i, &a) in top.iter().enumerate() {
                for &b in &top[i + 1..] {
                    assert!(!overlaps(a, b), "{w}x{h}: top buttons {a:?} / {b:?} overlap");
                }
            }
            let paused = hud.paused_badge_rect(&sys);
            let clover = hud.clover_counter_rect(&sys);
            for &r in top.iter().chain(std::iter::once(&clover)) {
                assert!(!overlaps(paused, r), "{w}x{h}: PAUSED {paused:?} overlaps {r:?}");
                assert!(!overlaps(clover, r) || r == clover, "{w}x{h}: clover overlaps {r:?}");
            }
        }
    }

    /// Game.exe's Select All is `BTTN 0xf0` (`hud+0x1de0`, `0x50c53c`), not the HQ "Select team"
    /// horseman `0xf1`; the bottom-left stack must not overlap itself or portrait 0.
    #[test]
    fn select_all_uses_bttn_f0_and_clears_portraits() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        let overlaps = |a: RectI, b: RectI| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
        for (w, h) in [(800, 600), (1024, 768), (1920, 1080)] {
            hud.set_view_size(w, h);
            let layouts = hud.button_layouts(&sys);
            let get = |id| layouts.iter().find(|b| b.id == id).map(|b| (b.res_id, b.rect)).unwrap();
            let (res, all) = get(HudBtnId::SelectAll);
            assert_eq!(res, Some(0xf0));
            assert_eq!((all.w, all.h), (128, 72));
            assert!(all.x >= 0 && all.y + all.h <= h as i32);
            let (_, crouch) = get(HudBtnId::Crouch);
            let (_, stand) = get(HudBtnId::Stand);
            for r in [crouch, stand] {
                assert!(!overlaps(all, r), "{w}x{h}: {all:?} / {r:?}");
            }
            assert!(!overlaps(crouch, stand));
            for (_, card) in hud.portrait_rects() {
                for r in [all, crouch, stand] {
                    assert!(!overlaps(card, r), "{w}x{h}: portrait {card:?} / {r:?}");
                }
            }
        }
    }

    /// R44 playtest: 16+ heroes in Sherwood ran off the right edge. A band that does not fit
    /// becomes Game.exe's ring (`FUN_0055ea80`) with the `BTTN 0xb8` / `0xb9` arrows, inside the
    /// window and clear of the bottom buttons at every logical size (1× … 2× UI), every hero
    /// reachable, and a newly selected hero scrolled into view.
    #[test]
    fn portrait_carousel_fits_every_ui_size() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "Sherwood").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        let base = hud.heroes.clone();
        assert!(!base.is_empty());
        while hud.heroes.len() < 18 {
            let mut h = base[hud.heroes.len() % base.len()].clone();
            h.sprite_idx = 10_000 + hud.heroes.len();
            hud.heroes.push(h);
        }
        let n = hud.heroes.len();
        let overlaps = |a: RectI, b: RectI| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
        // Logical UI sizes: 1× windows, 1920×1080 at 1.25× / 1.5× / 2× (and 1600×1200 at 2×).
        for (w, h) in [(800, 600), (1024, 768), (1280, 720), (1780, 1000), (1920, 1080), (2560, 1440), (1536, 864), (960, 540), (800, 600)] {
            hud.set_view_size(w, h);
            hud.portrait_scroll = 0;
            let lay = hud.portrait_layout();
            let (la, ra) = lay.arrows.unwrap_or_else(|| panic!("{w}x{h}: 18 portraits should need arrows"));
            assert!(lay.visible >= 1 && lay.visible < n && lay.cards.len() == lay.visible, "{w}x{h}: {}", lay.visible);
            let buttons = hud.button_layouts(&sys);
            let get = |id| buttons.iter().find(|b| b.id == id).map(|b| b.rect).unwrap();
            let (all, crouch, stand, horn) = (get(HudBtnId::SelectAll), get(HudBtnId::Crouch), get(HudBtnId::Stand), get(HudBtnId::Horn));
            assert_eq!((get(HudBtnId::PortraitsLeft), get(HudBtnId::PortraitsRight)), (la, ra));
            let mut row: Vec<RectI> = lay.cards.iter().map(|c| RectI::new(c.1.x, c.1.y, c.1.w, c.1.h + SLOT_STRIP_H)).collect();
            row.push(la);
            row.push(ra);
            for (i, &a) in row.iter().enumerate() {
                assert!(a.x >= PORTRAIT_MIN_X - 1 && a.x + a.w <= w as i32 - PORTRAIT_RIGHT_MARGIN + 1, "{w}x{h}: {a:?} off the row");
                assert!(a.y >= 0 && a.y + a.h <= h as i32, "{w}x{h}: {a:?} off screen");
                for &b in &row[i + 1..] {
                    assert!(!overlaps(a, b), "{w}x{h}: {a:?} / {b:?}");
                }
                for btn in [all, crouch, stand, horn] {
                    assert!(!overlaps(a, btn), "{w}x{h}: {a:?} overlaps button {btn:?}");
                }
            }
            // The left arrow is `FUN_0055ed40` (scroll − 1): the last hero comes in at column 0.
            hud.rotate_portraits(-1);
            assert_eq!(hud.portrait_layout().cards[0].0, n - 1);
            hud.rotate_portraits(1);
            assert_eq!(hud.portrait_layout().cards[0].0, 0);
            // Every hero shows up while rotating right through the ring; n steps come back.
            let mut seen = vec![false; n];
            for _ in 0..n {
                for (i, _) in hud.portrait_layout().cards {
                    seen[i] = true;
                }
                hud.rotate_portraits(1);
            }
            assert!(seen.iter().all(|&s| s), "{w}x{h}");
            assert_eq!(hud.portrait_scroll, 0);
            // A newly selected hero off the ring is scrolled in; re-syncing the same selection does
            // not fight the arrows.
            hud.portrait_sel_seen.clear();
            let far = hud.heroes[n / 2 + lay.visible / 2].sprite_idx;
            let far_i = n / 2 + lay.visible / 2;
            if !hud.portrait_layout().cards.iter().any(|c| c.0 == far_i) {
                hud.follow_selection(&[far]);
                assert!(hud.portrait_layout().cards.iter().any(|c| c.0 == far_i), "{w}x{h}: selection not shown");
                let before = hud.portrait_scroll;
                hud.rotate_portraits(1);
                hud.follow_selection(&[far]);
                assert_eq!(hud.portrait_scroll, (before + 1) % n);
            }
            // The wheel rotates over the row only.
            let mid = lay.cards[0].1;
            let s0 = hud.portrait_scroll;
            assert!(hud.wheel_portraits(mid.x as f32 + 10.0, mid.y as f32 + 10.0, -1.0));
            assert_eq!(hud.portrait_scroll, (s0 + 1) % n);
            assert!(!hud.wheel_portraits(w as f32 / 2.0, h as f32 / 3.0, -1.0));
        }
        // A band that fits keeps the centred row without arrows.
        hud.heroes.truncate(5);
        hud.set_view_size(1024, 768);
        let lay = hud.portrait_layout();
        assert!(lay.arrows.is_none() && lay.cards.len() == 5);
        hud.rotate_portraits(1);
        assert_eq!(hud.portrait_layout().cards[0].0, 0);
    }

    #[test]
    fn tooltip_on_narrow_window_does_not_panic() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        for w in [120u32, 300, 800] {
            hud.set_view_size(w, 600);
            let horn = hud.button_layouts(&sys).into_iter().find(|b| b.id == HudBtnId::Horn).unwrap();
            hud.hovered_btn = Some(HudBtnId::Horn);
            hud.hovered_widget = None;
            hud.mouse_pos = (horn.rect.x as f32 + 2.0, horn.rect.y as f32 + 2.0);
            let surf = sdl3::surface::Surface::new(w, 600, sdl3::pixels::PixelFormat::ABGR8888).unwrap();
            let mut canvas = Canvas::from_surface(surf).unwrap();
            let tc = canvas.texture_creator();
            let mut tr = TextRenderer::new(&tc);
            hud.draw_tooltip(&mut canvas, &mut tr, &sys, w as i32, 600).unwrap();
        }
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

    #[test]
    fn clover_counter_syncs_formats_and_renders_cleanly() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let h = scene.heroes()[0];
        scene.world.bonuses.clovers = 3;
        scene.world.bonuses.lucky.insert(h);

        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        hud.draw_cursor = false;
        hud.set_view_size(1024, 768);
        hud.sync_from_scene(&scene, &[h], 0);
        assert_eq!(hud.clovers, 3);
        assert!(hud.heroes[0].lucky);
        assert_eq!(Hud::format_clover_label(&sys, 3), "Clover: 3");

        let r = hud.clover_counter_rect(&sys);
        // Sits right of HUD_TOP_LEFT (46x63), above Objectives (y=68), and left of Popups (x>=264 at 1024).
        assert!(r.x >= 46 && r.y + r.h < 68 && r.x + r.w < 264, "clover rect: {r:?}");
        assert_eq!(CursorKind::InteractDisabled.cur_id(), CUR_HAND_DISABLED);

        let cam = Camera::centered_on(
            (scene.backdrop.width as f32 / 2.0, scene.backdrop.height as f32 / 2.0),
            (1024, 768),
            1.0,
        );
        let mut render_badge = |clovers: i32| -> Vec<u8> {
            let mut canvas = Canvas::from_surface(
                sdl3::surface::Surface::new(1024, 768, sdl3::pixels::PixelFormat::ABGR8888).unwrap(),
            )
            .unwrap();
            let tc = canvas.texture_creator();
            let mut tex = UiTextures::new(&tc);
            let mut tr = TextRenderer::new(&tc);
            hud.clovers = clovers;
            canvas.set_draw_color(Color::RGBA(0, 0, 0, 255));
            canvas.clear();
            hud.draw(&mut canvas, &mut tex, &mut tr, &sys, &cam, 0).unwrap();
            let shot = canvas
                .read_pixels(Some(sdl3::rect::Rect::new(r.x, r.y, r.w as u32, r.h as u32)))
                .unwrap()
                .convert_format(sdl3::pixels::PixelFormat::RGBA32)
                .unwrap();
            let (w, h_px, pitch) = (shot.width() as usize, shot.height() as usize, shot.pitch() as usize);
            shot.with_lock(|px| {
                (0..h_px).flat_map(|y| px[y * pitch..y * pitch + w * 4].to_vec()).collect()
            })
        };

        let zero_px = render_badge(0);
        let three_px = render_badge(3);
        assert_ne!(zero_px, three_px, "clover counter pixels must change with clover count");
    }

    /// `FUN_00492f50`: every PC of `profile.cpf` gets its own `RDO` slot button for each of its items,
    /// a 7-state button of exactly its strip tile's size (`FUN_005d6940`).
    #[test]
    fn every_profile_pc_slot_has_its_own_rdo_button() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let raw = gd.read(&["DATA", "Configuration", "profile.cpf"]).unwrap();
        let st = crate::actions::stats::Stats::parse(&raw).unwrap();
        assert!(st.pcs.len() >= 10);
        for pc in &st.pcs {
            let (bttn, ..) = hero_portrait_spec(&pc.rhs);
            let art = HERO_SLOT_ART.iter().find(|(p, _)| *p == bttn).expect("character has slot art");
            let tiles = slot_tiles(pc.slots[2] == 0);
            for (k, &item) in pc.slots.iter().enumerate() {
                if item == 0 {
                    continue;
                }
                let id = slot_icon_rdo(bttn, k, item).unwrap_or_else(|| panic!("{} slot {k} item {item}", pc.rhs));
                assert_eq!(id, art.1[k].1, "{} slot {k}: the character's own button", pc.rhs);
                let e = sys.default_res.get(id).expect("RDO in DEFAULT.RES");
                let ResBody::Masked { slots, .. } = &e.body else { panic!("{id:#x} is not masked") };
                assert_eq!(slots.len(), 7, "{id:#x}: 7 states");
                let (_, img) = &slots[1];
                assert_eq!(
                    (img.width as i32, img.height as i32),
                    (tiles[k].1, SLOT_STRIP_H),
                    "{} slot {k} ({id:#x})",
                    pc.rhs
                );
            }
        }
        // Items no PC carries by default still find a button showing them.
        assert_eq!(slot_icon_rdo(PORTRAIT_ROBIN.0, 1, 3), Some(0x2c));
        assert_eq!(slot_icon_rdo(PORTRAIT_ROBIN.0, 0, 0), None);
    }

    /// In every mission, every hero's slots show a real icon (no "?" plate) and sit in the strip right
    /// under his own portrait, inside its column; strips of different heroes never overlap.
    #[test]
    fn every_mission_hero_slot_has_an_icon_under_its_portrait() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let dir = gd.find(&["DATA", "Levels"]).expect("Levels dir");
        let mut missions: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".rhm").map(str::to_string))
            .collect();
        missions.sort();
        let mut checked = 0;
        for m in &missions {
            let Ok(scene) = Scene::load(&gd, m) else { continue };
            let Ok(mut hud) = Hud::new(&gd, &sys, &scene) else { continue };
            for (w, h) in [(1024, 768), (1280, 720)] {
                hud.set_view_size(w, h);
                let first: Vec<usize> = hud.heroes.first().map(|x| x.sprite_idx).into_iter().collect();
                hud.sync_action_slots(&scene, &first, None);
                let cards = hud.portrait_rects();
                let rects = hud.action_slot_rects();
                for (i, hero) in hud.heroes.iter().enumerate() {
                    let Some(stats) = scene.actions.heroes.get(&hero.sprite_idx).and_then(|x| x.stats.as_ref()) else {
                        continue;
                    };
                    // A big band is a carousel (round 44): only the shown portraits carry strips.
                    if !cards.iter().any(|c| c.0 == i) {
                        assert!(rects.iter().all(|(s, _)| s.hero != hero.sprite_idx), "{m}: strip of a hidden portrait");
                        continue;
                    }
                    let shown = rects.iter().filter(|(s, _)| s.hero == hero.sprite_idx).count();
                    assert_eq!(shown, stats.slots.iter().filter(|&&i| i != 0).count(), "{m}: {} slots", hero.stem);
                }
                for (s, r) in &rects {
                    let i = hud.heroes.iter().position(|x| x.sprite_idx == s.hero).unwrap();
                    let card = cards.iter().find(|c| c.0 == i).unwrap().1;
                    let stem = &hud.heroes[i].stem;
                    let id = s.icon.unwrap_or_else(|| panic!("{m}: {stem} slot {} item {} has no icon", s.slot, s.item));
                    assert!(sys.default_res.get(id).is_some(), "{m}: RDO {id:#x} missing");
                    assert_eq!(r.y, card.y + card.h, "{m}: strip flush under the portrait");
                    assert!(r.x >= card.x && r.x + r.w <= card.x + card.w, "{m}: slot {r:?} outside card {card:?}");
                    assert!(r.y + r.h <= h as i32, "{m}: slot below the window");
                    for (s2, r2) in &rects {
                        if s2.hero != s.hero {
                            let apart = r.x + r.w <= r2.x || r2.x + r2.w <= r.x;
                            assert!(apart, "{m}: slots of two heroes overlap");
                        }
                    }
                }
                checked += rects.len();
            }
        }
        assert!(checked > 0);
    }

    /// The top-left badge shows `"Money: £%i"` over `"Clover: %i"` (`FUN_004c8140`) and stays clear of
    /// the Objectives panel at `y = 68`.
    #[test]
    fn money_counter_formats_and_fits_above_objectives() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        assert_eq!(Hud::format_money_label(&sys, 1250), "Money: £1250");
        hud.money = 123_456;
        hud.clovers = 2;
        for (w, h) in [(800, 600), (1024, 768), (1920, 1080)] {
            hud.set_view_size(w, h);
            let r = hud.clover_counter_rect(&sys);
            assert!(r.y + r.h <= 68, "{w}x{h}: badge {r:?} reaches the objectives panel");
        }
        let mut canvas = Canvas::from_surface(
            sdl3::surface::Surface::new(1024, 768, sdl3::pixels::PixelFormat::ABGR8888).unwrap(),
        )
        .unwrap();
        let tc = canvas.texture_creator();
        let mut tex = UiTextures::new(&tc);
        let mut tr = TextRenderer::new(&tc);
        hud.draw_clover_counter(&mut canvas, &mut tex, &mut tr, &sys).unwrap();
    }
}
