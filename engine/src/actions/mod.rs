//! Hero actions and combat (workstream Q): crouch/sneak, knock out (punch), bow and arrow, tie up,
//! carry and drop bodies, NPC health / knocked-out / dead states. See `notes/actions.md` for the
//! Game.exe addresses; numbers marked **[inf]** there are stand-ins.
//!
//! Confirmed from Game.exe:
//! * An action is an animation id (`table[id] + facing`); its effect happens at the group's key frame
//!   ([`key_tick`], `FUN_005b7720`).
//! * Punch = 123 (`FUN_00475bd0` case 0x2e): at the key frame a KO hit (`FUN_00586210`) of 150 if the
//!   attacker holds item 3 (Little John), else 80; non-player attackers 40.
//! * Bow: 85 draw, 93 shoot, or 90 + 94 for an arc (arrow spawned at the key frame by `FUN_0047bb60`, flight in `flight.rs`), 86 put away.
//! * Take a body = 101 (`RecordTakeCorpse` 0x574a70), leave it = 102 (`RecordLeaveCorpse` 0x574db0).
//! * Hit reactions (`FUN_004748f0` / `FUN_00474ad0`): standing hit 40, death 41, knocked down 44, get
//!   up 49. Knock-out uses the character's KO meter (`+0x1c8`) and recovery period (`+0xc0`).
//! * Crouch: 13 down, 14 idle, 16 sneak walk, 18 stand up (keyset1 keys C / S).
//!
//! Hooks for the AI ([`Scene::on_npc_hit`], [`Scene::drain_action_events`], [`Scene::npc_state`]):
//! every hit, knock-out, death and noisy action is queued as an [`ActionEvent`].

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
use stats::{PcStats, Stats};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

/// Ground distance of one screen pixel in y (`1 / ISO_Y`, as in the game's distance checks).
pub const Y_STRETCH: f32 = 1.0 / anim::ISO_Y;
/// Knock-out meter limits and transitions (`FUN_00471c00`).
pub const KO_DOWN_THRESHOLD: u16 = 69;
pub const KO_UP_THRESHOLD: u16 = 30;
pub const KO_METER_MAX: u16 = 300;
/// PC knock-out recovery period when profile.cpf has no record: the PC vfunc `+0xc0` (`0x49ff60`)
/// returns the profile record u16 `+0x8e`, which is 64 for every PC [bin + data]. The PC hit scale
/// (`+0xcc`, `0x49f500`) is the hero's current health (band member `+0x14`), see [`Scene::on_hero_hit`].
const PC_KO_PERIOD: u16 = 64;
const DEFAULT_KO_PERIOD: u16 = 25;
const DEFAULT_KO_SCALE: u16 = 100;
/// Punch approach reach, ground pixels: `FUN_004e0550` (`0x4e06bf..0x4e0756`) approaches to the
/// `.rhs` anim 123 key-frame point offset (~28–33 ground px for Robin / Little John) [bin + data].
pub const PUNCH_REACH: f32 = 30.0;
/// Maximum punch / strangle execution distance at the key frame (`FUN_0047ac90` `0x47aeb6`,
/// `[0x6775c4] = 1600.0` = `40²` px) [bin].
pub const PUNCH_EXEC_REACH: f32 = 40.0;
/// Walking up to a moving enemy ([`Scene::pursue`]): ticks between two aims (`+0x14c` = 0x19), how far
/// the target must have moved (`FUN_0046dae0`), arrival within this factor of the stop distance
/// (d² < stop² · 1.1025), and the stride of a hero who gains on him (`0x3f99999a`) [bin].
const AIM_TICKS: u64 = 25;
const AIM_MOVED: i32 = 10;
const ARRIVE_FACTOR: f32 = 1.05;
const PURSUIT_SPEED: f32 = 1.2;
/// Reach for lifting / tying up a body: `FUN_00483500` approaches to 39 px (`FUN_0049c7f3` /
/// `FUN_0047b56a` execution check = 40 px) [bin].
pub const BODY_REACH: f32 = 39.0;
/// Approach distance of the wake-a-comrade action: `FUN_00483500` passes 0x28 to `FUN_0049ffe0`
/// **[bin: value; inf: that it is the approach distance]**.
pub const REVIVE_REACH: f32 = 40.0;
/// Skill 27 "tie up" (`0x48c243`): Tuck, Stuteley and MerryManA [bin + data].
pub const SKILL_TIE: u32 = 0x1b;
/// Finishing blow on a knocked-out soldier (`0x48c1c4`): Will and MerryManB [bin + data].
pub const SKILL_FINISH: u32 = 0x1d;
/// Walking reach of the finishing blow (`0x48c20b`: 0x28) and the one checked at its start and key frame
/// (`0x47ac90` case 0x45: squared distance ≤ 2025) [bin].
pub const FINISH_REACH: f32 = 40.0;
const FINISH_CHECK_REACH: f32 = 45.0;
/// PC skill that lets a hero wake a knocked-out teammate (`FUN_0049d560(0x18)` in `FUN_00483500`):
/// Little John, Marian and MerryManB **[bin + data]**.
pub const SKILL_REVIVE: u32 = 24;
/// Heal item in the action slots: event 0x16 of `FUN_005460c0` arms UI mode `+0xa2` = the slot's
/// item number, and mode 0x10 posts element 0x57 (`FUN_004ddfb0` → `FUN_004df550`). Marian (12
/// charges) and MerryManB (10) carry it [bin + data].
pub const ITEM_HEAL: u32 = 16;
/// Approach distance of the heal: `FUN_004df550` passes 0x2d to `FUN_004a0020` [bin: value; inf:
/// meaning, as for [`REVIVE_REACH`]].
pub const HEAL_REACH: f32 = 45.0;
/// Health restored by a heal and the cap (`FUN_00484360(0x4b)`: health + 75, at most 100) [bin].
pub const HEAL_AMOUNT: i32 = 75;
pub const HEAL_CAP: i32 = 100;
/// Fallback max bow range (`profile.cpf` section 2 `FUN_004500a0`: Robin / Archer / Crossbowman
/// = 400, Marian / MerryManA / MerryManBow = 250; see [`Scene::shoot_range_of`]) [bin + data].
pub const SHOOT_RANGE: f32 = 400.0;
/// Maximum throw distance for apple (4), purse (7), net (9) and wasps' nest (11):
/// `FUN_004a16c0` (`0x4a1737` = `0x43acf333` = 345.9), checked with y-stretch 1.33 (`0x677b68`) [bin].
pub const THROW_RANGE: f32 = 345.9;
/// Maximum throw distance for Will's catapult stone (6):
/// `FUN_004a16c0` (`0x4a172d` = `0x4366999a` = 230.6), checked with y-stretch 1.33 (`0x677b68`) [bin].
pub const CATAPULT_RANGE: f32 = 230.6;
/// Isometric y-stretch factor used by `FUN_004a16c0` (`[0x677b68]` at `0x4a17a4` / `0x4a182f`) [bin].
pub const THROW_Y_STRETCH: f32 = 1.33;
/// Downhill angle parameter in `FUN_004a16c0` (`0x4a173f` = `0x3dcccccd` = 0.1 rad;
/// `r = max_range + (hero_z - target_z) * tan(0.1)` when `hero_z > target_z`) [bin].
const THROW_DOWNHILL_SLOPE: f32 = 0.1;
/// Downhill angle of the bow range (`[0x677b60]` = 0.3 rad in `FUN_0047b8a0`) [bin].
const BOW_DOWNHILL_SLOPE: f32 = 0.3;
/// Legacy arrow speed constant kept for callers; arrow flight now uses [`stats::arrow_flight`]
/// (`FUN_0047bb60` + `FUN_004b4260`: direct `1 + floor(d * 0.003)` steps, arc `height = max(1, 0.1*d)`,
/// `gravity = 0.9`, 4 ticks per segment) [bin].
pub const ARROW_SPEED: f32 = 24.0;
/// Fallback arrow health damage when `profile.cpf` section 2 is unavailable.
///
/// `Game.exe` arrow hit callback `0x4a68e0` reads `ranged_profile->0x4502e0(is_arc)` (`profile.cpf`
/// section 2, `+0x02` direct / `+0x2a` arc) and posts element `0x28` (`0x473976`): Robin = 100,
/// Marian / MerryManA / MerryManBow = 75, enemy Archer = 10, enemy Crossbowman = 20 [bin].
pub const ARROW_DAMAGE: u16 = 100;
/// Projectile-to-actor hit distance (`FUN_004b7b30` `0x4b7e25`, `[0x6774e4] = 15.0f`) [bin].
pub const ARROW_HIT_RADIUS: f32 = 15.0;
/// Brief knockdown immunity after `GET_UP` completes (~1.4s at 25 Hz) so a hero rising under a
/// knight is not immediately re-swept back down on frame 1 in a fall/get-up loop **[inf]**.
const KNOCK_GRACE_TICKS: u64 = 35;
/// Maximum melee distance (ground px) at which an idle standing hero auto-counterattacks a hostile
/// melee attacker **[inf]**.
const AUTO_COUNTER_RANGE: f32 = 120.0;
/// Maximum ground distance (px) from hero feet to target within which Option A auto-continue
/// melee keeps attacking without chasing retreating foes into ambushes **[inf]**.
pub const AUTO_MELEE_MAX_RANGE: f32 = 70.0;
/// Cadence wait between automatic follow-up swings (~0.48s at 25 Hz) so auto-continue never
/// outperforms manual combat timing **[inf]**.
pub const AUTO_MELEE_CADENCE_TICKS: u64 = 12;
/// Bow item number in the profile action slots **[inf: Robin, Marian and the bow merry men have 1]**.
pub const ITEM_BOW: u32 = 1;
/// Strong punch item (`FUN_0049d4f0(3)` in the punch case).
pub const ITEM_STRONG_PUNCH: u32 = 3;
/// Robin's knock-out item: map-click modes 2 and 3 both run `FUN_004e0550` (element 0x56, approach
/// 12), the same punch as item 3 without the strong-punch KO [bin].
pub const ITEM_KNOCKOUT: u32 = 2;
/// Throw a purse (Robin, 6): mode 4 → `FUN_004df950`, element 0x5a with a ground point → order 124;
/// key frame `FUN_0049f080` throws a purse projectile (class 0x678800, type 7) [bin].
pub const ITEM_PURSE: u32 = 4;
/// Catapult (Will, 12 stones): mode 5 → `FUN_004dfb50`, element 0x59 on a character → order 220;
/// key frame `FUN_0049eeb0` throws a stone (class 0x67890c, type 6) [bin].
pub const ITEM_CATAPULT: u32 = 5;
/// Apples (Stuteley, 6): mode 11 → `FUN_004df7b0`, element 0x58 on a character → order 218; key frame
/// `FUN_0049ece0` throws an apple (class 0x6781f8, type 4) [bin].
pub const ITEM_APPLE: u32 = 11;
/// Small food (MerryManC, 5): mode 13 → `FUN_004e14a0`, element 0x69 → order 238, +40 HP [bin].
pub const ITEM_FOOD: u32 = 13;
/// Leg of lamb (Tuck, 6): mode 14 → `FUN_004e14a0`, element 0x69 → order 238, eaten at once [bin].
pub const ITEM_MEAT: u32 = 14;
/// Whistle (Little John): mode 20 → `FUN_004e1630`, element 0x75 → order 254 [bin].
pub const ITEM_WHISTLE: u32 = 20;
/// Health of a leg of lamb (item 14) and small food (item 13): case 0x2e of 0x496510 adds 0x50 with
/// item 14 (0x28 with item 13), capped at 100 through `+0xd4` [bin].
pub const MEAT_HEALTH: i32 = 80;
pub const FOOD_HEALTH: i32 = 40;
/// Whistle noise: the key frame of order 254 posts hearing noise type 10 (`FUN_0048cca0(10, …)`),
/// radius 400 in `FUN_0048cc20` [bin].
pub const WHISTLE_RADIUS: f32 = 400.0;
/// Purse landing noise: `FUN_004b9220` posts hearing noise type 9 at the landing point, radius 200 [bin].
pub const PURSE_RADIUS: f32 = 200.0;
/// Stone hit: element 0x29 posted with (10, 100) by the stone's hit callback 0x4baa30 [bin: values;
/// inf: health 10, KO 100].
pub const STONE_HIT: Hit = Hit { health: 10, ko: 100 };
/// Strangle (Will, item 8): mode 8 → `FUN_004df330`, element 0x73 on a character → order 244. The
/// click handler approaches with `FUN_004a0020(…, 0x19, …)`; the order's end posts element 0x26
/// (`FUN_005861c0(1, 0x26, victim, victim+0xcc(), 0)`: the victim's whole health) [bin].
pub const ITEM_STRANGLE: u32 = 8;
/// Approach distance of the strangle (`FUN_004a0020` reach 0x19) [bin].
pub const STRANGLE_REACH: f32 = 25.0;
/// Ale (Tuck, 6): mode 12 → `FUN_004e0030`, element 0x68 → order 241 (323 crouched); case 0x31 of
/// 0x496510 sets down an ale object (`FUN_004a5fe0`, object type 3) and registers it as a seen object
/// for every soldier (`FUN_0048c5b0(obj, 2)`) [bin].
pub const ITEM_ALE: u32 = 12;
/// Net (Stuteley, 6): mode 17 → `FUN_004dfe70`, element 0x5c at a ground point → order 168; key frame
/// `FUN_0049f380` throws the net (class 0x6785dc, type 9) [bin].
pub const ITEM_NET: u32 = 17;
/// Wasps' nest (Tuck, 6): mode 19 → `FUN_004dfcf0`, element 0x5b at a ground point → order 243; key
/// frame `FUN_0049f210` throws the nest (class 0x678aa0, type 0xb) [bin].
pub const ITEM_WASPS: u32 = 19;
/// Price of a thrown purse: `FUN_0049f080` calls `FUN_00450b60(1, -50)` (campaign purse − 50) [bin].
pub const PURSE_COST: i32 = 50;
/// KO damage of a punch: with item 3, without it, and by a non-player character (`FUN_00475bd0` 0x2e).
pub const PUNCH_KO_STRONG: u16 = 150;
pub const PUNCH_KO: u16 = 80;
pub const PUNCH_KO_NPC: u16 = 40;
/// Default health of civilians and generic humans (`0x486453`: `mov word ptr [esi+0x4c8], 0x64`) [bin].
pub const DEFAULT_HEALTH: u16 = 100;
/// Health of player characters (band member `+0x14`, initialized to 100 by `0x55bc30` / `0x55bc90`) [bin].
pub const HERO_HEALTH: u16 = 100;
/// Extra reach slack when a melee strike lands (`FUN_00481ef0` `0x482033..0x482072` checks exact
/// `[reach_min, reach_max]` with 0 slack) [bin].
pub const STRIKE_SLACK: f32 = 0.0;
/// Arrows in the pool of projectile sprites.
const ARROW_POOL: usize = 8;
/// Ticks a missed arrow stays stuck in the ground **[inf]**.
const ARROW_STUCK_TICKS: u64 = 50;

/// Health (and knock-out) damage delivered to a character.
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

/// What an NPC is doing as far as combat goes.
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
    /// Engine-invented sword-blow noise (200). Game.exe has none (see [`NoiseKind::radius`]); nothing
    /// emits it any more **[eng]**. Kept so the save tag 4 still decodes.
    Sword,
    /// NPC hit / KO / death cry: noise type 7 (70) posted by the human cry vfunc `+0x164` (`0x48ec70`,
    /// `FUN_0048cca0(7, ..)` at `0x48ed82`) that every NPC hit reaction calls first (`FUN_004748f0`
    /// standing hit `0x47490e`, `FUN_00474ad0` KO `0x474aee`, `FUN_00474d60` blow `0x474de7`,
    /// `FUN_00483d90` knock-down `0x483dbb`) [bin].
    Cry,
}

impl NoiseKind {
    /// Hearing radius in ground pixels (`FUN_0048cc20` jump table `0x48cc64`: type 0 = 300,
    /// 1 = 70, 2 = 50, 4 = 500, 5/6 = 200, 7 = 70, 8 = 200, 9 = 200, 10/11 = 400, 12 = 500) [bin].
    pub fn radius(self) -> f32 {
        match self {
            // NPC hit / KO / death cry (`vfunc +0x164` = `0x48ec70` at `0x48ed82`): noise type 7 = 70 [bin].
            NoiseKind::Punch => 70.0,
            // Game.exe has no bowstring noise: the `call 0x48cca0/0x48ce80` sites (`0x46f31a/37/54`
            // startled animals 4/6/5, `0x478238` net wriggle 8, `0x48ed82` cry 7, `0x497c4c` whistle 10,
            // `0x4b0a75` net 1, `0x4b82c7` arrow 2, `0x4b87c4` projectile impact 0, `0x4b941f` purse 9,
            // `0x48cea4` / `0x5711e5` script 0xb / 0xc) include none in `FUN_0047bb60` [bin];
            // 60 was an engine stand-in **[eng]**; nothing emits it any more (kept for old saves).
            NoiseKind::Bowstring => 60.0,
            // Arrow landing / impact (`0x4b82c7`, projectile type 5): noise type 2 = 50 [bin].
            NoiseKind::ArrowImpact => 50.0,
            // Net landing (`0x4b0a75`, type 1 = 70) / drop cry (type 7 = 70) [bin].
            NoiseKind::BodyDrop => 70.0,
            // No sword-blow noise exists in Game.exe (no `0x48cca0` call in the strike code, see above)
            // [bin]; types 4 / 5 / 6 are the startled-animal calls of `0x46f290`. Not emitted **[eng]**.
            NoiseKind::Sword => 200.0,
            NoiseKind::Cry => 70.0,
        }
    }

    /// Game.exe noise type (`FUN_0048cca0` first argument) the AI's hearing handler `FUN_00433830`
    /// switches on. `BodyDrop` defaults to the cry type 7 (a net landing passes type 1 explicitly).
    pub fn game_type(self) -> u8 {
        match self {
            NoiseKind::BodyDrop | NoiseKind::Cry => noise_type::CRY,
            NoiseKind::ArrowImpact => noise_type::ARROW_IMPACT,
            // The punch only carries its sound effect: what guards hear is the victim's cry
            // (`NoiseKind::Cry`, posted by its hit reaction) [bin].
            NoiseKind::Punch | NoiseKind::Bowstring | NoiseKind::Sword => noise_type::NONE,
        }
    }
}

/// Game.exe hearing noise types (`FUN_0048cca0` argument 1; radius table `FUN_0048cc20`) [bin].
pub mod noise_type {
    /// Projectile impact in the flight step (`0x4b87c4`), 300.
    pub const PROJECTILE_IMPACT: u8 = 0;
    /// Net landing (`0x4b0a75`), 70.
    pub const NET_LANDING: u8 = 1;
    /// Arrow landing / impact (`0x4b82c7`), 50.
    pub const ARROW_IMPACT: u8 = 2;
    /// Footsteps of a hero (`FUN_0048cec0`).
    pub const FOOTSTEPS: u8 = 3;
    /// The same noise while the hero has melee opponents (count `+0x268 != 0`, `0x488ad9..0x488af4`):
    /// handled like [`FOOTSTEPS`], but with attention rank 9 instead of 2 (`0x439004`).
    pub const FIGHT_STEPS: u8 = 0xd;
    /// Startled animal calls (`0x46f290`: animal kind `+0x1d0` 1 / 5 / 3 → 4 / 5 / 6), 500 / 200 / 200.
    pub const ANIMAL_1: u8 = 4;
    pub const ANIMAL_5: u8 = 5;
    pub const ANIMAL_3: u8 = 6;
    /// Hit / KO / death cry (`0x48ed82`), 70.
    pub const CRY: u8 = 7;
    /// Netted wriggle (`0x478238`), 200.
    pub const NET_WRIGGLE: u8 = 8;
    /// Purse landing (`0x4b941f`), 200.
    pub const PURSE: u8 = 9;
    /// Whistle (`0x497c4c`), 400.
    pub const WHISTLE: u8 = 10;
    /// Script `MakeNoise(loc, 0)` / `(loc, 1)` (`0x5711e5`), 400 / 500.
    pub const SCRIPT_400: u8 = 0xb;
    pub const SCRIPT_500: u8 = 0xc;
    /// Engine-only noise with no Game.exe type: no soldier reaction.
    pub const NONE: u8 = 0xff;
}

/// Something that happened; drained by [`Scene::drain_action_events`]. Sprite indices throughout.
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
    /// A queued action was dropped (target gone, unreachable, or the player gave another order).
    Cancelled {
        tick: u64,
        hero: usize,
    },
    /// A sword strike (`0x27` element) landed on `target`: what it did after the parry / KO rolls.
    Strike {
        tick: u64,
        by: usize,
        target: usize,
        slot: usize,
        health: u16,
        ko: u16,
        parried: bool,
    },
    /// An NPC woke a knocked-out comrade (`SUBSTATE-SEEKING-BODY-AWAKENING-SLEEPER`).
    Awakened {
        tick: u64,
        target: usize,
        by: usize,
    },
    /// A hero took money from `target` (body search or pickpocket).
    Stole {
        tick: u64,
        target: usize,
        by: usize,
        amount: i32,
    },
    /// Hero `by` healed hero `target` (possibly itself) by `amount` health points.
    Healed {
        tick: u64,
        target: usize,
        by: usize,
        amount: i32,
    },
    /// A thrown item (apple, stone, purse) arrived at `pos`, hitting `hit`.
    MissileLanded {
        tick: u64,
        kind: Missile,
        pos: (f32, f32),
        hit: Option<usize>,
    },
    /// A missile fell into water at `pos` and is lost.
    Splash { tick: u64, pos: (f32, f32) },
    /// Hero `by` whistled (item 20).
    Whistled {
        tick: u64,
        by: usize,
    },
    /// Fighter `sprite` hit melee fatigue 100 (`FUN_00481d40`: titbit 2 + `EVENT-ADVERSARY-WEAK`).
    Exhausted {
        tick: u64,
        sprite: usize,
    },
}

/// What a hero item made the guards perceive (a typed AI message, unlike the plain noises).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeardKind {
    /// Hearing noise type 10 (the whistle): `FUN_00433830` → (3, 0x52 SEEKING-JUST-WATCHING), 60 ticks.
    Whistle,
    /// Hearing noise type 9 (a purse landing): `FUN_00433830` → (2, 0x1d WONDERING-WATCHING), 50 ticks.
    Purse,
    /// `EVENT-APPLE` (0x1c) sent to the guard hit by an apple (or that dodged a stone), carrying the
    /// thrower's position; soldier dispatcher `FUN_0042e450` case 0x1c: main state 2, look there.
    Apple,
}

/// A typed stimulus: `pos` is where the guard should look (the thrower for an apple), `z` is the
/// source's height above ground (`FUN_0048cca0` `noise+0x16`), `to` limits it to one NPC sprite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub pos: (f32, f32),
    pub z: f32,
    pub radius: f32,
    pub source: usize,
    pub kind: HeardKind,
    pub to: Option<usize>,
}

/// A pending noise stimulus (`FUN_0048cca0`): map point `(x, y)`, height `z` (`noise+0x16`),
/// hearing radius (`noise+0x14`), source sprite, and Game.exe noise type [`noise_type`].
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
    /// Pending noises (`FUN_0048cca0`).
    pub noises: Vec<Noise>,
    /// (victim, attacker).
    pub hits: Vec<(usize, Option<usize>)>,
    /// Item stimuli (whistle, purse, apple).
    pub heard: Vec<Heard>,
    /// Fighters that just entered melee exhaustion (`FUN_00481d40` → `EVENT-ADVERSARY-WEAK` 0x38).
    /// Unlike the other stimuli it persists until the AI reads it.
    pub exhausted: Vec<usize>,
    /// Arrows that hit a character (`EVENT-GET-ARROW` 0x20, `0x4a69d9`).
    pub arrow_hits: Vec<ArrowHit>,
}

/// An arrow that went home (`FUN_004a68e0` `0x4a69d9`) [bin].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrowHit {
    pub victim: usize,
    pub shooter: usize,
    /// Where the shooter stood when the arrow left the bow (arrow `+0x118`, written at `0x47c0dc`).
    pub from: (f32, f32),
    pub layer: u16,
}

/// Effect of an NPC action at its key frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcEffect {
    None,
    /// Sword strike `slot` (anims 67..75) at `target`.
    Strike {
        target: usize,
        slot: usize,
    },
    /// Bow / crossbow shot at `target` (anim 93).
    Arrow {
        target: usize,
    },
    /// Wake a knocked-out body (anim 159, kneeling).
    Wake {
        target: usize,
    },
    /// Drink the ale (sprite `ale`) at the key frame of order 165.
    Drink {
        ale: usize,
    },
    /// Take the net `net` off a netted comrade (`SEEKING-TAKING-NET`).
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

/// Hero orders that take a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Punch,
    Shoot,
    Tie,
    /// Finishing blow on a knocked-out enemy soldier (element 0x45 → order 100, skill 29) [bin].
    Finish,
    Carry,
    /// Sword attack (strikes 67..75, `FUN_004820e0`).
    Sword,
    /// Search a knocked-out, tied, or dead body for money (`122` / `282`).
    Search,
    /// Pickpocket a standing unaware NPC (`124`).
    Pickpocket,
    /// Wake a knocked-out teammate (order / anim 189, skill 24; element 0x4b, `FUN_00483500`).
    Revive,
    /// Heal a teammate or oneself (order 217 / 238, item 16; element 0x57, `FUN_004df550`).
    Heal,
    /// Throw an apple at a character (order 218, item 11): a guard hit gets `EVENT-APPLE`.
    ThrowApple,
    /// Catapult stone at a character (order 220, item 5).
    Catapult,
    /// Throw a purse at a ground point (order 124, item 4): a noise lure. Use
    /// [`Scene::order_at`]; `order_action` refuses it.
    ThrowPurse,
    /// Eat a leg of lamb (order 238, item 14): health + 80. The target is the hero himself.
    EatMeat,
    /// Whistle (order 254, item 20): noise type 10, radius 400. The target is the hero himself.
    Whistle,
    /// Throw a net at a ground point (order 168, item 17): catches the characters under it.
    ThrowNet,
    /// Throw a wasps' nest at a ground point (order 243, item 19): 20 wasps sting nearby soldiers.
    ThrowWasps,
    /// Set down an ale (order 241, crouched 323, item 12): a lure soldiers walk to and drink. The
    /// target is the hero himself.
    SetAle,
    /// Strangle a character (order 244, item 8): the victim stops (`EVENT-STOP`), then dies.
    Strangle,
    /// Protect with the shield (items 6 / 7, element 0x6a → order 170): aimed at a map point to face,
    /// a teammate to cover, or the bearer himself to lower it ([`shield`]).
    Shield,
    /// Give someone a leg-up (item 10, element 0x5d → order 180): Little John cups his hands or
    /// stands back up; fired by any click once armed ([`legup`]).
    LegUp,
    /// Imitate a beggar (Stuteley item 18, element 0x61 → order 246): sit down disguised, or get up
    /// (247); fired by any click once armed ([`disguise`]).
    Disguise,
    /// Spy (Marian item 15, element 0x63 → orders 251, 252, 253): kneel and listen; fired by any
    /// click once armed ([`disguise`]).
    Spy,
}

impl Order {
    /// Item of the action slot behind a slot-armed order.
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
    /// Orders the hero does on himself (fired by any click once armed).
    pub fn on_self(self) -> bool {
        matches!(self, Order::EatMeat | Order::Whistle | Order::SetAle | Order::LegUp | Order::Disguise | Order::Spy)
    }
    /// Items without ammunition: the whistle and the strangle (their slot counts are 0, and their key
    /// frames use none) [bin + data].
    pub fn uses_no_charge(self) -> bool {
        matches!(self, Order::Whistle | Order::Strangle)
    }

    pub(crate) fn tag(self) -> u8 {
        match self {
            Order::Punch => 0,
            Order::Shoot => 1,
            Order::Tie => 2,
            Order::Carry => 3,
            Order::Sword => 4,
            Order::Search => 5,
            Order::Pickpocket => 6,
            Order::Revive => 7,
            Order::Heal => 8,
            Order::ThrowApple => 9,
            Order::Catapult => 10,
            Order::ThrowPurse => 11,
            Order::EatMeat => 12,
            Order::Whistle => 13,
            Order::ThrowNet => 14,
            Order::ThrowWasps => 15,
            Order::SetAle => 16,
            Order::Strangle => 17,
            Order::Shield => 20,
            Order::LegUp => 21,
            Order::Disguise => 22,
            Order::Spy => 23,
            Order::Finish => 24,
        }
    }

    pub(crate) fn from_tag(tag: u8) -> anyhow::Result<Self> {
        Ok(match tag {
            0 => Order::Punch,
            1 => Order::Shoot,
            2 => Order::Tie,
            3 => Order::Carry,
            4 => Order::Sword,
            5 => Order::Search,
            6 => Order::Pickpocket,
            7 => Order::Revive,
            8 => Order::Heal,
            9 => Order::ThrowApple,
            10 => Order::Catapult,
            11 => Order::ThrowPurse,
            12 => Order::EatMeat,
            13 => Order::Whistle,
            14 => Order::ThrowNet,
            15 => Order::ThrowWasps,
            16 => Order::SetAle,
            17 => Order::Strangle,
            20 => Order::Shield,
            21 => Order::LegUp,
            22 => Order::Disguise,
            23 => Order::Spy,
            24 => Order::Finish,
            t => anyhow::bail!("unknown Order tag {t}"),
        })
    }
}

/// Kind of a flying projectile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missile {
    Arrow,
    Apple,
    Stone,
    Purse,
    /// Stuteley's net (type 9).
    Net,
    /// Tuck's wasps' nest (type 0xb).
    Nest,
    /// A coin scattered by a landing purse (type 8, `FUN_004a7e90`).
    Coin,
}

/// Combat state of a non-player character.
#[derive(Debug, Clone)]
pub struct Npc {
    pub health: i32,
    pub max_health: u16,
    /// KO meter, clamped to 0..300.
    pub ko_meter: u16,
    /// Ticks left before the next point of the meter decays.
    pub ko_countdown: u16,
    /// KO recovery period and hit scale for this character.
    pub ko_period: u16,
    pub ko_scale: u16,
    pub state: NpcState,
    pub tied: bool,
    pub carried_by: Option<usize>,
    pub dir: u8,
    /// Money carried (OILE / BORG `wealth`, script property 1 / `+0x4f0`).
    pub money: i32,
    /// True for OILE civilians (used by context-action pickpocketing).
    pub is_civilian: bool,
    /// Caught under the net (sprite of the net) since element 0x2c (`FUN_004b0e50`).
    pub netted: Option<usize>,
    /// End of the apple mark (`FUN_004a5810(1)`: a 1500-tick timer at `+0xa3c`); wasps target a
    /// marked soldier from further away and sting it twice as long [bin].
    pub apple_until: u64,
    /// Drunkenness (soldier `+0x4c0`), raised by each ale drunk, capped at 100 [bin].
    pub drunk: u8,
    /// Soldier profile `+0x42` (`FUN_0056a7d0`): flailing orders (0xa6) queued per wasp sting [bin].
    pub wasp_stings: u16,
    /// Soldier profile `+0x50` (`FUN_0056a7d0`): drunkenness added per ale drunk, capped at 100 [bin].
    pub ale_drunk: u16,
    /// Armoured / boss soldier (`vfunc 0xf8` = `0x4a5690`, profile `+0x5c` bit 3): immune to wasps,
    /// tears Stuteley's net (anim 224), and dodges catapult stones (`EVENT-APPLE`) [bin].
    pub armoured: bool,
    /// Mounted knight / rider (`vfunc 0xf4` = `0x4a5680`, profile `+0x5c` bit 1): tears Stuteley's
    /// net (anim 224), ×1.4 sight range, eye height +60 [bin].
    pub rider: bool,
    /// VIP civilian (`FUN_00470ce0`: civilian profile `+0x30 == 5`): tears Stuteley's net (`0x4b0fa1`) [bin].
    pub vip_civilian: bool,
    /// Feet at the previous step and the per-tick motion since (arrow lead).
    last: Option<(f32, f32)>,
    vel: (f32, f32),
    /// Back to standing once a hit reaction (40) has played.
    recover_at: Option<u64>,
    /// Fighting profile (index into [`Actions::swords`]).
    pub sword: Option<usize>,
    /// An archer bent over the parapet to shoot down (posture 0x13) [bin].
    pub bent: bool,
    acts: VecDeque<NpcAct>,
    running: Option<NpcRun>,
}

impl Npc {
    /// Lying on the ground (knocked out, dead, or tied).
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
    /// Finishing blow (target): element 0x4a takes his whole health.
    Finish(usize),
    /// Take a bonus, net or ale (bonus index) from the ground.
    PickUp(usize),
    /// Sword strike (target, slot).
    Sword(usize, usize),
    /// Search a downed body (target).
    Search(usize),
    /// Pickpocket a standing unaware NPC (target).
    Pickpocket(usize),
    /// Wake a knocked-out teammate (target hero): its KO meter goes to 0 (order 189 key frame).
    Revive(usize),
    /// Heal a hero (possibly the healer): health + 75 capped at 100, KO meter 0, one charge used.
    Heal(usize),
    /// Throw a missile at a character (`target`) or at a ground point (`target == usize::MAX`, `at`).
    Throw {
        kind: Missile,
        target: usize,
        at: (i32, i32),
    },
    /// Eat a leg of lamb (item 14).
    Eat,
    /// Whistle (item 20).
    Whistle,
    /// Set down an ale (item 12).
    SetAle,
    /// Strangle (target): fired at the end of order 244.
    Strangle(usize),
    /// Give a beggar money (target): order 125's key frame runs `Scene::beggar_paid`
    /// (`crate::world::beggars`, case 0x11 of `FUN_00496510`).
    GiveMoney(usize),
}

#[derive(Debug, Clone, Copy)]
enum Step {
    /// Walk until within `reach` ground pixels of sprite `target`.
    Approach {
        target: usize,
        reach: f32,
    },
    /// Play `anim` once facing `face` (a sprite), firing `effect` at its key frame.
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
    /// Tick of that aim ([`Scene::pursue`] waits [`AIM_TICKS`] before the next).
    aimed_tick: u64,
}

/// Per-hero action state.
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
    /// Standing, knocked out, or dead (same rules as NPCs).
    pub state: Option<NpcState>,
    pub sword: Option<usize>,
    recover_at: Option<u64>,
    /// Knocked down (`knock_flat`): the fall animation while he falls or lies. Saved with the get-up and
    /// resume state below (save version 4).
    flat: Option<u16>,
    /// The knock-down queued the get-up after the fall: 49 after a standing fall that dealt KO points
    /// (`FUN_00483d90`) [bin].
    get_up: bool,
    /// Get-up animation being played after a knock-down or a knock-out.
    rising: Option<u16>,
    /// Walk suspended by a blow (hit reaction 40 or knock-down), or ordered while the hero lay or was
    /// getting up (path, running): resumed once he stands. In Game.exe a damage element (0x26 / 0x27,
    /// class 5 in `FUN_00471f20`) arriving during a move element (class 8) gets code 2 from
    /// `FUN_0046ad00`, so `FUN_004646e0` makes it current and chains the move after it
    /// (`FUN_005857c0`, status 4): the move is paused and re-run, not cancelled [bin].
    resume: Option<(Vec<crate::nav::PathPoint>, bool)>,
    next_strike: usize,
    steps: VecDeque<Step>,
    running: Option<Running>,
    approaching: Option<Approaching>,
    /// Tick until which standing knock-down sweeps are ignored after finishing `GET_UP` (runtime-only).
    knock_grace_until: u64,
    /// Hostile melee attacker to counterattack once a hit flinch (`recover_at`) ends (runtime-only).
    auto_counter: Option<usize>,
    /// Option A auto-continue melee lock: `(target_sprite, exact_order, ready_at_tick)`.
    melee_lock: Option<(usize, Order, u64)>,
    /// Sprite index of the thrown Stuteley net trapping this hero (`None` when free).
    pub netted: Option<usize>,
}

impl Hero {
    /// Action (animation id) hero is playing, if any.
    pub fn action(&self) -> Option<u16> {
        self.running.map(|r| r.anim)
    }
    pub fn busy(&self) -> bool {
        !self.steps.is_empty() || self.running.is_some()
    }
    /// Knocked out or dead.
    pub fn down(&self) -> bool {
        self.state.is_some_and(|s| s != NpcState::Active)
    }
    pub fn arrows(&self) -> u16 {
        self.stats
            .as_ref()
            .and_then(|s| s.slots.iter().position(|&x| x == ITEM_BOW))
            .map_or(0, |i| self.ammo[i])
    }
    /// Charges left of the heal item (its slot's ammunition; Marian 12, MerryManB 10).
    pub fn heal_charges(&self) -> u16 {
        self.item_count(ITEM_HEAL)
    }
    /// Charges left of `item` (its slot's ammunition).
    pub fn item_count(&self, item: u32) -> u16 {
        self.stats
            .as_ref()
            .and_then(|s| s.slots.iter().position(|&x| x == item))
            .map_or(0, |i| self.ammo[i])
    }
    /// Food item carried by this hero (item 14 = +80 HP, item 13 = +40 HP; case 0x2e of `0x496510`) [bin].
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

/// Item order behind an effect, re-checked when its animation starts.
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

/// Animation of an item order.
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
    /// The Game.exe trajectory (`flight.rs`); `from` / `to` are then ground points with their height.
    /// `None` (alms coins, arrows stuck in a shield): arc from `from` to `to`, in feet coordinates.
    flight: Option<flight::Flight>,
    landed: Option<u64>,
    /// Coin `+0xfc` flag (`FUN_004a06e0` / `FUN_0048e870` `0x48eb6d`): set on alms coins and on
    /// coins within 100 px of a disguised beggar so guards ignore them (`0x489b30`) [bin].
    beggar_ignored: bool,
    /// Ground position and layer of the shooter at the launch (`+0x118`, `0x47c0dc`) [bin].
    origin: ((f32, f32), u16),
}

/// Action and combat state of a scene (`Scene::actions`).
#[derive(Debug, Clone)]
pub struct Actions {
    pub heroes: HashMap<usize, Hero>,
    pub npcs: HashMap<usize, Npc>,
    events: Vec<ActionEvent>,
    projectiles: Vec<Projectile>,
    /// Hidden arrow sprites appended to `Scene::sprites` at load (the renderer sizes its tables then).
    arrow_sprites: Vec<usize>,
    /// Clock of the last `step_actions`.
    pub now: u64,
    /// Fighting profiles, `profile.cpf` section 1.
    pub swords: Vec<sword::SwordProfile>,
    pub stimuli: Stimuli,
    /// Money taken by heroes in this scene (for headless checks without a script runtime).
    pub purse: i32,
    /// `(target_sprite, amount)` thefts pending sync into `ScriptRuntime` (`usize::MAX`: money spent).
    pub stolen: Vec<(usize, i32)>,
    /// `(npc_sprite, delta)` scene-side NPC money changes (beggar alms `-10`, soldier coin pickup
    /// `+10`) pending sync into `ScriptRuntime::host.world.entities` before `sync_money_to_scene`.
    pub npc_money_deltas: Vec<(usize, i32)>,
    /// `(target_sprite, shooter_sprite)` arrow hits on `SpriteKind::Target` (`BOOM` barrels/targets),
    /// drained by the game/script bridge.
    pub target_arrow_hits: Vec<(usize, usize)>,
    /// Option A: automatically continue melee attacks on a targeted hostile enemy while in close
    /// range (`MenuSettings::auto_continue_melee`, default `true`).
    pub auto_continue_melee: bool,
    /// Campaign difficulty (`0` Easy, `1` Normal/Medium, `2` Hard; `0x55dbb0` `[+0x1c]` read by
    /// `0x438710` to scale enemy soldier stats) [bin].
    pub difficulty: u8,
    /// Per-sprite direct arrow damage from `profile.cpf` section 2 (`0x4502e0`, `+0x02`).
    ranged_damage: HashMap<usize, u16>,
    /// Per-soldier base melee skill (`profile.cpf` section 4 `+0x3e`, `vfunc +0x124` = `0x4a1cc0`).
    soldier_skills: HashMap<usize, u16>,
    /// Per-soldier base ranged skill (`profile.cpf` section 4 `+0x3c`, `vfunc +0x128` = `0x4a5ba0`).
    soldier_ranged_skills: HashMap<usize, u16>,
    /// Per-soldier base tactical/intel skill (`profile.cpf` section 4 `+0x32`, `0x438600`).
    soldier_intel_skills: HashMap<usize, u16>,
    /// Per-soldier quick-search / initiative skill (`profile.cpf` section 4 `+0x36`, checked
    /// `>= 50` by `FUN_00438cb0(10, 0)` at `0x438eb6`) [bin].
    soldier_quick_skills: HashMap<usize, u16>,
    /// Per-soldier AI role (`profile.cpf` section 4 `+0x58`: `0` = soldier, `1` = officer,
    /// `2` = knight/elite; switched in `0x43cd09`) [bin].
    soldier_ai_roles: HashMap<usize, u32>,
    /// Per-soldier flags byte (`profile.cpf` section 4 `+0x5c`: bit `0x10` selects 150 px vs
    /// 300 px seek radius in `0x43cd21..0x43cd44`) [bin].
    soldier_flags: HashMap<usize, u8>,
    /// Per-soldier curiosity (`profile.cpf` section 4 `+0x56`; `FUN_00438cb0` cases 0xd / 0xe) [bin].
    soldier_curiosity: HashMap<usize, u16>,
    /// Per-soldier unscaled base health (`profile.cpf` section 4 `+0x30`, `0x4a1d00` / `0x435ec6`).
    soldier_base_health: HashMap<usize, u16>,
    /// Per-soldier rank/tier (`profile.cpf` section 4 `+0x58`: 0 = regular guard/soldier, 1 = officer,
    /// 2 = knight/rider/boss/merryman; `FUN_005c1dd0` scales melee damage by skill only when 0) [bin].
    soldier_tier: HashMap<usize, u32>,
    /// `profile.cpf` section 2 ranged weapon profiles (`FUN_00569f40`) [bin].
    ranged_profiles: Vec<stats::RangedProfile>,
    /// Per-actor 0-based index into [`Self::ranged_profiles`] (`PC +0x44 - 1` / `soldier +0x4c - 1`) [bin].
    actor_ranged: HashMap<usize, usize>,
    /// Sprites that are enemy soldiers (`vfunc +0x130 == 1`, eligible for `0x438710` scaling).
    enemy_soldiers: std::collections::HashSet<usize>,
    /// Per-PC melee skill (`profile.cpf` section 3 `+0x38`, `vfunc +0x124` = `0x48f9b0`) [bin].
    pc_skills: HashMap<usize, u16>,
    /// Per-character endurance (`vfunc +0x12c`: PC `0x48f9d0` = section 3 `+0x3a`,
    /// soldier `0x4a1cf0` = section 4 `+0x40`; governs `/10` fatigue recovery) [bin].
    endurance: HashMap<usize, u16>,
    /// Per-character melee fatigue (`human +0x1cc`, transient): increases by `strike.fatigue_cost()`
    /// (`FUN_005c1fb0`) after normal strikes, decays by `endurance / 10` on low strikes or every 64
    /// stationary out-of-combat ticks (`FUN_00471b00`), and triggers element `0x44` / order `0x65`
    /// (`FUN_00481d40`) at `>= 100` [bin].
    melee_fatigue: HashMap<usize, u16>,
    /// Characters currently panting in order `0x65` (anim `101`, `FUN_00481d40`): maps sprite index
    /// to minimum animation end tick; drains `-5/tick` and holds until `melee_fatigue == 0` [bin].
    exhausted: HashMap<usize, u64>,
    /// Last feet and velocity (px per tick) of each hero, for the lead of arrows (transient).
    hero_track: HashMap<usize, ((f32, f32), (f32, f32))>,
    rng: u32,
    /// Thrown items, nets, wasps, ales and coins (`items.rs`).
    pub items: items::Items,
    /// Raised shields (`shield.rs`).
    pub shields: shield::Shields,
    /// NPCs that just got up from a knock-down fall: no new knock-down before this tick (transient,
    /// like `Hero::knock_grace_until`) **[inf]**.
    npc_knock_grace: HashMap<usize, u64>,
    /// Beggar disguises and listens (`disguise.rs`).
    pub disguise: disguise::Disguises,
    /// Characters with the human invulnerability byte `+0x496` set (cheat `IMMUNITY` /
    /// `HIGHLANDER`, `0x45d840`; saved by the human serializer at `0x479b84`): blows leave their
    /// health and KO meter unchanged (`0x471e54`, `0x482203`) **[bin]**.
    pub invulnerable: std::collections::BTreeSet<usize>,
    /// Per-character experience objects (actor `+0x1c4`, [`stats::Experience`]): PCs from section 3
    /// (`0x51d480`) or their campaign band member, soldiers from section 4 (`0x51d4b0`) **[bin]**.
    pub experience: HashMap<usize, stats::Experience>,
    /// Hero experience level-ups this mission (`0x49fcbb`: each scores `AddCampaignValue(2, 100)`) **[bin]**.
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

/// Tick (since the start of `g`) of its key frame, as `FUN_005b7720` triggers it: frame `unk`, tick 0;
/// `unk` 0 → (1, 0) if frame 0 lasts one tick else (0, 1); `unk` ≥ n−1 with n > 2 → the last tick of
/// frame n−2. One-frame groups shorter than two ticks have none.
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

/// Ground distance (y stretched back to ground scale).
pub fn ground_dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot((a.1 - b.1) * Y_STRETCH)
}

/// Bow range distance (`FUN_0047b8a0` `0x47b931..0x47b954`): `dy` stretched by `[0x677b68] = 1.33`
/// (the throw-range factor, [`THROW_Y_STRETCH`]), not by `1 / ISO_Y` as [`ground_dist`] [bin].
pub fn bow_dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot((a.1 - b.1) * THROW_Y_STRETCH)
}

/// Character `.rhs` stem of a hero sprite (label `"<stem> (<start name>)"`).
fn hero_stem(s: &Sprite) -> &str {
    s.label.split(" (").next().unwrap_or(&s.label)
}

/// Facing of a sprite: its mover's, else the index of its group among the groups of its animation.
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

    /// Sprites currently panting from melee exhaustion (`FUN_00481d40` / titbit type 2).
    pub fn exhausted_sprites(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self.exhausted.keys().copied().collect();
        out.sort_unstable();
        out
    }

    /// Live projectiles and pending action steps for the long-session smoke check.
    pub fn workload(&self) -> (usize, usize) {
        let steps = self.heroes.values().map(|h| h.steps.len()).sum::<usize>()
            + self.npcs.values().map(|n| n.acts.len()).sum::<usize>();
        (self.projectiles.len(), steps)
    }

    /// Drain pending `(target_sprite, shooter_sprite)` arrow hits on `SpriteKind::Target` objects.
    pub fn drain_target_arrow_hits(&mut self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.target_arrow_hits)
    }

    fn push(&mut self, e: ActionEvent) {
        self.events.push(e);
    }
    /// `rand() % 99 + 1` (an LCG stands in for the CRT rand).
    fn roll99(&mut self) -> u16 {
        self.rng = self.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.rng >> 16) & 0x7fff) as u16 % 99 + 1
    }

    /// `rand() % n` (the CRT `rand()` stand-in shared with [`Self::roll99`]).
    fn rand_mod(&mut self, n: u16) -> u16 {
        self.rng = self.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.rng >> 16) & 0x7fff) as u16 % n.max(1)
    }

    /// Add `points` to character `i`'s `skill` experience (vfunc `+0xc8`: PC `0x49fc80`, others
    /// `0x485200` → `FUN_0051d4e0`); a hero's level change counts towards the mission score
    /// (`0x49fcbb`) **[bin]**.
    pub fn add_experience(&mut self, i: usize, skill: usize, points: u32) {
        let Some(e) = self.experience.get_mut(&i) else { return };
        if e.add(skill, points) && self.heroes.contains_key(&i) {
            self.level_ups += 1;
        }
    }

    /// `rand() % 100` (0..100, e.g. catapult stone dodge `0x4baa8a`).
    fn roll100(&mut self) -> u16 {
        self.rng = self.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.rng >> 16) & 0x7fff) as u16 % 100
    }

    fn noise(&mut self, pos: (f32, f32), z: f32, kind: NoiseKind, source: usize) {
        self.noise_typed(pos, z, kind, kind.radius(), kind.game_type(), source);
    }

    /// A noise whose Game.exe type has no [`NoiseKind`] of its own (e.g. the net wriggle, type 8;
    /// the net landing, type 1): `kind` only picks the sound effect.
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

/// Section-1 record of a profile's fighting-profile number. The number is 1-based: both the PC
/// (`FUN_0048fa30`) and the soldier (`FUN_004a1e90`) set-up call `FUN_0047ab00(number - 1, ...)`, which
/// takes element `number - 1` of the profile vector (`FUN_005c1b20`).
fn sword_index(index: Option<u32>, sword_count: usize) -> Option<usize> {
    index
        .and_then(|index| usize::try_from(index).ok()?.checked_sub(1))
        .filter(|&index| index < sword_count)
}

/// Extra combat fields from `profile.cpf` not kept in [`Stats`]:
/// - section 2 (`0x569f40` / `0x56a0b4`, 81-byte ranged profiles): direct arrow damage (`+0x02`, `0x4502e0`),
/// - section 3 (PCs): melee skill (`+0x38`, `vfunc +0x124` = `0x48f9b0`), endurance (`+0x3a`,
///   `vfunc +0x12c` = `0x48f9d0`), and 1-based ranged profile index (`+0x44`),
/// - section 4 (Soldiers): melee skill (`+0x3e`, `vfunc +0x124` = `0x4a1cc0`), endurance (`+0x40`,
///   `vfunc +0x12c` = `0x4a1cf0`), and 1-based ranged profile index (`+0x4c`).
#[derive(Default)]
struct ProfileCombatExtras {
    ranged_direct: Vec<u16>,
    pc_ranged: Vec<(String, u32)>,
    pc_skill: Vec<(String, u16)>,
    pc_endurance: Vec<(String, u16)>,
    soldier_intel: Vec<u16>,
    soldier_quick_skill: Vec<u16>,
    soldier_ranged_skill: Vec<u16>,
    soldier_skill: Vec<u16>,
    soldier_endurance: Vec<u16>,
    soldier_ai_role: Vec<u32>,
    soldier_flags: Vec<u8>,
    soldier_curiosity: Vec<u16>,
    soldier_ranged: Vec<u32>,
}

fn parse_profile_combat_extras(d: &[u8]) -> anyhow::Result<ProfileCombatExtras> {
    let mut r = crate::formats::reader::Reader::new(d);
    let n1 = r.u32()? as usize;
    r.skip(n1 * 348)?;
    let n2 = r.u32()? as usize;
    let mut ranged_direct = Vec::with_capacity(n2);
    for _ in 0..n2 {
        r.skip(0x26)?; // +0x00 range (u16) + 6×3 hit-chance u16s (`FUN_00569f40` `0x56a058..0x56a0b4`)
        let direct = r.u16()?; // file +0x26 -> memory [rec+0x02] (`0x4502e0` when is_arc == 0)
        r.skip(81 - 0x28)?; // remainder of 81-byte record
        ranged_direct.push(direct);
    }
    let n3 = r.u32()? as usize;
    let mut pc_ranged = Vec::with_capacity(n3);
    let mut pc_skill = Vec::with_capacity(n3);
    let mut pc_endurance = Vec::with_capacity(n3);
    for _ in 0..n3 {
        let rhs = r.str16()?;
        r.str16()?;
        r.str16()?;
        r.skip(1 + 1 + 2)?; // +0x34, +0x35, +0x36 (ranged skill)
        let skill = r.u16()?; // +0x38 (vfunc +0x124 = 0x48f9b0)
        let endurance = r.u16()?; // +0x3a (vfunc +0x12c = 0x48f9d0)
        r.skip(4 + 4)?; // class code, sword +0x40
        let ranged = r.u32()?; // +0x44 (1-based index into section 2)
        r.skip(3 * (4 + 2) + 4 * 4 + 1 + 17 + 8 + 2 + 4 + 4 + 2 + 2)?;
        pc_skill.push((rhs.clone(), skill));
        pc_endurance.push((rhs.clone(), endurance));
        pc_ranged.push((rhs, ranged));
    }
    let n4 = r.u32()? as usize;
    let mut soldier_intel = Vec::with_capacity(n4);
    let mut soldier_quick_skill = Vec::with_capacity(n4);
    let mut soldier_ranged_skill = Vec::with_capacity(n4);
    let mut soldier_skill = Vec::with_capacity(n4);
    let mut soldier_endurance = Vec::with_capacity(n4);
    let mut soldier_ai_role = Vec::with_capacity(n4);
    let mut soldier_flags = Vec::with_capacity(n4);
    let mut soldier_curiosity = Vec::with_capacity(n4);
    let mut soldier_ranged = Vec::with_capacity(n4);
    for _ in 0..n4 {
        r.str16()?;
        r.str16()?;
        r.str16()?;
        r.skip(2)?; // health +0x30
        let intel = r.u16()?; // +0x32 (0x438600)
        r.skip(2)?; // +0x34
        let quick_skill = r.u16()?; // +0x36 (`FUN_00438cb0(10, 0)` `0x438eb6`)
        r.skip(2 + 1)?; // +0x38, +0x3a
        let ranged_skill = r.u16()?; // +0x3c (vfunc +0x128 = 0x4a5ba0)
        let skill = r.u16()?; // +0x3e (vfunc +0x124 = 0x4a1cc0)
        let endurance = r.u16()?; // +0x40 (vfunc +0x12c = 0x4a1cf0)
        let ai_role = r.u32()?; // +0x58 (`0x43cd09`: 0 soldier, 1 officer, 2 knight)
        r.skip(4)?; // class code +0x44
        r.skip(2)?; // wasp_stings +0x42
        let flags = r.u8()?; // +0x5c (bit 0x10 = 150 px seek radius `0x43cd21`)
        r.skip(2 + 2 + 2)?; // +0x54, +0x52, +0x50
        let curiosity = r.u16()?; // +0x56 (`FUN_00438cb0` cases 0xd / 0xe)
        r.skip(4)?; // sword +0x48
        let ranged = r.u32()?; // +0x4c (1-based index into section 2)
        r.skip(1 + 17 + 8 + 2 + 4 + 4)?;
        soldier_intel.push(intel);
        soldier_quick_skill.push(quick_skill);
        soldier_ranged_skill.push(ranged_skill);
        soldier_skill.push(skill);
        soldier_endurance.push(endurance);
        soldier_ai_role.push(ai_role);
        soldier_flags.push(flags);
        soldier_curiosity.push(curiosity);
        soldier_ranged.push(ranged);
    }
    Ok(ProfileCombatExtras {
        ranged_direct,
        pc_ranged,
        pc_skill,
        pc_endurance,
        soldier_intel,
        soldier_quick_skill,
        soldier_ranged_skill,
        soldier_skill,
        soldier_endurance,
        soldier_ai_role,
        soldier_flags,
        soldier_curiosity,
        soldier_ranged,
    })
}

/// Set up action state for a freshly loaded scene: NPC health from profile.cpf, hero slots and ammo,
/// and a pool of hidden arrow sprites. Called at the end of `Scene::load`.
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
    let extras = profile_bytes
        .as_deref()
        .ok()
        .and_then(|d| parse_profile_combat_extras(d).ok())
        .unwrap_or_default();
    let ranged_dmg = |idx: Option<u32>| -> Option<u16> {
        let k = usize::try_from(idx?).ok()?.checked_sub(1)?;
        extras.ranged_direct.get(k).copied().filter(|&d| d > 0)
    };
    let pc_ranged_dmg = |rhs: &str| -> Option<u16> {
        let idx = extras
            .pc_ranged
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(rhs))
            .map(|&(_, idx)| idx);
        ranged_dmg(idx)
    };
    let pc_skill_of = |rhs: &str| -> Option<u16> {
        extras
            .pc_skill
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(rhs))
            .map(|&(_, v)| v)
    };
    let pc_endurance_of = |rhs: &str| -> Option<u16> {
        extras
            .pc_endurance
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(rhs))
            .map(|&(_, v)| v)
    };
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
                if let Some(dmg) = pc_ranged_dmg(stem) {
                    a.ranged_damage.insert(i, dmg);
                }
                if let Some(ridx) = st
                    .as_ref()
                    .and_then(|p| p.ranged.checked_sub(1))
                    .map(|k| k as usize)
                    .filter(|&k| k < a.ranged_profiles.len())
                {
                    a.actor_ranged.insert(i, ridx);
                }
                if let Some(skill) = pc_skill_of(stem) {
                    a.pc_skills.insert(i, skill);
                }
                if let Some(end) = pc_endurance_of(stem) {
                    a.endurance.insert(i, end);
                }
                if let Some(p) = st.as_ref() {
                    a.pc_ranged_skills.insert(i, p.ranged_skill);
                    // `0x51d480`: combat = `+0x38`, archery = `+0x36` [bin].
                    a.experience
                        .insert(i, stats::Experience::new(i32::from(p.melee_skill), i32::from(p.ranged_skill)));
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
                if let Some(x) = actor {
                    if x.kind == ActorKind::Soldier
                        && let Some(idx) = x.type_idx.and_then(|v| usize::try_from(v).ok())
                    {
                        if !x.ally {
                            a.enemy_soldiers.insert(i);
                        }
                        if let Some(&intel) = extras.soldier_intel.get(idx) {
                            a.soldier_intel_skills.insert(i, intel);
                        }
                        if let Some(&qs) = extras.soldier_quick_skill.get(idx) {
                            a.soldier_quick_skills.insert(i, qs);
                        }
                        if let Some(&role) = extras.soldier_ai_role.get(idx) {
                            a.soldier_ai_roles.insert(i, role);
                        }
                        if let Some(&fl) = extras.soldier_flags.get(idx) {
                            a.soldier_flags.insert(i, fl);
                        }
                        if let Some(&c) = extras.soldier_curiosity.get(idx) {
                            a.soldier_curiosity.insert(i, c);
                        }
                        if let Some(&rskill) = extras.soldier_ranged_skill.get(idx) {
                            a.soldier_ranged_skills.insert(i, rskill);
                        }
                        if let Some(&skill) = extras.soldier_skill.get(idx) {
                            a.soldier_skills.insert(i, skill);
                        }
                        // `0x4a20d9` → `0x51d4b0`: combat = `+0x3e`, archery = `+0x3c` [bin].
                        if let (Some(&c), Some(&r)) =
                            (extras.soldier_skill.get(idx), extras.soldier_ranged_skill.get(idx))
                        {
                            a.experience.insert(i, stats::Experience::new(i32::from(c), i32::from(r)));
                        }
                        if let Some(&end) = extras.soldier_endurance.get(idx) {
                            a.endurance.insert(i, end);
                        }
                        if let Some(dmg) = ranged_dmg(extras.soldier_ranged.get(idx).copied()) {
                            a.ranged_damage.insert(i, dmg);
                        }
                        if let Some(ridx) = stats
                            .soldier_ranged
                            .get(idx)
                            .and_then(|&r| r.checked_sub(1))
                            .map(|k| k as usize)
                            .filter(|&k| k < a.ranged_profiles.len())
                        {
                            a.actor_ranged.insert(i, ridx);
                        }
                        if let Some(&tier) = stats.soldier_tier.get(idx) {
                            a.soldier_tier.insert(i, tier);
                        }
                    } else if x.kind == ActorKind::Pc {
                        if let Some(dmg) = x.rhs.as_deref().and_then(&pc_ranged_dmg) {
                            a.ranged_damage.insert(i, dmg);
                        }
                        if let Some(ridx) = x
                            .rhs
                            .as_deref()
                            .and_then(|r| stats.pc(r))
                            .and_then(|p| p.ranged.checked_sub(1))
                            .map(|k| k as usize)
                            .filter(|&k| k < a.ranged_profiles.len())
                        {
                            a.actor_ranged.insert(i, ridx);
                        }
                        if let Some(skill) = x.rhs.as_deref().and_then(&pc_skill_of) {
                            a.pc_skills.insert(i, skill);
                        }
                        if let Some(p) = x.rhs.as_deref().and_then(|r| stats.pc(r)) {
                            a.pc_ranged_skills.insert(i, p.ranged_skill);
                            a.experience.insert(
                                i,
                                stats::Experience::new(i32::from(p.melee_skill), i32::from(p.ranged_skill)),
                            );
                        }
                        if let Some(end) = x.rhs.as_deref().and_then(&pc_endurance_of) {
                            a.endurance.insert(i, end);
                        }
                    }
                }
                let health = match actor {
                    Some(x) if x.kind == ActorKind::Soldier => {
                        let base = x
                            .type_idx
                            .and_then(|idx| stats.soldier(idx))
                            .unwrap_or(DEFAULT_HEALTH);
                        a.soldier_base_health.insert(i, base);
                        base
                    }
                    Some(x) if x.kind == ActorKind::Pc => HERO_HEALTH,
                    _ => DEFAULT_HEALTH,
                };
                let sword = match actor {
                    Some(x) if x.kind == ActorKind::Soldier => {
                        sword_idx(x.type_idx.and_then(|idx| stats.soldier_sword(idx)))
                    }
                    Some(x) if x.kind == ActorKind::Pc => {
                        sword_idx(x.rhs.as_deref().and_then(|r| stats.pc(r)).map(|p| p.sword))
                    }
                    _ => None,
                };
                let ko_period = match actor {
                    Some(x) if x.kind == ActorKind::Soldier => x
                        .type_idx
                        .and_then(|idx| stats.soldier_ko_period(idx))
                        .unwrap_or(DEFAULT_KO_PERIOD),
                    Some(x) if x.kind == ActorKind::Pc => x
                        .rhs
                        .as_deref()
                        .and_then(|r| stats.pc(r))
                        .map_or(PC_KO_PERIOD, |p| p.ko_period),
                    _ => DEFAULT_KO_PERIOD,
                };
                let ko_scale = match actor {
                    Some(x) if x.kind == ActorKind::Soldier => health.max(1),
                    Some(x) if x.kind == ActorKind::Pc => HERO_HEALTH,
                    _ => DEFAULT_KO_SCALE,
                };
                let (wasp_stings, ale_drunk, flags) = match actor {
                    Some(x) if x.kind == ActorKind::Soldier => (
                        x.type_idx
                            .and_then(|idx| stats.soldier_wasp_stings(idx))
                            .unwrap_or(items::STING_FLAILS as u16),
                        x.type_idx
                            .and_then(|idx| stats.soldier_ale_drunk(idx))
                            .unwrap_or(items::ALE_DRUNK as u16),
                        x.type_idx
                            .and_then(|idx| stats.soldier_flags(idx))
                            .unwrap_or(0),
                    ),
                    _ => (items::STING_FLAILS as u16, items::ALE_DRUNK as u16, 0),
                };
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
                // Last in depth order while unused, so `sprites` stays sorted after load.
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
    // An NPC whose soldier profile carries a ranged record (`profile.cpf` section 4 → section 2,
    // `FUN_00450040`, 0 = none) is a bowman: it fights with its bow, as archers and crossbowmen do.
    // Matched on the NPC's own actor (`Npc::actor`), not by position. This adds `MerryManBow`
    // (record 1, 250 px) — Debut's freed hidden archers, Tac21's allies — which the rhs-name rule
    // (archer / crossbow) left standing idle on post **[inf: Game.exe's bowman test is the ranged
    // weapon; every Archer*/Crossbowman* type has a record, no melee type does]**.
    for n in &mut scene.ai.npcs {
        let Some(x) = scene.actors.get(n.actor) else { continue };
        if x.kind == ActorKind::Soldier
            && x.type_idx.and_then(|t| stats.soldier_ranged.get(usize::try_from(t).ok()?)).is_some_and(|&r| r > 0)
        {
            n.ranged = true;
        }
    }
}

impl Scene {
    /// Feet of sprite `i` at the current action clock (walkers: their patrol position).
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

    /// Combat state of NPC sprite `i` (`None` for heroes, props and unknown indices).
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

    /// Take the queued action events (oldest first).
    pub fn drain_action_events(&mut self) -> Vec<ActionEvent> {
        std::mem::take(&mut self.actions.events)
    }

    /// Front-most NPC (including bodies) whose rendered frame covers map point `p`.
    pub fn npc_at(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        let i = self.character_at(p, tick)?;
        self.actions.npcs.contains_key(&i).then_some(i)
    }

    /// Maximum throw distance for a thrown-item order (`FUN_004a16c0` jump table `0x4a1894`):
    /// catapult stone (6) = 230.6, apple (4) / purse (7) / net (9) / wasps' nest (11) = 345.9 [bin].
    pub fn throw_range(order: Order) -> Option<f32> {
        match order {
            Order::Catapult => Some(CATAPULT_RANGE),
            Order::ThrowApple | Order::ThrowPurse | Order::ThrowNet | Order::ThrowWasps => {
                Some(THROW_RANGE)
            }
            _ => None,
        }
    }

    /// True if `to` (or `target`) is within the maximum throw distance of `order` from hero `h`
    /// (`FUN_004a16c0` at `0x4a16c0..0x4a1890`, gating click flag `[+0x471a]` in `0x4dd91d..0x4dddd6`
    /// and PC order validation `0x49cb1c..0x49ce85`):
    /// - `dy` is stretched by `1.33` (`[0x677b68]`);
    /// - downhill (`hero_z > target_z`): `dx² + (dy·1.33)² < (max_range + dz·tan(0.1))²`;
    /// - level / uphill (`hero_z <= target_z`): `dx² + (dy·1.33)² + dz² < max_range²` [bin].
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

    /// Whether `h` is on a ladder or a climbing wall (area bit 9, `+0xf0` 2 / 3; stairs are allowed):
    /// neither bow nor throws there (`FUN_004dd410`, `FUN_004df070`) [bin].
    fn on_ladder(&self, h: usize) -> bool {
        self.sprites[h].motion.as_deref().is_some_and(|m| {
            m.climb.shaft.is_some_and(|s| matches!(s.kind, 2 | 3))
                || m.climb.transit.as_ref().is_some_and(|t| matches!(t.kind, crate::nav::LinkKind::Lift { kind: 2 | 3 }))
        })
    }

    /// Whether hero `h` can throw `order` (purse, net, wasps' nest) at map point `at`: the green
    /// cursor of `FUN_004dd410`, without which the click does nothing [bin]. A wall in the way refuses
    /// no nest or net, the missile meets it. Purse and net need a walk area under the cursor that is no
    /// door, ladder or climbing wall; a purse must also come to rest on a walk area ([`Self::purse_lands`]).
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

    /// `target_flags` bit of the `BOOM` targets the armed `order` can be aimed at (`FUN_004baea0`
    /// masks 1 / 0x20 / 0x40) [bin].
    pub fn aim_flag(order: Order) -> Option<u32> {
        match order {
            Order::Shoot => Some(crate::world::TARGET_FLAG_ARROW),
            Order::Catapult => Some(crate::world::TARGET_FLAG_STONE),
            Order::ThrowApple => Some(crate::world::TARGET_FLAG_APPLE),
            _ => None,
        }
    }

    /// `BOOM` target (`targets` index) under map point `p` that the armed `order` can be aimed at.
    pub fn aim_target_at(&self, order: Order, p: (f32, f32), tick: u64) -> Option<usize> {
        let flag = Self::aim_flag(order)?;
        let t = self.target_at_tick(p, tick)?;
        (self.world.targets.targets[t].flags & flag != 0).then_some(t)
    }

    /// Whether hero `h` can shoot / throw `order` at `BOOM` target sprite `target` now.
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

    /// Order hero `h` to shoot / throw `order` at `BOOM` target sprite `target` from where they stand.
    pub fn order_aim_target(&mut self, h: usize, order: Order, target: usize) -> Result<(), &'static str> {
        if order == Order::Shoot {
            return self.order_shoot_target(h, target);
        }
        self.can_aim_target(h, order, target)?;
        let kind = if order == Order::Catapult { Missile::Stone } else { Missile::Apple };
        self.throw_steps(h, order, Some(target), Effect::Throw { kind, target, at: (0, 0) });
        Ok(())
    }

    /// Stand up if need be and play the throw of `order`.
    fn throw_steps(&mut self, h: usize, order: Order, face: Option<usize>, effect: Effect) {
        let mut steps = VecDeque::new();
        if self.crouched(h) {
            steps.push_back(Step::Play { anim: ids::STAND_UP, face: None, effect: Effect::None });
            steps.push_back(Step::SetCrouched(false));
        }
        steps.push_back(Step::Play { anim: item_anim(order), face, effect });
        self.start_steps(h, steps);
    }

    /// Validator of the knock-out punch (order 0x56) and the strangle (0x73, `strangle`) on a
    /// standing character (`0x49c680`) [bin]: an enemy, neither a rider nor in full armour. Nothing
    /// asks for an approach from behind. Civilians on the sheriff's side can be punched, not strangled;
    /// those on the heroes' side neither (`0x47ac90`: the target's side must be 1) [bin].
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

    /// Hero `h` when neither down nor trapped in a net.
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

    /// Whether hero `h` has the item of `order`, a charge left and free hands. Throws are refused in a
    /// building and on ladders and walls like the bow (`FUN_004dd410`, area bits 13 and 9) [bin].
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
        // The whistle and the strangle have no ammunition (their slot counts are 0) and their key
        // frames use none [bin].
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

    /// Whether hero `h` could carry out `order` on `target` now (ignores distance).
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
                // Order 0x69 (`FUN_0047ac90`): nobody eats at full health [bin].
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
            // Net and wasps go through the ground checks; the rest have their own (`0x49c680` [bin]).
            match order {
                // 0x73: not a civilian, a rider (`vfunc 0xf4`) or a boss in full armour (`0xf8`).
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
            // Order 0x57 (`FUN_0047ac90`): a living character below 100 health; the key frame heals
            // a target whose `type & 0xf == 0xc` (0x497e83), a PC [bin].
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
        // The bow click `FUN_004df070` returns at once when the shooter's area has bit 13 (a
        // building) [bin].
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
                // Hit-test gates `0x48af40` case 3 (`0x48b2a3..0x48b32a`) and QuickAction mode
                // 0x10 (`0x483160`, `0x4833ba..0x48341a`): tying excludes riders (`vfunc +0xf4`),
                // bosses in full armour (`vfunc +0xf8`) and forest friendlies on foot
                // (`FUN_0048efa0`: side 0, `[level+0x4aa8] != 0`, not a rider) [bin]. `0x48be40`
                // (`0x48c225`) and `0x49cf79` rely on those hit-test gates and only re-check KO,
                // posture 3 and skill 27.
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
                // `0x483160` case 3 (`0x4834bc`) and mode 0x10 (`0x48325e`) exclude riders;
                // `0x4a4c4f` rejects non-Robin clicks on armoured bosses with element 0x52 [bin].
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
                // Order 0x32 (`0x49c680`): only Robin (`PC +0x5f5`, set for the profiles "RobinHood"
                // and "RobinTown" in `0x48f280`) may duel a boss in full armour [bin].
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
                // `0x48af40` case 3 (`0x48b217..0x48b239`) and `0x4a4c4f`: only Robin can loot
                // an armoured boss [bin].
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

    /// True if NPC `i` is alerted (AI state `SEEKING` or higher).
    pub fn npc_alerted(&self, i: usize) -> bool {
        self.ai
            .npc_of(i)
            .is_some_and(|k| self.ai.npcs[k].main >= crate::ai::main_state::SEEKING)
    }

    /// Current difficulty level (`0` Easy, `1` Normal/Medium, `2` Hard; `0x438710`).
    pub fn difficulty(&self) -> u8 {
        self.actions.difficulty
    }

    /// Set campaign difficulty (`0` Easy, `1` Normal/Medium, `2` Hard) and rescale non-armoured
    /// enemy soldiers' health (`0x435ec6` / `0x4a1d00`: `0x438710(base, 0.5, 1.5, 10000)`; skips
    /// armoured VIPs per `0x435e92` and allied soldiers per `0x438721`) [bin].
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

    /// Melee skill (`profile.cpf` section 4 `+0x3e`, `vfunc +0x124` = `0x4a1cc0` → `0x438710`
    /// `×0.5 / ×1.0 / ×2.0` capped at 100 for enemy soldiers) of soldier sprite `i`.
    /// Defaults to `100` when profile data is absent so standalone tests remain unconstrained.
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

    /// Ranged weapon profile (`profile.cpf` section 2, `FUN_00569f40`) of sprite `i`, if any [bin].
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

    /// Bow range of `i` against sprite `target`. `FUN_0047b760` [bin]: a non-human target (a `BOOM`
    /// target, `type & 7 != 4`) is checked by `FUN_0047b8a0` with its third argument = the level's
    /// SPOK forest byte `[level+0x4aa8]`, which doubles the profile range (`fVar7 + fVar7`) and
    /// skips the line-of-sight test (`FUN_004eff80`); humans always use the plain range. So in the
    /// forest (Debut's net/cage targets) Robin shoots targets from 800 px, in town from 400.
    pub fn shoot_range_at(&self, i: usize, target: usize) -> f32 {
        let range = self.shoot_range_of(i);
        let boom = self.sprites.get(target).is_some_and(|s| s.kind == SpriteKind::Target);
        if boom && self.level.forest { range * 2.0 } else { range }
    }

    /// True when shooter `h` stands within bow range of `target`, as `FUN_0047b8a0` measures it
    /// [bin]: the ground vector between the two aim points ([`Self::arrow_aim`]), its y stretched by
    /// `[0x677b68] = 1.33` ([`bow_dist`]), in range while `|v| < range` ([`Self::shoot_range_at`]),
    /// plus `tan(0.3) · Δz` when the shooter's point is `Δz` higher (`[0x677b60]`; doubled with the
    /// range in the forest). A `BOOM` target is measured to its own point, at its height.
    pub fn target_in_bow_range(&self, h: usize, target: usize) -> bool {
        let (a, b) = (self.arrow_aim(h), self.range_point(target));
        let range = self.shoot_range_at(h, target);
        let bonus = BOW_DOWNHILL_SLOPE.tan() * (a.2 - b.2).max(0.0) * range / self.shoot_range_of(h).max(1.0);
        bow_dist((a.0, a.1), (b.0, b.1)) < range + bonus
    }

    /// Melee skill (`vfunc +0x124`: PC `0x48f9b0` = section 3 `+0x38`, soldier `0x4a1cc0` =
    /// difficulty-scaled section 4 `+0x3e` via `0x438710`: `×0.5` Easy / `×1.0` Normal / `×2.0`
    /// Hard capped at 100 for enemy soldiers) of any fighter sprite `i`, used by `FUN_0047ebc0`
    /// (`+0x28a` turn hand-over) [bin].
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

    /// Ranged skill (`vfunc +0x128`): PC `0x48f9c0` = section 3 `+0x36` (static; training does not
    /// change it); soldier `0x4a5ba0` = section 4 `+0x3c` scaled by `0x438710`
    /// `×0.5 / ×1.0 / ×2.0` capped at 100 for enemy soldiers, then `floor(skill * (1 - 0.01 * drunk))`
    /// when drunk > 0) [bin].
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

    /// Tactical/intel skill (`0x438600`: section 4 `+0x32` scaled by `0x438710`
    /// `×0.5 / ×1.0 / ×2.0` capped at 100 for enemy soldiers) [bin].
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

    /// Quick-search / initiative stat (`profile.cpf` section 4 `+0x36`, checked `>= 50` by
    /// `FUN_00438cb0(10, 0)` at `0x438eb6` to pass flag `0x08` in `0x43ccc0`) [bin].
    pub fn soldier_quick_skill(&self, i: usize) -> u16 {
        self.actions.soldier_quick_skills.get(&i).copied().unwrap_or(0)
    }

    /// Soldier AI role (`profile.cpf` section 4 `+0x58`: `0` = soldier, `1` = officer,
    /// `2` = knight/elite; `0x43cd09`) [bin].
    pub fn soldier_ai_role(&self, i: usize) -> u32 {
        self.actions.soldier_ai_roles.get(&i).copied().unwrap_or(0)
    }

    /// Curiosity (`profile.cpf` section 4 `+0x56`): 0 = a whistle only turns his head, >= 2 = he
    /// searches `(v - 2) * 400 / 98` px around it (`FUN_00438cb0` cases 0xd / 0xe) [bin].
    pub fn soldier_curiosity(&self, i: usize) -> u16 {
        self.actions.soldier_curiosity.get(&i).copied().unwrap_or(0)
    }

    /// Soldier who does not leave his post for a noise (profile `+0x5c` bit `0x10`;
    /// `FUN_00438cb0` cases 0, 3, 4) [bin].
    pub fn soldier_keeps_post(&self, i: usize) -> bool {
        self.actions.soldier_flags.get(&i).is_some_and(|&fl| fl & 0x10 != 0)
    }

    /// Seek search radius from soldier profile `+0x5c` bit `0x10`: `150.0` when set, else `300.0`
    /// (`0x43cd21..0x43cd44`, `0x43ce1a..0x43ce31`) [bin].
    pub fn soldier_search_radius(&self, i: usize) -> f32 {
        if self.actions.soldier_flags.get(&i).is_some_and(|&fl| fl & 0x10 != 0) {
            150.0
        } else {
            300.0
        }
    }

    /// Difficulty-scaled max health (`0x4a1d00`: section 4 `+0x30` via `0x438710`
    /// `×0.5 / ×1.0 / ×1.5` capped at 10000 for non-armoured enemy soldiers) [bin].
    pub fn soldier_max_health(&self, i: usize) -> u16 {
        let Some(&base) = self.actions.soldier_base_health.get(&i) else {
            return self.actions.npcs.get(&i).map_or(DEFAULT_HEALTH, |n| n.max_health);
        };
        let armoured = self.actions.npcs.get(&i).is_some_and(|n| n.armoured);
        if self.actions.enemy_soldiers.contains(&i) && !armoured {
            sword::scale_by_difficulty(base, self.actions.difficulty, 0.5, 1.5, 10_000)
        } else {
            base
        }
    }

    /// Endurance (`vfunc +0x12c`: PC `0x48f9d0` = section 3 `+0x3a`, soldier `0x4a1cf0` = section 4
    /// `+0x40`) of sprite `i`; fatigue recovers by `endurance / 10` (`FUN_00471b00`, `0x476bb5`) [bin].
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

    /// True while sprite `i` is panting from melee exhaustion (`+0x1cc >= 100` -> element `0x44` ->
    /// order `0x65` / anim `101`, `FUN_00481d40`) [bin].
    pub fn is_exhausted(&self, i: usize) -> bool {
        self.actions.exhausted.contains_key(&i)
    }

    /// Update melee fatigue (`human +0x1cc`) when strike `slot` finishes:
    /// - low strikes (`0xc`/`0xd`, `FUN_00475bd0` case `0xb` `0x476bb5..0x476c1f`) recover
    ///   `endurance / 10` (`vfunc +0x12c`);
    /// - normal strikes (`0..=8`, `FUN_00475bd0` case `0xd` `0x476f71..0x476f7d`) add
    ///   `RHSword::fatigue_cost(slot)` (`FUN_005c1fb0`, strike `+0x3a`) and trigger exhaustion
    ///   (element `0x44` -> order `0x65` / anim `101`, `FUN_00481d40`) once `>= 100` [bin].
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
        // `FUN_00481d40` (`0x481df4..0x481e2e`): notify opposing soldiers via `EVENT-ADVERSARY-WEAK` (0x38).
        self.actions.stimuli.exhausted.push(i);
        let tick = self.actions.now;
        self.actions.push(ActionEvent::Exhausted { tick, sprite: i });
    }

    /// Advance melee fatigue (`human +0x1cc`) for all heroes and NPCs each tick:
    /// - Exhausted fighters (`order 0x65`, `FUN_00481d40` `0x481e59..0x481ea4`) drain `-5/tick`
    ///   and hold until `fatigue == 0` and the animation completes;
    /// - Stationary out-of-combat fighters (`FUN_00471b00` `0x471b63..0x471bf2`) recover
    ///   `endurance / 10` every 64 ticks (`((id & 0x1f) ^ tick) & 0x3f == 0`) [bin].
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
        // Stationary out-of-combat recovery (`FUN_00471b00` `0x471b63..0x471bf2`):
        // every 64 ticks (`((id & 0x1f) ^ tick) & 0x3f == 0`), subtract `endurance / 10`.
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

    /// Civilian on the sheriff's side (tax collectors, the rich; profile `+0x34` = 0): he betrays the
    /// heroes to the soldiers ([`crate::ai::informer`]). Not a fighter, so not [`Self::is_hostile_npc`].
    pub fn is_sheriff_civilian(&self, v: usize) -> bool {
        self.ai.npc_of(v).is_some_and(|k| self.ai.is_informer(self, k))
    }

    /// True if sprite `v` is a hostile NPC (enemy guard/soldier; false for civilians, allies, and heroes).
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

    /// Drain pending `(target_sprite, shooter_sprite)` arrow hits on `SpriteKind::Target` (`BOOM`) objects.
    pub fn drain_target_arrow_hits(&mut self) -> Vec<(usize, usize)> {
        self.actions.drain_target_arrow_hits()
    }

    /// True if sprite `target` is a visible, shootable `SpriteKind::Target` (`BOOM` barrel/target),
    /// excluding hidden arrow sprites from the projectile pool.
    fn is_shootable_target(&self, target: usize) -> bool {
        self.sprites
            .get(target)
            .is_some_and(|s| !s.hidden && s.kind == SpriteKind::Target)
            && !self.actions.arrow_sprites.contains(&target)
    }

    /// Whether hero `h` can shoot `BOOM` target sprite `target` now. Out of bow range is a refusal,
    /// not a walk: the bow click `FUN_004df070` posts the shot (element 0x23) only when
    /// `FUN_0047b760` returns 0, and the bow cursor `FUN_004dd410` shows `CUR 0x113` (the red
    /// target, same art as `0x35`) when it returns 2 = out of range [bin].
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

    /// Order hero `h` to shoot a `SpriteKind::Target` (`BOOM` barrel/target) with their bow, from
    /// where they stand ([`Self::can_shoot_target`]: out of range is refused, no walk-up).
    pub fn order_shoot_target(&mut self, h: usize, target: usize) -> Result<(), &'static str> {
        self.can_shoot_target(h, target)?;
        let crouched = self.crouched(h);
        let mut steps = VecDeque::new();
        if crouched {
            steps.push_back(Step::Play {
                anim: ids::STAND_UP,
                face: None,
                effect: Effect::None,
            });
            steps.push_back(Step::SetCrouched(false));
        }
        steps.push_back(Step::Play {
            anim: ids::BOW_DRAW,
            face: Some(target),
            effect: Effect::None,
        });
        steps.push_back(Step::Play {
            anim: ids::BOW_SHOOT,
            face: Some(target),
            effect: Effect::Shoot(target),
        });
        steps.push_back(Step::Play {
            anim: ids::BOW_PUT_AWAY,
            face: Some(target),
            effect: Effect::None,
        });
        self.start_steps(h, steps);
        Ok(())
    }

    /// Strike slots hero / NPC `i` can deliver: an animation for it and some damage or KO points.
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

    /// Strike slots NPC / hero `i` can deliver at `target`.
    ///
    /// The game's attack choice does not look at the target's crouch: `FUN_00485240(0)` (the stance turn
    /// `FUN_0047dc00`, and `FUN_0043db20` when the opponent's posture `+0x144` is 7..11) scores every
    /// usable slot by expected damage (`FUN_00485590`) [bin]. Each stance turn also posts a low strike
    /// (element 0x37 / 0x38 → 60 / 59) [bin]. So against a crouched target the usable strikes and the
    /// low strikes (when `i` has 59 / 60) are offered. Only the low strikes connect on a crouched victim
    /// (without effect), and the [`sword::knocks_down`] sweeps floor it (`FUN_00483d90`) [bin].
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

    /// Fighting profile of hero or NPC sprite `i`.
    pub fn sword_of(&self, i: usize) -> Option<&sword::SwordProfile> {
        let k = match self.actions.heroes.get(&i) {
            Some(h) => h.sword,
            None => self.actions.npcs.get(&i).and_then(|n| n.sword),
        }?;
        self.actions.swords.get(k)
    }

    /// Queue `order` on `target` for hero `h` (walks there first). Replaces what `h` was doing.
    pub fn order_action(
        &mut self,
        h: usize,
        order: Order,
        target: usize,
    ) -> Result<(), &'static str> {
        if order == Order::Shield {
            return self.order_shield(h, None, (target != h).then_some(target));
        }
        if order == Order::LegUp {
            return self.order_legup(h);
        }
        if order == Order::Disguise {
            return self.order_disguise(h);
        }
        if order == Order::Spy {
            return self.order_spy(h);
        }
        self.can_order(h, order, target)?;
        let crouched = self.crouched(h);
        let mut steps = VecDeque::new();
        let stand = |steps: &mut VecDeque<Step>| {
            if crouched {
                steps.push_back(Step::Play {
                    anim: ids::STAND_UP,
                    face: None,
                    effect: Effect::None,
                });
                steps.push_back(Step::SetCrouched(false));
            }
        };
        // A crouched hero sneaks up to his target and gets up only there: `FUN_004a0020` walks with
        // order 0x10 in posture 10, 6 otherwise [bin].
        match order {
            Order::Punch => {
                steps.push_back(Step::Approach {
                    target,
                    reach: PUNCH_REACH,
                });
                stand(&mut steps);
                steps.push_back(Step::Play {
                    anim: ids::PUNCH,
                    face: Some(target),
                    effect: Effect::Punch(target),
                });
            }
            Order::Shoot => {
                // Out of bow range (the `FUN_0047b760` test, [`Self::target_in_bow_range`]):
                // walk up first **[eng]** (Game.exe refuses the shot); `shoot_walk_stop` previews it.
                stand(&mut steps);
                if !self.target_in_bow_range(h, target) {
                    steps.push_back(Step::Approach {
                        target,
                        reach: self.shoot_range_at(h, target),
                    });
                }
                steps.push_back(Step::Play {
                    anim: ids::BOW_DRAW,
                    face: Some(target),
                    effect: Effect::None,
                });
                steps.push_back(Step::Play {
                    anim: ids::BOW_SHOOT,
                    face: Some(target),
                    effect: Effect::Shoot(target),
                });
                steps.push_back(Step::Play {
                    anim: ids::BOW_PUT_AWAY,
                    face: Some(target),
                    effect: Effect::None,
                });
            }
            Order::Tie => {
                steps.push_back(Step::Approach {
                    target,
                    reach: self.tie_reach(h),
                });
                stand(&mut steps);
                steps.push_back(Step::Play {
                    anim: ids::TIE_UP,
                    face: Some(target),
                    effect: Effect::Tie(target),
                });
            }
            Order::Finish => {
                steps.push_back(Step::Approach {
                    target,
                    reach: FINISH_REACH,
                });
                stand(&mut steps);
                steps.push_back(Step::Play {
                    anim: ids::FINISH_OFF,
                    face: Some(target),
                    effect: Effect::Finish(target),
                });
            }
            Order::Carry => {
                steps.push_back(Step::Approach {
                    target,
                    reach: BODY_REACH,
                });
                stand(&mut steps);
                steps.push_back(Step::Play {
                    // Little John / MerryManC: order 185 (element 0x65, `legup.rs`) [bin].
                    anim: self.take_body_anim(h),
                    face: Some(target),
                    effect: Effect::Lift(target),
                });
            }
            Order::Sword => {
                if self.melee_fatigue(h) >= sword::FATIGUE_LIMIT {
                    self.enter_exhausted(h);
                    return Err("exhausted");
                }
                // Cycle through usable strikes, preferring one whose `reach_max` already covers
                // `target` (`FUN_00485240` only scores strikes that reach; avoids walking closer
                // with a short thrust and getting stun-locked by a longer-reach opponent) [bin: reach].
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
            Order::Search => {
                let t = AnimTable::new(self.sprites[h].object());
                let anim = if crouched && t.has(ids::SEARCH_BODY_CROUCHED) {
                    ids::SEARCH_BODY_CROUCHED
                } else {
                    ids::SEARCH_BODY
                };
                steps.push_back(Step::Approach {
                    target,
                    reach: BODY_REACH,
                });
                if anim == ids::SEARCH_BODY {
                    stand(&mut steps);
                }
                steps.push_back(Step::Play {
                    anim,
                    face: Some(target),
                    effect: Effect::Search(target),
                });
            }
            Order::Pickpocket => {
                steps.push_back(Step::Approach {
                    target,
                    reach: BODY_REACH,
                });
                stand(&mut steps);
                steps.push_back(Step::Play {
                    anim: ids::PICKPOCKET,
                    face: Some(target),
                    effect: Effect::Pickpocket(target),
                });
            }
            Order::Revive => {
                steps.push_back(Step::Approach {
                    target,
                    reach: REVIVE_REACH,
                });
                stand(&mut steps);
                let table = AnimTable::new(self.sprites[h].object());
                let anim = if table.has(ids::WAKE_COMRADE) {
                    ids::WAKE_COMRADE
                } else if table.has(ids::TAKE_BODY) {
                    ids::TAKE_BODY
                } else {
                    ids::CROUCH_DOWN
                };
                steps.push_back(Step::Play {
                    anim,
                    face: Some(target),
                    effect: Effect::Revive(target),
                });
            }
            // The click handlers post the throw element at once without an approach
            // (`FUN_004df7b0` / `FUN_004dfb50`), gated by `[+0x471a]` ← `FUN_004a16c0` range check
            // (apple 345.9, catapult stone 230.6) [bin].
            Order::ThrowApple | Order::Catapult => {
                if !self.in_throw_range(h, order, self.feet_of(target), Some(target)) {
                    return Err("out of range");
                }
                stand(&mut steps);
                let kind = if order == Order::Catapult {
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
            Order::ThrowPurse | Order::ThrowNet | Order::ThrowWasps => {
                return Err("needs a ground point");
            }
            Order::SetAle => {
                // Order 323 when crouched is played as 248 (case 0x31 of 0x496510) [bin].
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
            Order::Strangle => {
                steps.push_back(Step::Approach {
                    target,
                    reach: STRANGLE_REACH,
                });
                stand(&mut steps);
                steps.push_back(Step::Play {
                    anim: ids::STRANGLE,
                    face: Some(target),
                    effect: Effect::Strangle(target),
                });
            }
            Order::EatMeat | Order::Whistle => {
                stand(&mut steps);
                steps.push_back(Step::Play {
                    anim: item_anim(order),
                    face: None,
                    effect: if order == Order::Whistle {
                        Effect::Whistle
                    } else {
                        Effect::Eat
                    },
                });
            }
            Order::Heal => {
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
            Order::Shield | Order::LegUp | Order::Disguise | Order::Spy => unreachable!("handled above"),
        }
        self.start_steps(h, steps);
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
        Ok(())
    }

    /// Execute a specific sword strike `slot` on `target`, arming auto-continue melee if enabled.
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
        if crouched {
            steps.push_back(Step::Play {
                anim: ids::STAND_UP,
                face: None,
                effect: Effect::None,
            });
            steps.push_back(Step::SetCrouched(false));
        }
        steps.push_back(Step::Approach { target, reach });
        steps.push_back(Step::Play {
            anim,
            face: Some(target),
            effect: Effect::Sword(target, slot),
        });
        self.start_steps(h, steps);
        if self.actions.auto_continue_melee
            && self.is_hostile_npc(target)
            && let Some(hero) = self.actions.heroes.get_mut(&h)
        {
            let ready_at = if hero.steps.is_empty() && hero.running.is_none() {
                self.actions.now + AUTO_MELEE_CADENCE_TICKS
            } else {
                0
            };
            hero.melee_lock = Some((target, Order::Sword, ready_at));
        }
        Ok(())
    }

    /// Execute the sword strike slot matching mouse-drag `gesture` against `target`.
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

    /// Choose the NPC context [`Order`] for right-clicking `target` (with Shift = `tie`), after
    /// beggar and held-scroll hooks. Shared with [`crate::game::context_cursor_with_modifier`] so
    /// the hover cursor and click dispatch always agree.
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
            // The plain click ties when there is nothing to loot, ahead of the revive / take-body
            // branch (`FUN_0048be40`: `0x48c177`, `0x48c225`, then `FUN_00483500`) [bin].
            // In Game.exe the finishing blow (`0x48c177..0x48c1cd`) stands between the two; here it
            // needs Ctrl (`game::finish_target`) [eng, user choice].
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
            // Nor does a plain click do anything to a standing civilian of the sheriff's side
            // (`0x470e50` → `0x48be40`): he is punched with the punch item armed [bin].
            (false, _) if !self.is_hostile_npc(target) => {
                return Err("not hostile");
            }
            (false, _) if alerted && self.can_order(h, Order::Sword, target).is_ok() => {
                Order::Sword
            }
            // Sword-only heroes (Friar Tuck, Will Scarlet lack punch anim 123) open with a sword
            // strike on unalerted guards too, matching `context_cursor`.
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

    /// Right-click context action on `target`: search/tie/carry a body, pickpocket an unaware
    /// rich civilian (or Shift+right-click an unaware rich NPC), fight an alerted soldier, else punch
    /// (or sword for heroes without a punch animation).
    pub fn order_context(
        &mut self,
        h: usize,
        target: usize,
        tie: bool,
    ) -> Result<Order, &'static str> {
        if self.actions.heroes.contains_key(&target) {
            if self.hero_down(target) || self.hero_netted(target) {
                // Downed or netted teammate: wake / free them (`FUN_00483500`, element 0x4b → order 189).
                return self
                    .order_action(h, Order::Revive, target)
                    .map(|_| Order::Revive);
            }
            return Err("not downed or netted");
        }
        if !tie && self.beggar_cursor(h, target) == Some(true) && self.beggar_for(h, target) {
            // Beggar hook (`crate::world::beggars`, `FUN_00470e50`): give 50 gold for information.
            // There is no `Order` for it; it is reported like the other walk-up interactions.
            return self.order_give_money(h, target).map(|()| Order::Pickpocket);
        }
        let order = self.npc_context_order(h, target, tie)?;
        self.order_action(h, order, target).map(|_| order)
    }

    /// Order behind action slot `slot` (0..2, keys G/H/J) of hero `h`, for the slots implemented so
    /// far: the bow (item 1) and Little John's knock-out (item 3).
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

    /// Queue a ground-aimed item order (purse, net, wasps' nest) for hero `h` at map point `at` if
    /// the click is not refused ([`Self::can_throw_at`]). Other orders go to [`Scene::order_action`].
    pub fn order_at(&mut self, h: usize, order: Order, at: (f32, f32)) -> Result<(), &'static str> {
        if order == Order::Shield {
            return self.order_shield_at(h, at);
        }
        if !order.targets_ground() {
            return Err("needs a character");
        }
        self.can_throw_at(h, order, at)?;
        let at = (at.0.round() as i32, at.1.round() as i32);
        // Thrown from where the hero stands: no approach element (`FUN_004df950`, `FUN_004dfe70`,
        // `FUN_004dfcf0`) [bin].
        let kind = match order {
            Order::ThrowNet => Missile::Net,
            Order::ThrowWasps => Missile::Nest,
            _ => Missile::Purse,
        };
        // No `face` sprite for ground points: `advance_hero` turns the hero toward `at`.
        self.throw_steps(h, order, None, Effect::Throw { kind, target: usize::MAX, at });
        Ok(())
    }

    /// Hero of `selected` who carries out an armed `order`: the first one with it in an action slot
    /// (Robin's bow with Little John also selected), else the first selected hero.
    pub fn armed_hero(&self, selected: &[usize], order: Order) -> Option<usize> {
        selected
            .iter()
            .copied()
            .find(|&h| (0..3).any(|k| self.slot_order(h, k) == Some(order)))
            .or_else(|| selected.first().copied())
    }

    /// Drop whatever heroes `who` were doing (a carried body stays carried).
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

    /// Hero `h` plays the target-interaction action `anim` once (the hero order switch
    /// `FUN_00464b20` plays each order's id as its animation; lever/rope = 0x70) **[inf]**.
    /// Skipped when he is down or his `.rhs` lacks the animation (only Robin has 112).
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

    /// Beggar give-money hook (`crate::world::beggars`): stand up, walk within `reach` of `beggar`,
    /// then play `anim` facing him; its key frame calls `Scene::beggar_paid`.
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

    /// Put down the carried body where hero `h` stands.
    pub fn order_drop(&mut self, h: usize) -> Result<(), &'static str> {
        let hero = self.actions.heroes.get(&h).ok_or("not a hero")?;
        if hero.netted.is_some() {
            return Err("trapped in a net");
        }
        if hero.carrying.is_none() {
            return Err("not carrying");
        }
        // Little John / MerryManC: order 188 (element 0x66, `legup.rs`) [bin].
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

    /// Crouch (C) or get up (S). While walking the hero just switches gait.
    pub fn order_crouch(&mut self, h: usize, crouch: bool) -> Result<(), &'static str> {
        let Some(hero) = self.actions.heroes.get_mut(&h) else {
            return Err("not a hero");
        };
        if hero.netted.is_some() {
            return Err("trapped in a net");
        }
        hero.melee_lock = None;
        // Get up (S) after a knock-down that queued no get-up **[inf]**.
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
            // Crouching or standing changes the posture: a raised shield is put away (the
            // non-moving branch lowers it with 173 through `shield_before_steps`), else the bearer
            // would crouch-walk and stand back up in 171 on arrival **[inf]**.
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

    /// Damage NPC `target` (hook for the AI and for every hero attack). Returns its new state.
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
        // `+0x496` (a `DeclareAsCombatTrainer` #214 soldier): the shared human handlers
        // `0x471e54` / `0x482203` (soldier vtable too) skip the KO damage and keep the health [bin].
        let mut hit = hit;
        if self.actions.invulnerable.contains(&target) {
            hit.health = 0;
            hit.ko = 0;
        }
        // Falling or getting up after a knock-down: the blow reaction plays nothing (`FUN_00474d60` on
        // a lying sprite) [bin].
        let floored = self.npc_floored(target);
        let posture = sword::HitPosture::from_anim(self.sprites[target].anim, false);
        self.freeze(target);
        self.actions.exhausted.remove(&target);
        self.actions.stimuli.hits.push((target, source));
        let n = self.actions.npcs.get_mut(&target)?;
        // A blow interrupts what the NPC was doing.
        n.acts.clear();
        n.running = None;
        let was_down = n.down();
        // KO first, scaled by live health before the blow (`0x48e610` soldier vfunc `+0xcc` reads
        // current health `+0x4c8`, matching `on_hero_hit` and `FUN_00472070` case 0x26) [bin].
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
        // Every hit reaction (`FUN_004748f0` standing hit / killed, `FUN_00474ad0` KO) first calls
        // the cry vfunc `+0x164` (`0x48ec70`): speech plus noise type 7 (70 px) at the victim, unless
        // its AI substate is a money / ale reaction (`0x29..=0x34`) or it already lies [bin].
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

    /// NPC hit cry (`0x48ec70`): noise type 7 at the victim's feet, heard by soldiers within 70 px
    /// (`FUN_00433830` cases 3 / 7: SEEKING HEARDSTEPS at the cry) [bin].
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

    /// Height `z` of map point `pos` on `(area_hint, layer)` (`FUN_00414360` / `FUN_0055f290`) [bin].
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

    /// Damage hero or NPC sprite `target`.
    pub fn on_hit(&mut self, target: usize, source: Option<usize>, hit: Hit) -> Option<NpcState> {
        if self.actions.heroes.contains_key(&target) {
            self.on_hero_hit(target, source, hit)
        } else {
            self.on_npc_hit(target, source, hit)
        }
    }

    /// Damage player character `h` (soldier strikes, arrows): same health / KO rules as NPCs; the hero
    /// drops any carried body and what he was doing. Dead at 0 health.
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
        // Already lying after a knock-down: the blow reaction (`FUN_00474d60`, sprite posture 3) plays
        // nothing [bin]. Capture posture before `cancel` / `order_stop` reset the sprite animation.
        let floored = self.hero_floored(h);
        let was_crouched = self.crouched(h);
        let posture = sword::HitPosture::from_anim(self.sprites[h].anim, was_crouched);
        // A plain walk is paused by the blow and resumed after the reaction (see `Hero::resume`).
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
        // Four-leaved clover (`0x49fa20`, see `items.rs`): a lethal blow leaves a named hero KO'd.
        let lucky = self.clover_saves(h, hit);
        let hero = self.actions.heroes.get_mut(&h)?;
        let was_down = hero.down();
        // KO first, scaled by the health before the blow: the victim of element 0x26 calls `+0xd8(ko)`
        // then `+0xbc(health)`, and the PC scale `+0xcc` (`0x49f500`) is the health itself [bin].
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
        // Posture 0xe / 0xf / 0x10: `FUN_0049e760..0x49e8e8` → `FUN_0049e8f0` detaches both men
        // and knocks any surviving partner flat (order 44 / 301) [bin].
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

    /// True if hero `h` is knocked out or dead.
    pub fn hero_down(&self, h: usize) -> bool {
        self.actions.heroes.get(&h).is_some_and(|x| x.down())
    }

    /// True if hero `h` is currently trapped under a thrown net.
    pub fn hero_netted(&self, h: usize) -> bool {
        self.actions
            .heroes
            .get(&h)
            .is_some_and(|x| x.netted.is_some())
    }

    /// The NPC hero `h` fights sword in hand: he was told to strike him and has come up to him.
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

    /// The NPC a hero is locked onto in melee (explicit attack order or auto-continue), if any: the AI's
    /// sword-stance turn taking (`FUN_0047dc00`) treats that NPC's opponent as "fighting back".
    pub fn hero_melee_target(&self, h: usize) -> Option<usize> {
        self.actions.heroes.get(&h).and_then(|x| x.melee_lock.map(|l| l.0))
    }

    /// Hero or NPC sprite `i` lies on the ground (knocked out, dead or tied).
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

    /// Key frame of a sword strike by `a` (hero or NPC) on `t`, resolved by [`sword::resolve`].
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
        // Case 0xb of `FUN_00475bd0`: a low strike posts its element only at a target whose posture is
        // 7..11 (the engine has crouched = 10 only) [bin].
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
            // `FUN_005c1dd0` (`0x5c1dd7..0x5c1e11`): only regular soldiers (`type & 0x1f == 0x14`
            // with profile tier `+0x58 == 0`) scale melee damage by `1 + 0.01 * melee_skill` [bin].
            pc_skill: (self.actions.soldier_tier.get(&a) == Some(&0))
                .then(|| self.melee_skill(a)),
        };
        // Vfunc `+0xb4` runs before the resolution code is checked: a crouched hero hit by a type 2 / 4 /
        // 6 strike is knocked flat (`FUN_00483d90`, anim 46) though the blow itself deals nothing [bin].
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
            // Sprite posture 10 → pseudo-order 318 (anim 46); its get-up partner is order 283, which
            // neither dispatcher handles (0x49af1a / 0x47881c tables → default): no get-up [bin].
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
                // `0x47e875..0x47e8d1`: a health blow (`0x5c1dd0 > 0`) leaving the victim at
                // `health <= 0` gives the attacker `20 + max(0, victim − attacker)` combat points [bin].
                if o.health > 0 && self.health_of(t).is_some_and(|hp| hp <= 0) {
                    let mine = self.actions.experience.get(&a).map_or(0, |e| e.level[0]);
                    let pts = stats::Experience::melee_kill_points(mine, victim_combat);
                    self.actions.add_experience(a, 0, pts);
                }
            } else {
                self.actions.stimuli.hits.push((t, Some(a)));
            }
            // A standing victim of a knock-down strike, after the damage (case 0x27 of
            // `FUN_00472070` at `0x4732ce`): a fully parried blow (`o.health == 0 && o.ko == 0`)
            // does NOT floor a standing victim; only an unparried hit with damage or KO calls
            // `+0xb4` (`FUN_00483d90` -> pseudo-order 315 = anim 44, plus get-up 49 when KO
            // landed) [bin].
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
                    // Explicit locked duel / KO target keeps priority over auto-defend.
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

    /// Queue an automatic melee counterattack for an idle standing hero `h` against hostile NPC `attacker`.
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

    /// Hero or NPC `i` floored by a knock-down strike of `by` (`FUN_00483d90`) [bin]:
    /// - a crouched hero (sprite posture 10): pseudo-order 318 = anim 46, ending lying (posture 3);
    ///   he is no longer crouched, so later blows resolve normally;
    /// - a standing character: pseudo-order 315 = anim 44, ending lying.
    ///
    /// With `get_up` (a standing fall that dealt KO points) the get-up 49 follows. Otherwise the game
    /// queues nothing and a hero lies until the player's next order, which first plays the get-up
    /// (`hero_timers`, `start_steps`) **[inf: the original posture change on the next order is not
    /// traced]**. A walk he was on is paused, not cancelled (see [`Hero::resume`]): he gets up and walks
    /// on. An NPC always gets up after the fall **[inf without KO points: in the game its AI's
    /// next order does]**. Nothing happens to a character already lying or falling (sprite posture 3 /
    /// 9: the default branch of `FUN_00483d90` only re-sets the posture) [bin].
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
        // The sweep (element 0x27) pauses a plain walk like any blow: he gets up and walks on.
        // Preserve `hero.resume` if `on_hero_hit` already saved the walk and stopped the mover.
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

    /// Rest of hero `h`'s walk (path from the next point, or from the landing point of an active
    /// crossing, plus running flag), if he is walking.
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

    /// Hero `h` has a walk waiting to resume after a hit reaction or a knock-down.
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
                // The fall ends with the get-up now that an order is waiting.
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

    /// A new move order for hero `h` replaces a walk paused by a blow, or is intercepted when down/floored.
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

    /// Hero `h` is on the ground after [`Self::knock_flat`] (falling, lying) or getting up.
    pub fn hero_floored(&self, h: usize) -> bool {
        self.actions
            .heroes
            .get(&h)
            .is_some_and(|x| !x.down() && (x.flat.is_some() || x.rising.is_some()))
    }

    /// Hero `h` lies after a knock-down with no get-up queued, waiting for an order.
    pub fn hero_lying(&self, h: usize) -> bool {
        self.actions
            .heroes
            .get(&h)
            .is_some_and(|x| !x.down() && x.flat.is_some() && x.recover_at.is_none() && !x.busy())
    }

    /// Get-up animation of sprite `i` after the fall `fall`: `117` after `114` (bow), `110` after
    /// `107` (sword), `49` after `44` / `46` (standing / crouched) (`FUN_00474d60` / `FUN_00483d90`) [bin].
    fn get_up_anim(&self, i: usize, fall: u16) -> Option<u16> {
        let t = AnimTable::new(self.sprites[i].object());
        let first = sword::get_up_for_fall(fall);
        [first, ids::GET_UP].into_iter().find(|&a| t.has(a))
    }

    /// End of get-up `finished` on sprite `i`: after the sword-stance get-up (110) a KO meter over
    /// [`sword::DAZED_KO_METER`] queues the dazed stagger 103 (`FUN_00483d90` `0x483f1e..0x483f77`),
    /// during which he cannot act. Returns the tick it ends. Game.exe queues 103 with the fall; the
    /// engine reads the meter when 110 ends **[inf]**.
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

    /// Knocked-down hero `h` gets up from the fall `fall` now.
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

    /// NPC `i` is falling or getting up after [`Self::knock_flat`].
    pub(crate) fn npc_floored(&self, i: usize) -> bool {
        self.actions.npcs.get(&i).is_some_and(|n| n.recover_at.is_some())
            && (sword::is_fall_ko_anim(self.sprites[i].anim)
                || sword::is_get_up_anim(self.sprites[i].anim))
    }

    // ------------------------------------------------------------------ NPC actions (for the AI)

    /// Action (animation id) NPC `i` is playing for the AI, if any.
    pub fn npc_action(&self, i: usize) -> Option<u16> {
        self.actions
            .npcs
            .get(&i)
            .and_then(|n| n.running)
            .map(|r| r.anim)
    }

    /// NPC `i` is playing or has queued an action, or is in a hit reaction / down / exhausted.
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

    /// Archer `i` is bent over the parapet (posture 0x13).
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

    /// A bent archer stands up again: back from the wall to run (208, `FUN_0046e2e0`), or upright
    /// (235) and the bow away (element 0x20: 88, 86) [bin].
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

    /// Archer `i` is stepping back from the parapet (208); a run ordered meanwhile starts afterwards.
    pub(crate) fn npc_leaves_parapet(&self, i: usize) -> bool {
        self.actions.npcs.get(&i).is_some_and(|n| n.running.is_some_and(|r| r.anim == ids::LEAVE_PARAPET))
    }

    /// A blow, a script or a walk ended the bent pose of archer `i`.
    pub(crate) fn npc_bend_broken(&mut self, i: usize) {
        if let Some(n) = self.actions.npcs.get_mut(&i) {
            n.bent = false;
        }
    }

    /// Archer `i` is in a hit reaction, caught or down.
    pub(crate) fn npc_struck(&self, i: usize) -> bool {
        self.actions.npcs.get(&i).is_some_and(|n| n.recover_at.is_some() || n.netted.is_some() || n.down())
    }

    /// NPC `i` draws (85), shoots (93, or 90 + 94 for an arc; arrow at the key frame) and lowers (86) its bow or crossbow.
    pub fn npc_shoot(&mut self, i: usize, target: usize) -> bool {
        let face = Some(target);
        if self.npc_bent(i) {
            // From the parapet always straight down (`0x47b8a0`), then the next arrow (`0x472cfb`) [bin].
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

    /// NPC `i` kneels by `body` (158 → 159 → 160). With `wake`, NPC `i` wakes a knocked-out body
    /// instead: the original posts element 0x4b to the waker (`FUN_00424d50`), which plays order / anim
    /// 189 at the body (`FUN_00472070` case 0x4b) and zeroes its KO meter at the key frame
    /// [bin]. Sprites without anim 189 fall back to kneeling with the wake at 159 **[inf]**.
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

    /// Paid beggar plays order `0x109` (`BEGGAR_THANKS_ANIM` = 265) facing `hero`, then returns
    /// to idle `STAND` when `advance_npc` finishes (`FUN_00471090` / element `0x76`) [obs].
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

    /// Soldier side-glance animation pair (`FUN_0043d890` modes 2/3, called from `0x427cc9` on
    /// entering `SUBSTATE-SEEKING-SEEKPOINT-WATCHING-SIDEWARDS` `0x4b`): queues element `0x87`
    /// (anim `203` calm / `205` alert, `0x4a26f5`) and element `0x88` (anim `202` calm / `204`
    /// alert, `0x4a2748`) in the chosen order [bin]. Returns `false` if the sprite lacks the anims.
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

    /// One side glance of NPC `i` (soldier elements `0x87` left / `0x88` right → anims 205 / 204
    /// alert, 203 / 202 calm, `0x4a2590`) [bin]; false if the sprite lacks them.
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

    /// Soldier element `0x77` (`FUN_0048d1b0`: order/anim `0xce` = 206, the pointing anim), posted
    /// by `FUN_004130b0` after the turn to the point [bin]; false if the sprite lacks it.
    pub fn npc_point(&mut self, i: usize) -> bool {
        if self.sprites.get(i).is_none_or(|s| s.hidden) {
            return false;
        }
        self.npc_queue(i, &[NpcAct { anim: crate::ai::radio::POINT_ANIM, face: None, effect: NpcEffect::None }])
    }

    /// Cancel an in-progress side-glance animation (`202..=205`, `NpcEffect::None`) so an urgent
    /// AI event (spotting a hero, alarm, body) can interrupt the glance immediately.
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

    /// Start or finish NPC `i`'s queued actions.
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
                    // Back to the idle stance: standing (3), else rest idle (0) for sprites such as
                    // the sitting beggars that have no anim 3 [inf].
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

    /// Stop a patrolling NPC where it is now (it is then placed by `pos`/`origin`).
    fn freeze(&mut self, i: usize) {
        let now = self.actions.now;
        // The AI leaves a locked NPC alone (unlocked again when it is back on its feet).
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

    /// Idle loop of hero `h` (crouched 14, else 0 / 3).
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
        // Knocked down and lying (or still falling): get up before acting **[inf]**.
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
            // An animation is playing: fire its key frame, finish it.
            if let Some(mut r) = hero.running {
                if moving {
                    // The player sent the hero elsewhere.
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
                        // On the way through a building: keep walking (no shot from inside, below).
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
                            // Our own shoot-approach brought us back inside `SHOOT_RANGE`: stop and fire.
                            self.order_stop(&[h]);
                            if self.hero_moving(h) {
                                return;
                            }
                            self.actions.heroes.get_mut(&h).unwrap().approaching = None;
                            continue;
                        }
                    }
                    // No straight line, or too far for one: aim up (90) and shoot an arc (94)
                    // (`FUN_00472070` case 0x23, `0x472b88`) [bin].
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
                            // Wait for a door / ladder / jump in progress to land before playing.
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
                        // Case 0x34 of 0x496510 posts the kill when order 244 has ended [bin].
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

    /// Re-check an effect's precondition when its animation starts.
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

    /// Gait of sprite `target`: `Some(true)` running, `Some(false)` walking, `None` standing still.
    /// Script-driven moves advance the feet directly while the walk or run animation plays.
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

    /// Walk toward `target`; true once within `reach`.
    fn approach(&mut self, h: usize, target: usize, reach: f32, moving: bool) -> bool {
        // The blow may follow the getting up of a crouched hero.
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

    /// Walk up to a character that moves (walk element 0x15 with a target actor, built by
    /// `FUN_004a0020` for the punch and the strangle and at `0x4a4fe8` for the sword) [bin]:
    ///
    /// - every tick (`FUN_0046dae0`) the walk ends once the target is nearer than 1.05 × `reach`;
    /// - he aims again only when [`AIM_TICKS`] have passed and the target is more than
    ///   [`AIM_MOVED`] px (larger of dx, dy) from the place aimed at, or when his path has ended
    ///   (`FUN_0046bea0`), and then at the place where the target is *now*: no lead;
    /// - aiming again on the way he steps [`PURSUIT_SPEED`] times as far when the target walks, or
    ///   when both run;
    /// - with a punch or strangle (flag 0x40000) such an aim within 2 × `reach` (3 × when both run)
    ///   sends the target `EVENT-STOP`.
    ///
    /// The sword walk has no stop event. At its end the hero enters the swordfight (element 0x32)
    /// and his opponent with him, who stops to fight (`FUN_0047c600`, event 0x17).
    fn pursue(&mut self, h: usize, target: usize, reach: f32, moving: bool, target_runs: bool, sword: bool) -> bool {
        let now = self.actions.now;
        let (hp, tp) = (self.feet_of(h), self.feet_of(target));
        let place = |s: &Scene, i: usize| {
            s.sprites.get(i).and_then(|s| s.motion.as_deref()).map(|m| (m.area, m.layer, m.climb.transit.is_some()))
        };
        let (area, _, in_transit) = place(self, h).unwrap_or_default();
        let (target_area, target_layer) = place(self, target).map_or((None, None), |p| (p.0, Some(p.1)));
        let stop = reach.max(4.0);
        // Screen distance; the engine's sword reaches are ground distances.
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
        // The first aim from standing: none of the chase rules apply to it.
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

    /// `EVENT-STOP` (0x46) to the NPC on sprite `t`: he stops and wonders what is behind him.
    fn npc_event_stop(&mut self, t: usize) {
        if self.npc_busy(t) || self.npc_state(t) != Some(NpcState::Active) {
            return;
        }
        let mut ai = std::mem::take(&mut self.ai);
        ai.on_event_stop(self, t);
        self.ai = ai;
    }

    /// Hero `h` reaches the moving guard `t` sword in hand: `EVENT-ENTER-SWORDFIGHT` (0x17).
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

    /// Resolve `target` preferring `target_layer` (or the landing layer of an active crossing) and
    /// issue [`Scene::order_move_into`], which plans from [`crate::orders::Mover::plan_from`].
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

    /// Walk toward map point `tp` (a target's feet or a ground point); true once within `reach`.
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
        // Not through the wall of a house: from inside a building the hero walks out first.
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
        // Stand-off point: `reach` × 0.6 from the target toward the hero's `plan_from()` point
        // (in ground space), so mid-crossing approaches aim from the landing side.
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
        // A ranged approach (the bow) may stand anywhere in range: when the straight stand-off point
        // cannot be reached (a target on a wall walk), try other points around the target, nearest the
        // hero first, before walking to the target itself.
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
                // The target moved off the known paths: keep walking the current one, aim again later.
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
        // A script can remove a character between the start of the animation and
        // its key frame. The sprite and its combat record still exist at that point.
        if let Effect::Punch(t) | Effect::Shoot(t) | Effect::Lift(t) | Effect::Tie(t)
            | Effect::Finish(t) | Effect::Sword(t, _) | Effect::Search(t)
            | Effect::Pickpocket(t) | Effect::Revive(t) | Effect::Heal(t)
            | Effect::Throw { target: t, .. } | Effect::Strangle(t) = effect
            // People inside a building are hidden too, but still there.
            && t != h && self.sprites.get(t).is_some_and(|s| s.hidden) && !self.inside_building(t)
            && (self.actions.npcs.contains_key(&t) || self.actions.heroes.contains_key(&t))
        {
            return;
        }
        let now = self.actions.now;
        match effect {
            Effect::None => {}
            Effect::Punch(t) => {
                // `FUN_0047ac90` (`0x47ae8b..0x47aeb6`): 2D map distance `dx² + dy² <= 1600.0`
                // (`0x5fc6d0(1.0f)`, no isometric Y stretch) [bin].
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
                // Case 0x30 key frame (`0x49a6a6..0x49a6d7`): the check once more (he may have come
                // round), posture 0x12, then element 0xa1 (`FUN_00464630`), the idle of the current
                // posture: 219 [bin].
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
                // Case 0x1b key frame (`0x47708f..0x4771af`): the check once more, then element 0x4a:
                // damage equal to the victim's health (`0x4737fe`), credited to the hero like any kill
                // (soldier vfunc `+0xbc` `0x4a5a00`: +50 score). No noise, no cry: `0x48ec70` is silent
                // while the KO flag is set [bin].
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
                        // `FUN_00450b60(1, -50)`: the campaign purse pays for it [bin].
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
                // Case 0x3b of 0x496510: `FUN_0048cca0(10, hero position, …)` at the key frame [bin].
                // No charge is used (the whistle has no ammunition) [bin: no `+0xe0` call].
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

    /// Key frame of order 238 for a leg of lamb / food (case 0x2e of 0x496510): item 14 adds +80 HP,
    /// item 13 adds +40 HP, capped at 100 through `+0xd4` [bin].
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

    /// A missile thrown by hero `h` at sprite `target`, or at map point `to` when it is `usize::MAX`
    /// ([`Self::throw_path`]); drawn with its `ACCESSORIES_*.rhs` sprite.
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

    /// Toss one alms coin (`FUN_0048e870` `0x48eae3..0x48eb6d`): solver `(height = 1.0, gravity = 0.1)`,
    /// with `+0xfc` (`beggar_ignored = true`) set immediately so guards ignore it [bin].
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

    /// Key frame of order 217 / 238 (PC dispatcher 0x496510 case 0x2b, 0x497e78..0x497f12) [bin]:
    /// `FUN_00484360(75)` on the target (health + 75, at most 100), its KO meter set to 0
    /// (`+0xdc(0, 0, 0)`; a knocked-out target then gets up through the usual meter < 30 rule), then
    /// the healer's `+0xe0(16, 1, 1)` = `FUN_0049f520`: one charge of item 16 used (at 0 the slot item
    /// is dropped by `FUN_0049d890`; the engine just refuses further heals).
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

    /// Key frame of order 189 on `target` (human dispatcher `FUN_00475bd0` case 189, 0x4779d2): unless
    /// the target is dead, set its posture to lying (`+0x44(3)`, which also ends a tied posture) and its
    /// KO meter to 0 (`+0xdc(0, 0, 0)`). The usual KO timer then gets it up (meter < 30).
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

    /// Reach of the tie-up: the length of the 240 group's `point` offset for the hero's facing
    /// (`0x48c281..0x48c349`), so that his hands end up over the body [bin]; Game.exe measures it in
    /// screen pixels, the engine on the ground like every approach [eng].
    fn tie_reach(&self, h: usize) -> f32 {
        let s = &self.sprites[h];
        let obj = s.object();
        let a = obj.anchor;
        obj.group_for(ids::TIE_UP, sprite_dir(s) as usize)
            .map(|g| ground_dist((g.point.0 as f32, g.point.1 as f32), (a.0 as f32, a.1 as f32)))
            .filter(|r| (1.0..=BODY_REACH).contains(r))
            .unwrap_or(BODY_REACH)
    }

    /// Hero `h` stands by bonus `bonus`: he bends down for it and has it at the key frame. Element 0x54 is
    /// order 126, or 248 when he crouches (`0x495304..0x49536e`); a thrown net is order 169, played
    /// standing (`0x4783b5`), with 126 for who lacks that anim, as all heroes do (`0x478390`) [bin].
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
        if crouched && is_net {
            steps.push_back(Step::Play { anim: ids::STAND_UP, face: None, effect: Effect::None });
            steps.push_back(Step::SetCrouched(false));
        }
        steps.push_back(Step::Play { anim, face: sprite, effect: Effect::PickUp(bonus) });
        self.start_steps(h, steps);
        true
    }

    /// A blow found nobody in reach. That ends the order in the game (`FUN_0047ac90`); with "Auto-continue
    /// melee" the hero goes after him at once, without a new start [eng].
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

    /// Place carried body `t` on its carrier `h` (same feet, drawn just in front).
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

    /// Hit roll and miss scatter of an arrow shot from `dist` away (3D; `0x47be4e..0x47bf48`)
    /// **[bin]**: `chance = FUN_004500c0(vfunc +0x128 skill, dist)`; a roll `rand() % 100 + 1 > chance`
    /// misses, adding `(rand() % 5 − 2) · (1 − 0.01 · archery level)` to each launch velocity
    /// component (drawn z, y, x for the `0x5df4f0` argument order). Returns that offset.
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

    /// An arrow from `h` (hero or NPC) at character or `BOOM` target `t`, along [`Self::arrow_path`].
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
        // No noise at the release: Game.exe emits none for a bow shot (see `NoiseKind::radius`) [bin].
        // The engine's stand-in made a guard near the H07 contest butts walk to Robin after the
        // contest shot (playtest "I shoot and the soldiers start looking for Robin") **[eng]**.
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

    /// Ground position and layer of `shooter` ([`Projectile::origin`]).
    fn shot_origin(&self, shooter: usize) -> ((f32, f32), u16) {
        (self.feet_of(shooter), self.sprites[shooter].motion.as_deref().map_or(0, |m| m.layer))
    }

    /// Ground position and height of a flying arrow.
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

    /// An apple or a stone strikes character `t`.
    fn missile_hits(&mut self, p: &Projectile, t: usize) {
        let tick = self.actions.now;
        self.actions.push(ActionEvent::MissileLanded { tick, kind: p.kind, pos: self.feet_of(t), hit: Some(t) });
        let thrower = self.feet_of(p.shooter);
        let thrower_z = self.ai.point3(self, p.shooter)[2];
        let n = self.actions.npcs.get_mut(&t);
        let soldier = n.as_ref().is_some_and(|n| !n.is_civilian);
        // Apple hit callback 0x4a6450: on a soldier (`type & 0x1f == 0x14`), `FUN_004a5810(1)` (a
        // 1500-tick timer at `+0xa3c` and a marker) and `FUN_004a64a0(0x1c, +0x118)`: AI message
        // type 2, `EVENT-APPLE`, with the thrower's position [bin].
        if p.kind == Missile::Apple {
            if let Some(n) = n.filter(|_| soldier) {
                n.apple_until = tick + items::APPLE_MARK_TICKS;
                self.heard(thrower, thrower_z, 0.0, p.shooter, HeardKind::Apple, Some(t));
            }
            return;
        }
        // Stone hit 0x4baa30: armoured (`vfunc 0xf8` = `0x4a5690`) or a soldier whose dodge roll
        // succeeds (`rand() % 100 < swordprofile u16 +0x14`, `0x4baa86`) receives `EVENT-APPLE`
        // (AI message 0x1c with thrower pos, `0x4baaf4`) instead of damage; otherwise element 0x29
        // with (10, 100) [bin].
        let armoured = n.is_some_and(|n| n.armoured);
        let dodge = if soldier && !armoured { self.sword_of(t).map_or(0, |sp| sp.stone_dodge()) } else { 0 };
        if !armoured && (dodge == 0 || self.actions.roll100() >= dodge) {
            self.on_hit(t, Some(p.shooter), STONE_HIT);
        } else if soldier {
            self.heard(thrower, thrower_z, 0.0, p.shooter, HeardKind::Apple, Some(t));
        }
    }

    /// An apple or a stone strikes `BOOM` target sprite `t`: its script learns of it (elements 0x99 /
    /// 0x98) [bin].
    fn missile_hits_target(&mut self, p: &Projectile, t: usize) {
        let tick = self.actions.now;
        self.actions.push(ActionEvent::MissileLanded { tick, kind: p.kind, pos: self.feet_of(t), hit: Some(t) });
        if p.kind == Missile::Apple {
            self.world.targets.on_apple_hit_sprite(t, p.shooter);
        } else {
            self.world.targets.on_stone_hit_sprite(t, p.shooter);
        }
    }

    /// A spent apple bursts where it is (anim 197) and is gone when that ends (`FUN_004a6510`) [bin].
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

    /// A thrown missile (apple, stone, purse, net, nest, coin) comes to rest at world point `at`.
    fn missile_landed(&mut self, p: &Projectile, at: (f32, f32, f32)) {
        let tick = self.actions.now;
        let pos = (at.0, at.1 - at.2);
        // `net_landed` resolves victims/tearing and emits the single `MissileLanded` event.
        if p.kind == Missile::Net {
            self.net_landed(p, at);
            return;
        }
        self.actions.push(ActionEvent::MissileLanded { tick, kind: p.kind, pos, hit: None });
        match p.kind {
            // Purse landing `FUN_004b9220`: hearing noise type 9 at the landing point, then 5-coin
            // pieces scattered around it (`FUN_004a7e90`) [bin].
            Missile::Purse => {
                self.heard(pos, at.2, PURSE_RADIUS, p.shooter, HeardKind::Purse, None);
                self.purse_landed(p, at);
            }
            Missile::Nest => self.nest_landed(p, at),
            Missile::Coin => self.coin_landed(p, pos),
            _ => self.break_missile(p, at),
        }
    }

    /// Hit reactions end, KO meters decay and knocked-out heroes get up.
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
        // A walk ordered while the hero lies, falls or gets up after a knock-down: he gets up first,
        // then walks on **[inf]**.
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
        // `TIMELESS` cheat [eng]: NPC knock-out meters stop decaying (`Scene::timeless`).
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

    /// Advance actions, arrows, carried bodies and NPC timers; called at the end of `Scene::step`.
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
        // Carried bodies ride on their carrier: 118 (lifted) then 119 (carried).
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
            // Little John / MerryManC draw it with 118 / 120 → 119 / 121, turned by −4 (`legup.rs`).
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
        // Arrows.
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
            // Every flight step first meets the raised shields (`FUN_004b82e0` → `FUN_004b8890`):
            // an arrow sticks in the first one it strikes (`shield.rs`) [bin].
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
        // Hit reactions end.
        for &i in &npcs {
            let n = &self.actions.npcs[&i];
            if let Some(at) = n.recover_at
                && tick >= at
            {
                let dir = n.dir;
                self.actions.npcs.get_mut(&i).unwrap().recover_at = None;
                // End of a knock-down fall (`knock_flat`): get up first.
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
                    // Still under the net: struggle on, the AI stays held.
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
                        // Element 0x89 completion (`FUN_0048d790` case `0x48d8bd`): posts
                        // `EVENT-WASP-AWAY` (0x1b) -> `FUN_0042c9c0` (`0x42d8cd`) [bin].
                        self.ai.on_wasp_away(i, tick);
                    }
                }
                continue;
            }
        }
        // Drunk walking guards (`Npc::drunk > 0`): display walk anim `0x8f` (143) when present in
        // `.rhs` (`0x4a34de`/`0x4a3565`), keeping `Mover::frame` advancing smoothly via the pre-step
        // restore in `Ai::step`.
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
    /// Serialize all mutable action/combat state (heroes, NPCs, projectiles, events, stimuli, RNG).
    pub fn serialize_state(&self, w: &mut crate::save::codec::BinWriter) {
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
                w.opt(h.carrying.as_ref(), |w, &c| w.usize(c));
                w.i32(h.health);
                w.u16(h.max_health);
                w.u16(h.ko_meter);
                w.u16(h.ko_countdown);
                w.u16(h.ko_period);
                w.opt(h.state.as_ref(), write_npc_state);
                w.opt(h.sword.as_ref(), |w, &s| w.usize(s));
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
                        w.opt(face.as_ref(), |w, &f| w.usize(f));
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
                        w.opt(pt.link.as_ref(), |w, &l| w.usize(l));
                    });
                    w.bool(*running);
                });
                w.u64(h.knock_grace_until);
                w.opt(h.auto_counter.as_ref(), |w, &c| w.usize(c));
                w.opt(h.melee_lock.as_ref(), |w, &(t, o, r)| {
                    w.usize(t);
                    w.u8(o.tag());
                    w.u64(r);
                });
                w.opt(h.netted.as_ref(), |w, &s| w.usize(s));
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
                w.opt(n.carried_by.as_ref(), |w, &c| w.usize(c));
                w.u8(n.dir);
                w.i32(n.money);
                w.bool(n.is_civilian);
                // Save version 6: net, apple mark, drunkenness.
                w.opt(n.netted.as_ref(), |w, &s| w.usize(s));
                w.u64(n.apple_until);
                w.u8(n.drunk);
                w.opt(n.last.as_ref(), |w, &p| w.f32_pair(p));
                w.f32_pair(n.vel);
                w.opt(n.recover_at.as_ref(), |w, &t| w.u64(t));
                w.opt(n.sword.as_ref(), |w, &s| w.usize(s));
                w.since(36, |w| w.bool(n.bent));
                w.deque(&n.acts, |w, act| {
                    w.u16(act.anim);
                    w.opt(act.face.as_ref(), |w, &f| w.usize(f));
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
            w.u8(missile_tag(p.kind));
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
            w.opt(s.as_ref(), |w, &x| w.usize(x));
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
            w.opt(h.to.as_ref(), |w, &t| w.usize(t));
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

    /// Restore mutable action/combat state on top of an [`attach`]-initialized `Actions`.
    pub fn restore_state(
        &mut self,
        r: &mut crate::save::codec::BinReader<'_>,
    ) -> anyhow::Result<()> {
        self.now = r.u64()?;
        self.rng = r.u32()?;
        self.arrow_sprites = r.vec(|r| r.usize())?;
        let hero_entries = r.vec(|r| {
            let k = r.usize()?;
            let ammo = [r.u16()?, r.u16()?, r.u16()?];
            let carrying = r.opt(|r| r.usize())?;
            let health = r.i32()?;
            let max_health = r.u16()?;
            let ko_meter = r.u16()?;
            let ko_countdown = r.u16()?;
            let ko_period = r.u16()?;
            let state = r.opt(read_npc_state)?;
            let sword = r.opt(|r| r.usize())?;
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
                        face: r.opt(|r| r.usize())?,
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
                        link: r.opt(|r| r.usize())?,
                    })
                })?;
                Ok((path, r.bool()?))
            })?;
            let knock_grace_until = r.u64()?;
            let auto_counter = r.opt(|r| r.usize())?;
            let melee_lock = r.opt(|r| Ok((r.usize()?, Order::from_tag(r.u8()?)?, r.u64()?)))?;
            let netted = r.opt(|r| r.usize())?;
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
                carried_by: r.opt(|r| r.usize())?,
                dir: r.u8()?,
                money: r.i32()?,
                is_civilian: r.bool()?,
                netted: r.opt(|r| r.usize())?,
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
                sword: r.opt(|r| r.usize())?,
                bent: r.since(36, |r| r.bool())?.unwrap_or(false),
                acts: r.deque(|r| {
                    Ok(NpcAct {
                        anim: r.u16()?,
                        face: r.opt(|r| r.usize())?,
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
                kind: read_missile(r)?,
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
            hits: r.vec(|r| Ok((r.usize()?, r.opt(|r| r.usize())?)))?,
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
                    to: r.opt(|r| r.usize())?,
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

fn write_npc_state(w: &mut crate::save::codec::BinWriter, s: &NpcState) {
    match *s {
        NpcState::Active => w.u8(0),
        NpcState::KnockedOut { until } => {
            w.u8(1);
            w.u64(until);
        }
        NpcState::Dead => w.u8(2),
    }
}

fn read_npc_state(r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<NpcState> {
    Ok(match r.u8()? {
        0 => NpcState::Active,
        1 => NpcState::KnockedOut { until: r.u64()? },
        2 => NpcState::Dead,
        t => anyhow::bail!("unknown NpcState tag {t}"),
    })
}

fn write_effect(w: &mut crate::save::codec::BinWriter, e: Effect) {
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
            w.u8(missile_tag(kind));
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

fn missile_tag(m: Missile) -> u8 {
    match m {
        Missile::Arrow => 0,
        Missile::Apple => 1,
        Missile::Stone => 2,
        Missile::Purse => 3,
        Missile::Net => 4,
        Missile::Nest => 5,
        Missile::Coin => 6,
    }
}

fn read_missile(r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<Missile> {
    Ok(match r.u8()? {
        0 => Missile::Arrow,
        1 => Missile::Apple,
        2 => Missile::Stone,
        3 => Missile::Purse,
        4 => Missile::Net,
        5 => Missile::Nest,
        6 => Missile::Coin,
        t => anyhow::bail!("unknown Missile tag {t}"),
    })
}

fn read_effect(r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<Effect> {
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
            kind: read_missile(r)?,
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

fn write_npc_effect(w: &mut crate::save::codec::BinWriter, e: NpcEffect) {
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

fn read_npc_effect(r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<NpcEffect> {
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

fn write_action_event(w: &mut crate::save::codec::BinWriter, ev: &ActionEvent) {
    use ActionEvent as E;
    match *ev {
        E::Hit {
            tick,
            target,
            source,
            hit,
        } => {
            w.u8(0);
            w.u64(tick);
            w.usize(target);
            w.opt(source.as_ref(), |w, &s| w.usize(s));
            w.u16(hit.health);
            w.u16(hit.ko);
        }
        E::KnockedOut {
            tick,
            target,
            until,
        } => {
            w.u8(1);
            w.u64(tick);
            w.usize(target);
            w.u64(until);
        }
        E::Died { tick, target } => {
            w.u8(2);
            w.u64(tick);
            w.usize(target);
        }
        E::WokeUp { tick, target } => {
            w.u8(3);
            w.u64(tick);
            w.usize(target);
        }
        E::Tied { tick, target, by } => {
            w.u8(4);
            w.u64(tick);
            w.usize(target);
            w.usize(by);
        }
        E::PickedUp { tick, target, by } => {
            w.u8(5);
            w.u64(tick);
            w.usize(target);
            w.usize(by);
        }
        E::Dropped { tick, target, by } => {
            w.u8(6);
            w.u64(tick);
            w.usize(target);
            w.usize(by);
        }
        E::Noise {
            tick,
            pos,
            kind,
            radius,
            source,
        } => {
            w.u8(7);
            w.u64(tick);
            w.f32_pair(pos);
            w.u8(match kind {
                NoiseKind::Punch => 0,
                NoiseKind::Bowstring => 1,
                NoiseKind::ArrowImpact => 2,
                NoiseKind::BodyDrop => 3,
                NoiseKind::Sword => 4,
                NoiseKind::Cry => 5,
            });
            w.f32(radius);
            w.usize(source);
        }
        E::ArrowShot { tick, by, target } => {
            w.u8(8);
            w.u64(tick);
            w.usize(by);
            w.usize(target);
        }
        E::ArrowLanded { tick, pos, hit } => {
            w.u8(9);
            w.u64(tick);
            w.f32_pair(pos);
            w.opt(hit.as_ref(), |w, &h| w.usize(h));
        }
        E::Crouched {
            tick,
            hero,
            crouched,
        } => {
            w.u8(10);
            w.u64(tick);
            w.usize(hero);
            w.bool(crouched);
        }
        E::Cancelled { tick, hero } => {
            w.u8(11);
            w.u64(tick);
            w.usize(hero);
        }
        E::Strike {
            tick,
            by,
            target,
            slot,
            health,
            ko,
            parried,
        } => {
            w.u8(12);
            w.u64(tick);
            w.usize(by);
            w.usize(target);
            w.usize(slot);
            w.u16(health);
            w.u16(ko);
            w.bool(parried);
        }
        E::Awakened { tick, target, by } => {
            w.u8(13);
            w.u64(tick);
            w.usize(target);
            w.usize(by);
        }
        E::Stole {
            tick,
            target,
            by,
            amount,
        } => {
            w.u8(14);
            w.u64(tick);
            w.usize(target);
            w.usize(by);
            w.i32(amount);
        }
        E::Healed {
            tick,
            target,
            by,
            amount,
        } => {
            w.u8(15);
            w.u64(tick);
            w.usize(target);
            w.usize(by);
            w.i32(amount);
        }
        E::MissileLanded {
            tick,
            kind,
            pos,
            hit,
        } => {
            w.u8(16);
            w.u64(tick);
            w.u8(missile_tag(kind));
            w.f32_pair(pos);
            w.opt(hit.as_ref(), |w, &h| w.usize(h));
        }
        E::Whistled { tick, by } => {
            w.u8(17);
            w.u64(tick);
            w.usize(by);
        }
        E::Splash { tick, pos } => {
            w.u8(19);
            w.u64(tick);
            w.f32_pair(pos);
        }
        E::Exhausted { tick, sprite } => {
            w.u8(18);
            w.u64(tick);
            w.usize(sprite);
        }
    }
}

fn read_action_event(r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<ActionEvent> {
    use ActionEvent as E;
    Ok(match r.u8()? {
        0 => E::Hit {
            tick: r.u64()?,
            target: r.usize()?,
            source: r.opt(|r| r.usize())?,
            hit: Hit {
                health: r.u16()?,
                ko: r.u16()?,
            },
        },
        1 => E::KnockedOut {
            tick: r.u64()?,
            target: r.usize()?,
            until: r.u64()?,
        },
        2 => E::Died {
            tick: r.u64()?,
            target: r.usize()?,
        },
        3 => E::WokeUp {
            tick: r.u64()?,
            target: r.usize()?,
        },
        4 => E::Tied {
            tick: r.u64()?,
            target: r.usize()?,
            by: r.usize()?,
        },
        5 => E::PickedUp {
            tick: r.u64()?,
            target: r.usize()?,
            by: r.usize()?,
        },
        6 => E::Dropped {
            tick: r.u64()?,
            target: r.usize()?,
            by: r.usize()?,
        },
        7 => {
            let tick = r.u64()?;
            let pos = r.f32_pair()?;
            let kind = match r.u8()? {
                0 => NoiseKind::Punch,
                1 => NoiseKind::Bowstring,
                2 => NoiseKind::ArrowImpact,
                3 => NoiseKind::BodyDrop,
                4 => NoiseKind::Sword,
                5 => NoiseKind::Cry,
                t => anyhow::bail!("unknown NoiseKind tag {t}"),
            };
            let radius = r.f32()?;
            let source = r.usize()?;
            E::Noise {
                tick,
                pos,
                kind,
                radius,
                source,
            }
        }
        8 => E::ArrowShot {
            tick: r.u64()?,
            by: r.usize()?,
            target: r.usize()?,
        },
        9 => E::ArrowLanded {
            tick: r.u64()?,
            pos: r.f32_pair()?,
            hit: r.opt(|r| r.usize())?,
        },
        10 => E::Crouched {
            tick: r.u64()?,
            hero: r.usize()?,
            crouched: r.bool()?,
        },
        11 => E::Cancelled {
            tick: r.u64()?,
            hero: r.usize()?,
        },
        12 => E::Strike {
            tick: r.u64()?,
            by: r.usize()?,
            target: r.usize()?,
            slot: r.usize()?,
            health: r.u16()?,
            ko: r.u16()?,
            parried: r.bool()?,
        },
        13 => E::Awakened {
            tick: r.u64()?,
            target: r.usize()?,
            by: r.usize()?,
        },
        14 => E::Stole {
            tick: r.u64()?,
            target: r.usize()?,
            by: r.usize()?,
            amount: r.i32()?,
        },
        15 => E::Healed {
            tick: r.u64()?,
            target: r.usize()?,
            by: r.usize()?,
            amount: r.i32()?,
        },
        16 => E::MissileLanded {
            tick: r.u64()?,
            kind: read_missile(r)?,
            pos: r.f32_pair()?,
            hit: r.opt(|r| r.usize())?,
        },
        17 => E::Whistled {
            tick: r.u64()?,
            by: r.usize()?,
        },
        18 => E::Exhausted {
            tick: r.u64()?,
            sprite: r.usize()?,
        },
        19 => E::Splash { tick: r.u64()?, pos: r.f32_pair()? },
        t => anyhow::bail!("unknown ActionEvent tag {t}"),
    })
}
