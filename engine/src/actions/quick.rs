//! Plan three orders per hero and launch them together. See QuickActions in notes/actions.md.
//! Slots — FUN_004d2300 0x493da0
//! Planning and launch — [bin] FUN_00513ff0 0x6c12b6 FUN_00514470 0x490cd0 FUN_004904c0 0x4dc4cd..0x4dc6c0
//!   0xf443b FUN_00519c70 0x49facc
//! Order handlers — 0x4d7880 0x4df070..0x4e1630 0x48be40 0x4d21b0 0x4ccad0 0x677f6c FUN_00549250 0x513150
//! Marker preview — FUN_005c2ec0 0x5c7fb0 0x5c8780 0x5c77f0 FUN_005c3fc0
//! Simple actions — FUN_0046b9e0 FUN_0046bab0 0x490d50 0x4cd600 0x490da0 0x4904c0

use super::Order;
use crate::save::codec::{Bin, BinReader, BinWriter, tagged};
use anyhow::{Result, bail};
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
    Protect { hero: usize, target: usize, at: (f32, f32) },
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
            | Self::Mount { hero, .. }
            | Self::Protect { hero, .. } => hero,
        }
    }

    pub fn icon(&self, is_hero: impl Fn(usize) -> bool) -> u16 {
        use icon::*;
        match *self {
            // 0x4d7880 [bin]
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
            Self::Protect { .. } => SHIELD,
            Self::Mount { .. } => WALK, // 0x4910f3, unlike entering the stance
        }
    }
}

impl QuickCommand {
    fn scene_icon(&self, scene: &Scene) -> u16 {
        if let Self::Interact { hero, target } | Self::ShootTarget { hero, target, .. } = *self
            && let Some(t) = scene.world.targets.targets.get(target)
        {
            return target_icon(t.flags, scene.hero_has_skill(hero, 0x17), scene.named_hero(hero));
        }
        self.icon(|i| scene.actions.heroes.contains_key(&i))
    }

    /// [bin: `FUN_005c2ec0` actor / point arguments of the handlers]
    pub fn anchor(&self, scene: &Scene) -> Option<MarkerAnchor> {
        let sprite = |i: usize| (i < scene.sprites.len()).then_some(MarkerAnchor::Sprite(i));
        match *self {
            Self::Move { target, .. } | Self::MoveInto { target, .. } => Some(MarkerAnchor::Point(target.0, target.1)),
            Self::Action { target, .. } | Self::Context { target, .. } | Self::Protect { target, .. } => sprite(target),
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
    /// 0x4b28d0 [bin]
    pub const SCROLL: u16 = 0x27;
    /// [eng] Fallback for a missing target.
    pub const INTERACT: u16 = 7;
    /// FUN_004e0030 [bin]
    pub const ALE: u16 = 8;
    /// FUN_004dfb50 [bin]
    pub const CATAPULT: u16 = 10;
    /// FUN_004e0550 [bin]
    pub const PUNCH: u16 = 0xc;
    /// [eng]
    pub const SWORD: u16 = 0xd;
    /// FUN_004df070 [bin]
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
    /// 0x4b1d17 [bin]
    pub const BONUS: u16 = 0x27;
    /// 0x48c209 [bin]
    pub const FINISH: u16 = 0x0b;
    /// 0x48be40 [bin]
    pub const TIE: u16 = 0x20;
    /// FUN_004e14a0 [bin]
    pub const EAT: u16 = 0x21;
    /// FUN_004e09d0 [bin]
    pub const BEGGAR: u16 = 0x22;
    /// FUN_00483500 [bin]
    pub const CARRY: u16 = 0x27;
    /// FUN_004df7b0 [bin]
    pub const APPLE: u16 = 0x25;
    /// [eng]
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
    /// FUN_004e0d80 [bin]
    pub const LEG_UP: u16 = 0x34;
    /// 0x4ccad0 [bin]
    pub const CLICK_PC: u16 = 0x35;
}

/// BOOM titbit selector 0x4bb0a0, called at 0x4bb78c. The flag priority differs
/// from that used to choose an action, even when several actions are possible.
fn target_icon(flags: u32, skill17: bool, named: bool) -> u16 {
    use crate::world::targets::*;
    match flags {
        f if skill17 && f & TARGET_FLAG_SKILL17 != 0 => 0x33,
        f if f & TARGET_FLAG_LEVER != 0 => 0x30,
        f if f & TARGET_FLAG_SEARCH != 0 => 0x2f,
        f if f & TARGET_FLAG_TAKE != 0 => 0x27,
        f if named && f & TARGET_FLAG_NAMED_HANDLE != 0 => 0x24,
        f if f & TARGET_FLAG_ARROW != 0 => icon::SHOOT,
        f if f & TARGET_FLAG_KICK != 0 => if named { 0x1f } else { 0x36 },
        f if f & TARGET_FLAG_STONE != 0 => icon::CATAPULT,
        f if f & TARGET_FLAG_APPLE != 0 => icon::APPLE,
        f if f & TARGET_FLAG_HEAL != 0 => icon::HEAL,
        _ => 3,
    }
}

fn order_icon(order: Order) -> u16 {
    use Order::*;
    use icon::*;
    match order {
        Punch => PUNCH,
        Shoot => SHOOT,
        Tie => TIE,
        Finish => FINISH,
        Carry => CARRY,
        Sword => SWORD,
        Search => SEARCH,
        Pickpocket => PICKPOCKET,
        Revive => REVIVE,
        Heal => HEAL,
        ThrowApple => APPLE,
        Catapult => CATAPULT,
        ThrowPurse => PURSE,
        EatMeat => EAT,
        Whistle => WHISTLE,
        ThrowNet => NET,
        ThrowWasps => WASPS,
        SetAle => ALE,
        Strangle => STRANGLE,
        Shield => SHIELD,
        LegUp => LEG_UP,
        Disguise => BEGGAR,
        Spy => SPY,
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
/// 0x5c3b5d, 0x5c72a4..0x5c72bb: +0xa4 counts from 15 down to 0 [bin].
pub const MARKER_BLINK_PERIOD: u64 = 16;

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
    pub fn icons(&self, h: usize, scene: &Scene) -> [Option<u16>; QUICK_SLOTS] {
        std::array::from_fn(|s| {
            self.slots.get(&h).and_then(|sl| sl[s].last()).map(|c| c.scene_icon(scene))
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
        let blink_on = MARKER_BLINK_PERIOD - 1 - tick % MARKER_BLINK_PERIOD >= 5; // 0x5c5709
        let mut out = Vec::new();
        for &hero in selected {
            for (i, c) in self.playback.get(&hero).into_iter().flatten().enumerate() {
                if let Some(anchor) = c.anchor(scene) {
                    out.push(QuickMarker { hero, slot: 0, sequence: Some(i + 1), icon: c.scene_icon(scene), anchor, shadow: false });
                }
            }
        }
        for (&h, slots) in &self.slots {
            for (s, list) in slots.iter().enumerate() {
                let hovered = hover.is_some_and(|(hh, hs)| hs == s && hh.is_none_or(|hh| hh == h));
                let visible = if hovered { blink_on } else { selected.contains(&h) };
                if !visible {
                    continue;
                }
                for c in list {
                    if let Some(anchor) = c.anchor(scene) {
                        let shadow = matches!(c, QuickCommand::MoveInto { run: true, .. });
                        out.push(QuickMarker { hero: h, slot: s, sequence: None, icon: c.scene_icon(scene), anchor, shadow });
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

    pub fn next(&mut self, scene: &Scene, held: impl Fn(usize) -> bool) -> Vec<QuickCommand> {
        self.next_when(|hero| {
            held(hero)
                || scene.actions.heroes.get(&hero).is_some_and(|h| h.busy())
                || scene.sprites.get(hero).and_then(|s| s.motion.as_deref()).is_some_and(|m| m.is_moving())
                || scene.hero_transitioning(hero)
        })
    }

    /// A double right-click upgrades the last queued walk/door to run instead of duplicating it.
    /// [eng]
    pub fn append(&mut self, command: QuickCommand) {
        use QuickCommand::*;
        let h = command.hero();
        self.issued.insert(h);
        let q = self.playback.entry(h).or_default();
        if let Some(prev) = q.back_mut() {
            match (prev, &command) {
                (
                    Move { target: pt, run: pr @ false, .. },
                    Move { target: ct, run: true, .. },
                ) if (pt.0 - ct.0).hypot(pt.1 - ct.1) <= 12.0 => {
                    *pr = true;
                    return;
                }
                (
                    MoveInto { area: pa, target: pt, run: pr @ false, .. },
                    MoveInto { area: ca, target: ct, run: true, .. },
                ) if *pa == *ca && (pt.0 - ct.0).hypot(pt.1 - ct.1) <= 12.0 => {
                    *pr = true;
                    return;
                }
                (
                    Door { link: pl, run: pr @ false, .. },
                    Door { link: cl, run: true, .. },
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
        w.btree_map(&self.slots, |w, h| w.put(h), |w, s| s.iter().for_each(|list| w.put(list)));
        w.put(&self.planning);
        w.put(&self.fresh);
        w.put(&self.playback);
        w.put(&self.issued);
    }

    pub(crate) fn deserialize_state(r: &mut BinReader<'_>) -> anyhow::Result<Self> {
        let mut q = Self::default();
        r.vec(|r| {
            let s = q.slots.entry(r.usize()?).or_default();
            s.iter_mut().try_for_each(|list| Ok(*list = r.get()?))
        })?;
        q.planning = r.get()?;
        if q.planning.is_some_and(|s| s >= QUICK_SLOTS) {
            anyhow::bail!("bad QuickAction plan slot");
        }
        q.fresh = r.get()?;
        q.playback = r.get()?;
        q.issued = r.get()?;
        Ok(q)
    }
}

tagged!(QuickCommand, "QuickCommand" {
    0 => Move { hero, target, run },
    1 => Action { hero, order, target },
    2 => Context { hero, target, modifier },
    3 => Collect { hero, scroll },
    4 => ActionAt { hero, order, at },
    5 => ShootTarget { hero, order, target },
    6 => Bonus { hero, bonus },
    7 => Drop { hero },
    8 => Crouch { hero, crouch },
    9 => MoveInto { hero, area, target, run },
    10 => Door { hero, link, run },
    11 => Interact { hero, target },
    12 => Mount { hero, base },
    13 => Protect { hero, target, at },
});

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
        use QuickCommand::*;
        let mut q = QuickActions::default();
        q.append(Move { hero: 1, target: (50.0, 10.0), run: false });
        q.append(Move { hero: 1, target: (51.0, 10.0), run: true });
        q.append(Move { hero: 1, target: (90.0, 10.0), run: false });
        assert_eq!(q.next_when(|_| false), [Move { hero: 1, target: (50.0, 10.0), run: true }]);
        assert_eq!(q.next_when(|_| false), [Move { hero: 1, target: (90.0, 10.0), run: false }]);
        assert!(q.next_when(|_| false).is_empty());
    }

    #[test]
    fn orders_given_while_planning_fill_the_planned_slot() {
        let mut q = QuickActions::default();
        assert!(!q.plan(mv(1, 1.0)));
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
        assert_eq!(q.planning(), None);
        assert!(!q.any_first());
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
        use QuickCommand::*;
        let mut q = QuickActions::default();
        q.plan_slot(0);
        q.plan(mv(1, 1.0));
        q.plan(Action { hero: 2, order: Order::Punch, target: 7 });
        q.plan_slot(2);
        q.plan(Context { hero: 1, target: 9, modifier: true });
        q.plan(Collect { hero: 3, scroll: 4 });
        for c in [
            ActionAt { hero: 3, order: Order::ThrowNet, at: (10.5, 20.0) },
            ShootTarget { hero: 3, order: Order::ThrowApple, target: 2 },
            Bonus { hero: 3, bonus: 1 },
            Drop { hero: 3 },
            Crouch { hero: 3, crouch: true },
            MoveInto { hero: 3, area: 5, target: (1.0, 2.0), run: false },
            Door { hero: 3, link: 6, run: true },
            Interact { hero: 3, target: 8 },
            Mount { hero: 3, base: 1 },
            Protect { hero: 3, target: 1, at: (14.0, 21.0) },
        ] {
            q.plan(c);
        }
        q.end_plan();
        q.plan_slot(1);
        q.plan(Move { hero: 2, target: (5.5, -2.25), run: true });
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
        assert_eq!(back.pending_tap, None);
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
        assert_eq!(q.planning(), Some(0));
        q.plan(mv(1, 1.0));
        q.plan(mv(2, 1.0));
        q.settle();
        assert_eq!(q.planning(), None);
        assert_eq!(q.filled(1), [true, false, false]);
        assert_eq!(q.filled(2), [true, false, false]);
        assert!(!q.plan(mv(1, 2.0)));
    }

    #[test]
    fn slot_icons_follow_the_decoded_marker_subtypes() {
        use Order::*;
        let hero = |i: usize| i < 10;
        let c = |c: QuickCommand| c.icon(hero);
        assert_eq!(c(mv(1, 0.0)), icon::WALK);
        assert_eq!(c(QuickCommand::Move { hero: 1, target: (0.0, 0.0), run: true }), icon::RUN);
        assert_eq!(c(QuickCommand::Crouch { hero: 1, crouch: true }), 5);
        assert_eq!(c(QuickCommand::Crouch { hero: 1, crouch: false }), 4);
        assert_eq!(c(QuickCommand::Context { hero: 1, target: 20, modifier: false }), 0x31);
        assert_eq!(c(QuickCommand::Context { hero: 1, target: 2, modifier: false }), 0x35);
        assert_eq!(c(QuickCommand::ActionAt { hero: 1, order: ThrowPurse, at: (0.0, 0.0) }), 0x1e);
        assert_eq!(c(QuickCommand::ActionAt { hero: 1, order: ThrowNet, at: (0.0, 0.0) }), 0x1a);
        assert_eq!(c(QuickCommand::Action { hero: 1, order: ThrowApple, target: 20 }), 0x25);
        assert_eq!(c(QuickCommand::Action { hero: 1, order: Shoot, target: 20 }), 0xe);
        assert_eq!(c(QuickCommand::ActionAt { hero: 1, order: Whistle, at: (0.0, 0.0) }), 0x2c);

        assert_eq!(c(QuickCommand::Mount { hero: 1, base: 2 }), 0);
        assert_eq!(c(QuickCommand::Collect { hero: 1, scroll: 2 }), 0x27);
        assert_eq!(c(QuickCommand::Bonus { hero: 1, bonus: 2 }), 0x27);
        assert_eq!(target_icon(0x103, true, false), 0x33);
        assert_eq!(target_icon(0x103, false, false), 0x30);
        assert_eq!(target_icon(0x10, false, true), 0x1f);
        assert_eq!(target_icon(0x10, false, false), 0x36);

        let Some(scene) = Scene::test_load("H01_Lin_VL") else { return };
        let mut q = QuickActions::default();
        q.plan_slot(1);
        q.plan(QuickCommand::Crouch { hero: 1, crouch: true });
        q.settle();
        assert_eq!(q.icons(1, &scene), [None, Some(icon::CROUCH), None]);
        assert_eq!(q.icons(2, &scene), [None; 3]);
    }

    #[test]
    fn start_key_single_and_double_tap() {
        let mut q = QuickActions::default();
        assert!(!q.start_tap(1000));
        assert!(!q.take_single_tap(1200));
        assert!(q.start_tap(1200), "second tap within 250 ms");
        assert!(!q.take_single_tap(2000));
        assert!(!q.start_tap(3000));
        assert!(q.take_single_tap(3251));
        assert!(!q.take_single_tap(3300));
    }
}
