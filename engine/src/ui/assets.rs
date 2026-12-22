//! DEFAULT.RES ids, widget slots, rectangles and the menu strings.

use crate::formats::sres::{ResBody, ResEntry, ResImage};
use crate::text::TextSystem;
use sdl3::render::FRect;

pub const TEXT_MENU_STRINGS: u32 = 0xf_443b;

/// A screen point in the logical coordinates of a UI drawn at `scale` ([`super::paint::Ui::scaled`]).
pub fn ui_point(p: (f32, f32), scale: f32) -> (f32, f32) {
    let s = if scale > 0.0 { scale } else { 1.0 };
    (p.0 / s, p.1 / s)
}

// Buttons used on several screens.
pub const BTN_SCROLL_UP: u32 = 0xb8;
pub const BTN_SCROLL_DOWN: u32 = 0xb9;
/// Four-leaved clover (`33x39`, 4 states; `[portrait+0x5fc]`, its click calls `FUN_004a05a0`).
pub const BTN_CLOVER: u32 = 0xa5;
/// A soldier's helmet (`27x46`, `[portrait+0x6c8]`, `0x48fd29`): shows the enemy holding a lucky hero.
pub const BTN_CAPTOR: u32 = 0xd1;
/// A letter on an arrow (`94x31`, `[portrait+0x7bc]`): calls a reinforcement for a fallen merry man.
pub const BTN_REINFORCEMENT: u32 = 0xe0;
/// Icons of the skills a mission requires (`FUN_005db920`, frame by `FUN_005dcb10`).
pub const PICC_ACTION_ICONS: u32 = 0xf3;

// Menu backgrounds and widgets.
pub const PIC_CAMPAIGN_SCROLL: u32 = 0x7b;
pub const PIC_PAUSE_SCROLL: u32 = 0x93;
pub const PIC_WIDE_SCROLL: u32 = 0xa2;
pub const PIC_MENU_COLUMN: u32 = 0xba;
pub const PIC_DIVIDER: u32 = 0x11b;
/// Pictures of the movies (`RHMenuMovies` `0x53700f`, `0x537094`) **[obs]**.
pub const BTTN_MOVIE_INTRO: u32 = 0x129;
pub const BTTN_MOVIE_OUTRO: u32 = 0x12a;
/// The credits, `400x7659`, and what is behind them (`FUN_0052f540` `0x52f5a6`, `0x52f567`) **[obs]**.
pub const PIC_CREDITS_ROLL: u32 = 0x134;
pub const PIC_MAIN_SPLASH: u32 = 0x135;
pub const BTTN_MENU: u32 = 0xbe;
pub const NPTF_BAR: u32 = 0xbf;
pub const SLID_OPTIONS: u32 = 0xc9;

// Cursors; the others are in `CursorKind::cur_id`.
pub const CUR_DEFAULT: u32 = 0x11;
pub const CUR_WALK: u32 = 0x3a;
pub const CUR_HOVER_UI: u32 = 0x5d;

/// A `menu.fxg` sound: group and child (`0x5a9170((group << 16) | child)`).
pub type MenuSfx = (u32, usize);

// Each widget class picks its group (`0x5d56c0`) and maps its event codes to a child (`0x5d5790`): 0 hover, 2 click
// or release, 0x10 slider value changed, 0xe / 0xf row under the pointer / selected, 9 key bound **[bin]**.
/// Buttons and switches (`0x5d1bf0`).
pub const SFX_BUTTON_HOVER: MenuSfx = (2, 1);
pub const SFX_BUTTON_CLICK: MenuSfx = (2, 0);
/// Volume sliders (`0x5d3cb0`): the pointer comes on it, or the value changes.
pub const SFX_SLIDER_MOVE: MenuSfx = (11, 1);
pub const SFX_SLIDER_RELEASE: MenuSfx = (11, 0);
/// Lists (`0x5ccc00`): the pointer comes on a row or a row is selected; a row is used.
pub const SFX_LIST_PICK: MenuSfx = (20, 1);
pub const SFX_LIST_USE: MenuSfx = (20, 0);
/// Name entry (`0x5d25c0`): typing is silent.
pub const SFX_FIELD_HOVER: MenuSfx = (42, 1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RectI {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectI {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// A `w` x `h` rectangle in the middle of `self`.
    pub const fn centre(self, w: i32, h: i32) -> Self {
        Self::new(self.x + (self.w - w) / 2, self.y + (self.h - h) / 2, w, h)
    }

    /// Moved by `(dx, dy)`.
    pub const fn at(self, dx: i32, dy: i32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    /// Smaller by `d` on every side (larger when negative).
    pub const fn shrink(self, d: i32) -> Self {
        Self::new(self.x + d, self.y + d, self.w - 2 * d, self.h - 2 * d)
    }

    pub const fn with_h(self, h: i32) -> Self {
        Self { h, ..self }
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        let inside = |p: f32, from: i32, len: i32| p >= from as f32 && p < (from + len) as f32;
        inside(px, self.x, self.w) && inside(py, self.y, self.h)
    }

    /// The middle, as a pointer position.
    pub fn mid(self) -> (f32, f32) {
        ((self.x + self.w / 2) as f32, (self.y + self.h / 2) as f32)
    }

    pub fn overlaps(self, o: Self) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }

    /// Smallest rectangle containing both `self` and `other`.
    pub fn union(self, o: Self) -> Self {
        let x0 = self.x.min(o.x);
        let y0 = self.y.min(o.y);
        let x1 = (self.x + self.w).max(o.x + o.w);
        let y1 = (self.y + self.h).max(o.y + o.h);
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }
}

impl From<RectI> for FRect {
    fn from(r: RectI) -> Self {
        FRect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WidgetState {
    Disabled,
    #[default]
    Normal,
    Hover,
    Pressed,
}

impl WidgetState {
    /// Of an enabled button.
    pub fn of(hovered: bool, pressed: bool) -> Self {
        match (hovered, pressed) {
            (true, true) => Self::Pressed,
            (true, false) => Self::Hover,
            _ => Self::Normal,
        }
    }
}

pub fn find_slot(slots: &[(u8, ResImage)], want: u8) -> Option<&ResImage> {
    slots.iter().find(|(idx, _)| *idx == want).map(|(_, img)| img)
}

/// The first image of a masked entry among slots `order`, else its first one.
fn first_slot<'a>(entry: &'a ResEntry, order: &[u8]) -> Option<(u8, &'a ResImage)> {
    let ResBody::Masked { slots, .. } = &entry.body else { return None };
    let found = order.iter().find_map(|&i| Some((i, find_slot(slots, i)?)));
    found.or_else(|| slots.first().map(|(i, img)| (*i, img)))
}

/// Image of a `BTTN` in `state`: `s0` disabled (missing on `mask=0xe` buttons), `s1` normal,
/// `s2` hover, `s3` pressed or active (as in `DEFAULT.RES`).
pub fn slot_for_bttn(entry: &ResEntry, state: WidgetState) -> Option<(u8, &ResImage)> {
    first_slot(entry, match state {
        WidgetState::Disabled => &[0, 1, 2, 3],
        WidgetState::Normal => &[1, 2, 3, 0],
        WidgetState::Hover => &[2, 3, 1, 0],
        WidgetState::Pressed => &[3, 2, 1, 0],
    })
}

/// Image `want` of a masked `RDO ` entry (the 7-state HUD slot buttons `0x2b..0xc3`), else its normal one.
pub fn slot_for_rdo_index(entry: &ResEntry, want: u8) -> Option<(u8, &ResImage)> {
    first_slot(entry, &[want, 1])
}

/// String `idx` of the menu and HUD table `Level.res TEXT 0xf443b` (`""` when missing).
pub fn menu_text(sys: &TextSystem, idx: usize) -> &str {
    sys.text(TEXT_MENU_STRINGS, idx).unwrap_or("")
}

/// [`menu_text`], or the English `fallback` when it is empty.
pub fn menu_text_or<'a>(sys: &'a TextSystem, idx: usize, fallback: &'a str) -> &'a str {
    Some(menu_text(sys, idx)).filter(|s| !s.is_empty()).unwrap_or(fallback)
}

/// Replace the `%i`, `%d` and `%s` of `template` by `args` in turn.
pub fn format_text(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = template.to_string();
    let mut from = 0;
    for arg in args.iter().map(|a| a.to_string()) {
        let next = ["%i", "%d", "%s"].iter().filter_map(|p| out[from..].find(p)).min();
        let Some(at) = next.map(|i| from + i) else { break };
        out.replace_range(at..at + 2, &arg);
        from = at + arg.len();
    }
    out
}

pub fn bttn_size(sys: &TextSystem, id: u32) -> (i32, i32) {
    let img = sys.default_res.get(id).and_then(|e| slot_for_bttn(e, WidgetState::Normal));
    img.map_or((0, 0), |(_, img)| (img.width.into(), img.height.into()))
}
