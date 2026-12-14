//! Plan three orders per hero and launch them together. See QuickActions in notes/actions.md.
//! Slots — FUN_004d2300 0x493da0
//! Planning and launch — [bin] FUN_00513ff0 0x6c12b6 FUN_00514470 0x490cd0 FUN_004904c0 0x4dc4cd..0x4dc6c0
//!   0xf443b FUN_00519c70 0x49facc
//! Order handlers — 0x4d7880 0x4df070..0x4e1630 0x48be40 0x4d21b0 0x4ccad0 0x677f6c FUN_00549250 0x513150
//! Marker preview — FUN_005c2ec0 0x5c7fb0 0x5c8780 0x5c77f0 FUN_005c3fc0
//! Simple actions — FUN_0046b9e0 FUN_0046bab0 0x490d50 0x4cd600 0x490da0 0x4904c0

use super::Order;
use crate::save::codec::{BinReader, BinWriter};
use crate::scene::Scene;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// QuickAction slots per hero (`+0x514[3]`, the portrait's three `TEXT [286]` buttons).
pub const QUICK_SLOTS: usize = 3;
/// [eng]
const MAX_SLOT_COMMANDS: usize = 32;
/// 0x519d58 [bin]
pub const DOUBLE_TAP_MS: u64 = 250;

#[derive(Debug, Clone, PartialEq)]
pub enum QuickCommand {
    Move { hero: usize, target: (f32, f32), run: bool },
    Action { hero: usize, order: Order, target: usize },
    Context { hero: usize, target: usize, modifier: bool },
    Collect { hero: usize, scroll: usize },
    ActionAt { hero: usize, order: Order, at: (f32, f32) },
    ShootTarget { hero: usize, order: Order, target: usize },
    Bonus { hero: usize, bonus: usize },
    Drop { hero: usize },
    Crouch { hero: usize, crouch: bool },
    MoveInto { hero: usize, area: usize, target: (f32, f32), run: bool },
    Door { hero: usize, link: usize, run: bool },
    Interact { hero: usize, target: usize },
    Mount { hero: usize, base: usize },
}

impl QuickCommand {
    pub fn hero(&self) -> usize {
        match *self {
            Self::Move { hero, .. }
            | Self::Action { hero, .. }
            | Self::Context { hero, .. }
            | Self::Collect { hero, .. }
            | Self::ActionAt { hero, .. }
            | Self::ShootTarget { hero, .. }
            | Self::Bonus { hero, .. }
            | Self::Drop { hero }
            | Self::Crouch { hero, .. }
            | Self::MoveInto { hero, .. }
            | Self::Door { hero, .. }
            | Self::Interact { hero, .. }
            | Self::Mount { hero, .. } => hero,
        }
    }

    pub fn icon(&self, is_hero: impl Fn(usize) -> bool) -> u16 {
        use icon::*;
        match *self {
            // [inf]
            Self::Move { run, .. } | Self::MoveInto { run, .. } | Self::Door { run, .. } => {
                if run {
                    RUN
                } else {
                    WALK
                }
            }
            Self::Crouch { crouch: true, .. } => CROUCH,
            Self::Crouch { crouch: false, .. } => GET_UP,
            Self::Context { target, .. } => {
                if is_hero(target) {
                    CLICK_PC
                } else {
                    CLICK_NPC
                }
            }
            Self::Action { order, .. } | Self::ActionAt { order, .. } | Self::ShootTarget { order, .. } => order_icon(order),
            Self::Bonus { .. } => BONUS,
            Self::Collect { .. } => SCROLL,
            Self::Drop { .. } => CARRY,
            Self::Interact { .. } => INTERACT,
            Self::Mount { .. } => LEG_UP,
        }
    }
}

impl QuickCommand {
    /// [bin: `FUN_005c2ec0` actor / point arguments of the handlers]
    pub fn anchor(&self, scene: &Scene) -> Option<MarkerAnchor> {
        let sprite = |i: usize| (i < scene.sprites.len()).then_some(MarkerAnchor::Sprite(i));
        match *self {
            Self::Move { target, .. } | Self::MoveInto { target, .. } => Some(MarkerAnchor::Point(target.0, target.1)),
            Self::Action { target, .. } | Self::Context { target, .. } => sprite(target),
            Self::ActionAt { hero, order, at } => {
                if order.targets_ground() {
                    Some(MarkerAnchor::Point(at.0, at.1))
                } else {
                    sprite(hero)
                }
            }
            Self::ShootTarget { target, .. } | Self::Interact { target, .. } => {
                scene.world.targets.targets.get(target).and_then(|t| t.sprite).and_then(sprite)
            }
            Self::Bonus { bonus, .. } => {
                scene.world.bonuses.bonuses.get(bonus).map(|b| MarkerAnchor::Point(b.x as f32, b.y as f32))
            }
            Self::Collect { scroll, .. } => {
                scene.world.scrolls.scrolls.get(scroll).map(|s| MarkerAnchor::Point(s.x as f32, s.y as f32))
            }
            Self::Mount { base, .. } => sprite(base),
            Self::Door { link, .. } => {
                let door = scene.nav.as_ref()?.links.get(link)?;
                Some(MarkerAnchor::Point(door.a.pos.0, door.a.pos.1))
            }
            Self::Drop { hero } | Self::Crouch { hero, .. } => sprite(hero),
        }
    }
}

/// FUN_005c2570 FUN_005c3fc0 [bin + data]
pub const PICC_QUICK_ICONS: u32 = 0x10;

/// [bin] FUN_005c2ec0 [inf]
pub mod icon {
    /// 0x4d7880 [bin]
    pub const WALK: u16 = 0;
    /// 0x4d7880 [bin]
    pub const RUN: u16 = 1;
    /// 0x4d21b0 [bin]
    pub const GET_UP: u16 = 4;
    /// 0x4d21b0 [bin]
    pub const CROUCH: u16 = 5;
    /// [inf]
    pub const SCROLL: u16 = 6;
    /// FUN_004bb0a0 [inf]
    pub const INTERACT: u16 = 7;
    /// FUN_004e0030 [bin]
    pub const ALE: u16 = 8;
    /// FUN_004dfb50 [bin]
    pub const CATAPULT: u16 = 10;
    /// FUN_004e0550 [bin] [inf]
    pub const PUNCH: u16 = 0xc;
    /// [inf]
    pub const SWORD: u16 = 0xd;
    /// FUN_004df070 [bin] [inf]
    pub const SHOOT: u16 = 0xe;
    /// FUN_004e0fb0 [bin]
    pub const SHIELD: u16 = 0x15;
    /// FUN_004e0bf0 [bin]
    pub const SPY: u16 = 0x18;
    /// FUN_004df330 [bin]
    pub const STRANGLE: u16 = 0x19;
    /// FUN_004dfe70 [bin]
    pub const NET: u16 = 0x1a;
    /// FUN_004dfcf0 [bin]
    pub const WASPS: u16 = 0x1d;
    /// FUN_004df950 [bin]
    pub const PURSE: u16 = 0x1e;
    /// [inf]
    pub const BONUS: u16 = 0x1f;
    /// 0x48c209 [bin]
    pub const FINISH: u16 = 0x0b;
    /// 0x48be40 [bin]
    pub const TIE: u16 = 0x20;
    /// FUN_004e14a0 [bin]
    pub const EAT: u16 = 0x21;
    /// FUN_004e09d0 [bin]
    pub const BEGGAR: u16 = 0x22;
    /// FUN_00483500 [bin] [inf]
    pub const CARRY: u16 = 0x27;
    /// FUN_004df7b0 [bin]
    pub const APPLE: u16 = 0x25;
    /// [inf]
    pub const PICKPOCKET: u16 = 0x26;
    /// 0x48c065 [bin]
    pub const SEARCH: u16 = 0x33;
    /// FUN_004e1630 [bin]
    pub const WHISTLE: u16 = 0x2c;
    /// FUN_004df550 [bin]
    pub const HEAL: u16 = 0x2d;
    /// 0x4ccad0 [bin]
    pub const CLICK_NPC: u16 = 0x31;
    /// FUN_00483500 [bin]
    pub const REVIVE: u16 = 0x28;
    /// FUN_004e0d80 [bin] [inf]
    pub const LEG_UP: u16 = 0x34;
    /// 0x4ccad0 [bin]
    pub const CLICK_PC: u16 = 0x35;
}

fn order_icon(order: Order) -> u16 {
    use icon::*;
    match order {
        Order::Punch => PUNCH,
        Order::Shoot => SHOOT,
        Order::Tie => TIE,
        Order::Finish => FINISH,
        Order::Carry => CARRY,
        Order::Sword => SWORD,
        Order::Search => SEARCH,
        Order::Pickpocket => PICKPOCKET,
        Order::Revive => REVIVE,
        Order::Heal => HEAL,
        Order::ThrowApple => APPLE,
        Order::Catapult => CATAPULT,
        Order::ThrowPurse => PURSE,
        Order::EatMeat => EAT,
        Order::Whistle => WHISTLE,
        Order::ThrowNet => NET,
        Order::ThrowWasps => WASPS,
        Order::SetAle => ALE,
        Order::Strangle => STRANGLE,
        Order::Shield => SHIELD,
        Order::LegUp => LEG_UP,
        Order::Disguise => BEGGAR,
        Order::Spy => SPY,
    }
}

/// FUN_005c3fc0 [bin]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkerAnchor {
    Point(f32, f32),
    /// Character sprite: the icon is centred horizontally, its bottom 50 px above his feet
    /// (`FUN_005fc3c0(w / 2, h + 50)`).
    Sprite(usize),
}

/// 0x5c5960 [bin]
pub const MARKER_ABOVE_FEET: f32 = 50.0;
/// FUN_005fc3c0 [bin]
pub const MARKER_SHADOW_DX: f32 = 3.0;
/// [bin] [inf]
pub const MARKER_BLINK_PERIOD: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuickMarker {
    pub hero: usize,
    pub slot: usize,
    /// [eng]
    pub sequence: Option<usize>,
    pub icon: u16,
    pub anchor: MarkerAnchor,
    pub shadow: bool,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct QuickActions {
    slots: BTreeMap<usize, [Vec<QuickCommand>; QUICK_SLOTS]>,
    /// Slot being planned (`HUD +0x355c` while `+0x59` is set).
    planning: Option<usize>,
    fresh: BTreeSet<usize>,
    playback: BTreeMap<usize, VecDeque<QuickCommand>>,
    issued: BTreeSet<usize>,
    /// Time (ms) of a "Start QuickActions" tap waiting for a possible second tap.
    pending_tap: Option<u64>,
    /// An order was planned since the last [`QuickActions::settle`] (UI state, not saved, ignored
    /// by `==`): a save taken in plan mode reloads still planning.
    clicked: Transient,
}

/// A flag that is not part of the saved state and never makes two `QuickActions` differ.
#[derive(Debug, Default, Clone, Copy)]
struct Transient(bool);

impl PartialEq for Transient {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl QuickActions {
    pub fn planning(&self) -> Option<usize> {
        self.planning
    }

    /// FUN_004d2300
    pub fn has(&self, h: usize, slot: usize) -> bool {
        self.slots.get(&h).is_some_and(|s| s.get(slot).is_some_and(|c| !c.is_empty()))
    }

    pub fn filled(&self, h: usize) -> [bool; QUICK_SLOTS] {
        std::array::from_fn(|i| self.has(h, i))
    }

    /// 0x5c7fb0 [bin] [eng]
    pub fn icons(&self, h: usize, is_hero: impl Fn(usize) -> bool) -> [Option<u16>; QUICK_SLOTS] {
        std::array::from_fn(|s| {
            self.slots.get(&h).and_then(|sl| sl[s].last()).map(|c| c.icon(&is_hero))
        })
    }

    /// Called once per frame, after the input of the frame was handled, so a click that plans an order for
    /// several selected heroes (moves, crouch / get up) fills all their slots first.
    /// [bin]
    pub fn settle(&mut self) {
        if std::mem::take(&mut self.clicked.0) {
            self.end_plan();
        }
    }

    /// FUN_005c3fc0 [bin]
    pub fn markers(&self, scene: &Scene, selected: &[usize], hover: Option<(Option<usize>, usize)>, tick: u64) -> Vec<QuickMarker> {
        let blink_on = tick % MARKER_BLINK_PERIOD >= MARKER_BLINK_PERIOD / 2;
        let is_hero = |i: usize| scene.actions.heroes.contains_key(&i);
        let mut out = Vec::new();
        for &hero in selected {
            for (i, c) in self.playback.get(&hero).into_iter().flatten().enumerate() {
                if let Some(anchor) = c.anchor(scene) {
                    out.push(QuickMarker { hero, slot: 0, sequence: Some(i + 1), icon: c.icon(is_hero), anchor, shadow: false });
                }
            }
        }
        for (&h, slots) in &self.slots {
            for (s, list) in slots.iter().enumerate() {
                let hovered = hover.is_some_and(|(hh, hs)| hs == s && hh.is_none_or(|hh| hh == h));
                if !(selected.contains(&h) || (hovered && blink_on)) {
                    continue;
                }
                for c in list {
                    if let Some(anchor) = c.anchor(scene) {
                        let shadow = matches!(c, QuickCommand::MoveInto { run: true, .. });
                        out.push(QuickMarker { hero: h, slot: s, sequence: None, icon: c.icon(is_hero), anchor, shadow });
                    }
                }
            }
        }
        out
    }

    /// 0x5140e3..0x51412e [bin]
    pub fn any_first(&self) -> bool {
        self.slots.keys().any(|&h| self.has(h, 0))
    }

    pub fn is_playing(&self) -> bool {
        self.playback.values().any(|q| !q.is_empty()) || !self.issued.is_empty()
    }

    /// FUN_00513ff0
    pub fn plan_key(&mut self, selected: &[usize]) -> usize {
        let slot = match self.planning {
            Some(s) => (s + 1) % QUICK_SLOTS,
            None => (0..QUICK_SLOTS)
                .find(|&s| !selected.iter().any(|&h| self.has(h, s)))
                .unwrap_or(0),
        };
        self.plan_slot(slot);
        slot
    }

    pub fn plan_slot(&mut self, slot: usize) {
        self.planning = Some(slot.min(QUICK_SLOTS - 1));
        self.fresh.clear();
    }

    pub fn end_plan(&mut self) {
        self.planning = None;
        self.fresh.clear();
    }

    /// While planning, store `command` in its hero's planned slot instead of carrying it out.
    pub fn plan(&mut self, command: QuickCommand) -> bool {
        let Some(slot) = self.planning else { return false };
        let h = command.hero();
        self.clicked.0 = true;
        let list = &mut self.slots.entry(h).or_default()[slot];
        if self.fresh.insert(h) {
            list.clear();
        }
        if list.len() < MAX_SLOT_COMMANDS {
            list.push(command);
        }
        true
    }

    /// On successful validation the sequence replaces the hero's running QuickAction queue and the slot is emptied.
    /// FUN_004904c0
    pub fn launch(&mut self, h: usize, slot: usize, mut valid: impl FnMut(&QuickCommand) -> bool) -> bool {
        self.end_plan();
        if !self.has(h, slot) {
            return false;
        }
        let list = &mut self.slots.get_mut(&h).unwrap()[slot];
        if !list.iter().all(&mut valid) {
            return false;
        }
        let seq: VecDeque<QuickCommand> = std::mem::take(list).into();
        self.issued.remove(&h);
        self.playback.insert(h, seq);
        true
    }

    /// Launch slot `slot` of every hero that has one (msg 1 without a hero: horn, double tap).
    /// Returns how many heroes started.
    pub fn launch_all(&mut self, slot: usize, mut valid: impl FnMut(&QuickCommand) -> bool) -> usize {
        let heroes: Vec<usize> = self.slots.keys().copied().filter(|&h| self.has(h, slot)).collect();
        self.end_plan();
        heroes.into_iter().filter(|&h| self.launch(h, slot, &mut valid)).count()
    }

    pub fn clear_slot(&mut self, h: Option<usize>, slot: usize) {
        self.end_plan();
        for (_, s) in self.slots.iter_mut().filter(|(k, _)| h.is_none_or(|h| **k == h)) {
            if let Some(list) = s.get_mut(slot) {
                list.clear();
            }
        }
    }

    pub fn clear_all(&mut self, h: Option<usize>) {
        self.end_plan();
        match h {
            Some(h) => {
                self.slots.remove(&h);
            }
            None => self.slots.clear(),
        }
    }

    /// 0x49facc..0x49fb2a
    pub fn forget_hero(&mut self, h: usize) {
        self.slots.remove(&h);
        self.playback.remove(&h);
        self.issued.remove(&h);
    }

    pub fn start_tap(&mut self, now_ms: u64) -> bool {
        match self.pending_tap.take() {
            Some(t) if now_ms <= t + DOUBLE_TAP_MS => true,
            _ => {
                self.pending_tap = Some(now_ms);
                false
            }
        }
    }

    pub fn take_single_tap(&mut self, now_ms: u64) -> bool {
        if self.pending_tap.is_some_and(|t| now_ms > t + DOUBLE_TAP_MS) {
            self.pending_tap = None;
            return true;
        }
        false
    }

    pub fn next(&mut self, scene: &Scene) -> Vec<QuickCommand> {
        self.next_when(|hero| {
            scene.actions.heroes.get(&hero).is_some_and(|h| h.busy())
                || scene.sprites.get(hero).and_then(|s| s.motion.as_deref()).is_some_and(|m| m.is_moving())
                || scene.hero_transitioning(hero)
        })
    }

    /// A double right-click upgrades the last queued walk/door to run instead of duplicating it.
    /// [eng]
    pub fn append(&mut self, command: QuickCommand) {
        let h = command.hero();
        self.issued.insert(h);
        let q = self.playback.entry(h).or_default();
        if let Some(prev) = q.back_mut() {
            match (prev, &command) {
                (
                    QuickCommand::Move { target: pt, run: pr @ false, .. },
                    QuickCommand::Move { target: ct, run: true, .. },
                ) if (pt.0 - ct.0).hypot(pt.1 - ct.1) <= 12.0 => {
                    *pr = true;
                    return;
                }
                (
                    QuickCommand::MoveInto { area: pa, target: pt, run: pr @ false, .. },
                    QuickCommand::MoveInto { area: ca, target: ct, run: true, .. },
                ) if *pa == *ca && (pt.0 - ct.0).hypot(pt.1 - ct.1) <= 12.0 => {
                    *pr = true;
                    return;
                }
                (
                    QuickCommand::Door { link: pl, run: pr @ false, .. },
                    QuickCommand::Door { link: cl, run: true, .. },
                ) if *pl == *cl => {
                    *pr = true;
                    return;
                }
                _ => {}
            }
        }
        q.push_back(command);
    }

    fn next_when(&mut self, mut is_busy: impl FnMut(usize) -> bool) -> Vec<QuickCommand> {
        let mut out = Vec::new();
        self.issued.retain(|&h| is_busy(h));
        for (&h, q) in &mut self.playback {
            if self.issued.contains(&h) {
                continue;
            }
            if let Some(c) = q.pop_front() {
                self.issued.insert(h);
                out.push(c);
            }
        }
        self.playback.retain(|_, q| !q.is_empty());
        out
    }

    /// FUN_004904c0 0x58a3d0 [inf]
    pub fn abort(&mut self, h: usize) {
        self.playback.remove(&h);
        self.issued.remove(&h);
    }

    /// 0x493da0
    pub(crate) fn serialize_state(&self, w: &mut BinWriter) {
        let slots: Vec<(&usize, &[Vec<QuickCommand>; QUICK_SLOTS])> = self.slots.iter().collect();
        w.vec(&slots, |w, (h, s)| {
            w.usize(**h);
            for list in s.iter() {
                w.vec(list, write_command);
            }
        });
        w.opt(self.planning.as_ref(), |w, &s| w.usize(s));
        let fresh: Vec<usize> = self.fresh.iter().copied().collect();
        w.vec(&fresh, |w, &h| w.usize(h));
        let playback: Vec<(&usize, &VecDeque<QuickCommand>)> = self.playback.iter().collect();
        w.vec(&playback, |w, (h, q)| {
            w.usize(**h);
            let q: Vec<&QuickCommand> = q.iter().collect();
            w.vec(&q, |w, c| write_command(w, c));
        });
        let issued: Vec<usize> = self.issued.iter().copied().collect();
        w.vec(&issued, |w, &h| w.usize(h));
    }

    pub(crate) fn deserialize_state(r: &mut BinReader<'_>) -> anyhow::Result<Self> {
        let mut q = Self::default();
        for (h, s) in r.vec(|r| {
            let h = r.usize()?;
            let mut s: [Vec<QuickCommand>; QUICK_SLOTS] = Default::default();
            for list in s.iter_mut() {
                *list = r.vec(read_command)?;
            }
            Ok((h, s))
        })? {
            q.slots.insert(h, s);
        }
        q.planning = r.opt(|r| r.usize())?;
        if q.planning.is_some_and(|s| s >= QUICK_SLOTS) {
            anyhow::bail!("bad QuickAction plan slot");
        }
        q.fresh = r.vec(|r| r.usize())?.into_iter().collect();
        for (h, list) in r.vec(|r| Ok((r.usize()?, r.vec(read_command)?)))? {
            q.playback.insert(h, list.into());
        }
        q.issued = r.vec(|r| r.usize())?.into_iter().collect();
        Ok(q)
    }
}

fn write_command(w: &mut BinWriter, c: &QuickCommand) {
    match *c {
        QuickCommand::Move { hero, target, run } => {
            w.u8(0);
            w.usize(hero);
            w.f32_pair(target);
            w.bool(run);
        }
        QuickCommand::Action { hero, order, target } => {
            w.u8(1);
            w.usize(hero);
            w.u8(order.tag());
            w.usize(target);
        }
        QuickCommand::Context { hero, target, modifier } => {
            w.u8(2);
            w.usize(hero);
            w.usize(target);
            w.bool(modifier);
        }
        QuickCommand::Collect { hero, scroll } => {
            w.u8(3);
            w.usize(hero);
            w.usize(scroll);
        }
        QuickCommand::ActionAt { hero, order, at } => {
            w.u8(4);
            w.usize(hero);
            w.u8(order.tag());
            w.f32_pair(at);
        }
        QuickCommand::ShootTarget { hero, order, target } => {
            w.u8(5);
            w.usize(hero);
            w.u8(order.tag());
            w.usize(target);
        }
        QuickCommand::Bonus { hero, bonus } => {
            w.u8(6);
            w.usize(hero);
            w.usize(bonus);
        }
        QuickCommand::Drop { hero } => {
            w.u8(7);
            w.usize(hero);
        }
        QuickCommand::Crouch { hero, crouch } => {
            w.u8(8);
            w.usize(hero);
            w.bool(crouch);
        }
        QuickCommand::MoveInto { hero, area, target, run } => {
            w.u8(9);
            w.usize(hero);
            w.usize(area);
            w.f32_pair(target);
            w.bool(run);
        }
        QuickCommand::Door { hero, link, run } => {
            w.u8(10);
            w.usize(hero);
            w.usize(link);
            w.bool(run);
        }
        QuickCommand::Interact { hero, target } => {
            w.u8(11);
            w.usize(hero);
            w.usize(target);
        }
        QuickCommand::Mount { hero, base } => {
            w.u8(12);
            w.usize(hero);
            w.usize(base);
        }
    }
}

fn read_command(r: &mut BinReader<'_>) -> anyhow::Result<QuickCommand> {
    Ok(match r.u8()? {
        0 => QuickCommand::Move { hero: r.usize()?, target: r.f32_pair()?, run: r.bool()? },
        1 => QuickCommand::Action { hero: r.usize()?, order: Order::from_tag(r.u8()?)?, target: r.usize()? },
        2 => QuickCommand::Context { hero: r.usize()?, target: r.usize()?, modifier: r.bool()? },
        3 => QuickCommand::Collect { hero: r.usize()?, scroll: r.usize()? },
        4 => QuickCommand::ActionAt { hero: r.usize()?, order: Order::from_tag(r.u8()?)?, at: r.f32_pair()? },
        5 => QuickCommand::ShootTarget { hero: r.usize()?, order: Order::from_tag(r.u8()?)?, target: r.usize()? },
        6 => QuickCommand::Bonus { hero: r.usize()?, bonus: r.usize()? },
        7 => QuickCommand::Drop { hero: r.usize()? },
        8 => QuickCommand::Crouch { hero: r.usize()?, crouch: r.bool()? },
        9 => QuickCommand::MoveInto { hero: r.usize()?, area: r.usize()?, target: r.f32_pair()?, run: r.bool()? },
        10 => QuickCommand::Door { hero: r.usize()?, link: r.usize()?, run: r.bool()? },
        11 => QuickCommand::Interact { hero: r.usize()?, target: r.usize()? },
        12 => QuickCommand::Mount { hero: r.usize()?, base: r.usize()? },
        t => anyhow::bail!("bad QuickCommand tag {t}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(hero: usize, x: f32) -> QuickCommand {
        QuickCommand::Move { hero, target: (x, 0.0), run: false }
    }

    #[test]
    fn append_waits_for_a_direct_order_and_preserves_fifo() {
        let mut q = QuickActions::default();
        q.append(mv(1, 50.));
        q.append(mv(1, 80.));
        assert!(q.next_when(|_| true).is_empty());
        assert_eq!(q.next_when(|_| false), [mv(1, 50.)]);
        assert!(q.next_when(|_| true).is_empty());
        assert_eq!(q.next_when(|_| false), [mv(1, 80.)]);
        q.abort(1);
        assert!(!q.is_playing());
    }

    #[test]
    fn append_upgrades_double_click_walk_to_run_in_place() {
        let mut q = QuickActions::default();
        q.append(QuickCommand::Move { hero: 1, target: (50.0, 10.0), run: false });
        q.append(QuickCommand::Move { hero: 1, target: (51.0, 10.0), run: true });
        q.append(QuickCommand::Move { hero: 1, target: (90.0, 10.0), run: false });
        assert_eq!(q.next_when(|_| false), [QuickCommand::Move { hero: 1, target: (50.0, 10.0), run: true }]);
        assert_eq!(q.next_when(|_| false), [QuickCommand::Move { hero: 1, target: (90.0, 10.0), run: false }]);
        assert!(q.next_when(|_| false).is_empty());
    }

    #[test]
    fn orders_given_while_planning_fill_the_planned_slot() {
        let mut q = QuickActions::default();
        assert!(!q.plan(mv(1, 1.0)), "not planning: the order is carried out");
        assert_eq!(q.plan_key(&[1, 2]), 0);
        assert!(q.plan(mv(1, 1.0)));
        assert!(q.plan(mv(1, 2.0)));
        assert!(q.plan(mv(2, 3.0)));
        assert_eq!(q.filled(1), [true, false, false]);
        assert_eq!(q.plan_key(&[1, 2]), 1);
        assert!(q.plan(mv(1, 4.0)));
        assert_eq!(q.filled(1), [true, true, false]);
        q.end_plan();
        // FUN_00514470
        assert_eq!(q.plan_key(&[1]), 2);
        q.end_plan();
        assert_eq!(q.plan_key(&[2]), 1);
        q.end_plan();
        assert!(q.any_first());
    }

    #[test]
    fn replanning_a_slot_replaces_its_orders() {
        let mut q = QuickActions::default();
        q.plan_slot(0);
        q.plan(mv(1, 1.0));
        q.plan(mv(1, 2.0));
        q.plan_slot(0);
        q.plan(mv(1, 9.0));
        q.end_plan();
        assert!(q.launch(1, 0, |_| true));
        assert_eq!(q.next_when(|_| false), vec![mv(1, 9.0)]);
    }

    #[test]
    fn launching_empties_the_slot_and_heroes_run_in_parallel() {
        let mut q = QuickActions::default();
        q.plan_slot(0);
        q.plan(mv(1, 1.0));
        q.plan(mv(1, 2.0));
        q.plan(mv(2, 3.0));
        assert_eq!(q.launch_all(0, |_| true), 2);
        assert_eq!(q.planning(), None, "launching ends plan mode");
        assert!(!q.any_first(), "QuickActions are one-shot");
        assert!(q.is_playing());
        let first = q.next_when(|_| false);
        assert_eq!(first, vec![mv(1, 1.0), mv(2, 3.0)]);
        assert!(q.next_when(|h| h == 1).is_empty(), "hero 1 still busy");
        assert_eq!(q.next_when(|_| false), vec![mv(1, 2.0)]);
        assert!(q.next_when(|_| false).is_empty());
        assert!(!q.is_playing());
    }

    #[test]
    fn an_invalid_order_keeps_the_slot() {
        let mut q = QuickActions::default();
        q.plan_slot(1);
        q.plan(mv(1, 1.0));
        q.plan(QuickCommand::Action { hero: 1, order: Order::Punch, target: 4 });
        assert!(!q.launch(1, 1, |c| matches!(c, QuickCommand::Move { .. })));
        assert!(q.has(1, 1));
        assert!(!q.is_playing());
    }

    #[test]
    fn clearing_slots() {
        let mut q = QuickActions::default();
        for s in 0..QUICK_SLOTS {
            q.plan_slot(s);
            q.plan(mv(1, 1.0));
            q.plan(mv(2, 1.0));
        }
        q.clear_slot(None, 0);
        assert_eq!(q.filled(1), [false, true, true]);
        assert_eq!(q.filled(2), [false, true, true]);
        q.clear_slot(Some(1), 1);
        assert_eq!(q.filled(1), [false, false, true]);
        q.clear_all(Some(2));
        assert_eq!(q.filled(2), [false; 3]);
        q.forget_hero(1);
        assert_eq!(q.filled(1), [false; 3]);
    }

    #[test]
    fn slots_plan_mode_and_playback_round_trip() {
        let mut q = QuickActions::default();
        q.plan_slot(0);
        q.plan(mv(1, 1.0));
        q.plan(QuickCommand::Action { hero: 2, order: Order::Punch, target: 7 });
        q.plan_slot(2);
        q.plan(QuickCommand::Context { hero: 1, target: 9, modifier: true });
        q.plan(QuickCommand::Collect { hero: 3, scroll: 4 });
        for c in [
            QuickCommand::ActionAt { hero: 3, order: Order::ThrowNet, at: (10.5, 20.0) },
            QuickCommand::ShootTarget { hero: 3, order: Order::ThrowApple, target: 2 },
            QuickCommand::Bonus { hero: 3, bonus: 1 },
            QuickCommand::Drop { hero: 3 },
            QuickCommand::Crouch { hero: 3, crouch: true },
            QuickCommand::MoveInto { hero: 3, area: 5, target: (1.0, 2.0), run: false },
            QuickCommand::Door { hero: 3, link: 6, run: true },
            QuickCommand::Interact { hero: 3, target: 8 },
            QuickCommand::Mount { hero: 3, base: 1 },
        ] {
            q.plan(c);
        }
        q.end_plan();
        q.plan_slot(1);
        q.plan(QuickCommand::Move { hero: 2, target: (5.5, -2.25), run: true });
        q.plan(mv(2, 6.0));
        assert!(q.launch(2, 1, |_| true));
        assert_eq!(q.next_when(|_| false).len(), 1, "hero 2 carries out his first order");
        q.plan_slot(1);
        q.plan(mv(3, 2.0));
        q.start_tap(1000);
        let mut w = BinWriter::new();
        q.serialize_state(&mut w);
        let bytes = w.into_bytes();
        let back = QuickActions::deserialize_state(&mut BinReader::new(&bytes)).unwrap();
        assert_eq!(back.pending_tap, None, "the tap window is not saved");
        q.pending_tap = None;
        assert_eq!(back, q);
        assert_eq!(back.planning(), Some(1));
        assert_eq!(back.filled(1), [true, false, true]);
        assert!(back.is_playing());
    }

    #[test]
    fn a_planned_click_ends_plan_mode_after_every_hero_got_it() {
        let mut q = QuickActions::default();
        q.settle();
        assert_eq!(q.plan_key(&[1, 2]), 0);
        q.settle();
        assert_eq!(q.planning(), Some(0), "nothing planned yet: plan mode stays");
        q.plan(mv(1, 1.0));
        q.plan(mv(2, 1.0));
        q.settle();
        assert_eq!(q.planning(), None);
        assert_eq!(q.filled(1), [true, false, false]);
        assert_eq!(q.filled(2), [true, false, false]);
        assert!(!q.plan(mv(1, 2.0)), "the next order is carried out, not planned");
    }

    #[test]
    fn slot_icons_follow_the_decoded_marker_subtypes() {
        let hero = |i: usize| i < 10;
        let c = |c: QuickCommand| c.icon(hero);
        assert_eq!(c(mv(1, 0.0)), icon::WALK);
        assert_eq!(c(QuickCommand::Move { hero: 1, target: (0.0, 0.0), run: true }), icon::RUN);
        assert_eq!(c(QuickCommand::Crouch { hero: 1, crouch: true }), 5);
        assert_eq!(c(QuickCommand::Crouch { hero: 1, crouch: false }), 4);
        assert_eq!(c(QuickCommand::Context { hero: 1, target: 20, modifier: false }), 0x31);
        assert_eq!(c(QuickCommand::Context { hero: 1, target: 2, modifier: false }), 0x35);
        assert_eq!(c(QuickCommand::ActionAt { hero: 1, order: Order::ThrowPurse, at: (0.0, 0.0) }), 0x1e);
        assert_eq!(c(QuickCommand::ActionAt { hero: 1, order: Order::ThrowNet, at: (0.0, 0.0) }), 0x1a);
        assert_eq!(c(QuickCommand::Action { hero: 1, order: Order::ThrowApple, target: 20 }), 0x25);
        assert_eq!(c(QuickCommand::Action { hero: 1, order: Order::Shoot, target: 20 }), 0xe);
        assert_eq!(c(QuickCommand::ActionAt { hero: 1, order: Order::Whistle, at: (0.0, 0.0) }), 0x2c);

        let mut q = QuickActions::default();
        q.plan_slot(1);
        q.plan(QuickCommand::Crouch { hero: 1, crouch: true });
        q.settle();
        assert_eq!(q.icons(1, hero), [None, Some(icon::CROUCH), None]);
        assert_eq!(q.icons(2, hero), [None; 3]);
    }

    #[test]
    fn start_key_single_and_double_tap() {
        let mut q = QuickActions::default();
        assert!(!q.start_tap(1000));
        assert!(!q.take_single_tap(1200), "still inside the double-tap window");
        assert!(q.start_tap(1200), "second tap within 250 ms");
        assert!(!q.take_single_tap(2000));
        assert!(!q.start_tap(3000));
        assert!(q.take_single_tap(3251));
        assert!(!q.take_single_tap(3300));
    }
}
