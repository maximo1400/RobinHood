//! Animation timing and selection as Game.exe does it (see `notes/animation.md`).
//!
//! Confirmed from the binary:
//! * One game tick per frame; the main loop (`FUN_0050f710`) busy-waits until 40 ms have passed since the
//!   frame start (`GetTickCount`), and the level update `FUN_004c6ef0` counts seconds as `tick % 25`.
//! * A frame with `duration` d is shown for d + 1 ticks (`FUN_005b7820`: the per-sprite counter `+0x188`
//!   starts at −1, is incremented every tick and the frame advances once it exceeds d).
//! * Each sprite has a 283-entry table anim/action id → first group with that `anim_id`
//!   (`FUN_005bf160` / `FUN_005bfef0`); the group played is `table[anim] + facing` (`FUN_005b8050`).
//!   Action ids used by orders, scripts and the mission files are these animation ids.
//! * Facing d (0..15) is the vector (sin(d·22.5°), −cos(d·22.5°)) with screen y scaled by
//!   0.5736 (`FUN_005fcd40`, tables 0x67a7a0/0x67a7e0); a vector is turned back into a facing by
//!   rounding its angle to 1/16 turn (`FUN_005fcc50`).
//! * Frame `extra` is the movement step: when a frame starts, a moving character advances |extra|
//!   pixels (`FUN_005b86b0` via `FUN_005bdc20`; the loader stores abs(extra), `FUN_005bfef0`).

use crate::formats::rhs::{RhsFrame, RhsGroup, RhsObject};

/// Milliseconds per game tick (frame limiter in `FUN_0050f710`).
pub const TICK_MS: u64 = 40;
/// Game ticks per second.
pub const TICKS_PER_SECOND: u64 = 1000 / TICK_MS;
/// Size of the per-sprite animation table (`FUN_005bf160`).
pub const ANIM_TABLE_SIZE: usize = 0x11b;

/// Animation/action ids with confirmed meaning (more names, with confidence, in `notes/anim_table.json`).
pub mod ids {
    /// Standing idle, weapon at rest (alternates with 1; `FUN_00464b20` cases 0/1).
    pub const IDLE_REST: u16 = 0;
    pub const IDLE_REST_2: u16 = 1;
    /// Standing, weapon ready: the usual initial action of mission actors.
    pub const STAND: u16 = 3;
    /// Walk loop (`RecordMove` style 0/2 → 6, native at 0x5740b0).
    pub const WALK: u16 = 6;
    /// Run loop (`RecordMove` style 1/3 → 10).
    pub const RUN: u16 = 10;
}

/// Ticks a frame is shown for.
pub fn frame_ticks(f: &RhsFrame) -> u64 {
    f.duration as u64 + 1
}

/// Ticks of one pass through a group.
pub fn group_ticks(g: &RhsGroup) -> u64 {
    g.frames.iter().map(frame_ticks).sum()
}

/// Index of the frame shown `tick` ticks after a looping animation started.
pub fn frame_index_at(g: &RhsGroup, tick: u64) -> Option<usize> {
    let total = group_ticks(g);
    if total == 0 {
        return None;
    }
    let mut t = tick % total;
    for (i, f) in g.frames.iter().enumerate() {
        let d = frame_ticks(f);
        if t < d {
            return Some(i);
        }
        t -= d;
    }
    None
}

/// Per-object animation table: anim id → first group index (the engine's 283-entry table).
#[derive(Debug, Clone)]
pub struct AnimTable {
    first: Vec<Option<u16>>,
    groups: usize,
}

impl AnimTable {
    pub fn new(obj: &RhsObject) -> AnimTable {
        let mut first = vec![None; ANIM_TABLE_SIZE];
        for (gi, g) in obj.groups.iter().enumerate() {
            if let Some(slot) = first.get_mut(g.anim_id as usize)
                && slot.is_none()
            {
                *slot = Some(gi as u16);
            }
        }
        AnimTable { first, groups: obj.groups.len() }
    }

    pub fn has(&self, anim: u16) -> bool {
        self.first.get(anim as usize).is_some_and(|g| g.is_some())
    }

    /// Group for `anim` facing `dir`: `table[anim] + dir`, as `FUN_005b8050` computes it. Objects whose
    /// animation has fewer than 16 groups (props, accessories) fall back to the first group.
    pub fn group(&self, obj: &RhsObject, anim: u16, dir: u8) -> Option<usize> {
        let base = (*self.first.get(anim as usize)?)? as usize;
        let gi = base + (dir & 15) as usize;
        if gi < self.groups && obj.groups[gi].anim_id == anim { Some(gi) } else { Some(base) }
    }
}

/// Isometric y compression of facing vectors (0x3f12d5e8 passed to `FUN_005fcd40`/`FUN_005fcc50`).
pub const ISO_Y: f32 = 0.573_576_5;

/// Screen-space unit vector of facing `dir` (y compressed by `ISO_Y`).
pub fn dir_vector(dir: u8) -> (f32, f32) {
    let a = (dir & 15) as f32 * std::f32::consts::TAU / 16.0;
    (a.sin(), -a.cos() * ISO_Y)
}

/// Facing (0 = up, clockwise) closest to the screen-space vector (dx, dy).
pub fn dir_from_vector(dx: f32, dy: f32) -> u8 {
    let a = (dx * ISO_Y).atan2(-dy);
    ((a / (std::f32::consts::TAU / 16.0)).round() as i32).rem_euclid(16) as u8
}

/// Distance profile of a looping move animation: pixels covered after each tick of one cycle.
#[derive(Debug, Clone)]
pub struct Stride {
    /// cum[t] = distance after t ticks of the cycle (cum[0] = 0), len = cycle ticks + 1.
    cum: Vec<f32>,
}

impl Stride {
    /// The character moves |extra| pixels at the start of every frame.
    pub fn new(g: &RhsGroup) -> Stride {
        let mut cum = vec![0.0];
        let mut d = 0.0;
        for f in &g.frames {
            d += f.extra.unsigned_abs() as f32;
            for _ in 0..frame_ticks(f) {
                cum.push(d);
            }
        }
        Stride { cum }
    }
    pub fn cycle_ticks(&self) -> u64 {
        (self.cum.len() - 1) as u64
    }
    pub fn cycle_distance(&self) -> f32 {
        *self.cum.last().unwrap_or(&0.0)
    }
    /// Distance walked `tick` ticks after starting.
    pub fn distance_at(&self, tick: u64) -> f32 {
        let n = self.cycle_ticks();
        if n == 0 {
            return 0.0;
        }
        (tick / n) as f32 * self.cycle_distance() + self.cum[(tick % n) as usize + 1]
    }
}

/// A polyline walked back and forth (closed if first == last point: walked round).
#[derive(Debug, Clone)]
pub struct Route {
    pts: Vec<(f32, f32)>,
    /// Cumulative length at each point.
    acc: Vec<f32>,
    closed: bool,
}

impl Route {
    pub fn new(pts: &[(i32, i32)]) -> Option<Route> {
        let mut v: Vec<(f32, f32)> = Vec::new();
        for &(x, y) in pts {
            if v.last() != Some(&(x as f32, y as f32)) {
                v.push((x as f32, y as f32));
            }
        }
        if v.len() < 2 {
            return None;
        }
        let closed = v.len() > 2 && v.first() == v.last();
        let mut acc = vec![0.0];
        for w in v.windows(2) {
            acc.push(acc.last().unwrap() + ((w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)));
        }
        Some(Route { pts: v, acc, closed })
    }

    pub fn length(&self) -> f32 {
        *self.acc.last().unwrap()
    }

    /// Position and facing after walking `s` pixels (patrol: forth and back, or round if closed).
    pub fn at(&self, s: f32) -> ((i32, i32), u8) {
        let len = self.length();
        let (mut s, back) = if self.closed {
            (s.rem_euclid(len), false)
        } else {
            let m = s.rem_euclid(2.0 * len);
            if m > len { (2.0 * len - m, true) } else { (m, false) }
        };
        s = s.clamp(0.0, len);
        let i = match self.acc.iter().position(|&a| a > s) {
            Some(0) => 0,
            Some(i) => i - 1,
            None => self.pts.len() - 2,
        };
        let (a, b) = (self.pts[i], self.pts[i + 1]);
        let seg = self.acc[i + 1] - self.acc[i];
        let t = if seg > 0.0 { (s - self.acc[i]) / seg } else { 0.0 };
        let pos = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let (dx, dy) = if back { (a.0 - b.0, a.1 - b.1) } else { (b.0 - a.0, b.1 - a.1) };
        ((pos.0.round() as i32, pos.1.round() as i32), dir_from_vector(dx, dy))
    }
}

/// Fixed hero of a SCOT start point: its last byte (record +0x18), matched in `FUN_00453e60`
/// (RHCampaign.cpp, switch at 0x453f45) against the team member's profile name.
pub fn scot_fixed_hero(last: u8) -> Option<&'static str> {
    Some(match last {
        1 => "Friar Tuck",  // "Frere Tuck"
        2 => "LadyMarian",  // "Lady Marianne"
        3 => "LittleJohn",  // "Petit Jean"
        4 => "RobinHood",   // "Robin des bois" or "Robin des villes" (RobinTown)
        5 => "Stuteley",    // "Stutely"
        6 => "WillScarlet", // "Will Ecarlate"
        _ => return None,
    })
}

/// Viewer stand-in for the player's team when a start point has no fixed hero. The real game places
/// the team chosen in the campaign screen, honouring the per-point requirement flags (`FUN_00454c00`).
pub const DEFAULT_TEAM: [&str; 7] =
    ["RobinHood", "LittleJohn", "WillScarlet", "Friar Tuck", "Stuteley", "LadyMarian", "MerryManA"];

/// `.rhs` stem for every SCOT start point: fixed heroes first, the rest from `DEFAULT_TEAM` in order,
/// skipping heroes already placed (cycling when there are more start points than heroes).
pub fn assign_heroes(lasts: &[u8]) -> Vec<&'static str> {
    let fixed: Vec<Option<&'static str>> = lasts.iter().map(|&l| scot_fixed_hero(l)).collect();
    let mut free = DEFAULT_TEAM.iter().copied().filter(|h| !fixed.contains(&Some(h))).cycle();
    fixed.iter().map(|f| f.unwrap_or_else(|| free.next().unwrap_or("RobinHood"))).collect()
}

/// The `last` byte of every SCOT record of a `.rhm` (the mission parser skips it).
pub fn scot_last_bytes(rhm: &[u8]) -> anyhow::Result<Vec<u8>> {
    use crate::formats::chunk;
    use crate::formats::reader::Reader;
    let (_, chunks) = chunk::read_container(rhm, b"DUTY")?;
    for c in chunks.iter().filter(|c| &c.tag == b"BOYZ") {
        for sub in chunk::subchunks(rhm, c.start, c.end)? {
            if &sub.tag != b"SCOT" {
                continue;
            }
            let mut r = Reader::range(rhm, sub.start, sub.end);
            return r.list(|r| {
                // x, y, dir, action, sight_area, area, layer, light, flags[10]
                r.skip(2 + 2 + 4 + 4 + 2 + 2 + 2 + 4 + 10)?;
                if r.u8()? != 0 {
                    r.str16()?;
                }
                r.u8()
            });
        }
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::rhs::Rhs;
    use crate::gamedata::test_game_data;

    fn frame(d: u16, extra: i16) -> RhsFrame {
        RhsFrame { bank_frame: d as u32, duration: d, extra, x: 0, y: 0, flags: 0 }
    }

    #[test]
    fn frames_last_duration_plus_one() {
        let g = RhsGroup { unk: 0, point: (0, 0), anim_id: 0, frames: vec![frame(2, 0), frame(0, 0), frame(3, 0)] };
        assert_eq!(group_ticks(&g), 8);
        let seq: Vec<usize> = (0..9).map(|t| frame_index_at(&g, t).unwrap()).collect();
        assert_eq!(seq, vec![0, 0, 0, 1, 2, 2, 2, 2, 0]);
    }

    #[test]
    fn facing_round_trip() {
        for d in 0..16u8 {
            let (x, y) = dir_vector(d);
            assert_eq!(dir_from_vector(x, y), d);
        }
        assert_eq!(dir_from_vector(0.0, -1.0), 0); // up
        assert_eq!(dir_from_vector(1.0, 0.0), 4); // right
        assert_eq!(dir_from_vector(0.0, 1.0), 8); // down
        assert_eq!(dir_from_vector(-1.0, 0.0), 12); // left
        // screen y is compressed, so a 45° screen diagonal is a steeper world direction
        assert_eq!(dir_from_vector(1.0, -1.0), 1);
        assert_eq!(dir_from_vector(1.0, -ISO_Y), 2);
        assert_eq!(dir_from_vector(1.0, -0.3), 3);
    }

    #[test]
    fn stride_and_route() {
        let g = RhsGroup { unk: 0, point: (0, 0), anim_id: 6, frames: vec![frame(0, 4), frame(1, -2)] };
        let s = Stride::new(&g);
        assert_eq!(s.cycle_ticks(), 3);
        assert_eq!(s.cycle_distance(), 6.0);
        assert_eq!((0..7).map(|t| s.distance_at(t)).collect::<Vec<_>>(), vec![4.0, 6.0, 6.0, 10.0, 12.0, 12.0, 16.0]);
        let r = Route::new(&[(0, 0), (10, 0), (10, 10)]).unwrap();
        assert_eq!(r.length(), 20.0);
        assert_eq!(r.at(5.0), ((5, 0), 4));
        assert_eq!(r.at(15.0), ((10, 5), 8));
        assert_eq!(r.at(25.0), ((10, 5), 0)); // coming back up
        assert_eq!(r.at(35.0), ((5, 0), 12));
    }

    #[test]
    fn hero_assignment() {
        assert_eq!(assign_heroes(&[0, 0, 3]), vec!["RobinHood", "WillScarlet", "LittleJohn"]);
        assert_eq!(assign_heroes(&[0, 4]), vec!["LittleJohn", "RobinHood"]);
    }

    #[test]
    fn real_tables_and_scot() {
        let Some(gd) = test_game_data() else { return };
        let robin = Rhs::parse(&std::fs::read(gd.character_path("RobinHood").unwrap()).unwrap()).unwrap();
        let o = &robin.objects[0];
        let t = AnimTable::new(o);
        // walk = 6, run = 10: 22 and 16 frames, 4 and 7 px per tick
        let walk = &o.groups[t.group(o, ids::WALK, 0).unwrap()];
        let run = &o.groups[t.group(o, ids::RUN, 0).unwrap()];
        assert_eq!((walk.anim_id, walk.frames.len()), (6, 22));
        assert_eq!((run.anim_id, run.frames.len()), (10, 16));
        assert_eq!(Stride::new(walk).cycle_distance() / Stride::new(walk).cycle_ticks() as f32, 4.0);
        assert_eq!(Stride::new(run).cycle_distance() / Stride::new(run).cycle_ticks() as f32, 7.0);
        // group = table[anim] + dir; all 16 facings are consecutive
        let base = t.group(o, ids::WALK, 0).unwrap();
        assert_eq!(t.group(o, ids::WALK, 5), Some(base + 5));
        assert!(!t.has(80) && t.has(282));
        // anim ids reach beyond 45 (scripts play e.g. 158..160 on soldiers)
        let sol = Rhs::parse(&std::fs::read(gd.character_path("Soldier A00").unwrap()).unwrap()).unwrap();
        let st = AnimTable::new(&sol.objects[0]);
        assert!(st.has(158) && st.has(159) && st.has(160));

        // SCOT `last` selects fixed heroes; nearly all are 0.
        let mut fixed = 0;
        let mut total = 0;
        for e in std::fs::read_dir(gd.find(&["DATA", "Levels"]).unwrap()).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("rhm")) {
                let l = scot_last_bytes(&std::fs::read(e.path()).unwrap()).unwrap();
                total += l.len();
                fixed += l.iter().filter(|&&b| scot_fixed_hero(b).is_some()).count();
                assert!(l.iter().all(|&b| b <= 6), "{}: {l:?}", e.path().display());
            }
        }
        assert_eq!(total, 218);
        assert!(fixed > 0 && fixed < 60, "{fixed}");
    }
}
