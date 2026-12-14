//! Patrols: a chief with his men (`notes/ai.md`, Round 50) [bin].
//!
//! - **Event relay** (`FUN_0044d750`): a soldier in DEFAULT or WONDERING who notices something hands
//!   it to his chief if he sees him; the chief hands it to himself and to every man of his he sees.
//!   Who passed an event on reacts only as one of those men.
//! - **Grouping** (`FUN_0041ac50`): which of the assigned men (`Npc::squad`) walk with the chief.
//! - **Formation** (`FUN_0041a530`, `FUN_00551530`, `FUN_0041be60`): every 8 ticks the men get their
//!   places in two files along the chief's trail.

use super::*;
use crate::save::codec::{BinReader, BinWriter};
use anyhow::Result;

/// `SUBSTATE-DEFAULT-PATROL-ENROUTE`, `-WAITING`, `-RUNNING`.
pub const ENROUTE: u8 = 0x17;
pub const WAITING: u8 = 0x18;
pub const RUNNING: u8 = 0xee;
/// `SUBSTATE-DEFAULT-GOTOCHIEF`.
pub const GOTOCHIEF: u8 = 0xef;
/// `SUBSTATE-DEFAULT-PATROL-CHIEF-RETURN-TO-PATROL`.
pub const RETURN_TO_PATROL: u8 = 0xf0;

/// The chief sends his men their places when `tick & 7 == 0` (`0x41a5b6`) [bin].
const ORDER_TICKS: u64 = 8;
/// Distance between two ranks along the trail, and of each file from the trail (`0x5516c0`,
/// `0x41a00000`) [bin].
const RANK_STEP: f32 = 30.0;
const FILE_OFFSET: f32 = 20.0;
/// A man closer than this to his place gets no order (`0x41a6a5`) [bin].
const PLACE_REACH: f32 = 3.0;
/// GOTOCHIEF ends this near the chief (`FUN_00411a00`: `0x46`) [bin].
const CHIEF_REACH: f32 = 70.0;
/// Timer of PATROL-ENROUTE-WAITING [bin].
const WAIT_TICKS: u64 = 200;
/// A chief within this range of his waypoint at mission start gets the waypoints before it as trail
/// (`FUN_005510b0`) [bin].
const START_REACH: f32 = 50.0;
/// Barks of an officer at PatrolStop / PatrolStart (`FUN_00410010` cases 0xe / 0x10) [bin].
const BARK_STOP: u8 = 0x3b;
const BARK_START: u8 = 0x3c;

/// One record of a chief's trail (`FUN_005512a0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrailPoint {
    pub pos: Vec2,
    pub area: Option<usize>,
    pub layer: u16,
    pub dir: u8,
    /// Ground distance walked up to here.
    pub dist: f32,
}

/// What a chief keeps (NPC indices).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    /// Men walking with him, in the order of their places (AI `+0x2b4`).
    pub men: Vec<usize>,
    /// Assigned men who do not (AI `+0x2d8`).
    pub absent: Vec<usize>,
    /// `PatrolStop` (AI `+0x344`).
    pub stopped: bool,
    pub trail: VecDeque<TrailPoint>,
    /// Where he left his patrol for ale or money (soldier AI `+0x294`).
    pub back: Option<Vec2>,
}

/// Patrol state of all soldiers (keys: NPC indices).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Patrols {
    pub groups: BTreeMap<usize, Group>,
    /// Man → chief (AI `+0x2b0`); kept once set.
    pub chief: BTreeMap<usize, usize>,
    /// Facing of a man at his place (AI `+0x346`).
    pub facing: BTreeMap<usize, u8>,
    /// Last event a chief (or lone soldier) took up (soldier AI `+0x2b0`).
    pub last_event: BTreeMap<usize, QueuedEvent>,
    /// Groups were formed (first AI step, or restored from a save).
    pub formed: bool,
}

impl Patrols {
    pub fn serialize(&self, w: &mut BinWriter) {
        let list = |w: &mut BinWriter, v: &[usize]| w.vec(v, |w, &k| w.usize(k));
        w.btree_map(
            &self.groups,
            |w, &k| w.usize(k),
            |w, g| {
                list(w, &g.men);
                list(w, &g.absent);
                w.bool(g.stopped);
                w.deque(&g.trail, |w, t| {
                    w.f32_pair(t.pos);
                    w.opt(t.area.as_ref(), |w, &a| w.usize(a));
                    w.u16(t.layer);
                    w.u8(t.dir);
                    w.f32(t.dist);
                });
                w.opt(g.back.as_ref(), |w, &p| w.f32_pair(p));
            },
        );
        w.btree_map(&self.chief, |w, &k| w.usize(k), |w, &c| w.usize(c));
        w.btree_map(&self.facing, |w, &k| w.usize(k), |w, &d| w.u8(d));
        w.btree_map(&self.last_event, |w, &k| w.usize(k), |w, e| e.write(w));
        w.bool(self.formed);
    }

    pub fn restore(r: &mut BinReader<'_>) -> Result<Patrols> {
        Ok(Patrols {
            groups: r.btree_map(
                |r| r.usize(),
                |r| {
                    Ok(Group {
                        men: r.vec(|r| r.usize())?,
                        absent: r.vec(|r| r.usize())?,
                        stopped: r.bool()?,
                        trail: r.deque(|r| {
                            Ok(TrailPoint {
                                pos: r.f32_pair()?,
                                area: r.opt(|r| r.usize())?,
                                layer: r.u16()?,
                                dir: r.u8()?,
                                dist: r.f32()?,
                            })
                        })?,
                        back: r.opt(|r| r.f32_pair())?,
                    })
                },
            )?,
            chief: r.btree_map(|r| r.usize(), |r| r.usize())?,
            facing: r.btree_map(|r| r.usize(), |r| r.u8())?,
            last_event: r.btree_map(|r| r.usize(), QueuedEvent::read)?,
            formed: r.bool()?,
        })
    }
}

/// `FUN_0040f840` for the events of `0x44d7b8` [bin]: the same noise at the same spot, the same body,
/// the same object.
fn repeats(last: &QueuedEvent, ev: &QueuedEvent) -> bool {
    match (last, ev) {
        (QueuedEvent::Noise { pos: a, ty: s, .. }, QueuedEvent::Noise { pos: b, ty: t, .. }) => a == b && s == t,
        (QueuedEvent::Body(a), QueuedEvent::Body(b)) | (QueuedEvent::Item(a), QueuedEvent::Item(b)) => a == b,
        _ => false,
    }
}

impl Ai {
    /// Chief of `i`'s patrol, if he ever walked with one.
    pub fn patrol_chief(&self, i: usize) -> Option<usize> {
        self.patrols.chief.get(&i).copied()
    }

    /// Men walking with chief `i`.
    pub fn patrol_men(&self, i: usize) -> &[usize] {
        self.patrols.groups.get(&i).map_or(&[], |g| &g.men)
    }

    /// In the world: not removed, not inside a building.
    pub(super) fn outdoors(&self, scene: &Scene, i: usize) -> bool {
        let s = &scene.sprites[self.npcs[i].sprite];
        !s.hidden && !s.motion.as_deref().is_some_and(|m| m.climb.inside)
    }

    /// Chief `c` is outdoors, on his feet, and not trapped under a net or stung by wasps.
    pub(super) fn chief_able(&self, scene: &Scene, c: usize) -> bool {
        let n = &self.npcs[c];
        !scene.npc_disabled(n.sprite)
            && self.outdoors(scene, c)
            && !matches!(n.sub, sub::WASP_IN_ARMOUR | sub::UNDER_NET)
    }

    /// `FUN_0048a130` [bin]: `j` within `i`'s sight range with a free line of sight, whatever the
    /// direction he looks in (no cone).
    pub(super) fn patrol_sees(&self, scene: &Scene, i: usize, j: usize) -> bool {
        i != j && self.outdoors(scene, j) && self.sees_around(scene, i, self.npcs[j].sprite)
    }

    /// [`Self::patrol_sees`] for any character, by sprite.
    pub(super) fn sees_around(&self, scene: &Scene, i: usize, target: usize) -> bool {
        if !self.outdoors(scene, i)
            || scene.npc_disabled(self.npcs[i].sprite)
            || matches!(self.npcs[i].sub, sub::WASP_IN_ARMOUR | sub::UNDER_NET)
            || scene.sprites[target].hidden
            || scene.sprites[target].motion.as_deref().is_some_and(|m| m.climb.inside)
        {
            return false;
        }
        let v = self.view(scene, i);
        let mut t = self.point3(scene, target);
        t[2] += if scene.is_down(target) {
            perception::TARGET_LYING
        } else if scene.crouched(target) {
            perception::TARGET_CROUCHED
        } else {
            TARGET_HEIGHT
        };
        let d = [t[0] - v.eye[0], (t[1] - v.eye[1]) * Y_STRETCH, t[2] - v.eye[2]];
        if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > v.range * v.range {
            return false;
        }
        let patched = self.prisms.len() == scene.level.obstacles.len();
        let carts: Vec<Prism> = if scene.world.carts.carts.is_empty() {
            Vec::new()
        } else {
            scene.world.carts.sight_obstacles().iter().map(Prism::new).collect()
        };
        perception::line_of_sight_if(&self.prisms, |k| !patched || scene.world.patches.is_obstacle_enabled(k), &carts, v.eye, t)
    }

    // ------------------------------------------------------------------ event relay

    /// `FUN_0044d750` [bin]: `true` when soldier `i` passed `ev` on (or it only repeats the last one)
    /// and must not react by himself.
    pub(super) fn relay(&mut self, scene: &mut Scene, i: usize, ev: QueuedEvent, tick: u64) -> bool {
        use QueuedEvent as E;
        if self.npcs[i].role == Role::Civilian || !matches!(ev, E::View(_) | E::Shadow { .. } | E::Noise { .. } | E::Shot { .. } | E::Body(_) | E::LookThere { .. } | E::Item(_)) {
            return false;
        }
        // A chief may have a chief himself; the counter only guards against a cycle in the data.
        let mut k = i;
        for _ in 0..8 {
            if self.patrols.last_event.get(&k).is_some_and(|last| repeats(last, &ev)) {
                return true;
            }
            let n = &self.npcs[k];
            if scene.npc_disabled(n.sprite)
                || matches!(n.sub, sub::WASP_IN_ARMOUR | sub::UNDER_NET)
                || !(n.main == WONDERING || (n.main == DEFAULT && n.sub != RUNNING))
            {
                return false;
            }
            match self.patrol_chief(k).filter(|&c| self.npcs[c].role != Role::Civilian && self.patrol_sees(scene, k, c)) {
                Some(c) => k = c,
                None => break,
            }
        }
        let men = self.patrol_men(k).to_vec();
        if men.is_empty() {
            // `i` handles `ev` alone; do not poison a chief `k != i` who never reacted.
            self.patrols.last_event.insert(i, ev);
            return false;
        }
        self.patrols.last_event.insert(k, ev);
        let prev = self.active_relay.replace(k);
        self.deliver(scene, k, ev, tick);
        for j in men {
            if self.npcs[j].role != Role::Civilian && self.patrol_sees(scene, k, j) {
                self.deliver(scene, j, ev, tick);
            }
        }
        self.active_relay = prev;
        true
    }

    /// The event entry (`FUN_00424bc0`) of a man the chief tells about `ev`: script filter, script
    /// lock, then his own reaction.
    fn deliver(&mut self, scene: &mut Scene, j: usize, ev: QueuedEvent, tick: u64) {
        let si = self.npcs[j].sprite;
        if scene.npc_disabled(si) || !self.outdoors(scene, j) || !self.allow(j, ev.source(), ev.id()) {
            return;
        }
        if self.npcs[j].locks & LockOwner::Script as u8 != 0 {
            self.queue_event(si, ev, true);
        } else {
            self.handle_event(scene, j, ev, true, tick);
        }
    }

    // ------------------------------------------------------------------ grouping

    /// First AI step: every group forms, men who see their chief join him. At mission start
    /// (`tick` <= 1) a chief at his waypoint already has a trail (`FUN_00411a00`, `FUN_005510b0`) [bin].
    pub(super) fn form_patrols(&mut self, scene: &mut Scene, tick: u64) {
        if self.patrols.formed {
            return;
        }
        self.patrols.formed = true;
        let chiefs: Vec<usize> = (0..self.npcs.len()).filter(|&i| !self.npcs[i].squad.is_empty()).collect();
        for &c in &chiefs {
            self.regroup(scene, c);
            if tick <= 1 {
                self.start_trail(scene, c);
            }
        }
        for c in chiefs {
            for j in self.patrol_men(c).to_vec() {
                if !self.npcs[j].locked && self.patrol_sees(scene, j, c) {
                    self.go_to_chief(scene, j);
                }
            }
        }
    }

    /// `FUN_0041ac50` [bin]: the assigned men the chief sees, calm and on their feet, walk with him,
    /// nearest first; of each pair the one on his right comes first.
    pub(super) fn regroup(&mut self, scene: &Scene, c: usize) {
        if self.npcs[c].squad.is_empty() {
            self.patrols.groups.remove(&c);
            return;
        }
        let cp = self.point3(scene, self.npcs[c].sprite);
        let (mut near, mut absent): (Vec<(f32, usize)>, Vec<usize>) = (Vec::new(), Vec::new());
        for &j in &self.npcs[c].squad {
            let si = self.npcs[j].sprite;
            if self.npcs[j].main == DEFAULT && !scene.npc_disabled(si) && self.patrol_sees(scene, c, j) {
                let p = self.point3(scene, si);
                let d = (p[0] - cp[0]).powi(2) + ((p[1] - cp[1]) * Y_STRETCH).powi(2) + (p[2] - cp[2]).powi(2);
                let at = near.iter().position(|x| d <= x.0).unwrap_or(near.len());
                near.insert(at, (d, j));
            } else if !matches!(scene.npc_state(si), Some(crate::actions::NpcState::Dead)) {
                absent.push(j);
            }
        }
        let mut men: Vec<usize> = near.into_iter().map(|x| x.1).collect();
        let at = self.pos(scene, c);
        for pair in men.chunks_exact_mut(2) {
            let (a, b) = (self.pos(scene, pair[0]), self.pos(scene, pair[1]));
            let (a, b) = ((a.0 - at.0, a.1 - at.1), (b.0 - at.0, b.1 - at.1));
            if a.0 * b.1 - a.1 * b.0 < 0.0 {
                pair.swap(0, 1);
            }
        }
        for &j in &men {
            self.patrols.chief.insert(j, c);
        }
        let g = self.patrols.groups.entry(c).or_default();
        (g.men, g.absent) = (men, absent);
    }

    /// `FUN_005510b0` [bin]: the waypoints before the current one as trail.
    fn start_trail(&mut self, scene: &Scene, c: usize) {
        let n = &self.npcs[c];
        let Some(pts) = n.path.map(|p| &self.rails[p]) else { return };
        let at = n.cursor.index;
        if pts.get(at).is_none_or(|p| dist(p.pos, self.pos(scene, c)) >= START_REACH) {
            return;
        }
        let (layer, area) = scene.sprites[n.sprite].motion.as_deref().map_or((0, None), |m| (m.layer, m.area));
        let mut walked = 0.0;
        let trail: VecDeque<TrailPoint> = pts[..=at]
            .windows(2)
            .map(|w| {
                let (a, b) = (w[0].pos, w[1].pos);
                let found = scene.nav.as_ref().and_then(|nv| nv.resolve(a, Some(layer), 32)).map(|r| r.0);
                let t = TrailPoint { pos: a, area: found.or(area), layer, dir: dir_from_vector(b.0 - a.0, b.1 - a.1), dist: walked };
                walked += dist(a, b);
                t
            })
            .collect();
        if let Some(g) = self.patrols.groups.get_mut(&c) {
            g.trail = trail;
        }
    }

    fn go_to_chief(&mut self, scene: &mut Scene, i: usize) {
        self.halt(scene, i);
        let n = &mut self.npcs[i];
        n.prog.clear();
        (n.sub, n.until, n.head) = (GOTOCHIEF, 0, 0.0);
    }

    /// Patrol part of the return to duty (`FUN_00435530`, `FUN_00411a00`) [bin]: a chief who left his
    /// men goes back to that place; else his group forms anew and a man who sees his chief joins him.
    /// `true` when that is what `i` does now.
    pub(super) fn patrol_duty(&mut self, scene: &mut Scene, i: usize) -> bool {
        let back = self.patrols.groups.get_mut(&i).and_then(|g| {
            g.trail.clear();
            g.back.take().filter(|_| !g.men.is_empty())
        });
        if let Some(at) = back
            && self.go(scene, i, at, false)
        {
            self.npcs[i].sub = RETURN_TO_PATROL;
            return true;
        }
        self.regroup(scene, i);
        let joins = self
            .patrol_chief(i)
            .is_some_and(|c| self.chief_able(scene, c) && self.patrol_sees(scene, i, c));
        if joins {
            self.go_to_chief(scene, i);
        }
        joins
    }

    /// Chief `i` leaves his men for ale or money: he will come back here first.
    pub(super) fn leave_patrol(&mut self, scene: &Scene, i: usize) {
        let here = self.pos(scene, i);
        if let Some(g) = self.patrols.groups.get_mut(&i)
            && !g.men.is_empty()
            && g.back.is_none()
        {
            g.back = Some(here);
        }
    }

    /// Native `AddAsSubordinate` (`0x57aa70`): the man joins the list, the group forms anew [bin].
    pub fn add_subordinate(&mut self, scene: &Scene, chief: usize, man: usize) {
        let (Some(c), Some(j)) = (self.npc_of(chief), self.npc_of(man)) else { return };
        if c != j && !self.npcs[c].squad.contains(&j) {
            self.npcs[c].squad.push(j);
            self.regroup(scene, c);
        }
    }

    /// Native `RemoveAllSubordinates` (`FUN_0041b0e0`): the men lose their chief, calm ones go back to
    /// their own duty [bin].
    pub fn remove_subordinates(&mut self, scene: &mut Scene, chief: usize) {
        let Some(c) = self.npc_of(chief) else { return };
        self.patrols.groups.remove(&c);
        for j in std::mem::take(&mut self.npcs[c].squad) {
            self.patrols.chief.remove(&j);
            let n = &self.npcs[j];
            if n.main == DEFAULT && !n.locked && !scene.npc_disabled(n.sprite) {
                self.resume(scene, j);
            }
        }
    }

    /// Waypoint commands 0xe / 0xf / 0x10 (`FUN_00410010`) [bin].
    pub(super) fn patrol_command(&mut self, scene: &mut Scene, i: usize, c: Cmd) {
        let si = self.npcs[i].sprite;
        let officer = scene.soldier_tier(si) == Some(1);
        match c {
            Cmd::PatrolStop | Cmd::PatrolStart => {
                let stop = c == Cmd::PatrolStop;
                if let Some(g) = self.patrols.groups.get_mut(&i) {
                    g.stopped = stop;
                    if officer {
                        self.emit_radio_bark(si, if stop { BARK_STOP } else { BARK_START }, radio::BARK_FLAGS_PLAIN);
                    }
                }
                if !stop {
                    self.regroup(scene, i);
                }
            }
            Cmd::PatrolDirection(d) => {
                for j in self.patrol_men(i).to_vec() {
                    self.set_patrol_facing(scene, j, (d & 15) as u8);
                }
            }
            _ => {}
        }
    }

    /// `FUN_0041ab10` [bin]: a man waiting at his place turns at once.
    fn set_patrol_facing(&mut self, scene: &mut Scene, j: usize, dir: u8) {
        self.patrols.facing.insert(j, dir);
        if self.npcs[j].sub == WAITING && !self.npcs[j].locked {
            self.face(scene, j, dir);
        }
    }

    // ------------------------------------------------------------------ formation

    /// `FUN_0041a530` [bin]: a calm chief on a route records his trail every tick; every 8 ticks his
    /// men get their places and assigned men he sees again join. A script holding him changes nothing.
    pub(super) fn patrol_tick(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Some(g) = self.patrols.groups.get(&i) else { return };
        let n = &self.npcs[i];
        if (g.men.is_empty() && g.absent.is_empty()) || n.main != DEFAULT || n.sub == RETURN_TO_PATROL {
            return;
        }
        let Some(m) = scene.sprites[n.sprite].motion.as_deref() else { return };
        if scene.sprites[n.sprite].hidden || m.climb.inside {
            return;
        }
        let walking = !g.men.is_empty() && !g.stopped && n.path.is_some() && m.climb.transit.is_none() && m.climb.shaft.is_none();
        if walking {
            let here = TrailPoint { pos: m.pos, area: m.area, layer: m.layer, dir: m.dir, dist: 0.0 };
            let g = self.patrols.groups.get_mut(&i).unwrap();
            match g.trail.back() {
                Some(last) if last.pos == here.pos => {}
                last => {
                    let dist = last.map_or(0.0, |l| l.dist + dist(l.pos, here.pos));
                    g.trail.push_back(TrailPoint { dist, ..here });
                }
            }
        }
        if !tick.is_multiple_of(ORDER_TICKS) {
            return;
        }
        if walking {
            let half = scene.nav.as_ref().map_or((0.0, 0.0), |n| n.half);
            let g = self.patrols.groups.get_mut(&i).unwrap();
            let places = places(&mut g.trail, g.men.len(), |t, to| {
                let area = t.area.and_then(|a| scene.nav.as_ref().and_then(|n| n.areas.get(a)));
                area.is_some_and(|a| a.segment_free(t.pos, to, (half.0 + PLACE_REACH, half.1 + PLACE_REACH)))
            });
            let men = g.men.clone();
            for (j, (at, layer, dir)) in men.into_iter().zip(places) {
                let p = self.pos(scene, j);
                if (p.0 - at.0).hypot(p.1 - at.1) > PLACE_REACH {
                    self.patrol_coordinate(scene, i, j, at, layer);
                    self.set_patrol_facing(scene, j, dir);
                }
            }
        }
        for j in self.patrols.groups[&i].absent.clone() {
            let n = &self.npcs[j];
            if n.main == DEFAULT && !scene.npc_disabled(n.sprite) && self.patrol_sees(scene, i, j) {
                let g = self.patrols.groups.get_mut(&i).unwrap();
                g.absent.retain(|&x| x != j);
                g.men.push(j);
                self.patrols.chief.insert(j, i);
            }
        }
    }

    /// `CALL-PATROL-COORDINATE` (0x2d, `FUN_0041be60`) [bin]: walk to the place at
    /// `distance / 30 + 0.3` times the walking speed, above 2 run. A place behind a man near the chief
    /// is waited for. Held men miss the call; the next one comes 8 ticks later [eng].
    pub(super) fn patrol_coordinate(&mut self, scene: &mut Scene, c: usize, j: usize, at: Vec2, layer: u16) {
        let (si, cur) = (self.npcs[j].sprite, self.npcs[j].sub);
        if self.npcs[j].locked || self.npcs[j].main != DEFAULT || scene.npc_disabled(si) || scene.sprites[si].hidden {
            return;
        }
        match cur {
            ENROUTE | WAITING | RUNNING => {}
            sub::ONPOST | sub::ONPOST_LOOKING_SIDEWARDS | sub::ENROUTE | GOTOCHIEF => {}
            // The engine's GOTOROUTE is also the way back to a post (GOTOPOST 7 / 8).
            sub::GOTOROUTE if self.npcs[j].posted => {}
            _ => return,
        }
        if !self.allow(j, None, CALL_PATROL_COORDINATE) {
            return;
        }
        scene.npc_cancel_glance(si);
        if scene.npc_busy(si) {
            return;
        }
        let (me, cp) = (self.pos(scene, j), self.pos(scene, c));
        let (v, w) = ((at.0 - me.0, at.1 - me.1), (cp.0 - me.0, cp.1 - me.1));
        let d = v.0.hypot(v.1);
        if d <= RANK_STEP && v.0 * w.0 + v.1 * w.1 * Y_STRETCH * Y_STRETCH < 0.0 {
            if !matches!(cur, ENROUTE | WAITING | RUNNING) {
                (self.npcs[j].head, self.npcs[j].fails) = (0.0, 0);
                self.npcs[j].prog.clear();
            }
            self.halt(scene, j);
            self.face_point(scene, j, cp);
            return;
        }
        let speed = d / 30.0 + 0.3;
        let run = speed > 2.0;
        if !self.go_to(scene, j, at, Some(layer), run) {
            // EVENT-COULDNT-REACHPOINT in DEFAULT: leave formation for own duty (`FUN_0044d0b0`),
            // without interrupting a walk already heading to his post.
            if matches!(cur, ENROUTE | WAITING | RUNNING | GOTOCHIEF) {
                self.resume(scene, j);
            }
        } else {
            if !matches!(cur, ENROUTE | WAITING | RUNNING) {
                (self.npcs[j].head, self.npcs[j].fails) = (0.0, 0);
                self.npcs[j].prog.clear();
            }
            self.set(j, DEFAULT, if run { RUNNING } else { ENROUTE }, u64::MAX);
            if !run && let Some(m) = scene.sprites[si].motion.as_deref_mut() {
                m.speed = speed;
            }
        }
    }

    /// Patrol substates in `behave` (`FUN_00424d50`) [bin]; true when handled.
    pub(super) fn behave_patrol(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let arrived = !self.moving(scene, i);
        let timed_out = tick >= self.npcs[i].until;
        match self.npcs[i].sub {
            ENROUTE | RUNNING if arrived => {
                self.npcs[i].goal = None;
                if let Some(&d) = self.patrols.facing.get(&i) {
                    self.face(scene, i, d);
                }
                self.set(i, DEFAULT, WAITING, tick + WAIT_TICKS);
            }
            WAITING if timed_out => {
                let calm = self.patrol_chief(i).is_some_and(|c| {
                    matches!(self.npcs[c].main, DEFAULT | WONDERING)
                        && self.chief_able(scene, c)
                        && self.patrol_men(c).contains(&i)
                });
                if calm {
                    self.npcs[i].until = tick + WAIT_TICKS;
                } else {
                    self.resume(scene, i);
                }
            }
            GOTOCHIEF => {
                let Some(c) = self.patrol_chief(i) else {
                    self.resume(scene, i);
                    return true;
                };
                if !self.chief_able(scene, c) {
                    self.go_to_post(scene, i);
                    return true;
                }
                let cp = self.pos(scene, c);
                let near = dist(self.pos(scene, i), cp) <= CHIEF_REACH;
                if near {
                    self.halt(scene, i);
                    self.face_point(scene, i, cp);
                    self.set(i, DEFAULT, WAITING, tick + WAIT_TICKS);
                } else if arrived && self.npcs[i].goal.is_some() {
                    if !self.patrol_sees(scene, i, c) {
                        self.go_to_post(scene, i);
                    } else if self.npcs[i].goal.is_some_and(|g| dist(g, cp) > 20.0) {
                        let layer = scene.sprites[self.npcs[c].sprite].motion.as_deref().map(|m| m.layer);
                        if !self.go_to(scene, i, cp, layer, false) {
                            self.go_to_post(scene, i);
                        }
                    } else {
                        self.halt(scene, i);
                        self.face_point(scene, i, cp);
                        self.set(i, DEFAULT, WAITING, tick + WAIT_TICKS);
                    }
                } else if self.npcs[i].goal.is_none() {
                    let layer = scene.sprites[self.npcs[c].sprite].motion.as_deref().map(|m| m.layer);
                    if !self.go_to(scene, i, cp, layer, false) {
                        self.go_to_post(scene, i); // unreachable: his own route or post
                    }
                }
            }
            RETURN_TO_PATROL if arrived => self.resume(scene, i),
            ENROUTE | RUNNING | WAITING | RETURN_TO_PATROL => {}
            _ => return false,
        }
        true
    }
}

/// Internal id of `CALL-PATROL-COORDINATE`.
const CALL_PATROL_COORDINATE: u8 = 0x2d;

/// `FUN_00551530` [bin]: places (position, layer, facing) of `count` men behind the end of `trail`:
/// ranks 30 apart, the even man 20 to the right of the trail, the odd one 20 to the left, a last even
/// man on it. A file is pulled in (0.6, 0.3, 0) where `free` fails. Fewer places while the trail is
/// short; the part nobody needs any more is dropped.
fn places(trail: &mut VecDeque<TrailPoint>, count: usize, free: impl Fn(&TrailPoint, Vec2) -> bool) -> Vec<(Vec2, u16, u8)> {
    let mut out = Vec::with_capacity(count);
    let Some(total) = trail.back().map(|t| t.dist) else { return out };
    let mut at = trail.len() - 1;
    let (mut back, mut off) = (0.0, (0.0, 0.0));
    for k in 0..count {
        if k % 2 == 0 {
            back += RANK_STEP;
            loop {
                if at == 0 {
                    return out;
                }
                at -= 1;
                if total - trail[at].dist >= back {
                    break;
                }
            }
            off = if k + 1 < count { crate::actions::items::dir_offset(trail[at].dir + 4, FILE_OFFSET) } else { (0.0, 0.0) };
        } else {
            off = (-off.0, -off.1);
        }
        let t = trail[at];
        let pos = [1.0, 0.6, 0.3]
            .iter()
            .map(|f| (t.pos.0 + off.0 * f, t.pos.1 + off.1 * f))
            .find(|&p| free(&t, p))
            .unwrap_or(t.pos);
        out.push((pos, t.layer, t.dir));
    }
    if at > 0 {
        trail.drain(..at - 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn straight(len: usize) -> VecDeque<TrailPoint> {
        // Walking right (facing 4).
        (0..len).map(|k| TrailPoint { pos: (k as f32 * 5.0, 100.0), area: None, layer: 0, dir: 4, dist: k as f32 * 5.0 }).collect()
    }

    #[test]
    fn two_files_30_apart_and_the_last_odd_man_on_the_trail() {
        let mut t = straight(41); // total 200
        let p = places(&mut t, 3, |_, _| true);
        assert_eq!(p.len(), 3);
        assert!((p[0].0.0 - 170.0).abs() < 0.01 && p[0].0.1 > 105.0, "right file {p:?}");
        assert!((p[1].0.0 - 170.0).abs() < 0.01 && p[1].0.1 < 95.0, "left file {p:?}");
        assert_eq!(p[2].0, (140.0, 100.0));
        assert!(t.len() < 20, "old trail dropped: {}", t.len());
        // Blocked files fall back on the trail; a short trail gives fewer places.
        assert_eq!(places(&mut straight(41), 2, |_, _| false)[0].0, (170.0, 100.0));
        assert_eq!(places(&mut straight(9), 4, |_, _| true).len(), 2);
    }
}
