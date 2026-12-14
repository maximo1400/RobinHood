//! Script-side model of a mission: every object a script can name by index, with the state the
//! natives read and write. Built from a loaded [`Scene`]; no SDL, no VM.
//!
//! Index spaces (confirmed in Game.exe, see `notes/script-runtime.md`):
//! - actors (`GetActor`, #3): the script actor list `0x6c0f34`, filled in load order by
//!   `FUN_004d8460(actor, 1, 1)`: level FLIM elements, level TUPO patches, mission POUF patches, the
//!   BOYZ sub-chunks in file order (OILE, TOTO, BORG, BOOM), ZORG bonuses, SKRO scrolls, TING carts;
//!   then one entry per SCOT start point (`FUN_004c2720`).
//! - locations (`GetLocation`, #6): GULP script points, then GULP script sectors (`FUN_004fb8e0`).
//! - patches (`GetPatch`, #5): level `+0x40a4` (TUPO, then mission POUF **[I]**); gates (#4): level
//!   `+0x4084` (FARM doors **[I]**); paths (#9): RAIL.

use crate::formats::actors::ActorKind;
use crate::formats::level::{Point, point_in_poly};
use crate::formats::reader::Reader;
use crate::scene::{Scene, SpriteKind};
use std::collections::HashMap;

/// Handle tags (`handle >> 24`). Handles are `tag << 24 | index`, never 0 (0 = NULL).
pub mod tag {
    pub const ACTOR: u32 = 0x01;
    pub const GATE: u32 = 0x02;
    pub const PATCH: u32 = 0x03;
    pub const LOCATION: u32 = 0x04;
    pub const SOUND: u32 = 0x05;
    pub const BUILDING: u32 = 0x06;
    pub const PATH: u32 = 0x07;
    pub const REPULSOR: u32 = 0x08;
    pub const TEMP_LOCATION: u32 = 0x09;
}

pub fn handle(tag: u32, index: usize) -> u32 {
    (tag << 24) | (index as u32 & 0x00ff_ffff)
}

/// Index of `h` if it carries `tag`.
pub fn unhandle(h: u32, tag: u32) -> Option<usize> {
    (h != 0 && h >> 24 == tag).then_some((h & 0x00ff_ffff) as usize)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    /// Level FLIM element (background animation actor, `type & 3 == 1`).
    Element,
    /// TUPO/POUF patch animation.
    Patch,
    Civilian,
    /// TOTO extra player character.
    Pc,
    Soldier,
    /// BOOM target.
    Target,
    /// ZORG bonus pickup (object).
    Bonus,
    /// SKRO scroll (object, subtype 0xc).
    Scroll,
    /// TING cart.
    Cart,
    /// Player character on a SCOT start point.
    Hero,
}

impl EntityKind {
    pub fn is_character(self) -> bool {
        matches!(self, Self::Civilian | Self::Pc | Self::Soldier | Self::Hero)
    }
    pub fn is_pc(self) -> bool {
        matches!(self, Self::Pc | Self::Hero)
    }
    pub fn is_npc(self) -> bool {
        matches!(self, Self::Civilian | Self::Soldier)
    }
    pub fn is_object(self) -> bool {
        matches!(self, Self::Bonus | Self::Scroll | Self::Target)
    }
}

/// How an animation set by a script plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimMode {
    Loop,
    /// Play once, then return to standing.
    Once,
    /// Play once and hold the last frame.
    Freeze,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimState {
    pub id: u16,
    /// Tick at which the animation (re)started.
    pub start: u64,
    pub mode: AnimMode,
}

#[derive(Debug, Clone)]
pub struct Entity {
    pub kind: EntityKind,
    /// Script object name (`<name>_<8 hex id>`), if any.
    pub name: Option<String>,
    pub pos: (f32, f32),
    pub dir: u8,
    pub layer: u16,
    /// Index into `Scene::sprites` drawing this entity.
    pub sprite: Option<usize>,
    /// actor+0x12.
    pub active: bool,
    /// Removed from the map by `SetActorLocation(a, NULL)` (actor+0x88).
    pub removed: bool,
    pub invisible: bool,
    /// actor+8; `UnBlip` clears it.
    pub blipped: bool,
    pub dead: bool,
    pub ko: bool,
    pub tied: bool,
    pub ai_locked: bool,
    /// `LockAI`'s second argument (AI `+0x1c5`): events met while locked are kept for the unlock
    /// (`FUN_00410620`) instead of dropped. `RecordLockAI` pushes 0 (`0x48daac`) [bin].
    pub ai_lock_queues: bool,
    /// Script took over position/animation (patrol stand-in stops).
    pub scripted: bool,
    pub anim: Option<AnimState>,
    pub path: Option<u16>,
    pub walk_style: i32,
    pub post: Option<((f32, f32), u8)>,
    pub properties: HashMap<i32, i32>,
    pub custom: HashMap<i32, i32>,
    pub alert: i32,
    pub ai_state: i32,
    pub posture: i32,
    pub action_state: i32,
    pub attentive: bool,
    pub emoticon: Option<(i32, i32)>,
    pub minimap: i32,
    pub scroll_status: i32,
    pub building: Option<usize>,
    /// Building (`GetBuilding` index) whose interior the character's scene mover is in, having
    /// walked in through a door (`crate::nav::NavArea::building`); refreshed from the scene every
    /// tick, not saved. `IsActorInBuilding` (#98) reads the actor's area (`actor+0x50 → +0xe0`),
    /// which a door crossing and `PutActorInBuilding` both set (`0x577cf0`) **[bin]**.
    pub area_building: Option<usize>,
    pub subordinates: Vec<usize>,
    pub character_available: bool,
    /// Scripted straight-line move in progress (sequence `Record*Move*`).
    pub moving: Option<Movement>,
    /// Index inside its own kind: scroll `i` of `Scene::world.scrolls`, cart `i` of
    /// `Scene::world.carts` (the `engine+0x497c` index of `Record*MobileElement`), ZORG bonus `i`.
    pub slot: usize,
    /// ZORG bonus `kind` (object subtype at +0xb0 that `GetSpecialItem` #215 matches) **[I]**.
    pub subtype: u16,
    /// Profile class code of soldiers (`SDRD` rider, `SDSW` swordsman, ...).
    pub class_code: Option<String>,
    /// Character file / label of the drawing sprite (PC type of `GetPCType` #256).
    pub profile: Option<String>,
    /// Money the NPC carries (actor+0x4f0, taken by `ConfiscateMoney` #229).
    pub money: i32,
    /// Scroll (entity index) attached by `AttachScrollToNPC` (#233); dropped when the NPC goes down.
    pub carried_scroll: Option<usize>,
    /// Remark ids an NPC may not shout (`ForbidNPCRemark` #264, < 120).
    pub forbidden_remarks: Vec<i32>,
    /// `DeclareAsCombatTrainer` (#214, `FUN_00579160`, soldiers only): `+0x496` (invulnerable:
    /// `0x471e54` / `0x482203`) and `+0xa39` (`FUN_0047e1e0` returns at `0x47e263`: no sword-stance
    /// steps) **[bin]**; mirrored into `Scene::actions.invulnerable` by the runtime. Sherwood
    /// declares actor 21, the camp sparring soldier.
    pub combat_trainer: bool,
    /// `TransformHandleTargetToTakeTarget` (#247) toggled target+0x168 bits 0x404.
    pub take_target: bool,
    /// Allied soldier (BORG `ally`, merry men): not hostile to the heroes.
    pub ally: bool,
    /// Civilian on the sheriff's side (`Actor::sheriff_civilian`).
    pub sheriff_civilian: bool,
}

/// What happens when a scripted move arrives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Arrival {
    Stand,
    Face(u8),
    /// Enter the building whose door is near the target (hidden inside).
    EnterBuilding,
    /// Send a message (`RecordSeekActorMessage*`): target entity (None = StartUp), msg, args.
    Message(Option<usize>, i32, i32, i32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Movement {
    pub target: (f32, f32),
    /// Stop this far from the target (MoveNear / SeekActor).
    pub near: f32,
    /// Pixels per tick (walk 4, run 7: frame `extra` of the walk/run animations).
    pub speed: f32,
    pub anim: u16,
    pub arrival: Arrival,
    /// Handed to the hero's pathfinding mover (`Scene::order_move`); the scene moves it.
    pub delegated: bool,
}

impl Entity {
    fn new(kind: EntityKind, pos: (i32, i32)) -> Entity {
        Entity {
            kind,
            name: None,
            pos: (pos.0 as f32, pos.1 as f32),
            dir: 0,
            layer: 0,
            sprite: None,
            active: true,
            removed: false,
            invisible: false,
            blipped: false,
            dead: false,
            ko: false,
            tied: false,
            ai_locked: false,
            ai_lock_queues: false,
            scripted: false,
            anim: None,
            path: None,
            walk_style: 0,
            post: None,
            properties: HashMap::new(),
            custom: HashMap::new(),
            alert: 0,
            ai_state: 0,
            posture: 0,
            action_state: 0,
            attentive: false,
            emoticon: None,
            minimap: 0,
            scroll_status: 0,
            building: None,
            area_building: None,
            subordinates: Vec::new(),
            character_available: true,
            moving: None,
            slot: 0,
            subtype: 0,
            class_code: None,
            profile: None,
            money: 0,
            carried_scroll: None,
            forbidden_remarks: Vec::new(),
            combat_trainer: false,
            take_target: false,
            ally: false,
            sheriff_civilian: false,
        }
    }

    pub fn ipos(&self) -> (i32, i32) {
        (self.pos.0.round() as i32, self.pos.1.round() as i32)
    }

    /// `UnlockAI` (#135 / `RecordUnlockAI` #53): the AI owns the actor again, from where the script
    /// left it. Clears the engine-side `scripted` hold (set by scripted positions, turns and
    /// animations) unless a scripted move is still running (it finishes under script control).
    /// Without this, Debut's soldiers marched in by their `ProcessMessage(0)` sequences stayed
    /// frozen after `RecordUnlockAI` **[I]** (Game.exe has no such flag: the AI simply resumes).
    ///
    /// Characters keep `scripted` until [`super::runtime::ScriptRuntime`]'s `release_idle_npcs`,
    /// which runs after `apply` has pushed the scripted position into the sprite: a sequence that
    /// does `EnterGame` + `UnlockAI` in one tick (Tac03's reinforcements) must not hand the AI the
    /// sprite's stale off-map position **[eng]**.
    pub fn release_to_ai(&mut self) {
        if self.moving.is_none() {
            self.anim = None;
            if !matches!(self.kind, EntityKind::Soldier | EntityKind::Civilian | EntityKind::Pc | EntityKind::Hero) {
                self.scripted = false;
            }
        }
    }

    /// On the map and taking part in the game (for zones, counts, ...).
    pub fn present(&self) -> bool {
        self.active && !self.removed && self.building.is_none()
    }

    pub fn hs(&self) -> bool {
        self.dead || self.ko || self.tied
    }
}

#[derive(Debug, Clone)]
pub enum LocationKind {
    /// GULP script point.
    Point,
    /// GULP script sector (zone).
    Sector { poly: Vec<Point>, name: Option<String> },
}

#[derive(Debug, Clone)]
pub struct Location {
    pub pos: (f32, f32),
    /// Walk-area index from GULP (`-1` when absent, e.g. sectors).
    pub area: i16,
    pub layer: u16,
    pub kind: LocationKind,
}

impl Location {
    pub fn is_sector(&self) -> bool {
        matches!(self.kind, LocationKind::Sector { .. })
    }
    pub fn contains(&self, p: (f32, f32)) -> bool {
        match &self.kind {
            LocationKind::Sector { poly, .. } => point_in_poly(poly, p.0, p.1),
            LocationKind::Point => false,
        }
    }
    pub fn name(&self) -> Option<&str> {
        match &self.kind {
            LocationKind::Sector { name, .. } => name.as_deref(),
            LocationKind::Point => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Gate {
    /// Gate flags +0x8c, +0x8d, +0x8e, +0x8f (#182..#189).
    pub flags: [bool; 4],
    /// `SetDoorActivation` (#191, door+0x34): the door can be used (passable in the nav mesh) **[I]**.
    pub activation: bool,
}

impl Default for Gate {
    fn default() -> Gate {
        Gate { flags: [false; 4], activation: true }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PatchState {
    pub active: bool,
    pub anim_active: bool,
    pub flag_c: bool,
    /// Script actor index of the patch's animation.
    pub entity: Option<usize>,
}

/// One objective line (text id into the mission's objective list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Objective {
    pub text: i32,
    pub primary: bool,
    pub done: bool,
}

#[derive(Default)]
pub struct World {
    /// Static level identity, including standalone Sherwood without a campaign link.
    pub is_hq: bool,
    pub entities: Vec<Entity>,
    pub locations: Vec<Location>,
    /// Temporary locations from `GetActorLocation` / `ComputeLocationBetween`: `(pos, layer)`.
    pub temps: Vec<((f32, f32), u16)>,
    pub gates: Vec<Gate>,
    pub patches: Vec<PatchState>,
    /// Per patch: `flags[0] != 0`, so `ActivatePatch` on an active patch toggles it off
    /// (`0x550174`). Static level data, rebuilt on load.
    pub patch_repeatable: Vec<bool>,
    /// Per patch: `a1 != 0`, so `ActivatePatch` first plays group 149 and `IsPatchActive` only
    /// changes when it ends (`0x550186`, `FUN_004aa2f0`). Static level data, rebuilt on load.
    pub patch_animates: Vec<bool>,
    pub path_count: usize,
    pub building_count: usize,
    /// Indices of heroes (SCOT) then TOTO PCs: the PC list (`engine+0x493c`).
    pub pcs: Vec<usize>,
}

/// Script points/sectors, patches and every actor of `scene` in script index order.
impl World {
    pub fn from_scene(scene: &Scene) -> World {
        let m = &scene.mission;
        let lv = &scene.level;
        let mut entities = Vec::new();
        let mut used = vec![false; scene.sprites.len()];
        let mut bind = |kind: SpriteKind, pos: (i32, i32), label: Option<&str>| -> Option<usize> {
            let i = scene.sprites.iter().enumerate().position(|(i, s)| {
                !used[i] && s.kind == kind && s.pos == pos && label.is_none_or(|l| s.label == l)
            })?;
            used[i] = true;
            Some(i)
        };

        for e in &lv.elements {
            let mut en = Entity::new(EntityKind::Element, (e.x as i32, e.y as i32));
            en.sprite = bind(SpriteKind::Element, (e.x as i32, e.y as i32), Some(&e.object));
            entities.push(en);
        }
        let mut patches = Vec::new();
        let mut patch_repeatable = Vec::new();
        let mut patch_animates = Vec::new();
        for p in lv.patches.iter().chain(m.patches.iter()) {
            let e = &p.element;
            let mut en = Entity::new(EntityKind::Patch, (e.x as i32, e.y as i32));
            en.sprite = bind(SpriteKind::Patch, (e.x as i32, e.y as i32), Some(&e.object));
            // Every patch starts inactive (`0x54ec14`); flags[0] only marks it repeatable
            // (as `world::PatchSystem`).
            patch_repeatable.push(crate::world::patches::patch_repeatable(p));
            patch_animates.push(crate::world::patches::patch_animates(p));
            patches.push(PatchState {
                active: false,
                anim_active: true,
                flag_c: false,
                entity: Some(entities.len()),
            });
            entities.push(en);
        }
        // BOYZ sub-chunks in file order. `scene.actors` holds SCOT, TOTO, OILE, BORG, BOOM.
        let by_kind = |k: ActorKind| scene.actors.iter().filter(move |a| a.kind == k);
        let mut target_slot = 0usize;
        // BORG squads (`human +0x79c`, the list natives 218 / 219 change) by actor index.
        let mut soldiers = std::collections::HashMap::new();
        let mut squads = Vec::new();
        for c in &m.actor_chunks {
            let (ak, ek, sk) = match c.tag.as_str() {
                "OILE" => (ActorKind::Civilian, EntityKind::Civilian, SpriteKind::Actor),
                "TOTO" => (ActorKind::Pc, EntityKind::Pc, SpriteKind::Hero),
                "BORG" => (ActorKind::Soldier, EntityKind::Soldier, SpriteKind::Actor),
                "BOOM" => (ActorKind::Target, EntityKind::Target, SpriteKind::Target),
                _ => continue,
            };
            for a in by_kind(ak) {
                let pos = (a.x as i32, a.y as i32);
                let mut en = Entity::new(ek, pos);
                en.dir = a.facing;
                en.layer = a.layer;
                en.name = a.script.clone();
                en.path = a.path;
                en.class_code = a.class_code.clone();
                en.ally = a.ally;
                en.sheriff_civilian = a.sheriff_civilian;
                en.blipped = !lv.forest && (ek == EntityKind::Civilian || (ek == EntityKind::Soldier && !en.ally));
                en.money = a.wealth as i32;
                en.profile = a.rhs.clone();
                if ek == EntityKind::Target {
                    en.slot = target_slot;
                    target_slot += 1;
                    en.sprite = bind(sk, pos, a.object.as_deref()).or_else(|| bind(sk, pos, None));
                } else if ek == EntityKind::Pc {
                    // TOTO PCs are hero sprites labelled `<rhs> (<class>)` (`Scene::load`); the label
                    // keeps a SCOT hero standing on the same spot from being taken.
                    let label = a.rhs.as_deref().map(|r| format!("{r} ({})", a.class_code.as_deref().unwrap_or("toto")));
                    en.sprite = bind(sk, pos, label.as_deref());
                } else {
                    en.sprite = bind(sk, pos, None);
                }
                if ek == EntityKind::Soldier {
                    soldiers.insert(a.index, entities.len());
                    squads.push((entities.len(), &a.squad));
                }
                entities.push(en);
            }
        }
        for (e, squad) in squads {
            entities[e].subordinates = squad.iter().filter_map(|&k| soldiers.get(&usize::from(k)).copied()).collect();
        }
        for (k, b) in m.bonuses.iter().enumerate() {
            let pos = (b.x as i32, b.y as i32);
            let mut en = Entity::new(EntityKind::Bonus, pos);
            en.dir = (b.dir & 15) as u8;
            en.layer = b.layer;
            en.slot = k;
            en.subtype = crate::world::bonus_subtype(b.kind);
            en.sprite = bind(SpriteKind::Bonus, pos, None);
            entities.push(en);
        }
        if let Some(c) = m.raw.iter().find(|c| c.tag == "SKRO") {
            entities.extend(parse_scrolls(&c.data).into_iter().enumerate().map(|(k, mut e)| {
                e.slot = k;
                e
            }));
        }
        if let Some(c) = m.raw.iter().find(|c| c.tag == "TING") {
            let n = Reader::new(&c.data).u16().unwrap_or(0) as usize;
            entities.extend((0..n).map(|k| {
                let pos = scene.world.carts.carts.get(k).map_or((0, 0), |c| (c.pos.0 as i32, c.pos.1 as i32));
                let mut e = Entity::new(EntityKind::Cart, pos);
                e.slot = k;
                e
            }));
        }
        let mut pcs = Vec::new();
        for h in &m.heroes {
            let pos = (h.x as i32, h.y as i32);
            let mut en = Entity::new(EntityKind::Hero, pos);
            en.dir = (h.dir & 15) as u8;
            en.layer = h.layer;
            en.name = h.name.clone();
            en.blipped = false;
            en.sprite = bind(SpriteKind::Hero, pos, None);
            en.profile = en.sprite.map(|s| scene.sprites[s].label.clone());
            pcs.push(entities.len());
            entities.push(en);
        }
        pcs.extend(entities.iter().enumerate().filter(|(_, e)| e.kind == EntityKind::Pc).map(|(i, _)| i));

        let mut locations: Vec<Location> = m
            .script_points
            .iter()
            .map(|&(p, area, layer)| Location { pos: (p.0 as f32, p.1 as f32), area, layer, kind: LocationKind::Point })
            .collect();
        for s in &m.script_sectors {
            let n = s.poly.len().max(1) as f32;
            let c = s.poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 as f32 / n, a.1 + p.1 as f32 / n));
            locations.push(Location {
                pos: c,
                area: -1,
                layer: s.layer,
                kind: LocationKind::Sector { poly: s.poly.clone(), name: s.name.clone() },
            });
        }
        let mut gates: Vec<Gate> = lv
            .buildings
            .iter()
            .flat_map(|b| &b.doors)
            .enumerate()
            .map(|(gi, d)| Gate {
                flags: d.flags,
                activation: scene.is_gate_open(gi),
            })
            .collect();
        if gates.is_empty() {
            gates.push(Gate::default());
        }
        World {
            is_hq: scene.mission_name.eq_ignore_ascii_case(crate::campaign::HQ_FILE),
            entities,
            locations,
            temps: Vec::new(),
            gates,
            patches,
            patch_repeatable,
            patch_animates,
            path_count: m.paths.len(),
            building_count: lv.buildings.len(),
            pcs,
        }
    }

    pub fn entity(&self, h: u32) -> Option<&Entity> {
        self.entities.get(unhandle(h, tag::ACTOR)?)
    }
    pub fn entity_mut(&mut self, h: u32) -> Option<&mut Entity> {
        self.entities.get_mut(unhandle(h, tag::ACTOR)?)
    }

    /// Map position of a location handle (script point, sector centre or temporary location).
    pub fn location_pos(&self, h: u32) -> Option<(f32, f32)> {
        self.location_pos_area_layer(h).map(|(pos, _, _)| pos)
    }

    /// Map position, walk-area hint (`-1` if none) and layer of a location handle.
    pub fn location_pos_area_layer(&self, h: u32) -> Option<((f32, f32), i16, u16)> {
        if let Some(i) = unhandle(h, tag::LOCATION) {
            return self.locations.get(i).map(|l| (l.pos, l.area, l.layer));
        }
        self.temps.get(unhandle(h, tag::TEMP_LOCATION)?).map(|&(pos, layer)| (pos, -1, layer))
    }

    pub fn sector(&self, h: u32) -> Option<&Location> {
        self.locations.get(unhandle(h, tag::LOCATION)?).filter(|l| l.is_sector())
    }

    pub fn temp_location(&mut self, p: (f32, f32), layer: u16) -> u32 {
        self.temps.push((p, layer));
        handle(tag::TEMP_LOCATION, self.temps.len() - 1)
    }

    /// Entity index of scroll `slot` / cart `slot` (`kind` = Scroll or Cart).
    pub fn slot_entity(&self, kind: EntityKind, slot: usize) -> Option<usize> {
        self.entities.iter().position(|e| e.kind == kind && e.slot == slot)
    }

    /// Entity index drawn by scene sprite `sprite`.
    pub fn entity_of_sprite(&self, sprite: usize) -> Option<usize> {
        self.entities.iter().position(|e| e.sprite == Some(sprite))
    }

    /// Entity index whose script name is `name`.
    pub fn entity_by_name(&self, name: &str) -> Option<usize> {
        self.entities.iter().position(|e| e.name.as_deref() == Some(name))
    }
}

/// SKRO records (`notes/levels.md`).
fn parse_scrolls(data: &[u8]) -> Vec<Entity> {
    let mut r = Reader::new(data);
    let mut out = Vec::new();
    let res: anyhow::Result<()> = (|| {
        for _ in 0..r.u16()? {
            let (x, y) = (r.s16()?, r.s16()?);
            let dir = r.u32()?;
            r.u32()?; // action
            r.s16()?; // sight area
            r.s16()?; // area
            let layer = r.u16()?;
            r.skip(3 + 1)?;
            // `FUN_004ba030`: a non-zero flag byte starts the scroll revealed (`FUN_004ba7a0(1)`) [bin].
            let shown = r.u8()? != 0;
            let name = if r.u8()? != 0 { Some(r.str16()?) } else { None };
            let mut e = Entity::new(EntityKind::Scroll, (x as i32, y as i32));
            (e.dir, e.layer, e.name) = ((dir & 15) as u8, layer, name);
            e.scroll_status = i32::from(shown);
            out.push(e);
        }
        Ok(())
    })();
    if let Err(e) = res {
        eprintln!("warning: SKRO: {e:#}");
    }
    out
}
