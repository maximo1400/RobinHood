//! Walk-area navigation: the `.rhp` STAT pathfinder graph, doors and lifts (see `notes/movement.md`).
//!
//! Confirmed from Game.exe (RHpathfinder.cpp):
//! * STAT holds, per layer → walk area → polygon (B = 0 outline, B = i hole i−1) → corner, a node with
//!   one quadrant mask per character size class, and directed edges between corners of the **same
//!   area** (loader `FUN_00558670`). An edge's cost is the corner-to-corner distance; its "extra" record
//!   says which quadrant is used at each end.
//! * A waypoint is the corner moved by the size-class box (6, 4) into the quadrant: 1 = (−,−),
//!   2 = (+,−), 4 = (+,+), 8 = (−,+) (`FUN_00553d20`). Masks 5 and 10 (saddle corners) are never
//!   expanded (`FUN_00556490`).
//! * A straight move is allowed when the character box (half size box − 1 = 5 × 3) swept along the
//!   segment does not cross the area outline or a hole (`FUN_00556990`, 64-px grid cells).
//! * Search (`FUN_005547c0`): direct line first; otherwise A* over the corner graph (`FUN_00556490`),
//!   the start and goal joined to the corners they can see; then every point whose neighbours see
//!   each other is dropped (string pulling).
//!
//! **[inf]** The graph has no edge between areas. Doors (FARM) and lift stops (` AZ `) are crossed by
//! chained orders in the game (`FUN_00467a50`); here a Dijkstra over door/stop ends picks the areas,
//! and the in-area search above fills each leg.

use crate::formats::chunk;
use crate::formats::level::{Level, Point, read_poly};
use crate::formats::reader::Reader;
use anyhow::{Context, Result};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

pub type Vec2 = (f32, f32);

/// Box of size class 0 (STAT `(f32, f32)` list, `DAT_006c0db8`): corner offset of waypoints.
pub const DEFAULT_BOX: Vec2 = (6.0, 4.0);
/// Grid cell used to bucket boundary edges (the game uses 64-px cells too).
const CELL: f32 = 64.0;

/// How two areas are joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// FARM door or gate outside buildings (type 0 default, 3 gate, 7).
    Door,
    /// FARM door of a building record (kind != 0): end `a` is the outside walk area, end `b` the
    /// building's hidden interior node ([`NavArea::interior`], `NavMesh::add_interior`). Game.exe
    /// ignores the door's stored side-B area (`FUN_0051b2a0` `0x51b4e4..0x51b51e`) **[bin]**.
    BuildingDoor,
    /// ` AZ ` lift stop; `kind` 1 stairs (`FUN_0046a900`), 2 ladder (`FUN_00469770`), 3 climbing wall
    /// (`FUN_0046a000`), dispatched on the lift area's `+0xf0` in `FUN_00467a50` case 0x13.
    Lift { kind: u8 },
    /// PPPP jump between two zones. `kind` 0: a jump up / drop down when the heights differ by 60 or
    /// more, else a hop; `kind` ≠ 0: always a hop (`FUN_0049dbc0`). PCs with the jump skill only.
    Jump { kind: u8 },
}

/// Who asks a door to let him through: the actor tests of `FUN_0051abe0` (door vtable `0x6790a4`
/// slot 0), used by the route planners `0x4f9a80` / `0x4fa080` and again at every crossing
/// (`FUN_00467a50` case 0x13) for every actor **[bin]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorUser {
    /// Player character: lock flag `+0x8c`; with `pick` (skill 0x1c, `FUN_0049d560`) a locked door
    /// also lets him plan through when it may be picked (`+0x8f`).
    Pc { pick: bool },
    /// Soldier on foot, the merry-men soldiers included (class 0x14): `+0x8d`.
    Soldier,
    /// Mounted soldier (vfunc `+0xf4`): `+0x8d`, but never a building door (types 1 / 2) nor a lift.
    Rider,
    /// Civilian (class 4): `+0x8e`, never a type-2 door; of the lifts only stairs (`FUN_0057de30`).
    Civilian,
}

/// What a character may cross besides doors, stairs and ladders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    /// Whose lock flags the doors on the route are asked with.
    pub user: DoorUser,
    /// PPPP jumps: player characters holding skill 0x16 "jump" (`0x51b870` calls `FUN_0049d560(0x16)`).
    pub jump: bool,
    /// Climbing walls (lift type 3, anims 19–24): skill 0x15 "climb" **[inf: only climbers have the anims]**.
    pub climb: bool,
    /// Standing on Little John's hands (PC posture 0x10, `crate::actions::legup`): the jump crossing
    /// test `0x51b870` then also lets the hero jump up onto an end flagged `+0x39` (see
    /// [`Link::legup`]) **[bin]**.
    pub legup: bool,
}

impl Caps {
    pub const ALL: Caps = Caps { user: DoorUser::Pc { pick: false }, jump: true, climb: true, legup: false };
    /// Soldiers on foot: doors, stairs and ladders only. Riders and civilians: [`Caps::npc`].
    pub const NPC: Caps = Caps { user: DoorUser::Soldier, jump: false, climb: false, legup: false };
    /// From a PC's skill ids (profile.cpf `+0x5c..+0x68`; names at `0x56c700`: 0x15 climb, 0x16 jump).
    pub fn from_skills(skills: &[u32]) -> Caps {
        Caps { user: DoorUser::Pc { pick: skills.contains(&0x1c) }, jump: skills.contains(&0x16), climb: skills.contains(&0x15), legup: false }
    }
    /// Caps of a soldier, rider or civilian.
    pub fn npc(user: DoorUser) -> Caps {
        Caps { user, ..Caps::NPC }
    }
    /// These caps from Little John's hands (`legup`), see [`Caps::legup`].
    pub fn with_legup(self, legup: bool) -> Caps {
        Caps { legup, ..self }
    }
    /// Whether a link entered from end `side` (0 = a, 1 = b) can be crossed: [`Link::start_ok`], or a
    /// leg-up jump ([`Link::legup`]) from Little John's hands.
    pub fn can_enter(&self, link: &Link, side: usize) -> bool {
        link.start_ok[side] || (self.legup && link.legup[side])
    }
    pub fn allows(&self, k: LinkKind) -> bool {
        match k {
            LinkKind::Jump { .. } => self.jump,
            LinkKind::Lift { kind: 3 } => self.climb,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LinkEnd {
    pub area: usize,
    pub pos: Vec2,
}

#[derive(Debug, Clone)]
pub struct Link {
    pub kind: LinkKind,
    pub a: LinkEnd,
    pub b: LinkEnd,
    /// Doorway point (FARM door `+0x94`), drawn in the overlay.
    pub door: Option<Vec2>,
    /// Usable one way only (`start_ok[0] != start_ok[1]`; see `start_ok` for which).
    pub oneway: bool,
    /// Whether the link can be entered from end `a` / end `b`.
    pub start_ok: [bool; 2],
    /// Jumps entered from end `a` / `b` that land on an end flagged `+0x39` (more than 40 above the
    /// take-off end, either zone flagged; `FUN_0051e800`): only a hero on Little John's hands (posture
    /// 0x10) may take them (`0x51b870`). `start_ok` is false for them [bin + inf: which end the test
    /// reads, see `add_jumps`].
    pub legup: [bool; 2],
    /// FARM / AZ door type (`door+0x88`): 4 = top lift stop, 5 = bottom stop, 0/3/7 doors, 1/2 building
    /// doors (`FUN_00467a50` case 0x13). 0 for jumps.
    pub stop: u8,
    /// PPPP jump heights `h` of end `a` and end `b` (0 for other links).
    pub heights: (i16, i16),
    /// Can be traversed (`NavMesh::set_door_enabled`; `SetDoorActivation` sets
    /// [`Self::trigger_active`] instead).
    pub enabled: bool,
    /// `FARM` door `+0x08` active flag (default `true` for non-door links).
    pub door_active: bool,
    /// `FARM` door lock flags `[+0x8c, +0x8d, +0x8e, +0x8f]` (`[locked_pc, locked_soldier,
    /// locked_civilian, lockpickable]`). All `false` for non-door links.
    pub door_flags: [bool; 4],
    /// Active flag (`+0x34`) of the door's trigger sector (`door+0xac`), set by `SetDoorActivation`
    /// (#191, `FUN_005787f0`). The sector query `FUN_004e89d0` skips inactive sectors, so the mouse
    /// pick `FUN_004debf0` never returns the door: no door highlight / cursor (`0x4d0df8`) and no
    /// click-through-door order (`0x4cc6a0`) **[obs]**. Nothing else reads it (the only access to
    /// `door+0xac` outside the loader is the #191 writer): the door traversal (`0x51abe0`) and route
    /// planning ignore it, so hero and NPC routes still cross the door **[obs]**. Scripts switch it
    /// when a cutaway opens (H01 `ZP04CentralBas`: gate 37 on, entrance gate 6 off; H02
    /// `prison02`: 83/84 on, 81/82 off), so the hot door follows the visible frame. `true` for
    /// every other link.
    pub trigger_active: bool,
}

/// One walk area with its corner graph.
#[derive(Debug, Clone)]
pub struct NavArea {
    pub layer: u16,
    /// Index inside its layer (STAT order).
    pub index: u16,
    /// Index in the flat (area + holes) list that actors and doors use (`level+0x4064`).
    pub flat: u16,
    pub outline: Vec<Vec2>,
    /// Static obstacles (hole `id` 0).
    pub holes: Vec<Vec<Vec2>>,
    /// Switchable obstacles: holes with a non-zero `id` bit (0x2, 0x8, 0x400 …). The shipped corner graph
    /// ignores them, so they are off by default **[inf: toggled by traps / patches at run time]**.
    pub switch_holes: Vec<(u32, Vec<Vec2>)>,
    pub bbox: (f32, f32, f32, f32),
    /// Corner waypoints (corner + quadrant offset).
    pub waypoints: Vec<Vec2>,
    /// adjacency: waypoint → (waypoint, cost)
    pub adj: Vec<Vec<(u32, f32)>>,
    /// Link ids with an end in this area.
    pub links: Vec<usize>,
    /// ` AZ ` lift type when this area is a lift shaft: 1 stairs, 2 ladder, 3 climbing wall (0 = none).
    pub lift: u8,
    /// Hidden inside of a building (FARM record with kind != 0, see `NavMesh::add_interior`): not a
    /// `STAT` area, never returned by point queries (`areas_at`, `locate`, `resolve`). Game.exe's
    /// building object has bit 13 set in its `+0x30` flags (`0x2003`, `FUN_0057e4d0`) **[bin]**.
    pub interior: bool,
    /// Building of an interior node: its index among the FARM records with kind != 0, the order
    /// `FUN_004ebc80` creates the building objects in (`GetBuilding` index, list `level+0x40c4`)
    /// **[inf: the list order]**.
    pub building: Option<usize>,
    edges: Vec<(Vec2, Vec2)>,
    grid: EdgeGrid,
}

#[derive(Debug, Clone, Default)]
struct EdgeGrid {
    x0: f32,
    y0: f32,
    w: usize,
    h: usize,
    cells: Vec<Vec<u32>>,
}

impl EdgeGrid {
    fn new(edges: &[(Vec2, Vec2)], bbox: (f32, f32, f32, f32)) -> EdgeGrid {
        let (x0, y0) = (bbox.0 - CELL, bbox.1 - CELL);
        let w = (((bbox.2 - x0) / CELL) as usize + 2).max(1);
        let h = (((bbox.3 - y0) / CELL) as usize + 2).max(1);
        let mut g = EdgeGrid { x0, y0, w, h, cells: vec![Vec::new(); w * h] };
        for (i, &(a, b)) in edges.iter().enumerate() {
            let (cx0, cy0, cx1, cy1) = g.range(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    g.cells[cy * w + cx].push(i as u32);
                }
            }
        }
        g
    }
    fn range(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> (usize, usize, usize, usize) {
        let c = |v: f32, o: f32, n: usize| (((v - o) / CELL).floor().max(0.0) as usize).min(n - 1);
        (c(x0, self.x0, self.w), c(y0, self.y0, self.h), c(x1, self.x0, self.w), c(y1, self.y0, self.h))
    }
}

/// A point of a computed path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathPoint {
    pub pos: Vec2,
    pub area: usize,
    pub layer: u16,
    /// Set when the segment from this point to the next crosses this link (door, lift stop).
    pub link: Option<usize>,
}

/// The walk areas of a level and how they connect.
#[derive(Debug, Clone)]
pub struct NavMesh {
    pub areas: Vec<NavArea>,
    pub links: Vec<Link>,
    /// Flat `FARM` door index (`GetGate(i)`) → link index in [`Self::links`], if connected.
    pub door_links: Vec<Option<usize>>,
    /// Flat (area + holes) index → nav area (holes map to `None`).
    pub flat: Vec<Option<usize>>,
    /// Waypoint offset box (size class 0).
    pub size: Vec2,
    /// Half extents of the swept box (size − 1).
    pub half: Vec2,
}

// ---------------------------------------------------------------- STAT graph (FUN_00558670)

struct RawNode {
    pos: Point,
    quads: Vec<u8>,
}
struct RawEdge {
    from: [u16; 4],
    to: [u16; 4],
    extras: Vec<u16>,
}
struct Extra {
    l1: Vec<u8>,
    l2: Vec<u8>,
}
struct StatGraph {
    sizes: Vec<Vec2>,
    /// [layer][area][polygon][corner]
    nodes: Vec<Vec<Vec<Vec<RawNode>>>>,
    edges: Vec<RawEdge>,
    extras: Vec<Option<Extra>>,
}

fn read_stat_graph(rhp: &[u8]) -> Result<StatGraph> {
    let (_, chunks) = chunk::read_container(rhp, b"MEUH")?;
    let c = chunks.iter().find(|c| &c.tag == b"STAT").context("no STAT chunk")?;
    let mut r = Reader::range(rhp, c.start, c.end);
    // Areas (already in Level; skipped here).
    for _ in 0..r.u16()? {
        for _ in 0..r.u16()? {
            r.u8()?;
            r.u32()?;
            read_poly(&mut r)?;
            r.list(|r| r.skip(8))?;
            r.u32()?;
            r.list(|r| {
                r.u32()?;
                read_poly(r).map(|_| ())
            })?;
        }
    }
    let sizes = r.list(|r| Ok((r.f32()?, r.f32()?)))?;
    let nodes = r.list(|r| {
        r.list(|r| {
            r.list(|r| {
                r.list(|r| {
                    let k = r.u16()? as usize;
                    let quads = r.bytes(k)?.to_vec();
                    let pos = (r.s16()?, r.s16()?);
                    r.skip(8 + 4)?; // offsets to the neighbouring corners, u32 (always 0)
                    r.list(|r| r.u16())?; // incoming edge ids
                    Ok(RawNode { pos, quads })
                })
            })
        })
    })?;
    let edges = r.list(|r| {
        let from = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
        let to = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
        r.skip(8)?; // f32 length, u32
        let extras = r.list(|r| r.u16())?;
        Ok(RawEdge { from, to, extras })
    })?;
    let extras = r.list(|r| {
        if r.u8()? == 0xFF {
            return Ok(None);
        }
        r.u8()?;
        let n = r.u16()? as usize;
        let l1 = r.bytes(n)?.to_vec();
        let n = r.u16()? as usize;
        let l2 = r.bytes(n)?.to_vec();
        Ok(Some(Extra { l1, l2 }))
    })?;
    r.expect_end("STAT")?;
    Ok(StatGraph { sizes, nodes, edges, extras })
}

/// Door record (`FUN_0051b2a0`): (x, y, area, layer) on each side.
struct RawDoor {
    kind: u8,
    active: bool,
    flags: [bool; 4],
    a: (Point, u16, u16),
    door: Point,
    b: (Point, u16, u16),
}

fn read_raw_door(r: &mut Reader) -> Result<RawDoor> {
    let kind = r.u8()?;
    let active = r.u8()? != 0;
    let f8c = r.u8()? != 0;
    let f8f = r.u8()? != 0;
    let f8d = r.u8()? != 0;
    let f8e = r.u8()? != 0;
    r.skip(4)?; // alt flags +0x90, +0x93, +0x91, +0x92
    read_poly(r)?;
    let a = ((r.s16()?, r.s16()?), r.u16()?, r.u16()?);
    let door = (r.s16()?, r.s16()?);
    let b = ((r.s16()?, r.s16()?), r.u16()?, r.u16()?);
    Ok(RawDoor { kind, active, flags: [f8c, f8d, f8e, f8f], a, door, b })
}

/// ` AZ ` lifts (`FUN_004ebbd0` → `FUN_0057e060`): `u16 area, u16, u8 type, poly, u16 n × door, u16`.
fn read_lifts(data: &[u8]) -> Result<Vec<(u16, u8, Vec<RawDoor>)>> {
    let mut r = Reader::new(data);
    let v = r.list(|r| {
        let area = r.u16()?;
        r.u16()?;
        let kind = r.u8()?;
        read_poly(r)?;
        let stops = r.list(read_raw_door)?;
        r.u16()?;
        Ok((area, kind, stops))
    })?;
    r.expect_end(" AZ ")?;
    Ok(v)
}

fn quad_offset(bit: u8, size: Vec2) -> Option<Vec2> {
    match bit {
        1 => Some((-size.0, -size.1)),
        2 => Some((size.0, -size.1)),
        4 => Some((size.0, size.1)),
        8 => Some((-size.0, size.1)),
        _ => None,
    }
}

fn to_f(p: Point) -> Vec2 {
    (p.0 as f32, p.1 as f32)
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

// ---------------------------------------------------------------- geometry

/// Convex hull (monotone chain), counter-clockwise in y-down screen terms irrelevant for SAT.
fn hull(mut pts: Vec<Vec2>) -> Vec<Vec2> {
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut h: Vec<Vec2> = Vec::with_capacity(pts.len() * 2);
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &Vec2>> = if pass == 0 { Box::new(pts.iter()) } else { Box::new(pts.iter().rev()) };
        for &p in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], p) <= 0.0 {
                h.pop();
            }
            h.push(p);
        }
        h.pop();
    }
    h
}

/// Separating-axis test: does segment `a`–`b` touch the convex polygon `poly`?
fn seg_hits_convex(a: Vec2, b: Vec2, poly: &[Vec2]) -> bool {
    let n = poly.len();
    let mut axes: Vec<Vec2> = (0..n)
        .map(|i| {
            let (p, q) = (poly[i], poly[(i + 1) % n]);
            (q.1 - p.1, p.0 - q.0)
        })
        .collect();
    axes.push((b.1 - a.1, a.0 - b.0));
    for (ax, ay) in axes {
        if ax == 0.0 && ay == 0.0 {
            continue;
        }
        let (mut pmin, mut pmax) = (f32::MAX, f32::MIN);
        for p in poly {
            let d = p.0 * ax + p.1 * ay;
            pmin = pmin.min(d);
            pmax = pmax.max(d);
        }
        let (da, db) = (a.0 * ax + a.1 * ay, b.0 * ax + b.1 * ay);
        if da.max(db) < pmin || da.min(db) > pmax {
            return false;
        }
    }
    true
}

fn in_poly(poly: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
    }
    inside
}

#[derive(Clone, Copy, PartialEq)]
struct Open(f32, u32);
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl NavArea {
    /// Point inside the outline and outside every hole (box not tested).
    pub fn contains(&self, p: Vec2) -> bool {
        p.0 >= self.bbox.0
            && p.0 <= self.bbox.2
            && p.1 >= self.bbox.1
            && p.1 <= self.bbox.3
            && in_poly(&self.outline, p)
            && !self.holes.iter().any(|h| in_poly(h, p))
    }

    /// Does the box (half extents `half`) swept from `a` to `b` stay clear of the area boundary?
    pub fn segment_free(&self, a: Vec2, b: Vec2, half: Vec2) -> bool {
        let corners = |p: Vec2| {
            [(p.0 - half.0, p.1 - half.1), (p.0 + half.0, p.1 - half.1), (p.0 + half.0, p.1 + half.1), (p.0 - half.0, p.1 + half.1)]
        };
        let mut pts = corners(a).to_vec();
        if a != b {
            pts.extend(corners(b));
        }
        let h = hull(pts);
        let (x0, y0, x1, y1) = h.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |m, p| {
            (m.0.min(p.0), m.1.min(p.1), m.2.max(p.0), m.3.max(p.1))
        });
        let g = &self.grid;
        let (cx0, cy0, cx1, cy1) = g.range(x0, y0, x1, y1);
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                for &ei in &g.cells[cy * g.w + cx] {
                    let (p, q) = self.edges[ei as usize];
                    if p.0.max(q.0) < x0 || p.0.min(q.0) > x1 || p.1.max(q.1) < y0 || p.1.min(q.1) > y1 {
                        continue;
                    }
                    if seg_hits_convex(p, q, &h) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Inside the area with the whole box clear of the boundary.
    pub fn point_free(&self, p: Vec2, half: Vec2) -> bool {
        self.contains(p) && self.segment_free(p, p, half)
    }

    /// Nearest free point within `radius` pixels (rings of 1 px), or `None`.
    pub fn nearest_free(&self, p: Vec2, half: Vec2, radius: i32) -> Option<Vec2> {
        if self.point_free(p, half) {
            return Some(p);
        }
        for r in 1..=radius {
            let mut best: Option<(f32, Vec2)> = None;
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let q = (p.0 + dx as f32, p.1 + dy as f32);
                    let d = (dx * dx + dy * dy) as f32;
                    if best.is_none_or(|b| d < b.0) && self.point_free(q, half) {
                        best = Some((d, q));
                    }
                }
            }
            if let Some((_, q)) = best {
                return Some(q);
            }
        }
        None
    }

    /// Shortest path inside this area (`FUN_005547c0` without the queueing): direct line, else A*
    /// over the corner graph, then string pulling. Both ends must be free points.
    pub fn find_path(&self, a: Vec2, b: Vec2, half: Vec2) -> Option<Vec<Vec2>> {
        if self.segment_free(a, b, half) {
            return Some(vec![a, b]);
        }
        let n = self.waypoints.len();
        let (start, goal) = (n as u32, n as u32 + 1);
        let goal_vis: HashSet<u32> =
            (0..n as u32).filter(|&i| self.segment_free(self.waypoints[i as usize], b, half)).collect();
        if goal_vis.is_empty() {
            return None;
        }
        let pos = |i: u32| if i == start { a } else if i == goal { b } else { self.waypoints[i as usize] };
        let mut g = vec![f32::INFINITY; n + 2];
        let mut prev = vec![u32::MAX; n + 2];
        let mut heap = BinaryHeap::new();
        g[start as usize] = 0.0;
        heap.push(Open(dist(a, b), start));
        let mut start_nbrs: Vec<(u32, f32)> = Vec::new();
        for i in 0..n as u32 {
            let w = self.waypoints[i as usize];
            if self.segment_free(a, w, half) {
                start_nbrs.push((i, dist(a, w)));
            }
        }
        while let Some(Open(_, u)) = heap.pop() {
            if u == goal {
                break;
            }
            let gu = g[u as usize];
            let nbrs: &[(u32, f32)] = if u == start { &start_nbrs } else { &self.adj[u as usize] };
            let mut relax = |v: u32, c: f32, heap: &mut BinaryHeap<Open>| {
                let nv = gu + c;
                if nv < g[v as usize] {
                    g[v as usize] = nv;
                    prev[v as usize] = u;
                    heap.push(Open(nv + dist(pos(v), b), v));
                }
            };
            for &(v, c) in nbrs {
                relax(v, c, &mut heap);
            }
            if goal_vis.contains(&u) {
                relax(goal, dist(pos(u), b), &mut heap);
            }
        }
        if prev[goal as usize] == u32::MAX {
            return None;
        }
        let mut pts = vec![b];
        let mut u = goal;
        while u != start {
            u = prev[u as usize];
            pts.push(pos(u));
        }
        pts.reverse();
        Some(smooth(pts, |p, q| self.segment_free(p, q, half)))
    }
}

/// String pulling as in `FUN_005547c0`: drop point i−1 whenever i−2 sees i.
fn smooth(mut pts: Vec<Vec2>, free: impl Fn(Vec2, Vec2) -> bool) -> Vec<Vec2> {
    let mut i = 2;
    while i < pts.len() {
        if free(pts[i - 2], pts[i]) {
            pts.remove(i - 1);
        } else {
            i += 1;
        }
    }
    pts
}

impl NavMesh {
    /// Build from a parsed level and the raw `.rhp` bytes (the graph is not kept by `Level`).
    pub fn build(level: &Level, rhp: &[u8]) -> Result<NavMesh> {
        let sg = read_stat_graph(rhp)?;
        let size = sg.sizes.first().copied().unwrap_or(DEFAULT_BOX);
        let half = (size.0 - 1.0, size.1 - 1.0);
        let mut areas = Vec::new();
        let mut flat = Vec::new();
        let mut by_la: HashMap<(usize, usize), usize> = HashMap::new();
        for (li, layer) in level.walk.layers.iter().enumerate() {
            for (ai, a) in layer.iter().enumerate() {
                let outline: Vec<Vec2> = a.poly.iter().map(|&p| to_f(p)).collect();
                let poly_f = |h: &crate::formats::level::Hole| h.poly.iter().map(|&p| to_f(p)).collect::<Vec<Vec2>>();
                let holes: Vec<Vec<Vec2>> = a.holes.iter().filter(|h| h.id == 0).map(poly_f).collect();
                let switch_holes: Vec<(u32, Vec<Vec2>)> = a.holes.iter().filter(|h| h.id != 0).map(|h| (h.id, poly_f(h))).collect();
                let mut edges = Vec::new();
                for poly in std::iter::once(&outline).chain(holes.iter()) {
                    for i in 0..poly.len() {
                        edges.push((poly[i], poly[(i + 1) % poly.len()]));
                    }
                }
                let bbox = outline.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |m, p| {
                    (m.0.min(p.0), m.1.min(p.1), m.2.max(p.0), m.3.max(p.1))
                });
                let grid = EdgeGrid::new(&edges, bbox);
                by_la.insert((li, ai), areas.len());
                flat.push(Some(areas.len()));
                flat.extend(std::iter::repeat_n(None, a.holes.len()));
                areas.push(NavArea {
                    layer: li as u16,
                    index: ai as u16,
                    flat: (flat.len() - 1 - a.holes.len()) as u16,
                    outline,
                    holes,
                    switch_holes,
                    bbox,
                    waypoints: Vec::new(),
                    adj: Vec::new(),
                    links: Vec::new(),
                    lift: 0,
                    interior: false,
                    building: None,
                    edges,
                    grid,
                });
            }
        }
        // Waypoints: (layer, area, polygon, corner, quadrant bit) → index in its area.
        let mut wp: HashMap<([u16; 4], u8), u32> = HashMap::new();
        for (li, l) in sg.nodes.iter().enumerate() {
            for (ai, a) in l.iter().enumerate() {
                let Some(&ni) = by_la.get(&(li, ai)) else { continue };
                for (bi, poly) in a.iter().enumerate() {
                    for (ci, node) in poly.iter().enumerate() {
                        let q = node.quads.first().copied().unwrap_or(0);
                        if q == 5 || q == 10 {
                            continue;
                        }
                        for bit in [1u8, 2, 4, 8] {
                            if q & bit == 0 {
                                continue;
                            }
                            let o = quad_offset(bit, size).unwrap();
                            let area = &mut areas[ni];
                            let key = ([li as u16, ai as u16, bi as u16, ci as u16], bit);
                            wp.insert(key, area.waypoints.len() as u32);
                            area.waypoints.push((node.pos.0 as f32 + o.0, node.pos.1 as f32 + o.1));
                        }
                    }
                }
            }
        }
        for a in &mut areas {
            a.adj = vec![Vec::new(); a.waypoints.len()];
        }
        // The game's nodes are corners; the quadrant only places the waypoint per edge end. Going round a
        // corner therefore switches between its waypoints of neighbouring quadrants (1-2, 2-4, 4-8, 8-1).
        for (&(key, bit), &u) in &wp {
            let next = if bit == 8 { 1 } else { bit << 1 };
            if let Some(&v) = wp.get(&(key, next)) {
                let area = &mut areas[by_la[&(key[0] as usize, key[1] as usize)]];
                let c = dist(area.waypoints[u as usize], area.waypoints[v as usize]);
                area.adj[u as usize].push((v, c));
                area.adj[v as usize].push((u, c));
            }
        }
        for e in &sg.edges {
            if e.from[..2] != e.to[..2] {
                continue; // never happens in the shipped data
            }
            let Some(&ni) = by_la.get(&(e.from[0] as usize, e.from[1] as usize)) else { continue };
            let Some(Some(x)) = e.extras.first().and_then(|&i| sg.extras.get(i as usize)) else { continue };
            // l2 belongs to the `from` corner, l1 to `to` (this pairing resolves more edges and none of them
            // crosses a static obstacle; the other one leaves blocked edges in every level).
            for (&q2, &q1) in x.l1.iter().zip(&x.l2) {
                let (Some(&u), Some(&v)) = (wp.get(&(e.from, q1)), wp.get(&(e.to, q2))) else { continue };
                let area = &mut areas[ni];
                let c = dist(area.waypoints[u as usize], area.waypoints[v as usize]);
                for (s, t) in [(u, v), (v, u)] {
                    if !area.adj[s as usize].iter().any(|&(w, _)| w == t) {
                        area.adj[s as usize].push((t, c));
                    }
                }
            }
        }
        let mut mesh = NavMesh { areas, links: Vec::new(), door_links: Vec::new(), flat, size, half };
        // FARM doors and gates. A building record's doors all lead into the building itself
        // (`FUN_0057e710` passes the building to `FUN_0051b2a0`), never onto a STAT walk area.
        let mut building_index = 0;
        for b in &level.buildings {
            let mut inner = Vec::new();
            for d in &b.doors {
                let raw = RawDoor {
                    kind: d.kind,
                    active: d.active,
                    flags: d.flags,
                    a: d.a,
                    door: d.door_point,
                    b: d.b,
                };
                if b.is_building {
                    if let Some(aa) = mesh.side_area(raw.a) {
                        inner.push((mesh.door_links.len(), aa, raw));
                    }
                    mesh.door_links.push(None);
                } else {
                    let link_idx = mesh.add_door(LinkKind::Door, &raw);
                    mesh.door_links.push(link_idx);
                }
            }
            if b.is_building {
                if !inner.is_empty() {
                    mesh.add_interior(building_index, &inner);
                }
                building_index += 1;
            }
        }
        if let Some(raw) = level.raw_chunk(" AZ ") {
            for (flat_idx, kind, stops) in read_lifts(&raw.data)? {
                if let Some(Some(a)) = mesh.flat.get(flat_idx as usize) {
                    mesh.areas[*a].lift = kind;
                }
                for s in &stops {
                    mesh.add_door(LinkKind::Lift { kind }, s);
                }
            }
        }
        if let Some(raw) = level.raw_chunk("PPPP") {
            mesh.add_jumps(&raw.data)?;
        }
        for (i, l) in mesh.links.iter().enumerate() {
            mesh.areas[l.a.area].links.push(i);
            if l.b.area != l.a.area {
                mesh.areas[l.b.area].links.push(i);
            }
        }
        Ok(mesh)
    }

    /// Resolve a door side: its stored (flat area, layer) when the point lies there, else the area
    /// that contains the point on that layer, else any area containing it.
    fn side_area(&self, (p, area, layer): (Point, u16, u16)) -> Option<usize> {
        let pos = to_f(p);
        if let Some(Some(a)) = self.flat.get(area as usize)
            && self.areas[*a].contains(pos)
        {
            return Some(*a);
        }
        let mut c = self.areas_at(pos);
        c.sort_by_key(|&a| self.areas[a].layer != layer);
        c.first().copied()
    }

    /// Hidden inside of building `building` (FARM kind != 0, see [`NavArea::building`]). In Game.exe the building is an
    /// area of the route graph: `FUN_0051b2a0` stores the building as every door's side B
    /// (`door+0x10`, `0x51b4e4..0x51b51e`) and lists the door in both the side-A area and the
    /// building (`FUN_0057d760` at `0x51b42e` / `0x51b521`); the stored side-B (area, layer) only
    /// picks the door polygon's draw layer **[bin]**. So a building with two or more doors is a
    /// passage, a single-door house a dead end, and no building door lands on a STAT walk area.
    /// Crossing a building door (`FUN_00467a50` case 0x13, types 1/2, `FUN_00469300`): going in =
    /// doorway `+0x94`, then the inside point `+0x20` (side B; type 2 plays action 0x26 there);
    /// coming out = doorway, then the outside point `+0x18` (side A) **[bin]**. Inside, a move order
    /// places the actor at its target at once (case 0x14, area bit 13; `climb::prepare`) **[bin]**.
    /// The engine adds a rectangle around the inside points as the hidden node (not a `STAT` area,
    /// ignored by point queries) and links each door to it as a `BuildingDoor`, so per-door locks,
    /// `SetDoorActivation` and the hide/show crossing (`climb::prepare`) apply **[eng]**.
    fn add_interior(&mut self, building: usize, doors: &[(usize, usize, RawDoor)]) {
        const MARGIN: f32 = 16.0;
        let bbox = doors.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |m, (_, _, d)| {
            let p = to_f(d.b.0);
            (m.0.min(p.0 - MARGIN), m.1.min(p.1 - MARGIN), m.2.max(p.0 + MARGIN), m.3.max(p.1 + MARGIN))
        });
        let outline = vec![(bbox.0, bbox.1), (bbox.2, bbox.1), (bbox.2, bbox.3), (bbox.0, bbox.3)];
        let edges: Vec<(Vec2, Vec2)> = (0..4).map(|i| (outline[i], outline[(i + 1) % 4])).collect();
        let grid = EdgeGrid::new(&edges, bbox);
        let ia = self.areas.len();
        self.areas.push(NavArea {
            layer: self.areas[doors[0].1].layer,
            index: u16::MAX,
            flat: u16::MAX,
            outline,
            holes: Vec::new(),
            switch_holes: Vec::new(),
            bbox,
            waypoints: Vec::new(),
            adj: Vec::new(),
            links: Vec::new(),
            lift: 0,
            interior: true,
            building: Some(building),
            edges,
            grid,
        });
        for &(di, aa, ref d) in doors {
            self.door_links[di] = Some(self.links.len());
            self.links.push(Link {
                kind: LinkKind::BuildingDoor,
                a: LinkEnd { area: aa, pos: to_f(d.a.0) },
                b: LinkEnd { area: ia, pos: to_f(d.b.0) },
                door: Some(to_f(d.door)),
                oneway: false,
                start_ok: [true, true],
                legup: [false, false],
                stop: d.kind,
                heights: (0, 0),
                enabled: true,
                door_active: d.active,
                door_flags: d.flags,
                trigger_active: true,
            });
        }
    }

    fn add_door(&mut self, kind: LinkKind, d: &RawDoor) -> Option<usize> {
        let (Some(aa), Some(ba)) = (self.side_area(d.a), self.side_area(d.b)) else { return None };
        let idx = self.links.len();
        self.links.push(Link {
            kind,
            a: LinkEnd { area: aa, pos: to_f(d.a.0) },
            b: LinkEnd { area: ba, pos: to_f(d.b.0) },
            door: Some(to_f(d.door)),
            oneway: false,
            start_ok: [true, true],
            legup: [false, false],
            stop: d.kind,
            heights: (0, 0),
            enabled: true,
            door_active: d.active,
            door_flags: d.flags,
            trigger_active: true,
        });
        Some(idx)
    }

    /// Enable or disable a `FARM` door/gate link by flat `FARM` door index (`SetDoorActivation`, #191).
    pub fn set_door_enabled(&mut self, door_idx: usize, enabled: bool) -> bool {
        let Some(Some(li)) = self.door_links.get(door_idx).copied() else { return false };
        if let Some(link) = self.links.get_mut(li) {
            link.enabled = enabled;
            true
        } else {
            false
        }
    }

    /// Set the trigger-sector active flag of a `FARM` door by flat door index (`SetDoorActivation`,
    /// #191; see [`Link::trigger_active`]).
    pub fn set_door_trigger(&mut self, door_idx: usize, active: bool) -> bool {
        let Some(Some(li)) = self.door_links.get(door_idx).copied() else { return false };
        if let Some(link) = self.links.get_mut(li) {
            link.trigger_active = active;
            true
        } else {
            false
        }
    }

    /// Update one lock flag (`slot`: `0`=+0x8c PC, `1`=+0x8d soldier, `2`=+0x8e civilian,
    /// `3`=+0x8f lockpickable) on a `FARM` door (`#186..#189`).
    ///
    /// Matches `Game.exe` (`0x579850`, `0x579880`, `0x5798a0`): clearing any of `+0x8c..+0x8e`
    /// also sets `door_active = true` (`door+0x08`).
    pub fn set_door_flag(&mut self, door_idx: usize, slot: usize, value: bool) -> bool {
        if slot >= 4 {
            return false;
        }
        let Some(Some(li)) = self.door_links.get(door_idx).copied() else { return false };
        if let Some(link) = self.links.get_mut(li) {
            link.door_flags[slot] = value;
            if slot <= 2 && !value {
                link.door_active = true;
            }
            true
        } else {
            false
        }
    }

    /// Replace all four lock flags `[+0x8c, +0x8d, +0x8e, +0x8f]` on a `FARM` door.
    pub fn set_door_flags(&mut self, door_idx: usize, flags: [bool; 4]) -> bool {
        let Some(Some(li)) = self.door_links.get(door_idx).copied() else { return false };
        if let Some(link) = self.links.get_mut(li) {
            link.door_flags = flags;
            true
        } else {
            false
        }
    }

    /// True if link `link_idx` is open for a normal PC (`FUN_0051abe0`: `enabled`, `door_active`,
    /// and for `Door | BuildingDoor`, `+0x8c` / `door_flags[0]` is clear).
    pub fn is_door_open_for_pc(&self, link_idx: usize) -> bool {
        let Some(link) = self.links.get(link_idx) else { return false };
        if !link.enabled || !link.door_active {
            return false;
        }
        match link.kind {
            LinkKind::Door | LinkKind::BuildingDoor => !link.door_flags[0],
            _ => true,
        }
    }

    /// Whether link `link_idx` lets `user` through (`FUN_0051abe0`, see [`DoorUser`]) **[bin]**. For a
    /// lock picker a locked door with `+0x8f` counts: he picks it on arrival (`crate::climb`).
    pub fn is_link_open(&self, link_idx: usize, user: DoorUser) -> bool {
        let Some(link) = self.links.get(link_idx) else { return false };
        if !link.enabled || !link.door_active {
            return false;
        }
        let [pc, soldier, civilian, _] = link.door_flags;
        match link.kind {
            LinkKind::Door | LinkKind::BuildingDoor => match user {
                DoorUser::Pc { pick } => !pc || (pick && self.is_door_lockpickable(link_idx)),
                DoorUser::Soldier => !soldier,
                DoorUser::Rider => !soldier && link.kind != LinkKind::BuildingDoor,
                DoorUser::Civilian => !civilian && link.stop != 2,
            },
            LinkKind::Lift { kind } => match user {
                DoorUser::Pc { .. } | DoorUser::Soldier => true,
                DoorUser::Rider => false,
                DoorUser::Civilian => kind == 1,
            },
            LinkKind::Jump { .. } => true,
        }
    }

    /// `FARM` door index of link `link_idx`.
    pub fn door_of_link(&self, link_idx: usize) -> Option<usize> {
        self.door_links.iter().position(|&l| l == Some(link_idx))
    }

    /// True if `link_idx` is locked for normal PCs (`+0x8c`) but lockpickable (`+0x8f`) by a PC
    /// with skill `0x1c` (Friar Tuck / Stuteley / MerryManB).
    pub fn is_door_lockpickable(&self, link_idx: usize) -> bool {
        let Some(link) = self.links.get(link_idx) else { return false };
        matches!(link.kind, LinkKind::Door | LinkKind::BuildingDoor)
            && link.enabled
            && link.door_active
            && link.door_flags[0]
            && link.door_flags[3]
    }

    /// PPPP (`FUN_004fb510`): `u16 n × {poly, u16 area, u16 id, u8 flag}` zones, then
    /// `u16 n × {end, end, u8 kind}`, end = `s16 x, y, h, s16 x, y, h, u16 zone` (`FUN_0051e230`). The game
    /// builds one link object per jump (`FUN_0051b6e0`, class 2) joining the midpoints of the two end
    /// segments, with path cost `|B − A| + 200`. Both directions can be jumped (`FUN_0049dbc0` has a
    /// jump-up and a drop-down sequence). `FUN_0051e800` flags an end (`+0x39`) that lies more than 40
    /// above the other one when either zone has its flag set (`+0x9c`) [bin]; the crossing test
    /// `0x51b870` lets a PC with skill 0x16 onto a flagged end only from posture 0x10, Little John's
    /// hands [bin]. The flag guards the **landing** (high) end: posture 0x10 only exists at the foot of
    /// the wall, and `FUN_0049dbc0` handles posture 0x10 only for jumps up (131 / 132) **[inf: the
    /// direction argument of `0x51b870` was not traced to a caller]**. So the jump up onto a flagged end
    /// needs a leg-up ([`Link::legup`]); the drop down from it is free.
    fn add_jumps(&mut self, data: &[u8]) -> Result<()> {
        let mut r = Reader::new(data);
        let zones = r.list(|r| {
            read_poly(r)?;
            let area = r.u16()?;
            r.u16()?;
            Ok((area, r.u8()?))
        })?;
        let end = |r: &mut Reader| -> Result<(Vec2, i16, u16)> {
            let (x0, y0, h0) = (r.s16()?, r.s16()?, r.s16()?);
            let (x1, y1, h1) = (r.s16()?, r.s16()?, r.s16()?);
            let zone = r.u16()?;
            Ok((((x0 as f32 + x1 as f32) / 2.0, (y0 as f32 + y1 as f32) / 2.0), ((h0 as i32 + h1 as i32) / 2) as i16, zone))
        };
        let jumps = r.list(|r| Ok((end(r)?, end(r)?, r.u8()?)))?;
        r.expect_end("PPPP")?;
        for ((pa, ha, za), (pb, hb, zb), kind) in jumps {
            let near = |p: Vec2| self.resolve(p, None, 12).map(|x| x.0);
            let (Some(aa), Some(ba)) = (near(pa), near(pb)) else { continue };
            if aa == ba {
                continue;
            }
            let flag = |z: u16| zones.get(z as usize).is_some_and(|z| z.1 != 0);
            let restricted = flag(za) || flag(zb);
            // Entering from a lands on b: closed when b is the flagged (high) end, and vice versa.
            let legup = [restricted && hb - ha > 40, restricted && ha - hb > 40];
            let start_ok = [!legup[0], !legup[1]];
            self.links.push(Link {
                kind: LinkKind::Jump { kind },
                a: LinkEnd { area: aa, pos: pa },
                b: LinkEnd { area: ba, pos: pb },
                door: None,
                oneway: jump_oneway(start_ok),
                start_ok,
                legup,
                stop: 0,
                heights: (ha, hb),
                enabled: true,
                door_active: true,
                door_flags: [false; 4],
                trigger_active: true,
            });
        }
        Ok(())
    }

    /// Areas whose polygon contains `p` (holes excluded).
    pub fn areas_at(&self, p: Vec2) -> Vec<usize> {
        (0..self.areas.len()).filter(|&i| !self.areas[i].interior && self.areas[i].contains(p)).collect()
    }

    /// Area for a click at map point `p`: the highest layer containing it (upper floors are drawn over
    /// the ground) **[inf]**; `prefer_layer` wins when it also contains `p`.
    pub fn locate(&self, p: Vec2, prefer_layer: Option<u16>) -> Option<usize> {
        let c = self.areas_at(p);
        if let Some(l) = prefer_layer
            && let Some(&a) = c.iter().find(|&&a| self.areas[a].layer == l)
        {
            return Some(a);
        }
        c.into_iter().max_by_key(|&a| (self.areas[a].layer, std::cmp::Reverse(a)))
    }

    /// Like [`locate`](Self::locate), returning a free target point; when `p` lies outside every area
    /// (or too close to a wall) the nearest free point within `radius` px is used.
    pub fn resolve(&self, p: Vec2, prefer_layer: Option<u16>, radius: i32) -> Option<(usize, Vec2)> {
        if let Some(a) = self.locate(p, prefer_layer)
            && let Some(q) = self.areas[a].nearest_free(p, self.half, radius)
        {
            return Some((a, q));
        }
        let r = radius as f32;
        let mut best: Option<(f32, usize, Vec2)> = None;
        for (i, a) in self.areas.iter().enumerate() {
            if a.interior || p.0 < a.bbox.0 - r || p.0 > a.bbox.2 + r || p.1 < a.bbox.1 - r || p.1 > a.bbox.3 + r {
                continue;
            }
            if let Some(q) = a.nearest_free(p, self.half, radius) {
                let d = dist(p, q) - a.layer as f32 * 0.01;
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, i, q));
                }
            }
        }
        best.map(|(_, a, q)| (a, q))
    }

    /// Area for an actor/hero start: stored flat index if it contains the point, else [`locate`](Self::locate).
    pub fn area_of(&self, p: Vec2, flat: i32, layer: u16) -> Option<usize> {
        if flat >= 0
            && let Some(Some(a)) = self.flat.get(flat as usize)
            && self.areas[*a].contains(p)
        {
            return Some(*a);
        }
        self.locate(p, Some(layer))
    }

    /// Full path from `from` (in area `fa`) to `to` (in area `ta`), through doors, lifts and jumps.
    pub fn find_path(&self, fa: usize, from: Vec2, ta: usize, to: Vec2) -> Option<Vec<PathPoint>> {
        self.find_path_caps(fa, from, ta, to, Caps::ALL)
    }

    /// [`find_path`](Self::find_path) using only the links `caps` allows.
    pub fn find_path_caps(&self, fa: usize, from: Vec2, ta: usize, to: Vec2, caps: Caps) -> Option<Vec<PathPoint>> {
        let half = self.half;
        let from = self.areas[fa].nearest_free(from, half, 16).unwrap_or(from);
        let to = self.areas[ta].nearest_free(to, half, 24)?;
        let mut banned: HashSet<(usize, usize)> = HashSet::new(); // (link end id, link end id) legs that failed
        for _ in 0..12 {
            let route = self.area_route(fa, from, ta, to, &banned, caps)?;
            // route: list of (area, a, b, crossing link) legs
            let mut out: Vec<PathPoint> = Vec::new();
            let mut failed = None;
            for leg in &route {
                let area = &self.areas[leg.area];
                let (Some(a), Some(b)) = (area.nearest_free(leg.a, half, 16), area.nearest_free(leg.b, half, 16)) else {
                    failed = Some((leg.ka, leg.kb));
                    break;
                };
                let Some(pts) = area.find_path(a, b, half) else {
                    failed = Some((leg.ka, leg.kb));
                    break;
                };
                for (i, p) in pts.into_iter().enumerate() {
                    if i == 0 && out.last().is_some_and(|l: &PathPoint| l.pos == p && l.area == leg.area) {
                        continue;
                    }
                    out.push(PathPoint { pos: p, area: leg.area, layer: area.layer, link: None });
                }
                if let Some(l) = leg.exit
                    && let Some(last) = out.last_mut()
                {
                    last.link = Some(l);
                }
            }
            match failed {
                None => return Some(out),
                Some(k) => {
                    banned.insert(k);
                }
            }
        }
        None
    }

    /// Path from `(fa, from)` through `enter_link` into its building interior, across to
    /// `exit_link`, and out to `(ta, to)` **[eng]**. Forces the route through the clicked passage
    /// even when an outdoor detour exists, and skips the interior via [`crate::climb`].
    #[allow(clippy::too_many_arguments)]
    pub fn find_path_through_passage(
        &self,
        fa: usize,
        from: Vec2,
        enter_link: usize,
        exit_link: usize,
        ta: usize,
        to: Vec2,
        caps: Caps,
    ) -> Option<Vec<PathPoint>> {
        if !self.is_link_open(enter_link, DoorUser::Pc { pick: false })
            || !self.is_link_open(exit_link, DoorUser::Pc { pick: false })
        {
            return None;
        }
        let enter = self.links.get(enter_link)?;
        let exit = self.links.get(exit_link)?;
        if enter.b.area != exit.b.area {
            return None;
        }
        let interior = self.areas.get(enter.b.area)?;
        if !interior.interior {
            return None;
        }
        let mut path = self.find_path_caps(fa, from, enter.a.area, enter.a.pos, caps)?;
        path.last_mut()?.link = Some(enter_link);
        if enter.b.pos == exit.b.pos {
            path.push(PathPoint {
                pos: enter.b.pos,
                area: enter.b.area,
                layer: interior.layer,
                link: Some(exit_link),
            });
        } else {
            path.push(PathPoint {
                pos: enter.b.pos,
                area: enter.b.area,
                layer: interior.layer,
                link: None,
            });
            path.push(PathPoint {
                pos: exit.b.pos,
                area: enter.b.area,
                layer: interior.layer,
                link: Some(exit_link),
            });
        }
        let tail = self.find_path_caps(exit.a.area, exit.a.pos, ta, to, caps)?;
        path.extend(tail);
        Some(path)
    }

    /// Dijkstra over link ends with straight-line costs inside areas.
    fn area_route(&self, fa: usize, from: Vec2, ta: usize, to: Vec2, banned: &HashSet<(usize, usize)>, caps: Caps) -> Option<Vec<Leg>> {
        if fa == ta && !banned.contains(&(START, GOAL)) {
            return Some(vec![Leg { area: fa, a: from, b: to, ka: START, kb: GOAL, exit: None }]);
        }
        // End id = link*2 + side; START / GOAL are special.
        let end = |k: usize| {
            let l = &self.links[k / 2];
            if k.is_multiple_of(2) { l.a } else { l.b }
        };
        let n = self.links.len() * 2;
        let mut g = vec![f32::INFINITY; n + 2];
        let mut prev = vec![usize::MAX; n + 2];
        let mut heap = BinaryHeap::new();
        let (s, t) = (n, n + 1);
        g[s] = 0.0;
        heap.push(Open(0.0, s as u32));
        while let Some(Open(gu, u)) = heap.pop() {
            let u = u as usize;
            if gu > g[u] {
                continue;
            }
            if u == t {
                break;
            }
            // Node k = standing at link end k after crossing into it. Walk to the ends / goal of that area.
            let (area, pos, uid) = if u == s {
                (fa, from, START)
            } else {
                let e = end(u);
                (e.area, e.pos, u)
            };
            let mut push = |v: usize, c: f32, heap: &mut BinaryHeap<Open>| {
                if gu + c < g[v] {
                    g[v] = gu + c;
                    prev[v] = u;
                    heap.push(Open(gu + c, v as u32));
                }
            };
            // Inside a building a move is instant (`climb::prepare`), so it costs nothing [inf].
            let walk = |p: Vec2| if self.areas[area].interior { 0.0 } else { dist(pos, p) };
            if area == ta && !banned.contains(&(uid, GOAL)) {
                push(t, walk(to), &mut heap);
            }
            for &li in &self.areas[area].links {
                let link = &self.links[li];
                if !self.is_link_open(li, caps.user) || !caps.allows(link.kind) {
                    continue;
                }
                for side in 0..2 {
                    let k = li * 2 + side;
                    let e = end(k);
                    if e.area != area || k == uid || banned.contains(&(uid, k)) || !caps.can_enter(link, side) {
                        continue;
                    }
                    // Walk to end k, then cross to the other side: node k^1, at the link's cost
                    // `+0x28` (length + `link_penalty`).
                    let cross = dist(e.pos, end(k ^ 1).pos) + link_penalty(link);
                    push(k ^ 1, walk(e.pos) + cross, &mut heap);
                }
            }
        }
        if prev[t] == usize::MAX {
            return None;
        }
        // Rebuild: node k was entered through end k^1.
        let mut chain = vec![t];
        let mut u = t;
        while u != s {
            u = prev[u];
            chain.push(u);
        }
        chain.reverse(); // s, k1, k2, ..., t
        let mut legs = Vec::new();
        let (mut area, mut pos, mut id) = (fa, from, START);
        for &k in &chain[1..] {
            if k == t {
                legs.push(Leg { area, a: pos, b: to, ka: id, kb: GOAL, exit: None });
            } else {
                let e = end(k ^ 1);
                legs.push(Leg { area, a: pos, b: e.pos, ka: id, kb: k ^ 1, exit: Some(k / 2) });
                let o = end(k);
                (area, pos, id) = (o.area, o.pos, k);
            }
        }
        Some(legs)
    }
}

const START: usize = usize::MAX - 1;
const GOAL: usize = usize::MAX;
/// Extra cost of a building door (types 1 / 2): `FUN_0051b2a0` stores `|+0x20 − +0x18| + 100.0`
/// (`[0x67755c]`) in the door's link cost `+0x28` (`0x51b5c5..0x51b621`) **[bin]**.
const BUILDING_DOOR_PENALTY: f32 = 100.0;
/// Extra cost of every other door type, gates and ` AZ ` lift stops (`FUN_0057e060` loads its stops
/// with `FUN_0051b2a0` too): `+ 50.0` (`[0x677484]`) **[bin]**.
const DOOR_PENALTY: f32 = 50.0;
/// Extra cost of a PPPP jump (`FUN_0051b6e0`: `|B − A| + 200.0`).
const JUMP_PENALTY: f32 = 200.0;

/// Cost added to a link's length by the route planner (the link's `+0x28` minus its length; the
/// planner's use of `+0x28` is **[inf]**).
fn link_penalty(link: &Link) -> f32 {
    match link.kind {
        LinkKind::Jump { .. } => JUMP_PENALTY,
        _ if matches!(link.stop, 1 | 2) => BUILDING_DOOR_PENALTY,
        _ => DOOR_PENALTY,
    }
}

struct Leg {
    area: usize,
    a: Vec2,
    b: Vec2,
    ka: usize,
    kb: usize,
    /// Link crossed after this leg.
    exit: Option<usize>,
}

/// Total length of a path.
pub fn path_length(p: &[PathPoint]) -> f32 {
    p.windows(2).map(|w| dist(w[0].pos, w[1].pos)).sum()
}

/// A PPPP jump is one-way when exactly one end may start it (either end, `0x51e800` drop rule).
pub(crate) fn jump_oneway(start_ok: [bool; 2]) -> bool {
    start_ok[0] != start_ok[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn jump_oneway_either_end() {
        assert!(jump_oneway([true, false]));
        assert!(jump_oneway([false, true]), "only end b may start the jump: still one-way");
        assert!(!jump_oneway([true, true]));
        assert!(!jump_oneway([false, false]));
        for name in LEVELS {
            let Some((_, nav)) = load(name) else { return };
            for l in nav.links.iter().filter(|l| matches!(l.kind, LinkKind::Jump { .. })) {
                assert_eq!(l.oneway, l.start_ok[0] != l.start_ok[1], "{name} {:?}", l.a.pos);
            }
        }
    }

    pub(crate) const LEVELS: [&str; 9] =
        ["Croisement01", "Croisement02", "Croisement03", "derby", "leicester", "lincoln", "nottingham", "sherwood", "york"];

    fn load(name: &str) -> Option<(Level, NavMesh)> {
        let gd = test_game_data()?;
        let rhp = gd.read(&["DATA", "Levels", &format!("{name}.rhp")]).unwrap();
        let lv = Level::parse(&rhp).unwrap();
        let nav = NavMesh::build(&lv, &rhp).unwrap();
        Some((lv, nav))
    }

    /// Small deterministic generator.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
        fn range(&mut self, lo: f32, hi: f32) -> f32 {
            lo + (hi - lo) * (self.next() as f32 / u32::MAX as f32 * 2.0).min(1.0)
        }
    }

    fn random_free(nav: &NavMesh, a: usize, rng: &mut Lcg) -> Option<Vec2> {
        let ar = &nav.areas[a];
        for _ in 0..400 {
            let p = (rng.range(ar.bbox.0, ar.bbox.2).round(), rng.range(ar.bbox.1, ar.bbox.3).round());
            if ar.point_free(p, nav.half) {
                return Some(p);
            }
        }
        None
    }

    #[test]
    fn graph_matches_geometry() {
        for name in LEVELS {
            let Some((_, nav)) = load(name) else { return };
            let wps: usize = nav.areas.iter().map(|a| a.waypoints.len()).sum();
            let free: usize = nav.areas.iter().map(|a| a.waypoints.iter().filter(|&&w| a.point_free(w, nav.half)).count()).sum();
            let edges: usize = nav.areas.iter().map(|a| a.adj.iter().map(|v| v.len()).sum::<usize>()).sum();
            let bad_edges: usize = nav
                .areas
                .iter()
                .map(|a| {
                    a.adj
                        .iter()
                        .enumerate()
                        .flat_map(|(u, v)| v.iter().map(move |&(w, _)| (u, w as usize)))
                        .filter(|&(u, w)| !a.segment_free(a.waypoints[u], a.waypoints[w], nav.half))
                        .count()
                })
                .sum();
            let kinds: Vec<String> = nav.links.iter().map(|l| format!("{:?}", l.kind)).collect();
            let mut kc = std::collections::BTreeMap::new();
            for k in kinds {
                *kc.entry(k).or_insert(0) += 1;
            }
            eprintln!("{name}: {} areas, {wps} waypoints ({free} free), {edges} edges ({bad_edges} blocked by box test), links {kc:?}", nav.areas.len());
            // The quadrant offsets put ~all corner waypoints in free space, and no graph edge (with the
            // swapped quadrant pairing, switchable holes off) crosses a static obstacle.
            assert!(free * 100 >= wps * 94, "{name}: {free}/{wps} waypoints free");
            assert!(bad_edges * 100 <= edges, "{name}: {bad_edges}/{edges} edges blocked");
            assert!(!nav.links.is_empty() || name == "Croisement02");
        }
    }

    /// Is every segment of `path` walkable: in-area segments stay inside the area (the corner graph
    /// edges come from the game and may graze walls by a pixel, so a 1 px box is used here), link
    /// segments join two areas through a door/lift.
    fn check_path(nav: &NavMesh, path: &[PathPoint]) -> Result<(), String> {
        for w in path.windows(2) {
            let (p, q) = (w[0], w[1]);
            if let Some(l) = p.link {
                let l = &nav.links[l];
                if !((l.a.area == p.area && l.b.area == q.area) || (l.b.area == p.area && l.a.area == q.area)) {
                    return Err(format!("link {l:?} does not join areas {} and {}", p.area, q.area));
                }
            } else {
                if p.area != q.area {
                    return Err(format!("area change {} -> {} without link at {:?}", p.area, q.area, p.pos));
                }
                let a = &nav.areas[p.area];
                if !a.contains(p.pos) || !a.contains(q.pos) || !a.segment_free(p.pos, q.pos, (1.0, 1.0)) {
                    return Err(format!("segment {:?} -> {:?} leaves area {}", p.pos, q.pos, p.area));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn paths_within_areas() {
        let mut rng = Lcg(7);
        for name in LEVELS {
            let Some((_, nav)) = load(name) else { return };
            let (mut ok, mut n) = (0, 0);
            for a in 0..nav.areas.len() {
                for _ in 0..12 {
                    let (Some(p), Some(q)) = (random_free(&nav, a, &mut rng), random_free(&nav, a, &mut rng)) else { continue };
                    n += 1;
                    match nav.find_path(a, p, a, q) {
                        Some(path) => {
                            check_path(&nav, &path).unwrap_or_else(|e| panic!("{name}: {e}"));
                            if !path.iter().all(|x| x.area == a) {
                                eprintln!("{name}: area {a} path detours through other areas");
                            }
                            assert_eq!(path.first().unwrap().pos, p);
                            assert_eq!(path.last().unwrap().pos, q);
                            ok += 1;
                        }
                        None => eprintln!("{name}: no path in area {a} {p:?} -> {q:?}"),
                    }
                }
            }
            eprintln!("{name}: {ok}/{n} in-area paths");
            assert!(ok * 100 >= n * 97, "{name}: {ok}/{n}");
        }
    }

    /// Areas reachable from `a` through links (one-way jumps respected).
    fn reachable(nav: &NavMesh, a: usize) -> Vec<bool> {
        let mut seen = vec![false; nav.areas.len()];
        let mut stack = vec![a];
        seen[a] = true;
        while let Some(x) = stack.pop() {
            for &li in &nav.areas[x].links {
                if !nav.is_door_open_for_pc(li) {
                    continue;
                }
                let l = &nav.links[li];
                let to = if l.a.area == x { l.start_ok[0].then_some(l.b.area) } else { l.start_ok[1].then_some(l.a.area) };
                if let Some(t) = to.filter(|&t| !seen[t]) {
                    seen[t] = true;
                    stack.push(t);
                }
            }
        }
        seen
    }

    #[test]
    fn paths_between_areas() {
        let mut rng = Lcg(11);
        let mut total_layer_changes = 0;
        for name in LEVELS {
            let Some((_, nav)) = load(name) else { return };
            let (mut ok, mut n, mut layer_changes) = (0, 0, 0);
            for _ in 0..200 {
                let a = rng.next() as usize % nav.areas.len();
                let b = rng.next() as usize % nav.areas.len();
                if a == b || !reachable(&nav, a)[b] {
                    continue;
                }
                let (Some(p), Some(q)) = (random_free(&nav, a, &mut rng), random_free(&nav, b, &mut rng)) else { continue };
                n += 1;
                match nav.find_path(a, p, b, q) {
                    Some(path) => {
                        check_path(&nav, &path).unwrap_or_else(|e| panic!("{name}: {e}"));
                        assert_eq!(path.first().unwrap().area, a);
                        assert_eq!(path.last().unwrap().area, b);
                        if path.windows(2).any(|w| w[0].layer != w[1].layer) {
                            layer_changes += 1;
                        }
                        ok += 1;
                    }
                    None => eprintln!("{name}: no path {a} {p:?} -> {b} {q:?}"),
                }
            }
            eprintln!("{name}: {ok}/{n} paths between connected areas, {layer_changes} change layer");
            assert!(ok * 100 >= n * 95, "{name}: {ok}/{n}");
            total_layer_changes += layer_changes;
        }
        assert!(total_layer_changes > 100);
    }

}
