//! STAT has no edges between areas. Dijkstra connects door and lift ends, then A* fills each leg using visible
//! corners. See notes/movement.md.
//! Corner graph — FUN_00558670 FUN_00553d20 FUN_00556490 FUN_00556990 FUN_005547c0
//! Between areas — FUN_004f9a80 FUN_004f9d60 FUN_00467a50

use crate::formats::chunk;
use crate::formats::level::{Level, Point, read_poly};
use crate::formats::reader::Reader;
use anyhow::{Context, Result};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

pub type Vec2 = (f32, f32);

/// DAT_006c0db8
pub const DEFAULT_BOX: Vec2 = (6.0, 4.0);
/// Grid cell used to bucket boundary edges (the game uses 64-px cells too).
const CELL: f32 = 64.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Door,
    /// FUN_0051b2a0 0x51b4e4..0x51b51e [bin]
    BuildingDoor,
    /// FUN_0046a900 FUN_00469770 FUN_0046a000 FUN_00467a50
    Lift { kind: u8 },
    /// FUN_0049dbc0
    Jump { kind: u8 },
}

/// FUN_0051abe0 0x6790a4 0x4f9a80 0x4fa080 FUN_00467a50 [bin]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorUser {
    /// FUN_0049d560
    Pc { pick: bool },
    /// Soldier on foot, the merry-men soldiers included (class 0x14): `+0x8d`.
    Soldier,
    /// Mounted soldier (vfunc `+0xf4`): `+0x8d`, but never a building door (types 1 / 2) nor a lift.
    Rider,
    /// Civilian (class 4): `+0x8e`, never a type-2 door; of the lifts only stairs (`FUN_0057de30`).
    Civilian,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub user: DoorUser,
    /// 0x51b870 FUN_0049d560
    pub jump: bool,
    /// Wall climbs (lift type 3): PCs with skill 0x15 only, `0x57de30` [bin]
    pub climb: bool,
    /// 0x51b870 [bin]
    pub legup: bool,
}

impl Caps {
    pub const ALL: Caps = Caps { user: DoorUser::Pc { pick: false }, jump: true, climb: true, legup: false };
    pub const NPC: Caps = Caps { user: DoorUser::Soldier, jump: false, climb: false, legup: false };
    /// From a PC's skill ids (profile.cpf `+0x5c..+0x68`; names at `0x56c700`: 0x15 climb, 0x16 jump).
    pub fn from_skills(skills: &[u32]) -> Caps {
        Caps { user: DoorUser::Pc { pick: skills.contains(&0x1c) }, jump: skills.contains(&0x16), climb: skills.contains(&0x15), legup: false }
    }
    pub fn npc(user: DoorUser) -> Caps {
        Caps { user, ..Caps::NPC }
    }
    pub fn with_legup(self, legup: bool) -> Caps {
        Caps { legup, ..self }
    }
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
    pub oneway: bool,
    pub start_ok: [bool; 2],
    /// FUN_0051e800 0x51b870 0x51e7ea [bin]
    pub legup: [bool; 2],
    /// FUN_00467a50
    pub stop: u8,
    pub heights: (i16, i16),
    /// Can be traversed (`NavMesh::set_door_enabled`; `SetDoorActivation` sets
    /// [`Self::trigger_active`] instead).
    pub enabled: bool,
    /// `FARM` door `+0x08` active flag (default `true` for non-door links).
    pub door_active: bool,
    pub door_flags: [bool; 4],
    /// Scripts switch it when a cutaway opens (H01 `ZP04CentralBas`: gate 37 on, entrance gate 6 off; H02
    /// `prison02`: 83/84 on, 81/82 off), so the hot door follows the visible frame.
    /// FUN_005787f0 FUN_004e89d0 FUN_004debf0 0x4d0df8 0x4cc6a0 [obs] 0x51abe0
    pub trigger_active: bool,
}

/// `0x556473` [bin]
const SWITCH_START: u32 = 0x5555_5555;

#[derive(Debug, Clone)]
pub struct NavArea {
    pub layer: u16,
    pub index: u16,
    /// Index in the flat (area + holes) list that actors and doors use (`level+0x4064`).
    pub flat: u16,
    pub outline: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
    /// Holes a patch opens and closes: one blocks while all bits of its mask are set in `switch_state` (`0x555a10`)
    /// [bin].
    pub switch_holes: Vec<(u32, Vec<Vec2>)>,
    /// Two bits per patch: the even one while it is off, the odd one while it is on (`0x556473`, `0x5559b0`) [bin].
    switch_state: u32,
    /// `adj` with every switched hole open; empty in an area without any.
    adj_open: Vec<Vec<(u32, f32)>>,
    pub bbox: (f32, f32, f32, f32),
    pub waypoints: Vec<Vec2>,
    pub adj: Vec<Vec<(u32, f32)>>,
    pub links: Vec<usize>,
    pub lift: u8,
    /// Hidden inside of a building (FARM record with kind != 0, see `NavMesh::add_interior`): not a `STAT`
    /// area, never returned by point queries (`areas_at`, `locate`, `resolve`).
    /// FUN_0057e4d0 [bin]
    pub interior: bool,
    /// Place in the level's building list, in file order (`0x4ebd2c..0x4ebd42`) [bin].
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathPoint {
    pub pos: Vec2,
    pub area: usize,
    pub layer: u16,
    pub link: Option<usize>,
}

#[derive(Debug, Clone)]
struct JumpZone {
    poly: Vec<Point>,
    flat: u16,
    restricted: bool,
    // Link, take-off side and cursor direction for jumps landing here.
    jumps: Vec<(usize, usize, bool)>,
}

/// A low jump: men on both sides of it can fight across (`FUN_00484870`) [bin].
#[derive(Debug, Clone)]
struct StrikeLine {
    areas: [usize; 2],
    /// Each end as it is stored; the two run in opposite directions.
    ends: [(Vec2, Vec2); 2],
    /// Height of the first point of each end (`+0x30`).
    heights: [i16; 2],
}

/// Two men on one end keep this far apart (`0x484cee`) [bin].
const LINE_PLACE_GAP: f32 = 15.0;

/// The nearest point of `p`–`q` to `at`, as a share of the way and as a place (`FUN_0060ba80`).
fn on_segment((p, q): (Vec2, Vec2), at: Vec2) -> (f32, Vec2) {
    let v = (q.0 - p.0, q.1 - p.1);
    let len2 = v.0 * v.0 + v.1 * v.1;
    let t = if len2 == 0.0 { 0.0 } else { (((at.0 - p.0) * v.0 + (at.1 - p.1) * v.1) / len2).clamp(0.0, 1.0) };
    (t, (p.0 + v.0 * t, p.1 + v.1 * t))
}

/// Highest step they fight across (`0x48491c`) [bin].
const STRIKE_LINE_RISE: i32 = 40;

#[derive(Debug, Clone)]
pub struct NavMesh {
    pub areas: Vec<NavArea>,
    pub links: Vec<Link>,
    pub door_links: Vec<Option<usize>>,
    jump_zones: Vec<JumpZone>,
    strike_lines: Vec<StrikeLine>,
    pub flat: Vec<Option<usize>>,
    pub size: Vec2,
    pub half: Vec2,
    /// Corner-graph distances from each link end, filled as routes need them; dropped when a patch switches a hole.
    walks: WalkCache,
    /// Directed building passages cheaper than walking straight between their outdoor ends.
    shortcuts: Vec<(Vec2, Vec2, f32)>,
}

/// Link end id -> its free start point and [`NavArea::distances_from`] table **[eng]**.
/// Also the priced walk between two link ends (`None`: no way).
#[derive(Default)]
struct WalkCache(std::sync::Mutex<HashMap<usize, std::sync::Arc<(Option<Vec2>, Vec<f32>)>>>, std::sync::Mutex<HashMap<(u32, u32), Option<f32>>>);

impl Clone for WalkCache {
    fn clone(&self) -> Self {
        WalkCache(std::sync::Mutex::new(self.0.lock().unwrap().clone()), std::sync::Mutex::new(self.1.lock().unwrap().clone()))
    }
}

impl std::fmt::Debug for WalkCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WalkCache")
    }
}

// FUN_00558670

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
    nodes: Vec<Vec<Vec<Vec<RawNode>>>>,
    edges: Vec<RawEdge>,
    extras: Vec<Option<Extra>>,
}

fn read_stat_graph(rhp: &[u8]) -> Result<StatGraph> {
    let (_, chunks) = chunk::read_container(rhp, b"MEUH")?;
    let c = chunks.iter().find(|c| &c.tag == b"STAT").context("no STAT chunk")?;
    let mut r = Reader::range(rhp, c.start, c.end);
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

/// FUN_0051b2a0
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

/// FUN_004ebbd0 FUN_0057e060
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
        for i in 0..pts.len() {
            let p = pts[if pass == 0 { i } else { pts.len() - 1 - i }];
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], p) <= 0.0 {
                h.pop();
            }
            h.push(p);
        }
        h.pop();
    }
    h
}

fn seg_hits_convex(a: Vec2, b: Vec2, poly: &[Vec2]) -> bool {
    let axes = poly.iter().zip(poly.iter().cycle().skip(1))
        .map(|(p, q)| (q.1 - p.1, p.0 - q.0))
        .chain(std::iter::once((b.1 - a.1, a.0 - b.0)));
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

pub(crate) fn in_poly(poly: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    let Some(mut b) = poly.last().copied() else { return false };
    for &a in poly {
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        b = a;
    }
    inside
}

#[derive(Clone, Copy, PartialEq)]
struct Open(f32, u32);

/// A queued step of `NavMesh::area_route`: reach node `v` from `u` (walk, then `extra`). Exact:
/// `g` is `v`'s cost; else `g` is `u`'s and the walk is still to be priced. `key` adds the goal
/// estimate.
struct Step {
    key: f32,
    g: f32,
    v: u32,
    u: u32,
    extra: f32,
    exact: bool,
}
impl PartialEq for Step {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Step {}
impl Ord for Step {
    fn cmp(&self, o: &Self) -> Ordering {
        o.key.total_cmp(&self.key).then(o.v.cmp(&self.v)).then(self.exact.cmp(&o.exact))
    }
}
impl PartialOrd for Step {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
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
    pub fn contains(&self, p: Vec2) -> bool {
        p.0 >= self.bbox.0
            && p.0 <= self.bbox.2
            && p.1 >= self.bbox.1
            && p.1 <= self.bbox.3
            && in_poly(&self.outline, p)
            && !self.holes.iter().any(|h| in_poly(h, p))
            && !self.closed_holes().any(|h| in_poly(h, p))
    }

    /// The switched holes that block now.
    pub fn closed_holes(&self) -> impl Iterator<Item = &Vec<Vec2>> {
        self.switch_holes.iter().filter(|(id, _)| self.switch_state & id == *id).map(|(_, h)| h)
    }

    /// The box `half` swept from `a` to `b` touches a switched hole that blocks now.
    fn hits_closed_hole(&self, a: Vec2, b: Vec2, half: Vec2) -> bool {
        self.closed_holes().any(|h| {
            let mut pts = Vec::with_capacity(8);
            for p in [a, b] {
                pts.extend([(p.0 - half.0, p.1 - half.1), (p.0 + half.0, p.1 - half.1), (p.0 + half.0, p.1 + half.1), (p.0 - half.0, p.1 + half.1)]);
            }
            let swept = hull(pts);
            (0..h.len()).any(|i| seg_hits_convex(h[i], h[(i + 1) % h.len()], &swept))
        })
    }

    fn filter_adj(&mut self, half: Vec2) {
        if self.switch_holes.is_empty() {
            return;
        }
        let w = &self.waypoints;
        self.adj = self.adj_open.iter().enumerate()
            .map(|(u, l)| l.iter().copied().filter(|&(v, _)| !self.hits_closed_hole(w[u], w[v as usize], half)).collect())
            .collect();
    }

    pub fn segment_free(&self, a: Vec2, b: Vec2, half: Vec2) -> bool {
        let corners = |p: Vec2| {
            [(p.0 - half.0, p.1 - half.1), (p.0 + half.0, p.1 - half.1), (p.0 + half.0, p.1 + half.1), (p.0 - half.0, p.1 + half.1)]
        };
        let (hx, hy) = (half.0.abs(), half.1.abs());
        let (x0, y0) = (a.0.min(b.0) - hx, a.1.min(b.1) - hy);
        let (x1, y1) = (a.0.max(b.0) + hx, a.1.max(b.1) + hy);
        // Build the exact swept hull only if an edge overlaps its bounding box.
        let mut swept = None;
        let g = &self.grid;
        let (cx0, cy0, cx1, cy1) = g.range(x0, y0, x1, y1);
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                for &ei in &g.cells[cy * g.w + cx] {
                    let (p, q) = self.edges[ei as usize];
                    if p.0.max(q.0) < x0 || p.0.min(q.0) > x1 || p.1.max(q.1) < y0 || p.1.min(q.1) > y1 {
                        continue;
                    }
                    let swept = swept.get_or_insert_with(|| {
                        let mut pts = corners(a).to_vec();
                        if a != b {
                            pts.extend(corners(b));
                        }
                        hull(pts)
                    });
                    if seg_hits_convex(p, q, swept) {
                        return false;
                    }
                }
            }
        }
        !self.hits_closed_hole(a, b, half)
    }

    /// The wall lines whose box comes within `reach` of `p`, those of switched holes while they block (`0x4ec487`,
    /// `0x4ecf98`).
    pub fn edges_near(&self, p: Vec2, reach: f32) -> Vec<(Vec2, Vec2)> {
        let (x0, y0, x1, y1) = (p.0 - reach, p.1 - reach, p.0 + reach, p.1 + reach);
        let g = &self.grid;
        let (cx0, cy0, cx1, cy1) = g.range(x0, y0, x1, y1);
        let mut found: Vec<u32> = (cy0..=cy1)
            .flat_map(|cy| (cx0..=cx1).flat_map(move |cx| &g.cells[cy * g.w + cx]))
            .copied()
            .collect();
        found.sort_unstable();
        found.dedup();
        let switched = self.closed_holes().flat_map(|h| (0..h.len()).map(|i| (h[i], h[(i + 1) % h.len()])));
        found.into_iter().map(|e| self.edges[e as usize]).chain(switched)
            .filter(|(a, b)| a.0.max(b.0) >= x0 && a.0.min(b.0) <= x1 && a.1.max(b.1) >= y0 && a.1.min(b.1) <= y1)
            .collect()
    }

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
                // Visit only the perimeter in the original row order (ties keep the first).
                let stride = if dy.abs() == r { 1 } else { 2 * r as usize };
                for dx in (-r..=r).step_by(stride) {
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

    /// Corner-graph distances from the free point `a` to every waypoint **[eng]** (for pricing
    /// many walks from one place; see [`NavArea::walk_from`]).
    fn distances_from(&self, a: Vec2, half: Vec2) -> Vec<f32> {
        let n = self.waypoints.len();
        let mut g = vec![f32::INFINITY; n];
        let mut heap: BinaryHeap<Open> = BinaryHeap::new();
        for (i, &w) in self.waypoints.iter().enumerate() {
            if self.segment_free(a, w, half) {
                g[i] = dist(a, w);
                heap.push(Open(g[i], i as u32));
            }
        }
        while let Some(Open(gu, u)) = heap.pop() {
            if gu > g[u as usize] {
                continue;
            }
            for &(v, c) in &self.adj[u as usize] {
                if gu + c < g[v as usize] {
                    g[v as usize] = gu + c;
                    heap.push(Open(gu + c, v));
                }
            }
        }
        g
    }

    /// Length of the walk from `a` (with its [`NavArea::distances_from`] `g`) to the free point `b`.
    fn walk_from(&self, a: Vec2, g: &[f32], b: Vec2, half: Vec2) -> Option<f32> {
        if self.segment_free(a, b, half) {
            return Some(dist(a, b));
        }
        let mut via: BinaryHeap<Open> =
            g.iter().enumerate().filter(|(_, d)| d.is_finite()).map(|(i, &d)| Open(d + dist(self.waypoints[i], b), i as u32)).collect();
        while let Some(Open(d, i)) = via.pop() {
            if self.segment_free(self.waypoints[i as usize], b, half) {
                return Some(d);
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
        let pos = |i: u32| if i == start { a } else if i == goal { b } else { self.waypoints[i as usize] };
        let mut g = vec![f32::INFINITY; n + 2];
        let mut prev = vec![u32::MAX; n + 2];
        // Queue potential start edges by the same A* key as confirmed edges. Only
        // test their swept boxes if popped. Keep indirect paths independently until
        // then: a blocked direct edge must never suppress a longer route. On equal
        // cost the direct edge wins, just as if relaxed first from the start.
        let mut heap: BinaryHeap<_> = self.waypoints.iter().enumerate()
            .map(|(i, &w)| (Open(dist(a, w) + dist(w, b), i as u32), true))
            .collect();
        while let Some((Open(_, u), direct)) = heap.pop() {
            if u == goal {
                break;
            }
            let k = u as usize;
            let w = self.waypoints[k];
            if direct {
                let cost = dist(a, w);
                if cost > g[k] || !self.segment_free(a, w, half) {
                    continue;
                }
                g[k] = cost;
                prev[k] = start;
            }
            let gu = g[k];
            let mut relax = |v: u32, c: f32| {
                let nv = gu + c;
                if nv < g[v as usize] {
                    g[v as usize] = nv;
                    prev[v as usize] = u;
                    heap.push((Open(nv + dist(pos(v), b), v), false));
                }
            };
            for &(v, c) in &self.adj[k] {
                relax(v, c);
            }
            // Likewise only test goal edges from expanded nodes.
            if self.segment_free(w, b, half) {
                relax(goal, dist(w, b));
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

/// FUN_005547c0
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
                    switch_state: SWITCH_START,
                    adj_open: Vec::new(),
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
        for a in areas.iter_mut().filter(|a| !a.switch_holes.is_empty()) {
            a.adj_open = a.adj.clone();
            a.filter_adj(half);
        }
        let mut mesh = NavMesh {
            areas, links: Vec::new(), jump_zones: Vec::new(), strike_lines: Vec::new(), door_links: Vec::new(), flat, size, half,
            walks: WalkCache::default(), shortcuts: Vec::new(),
        };
        // A building record's doors all lead into the building itself (`FUN_0057e710` passes the building to
        // `FUN_0051b2a0`), never onto a STAT walk area.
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
        for area in mesh.areas.iter().filter(|a| a.interior && a.links.len() > 1) {
            for &i in &area.links {
                let enter = &mesh.links[i];
                for &j in &area.links {
                    let exit = &mesh.links[j];
                    let cost = crossing_cost(enter) + crossing_cost(exit);
                    if cost < dist(enter.a.pos, exit.a.pos) {
                        mesh.shortcuts.push((enter.a.pos, exit.a.pos, cost));
                    }
                }
            }
        }
        Ok(mesh)
    }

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

    /// A building with two or more doors is a passage, a single-door house a dead end, and no building door
    /// lands on a STAT walk area.
    /// FUN_0051b2a0 0x51b4e4..0x51b51e FUN_0057d760 0x51b42e 0x51b521 [bin] FUN_00467a50 FUN_00469300 [eng]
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
            switch_state: SWITCH_START,
            adj_open: Vec::new(),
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

    /// Patch switch `n` of walk area `flat` goes `on` or off: opens and closes its holes. Returns the area and the
    /// holes that block from now on.
    /// `0x4d28e0`, `0x5559b0` [bin]
    pub fn switch_hole(&mut self, flat: u16, n: u32, on: bool) -> Option<(usize, Vec<Vec<Vec2>>)> {
        let ai = self.flat.get(flat as usize).copied().flatten()?;
        let area = &mut self.areas[ai];
        let old = area.switch_state;
        let pair = 0b11u32.checked_shl(2 * n)?;
        let state = old & !pair | (if on { 0b10 } else { 0b01 }) << (2 * n);
        if state == old {
            return None;
        }
        area.switch_state = state;
        area.filter_adj(self.half);
        self.walks = WalkCache::default();
        let area = &self.areas[ai];
        let closed = area.switch_holes.iter().filter(|(id, _)| state & id == *id && old & id != *id).map(|(_, h)| h.clone()).collect();
        Some((ai, closed))
    }

    pub fn set_door_trigger(&mut self, door_idx: usize, active: bool) -> bool {
        let Some(Some(li)) = self.door_links.get(door_idx).copied() else { return false };
        if let Some(link) = self.links.get_mut(li) {
            link.trigger_active = active;
            true
        } else {
            false
        }
    }

    /// 0x579850 0x579880 0x5798a0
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

    /// FUN_0051abe0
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

    /// FUN_0051abe0 [bin]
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

    pub fn door_of_link(&self, link_idx: usize) -> Option<usize> {
        self.door_links.iter().position(|&l| l == Some(link_idx))
    }

    pub fn is_door_lockpickable(&self, link_idx: usize) -> bool {
        let Some(link) = self.links.get(link_idx) else { return false };
        matches!(link.kind, LinkKind::Door | LinkKind::BuildingDoor)
            && link.enabled
            && link.door_active
            && link.door_flags[0]
            && link.door_flags[3]
    }

    pub(crate) fn in_jump_zone(&self, p: Vec2) -> bool {
        self.jump_zones.iter().any(|z| crate::formats::level::point_in_poly(&z.poly, p.0, p.1))
    }

    /// The jump zones (`PPPP`) as polygons.
    pub(crate) fn jump_zone_polys(&self) -> impl Iterator<Item = &[Point]> {
        self.jump_zones.iter().map(|z| z.poly.as_slice())
    }

    /// The jump zone at `p` with a jump into it from `area` ([`Self::jump_at`]).
    pub(crate) fn jump_zone_at(&self, area: usize, p: Vec2) -> Option<usize> {
        let from = |&(li, side, _): &(usize, usize, bool)| {
            let l = &self.links[li];
            (if side == 0 { l.a.area } else { l.b.area }) == area && l.enabled && (l.start_ok[side] || l.legup[side])
        };
        self.jump_zones.iter().position(|z| crate::formats::level::point_in_poly(&z.poly, p.0, p.1) && z.jumps.iter().any(from))
    }

    /// 0x4e2150 → 0x51e8e0 [bin]. A jump zone offers only jumps from the PC's
    /// current area. Rank them by squared distances to take-off and landing.
    /// 0x51e7d6..0x51e7ea calls 0x51b870 with (check_posture=0, allow_boost=1).
    /// The hint is shown even before mounting. Only traversal requires the hands.
    pub(crate) fn jump_at(&self, area: usize, feet: Vec2, p: Vec2) -> Option<(LinkEnd, bool)> {
        self.jump_pick(area, feet, p).map(|(li, side, up)| {
            let l = &self.links[li];
            (if side == 0 { l.b } else { l.a }, up)
        })
    }

    /// The jump that `p` means to somebody at `feet`: link, side it is taken from, and whether it leads up.
    pub(crate) fn jump_pick(&self, area: usize, feet: Vec2, p: Vec2) -> Option<(usize, usize, bool)> {
        let d2 = |a: Vec2, b: Vec2| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
        self.jump_zones.iter()
            .filter(|z| crate::formats::level::point_in_poly(&z.poly, p.0, p.1))
            .flat_map(|z| &z.jumps)
            .filter_map(|&(li, side, up)| {
                let l = &self.links[li];
                let (from, to) = if side == 0 { (l.a, l.b) } else { (l.b, l.a) };
                (from.area == area && l.enabled && (l.start_ok[side] || l.legup[side]))
                    .then(|| (d2(feet, from.pos) + d2(p, to.pos), (li, side, up)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, jump)| jump)
    }

    /// `FUN_00484870`: where a man in area `from` stands to fight one who is at `at` in area `to` across a low jump;
    /// `reach` is his `dist[2]` [bin].
    pub(crate) fn strike_line(&self, from: usize, to: usize, at: Vec2, reach: f32) -> Option<Vec2> {
        if from == to {
            return None;
        }
        let gap = |a: Vec2, b: Vec2| (a.0 - b.0).hypot(a.1 - b.1);
        let lerp = |(p, q): (Vec2, Vec2), t: f32| (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
        let (d, line, his) = self.strike_lines.iter()
            .filter_map(|l| {
                let his = (0..2).find(|&k| l.areas[k] == to && l.areas[1 - k] == from)?;
                let e = l.ends[his];
                Some((gap(on_segment(e, at).1, at), l, his))
            })
            .filter(|x| x.0 < reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let (theirs, own) = (line.ends[his], line.ends[1 - his]);
        let rise = (i32::from(line.heights[0]) - i32::from(line.heights[1])).abs();
        if rise > STRIKE_LINE_RISE || d + gap(lerp(theirs, 0.5), lerp(own, 0.5)) > reach {
            return None;
        }
        // As far from the end of his own as the other is from the start of theirs (`0x43edc1..0x43ee69`).
        let len = gap(own.0, own.1).max(0.001);
        Some(lerp((own.1, own.0), (on_segment(theirs, at).0 * gap(theirs.0, theirs.1) / len).min(1.0)))
    }

    /// `FUN_00484bb0`: the place on his end of a low jump for a man at `me`, 15 px from the others there. `me` and
    /// `foe` are area and place [bin].
    pub(crate) fn place_on_line(&self, me: (usize, Vec2), foe: (usize, Vec2), reach: f32, others: &[Vec2]) -> Option<Vec2> {
        self.strike_line(me.0, foe.0, foe.1, reach)?;
        let (line, own) = self.strike_lines.iter()
            .filter_map(|l| {
                let own = (0..2).find(|&k| l.areas[k] == me.0 && l.areas[1 - k] == foe.0)?;
                Some((l, own))
            })
            .min_by(|a, b| {
                let gap = |(l, own): &(&StrikeLine, usize)| {
                    let q = on_segment(l.ends[1 - own], foe.1).1;
                    (q.0 - foe.1.0).hypot(q.1 - foe.1.1)
                };
                gap(a).total_cmp(&gap(b))
            })?;
        let (p, q) = line.ends[own];
        let len = (q.0 - p.0).hypot(q.1 - p.1).max(0.001);
        let at = |t: f32| (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
        let apart = LINE_PLACE_GAP / len;
        let taken: Vec<f32> = others.iter().map(|&o| on_segment((p, q), o).0).collect();
        let free = |t: f32| (0.0..=1.0).contains(&t) && taken.iter().all(|o| (t - o).abs() >= apart * 0.999);
        let mine = on_segment((p, q), me.1).0;
        std::iter::once(mine)
            .chain(taken.iter().flat_map(|o| [o - apart, o + apart]))
            .filter(|&t| free(t))
            .min_by(|a, b| (a - mine).abs().total_cmp(&(b - mine).abs()))
            .map(at)
    }

    /// `FUN_0044dd70`: the way `other` would take from `from` to him ends for `user` before the first door, lift or
    /// jump that is not for `user` [bin]. `None` without any way, or if nothing on it holds `user` up.
    pub(crate) fn last_reach(&self, from: (usize, Vec2), to: (usize, Vec2), other: Caps, user: Caps) -> Option<(usize, Vec2)> {
        for p in self.find_path_caps(from.0, from.1, to.0, to.1, other)? {
            let Some(l) = p.link.map(|l| &self.links[l]) else { continue };
            let side = usize::from(l.a.area != p.area);
            if !user.allows(l.kind) || !user.can_enter(l, side) || !p.link.is_some_and(|k| self.is_link_open(k, user.user)) {
                return Some((p.area, if side == 0 { l.a.pos } else { l.b.pos }));
            }
        }
        None
    }

    fn add_jumps(&mut self, data: &[u8]) -> Result<()> {
        let mut r = Reader::new(data);
        self.jump_zones = r.list(|r| {
            let poly = read_poly(r)?;
            let flat = r.u16()?;
            r.u16()?;
            Ok(JumpZone { poly, flat, restricted: r.u8()? != 0, jumps: Vec::new() })
        })?;
        let end = |r: &mut Reader| -> Result<(Vec2, i16, i16, usize, (Vec2, Vec2))> {
            let (x0, y0, h0) = (r.s16()?, r.s16()?, r.s16()?);
            let (x1, y1, h1) = (r.s16()?, r.s16()?, r.s16()?);
            let zone = r.u16()? as usize;
            let pos = ((x0 as f32 + x1 as f32) / 2.0, (y0 as f32 + y1 as f32) / 2.0);
            Ok((pos, ((h0 as i32 + h1 as i32) / 2) as i16, h0, zone, ((x0.into(), y0.into()), (x1.into(), y1.into()))))
        };
        let mut jumps = r.list(|r| Ok((end(r)?, end(r)?, r.u8()?)))?;
        r.expect_end("PPPP")?;
        // [eng] Append previously omitted links so existing saved path indices stay stable.
        let near = |p| self.resolve(p, None, 12).map(|x| x.0);
        jumps.sort_by_cached_key(|(a, b, _)| !matches!((near(a.0), near(b.0)), (Some(x), Some(y)) if x != y));
        for ((pa, ha, za, to_b, ea), (pb, hb, zb, to_a, eb), kind) in jumps {
            // 0x4fb69c..0x4fb6e6 [bin]: an end references the OTHER end's zone.
            // Screen coordinates alone put both ends of Nottingham jump 8 on flat 107.
            let a = self.jump_zones.get(to_a).context("bad jump zone A")?;
            let b = self.jump_zones.get(to_b).context("bad jump zone B")?;
            let area = |z: &JumpZone, p| self.flat.get(z.flat as usize).copied().flatten()
                .or_else(|| self.resolve(p, None, 12).map(|x| x.0));
            let (Some(aa), Some(ba)) = (area(a, pa), area(b, pb)) else { continue };
            if aa == ba {
                continue;
            }
            self.strike_lines.push(StrikeLine { areas: [aa, ba], ends: [ea, eb], heights: [za, zb] });
            // 0x51e845..0x51e877 [bin] uses the first sample, not the midpoint.
            let restricted = a.restricted || b.restricted;
            let rise = i32::from(zb) - i32::from(za);
            let legup = [restricted && rise > 40, restricted && rise < -40];
            let start_ok = [!legup[0], !legup[1]];
            let li = self.links.len();
            self.jump_zones[to_b].jumps.push((li, 0, rise >= 0));
            self.jump_zones[to_a].jumps.push((li, 1, rise <= 0));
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

    pub fn areas_at(&self, p: Vec2) -> Vec<usize> {
        (0..self.areas.len()).filter(|&i| !self.areas[i].interior && self.areas[i].contains(p)).collect()
    }

    /// The free spot nearest to `p` in the areas of `layer`, at most `within` ground pixels away.
    pub fn spot_near(&self, p: Vec2, layer: u16, within: f32) -> Option<(usize, Vec2)> {
        self.areas
            .iter()
            .enumerate()
            .filter(|(_, ar)| ar.layer == layer)
            .filter_map(|(a, ar)| {
                let q = ar.nearest_free(p, self.half, 96)?;
                let d = crate::actions::ground_dist(q, p);
                (d <= within).then_some((d, a, q))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, a, q)| (a, q))
    }

    /// Top-down layer scan (`FUN_004e9760`) [bin]: a preferred layer wins immediately, otherwise the
    /// first area on the highest layer containing `p`.
    pub fn locate(&self, p: Vec2, prefer_layer: Option<u16>) -> Option<usize> {
        let mut best = None;
        for (i, a) in self.areas.iter().enumerate() {
            if !a.interior && a.contains(p) {
                if Some(a.layer) == prefer_layer {
                    return Some(i);
                }
                if best.is_none_or(|(_, layer)| a.layer > layer) {
                    best = Some((i, a.layer));
                }
            }
        }
        best.map(|(i, _)| i)
    }

    /// `FUN_004e9920` (`Go behind house` held, `0x4dec92..0x4decb6`) [bin]: scans layers top-down,
    /// skips the highest layer containing `p`, and returns the first area on the next-highest
    /// hitting layer (falling back to the topmost hit when only one layer covers `p`).
    pub fn locate_below_top(&self, p: Vec2) -> Option<usize> {
        let mut first: Option<(usize, u16)> = None;
        let mut second: Option<(usize, u16)> = None;
        for (i, a) in self.areas.iter().enumerate() {
            if a.interior || !a.contains(p) {
                continue;
            }
            match first {
                None => first = Some((i, a.layer)),
                Some((_, top)) if a.layer > top => {
                    second = first;
                    first = Some((i, a.layer));
                }
                Some((_, top)) if a.layer < top => {
                    if second.is_none_or(|(_, sec)| a.layer > sec) {
                        second = Some((i, a.layer));
                    }
                }
                Some(_) => {}
            }
        }
        second.or(first).map(|(i, _)| i)
    }

    pub fn resolve_below_top(&self, p: Vec2, radius: i32) -> Option<(usize, Vec2)> {
        if let Some(a) = self.locate_below_top(p)
            && let Some(q) = self.areas[a].nearest_free(p, self.half, radius)
        {
            return Some((a, q));
        }
        self.resolve(p, None, radius)
    }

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

    pub fn area_of(&self, p: Vec2, flat: i32, layer: u16) -> Option<usize> {
        if flat >= 0
            && let Some(Some(a)) = self.flat.get(flat as usize)
            && self.areas[*a].contains(p)
        {
            return Some(*a);
        }
        self.locate(p, Some(layer))
    }

    pub fn find_path(&self, fa: usize, from: Vec2, ta: usize, to: Vec2) -> Option<Vec<PathPoint>> {
        self.find_path_caps(fa, from, ta, to, Caps::ALL)
    }

    pub fn find_path_caps(&self, fa: usize, from: Vec2, ta: usize, to: Vec2, caps: Caps) -> Option<Vec<PathPoint>> {
        let half = self.half;
        let from = self.areas[fa].nearest_free(from, half, 16).unwrap_or(from);
        let to = self.areas[ta].nearest_free(to, half, 24)?;
        let mut banned: HashSet<(usize, usize)> = HashSet::new(); // (link end id, link end id) legs that failed
        for _ in 0..12 {
            let route = self.area_route(fa, from, ta, to, &banned, caps)?;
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

    /// [eng]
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

    /// Whether links lead from area `from` to area `to`, not looking at the ground between them (quick enough for the
    /// mouse cursor).
    pub fn areas_linked(&self, from: usize, to: usize, caps: Caps) -> bool {
        let mut seen = vec![false; self.areas.len()];
        seen[from] = true;
        let mut open = vec![from];
        while let Some(area) = open.pop() {
            if area == to {
                return true;
            }
            for &li in &self.areas[area].links {
                let l = &self.links[li];
                if !self.is_link_open(li, caps.user) || !caps.allows(l.kind) {
                    continue;
                }
                for (side, (e, other)) in [(&l.a, &l.b), (&l.b, &l.a)].into_iter().enumerate() {
                    if e.area == area && !seen[other.area] && caps.can_enter(l, side) {
                        seen[other.area] = true;
                        open.push(other.area);
                    }
                }
            }
        }
        false
    }

    fn area_route(&self, fa: usize, from: Vec2, ta: usize, to: Vec2, banned: &HashSet<(usize, usize)>, caps: Caps) -> Option<Vec<Leg>> {
        // Priced walks only reorder routes over the same links: no plain route, no route.
        let plain = self.route_search(fa, from, ta, to, banned, caps, false)?;
        if !caps.jump {
            return Some(plain);
        }
        self.route_search(fa, from, ta, to, banned, caps, true).or(Some(plain))
    }

    /// Lower bounds for outdoor points: walk straight to the goal or to a passage that
    /// beats the straight line. Inside a building the walk between doors costs nothing.
    /// Ignore obstacles and locks here, so changing a door cannot overestimate the cost.
    fn route_goals(&self, ta: usize, to: Vec2) -> Vec<(Vec2, f32)> {
        let mut goals = vec![(to, 0.)];
        if self.areas[ta].interior {
            for &i in &self.areas[ta].links {
                let door = &self.links[i];
                goals.push((door.a.pos, crossing_cost(door)));
            }
        }
        let first = goals.len();
        goals.extend(self.shortcuts.iter().map(|&(entry, _, _)| (entry, f32::INFINITY)));
        // Relax backwards to include chains of passages (at most 12 directed shortcuts
        // on the shipped maps). A cheapest route need never repeat a shortcut.
        for _ in 0..self.shortcuts.len() {
            let mut changed = false;
            for (i, &(_, exit, cost)) in self.shortcuts.iter().enumerate() {
                let via = cost + estimate(exit, &goals);
                if via < goals[first + i].1 {
                    goals[first + i].1 = via;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        goals
    }

    #[allow(clippy::too_many_arguments)]
    fn route_search(&self, fa: usize, from: Vec2, ta: usize, to: Vec2, banned: &HashSet<(usize, usize)>, caps: Caps, priced: bool) -> Option<Vec<Leg>> {
        let goals = std::cell::LazyCell::new(|| self.route_goals(ta, to));
        // Even a clear walk can lose to a free passage between distant doors.
        // Only jumpers price walks along the area's path: links that are not jumps rarely shortcut
        // within one area, and NPC routing is the hot path.
        if fa == ta
            && !banned.contains(&(START, GOAL))
            && (!priced || self.areas[fa].interior
                || (self.areas[fa].segment_free(from, to, self.half)
                    && (dist(from, to) <= 2. * DOOR_PENALTY || estimate(from, &goals) >= dist(from, to))))
        {
            return Some(vec![Leg { area: fa, a: from, b: to, ka: START, kb: GOAL, exit: None }]);
        }
        let end = |k: usize| {
            let l = &self.links[k / 2];
            if k.is_multiple_of(2) { l.a } else { l.b }
        };
        let n = self.links.len() * 2;
        let (s, t) = (n, n + 1);
        // Jumpers' walks are priced along the area's own path **[eng]**: a walk is queued at its
        // straight-line length (a lower bound) and priced only when it comes up, with the
        // passage-aware estimate steering the search (A*; a settled node reopens when a
        // cheaper way turns up). Straight-line costs alone sent a hero round a bridge rather than
        // over two stepping stones, both banks being one area (playtest 2026-12-17); Game.exe never looks
        // at links within one area (`0x58273f`). Everyone else keeps its search over straight walks.
        let mut estimates = if priced { vec![None; n] } else { Vec::new() };
        let mut h = |v: usize| {
            if !priced || v == s || v == t {
                return 0.;
            }
            *estimates[v].get_or_insert_with(|| {
                let e = end(v);
                let area = &self.areas[e.area];
                if !area.interior {
                    estimate(e.pos, &goals)
                } else if e.area == ta {
                    0.
                } else {
                    area.links.iter().map(|&i| {
                        let door = &self.links[i];
                        crossing_cost(door) + estimate(door.a.pos, &goals)
                    }).fold(f32::INFINITY, f32::min)
                }
            })
        };
        let mut best = vec![f32::INFINITY; n + 2];
        let mut prev = vec![usize::MAX; n + 2];
        let mut heap = BinaryHeap::new();
        let mut sources: HashMap<usize, std::sync::Arc<(Option<Vec2>, Vec<f32>)>> = HashMap::new();
        best[s] = 0.0;
        heap.push(Step { key: h(s), g: 0.0, v: s as u32, u: s as u32, extra: 0.0, exact: true });
        while let Some(Step { g, v, u, extra, exact, .. }) = heap.pop() {
            let (v, u) = (v as usize, u as usize);
            if !exact {
                // `g` is the cost of `u` when this walk was queued.
                if g > best[u] {
                    continue;
                }
                let (area, pos) = if u == s { (fa, from) } else { let e = end(u); (e.area, e.pos) };
                let goal = if v == t { to } else { end(v ^ 1).pos };
                let ar = &self.areas[area];
                let pair = (u != s && v != t).then_some((u as u32, (v ^ 1) as u32));
                let known = pair.and_then(|k| self.walks.1.lock().unwrap().get(&k).copied());
                let walk = if let Some(w) = known {
                    let Some(w) = w else { continue };
                    w
                } else if ar.segment_free(pos, goal, self.half) {
                    dist(pos, goal)
                } else {
                    let src = sources.entry(u).or_insert_with(|| {
                        let table = || {
                            let a = ar.nearest_free(pos, self.half, 16);
                            std::sync::Arc::new((a, a.map(|a| ar.distances_from(a, self.half)).unwrap_or_default()))
                        };
                        if u == s {
                            return table();
                        }
                        let cached = self.walks.0.lock().unwrap().get(&u).cloned();
                        cached.unwrap_or_else(|| {
                            let t = table();
                            self.walks.0.lock().unwrap().insert(u, t.clone());
                            t
                        })
                    });
                    let len = src.0.zip(ar.nearest_free(goal, self.half, 16)).and_then(|(a, b)| ar.walk_from(a, &src.1, b, self.half));
                    if let Some(k) = pair {
                        self.walks.1.lock().unwrap().insert(k, len);
                    }
                    let Some(len) = len else { continue };
                    len
                };
                let c = g + walk + extra;
                if c < best[v] {
                    best[v] = c;
                    prev[v] = u;
                    heap.push(Step { key: c + h(v), g: c, v: v as u32, u: u as u32, extra, exact: true });
                }
                continue;
            }
            if g > best[v] {
                continue;
            }
            if v == t {
                break;
            }
            let (area, pos) = if v == s { (fa, from) } else { let e = end(v); (e.area, e.pos) };
            let uid = if v == s { START } else { v };
            let interior = self.areas[area].interior;
            let mut push = |w: usize, p: Vec2, extra: f32, heap: &mut BinaryHeap<Step>| {
                if interior || !priced {
                    let c = g + if interior && priced { 0.0 } else { dist(pos, p) } + extra;
                    if c < best[w] {
                        best[w] = c;
                        prev[w] = v;
                        heap.push(Step { key: c + h(w), g: c, v: w as u32, u: v as u32, extra, exact: true });
                    }
                } else {
                    let est = g + dist(pos, p) + extra;
                    if est < best[w] {
                        heap.push(Step { key: est + h(w), g, v: w as u32, u: v as u32, extra, exact: false });
                    }
                }
            };
            if area == ta && !banned.contains(&(uid, GOAL)) {
                push(t, to, 0.0, &mut heap);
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
                    // Walk to end k, then cross to the other side: node k^1. `FUN_004f9d60` adds straight
                    // walks and the link's `+0x28`, not the length of the crossing [bin]. Priced
                    // routes count that too.
                    let cross = if priced { crossing_cost(link) } else { link_penalty(link) };
                    push(k ^ 1, e.pos, cross, &mut heap);
                }
            }
        }
        if prev[t] == usize::MAX {
            return None;
        }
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
/// FUN_0051b2a0 0x67755c 0x51b5c5..0x51b621 [bin]
const BUILDING_DOOR_PENALTY: f32 = 100.0;
/// FUN_0057e060 FUN_0051b2a0 0x677484 [bin]
const DOOR_PENALTY: f32 = 50.0;
/// FUN_0051b6e0
const JUMP_PENALTY: f32 = 200.0;

/// Link `+0x28`, read by the A* over links (`0x4f9c21`, `0x4f9e74`, `0x4f9ff5`) [bin].
fn link_penalty(link: &Link) -> f32 {
    match link.kind {
        LinkKind::Jump { .. } => JUMP_PENALTY,
        _ if matches!(link.stop, 1 | 2) => BUILDING_DOOR_PENALTY,
        _ => DOOR_PENALTY,
    }
}

fn crossing_cost(link: &Link) -> f32 {
    dist(link.a.pos, link.b.pos) + link_penalty(link)
}

fn estimate(p: Vec2, goals: &[(Vec2, f32)]) -> f32 {
    goals.iter().map(|&(q, cost)| dist(p, q) + cost).fold(f32::INFINITY, f32::min)
}

struct Leg {
    area: usize,
    a: Vec2,
    b: Vec2,
    ka: usize,
    kb: usize,
    exit: Option<usize>,
}

pub fn path_length(p: &[PathPoint]) -> f32 {
    p.windows(2).map(|w| dist(w[0].pos, w[1].pos)).sum()
}

/// 0x51e800
pub(crate) fn jump_oneway(start_ok: [bool; 2]) -> bool {
    start_ok[0] != start_ok[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn blocked_start_edges_keep_equal_cost_detours_in_waypoint_order() {
        // Each far corner is reachable only through its near corner. The direct
        // candidates to the far corners are shorter, but cross the wall.
        let edges = vec![((50.0, 30.0), (50.0, 70.0))];
        let bbox = (0.0, 0.0, 100.0, 100.0);
        let area = NavArea {
            layer: 0, index: 0, flat: 0, outline: vec![], holes: vec![], switch_holes: vec![], switch_state: SWITCH_START, adj_open: vec![],
            bbox, grid: EdgeGrid::new(&edges, bbox), edges,
            waypoints: vec![(40.0, 28.0), (60.0, 28.0), (40.0, 72.0), (60.0, 72.0)],
            adj: vec![vec![(1, 20.0)], vec![], vec![(3, 20.0)], vec![]],
            links: vec![], lift: 0, interior: false, building: None,
        };
        let (a, b) = ((10.0, 50.0), (90.0, 50.0));
        assert_eq!(area.find_path(a, b, (1.0, 1.0)), Some(vec![a, (40.0, 28.0), (60.0, 28.0), b]));
    }

    #[test]
    fn free_interior_walk_beats_the_longer_leicester_route() {
        let Some((_, nav)) = load("leicester") else { return };
        let path = nav.find_path(1, (1055., 1167.), 23, (1739., 1093.)).unwrap();
        // Doors 7 and 9 give a route costing 742 including both penalties.
        let cost: f32 = path.windows(2).map(|w| {
            if let Some(i) = w[0].link {
                dist(w[0].pos, w[1].pos) + link_penalty(&nav.links[i])
            } else if nav.areas[w[0].area].interior {
                0.
            } else {
                dist(w[0].pos, w[1].pos)
            }
        }).sum();
        assert!(cost < 743., "{cost}: {path:?}");
    }

    #[test]
    fn jump_oneway_either_end() {
        assert!(jump_oneway([true, false]));
        assert!(jump_oneway([false, true]));
        assert!(!jump_oneway([true, true]));
        assert!(!jump_oneway([false, false]));
        for name in LEVELS {
            let Some((_, nav)) = load(name) else { return };
            for l in nav.links.iter().filter(|l| matches!(l.kind, LinkKind::Jump { .. })) {
                assert_eq!(l.oneway, l.start_ok[0] != l.start_ok[1], "{name} {:?}", l.a.pos);
            }
        }
    }

    /// Playtest 2026-12-17: from Nottingham's riverbank over two stepping stones, not round by
    /// the bridge (both banks are one area, so straight-line area costs hid the detour).
    #[test]
    fn stepping_stones_beat_the_bridge() {
        let Some((_, nav)) = load("nottingham") else { return };
        let (from, to) = ((1489.5, 3425.0), (1245.0, 3391.0));
        let (fa, ta) = (nav.locate(from, None).unwrap(), nav.locate(to, None).unwrap());
        assert_eq!(fa, ta, "both banks are one area");
        let path = nav.find_path(fa, from, ta, to).unwrap();
        let jumps = path.iter().filter_map(|p| p.link).filter(|&l| matches!(nav.links[l].kind, LinkKind::Jump { .. })).count();
        assert_eq!(jumps, 3, "bank, both stones, bank: {path:?}");
        assert!(path_length(&path) < 500.0, "{}", path_length(&path));
        let walker = Caps { jump: false, ..Caps::ALL };
        assert!(path_length(&nav.find_path_caps(fa, from, ta, to, walker).unwrap()) > 1000.0, "non-jumpers take the bridge");
    }

    pub(crate) const LEVELS: [&str; 9] =
        ["Croisement01", "Croisement02", "Croisement03", "derby", "leicester", "lincoln", "nottingham", "sherwood", "york"];

    fn load(name: &str) -> Option<(Level, NavMesh)> {
        use std::sync::{Mutex, OnceLock};
        static CACHE: OnceLock<Mutex<HashMap<String, (Level, NavMesh)>>> = OnceLock::new();
        let gd = test_game_data()?;
        let lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(cached) = lock.lock().unwrap().get(name) {
            return Some(cached.clone());
        }
        let rhp = gd.read(&["DATA", "Levels", &format!("{name}.rhp")]).unwrap();
        let lv = Level::parse(&rhp).unwrap();
        let nav = NavMesh::build(&lv, &rhp).unwrap();
        lock.lock().unwrap().entry(name.to_string()).or_insert_with(|| (lv.clone(), nav.clone()));
        Some((lv, nav))
    }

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
            assert!(free * 100 >= wps * 94, "{name}: {free}/{wps} waypoints free");
            assert!(bad_edges * 100 <= edges, "{name}: {bad_edges}/{edges} edges blocked");
            assert!(!nav.links.is_empty() || name == "Croisement02");
        }
    }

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
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut rng = Lcg(11);
        let mut jobs: Vec<(&str, NavMesh, Vec<(usize, Vec2, usize, Vec2)>)> = Vec::new();
        for name in LEVELS {
            let Some((_, nav)) = load(name) else { return };
            let mut reach: Vec<Option<Vec<bool>>> = vec![None; nav.areas.len()];
            let mut pairs = Vec::new();
            for _ in 0..200 {
                let a = rng.next() as usize % nav.areas.len();
                let b = rng.next() as usize % nav.areas.len();
                if a == b || !reach[a].get_or_insert_with(|| reachable(&nav, a))[b] {
                    continue;
                }
                let (Some(p), Some(q)) = (random_free(&nav, a, &mut rng), random_free(&nav, b, &mut rng)) else { continue };
                pairs.push((a, p, b, q));
            }
            jobs.push((name, nav, pairs));
        }
        let next = AtomicUsize::new(0);
        let total_layer_changes = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(1, usize::from).min(6).min(jobs.len().max(1));
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    while let Some((name, nav, pairs)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let (mut ok, mut layer_changes) = (0usize, 0usize);
                        let n = pairs.len();
                        for &(a, p, b, q) in pairs {
                            match nav.find_path(a, p, b, q) {
                                Some(path) => {
                                    check_path(nav, &path).unwrap_or_else(|e| panic!("{name}: {e}"));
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
                        total_layer_changes.fetch_add(layer_changes, Ordering::Relaxed);
                    }
                });
            }
        });
        assert!(total_layer_changes.into_inner() > 100);
    }

}


