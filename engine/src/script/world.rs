//! Script-side model of a mission: every object a script can name by index, with the state the
//! natives read and write.
//!
//! Index spaces (confirmed in Game.exe, see `notes/script-runtime.md`):
//! - actors (`GetActor`, #3): the script actor list `0x6c0f34`, filled in load order by
//!   `FUN_004d8460(actor, 1, 1)`: level FLIM elements, level TUPO patches, mission POUF patches, the
//!   BOYZ sub-chunks in file order (OILE, TOTO, BORG, BOOM), ZORG bonuses, SKRO scrolls, TING carts;
//!   then one entry per SCOT start point (`FUN_004c2720`).
//! - locations (`GetLocation`, #6): GULP script points, then GULP script sectors (`FUN_004fb8e0`).
//! - patches (`GetPatch`, #5): level `+0x40a4` (TUPO, then mission POUF) [bin]; gates (#4): level
//!   `+0x4084` (FARM doors); paths (#9): RAIL.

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EntityKind {
    /// Level FLIM element (background animation actor, `type & 3 == 1`).
    #[default]
    Element,
    /// TUPO/POUF patch animation.
    Patch,
    /// OILE.
    Civilian,
    /// TOTO extra player character.
    Pc,
    /// BORG.
    Soldier,
    /// BOOM.
    Target,
    /// ZORG bonus pickup (object).
    Bonus,
    /// SKRO (object, subtype 0xc).
    Scroll,
    /// TING.
    Cart,
    /// Player character on a SCOT start point.
    Hero,
}

impl EntityKind {
    pub fn is_character(self) -> bool {
        self.is_pc() || self.is_npc()
    }
    pub fn is_pc(self) -> bool {
        matches!(self, Self::Pc | Self::Hero)
    }
    pub fn is_npc(self) -> bool {
        matches!(self, Self::Civilian | Self::Soldier)
    }
    pub fn is_anim(self) -> bool {
        matches!(self, Self::Element | Self::Patch)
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

#[derive(Debug, Clone, Default)]
pub struct Entity {
    pub kind: EntityKind,
    /// Script object name (`<name>_<8 hex id>`).
    pub name: Option<String>,
    pub pos: (f32, f32),
    pub dir: u8,
    pub layer: u16,
    /// Index into `Scene::sprites`.
    pub sprite: Option<usize>,
    /// actor+0x12.
    pub active: bool,
    /// Off the map by `SetActorLocation(a, NULL)` (actor+0x88).
    pub removed: bool,
    pub invisible: bool,
    /// actor+8.
    pub blipped: bool,
    /// Static placement data, restored from the level even for actors without a sprite.
    pub placed_dead: bool,
    pub dead: bool,
    pub ko: bool,
    pub tied: bool,
    pub ai_locked: bool,
    /// `LockAI`'s second argument (AI `+0x1c5`): events met while locked are kept for the unlock
    /// (`FUN_00410620`) instead of dropped. `RecordLockAI` pushes 0 (`0x48daac`) [bin].
    pub ai_lock_queues: bool,
    /// The script took over position/animation.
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
    /// Building whose interior the scene mover walked into (`crate::nav::NavArea::building`), refreshed
    /// every tick, not saved: #98 reads the actor's area (`actor+0x50 → +0xe0`), which a door
    /// crossing and `PutActorInBuilding` both set (`0x577cf0`) **[bin]**.
    pub area_building: Option<usize>,
    pub subordinates: Vec<usize>,
    pub character_available: bool,
    /// Scripted move in progress.
    pub moving: Option<Movement>,
    /// Facing he turns to, a sixteenth per tick.
    pub turn_to: Option<u8>,
    /// Index inside its own kind: scrolls and carts (`engine+0x497c`) of `Scene::world`, bonuses, targets.
    pub slot: usize,
    /// Bonus `kind` (+0xb0) that #215 matches: `0x1a + i` (`0x57a950`) [bin].
    pub subtype: u16,
    /// Profile class code of soldiers (`SDRD` rider, `SDSW` swordsman, ...).
    pub class_code: Option<String>,
    /// Character file / label of the drawing sprite.
    pub profile: Option<String>,
    /// Money the NPC carries (actor+0x4f0).
    pub money: i32,
    /// Scroll entity attached by #233; dropped when the NPC goes down.
    pub carried_scroll: Option<usize>,
    /// #264.
    pub forbidden_remarks: Vec<i32>,
    /// #214 (`FUN_00579160`): `+0x496` (invulnerable: `0x471e54` / `0x482203`) and `+0xa39` (no
    /// sword-stance steps, `0x47e263`) **[bin]**; Sherwood's sparring soldier, actor 21.
    pub combat_trainer: bool,
    /// #247 toggled target+0x168 bits 0x404.
    pub take_target: bool,
    /// Allied soldier (BORG `ally`).
    pub ally: bool,
    /// Civilian on the sheriff's side.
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
    /// Straight line, never handed to the pathfinding (`RecordEnterGame`).
    pub direct: bool,
    /// Styles 2 / 3: a player's order waits for the arrival (class 6, `0x57430e`).
    pub protected: bool,
}

impl Entity {
    fn new(kind: EntityKind, pos: (i32, i32)) -> Entity {
        let pos = (pos.0 as f32, pos.1 as f32);
        Entity { kind, pos, active: true, character_available: true, ..Default::default() }
    }

    pub fn ipos(&self) -> (i32, i32) {
        (self.pos.0.round() as i32, self.pos.1.round() as i32)
    }

    /// `UnlockAI`: the AI owns the actor again, unless a scripted move still runs (order 0x14 queued, `0x418bfb`) [bin]. Characters
    /// keep `scripted` until `ScriptRuntime::release_idle_npcs`, after `apply` pushed the scripted position
    /// into the sprite: Tac03's reinforcements do `EnterGame` + `UnlockAI` in one tick **[eng]**.
    pub fn release_to_ai(&mut self) {
        if self.moving.is_none() && self.turn_to.is_none() {
            self.anim = None;
            self.scripted &= self.kind.is_character();
        }
    }

    /// Turns towards `p`; false when already there.
    pub fn face(&mut self, p: (f32, f32)) -> bool {
        let (dx, dy) = (p.0 - self.pos.0, p.1 - self.pos.1);
        let turn = dx != 0.0 || dy != 0.0;
        if turn {
            self.dir = crate::anim::dir_from_vector(dx, dy);
        }
        turn
    }

    /// On the map and taking part in the game.
    pub fn present(&self) -> bool {
        self.active && !self.removed && self.building.is_none()
    }

    /// `hors service`: dead, knocked out or tied.
    pub fn hs(&self) -> bool {
        self.dead || self.ko || self.tied
    }

    /// `campaign::PC_PROFILES` index of the profile.
    pub fn pc_index(&self) -> Option<u32> {
        crate::campaign::pc_index(self.profile.as_deref()?)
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
        matches!(&self.kind, LocationKind::Sector { poly, .. } if point_in_poly(poly, p.0, p.1))
    }
    /// Inside the sector's outline and on its layer.
    pub fn holds(&self, layer: u16, p: (f32, f32)) -> bool {
        self.layer == layer && self.contains(p)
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
    /// #191 (door+0x34): the door can be used [bin].
    pub activation: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PatchState {
    pub active: bool,
    pub anim_active: bool,
    pub flag_c: bool,
    /// The patch's animation.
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
    /// Sherwood, with or without a campaign.
    pub is_hq: bool,
    pub entities: Vec<Entity>,
    pub locations: Vec<Location>,
    /// Temporary locations from #95 / #213: `(pos, layer)`.
    pub temps: Vec<((f32, f32), u16)>,
    pub gates: Vec<Gate>,
    pub patches: Vec<PatchState>,
    /// Per patch: `flags[0] != 0`, `ActivatePatch` on an active patch toggles it off (`0x550174`).
    pub patch_repeatable: Vec<bool>,
    /// Per patch: `a1 != 0`, `ActivatePatch` first plays group 149 (`0x550186`, `FUN_004aa2f0`).
    pub patch_animates: Vec<bool>,
    pub path_count: usize,
    pub building_count: usize,
    /// Indices of heroes (SCOT) then TOTO PCs: the PC list (`engine+0x493c`).
    pub pcs: Vec<usize>,
}

impl World {
    /// Script points/sectors, patches and every actor of `scene` in script index order.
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

        let mut patches = Vec::new();
        let level_elements = lv.elements.iter().map(|e| (e, EntityKind::Element, SpriteKind::Element));
        let all_patches: Vec<_> = lv.patches.iter().chain(&m.patches).collect();
        let patch_elements = all_patches.iter().map(|p| (&p.element, EntityKind::Patch, SpriteKind::Patch));
        for (e, kind, sprite_kind) in level_elements.chain(patch_elements) {
            let pos = (e.x as i32, e.y as i32);
            if kind == EntityKind::Patch {
                // Every patch starts inactive (`0x54ec14`).
                patches.push(PatchState { active: false, anim_active: true, flag_c: false, entity: Some(entities.len()) });
            }
            entities.push(Entity { sprite: bind(sprite_kind, pos, Some(&e.object)), ..Entity::new(kind, pos) });
        }
        // BOYZ sub-chunks in file order. `scene.actors` holds SCOT, TOTO, OILE, BORG, BOOM.
        // BORG squads (`human +0x79c`, changed by #218 / #219) by actor index.
        let mut soldiers = HashMap::new();
        let mut squads = Vec::new();
        for c in &m.actor_chunks {
            let (actor_kind, kind, sprite_kind) = match c.tag.as_str() {
                "OILE" => (ActorKind::Civilian, EntityKind::Civilian, SpriteKind::Actor),
                "TOTO" => (ActorKind::Pc, EntityKind::Pc, SpriteKind::Hero),
                "BORG" => (ActorKind::Soldier, EntityKind::Soldier, SpriteKind::Actor),
                "BOOM" => (ActorKind::Target, EntityKind::Target, SpriteKind::Target),
                _ => continue,
            };
            for (slot, a) in scene.actors.iter().filter(|a| a.kind == actor_kind).enumerate() {
                let pos = (a.x as i32, a.y as i32);
                // TOTO PCs are hero sprites labelled `<rhs> (<class>)` (`Scene::load`): a SCOT hero may stand
                // on the same spot.
                let label = match kind {
                    EntityKind::Target => a.object.clone(),
                    EntityKind::Pc => {
                        a.rhs.as_deref().map(|r| format!("{r} ({})", a.class_code.as_deref().unwrap_or("toto")))
                    }
                    _ => None,
                };
                let mut sprite = bind(sprite_kind, pos, label.as_deref());
                if kind == EntityKind::Target && sprite.is_none() {
                    sprite = bind(sprite_kind, pos, None);
                }
                if kind == EntityKind::Soldier {
                    soldiers.insert(a.index, entities.len());
                    squads.push((entities.len(), &a.squad));
                }
                entities.push(Entity {
                    dir: a.facing,
                    layer: a.layer,
                    name: a.script.clone(),
                    path: a.path,
                    class_code: a.class_code.clone(),
                    ally: a.ally,
                    placed_dead: a.placed_dead(),
                    dead: a.placed_dead(),
                    sheriff_civilian: a.sheriff_civilian,
                    blipped: !lv.forest && kind.is_npc() && (kind == EntityKind::Civilian || !a.ally),
                    money: a.wealth as i32,
                    profile: a.rhs.clone(),
                    slot: if kind == EntityKind::Target { slot } else { 0 },
                    sprite,
                    ..Entity::new(kind, pos)
                });
            }
        }
        for (e, squad) in squads {
            entities[e].subordinates = squad.iter().filter_map(|&k| soldiers.get(&usize::from(k)).copied()).collect();
        }
        for (slot, b) in m.bonuses.iter().enumerate() {
            let pos = (b.x as i32, b.y as i32);
            entities.push(Entity {
                dir: (b.dir & 15) as u8,
                layer: b.layer,
                slot,
                subtype: crate::world::bonus_subtype(b.kind),
                sprite: bind(SpriteKind::Bonus, pos, None),
                ..Entity::new(EntityKind::Bonus, pos)
            });
        }
        let chunk = |tag: &str| m.raw.iter().find(|c| c.tag == tag);
        if let Some(c) = chunk("SKRO")
            && let Err(e) = read_scrolls(&c.data, &mut entities)
        {
            eprintln!("warning: SKRO: {e:#}");
        }
        if let Some(c) = chunk("TING") {
            for slot in 0..Reader::new(&c.data).u16().unwrap_or(0).into() {
                let cart = scene.world.carts.carts.get(slot);
                let pos = cart.map_or((0, 0), |c| (c.pos.0 as i32, c.pos.1 as i32));
                entities.push(Entity { slot, ..Entity::new(EntityKind::Cart, pos) });
            }
        }
        let first_hero = entities.len();
        for (h, point) in m.heroes.iter().zip(0..) {
            let pos = (h.x as i32, h.y as i32);
            let sprite = scene.hero_at_start(point);
            entities.push(Entity {
                dir: (h.dir & 15) as u8,
                layer: h.layer,
                name: h.name.clone(),
                profile: sprite.map(|s| scene.sprites[s].label.clone()),
                sprite,
                ..Entity::new(EntityKind::Hero, pos)
            });
        }
        let toto = (0..first_hero).filter(|&i| entities[i].kind == EntityKind::Pc);
        let pcs = (first_hero..entities.len()).chain(toto).collect();

        let points = m.script_points.iter().map(|&(p, area, layer)| {
            Location { pos: (p.0 as f32, p.1 as f32), area, layer, kind: LocationKind::Point }
        });
        let sectors = m.script_sectors.iter().map(|s| {
            let n = s.poly.len().max(1) as f32;
            let pos = s.poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 as f32 / n, a.1 + p.1 as f32 / n));
            let kind = LocationKind::Sector { poly: s.poly.clone(), name: s.name.clone() };
            Location { pos, area: -1, layer: s.layer, kind }
        });
        let doors = lv.buildings.iter().flat_map(|b| &b.doors).enumerate();
        let mut gates: Vec<Gate> =
            doors.map(|(i, d)| Gate { flags: d.flags, activation: scene.is_gate_open(i) }).collect();
        if gates.is_empty() {
            gates.push(Gate { flags: [false; 4], activation: true });
        }
        World {
            is_hq: scene.mission_name.eq_ignore_ascii_case(crate::campaign::HQ_FILE),
            entities,
            locations: points.chain(sectors).collect(),
            temps: Vec::new(),
            gates,
            patches,
            patch_repeatable: all_patches.iter().map(|p| crate::world::patches::patch_repeatable(p)).collect(),
            patch_animates: all_patches.iter().map(|p| crate::world::patches::patch_animates(p)).collect(),
            path_count: m.paths.len(),
            building_count: lv.buildings.len(),
            pcs,
        }
    }

    /// A PC who joins the running mission is last of all actors and PCs.
    pub(crate) fn add_hero(&mut self, scene: &Scene, sprite: usize) -> usize {
        let s = &scene.sprites[sprite];
        let e = self.entities.len();
        let (dir, layer) = s.motion.as_deref().map_or((0, 0), |m| (m.dir, m.layer));
        let profile = Some(s.label.clone());
        self.entities.push(Entity { dir, layer, profile, sprite: Some(sprite), ..Entity::new(EntityKind::Hero, s.pos) });
        self.pcs.push(e);
        e
    }

    pub fn entity(&self, h: u32) -> Option<&Entity> {
        self.entities.get(unhandle(h, tag::ACTOR)?)
    }
    pub fn entity_mut(&mut self, h: u32) -> Option<&mut Entity> {
        self.entities.get_mut(unhandle(h, tag::ACTOR)?)
    }

    /// Position of a script point, sector centre or temporary location.
    pub fn location_pos(&self, h: u32) -> Option<(f32, f32)> {
        self.location_pos_area_layer(h).map(|(pos, _, _)| pos)
    }

    /// Position, walk area (`-1` = none) and layer.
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

    pub fn slot_entity(&self, kind: EntityKind, slot: usize) -> Option<usize> {
        self.entities.iter().position(|e| e.kind == kind && e.slot == slot)
    }

    pub fn entity_of_sprite(&self, sprite: usize) -> Option<usize> {
        self.entities.iter().position(|e| e.sprite == Some(sprite))
    }

    pub fn entity_by_name(&self, name: &str) -> Option<usize> {
        self.entities.iter().position(|e| e.name.as_deref() == Some(name))
    }
}

/// SKRO records (`notes/levels.md`).
fn read_scrolls(data: &[u8], out: &mut Vec<Entity>) -> anyhow::Result<()> {
    let mut r = Reader::new(data);
    for slot in 0..r.u16()?.into() {
        let pos = (r.s16()? as i32, r.s16()? as i32);
        let dir = (r.u32()? & 15) as u8;
        r.skip(8)?; // action, sight area, area
        let layer = r.u16()?;
        r.skip(4)?;
        // Non-zero: the scroll starts revealed (`FUN_004ba030` → `FUN_004ba7a0(1)`) [bin].
        let scroll_status = i32::from(r.u8()? != 0);
        let name = if r.u8()? != 0 { Some(r.str16()?) } else { None };
        out.push(Entity { slot, dir, layer, name, scroll_status, ..Entity::new(EntityKind::Scroll, pos) });
    }
    Ok(())
}
