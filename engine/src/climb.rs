//! Layer transitions: doors, stairs, ladders, climbing walls and PPPP jumps (see `notes/movement.md` §5).
//!
//! Confirmed from Game.exe **[bin]**:
//! * Crossing a FARM door or ` AZ ` stop is order 0x13 of `FUN_00467a50`. It switches on the door type
//!   (`door+0x88`): 0/3/7/8 plain doors (walk to the doorway, action 0x127 = change area, walk out),
//!   1/2 building doors (`FUN_00469300`: doorway `+0x94`, action 0x132, 0x127, then the inside point
//!   `+0x20` going in, type 2 playing action 0x26 there, or the outside point `+0x18` coming out;
//!   the engine walks the legs and skips 0x132 / 0x26), 4/6 the top stop and
//!   5 the bottom stop of a lift. Lifts dispatch on the lift area's type `+0xf0`: 1 stairs
//!   `FUN_0046a900`, 2 ladder `FUN_00469770`, 3 climbing wall `FUN_0046a000`. Which way is decided by
//!   comparing the actor's area with the door's side area (`door+0x10`).
//! * Stairs: the move anim becomes 7 (walk) / 0x126 (run) on the stair side (`FUN_0046a900`).
//! * Ladder (and wall, anim id in brackets): bottom stop from the ground: walk to the doorway, 34 (19)
//!   mount, 0x127, 35 (20) climb up into the shaft. Bottom stop from the shaft: 38 (21) climb down to the
//!   doorway, 39 (23) step off, 0x127, walk out. Top stop from the top: walk to the doorway, 0x32 turn and
//!   0xd crouch (PCs), 37 (24) mount, 0x127, 38 (21) climb down. Top stop from the shaft: 35 (20) climb
//!   up to the doorway, 36 (22) get off, 0x12 stand up, 0x127, walk out. Climb anims play in mode 2
//!   (one frame per tick), moving abs(extra) per frame.
//! * Jumps (`FUN_0049dbc0`, PC only): take-off point projected on the jump line, heights interpolated.
//!   `kind` 0 and |Δh| ≥ 60 (100 from Little John's hands, posture 0x10): up = 25 take-off, 26 flight to 60 below the landing
//!   point at 15 px/tick, 27 pull up; down = 28 hang, 29 drop at 20 px/tick, 30 land. Otherwise a hop:
//!   31, 32 along an arc at 8 px/tick, 33. Flights move a constant 3-D velocity for
//!   `round(L / speed − 1)` ticks (PC case 3 at 0x496914), world point = (x, y + h, h).
//!
//! **[inf]** The hop arc height, hiding a hero inside a building, and skipping the turn/crouch before a
//! top mount are viewer choices.

use crate::anim::{AnimTable, dir_from_vector};
use crate::formats::rhs::RhsObject;
use crate::nav::{LinkKind, NavMesh, Vec2};
use crate::orders::Mover;
use std::collections::VecDeque;

/// Anim ids of the layer transitions.
pub mod anims {
    pub const STAIRS_WALK: u16 = 7;
    /// Ladder: mount at the bottom, climb up, get off at the top, mount at the top, climb down, step
    /// off at the bottom (`FUN_00469770`).
    pub const LADDER: [u16; 6] = [34, 35, 36, 37, 38, 39];
    /// Climbing wall, same order (`FUN_0046a000`).
    pub const WALL: [u16; 6] = [19, 20, 22, 24, 21, 23];
    /// Jump up: take-off, flight, pull up.
    pub const JUMP_UP: [u16; 3] = [25, 26, 27];
    /// Drop down: hang, fall, land.
    pub const DROP: [u16; 3] = [28, 29, 30];
    /// Hop over a gap: take-off, flight, land.
    pub const HOP: [u16; 3] = [31, 32, 33];
}

/// Flight speeds of anims 26 / 29 / 32 (`0x6774e4` 15, `0x6774a0` 20, `0x677690` 8).
const SPEED_UP: f32 = 15.0;
const SPEED_DROP: f32 = 20.0;
const SPEED_HOP: f32 = 8.0;
/// Height difference that makes a kind-0 jump a climb/drop instead of a hop (`FUN_0049dbc0`).
const BIG_STEP: i32 = 60;
/// Distance below the top doorway where the climb up ends and the get-off anim starts: the element 0x14
/// / 0x23 "climb up to the doorway" carries a stop distance `+4` of 60.0 for a climbing wall
/// (`FUN_0046a000`, `0x46a4fa`) and 45.0 for a ladder (`FUN_00469770`, `0x469a49`) **[bin]**.
pub const WALL_TOP_REACH: f32 = 60.0;
pub const LADDER_TOP_REACH: f32 = 45.0;

/// Top-stop reach of lift `kind` (2 ladder, 3 climbing wall).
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

/// A lift shaft the character is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shaft {
    pub kind: u8,
    /// Facing up the shaft (the climber faces the ladder both ways).
    pub up_dir: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// Move to `to` with stride steps; `mode2`: one frame per tick; `dir`: fixed facing.
    Walk { anim: u16, to: Vec2, mode2: bool, dir: Option<u8> },
    /// Play once at `from`; the character is set on `to` when playback reaches the group's key frame
    /// (`RhsGroup::unk`). The wall get-off 22 / jump pull-up 27 (key 4) start 60 px below the ledge
    /// and their frames 3 → 4 line up exactly once the feet move onto the ledge; the top mounts 24 / 37
    /// (key 5) do the reverse **[data + inf: the key-frame move itself is not traced in Game.exe]**.
    Play { anim: u16, dir: u8, from: Vec2, to: Vec2 },
    /// Straight flight over `ticks` (anim held on its last frame), lifted by an arc of `arc` px.
    Fly { anim: u16, dir: u8, from: Vec2, to: Vec2, ticks: u32, arc: f32 },
    /// Action 0x127: change area / layer; `inside` hides or shows the character.
    Switch { area: usize, layer: u16, inside: Option<bool> },
}

/// A transition in progress.
#[derive(Debug, Clone, PartialEq)]
pub struct Transit {
    pub link: usize,
    pub kind: LinkKind,
    /// Index of the path point after the link.
    end_idx: usize,
    /// That point itself: a new order during the crossing replaces the path, so the index alone can go stale.
    end: crate::nav::PathPoint,
    phases: VecDeque<Phase>,
    started: bool,
    elapsed: u32,
    /// Hang point of a key-frame `Play` that just ended, kept for the tick its last frame is still
    /// shown (see [`ClimbState::occlusion_feet`]); not saved (a one-tick visual detail).
    hang: Option<Vec2>,
}

impl Transit {
    /// Path index of the point on the far side of the link.
    pub fn end_idx(&self) -> usize {
        self.end_idx
    }
    /// The path point on the far side of the link, where the crossing lands.
    pub fn end(&self) -> &crate::nav::PathPoint {
        &self.end
    }
    /// Short description for overlays and tests.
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

/// Per-mover transition state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClimbState {
    pub transit: Option<Transit>,
    /// Path index of a link point just reached (set by `Mover::advance`).
    pub at_link: Option<usize>,
    pub shaft: Option<Shaft>,
    /// Screen pixels the sprite is drawn above its feet (jump arc).
    pub lift: f32,
    /// Hidden inside a building.
    pub inside: bool,
    /// Visibility change to apply to the sprite this tick.
    pub vis_change: Option<bool>,
    /// Little John's leg-up ([`crate::actions::legup`]): his stance, or a hero on his hands.
    pub legup: Option<crate::actions::legup::LegUp>,
    /// The next PPPP jump is taken from Little John's hands (posture 0x10): 131 / 132 instead of
    /// 25 / 31, jump-up threshold 100, take-off 40 higher (`FUN_0049dbc0`, 0x496c4a) [bin].
    pub from_hands: bool,
    /// Lock being picked: a hero with skill 0x1c stands at the locked door `at_link` ([`Pick`]).
    pub pick: Option<Pick>,
    /// Link whose lock was just picked; the scene clears its lock flags the same tick.
    pub unlocked: Option<usize>,
}

/// Picking a lock, order element 10 (inserted by the path builders `0x582640` / `0x583630` after a
/// turn toward the far side of the door) **[bin]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub link: usize,
    /// Ticks of the pick anim played; 0 while still turning to the door.
    pub elapsed: u32,
}

impl ClimbState {
    /// Map point to test the FACE masks with (`FUN_005243a0`) while a key-frame step plays: during a
    /// `Play` whose feet jump between the hang point below a ledge and the doorway (wall get-off 22,
    /// top mounts 24 / 37, jump pull-up 27), the lower end (the hang point) [inf]. Game.exe applies
    /// the area / layer change (0x127) only after these anims (`FUN_0046a000`, `FUN_0049dbc0`
    /// element order) [bin]; from the doorway point both lincoln layers' ledge masks (196 / 206,
    /// 198) cover 60–83 % of frames 4..8 of 22, from the hang point none [data]. Testing at the
    /// hang point keeps the climber visible for those ~10 ticks.
    pub fn occlusion_feet(&self) -> Option<Vec2> {
        let t = self.transit.as_ref()?;
        match t.phases.front() {
            Some(&Phase::Play { from, to, .. }) if t.started && from != to => Some(if from.1 >= to.1 { from } else { to }),
            _ => t.hang,
        }
    }

    pub fn serialize_state(&self, w: &mut crate::save::codec::BinWriter) {
        w.opt(self.transit.as_ref(), |w, t| {
            w.usize(t.link);
            match t.kind {
                LinkKind::Door => w.u8(0),
                LinkKind::BuildingDoor => w.u8(1),
                LinkKind::Lift { kind } => {
                    w.u8(2);
                    w.u8(kind);
                }
                LinkKind::Jump { kind } => {
                    w.u8(3);
                    w.u8(kind);
                }
            }
            w.usize(t.end_idx);
            w.f32_pair(t.end.pos);
            w.usize(t.end.area);
            w.u16(t.end.layer);
            w.opt(t.end.link.as_ref(), |w, &l| w.usize(l));
            w.deque(&t.phases, |w, ph| match *ph {
                Phase::Walk { anim, to, mode2, dir } => {
                    w.u8(0);
                    w.u16(anim);
                    w.f32_pair(to);
                    w.bool(mode2);
                    w.opt(dir.as_ref(), |w, &d| w.u8(d));
                }
                Phase::Play { anim, dir, from, to } => {
                    w.u8(1);
                    w.u16(anim);
                    w.u8(dir);
                    w.f32_pair(from);
                    w.f32_pair(to);
                }
                Phase::Fly { anim, dir, from, to, ticks, arc } => {
                    w.u8(2);
                    w.u16(anim);
                    w.u8(dir);
                    w.f32_pair(from);
                    w.f32_pair(to);
                    w.u32(ticks);
                    w.f32(arc);
                }
                Phase::Switch { area, layer, inside } => {
                    w.u8(3);
                    w.usize(area);
                    w.u16(layer);
                    w.opt(inside.as_ref(), |w, &b| w.bool(b));
                }
            });
            w.bool(t.started);
            w.u32(t.elapsed);
        });
        w.opt(self.at_link.as_ref(), |w, &k| w.usize(k));
        w.opt(self.shaft.as_ref(), |w, s| {
            w.u8(s.kind);
            w.u8(s.up_dir);
        });
        w.f32(self.lift);
        w.bool(self.inside);
        w.opt(self.vis_change.as_ref(), |w, &v| w.bool(v));
        // Leg-up (save version 12).
        w.opt(self.legup.as_ref(), |w, l| l.serialize(w));
        w.bool(self.from_hands);
        // Lock being picked (save version 27).
        w.opt(self.pick.as_ref(), |w, p| {
            w.usize(p.link);
            w.u32(p.elapsed);
        });
    }

    pub fn restore_state(r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<Self> {
        let transit = r.opt(|r| {
            let link = r.usize()?;
            let kind = match r.u8()? {
                0 => LinkKind::Door,
                1 => LinkKind::BuildingDoor,
                2 => LinkKind::Lift { kind: r.u8()? },
                3 => LinkKind::Jump { kind: r.u8()? },
                t => anyhow::bail!("unknown LinkKind tag {t}"),
            };
            let end_idx = r.usize()?;
            let end = crate::nav::PathPoint {
                pos: r.f32_pair()?,
                area: r.usize()?,
                layer: r.u16()?,
                link: r.opt(|r| r.usize())?,
            };
            let phases = r.deque(|r| {
                Ok(match r.u8()? {
                    0 => Phase::Walk {
                        anim: r.u16()?,
                        to: r.f32_pair()?,
                        mode2: r.bool()?,
                        dir: r.opt(|r| r.u8())?,
                    },
                    1 => Phase::Play {
                        anim: r.u16()?,
                        dir: r.u8()?,
                        from: r.f32_pair()?,
                        to: r.f32_pair()?,
                    },
                    2 => Phase::Fly {
                        anim: r.u16()?,
                        dir: r.u8()?,
                        from: r.f32_pair()?,
                        to: r.f32_pair()?,
                        ticks: r.u32()?,
                        arc: r.f32()?,
                    },
                    3 => Phase::Switch {
                        area: r.usize()?,
                        layer: r.u16()?,
                        inside: r.opt(|r| r.bool())?,
                    },
                    t => anyhow::bail!("unknown Phase tag {t}"),
                })
            })?;
            let started = r.bool()?;
            let elapsed = r.u32()?;
            Ok(Transit { link, kind, end_idx, end, phases, started, elapsed, hang: None })
        })?;
        Ok(ClimbState {
            transit,
            at_link: r.opt(|r| r.usize())?,
            shaft: r.opt(|r| Ok(Shaft { kind: r.u8()?, up_dir: r.u8()? }))?,
            lift: r.f32()?,
            inside: r.bool()?,
            vis_change: r.opt(|r| r.bool())?,
            legup: r.opt(crate::actions::legup::LegUp::restore)?,
            from_hands: r.bool()?,
            pick: r.opt(|r| Ok(Pick { link: r.usize()?, elapsed: r.u32()? }))?,
            unlocked: None,
        })
    }
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn dir_to(a: Vec2, b: Vec2) -> u8 {
    dir_from_vector(b.0 - a.0, b.1 - a.1)
}

/// The shaft of lift area `area`: type and the facing up the ladder.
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

/// Bottom stop of a shaft: type 5, or (other types) the shaft side lies above the doorway.
fn is_bottom(stop: u8, door: Vec2, inner: Vec2) -> bool {
    match stop {
        5 => true,
        4 | 6 => false,
        _ => inner.1 < door.1,
    }
}

/// Called once per tick before [`Mover::step`]: starts the transition of a link point the mover just
/// reached, and keeps track of the shaft it is in.
///
/// Returns false when the mover (door `user`) stands at a door locked for him since his path was planned:
/// order 0x13 (`FUN_00467a50`, calls at `0x4684ca` going in, `0x468475` coming out, `0x46852c` open
/// doorways) asks the door again (`0x51abe0`) and fails there, for heroes, soldiers and civilians alike
/// **[bin]**; the caller stops him. A lock picker at a locked door with `+0x8f` starts [`Pick`] instead.
pub fn prepare(m: &mut Mover, nav: &NavMesh, table: &AnimTable, user: crate::nav::DoorUser) -> bool {
    if m.climb.transit.is_some() {
        return true;
    }
    if let Some(p) = m.climb.pick {
        // The door may have been unlocked (or its pick forbidden) by a script meanwhile.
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
    let switch = |inside| Phase::Switch { area: to_area, layer: to_layer, inside };
    match link.kind {
        LinkKind::Door => {
            ph.push(Phase::Walk { anim: mv, to: door, mode2: false, dir: None });
            ph.push(switch(None));
            ph.push(Phase::Walk { anim: mv, to: p1, mode2: false, dir: None });
        }
        LinkKind::BuildingDoor => {
            // Going in (`a` → `b`, the building's interior node, `FUN_00469300(.., 1)` sets
            // `+0x1a4`) hides the character until it leaves by a door (`b` → `a`) **[bin: area
            // bit 13 hides it from observers, `FUN_00489680`; hiding the sprite inf]**.
            ph.push(Phase::Walk { anim: mv, to: door, mode2: false, dir: None });
            ph.push(switch(Some(from_a)));
            ph.push(Phase::Walk { anim: mv, to: p1, mode2: false, dir: None });
        }
        LinkKind::Lift { kind: 1 } => {
            let stairs = pick(anims::STAIRS_WALK);
            let (first, second) = if from_a { (mv, if m.running { mv } else { stairs }) } else { (if m.running { mv } else { stairs }, mv) };
            ph.push(Phase::Walk { anim: first, to: door, mode2: false, dir: None });
            ph.push(switch(None));
            ph.push(Phase::Walk { anim: second, to: p1, mode2: false, dir: None });
        }
        LinkKind::Lift { kind } => {
            let ids = if kind == 3 { anims::WALL } else { anims::LADDER };
            let [mount_bottom, up, off_top, mount_top, down, off_bottom] = ids;
            let inner = link.b.pos;
            let bottom = is_bottom(link.stop, door, inner);
            let up_dir = if bottom { dir_to(door, inner) } else { dir_to(inner, door) };
            let climb = |anim: u16, to: Vec2| {
                if has(anim) {
                    Phase::Walk { anim, to, mode2: true, dir: Some(up_dir) }
                } else {
                    Phase::Walk { anim: mv, to, mode2: false, dir: None }
                }
            };
            let play = |anim: u16, at: Vec2| Phase::Play { anim, dir: up_dir, from: at, to: at };
            // Where the climb up ends below a top stop (and a top mount lets go), see `top_reach`.
            let below_top = toward(door, inner, top_reach(kind));
            match (from_a, bottom) {
                (true, true) => {
                    ph.push(Phase::Walk { anim: mv, to: door, mode2: false, dir: None });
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
                    ph.push(Phase::Walk { anim: mv, to: p1, mode2: false, dir: None });
                }
                (true, false) => {
                    ph.push(Phase::Walk { anim: mv, to: door, mode2: false, dir: None });
                    if has(mount_top) {
                        // 24 / 37: kneel at the edge, then (key frame) hang `top_reach` below it.
                        ph.push(Phase::Play { anim: mount_top, dir: up_dir, from: door, to: below_top });
                        ph.push(switch(None));
                        if dist(door, p1) > dist(door, below_top) + 0.5 {
                            ph.push(climb(down, p1));
                        }
                    } else {
                        ph.push(switch(None));
                        ph.push(climb(down, p1));
                    }
                }
                (false, false) if kind == 3 && has(off_top) => {
                    // Wall: climb to 60 px below the ledge (usually done already by `top_reached`),
                    // then 22 pulls up and steps onto the doorway at its key frame (`FUN_0046a000`).
                    let here = m.pos;
                    let start = if dist(here, door) > dist(below_top, door) + 0.5 { below_top } else { here };
                    if start != here {
                        ph.push(climb(up, start));
                    }
                    ph.push(Phase::Play { anim: off_top, dir: up_dir, from: start, to: door });
                    ph.push(switch(None));
                    ph.push(Phase::Walk { anim: mv, to: p1, mode2: false, dir: None });
                }
                (false, false) => {
                    // Ladder (`FUN_00469770(.., 1, 0)`): element 0x23 climbs toward the doorway `+0x94`
                    // with stop distance `+4` = 45.0, then element 0x24 (36) is aimed at the doorway
                    // [bin]. 36's frames are 22's ledge half (frames 4..8, drawn at the doorway) [data],
                    // so it is drawn at the doorway from its first frame: the climber stops
                    // `LADDER_TOP_REACH` below (usually done already by `top_reached`) and pulls up onto
                    // the ledge in one step, like 22 at its key frame. The layer switch is applied with
                    // it so that the ledge masks do not cover the get-off [inf].
                    let here = m.pos;
                    let start = if dist(here, door) > dist(below_top, door) + 0.5 { below_top } else { here };
                    if start != here {
                        ph.push(climb(up, start));
                    }
                    ph.push(switch(None));
                    if has(off_top) {
                        ph.push(play(off_top, door));
                    } else {
                        ph.push(climb(up, door));
                    }
                    ph.push(Phase::Walk { anim: mv, to: p1, mode2: false, dir: None });
                }
            }
        }
        LinkKind::Jump { kind } => {
            let (hf, ht) = if from_a { (link.heights.0, link.heights.1) } else { (link.heights.1, link.heights.0) };
            let dh = ht as i32 - hf as i32;
            let dir = dir_to(p0, p1);
            // From Little John's hands (posture 0x10, `crate::actions::legup`): the jump-up threshold
            // is 100, the take-off anim 131 (up) / 132 (hop), and at 131's key frame the rider rises
            // `HANDS_HEIGHT` (0x496c4a) [bin]. Drops are never taken from the hands.
            let hands = std::mem::take(&mut m.climb.from_hands);
            let big = if hands { crate::actions::legup::BIG_STEP_FROM_HANDS } else { BIG_STEP };
            let (mut set, speed, target_drop, arc) = if kind == 0 && dh >= big {
                (anims::JUMP_UP, SPEED_UP, 60.0, 0.0)
            } else if kind == 0 && dh <= -BIG_STEP && !hands {
                (anims::DROP, SPEED_DROP, 0.0, 0.0)
            } else {
                (anims::HOP, SPEED_HOP, 0.0, 1.0)
            };
            let raise = if hands { crate::actions::legup::HANDS_HEIGHT } else { 0.0 };
            if hands {
                use crate::actions::legup::anims as lu;
                set[0] = if set == anims::JUMP_UP { lu::RIDER_LAUNCH } else { lu::RIDER_HOP };
            }
            let hf = hf as f32 + raise;
            // The take-off point on the hands, `raise` up the screen.
            let top = (p0.0, p0.1 - raise);
            // World points (x, y + h, h); the flight ends `target_drop` below the landing height.
            let land = (p1.0, p1.1 + target_drop);
            let wz = ht as f32 - target_drop;
            let l3 = ((p1.0 - p0.0).powi(2) + (p1.1 + ht as f32 - p0.1 - hf).powi(2) + (wz - hf).powi(2)).sqrt();
            let ticks = ((l3 / speed - 1.0).round() as i32).max(1) as u32;
            let arc = arc * (l3 * 0.25).clamp(6.0, 24.0);
            if has(set[0]) {
                ph.push(Phase::Play { anim: set[0], dir, from: p0, to: top });
            }
            ph.push(Phase::Fly { anim: pick(set[1]), dir, from: top, to: land, ticks, arc });
            ph.push(switch(None));
            if has(set[2]) {
                ph.push(Phase::Play { anim: set[2], dir, from: land, to: p1 });
            }
        }
    }
    m.climb.transit = Some(Transit { link: li, kind: link.kind, end_idx: k + 1, end: m.path[k + 1], phases: ph.into(), started: false, elapsed: 0, hang: None });
    true
}

/// Inside a building a move is instant: `FUN_00467a50` case 0x14 skips path planning when the actor's
/// area has bit 13 (`(area+0x30 >> 13) & 1`), copies the order target into the sprite position and
/// completes the order **[bin]**. So the leg between two inside points (the door walked in by and
/// the door left by) takes no time: put the mover on the next door's inside point, whose crossing
/// then starts this tick. A goal inside the building is reached at once too (the order completes
/// when `Mover::step` consumes the point it stands on).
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

/// Climbing up a wall or ladder shaft toward a top stop: once the climber is `top_reach` below the
/// doorway (60 wall, 45 ladder), start the crossing there (as if the link point was reached), so that
/// the get-off anim 22 / 36 begins at the height Game.exe stops the climb (`FUN_0046a000` /
/// `FUN_00469770`, element stop distance `+4`).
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
    // Leaving the shaft through a top stop (the point is the shaft's inner end of the link).
    if Some(pt.area) != m.area || link.b.area != pt.area || is_bottom(link.stop, door, link.b.pos) {
        return;
    }
    let d = dist(m.pos, door);
    if d <= reach + 0.5 && dist(pt.pos, door) < d {
        m.climb.at_link = Some(m.next);
        m.next += 1;
    }
}

/// Lock-picking anim, element 10 expanded by `FUN_00494920`: 239, or 271 at a type-2 door (no shipped
/// type-2 door can be picked) **[bin]**. Only Friar Tuck, Stuteley and MerryManB have them, the
/// profiles with skill 0x1c **[data]**.
const PICK_LOCK: u16 = 239;

/// One tick of picking a lock: turn to the far side of the door, play [`PICK_LOCK`] once, then report the
/// door in [`ClimbState::unlocked`] (`FUN_00496510` case 0x2f clears `+0x8c..+0x8f` when the anim ends).
/// No noise is posted **[bin]**. Returns false when no lock is being picked.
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
            // Done: stand on the far end and carry on along the path.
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
                // Re-ordered mid-crossing: the new path was planned from `end` (`Mover::plan_from`), so
                // carry on from its first point past here, or from a link point right here (crossed next).
                m.path.iter().position(|p| dist(p.pos, end.pos) > 0.5 || p.link.is_some()).unwrap_or(m.path.len())
            };
            m.climb.lift = 0.0;
            let mv = m.move_anim(table);
            m.set_anim(mv, obj, table);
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
                Phase::Switch { area, layer, inside } => {
                    m.area = Some(area);
                    m.layer = layer;
                    if let Some(i) = inside
                        && i != m.climb.inside
                    {
                        m.climb.inside = i;
                        m.climb.vis_change = Some(!i);
                    }
                    t.phases.pop_front();
                    t.started = false;
                    continue;
                }
            }
        }
        let done = match phase {
            Phase::Walk { to, mode2, dir, .. } => walk_tick(m, obj, table, to, mode2, dir),
            Phase::Play { from, to, .. } => {
                let total = m.group_ticks(obj).max(1);
                t.elapsed += 1;
                m.play_tick(obj, true);
                let key = obj.groups.get(m.group).map_or(0, |g| g.unk as usize);
                let done = t.elapsed as u64 >= total;
                let moved = done || m.frame >= key;
                m.pos = if moved { to } else { from };
                // Moved onto the ledge (or off it): the layer change that follows takes effect now, so the
                // wall in front of the shaft does not hide the rest of the anim **[inf]**.
                if moved
                    && from != to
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
                m.climb.lift = 4.0 * arc * f * (1.0 - f);
                m.play_tick(obj, true);
                t.elapsed >= ticks
            }
            Phase::Switch { .. } => unreachable!(),
        };
        if done {
            t.phases.pop_front();
            t.started = false;
            if let Phase::Play { from, to, .. } = phase
                && from != to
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
fn walk_tick(m: &mut Mover, obj: &RhsObject, table: &AnimTable, to: Vec2, mode2: bool, dir: Option<u8>) -> bool {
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
    let Some(step) = m.frame_step(obj, mode2) else { return false };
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

/// Anim to walk with inside a shaft: stairs walk, or climb up / down along a ladder or wall
/// (mode 2, facing up the shaft).
pub fn shaft_anim(shaft: Shaft, going_up: bool, running: bool, table: &AnimTable) -> Option<(u16, bool, Option<u8>)> {
    let pick = |a: u16| table.has(a).then_some(a);
    match shaft.kind {
        1 if !running => pick(anims::STAIRS_WALK).map(|a| (a, false, None)),
        1 => None,
        k => {
            let ids = if k == 3 { anims::WALL } else { anims::LADDER };
            pick(if going_up { ids[1] } else { ids[4] }).map(|a| (a, true, Some(shaft.up_dir)))
        }
    }
}

/// True for an anim id that belongs to a layer transition (overlay / tests).
pub fn is_transition_anim(a: u16) -> bool {
    a == anims::STAIRS_WALK || (19..=39).contains(&a)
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

    /// Walk `obj` from `from` to `to` (areas resolved on the given layers) and record every tick.
    fn run(nav: &NavMesh, obj: &RhsObject, from: (Vec2, usize), to: (Vec2, usize), caps: Caps) -> Option<Vec<Tick>> {
        let table = AnimTable::new(obj);
        let path = nav.find_path_caps(from.1, from.0, to.1, to.0, caps)?;
        let mut m = Mover::new(from.0, Some(from.1), nav.areas[from.1].layer, 0, ids_walk(), table.group(obj, ids_walk(), 0)?);
        assert!(m.follow(path, false, obj, &table));
        let mut out = Vec::new();
        for _ in 0..4000 {
            prepare(&mut m, nav, &table, caps.user);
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

    /// Distinct anims in play order.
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

    /// Off a link end, a little away from the doorway, inside its area.
    fn near(nav: &NavMesh, area: usize, p: Vec2) -> Vec2 {
        nav.areas[area].nearest_free(p, nav.half, 16).unwrap()
    }

    /// The bottom (type 5) and top (type 4) stops of the first lift of `kind`.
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
        assert_eq!(up.last().unwrap().layer, nav.areas[t.a.area].layer);
        // Climbing moves the feet up the screen while anim 35 plays.
        let climb: Vec<&Tick> = up.iter().filter(|x| x.anim == anims::LADDER[1]).collect();
        assert!(climb.len() > 5 && climb.last().unwrap().pos.1 < climb[0].pos.1 - 10.0);
        let down = run(&nav, &robin, upper, ground, Caps::ALL).unwrap();
        let seq = anim_seq(&down);
        assert!(subseq(&seq, &anims::LADDER[3..]), "ladder down: {seq:?}");
        assert_eq!(down.last().unwrap().layer, nav.areas[b.a.area].layer);
        // A guard uses the ladder too.
        let soldier = character("Archer00");
        if let Some(s) = soldier
            && AnimTable::new(&s).has(anims::LADDER[1])
        {
            let g = run(&nav, &s, ground, upper, Caps::NPC).unwrap();
            assert!(anim_seq(&g).contains(&anims::LADDER[1]));
        }
    }

    /// Lincoln's climbing walls (lift type 3, top stops type 6): the climb up ends `WALL_TOP_REACH`
    /// below the doorway, 22 starts there and steps onto the doorway at its key frame (4); going down,
    /// 24 kneels at the doorway and lets go to the same hang point, and 21 climbs on down from there.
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
        // One jump of the feet, no slide.
        let moves = off.windows(2).filter(|w| dist(w[0].pos, w[1].pos) > 0.1).count();
        assert_eq!(moves, 1);
        assert_eq!(up.last().unwrap().layer, nav.areas[t.a.area].layer);

        let down = run(&nav, &robin, upper, ground, Caps::ALL).unwrap();
        assert!(subseq(&anim_seq(&down), &anims::WALL[3..]), "wall down: {:?}", anim_seq(&down));
        let mount: Vec<&Tick> = down.iter().filter(|x| x.anim == anims::WALL[3]).collect();
        assert!(dist(mount[0].pos, door) < 0.5);
        let hang = mount.last().unwrap().pos;
        assert!((dist(hang, door) - WALL_TOP_REACH).abs() < 0.5);
        // Climbing down never goes back up toward the ledge (no snap to the shaft's inner point).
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

    #[test]
    fn jumps_play_jump_anims_and_need_the_skill() {
        let (Some(nav), Some(robin)) = (level("Croisement03"), character("RobinHood")) else { return };
        // A kind-0 jump with a big height difference: up = 25–27, down = 28–30.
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
        // Flight 26 ends 60 px below the landing point, then 27 pulls up onto it.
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
        assert!(ticks.iter().any(|x| x.anim == anims::HOP[1] && x.lift > 1.0));
        assert!(ticks.last().unwrap().lift == 0.0);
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

    /// Every building door leads into the building's interior node (`FUN_0051b2a0`, side B = the
    /// building): a building with several doors is a passage crossed hidden, and the leg between the
    /// two inside points is instant (`FUN_00467a50` case 0x14, area bit 13).
    #[test]
    fn building_passage_is_hidden_and_instant_inside() {
        let (Some(nav), Some(robin)) = (level("nottingham"), character("RobinHood")) else { return };
        for l in nav.links.iter().filter(|l| l.kind == LinkKind::BuildingDoor) {
            assert!(nav.areas[l.b.area].interior && !nav.areas[l.a.area].interior);
        }
        // Two doors of one building whose inside points lie far apart (H07's keep).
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
        assert!(path.iter().any(|p| nav.areas[p.area].interior), "route through the building");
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
    use crate::nav::LinkKind;
    use crate::scene::Scene;

    /// (tick, anim, feet, layer, hidden).
    type Rec = (u64, u16, (i32, i32), u16, bool);

    /// Order hero `h` to `target`, step the scene and return (tick, anim, feet, layer, hidden) per tick.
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

    /// A hero with the jump skill crosses the nearest PPPP jump with its take-off / flight / landing anims.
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
                        // Prefer a climb / drop (|Δh| ≥ 60) over a hop, then the nearest.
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
                assert!(flight.is_some(), "no jump anim");
                return;
            }
        }
        panic!("no usable jump found");
    }

    /// Derby S04, hero 0 ordered up the ladder nearest to him: steps until he is on the ladder
    /// (climbing anim 35 in transit), or with `mounting` until the crossing has started but he is
    /// still in the area he leaves. Returns the scene, the hero and the ground start point.
    fn on_ladder(mounting: bool) -> Option<(Scene, usize, (f32, f32))> {
        let gd = test_game_data()?;
        let mut s = Scene::load(&gd, "S04_Der_EC").unwrap();
        // Pure ladder/path-replanning geometry test: isolate from Derby guard combat/spotting.
        s.ai.perception = false;
        // A SCOT start hero (TOTO PCs have a BOYZ actor and wait for their script).
        let h = s.heroes().into_iter().find(|&h| s.actor_of_sprite(h).is_none()).unwrap();
        let nav = s.nav.clone().unwrap();
        let start = s.sprites[h].motion.as_deref().unwrap().pos;
        let top = nav
            .links
            .iter()
            .filter(|l| l.kind == (LinkKind::Lift { kind: 2 }) && l.stop == 5)
            .filter_map(|b| nav.links.iter().find(|t| t.kind == b.kind && t.stop == 4 && t.b.area == b.b.area))
            .min_by(|x, y| {
                let d = |l: &crate::nav::Link| (l.a.pos.0 - start.0).hypot(l.a.pos.1 - start.1);
                d(x).total_cmp(&d(y))
            })
            .unwrap();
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
            assert!(m.is_moving(), "never climbed");
        }
        panic!("never climbed");
    }

    /// Knocked out or killed on a ladder: the crossing is dropped on the spot, the hero stays put and
    /// keeps the KO / death anim instead of climbing on to the far side.
    #[test]
    fn hero_downed_mid_climb_stops_and_keeps_anim() {
        for (health, ko) in [(1000u16, 0u16), (0, 1000)] {
            let Some((mut s, h, _)) = on_ladder(false) else { return };
            let now = 7000;
            s.on_hero_hit(h, None, crate::actions::Hit { health, ko });
            assert!(s.hero_down(h));
            let anim = s.sprites[h].anim;
            assert!([crate::actions::ids::HIT_DEAD, crate::actions::ids::FALL_KO].contains(&anim), "anim {anim}");
            s.step(now);
            let m = s.sprites[h].motion.as_deref().unwrap();
            assert!(m.climb.transit.is_none() && !m.is_moving(), "still crossing");
            assert_eq!(m.climb.lift, 0.0);
            let feet = s.sprites[h].pos;
            for t in now + 1..now + 20 {
                s.step(t);
                let m = s.sprites[h].motion.as_deref().unwrap();
                assert!(m.climb.transit.is_none() && !m.is_moving());
                assert_eq!(s.sprites[h].pos, feet, "downed hero moved");
                assert_eq!(s.sprites[h].anim, anim, "KO / death anim overwritten");
                assert_eq!(m.anim, anim);
            }
        }
    }

    /// A new order given on the ladder is planned from where the crossing lands, so the hero never
    /// walks back from the landing point through walls / air to the side he left.
    #[test]
    fn reorder_mid_climb_plans_from_landing() {
        let Some((mut s, h, start)) = on_ladder(true) else { return };
        let nav = s.nav.clone().unwrap();
        let end = *s.sprites[h].motion.as_deref().unwrap().climb.transit.as_ref().unwrap().end();
        assert_ne!(s.sprites[h].motion.as_deref().unwrap().area, Some(end.area), "still on the near side");
        // Back down to where he started.
        let (ga, gp) = nav.resolve(start, None, 32).unwrap();
        assert_eq!(s.order_move_into(&[h], ga, gp, false), 1);
        let m = s.sprites[h].motion.as_deref().unwrap();
        assert!(m.climb.transit.is_some(), "the crossing is finished first");
        let p0 = m.path[0];
        assert_eq!(p0.area, end.area, "new path starts on the landing side");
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

    /// A hero ordered from the ground onto an upper floor of Derby climbs the shortest ladder or stairs.
    #[test]
    fn hero_climbs_to_upper_floor_in_derby() {
        let Some(gd) = test_game_data() else { return };
        let mut s = Scene::load(&gd, "S04_Der_EC").unwrap();
        // A SCOT start hero (TOTO PCs have a BOYZ actor and wait for their script).
        let h = s.heroes().into_iter().find(|&h| s.actor_of_sprite(h).is_none()).unwrap();
        let nav = s.nav.clone().unwrap();
        let start = s.sprites[h].motion.as_deref().unwrap().pos;
        // The ladder (lift type 2) whose bottom stop is closest to the hero; target its top stop.
        let (bot, top) = nav
            .links
            .iter()
            .filter(|l| l.kind == (LinkKind::Lift { kind: 2 }) && l.stop == 5)
            .filter_map(|b| nav.links.iter().find(|t| t.kind == b.kind && t.stop == 4 && t.b.area == b.b.area).map(|t| (b, t)))
            .min_by(|x, y| {
                let d = |l: &crate::nav::Link| (l.a.pos.0 - start.0).hypot(l.a.pos.1 - start.1);
                d(x.0).total_cmp(&d(y.0))
            })
            .unwrap();
        let target = nav.areas[top.a.area].nearest_free(top.a.pos, nav.half, 16).unwrap();
        let ticks = walk(&mut s, h, target, 6000);
        let first = |a: u16| ticks.iter().find(|x| x.1 == a).map(|x| x.0);
        eprintln!("derby ladder {:?} -> {:?}: mount {:?} climb {:?} off {:?}, end {:?}", bot.a.pos, top.a.pos, first(34), first(35), first(36), ticks.last());
        let used: Vec<u16> = [34u16, 35, 36, anims::STAIRS_WALK].into_iter().filter(|&a| first(a).is_some()).collect();
        assert!(used.contains(&35) || used.contains(&anims::STAIRS_WALK), "no climb / stairs anim: {used:?}");
        assert_eq!(ticks.last().unwrap().3, nav.areas[top.a.area].layer);
    }

    /// Ladder get-off (`FUN_00469770(.., 1, 0)`): the climb 35 stops `LADDER_TOP_REACH` below the
    /// doorway and 36 is drawn at the doorway from its first frame, so the body pulls up onto the
    /// ledge (the frame top rises) instead of dropping back down.
    #[test]
    fn ladder_get_off_pulls_up_at_the_doorway() {
        let Some(gd) = test_game_data() else { return };
        let mut s = Scene::load(&gd, "S04_Der_EC").unwrap();
        s.ai.enabled = false;
        // A SCOT start hero (TOTO PCs have a BOYZ actor and wait for their script).
        let h = s.heroes().into_iter().find(|&h| s.actor_of_sprite(h).is_none()).unwrap();
        let nav = s.nav.clone().unwrap();
        let start = s.sprites[h].motion.as_deref().unwrap().pos;
        let top = nav
            .links
            .iter()
            .filter(|l| l.kind == (LinkKind::Lift { kind: 2 }) && l.stop == 5)
            .filter_map(|b| nav.links.iter().find(|t| t.kind == b.kind && t.stop == 4 && t.b.area == b.b.area).map(|t| (b, t)))
            .min_by(|x, y| {
                let d = |l: &crate::nav::Link| (l.a.pos.0 - start.0).hypot(l.a.pos.1 - start.1);
                d(x.0).total_cmp(&d(y.0))
            })
            .unwrap()
            .1
            .clone();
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
        let Some(gd) = test_game_data() else { return };
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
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
