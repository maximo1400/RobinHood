//! F11 console [bin], notes/hud-menus.md §7. game+0x10 (FUN_0045ad00), locked +0x5b6.
//! FUN_00460600 selects retail +0x5d8 (FUN_0045b900). Developer +0x5b8 (FUN_0045b620)
//! requires an unknown phrase (FUN_0045c1a0), so only retail commands are reachable.
//! FUN_005138b0 requires hovering Kneel (hud+0x1f7c, +0x7c = 5 or 8, 0x5138da).
//! Modal input FUN_0045bc80, history +0x8b stride 0x84, completion FUN_0045c3d0.
//! Escape closes [eng]. FUN_0045c360 splits on single spaces. FUN_0045c1a0 runs the first
//! matching prefix and closes on mission end (game+0x4a52..0x4a54) or WIN (+0x684).

use super::paint::Ui;
use crate::campaign::Campaign;
use crate::scene::Scene;
use crate::script::host::Outcome;
use crate::script::runtime::ScriptRuntime;
use crate::script::world::EntityKind;
use crate::world::bonuses::SHIELD_BONUS_KIND;
use anyhow::Result;
use sdl3::keyboard::Keycode;
use sdl3::render::{FPoint, FRect, RenderTarget};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};

/// Prompt printed when the console opens (`0x6b0550`, `0x51391a`).
const PROMPT: &str = "Enter Code:";
/// History ring size (`+0x5b4` wraps at 10, `0x45be9f`).
const HISTORY: usize = 10;
/// Lines kept on screen **[eng]**.
const SCROLLBACK: usize = 12;

/// The retail codes in registration order (`FUN_0045b900`, `0x45b2e0..0x45b3e0`; `0x6abdec`, `0x6ac6f0`,
/// `0x6abde4`, ...), each with the developer command it shares its handler with, then the engine's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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

/// A code and its row on the Options → Cheats screen **[eng]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheatInfo {
    pub code: &'static str,
    pub cheat: Cheat,
    pub help: &'static str,
}

/// The codes in display order.
pub const CHEAT_INFO: [CheatInfo; 11] = {
    const fn row(code: &'static str, cheat: Cheat, help: &'static str) -> CheatInfo {
        CheatInfo { code, cheat, help }
    }
    [
        row("GOODLUCK", Cheat::GoodLuck, "100 lucky clovers"),
        row("CASH", Cheat::Cash, "+1000 money"),
        row("BINGO", Cheat::Bingo, "999 ammo in every slot"),
        row("IMMUNITY", Cheat::Immunity, "Heroes can't be hurt"),
        row("MERRYMAN", Cheat::MerryMan, "Recruit a merry man"),
        row("PAM", Cheat::Pam, "Stupid soldiers in melee"),
        row("UNBLIP", Cheat::Unblip, "Reveal hidden (blip) people"),
        row("EINSTEIN", Cheat::Einstein, "Show 3D obstacles (debug)"),
        row("TIMELESS", Cheat::Timeless, "Stop time (not for heroes)"),
        row("UNLOCK", Cheat::Unlock, "Unlock every door and gate"),
        row("WINNER", Cheat::Winner, "Win the mission now"),
    ]
};

impl Cheat {
    /// Flips an on/off state.
    pub fn is_toggle(self) -> bool {
        matches!(self, Cheat::Pam | Cheat::Einstein | Cheat::Timeless)
    }

    /// Engine extra, not in Game.exe.
    pub fn is_engine(self) -> bool {
        self >= Cheat::Timeless
    }
}

pub fn toggle_state(cheat: Cheat, scene: &Scene, obstacles: bool) -> Option<bool> {
    match cheat {
        Cheat::Pam => Some(scene.ai.stupid_melee),
        Cheat::Einstein => Some(obstacles),
        Cheat::Timeless => Some(scene.timeless),
        _ => None,
    }
}

/// Words of a line as `FUN_0045c360` splits it: upper-cased, one word per single space (so double
/// spaces give empty words).
fn tokenize(line: &str) -> Vec<String> {
    line.to_ascii_uppercase().split(' ').map(str::to_string).collect()
}

/// The code a line runs (`FUN_0045c1a0`: every word of the code must match).
fn lookup(words: &[String]) -> Option<Cheat> {
    CHEAT_INFO.iter().find(|i| words.first().is_some_and(|w| w == i.code)).map(|i| i.cheat)
}

/// `sscanf(s, "%u")`: optional sign and leading digits, wrapping like the CRT; `None` when no digit.
fn scan_u(s: &str) -> Option<i32> {
    let t = s.trim_start();
    let (neg, t) = t.strip_prefix('-').map_or((false, t.strip_prefix('+').unwrap_or(t)), |t| (true, t));
    let digits = t.bytes().take_while(u8::is_ascii_digit).map(|d| u32::from(d - b'0'));
    let v = digits.fold(None, |v: Option<u32>, d| Some(v.unwrap_or(0).wrapping_mul(10).wrapping_add(d)))? as i32;
    Some(if neg { v.wrapping_neg() } else { v })
}

/// Amount of `CASH [arg]` (`0x45f0c0`; 1000 without one, `0x45f279`).
fn cash_amount(arg: Option<&str>) -> i32 {
    match arg {
        None => 1000,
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
fn winner_rescues(mission: &str) -> &'static [u32] {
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
static PAM: AtomicBool = AtomicBool::new(false);

pub fn pam() -> bool {
    PAM.load(Ordering::Relaxed)
}

pub fn set_pam(on: bool) {
    PAM.store(on, Ordering::Relaxed);
}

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
    let mut say = |line: &str| r.lines.push(line.to_string());
    match cheat {
        Cheat::GoodLuck => {
            // 100 without an argument (`0x45eaa9`). The binary keeps the count unsigned: `-5` is 4294967291, so a negative entry
            // saturates high instead of going below zero **[bin: u32; eng: i32::MAX cap]**.
            let n = arg.and_then(scan_u).unwrap_or(100);
            let n = i32::try_from(n as u32).unwrap_or(i32::MAX);
            say("Amulets [amount]");
            say(&format!("{} amulets added to the campaign.", n as u32));
            // `FUN_004520e0(0, n)` sets (not adds) campaign value 0.
            ctx.scene.world.bonuses.clovers = n;
            if let Some(c) = ctx.campaign.as_deref_mut() {
                c.clovers = n;
                r.campaign_changed = true;
            }
        }
        Cheat::Einstein => {
            *ctx.obstacles = !*ctx.obstacles;
            say(if *ctx.obstacles { "3D-obstacles displayed." } else { "3D-obstacles hidden." });
        }
        Cheat::Cash => {
            say("Money !");
            if arg.is_none() {
                for l in ["Try also the following :", "CASH CENT", "CASH THOUSAND", "CASH TENTHOUSAND", "CASH HUNDREDTHOUSAND"] {
                    say(l);
                }
            }
            add_money(ctx, cash_amount(arg));
        }
        Cheat::Immunity => {
            let heroes: Vec<usize> = ctx.scene.actions.heroes.keys().copied().collect();
            ctx.scene.actions.invulnerable.extend(heroes);
            say("Friends invulnerable");
        }
        Cheat::MerryMan => {
            say("New member !");
            if let Some(c) = ctx.campaign.as_deref_mut() {
                c.recruit_member(0x10000);
                r.campaign_changed = true;
            }
        }
        Cheat::Pam => {
            say("Pamela Anderson");
            ctx.scene.ai.stupid_melee = !ctx.scene.ai.stupid_melee;
            set_pam(ctx.scene.ai.stupid_melee);
            say(if ctx.scene.ai.stupid_melee { "Soldiers are stupid !" } else { "Soldiers are smart !" });
        }
        Cheat::Unblip => {
            say("Unblip !");
            unblip_all(ctx);
        }
        Cheat::Winner => {
            if ctx.in_hq {
                return r;
            }
            say("Mission won !");
            r.close = true;
            if let Some(rt) = ctx.script.as_deref_mut() {
                // `FUN_00450b60(1, (stat+0x0c − stat+0x04) + stat+0x08)`: the money still on the
                // characters and in the coffers (`RHMissionStat`, `game+0x4a5c`).
                let c = &rt.counters;
                let gain = (c.money_on_characters as i32).saturating_sub(rt.host.purse).saturating_add(c.money_in_coffers as i32);
                rt.host.purse = rt.host.purse.saturating_add(gain);
                let gang = &mut rt.host.hq.gang_added;
                let rescued = winner_rescues(ctx.mission.unwrap_or("")).iter().filter(|p| !gang.contains(p)).copied();
                let rescued: Vec<u32> = rescued.collect();
                gang.extend(rescued);
                // Coats of arms still in the level: every live (`+0x12`) bonus of subtype `0x12`
                // (`BONUS_Shield`) adds its `+0xae` to campaign value 3 (`0x45d4eb..0x45d538`) [bin].
                // Live = not picked up and not already won by `WinBlazon` (which clears `+0x12`).
                let bonuses = &ctx.scene.world.bonuses;
                let won = |index| {
                    let entity = rt.host.world.slot_entity(EntityKind::Bonus, index);
                    entity.is_some_and(|e| rt.host.blazons.get(&e) == Some(&true))
                };
                let shields = bonuses.bonuses.iter().take(bonuses.base_count()).filter(|b| b.kind == SHIELD_BONUS_KIND);
                let coats: i32 = shields.filter(|b| !b.collected && !won(b.index)).map(|b| i32::from(b.value)).sum();
                if let Some(c) = ctx.campaign.as_deref_mut() {
                    c.blazons = c.blazons.saturating_add(coats);
                }
                // `FUN_004e3220(1)`: victory.
                rt.host.outcome = Some(Outcome::Victory);
            }
        }
        Cheat::Bingo => {
            say("Ammunition !");
            // `0x45f06e`.
            for hero in ctx.scene.actions.heroes.values_mut() {
                hero.ammo = [999; 3];
            }
        }
        Cheat::Timeless => {
            ctx.scene.timeless = !ctx.scene.timeless;
            say(if ctx.scene.timeless { "Time stands still !" } else { "Time flows again." });
        }
        Cheat::Unlock => {
            let scene = &mut *ctx.scene;
            let n = scene.world.patches.unlock_all(scene.nav.as_mut());
            say(&format!("{n} locked doors opened !"));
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
            if e.blipped && matches!(e.kind, EntityKind::Soldier | EntityKind::Civilian) {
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
                ConsoleKey::Char(Some(c).filter(|&c| c.is_ascii_alphanumeric() || "-+.,_".contains(c))?)
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsoleInput {
    None,
    Execute(String),
    Closed,
}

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
                self.hist = (self.hist + HISTORY - 1) % HISTORY;
                self.set_input(self.history[self.hist].clone());
            }
            ConsoleKey::Down => {
                self.hist = (self.hist + 1) % HISTORY;
                self.set_input(self.history[self.hist].clone());
            }
            ConsoleKey::Tab => {
                // `FUN_0045c3d0` **[inf: cycles the codes starting with the typed prefix]**.
                let prefix = self.completing.get_or_insert_with(|| self.input.clone()).clone();
                let mut matches: Vec<&CheatInfo> = CHEAT_INFO.iter().filter(|i| i.code.starts_with(&prefix)).collect();
                matches.sort_by_key(|i| i.cheat);
                if !matches.is_empty() {
                    self.set_input(matches[self.complete_idx % matches.len()].code.to_string());
                    self.complete_idx += 1;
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
    pub fn draw<T: RenderTarget>(&self, ui: &mut Ui<T>) -> Result<()> {
        if !self.open {
            return Ok(());
        }
        const SCALE: f32 = 2.0;
        const LINE: f32 = 9.0;
        let window = FRect::new(8.0, 8.0, ui.view().0 as f32 / SCALE - 16.0, (SCROLLBACK + 1) as f32 * LINE + 8.0);
        let (sx, sy) = ui.canvas.scale();
        ui.canvas.set_scale(SCALE, SCALE)?;
        ui.panel(window, (0, 0, 0, 230), (160, 160, 160, 255))?;
        ui.canvas.set_draw_color((255, 255, 255));
        // The lines end above the input line.
        let rows = std::iter::once(&self.input).chain(self.lines.iter().rev());
        for (row, line) in (0..=SCROLLBACK).rev().zip(rows) {
            ui.canvas.draw_debug_text(line, FPoint::new(12.0, 12.0 + row as f32 * LINE))?;
        }
        let y = 20.0 + SCROLLBACK as f32 * LINE;
        ui.fill(FRect::new(12.0 + 8.0 * self.cursor as f32, y, 7.0, 1.0), (255, 255, 255, 255))?;
        Ok(ui.canvas.set_scale(sx, sy)?)
    }
}

#[cfg(test)]
mod tests;
