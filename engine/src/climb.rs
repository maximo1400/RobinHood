//! Layer transitions via doors, stairs, ladders, walls and PPPP jumps. See notes/movement.md §5.
//! Game.exe [bin] FUN_00467a50 FUN_00469300 FUN_0046a900 FUN_00469770 FUN_0046a000 FUN_0049dbc0 0x496914 [inf]

use crate::anim::{AnimTable, dir_from_vector};
use crate::formats::rhs::RhsObject;
use crate::nav::{LinkKind, NavMesh, Vec2};
use crate::orders::Mover;
use crate::save::codec::{Bin, BinReader, BinWriter, Part, part, record, tagged};
use anyhow::{Result, bail};
use std::collections::VecDeque;

pub mod anims {
    pub const STAIRS_WALK: u16 = 7;
    pub const TURN: u16 = 50;
    /// Out over the parapet of a wall whose top stop is of type 6, and back down over it (`FUN_0046a000` 0x46a3bf,
    /// 0x46a260). Will and Stuteley have them; the original only logs their absence, the engine keeps 22 / 24 [eng].
    pub const VAULT: [u16; 2] = [255, 256];
    /// FUN_00469770
    pub const LADDER: [u16; 6] = [34, 35, 36, 37, 38, 39];
    /// FUN_0046a000
    pub const WALL: [u16; 6] = [19, 20, 22, 24, 21, 23];
    pub const JUMP_UP: [u16; 3] = [25, 26, 27];
    pub const DROP: [u16; 3] = [28, 29, 30];
    pub const HOP: [u16; 3] = [31, 32, 33];
    /// The hop of a hero who has melee opponents (`+0x268` != 0): take-off, flight, landing = 0x61, 0x63, 0x62
    /// (`FUN_0049dbc0` 0x49e3e5 / 0x49e422 / 0x49e47f); the sword stance is kept (`FUN_0046bcf0(9, 8)` in flight,
    /// `(1, 7)` on landing, 0x496c1d / 0x4977ef) [bin].
    pub const HOP_MELEE: [u16; 3] = [97, 99, 98];
}

/// 0x6774e4 0x6774a0 0x677690
const SPEED_UP: f32 = 15.0;
const SPEED_DROP: f32 = 20.0;
const SPEED_HOP: f32 = 8.0;
/// A hop's lift above the straight line (`FUN_004b6170`): `FUN_004b4260(Δ, 0.5, 0.7)` gives the velocity
/// `Δ / 6 + (0, 0, 0.7 · 16.02)` (`[0x6787ec]`), stepped twice a point with gravity `11.214` (`[0x6787fc]`): the
/// points at 1/3 and 2/3 of the way are `2 × 11.214` higher, whatever the length [bin].
const HOP_RISE: f32 = 2.0 * 0.7 * 16.02;
/// `[0x677484]` [bin]
const HANG_DROP: f32 = 50.0;
/// `[0x677438]`, `0x4773a6` [bin]
const SPEED_FALL: f32 = 10.0;
/// Height difference that makes a kind-0 jump a climb/drop instead of a hop (`FUN_0049dbc0`).
const BIG_STEP: i32 = 60;
/// FUN_0046a000 0x46a4fa FUN_00469770 0x469a49 [bin]
pub const WALL_TOP_REACH: f32 = 60.0;
pub const LADDER_TOP_REACH: f32 = 45.0;

fn top_reach(kind: u8) -> f32 {
    if kind == 3 { WALL_TOP_REACH } else { LADDER_TOP_REACH }
}

/// `door` moved `d` px toward `inner` (down the shaft from a top stop).
fn toward(door: Vec2, inner: Vec2, d: f32) -> Vec2 {
    let l = dist(door, inner);
    if l < 1e-3 {
        return door;
    }
    (door.0 + (inner.0 - door.0) / l * d, door.1 + (inner.1 - door.1) / l * d)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shaft {
    pub kind: u8,
    pub up_dir: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// Move to `to` with stride steps; `twice`: the anim is stepped twice per tick (running); `dir`: fixed facing.
    Walk { anim: u16, to: Vec2, twice: bool, dir: Option<u8> },
    /// Stands at `from` until the key frame, then at `to`.
    /// 0x4659a9 0x465b06 [bin]
    Play { anim: u16, dir: u8, from: Vec2, to: Vec2 },
    /// Straight flight over `ticks` (anim held on its last frame), lifted `arc` px over its middle third (rising and
    /// falling over the outer thirds, the hop's trajectory points).
    Fly { anim: u16, dir: u8, from: Vec2, to: Vec2, ticks: u32, arc: f32 },
    Switch { area: usize, layer: u16, inside: Option<bool> },
    /// Turns on the spot, one direction a tick (action 0x32, `0x4657fc`) [bin].
    Turn { dir: u8 },
    /// A leap over a parapet: strides toward `before` until the key frame puts him on `at`, then toward `after`
    /// (`0x46680b`, `0x4669bc`) [bin].
    Vault { anim: u16, dir: u8, before: Vec2, at: Vec2, at_dir: u8, after: Vec2 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transit {
    pub link: usize,
    pub kind: LinkKind,
    end_idx: usize,
    /// Keep the point because a new order can replace the path mid-crossing.
    end: crate::nav::PathPoint,
    phases: VecDeque<Phase>,
    started: bool,
    elapsed: u32,
    hang: Option<Vec2>,
    /// Past the key frame of a vault.
    landed: bool,
}

impl Transit {
    pub fn end_idx(&self) -> usize {
        self.end_idx
    }
    pub fn end(&self) -> &crate::nav::PathPoint {
        &self.end
    }
    pub fn label(&self) -> &'static str {
        match self.kind {
            LinkKind::Door => "door",
            LinkKind::BuildingDoor => "building door",
            LinkKind::Lift { kind: 1 } => "stairs",
            LinkKind::Lift { kind: 2 } => "ladder",
            LinkKind::Lift { .. } => "climb",
            LinkKind::Jump { .. } => "jump",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClimbState {
    pub transit: Option<Transit>,
    pub at_link: Option<usize>,
    pub shaft: Option<Shaft>,
    /// Screen pixels the sprite is drawn above its feet (jump arc).
    pub lift: f32,
    pub inside: bool,
    /// Visibility change to apply to the sprite this tick.
    pub vis_change: Option<bool>,
    /// Length of the stride made this tick (not saved).
    pub stride: f32,
    /// Long strides on water since the last splash (`sprite+0x228`, not saved).
    pub wading: u8,
    pub legup: Option<crate::actions::legup::LegUp>,
    /// The next PPPP jump is taken from Little John's hands (posture 0x10): 131 / 132 instead of
    /// 25 / 31, jump-up threshold 100, take-off 40 higher (`FUN_0049dbc0`, 0x496c4a) [bin].
    pub from_hands: bool,
    pub pick: Option<Pick>,
    /// Link whose lock was just picked; the scene clears its lock flags the same tick.
    pub unlocked: Option<usize>,
    /// Door link passed this tick, for the scene ([`crate::world::PatchSystem::patch_of_door`]).
    pub passed: Option<usize>,
    /// Fall of a character struck down on a crossing: a crossing is never broken off, he falls once across.
    pub fall: Option<u16>,
    /// He is dropping off a ladder or wall ([`fall_off`]): world y of the two ends.
    pub falls: Option<Vec2>,
    /// Ticks left and length of the outline around a hero passing a building door (action 0x132).
    pub glow: (u16, u16),
}

/// 0x582640 0x583630 [bin]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub link: usize,
    pub elapsed: u32,
}

/// The anims that take a climber from a ledge into the shaft below it.
fn is_top_mount(anim: u16) -> bool {
    anim == anims::WALL[3] || anim == anims::LADDER[3]
}

impl ClimbState {
    /// FUN_005243a0 [inf] FUN_0046a000 FUN_0049dbc0 [bin] [data]
    pub fn occlusion_feet(&self) -> Option<Vec2> {
        let t = self.transit.as_ref()?;
        match t.phases.front() {
            Some(&Phase::Play { anim, from, to, .. }) if t.started && from != to && !is_top_mount(anim) => {
                Some(if from.1 >= to.1 { from } else { to })
            }
            _ => t.hang,
        }
    }

    /// In the leap over a parapet (posture 9): all of 255, 256 until its key frame (`0x466838`, `0x4669eb`, `0x466a45`)
    /// [bin].
    pub fn vaulting(&self) -> bool {
        self.transit.as_ref().is_some_and(|t| match t.phases.front() {
            Some(Phase::Vault { at, after, .. }) => t.started && (at != after || !t.landed),
            _ => false,
        })
    }

    /// World point (x, y on the ground plane, z) of a jumper at `pos` in the air (posture 9): in the flight, and from the
    /// first tick on when he takes off from Little John's hands. The first tick of a landing or pull-up ends it
    /// (`0x496dad`, `0x4970dc`, `0x497424`, `0x4976f0`; `0x497227`, `0x497575`, `0x497835`) [bin].
    pub fn airborne(&self, nav: &NavMesh, pos: Vec2) -> Option<(f32, f32, f32)> {
        let t = self.transit.as_ref()?;
        let front = t.phases.front()?;
        use crate::actions::legup::anims::{RIDER_HOP, RIDER_LAUNCH};
        // The switch waits after the last tick of the flight.
        if !(matches!(t.kind, LinkKind::Jump { .. }) || self.falls.is_some())
            || !matches!(front, Phase::Fly { .. } | Phase::Switch { .. } | Phase::Play { anim: RIDER_HOP | RIDER_LAUNCH, .. })
        {
            return None;
        }
        let l = nav.links.get(t.link)?;
        // World y of the two ends: each lies on its floor.
        let (a, b) = (l.a.pos.1 + f32::from(l.heights.0), l.b.pos.1 + f32::from(l.heights.1));
        let (y0, y1) = if let Some(y) = self.falls { y } else if t.end.area == l.b.area { (a, b) } else { (b, a) };
        let y = match *front {
            Phase::Fly { ticks, .. } if t.started => y0 + (y1 - y0) * (t.elapsed as f32 / ticks as f32).min(1.0),
            Phase::Switch { .. } => y1,
            _ => y0,
        };
        Some((pos.0, y, y - pos.1 + self.lift))
    }

    /// Opacity of the door outline.
    pub fn glow_opacity(&self) -> Option<f32> {
        crate::highlight::fade(self.glow.0.into(), self.glow.1.into())
    }

    pub fn serialize_state(&self, w: &mut BinWriter) {
        self.save(w);
    }

    pub fn restore_state(r: &mut BinReader<'_>) -> Result<Self> {
        let mut c = Self::default();
        c.load(r)?;
        Ok(c)
    }
}

/// Where the strides after the key frame of a vault end.
fn vault_end(at: Vec2, after: Vec2, anim: u16, dir: u8, obj: &RhsObject, table: &AnimTable) -> Vec2 {
    let Some(g) = table.group(obj, anim, dir).map(|g| &obj.groups[g]) else { return at };
    let way: f32 = g.frames.iter().skip(g.unk as usize + 1).map(|f| f32::from(f.extra.unsigned_abs())).sum();
    toward(at, after, way.min(dist(at, after)))
}

/// On the rungs or the wall (`sprite+0x8c` = 4 or 5): from the end of the mount (the key frame of 24) to the end of the
/// step off (`0x46661f`, `0x465ae2`, `0x465c1a`, `0x46658a`) [bin].
fn on_rungs(m: &Mover, nav: &NavMesh, obj: &RhsObject) -> bool {
    let shaft = |a: usize| nav.areas.get(a).is_some_and(|a| matches!(a.lift, 2 | 3));
    let Some(t) = &m.climb.transit else { return m.area.is_some_and(shaft) };
    if !matches!(t.kind, LinkKind::Lift { kind: 2 | 3 }) {
        return false;
    }
    match t.phases.front() {
        Some(Phase::Walk { dir, .. }) => dir.is_some(),
        Some(&Phase::Play { anim, .. }) if t.started => {
            let off = [anims::LADDER[2], anims::LADDER[5], anims::WALL[2], anims::WALL[5]];
            let key = obj.groups.get(m.group).map_or(0, |g| g.unk as usize);
            off.iter().any(|&a| m.anim == a || m.anim == a + 193) || (anim == anims::WALL[3] && m.frame >= key)
        }
        Some(&Phase::Switch { area, .. }) => shaft(area),
        Some(Phase::Vault { at, after, .. }) => at == after && t.landed,
        _ => false,
    }
}

/// Killed or knocked out on a ladder or wall he drops in a straight line to its foot, turning over in the air (action
/// 0x12c: `FUN_004752d0`, `0x477334..0x47759c`) [bin]. `point`: the world point of a map point of an area.
pub fn fall_off(m: &mut Mover, nav: &NavMesh, obj: &RhsObject, table: &AnimTable, point: impl Fn(usize, Vec2) -> [f32; 3]) -> bool {
    const FALL: u16 = crate::actions::ids::FALL_KO;
    if m.climb.falls.is_some() || m.climb.fall.is_some() || !table.has(FALL) || !on_rungs(m, nav, obj) {
        return false;
    }
    let shaft = m.climb.transit.as_ref().and_then(|t| nav.links.get(t.link)).map(|l| l.b.area).or(m.area);
    let Some((li, l)) = nav.links.iter().enumerate().find(|(_, l)| {
        matches!(l.kind, LinkKind::Lift { .. }) && l.stop == 5 && Some(l.b.area) == shaft
    }) else {
        return false;
    };
    let (a, b) = (point(l.b.area, m.pos), point(l.a.area, l.a.pos));
    let way = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    let layer = nav.areas[l.a.area].layer;
    let phases = [
        Phase::Fly { anim: FALL, dir: m.dir, from: m.pos, to: l.a.pos, ticks: ((way / SPEED_FALL) as u32).max(1), arc: 0.0 },
        Phase::Switch { area: l.a.area, layer, inside: None },
    ];
    let end = crate::nav::PathPoint { pos: l.a.pos, area: l.a.area, layer, link: None };
    m.path = vec![end];
    m.next = 0;
    m.climb.at_link = None;
    m.climb.falls = Some((a[1], b[1]));
    m.climb.transit = Some(Transit { link: li, kind: l.kind, end_idx: 0, end, phases: phases.into(), started: false, elapsed: 0, hang: None, landed: false });
    true
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn dir_to(a: Vec2, b: Vec2) -> u8 {
    dir_from_vector(b.0 - a.0, b.1 - a.1)
}

pub fn shaft_of(nav: &NavMesh, area: usize) -> Option<Shaft> {
    let a = nav.areas.get(area)?;
    if a.lift == 0 {
        return None;
    }
    let up_dir = a
        .links
        .iter()
        .map(|&li| &nav.links[li])
        .find(|l| matches!(l.kind, LinkKind::Lift { .. }) && l.b.area == area && l.door.is_some())
        .map(|l| {
            let d = l.door.unwrap();
            if is_bottom(l.stop, d, l.b.pos) { dir_to(d, l.b.pos) } else { dir_to(l.b.pos, d) }
        })
        .unwrap_or(0);
    Some(Shaft { kind: a.lift, up_dir })
}

fn is_bottom(stop: u8, door: Vec2, inner: Vec2) -> bool {
    match stop {
        5 => true,
        4 | 6 => false,
        _ => inner.1 < door.1,
    }
}

/// A lock picker at a locked door with `+0x8f` starts [`Pick`] instead.
/// FUN_00467a50 0x4684ca 0x468475 0x46852c 0x51abe0 [bin]
pub fn prepare(m: &mut Mover, nav: &NavMesh, obj: &RhsObject, table: &AnimTable, user: crate::nav::DoorUser, melee: bool) -> bool {
    if m.climb.transit.is_some() {
        return true;
    }
    if let Some(p) = m.climb.pick {
        if nav.is_door_lockpickable(p.link) && m.climb.at_link.is_some() {
            return true;
        }
        m.climb.pick = None;
    }
    m.climb.shaft = m.area.and_then(|a| shaft_of(nav, a));
    if m.climb.at_link.is_none() {
        top_reached(m, nav);
        skip_interior(m, nav);
    }
    let Some(k) = m.climb.at_link.take() else { return true };
    if k + 1 >= m.path.len() || m.next != k + 1 {
        return true;
    }
    let Some(li) = m.path[k].link else { return true };
    let Some(link) = nav.links.get(li) else { return true };
    if matches!(link.kind, LinkKind::Door | LinkKind::BuildingDoor) {
        if !nav.is_link_open(li, user) {
            return false;
        }
        if matches!(user, crate::nav::DoorUser::Pc { .. }) && nav.is_door_lockpickable(li) {
            m.climb.at_link = Some(k);
            m.climb.pick = Some(Pick { link: li, elapsed: 0 });
            return true;
        }
    }
    let (p0, p1) = (m.path[k].pos, m.path[k + 1].pos);
    let (to_area, to_layer) = (m.path[k + 1].area, m.path[k + 1].layer);
    let from_a = m.path[k].area == link.a.area;
    let mv = m.move_anim(table);
    let has = |a: u16| table.has(a);
    let pick = |a: u16| if has(a) { a } else { mv };
    let door = link.door.unwrap_or(((p0.0 + p1.0) / 2.0, (p0.1 + p1.1) / 2.0));
    let mut ph = Vec::new();
    // A player's character crouches at the edge before he climbs or drops from it, and stands up once he has pulled
    // himself onto one; soldiers do neither (`0x4698c0`, `0x469ac4`, `0x46a122`, `0x46a45f`) [bin].
    let pc = matches!(user, crate::nav::DoorUser::Pc { .. });
    let posture = |anim: u16, dir: u8, at: Vec2| (pc && has(anim)).then_some(Phase::Play { anim, dir, from: at, to: at });
    use crate::actions::ids::{CROUCH_DOWN, STAND_UP};
    let switch = |inside| Phase::Switch { area: to_area, layer: to_layer, inside };
    match link.kind {
        LinkKind::Door => {
            ph.push(Phase::Walk { anim: mv, to: door, twice: false, dir: None });
            ph.push(switch(None));
            ph.push(Phase::Walk { anim: mv, to: p1, twice: false, dir: None });
        }
        LinkKind::BuildingDoor => {
            // FUN_00469300 FUN_00489680
            ph.push(Phase::Walk { anim: mv, to: door, twice: false, dir: None });
            ph.push(switch(Some(from_a)));
            ph.push(Phase::Walk { anim: mv, to: p1, twice: false, dir: None });
        }
        LinkKind::Lift { kind: 1 } => {
            let stairs = m.ready_anim(pick(anims::STAIRS_WALK), table);
            // Running keeps the stairs walk, stepped twice per tick.
            // FUN_0046a900 0x466b75 [bin]
            let run = m.running && has(anims::STAIRS_WALK);
            let ((first, twice1), (second, twice2)) = if from_a { ((mv, false), (stairs, run)) } else { ((stairs, run), (mv, false)) };
            ph.push(Phase::Walk { anim: first, to: door, twice: twice1, dir: None });
            ph.push(switch(None));
            ph.push(Phase::Walk { anim: second, to: p1, twice: twice2, dir: None });
        }
        LinkKind::Lift { kind } => {
            // The steps to and from the shaft are walked upright whatever the order (`0x4697ec`, `0x469bf5`) [bin].
            let mv = if mv == crate::actions::ids::CROUCH_WALK { pick(crate::anim::ids::WALK) } else { mv };
            let ids = if kind == 3 { anims::WALL } else { anims::LADDER.map(|a| m.ready_anim(a, table)) };
            let [mount_bottom, up, off_top, mount_top, down, off_bottom] = ids;
            let inner = link.b.pos;
            let bottom = is_bottom(link.stop, door, inner);
            let up_dir = if bottom { dir_to(door, inner) } else { dir_to(inner, door) };
            let climb = |anim: u16, to: Vec2| {
                if has(anim) {
                    Phase::Walk { anim, to, twice: false, dir: Some(up_dir) }
                } else {
                    Phase::Walk { anim: mv, to, twice: false, dir: None }
                }
            };
            let play = |anim: u16, at: Vec2| Phase::Play { anim, dir: up_dir, from: at, to: at };
            let below_top = toward(door, inner, top_reach(kind));
            match (from_a, bottom) {
                (true, true) => {
                    ph.push(Phase::Walk { anim: mv, to: door, twice: false, dir: None });
                    if has(mount_bottom) {
                        ph.push(play(mount_bottom, door));
                    }
                    ph.push(switch(None));
                    ph.push(climb(up, p1));
                }
                (false, true) => {
                    ph.push(climb(down, door));
                    if has(off_bottom) {
                        ph.push(play(off_bottom, door));
                    }
                    ph.push(switch(None));
                    ph.push(Phase::Walk { anim: mv, to: p1, twice: false, dir: None });
                }
                (true, false) => {
                    ph.push(Phase::Walk { anim: mv, to: door, twice: false, dir: None });
                    if link.stop == 6 && has(anims::VAULT[1]) {
                        let g = table.group(obj, anims::VAULT[1], up_dir);
                        let reach: f32 = g.map_or(0.0, |g| obj.groups[g].frames.iter().map(|f| f32::from(f.extra.unsigned_abs())).sum());
                        let far = dist(m.pos, door);
                        if far > reach {
                            let to = toward(door, m.pos, reach);
                            ph.clear();
                            ph.push(Phase::Walk { anim: mv, to, twice: false, dir: None });
                        } else {
                            ph.clear();
                        }
                        ph.push(Phase::Vault { anim: anims::VAULT[1], dir: (up_dir + 8) & 15, before: door, at: p1, at_dir: up_dir, after: p1 });
                        ph.push(switch(None));
                    } else if has(mount_top) {
                        if pc {
                            ph.push(Phase::Turn { dir: up_dir });
                        }
                        ph.extend(posture(CROUCH_DOWN, up_dir, door));
                        // The key frame (24) or the end (37) sets him on the inside point.
                        // 0x465b06 0x466633 [bin]
                        ph.push(Phase::Play { anim: mount_top, dir: up_dir, from: door, to: p1 });
                        ph.push(switch(None));
                    } else {
                        ph.push(switch(None));
                        ph.push(climb(down, p1));
                    }
                }
                (false, false) if kind == 3 && has(off_top) => {
                    // FUN_0046a000
                    let here = m.pos;
                    let start = if dist(here, door) > dist(below_top, door) + 0.5 { below_top } else { here };
                    if start != here {
                        ph.push(climb(up, start));
                    }
                    if link.stop == 6 && has(anims::VAULT[0]) {
                        ph.push(Phase::Vault { anim: anims::VAULT[0], dir: up_dir, before: start, at: door, at_dir: up_dir, after: p1 });
                    } else {
                        ph.push(Phase::Play { anim: off_top, dir: up_dir, from: start, to: door });
                    }
                    ph.push(switch(None));
                    let at = if let Some(Phase::Vault { at, after, .. }) = ph.iter().rev().nth(1) { vault_end(*at, *after, anims::VAULT[0], up_dir, obj, table) } else { door };
                    ph.extend(posture(STAND_UP, up_dir, at));
                    ph.push(Phase::Walk { anim: mv, to: p1, twice: false, dir: None });
                }
                (false, false) => {
                    // The layer switch is applied with it so that the ledge masks do not cover the get-off
                    // [inf].
                    // FUN_00469770 [bin] [data]
                    let here = m.pos;
                    let start = if dist(here, door) > dist(below_top, door) + 0.5 { below_top } else { here };
                    if start != here {
                        ph.push(climb(up, start));
                    }
                    ph.push(switch(None));
                    if has(off_top) {
                        ph.push(play(off_top, door));
                        ph.extend(posture(STAND_UP, up_dir, door));
                    } else {
                        ph.push(climb(up, door));
                    }
                    ph.push(Phase::Walk { anim: mv, to: p1, twice: false, dir: None });
                }
            }
        }
        LinkKind::Jump { kind } => {
            let (hf, ht) = if from_a { (link.heights.0, link.heights.1) } else { (link.heights.1, link.heights.0) };
            let dh = ht as i32 - hf as i32;
            let dir = dir_to(p0, p1);
            // Drops are never taken from the hands.
            // 0x496c4a [bin]
            let hands = std::mem::take(&mut m.climb.from_hands);
            let big = if hands { crate::actions::legup::BIG_STEP_FROM_HANDS } else { BIG_STEP };
            let (mut set, speed, target_drop, arc) = if kind == 0 && dh >= big {
                (anims::JUMP_UP, SPEED_UP, 60.0, 0.0)
            } else if kind == 0 && dh <= -BIG_STEP && !hands {
                (anims::DROP, SPEED_DROP, 0.0, 0.0)
            } else if melee && anims::HOP_MELEE.iter().all(|&a| has(a)) {
                // 0x49e395 [bin]: tested before the posture (crouched / hands) variants.
                (anims::HOP_MELEE, SPEED_HOP, 0.0, 1.0)
            } else {
                (anims::HOP, SPEED_HOP, 0.0, 1.0)
            };
            let raise = if hands { crate::actions::legup::HANDS_HEIGHT } else { 0.0 };
            if hands && set != anims::HOP_MELEE {
                use crate::actions::legup::anims as lu;
                set[0] = if set == anims::JUMP_UP { lu::RIDER_LAUNCH } else { lu::RIDER_HOP };
            }
            // He hangs from the edge first: 50 lower from the key frame of 28 on (`0x497458`) [bin].
            let raise = if set == anims::DROP { -HANG_DROP } else { raise };
            let hf = hf as f32;
            let top = (p0.0, p0.1 - raise);
            let land = (p1.0, p1.1 + target_drop);
            let wz = ht as f32 - target_drop;
            let l3 = ((p1.0 - p0.0).powi(2) + (p1.1 + ht as f32 - p0.1 - hf).powi(2) + (wz - hf - raise).powi(2)).sqrt();
            let ticks = ((l3 / speed - 1.0).round() as i32).max(1) as u32;
            let arc = arc * HOP_RISE;
            // FUN_0049dbc0 0x49de4e 0x49e122 0x49e4a5; landings 0x49e048 0x49e24f 0x49e63b [bin].
            let (before, after) = match set[1] {
                a if a == anims::JUMP_UP[1] => (m.crouched.then_some(STAND_UP), (!m.crouched).then_some(STAND_UP)),
                a if a == anims::DROP[1] => ((!m.crouched).then_some(CROUCH_DOWN), (!m.crouched).then_some(STAND_UP)),
                a if a == anims::HOP[1] => (m.crouched.then_some(STAND_UP), m.crouched.then_some(CROUCH_DOWN)),
                _ => (None, None),
            };
            // From the hands he is upright already.
            ph.extend(before.filter(|_| !hands).and_then(|a| posture(a, dir, p0)));
            if has(set[0]) {
                ph.push(Phase::Play { anim: set[0], dir, from: p0, to: top });
            }
            ph.push(Phase::Fly { anim: pick(set[1]), dir, from: top, to: land, ticks, arc });
            ph.push(switch(None));
            if has(set[2]) {
                ph.push(Phase::Play { anim: set[2], dir, from: land, to: p1 });
            }
            ph.extend(after.and_then(|a| posture(a, dir, p1)));
        }
    }
    m.climb.transit = Some(Transit { link: li, kind: link.kind, end_idx: k + 1, end: m.path[k + 1], phases: ph.into(), started: false, elapsed: 0, hang: None, landed: false });
    true
}

/// Interior travel takes no time. Start crossing the exit door this tick.
/// FUN_00467a50 [bin]
fn skip_interior(m: &mut Mover, nav: &NavMesh) {
    let Some(a) = m.area else { return };
    if !nav.areas.get(a).is_some_and(|x| x.interior) {
        return;
    }
    while m.next < m.path.len() && m.path[m.next].area == a {
        let p = m.path[m.next];
        m.pos = p.pos;
        m.layer = p.layer;
        if m.next + 1 == m.path.len() {
            break;
        }
        m.next += 1;
        if p.link.is_some() {
            m.climb.at_link = Some(m.next - 1);
            break;
        }
    }
}

/// FUN_0046a000 FUN_00469770
fn top_reached(m: &mut Mover, nav: &NavMesh) {
    let Some(shaft) = m.climb.shaft else { return };
    if !matches!(shaft.kind, 2 | 3) || m.next + 1 >= m.path.len() || !m.is_moving() {
        return;
    }
    let pt = m.path[m.next];
    let Some(link) = pt.link.and_then(|li| nav.links.get(li)) else { return };
    let (Some(door), LinkKind::Lift { kind }) = (link.door, link.kind) else { return };
    if kind != shaft.kind {
        return;
    }
    let reach = top_reach(kind);
    if Some(pt.area) != m.area || link.b.area != pt.area || is_bottom(link.stop, door, link.b.pos) {
        return;
    }
    let d = dist(m.pos, door);
    if d <= reach + 0.5 && dist(pt.pos, door) < d {
        m.climb.at_link = Some(m.next);
        m.next += 1;
    }
}

/// FUN_00494920 [bin] [data]
const PICK_LOCK: u16 = 239;

/// FUN_00496510 [bin]
pub fn step_pick(m: &mut Mover, obj: &RhsObject, table: &AnimTable) -> bool {
    let Some(mut p) = m.climb.pick else { return false };
    let far = m.climb.at_link.and_then(|k| m.path.get(k + 1)).map_or(m.pos, |e| e.pos);
    if p.elapsed == 0 {
        let wanted = if dist(m.pos, far) > 0.5 { dir_to(m.pos, far) } else { m.dir };
        if m.dir != wanted {
            m.dir = crate::orders::step_turn(m.dir, wanted);
            m.group = table.group(obj, m.anim, m.dir).unwrap_or(m.group);
            return true;
        }
        if table.has(PICK_LOCK) {
            m.set_anim(PICK_LOCK, obj, table);
        }
    }
    p.elapsed += 1;
    m.play_tick(obj, true);
    if p.elapsed as u64 >= m.group_ticks(obj) || !table.has(PICK_LOCK) {
        m.climb.pick = None;
        m.climb.unlocked = Some(p.link);
    } else {
        m.climb.pick = Some(p);
    }
    true
}

/// One tick of the current transition. Returns false when there is none.
pub fn step(m: &mut Mover, obj: &RhsObject, table: &AnimTable) -> bool {
    let Some(mut t) = m.climb.transit.take() else { return false };
    loop {
        let Some(&phase) = t.phases.front() else {
            let end = t.end;
            // A top mount lets go below the shaft's inner point: keep that spot and climb on down from
            // the next path point instead of snapping back up.
            let past = matches!(t.kind, LinkKind::Lift { kind: 2 | 3 })
                && m.area == Some(end.area)
                && m.path.get(t.end_idx) == Some(&end)
                && t.end_idx + 1 < m.path.len()
                && dist(m.pos, end.pos) > 0.5
                && dist(m.pos, m.path[t.end_idx + 1].pos) < dist(end.pos, m.path[t.end_idx + 1].pos);
            if !past {
                m.pos = end.pos;
            }
            m.area = Some(end.area);
            m.layer = end.layer;
            m.next = if past {
                t.end_idx + 1
            } else if m.path.get(t.end_idx) == Some(&end) {
                t.end_idx
            } else {
                m.path.iter().position(|p| dist(p.pos, end.pos) > 0.5 || p.link.is_some()).unwrap_or(m.path.len())
            };
            m.climb.lift = 0.0;
            m.climb.falls = None;
            // Still on the ladder or wall: the climb goes on without a frame of the walk between.
            if !anims::LADDER.contains(&m.anim) && !anims::WALL.contains(&m.anim) && m.anim != anims::VAULT[1] {
                let mv = m.move_anim(table);
                m.set_anim(mv, obj, table);
            }
            return true;
        };
        if !t.started {
            t.started = true;
            t.elapsed = 0;
            if !matches!(phase, Phase::Switch { .. }) {
                t.hang = None;
            }
            match phase {
                Phase::Walk { anim, dir, to, .. } => {
                    m.dir = dir.unwrap_or_else(|| if dist(m.pos, to) > 0.5 { dir_to(m.pos, to) } else { m.dir });
                    if m.anim != anim {
                        m.set_anim(anim, obj, table);
                    }
                }
                Phase::Play { anim, dir, from, .. } | Phase::Fly { anim, dir, from, .. } => {
                    m.dir = dir;
                    m.pos = from;
                    m.set_anim(anim, obj, table);
                }
                Phase::Vault { anim, .. } => {
                    t.landed = false;
                    m.set_anim(anim, obj, table);
                }
                Phase::Turn { .. } => {
                    if table.has(anims::TURN) {
                        m.set_anim(anims::TURN, obj, table);
                    }
                }
                Phase::Switch { area, layer, inside } => {
                    m.area = Some(area);
                    m.layer = layer;
                    if let Some(i) = inside
                        && i != m.climb.inside
                    {
                        m.climb.inside = i;
                        m.climb.vis_change = Some(!i);
                    }
                    if t.kind == LinkKind::Door {
                        m.climb.passed = Some(t.link);
                    }
                    t.phases.pop_front();
                    // FUN_00469300, 0x4965cb: 0.03 s per px from the doorway to the point, 20 ticks each [bin].
                    if let (Some(_), Some(&Phase::Walk { to, .. })) = (inside, t.phases.front()) {
                        let ticks = (dist(m.pos, to) * 0.6) as u16;
                        m.climb.glow = (ticks, ticks);
                    }
                    t.started = false;
                    continue;
                }
            }
        }
        let done = match phase {
            Phase::Walk { to, twice, dir, .. } => walk_tick(m, obj, table, to, twice, dir),
            Phase::Play { anim, from, to, .. } => {
                let total = m.group_ticks(obj).max(1);
                t.elapsed += 1;
                m.play_tick(obj, true);
                let key = obj.groups.get(m.group).map_or(0, |g| g.unk as usize);
                let done = t.elapsed as u64 >= total;
                let moved = done || m.frame >= key;
                m.pos = if moved { to } else { from };
                // Pulled up onto the ledge: the layer change that follows takes effect now, so the wall in
                // front of the shaft does not hide the rest of the anim **[inf]**. Going down, the ledge's
                // own layer, whose battlements hide him, stays until the anim ends [bin].
                if moved
                    && from != to
                    && !is_top_mount(anim)
                    && let Some(&Phase::Switch { area, layer, .. }) = t.phases.get(1)
                {
                    m.area = Some(area);
                    m.layer = layer;
                }
                done
            }
            Phase::Fly { from, to, ticks, arc, .. } => {
                t.elapsed += 1;
                let f = (t.elapsed as f32 / ticks as f32).min(1.0);
                m.pos = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
                m.climb.lift = arc * (3.0 * f).min(3.0 * (1.0 - f)).min(1.0);
                m.play_tick(obj, true);
                t.elapsed >= ticks
            }
            Phase::Vault { dir, before, at, at_dir, after, .. } => {
                let total = m.group_ticks(obj).max(1);
                t.elapsed += 1;
                if !t.landed {
                    m.dir = crate::orders::step_turn(m.dir, dir);
                    m.group = table.group(obj, m.anim, m.dir).unwrap_or(m.group);
                }
                m.play_tick(obj, true);
                let g = &obj.groups[m.group];
                let stride = if m.frame_tick == 0 { g.frames[m.frame].extra.unsigned_abs() } else { 0 };
                if !t.landed && m.frame >= g.unk as usize {
                    t.landed = true;
                    m.pos = at;
                    m.dir = at_dir;
                    m.group = table.group(obj, m.anim, m.dir).unwrap_or(m.group);
                    // The ground under the rest of the leap is that beyond the parapet (`0x46695b`) [bin].
                    if at != after && let Some(&Phase::Switch { area, layer, .. }) = t.phases.get(1) {
                        (m.area, m.layer) = (Some(area), layer);
                    }
                } else {
                    let to = if t.landed { after } else { before };
                    m.pos = toward(m.pos, to, f32::from(stride).min(dist(m.pos, to)));
                }
                t.elapsed as u64 >= total
            }
            Phase::Turn { dir } => {
                m.dir = crate::orders::step_turn(m.dir, dir);
                m.group = table.group(obj, m.anim, m.dir).unwrap_or(m.group);
                m.play_tick(obj, true);
                m.dir == dir
            }
            Phase::Switch { .. } => unreachable!(),
        };
        if done {
            t.phases.pop_front();
            t.started = false;
            if let Phase::Play { anim, from, to, .. } = phase
                && from != to
                && !is_top_mount(anim)
            {
                t.hang = Some(if from.1 >= to.1 { from } else { to });
            }
            if matches!(phase, Phase::Fly { .. }) {
                m.climb.lift = 0.0;
            }
        }
        break;
    }
    m.climb.transit = Some(t);
    true
}

/// One tick of a walk/climb toward `to`; true when arrived.
fn walk_tick(m: &mut Mover, obj: &RhsObject, table: &AnimTable, to: Vec2, twice: bool, dir: Option<u8>) -> bool {
    if dist(m.pos, to) <= 0.5 {
        m.pos = to;
        return true;
    }
    let mut turning = false;
    match dir {
        Some(d) => m.dir = d,
        None => {
            let wanted = dir_to(m.pos, to);
            turning = wanted != m.dir;
            if turning {
                let d = (wanted as i32 - m.dir as i32).rem_euclid(16);
                m.dir = ((m.dir as i32 + if d <= 8 { 1 } else { -1 }).rem_euclid(16)) as u8;
            }
        }
    }
    m.group = table.group(obj, m.anim, m.dir).unwrap_or(m.group);
    let Some(step) = m.frame_step(obj, twice) else { return false };
    let mut step = step;
    if step == 0.0 {
        // Anim without strides (e.g. a missing climb anim): keep moving slowly.
        if m.frame_tick != 0 || obj.groups[m.group].frames.iter().any(|f| f.extra != 0) {
            return false;
        }
        step = 2.0;
    }
    if turning {
        step = (step * 0.6).max(0.7);
    }
    let rem = dist(m.pos, to);
    if rem <= step {
        m.pos = to;
        return true;
    }
    let f = step / rem;
    m.pos = (m.pos.0 + (to.0 - m.pos.0) * f, m.pos.1 + (to.1 - m.pos.1) * f);
    false
}

/// Anim, stepped twice per tick and fixed facing of a leg inside a shaft; running doubles the steps.
/// 0x57dcf0 0x57dd90 0x466b75 0x466451 0x4663b9 [bin]
pub fn shaft_anim(shaft: Shaft, going_up: bool, running: bool, table: &AnimTable) -> Option<(u16, bool, Option<u8>)> {
    let (anim, dir) = match shaft.kind {
        1 => (anims::STAIRS_WALK, None),
        k => {
            let ids = if k == 3 { anims::WALL } else { anims::LADDER };
            (if going_up { ids[1] } else { ids[4] }, Some(shaft.up_dir))
        }
    };
    table.has(anim).then_some((anim, running, dir))
}


part!(ClimbState {
    transit, at_link, shaft, lift, inside, vis_change,
    // Leg-up (save version 12).
    legup, from_hands,
    // Lock being picked (save version 27).
    pick,
    fall since 55 = None,
    glow since 57 = (0, 0),
    falls since 63 = None,
});
record!(Shaft { kind, up_dir });
record!(Pick { link, elapsed });
tagged!(LinkKind, "LinkKind" { 0 => Door, 1 => BuildingDoor, 2 => Lift { kind }, 3 => Jump { kind } });
tagged!(Phase, "Phase" {
    0 => Walk { anim, to, twice, dir },
    1 => Play { anim, dir, from, to },
    2 => Fly { anim, dir, from, to, ticks, arc },
    3 => Switch { area, layer, inside },
    4 => Turn { dir },
    5 => Vault { anim, dir, before, at, at_dir, after },
});

/// `hang` is not saved.
impl Bin for Transit {
    fn write(&self, w: &mut BinWriter) {
        w.put(&self.link);
        w.put(&self.kind);
        w.put(&self.end_idx);
        w.put(&self.end);
        w.put(&self.phases);
        w.put(&self.started);
        w.put(&self.elapsed);
        w.put(&self.landed);
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        Ok(Transit {
            link: r.get()?,
            kind: r.get()?,
            end_idx: r.get()?,
            end: r.get()?,
            phases: r.get()?,
            started: r.get()?,
            elapsed: r.get()?,
            hang: None,
            landed: r.version() >= 63 && r.get()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::level::Level;
    use crate::formats::rhs::Rhs;
    use crate::gamedata::test_game_data;
    use crate::nav::{Caps, Link};

    fn level(name: &str) -> Option<NavMesh> {
        let gd = test_game_data()?;
        let rhp = gd.read(&["DATA", "Levels", &format!("{name}.rhp")]).unwrap();
        Some(NavMesh::build(&Level::parse(&rhp).unwrap(), &rhp).unwrap())
    }

    fn character(stem: &str) -> Option<RhsObject> {
        let gd = test_game_data()?;
        let d = gd.read(&["DATA", "Characters", &format!("{stem}.rhs")]).unwrap();
        Some(Rhs::parse(&d).unwrap().objects.remove(0))
    }

    #[derive(Debug, Clone, Copy)]
    struct Tick {
        anim: u16,
        layer: u16,
        pos: Vec2,
        lift: f32,
        inside: bool,
        label: Option<&'static str>,
    }

    fn run(nav: &NavMesh, obj: &RhsObject, from: (Vec2, usize), to: (Vec2, usize), caps: Caps) -> Option<Vec<Tick>> {
        run_melee(nav, obj, from, to, caps, false)
    }

    fn run_melee(nav: &NavMesh, obj: &RhsObject, from: (Vec2, usize), to: (Vec2, usize), caps: Caps, melee: bool) -> Option<Vec<Tick>> {
        let table = AnimTable::new(obj);
        let path = nav.find_path_caps(from.1, from.0, to.1, to.0, caps)?;
        let mut m = Mover::new(from.0, Some(from.1), nav.areas[from.1].layer, 0, ids_walk(), table.group(obj, ids_walk(), 0)?);
        assert!(m.follow(path, false, obj, &table));
        let mut out = Vec::new();
        for _ in 0..4000 {
            prepare(&mut m, nav, obj, &table, caps.user, melee);
            m.step(obj, &table);
            out.push(Tick {
                anim: m.anim,
                layer: m.layer,
                pos: m.pos,
                lift: m.climb.lift,
                inside: m.climb.inside,
                label: m.climb.transit.as_ref().map(|t| t.label()),
            });
            if !m.is_moving() {
                return Some(out);
            }
        }
        panic!("mover did not arrive");
    }

    fn ids_walk() -> u16 {
        crate::anim::ids::WALK
    }

    fn anim_seq(t: &[Tick]) -> Vec<u16> {
        let mut v: Vec<u16> = Vec::new();
        for x in t {
            if v.last() != Some(&x.anim) {
                v.push(x.anim);
            }
        }
        v
    }

    fn subseq(hay: &[u16], needle: &[u16]) -> bool {
        let mut it = hay.iter();
        needle.iter().all(|n| it.any(|h| h == n))
    }

    fn near(nav: &NavMesh, area: usize, p: Vec2) -> Vec2 {
        nav.areas[area].nearest_free(p, nav.half, 16).unwrap()
    }

    fn lift(nav: &NavMesh, kind: u8) -> (usize, usize) {
        for (i, l) in nav.links.iter().enumerate() {
            if l.kind == (LinkKind::Lift { kind }) && l.stop == 5 {
                let shaft = l.b.area;
                if let Some(j) = nav.links.iter().position(|t| t.kind == l.kind && t.stop == 4 && t.b.area == shaft) {
                    return (i, j);
                }
            }
        }
        panic!("no lift of kind {kind}");
    }

    #[test]
    fn ladder_up_and_down_plays_climb_anims() {
        let (Some(nav), Some(robin)) = (level("derby"), character("RobinHood")) else { return };
        let (bot, top) = lift(&nav, 2);
        let (b, t) = (&nav.links[bot], &nav.links[top]);
        let ground = (near(&nav, b.a.area, b.a.pos), b.a.area);
        let upper = (near(&nav, t.a.area, t.a.pos), t.a.area);
        let up = run(&nav, &robin, ground, upper, Caps::ALL).unwrap();
        let seq = anim_seq(&up);
        assert!(subseq(&seq, &anims::LADDER[..3]), "ladder up: {seq:?}");
        assert!(!seq.contains(&anims::LADDER[4]), "a frame of the climb down: {seq:?}");
        assert_eq!(up.last().unwrap().layer, nav.areas[t.a.area].layer);
        let climb: Vec<&Tick> = up.iter().filter(|x| x.anim == anims::LADDER[1]).collect();
        assert!(climb.len() > 5 && climb.last().unwrap().pos.1 < climb[0].pos.1 - 10.0);
        let down = run(&nav, &robin, upper, ground, Caps::ALL).unwrap();
        let seq = anim_seq(&down);
        assert!(subseq(&seq, &anims::LADDER[3..]), "ladder down: {seq:?}");
        assert_eq!(down.last().unwrap().layer, nav.areas[b.a.area].layer);
        let soldier = character("Archer00");
        if let Some(s) = soldier
            && AnimTable::new(&s).has(anims::LADDER[1])
        {
            let g = run(&nav, &s, ground, upper, Caps::NPC).unwrap();
            assert!(anim_seq(&g).contains(&anims::LADDER[1]));
        }
    }

    #[test]
    fn wall_climb_stops_below_the_ledge() {
        let (Some(nav), Some(robin)) = (level("lincoln"), character("RobinHood")) else { return };
        let (b, t) = nav
            .links
            .iter()
            .filter(|l| l.kind == (LinkKind::Lift { kind: 3 }) && l.stop == 5)
            .find_map(|b| nav.links.iter().find(|t| t.kind == b.kind && t.stop != 5 && t.b.area == b.b.area).map(|t| (b, t)))
            .unwrap();
        let door = t.door.unwrap();
        let table = AnimTable::new(&robin);
        let key = |anim: u16| robin.groups[table.group(&robin, anim, 0).unwrap()].unk as usize;
        assert_eq!((key(anims::WALL[2]), key(anims::WALL[3])), (4, 5));
        let ground = (near(&nav, b.a.area, b.a.pos), b.a.area);
        let upper = (near(&nav, t.a.area, t.a.pos), t.a.area);
        let up = run(&nav, &robin, ground, upper, Caps::ALL).unwrap();
        assert!(subseq(&anim_seq(&up), &anims::WALL[..3]), "wall up: {:?}", anim_seq(&up));
        let off: Vec<&Tick> = up.iter().filter(|x| x.anim == anims::WALL[2]).collect();
        let d0 = dist(off[0].pos, door);
        assert!((d0 - WALL_TOP_REACH).abs() <= 3.5, "22 starts {d0} px below the ledge");
        assert!(dist(off.last().unwrap().pos, door) < 0.5, "22 ends on the doorway");
        let moves = off.windows(2).filter(|w| dist(w[0].pos, w[1].pos) > 0.1).count();
        assert_eq!(moves, 1);
        assert_eq!(up.last().unwrap().layer, nav.areas[t.a.area].layer);

        let down = run(&nav, &robin, upper, ground, Caps::ALL).unwrap();
        assert!(subseq(&anim_seq(&down), &anims::WALL[3..]), "wall down: {:?}", anim_seq(&down));
        let mount: Vec<&Tick> = down.iter().filter(|x| x.anim == anims::WALL[3]).collect();
        assert!(dist(mount[0].pos, door) < 0.5);
        let hang = mount.last().unwrap().pos;
        assert!(dist(hang, t.b.pos) < 0.5, "24 ends on the inside point");
        let ledge = nav.areas[t.a.area].layer;
        assert!(mount[..mount.len() - 1].iter().all(|x| x.layer == ledge), "the battlements hide him until 24 ends");
        let steps = &down[down.iter().position(|x| x.anim == anims::WALL[3]).unwrap()..];
        let left = steps.iter().position(|x| !anims::WALL.contains(&x.anim)).unwrap();
        assert!(steps[left..].iter().all(|x| !anims::WALL.contains(&x.anim)), "no walking frame between mount and climb");
        // Climbing down never goes back up toward the ledge.
        let first_down = down.iter().position(|x| x.anim == anims::WALL[4]).unwrap();
        let mut last = dist(hang, door);
        for x in &down[first_down..] {
            if x.anim != anims::WALL[4] {
                break;
            }
            let d = dist(x.pos, door);
            assert!(d + 0.01 >= last, "climbed back up: {d} < {last}");
            last = d;
        }
        assert_eq!(down.last().unwrap().layer, nav.areas[b.a.area].layer);
    }

    #[test]
    fn stairs_use_the_stairs_walk() {
        let (Some(nav), Some(robin)) = (level("derby"), character("RobinHood")) else { return };
        let (bot, top) = lift(&nav, 1);
        let (b, t) = (&nav.links[bot], &nav.links[top]);
        let ticks = run(&nav, &robin, (near(&nav, b.a.area, b.a.pos), b.a.area), (near(&nav, t.a.area, t.a.pos), t.a.area), Caps::NPC).unwrap();
        assert!(anim_seq(&ticks).contains(&anims::STAIRS_WALK));
        assert!(ticks.iter().any(|x| x.label == Some("stairs")));
        assert_eq!(ticks.last().unwrap().layer, nav.areas[t.a.area].layer);
    }

    /// 0x466b75 0x466451 [bin]
    #[test]
    fn running_doubles_the_steps_in_a_shaft() {
        let (Some(nav), Some(robin)) = (level("derby"), character("RobinHood")) else { return };
        let table = AnimTable::new(&robin);
        // Pixels over 24 ticks in a shaft of this kind.
        let speed = |kind: u8, running: bool| {
            let area = nav.links[lift(&nav, kind).0].b.area;
            let layer = nav.areas[area].layer;
            let mut m = Mover::new((0.0, 0.0), Some(area), layer, 0, ids_walk(), table.group(&robin, ids_walk(), 0).unwrap());
            m.climb.shaft = shaft_of(&nav, area);
            m.path = vec![crate::nav::PathPoint { pos: (0.0, -5000.0), area, layer, link: None }];
            m.running = running;
            for _ in 0..24 {
                m.step(&robin, &table);
            }
            (m.anim, (-m.pos.1).round())
        };
        assert_eq!(speed(1, false), (anims::STAIRS_WALK, 120.0));
        assert_eq!(speed(1, true), (anims::STAIRS_WALK, 240.0));
        assert_eq!(speed(2, false), (anims::LADDER[1], 36.0));
        assert_eq!(speed(2, true), (anims::LADDER[1], 72.0));
    }

    #[test]
    fn jumps_play_jump_anims_and_need_the_skill() {
        let (Some(nav), Some(robin)) = (level("Croisement03"), character("RobinHood")) else { return };
        let (li, l) = nav
            .links
            .iter()
            .enumerate()
            .find(|(_, l)| l.kind == (LinkKind::Jump { kind: 0 }) && (l.heights.0 - l.heights.1).abs() >= 60)
            .unwrap();
        let (high, low) = if l.heights.0 > l.heights.1 { (l.a, l.b) } else { (l.b, l.a) };
        let hi = (near(&nav, high.area, high.pos), high.area);
        let lo = (near(&nav, low.area, low.pos), low.area);
        let drop = run(&nav, &robin, hi, lo, Caps::ALL).unwrap();
        assert!(subseq(&anim_seq(&drop), &anims::DROP), "drop {li}: {:?}", anim_seq(&drop));
        let up = run(&nav, &robin, lo, hi, Caps::ALL).unwrap();
        assert!(subseq(&anim_seq(&up), &anims::JUMP_UP), "jump up: {:?}", anim_seq(&up));
        let pull: Vec<&Tick> = up.iter().filter(|x| x.anim == anims::JUMP_UP[2]).collect();
        assert!(pull.first().unwrap().pos.1 > pull.last().unwrap().pos.1 + 30.0);
        // Without the jump skill the route avoids the jump (or there is none).
        if let Some(p) = nav.find_path_caps(hi.1, hi.0, lo.1, lo.0, Caps::NPC) {
            assert!(p.iter().all(|q| q.link.is_none_or(|k| !matches!(nav.links[k].kind, LinkKind::Jump { .. }))));
        }
    }

    #[test]
    fn small_jumps_hop_with_an_arc() {
        let (Some(nav), Some(robin)) = (level("leicester"), character("RobinHood")) else { return };
        let l = nav
            .links
            .iter()
            .find(|l| matches!(l.kind, LinkKind::Jump { kind: 1 }) && l.a.area != l.b.area)
            .unwrap();
        let ticks = run(&nav, &robin, (near(&nav, l.a.area, l.a.pos), l.a.area), (near(&nav, l.b.area, l.b.pos), l.b.area), Caps::ALL).unwrap();
        assert!(subseq(&anim_seq(&ticks), &anims::HOP), "{:?}", anim_seq(&ticks));
        // Lifted 22.4 px over the middle third whatever the length (`FUN_004b6170`).
        let top = ticks.iter().filter(|x| x.anim == anims::HOP[1]).map(|x| x.lift).fold(0.0, f32::max);
        assert!((top - HOP_RISE).abs() < 0.01, "{top}");
        assert!(ticks.last().unwrap().lift == 0.0);
    }

    /// Crouch before the mount from the top or a drop, stand up after a pull-up; a sneaking hero does the reverse
    /// around jumps and a soldier neither (`FUN_00469770`, `FUN_0046a000`, `FUN_0049dbc0`).
    #[test]
    fn heroes_crouch_at_the_edge_and_stand_up_after_the_pull_up() {
        use crate::actions::ids::{CROUCH_DOWN as DOWN, STAND_UP as UP};
        let Some(robin) = character("RobinHood") else { return };
        let both = |nav: &NavMesh, l: &Link, crouched: bool| {
            let (a, b) = ((near(nav, l.a.area, l.a.pos), l.a.area), (near(nav, l.b.area, l.b.pos), l.b.area));
            [(a, b), (b, a)].map(|(from, to)| {
                let table = AnimTable::new(&robin);
                let mut m = Mover::new(from.0, Some(from.1), nav.areas[from.1].layer, 0, ids_walk(), 0);
                m.crouched = crouched;
                assert!(m.follow(nav.find_path_caps(from.1, from.0, to.1, to.0, Caps::ALL).unwrap(), false, &robin, &table));
                let mut seq = Vec::new();
                while m.is_moving() {
                    prepare(&mut m, nav, &robin, &table, Caps::ALL.user, false);
                    m.step(&robin, &table);
                    seq.push(m.anim);
                }
                seq.dedup();
                assert_eq!(m.crouched, crouched);
                seq
            })
        };
        let derby = level("derby").unwrap();
        let (bot, top) = lift(&derby, 2);
        let (ground, roof) = (derby.links[bot].a, derby.links[top].a);
        let ladder = Link { a: ground, b: roof, ..derby.links[top].clone() };
        let [up, down] = both(&derby, &ladder, false);
        assert!(subseq(&up, &[36, UP, ids_walk()]) && !up.contains(&DOWN), "{up:?}");
        assert!(subseq(&down, &[DOWN, 37, 38, 39]) && !down.contains(&UP), "{down:?}");
        let soldier = character("Archer00").unwrap();
        let g = run(&derby, &soldier, (near(&derby, ground.area, ground.pos), ground.area), (near(&derby, roof.area, roof.pos), roof.area), Caps::NPC).unwrap();
        assert!(!anim_seq(&g).contains(&UP));

        let nott = level("nottingham").unwrap();
        let l = nott.links[160].clone();
        assert!(l.heights.0 - l.heights.1 >= 60 || l.heights.1 - l.heights.0 >= 60);
        let of = |v: &[Vec<u16>; 2], a: u16| v.iter().find(|s| s.contains(&a)).unwrap().clone();
        let walk = both(&nott, &l, false);
        assert!(subseq(&of(&walk, 28), &[DOWN, 28, 29, 30, UP]) && subseq(&of(&walk, 25), &[25, 26, 27, UP]), "{walk:?}");
        let sneak = both(&nott, &l, true);
        assert!(subseq(&of(&sneak, 25), &[UP, 25, 26, 27]) && !of(&sneak, 28).contains(&UP), "{sneak:?}");

        let lei = level("leicester").unwrap();
        let hop = lei.links.iter().find(|l| matches!(l.kind, LinkKind::Jump { kind: 1 }) && l.a.area != l.b.area).unwrap();
        assert!(subseq(&both(&lei, hop, true)[0], &[UP, 31, 32, 33, DOWN]));
    }

    /// Will vaults the parapet of a wall whose top stop is of type 6: 255 out to the wall walk, 256 back over it, which
    /// ends hanging inside; Robin has no such anims (`0x46a3bf`, `0x46a260`).
    #[test]
    fn will_vaults_over_a_parapet() {
        let (Some(nav), Some(will), Some(robin)) = (level("leicester"), character("WillScarlet"), character("RobinHood")) else { return };
        let t = nav.links.iter().find(|l| l.kind == (LinkKind::Lift { kind: 3 }) && l.stop == 6).unwrap();
        let b = nav.links.iter().find(|l| l.kind == t.kind && l.stop == 5 && l.b.area == t.b.area).unwrap();
        let (ground, walk) = ((near(&nav, b.a.area, b.a.pos), b.a.area), (near(&nav, t.a.area, t.a.pos), t.a.area));
        let door = t.door.unwrap();
        let up = run(&nav, &will, ground, walk, Caps::ALL).unwrap();
        assert!(subseq(&anim_seq(&up), &[20, 255, crate::actions::ids::STAND_UP, ids_walk()]), "{:?}", anim_seq(&up));
        let leap: Vec<&Tick> = up.iter().filter(|x| x.anim == 255).collect();
        assert!((dist(leap[0].pos, door) - WALL_TOP_REACH).abs() <= 3.5);
        assert!(leap.iter().any(|x| x.pos == door));
        // Six strides of 4 from the doorway.
        assert!((dist(leap.last().unwrap().pos, door) - 24.0).abs() < 0.5);
        let down = run(&nav, &will, walk, ground, Caps::ALL).unwrap();
        let seq = anim_seq(&down);
        assert!(subseq(&seq, &[256, 21, 23]) && !seq.contains(&crate::actions::ids::CROUCH_DOWN), "{seq:?}");
        let leap: Vec<&Tick> = down.iter().filter(|x| x.anim == 256).collect();
        assert!(dist(leap[0].pos, door) <= 24.5 && dist(leap.last().unwrap().pos, t.b.pos) < 0.5);
        let after = down.iter().rposition(|x| x.anim == 256).unwrap() + 1;
        assert_eq!(down[after].anim, 21, "no walking frame between the vault and the climb");
        assert!(subseq(&anim_seq(&run(&nav, &robin, ground, walk, Caps::ALL).unwrap()), &[20, 22]));
    }

    /// 0x49e395 [bin]: a hero with melee opponents hops with 97 / 99 / 98, big jumps keep their anims.
    #[test]
    fn hop_in_melee_plays_the_sword_hop() {
        let (Some(nav), Some(robin)) = (level("leicester"), character("RobinHood")) else { return };
        let l = nav
            .links
            .iter()
            .find(|l| matches!(l.kind, LinkKind::Jump { kind: 1 }) && l.a.area != l.b.area)
            .unwrap();
        let (a, b) = ((near(&nav, l.a.area, l.a.pos), l.a.area), (near(&nav, l.b.area, l.b.pos), l.b.area));
        let ticks = run_melee(&nav, &robin, a, b, Caps::ALL, true).unwrap();
        assert!(subseq(&anim_seq(&ticks), &anims::HOP_MELEE), "{:?}", anim_seq(&ticks));
        assert!(!anim_seq(&ticks).contains(&anims::HOP[1]));
        assert!(ticks.iter().any(|x| x.anim == anims::HOP_MELEE[1] && x.lift > 1.0));
        assert!(ticks.last().unwrap().lift == 0.0);
        // Without opponents the plain hop stays.
        assert!(!anim_seq(&run(&nav, &robin, a, b, Caps::ALL).unwrap()).contains(&anims::HOP_MELEE[1]));
    }

    #[test]
    fn building_door_hides_and_shows() {
        let (Some(nav), Some(robin)) = (level("derby"), character("RobinHood")) else { return };
        let l = nav.links.iter().find(|l| l.kind == LinkKind::BuildingDoor).unwrap();
        let out = (near(&nav, l.a.area, l.a.pos), l.a.area);
        let inn = (near(&nav, l.b.area, l.b.pos), l.b.area);
        let go_in = run(&nav, &robin, out, inn, Caps::ALL).unwrap();
        assert!(!go_in[0].inside && go_in.last().unwrap().inside);
        let go_out = run(&nav, &robin, inn, out, Caps::ALL).unwrap();
        assert!(!go_out.last().unwrap().inside);
    }

    /// FUN_0051b2a0 FUN_00467a50
    #[test]
    fn building_passage_is_hidden_and_instant_inside() {
        let (Some(nav), Some(robin)) = (level("nottingham"), character("RobinHood")) else { return };
        for l in nav.links.iter().filter(|l| l.kind == LinkKind::BuildingDoor) {
            assert!(nav.areas[l.b.area].interior && !nav.areas[l.a.area].interior);
        }
        let doors: Vec<&Link> = nav.links.iter().filter(|l| l.kind == LinkKind::BuildingDoor).collect();
        let (l1, l2) = doors
            .iter()
            .flat_map(|&x| doors.iter().map(move |&y| (x, y)))
            .filter(|(x, y)| x.b.area == y.b.area && x.a.area != y.a.area)
            .max_by(|p, q| dist(p.0.b.pos, p.1.b.pos).total_cmp(&dist(q.0.b.pos, q.1.b.pos)))
            .unwrap();
        let gap = dist(l1.b.pos, l2.b.pos);
        assert!(gap > 150.0, "{gap}");
        let from = (near(&nav, l1.a.area, l1.a.pos), l1.a.area);
        let to = (near(&nav, l2.a.area, l2.a.pos), l2.a.area);
        let path = nav.find_path_caps(from.1, from.0, to.1, to.0, Caps::NPC).unwrap();
        assert!(path.iter().any(|p| nav.areas[p.area].interior));
        let ticks = run(&nav, &robin, from, to, Caps::NPC).unwrap();
        assert!(!ticks.last().unwrap().inside);
        assert!(ticks.iter().any(|t| t.inside));
        let jump = ticks.windows(2).map(|w| dist(w[0].pos, w[1].pos)).fold(0.0f32, f32::max);
        assert!(jump > gap * 0.9, "instant move inside: largest step {jump}, inside gap {gap}");
    }
}

#[cfg(test)]
mod scene_tests {
    use super::anims;
    use crate::gamedata::test_game_data;
    use crate::nav::{Link, LinkKind, NavMesh, Vec2};
    use crate::scene::Scene;

    type Rec = (u64, u16, (i32, i32), u16, bool);

    fn walk(s: &mut Scene, h: usize, target: (f32, f32), max: u64) -> Vec<Rec> {
        assert_eq!(s.order_move(&[h], target, false), 1, "no path to {target:?}");
        steps(s, h, max)
    }

    fn steps(s: &mut Scene, h: usize, max: u64) -> Vec<Rec> {
        let mut out = Vec::new();
        for t in 1..=max {
            s.step(t);
            let m = s.sprites[h].motion.as_deref().unwrap();
            out.push((t, m.anim, m.feet(), m.layer, s.sprites[h].hidden));
            if !m.is_moving() {
                break;
            }
        }
        out
    }

    /// Down from a roof and up again in Nottingham: he hangs 50 below the edge from the key frame of 28 on (`0x497458`),
    /// and only the flight counts as in the air, where other masks hide him.
    #[test]
    fn a_jumper_is_in_the_air_only_while_he_flies() {
        use crate::occlusion::{masks_hiding, masks_hiding_airborne};
        let Some(gd) = test_game_data() else { return };
        // The far roof tests: visible in flight over the eaves of Lincoln, whose layer masks would cover him.
        for (mission, link, differ) in [("S01_Not_VL", 160, false), ("H01_Lin_VL", 80, true)] {
            let mut s = Scene::load(&gd, mission).unwrap();
            let h = s.heroes().into_iter().find(|&h| s.sprites[h].label.starts_with("RobinHood")).unwrap();
            let l = s.nav.as_ref().unwrap().links[link].clone();
            let mut seen = std::collections::BTreeMap::<u16, bool>::new();
            let (mut hung, mut fewer) = (0.0f32, 0);
            for (from, to) in [(l.a, l.b), (l.b, l.a)] {
                let layer = s.nav.as_ref().unwrap().areas[from.area].layer;
                let m = s.sprites[h].motion.as_deref_mut().unwrap();
                (m.pos, m.area, m.layer, m.next) = (from.pos, Some(from.area), layer, 0);
                m.path.clear();
                m.climb = Default::default();
                assert_eq!(s.order_move_into(&[h], to.area, to.pos, false), 1);
                for t in 1..=100 {
                    s.step(t);
                    let at = s.airborne(h, t);
                    let m = s.sprites[h].motion.as_deref().unwrap();
                    *seen.entry(m.anim).or_default() |= at.is_some();
                    if m.anim == anims::DROP[0] {
                        hung = hung.max(m.pos.1 - from.pos.1);
                    }
                    if let Some(at) = at {
                        let p = s.sprite_placement_at(h, t).unwrap();
                        let mut now = Vec::new();
                        let frame = (p.x, p.y, 60, 80);
                        masks_hiding_airborne(&s.level, &s.ai.prisms, frame, at, &mut now);
                        fewer += usize::from(now.len() < masks_hiding(&s.level, m.layer, frame, s.feet_of(h)).len());
                    }
                }
            }
            for (anim, air) in seen {
                // The last tick of a take-off already counts.
                let flight = [anims::JUMP_UP[1], anims::DROP[1], anims::HOP[1]].contains(&anim);
                let take_off = [anims::JUMP_UP[0], anims::DROP[0], anims::HOP[0]].contains(&anim);
                assert!(air == flight || take_off, "{mission}: anim {anim} in the air: {air}");
            }
            if differ {
                assert!(fewer > 0, "his layer's masks do not cover him in flight");
            } else {
                assert_eq!(hung, 50.0);
            }
        }
    }

    #[test]
    fn hero_jumps_in_the_forest() {
        let Some(gd) = test_game_data() else { return };
        let missions = ["Emb01_FoA_EC", "Emb02_FoC_MK", "Emb03_FoC_MP", "Emb04_FoA_MP", "Emb05_FoB_MP", "Tac01_FoA_MP", "Tac02_FoB_EC", "Tac03_FoC_MP"];
        for mission in missions {
            let mut s = Scene::load(&gd, mission).unwrap();
            let nav = s.nav.clone().unwrap();
            let jumpers: Vec<usize> = s
                .heroes()
                .into_iter()
                .filter(|&h| s.actions.heroes.get(&h).and_then(|x| x.stats.as_ref()).is_some_and(|st| st.skills.contains(&0x16)))
                .collect();
            for h in jumpers {
                let m = s.sprites[h].motion.as_deref().unwrap();
                let (start, layer, harea) = (m.pos, m.layer, m.area.unwrap());
                let hi = s.heroes().iter().position(|&x| x == h).unwrap();
                let d = |p: (f32, f32)| (p.0 - start.0).hypot(p.1 - start.1);
                // The nearest reachable jump end whose far end can only be reached by jumping and
                // that a click resolves to (so `order_move` must take the jump).
                let Some((l, from_a)) = nav
                    .links
                    .iter()
                    .filter(|l| matches!(l.kind, LinkKind::Jump { .. }))
                    .flat_map(|l| [(l, true), (l, false)])
                    .filter(|(l, a)| l.start_ok[if *a { 0 } else { 1 }])
                    .filter(|(l, a)| {
                        let (n, f) = if *a { (l.a, l.b) } else { (l.b, l.a) };
                        d(n.pos) < 1200.0
                            && nav.find_path_caps(n.area, n.pos, f.area, f.pos, crate::nav::Caps::NPC).is_none()
                            && nav.resolve(f.pos, Some(layer), 32).map(|r| r.0) == Some(f.area)
                            && nav.find_path_caps(harea, start, n.area, n.pos, crate::nav::Caps::NPC).is_some()
                    })
                    .min_by(|x, y| {
                        let key = |(l, a): &(&crate::nav::Link, bool)| {
                            let small = l.kind != (LinkKind::Jump { kind: 0 }) || (l.heights.0 - l.heights.1).abs() < 60;
                            (small, d(if *a { l.a.pos } else { l.b.pos }))
                        };
                        let (kx, ky) = (key(x), key(y));
                        kx.0.cmp(&ky.0).then(kx.1.total_cmp(&ky.1))
                    })
                else {
                    continue;
                };
                let far = if from_a { l.b } else { l.a };
                let target = nav.areas[far.area].nearest_free(far.pos, nav.half, 16).unwrap();
                let ticks = walk(&mut s, h, target, 8000);
                let flight = ticks.iter().find(|x| [26, 29, 32].contains(&x.1));
                eprintln!("{mission} jump {:?} {:?} -> {:?} h {:?}: hero {hi} {} target {target:?} flight {:?}", l.kind, l.a.pos, l.b.pos, l.heights, s.sprites[h].label, flight);
                assert!(flight.is_some());
                return;
            }
        }
        panic!("no usable jump found");
    }

    fn closest_ladder(nav: &NavMesh, start: Vec2, by_top: bool) -> (&Link, &Link) {
        let distance = |&(bottom, top): &(&Link, &Link)| {
            let p = if by_top { top } else { bottom }.a.pos;
            (p.0 - start.0).hypot(p.1 - start.1)
        };
        nav.links.iter()
            .filter(|l| l.kind == (LinkKind::Lift { kind: 2 }) && l.stop == 5)
            .filter_map(|b| {
                let t = nav.links.iter().find(|t| t.kind == b.kind && t.stop == 4 && t.b.area == b.b.area)?;
                Some((b, t))
            })
            .min_by(|x, y| distance(x).total_cmp(&distance(y)))
            .unwrap()
    }

    fn on_ladder(mounting: bool) -> Option<(Scene, usize, (f32, f32))> {
        let gd = test_game_data()?;
        let mut s = Scene::load(&gd, "S04_Der_EC").unwrap();
        s.ai.perception = false;
        let h = s.heroes().into_iter().find(|&h| s.actor_of_sprite(h).is_none()).unwrap();
        let nav = s.nav.clone().unwrap();
        let start = s.sprites[h].motion.as_deref().unwrap().pos;
        let (_, top) = closest_ladder(&nav, start, true);
        let target = nav.areas[top.a.area].nearest_free(top.a.pos, nav.half, 16).unwrap();
        assert_eq!(s.order_move(&[h], target, false), 1);
        for t in 1..6000 {
            s.step(t);
            let m = s.sprites[h].motion.as_deref().unwrap();
            let hit = match &m.climb.transit {
                Some(tr) if mounting => m.area != Some(tr.end().area),
                Some(_) => m.anim == anims::LADDER[1],
                None => false,
            };
            if hit {
                return Some((s, h, start));
            }
            assert!(m.is_moving());
        }
        panic!("never climbed");
    }

    /// Knocked out or killed on the rungs: he drops straight to the foot at 10 px a tick and lies there.
    #[test]
    fn hero_downed_on_a_ladder_drops_to_its_foot() {
        use crate::actions::ids::FALL_KO;
        for (health, ko) in [(1000u16, 0u16), (0, 1000)] {
            let Some((mut s, h, _)) = on_ladder(false) else { return };
            // Some way up.
            for t in 6000..6020 {
                s.step(t);
            }
            let m = s.sprites[h].motion.as_deref().unwrap();
            let nav = s.nav.clone().unwrap();
            let (from, shaft) = (m.pos, m.area.unwrap());
            assert_eq!(nav.areas[shaft].lift, 2);
            let foot = nav.links.iter().find(|l| l.stop == 5 && l.b.area == shaft).unwrap().a;
            let a = s.ai.lift_in(Some(shaft), from);
            let b = s.ai.lift_in(Some(foot.area), foot.pos);
            let way = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt();
            s.on_hero_hit(h, None, crate::actions::Hit { health, ko });
            assert!(s.hero_down(h) && way > 30.0);
            let mut ticks = 0;
            while s.sprites[h].motion.as_deref().unwrap().climb.transit.is_some() {
                ticks += 1;
                s.step(7000 + ticks);
                assert_eq!(s.sprites[h].anim, FALL_KO);
                assert_eq!(s.airborne(h, 7000 + ticks).is_some(), s.sprites[h].motion.as_deref().unwrap().climb.transit.is_some());
                assert!(ticks < 100);
            }
            assert_eq!(ticks, (way / 10.0) as u64 + 1);
            let last = s.sprites[h].group().frames.len() - 1;
            for t in 7001 + ticks..7020 + ticks {
                s.step(t);
                let m = s.sprites[h].motion.as_deref().unwrap();
                assert_eq!((m.pos, m.area, m.layer), (foot.pos, Some(foot.area), nav.areas[foot.area].layer));
                assert_eq!((s.sprites[h].anim, s.sprites[h].placement_at(t).unwrap().bank_frame), (FALL_KO, s.sprites[h].group().frames[last].bank_frame));
            }
        }
    }

    /// Knocked out or killed as he steps up to a ladder: he finishes the mount, then drops off it once.
    #[test]
    fn hero_downed_mounting_a_ladder_drops_off_it() {
        use crate::actions::ids::{FALL_KO, HIT_DEAD};
        let Some((mut s, h, _)) = on_ladder(true) else { return };
        let nav = s.nav.clone().unwrap();
        let link = s.sprites[h].motion.as_deref().unwrap().climb.transit.as_ref().unwrap().link;
        s.on_hero_hit(h, None, crate::actions::Hit { health: 1000, ko: 0 });
        assert!(s.hero_down(h));
        let mut anims = Vec::new();
        for t in 7000..7200 {
            s.step(t);
            anims.push(s.sprites[h].anim);
        }
        anims.dedup();
        assert!(!anims.contains(&HIT_DEAD) && anims.len() > 1 && anims.last() == Some(&FALL_KO), "{anims:?}");
        assert_eq!(anims.iter().filter(|&&a| a == FALL_KO).count(), 1);
        let m = s.sprites[h].motion.as_deref().unwrap();
        assert!(!m.is_moving() && m.pos == nav.links[link].a.pos && m.area == Some(nav.links[link].a.area));
    }

    /// A new order given on the ladder is planned from where the crossing lands, so the hero never
    /// walks back from the landing point through walls / air to the side he left.
    #[test]
    fn reorder_mid_climb_plans_from_landing() {
        let Some((mut s, h, start)) = on_ladder(true) else { return };
        let nav = s.nav.clone().unwrap();
        let end = *s.sprites[h].motion.as_deref().unwrap().climb.transit.as_ref().unwrap().end();
        assert_ne!(s.sprites[h].motion.as_deref().unwrap().area, Some(end.area));
        let (ga, gp) = nav.resolve(start, None, 32).unwrap();
        assert_eq!(s.order_move_into(&[h], ga, gp, false), 1);
        let m = s.sprites[h].motion.as_deref().unwrap();
        assert!(m.climb.transit.is_some());
        let p0 = m.path[0];
        assert_eq!(p0.area, end.area);
        assert!((p0.pos.0 - end.pos.0).hypot(p0.pos.1 - end.pos.1) < 16.0, "{:?} vs {:?}", p0.pos, end.pos);
        let mut landed = false;
        for t in 7000..13000 {
            s.step(t);
            let m = s.sprites[h].motion.as_deref().unwrap();
            if m.climb.transit.is_none() {
                if !landed {
                    landed = true;
                    let d = (m.pos.0 - end.pos.0).hypot(m.pos.1 - end.pos.1);
                    assert!(d < 16.0, "warped {d} px from the landing point");
                }
                let a = &nav.areas[m.area.unwrap()];
                assert_eq!(a.layer, m.layer);
                assert!(a.contains(m.pos), "tick {t}: {:?} outside its area {:?}", m.pos, m.area);
            }
            if !m.is_moving() {
                assert_eq!(m.layer, nav.areas[ga].layer);
                assert!((m.pos.0 - gp.0).hypot(m.pos.1 - gp.1) < 24.0, "did not arrive: {:?} vs {gp:?}", m.pos);
                return;
            }
        }
        panic!("never arrived");
    }

    #[test]
    fn hero_climbs_to_upper_floor_in_derby() {
        let Some(mut s) = Scene::test_load("S04_Der_EC") else { return };
        let h = s.heroes().into_iter().find(|&h| s.actor_of_sprite(h).is_none()).unwrap();
        let nav = s.nav.clone().unwrap();
        let (bot, top) = closest_ladder(&nav, s.sprites[h].motion.as_deref().unwrap().pos, false);
        let target = nav.areas[top.a.area].nearest_free(top.a.pos, nav.half, 16).unwrap();
        let ticks = walk(&mut s, h, target, 6000);
        let first = |a: u16| ticks.iter().find(|x| x.1 == a).map(|x| x.0);
        eprintln!("derby ladder {:?} -> {:?}: mount {:?} climb {:?} off {:?}, end {:?}", bot.a.pos, top.a.pos, first(34), first(35), first(36), ticks.last());
        let used: Vec<u16> = [34u16, 35, 36, anims::STAIRS_WALK].into_iter().filter(|&a| first(a).is_some()).collect();
        assert!(used.contains(&35) || used.contains(&anims::STAIRS_WALK), "no climb / stairs anim: {used:?}");
        assert_eq!(ticks.last().unwrap().3, nav.areas[top.a.area].layer);
    }

    /// FUN_00469770
    #[test]
    fn ladder_get_off_pulls_up_at_the_doorway() {
        let Some(mut s) = Scene::test_load("S04_Der_EC") else { return };
        s.ai.enabled = false;
        let h = s.heroes().into_iter().find(|&h| s.actor_of_sprite(h).is_none()).unwrap();
        let nav = s.nav.clone().unwrap();
        let (_, top) = closest_ladder(&nav, s.sprites[h].motion.as_deref().unwrap().pos, false);
        let door = top.door.unwrap();
        let target = nav.areas[top.a.area].nearest_free(top.a.pos, nav.half, 16).unwrap();
        assert_eq!(s.order_move(&[h], target, false), 1);
        let mut last35 = None;
        let mut first36 = None;
        for t in 1..=6000 {
            s.step(t);
            let m = s.sprites[h].motion.as_deref().unwrap();
            let p = s.sprite_placement_at(h, t).unwrap();
            match m.anim {
                35 => last35 = Some((m.pos, p.y)),
                36 if first36.is_none() => first36 = Some((m.pos, p.y)),
                _ => {}
            }
            if !m.is_moving() {
                break;
            }
        }
        let ((p35, y35), (p36, y36)) = (last35.unwrap(), first36.unwrap());
        assert!((super::dist(p35, door) - super::LADDER_TOP_REACH).abs() <= 3.5, "climb stops {} px below", super::dist(p35, door));
        assert!(super::dist(p36, door) < 0.5, "36 is drawn at the doorway");
        assert!(y36 <= y35, "36 starts higher than the climb ends ({y36} vs {y35})");
    }

    /// Lincoln wall (link 40): while 22 pulls the climber over the ledge, the FACE masks are tested
    /// from the hang point, so the ledge masks (196 / 206) do not hide him for its last frames.
    #[test]
    fn wall_get_off_is_not_hidden_by_the_ledge_masks() {
        let Some(mut s) = Scene::test_load("H01_Lin_VL") else { return };
        s.ai.enabled = false;
        let nav = s.nav.clone().unwrap();
        let h = *s.heroes().iter().find(|&&h| crate::anim::AnimTable::new(s.sprites[h].object()).has(22)).unwrap();
        let (b, t) = nav
            .links
            .iter()
            .filter(|l| l.kind == (LinkKind::Lift { kind: 3 }) && l.stop == 5)
            .find_map(|b| nav.links.iter().find(|t| t.kind == b.kind && t.stop != 5 && t.b.area == b.b.area).map(|t| (b.clone(), t.clone())))
            .unwrap();
        {
            let sp = &mut s.sprites[h];
            let m = sp.motion.as_deref_mut().unwrap();
            m.pos = nav.areas[b.a.area].nearest_free(b.a.pos, nav.half, 16).unwrap();
            m.area = Some(b.a.area);
            m.layer = nav.areas[b.a.area].layer;
        }
        let target = nav.areas[t.a.area].nearest_free(t.a.pos, nav.half, 16).unwrap();
        assert_eq!(s.order_move(&[h], target, false), 1);
        let mut checked = 0;
        for tk in 1..=3000 {
            s.step(tk);
            let m = s.sprites[h].motion.as_deref().unwrap();
            if m.anim == anims::WALL[2] && m.pos == t.door.unwrap() {
                let p = s.sprite_placement_at(h, tk).unwrap();
                let (w, hh) = s.frame_sizes[p.bank_frame as usize];
                let feet = m.climb.occlusion_feet().expect("hang point while 22 plays");
                assert!(feet.1 > m.pos.1 + 50.0);
                let hid = crate::occlusion::masks_hiding(&s.level, m.layer, (p.x, p.y, w as i32, hh as i32), feet);
                assert!(hid.is_empty(), "22 hidden by {hid:?} at tick {tk}");
                checked += 1;
            }
            if !m.is_moving() && checked > 0 {
                break;
            }
        }
        assert!(checked >= 8, "only {checked} ticks of 22 at the ledge");
    }
}
