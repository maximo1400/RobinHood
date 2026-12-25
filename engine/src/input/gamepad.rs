//! Gamepad play **[eng]**: SDL3's gamepad API (Xbox / PlayStation / Switch layouts through SDL's
//! mapping database) turned into the mouse and keyboard events the game already understands.
//!
//! The original reads a DirectInput joystick only for QuickActions (`FUN_00519c70`: button 7
//! released plans, button 5 held + one tap launches the current hero's first QuickAction, two taps
//! everyone's; `notes/actions.md`). Everything else here is engine-only: a virtual cursor on the
//! left stick, clicks on the face buttons, the camera on the right stick, and a few direct
//! commands ([`PadCommand`]) where no single key stands for the action (next hero, next action
//! slot, crouch toggle). The layout is documented in `engine/README.md` and `notes/hud-menus.md`.
//!
//! [`GamepadMapper`] holds no SDL handles so it can be driven by synthetic events in tests;
//! [`Gamepads`] owns the subsystem and the open devices (hot-plug).

use sdl3::event::Event;
use sdl3::gamepad::{Axis, Button};
use sdl3::keyboard::{Keycode, Mod, Scancode};
use sdl3::mouse::{MouseButton, MouseState, MouseWheelDirection};

/// Radial dead zone of both sticks, as a share of full deflection.
pub const DEADZONE: f32 = 0.18;
/// A trigger counts as pressed above this share, released below [`TRIGGER_RELEASE`].
pub const TRIGGER_PRESS: f32 = 0.5;
pub const TRIGGER_RELEASE: f32 = 0.3;
/// Cursor speed at full deflection before acceleration, in window heights per second.
pub const CURSOR_SPEED: f32 = 0.75;
/// Holding the stick near full deflection ramps the speed up to this factor over [`ACCEL_TIME`].
pub const ACCEL_MAX: f32 = 2.5;
pub const ACCEL_TIME: f32 = 0.6;
/// Share of the speed in precise mode (left stick click).
pub const PRECISE: f32 = 0.3;
/// Deflection from which acceleration builds up.
pub const ACCEL_FROM: f32 = 0.9;
/// D-pad auto-repeat in menus: first repeat after, then every.
pub const REPEAT_DELAY: f32 = 0.35;
pub const REPEAT_EVERY: f32 = 0.09;
/// Bumper zoom repeat while held.
pub const ZOOM_REPEAT: f32 = 0.18;
/// Two taps within this make the second QuickAction launch everyone's (`FUN_00519c70`, 250 ms) **[bin]**.
pub const DOUBLE_TAP: f64 = 0.25;
/// Two A presses within this and [`DOUBLE_CLICK_PX`] are a double click (menu lists).
pub const DOUBLE_CLICK: f64 = 0.4;
pub const DOUBLE_CLICK_PX: f32 = 6.0;
/// Right stick wheel notches per second at full deflection in menus.
pub const MENU_WHEEL_RATE: f32 = 10.0;
/// Range of the Options cursor speed factor.
pub const MIN_CURSOR_SPEED: f32 = 0.25;
pub const MAX_CURSOR_SPEED: f32 = 3.0;

const LMASK: u32 = 1;
const RMASK: u32 = 4;

/// What the pad drives: the mission (orders, camera) or any other screen (menus, briefing,
/// campaign map, outcome), where it is a cursor with Enter / Esc / arrows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadContext {
    Playing,
    Menu,
}

/// Mission actions without a single key to stand for them, run by the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadCommand {
    /// Select the previous (`-1`) or next (`1`) hero alone.
    CycleHero(i32),
    /// Arm the next action slot of the lead hero; past the last one, disarm.
    CycleActionSlot,
    SelectAll,
    /// Crouch the selected heroes, or stand them up when any is crouching.
    ToggleCrouch,
    /// The plan button / Save QuickAction key (original: button 7 released).
    PlanQuickAction,
    /// Original: button 5 held + one tap = the lead hero's first QuickAction, two taps = everyone's.
    LaunchQuickActions { all: bool },
    ClearQuickActions,
    TogglePause,
    OpenPauseMenu,
    /// One step through the game speeds (`[` / `]`).
    Speed(i32),
    /// F6.
    Rewind,
}

/// One result of the mapping: an SDL event to dispatch as if it came from the mouse or keyboard
/// (with the modifiers it is to be seen with), or a session command.
#[derive(Debug, Clone)]
pub enum PadOutput {
    Event { ev: Event, mods: Mod },
    Command(PadCommand),
}

/// Stick `(x, y)` in `-1..=1` after a radial dead zone, rescaled so the edge of the dead zone is 0:
/// `(direction x, direction y, magnitude 0..=1)`.
pub fn radial_deadzone(x: f32, y: f32, dead: f32) -> (f32, f32, f32) {
    let m = x.hypot(y);
    if m <= dead || !m.is_finite() {
        return (0.0, 0.0, 0.0);
    }
    let mag = ((m - dead) / (1.0 - dead)).min(1.0);
    (x / m, y / m, mag)
}

/// Response curve: quadratic, so small deflections move slowly (aiming) and full ones fast.
pub fn response(mag: f32) -> f32 {
    mag * mag
}

/// Acceleration factor after `t` seconds near full deflection.
pub fn acceleration(t: f32) -> f32 {
    1.0 + (ACCEL_MAX - 1.0) * (t / ACCEL_TIME).clamp(0.0, 1.0)
}

fn axis_value(v: i16) -> f32 {
    (v as f32 / 32767.0).clamp(-1.0, 1.0)
}

fn axis_index(a: Axis) -> usize {
    match a {
        Axis::LeftX => 0,
        Axis::LeftY => 1,
        Axis::RightX => 2,
        Axis::RightY => 3,
        Axis::TriggerLeft => 4,
        Axis::TriggerRight => 5,
    }
}

/// The source of the virtual right button: X (West) or the right trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightSource {
    West,
    Trigger,
}

#[derive(Debug, Clone)]
pub struct GamepadMapper {
    pub enabled: bool,
    /// Options cursor speed factor, [`MIN_CURSOR_SPEED`]..=[`MAX_CURSOR_SPEED`].
    pub cursor_speed: f32,
    devices: Vec<u32>,
    cursor: (f32, f32),
    axes: [f32; 6],
    /// Left trigger past its threshold: the Shift layer.
    lt: bool,
    /// Right trigger past its threshold.
    rt: bool,
    left_down: bool,
    right_down: Option<RightSource>,
    /// The right press was made with the left trigger held as Ctrl (LT + RT).
    right_ctrl: bool,
    precise: bool,
    accel_t: f32,
    /// D-pad button auto-repeating in menus, with the time to its next repeat.
    repeat: Option<(Button, f32)>,
    zoom_repeat: Option<(Button, f32)>,
    menu_wheel: f32,
    time: f64,
    last_click: Option<(f64, (f32, f32))>,
    last_launch: Option<f64>,
}

impl Default for GamepadMapper {
    fn default() -> Self {
        Self::new(true, 1.0)
    }
}

impl GamepadMapper {
    pub fn new(enabled: bool, cursor_speed: f32) -> Self {
        Self {
            enabled,
            cursor_speed: clamp_speed(cursor_speed),
            devices: Vec::new(),
            cursor: (0.0, 0.0),
            axes: [0.0; 6],
            lt: false,
            rt: false,
            left_down: false,
            right_down: None,
            right_ctrl: false,
            precise: false,
            accel_t: 0.0,
            repeat: None,
            zoom_repeat: None,
            menu_wheel: 0.0,
            time: 0.0,
            last_click: None,
            last_launch: None,
        }
    }

    /// Options changed: switching the pad off lets go of anything it holds.
    pub fn configure(&mut self, enabled: bool, cursor_speed: f32) -> Vec<PadOutput> {
        self.cursor_speed = clamp_speed(cursor_speed);
        let out = if self.enabled && !enabled { self.release_all() } else { Vec::new() };
        self.enabled = enabled;
        out
    }

    pub fn connected(&self) -> &[u32] {
        &self.devices
    }

    /// Whether the pad does anything: enabled with a device connected.
    pub fn active(&self) -> bool {
        self.enabled && !self.devices.is_empty()
    }

    pub fn added(&mut self, id: u32) {
        if !self.devices.contains(&id) {
            self.devices.push(id);
        }
    }

    /// A pad unplugged: its held buttons and sticks are let go (no stuck drag or scroll).
    pub fn removed(&mut self, id: u32) -> Vec<PadOutput> {
        let had = self.devices.len();
        self.devices.retain(|&d| d != id);
        if self.devices.len() == had {
            return Vec::new();
        }
        self.release_all()
    }

    pub fn cursor(&self) -> (f32, f32) {
        self.cursor
    }

    pub fn precise(&self) -> bool {
        self.precise
    }

    /// The hardware mouse moved: the cursor is the mouse's again, and the pad carries on from there.
    pub fn mouse_moved(&mut self, x: f32, y: f32) {
        self.cursor = (x, y);
    }

    /// Modifiers the pad holds right now (the Shift layer, or Ctrl for an LT + RT press).
    pub fn held_mods(&self) -> Mod {
        if !self.enabled {
            Mod::NOMOD
        } else if self.right_ctrl {
            Mod::LCTRLMOD
        } else if self.lt {
            Mod::LSHIFTMOD
        } else {
            Mod::NOMOD
        }
    }

    /// Camera scroll direction from the right stick, each axis `-1..=1` (mission only).
    pub fn camera_scroll(&self) -> (f32, f32) {
        if !self.active() {
            return (0.0, 0.0);
        }
        let (dx, dy, mag) = radial_deadzone(self.axes[2], self.axes[3], DEADZONE);
        let k = mag.powf(1.5);
        (dx * k, dy * k)
    }

    fn mouse_state(&self) -> MouseState {
        let mut bits = 0;
        if self.left_down {
            bits |= LMASK;
        }
        if self.right_down.is_some() {
            bits |= RMASK;
        }
        MouseState::from_sdl_state(bits)
    }

    fn ev(&self, ev: Event) -> PadOutput {
        PadOutput::Event { ev, mods: self.held_mods() }
    }

    fn button_event(&self, down: bool, btn: MouseButton, clicks: u8) -> Event {
        let (x, y) = self.cursor;
        if down {
            Event::MouseButtonDown { timestamp: 0, window_id: 0, which: 0, mouse_btn: btn, clicks, x, y }
        } else {
            Event::MouseButtonUp { timestamp: 0, window_id: 0, which: 0, mouse_btn: btn, clicks, x, y }
        }
    }

    fn wheel(&self, up: bool) -> PadOutput {
        let (x, y) = self.cursor;
        let v = if up { 1.0 } else { -1.0 };
        self.ev(Event::MouseWheel {
            timestamp: 0,
            window_id: 0,
            which: 0,
            x: 0.0,
            y: v,
            direction: MouseWheelDirection::Normal,
            mouse_x: x,
            mouse_y: y,
            integer_x: 0,
            integer_y: v as i32,
        })
    }

    /// A key press and its release.
    fn tap(&self, key: Keycode, sc: Scancode) -> [PadOutput; 2] {
        let mods = self.held_mods();
        let down = Event::KeyDown { timestamp: 0, window_id: 0, keycode: Some(key), scancode: Some(sc), keymod: mods, repeat: false, which: 0, raw: 0 };
        let up = Event::KeyUp { timestamp: 0, window_id: 0, keycode: Some(key), scancode: Some(sc), keymod: mods, repeat: false, which: 0, raw: 0 };
        [PadOutput::Event { ev: down, mods }, PadOutput::Event { ev: up, mods }]
    }

    fn left(&mut self, down: bool, ctx: PadContext) -> Vec<PadOutput> {
        if self.left_down == down {
            return Vec::new();
        }
        self.left_down = down;
        let mut clicks = 1;
        if down {
            let now = (self.time, self.cursor);
            if ctx == PadContext::Menu
                && let Some((t, p)) = self.last_click
                && now.0 - t <= DOUBLE_CLICK
                && (p.0 - now.1.0).hypot(p.1 - now.1.1) <= DOUBLE_CLICK_PX
            {
                clicks = 2;
                self.last_click = None;
            } else {
                self.last_click = Some(now);
            }
        }
        vec![self.ev(self.button_event(down, MouseButton::Left, clicks))]
    }

    fn right(&mut self, down: bool, src: RightSource) -> Vec<PadOutput> {
        match (down, self.right_down) {
            (true, None) => {
                self.right_ctrl = src == RightSource::Trigger && self.lt;
                self.right_down = Some(src);
                vec![self.ev(self.button_event(true, MouseButton::Right, 1))]
            }
            (false, Some(s)) if s == src => {
                let out = vec![self.ev(self.button_event(false, MouseButton::Right, 1))];
                self.right_down = None;
                self.right_ctrl = false;
                out
            }
            _ => Vec::new(),
        }
    }

    fn release_all(&mut self) -> Vec<PadOutput> {
        let mut out = Vec::new();
        if self.left_down {
            out.extend(self.left(false, PadContext::Playing));
        }
        if let Some(src) = self.right_down {
            out.extend(self.right(false, src));
        }
        self.axes = [0.0; 6];
        self.lt = false;
        self.rt = false;
        self.repeat = None;
        self.zoom_repeat = None;
        self.accel_t = 0.0;
        self.menu_wheel = 0.0;
        out
    }

    /// Map one SDL event. `None`: not a gamepad event, dispatch it as usual. `Some`: the gamepad
    /// event, consumed, and what it stands for (nothing while the pad is off).
    pub fn handle(&mut self, ev: &Event, ctx: PadContext) -> Option<Vec<PadOutput>> {
        match *ev {
            Event::GamepadAxisMotion { axis, value, .. } => Some(self.axis(axis, axis_value(value))),
            Event::GamepadButtonDown { button, .. } => Some(if self.enabled { self.button(button, true, ctx) } else { Vec::new() }),
            Event::GamepadButtonUp { button, .. } => Some(if self.enabled { self.button(button, false, ctx) } else { Vec::new() }),
            Event::GamepadAdded { .. }
            | Event::GamepadRemoved { .. }
            | Event::GamepadRemapped { .. }
            | Event::GamepadTouchpadDown { .. }
            | Event::GamepadTouchpadMotion { .. }
            | Event::GamepadTouchpadUp { .. } => Some(Vec::new()),
            _ => None,
        }
    }

    fn axis(&mut self, axis: Axis, v: f32) -> Vec<PadOutput> {
        self.axes[axis_index(axis)] = v;
        if !self.enabled {
            return Vec::new();
        }
        match axis {
            Axis::TriggerLeft => {
                self.lt = if self.lt { v > TRIGGER_RELEASE } else { v > TRIGGER_PRESS };
                Vec::new()
            }
            Axis::TriggerRight => {
                let was = self.rt;
                self.rt = if was { v > TRIGGER_RELEASE } else { v > TRIGGER_PRESS };
                if self.rt != was { self.right(self.rt, RightSource::Trigger) } else { Vec::new() }
            }
            _ => Vec::new(),
        }
    }

    fn button(&mut self, b: Button, down: bool, ctx: PadContext) -> Vec<PadOutput> {
        use Button::*;
        use PadCommand::*;
        let cmd = |c| vec![PadOutput::Command(c)];
        match b {
            South => return self.left(down, ctx),
            West => return self.right(down, RightSource::West),
            LeftShoulder | RightShoulder => {
                if !down {
                    if self.zoom_repeat.is_some_and(|(z, _)| z == b) {
                        self.zoom_repeat = None;
                    }
                    return Vec::new();
                }
                self.zoom_repeat = Some((b, ZOOM_REPEAT * 2.0));
                return vec![self.wheel(b == RightShoulder)];
            }
            LeftStick if down => {
                self.precise = !self.precise;
                return Vec::new();
            }
            _ => {}
        }
        if matches!(b, DPadUp | DPadDown | DPadLeft | DPadRight) && !down {
            if self.repeat.is_some_and(|(r, _)| r == b) {
                self.repeat = None;
            }
            return Vec::new();
        }
        if !down {
            return Vec::new();
        }
        match ctx {
            PadContext::Playing => match (b, self.lt) {
                (East, _) => self.tap(Keycode::Escape, Scancode::Escape).into(),
                (North, false) => cmd(PlanQuickAction),
                (North, true) => {
                    let all = self.last_launch.is_some_and(|t| self.time - t <= DOUBLE_TAP);
                    self.last_launch = if all { None } else { Some(self.time) };
                    cmd(LaunchQuickActions { all })
                }
                (DPadLeft, false) => cmd(CycleHero(-1)),
                (DPadRight, false) => cmd(CycleHero(1)),
                (DPadUp, false) => cmd(CycleActionSlot),
                (DPadDown, false) => cmd(SelectAll),
                (DPadLeft, true) => cmd(Speed(-1)),
                (DPadRight, true) => cmd(Speed(1)),
                (DPadUp, true) => cmd(Rewind),
                (DPadDown, true) => cmd(ClearQuickActions),
                (RightStick, _) => cmd(ToggleCrouch),
                (Start, _) => cmd(OpenPauseMenu),
                (Back, _) => cmd(TogglePause),
                _ => Vec::new(),
            },
            PadContext::Menu => match b {
                East | Start => self.tap(Keycode::Escape, Scancode::Escape).into(),
                North => self.tap(Keycode::Return, Scancode::Return).into(),
                Back => self.tap(Keycode::Tab, Scancode::Tab).into(),
                DPadUp | DPadDown | DPadLeft | DPadRight => {
                    self.repeat = Some((b, REPEAT_DELAY));
                    self.arrow(b).into()
                }
                _ => Vec::new(),
            },
        }
    }

    fn arrow(&self, b: Button) -> [PadOutput; 2] {
        match b {
            Button::DPadUp => self.tap(Keycode::Up, Scancode::Up),
            Button::DPadDown => self.tap(Keycode::Down, Scancode::Down),
            Button::DPadLeft => self.tap(Keycode::Left, Scancode::Left),
            _ => self.tap(Keycode::Right, Scancode::Right),
        }
    }

    /// Once a frame: the cursor follows the left stick, held D-pad and bumpers repeat, and in menus
    /// the right stick turns the wheel. `view` bounds the cursor (window pixels).
    pub fn update(&mut self, dt: f32, view: (u32, u32), ctx: PadContext) -> Vec<PadOutput> {
        self.time += dt as f64;
        let mut out = Vec::new();
        if !self.active() {
            return out;
        }
        let (dx, dy, mag) = radial_deadzone(self.axes[0], self.axes[1], DEADZONE);
        if mag > 0.0 {
            self.accel_t = if mag >= ACCEL_FROM { (self.accel_t + dt).min(ACCEL_TIME) } else { (self.accel_t - 2.0 * dt).max(0.0) };
            let precise = if self.precise { PRECISE } else { 1.0 };
            let speed = CURSOR_SPEED * view.1 as f32 * self.cursor_speed * response(mag) * acceleration(self.accel_t) * precise;
            let (w, h) = ((view.0 as f32 - 1.0).max(0.0), (view.1 as f32 - 1.0).max(0.0));
            let (x0, y0) = self.cursor;
            let x = (x0 + dx * speed * dt).clamp(0.0, w);
            let y = (y0 + dy * speed * dt).clamp(0.0, h);
            if (x, y) != (x0, y0) {
                self.cursor = (x, y);
                let mousestate = self.mouse_state();
                out.push(self.ev(Event::MouseMotion { timestamp: 0, window_id: 0, which: 0, mousestate, x, y, xrel: x - x0, yrel: y - y0 }));
            }
        } else {
            self.accel_t = 0.0;
        }
        if let Some((b, t)) = self.repeat {
            let t = t - dt;
            if t <= 0.0 {
                self.repeat = Some((b, t + REPEAT_EVERY));
                if ctx == PadContext::Menu {
                    out.extend(self.arrow(b));
                }
            } else {
                self.repeat = Some((b, t));
            }
        }
        if let Some((b, t)) = self.zoom_repeat {
            let t = t - dt;
            if t <= 0.0 {
                self.zoom_repeat = Some((b, t + ZOOM_REPEAT));
                out.push(self.wheel(b == Button::RightShoulder));
            } else {
                self.zoom_repeat = Some((b, t));
            }
        }
        if ctx == PadContext::Menu {
            let (_, ry, mag) = radial_deadzone(0.0, self.axes[3], DEADZONE);
            self.menu_wheel += -ry * mag * MENU_WHEEL_RATE * dt;
            while self.menu_wheel.abs() >= 1.0 {
                let up = self.menu_wheel > 0.0;
                self.menu_wheel -= if up { 1.0 } else { -1.0 };
                out.push(self.wheel(up));
            }
            if mag == 0.0 {
                self.menu_wheel = 0.0;
            }
        }
        out
    }
}

pub fn clamp_speed(s: f32) -> f32 {
    if s.is_finite() { s.clamp(MIN_CURSOR_SPEED, MAX_CURSOR_SPEED) } else { 1.0 }
}

/// The gamepad subsystem and the open pads: opened on `GamepadAdded` (SDL also sends it for pads
/// connected at start), closed on `GamepadRemoved`.
pub struct Gamepads {
    subsystem: Option<sdl3::GamepadSubsystem>,
    open: Vec<sdl3::gamepad::Gamepad>,
    pub mapper: GamepadMapper,
}

impl Gamepads {
    pub fn new(sdl: &sdl3::Sdl, enabled: bool, cursor_speed: f32) -> Self {
        let subsystem = match sdl.gamepad() {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("warning: gamepad support disabled: {e}");
                None
            }
        };
        Self { subsystem, open: Vec::new(), mapper: GamepadMapper::new(enabled, cursor_speed) }
    }

    /// As [`GamepadMapper::handle`], opening and closing pads as they come and go.
    pub fn handle(&mut self, ev: &Event, ctx: PadContext) -> Option<Vec<PadOutput>> {
        match *ev {
            Event::GamepadAdded { which, .. } => {
                let id = which.raw();
                if let Some(sub) = self.subsystem.as_ref()
                    && !self.mapper.connected().contains(&id)
                {
                    match sub.open(which) {
                        Ok(pad) => {
                            eprintln!("gamepad connected: {}", pad.name().unwrap_or_else(|| "unknown".into()));
                            self.open.push(pad);
                            self.mapper.added(id);
                        }
                        Err(e) => eprintln!("warning: cannot open gamepad {id}: {e}"),
                    }
                }
                Some(Vec::new())
            }
            Event::GamepadRemoved { which, .. } => {
                let id = which.raw();
                self.open.retain(|p| p.id().map_or(true, |j| j.raw() != id));
                if self.mapper.connected().contains(&id) {
                    eprintln!("gamepad disconnected");
                }
                Some(self.mapper.removed(id))
            }
            _ => self.mapper.handle(ev, ctx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdl3::joystick::JoystickId;

    const VIEW: (u32, u32) = (1000, 800);

    fn pad() -> GamepadMapper {
        let mut m = GamepadMapper::new(true, 1.0);
        m.added(7);
        m.mouse_moved(500.0, 400.0);
        m
    }

    fn btn(m: &mut GamepadMapper, b: Button, down: bool, ctx: PadContext) -> Vec<PadOutput> {
        let which = JoystickId::new(7);
        let ev = if down {
            Event::GamepadButtonDown { timestamp: 0, which, button: b }
        } else {
            Event::GamepadButtonUp { timestamp: 0, which, button: b }
        };
        m.handle(&ev, ctx).expect("a gamepad event")
    }

    fn axis(m: &mut GamepadMapper, axis: Axis, v: f32, ctx: PadContext) -> Vec<PadOutput> {
        let ev = Event::GamepadAxisMotion { timestamp: 0, which: JoystickId::new(7), axis, value: (v * 32767.0) as i16 };
        m.handle(&ev, ctx).expect("a gamepad event")
    }

    fn events(out: &[PadOutput]) -> Vec<(Event, Mod)> {
        out.iter().filter_map(|o| match o {
            PadOutput::Event { ev, mods } => Some((ev.clone(), *mods)),
            _ => None,
        }).collect()
    }

    fn commands(out: &[PadOutput]) -> Vec<PadCommand> {
        out.iter().filter_map(|o| match o {
            PadOutput::Command(c) => Some(*c),
            _ => None,
        }).collect()
    }

    fn keys(out: &[PadOutput]) -> Vec<(Keycode, bool)> {
        events(out).into_iter().filter_map(|(e, _)| match e {
            Event::KeyDown { keycode: Some(k), .. } => Some((k, true)),
            Event::KeyUp { keycode: Some(k), .. } => Some((k, false)),
            _ => None,
        }).collect()
    }

    #[test]
    fn deadzone_and_curve() {
        assert_eq!(radial_deadzone(0.1, 0.1, DEADZONE), (0.0, 0.0, 0.0));
        assert_eq!(radial_deadzone(f32::NAN, 0.0, DEADZONE).2, 0.0);
        let (dx, dy, m) = radial_deadzone(1.0, 0.0, DEADZONE);
        assert_eq!((dx, dy, m), (1.0, 0.0, 1.0));
        // Just past the dead zone starts from 0, the diagonal corner is clamped to 1.
        assert!(radial_deadzone(DEADZONE + 0.01, 0.0, DEADZONE).2 < 0.02);
        assert_eq!(radial_deadzone(1.0, 1.0, DEADZONE).2, 1.0);
        assert!(response(0.5) < 0.5 && response(1.0) == 1.0);
        assert_eq!(acceleration(0.0), 1.0);
        assert_eq!(acceleration(ACCEL_TIME * 10.0), ACCEL_MAX);
    }

    #[test]
    fn left_stick_moves_the_cursor_with_acceleration_and_precise_mode() {
        let mut m = pad();
        // Inside the dead zone nothing moves.
        axis(&mut m, Axis::LeftX, 0.1, PadContext::Playing);
        assert!(m.update(0.016, VIEW, PadContext::Playing).is_empty());
        axis(&mut m, Axis::LeftX, 1.0, PadContext::Playing);
        let out = m.update(0.1, VIEW, PadContext::Playing);
        let [(Event::MouseMotion { x, y, xrel, yrel, .. }, _)] = events(&out)[..] else { panic!("{out:?}") };
        assert!(x > 500.0 && y == 400.0 && yrel == 0.0 && (xrel - (x - 500.0)).abs() < 1e-3);
        let first = xrel;
        // Held at full deflection, it speeds up.
        for _ in 0..10 {
            m.update(0.1, VIEW, PadContext::Playing);
        }
        m.mouse_moved(100.0, 400.0);
        let out = m.update(0.1, VIEW, PadContext::Playing);
        let [(Event::MouseMotion { xrel, .. }, _)] = events(&out)[..] else { panic!() };
        let expected = first * ACCEL_MAX / acceleration(0.1);
        assert!((xrel - expected).abs() < 0.5, "{xrel} vs {expected}");
        // Precise mode (L3) slows it down.
        btn(&mut m, Button::LeftStick, true, PadContext::Playing);
        btn(&mut m, Button::LeftStick, false, PadContext::Playing);
        assert!(m.precise());
        m.mouse_moved(100.0, 400.0);
        let out = m.update(0.1, VIEW, PadContext::Playing);
        let [(Event::MouseMotion { xrel: slow, .. }, _)] = events(&out)[..] else { panic!() };
        assert!((slow - xrel * PRECISE).abs() < 0.5);
        // The cursor stays in the window.
        for _ in 0..100 {
            m.update(0.1, VIEW, PadContext::Playing);
        }
        assert_eq!(m.cursor(), (VIEW.0 as f32 - 1.0, 400.0));
        assert!(m.update(0.1, VIEW, PadContext::Playing).is_empty());
        // The Options speed factor scales the motion.
        let mut fast = pad();
        fast.configure(true, 2.0);
        axis(&mut fast, Axis::LeftX, 1.0, PadContext::Playing);
        let out = fast.update(0.1, VIEW, PadContext::Playing);
        let [(Event::MouseMotion { xrel, .. }, _)] = events(&out)[..] else { panic!() };
        assert!((xrel - first * 2.0).abs() < 0.01);
    }

    #[test]
    fn a_and_x_are_the_mouse_buttons_and_hold_to_drag() {
        let mut m = pad();
        let out = btn(&mut m, Button::South, true, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseButtonDown { mouse_btn: MouseButton::Left, x: 500.0, y: 400.0, .. }, _)]));
        // Hold A + stick: motion with the left button held = box select.
        axis(&mut m, Axis::LeftY, 1.0, PadContext::Playing);
        let out = m.update(0.1, VIEW, PadContext::Playing);
        let [(Event::MouseMotion { mousestate, y, .. }, _)] = events(&out)[..] else { panic!() };
        assert!(mousestate.left() && !mousestate.right() && y > 400.0);
        let out = btn(&mut m, Button::South, false, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseButtonUp { mouse_btn: MouseButton::Left, y: uy, .. }, _)] if uy == y));
        // X and the right trigger are the right button; a second source does not press it twice.
        let out = btn(&mut m, Button::West, true, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseButtonDown { mouse_btn: MouseButton::Right, .. }, _)]));
        assert!(axis(&mut m, Axis::TriggerRight, 1.0, PadContext::Playing).is_empty());
        let out = m.update(0.1, VIEW, PadContext::Playing);
        let [(Event::MouseMotion { mousestate, .. }, _)] = events(&out)[..] else { panic!() };
        assert!(mousestate.right());
        assert!(axis(&mut m, Axis::TriggerRight, 0.0, PadContext::Playing).is_empty());
        let out = btn(&mut m, Button::West, false, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseButtonUp { mouse_btn: MouseButton::Right, .. }, _)]));
        // The trigger has hysteresis.
        let out = axis(&mut m, Axis::TriggerRight, 0.6, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseButtonDown { mouse_btn: MouseButton::Right, .. }, _)]));
        assert!(axis(&mut m, Axis::TriggerRight, 0.4, PadContext::Playing).is_empty());
        let out = axis(&mut m, Axis::TriggerRight, 0.1, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseButtonUp { mouse_btn: MouseButton::Right, .. }, _)]));
    }

    #[test]
    fn left_trigger_is_shift_and_with_the_right_trigger_ctrl() {
        let mut m = pad();
        axis(&mut m, Axis::TriggerLeft, 1.0, PadContext::Playing);
        assert_eq!(m.held_mods(), Mod::LSHIFTMOD);
        let out = btn(&mut m, Button::South, true, PadContext::Playing);
        assert_eq!(events(&out)[0].1, Mod::LSHIFTMOD);
        btn(&mut m, Button::South, false, PadContext::Playing);
        let out = axis(&mut m, Axis::TriggerRight, 1.0, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseButtonDown { mouse_btn: MouseButton::Right, .. }, Mod::LCTRLMOD)]));
        let out = axis(&mut m, Axis::TriggerRight, 0.0, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseButtonUp { .. }, Mod::LCTRLMOD)]));
        assert_eq!(m.held_mods(), Mod::LSHIFTMOD);
        axis(&mut m, Axis::TriggerLeft, 0.0, PadContext::Playing);
        assert_eq!(m.held_mods(), Mod::NOMOD);
    }

    #[test]
    fn mission_buttons_map_to_keys_and_commands() {
        use PadCommand::*;
        let mut m = pad();
        let press = |m: &mut GamepadMapper, b| btn(m, b, true, PadContext::Playing);
        assert_eq!(keys(&press(&mut m, Button::East)), [(Keycode::Escape, true), (Keycode::Escape, false)]);
        assert_eq!(commands(&press(&mut m, Button::Start)), [OpenPauseMenu]);
        assert_eq!(commands(&press(&mut m, Button::Back)), [TogglePause]);
        assert_eq!(commands(&press(&mut m, Button::DPadLeft)), [CycleHero(-1)]);
        assert_eq!(commands(&press(&mut m, Button::DPadRight)), [CycleHero(1)]);
        assert_eq!(commands(&press(&mut m, Button::DPadUp)), [CycleActionSlot]);
        assert_eq!(commands(&press(&mut m, Button::DPadDown)), [SelectAll]);
        assert_eq!(commands(&press(&mut m, Button::RightStick)), [ToggleCrouch]);
        assert_eq!(commands(&press(&mut m, Button::North)), [PlanQuickAction]);
        // No D-pad repeat in the mission.
        assert!(m.update(1.0, VIEW, PadContext::Playing).is_empty());
        // The Shift layer.
        axis(&mut m, Axis::TriggerLeft, 1.0, PadContext::Playing);
        assert_eq!(commands(&press(&mut m, Button::DPadLeft)), [Speed(-1)]);
        assert_eq!(commands(&press(&mut m, Button::DPadRight)), [Speed(1)]);
        assert_eq!(commands(&press(&mut m, Button::DPadUp)), [Rewind]);
        assert_eq!(commands(&press(&mut m, Button::DPadDown)), [ClearQuickActions]);
        // LT + Y: one tap launches the lead hero's first QuickAction, a quick second tap everyone's.
        assert_eq!(commands(&press(&mut m, Button::North)), [LaunchQuickActions { all: false }]);
        m.update(0.1, VIEW, PadContext::Playing);
        assert_eq!(commands(&press(&mut m, Button::North)), [LaunchQuickActions { all: true }]);
        m.update(0.5, VIEW, PadContext::Playing);
        assert_eq!(commands(&press(&mut m, Button::North)), [LaunchQuickActions { all: false }]);
        m.update(0.5, VIEW, PadContext::Playing);
        assert_eq!(commands(&press(&mut m, Button::North)), [LaunchQuickActions { all: false }]);
        // Releases do nothing.
        assert!(btn(&mut m, Button::North, false, PadContext::Playing).is_empty());
    }

    #[test]
    fn bumpers_zoom_at_the_cursor_and_repeat() {
        let mut m = pad();
        let out = btn(&mut m, Button::RightShoulder, true, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseWheel { y: 1.0, mouse_x: 500.0, mouse_y: 400.0, .. }, _)]));
        assert!(m.update(ZOOM_REPEAT, VIEW, PadContext::Playing).is_empty());
        let out = m.update(ZOOM_REPEAT, VIEW, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseWheel { y: 1.0, .. }, _)]));
        btn(&mut m, Button::RightShoulder, false, PadContext::Playing);
        assert!(m.update(1.0, VIEW, PadContext::Playing).is_empty());
        let out = btn(&mut m, Button::LeftShoulder, true, PadContext::Playing);
        assert!(matches!(events(&out)[..], [(Event::MouseWheel { y: -1.0, .. }, _)]));
    }

    #[test]
    fn menus_take_the_dpad_as_arrows_with_repeat() {
        let mut m = pad();
        let menu = PadContext::Menu;
        assert_eq!(keys(&btn(&mut m, Button::DPadDown, true, menu)), [(Keycode::Down, true), (Keycode::Down, false)]);
        assert!(m.update(REPEAT_DELAY - 0.05, VIEW, menu).is_empty());
        assert_eq!(keys(&m.update(0.06, VIEW, menu)), [(Keycode::Down, true), (Keycode::Down, false)]);
        assert_eq!(keys(&m.update(REPEAT_EVERY, VIEW, menu)).len(), 2);
        btn(&mut m, Button::DPadDown, false, menu);
        assert!(m.update(1.0, VIEW, menu).is_empty());
        assert_eq!(keys(&btn(&mut m, Button::North, true, menu)), [(Keycode::Return, true), (Keycode::Return, false)]);
        assert_eq!(keys(&btn(&mut m, Button::East, true, menu))[0], (Keycode::Escape, true));
        assert_eq!(keys(&btn(&mut m, Button::Start, true, menu))[0], (Keycode::Escape, true));
        assert_eq!(keys(&btn(&mut m, Button::Back, true, menu))[0], (Keycode::Tab, true));
        assert!(commands(&btn(&mut m, Button::DPadLeft, true, menu)).is_empty());
        btn(&mut m, Button::DPadLeft, false, menu);
        // Two quick A presses on the same spot are a double click (load a save, pick a profile).
        let clicks = |out: &[PadOutput]| match events(out)[..] {
            [(Event::MouseButtonDown { clicks, .. }, _)] => clicks,
            _ => panic!(),
        };
        assert_eq!(clicks(&btn(&mut m, Button::South, true, menu)), 1);
        btn(&mut m, Button::South, false, menu);
        m.update(0.1, VIEW, menu);
        assert_eq!(clicks(&btn(&mut m, Button::South, true, menu)), 2);
        btn(&mut m, Button::South, false, menu);
        m.update(1.0, VIEW, menu);
        assert_eq!(clicks(&btn(&mut m, Button::South, true, menu)), 1);
        btn(&mut m, Button::South, false, menu);
        // The right stick turns the wheel in menus (lists, credits); not in the mission.
        axis(&mut m, Axis::RightY, -1.0, menu);
        let out = m.update(0.25, VIEW, menu);
        assert!(events(&out).len() >= 2 && events(&out).iter().all(|(e, _)| matches!(e, Event::MouseWheel { y: 1.0, .. })));
        assert!(m.update(0.25, VIEW, PadContext::Playing).is_empty());
        let (sx, sy) = m.camera_scroll();
        assert!(sx == 0.0 && sy < -0.99);
    }

    #[test]
    fn hot_plug_and_disabling_release_what_is_held() {
        let mut m = GamepadMapper::new(true, 1.0);
        assert!(!m.active());
        // Before any pad is added nothing happens (a stray axis is remembered, not acted on).
        axis(&mut m, Axis::LeftX, 1.0, PadContext::Playing);
        assert!(m.update(0.1, VIEW, PadContext::Playing).is_empty());
        assert_eq!(m.camera_scroll(), (0.0, 0.0));
        m.added(3);
        m.added(3);
        m.added(4);
        assert_eq!(m.connected(), [3, 4]);
        assert!(m.active());
        btn(&mut m, Button::South, true, PadContext::Playing);
        btn(&mut m, Button::West, true, PadContext::Playing);
        axis(&mut m, Axis::RightX, 1.0, PadContext::Playing);
        // Unknown id: nothing.
        assert!(m.removed(9).is_empty());
        let out = m.removed(3);
        let ups: Vec<_> = events(&out).into_iter().map(|(e, _)| e).collect();
        assert!(matches!(ups[..], [Event::MouseButtonUp { mouse_btn: MouseButton::Left, .. }, Event::MouseButtonUp { mouse_btn: MouseButton::Right, .. }]));
        assert_eq!(m.camera_scroll(), (0.0, 0.0));
        assert!(m.update(0.1, VIEW, PadContext::Playing).is_empty());
        assert_eq!(m.connected(), [4]);
        m.removed(4);
        assert!(!m.active());
        // Disabled: pad events are swallowed and produce nothing; other events pass through.
        let mut m = pad();
        btn(&mut m, Button::South, true, PadContext::Playing);
        let out = m.configure(false, 1.0);
        assert!(matches!(events(&out)[..], [(Event::MouseButtonUp { .. }, _)]));
        assert!(btn(&mut m, Button::South, true, PadContext::Playing).is_empty());
        assert!(axis(&mut m, Axis::TriggerRight, 1.0, PadContext::Playing).is_empty());
        axis(&mut m, Axis::LeftX, 1.0, PadContext::Playing);
        assert!(m.update(0.1, VIEW, PadContext::Playing).is_empty());
        assert_eq!(m.held_mods(), Mod::NOMOD);
        let quit = Event::Quit { timestamp: 0 };
        assert!(m.handle(&quit, PadContext::Playing).is_none());
        let added = Event::GamepadAdded { timestamp: 0, which: JoystickId::new(1) };
        assert_eq!(m.handle(&added, PadContext::Playing).map(|v| v.len()), Some(0));
        assert_eq!(clamp_speed(99.0), MAX_CURSOR_SPEED);
        assert_eq!(clamp_speed(f32::NAN), 1.0);
    }
}
