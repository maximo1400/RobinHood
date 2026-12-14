//! A loaded mission turned into drawable, animated sprites (no SDL here).

use crate::anim::{self, AnimTable, Route, Stride};
use crate::formats::actors::{Actor, ActorKind, parse_actors};
use crate::formats::backdrop::{Image565, read_backdrop};
use crate::formats::level::{Element, Level};
use crate::formats::mission::Mission;
use crate::formats::profile::Profiles;
use crate::formats::rhs::{Rhs, RhsGroup, RhsObject};
use crate::gamedata::GameData;
use crate::nav::NavMesh;
use crate::orders::Mover;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

/// Length of one game/animation tick in seconds: 40 ms (Game.exe frame limiter, see `anim`).
pub const TICK_SECONDS: f64 = anim::TICK_MS as f64 / 1000.0;
/// Extra map-space margin around a rendered sprite, to make its visible bounds forgiving to click.
pub const PICK_TOLERANCE: f32 = 5.0;

/// Smallest on-screen pick radius of a character when zoomed out **[eng]**: within this many
/// window pixels of its body line (feet → head) a character is picked even off its pixels.
pub const PICK_CHARACTER_PX: f32 = 24.0;
/// Smallest on-screen pick radius of a scroll, bonus, interactive target or door **[eng]**
/// (around the centre of its drawn frame / outline).
pub const PICK_ITEM_PX: f32 = 20.0;
/// At this zoom and above, picks are exactly the drawn sprites (no slack; playtest: hitboxes
/// must match the sprites).
pub const PICK_EXACT_ZOOM: f32 = 1.0;
/// At this zoom and below, the full minimum pick radii apply; in between they grow linearly.
pub const PICK_FULL_SLACK_ZOOM: f32 = 0.75;

/// Zoom-dependent extra pick reach for clicks and the context cursor **[eng]**
/// ([`Scene::set_pick_zoom`], `game::near_pick`): far zoom shrinks sprites to a few pixels, so
/// small things get a minimum on-screen pick size. Map-space radii; zero = exact picks only.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PickSlack {
    /// Radius around a character's body line.
    pub character: f32,
    /// Radius around the centre of an item / object.
    pub item: f32,
}

impl PickSlack {
    /// Slack for camera `zoom`: none at [`PICK_EXACT_ZOOM`] and above, the full
    /// [`PICK_CHARACTER_PX`] / [`PICK_ITEM_PX`] on screen from [`PICK_FULL_SLACK_ZOOM`] down.
    pub fn for_zoom(zoom: f32) -> PickSlack {
        let z = zoom.max(0.05);
        let ramp = ((PICK_EXACT_ZOOM - z) / (PICK_EXACT_ZOOM - PICK_FULL_SLACK_ZOOM)).clamp(0.0, 1.0);
        PickSlack { character: PICK_CHARACTER_PX * ramp / z, item: PICK_ITEM_PX * ramp / z }
    }

    pub fn is_exact(&self) -> bool {
        self.character <= 0.0 && self.item <= 0.0
    }
}

/// Map rectangle `(x, y, w, h)` of `sprite`'s frame at `tick` (as the renderer places it).
pub fn sprite_rect_at(sprite: &Sprite, frame_sizes: &[(u16, u16)], tick: u64) -> Option<(f32, f32, f32, f32)> {
    let pl = sprite.placement_at(tick)?;
    let &(w, h) = frame_sizes.get(pl.bank_frame as usize)?;
    Some((pl.x as f32, pl.y as f32, w as f32, h as f32))
}

/// Distance from `p` to the centre of `sprite`'s frame at `tick`.
pub fn sprite_centre_distance(sprite: &Sprite, frame_sizes: &[(u16, u16)], p: (f32, f32), tick: u64) -> Option<f32> {
    let (x, y, w, h) = sprite_rect_at(sprite, frame_sizes, tick)?;
    Some((p.0 - (x + w / 2.0)).hypot(p.1 - (y + h / 2.0)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteKind {
    /// FLIM element: frame top-left = element pos + frame offset (anchor not applied).
    Element,
    /// TUPO/POUF background patch, placed like an element.
    Patch,
    /// Character: the object's anchor (feet, usually 150,150 on a 300×300 canvas) sits at pos.
    Hero,
    /// Other character actor (TOTO PC, OILE civilian, BORG soldier), placed like a hero.
    Actor,
    /// BOOM target/prop: anchored like a character (pos - anchor), whether its .rhs is in Characters/ or
    /// Animations/<mode>/ (`chariot05` wreck, drawbridge mechanisms) **[obs, visual]**.
    Target,
    /// SKRO scroll (`Characters/BONUS_parchment.rhs`), anchored like a character.
    Scroll,
    /// ZORG bonus pickup (`Characters/BONUS_*.rhs` or `RELIC_*.rhs`).
    Bonus,
    /// TING mobile cart (`Animations/<mode>/chariot*.rhs`), placed relative to cart position.
    Cart,
}

/// One placed, animated sprite.
#[derive(Clone)]
pub struct Sprite {
    pub kind: SpriteKind,
    pub label: String,
    pub rhs: Rc<Rhs>,
    pub object: usize,
    pub group: usize,
    /// Map position from the level/mission data.
    pub pos: (i32, i32),
    /// Map position of the object canvas origin (pos, or pos − anchor for characters).
    pub origin: (i32, i32),
    /// Depth-sort key (map y of the sprite's ground line); smaller is drawn first.
    pub sort_y: i32,
    /// Animation id the sprite plays (`group` is its facing-`dir` group).
    pub anim: u16,
    /// Patrol movement along a mission path (characters only).
    pub walk: Option<Rc<Walk>>,
    /// Not drawn (script: deactivated, removed or invisible).
    pub hidden: bool,
    /// Tick at which the current animation started (script-set animations; 0 = map clock).
    pub anim_start: u64,
    /// Hold the last frame once the animation has played (script `PlayAnimFreeze`).
    pub anim_hold: bool,
    /// Player-ordered movement (heroes only; see `orders`). While it moves it drives position,
    /// facing and frame; when idle the sprite fields above are kept in sync with it.
    pub motion: Option<Box<Mover>>,
}

/// A character walking a mission path in the walk animation.
pub struct Walk {
    pub route: Route,
    pub stride: Stride,
    pub table: AnimTable,
    /// Ticks of head start, so that walkers on the same path do not move in lockstep.
    pub offset: u64,
}

/// Where a walking sprite is at a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkState {
    pub pos: (i32, i32),
    pub dir: u8,
    pub group: usize,
}

/// A bank frame placed on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub bank_frame: u32,
    pub x: i32,
    pub y: i32,
}

impl Sprite {
    pub fn object(&self) -> &RhsObject {
        &self.rhs.objects[self.object]
    }
    pub fn group(&self) -> &RhsGroup {
        &self.object().groups[self.group]
    }
    /// Position, facing and group of a walking sprite at `tick`.
    pub fn walk_state(&self, tick: u64) -> Option<WalkState> {
        if let Some(m) = self.motion.as_deref() {
            return m.is_moving().then_some(WalkState {
                pos: m.feet(),
                dir: m.dir,
                group: m.group,
            });
        }
        let w = self.walk.as_ref()?;
        let t = tick + w.offset;
        let (pos, dir) = w.route.at(w.stride.distance_at(t));
        let group = w.table.group(self.object(), self.anim, dir)?;
        Some(WalkState { pos, dir, group })
    }

    /// Depth-sort key at `tick` (walkers sort by their current feet).
    pub fn sort_y_at(&self, tick: u64) -> i32 {
        self.walk_state(tick).map_or(self.sort_y, |w| w.pos.1)
    }

    pub fn placement_at(&self, tick: u64) -> Option<Placement> {
        if let Some(m) = self.motion.as_deref().filter(|m| m.is_moving()) {
            let a = self.object().anchor;
            let g = self.object().groups.get(m.group)?;
            let f = g
                .frames
                .get(m.frame.min(g.frames.len().saturating_sub(1)))?;
            let (x, y) = m.feet();
            return Some(Placement {
                bank_frame: f.bank_frame,
                x: x - a.0 as i32 + f.x as i32,
                y: y - a.1 as i32 + f.y as i32,
            });
        }
        let (group, origin, t) = match self.walk_state(tick) {
            Some(w) => {
                let a = self.object().anchor;
                let t = tick + self.walk.as_ref().map_or(0, |w| w.offset);
                (
                    &self.object().groups[w.group],
                    (w.pos.0 - a.0 as i32, w.pos.1 - a.1 as i32),
                    t,
                )
            }
            None => (
                self.group(),
                self.origin,
                tick.saturating_sub(self.anim_start),
            ),
        };
        let fi = if self.anim_hold && t >= anim::group_ticks(group) {
            group.frames.len().checked_sub(1)?
        } else {
            anim::frame_index_at(group, t)?
        };
        let f = &group.frames[fi];
        Some(Placement {
            bank_frame: f.bank_frame,
            x: origin.0 + f.x as i32,
            y: origin.1 + f.y as i32,
        })
    }

    /// Map position of the object canvas origin (feet − anchor, lift included) and the group drawn at `tick`.
    pub fn canvas_at(&self, tick: u64) -> Option<((i32, i32), &RhsGroup)> {
        let a = self.object().anchor;
        if let Some(m) = self.motion.as_deref().filter(|m| m.is_moving()) {
            let (x, y) = m.feet();
            return Some(((x - a.0 as i32, y - a.1 as i32), self.object().groups.get(m.group)?));
        }
        match self.walk_state(tick) {
            Some(w) => Some(((w.pos.0 - a.0 as i32, w.pos.1 - a.1 as i32), self.object().groups.get(w.group)?)),
            None => Some((self.origin, self.object().groups.get(self.group)?)),
        }
    }

    /// Head point on the map (screen-space y, i.e. world y − z) at `tick` (`FUN_00478e50` →
    /// `FUN_00478c20`) [bin]. The game's head point is the 3-D feet `(x, y, z)` raised by the
    /// posture (`sprite+0x8c`): standing `z + 45` (`z + 60` instead for a rider, vfunc `+0xf4`, `rider`),
    /// crouched (8/10/0x14/0x16) `z + 25`, posture 0x10 `z + 85`. Lying (3/0x11/0x12) it is the
    /// canvas origin `sprite+0x1c` plus the current `.rhs` group `point` (in-memory group `+8`,
    /// `FUN_005bdd30`; read by `FUN_005bfef0`) with `z + 5` added to both y and z, so on screen it
    /// is exactly canvas origin + point: the head lies 24 px (x) / 11 px (y) from the feet, opposite
    /// the facing (e.g. `Guard A00` anim 48) [bin + data]. Groups whose point is `(0,0)` (no
    /// point authored) fall back to the feet − 5 [inf].
    pub fn head_point_at(&self, tick: u64, lying: bool, crouched: bool, rider: bool) -> Option<(f32, f32)> {
        let (o, g) = self.canvas_at(tick)?;
        let a = self.object().anchor;
        let feet = ((o.0 + a.0 as i32) as f32, (o.1 + a.1 as i32) as f32);
        if lying {
            let authored = |g: &RhsGroup| g.point != (0, 0) && g.point != a;
            // The engine holds the fall anim (44, whose last frame is the anim-48 pose) where the
            // game has moved on to 48 (`FUN_0047ac60` titbit gate: action 0x30 / 0x6c / 0x73); only
            // those lying groups carry a head point, so take the one with the same facing [inf].
            let lying_group = || {
                let obj = self.object();
                let gi = obj.groups.iter().position(|x| std::ptr::eq(x, g))?;
                let dir = obj.groups[..=gi].iter().rev().take_while(|x| x.anim_id == g.anim_id).count() - 1;
                LYING_HEAD_ANIMS.iter().find_map(|&id| obj.group_for(id, dir).filter(|x| authored(x)))
            };
            if let Some(g) = Some(g).filter(|g| authored(g)).or_else(lying_group) {
                let (px, py) = (g.point.0 as i32, g.point.1 as i32);
                return Some(((o.0 + px) as f32, (o.1 + py) as f32));
            }
            return Some((feet.0, feet.1 - HEAD_Z_LYING));
        }
        let z = if crouched {
            HEAD_Z_CROUCHED
        } else if rider {
            HEAD_Z_RIDER
        } else {
            HEAD_Z_STANDING
        };
        Some((feet.0, feet.1 - z))
    }
}

/// Head heights above the feet (`FUN_00478c20`, `0x478c20`) [bin].
pub const HEAD_Z_STANDING: f32 = 45.0;
/// Standing head height of a rider (`vfunc +0xf4` true, `0x478c20` tail: `z + 60` instead of 45) [bin].
pub const HEAD_Z_RIDER: f32 = 60.0;
pub const HEAD_Z_CROUCHED: f32 = 25.0;
pub const HEAD_Z_LYING: f32 = 5.0;
/// Lying anims whose groups carry the head `point` (0x30 lying on the back, 0x6c) [data].
const LYING_HEAD_ANIMS: [u16; 2] = [48, 0x6c];

/// Whether map point `p` lies inside the frame rectangle used by the renderer, with a forgiving margin.
pub fn sprite_contains_point(
    sprite: &Sprite,
    frame_sizes: &[(u16, u16)],
    p: (f32, f32),
    tick: u64,
    tolerance: f32,
) -> bool {
    let Some(placement) = sprite.placement_at(tick) else {
        return false;
    };
    let Some(&(w, h)) = frame_sizes.get(placement.bank_frame as usize) else {
        return false;
    };
    p.0 >= placement.x as f32 - tolerance
        && p.0 <= placement.x as f32 + w as f32 + tolerance
        && p.1 >= placement.y as f32 - tolerance
        && p.1 <= placement.y as f32 + h as f32 + tolerance
}

/// Pickups own their drawn pixels (including the scroll's shaded base). Only
/// the zoomed-out proximity pass in `near_pick` should reach outside the frame.
pub(crate) fn pickup_hit(
    sprite: &Sprite,
    frame_sizes: &[(u16, u16)],
    bank: Option<&crate::formats::bank::SpriteBank>,
    p: (f32, f32),
    tick: u64,
) -> bool {
    let Some(pl) = sprite.placement_at(tick) else { return false };
    let (x, y) = (p.0.floor() as i32 - pl.x, p.1.floor() as i32 - pl.y);
    if let Some(bank) = bank {
        use crate::formats::{KEY_TRANSPARENT, KEY_TRANSPARENT_ALT};
        return !matches!(bank.pixel(pl.bank_frame, x, y), None | Some(KEY_TRANSPARENT | KEY_TRANSPARENT_ALT));
    }
    frame_sizes.get(pl.bank_frame as usize).is_some_and(|&(w, h)| {
        (0..w as i32).contains(&x) && (0..h as i32).contains(&y)
    })
}

/// The shared sprite bank and every frame's `(width, height)`. Without a bank (missing or unmappable
/// `.bks`), the sizes still come from the `.dic` index so frame-rectangle picking keeps working.
fn open_sprite_frames(
    gd: &GameData,
    warnings: &mut Vec<String>,
) -> (Option<Rc<crate::formats::bank::SpriteBank>>, Vec<(u16, u16)>) {
    use crate::formats::bank::SpriteBank;
    match SpriteBank::open_game_shared(gd) {
        Ok(bank) => {
            let sizes = bank.frames.iter().map(|f| (f.width, f.height)).collect();
            (Some(bank), sizes)
        }
        Err(e) => {
            warnings.push(format!("sprite bank not opened: {e:#}"));
            let sizes = gd
                .read(&["DATA", "robinhood.dic"])
                .and_then(|d| SpriteBank::frame_dimensions(&d))
                .map_err(|e| warnings.push(format!("sprite frame sizes not read: {e:#}")))
                .unwrap_or_default();
            (None, sizes)
        }
    }
}

/// A reachable jump / climb landing: `(walk area, landing point, upwards)`.
pub type Crossing = (usize, (f32, f32), bool);

/// Depth-sort key for a map element: background ground animations (`flags[2] == 0, z == 0`, empty
/// baseline polygon — e.g. river/water animations) sort behind all characters; otherwise its
/// baseline polygon if present, else its anchor, else its bottom.
fn element_sort_y(e: &Element, obj: &RhsObject) -> i32 {
    if e.poly.is_empty() && e.flags[2] == 0 && e.z == 0 {
        i32::MIN + 1
    } else if let Some(max) = e.poly.iter().map(|p| p.1 as i32).max() {
        max
    } else if obj.anchor != (0, 0) {
        e.y as i32 + obj.anchor.1 as i32
    } else {
        e.y as i32 + obj.max_size.1 as i32
    }
}

pub struct Scene {
    pub mission_name: String,
    pub mission: Mission,
    pub level: Level,
    pub backdrop: Image565,
    pub backdrop_path: PathBuf,
    /// Dimensions from `robinhood.dic`, used to hit-test the exact frame rectangle drawn by SDL.
    pub frame_sizes: Vec<(u16, u16)>,
    /// Sprite bank pixels for the pixel-exact cursor pick (`FUN_005b9e30`); `None` if the bank
    /// could not be opened (the pick then falls back to a body box).
    pub bank: Option<Rc<crate::formats::bank::SpriteBank>>,
    pub sprites: Vec<Sprite>,
    /// Decoded BOYZ actors (empty if profile.cpf could not be read).
    pub actors: Vec<Actor>,
    /// Non-fatal problems (missing .rhs files/objects).
    pub warnings: Vec<String>,
    /// Walk areas, pathfinder graph, doors and lifts (`None` if the graph could not be built).
    pub nav: Option<NavMesh>,
    /// Guard and civilian AI (`crate::ai`): drives the NPC movers, see `Ai::step`.
    pub ai: crate::ai::Ai,
    /// Hero actions, NPC health / knocked-out / dead states, arrows (`crate::actions`).
    pub actions: crate::actions::Actions,
    /// Interactive world objects (`crate::world`: scrolls, carts, bushes, patches).
    pub world: crate::world::WorldObjects,
    /// Active script repulsive points `(pos, radius, strength, kind)` (`#224`/`#227`).
    pub repulsive_points: Vec<((f32, f32), f32, f32, i32)>,
    /// Grey silhouette sprite set (`DATA/Characters/Blip00.rhs`, object `"Blip 00"`) drawn for
    /// blipped NPCs in city missions (`FUN_005bd050` / `FUN_005b5de0` when `sprite+0x194 != 0`) [obs].
    pub blip_rhs: Option<Rc<Rhs>>,
    blip_table: Option<AnimTable>,
    /// Per-sprite blipped state (`actor+8` / `sprite+0x194`), parallel to [`Self::sprites`].
    /// Starts `true` on city-level (`!level.forest`) non-ally soldiers and civilians [obs].
    blipped: Vec<bool>,
    /// Per-sprite index into [`Self::actors`], parallel to [`Self::sprites`].
    sprite_actor: Vec<Option<usize>>,
    /// Per-sprite ambient animation class, parallel to [`Self::sprites`]: `Some(true)` for a FLIM
    /// element from a `*fx.rhs` file (Options "Effect animations", `TEXT [49]`), `Some(false)` for
    /// other FLIM elements ("Background animations", `[50]`), `None` for everything else. The split
    /// by file name is **[inf]**: the original's consumer of the `RHGraphicConfig` toggles is not
    /// decoded.
    ambient_fx: Vec<Option<bool>>,
    /// Options "Background animations" (`MenuSettings::background_animations`): when off, map-clock
    /// background element loops hold their first frame **[inf]**.
    pub background_animations: bool,
    /// Options "Effect animations" (`MenuSettings::effect_animations`): when off, map-clock `*fx`
    /// element loops hold their first frame **[inf]**.
    pub effect_animations: bool,
    /// UI pick slack for the current camera zoom **[eng]** ([`Self::set_pick_zoom`]); not saved.
    pub pick_slack: PickSlack,
    /// Sprites the script hides (removed, in a scripted building, carried, taken): refreshed by
    /// `ScriptRuntime::apply`, not saved. Tells them from heroes inside a building.
    pub script_absent: std::collections::BTreeSet<usize>,
    /// Campaign band money (`Campaign::money`, campaign value 1) carried into the mission when
    /// running inside a campaign, or `None` in standalone missions. Beggars test [`Self::band_money`].
    pub campaign_money: Option<i32>,
    /// `TIMELESS` cheat **[eng]** (`ui::console`): time stops for everyone but the heroes. While
    /// set, [`Self::step`] skips the NPC AI, leaves non-hero movers where they are and postpones
    /// knocked-out recovery. Not saved (a loaded mission starts with time running).
    pub timeless: bool,
}

impl Scene {
    pub fn load(gd: &GameData, mission_name: &str) -> Result<Scene> {
        Scene::load_with_team(gd, mission_name, None)
    }

    /// Load a mission whose free SCOT start points (`last = 0`) take `team` (`.rhs` stems, the team
    /// chosen in the campaign, see `campaign::assign_team`); `None` = the viewer's default team.
    pub fn load_with_team(
        gd: &GameData,
        mission_name: &str,
        team: Option<&[String]>,
    ) -> Result<Scene> {
        let stem = mission_name.strip_suffix(".rhm").unwrap_or(mission_name);
        let mission = Mission::parse(&gd.read(&["DATA", "Levels", &format!("{stem}.rhm")])?)
            .with_context(|| format!("parsing mission {stem}"))?;
        let rhp = gd.read(&["DATA", "Levels", &format!("{}.rhp", mission.level)])?;
        let level =
            Level::parse(&rhp).with_context(|| format!("parsing level {}", mission.level))?;
        let mut warnings = Vec::new();
        let mut nav = match NavMesh::build(&level, &rhp) {
            Ok(n) => Some(n),
            Err(e) => {
                warnings.push(format!("pathfinder graph not built: {e:#}"));
                None
            }
        };
        if level.proto_id != mission.proto_id {
            warnings.push(format!(
                "proto level and mission mismatch ({} vs {})",
                level.proto_id, mission.proto_id
            ));
        }
        let backdrop_path = gd
            .backdrop_path(&mission.level, mission.mode)
            .with_context(|| {
                format!(
                    "no backdrop for level {} mode {:#x}",
                    mission.level, mission.mode
                )
            })?;
        let backdrop = read_backdrop(&std::fs::read(&backdrop_path)?)
            .with_context(|| format!("decoding {}", backdrop_path.display()))?;
        let (bank, frame_sizes) = open_sprite_frames(gd, &mut warnings);

        let mut loader = RhsLoader {
            gd,
            mode: mission.mode,
            cache: HashMap::new(),
        };
        let blip_rhs = loader.character_rhs("Blip00");
        let blip_table = blip_rhs
            .as_deref()
            .and_then(|r| r.objects.first())
            .map(AnimTable::new);
        let mut sprites = Vec::new();
        let mut blipped = Vec::new();
        let mut sprite_actor: Vec<Option<usize>> = Vec::new();
        let mut ambient_fx: Vec<Option<bool>> = Vec::new();
        let elements = level
            .elements
            .iter()
            .map(|e| (SpriteKind::Element, e))
            .chain(
                level
                    .patches
                    .iter()
                    .map(|p| (SpriteKind::Patch, &p.element)),
            )
            .chain(
                mission
                    .patches
                    .iter()
                    .map(|p| (SpriteKind::Patch, &p.element)),
            );
        for (kind, e) in elements {
            let Some(rhs) = loader.map_rhs(&e.rhs) else {
                warnings.push(format!("missing animation file {}.rhs", e.rhs));
                continue;
            };
            let Some(oi) = rhs.objects.iter().position(|o| o.name == e.object) else {
                warnings.push(format!("{}.rhs has no object {:?}", e.rhs, e.object));
                continue;
            };
            let obj = &rhs.objects[oi];
            if obj.groups.is_empty() {
                continue;
            }
            sprites.push(Sprite {
                kind,
                label: e.object.clone(),
                sort_y: element_sort_y(e, obj),
                rhs: rhs.clone(),
                object: oi,
                group: 0,
                pos: (e.x as i32, e.y as i32),
                origin: (e.x as i32, e.y as i32),
                anim: obj.groups[0].anim_id,
                walk: None,
                hidden: false,
                anim_start: 0,
                anim_hold: false,
                motion: None,
            });
            blipped.push(false);
            sprite_actor.push(None);
            ambient_fx.push((kind == SpriteKind::Element).then(|| is_fx_rhs(&e.rhs)));
        }
        let actors = match Profiles::open_game(gd).and_then(|p| parse_actors(&mission, &p)) {
            Ok(a) => a,
            Err(e) => {
                warnings.push(format!("actors not decoded: {e:#}"));
                Vec::new()
            }
        };
        // SCOT start points: the `last` byte fixes a hero, the rest get a default team (see anim::assign_heroes).
        let lasts = gd
            .read(&["DATA", "Levels", &format!("{stem}.rhm")])
            .and_then(|d| anim::scot_last_bytes(&d))
            .unwrap_or_default();
        let lasts: Vec<u8> = (0..mission.heroes.len())
            .map(|i| lasts.get(i).copied().unwrap_or(0))
            .collect();
        let team: Vec<Option<String>> = match team {
            Some(t) => crate::campaign::assign_team(&lasts, t),
            None => anim::assign_heroes(&lasts)
                .into_iter()
                .map(|s| Some(s.to_string()))
                .collect(),
        };
        for (h, name) in mission.heroes.iter().zip(team) {
            let Some(name) = name else { continue };
            let name = name.as_str();
            let label = format!("{name} ({})", h.name.as_deref().unwrap_or("start"));
            let pos = (h.x as i32, h.y as i32);
            let req = CharReq {
                kind: SpriteKind::Hero,
                stem: name,
                label,
                pos,
                dir: h.dir as u8,
                action: h.b,
            };
            if let Some(mut s) = character_sprite(&mut loader, &mut warnings, req) {
                let p = (pos.0 as f32, pos.1 as f32);
                let area = nav
                    .as_ref()
                    .and_then(|n| n.area_of(p, h.area as i16 as i32, h.layer));
                let layer = area
                    .and_then(|a| nav.as_ref().map(|n| n.areas[a].layer))
                    .unwrap_or(h.layer);
                s.motion = Some(Box::new(Mover::new(
                    p,
                    area,
                    layer,
                    h.dir as u8,
                    s.anim,
                    s.group,
                )));
                sprites.push(s);
                blipped.push(false);
                sprite_actor.push(None);
            }
        }
        for (ai, a) in actors.iter().enumerate() {
            if a.kind == ActorKind::Hero {
                continue;
            }
            let pos = (a.x as i32, a.y as i32);
            let Some(stem) = a.rhs.as_deref() else {
                continue;
            };
            // TOTO actors are `RHPC` player characters (factory `0x4a0f10`): `FUN_004d8460` files
            // every element of type `& 0xf == 0xc` — SCOT heroes and TOTO PCs alike — into the
            // level PC list `+0x4940` [bin]. They are heroes the player controls once present
            // (e.g. S01's Stutely and merry men, untied → `Activate` + `AddPCToGang`), not NPCs.
            if a.kind == ActorKind::Pc {
                let label = format!("{stem} ({})", a.class_code.as_deref().unwrap_or("toto"));
                let req = CharReq {
                    kind: SpriteKind::Hero,
                    stem,
                    label,
                    pos,
                    dir: a.facing,
                    action: a.action,
                };
                if let Some(mut s) = character_sprite(&mut loader, &mut warnings, req) {
                    let p = (pos.0 as f32, pos.1 as f32);
                    let area = nav.as_ref().and_then(|n| n.area_of(p, a.area as i32, a.layer));
                    let layer = area.and_then(|ar| nav.as_ref().map(|n| n.areas[ar].layer)).unwrap_or(a.layer);
                    s.motion = Some(Box::new(Mover::new(p, area, layer, a.facing, s.anim, s.group)));
                    sprites.push(s);
                    blipped.push(false);
                    sprite_actor.push(Some(ai));
                }
                continue;
            }
            if a.kind != ActorKind::Target {
                let label = format!("{} {}", a.class_code.as_deref().unwrap_or("?"), stem);
                let req = CharReq {
                    kind: SpriteKind::Actor,
                    stem,
                    label,
                    pos,
                    dir: a.facing,
                    action: a.action,
                };
                if let Some(mut s) = character_sprite(&mut loader, &mut warnings, req) {
                    s.walk = patrol(&mission, a, &s, sprites.len() as u64);
                    if s.walk.is_some() {
                        s.anim = anim::ids::WALK;
                    }
                    // City levels (`SPOK.flag == 0`) start enemy soldiers and civilians blipped
                    // (`FUN_00462010` + `FUN_004863f0` + `FUN_005bd050`; allies auto-unblip at
                    // `0x487e52` because `vfunc +0x130 == 0`). Forest levels never blip [obs].
                    let starts_blipped = !level.forest
                        && (a.kind == ActorKind::Civilian
                            || (a.kind == ActorKind::Soldier && !a.ally));
                    sprites.push(s);
                    blipped.push(starts_blipped);
                    sprite_actor.push(Some(ai));
                }
                continue;
            }
            let object = a.object.as_deref().unwrap_or("");
            // Targets: Characters/ first, then Animations/<mode>/; both anchored at pos - anchor.
            let rhs = match loader.character_rhs(stem) {
                Some(r) if r.object(object).is_some() => r,
                _ => match loader.map_rhs(stem) {
                    Some(r) => r,
                    None => {
                        warnings.push(format!("missing target file {stem}.rhs"));
                        continue;
                    }
                },
            };
            let Some(oi) = rhs.objects.iter().position(|o| o.name == object) else {
                warnings.push(format!("{stem}.rhs has no object {object:?}"));
                continue;
            };
            let obj = &rhs.objects[oi];
            let Some(gi) = group_index(obj, a.anim, a.facing as usize)
                .or((!obj.groups.is_empty()).then_some(0))
            else {
                continue;
            };
            // Map-file targets are anchored too: the Emb wreck `chariot05` (anchor 400,300) lands
            // on the road next to its ZORG gold only at pos - anchor, as the TING cart element
            // offset (= -anchor) does; element anchoring put it off the map's south edge.
            let origin = (pos.0 - obj.anchor.0 as i32, pos.1 - obj.anchor.1 as i32);
            let sort_y = a.poly.iter().map(|p| p.1 as i32).min().unwrap_or(pos.1);
            sprites.push(Sprite {
                kind: SpriteKind::Target,
                label: object.to_string(),
                rhs: rhs.clone(),
                object: oi,
                group: gi,
                pos,
                origin,
                sort_y,
                anim: a.anim,
                walk: None,
                hidden: false,
                anim_start: 0,
                anim_hold: false,
                motion: None,
            });
            blipped.push(false);
            sprite_actor.push(Some(ai));
        }
        let mut world = crate::world::WorldObjects::attach(
            gd,
            &level,
            &mission,
            stem,
            &mut sprites,
            nav.as_mut(),
            &mut warnings,
        );
        blipped.resize(sprites.len(), false);
        sprite_actor.resize(sprites.len(), None);
        ambient_fx.resize(sprites.len(), None);
        // Stable sort: equal keys keep data order, preserving parallel blip/actor tables.
        let mut order: Vec<usize> = (0..sprites.len()).collect();
        order.sort_by_key(|&i| sprites[i].sort_y);
        let mut opt_sprites: Vec<Option<Sprite>> = sprites.into_iter().map(Some).collect();
        let sprites: Vec<Sprite> = order.iter().map(|&i| opt_sprites[i].take().unwrap()).collect();
        let blipped: Vec<bool> = order.iter().map(|&i| blipped[i]).collect();
        let sprite_actor: Vec<Option<usize>> = order.iter().map(|&i| sprite_actor[i]).collect();
        let ambient_fx: Vec<Option<bool>> = order.iter().map(|&i| ambient_fx[i]).collect();
        world.rebind_sprites(&sprites);
        let ai = crate::ai::Ai::default();
        let mut scene = Scene {
            mission_name: stem.to_string(),
            mission,
            level,
            backdrop,
            backdrop_path,
            frame_sizes,
            bank,
            sprites,
            actors,
            warnings,
            nav,
            ai,
            actions: Default::default(),
            world,
            repulsive_points: Vec::new(),
            blip_rhs,
            blip_table,
            blipped,
            sprite_actor,
            ambient_fx,
            background_animations: true,
            effect_animations: true,
            pick_slack: PickSlack::default(),
            script_absent: Default::default(),
            campaign_money: None,
            timeless: false,
        };
        // NPCs get movers and RAIL patrols (`crate::ai`).
        let rhm = gd
            .read(&["DATA", "Levels", &format!("{stem}.rhm")])
            .unwrap_or_default();
        scene.ai = crate::ai::Ai::attach(&mut scene, &rhm);
        scene.world.targets.approach = scene.target_approaches();
        scene.world.scrolls.approach = scene.scroll_approaches();
        scene.world.beggars =
            crate::world::BeggarSystem::from_actors(&scene.actors, &scene.sprite_actor);
        // Combat stats, hero slots and the arrow sprite pool (`crate::actions`).
        crate::actions::attach(&mut scene, gd);
        Ok(scene)
    }

    /// Indices of the player characters that take orders.
    pub fn heroes(&self) -> Vec<usize> {
        (0..self.sprites.len())
            .filter(|&i| {
                self.sprites[i].kind == SpriteKind::Hero
                    && self.sprites[i].motion.is_some()
                    && self.hero_in_play(i)
            })
            .collect()
    }

    /// Sprite `i` is hidden only because it walked into a building (`climb.inside`), not because the
    /// script took it out of the game or somebody carries it.
    pub fn inside_building(&self, i: usize) -> bool {
        self.sprites.get(i).and_then(|s| s.motion.as_deref()).is_some_and(|m| m.climb.inside) && !self.script_absent.contains(&i)
    }

    /// Hero `i` can be commanded: visible, or inside a building. In Game.exe a PC in a house stays in
    /// the PC list (only its area changes), so it keeps its portrait and its selection.
    pub fn hero_in_play(&self, i: usize) -> bool {
        self.sprites.get(i).is_some_and(|s| !s.hidden) || self.inside_building(i)
    }

    /// Whether sprite `i` is a TOTO (`RHPC` level element) player character rather than a SCOT
    /// start hero. The RHPC factory (`0x4a0f10`) gives a TOTO PC its own member object (a fresh
    /// one, or for a unique profile `+0x35` the campaign's registered one, `0x455ce0`); it never
    /// takes a deployed band member's state, and joins the gang only through `AddPCToGang`
    /// (`0x57afe0` → `0x4522e0`) **[bin]**.
    pub fn is_toto_pc(&self, i: usize) -> bool {
        self.actor_of_sprite(i).is_some_and(|a| a.kind == ActorKind::Pc)
    }

    /// The SCOT start heroes in play ([`Self::hero_in_play`]): the deployed band members, the only heroes the campaign's
    /// band↔hero pairing applies to (review R36 H1).
    pub fn campaign_heroes(&self) -> Vec<usize> {
        self.heroes().into_iter().filter(|&h| !self.is_toto_pc(h)).collect()
    }

    /// Hero selected when the mission starts: the first visible SCOT start hero, else the first
    /// visible hero **[eng]** (review R36 M1).
    pub fn start_hero(&self) -> Option<usize> {
        let heroes = self.heroes();
        heroes.iter().copied().find(|&h| !self.is_toto_pc(h)).or(heroes.first().copied())
    }

    /// Front-most hero or NPC whose rendered frame covers `p` (the same ordering as `placements`).
    pub(crate) fn character_at(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        self.actions
            .heroes
            .keys()
            .chain(self.actions.npcs.keys())
            .copied()
            .filter(|&i| {
                let s = &self.sprites[i];
                !s.hidden
                    && !self
                        .actions
                        .npcs
                        .get(&i)
                        .is_some_and(|n| n.carried_by.is_some())
                    && sprite_contains_point(s, &self.frame_sizes, p, tick, PICK_TOLERANCE)
            })
            .max_by_key(|&i| (self.sprites[i].sort_y_at(tick), i))
    }

    /// Hero whose rendered frame covers map point `p`, unless a front-most NPC covers it.
    pub fn hero_at(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        let i = self.character_at(p, tick)?;
        self.actions.heroes.contains_key(&i).then_some(i)
    }

    /// Whose door locks character `i` is held to ([`door_user`]).
    pub fn door_user_of(&self, i: usize) -> crate::nav::DoorUser {
        door_user(&self.actions, &self.ai, i)
    }

    /// Movement capabilities of character `i`: PCs by their skills, everyone else doors/stairs/ladders.
    fn caps_of(&self, i: usize) -> crate::nav::Caps {
        self.actions
            .heroes
            .get(&i)
            .and_then(|h| h.stats.as_ref())
            .map_or(crate::nav::Caps::ALL, |st| crate::nav::Caps::from_skills(&st.skills))
    }

    /// Jump or climb landing near map point `p` that hero `h` can reach through a PPPP jump or a ladder /
    /// climbing wall: `(area, landing point, upwards)`. Used for the jump-arrow cursor and right-click jumps,
    /// since a plain click resolves onto the hero's own layer.
    pub fn crossing_at(&self, h: usize, p: (f32, f32)) -> Option<Crossing> {
        const RADIUS: f32 = 40.0;
        let nav = self.nav.as_ref()?;
        let m = self.sprites.get(h)?.motion.as_deref()?;
        let cur = m.area.or_else(|| nav.resolve(m.pos, Some(m.layer), 32).map(|r| r.0));
        let caps = self.caps_of(h);
        let mut best: Option<(f32, Crossing)> = None;
        for l in nav.links.iter().filter(|l| l.enabled && caps.allows(l.kind)) {
            let ends = match l.kind {
                crate::nav::LinkKind::Jump { .. } => [
                    (l.b, l.heights.1 >= l.heights.0, l.start_ok[0]),
                    (l.a, l.heights.0 >= l.heights.1, l.start_ok[1]),
                ],
                // Ladder / wall stops: end `a` lies outside the shaft; type 4 is the top stop (`door+0x88`).
                crate::nav::LinkKind::Lift { kind: 2 | 3 } => [(l.a, l.stop == 4, true), (l.b, false, false)],
                _ => continue,
            };
            for (end, up, ok) in ends {
                if !ok || Some(end.area) == cur {
                    continue;
                }
                let d = ((end.pos.0 - p.0).powi(2) + (end.pos.1 - p.1).powi(2)).sqrt();
                if d <= RADIUS && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, (end.area, end.pos, up)));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Door or gate link under map point `p`: a `FARM` door whose outline polygon (the drawn door
    /// frame rising from its threshold) contains `p`. The FARM loader `FUN_0051b2a0` keeps a door's
    /// trigger sector (`door+0xac`) only when that polygon has points (`FUN_00610f30` = point
    /// count); the 120 polygon-less kind-0 doors are invisible connectors (bridges, open passages,
    /// NPC-only shortcuts) and show no door or padlock cursor **[obs data; cursor hit test inf]**.
    /// A door whose trigger sector was switched off by `SetDoorActivation` (#191) is not hot either:
    /// the sector query `FUN_004e89d0` behind the mouse pick `FUN_004debf0` skips inactive sectors
    /// **[obs]** (`Link::trigger_active`).
    pub fn door_at(&self, p: (f32, f32)) -> Option<usize> {
        self.door_hit(p).or_else(|| match crate::game::near_pick(self, p, self.actions.now) {
            Some(crate::game::NearPick::Door(l)) => Some(l),
            _ => None,
        })
    }

    /// Door links whose trigger outline is hot (see [`Self::door_at`]): `(link, outline)`.
    pub(crate) fn hot_doors(&self) -> impl Iterator<Item = (usize, &[crate::formats::level::Point])> + '_ {
        let nav = self.nav.as_ref();
        self.level
            .buildings
            .iter()
            .flat_map(|b| b.doors.iter())
            .enumerate()
            .filter(|(_, d)| d.poly.len() >= 3)
            .filter_map(move |(di, d)| {
                let nav = nav?;
                let li = (*nav.door_links.get(di)?)?;
                let l = &nav.links[li];
                let door = matches!(l.kind, crate::nav::LinkKind::Door | crate::nav::LinkKind::BuildingDoor);
                (door && l.trigger_active).then_some((li, d.poly.as_slice()))
            })
    }

    /// Door link whose outline contains `p` (no slack).
    pub(crate) fn door_hit(&self, p: (f32, f32)) -> Option<usize> {
        let nav = self.nav.as_ref()?;
        self.level
            .buildings
            .iter()
            .flat_map(|b| b.doors.iter())
            .enumerate()
            .filter(|(_, d)| d.poly.len() >= 3 && crate::formats::level::point_in_poly(&d.poly, p.0, p.1))
            .filter_map(|(di, d)| {
                let li = (*nav.door_links.get(di)?)?;
                let l = &nav.links[li];
                let door = matches!(l.kind, crate::nav::LinkKind::Door | crate::nav::LinkKind::BuildingDoor);
                (door && l.trigger_active).then(|| {
                    let (dx, dy) = (p.0 - d.door_point.0 as f32, p.1 - d.door_point.1 as f32);
                    (li, dx.hypot(dy))
                })
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// A PC-locked (`+0x8c`, #186) `FARM` door frame under map point `p` that has no nav link (its side A
    /// lies off every walk area; single-door houses such as H01 gates 20 / 28 are linked to their
    /// building's interior since round 41 and go through [`Self::door_at`]): its trigger sector is still
    /// picked when active (`FUN_004e89d0` / `FUN_004debf0`), so the cursor shows the padlock
    /// **[obs pick; padlock choice inf]**. Doors with a nav link are handled by [`Self::door_at`].
    pub fn locked_door_frame_at(&self, p: (f32, f32)) -> Option<usize> {
        let nav = self.nav.as_ref()?;
        let patches = &self.world.patches;
        self.level
            .buildings
            .iter()
            .flat_map(|b| b.doors.iter())
            .enumerate()
            .find(|&(di, d)| {
                d.poly.len() >= 3
                    && nav.door_links.get(di).copied().flatten().is_none()
                    && patches.is_gate_open(di)
                    && patches.gate_flag(di, 0)
                    && crate::formats::level::point_in_poly(&d.poly, p.0, p.1)
            })
            .map(|(di, _)| di)
    }

    /// Send heroes `who` through door link `link` to its far side. Returns how many got a path.
    /// Refused (0) for a door whose trigger sector is deactivated (`SetDoorActivation` #191): the
    /// original never picks it, so the click-through-door order (`0x4cc6a0`) can't be issued **[obs]**.
    pub fn order_through_door(&mut self, who: &[usize], link: usize, run: bool) -> usize {
        let Some(l) = self.nav.as_ref().and_then(|n| n.links.get(link)).cloned() else {
            return 0;
        };
        if !l.trigger_active {
            return 0;
        }
        let Some(m) = who.first().and_then(|&h| self.sprites[h].motion.as_deref()) else {
            return 0;
        };
        let near_a = (m.pos.0 - l.a.pos.0).hypot(m.pos.1 - l.a.pos.1) <= (m.pos.0 - l.b.pos.0).hypot(m.pos.1 - l.b.pos.1);
        let far = if m.area == Some(l.a.area) || (m.area != Some(l.b.area) && near_a) { l.b } else { l.a };
        // A two-door building passage (e.g. Leicester's sacristy secret corridor in S02, gates 25
        // and 26) clicked from outside takes the heroes straight through to the other exit instead
        // of leaving them hidden inside the interior node **[eng]**. Single-door houses and
        // multi-door halls still enter the interior as before.
        if l.kind == crate::nav::LinkKind::BuildingDoor
            && far.area == l.b.area
            && let Some(exit_link) = self.other_open_building_exit(link, l.b.area)
        {
            return self.order_through_passage(who, link, exit_link, run);
        }
        self.order_move_into(who, far.area, far.pos, run)
    }

    /// When building interior `interior_area` has exactly one other open, active `BuildingDoor`
    /// besides `enter_link` (and `enter_link` itself is open to PCs), return that exit link.
    fn other_open_building_exit(&self, enter_link: usize, interior_area: usize) -> Option<usize> {
        let nav = self.nav.as_ref()?;
        let open_pc = crate::nav::DoorUser::Pc { pick: false };
        if !nav.areas.get(interior_area).is_some_and(|a| a.interior) || !nav.is_link_open(enter_link, open_pc) {
            return None;
        }
        let mut exits = nav.links.iter().enumerate().filter(|&(i, o)| {
            i != enter_link
                && o.kind == crate::nav::LinkKind::BuildingDoor
                && o.b.area == interior_area
                && o.trigger_active
                && nav.is_link_open(i, open_pc)
        });
        let (first, _) = exits.next()?;
        exits.next().is_none().then_some(first)
    }

    /// Order heroes `who` through a two-door building passage (`enter_link` → interior → `exit_link`
    /// → spread around `exit_link.a.pos`).
    fn order_through_passage(&mut self, who: &[usize], enter_link: usize, exit_link: usize, run: bool) -> usize {
        let Some((exit_area, exit_pos)) = self
            .nav
            .as_ref()
            .and_then(|n| n.links.get(exit_link))
            .map(|e| (e.a.area, e.a.pos))
        else {
            return 0;
        };
        let (taken, rest) = self.legup_take_moves(who, exit_area, exit_pos, run);
        let (taken2, rest) = self.disguise_take_moves(&rest, exit_area, exit_pos, run);
        let taken = taken + taken2;
        let who = &rest[..];
        let Some(nav) = self.nav.as_ref() else {
            return taken;
        };
        let targets = crate::orders::group_targets(nav, exit_area, exit_pos, who.len());
        let mut n = 0;
        let mut moved = Vec::new();
        for (&i, &(area, goal)) in who.iter().zip(&targets) {
            if self.hero_down(i) || self.hero_netted(i) {
                continue;
            }
            let s = &self.sprites[i];
            let Some(m) = s.motion.as_deref() else {
                continue;
            };
            let (start_area, start) = m.plan_from();
            let from_area = start_area.or_else(|| nav.resolve(start, Some(m.layer), 32).map(|r| r.0));
            let Some(fa) = from_area else { continue };
            let caps = self.caps_of(i);
            let Some(path) = nav.find_path_through_passage(fa, start, enter_link, exit_link, area, goal, caps) else {
                continue;
            };
            let rhs = s.rhs.clone();
            let obj = &rhs.objects[s.object];
            let table = AnimTable::new(obj);
            let s = &mut self.sprites[i];
            let m = s.motion.as_deref_mut().unwrap();
            if m.follow(path, run, obj, &table) {
                n += 1;
                s.anim = m.anim;
                s.anim_hold = false;
                moved.push(i);
            } else if s.anim != m.anim {
                sync_motion(s);
            }
        }
        for i in moved {
            self.world.targets.cancel_pending(Some(i));
            if self.world.bonuses.pending.is_some_and(|(bh, _)| bh == i) {
                self.world.bonuses.pending = None;
            }
            self.drop_paused_walk(i);
        }
        n + taken
    }

    /// Order heroes `who` to walk (or run) to map point `target`. Returns how many got a path.
    pub fn order_move(&mut self, who: &[usize], target: (f32, f32), run: bool) -> usize {
        let Some(nav) = self.nav.as_ref() else {
            return 0;
        };
        // `FUN_004debf0` → `FUN_004e9760` / `FUN_004e9920`: the clicked floor is the first layer,
        // scanning top-down, with a sector under the point; the hero's own layer plays no part
        // [bin]. A click on a Sherwood treehouse platform therefore targets the platform (the hero
        // climbs up), not the ground under it.
        let Some((ta, tp)) = nav.resolve(target, None, 32) else {
            return 0;
        };
        self.order_move_into(who, ta, tp, run)
    }

    /// Dry run of a single-hero destination for formation and ranged previews [eng].
    pub fn can_walk_to(&self, h: usize, area: usize, goal: (f32, f32)) -> bool {
        let Some(nav) = self.nav.as_ref() else { return false };
        let Some(m) = self.sprites[h].motion.as_deref() else { return false };
        let (from, start) = m.plan_from();
        let from = from.or_else(|| nav.resolve(start, Some(m.layer), 32).map(|p| p.0));
        !self.hero_down(h) && !self.hero_netted(h)
            && from.is_some_and(|a| nav.find_path_caps(a, start, area, goal, self.caps_of(h)).is_some())
    }

    /// Order heroes `who` to point `tp` inside walk area `ta`.
    pub fn order_move_into(&mut self, who: &[usize], ta: usize, tp: (f32, f32), run: bool) -> usize {
        // In a leg-up, Little John leaves the stance / the rider jumps or gets off first (`crate::actions::legup`).
        let (taken, rest) = self.legup_take_moves(who, ta, tp, run);
        // Out of the beggar disguise (247) / up from a listen (253) first (`crate::actions::disguise`).
        let (taken2, rest) = self.disguise_take_moves(&rest, ta, tp, run);
        let taken = taken + taken2;
        let who = &rest[..];
        let Some(nav) = self.nav.as_ref() else {
            return 0;
        };
        let targets = crate::orders::group_targets(nav, ta, tp, who.len());
        let mut n = 0;
        let mut moved = Vec::new();
        for (&i, &(area, goal)) in who.iter().zip(&targets) {
            if self.hero_down(i) || self.hero_netted(i) {
                continue;
            }
            let s = &self.sprites[i];
            let Some(m) = s.motion.as_deref() else {
                continue;
            };
            // Mid-crossing the new path starts where the door / ladder / jump lands, not on the side
            // being left (`Mover::plan_from`).
            let (start_area, start) = m.plan_from();
            let from_area = start_area.or_else(|| nav.resolve(start, Some(m.layer), 32).map(|r| r.0));
            let Some(fa) = from_area else { continue };
            // PCs cross jumps / climbing walls only with the skill (`crate::nav::Caps`).
            let caps = self.caps_of(i);
            let Some(path) = nav.find_path_caps(fa, start, area, goal, caps) else {
                continue;
            };
            let rhs = s.rhs.clone();
            let obj = &rhs.objects[s.object];
            let table = AnimTable::new(obj);
            let s = &mut self.sprites[i];
            let m = s.motion.as_deref_mut().unwrap();
            if m.follow(path, run, obj, &table) {
                n += 1;
                s.anim = m.anim;
                s.anim_hold = false;
                moved.push(i);
            } else if s.anim != m.anim {
                sync_motion(s);
            }
        }
        // The new order replaces a walk paused by a blow (`crate::actions`) or pending target/bonus walk.
        for i in moved {
            self.world.targets.cancel_pending(Some(i));
            if self.world.bonuses.pending.is_some_and(|(bh, _)| bh == i) {
                self.world.bonuses.pending = None;
            }
            self.drop_paused_walk(i);
        }
        n + taken
    }

    /// Stop heroes `who` where they stand.
    pub fn order_stop(&mut self, who: &[usize]) {
        for &i in who {
            if self.hero_down(i) {
                // Down mid-crossing: drop the door / ladder / jump instead of finishing it.
                let s = &mut self.sprites[i];
                if let Some(m) = s.motion.as_deref_mut() {
                    m.path.clear();
                    m.next = 0;
                    m.climb.pick = None;
                    m.climb.at_link = None;
                    if m.cancel_transit(self.nav.as_ref()) {
                        sync_feet(s);
                    }
                }
                continue;
            }
            let s = &mut self.sprites[i];
            let obj = &s.rhs.objects[s.object];
            let table = AnimTable::new(obj);
            if let Some(m) = s.motion.as_deref_mut()
                && m.is_moving()
            {
                m.stop(obj, &table);
                sync_motion(s);
            }
        }
    }

    /// Advance ordered movement by one 40 ms tick (`tick` = the clock after this step).
    pub fn step(&mut self, tick: u64) {
        // NPC AI first: it sets the paths the movers below follow. `TIMELESS` stops it, holds
        // every non-hero mover and keeps knocked-out NPCs down (their wake-up tick slides).
        if self.timeless {
            for n in self.actions.npcs.values_mut() {
                if let crate::actions::NpcState::KnockedOut { until } = &mut n.state {
                    *until = until.saturating_add(1);
                }
            }
        } else {
            let mut ai = std::mem::take(&mut self.ai);
            ai.step(self, tick);
            self.ai = ai;
        }
        let frozen: Vec<bool> = (0..self.sprites.len())
            .map(|i| (self.timeless && !self.actions.heroes.contains_key(&i)) || self.npc_leaves_parapet(i))
            .collect();
        let down: Vec<bool> = (0..self.sprites.len()).map(|i| self.hero_down(i)).collect();
        let shield_walkers = self.shield_walkers();
        // Carry walk 187 / leg-up walk 201 (`FUN_00468f40`, `crate::actions::legup`).
        let gaits = self.gait_overrides();
        let mut unlocked = Vec::new();
        for (i, s) in self.sprites.iter_mut().enumerate() {
            let Some(m) = s.motion.as_deref_mut() else {
                continue;
            };
            if frozen[i] {
                // Resumes from here: the mover restarts its step clock on the next live tick.
                m.ticks = tick;
                continue;
            }
            if down[i] {
                // A knocked-out or dead hero lies where he fell: a door / ladder / jump in progress is
                // dropped on the spot, and the KO / death anim (`crate::actions`) is left alone.
                m.ticks = tick;
                m.path.clear();
                m.next = 0;
                m.climb.pick = None;
                m.climb.at_link = None;
                if m.cancel_transit(self.nav.as_ref()) {
                    sync_feet(s);
                }
                continue;
            }
            if !m.is_moving() {
                m.ticks = tick;
                continue;
            }
            let obj = &s.rhs.objects[s.object];
            let table = AnimTable::new(obj);
            m.ticks = tick.saturating_sub(1);
            if let Some(nav) = self.nav.as_ref() {
                let user = door_user(&self.actions, &self.ai, i);
                if !crate::climb::prepare(m, nav, &table, user) {
                    m.stop(obj, &table);
                    sync_motion(s);
                    continue;
                }
            }
            match shield_walkers.get(&i) {
                // Walking with the shield up (`crate::actions::shield`, case 305 of 0x496510).
                Some(&w) => crate::actions::shield::step_mover(m, obj, &table, w),
                None => match gaits.get(&i).filter(|_| m.climb.pick.is_none()) {
                    Some(&a) => crate::actions::legup::step_gait(m, obj, &table, a),
                    None => m.step(obj, &table),
                },
            }
            unlocked.extend(m.climb.unlocked.take());
            sync_motion(s);
        }
        // Picked locks: all four flags go, the door is open to everybody from now on (`FUN_00496510`
        // case 0x2f: `+0x8c`, `+0x8e`, `+0x8d`, `+0x8f` = 0) [bin].
        for li in unlocked {
            if let Some(nav) = self.nav.as_mut()
                && let Some(di) = nav.door_of_link(li)
            {
                for slot in 0..4 {
                    self.world.patches.set_gate_flag(di, slot, false, Some(nav));
                }
            }
        }
        // Hero actions, arrows, knocked-out timers (`crate::actions`).
        self.step_actions(tick);
        // Little John's leg-up (`crate::actions::legup`).
        self.step_legup(tick);
        // Stuteley's beggar disguise and Marian's listen (`crate::actions::disguise`).
        self.step_disguise(tick);
        // Hiding in a bush, orders 134–137 (`crate::actions::bush`).
        self.step_bush(tick);
        for (target_sprite, shooter_sprite) in self.drain_target_arrow_hits() {
            self.world
                .targets
                .on_arrow_hit_sprite(target_sprite, shooter_sprite);
        }
        // World objects: scrolls/bonuses/targets pickup and mobile carts (`crate::world`).
        let mut world = std::mem::take(&mut self.world);
        world.step(tick, &mut self.sprites, self.nav.as_mut());
        self.world = world;
        self.apply_collected_bonuses();
    }

    /// Nearest `BUSH` hiding spot at map point `p` (within `BUSH_RADIUS`), ignoring layer.
    pub fn bush_at(&self, p: (f32, f32)) -> Option<usize> {
        self.world.bushes.bush_at(p, None)
    }

    /// Nearest `BUSH` hiding spot at map point `p` on `layer`.
    pub fn bush_at_layer(&self, p: (f32, f32), layer: u16) -> Option<usize> {
        self.world.bushes.bush_at(p, Some(layer))
    }

    /// True when map point `p` lies inside a `BUSH` hiding spot (for AI stealth checks).
    pub fn is_in_bush(&self, p: (f32, f32), layer: Option<u16>) -> bool {
        self.world.bushes.is_in_bush(p, layer)
    }

    /// Index of the `NLIP` archery path polygon containing map point `p`, if any.
    pub fn archery_at(&self, p: (f32, f32)) -> Option<usize> {
        self.world.bushes.archery_at(p)
    }

    /// Uncollected visible `SKRO` scroll under map point `p`.
    pub fn scroll_at(&self, p: (f32, f32)) -> Option<usize> {
        self.scroll_at_tick(p, self.actions.now)
    }

    /// Scroll under map point `p` at `tick`, using the same frame and bounds as the renderer, or
    /// the nearest one within the zoomed-out pick slack (`game::near_pick`).
    pub fn scroll_at_tick(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        self.scroll_hit(p, tick).or_else(|| match crate::game::near_pick(self, p, tick) {
            Some(crate::game::NearPick::Scroll(i)) => Some(i),
            _ => None,
        })
    }

    /// Scroll whose frame covers `p` (no slack).
    pub(crate) fn scroll_hit(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        self.world.scrolls.scroll_at(p, &self.sprites, &self.frame_sizes, self.bank.as_deref(), tick)
    }

    /// Set the UI pick slack from the camera zoom ([`PickSlack::for_zoom`]) **[eng]**.
    pub fn set_pick_zoom(&mut self, zoom: f32) {
        self.pick_slack = PickSlack::for_zoom(zoom);
    }

    /// Order `hero` to walk to and collect `scroll_idx` (or pick up immediately if already in reach).
    pub fn order_collect_scroll(&mut self, hero: usize, scroll_idx: usize) -> bool {
        self.world.targets.cancel_pending(Some(hero));
        let Some(s) = self.world.scrolls.scrolls.get(scroll_idx) else {
            return false;
        };
        if (s.collected && s.consumable) || s.sprite.is_some_and(|i| self.sprites[i].hidden) {
            return false;
        }
        let target = (s.x as f32, s.y as f32);
        // `FUN_004b26a0` (scroll vtable `0x678898` `+0x20`): walk onto the scroll's own point on its
        // own area and layer (element 0x15, reach 6 / 16 crouched), then take it (element 0x54) [bin].
        // A hero below a treehouse platform has to climb up to it.
        if let Some((a, q)) = self.world.scrolls.approach_of(scroll_idx) {
            if self.hero_down(hero) || self.sprites.get(hero).is_none_or(|h| h.kind != SpriteKind::Hero || h.hidden) {
                return false;
            }
            if self.world.scrolls.in_reach(scroll_idx, &self.sprites[hero]) {
                self.cancel_actions(&[hero]);
                return self.world.scrolls.collect_now(hero, scroll_idx, &mut self.sprites).is_some();
            }
            if self.order_move_into(&[hero], a, q, false) == 0 {
                return false;
            }
            self.world.scrolls.pending = Some((hero, scroll_idx));
            return true;
        }
        if self.sprites.get(hero).is_some_and(|h| self.world.scrolls.in_reach(scroll_idx, h)) {
            self.cancel_actions(&[hero]);
            return self.world.scrolls.collect_now(hero, scroll_idx, &mut self.sprites).is_some();
        }
        match self.order_walk_to_pickup(hero, target, 0.0, crate::world::SCROLL_PICKUP_REACH) {
            Some(true) => self
                .world
                .scrolls
                .collect_now(hero, scroll_idx, &mut self.sprites)
                .is_some(),
            Some(false) => {
                self.world.scrolls.pending = Some((hero, scroll_idx));
                true
            }
            None => false,
        }
    }

    pub fn drain_scroll_events(&mut self) -> Vec<crate::world::ScrollEvent> {
        self.world.scrolls.drain_events()
    }

    /// Uncollected visible `ZORG` bonus under map point `p`.
    pub fn bonus_at(&self, p: (f32, f32)) -> Option<usize> {
        self.bonus_at_tick(p, self.actions.now)
    }

    /// Bonus under map point `p` at `tick`, using the same frame and bounds as the renderer, or
    /// the nearest one within the zoomed-out pick slack (`game::near_pick`).
    pub fn bonus_at_tick(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        self.bonus_hit(p, tick).or_else(|| match crate::game::near_pick(self, p, tick) {
            Some(crate::game::NearPick::Bonus(i)) => Some(i),
            _ => None,
        })
    }

    /// Bonus whose frame covers `p` (no slack).
    pub(crate) fn bonus_hit(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        self.world.bonuses.bonus_at(p, &self.sprites, &self.frame_sizes, self.bank.as_deref(), tick)
    }

    /// Order `hero` to walk to and pick up `bonus_idx` (or bend down at once if already in reach).
    pub fn order_collect_bonus(&mut self, hero: usize, bonus_idx: usize) -> bool {
        self.world.targets.cancel_pending(Some(hero));
        let Some(b) = self.world.bonuses.bonuses.get(bonus_idx) else {
            return false;
        };
        if b.collected || b.sprite.is_some_and(|si| self.sprites[si].hidden) {
            return false;
        }
        // Bonus vfunc `+0x6c` (`FUN_004a78c0`): a hero who cannot take it is not sent.
        if !self.can_collect_bonus(hero, bonus_idx) {
            return false;
        }
        let target = (b.x as f32, b.y as f32);
        match self.order_walk_to_pickup(hero, target, crate::world::BONUS_PICKUP_REACH, crate::world::BONUS_PICKUP_REACH) {
            Some(true) => self.start_pick_up(hero, bonus_idx),
            Some(false) => {
                self.world.bonuses.pending = Some((hero, bonus_idx));
                true
            }
            None => false,
        }
    }

    /// Visible active `BOOM` target under map point `p` at `self.actions.now`.
    pub fn target_at(&self, p: (f32, f32)) -> Option<usize> {
        self.target_at_tick(p, self.actions.now)
    }

    /// Visible active `BOOM` target under map point `p` at `tick`, or the nearest interactive /
    /// shootable one within the zoomed-out pick slack (`game::near_pick`).
    pub fn target_at_tick(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        self.target_hit(p, tick).or_else(|| match crate::game::near_pick(self, p, tick) {
            Some(crate::game::NearPick::Target(i)) => Some(i),
            _ => None,
        })
    }

    /// Target whose frame or outline covers `p` (no slack).
    pub(crate) fn target_hit(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        self.world.targets.target_at(p, &self.sprites, &self.frame_sizes, self.bank.as_deref(), tick)
    }

    /// True if hero sprite `hero` has `profile.cpf` skill `skill`.
    pub fn hero_has_skill(&self, hero: usize, skill: u32) -> bool {
        self.actions
            .heroes
            .get(&hero)
            .and_then(|h| h.stats.as_ref())
            .is_some_and(|st| st.has_skill(skill))
    }

    /// Resolve the walk-up interaction kind for `BOOM` target `target` with `hero`.
    pub fn target_interact_kind(
        &self,
        hero: usize,
        target: usize,
    ) -> Option<crate::world::TargetInteractKind> {
        self.world
            .targets
            .interact_kind(target, |sk| self.hero_has_skill(hero, sk), false)
    }

    /// Order `hero` to walk to and interact with `BOOM` `target_idx` using `kind`.
    pub fn order_interact_target(
        &mut self,
        hero: usize,
        target_idx: usize,
        kind: crate::world::TargetInteractKind,
    ) -> bool {
        if self.hero_down(hero) {
            return false;
        }
        {
            let Some(t) = self.world.targets.targets.get(target_idx) else {
                return false;
            };
            if !t.active || t.sprite.is_some_and(|si| self.sprites[si].hidden) {
                return false;
            }
        }
        // `FUN_004bb3a0`: walk onto the target's own point on its own area (`FUN_00582640`, element
        // 0x14 within the reach), then the action [bin].
        let reach = crate::world::target_reach(self.sprites[hero].motion.as_deref().is_some_and(|m| m.crouched));
        let interact_now = |s: &mut Scene| {
            s.cancel_actions(&[hero]);
            s.world.targets.cancel_pending(Some(hero));
            s.world.targets.events.push(crate::world::TargetEvent::Interact { target: target_idx, hero, kind });
            true
        };
        self.cancel_actions(&[hero]);
        self.drop_paused_walk(hero);
        match self.world.targets.approach.get(target_idx).copied().flatten() {
            Some((a, q)) => {
                let hpos = self.feet_of(hero);
                if (q.0 - hpos.0).hypot(q.1 - hpos.1) <= reach {
                    return interact_now(self);
                }
                self.order_move_into(&[hero], a, q, false) > 0
                    && self.world.targets.order_walk_to_interact_kind(hero, target_idx, kind)
            }
            None => {
                let t = &self.world.targets.targets[target_idx];
                let target_pos = (t.x as f32, t.y as f32);
                match self.order_walk_to_pickup(hero, target_pos, reach, reach) {
                    Some(true) => interact_now(self),
                    Some(false) => self.world.targets.order_walk_to_interact_kind(hero, target_idx, kind),
                    None => false,
                }
            }
        }
    }

    /// Walk point of each `BOOM` target (`TargetSystem::approach`): its `(x, y)` on its own walk area
    /// (`+0x24`, area `+0xe0`, layer `+0xde`, as `FUN_004bb3a0` passes them to `FUN_00582640`) [bin],
    /// snapped to the nearest free point of that area when it lies off the polygon (the H01 rope
    /// hangs on the tower-room wall) **[inf: how element 0x14 ends a walk to an off-area point]**.
    fn target_approaches(&self) -> Vec<Option<(usize, (f32, f32))>> {
        let Some(nav) = self.nav.as_ref() else { return Vec::new() };
        self.world
            .targets
            .targets
            .iter()
            .map(|t| {
                let a = nav.flat.get(usize::try_from(t.area).ok()?).copied().flatten()?;
                let p = (t.x as f32, t.y as f32);
                let q = nav.areas[a].nearest_free(p, nav.half, 96)?;
                Some((a, q))
            })
            .collect()
    }

    /// Walk point of each `SKRO` scroll (`ScrollSystem::approach`): its `(x, y)` on its own walk
    /// area (record `area` → `+0xe0`, layer `+0xde`, `FUN_004ba030`) as `FUN_004b26a0` walks to it
    /// [bin], snapped to the nearest free point of that area (as for `BOOM` targets) **[inf]**.
    fn scroll_approaches(&self) -> Vec<Option<(usize, (f32, f32))>> {
        let Some(nav) = self.nav.as_ref() else { return Vec::new() };
        self.world
            .scrolls
            .scrolls
            .iter()
            .map(|s| {
                let a = nav.flat.get(usize::try_from(s.area).ok()?).copied().flatten()?;
                let q = nav.areas[a].nearest_free((s.x as f32, s.y as f32), nav.half, 96)?;
                Some((a, q))
            })
            .collect()
    }

    /// True if `hero` is a named hero (`vfunc +0xf8`) who may deal with beggars.
    fn named_hero(&self, hero: usize) -> bool {
        self.actions
            .heroes
            .get(&hero)
            .and_then(|h| h.stats.as_ref())
            .is_some_and(|st| st.named)
    }

    /// Standing beggar that `hero` can pay right now except for the purse (`FUN_00470e50`
    /// without the 50 gold test): a named hero, the beggar alive, conscious, and holding no
    /// scroll (`+0x500 == 0`) [obs].
    pub fn beggar_for(&self, hero: usize, sprite: usize) -> bool {
        self.world.beggars.is_beggar(sprite)
            && !self.world.beggars.is_holding(sprite)
            && self.named_hero(hero)
            && !self.hero_down(hero)
            && self.actions.npcs.get(&sprite).is_some_and(|n| !n.down())
            && !self.sprites.get(sprite).is_none_or(|s| s.hidden)
    }

    /// Available band money (`FUN_00452030(1)`): `campaign_money + actions.purse` (floored at 0)
    /// during a campaign, or the mission-local `actions.purse` in standalone missions.
    pub fn band_money(&self) -> i32 {
        match self.campaign_money {
            Some(base) => base.saturating_add(self.actions.purse).max(0),
            None => self.actions.purse,
        }
    }

    /// Cursor over beggar `sprite` for `hero` (`FUN_00470f70`): `Some(true)` = give money (`0x67`),
    /// `Some(false)` = purse too light (`0x68`), `None` = not a beggar deal (generic cursor) [obs].
    pub fn beggar_cursor(&self, hero: usize, sprite: usize) -> Option<bool> {
        let b = self.world.beggars.is_beggar(sprite)
            && self.named_hero(hero)
            && self.actions.npcs.get(&sprite).is_some_and(|n| !n.down());
        b.then_some(self.band_money() >= crate::world::BEGGAR_PRICE)
    }

    /// Scroll that NPC `npc` holds (`AttachScrollToNPC`, `+0x500`) and `hero` could take by talking
    /// to it (`FUN_0048af40` `0x48b1b0` + `FUN_0048be40` `+0x500` branch, element `0xaf`): any live,
    /// conscious, unblipped, non-disabled NPC — including allied or hostile soldiers (`0x4a4aa0`
    /// `0x4a4bf6` delegates `+0x500 != 0` to `0x48af40`; `0x4a4c30` `0x4a4d51` falls through to
    /// `0x48be40` whenever `+0x500 != 0`, after refusing armoured bosses `vfunc +0xf8` for non-Robin
    /// heroes `vfunc +0x168`) [C].
    pub fn npc_scroll_for(&self, hero: usize, npc: usize) -> Option<usize> {
        let scroll = self.world.beggars.held_scroll(npc)?;
        let npc_st = self.actions.npcs.get(&npc)?;
        let hero_is_robin = self
            .sprites
            .get(hero)
            .is_some_and(|s| s.label.starts_with("RobinHood"));
        let ok = !self.hero_down(hero)
            && !self.hero_netted(hero)
            && !npc_st.down()
            && npc_st.netted.is_none()
            && !(npc_st.armoured && !hero_is_robin)
            && !(self.is_hostile_npc(npc) && self.is_blipped(npc))
            && !self.sprites.get(npc).is_none_or(|s| s.hidden)
            && self.world.scrolls.scrolls.get(scroll).is_some_and(|s| !(s.collected && s.consumable));
        ok.then_some(scroll)
    }

    /// Order `hero` to walk up to `npc` and take the scroll it holds (element `0xaf`; approach
    /// [`crate::world::NPC_SCROLL_REACH`]). During the hand-over the NPC stops and faces the hero
    /// (`FUN_0048be40` elements `0x7f` LockAI + `0x1b` TurnTo + `0x80` UnlockAI). The scroll is
    /// then taken like a ground pickup (`ScrollEvent::Collected` → script `IsTaken`) [C].
    pub fn order_take_npc_scroll(&mut self, hero: usize, npc: usize) -> Result<(), &'static str> {
        let scroll = self.npc_scroll_for(hero, npc).ok_or("holds no scroll to take")?;
        self.world.targets.cancel_pending(Some(hero));
        self.world.scrolls.pending = None;
        let Some(ns) = self.sprites.get(npc) else { return Err("not a character") };
        let target = ns.motion.as_deref().map_or((ns.pos.0 as f32, ns.pos.1 as f32), |m| m.pos);
        let hero_pos = self.feet_of(hero);
        match self.order_walk_to_pickup(hero, target, crate::world::NPC_SCROLL_REACH, crate::world::NPC_SCROLL_REACH) {
            Some(true) => {
                self.world.beggars.take_pending = None;
                let mut ai = std::mem::take(&mut self.ai);
                ai.halt_and_face(self, npc, hero_pos);
                self.ai = ai;
                let w = &mut self.world;
                w.beggars.take_now(hero, npc, scroll, &mut w.scrolls, &mut self.sprites);
                Ok(())
            }
            Some(false) => {
                self.world.beggars.take_pending = Some((hero, npc));
                let mut ai = std::mem::take(&mut self.ai);
                ai.halt_and_face(self, npc, hero_pos);
                self.ai = ai;
                Ok(())
            }
            None => Err("cannot reach"),
        }
    }

    /// Right click of `hero` on NPC `npc`, the beggar / held-scroll front of the context action
    /// (`FUN_00470e50` and `FUN_0048be40`'s `+0x500` branch). Returns `None` when neither applies
    /// and the generic context order should run:
    /// * an NPC holding a scroll (`AttachScrollToNPC`) hands it over, beggars included, whatever the
    ///   purse (`+0x500` is tested first) [obs];
    /// * a standing beggar facing a named hero (the give-money cursor `0x67` / `0x68`) is paid,
    ///   or, with under 50 in the band purse, nothing happens: `FUN_00470e50` returns 0 without
    ///   falling back to the generic action (`0x470ec3`) [obs]. Never a pickpocket or a punch.
    ///
    /// `modifier` (Shift) skips both, like the cursor.
    pub fn order_beggar_or_scroll(
        &mut self,
        hero: usize,
        npc: usize,
        modifier: bool,
    ) -> Option<Result<(), &'static str>> {
        if modifier {
            return None;
        }
        if self.npc_scroll_for(hero, npc).is_some() {
            return Some(self.order_take_npc_scroll(hero, npc));
        }
        if self.beggar_cursor(hero, npc).is_some() && !self.world.beggars.is_holding(npc) {
            return Some(self.order_give_money(hero, npc));
        }
        None
    }

    /// Order `hero` to give `beggar` 50 gold for information (element `0x71` → order 125) [obs].
    pub fn order_give_money(&mut self, hero: usize, beggar: usize) -> Result<(), &'static str> {
        if !self.world.beggars.is_beggar(beggar) {
            return Err("not a beggar");
        }
        if !self.beggar_for(hero, beggar) {
            return Err("cannot pay this beggar");
        }
        if self.band_money() < crate::world::BEGGAR_PRICE {
            return Err("not enough money");
        }
        if self.hero_netted(hero) {
            return Err("trapped in a net");
        }
        self.world.targets.cancel_pending(Some(hero));
        self.drop_paused_walk(hero);
        self.start_give_money(
            hero,
            beggar,
            crate::world::BEGGAR_REACH,
            crate::world::GIVE_MONEY_ANIM,
        );
        Ok(())
    }

    /// Order 125's key frame: the purse loses 50 and the beggar sells his information
    /// (case `0x11` of `FUN_00496510` → `FUN_00471090`) [obs]. Called from `crate::actions`.
    pub(crate) fn beggar_paid(&mut self, hero: usize, beggar: usize) {
        let price = crate::world::BEGGAR_PRICE;
        let near = crate::actions::ground_dist(self.feet_of(hero), self.feet_of(beggar))
            <= crate::world::BEGGAR_REACH * 2.0;
        if !near || !self.beggar_for(hero, beggar) || self.band_money() < price {
            return;
        }
        self.actions.purse -= price;
        self.actions.stolen.push((usize::MAX, -price));
        // `FUN_004ba4c0`: on the map and status (`+0x164`) still 0 (not revealed nor taken) [obs].
        let scrolls = &self.world.scrolls.scrolls;
        let Some((reveal, bark, priority)) = self.world.beggars.sell_info(beggar, |i| {
            scrolls.get(i).is_some_and(|s| !s.collected && s.status == 0)
        }) else {
            return;
        };
        for &(scroll, status) in &reveal {
            self.world.scrolls.set_status(scroll, status, &mut self.sprites);
            self.world.beggars.script_sync.push((scroll, status));
        }
        self.world.beggars.events.push(crate::world::BeggarEvent::Paid {
            hero,
            beggar,
            revealed: reveal.into_iter().map(|(s, _)| s).collect(),
            bark,
            priority,
        });
        // The beggar answers with order `0x109` (anim 265) facing the hero, then idles [obs].
        self.npc_beggar_thanks(beggar, hero);
    }

    fn apply_collected_bonuses(&mut self) {
        // Walk-to-collect orders that arrived: the hero takes what he can (`0x49795b`).
        for (hero, bonus) in self.world.bonuses.take_arrivals() {
            self.start_pick_up(hero, bonus);
        }
        for ev in self.world.bonuses.drain_action_effects() {
            let crate::world::BonusEvent::Collected { hero, kind, value, .. } = ev;
            self.apply_bonus_effect(hero, kind, value);
        }
    }

    pub fn drain_bonus_events(&mut self) -> Vec<crate::world::BonusEvent> {
        self.world.bonuses.drain_events()
    }

    /// `Some(true)` if `hero` is already within `reach` of `target`, `Some(false)` if walking
    /// toward `target` started, or `None` if `hero` cannot walk there.
    /// `approach`: how far from `target` an approach point in the hero's own walk area may lie
    /// (the arrival check must accept a stopped hero that far away).
    fn order_walk_to_pickup(&mut self, hero: usize, target: (f32, f32), reach: f32, approach: f32) -> Option<bool> {
        let Some(hs) = self.sprites.get(hero) else {
            return None;
        };
        if hs.kind != SpriteKind::Hero || hs.hidden || self.hero_down(hero) || self.hero_netted(hero) {
            return None;
        }
        let hpos = hs
            .motion
            .as_deref()
            .map_or((hs.pos.0 as f32, hs.pos.1 as f32), |m| m.pos);
        if crate::actions::ground_dist(hpos, target) <= reach {
            self.cancel_actions(&[hero]);
            return Some(true);
        }
        // An approach point within `approach` on the hero's own layer comes first: a wall mechanism
        // (H01 drawbridge rope, inside the tower room on layer 2) lies outside every walk area, and
        // the nearest free point overall can be on the ground below it (layer 0).
        let own = hs.motion.as_deref().and_then(|m| {
            let nav = self.nav.as_ref()?;
            nav.areas
                .iter()
                .enumerate()
                .filter(|(_, ar)| ar.layer == m.layer)
                .filter_map(|(a, ar)| {
                    let q = ar.nearest_free(target, nav.half, 96)?;
                    let d = crate::actions::ground_dist(q, target);
                    (d <= approach).then_some((d, a, q))
                })
                .min_by(|x, y| x.0.total_cmp(&y.0))
                .map(|(_, a, q)| (a, q))
        });
        if let Some((a, q)) = own {
            if (q.0 - hpos.0).hypot(q.1 - hpos.1) < 2.0 {
                self.cancel_actions(&[hero]);
                return Some(true);
            }
            return (self.order_move_into(&[hero], a, q, false) > 0).then_some(false);
        }
        let destination = self
            .nav
            .as_ref()
            .and_then(|nav| {
                let layer = hs.motion.as_deref().map(|m| m.layer);
                nav.resolve(target, layer, 96).map(|(_, p)| p)
            })
            .unwrap_or(target);
        (self.order_move(&[hero], destination, false) > 0).then_some(false)
    }

    /// Display `scroll_idx`'s text via `engine/src/text/`.
    pub fn show_scroll_text(
        &self,
        scroll_idx: usize,
        text_sys: &mut crate::text::TextSystem,
        popups: &mut crate::text::Popups,
    ) -> bool {
        self.world
            .scrolls
            .show_scroll_text(scroll_idx, &self.mission_name, text_sys, popups)
    }

    /// Switch a `TUPO`/`POUF` patch on/off (draw state, `FACE` cells, `WOAW` obstacles, `FARM` doors).
    pub fn set_patch_active(&mut self, patch_idx: usize, active: bool, tick: u64) -> bool {
        self.world.patches.set_patch_active(
            patch_idx,
            active,
            tick,
            &mut self.sprites,
            self.nav.as_mut(),
        )
    }

    /// `ActivatePatch` (#145, `0x550150`) semantics: on if off, off again only when repeatable.
    pub fn activate_patch(&mut self, patch_idx: usize, tick: u64) -> Option<bool> {
        self.world
            .patches
            .activate_patch(patch_idx, tick, &mut self.sprites, self.nav.as_mut())
    }

    pub fn set_patch_anim_active(&mut self, patch_idx: usize, active: bool) -> bool {
        self.world
            .patches
            .set_patch_anim_active(patch_idx, active, &mut self.sprites)
    }

    pub fn set_patch_flag_c(&mut self, patch_idx: usize, value: bool) -> bool {
        self.world.patches.set_patch_flag_c(patch_idx, value)
    }

    pub fn is_patch_active(&self, patch_idx: usize) -> bool {
        self.world.patches.is_patch_active(patch_idx)
    }

    /// Open or close a `FARM` gate/door directly (updating `NavMesh` reachability).
    pub fn set_gate_open(&mut self, gate_idx: usize, open: bool) -> bool {
        self.world
            .patches
            .set_gate_open(gate_idx, open, self.nav.as_mut())
    }

    pub fn is_gate_open(&self, gate_idx: usize) -> bool {
        self.world.patches.is_gate_open(gate_idx)
    }

    pub fn set_cart_active(&mut self, cart_idx: usize, active: bool) -> bool {
        self.world.carts.set_cart_active(cart_idx, active)
    }

    pub fn cart_at(&self, p: (f32, f32)) -> Option<usize> {
        self.world
            .carts
            .cart_at(p, &self.sprites, &self.frame_sizes, self.actions.now)
    }

    pub fn board_cart(&mut self, cart_idx: usize, hero: usize) -> bool {
        self.world
            .carts
            .board_cart(cart_idx, hero, &mut self.sprites)
    }

    pub fn disembark_cart(&mut self, cart_idx: usize, hero: usize) -> bool {
        self.world
            .carts
            .disembark_cart(cart_idx, hero, &mut self.sprites)
    }

    /// Active `WOAW` sight obstacles (patch-filtered level obstacles plus translated cart obstacles).
    pub fn active_sight_obstacles(&self) -> Vec<crate::formats::level::SightObstacle> {
        let mut obs: Vec<_> = self
            .level
            .obstacles
            .iter()
            .enumerate()
            .filter(|&(i, _)| self.world.patches.is_obstacle_enabled(i))
            .map(|(_, o)| o.clone())
            .collect();
        obs.extend(self.world.carts.sight_obstacles());
        obs
    }
}

/// Whose door locks character `i` is held to ([`crate::nav::DoorUser`]): heroes by their skills,
/// everyone else by class and mount. `ai` is passed apart because [`Scene::step`] takes it out of the scene
/// while it runs.
pub(crate) fn door_user(actions: &crate::actions::Actions, ai: &crate::ai::Ai, i: usize) -> crate::nav::DoorUser {
    use crate::nav::{Caps, DoorUser};
    if let Some(h) = actions.heroes.get(&i) {
        return h.stats.as_ref().map_or(Caps::ALL, |st| Caps::from_skills(&st.skills)).user;
    }
    if ai.npc_of(i).is_some_and(|k| ai.npcs[k].role == crate::ai::Role::Civilian) {
        return DoorUser::Civilian;
    }
    if actions.npcs.get(&i).is_some_and(|n| n.rider) { DoorUser::Rider } else { DoorUser::Soldier }
}

/// Copy only a mover's feet into the sprite (the anim is left to `crate::actions`).
fn sync_feet(s: &mut Sprite) {
    let Some(m) = s.motion.as_deref() else { return };
    let a = s.rhs.objects[s.object].anchor;
    s.pos = m.feet();
    s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32 - m.climb.lift.round() as i32);
    s.sort_y = s.pos.1;
}

/// Copy a hero's motion state into the plain sprite fields (position, group, idle clock).
fn sync_motion(s: &mut Sprite) {
    let Some(m) = s.motion.as_deref() else { return };
    let a = s.rhs.objects[s.object].anchor;
    s.pos = m.feet();
    // Jump arcs lift the sprite above its feet; doors into buildings hide it (`crate::climb`).
    s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32 - m.climb.lift.round() as i32);
    s.sort_y = s.pos.1;
    s.group = m.group;
    s.anim = m.anim;
    if let Some(v) = m.climb.vis_change {
        s.hidden = !v;
    }
    if !m.is_moving() {
        s.anim_start = m.anim_start;
    }
}

impl Scene {
    /// Whether sprite `sprite_idx` is currently blipped (drawn as a `Blip 00` grey silhouette,
    /// `actor+8` / `sprite+0x194`) [obs].
    pub fn is_blipped(&self, sprite_idx: usize) -> bool {
        self.blipped.get(sprite_idx).copied().unwrap_or(false)
    }

    /// Update the blipped state of `sprite_idx` (e.g. from `UnBlip`, `RecordUnBlip`, or hero sight).
    pub fn set_blipped(&mut self, sprite_idx: usize, blipped: bool) {
        if sprite_idx >= self.blipped.len() {
            if !blipped || sprite_idx >= self.sprites.len() {
                return;
            }
            self.blipped.resize(sprite_idx + 1, false);
        }
        self.blipped[sprite_idx] = blipped;
    }

    /// Mission actor record that spawned `sprite_idx`, if any.
    pub fn actor_of_sprite(&self, sprite_idx: usize) -> Option<&Actor> {
        let ai = self.sprite_actor.get(sprite_idx).copied().flatten()?;
        self.actors.get(ai)
    }

    /// Bank frame placement for `sprite_idx` at `tick`, swapping to `Blip00.rhs` (`"Blip 00"`)
    /// while the sprite is blipped (`FUN_005b5de0` / `FUN_005b5e00`, `sprite+0x194 != 0`) [obs].
    pub fn sprite_placement_at(&self, sprite_idx: usize, tick: u64) -> Option<Placement> {
        let s = self.sprites.get(sprite_idx)?;
        if self.is_blipped(sprite_idx)
            && let (Some(blip_rhs), Some(blip_table)) = (self.blip_rhs.as_deref(), self.blip_table.as_ref())
            && let Some(blip_obj) = blip_rhs.objects.first()
            && let Some(p) = blip_placement_at(s, blip_obj, blip_table, tick)
        {
            return Some(p);
        }
        if self.ambient_frozen(sprite_idx) {
            return s.placement_at(0);
        }
        s.placement_at(tick)
    }

    /// True when sprite `sprite_idx` is a map-clock FLIM element loop (`anim_start == 0`, not
    /// script-driven) whose Options animation toggle is off: it holds its first frame **[inf]**.
    pub fn ambient_frozen(&self, sprite_idx: usize) -> bool {
        let Some(Some(fx)) = self.ambient_fx.get(sprite_idx).copied() else {
            return false;
        };
        let on = if fx { self.effect_animations } else { self.background_animations };
        !on && self.sprites[sprite_idx].anim_start == 0
    }

    /// Ambient animation class of sprite `sprite_idx` (see [`Self::ambient_fx`]).
    pub fn ambient_class(&self, sprite_idx: usize) -> Option<bool> {
        self.ambient_fx.get(sprite_idx).copied().flatten()
    }

    /// Head point of character `sprite_idx` at `tick` (`FUN_00478e50`): lying when knocked out, dead
    /// or tied, crouched when its mover is crouched. See [`Sprite::head_point_at`].
    pub fn head_point(&self, sprite_idx: usize, tick: u64) -> Option<(f32, f32)> {
        let s = self.sprites.get(sprite_idx)?;
        let lying = self.is_down(sprite_idx)
            || self.actions.npcs.get(&sprite_idx).is_some_and(|n| matches!(n.state, crate::actions::NpcState::KnockedOut { .. }));
        let crouched = s.motion.as_deref().is_some_and(|m| m.crouched);
        let rider = self.actions.npcs.get(&sprite_idx).is_some_and(|n| n.rider);
        s.head_point_at(tick, lying, crouched, rider)
    }

    /// Bank frames to draw at `tick`, back to front (walkers are re-sorted by their current feet).
    pub fn placements(&self, tick: u64) -> impl Iterator<Item = (&Sprite, Placement)> {
        let mut v: Vec<(i32, &Sprite, Placement)> = self
            .sprites
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.hidden)
            .filter_map(|(i, s)| self.sprite_placement_at(i, tick).map(|p| (s.sort_y_at(tick), s, p)))
            .collect();
        v.sort_by_key(|e| e.0);
        v.into_iter().map(|(_, s, p)| (s, p))
    }

    /// Map point to centre the view on by default: the first hero start, else the map centre.
    pub fn default_focus(&self) -> (i32, i32) {
        self.mission
            .heroes
            .first()
            .map(|h| (h.x as i32, h.y as i32))
            .unwrap_or((
                self.backdrop.width as i32 / 2,
                self.backdrop.height as i32 / 2,
            ))
    }
}

/// FLIM element files holding effect loops (`Linfx`, `notfx`, `Cr01fx`, `yorkfx`, …): the `.rhs` stem
/// ends in `fx` (case-insensitive) **[inf]**.
fn is_fx_rhs(rhs: &str) -> bool {
    let stem = rhs.rsplit(['/', '\\']).next().unwrap_or(rhs);
    let stem = stem.strip_suffix(".rhs").or_else(|| stem.strip_suffix(".RHS")).unwrap_or(stem);
    stem.to_ascii_lowercase().ends_with("fx")
}

/// Resolve a blipped sprite's current frame from `Blip00.rhs` (`"Blip 00"`, `sprite+0x158/+0x160`),
/// preserving facing, animation id (with fallback to `STAND`/`IDLE_REST`), feet position, and lift.
fn blip_placement_at(
    s: &Sprite,
    blip_obj: &RhsObject,
    blip_table: &AnimTable,
    tick: u64,
) -> Option<Placement> {
    let pick_group = |anim_id: u16, dir: u8, fallback_walk: bool| -> Option<&RhsGroup> {
        let gi = blip_table
            .group(blip_obj, anim_id, dir)
            .or_else(|| fallback_walk.then(|| blip_table.group(blip_obj, anim::ids::WALK, dir)).flatten())
            .or_else(|| blip_table.group(blip_obj, anim::ids::STAND, dir))
            .or_else(|| blip_table.group(blip_obj, anim::ids::IDLE_REST, dir))
            .or_else(|| (!blip_obj.groups.is_empty()).then_some(0))?;
        blip_obj.groups.get(gi)
    };
    let a = blip_obj.anchor;
    if let Some(m) = s.motion.as_deref().filter(|m| m.is_moving()) {
        let g = pick_group(m.anim, m.dir, true)?;
        if g.frames.is_empty() {
            return None;
        }
        let f = &g.frames[m.frame % g.frames.len()];
        let (x, y) = m.feet();
        let lift = m.climb.lift.round() as i32;
        return Some(Placement {
            bank_frame: f.bank_frame,
            x: x - a.0 as i32 + f.x as i32,
            y: y - a.1 as i32 - lift + f.y as i32,
        });
    }
    let (g, pos, lift, t) = if let Some(w) = s.walk_state(tick) {
        let g = pick_group(s.anim, w.dir, true)?;
        let t = tick + s.walk.as_ref().map_or(0, |w| w.offset);
        (g, w.pos, 0, t)
    } else {
        let dir = if let Some(m) = s.motion.as_deref() {
            m.dir
        } else {
            let obj = s.object();
            (obj.groups
                .iter()
                .take(s.group)
                .filter(|g| g.anim_id == s.anim)
                .count()
                % 16) as u8
        };
        let lift = s.motion.as_deref().map_or(0, |m| m.climb.lift.round() as i32);
        let g = pick_group(s.anim, dir, false)?;
        (g, s.pos, lift, tick.saturating_sub(s.anim_start))
    };
    let fi = if s.anim_hold && t >= anim::group_ticks(g) {
        g.frames.len().checked_sub(1)?
    } else {
        anim::frame_index_at(g, t)?
    };
    let f = &g.frames[fi];
    Some(Placement {
        bank_frame: f.bank_frame,
        x: pos.0 - a.0 as i32 + f.x as i32,
        y: pos.1 - a.1 as i32 - lift + f.y as i32,
    })
}

/// Index of the `dir`-th group (facing, 0 = up, clockwise) showing animation `anim`.
fn group_index(obj: &RhsObject, anim: u16, dir: usize) -> Option<usize> {
    let idx: Vec<usize> = (0..obj.groups.len())
        .filter(|&i| obj.groups[i].anim_id == anim)
        .collect();
    (!idx.is_empty()).then(|| idx[dir % idx.len()])
}

/// Patrol walk for an actor standing (action 0/3) at the start of a mission path (BORG/OILE `path`).
/// **[inf]** The original AI drives patrols; walking the RAIL back and forth is the viewer's stand-in.
fn patrol(m: &Mission, a: &Actor, s: &Sprite, salt: u64) -> Option<Rc<Walk>> {
    if !matches!(a.kind, ActorKind::Soldier | ActorKind::Civilian) || !matches!(a.action, 0 | 3) {
        return None;
    }
    let path = m.paths.get(a.path? as usize)?;
    let pts: Vec<(i32, i32)> = path.iter().map(|w| (w.x as i32, w.y as i32)).collect();
    let route = Route::new(&pts)?;
    let table = AnimTable::new(s.object());
    let walk = &s.object().groups[table.group(s.object(), anim::ids::WALK, 0)?];
    let stride = Stride::new(walk);
    if stride.cycle_distance() <= 0.0 || route.length() < 1.0 {
        return None;
    }
    // Start where the actor stands: the path distance closest to its position.
    let start = (0..route.length() as u32)
        .min_by_key(|&d| {
            let (p, _) = route.at(d as f32);
            (p.0 - a.x as i32).pow(2) + (p.1 - a.y as i32).pow(2)
        })
        .unwrap_or(0) as f32;
    let per_tick = stride.cycle_distance() / stride.cycle_ticks() as f32;
    let offset = (start / per_tick) as u64 + (salt % 7);
    Some(Rc::new(Walk {
        route,
        stride,
        table,
        offset,
    }))
}

/// What to place for a character.
struct CharReq<'a> {
    kind: SpriteKind,
    stem: &'a str,
    label: String,
    pos: (i32, i32),
    dir: u8,
    /// Initial action from the mission = animation id (Game.exe plays `table[action] + facing`).
    action: u32,
}

/// Animation a character starts in: its mission action if the sprite has it, else standing (3),
/// else idle (0), else (e.g. "Longchamp Dead") its lowest animation id.
pub fn initial_anim(obj: &RhsObject, action: u32) -> Option<u16> {
    let t = AnimTable::new(obj);
    [action, anim::ids::STAND as u32, anim::ids::IDLE_REST as u32]
        .into_iter()
        .filter_map(|a| u16::try_from(a).ok())
        .find(|&a| t.has(a))
        .or_else(|| obj.groups.iter().map(|g| g.anim_id).min())
}

/// Character sprite (object 0 of `Characters/<stem>.rhs`), feet at `pos`.
fn character_sprite(
    loader: &mut RhsLoader,
    warnings: &mut Vec<String>,
    req: CharReq,
) -> Option<Sprite> {
    let CharReq {
        kind,
        stem,
        label,
        pos,
        dir,
        action,
    } = req;
    let Some(rhs) = loader.character_rhs(stem) else {
        warnings.push(format!("missing character {stem}.rhs"));
        return None;
    };
    let obj = rhs.objects.first()?;
    let anim = initial_anim(obj, action)?;
    let Some(gi) = AnimTable::new(obj)
        .group(obj, anim, dir)
        .or_else(|| group_index(obj, anim, dir as usize))
    else {
        warnings.push(format!("{stem}.rhs has no groups"));
        return None;
    };
    Some(Sprite {
        anim,
        walk: None,
        hidden: false,
        anim_start: 0,
        anim_hold: false,
        motion: None,
        kind,
        label,
        origin: (pos.0 - obj.anchor.0 as i32, pos.1 - obj.anchor.1 as i32),
        sort_y: pos.1,
        rhs: rhs.clone(),
        object: 0,
        group: gi,
        pos,
    })
}

struct RhsLoader<'a> {
    gd: &'a GameData,
    mode: u32,
    cache: HashMap<String, Option<Rc<Rhs>>>,
}

impl RhsLoader<'_> {
    fn load(&mut self, key: String, path: Option<PathBuf>) -> Option<Rc<Rhs>> {
        self.cache
            .entry(key)
            .or_insert_with(|| {
                let p = path?;
                match std::fs::read(&p)
                    .map_err(anyhow::Error::from)
                    .and_then(|d| Rhs::parse(&d))
                {
                    Ok(r) => Some(Rc::new(r)),
                    Err(e) => {
                        eprintln!("warning: {}: {e:#}", p.display());
                        None
                    }
                }
            })
            .clone()
    }
    fn map_rhs(&mut self, stem: &str) -> Option<Rc<Rhs>> {
        let p = self.gd.animation_path(stem, self.mode);
        self.load(format!("anim:{}", stem.to_ascii_lowercase()), p)
    }
    fn character_rhs(&mut self, stem: &str) -> Option<Rc<Rhs>> {
        let p = self.gd.character_path(stem);
        self.load(format!("char:{}", stem.to_ascii_lowercase()), p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn loads_emb01() {
        let Some(gd) = test_game_data() else { return };
        let s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        assert_eq!(
            s.sprites
                .iter()
                .filter(|s| s.kind == SpriteKind::Hero)
                .count(),
            5
        );
        let robin = s
            .sprites
            .iter()
            .find(|s| s.kind == SpriteKind::Hero && s.pos == (1007, 862))
            .unwrap();
        assert_eq!(robin.origin, (857, 712));
        assert!(s.sprites.windows(2).all(|w| w[0].sort_y <= w[1].sort_y));
        // animation advances
        let a: Vec<_> = (0..60)
            .filter_map(|t| robin.placement_at(t))
            .map(|p| p.bank_frame)
            .collect();
        assert!(a.iter().any(|&f| f != a[0]));
        // Mission action = animation id: the first start point is in action 3 (standing).
        assert_eq!(robin.anim, 3);
    }

    #[test]
    fn rendered_character_centres_pick_the_frontmost_actor() {
        let Some(gd) = test_game_data() else { return };
        let s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let candidates: Vec<usize> = s
            .actions
            .heroes
            .keys()
            .chain(s.actions.npcs.keys())
            .copied()
            .collect();
        assert!(!candidates.is_empty());
        for &i in &candidates {
            let sp = &s.sprites[i];
            let Some(frame) = sp.placement_at(0) else {
                continue;
            };
            let (w, h) = s.frame_sizes[frame.bank_frame as usize];
            let centre = (
                frame.x as f32 + w as f32 / 2.0,
                frame.y as f32 + h as f32 / 2.0,
            );
            let expected = candidates
                .iter()
                .copied()
                .filter(|&j| {
                    let other = &s.sprites[j];
                    !other.hidden
                        && !s
                            .actions
                            .npcs
                            .get(&j)
                            .is_some_and(|n| n.carried_by.is_some())
                        && sprite_contains_point(other, &s.frame_sizes, centre, 0, PICK_TOLERANCE)
                })
                .max_by_key(|&j| (s.sprites[j].sort_y_at(0), j))
                .unwrap();
            let picked = if s.actions.heroes.contains_key(&expected) {
                s.hero_at(centre, 0)
            } else {
                s.npc_at(centre, 0)
            };
            assert_eq!(
                picked,
                Some(expected),
                "click at frame centre for {}",
                s.sprites[i].label
            );
        }
    }

    #[test]
    fn fixed_heroes_and_patrols() {
        let Some(gd) = test_game_data() else { return };
        // H03: SCOT #2 has last = 4 -> Robin; the others get the default team without him.
        let s = Scene::load(&gd, "H03_Der_MK").unwrap();
        // SCOT start heroes only: H03's TOTO Marian is a hero sprite too, with a BOYZ actor.
        let heroes: Vec<&str> = (0..s.sprites.len())
            .filter(|&i| s.sprites[i].kind == SpriteKind::Hero && s.actor_of_sprite(i).is_none())
            .map(|i| s.sprites[i].label.split(" (").next().unwrap())
            .collect();
        assert_eq!(heroes.len(), 4);
        assert!(
            (0..s.sprites.len()).any(|i| s.sprites[i].kind == SpriteKind::Hero
                && s.actor_of_sprite(i).is_some_and(|a| a.kind == ActorKind::Pc)
                && s.sprites[i].label.starts_with("LadyMarian")),
            "H03's TOTO Marian loads as a hero"
        );
        let robin = s.sprites.iter().find(|x| {
            x.kind == SpriteKind::Hero
                && x.pos == {
                    let h = &s.mission.heroes[2];
                    (h.x as i32, h.y as i32)
                }
        });
        assert!(robin.unwrap().label.starts_with("RobinHood"));
        assert_eq!(heroes.iter().filter(|h| **h == "RobinHood").count(), 1);
        // H09: last = 2 -> Lady Marian
        let s = Scene::load(&gd, "H09_Not_VL").unwrap();
        assert!(
            s.sprites
                .iter()
                .any(|x| x.kind == SpriteKind::Hero && x.label.starts_with("LadyMarian"))
        );

        // Patrols (`crate::ai`): NPCs on RAIL paths walk them with movers in animation 6.
        let mut s = s;
        let walkers: Vec<usize> =
            s.ai.npcs
                .iter()
                .filter(|n| n.path.is_some())
                .map(|n| n.sprite)
                .collect();
        assert!(walkers.len() >= 20, "{}", walkers.len());
        let before: Vec<(i32, i32)> = walkers.iter().map(|&i| s.sprites[i].pos).collect();
        for t in 1..=25 {
            s.step(t);
        }
        let mut walking = 0;
        for (&i, b) in walkers.iter().zip(&before) {
            let w = &s.sprites[i];
            assert!(w.walk.is_none() && w.motion.is_some(), "{}", w.label);
            let moved = (((w.pos.0 - b.0).pow(2) + (w.pos.1 - b.1).pow(2)) as f32).sqrt();
            assert!(moved <= 260.0, "{} moved {moved}", w.label);
            if w.motion.as_ref().unwrap().is_moving() {
                walking += 1;
                assert!(
                    w.anim == anim::ids::WALK || w.anim == anim::ids::RUN,
                    "{} anim {}",
                    w.label,
                    w.anim
                );
                assert!(w.placement_at(26).is_some());
            }
        }
        assert!(walking >= 10, "{walking}");
        // Draw order stays sorted by the current feet.
        let ys: Vec<i32> = s.placements(300).map(|(sp, _)| sp.sort_y_at(300)).collect();
        assert!(ys.windows(2).all(|w| w[0] <= w[1]));
    }

    /// Simulate until every hero stops (or `max` ticks); returns the ticks used.
    fn run_until_idle(s: &mut Scene, start: u64, max: u64) -> u64 {
        let mut t = start;
        while t < start + max
            && s.sprites.iter().any(|x| {
                x.kind == SpriteKind::Hero && x.motion.as_ref().is_some_and(|m| m.is_moving())
            })
        {
            t += 1;
            s.step(t);
        }
        t - start
    }

    #[test]
    fn heroes_walk_and_run_to_orders() {
        let Some(gd) = test_game_data() else { return };
        let mut s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        let heroes = s.heroes();
        assert_eq!(heroes.len(), 5);
        let h = heroes[0];
        assert!(
            s.sprites[h].motion.as_ref().unwrap().area.is_some(),
            "hero start resolved to a walk area"
        );
        let start = s.sprites[h].pos;
        let target = (start.0 as f32 + 150.0, start.1 as f32 + 40.0);
        assert_eq!(s.order_move(&[h], target, false), 1);
        let path = s.sprites[h].motion.as_ref().unwrap().path.clone();
        let len = crate::nav::path_length(&path);
        let goal = path.last().unwrap().pos;
        // Walking: anim 6 while moving; the placement follows the motion.
        s.step(1);
        assert_eq!(s.sprites[h].anim, anim::ids::WALK);
        assert_eq!(
            s.sprites[h].object().groups[s.sprites[h].walk_state(1).unwrap().group].anim_id,
            anim::ids::WALK
        );
        let ticks = run_until_idle(&mut s, 1, 2000) + 1;
        let m = s.sprites[h].motion.as_ref().unwrap();
        assert!(!m.is_moving());
        assert_eq!(m.pos, goal);
        assert_ne!(s.sprites[h].anim, anim::ids::WALK, "idle after arrival");
        // 4 px per tick on average (walk cycle 88 px / 22 ticks), a little less while turning.
        let speed = len / ticks as f32;
        assert!((3.0..=4.2).contains(&speed), "walk speed {speed}");
        // Running back: anim 10, about 7 px per tick.
        let back = (start.0 as f32, start.1 as f32);
        assert_eq!(s.order_move(&[h], back, true), 1);
        let len = crate::nav::path_length(&s.sprites[h].motion.as_ref().unwrap().path);
        s.step(ticks + 1);
        assert_eq!(s.sprites[h].anim, anim::ids::RUN);
        let t2 = run_until_idle(&mut s, ticks + 1, 2000) + 1;
        let speed = len / t2 as f32;
        assert!((5.5..=7.3).contains(&speed), "run speed {speed}");
        // A group order spreads the heroes around the target.
        let n = s.order_move(&heroes, target, false);
        assert!(n >= 4, "{n} heroes got a path");
        run_until_idle(&mut s, 5000, 3000);
        let feet: Vec<(i32, i32)> = heroes.iter().map(|&i| s.sprites[i].pos).collect();
        for (i, a) in feet.iter().enumerate() {
            for b in &feet[i + 1..] {
                assert!(a != b, "two heroes on the same spot {a:?}");
            }
        }
    }

    #[test]
    fn heroes_change_layer_through_doors_and_stairs() {
        let Some(gd) = test_game_data() else { return };
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let h = s.heroes()[0];
        let nav = s.nav.as_ref().unwrap();
        let m = s.sprites[h].motion.as_ref().unwrap();
        let (fa, from) = (m.area.unwrap(), m.pos);
        // Nearest reachable point on another layer (area centre-ish free point).
        let mut best: Option<(f32, (f32, f32), u16)> = None;
        for (ai, a) in nav.areas.iter().enumerate() {
            if a.layer == m.layer {
                continue;
            }
            let c = ((a.bbox.0 + a.bbox.2) / 2.0, (a.bbox.1 + a.bbox.3) / 2.0);
            let Some(p) = a.nearest_free(c, nav.half, 40) else {
                continue;
            };
            let d = (p.0 - from.0).hypot(p.1 - from.1);
            if best.is_some_and(|b| d >= b.0) || nav.locate(p, None) != Some(ai) {
                continue;
            }
            if nav.find_path(fa, from, ai, p).is_some() {
                best = Some((d, p, a.layer));
            }
        }
        let (_, target, layer) = best.expect("some other layer reachable");
        eprintln!(
            "H01 hero {} at {:?} layer {} -> {target:?} layer {layer}",
            s.sprites[h].label, from, m.layer
        );
        assert_eq!(s.order_move(&[h], target, false), 1);
        run_until_idle(&mut s, 0, 5000);
        let m = s.sprites[h].motion.as_ref().unwrap();
        assert!(!m.is_moving());
        assert_eq!(m.layer, layer);
        assert!(
            (m.pos.0 - target.0).hypot(m.pos.1 - target.1) < 2.0,
            "{:?}",
            m.pos
        );
    }

    #[test]
    fn ground_water_elements_sort_behind_heroes() {
        let Some(gd) = test_game_data() else { return };
        let s = Scene::load(&gd, "Sherwood").unwrap();
        let hero_min_y = s
            .sprites
            .iter()
            .filter(|sp| sp.kind == SpriteKind::Hero)
            .map(|sp| sp.sort_y)
            .min()
            .unwrap();
        let bg_water_count = s
            .level
            .elements
            .iter()
            .filter(|e| e.poly.is_empty() && e.flags[2] == 0 && e.z == 0)
            .count();
        assert!(bg_water_count > 0, "expected background FLIM elements in sherwood");
        assert!(
            s.sprites.iter().any(|sp| sp.kind == SpriteKind::Element && sp.sort_y == i32::MIN + 1),
            "expected background elements to sort at i32::MIN + 1"
        );
        // Every background ground/water element appears before all heroes in placements().
        let order: Vec<SpriteKind> = s
            .placements(0)
            .filter(|(sp, _)| {
                (sp.kind == SpriteKind::Element && sp.sort_y == i32::MIN + 1)
                    || sp.kind == SpriteKind::Hero
            })
            .map(|(sp, _)| sp.kind)
            .collect();
        let first_hero = order.iter().position(|&k| k == SpriteKind::Hero).unwrap();
        let last_bg = order.iter().rposition(|&k| k == SpriteKind::Element).unwrap();
        assert!(last_bg < first_hero, "water/ground element sorted after hero (hero_min_y={hero_min_y})");
    }

    #[test]
    fn downed_hero_ignores_move_and_bonus_arrows_refill() {
        let Some(gd) = test_game_data() else { return };
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let h = s.heroes()[0];
        let p = s.feet_of(h);
        s.on_hero_hit(h, None, crate::actions::Hit { health: 0, ko: 1000 });
        assert!(s.hero_down(h));
        let nav = s.nav.as_ref().unwrap();
        let (ga, gp) = nav.resolve((p.0 + 40.0, p.1), None, 32).unwrap();
        assert_eq!(s.order_move_into(&[h], ga, gp, false), 0);
        assert!(!s.sprites[h].motion.as_deref().unwrap().is_moving());

        // Fresh scene with active hero collecting arrow bonus (kind 0).
        let mut s2 = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let robin = *s2
            .actions
            .heroes
            .keys()
            .find(|&&i| s2.sprites[i].label.starts_with("RobinHood"))
            .unwrap();
        let arrow_bonus = s2
            .world
            .bonuses
            .bonuses
            .iter()
            .position(|b| b.kind == 0)
            .expect("H01 arrow bonus");
        let bonus = &s2.world.bonuses.bonuses[arrow_bonus];
        let bp = (bonus.x as f32, bonus.y as f32);
        let ba = s2.nav.as_ref().unwrap().locate(bp, None);
        {
            let m = s2.sprites[robin].motion.as_deref_mut().unwrap();
            m.pos = bp;
            m.area = ba;
        }
        s2.sprites[robin].pos = (bonus.x as i32, bonus.y as i32);
        let slot = s2.actions.heroes[&robin]
            .stats
            .as_ref()
            .unwrap()
            .slots
            .iter()
            .position(|&id| id == crate::actions::ITEM_BOW)
            .unwrap();
        s2.actions.heroes.get_mut(&robin).unwrap().ammo[slot] = 2;
        assert!(s2.order_collect_bonus(robin, arrow_bonus));
        // He has them at the key frame of order 126, 18 ticks in (`0x49795b`) [bin + data].
        for t in 1..=30 {
            s2.step(t);
        }
        assert!(s2.actions.heroes[&robin].arrows() > 2);
    }

    #[test]
    fn fx_rhs_names_classify_effect_elements() {
        assert!(is_fx_rhs("Linfx") && is_fx_rhs("Cr01fx") && is_fx_rhs("yorkFX.rhs") && is_fx_rhs("Day/notfx"));
        assert!(!is_fx_rhs("Linriver") && !is_fx_rhs("Lin_pigs") && !is_fx_rhs("Linpatch"));
    }

    /// WP-4 / P3-1: Options animation toggles hold map-clock element loops on their first frame,
    /// split into `*fx` effects and other background elements.
    #[test]
    fn animation_toggles_freeze_ambient_elements() {
        let Some(gd) = test_game_data() else { return };
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        // An animated (multi-frame) element of each class.
        let animated = |s: &Scene, fx: bool| {
            (0..s.sprites.len()).find(|&i| {
                s.ambient_class(i) == Some(fx)
                    && s.sprites[i].anim_start == 0
                    && (1..400u64).any(|t| s.sprite_placement_at(i, t).map(|p| p.bank_frame) != s.sprite_placement_at(i, 0).map(|p| p.bank_frame))
            })
        };
        let (Some(bg), Some(fx)) = (animated(&s, false), animated(&s, true)) else {
            panic!("H01 should have animated background and fx elements");
        };
        let frame = |s: &Scene, i: usize, t: u64| s.sprite_placement_at(i, t).map(|p| p.bank_frame);
        let moves = |s: &Scene, i: usize| (1..400u64).any(|t| frame(s, i, t) != frame(s, i, 0));
        assert!(moves(&s, bg) && moves(&s, fx));
        s.background_animations = false;
        assert!(!moves(&s, bg) && moves(&s, fx), "background off freezes only background loops");
        s.background_animations = true;
        s.effect_animations = false;
        assert!(moves(&s, bg) && !moves(&s, fx), "effects off freezes only fx loops");
        // Characters are never frozen.
        let h = s.heroes()[0];
        assert!(!s.ambient_frozen(h));
    }

    /// WP-4 / P3-2: a rider's standing head point is `z + 60` instead of `z + 45` (`0x478c20`).
    #[test]
    fn rider_head_point_is_sixty_above_feet() {
        let Some(gd) = test_game_data() else { return };
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let Some(&g) = s.actions.npcs.keys().min() else { return };
        s.actions.npcs.get_mut(&g).unwrap().rider = false;
        let foot = s.head_point(g, 0).unwrap();
        s.actions.npcs.get_mut(&g).unwrap().rider = true;
        let ride = s.head_point(g, 0).unwrap();
        assert_eq!(foot.0, ride.0);
        assert!((foot.1 - ride.1 - (HEAD_Z_RIDER - HEAD_Z_STANDING)).abs() < 1e-3, "{foot:?} vs {ride:?}");
    }
}
