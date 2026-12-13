//! Level files (`.rhp`, root `MEUH` v2). Coordinates are backdrop pixels.
//! Layouts: `notes/levels.md` and `tools/rhlevel.py`. Chunks the viewer does not need yet are kept
//! as [`RawChunk`]s so later code can parse them without touching the loader.

use super::chunk::{self, Chunk};
use super::reader::Reader;
use anyhow::{Context, Result, bail};

pub type Point = (i16, i16);

/// Polygon (`FUN_0057cd60`): `u8 pad, u16 n, n × (s16 x, s16 y), u8 pad`.
pub fn read_poly(r: &mut Reader) -> Result<Vec<Point>> {
    r.u8()?;
    let pts = r.list(|r| Ok((r.s16()?, r.s16()?)))?;
    r.u8()?;
    Ok(pts)
}

/// Unparsed chunk, retained for later decoding.
#[derive(Debug, Clone)]
pub struct RawChunk {
    pub tag: String,
    pub version: u32,
    pub data: Vec<u8>,
}

impl RawChunk {
    pub fn from_chunk(c: &Chunk, data: &[u8]) -> Self {
        RawChunk { tag: c.tag_str(), version: c.version, data: c.payload(data).to_vec() }
    }
}

/// Placed `.rhs` sprite (RHsprite mode 2 + RHelement): FLIM entries and patches.
#[derive(Debug, Clone)]
pub struct Element {
    /// `.rhs` file stem under `Data/Animations/<mode>/`.
    pub rhs: String,
    /// Object name inside the `.rhs`.
    pub object: String,
    pub x: i16,
    pub y: i16,
    pub z: u16,
    pub flags: [u8; 3],
    /// Usually a 2-point horizontal line: the depth-sort baseline **[inf]**.
    pub poly: Vec<Point>,
}

pub fn read_element(r: &mut Reader) -> Result<Element> {
    Ok(Element {
        rhs: r.str16()?,
        object: r.str16()?,
        x: r.s16()?,
        y: r.s16()?,
        z: r.u16()?,
        flags: [r.u8()?, r.u8()?, r.u8()?],
        poly: read_poly(r)?,
    })
}

/// Background patch (`FUN_0054eea0`, TUPO / POUF): state-switching backdrop overlay.
#[derive(Debug, Clone)]
pub struct Patch {
    pub element: Element,
    pub frames: u32,
    pub anim: [u8; 3],
    pub pos: Point,
    pub flags: [u8; 2],
    /// First FACE list: `(layer, mask_index_in_layer)` pairs enabled while this patch is
    /// **inactive** (loader `0x54eea0` sets 1, `FUN_0054fe50(on)` sets `!on`) [bin]. The `_on` /
    /// `_off` names are historical: `_on` = first list in the file.
    pub cells_on: Vec<(u16, u16)>,
    /// First WOAW list: sight-obstacle indices enabled while this patch is **inactive** [bin].
    pub obs_on: Vec<u16>,
    /// Second FACE list: pairs enabled while this patch is **active** (`FUN_0054fe50(on)` = `on`) [bin].
    pub cells_off: Vec<(u16, u16)>,
    /// Second WOAW list: sight-obstacle indices enabled while this patch is **active** [bin].
    pub obs_off: Vec<u16>,
    pub polys: Vec<Vec<Point>>,
    pub b4: [u8; 2],
    pub doors: Vec<u16>,
}

pub fn read_patch(r: &mut Reader) -> Result<Patch> {
    let element = read_element(r)?;
    r.u8()?;
    let frames = r.u32()?;
    if frames != 0 {
        r.skip(4)?;
    }
    let anim = [r.u8()?, r.u8()?, r.u8()?];
    let pos = (r.s16()?, r.s16()?);
    r.skip(4)?;
    let flags = [r.u8()?, r.u8()?];
    let mut polys = Vec::new();
    type PatchStateLists = (Vec<(u16, u16)>, Vec<u16>);
    let mut read_state = |r: &mut Reader| -> Result<PatchStateLists> {
        let cells = r.list(|r| Ok((r.u16()?, r.u16()?)))?;
        let obs = r.list(|r| r.u16())?;
        polys.push(read_poly(r)?);
        polys.push(read_poly(r)?);
        Ok((cells, obs))
    };
    let (cells_on, obs_on) = read_state(r)?;
    let (cells_off, obs_off) = read_state(r)?;
    for _ in 0..2 {
        polys.push(read_poly(r)?);
    }
    let b4 = [r.u8()?, r.u8()?];
    let doors = r.list(|r| r.u16())?;
    r.u16()?;
    Ok(Patch { element, frames, anim, pos, flags, cells_on, obs_on, cells_off, obs_off, polys, b4, doors })
}

#[derive(Debug, Clone)]
pub struct Hole {
    pub id: u32,
    pub poly: Vec<Point>,
}

/// Walk area (STAT).
#[derive(Debug, Clone)]
pub struct Area {
    pub kind: u8,
    pub id: u32,
    pub poly: Vec<Point>,
    pub segments: Vec<[i16; 4]>,
    pub flag: u32,
    /// Obstacles inside the area (rocks, trunks, houses).
    pub holes: Vec<Hole>,
}

#[derive(Debug, Clone)]
pub struct GraphNode {
    pub pos: Point,
    pub links: Vec<u16>,
}

#[derive(Debug, Clone, Default)]
pub struct WalkInfo {
    /// Walk planes; each a list of areas.
    pub layers: Vec<Vec<Area>>,
    /// Pathfinder nodes, flattened (layer/area/B nesting dropped).
    pub nodes: Vec<GraphNode>,
    pub edge_count: usize,
}

fn read_stat(r: &mut Reader) -> Result<WalkInfo> {
    let layers = r.list(|r| {
        r.list(|r| {
            Ok(Area {
                kind: r.u8()?,
                id: r.u32()?,
                poly: read_poly(r)?,
                segments: r.list(|r| Ok([r.s16()?, r.s16()?, r.s16()?, r.s16()?]))?,
                flag: r.u32()?,
                holes: r.list(|r| Ok(Hole { id: r.u32()?, poly: read_poly(r)? }))?,
            })
        })
    })?;
    r.list(|r| r.skip(8))?; // (f32, f32) pairs, always (6.0, 4.0)
    let mut nodes = Vec::new();
    for _ in 0..r.u16()? {
        for _ in 0..r.u16()? {
            for _ in 0..r.u16()? {
                for _ in 0..r.u16()? {
                    let k = r.u16()? as usize;
                    r.skip(k)?;
                    let pos = (r.s16()?, r.s16()?);
                    r.skip(8 + 4)?;
                    let links = r.list(|r| r.u16())?;
                    nodes.push(GraphNode { pos, links });
                }
            }
        }
    }
    let edges = r.list(|r| {
        r.skip(16 + 8)?;
        r.list(|r| r.u16()).map(|_| ())
    })?;
    r.list(|r| {
        if r.u8()? != 0xFF {
            r.u8()?;
            let k = r.u16()? as usize;
            r.skip(k)?;
            let k = r.u16()? as usize;
            r.skip(k)?;
        }
        Ok(())
    })?;
    Ok(WalkInfo { layers, nodes, edge_count: edges.len() })
}

/// Sight obstacle (WOAW): 3D box given by its ground points.
#[derive(Debug, Clone)]
pub struct SightObstacle {
    /// (x, y, z, h) per point.
    pub points: Vec<[f32; 4]>,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// `TEXT` material zones lying on it (`+0x174` list, `FUN_005a3810`) [bin].
    pub areas: Vec<u16>,
    /// Obstacle flag word `+0x00` as `FUN_005a3810` builds it from the file bytes [bin]:
    /// [`WOAW_HAS_AREA`] (4), [`WOAW_SIGHT`] (2), [`WOAW_PROJECTION`] (1), 8 (with 1), 0x20.
    pub flags: u32,
    /// Walk area (flat index like [`super::actors::Actor::area`], `+0x15c`) and layer (`+0x15a`) of
    /// a [`WOAW_HAS_AREA`] obstacle: the ground people of that area stand on [bin].
    pub area: Option<(u16, u16)>,
}

/// `+0x00` bit 0: projection (stand-on) obstacle (`FUN_005a3810`, 3rd flag byte).
pub const WOAW_PROJECTION: u32 = 1;
/// `+0x00` bit 1: blocks sight. `FUN_004eff80(…, 2)` gathers only obstacles with `flags & 2`
/// (`FUN_004ee770`), so the others never block a sight line [bin].
pub const WOAW_SIGHT: u32 = 2;
/// `+0x00` bit 2: has a motion area / layer (`+0x15c`, `+0x15a`).
pub const WOAW_HAS_AREA: u32 = 4;

/// Read a `WOAW` sight-obstacle list (used by `.rhp` `WOAW` after its area list, and by `.rhm` `TING`).
pub fn read_woaw_obstacles(r: &mut Reader) -> Result<Vec<SightObstacle>> {
    r.list(|r| {
        let points = r.list(|r| Ok([r.f32()?, r.f32()?, r.f32()?, r.f32()?]))?;
        let min = [r.f32()?, r.f32()?, r.f32()?];
        let max = [r.f32()?, r.f32()?, r.f32()?];
        // `FUN_005a3810`: has-area byte (+ u16 area `+0x15c`, u16 layer `+0x15a`), then the sight,
        // projection, 0x8 and 0x20 bytes and a byte kept at `+0x168` [bin].
        let mut flags = 0;
        let mut area = None;
        if r.u8()? != 0 {
            flags |= WOAW_HAS_AREA;
            area = Some((r.u16()?, r.u16()?));
        }
        if r.u8()? != 0 {
            flags |= WOAW_SIGHT;
        }
        let projection = r.u8()? != 0;
        let b8 = r.u8()? != 0;
        if projection {
            flags |= WOAW_PROJECTION | if b8 { 8 } else { 0 };
        }
        if r.u8()? != 0 {
            flags |= 0x20;
        }
        r.skip(1)?; // its own material `+0x168`: never water (5) or void (8) in shipped levels [data]
        let areas = r.list(|r| r.u16())?;
        Ok(SightObstacle { points, min, max, areas, flags, area })
    })
}

fn read_woaw(r: &mut Reader) -> Result<Vec<SightObstacle>> {
    r.list(|r| r.u16())?;
    read_woaw_obstacles(r)
}

/// Connection between WOAW sight obstacles (`007 `, `level+0x4144`).
#[derive(Debug, Clone)]
pub struct Bond {
    pub p0: Point,
    pub p1: Point,
    pub area0: i16,
    pub area1: i16,
    pub layer: u16,
}

/// Door (`FUN_0051b2a0`).
///
/// The 9 flag bytes after `kind` are read in `Game.exe` order:
/// `active` (`+0x08`), `flags` (`+0x8c`, `+0x8f`, `+0x8d`, `+0x8e`), and alternate flags
/// (`+0x90`, `+0x93`, `+0x91`, `+0x92`, swapped with `+0x8c..+0x8f` by `FUN_0051b660` when an
/// owning `TUPO`/`POUF` patch toggles). Here `flags` and `unknown` are stored in normalized
/// `[+0x8c, +0x8d, +0x8e, +0x8f]` / `[+0x90, +0x91, +0x92, +0x93]` order matching `script::world::Gate`:
/// - `flags[0]` (`+0x8c`): locked for PCs (unless PC has skill `0x1c` and `flags[3]`)
/// - `flags[1]` (`+0x8d`): locked for soldiers
/// - `flags[2]` (`+0x8e`): locked for civilians
/// - `flags[3]` (`+0x8f`): lockpickable by PCs with skill `0x1c` (Friar Tuck / Stuteley / MerryManB)
#[derive(Debug, Clone)]
pub struct Door {
    pub kind: u8,
    /// `door+0x08`: door active (`0x51b2e4`).
    pub active: bool,
    /// Initial lock flags `[+0x8c, +0x8d, +0x8e, +0x8f]` (read from file as `8c, 8f, 8d, 8e`).
    pub flags: [bool; 4],
    /// Alternate lock flags `[+0x90, +0x91, +0x92, +0x93]` (read from file as `90, 93, 91, 92`),
    /// swapped with `flags` by `FUN_0051b660` when an owning patch switches state.
    pub unknown: [u8; 4],
    pub poly: Vec<Point>,
    pub a: (Point, u16, u16),
    pub door_point: Point,
    pub b: (Point, u16, u16),
}

fn read_door(r: &mut Reader) -> Result<Door> {
    let kind = r.u8()?;
    let active = r.u8()? != 0;
    let f8c = r.u8()? != 0;
    let f8f = r.u8()? != 0;
    let f8d = r.u8()? != 0;
    let f8e = r.u8()? != 0;
    let u90 = r.u8()?;
    let u93 = r.u8()?;
    let u91 = r.u8()?;
    let u92 = r.u8()?;
    let poly = read_poly(r)?;
    let a = ((r.s16()?, r.s16()?), r.u16()?, r.u16()?);
    let door_point = (r.s16()?, r.s16()?);
    let b = ((r.s16()?, r.s16()?), r.u16()?, r.u16()?);
    Ok(Door {
        kind,
        active,
        flags: [f8c, f8d, f8e, f8f],
        unknown: [u90, u91, u92, u93],
        poly,
        a,
        door_point,
        b,
    })
}

/// Occlusion mask (FACE, `RHmask.cpp`: loader `FUN_004fbc30`, reader `FUN_00523df0`, 0x90-byte object).
///
/// A 1-bit-per-pixel, row-RLE bitmap over the backdrop rectangle `(x, y, w, h)`. Set bits are
/// foreground (wall, roof, tree trunk): when a character stands behind the mask, those pixels are
/// cleared from the character's sprite (`FUN_005bbf20`). Decoding: [`FaceMask::row_bits`].
#[derive(Debug, Clone)]
pub struct FaceMask {
    /// Walk layer the mask is registered on (`FUN_004eda80`).
    pub layer: u16,
    /// Bit 0: has `front` (used for normal characters), bit 1: has `back` (also registered on the
    /// level's special layer `+0x3e9c`, used for draw modes 1/2), bit 4: has `obstacles`.
    pub flags: u8,
    /// Polyline sorted by x: a point is behind the mask when it lies strictly above it
    /// (`FUN_005243a0`, object `+0x28`).
    pub front: Vec<Point>,
    /// Second polyline (`FUN_00524530`, object `+0x4c`), for 3D draw modes 1/2.
    pub back: Vec<Point>,
    pub x: i16,
    pub y: i16,
    pub w: i16,
    pub h: i16,
    /// RLE rows (`u8 len` + tokens), see [`FaceMask::row_bits`].
    pub data: Vec<u8>,
    /// WOAW sight-obstacle indices (flag 0x10), used by draw modes 1/2.
    pub obstacles: Vec<u16>,
}

impl FaceMask {
    /// Bytes per decoded row (8 pixels per byte, MSB = leftmost).
    pub fn stride(&self) -> usize {
        (self.w.max(0) as usize).div_ceil(8)
    }

    /// Decode every row into packed bits (`stride()` bytes per row, `h` rows).
    ///
    /// Row = `u8 len` followed by `len` bytes of tokens. Token header `t`: `n = t & 0x7f` bytes;
    /// `t & 0x80 == 0` → `n` literal bytes follow; else one byte follows, repeated `n` times.
    /// Each byte is 8 pixels, bit 7 first (`FUN_005bbf20` / `FUN_00524800`).
    pub fn row_bits(&self) -> Result<Vec<u8>> {
        let stride = self.stride();
        let h = self.h.max(0) as usize;
        let mut out = vec![0u8; stride * h];
        let d = &self.data;
        let mut o = 0usize;
        for row in 0..h {
            let len = *d.get(o).context("mask row past end")? as usize;
            let body = d.get(o + 1..o + 1 + len).context("mask row past end")?;
            o += 1 + len;
            let dst = &mut out[row * stride..(row + 1) * stride];
            let (mut j, mut n) = (0usize, 0usize);
            while j < body.len() {
                let t = body[j];
                let cnt = (t & 0x7f) as usize;
                if t & 0x80 == 0 {
                    let lit = body.get(j + 1..j + 1 + cnt).context("mask literal past end")?;
                    for &b in lit {
                        if n < stride {
                            dst[n] = b;
                        }
                        n += 1;
                    }
                    j += 1 + cnt;
                } else {
                    let b = *body.get(j + 1).context("mask run past end")?;
                    for _ in 0..cnt {
                        if n < stride {
                            dst[n] = b;
                        }
                        n += 1;
                    }
                    j += 2;
                }
            }
            if n != stride {
                bail!("mask row {row}: {n} bytes, expected {stride}");
            }
        }
        if o != d.len() {
            bail!("mask: {} trailing bytes", d.len() - o);
        }
        Ok(out)
    }

    /// `FUN_005243a0`: is map point `(px, py)` behind the mask's `front` polyline? True when `px`
    /// lies within the x-range of `front` (inclusive) and the interpolated line y is strictly
    /// greater than `py`. Used for draw mode 0 (normal characters, `FUN_004ede00`).
    pub fn is_behind(&self, px: f32, py: f32) -> bool {
        polyline_above(&self.front, px, py)
    }

    /// `FUN_00524530`: is map point `(px, py)` behind the mask's `back` polyline? Same strict
    /// `y_line > py` test as [`Self::is_behind`], used only by draw modes 1/2 (`FUN_004ee120`) on
    /// masks with `flags & 2 != 0`.
    pub fn is_behind_back(&self, px: f32, py: f32) -> bool {
        polyline_above(&self.back, px, py)
    }
}

/// Shared by FACE polylines: true when `py` is strictly above the polyline at `px`.
pub fn polyline_above(line: &[Point], px: f32, py: f32) -> bool {
    let (Some(first), Some(last)) = (line.first(), line.last()) else { return false };
    if px < first.0 as f32 || px > last.0 as f32 || line.len() < 2 {
        return false;
    }
    let mut i = 1;
    while i < line.len() - 1 && (line[i].0 as f32) < px {
        i += 1;
    }
    let (a, b) = (line[i - 1], line[i]);
    let (ax, ay, bx, by) = (a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32);
    // FUN_00610520: flat segment (or degenerate x) returns the start y.
    let y = if by - ay == 0.0 || bx == ax { ay } else { (px - ax) * (by - ay) / (bx - ax) + ay };
    y > py
}

fn read_face(r: &mut Reader) -> Result<FaceMask> {
    let layer = r.u16()?;
    let flags = r.u8()?;
    let front = if flags & 1 != 0 { read_poly(r)? } else { Vec::new() };
    let back = if flags & 2 != 0 { read_poly(r)? } else { Vec::new() };
    let (x, y, w, h) = (r.s16()?, r.s16()?, r.s16()?, r.s16()?);
    let len = r.u16()? as usize;
    let data = r.bytes(len)?.to_vec();
    let obstacles = if flags & 0x10 != 0 { r.list(|r| r.u16())? } else { Vec::new() };
    Ok(FaceMask { layer, flags, front, back, x, y, w, h, data, obstacles })
}

/// DARK zone (`FUN_004ebab0`, object type 0x4000): polygon on a walk layer, present only in the
/// lighting modes of `modes`. Characters standing inside one are not night/fog tinted
/// (`FUN_004e9570` in `FUN_00491570`), so these are lit areas (torches, fires) **[inf: purpose]**.
#[derive(Debug, Clone)]
pub struct DarkZone {
    pub layer: u16,
    pub poly: Vec<Point>,
    pub modes: u32,
}

/// Even-odd point-in-polygon test.
pub fn point_in_poly(poly: &[Point], px: f32, py: f32) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        let (ax, ay, bx, by) = (a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32);
        if (ay > py) != (by > py) && px < (bx - ax) * (py - ay) / (by - ay) + ax {
            inside = !inside;
        }
    }
    inside
}

#[derive(Debug, Clone)]
pub struct Building {
    pub is_building: bool,
    pub doors: Vec<Door>,
}

#[derive(Debug, Clone, Default)]
pub struct Level {
    pub proto_id: u32,
    pub forest: bool,
    pub walk: WalkInfo,
    pub obstacles: Vec<SightObstacle>,
    pub bonds: Vec<Bond>,
    pub elements: Vec<Element>,
    pub buildings: Vec<Building>,
    pub patches: Vec<Patch>,
    /// FACE occlusion masks.
    pub masks: Vec<FaceMask>,
    /// DARK (lit) zones, all lighting modes; filter with `modes & mission mode`.
    pub dark_zones: Vec<DarkZone>,
    /// Chunks not decoded by this module (TEXT, ` AZ `, LOUD, PPPP, ...).
    pub raw: Vec<RawChunk>,
}

impl Level {
    pub fn parse(data: &[u8]) -> Result<Level> {
        let (_, chunks) = chunk::read_container(data, b"MEUH")?;
        let mut lv = Level::default();
        for c in &chunks {
            let mut r = Reader::range(data, c.start, c.end);
            let tag = c.tag_str();
            let res: Result<bool> = (|| {
                match &c.tag {
                    b"SPOK" => {
                        lv.proto_id = r.u32()?;
                        lv.forest = r.u8()? != 0;
                        r.u32()?;
                    }
                    b"STAT" => lv.walk = read_stat(&mut r)?,
                    b"WOAW" => lv.obstacles = read_woaw(&mut r)?,
                    b"007 " => {
                        lv.bonds = r.list(|r| {
                            Ok(Bond {
                                p0: (r.s16()?, r.s16()?),
                                p1: (r.s16()?, r.s16()?),
                                area0: r.s16()?,
                                area1: r.s16()?,
                                layer: r.u16()?,
                            })
                        })?
                    }
                    b"FLIM" => lv.elements = r.list(read_element)?,
                    b"FARM" => {
                        lv.buildings = r.list(|r| {
                            Ok(Building { is_building: r.u8()? != 0, doors: r.list(read_door)? })
                        })?
                    }
                    b"TUPO" => lv.patches = r.list(read_patch)?,
                    b"FACE" => lv.masks = r.list(read_face)?,
                    b"DARK" => {
                        lv.dark_zones =
                            r.list(|r| Ok(DarkZone { layer: r.u16()?, poly: read_poly(r)?, modes: r.u32()? }))?
                    }
                    _ => return Ok(false),
                }
                r.expect_end(&tag)?;
                Ok(true)
            })();
            if !res.with_context(|| format!("chunk {tag:?}"))? {
                lv.raw.push(RawChunk::from_chunk(c, data));
            }
        }
        Ok(lv)
    }

    pub fn raw_chunk(&self, tag: &str) -> Option<&RawChunk> {
        self.raw.iter().find(|c| c.tag == tag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn parses_all_real_levels() {
        let Some(gd) = test_game_data() else { return };
        let dir = gd.require(&["DATA", "Levels"]).unwrap();
        let mut n = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "rhp") {
                Level::parse(&std::fs::read(e.path()).unwrap()).unwrap_or_else(|err| panic!("{}: {err:#}", e.path().display()));
                n += 1;
            }
        }
        assert_eq!(n, 9);
        let lv = Level::parse(&gd.read(&["DATA", "Levels", "Croisement01.rhp"]).unwrap()).unwrap();
        assert_eq!(lv.proto_id, 100);
        assert_eq!(lv.walk.layers.len(), 2);
        assert_eq!(lv.elements.len(), 13);
        assert_eq!(lv.elements[0].object, "Croisement01 - Arbre01");
        assert_eq!((lv.elements[0].x, lv.elements[0].y, lv.elements[0].z), (356, 0, 160));
        assert_eq!(lv.elements[0].poly, vec![(279, 569), (858, 568)]);
        let lin = Level::parse(&gd.read(&["DATA", "Levels", "lincoln.rhp"]).unwrap()).unwrap();
        assert_eq!(lin.walk.layers.len(), 14);
        let doors: Vec<&Door> = lin.buildings.iter().flat_map(|b| &b.doors).collect();
        assert!(doors.iter().all(|d| d.active));
        // Lincoln door 7 (Patch03): unlocked for PCs (+0x8c=0), locked for soldiers/civilians (+0x8d=1,+0x8e=1),
        // with alternate flags [0, 0, 0, 0] swapped in by FUN_0051b660 when Patch03 activates.
        assert_eq!(doors[7].flags, [false, true, true, false]);
        assert_eq!(doors[7].unknown, [0, 0, 0, 0]);
    }

    #[test]
    fn face_masks_decode_exactly() {
        let Some(gd) = test_game_data() else { return };
        let mut total = 0;
        for (name, n) in [
            ("Croisement01", 103),
            ("Croisement02", 142),
            ("Croisement03", 131),
            ("derby", 236),
            ("leicester", 466),
            ("lincoln", 428),
            ("nottingham", 527),
            ("sherwood", 166),
            ("york", 828),
        ] {
            let lv = Level::parse(&gd.read(&["DATA", "Levels", &format!("{name}.rhp")]).unwrap()).unwrap();
            assert_eq!(lv.masks.len(), n, "{name}");
            for (i, m) in lv.masks.iter().enumerate() {
                let bits = m.row_bits().unwrap_or_else(|e| panic!("{name} mask {i}: {e:#}"));
                assert_eq!(bits.len(), m.stride() * m.h as usize);
                assert_eq!(m.flags & 1 != 0, !m.front.is_empty());
                assert!(m.front.windows(2).all(|w| w[0].0 <= w[1].0), "{name} mask {i}: front not sorted by x");
            }
            total += lv.masks.len();
        }
        assert_eq!(total, 3027);
        let lv = Level::parse(&gd.read(&["DATA", "Levels", "Croisement01.rhp"]).unwrap()).unwrap();
        let m = &lv.masks[0];
        assert_eq!((m.layer, m.flags, m.x, m.y, m.w, m.h), (0, 7, 0, 0, 74, 562));
        assert_eq!(m.front, vec![(2, 521), (56, 521), (132, 521)]);
        assert!(m.is_behind(30.0, 500.0));
        assert!(!m.is_behind(30.0, 530.0));
        assert!(!m.is_behind(200.0, 500.0));
        let sher = Level::parse(&gd.read(&["DATA", "Levels", "sherwood.rhp"]).unwrap()).unwrap();
        assert_eq!(sher.dark_zones.len(), 1);
        assert_eq!(sher.dark_zones[0].modes, 4);
        assert!(point_in_poly(&sher.dark_zones[0].poly, 450.0, 600.0));
        assert!(!point_in_poly(&sher.dark_zones[0].poly, 5.0, 5.0));
    }

    #[test]
    fn patches_index_valid_masks_obstacles_doors() {
        let Some(gd) = test_game_data() else { return };
        let dir = gd.require(&["DATA", "Levels"]).unwrap();
        let mut total = 0usize;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "rhp") {
                let lv = Level::parse(&std::fs::read(e.path()).unwrap()).unwrap();
                let mut layer_masks = std::collections::HashMap::<u16, usize>::new();
                for m in &lv.masks {
                    *layer_masks.entry(m.layer).or_default() += 1;
                }
                let door_count: usize = lv.buildings.iter().map(|b| b.doors.len()).sum();
                for p in &lv.patches {
                    for &(layer, idx) in p.cells_on.iter().chain(&p.cells_off) {
                        let max = layer_masks.get(&layer).copied().unwrap_or(0);
                        assert!((idx as usize) < max, "{}: cell ({layer}, {idx}) >= {max}", e.path().display());
                    }
                    for &obs in p.obs_on.iter().chain(&p.obs_off) {
                        assert!((obs as usize) < lv.obstacles.len(), "{}: obs {obs}", e.path().display());
                    }
                    for &door in &p.doors {
                        assert!((door as usize) < door_count, "{}: door {door} >= {door_count}", e.path().display());
                    }
                    total += 1;
                }
            }
        }
        assert_eq!(total, 80);
    }
}
