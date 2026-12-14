//! Hero actions and combat. Effects fire at the animation key frame. See notes/actions.md for Game.exe
//! evidence.
//! Values marked [inf] are estimates.
//! Key frame — FUN_005b7720
//! Punch and bow — FUN_00475bd0 FUN_00586210 FUN_0047bb60
//! Carrying bodies — 0x574a70 0x574db0
//! Hit reactions — FUN_004748f0 FUN_00474ad0

#[cfg(test)]
mod combat_tests;
#[cfg(test)]
mod item_tests;
pub mod ids;
pub mod bush;
pub mod disguise;
pub mod flight;
mod shoot_walk;
pub mod items;
pub mod legup;
pub mod quick;
pub mod shield;
pub mod stats;
pub mod sword;
#[cfg(test)]
mod tests;

use crate::anim::{self, AnimTable, dir_from_vector};
use crate::formats::actors::ActorKind;
use crate::formats::rhs::{Rhs, RhsGroup};
use crate::gamedata::GameData;
use crate::scene::{Scene, Sprite, SpriteKind};
use crate::save::codec::{BinReader, BinWriter};
use stats::{PcStats, Stats};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

/// Ground distance of one screen pixel in y (`1 / ISO_Y`, as in the game's distance checks).
pub const Y_STRETCH: f32 = 1.0 / anim::ISO_Y;
/// FUN_00471c00
pub const KO_DOWN_THRESHOLD: u16 = 69;
pub const KO_UP_THRESHOLD: u16 = 30;
pub const KO_METER_MAX: u16 = 300;
/// Fallback recovery period in ticks. 0x49ff60 [bin + data]. Hit scale uses current health (0x49f500).
const PC_KO_PERIOD: u16 = 64;
const DEFAULT_KO_PERIOD: u16 = 25;
const DEFAULT_KO_SCALE: u16 = 100;
/// Approach in ground pixels. FUN_004e0550 0x4e06bf..0x4e0756 [bin + data]
pub const PUNCH_REACH: f32 = 30.0;
/// Maximum punch / strangle execution distance at the key frame (`FUN_0047ac90` `0x47aeb6`,
/// `[0x6775c4] = 1600.0` = `40²` px) [bin].
pub const PUNCH_EXEC_REACH: f32 = 40.0;
/// Pursuit uses ticks, ground pixels, arrival and stride ratios. FUN_0046dae0 0x3f99999a [bin]
const AIM_TICKS: u64 = 25;
const AIM_MOVED: i32 = 10;
const ARRIVE_FACTOR: f32 = 1.05;
const PURSUIT_SPEED: f32 = 1.2;
/// Reach for lifting / tying up a body: `FUN_00483500` approaches to 39 px (`FUN_0049c7f3` /
/// `FUN_0047b56a` execution check = 40 px) [bin].
pub const BODY_REACH: f32 = 39.0;
/// FUN_00483500 FUN_0049ffe0 [bin: value; inf: that it is the approach distance]
pub const REVIVE_REACH: f32 = 40.0;
/// 0x48c243 [bin + data]
pub const SKILL_TIE: u32 = 0x1b;
/// 0x48c1c4 [bin + data]
pub const SKILL_FINISH: u32 = 0x1d;
/// 0x48c20b 0x47ac90 [bin]
pub const FINISH_REACH: f32 = 40.0;
const FINISH_CHECK_REACH: f32 = 45.0;
/// FUN_0049d560 FUN_00483500 [bin + data]
pub const SKILL_REVIVE: u32 = 24;
/// FUN_005460c0 FUN_004ddfb0 FUN_004df550 [bin + data]
pub const ITEM_HEAL: u32 = 16;
/// Approach distance in ground pixels. FUN_004df550 FUN_004a0020 [bin: value; inf: meaning]
pub const HEAL_REACH: f32 = 45.0;
/// FUN_00484360 [bin]
pub const HEAL_AMOUNT: i32 = 75;
pub const HEAL_CAP: i32 = 100;
/// Fallback max bow range (`profile.cpf` section 2 `FUN_004500a0`: Robin / Archer / Crossbowman
/// = 400, Marian / MerryManA / MerryManBow = 250; see [`Scene::shoot_range_of`]) [bin + data].
pub const SHOOT_RANGE: f32 = 400.0;
/// FUN_004a16c0 0x4a1737 0x43acf333 0x677b68 [bin]
pub const THROW_RANGE: f32 = 345.9;
/// FUN_004a16c0 0x4a172d 0x4366999a 0x677b68 [bin]
pub const CATAPULT_RANGE: f32 = 230.6;
/// FUN_004a16c0 0x677b68 0x4a17a4 0x4a182f [bin]
pub const THROW_Y_STRETCH: f32 = 1.33;
/// Downhill angle in radians. FUN_004a16c0 0x4a173f 0x3dcccccd [bin]
const THROW_DOWNHILL_SLOPE: f32 = 0.1;
/// 0x677b60 FUN_0047b8a0 [bin]
const BOW_DOWNHILL_SLOPE: f32 = 0.3;
/// Fallback arrow health damage when `profile.cpf` section 2 is unavailable.
/// 0x4a68e0 0x4502e0 0x473976 [bin]
pub const ARROW_DAMAGE: u16 = 100;
/// FUN_004b7b30 0x4b7e25 0x6774e4 [bin]
pub const ARROW_HIT_RADIUS: f32 = 15.0;
/// Brief knockdown immunity after `GET_UP` completes (~1.4s at 25 Hz) so a hero rising under a
/// knight is not immediately re-swept back down on frame 1 in a fall/get-up loop **[inf]**.
const KNOCK_GRACE_TICKS: u64 = 35;
/// Maximum melee distance (ground px) at which an idle standing hero auto-counterattacks a hostile
/// melee attacker **[inf]**.
const AUTO_COUNTER_RANGE: f32 = 120.0;
/// Limit pursuit in ground pixels to avoid chasing retreating foes into ambushes [inf].
pub const AUTO_MELEE_MAX_RANGE: f32 = 70.0;
/// Cadence wait between automatic follow-up swings (~0.48s at 25 Hz) so auto-continue never
/// outperforms manual combat timing **[inf]**.
pub const AUTO_MELEE_CADENCE_TICKS: u64 = 12;
/// [inf: Robin, Marian and the bow merry men have 1]
pub const ITEM_BOW: u32 = 1;
/// FUN_0049d4f0
pub const ITEM_STRONG_PUNCH: u32 = 3;
/// Robin's knock-out item: map-click modes 2 and 3 both run `FUN_004e0550` (element 0x56, approach
/// 12), the same punch as item 3 without the strong-punch KO [bin].
pub const ITEM_KNOCKOUT: u32 = 2;
/// FUN_004df950 FUN_0049f080 0x678800 [bin]
pub const ITEM_PURSE: u32 = 4;
/// FUN_004dfb50 FUN_0049eeb0 0x67890c [bin]
pub const ITEM_CATAPULT: u32 = 5;
/// FUN_004df7b0 FUN_0049ece0 0x6781f8 [bin]
pub const ITEM_APPLE: u32 = 11;
/// FUN_004e14a0 [bin]
pub const ITEM_FOOD: u32 = 13;
/// FUN_004e14a0 [bin]
pub const ITEM_MEAT: u32 = 14;
/// FUN_004e1630 [bin]
pub const ITEM_WHISTLE: u32 = 20;
/// 0x496510 [bin]
pub const MEAT_HEALTH: i32 = 80;
pub const FOOD_HEALTH: i32 = 40;
/// FUN_0048cca0 FUN_0048cc20 [bin]
pub const WHISTLE_RADIUS: f32 = 400.0;
/// FUN_004b9220 [bin]
pub const PURSE_RADIUS: f32 = 200.0;
/// 0x4baa30 [bin: values; inf: health 10, KO 100]
pub const STONE_HIT: Hit = Hit { health: 10, ko: 100 };
/// FUN_004df330 FUN_004a0020 FUN_005861c0 [bin]
pub const ITEM_STRANGLE: u32 = 8;
/// FUN_004a0020 [bin]
pub const STRANGLE_REACH: f32 = 25.0;
/// FUN_004e0030 0x496510 FUN_004a5fe0 FUN_0048c5b0 [bin]
pub const ITEM_ALE: u32 = 12;
/// FUN_004dfe70 FUN_0049f380 0x6785dc [bin]
pub const ITEM_NET: u32 = 17;
/// FUN_004dfcf0 FUN_0049f210 0x678aa0 [bin]
pub const ITEM_WASPS: u32 = 19;
/// FUN_0049f080 FUN_00450b60 [bin]
pub const PURSE_COST: i32 = 50;
/// KO damage of a punch: with item 3, without it, and by a non-player character (`FUN_00475bd0` 0x2e).
pub const PUNCH_KO_STRONG: u16 = 150;
pub const PUNCH_KO: u16 = 80;
/// Default health of civilians and generic humans (`0x486453`: `mov word ptr [esi+0x4c8], 0x64`) [bin].
pub const DEFAULT_HEALTH: u16 = 100;
/// Health of player characters (band member `+0x14`, initialized to 100 by `0x55bc30` / `0x55bc90`) [bin].
pub const HERO_HEALTH: u16 = 100;
/// FUN_00481ef0 0x482033..0x482072 [bin]
pub const STRIKE_SLACK: f32 = 0.0;
const ARROW_POOL: usize = 8;
/// [inf]
const ARROW_STUCK_TICKS: u64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hit {
    pub health: u16,
    pub ko: u16,
}

fn add_ko_damage(meter: &mut u16, damage: u16, scale: u16) {
    let scale = scale.max(1) as u32;
    let added = u32::from(damage) * 100 / scale;
    *meter = (u32::from(*meter) + added).min(u32::from(KO_METER_MAX)) as u16;
}

fn tick_ko_meter(meter: &mut u16, countdown: &mut u16, period: u16, held: bool) {
    if held && *meter < KO_UP_THRESHOLD {
        *meter = KO_UP_THRESHOLD;
    }
    if period == 0 {
        return;
    }
    if *meter != 0 {
        if *countdown == 0 {
            *meter -= 1;
            *countdown = period;
        } else {
            *countdown -= 1;
        }
    }
    if held && *meter < KO_UP_THRESHOLD {
        *meter = KO_UP_THRESHOLD;
    }
}

fn ko_recovery_ticks(meter: u16, countdown: u16, period: u16) -> u64 {
    if meter < KO_UP_THRESHOLD {
        return 0;
    }
    if period == 0 {
        return u64::MAX;
    }
    u64::from(countdown)
        .saturating_add(1)
        .saturating_add(u64::from(meter - KO_UP_THRESHOLD).saturating_mul(u64::from(period) + 1))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcState {
    Active,
    /// Knocked out; `until` is the predicted recovery tick and can be postponed while tied/carried.
    KnockedOut {
        until: u64,
    },
    Dead,
}

/// Why a noise was made; the AI turns these into hearing checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseKind {
    Punch,
    Bowstring,
    ArrowImpact,
    BodyDrop,
    /// Kept so the save tag 4 still decodes.
    /// [eng]
    Sword,
    /// 0x48ec70 FUN_0048cca0 0x48ed82 FUN_004748f0 0x47490e FUN_00474ad0 0x474aee FUN_00474d60 0x474de7
    /// FUN_00483d90 0x483dbb [bin]
    Cry,
}

impl NoiseKind {
    /// FUN_0048cc20 0x48cc64 [bin]
    pub fn radius(self) -> f32 {
        match self {
            // NPC hit / KO / death cry (`vfunc +0x164` = `0x48ec70` at `0x48ed82`): noise type 7 = 70 [bin].
            NoiseKind::Punch => 70.0,
            // 0x48cca0/0x48ce80 0x46f31a/37/54 0x478238 0x48ed82 0x497c4c 0x4b0a75 0x4b82c7 0x4b87c4 0x4b941f
            // 0x48cea4 0x5711e5 FUN_0047bb60 [bin] [eng]
            NoiseKind::Bowstring => 60.0,
            // 0x4b82c7 [bin]
            NoiseKind::ArrowImpact => 50.0,
            // 0x4b0a75 [bin]
            NoiseKind::BodyDrop => 70.0,
            // 0x48cca0 [bin] 0x46f290 [eng]
            NoiseKind::Sword => 200.0,
            NoiseKind::Cry => 70.0,
        }
    }

    /// FUN_0048cca0 FUN_00433830
    pub fn game_type(self) -> u8 {
        match self {
            NoiseKind::BodyDrop | NoiseKind::Cry => noise_type::CRY,
            NoiseKind::ArrowImpact => noise_type::ARROW_IMPACT,
            // [bin]
            NoiseKind::Punch | NoiseKind::Bowstring | NoiseKind::Sword => noise_type::NONE,
        }
    }
}

/// FUN_0048cca0 FUN_0048cc20 [bin]
pub mod noise_type {
    /// 0x4b87c4
    pub const PROJECTILE_IMPACT: u8 = 0;
    /// 0x4b0a75
    pub const NET_LANDING: u8 = 1;
    /// 0x4b82c7
    pub const ARROW_IMPACT: u8 = 2;
    /// FUN_0048cec0
    pub const FOOTSTEPS: u8 = 3;
    /// The same noise while the hero has melee opponents (count `+0x268 != 0`, `0x488ad9..0x488af4`):
    /// handled like [`FOOTSTEPS`], but with attention rank 9 instead of 2 (`0x439004`).
    pub const FIGHT_STEPS: u8 = 0xd;
    /// Startled animal calls (`0x46f290`: animal kind `+0x1d0` 1 / 5 / 3 → 4 / 5 / 6), 500 / 200 / 200.
    pub const ANIMAL_1: u8 = 4;
    pub const ANIMAL_5: u8 = 5;
    pub const ANIMAL_3: u8 = 6;
    /// 0x48ed82
    pub const CRY: u8 = 7;
    /// 0x478238
    pub const NET_WRIGGLE: u8 = 8;
    /// 0x4b941f
    pub const PURSE: u8 = 9;
    /// 0x497c4c
    pub const WHISTLE: u8 = 10;
    /// 0x5711e5
    pub const SCRIPT_400: u8 = 0xb;
    pub const SCRIPT_500: u8 = 0xc;
    pub const NONE: u8 = 0xff;
}

#[derive(Debug, Clone, PartialEq)]
pub enum ActionEvent {
    Hit {
        tick: u64,
        target: usize,
        source: Option<usize>,
        hit: Hit,
    },
    KnockedOut {
        tick: u64,
        target: usize,
        until: u64,
    },
    Died {
        tick: u64,
        target: usize,
    },
    WokeUp {
        tick: u64,
        target: usize,
    },
    Tied {
        tick: u64,
        target: usize,
        by: usize,
    },
    PickedUp {
        tick: u64,
        target: usize,
        by: usize,
    },
    Dropped {
        tick: u64,
        target: usize,
        by: usize,
    },
    Noise {
        tick: u64,
        pos: (f32, f32),
        kind: NoiseKind,
        radius: f32,
        source: usize,
    },
    ArrowShot {
        tick: u64,
        by: usize,
        target: usize,
    },
    ArrowLanded {
        tick: u64,
        pos: (f32, f32),
        hit: Option<usize>,
    },
    Crouched {
        tick: u64,
        hero: usize,
        crouched: bool,
    },
    Cancelled {
        tick: u64,
        hero: usize,
    },
    Strike {
        tick: u64,
        by: usize,
        target: usize,
        slot: usize,
        health: u16,
        ko: u16,
        parried: bool,
    },
    Awakened {
        tick: u64,
        target: usize,
        by: usize,
    },
    Stole {
        tick: u64,
        target: usize,
        by: usize,
        amount: i32,
    },
    Healed {
        tick: u64,
        target: usize,
        by: usize,
        amount: i32,
    },
    MissileLanded {
        tick: u64,
        kind: Missile,
        pos: (f32, f32),
        hit: Option<usize>,
    },
    Splash { tick: u64, pos: (f32, f32) },
    Whistled {
        tick: u64,
        by: usize,
    },
    /// FUN_00481d40
    Exhausted {
        tick: u64,
        sprite: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeardKind {
    /// Hearing noise type 10 (the whistle): `FUN_00433830` → (3, 0x52 SEEKING-JUST-WATCHING), 60 ticks.
    Whistle,
    /// Hearing noise type 9 (a purse landing): `FUN_00433830` → (2, 0x1d WONDERING-WATCHING), 50 ticks.
    Purse,
    /// FUN_0042e450
    Apple,
}

/// FUN_0048cca0
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub pos: (f32, f32),
    pub z: f32,
    pub radius: f32,
    pub source: usize,
    pub kind: HeardKind,
    pub to: Option<usize>,
}

/// FUN_0048cca0
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Noise {
    pub pos: (f32, f32),
    pub z: f32,
    pub radius: f32,
    pub source: usize,
    pub game_type: u8,
}

/// Noises and hits of the last action step; the AI reads them on the next tick (cleared at the start of
/// every `step_actions`).
#[derive(Debug, Clone, Default)]
pub struct Stimuli {
    /// FUN_0048cca0
    pub noises: Vec<Noise>,
    /// (victim, attacker).
    pub hits: Vec<(usize, Option<usize>)>,
    pub heard: Vec<Heard>,
    /// Unlike the other stimuli it persists until the AI reads it.
    /// FUN_00481d40
    pub exhausted: Vec<usize>,
    /// 0x4a69d9
    pub arrow_hits: Vec<ArrowHit>,
}

/// FUN_004a68e0 0x4a69d9 [bin]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrowHit {
    pub victim: usize,
    pub shooter: usize,
    /// Where the shooter stood when the arrow left the bow (arrow `+0x118`, written at `0x47c0dc`).
    pub from: (f32, f32),
    pub layer: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcEffect {
    None,
    Strike {
        target: usize,
        slot: usize,
    },
    Arrow {
        target: usize,
    },
    Wake {
        target: usize,
    },
    Drink {
        ale: usize,
    },
    FreeNet {
        net: usize,
    },
}

#[derive(Debug, Clone, Copy)]
struct NpcAct {
    anim: u16,
    face: Option<usize>,
    effect: NpcEffect,
}

#[derive(Debug, Clone, Copy)]
struct NpcRun {
    anim: u16,
    start: u64,
    key: Option<u64>,
    len: u64,
    effect: NpcEffect,
    fired: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Punch,
    Shoot,
    Tie,
    /// [bin]
    Finish,
    Carry,
    /// FUN_004820e0
    Sword,
    Search,
    Pickpocket,
    /// FUN_00483500
    Revive,
    /// FUN_004df550
    Heal,
    ThrowApple,
    Catapult,
    ThrowPurse,
    EatMeat,
    Whistle,
    ThrowNet,
    ThrowWasps,
    SetAle,
    Strangle,
    Shield,
    LegUp,
    Disguise,
    Spy,
}

impl Order {
    pub fn item(self) -> Option<u32> {
        Some(match self {
            Order::ThrowApple => ITEM_APPLE,
            Order::Catapult => ITEM_CATAPULT,
            Order::ThrowPurse => ITEM_PURSE,
            Order::EatMeat => ITEM_MEAT,
            Order::Whistle => ITEM_WHISTLE,
            Order::ThrowNet => ITEM_NET,
            Order::ThrowWasps => ITEM_WASPS,
            Order::SetAle => ITEM_ALE,
            Order::Strangle => ITEM_STRANGLE,
            _ => return None,
        })
    }
    /// Orders aimed at a ground point rather than a character.
    pub fn targets_ground(self) -> bool {
        matches!(self, Order::ThrowPurse | Order::ThrowNet | Order::ThrowWasps | Order::Shield)
    }
    pub fn on_self(self) -> bool {
        matches!(self, Order::EatMeat | Order::Whistle | Order::SetAle | Order::LegUp | Order::Disguise | Order::Spy)
    }
    /// Items without ammunition: the whistle and the strangle (their slot counts are 0, and their key
    /// frames use none) [bin + data].
    pub fn uses_no_charge(self) -> bool {
        matches!(self, Order::Whistle | Order::Strangle)
    }
}

macro_rules! save_tags {
    ($ty:ident { $($variant:ident = $tag:literal),+ $(,)? }) => {
        impl $ty {
            pub(crate) fn tag(self) -> u8 {
                match self { $(Self::$variant => $tag,)+ }
            }

            pub(crate) fn from_tag(tag: u8) -> anyhow::Result<Self> {
                match tag {
                    $($tag => Ok(Self::$variant),)+
                    t => anyhow::bail!("unknown {} tag {t}", stringify!($ty)),
                }
            }
        }
    };
}

save_tags!(Order {
    Punch = 0, Shoot = 1, Tie = 2, Carry = 3, Sword = 4, Search = 5, Pickpocket = 6,
    Revive = 7, Heal = 8, ThrowApple = 9, Catapult = 10, ThrowPurse = 11, EatMeat = 12,
    Whistle = 13, ThrowNet = 14, ThrowWasps = 15, SetAle = 16, Strangle = 17,
    Shield = 20, LegUp = 21, Disguise = 22, Spy = 23, Finish = 24,
});
save_tags!(NoiseKind { Punch = 0, Bowstring = 1, ArrowImpact = 2, BodyDrop = 3, Sword = 4, Cry = 5 });
save_tags!(Missile { Arrow = 0, Apple = 1, Stone = 2, Purse = 3, Net = 4, Nest = 5, Coin = 6 });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missile {
    Arrow,
    Apple,
    Stone,
    Purse,
    Net,
    Nest,
    /// FUN_004a7e90
    Coin,
}

#[derive(Debug, Clone)]
pub struct Npc {
    pub health: i32,
    pub max_health: u16,
    pub ko_meter: u16,
    pub ko_countdown: u16,
    pub ko_period: u16,
    pub ko_scale: u16,
    pub state: NpcState,
    pub tied: bool,
    pub carried_by: Option<usize>,
    pub dir: u8,
    /// Money carried (OILE / BORG `wealth`, script property 1 / `+0x4f0`).
    pub money: i32,
    pub is_civilian: bool,
    /// Caught under the net (sprite of the net) since element 0x2c (`FUN_004b0e50`).
    pub netted: Option<usize>,
    /// FUN_004a5810 [bin]
    pub apple_until: u64,
    /// Drunkenness (soldier `+0x4c0`), raised by each ale drunk, capped at 100 [bin].
    pub drunk: u8,
    /// Soldier profile `+0x42` (`FUN_0056a7d0`): flailing orders (0xa6) queued per wasp sting [bin].
    pub wasp_stings: u16,
    /// Soldier profile `+0x50` (`FUN_0056a7d0`): drunkenness added per ale drunk, capped at 100 [bin].
    pub ale_drunk: u16,
    /// 0x4a5690 [bin]
    pub armoured: bool,
    /// 0x4a5680 [bin]
    pub rider: bool,
    /// VIP civilian (`FUN_00470ce0`: civilian profile `+0x30 == 5`): tears Stuteley's net (`0x4b0fa1`) [bin].
    pub vip_civilian: bool,
    /// Feet at the previous step and the per-tick motion since (arrow lead).
    last: Option<(f32, f32)>,
    vel: (f32, f32),
    recover_at: Option<u64>,
    pub sword: Option<usize>,
    /// [bin]
    pub bent: bool,
    acts: VecDeque<NpcAct>,
    running: Option<NpcRun>,
}

impl Npc {
    pub fn down(&self) -> bool {
        self.state != NpcState::Active || self.tied
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    None,
    Punch(usize),
    Shoot(usize),
    Lift(usize),
    Drop,
    Tie(usize),
    Finish(usize),
    PickUp(usize),
    Sword(usize, usize),
    Search(usize),
    Pickpocket(usize),
    Revive(usize),
    Heal(usize),
    Throw {
        kind: Missile,
        target: usize,
        at: (i32, i32),
    },
    Eat,
    Whistle,
    SetAle,
    Strangle(usize),
    /// FUN_00496510
    GiveMoney(usize),
}

#[derive(Debug, Clone, Copy)]
enum Step {
    /// Walk until within `reach` ground pixels of sprite `target`.
    Approach {
        target: usize,
        reach: f32,
    },
    Play {
        anim: u16,
        face: Option<usize>,
        effect: Effect,
    },
    SetCrouched(bool),
    /// Walk until within `reach` ground pixels of a map point.
    ApproachPoint {
        at: (i32, i32),
        reach: f32,
    },
}

#[derive(Debug, Clone, Copy)]
struct Running {
    anim: u16,
    start: u64,
    key: Option<u64>,
    len: u64,
    effect: Effect,
    fired: bool,
}

#[derive(Debug, Clone, Copy)]
struct Approaching {
    goal: (f32, f32),
    aimed_at: (i32, i32),
    tries: u8,
    aimed_tick: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Hero {
    pub stats: Option<PcStats>,
    pub ammo: [u16; 3],
    pub carrying: Option<usize>,
    pub health: i32,
    pub max_health: u16,
    pub ko_meter: u16,
    pub ko_countdown: u16,
    /// Recovery period: profile `+0x8e` (PC vfunc `+0xc0`). The hit scale is the current health.
    pub ko_period: u16,
    pub state: Option<NpcState>,
    pub sword: Option<usize>,
    recover_at: Option<u64>,
    flat: Option<u16>,
    /// FUN_00483d90 [bin]
    get_up: bool,
    rising: Option<u16>,
    /// FUN_00471f20 FUN_0046ad00 FUN_004646e0 FUN_005857c0 [bin]
    resume: Option<(Vec<crate::nav::PathPoint>, bool)>,
    next_strike: usize,
    steps: VecDeque<Step>,
    running: Option<Running>,
    approaching: Option<Approaching>,
    /// Tick until which standing knock-down sweeps are ignored after finishing `GET_UP` (runtime-only).
    knock_grace_until: u64,
    auto_counter: Option<usize>,
    melee_lock: Option<(usize, Order, u64)>,
    pub netted: Option<usize>,
}

impl Hero {
    pub fn action(&self) -> Option<u16> {
        self.running.map(|r| r.anim)
    }
    pub fn busy(&self) -> bool {
        !self.steps.is_empty() || self.running.is_some()
    }
    pub fn down(&self) -> bool {
        self.state.is_some_and(|s| s != NpcState::Active)
    }
    pub fn arrows(&self) -> u16 {
        self.stats
            .as_ref()
            .and_then(|s| s.slots.iter().position(|&x| x == ITEM_BOW))
            .map_or(0, |i| self.ammo[i])
    }
    pub fn heal_charges(&self) -> u16 {
        self.item_count(ITEM_HEAL)
    }
    pub fn item_count(&self, item: u32) -> u16 {
        self.stats
            .as_ref()
            .and_then(|s| s.slots.iter().position(|&x| x == item))
            .map_or(0, |i| self.ammo[i])
    }
    /// 0x496510 [bin]
    fn food_item(&self) -> Option<(u32, i32)> {
        let st = self.stats.as_ref()?;
        if st.has_item(ITEM_MEAT) {
            Some((ITEM_MEAT, MEAT_HEALTH))
        } else if st.has_item(ITEM_FOOD) {
            Some((ITEM_FOOD, FOOD_HEALTH))
        } else {
            None
        }
    }
    /// Use one charge of `item` (the PC vfunc `+0xe0(item, 1, 1)` = `FUN_0049f520`) [bin].
    fn use_item(&mut self, item: u32) -> bool {
        let Some(slot) = self
            .stats
            .as_ref()
            .and_then(|s| s.slots.iter().position(|&x| x == item))
        else {
            return false;
        };
        if self.ammo[slot] == 0 {
            return false;
        }
        self.ammo[slot] -= 1;
        true
    }
}

fn effect_item_order(e: Effect) -> Option<Order> {
    match e {
        Effect::Throw {
            kind: Missile::Apple,
            ..
        } => Some(Order::ThrowApple),
        Effect::Throw {
            kind: Missile::Stone,
            ..
        } => Some(Order::Catapult),
        Effect::Throw {
            kind: Missile::Purse,
            ..
        } => Some(Order::ThrowPurse),
        Effect::Throw {
            kind: Missile::Net,
            ..
        } => Some(Order::ThrowNet),
        Effect::Throw {
            kind: Missile::Nest,
            ..
        } => Some(Order::ThrowWasps),
        Effect::Eat => Some(Order::EatMeat),
        Effect::Whistle => Some(Order::Whistle),
        Effect::SetAle => Some(Order::SetAle),
        Effect::Strangle(_) => Some(Order::Strangle),
        _ => None,
    }
}

fn item_anim(order: Order) -> u16 {
    match order {
        Order::ThrowApple => ids::THROW_APPLE,
        Order::Catapult => ids::CATAPULT,
        Order::ThrowPurse => ids::THROW_PURSE,
        Order::EatMeat => ids::EAT_MEAT,
        Order::Whistle => ids::WHISTLE,
        Order::ThrowNet => ids::THROW_NET,
        Order::ThrowWasps => ids::THROW_WASPS,
        Order::SetAle => ids::SET_ALE,
        Order::Strangle => ids::STRANGLE,
        _ => 0,
    }
}

#[derive(Debug, Clone, Copy)]
struct Projectile {
    kind: Missile,
    sprite: usize,
    shooter: usize,
    target: usize,
    from: (f32, f32, f32),
    to: (f32, f32, f32),
    start: u64,
    ticks: u64,
    peak: f32,
    flight: Option<flight::Flight>,
    landed: Option<u64>,
    /// FUN_004a06e0 FUN_0048e870 0x48eb6d 0x489b30 [bin]
    beggar_ignored: bool,
    /// Ground position and layer of the shooter at the launch (`+0x118`, `0x47c0dc`) [bin].
    origin: ((f32, f32), u16),
}

#[derive(Debug, Clone)]
pub struct Actions {
    pub heroes: HashMap<usize, Hero>,
    pub npcs: HashMap<usize, Npc>,
    events: Vec<ActionEvent>,
    projectiles: Vec<Projectile>,
    arrow_sprites: Vec<usize>,
    pub now: u64,
    pub swords: Vec<sword::SwordProfile>,
    pub stimuli: Stimuli,
    /// Money taken by heroes in this scene (for headless checks without a script runtime).
    pub purse: i32,
    pub stolen: Vec<(usize, i32)>,
    pub npc_money_deltas: Vec<(usize, i32)>,
    pub target_arrow_hits: Vec<(usize, usize)>,
    pub auto_continue_melee: bool,
    /// 0x55dbb0 0x438710 [bin]
    pub difficulty: u8,
    /// Per-sprite direct arrow damage from `profile.cpf` section 2 (`0x4502e0`, `+0x02`).
    ranged_damage: HashMap<usize, u16>,
    /// Per-soldier base melee skill (`profile.cpf` section 4 `+0x3e`, `vfunc +0x124` = `0x4a1cc0`).
    soldier_skills: HashMap<usize, u16>,
    /// Per-soldier base ranged skill (`profile.cpf` section 4 `+0x3c`, `vfunc +0x128` = `0x4a5ba0`).
    soldier_ranged_skills: HashMap<usize, u16>,
    /// Per-soldier base tactical/intel skill (`profile.cpf` section 4 `+0x32`, `0x438600`).
    soldier_intel_skills: HashMap<usize, u16>,
    /// FUN_00438cb0 0x438eb6 [bin]
    soldier_quick_skills: HashMap<usize, u16>,
    /// 0x43cd09 [bin]
    soldier_ai_roles: HashMap<usize, u32>,
    /// Per-soldier flags byte (`profile.cpf` section 4 `+0x5c`: bit `0x10` selects 150 px vs
    /// 300 px seek radius in `0x43cd21..0x43cd44`) [bin].
    soldier_flags: HashMap<usize, u8>,
    /// Per-soldier curiosity (`profile.cpf` section 4 `+0x56`; `FUN_00438cb0` cases 0xd / 0xe) [bin].
    soldier_curiosity: HashMap<usize, u16>,
    /// Per-soldier unscaled base health (`profile.cpf` section 4 `+0x30`, `0x4a1d00` / `0x435ec6`).
    soldier_base_health: HashMap<usize, u16>,
    /// FUN_005c1dd0 [bin]
    soldier_tier: HashMap<usize, u32>,
    /// FUN_00569f40 [bin]
    ranged_profiles: Vec<stats::RangedProfile>,
    /// Per-actor 0-based index into [`Self::ranged_profiles`] (`PC +0x44 - 1` / `soldier +0x4c - 1`) [bin].
    actor_ranged: HashMap<usize, usize>,
    /// Sprites that are enemy soldiers (`vfunc +0x130 == 1`, eligible for `0x438710` scaling).
    enemy_soldiers: std::collections::HashSet<usize>,
    /// Per-PC melee skill (`profile.cpf` section 3 `+0x38`, `vfunc +0x124` = `0x48f9b0`) [bin].
    pc_skills: HashMap<usize, u16>,
    /// 0x48f9d0 0x4a1cf0 [bin]
    endurance: HashMap<usize, u16>,
    /// FUN_005c1fb0 FUN_00471b00 FUN_00481d40 [bin]
    melee_fatigue: HashMap<usize, u16>,
    /// Characters currently panting in order `0x65` (anim `101`, `FUN_00481d40`): maps sprite index
    /// to minimum animation end tick; drains `-5/tick` and holds until `melee_fatigue == 0` [bin].
    exhausted: HashMap<usize, u64>,
    /// Last feet and velocity (px per tick) of each hero, for the lead of arrows (transient).
    hero_track: HashMap<usize, ((f32, f32), (f32, f32))>,
    rng: u32,
    pub items: items::Items,
    pub shields: shield::Shields,
    /// NPCs that just got up from a knock-down fall: no new knock-down before this tick (transient,
    /// like `Hero::knock_grace_until`) **[inf]**.
    npc_knock_grace: HashMap<usize, u64>,
    pub disguise: disguise::Disguises,
    /// 0x45d840 0x479b84 0x471e54 0x482203 [bin]
    pub invulnerable: std::collections::BTreeSet<usize>,
    /// 0x51d480 0x51d4b0 [bin]
    pub experience: HashMap<usize, stats::Experience>,
    /// 0x49fcbb [bin]
    pub level_ups: u32,
    /// Per-PC ranged skill (`profile.cpf` section 3 `+0x36`, `vfunc +0x128` = `0x48f9c0`) **[bin]**.
    pc_ranged_skills: HashMap<usize, u16>,
}

impl Default for Actions {
    fn default() -> Self {
        Self {
            heroes: HashMap::new(),
            npcs: HashMap::new(),
            events: Vec::new(),
            projectiles: Vec::new(),
            arrow_sprites: Vec::new(),
            now: 0,
            swords: Vec::new(),
            stimuli: Stimuli::default(),
            purse: 0,
            stolen: Vec::new(),
            npc_money_deltas: Vec::new(),
            target_arrow_hits: Vec::new(),
            auto_continue_melee: true,
            difficulty: 1,
            ranged_damage: HashMap::new(),
            soldier_skills: HashMap::new(),
            soldier_ranged_skills: HashMap::new(),
            soldier_intel_skills: HashMap::new(),
            soldier_quick_skills: HashMap::new(),
            soldier_ai_roles: HashMap::new(),
            soldier_flags: HashMap::new(),
            soldier_curiosity: HashMap::new(),
            soldier_base_health: HashMap::new(),
            soldier_tier: HashMap::new(),
            ranged_profiles: Vec::new(),
            actor_ranged: HashMap::new(),
            enemy_soldiers: std::collections::HashSet::new(),
            pc_skills: HashMap::new(),
            endurance: HashMap::new(),
            melee_fatigue: HashMap::new(),
            exhausted: HashMap::new(),
            hero_track: HashMap::new(),
            rng: 0,
            items: items::Items::default(),
            shields: shield::Shields::default(),
            npc_knock_grace: HashMap::new(),
            disguise: disguise::Disguises::default(),
            invulnerable: std::collections::BTreeSet::new(),
            experience: HashMap::new(),
            level_ups: 0,
            pc_ranged_skills: HashMap::new(),
        }
    }
}

/// FUN_005b7720
pub fn key_tick(g: &RhsGroup) -> Option<u64> {
    let n = g.frames.len();
    if n == 0 || (n == 1 && g.frames[0].duration < 2) {
        return None;
    }
    let unk = g.unk as usize;
    let (f, c) = if unk == 0 {
        if g.frames[0].duration == 0 {
            (1, 0)
        } else {
            (0, 1)
        }
    } else if unk >= n - 1 && n > 2 {
        (n - 2, g.frames[n - 2].duration as u64)
    } else {
        (unk.min(n - 1), 0)
    };
    Some(
        g.frames[..f.min(n)]
            .iter()
            .map(anim::frame_ticks)
            .sum::<u64>()
            + c,
    )
}

pub fn ground_dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot((a.1 - b.1) * Y_STRETCH)
}

/// FUN_0047b8a0 0x47b931..0x47b954 0x677b68 [bin]
pub fn bow_dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot((a.1 - b.1) * THROW_Y_STRETCH)
}

fn hero_stem(s: &Sprite) -> &str {
    s.label.split(" (").next().unwrap_or(&s.label)
}

fn sprite_dir(s: &Sprite) -> u8 {
    if let Some(m) = s.motion.as_deref() {
        return m.dir;
    }
    let gs = &s.object().groups;
    let first = (0..=s.group.min(gs.len().saturating_sub(1)))
        .rev()
        .take_while(|&i| gs[i].anim_id == s.anim)
        .last()
        .unwrap_or(s.group);
    ((s.group - first) & 15) as u8
}

impl Actions {
    /// Override a soldier's curiosity (profile `+0x56`).
    #[cfg(test)]
    pub(crate) fn set_soldier_curiosity(&mut self, i: usize, v: u16) {
        self.soldier_curiosity.insert(i, v);
    }

    /// Override a soldier's rank (profile `+0x58`).
    #[cfg(test)]
    pub(crate) fn set_soldier_rank(&mut self, i: usize, v: u32) {
        self.soldier_tier.insert(i, v);
        self.soldier_ai_roles.insert(i, v);
    }

    /// Override a soldier's initiative (`+0x36`).
    #[cfg(test)]
    pub(crate) fn set_soldier_quick_skill(&mut self, i: usize, v: u16) {
        self.soldier_quick_skills.insert(i, v);
    }

    /// Override a soldier's profile flags (`+0x5c`).
    #[cfg(test)]
    pub(crate) fn set_soldier_flags(&mut self, i: usize, v: u8) {
        self.soldier_flags.insert(i, v);
    }

    /// FUN_00481d40
    pub fn exhausted_sprites(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self.exhausted.keys().copied().collect();
        out.sort_unstable();
        out
    }

    pub fn workload(&self) -> (usize, usize) {
        let steps = self.heroes.values().map(|h| h.steps.len()).sum::<usize>()
            + self.npcs.values().map(|n| n.acts.len()).sum::<usize>();
        (self.projectiles.len(), steps)
    }

    pub fn drain_target_arrow_hits(&mut self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.target_arrow_hits)
    }

    fn push(&mut self, e: ActionEvent) {
        self.events.push(e);
    }
    fn roll99(&mut self) -> u16 {
        self.rng = self.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.rng >> 16) & 0x7fff) as u16 % 99 + 1
    }

    fn rand_mod(&mut self, n: u16) -> u16 {
        self.rng = self.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.rng >> 16) & 0x7fff) as u16 % n.max(1)
    }

    /// 0x49fc80 0x485200 FUN_0051d4e0 0x49fcbb [bin]
    pub fn add_experience(&mut self, i: usize, skill: usize, points: u32) {
        let Some(e) = self.experience.get_mut(&i) else { return };
        if e.add(skill, points) && self.heroes.contains_key(&i) {
            self.level_ups += 1;
        }
    }

    /// 0x4baa8a
    fn roll100(&mut self) -> u16 {
        self.rng = self.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.rng >> 16) & 0x7fff) as u16 % 100
    }

    fn noise(&mut self, pos: (f32, f32), z: f32, kind: NoiseKind, source: usize) {
        self.noise_typed(pos, z, kind, kind.radius(), kind.game_type(), source);
    }

    fn noise_typed(&mut self, pos: (f32, f32), z: f32, kind: NoiseKind, radius: f32, game_type: u8, source: usize) {
        self.stimuli.noises.push(Noise { pos, z, radius, source, game_type });
        let tick = self.now;
        self.push(ActionEvent::Noise {
            tick,
            pos,
            kind,
            radius,
            source,
        });
    }
}

/// FUN_0048fa30 FUN_004a1e90 FUN_0047ab00 FUN_005c1b20
fn sword_index(index: Option<u32>, sword_count: usize) -> Option<usize> {
    index
        .and_then(|index| usize::try_from(index).ok()?.checked_sub(1))
        .filter(|&index| index < sword_count)
}

impl Actions {
    fn attach_ranged(&mut self, i: usize, number: u32) {
        let Some(index) = number.checked_sub(1).map(|n| n as usize) else { return };
        let Some(profile) = self.ranged_profiles.get(index) else { return };
        if profile.direct_damage > 0 {
            self.ranged_damage.insert(i, profile.direct_damage);
        }
        self.actor_ranged.insert(i, index);
    }

    fn attach_pc(&mut self, i: usize, pc: &PcStats, hero: bool) {
        self.attach_ranged(i, pc.ranged);
        self.pc_skills.insert(i, pc.melee_skill);
        if hero {
            self.endurance.insert(i, pc.endurance);
        }
        self.pc_ranged_skills.insert(i, pc.ranged_skill);
        self.experience.insert(i, stats::Experience::new(pc.melee_skill.into(), pc.ranged_skill.into()));
        if !hero {
            self.endurance.insert(i, pc.endurance);
        }
    }

    fn attach_soldier(&mut self, i: usize, p: &stats::SoldierStats) {
        self.soldier_intel_skills.insert(i, p.intel);
        self.soldier_quick_skills.insert(i, p.quick_skill);
        self.soldier_ai_roles.insert(i, p.tier);
        self.soldier_flags.insert(i, p.flags);
        self.soldier_curiosity.insert(i, p.curiosity);
        self.soldier_ranged_skills.insert(i, p.ranged_skill);
        self.soldier_skills.insert(i, p.melee_skill);
        self.experience.insert(i, stats::Experience::new(p.melee_skill.into(), p.ranged_skill.into()));
        self.endurance.insert(i, p.endurance);
        self.attach_ranged(i, p.ranged);
        self.soldier_tier.insert(i, p.tier);
    }
}

pub fn attach(scene: &mut Scene, gd: &GameData) {
    let profile_bytes = gd.read(&["DATA", "Configuration", "profile.cpf"]);
    let stats = profile_bytes
        .as_deref()
        .map_err(|e| anyhow::anyhow!("{e:#}"))
        .and_then(Stats::parse)
        .unwrap_or_else(|e| {
            scene.warnings.push(format!("action stats not read: {e:#}"));
            Stats::default()
        });
    let mut a = Actions {
        swords: stats.swords.clone(),
        ranged_profiles: stats.ranged_profiles.clone(),
        rng: 1,
        ..Actions::default()
    };
    let nswords = a.swords.len();
    let sword_idx = |x| sword_index(x, nswords);
    for (i, s) in scene.sprites.iter().enumerate() {
        match s.kind {
            SpriteKind::Hero if s.motion.is_some() => {
                let stem = hero_stem(s);
                let st = stats.pc(stem).cloned();
                let ammo = st.as_ref().map_or([0; 3], |p| p.ammo);
                let sword = sword_idx(st.as_ref().map(|p| p.sword));
                let ko_period = st.as_ref().map_or(PC_KO_PERIOD, |p| p.ko_period);
                if let Some(pc) = &st {
                    a.attach_pc(i, pc, true);
                }
                let hero = Hero {
                    stats: st,
                    ammo,
                    health: HERO_HEALTH as i32,
                    max_health: HERO_HEALTH,
                    ko_period,
                    state: Some(NpcState::Active),
                    sword,
                    ..Hero::default()
                };
                a.heroes.insert(i, hero);
            }
            SpriteKind::Actor => {
                let actor = scene.actors.iter().find(|x| {
                    x.kind != ActorKind::Hero
                        && x.kind != ActorKind::Target
                        && (x.x as i32, x.y as i32) == s.pos
                });
                let soldier = actor.filter(|x| x.kind == ActorKind::Soldier);
                let profile = soldier.and_then(|x| x.type_idx).and_then(|idx| stats.soldiers.get(idx as usize));
                let (health, sword, ko_period, ko_scale) = match actor {
                    Some(x) if x.kind == ActorKind::Soldier => {
                        if x.type_idx.is_some() && !x.ally {
                            a.enemy_soldiers.insert(i);
                        }
                        if let Some(p) = profile {
                            a.attach_soldier(i, p);
                        }
                        let base = profile.map_or(DEFAULT_HEALTH, |p| p.health);
                        a.soldier_base_health.insert(i, base);
                        let period = profile.map_or(DEFAULT_KO_PERIOD, |p| p.ko_period);
                        (base, sword_idx(profile.map(|p| p.sword)), period, base.max(1))
                    }
                    Some(x) if x.kind == ActorKind::Pc => {
                        let pc = x.rhs.as_deref().and_then(|r| stats.pc(r));
                        if let Some(p) = pc {
                            a.attach_pc(i, p, false);
                        }
                        let period = pc.map_or(PC_KO_PERIOD, |p| p.ko_period);
                        (HERO_HEALTH, sword_idx(pc.map(|p| p.sword)), period, HERO_HEALTH)
                    }
                    _ => (DEFAULT_HEALTH, None, DEFAULT_KO_PERIOD, DEFAULT_KO_SCALE),
                };
                let wasp_stings = profile.map_or(items::STING_FLAILS as u16, |p| p.wasp_stings);
                let ale_drunk = profile.map_or(items::ALE_DRUNK as u16, |p| p.ale_drunk);
                let flags = profile.map_or(0, |p| p.flags);
                let vip_civilian = actor.is_some_and(|x| {
                    x.kind == ActorKind::Civilian
                        && x.type_idx.is_some_and(|idx| stats.civilian_is_vip(idx))
                });
                let npc = Npc {
                    health: health as i32,
                    max_health: health,
                    ko_meter: 0,
                    ko_countdown: 0,
                    ko_period,
                    ko_scale,
                    state: NpcState::Active,
                    tied: false,
                    carried_by: None,
                    dir: sprite_dir(s),
                    money: actor.map_or(0, |a| a.wealth as i32),
                    is_civilian: actor.is_some_and(|a| a.kind == ActorKind::Civilian),
                    netted: None,
                    apple_until: 0,
                    drunk: 0,
                    wasp_stings,
                    ale_drunk,
                    armoured: flags & 0x08 != 0,
                    rider: flags & 0x02 != 0,
                    vip_civilian,
                    last: None,
                    vel: (0.0, 0.0),
                    recover_at: None,
                    sword,
                    bent: false,
                    acts: VecDeque::new(),
                    running: None,
                };
                a.npcs.insert(i, npc);
            }
            _ => {}
        }
    }
    let arrow = gd
        .character_path("ACCESSORIES_Arrow")
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|d| Rhs::parse(&d).ok());
    if let Some(rhs) = arrow.map(Rc::new)
        && let Some(template) = scene
            .sprites
            .iter()
            .find(|s| s.kind == SpriteKind::Actor || s.kind == SpriteKind::Hero)
            .cloned()
        && let Some(gi) = AnimTable::new(&rhs.objects[0]).group(&rhs.objects[0], ids::ARROW, 0)
    {
        for _ in 0..ARROW_POOL {
            a.arrow_sprites.push(scene.sprites.len());
            scene.sprites.push(Sprite {
                kind: SpriteKind::Target,
                label: "arrow".into(),
                rhs: rhs.clone(),
                object: 0,
                group: gi,
                anim: ids::ARROW,
                sort_y: i32::MAX,
                walk: None,
                hidden: true,
                anim_hold: false,
                motion: None,
                ..template.clone()
            });
        }
    } else {
        scene
            .warnings
            .push("ACCESSORIES_Arrow.rhs not loaded: arrows are not drawn".into());
    }
    items::attach(scene, gd, &mut a);
    scene.actions = a;
    // FUN_00450040
    for n in &mut scene.ai.npcs {
        let Some(x) = scene.actors.get(n.actor) else { continue };
        if x.kind == ActorKind::Soldier
            && x.type_idx.and_then(|t| stats.soldiers.get(t as usize)).is_some_and(|p| p.ranged > 0)
        {
            n.ranged = true;
        }
    }
}

impl Scene {
    pub fn feet_of(&self, i: usize) -> (f32, f32) {
        let Some(s) = self.sprites.get(i) else {
            return (0.0, 0.0);
        };
        if let Some(m) = s.motion.as_deref() {
            return m.pos;
        }
        let p = s.walk_state(self.actions.now).map_or(s.pos, |w| w.pos);
        (p.0 as f32, p.1 as f32)
    }

    pub fn npc_state(&self, i: usize) -> Option<NpcState> {
        self.actions.npcs.get(&i).map(|n| n.state)
    }

    /// True if NPC `i` cannot act: knocked out, dead, tied or carried.
    pub fn npc_disabled(&self, i: usize) -> bool {
        self.actions
            .npcs
            .get(&i)
            .is_some_and(|n| n.down() || n.carried_by.is_some())
    }

    pub fn drain_action_events(&mut self) -> Vec<ActionEvent> {
        std::mem::take(&mut self.actions.events)
    }

    pub fn npc_at(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        let i = self.character_at(p, tick)?;
        self.actions.npcs.contains_key(&i).then_some(i)
    }

    /// FUN_004a16c0 0x4a1894 [bin]
    pub fn throw_range(order: Order) -> Option<f32> {
        match order {
            Order::Catapult => Some(CATAPULT_RANGE),
            Order::ThrowApple | Order::ThrowPurse | Order::ThrowNet | Order::ThrowWasps => {
                Some(THROW_RANGE)
            }
            _ => None,
        }
    }

    /// FUN_004a16c0 0x4a16c0..0x4a1890 0x4dd91d..0x4dddd6 0x49cb1c..0x49ce85 0x677b68 [bin]
    pub fn in_throw_range(
        &self,
        h: usize,
        order: Order,
        to: (f32, f32),
        target: Option<usize>,
    ) -> bool {
        let Some(max_range) = Self::throw_range(order) else {
            return true;
        };
        let hp = self.foot3(h);
        let tp = match target {
            Some(t) if self.is_boom(t) => self.range_point(t),
            Some(t) => self.foot3(t),
            None => self.ground_point(to),
        };
        let dx = tp.0 - hp.0;
        let dy = (tp.1 - hp.1) * THROW_Y_STRETCH;
        let dz = hp.2 - tp.2;
        if dz > 0.0 {
            let r = max_range + dz * THROW_DOWNHILL_SLOPE.tan();
            dx * dx + dy * dy < r * r
        } else {
            dx * dx + dy * dy + dz * dz < max_range * max_range
        }
    }

    /// FUN_004dd410 FUN_004df070 [bin]
    fn on_ladder(&self, h: usize) -> bool {
        self.sprites[h].motion.as_deref().is_some_and(|m| {
            m.climb.shaft.is_some_and(|s| matches!(s.kind, 2 | 3))
                || m.climb.transit.as_ref().is_some_and(|t| matches!(t.kind, crate::nav::LinkKind::Lift { kind: 2 | 3 }))
        })
    }

    /// Whether hero `h` can throw `order` (purse, net, wasps' nest) at map point `at`: the green cursor of
    /// `FUN_004dd410`, without which the click does nothing [bin]. Purse and net need a walk area under the
    /// cursor that is no door, ladder or climbing wall; a purse must also come to rest on a walk area
    /// ([`Self::purse_lands`]).
    pub fn can_throw_at(&self, h: usize, order: Order, at: (f32, f32)) -> Result<(), &'static str> {
        self.can_order(h, order, usize::MAX)?;
        if !self.in_throw_range(h, order, at, None) {
            return Err("out of range");
        }
        if matches!(order, Order::ThrowPurse | Order::ThrowNet)
            && self.nav.as_ref().is_some_and(|n| n.locate(at, None).is_none() || self.door_hit(at).is_some())
        {
            return Err("not on the ground");
        }
        if order == Order::ThrowPurse && !self.purse_lands(h, at) {
            return Err("it would be lost");
        }
        Ok(())
    }

    /// FUN_004baea0 [bin]
    pub fn aim_flag(order: Order) -> Option<u32> {
        match order {
            Order::Shoot => Some(crate::world::TARGET_FLAG_ARROW),
            Order::Catapult => Some(crate::world::TARGET_FLAG_STONE),
            Order::ThrowApple => Some(crate::world::TARGET_FLAG_APPLE),
            _ => None,
        }
    }

    pub fn aim_target_at(&self, order: Order, p: (f32, f32), tick: u64) -> Option<usize> {
        let flag = Self::aim_flag(order)?;
        let t = self.target_at_tick(p, tick)?;
        (self.world.targets.targets[t].flags & flag != 0).then_some(t)
    }

    pub fn can_aim_target(&self, h: usize, order: Order, target: usize) -> Result<(), &'static str> {
        if order == Order::Shoot {
            return self.can_shoot_target(h, target);
        }
        self.can_use_item(h, order)?;
        let flag = Self::aim_flag(order).ok_or("not a target")?;
        let t = self.world.targets.target_of_sprite(target).ok_or("not a target")?;
        let t = &self.world.targets.targets[t];
        if !t.active || t.flags & flag == 0 || self.sprites[target].hidden {
            return Err("not a target");
        }
        if !self.in_throw_range(h, order, self.feet_of(target), Some(target)) {
            return Err("out of range");
        }
        Ok(())
    }

    pub fn order_aim_target(&mut self, h: usize, order: Order, target: usize) -> Result<(), &'static str> {
        if order == Order::Shoot {
            return self.order_shoot_target(h, target);
        }
        self.can_aim_target(h, order, target)?;
        let kind = if order == Order::Catapult { Missile::Stone } else { Missile::Apple };
        self.throw_steps(h, order, Some(target), Effect::Throw { kind, target, at: (0, 0) });
        Ok(())
    }

    fn stand_up(steps: &mut VecDeque<Step>, crouched: bool) {
        if crouched {
            steps.push_back(Step::Play { anim: ids::STAND_UP, face: None, effect: Effect::None });
            steps.push_back(Step::SetCrouched(false));
        }
    }

    fn bow_steps(steps: &mut VecDeque<Step>, target: usize) {
        let face = Some(target);
        for (anim, effect) in [
            (ids::BOW_DRAW, Effect::None),
            (ids::BOW_SHOOT, Effect::Shoot(target)),
            (ids::BOW_PUT_AWAY, Effect::None),
        ] {
            steps.push_back(Step::Play { anim, face, effect });
        }
    }

    fn throw_steps(&mut self, h: usize, order: Order, face: Option<usize>, effect: Effect) {
        let mut steps = VecDeque::new();
        Self::stand_up(&mut steps, self.crouched(h));
        steps.push_back(Step::Play { anim: item_anim(order), face, effect });
        self.start_steps(h, steps);
    }

    /// Civilians on the sheriff's side can be punched, not strangled; those on the heroes' side neither
    /// (`0x47ac90`: the target's side must be 1) [bin].
    /// 0x49c680
    fn can_grapple(&self, target: usize, strangle: bool) -> Result<(), &'static str> {
        let n = self.actions.npcs.get(&target).ok_or("not a character")?;
        if n.rider {
            return Err("on horseback");
        }
        if n.armoured {
            return Err("in full armour");
        }
        if strangle && n.is_civilian {
            return Err("not a soldier");
        }
        if !self.is_hostile_npc(target) && !self.is_sheriff_civilian(target) {
            return Err("not an enemy");
        }
        Ok(())
    }

    fn standing_hero(&self, h: usize) -> Result<&Hero, &'static str> {
        let hero = self.actions.heroes.get(&h).ok_or("not a hero")?;
        if hero.down() {
            return Err("hero is down");
        }
        if hero.netted.is_some() {
            return Err("trapped in a net");
        }
        Ok(hero)
    }

    /// FUN_004dd410 [bin]
    fn can_use_item(&self, h: usize, order: Order) -> Result<(), &'static str> {
        let hero = self.standing_hero(h)?;
        let default_item = order.item().ok_or("no such item")?;
        let item = if order == Order::EatMeat {
            hero.food_item().map_or(default_item, |(id, _)| id)
        } else {
            default_item
        };
        if !hero.stats.as_ref().is_some_and(|s| s.has_item(item))
            || !AnimTable::new(self.sprites[h].object()).has(item_anim(order))
        {
            return Err("no such item");
        }
        // [bin]
        if !order.uses_no_charge() && hero.item_count(item) == 0 {
            return Err("none left");
        }
        if hero.carrying.is_some() {
            return Err("carrying a body");
        }
        if Self::throw_range(order).is_some() {
            if self.inside_building(h) {
                return Err("inside a building");
            }
            if self.on_ladder(h) {
                return Err("on a ladder");
            }
        }
        Ok(())
    }

    pub fn can_order(&self, h: usize, order: Order, target: usize) -> Result<(), &'static str> {
        if order == Order::Shield {
            return self.can_shield(h);
        }
        if order == Order::LegUp {
            return self.can_legup(h);
        }
        if order == Order::Disguise {
            return self.can_disguise(h);
        }
        if order == Order::Spy {
            return self.can_spy(h);
        }
        let hero = self.standing_hero(h)?;
        if order.item().is_some() {
            self.can_use_item(h, order)?;
            if order.on_self() {
                if target != h {
                    return Err("used on oneself");
                }
                // FUN_0047ac90 [bin]
                if order == Order::EatMeat && hero.health >= HEAL_CAP {
                    return Err("not hurt");
                }
                return Ok(());
            }
            if order.targets_ground() {
                return Ok(());
            }
            let n = self.actions.npcs.get(&target).ok_or("not a character")?;
            if n.down() || n.carried_by.is_some() {
                return Err("already down");
            }
            // 0x49c680 [bin]
            match order {
                Order::Strangle => return self.can_grapple(target, true),
                // 0x58 / 0x59: enemy soldiers; a stone also needs one without full armour.
                Order::ThrowApple | Order::Catapult if !self.is_hostile_npc(target) => {
                    return Err("not an enemy soldier");
                }
                Order::Catapult if n.armoured => return Err("in full armour"),
                _ => {}
            }
            return Ok(());
        }
        if order == Order::Revive {
            if target == h {
                return Err("cannot revive oneself");
            }
            let t = self.actions.heroes.get(&target).ok_or("not a teammate")?;
            let knocked_out = matches!(t.state, Some(NpcState::KnockedOut { .. }));
            if !knocked_out && t.netted.is_some_and(|n| self.net_being_taken(n)) {
                return Err("net already being removed");
            }
            if !knocked_out && (t.state == Some(NpcState::Dead) || t.netted.is_none()) {
                return Err("not knocked out");
            }
            if hero.carrying.is_some() {
                return Err("carrying a body");
            }
            if knocked_out
                && (!hero
                    .stats
                    .as_ref()
                    .is_some_and(|s| s.has_skill(SKILL_REVIVE))
                    || !AnimTable::new(self.sprites[h].object()).has(ids::WAKE_COMRADE))
            {
                return Err("cannot revive");
            }
            return Ok(());
        }
        if order == Order::Heal {
            // FUN_0047ac90 0x497e83 [bin]
            let t = self.actions.heroes.get(&target).ok_or("not a teammate")?;
            if t.state == Some(NpcState::Dead) {
                return Err("dead");
            }
            if hero.carrying.is_some() {
                return Err("carrying a body");
            }
            let anim = if target == h { ids::HEAL_SELF } else { ids::HEAL };
            if !hero.stats.as_ref().is_some_and(|s| s.has_item(ITEM_HEAL))
                || !AnimTable::new(self.sprites[h].object()).has(anim)
            {
                return Err("cannot heal");
            }
            if hero.heal_charges() == 0 {
                return Err("no charges");
            }
            if t.health >= HEAL_CAP {
                return Err("not hurt");
            }
            return Ok(());
        }
        // FUN_004df070 [bin]
        if order == Order::Shoot && self.inside_building(h) {
            return Err("inside a building");
        }
        if order == Order::Shoot && self.on_ladder(h) {
            return Err("on a ladder");
        }
        let n = self.actions.npcs.get(&target).ok_or("not a character")?;
        if n.carried_by.is_some() {
            return Err("being carried");
        }
        let hs = &self.sprites[h];
        let ht = AnimTable::new(hs.object());
        let tt = AnimTable::new(self.sprites[target].object());
        match order {
            Order::Punch => {
                if n.down() {
                    return Err("already down");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                self.can_grapple(target, false)?;
                ht.has(ids::PUNCH).then_some(()).ok_or("cannot punch")
            }
            Order::Shoot => {
                // Order 0x23 (`0x49c680`): a standing enemy soldier without full armour [bin].
                if n.down() {
                    return Err("already down");
                }
                if n.tied || n.netted.is_some() {
                    return Err("cannot defend");
                }
                if !self.is_hostile_npc(target) {
                    return Err("not an enemy soldier");
                }
                if n.armoured {
                    return Err("in full armour");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                if !ht.has(ids::BOW_SHOOT)
                    || !hero.stats.as_ref().is_some_and(|s| s.has_item(ITEM_BOW))
                {
                    return Err("no bow");
                }
                if hero.arrows() == 0 {
                    return Err("no arrows");
                }
                Ok(())
            }
            Order::Tie => {
                if !matches!(n.state, NpcState::KnockedOut { .. }) {
                    return Err("not knocked out");
                }
                if n.tied {
                    return Err("already tied");
                }
                // 0x48af40 0x48b2a3..0x48b32a 0x483160 0x4833ba..0x48341a FUN_0048efa0 [bin] 0x48be40 0x48c225
                // 0x49cf79
                if n.rider {
                    return Err("cannot tie a rider");
                }
                if n.armoured {
                    return Err("in full armour");
                }
                if self.level.forest && !self.is_hostile_npc(target) && !self.is_sheriff_civilian(target) {
                    return Err("friendly in the forest");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                // Heroes without stats (test rigs) keep the anim check alone.
                (ht.has(ids::TIE_UP) && hero.stats.as_ref().is_none_or(|s| s.has_skill(SKILL_TIE)))
                    .then_some(())
                    .ok_or("cannot tie")
            }
            Order::Finish => {
                // `0x48c177..0x48c1cd`: out cold but alive, a soldier without full armour, lying loose
                // (posture 3); the cursor test `0x48af40` case 3 adds: not of the player's side [bin].
                if !matches!(n.state, NpcState::KnockedOut { .. }) {
                    return Err("not knocked out");
                }
                if n.tied {
                    return Err("tied");
                }
                if !self.is_hostile_npc(target) {
                    return Err("not an enemy soldier");
                }
                if n.armoured {
                    return Err("in full armour");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                (ht.has(ids::FINISH_OFF) && hero.stats.as_ref().is_some_and(|s| s.has_skill(SKILL_FINISH)))
                    .then_some(())
                    .ok_or("cannot finish off")
            }
            Order::Carry => {
                if !n.down() {
                    return Err("not down");
                }
                // 0x483160 0x4834bc 0x48325e 0x4a4c4f [bin]
                if n.rider {
                    return Err("cannot carry a rider");
                }
                if n.armoured && !matches!(hero_stem(hs), "RobinHood" | "RobinTown") {
                    return Err("in full armour");
                }
                if hero.carrying.is_some() {
                    return Err("already carrying");
                }
                if !(ht.has(ids::TAKE_BODY) && ht.has(ids::LEAVE_BODY)) {
                    return Err("cannot carry");
                }
                // Game.exe offers "take a body" only to PCs with skill 25 or 26 (Little John,
                // MerryManC) [bin]; heroes without stats (test rigs) keep the anim check alone.
                if let Some(st) = hero.stats.as_ref() {
                    if !st.skills.contains(&legup::SKILL_CARRY)
                        && !st.skills.contains(&legup::SKILL_CARRY_HANG)
                    {
                        return Err("cannot carry");
                    }
                }
                tt.has(ids::BODY_CARRIED)
                    .then_some(())
                    .ok_or("cannot be carried")
            }
            Order::Sword => {
                if n.down() {
                    return Err("already down");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                if self.hero_strikes(h).is_empty() {
                    return Err("no sword");
                }
                // 0x49c680 0x48f280 [bin]
                if n.armoured && !matches!(hero_stem(hs), "RobinHood" | "RobinTown") {
                    return Err("only Robin can fight this one");
                }
                if self.is_exhausted(h) {
                    return Err("exhausted");
                }
                Ok(())
            }
            Order::Search => {
                if !n.down() {
                    return Err("not down");
                }
                // 0x48af40 0x48b217..0x48b239 0x4a4c4f [bin]
                if n.armoured && !matches!(hero_stem(hs), "RobinHood" | "RobinTown") {
                    return Err("only Robin can search this one");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                if !ht.has(ids::SEARCH_BODY) {
                    return Err("cannot search");
                }
                if n.money <= 0 {
                    return Err("no money");
                }
                Ok(())
            }
            Order::Pickpocket => {
                if n.down() {
                    return Err("already down");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                if !ht.has(ids::PICKPOCKET) {
                    return Err("cannot pickpocket");
                }
                if self.npc_alerted(target) {
                    return Err("target is alerted");
                }
                if n.money <= 0 {
                    return Err("no money");
                }
                Ok(())
            }
            Order::Revive
            | Order::Heal
            | Order::ThrowApple
            | Order::Catapult
            | Order::ThrowPurse
            | Order::EatMeat
            | Order::Whistle
            | Order::ThrowNet
            | Order::ThrowWasps
            | Order::SetAle
            | Order::Strangle
            | Order::Shield
            | Order::LegUp
            | Order::Disguise
            | Order::Spy => unreachable!("handled above"),
        }
    }

    pub fn npc_alerted(&self, i: usize) -> bool {
        self.ai
            .npc_of(i)
            .is_some_and(|k| self.ai.npcs[k].main >= crate::ai::main_state::SEEKING)
    }

    /// 0x438710
    pub fn difficulty(&self) -> u8 {
        self.actions.difficulty
    }

    /// 0x435ec6 0x4a1d00 0x438710 0x435e92 0x438721 [bin]
    pub fn set_difficulty(&mut self, difficulty: u8) {
        let diff = difficulty.min(2);
        self.actions.difficulty = diff;
        let ids: Vec<(usize, u16)> = self
            .actions
            .soldier_base_health
            .iter()
            .map(|(&i, &hp)| (i, hp))
            .collect();
        for (i, base) in ids {
            if !self.actions.enemy_soldiers.contains(&i) {
                continue;
            }
            let Some(npc) = self.actions.npcs.get_mut(&i) else {
                continue;
            };
            if npc.armoured {
                continue;
            }
            let new_max = sword::scale_by_difficulty(base, diff, 0.5, 1.5, 10_000).max(1);
            let old_max = npc.max_health.max(1);
            npc.max_health = new_max;
            if npc.state != NpcState::Dead {
                let scaled_cur = if npc.health >= i32::from(old_max) {
                    i32::from(new_max)
                } else {
                    ((npc.health.max(0) as f32) * (f32::from(new_max) / f32::from(old_max)))
                        .round() as i32
                };
                npc.health = scaled_cur.clamp(1, i32::from(new_max));
                npc.ko_scale = (npc.health as u16).max(1);
            }
        }
    }

    /// 0x4a1cc0 0x438710
    pub fn soldier_skill(&self, i: usize) -> u16 {
        let Some(&base) = self.actions.soldier_skills.get(&i) else {
            return 100;
        };
        if self.actions.enemy_soldiers.contains(&i) {
            sword::scale_by_difficulty(base, self.actions.difficulty, 0.5, 2.0, 100)
        } else {
            base
        }
    }

    /// FUN_00569f40 [bin]
    pub fn ranged_profile_of(&self, i: usize) -> Option<&stats::RangedProfile> {
        let &idx = self.actions.actor_ranged.get(&i)?;
        self.actions.ranged_profiles.get(idx)
    }

    /// Maximum shooting range of sprite `i` (`FUN_004500a0`: 400 for Robin / Archer / Crossbowman,
    /// 250 for Marian / MerryManA / MerryManBow, fallback [`SHOOT_RANGE`]) [bin + data].
    pub fn shoot_range_of(&self, i: usize) -> f32 {
        self.ranged_profile_of(i)
            .map_or(SHOOT_RANGE, |p| f32::from(p.max_range()))
    }

    /// FUN_0047b760 [bin] FUN_0047b8a0 FUN_004eff80
    pub fn shoot_range_at(&self, i: usize, target: usize) -> f32 {
        let range = self.shoot_range_of(i);
        let boom = self.sprites.get(target).is_some_and(|s| s.kind == SpriteKind::Target);
        if boom && self.level.forest { range * 2.0 } else { range }
    }

    /// FUN_0047b8a0 [bin] 0x677b68 0x677b60
    pub fn target_in_bow_range(&self, h: usize, target: usize) -> bool {
        let (a, b) = (self.arrow_aim(h), self.range_point(target));
        let range = self.shoot_range_at(h, target);
        let bonus = BOW_DOWNHILL_SLOPE.tan() * (a.2 - b.2).max(0.0) * range / self.shoot_range_of(h).max(1.0);
        bow_dist((a.0, a.1), (b.0, b.1)) < range + bonus
    }

    /// 0x48f9b0 0x4a1cc0 0x438710 FUN_0047ebc0 [bin]
    pub fn melee_skill(&self, i: usize) -> u16 {
        if let Some(&s) = self.actions.pc_skills.get(&i) {
            return s;
        }
        if let Some(&base) = self.actions.soldier_skills.get(&i) {
            return if self.actions.enemy_soldiers.contains(&i) {
                sword::scale_by_difficulty(base, self.actions.difficulty, 0.5, 2.0, 100)
            } else {
                base
            };
        }
        0
    }

    /// 0x48f9c0 0x4a5ba0 0x438710 [bin]
    pub fn ranged_skill(&self, i: usize) -> u16 {
        if let Some(&s) = self.actions.pc_ranged_skills.get(&i) {
            return s;
        }
        let Some(&base) = self.actions.soldier_ranged_skills.get(&i) else {
            return 0;
        };
        let scaled = if self.actions.enemy_soldiers.contains(&i) {
            sword::scale_by_difficulty(base, self.actions.difficulty, 0.5, 2.0, 100)
        } else {
            base
        };
        let drunk = self.actions.npcs.get(&i).map_or(0, |n| n.drunk);
        if drunk > 0 {
            (f32::from(scaled) * (1.0 - 0.01 * f32::from(drunk))).max(0.0) as u16
        } else {
            scaled
        }
    }

    /// 0x438600 0x438710 [bin]
    pub fn soldier_intel(&self, i: usize) -> u16 {
        let Some(&base) = self.actions.soldier_intel_skills.get(&i) else {
            return 0;
        };
        if self.actions.enemy_soldiers.contains(&i) {
            sword::scale_by_difficulty(base, self.actions.difficulty, 0.5, 2.0, 100)
        } else {
            base
        }
    }

    /// Soldier of the enemy side (vfunc `+0x130` == 1).
    pub fn is_enemy_soldier(&self, i: usize) -> bool {
        self.actions.enemy_soldiers.contains(&i)
    }

    /// Unscaled intel (`profile.cpf` section 4 `+0x32`), as `FUN_00438620` reads it [bin].
    pub fn soldier_raw_intel(&self, i: usize) -> u16 {
        self.actions.soldier_intel_skills.get(&i).copied().unwrap_or(0)
    }

    /// FUN_00438cb0 0x438eb6 0x43ccc0 [bin]
    pub fn soldier_quick_skill(&self, i: usize) -> u16 {
        self.actions.soldier_quick_skills.get(&i).copied().unwrap_or(0)
    }

    /// 0x43cd09 [bin]
    pub fn soldier_ai_role(&self, i: usize) -> u32 {
        self.actions.soldier_ai_roles.get(&i).copied().unwrap_or(0)
    }

    /// FUN_00438cb0 [bin]
    pub fn soldier_curiosity(&self, i: usize) -> u16 {
        self.actions.soldier_curiosity.get(&i).copied().unwrap_or(0)
    }

    /// Soldier who does not leave his post for a noise (profile `+0x5c` bit `0x10`;
    /// `FUN_00438cb0` cases 0, 3, 4) [bin].
    pub fn soldier_keeps_post(&self, i: usize) -> bool {
        self.actions.soldier_flags.get(&i).is_some_and(|&fl| fl & 0x10 != 0)
    }

    /// 0x43cd21..0x43cd44 0x43ce1a..0x43ce31 [bin]
    pub fn soldier_search_radius(&self, i: usize) -> f32 {
        if self.actions.soldier_flags.get(&i).is_some_and(|&fl| fl & 0x10 != 0) {
            150.0
        } else {
            300.0
        }
    }

    /// 0x48f9d0 0x4a1cf0 FUN_00471b00 0x476bb5 [bin]
    pub fn endurance(&self, i: usize) -> u16 {
        self.actions.endurance.get(&i).copied().unwrap_or(0)
    }

    /// Current melee fatigue (`human +0x1cc`) of sprite `i` [bin].
    pub fn melee_fatigue(&self, i: usize) -> u16 {
        self.actions.melee_fatigue.get(&i).copied().unwrap_or(0)
    }

    /// Set melee fatigue (`human +0x1cc`) of sprite `i` (used by tests).
    pub fn set_melee_fatigue(&mut self, i: usize, value: u16) {
        if value == 0 {
            self.actions.melee_fatigue.remove(&i);
        } else {
            self.actions.melee_fatigue.insert(i, value);
        }
    }

    /// FUN_00481d40 [bin]
    pub fn is_exhausted(&self, i: usize) -> bool {
        self.actions.exhausted.contains_key(&i)
    }

    /// FUN_00475bd0 0x476bb5..0x476c1f 0x476f71..0x476f7d FUN_005c1fb0 FUN_00481d40 [bin]
    fn on_strike_finished(&mut self, i: usize, slot: usize) {
        if sword::LOW_STRIKES.contains(&slot) {
            let rec = self.endurance(i) / 10;
            if rec > 0 {
                let cur = self.melee_fatigue(i).saturating_sub(rec);
                self.set_melee_fatigue(i, cur);
            }
            return;
        }
        let cost = self.sword_of(i).map_or(0, |p| p.fatigue_cost(slot));
        if cost == 0 {
            return;
        }
        let next = self.melee_fatigue(i).saturating_add(cost);
        self.set_melee_fatigue(i, next);
        if next >= sword::FATIGUE_LIMIT {
            self.enter_exhausted(i);
        }
    }

    /// Enter the exhausted/panting order (`0x65` = anim `101`, `FUN_00481d40`) when `human +0x1cc >= 100` [bin].
    fn enter_exhausted(&mut self, i: usize) {
        if self.is_exhausted(i) || self.is_down(i) || self.sprites.get(i).is_none_or(|s| s.hidden) {
            return;
        }
        if let Some(h) = self.actions.heroes.get(&i)
            && (h.netted.is_some() || h.flat.is_some() || h.rising.is_some() || h.recover_at.is_some())
        {
            return;
        }
        if let Some(n) = self.actions.npcs.get(&i)
            && (n.netted.is_some() || n.recover_at.is_some())
        {
            return;
        }
        let dir = self.dir_of(i);
        let len = if self
            .sprites
            .get(i)
            .is_some_and(|s| AnimTable::new(s.object()).has(sword::FATIGUE_EXHAUSTED_ANIM))
        {
            self.play(i, sword::FATIGUE_EXHAUSTED_ANIM, dir, true)
        } else {
            0
        };
        let min_end = self.actions.now + len.max(1);
        self.actions.exhausted.insert(i, min_end);
        // FUN_00481d40 0x481df4..0x481e2e
        self.actions.stimuli.exhausted.push(i);
        let tick = self.actions.now;
        self.actions.push(ActionEvent::Exhausted { tick, sprite: i });
    }

    /// FUN_00481d40 0x481e59..0x481ea4 FUN_00471b00 0x471b63..0x471bf2 [bin]
    fn step_fatigue(&mut self, tick: u64) {
        let mut panting: Vec<(usize, u64)> =
            self.actions.exhausted.iter().map(|(&k, &v)| (k, v)).collect();
        panting.sort_unstable_by_key(|&(k, _)| k);
        for (i, end_tick) in panting {
            let interrupted = self.is_down(i)
                || self.sprites.get(i).is_none_or(|s| s.hidden)
                || self.actions.heroes.get(&i).is_some_and(|h| {
                    h.netted.is_some() || h.flat.is_some() || h.rising.is_some() || h.recover_at.is_some()
                })
                || self
                    .actions
                    .npcs
                    .get(&i)
                    .is_some_and(|n| n.netted.is_some() || n.recover_at.is_some());
            if interrupted {
                self.actions.exhausted.remove(&i);
                continue;
            }
            let cur = self
                .melee_fatigue(i)
                .saturating_sub(sword::FATIGUE_PANT_DECAY);
            self.set_melee_fatigue(i, cur);
            if cur == 0 && tick >= end_tick {
                self.actions.exhausted.remove(&i);
                if self.actions.heroes.contains_key(&i) {
                    if !self.hero_moving(i)
                        && !self.actions.heroes[&i].busy()
                        && !self.hero_floored(i)
                    {
                        self.hero_idle(i);
                    }
                } else if let Some(n) = self.actions.npcs.get(&i)
                    && n.running.is_none()
                    && n.acts.is_empty()
                {
                    let dir = n.dir;
                    self.play(i, anim::ids::STAND, dir, false);
                }
            }
        }
        // FUN_00471b00 0x471b63..0x471bf2
        let mut tired: Vec<usize> = self.actions.melee_fatigue.keys().copied().collect();
        tired.sort_unstable();
        for i in tired {
            if self.is_exhausted(i) || self.is_down(i) {
                continue;
            }
            if (((i as u64) & 0x1f) ^ tick) & (sword::FATIGUE_IDLE_PERIOD - 1) != 0 {
                continue;
            }
            let moving = self
                .sprites
                .get(i)
                .and_then(|s| s.motion.as_deref())
                .is_some_and(|m| m.is_moving());
            if moving {
                continue;
            }
            let in_combat = if let Some(h) = self.actions.heroes.get(&i) {
                h.melee_lock.is_some() || h.busy()
            } else {
                self.npc_busy(i)
                    || self
                        .ai
                        .npc_of(i)
                        .is_some_and(|k| self.ai.npcs[k].main >= crate::ai::main_state::ATTACKING)
            };
            if in_combat {
                continue;
            }
            let rec = self.endurance(i) / 10;
            if rec > 0 {
                let next = self.melee_fatigue(i).saturating_sub(rec);
                self.set_melee_fatigue(i, next);
            }
        }
    }

    /// Direct arrow health damage of shooter `i` from `profile.cpf` section 2 (`0x4502e0`, `+0x02`).
    pub fn arrow_damage_of(&self, shooter: usize) -> u16 {
        self.actions
            .ranged_damage
            .get(&shooter)
            .copied()
            .filter(|&d| d > 0)
            .unwrap_or(ARROW_DAMAGE)
    }

    pub fn is_sheriff_civilian(&self, v: usize) -> bool {
        self.ai.npc_of(v).is_some_and(|k| self.ai.is_informer(self, k))
    }

    pub fn is_hostile_npc(&self, v: usize) -> bool {
        let Some(n) = self.actions.npcs.get(&v) else {
            return false;
        };
        if n.is_civilian {
            return false;
        }
        if let Some(k) = self.ai.npc_of(v) {
            return self.ai.npcs[k].role == crate::ai::Role::Guard;
        }
        true
    }

    pub fn drain_target_arrow_hits(&mut self) -> Vec<(usize, usize)> {
        self.actions.drain_target_arrow_hits()
    }

    fn is_shootable_target(&self, target: usize) -> bool {
        self.sprites
            .get(target)
            .is_some_and(|s| !s.hidden && s.kind == SpriteKind::Target)
            && !self.actions.arrow_sprites.contains(&target)
    }

    /// FUN_004df070 FUN_0047b760 FUN_004dd410 [bin]
    pub fn can_shoot_target(&self, h: usize, target: usize) -> Result<(), &'static str> {
        let hero = self.standing_hero(h)?;
        if hero.carrying.is_some() {
            return Err("carrying a body");
        }
        if !self.is_shootable_target(target) {
            return Err("not a target");
        }
        let ht = AnimTable::new(self.sprites[h].object());
        if !ht.has(ids::BOW_SHOOT) || !hero.stats.as_ref().is_some_and(|s| s.has_item(ITEM_BOW)) {
            return Err("no bow");
        }
        if hero.arrows() == 0 {
            return Err("no arrows");
        }
        if self.inside_building(h) {
            return Err("inside a building"); // as `can_order` [bin]
        }
        if self.on_ladder(h) {
            return Err("on a ladder");
        }
        if !self.target_in_bow_range(h, target) {
            return Err("out of range");
        }
        Ok(())
    }

    pub fn order_shoot_target(&mut self, h: usize, target: usize) -> Result<(), &'static str> {
        self.can_shoot_target(h, target)?;
        let crouched = self.crouched(h);
        let mut steps = VecDeque::new();
        Self::stand_up(&mut steps, crouched);
        Self::bow_steps(&mut steps, target);
        self.start_steps(h, steps);
        Ok(())
    }

    pub fn usable_strikes(&self, i: usize) -> Vec<usize> {
        let Some(p) = self.sword_of(i) else {
            return Vec::new();
        };
        let t = AnimTable::new(self.sprites[i].object());
        (0..9)
            .filter(|&k| {
                let st = &p.strikes[k];
                (st.damage > 0 || st.ko > 0)
                    && st.reach_max > 0
                    && sword::anim_of_strike(k).is_some_and(|a| t.has(a))
            })
            .collect()
    }

    /// Only the low strikes connect on a crouched victim (without effect), and the [`sword::knocks_down`]
    /// sweeps floor it (`FUN_00483d90`) [bin].
    /// FUN_00485240 FUN_0047dc00 FUN_0043db20 FUN_00485590
    pub fn strikes_against(&self, i: usize, target: usize) -> Vec<usize> {
        let mut v = self.usable_strikes(i);
        if !self.crouched_any(target) || self.sword_of(i).is_none() {
            return v;
        }
        let t = AnimTable::new(self.sprites[i].object());
        v.extend(
            sword::LOW_STRIKES
                .into_iter()
                .filter(|&k| sword::anim_of_strike(k).is_some_and(|a| t.has(a))),
        );
        v
    }

    pub fn hero_strikes(&self, h: usize) -> Vec<usize> {
        self.usable_strikes(h)
    }

    pub fn sword_of(&self, i: usize) -> Option<&sword::SwordProfile> {
        let k = match self.actions.heroes.get(&i) {
            Some(h) => h.sword,
            None => self.actions.npcs.get(&i).and_then(|n| n.sword),
        }?;
        self.actions.swords.get(k)
    }

    pub fn order_action(
        &mut self,
        h: usize,
        order: Order,
        target: usize,
    ) -> Result<(), &'static str> {
        use Order::*;
        match order {
            Shield => return self.order_shield(h, None, (target != h).then_some(target)),
            LegUp => return self.order_legup(h),
            Disguise => return self.order_disguise(h),
            Spy => return self.order_spy(h),
            _ => {}
        }
        self.can_order(h, order, target)?;
        let crouched = self.crouched(h);
        let mut steps = VecDeque::new();
        let stand = |steps: &mut VecDeque<Step>| Self::stand_up(steps, crouched);
        let mut approach = |reach, anim, effect| {
            steps.push_back(Step::Approach { target, reach });
            if order != Search || anim == ids::SEARCH_BODY {
                stand(&mut steps);
            }
            steps.push_back(Step::Play { anim, face: Some(target), effect });
        };
        match order {
            Punch => approach(PUNCH_REACH, ids::PUNCH, Effect::Punch(target)),
            Tie => approach(self.tie_reach(h), ids::TIE_UP, Effect::Tie(target)),
            Finish => approach(FINISH_REACH, ids::FINISH_OFF, Effect::Finish(target)),
            Carry => approach(BODY_REACH, self.take_body_anim(h), Effect::Lift(target)),
            Pickpocket => approach(BODY_REACH, ids::PICKPOCKET, Effect::Pickpocket(target)),
            Strangle => approach(STRANGLE_REACH, ids::STRANGLE, Effect::Strangle(target)),
            Shoot => {
                // FUN_0047b760 [eng]
                stand(&mut steps);
                if !self.target_in_bow_range(h, target) {
                    steps.push_back(Step::Approach {
                        target,
                        reach: self.shoot_range_at(h, target),
                    });
                }
                Self::bow_steps(&mut steps, target);
            }
            Sword => {
                if self.melee_fatigue(h) >= sword::FATIGUE_LIMIT {
                    self.enter_exhausted(h);
                    return Err("exhausted");
                }
                // FUN_00485240 [bin: reach]
                let usable = self.hero_strikes(h);
                let dist = ground_dist(self.feet_of(h), self.feet_of(target));
                let prof = self.sword_of(h).cloned();
                let hero = self.actions.heroes.get_mut(&h).unwrap();
                let start = hero.next_strike % usable.len();
                let pick_off = (0..usable.len())
                    .find(|&o| {
                        let s = usable[(start + o) % usable.len()];
                        prof.as_ref().is_some_and(|p| dist <= p.reach(s).1)
                    })
                    .unwrap_or(0);
                let slot = usable[(start + pick_off) % usable.len()];
                hero.next_strike = start + pick_off + 1;
                let max_reach = prof.as_ref().map_or(PUNCH_REACH, |p| p.reach(slot).1);
                stand(&mut steps);
                let moving_target = self.target_gait(target).is_some();
                if dist > max_reach || moving_target || self.inside_building(h) {
                    steps.push_back(Step::Approach {
                        target,
                        reach: max_reach * 0.8,
                    });
                }
                let anim = sword::anim_of_strike(slot).unwrap();
                steps.push_back(Step::Play {
                    anim,
                    face: Some(target),
                    effect: Effect::Sword(target, slot),
                });
            }
            Search => {
                let t = AnimTable::new(self.sprites[h].object());
                let anim = if crouched && t.has(ids::SEARCH_BODY_CROUCHED) {
                    ids::SEARCH_BODY_CROUCHED
                } else {
                    ids::SEARCH_BODY
                };
                approach(BODY_REACH, anim, Effect::Search(target));
            }
            Revive => {
                let table = AnimTable::new(self.sprites[h].object());
                let anim = if table.has(ids::WAKE_COMRADE) {
                    ids::WAKE_COMRADE
                } else if table.has(ids::TAKE_BODY) {
                    ids::TAKE_BODY
                } else {
                    ids::CROUCH_DOWN
                };
                approach(REVIVE_REACH, anim, Effect::Revive(target));
            }
            ThrowApple | Catapult => {
                if !self.in_throw_range(h, order, self.feet_of(target), Some(target)) {
                    return Err("out of range");
                }
                stand(&mut steps);
                let kind = if order == Catapult {
                    Missile::Stone
                } else {
                    Missile::Apple
                };
                steps.push_back(Step::Play {
                    anim: item_anim(order),
                    face: Some(target),
                    effect: Effect::Throw {
                        kind,
                        target,
                        at: (0, 0),
                    },
                });
            }
            ThrowPurse | ThrowNet | ThrowWasps => {
                return Err("needs a ground point");
            }
            SetAle => {
                // 0x496510 [bin]
                let crouched = self.crouched(h)
                    && AnimTable::new(self.sprites[h].object()).has(ids::SET_ALE_CROUCHED);
                if !crouched {
                    stand(&mut steps);
                }
                steps.push_back(Step::Play {
                    anim: if crouched {
                        ids::SET_ALE_CROUCHED
                    } else {
                        ids::SET_ALE
                    },
                    face: None,
                    effect: Effect::SetAle,
                });
            }
            EatMeat | Whistle => {
                stand(&mut steps);
                steps.push_back(Step::Play {
                    anim: item_anim(order),
                    face: None,
                    effect: if order == Whistle {
                        Effect::Whistle
                    } else {
                        Effect::Eat
                    },
                });
            }
            Heal => {
                let anim = if target == h {
                    ids::HEAL_SELF
                } else {
                    steps.push_back(Step::Approach {
                        target,
                        reach: HEAL_REACH,
                    });
                    ids::HEAL
                };
                stand(&mut steps);
                steps.push_back(Step::Play {
                    anim,
                    face: Some(target),
                    effect: Effect::Heal(target),
                });
            }
            Shield | LegUp | Disguise | Spy => unreachable!("handled above"),
        }
        self.start_steps(h, steps);
        self.lock_melee(h, target, order);
        Ok(())
    }

    fn lock_melee(&mut self, h: usize, target: usize, order: Order) {
        if self.actions.auto_continue_melee
            && matches!(order, Order::Sword | Order::Punch)
            && self.is_hostile_npc(target)
            && let Some(hero) = self.actions.heroes.get_mut(&h)
        {
            let ready_at = if hero.steps.is_empty() && hero.running.is_none() {
                self.actions.now + AUTO_MELEE_CADENCE_TICKS
            } else {
                0
            };
            hero.melee_lock = Some((target, order, ready_at));
        }
    }

    pub fn order_sword_strike(
        &mut self,
        h: usize,
        target: usize,
        slot: usize,
    ) -> Result<(), &'static str> {
        self.can_order(h, Order::Sword, target)?;
        if self.melee_fatigue(h) >= sword::FATIGUE_LIMIT {
            self.enter_exhausted(h);
            return Err("exhausted");
        }
        if !self.hero_strikes(h).contains(&slot) {
            return Err("invalid strike slot");
        }
        let anim = sword::anim_of_strike(slot).ok_or("no strike anim")?;
        let reach = self
            .sword_of(h)
            .map_or(PUNCH_REACH, |p| p.reach(slot).1 * 0.8);
        let crouched = self.crouched(h);
        let mut steps = VecDeque::new();
        Self::stand_up(&mut steps, crouched);
        steps.push_back(Step::Approach { target, reach });
        steps.push_back(Step::Play {
            anim,
            face: Some(target),
            effect: Effect::Sword(target, slot),
        });
        self.start_steps(h, steps);
        self.lock_melee(h, target, Order::Sword);
        Ok(())
    }

    pub fn order_sword_gesture(
        &mut self,
        h: usize,
        target: usize,
        gesture: sword::CombatGesture,
    ) -> Result<usize, &'static str> {
        let usable = self.hero_strikes(h);
        let slot = self
            .sword_of(h)
            .and_then(|p| p.pick_gesture_slot(gesture, &usable))
            .ok_or("no usable sword strike")?;
        self.order_sword_strike(h, target, slot)?;
        Ok(slot)
    }

    /// Shared with [`crate::game::context_cursor_with_modifier`] so the hover cursor and click dispatch always
    /// agree.
    pub fn npc_context_order(
        &self,
        h: usize,
        target: usize,
        tie: bool,
    ) -> Result<Order, &'static str> {
        let n = self.actions.npcs.get(&target).ok_or("not a character")?;
        let down = n.down();
        let has_money = n.money > 0;
        let is_civ = n.is_civilian;
        let alerted = self.npc_alerted(target);
        let order = match (down, tie) {
            (true, true) => Order::Tie,
            (true, false) if has_money && self.can_order(h, Order::Search, target).is_ok() => {
                Order::Search
            }
            // The plain click ties when there is nothing to loot, ahead of the revive / take-body branch
            // (`FUN_0048be40`: `0x48c177`, `0x48c225`, then `FUN_00483500`) [bin].
            // 0x48c177..0x48c1cd [eng, user choice]
            (true, false) if self.can_order(h, Order::Tie, target).is_ok() => Order::Tie,
            (true, false) if self.can_order(h, Order::Carry, target).is_ok() => Order::Carry,
            (true, false) if self.hero_has_skill(h, SKILL_TIE) => Order::Tie,
            (true, false) => Order::Carry,
            (false, _)
                if !alerted
                    && has_money
                    && (is_civ || tie)
                    && self.can_order(h, Order::Pickpocket, target).is_ok() =>
            {
                Order::Pickpocket
            }
            // 0x470e50 0x48be40 [bin]
            (false, _) if !self.is_hostile_npc(target) => {
                return Err("not hostile");
            }
            (false, _) if alerted && self.can_order(h, Order::Sword, target).is_ok() => {
                Order::Sword
            }
            (false, _)
                if self.can_order(h, Order::Punch, target).is_err()
                    && self.can_order(h, Order::Sword, target).is_ok() =>
            {
                Order::Sword
            }
            (false, _) => Order::Punch,
        };
        Ok(order)
    }

    pub fn order_context(
        &mut self,
        h: usize,
        target: usize,
        tie: bool,
    ) -> Result<Order, &'static str> {
        if self.actions.heroes.contains_key(&target) {
            if self.hero_down(target) || self.hero_netted(target) {
                // FUN_00483500
                return self
                    .order_action(h, Order::Revive, target)
                    .map(|_| Order::Revive);
            }
            return Err("not downed or netted");
        }
        if !tie && self.beggar_cursor(h, target) == Some(true) && self.beggar_for(h, target) {
            // FUN_00470e50
            return self.order_give_money(h, target).map(|()| Order::Pickpocket);
        }
        let order = self.npc_context_order(h, target, tie)?;
        self.order_action(h, order, target).map(|_| order)
    }

    pub fn slot_order(&self, h: usize, slot: usize) -> Option<Order> {
        let st = self.actions.heroes.get(&h)?.stats.as_ref()?;
        match *st.slots.get(slot)? {
            ITEM_BOW => Some(Order::Shoot),
            ITEM_STRONG_PUNCH | ITEM_KNOCKOUT => Some(Order::Punch),
            ITEM_HEAL => Some(Order::Heal),
            ITEM_APPLE => Some(Order::ThrowApple),
            ITEM_CATAPULT => Some(Order::Catapult),
            ITEM_PURSE => Some(Order::ThrowPurse),
            ITEM_FOOD | ITEM_MEAT => Some(Order::EatMeat),
            ITEM_WHISTLE => Some(Order::Whistle),
            ITEM_NET => Some(Order::ThrowNet),
            ITEM_WASPS => Some(Order::ThrowWasps),
            ITEM_ALE => Some(Order::SetAle),
            ITEM_STRANGLE => Some(Order::Strangle),
            shield::ITEM_SHIELD | shield::ITEM_SHIELD_A => Some(Order::Shield),
            legup::ITEM_LEGUP => Some(Order::LegUp),
            disguise::ITEM_BEGGAR => Some(Order::Disguise),
            disguise::ITEM_SPY => Some(Order::Spy),
            _ => None,
        }
    }

    pub fn order_at(&mut self, h: usize, order: Order, at: (f32, f32)) -> Result<(), &'static str> {
        if order == Order::Shield {
            return self.order_shield_at(h, at);
        }
        if !order.targets_ground() {
            return Err("needs a character");
        }
        self.can_throw_at(h, order, at)?;
        let at = (at.0.round() as i32, at.1.round() as i32);
        // FUN_004df950 FUN_004dfe70 FUN_004dfcf0 [bin]
        let kind = match order {
            Order::ThrowNet => Missile::Net,
            Order::ThrowWasps => Missile::Nest,
            _ => Missile::Purse,
        };
        self.throw_steps(h, order, None, Effect::Throw { kind, target: usize::MAX, at });
        Ok(())
    }

    pub fn armed_hero(&self, selected: &[usize], order: Order) -> Option<usize> {
        selected
            .iter()
            .copied()
            .find(|&h| (0..3).any(|k| self.slot_order(h, k) == Some(order)))
            .or_else(|| selected.first().copied())
    }

    pub fn cancel_actions(&mut self, who: &[usize]) {
        for &h in who {
            if let Some(hero) = self.actions.heroes.get_mut(&h) {
                hero.melee_lock = None;
                if hero.busy() {
                    self.cancel(h);
                    self.hero_idle(h);
                }
            }
        }
    }

    /// FUN_00464b20 [inf]
    pub fn play_hero_action(&mut self, h: usize, anim: u16) -> bool {
        if !self.actions.heroes.contains_key(&h)
            || self.hero_down(h)
            || !AnimTable::new(self.sprites[h].object()).has(anim)
        {
            return false;
        }
        let mut steps = VecDeque::new();
        steps.push_back(Step::Play {
            anim,
            face: None,
            effect: Effect::None,
        });
        self.start_steps(h, steps);
        true
    }

    pub fn start_give_money(&mut self, h: usize, beggar: usize, reach: f32, anim: u16) {
        let mut steps = VecDeque::new();
        if self.crouched(h) {
            steps.push_back(Step::Play {
                anim: ids::STAND_UP,
                face: None,
                effect: Effect::None,
            });
            steps.push_back(Step::SetCrouched(false));
        }
        steps.push_back(Step::Approach {
            target: beggar,
            reach,
        });
        steps.push_back(Step::Play {
            anim,
            face: Some(beggar),
            effect: Effect::GiveMoney(beggar),
        });
        self.start_steps(h, steps);
    }

    pub fn order_drop(&mut self, h: usize) -> Result<(), &'static str> {
        let hero = self.actions.heroes.get(&h).ok_or("not a hero")?;
        if hero.netted.is_some() {
            return Err("trapped in a net");
        }
        if hero.carrying.is_none() {
            return Err("not carrying");
        }
        // [bin]
        let anim = self.leave_body_anim(h);
        self.start_steps(
            h,
            VecDeque::from([Step::Play {
                anim,
                face: None,
                effect: Effect::Drop,
            }]),
        );
        Ok(())
    }

    pub fn crouched(&self, h: usize) -> bool {
        self.sprites
            .get(h)
            .and_then(|s| s.motion.as_deref())
            .is_some_and(|m| m.crouched)
    }

    pub fn order_crouch(&mut self, h: usize, crouch: bool) -> Result<(), &'static str> {
        let Some(hero) = self.actions.heroes.get_mut(&h) else {
            return Err("not a hero");
        };
        if hero.netted.is_some() {
            return Err("trapped in a net");
        }
        hero.melee_lock = None;
        // [inf]
        if !crouch && self.hero_lying(h) {
            self.start_steps(h, VecDeque::new());
            return Ok(());
        }
        if self.crouched(h) == crouch {
            return Ok(());
        }
        let s = &self.sprites[h];
        let t = AnimTable::new(s.object());
        if !(t.has(ids::CROUCH_DOWN) && t.has(ids::CROUCH_IDLE) && t.has(ids::STAND_UP)) {
            return Err("cannot crouch");
        }
        if self.actions.heroes[&h].carrying.is_some() && crouch {
            return Err("carrying a body");
        }
        let moving = s.motion.as_deref().is_some_and(|m| m.is_moving()) && !self.in_legup_stance(h);
        if moving {
            // [inf]
            self.drop_shield(h);
            let now = self.actions.now;
            let s = &mut self.sprites[h];
            let obj = &s.rhs.objects[s.object];
            let m = s.motion.as_deref_mut().unwrap();
            m.crouched = crouch;
            let gait = if crouch {
                ids::CROUCH_WALK
            } else if m.running {
                anim::ids::RUN
            } else {
                anim::ids::WALK
            };
            m.anim = gait;
            m.group = t.group(obj, gait, m.dir).unwrap_or(m.group);
            m.frame = 0;
            m.frame_tick = u16::MAX;
            s.anim = gait;
            s.group = m.group;
            if crouch && let Some(hero) = self.actions.heroes.get_mut(&h) {
                hero.knock_grace_until = 0;
            }
            self.actions.push(ActionEvent::Crouched {
                tick: now,
                hero: h,
                crouched: crouch,
            });
            return Ok(());
        }
        let anim = if crouch {
            ids::CROUCH_DOWN
        } else {
            ids::STAND_UP
        };
        self.start_steps(
            h,
            VecDeque::from([
                Step::Play {
                    anim,
                    face: None,
                    effect: Effect::None,
                },
                Step::SetCrouched(crouch),
            ]),
        );
        Ok(())
    }

    pub fn on_npc_hit(
        &mut self,
        target: usize,
        source: Option<usize>,
        hit: Hit,
    ) -> Option<NpcState> {
        let now = self.actions.now;
        let n = self.actions.npcs.get(&target)?;
        if n.state == NpcState::Dead {
            return Some(NpcState::Dead);
        }
        // 0x471e54 0x482203 [bin]
        let mut hit = hit;
        if self.actions.invulnerable.contains(&target) {
            hit.health = 0;
            hit.ko = 0;
        }
        // FUN_00474d60 [bin]
        let floored = self.npc_floored(target);
        let posture = sword::HitPosture::from_anim(self.sprites[target].anim, false);
        self.freeze(target);
        self.actions.exhausted.remove(&target);
        self.actions.stimuli.hits.push((target, source));
        let n = self.actions.npcs.get_mut(&target)?;
        n.acts.clear();
        n.running = None;
        let was_down = n.down();
        // 0x48e610 FUN_00472070 [bin]
        let scale = if n.is_civilian {
            n.ko_scale
        } else {
            n.health.clamp(1, i32::from(u16::MAX)) as u16
        };
        add_ko_damage(&mut n.ko_meter, hit.ko, scale);
        n.health -= hit.health as i32;
        let mut events = vec![ActionEvent::Hit {
            tick: now,
            target,
            source,
            hit,
        }];
        let t = AnimTable::new(self.sprites[target].object());
        let mut play = None;
        if n.health <= 0 {
            n.state = NpcState::Dead;
            n.recover_at = None;
            events.push(ActionEvent::Died { tick: now, target });
            if !was_down {
                let anim =
                    sword::pick_reaction_anim(posture.killed_anim(), ids::HIT_DEAD, |a| t.has(a));
                play = Some((anim, true));
            }
        } else if hit.ko > 0 && !was_down && n.ko_meter > KO_DOWN_THRESHOLD {
            if n.ko_countdown == 0 {
                n.ko_countdown = n.ko_period;
            }
            let until =
                now.saturating_add(ko_recovery_ticks(n.ko_meter, n.ko_countdown, n.ko_period));
            n.state = NpcState::KnockedOut { until };
            n.recover_at = None;
            events.push(ActionEvent::KnockedOut {
                tick: now,
                target,
                until,
            });
            if !was_down {
                let anim =
                    sword::pick_reaction_anim(posture.fall_ko_anim(), ids::FALL_KO, |a| t.has(a));
                play = Some((anim, true));
            }
        } else if !was_down && !floored && (hit.health > 0 || hit.ko > 0) {
            let anim = sword::pick_reaction_anim(posture.hit_anim(), ids::HIT, |a| t.has(a));
            play = Some((anim, true));
        }
        let state = n.state;
        if was_down && state == NpcState::Dead {
            self.ai.forget_body(target);
        }
        // FUN_004748f0 FUN_00474ad0 0x48ec70 [bin]
        if play.is_some() {
            self.npc_cry(target);
        }
        let n = &self.actions.npcs[&target];
        if let Some((anim, hold)) = play {
            let dir = n.dir;
            let len = self.play(target, anim, dir, hold);
            if sword::is_hit_reaction_anim(anim)
                && let Some(n) = self.actions.npcs.get_mut(&target)
            {
                n.recover_at = Some(now + len.max(1));
            }
        }
        self.actions.events.extend(events);
        Some(state)
    }

    /// 0x48ec70 FUN_00433830 [bin]
    fn npc_cry(&mut self, i: usize) {
        let busy = self.ai.npc_of(i).is_some_and(|k| (0x29..=0x34).contains(&self.ai.npcs[k].sub));
        if !busy {
            let p = self.feet_of(i);
            // Sound sources and listeners must use the same AI height map, even
            // where a projectile would fall through to the ground.
            let z = self.ai.point3(self, i)[2];
            self.actions.noise(p, z, NoiseKind::Cry, i);
        }
    }

    /// FUN_00414360 FUN_0055f290 [bin]
    pub fn height_at(&self, pos: (f32, f32), area_hint: i16, layer: u16) -> f32 {
        let area = self.nav.as_ref().and_then(|n| n.area_of(pos, i32::from(area_hint), layer));
        self.ai.lift_in(area, pos)[2]
    }

    /// Soldier rank/tier of NPC sprite `i` (`profile.cpf` section 4 `+0x58`; 1 = officer) [bin].
    pub fn soldier_tier(&self, i: usize) -> Option<u32> {
        self.actions.soldier_tier.get(&i).copied()
    }

    /// Current health of hero or NPC sprite `i` (`vfunc +0xcc`).
    pub fn health_of(&self, i: usize) -> Option<i32> {
        self.actions
            .heroes
            .get(&i)
            .map(|h| h.health)
            .or_else(|| self.actions.npcs.get(&i).map(|n| n.health))
    }

    pub fn on_hit(&mut self, target: usize, source: Option<usize>, hit: Hit) -> Option<NpcState> {
        if self.actions.heroes.contains_key(&target) {
            self.on_hero_hit(target, source, hit)
        } else {
            self.on_npc_hit(target, source, hit)
        }
    }

    pub fn on_hero_hit(&mut self, h: usize, source: Option<usize>, mut hit: Hit) -> Option<NpcState> {
        let now = self.actions.now;
        // Cheat IMMUNITY (`+0x496`): `0x471e54` skips the KO damage, `0x482203` keeps the health [bin].
        if self.actions.invulnerable.contains(&h) {
            hit.health = 0;
            hit.ko = 0;
        }
        let hero = self.actions.heroes.get(&h)?;
        if hero.state == Some(NpcState::Dead) {
            return Some(NpcState::Dead);
        }
        let legup_hit = self.legup_in_hit_posture(h);
        let in_legup = self.legup_of(h).is_some();
        let carrying = hero.carrying.is_some();
        // FUN_00474d60 [bin]
        let floored = self.hero_floored(h);
        let was_crouched = self.crouched(h);
        let posture = sword::HitPosture::from_anim(self.sprites[h].anim, was_crouched);
        let saved_melee_lock = hero.melee_lock;
        let walk = if hero.busy() || legup_hit { None } else { self.walk_left(h) };
        if hero.busy() {
            self.cancel(h);
        }
        self.order_stop(&[h]);
        self.actions.exhausted.remove(&h);
        if carrying {
            self.drop_carried_body(h);
        }
        self.actions.stimuli.hits.push((h, source));
        // 0x49fa20
        let lucky = self.clover_saves(h, hit);
        let hero = self.actions.heroes.get_mut(&h)?;
        let was_down = hero.down();
        // 0x49f500 [bin]
        let scale = hero.health.clamp(1, i32::from(u16::MAX)) as u16;
        add_ko_damage(&mut hero.ko_meter, hit.ko, scale);
        hero.health -= hit.health as i32;
        if lucky {
            hero.health = crate::actions::items::CLOVER_HEALTH;
            hero.ko_meter = KO_METER_MAX;
        }
        let mut events = vec![ActionEvent::Hit {
            tick: now,
            target: h,
            source,
            hit,
        }];
        let t = AnimTable::new(self.sprites[h].object());
        let mut play = None;
        let mut clear_crouch = false;
        if hero.health <= 0 {
            hero.state = Some(NpcState::Dead);
            hero.recover_at = None;
            hero.resume = None;
            hero.melee_lock = None;
            hero.netted = None;
            clear_crouch = was_crouched;
            events.push(ActionEvent::Died {
                tick: now,
                target: h,
            });
            play = (!was_down).then(|| {
                sword::pick_reaction_anim(posture.killed_anim(), ids::HIT_DEAD, |a| t.has(a))
            });
        } else if (lucky || hit.ko > 0) && !was_down && hero.ko_meter > KO_DOWN_THRESHOLD {
            if hero.ko_countdown == 0 {
                hero.ko_countdown = hero.ko_period;
            }
            let until = if lucky {
                u64::MAX
            } else {
                now.saturating_add(ko_recovery_ticks(hero.ko_meter, hero.ko_countdown, hero.ko_period))
            };
            hero.state = Some(NpcState::KnockedOut { until });
            hero.recover_at = None;
            hero.resume = None;
            hero.melee_lock = None;
            hero.netted = None;
            clear_crouch = was_crouched;
            events.push(ActionEvent::KnockedOut {
                tick: now,
                target: h,
                until,
            });
            play = (!was_down).then(|| {
                sword::pick_reaction_anim(posture.fall_ko_anim(), ids::FALL_KO, |a| t.has(a))
            });
        } else if !was_down && !floored && (hit.health > 0 || hit.ko > 0) {
            play = Some(sword::pick_reaction_anim(
                posture.hit_anim(),
                ids::HIT,
                |a| t.has(a),
            ));
        } else if floored {
            hero.melee_lock = None;
        }
        if clear_crouch {
            if let Some(m) = self.sprites[h].motion.as_deref_mut() {
                m.crouched = false;
            }
            events.push(ActionEvent::Crouched {
                tick: now,
                hero: h,
                crouched: false,
            });
        }
        let state = self.actions.heroes[&h].state;
        // FUN_0049e760 0x49e8e8 FUN_0049e8f0 [bin]
        if legup_hit && !was_down {
            let survived = state == Some(NpcState::Active);
            self.legup_on_hit(h, survived);
            if survived {
                play = None;
            }
        } else if in_legup {
            self.legup_on_hit(h, false);
        }
        if let Some(anim) = play {
            let dir = sprite_dir(&self.sprites[h]);
            let len = self.play(h, anim, dir, true);
            if sword::is_hit_reaction_anim(anim) {
                let hero = self.actions.heroes.get_mut(&h).unwrap();
                hero.recover_at = Some(now + len.max(1));
                if walk.is_some() {
                    hero.resume = walk;
                }
                if self.actions.auto_continue_melee
                    && let Some((t, o, _)) = saved_melee_lock
                {
                    hero.melee_lock = Some((t, o, now + len.max(1) + 1));
                }
            }
        }
        self.actions.events.extend(events);
        state
    }

    pub fn hero_down(&self, h: usize) -> bool {
        self.actions.heroes.get(&h).is_some_and(|x| x.down())
    }

    pub fn hero_netted(&self, h: usize) -> bool {
        self.actions
            .heroes
            .get(&h)
            .is_some_and(|x| x.netted.is_some())
    }

    pub(crate) fn hero_sword_opponent(&self, h: usize) -> Option<usize> {
        let x = self.actions.heroes.get(&h)?;
        let (t, order, _) = x.melee_lock?;
        let there = order == Order::Sword
            && !x.steps.iter().any(|s| matches!(s, Step::Approach { .. }))
            && !self.hero_moving(h)
            && !self.is_down(t)
            && ground_dist(self.feet_of(h), self.feet_of(t)) <= AUTO_MELEE_MAX_RANGE;
        there.then_some(t)
    }

    /// FUN_0047dc00
    pub fn hero_melee_target(&self, h: usize) -> Option<usize> {
        self.actions.heroes.get(&h).and_then(|x| x.melee_lock.map(|l| l.0))
    }

    pub fn is_down(&self, i: usize) -> bool {
        self.hero_down(i) || self.actions.npcs.get(&i).is_some_and(|n| n.down())
    }

    fn crouched_any(&self, i: usize) -> bool {
        self.sprites
            .get(i)
            .and_then(|s| s.motion.as_deref())
            .is_some_and(|m| m.crouched)
    }

    fn dir_of(&self, i: usize) -> u8 {
        let Some(s) = self.sprites.get(i) else {
            return self.actions.npcs.get(&i).map_or(0, |n| n.dir);
        };
        match self.actions.npcs.get(&i) {
            Some(n) if s.motion.is_none() => n.dir,
            _ => sprite_dir(s),
        }
    }

    fn strike(&mut self, a: usize, t: usize, slot: usize) {
        let now = self.actions.now;
        let Some(ap) = self.sword_of(a).cloned() else {
            return;
        };
        if self.is_down(t) || self.sprites[t].hidden {
            return;
        }
        let (pa, pt) = (self.feet_of(a), self.feet_of(t));
        if ground_dist(pa, pt) > ap.reach(slot).1 + STRIKE_SLACK {
            return; // swung at the air
        }
        // FUN_00475bd0 [bin]
        if sword::LOW_STRIKES.contains(&slot) && !self.crouched_any(t) {
            return;
        }
        let attack_dir = dir_from_vector(pa.0 - pt.0, pa.1 - pt.1);
        // An idle standing hero attacked in melee by a hostile NPC automatically turns to face the
        // attacker (so frontal parry applies instead of back parry) and counterattacks once ready.
        let auto_defend = self.is_hostile_npc(a)
            && self.actions.heroes.get(&t).is_some_and(|x| {
                x.state == Some(NpcState::Active)
                    && !x.busy()
                    && x.carrying.is_none()
                    && x.flat.is_none()
                    && x.rising.is_none()
                    && x.resume.is_none()
            })
            && !self.crouched(t)
            && !self.hero_moving(t);
        if auto_defend {
            self.face_dir(t, attack_dir);
        }
        let ctx = sword::StrikeCtx {
            slot,
            attack_dir,
            victim_dir: self.dir_of(t),
            from_above: false,
            victim_crouched: self.crouched_any(t),
            // FUN_005c1dd0 0x5c1dd7..0x5c1e11 [bin]
            pc_skill: (self.actions.soldier_tier.get(&a) == Some(&0))
                .then(|| self.melee_skill(a)),
        };
        // FUN_00483d90 [bin]
        let knock = sword::knocks_down(&ap, slot);
        let flat = ctx.victim_crouched && self.actions.heroes.contains_key(&t) && knock;
        let vp = self.sword_of(t).cloned();
        let o = sword::resolve(&ap, vp.as_ref(), ctx, || self.actions.roll99());
        self.actions.push(ActionEvent::Strike {
            tick: now,
            by: a,
            target: t,
            slot,
            health: o.health,
            ko: o.ko,
            parried: o.parried,
        });
        // No noise here: Game.exe's strike code posts none (the victim's hit reaction cries instead,
        // see `NoiseKind::Cry`) [bin].
        if flat {
            // 0x49af1a 0x47881c [bin]
            self.knock_flat(t, a, false);
        } else {
            if o.health > 0 || o.ko > 0 {
                let victim_combat = self.actions.experience.get(&t).map_or(0, |e| e.level[0]);
                self.on_hit(
                    t,
                    Some(a),
                    Hit {
                        health: o.health,
                        ko: o.ko,
                    },
                );
                // 0x47e875..0x47e8d1 0x5c1dd0 [bin]
                if o.health > 0 && self.health_of(t).is_some_and(|hp| hp <= 0) {
                    let mine = self.actions.experience.get(&a).map_or(0, |e| e.level[0]);
                    let pts = stats::Experience::melee_kill_points(mine, victim_combat);
                    self.actions.add_experience(a, 0, pts);
                }
            } else {
                self.actions.stimuli.hits.push((t, Some(a)));
            }
            // FUN_00472070 0x4732ce FUN_00483d90 [bin]
            if knock && (o.health > 0 || o.ko > 0) && !self.is_down(t) {
                self.knock_flat(t, a, o.ko > 0);
            }
            if auto_defend && !self.hero_down(t) && !self.hero_floored(t) {
                if self
                    .actions
                    .heroes
                    .get(&t)
                    .is_some_and(|x| x.melee_lock.is_some())
                {
                } else if self
                    .actions
                    .heroes
                    .get(&t)
                    .is_some_and(|x| x.recover_at.is_some())
                {
                    if let Some(hero) = self.actions.heroes.get_mut(&t) {
                        hero.auto_counter = Some(a);
                    }
                } else {
                    self.queue_auto_counter(t, a);
                }
            }
        }
    }

    /// Turn sprite `i` to face `dir` (0..15) in-place without restarting its current animation.
    fn face_dir(&mut self, i: usize, dir: u8) {
        let dir = dir & 15;
        let Some(s) = self.sprites.get_mut(i) else {
            return;
        };
        let obj = &s.rhs.objects[s.object];
        let t = AnimTable::new(obj);
        if let Some(g) = t.group(obj, s.anim, dir) {
            s.group = g;
            if let Some(m) = s.motion.as_deref_mut() {
                m.dir = dir;
                m.group = g;
            }
        } else if let Some(m) = s.motion.as_deref_mut() {
            m.dir = dir;
        }
    }

    fn queue_auto_counter(&mut self, h: usize, attacker: usize) {
        if !self.is_hostile_npc(attacker)
            || self.is_down(attacker)
            || self.sprites.get(attacker).is_none_or(|s| s.hidden)
        {
            return;
        }
        if self.actions.heroes.get(&h).is_none_or(|x| {
            x.state != Some(NpcState::Active)
                || x.busy()
                || x.melee_lock.is_some()
                || x.carrying.is_some()
                || x.flat.is_some()
                || x.rising.is_some()
                || x.resume.is_some()
        }) || self.is_exhausted(h)
            || self.crouched(h)
            || self.hero_moving(h)
        {
            return;
        }
        if ground_dist(self.feet_of(h), self.feet_of(attacker)) > AUTO_COUNTER_RANGE {
            return;
        }
        if self.can_order(h, Order::Sword, attacker).is_ok() {
            let _ = self.order_action(h, Order::Sword, attacker);
        } else if self.can_order(h, Order::Punch, attacker).is_ok() {
            let _ = self.order_action(h, Order::Punch, attacker);
        }
    }

    /// An NPC always gets up after the fall **[inf without KO points: in the game its AI's next order does]**.
    /// FUN_00483d90 [bin] [inf: the original posture change on the next order is not traced]
    fn knock_flat(&mut self, i: usize, by: usize, get_up: bool) {
        let now = self.actions.now;
        if self.actions.npcs.contains_key(&i) {
            let n = &self.actions.npcs[&i];
            if n.down() || self.npc_floored(i) || self.actions.npc_knock_grace.get(&i).is_some_and(|&t| now < t) {
                return;
            }
            let posture = sword::HitPosture::from_anim(self.sprites[i].anim, false);
            self.freeze(i);
            self.actions.exhausted.remove(&i);
            self.actions.stimuli.hits.push((i, Some(by)));
            let n = self.actions.npcs.get_mut(&i).unwrap();
            n.acts.clear();
            n.running = None;
            let dir = n.dir;
            let t = AnimTable::new(self.sprites[i].object());
            let fall =
                sword::pick_reaction_anim(posture.fall_ko_anim(), ids::FALL_KO, |a| t.has(a));
            // `FUN_00483d90` calls the cry vfunc `+0x164` too (`0x483dbb`) [bin].
            self.npc_cry(i);
            let len = self.play(i, fall, dir, true);
            self.actions.npcs.get_mut(&i).unwrap().recover_at = Some(now + len.max(1));
            return;
        }
        if self.actions.heroes.get(&i).is_none_or(|x| x.down()) || self.hero_floored(i) {
            return;
        }
        let h = i;
        let crouched = self.crouched(h);
        if !crouched && self.actions.heroes[&h].knock_grace_until > now {
            return;
        }
        let legup_hit = self.legup_in_hit_posture(h);
        if legup_hit {
            self.legup_on_hit(h, false);
        }
        let posture = sword::HitPosture::from_anim(self.sprites[h].anim, crouched);
        let walk = if self.actions.heroes[&h].busy() || legup_hit {
            None
        } else {
            self.walk_left(h)
                .or_else(|| self.actions.heroes.get_mut(&h).and_then(|x| x.resume.take()))
        };
        if self.actions.heroes[&h].busy() {
            self.cancel(h);
        }
        self.order_stop(&[h]);
        self.actions.exhausted.remove(&h);
        self.actions.stimuli.hits.push((h, Some(by)));
        if crouched {
            if let Some(m) = self.sprites[h].motion.as_deref_mut() {
                m.crouched = false;
            }
            self.actions.push(ActionEvent::Crouched {
                tick: now,
                hero: h,
                crouched: false,
            });
        }
        let t = AnimTable::new(self.sprites[h].object());
        let anim = sword::pick_reaction_anim(posture.fall_ko_anim(), ids::FALL_KO, |a| t.has(a));
        let dir = sprite_dir(&self.sprites[h]);
        let len = self.play(h, anim, dir, true);
        let hero = self.actions.heroes.get_mut(&h).unwrap();
        hero.recover_at = Some(now + len.max(1));
        hero.flat = Some(anim);
        hero.get_up = get_up;
        hero.rising = None;
        hero.resume = walk;
        hero.auto_counter = None;
    }

    fn walk_left(&self, h: usize) -> Option<(Vec<crate::nav::PathPoint>, bool)> {
        self.sprites[h]
            .motion
            .as_deref()
            .filter(|m| m.is_moving())
            .map(|m| {
                let start = match &m.climb.transit {
                    Some(t) if m.path.get(t.end_idx()) == Some(t.end()) && m.next < t.end_idx() => {
                        t.end_idx()
                    }
                    _ => m.next,
                };
                (m.path[start..].to_vec(), m.running)
            })
    }

    /// Resume a paused hero walk by replanning from [`crate::orders::Mover::plan_from`] to the saved
    /// goal so a crossing in progress or a position change never warps back across a wall or area.
    fn resume_walk(
        &mut self,
        h: usize,
        path: Vec<crate::nav::PathPoint>,
        running: bool,
    ) -> bool {
        let Some(goal) = path.last().copied() else {
            return false;
        };
        let caps = self
            .actions
            .heroes
            .get(&h)
            .and_then(|x| x.stats.as_ref())
            .map_or(crate::nav::Caps::ALL, |st| {
                crate::nav::Caps::from_skills(&st.skills)
            });
        let planned = {
            let Some(m) = self.sprites.get(h).and_then(|s| s.motion.as_deref()) else {
                return false;
            };
            let (start_area, start) = m.plan_from();
            let start_layer = m
                .climb
                .transit
                .as_ref()
                .map_or(m.layer, |t| t.end().layer);
            match self.nav.as_ref() {
                Some(nav) => {
                    let fa = start_area
                        .or_else(|| nav.resolve(start, Some(start_layer), 32).map(|r| r.0));
                    match fa.and_then(|fa| nav.find_path_caps(fa, start, goal.area, goal.pos, caps))
                    {
                        Some(p) => p,
                        None if m.climb.transit.is_none()
                            && fa.is_some_and(|a| path[0].area == a) =>
                        {
                            path
                        }
                        None => return false,
                    }
                }
                None => path,
            }
        };
        let s = &mut self.sprites[h];
        let obj = &s.rhs.objects[s.object];
        let table = AnimTable::new(obj);
        if let Some(m) = s.motion.as_deref_mut()
            && m.follow(planned, running, obj, &table)
        {
            s.anim = m.anim;
            s.group = m.group;
            s.anim_hold = false;
            return true;
        }
        false
    }

    pub fn hero_walk_pending(&self, h: usize) -> bool {
        self.actions.heroes.get(&h).is_some_and(|x| x.resume.is_some())
    }

    /// Ensure a knocked-out or dead hero keeps their held fallen pose even if a move order ran.
    fn restore_down_pose(&mut self, h: usize) {
        let Some(state) = self.actions.heroes.get(&h).and_then(|x| x.state) else {
            return;
        };
        let target_anim = match state {
            NpcState::Dead => ids::HIT_DEAD,
            NpcState::KnockedOut { .. } => ids::FALL_KO,
            NpcState::Active => return,
        };
        let now = self.actions.now;
        if let Some(m) = self.sprites[h].motion.as_deref_mut() {
            m.path.clear();
            m.next = 0;
        }
        if !sword::is_fall_or_dead_anim(self.sprites[h].anim) {
            let dir = sprite_dir(&self.sprites[h]);
            let len = self.play(h, target_anim, dir, true);
            // Hold at the end of the fall so ordering a move never replays the fall from frame 0.
            let start = now.saturating_sub(len);
            self.sprites[h].anim_start = start;
            if let Some(m) = self.sprites[h].motion.as_deref_mut() {
                m.anim_start = start;
            }
        }
        if let Some(x) = self.actions.heroes.get_mut(&h) {
            x.resume = None;
            x.auto_counter = None;
        }
    }

    /// Intercept a move ordered while hero `h` is floored (`flat` or `rising`): store the path in
    /// `resume` and keep/start the fall or get-up animation without flashing `WALK` or looping.
    fn intercept_floored_move(&mut self, h: usize) {
        let path = self.walk_left(h);
        let Some(path) = path else {
            return;
        };
        self.order_stop(&[h]);
        let x = &self.actions.heroes[&h];
        let (flat, rising, at) = (x.flat, x.rising, x.recover_at);
        match (flat, rising, at) {
            (Some(fall), _, None) => self.rise(h, fall),
            (Some(fall), _, Some(end)) => {
                self.replay(h, fall, end);
                self.actions.heroes.get_mut(&h).unwrap().get_up = true;
            }
            (None, Some(up), Some(end)) => self.replay(h, up, end),
            (None, Some(_), None) => {
                self.actions.heroes.get_mut(&h).unwrap().rising = None;
            }
            _ => {}
        }
        if let Some(x) = self.actions.heroes.get_mut(&h) {
            x.resume = Some(path);
            x.auto_counter = None;
        }
    }

    pub fn drop_paused_walk(&mut self, h: usize) {
        if let Some(x) = self.actions.heroes.get_mut(&h) {
            x.melee_lock = None;
        }
        if self.hero_down(h) {
            self.restore_down_pose(h);
            return;
        }
        if self.hero_netted(h) {
            return;
        }
        if self.hero_floored(h) {
            if self.hero_moving(h) {
                self.intercept_floored_move(h);
            }
            return;
        }
        if let Some(x) = self.actions.heroes.get_mut(&h) {
            x.resume = None;
            x.auto_counter = None;
        }
    }

    pub fn hero_floored(&self, h: usize) -> bool {
        self.actions
            .heroes
            .get(&h)
            .is_some_and(|x| !x.down() && (x.flat.is_some() || x.rising.is_some()))
    }

    pub fn hero_lying(&self, h: usize) -> bool {
        self.actions
            .heroes
            .get(&h)
            .is_some_and(|x| !x.down() && x.flat.is_some() && x.recover_at.is_none() && !x.busy())
    }

    /// FUN_00474d60 FUN_00483d90 [bin]
    fn get_up_anim(&self, i: usize, fall: u16) -> Option<u16> {
        let t = AnimTable::new(self.sprites[i].object());
        let first = sword::get_up_for_fall(fall);
        [first, ids::GET_UP].into_iter().find(|&a| t.has(a))
    }

    /// FUN_00483d90 0x483f1e..0x483f77 [inf]
    fn dazed_after_get_up(&mut self, i: usize, finished: u16, ko_meter: u16, dir: u8, tick: u64) -> Option<u64> {
        if finished != ids::GET_UP_SWORD
            || ko_meter <= sword::DAZED_KO_METER
            || !AnimTable::new(self.sprites[i].object()).has(ids::SWORD_DAZED)
        {
            return None;
        }
        let len = self.play(i, ids::SWORD_DAZED, dir, true);
        Some(tick + len.max(1))
    }

    fn rise(&mut self, h: usize, fall: u16) {
        let now = self.actions.now;
        let up = self.get_up_anim(h, fall);
        let dir = sprite_dir(&self.sprites[h]);
        let len = up.map_or(0, |a| self.play(h, a, dir, true));
        let x = self.actions.heroes.get_mut(&h).unwrap();
        x.flat = None;
        x.get_up = false;
        x.rising = up;
        x.recover_at = Some(now + len.max(1));
    }

    /// Play `anim` on sprite `i` as if it had started so as to end at tick `end`.
    fn replay(&mut self, i: usize, anim: u16, end: u64) {
        let dir = sprite_dir(&self.sprites[i]);
        let len = self.play(i, anim, dir, true);
        let start = end.saturating_sub(len);
        self.sprites[i].anim_start = start;
        if let Some(m) = self.sprites[i].motion.as_deref_mut() {
            m.anim_start = start;
        }
    }

    pub(crate) fn npc_floored(&self, i: usize) -> bool {
        self.actions.npcs.get(&i).is_some_and(|n| n.recover_at.is_some())
            && (sword::is_fall_ko_anim(self.sprites[i].anim)
                || sword::is_get_up_anim(self.sprites[i].anim))
    }

    pub fn npc_action(&self, i: usize) -> Option<u16> {
        self.actions
            .npcs
            .get(&i)
            .and_then(|n| n.running)
            .map(|r| r.anim)
    }

    pub fn npc_busy(&self, i: usize) -> bool {
        self.actions.exhausted.contains_key(&i)
            || self.actions.npcs.get(&i).is_some_and(|n| {
                n.running.is_some()
                    || !n.acts.is_empty()
                    || n.recover_at.is_some()
                    || n.down()
                    || n.netted.is_some()
            })
    }

    fn npc_queue(&mut self, i: usize, acts: &[NpcAct]) -> bool {
        let Some(sp) = self.sprites.get(i) else {
            return false;
        };
        let t = AnimTable::new(sp.object());
        if acts.iter().any(|a| !t.has(a.anim)) || self.npc_busy(i) {
            return false;
        }
        let Some(n) = self.actions.npcs.get_mut(&i) else {
            return false;
        };
        n.acts.extend(acts.iter().copied());
        self.advance_npc(i);
        true
    }

    /// NPC `i` swings strike `slot` (anims 67..75, or 59 / 60 for the low strikes 0xd / 0xc) at
    /// `target`. False if it cannot now.
    pub fn npc_strike(&mut self, i: usize, target: usize, slot: usize) -> bool {
        if self.is_exhausted(i) {
            return false;
        }
        if self.melee_fatigue(i) >= sword::FATIGUE_LIMIT {
            self.enter_exhausted(i);
            return false;
        }
        let Some(anim) = sword::anim_of_strike(slot) else {
            return false;
        };
        self.npc_queue(
            i,
            &[NpcAct {
                anim,
                face: Some(target),
                effect: NpcEffect::Strike { target, slot },
            }],
        )
    }

    pub fn npc_bent(&self, i: usize) -> bool {
        self.actions.npcs.get(&i).is_some_and(|n| n.bent)
    }

    /// Archer `i` draws the bow and bends over the parapet toward `target` (element 0x1f: 85, 87,
    /// 234) [bin]. False if he cannot now.
    pub(crate) fn npc_bend(&mut self, i: usize, target: usize) -> bool {
        let act = |anim| NpcAct { anim, face: Some(target), effect: NpcEffect::None };
        let can = self.sprites.get(i).is_some_and(|s| {
            let t = AnimTable::new(s.object());
            [ids::BOW_BENT, ids::BOW_SHOOT_DOWN].iter().all(|&a| t.has(a))
        });
        can && self.npc_queue(i, &[act(ids::BOW_DRAW), act(ids::BOW_STRETCH), act(ids::BOW_BEND)])
    }

    /// FUN_0046e2e0 [bin]
    pub(crate) fn npc_unbend(&mut self, i: usize, to_run: bool) -> bool {
        let acts: &[u16] =
            if to_run { &[ids::LEAVE_PARAPET] } else { &[ids::BOW_STRAIGHTEN, ids::BOW_RELAX, ids::BOW_PUT_AWAY] };
        let acts: Vec<NpcAct> = acts.iter().map(|&anim| NpcAct { anim, face: None, effect: NpcEffect::None }).collect();
        let queued = self.npc_queue(i, &acts);
        if !queued && !self.npc_busy(i) && let Some(n) = self.actions.npcs.get_mut(&i) {
            n.bent = false;
        }
        queued
    }

    pub(crate) fn npc_leaves_parapet(&self, i: usize) -> bool {
        self.actions.npcs.get(&i).is_some_and(|n| n.running.is_some_and(|r| r.anim == ids::LEAVE_PARAPET))
    }

    pub(crate) fn npc_bend_broken(&mut self, i: usize) {
        if let Some(n) = self.actions.npcs.get_mut(&i) {
            n.bent = false;
        }
    }

    pub(crate) fn npc_struck(&self, i: usize) -> bool {
        self.actions.npcs.get(&i).is_some_and(|n| n.recover_at.is_some() || n.netted.is_some() || n.down())
    }

    pub fn npc_shoot(&mut self, i: usize, target: usize) -> bool {
        let face = Some(target);
        if self.npc_bent(i) {
            // 0x47b8a0 0x472cfb [bin]
            let act = |anim, effect| NpcAct { anim, face, effect };
            return self.npc_queue(
                i,
                &[
                    act(ids::BOW_SHOOT_DOWN, NpcEffect::Arrow { target }),
                    act(ids::BOW_STRETCH, NpcEffect::None),
                    act(ids::BOW_BEND, NpcEffect::None),
                ],
            );
        }
        if self.shoots_arc(i, target) && AnimTable::new(self.sprites[i].object()).has(ids::BOW_RAISE) {
            let act = |anim, effect| NpcAct { anim, face, effect };
            return self.npc_queue(
                i,
                &[
                    act(ids::BOW_DRAW, NpcEffect::None),
                    act(ids::BOW_RAISE, NpcEffect::None),
                    act(ids::BOW_SHOOT_ARC, NpcEffect::Arrow { target }),
                    act(ids::BOW_PUT_AWAY, NpcEffect::None),
                ],
            );
        }
        self.npc_queue(
            i,
            &[
                NpcAct {
                    anim: ids::BOW_DRAW,
                    face,
                    effect: NpcEffect::None,
                },
                NpcAct {
                    anim: ids::BOW_SHOOT,
                    face,
                    effect: NpcEffect::Arrow { target },
                },
                NpcAct {
                    anim: ids::BOW_PUT_AWAY,
                    face,
                    effect: NpcEffect::None,
                },
            ],
        )
    }

    /// Sprites without anim 189 fall back to kneeling with the wake at 159 **[inf]**.
    /// FUN_00424d50 FUN_00472070 [bin]
    pub fn npc_kneel(&mut self, i: usize, body: usize, wake: bool) -> bool {
        let face = Some(body);
        if wake && AnimTable::new(self.sprites[i].object()).has(ids::WAKE_COMRADE) {
            return self.npc_queue(
                i,
                &[NpcAct {
                    anim: ids::WAKE_COMRADE,
                    face,
                    effect: NpcEffect::Wake { target: body },
                }],
            );
        }
        let effect = if wake {
            NpcEffect::Wake { target: body }
        } else {
            NpcEffect::None
        };
        self.npc_queue(
            i,
            &[
                NpcAct {
                    anim: ids::KNEEL_DOWN,
                    face,
                    effect: NpcEffect::None,
                },
                NpcAct {
                    anim: ids::KNEELING,
                    face,
                    effect,
                },
                NpcAct {
                    anim: ids::KNEEL_UP,
                    face,
                    effect: NpcEffect::None,
                },
            ],
        )
    }

    /// FUN_00471090 [obs]
    pub fn npc_beggar_thanks(&mut self, beggar: usize, hero: usize) -> bool {
        if !self.sprites.get(beggar).is_some_and(|s| {
            !s.hidden && AnimTable::new(s.object()).has(crate::world::BEGGAR_THANKS_ANIM)
        }) {
            return false;
        }
        if self.actions.npcs.get(&beggar).is_none_or(|n| n.down() || n.netted.is_some()) {
            return false;
        }
        self.npc_queue(
            beggar,
            &[NpcAct {
                anim: crate::world::BEGGAR_THANKS_ANIM,
                face: Some(hero),
                effect: NpcEffect::None,
            }],
        )
    }

    /// FUN_0043d890 0x427cc9 0x4a26f5 0x4a2748 [bin]
    pub fn npc_side_glance(&mut self, i: usize, left_first: bool, alert: bool) -> bool {
        const GLANCE_RIGHT_CALM: u16 = 202;
        const GLANCE_LEFT_CALM: u16 = 203;
        const GLANCE_RIGHT_ALERT: u16 = 204;
        const GLANCE_LEFT_ALERT: u16 = 205;
        let Some(sp) = self.sprites.get(i) else {
            return false;
        };
        if sp.hidden {
            return false;
        }
        let t = AnimTable::new(sp.object());
        let (left, right) = if alert && t.has(GLANCE_LEFT_ALERT) && t.has(GLANCE_RIGHT_ALERT) {
            (GLANCE_LEFT_ALERT, GLANCE_RIGHT_ALERT)
        } else if t.has(GLANCE_LEFT_CALM) && t.has(GLANCE_RIGHT_CALM) {
            (GLANCE_LEFT_CALM, GLANCE_RIGHT_CALM)
        } else {
            return false;
        };
        let (first, second) = if left_first { (left, right) } else { (right, left) };
        self.npc_queue(
            i,
            &[
                NpcAct { anim: first, face: None, effect: NpcEffect::None },
                NpcAct { anim: second, face: None, effect: NpcEffect::None },
            ],
        )
    }

    /// 0x4a2590 [bin]
    pub fn npc_glance(&mut self, i: usize, left: bool, alert: bool) -> bool {
        let Some(sp) = self.sprites.get(i) else {
            return false;
        };
        if sp.hidden {
            return false;
        }
        let t = AnimTable::new(sp.object());
        let pick = |a: u16, c: u16| if alert && t.has(a) { Some(a) } else { t.has(c).then_some(c) };
        let Some(anim) = (if left { pick(205, 203) } else { pick(204, 202) }) else {
            return false;
        };
        self.npc_queue(i, &[NpcAct { anim, face: None, effect: NpcEffect::None }])
    }

    /// FUN_0048d1b0 FUN_004130b0 [bin]
    pub fn npc_point(&mut self, i: usize) -> bool {
        if self.sprites.get(i).is_none_or(|s| s.hidden) {
            return false;
        }
        self.npc_queue(i, &[NpcAct { anim: crate::ai::radio::POINT_ANIM, face: None, effect: NpcEffect::None }])
    }

    pub fn npc_cancel_glance(&mut self, i: usize) {
        let Some(n) = self.actions.npcs.get_mut(&i) else {
            return;
        };
        let is_glance = |a: u16, e: NpcEffect| (202..=205).contains(&a) && matches!(e, NpcEffect::None);
        if n.running.is_some_and(|r| is_glance(r.anim, r.effect))
            && n.acts.iter().all(|a| is_glance(a.anim, a.effect))
        {
            n.running = None;
            n.acts.clear();
        }
    }

    fn advance_npc(&mut self, i: usize) {
        let now = self.actions.now;
        for _ in 0..4 {
            let Some(n) = self.actions.npcs.get(&i) else {
                return;
            };
            if n.down() {
                return;
            }
            if let Some(mut r) = n.running {
                let t = now.saturating_sub(r.start);
                // Never on the start tick: the AI queues actions while `Scene::ai` is taken out.
                if !r.fired
                    && t > 0
                    && r.key.is_none_or(|k| t >= k)
                    && (r.key.is_some() || t >= r.len)
                {
                    r.fired = true;
                    self.actions.npcs.get_mut(&i).unwrap().running = Some(r);
                    self.npc_fire(i, r.effect);
                    if self
                        .actions
                        .npcs
                        .get(&i)
                        .is_none_or(|n| n.running.is_none())
                    {
                        return; // interrupted by the effect
                    }
                }
                if t < r.len {
                    return;
                }
                let n = self.actions.npcs.get_mut(&i).unwrap();
                n.running = None;
                match r.anim {
                    ids::BOW_BEND => n.bent = true,
                    ids::BOW_STRAIGHTEN | ids::LEAVE_PARAPET => n.bent = false,
                    _ => {}
                }
                let (dir, bent) = (n.dir, n.bent);
                let empty = n.acts.is_empty();
                if let NpcEffect::Strike { slot, .. } = r.effect {
                    self.on_strike_finished(i, slot);
                }
                if self.is_exhausted(i) {
                    return;
                }
                if empty {
                    // [inf]
                    let idle = self.sprites.get(i).map_or(anim::ids::STAND, |s| {
                        let t = AnimTable::new(s.object());
                        if bent && t.has(ids::BOW_BENT) { return ids::BOW_BENT; }
                        if t.has(anim::ids::STAND) || !t.has(anim::ids::IDLE_REST) { anim::ids::STAND } else { anim::ids::IDLE_REST }
                    });
                    self.play(i, idle, dir, false);
                    return;
                }
                continue;
            }
            if let Some(net) = self.actions.npcs.get(&i).and_then(|n| {
                n.acts.iter().find_map(|a| match a.effect {
                    NpcEffect::FreeNet { net } => Some(net),
                    _ => None,
                })
            }) && !self
                .actions
                .items
                .nets
                .iter()
                .any(|x| x.sprite == net && x.gone_at.is_none() && !x.victims.is_empty())
            {
                let dir = {
                    let n = self.actions.npcs.get_mut(&i).unwrap();
                    n.acts.clear();
                    n.dir
                };
                let idle = self.sprites.get(i).map_or(anim::ids::STAND, |s| {
                    let t = AnimTable::new(s.object());
                    if t.has(anim::ids::STAND) || !t.has(anim::ids::IDLE_REST) {
                        anim::ids::STAND
                    } else {
                        anim::ids::IDLE_REST
                    }
                });
                self.play(i, idle, dir, false);
                return;
            }
            let Some(act) = self.actions.npcs.get_mut(&i).unwrap().acts.pop_front() else {
                return;
            };
            let dir = match act.face {
                Some(t) => {
                    let (a, b) = (self.feet_of(i), self.feet_of(t));
                    if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1.0 {
                        self.dir_of(i)
                    } else {
                        dir_from_vector(b.0 - a.0, b.1 - a.1)
                    }
                }
                None => self.dir_of(i),
            };
            let Some(s) = self.sprites.get_mut(i) else {
                return;
            };
            if let Some(m) = s.motion.as_deref_mut()
                && act.anim != ids::LEAVE_PARAPET // he runs on from there
            {
                m.path.clear();
                m.next = 0;
            }
            let len = self.play(i, act.anim, dir, true);
            let Some(s) = self.sprites.get(i) else {
                return;
            };
            let key = key_tick(&s.object().groups[s.group]);
            self.actions.npcs.get_mut(&i).unwrap().running = Some(NpcRun {
                anim: act.anim,
                start: now,
                key,
                len,
                effect: act.effect,
                fired: false,
            });
            if len > 0 {
                return;
            }
        }
    }

    fn npc_fire(&mut self, i: usize, effect: NpcEffect) {
        match effect {
            NpcEffect::None => {}
            NpcEffect::Strike { target, slot } => self.strike(i, target, slot),
            NpcEffect::Arrow { target } => self.launch_arrow(i, target),
            NpcEffect::Wake { target } => {
                self.wake_character(target, i);
            }
            NpcEffect::Drink { ale } => self.drink_ale(i, ale),
            NpcEffect::FreeNet { net } => self.free_net(net, i),
        }
    }

    fn freeze(&mut self, i: usize) {
        let now = self.actions.now;
        self.ai.set_lock(i, crate::ai::LockOwner::Combat, true);
        let Some(s) = self.sprites.get_mut(i) else {
            return;
        };
        if let Some(m) = s.motion.as_deref_mut() {
            m.path.clear();
            m.next = 0;
            m.cancel_transit(self.nav.as_ref());
            let p = m.feet();
            let a = s.rhs.objects[s.object].anchor;
            s.pos = p;
            s.origin = (p.0 - a.0 as i32, p.1 - a.1 as i32);
            s.sort_y = p.1;
        }
        if s.walk.is_none() {
            return;
        }
        if let Some(w) = s.walk_state(now) {
            let a = s.object().anchor;
            s.pos = w.pos;
            s.origin = (w.pos.0 - a.0 as i32, w.pos.1 - a.1 as i32);
            s.sort_y = w.pos.1;
            s.group = w.group;
            if let Some(n) = self.actions.npcs.get_mut(&i) {
                n.dir = w.dir;
            }
        }
        s.walk = None;
        s.anim = anim::ids::STAND;
    }

    /// Play `anim` on sprite `i` facing `dir` from the current clock; returns its length in ticks.
    fn play(&mut self, i: usize, anim: u16, dir: u8, hold: bool) -> u64 {
        let now = self.actions.now;
        let Some(s) = self.sprites.get_mut(i) else {
            return 0;
        };
        let obj = &s.rhs.objects[s.object];
        let t = AnimTable::new(obj);
        let Some(g) = t.group(obj, anim, dir) else {
            return 0;
        };
        let len = anim::group_ticks(&obj.groups[g]);
        s.anim = anim;
        s.group = g;
        s.anim_start = now;
        s.anim_hold = hold;
        if let Some(m) = s.motion.as_deref_mut() {
            m.anim = anim;
            m.group = g;
            m.dir = dir & 15;
            m.anim_start = now;
            m.frame = 0;
            m.frame_tick = u16::MAX;
        }
        if let Some(n) = self.actions.npcs.get_mut(&i) {
            n.dir = dir & 15;
        }
        len
    }

    fn hero_idle(&mut self, h: usize) {
        let s = &self.sprites[h];
        let t = AnimTable::new(s.object());
        let crouched = self.crouched(h);
        let idle = if let Some(a) = self.shield_idle(h) {
            a
        } else if let Some(a) = self.carrier_idle(h) {
            a
        } else if crouched && t.has(ids::CROUCH_IDLE) {
            ids::CROUCH_IDLE
        } else {
            [anim::ids::IDLE_REST, anim::ids::STAND]
                .into_iter()
                .find(|&a| t.has(a))
                .unwrap_or(s.anim)
        };
        let dir = sprite_dir(s);
        self.play(h, idle, dir, false);
    }

    fn start_steps(&mut self, h: usize, mut steps: VecDeque<Step>) {
        self.shield_before_steps(h, &mut steps);
        // [inf]
        if let Some(fall) = self.actions.heroes.get(&h).and_then(|x| x.flat)
            && !self.hero_down(h)
        {
            if let Some(anim) = self.get_up_anim(h, fall) {
                steps.push_front(Step::Play {
                    anim,
                    face: None,
                    effect: Effect::None,
                });
            }
            let x = self.actions.heroes.get_mut(&h).unwrap();
            x.flat = None;
            x.get_up = false;
            x.rising = None;
            x.resume = None;
            x.recover_at = None;
        } else if let Some(x) = self.actions.heroes.get_mut(&h)
            && x.rising.is_some()
        {
            x.rising = None;
            x.recover_at = None;
            x.resume = None;
        }
        if self.actions.heroes.get(&h).is_some_and(|x| x.busy()) {
            let tick = self.actions.now;
            self.actions.push(ActionEvent::Cancelled { tick, hero: h });
        }
        if let Some(hero) = self.actions.heroes.get_mut(&h) {
            hero.steps = steps;
            hero.running = None;
            hero.approaching = None;
            hero.auto_counter = None;
            hero.melee_lock = None;
        }
        if self.world.bonuses.pending.is_some_and(|(bh, _)| bh == h) {
            self.world.bonuses.pending = None;
        }
        self.legup_exit_before_action(h);
        if self.legup_of(h).is_some() {
            return;
        }
        let walking = self.hero_moving(h);
        self.order_stop(&[h]);
        if walking && !self.hero_moving(h) {
            self.approach_in_stride(h);
        }
        self.advance_hero(h);
    }

    /// The hero's next walk to a target does not start from standing, so the chase rules of
    /// [`Scene::pursue`] hold from its first aim on (`FUN_0046bea0` goes by the posture, `+0x144`).
    fn approach_in_stride(&mut self, h: usize) {
        let goal = self.feet_of(h);
        if let Some(hero) = self.actions.heroes.get_mut(&h)
            && matches!(hero.steps.front(), Some(Step::Approach { .. }))
        {
            hero.approaching = Some(Approaching { goal, aimed_at: (-100_000, -100_000), tries: 0, aimed_tick: 0 });
        }
    }

    fn cancel(&mut self, h: usize) {
        let tick = self.actions.now;
        let Some(hero) = self.actions.heroes.get_mut(&h) else {
            return;
        };
        hero.steps.clear();
        hero.running = None;
        hero.approaching = None;
        hero.melee_lock = None;
        self.actions.push(ActionEvent::Cancelled { tick, hero: h });
    }

    /// Run hero `h`'s queue as far as it goes this tick.
    fn advance_hero(&mut self, h: usize) {
        if self.legup_of(h).is_some_and(|l| !matches!(l, legup::LegUp::Rider { phase: legup::RiderPhase::Approach, .. })) {
            return;
        }
        let now = self.actions.now;
        for _ in 0..8 {
            let Some(hero) = self.actions.heroes.get(&h) else {
                return;
            };
            let Some(hs) = self.sprites.get(h) else {
                return;
            };
            let moving = hs.motion.as_deref().is_some_and(|m| m.is_moving());
            if let Some(mut r) = hero.running {
                if moving {
                    self.cancel(h);
                    return;
                }
                let t = now.saturating_sub(r.start);
                if !r.fired && r.key.is_some_and(|k| t >= k) {
                    r.fired = true;
                    self.actions.heroes.get_mut(&h).unwrap().running = Some(r);
                    self.fire(h, r.effect);
                }
                if t < r.len {
                    return;
                }
                if !r.fired {
                    self.fire(h, r.effect);
                }
                let hero = self.actions.heroes.get_mut(&h).unwrap();
                hero.running = None;
                let empty = hero.steps.is_empty();
                if empty
                    && let Some((target, order, 0)) = hero.melee_lock
                {
                    hero.melee_lock = Some((target, order, now + AUTO_MELEE_CADENCE_TICKS));
                }
                if let Effect::Sword(_, slot) = r.effect {
                    self.on_strike_finished(h, slot);
                }
                if self.is_exhausted(h) {
                    return;
                }
                if empty {
                    self.hero_idle(h);
                    return;
                }
                continue;
            }
            let Some(step) = hero.steps.front().copied() else {
                return;
            };
            match step {
                Step::SetCrouched(c) => {
                    if let Some(m) = self.sprites[h].motion.as_deref_mut() {
                        m.crouched = c;
                    }
                    if c && let Some(hero) = self.actions.heroes.get_mut(&h) {
                        hero.knock_grace_until = 0;
                    }
                    self.actions.push(ActionEvent::Crouched {
                        tick: now,
                        hero: h,
                        crouched: c,
                    });
                    let hero = self.actions.heroes.get_mut(&h).unwrap();
                    hero.steps.pop_front();
                    if hero.steps.is_empty() {
                        self.hero_idle(h);
                        return;
                    }
                }
                Step::ApproachPoint { at, reach } => {
                    let tp = (at.0 as f32, at.1 as f32);
                    if !self.approach_to(h, tp, None, reach, moving) {
                        return;
                    }
                    self.order_stop(&[h]);
                    if self.hero_moving(h) {
                        return;
                    }
                    let hero = self.actions.heroes.get_mut(&h).unwrap();
                    hero.approaching = None;
                    hero.steps.pop_front();
                }
                Step::Approach { target, reach } => {
                    let shot = self.actions.heroes[&h].steps.iter().any(|s| matches!(s, Step::Play { effect: Effect::Shoot(_), .. }));
                    let ready = if shot {
                        self.approach_shot(h, target, moving)
                    } else {
                        self.approach(h, target, reach, moving)
                    };
                    if !ready {
                        return;
                    }
                    self.order_stop(&[h]);
                    if self.hero_moving(h) {
                        // In reach on a climb / jump that cannot stop midway: wait for its end.
                        return;
                    }
                    let hero = self.actions.heroes.get_mut(&h).unwrap();
                    hero.approaching = None;
                    hero.steps.pop_front();
                }
                Step::Play { anim, face, effect } => {
                    // A `BOOM` target never walks into range: `can_still` refuses it below.
                    if let Effect::Shoot(target) = effect
                        && !self.is_shootable_target(target)
                    {
                        if !self.target_in_bow_range(h, target) || (moving && self.inside_building(h)) {
                            if !self.approach_shot(h, target, moving) {
                                return;
                            }
                            self.order_stop(&[h]);
                            if self.hero_moving(h) {
                                return;
                            }
                            self.actions.heroes.get_mut(&h).unwrap().approaching = None;
                            if !self.target_in_bow_range(h, target) {
                                self.cancel(h);
                                return;
                            }
                            continue;
                        }
                        if moving
                            && let Some(ap) = self.actions.heroes[&h].approaching
                            && self.sprites[h]
                                .motion
                                .as_deref()
                                .and_then(|m| m.path.last())
                                .is_some_and(|p| {
                                    (p.pos.0 - ap.goal.0).abs() + (p.pos.1 - ap.goal.1).abs() < 1.0
                                })
                        {
                            self.order_stop(&[h]);
                            if self.hero_moving(h) {
                                return;
                            }
                            self.actions.heroes.get_mut(&h).unwrap().approaching = None;
                            continue;
                        }
                    }
                    // FUN_00472070 0x472b88 [bin]
                    if let Effect::Shoot(target) = effect
                        && anim == ids::BOW_SHOOT
                        && !moving
                        && self.shoots_arc(h, target)
                    {
                        let t = AnimTable::new(self.sprites[h].object());
                        let raise = t.has(ids::BOW_RAISE);
                        let steps = &mut self.actions.heroes.get_mut(&h).unwrap().steps;
                        steps[0] = Step::Play { anim: ids::BOW_SHOOT_ARC, face, effect };
                        if raise {
                            steps.push_front(Step::Play { anim: ids::BOW_RAISE, face, effect: Effect::None });
                        }
                        continue;
                    }
                    if moving {
                        if self.sprites[h]
                            .motion
                            .as_deref()
                            .is_some_and(|m| m.climb.transit.is_some())
                        {
                            return;
                        }
                        self.cancel(h);
                        return;
                    }
                    if let Effect::PickUp(b) = effect
                        && !self.can_collect_bonus(h, b)
                    {
                        self.cancel(h);
                        return;
                    }
                    if let Effect::Punch(t)
                    | Effect::Shoot(t)
                    | Effect::Tie(t)
                    | Effect::Finish(t)
                    | Effect::Lift(t)
                    | Effect::Sword(t, _)
                    | Effect::Search(t)
                    | Effect::Pickpocket(t)
                    | Effect::Revive(t)
                    | Effect::Heal(t) = effect
                        && self.can_still(h, effect, t).is_err()
                    {
                        self.cancel(h);
                        return;
                    }
                    if let Some(order) = effect_item_order(effect) {
                        let t = if let Effect::Strangle(t) = effect { t } else { h };
                        let ok = match effect {
                            Effect::Throw { target: usize::MAX, at, .. } => {
                                self.can_throw_at(h, order, (at.0 as f32, at.1 as f32)).is_ok()
                            }
                            Effect::Throw { target, .. } if self.is_boom(target) => self.can_aim_target(h, order, target).is_ok(),
                            Effect::Throw { target, .. } => {
                                self.can_order(h, order, target).is_ok()
                                    && self.in_throw_range(h, order, self.feet_of(target), Some(target))
                            }
                            _ => self.can_order(h, order, t).is_ok(),
                        };
                        if !ok {
                            self.cancel(h);
                            return;
                        }
                    }
                    let face_at = match effect {
                        Effect::Throw {
                            target: usize::MAX,
                            at,
                            ..
                        } => Some((at.0 as f32, at.1 as f32)),
                        _ => face.map(|t| self.feet_of(t)),
                    };
                    let dir = match face_at {
                        Some(b) => {
                            let a = self.feet_of(h);
                            if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1.0 {
                                sprite_dir(&self.sprites[h])
                            } else {
                                dir_from_vector(b.0 - a.0, b.1 - a.1)
                            }
                        }
                        None => sprite_dir(&self.sprites[h]),
                    };
                    let len = self.play(h, anim, dir, true);
                    let s = &self.sprites[h];
                    let key = match effect {
                        // 0x496510 [bin]
                        Effect::Strangle(t) => {
                            self.stop_victim(t, h);
                            None
                        }
                        // Cases 0x24 / 0x27: the body is taken / put down from the first tick.
                        Effect::Lift(_) | Effect::Drop if self.carry_effect_at_start(h, anim) => Some(0),
                        _ => key_tick(&s.object().groups[s.group]),
                    };
                    let hero = self.actions.heroes.get_mut(&h).unwrap();
                    hero.steps.pop_front();
                    hero.running = Some(Running {
                        anim,
                        start: now,
                        key,
                        len,
                        effect,
                        fired: false,
                    });
                    if len == 0 {
                        continue;
                    }
                    return;
                }
            }
        }
    }

    fn can_still(&self, h: usize, effect: Effect, t: usize) -> Result<(), &'static str> {
        match effect {
            Effect::Punch(_) => self.can_order(h, Order::Punch, t),
            Effect::Sword(..) => self.can_order(h, Order::Sword, t),
            Effect::Shoot(_) => {
                if self.is_shootable_target(t) {
                    self.can_shoot_target(h, t)
                } else {
                    self.can_order(h, Order::Shoot, t)
                }
            }
            Effect::Tie(_) => self.can_order(h, Order::Tie, t),
            Effect::Finish(_) => self.can_order(h, Order::Finish, t),
            Effect::Lift(_) => self.can_order(h, Order::Carry, t),
            Effect::Search(_) => self.can_order(h, Order::Search, t),
            Effect::Pickpocket(_) => self.can_order(h, Order::Pickpocket, t),
            Effect::Revive(_) => self.can_order(h, Order::Revive, t),
            Effect::Heal(_) => self.can_order(h, Order::Heal, t),
            _ => Ok(()),
        }
    }

    fn hero_moving(&self, h: usize) -> bool {
        self.sprites
            .get(h)
            .and_then(|s| s.motion.as_deref())
            .is_some_and(|m| m.is_moving())
    }

    fn target_gait(&self, target: usize) -> Option<bool> {
        let s = self.sprites.get(target)?;
        let m = s.motion.as_deref()?;
        if m.is_moving() {
            return Some(m.running);
        }
        match s.anim {
            anim::ids::RUN => Some(true),
            anim::ids::WALK | ids::CROUCH_WALK | ids::DRUNK_WALK => Some(false),
            _ => None,
        }
    }

    fn approach(&mut self, h: usize, target: usize, reach: f32, moving: bool) -> bool {
        let blow = self.actions.heroes.get(&h).and_then(|x| {
            x.steps.iter().skip(1).find_map(|s| match s {
                Step::Play { effect, .. } if !matches!(effect, Effect::None) => Some(*effect),
                _ => None,
            })
        });
        if let Some(blow @ (Effect::Punch(_) | Effect::Strangle(_) | Effect::Sword(..))) = blow
            && let Some(runs) = self.target_gait(target)
        {
            return self.pursue(h, target, reach, moving, runs, matches!(blow, Effect::Sword(..)));
        }
        let tp = self.feet_of(target);
        let target_layer = self
            .sprites
            .get(target)
            .and_then(|s| s.motion.as_deref())
            .map(|m| m.layer);
        self.approach_to(h, tp, target_layer, reach, moving)
    }

    /// FUN_004a0020 0x4a4fe8 [bin] FUN_0046dae0 FUN_0046bea0 0x40000 FUN_0047c600
    fn pursue(&mut self, h: usize, target: usize, reach: f32, moving: bool, target_runs: bool, sword: bool) -> bool {
        let now = self.actions.now;
        let (hp, tp) = (self.feet_of(h), self.feet_of(target));
        let place = |s: &Scene, i: usize| {
            s.sprites.get(i).and_then(|s| s.motion.as_deref()).map(|m| (m.area, m.layer, m.climb.transit.is_some()))
        };
        let (area, _, in_transit) = place(self, h).unwrap_or_default();
        let (target_area, target_layer) = place(self, target).map_or((None, None), |p| (p.0, Some(p.1)));
        let stop = reach.max(4.0);
        let near = if sword {
            ground_dist(hp, tp) <= stop
        } else {
            (hp.0 - tp.0).hypot(hp.1 - tp.1) < stop * ARRIVE_FACTOR
        };
        let same_level = area == target_area
            || (!moving && (self.foot3(h).2 - self.foot3(target).2).abs() <= 40.0);
        if near && !in_transit && !self.inside_building(h) && same_level {
            if sword {
                self.draw_into_swordfight(target, h);
            }
            return true;
        }
        let tpi = (tp.0.round() as i32, tp.1.round() as i32);
        let state = self.actions.heroes.get(&h).and_then(|x| x.approaching);
        let path_goal = self.sprites[h].motion.as_deref().and_then(|m| m.path.last()).map(|p| p.pos);
        let strayed = state.is_some_and(|a| (a.aimed_at.0 - tpi.0).abs().max((a.aimed_at.1 - tpi.1).abs()) > AIM_MOVED);
        if let Some(a) = state {
            if moving && path_goal.is_some_and(|g| (g.0 - a.goal.0).abs() + (g.1 - a.goal.1).abs() > 0.5) {
                self.cancel(h); // re-ordered by the player
                return false;
            }
            if moving && !(strayed && now >= a.aimed_tick + AIM_TICKS) {
                return false;
            }
            if !moving && a.tries >= 3 && !strayed {
                self.cancel(h);
                return false;
            }
        }
        let running = self.sprites[h].motion.as_deref().is_some_and(|m| m.running);
        let chasing = state.is_some();
        if chasing && !sword {
            let range = if running && target_runs { 3.0 } else { 2.0 } * stop;
            let dz = self.foot3(h).2 - self.foot3(target).2;
            if (hp.0 - tp.0).hypot(hp.1 - tp.1).hypot(dz) < range {
                self.npc_event_stop(target);
            }
        }
        if !self.approach_move(h, tp, target_layer, running) {
            if !(moving && chasing) {
                self.cancel(h);
            }
            return false;
        }
        let goal = {
            let Some(m) = self.sprites[h].motion.as_deref_mut() else { return false };
            if chasing && (running || !target_runs) {
                m.speed = crate::orders::SPEED * PURSUIT_SPEED;
            }
            m.path.last().map_or(tp, |p| p.pos)
        };
        if let Some(hero) = self.actions.heroes.get_mut(&h) {
            let tries = if strayed { 1 } else { state.map_or(0, |a| a.tries) + 1 };
            hero.approaching = Some(Approaching { goal, aimed_at: tpi, tries, aimed_tick: now });
        }
        false
    }

    fn npc_event_stop(&mut self, t: usize) {
        if self.npc_busy(t) || self.npc_state(t) != Some(NpcState::Active) {
            return;
        }
        let mut ai = std::mem::take(&mut self.ai);
        ai.on_event_stop(self, t);
        self.ai = ai;
    }

    fn draw_into_swordfight(&mut self, t: usize, h: usize) {
        if self.npc_busy(t)
            || !self.is_hostile_npc(t)
            || self.actions.npcs.get(&t).is_some_and(|n| n.rider || n.state != NpcState::Active)
        {
            return;
        }
        let mut ai = std::mem::take(&mut self.ai);
        ai.on_enter_swordfight(self, t, h);
        self.ai = ai;
    }

    fn approach_move(
        &mut self,
        h: usize,
        target: (f32, f32),
        target_layer: Option<u16>,
        running: bool,
    ) -> bool {
        let Some(nav) = self.nav.as_ref() else {
            return false;
        };
        let start_layer = self
            .sprites
            .get(h)
            .and_then(|s| s.motion.as_deref())
            .map(|m| m.climb.transit.as_ref().map_or(m.layer, |t| t.end().layer));
        let Some((ta, tp)) = nav
            .resolve(target, target_layer.or(start_layer), 32)
            .or_else(|| nav.resolve(target, None, 32))
        else {
            return false;
        };
        self.order_move_into(&[h], ta, tp, running) > 0
    }

    fn approach_to(
        &mut self,
        h: usize,
        tp: (f32, f32),
        target_layer: Option<u16>,
        reach: f32,
        moving: bool,
    ) -> bool {
        let hp = self.feet_of(h);
        let (in_transit, plan_pos) = self
            .sprites
            .get(h)
            .and_then(|s| s.motion.as_deref())
            .map_or((false, hp), |m| (m.climb.transit.is_some(), m.plan_from().1));
        let d = ground_dist(hp, tp);
        let d_plan = ground_dist(plan_pos, tp);
        if d <= reach && (!in_transit || d_plan <= reach) && !self.inside_building(h) {
            return true;
        }
        let tpi = (tp.0.round() as i32, tp.1.round() as i32);
        let state = self.actions.heroes.get(&h).and_then(|x| x.approaching);
        let path_goal = self.sprites[h]
            .motion
            .as_deref()
            .and_then(|m| m.path.last())
            .map(|p| p.pos);
        let target_moved =
            state.is_some_and(|a| (a.aimed_at.0 - tpi.0).abs() + (a.aimed_at.1 - tpi.1).abs() > 12);
        if let Some(a) = state {
            if moving
                && path_goal.is_some_and(|g| (g.0 - a.goal.0).abs() + (g.1 - a.goal.1).abs() > 0.5)
            {
                self.cancel(h); // re-ordered by the player
                return false;
            }
            if moving && !target_moved {
                return false;
            }
            if !moving && a.tries >= 3 && !target_moved {
                self.cancel(h);
                return false;
            }
        }
        let dist_dir = d_plan.max(1e-3);
        let (dx, dy) = (
            (plan_pos.0 - tp.0) / dist_dir,
            (plan_pos.1 - tp.1) * Y_STRETCH / dist_dir,
        );
        let r = reach * 0.6;
        let goal = (tp.0 + dx * r, tp.1 + dy * r / Y_STRETCH);
        let running = self.sprites[h].motion.as_deref().is_some_and(|m| m.running);
        let tries = if target_moved {
            1
        } else {
            state.map_or(0, |a| a.tries) + 1
        };
        const AROUND: [(f32, f32); 7] =
            [(0.85, 0.0), (0.6, 0.5), (0.6, -0.5), (0.85, 1.0), (0.85, -1.0), (0.6, 1.6), (0.6, -1.6)];
        let ranged = reach > 100.0;
        let around = |&(f, turn): &(f32, f32)| {
            let (c, s) = (turn.cos(), turn.sin());
            let (rx, ry) = (dx * c - dy * s, dx * s + dy * c);
            (tp.0 + rx * reach * f, tp.1 + ry * reach * f / Y_STRETCH)
        };
        if !self.approach_move(h, goal, target_layer, running)
            && !(ranged && AROUND.iter().any(|a| self.approach_move(h, around(a), target_layer, running)))
            && !self.approach_move(h, tp, target_layer, running)
        {
            if moving && state.is_some() {
                return false;
            }
            self.cancel(h);
            return false;
        }
        let goal = self.sprites[h]
            .motion
            .as_deref()
            .and_then(|m| m.path.last())
            .map_or(goal, |p| p.pos);
        if let Some(hero) = self.actions.heroes.get_mut(&h) {
            hero.approaching = Some(Approaching {
                goal,
                aimed_at: tpi,
                tries,
                aimed_tick: self.actions.now,
            });
        }
        false
    }

    fn fire(&mut self, h: usize, effect: Effect) {
        if let Effect::Punch(t) | Effect::Shoot(t) | Effect::Lift(t) | Effect::Tie(t)
            | Effect::Finish(t) | Effect::Sword(t, _) | Effect::Search(t)
            | Effect::Pickpocket(t) | Effect::Revive(t) | Effect::Heal(t)
            | Effect::Throw { target: t, .. } | Effect::Strangle(t) = effect
            && t != h && self.sprites.get(t).is_some_and(|s| s.hidden) && !self.inside_building(t)
            && (self.actions.npcs.contains_key(&t) || self.actions.heroes.contains_key(&t))
        {
            return;
        }
        let now = self.actions.now;
        match effect {
            Effect::None => {}
            Effect::Punch(t) => {
                // FUN_0047ac90 0x47ae8b..0x47aeb6 0x5fc6d0 [bin]
                let (hp, tp) = (self.feet_of(h), self.feet_of(t));
                let distance = (hp.0 - tp.0).hypot(hp.1 - tp.1);
                if self.actions.auto_continue_melee && distance > PUNCH_EXEC_REACH && self.npc_state(t) == Some(NpcState::Active) {
                    self.retry_attack(h, t, PUNCH_REACH, ids::PUNCH, Effect::Punch(t));
                    return;
                }
                let in_reach = distance <= PUNCH_EXEC_REACH;
                if in_reach && self.npc_state(t) == Some(NpcState::Active) {
                    let strong = self
                        .actions
                        .heroes
                        .get(&h)
                        .and_then(|x| x.stats.as_ref())
                        .is_some_and(|s| s.has_item(ITEM_STRONG_PUNCH));
                    let base_ko = if strong { PUNCH_KO_STRONG } else { PUNCH_KO };
                    let ko = sword::punch_ko_for_difficulty(base_ko, self.actions.difficulty);
                    self.on_npc_hit(t, Some(h), Hit { health: 0, ko });
                    let p = self.feet_of(t);
                    let z = self.ai.point3(self, t)[2];
                    self.actions.noise(p, z, NoiseKind::Punch, h);
                }
            }
            Effect::Shoot(t) => self.shoot(h, t),
            Effect::Sword(t, slot) => {
                let reach = self.sword_of(h).map_or(PUNCH_REACH, |p| p.reach(slot).1);
                if self.actions.auto_continue_melee
                    && ground_dist(self.feet_of(h), self.feet_of(t)) > reach + STRIKE_SLACK
                    && self.npc_state(t) == Some(NpcState::Active)
                    && let Some(anim) = sword::anim_of_strike(slot)
                {
                    self.retry_attack(h, t, reach * 0.8, anim, Effect::Sword(t, slot));
                    return;
                }
                self.strike(h, t, slot);
            }
            Effect::Lift(t) => {
                if let Some(n) = self.actions.npcs.get_mut(&t) {
                    n.carried_by = Some(h);
                }

                if let Some(x) = self.actions.heroes.get_mut(&h) {
                    x.carrying = Some(t);
                }
                let (lift, _, _, dir) = self.carried_body(h, sprite_dir(&self.sprites[h]));
                self.play(t, lift, dir, true);
                self.follow_carrier(t, h);
                self.actions.push(ActionEvent::PickedUp {
                    tick: now,
                    target: t,
                    by: h,
                });
            }
            Effect::Drop => {
                self.drop_carried_body(h);
            }
            Effect::Tie(t) => {
                // 0x49a6a6..0x49a6d7 FUN_00464630 [bin]
                if self.can_order(h, Order::Tie, t).is_err() {
                    return;
                }
                if let Some(n) = self.actions.npcs.get_mut(&t) {
                    n.tied = true;
                }
                if AnimTable::new(self.sprites[t].object()).has(ids::TIED_LIE) {
                    let dir = self.dir_of(t);
                    self.play(t, ids::TIED_LIE, dir, false);
                }
                self.actions.push(ActionEvent::Tied {
                    tick: now,
                    target: t,
                    by: h,
                });
            }
            Effect::Finish(t) => {
                // 0x47708f..0x4771af 0x4737fe 0x4a5a00 0x48ec70 [bin]
                if self.can_order(h, Order::Finish, t).is_err()
                    || ground_dist(self.feet_of(h), self.feet_of(t)) > FINISH_CHECK_REACH
                {
                    return;
                }
                let health = self.actions.npcs[&t].health.clamp(1, i32::from(u16::MAX)) as u16;
                self.on_hit(t, Some(h), Hit { health, ko: 0 });
            }
            Effect::PickUp(b) => {
                self.pick_up_bonus(h, b);
            }
            Effect::Search(t) | Effect::Pickpocket(t) => {
                let pickpocket = matches!(effect, Effect::Pickpocket(_));
                let slack = if pickpocket {
                    BODY_REACH * 2.5
                } else {
                    BODY_REACH * 1.5
                };
                let in_reach = ground_dist(self.feet_of(h), self.feet_of(t)) <= slack;
                let alerted = self.npc_alerted(t);
                if in_reach
                    && let Some(n) = self.actions.npcs.get_mut(&t)
                    && n.carried_by.is_none()
                    && if pickpocket {
                        !n.down() && !alerted
                    } else {
                        n.down()
                    }
                {
                    let amount = std::mem::take(&mut n.money);
                    if amount > 0 {
                        self.actions.purse += amount;
                        self.actions.stolen.push((t, amount));
                        self.actions.push(ActionEvent::Stole {
                            tick: now,
                            target: t,
                            by: h,
                            amount,
                        });
                    }
                }
            }
            Effect::Revive(t) => {
                if ground_dist(self.feet_of(h), self.feet_of(t)) <= REVIVE_REACH * 1.5 {
                    if let Some(net) = self.actions.heroes.get(&t).and_then(|x| x.netted) {
                        self.free_net(net, h);
                    }
                    if self.actions.heroes.get(&t).is_some_and(|x| x.down()) {
                        self.wake_character(t, h);
                    }
                }
            }
            Effect::Heal(t) => {
                if t == h || ground_dist(self.feet_of(h), self.feet_of(t)) <= HEAL_REACH * 1.5 {
                    self.heal(h, t);
                }
            }
            Effect::Throw { kind, target, at } => {
                let item = match kind {
                    Missile::Apple => ITEM_APPLE,
                    Missile::Stone => ITEM_CATAPULT,
                    Missile::Purse => ITEM_PURSE,
                    Missile::Net => ITEM_NET,
                    Missile::Nest => ITEM_WASPS,
                    Missile::Arrow | Missile::Coin => ITEM_BOW,
                };
                if self
                    .actions
                    .heroes
                    .get_mut(&h)
                    .is_some_and(|x| x.use_item(item))
                {
                    let to = if target == usize::MAX {
                        (at.0 as f32, at.1 as f32)
                    } else {
                        self.feet_of(target)
                    };
                    self.launch_missile(h, kind, target, to);
                    if kind == Missile::Purse {
                        // FUN_00450b60 [bin]
                        self.actions.purse -= PURSE_COST;
                        self.actions.stolen.push((usize::MAX, -PURSE_COST));
                    }
                }
            }
            Effect::SetAle => self.set_ale(h),
            Effect::Strangle(t) => self.strangle(h, t),
            Effect::GiveMoney(t) => self.beggar_paid(h, t),
            Effect::Eat => self.eat_meat(h),
            Effect::Whistle => {
                // 0x496510 FUN_0048cca0 [bin] [bin: no `+0xe0` call]
                let pos = self.feet_of(h);
                let z = self.ai.point3(self, h)[2];
                self.heard(pos, z, WHISTLE_RADIUS, h, HeardKind::Whistle, None);
                self.actions.push(ActionEvent::Whistled { tick: now, by: h });
            }
        }
    }

    fn heard(&mut self, pos: (f32, f32), z: f32, radius: f32, source: usize, kind: HeardKind, to: Option<usize>) {
        self.actions.stimuli.heard.push(Heard {
            pos,
            z,
            radius,
            source,
            kind,
            to,
        });
    }

    /// 0x496510 [bin]
    fn eat_meat(&mut self, h: usize) {
        let now = self.actions.now;
        let Some(x) = self.actions.heroes.get_mut(&h) else {
            return;
        };
        let Some((item, heal)) = x.food_item() else {
            return;
        };
        if !x.use_item(item) {
            return;
        }
        let before = x.health;
        x.health = (x.health + heal).min(HEAL_CAP);
        let amount = x.health - before;
        self.actions.push(ActionEvent::Healed {
            tick: now,
            target: h,
            by: h,
            amount,
        });
    }

    pub(crate) fn launch_missile(&mut self, h: usize, kind: Missile, target: usize, to: (f32, f32)) {
        let path = self.throw_path(h, kind, target, to);
        self.launch_flight(h, kind, target, path);
    }

    /// Start a missile of `shooter` along `path` = `(flight, from, end, ticks)`.
    fn launch_flight(
        &mut self,
        shooter: usize,
        kind: Missile,
        target: usize,
        (flight, from, to, ticks): (flight::Flight, (f32, f32, f32), (f32, f32, f32), u64),
    ) {
        let now = self.actions.now;
        let sprite = self.take_prop(items::missile_prop(kind));
        let p = Projectile {
            kind,
            sprite: sprite.unwrap_or(usize::MAX),
            shooter,
            target,
            from,
            to,
            start: now,
            ticks,
            peak: 0.0,
            flight: Some(flight),
            landed: None,
            beggar_ignored: false,
            origin: self.shot_origin(shooter),
        };
        self.actions.projectiles.push(p);
        self.place_missile(&p, now);
    }

    /// FUN_0048e870 0x48eae3..0x48eb6d [bin]
    pub(crate) fn launch_alms_coin(&mut self, giver: usize, from: (f32, f32, f32), to: (f32, f32)) {
        let now = self.actions.now;
        let peak = 1.0f32;
        let ticks = (items::solver_steps(peak, 0.1) + 1) * items::SEGMENT_TICKS;
        let sprite = self.take_prop(items::Prop::Coin);
        let p = Projectile {
            kind: Missile::Coin,
            sprite: sprite.unwrap_or(usize::MAX),
            shooter: giver,
            target: usize::MAX,
            from,
            to: (to.0, to.1, 0.0),
            start: now,
            ticks,
            peak,
            flight: None,
            landed: None,
            beggar_ignored: true,
            origin: self.shot_origin(giver),
        };
        self.actions.projectiles.push(p);
        self.place_missile(&p, now);
    }

    /// 0x496510 0x497e78..0x497f12 [bin] FUN_00484360 FUN_0049f520 FUN_0049d890
    fn heal(&mut self, h: usize, t: usize) {
        let now = self.actions.now;
        let Some(x) = self.actions.heroes.get_mut(&t) else {
            return;
        };
        if x.state == Some(NpcState::Dead) {
            return;
        }
        let before = x.health;
        x.health = (x.health + HEAL_AMOUNT).min(HEAL_CAP);
        let amount = x.health - before;
        if matches!(x.state, Some(NpcState::KnockedOut { .. })) {
            self.wake_character(t, h);
        } else {
            let x = self.actions.heroes.get_mut(&t).unwrap();
            x.ko_meter = 0;
            x.ko_countdown = 0;
        }
        if let Some(hero) = self.actions.heroes.get_mut(&h)
            && let Some(slot) = hero
                .stats
                .as_ref()
                .and_then(|s| s.slots.iter().position(|&x| x == ITEM_HEAL))
        {
            hero.ammo[slot] = hero.ammo[slot].saturating_sub(1);
        }
        self.actions.push(ActionEvent::Healed {
            tick: now,
            target: t,
            by: h,
            amount,
        });
    }

    /// FUN_00475bd0 0x4779d2
    fn wake_character(&mut self, target: usize, by: usize) -> bool {
        let now = self.actions.now;
        let woke = if let Some(x) = self.actions.heroes.get_mut(&target) {
            if let Some(NpcState::KnockedOut { .. }) = x.state {
                x.ko_meter = 0;
                x.ko_countdown = 0;
                x.state = Some(NpcState::KnockedOut { until: now });
                true
            } else {
                false
            }
        } else if let Some(n) = self.actions.npcs.get_mut(&target)
            && let NpcState::KnockedOut { .. } = n.state
            && n.carried_by.is_none()
        {
            // The carrier pointer `+0x254` still holds the meter at 30 in `FUN_00471c00`.
            n.tied = false;
            n.ko_meter = 0;
            n.ko_countdown = 0;
            n.state = NpcState::KnockedOut { until: now };
            true
        } else {
            false
        };
        if woke {
            self.actions.push(ActionEvent::Awakened {
                tick: now,
                target,
                by,
            });
        }
        woke
    }

    /// 0x48c281..0x48c349 [bin] [eng]
    fn tie_reach(&self, h: usize) -> f32 {
        let s = &self.sprites[h];
        let obj = s.object();
        let a = obj.anchor;
        obj.group_for(ids::TIE_UP, sprite_dir(s) as usize)
            .map(|g| ground_dist((g.point.0 as f32, g.point.1 as f32), (a.0 as f32, a.1 as f32)))
            .filter(|r| (1.0..=BODY_REACH).contains(r))
            .unwrap_or(BODY_REACH)
    }

    /// 0x495304..0x49536e 0x4783b5 0x478390 [bin]
    pub(crate) fn start_pick_up(&mut self, h: usize, bonus: usize) -> bool {
        if !self.can_collect_bonus(h, bonus) {
            return false;
        }
        let sprite = self.world.bonuses.bonuses[bonus].sprite;
        let is_net = sprite.is_some_and(|s| self.actions.items.nets.iter().any(|n| n.sprite == s));
        let t = AnimTable::new(self.sprites[h].object());
        let crouched = self.crouched(h);
        let anim = match (is_net, crouched) {
            (true, _) if t.has(ids::TAKE_NET) => ids::TAKE_NET,
            (false, true) => ids::PICK_UP_CROUCHED,
            _ => ids::PICK_UP,
        };
        if !t.has(anim) {
            return self.pick_up_bonus(h, bonus);
        }
        let mut steps = VecDeque::new();
        Self::stand_up(&mut steps, crouched && is_net);
        steps.push_back(Step::Play { anim, face: sprite, effect: Effect::PickUp(bonus) });
        self.start_steps(h, steps);
        true
    }

    /// A miss ends the order in FUN_0047ac90. Auto-continue retries immediately [eng].
    fn retry_attack(&mut self, h: usize, target: usize, reach: f32, anim: u16, effect: Effect) {
        let Some(hero) = self.actions.heroes.get_mut(&h) else {
            return;
        };
        hero.running = None;
        hero.approaching = None;
        hero.steps.push_front(Step::Play {
            anim,
            face: Some(target),
            effect,
        });
        hero.steps.push_front(Step::Approach { target, reach });
        self.approach_in_stride(h);
        self.hero_idle(h);
    }

    fn follow_carrier(&mut self, t: usize, h: usize) {
        let Some(hs) = self.sprites.get(h) else {
            return;
        };
        let p = hs.pos;
        let hm = hs.motion.as_deref().map(|m| (m.pos, m.area, m.layer));
        let Some(s) = self.sprites.get_mut(t) else {
            return;
        };
        if let (Some(m), Some((pos, area, layer))) = (s.motion.as_deref_mut(), hm) {
            (m.pos, m.area, m.layer) = (pos, area, layer);
        }
        let a = s.object().anchor;
        s.pos = p;
        s.origin = (p.0 - a.0 as i32, p.1 - a.1 as i32);
        s.sort_y = p.1 + 1;
    }

    fn drop_carried_body(&mut self, h: usize) -> Option<usize> {
        let t = self.actions.heroes.get_mut(&h)?.carrying.take()?;
        if let Some(n) = self.actions.npcs.get_mut(&t) {
            n.carried_by = None;
        }
        let (_, _, drop, dir) = self.carried_body(h, sprite_dir(&self.sprites[h]));
        self.follow_carrier(t, h);
        self.play(t, drop, dir, true);
        let p = self.feet_of(t);
        let z = self.ai.point3(self, t)[2];
        self.actions.noise(p, z, NoiseKind::BodyDrop, h);
        self.actions.push(ActionEvent::Dropped {
            tick: self.actions.now,
            target: t,
            by: h,
        });
        Some(t)
    }

    fn shoot(&mut self, h: usize, t: usize) {
        let Some(hero) = self.actions.heroes.get_mut(&h) else {
            return;
        };
        let Some(slot) = hero
            .stats
            .as_ref()
            .and_then(|s| s.slots.iter().position(|&x| x == ITEM_BOW))
        else {
            return;
        };
        if hero.ammo[slot] == 0 {
            return;
        }
        hero.ammo[slot] -= 1;
        self.launch_arrow(h, t);
    }

    /// 0x47be4e..0x47bf48 [bin] FUN_004500c0 0x5df4f0
    fn arrow_scatter(&mut self, h: usize, dist: f32) -> (f32, f32, f32) {
        let Some(chance) = self.ranged_profile_of(h).map(|r| r.hit_chance(self.ranged_skill(h), dist.max(0.0) as u32)) else {
            return (0.0, 0.0, 0.0);
        };
        let roll = u32::from(self.actions.rand_mod(100)) + 1;
        if roll <= chance {
            return (0.0, 0.0, 0.0);
        }
        let mut jitter = [0f32; 3];
        for j in &mut jitter {
            *j = f32::from(self.actions.rand_mod(5)) - 2.0;
        }
        let [dz, dy, dx] = jitter;
        let k = stats::miss_scatter_scale(self.actions.experience.get(&h).map_or(0, |e| e.level[1]));
        (dx * k, dy * k, dz * k)
    }

    fn launch_arrow(&mut self, h: usize, t: usize) {
        let now = self.actions.now;
        let (f, from, to, ticks) = self.arrow_path(h, t);
        let sprite = match self
            .actions
            .arrow_sprites
            .iter()
            .copied()
            .find(|&i| self.sprites.get(i).is_some_and(|s| s.hidden))
        {
            Some(i) => Some(i),
            None => {
                // Reuse the oldest arrow (never evict or steal non-arrow item missiles).
                let old = self
                    .actions
                    .projectiles
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        p.kind == Missile::Arrow && self.actions.arrow_sprites.contains(&p.sprite)
                    })
                    .min_by_key(|(_, p)| p.start)
                    .map(|(k, p)| (k, p.sprite));
                old.map(|(k, i)| {
                    self.actions.projectiles.remove(k);
                    i
                })
            }
        };
        // [bin] [eng]
        self.actions.push(ActionEvent::ArrowShot {
            tick: now,
            by: h,
            target: t,
        });
        let p = Projectile {
            kind: Missile::Arrow,
            sprite: sprite.unwrap_or(usize::MAX),
            shooter: h,
            target: t,
            from,
            to,
            start: now,
            ticks,
            peak: 0.0,
            flight: Some(f),
            landed: None,
            beggar_ignored: false,
            origin: self.shot_origin(h),
        };
        self.actions.projectiles.push(p);
        self.place_arrow(&p, now);
    }

    fn shot_origin(&self, shooter: usize) -> ((f32, f32), u16) {
        (self.feet_of(shooter), self.sprites[shooter].motion.as_deref().map_or(0, |m| m.layer))
    }

    fn arrow_at(p: &Projectile, now: u64) -> (f32, f32, f32) {
        if let Some(f) = p.flight {
            if p.landed.is_some() {
                return p.to;
            }
            return f.at(p.from, p.to, p.ticks, now.saturating_sub(p.start));
        }
        let f = (now.saturating_sub(p.start) as f32 / p.ticks as f32).min(1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * f;
        (
            lerp(p.from.0, p.to.0),
            lerp(p.from.1, p.to.1),
            lerp(p.from.2, p.to.2) + 4.0 * p.peak * f * (1.0 - f),
        )
    }

    fn place_arrow(&mut self, p: &Projectile, now: u64) {
        let Some(s) = self.sprites.get_mut(p.sprite) else {
            return;
        };
        let (x, y, z) = match p.landed {
            Some(_) => p.to,
            None => Self::arrow_at(p, now),
        };
        let tumble = flight::tumble(p, now);
        let (dir, pitch) = tumble.map_or_else(|| flight::arrow_pose(p, now), |t| (t.1, t.2));
        let (x, y, z) = tumble.map_or((x, y, z), |t| t.0);
        let obj = &s.rhs.objects[s.object];
        let t = AnimTable::new(obj);
        let Some(g) = t.group(obj, ids::ARROW, dir) else {
            return;
        };
        let grp = &obj.groups[g];
        let k = pitch.min(grp.frames.len().saturating_sub(1));
        let offset: u64 = grp.frames[..k].iter().map(anim::frame_ticks).sum();
        let a = obj.anchor;
        let pos = (x.round() as i32, (y - z).round() as i32);
        s.group = g;
        s.pos = pos;
        s.origin = (pos.0 - a.0 as i32, pos.1 - a.1 as i32);
        s.sort_y = y.round() as i32 + 1;
        s.anim_start = now.saturating_sub(offset);
        s.anim_hold = false;
        s.hidden = false;
    }

    fn missile_hits(&mut self, p: &Projectile, t: usize) {
        let tick = self.actions.now;
        self.actions.push(ActionEvent::MissileLanded { tick, kind: p.kind, pos: self.feet_of(t), hit: Some(t) });
        let thrower = self.feet_of(p.shooter);
        let thrower_z = self.ai.point3(self, p.shooter)[2];
        let n = self.actions.npcs.get_mut(&t);
        let soldier = n.as_ref().is_some_and(|n| !n.is_civilian);
        // 0x4a6450 FUN_004a5810 FUN_004a64a0 [bin]
        if p.kind == Missile::Apple {
            if let Some(n) = n.filter(|_| soldier) {
                n.apple_until = tick + items::APPLE_MARK_TICKS;
                self.heard(thrower, thrower_z, 0.0, p.shooter, HeardKind::Apple, Some(t));
            }
            return;
        }
        // 0x4baa30 0x4a5690 0x4baa86 0x4baaf4 [bin]
        let armoured = n.is_some_and(|n| n.armoured);
        let dodge = if soldier && !armoured { self.sword_of(t).map_or(0, |sp| sp.stone_dodge()) } else { 0 };
        if !armoured && (dodge == 0 || self.actions.roll100() >= dodge) {
            self.on_hit(t, Some(p.shooter), STONE_HIT);
        } else if soldier {
            self.heard(thrower, thrower_z, 0.0, p.shooter, HeardKind::Apple, Some(t));
        }
    }

    /// [bin]
    fn missile_hits_target(&mut self, p: &Projectile, t: usize) {
        let tick = self.actions.now;
        self.actions.push(ActionEvent::MissileLanded { tick, kind: p.kind, pos: self.feet_of(t), hit: Some(t) });
        if p.kind == Missile::Apple {
            self.world.targets.on_apple_hit_sprite(t, p.shooter);
        } else {
            self.world.targets.on_stone_hit_sprite(t, p.shooter);
        }
    }

    /// FUN_004a6510 [bin]
    fn break_missile(&mut self, p: &Projectile, at: (f32, f32, f32)) {
        let lying = self.sprites.get(p.sprite).is_some_and(|s| AnimTable::new(s.object()).has(items::PROP_LYING));
        if p.kind != Missile::Apple || !lying {
            self.release_prop(p.sprite);
            return;
        }
        let now = self.actions.now;
        let ticks = self.show_prop(p.sprite, items::PROP_LYING, 0, (at.0, at.1), at.2, true);
        self.actions.projectiles.push(Projectile { to: at, start: now, ticks, landed: Some(now), ..*p });
    }

    fn missile_landed(&mut self, p: &Projectile, at: (f32, f32, f32)) {
        let tick = self.actions.now;
        let pos = (at.0, at.1 - at.2);
        if p.kind == Missile::Net {
            self.net_landed(p, at);
            return;
        }
        self.actions.push(ActionEvent::MissileLanded { tick, kind: p.kind, pos, hit: None });
        match p.kind {
            // FUN_004b9220 FUN_004a7e90 [bin]
            Missile::Purse => {
                self.heard(pos, at.2, PURSE_RADIUS, p.shooter, HeardKind::Purse, None);
                self.purse_landed(p, at);
            }
            Missile::Nest => self.nest_landed(p, at),
            Missile::Coin => self.coin_landed(p, pos),
            _ => self.break_missile(p, at),
        }
    }

    fn hero_timers(&mut self, h: usize, tick: u64) {
        // Order 301 (`0x498faa`): a rider knocked off Little John's hands drops 40 px at 10 px/tick [bin].
        if let Some(m) = self.sprites[h].motion.as_deref_mut()
            && m.climb.transit.is_none()
            && m.climb.lift > 0.0
        {
            m.climb.lift = (m.climb.lift - legup::FALL_OFF_SPEED).max(0.0);
            let lift = m.climb.lift.round() as i32;
            let s = &mut self.sprites[h];
            let a = s.rhs.objects[s.object].anchor;
            s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32 - lift);
        }
        let woke = {
            let Some(hero) = self.actions.heroes.get_mut(&h) else {
                return;
            };
            if hero.state != Some(NpcState::Dead) {
                tick_ko_meter(
                    &mut hero.ko_meter,
                    &mut hero.ko_countdown,
                    hero.ko_period,
                    false,
                );
            }
            if matches!(hero.state, Some(NpcState::KnockedOut { .. }))
                && hero.ko_meter < KO_UP_THRESHOLD
            {
                hero.state = Some(NpcState::Active);
                true
            } else {
                false
            }
        };
        if woke {
            let dir = sprite_dir(&self.sprites[h]);
            let up = self
                .get_up_anim(h, self.sprites[h].anim)
                .unwrap_or(ids::GET_UP);
            let len = self.play(h, up, dir, true);
            let x = self.actions.heroes.get_mut(&h).unwrap();
            x.recover_at = Some(tick + len.max(1));
            x.flat = None;
            x.get_up = false;
            x.rising = Some(up);
            x.auto_counter = None;
            self.actions.push(ActionEvent::WokeUp { tick, target: h });
            return;
        }
        if self.hero_down(h) {
            self.restore_down_pose(h);
            return;
        }
        if self.hero_netted(h) {
            let recover_at = self.actions.heroes.get(&h).and_then(|x| x.recover_at);
            if let Some(at) = recover_at
                && tick >= at
            {
                if let Some(x) = self.actions.heroes.get_mut(&h) {
                    x.recover_at = None;
                }
                let dir = sprite_dir(&self.sprites[h]);
                self.play(h, ids::NETTED, dir, false);
            } else if recover_at.is_none() && self.sprites[h].anim != ids::NETTED {
                let dir = sprite_dir(&self.sprites[h]);
                self.play(h, ids::NETTED, dir, false);
            }
            return;
        }
        // [inf]
        if self.hero_floored(h) && self.hero_moving(h) {
            self.intercept_floored_move(h);
        }
        let Some(hero) = self.actions.heroes.get(&h) else {
            return;
        };
        if let Some(at) = hero.recover_at
            && tick >= at
        {
            let (active, rising, ko) = (hero.state == Some(NpcState::Active), hero.rising, hero.ko_meter);
            if active
                && rising == Some(ids::GET_UP_SWORD)
                && let Some(end) = self.dazed_after_get_up(h, ids::GET_UP_SWORD, ko, sprite_dir(&self.sprites[h]), tick)
            {
                let x = self.actions.heroes.get_mut(&h).unwrap();
                x.rising = Some(ids::SWORD_DAZED);
                x.recover_at = Some(end);
                return;
            }
            let hero = &self.actions.heroes[&h];
            let active = hero.state == Some(NpcState::Active);
            let was_rising = hero.rising.is_some();
            let hero = self.actions.heroes.get_mut(&h).unwrap();
            hero.recover_at = None;
            hero.rising = None;
            if was_rising && active {
                hero.knock_grace_until = tick + KNOCK_GRACE_TICKS;
            }
            // End of a knock-down fall (`knock_flat`): the queued get-up, else lie until an order.
            if active && let Some(fall) = hero.flat {
                if hero.get_up || hero.resume.is_some() {
                    self.rise(h, fall);
                }
                return;
            }
            if let Some((path, running)) = self.actions.heroes.get_mut(&h).unwrap().resume.take()
                && self.resume_walk(h, path, running)
            {
                return;
            }
            if let Some(attacker) = self.actions.heroes.get_mut(&h).unwrap().auto_counter.take() {
                self.queue_auto_counter(h, attacker);
                if self.actions.heroes[&h].busy() {
                    return;
                }
            }
            if !self.hero_moving(h) && !self.actions.heroes[&h].busy() {
                self.hero_idle(h);
            }
            return;
        }
    }

    fn step_melee_lock(&mut self, h: usize, tick: u64) {
        let Some((target, order, ready_at)) = self.actions.heroes.get(&h).and_then(|x| x.melee_lock)
        else {
            return;
        };
        if !self.actions.auto_continue_melee {
            if let Some(hero) = self.actions.heroes.get_mut(&h) {
                hero.melee_lock = None;
            }
            return;
        }
        if ready_at == 0 {
            return;
        }
        let hero_ready = self.actions.heroes.get(&h).is_some_and(|x| {
            x.state == Some(NpcState::Active)
                && !x.busy()
                && x.carrying.is_none()
                && x.flat.is_none()
                && x.rising.is_none()
                && x.resume.is_none()
        });
        if !hero_ready || self.crouched(h) || self.hero_moving(h) {
            if let Some(hero) = self.actions.heroes.get_mut(&h) {
                hero.melee_lock = None;
            }
            return;
        }
        let target_valid = self.is_hostile_npc(target)
            && !self.is_down(target)
            && self.sprites.get(target).is_some_and(|s| !s.hidden)
            && ground_dist(self.feet_of(h), self.feet_of(target)) <= AUTO_MELEE_MAX_RANGE;
        if !target_valid {
            if let Some(hero) = self.actions.heroes.get_mut(&h) {
                hero.melee_lock = None;
            }
            return;
        }
        if tick < ready_at || self.actions.heroes[&h].recover_at.is_some() || self.is_exhausted(h) {
            return;
        }
        if self.can_order(h, order, target).is_err() || self.order_action(h, order, target).is_err() {
            if let Some(hero) = self.actions.heroes.get_mut(&h) {
                hero.melee_lock = None;
            }
        }
    }

    fn npc_ko_timer(&mut self, i: usize, tick: u64) {
        // [eng]
        if self.timeless {
            return;
        }
        let woke = {
            let Some(n) = self.actions.npcs.get_mut(&i) else {
                return;
            };
            if n.state == NpcState::Dead {
                return;
            }
            tick_ko_meter(
                &mut n.ko_meter,
                &mut n.ko_countdown,
                n.ko_period,
                n.tied || n.carried_by.is_some(),
            );
            if matches!(n.state, NpcState::KnockedOut { .. }) && n.ko_meter < KO_UP_THRESHOLD {
                n.state = NpcState::Active;
                true
            } else {
                false
            }
        };
        if woke {
            let dir = self.actions.npcs[&i].dir;
            let up = self
                .get_up_anim(i, self.sprites[i].anim)
                .unwrap_or(ids::GET_UP);
            let len = self.play(i, up, dir, true);
            self.actions.npcs.get_mut(&i).unwrap().recover_at = Some(tick + len.max(1));
            self.ai.forget_known(i);
            self.actions.push(ActionEvent::WokeUp { tick, target: i });
        }
    }

    pub fn step_actions(&mut self, tick: u64) {
        self.actions.now = tick;
        let exhausted = std::mem::take(&mut self.actions.stimuli.exhausted);
        self.actions.stimuli = Stimuli { exhausted, ..Stimuli::default() };
        let mut npcs: Vec<usize> = self.actions.npcs.keys().copied().collect();
        npcs.sort_unstable();
        for &i in &npcs {
            let p = self.feet_of(i);
            let n = self.actions.npcs.get_mut(&i).unwrap();
            n.vel = n.last.map_or((0.0, 0.0), |l| (p.0 - l.0, p.1 - l.1));
            n.last = Some(p);
        }
        for &i in &npcs {
            self.npc_ko_timer(i, tick);
        }
        let mut heroes: Vec<usize> = self.actions.heroes.keys().copied().collect();
        heroes.sort_unstable();
        self.track_heroes(&heroes);
        for &h in &heroes {
            self.hero_timers(h, tick);
            if !self.hero_down(h) && !self.hero_netted(h) {
                self.advance_hero(h);
                self.step_melee_lock(h, tick);
            }
        }
        for &i in &npcs {
            if self.actions.npcs[&i].running.is_some() || !self.actions.npcs[&i].acts.is_empty() {
                self.advance_npc(i);
            }
        }
        self.step_fatigue(tick);
        for &h in &heroes {
            let Some(t) = self.actions.heroes[&h].carrying else {
                continue;
            };
            // A script may remove a body even after the lift has fired. Release
            // both ends without playing a drop or making noise for an absent NPC.
            if self.sprites.get(t).is_some_and(|s| s.hidden) && self.script_absent.contains(&t) {
                self.actions.heroes.get_mut(&h).unwrap().carrying = None;
                if let Some(n) = self.actions.npcs.get_mut(&t) {
                    n.carried_by = None;
                }
                if !self.actions.heroes[&h].busy() && !self.hero_moving(h) {
                    self.hero_idle(h);
                }
                continue;
            }
            self.follow_carrier(t, h);
            let Some(s) = self.sprites.get(t) else {
                continue;
            };
            let Some(hs) = self.sprites.get(h) else {
                continue;
            };
            let (lift, hold, _, dir) = self.carried_body(h, sprite_dir(hs));
            if s.anim == lift
                && tick.saturating_sub(s.anim_start) >= anim::group_ticks(s.group())
            {
                self.play(t, hold, dir, true);
            } else if s.anim == hold && sprite_dir(s) != dir {
                let start = s.anim_start;
                self.play(t, hold, dir, true);
                self.sprites[t].anim_start = start;
            }
        }
        let mut i = 0;
        while i < self.actions.projectiles.len() {
            let p = self.actions.projectiles[i];
            if let Some(at) = p.landed {
                let stays = if p.kind == Missile::Arrow { ARROW_STUCK_TICKS } else { p.ticks };
                if tick >= at + stays {
                    if let Some(s) = self.sprites.get_mut(p.sprite) {
                        s.hidden = true;
                    }
                    self.actions.projectiles.remove(i);
                    continue;
                }
                if p.kind == Missile::Arrow {
                    // Hold the impact pitch frame while stuck (`FUN_004a66f0` returns cached
                    // `[+0x163, +0x164]`): otherwise `anim_start` advances through all 9 pitch frames.
                    self.place_arrow(&p, tick);
                }
                i += 1;
                continue;
            }
            // FUN_004b82e0 FUN_004b8890 [bin]
            let blocked = match self.shield_flight_step(i, tick) {
                shield::FlightBlock::Stuck => {
                    i += 1;
                    continue;
                }
                shield::FlightBlock::Deflected => true,
                shield::FlightBlock::None => false,
            };
            if p.flight.is_some() {
                if !self.step_flight(i, tick, blocked) {
                    i += 1;
                }
                continue;
            }
            if tick < p.start + p.ticks {
                self.place_missile(&p, tick);
                i += 1;
                continue;
            }
            // An alms coin, the only missile without a trajectory.
            self.actions.projectiles.remove(i);
            self.missile_landed(&p, (p.to.0, p.to.1, 0.0));
        }
        self.step_items(tick);
        self.step_shields(tick);
        for &i in &npcs {
            let n = &self.actions.npcs[&i];
            if let Some(at) = n.recover_at
                && tick >= at
            {
                let dir = n.dir;
                self.actions.npcs.get_mut(&i).unwrap().recover_at = None;
                let cur_anim = self.sprites.get(i).map_or(0, |s| s.anim);
                if !self.actions.npcs[&i].down()
                    && sword::is_fall_ko_anim(cur_anim)
                    && let Some(up) = self.get_up_anim(i, cur_anim)
                {
                    let len = self.play(i, up, dir, true);
                    self.actions.npcs.get_mut(&i).unwrap().recover_at = Some(tick + len.max(1));
                    continue;
                }
                if !self.actions.npcs[&i].down()
                    && let Some(end) = self.dazed_after_get_up(i, cur_anim, self.actions.npcs[&i].ko_meter, dir, tick)
                {
                    self.actions.npcs.get_mut(&i).unwrap().recover_at = Some(end);
                    continue;
                }
                if self.actions.npcs[&i].netted.is_some() {
                    self.play(i, ids::NETTED, dir, false);
                    continue;
                }
                let was_stung = self.sprites.get(i).is_some_and(|s| s.anim == ids::STUNG);
                if sword::is_get_up_anim(cur_anim) || cur_anim == ids::SWORD_DAZED {
                    // Up again after a fall: a knock-down strike cannot floor him straight back
                    // (the "falling loop" under auto-continue melee) **[inf]**.
                    self.actions.npc_knock_grace.insert(i, tick + KNOCK_GRACE_TICKS);
                }
                self.play(i, anim::ids::STAND, dir, false);
                if !self.actions.npcs[&i].down() {
                    self.ai.set_lock(i, crate::ai::LockOwner::Combat, false);
                    if was_stung
                        || self
                            .ai
                            .npc_of(i)
                            .is_some_and(|k| self.ai.npcs[k].sub == crate::ai::sub::WASP_IN_ARMOUR)
                    {
                        // FUN_0048d790 0x48d8bd FUN_0042c9c0 0x42d8cd [bin]
                        self.ai.on_wasp_away(i, tick);
                    }
                }
                continue;
            }
        }
        // 0x4a34de 0x4a3565
        for i in npcs {
            let n = &self.actions.npcs[&i];
            if n.drunk == 0 || n.down() || self.npc_busy(i) {
                continue;
            }
            let Some(s) = self.sprites.get_mut(i) else {
                continue;
            };
            let Some(m) = s.motion.as_deref_mut() else {
                continue;
            };
            if !m.is_moving()
                || m.running
                || m.climb.transit.is_some()
                || m.climb.shaft.is_some()
                || m.anim != anim::ids::WALK
            {
                continue;
            }
            let obj = &s.rhs.objects[s.object];
            if let Some(g) = AnimTable::new(obj).group(obj, ids::DRUNK_WALK, m.dir) {
                let nf = obj.groups[g].frames.len();
                if nf > 0 {
                    m.frame %= nf;
                }
                m.anim = ids::DRUNK_WALK;
                m.group = g;
                s.anim = ids::DRUNK_WALK;
                s.group = g;
            }
        }
    }
}

impl Actions {
    pub fn serialize_state(&self, w: &mut BinWriter) {
        w.u64(self.now);
        w.u32(self.rng);
        w.vec(&self.arrow_sprites, |w, &s| w.usize(s));
        w.hash_map_sorted(
            &self.heroes,
            |w, &k| w.usize(k),
            |w, h| {
                for a in h.ammo {
                    w.u16(a);
                }
                w.optional_index(h.carrying);
                w.i32(h.health);
                w.u16(h.max_health);
                w.u16(h.ko_meter);
                w.u16(h.ko_countdown);
                w.u16(h.ko_period);
                w.opt(h.state.as_ref(), write_npc_state);
                w.optional_index(h.sword);
                w.opt(h.recover_at.as_ref(), |w, &t| w.u64(t));
                w.usize(h.next_strike);
                w.deque(&h.steps, |w, st| match *st {
                    Step::Approach { target, reach } => {
                        w.u8(0);
                        w.usize(target);
                        w.f32(reach);
                    }
                    Step::Play { anim, face, effect } => {
                        w.u8(1);
                        w.u16(anim);
                        w.optional_index(face);
                        write_effect(w, effect);
                    }
                    Step::SetCrouched(c) => {
                        w.u8(2);
                        w.bool(c);
                    }
                    Step::ApproachPoint { at, reach } => {
                        w.u8(3);
                        w.i32(at.0);
                        w.i32(at.1);
                        w.f32(reach);
                    }
                });
                w.opt(h.running.as_ref(), |w, rn| {
                    w.u16(rn.anim);
                    w.u64(rn.start);
                    w.opt(rn.key.as_ref(), |w, &k| w.u64(k));
                    w.u64(rn.len);
                    write_effect(w, rn.effect);
                    w.bool(rn.fired);
                });
                w.opt(h.approaching.as_ref(), |w, ap| {
                    w.f32_pair(ap.goal);
                    w.i32(ap.aimed_at.0);
                    w.i32(ap.aimed_at.1);
                    w.u8(ap.tries);
                    w.since(36, |w| w.u64(ap.aimed_tick));
                });
                // Knock-down / hit-reaction state (save version 4).
                w.opt(h.flat.as_ref(), |w, &a| w.u16(a));
                w.bool(h.get_up);
                w.opt(h.rising.as_ref(), |w, &a| w.u16(a));
                w.opt(h.resume.as_ref(), |w, (path, running)| {
                    w.vec(path, |w, pt| {
                        w.f32_pair(pt.pos);
                        w.usize(pt.area);
                        w.u16(pt.layer);
                        w.optional_index(pt.link);
                    });
                    w.bool(*running);
                });
                w.u64(h.knock_grace_until);
                w.optional_index(h.auto_counter);
                w.opt(h.melee_lock.as_ref(), |w, &(t, o, r)| {
                    w.usize(t);
                    w.u8(o.tag());
                    w.u64(r);
                });
                w.optional_index(h.netted);
            },
        );
        w.hash_map_sorted(
            &self.npcs,
            |w, &k| w.usize(k),
            |w, n| {
                w.i32(n.health);
                w.u16(n.max_health);
                w.u16(n.ko_meter);
                w.u16(n.ko_countdown);
                w.u16(n.ko_period);
                w.u16(n.ko_scale);
                write_npc_state(w, &n.state);
                w.bool(n.tied);
                w.optional_index(n.carried_by);
                w.u8(n.dir);
                w.i32(n.money);
                w.bool(n.is_civilian);
                // Save version 6: net, apple mark, drunkenness.
                w.optional_index(n.netted);
                w.u64(n.apple_until);
                w.u8(n.drunk);
                w.opt(n.last.as_ref(), |w, &p| w.f32_pair(p));
                w.f32_pair(n.vel);
                w.opt(n.recover_at.as_ref(), |w, &t| w.u64(t));
                w.optional_index(n.sword);
                w.since(36, |w| w.bool(n.bent));
                w.deque(&n.acts, |w, act| {
                    w.u16(act.anim);
                    w.optional_index(act.face);
                    write_npc_effect(w, act.effect);
                });
                w.opt(n.running.as_ref(), |w, rn| {
                    w.u16(rn.anim);
                    w.u64(rn.start);
                    w.opt(rn.key.as_ref(), |w, &k| w.u64(k));
                    w.u64(rn.len);
                    write_npc_effect(w, rn.effect);
                    w.bool(rn.fired);
                });
            },
        );
        w.vec(&self.projectiles, |w, p| {
            w.missile(p.kind);
            w.usize(p.sprite);
            w.usize(p.shooter);
            w.usize(p.target);
            w.f32(p.from.0);
            w.f32(p.from.1);
            w.f32(p.from.2);
            w.f32(p.to.0);
            w.f32(p.to.1);
            w.f32(p.to.2);
            w.u64(p.start);
            w.u64(p.ticks);
            w.f32(p.peak);
            w.opt(p.landed.as_ref(), |w, &t| w.u64(t));
            w.bool(p.beggar_ignored);
            w.f32_pair(p.origin.0);
            w.u16(p.origin.1);
            w.opt(p.flight.as_ref(), |w, f| {
                w.f32(f.vel.0);
                w.f32(f.vel.1);
                w.f32(f.vel.2);
                w.f32(f.g);
                w.bool(f.arc);
                w.bool(f.free);
                w.u64(f.steps);
            });
        });
        w.vec(&self.stimuli.noises, |w, n| {
            w.f32_pair(n.pos);
            w.f32(n.z);
            w.f32(n.radius);
            w.usize(n.source);
            w.u8(n.game_type);
        });
        w.vec(&self.stimuli.hits, |w, &(v, s)| {
            w.usize(v);
            w.optional_index(s);
        });
        // Item stimuli (save version 5; height z added in v30).
        w.vec(&self.stimuli.heard, |w, h| {
            w.f32_pair(h.pos);
            w.f32(h.z);
            w.f32(h.radius);
            w.usize(h.source);
            w.u8(match h.kind {
                HeardKind::Whistle => 0,
                HeardKind::Purse => 1,
                HeardKind::Apple => 2,
            });
            w.optional_index(h.to);
        });
        w.vec(&self.stimuli.exhausted, |w, &s| w.usize(s));
        w.vec(&self.stimuli.arrow_hits, |w, a| {
            w.usize(a.victim);
            w.usize(a.shooter);
            w.f32_pair(a.from);
            w.u16(a.layer);
        });
        w.vec(&self.events, write_action_event);
        w.i32(self.purse);
        w.vec(&self.stolen, |w, &(t, a)| {
            w.usize(t);
            w.i32(a);
        });
        w.vec(&self.npc_money_deltas, |w, &(t, d)| {
            w.usize(t);
            w.i32(d);
        });
        self.items.serialize(w);
        self.shields.serialize(w);
        w.bool(self.auto_continue_melee);
        w.vec(&self.target_arrow_hits, |w, &(t, s)| {
            w.usize(t);
            w.usize(s);
        });
        w.u8(self.difficulty);
        let mut fatigue: Vec<_> = self.melee_fatigue.iter().map(|(&k, &v)| (k, v)).collect();
        fatigue.sort_unstable();
        w.vec(&fatigue, |w, &(k, v)| {
            w.usize(k);
            w.u16(v);
        });
        let mut exh: Vec<_> = self.exhausted.iter().map(|(&k, &v)| (k, v)).collect();
        exh.sort_unstable();
        w.vec(&exh, |w, &(k, v)| {
            w.usize(k);
            w.u64(v);
        });
        let mut grace: Vec<_> = self.npc_knock_grace.iter().map(|(&k, &v)| (k, v)).collect();
        grace.sort_unstable();
        w.vec(&grace, |w, &(k, v)| {
            w.usize(k);
            w.u64(v);
        });
        self.disguise.serialize(w);
        // Invulnerable characters (`+0x496`, cheat IMMUNITY).
        w.vec(&self.invulnerable.iter().copied().collect::<Vec<_>>(), |w, &k| w.usize(k));
        // v16: experience objects (`+0x1c4`) and hero level-ups.
        let mut exp: Vec<_> = self.experience.iter().map(|(&k, &v)| (k, v)).collect();
        exp.sort_unstable_by_key(|&(k, _)| k);
        w.vec(&exp, |w, &(k, e)| {
            w.usize(k);
            for s in 0..2 {
                w.i32(e.level[s]);
                w.u32(e.progress[s]);
            }
        });
        w.u32(self.level_ups);
    }

    pub fn restore_state(
        &mut self,
        r: &mut BinReader<'_>,
    ) -> anyhow::Result<()> {
        self.now = r.u64()?;
        self.rng = r.u32()?;
        self.arrow_sprites = r.vec(|r| r.usize())?;
        let hero_entries = r.vec(|r| {
            let k = r.usize()?;
            let ammo = [r.u16()?, r.u16()?, r.u16()?];
            let carrying = r.optional_index()?;
            let health = r.i32()?;
            let max_health = r.u16()?;
            let ko_meter = r.u16()?;
            let ko_countdown = r.u16()?;
            let ko_period = r.u16()?;
            let state = r.opt(read_npc_state)?;
            let sword = r.optional_index()?;
            let recover_at = r.opt(|r| r.u64())?;
            let next_strike = r.usize()?;
            let steps = r.deque(|r| {
                Ok(match r.u8()? {
                    0 => Step::Approach {
                        target: r.usize()?,
                        reach: r.f32()?,
                    },
                    1 => Step::Play {
                        anim: r.u16()?,
                        face: r.optional_index()?,
                        effect: read_effect(r)?,
                    },
                    2 => Step::SetCrouched(r.bool()?),
                    3 => Step::ApproachPoint {
                        at: (r.i32()?, r.i32()?),
                        reach: r.f32()?,
                    },
                    t => anyhow::bail!("unknown Step tag {t}"),
                })
            })?;
            let running = r.opt(|r| {
                Ok(Running {
                    anim: r.u16()?,
                    start: r.u64()?,
                    key: r.opt(|r| r.u64())?,
                    len: r.u64()?,
                    effect: read_effect(r)?,
                    fired: r.bool()?,
                })
            })?;
            let approaching = r.opt(|r| {
                Ok(Approaching {
                    goal: r.f32_pair()?,
                    aimed_at: (r.i32()?, r.i32()?),
                    tries: r.u8()?,
                    aimed_tick: r.since(36, |r| r.u64())?.unwrap_or(0),
                })
            })?;
            let flat = r.opt(|r| r.u16())?;
            let get_up = r.bool()?;
            let rising = r.opt(|r| r.u16())?;
            let resume = r.opt(|r| {
                let path = r.vec(|r| {
                    Ok(crate::nav::PathPoint {
                        pos: r.f32_pair()?,
                        area: r.usize()?,
                        layer: r.u16()?,
                        link: r.optional_index()?,
                    })
                })?;
                Ok((path, r.bool()?))
            })?;
            let knock_grace_until = r.u64()?;
            let auto_counter = r.optional_index()?;
            let melee_lock = r.opt(|r| Ok((r.usize()?, Order::from_tag(r.u8()?)?, r.u64()?)))?;
            let netted = r.optional_index()?;
            Ok((
                k,
                (
                    ammo,
                    carrying,
                    health,
                    max_health,
                    ko_meter,
                    ko_countdown,
                    ko_period,
                    state,
                    sword,
                    recover_at,
                    next_strike,
                    steps,
                    running,
                    approaching,
                    (flat, get_up, rising, resume, knock_grace_until, auto_counter, melee_lock, netted),
                ),
            ))
        })?;
        for (
            k,
            (
                ammo,
                carrying,
                health,
                max_health,
                ko_meter,
                ko_countdown,
                ko_period,
                state,
                sword,
                recover_at,
                next_strike,
                steps,
                running,
                approaching,
                (flat, get_up, rising, resume, knock_grace_until, auto_counter, melee_lock, netted),
            ),
        ) in hero_entries
        {
            let entry = self.heroes.entry(k).or_default();
            entry.ammo = ammo;
            entry.carrying = carrying;
            entry.health = health;
            entry.max_health = max_health;
            entry.ko_meter = ko_meter;
            entry.ko_countdown = ko_countdown;
            entry.ko_period = ko_period;
            entry.state = state;
            entry.sword = sword;
            entry.recover_at = recover_at;
            entry.next_strike = next_strike;
            entry.steps = steps;
            entry.running = running;
            entry.approaching = approaching;
            entry.flat = flat;
            entry.get_up = get_up;
            entry.rising = rising;
            entry.resume = resume;
            entry.knock_grace_until = knock_grace_until;
            entry.auto_counter = auto_counter;
            entry.melee_lock = melee_lock;
            entry.netted = netted;
        }
        let prev_npcs = std::mem::take(&mut self.npcs);
        let npc_entries = r.vec(|r| {
            let k = r.usize()?;
            let prev = prev_npcs.get(&k);
            let npc = Npc {
                health: r.i32()?,
                max_health: r.u16()?,
                ko_meter: r.u16()?,
                ko_countdown: r.u16()?,
                ko_period: r.u16()?,
                ko_scale: r.u16()?,
                state: read_npc_state(r)?,
                tied: r.bool()?,
                carried_by: r.optional_index()?,
                dir: r.u8()?,
                money: r.i32()?,
                is_civilian: r.bool()?,
                netted: r.optional_index()?,
                apple_until: r.u64()?,
                drunk: r.u8()?,
                wasp_stings: prev.map_or(items::STING_FLAILS as u16, |p| p.wasp_stings),
                ale_drunk: prev.map_or(items::ALE_DRUNK as u16, |p| p.ale_drunk),
                armoured: prev.is_some_and(|p| p.armoured),
                rider: prev.is_some_and(|p| p.rider),
                vip_civilian: prev.is_some_and(|p| p.vip_civilian),
                last: r.opt(|r| r.f32_pair())?,
                vel: r.f32_pair()?,
                recover_at: r.opt(|r| r.u64())?,
                sword: r.optional_index()?,
                bent: r.since(36, |r| r.bool())?.unwrap_or(false),
                acts: r.deque(|r| {
                    Ok(NpcAct {
                        anim: r.u16()?,
                        face: r.optional_index()?,
                        effect: read_npc_effect(r)?,
                    })
                })?,
                running: r.opt(|r| {
                    Ok(NpcRun {
                        anim: r.u16()?,
                        start: r.u64()?,
                        key: r.opt(|r| r.u64())?,
                        len: r.u64()?,
                        effect: read_npc_effect(r)?,
                        fired: r.bool()?,
                    })
                })?,
            };
            Ok((k, npc))
        })?;
        self.npcs = npc_entries.into_iter().collect();
        self.projectiles = r.vec(|r| {
            Ok(Projectile {
                kind: r.missile()?,
                sprite: r.usize()?,
                shooter: r.usize()?,
                target: r.usize()?,
                from: (r.f32()?, r.f32()?, r.f32()?),
                to: (r.f32()?, r.f32()?, r.f32()?),
                start: r.u64()?,
                ticks: r.u64()?,
                peak: r.f32()?,
                landed: r.opt(|r| r.u64())?,
                beggar_ignored: r.bool()?,
                origin: (r.f32_pair()?, r.u16()?),
                flight: r.opt(|r| {
                    let vel = (r.f32()?, r.f32()?, r.f32()?);
                    Ok(flight::Flight { vel, g: r.f32()?, arc: r.bool()?, free: r.bool()?, steps: r.u64()? })
                })?,
            })
        })?;
        self.stimuli = Stimuli {
            noises: r.vec(|r| {
                Ok(Noise {
                    pos: r.f32_pair()?,
                    z: r.f32()?,
                    radius: r.f32()?,
                    source: r.usize()?,
                    game_type: r.u8()?,
                })
            })?,
            hits: r.vec(|r| Ok((r.usize()?, r.optional_index()?)))?,
            heard: r.vec(|r| {
                Ok(Heard {
                    pos: r.f32_pair()?,
                    z: r.f32()?,
                    radius: r.f32()?,
                    source: r.usize()?,
                    kind: match r.u8()? {
                        0 => HeardKind::Whistle,
                        1 => HeardKind::Purse,
                        2 => HeardKind::Apple,
                        t => anyhow::bail!("unknown HeardKind tag {t}"),
                    },
                    to: r.optional_index()?,
                })
            })?,
            exhausted: r.vec(|r| r.usize())?,
            arrow_hits: r.vec(|r| {
                Ok(ArrowHit { victim: r.usize()?, shooter: r.usize()?, from: r.f32_pair()?, layer: r.u16()? })
            })?,
        };
        self.events = r.vec(read_action_event)?;
        self.purse = r.i32()?;
        self.stolen = r.vec(|r| Ok((r.usize()?, r.i32()?)))?;
        self.npc_money_deltas = r.vec(|r| Ok((r.usize()?, r.i32()?)))?;
        self.items.restore(r)?;
        self.shields.restore(r)?;
        self.auto_continue_melee = r.bool()?;
        self.target_arrow_hits = r.vec(|r| Ok((r.usize()?, r.usize()?)))?;
        self.difficulty = r.u8()?;
        self.melee_fatigue = r.vec(|r| Ok((r.usize()?, r.u16()?)))?.into_iter().collect();
        self.exhausted = r.vec(|r| Ok((r.usize()?, r.u64()?)))?.into_iter().collect();
        self.npc_knock_grace = r.vec(|r| Ok((r.usize()?, r.u64()?)))?.into_iter().collect();
        self.disguise.restore(r)?;
        self.invulnerable = r.vec(|r| r.usize())?.into_iter().collect();
        self.experience = r
            .vec(|r| {
                let k = r.usize()?;
                let mut e = stats::Experience::default();
                for s in 0..2 {
                    e.level[s] = r.i32()?;
                    e.progress[s] = r.u32()?;
                }
                Ok((k, e))
            })?
            .into_iter()
            .collect();
        self.level_ups = r.u32()?;
        // Sanitize restored item references against restored characters so malformed saves never panic.
        for net in &mut self.items.nets {
            net.victims
                .retain(|v| self.npcs.contains_key(v) || self.heroes.contains_key(v));
        }
        for w in &mut self.items.wasps {
            if w.target.is_some_and(|t| !self.npcs.contains_key(&t)) {
                w.target = None;
                w.landed = None;
            }
        }
        Ok(())
    }
}

fn write_npc_state(w: &mut BinWriter, s: &NpcState) {
    match *s {
        NpcState::Active => w.u8(0),
        NpcState::KnockedOut { until } => {
            w.u8(1);
            w.u64(until);
        }
        NpcState::Dead => w.u8(2),
    }
}

fn read_npc_state(r: &mut BinReader<'_>) -> anyhow::Result<NpcState> {
    Ok(match r.u8()? {
        0 => NpcState::Active,
        1 => NpcState::KnockedOut { until: r.u64()? },
        2 => NpcState::Dead,
        t => anyhow::bail!("unknown NpcState tag {t}"),
    })
}

fn write_effect(w: &mut BinWriter, e: Effect) {
    match e {
        Effect::None => w.u8(0),
        Effect::Punch(v) => {
            w.u8(1);
            w.usize(v);
        }
        Effect::Shoot(v) => {
            w.u8(2);
            w.usize(v);
        }
        Effect::Lift(v) => {
            w.u8(3);
            w.usize(v);
        }
        Effect::Drop => w.u8(4),
        Effect::Tie(v) => {
            w.u8(5);
            w.usize(v);
        }
        Effect::Finish(v) => {
            w.u8(17);
            w.usize(v);
        }
        Effect::PickUp(b) => {
            w.u8(18);
            w.usize(b);
        }
        Effect::Sword(t, s) => {
            w.u8(6);
            w.usize(t);
            w.usize(s);
        }
        Effect::Search(t) => {
            w.u8(7);
            w.usize(t);
        }
        Effect::Pickpocket(t) => {
            w.u8(8);
            w.usize(t);
        }
        Effect::Revive(t) => {
            w.u8(9);
            w.usize(t);
        }
        Effect::Heal(t) => {
            w.u8(10);
            w.usize(t);
        }
        Effect::Throw { kind, target, at } => {
            w.u8(11);
            w.missile(kind);
            w.usize(target);
            w.i32(at.0);
            w.i32(at.1);
        }
        Effect::Eat => w.u8(12),
        Effect::Whistle => w.u8(13),
        Effect::SetAle => w.u8(14),
        Effect::Strangle(t) => {
            w.u8(15);
            w.usize(t);
        }
        Effect::GiveMoney(t) => {
            w.u8(16);
            w.usize(t);
        }
    }
}

fn read_effect(r: &mut BinReader<'_>) -> anyhow::Result<Effect> {
    Ok(match r.u8()? {
        0 => Effect::None,
        1 => Effect::Punch(r.usize()?),
        2 => Effect::Shoot(r.usize()?),
        3 => Effect::Lift(r.usize()?),
        4 => Effect::Drop,
        5 => Effect::Tie(r.usize()?),
        6 => Effect::Sword(r.usize()?, r.usize()?),
        7 => Effect::Search(r.usize()?),
        8 => Effect::Pickpocket(r.usize()?),
        9 => Effect::Revive(r.usize()?),
        10 => Effect::Heal(r.usize()?),
        11 => Effect::Throw {
            kind: r.missile()?,
            target: r.usize()?,
            at: (r.i32()?, r.i32()?),
        },
        12 => Effect::Eat,
        13 => Effect::Whistle,
        14 => Effect::SetAle,
        15 => Effect::Strangle(r.usize()?),
        16 => Effect::GiveMoney(r.usize()?),
        17 => Effect::Finish(r.usize()?),
        18 => Effect::PickUp(r.usize()?),
        t => anyhow::bail!("unknown Effect tag {t}"),
    })
}

fn write_npc_effect(w: &mut BinWriter, e: NpcEffect) {
    match e {
        NpcEffect::None => w.u8(0),
        NpcEffect::Strike { target, slot } => {
            w.u8(1);
            w.usize(target);
            w.usize(slot);
        }
        NpcEffect::Arrow { target } => {
            w.u8(2);
            w.usize(target);
        }
        NpcEffect::Wake { target } => {
            w.u8(3);
            w.usize(target);
        }
        NpcEffect::Drink { ale } => {
            w.u8(4);
            w.usize(ale);
        }
        NpcEffect::FreeNet { net } => {
            w.u8(5);
            w.usize(net);
        }
    }
}

fn read_npc_effect(r: &mut BinReader<'_>) -> anyhow::Result<NpcEffect> {
    Ok(match r.u8()? {
        0 => NpcEffect::None,
        1 => NpcEffect::Strike {
            target: r.usize()?,
            slot: r.usize()?,
        },
        2 => NpcEffect::Arrow { target: r.usize()? },
        3 => NpcEffect::Wake { target: r.usize()? },
        4 => NpcEffect::Drink { ale: r.usize()? },
        5 => NpcEffect::FreeNet { net: r.usize()? },
        t => anyhow::bail!("unknown NpcEffect tag {t}"),
    })
}

impl BinWriter {
    fn optional_index(&mut self, index: Option<usize>) {
        self.opt(index.as_ref(), |w, &i| w.usize(i));
    }

    fn damage(&mut self, hit: Hit) {
        self.u16(hit.health);
        self.u16(hit.ko);
    }

    fn noise_kind(&mut self, kind: NoiseKind) {
        self.u8(kind.tag());
    }

    fn missile(&mut self, kind: Missile) {
        self.u8(kind.tag());
    }
}

impl BinReader<'_> {
    fn optional_index(&mut self) -> anyhow::Result<Option<usize>> {
        self.opt(|r| r.usize())
    }

    fn damage(&mut self) -> anyhow::Result<Hit> {
        Ok(Hit { health: self.u16()?, ko: self.u16()? })
    }

    fn noise_kind(&mut self) -> anyhow::Result<NoiseKind> {
        NoiseKind::from_tag(self.u8()?)
    }

    fn missile(&mut self) -> anyhow::Result<Missile> {
        Missile::from_tag(self.u8()?)
    }
}

// Event fields follow the tick in wire order. Each codec names a reader/writer pair.
macro_rules! event_codec {
    ($($tag:literal => $event:ident { $($field:ident: $codec:ident),+ }),+ $(,)?) => {
        fn write_action_event(w: &mut BinWriter, ev: &ActionEvent) {
            match *ev {
                $(ActionEvent::$event { tick, $($field),+ } => {
                    w.u8($tag);
                    w.u64(tick);
                    $(w.$codec($field);)+
                })+
            }
        }

        fn read_action_event(r: &mut BinReader<'_>) -> anyhow::Result<ActionEvent> {
            Ok(match r.u8()? {
                $($tag => ActionEvent::$event { tick: r.u64()?, $($field: r.$codec()?),+ },)+
                t => anyhow::bail!("unknown ActionEvent tag {t}"),
            })
        }
    };
}

event_codec! {
    0 => Hit { target: usize, source: optional_index, hit: damage },
    1 => KnockedOut { target: usize, until: u64 },
    2 => Died { target: usize },
    3 => WokeUp { target: usize },
    4 => Tied { target: usize, by: usize },
    5 => PickedUp { target: usize, by: usize },
    6 => Dropped { target: usize, by: usize },
    7 => Noise { pos: f32_pair, kind: noise_kind, radius: f32, source: usize },
    8 => ArrowShot { by: usize, target: usize },
    9 => ArrowLanded { pos: f32_pair, hit: optional_index },
    10 => Crouched { hero: usize, crouched: bool },
    11 => Cancelled { hero: usize },
    12 => Strike { by: usize, target: usize, slot: usize, health: u16, ko: u16, parried: bool },
    13 => Awakened { target: usize, by: usize },
    14 => Stole { target: usize, by: usize, amount: i32 },
    15 => Healed { target: usize, by: usize, amount: i32 },
    16 => MissileLanded { kind: missile, pos: f32_pair, hit: optional_index },
    17 => Whistled { by: usize },
    18 => Exhausted { sprite: usize },
    19 => Splash { pos: f32_pair },
}
