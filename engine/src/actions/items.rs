//! Hero items beyond the plain throws: the net (17), the wasps' nest (19), the ale (12) and the
//! strangle (8), the thrown-missile sprites and the purse's scattered coins (round 15).
//!
//! Missiles fly along the arc of the trajectory solver `FUN_004b4260` and are drawn with their
//! `ACCESSORIES_*.rhs` objects (anim 196 in flight, 197 lying, 195 standing) [bin + data].

use super::*;
use crate::save::codec::{BinReader, BinWriter};

/// Apple mark (`FUN_004a5810(1)`: a 1500-tick timer at soldier `+0xa3c`) [bin].
pub const APPLE_MARK_TICKS: u64 = 1500;
/// Net capture radius: 3D distance (y × 1.7434) under 40 from the end of the net's trajectory
/// (`FUN_004b0e50`) [bin]. Game.exe starts the catch when the falling net is within 60 of that height,
/// the engine at the landing tick [eng].
pub const NET_RADIUS: f32 = 40.0;
/// Hearing radius of the wriggle: noise type 8 (`FUN_0048cc20` table) = 200 [bin].
pub const NET_WRIGGLE_NOISE: f32 = 200.0;
/// Odds of the wriggle (order 0x85) on each pass of the netted loop: `rand() % 31 == 0` [bin].
pub const WRIGGLE_ODDS: u32 = 31;
/// Elements 0x55 a soldier plays before he takes the net off a comrade (`0x4279ab..0x427ac6`) [bin].
pub const NET_TUGS: usize = 4;
/// Ticks a net taken off its victims stays drawn (anim 223) before it is gone: the countdown
/// `+0x14c` = 8 of order 169 (`0x4784f6`, `0x478541`) [bin].
pub const NET_TAKEN_TICKS: u64 = 8;
/// `ZORG` bonus kinds of a net and an ale that lie on the map and can be picked up again.
const NET_BONUS: u16 = 6;
const ALE_BONUS: u16 = 3;

/// Wasps spawned by a landing nest (`FUN_004be0e0`: 20 × `FUN_004bc540`) [bin].
pub const WASP_COUNT: usize = 20;
/// Target search radius, and ×3 for an apple-marked soldier (`FUN_004bcad0`) [bin].
pub const WASP_REACH: f32 = 50.0;
pub const WASP_REACH_MARKED: f32 = 150.0;
/// A target further than this is dropped (`FUN_004bcba0`) [bin].
pub const WASP_KEEP: f32 = 70.0;
pub const WASP_KEEP_MARKED: f32 = 210.0;
/// Within this the wasp lands on its target and waits `rand() % 60 + 1` ticks, then stings [bin].
pub const WASP_LAND: f32 = 10.0;
/// Flight speed: the heading is always rescaled to length 5 (`FUN_004bc660`, `[0x67748c] = 5.0`) and
/// added to the position every tick (`0x4bcec0`) [bin]. Wasps have no lifetime: they die only by
/// stinging (`0x4bcec0`) or after 10 blocked headings in a row (`0x4bcaa2`) [bin].
pub const WASP_SPEED: f32 = 5.0;
/// An idle wasp further than this from its nest is pulled back (`[0x677484] = 50.0`) [bin].
pub const WASP_HOVER: f32 = 50.0;
/// Pull toward the nest added to the random heading: `(nest − wasp) × 0.08` (`[0x678a9c]`) [bin].
pub const WASP_PULL: f32 = 0.08;
/// Within this height of the nest the random heading never points down (`|Δz| < 0x14`) [bin].
pub const WASP_CLIMB: f32 = 20.0;
/// Random heading components: `rand() % 11 − 6` (`0x4bc6c3..0x4bc71b`) [bin].
const WASP_JITTER: u32 = 11;
/// Fallback flailing orders (0xa6) queued per sting when profile `+0x42` is unavailable; real
/// soldiers read `Npc::wasp_stings` from `profile.cpf` section 4 `+0x42` (`0x4a29d9`), doubled when
/// apple-marked [bin].
pub const STING_FLAILS: u64 = 2;

/// Coins scattered by a landing purse (`FUN_004b9220`, 5 × `FUN_004a7e90`) [bin].
pub const COINS_PER_PURSE: usize = 5;
/// Pooled coin sprites reserved per hero with `ITEM_BEGGAR` (Stuteley's alms drops) **[inf]**.
pub const ALMS_COIN_POOL: usize = 32;
/// Money a soldier gets from one coin (case 0x7e: a coin gives 10) [bin].
pub const COIN_VALUE: i32 = 10;
/// Fallback drunkenness per ale when profile `+0x50` is unavailable; real soldiers read
/// `Npc::ale_drunk` from `profile.cpf` section 4 `+0x50` (`0x4a416a`), capped at 100 [bin].
pub const ALE_DRUNK: u8 = 50;
/// Fallback distance in front of the hero for an ale when the current group has no `point` **[eng]**;
/// Game.exe places it at the hero's position plus the current animation group's `point` minus the
/// canvas anchor (`0x49a214` → `FUN_00462730(hero, 1)` → `FUN_00462920` → `FUN_005bb520`: in-memory
/// group `+0x08` via `FUN_005bdd30(sprite+0x184)`) [bin]; the authored 241 / 248 points lie ~20 px
/// ahead (e.g. Tuck (±20, ±9)) [data].
pub const ALE_OFFSET: f32 = 25.0;

/// Health a clover leaves a hero with after a lethal blow (`0x49fa20`: vfunc `+0xd4(5)` →
/// `FUN_00482150` sets health) [bin].
pub const CLOVER_HEALTH: i32 = 5;
/// Health a clover-saved hero gets back at the end of the mission (`FUN_004a05a0`, called from the
/// mission tally `FUN_004e3260`: KO 0, health 0x32) [bin].
pub const CLOVER_RESTORED_HEALTH: i32 = 50;

/// Accessory anims (`ACCESSORIES_*.rhs`): 195 standing, 196 in flight (`0xc4`), 197 lying (`0xc5`).
pub const PROP_STAND: u16 = 195;
pub const PROP_FLY: u16 = 196;
pub const PROP_LYING: u16 = 197;
/// Net: 221 falling over the victims (44 ticks), 222 holding them (loop), 224 torn / failed.
pub const NET_FALL: u16 = 221;
pub const NET_HOLD: u16 = 222;
pub const NET_TORN: u16 = 224;
/// Being taken off the victims (order 169, `0x478487`) [bin].
pub const NET_TAKEN: u16 = 223;
/// The same for a torn net (`+0x1c4`, `0x478447`) [bin].
pub const NET_TORN_TAKEN: u16 = 226;
/// Torn net on the ground, after 224 (update `0x4b0d98`) [bin].
pub const NET_TORN_LIE: u16 = 225;
/// `ACCESSORIES_WaspSting` anim 190: one wasp.
pub const WASP_ANIM: u16 = 190;

/// Accessory sprite kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prop {
    Apple,
    Stone,
    Purse,
    Net,
    Nest,
    Coin,
    Ale,
    Wasp,
}

impl Prop {
    const ALL: [Prop; 8] = [
        Prop::Apple,
        Prop::Stone,
        Prop::Purse,
        Prop::Net,
        Prop::Nest,
        Prop::Coin,
        Prop::Ale,
        Prop::Wasp,
    ];

    pub fn stem(self) -> &'static str {
        match self {
            Prop::Apple => "ACCESSORIES_Apple",
            Prop::Stone => "ACCESSORIES_Stone",
            Prop::Purse => "ACCESSORIES_MoneyBag",
            Prop::Net => "ACCESSORIES_Net",
            Prop::Nest => "ACCESSORIES_Wasp",
            Prop::Coin => "ACCESSORIES_Coin",
            Prop::Ale => "ACCESSORIES_Ale",
            Prop::Wasp => "ACCESSORIES_WaspSting",
        }
    }

    fn tag(self) -> u8 {
        Prop::ALL.iter().position(|&p| p == self).unwrap() as u8
    }

    fn from_tag(t: u8) -> anyhow::Result<Prop> {
        Prop::ALL
            .get(t as usize)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("unknown Prop tag {t}"))
    }
}

/// Sprite kind of a missile (arrows use the arrow pool).
pub fn missile_prop(kind: Missile) -> Prop {
    match kind {
        Missile::Arrow | Missile::Apple => Prop::Apple,
        Missile::Stone => Prop::Stone,
        Missile::Purse => Prop::Purse,
        Missile::Net => Prop::Net,
        Missile::Nest => Prop::Nest,
        Missile::Coin => Prop::Coin,
    }
}

/// `FUN_004b4260` with `steps == 0`: the smallest n with Σ_{k=1..n} k·g·16.02 ≥ height, steps = 2n [bin].
pub fn solver_steps(height: f32, gravity: f32) -> u64 {
    let mut sum = 0.0;
    let mut n = 0u64;
    while sum < height && n < 1000 {
        n += 1;
        sum += n as f32 * gravity * 16.02;
    }
    2 * n.max(1)
}

/// Ticks per trajectory node in `FUN_004b44b0` (`0x4b52b2`: `[node + 0xc] = 4`) / `0x4b82e0` [bin].
pub const SEGMENT_TICKS: u64 = 4;

/// Trajectory solver input of a thrown missile (`FUN_004b4260`): `(steps, gravity)`. Height and
/// gravity per thrower [bin]: apple 15 / 0.8, purse 15 / 0.2, net 30 / 0.6, nest 50 / 0.5, coin
/// 3 / 0.1, catapult stone 0.001 / 0.1 in a single step (`steps = 1` at `0x49efbd`, special case
/// `0x4b42c4`); the others take one step more than the solver's count.
pub fn flight(kind: Missile) -> (u64, f32) {
    let (h, g) = match kind {
        Missile::Arrow | Missile::Stone => return (1, 0.1),
        Missile::Apple => (15.0, 0.8),
        Missile::Purse => (15.0, 0.2),
        Missile::Net => (30.0, 0.6),
        Missile::Nest => (50.0, 0.5),
        Missile::Coin => (3.0, 0.1),
    };
    (solver_steps(h, g) + 1, g)
}

/// 3D distance between two wasp-space points (map x / y + height), y stretched to ground pixels.
fn wasp_dist(a: (f32, f32, f32), b: (f32, f32, f32)) -> f32 {
    let (dx, dy, dz) = (b.0 - a.0, (b.1 - a.1) * Y_STRETCH, b.2 - a.2);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Map offset of `r` ground pixels toward facing `dir` (inverse of `dir_from_vector`).
pub fn dir_offset(dir: u8, r: f32) -> (f32, f32) {
    let a = (dir & 15) as f32 * std::f32::consts::TAU / 16.0;
    (r * a.sin(), -r * a.cos() * anim::ISO_Y)
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetItem {
    pub sprite: usize,
    pub pos: (f32, f32),
    pub victims: Vec<usize>,
    /// Landing tick.
    pub since: u64,
    /// Cleared (hidden) at this tick: taken off its victims. Empty and torn nets stay.
    pub gone_at: Option<u64>,
    /// Who is taking it (`gone_at` set): a hero gets it back.
    pub taker: Option<usize>,
    /// Its way to him, map pixels per tick (`+0x6c`).
    pub slide: (f32, f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wasp {
    pub sprite: usize,
    /// World point (map x, ground y, height).
    pub pos: (f32, f32, f32),
    /// Heading per tick (map x, y, height), recomputed at each retarget (`+0x16c`, save v19) [bin].
    pub vel: (f32, f32, f32),
    /// Its nest's world point.
    pub nest: (f32, f32, f32),
    pub target: Option<usize>,
    pub retarget_at: u64,
    /// Sitting on its target until this tick, then stings.
    pub landed: Option<u64>,
    pub born: u64,
    pub shooter: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Nest {
    pub sprite: usize,
    /// World point.
    pub pos: (f32, f32, f32),
}

/// A placed ale (object type 3, `FUN_004a5fe0`) or a scattered coin (type 8, `FUN_004a7e90`).
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub sprite: usize,
    pub pos: (f32, f32),
    /// Coin `+0xfc` flag (`FUN_004a06e0` / `0x48eb6d`): when set, `0x489b30` returns sight value 0
    /// so guards ignore the beggar's coins [bin].
    pub beggar_ignored: bool,
}

/// Item state of a scene (`Actions::items`).
#[derive(Debug, Clone, Default)]
pub struct Items {
    /// Accessory sprites appended to `Scene::sprites` at load; hidden = free.
    pub pool: Vec<(Prop, usize)>,
    pub nets: Vec<NetItem>,
    pub wasps: Vec<Wasp>,
    pub nests: Vec<Nest>,
    pub ales: Vec<Placed>,
    pub coins: Vec<Placed>,
}

/// What an AI soldier can notice among the placed items (`EVENT-SEESOBJECT`, kind 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeenItem {
    Ale,
    Coin,
}

/// Pool sprites for the items the heroes carry (the renderer sizes its tables at load).
pub fn attach(scene: &mut Scene, gd: &GameData, a: &mut Actions) {
    let mut want = [0usize; 8];
    for x in a.heroes.values() {
        let Some(st) = x.stats.as_ref() else { continue };
        for (slot, &item) in st.slots.iter().enumerate() {
            let charges = x.ammo.get(slot).copied().unwrap_or(0) as usize;
            let n = charges.max(1);
            let mut add = |p: Prop, k: usize| want[p.tag() as usize] += k;
            match item {
                ITEM_APPLE => add(Prop::Apple, n),
                ITEM_CATAPULT => add(Prop::Stone, charges.clamp(1, 4)),
                ITEM_PURSE => {
                    add(Prop::Purse, n);
                    add(Prop::Coin, n * COINS_PER_PURSE);
                }
                ITEM_NET => add(Prop::Net, n),
                ITEM_WASPS => {
                    add(Prop::Nest, n);
                    add(Prop::Wasp, n * WASP_COUNT);
                }
                ITEM_ALE => add(Prop::Ale, n),
                disguise::ITEM_BEGGAR => add(Prop::Coin, ALMS_COIN_POOL),
                _ => {}
            }
        }
    }
    if want.iter().all(|&n| n == 0) {
        return;
    }
    // Nets, ales and empty nests stay on the map, so charges found during the mission need their own
    // sprites [eng].
    for b in &scene.world.bonuses.bonuses {
        if let Some(crate::world::BonusEffect::AddItem { item_id, amount }) = crate::world::bonus_effect(b.kind, b.value) {
            let p = match item_id {
                ITEM_NET => Prop::Net,
                ITEM_ALE => Prop::Ale,
                ITEM_WASPS => Prop::Nest,
                _ => continue,
            };
            let n = &mut want[p.tag() as usize];
            if *n > 0 {
                *n += usize::from(amount);
            }
        }
    }
    let Some(template) = scene
        .sprites
        .iter()
        .find(|s| s.kind == SpriteKind::Actor || s.kind == SpriteKind::Hero)
        .cloned()
    else {
        return;
    };
    for p in Prop::ALL {
        let n = want[p.tag() as usize];
        if n == 0 {
            continue;
        }
        let rhs = gd
            .character_path(p.stem())
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|d| Rhs::parse(&d).ok());
        let Some(rhs) = rhs.map(Rc::new) else {
            scene
                .warnings
                .push(format!("{}.rhs not loaded: not drawn", p.stem()));
            continue;
        };
        if rhs.objects.is_empty() {
            continue;
        }
        let obj = &rhs.objects[0];
        let t = AnimTable::new(obj);
        let (anim, gi) = [PROP_STAND, PROP_FLY, PROP_LYING, WASP_ANIM]
            .iter()
            .find_map(|&an| t.group(obj, an, 0).map(|g| (an, g)))
            .unwrap_or((obj.groups.first().map_or(0, |g| g.anim_id), 0));
        for _ in 0..n {
            a.items.pool.push((p, scene.sprites.len()));
            scene.sprites.push(Sprite {
                kind: SpriteKind::Target,
                label: p.stem().into(),
                rhs: rhs.clone(),
                object: 0,
                group: gi,
                anim,
                sort_y: i32::MAX,
                walk: None,
                hidden: true,
                anim_hold: false,
                motion: None,
                ..template.clone()
            });
        }
    }
}

impl Scene {
    fn item_rand(&mut self) -> u32 {
        let a = &mut self.actions;
        a.rng = a.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        (a.rng >> 16) & 0x7fff
    }

    /// A free pool sprite of `prop` (shown by the caller).
    pub(crate) fn take_prop(&mut self, prop: Prop) -> Option<usize> {
        let i = self
            .actions
            .items
            .pool
            .iter()
            .find(|&&(p, i)| p == prop && self.sprites.get(i).is_some_and(|s| s.hidden))
            .map(|&(_, i)| i)?;
        let s = self.sprites.get_mut(i)?;
        s.hidden = false;
        s.sort_y = i32::MIN;
        self.ai.forget_known(i);
        Some(i)
    }

    pub(crate) fn release_prop(&mut self, sprite: usize) {
        if self.actions.items.pool.iter().any(|&(_, i)| i == sprite)
            && let Some(s) = self.sprites.get_mut(sprite)
        {
            s.hidden = true;
            s.sort_y = i32::MAX;
        }
        self.ai.forget_known(sprite);
    }

    /// Show prop `sprite` playing `anim` (restarted when it changes, or when `restart`) at map
    /// point `pos` lifted by `z`; returns the anim length (0 if missing).
    pub(crate) fn show_prop(&mut self, sprite: usize, anim: u16, dir: u8, pos: (f32, f32), z: f32, restart: bool) -> u64 {
        let now = self.actions.now;
        let Some(s) = self.sprites.get_mut(sprite) else {
            return 0;
        };
        let Some(obj) = s.rhs.objects.get(s.object) else {
            return 0;
        };
        let t = AnimTable::new(obj);
        let Some(g) = t
            .group(obj, anim, dir)
            .or_else(|| t.group(obj, PROP_STAND, dir))
            .or_else(|| t.group(obj, PROP_STAND, 0))
        else {
            return 0;
        };
        let len = anim::group_ticks(&obj.groups[g]);
        if restart || s.anim != anim || s.hidden {
            s.anim_start = now;
        }
        s.anim = anim;
        s.group = g;
        s.anim_hold = false;
        let a = obj.anchor;
        let p = (pos.0.round() as i32, (pos.1 - z).round() as i32);
        s.pos = p;
        s.origin = (p.0 - a.0 as i32, p.1 - a.1 as i32);
        s.sort_y = pos.1.round() as i32 + 1;
        s.hidden = false;
        len
    }

    /// Draw a missile in flight (arrows: their pitch frames; others: anim 196 toward the target).
    pub(super) fn place_missile(&mut self, p: &Projectile, now: u64) {
        if p.kind == Missile::Arrow {
            self.place_arrow(p, now);
            return;
        }
        if p.sprite == usize::MAX {
            return;
        }
        let (x, y, z) = Self::arrow_at(p, now);
        let dir = dir_from_vector(p.to.0 - p.from.0, p.to.1 - p.from.1);
        self.show_prop(p.sprite, PROP_FLY, dir, (x, y), z, false);
    }

    /// Purse landing `FUN_004b9220` at world point `at`: 5 coins thrown with the solver (3.0, 0.1),
    /// each toward a random 16th direction, `rand() & 0x1f + 10` px away. A point that cannot be
    /// reached in a straight line inside the walk area (`FUN_004f9170`) is drawn again, 7 times at
    /// most, then the coin falls on the spot; the purse value drops by 5 per coin (the bag is then
    /// empty and removed **[inf]**) [bin].
    pub(super) fn purse_landed(&mut self, p: &Projectile, at: (f32, f32, f32)) {
        let spot = (at.0, at.1 - at.2);
        let lift_in = |s: &Scene, a: usize, pt: (f32, f32)| -> (f32, f32, f32) {
            let q = s.ai.lift_in(Some(a), pt);
            (q[0], q[1], q[2])
        };
        let area = self.nav.as_ref().and_then(|n| {
            n.areas_at(spot).into_iter().min_by(|&a, &b| {
                (lift_in(self, a, spot).2 - at.2)
                    .abs()
                    .total_cmp(&(lift_in(self, b, spot).2 - at.2).abs())
            })
        });
        for _ in 0..COINS_PER_PURSE {
            let mut to = spot;
            for _ in 0..7 {
                let dir = (self.item_rand() % 16) as u8;
                let r = (self.item_rand() & 0x1f) as f32 + 10.0;
                let o = dir_offset(dir, r);
                let q = (spot.0 + o.0, spot.1 + o.1);
                let free = match (&self.nav, area) {
                    (Some(n), Some(a)) => n.areas[a].contains(q) && n.areas[a].segment_free(spot, q, (0.0, 0.0)),
                    (Some(_), None) => false,
                    (None, _) => true,
                };
                if free {
                    to = q;
                    break;
                }
            }
            let to = match area {
                Some(a) => lift_in(self, a, to),
                None => (to.0, to.1 + at.2, at.2),
            };
            let path = self.missile_path(Missile::Coin, (at.0, at.1, at.2 + 1.0), to, (0.0, 0.0));
            self.launch_flight(p.shooter, Missile::Coin, usize::MAX, path);
        }
        self.release_prop(p.sprite);
    }

    /// A coin comes to rest (anim 197); soldiers notice it as object type 8 (unless `+0xfc`
    /// `beggar_ignored` is set) and heroes can pick it up as a 10-gold bonus (`0x497a07`) [bin].
    pub(super) fn coin_landed(&mut self, p: &Projectile, pos: (f32, f32)) {
        if p.sprite == usize::MAX || self.sprites.get(p.sprite).is_none() {
            return;
        }
        self.show_prop(p.sprite, PROP_LYING, 0, pos, 0.0, true);
        self.actions.items.coins.push(Placed {
            sprite: p.sprite,
            pos,
            beggar_ignored: p.beggar_ignored,
        });
        self.world.bonuses.spawn_coin_drop(p.sprite, pos, COIN_VALUE as u16);
    }

    /// Net landing (update 0x4b0a90, capture `FUN_004b0e50`, landing 0x4b09f0 posts noise type 1
    /// [bin]): every active character within [`NET_RADIUS`] gets element 0x2c: posture 0x11, order 324
    /// (anim 133 looped), and a soldier `EVENT-NET` (0x1d) → `WONDERING-UNDER-NET` [bin]. The net
    /// tears (anim 224, `[net+0x1c4] = 1` at `0x4b1064..0x4b10ba` / `0x4b11b0`) and catches nobody
    /// if any character in range is:
    /// - an armoured (`vfunc 0xf8` = `0x4a5690`) or mounted (`vfunc 0xf4` = `0x4a5680`) soldier
    ///   (`0x4b0f70..0x4b0f9e`),
    /// - a VIP civilian (`FUN_00470ce0`: `[profile + 0x30] == 5`, `0x4b0fa1..0x4b0fb1`), or
    /// - a hero holding `ITEM_NET` (`0x11` = 17, Stuteley: `FUN_0049d4f0(0x11)` at `0x4b0fb3..0x4b0fbe`) [bin].
    /// Other heroes in range are trapped like NPCs (`netted`), and a teammate frees them with the
    /// revive order (`Order::Revive`, see [`Self::free_netted`]).
    pub(super) fn net_landed(&mut self, p: &Projectile, at: (f32, f32, f32)) {
        let now = self.actions.now;
        let pos = (at.0, at.1 - at.2);
        // 3D distance (y × 1.7434) from the end of the trajectory to the victims' feet.
        let under = |s: &Scene, i: usize| wasp_dist(s.foot3(i), at) < NET_RADIUS;
        // Net landing: noise type 1 (70, `0x4b0a75`) [bin].
        self.actions.noise_typed(pos, at.2, NoiseKind::BodyDrop, NoiseKind::BodyDrop.radius(), super::noise_type::NET_LANDING, p.shooter);
        let mut victims: Vec<usize> = self
            .actions
            .npcs
            .iter()
            .filter(|(i, n)| {
                !n.down()
                    && n.netted.is_none()
                    && n.carried_by.is_none()
                    && self.sprites.get(**i).is_some_and(|s| !s.hidden)
            })
            .map(|(&i, _)| i)
            .filter(|&i| under(self, i))
            .collect();
        victims.extend(
            self.actions
                .heroes
                .iter()
                .filter(|(i, h)| {
                    !h.down()
                        && h.netted.is_none()
                        && self.sprites.get(**i).is_some_and(|s| !s.hidden)
                })
                .map(|(&i, _)| i)
                .filter(|&i| under(self, i)),
        );
        victims.sort_unstable();
        let sprite = p.sprite;
        // `FUN_004b0e50` (`0x4b0f6a..0x4b0fbe`, `0x4b1064..0x4b10ba`): an armoured (`vfunc 0xf8`) or
        // mounted (`vfunc 0xf4`) soldier, a VIP civilian (`FUN_00470ce0`: kind == 5), or a hero
        // carrying item `0x11` (Stuteley) breaks the net (anim 224 `NET_TORN`) so nobody is trapped [bin].
        let broken_by_npc = victims.iter().any(|&v| {
            self.actions.npcs.get(&v).is_some_and(|n| {
                if n.is_civilian {
                    n.vip_civilian
                } else {
                    n.armoured || n.rider
                }
            })
        });
        let broken_by_hero = self.actions.heroes.iter().any(|(&h, hero)| {
            !hero.down()
                && self.sprites.get(h).is_some_and(|s| !s.hidden)
                && hero.stats.as_ref().is_some_and(|st| st.has_item(ITEM_NET))
                && under(self, h)
        });
        let broken = broken_by_npc || broken_by_hero;
        if broken {
            victims.clear();
            if sprite != usize::MAX {
                self.show_prop(sprite, NET_TORN, 0, pos, 0.0, true);
            }
            self.net_lies(sprite, pos);
            self.actions.push(ActionEvent::MissileLanded {
                tick: now,
                kind: Missile::Net,
                pos,
                hit: None,
            });
            self.actions.items.nets.push(NetItem {
                sprite,
                pos,
                victims,
                since: now,
                gone_at: None,
                taker: None,
                slide: (0.0, 0.0),
            });
            return;
        }
        for &v in &victims {
            self.catch_in_net(v, sprite);
        }
        if victims.is_empty() {
            if sprite != usize::MAX {
                self.show_prop(sprite, PROP_STAND, 0, pos, 0.0, true);
            }
            self.net_lies(sprite, pos);
        } else if sprite != usize::MAX {
            self.show_prop(sprite, NET_FALL, 0, pos, 0.0, true);
            self.net_lies(sprite, pos);
        }
        self.actions.push(ActionEvent::MissileLanded {
            tick: now,
            kind: Missile::Net,
            pos,
            hit: victims.first().copied(),
        });
        self.actions.items.nets.push(NetItem {
            sprite,
            pos,
            victims,
            since: now,
            gone_at: None,
            taker: None,
            slide: (0.0, 0.0),
        });
    }

    /// A net stays on the ground: its update `0x4b0a90` never ends it [bin]. Who has item 17 (Stuteley) can
    /// take it back, also while it holds somebody (cursor `0x4b14a0`, order 169 → `+0xe8(0x11, 1)` at
    /// `0x47854c`) [bin].
    fn net_lies(&mut self, sprite: usize, pos: (f32, f32)) {
        if sprite != usize::MAX {
            if let Some(b) = self
                .world
                .bonuses
                .bonuses
                .iter_mut()
                .find(|b| !b.collected && b.sprite == Some(sprite))
            {
                b.x = pos.0.round().clamp(0.0, u16::MAX as f32) as u16;
                b.y = pos.1.round().clamp(0.0, u16::MAX as f32) as u16;
            } else {
                self.world.bonuses.spawn_item_drop(NET_BONUS, sprite, pos);
            }
        }
    }

    /// Hero took the net or ale `sprite` back from the ground: its prop is free again.
    fn lying_item_taken(&mut self, sprite: usize) {
        self.actions.items.nets.retain(|n| n.sprite != sprite);
        self.actions.items.ales.retain(|a| a.sprite != sprite);
        self.actions.items.coins.retain(|c| c.sprite != sprite);
        self.release_prop(sprite);
    }

    fn catch_in_net(&mut self, v: usize, net: usize) {
        if let Some(hero) = self.actions.heroes.get(&v) {
            let carrying = hero.carrying.is_some();
            if hero.busy() {
                self.cancel(v);
            }
            self.order_stop(&[v]);
            if carrying {
                self.drop_carried_body(v);
            }
            if let Some(m) = self.sprites[v].motion.as_deref_mut()
                && m.crouched
            {
                m.crouched = false;
                let now = self.actions.now;
                self.actions.push(ActionEvent::Crouched {
                    tick: now,
                    hero: v,
                    crouched: false,
                });
            }
            let dir = sprite_dir(&self.sprites[v]);
            if let Some(hero) = self.actions.heroes.get_mut(&v) {
                hero.netted = Some(net);
                hero.melee_lock = None;
                hero.auto_counter = None;
                hero.resume = None;
                hero.recover_at = None;
                hero.flat = None;
                hero.get_up = false;
                hero.rising = None;
            }
            self.play(v, ids::NETTED, dir, false);
            return;
        }
        self.freeze(v);
        let Some(dir) = self.actions.npcs.get(&v).map(|n| n.dir) else {
            return;
        };
        let Some(n) = self.actions.npcs.get_mut(&v) else {
            return;
        };
        n.netted = Some(net);
        n.acts.clear();
        n.running = None;
        n.recover_at = None;
        self.play(v, ids::NETTED, dir, false);
        self.ai.set_item_state(v, crate::ai::main_state::WONDERING, crate::ai::sub::UNDER_NET, u64::MAX);
    }

    /// Key frame of order 169 (`0x4783c4..0x478500`): `taker` (a soldier or a hero) pulls the net away. It
    /// plays 223 (torn: 226) and slides toward his hands; 8 ticks later it is gone, its victims are free
    /// and a hero has it back ([`Self::net_taken`]) [bin].
    pub(crate) fn free_net(&mut self, net: usize, taker: usize) {
        let now = self.actions.now;
        let Some(k) = self.actions.items.nets.iter().position(|x| x.sprite == net && x.gone_at.is_none()) else {
            return;
        };
        self.world.bonuses.remove_coin_drop(net);
        let pos = self.actions.items.nets[k].pos;
        let mut slide = (0.0, 0.0);
        if net != usize::MAX {
            let torn = self.sprites.get(net).is_some_and(|s| matches!(s.anim, NET_TORN | NET_TORN_LIE));
            let (anim, way) = if torn { (NET_TORN_TAKEN, 7.0) } else { (NET_TAKEN, 40.0) };
            let len = self.show_prop(net, anim, 0, pos, 0.0, true);
            // Step per tick: 40 px (torn: 7) over the length of the anim (`0x47847f`, `0x4784c5`).
            let hands = self.hands_of(taker);
            let (dx, dy) = (hands.0 - pos.0, hands.1 - pos.1);
            let (d, n) = (dx.hypot(dy), way / len.max(1) as f32);
            if d > 0.0 {
                slide = (dx / d * n, dy / d * n);
            }
        }
        let net = &mut self.actions.items.nets[k];
        net.gone_at = Some(now + NET_TAKEN_TICKS);
        net.taker = Some(taker);
        net.slide = slide;
    }

    /// Point of character `i`'s current animation group (`FUN_005bb520`), his feet without one [bin].
    fn hands_of(&self, i: usize) -> (f32, f32) {
        let at = self.feet_of(i);
        let Some(s) = self.sprites.get(i) else { return at };
        let (p, a) = (s.group().point, s.object().anchor);
        if p == (0, 0) { at } else { (at.0 + p.0 as f32 - a.0 as f32, at.1 + p.1 as f32 - a.1 as f32) }
    }

    /// End of the countdown (`0x478525..0x478554`): the net element goes (`0x4d88e0`), its victims are
    /// freed (`0x4b1270`) and a hero gets one net (`+0xe8(0x11, 1)`) [bin].
    fn net_taken(&mut self, net: &NetItem, now: u64) {
        self.release_prop(net.sprite);
        for &v in &net.victims {
            self.release_from_net(v, now);
        }
        if let Some(h) = net.taker
            && let Some((slot, room)) = self.bonus_slot_room(h, ITEM_NET)
            && room > 0
        {
            self.actions.heroes.get_mut(&h).unwrap().ammo[slot] += 1;
        }
    }

    /// The pickup of the net that holds `v`, if hero `h` can take it: Game.exe's plain cursor passes over
    /// somebody under a net (`0x48af40` case 3: not knocked out, no loot while `+0x23c != 0`) to the net
    /// itself, whose test `0x4b14a0` does not look at the victims [bin].
    pub fn net_to_take(&self, h: usize, v: usize) -> Option<usize> {
        let net = self.net_of(v).filter(|_| h != v)?;
        let b = self.world.bonuses.bonuses.iter().find(|b| !b.collected && b.sprite == Some(net))?.index;
        self.can_collect_bonus(h, b).then_some(b)
    }

    /// Freed victims (`0x4b1270`): the idle of a lying man who is awake, the get-up 49 (`FUN_00464630`),
    /// then `EVENT-NET-AWAY` 0x1e [bin]; the AI looks around (`WONDERING-WATCHING`) and resumes **[inf]**.
    fn release_from_net(&mut self, v: usize, now: u64) {
        if let Some(hero) = self.actions.heroes.get_mut(&v) {
            if hero.netted.take().is_none() {
                return;
            }
            hero.recover_at = None;
            if hero.down() {
                return;
            }
            let len = self.play(v, ids::GET_UP, sprite_dir(&self.sprites[v]), true);
            let hero = self.actions.heroes.get_mut(&v).unwrap();
            hero.rising = Some(ids::GET_UP);
            hero.recover_at = Some(now + len.max(1));
            return;
        }
        let Some(n) = self.actions.npcs.get_mut(&v) else {
            return;
        };
        if n.netted.take().is_none() {
            return;
        }
        self.ai.forget_known(v);
        if n.down() {
            return;
        }
        let dir = n.dir;
        // The end of the get-up hands him back to his AI (`step_actions`).
        let len = self.play(v, ids::GET_UP, dir, true).max(1);
        self.actions.npcs.get_mut(&v).unwrap().recover_at = Some(now + len);
        self.ai.set_item_state(v, crate::ai::main_state::WONDERING, crate::ai::sub::WONDERING_WATCHING, now + len + 50);
    }

    // Victims remain netted during the eight-tick slide. A new rescue order must
    // not inherit the first taker's deadline.
    pub(super) fn net_being_taken(&self, sprite: usize) -> bool {
        self.actions.items.nets.iter().any(|n| n.sprite == sprite && n.gone_at.is_some())
    }

    /// Sprite of the net holding NPC or hero `i`, if any.
    pub fn net_of(&self, i: usize) -> Option<usize> {
        self.actions
            .npcs
            .get(&i)
            .and_then(|n| n.netted)
            .or_else(|| self.actions.heroes.get(&i).and_then(|h| h.netted))
    }

    /// Nest landing `FUN_004be0e0`: the nest lies (anim 197) and 20 wasps (`FUN_004bc540`, vtable
    /// 0x678a0c) take off from it [bin].
    pub(super) fn nest_landed(&mut self, p: &Projectile, pos: (f32, f32, f32)) {
        let now = self.actions.now;
        if p.sprite != usize::MAX && self.sprites.get(p.sprite).is_some() {
            self.show_prop(p.sprite, PROP_LYING, 0, (pos.0, pos.1), pos.2, true);
            self.actions.items.nests.push(Nest { sprite: p.sprite, pos });
        }
        for _ in 0..WASP_COUNT {
            let sprite = self.take_prop(Prop::Wasp).unwrap_or(usize::MAX);
            // `FUN_004bc540`: countdown `+0x164` = 0, so the first update steers at once [bin].
            self.actions.items.wasps.push(Wasp {
                sprite,
                pos: (pos.0, pos.1, pos.2 + 5.0),
                vel: (0.0, 0.0, 0.0),
                nest: pos,
                target: None,
                retarget_at: now,
                landed: None,
                born: now,
                shooter: p.shooter,
            });
        }
    }

    /// Wasp target choice (`FUN_004bcad0` / `FUN_004bcba0`) [bin]: the nearest conscious enemy soldier
    /// not already targeted by another wasp, within 50 px (150 if apple-marked; marked ones first).
    fn wasp_target(&self, k: usize) -> Option<usize> {
        let now = self.actions.now;
        let w = &self.actions.items.wasps[k];
        let at = (w.pos.0, w.pos.1);
        let taken: Vec<usize> = self
            .actions
            .items
            .wasps
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != k)
            .filter_map(|(_, o)| o.target)
            .collect();
        let mut best: Option<(bool, f32, usize)> = None;
        for (&i, n) in &self.actions.npcs {
            // `FUN_004bcad0` / `FUN_004bcba0` (`0x4bccfd..0x4bcd1f`): enemy soldiers only
            // (`Role::Guard`); armoured soldiers (`vfunc 0xf8`) are immune [bin].
            let is_enemy = self
                .ai
                .npc_of(i)
                .is_some_and(|idx| self.ai.npcs[idx].role == crate::ai::Role::Guard);
            if !is_enemy
                || n.is_civilian
                || n.armoured
                || n.down()
                || self.sprites.get(i).is_none_or(|s| s.hidden)
                || taken.contains(&i)
            {
                continue;
            }
            let marked = n.apple_until > now;
            let reach = if marked { WASP_REACH_MARKED } else { WASP_REACH };
            let f = self.foot3(i);
            let d = ground_dist((f.0, f.1), at);
            if d > reach {
                continue;
            }
            let better = match best {
                None => true,
                Some((bm, bd, bi)) => (marked && !bm) || (marked == bm && (d < bd || (d == bd && i < bi))),
            };
            if better {
                best = Some((marked, d, i));
            }
        }
        best.map(|b| b.2)
    }

    /// A sting (element 0x89, soldier accept `0x4a2590` at `0x4a29d1..0x4a2a8a`): posts `EVENT-WASP`
    /// (0x1a) -> AI pre-filter `0x410b74` sets `(2, 0x24 SUBSTATE-WONDERING-WASP-IN-ARMOUR)` with
    /// sight cone off (`FUN_00486f30(0)`); queues N flailing orders `0xa6` (166), N = profile `+0x42`,
    /// doubled if apple-marked; no damage. When flailing finishes (`FUN_0048d790` case `0x48d8bd`),
    /// `EVENT-WASP-AWAY` (0x1b) transitions to `(2, 0x1e WONDERING-LOOKING-1)` for 30 ticks [bin].
    fn sting(&mut self, t: usize) {
        let now = self.actions.now;
        let Some(n) = self.actions.npcs.get(&t) else {
            return;
        };
        let is_enemy = self
            .ai
            .npc_of(t)
            .is_some_and(|idx| self.ai.npcs[idx].role == crate::ai::Role::Guard);
        if !is_enemy || n.is_civilian || n.down() || n.netted.is_some() || n.armoured {
            return;
        }
        let base = u64::from(n.wasp_stings.max(1));
        let times = if n.apple_until > now { base * 2 } else { base };
        self.freeze(t);
        let dir = self.actions.npcs[&t].dir;
        let n = self.actions.npcs.get_mut(&t).unwrap();
        n.acts.clear();
        n.running = None;
        let len = self.play(t, ids::STUNG, dir, false).max(1);
        let n = self.actions.npcs.get_mut(&t).unwrap();
        n.recover_at = Some(now + len * times);
        self.ai.set_item_state(
            t,
            crate::ai::main_state::WONDERING,
            crate::ai::sub::WASP_IN_ARMOUR,
            u64::MAX,
        );
        self.actions.push(ActionEvent::MissileLanded {
            tick: now,
            kind: Missile::Nest,
            pos: self.feet_of(t),
            hit: Some(t),
        });
    }

    /// Per-tick item updates: wasps, netted victims, nets and props.
    pub(crate) fn step_items(&mut self, tick: u64) {
        self.step_wasps(tick);
        self.hold_lucky_heroes();
        // Nets: victims knocked out or killed drop out; netted victims wriggle.
        for k in 0..self.actions.items.nets.len() {
            let net = self.actions.items.nets[k].clone();
            if let Some(at) = net.gone_at {
                if tick >= at {
                    self.net_taken(&net, tick);
                } else {
                    let pos = (net.pos.0 + net.slide.0, net.pos.1 + net.slide.1);
                    self.actions.items.nets[k].pos = pos;
                    if let Some(s) = self.sprites.get(net.sprite) {
                        self.show_prop(net.sprite, s.anim, 0, pos, 0.0, false);
                    }
                }
                continue;
            }
            if net.victims.is_empty() {
                // Empty (195) or torn: 224 once, then 225 [bin].
                if let Some(s) = self.sprites.get(net.sprite)
                    && s.anim == NET_TORN
                    && tick.saturating_sub(s.anim_start) >= anim::group_ticks(s.group())
                {
                    self.show_prop(net.sprite, NET_TORN_LIE, 0, net.pos, 0.0, true);
                }
                continue;
            }
            let mut victims = net.victims.clone();
            victims.retain(|v| {
                self.sprites.get(*v).is_some()
                    && (self
                        .actions
                        .npcs
                        .get(v)
                        .is_some_and(|n| !n.down() && n.netted == Some(net.sprite))
                        || self
                            .actions
                            .heroes
                            .get(v)
                            .is_some_and(|h| !h.down() && h.netted == Some(net.sprite)))
            });
            for v in net.victims.iter().filter(|v| !victims.contains(v)) {
                if let Some(n) = self.actions.npcs.get_mut(v)
                    && n.netted == Some(net.sprite)
                {
                    n.netted = None;
                }
                if let Some(h) = self.actions.heroes.get_mut(v)
                    && h.netted == Some(net.sprite)
                {
                    h.netted = None;
                }
                self.ai.forget_known(*v);
            }
            if victims.is_empty() {
                // `0x4b0d22`: no victim left → 195 [bin].
                if net.sprite != usize::MAX {
                    self.show_prop(net.sprite, PROP_STAND, 0, net.pos, 0.0, true);
                }
                self.actions.items.nets[k].victims.clear();
                self.net_lies(net.sprite, net.pos);
                continue;
            }
            self.actions.items.nets[k].victims = victims.clone();
            if let Some(s) = self.sprites.get(net.sprite)
                && s.anim == NET_FALL
                && tick.saturating_sub(s.anim_start) >= anim::group_ticks(s.group())
            {
                self.show_prop(net.sprite, NET_HOLD, 0, net.pos, 0.0, true);
            }
            for v in victims {
                let recovering = self.actions.npcs.get(&v).is_some_and(|n| n.recover_at.is_some())
                    || self.actions.heroes.get(&v).is_some_and(|h| h.recover_at.is_some());
                if recovering {
                    continue; // a hit reaction plays; the netted loop resumes after it
                }
                let Some(s) = self.sprites.get(v) else {
                    continue;
                };
                let len = anim::group_ticks(s.group()).max(1);
                let t = tick.saturating_sub(s.anim_start);
                if s.anim != ids::NETTED || t == 0 || !t.is_multiple_of(len) {
                    continue;
                }
                // Order 0x85 wriggle: a random turn, a speech line and noise type 8 [bin].
                if self.item_rand() % WRIGGLE_ODDS == 0 {
                    let dir = (self.item_rand() % 16) as u8;
                    self.play(v, ids::NETTED, dir, false);
                    let p = self.feet_of(v);
                    let z = self.foot3(v).2;
                    // Type 8 = 200 (`0x478238`, `FUN_00475bd0` case 0x4a) [bin]; Game.exe's AI treats it
                    // like a cry (`FUN_00433830` case 8 falls into 3 / 7), hence `BodyDrop`.
                    self.actions.noise_typed(p, z, NoiseKind::BodyDrop, NET_WRIGGLE_NOISE, super::noise_type::NET_WRIGGLE, v);
                }
            }
        }
        self.actions
            .items
            .nets
            .retain(|n| n.gone_at.is_none_or(|at| tick < at));
        // A nest stays after its last wasp: `0x4be1a0` only stops its sound (count `+0x15c` = 0) [bin].
        let n_sprites = self.sprites.len();
        self.actions.items.ales.retain(|p| p.sprite < n_sprites);
        self.actions.items.coins.retain(|p| p.sprite < n_sprites);
    }

    /// Wasp update `0x4bcec0` [bin]: every `rand() % 3 + 7` ticks the target is kept or dropped
    /// (`FUN_004bcad0`) and a new heading is chosen (`FUN_004bc660`); the heading is added to the
    /// position every tick; within 10 px (3D) of its target the wasp lands, waits `rand() % 60 + 1`
    /// ticks where it is, stings if the target is still conscious and dies.
    fn step_wasps(&mut self, tick: u64) {
        let mut k = 0;
        while k < self.actions.items.wasps.len() {
            let w = self.actions.items.wasps[k].clone();
            if let Some(until) = w.landed {
                if tick >= until {
                    let alive = w.target.is_some_and(|t| self.npc_state(t) == Some(NpcState::Active));
                    if alive && let Some(t) = w.target {
                        self.sting(t);
                    }
                    self.release_prop(w.sprite);
                    self.actions.items.wasps.remove(k);
                    continue;
                }
                k += 1;
                continue;
            }
            let mut target = w.target;
            // A target knocked out or gone is dropped at once **[eng]**.
            if let Some(t) = target
                && (self.npc_state(t) != Some(NpcState::Active) || self.sprites.get(t).is_none_or(|s| s.hidden))
            {
                target = None;
            }
            let mut vel = w.vel;
            if tick >= w.retarget_at {
                // `FUN_004bcad0`: keep the target unless it is 70 px away (210 if apple-marked),
                // else look for one [bin].
                if let Some(t) = target {
                    let marked = self.actions.npcs.get(&t).is_some_and(|n| n.apple_until > tick);
                    let keep = if marked { WASP_KEEP_MARKED } else { WASP_KEEP };
                    let f = self.foot3(t);
                    if ground_dist((f.0, f.1), (w.pos.0, w.pos.1)) >= keep {
                        target = None;
                    }
                } else {
                    self.actions.items.wasps[k].target = None;
                    target = self.wasp_target(k);
                }
                // Ten blocked headings in a row: the wasp dies (`0x4bcaa2`) [bin].
                let Some(v) = self.wasp_heading(&w, target) else {
                    self.release_prop(w.sprite);
                    self.actions.items.wasps.remove(k);
                    continue;
                };
                vel = v;
                let d = (self.item_rand() % 3 + 7) as u64;
                self.actions.items.wasps[k].retarget_at = tick + d;
            }
            let pos = (w.pos.0 + vel.0, w.pos.1 + vel.1, (w.pos.2 + vel.2).max(0.0));
            let x = &mut self.actions.items.wasps[k];
            (x.target, x.vel, x.pos) = (target, vel, pos);
            if let Some(t) = target {
                let tp = self.wasp_aim(t);
                if wasp_dist(pos, tp) <= WASP_LAND {
                    let wait = (self.item_rand() % 60 + 1) as u64;
                    self.actions.items.wasps[k].landed = Some(tick + wait);
                }
            }
            let dir = if vel.0 != 0.0 || vel.1 != 0.0 { dir_from_vector(vel.0, vel.1) } else { 0 };
            self.draw_wasp(k, dir);
            k += 1;
        }
    }

    /// Point a wasp flies at on character `t` (`FUN_00478c20(…, 0)`): its feet and
    /// [`Scene::throw_aim_height`] [bin].
    fn wasp_aim(&self, t: usize) -> (f32, f32, f32) {
        let p = self.foot3(t);
        (p.0, p.1, p.2 + self.throw_aim_height(t))
    }

    /// New heading `FUN_004bc660` [bin], in map units per tick: toward the target, else a random
    /// `rand() % 11 − 6` vector that never points down within [`WASP_CLIMB`] of the nest's height
    /// and is pulled back by `(nest − wasp) × 0.08` beyond [`WASP_HOVER`]; rescaled to
    /// [`WASP_SPEED`]. A heading whose next 7 ticks meet an obstacle or the ground (`FUN_004eff80`)
    /// is drawn again; `None` after 10 of them.
    fn wasp_heading(&mut self, w: &Wasp, target: Option<usize>) -> Option<(f32, f32, f32)> {
        // Ground metric (y stretched), as Game.exe's world vectors.
        let ground = |a: (f32, f32, f32), b: (f32, f32, f32)| (b.0 - a.0, (b.1 - a.1) * Y_STRETCH, b.2 - a.2);
        let norm = |v: (f32, f32, f32)| (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt();
        for _ in 0..10 {
            let mut v = match target {
                Some(t) => ground(w.pos, self.wasp_aim(t)),
                None => {
                    let mut r = [0.0f32; 3];
                    for c in &mut r {
                        *c = (self.item_rand() % WASP_JITTER) as f32 - 6.0;
                    }
                    let mut v = (r[0], r[1], r[2]);
                    if (w.pos.2 - w.nest.2).abs() < WASP_CLIMB {
                        v.2 = v.2.abs();
                    }
                    let home = ground(w.pos, w.nest);
                    if norm(home) > WASP_HOVER {
                        let f = WASP_SPEED / norm(v).max(1e-3);
                        v = (v.0 * f + home.0 * WASP_PULL, v.1 * f + home.1 * WASP_PULL, v.2 * f + home.2 * WASP_PULL);
                    }
                    v
                }
            };
            let l = norm(v);
            if l == 0.0 {
                return Some((0.0, 0.0, 0.0));
            }
            let f = WASP_SPEED / l;
            v = (v.0 * f, v.1 * f / Y_STRETCH, v.2 * f);
            if !self.line_blocked(w.pos, (w.pos.0 + 7.0 * v.0, w.pos.1 + 7.0 * v.1, w.pos.2 + 7.0 * v.2)) {
                return Some(v);
            }
        }
        None
    }

    fn draw_wasp(&mut self, k: usize, dir: u8) {
        let w = &self.actions.items.wasps[k];
        let (sprite, pos) = (w.sprite, w.pos);
        if sprite != usize::MAX {
            self.show_prop(sprite, WASP_ANIM, dir, (pos.0, pos.1), pos.2, false);
        }
    }

    /// Key frame of order 241 / 248 (PC dispatcher 0x496510 case 0x31) [bin]: one ale (item 12) used,
    /// object `FUN_004a5fe0` (type 3, anim 195) set down and registered as a seen object (kind 2 →
    /// `EVENT-SEESOBJECT`). Placed at the current group's `point` [bin] (see [`ALE_OFFSET`]).
    pub(crate) fn set_ale(&mut self, h: usize) {
        let Some(x) = self.actions.heroes.get_mut(&h) else {
            return;
        };
        if !x.use_item(ITEM_ALE) {
            return;
        }
        let Some(hs) = self.sprites.get(h) else {
            return;
        };
        let at = self.feet_of(h);
        let dir = sprite_dir(hs);
        let obj = hs.object();
        let anchor = obj.anchor;
        let o = obj
            .group_for(hs.anim, dir as usize)
            .filter(|g| g.point != (0, 0) && g.point != anchor)
            .map(|g| (g.point.0 as f32 - anchor.0 as f32, g.point.1 as f32 - anchor.1 as f32))
            .unwrap_or_else(|| dir_offset(dir, ALE_OFFSET));
        let pos = (at.0 + o.0, at.1 + o.1);
        let Some(sprite) = self.take_prop(Prop::Ale) else {
            return;
        };
        self.show_prop(sprite, PROP_STAND, 0, pos, 0.0, true);
        self.actions.items.ales.push(Placed { sprite, pos, beggar_ignored: false });
        // It stays until a soldier drinks it (update `0x4a6060`) or a hero with the ale slot and room
        // takes it back (`0x4b26a0`, `FUN_004b2420`) [bin].
        self.world.bonuses.spawn_item_drop(ALE_BONUS, sprite, pos);
    }

    /// Placed ales and coins (with their sprite and spot) that soldiers can notice.
    /// Coins with `beggar_ignored` (`+0xfc != 0`, `0x489b30`) have sight value 0 and are skipped [bin].
    pub fn seen_items(&self) -> Vec<(SeenItem, usize, (f32, f32))> {
        let it = &self.actions.items;
        let n = self.sprites.len();
        it.ales
            .iter()
            .map(|a| (SeenItem::Ale, a.sprite, a.pos))
            .chain(
                it.coins
                    .iter()
                    .filter(|c| !c.beggar_ignored)
                    .map(|c| (SeenItem::Coin, c.sprite, c.pos)),
            )
            .filter(|x| x.1 != usize::MAX && x.1 < n)
            .collect()
    }

    /// The ale or coin `sprite` is still there.
    pub fn item_present(&self, sprite: usize) -> bool {
        self.item_pos(sprite).is_some()
    }

    /// Map position of a placed ale or coin, if still present.
    pub fn item_pos(&self, sprite: usize) -> Option<(f32, f32)> {
        if sprite >= self.sprites.len() {
            return None;
        }
        let it = &self.actions.items;
        it.ales
            .iter()
            .chain(&it.coins)
            .find(|p| p.sprite == sprite)
            .map(|p| p.pos)
    }

    /// Soldier `i` drinks the ale `ale`: element 0x8d → order 0xa5 (anim 165) [bin].
    pub fn npc_drink(&mut self, i: usize, ale: usize) -> bool {
        if !self.item_present(ale) {
            return false;
        }
        self.npc_queue(
            i,
            &[NpcAct {
                anim: ids::DRINK_ALE,
                face: Some(ale),
                effect: NpcEffect::Drink { ale },
            }],
        )
    }

    /// Soldier dispatcher 0x4a3040 case 0xa5 (`0x4a4152..0x4a417e`): the ale is consumed (active
    /// flag cleared) and the drunk byte `+0x4c0` rises by profile u16 `+0x50` (`Npc::ale_drunk`),
    /// capped at 100 [bin].
    pub(crate) fn drink_ale(&mut self, i: usize, ale: usize) {
        let Some(k) = self.actions.items.ales.iter().position(|a| a.sprite == ale) else {
            return;
        };
        self.actions.items.ales.remove(k);
        self.world.bonuses.remove_coin_drop(ale);
        self.release_prop(ale);
        if let Some(n) = self.actions.npcs.get_mut(&i) {
            let add = n.ale_drunk.min(100) as u8;
            n.drunk = n.drunk.saturating_add(add).min(100);
        }
    }

    /// Soldier `i` picks up the coin `coin` (case 0x7e: a coin gives 10) [bin].
    pub fn npc_take_coin(&mut self, i: usize, coin: usize) -> bool {
        let Some(k) = self.actions.items.coins.iter().position(|c| c.sprite == coin) else {
            return false;
        };
        self.actions.items.coins.remove(k);
        self.world.bonuses.remove_coin_drop(coin);
        self.release_prop(coin);
        if let Some(n) = self.actions.npcs.get_mut(&i) {
            n.money += COIN_VALUE;
            self.actions.npc_money_deltas.push((i, COIN_VALUE));
        }
        true
    }

    /// The AI's `SEEKING-TAKING-NET` (3, 0x70) [bin]: at the stop the soldier queues four elements 0x55
    /// without a target (`0x4279ab..0x427ac6`, order 122 each, `0x473fb8`: he tugs at the net) and
    /// element 0x54 on the net (`0x427afd`, order 169), with no timer (`0x427b38`); event 5 (done) ends the
    /// state. The net slips off from the key frame of 169 ([`Self::free_net`]).
    pub fn npc_take_net_off(&mut self, i: usize, victim: usize) -> bool {
        let Some(net) = self.net_of(victim).filter(|&n| !self.net_being_taken(n)) else {
            return false;
        };
        let Some(sp) = self.sprites.get(i) else {
            return false;
        };
        let t = AnimTable::new(sp.object());
        if !t.has(ids::TAKE_NET) {
            self.free_net(net, i);
            return true;
        }
        let face = Some(victim);
        let mut acts = Vec::new();
        if t.has(ids::SEARCH_BODY) {
            acts = vec![NpcAct { anim: ids::SEARCH_BODY, face, effect: NpcEffect::None }; NET_TUGS];
        }
        acts.push(NpcAct { anim: ids::TAKE_NET, face, effect: NpcEffect::FreeNet { net } });
        self.npc_queue(i, &acts)
    }

    /// Start of the strangle (order 244): the victim gets element 0x46 `EVENT-STOP`, soldier accept
    /// → speech 6, order 0x60 (anim 96) [bin]: it stands held until the strangle ends.
    pub(crate) fn stop_victim(&mut self, t: usize, h: usize) {
        let now = self.actions.now;
        if self.npc_state(t) != Some(NpcState::Active) {
            return;
        }
        let Some(hs) = self.sprites.get(h) else {
            return;
        };
        let obj = hs.object();
        let len = AnimTable::new(obj)
            .group(obj, ids::STRANGLE, sprite_dir(hs))
            .map_or(1, |g| anim::group_ticks(&obj.groups[g]));
        self.freeze(t);
        let Some(dir) = self.actions.npcs.get(&t).map(|n| n.dir) else {
            return;
        };
        let Some(n) = self.actions.npcs.get_mut(&t) else {
            return;
        };
        n.acts.clear();
        n.running = None;
        self.play(t, ids::STOPPED, dir, true);
        if let Some(n) = self.actions.npcs.get_mut(&t) {
            n.recover_at = Some(now + len + 2);
        }
    }

    /// End of order 244 (PC dispatcher case 0x34): `FUN_005861c0(1, 0x26, victim, victim+0xcc(), 0)`,
    /// health damage equal to the victim's whole health: lethal [bin].
    pub(crate) fn strangle(&mut self, h: usize, t: usize) {
        let Some(n) = self.actions.npcs.get(&t) else {
            return;
        };
        if n.down() || ground_dist(self.feet_of(h), self.feet_of(t)) > STRANGLE_REACH * 1.5 {
            return;
        }
        let health = n.health.clamp(1, u16::MAX as i32) as u16;
        self.on_hit(t, Some(h), Hit { health, ko: 0 });
    }
}

/// Bonus pickups and the four-leaved clover (`RHElementBonus`, PC dispatcher `0x49795b..0x497b15`).
impl Scene {
    /// Slot of `item_id` in hero `h`'s profile (`FUN_0049d590`: small food 13 falls back to the meat
    /// slot 14) and the room left in it (`FUN_0049d5e0` max − vfunc `+0xe4` count) [bin].
    fn bonus_slot_room(&self, h: usize, item_id: u32) -> Option<(usize, u16)> {
        let hero = self.actions.heroes.get(&h)?;
        let st = hero.stats.as_ref()?;
        let slot = st
            .slots
            .iter()
            .position(|&id| id == item_id)
            .or_else(|| (item_id == ITEM_FOOD).then(|| st.slots.iter().position(|&id| id == ITEM_MEAT)).flatten())?;
        Some((slot, st.ammo[slot].saturating_sub(hero.ammo[slot])))
    }

    /// Can hero `h` pick up bonus `bonus` now? `FUN_004a78c0` (bonus vfunc `+0x6c`): a clover is
    /// refused once the band holds [`crate::world::bonuses::CLOVER_CAP`]; then `FUN_004b2420`: a bonus with
    /// no inventory item (gold, clover, shield, relics: `FUN_004a7240` → 0) always, an item only when
    /// the hero has its slot (`FUN_0049d4f0`, 13 → 14) with room left [bin]. Only the clicked hero is
    /// considered: nobody else gets the item (`FUN_0049fbf0` adds to the taker alone) [bin].
    pub fn can_collect_bonus(&self, h: usize, bonus: usize) -> bool {
        let Some(b) = self.world.bonuses.bonuses.get(bonus) else { return false };
        let Some(hero) = self.actions.heroes.get(&h) else { return false };
        if b.collected
            || b.sprite.is_some_and(|si| self.sprites.get(si).is_some_and(|s| s.hidden))
            || hero.down()
            || hero.netted.is_some()
            || hero.carrying.is_some()
            || self.sprites.get(h).is_none_or(|s| s.hidden)
        {
            return false;
        }
        match crate::world::bonus_effect(b.kind, b.value) {
            Some(crate::world::BonusEffect::AddItem { item_id, .. }) => {
                self.bonus_slot_room(h, item_id).is_some_and(|(_, room)| room > 0)
            }
            Some(crate::world::BonusEffect::Clover) => self.world.bonuses.clovers < crate::world::bonuses::CLOVER_CAP,
            Some(_) => true,
            None => false,
        }
    }

    /// Hero `h` reached bonus `bonus` (PC dispatcher `0x49795b`): take what he can. An item adds
    /// `min(room, amount)` to his slot; the rest stays on the ground (`FUN_0049fbf0`). A clover adds
    /// its value to the band's clovers (`0x497989`: `FUN_00450b60(0, value)`). Gold, shield and relics
    /// go through the usual collected-bonus effects. Returns false when he cannot take it.
    pub fn pick_up_bonus(&mut self, h: usize, bonus: usize) -> bool {
        if !self.can_collect_bonus(h, bonus) {
            return false;
        }
        let b = &self.world.bonuses.bonuses[bonus];
        let drop_sprite = self.world.bonuses.is_dynamic(bonus).then_some(b.sprite).flatten();
        match crate::world::bonus_effect(b.kind, b.value) {
            Some(crate::world::BonusEffect::AddItem { item_id, amount }) => {
                let Some((slot, room)) = self.bonus_slot_room(h, item_id) else { return false };
                // A thrown net first slides to him, then frees its victims and counts (`0x478525`) [bin].
                if let Some(net) = drop_sprite.filter(|&sp| self.actions.items.nets.iter().any(|n| n.sprite == sp)) {
                    self.world.bonuses.collect_applied(h, bonus, &mut self.sprites);
                    self.free_net(net, h);
                    return true;
                }
                let taken = room.min(amount);
                let hero = self.actions.heroes.get_mut(&h).unwrap();
                hero.ammo[slot] = hero.ammo[slot].saturating_add(taken);
                if taken < amount {
                    self.world.bonuses.leave_rest(bonus, amount - taken);
                } else {
                    self.world.bonuses.collect_applied(h, bonus, &mut self.sprites);
                    if let Some(sp) = drop_sprite {
                        self.lying_item_taken(sp);
                    }
                }
            }
            Some(crate::world::BonusEffect::Clover) => {
                self.world.bonuses.clovers = self.world.bonuses.clovers.saturating_add(i32::from(b.value));
                self.world.bonuses.collect_applied(h, bonus, &mut self.sprites);
            }
            _ => {
                if self.world.bonuses.collect_now(h, bonus, &mut self.sprites).is_some()
                    && let Some(sp) = drop_sprite
                {
                    self.lying_item_taken(sp);
                }
            }
        }
        true
    }

    /// Effect of a bonus collected by other means (`BonusSystem::collect_now` from scripts or
    /// tests): the item goes to the collecting hero only, capped at his slot's room.
    pub(crate) fn apply_bonus_effect(&mut self, h: usize, kind: u16, value: u16) {
        match crate::world::bonus_effect(kind, value) {
            Some(crate::world::BonusEffect::AddItem { item_id, amount }) => {
                if let Some((slot, room)) = self.bonus_slot_room(h, item_id) {
                    let hero = self.actions.heroes.get_mut(&h).unwrap();
                    hero.ammo[slot] = hero.ammo[slot].saturating_add(room.min(amount));
                }
            }
            Some(crate::world::BonusEffect::AddMoney(amount)) => {
                self.actions.purse = self.actions.purse.saturating_add(amount);
            }
            Some(crate::world::BonusEffect::Clover) => {
                self.world.bonuses.clovers = self.world.bonuses.clovers.saturating_add(i32::from(value));
            }
            _ => {}
        }
    }

    /// Clovers the band holds (HUD counter, campaign counter 0).
    pub fn clovers(&self) -> i32 {
        self.world.bonuses.clovers
    }

    /// Hero `h` was saved by a clover and lies knocked out until the end of the mission.
    pub fn hero_lucky(&self, h: usize) -> bool {
        self.world.bonuses.lucky.contains(&h)
    }

    /// Enemy standing over lucky hero `h`. In `Game.exe` a soldier menacing a downed PC stores him at
    /// `+0x348` and the PC's `+0x5e8` points back (`0x447030` → `0x49fbb0`); while it is set the
    /// portrait shows the "show captor" button (`[portrait+0x6c8]`, click → camera on him,
    /// `FUN_004c8120`) instead of the clover button (`0x5d8dfa..0x5d8eb2`) [bin]. The engine's
    /// equivalent is a guard in `MENACING_PC_IN_COMA` targeting the hero **[inf: mapping]**.
    pub fn lucky_captor(&self, h: usize) -> Option<usize> {
        if !self.world.bonuses.lucky.contains(&h) {
            return None;
        }
        self.ai
            .npcs
            .iter()
            .find(|n| n.sub == crate::ai::sub::MENACING_PC_IN_COMA && n.target == Some(h) && !self.is_down(n.sprite))
            .map(|n| n.sprite)
    }

    /// Clover button on lucky hero `h`'s portrait (`RHWidgetPortrait` `0x5d8353` → `FUN_004a05a0`):
    /// the lucky flag is cleared, the KO meter set to 0 (`+0xdc(0, 0, 1)`), health 50 (`+0xd4(0x32)`)
    /// and he gets up (`FUN_00464630`); the caller plays PC bark `E19` (`+0x104(0x13)`) [bin]. The
    /// button is only there while no enemy holds him ([`Self::lucky_captor`]).
    pub fn clover_revive(&mut self, h: usize) -> bool {
        let now = self.actions.now;
        if self.lucky_captor(h).is_some()
            || !self.world.bonuses.lucky.contains(&h)
            || !self.actions.heroes.get(&h).is_some_and(|x| matches!(x.state, Some(NpcState::KnockedOut { .. })))
        {
            return false;
        }
        self.world.bonuses.lucky.remove(&h);
        let hero = self.actions.heroes.get_mut(&h).unwrap();
        hero.ko_meter = 0;
        hero.ko_countdown = 0;
        hero.health = CLOVER_RESTORED_HEALTH;
        // The usual KO timer stands him up on the next tick (get-up anim), like a teammate's wake-up.
        hero.state = Some(NpcState::KnockedOut { until: now });
        true
    }

    /// The health part of a blow on hero `h` (PC vfunc `+0xbc`, `0x49fa20`). A blow that would kill a
    /// named hero (profile `+0x35`, vfunc `+0xf8`) while the band holds a clover sets the lucky flag
    /// (`+0x600` → `+0x16`), leaves him `CLOVER_HEALTH`, sets his KO meter to the maximum (vfunc
    /// `+0xdc(300)`, held at 300 while lucky by `0x49b9c0`) and spends one clover. A lethal blow on a
    /// hero already lucky does nothing. Returns true when the blow must not kill (the caller then sets
    /// `CLOVER_HEALTH` / `KO_METER_MAX` and knocks him out).
    pub(crate) fn clover_saves(&mut self, h: usize, hit: Hit) -> bool {
        let Some(hero) = self.actions.heroes.get(&h) else { return false };
        if hero.state == Some(NpcState::Dead) || hit.health == 0 || hero.health > i32::from(hit.health) {
            return false;
        }
        // A teammate woke him (`Order::Revive`): the flag no longer applies **[inf]**.
        if self.world.bonuses.lucky.contains(&h) && !hero.down() {
            self.world.bonuses.lucky.remove(&h);
        }
        if self.world.bonuses.lucky.contains(&h) {
            return true;
        }
        if !hero.stats.as_ref().is_some_and(|st| st.named) || self.world.bonuses.clovers < 1 {
            return false;
        }
        self.world.bonuses.clovers -= 1;
        self.world.bonuses.lucky.insert(h);
        true
    }

    /// Lucky heroes stay knocked out: their KO meter is held at the maximum (`0x49b9c0` forces 300
    /// on every KO change while the flag is set) [bin].
    fn hold_lucky_heroes(&mut self) {
        let lucky: Vec<usize> = self.world.bonuses.lucky.iter().copied().collect();
        for h in lucky {
            let Some(hero) = self.actions.heroes.get_mut(&h) else { continue };
            if matches!(hero.state, Some(NpcState::KnockedOut { .. })) {
                hero.ko_meter = KO_METER_MAX;
            } else {
                // Woken by a teammate or dead by other means: the flag is gone **[inf]**.
                self.world.bonuses.lucky.remove(&h);
            }
        }
    }

    /// End of the mission (`FUN_004e3260` → `FUN_004a05a0` for each lucky hero): the flag is
    /// cleared, the KO meter reset and the hero gets `CLOVER_RESTORED_HEALTH` back.
    pub fn restore_lucky_heroes(&mut self) {
        let lucky: Vec<usize> = std::mem::take(&mut self.world.bonuses.lucky).into_iter().collect();
        for h in lucky {
            if let Some(hero) = self.actions.heroes.get_mut(&h) {
                hero.ko_meter = 0;
                hero.health = CLOVER_RESTORED_HEALTH;
                hero.state = Some(NpcState::Active);
            }
        }
    }
}

impl Items {
    pub fn serialize(&self, w: &mut BinWriter) {
        w.vec(&self.pool, |w, &(p, s)| {
            w.u8(p.tag());
            w.usize(s);
        });
        w.vec(&self.nets, |w, n| {
            w.usize(n.sprite);
            w.f32_pair(n.pos);
            w.vec(&n.victims, |w, &v| w.usize(v));
            w.u64(n.since);
            w.opt(n.gone_at.as_ref(), |w, &t| w.u64(t));
            w.opt(n.taker.as_ref(), |w, &t| w.usize(t));
            w.f32_pair(n.slide);
        });
        w.vec(&self.wasps, |w, x| {
            w.usize(x.sprite);
            w.f32(x.pos.0);
            w.f32(x.pos.1);
            w.f32(x.pos.2);
            w.f32(x.vel.0);
            w.f32(x.vel.1);
            w.f32(x.vel.2);
            w.f32(x.nest.0);
            w.f32(x.nest.1);
            w.f32(x.nest.2);
            w.opt(x.target.as_ref(), |w, &t| w.usize(t));
            w.u64(x.retarget_at);
            w.opt(x.landed.as_ref(), |w, &t| w.u64(t));
            w.u64(x.born);
            w.usize(x.shooter);
        });
        w.vec(&self.nests, |w, n| {
            w.usize(n.sprite);
            w.f32(n.pos.0);
            w.f32(n.pos.1);
            w.f32(n.pos.2);
        });
        let placed = |w: &mut BinWriter, p: &Placed| {
            w.usize(p.sprite);
            w.f32_pair(p.pos);
            w.bool(p.beggar_ignored);
        };
        w.vec(&self.ales, placed);
        w.vec(&self.coins, placed);
    }

    pub fn restore(&mut self, r: &mut BinReader<'_>) -> anyhow::Result<()> {
        self.pool = r.vec(|r| Ok((Prop::from_tag(r.u8()?)?, r.usize()?)))?;
        self.nets = r.vec(|r| {
            Ok(NetItem {
                sprite: r.usize()?,
                pos: r.f32_pair()?,
                victims: r.vec(|r| r.usize())?,
                since: r.u64()?,
                gone_at: r.opt(|r| r.u64())?,
                taker: r.opt(|r| r.usize())?,
                slide: r.f32_pair()?,
            })
        })?;
        self.wasps = r.vec(|r| {
            Ok(Wasp {
                sprite: r.usize()?,
                pos: (r.f32()?, r.f32()?, r.f32()?),
                vel: (r.f32()?, r.f32()?, r.f32()?),
                nest: (r.f32()?, r.f32()?, r.f32()?),
                target: r.opt(|r| r.usize())?,
                retarget_at: r.u64()?,
                landed: r.opt(|r| r.u64())?,
                born: r.u64()?,
                shooter: r.usize()?,
            })
        })?;
        self.nests = r.vec(|r| {
            Ok(Nest {
                sprite: r.usize()?,
                pos: (r.f32()?, r.f32()?, r.f32()?),
            })
        })?;
        let placed = |r: &mut BinReader<'_>| {
            Ok(Placed {
                sprite: r.usize()?,
                pos: r.f32_pair()?,
                beggar_ignored: r.bool()?,
            })
        };
        self.ales = r.vec(placed)?;
        self.coins = r.vec(placed)?;
        Ok(())
    }
}
