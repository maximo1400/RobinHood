//! Guard and civilian AI: RAIL patrols, perception (sight cone, line of sight, hearing, suspicion meter) and
//! alert states (`notes/ai.md` has the Game.exe addresses and what is inferred).
//!
//! The AI owns the movement of mission NPCs (OILE civilians, BORG soldiers, TOTO PCs), each with an
//! [`orders::Mover`]. Scripts take an NPC over with `LockAI` / `Freeze` / scripted moves ([`Ai::set_locked`]): he
//! waits in `SCRIPT-DRIVEN` and goes back to his route when released.
//!
//! States are the game's `(main, substate)` pairs (`FUN_0041c130` names): [`main_state`], [`sub`].
//! Marks: [bin]/[C] read in Game.exe, [eng] the engine's own choice, with its reason.

pub mod ambush;
mod approach;
pub mod archery;
mod charge;
pub mod charly;
mod decision;
pub mod dispatch;
pub mod filter;
pub mod flee;
pub mod house;
pub mod informer;
pub mod marker;
mod money;
pub mod names;
pub mod overlay;
mod parade;
mod tactics;
pub mod patrol;
pub mod perception;
pub mod phalanx;
pub mod radio;
pub mod rail;
mod weapon;

use crate::actions::legup::{LegUp, RiderPhase};
use crate::actions::{HeardKind, NpcState, noise_type};
use crate::anim::{AnimTable, dir_from_vector};
use crate::formats::actors::ActorKind;
use crate::nav::{NavArea, NavMesh, PathPoint, Vec2};
use crate::orders::Mover;
use crate::save::codec::{Bin, BinReader, BinWriter};
use crate::scene::{Scene, Sprite, SpriteKind};
use filter::event;
use perception::{EYE_RIDER, EYE_STANDING, HALF_ANGLE, Materials, Prism, TARGET_CROUCHED, TARGET_HEIGHT, View, Y_STRETCH};
use rail::{Cmd, Cursor, Program, RailPoint};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

/// Substate codes (`FUN_0041c130`).
pub mod sub {
    pub const SLEEPING_UNCONSCIOUS: u8 = 0x02;
    pub const SLEEPING_NAPPING: u8 = 0x03;
    /// Coming round from a knockout (`0x42d5b6`, event `0xd`), view off until he is on his feet [bin].
    pub const SLEEPING_AWAKENING: u8 = 0x04;
    /// Turning to the post's facing on arrival (`0x410e2c..0x410e52`) [bin].
    pub const GOTOPOST_TURN: u8 = 0x08;
    pub const GOTOROUTE: u8 = 0x09;
    pub const ONPOST: u8 = 0x0b;
    pub const ONPOST_LOOKING_SIDEWARDS: u8 = 0x0c;
    pub const ENROUTE: u8 = 0x0d;
    pub const SCRIPT_DRIVEN: u8 = 0x0e;
    /// Started the mission inside a house (`0x4145ae`): no event of `0x424da1` moves him, not even his route [bin].
    pub const HOME_SWEET_HOME: u8 = 0x11;
    pub const LOOKING_FOR_CHARLY: u8 = 0x13;
    pub const LOOKING_SIDEWARDS_FOR_CHARLY: u8 = 0x14;
    pub const DETECTED_CHARLY: u8 = 0x15;
    pub const SYNCHRONIZING: u8 = 0x16;
    pub const SEEKING_CHARLY: u8 = 0x80;
    pub const SEEKING_CHARLY_WATCHING: u8 = 0x81;
    pub const SEEKING_DETECTED_CHARLY: u8 = 0x82;
    pub const LOOKING_SHADOW: u8 = 0x19;
    /// A child waiting where a whistle came from (`0x40c370`).
    pub const CHILD_APPROACHED_WHISTLING: u8 = 0x1a;
    pub const WONDERING_WATCHING: u8 = 0x1d;
    pub const WONDERING_LOOKING_1: u8 = 0x1e;
    pub const WONDERING_LOOKING_1_SIDEWARDS: u8 = 0x1f;
    pub const WONDERING_LOOKING_2: u8 = 0x20;
    pub const WONDERING_LOOKING_2_SIDEWARDS: u8 = 0x21;
    pub const WONDERING_LOOKING_3: u8 = 0x22;
    pub const WONDERING_LOOKING_3_SIDEWARDS: u8 = 0x23;
    /// Stung by a wasp (`0x410b86`), sight cone off.
    pub const WASP_IN_ARMOUR: u8 = 0x24;
    pub const MONEY_REACTIONTIME: u8 = 0x29;
    pub const APPROACHING_MONEY: u8 = 0x2a;
    pub const RUNNING_FOR_MONEY: u8 = 0x2b;
    pub const TAKING_MONEY: u8 = 0x2c;
    pub const BRAWL_REACTIONTIME: u8 = 0x2d;
    pub const BRAWL_APPROACHING: u8 = 0x2e;
    pub const BRAWL_HITTING: u8 = 0x2f;
    pub const BRAWL_GOTHIT: u8 = 0x30;
    pub const BRAWL_RECOVERING: u8 = 0x31;
    pub const WATCHING_FOR_MORE_MONEY: u8 = 0x32;
    pub const APPROACHING_TO_LOOT: u8 = 0x33;
    pub const LOOTING: u8 = 0x34;
    pub const ALE_REACTIONTIME: u8 = 0x35;
    pub const APPROACHING_ALE: u8 = 0x36;
    pub const DRINKING_ALE: u8 = 0x37;
    pub const ALE_AWAY: u8 = 0x38;
    pub const UNDER_NET: u8 = 0x3a;
    pub const CIVILIAN_ADMIRING_HERO: u8 = 0x3b;
    pub const CIVILIAN_ENEMY_REACTIONTIME: u8 = 0x3c;
    pub const CIVILIAN_BODY_REACTIONTIME: u8 = 0x3d;
    pub const HEARD_WHISTLING: u8 = 0x42;
    pub const WATCHING_WHISTLING: u8 = 0x43;
    pub const CHILD_APPROACHING_WHISTLING: u8 = 0x44;
    pub const SEEKING_HEARDSTEPS_REACTIONTIME: u8 = 0x47;
    pub const SEEKING_HEARDSTEPS: u8 = 0x48;
    pub const SEEKPOINT: u8 = 0x49;
    pub const SEEKPOINT_WATCHING: u8 = 0x4a;
    pub const SEEKPOINT_LOOKING_LEFT_OR_RIGHT: u8 = 0x4b;
    pub const SEEKPOINT_APPROACHING_BEGGAR: u8 = 0x4f;
    pub const SEEKPOINT_IDENTIFYING_BEGGAR_1: u8 = 0x50;
    /// Last search state (`0x4271cd`: HEY, then (3, 0x56)); upper end of `FUN_0048c620`'s range [bin].
    pub const SEEKPOINT_IDENTIFYING_BEGGAR_2: u8 = 0x51;
    pub const SEEKING_JUST_WATCHING: u8 = 0x52;
    pub const SEEKING_JUST_WATCHING_SIDEWARDS: u8 = 0x53;
    pub const BODY_REACTIONTIME: u8 = 0x6d;
    pub const SEEKING_BODY: u8 = 0x6e;
    pub const SEEKING_NET: u8 = 0x6f;
    pub const TAKING_NET: u8 = 0x70;
    pub const LOOKING_DEAD_BODY: u8 = 0x71;
    pub const AWAKENING_SLEEPER: u8 = 0x72;
    pub const ARROW_REACTIONTIME: u8 = 0x7c;
    pub const SEEKING_ARROW: u8 = 0x7d;
    pub const ARROW_JUST_WATCHING: u8 = 0x7e;
    pub const SEEKING_COMBAT_ALERT: u8 = 0x8d;
    pub const SEEKING_COMBAT_ALERT_REACTIONTIME: u8 = 0x8c;
    pub const CIVILIAN_RUNNING_TO_SOLDIER: u8 = 0x8e;
    pub const CIVILIAN_RUNNING_TO_SOLDIER_SEEN: u8 = 0x8f;
    pub const CIVILIAN_REPORT_START: u8 = 0x90;
    pub const CIVILIAN_REPORT_POINT: u8 = 0x91;
    pub const CIVILIAN_REPORT_END: u8 = 0x92;
    pub const WAIT_FOR_ALERTING_CIVILIAN: u8 = 0x93;
    pub const GET_REPORT_FROM_CIVILIAN: u8 = 0x94;
    pub const GET_ALERTING_REPORT_FROM_CIVILIAN: u8 = 0x95;
    pub const ATTACKING_REACTIONTIME_TURNING: u8 = 0x98;
    pub const ATTACKING_REACTIONTIME: u8 = 0x99;
    pub const RUNNING_TO_ENEMY: u8 = 0x9b;
    /// Looks for another enemy, then decides (`FUN_00430300`; 0x9e and 0x9f in one).
    pub const OVERVIEW: u8 = 0x9f;
    pub const SWORDFIGHT: u8 = 0xa0;
    /// Others fight, he waits for his chance, see `ai::decision`.
    pub const APPROACH_TO_OBSERVE: u8 = 0xa6;
    pub const OBSERVE: u8 = 0xa7;
    pub const OBSERVE_AND_MOVE: u8 = 0xa8;
    /// His enemy is on a ladder; there is no way to his enemy (0xfa and 0xfb have no name), see `ai::approach`.
    pub const RUNNING_TO_LADDER: u8 = 0xf6;
    pub const WAITING_AT_LADDER: u8 = 0xf7;
    pub const RUNNING_TO_LIMIT: u8 = 0xfa;
    pub const WAITING_AT_LIMIT: u8 = 0xfb;
    /// Main 4: out of the reach of a blow.
    pub const STEP_BACK: u8 = 0xec;
    /// The mounted knights' charge, see `ai::charge`.
    pub const RIDER_APPROACHING: u8 = 0xd0;
    pub const RIDER_PASSING: u8 = 0xd1;
    pub const RIDER_GETTING_DISTANCE: u8 = 0xd2;
    pub const RIDER_RETURNING: u8 = 0xd3;
    pub const GOT_HIT: u8 = 0xa9;
    pub const BOW_SHOOTING: u8 = 0xb0;
    pub const BOW_LOADING: u8 = 0xb1;
    pub const BOW_AIMING: u8 = 0xb2;
    /// The enemy is in view but out of range.
    pub const BOW_OBSERVING: u8 = 0xb3;
    pub const ARCHER_RETIRE: u8 = 0xb5;
    pub const ARCHER_RETIRE_TURN: u8 = 0xb6;
    pub const PROTECTING_WITH_SHIELD: u8 = 0xb7;
    pub const ADVANCING_WITH_SHIELD: u8 = 0xb8;
    pub const BOW_RUNNING_BEHIND_SHIELD_BEARER: u8 = 0xb9;
    pub const PHALANX: u8 = 0xbb;
    pub const RUNNING_TO_PHALANX: u8 = 0xbc;
    pub const OFFICER_GIVING_ORDERS: u8 = 0xbd;
    pub const OFFICER_GIVING_ORDERS_WAITING: u8 = 0xbe;
    /// Too proud to attack while lesser men are there.
    pub const PROUD: u8 = 0xbf;
    pub const PROUD_OVERVIEW: u8 = 0xc0;
    pub const PROUD_RETIRE: u8 = 0xc1;
    pub const PROUD_RETIRE_TURN: u8 = 0xc2;
    pub const PROUD_APPROACH: u8 = 0xc3;
    /// On the way along an `NLIP` path, and the last leg to his shooting point.
    pub const ARCHER_RUN_ON_PATH: u8 = 0xc6;
    pub const ARCHER_FINAL_SPRINT: u8 = 0xc7;
    pub const MENACING_PC_IN_COMA: u8 = 0xd9;
    pub const RUN_TO_DOOR: u8 = 0xdd;
    pub const HIDING: u8 = 0xde;
    /// An archer out of arrows on his way to a reserve.
    pub const RUN_FOR_ARROWS: u8 = 0xdf;
    pub const FLEEING_PANIC: u8 = 0xe0;
    /// Never entered by Game.exe's civilian code; only old saves hold it.
    pub const RUN_TO_ALERT_SOLDIERS: u8 = 0xe5;
    /// A forest merry man leaving the map through a `HIRN/POW ` exit (`FUN_0044d1d0`, `0x42bed2..0x42c065`).
    pub const MERRY_MAN_RUN_TO_LEAVE_MAP: u8 = 0xe8;
    pub const MERRY_MAN_LEAVE_MAP: u8 = 0xe9;
    /// Blinded by an apple (`0x42e9f3`).
    pub const APPLE_SAUCE_IN_THE_VISOR: u8 = 0xed;
    pub const SEEKING_HEARDSTEPS_PRE_REACTIONTIME: u8 = 0xf8;
    /// Stopped by `EVENT-STOP` (0x46): somebody runs up behind him.
    pub const SEEKING_GOT_STOP_EVENT: u8 = 0xfc;
    pub const GET_ALERTING_REPORT_LOOK: u8 = 0xfd;

    pub fn name(s: u8) -> &'static str {
        match s {
            GOTOROUTE => "GOTOROUTE",
            GOTOPOST_TURN => "GOTOPOST-TURN",
            SLEEPING_NAPPING => "NAPPING",
            ONPOST => "ONPOST",
            ONPOST_LOOKING_SIDEWARDS => "ONPOST-LOOKING",
            ENROUTE => "ENROUTE",
            SCRIPT_DRIVEN => "SCRIPT-DRIVEN",
            HOME_SWEET_HOME => "HOME-SWEET-HOME",
            LOOKING_SHADOW => "LOOKING-SHADOW",
            WONDERING_LOOKING_1 | WONDERING_LOOKING_2 | WONDERING_LOOKING_3 => "WONDERING-LOOKING",
            WONDERING_LOOKING_1_SIDEWARDS | WONDERING_LOOKING_2_SIDEWARDS | WONDERING_LOOKING_3_SIDEWARDS => {
                "WONDERING-LOOKING-SIDEWARDS"
            }
            WASP_IN_ARMOUR => "WASP-IN-ARMOUR",
            CIVILIAN_ADMIRING_HERO => "ADMIRING-HERO",
            SEEKPOINT => "SEEKPOINT",
            SEEKPOINT_WATCHING => "SEEKPOINT-WATCHING",
            SEEKPOINT_LOOKING_LEFT_OR_RIGHT => "SEEKPOINT-LOOKING",
            SEEKING_COMBAT_ALERT => "COMBAT-ALERT",
            SEEKING_COMBAT_ALERT_REACTIONTIME => "COMBAT-ALERT-RT",
            ATTACKING_REACTIONTIME_TURNING => "REACTIONTIME-TURNING",
            ATTACKING_REACTIONTIME => "REACTIONTIME",
            RUNNING_TO_ENEMY => "RUNNING-TO-ENEMY",
            SWORDFIGHT => "SWORDFIGHT",
            SEEKING_HEARDSTEPS_PRE_REACTIONTIME => "HEARDSTEPS",
            _ => super::names::substate(s).unwrap_or("?"),
        }
    }
}

/// Main states (`vfunc+0x10(main, sub)`).
pub mod main_state {
    /// AI switched off: asleep, or gone from the map.
    pub const NONE: u8 = 0;
    pub const DEFAULT: u8 = 1;
    pub const WONDERING: u8 = 2;
    pub const SEEKING: u8 = 3;
    pub const ATTACKING: u8 = 4;
    /// `(5, 0xd9)`, `0x42ac7d`.
    pub const MENACING: u8 = 5;
    /// `(6, 0xdd)`, `0x42be3a`.
    pub const FLEEING: u8 = 6;
}
use main_state::*;
use sub::*;

/// Suspicion meter level of `EVENT-SEES-SHADOW` (`FUN_00488f60`).
pub const METER_SHADOW: f32 = 100.0;
/// ... of `EVENT-VIEW`.
pub const METER_VIEW: f32 = 1000.0;
/// `CALL-LOOKTHERE` on seeing a body (`0x4345c1`) or an enemy (`0x4332d5`): `push 0x64` [bin].
pub const SIGHT_CALL_RADIUS: f32 = 100.0;
/// `0x439f48`.
pub const LOOK_THERE_TICKS: u64 = 100;
/// Search around a body or a lost target (`0x427776`, `0x427547`, `0x43dd52`).
pub const BODY_SEARCH_RADIUS: f32 = 300.0;
/// Look in each direction at a seek point (`0x427caf`, `0x427d5e`).
pub const SEEK_LOOK_TICKS: u64 = 20;
/// `HIRN/HOLE` records this close merge into one seek point (`[0x677438]`, `0x522070`).
pub const SEEK_MERGE_RADIUS: f32 = 10.0;
/// `[0x67758c]`, `0x43a755`.
pub const SEEK_CANDIDATE_SCORE: f32 = 1.0e6;
/// Each other searcher within this radius (`[0x677588]` = 500²) scales the visits by `[0x677584]`.
pub const SEEK_CROWD_RADIUS: f32 = 500.0;
pub const SEEK_CROWD_FACTOR: f32 = 1.2;
/// Busy time one visit adds to a seek point (`FUN_00522330(0x32)`), and its cap.
pub const SEEK_VISIT_TICKS: u64 = 5000;
pub const SEEK_BUSY_CAP_TICKS: u64 = 10_000;
/// The 4-way look at the search spot (`FUN_00521d50`, `rand() & 3`).
pub const SEEK_FALLBACK_DIRS: [&[u8]; 4] = [&[0, 3, 7, 11], &[2, 5, 10, 14], &[2, 7, 13], &[4, 10, 15]];
/// `FUN_0043a220` search flags (`[esi+0x134]`): always end with the 4-way look (`0x43ae2f`).
pub const SEEK_FLAG_LOOK_ORIGIN: u16 = 0x01;
/// Also look from the search spot: one look in the preferred direction, else the 4-way look.
pub const SEEK_FLAG_LOOK_DIRECTED: u16 = 0x02;
/// Walk between the stops (`FUN_0043d530`).
pub const SEEK_FLAG_WALK: u16 = 0x04;
/// Quick search (`0x43a822`, `0x43a988`, `0x43a9cd`, `0x43d6d2`).
pub const SEEK_FLAG_QUICK: u16 = 0x08;
/// No bark at the end (`0x43d6d2`).
pub const SEEK_FLAG_QUIET: u16 = 0x10;
/// Move the search spot through a door ahead (`FUN_0043afc0`, [`house`]).
pub const SEEK_FLAG_DOOR: u16 = 0x100;
pub const SEEK_FLAG_DEFAULT: u16 = 0x21;
pub const SEEK_FLAG_QUICK_DEFAULT: u16 = 0x29;
/// `FUN_0042c9c0`, `FUN_004303e0`.
pub const SEEK_FLAG_LOST_ENEMY: u16 = SEEK_FLAG_DOOR | SEEK_FLAG_LOOK_DIRECTED;
/// Attention ranks (`FUN_00438f80` → AI `+0x14` for a new event, `+0x10` for what he is busy with) [bin].
pub mod attention {
    pub const NOISE: u8 = 2;
    /// `0x43a2bc`, `0x43d54b`.
    pub const SEARCH: u8 = 5;
    pub const BODY: u8 = 6;
    /// Officers' calls and reports (`0x43b388`, `0x43c286`, `0x43cbd4`, `0x42d21d`).
    pub const ORDERS: u8 = 8;
    pub const FIGHT_STEPS: u8 = 9;
    /// `EVENT-VIEW`, or shot at (`0x433f9b`).
    pub const ENEMY: u8 = 10;
}
/// Comrades of a shot soldier this near look where the arrow came from (`FUN_00433f90`); the second radius
/// when he starts running there (`0x4271f4`) [bin].
pub const SHOT_CALL_RADIUS: f32 = 200.0;
pub const SHOT_RUN_CALL_RADIUS: f32 = 100.0;
/// A shot officer watches this long before he calls his men [bin].
pub const SHOT_OFFICER_TICKS: u64 = 60;
/// `0x42720b` [bin].
pub const SHOT_RUN_TICKS: u64 = 200;
/// `FUN_004139d0(pos, 0.3, 0)` [bin].
pub const SHOT_GUESS_RATIO: f32 = 0.3;
/// `SD_ARROW` (`0x4271c0`) [bin].
pub const BARK_ARROW: u8 = 0x1c;
/// Largest `dx² + dy²` of a seek point in the preferred direction.
pub const SEEK_DIR_SCORE: f32 = 65432.0;
/// `0x43a81e`.
pub const SEEK_QUICK_MIN_AVAIL: u8 = 90;
/// `[0x677580]`, `0x43a9eb`.
pub const SEEK_QUICK_MIN_RATIO: f32 = 0.1;
/// Profile `+0x36` for a quick search (`0x438eb6`).
pub const SEEK_QUICK_SKILL_MIN: u16 = 50;
/// Scaled intel (`0x438600`) to inspect beggars while searching (`0x43a2d6`).
pub const SEEK_INTEL_BEGGAR_MIN: u16 = 30;
/// Look at a beggar (`0x4280cb`).
pub const SEEK_IDENTIFY_BEGGAR_TICKS: u64 = 50;
/// `FUN_00488f60` case 1.
pub const BODY_VALUE: f32 = 24.0;
/// Kind 2, objects (`0x4894f8`).
pub const OBJECT_VALUE: f32 = 4.0;
/// Factor of a sight value before `_ftol` (`FUN_00487d00`: `[0x6774a0]`), and in the lookout posture 0x13 (`[0x677568]`).
pub const PERCEPTION_MULT: f32 = 20.0;
/// Sight value of a soldier of the other side (`0x677dcc`) [bin].
const FOE_VALUE: f32 = 16.0;
pub const PERCEPTION_LOOKOUT_MULT: f32 = 200.0;
/// Closing-in re-path timer for `0x9b`/`0x9c`/`0x9d` (`FUN_0042ef80`: `0x42fc61`, `0x42fcf2`, `0x42f967`) [bin].
pub const CHASE_REPATH_TICKS: u64 = 10;
/// `SWORDFIGHT` (`0xa0`) decision timer (`0x42ff68`, `0x42e8b5`, `0x42a59a`, `0x43db83`) [bin].
pub const SWORDFIGHT_INTERVAL_TICKS: u64 = 20;
/// Reaction to an enemy: nearer than this he decides at once (`0x4333be`), else he turns, at most so long
/// (`0x433494`), and waits (`0x429dbe`) [bin].
const REACT_AT_ONCE: f32 = 50.0;
const REACT_TURN_TICKS: u64 = 20;
const REACT_TICKS: u64 = 10;
/// [`Npc::next_act`] while his strike runs: the timer starts at its end.
const AFTER_STRIKE: u64 = u64::MAX;
/// He joins the fight within `dist[1]` + this (`0x42f6ab`) [bin].
const APPROACH_SLACK: f32 = 10.0;
/// `(4, 0xa3)`: two 3-tick timers around putting the sword away (`0x42cec9`, `0x42abd0`) [bin].
const QUIT_SWORDFIGHT_TICKS: u64 = 6;
/// `dist[3]`, 150 in every sword record, for a man without one.
const NO_SWORD_LEASH: f32 = 150.0;
/// `MENACING_PC_IN_COMA` (`0xd9`) check cadence (`0x42ad32`, `0x42adb7`, `0x42bda5`) and range (`0x42bd69`) [bin].
pub const MENACING_CHECK_TICKS: u64 = 20;
pub const MENACING_DIST: f32 = 100.0;
/// First `WONDERING-LOOKING` timer (`FUN_00416710(0x1e)`); the later ones add `rand() & 7`.
pub const WONDER_LOOK_TICKS: u64 = 30;
/// `0x42ed93`.
pub const STOP_EVENT_TICKS: u64 = 100;
/// Body turn between two wondering looks, in sixteenths (`FUN_00412f70`).
pub const WONDER_TURN_STEP: u8 = 5;
/// `0x42d91f`.
pub const WASP_AWAY_TICKS: u64 = 30;
/// Sight range after a wasp or an apple (`0x486f77`), and its growth per tick (`0x487192`).
pub const WASP_REGROW_START: u16 = 5;
pub const WASP_REGROW_STEP: u16 = 8;
/// `FUN_0042e450` case 0x1c [bin].
pub const APPLE_BLIND_TICKS: u64 = 60;
/// Look at a landed net, arrow or purse (`FUN_00433830`) [bin].
pub const NOISE_LOOK_TICKS: u64 = 50;
/// `(3, 0x52)`, `(3, 0x47)`, `(2, 0x43)` [bin].
pub const NOISE_WATCH_TICKS: u64 = 60;
/// Longest walk towards a noise (`FUN_00424d50` case 0x43) [bin].
pub const NOISE_WALK_TICKS: u64 = 200;
/// [`Npc::idle_ticks`]: bit 0 = the shadow condition held on the last sight tick, bits 8..=23 = regrowing sight
/// range (0 = normal).
const SHADOW_FLAG: u32 = 1;
/// Bit 1: the officer has given his combat order, or a soldier has run for one (AI +0x172, 0x431625, 0x4315a6).
const GAVE_ORDERS: u32 = 2;
const SIGHT_REGROW_SHIFT: u32 = 8;
const SIGHT_REGROW_MASK: u32 = 0xffff << SIGHT_REGROW_SHIFT;
/// Least melee skill (profile `+0x3e`) per strike slot (`0x6779b0`).
const STRIKE_MIN_SKILL: [u16; 9] = [0, 40, 95, 20, 20, 70, 70, 80, 80];
/// Highest drunkenness (`+0x4c0`) per strike slot (`0x6779bc`; slots 7/8 ignore it).
const STRIKE_MAX_DRUNK: [u8; 9] = [80, 50, 0, 20, 20, 0, 0, 80, 80];
/// Length of the view cone (`FUN_004c1ab0`), by day and in fog or night.
pub const RANGE_DAY: f32 = 400.0;
pub const RANGE_DARK: f32 = 300.0;
/// Cone of view modes 6/7 (`FUN_00486fa0`).
pub const TRACK_ANGLE: f32 = 0.7;
pub const TRACK_RANGE: f32 = 1.4;
/// Head turn of view modes 2 / 3, radians.
pub const LOOK_SIDE: f32 = 0.785;
/// Map distance limit in addition to sight of the officer (0x43c3c7, 0x43c44e).
const ORDER_RADIUS: f32 = 500.0;
/// Reach without a sword profile [eng]: every soldier in the missions has one.
pub const CONTACT: f32 = 40.0;

/// What the AI reports to the rest of the engine; cleared by every [`Ai::step`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AiEvent {
    ReachPoint { sprite: usize, path: usize, wp: usize },
    Detected { npc: usize, hero: usize },
    /// `npc` calls for help at map point `pos`.
    Alert { npc: usize, pos: Vec2 },
    ReachedHero { npc: usize, hero: usize },
    /// `EVENT-ADVERSARY-WEAK` (`0x38`, `0x42df51`): his opponent is exhausted.
    AdversaryWeak { npc: usize, target: usize },
    /// A search ended without result: bark `0x2d` (`SD_RETURN_POST`, `0x43d6df`).
    SearchNothingFound { npc: usize },
}

/// Level `RHSeekPoint` merged from `HIRN/HOLE` (`0x418390`, `0x521c10`, `0x522070`).
#[derive(Debug, Clone, PartialEq)]
pub struct SeekPoint {
    pub pos: Vec2,
    pub area: i16,
    pub layer: u16,
    pub dirs: Vec<u8>,
    /// Busy until this tick (`+0x14`).
    pub busy: u64,
    /// A searcher is heading for it or looking from it (`+0x39`).
    pub taken: bool,
}

impl SeekPoint {
    /// `FUN_005222e0`: visit chance in percent.
    pub fn availability(&self, now: u64) -> u8 {
        let late = self.busy.saturating_sub(now).min(SEEK_BUSY_CAP_TICKS);
        (100 - late * 100 / SEEK_BUSY_CAP_TICKS) as u8
    }

    /// `FUN_00522330(0x32)`.
    pub fn visit(&mut self, now: u64) {
        self.busy = (self.busy.max(now) + SEEK_VISIT_TICKS).min(now + SEEK_BUSY_CAP_TICKS);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeekStep {
    pub pos: Vec2,
    pub layer: u16,
    pub dirs: VecDeque<u8>,
    /// Level seek point; `None` = a look at the search spot.
    pub point: Option<usize>,
    /// He walks there or looks from it.
    pub active: bool,
    /// Building interior node `pos` lies in ([`house`]).
    pub house: Option<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Guard,
    /// Allied soldier or extra PC.
    Friendly,
    Civilian,
}

#[derive(Debug, Clone, Default)]
pub struct Npc {
    pub sprite: usize,
    pub actor: usize,
    pub role: Role,
    /// BORG `squad`, as NPC indices.
    pub squad: Vec<usize>,
    pub path: Option<usize>,
    pub path2: Option<usize>,
    pub cursor: Cursor,
    pub main: u8,
    pub sub: u8,
    /// Tick at which the current timed substate / wait ends.
    pub until: u64,
    /// Waypoint commands still to run, and how far the cursor moves when they are done (1, 2 after `Skip`, 0 after
    /// `Goto`).
    pub prog: VecDeque<Cmd>,
    pub advance: u8,
    /// Stands guard (`Post`, or no path): home position and facing.
    pub posted: bool,
    pub home: (Vec2, u8),
    pub running: bool,
    /// Head angle relative to the body (radians, + = clockwise).
    pub head: f32,
    pub tracking: bool,
    pub meter: f32,
    /// Last visibility score (0..1).
    pub score: f32,
    /// Sight flags, see `SHADOW_FLAG`.
    pub idle_ticks: u32,
    pub target: Option<usize>,
    pub last_seen: Vec2,
    pub lost: u32,
    /// Per-PC hearing edges (0x488ab4). Same byte as the old boolean (bit 0 = first PC).
    pub heard: u8,
    pub goal: Option<Vec2>,
    pub next_repath: u64,
    /// `locks != 0`.
    pub locked: bool,
    /// [`LockOwner`] bits.
    pub locks: u8,
    pub fails: u32,
    pub contact: bool,
    pub ranged: bool,
    /// Body or item (sprite) he deals with.
    pub body: Option<usize>,
    pub known: Vec<usize>,
    pub body_meter: f32,
    /// Sight meter of objects, and what those in view add to it a tick (sampled every fourth).
    pub object_meter: f32,
    pub object_input: f32,
    /// The last blows he met, newest first: strike slot + 1, 0 = none (AI `+0x288..+0x290`) [bin].
    pub blows: [u8; 3],
    /// Bodies he saw while he was at another, in that order (AI `+0x54`) [bin].
    pub bodies: Vec<usize>,
    /// Whom he will loot, nearest first (AI `+0x200`, made once at the end of 0x32) [bin].
    pub loot: Vec<usize>,
    /// Walking to a place of his choice in the fight, see `ai::tactics`.
    pub placing: u8,
    /// His opponent falters (event 0x38): the next decision is `FUN_0043db20(1)`.
    pub rushes: bool,
    /// His neighbours in the battle line, left and right (`+0x33c`, `+0x340`).
    pub beside: [Option<usize>; 2],
    /// Next tick a strike / shot may start.
    pub next_act: u64,
    /// Purse before a search of a brawl victim (0x42611c).
    pub loot_before: u16,
    /// SetAlwaysAttentive (#177), soldier +0xa2e [bin].
    pub attentive: bool,
    /// Requested stance (+0xa2d). The mover carries the actual stance (+0xa2c).
    pub weapon_wanted: bool,
    /// A charging rider's still unstruck victims (`+0x20c`).
    pub victims: Vec<usize>,
    /// `CheckFor` ([`charly`]).
    pub charly: charly::Charly,
    /// Last reaction to an enemy or missing-man report (AI `+0x2a8`, `0x43314a`, `0x43cf72`).
    pub alarmed_at: Option<u64>,
    /// The icon over his head ([`marker`]).
    pub marker: marker::Marker,
}

impl View {
    fn bound(&self, scene: &Scene) -> f32 {
        if matches!(scene.mission.mode, 2 | 4) { self.range.max(RANGE_DAY + 1.0) } else { self.range }
    }
}

impl Npc {
    fn attend(&mut self, at: Vec2) {
        (self.last_seen, self.body, self.body_meter, self.head) = (at, None, 0.0, 0.0);
    }

    pub fn napping(&self) -> bool {
        (self.main, self.sub) == (NONE, SLEEPING_NAPPING)
    }

    /// Wasps in the armour or a net leave him no ear for anything (`0x410620`).
    fn helpless(&self) -> bool {
        matches!(self.sub, WASP_IN_ARMOUR | UNDER_NET)
    }

    /// State in which `CALL-LOOKTHERE` reaches him.
    fn looks_there(&self) -> bool {
        matches!(self.main, DEFAULT | WONDERING)
            || self.main == SEEKING
                && matches!(self.sub, SEEKING_JUST_WATCHING | SEEKING_JUST_WATCHING_SIDEWARDS)
    }

    fn combat_alerted(&self) -> bool {
        matches!(self.sub, SEEKING_COMBAT_ALERT | SEEKING_COMBAT_ALERT_REACTIONTIME)
    }

    pub(crate) fn script_locked(&self) -> bool {
        self.locks & LockOwner::Script as u8 != 0
    }

    fn sight_regrow(&self) -> Option<u16> {
        let r = ((self.idle_ticks & SIGHT_REGROW_MASK) >> SIGHT_REGROW_SHIFT) as u16;
        (r > 0).then_some(r)
    }

    fn set_sight_regrow(&mut self, range: u16) {
        self.idle_ticks = (self.idle_ticks & !SIGHT_REGROW_MASK) | (u32::from(range) << SIGHT_REGROW_SHIFT);
    }

    fn take_path(&mut self, path: usize, cursor: Cursor) {
        (self.path, self.cursor, self.posted, self.fails, self.goal) = (Some(path), cursor, false, 0, None);
        self.prog.clear();
        if self.main == DEFAULT {
            self.sub = GOTOROUTE;
        }
    }
}

/// Who holds an NPC's AI lock (bits of [`Npc::locks`]); each releases only its own hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockOwner {
    /// `LockAI`, `Freeze`, scripted moves, removed / dead / tied entities.
    Script = 1,
    /// Hit reactions, knocked out, carried (`crate::actions`).
    Combat = 2,
}

#[derive(Debug, Clone, Default)]
pub struct Ai {
    /// Tick of the last [`Self::step`], the clock of the markers' expiry.
    marker_tick: u64,
    pub enabled: bool,
    /// Sight, hearing and meters; off = patrols only.
    pub perception: bool,
    /// A script runs, so grey silhouettes get revealed; without it they see heroes like everyone else [eng].
    /// Set on every step.
    pub reveals: bool,
    pub npcs: Vec<Npc>,
    pub rails: Vec<Vec<RailPoint>>,
    pub seek_points: Vec<SeekPoint>,
    pub prisms: Vec<Prism>,
    /// Walk area → the WOAW projection obstacles of its ground ([`Ai::prism_under`]).
    pub area_prism: HashMap<usize, Vec<usize>>,
    cone_cache: overlay::ConeCache,
    /// Walk areas with `layer > 0`, which have no ground at `z = 0` [bin].
    area_elevated: HashSet<usize>,
    pub materials: Materials,
    pub range: f32,
    pub forest: bool,
    pub events: Vec<AiEvent>,
    /// Barks of this tick for `audio::triggers`.
    pub radio_barks: Vec<radio::RadioBark>,
    /// An audio device reports the end of barks (`radio_bark_ended`); else `0x60` lasts `radio::REPORT_TICKS` [eng].
    pub bark_end_feedback: bool,
    pub rng: u32,
    sprite_npc: Vec<Option<usize>>,
    /// Creation ID of OILE 0 / BORG 0. Rebuilt from the level, independent of which sprites were loaded.
    first_civilian_id: u16,
    first_soldier_id: u16,
    /// Cached `FUN_00488f60` `(raw, score)` per `(observer_sprite, target_sprite)` (`item+0x10`) [bin].
    pub(crate) sight_cache: BTreeMap<(usize, usize), (f32, f32)>,
    /// Strike fatigue by sprite (`human +0x240`): −10 per choice, +50 for the chosen slot.
    pub strike_fatigue: HashMap<usize, [u16; 9]>,
    /// Heroes under `SetInvisible` (PC `+0x23e`).
    pub invisible: HashSet<usize>,
    /// Unused since save version 61, kept for its place in older files: the turns are `Actions::stances`.
    pub turn_wait: HashMap<usize, u64>,
    /// Search stops, flags and queued beggars (`[esi+0x78]`) by sprite.
    pub seek_queue: HashMap<usize, VecDeque<SeekStep>>,
    pub seek_flags: HashMap<usize, u16>,
    pub seek_beggars: HashMap<usize, VecDeque<usize>>,
    /// Reports to officers, by NPC index.
    radio: BTreeMap<usize, radio::Radio>,
    /// Bush memory of `FUN_004387e0`: NPC index → bush → 0/1/2.
    ambush: BTreeMap<usize, BTreeMap<usize, u8>>,
    /// Cheat `PAM` (`FUN_0045dce0`, `DAT_006c07de`): `FUN_0043db20` stops at `0x43e329` before any strike [bin].
    pub stupid_melee: bool,
    pub phalanx: phalanx::Phalanx,
    pub patrols: patrol::Patrols,
    /// Sword opponents `(hero, NPC)`, sprites (`+0x264`).
    pub fights: BTreeSet<(usize, usize)>,
    /// Dead or tied bodies looked at, `(NPC index, body sprite)` (`+0x230`) [bin].
    pub examined: BTreeSet<(usize, usize)>,
    /// Coin claimants remembered by each rival, indexed by NPC (+0x1dc).
    pub brawl_rivals: BTreeMap<usize, Vec<usize>>,
    /// Same-side brawl knockouts by sprite, true once claimed for looting (+0x748, +0x749).
    pub brawl_victims: BTreeMap<usize, bool>,
    /// Participants still waiting inside after an indoor encounter, by sprite.
    pub house_exits: BTreeMap<usize, house::Exit>,
    /// Chief currently relaying an event.
    active_relay: Option<usize>,
    pub archery: archery::Archery,
    pub reserves: Vec<usize>,
    pub filter: filter::FilterSlot,
    /// Sprites whose class defines `FilterAIEvent` (`actor +0x100`); refreshed every tick.
    pub filtered: HashSet<usize>,
    /// Sprites in `SCRIPT-DRIVEN` by `SetAIState(npc, 7)`.
    pub script_hold: HashSet<usize>,
    /// NPCs already sent `EVENT-LOSE-CONSCIOUSNESS` for their knock-out.
    unconscious: HashSet<usize>,
    /// Refreshed every tick.
    script_watch: BTreeMap<usize, ScriptWatch>,
    /// Events held for script-held sprites (AI `+0x178`), replayed on unlock (`0x48ad1f..0x48aee5`) [bin].
    queued_events: BTreeMap<usize, VecDeque<Queued>>,
    /// NPC index → [`attention`] rank.
    attention: BTreeMap<usize, u8>,
    /// NPCs that leave their script sequence to react.
    script_breaks: Vec<usize>,
}

/// An event for an NPC, also held in his queue while a script owns him (`FUN_00410620`) [bin].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueuedEvent {
    /// Saw, or was hit by, this hero.
    View(usize),
    /// Game.exe noise type `ty`.
    Noise { pos: Vec2, ty: u8, radius: f32 },
    Apple { pos: Vec2 },
    /// Downed or netted sprite.
    Body(usize),
    LookThere { pos: Vec2 },
    CombatAlert { pos: Vec2 },
    /// Hit by an arrow shot from `pos`.
    Shot { pos: Vec2, layer: u16 },
    /// Ale or coin.
    Item(usize),
    Shadow { hero: usize, pos: Vec2 },
    /// A hero is about to punch or strangle him.
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Queued {
    pub ev: QueuedEvent,
    /// Passed on by a patrol chief (event `+0x28`): he handles it himself.
    pub relayed: bool,
}

impl PartialEq<QueuedEvent> for Queued {
    fn eq(&self, ev: &QueuedEvent) -> bool {
        self.ev == *ev
    }
}

impl QueuedEvent {
    /// Save tag, event id (`FUN_0041f540`), sprite and map point.
    fn parts(&self) -> (u8, u8, Option<usize>, Option<Vec2>) {
        match *self {
            Self::View(s) => (0, event::VIEW, Some(s), None),
            Self::Noise { pos, .. } => (1, event::HEAR, None, Some(pos)),
            Self::Apple { pos } => (2, event::APPLE, None, Some(pos)),
            Self::Body(s) => (3, event::SEESBODY, Some(s), None),
            Self::LookThere { pos } => (4, event::CALL_LOOKTHERE, None, Some(pos)),
            Self::CombatAlert { pos } => (5, event::CALL_COMBAT_ALERT, None, Some(pos)),
            Self::Shot { pos, .. } => (6, event::GET_ARROW, None, Some(pos)),
            Self::Item(s) => (7, event::SEESOBJECT, Some(s), None),
            Self::Shadow { hero, pos } => (8, event::SEES_SHADOW, Some(hero), Some(pos)),
            Self::Stop => (9, event::STOP, None, None),
        }
    }

    pub fn id(&self) -> u8 {
        self.parts().1
    }

    /// The sprite a script filter gets as P0.
    pub fn source(&self) -> Option<usize> {
        self.parts().2
    }
}

impl Bin for QueuedEvent {
    fn write(&self, w: &mut BinWriter) {
        let (tag, _, sprite, pos) = self.parts();
        w.u8(tag);
        if let Some(s) = sprite {
            w.usize(s);
        }
        if let Some(p) = pos {
            w.f32_pair(p);
        }
        match *self {
            Self::Noise { ty, radius, .. } => {
                w.u8(ty);
                w.f32(radius);
            }
            Self::Shot { layer, .. } => w.u16(layer),
            _ => {}
        }
    }

    fn read(r: &mut BinReader<'_>) -> anyhow::Result<QueuedEvent> {
        Ok(match r.u8()? {
            0 => Self::View(r.usize()?),
            1 => Self::Noise { pos: r.f32_pair()?, ty: r.u8()?, radius: r.f32()? },
            2 => Self::Apple { pos: r.f32_pair()? },
            3 => Self::Body(r.usize()?),
            4 => Self::LookThere { pos: r.f32_pair()? },
            5 => Self::CombatAlert { pos: r.f32_pair()? },
            6 => Self::Shot { pos: r.f32_pair()?, layer: r.u16()? },
            7 => Self::Item(r.usize()?),
            8 => Self::Shadow { hero: r.usize()?, pos: r.f32_pair()? },
            9 => Self::Stop,
            t => anyhow::bail!("bad queued script event {t}"),
        })
    }
}

/// What an NPC a script holds does with an event: `FUN_00410620` looks at the AI lock `+0x1c4` and its queue
/// flag `+0x1c5` [bin].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptWatch {
    /// Locked, queue flag clear: lost.
    Drop,
    /// Locked with the queue flag: kept for the unlock.
    Queue,
    /// Busy with a sequence but not locked: he reacts at once, the sequence loses him.
    React,
    /// Walking in a sequence: like `Queue`, he may still be off the map [eng]; only `EVENT-STOP` stops him [bin].
    Walk,
}

impl Bin for ScriptWatch {
    fn write(&self, w: &mut BinWriter) {
        w.u8(*self as u8);
    }

    fn read(r: &mut BinReader<'_>) -> anyhow::Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Drop,
            1 => Self::Queue,
            2 => Self::React,
            3 => Self::Walk,
            k => anyhow::bail!("bad script watch {k}"),
        })
    }
}

/// Visibility factor of a hero for enemies (profile `+0x92` forest / `+0x90` town).
pub fn hero_visibility(label: &str, forest: bool) -> f32 {
    let is = |names: &[&str]| {
        names.iter().any(|n| label.get(..n.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(n)))
    };
    let (f, t) = if is(&["will"]) {
        (200.0, 200.0)
    } else if is(&["friar", "tuck", "lady", "marian"]) {
        (50.0, 100.0)
    } else if is(&["robin"]) {
        (100.0, 80.0)
    } else {
        (100.0, 100.0)
    };
    if forest { f } else { t }
}

/// Runs `f` with the AI of `scene` taken out of it.
pub fn with_ai<T>(scene: &mut Scene, f: impl FnOnce(&mut Ai, &mut Scene) -> T) -> T {
    let mut ai = std::mem::take(&mut scene.ai);
    let result = f(&mut ai, scene);
    scene.ai = ai;
    result
}

/// Look time at a queued beggar (`0x4280cb`).
fn identify_ticks(scene: &Scene, b: usize) -> u64 {
    if scene.is_disguised(b) { crate::actions::disguise::IDENTIFY_DISGUISED_TICKS } else { SEEK_IDENTIFY_BEGGAR_TICKS }
}

fn knocked_out(scene: &Scene, sprite: usize) -> bool {
    scene.actions.npcs.get(&sprite).is_some_and(|n| matches!(n.state, NpcState::KnockedOut { .. }))
}

fn drunkenness(scene: &Scene, sprite: usize) -> u8 {
    scene.actions.npcs.get(&sprite).map_or(0, |n| n.drunk)
}

fn rides(scene: &Scene, sprite: usize) -> bool {
    scene.actions.npcs.get(&sprite).is_some_and(|n| n.rider)
}

fn on_hands(s: &Sprite) -> bool {
    let legup = s.motion.as_deref().and_then(|m| m.climb.legup.as_ref());
    matches!(legup, Some(LegUp::Rider { phase: RiderPhase::OnHands, .. }))
}

fn inside(s: &Sprite) -> bool {
    s.motion.as_deref().is_some_and(|m| m.climb.inside)
}

fn hero_up(scene: &Scene, h: usize) -> bool {
    !scene.sprites[h].hidden && !scene.hero_down(h)
}

fn facing(s: &Sprite) -> u8 {
    s.motion.as_deref().map_or(0, |m| m.dir)
}

fn layer_of(s: &Sprite) -> Option<u16> {
    s.motion.as_deref().map(|m| m.layer)
}

/// Hero feet and footstep radius stay fixed until movers and actions advance after AI.
struct HeroStimulus {
    sprite: usize,
    feet: [f32; 3],
    target: [f32; 3],
    plane: Option<usize>,
    noise: f32,
    heard_bit: u8,
}

impl Ai {
    pub fn attach(scene: &mut Scene, rhm: &[u8]) -> Ai {
        let reserves = scene.mission.raw.iter().find(|c| c.tag == "CAVE").map(|c| archery::reserves(&c.data));
        let seed = scene.mission_name.bytes().fold(0x1234_5678u32, |h, b| h.rotate_left(5) ^ u32::from(b));
        // Actor +0xc counts from zero (0x4bed09, 0x462063). One projectile (0x4bf184)
        // and 30 objects (0x4e27a0) precede FLIM, TUPO, POUF, OILE, TOTO and BORG.
        // SCOT only records slots here. The party is created later (0x4c2761) [bin + data].
        let first_civilian_id = 31 + scene.level.elements.len() + scene.level.patches.len()
            + scene.mission.patches.len();
        let first_soldier_id = first_civilian_id
            + scene.actors.iter().filter(|a| matches!(a.kind, ActorKind::Civilian | ActorKind::Pc)).count();
        let mut ai = Ai {
            first_civilian_id: first_civilian_id as u16,
            first_soldier_id: first_soldier_id as u16,
            enabled: true,
            perception: true,
            rails: rail::read_rails(rhm).unwrap_or_default(),
            seek_points: build_seek_points(&scene.mission.seek_points),
            prisms: scene.level.obstacles.iter().map(Prism::new).collect(),
            area_prism: area_prisms(scene),
            sprite_npc: vec![None; scene.sprites.len()],
            materials: Materials::new(&scene.level),
            reserves: reserves.unwrap_or_default(),
            range: if scene.mission.mode & 6 != 0 { RANGE_DARK } else { RANGE_DAY },
            forest: scene.level.forest,
            rng: seed | 1,
            ..Ai::default()
        };
        let areas = scene.nav.iter().flat_map(|nav| nav.areas.iter().enumerate());
        ai.area_elevated = areas.filter(|(_, area)| area.layer > 0).map(|(a, _)| a).collect();
        // Binds actors to sprites like `script::world::World::from_scene`: BOYZ chunk order, same position.
        let mut used = vec![false; scene.sprites.len()];
        let mut borg_npc: HashMap<usize, usize> = HashMap::new();
        for chunk in &scene.mission.actor_chunks {
            let kind = match chunk.tag.as_str() {
                "OILE" => ActorKind::Civilian,
                "TOTO" => ActorKind::Pc,
                "BORG" => ActorKind::Soldier,
                _ => continue,
            };
            for (actor, a) in scene.actors.iter().enumerate().filter(|(_, a)| a.kind == kind) {
                let pos = (a.x as i32, a.y as i32);
                let mut sprites = scene.sprites.iter().enumerate();
                let Some((sprite, _)) =
                    sprites.find(|&(i, s)| !used[i] && s.kind == SpriteKind::Actor && s.pos == pos)
                else {
                    continue;
                };
                used[sprite] = true;
                let role = match a.kind {
                    ActorKind::Soldier if !a.ally => Role::Guard,
                    ActorKind::Civilian => Role::Civilian,
                    _ => Role::Friendly,
                };
                if a.kind == ActorKind::Soldier {
                    borg_npc.insert(a.index, ai.npcs.len());
                }
                let valid = |p: Option<u16>| p.map(usize::from).filter(|&p| ai.rails.get(p).is_some_and(|r| !r.is_empty()));
                let profile = a.rhs.as_deref().unwrap_or_default().to_ascii_lowercase();
                let npc = Npc {
                    sprite,
                    actor,
                    role,
                    path: valid(a.path),
                    path2: valid(a.path2),
                    main: DEFAULT,
                    sub: ONPOST,
                    advance: 1,
                    home: ((a.x as f32, a.y as f32), a.facing),
                    ranged: profile.starts_with("archer") || profile.starts_with("crossbow"),
                    ..Npc::default()
                };
                ai.npcs.push(npc);
            }
        }
        for i in 0..ai.npcs.len() {
            let Npc { sprite, actor, path, .. } = ai.npcs[i];
            ai.sprite_npc[sprite] = Some(i);
            let a = &scene.actors[actor];
            let s = &mut scene.sprites[sprite];
            let p = (a.x as f32, a.y as f32);
            let nav = scene.nav.as_ref();
            let area = nav.and_then(|n| {
                n.area_of(p, a.area as i32, a.layer).or_else(|| n.resolve(p, Some(a.layer), 32).map(|r| r.0))
            });
            let layer = area.zip(nav).map_or(a.layer, |(ar, n)| n.areas[ar].layer);
            let anim = crate::scene::initial_anim(s.object(), a.action).unwrap_or(s.anim);
            let group = AnimTable::new(s.object()).group(s.object(), anim, a.facing).unwrap_or(s.group);
            (s.walk, s.anim, s.group) = (None, anim, group);
            s.motion = Some(Box::new(Mover::new(p, area, layer, a.facing, anim, group)));
            let near = path.map(|path| ai.reentry(path, p, None));
            let n = &mut ai.npcs[i];
            n.squad = a.squad.iter().filter_map(|b| borg_npc.get(&usize::from(*b)).copied()).collect();
            n.posted = near.is_none();
            if let Some(c) = near {
                n.cursor = c;
            }
            // Civilian and soldier initial actions (FUN_00414550 [bin]).
            match a.action {
                0x30 => (n.main, n.sub) = (NONE, SLEEPING_UNCONSCIOUS),
                // 0x4147d4: view mode 0, standing idle 162, overhead indicator 4 [bin].
                0xa2 => (n.main, n.sub) = (NONE, SLEEPING_NAPPING),
                // Start ONPOST even with a route. The first duty tick must keep the
                // nearest waypoint, not advance past it as after a waypoint wait.
                0x9f | 0x10e => n.advance = 0,
                _ if !n.posted => n.sub = GOTOROUTE,
                _ => {}
            }
        }
        ai
    }

    /// Where the duty function `FUN_00411a00` puts him back on `path` (`0x411b06..0x411e4a`) [bin]: the nearest
    /// waypoint k (`0x411be4..0x411cbe`, `FUN_005505b0`), or one step on (`FUN_005505c0`) when k is not the path's
    /// last point and he stands within 10 px of it (`[0x677438]`) or the leg to the next point (`FUN_00550fd0`)
    /// turns back towards him (`(k − p)·(next − k) < 0`, `[0x677488]`). A new path starts from waypoint 0, forward
    /// (`FUN_00550f60`).
    fn reentry(&self, path: usize, p: Vec2, from: Option<Cursor>) -> Cursor {
        let k = self.nearest_waypoint(path, p);
        let pts = &self.rails[path];
        let mut c = from.unwrap_or_default();
        c.goto(k);
        if k + 1 < pts.len() {
            let next = if k == 0 || c.forward { k + 1 } else { k - 1 };
            let (a, b) = (pts[k].pos, pts[next].pos);
            let dot = (a.0 - p.0) * (b.0 - a.0) + (a.1 - p.1) * (b.1 - a.1);
            if dist(a, p) < 10.0 || dot < 0.0 {
                c.advance(pts.len());
            }
        }
        c
    }

    fn nearest_waypoint(&self, path: usize, p: Vec2) -> usize {
        let d = |pt: &RailPoint| dist(pt.pos, p);
        let points = self.rails[path].iter().enumerate();
        points.min_by(|a, b| d(a.1).total_cmp(&d(b.1))).map_or(0, |(i, _)| i)
    }

    pub fn npc_of(&self, sprite: usize) -> Option<usize> {
        // A manually assembled AI can also have sprites beyond the attached scene.
        match self.sprite_npc.get(sprite) {
            Some(&i) => i,
            None => self.npcs.iter().rposition(|n| n.sprite == sprite),
        }
    }

    /// `SetInvisible(pc, on)` (`0x489021`).
    pub fn set_invisible(&mut self, sprite: usize, on: bool) {
        if on {
            self.invisible.insert(sprite);
        } else {
            self.invisible.remove(&sprite);
        }
    }

    pub fn is_invisible(&self, sprite: usize) -> bool {
        self.invisible.contains(&sprite)
    }

    /// [`Self::set_lock`] of the script.
    pub fn set_locked(&mut self, sprite: usize, locked: bool) {
        self.set_lock(sprite, LockOwner::Script, locked);
    }

    pub fn set_script_watch(&mut self, sprite: usize, watch: Option<ScriptWatch>) {
        match watch {
            Some(w) => self.script_watch.insert(sprite, w),
            None => self.script_watch.remove(&sprite),
        };
    }

    pub fn take_script_breaks(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.script_breaks)
    }

    /// Takes (`on`) or releases `owner`'s hold on this sprite's AI.
    pub fn set_lock(&mut self, sprite: usize, owner: LockOwner, on: bool) {
        if let Some(i) = self.npc_of(sprite) {
            let n = &mut self.npcs[i];
            if on {
                n.locks |= owner as u8;
            } else {
                n.locks &= !(owner as u8);
            }
            n.locked = n.locks != 0;
        }
    }

    /// Alert level `human+0x658` (`SetState` `0x4351be..0x435309`, `FUN_00413640` `0x413640..0x413795`) [bin]:
    /// 0 for `NONE`, `DEFAULT`, and `(WONDERING, UNDER_NET)`; 1 for `WONDERING` (other), `SEEKING`, `MENACING`,
    /// `FLEEING`; 2 for `ATTACKING`. AlwaysAttentive floors the result at 1 (0x41376e).
    pub(crate) fn alert_level(n: &Npc) -> i32 {
        match n.main {
            NONE | DEFAULT => i32::from(n.attentive),
            WONDERING if n.sub == UNDER_NET => i32::from(n.attentive),
            ATTACKING => 2,
            _ => 1,
        }
    }

    /// Actor creation ID (`actor+0xc`, `0x462063`, `0x4bed09`, `0x4c1d86` OILE, `0x4c1e5e` BORG) [bin].
    pub(super) fn actor_id(&self, scene: &Scene, i: usize) -> u16 {
        let a = &scene.actors[self.npcs[i].actor];
        let base = if a.kind == ActorKind::Civilian { self.first_civilian_id } else { self.first_soldier_id };
        base.wrapping_add(a.index as u16)
    }

    /// `GetAlertState` (#124: `human+0x658`, `0x413640..0x413795`, `0x4351be..0x435309`) and `GetAIState` (#126:
    /// main state) [bin]; `None` while a script holds the NPC, whose own values then stand.
    pub fn script_state(&self, sprite: usize) -> Option<(i32, i32)> {
        let n = &self.npcs[self.npc_of(sprite)?];
        if !self.enabled || n.script_locked() {
            return None;
        }
        Some((Self::alert_level(n), i32::from(n.main)))
    }

    pub fn is_locked(&self, sprite: usize) -> bool {
        self.npc_of(sprite).is_some_and(|i| self.npcs[i].locked)
    }

    /// `FUN_0048c4d0`: a body killed where it lay is news again; a patrol whose last shared event was this body
    /// still passes it by [bin].
    pub fn forget_body(&mut self, sprite: usize) {
        for n in &mut self.npcs {
            n.known.retain(|&k| k != sprite);
        }
    }

    /// The KO meter has run out. A soldier drops what he was doing and comes round (`(0, 4)`, `0x42d5b6..0x42d620`
    /// [bin]); [`Ai::step`] goes on once he stands. A civilian has no answer to that event
    /// (table `0x40d118`) and keeps his state [bin]; one placed unconscious goes to his duty [eng], or he would lie
    /// there for good.
    pub(crate) fn on_wake(&mut self, sprite: usize) {
        self.forget_known(sprite);
        let brawl = self.brawl_victims.remove(&sprite).is_some();
        let Some(i) = self.npc_of(sprite) else { return };
        let n = &self.npcs[i];
        if n.role != Role::Civilian && n.sub != SCRIPT_DRIVEN {
            let n = &mut self.npcs[i];
            (n.goal, n.target, n.body, n.tracking, n.head, n.meter, n.body_meter) =
                (None, None, None, false, 0.0, 0.0, 0.0);
            n.prog.clear();
            self.set(i, NONE, SLEEPING_AWAKENING, 0);
        } else if brawl || matches!(n.sub, SLEEPING_UNCONSCIOUS | SLEEPING_NAPPING) {
            self.npcs[i].body = None;
            let duty = if self.npcs[i].posted { ONPOST } else { GOTOROUTE };
            self.set(i, DEFAULT, duty, 0);
        }
    }

    /// Takes the BORG alert route `path2`, once and for good (AI `+0x22f`, `0x44cae0`, `0x424db6`, `0x42a2f3`)
    /// [bin]. On duty he sets out at once; otherwise it is the route he returns to.
    fn take_alert_path(&mut self, scene: &Scene, i: usize) -> bool {
        let Some(alert) = self.npcs[i].path2.take() else { return false };
        let c = self.reentry(alert, self.pos(scene, i), None);
        let n = &mut self.npcs[i];
        if n.main == DEFAULT {
            n.take_path(alert, c);
        } else {
            (n.path, n.cursor, n.posted, n.fails) = (Some(alert), c, false, 0);
        }
        true
    }

    /// Everybody reacts to `sprite` again: a recycled prop, or a comrade back on his feet.
    pub fn forget_known(&mut self, sprite: usize) {
        self.forget_body(sprite);
        self.examined.retain(|&(_, b)| b != sprite);
        let about = |e: &QueuedEvent| matches!(*e, QueuedEvent::Item(s) | QueuedEvent::Body(s) if s == sprite);
        self.patrols.last_event.retain(|_, e| !about(e));
    }

    /// Drops recycled props and comrades back on their feet from what `i` knows.
    fn prune_known(&mut self, scene: &Scene, i: usize) {
        if self.npcs[i].known.is_empty() {
            return;
        }
        let seeking = self.seek_queue.contains_key(&self.npcs[i].sprite);
        self.npcs[i].known.retain(|&s| {
            let sprite = scene.sprites.get(s);
            if sprite.is_some_and(|s| s.kind == SpriteKind::Hero) {
                true // a sighting (`informer_sight`)
            } else if let Some(n) = scene.actions.npcs.get(&s) {
                n.down()
                    || n.netted.is_some()
                    || n.carried_by.is_some()
                    || (sprite.is_some_and(|sp| sp.hidden) && scene.npc_disabled(s))
                    || (seeking && scene.world.beggars.is_beggar(s))
            } else {
                scene.item_present(s)
            }
        });
    }

    /// The CRT `rand()`.
    fn next_rand(&mut self) -> u16 {
        self.rng = self.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.rng >> 16) & 0x7fff) as u16
    }

    /// `rand() % 100 + 1` (`FUN_00419c50`).
    fn roll(&mut self) -> u8 {
        (self.next_rand() % 100 + 1) as u8
    }

    /// 3D point of a sprite's feet (`FUN_0055f290`).
    pub fn point3(&self, scene: &Scene, si: usize) -> [f32; 3] {
        self.ground_point(scene, si).0
    }

    fn ground_point(&self, scene: &Scene, si: usize) -> ([f32; 3], Option<usize>) {
        let s = &scene.sprites[si];
        let Some(m) = s.motion.as_deref() else { return ([s.pos.0 as f32, s.pos.1 as f32, 0.0], None) };
        let plane = self.mover_prism(scene, m);
        (plane.map_or([m.pos.0, m.pos.1, 0.0], |k| self.prisms[k].lift(m.pos)), plane)
    }

    /// [`Self::prism_under`] `m`; crossing a doorway (`0x46d6a4` [bin]), that of the transit's end in his area.
    fn mover_prism(&self, scene: &Scene, m: &Mover) -> Option<usize> {
        let area = Self::ground_area(scene, m);
        self.prism_under(area, m.pos).or_else(|| {
            let transit = m.climb.transit.as_ref()?;
            let end = transit.end();
            let at = if Some(end.area) == area { end } else { m.path.get(transit.end_idx().checked_sub(1)?)? };
            self.prism_under(area.filter(|&a| a == at.area), at.pos)
        })
    }

    /// Walk area `m` stands on; looked up when a script put him there without one.
    pub fn ground_area(scene: &Scene, m: &Mover) -> Option<usize> {
        m.area.or_else(|| scene.nav.as_ref()?.locate(m.pos, Some(m.layer)))
    }

    /// The projection obstacle under map point `p` of walk area `area` (`sprite+0xec`, `FUN_0057d800`): the
    /// highest whose top covers the point; `None` = plain ground at z 0. On elevated layers the nearest one
    /// otherwise, as the original keeps the last one (`0x462aa0` / `0x46d6a4`) [bin].
    pub fn prism_under(&self, area: Option<usize>, p: Vec2) -> Option<usize> {
        let a = area?;
        let list = self.area_prism.get(&a)?;
        let z = |k: usize| self.prisms[k].zmax;
        let covers = |k: &usize| self.prisms.get(*k).is_some_and(|o| o.covers_screen(p));
        let on_top = list.iter().copied().filter(covers).max_by(|&x, &y| z(x).total_cmp(&z(y)));
        on_top.or_else(|| {
            if !self.area_elevated.contains(&a) {
                return None;
            }
            list.iter().copied()
                .filter_map(|k| {
                    let o = self.prisms.get(k)?;
                    (!o.screen.is_empty()).then(|| (k, perception::dist_sq_to_poly(p, &o.screen)))
                })
                .min_by(|&(x, dx), &(y, dy)| dx.total_cmp(&dy).then_with(|| z(y).total_cmp(&z(x))))
                .map(|(k, _)| k)
        })
    }

    /// 3D point of map point `p` on the ground of walk area `area` (`FUN_0055f290`).
    pub fn lift_in(&self, area: Option<usize>, p: Vec2) -> [f32; 3] {
        self.prism_under(area, p).map_or([p.0, p.1, 0.0], |k| self.prisms[k].lift(p))
    }

    /// Eye point of character `si` by posture (`FUN_00478c20`) [bin].
    pub fn eye_point(&self, scene: &Scene, si: usize) -> [f32; 3] {
        let f = self.point3(scene, si);
        let h = if scene.is_down(si) {
            perception::EYE_LYING
        } else if on_hands(&scene.sprites[si]) {
            perception::EYE_HANDS
        } else if scene.crouched(si) {
            TARGET_CROUCHED
        } else if rides(scene, si) {
            EYE_RIDER
        } else {
            EYE_STANDING
        };
        [f[0], f[1], f[2] + h]
    }

    /// Modes 6/7 steer the head towards the lifted target, independently of
    /// the sprite facing (0x487390..0x48761f, limits at 0x486570/58f) [bin].
    fn track_head(&mut self, scene: &Scene, i: usize) {
        let n = &self.npcs[i];
        if !n.tracking || scene.npc_bent(n.sprite) {
            return;
        }
        let to = if let Some(h) = n.target.filter(|&h| n.lost == 0 && !scene.sprites[h].hidden) {
            self.point3(scene, h)
        } else {
            let layer = self.place_layer(scene, i, n.last_seen);
            let area = scene.nav.as_ref().and_then(|nav| nav.locate(n.last_seen, Some(layer)));
            self.lift_in(area, n.last_seen)
        };
        let from = self.point3(scene, n.sprite);
        let (dx, dy) = (to[0] - from[0], (to[1] - from[1]) * Y_STRETCH);
        let step = std::f32::consts::FRAC_PI_8;
        let body = f32::from(facing(&scene.sprites[n.sprite])) * step;
        let offset = if dx == 0. && dy == 0. { 0. } else { dx.atan2(-dy) - body };
        let angle = offset.sin().atan2(offset.cos()).clamp(-0.8, 0.8);
        self.npcs[i].head = n.head + (angle - n.head).clamp(-step, step);
    }

    /// The current view of NPC `i` (`FUN_00486fa0`).
    pub fn view(&self, scene: &Scene, i: usize) -> View {
        let n = &self.npcs[i];
        let f = self.point3(scene, n.sprite);
        let mut range = n.sight_regrow().map_or(self.range, |r| f32::from(r).min(self.range));
        let mut half = HALF_ANGLE;
        // View mode 4 of posture 0x13: half the circle, straight ahead.
        let actor = scene.actions.npcs.get(&n.sprite);
        let bent = actor.is_some_and(|a| a.bent);
        if bent {
            half = archery::BENT_HALF_ANGLE;
        } else if n.tracking || (MONEY_REACTIONTIME..=TAKING_MONEY).contains(&n.sub) {
            (half, range) = (HALF_ANGLE * TRACK_ANGLE, range * TRACK_RANGE);
        }
        let rider = actor.is_some_and(|a| a.rider);
        if rider {
            range *= TRACK_RANGE;
        }
        let drunk = actor.map_or(0, |a| a.drunk);
        if drunk > 0 {
            // `0x487805..0x487973`: four phases, advanced every tick.
            let t = scene.actions.now as f64;
            let phase = |step: f64| (t * step) % std::f64::consts::TAU;
            let d = f64::from(drunk) * 0.01;
            let (p0, p1, p2, p3) = (phase(0.1), phase(0.076_34), phase(0.123_21), phase(0.045_46));
            range *= (1.0 - d * ((p0.cos() + p1.sin()) * 0.1 + 0.6)) as f32;
            half = (half * (1.0 - d * ((p2.sin() + p3.cos()) * 0.1 + 0.2)) as f32).min(0.95);
        }
        let dir = facing(&scene.sprites[n.sprite]);
        View {
            eye: [f[0], f[1], f[2] + if rider { EYE_RIDER } else { EYE_STANDING }],
            facing: dir,
            angle: f32::from(dir) * std::f32::consts::TAU / 16.0 + if bent { 0.0 } else { n.head },
            half_angle: half,
            range: if n.napping() { 0.0 } else { range },
        }
    }

    fn sight_blockers<'a>(&self, scene: &'a Scene) -> (impl Fn(usize) -> bool + Copy + use<'a>, Vec<Prism>) {
        let patched = self.prisms.len() == scene.level.obstacles.len();
        let carts = scene.world.carts.sight_obstacles().iter().map(Prism::new).collect();
        (move |k| !patched || scene.world.patches.is_obstacle_enabled(k), carts)
    }

    fn sight_reach(&self, scene: &Scene, v: View, plane: Option<&Prism>, layer: u16, carts: &[Prism]) -> f32 {
        // `FUN_0048db80`: the reach on the target's plane, longer at night when the cone covers a visible lamp.
        // The score below still divides by the plain range `+0x6cc` [bin].
        let eye_height = plane.map_or(v.eye[2], |p| p.height_above_top(v.eye));
        let mut reach = perception::plane_reach(v.range, eye_height);
        if matches!(scene.mission.mode, 2 | 4) && reach > 0.0 && reach < RANGE_DAY {
            let enabled = |k| self.prisms.len() != scene.level.obstacles.len() || scene.world.patches.is_obstacle_enabled(k);
            let probes = perception::light_probes(&v, reach, |x, y| plane.map_or(0.0, |p| p.top.at(x, y)));
            let lit = |c: Vec2| {
                let mut at = self.lift_in(scene.nav.as_ref().and_then(|n| n.locate(c, Some(layer))), c);
                at[2] += 0.1;
                perception::line_of_sight(&self.prisms, enabled, carts, v.eye, at)
            };
            let lamps = perception::lamps(&scene.level, scene.mission.mode, layer);
            reach = perception::lit_effective_range(&probes, lamps, lit, reach, RANGE_DAY);
        }
        reach
    }

    /// #225 `SetSightRange` (`0x57ae60`): the level's range `+0x4cc0` and every NPC's maximum and current range
    /// (`+0x6c0` / `+0x6c2`, `0x48ebe0`), which also ends a regrowth after blindness [bin].
    pub fn set_sight_range(&mut self, range: u16) {
        self.range = f32::from(range);
        for n in &mut self.npcs {
            n.set_sight_regrow(0);
        }
    }

    /// Visibility score (0..1) of sprite `h` for NPC `i` (`FUN_00489680`, `FUN_00489d00`).
    pub fn visibility(&self, scene: &Scene, i: usize, h: usize) -> f32 {
        self.visibility_from(scene, i, h, &mut None, None)
    }

    fn visibility_from(
        &self, scene: &Scene, i: usize, h: usize, view: &mut Option<View>, hero: Option<&HeroStimulus>,
    ) -> f32 {
        let n = &self.npcs[i];
        let sp = &scene.sprites[h];
        // Nobody outdoors sees into or out of a building (`0x489710..0x4897a4`; see [`house`]), and nobody sees a
        // hero in the postures 0x15..0x17 (`FUN_00489680`): the ambush poses of the mission start and the
        // scripted posture 0x17 of `SetPosture(pc, 100)` [bin].
        if n.napping()
            || n.helpless()
            || inside(&scene.sprites[n.sprite])
            || inside(sp)
            || scene.ambush_posture(h)
            || scene.contest_posture(h)
        {
            return 0.0;
        }
        let h_pos = sp.motion.as_deref().map_or((sp.pos.0 as f32, sp.pos.1 as f32), |m| m.pos);
        // Projection leaves x unchanged, and lamps can extend reach only as far as day range.
        // Reject distant targets before locating the observer on the nav mesh. Tracking and
        // riding can each extend range once. Regrowth and drunkenness only shorten it.
        let bound = (self.range * TRACK_RANGE * TRACK_RANGE).max(RANGE_DAY + 1.0);
        if (h_pos.0 - self.pos(scene, i).0).abs() > bound {
            return 0.0;
        }
        let v = *view.get_or_insert_with(|| self.view(scene, i));
        let max_range = v.bound(scene);
        let dx = h_pos.0 - v.eye[0];
        if dx * dx > max_range * max_range {
            return 0.0;
        }
        let (t, plane) = match hero {
            Some(hero) => (hero.feet, hero.plane),
            None => self.ground_point(scene, h),
        };
        let plane = plane.map(|p| &self.prisms[p]);
        let dy = (t[1] - v.eye[1]) * Y_STRETCH;
        if dx * dx + dy * dy > max_range * max_range {
            return 0.0;
        }
        let d_ground = dist(self.pos(scene, i), h_pos);
        let fighting = n.main == ATTACKING && n.target == Some(h) && d_ground <= 60.0;
        if let Some(b) = scene.bush_hidden(h) {
            // In a bush: only a guard fighting him, or one looking at that very bush, sees him [eng]: hiding in
            // bushes is the engine's own.
            let checking = self.checked_bush(scene, i) == Some(b) && d_ground <= ambush::AMBUSH_FIND_DIST;
            if !fighting && !checking {
                return 0.0;
            }
        }
        let forest_friendly = self.forest && !self.sheriff_side(scene, i);
        let target = hero.map_or_else(|| Self::sight_target(scene, h, t), |h| h.target);
        // Ordinary sight needs the cone even when a lamp extends its reach.
        // Reject it before building cart prisms or testing lights. The forest
        // allies below use their own front/near rules.
        let cone = if forest_friendly {
            None
        } else {
            let Some(d) = v.in_cone(target) else { return 0.0 };
            Some(d)
        };
        let (enabled, carts) = self.sight_blockers(scene);
        let reach = self.sight_reach(scene, v, plane, plane.and(layer_of(sp)).unwrap_or(0), &carts);
        // `0x4897aa..0x489809` → `FUN_0048a350`: in forest levels the heroes' side sees everything before it with a
        // plain line of sight and, within 50 px, all around [bin].
        let Some(d) = cone else {
            let seen = v.before_or_near(dx, dy, reach)
                .unwrap_or_else(|| perception::line_of_sight(&self.prisms, enabled, &carts, v.eye, target));
            return f32::from(u8::from(seen));
        };
        if !d.visible(&v, reach, || perception::line_of_sight(&self.prisms, enabled, &carts, v.eye, target)) {
            return 0.0;
        }
        if d.ground_sq <= perception::NEAR2 { 1.0 } else { perception::distance_score(d.space_sq.sqrt(), v.range) }
    }

    /// `FUN_0048a350` for `h`, whatever the sides [bin].
    pub(super) fn sees_before_or_near(&self, scene: &Scene, i: usize, h: usize) -> bool {
        let v = self.view(scene, i);
        let (t, plane) = self.ground_point(scene, h);
        let plane = plane.map(|p| &self.prisms[p]);
        let (enabled, carts) = self.sight_blockers(scene);
        let layer = plane.and(layer_of(&scene.sprites[h])).unwrap_or(0);
        let reach = self.sight_reach(scene, v, plane, layer, &carts);
        v.before_or_near(t[0] - v.eye[0], (t[1] - v.eye[1]) * Y_STRETCH, reach).unwrap_or_else(|| {
            perception::line_of_sight(&self.prisms, enabled, &carts, v.eye, Self::sight_target(scene, h, t))
        })
    }

    fn sight_target(scene: &Scene, h: usize, t: [f32; 3]) -> [f32; 3] {
        let tz = if scene.is_down(h) {
            perception::TARGET_LYING
        } else if on_hands(&scene.sprites[h]) {
            perception::EYE_HANDS
        } else if scene.crouched(h) {
            TARGET_CROUCHED
        } else {
            TARGET_HEIGHT
        };
        [t[0], t[1], t[2] + tz]
    }

    fn hero_stimulus(&self, scene: &Scene, sprite: usize, slot: usize) -> HeroStimulus {
        let (feet, plane) = self.ground_point(scene, sprite);
        let s = &scene.sprites[sprite];
        let hero_rec = scene.actions.heroes.get(&sprite);
        let noise = s.motion.as_deref().map_or(0.0, |m| {
            // 0x47f02d..0x47f06c [bin] reads the current RHorder (`[+0x134]->+0x24`), falling back to
            // `0x11b` (0 px) when NULL (`0x47f03c`) and posting idle element `0xa1` when idle (`0x464630`).
            // Special movement orders — carry walk 187 (`0x498e78`), leg-up walk 201 (`0x4966ea`), shield
            // walk 305 (`0x499cc3`) — are absent from `FUN_0047ef70`'s walk/run tables (0 px) [bin].
            let order = if m.is_moving() {
                if hero_rec.is_some_and(|h| h.carrying.is_some())
                    || scene.shield_raised(sprite)
                    || scene.in_legup_stance(sprite)
                    || matches!(
                        s.anim,
                        crate::actions::ids::CARRY_WALK
                            | crate::actions::ids::LEGUP_WALK
                            | crate::actions::shield::SHIELD_WALK_FWD..=crate::actions::shield::SHIELD_WALK_SIDE2
                    )
                {
                    0x11b
                } else if m.climb.transit.is_some() {
                    s.anim
                } else {
                    m.move_anim(s.object().anim_table())
                }
            } else if let Some(action) = hero_rec.and_then(|h| h.action()) {
                action
            } else if scene.stance_acts(sprite) {
                s.anim
            } else if matches!(s.anim, 59..=79 | 96 | 100) {
                // Finished sword/strangle/finish anim with no active order: idle element `0xa1` (`0x464630`)
                // returns to standing idle (15 px) [bin].
                crate::anim::ids::STAND
            } else if s.anim_hold {
                // Scripted held pose with no RHorder (`0x47f03c`: NULL -> `0x11b` -> 0 px) [bin].
                0x11b
            } else {
                s.anim
            };
            perception::action_noise(order, || self.materials.at(m.pos))
        });
        // Stable even while other PCs hide or fall. The campaign fields five heroes.
        let heard_bit = 1 << slot.min(7);
        HeroStimulus { sprite, feet, target: Self::sight_target(scene, sprite, feet), plane, noise, heard_bit }
    }

    /// One 40 ms tick, before the movers step (`tick` = the clock after this step).
    pub fn step(&mut self, scene: &mut Scene, tick: u64) {
        self.events.clear();
        self.radio_barks.clear();
        if !self.enabled || scene.nav.is_none() {
            return;
        }
        if self.perception {
            self.register_new_disguises(scene, tick);
        }
        let heroes: Vec<_> = (0..scene.sprites.len())
            .filter(|&h| scene.sprites[h].kind == SpriteKind::Hero)
            .enumerate()
            .filter(|&(_, h)| hero_up(scene, h))
            .map(|(slot, h)| self.hero_stimulus(scene, h, slot))
            .collect();
        self.brawl_rivals.retain(|&i, _| self.npcs.get(i).is_some_and(|n| {
            (BRAWL_REACTIONTIME..=BRAWL_RECOVERING).contains(&n.sub) && !scene.npc_disabled(n.sprite)
        }));
        self.brawl_victims.retain(|&s, _| knocked_out(scene, s));
        self.step_house_exits(scene, tick);
        self.form_patrols(scene, tick);
        self.update_fights(scene);
        scene.step_turns();
        self.stimuli(scene, tick);
        self.prune_phalanx(scene);
        self.prune_archery(scene);
        // Bending starts only when the action animation finishes, after the AI step.
        let bent = scene.actions.npcs.values().any(|n| n.bent || n.bow_up);
        if bent {
            self.straighten_archers(scene);
        }
        // New casualties and net captures occur in step_actions. A net can come off
        // during AI, so recheck these candidates when each observer looks.
        let bodies: Vec<_> = scene.actions.npcs.iter()
            .filter_map(|(&b, n)| (n.down() || n.netted.is_some()).then_some(b)).collect();
        for i in 0..self.npcs.len() {
            self.step_npc(scene, i, &heroes, &bodies, tick);
        }
        if bent {
            self.step_back_from_parapet(scene);
        }
        self.step_markers(tick);
        for n in &self.npcs {
            n.step_weapon(scene, tick);
        }
    }

    fn step_npc(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], bodies: &[usize], tick: u64) {
        let si = self.npcs[i].sprite;
        if self.house_exits.contains_key(&si) {
            return;
        }
        // Hidden, but still on his way through a building (`FUN_0051b2a0` [bin]).
        let indoors = inside(&scene.sprites[si]);
        if scene.sprites[si].hidden && !indoors {
            self.release_seek_sprite(si);
            return;
        }
        if scene.npc_disabled(si) {
            self.release_seek_sprite(si);
            self.queued_events.remove(&si);
            if self.npcs[i].role == Role::Civilian {
                self.civilian_out_cold(scene, i);
            }
            return;
        }
        // A hit reaction keeps his state: he fights on afterwards.
        if self.npcs[i].locks == LockOwner::Combat as u8 {
            return;
        }
        self.patrol_tick(scene, i, tick);
        let senses = self.perception && self.npcs[i].role != Role::Friendly;
        if self.npcs[i].locked {
            if self.npcs[i].sub != SCRIPT_DRIVEN {
                self.release_seek_sprite(si);
                let n = &mut self.npcs[i];
                (n.sub, n.main, n.goal, n.tracking, n.head) = (SCRIPT_DRIVEN, DEFAULT, None, false, 0.0);
                n.weapon_wanted = n.attentive;
                n.prog.clear();
            }
            // Held by a script, he still watches and hears (`FUN_00487d00` + `FUN_00410620`).
            if senses
                && self.npcs[i].locks == LockOwner::Script as u8
                && self.script_watch.contains_key(&si)
                && !indoors
            {
                self.prune_known(scene, i);
                self.hear_steps(scene, i, heroes, tick);
                self.perceive(scene, i, heroes, tick);
                self.perceive_bodies(scene, i, bodies, tick);
                self.perceive_items(scene, i, tick);
            }
            return;
        }
        if self.npcs[i].sub == SCRIPT_DRIVEN && !self.script_hold.contains(&si) {
            self.resume(scene, i);
        }
        for e in self.queued_events.remove(&si).into_iter().flatten() {
            self.handle_event(scene, i, e.ev, e.relayed, tick);
        }
        // Mode 0 suppresses sight, not hearing. Leaving main 0 sets mode 1 immediately
        // (0x434fde..0x434ff5), even during the one-tick 0xf8 pre-reaction [bin].
        if senses && !indoors {
            // 0x487fbc dispatches HEAR before the sight loop at 0x48817c.
            self.hear_steps(scene, i, heroes, tick);
        }
        if self.npcs[i].napping() {
            return;
        }
        // View mode 0 until he is up (`0x410af8`, `0x424e00`) [bin].
        if self.npcs[i].sub == SLEEPING_AWAKENING {
            if !scene.npc_busy(si) {
                self.behave(scene, i, heroes, tick);
            }
            return;
        }
        // A hero comes to take a scroll from him (`FUN_0048be40`, `+0x500 != 0`): he waits, facing the hero.
        if let Some((hero, taker)) = scene.world.beggars.take_pending
            && taker == si
            && self.npcs[i].main < ATTACKING
            && !scene.npc_busy(si)
        {
            scene.npc_cancel_glance(si);
            self.halt(scene, i);
            self.face_point(scene, i, scene.feet_of(hero));
            return;
        }
        // View mode 8 (`0x487192..0x4871bb`).
        if let Some(cur) = self.npcs[i].sight_regrow() {
            let next = cur.saturating_add(WASP_REGROW_STEP);
            self.npcs[i].set_sight_regrow(if f32::from(next) >= self.range { 0 } else { next });
        }
        // Inside a building he only sees who is in there with him (area flag 0x2000, `0x4894a5..0x4894d0`,
        // `0x487bf8`) [bin].
        if indoors {
            if !(self.perception && self.perceive_indoors(scene, i, tick)) && !scene.npc_busy(si) {
                self.behave(scene, i, heroes, tick);
            }
            return;
        }
        if senses {
            self.track_head(scene, i);
            self.prune_known(scene, i);
            self.perceive(scene, i, heroes, tick);
            self.perceive_bodies(scene, i, bodies, tick);
            self.perceive_beggars(scene, i, tick);
            self.perceive_items(scene, i, tick);
            self.perceive_charly(scene, i, tick);
        }
        if self.perception {
            self.perceive_foes(scene, i, tick);
        }
        // `SetAIState` 7: he waits for the script, unless an event above moved him on.
        let held = self.npcs[i].sub == SCRIPT_DRIVEN && self.script_hold.contains(&si);
        if !held && !scene.npc_busy(si) {
            self.behave(scene, i, heroes, tick);
        }
    }

    // --- perception

    /// Sight and hearing of the human tick (`FUN_00487d00`, `FUN_00488f60`) [bin].
    ///
    /// Each tick the meter gains `floor(raw · 20)` per hero in view: `raw` = `V · 2 · s / 100` for the sheriff's
    /// side ([`hero_visibility`]), else `16 · s`; `s` = distance score × movement factor (`FUN_00489680`). Side 1
    /// recomputes every 2 ticks (`(tick + id) & 1 == 0`, forced every tick when tracking or `+0x658 != 0`), side 0
    /// every 16 ticks (`& 0xf == 0`), reusing cached `item+0x10` in between (`0x4890af..0x489609`). At
    /// [`METER_VIEW`], or at once for an alerted guard, it is `EVENT-VIEW`. Without input it loses 1 every 20 ticks.
    /// `EVENT-SEES-SHADOW` comes when a hero starts to count above [`METER_SHADOW`] (`FUN_00488e00`).
    fn perceive(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) {
        let role = self.npcs[i].role;
        let sheriff = self.sheriff_side(scene, i);
        let observer = self.npcs[i].sprite;
        let mut lookout = None;
        let mut input = 0.0;
        let mut best: Option<(f32, usize)> = None;
        let mut fighter: Option<usize> = None;
        let mut seen: Vec<usize> = Vec::new();
        // `FUN_00488f60` case 0: a grey silhouette (`+8`) does not see heroes either, unless he is indoors
        // (`FUN_00485e60`) [bin]. View modes 0/5 (`napping`/`helpless`) also return 0 before cadence (`0x488fc1`).
        let blind = self.npcs[i].napping()
            || self.npcs[i].helpless()
            || inside(&scene.sprites[observer])
            || self.reveals && scene.is_blipped(observer) && self.outdoors(scene, i);
        if blind {
            self.sight_cache.retain(|&(o, t), _| o != observer || scene.sprites[t].kind != SpriteKind::Hero);
        } else {
            self.sight_cache.retain(|&(o, t), _| {
                o != observer || scene.sprites[t].kind != SpriteKind::Hero || hero_up(scene, t)
            });
        }
        let key = (tick as u16).wrapping_add(self.actor_id(scene, i));
        let tracking = self.npcs[i].tracking || (MONEY_REACTIONTIME..=TAKING_MONEY).contains(&self.npcs[i].sub);
        let force = tracking || Self::alert_level(&self.npcs[i]) != 0;
        let recompute = if sheriff { force || key & 1 == 0 } else { key & 0xf == 0 };
        let mut view = None;
        for hero in heroes.iter().filter(|_| !blind) {
            let h = hero.sprite;
            // Disguise (`0x489126..0x489184`) and `SetInvisible` (`0x489021`) run every tick even on cached ticks.
            if self.invisible.contains(&h) || perception::disguise_hides(scene, observer, h) {
                self.sight_cache.remove(&(observer, h));
                continue;
            }
            let (raw, score) = if recompute {
                let score = self.visibility_from(scene, i, h, &mut view, Some(hero));
                if score <= 0.0 {
                    self.sight_cache.remove(&(observer, h));
                    continue;
                }
                let in_melee = self.has_opponents(scene, h);
                let hs = &scene.sprites[h];
                let crouched = scene.crouched(h);
                let moving = hs.motion.as_deref().is_some_and(|m| m.is_moving());
                let running = moving && hs.motion.as_deref().is_some_and(|m| m.running);
                // 0x4898fb returns 1 before the posture and movement multipliers.
                // No carry or HIRN/BUSH visibility multiplier exists in `FUN_00489680` / `FUN_00488f60` [bin].
                let touch = view.is_some_and(|v| perception::dist3_sq(v.eye, hero.target) < perception::TOUCH2);
                let s = if touch || self.forest && !sheriff {
                    score
                } else {
                    score * perception::movement_vis_mult(crouched, moving, running, hs.anim, in_melee)
                };
                let raw = if sheriff { hero_visibility(&hs.label, self.forest) * 2.0 * s / 100.0 } else { 16.0 * s };
                self.sight_cache.insert((observer, h), (raw, score));
                (raw, score)
            } else {
                let Some(&(raw, score)) = self.sight_cache.get(&(observer, h)) else { continue };
                if raw <= 0.0 {
                    continue;
                }
                (raw, score)
            };
            perception::note_disguise_change(scene, observer, h);
            if self.has_opponents(scene, h) {
                fighter = fighter.or(Some(h));
            }
            let mult = lookout.get_or_insert_with(|| {
                if scene.npc_bent(observer) { PERCEPTION_LOOKOUT_MULT } else { PERCEPTION_MULT }
            });
            let value = (raw * *mult).floor();
            input += value;
            if value > 0.0 && sheriff && role == Role::Civilian {
                seen.push(h);
            }
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, h));
            }
        }
        // `0x40d440`: a fighting hero makes a civilian run at once, without a report [bin].
        if role == Role::Civilian
            && !sheriff
            && !self.npcs[i].locked
            && matches!(self.npcs[i].main, DEFAULT | WONDERING)
            && let Some(h) = fighter
            && self.allow(i, Some(h), event::VIEW)
        {
            self.npcs[i].meter = 0.0;
            self.flee_from(scene, i, Some(scene.feet_of(h)), flee::RUNS, tick);
            return;
        }
        self.npcs[i].score = best.map_or(0.0, |b| b.0);
        if sheriff && role == Role::Civilian {
            self.informer_sight(scene, i, &seen, input, tick);
            return;
        }
        if self.npcs[i].main == FLEEING {
            // Heroes do not frighten civilians unless they fight (`0x40d244`) [bin].
            let enemy = if role == Role::Civilian { fighter } else { best.map(|b| b.1) };
            let at = enemy.map(|h| scene.feet_of(h));
            if let Some(at) = at.filter(|_| role == Role::Guard) {
                self.npcs[i].last_seen = at;
            }
            self.sight_in_flight(scene, i, at, tick);
            return;
        }
        let n = &mut self.npcs[i];
        let was_shadow = n.idle_ticks & SHADOW_FLAG != 0;
        let shadow = input > 0.0 && n.meter >= METER_SHADOW;
        n.idle_ticks = if shadow { n.idle_ticks | SHADOW_FLAG } else { n.idle_ticks & !SHADOW_FLAG };
        if let Some((_, h)) = best {
            let hp = scene.feet_of(h);
            // An alerted soldier reacts at once (`FUN_004887a0`: state > 2).
            if role == Role::Guard && (n.main > SEEKING || n.main == SEEKING && input > 0.0) {
                match n.target {
                    _ if matches!(n.sub, OFFICER_GIVING_ORDERS | OFFICER_GIVING_ORDERS_WAITING) => {
                        // Refresh the opponent without overwriting the ordered point (+0xd0).
                        n.target = Some(h);
                    }
                    _ if n.main == MENACING => self.on_view(scene, i, h, tick),
                    Some(cur) if n.main != SEEKING => {
                        let sees_cur = cur == h
                            || hero_up(scene, cur) && self.visibility(scene, i, cur) > 0.0;
                        if cur == h || !sees_cur {
                            let n = &mut self.npcs[i];
                            (n.target, n.last_seen, n.lost) = (Some(h), hp, 0);
                        }
                        if !sees_cur {
                            self.face_point(scene, i, hp);
                        }
                    }
                    _ => {
                        (n.last_seen, n.lost) = (hp, 0);
                        self.on_view(scene, i, h, tick);
                    }
                }
                return;
            }
            if role == Role::Guard
                && shadow
                && !was_shadow
                && !n.locked
                && n.main == DEFAULT
                && self.allow(i, Some(h), event::SEES_SHADOW)
            {
                self.handle_event(scene, i, QueuedEvent::Shadow { hero: h, pos: hp }, false, tick);
            }
            let n = &mut self.npcs[i];
            n.meter += input;
            if input > 0.0 && n.meter >= METER_VIEW {
                n.meter = 0.0;
                self.on_view(scene, i, h, tick);
            }
        }
        if input <= 0.0 && tick.is_multiple_of(20) {
            let n = &mut self.npcs[i];
            n.meter = (n.meter - 1.0).max(0.0);
        }
    }

    /// Guards listen for steps every 3 ticks (`FUN_0048cec0`); `EVENT-HEAR` comes when they start to hear a hero
    /// (`FUN_00488a40`, `0x488aba`) [bin].
    fn hear_steps(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) {
        let n = &self.npcs[i];
        if n.locked && self.script_watching(scene, i).is_none()
            || n.role != Role::Guard
            || n.main == ATTACKING
        {
            return;
        }
        // 0x487dfb, 0x487f4a [bin]: truncate the sum before taking the remainder.
        let id = self.actor_id(scene, i);
        if !(tick as u16).wrapping_add(id).is_multiple_of(3) {
            return;
        }
        let (x, sprite, previous) = (self.pos(scene, i).0, n.sprite, n.heard);
        let mut me = None;
        let mut heard = 0;
        for hero in heroes {
            if (hero.feet[0] - x).abs() >= hero.noise {
                continue;
            }
            let listener = *me.get_or_insert_with(|| self.point3(scene, sprite));
            if perception::hear(listener, hero.feet, hero.noise) <= 0.0 {
                continue;
            }
            heard |= hero.heard_bit;
            let h = hero.sprite;
            if previous & hero.heard_bit == 0 && self.allow(i, Some(h), event::HEAR) {
                let ty = if self.has_opponents(scene, h) { noise_type::FIGHT_STEPS } else { noise_type::FOOTSTEPS };
                let pos = scene.feet_of(h);
                self.post(scene, i, QueuedEvent::Noise { pos, ty, radius: 0.0 }, tick);
            }
        }
        self.npcs[i].heard = heard;
    }

    /// Reaction time by intelligence (`FUN_00438620`): `base · (100 − intel) · 0.01 · m + 1`, `m` = 2 for an enemy
    /// on Easy or Hard, 1 on Normal; merry men in a forest take 3 ticks [bin].
    fn reaction_ticks(&self, scene: &Scene, i: usize, base: u64) -> u64 {
        let si = self.npcs[i].sprite;
        let enemy = scene.is_enemy_soldier(si);
        if !enemy && self.forest && !rides(scene, si) {
            return 3;
        }
        let m = if enemy && matches!(scene.difficulty(), 0 | 2) { 2.0 } else { 1.0 };
        (base as f32 * (100.0 - f32::from(scene.soldier_raw_intel(si))) * 0.01 * m + 1.0).max(1.0) as u64
    }

    fn is_officer(&self, scene: &Scene, i: usize) -> bool {
        scene.soldier_tier(self.npcs[i].sprite) == Some(1)
    }

    /// Soldier's reaction to a [`noise_type`] (`FUN_00433830`) [bin].
    fn hear_noise(&mut self, scene: &mut Scene, i: usize, pos: Vec2, ty: u8, tick: u64) {
        use noise_type as nt;
        if !self.guard_noise_reacts(scene, i, ty) {
            return;
        }
        // `0x43383a` / `0x43384d`.
        let rank = if ty == nt::FIGHT_STEPS { attention::FIGHT_STEPS } else { attention::NOISE };
        if !self.attends(i, rank) {
            return;
        }
        self.attention.insert(i, rank);
        let Npc { main, sub: cur, sprite: si, .. } = self.npcs[i];
        // A searching soldier walks there at once; an officer thinks first.
        let searching = main == SEEKING && !self.is_officer(scene, i);
        let (state, s, wait, turn) = match ty {
            nt::NET_LANDING | nt::ARROW_IMPACT | nt::PURSE if main == DEFAULT => {
                // Only noise 2 gets SD 28 (0x433d2c..0x433d3d) [bin].
                if ty == nt::ARROW_IMPACT {
                    self.emit_radio_bark(si, BARK_ARROW, radio::BARK_FLAGS_PLAIN);
                }
                (WONDERING, WONDERING_WATCHING, NOISE_LOOK_TICKS, true)
            }
            nt::SCRIPT_400 | nt::SCRIPT_500 if main == DEFAULT => {
                (WONDERING, WONDERING_WATCHING, 70 + u64::from(self.next_rand() % 60), true)
            }
            nt::WHISTLE if scene.soldier_curiosity(si) == 0 => {
                (SEEKING, SEEKING_JUST_WATCHING, NOISE_WATCH_TICKS, true)
            }
            nt::WHISTLE if !searching => {
                (WONDERING, HEARD_WHISTLING, self.reaction_ticks(scene, i, 50), false)
            }
            nt::WHISTLE => (SEEKING, SEEKING_HEARDSTEPS_REACTIONTIME, 1, true),
            nt::NET_WRIGGLE if cur == SEEKING_JUST_WATCHING || rides(scene, si) => return,
            nt::FOOTSTEPS | nt::FIGHT_STEPS | nt::CRY | nt::NET_WRIGGLE => match cur {
                // Busy with money or ale, or already reacting.
                0x29..=0x34 | SEEKING_HEARDSTEPS_REACTIONTIME | SEEKING_HEARDSTEPS_PRE_REACTIONTIME => {
                    return;
                }
                _ if searching && cur != SEEKING_GOT_STOP_EVENT => {
                    (SEEKING, SEEKING_HEARDSTEPS_REACTIONTIME, 1, true)
                }
                _ => {
                    let wait = if ty != nt::CRY && main == DEFAULT { self.reaction_ticks(scene, i, 60) } else { 1 };
                    (SEEKING, SEEKING_HEARDSTEPS_PRE_REACTIONTIME, wait, false)
                }
            },
            _ => return,
        };
        self.release_seek_sprite(si);
        self.halt(scene, i);
        if turn {
            self.face_point(scene, i, pos);
        }
        self.npcs[i].attend(pos);
        self.set(i, state, s, tick + wait);
    }

    fn glance(&mut self, scene: &mut Scene, i: usize, left: bool, alert: bool, tick: u64) -> u64 {
        self.npcs[i].head = if left { -LOOK_SIDE } else { LOOK_SIDE };
        // Elements 0x87/88 read the actual stance at 0x4a271a / 0x4a276d [bin].
        let si = self.npcs[i].sprite;
        let alert = scene.sprites[si].motion.as_deref().map_or(alert, |m| m.weapon_ready);
        if scene.npc_side_glance(si, left, alert) { 0 } else { tick + SEEK_LOOK_TICKS }
    }

    /// Noise substates (`FUN_00424d50`, case label = substate − 4) [bin]; true when handled. A soldier who sees an
    /// officer asks him first, an officer sends a man ([`dispatch`]).
    fn behave_noise(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Npc { role, sub: cur, last_seen: at, until, sprite: si, .. } = self.npcs[i];
        if role == Role::Civilian
            || !matches!(
                cur,
                SEEKING_JUST_WATCHING
                    | SEEKING_JUST_WATCHING_SIDEWARDS
                    | APPLE_SAUCE_IN_THE_VISOR
                    | HEARD_WHISTLING
                    | WATCHING_WHISTLING
                    | SEEKING_HEARDSTEPS_PRE_REACTIONTIME
                    | SEEKING_HEARDSTEPS_REACTIONTIME
                    | SEEKING_HEARDSTEPS
            )
        {
            return false;
        }
        if tick < until && (cur != SEEKING_HEARDSTEPS || self.moving(scene, i)) {
            return true;
        }
        let officer = self.is_officer(scene, i);
        match cur {
            SEEKING_JUST_WATCHING => {
                let left = self.next_rand() & 1 == 0;
                let until = self.glance(scene, i, left, true, tick);
                self.set(i, SEEKING, SEEKING_JUST_WATCHING_SIDEWARDS, until);
            }
            // Case 0x4f: an officer now looks for a man to send.
            SEEKING_JUST_WATCHING_SIDEWARDS if officer => self.look_for_man(scene, i, tick),
            HEARD_WHISTLING => {
                self.face_point(scene, i, at);
                self.set(i, WONDERING, WATCHING_WHISTLING, tick + NOISE_WATCH_TICKS);
            }
            WATCHING_WHISTLING => {
                let curiosity = scene.soldier_curiosity(si);
                if curiosity < 2 {
                    self.resume(scene, i);
                } else if officer && self.sends_men(scene, i) {
                    self.look_for_man(scene, i, tick);
                } else if officer || !self.ask_officer(scene, i, tick) {
                    let radius = u32::from(curiosity - 2) * 400 / 98;
                    let flags = SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_WALK;
                    self.start_seek_search_with_flags(scene, i, at, radius as f32, flags, tick);
                }
            }
            SEEKING_HEARDSTEPS_PRE_REACTIONTIME => {
                self.face_point(scene, i, at);
                // Case 0xf4: an officer stays if he has men or the noise is over 100 px away.
                let stays = if officer {
                    dist(self.pos(scene, i), at) > 100.0 || !self.patrol_men(i).is_empty()
                } else {
                    scene.soldier_keeps_post(si)
                };
                let next = if stays { SEEKING_JUST_WATCHING } else { SEEKING_HEARDSTEPS_REACTIONTIME };
                self.set(i, SEEKING, next, tick + NOISE_WATCH_TICKS);
            }
            SEEKING_HEARDSTEPS_REACTIONTIME => {
                if !self.ask_officer(scene, i, tick) {
                    self.set(i, SEEKING, SEEKING_HEARDSTEPS, tick + NOISE_WALK_TICKS);
                    self.go(scene, i, at, false);
                }
            }
            SEEKING_HEARDSTEPS => self.look_around_here(scene, i, 0, tick),
            _ => self.resume(scene, i),
        }
        true
    }

    /// Case 0x44: a search of radius 0 where he stands, i.e. only the 4-way look.
    fn look_around_here(&mut self, scene: &mut Scene, i: usize, flags: u16, tick: u64) {
        self.halt(scene, i);
        let here = self.pos(scene, i);
        let flags = SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_WALK | flags;
        self.start_seek_search_with_flags(scene, i, here, 0.0, flags, tick);
    }

    /// What a script-held NPC does with events; `None` = he is not only script-held, or out of the world.
    fn script_watching(&self, scene: &Scene, i: usize) -> Option<ScriptWatch> {
        let n = &self.npcs[i];
        let s = &scene.sprites[n.sprite];
        if n.locks != LockOwner::Script as u8 || scene.npc_disabled(n.sprite) || s.hidden || inside(s) {
            return None;
        }
        self.script_watch.get(&n.sprite).copied()
    }

    /// Events from outside can reach NPC `i`.
    fn reachable(&self, scene: &Scene, i: usize) -> bool {
        let n = &self.npcs[i];
        !(n.locked && self.script_watching(scene, i).is_none())
            && !scene.npc_disabled(n.sprite)
            && !scene.sprites[n.sprite].hidden
    }

    /// `ev`, already filtered, to NPC `i`: his reaction, or the queue while he is locked.
    fn post(&mut self, scene: &mut Scene, i: usize, ev: QueuedEvent, tick: u64) {
        if self.npcs[i].locked {
            self.queue_event(self.npcs[i].sprite, ev, false);
        } else {
            self.handle_event(scene, i, ev, false, tick);
        }
    }

    /// An event for a script-held NPC, by his [`ScriptWatch`] (`FUN_00410620`) [bin].
    fn queue_event(&mut self, si: usize, ev: QueuedEvent, relayed: bool) {
        use QueuedEvent as E;
        let Some(&watch) = self.script_watch.get(&si) else { return };
        match watch {
            ScriptWatch::Drop => return,
            ScriptWatch::React => self.script_breaks.push(si),
            ScriptWatch::Walk if ev == E::Stop => self.script_breaks.push(si),
            _ => {}
        }
        let q = self.queued_events.entry(si).or_default();
        if matches!(ev, E::View(_) | E::Body(_) | E::Item(_)) {
            if let Some(slot) = q.iter_mut().find(|e| e.ev == ev) {
                slot.relayed |= relayed;
                return;
            }
        } else if let Some(k) = q.iter().rposition(|e| match (e.ev, ev) {
            (E::Noise { ty: a, .. }, E::Noise { ty: b, .. }) => a == b,
            (a, b) => a.id() == b.id(),
        }) {
            q.remove(k); // the newer one counts, in its turn
        }
        if q.len() < 16 {
            q.push_back(Queued { ev, relayed });
        }
    }

    /// Whether a soldier reacts to noise `ty` at all (`FUN_00433830`) [bin].
    fn guard_noise_reacts(&self, scene: &Scene, i: usize, ty: u8) -> bool {
        use noise_type as nt;
        let n = &self.npcs[i];
        match ty {
            nt::NET_LANDING | nt::ARROW_IMPACT | nt::PURSE | nt::SCRIPT_400 | nt::SCRIPT_500 => n.main == DEFAULT,
            nt::WHISTLE | nt::FOOTSTEPS | nt::FIGHT_STEPS | nt::CRY => true,
            nt::NET_WRIGGLE => n.sub != SEEKING_JUST_WATCHING && !rides(scene, n.sprite),
            _ => false,
        }
    }

    /// The dispatcher `FUN_0042e450` for an event that passed the script filter and the lock [bin]: the state it
    /// needs, then the patrol ([`Self::relay`]) unless the chief just passed it on (`relayed`), then his reaction.
    fn handle_event(&mut self, scene: &mut Scene, i: usize, ev: QueuedEvent, relayed: bool, tick: u64) {
        let n = &self.npcs[i];
        if n.role != Role::Civilian {
            let open = match ev {
                QueuedEvent::Shadow { .. } => n.main == DEFAULT,
                QueuedEvent::View(_) | QueuedEvent::CombatAlert { .. } => matches!(n.main, DEFAULT..=SEEKING),
                QueuedEvent::LookThere { .. } => n.looks_there(),
                QueuedEvent::Stop => true,
                _ => n.main < ATTACKING,
            };
            if !open || n.helpless() {
                return;
            }
        }
        if relayed || !self.relay(scene, i, ev, tick) {
            self.react(scene, i, ev, tick);
        }
    }

    fn react(&mut self, scene: &mut Scene, i: usize, ev: QueuedEvent, tick: u64) {
        let Npc { role, main, sprite: si, .. } = self.npcs[i];
        match ev {
            QueuedEvent::View(h) => {
                if hero_up(scene, h) && main < ATTACKING {
                    self.engage(scene, i, h, tick);
                }
            }
            QueuedEvent::Shadow { pos, .. } => {
                self.turn_to(scene, i, pos);
                self.set(i, DEFAULT, LOOKING_SHADOW, tick + 10);
            }
            QueuedEvent::Item(s) => self.on_item(scene, i, s, tick),
            QueuedEvent::Noise { pos, ty, .. } => match (role, ty) {
                (Role::Guard, _) => self.hear_noise(scene, i, pos, ty, tick),
                // `0x40d690`: civilians mind a victim's cry, children (`0x470cc0`, profile `+0x30 == 3`) a
                // whistle [bin].
                (Role::Civilian, noise_type::CRY) if main <= SEEKING => self.civilian_hears_cry(scene, i, pos, tick),
                (Role::Civilian, noise_type::WHISTLE) if main <= SEEKING && self.is_child(scene, i) => {
                    self.child_hears_whistle(scene, i, pos, tick);
                }
                _ => {}
            },
            // `EVENT-APPLE` (`FUN_0042e450` case 0x1c): blinded, he does not turn [bin].
            QueuedEvent::Apple { pos } => {
                self.halt(scene, i);
                self.release_seek_sprite(si);
                self.npcs[i].attend(pos);
                self.npcs[i].set_sight_regrow(WASP_REGROW_START);
                self.set(i, WONDERING, APPLE_SAUCE_IN_THE_VISOR, tick + APPLE_BLIND_TICKS);
            }
            QueuedEvent::Body(b) => {
                let still_body = scene.actions.npcs.get(&b).is_some_and(|n| {
                    (n.down() || n.netted.is_some()) && n.carried_by.is_none() && !scene.sprites[b].hidden
                });
                // Already at a body: this one is kept for later (`0x43445f`, the list `+0x58`).
                let busy = self.npcs[i].body.is_some() && matches!(self.npcs[i].sub, 0x6d..=0x72);
                if still_body && main < ATTACKING && !busy {
                    self.on_body_seen(scene, i, b, tick);
                }
            }
            // `FUN_00439e70`: the caller picks whom he calls, so no test of his state.
            QueuedEvent::LookThere { pos } => {
                if main > WONDERING {
                    self.release_seek_sprite(si);
                    let n = &mut self.npcs[i];
                    (n.target, n.tracking, n.body, n.body_meter) = (None, false, None, 0.0);
                }
                self.turn_to(scene, i, pos);
                let n = &mut self.npcs[i];
                (n.last_seen, n.head, n.tracking) = (pos, 0.0, true); // view mode 7, 0x439f0b
                self.set(i, WONDERING, WONDERING_WATCHING, tick + LOOK_THERE_TICKS);
            }
            QueuedEvent::Shot { pos, layer } => self.on_shot(scene, i, pos, layer, tick),
            QueuedEvent::Stop => {
                // `0x42ed93..0x42ee04` [bin]: also in an attack, but not sword in hand.
                let fights = main == ATTACKING && matches!(self.npcs[i].sub, 0xa0..=0xa2 | 0xac | 0xad | 0xec);
                if main != NONE && !fights {
                    self.set_item_state(si, SEEKING, SEEKING_GOT_STOP_EVENT, tick + STOP_EVENT_TICKS);
                    self.halt(scene, i);
                }
            }
            QueuedEvent::CombatAlert { pos } => {
                if role == Role::Guard && self.rank(scene, i) == 0 && !self.npcs[i].combat_alerted() {
                    self.combat_alert(scene, i, pos, tick);
                }
            }
        }
    }

    fn combat_alert(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        self.drop_task(scene, i, at);
        self.npcs[i].attend(at);
        self.attention.insert(i, attention::ENEMY);
        self.npcs[i].tracking = true;
        // 0x43a170: look at a position, not a known opponent. T(50) before running.
        let wait = self.reaction_ticks(scene, i, 50);
        self.set(i, SEEKING, SEEKING_COMBAT_ALERT_REACTIONTIME, tick + wait);
    }

    /// `EVENT-GET-ARROW` (`FUN_00433f90`) [bin]: a soldier an arrow did not kill turns to a guessed spot near the
    /// shooter. A searching man runs there at once, others after their reaction time; an officer stays and calls a
    /// group to where the arrow really came from.
    fn on_shot(&mut self, scene: &mut Scene, i: usize, from: Vec2, layer: u16, tick: u64) {
        self.attention.insert(i, attention::ENEMY);
        let spot = self.shot_guess(scene, i, from, layer);
        let searching = self.npcs[i].main == SEEKING;
        self.drop_task(scene, i, spot);
        self.npcs[i].attend(spot);
        if self.is_officer(scene, i) {
            self.npcs[i].last_seen = from;
            self.set(i, SEEKING, ARROW_JUST_WATCHING, tick + SHOT_OFFICER_TICKS);
            self.npcs[i].next_act = 0;
        } else {
            let wait = if searching { 1 } else { self.reaction_ticks(scene, i, 100) };
            self.set(i, SEEKING, ARROW_REACTIONTIME, tick + wait);
            if searching {
                return;
            }
        }
        self.call_look_there(scene, i, from, SHOT_CALL_RADIUS, tick);
    }

    /// `FUN_004139d0(pos, 0.3, 0)` [bin]: a random seek point closer to `from` (+100 on another layer) than
    /// [`SHOT_GUESS_RATIO`] of the soldier's distance to it, else `from`.
    fn shot_guess(&mut self, scene: &Scene, i: usize, from: Vec2, layer: u16) -> Vec2 {
        let reach = dist(self.pos(scene, i), from) * SHOT_GUESS_RATIO;
        let far = |p: &SeekPoint| dist(p.pos, from) + if p.layer == layer { 0.0 } else { 100.0 };
        let near: Vec<Vec2> = self.seek_points.iter().filter(|p| far(p) < reach).map(|p| p.pos).collect();
        if near.is_empty() { from } else { near[self.next_rand() as usize % near.len()] }
    }

    /// Substates of a shot soldier (`FUN_00424d50` `0x4271b1` / `0x42721f`) [bin]; true when handled.
    fn behave_shot(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Npc { sub: cur, last_seen: at, until, sprite: si, .. } = self.npcs[i];
        if !matches!(cur, ARROW_REACTIONTIME | SEEKING_ARROW | ARROW_JUST_WATCHING) {
            return false;
        }
        if cur == SEEKING_ARROW {
            if tick >= until || !self.moving(scene, i) {
                let quick = if scene.soldier_tier(si).unwrap_or(0) == 0 { SEEK_FLAG_QUICK } else { 0 };
                self.look_around_here(scene, i, quick, tick);
            }
        } else if tick >= until {
            // The officer calls the group at the end of his bark (`0x427280..0x4272de`) [bin].
            let officer = cur == ARROW_JUST_WATCHING;
            if !officer || self.npcs[i].next_act != radio::TALKING {
                self.emit_radio_bark(si, BARK_ARROW, if officer { 0x100 } else { radio::BARK_FLAGS_PLAIN });
                if officer && self.bark_end_feedback {
                    (self.npcs[i].next_act, self.npcs[i].until) = (radio::TALKING, tick + self.speech(0));
                    return true;
                }
            }
            if cur == ARROW_REACTIONTIME {
                self.set(i, SEEKING, SEEKING_ARROW, tick + SHOT_RUN_TICKS);
                self.go(scene, i, at, true);
                self.call_look_there(scene, i, at, SHOT_RUN_CALL_RADIUS, tick);
            } else if self.npcs[i].role != Role::Guard || !self.officer_call_group(scene, i, at, 0, None, tick) {
                self.resume(scene, i);
            }
        }
        true
    }

    /// `FUN_00438cb0(0xf)` [bin]: a WONDERING or SEEKING guard ignores events below the [`attention`] rank of what
    /// he is busy with.
    fn attends(&self, i: usize, rank: u8) -> bool {
        !matches!(self.npcs[i].main, WONDERING | SEEKING) || rank >= self.attention.get(&i).copied().unwrap_or(0)
    }

    fn on_body_seen(&mut self, scene: &mut Scene, i: usize, b: usize, tick: u64) {
        let n = &mut self.npcs[i];
        if !n.known.contains(&b) {
            n.known.push(b);
        }
        let bp = scene.feet_of(b);
        if n.role == Role::Civilian {
            self.informer_body(scene, i, bp, tick);
            return;
        }
        // `0x434467`: noted, but he has something better to do.
        if !self.attends(i, attention::BODY) {
            return;
        }
        let n = &mut self.npcs[i];
        match n.sub {
            // Table `0x4346c0`: one after the other; who searches goes there at once [bin].
            BODY_REACTIONTIME | SEEKING_BODY | SEEKING_NET | LOOKING_DEAD_BODY | AWAKENING_SLEEPER if n.main == SEEKING => {
                if n.body != Some(b) && !n.bodies.contains(&b) {
                    n.bodies.push(b);
                }
                return;
            }
            SEEKPOINT | ambush::PASSED_AMBUSH_LEFT..=ambush::CHECKING_AMBUSH_POINT | SEEKING_CHARLY if n.main == SEEKING => {
                self.attention.insert(i, attention::BODY);
                self.go_to_body(scene, i, b, tick);
                return;
            }
            _ => {}
        }
        self.attention.insert(i, attention::BODY);
        self.npcs[i].body = Some(b);
        // Before he changes state himself (`0x4345c1..0x4345d8`): his patrol looks there through him.
        self.call_look_there(scene, i, bp, SIGHT_CALL_RADIUS, tick);
        self.turn_to(scene, i, bp);
        self.npcs[i].last_seen = bp;
        self.set(i, SEEKING, BODY_REACTIONTIME, tick + 20);
    }

    fn on_view(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) {
        if !self.allow(i, Some(h), event::VIEW) {
            return;
        }
        let n = &self.npcs[i];
        if n.locked || n.role == Role::Guard && n.main < ATTACKING {
            self.post(scene, i, QueuedEvent::View(h), tick);
        } else {
            self.engage(scene, i, h, tick);
        }
    }

    /// Reaction to hero `h` (seen, or striking this NPC): civilians admire, guards attack.
    fn engage(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) {
        if self.is_informer(scene, i) {
            self.informer_view(scene, i, h, tick);
            return;
        }
        let hp = scene.feet_of(h);
        self.events.push(AiEvent::Detected { npc: i, hero: h });
        if self.npcs[i].role == Role::Civilian {
            self.turn_to(scene, i, hp);
            self.set(i, WONDERING, CIVILIAN_ADMIRING_HERO, tick + 50);
            return;
        }
        self.attention.insert(i, attention::ENEMY);
        self.npcs[i].alarmed_at = Some(tick); // `0x43314a`
        if self.npcs[i].main < ATTACKING {
            // `0x4332d5`: only the comrades next to him look there, before he changes state; the others learn of
            // the hero from the patrol chief ([`patrol`]) or an officer ([`radio`]) [bin].
            self.events.push(AiEvent::Alert { npc: i, pos: hp });
            self.call_look_there(scene, i, hp, SIGHT_CALL_RADIUS, tick);
        }
        self.drop_task(scene, i, hp);
        let n = &mut self.npcs[i];
        n.attend(hp);
        (n.target, n.lost, n.tracking, n.contact) = (Some(h), 0, true, false);
        // `0x4333be..0x43349b` [bin]: next to him he decides at once, else he turns first, at most 20 ticks.
        let (s, wait) = if dist(self.pos(scene, i), hp) < REACT_AT_ONCE {
            (ATTACKING_REACTIONTIME, 0)
        } else {
            (ATTACKING_REACTIONTIME_TURNING, REACT_TURN_TICKS)
        };
        self.set(i, ATTACKING, s, tick + wait);
    }

    /// `CALL-LOOKTHERE` (`0x27`, `FUN_00439cb0`, `FUN_00439e70`) [bin]: idle comrades of `caller` within `radius`
    /// look at `at`.
    fn call_look_there(&mut self, scene: &mut Scene, caller: usize, at: Vec2, radius: f32, tick: u64) {
        let origin = self.point3(scene, self.npcs[caller].sprite);
        let Npc { role, sprite: caller_sprite, .. } = self.npcs[caller];
        let ev = QueuedEvent::LookThere { pos: at };
        // Chiefs who passed this call on to their men.
        let mut relayed: Vec<usize> = Vec::new();
        for j in 0..self.npcs.len() {
            let o = &self.npcs[j];
            let chief = self.patrol_chief(j);
            if j == caller
                // `caller` tells his own patrol something more important just now.
                || self.active_relay == Some(caller) && chief == Some(caller)
                || o.role != role
                || self.sheriff_side(scene, caller) != self.sheriff_side(scene, j)
                || o.helpless()
                || !o.looks_there()
                || !self.reachable(scene, j)
                // 0x439dce..0x439e27 squares raw XYZ deltas, without stretching Y [bin].
                || !within_call(origin, self.point3(scene, o.sprite), radius)
                || relayed.contains(&j)
                || chief.is_some_and(|c| relayed.contains(&c) && self.patrol_sees(scene, c, j))
                || !self.allow(j, Some(caller_sprite), event::CALL_LOOKTHERE)
            {
                continue;
            }
            let leads = |j: usize| !self.patrol_men(j).is_empty();
            let relay_chief = chief
                .filter(|&c| self.patrol_sees(scene, j, c))
                .or_else(|| leads(j).then_some(j))
                .filter(|&c| {
                    let n = &self.npcs[c];
                    leads(c)
                        && self.chief_able(scene, c)
                        && (n.main == WONDERING || n.main == DEFAULT && n.sub != patrol::RUNNING)
                })
                .filter(|_| !self.npcs[j].locked);
            self.post(scene, j, ev, tick);
            relayed.extend(relay_chief.filter(|c| self.patrols.last_event.get(c) == Some(&ev)));
        }
    }

    /// 0x42b7a9 [bin]: DONE, not the timer set on entry to 0xbd, starts the waiting period.
    pub(crate) fn on_combat_orders_done(&mut self, sprite: usize, tick: u64) {
        if let Some(i) = self.npc_of(sprite) && self.npcs[i].sub == OFFICER_GIVING_ORDERS {
            self.set(i, ATTACKING, OFFICER_GIVING_ORDERS_WAITING, tick + 20);
        }
    }

    /// Decision 7 (0x430601, 0x430ead, 0x431625): a non-archer officer with
    /// a visible soldier gives orders once. The recipients must themselves see him,
    /// without a cone test (0x43c32c..0x43c49c). Send a position, never a hero ID.
    fn give_combat_orders(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) -> bool {
        let n = &self.npcs[i];
        if n.ranged || n.idle_ticks & GAVE_ORDERS != 0 || self.rank(scene, i) != 1 {
            return false;
        }
        let caller = n.sprite;
        let me = self.pos(scene, i);
        let men: Vec<_> = self.npcs.iter().enumerate().filter_map(|(j, o)| {
            (o.role == Role::Guard && matches!(o.main, DEFAULT..=ATTACKING)
                && self.rank(scene, j) == 0
                && self.reachable(scene, j) && !o.helpless()).then_some(j)
        }).collect();
        if !men.iter().any(|&j| self.patrol_sees(scene, i, j)) {
            return false;
        }
        self.npcs[i].idle_ticks |= GAVE_ORDERS;
        let mut sent = false;
        let mut toward_men = (0.0, 0.0);
        for j in men {
            let p = self.pos(scene, j);
            if self.npcs[j].main < ATTACKING && (me.0 - p.0).hypot(me.1 - p.1) < ORDER_RADIUS
                && self.patrol_sees(scene, j, i) && self.allow(j, Some(caller), event::CALL_COMBAT_ALERT)
            {
                // 0x43c4b7..0x43c522 [bin]: sum unit vectors, so distance gives no extra weight.
                let (dx, dy) = (p.0 - me.0, p.1 - me.1);
                let len = dx.hypot(dy);
                if len > 0.0 {
                    toward_men.0 += dx / len;
                    toward_men.1 += dy / len;
                }
                self.post(scene, j, QueuedEvent::CombatAlert { pos: at }, tick);
                sent = true;
            }
        }
        if sent {
            self.events.push(AiEvent::Alert { npc: i, pos: at });
            // 0x43c6c0..0x43c803 [bin]: only add the turn and command for a distant
            // target. Point at the original location even if the target moves away.
            let (dx, dy) = (at.0 - me.0, at.1 - me.1);
            let turn = (dx.abs().max(dy.abs()) > 150.0)
                .then(|| dir_from_vector(toward_men.0, toward_men.1));
            self.npcs[i].last_seen = at;
            scene.npc_combat_orders(caller, turn, dir_from_vector(dx, dy));
            self.set(i, ATTACKING, OFFICER_GIVING_ORDERS, 0);
        }
        sent
    }

    /// Hits and action noises of the last tick (`Scene::actions.stimuli`).
    fn stimuli(&mut self, scene: &mut Scene, tick: u64) {
        // Queued until read: an NPC strike inside the AI step can exhaust somebody too.
        let exhausted = std::mem::take(&mut scene.actions.stimuli.exhausted);
        let recovered = std::mem::take(&mut scene.actions.stimuli.recovered);
        if !self.perception {
            return;
        }
        let st = scene.actions.stimuli.clone();
        // `EVENT-ADVERSARY-WEAK` (`0x481df4..0x481e2e`, `0x42df51`): his opponent takes the melee turn at once [bin],
        // also while a hit reaction holds him (`0x42df51..0x42df7c` tests only the substate).
        for weak in exhausted {
            for n in &mut self.npcs {
                if !n.script_locked()
                    && n.role != Role::Civilian
                    && n.sprite != weak
                    && n.main == ATTACKING
                    && n.target == Some(weak)
                    && matches!(n.sub, SWORDFIGHT | RUNNING_TO_ENEMY)
                    && !scene.npc_disabled(n.sprite)
                {
                    (n.next_act, n.rushes) = (tick, true);
                    self.events.push(AiEvent::AdversaryWeak { npc: n.sprite, target: weak });
                }
            }
        }
        for s in recovered {
            if let Some(i) = self.npc_of(s) {
                self.recovered(i, tick);
            }
        }
        // `EVENT-GET-ARROW` (`0x4a69d9`, P0 = 0) [bin].
        for a in &st.arrow_hits {
            let Some(i) = self.npc_of(a.victim) else { continue };
            if !self.allow(i, None, event::GET_ARROW)
                || scene.npc_disabled(a.victim)
                || self.npcs[i].role == Role::Civilian
            {
                continue;
            }
            let ev = QueuedEvent::Shot { pos: a.from, layer: a.layer };
            if self.npcs[i].script_locked() {
                self.queue_event(a.victim, ev, false);
            } else {
                self.handle_event(scene, i, ev, false, tick);
            }
        }
        self.unconscious.retain(|&s| knocked_out(scene, s));
        for (victim, source) in st.hits {
            let Some(i) = self.npc_of(victim) else { continue };
            // A strike broken off by a blow reports DONE at once (`0x48d868..0x48d8b3`): his timer runs while he
            // reels [bin].
            if self.npcs[i].next_act == AFTER_STRIKE && scene.npc_struck(victim) {
                self.npcs[i].next_act = tick + SWORDFIGHT_INTERVAL_TICKS;
            }
            // The damage of an arrow (element 0x28, `0x473976`) posts no GOTHIT, only blows do
            // (`0x473665..0x473740`) [bin].
            if source.is_some_and(|s| st.arrow_hits.iter().any(|a| a.victim == victim && a.shooter == s)) {
                continue;
            }
            // The filter runs before the lock tests of `0x410620`.
            let hit_ok = self.allow(i, source, event::GOTHIT);
            if knocked_out(scene, victim) && self.unconscious.insert(victim) {
                self.allow(i, source, event::LOSE_CONSCIOUSNESS);
            }
            if let Some(j) = source.and_then(|s| self.npc_of(s))
                && self.npcs[j].sub == BRAWL_HITTING
                && self.npcs[j].body == Some(victim)
            {
                if knocked_out(scene, victim) {
                    self.brawl_victims.insert(victim, false);
                } else if hit_ok && !self.npcs[i].script_locked() {
                    self.npcs[i].body = source;
                    self.set(i, WONDERING, BRAWL_GOTHIT, tick);
                }
                continue;
            }
            // A conscious guard struck by a hero fights back at once.
            let Some(src) = source.filter(|_| hit_ok) else { continue };
            let n = &self.npcs[i];
            if n.role != Role::Guard
                || n.helpless()
                || scene.npc_disabled(victim)
                || !scene.actions.heroes.contains_key(&src)
            {
                continue;
            }
            if n.script_locked() {
                self.queue_event(victim, QueuedEvent::View(src), true); // GOTHIT is not passed on
            } else if n.main != ATTACKING {
                self.engage(scene, i, src, tick);
            } else if n.target != Some(src) {
                // `0x42eacb` [bin]: in a fight the striker only joins his opponents, he turns to him at the next
                // decision that says so; otherwise (`FUN_00432f80`) he goes for the striker.
                let at = scene.feet_of(src);
                if n.sub == SWORDFIGHT && n.lost == 0 && n.target.is_some_and(|cur| !scene.is_down(cur)) {
                    self.fights.insert((src, victim));
                } else {
                    let n = &mut self.npcs[i];
                    (n.target, n.last_seen, n.lost, n.contact) = (Some(src), at, 0, false);
                    self.face_point(scene, i, at);
                }
            }
        }
        for (victim, slot) in st.met {
            if let Some(i) = self.npc_of(victim) {
                self.meet_blow(scene, i, slot);
            }
        }
        for blow in &st.blows {
            self.see_blow(scene, blow, tick);
        }
        let hears = |ai: &Ai, scene: &Scene, i: usize, pos: Vec2, z: f32, radius: f32| {
            let me = ai.point3(scene, ai.npcs[i].sprite);
            perception::hear(me, perception::noise_point3(pos, z), radius) > 0.0
        };
        let sprites = scene.sprites.len();
        let known = |s: usize| (s < sprites).then_some(s);
        for n in st.noises {
            for i in 0..self.npcs.len() {
                let Npc { role, sprite, locked, .. } = self.npcs[i];
                if role == Role::Friendly
                    || sprite == n.source
                    || !self.reachable(scene, i)
                    || !hears(self, scene, i, n.pos, n.z, n.radius)
                    || !self.allow(i, known(n.source), event::HEAR)
                {
                    continue;
                }
                let ty = n.game_type;
                let minds = match role {
                    Role::Guard => self.guard_noise_reacts(scene, i, ty),
                    _ => ty == noise_type::CRY || ty == noise_type::WHISTLE && self.is_child(scene, i),
                };
                if !locked || minds {
                    self.post(scene, i, QueuedEvent::Noise { pos: n.pos, ty, radius: n.radius }, tick);
                }
            }
        }
        for h in st.heard {
            let noise = |ty| QueuedEvent::Noise { pos: h.pos, ty, radius: h.radius };
            let ev = match h.kind {
                HeardKind::Whistle => noise(noise_type::WHISTLE),
                HeardKind::Purse => noise(noise_type::PURSE),
                HeardKind::Apple => QueuedEvent::Apple { pos: h.pos },
            };
            for i in 0..self.npcs.len() {
                let Npc { role, sprite, .. } = self.npcs[i];
                let minds = match role {
                    Role::Guard => true,
                    Role::Civilian => h.kind == HeardKind::Whistle && self.is_child(scene, i),
                    Role::Friendly => false,
                };
                if minds
                    && sprite != h.source
                    && self.reachable(scene, i)
                    && h.to.map_or_else(|| hears(self, scene, i, h.pos, h.z, h.radius), |t| t == sprite)
                    && self.allow(i, known(h.source), ev.id())
                {
                    self.post(scene, i, ev, tick);
                }
            }
        }
    }

    /// Bodies in sight (`EVENT-SEESBODY`, `FUN_00488f60` case 1: every 8 ticks `key & 7 == 0`, cached in between,
    /// `0x4891e5..0x489238`); a comrade under a net counts as one (`FUN_0044a750`, net counter `+0x23c`) [bin].
    fn perceive_bodies(&mut self, scene: &mut Scene, i: usize, bodies: &[usize], tick: u64) {
        let observer = self.npcs[i].sprite;
        // Worth nothing to an observer on the heroes' side (`0x489559..0x489582`) [bin].
        if self.npcs[i].main >= ATTACKING
            || self.npcs[i].body.is_some()
            || (MONEY_REACTIONTIME..=LOOTING).contains(&self.npcs[i].sub)
            || !self.sheriff_side(scene, i)
            || self.npcs[i].napping()
            || self.npcs[i].helpless()
            || inside(&scene.sprites[observer])
        {
            self.sight_cache.retain(|&(o, t), _| o != observer || scene.sprites[t].kind == SpriteKind::Hero);
            return;
        }
        let key = (tick as u16).wrapping_add(self.actor_id(scene, i));
        let recompute = key & 7 == 0;
        let mut best: Option<(f32, f32, usize)> = None;
        let mut view = None;
        for &b in bodies {
            let bn = &scene.actions.npcs[&b];
            if b == observer
                || !(bn.down() || bn.netted.is_some())
                || bn.carried_by.is_some()
                || scene.sprites[b].hidden
                || self.npcs[i].known.contains(&b)
                || bn.unnoted && bn.down()
                || scene.placed_dead(b)
                || self.brawl_victims.contains_key(&b)
            {
                self.sight_cache.remove(&(observer, b));
                continue;
            }
            let (raw, score) = if recompute {
                let score = self.visibility_from(scene, i, b, &mut view, None);
                if score <= 0.0 {
                    self.sight_cache.remove(&(observer, b));
                    continue;
                }
                let raw = BODY_VALUE * score;
                self.sight_cache.insert((observer, b), (raw, score));
                (raw, score)
            } else {
                let Some(&(raw, score)) = self.sight_cache.get(&(observer, b)) else { continue };
                if raw <= 0.0 {
                    continue;
                }
                (raw, score)
            };
            // Ties by sprite: `actions.npcs` is a HashMap [eng], and a run must repeat exactly.
            if best.is_none_or(|x| score > x.1 || score == x.1 && b < x.2) {
                best = Some((raw, score, b));
            }
        }
        let Some((raw, _, b)) = best else { return };
        let mult = if scene.npc_bent(observer) { PERCEPTION_LOOKOUT_MULT } else { PERCEPTION_MULT };
        let n = &mut self.npcs[i];
        n.body_meter += (raw * mult).floor();
        if n.body_meter < METER_VIEW && n.main <= WONDERING {
            return; // `0x4887c0`: at once when he searches already
        }
        n.body_meter = 0.0;
        self.sight_cache.remove(&(observer, b));
        if self.allow(i, Some(b), event::SEESBODY) {
            self.post(scene, i, QueuedEvent::Body(b), tick);
        } else {
            self.npcs[i].known.push(b); // a dropped sighting is not offered again [eng]: the sight list drops it (`0x4885e9..0x488602`)
        }
    }

    /// Merry men and guards fight each other (`FUN_00488f60` kind 0 soldier `0x489054..0x489082` and side 0
    /// `0x4895b9..0x489609`: every 16 ticks `(tick + id) & 0xf == 0`, or every tick for side 1 when tracking or
    /// `+0x658 != 0`) [bin].
    fn perceive_foes(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let key = (tick as u16).wrapping_add(self.actor_id(scene, i));
        let n = &self.npcs[i];
        let force = self.sheriff_side(scene, i)
            && (n.tracking || (MONEY_REACTIONTIME..=TAKING_MONEY).contains(&n.sub) || Self::alert_level(n) != 0);
        if n.main >= ATTACKING
            || n.role == Role::Civilian
            || n.body.is_some()
            // Unarmed allies stay out of fights.
            || n.role == Role::Friendly && !n.ranged && scene.usable_strikes(n.sprite).is_empty()
        {
            return;
        }
        let foe = if n.role == Role::Friendly { Role::Guard } else { Role::Friendly };
        let me = self.pos(scene, i);
        let observer = n.sprite;
        let mult = if scene.npc_bent(observer) { PERCEPTION_LOOKOUT_MULT } else { PERCEPTION_MULT };
        let look = force || key & 0xf == 0;
        let (mut input, mut best) = (0.0, None);
        let mut view = None;
        for j in 0..self.npcs.len() {
            let o = &self.npcs[j];
            let t = o.sprite;
            if o.role != foe {
                continue;
            }
            // Neither seen now nor at the last look: nothing to do, whatever his state (most pairs of a crowd).
            let seen = if look { self.visibility_from(scene, i, t, &mut view, None) } else { 0.0 };
            if seen <= 0.0 && !self.sight_cache.contains_key(&(observer, t)) {
                continue;
            }
            if o.locked
                || scene.sprites[t].hidden
                || scene.is_down(t)
                || scene.npc_disabled(t)
            {
                continue;
            }
            // The score is kept between two looks, so it counts every tick (`0x489057..0x489094`) [bin].
            let raw = if look {
                let m = scene.sprites[t].motion.as_deref();
                let moving = m.is_some_and(|m| m.is_moving());
                let running = moving && m.is_some_and(|m| m.running);
                let gait = perception::movement_vis_mult(
                    false, moving, running, scene.sprites[t].anim, self.has_opponents(scene, t),
                );
                let raw = FOE_VALUE * seen * gait;
                if raw > 0.0 {
                    self.sight_cache.insert((observer, t), (raw, raw));
                } else {
                    self.sight_cache.remove(&(observer, t));
                }
                raw
            } else {
                self.sight_cache.get(&(observer, t)).map_or(0.0, |c| c.0)
            };
            if raw > 0.0 {
                input += (raw * mult).floor();
                let d = dist(self.pos(scene, j), me);
                if best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, j));
                }
            }
        }
        let Some((_, j)) = best else { return };
        let n = &mut self.npcs[i];
        n.meter += input;
        // Who searches already reacts at once (`FUN_004887a0`) [bin].
        if n.meter < METER_VIEW && n.main <= WONDERING {
            return;
        }
        n.meter = 0.0;
        let at = self.pos(scene, j);
        self.turn_to(scene, i, at);
        let t = self.npcs[j].sprite;
        let n = &mut self.npcs[i];
        (n.target, n.last_seen, n.lost, n.contact) = (Some(t), at, 0, false);
        self.set(i, ATTACKING, ATTACKING_REACTIONTIME, tick + 10);
    }

    /// Object sight (0x489b30) [bin]: test a point one unit above the ground, in front
    /// and in 3D range, then the cone and clear ray. No human posture or lamp modifiers.
    /// The distance score, 0 when out of sight.
    fn sees_item(&self, scene: &Scene, i: usize, pos: Vec2) -> f32 {
        let sp = &scene.sprites[self.npcs[i].sprite];
        let view = self.view(scene, i);
        if (view.eye[0] - pos.0).abs() > view.range {
            return 0.0;
        }
        let area = scene.nav.as_ref().and_then(|nav| nav.locate(pos, layer_of(sp)));
        let mut target = self.lift_in(area, pos);
        target[2] += 1.0;
        let f = view.forward();
        let dot = f.0 * (target[0] - view.eye[0]) + f.1 * (target[1] - view.eye[1]) * Y_STRETCH;
        let Some(d) = view.in_cone(target).filter(|d| dot >= 0.0 && d.space_sq <= view.range * view.range) else {
            return 0.0;
        };
        let (enabled, carts) = self.sight_blockers(scene);
        if !perception::line_of_sight(&self.prisms, enabled, &carts, view.eye, target) {
            return 0.0;
        }
        if d.ground_sq <= perception::NEAR2 { 1.0 } else { perception::distance_score(d.space_sq.sqrt(), view.range) }
    }

    /// EVENT-SEESOBJECT (0x42eaad) [bin]: kind 2 of `FUN_00487d00`. Each object in sight adds 4 × its distance score
    /// (`0x4894f8`, sampled every fourth tick) × 20 a tick; at 1000, or at once when he wonders or searches already
    /// (`0x4887df`), he notices all he sees. He keeps looking while collecting money.
    fn perceive_items(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        use crate::actions::items::SeenItem;
        let key = (tick as u16).wrapping_add(self.actor_id(scene, i));
        let n = &mut self.npcs[i];
        let collecting = (MONEY_REACTIONTIME..=LOOTING).contains(&n.sub);
        if n.role != Role::Guard || n.main >= ATTACKING || n.helpless() || n.body.is_some() && !collecting {
            n.object_input = 0.0;
            return;
        }
        let in_view = |ai: &Ai| {
            let n = &ai.npcs[i];
            let mut items = scene.seen_items();
            items.retain(|&(kind, s, _)| (!collecting || matches!(kind, SeenItem::Coin)) && !n.known.contains(&s));
            items.into_iter().map(|(kind, s, pos)| (kind, s, ai.sees_item(scene, i, pos))).filter(|x| x.2 > 0.0)
                .collect::<Vec<_>>()
        };
        if key & 3 == 0 {
            let mult = if scene.npc_bent(self.npcs[i].sprite) { PERCEPTION_LOOKOUT_MULT } else { PERCEPTION_MULT };
            let input = in_view(self).iter().map(|x| (OBJECT_VALUE * x.2 * mult).floor()).sum();
            self.npcs[i].object_input = input;
        }
        let n = &mut self.npcs[i];
        if n.object_input <= 0.0 {
            if tick.is_multiple_of(20) {
                n.object_meter = (n.object_meter - 1.0).max(0.0);
            }
            return;
        }
        n.object_meter += n.object_input;
        if n.object_meter < METER_VIEW && n.main <= DEFAULT {
            return;
        }
        (n.object_meter, n.object_input) = (0.0, 0.0);
        let items = in_view(self);
        for (kind, s, _) in items {
            if self.allow(i, Some(s), event::SEESOBJECT) {
                self.post(scene, i, QueuedEvent::Item(s), tick);
            }
            if kind == SeenItem::Ale {
                break;
            }
        }
    }

    /// FUN_00434710 [bin]: store additional coins in the seen list (+0x198) while
    /// reacting, approaching or picking one up. Only the first starts the timer.
    fn on_item(&mut self, scene: &mut Scene, i: usize, sprite: usize, tick: u64) {
        use crate::actions::items::SeenItem;
        let Some((kind, _, pos)) = scene.seen_items().into_iter().find(|x| x.1 == sprite) else { return };
        let n = &self.npcs[i];
        let (state, wait) = match kind {
            SeenItem::Ale if (0x35..=0x38).contains(&n.sub) => return,
            SeenItem::Ale => (ALE_REACTIONTIME, 60),
            SeenItem::Coin if (0x29..=0x34).contains(&n.sub) => {
                if !n.known.contains(&sprite) {
                    self.npcs[i].known.push(sprite);
                }
                return;
            }
            SeenItem::Coin => (MONEY_REACTIONTIME, if self.is_officer(scene, i) { 60 } else { 30 }),
        };
        self.drop_task(scene, i, pos);
        let n = &mut self.npcs[i];
        (n.body, n.last_seen, n.head) = (Some(sprite), pos, 0.0);
        if !n.known.contains(&sprite) {
            n.known.push(sprite);
        }
        self.set(i, WONDERING, state, tick + wait);
    }

    /// `0x425b83..0x425bda` and `0x4460f0` → `FUN_0048a350` [bin]: seeing another collector on the same side
    /// (substate `0x2a..=0x34`) within the front half-plane or `< 50` px with clear LOS makes him run.
    fn sees_coin_rival(&self, scene: &Scene, i: usize) -> bool {
        self.npcs.iter().enumerate().any(|(j, other)| {
            i != j && (APPROACHING_MONEY..=LOOTING).contains(&other.sub)
                && self.sheriff_side(scene, i) == self.sheriff_side(scene, j)
                && self.sees_collector(scene, i, j)
        })
    }

    /// Nearest remembered coin, even behind him (0x445d40). The original adds 300
    /// for another walk area. Placed props have no area, so it is located on his layer [eng].
    fn next_coin(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let after_brawl = (BRAWL_REACTIONTIME..=BRAWL_RECOVERING).contains(&self.npcs[i].sub);
        self.halt(scene, i);
        let n = &self.npcs[i];
        let me = self.pos(scene, i);
        let mover = scene.sprites[n.sprite].motion.as_deref();
        let area = mover.and_then(|m| m.area);
        let score = |pos| {
            let other = scene.nav.as_ref().and_then(|nav| nav.locate(pos, mover.map(|m| m.layer)));
            dist(me, pos) + if other == area { 0.0 } else { 300.0 }
        };
        let next = scene.actions.items.coins.iter()
            .filter(|c| !c.beggar_ignored && Some(c.sprite) != n.body && n.known.contains(&c.sprite))
            .min_by(|a, b| score(a.pos).total_cmp(&score(b.pos)));
        if let Some(c) = next {
            let (sprite, pos) = (c.sprite, c.pos);
            self.face_point(scene, i, pos);
            let n = &mut self.npcs[i];
            (n.body, n.last_seen) = (Some(sprite), pos);
            if after_brawl {
                self.set(i, WONDERING, RUNNING_FOR_MONEY, tick); // 0x4469e0
                self.go(scene, i, pos, true);
            } else {
                self.set(i, WONDERING, MONEY_REACTIONTIME, tick + 1); // 0x425ef2..0x425f03
            }
        } else {
            self.watch_for_money(scene, i, tick);
        }
    }

    /// State of the NPC on `sprite` after an item (net capture, release, wasp sting).
    pub fn set_item_state(&mut self, sprite: usize, main: u8, s: u8, until: u64) {
        let Some(i) = self.npc_of(sprite) else { return };
        self.release_seek_sprite(sprite);
        let n = &mut self.npcs[i];
        (n.goal, n.target, n.tracking, n.body, n.head) = (None, None, false, None, 0.0);
        n.set_sight_regrow(0);
        n.prog.clear();
        self.set(i, main, s, until);
    }

    /// `EVENT-STOP` (0x46) from the hero about to punch or strangle the NPC on `sprite` (`0x42ed93`, `0x40d37d`):
    /// unless off duty or in a fight he stops for [`STOP_EVENT_TICKS`] and then looks around [bin].
    pub fn on_event_stop(&mut self, scene: &mut Scene, sprite: usize) {
        let Some(i) = self.npc_of(sprite) else { return };
        let ev = QueuedEvent::Stop;
        if self.npcs[i].locks & LockOwner::Combat as u8 != 0 || !self.allow(i, None, ev.id()) {
            return;
        }
        if !self.npcs[i].locked {
            self.handle_event(scene, i, ev, true, scene.actions.now);
        } else if self.script_watching(scene, i).is_some() {
            self.queue_event(sprite, ev, false);
        }
    }

    /// `EVENT-ENTER-SWORDFIGHT` (0x17) to a walking guard: hero `h` has come up to him sword in hand (`0x42e87f`)
    /// [bin].
    pub fn on_enter_swordfight(&mut self, scene: &mut Scene, sprite: usize, h: usize) {
        let Some(i) = self.npc_of(sprite) else { return };
        let n = &self.npcs[i];
        if n.locked || n.main == NONE || n.sub == SCRIPT_DRIVEN || n.role != Role::Guard
            // A charging rider rides on.
            || (RIDER_APPROACHING..=RIDER_RETURNING).contains(&n.sub)
        {
            return;
        }
        if n.sub == SWORDFIGHT && n.target == Some(h) {
            return;
        }
        let hp = scene.feet_of(h);
        self.release_seek_sprite(sprite);
        self.turn_to(scene, i, hp);
        let n = &mut self.npcs[i];
        n.prog.clear();
        (n.target, n.last_seen, n.lost, n.body, n.head, n.next_repath) = (Some(h), hp, 0, None, 0.0, 0);
        n.next_act = scene.actions.now + SWORDFIGHT_INTERVAL_TICKS; // `0x42e8b5`
        self.set(i, ATTACKING, SWORDFIGHT, u64::MAX);
    }

    /// `EVENT-WASP-AWAY` (`0x1b`, `0x48d8bd`, `0x42d8cd..0x42d92b`) [bin].
    pub fn on_wasp_away(&mut self, sprite: usize, tick: u64) {
        let Some(i) = self.npc_of(sprite) else { return };
        let n = &mut self.npcs[i];
        if n.sub == WASP_IN_ARMOUR {
            n.set_sight_regrow(WASP_REGROW_START);
            n.head = -LOOK_SIDE;
            self.set(i, WONDERING, WONDERING_LOOKING_1, tick + WASP_AWAY_TICKS);
        }
    }

    /// Item substates (ale, money, net; `FUN_00424d50`) [bin]; true when handled.
    fn behave_items(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Npc { sub: cur, body: obj, until, sprite: si, .. } = self.npcs[i];
        let timed_out = tick >= until;
        let arrived = !self.moving(scene, i);
        match cur {
            BRAWL_REACTIONTIME..=LOOTING => self.behave_money(scene, i, tick),
            TAKING_MONEY => self.next_coin(scene, i, tick), // pickup animation finished
            MONEY_REACTIONTIME if !timed_out => {}
            MONEY_REACTIONTIME if !scene.soldier_takes_money(si) => {
                // FUN_00438cb0(7, 0) -> profile +0x54 (0x425a0b, 0x438d80) [bin].
                self.emit_radio_bark(si, 41, radio::BARK_FLAGS_PLAIN);
                self.set_marker(si, marker::RAIN_CLOUD, 50); // 0x425b19
                self.resume(scene, i);
            }
            MONEY_REACTIONTIME | APPROACHING_MONEY | RUNNING_FOR_MONEY => {
                let Some((coin, at)) = obj.and_then(|o| Some((o, scene.item_pos(o)?))) else {
                    self.next_coin(scene, i, tick);
                    return true;
                };
                let d = dist(self.pos(scene, i), at);
                if cur == MONEY_REACTIONTIME {
                    self.leave_patrol(scene, i);
                    self.set(i, WONDERING, APPROACHING_MONEY, tick + 5); // 0x425afc
                    if d >= 25.0 && !self.go(scene, i, at, false) {
                        self.resume(scene, i);
                    }
                } else if d <= 20.0 || arrived {
                    // Walk to within 20 (0x425acc), accept arrival below 25 (0x425d06) [bin].
                    self.turn_to(scene, i, at);
                    if d < 25.0 && scene.npc_pick_up_coin(si, coin) {
                        self.coin_claimed(scene, i, coin, tick);
                        self.set(i, WONDERING, TAKING_MONEY, tick);
                    } else {
                        self.resume(scene, i);
                    }
                } else if cur == APPROACHING_MONEY && timed_out {
                    if self.sees_coin_rival(scene, i) && self.go(scene, i, at, true) {
                        self.set(i, WONDERING, RUNNING_FOR_MONEY, u64::MAX);
                    } else {
                        self.npcs[i].until = tick + 20; // 0x42bda2
                    }
                }
            }
            ALE_REACTIONTIME => {
                if !timed_out {
                    return true;
                }
                let Some(at) = obj.and_then(|o| scene.item_pos(o)) else {
                    self.resume(scene, i);
                    return true;
                };
                if !scene.soldier_takes_ale(si) {
                    // FUN_00438cb0(6, 0) -> profile +0x50 (0x425583, 0x438d5f) [bin].
                    self.emit_radio_bark(si, 35, radio::BARK_FLAGS_PLAIN);
                    self.set_marker(si, marker::RAIN_CLOUD, 50); // 0x425667
                    self.resume(scene, i);
                    return true;
                }
                self.npcs[i].last_seen = at;
                self.leave_patrol(scene, i);
                self.set(i, WONDERING, APPROACHING_ALE, u64::MAX);
                if !self.go(scene, i, at, false) && dist(self.pos(scene, i), at) > CONTACT {
                    self.resume(scene, i);
                }
            }
            APPROACHING_ALE => {
                let Some((o, at)) = obj.and_then(|o| Some((o, scene.item_pos(o)?))) else {
                    self.halt(scene, i);
                    self.set(i, WONDERING, ALE_AWAY, tick + 30);
                    return true;
                };
                if !arrived {
                    return true;
                }
                if dist(self.pos(scene, i), at) > CONTACT {
                    self.resume(scene, i);
                    return true;
                }
                self.face_point(scene, i, at);
                if scene.npc_drink(si, o) {
                    self.set(i, WONDERING, DRINKING_ALE, tick + 1);
                } else {
                    self.resume(scene, i);
                }
            }
            // Ends once the net is off and the rescuer back on his feet.
            TAKING_NET => {
                if timed_out && !scene.npc_busy(si) {
                    if let Some(b) = obj.filter(|&b| scene.net_of(b).is_none()) {
                        self.forget_known(b);
                    }
                    self.resume(scene, i);
                }
            }
            DRINKING_ALE | ALE_AWAY => {
                if timed_out {
                    self.resume(scene, i);
                }
            }
            SEEKING_NET => {
                let Some(b) = obj.filter(|&b| scene.net_of(b).is_some()) else {
                    self.resume(scene, i);
                    return true;
                };
                let bp = scene.feet_of(b);
                if arrived || dist(self.pos(scene, i), bp) < CONTACT {
                    self.turn_to(scene, i, bp);
                    if dist(self.pos(scene, i), bp) > CONTACT * 1.5 {
                        self.resume(scene, i); // could not get there
                    } else {
                        // No timer: it ends with his orders (`0x427b38`) [bin].
                        scene.npc_take_net_off(si, b);
                        self.set(i, SEEKING, TAKING_NET, tick);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    fn carried_or_gone(&self, scene: &Scene, j: usize) -> bool {
        let s = self.npcs[j].sprite;
        scene.actions.npcs.get(&s).is_some_and(|n| n.carried_by.is_some())
            || scene.sprites[s].hidden && scene.npc_disabled(s)
    }

    // --- behaviour

    fn set(&mut self, i: usize, main: u8, s: u8, until: u64) {
        let Npc { sprite: si, sub: old, target, .. } = self.npcs[i];
        if s != SCRIPT_DRIVEN {
            self.script_hold.remove(&si);
        }
        // Stands for `EVENT-ENTER-SWORDFIGHT` / `QUIT` (P0 = the opponent); the verdict is not used [eng]: the
        // fight is on already.
        match (old == SWORDFIGHT, s == SWORDFIGHT) {
            (false, true) => _ = self.allow(i, target, event::ENTER_SWORDFIGHT),
            (true, false) => _ = self.allow(i, target, event::QUIT_SWORDFIGHT),
            _ => {}
        }
        if (old == SWORDFIGHT) != (s == SWORDFIGHT) && old != STEP_BACK && s != STEP_BACK {
            self.leave_line(i);
        }
        self.notify_state(i, main);
        if main == DEFAULT {
            self.attention.remove(&i); // the duty function, `0x4356d4`
        }
        let n = &mut self.npcs[i];
        if (old == WONDERING_WATCHING || n.combat_alerted()) && main < ATTACKING
            && !matches!(s, WONDERING_WATCHING | SEEKING_COMBAT_ALERT_REACTIONTIME | SEEKING_COMBAT_ALERT)
        {
            n.tracking = false;
        }
        (n.main, n.sub, n.until) = (main, s, until);
        n.request_weapon();
    }

    /// `FilterAIEvent` verdict on internal event `ev` from sprite `src` (`0x410620` → `FUN_004032a0`, [`filter`]);
    /// `true` without a filter.
    pub(crate) fn allow(&mut self, i: usize, src: Option<usize>, ev: u8) -> bool {
        let si = self.npcs[i].sprite;
        !self.filtered.contains(&si)
            || self.filter.0.as_mut().is_none_or(|f| f.filter(si, src, filter::script_code(ev)))
    }

    /// Main-state notification `100 + main` (`0x40ddc4`), P0 = the NPC for mains 0–3, else its target; sent before
    /// the state is stored, the verdict is ignored [bin].
    fn notify_state(&mut self, i: usize, main: u8) {
        let si = self.npcs[i].sprite;
        if let Some(f) = self.filter.0.as_mut().filter(|_| self.filtered.contains(&si)) {
            f.filter(si, if main <= SEEKING { Some(si) } else { self.npcs[i].target }, filter::state_code(main));
        }
    }

    /// Script `SetAIState` (#125, `FUN_00575c80`): 1 = back to duty (`EVENT-RETURN-TO-DUTY` 0x15), 3 = search around
    /// himself (soldiers only), 5 = flee (`FUN_004132d0(7, 0, 2)`), 7 = wait for the script; others are script
    /// errors [bin]. 7 only changes the state (`0x575dda`): he walks his way to its end and waits there [bin].
    pub fn script_set_state(&mut self, scene: &mut Scene, sprite: usize, state: i32, tick: u64) -> bool {
        let Some(i) = self.npc_of(sprite) else { return false };
        if !matches!(state, 1 | 3 | 5 | 7) || state == 3 && self.npcs[i].role == Role::Civilian {
            return false;
        }
        self.script_hold.remove(&sprite);
        match state {
            1 => {
                if self.allow(i, None, 0x15) && !self.npcs[i].locked {
                    self.resume(scene, i);
                }
            }
            3 => {
                let here = self.pos(scene, i);
                self.npcs[i].attend(here);
                self.npcs[i].prog.clear();
                self.set(i, SEEKING, SEEKPOINT, u64::MAX);
                self.start_seek_search(scene, i, here, BODY_SEARCH_RADIUS, tick);
            }
            5 => self.flee_from(scene, i, None, flee::SCRIPT_RUNS, tick),
            _ => {
                self.release_seek_sprite(sprite);
                let n = &mut self.npcs[i];
                n.prog.clear();
                (n.tracking, n.head, n.target) = (false, 0.0, None);
                self.set(i, DEFAULT, SCRIPT_DRIVEN, u64::MAX);
                self.script_hold.insert(sprite);
            }
        }
        true
    }

    pub fn queued_count(&self) -> usize {
        self.queued_events.values().map(VecDeque::len).sum::<usize>()
            + self.seek_queue.values().map(VecDeque::len).sum::<usize>()
            + self.seek_beggars.values().map(VecDeque::len).sum::<usize>()
            + self.npcs.iter().map(|n| n.prog.len()).sum::<usize>()
    }

    pub fn serialize_script_watch(&self, w: &mut BinWriter) {
        w.put(&self.script_watch);
        w.put(&self.queued_events);
        w.put(&self.script_breaks);
        w.put(&self.attention);
    }

    pub fn restore_script_watch(&mut self, r: &mut BinReader<'_>) -> anyhow::Result<()> {
        self.script_watch = r.get()?;
        self.queued_events = r.get()?;
        self.script_breaks = r.get()?;
        self.attention = r.get()?;
        Ok(())
    }

    fn behave(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) {
        if self.behave_items(scene, i, tick)
            || self.behave_noise(scene, i, tick)
            || self.behave_shot(scene, i, tick)
            || self.behave_dispatch(scene, i, tick)
            || self.behave_informer(scene, i, tick)
            || self.behave_radio(scene, i, tick)
            || self.behave_ambush(scene, i, tick)
            || self.behave_patrol(scene, i, tick)
            || self.behave_check_for(scene, i, tick)
        {
            return;
        }
        let n = &self.npcs[i];
        let Npc { main, sub: cur, until, sprite: si, last_seen: at, target, body, .. } = *n;
        let timed_out = tick >= until;
        let arrived = !self.moving(scene, i);
        match cur {
            GOTOROUTE | ENROUTE => {
                if n.goal.is_none() {
                    self.head_to_waypoint(scene, i);
                } else if arrived {
                    self.npcs[i].goal = None;
                    if self.npcs[i].posted {
                        self.resume(scene, i);
                    } else {
                        self.at_waypoint(scene, i, tick);
                    }
                }
            }
            GOTOPOST_TURN if !scene.npc_busy(si) => self.on_post(scene, i),
            ONPOST | ONPOST_LOOKING_SIDEWARDS if timed_out => {
                let n = &mut self.npcs[i];
                n.head = 0.0;
                if n.prog.is_empty() && n.posted {
                    n.sub = ONPOST;
                } else {
                    self.run_program(scene, i, tick);
                }
            }
            BODY_REACTIONTIME if timed_out => {
                if self.delegate_body(scene, i, tick) {
                    return; // an officer deals with it
                }
                match self.npcs[i].body {
                    Some(b) => self.go_to_body(scene, i, b, tick),
                    None => self.body_alarm(scene, i, tick),
                }
            }
            SEEKING_BODY => {
                let there = |&b: &usize| {
                    scene.sprites.get(b).is_some_and(|s| !s.hidden)
                        && scene.actions.npcs.get(&b).is_some_and(|n| n.down() && n.carried_by.is_none())
                };
                let Some(b) = body.filter(there) else {
                    self.npcs[i].body = None;
                    if !arrived {
                        self.set(i, SEEKING, SEEKPOINT, u64::MAX);
                    }
                    if arrived || !self.go(scene, i, at, false) {
                        self.start_body_search(scene, i, at, tick);
                    }
                    return;
                };
                if dist(self.pos(scene, i), scene.feet_of(b)) <= CONTACT {
                    self.at_body(scene, i, tick);
                } else if arrived {
                    self.body_alarm(scene, i, tick);
                }
            }
            // Kneeling is over: the alarm, then the search (`0x427754` / `0x427840`).
            LOOKING_DEAD_BODY | AWAKENING_SLEEPER => {
                self.npcs[i].body = None;
                self.events.push(AiEvent::Alert { npc: i, pos: at });
                self.start_body_search(scene, i, at, tick);
            }
            RUN_TO_ALERT_SOLDIERS if arrived => self.alert_the_house(scene, i, tick),
            RUN_TO_ALERT_SOLDIERS => {}
            RUN_FOR_ARROWS => self.run_for_arrows(scene, i, arrived, tick),
            MERRY_MAN_RUN_TO_LEAVE_MAP => self.run_to_leave_map(scene, i, arrived, timed_out, tick),
            MERRY_MAN_LEAVE_MAP => self.leave_map_offscreen(scene, i, arrived),
            RUN_TO_DOOR | FLEEING_PANIC | HIDING => {
                self.behave_flee(scene, i, tick);
            }
            // `0x42bd52..0x42bdb1` [bin]: every 20 ticks re-check `dist < 100` and target KO (`+0x1ce != 0`);
            // re-arm 20 ticks while held, else `0x42740c` resume.
            MENACING_PC_IN_COMA => {
                let awake_or_gone = target.is_none_or(|h| scene.sprites[h].hidden || hero_up(scene, h));
                if awake_or_gone {
                    (self.npcs[i].target, self.npcs[i].contact) = (None, false);
                    if let Some(h) = target.filter(|&h| hero_up(scene, h) && self.visibility(scene, i, h) > 0.0) {
                        self.on_view(scene, i, h, tick);
                    } else {
                        self.resume(scene, i);
                    }
                } else if timed_out {
                    let still_held = target.is_some_and(|h| {
                        scene.actions.heroes.get(&h).is_some_and(|x| x.down() && x.health > 0)
                            && dist(self.pos(scene, i), scene.feet_of(h)) < MENACING_DIST
                    });
                    if still_held {
                        self.npcs[i].until = tick + MENACING_CHECK_TICKS;
                    } else {
                        (self.npcs[i].target, self.npcs[i].contact) = (None, false);
                        self.resume(scene, i);
                    }
                }
            }
            SEEKING_COMBAT_ALERT_REACTIONTIME if timed_out => {
                self.set(i, SEEKING, SEEKING_COMBAT_ALERT, u64::MAX);
                if !self.go(scene, i, at, true) {
                    self.start_seek_search(scene, i, at, BODY_SEARCH_RADIUS, tick);
                }
            }
            SEEKING_COMBAT_ALERT if dist(self.pos(scene, i), at) < 50.0 => {
                self.halt(scene, i);
                self.start_seek_search(scene, i, at, BODY_SEARCH_RADIUS, tick);
            }
            SEEKPOINT | SEEKING_COMBAT_ALERT => {
                if arrived && self.seek_queue.contains_key(&si) {
                    self.arrive_at_seek(scene, i, tick);
                } else if arrived {
                    self.start_seek_search(scene, i, at, BODY_SEARCH_RADIUS, tick);
                }
            }
            SEEKPOINT_WATCHING if timed_out => {
                if self.seek_queue.contains_key(&si) {
                    let left = self.next_rand() & 1 != 0;
                    let until = self.glance(scene, i, left, true, tick);
                    self.set(i, SEEKING, SEEKPOINT_LOOKING_LEFT_OR_RIGHT, until);
                } else {
                    self.npcs[i].head = 0.0;
                    self.set(i, main, WONDERING_LOOKING_1, tick + WONDER_LOOK_TICKS);
                }
            }
            SEEKPOINT_LOOKING_LEFT_OR_RIGHT if timed_out => {
                self.npcs[i].head = 0.0;
                self.begin_seek_look(scene, i, tick);
            }
            SEEKPOINT_APPROACHING_BEGGAR => {
                let beggar = body.filter(|&b| !scene.sprites[b].hidden && !scene.npc_disabled(b));
                let d = beggar.map_or(f32::MAX, |b| dist(self.pos(scene, i), scene.feet_of(b)));
                if d > 55.0 && !arrived {
                    return;
                }
                if let Some(b) = beggar.filter(|_| d <= 120.0) {
                    self.begin_identify(scene, i, b, tick);
                } else {
                    self.npcs[i].body = None;
                    self.advance_seek(scene, i, tick);
                }
            }
            SEEKPOINT_IDENTIFYING_BEGGAR_1 if timed_out => {
                // He straightens up first.
                if scene.npc_stoop(si, false) {
                    return;
                }
                self.npcs[i].body = None;
                // A PC goes straight to combat (0x4281f3), bypassing the real
                // beggar's 0x51. Only a bow user posts undisguise (0x428241).
                if let Some(h) = body.filter(|&b| scene.is_disguised(b) && !scene.hero_down(b)) {
                    self.events.push(AiEvent::Detected { npc: i, hero: h });
                    self.attention.insert(i, attention::ENEMY);
                    if self.npcs[i].ranged {
                        let _ = scene.order_disguise(h);
                        self.drop_task(scene, i, scene.feet_of(h));
                        let n = &mut self.npcs[i];
                        (n.target, n.lost, n.tracking) = (Some(h), 0, true);
                        self.set(i, ATTACKING, BOW_SHOOTING, tick);
                        if scene.npc_shoot(si, h) {
                            let left = self.archery.quiver.entry(si).or_insert(archery::QUIVER);
                            *left = left.saturating_sub(1);
                        }
                    } else {
                        self.on_enter_swordfight(scene, si, h); // 0x42bb7c → 0x42ff55
                    }
                } else {
                    self.advance_seek(scene, i, tick);
                }
            }
            // `FUN_00424d50` cases 0x1a / 0x1c / 0x1e [bin].
            WONDERING_LOOKING_1 | WONDERING_LOOKING_2 | WONDERING_LOOKING_3 if timed_out => {
                let left = self.next_rand() & 1 == 0;
                let until = self.glance(scene, i, left, main >= SEEKING, tick);
                self.set(i, WONDERING, cur + 1, until); // `0x425352`, whatever the main state was
            }
            // Cases 0x1b / 0x1d [bin].
            WONDERING_LOOKING_1_SIDEWARDS | WONDERING_LOOKING_2_SIDEWARDS if timed_out => {
                self.npcs[i].head = 0.0;
                self.face(scene, i, facing(&scene.sprites[si]).wrapping_add(WONDER_TURN_STEP));
                let wait = WONDER_LOOK_TICKS + u64::from(self.next_rand() & 7);
                self.set(i, WONDERING, cur + 1, tick + wait);
            }
            // A civilian goes back to what he did (`0x40ca7f`).
            // Cases 0x04 (on DONE: he stands) and 0xfc (on TIMER): the alert route, then a look around
            // (`0x424db6..0x424e2a`, `0x42a2f3..0x42a36a`) [bin].
            SEEKING_GOT_STOP_EVENT if timed_out && n.role != Role::Civilian => {
                self.take_alert_path(scene, i);
                self.set(i, WONDERING, WONDERING_LOOKING_1, tick + WONDER_LOOK_TICKS);
            }
            SLEEPING_AWAKENING => {
                self.take_alert_path(scene, i);
                self.set(i, WONDERING, WONDERING_LOOKING_1, tick + WONDER_LOOK_TICKS);
            }
            // Pre-v42 saves only have a deadline. Also recover if the sequence was cancelled.
            OFFICER_GIVING_ORDERS if timed_out => {
                self.on_combat_orders_done(si, tick);
            }
            // 0x42b7e2 [bin]: reconsider the fight on TIMER, without tracking a moving
            // target with the body during the wait.
            OFFICER_GIVING_ORDERS_WAITING if !timed_out => {}
            // `0x42a39e..0x42a448` [bin]: turned, 10 ticks (1 within 30 px) to the decision. The branch with the time
            // by intelligence (`0x42a44a`) is dead, his main state is 4 already.
            ATTACKING_REACTIONTIME_TURNING => {
                if timed_out || self.turn_left(scene, i) == 0 {
                    let near = target.is_some_and(|h| dist(self.pos(scene, i), scene.feet_of(h)) < 30.0);
                    self.set(i, ATTACKING, ATTACKING_REACTIONTIME, tick + if near { 1 } else { REACT_TICKS });
                }
            }
            ATTACKING_REACTIONTIME | OFFICER_GIVING_ORDERS_WAITING => {
                let seen = |&h: &usize| {
                    !scene.sprites[h].hidden && !scene.is_down(h) && self.visibility(scene, i, h) > 0.0
                };
                if let Some(h) = target.filter(seen) {
                    let hp = scene.feet_of(h);
                    (self.npcs[i].last_seen, self.npcs[i].lost) = (hp, 0);
                } else if cur == OFFICER_GIVING_ORDERS_WAITING {
                    // 0x42c07b: no enemy left. Search around +0xd0 without a preferred direction.
                    let n = &mut self.npcs[i];
                    (n.target, n.contact, n.tracking, n.head) = (None, false, false, 0.0);
                    self.start_seek_search_with_flags(scene, i, at, BODY_SEARCH_RADIUS, SEEK_FLAG_LOOK_DIRECTED, tick);
                    return;
                }
                if timed_out {
                    self.decide(scene, i, heroes, tick);
                }
            }
            OVERVIEW | APPROACH_TO_OBSERVE | OBSERVE | OBSERVE_AND_MOVE | PROUD..=PROUD_APPROACH => {
                self.behave_aside(scene, i, heroes, tick)
            }
            RUNNING_TO_LADDER | WAITING_AT_LADDER | RUNNING_TO_LIMIT | WAITING_AT_LIMIT => {
                self.behave_held_up(scene, i, tick)
            }
            RUNNING_TO_ENEMY
            | SWORDFIGHT
            | BOW_AIMING
            | BOW_SHOOTING
            | BOW_LOADING
            | BOW_OBSERVING
            | ARCHER_RETIRE
            | ARCHER_RETIRE_TURN
            | ARCHER_RUN_ON_PATH
            | ARCHER_FINAL_SPRINT => self.chase(scene, i, tick),
            STEP_BACK => self.behave_step_back(scene, i, tick),
            RIDER_APPROACHING | RIDER_PASSING | RIDER_GETTING_DISTANCE | RIDER_RETURNING => {
                self.behave_charge(scene, i, heroes, tick)
            }
            PROTECTING_WITH_SHIELD
            | ADVANCING_WITH_SHIELD
            | BOW_RUNNING_BEHIND_SHIELD_BEARER
            | PHALANX
            | RUNNING_TO_PHALANX => self.behave_shield(scene, i, tick),
            _ if timed_out => self.resume(scene, i),
            _ => {}
        }
    }

    fn chase(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Npc { target, sprite: si, ranged, .. } = self.npcs[i];
        let Some(mut h) = target else {
            self.resume(scene, i);
            return;
        };
        // `0x42f008` [bin]: not the man on somebody's hands but the one who holds him.
        if !ranged
            && let Some(LegUp::Rider { phase: RiderPhase::OnHands, base, .. }) = scene.legup_of(h)
        {
            h = base;
            self.npcs[i].target = Some(h);
        }
        let hp = scene.feet_of(h);
        let h_layer = layer_of(&scene.sprites[h]);
        let me = self.pos(scene, i);
        if self.archer_running(scene, i, hp) {
            return;
        }
        let hidden = scene.sprites[h].hidden;
        let visible = !hidden && self.visibility(scene, i, h) > 0.0;
        let n = &mut self.npcs[i];
        if visible {
            (n.last_seen, n.lost) = (hp, 0);
        } else {
            n.lost += 1;
        }
        let lost = n.lost;
        if lost > 0 && !hidden && !scene.is_down(h) {
            // An archer on his shooting point keeps watching from there for a long while.
            if lost < archery::HOLD_LOST_TICKS && self.holds_shooting_point(i) {
                self.hold_shooting_point(scene, i);
                return;
            }
            if ranged && self.hold_bent(scene, i) {
                return;
            }
            if ranged && self.npcs[i].sub != SWORDFIGHT && dist(me, hp) > archery::MELEE_MAX {
                self.archer_lost_sight(scene, i, h, tick);
                return;
            }
        }
        let hero = scene.actions.heroes.contains_key(&h);
        // 0x4883e7, 0x42ca66..0x42cc6b [bin]: LOST-VIEW is an edge. Ignore a
        // cone exit with clear all-round sight, or a tracked point behind the soldier, or while he sees another enemy.
        let edge = lost == 1 && !hidden && !scene.is_down(h)
            && matches!(self.npcs[i].sub, RUNNING_TO_ENEMY | SWORDFIGHT)
            && self.allow(i, Some(h), event::LOST_VIEW) && !self.sees_around(scene, i, h);
        let gone = hidden || edge && {
            let from = self.point3(scene, si);
            let to = self.point3(scene, h);
            let angle = f32::from(facing(&scene.sprites[si])) * std::f32::consts::FRAC_PI_8;
            (to[0] - from[0]) * angle.sin() >= (to[1] - from[1]) * Y_STRETCH * angle.cos()
                && !self.sees_other_enemy(scene, i, h)
        };
        if gone {
            let at = if hidden { self.npcs[i].last_seen } else { hp };
            let n = &mut self.npcs[i];
            (n.target, n.contact, n.tracking, n.head) = (None, false, false, 0.0);
            if hero {
                self.start_lost_enemy_search(scene, i, at, Some(facing(&scene.sprites[h])), tick);
            } else {
                // `0x42cc75..0x42cd2c` [bin]: no search for anybody but a hero, he turns there and goes back to duty.
                self.turn_to(scene, i, at);
                self.resume(scene, i);
            }
            return;
        }
        // From here on he knows where his enemy is without seeing him (`0x42f90e`) [bin].
        self.npcs[i].last_seen = hp;
        if !hero && scene.is_down(h) {
            // `0x42cef4`: after his last swordfight a merry man leaves a forest map (`FUN_0044d1d0`) [bin].
            let was_melee = self.npcs[i].sub == SWORDFIGHT;
            self.npcs[i].target = None;
            let fought = |o: &Npc| o.target == Some(si) && o.sub == SWORDFIGHT && !scene.is_down(o.sprite);
            if !(was_melee
                && self.is_forest_merry_man(scene, i)
                && !self.npcs.iter().any(fought)
                && self.start_leave_map(scene, i, tick))
            {
                self.resume(scene, i);
            }
            return;
        }
        if scene.hero_down(h) {
            self.turn_to(scene, i, hp);
            // `0x42ac7d`, `0x42ad32`, `0x42adb7` [bin]: `(5 MENACING, 0xd9)` with 20-tick check timer.
            self.set(i, MENACING, MENACING_PC_IN_COMA, tick + MENACING_CHECK_TICKS);
            return;
        }
        if !ranged && self.chase_try_shield(scene, i, tick)
            || ranged && visible && self.chase_archer(scene, i, h, hp, h_layer, tick)
        {
            return;
        }
        // Both measures are raw: the map distance (`0x5fc6a0(1.0)`) for the approach, 3D for the stance [bin].
        let flat = (me.0 - hp.0).hypot(me.1 - hp.1);
        let reach = |scene: &Scene, s: usize, k: usize| scene.sword_of(s).map_or(CONTACT, |p| f32::from(p.dist[k]));
        let approach = reach(scene, si, 1);
        if self.npcs[i].sub != SWORDFIGHT {
            let checks = tick >= self.npcs[i].next_repath;
            if checks {
                self.swap_enemies(scene, i);
                if self.npcs[i].target != Some(h) {
                    return; // the next tick takes him up
                }
                if self.run_to_ladder(scene, i, h, tick) {
                    return;
                }
            }
            // `0x42f69f..0x42f6bb` [bin]: within `dist[1] + 10` at a 10-tick check, or arrived `dist[1]` before him.
            let near = flat <= if checks { approach + APPROACH_SLACK } else { approach };
            // Across a low jump he fights from his end of it (`0x42f978..0x42fad2`) [bin].
            let line = self.strike_line(scene, si, h);
            let moving = self.moving(scene, i);
            let at_line = line.is_some() && !moving && self.npcs[i].goal.is_some();
            if (near || at_line) && self.can_cross_swords(scene, si, h) {
                self.npcs[i].contact = true;
                self.events.push(AiEvent::ReachedHero { npc: i, hero: h });
                self.turn_to(scene, i, hp);
                // `FUN_0042fe00`: `(4, 0xa0)`, timer 20 (`0x42ff63`) [bin].
                self.set(i, ATTACKING, SWORDFIGHT, u64::MAX);
                self.npcs[i].next_act = tick + SWORDFIGHT_INTERVAL_TICKS;
                return;
            }
            let n = &mut self.npcs[i];
            (n.contact, n.sub) = (false, RUNNING_TO_ENEMY);
            if checks || (!moving && n.goal.is_some()) {
                // `FUN_0042ef80` (`0x42fc61`, `0x42fcf2`, `0x42f967`) [bin]: flat 10-tick re-path timer.
                n.next_repath = tick + CHASE_REPATH_TICKS;
                let area = scene.sprites[si].motion.as_deref().and_then(|m| m.area);
                let (at, area) = line.map_or((hp, None), |p| (p, area));
                if !self.go_into(scene, i, at, h_layer, area, true) {
                    if self.run_to_limit(scene, i, h) {
                        return;
                    }
                    self.npcs[i].goal = None;
                    // No way to an enemy out of sight: back to duty (`0x44d190` → `FUN_00430300(0)`) [bin].
                    if !visible {
                        (self.npcs[i].target, self.npcs[i].contact) = (None, false);
                        self.resume(scene, i);
                    }
                }
            }
            return;
        }
        // The stance tick ends the fight beyond either man's `dist[3]` (`0x47dcc7..0x47dd7a`), he puts the sword
        // away and runs after him again (`0x42cec9` → `(4, 0xa3)`, `0x42abd0`) [bin].
        if !self.can_cross_swords(scene, si, h) {
            self.halt(scene, i);
            self.npcs[i].contact = false;
            self.set(i, ATTACKING, RUNNING_TO_ENEMY, u64::MAX);
            self.npcs[i].next_repath = tick + QUIT_SWORDFIGHT_TICKS;
            return;
        }
        // `(4, 0xad)`, the step up to him, is the walk (a goal) within [`SWORDFIGHT`]; on arrival he decides at once
        // (`0x42aba0..0x42abc6`) [bin].
        if self.placing(scene, i, tick) {
            return;
        }
        if self.npcs[i].goal.is_some() {
            if flat > approach && self.moving(scene, i) {
                return;
            }
            self.npcs[i].next_act = tick;
        }
        self.turn_to(scene, i, hp);
        if self.npcs[i].next_act == AFTER_STRIKE {
            self.npcs[i].next_act = tick + SWORDFIGHT_INTERVAL_TICKS; // `(4, 0xa1)` DONE, `0x42a589..0x42a5a1` [bin]
        }
        if tick < self.npcs[i].next_act {
            return;
        }
        self.npcs[i].next_act = tick + SWORDFIGHT_INTERVAL_TICKS; // `0x43db83`
        if let Some(other) = self.comrades_enemy(scene, i, h) {
            // That may be `h` himself: the decision ends here all the same (`0x43e2f2`).
            if other != h {
                let n = &mut self.npcs[i];
                (n.target, n.last_seen, n.lost, n.contact) = (Some(other), scene.feet_of(other), 0, false);
            }
            return;
        }
        if self.stupid_melee || self.turn_left(scene, i) > 1 {
            return; // `0x43e330`, `0x43def9..0x43df07`
        }
        // `0x43e383..0x43e468` [bin]: an ordinary soldier of skill 60 runs up to an enemy who falters.
        if std::mem::take(&mut self.npcs[i].rushes)
            && self.rank(scene, i) == 0
            && flat > reach(scene, si, 2)
            && scene.soldier_skill(si) >= 60
        {
            self.go_to(scene, i, hp, h_layer, true);
            return;
        }
        if self.take_position(scene, i, h, tick) {
            return;
        }
        // `0x43e67c..0x43e764` [bin]: out of `dist[2]` of both he steps up to `dist[1]`, a combat trainer does not
        // (`+0xa39`, `0x47e263`); only trainers are `invulnerable` [eng].
        if flat > reach(scene, si, 2).max(reach(scene, h, 2)) {
            if !scene.actions.invulnerable.contains(&si) && !self.go_to(scene, i, hp, h_layer, false) {
                self.npcs[i].goal = None;
            }
            return;
        }
        let strikes = scene.usable_strikes(si);
        let foe = Melee {
            h,
            skill: scene.soldier_skill(si),
            drunk: drunkenness(scene, si),
        };
        self.melee(scene, i, &foe, &strikes);
    }

    /// An enemy other than `h` is in his sight (AI list `+0x2e4` after `FUN_00430020`) [bin].
    fn sees_other_enemy(&self, scene: &Scene, i: usize, h: usize) -> bool {
        let side = self.sheriff_side(scene, i);
        let npcs = self.npcs.iter().filter(|o| o.role != Role::Civilian).map(|o| o.sprite);
        scene.actions.heroes.keys().copied().chain(npcs).any(|o| {
            o != h && self.side_of(scene, o) != side && !scene.sprites[o].hidden && !scene.is_down(o)
                && self.visibility(scene, i, o) > 0.0
        })
    }

    /// `a` and `b` can fight with swords (`FUN_0047c600`, `0x47dcc7..0x47dd7a`) [bin]: within the last reach of both,
    /// on one walk area or at most 40 px apart in height. The free line is left to the chase [eng], which
    /// loses sight of him behind the same walls.
    fn can_cross_swords(&self, scene: &Scene, a: usize, b: usize) -> bool {
        let reach = |s: usize| scene.sword_of(s).map_or(NO_SWORD_LEASH, |p| f32::from(p.dist[3]));
        let area = |s: usize| scene.sprites[s].motion.as_deref().and_then(|m| m.area);
        let dz = (self.point3(scene, a)[2] - self.point3(scene, b)[2]).abs();
        scene.blow_dist(a, b) <= reach(a).min(reach(b)) && (dz <= 40.0 || area(a) == area(b))
    }

    /// `0x43dfcc..0x43e2fe` [bin]: when somebody else fights his opponent `h` too, he relieves the nearest comrade
    /// within 500 px who has two or more opponents. He takes the one nearest to himself, if none of the others
    /// around `h` is nearer to that enemy.
    fn comrades_enemy(&self, scene: &Scene, i: usize, h: usize) -> Option<usize> {
        let si = self.npcs[i].sprite;
        let around = |x: usize| self.fights.iter().filter(move |f| f.0 == x).map(|f| f.1);
        let enemies = |g: usize| self.fights.iter().filter(move |f| f.1 == g).map(|f| f.0);
        if around(h).count() <= 1 {
            return None;
        }
        let gap = |a: usize, b: usize| dist(scene.feet_of(a), scene.feet_of(b));
        let nearest = |to: usize, of: &mut dyn Iterator<Item = usize>| {
            of.min_by(|&a, &b| gap(a, to).total_cmp(&gap(b, to)).then(a.cmp(&b)))
        };
        let mut pressed = self.npcs.iter().map(|n| n.sprite).filter(|&g| {
            g != si && self.side_of(scene, g) == self.side_of(scene, si) && gap(g, si) < 500.0 && enemies(g).count() > 1
        });
        let comrade = nearest(si, &mut pressed)?;
        let enemy = nearest(si, &mut enemies(comrade))?;
        (nearest(enemy, &mut around(h)) == Some(si)).then_some(enemy)
    }

    /// Strike of the swordfight decision. The turns are the stance's ([`crate::actions::stance`]).
    fn melee(&mut self, scene: &mut Scene, i: usize, foe: &Melee, strikes: &[usize]) {
        let (h, si) = (foe.h, self.npcs[i].sprite);
        // A man reeling or on the ground is not struck (`0x43e842..`, orders 0x66, 0x68..0x6e) [bin].
        if scene.struck_or_floored(h) {
            return;
        }
        // The roll precedes counter decay (0x485279).
        if self.next_rand() % 100 < foe.skill.max(50)
            && let Some(k) = self.pick_strike(scene, i, foe, strikes)
            && scene.npc_strike(si, h, k)
        {
            // `0x43e8f5..0x43e900` [bin]: only at a player character.
            if scene.actions.heroes.contains_key(&h) {
                scene.strike_flash.insert(si, scene.actions.now);
            }
            self.npcs[i].next_act = AFTER_STRIKE;
        }
    }

    /// Normal strike chooser (0x485240). Every wide slot needs two effective hits,
    /// even when a drunk soldier bypasses the skill gate on slots 7/8 (0x4854d4).
    fn pick_strike(&mut self, scene: &Scene, i: usize, foe: &Melee, strikes: &[usize]) -> Option<usize> {
        let si = self.npcs[i].sprite;
        let ap = scene.sword_of(si)?;
        let me = self.pos(scene, i);
        let fatigue = self.strike_fatigue.entry(si).or_insert([0; 9]);
        for f in fatigue.iter_mut() {
            *f = f.saturating_sub(10); // `0x485332..0x485357`
        }
        let skill = scene.strike_skill(si);
        let expected = |slot: usize, target: usize| -> i32 {
            let Some(st) = ap.strikes.get(slot) else { return 1 };
            let health = scene.actions.heroes.get(&target).map(|x| x.health)
                .or_else(|| scene.actions.npcs.get(&target).map(|x| x.health))
                .unwrap_or(100).max(0) as u16;
            let raw = i32::from(crate::actions::sword::strike_damage(ap, slot, skill).min(health));
            let Some(vp) = scene.sword_of(target) else { return raw + i32::from(st.ko) };
            let tp = scene.feet_of(target);
            let from = dir_from_vector(me.0 - tp.0, me.1 - tp.1);
            let parry = vp.parry_chance(from, facing(&scene.sprites[target]), ap.side(slot), false);
            let left = |v: i32, percent: u16| v * i32::from(100 - percent.min(100)) / 100;
            // `0x482355..0x48235a`: the damage that gets through also replaces the knock-out part.
            match left(raw, parry) {
                0 => raw + left(i32::from(st.ko), vp.ko_resist),
                through => 2 * through,
            }
        };
        let facing_foe = scene.facing_to(si, foe.h);
        let mut best = None;
        let mut top = 0;
        for &k in strikes {
            if k >= 9 || !foe.permits(k) {
                continue;
            }
            // A friend in the way rules the strike out, unless he is drunk (`0x482fd0`).
            if foe.drunk == 0 && scene.strike_hits_friend(si, k, foe.h, facing_foe) {
                continue;
            }
            let mut sum = 0;
            let mut hits = 0;
            for (hi, _) in scene.strike_victims(si, k, foe.h, facing_foe) {
                let value = expected(k, hi);
                if value > 0 {
                    hits += 1;
                    sum += value + 30;
                }
            }
            if hits == 0 || k >= 5 && hits == 1 {
                continue;
            }
            // 0x485496..0x4854df: the multiplier at 0x677480 is exactly 3.0.
            // Strict signed comparison against zero, then the previous winner. No tie roll.
            let score = if k >= 7 && foe.drunk > 0 { sum + 500 } else { sum - 3 * i32::from(fatigue[k]) };
            if score > top {
                top = score;
                best = Some(k);
            }
        }
        let chosen = best?;
        fatigue[chosen] = fatigue[chosen].wrapping_add(50);
        Some(chosen)
    }

    fn at_body(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.halt(scene, i);
        let Npc { sprite: si, body, last_seen, .. } = self.npcs[i];
        let Some(b) = body else {
            self.start_seek_search(scene, i, last_seen, BODY_SEARCH_RADIUS, tick);
            return;
        };
        let bp = scene.feet_of(b);
        if dist(self.pos(scene, i), bp) > CONTACT {
            self.resume(scene, i);
            return;
        }
        self.face_point(scene, i, bp);
        let wake = knocked_out(scene, b) && scene.actions.npcs.get(&b).is_some_and(|n| !n.tied);
        if !wake {
            self.examined.insert((i, b));
        }
        self.set(i, SEEKING, if wake { AWAKENING_SLEEPER } else { LOOKING_DEAD_BODY }, tick + 50);
        // Arrival at a body (`FUN_00424d50` `0x42759c..0x42766b` dead, `0x427670..0x42774f` out cold): a dead body only
        // turns the guard to it and sets the 50-tick timer (`FUN_00416710(0x32)`), no animation; a sleeper also
        // posts element 0x4b to himself (`0x427704`), the wake anim 189 [bin]. The kneel 158..160 is not played.
        if wake {
            scene.npc_kneel(si, b, true);
        }
    }

    /// Runs away from the event point ([`flee`]).
    fn flee(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.flee_from(scene, i, Some(self.npcs[i].last_seen), flee::RUNS, tick);
    }

    /// `FUN_0044a760`: he runs to body `b`, or to a man in a net to free him (`FUN_0044a830`) [bin].
    fn go_to_body(&mut self, scene: &mut Scene, i: usize, b: usize, tick: u64) {
        let at = scene.feet_of(b);
        self.release_seek_sprite(self.npcs[i].sprite);
        let n = &mut self.npcs[i];
        (n.body, n.last_seen, n.head) = (Some(b), at, 0.0);
        if scene.net_of(b).is_some() {
            self.set(i, SEEKING, SEEKING_NET, u64::MAX);
            self.go(scene, i, at, true);
            return;
        }
        self.set(i, SEEKING, SEEKING_BODY, u64::MAX);
        if !self.go(scene, i, at, true) {
            if dist(self.pos(scene, i), at) <= CONTACT {
                self.at_body(scene, i, tick);
            } else {
                self.body_alarm(scene, i, tick);
            }
        }
    }

    /// `FUN_0044cf00`: on to the next body on his list that still lies there (`FUN_004860b0`) [bin].
    fn next_body(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        while !self.npcs[i].bodies.is_empty() {
            let b = self.npcs[i].bodies.remove(0);
            let lies = !scene.sprites[b].hidden
                && (scene.net_of(b).is_some()
                    || scene.actions.npcs.get(&b).is_some_and(|n| n.down() && n.carried_by.is_none()));
            if lies {
                self.go_to_body(scene, i, b, tick);
                return true;
            }
        }
        false
    }

    /// The body cannot be reached (`0x42cdd4`): the next one, else a search [bin].
    fn body_alarm(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let at = self.npcs[i].last_seen;
        self.npcs[i].body = None;
        self.turn_to(scene, i, at);
        self.events.push(AiEvent::Alert { npc: i, pos: at });
        self.start_body_search(scene, i, at, tick);
    }

    /// `EVENT-SEES-BEGGAR` (`0x1f`, `FUN_00488f60` kind 5 `0x489411`: `(tick + id) & 7 == 0`): a searching guard
    /// queues the beggars he sees (`0x485990`, `0x48c700`) [bin].
    fn perceive_beggars(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let key = (tick as u16).wrapping_add(self.actor_id(scene, i));
        let n = &self.npcs[i];
        if key & 7 == 0 && n.main == SEEKING && self.seek_queue.contains_key(&n.sprite) {
            self.scan_visible_beggars(scene, i);
        }
    }

    fn scan_visible_beggars(&mut self, scene: &Scene, i: usize) {
        let si = self.npcs[i].sprite;
        if self.npcs[i].role != Role::Guard || scene.soldier_intel(si) < SEEK_INTEL_BEGGAR_MIN {
            return;
        }
        // `FUN_00485990`: a hero in the beggar disguise (posture 0x14) counts too [bin].
        let disguised = scene.heroes().into_iter().filter(|&h| scene.is_disguised(h));
        let beggars: Vec<usize> = scene.world.beggars.beggars.iter().map(|b| b.sprite).chain(disguised).collect();
        for bs in beggars {
            self.register_beggar(scene, i, bs);
        }
    }

    /// Queues beggar `bs` on searcher `i` when he sees him (`FUN_0048c700(_, bs, 5)`, sight-gated by the
    /// list-5 meter).
    fn register_beggar(&mut self, scene: &Scene, i: usize, bs: usize) {
        let si = self.npcs[i].sprite;
        if !scene.sprites[bs].hidden
            && !scene.npc_disabled(bs)
            && !self.npcs[i].known.contains(&bs)
            && !self.seek_beggars.get(&si).is_some_and(|q| q.contains(&bs))
            && self.visibility(scene, i, bs) > 0.0
        {
            self.npcs[i].known.push(bs);
            self.seek_beggars.entry(si).or_default().push_back(bs);
        }
    }

    /// `FUN_0048c620(pc)`, called when 246 ends (`0x49aa51`) [bin]: every soldier with intel >= 30 in a search state
    /// `0x49..=0x51` gets the new beggar on his list 5 at once, without waiting for his 4-tick beggar scan.
    /// `step_disguise` runs after the AI in `Scene::step`, so a disguise held since the previous tick is new.
    fn register_new_disguises(&mut self, scene: &Scene, tick: u64) {
        let fresh: Vec<usize> = scene
            .actions
            .disguise
            .heroes
            .iter()
            .filter(|(_, d)| d.phase == crate::actions::disguise::DisguisePhase::Held && d.since + 1 == tick)
            .map(|(&h, _)| h)
            .collect();
        for h in fresh {
            for i in 0..self.npcs.len() {
                let n = &self.npcs[i];
                if n.role == Role::Guard
                    && n.main == SEEKING
                    && (SEEKPOINT..=SEEKPOINT_IDENTIFYING_BEGGAR_2).contains(&n.sub)
                    && scene.soldier_intel(n.sprite) >= SEEK_INTEL_BEGGAR_MIN
                {
                    self.register_beggar(scene, i, h);
                }
            }
        }
    }

    // --- searches

    /// Search around a body (`0x43ccc0` → `FUN_0043a220`) [bin]: a soldier without the quick search reports to an
    /// officer (`FUN_0043c960`), an officer calls the soldiers around him (`FUN_0043b1b0`); if that fails, or for
    /// a knight, he searches himself.
    fn start_body_search(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        // `0x4277ba`, `0x42784b`: another body comes first.
        if self.next_body(scene, i, tick) {
            return;
        }
        self.keep_report(i);
        let si = self.npcs[i].sprite;
        let rank = scene.soldier_ai_role(si);
        // `0x43ce02`: a man sent by an officer always reports.
        let quick = rank == 0
            && scene.soldier_quick_skill(si) >= SEEK_QUICK_SKILL_MIN
            && self.officer_waiting_for(i).is_none();
        if !quick && self.npcs[i].role == Role::Guard {
            let me = self.pos(scene, i);
            let reported = match rank {
                0 => self.report_to_officer(scene, i, at, radio::REPORT_BODY, None, tick),
                1 => self.officer_call_group(scene, i, me, radio::REPORT_BODY, None, tick),
                _ => false,
            };
            if reported {
                return;
            }
        }
        let flags = if quick { SEEK_FLAG_QUICK_DEFAULT } else { SEEK_FLAG_DEFAULT };
        self.start_seek_search_with_flags(scene, i, at, scene.soldier_search_radius(si), flags, tick);
    }

    fn missing_comrade(&self, scene: &Scene, i: usize) -> Option<usize> {
        let n = &self.npcs[i];
        let posted_there = |&j: &usize| dist(self.npcs[j].home.0, n.last_seen) <= 4.0;
        let gone = |&j: &usize| {
            let s = self.npcs[j].sprite;
            self.carried_or_gone(scene, j) || scene.npc_disabled(s) || scene.sprites[s].hidden
        };
        let squad = || n.squad.iter().copied();
        let known = n.known.iter().rev().filter_map(|&s| self.npc_of(s)).filter(|j| n.squad.contains(j));
        known.chain(squad()).find(posted_there).or_else(|| squad().find(gone))
    }

    /// `FUN_0043cec0` (after `SEEKING-CHARLY-WATCHING` 0x81, or an officer who missed his man) [bin]: report kind 3 from the guard's own spot, with the missing man's
    /// route; else he searches around himself, radius 400 (200 with profile `+0x5c & 0x10`).
    fn missing_comrade_search(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        let me = self.pos(scene, i);
        // The man of his `CheckFor` (`+0x1fc` → `+0x2a4`, `0x43cf55..0x43cf62`), and the time (`+0x2a8`, `0x43cf72`).
        let missing = self.npcs[i].charly.npc.or_else(|| self.missing_comrade(scene, i));
        self.npcs[i].alarmed_at = Some(tick);
        self.keep_report(i);
        let reported = self.npcs[i].role == Role::Guard
            && match scene.soldier_ai_role(si) {
                0 => self.report_to_officer(scene, i, me, radio::REPORT_MISSING, missing, tick),
                1 => self.officer_call_group(scene, i, me, radio::REPORT_MISSING, missing, tick),
                _ => false,
            };
        if !reported {
            let radius = scene.soldier_search_radius(si) * 4.0 / 3.0;
            let flags = radio::GROUP_MISSING_FLAG | SEEK_FLAG_LOOK_DIRECTED;
            self.start_seek_search_with_flags(scene, i, me, radius, flags, tick);
        }
    }

    /// Lost enemy (`FUN_0042c9c0`, `FUN_004303e0`): a hero is searched for the way he faced [bin].
    fn start_lost_enemy_search(&mut self, scene: &mut Scene, i: usize, at: Vec2, pref: Option<u8>, tick: u64) {
        let flags = if pref.is_some() { SEEK_FLAG_LOST_ENEMY } else { SEEK_FLAG_DEFAULT };
        self.start_seek_search_dir(scene, i, at, BODY_SEARCH_RADIUS, flags, pref, tick);
    }

    /// [`Self::start_seek_search_dir`] with the default flags.
    pub fn start_seek_search(&mut self, scene: &mut Scene, i: usize, at: Vec2, radius: f32, tick: u64) {
        self.start_seek_search_with_flags(scene, i, at, radius, SEEK_FLAG_DEFAULT, tick);
    }

    /// [`Self::start_seek_search_dir`] without a direction.
    pub fn start_seek_search_with_flags(
        &mut self,
        scene: &mut Scene,
        i: usize,
        at: Vec2,
        radius: f32,
        flags: u16,
        tick: u64,
    ) {
        self.start_seek_search_dir(scene, i, at, radius, flags, None, tick);
    }

    /// Plans and begins a search of the level's seek points around `at` (`FUN_0043a220` → `0x43d0c0` →
    /// `FUN_0043d530`), `pref` = the preferred direction (`None` = 666) [bin]. No time limit.
    #[allow(clippy::too_many_arguments)]
    pub fn start_seek_search_dir(
        &mut self,
        scene: &mut Scene,
        i: usize,
        at: Vec2,
        radius: f32,
        mut flags: u16,
        pref: Option<u8>,
        tick: u64,
    ) {
        let si = self.npcs[i].sprite;
        self.release_seek_sprite(si);
        // Soldiers on the heroes' side never search (side 0) [bin].
        if self.npcs[i].role == Role::Friendly {
            self.resume(scene, i);
            return;
        }
        self.attention.insert(i, attention::SEARCH); // `0x43a2bc`
        if self.next_body(scene, i, tick) {
            return; // `0x43a2c2`
        }
        if scene.soldier_intel(si) >= SEEK_INTEL_BEGGAR_MIN {
            // `0x43a2cf..0x43a391`: he inspects the beggars he meets.
            self.npcs[i].known.retain(|&s| !scene.world.beggars.is_beggar(s) || scene.is_down(s));
        }
        let origin_layer = self.place_layer(scene, i, at);
        let mut in_radius = 1u32;
        let mut candidates: Vec<(f32, usize)> = Vec::new();
        // Radius 0 visits no seek point (`0x43a3f0`) [bin].
        for (k, sp) in self.seek_points.iter().enumerate().filter(|_| radius > 0.0) {
            let (dx, dy) = (sp.pos.0 - at.0, sp.pos.1 - at.1);
            let score = dx * dx + dy * dy + f32::from(sp.layer.abs_diff(origin_layer)) * 100.0;
            if score < radius * radius {
                in_radius += 1;
            }
            if score < SEEK_CANDIDATE_SCORE {
                candidates.push((score, k));
            }
        }
        // Stable: equal scores keep the level order (`0x43a774` stops on `<=`).
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        if candidates.first().is_some_and(|&(_, k)| self.seek_points[k].availability(tick) < SEEK_QUICK_MIN_AVAIL) {
            flags &= !SEEK_FLAG_QUICK; // `0x43a7ff..0x43a829`
        }
        // Other alerted soldiers near him (`0x43a82b..0x43a9c0`, `human+0x658 > 0`: `WONDERING` except `0x3a`,
        // `SEEKING`, `ATTACKING`, `MENACING`, `FLEEING`) [bin].
        let me = self.pos(scene, i);
        let mut factor = 1.0f32;
        for n in &self.npcs {
            if n.sprite != si
                && n.role == Role::Guard
                && Self::alert_level(n) > 0
                && !scene.is_down(n.sprite)
                && !scene.sprites[n.sprite].hidden
                && dist(scene.feet_of(n.sprite), me) < SEEK_CROWD_RADIUS
            {
                factor *= SEEK_CROWD_FACTOR;
                // `0x43a971..0x43a98f`: only one quick search at a time.
                if (0x49..=0x51).contains(&n.sub)
                    && self.seek_flags.get(&n.sprite).is_some_and(|&f| f & SEEK_FLAG_QUICK != 0)
                {
                    flags &= !SEEK_FLAG_QUICK;
                }
            }
        }
        let mut target = (in_radius as f32 * factor) as u32;
        if flags & SEEK_FLAG_QUICK != 0 {
            // `0x43a9c7..0x43aa03`: `FUN_00416800(0, floor(t · 0.1), t)`; `0x416740` returns 50.
            let lo = (target as f32 * SEEK_QUICK_MIN_RATIO) as u32;
            target = lo + 50 * target.saturating_sub(lo) / 100;
        }
        // Nearest first, each with its availability as chance, at a random place of the list
        // (`0x43aa34..0x43ab60`).
        let mut picked: Vec<usize> = Vec::new();
        let mut total = 0.0f32;
        for (_, k) in candidates {
            if total >= target as f32 {
                break;
            }
            let avail = self.seek_points[k].availability(tick);
            if u32::from(self.next_rand()) % 100 < u32::from(avail) {
                let slot = usize::from(self.next_rand()) % (picked.len() + 1);
                picked.insert(slot, k);
                total += f32::from(avail) * 0.01;
            }
        }
        // Cheapest insertion (`0x43d0c0`): 100 per layer up when appended, 200 per layer change in between;
        // appending wins ties.
        let mut route: Vec<usize> = Vec::with_capacity(picked.len());
        for k in picked {
            let (p, l) = (self.seek_points[k].pos, self.seek_points[k].layer);
            let mut slot = route.len();
            if let Some(&last) = route.last() {
                let last = &self.seek_points[last];
                let mut best = dist(p, last.pos) + ((i32::from(l) - i32::from(last.layer)) * 100) as f32;
                let (mut prev_pos, mut prev_layer) = (at, origin_layer);
                for (j, &q) in route.iter().enumerate() {
                    let (qp, ql) = (self.seek_points[q].pos, self.seek_points[q].layer);
                    let mut cost = dist(prev_pos, p) + dist(p, qp) - dist(prev_pos, qp);
                    if l != prev_layer {
                        cost += 200.0;
                    }
                    if l != ql {
                        cost += 200.0;
                    }
                    if cost < best {
                        (best, slot) = (cost, j);
                    }
                    (prev_pos, prev_layer) = (qp, ql);
                }
            }
            route.insert(slot, k);
        }
        // The nearest point ahead, else to the side, of the preferred direction; the `% 15` is the original's.
        if let Some(pref) = pref {
            let (mut ahead, mut side): (Option<(f32, usize)>, Option<(f32, usize)>) = (None, None);
            for (k, sp) in self.seek_points.iter().enumerate() {
                let (dx, dy) = (sp.pos.0 - at.0, sp.pos.1 - at.1);
                let score = dx * dx + dy * dy;
                if sp.layer != origin_layer || score >= SEEK_DIR_SCORE {
                    continue;
                }
                let slot = match (i32::from(dir_from_vector(dx, dy)) - i32::from(pref & 15) + 16) % 15 {
                    0 | 1 => &mut ahead,
                    2 | 14 => &mut side,
                    _ => continue,
                };
                if slot.is_none_or(|b| score < b.0) {
                    *slot = Some((score, k));
                }
            }
            route.extend(ahead.or(side).map(|(_, k)| k).filter(|k| !route.contains(k)));
        }
        let look = |dirs: &[u8]| SeekStep {
            pos: at,
            layer: origin_layer,
            dirs: dirs.iter().copied().collect(),
            point: None,
            active: false,
            house: None,
        };
        let stop = |k: usize| {
            let sp = &self.seek_points[k];
            SeekStep { pos: sp.pos, layer: sp.layer, point: Some(k), ..look(&sp.dirs) }
        };
        let mut queue: VecDeque<SeekStep> = route.into_iter().map(stop).collect();
        if flags & SEEK_FLAG_LOOK_DIRECTED != 0 {
            let step = match pref {
                Some(d) => Some(d)
                    .filter(|_| flags & SEEK_FLAG_DOOR != 0)
                    .and_then(|d| self.house_search_step(scene, i, at, origin_layer, d))
                    .unwrap_or_else(|| look(&[d & 15])),
                None => look(SEEK_FALLBACK_DIRS[usize::from(self.next_rand() & 3)]),
            };
            queue.push_back(step);
        }
        if flags & SEEK_FLAG_LOOK_ORIGIN != 0 || queue.is_empty() {
            queue.push_back(look(SEEK_FALLBACK_DIRS[usize::from(self.next_rand() & 3)]));
        }
        self.seek_queue.insert(si, queue);
        self.seek_flags.insert(si, flags);
        if self.perception {
            self.scan_visible_beggars(scene, i);
        }
        self.advance_seek(scene, i, tick);
    }

    /// Layer of a searched place (`FUN_0043a220` gets it with the position) [bin]. Remembered places have none
    /// here; where walk areas overlap, the hero he looks for, then somebody standing there, then the topmost layer
    /// decides [eng].
    pub(super) fn place_layer(&self, scene: &Scene, i: usize, at: Vec2) -> u16 {
        let own = layer_of(&scene.sprites[self.npcs[i].sprite]).unwrap_or(0);
        let Some(nav) = scene.nav.as_ref() else { return own };
        let layers: Vec<u16> = nav.areas_at(at).into_iter().map(|a| nav.areas[a].layer).collect();
        let Some(&top) = layers.iter().max() else {
            return nav.resolve(at, Some(own), 48).map_or(own, |(a, _)| nav.areas[a].layer);
        };
        if layers.iter().all(|&l| l == top) {
            return top;
        }
        let there = (0..scene.sprites.len())
            .filter(|&s| scene.sprites[s].motion.is_some() && dist(scene.feet_of(s), at) <= 4.0);
        let mut seen = self.npcs[i].target.into_iter().chain(there).filter_map(|s| layer_of(&scene.sprites[s]));
        seen.find(|l| layers.contains(l)).unwrap_or(top)
    }

    /// Does an allied soldier see the enemy soldier on `sprite`, still a grey silhouette to the player
    /// (`0x488b80`)? Sight alone counts, and a script may hold the observer [bin].
    pub fn ally_sees(&self, scene: &Scene, sprite: usize) -> bool {
        self.perception
            && self.npc_of(sprite).is_some_and(|t| self.npcs[t].role == Role::Guard)
            && self.npcs.iter().enumerate().any(|(i, n)| {
                n.role == Role::Friendly
                    && !scene.sprites[n.sprite].hidden
                    && !scene.is_down(n.sprite)
                    && !scene.npc_disabled(n.sprite)
                    && self.visibility(scene, i, sprite) > 0.0
            })
    }

    fn seek_step(&mut self, si: usize) -> Option<&mut SeekStep> {
        self.seek_queue.get_mut(&si)?.front_mut()
    }

    /// Drops the stop `si` deals with and frees its level point (`+0x39`).
    fn finish_seek_step(&mut self, si: usize) {
        if let Some(q) = self.seek_queue.get_mut(&si)
            && let Some(done) = q.pop_front_if(|s| s.active)
            && let Some(sp) = done.point.and_then(|k| self.seek_points.get_mut(k))
        {
            sp.taken = false;
        }
    }

    fn release_seek_sprite(&mut self, si: usize) {
        self.finish_seek_step(si);
        self.seek_flags.remove(&si);
        self.seek_beggars.remove(&si);
        self.seek_queue.remove(&si);
    }

    /// He faces `beggar` and looks at him for a while (`0x4280cb`), bent over unless it is a disguised hero, who
    /// gets element 0x1d instead (`0x428098`) [bin].
    fn begin_identify(&mut self, scene: &mut Scene, i: usize, beggar: usize, tick: u64) {
        self.turn_to(scene, i, scene.feet_of(beggar));
        if !scene.is_disguised(beggar) {
            _ = scene.npc_stoop(self.npcs[i].sprite, true);
        }
        self.set(i, SEEKING, SEEKPOINT_IDENTIFYING_BEGGAR_1, tick + identify_ticks(scene, beggar));
    }

    /// Next stop of a search (`FUN_0043d530`) [bin]: first the queued beggars (`0x43d593..0x43d6ae`), then the next
    /// point nobody holds, with its availability as chance. A stop without a path is skipped
    /// (`EVENT-COULDNT-REACHPOINT`, `0x42cdc8`).
    fn advance_seek(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        self.attention.insert(i, attention::SEARCH); // `0x43d54b`
        let run = self.seek_flags.get(&si).is_none_or(|f| f & SEEK_FLAG_WALK == 0);
        self.finish_seek_step(si);
        while let Some(beggar) = self.seek_beggars.get_mut(&si).and_then(VecDeque::pop_front) {
            if scene.sprites.get(beggar).is_none_or(|s| s.hidden) || scene.npc_disabled(beggar) {
                continue;
            }
            let bp = scene.feet_of(beggar);
            let n = &mut self.npcs[i];
            (n.body, n.last_seen, n.head) = (Some(beggar), bp, 0.0);
            if dist(self.pos(scene, i), bp) <= 50.0 {
                self.begin_identify(scene, i, beggar, tick);
                return;
            }
            if self.go_to(scene, i, bp, layer_of(&scene.sprites[beggar]), false) {
                self.set(i, SEEKING, SEEKPOINT_APPROACHING_BEGGAR, u64::MAX);
                return;
            }
            self.npcs[i].body = None;
        }
        while let Some(&mut SeekStep { pos, layer, point, house, .. }) = self.seek_step(si) {
            if let Some(k) = point {
                let avail = u32::from(self.seek_points[k].availability(tick));
                if self.seek_points[k].taken || u32::from(self.next_rand()) % 100 >= avail {
                    self.seek_queue.get_mut(&si).unwrap().pop_front();
                    continue;
                }
                self.seek_points[k].visit(tick);
                self.seek_points[k].taken = true;
            }
            self.seek_step(si).unwrap().active = true;
            (self.npcs[i].last_seen, self.npcs[i].head) = (pos, 0.0);
            let indoors = scene.sprites[si].motion.as_deref().filter(|m| m.climb.inside).and_then(|m| m.area);
            if indoors == house && dist(self.pos(scene, i), pos) <= 16.0 {
                self.arrive_at_seek(scene, i, tick);
                return;
            }
            if self.go_into(scene, i, pos, Some(layer), house, run) {
                self.set(i, SEEKING, SEEKPOINT, u64::MAX);
                return;
            }
            self.finish_seek_step(si);
        }
        let flags = self.seek_flags.get(&si).copied().unwrap_or(0);
        self.release_seek_sprite(si);
        let n = &mut self.npcs[i];
        (n.head, n.tracking, n.target) = (0.0, false, None);
        if flags & SEEK_FLAG_QUIET == 0 || !self.return_to_officer(scene, i, tick) {
            self.resume(scene, i);
        }
        // `0x43d6cc`: not while a report of kind > 1 is on his mind.
        let reported = self.patrols.groups.get(&i).is_some_and(|g| g.reported);
        if flags & (SEEK_FLAG_QUICK | SEEK_FLAG_QUIET) == 0 && !reported {
            self.events.push(AiEvent::SearchNothingFound { npc: si });
        }
    }

    /// Arrival at a seek point (`0x427bb0..0x427c61`): the looks back to where he came from are dropped, the others
    /// shuffled [bin].
    fn arrive_at_seek(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        let facing = facing(&scene.sprites[si]);
        let dirs = self.seek_step(si).map(|s| std::mem::take(&mut s.dirs)).unwrap_or_default();
        let mut left: VecDeque<u8> = VecDeque::new();
        for d in dirs {
            if !matches!((d.wrapping_sub(facing) ^ 8) & 15, 0 | 1 | 15) {
                let k = if left.is_empty() { 0 } else { self.next_rand() as usize % left.len() };
                left.insert(k, d);
            }
        }
        if let Some(step) = self.seek_step(si) {
            step.dirs = left;
        }
        self.begin_seek_look(scene, i, tick);
    }

    /// Faces the next look direction of the stop (`0x427c61`, `0x427d04`), or goes on to the next stop [bin].
    fn begin_seek_look(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        if let Some(dir) = self.seek_step(self.npcs[i].sprite).and_then(|step| step.dirs.pop_front()) {
            self.halt(scene, i);
            self.face(scene, i, dir);
            self.npcs[i].head = 0.0;
            self.set(i, SEEKING, SEEKPOINT_WATCHING, tick + SEEK_LOOK_TICKS);
        } else {
            self.advance_seek(scene, i, tick);
        }
    }

    /// The NPC on `sprite` stops and faces `target` for a scroll hand-over (`FUN_0048be40` elements `0x7f` +
    /// `0x1b`).
    pub fn halt_and_face(&mut self, scene: &mut Scene, sprite: usize, target: Vec2) {
        let Some(i) = self.npc_of(sprite) else { return };
        if self.npcs[i].main < ATTACKING && !self.npcs[i].locked && !scene.npc_disabled(sprite) {
            scene.npc_cancel_glance(sprite);
            self.turn_to(scene, i, target);
        }
    }

    // --- routes

    fn resume(&mut self, scene: &mut Scene, i: usize) {
        if self.npcs[i].napping() {
            self.halt(scene, i);
        }
        let si = self.npcs[i].sprite;
        self.script_hold.remove(&si);
        self.release_seek_sprite(si);
        self.attention.remove(&i); // `0x4356d4`
        self.notify_state(i, DEFAULT);
        let n = &mut self.npcs[i];
        (n.main, n.head, n.tracking, n.target, n.goal, n.until, n.body, n.body_meter) =
            (DEFAULT, 0.0, false, None, None, 0, None, 0.0);
        n.weapon_wanted = n.attentive;
        n.prog.clear();
        if !self.patrol_duty(scene, i) {
            self.go_to_post(scene, i);
        }
    }

    /// To his own route or post (the rest of `FUN_00411a00`).
    fn go_to_post(&mut self, scene: &mut Scene, i: usize) {
        let here = self.pos(scene, i);
        let n = &self.npcs[i];
        if let (false, Some(path)) = (n.posted, n.path) {
            let c = self.reentry(path, here, Some(n.cursor));
            let n = &mut self.npcs[i];
            (n.sub, n.cursor) = (GOTOROUTE, c);
            return;
        }
        let n = &mut self.npcs[i];
        n.sub = GOTOROUTE;
        n.posted = true;
        let (home, dir) = n.home;
        let indoors = inside(&scene.sprites[n.sprite]);
        if (indoors || dist(self.pos(scene, i), home) > 4.0) && self.go(scene, i, home, false) {
            return;
        }
        self.halt(scene, i);
        // GOTOPOST REACHPOINT: turn to the post's facing a sector a tick (`0x410e42` → `FUN_00412f40`), on post at
        // the turn's DONE (`0x410e57`) [bin].
        if scene.npc_turn(self.npcs[i].sprite, dir) {
            (self.npcs[i].sub, self.npcs[i].until) = (GOTOPOST_TURN, u64::MAX);
            return;
        }
        self.face(scene, i, dir);
        self.on_post(scene, i);
    }

    /// GOTOPOST-TURN DONE (`0x410e57..0x410ea4`): the post's pose (`+0x16f` / `+0x170`), then ONPOST.
    fn on_post(&mut self, scene: &mut Scene, i: usize) {
        let Npc { sprite, actor, home: (home, _), .. } = self.npcs[i];
        if !inside(&scene.sprites[sprite])
            && dist(self.pos(scene, i), home) <= 4.0
            && let Some(action) = scene.actors.get(actor).map(|a| a.action)
        {
            scene.npc_take_pose(sprite, action);
        }
        (self.npcs[i].sub, self.npcs[i].until) = (ONPOST, u64::MAX);
    }

    fn head_to_waypoint(&mut self, scene: &mut Scene, i: usize) {
        let Npc { posted, path, cursor, running, .. } = self.npcs[i];
        if posted {
            self.resume(scene, i);
            return;
        }
        let Some(path) = path else { return };
        let Some(pos) = self.rails[path].get(cursor.index).map(|wp| wp.pos) else { return };
        if self.go(scene, i, pos, running) {
            self.npcs[i].fails = 0;
            return;
        }
        // An unreachable waypoint counts as reached (`EVENT-COULDNT-REACHPOINT`); after two rounds of failures he
        // stands guard.
        let here = self.pos(scene, i);
        let n = &mut self.npcs[i];
        n.fails += 1;
        if n.fails as usize > self.rails[path].len() * 2 {
            n.posted = true;
            n.home.0 = here;
        } else {
            n.goal = Some(pos);
        }
    }

    fn at_waypoint(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Npc { sprite, path, cursor: Cursor { index: wp, forward, .. }, .. } = self.npcs[i];
        let Some(path) = path else { return };
        if self.npcs[i].sub == GOTOROUTE {
            self.regroup(scene, i); // `0x410ef5`
        }
        if let Program::Script(_) = self.rails[path][wp].program {
            self.events.push(AiEvent::ReachPoint { sprite, path, wp });
        }
        let roll = self.roll();
        let mut prog: VecDeque<Cmd> = self.rails[path][wp].pick(forward, roll).into_iter().flatten().copied().collect();
        if self.rails[path].len() == 1 {
            prog.push_back(Cmd::Wait(100)); // a one-point path is a post (`FUN_00410de0`)
        }
        let n = &mut self.npcs[i];
        (n.prog, n.advance, n.sub) = (prog, 1, ENROUTE);
        self.run_program(scene, i, tick);
    }

    /// Runs waypoint commands until one waits (`FUN_00410010`), then moves on.
    fn run_program(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        while let Some(c) = self.npcs[i].prog.pop_front() {
            let here = self.pos(scene, i);
            let n = &mut self.npcs[i];
            let (s, until) = match c {
                Cmd::Wait(t) | Cmd::Bend(t) => (ONPOST, tick + u64::from(t)),
                // Op 3 (`0x4102fe`): (DEFAULT, INMACRO-WAITING-FOR-DONE), then `FUN_00412f70(dir, 0)`; the program
                // goes on at the turn's DONE [bin]. Already facing that way, or no turn anim: at once.
                Cmd::Face(d) => {
                    let si = n.sprite;
                    if !scene.npc_turn(si, d as u8) {
                        self.face(scene, i, d as u8);
                        continue;
                    }
                    (ONPOST, tick)
                }
                Cmd::CheckFor(id, ticks) => match self.check_for(scene, i, id, ticks, None, tick) {
                    Some(wait) => wait,
                    None => continue,
                },
                Cmd::CheckForSync(id, ticks, wp) => match self.check_for(scene, i, id, ticks, Some(wp), tick) {
                    Some(wait) => wait,
                    None => continue,
                },
                // Ops 0xb / 0xc (`0x4103c9`, `0x41040f`): the look `FUN_0043d890` mode 0 / 1 (element 0x87 /
                // 0x88, anim 203 / 202), then (DEFAULT, INMACRO-WAITING-FOR-DONE): the program goes on at
                // its DONE [bin]. Without the anim, the old 25-tick look.
                Cmd::LookLeft | Cmd::LookRight => {
                    let left = c == Cmd::LookLeft;
                    let (sprite, alert) = (n.sprite, n.main >= SEEKING);
                    n.head = if left { -LOOK_SIDE } else { LOOK_SIDE };
                    let until = if scene.npc_glance(sprite, left, alert) { 0 } else { tick + 25 };
                    (ONPOST_LOOKING_SIDEWARDS, until)
                }
                Cmd::Post => {
                    (n.posted, n.home, n.goal) = (true, (here, facing(&scene.sprites[n.sprite])), None);
                    n.prog.clear();
                    (ONPOST, u64::MAX)
                }
                Cmd::Skip => {
                    n.advance = 2;
                    break;
                }
                Cmd::Goto(w) => {
                    n.cursor.goto(usize::from(w));
                    n.advance = 0;
                    break;
                }
                Cmd::SetPath(p) if self.rails.get(usize::from(p)).is_some_and(|r| !r.is_empty()) => {
                    let p = usize::from(p);
                    let cursor = self.reentry(p, here, None);
                    let n = &mut self.npcs[i];
                    (n.path, n.cursor, n.advance) = (Some(p), cursor, 0);
                    break;
                }
                Cmd::End(_) => break,
                _ => {
                    match c {
                        Cmd::Reverse => n.cursor.forward = !n.cursor.forward,
                        Cmd::Run => n.running = true,
                        Cmd::Walk => n.running = false,
                        Cmd::SetPath(_) => {}
                        _ => self.patrol_command(scene, i, c),
                    }
                    continue;
                }
            };
            self.set(i, DEFAULT, s, until);
            return;
        }
        let n = &mut self.npcs[i];
        if n.posted {
            return;
        }
        let Some(path) = n.path else { return };
        let len = self.rails[path].len();
        for _ in 0..n.advance {
            n.cursor.advance(len);
        }
        if n.cursor.index >= len {
            n.cursor = Cursor::new(0);
        }
        n.prog.clear();
        (n.main, n.sub, n.goal) = (DEFAULT, ENROUTE, None);
        n.weapon_wanted = n.attentive;
    }

    /// Script `SwitchToAlertPath` (#220, `FUN_0044cae0`): see [`Ai::take_alert_path`].
    pub fn switch_to_alert_path(&mut self, scene: &Scene, sprite: usize) -> bool {
        self.npc_of(sprite).is_some_and(|i| self.take_alert_path(scene, i))
    }

    pub fn patrol_path(&self, sprite: usize) -> Option<usize> {
        self.npcs[self.npc_of(sprite)?].path
    }

    /// Script `SetPatrolPath` (#132): the soldier walks RAIL `path` from its nearest waypoint, as on every return to
    /// duty (`0x418620..0x41888a`) [bin].
    pub fn set_patrol_path(&mut self, scene: &Scene, sprite: usize, path: usize) -> bool {
        let Some(i) = self.npc_of(sprite) else { return false };
        if self.rails.get(path).is_none_or(|r| r.is_empty()) || self.npcs[i].path == Some(path) {
            return false;
        }
        let c = self.reentry(path, self.pos(scene, i), None);
        self.npcs[i].take_path(path, c);
        true
    }

    /// A merry man who left the map (`0x42c04e..0x42c065`) [bin].
    pub fn has_left_map(&self, sprite: usize) -> bool {
        self.npc_of(sprite).is_some_and(|i| (self.npcs[i].main, self.npcs[i].sub) == (NONE, MERRY_MAN_LEAVE_MAP))
    }

    // --- movement

    fn pos(&self, scene: &Scene, i: usize) -> Vec2 {
        let s = &scene.sprites[self.npcs[i].sprite];
        s.motion.as_deref().map_or((s.pos.0 as f32, s.pos.1 as f32), |m| m.pos)
    }

    fn moving(&self, scene: &Scene, i: usize) -> bool {
        scene.sprites[self.npcs[i].sprite].motion.as_deref().is_some_and(|m| m.is_moving())
    }

    fn go(&mut self, scene: &mut Scene, i: usize, to: Vec2, run: bool) -> bool {
        self.go_to(scene, i, to, None, run)
    }

    /// The NPC drawn by `sprite` plans a walk to `to` as on any non-attack errand (tests outside this module).
    #[cfg(test)]
    pub(crate) fn walk_for_test(scene: &mut Scene, sprite: usize, to: Vec2) -> bool {
        let mut ai = std::mem::take(&mut scene.ai);
        let ok = ai.npc_of(sprite).is_some_and(|i| {
            ai.npcs[i].main = DEFAULT;
            ai.go(scene, i, to, false)
        });
        scene.ai = ai;
        ok
    }

    /// [`Self::go`] to a point of `to_layer`, if known.
    fn go_to(&mut self, scene: &mut Scene, i: usize, to: Vec2, to_layer: Option<u16>, run: bool) -> bool {
        self.go_into(scene, i, to, to_layer, None, run)
    }

    /// [`Self::go_to`]; with `house`, `to` lies in that building interior node.
    fn go_into(
        &mut self,
        scene: &mut Scene,
        i: usize,
        to: Vec2,
        to_layer: Option<u16>,
        house: Option<usize>,
        run: bool,
    ) -> bool {
        let si = self.npcs[i].sprite;
        let Some(nav) = scene.nav.as_ref() else { return false };
        let Some(m) = scene.sprites[si].motion.as_deref() else { return false };
        let user = crate::scene::door_user(&scene.actions, self, si);
        let Some(mut path) = plan(nav, m, to, to_layer, house, user) else { return false };
        if self.npcs[i].main != ATTACKING {
            // #224 unpacks its kind bits 0..3 (`0x4ec97a`); the planner keeps a zone only for the walker's element type
            // (`0x4ecb96..0x4ecbd0`): bit 0 PC (0xc), bit 1 soldier (0x14), bit 2 civilian (4) [bin].
            let mask = match scene.actors.get(self.npcs[i].actor).map(|a| a.kind) {
                Some(crate::formats::actors::ActorKind::Pc) => 1,
                Some(crate::formats::actors::ActorKind::Civilian) => 4,
                _ => 2,
            };
            avoid_repulsive_points(nav, &mut path, &scene.repulsive_points, mask);
        }
        self.stagger_drunk_path(nav, &mut path, drunkenness(scene, si), run);
        self.follow(scene, i, path, to, run);
        true
    }

    /// Straight to `to` without pathfinding (element `0x14` with flag `0x2`: off the walk mesh) [bin].
    pub(super) fn go_direct(&mut self, scene: &mut Scene, i: usize, to: Vec2, run: bool) -> bool {
        let Some(m) = scene.sprites[self.npcs[i].sprite].motion.as_deref() else { return false };
        let path = vec![PathPoint { pos: to, area: m.area.unwrap_or(0), layer: m.layer, link: None }];
        self.follow(scene, i, path, to, run)
    }

    /// False if he is already there.
    fn follow(&mut self, scene: &mut Scene, i: usize, path: Vec<PathPoint>, to: Vec2, run: bool) -> bool {
        self.npcs[i].goal = Some(to);
        let si = self.npcs[i].sprite;
        let bowed = scene.npc_bowed(si);
        let s = &mut scene.sprites[si];
        let obj = &s.rhs.objects[s.object];
        let Some(m) = s.motion.as_deref_mut() else { return false };
        if !m.follow(path, run, obj, obj.anim_table()) {
            return false;
        }
        (s.anim, s.anim_hold) = (m.anim, false);
        if bowed {
            scene.npc_straighten(si);
        }
        true
    }

    /// Midpoint stagger of a drunk soldier's path (`0x4a44d0`) [bin]: each pass (30 drunkenness walking, 60
    /// running) tries 3 offsets `(rand & 15) · length · scale · 0.03` on every leg.
    fn stagger_drunk_path(&mut self, nav: &NavMesh, path: &mut Vec<PathPoint>, drunk: u8, run: bool) {
        let scale = f32::from(drunk.max(30)) * if run { 0.003 } else { 0.01 };
        for _ in (0..drunk).step_by(if run { 60 } else { 30 }) {
            if path.len() >= 64 {
                break;
            }
            bend_legs(nav, path, |area, a, b| {
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                if len < 12.0 {
                    return None;
                }
                let mid = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
                (0..3).find_map(|_| {
                    let dir = (self.next_rand() & 0xf) as u8;
                    let mag = (self.next_rand() & 0xf) as f32 * len * scale * 0.03;
                    let (ox, oy) = crate::actions::items::dir_offset(dir, mag);
                    let via = (mid.0 + ox, mid.1 + oy);
                    leg_free(nav, area, a, via, b).then_some(via)
                })
            });
        }
    }

    fn halt(&mut self, scene: &mut Scene, i: usize) {
        let s = &mut scene.sprites[self.npcs[i].sprite];
        let obj = &s.rhs.objects[s.object];
        if let Some(m) = s.motion.as_deref_mut().filter(|m| m.is_moving() || m.anim == 0xa2) {
            m.stop(obj, obj.anim_table());
            sync(s);
        }
        self.npcs[i].goal = None;
    }

    /// Turns to facing `dir`, one sector a tick (`FUN_00412d60` → `0x412f40` → `FUN_00412f70`, element 0x1a) while
    /// the state's own timer runs [bin]. Only waypoint op 3 waits for the turn (`Scene::npc_turn`).
    fn face(&mut self, scene: &mut Scene, i: usize, dir: u8) {
        let si = self.npcs[i].sprite;
        scene.actions.turning.insert(si, dir & 15);
    }

    /// Sectors left to turn.
    fn turn_left(&self, scene: &Scene, i: usize) -> u8 {
        let si = self.npcs[i].sprite;
        scene.actions.turning.get(&si).map_or(0, |&dir| {
            let d = dir.wrapping_sub(facing(&scene.sprites[si])) & 15;
            d.min(16 - d)
        })
    }

    fn face_point(&mut self, scene: &mut Scene, i: usize, p: Vec2) {
        let me = self.pos(scene, i);
        if dist(me, p) > 1.0 {
            self.face(scene, i, dir_from_vector(p.0 - me.0, p.1 - me.1));
        }
    }

    fn turn_to(&mut self, scene: &mut Scene, i: usize, p: Vec2) {
        self.halt(scene, i);
        self.face_point(scene, i, p);
    }

    /// [`Self::turn_to`], giving up his glance and his search.
    fn drop_task(&mut self, scene: &mut Scene, i: usize, p: Vec2) {
        let si = self.npcs[i].sprite;
        scene.npc_cancel_glance(si);
        self.release_seek_sprite(si);
        self.turn_to(scene, i, p);
    }

    // --- restored saves

    pub fn rebuild_sprite_index(&mut self) {
        // Keep the scene's bound rather than allocating from untrusted save indices.
        self.sprite_npc.fill(None);
        for (i, n) in self.npcs.iter_mut().enumerate() {
            // Earlier saves reversed these two IDs. Only the running leg
            // uses an indefinite wait, so it is unambiguous on load.
            if n.main == SEEKING && n.combat_alerted() {
                n.sub = if n.until == u64::MAX { SEEKING_COMBAT_ALERT } else { SEEKING_COMBAT_ALERT_REACTIONTIME };
            }
            if let Some(slot) = self.sprite_npc.get_mut(n.sprite) {
                *slot = Some(i);
            }
        }
    }

    /// `(busy, taken)` of the level's seek points; a search loses stops the level does not have.
    pub fn restore_seek_point_states(&mut self, states: &[(u64, bool)]) {
        for (sp, &(busy, taken)) in self.seek_points.iter_mut().zip(states) {
            (sp.busy, sp.taken) = (busy, taken);
        }
        let n = self.seek_points.len();
        for st in self.seek_queue.values_mut().flatten() {
            st.point = st.point.filter(|&k| k < n);
        }
    }
}

/// The hand-to-hand situation of a soldier.
struct Melee {
    /// His opponent's sprite and distance.
    h: usize,
    skill: u16,
    drunk: u8,
}

impl Melee {
    /// 0x485365..0x4853d8. The last two bytes of the drunk cap table are never read.
    fn permits(&self, slot: usize) -> bool {
        if slot >= 7 {
            self.drunk != 0 || self.skill >= STRIKE_MIN_SKILL[slot]
        } else {
            self.skill >= STRIKE_MIN_SKILL[slot] && self.drunk <= STRIKE_MAX_DRUNK[slot]
        }
    }
}

/// Merges `HIRN/HOLE` records of a layer within [`SEEK_MERGE_RADIUS`] (`0x418390`, `0x521c10`, `0x522070`) [bin].
pub fn build_seek_points(raw: &[crate::formats::mission::SeekPointRecord]) -> Vec<SeekPoint> {
    let mut out: Vec<SeekPoint> = Vec::new();
    for rec in raw {
        let pos = (f32::from(rec.x), f32::from(rec.y));
        let dir = (rec.dir & 15) as u8;
        let same = |sp: &&mut SeekPoint| {
            sp.layer == rec.layer && (sp.pos.0 - pos.0).hypot(sp.pos.1 - pos.1) <= SEEK_MERGE_RADIUS
        };
        match out.iter_mut().rev().find(same) {
            Some(sp) if sp.dirs.contains(&dir) => {}
            Some(sp) => sp.dirs.push(dir),
            None => {
                out.push(SeekPoint { pos, area: rec.area, layer: rec.layer, dirs: vec![dir], busy: 0, taken: false });
            }
        }
    }
    out
}

/// Adds the point `via` finds for each leg of `path` that stays on the ground of one walk area.
fn bend_legs(nav: &NavMesh, path: &mut Vec<PathPoint>, mut via: impl FnMut(&NavArea, Vec2, Vec2) -> Option<Vec2>) {
    let mut out = Vec::with_capacity(path.len() * 2);
    out.extend(path.first());
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        if out.len() < 63
            && a.link.is_none()
            && b.link.is_none()
            && a.area == b.area
            && let Some(area) = nav.areas.get(a.area)
            && area.lift == 0
            && let Some(pos) = via(area, a.pos, b.pos)
        {
            out.push(PathPoint { pos, ..b });
        }
        out.push(b);
    }
    *path = out;
}

fn leg_free(nav: &NavMesh, area: &NavArea, a: Vec2, via: Vec2, b: Vec2) -> bool {
    area.point_free(via, nav.half) && area.segment_free(a, via, nav.half) && area.segment_free(via, b, nav.half)
}

/// Leads a path around the scripts' repulsive zones (#224 / #227) whose kind bits include `mask` (the walker's type).
fn avoid_repulsive_points(nav: &NavMesh, path: &mut Vec<PathPoint>, zones: &[(Vec2, f32, f32, i32)], mask: i32) {
    if zones.is_empty() {
        return;
    }
    let gap = |p: Vec2, q: Vec2| (p.0 - q.0).hypot(p.1 - q.1);
    let within = |p: Vec2, &&(at, radius, _, flags): &&(Vec2, f32, f32, i32)| {
        flags & mask != 0 && radius > 1.0 && gap(p, at) < radius
    };
    bend_legs(nav, path, |area, a, b| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        if len < 1.0 {
            return None;
        }
        let nearest = |p: Vec2| {
            let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (len * len)).clamp(0.0, 1.0);
            (a.0 + t * dx, a.1 + t * dy)
        };
        let &(at, radius, ..) = zones.iter().find(|z| within(nearest(z.0), z))?;
        let near = nearest(at);
        let perp = (-dy / len, dx / len);
        let side = if (at.0 - near.0) * perp.0 + (at.1 - near.1) * perp.1 >= 0.0 { -1.0f32 } else { 1.0 };
        let tries = [16.0, 32.0, 48.0].into_iter().flat_map(|out| [(radius + out, side), (radius + out, -side)]);
        tries.map(|(clear, side)| (at.0 + side * perp.0 * clear, at.1 + side * perp.1 * clear)).find(|&via| {
            gap(via, at) >= radius && !zones.iter().any(|z| within(via, &z)) && leg_free(nav, area, a, via, b)
        })
    });
}

/// Repulsive zone kind bit of a PC (element type `0xc`, `0x4ecb96..0x4ecba4`) [bin].
pub const PC_ZONE_MASK: i32 = 1;

/// A PC's path around the zones for PCs. `0x561040`, the anticollision step of every walker (`0x5b8b2f`), PCs
/// included, collects the zones its next move crosses from `0x4ecb50` with the walker's element type and steers
/// around them like around another walker; the A* route itself does not know them (only `0x4ecb50` reads the zone
/// list `+0x41b8`) [bin]. A goal inside such a zone cannot be reached: the anticollision stays blocked and drops the
/// walk after 50 tries (`0x563e90`, "Anticollision error : Blocked") [bin], so the hero ends at its rim [eng]:
/// planned at once instead of after 50 tries.
pub(crate) fn keep_pc_out_of_repulsive_points(nav: &NavMesh, path: &mut Vec<PathPoint>, zones: &[(Vec2, f32, f32, i32)]) {
    let zone_of = |p: Vec2| {
        zones.iter().find(|&&(at, radius, _, flags)| {
            flags & PC_ZONE_MASK != 0 && radius > 1.0 && (p.0 - at.0).hypot(p.1 - at.1) < radius
        })
    };
    // The goal: cut the last leg where it enters the zone (`a` outside, `b` inside).
    while let [.., a, b] = path[..]
        && let Some(&(at, radius, ..)) = zone_of(b.pos)
    {
        if b.link.is_some() || zone_of(a.pos).is_some() {
            break;
        }
        let (dx, dy) = (b.pos.0 - a.pos.0, b.pos.1 - a.pos.1);
        let len = dx.hypot(dy);
        // |a + t·d − at| = radius + 2, the smaller root.
        let (fx, fy) = (a.pos.0 - at.0, a.pos.1 - at.1);
        let r = radius + 2.0;
        let (qa, qb, qc) = (len * len, 2.0 * (fx * dx + fy * dy), fx * fx + fy * fy - r * r);
        let disc = qb * qb - 4.0 * qa * qc;
        let t = if len < 1.0 || disc < 0.0 { 0.0 } else { ((-qb - disc.sqrt()) / (2.0 * qa)).clamp(0.0, 1.0) };
        path.pop();
        if t * len >= 1.0 {
            path.push(PathPoint { pos: (a.pos.0 + t * dx, a.pos.1 + t * dy), ..b });
        }
    }
    avoid_repulsive_points(nav, path, zones, PC_ZONE_MASK);
}

/// Guards use doors, stairs and ladders but never jump or climb walls.
fn plan(
    nav: &NavMesh,
    m: &Mover,
    to: Vec2,
    to_layer: Option<u16>,
    house: Option<usize>,
    user: crate::nav::DoorUser,
) -> Option<Vec<PathPoint>> {
    let (start_area, start) = m.plan_from();
    let layer = m.climb.transit.as_ref().map_or(m.layer, |t| t.end().layer);
    let from = start_area.or_else(|| nav.resolve(start, Some(layer), 32).map(|r| r.0))?;
    let (area, to) = house
        .map(|a| (a, to))
        .or_else(|| nav.resolve(to, to_layer.or(Some(layer)), 48))
        .or_else(|| nav.resolve(to, None, 48))?;
    nav.find_path_caps(from, start, area, to, crate::nav::Caps::npc(user))
}

fn sync(s: &mut Sprite) {
    let Some(m) = s.motion.as_deref() else { return };
    let a = s.rhs.objects[s.object].anchor;
    s.pos = m.feet();
    s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32);
    s.sort_y = s.pos.1;
    (s.group, s.anim) = (m.group, m.anim);
    if !m.is_moving() {
        s.anim_start = m.anim_start;
    }
}

fn within_call(a: [f32; 3], b: [f32; 3], radius: f32) -> bool {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) < radius * radius
}

pub fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.0 - b.0).powi(2) + ((a.1 - b.1) * Y_STRETCH).powi(2)).sqrt()
}

/// Walk area → the WOAW obstacles that name it (`FUN_004ef63c`: `has_area` bit 2, `+0x15c`) [bin].
fn area_prisms(scene: &Scene) -> HashMap<usize, Vec<usize>> {
    let mut out: HashMap<usize, Vec<usize>> = HashMap::new();
    let Some(nav) = scene.nav.as_ref() else { return out };
    for (k, o) in scene.level.obstacles.iter().enumerate() {
        if let Some(Some(a)) = o.area.and_then(|(flat, _)| nav.flat.get(usize::from(flat))) {
            out.entry(*a).or_default().push(k);
        }
    }
    out
}

#[cfg(test)]
mod tests;
