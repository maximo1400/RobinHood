//! QuickActions: orders planned ahead for each hero and launched later in one go.
//!
//! Decoded from `Game.exe` (see `notes/actions.md`, "QuickActions"):
//! - Every PC owns **3 QuickAction slots** (`+0x514[3]` order sequence, `+0x520[3]` prefix
//!   sequence, `+0x52c[3]` simple-action type, `+0x538[3]` icon; `FUN_004d2300(pc, slot)` = slot
//!   filled; saved with the PC by `0x493da0`) [bin].
//! - "Save QuickAction" (`FUN_00513ff0`) enters **plan mode** (`HUD +0x59`, global `0x6c12b6`) on
//!   the first slot that no selected hero uses (`FUN_00514470`, slot 0 when all three are used);
//!   pressing it again while planning moves to the next slot, `(slot + 1) % 3` (msg 9) [bin].
//!   While planning, orders given to the selected heroes are stored in that slot instead of being
//!   carried out [bin: slot setter `0x490cd0` replaces the slot's sequence; inf: per-order append].
//! - Launching (`FUN_004904c0`, msg 1) checks every stored order first and, if all can still be
//!   done, posts the whole sequence to the hero and **empties the slot** (QuickActions are one-shot);
//!   otherwise it keeps the slot and reports failure (msg 2) [bin]. Launching or clearing ends plan
//!   mode (msg 6 posted by the msg 1/3/4 handlers `0x4dc4cd..0x4dc6c0`) [bin].
//! - Horn click / double tap of "Start QuickActions" = msg 1 with no hero: launch **slot 0 of every
//!   hero** ("Launch each character's first QuickAction", `TEXT 0xf443b[287]`); a single tap launches
//!   slot 0 of the lead selected hero after a 250 ms double-tap window (`FUN_00519c70`) [bin].
//! - Clear: msg 3 clears one slot (horn right click: slot 0 of everyone), msg 4 clears all three
//!   slots (of one hero, or of everyone); a clover save clears the hero's 3 slots (`0x49facc`) [bin].

use super::Order;
use crate::save::codec::{BinReader, BinWriter};
use crate::scene::Scene;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// QuickAction slots per hero (`+0x514[3]`, the portrait's three `TEXT [286]` buttons).
pub const QUICK_SLOTS: usize = 3;
/// Orders one slot may hold (engine bound; the original list is unbounded) **[eng]**.
const MAX_SLOT_COMMANDS: usize = 32;
/// Double-tap window of the "Start QuickActions" key (`0x519d58`: `GetTickCount() > t + 0xfa`) [bin].
pub const DOUBLE_TAP_MS: u64 = 250;

/// One order stored in a QuickAction slot. Every command belongs to a single hero.
#[derive(Debug, Clone, PartialEq)]
pub enum QuickCommand {
    Move { hero: usize, target: (f32, f32), run: bool },
    Action { hero: usize, order: Order, target: usize },
    Context { hero: usize, target: usize, modifier: bool },
    Collect { hero: usize, scroll: usize },
    /// An armed item aimed at a ground point (purse, net, wasps, shield point) or used on oneself
    /// (whistle, food, ale, leg-up, disguise, spy): `at` is the clicked map point.
    ActionAt { hero: usize, order: Order, at: (f32, f32) },
    /// A bow shot at a shootable `BOOM` target (`targets` index).
    ShootTarget { hero: usize, target: usize },
    /// Walk to and pick up a bonus.
    Bonus { hero: usize, bonus: usize },
    /// Put down the carried body.
    Drop { hero: usize },
    /// Crouch (true) or get up (false).
    Crouch { hero: usize, crouch: bool },
    /// Walk to `target` in walk area `area` (a jump-arrow / ladder click, possibly on another layer).
    MoveInto { hero: usize, area: usize, target: (f32, f32), run: bool },
    /// Walk through door link `link`.
    Door { hero: usize, link: usize, run: bool },
    /// Walk to and use `BOOM` target `target` (lever, kick, handle…).
    Interact { hero: usize, target: usize },
    /// Climb onto Little John `base`'s cupped hands.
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
}

/// Per-hero QuickAction slots, plan mode and the queues of launched sequences.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct QuickActions {
    slots: BTreeMap<usize, [Vec<QuickCommand>; QUICK_SLOTS]>,
    /// Slot being planned (`HUD +0x355c` while `+0x59` is set).
    planning: Option<usize>,
    /// Heroes whose planned slot already received an order in this plan session (the first one
    /// replaces the slot's previous content, the next ones are appended).
    fresh: BTreeSet<usize>,
    /// Launched sequences, one queue per hero; the heroes run in parallel.
    playback: BTreeMap<usize, VecDeque<QuickCommand>>,
    /// Heroes that were given the head of their queue and are still carrying it out.
    issued: BTreeSet<usize>,
    /// Time (ms) of a "Start QuickActions" tap waiting for a possible second tap.
    pending_tap: Option<u64>,
}

impl QuickActions {
    /// Slot currently being planned.
    pub fn planning(&self) -> Option<usize> {
        self.planning
    }

    /// Whether hero `h` has something in slot `slot` (`FUN_004d2300`).
    pub fn has(&self, h: usize, slot: usize) -> bool {
        self.slots.get(&h).is_some_and(|s| s.get(slot).is_some_and(|c| !c.is_empty()))
    }

    /// The three slots of hero `h`, filled or not.
    pub fn filled(&self, h: usize) -> [bool; QUICK_SLOTS] {
        std::array::from_fn(|i| self.has(h, i))
    }

    /// Any hero has a first QuickAction: the horn is shown (`0x5140e3..0x51412e`) [bin].
    pub fn any_first(&self) -> bool {
        self.slots.keys().any(|&h| self.has(h, 0))
    }

    pub fn is_playing(&self) -> bool {
        self.playback.values().any(|q| !q.is_empty()) || !self.issued.is_empty()
    }

    /// "Save QuickAction" key (`FUN_00513ff0`): enter plan mode on the first slot no selected hero
    /// uses, or move on to the next slot when already planning. Returns the planned slot.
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

    /// Plan slot `slot` (a portrait slot button clicked while planning, msg 9).
    pub fn plan_slot(&mut self, slot: usize) {
        self.planning = Some(slot.min(QUICK_SLOTS - 1));
        self.fresh.clear();
    }

    /// Leave plan mode (msg 6).
    pub fn end_plan(&mut self) {
        self.planning = None;
        self.fresh.clear();
    }

    /// While planning, store `command` in its hero's planned slot instead of carrying it out.
    /// Returns false when not planning (the caller then executes the order normally).
    pub fn plan(&mut self, command: QuickCommand) -> bool {
        let Some(slot) = self.planning else { return false };
        let h = command.hero();
        let list = &mut self.slots.entry(h).or_default()[slot];
        if self.fresh.insert(h) {
            list.clear();
        }
        if list.len() < MAX_SLOT_COMMANDS {
            list.push(command);
        }
        true
    }

    /// Launch slot `slot` of hero `h` (`FUN_004904c0`): every order is checked with `valid` first;
    /// if one can no longer be done the slot is kept and false is returned (msg 2). Otherwise the
    /// sequence replaces the hero's running QuickAction queue and the slot is emptied. Ends plan mode.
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

    /// Clear slot `slot` of hero `h`, or of every hero when `h` is `None` (msg 3). Ends plan mode.
    pub fn clear_slot(&mut self, h: Option<usize>, slot: usize) {
        self.end_plan();
        for (_, s) in self.slots.iter_mut().filter(|(k, _)| h.is_none_or(|h| **k == h)) {
            if let Some(list) = s.get_mut(slot) {
                list.clear();
            }
        }
    }

    /// Clear the three slots of hero `h`, or of every hero (msg 4). Ends plan mode.
    pub fn clear_all(&mut self, h: Option<usize>) {
        self.end_plan();
        match h {
            Some(h) => {
                self.slots.remove(&h);
            }
            None => self.slots.clear(),
        }
    }

    /// A clover save empties the hero's three slots (`0x49facc..0x49fb2a`: msg 3 for slots 0..=2) and
    /// stops what he was carrying out.
    pub fn forget_hero(&mut self, h: usize) {
        self.slots.remove(&h);
        self.playback.remove(&h);
        self.issued.remove(&h);
    }

    /// "Start QuickActions" tap at `now_ms`. A second tap within [`DOUBLE_TAP_MS`] returns true:
    /// launch every hero's first QuickAction now. A single tap is resolved by [`Self::take_single_tap`].
    pub fn start_tap(&mut self, now_ms: u64) -> bool {
        match self.pending_tap.take() {
            Some(t) if now_ms <= t + DOUBLE_TAP_MS => true,
            _ => {
                self.pending_tap = Some(now_ms);
                false
            }
        }
    }

    /// The double-tap window of a single tap has run out: launch the lead hero's first QuickAction.
    pub fn take_single_tap(&mut self, now_ms: u64) -> bool {
        if self.pending_tap.is_some_and(|t| now_ms > t + DOUBLE_TAP_MS) {
            self.pending_tap = None;
            return true;
        }
        false
    }

    /// Next commands to carry out: the head of each hero's queue once he has finished the previous one.
    /// A hero still sitting down / getting up out of a disguise, kneeling for a listen or going in or
    /// out of a leg-up ([`Scene::hero_transitioning`]) has not finished: those anims hold a deferred
    /// walk with no steps and no path.
    pub fn next(&mut self, scene: &Scene) -> Vec<QuickCommand> {
        self.next_when(|hero| {
            scene.actions.heroes.get(&hero).is_some_and(|h| h.busy())
                || scene.sprites.get(hero).and_then(|s| s.motion.as_deref()).is_some_and(|m| m.is_moving())
                || scene.hero_transitioning(hero)
        })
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

    /// Stop hero `h`'s running QuickAction: one of its orders failed, or the player gave him a
    /// direct order (the sequence sits in the PC's own order queue, `FUN_004904c0` → `0x58a3d0`,
    /// which a new order replaces **[inf]**).
    pub fn abort(&mut self, h: usize) {
        self.playback.remove(&h);
        self.issued.remove(&h);
    }

    /// Mission save (v13): the three slots of every hero (the original saves them with the PC,
    /// `0x493da0`), plan mode, and the launched sequences still being carried out. The
    /// "Start QuickActions" double-tap window is wall-clock UI state and is not saved.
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
        QuickCommand::ShootTarget { hero, target } => {
            w.u8(5);
            w.usize(hero);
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
        5 => QuickCommand::ShootTarget { hero: r.usize()?, target: r.usize()? },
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
    fn orders_given_while_planning_fill_the_planned_slot() {
        let mut q = QuickActions::default();
        assert!(!q.plan(mv(1, 1.0)), "not planning: the order is carried out");
        assert_eq!(q.plan_key(&[1, 2]), 0);
        assert!(q.plan(mv(1, 1.0)));
        assert!(q.plan(mv(1, 2.0)));
        assert!(q.plan(mv(2, 3.0)));
        assert_eq!(q.filled(1), [true, false, false]);
        // Next press: the next slot (msg 9), a fresh plan.
        assert_eq!(q.plan_key(&[1, 2]), 1);
        assert!(q.plan(mv(1, 4.0)));
        assert_eq!(q.filled(1), [true, true, false]);
        q.end_plan();
        // Entering plan mode again picks the first slot no selected hero uses (`FUN_00514470`).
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
            QuickCommand::ShootTarget { hero: 3, target: 2 },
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
