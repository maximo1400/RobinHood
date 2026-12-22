//! Interactive `BOOM` targets (`RHElementTarget`, `0x4baf40..0x4bc600`): arrow targets, mechanisms, kickable logs
//! and rocks, handles, take targets.
//! `target_flags` (`+0x168`) [bin]: `0x1` arrow target, `0x2` mechanism (`ActivatedBySword`), `0x4` handle
//! (`ByHand`), `0x8` named-hero handle, `0x10` kick/push (PC skill 9, `ByLever`), `0x20` stone, `0x40` apple, `0x80`
//! heal, `0x100` skill 0x17, `0x200` listen, `0x400` take (from 0x4 via #247, `0x57b450`).

use crate::formats::level::{Point, point_in_poly, read_poly};
use crate::formats::mission::Mission;
use crate::formats::reader::Reader;
use crate::formats::bank::SpriteBank;
use crate::formats::{KEY_SHADOW, KEY_TRANSPARENT};
use crate::scene::{PICK_TOLERANCE, Sprite, SpriteKind, sprite_contains_point};

/// A hero this near the walk point has arrived [eng]; Game.exe walks onto the point itself (`0x4bb3a0`).
pub const TARGET_REACH: f32 = 6.0;

pub const TARGET_FLAG_ARROW: u32 = 0x0001;
pub const TARGET_FLAG_LEVER: u32 = 0x0002;
pub const TARGET_FLAG_SEARCH: u32 = 0x0004;
pub const TARGET_FLAG_NAMED_HANDLE: u32 = 0x0008;
pub const TARGET_FLAG_KICK: u32 = 0x0010;
pub const TARGET_FLAG_STONE: u32 = 0x0020;
pub const TARGET_FLAG_APPLE: u32 = 0x0040;
pub const TARGET_FLAG_HEAL: u32 = 0x0080;
pub const TARGET_FLAG_SKILL17: u32 = 0x0100;
pub const TARGET_FLAG_LISTENABLE: u32 = 0x0200;
pub const TARGET_FLAG_TAKE: u32 = 0x0400;

/// Bitmask toggled by `#247 TransformHandleTargetToTakeTarget` (`0x57b4bf`).
pub const TARGET_FLAG_TAKE_TOGGLE: u32 = TARGET_FLAG_SEARCH | TARGET_FLAG_TAKE;

/// Skill id required for `TARGET_FLAG_KICK` (`0x0010` at `0x4baf83`: Little John, MerryManC).
pub const SKILL_KICK: u32 = 0x09;
/// Skill id required for `TARGET_FLAG_SKILL17` (`0x0100` at `0x4baf58`: Robin, Marian).
pub const SKILL_SPECIAL_17: u32 = 0x17;

/// Target flags a PC can use with the plain action cursor (pick mode 3, `0x4baeb0`): mechanism, handle and take
/// (`0x406`), `0x100` with skill `0x17`, kick `0x10` with skill 9, the handle `0x8` when PC vfunc `+0xf8` holds: on a
/// PC that is `0x48f9e0`, profile `+0x35`, the named heroes (all but the merry men) [bin]. The other bits belong to the item cursors (`0x4baf00`: mode 4 arrow `0x1`, 7 apple `0x40`, 8 stone
/// `0x20`, 9 `0x10`, 10 heal `0x80`).
pub fn action_mask(has_skill: impl Fn(u32) -> bool, vfunc_f8: bool) -> u32 {
    let mut mask = TARGET_FLAG_LEVER | TARGET_FLAG_SEARCH | TARGET_FLAG_TAKE;
    if has_skill(SKILL_SPECIAL_17) {
        mask |= TARGET_FLAG_SKILL17;
    }
    if has_skill(SKILL_KICK) {
        mask |= TARGET_FLAG_KICK;
    }
    if vfunc_f8 {
        mask |= TARGET_FLAG_NAMED_HANDLE;
    }
    mask
}

/// Walk-up interaction type resolved from `target_flags` (`Game.exe` `0x4baf50..0x4bafea` order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetInteractKind {
    /// `0x0100` + PC skill `0x17` (action `0x55`).
    Skill17,
    /// `0x0010` + PC skill `0x09` (action `0x6e`, kickable logs/rocks).
    Kick,
    /// `0x0002` (action `0x70`, drawbridge/portcullis levers & mechanisms).
    Lever,
    /// `0x0004` (action `0x6f`, handle/search targets).
    Search,
    /// `0x0400` (action `0x74`, take target after `#247 TransformHandleTargetToTakeTarget`).
    Take,
    /// `0x0008` + a named hero (PC `vfunc +0xf8` = `0x48f9e0`, profile `+0x35`; action `0x71`). No shipped `BOOM`
    /// has the flag and no native sets it [data]; Game.exe's word for it is not known, the engine says "named".
    NamedHandle,
}

impl TargetInteractKind {
    /// Order (animation) id the hero plays [bin]. `FUN_004baf50` (`0x4baf71..0x4bafde`) returns the action number
    /// (0x55 / 0x6e / 0x70 / 0x6f / 0x74 / 0x71) and the PC accept function `0x494920` queues for kick `0x6e` the order 0xb8 = 184 (`0x495a99`),
    /// for search `0x6f` element `0x8a` = 138 fist blow (`0x495c13`), for lever `0x70` the sword draw `0x34`, `0x8b`
    /// = 139 staff blow and `0x35` (`0x495b51`; the engine plays only 139), for take `0x74` element `0x147` whose
    /// case `0x49a3a7` plays 126 (`0x495c60`), for the named handle `0x71` element `0x7d` = 125 (`0x495cad`). Skill 0x17
    /// (`0x55`) has no case in the accept switch (default `0x495def`); no target in the game has the flag and nothing sets it [data].
    pub fn hero_action(self) -> u16 {
        match self {
            Self::Skill17 => 0x55,
            Self::Kick => 184,
            Self::Lever => 139,
            Self::Search => 138,
            Self::Take => 126,
            Self::NamedHandle => 125,
        }
    }

    pub fn script_handler(self) -> &'static str {
        match self {
            Self::Lever => "ActivatedBySword",
            Self::Kick => "ActivatedByLever",
            Self::Search | Self::Take | Self::NamedHandle | Self::Skill17 => "ActivatedByHand",
        }
    }
}

/// One placed `BOOM` target in the mission.
#[derive(Debug, Clone)]
pub struct TargetItem {
    /// Sequential slot index (`0..targets.len()`, matching `BOOM` chunk order and `Entity::slot`).
    pub index: usize,
    /// Index into `Scene::sprites` (`SpriteKind::Target`), bound by [`TargetSystem::rebind_sprites`].
    pub sprite: Option<usize>,
    /// Initial `target_flags` from `.rhm` `BOOM` (`target+0x168`).
    pub initial_flags: u32,
    /// Live `target_flags` (mutated by `#247 TransformHandleTargetToTakeTarget`, etc.).
    pub flags: u32,
    pub x: i16,
    pub y: i16,
    /// Where a hero stands to use it: the last write of `+0x24` in the reader (`0x4bbdc3`) [bin].
    pub stand: (i16, i16),
    /// Height of its point; below 0 it is taken from obstacle `sight_area` (`FUN_004bb820`) [bin].
    pub z: i16,
    /// Index of the obstacle it stands on, -1 = the ground [bin].
    pub sight_area: i16,
    pub facing: u8,
    pub anim: u16,
    pub area: i16,
    pub layer: u16,
    pub rhs: String,
    pub object: String,
    pub poly: Vec<Point>,
    pub script: Option<String>,
    /// `Entity::present()`; inactive targets cannot be picked or used.
    pub active: bool,
}

/// Event emitted when a hero interacts with or hits a `BOOM` target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetEvent {
    /// Hero walked up and interacted with `target` (`hero` = hero sprite index).
    Interact {
        target: usize,
        hero: usize,
        kind: TargetInteractKind,
    },
    /// Arrow fired by `hero` (sprite index) hit shootable `target` (`flags & 0x0001`).
    Arrow {
        target: usize,
        hero: usize,
    },
    /// Stone thrown by `hero` (sprite index) hit `target` (`flags & 0x0020`).
    Stone {
        target: usize,
        hero: usize,
    },
    /// Apple thrown by `hero` (sprite index) hit `target` (`flags & 0x0040`).
    Apple {
        target: usize,
        hero: usize,
    },
    /// Heal applied by `hero` (sprite index) to `target` (`flags & 0x0080`).
    Heal {
        target: usize,
        hero: usize,
    },
    /// Marian's listen (`hero`) reached listenable `target` (`flags & 0x0200`, `FUN_004bc3d0`).
    Listen {
        target: usize,
        hero: usize,
    },
}

/// Manages all `BOOM` interactive targets of a mission.
#[derive(Debug, Clone, Default)]
pub struct TargetSystem {
    pub targets: Vec<TargetItem>,
    /// `(hero_sprite_idx, target_idx, kind)` of the in-flight walk-to-interact orders, at most one per hero:
    /// each PC owns its walk and use elements (`0x4b26a0`) [bin].
    pub pending: Vec<(usize, usize, TargetInteractKind)>,
    pub events: Vec<TargetEvent>,
    /// Walk point `(area, point)` per target (`Scene::target_approaches`, static level data).
    pub approach: Vec<Option<(usize, (f32, f32))>>,
}

impl TargetSystem {
    /// Parse `BOOM` targets directly from the mission's raw `BOYZ/BOOM` sub-chunk.
    pub fn from_mission(mission: &Mission) -> Self {
        let Some(c) = mission.actor_chunk("BOOM") else {
            return Self::default();
        };
        let mut targets = Vec::new();
        let mut r = Reader::new(&c.data);
        let res: anyhow::Result<()> = (|| {
            let n = r.u16()? as usize;
            targets.reserve(n);
            for index in 0..n {
                let x = r.s16()?;
                let y = r.s16()?;
                let z = r.s16()?;
                let facing = (r.u32()? & 15) as u8;
                let anim = r.u32()? as u16;
                let sight_area = r.s16()?;
                let area = r.s16()?;
                let layer = r.u16()?;
                let rhs = r.str16()?;
                let object = r.str16()?;
                let flags = r.u32()?;
                let stand = (r.s16()?, r.s16()?);
                r.skip(4)?; // two more `s16`, read and dropped
                let poly = read_poly(&mut r)?;
                let _b = r.u8()?;
                let script = if r.u8()? != 0 { Some(r.str16()?) } else { None };
                targets.push(TargetItem {
                    index,
                    sprite: None,
                    initial_flags: flags,
                    flags,
                    x,
                    y,
                    z,
                    stand,
                    sight_area,
                    facing,
                    anim,
                    area,
                    layer,
                    rhs,
                    object,
                    poly,
                    script,
                    active: true,
                });
            }
            Ok(())
        })();
        if let Err(e) = res {
            eprintln!("warning: TargetSystem BOOM parse: {e:#}");
        }
        Self {
            targets,
            pending: Vec::new(),
            events: Vec::new(),
            approach: Vec::new(),
        }
    }

    /// Re-bind `TargetItem::sprite` indices after `Scene::sprites` is sorted by `sort_y`.
    pub fn rebind_sprites(&mut self, sprites: &[Sprite]) {
        let mut used = vec![false; sprites.len()];
        for t in &mut self.targets {
            let pos = (t.x as i32, t.y as i32);
            let found = sprites
                .iter()
                .enumerate()
                .position(|(i, sp)| {
                    !used[i]
                        && sp.kind == SpriteKind::Target
                        && sp.pos == pos
                        && sp.label == t.object
                })
                .or_else(|| {
                    sprites.iter().enumerate().position(|(i, sp)| {
                        !used[i] && sp.kind == SpriteKind::Target && sp.pos == pos
                    })
                });
            t.sprite = found;
            if let Some(si) = found {
                used[si] = true;
            }
        }
    }

    /// Visible active target with a flag of `mask` drawn under `p`: pixel-exact as `0x4bb240` → `0x5b9e30` (not
    /// transparent, not shadow), no margin [bin]. Without a bank the frame rectangle with [`PICK_TOLERANCE`], or the
    /// outline [eng].
    pub fn target_at(
        &self,
        p: (f32, f32),
        mask: u32,
        sprites: &[Sprite],
        frame_sizes: &[(u16, u16)],
        bank: Option<&SpriteBank>,
        tick: u64,
    ) -> Option<usize> {
        self.targets
            .iter()
            // 0x4bb240 checks the interaction flags before the pixel [bin]: a target the PC cannot use is not there
            // for the click, and a flagless animation double can cover the entire clickable rock.
            .filter(|t| t.active && t.flags & mask != 0)
            .filter_map(|t| {
                if let Some(si) = t.sprite {
                    let sp = sprites.get(si)?;
                    if sp.hidden {
                        return None;
                    }
                    let hit = match bank {
                        Some(bank) => sprite_opaque_at(sp, bank, p, tick),
                        None => {
                            sprite_contains_point(sp, frame_sizes, p, tick, PICK_TOLERANCE)
                                || (!t.poly.is_empty() && point_in_poly(&t.poly, p.0, p.1))
                        }
                    };
                    hit.then_some((sp.sort_y_at(tick), si, t.index))
                } else {
                    let hit = !t.poly.is_empty() && point_in_poly(&t.poly, p.0, p.1);
                    hit.then_some((t.y as i32, usize::MAX, t.index))
                }
            })
            .max_by_key(|&(depth, sprite, _)| (depth, sprite))
            .map(|(_, _, target)| target)
    }

    /// Target slot index associated with `Scene::sprites[sprite]`, if any.
    pub fn target_of_sprite(&self, sprite: usize) -> Option<usize> {
        self.targets
            .iter()
            .find(|t| t.sprite == Some(sprite))
            .map(|t| t.index)
    }

    /// True when `target` is active and has the shootable arrow bit (`0x0001`).
    pub fn is_shootable(&self, target: usize) -> bool {
        self.targets
            .get(target)
            .is_some_and(|t| t.active && t.flags & TARGET_FLAG_ARROW != 0)
    }

    /// Walk-up interaction by skill predicate and named-hero flag, in the order of `0x4baf50..0x4bafea`: Skill17 >
    /// Kick > Lever > Search > Take > NamedHandle.
    pub fn interact_kind(
        &self,
        target: usize,
        has_skill: impl Fn(u32) -> bool,
        named: bool,
    ) -> Option<TargetInteractKind> {
        let t = self.targets.get(target)?;
        if !t.active {
            return None;
        }
        let f = t.flags;
        if f & TARGET_FLAG_SKILL17 != 0 && has_skill(SKILL_SPECIAL_17) {
            Some(TargetInteractKind::Skill17)
        } else if f & TARGET_FLAG_KICK != 0 && has_skill(SKILL_KICK) {
            Some(TargetInteractKind::Kick)
        } else if f & TARGET_FLAG_LEVER != 0 {
            Some(TargetInteractKind::Lever)
        } else if f & TARGET_FLAG_SEARCH != 0 {
            Some(TargetInteractKind::Search)
        } else if f & TARGET_FLAG_TAKE != 0 {
            Some(TargetInteractKind::Take)
        } else if f & TARGET_FLAG_NAMED_HANDLE != 0 && named {
            Some(TargetInteractKind::NamedHandle)
        } else {
            None
        }
    }

    /// Set live `flags` on `target`.
    pub fn set_flags(&mut self, target: usize, flags: u32) -> bool {
        let Some(t) = self.targets.get_mut(target) else {
            return false;
        };
        t.flags = flags;
        true
    }

    /// #247 `TransformHandleTargetToTakeTarget`: `flags ^= 0x404` (`0x57b450`).
    pub fn toggle_take_target(&mut self, target: usize) -> bool {
        let Some(t) = self.targets.get_mut(target) else {
            return false;
        };
        t.flags ^= TARGET_FLAG_TAKE_TOGGLE;
        true
    }

    /// Sync active state from script `Entity::present()`.
    pub fn set_active(&mut self, target: usize, active: bool) {
        if let Some(t) = self.targets.get_mut(target) {
            t.active = active;
        }
    }

    /// Queue a walk-to-interact order for `hero` on `target`.
    pub fn order_walk_to_interact_kind(
        &mut self,
        hero: usize,
        target: usize,
        kind: TargetInteractKind,
    ) -> bool {
        if !self.targets.get(target).is_some_and(|t| t.active) {
            return false;
        }
        self.cancel_pending(Some(hero));
        self.pending.push((hero, target, kind));
        true
    }

    /// Cancel any pending walk-to-interact order for `hero` (or all if `None`).
    pub fn cancel_pending(&mut self, hero: Option<usize>) {
        self.pending.retain(|&(h, ..)| hero.is_some_and(|x| x != h));
    }

    /// Advance pending hero walk-to-interact orders; emits [`TargetEvent::Interact`] on arrival.
    pub fn step(&mut self, sprites: &mut [Sprite]) {
        let mut pending = std::mem::take(&mut self.pending);
        pending.retain(|&(hero, target_idx, kind)| {
            let Some(t) = self.targets.get(target_idx).filter(|t| t.active) else { return false };
            if t.sprite.is_some_and(|si| sprites.get(si).is_none_or(|sp| sp.hidden)) {
                return false;
            }
            let Some(hs) = sprites.get(hero) else { return false };
            let (hx, hy, moving) = hs
                .motion
                .as_deref()
                .map_or((hs.pos.0 as f32, hs.pos.1 as f32, false), |m| {
                    (m.pos.0, m.pos.1, m.is_moving())
                });
            // Hidden inside a building door on the way: keep the order while he still walks [eng].
            if hs.hidden {
                return moving;
            }
            let dist = match self.approach.get(target_idx).copied().flatten() {
                Some((_, q)) => (q.0 - hx).hypot(q.1 - hy),
                None => target_distance(t, (hx, hy)),
            };
            if dist <= TARGET_REACH {
                self.events.push(TargetEvent::Interact { target: target_idx, hero, kind });
                return false;
            }
            moving
        });
        self.pending = pending;
    }

    /// An arrow hit fires [`TargetEvent::Arrow`] on an active shootable target.
    pub fn on_arrow_hit_sprite(&mut self, target_sprite: usize, shooter_sprite: usize) -> bool {
        let Some(target) = self.target_of_sprite(target_sprite) else {
            return false;
        };
        self.on_arrow_hit(target, shooter_sprite)
    }

    /// Record an arrow hit directly by `target` slot index.
    pub fn on_arrow_hit(&mut self, target: usize, shooter_sprite: usize) -> bool {
        if !self.is_shootable(target) {
            return false;
        }
        self.events.push(TargetEvent::Arrow {
            target,
            hero: shooter_sprite,
        });
        true
    }

    /// Record a stone hit on `target_sprite` (`flags & 0x0020`).
    pub fn on_stone_hit_sprite(&mut self, target_sprite: usize, hero_sprite: usize) -> bool {
        let Some(target) = self.target_of_sprite(target_sprite) else {
            return false;
        };
        if !self
            .targets
            .get(target)
            .is_some_and(|t| t.active && t.flags & TARGET_FLAG_STONE != 0)
        {
            return false;
        }
        self.events.push(TargetEvent::Stone {
            target,
            hero: hero_sprite,
        });
        true
    }

    /// Record an apple throw hit on `target_sprite` (`flags & 0x0040`).
    pub fn on_apple_hit_sprite(&mut self, target_sprite: usize, hero_sprite: usize) -> bool {
        let Some(target) = self.target_of_sprite(target_sprite) else {
            return false;
        };
        if !self
            .targets
            .get(target)
            .is_some_and(|t| t.active && t.flags & TARGET_FLAG_APPLE != 0)
        {
            return false;
        }
        self.events.push(TargetEvent::Apple {
            target,
            hero: hero_sprite,
        });
        true
    }

    /// Marian's listen scan (`0x4bc3d0`): a listenable target fires once and loses the flag [bin].
    pub fn on_listen(&mut self, target: usize, hero_sprite: usize) -> bool {
        let Some(t) = self.targets.get_mut(target) else {
            return false;
        };
        if !t.active || t.flags & TARGET_FLAG_LISTENABLE == 0 {
            return false;
        }
        t.flags &= !TARGET_FLAG_LISTENABLE;
        self.events.push(TargetEvent::Listen {
            target,
            hero: hero_sprite,
        });
        true
    }

    pub fn drain_events(&mut self) -> Vec<TargetEvent> {
        std::mem::take(&mut self.events)
    }
}

/// `p` is on a drawn, non-shadow pixel (`0x5b9e30`) [bin].
fn sprite_opaque_at(sprite: &Sprite, bank: &SpriteBank, p: (f32, f32), tick: u64) -> bool {
    let Some(pl) = sprite.placement_at(tick) else {
        return false;
    };
    let (x, y) = (p.0.floor() as i32 - pl.x, p.1.floor() as i32 - pl.y);
    !matches!(bank.pixel(pl.bank_frame, x, y), Some(KEY_TRANSPARENT | KEY_SHADOW) | None)
}

fn target_distance(t: &TargetItem, hero_pos: (f32, f32)) -> f32 {
    if !t.poly.is_empty() && point_in_poly(&t.poly, hero_pos.0, hero_pos.1) {
        return 0.0;
    }
    let mut best = crate::actions::ground_dist(hero_pos, (t.x as f32, t.y as f32));
    for &(px, py) in &t.poly {
        let d = crate::actions::ground_dist(hero_pos, (px as f32, py as f32));
        if d < best {
            best = d;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_target(flags: u32) -> TargetSystem {
        TargetSystem {
            targets: vec![TargetItem {
                index: 0,
                sprite: Some(5),
                initial_flags: flags,
                flags,
                x: 100,
                y: 200,
                stand: (100, 200),
                z: 0,
                sight_area: -1,
                facing: 0,
                anim: 190,
                area: 0,
                layer: 0,
                rhs: "test".into(),
                object: "obj".into(),
                poly: Vec::new(),
                script: Some("TestTarget_00000001".into()),
                active: true,
            }],
            pending: Vec::new(),
            events: Vec::new(),
            approach: Vec::new(),
        }
    }

    #[test]
    fn interact_kind_respects_priority_and_skills() {
        // Kick requires skill 0x09.
        let sys = dummy_target(TARGET_FLAG_KICK);
        assert_eq!(sys.interact_kind(0, |_| false, false), None);
        assert_eq!(
            sys.interact_kind(0, |s| s == SKILL_KICK, false),
            Some(TargetInteractKind::Kick)
        );
        assert_eq!(TargetInteractKind::Kick.script_handler(), "ActivatedByLever");

        // Lever needs no skill and dispatches ActivatedBySword in shipped scripts.
        let sys = dummy_target(TARGET_FLAG_LEVER);
        assert_eq!(
            sys.interact_kind(0, |_| false, false),
            Some(TargetInteractKind::Lever)
        );
        assert_eq!(TargetInteractKind::Lever.script_handler(), "ActivatedBySword");

        // Skill17 beats Kick when hero has skill 0x17.
        let sys = dummy_target(TARGET_FLAG_SKILL17 | TARGET_FLAG_KICK);
        assert_eq!(
            sys.interact_kind(0, |s| s == SKILL_SPECIAL_17 || s == SKILL_KICK, false),
            Some(TargetInteractKind::Skill17)
        );
        assert_eq!(
            sys.interact_kind(0, |s| s == SKILL_KICK, false),
            Some(TargetInteractKind::Kick)
        );

        // Search -> Take toggle (#247).
        let mut sys = dummy_target(TARGET_FLAG_SEARCH);
        assert_eq!(
            sys.interact_kind(0, |_| false, false),
            Some(TargetInteractKind::Search)
        );
        assert!(sys.toggle_take_target(0));
        assert_eq!(sys.targets[0].flags, TARGET_FLAG_TAKE);
        assert_eq!(
            sys.interact_kind(0, |_| false, false),
            Some(TargetInteractKind::Take)
        );

        // The handle wants a named hero.
        let sys = dummy_target(TARGET_FLAG_NAMED_HANDLE);
        assert_eq!(sys.interact_kind(0, |_| false, false), None);
        assert_eq!(
            sys.interact_kind(0, |_| false, true),
            Some(TargetInteractKind::NamedHandle)
        );
    }

    #[test]
    fn listen_fires_once_and_clears_the_flag() {
        let mut sys = dummy_target(TARGET_FLAG_LISTENABLE | TARGET_FLAG_SEARCH);
        assert!(sys.on_listen(0, 7));
        assert_eq!(sys.drain_events(), vec![TargetEvent::Listen { target: 0, hero: 7 }]);
        assert_eq!(sys.targets[0].flags, TARGET_FLAG_SEARCH);
        assert!(!sys.on_listen(0, 7), "one-shot");
        let mut off = dummy_target(TARGET_FLAG_LISTENABLE);
        off.set_active(0, false);
        assert!(!off.on_listen(0, 7), "inactive targets are not heard");
        assert!(off.drain_events().is_empty());
    }

    #[test]
    fn arrow_hit_emits_event_only_when_shootable_and_active() {
        let mut sys = dummy_target(TARGET_FLAG_ARROW);
        assert!(sys.is_shootable(0));
        assert!(sys.on_arrow_hit_sprite(5, 2));
        assert_eq!(sys.drain_events(), vec![TargetEvent::Arrow { target: 0, hero: 2 }]);

        sys.set_active(0, false);
        assert!(!sys.is_shootable(0));
        assert!(!sys.on_arrow_hit_sprite(5, 2));
        assert!(sys.drain_events().is_empty());
    }
}
