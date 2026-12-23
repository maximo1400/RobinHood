//! Nets, wasps, ale, strangling and missile sprites. ACCESSORIES_*.rhs uses 196 in flight, 197 lying and 195
//! standing.
//! Game.exe FUN_004b4260 [bin + data]

use super::*;
use crate::save::codec::{Bin, BinReader, BinWriter, record};

/// Apple mark (`FUN_004a5810(1)`: a 1500-tick timer at soldier `+0xa3c`) [bin].
pub const APPLE_MARK_TICKS: u64 = 1500;
/// FUN_004b0e50 [bin] [eng]
pub const NET_RADIUS: f32 = 40.0;
/// FUN_0048cc20 [bin]
pub const NET_WRIGGLE_NOISE: f32 = 200.0;
/// [bin]
pub const WRIGGLE_ODDS: u32 = 31;
/// 0x4279ab..0x427ac6 [bin]
pub const NET_TUGS: usize = 4;
/// 0x4784f6 0x478541 [bin]
pub const NET_TAKEN_TICKS: u64 = 8;
const NET_BONUS: u16 = 6;
const ALE_BONUS: u16 = 3;

/// FUN_004be0e0 FUN_004bc540 [bin]
pub const WASP_COUNT: usize = 20;
/// FUN_004bcad0 [bin]
pub const WASP_REACH: f32 = 50.0;
pub const WASP_REACH_MARKED: f32 = 150.0;
/// FUN_004bcba0 [bin]
pub const WASP_KEEP: f32 = 70.0;
pub const WASP_KEEP_MARKED: f32 = 210.0;
/// Within this the wasp lands on its target and waits `rand() % 60 + 1` ticks, then stings [bin].
pub const WASP_LAND: f32 = 10.0;
/// FUN_004bc660 0x67748c 0x4bcec0 [bin] 0x4bcaa2
pub const WASP_SPEED: f32 = 5.0;
/// 0x677484 [bin]
pub const WASP_HOVER: f32 = 50.0;
/// 0x678a9c [bin]
pub const WASP_PULL: f32 = 0.08;
/// Within this height of the nest the random heading never points down (`|Δz| < 0x14`) [bin].
pub const WASP_CLIMB: f32 = 20.0;
/// 0x4bc6c3..0x4bc71b [bin]
const WASP_JITTER: u32 = 11;
/// 0x4a29d9 [bin]
pub const STING_FLAILS: u64 = 2;

/// FUN_004b9220 FUN_004a7e90 [bin]
pub const COINS_PER_PURSE: usize = 5;
/// Sprites kept for alms [eng].
pub const ALMS_COIN_POOL: usize = 32;
/// [bin]
pub const COIN_VALUE: i32 = 10;
/// Fallback drunkenness per ale when profile `+0x50` is unavailable; real soldiers read
/// `Npc::ale_drunk` from `profile.cpf` section 4 `+0x50` (`0x4a416a`), capped at 100 [bin].
pub const ALE_DRUNK: u8 = 50;
/// [eng] 0x49a214 FUN_00462730 FUN_00462920 FUN_005bb520 FUN_005bdd30 [bin] [data]
pub const ALE_OFFSET: f32 = 25.0;

/// 0x49fa20 FUN_00482150 [bin]
pub const CLOVER_HEALTH: i32 = 5;
/// FUN_004a05a0 FUN_004e3260 [bin]
pub const CLOVER_RESTORED_HEALTH: i32 = 50;

pub const PROP_STAND: u16 = 195;
pub const PROP_FLY: u16 = 196;
pub const PROP_LYING: u16 = 197;
/// Net: 221 falling over the victims (44 ticks), 222 holding them (loop), 224 torn / failed.
pub const NET_FALL: u16 = 221;
pub const NET_HOLD: u16 = 222;
pub const NET_TORN: u16 = 224;
/// 0x478487 [bin]
pub const NET_TAKEN: u16 = 223;
/// The same for a torn net (`+0x1c4`, `0x478447`) [bin].
pub const NET_TORN_TAKEN: u16 = 226;
/// 0x4b0d98 [bin]
pub const NET_TORN_LIE: u16 = 225;
pub const WASP_ANIM: u16 = 190;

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

impl Bin for Prop {
    fn write(&self, w: &mut BinWriter) {
        w.u8(self.tag());
    }
    fn read(r: &mut BinReader<'_>) -> anyhow::Result<Self> {
        Prop::from_tag(r.u8()?)
    }
}

record!(Items { pool, nets, wasps, nests, ales, coins });
record!(NetItem { sprite, pos, victims, since, gone_at, taker, slide });
record!(Wasp { sprite, pos, vel, nest, target, retarget_at, landed, born, shooter });
record!(Nest { sprite, pos });
record!(Placed { sprite, pos, beggar_ignored });

pub fn missile_prop(kind: Missile) -> Prop {
    use Missile::*;
    match kind {
        Arrow | Apple => Prop::Apple,
        Stone => Prop::Stone,
        Purse => Prop::Purse,
        Net => Prop::Net,
        Nest => Prop::Nest,
        Coin => Prop::Coin,
    }
}

/// FUN_004b4260 [bin]
pub fn solver_steps(height: f32, gravity: f32) -> u64 {
    let mut sum = 0.0;
    let mut n = 0u64;
    while sum < height && n < 1000 {
        n += 1;
        sum += n as f32 * gravity * 16.02;
    }
    2 * n.max(1)
}

/// FUN_004b44b0 0x4b52b2 0x4b82e0 [bin]
pub const SEGMENT_TICKS: u64 = 4;

/// FUN_004b4260 [bin] 0x49efbd 0x4b42c4
pub fn flight(kind: Missile) -> (u64, f32) {
    use Missile::*;
    let (h, g) = match kind {
        Arrow | Stone => return (1, 0.1),
        Apple => (15.0, 0.8),
        Purse => (15.0, 0.2),
        Net => (30.0, 0.6),
        Nest => (50.0, 0.5),
        Coin => (3.0, 0.1),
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
    pub taker: Option<usize>,
    /// Its way to him, map pixels per tick (`+0x6c`).
    pub slide: (f32, f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wasp {
    pub sprite: usize,
    pub pos: (f32, f32, f32),
    /// Heading per tick (map x, y, height), recomputed at each retarget (`+0x16c`, save v19) [bin].
    pub vel: (f32, f32, f32),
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
    pub pos: (f32, f32, f32),
}

/// FUN_004a5fe0 FUN_004a7e90
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub sprite: usize,
    pub pos: (f32, f32),
    /// FUN_004a06e0 0x48eb6d 0x489b30 [bin]
    pub beggar_ignored: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Items {
    pub pool: Vec<(Prop, usize)>,
    pub nets: Vec<NetItem>,
    pub wasps: Vec<Wasp>,
    pub nests: Vec<Nest>,
    pub ales: Vec<Placed>,
    pub coins: Vec<Placed>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeenItem {
    Ale,
    Coin,
}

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
    // [eng]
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
            .and_then(|f| Rhs::load_shared(&f).ok());
        let Some(rhs) = rhs else {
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

    /// FUN_004b9220 FUN_004f9170 [bin]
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
        self.world.bonuses.spawn_coin_drop(p.sprite, pos, self.top_layer(pos), COIN_VALUE as u16);
    }

    /// 0x4b0a90 FUN_004b0e50 0x4b09f0 [bin] 0x4b1064..0x4b10ba 0x4b11b0 0x4a5690 0x4a5680 0x4b0f70..0x4b0f9e
    /// FUN_00470ce0 0x4b0fa1..0x4b0fb1 FUN_0049d4f0 0x4b0fb3..0x4b0fbe
    pub(super) fn net_landed(&mut self, p: &Projectile, at: (f32, f32, f32)) {
        let now = self.actions.now;
        let pos = (at.0, at.1 - at.2);
        let under = |s: &Scene, i: usize| wasp_dist(s.foot3(i), at) < NET_RADIUS;
        // 0x4b0a75 [bin]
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
        // FUN_004b0e50 0x4b0f6a..0x4b0fbe 0x4b1064..0x4b10ba FUN_00470ce0 [bin]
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
        // 0x4b0e6d [bin]
        let broken = broken_by_npc || broken_by_hero || self.net_crumples(at);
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

    /// The floor a thing thrown to `pos` lies on: the topmost there.
    fn top_layer(&self, pos: (f32, f32)) -> u16 {
        self.nav.as_ref().and_then(|n| Some(n.areas[n.resolve(pos, None, 32)?.0].layer)).unwrap_or(0)
    }

    /// A net stays on the ground: its update `0x4b0a90` never ends it [bin].
    /// 0x4b14a0 0x47854c
    fn net_lies(&mut self, sprite: usize, pos: (f32, f32)) {
        if sprite != usize::MAX {
            let layer = self.top_layer(pos);
            if let Some(b) = self
                .world
                .bonuses
                .bonuses
                .iter_mut()
                .find(|b| !b.collected && b.sprite == Some(sprite))
            {
                b.x = pos.0.round().clamp(0.0, u16::MAX as f32) as u16;
                b.y = pos.1.round().clamp(0.0, u16::MAX as f32) as u16;
                b.layer = layer;
            } else {
                self.world.bonuses.spawn_item_drop(NET_BONUS, sprite, pos, layer);
            }
        }
    }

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
        self.break_off_acts(v);
        let Some(dir) = self.actions.npcs.get(&v).map(|n| n.dir) else {
            return;
        };
        let Some(n) = self.actions.npcs.get_mut(&v) else {
            return;
        };
        n.netted = Some(net);
        n.recover_at = None;
        self.drop_weapon(v);
        self.play(v, ids::NETTED, dir, false);
        self.ai.set_item_state(v, crate::ai::main_state::WONDERING, crate::ai::sub::UNDER_NET, u64::MAX);
    }

    /// 0x4783c4..0x478500 [bin]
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

    /// A hero's pickup (element 0x54) of a net broken off is completed at once: the net goes, its victims are
    /// free and he has it (`FUN_00479970`) [bin].
    pub(super) fn net_pickup_broken_off(&mut self, h: usize, bonus: usize) {
        let Some(net) = self.world.bonuses.bonuses.get(bonus).and_then(|b| b.sprite) else { return };
        if self.actions.items.nets.iter().any(|n| n.sprite == net && n.gone_at.is_none()) {
            self.world.bonuses.collect_applied(h, bonus, &mut self.sprites);
        }
        self.take_net_now(net, h);
    }

    /// Clear what NPC `i` was about to do. An abort runs down the whole chain (`0x5853d9..0x58541a`), so whoever is taking a
    /// net off, even still at the tugs, has it off at once: `FUN_00479970` is the abort of every human [bin].
    pub(crate) fn break_off_acts(&mut self, i: usize) {
        let Some(n) = self.actions.npcs.get_mut(&i) else { return };
        let running = n.running.take().map(|r| r.effect);
        let net = running.into_iter().chain(std::mem::take(&mut n.acts).into_iter().map(|a| a.effect)).find_map(|e| match e {
            NpcEffect::FreeNet { net } => Some(net),
            _ => None,
        });
        if let Some(net) = net {
            self.take_net_now(net, i);
        }
    }

    fn take_net_now(&mut self, net: usize, taker: usize) {
        self.free_net(net, taker);
        let now = self.actions.now;
        if let Some(n) = self.actions.items.nets.iter_mut().find(|n| n.sprite == net && n.taker == Some(taker)) {
            n.gone_at = Some(now);
        }
    }

    /// Point of character `i`'s current animation group (`FUN_005bb520`), his feet without one [bin].
    fn hands_of(&self, i: usize) -> (f32, f32) {
        let at = self.feet_of(i);
        let Some(s) = self.sprites.get(i) else { return at };
        let (p, a) = (s.group().point, s.object().anchor);
        if p == (0, 0) { at } else { (at.0 + p.0 as f32 - a.0 as f32, at.1 + p.1 as f32 - a.1 as f32) }
    }

    /// 0x478525..0x478554 0x4d88e0 0x4b1270 [bin]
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

    /// 0x48af40 0x4b14a0 [bin]
    pub fn net_to_take(&self, h: usize, v: usize) -> Option<usize> {
        let net = self.net_of(v).filter(|_| h != v)?;
        let b = self.world.bonuses.bonuses.iter().find(|b| !b.collected && b.sprite == Some(net))?.index;
        self.can_collect_bonus(h, b).then_some(b)
    }

    /// 0x4b1270 FUN_00464630 0x42d930..0x42d981 [bin]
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
        let len = self.play(v, ids::GET_UP, dir, true).max(1);
        self.actions.npcs.get_mut(&v).unwrap().recover_at = Some(now + len);
        // `0x42d930..0x42d981` (`EVENT-NET-AWAY 0x1e`): view mode 1, `(2, 0x1e WONDERING_LOOKING_1)`, timer 30 [bin].
        self.ai.set_item_state(
            v,
            crate::ai::main_state::WONDERING,
            crate::ai::sub::WONDERING_LOOKING_1,
            now + len + crate::ai::WONDER_LOOK_TICKS,
        );
    }

    // Victims remain netted during the eight-tick slide. A new rescue order must
    // not inherit the first taker's deadline.
    pub(super) fn net_being_taken(&self, sprite: usize) -> bool {
        self.actions.items.nets.iter().any(|n| n.sprite == sprite && n.gone_at.is_some())
    }

    pub fn net_of(&self, i: usize) -> Option<usize> {
        self.actions
            .npcs
            .get(&i)
            .and_then(|n| n.netted)
            .or_else(|| self.actions.heroes.get(&i).and_then(|h| h.netted))
    }

    /// FUN_004be0e0 FUN_004bc540 0x678a0c [bin]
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

    /// FUN_004bcad0 FUN_004bcba0 [bin]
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
            // FUN_004bcad0 FUN_004bcba0 0x4bccfd..0x4bcd1f [bin]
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

    /// 0x4a2590 0x4a29d1..0x4a2a8a 0x410b74 FUN_00486f30 FUN_0048d790 0x48d8bd [bin]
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
        self.break_off_acts(t);
        self.drop_weapon(t);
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
                // [bin]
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
                // 0x4b0d22 [bin]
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
                // [bin]
                if self.item_rand() % WRIGGLE_ODDS == 0 {
                    let dir = (self.item_rand() % 16) as u8;
                    self.play(v, ids::NETTED, dir, false);
                    let p = self.feet_of(v);
                    let z = self.foot3(v).2;
                    // 0x478238 FUN_00475bd0 [bin] FUN_00433830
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

    /// 0x4bcec0 [bin] FUN_004bcad0 FUN_004bc660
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
            // [eng]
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
                // 0x4bcaa2 [bin]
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

    /// FUN_00478c20 [bin]
    fn wasp_aim(&self, t: usize) -> (f32, f32, f32) {
        let p = self.foot3(t);
        (p.0, p.1, p.2 + self.throw_aim_height(t))
    }

    /// FUN_004bc660 [bin] FUN_004eff80
    fn wasp_heading(&mut self, w: &Wasp, target: Option<usize>) -> Option<(f32, f32, f32)> {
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

    /// 0x496510 [bin] FUN_004a5fe0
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
        // Ale stays until a soldier drinks it (update `0x4a6060`) or a hero with the ale slot and room
        // takes it back (`0x4b26a0`, `FUN_004b2420`) [bin].
        let layer = self.sprites[h].motion.as_deref().map_or(0, |m| m.layer);
        self.world.bonuses.spawn_item_drop(ALE_BONUS, sprite, pos, layer);
    }

    /// 0x489b30 [bin]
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

    pub fn item_present(&self, sprite: usize) -> bool {
        self.item_pos(sprite).is_some()
    }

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

    /// [bin]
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

    /// 0x4a3040 0x4a4152..0x4a417e [bin]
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

    /// Order 0x7e uses animation 0x7a and credits the coin on the key frame
    /// (0x4a3f8a..0x4a3fd7) [bin]. A rival can reach it first.
    pub fn npc_pick_up_coin(&mut self, i: usize, coin: usize) -> bool {
        self.npc_queue(i, &[NpcAct {
            anim: ids::SEARCH_BODY,
            face: Some(coin),
            effect: NpcEffect::TakeCoin { coin },
        }])
    }

    /// [bin]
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

    /// [bin] 0x4279ab..0x427ac6 0x473fb8 0x427afd 0x427b38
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
        self.break_off_acts(t);
        self.play(t, ids::STOPPED, dir, true);
        if let Some(n) = self.actions.npcs.get_mut(&t) {
            n.recover_at = Some(now + len + 2);
        }
    }

    /// FUN_005861c0 `0x47aeb6` [bin]
    pub(crate) fn strangle(&mut self, h: usize, t: usize) {
        let Some(n) = self.actions.npcs.get(&t) else {
            return;
        };
        if n.down() || ground_dist(self.feet_of(h), self.feet_of(t)) > PUNCH_EXEC_REACH {
            return;
        }
        let health = n.health.clamp(1, u16::MAX as i32) as u16;
        self.on_hit(t, Some(h), Hit { health, ko: 0 });
    }
}

/// 0x49795b..0x497b15
impl Scene {
    /// FUN_0049d590 FUN_0049d5e0 [bin]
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

    /// FUN_004a78c0 FUN_004b2420 FUN_004a7240 FUN_0049d4f0 [bin] FUN_0049fbf0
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

    /// Returns false when he cannot take it.
    /// 0x49795b FUN_0049fbf0 0x497989 FUN_00450b60
    pub fn pick_up_bonus(&mut self, h: usize, bonus: usize) -> bool {
        if !self.can_collect_bonus(h, bonus) {
            return false;
        }
        let b = &self.world.bonuses.bonuses[bonus];
        let drop_sprite = self.world.bonuses.is_dynamic(bonus).then_some(b.sprite).flatten();
        match crate::world::bonus_effect(b.kind, b.value) {
            Some(crate::world::BonusEffect::AddItem { item_id, amount }) => {
                let Some((slot, room)) = self.bonus_slot_room(h, item_id) else { return false };
                // 0x478525 [bin]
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

    pub fn clovers(&self) -> i32 {
        self.world.bonuses.clovers
    }

    /// Hero `h` was saved by a clover and lies knocked out until the end of the mission.
    pub fn hero_lucky(&self, h: usize) -> bool {
        self.world.bonuses.lucky.contains(&h)
    }

    /// 0x447030 0x49fbb0 FUN_004c8120 0x5d8dfa..0x5d8eb2 [bin]: the guard who set the hero's `+0x5e8`.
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

    /// 0x5d8353 FUN_004a05a0 FUN_00464630 [bin]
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

    /// Returns true when the blow must not kill (the caller then sets `CLOVER_HEALTH` / `KO_METER_MAX` and
    /// knocks him out).
    /// 0x49fa20 0x49b9c0
    pub(crate) fn clover_saves(&mut self, h: usize, hit: Hit) -> bool {
        let Some(hero) = self.actions.heroes.get(&h) else { return false };
        if hero.state == Some(NpcState::Dead) || hit.health == 0 || hero.health > i32::from(hit.health) {
            return false;
        }
        // [eng] a lucky hero who is up again (only a script can stand him up) is no longer protected.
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

    /// 0x49b9c0 [bin]
    fn hold_lucky_heroes(&mut self) {
        let lucky: Vec<usize> = self.world.bonuses.lucky.iter().copied().collect();
        for h in lucky {
            let Some(hero) = self.actions.heroes.get_mut(&h) else { continue };
            if matches!(hero.state, Some(NpcState::KnockedOut { .. })) {
                hero.ko_meter = KO_METER_MAX;
            } else {
                // [eng] the flag is only meaningful while he lies down.
                self.world.bonuses.lucky.remove(&h);
            }
        }
    }

    /// FUN_004e3260 FUN_004a05a0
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
}
