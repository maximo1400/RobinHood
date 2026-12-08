//! In-game cheat console (`F11`), decoded from `Game.exe` **[bin]** (see `notes/hud-menus.md` §7).
//!
//! - The console object (`game+0x10`, constructor `FUN_0045ad00`) holds two command tables: the
//!   developer table (`+0x5b8`, 66 commands registered by `FUN_0045b620`, with help strings) and the
//!   retail table (`+0x5d8`, 9 codes registered by `FUN_0045b900`). `+0x5b6` = locked starts at 1, so
//!   `FUN_00460600` hands the retail table to the dispatcher; typing the line whose MD5 is
//!   `8f986776f01f52c1225231ae93ab634f` unlocks the developer table ("Praised be His Name.",
//!   `FUN_0045c1a0`). The pass phrase is unknown, so only the retail table is reachable here.
//! - `F11` (HUD message → `FUN_005138b0`): while locked the console opens only when the HUD Kneel
//!   toggle (`BTTN 0x02`, `hud+0x1f7c`) is in a hover state (`+0x7c` = 5 hover / 8 hover-pressed,
//!   `0x5138da`), i.e. the pointer is over an enabled Kneel button. It clears the window, prints
//!   `"Enter Code:"` and runs a modal key loop (the game is frozen) until the handler closes it.
//! - Keys (`FUN_0045bc80`): printable characters are upper-cased (`toupper`) and inserted at the
//!   cursor; Backspace, Delete, Left / Right; Up / Down walk a 10-line history ring (`+0x8b`, stride
//!   `0x84`); Tab completes (`FUN_0045c3d0`); Enter on an empty line closes; otherwise the line goes
//!   into the history and runs (`FUN_0045c1a0`). Escape is ignored by the original **[eng: closes]**.
//! - Dispatch (`FUN_0045c1a0` / tokenizer `FUN_0045c360`): the line is split on single spaces into
//!   words (`argc`, `argv`); the first entry whose words all match runs with `(argc, argv)`. Unknown
//!   lines print nothing. After a command the console closes when the mission ended
//!   (`game+0x4a52..0x4a54`) or the command set `+0x684` (`WIN`).

use crate::campaign::Campaign;
use crate::scene::Scene;
use crate::script::host::Outcome;
use crate::script::runtime::ScriptRuntime;
use anyhow::Result;
use sdl3::keyboard::Keycode;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FPoint, FRect, RenderTarget};
use std::collections::VecDeque;

/// Prompt printed when the console opens (`0x6b0550`, `0x51391a`).
pub const PROMPT: &str = "Enter Code:";
/// History ring size (`+0x5b4` wraps at 10, `0x45be9f`).
pub const HISTORY: usize = 10;
/// Lines kept on screen **[eng]**.
pub const SCROLLBACK: usize = 12;

/// One retail code (`FUN_0045b900` order, `0x45b2e0..0x45b3e0`) and the developer command it shares
/// its handler with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cheat {
    /// `GOODLUCK` = `AMULETS` (`0x45eaa0`): clovers (campaign value 0) set to 100 or `argv[1]`.
    GoodLuck,
    /// `EINSTEIN` (`0x45e290`): toggles the 3D-obstacle display (`game+0x4b36`). The printed guide
    /// lists `timeless` here; Game.exe 1.1 has no such string (the engine adds [`Cheat::Timeless`]).
    Einstein,
    /// `CASH` = `EZB` (`0x45f0c0`): `FUN_00450b60(1, n)`, n = 1000 or `HUNDRED` / `THOUSAND` /
    /// `TENTHOUSAND` / `HUNDREDTHOUSAND` / a number.
    Cash,
    /// `IMMUNITY` = `HIGHLANDER` (`0x45d840`): every PC gets `+0x496 = 1` (no toggle).
    Immunity,
    /// `MERRYMAN` = `KOLKOZ` (`0x4600b0`): `FUN_004524b0(0xffff)`, a campaign recruit.
    MerryMan,
    /// `PAM` = `PAMELA ANDERSON` (`0x45dce0`): toggles `DAT_006c07de`.
    Pam,
    /// `UNBLIP` = `UBIQUITY` (`0x4600e0`): every blipped human NPC (`type & 0xf == 4`) unblips.
    Unblip,
    /// `WINNER` = `WIN` (`0x45cda0`): wins the mission (not in Sherwood, location 8).
    Winner,
    /// `BINGO` = `FULLHOUSE` (`0x45f050`): every PC's three slots set to 999.
    Bingo,
    /// `TIMELESS` **[eng]**: the printed guide's "stop time" code, missing from Game.exe 1.1.
    /// Toggles [`Scene::timeless`]: the NPC AI, non-hero movers and knocked-out timers stop while
    /// the heroes keep acting.
    Timeless,
    /// `UNLOCK` **[eng]**: clears every lock flag of every door / gate in the level
    /// (`PatchSystem::unlock_all`), so any hero can open them.
    Unlock,
}

/// The retail table in registration order (`0x6abdec`, `0x6ac6f0`, `0x6abde4`, ...).
pub const RETAIL_CODES: [(&str, Cheat); 9] = [
    ("GOODLUCK", Cheat::GoodLuck),
    ("EINSTEIN", Cheat::Einstein),
    ("CASH", Cheat::Cash),
    ("IMMUNITY", Cheat::Immunity),
    ("MERRYMAN", Cheat::MerryMan),
    ("PAM", Cheat::Pam),
    ("UNBLIP", Cheat::Unblip),
    ("WINNER", Cheat::Winner),
    ("BINGO", Cheat::Bingo),
];

/// Engine-only codes **[eng]**, accepted after the retail table (typed or from Options → Cheats).
pub const ENGINE_CODES: [(&str, Cheat); 2] = [("TIMELESS", Cheat::Timeless), ("UNLOCK", Cheat::Unlock)];

/// Every code the console accepts: the retail table, then the engine extras.
pub fn all_codes() -> impl Iterator<Item = (&'static str, Cheat)> {
    RETAIL_CODES.iter().chain(ENGINE_CODES.iter()).copied()
}

/// One row of the Options → Cheats screen **[eng]**: the code it runs and a short description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheatInfo {
    pub code: &'static str,
    pub cheat: Cheat,
    pub help: &'static str,
    /// The code flips an on/off state (shown as a checkbox on the screen).
    pub toggle: bool,
    /// Engine extra, not in Game.exe.
    pub engine: bool,
}

/// The Cheats screen rows, in display order.
pub const CHEAT_INFO: [CheatInfo; 11] = [
    CheatInfo { code: "GOODLUCK", cheat: Cheat::GoodLuck, help: "100 lucky clovers", toggle: false, engine: false },
    CheatInfo { code: "CASH", cheat: Cheat::Cash, help: "+1000 money", toggle: false, engine: false },
    CheatInfo { code: "BINGO", cheat: Cheat::Bingo, help: "999 ammo in every slot", toggle: false, engine: false },
    CheatInfo { code: "IMMUNITY", cheat: Cheat::Immunity, help: "Heroes can't be hurt", toggle: false, engine: false },
    CheatInfo { code: "MERRYMAN", cheat: Cheat::MerryMan, help: "Recruit a merry man", toggle: false, engine: false },
    CheatInfo { code: "PAM", cheat: Cheat::Pam, help: "Stupid soldiers in melee", toggle: true, engine: false },
    CheatInfo { code: "UNBLIP", cheat: Cheat::Unblip, help: "Reveal hidden (blip) people", toggle: false, engine: false },
    CheatInfo { code: "EINSTEIN", cheat: Cheat::Einstein, help: "Show 3D obstacles (debug)", toggle: true, engine: false },
    CheatInfo { code: "TIMELESS", cheat: Cheat::Timeless, help: "Stop time (not for heroes)", toggle: true, engine: true },
    CheatInfo { code: "UNLOCK", cheat: Cheat::Unlock, help: "Unlock every door and gate", toggle: false, engine: true },
    CheatInfo { code: "WINNER", cheat: Cheat::Winner, help: "Win the mission now", toggle: false, engine: false },
];

/// Current on/off state of a toggle cheat (`None` for one-shot codes).
pub fn toggle_state(cheat: Cheat, scene: &Scene, obstacles: bool) -> Option<bool> {
    match cheat {
        Cheat::Pam => Some(scene.ai.stupid_melee),
        Cheat::Einstein => Some(obstacles),
        Cheat::Timeless => Some(scene.timeless),
        _ => None,
    }
}

/// Clovers set by `GOODLUCK` without an argument (`0x45eaa9`).
pub const GOODLUCK_DEFAULT: i32 = 100;
/// Money added by `CASH` without an argument (`0x45f279`).
pub const CASH_DEFAULT: i32 = 1000;
/// Ammunition per slot set by `BINGO` (`0x45f06e`).
pub const BINGO_AMMO: u16 = 999;

/// Words of a line as `FUN_0045c360` splits it: upper-cased, one word per single space (so double
/// spaces give empty words).
pub fn tokenize(line: &str) -> Vec<String> {
    line.to_ascii_uppercase().split(' ').map(str::to_string).collect()
}

/// The code a line runs (`FUN_0045c1a0`: every word of the code must match).
/// Engine extras ([`ENGINE_CODES`]) are matched after it.
pub fn lookup(words: &[String]) -> Option<Cheat> {
    all_codes().find(|(code, _)| words.first().is_some_and(|w| w == code)).map(|(_, c)| c)
}

/// `sscanf(s, "%u")`: optional sign and leading digits, wrapping like the CRT; `None` when no digit.
pub fn scan_u(s: &str) -> Option<i32> {
    let t = s.trim_start();
    let (neg, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let digits: &str = &t[..t.bytes().take_while(u8::is_ascii_digit).count()];
    if digits.is_empty() {
        return None;
    }
    let v = digits.bytes().fold(0u32, |v, d| v.wrapping_mul(10).wrapping_add(u32::from(d - b'0')));
    Some(if neg { v.wrapping_neg() } else { v } as i32)
}

/// Amount of `CASH [arg]` (`0x45f0c0`); help lines are printed when `None` is the argument.
pub fn cash_amount(arg: Option<&str>) -> i32 {
    match arg {
        None => CASH_DEFAULT,
        Some("HUNDRED") => 100,
        Some("THOUSAND") => 1000,
        Some("TENTHOUSAND") => 10_000,
        Some("HUNDREDTHOUSAND") => 100_000,
        // `CENT` (advertised in the help text) is not recognised: sscanf fails, 0 is added.
        Some(a) => scan_u(a).unwrap_or(0),
    }
}

/// Party members `WIN` adds on story missions (`0x45cdf0..0x45d4e6`, `FUN_0045ccc0`), as
/// [`crate::campaign::PC_PROFILES`] indices; "Paysan A/B/C" are the merry men **[inf]**.
pub fn winner_rescues(mission: &str) -> &'static [u32] {
    match mission.to_ascii_uppercase().as_str() {
        "S01_NOT_VL" => &[4, 7, 8, 9],
        "S02_LEI_MP" => &[5],
        "S03_FOB_MP" => &[2],
        "S04_DER_EC" => &[3],
        "S05_YRK_EC" => &[6],
        "H07_NOT_MK" => &[7, 8, 9],
        _ => &[],
    }
}

/// What the game state a cheat may touch.
pub struct CheatCtx<'a> {
    pub scene: &'a mut Scene,
    pub script: Option<&'a mut ScriptRuntime>,
    pub campaign: Option<&'a mut Campaign>,
    /// Mission `.rhm` stem.
    pub mission: Option<&'a str>,
    /// Sherwood (location 8): `WIN` does nothing there (`0x45cdc6`).
    pub in_hq: bool,
    /// The 3D-obstacle display that `EINSTEIN` toggles (engine: the F1 debug overlay).
    pub obstacles: &'a mut bool,
}

/// `PAM` state across missions: Game.exe keeps it in the global `DAT_006c07de` (toggled by
/// `0x45dce0`, saved and restored by the AI serializer `0x4148b0`), so it lasts until toggled again
/// or a save is loaded; it is not part of the campaign [bin]. Missions start from it.
static PAM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The `PAM` global (see [`PAM`]).
pub fn pam() -> bool {
    PAM.load(std::sync::atomic::Ordering::Relaxed)
}

/// Set the `PAM` global (the cheat, or a mission save restoring it).
pub fn set_pam(on: bool) {
    PAM.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Result of a console line.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CheatResult {
    pub cheat: Option<Cheat>,
    pub lines: Vec<String>,
    /// Close the console (`+0x684` set by `WIN`).
    pub close: bool,
    /// The campaign changed (to be saved).
    pub campaign_changed: bool,
}

/// Run one console line on the game (`FUN_0045c1a0` with the retail table).
pub fn execute(line: &str, ctx: &mut CheatCtx<'_>) -> CheatResult {
    let words = tokenize(line);
    let mut r = CheatResult { cheat: lookup(&words), ..Default::default() };
    let Some(cheat) = r.cheat else { return r };
    let arg = words.get(1).map(String::as_str);
    match cheat {
        Cheat::GoodLuck => {
            // The binary keeps the count unsigned: `-5` is 4294967291, so a negative entry
            // saturates high instead of going below zero **[bin: u32; eng: i32::MAX cap]**.
            let n = arg.and_then(scan_u).unwrap_or(GOODLUCK_DEFAULT);
            let n = i32::try_from(n as u32).unwrap_or(i32::MAX);
            r.lines.push("Amulets [amount]".into());
            r.lines.push(format!("{} amulets added to the campaign.", n as u32));
            // `FUN_004520e0(0, n)` sets (not adds) campaign value 0.
            ctx.scene.world.bonuses.clovers = n;
            if let Some(c) = ctx.campaign.as_deref_mut() {
                c.clovers = n;
                r.campaign_changed = true;
            }
        }
        Cheat::Einstein => {
            *ctx.obstacles = !*ctx.obstacles;
            r.lines.push(if *ctx.obstacles { "3D-obstacles displayed." } else { "3D-obstacles hidden." }.into());
        }
        Cheat::Cash => {
            r.lines.push("Money !".into());
            if arg.is_none() {
                for l in ["Try also the following :", "CASH CENT", "CASH THOUSAND", "CASH TENTHOUSAND", "CASH HUNDREDTHOUSAND"] {
                    r.lines.push(l.into());
                }
            }
            add_money(ctx, cash_amount(arg));
        }
        Cheat::Immunity => {
            let heroes: Vec<usize> = ctx.scene.actions.heroes.keys().copied().collect();
            ctx.scene.actions.invulnerable.extend(heroes);
            r.lines.push("Friends invulnerable".into());
        }
        Cheat::MerryMan => {
            r.lines.push("New member !".into());
            if let Some(c) = ctx.campaign.as_deref_mut() {
                c.recruit_member(0x10000);
                r.campaign_changed = true;
            }
        }
        Cheat::Pam => {
            r.lines.push("Pamela Anderson".into());
            ctx.scene.ai.stupid_melee = !ctx.scene.ai.stupid_melee;
            set_pam(ctx.scene.ai.stupid_melee);
            r.lines.push(if ctx.scene.ai.stupid_melee { "Soldiers are stupid !" } else { "Soldiers are smart !" }.into());
        }
        Cheat::Unblip => {
            r.lines.push("Unblip !".into());
            unblip_all(ctx);
        }
        Cheat::Winner => {
            if ctx.in_hq {
                return r;
            }
            r.lines.push("Mission won !".into());
            r.close = true;
            if let Some(rt) = ctx.script.as_deref_mut() {
                // `FUN_00450b60(1, (stat+0x0c − stat+0x04) + stat+0x08)`: the money still on the
                // characters and in the coffers (`RHMissionStat`, `game+0x4a5c`).
                let c = &rt.counters;
                let gain = (c.money_on_characters as i32).saturating_sub(rt.host.purse).saturating_add(c.money_in_coffers as i32);
                rt.host.purse = rt.host.purse.saturating_add(gain);
                for &p in winner_rescues(ctx.mission.unwrap_or("")) {
                    if !rt.host.hq.gang_added.contains(&p) {
                        rt.host.hq.gang_added.push(p);
                    }
                }
                // Coats of arms still in the level: every live (`+0x12`) bonus of subtype `0x12`
                // (`BONUS_Shield`) adds its `+0xae` to campaign value 3 (`0x45d4eb..0x45d538`) [bin].
                // Live = not picked up and not already won by `WinBlazon` (which clears `+0x12`).
                let coats: i32 = ctx
                    .scene
                    .world
                    .bonuses
                    .bonuses
                    .iter()
                    .take(ctx.scene.world.bonuses.base_count())
                    .filter(|b| b.kind == crate::world::bonuses::SHIELD_BONUS_KIND && !b.collected)
                    .filter(|b| {
                        let e = rt.host.world.slot_entity(crate::script::world::EntityKind::Bonus, b.index);
                        !e.is_some_and(|e| rt.host.blazons.get(&e).copied().unwrap_or(false))
                    })
                    .map(|b| i32::from(b.value))
                    .sum();
                if let Some(c) = ctx.campaign.as_deref_mut() {
                    c.blazons = c.blazons.saturating_add(coats);
                }
                // `FUN_004e3220(1)`: victory.
                rt.host.outcome = Some(Outcome::Victory);
            }
        }
        Cheat::Bingo => {
            r.lines.push("Ammunition !".into());
            for hero in ctx.scene.actions.heroes.values_mut() {
                hero.ammo = [BINGO_AMMO; 3];
            }
        }
        Cheat::Timeless => {
            ctx.scene.timeless = !ctx.scene.timeless;
            r.lines.push(if ctx.scene.timeless { "Time stands still !" } else { "Time flows again." }.into());
        }
        Cheat::Unlock => {
            let scene = &mut *ctx.scene;
            let n = scene.world.patches.unlock_all(scene.nav.as_mut());
            r.lines.push(format!("{n} locked doors opened !"));
        }
    }
    r
}

fn add_money(ctx: &mut CheatCtx<'_>, n: i32) {
    match ctx.script.as_deref_mut() {
        Some(rt) => rt.host.purse = rt.host.purse.saturating_add(n),
        None => ctx.scene.actions.purse = ctx.scene.actions.purse.saturating_add(n),
    }
}

fn unblip_all(ctx: &mut CheatCtx<'_>) {
    if let Some(rt) = ctx.script.as_deref_mut() {
        for e in &mut rt.host.world.entities {
            if e.blipped && matches!(e.kind, crate::script::world::EntityKind::Soldier | crate::script::world::EntityKind::Civilian) {
                e.blipped = false;
            }
        }
    }
    for i in 0..ctx.scene.sprites.len() {
        if ctx.scene.is_blipped(i) {
            ctx.scene.set_blipped(i, false);
        }
    }
}

/// A key as the console handler sees it (`FUN_0045bc80` codes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleKey {
    Char(char),
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Tab,
    Enter,
    Escape,
}

impl ConsoleKey {
    pub fn from_keycode(k: Keycode) -> Option<ConsoleKey> {
        Some(match k {
            Keycode::Backspace => ConsoleKey::Backspace,
            Keycode::Delete => ConsoleKey::Delete,
            Keycode::Left => ConsoleKey::Left,
            Keycode::Right => ConsoleKey::Right,
            Keycode::Up => ConsoleKey::Up,
            Keycode::Down => ConsoleKey::Down,
            Keycode::Tab => ConsoleKey::Tab,
            Keycode::Return | Keycode::KpEnter => ConsoleKey::Enter,
            Keycode::Escape => ConsoleKey::Escape,
            Keycode::Space => ConsoleKey::Char(' '),
            k => {
                let c = u32::try_from(k.to_ll()).ok().and_then(char::from_u32)?;
                if c.is_ascii_alphanumeric() || "-+.,_".contains(c) {
                    ConsoleKey::Char(c)
                } else {
                    return None;
                }
            }
        })
    }
}

/// What a key did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsoleInput {
    None,
    /// Run this line.
    Execute(String),
    Closed,
}

/// The console window state.
#[derive(Debug, Clone, Default)]
pub struct Console {
    open: bool,
    /// Input line (`+0x4`, upper case) and cursor (`+0x88`).
    pub input: String,
    pub cursor: usize,
    history: Vec<String>,
    /// History slot (`+0x5b4`).
    hist: usize,
    /// Tab completion prefix (`+0x5f8`) while `+0x67c` is clear.
    completing: Option<String>,
    complete_idx: usize,
    pub lines: VecDeque<String>,
}

impl Console {
    pub fn new() -> Console {
        Console { history: vec![String::new(); HISTORY], ..Default::default() }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// `FUN_005138b0`: clear, prompt, open.
    pub fn open(&mut self) {
        self.open = true;
        self.lines.clear();
        self.input.clear();
        self.cursor = 0;
        self.completing = None;
        self.print(PROMPT);
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn print(&mut self, line: &str) {
        self.lines.push_back(line.to_string());
        while self.lines.len() > SCROLLBACK {
            self.lines.pop_front();
        }
    }

    fn set_input(&mut self, s: String) {
        self.cursor = s.len();
        self.input = s;
    }

    /// `FUN_0045bc80`.
    pub fn key(&mut self, k: ConsoleKey) -> ConsoleInput {
        if !self.open {
            return ConsoleInput::None;
        }
        if k != ConsoleKey::Tab {
            self.completing = None;
        }
        match k {
            ConsoleKey::Char(c) => {
                self.input.insert(self.cursor, c.to_ascii_uppercase());
                self.cursor += 1;
            }
            ConsoleKey::Backspace => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.input.remove(self.cursor);
                }
            }
            ConsoleKey::Delete => {
                if self.cursor < self.input.len() {
                    self.input.remove(self.cursor);
                }
            }
            ConsoleKey::Left => self.cursor = self.cursor.saturating_sub(1),
            ConsoleKey::Right => self.cursor = (self.cursor + 1).min(self.input.len()),
            ConsoleKey::Up => {
                self.hist = if self.hist == 0 { HISTORY - 1 } else { self.hist - 1 };
                self.set_input(self.history[self.hist].clone());
            }
            ConsoleKey::Down => {
                self.hist = if self.hist < HISTORY - 1 { self.hist + 1 } else { 0 };
                self.set_input(self.history[self.hist].clone());
            }
            ConsoleKey::Tab => {
                // `FUN_0045c3d0` **[inf: cycles the codes starting with the typed prefix]**.
                let prefix = self.completing.get_or_insert_with(|| self.input.clone()).clone();
                let matches: Vec<&str> = all_codes().map(|(c, _)| c).filter(|c| c.starts_with(&prefix)).collect();
                if !matches.is_empty() {
                    let m = matches[self.complete_idx % matches.len()].to_string();
                    self.complete_idx += 1;
                    self.set_input(m);
                }
            }
            ConsoleKey::Enter => {
                if self.input.is_empty() {
                    self.open = false;
                    return ConsoleInput::Closed;
                }
                let line = std::mem::take(&mut self.input);
                self.cursor = 0;
                self.history[self.hist] = line.clone();
                self.hist = (self.hist + 1) % HISTORY;
                self.complete_idx = 0;
                return ConsoleInput::Execute(line);
            }
            ConsoleKey::Escape => {
                self.open = false;
                return ConsoleInput::Closed;
            }
        }
        ConsoleInput::None
    }

    /// Apply a command result: print its lines, close when asked.
    pub fn show(&mut self, r: &CheatResult) {
        for l in &r.lines {
            self.print(l);
        }
        if r.close {
            self.open = false;
        }
    }

    /// Draw the window: white text on black (`SetBkColor(0)`, `SetTextColor(0xffffff)`, fixed
    /// "Lucida Sans Console", `FUN_005edae0`), the input line at the bottom with its cursor
    /// (`FUN_005ed740`). Position and size are **[eng]**; SDL's 8×8 debug font at 2× stands in for
    /// the GDI font.
    pub fn draw<T: RenderTarget>(&self, canvas: &mut Canvas<T>) -> Result<()> {
        if !self.open {
            return Ok(());
        }
        let (vw, _) = canvas.output_size()?;
        const SCALE: f32 = 2.0;
        const LINE: f32 = 9.0;
        let rows = SCROLLBACK as f32 + 1.0;
        let w = vw as f32 / SCALE - 16.0;
        let h = rows * LINE + 8.0;
        let (sx, sy) = canvas.scale();
        canvas.set_scale(SCALE, SCALE)?;
        canvas.set_blend_mode(BlendMode::Blend);
        canvas.set_draw_color(Color::RGBA(0, 0, 0, 230));
        canvas.fill_rect(FRect::new(8.0, 8.0, w, h))?;
        canvas.set_draw_color(Color::RGBA(160, 160, 160, 255));
        canvas.draw_rect(FRect::new(8.0, 8.0, w, h))?;
        canvas.set_draw_color(Color::RGB(255, 255, 255));
        let mut y = 12.0;
        let first = SCROLLBACK.saturating_sub(self.lines.len()) as f32;
        y += first * LINE;
        for l in &self.lines {
            canvas.draw_debug_text(l, FPoint::new(12.0, y))?;
            y += LINE;
        }
        let iy = 12.0 + SCROLLBACK as f32 * LINE;
        canvas.draw_debug_text(&self.input, FPoint::new(12.0, iy))?;
        canvas.fill_rect(FRect::new(12.0 + 8.0 * self.cursor as f32, iy + 8.0, 7.0, 1.0))?;
        canvas.set_scale(sx, sy)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
