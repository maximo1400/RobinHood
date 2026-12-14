//! Shield protection for Will Scarlet (item 7) and MerryManA (6). See notes/actions.md §7.
//! Shield state is saved per bearer [eng].
//! Order and escort — [bin] FUN_004e0fb0 FUN_004c7e10 FUN_00588530 0x494920 FUN_004a0cc0 0x20000
//!   FUN_00472070 0x496510 0x499ac5 FUN_0049b3f0 0x499c8d 0x499cc3 FUN_0049f6c0 FUN_0046dae0 0x46de1d
//! Interception — FUN_004b82e0 FUN_004b8890 FUN_004f0230 FUN_004a6a70 FUN_004a6b80 FUN_004b8860 FUN_004b7b30
//! Lowering — 0x4de976 0x4128cd
//! Cover — 0x4959d2 0x499e57 [inf: `+0x3c` read as the posture] FUN_004f9260
//! Soldier shields — FUN_00424d50 0x42b5ea 0x42e750 0x431469

use super::*;
use crate::orders::Mover;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlightBlock {
    None,
    Stuck,
    Deflected,
}

/// FUN_004e0fb0 [bin + data]
pub const ITEM_SHIELD_A: u32 = 6;
/// [bin + data]
pub const ITEM_SHIELD: u32 = 7;
/// [bin + data]
pub const SHIELD_RAISE: u16 = 170;
/// [bin + data]
pub const SHIELD_HOLD: u16 = 171;
/// [bin + data]
pub const SHIELD_BLOCK: u16 = 172;
/// [bin + data]
pub const SHIELD_LOWER: u16 = 173;
/// FUN_0049f6c0 [bin]
pub const SHIELD_WALK_FWD: u16 = 174;
pub const SHIELD_WALK_BACK: u16 = 175;
pub const SHIELD_WALK_SIDE: u16 = 176;
pub const SHIELD_WALK_SIDE2: u16 = 177;
/// FUN_00588530 [bin]
pub const ESCORT_DIST: f32 = 50.0;
/// 0x20000 [inf]
pub const COVER_DIST: f32 = 30.0;
/// PCs (`0x49fcd0`): origin = feet + [`SHIELD_ORIGIN_PC`] × facing; Will's shield (item 7, `FUN_0049d4f0(7)`)
/// 40 × 5 × 50 from z + 10, otherwise (MerryManA, item 6) 30 × 5 × 40 from z + 20.
/// FUN_005a4680 [bin] 0x4a5a50
pub const SHIELD_WALL_AHEAD: f32 = 20.0;
pub const SHIELD_WALL_DEPTH: f32 = 5.0;
pub const SHIELD_ORIGIN_PC: f32 = 10.0;
pub const SHIELD_ORIGIN_NPC: f32 = 20.0;
/// 0x49fcd0 [bin]
pub const SHIELD_WIDTH_WILL: f32 = 40.0;
pub const SHIELD_WIDTH_A: f32 = 30.0;
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShieldState {
    pub dir: u8,
    /// Point faced (`+0x5d4`).
    pub point: Option<(f32, f32)>,
    /// Character covered (`+0x5e0`).
    pub protege: Option<usize>,
    pub block_until: u64,
    pub cover: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shields {
    pub raised: BTreeMap<usize, ShieldState>,
}

impl Shields {
    pub fn serialize(&self, w: &mut crate::save::codec::BinWriter) {
        let v: Vec<_> = self.raised.iter().collect();
        w.vec(&v, |w, (k, s)| {
            w.usize(**k);
            w.u8(s.dir);
            w.opt(s.point.as_ref(), |w, &p| w.f32_pair(p));
            w.opt(s.protege.as_ref(), |w, &p| w.usize(p));
            w.u64(s.block_until);
            w.bool(s.cover);
        });
    }

    pub fn restore(&mut self, r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<()> {
        let v = r.vec(|r| {
            Ok((
                r.usize()?,
                ShieldState {
                    dir: r.u8()? & 15,
                    point: r.opt(|r| r.f32_pair())?,
                    protege: r.opt(|r| r.usize())?,
                    block_until: r.u64()?,
                    cover: r.bool()?,
                },
            ))
        })?;
        self.raised = v.into_iter().collect();
        Ok(())
    }
}

/// FUN_0049f6c0 [bin] FUN_005fca90
pub fn walk_anim(face: (f32, f32), walk: (f32, f32)) -> u16 {
    use std::f32::consts::PI;
    let cross = walk.0 * face.1 - walk.1 * face.0;
    let dot = walk.0 * face.0 + walk.1 * face.1;
    let mut a = if cross == 0.0 {
        if dot <= 0.0 { PI } else { 0.0 }
    } else {
        cross.atan2(dot)
    };
    if a < 0.0 {
        a += 2.0 * PI;
    }
    if a < PI / 4.0 || a >= 7.0 * PI / 4.0 {
        SHIELD_WALK_FWD
    } else if a < 3.0 * PI / 4.0 {
        SHIELD_WALK_SIDE
    } else if a < 5.0 * PI / 4.0 {
        SHIELD_WALK_BACK
    } else {
        SHIELD_WALK_SIDE2
    }
}

/// FUN_0046dae0 [bin]
pub fn walk_speed(dist: f32) -> f32 {
    if dist < 25.0 {
        1.0
    } else if dist < 100.0 {
        1.5
    } else {
        2.0
    }
}

/// A bearer walking with the shield up this tick: facing dir, facing vector, speed factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShieldWalk {
    pub dir: u8,
    pub face: (f32, f32),
    pub speed: f32,
}

/// Ground-scale unit vector of facing `dir` (0 = up, clockwise).
fn facing_vec(dir: u8) -> (f32, f32) {
    let a = dir as f32 * std::f32::consts::TAU / 16.0;
    (a.sin(), -a.cos())
}

/// One tick of a shield-walking mover facing `face` (case 305 of 0x496510). Doors, ladders and
/// jumps are crossed with the plain [`Mover::step`].
pub fn step_mover(m: &mut Mover, obj: &crate::formats::rhs::RhsObject, table: &AnimTable, w: ShieldWalk) {
    if m.climb.transit.is_some()
        || m.climb.at_link.is_some()
        || m.climb.shaft.is_some()
        || !table.has(SHIELD_WALK_FWD)
        || !m.is_moving()
    {
        m.step(obj, table);
        return;
    }
    m.ticks += 1;
    m.climb.vis_change = None;
    let target = m.path[m.next].pos;
    let anim = walk_anim(w.face, (target.0 - m.pos.0, target.1 - m.pos.1));
    let anim = if table.has(anim) { anim } else { SHIELD_WALK_FWD };
    m.dir = w.dir & 15;
    if anim != m.anim {
        m.set_anim(anim, obj, table);
    }
    m.group = table.group(obj, m.anim, m.dir).unwrap_or(m.group);
    let Some(step) = m.frame_step(obj, false) else { return };
    if step == 0.0 {
        return;
    }
    m.advance(step * w.speed);
    if !m.is_moving() {
        m.path.clear();
        m.next = 0;
        m.go_idle(obj, table);
    }
}

impl Scene {
    pub fn shield_raised(&self, h: usize) -> bool {
        self.actions.shields.raised.contains_key(&h)
    }

    pub fn shield_protege(&self, h: usize) -> Option<usize> {
        self.actions.shields.raised.get(&h).and_then(|s| s.protege)
    }

    /// FUN_0049f6c0
    pub fn shield_dir(&self, h: usize) -> Option<u8> {
        self.shield_facing(h).map(|(d, _)| d)
    }

    /// FUN_0049f6c0
    fn shield_facing(&self, h: usize) -> Option<(u8, (f32, f32))> {
        let s = self.actions.shields.raised.get(&h)?;
        let me = self.feet_of(h);
        let toward = |b: (f32, f32), a: (f32, f32)| {
            let v = (b.0 - a.0, b.1 - a.1);
            (v.0.abs() + v.1.abs() >= 1.0).then(|| (dir_from_vector(v.0, v.1), v))
        };
        if let Some(p) = s.point
            && let Some(f) = toward(p, me)
        {
            return Some(f);
        }
        if let Some(p) = s.protege
            && let Some(f) = toward(me, self.feet_of(p))
        {
            return Some(f);
        }
        Some((s.dir, crate::anim::dir_vector(s.dir)))
    }

    /// FUN_0046dae0 [inf: `+0x98` default]
    pub fn shield_walkers(&self) -> HashMap<usize, ShieldWalk> {
        self.actions
            .shields
            .raised
            .iter()
            .filter(|&(&h, _)| !self.actions.heroes.get(&h).is_some_and(|x| x.busy()))
            .filter_map(|(&h, s)| {
                let (dir, face) = self.shield_facing(h)?;
                let speed = s.protege.map_or(1.0, |p| {
                    let (a, b) = (self.feet_of(h), self.feet_of(p));
                    walk_speed((a.0 - b.0).hypot(a.1 - b.1))
                });
                Some((h, ShieldWalk { dir, face, speed }))
            })
            .collect()
    }

    pub(super) fn can_shield(&self, h: usize) -> Result<(), &'static str> {
        let hero = self.standing_hero(h)?;
        if !hero
            .stats
            .as_ref()
            .is_some_and(|s| s.has_item(ITEM_SHIELD) || s.has_item(ITEM_SHIELD_A))
        {
            return Err("no such item");
        }
        if !AnimTable::new(self.sprites[h].object()).has(SHIELD_RAISE) {
            return Err("no such item");
        }
        if hero.carrying.is_some() {
            return Err("carrying a body");
        }
        Ok(())
    }

    /// FUN_004e0fb0
    pub(super) fn order_shield_at(&mut self, h: usize, at: (f32, f32)) -> Result<(), &'static str> {
        self.can_shield(h)?;
        let tick = self.actions.now;
        match crate::game::pick_hero(self, at, tick) {
            Some(v) if v == h => self.order_shield(h, None, None),
            Some(v) if !self.hero_down(v) => self.order_shield(h, None, Some(v)),
            _ => self.order_shield(h, Some(at), None),
        }
    }

    /// Shield order: no point and no protégé toggles (raise facing ahead / lower); otherwise raise
    /// (or re-aim a raised shield) toward `point`, or cover `protege`.
    pub fn order_shield(
        &mut self,
        h: usize,
        point: Option<(f32, f32)>,
        protege: Option<usize>,
    ) -> Result<(), &'static str> {
        self.can_shield(h)?;
        if protege == Some(h) {
            return Err("cannot cover oneself");
        }
        if let Some(p) = protege
            && !self.actions.heroes.contains_key(&p)
        {
            return Err("not a teammate");
        }
        if point.is_none() && protege.is_none() {
            if self.shield_raised(h) {
                self.lower_shield(h);
                return Ok(());
            }
        }
        let dir = sprite_dir(&self.sprites[h]);
        if self.shield_raised(h) {
            // 0x494920
            self.cancel_actions(&[h]);
            self.order_stop(&[h]);
            self.unlink_protege(h);
            let s = self.actions.shields.raised.get_mut(&h).unwrap();
            s.point = point;
            s.protege = protege;
            s.cover = false;
            return Ok(());
        }
        let mut steps = VecDeque::new();
        Self::stand_up(&mut steps, self.crouched(h));
        steps.push_back(Step::Play {
            anim: SHIELD_RAISE,
            face: None,
            effect: Effect::None,
        });
        // 0x499ac5 FUN_0049f6c0
        let face = point.map(|p| (p, self.feet_of(h))).or_else(|| protege.map(|v| (self.feet_of(h), self.feet_of(v))));
        let face = face
            .filter(|(b, a)| (b.0 - a.0).abs() + (b.1 - a.1).abs() >= 1.0)
            .map_or(dir, |(b, a)| dir_from_vector(b.0 - a.0, b.1 - a.1));
        self.order_stop(&[h]);
        if let Some(m) = self.sprites[h].motion.as_deref_mut() {
            m.dir = face;
        }
        self.start_steps(h, steps);
        self.actions.shields.raised.insert(
            h,
            ShieldState {
                dir: face,
                point,
                protege,
                block_until: 0,
                cover: false,
            },
        );
        Ok(())
    }

    /// 0x499c8d
    pub fn lower_shield(&mut self, h: usize) {
        if self.actions.shields.raised.remove(&h).is_none() {
            return;
        }
        self.start_steps(
            h,
            VecDeque::from([Step::Play {
                anim: SHIELD_LOWER,
                face: None,
                effect: Effect::None,
            }]),
        );
    }

    /// Put hero `h`'s shield away without the lowering anim: another pose (a walk, an item anim, a
    /// crouch) takes the stance over **[inf]**.
    pub fn drop_shield(&mut self, h: usize) {
        self.actions.shields.raised.remove(&h);
    }

    fn unlink_protege(&mut self, h: usize) {
        if let Some(s) = self.actions.shields.raised.get_mut(&h) {
            s.protege = None;
        }
    }

    /// 0x4128cd [bin]
    pub(super) fn shield_before_steps(&mut self, h: usize, steps: &mut VecDeque<Step>) {
        if self.actions.shields.raised.remove(&h).is_none() {
            return;
        }
        if AnimTable::new(self.sprites[h].object()).has(SHIELD_LOWER) {
            steps.push_front(Step::Play {
                anim: SHIELD_LOWER,
                face: None,
                effect: Effect::None,
            });
        }
    }

    pub(super) fn shield_idle(&self, h: usize) -> Option<u16> {
        (self.shield_raised(h) && AnimTable::new(self.sprites[h].object()).has(SHIELD_HOLD)).then_some(SHIELD_HOLD)
    }

    /// FUN_004b8890
    pub fn shield_block(&self, from: (f32, f32), to: (f32, f32), shooter: usize) -> Option<usize> {
        let v = (to.0 - from.0, (to.1 - from.1) * Y_STRETCH);
        let mut best: Option<(f32, usize)> = None;
        for &b in self.actions.shields.raised.keys() {
            if b == shooter || self.is_down(b) || self.sprites.get(b).is_none_or(|s| s.hidden) {
                continue;
            }
            let Some(dir) = self.shield_dir(b) else { continue };
            let f = facing_vec(dir);
            if f.0 * v.0 + f.1 * v.1 >= 0.0 {
                continue;
            }
            let Some((c, half_w)) = self.shield_wall(b, f) else { continue };
            let rel = ((from.0 - c.0), (from.1 - c.1) * Y_STRETCH);
            let (a0, a1) = (rel.0 * f.0 + rel.1 * f.1, v.0 * f.0 + v.1 * f.1);
            let (b0, b1) = (-rel.0 * f.1 + rel.1 * f.0, -v.0 * f.1 + v.1 * f.0);
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            for (p0, d, h) in [(a0, a1, SHIELD_WALL_DEPTH * 0.5), (b0, b1, half_w)] {
                if d.abs() < 1e-6 {
                    if p0.abs() > h {
                        lo = 1.0;
                        hi = 0.0;
                    }
                } else {
                    let (t0, t1) = ((-h - p0) / d, (h - p0) / d);
                    lo = lo.max(t0.min(t1));
                    hi = hi.min(t0.max(t1));
                }
            }
            if lo <= hi && best.is_none_or(|(bt, _)| lo < bt) {
                best = Some((lo, b));
            }
        }
        best.map(|(_, b)| b)
    }

    /// [bin]
    pub fn shield_wall(&self, b: usize, f: (f32, f32)) -> Option<((f32, f32), f32)> {
        let (origin, width) = match self.actions.heroes.get(&b) {
            Some(h) => {
                let will = h.stats.as_ref().is_some_and(|s| s.has_item(ITEM_SHIELD));
                (SHIELD_ORIGIN_PC, if will { SHIELD_WIDTH_WILL } else { SHIELD_WIDTH_A })
            }
            // [eng]
            None => (SHIELD_ORIGIN_NPC, self.sword_of(b).map_or(SHIELD_WIDTH_WILL, |p| p.extra[3] as f32)),
        };
        if width <= 0.0 {
            return None;
        }
        let p = self.feet_of(b);
        let ahead = origin + SHIELD_WALL_AHEAD;
        Some(((p.0 + f.0 * ahead, p.1 + f.1 * ahead / Y_STRETCH), width * 0.5))
    }

    /// A projectile struck bearer `b`'s shield: order 172 unless it is current (element 0x6c).
    pub(super) fn shield_struck(&mut self, b: usize) {
        let now = self.actions.now;
        let Some(s) = self.actions.shields.raised.get(&b) else { return };
        if s.block_until > now
            || self.actions.heroes.get(&b).is_some_and(|x| x.busy())
            || self.actions.npcs.get(&b).is_some_and(|n| n.running.is_some())
            || self.sprites[b].motion.as_deref().is_some_and(|m| m.is_moving())
        {
            return;
        }
        let Some(dir) = self.shield_dir(b) else { return };
        if !AnimTable::new(self.sprites[b].object()).has(SHIELD_BLOCK) {
            return;
        }
        let len = self.play(b, SHIELD_BLOCK, dir, true);
        self.actions.shields.raised.get_mut(&b).unwrap().block_until = now + len.max(1);
    }

    /// Per tick: drop shields of downed heroes, hold the stance facing the point / away from the
    /// protégé, and escort the protégé (element 0x15).
    pub(super) fn step_shields(&mut self, tick: u64) {
        let bearers: Vec<usize> = self.actions.shields.raised.keys().copied().collect();
        for b in bearers {
            let npc = !self.actions.heroes.contains_key(&b);
            let gone = (npc && !self.actions.npcs.contains_key(&b))
                || self.is_down(b)
                || self.hero_netted(b)
                || self.legup_of(b).is_some();
            if gone {
                self.actions.shields.raised.remove(&b);
                continue;
            }
            if let Some(p) = self.shield_protege(b)
                && (!(self.actions.heroes.contains_key(&p) || self.actions.npcs.contains_key(&p)) || self.is_down(p)
                    || (self.sprites[p].hidden && !self.inside_building(p)))
            {
                self.unlink_protege(b);
            }
            if self.actions.heroes.get(&b).is_some_and(|x| x.busy()) {
                continue;
            }
            let st = self.actions.shields.raised[&b];
            if npc {
                // A soldier's own stance: 171 once the raise / block is over, unless the AI plays
                // something else (a walk, a strike).
                let a = self.sprites[b].anim;
                let idle = [anim::ids::IDLE_REST, anim::ids::STAND, SHIELD_RAISE, SHIELD_BLOCK].contains(&a);
                let moving = self.sprites[b].motion.as_deref().is_some_and(|m| m.is_moving());
                if st.block_until <= tick && idle && !moving && let Some(dir) = self.shield_dir(b) {
                    self.play(b, SHIELD_HOLD, dir, true);
                }
                continue;
            }
            let moving = self.sprites[b].motion.as_deref().is_some_and(|m| m.is_moving());
            if let Some(p) = st.protege
                && !st.cover
            {
                self.escort(b, p, st.point, moving, tick);
            }
            let moving = self.sprites[b].motion.as_deref().is_some_and(|m| m.is_moving());
            if moving || st.block_until > tick {
                continue;
            }
            let Some(dir) = self.shield_dir(b) else { continue };
            if self.shield_idle(b).is_none() {
                continue;
            }
            let s = &self.sprites[b];
            if s.anim != SHIELD_HOLD || sprite_dir(s) != dir {
                self.play(b, SHIELD_HOLD, dir, true);
            }
        }
    }

    /// Flight step of projectile `i` at `tick` (`FUN_004b82e0`): the segment flown since the last tick meets a
    /// raised shield's front (`FUN_004b8890`) [bin]. Either way the impact sound plays (`FUN_004b8860`) and the
    /// bearer gets element 0x6c (172) unless 172 is current. A spent arrow (vfunc `+0x8c`, `+0x161`) is never
    /// tested.
    /// FUN_004a6a70 FUN_004a6b80
    pub(super) fn shield_flight_step(&mut self, i: usize, tick: u64) -> FlightBlock {
        let p = self.actions.projectiles[i];
        if p.landed.is_some() || self.actions.shields.raised.is_empty() {
            return FlightBlock::None;
        }
        let prev = Self::arrow_at(&p, tick.saturating_sub(1).max(p.start));
        let cur = Self::arrow_at(&p, tick.max(p.start));
        // [eng]
        let lift = match p.flight {
            Some(_) if self.actions.npcs.contains_key(&p.target) || self.actions.heroes.contains_key(&p.target) => self.foot3(p.target).2,
            Some(_) => p.to.2,
            None => 0.0,
        };
        let (prev, cur) = ((prev.0, prev.1 - lift), (cur.0, cur.1 - lift));
        let Some(b) = self.shield_block(prev, cur, p.shooter) else {
            return FlightBlock::None;
        };
        let at = self.feet_of(b);
        if p.kind != Missile::Arrow {
            self.shield_struck(b);
            return FlightBlock::Deflected;
        }
        self.actions.push(ActionEvent::ArrowLanded { tick, pos: at, hit: None });
        let q = &mut self.actions.projectiles[i];
        (q.to.0, q.to.1) = at;
        q.landed = Some(tick);
        if q.flight.take().is_some() {
            q.to.2 = 30.0;
            q.ticks = 1;
        }
        let q = *q;
        self.place_arrow(&q, tick);
        self.shield_struck(b);
        FlightBlock::Stuck
    }

    /// FUN_00472070 [bin]
    pub fn npc_raise_shield(&mut self, n: usize, point: (f32, f32)) -> Result<(), &'static str> {
        if !self.actions.npcs.contains_key(&n) || self.is_down(n) {
            return Err("not a standing soldier");
        }
        if !AnimTable::new(self.sprites[n].object()).has(SHIELD_RAISE) {
            return Err("no shield");
        }
        let me = self.feet_of(n);
        let dir = if (point.0 - me.0).abs() + (point.1 - me.1).abs() >= 1.0 {
            dir_from_vector(point.0 - me.0, point.1 - me.1)
        } else {
            sprite_dir(&self.sprites[n])
        };
        if let Some(s) = self.actions.shields.raised.get_mut(&n) {
            s.point = Some(point);
            return Ok(());
        }
        let len = self.play(n, SHIELD_RAISE, dir, true);
        let until = self.actions.now + len.max(1);
        self.actions.shields.raised.insert(n, ShieldState { dir, point: Some(point), protege: None, block_until: until, cover: false });
        Ok(())
    }

    /// [bin]
    pub fn npc_lower_shield(&mut self, n: usize) {
        if self.actions.npcs.contains_key(&n) && self.actions.shields.raised.remove(&n).is_some() && !self.is_down(n) {
            let dir = sprite_dir(&self.sprites[n]);
            self.play(n, SHIELD_LOWER, dir, true);
        }
    }

    fn escort(&mut self, b: usize, p: usize, point: Option<(f32, f32)>, moving: bool, tick: u64) {
        let (me, pp) = (self.feet_of(b), self.feet_of(p));
        let unit = |a: (f32, f32), z: (f32, f32)| {
            let g = (z.0 - a.0, (z.1 - a.1) * Y_STRETCH);
            let l = g.0.hypot(g.1);
            (l >= 1.0).then(|| (g.0 / l, g.1 / l / Y_STRETCH))
        };
        let spot = match point {
            Some(pt) => unit(pp, pt).map(|u| (pp.0 + u.0 * COVER_DIST, pp.1 + u.1 * COVER_DIST)),
            None if ground_dist(me, pp) > ESCORT_DIST + 10.0 => {
                unit(pp, me).map(|u| (pp.0 + u.0 * ESCORT_DIST, pp.1 + u.1 * ESCORT_DIST))
            }
            None => None,
        };
        let Some(spot) = spot else { return };
        if ground_dist(me, spot) <= 10.0 {
            return;
        }
        let goal = self.sprites[b].motion.as_deref().and_then(|m| m.path.last()).map(|q| q.pos);
        let stale = goal.is_none_or(|g| ground_dist(g, spot) > 24.0);
        if (!moving || (stale && tick % 8 == 0)) && stale {
            self.order_move(&[b], spot, false);
        }
    }
}

#[cfg(test)]
mod tests {
    //! Shield tests on the shipped data (skipped when `game/` is missing).
    use super::super::tests::{MISSION, hero, place_near, run};
    use super::*;
    use crate::gamedata::test_game_data;

    fn scene() -> Option<Scene> {
        let gd = test_game_data()?;
        let mut s = Scene::load(&gd, MISSION).unwrap();
        s.ai.enabled = false;
        Some(s)
    }

    fn archer(s: &Scene) -> Option<usize> {
        let mut v: Vec<usize> = s
            .actions
            .npcs
            .keys()
            .copied()
            .filter(|&i| {
                let sp = &s.sprites[i];
                let t = AnimTable::new(sp.object());
                !sp.hidden
                    && !s.actions.npcs[&i].is_civilian
                    && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
                    && [ids::BOW_DRAW, ids::BOW_SHOOT, ids::BOW_PUT_AWAY].iter().all(|&a| t.has(a))
            })
            .collect();
        v.sort_unstable();
        v.first().copied()
    }

    fn feet_dir(s: &Scene, from: usize, to: (f32, f32)) -> u8 {
        let a = s.feet_of(from);
        dir_from_vector(to.0 - a.0, to.1 - a.1)
    }

    #[test]
    fn will_slot_raises_and_lowers_the_shield() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        assert!(
            (0..3).any(|k| s.slot_order(w, k) == Some(Order::Shield)),
            "Will's item 7 maps to the shield order"
        );
        assert!(s.can_order(w, Order::Shield, usize::MAX).is_ok());
        let r = hero(&s, "RobinHood");
        assert_eq!(s.can_order(r, Order::Shield, usize::MAX), Err("no such item"));
        let p = s.feet_of(w);
        let point = (p.0 + 200.0, p.1);
        s.order_at(w, Order::Shield, point).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 40, &[w], &mut seen);
        assert!(s.shield_raised(w));
        assert!(seen[0].contains(&SHIELD_RAISE), "anims {:?}", seen[0]);
        assert_eq!(s.sprites[w].anim, SHIELD_HOLD, "anims {:?}", seen[0]);
        assert_eq!(sprite_dir(&s.sprites[w]), feet_dir(&s, w, point), "faces the clicked point");
        s.order_action(w, Order::Shield, w).unwrap();
        run(&mut s, &mut t, 40, &[w], &mut seen);
        assert!(!s.shield_raised(w));
        assert!(seen[0].contains(&SHIELD_LOWER), "anims {:?}", seen[0]);
        assert_ne!(s.sprites[w].anim, SHIELD_HOLD);
    }

    #[test]
    fn another_order_lowers_the_shield_first() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 - 100.0, p.1)), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 40, &[w], &mut seen);
        assert!(s.shield_raised(w));
        s.order_crouch(w, true).unwrap();
        run(&mut s, &mut t, 60, &[w], &mut seen);
        assert!(!s.shield_raised(w));
        let lower = seen[0].iter().position(|&a| a == SHIELD_LOWER).expect("lowered");
        let crouch = seen[0].iter().position(|&a| a == ids::CROUCH_DOWN).expect("crouched");
        assert!(lower < crouch, "anims {:?}", seen[0]);
    }

    #[test]
    fn shield_blocks_arrows_from_the_front_only() {
        let Some(mut s) = scene() else { return };
        let a = archer(&s).expect("an archer in H02");
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        place_near(&mut s, w, a, 160.0);
        let health = s.actions.heroes[&w].health;
        s.order_shield(w, Some(s.feet_of(a)), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![], vec![]]);
        run(&mut s, &mut t, 30, &[w, a], &mut seen);
        assert!(s.npc_shoot(a, w), "archer shoots");
        run(&mut s, &mut t, 150, &[w, a], &mut seen);
        assert!(seen[1].contains(&ids::BOW_SHOOT), "archer anims {:?}", seen[1]);
        assert_eq!(s.actions.heroes[&w].health, health, "blocked from the front");
        assert!(seen[0].contains(&SHIELD_BLOCK), "will anims {:?}", seen[0]);
        assert!(s.shield_raised(w));

        place_near(&mut s, r, a, 190.0);
        let rh = s.actions.heroes[&r].health;
        run(&mut s, &mut t, 30, &[w, a], &mut seen);
        assert!(s.npc_shoot(a, r));
        run(&mut s, &mut t, 150, &[w, a], &mut seen);
        assert_eq!(s.actions.heroes[&r].health, rh, "covered behind the shield");

        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 + 200.0, p.1)), None).unwrap();
        run(&mut s, &mut t, 30, &[w, a], &mut seen);
        assert!(s.npc_shoot(a, w));
        run(&mut s, &mut t, 150, &[w, a], &mut seen);
        assert!(s.actions.heroes[&w].health < health, "hit from behind");
    }

    #[test]
    fn block_check_geometry() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 + 100.0, p.1)), None).unwrap();
        assert_eq!(s.shield_block((p.0 + 200.0, p.1), (p.0 - 50.0, p.1), usize::MAX), Some(w));
        assert_eq!(s.shield_block((p.0 + 200.0, p.1 + 40.0), (p.0 - 50.0, p.1 + 40.0), usize::MAX), None);
        assert_eq!(s.shield_block((p.0 - 200.0, p.1), (p.0 + 50.0, p.1), usize::MAX), None);
        // The bearer's own projectiles are never stopped.
        assert_eq!(s.shield_block((p.0 + 200.0, p.1), (p.0 - 50.0, p.1), w), None);
    }

    #[test]
    fn walking_with_the_shield_keeps_facing() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let p = s.feet_of(w);
        let point = (p.0 + 400.0, p.1);
        s.order_shield(w, Some(point), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 30, &[w], &mut seen);
        let face = sprite_dir(&s.sprites[w]);
        let n = s.order_move(&[w], (p.0 - 80.0, p.1), false);
        assert!(n > 0, "Will can walk there");
        let mut walked = false;
        for _ in 0..200 {
            run(&mut s, &mut t, 1, &[w], &mut seen);
            if s.sprites[w].motion.as_deref().is_some_and(|m| m.is_moving()) {
                walked = true;
                let d = sprite_dir(&s.sprites[w]) as i32;
                assert!((d - face as i32).rem_euclid(16) <= 1 || (face as i32 - d).rem_euclid(16) <= 1);
            }
        }
        assert!(walked);
        assert!(s.shield_raised(w));
        assert!(
            seen[0].iter().any(|a| (SHIELD_WALK_FWD..=SHIELD_WALK_SIDE2).contains(a)),
            "anims {:?}",
            seen[0]
        );
        assert!(!seen[0].contains(&crate::anim::ids::WALK), "anims {:?}", seen[0]);
        assert_eq!(s.sprites[w].anim, SHIELD_HOLD);
    }

    /// FUN_0049f6c0
    #[test]
    fn shield_walk_side_follows_the_decoded_angle() {
        let east = (1.0, 0.0);
        assert_eq!(walk_anim(east, (5.0, 0.0)), SHIELD_WALK_FWD);
        assert_eq!(walk_anim(east, (-5.0, 0.0)), SHIELD_WALK_BACK);
        assert_eq!(walk_anim(east, (0.0, -5.0)), SHIELD_WALK_SIDE);
        assert_eq!(walk_anim(east, (0.0, 5.0)), SHIELD_WALK_SIDE2);
        assert_eq!(walk_anim(east, (1.0, -1.0)), SHIELD_WALK_SIDE);
        assert_eq!(walk_anim(east, (1.0, 1.0)), SHIELD_WALK_FWD);
        assert_eq!(walk_anim(east, (2.0, -1.0)), SHIELD_WALK_FWD);
        // FUN_0046dae0
        assert_eq!(walk_speed(24.9), 1.0);
        assert_eq!(walk_speed(25.0), 1.5);
        assert_eq!(walk_speed(99.9), 1.5);
        assert_eq!(walk_speed(100.0), 2.0);
    }

    #[test]
    fn shield_stops_escorting_a_removed_teammate() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        s.order_shield(w, None, Some(r)).unwrap();
        s.step(1);
        assert_eq!(s.shield_protege(w), Some(r));
        s.sprites[r].hidden = true;
        s.script_absent.insert(r);
        s.step(2);
        assert_eq!(s.shield_protege(w), None);
        assert!(s.shield_raised(w));
    }

    #[test]
    fn protege_is_escorted_and_shield_state_round_trips() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        s.order_shield(w, None, Some(r)).unwrap();
        assert_eq!(s.shield_protege(w), Some(r));
        let mut out = crate::save::codec::BinWriter::default();
        s.actions.shields.serialize(&mut out);
        let bytes = out.into_bytes();
        let mut back = Shields::default();
        back.restore(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
        assert_eq!(back, s.actions.shields);
        let rp = s.feet_of(r);
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 30, &[w], &mut seen);
        assert!(s.order_move(&[r], (rp.0 + 250.0, rp.1), false) > 0);
        let before = ground_dist(s.feet_of(w), s.feet_of(r));
        run(&mut s, &mut t, 400, &[w], &mut seen);
        let after = ground_dist(s.feet_of(w), s.feet_of(r));
        assert!(after <= ESCORT_DIST + 25.0 || after < before, "before {before} after {after}");
        assert!(s.shield_raised(w));
    }

    fn fly(s: &mut Scene, kind: Missile, shooter: usize, from: (f32, f32), to: (f32, f32), ticks: u64) {
        let p = Projectile {
            kind,
            sprite: usize::MAX,
            shooter,
            target: usize::MAX,
            from: (from.0, from.1, 40.0),
            to: (to.0, to.1, 30.0),
            start: s.actions.now,
            ticks,
            peak: 0.001,
            flight: None,
            landed: None,
            beggar_ignored: false,
            origin: ((from.0, from.1), 0),
        };
        s.actions.projectiles.push(p);
    }

    /// FUN_004b82e0
    #[test]
    fn arrow_sticks_in_the_shield_mid_flight() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 + 200.0, p.1)), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 30, &[w], &mut seen);
        s.drain_action_events();
        fly(&mut s, Missile::Arrow, r, (p.0 + 300.0, p.1), (p.0 - 300.0, p.1), 40);
        let start = s.actions.now;
        let mut stuck = None;
        for _ in 0..40 {
            run(&mut s, &mut t, 1, &[w], &mut seen);
            if let Some(q) = s.actions.projectiles.iter().find(|q| q.kind == Missile::Arrow && q.start == start) {
                if q.landed.is_some() && stuck.is_none() {
                    stuck = Some((s.actions.now - start, (q.to.0, q.to.1)));
                }
            }
        }
        let (dt, at) = stuck.expect("the arrow stuck");
        assert!((18..=22).contains(&dt), "stuck after {dt} of 40 ticks (half way)");
        assert_eq!(at, s.feet_of(w));
        assert!(seen[0].contains(&SHIELD_BLOCK), "{:?}", seen[0]);
        let ev = s.drain_action_events();
        assert!(ev.iter().any(|e| matches!(e, ActionEvent::ArrowLanded { hit: None, .. })));
    }

    #[test]
    fn thrown_missiles_fly_past_the_shield() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 + 200.0, p.1)), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 30, &[w], &mut seen);
        fly(&mut s, Missile::Apple, r, (p.0 + 100.0, p.1), (p.0 - 100.0, p.1), 20);
        run(&mut s, &mut t, 12, &[w], &mut seen);
        assert!(seen[0].contains(&SHIELD_BLOCK), "{:?}", seen[0]);
        assert!(s.actions.projectiles.iter().any(|q| q.kind == Missile::Apple), "still flying");
    }

    #[test]
    fn soldier_shield_blocks_arrows() {
        let Some(mut s) = scene() else { return };
        s.ai.prisms.clear(); // no walls in the way
        s.ai.area_prism.clear();
        let r = hero(&s, "RobinHood");
        let mut v: Vec<usize> = s.actions.npcs.keys().copied().filter(|&i| AnimTable::new(s.sprites[i].object()).has(SHIELD_RAISE) && !s.sprites[i].hidden).collect();
        v.sort_unstable();
        let &g = v.first().expect("a shield soldier in H02");
        let p = s.feet_of(g);
        s.npc_raise_shield(g, (p.0 + 100.0, p.1)).unwrap();
        assert!(s.shield_raised(g));
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 20, &[g], &mut seen);
        assert!(seen[0].contains(&SHIELD_RAISE), "{:?}", seen[0]);
        assert_eq!(s.sprites[g].anim, SHIELD_HOLD, "{:?}", seen[0]);
        fly(&mut s, Missile::Arrow, r, (p.0 + 200.0, p.1), (p.0 - 50.0, p.1), 20);
        run(&mut s, &mut t, 25, &[g], &mut seen);
        let q = s.actions.projectiles.iter().find(|q| q.kind == Missile::Arrow && q.target == usize::MAX).unwrap();
        assert_eq!((q.to.0, q.to.1), s.feet_of(g), "stuck in the soldier's shield");
        s.npc_lower_shield(g);
        assert!(!s.shield_raised(g));
        assert_eq!(s.sprites[g].anim, SHIELD_LOWER);
    }

    /// `FUN_004b82e0`: an apple does not hit a soldier in the step it strikes his shield (no `EVENT-APPLE` mark); the same throw without the shield does.
    #[test]
    fn missile_landing_on_the_bearer_in_the_blocking_step_misses_him() {
        let Some(mut s) = scene() else { return };
        s.ai.prisms.clear(); // no walls in the way
        s.ai.area_prism.clear();
        let r = hero(&s, "RobinHood");
        let mut v: Vec<usize> = s.actions.npcs.keys().copied().filter(|&i| AnimTable::new(s.sprites[i].object()).has(SHIELD_RAISE) && !s.sprites[i].hidden).collect();
        v.sort_unstable();
        let &g = v.first().expect("a shield soldier in H02");
        let p = s.feet_of(g);
        let throw = |s: &mut Scene| {
            let w = s.foot3(g);
            let path = s.missile_path(Missile::Apple, (w.0 + 100.0, w.1, w.2 + 25.0), (w.0, w.1, w.2 + 45.0), (0.0, 0.0));
            s.launch_flight(r, Missile::Apple, g, path);
        };
        s.npc_raise_shield(g, (p.0 + 100.0, p.1)).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 20, &[g], &mut seen);
        throw(&mut s);
        seen[0].clear();
        for _ in 0..30 {
            run(&mut s, &mut t, 1, &[g], &mut seen);
            if seen[0].contains(&SHIELD_BLOCK) {
                break;
            }
        }
        assert!(seen[0].contains(&SHIELD_BLOCK), "the shield took it: {:?}", seen[0]);
        assert!(s.actions.npcs[&g].apple_until <= s.actions.now, "not hit in the step that strikes the shield");
        s.actions.projectiles.clear();
        s.npc_lower_shield(g);
        run(&mut s, &mut t, 20, &[g], &mut seen);
        throw(&mut s);
        run(&mut s, &mut t, 30, &[g], &mut seen);
        assert!(s.actions.npcs[&g].apple_until > s.actions.now, "hit without the shield");
    }

    #[test]
    fn restore_cover_without_escort() {
        let mut shields = Shields::default();
        shields.raised.insert(1, ShieldState {
            dir: 0, point: None, protege: Some(2), block_until: 0, cover: true,
        });
        let mut out = crate::save::codec::BinWriter::default();
        shields.serialize(&mut out);
        let bytes = out.into_bytes();
        let mut back = Shields::default();
        back.restore(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
        assert_eq!(back, shields);
        assert!(back.raised[&1].cover);
    }
}
