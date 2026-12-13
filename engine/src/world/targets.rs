//! Interactive `BOOM` targets (`RHElementTarget`, `FUN_004bb820` / `0x4baf40..0x4bc600`):
//! shootable arrow targets (hay bales, bullseyes, H07 archery contest targets), levers/mechanisms,
//! kickable logs/rocks, handles/search points, and take targets.
//!
//! `target_flags` (`[target+0x168]`, verified in `Game.exe` `0x4baf50..0x4bafea` and `0x4bc374`):
//! - `0x0001`: shootable arrow target (`ActivatedByArrow`)
//! - `0x0002`: lever / drawbridge / portcullis mechanism (action `0x70`, all 23 shipped `.scb`
//!   handlers use `ActivatedBySword`)
//! - `0x0004`: handle / search (action `0x6f`, shipped `.scb` handlers use `ActivatedByHand`)
//! - `0x0008`: armoured handle (vfunc `+0xf8`, action `0x71`)
//! - `0x0010`: kick / push rock or log (checks PC skill `0x09` — Little John / MerryManC; action
//!   `0x6e`, all 31 shipped `.scb` handlers use `ActivatedByLever`)
//! - `0x0020`: stone target (`ActivatedByStone`)
//! - `0x0040`: apple target (`ActivatedByApple`)
//! - `0x0080`: heal target (`ActivatedByHeal`)
//! - `0x0100`: skill `0x17` interaction (Robin / Marian; action `0x55`)
//! - `0x0200`: listenable (`0x4bc3d0`, `ActivatedByListenable`)
//! - `0x0400`: take target (action `0x74`, toggled from `0x0004` via `xor 0x404` by `#247
//!   TransformHandleTargetToTakeTarget`, `0x57b450..0x57b4cb`)

use crate::formats::level::{Point, point_in_poly, read_poly};
use crate::formats::mission::Mission;
use crate::formats::reader::Reader;
use crate::formats::bank::SpriteBank;
use crate::formats::{KEY_SHADOW, KEY_TRANSPARENT};
use crate::scene::{PICK_TOLERANCE, Sprite, SpriteKind, sprite_contains_point};

/// Reach of the walk onto a `BOOM` target's point (`FUN_004bb3a0` → `FUN_00582640` third
/// argument, element 0x14): 6 px standing, 16 px crouched (posture 10); a call with flag 8 uses 10 [bin].
pub const TARGET_REACH: f32 = 6.0;
pub const TARGET_REACH_CROUCHED: f32 = 16.0;

/// [`TARGET_REACH`] or [`TARGET_REACH_CROUCHED`].
pub fn target_reach(crouched: bool) -> f32 {
    if crouched { TARGET_REACH_CROUCHED } else { TARGET_REACH }
}

pub const TARGET_FLAG_ARROW: u32 = 0x0001;
pub const TARGET_FLAG_LEVER: u32 = 0x0002;
pub const TARGET_FLAG_SEARCH: u32 = 0x0004;
pub const TARGET_FLAG_ARMOUR_HANDLE: u32 = 0x0008;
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
    /// `0x0008` + armoured PC (`vfunc +0xf8`, action `0x71`).
    ArmourHandle,
}

impl TargetInteractKind {
    /// `.scb` handler name dispatched in shipped missions for this interaction kind.
    ///
    /// Verified across all 39 `.scb` files and `RHElementTarget::HandleEvent` (`0x4bc374`):
    /// - `0x0002` (`Lever` mechanisms) → `ActivatedBySword` (all 23 mechanisms in shipped data)
    /// - `0x0010` (`Kick` logs/rocks) → `ActivatedByLever` (all 31 kickable targets in shipped data)
    /// - `0x0004`/`0x0400`/`0x0008`/`0x0100` (`Search`/`Take`/`ArmourHandle`/`Skill17`) →
    ///   `ActivatedByHand`
    /// Hero action (= animation) id played for this interaction (`FUN_00464b20` order ids).
    pub fn hero_action(self) -> u16 {
        match self {
            Self::Skill17 => 0x55,
            Self::Kick => 0x6e,
            Self::Lever => 0x70,
            Self::Search => 0x6f,
            Self::Take => 0x74,
            Self::ArmourHandle => 0x71,
        }
    }

    pub fn script_handler(self) -> &'static str {
        match self {
            Self::Lever => "ActivatedBySword",
            Self::Kick => "ActivatedByLever",
            Self::Search | Self::Take | Self::ArmourHandle | Self::Skill17 => "ActivatedByHand",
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
    /// Mirrors script `Entity::present()` (`active && !removed`); inactive targets cannot be picked
    /// or activated.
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
    /// `(hero_sprite_idx, target_idx, kind)` of an in-flight walk-to-interact order.
    pub pending: Option<(usize, usize, TargetInteractKind)>,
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
                r.skip(8)?; // 4 × u16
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
            pending: None,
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

    /// Visible active `BOOM` target drawn under map point `p`.
    ///
    /// With the sprite bank this is Game.exe's pick, pixel-exact: the target cursor test `0x4bb240`
    /// (`[target+0x12]` active, flag mask of the armed mode) calls `FUN_005b9e30(p, [target+0x54],
    /// 0)`, which is true only on a pixel of the drawn frame that is neither the transparent key
    /// (`0x7c0` / `0x3e0`) nor the shadow colour (`FUN_004d2340(0xf)`, accepted only with the third
    /// argument set) [bin]. No margin and no `BOOM` polygon: a 36×40 forest bow target is picked on
    /// its painted board only. Without a bank (frame sizes from the `.dic` only) the frame
    /// rectangle with [`PICK_TOLERANCE`], or the outline polygon, stands in **[eng]**.
    pub fn target_at(
        &self,
        p: (f32, f32),
        sprites: &[Sprite],
        frame_sizes: &[(u16, u16)],
        bank: Option<&SpriteBank>,
        tick: u64,
    ) -> Option<usize> {
        self.targets
            .iter()
            .filter(|t| t.active)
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

    /// Resolve the walk-up interaction kind for `target` given the acting hero's skill predicate
    /// (`profile.cpf` skill ids: `0x09` kick, `0x17` special) and armour flag (`vfunc +0xf8`).
    ///
    /// Exact priority order from `Game.exe` `0x4baf50..0x4bafea`:
    /// `Skill17` (0x100) > `Kick` (0x10) > `Lever` (0x02) > `Search` (0x04) > `Take` (0x400) >
    /// `ArmourHandle` (0x08).
    pub fn interact_kind(
        &self,
        target: usize,
        has_skill: impl Fn(u32) -> bool,
        is_armoured: bool,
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
        } else if f & TARGET_FLAG_ARMOUR_HANDLE != 0 && is_armoured {
            Some(TargetInteractKind::ArmourHandle)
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

    /// Apply `#247 TransformHandleTargetToTakeTarget` (`0x57b450..0x57b4cb`): toggles `0x0004` ↔
    /// `0x0400` (`flags ^= 0x404`).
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

    /// Queue a walk-to-interact order for `hero` (sprite index) on `target`, inferring the
    /// interaction kind from `target.flags`. Prefer [`Self::order_walk_to_interact_kind`] when the
    /// caller already resolved `kind` with the hero's skills.
    pub fn order_walk_to_interact(&mut self, hero: usize, target: usize) -> bool {
        let Some(kind) = self.interact_kind(target, |_| true, true) else {
            return false;
        };
        self.order_walk_to_interact_kind(hero, target, kind)
    }

    /// Queue a walk-to-interact order for `hero` (sprite index) on `target` with an explicit
    /// [`TargetInteractKind`].
    pub fn order_walk_to_interact_kind(
        &mut self,
        hero: usize,
        target: usize,
        kind: TargetInteractKind,
    ) -> bool {
        if !self.targets.get(target).is_some_and(|t| t.active) {
            return false;
        }
        self.pending = Some((hero, target, kind));
        true
    }

    /// Cancel any pending walk-to-interact order for `hero` (or all if `None`).
    pub fn cancel_pending(&mut self, hero: Option<usize>) {
        if hero.is_none() || self.pending.is_some_and(|(h, _, _)| Some(h) == hero) {
            self.pending = None;
        }
    }

    /// Advance pending hero walk-to-interact orders; emits [`TargetEvent::Interact`] on arrival.
    pub fn step(&mut self, sprites: &mut [Sprite]) {
        let Some((hero, target_idx, kind)) = self.pending else {
            return;
        };
        let Some(t) = self.targets.get(target_idx) else {
            self.pending = None;
            return;
        };
        if !t.active {
            self.pending = None;
            return;
        }
        if let Some(si) = t.sprite
            && sprites.get(si).is_none_or(|sp| sp.hidden)
        {
            self.pending = None;
            return;
        }
        let Some(hs) = sprites.get(hero) else {
            self.pending = None;
            return;
        };
        // Hidden inside a building door on the way (`ClimbState::inside`): keep the order while
        // the hero still walks **[eng]**.
        if hs.hidden && !hs.motion.as_deref().is_some_and(|m| m.is_moving()) {
            self.pending = None;
            return;
        }
        let (hx, hy, moving, crouched) = hs
            .motion
            .as_deref()
            .map_or((hs.pos.0 as f32, hs.pos.1 as f32, false, false), |m| {
                (m.pos.0, m.pos.1, m.is_moving(), m.crouched)
            });
        let dist = match self.approach.get(target_idx).copied().flatten() {
            Some((_, q)) => (q.0 - hx).hypot(q.1 - hy),
            None => target_distance(t, (hx, hy)),
        };
        if dist <= target_reach(crouched) {
            self.pending = None;
            self.events.push(TargetEvent::Interact {
                target: target_idx,
                hero,
                kind,
            });
        } else if !moving {
            self.pending = None;
        }
    }

    /// Record an arrow hit on `target_sprite` (`SpriteKind::Target` sprite index) fired by
    /// `shooter_sprite`. Emits [`TargetEvent::Arrow`] when the target is active and shootable.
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

    /// Record a heal interaction on `target_sprite` (`flags & 0x0080`).
    pub fn on_heal_hit_sprite(&mut self, target_sprite: usize, hero_sprite: usize) -> bool {
        let Some(target) = self.target_of_sprite(target_sprite) else {
            return false;
        };
        if !self
            .targets
            .get(target)
            .is_some_and(|t| t.active && t.flags & TARGET_FLAG_HEAL != 0)
        {
            return false;
        }
        self.events.push(TargetEvent::Heal {
            target,
            hero: hero_sprite,
        });
        true
    }

    /// Marian's listen scan reached `target` (`FUN_004bc3d0`, from `0x496510` case 0x39): an active
    /// listenable target (`flags & 0x0200`) fires `ActivatedByListenable` once; the flag is cleared
    /// (`and 0xfffffdff`) [bin].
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

/// True when `p` lies on a drawn pixel of `sprite` (not the transparent key, not the shadow colour),
/// as `FUN_005b9e30(p, graphic, 0)` [bin].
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
            pending: None,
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

        // Armour handle requires is_armoured.
        let sys = dummy_target(TARGET_FLAG_ARMOUR_HANDLE);
        assert_eq!(sys.interact_kind(0, |_| false, false), None);
        assert_eq!(
            sys.interact_kind(0, |_| false, true),
            Some(TargetInteractKind::ArmourHandle)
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
