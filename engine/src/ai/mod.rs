//! Guard and civilian AI: RAIL patrols, perception (sight cone, line of sight, hearing, suspicion
//! meter) and alert states (`notes/ai.md` lists the Game.exe addresses and what is inferred).
//!
//! The AI owns the movement of mission NPCs (OILE civilians, BORG soldiers, TOTO PCs). Each one
//! gets an [`orders::Mover`] (the patrol stand-in `Sprite::walk` is dropped), so scripted moves of
//! NPCs also go through the pathfinder (`ScriptRuntime::delegate_moves`). Scripts take an NPC over
//! with `LockAI` / `Freeze` / scripted moves: the runtime marks it with [`Ai::set_locked`] and the AI
//! leaves it alone (substate `SCRIPT-DRIVEN`) until it is released, then sends it back to its route.
//!
//! States follow the game's `(main, substate)` pairs (`FUN_0041c130` names): main 1 DEFAULT,
//! 2 WONDERING, 3 SEEKING, 4 ATTACKING; substates in [`sub`].

pub mod ambush;
pub mod archery;
pub mod dispatch;
pub mod filter;
pub mod flee;
pub mod house;
pub mod informer;
pub mod names;
pub mod overlay;
pub mod patrol;
pub mod perception;
pub mod phalanx;
pub mod radio;
pub mod rail;

use crate::actions::HeardKind;
use crate::anim::{AnimTable, dir_from_vector};
use crate::formats::actors::ActorKind;
use crate::nav::{NavMesh, Vec2};
use crate::orders::Mover;
use crate::scene::{Scene, SpriteKind};
use perception::{EYE_RIDER, EYE_STANDING, HALF_ANGLE, Materials, Prism, TARGET_CROUCHED, TARGET_HEIGHT, View, Y_STRETCH};
use rail::{Cmd, Cursor, Program, RailPoint};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

/// Substate codes (names from the state-name table, `FUN_0041c130`).
pub mod sub {
    pub const GOTOROUTE: u8 = 0x09;
    pub const ONPOST: u8 = 0x0b;
    pub const ONPOST_LOOKING_SIDEWARDS: u8 = 0x0c;
    pub const ENROUTE: u8 = 0x0d;
    pub const SCRIPT_DRIVEN: u8 = 0x0e;
    pub const LOOKING_SHADOW: u8 = 0x19;
    pub const WONDERING_WATCHING: u8 = 0x1d;
    pub const WONDERING_LOOKING_1: u8 = 0x1e;
    /// Side glance after each look (`SUBSTATE-WONDERING-LOOKING-n-SIDEWARDS`, `FUN_00424d50`
    /// cases 0x1b / 0x1d / 0x1f: waits for the glance's DONE) [C].
    pub const WONDERING_LOOKING_1_SIDEWARDS: u8 = 0x1f;
    pub const WONDERING_LOOKING_2: u8 = 0x20;
    pub const WONDERING_LOOKING_2_SIDEWARDS: u8 = 0x21;
    pub const WONDERING_LOOKING_3: u8 = 0x22;
    pub const WONDERING_LOOKING_3_SIDEWARDS: u8 = 0x23;
    /// Stung by a wasp (`EVENT-WASP` 0x1a -> `0x410b86`: main 2, sub 0x24, sight cone off) [C].
    pub const WASP_IN_ARMOUR: u8 = 0x24;
    pub const CIVILIAN_ADMIRING_HERO: u8 = 0x3b;
    pub const SEEKPOINT: u8 = 0x49;
    pub const SEEKPOINT_WATCHING: u8 = 0x4a;
    /// Side-look between seek-point directions (`0x427ccb`: `FUN_0043d890` modes 2/3, ends on anim DONE) [C].
    pub const SEEKPOINT_LOOKING_LEFT_OR_RIGHT: u8 = 0x4b;
    /// Intel (`>= 30`) searcher walking up to inspect a visible beggar (`0x43d682`) [C].
    pub const SEEKPOINT_APPROACHING_BEGGAR: u8 = 0x4f;
    /// Intel (`>= 30`) searcher identifying a beggar (`0x427f0d`, 50 ticks) [C].
    pub const SEEKPOINT_IDENTIFYING_BEGGAR_1: u8 = 0x50;
    /// Reaction to a whistle (hearing noise type 10, `FUN_00433830`).
    pub const SEEKING_JUST_WATCHING: u8 = 0x52;
    /// Side glance that ends [`SEEKING_JUST_WATCHING`] (`FUN_00424d50` cases 0x4e / 0x4f) [bin].
    pub const SEEKING_JUST_WATCHING_SIDEWARDS: u8 = 0x53;
    /// A curious soldier heard a whistle (`FUN_00433830` type 10), then looks that way
    /// (`FUN_00424d50` cases 0x3e / 0x3f) [bin].
    pub const HEARD_WHISTLING: u8 = 0x42;
    pub const WATCHING_WHISTLING: u8 = 0x43;
    /// Child running to a whistle (`0x40c330`) and waiting there (`0x40c370`) [bin].
    pub const CHILD_APPROACHING_WHISTLING: u8 = 0x44;
    pub const CHILD_APPROACHED_WHISTLING: u8 = 0x1a;
    /// Facing a noise, then walking to it (`FUN_00424d50` cases 0x43 / 0x44) [bin].
    pub const SEEKING_HEARDSTEPS_REACTIONTIME: u8 = 0x47;
    pub const SEEKING_HEARDSTEPS: u8 = 0x48;
    /// Blinded by an apple (`EVENT-APPLE`, `0x42e9f3`) [bin].
    pub const APPLE_SAUCE_IN_THE_VISOR: u8 = 0xed;
    /// Shot at (`EVENT-GET-ARROW`, `FUN_00433f90`): startled, running to where the arrow came from,
    /// an officer staying where he is [bin].
    pub const ARROW_REACTIONTIME: u8 = 0x7c;
    pub const SEEKING_ARROW: u8 = 0x7d;
    pub const ARROW_JUST_WATCHING: u8 = 0x7e;
    pub const SEEKING_COMBAT_ALERT: u8 = 0x8c;
    pub const SEEKING_COMBAT_ALERT_REACTIONTIME: u8 = 0x8d;
    pub const ATTACKING_REACTIONTIME_TURNING: u8 = 0x98;
    pub const ATTACKING_REACTIONTIME: u8 = 0x99;
    pub const RUNNING_TO_ENEMY: u8 = 0x9b;
    pub const SWORDFIGHT: u8 = 0xa0;
    pub const SEEKING_HEARDSTEPS_PRE_REACTIONTIME: u8 = 0xf8;
    pub const LOOKING_FOR_CHARLY: u8 = 0x13;
    pub const LOOKING_SIDEWARDS_FOR_CHARLY: u8 = 0x14;
    pub const DETECTED_CHARLY: u8 = 0x15;
    pub const CIVILIAN_ENEMY_REACTIONTIME: u8 = 0x3c;
    pub const CIVILIAN_BODY_REACTIONTIME: u8 = 0x3d;
    pub const BODY_REACTIONTIME: u8 = 0x6d;
    pub const SEEKING_BODY: u8 = 0x6e;
    pub const LOOKING_DEAD_BODY: u8 = 0x71;
    pub const AWAKENING_SLEEPER: u8 = 0x72;
    pub const GOT_HIT: u8 = 0xa9;
    /// Stopped by `EVENT-STOP` (0x46): somebody runs up behind him [bin].
    pub const SEEKING_GOT_STOP_EVENT: u8 = 0xfc;
    pub const BOW_SHOOTING: u8 = 0xb0;
    pub const BOW_LOADING: u8 = 0xb1;
    pub const BOW_AIMING: u8 = 0xb2;
    /// The enemy is in view but out of range (`ai::archery`) [bin].
    pub const BOW_OBSERVING: u8 = 0xb3;
    pub const ARCHER_RETIRE: u8 = 0xb5;
    /// Turn back to face the target after retiring (`FUN_00412f70`, `ai::archery`) [bin].
    pub const ARCHER_RETIRE_TURN: u8 = 0xb6;
    /// On the way along an `NLIP` path, and the last leg to his shooting point [bin].
    pub const ARCHER_RUN_ON_PATH: u8 = 0xc6;
    pub const ARCHER_FINAL_SPRINT: u8 = 0xc7;
    /// Shield substates (`FUN_00424d50` cases 0xb3–0xb8, `ai::phalanx`) [bin].
    pub const PROTECTING_WITH_SHIELD: u8 = 0xb7;
    pub const ADVANCING_WITH_SHIELD: u8 = 0xb8;
    pub const BOW_RUNNING_BEHIND_SHIELD_BEARER: u8 = 0xb9;
    pub const PHALANX: u8 = 0xbb;
    pub const RUNNING_TO_PHALANX: u8 = 0xbc;
    pub const MENACING_PC_IN_COMA: u8 = 0xd9;
    /// An archer out of arrows on his way to a reserve (`ai::archery`) [bin].
    pub const RUN_FOR_ARROWS: u8 = 0xdf;
    /// Flight into a house, hiding (there or after the panic runs) and the runs ([`super::flee`]) [bin].
    pub const RUN_TO_DOOR: u8 = 0xdd;
    pub const HIDING: u8 = 0xde;
    pub const FLEEING_PANIC: u8 = 0xe0;
    /// A forest merry man leaving the map through a `HIRN/POW ` exit (`FUN_0044d1d0`, `0x42bed2..0x42c065`) [bin].
    pub const MERRY_MAN_RUN_TO_LEAVE_MAP: u8 = 0xe8;
    pub const MERRY_MAN_LEAVE_MAP: u8 = 0xe9;
    /// A civilian of the sheriff's side on his way to a soldier, and his report ([`super::informer`]) [bin].
    pub const CIVILIAN_RUNNING_TO_SOLDIER: u8 = 0x8e;
    pub const CIVILIAN_RUNNING_TO_SOLDIER_SEEN: u8 = 0x8f;
    pub const CIVILIAN_REPORT_START: u8 = 0x90;
    pub const CIVILIAN_REPORT_POINT: u8 = 0x91;
    pub const CIVILIAN_REPORT_END: u8 = 0x92;
    /// The soldier who listens to him [bin].
    pub const WAIT_FOR_ALERTING_CIVILIAN: u8 = 0x93;
    pub const GET_REPORT_FROM_CIVILIAN: u8 = 0x94;
    pub const GET_ALERTING_REPORT_FROM_CIVILIAN: u8 = 0x95;
    pub const GET_ALERTING_REPORT_LOOK: u8 = 0xfd;
    /// Never entered by Game.exe's civilian code; only saves from before round 56 hold it.
    pub const RUN_TO_ALERT_SOLDIERS: u8 = 0xe5;
    pub const MONEY_REACTIONTIME: u8 = 0x29;
    pub const APPROACHING_MONEY: u8 = 0x2a;
    pub const TAKING_MONEY: u8 = 0x2c;
    pub const ALE_REACTIONTIME: u8 = 0x35;
    pub const APPROACHING_ALE: u8 = 0x36;
    pub const DRINKING_ALE: u8 = 0x37;
    pub const ALE_AWAY: u8 = 0x38;
    pub const UNDER_NET: u8 = 0x3a;
    pub const SEEKING_NET: u8 = 0x6f;
    pub const TAKING_NET: u8 = 0x70;

    /// Short name for the overlay (full names: [`super::names::substate`]).
    pub fn name(s: u8) -> &'static str {
        match s {
            GOTOROUTE => "GOTOROUTE",
            ONPOST => "ONPOST",
            ONPOST_LOOKING_SIDEWARDS => "ONPOST-LOOKING",
            ENROUTE => "ENROUTE",
            SCRIPT_DRIVEN => "SCRIPT-DRIVEN",
            LOOKING_SHADOW => "LOOKING-SHADOW",
            WONDERING_WATCHING => "WONDERING-WATCHING",
            WONDERING_LOOKING_1 | WONDERING_LOOKING_2 | WONDERING_LOOKING_3 => "WONDERING-LOOKING",
            WONDERING_LOOKING_1_SIDEWARDS | WONDERING_LOOKING_2_SIDEWARDS | WONDERING_LOOKING_3_SIDEWARDS => {
                "WONDERING-LOOKING-SIDEWARDS"
            }
            WASP_IN_ARMOUR => "WASP-IN-ARMOUR",
            SEEKING_GOT_STOP_EVENT => "SEEKING-GOT-STOP-EVENT",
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
            _ => super::names::substate(s).map_or("?", |n| n.trim_start_matches("SUBSTATE-")),
        }
    }
}

/// Main states (`vfunc+0x10(main, sub)`).
pub mod main_state {
    /// AI switched off: asleep, or gone from the map (`vfunc+0x3c(4)`) [C].
    pub const NONE: u8 = 0;
    pub const DEFAULT: u8 = 1;
    pub const WONDERING: u8 = 2;
    pub const SEEKING: u8 = 3;
    pub const ATTACKING: u8 = 4;
    /// `SUBSTATE-MENACING-*` (0xd9) **[inf: number from the order of the name table]**.
    pub const MENACING: u8 = 5;
    /// `SUBSTATE-FLEEING-*` (0xdc..0xe9) **[inf: number]**.
    pub const FLEEING: u8 = 6;
}
use main_state::*;

/// Suspicion meter thresholds (`FUN_00488f60`): crossing 100 = `EVENT-SEES-SHADOW`, 1000 = `EVENT-VIEW`.
pub const METER_SHADOW: f32 = 100.0;
pub const METER_VIEW: f32 = 1000.0;
/// Stance-beat interval while waiting for an idle opponent to hand the melee turn back
/// (`FUN_0047dc00` checks `+0x28a` after each stance beat; matches `AUTO_MELEE_CADENCE_TICKS`).
pub const TURN_BEAT_TICKS: u64 = 12;
/// Radius of `CALL-LOOKTHERE` (`0x27`) sent by `FUN_00439cb0(body_pos, 100)` when a guard first
/// spots a body (`EVENT-SEESBODY` at `0x4345c1`: `push 0x64`) [C].
pub const BODY_SIGHT_CALL_RADIUS: f32 = 100.0;
/// The same call when a guard spots an enemy (`FUN_00433060`, `0x4332d5`: `push 0x64`) [bin].
pub const SIGHT_CALL_RADIUS: f32 = 100.0;
/// Timer set by `CALL-LOOKTHERE` (`0x27`, `FUN_00439e70` at `0x439f48`: `push 0x64` = 100 ticks) [C].
pub const LOOK_THERE_TICKS: u64 = 100;
/// Radius of the post-body / lost-target `RHSeekPoint` search (`0x12c` = 300 px in `0x427776` /
/// `0x427547` / `0x43dd52`) [C].
pub const BODY_SEARCH_RADIUS: f32 = 300.0;
/// Look pause per direction during an `RHSeekPoint` search (`0x14` = 20 ticks at `0x427caf` and
/// `0x427d5e`) [C].
pub const SEEK_LOOK_TICKS: u64 = 20;
/// Distance within which `HIRN/HOLE` records on the same layer merge into one `RHSeekPoint`
/// (`[0x677438] = 10.0` in `0x522070`) [C].
pub const SEEK_MERGE_RADIUS: f32 = 10.0;
/// Seek points scored (`dx² + dy² + 100·|Δlayer|`) below `[0x67758c] = 1e6` enter the
/// `FUN_0043a220` candidate list (`0x43a755`) [C].
pub const SEEK_CANDIDATE_SCORE: f32 = 1.0e6;
/// Other soldiers within `sqrt([0x677588] = 250000)` = 500 px each scale the visit target by
/// `[0x677584] = 1.2` (`0x43a92c` / `0x43a964`) [C].
pub const SEEK_CROWD_RADIUS: f32 = 500.0;
pub const SEEK_CROWD_FACTOR: f32 = 1.2;
/// `FUN_00522330(0x32)`: a visit pushes the point's busy time (`+0x14`, mission ticks) by
/// `0x32 × 100` ticks, capped at `now + 10000`; `FUN_005222e0` then gives availability
/// `100 + (now − busy) × 100 / 10000` (100 once `busy <= now`) [C].
pub const SEEK_VISIT_TICKS: u64 = 5000;
pub const SEEK_BUSY_CAP_TICKS: u64 = 10_000;
/// Look directions of the 4-way seek point at the search spot (`FUN_00521d50`, `rand() & 3`) [C].
pub const SEEK_FALLBACK_DIRS: [&[u8]; 4] = [&[0, 3, 7, 11], &[2, 5, 10, 14], &[2, 7, 13], &[4, 10, 15]];
/// `FUN_0043a220` search flags (`[esi+0x134]`):
/// - bit 0 (`0x01`): always append 4-way look at `pos` (`0x43ae2f`) [C]
/// - bit 3 (`0x08`): quick-search mode (`0x43a822`, `0x43a988`, `0x43a9cd`, `0x43d6d2`) [C]
/// - bit 4 (`0x10`): suppresses the `0x2d` end-of-search bark together with bit 3 (`0x43d6d2`) [C]
pub const SEEK_FLAG_LOOK_ORIGIN: u16 = 0x01;
pub const SEEK_FLAG_QUICK: u16 = 0x08;
pub const SEEK_FLAG_QUIET: u16 = 0x10;
pub const SEEK_FLAG_DEFAULT: u16 = 0x21;
pub const SEEK_FLAG_QUICK_DEFAULT: u16 = 0x29;
/// `FUN_0043a220` flag bit 1 (`0x02`): also look from `pos` — the 4-way look (`FUN_00521d50`)
/// without a preferred direction, else a single look that way (`FUN_00521c10`) [C].
pub const SEEK_FLAG_LOOK_DIRECTED: u16 = 0x02;
/// Flag `0x04`: the searcher walks between the stops instead of running (`FUN_0043d530` passes
/// `!flags >> 2 & 1` as the run bit of `FUN_00412240`) [bin]. Noise searches use 6, shots 6 / 0xe.
pub const SEEK_FLAG_WALK: u16 = 0x04;
/// `FUN_0043a220` flag `0x100`: move the search spot through a door ahead (`FUN_0043afc0`) [C];
/// see [`house`].
pub const SEEK_FLAG_DOOR: u16 = 0x100;
/// Lost-enemy search flags (`FUN_0042c9c0` / `FUN_004303e0`: `0x102`) [C].
pub const SEEK_FLAG_LOST_ENEMY: u16 = SEEK_FLAG_DOOR | SEEK_FLAG_LOOK_DIRECTED;
/// Attention ranks (`FUN_00438f80` → AI `+0x14` for a new event, `+0x10` for what he is busy with)
/// [bin]. `FUN_00438cb0(0xf)` drops a new event of a lower rank while he is WONDERING or SEEKING.
pub mod attention {
    pub const NOISE: u8 = 2;
    /// A search (`0x43a2bc`, `0x43d54b`).
    pub const SEARCH: u8 = 5;
    /// `EVENT-SEESBODY`.
    pub const BODY: u8 = 6;
    /// Officers' calls and reports (`0x43b388`, `0x43c286`, `0x43cbd4`, `0x42d21d`).
    pub const ORDERS: u8 = 8;
    /// Steps of a hero in a swordfight (noise type 0xd).
    pub const FIGHT_STEPS: u8 = 9;
    /// `EVENT-VIEW`, and a shot once it is handled (`0x433f9b`).
    pub const ENEMY: u8 = 10;
}
/// A shot soldier's comrades within this range of him look where the arrow came from, then again when
/// he starts running there (`FUN_00433f90`, `0x4271f4`) [bin].
pub const SHOT_CALL_RADIUS: f32 = 200.0;
pub const SHOT_RUN_CALL_RADIUS: f32 = 100.0;
/// A shot officer watches this long before he calls his men (`(3, 0x7e)`) [bin].
pub const SHOT_OFFICER_TICKS: u64 = 60;
/// Longest run of a shot soldier (`0x42720b`) [bin].
pub const SHOT_RUN_TICKS: u64 = 200;
/// The guessed spot is a seek point within this share of the distance to the shooter
/// (`FUN_004139d0(pos, 0.3, 0)`) [bin].
pub const SHOT_GUESS_RATIO: f32 = 0.3;
/// Bark of a startled soldier (`0x4271c0`, `SD_WHAT`) [bin].
pub const BARK_WHAT: u8 = 0x1c;
/// A directional pick (`preferred_dir != 666`) takes same-layer points with `dx² + dy² < 65432` [C].
pub const SEEK_DIR_SCORE: f32 = 65432.0;
/// Nearest-candidate availability threshold for quick-search (`0x43a81e`: `< 0x5a` clears flag 8) [C].
pub const SEEK_QUICK_MIN_AVAIL: u8 = 90;
/// Quick-search lower bound multiplier (`0x43a9eb`: `[0x677580] = 0.1`) [C].
pub const SEEK_QUICK_MIN_RATIO: f32 = 0.1;
/// `FUN_00438cb0(2, 0)`, the gate on the lost-enemy directional search [bin]:
///
/// - a base-AI mode byte (`vbase +0x24`) above 1 fails it;
/// - otherwise it passes unless AI `+0x351` is set or AI `+0x338` is 100 (the element `+0x12` /
///   area-flag-13 branch passes outright).
///
/// Game.exe writes all three fields only in the constructors (`0x40fcd0`, `0x424874`, `0x4247f7`,
/// each to 0), so the engine always calls it with `(0, false, 0)` and it always passes.
pub fn lost_enemy_search_allowed(base_mode: u8, ai_351: bool, ai_338: u16) -> bool {
    base_mode <= 1 && !ai_351 && ai_338 != 100
}

/// Minimum `profile +0x36` stat for `FUN_00438cb0(10, 0)` (`0x438eb6`: `>= 0x32`) [C].
pub const SEEK_QUICK_SKILL_MIN: u16 = 50;
/// Minimum difficulty-scaled intel (`0x438600`, `profile +0x32`) to inspect beggars while
/// searching (`0x43a2d6`: `>= 0x1e` / `> 0x1d`) [C].
pub const SEEK_INTEL_BEGGAR_MIN: u16 = 30;
/// Look time at a queued beggar: 100 ticks for a disguised hero, else [`SEEK_IDENTIFY_BEGGAR_TICKS`]
/// (`0x4280cb`) [C].
fn identify_ticks(scene: &Scene, b: usize) -> u64 {
    if scene.is_disguised(b) {
        crate::actions::disguise::IDENTIFY_DISGUISED_TICKS
    } else {
        SEEK_IDENTIFY_BEGGAR_TICKS
    }
}

/// Duration of `SEEKPOINT_IDENTIFYING_BEGGAR_1` (`0x50`) on a real beggar (`0x4280cb`: `0x32` = 50 ticks) [C].
pub const SEEK_IDENTIFY_BEGGAR_TICKS: u64 = 50;
/// `FUN_00488f60` case 1 (bodies): sight score × 24.0 [bin].
pub const BODY_VALUE: f32 = 24.0;
/// Suspicion multiplier applied in `FUN_00487d00` (`0x488258`: `fmul [0x6774a0]` = 20.0 normal;
/// `0x488250`: `fmul [0x677568]` = 200.0 when lookout flag `[ebx+0x654] == 1` for posture `0x13`
/// at `0x487112`) BEFORE `_ftol()` truncation and adding to the 1000-threshold meter [C].
pub const PERCEPTION_MULT: f32 = 20.0;
pub const PERCEPTION_LOOKOUT_MULT: f32 = 200.0;
/// Bit in [`Npc::idle_ticks`]: the `EVENT-SEES-SHADOW` condition held on the last sight tick.
const SHADOW_FLAG: u32 = 1;
/// Extra guard suspicion for a hero visibly carrying a body **[inf: not checked in Game.exe]**.
const CARRY_SUSPICION_MULTIPLIER: f32 = 4.0;
/// First `WONDERING-LOOKING-1` timer wherever Game.exe enters it (`FUN_00416710(0x1e)` right after
/// `(2, 0x1e)`, e.g. `FUN_00424d50` case 0) [C].
pub const WONDER_LOOK_FIRST_TICKS: u64 = 30;
/// `(3, 0xfc) SEEKING-GOT-STOP-EVENT` timer (`0x42ed93`: `0x64`) [C].
pub const STOP_EVENT_TICKS: u64 = 100;
/// `WONDERING-LOOKING-2/3` timer: `(rand() & 7) + 0x1e` (`FUN_00424d50` cases 0x1b / 0x1d) [C].
pub const WONDER_LOOK_TICKS: u64 = 30;
/// Body turn between two wondering looks: `facing + 5`, in sixteenths (`FUN_00412f70`) [C].
pub const WONDER_TURN_STEP: u8 = 5;
/// Timer for `WONDERING-LOOKING-1` after `EVENT-WASP-AWAY` (`0x1b`, `FUN_0042c9c0` `0x42d91f`) [C].
pub const WASP_AWAY_TICKS: u64 = 30;
/// Starting sight range in view mode 8 after `EVENT-WASP-AWAY` (`FUN_00486f70` `0x486f77`: 5) [C].
pub const WASP_REGROW_START: u16 = 5;
/// Per-tick sight range regrowth in view mode 8 (`FUN_00486fa0` `0x487192`: +8/tick until base range) [C].
pub const WASP_REGROW_STEP: u16 = 8;
/// `(2, 0xed)` after an apple in the face (`FUN_0042e450` case 0x1c: `FUN_00416710(0x3c)`) [bin].
pub const APPLE_BLIND_TICKS: u64 = 60;
/// Look at a landed net, arrow or purse (`FUN_00433830`: `FUN_00416710(0x32)`) [bin].
pub const NOISE_LOOK_TICKS: u64 = 50;
/// `(3, 0x52)`, `(3, 0x47)` and `(2, 0x43)` timers (`FUN_00416710(0x3c)`) [bin].
pub const NOISE_WATCH_TICKS: u64 = 60;
/// Longest walk towards a noise, `(3, 0x48)` (`FUN_00424d50` case 0x43: `FUN_00416710(200)`) [bin].
pub const NOISE_WALK_TICKS: u64 = 200;
/// View-mode-8 regrowing sight range packed into [`Npc::idle_ticks`] bits `8..=23` (`0` = normal
/// view mode 1, non-zero = current regrow range), preserving the save wire format unchanged.
const SIGHT_REGROW_SHIFT: u32 = 8;
const SIGHT_REGROW_MASK: u32 = 0xffff << SIGHT_REGROW_SHIFT;
/// Minimum melee skill (`vfunc +0x124` = `0x4a1cc0`, profile `+0x3e`) required for melee strike
/// slots 0..8 (`FUN_00485240` table at `0x6779b0`) [C].
const STRIKE_MIN_SKILL: [u16; 9] = [0, 40, 95, 20, 20, 70, 70, 80, 80];
/// Maximum drunkenness (`+0x4c0`, `vfunc +0x158` = `0x4701a0`) allowed for melee strike slots 0..8
/// (`FUN_00485240` table at `0x6779bc`: slots 7/8 bypass the cap when drunk > 0 and get +500 score
/// in `FUN_00485590` `0x4855f4`) [C].
const STRIKE_MAX_DRUNK: [u8; 9] = [80, 50, 0, 20, 20, 0, 0, 80, 80];
/// Range of the view cone by lighting (`FUN_004c1ab0`: 400, fog/night 300).
pub const RANGE_DAY: f32 = 400.0;
pub const RANGE_DARK: f32 = 300.0;
/// Tracking a target: half angle × 0.7, range × 1.4 (view modes 6/7, `FUN_00486fa0`).
pub const TRACK_ANGLE: f32 = 0.7;
pub const TRACK_RANGE: f32 = 1.4;
/// Head turn of `LookLeft` / `LookRight` (view modes 2 / 3): ∓0.785 rad.
pub const LOOK_SIDE: f32 = 0.785;
/// Radius of the call after a body or a missing comrade is found, which sends soldiers running to
/// the spot **[inf]**; spotting an enemy only uses [`SIGHT_CALL_RADIUS`].
pub const CALL_RADIUS: f32 = 300.0;
/// Distance at which a chasing guard has reached the hero when it has no sword strikes **[inf]**; with a
/// fighting profile it is 0.9 × the longest strike reach.
pub const CONTACT: f32 = 40.0;
/// What the AI reports to the rest of the engine; cleared at the start of every [`Ai::step`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AiEvent {
    /// An NPC arrived at a RAIL waypoint that has a script (`ReachPoint` handler).
    ReachPoint { sprite: usize, path: usize, wp: usize },
    /// The suspicion meter of `npc` reached `EVENT-VIEW` for `hero`.
    Detected { npc: usize, hero: usize },
    /// `npc` calls for help at map point `pos` (squad and nearby soldiers react).
    Alert { npc: usize, pos: Vec2 },
    /// A chasing guard got within [`CONTACT`] of the hero: combat hook.
    ReachedHero { npc: usize, hero: usize },
    /// A soldier received `EVENT-ADVERSARY-WEAK` (`0x38`, `FUN_0042c9c0` `0x42df51` → `FUN_0043db20(1)`)
    /// when its opponent hit melee exhaustion (`FUN_00481d40`) [C].
    AdversaryWeak { npc: usize, target: usize },
    /// A soldier finished its `FUN_0043a220` / `FUN_0043d530` seek search without finding anything
    /// and with `(flags & 0x18) == 0`, triggering bark `0x2d` (`45`, `SD_RETURN_POST`, `0x43d6df`) [C].
    SearchNothingFound { npc: usize },
}

/// Merged level `RHSeekPoint` (`HIRN/HOLE`, `0x418390`, `0x521c10`, `0x522070`) [C].
#[derive(Debug, Clone, PartialEq)]
pub struct SeekPoint {
    pub pos: Vec2,
    pub area: i16,
    pub layer: u16,
    pub dirs: Vec<u8>,
    /// Busy-until mission tick (`+0x14`, `FUN_00522330`).
    pub busy: u64,
    /// A searcher is heading for or looking from this point (`+0x39`).
    pub taken: bool,
}

impl SeekPoint {
    /// `FUN_005222e0`: visit chance in percent.
    pub fn availability(&self, now: u64) -> u8 {
        if self.busy <= now {
            100
        } else {
            let late = self.busy - now;
            if late > SEEK_BUSY_CAP_TICKS { 0 } else { (100 - late * 100 / SEEK_BUSY_CAP_TICKS) as u8 }
        }
    }

    /// `FUN_00522330(0x32)`.
    pub fn visit(&mut self, now: u64) {
        self.busy = (self.busy.max(now) + SEEK_VISIT_TICKS).min(now + SEEK_BUSY_CAP_TICKS);
    }
}

/// One queued stop of an active `FUN_0043a220` / `FUN_0043d530` search.
#[derive(Debug, Clone, PartialEq)]
pub struct SeekStep {
    pub pos: Vec2,
    pub layer: u16,
    pub dirs: VecDeque<u8>,
    /// Level seek point index; `None` for the 4-way look at the search spot (`0x521d50`).
    pub point: Option<usize>,
    /// The guard took this stop (walking there or looking from it).
    pub active: bool,
    /// Building interior node `pos` lies in (search flag 0x100, [`house`]); `None` outdoors.
    pub house: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Enemy soldier: perceives heroes, alerts, chases.
    Guard,
    /// Allied soldier or extra PC: patrols only.
    Friendly,
    /// Civilian: patrols, notices heroes (admires them) without hostility.
    Civilian,
}

/// One AI-driven character.
#[derive(Debug, Clone)]
pub struct Npc {
    /// Index into `Scene::sprites` and `Scene::actors`.
    pub sprite: usize,
    pub actor: usize,
    pub role: Role,
    /// Friends that react to this NPC's calls (BORG `squad`, as NPC indices).
    pub squad: Vec<usize>,
    pub path: Option<usize>,
    pub path2: Option<usize>,
    pub cursor: Cursor,
    pub main: u8,
    pub sub: u8,
    /// Tick at which the current timed substate / wait ends.
    pub until: u64,
    /// Waypoint commands still to run, and how far the cursor moves when they are done (1, or 2 after `Skip`, 0 after `Goto`).
    pub prog: VecDeque<Cmd>,
    pub advance: u8,
    /// Stands guard (`Post`, or no path): home position and facing.
    pub posted: bool,
    pub home: (Vec2, u8),
    pub running: bool,
    /// Head angle relative to the body (radians, + = clockwise).
    pub head: f32,
    pub tracking: bool,
    /// Suspicion meter (`EVENT-VIEW` at 1000) and the last visibility score (0..1, overlay).
    pub meter: f32,
    pub score: f32,
    /// Sight flags (the name is kept for save compatibility): bit 0 = `EVENT-SEES-SHADOW`
    /// condition held last tick (`FUN_00488e00` rising edge); bits `8..=23` = view-mode-8
    /// regrowing sight range after `EVENT-WASP-AWAY` (`0` = normal mode 1).
    pub idle_ticks: u32,
    pub target: Option<usize>,
    pub last_seen: Vec2,
    pub lost: u32,
    pub heard: bool,
    pub goal: Option<Vec2>,
    pub next_repath: u64,
    /// Some owner holds the AI off this NPC (`locks != 0`); kept in sync by [`Ai::set_lock`].
    pub locked: bool,
    /// Lock owners as [`LockOwner`] bits: a script lock and a combat lock (hit reaction, knocked out)
    /// are independent, so one releasing never frees the other's hold.
    pub locks: u8,
    pub fails: u32,
    pub contact: bool,
    /// Bow or crossbow soldier (`Archer*` / `Crossbowman*` profiles; `SUBSTATE-ATTACKING-BOW-*`).
    pub ranged: bool,
    /// Body (sprite) this NPC is investigating, or the event point a civilian reports.
    pub body: Option<usize>,
    /// Bodies and missing comrades (sprites) this NPC already reacted to.
    pub known: Vec<usize>,
    /// Suspicion meter for bodies (stimulus kind 1, `EVENT-SEESBODY`).
    pub body_meter: f32,
    /// Next tick a strike / shot may start.
    pub next_act: u64,
}

/// Who holds an NPC's AI lock (bit flags in [`Npc::locks`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockOwner {
    /// The mission script (`LockAI`, `Freeze`, scripted moves, removed/dead/tied entities).
    Script = 1,
    /// Hero actions: hit reactions, knocked out, carried (`crate::actions`).
    Combat = 2,
}

/// All AI state of a scene.
#[derive(Debug, Clone)]
pub struct Ai {
    pub enabled: bool,
    /// Perception on (sight, hearing, meters); off = patrols only.
    pub perception: bool,
    /// The mission script runs, so grey silhouettes get revealed (`update_hero_sight_unblips`). Without
    /// it nobody would ever be, and silhouettes see heroes like everyone else **[eng]**. Not saved: set
    /// on every step.
    pub reveals: bool,
    pub npcs: Vec<Npc>,
    pub rails: Vec<Vec<RailPoint>>,
    /// Level `RHSeekPoint`s merged from `HIRN/HOLE` (`0x6c06f4`, `0x418390`, `0x522070`) [C].
    pub seek_points: Vec<SeekPoint>,
    pub prisms: Vec<Prism>,
    /// Walk area → the WOAW projection obstacles its ground is made of; see [`Ai::prism_under`].
    pub area_prism: HashMap<usize, Vec<usize>>,
    cone_cache: overlay::ConeCache,
    /// Walk areas on elevated layers (`layer > 0`, including stairs, ladders, climbing walls and
    /// towers) that never fall back to plain ground `z = 0` (`Game.exe` keeps `sprite+0xec` across
    /// doorways and narrow polygon edges) [bin].
    area_elevated: HashSet<usize>,
    pub materials: Materials,
    pub range: f32,
    pub forest: bool,
    pub events: Vec<AiEvent>,
    /// Transient radio/officer barks emitted on this tick (`0x0d..=0x11`, `0x43..=0x45`), cleared
    /// at the start of every [`Ai::step`] and observed by `audio::triggers`.
    pub radio_barks: Vec<radio::RadioBark>,
    /// Set by the caller when an audio device forwards bark-end events (`radio_bark_ended`);
    /// headless runs leave it false and `0x60` uses the fixed `radio::REPORT_TICKS` [eng].
    pub bark_end_feedback: bool,
    rng: u32,
    sprite_npc: HashMap<usize, usize>,
    /// Per-NPC melee strike fatigue counters (`human +0x240`, 9 × u16: −10 per `FUN_00485240` call,
    /// +50 when chosen, weighted by −3.0 in strike scoring `0x4854b2`) [C].
    strike_fatigue: HashMap<usize, [u16; 9]>,
    /// Heroes the script made invisible to the AI (`SetInvisible` → PC `+0x23e`): `FUN_00488f60`
    /// kind 0 returns 0 for them, so no sight meter fills [bin].
    invisible: HashSet<usize>,
    /// Sword-stance turn taking (`FUN_0047dc00`, flags `+0x288/+0x289/+0x28a`): a soldier that
    /// handed the turn to its opponent waits until the opponent strikes back, becomes exhausted
    /// (`0x481d93`), steps out of reach (`FUN_0047f420`), or hands the turn back via its own
    /// `+0x28a` (`FUN_0047ebc0`) on an idle stance beat (transient).
    turn_wait: HashMap<usize, u64>,
    /// Active `FUN_0043a220` / `FUN_0043d530` `RHSeekPoint` search queue (`sprite -> steps`).
    seek_queue: HashMap<usize, VecDeque<SeekStep>>,
    /// Active `FUN_0043a220` search flags per searcher (`[esi+0x134]`: bit `0x08` quick-search,
    /// bit `0x10` quiet; `0x43a3b2`, `0x43a822`, `0x43a988`, `0x43d6d2`) [C].
    seek_flags: HashMap<usize, u16>,
    /// Beggars queued for inspection during an `intel >= 30` seek search (`[esi+0x78]`,
    /// `0x43a2cf..0x43a391` → `0x43d593..0x43d6ae`) [C].
    seek_beggars: HashMap<usize, VecDeque<usize>>,
    /// Report chain to officers (`radio`, NPC index → link).
    radio: BTreeMap<usize, radio::Radio>,
    /// Per-guard bush memory of `FUN_004387e0` (`ambush`, NPC index → bush → 0/1/2).
    ambush: BTreeMap<usize, BTreeMap<usize, u8>>,
    /// Cheat `PAM` / `PAMELA ANDERSON` (`FUN_0045dce0`): global `DAT_006c07de` toggled, saved by the
    /// `RHArtificialIntelligence` serializer (`0x4148b0`); when set, the soldier swordfight decision
    /// `FUN_0043db20` stops at `0x43e329` (no back-off, no strike choice) **[bin]**.
    pub stupid_melee: bool,
    /// Soldier shield lines and archer cover (`ai::phalanx`, substates 0xb7–0xbc).
    pub phalanx: phalanx::Phalanx,
    /// Patrol groups and their chiefs' last events (`ai::patrol`).
    pub patrols: patrol::Patrols,
    /// Sword opponents `(hero, NPC)`, sprite indices: the lists `+0x264` of Game.exe ([`Ai::has_opponents`]).
    pub fights: BTreeSet<(usize, usize)>,
    /// Dead or tied bodies a man has looked at, `(NPC index, body sprite)` (list `+0x230`) [bin].
    pub examined: BTreeSet<(usize, usize)>,
    /// Chief currently relaying an event (`ai::patrol::relay`, transient).
    active_relay: Option<usize>,
    /// Places of archers on the `NLIP` shooting paths (`ai::archery`).
    pub archery: archery::Archery,
    /// Buildings with an arrow reserve ([`archery::reserves`], static mission data).
    pub reserves: Vec<usize>,
    /// Script `FilterAIEvent` hook, installed by the script runtime for the duration of a step
    /// ([`filter`]); transient.
    pub filter: filter::FilterSlot,
    /// Sprites whose script class defines `FilterAIEvent` (the `actor +0x100` test of
    /// `0x410620` / `0x40dcb0`); refreshed by the script runtime every tick.
    pub filtered: HashSet<usize>,
    /// NPCs put in `(DEFAULT, SCRIPT-DRIVEN)` by `SetAIState(npc, 7)` (`0x575c80` →
    /// `vfunc +0x10(1, 0xe)`): they stay in that substate, still perceiving, until an event or
    /// `SetAIState(npc, 1)` moves them on **[bin; the idle hold is inf]**.
    script_hold: HashSet<usize>,
    /// NPCs already sent `EVENT-LOSE-CONSCIOUSNESS` for their current knock-out (transient).
    unconscious: HashSet<usize>,
    /// What script-held NPCs do with what they see or hear ([`ScriptWatch`]); refreshed every tick.
    script_watch: BTreeMap<usize, ScriptWatch>,
    /// Events queued for script-held NPCs (`FUN_00410620`: AI `+0x178`), replayed FIFO on unlock
    /// (`FUN_0048a980` `0x48ad1f..0x48aee5`) [bin].
    queued_events: BTreeMap<usize, VecDeque<Queued>>,
    /// What each guard is busy with (NPC index → [`attention`] rank, AI `+0x10`); none = 0.
    attention: BTreeMap<usize, u8>,
    /// NPCs that must leave their script sequence to react; taken by the script runtime.
    script_breaks: Vec<usize>,
}

/// Event held in an NPC's queue while a script owns it (`FUN_00410620`: AI `+0x178`, every event
/// except `REACHPOINT` 3 and `DONE` 5, drained FIFO on unlock by `FUN_0048a980`) [bin].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueuedEvent {
    /// `EVENT-VIEW` (0) or hit from hero `h`.
    View(usize),
    /// `EVENT-HEAR` (2): noise at `pos` with Game.exe type `ty` and `radius`.
    Noise { pos: Vec2, ty: u8, radius: f32 },
    /// `EVENT-APPLE` (0x1c): apple hit from `pos`.
    Apple { pos: Vec2 },
    /// `EVENT-SEESBODY` (9): downed or netted sprite `b`.
    Body(usize),
    /// `CALL-LOOKTHERE` (0x27): comrade told him to look at `pos`.
    LookThere { pos: Vec2 },
    /// `CALL-COMBAT-ALERT` (0x23): comrade alerted him to `pos`.
    CombatAlert { pos: Vec2 },
    /// `EVENT-GET-ARROW` (0x20): hit by an arrow shot from `pos` on `layer`.
    Shot { pos: Vec2, layer: u16 },
    /// `EVENT-SEESOBJECT` (0xa): ale or coin on sprite `s`.
    Item(usize),
    /// `EVENT-SEES-SHADOW` (0x35): hero `hero` glimpsed at `pos`.
    Shadow { hero: usize, pos: Vec2 },
    /// `EVENT-STOP` (0x46): a hero is about to punch or strangle him.
    Stop,
}

/// Entry of an NPC's event queue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Queued {
    pub ev: QueuedEvent,
    /// Passed on by a patrol chief (event `+0x28`): he handles it himself, whoever his chief is.
    pub relayed: bool,
}

impl PartialEq<QueuedEvent> for Queued {
    fn eq(&self, ev: &QueuedEvent) -> bool {
        self.ev == *ev
    }
}

impl QueuedEvent {
    /// Internal event id (`FUN_0041f540`).
    pub fn id(&self) -> u8 {
        use filter::event as e;
        match self {
            QueuedEvent::View(_) => e::VIEW,
            QueuedEvent::Noise { .. } => e::HEAR,
            QueuedEvent::Apple { .. } => e::APPLE,
            QueuedEvent::Body(_) => e::SEESBODY,
            QueuedEvent::LookThere { .. } => e::CALL_LOOKTHERE,
            QueuedEvent::CombatAlert { .. } => e::CALL_COMBAT_ALERT,
            QueuedEvent::Shot { .. } => e::GET_ARROW,
            QueuedEvent::Item(_) => e::SEESOBJECT,
            QueuedEvent::Shadow { .. } => e::SEES_SHADOW,
            QueuedEvent::Stop => e::STOP,
        }
    }

    /// The sprite a script filter gets as P0 (event source kind 3).
    pub fn source(&self) -> Option<usize> {
        match *self {
            QueuedEvent::View(s) | QueuedEvent::Body(s) | QueuedEvent::Item(s) | QueuedEvent::Shadow { hero: s, .. } => Some(s),
            _ => None,
        }
    }

    pub fn write(&self, w: &mut crate::save::codec::BinWriter) {
        match *self {
            QueuedEvent::View(h) => {
                w.u8(0);
                w.usize(h);
            }
            QueuedEvent::Noise { pos, ty, radius } => {
                w.u8(1);
                w.f32_pair(pos);
                w.u8(ty);
                w.f32(radius);
            }
            QueuedEvent::Apple { pos } => {
                w.u8(2);
                w.f32_pair(pos);
            }
            QueuedEvent::Body(b) => {
                w.u8(3);
                w.usize(b);
            }
            QueuedEvent::LookThere { pos } => {
                w.u8(4);
                w.f32_pair(pos);
            }
            QueuedEvent::CombatAlert { pos } => {
                w.u8(5);
                w.f32_pair(pos);
            }
            QueuedEvent::Shot { pos, layer } => {
                w.u8(6);
                w.f32_pair(pos);
                w.u16(layer);
            }
            QueuedEvent::Item(s) => {
                w.u8(7);
                w.usize(s);
            }
            QueuedEvent::Shadow { hero, pos } => {
                w.u8(8);
                w.usize(hero);
                w.f32_pair(pos);
            }
            QueuedEvent::Stop => w.u8(9),
        }
    }

    pub fn read(r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<QueuedEvent> {
        Ok(match r.u8()? {
            0 => QueuedEvent::View(r.usize()?),
            1 => QueuedEvent::Noise { pos: r.f32_pair()?, ty: r.u8()?, radius: r.f32()? },
            2 => QueuedEvent::Apple { pos: r.f32_pair()? },
            3 => QueuedEvent::Body(r.usize()?),
            4 => QueuedEvent::LookThere { pos: r.f32_pair()? },
            5 => QueuedEvent::CombatAlert { pos: r.f32_pair()? },
            6 => QueuedEvent::Shot { pos: r.f32_pair()?, layer: r.u16()? },
            7 => QueuedEvent::Item(r.usize()?),
            8 => QueuedEvent::Shadow { hero: r.usize()?, pos: r.f32_pair()? },
            9 => QueuedEvent::Stop,
            t => anyhow::bail!("bad queued script event {t}"),
        })
    }
}

/// The sight tick (`FUN_00487d00`) also runs for NPCs a script holds; the event entry
/// `FUN_00410620` then looks at the AI lock `+0x1c4` and its queue flag `+0x1c5` **[bin]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptWatch {
    /// Locked, queue flag clear: the event is lost.
    Drop,
    /// Locked with the queue flag: the event waits for the unlock.
    Queue,
    /// Busy with a sequence but not locked: he reacts at once, the sequence loses him.
    React,
    /// Walking in a sequence, not locked: like `Queue`, he reacts on arrival (he may still be off the
    /// map) **[eng]**. `EVENT-STOP` comes from a hero next to him, so it stops him at once [bin].
    Walk,
}

impl Default for Ai {
    fn default() -> Ai {
        Ai {
            enabled: false,
            perception: false,
            reveals: false,
            npcs: Vec::new(),
            rails: Vec::new(),
            seek_points: Vec::new(),
            prisms: Vec::new(),
            area_prism: HashMap::new(),
            cone_cache: Default::default(),
            area_elevated: HashSet::new(),
            materials: Materials::default(),
            range: RANGE_DAY,
            forest: false,
            events: Vec::new(),
            radio_barks: Vec::new(),
            bark_end_feedback: false,
            rng: 1,
            sprite_npc: HashMap::new(),
            strike_fatigue: HashMap::new(),
            invisible: HashSet::new(),
            turn_wait: HashMap::new(),
            seek_queue: HashMap::new(),
            seek_flags: HashMap::new(),
            seek_beggars: HashMap::new(),
            radio: BTreeMap::new(),
            ambush: BTreeMap::new(),
            stupid_melee: false,
            phalanx: phalanx::Phalanx::default(),
            patrols: patrol::Patrols::default(),
            fights: BTreeSet::new(),
            examined: BTreeSet::new(),
            active_relay: None,
            archery: archery::Archery::default(),
            reserves: Vec::new(),
            filter: filter::FilterSlot::default(),
            filtered: HashSet::new(),
            script_hold: HashSet::new(),
            script_watch: BTreeMap::new(),
            attention: BTreeMap::new(),
            queued_events: BTreeMap::new(),
            script_breaks: Vec::new(),
            unconscious: HashSet::new(),
        }
    }
}

/// Visibility factor `V` of a hero for enemies (profile `+0x92` forest / `+0x90` town).
pub fn hero_visibility(label: &str, forest: bool) -> f32 {
    let l = label.to_ascii_lowercase();
    let (f, t) = if l.starts_with("will") {
        (200.0, 200.0)
    } else if l.starts_with("friar") || l.starts_with("tuck") || l.starts_with("lady") || l.starts_with("marian") {
        (50.0, 100.0)
    } else if l.starts_with("robin") {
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

impl Ai {
    /// Take over the NPCs of a freshly loaded scene (`rhm` = the mission file for RAIL programs).
    pub fn attach(scene: &mut Scene, rhm: &[u8]) -> Ai {
        let mut ai = Ai {
            enabled: true,
            perception: true,
            reveals: false,
            rails: rail::read_rails(rhm).unwrap_or_default(),
            seek_points: build_seek_points(&scene.mission.seek_points),
            prisms: scene.level.obstacles.iter().map(Prism::new).collect(),
            materials: Materials::new(&scene.level),
            reserves: scene.mission.raw.iter().find(|c| c.tag == "CAVE").map_or_else(Vec::new, |c| archery::reserves(&c.data)),
            range: if scene.mission.mode & 6 != 0 { RANGE_DARK } else { RANGE_DAY },
            forest: scene.level.forest,
            rng: scene.mission_name.bytes().fold(0x1234_5678u32, |h, b| h.rotate_left(5) ^ b as u32) | 1,
            ..Ai::default()
        };
        ai.area_prism = area_prisms(scene);
        if let Some(nav) = scene.nav.as_ref() {
            ai.area_elevated = nav
                .areas
                .iter()
                .enumerate()
                .filter_map(|(a, area)| (area.layer > 0).then_some(a))
                .collect();
        }
        // Bind actors to sprites like `script::world::World::from_scene` (BOYZ chunk order, same position).
        let mut used = vec![false; scene.sprites.len()];
        let mut borg_npc: HashMap<usize, usize> = HashMap::new();
        let order: Vec<ActorKind> = scene
            .mission
            .actor_chunks
            .iter()
            .filter_map(|c| match c.tag.as_str() {
                "OILE" => Some(ActorKind::Civilian),
                "TOTO" => Some(ActorKind::Pc),
                "BORG" => Some(ActorKind::Soldier),
                _ => None,
            })
            .collect();
        for k in order {
            for (ai_i, a) in scene.actors.iter().enumerate().filter(|(_, a)| a.kind == k) {
                let pos = (a.x as i32, a.y as i32);
                let Some(si) = (0..scene.sprites.len())
                    .find(|&i| !used[i] && scene.sprites[i].kind == SpriteKind::Actor && scene.sprites[i].pos == pos)
                else {
                    continue;
                };
                used[si] = true;
                let role = match a.kind {
                    ActorKind::Soldier if !a.ally => Role::Guard,
                    ActorKind::Civilian => Role::Civilian,
                    _ => Role::Friendly,
                };
                let valid = |p: Option<u16>| p.map(|p| p as usize).filter(|&p| ai.rails.get(p).is_some_and(|r| !r.is_empty()));
                if a.kind == ActorKind::Soldier {
                    borg_npc.insert(a.index, ai.npcs.len());
                }
                ai.npcs.push(Npc {
                    sprite: si,
                    actor: ai_i,
                    role,
                    squad: Vec::new(),
                    path: valid(a.path),
                    path2: valid(a.path2),
                    cursor: Cursor::new(0),
                    main: DEFAULT,
                    sub: sub::ONPOST,
                    until: 0,
                    prog: VecDeque::new(),
                    advance: 1,
                    posted: false,
                    home: ((a.x as f32, a.y as f32), a.facing),
                    running: false,
                    head: 0.0,
                    tracking: false,
                    meter: 0.0,
                    score: 0.0,
                    idle_ticks: 0,
                    target: None,
                    last_seen: (0.0, 0.0),
                    lost: 0,
                    heard: false,
                    goal: None,
                    next_repath: 0,
                    locked: false,
                    locks: 0,
                    fails: 0,
                    contact: false,
                    ranged: a.rhs.as_deref().is_some_and(|r| {
                        let r = r.to_ascii_lowercase();
                        r.starts_with("archer") || r.starts_with("crossbow")
                    }),
                    body: None,
                    known: Vec::new(),
                    body_meter: 0.0,
                    next_act: 0,
                });
            }
        }
        for n in &mut ai.npcs {
            n.squad = scene.actors[n.actor].squad.iter().filter_map(|b| borg_npc.get(&(*b as usize)).copied()).collect();
        }
        for (i, n) in ai.npcs.iter_mut().enumerate() {
            ai.sprite_npc.insert(n.sprite, i);
            let a = &scene.actors[n.actor];
            let s = &mut scene.sprites[n.sprite];
            let p = (a.x as f32, a.y as f32);
            let area = scene.nav.as_ref().and_then(|nv| nv.area_of(p, a.area as i32, a.layer).or_else(|| nv.resolve(p, Some(a.layer), 32).map(|r| r.0)));
            let layer = area.and_then(|ar| scene.nav.as_ref().map(|nv| nv.areas[ar].layer)).unwrap_or(a.layer);
            let obj = &s.rhs.objects[s.object];
            let anim = crate::scene::initial_anim(obj, a.action).unwrap_or(s.anim);
            let table = AnimTable::new(obj);
            let group = table.group(obj, anim, a.facing).unwrap_or(s.group);
            s.walk = None;
            s.anim = anim;
            s.group = group;
            s.motion = Some(Box::new(Mover::new(p, area, layer, a.facing, anim, group)));
            match n.path {
                Some(path) => {
                    let pts = &ai.rails[path];
                    let near = (0..pts.len())
                        .min_by(|&i, &j| dist(pts[i].pos, p).total_cmp(&dist(pts[j].pos, p)))
                        .unwrap_or(0);
                    n.cursor = Cursor::new(near);
                    n.sub = sub::GOTOROUTE;
                }
                None => n.posted = true,
            }
        }
        ai
    }

    /// NPC index of a sprite.
    pub fn npc_of(&self, sprite: usize) -> Option<usize> {
        self.sprite_npc.get(&sprite).copied()
    }

    /// Scripts hold this sprite (`LockAI`, `Freeze`, scripted moves/positions, removed, dead …).
    /// Same as [`Self::set_lock`] with [`LockOwner::Script`].
    /// Script `SetInvisible(pc, on)` (`0x489021`): the AI's sight ignores that hero.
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

    /// Take (`on`) or release `owner`'s hold on this sprite's AI. The AI stays off while any owner
    /// holds it **[inf: the original keeps one script-lock flag; combat reactions are engine-side]**.
    pub fn set_lock(&mut self, sprite: usize, owner: LockOwner, on: bool) {
        if let Some(&i) = self.sprite_npc.get(&sprite) {
            let n = &mut self.npcs[i];
            if on {
                n.locks |= owner as u8;
            } else {
                n.locks &= !(owner as u8);
            }
            n.locked = n.locks != 0;
        }
    }

    /// Alert level and AI state the script natives read for sprite `sprite` (`GetAlertState` #124:
    /// 0 calm, 1 suspicious, 2 alert; `GetAIState` #126: the main state 1..6), `None` while a script
    /// holds the NPC (its own `SetAlertState` / `SetAIState` values stand) **[inf: the mapping of main
    /// states to the 0..2 alert scale]**.
    pub fn script_state(&self, sprite: usize) -> Option<(i32, i32)> {
        let n = &self.npcs[*self.sprite_npc.get(&sprite)?];
        if !self.enabled || n.locks & LockOwner::Script as u8 != 0 {
            return None;
        }
        let alert = match n.main {
            DEFAULT if n.sub == sub::LOOKING_SHADOW || n.meter >= METER_SHADOW => 1,
            DEFAULT => 0,
            WONDERING => 1,
            SEEKING if matches!(n.sub, sub::SEEKING_COMBAT_ALERT | sub::SEEKING_COMBAT_ALERT_REACTIONTIME | sub::LOOKING_DEAD_BODY | sub::AWAKENING_SLEEPER) => 2,
            SEEKING => 1,
            _ => 2,
        };
        Some((alert, n.main as i32))
    }

    /// Whether any owner holds this sprite's AI (false for sprites without AI).
    pub fn is_locked(&self, sprite: usize) -> bool {
        self.sprite_npc.get(&sprite).is_some_and(|&i| self.npcs[i].locked)
    }

    /// A body killed where it lay is news again: `FUN_0048c4d0` puts it back on everybody's list, like
    /// a fresh knock-out. A patrol whose last shared event was this body still passes it by [bin].
    pub fn forget_body(&mut self, sprite: usize) {
        for n in &mut self.npcs {
            n.known.retain(|&k| k != sprite);
        }
    }

    /// Forget `sprite` from every NPC's `known` list (used when a pooled prop is consumed/recycled
    /// or when a netted/knocked-out comrade is freed/woken).
    pub fn forget_known(&mut self, sprite: usize) {
        for n in &mut self.npcs {
            n.known.retain(|&k| k != sprite);
        }
        self.examined.retain(|&(_, b)| b != sprite);
        self.patrols
            .last_event
            .retain(|_, e| !matches!(*e, QueuedEvent::Item(s) | QueuedEvent::Body(s) if s == sprite));
    }

    /// Prune stale entries from `self.npcs[i].known` so guards react again to recycled prop sprites
    /// and comrades that are netted or downed a second time.
    fn prune_known(&mut self, scene: &Scene, i: usize) {
        let seeking = self.seek_queue.contains_key(&self.npcs[i].sprite);
        self.npcs[i].known.retain(|&s| {
            if scene.sprites.get(s).is_some_and(|s| s.kind == SpriteKind::Hero) {
                true // a sighting (`informer_sight`)
            } else if let Some(n) = scene.actions.npcs.get(&s) {
                n.down()
                    || n.netted.is_some()
                    || n.carried_by.is_some()
                    || (scene.sprites.get(s).is_some_and(|sp| sp.hidden) && scene.npc_disabled(s))
                    || (seeking && scene.world.beggars.is_beggar(s))
            } else {
                scene.item_present(s)
            }
        });
    }

    fn next_rand(&mut self) -> u16 {
        self.rng = self.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.rng >> 16) & 0x7fff) as u16
    }

    fn roll(&mut self) -> u8 {
        // `rand() % 100 + 1` (`FUN_00419c50`); an LCG stands in for the CRT rand.
        (self.next_rand() % 100 + 1) as u8
    }

    /// Current view-mode-8 regrowing sight range (`Some(r)`), or `None` in normal view mode 1.
    pub fn sight_regrow_range(&self, sprite: usize) -> Option<u16> {
        self.npc_of(sprite).and_then(|i| sight_regrow(&self.npcs[i]))
    }

    /// 3D point of a sprite's feet (`FUN_0055f290`: lifted onto its projection obstacle).
    pub fn point3(&self, scene: &Scene, si: usize) -> [f32; 3] {
        let s = &scene.sprites[si];
        match s.motion.as_deref() {
            Some(m) => self
                .mover_prism(scene, m)
                .map_or([m.pos.0, m.pos.1, 0.0], |k| self.prisms[k].lift(m.pos)),
            None => [s.pos.0 as f32, s.pos.1 as f32, 0.0],
        }
    }

    /// Projection obstacle under `m`: tries [`Self::prism_under`] at `m.pos`, and during a doorway
    /// / lift transit (`0x46d6a4` [bin]) falls back to the transit endpoint lying in the same area
    /// so crossing a raised layer-0 doorway (e.g. Leicester courtyard z=50) never drops to z=0.
    fn mover_prism(&self, scene: &Scene, m: &crate::orders::Mover) -> Option<usize> {
        let area = Self::ground_area(scene, m);
        if let Some(k) = self.prism_under(area, m.pos) {
            return Some(k);
        }
        let a = area?;
        let tr = m.climb.transit.as_ref()?;
        if tr.end().area == a {
            return self.prism_under(Some(a), tr.end().pos);
        }
        let prev = tr.end_idx().checked_sub(1).and_then(|idx| m.path.get(idx))?;
        (prev.area == a).then(|| self.prism_under(Some(a), prev.pos)).flatten()
    }

    /// Walk area `m` stands on; looked up when a script put him there without one.
    pub fn ground_area(scene: &Scene, m: &crate::orders::Mover) -> Option<usize> {
        m.area.or_else(|| scene.nav.as_ref()?.locate(m.pos, Some(m.layer)))
    }

    /// The projection obstacle someone of walk area `area` stands on at map point `p`
    /// (`sprite+0xec`, `FUN_0057d800`): of the area's obstacles whose top face covers the point, the
    /// highest; `None` = the plain ground at z 0 [bin]. On elevated layers (`layer > 0`, where no
    /// z = 0 ground exists), falls back to the nearest obstacle of the area so narrow climbing
    /// shafts, doorways and walk edges keep their elevation as `Game.exe`'s sticky `sprite+0xec`
    /// does (`0x462aa0` / `0x46d6a4`) [bin].
    pub fn prism_under(&self, area: Option<usize>, p: Vec2) -> Option<usize> {
        let a = area?;
        let list = self.area_prism.get(&a)?;
        let on = |k: &usize| self.prisms.get(*k).is_some_and(|o| perception::point_in_poly(p, &o.screen));
        if let Some(hit) = list.iter().copied().filter(on).max_by(|&x, &y| self.prisms[x].zmax.total_cmp(&self.prisms[y].zmax)) {
            return Some(hit);
        }
        if self.area_elevated.contains(&a) {
            return list
                .iter()
                .copied()
                .filter(|&k| k < self.prisms.len() && !self.prisms[k].screen.is_empty())
                .min_by(|&x, &y| {
                    perception::dist_sq_to_poly(p, &self.prisms[x].screen)
                        .total_cmp(&perception::dist_sq_to_poly(p, &self.prisms[y].screen))
                        .then_with(|| self.prisms[y].zmax.total_cmp(&self.prisms[x].zmax))
                });
        }
        None
    }

    /// 3D point of map point `p` on the ground of walk area `area` (`FUN_0055f290`).
    pub fn lift_in(&self, area: Option<usize>, p: Vec2) -> [f32; 3] {
        self.prism_under(area, p).map_or([p.0, p.1, 0.0], |k| self.prisms[k].lift(p))
    }

    /// Eye point of character `si` by posture (`FUN_00478c20`) [bin].
    pub fn eye_point(&self, scene: &Scene, si: usize) -> [f32; 3] {
        let f = self.point3(scene, si);
        let on_hands = matches!(
            scene.sprites[si].motion.as_deref().and_then(|m| m.climb.legup.as_ref()),
            Some(crate::actions::legup::LegUp::Rider {
                phase: crate::actions::legup::RiderPhase::OnHands,
                ..
            })
        );
        let h = if scene.is_down(si) {
            perception::EYE_LYING
        } else if on_hands {
            perception::EYE_HANDS
        } else if scene.crouched(si) {
            TARGET_CROUCHED
        } else if scene.actions.npcs.get(&si).is_some_and(|n| n.rider) {
            EYE_RIDER
        } else {
            EYE_STANDING
        };
        [f[0], f[1], f[2] + h]
    }

    /// The current view of NPC `i` (`FUN_00486fa0` cone update: mode-8 wasp regrowth `0x487192`,
    /// tracking ×0.7/×1.4, rider `vfunc 0xf4` range ×1.4 & eye +60, drunk `+0x4c0` 4-oscillator
    /// range/angle shrinkage `0x4877ed..0x487973`) [C].
    pub fn view(&self, scene: &Scene, i: usize) -> View {
        let n = &self.npcs[i];
        let f = self.point3(scene, n.sprite);
        let dir = scene.sprites[n.sprite].motion.as_deref().map_or(0, |m| m.dir);
        let base_range = sight_regrow(n).map_or(self.range, |r| f32::from(r).min(self.range));
        let (mut half, mut range) = if n.tracking { (HALF_ANGLE * TRACK_ANGLE, base_range * TRACK_RANGE) } else { (HALF_ANGLE, base_range) };
        let npc_act = scene.actions.npcs.get(&n.sprite);
        // View mode 4 of posture 0x13 (`0x486fa0`): half the circle, straight ahead [C].
        let bent = npc_act.is_some_and(|x| x.bent);
        if bent {
            (half, range) = (archery::BENT_HALF_ANGLE, base_range);
        }
        let rider = npc_act.is_some_and(|x| x.rider);
        if rider {
            range *= TRACK_RANGE;
        }
        let drunk = npc_act.map_or(0, |x| x.drunk);
        if drunk > 0 {
            // `FUN_00486fa0` (`0x487805..0x487973`): four phase accumulators modulo 2π advance per
            // tick by (0.1, 0.07634, 0.12321, 0.04546); range *= 1 − 0.01·drunk·(0.1·(cos p0 + sin p1) + 0.6),
            // half_angle *= 1 − 0.01·drunk·(0.1·(sin p2 + cos p3) + 0.2), clamped ≤ 0.95 [C].
            let t = scene.actions.now as f64;
            let p0 = (t * 0.1) % std::f64::consts::TAU;
            let p1 = (t * 0.076_34) % std::f64::consts::TAU;
            let p2 = (t * 0.123_21) % std::f64::consts::TAU;
            let p3 = (t * 0.045_46) % std::f64::consts::TAU;
            let d = f64::from(drunk) * 0.01;
            range *= (1.0 - d * ((p0.cos() + p1.sin()) * 0.1 + 0.6)) as f32;
            half = (half * (1.0 - d * ((p2.sin() + p3.cos()) * 0.1 + 0.2)) as f32).min(0.95);
        }
        let eye_z = if rider { EYE_RIDER } else { EYE_STANDING };
        View {
            eye: [f[0], f[1], f[2] + eye_z],
            angle: dir as f32 * std::f32::consts::TAU / 16.0 + if bent { 0.0 } else { n.head },
            half_angle: half,
            range,
        }
    }

    /// Visibility score (0..1) of sprite `h` for NPC `i` (`FUN_00489680` geometry + `FUN_00489d00`).
    pub fn visibility(&self, scene: &Scene, i: usize, h: usize) -> f32 {
        // View mode 0 (off) while flailing at wasps (`0x410b93`) or trapped under a net (`0x410bde`) [C].
        if matches!(self.npcs[i].sub, sub::WASP_IN_ARMOUR | sub::UNDER_NET) {
            return 0.0;
        }
        // `FUN_00489680` `0x489710..0x4897a4`: nobody outdoors sees into or out of a building
        // interior (same-building indoor sightings go through `ai::house`) [bin].
        let sp = &scene.sprites[h];
        if scene.sprites[self.npcs[i].sprite].motion.as_deref().is_some_and(|m| m.climb.inside)
            || sp.motion.as_deref().is_some_and(|m| m.climb.inside)
        {
            return 0.0;
        }
        let v = self.view(scene, i);
        let t = self.point3(scene, h);
        let crouched = scene.crouched(h);
        if scene.ambush_posture(h) {
            // Mission-start pose 134 / 136 = posture 0x15 / 0x16 (`FUN_004a1450`): `FUN_00489680`
            // returns 0 for postures 0x15..0x17, so nobody sees him until he leaves it [bin].
            return 0.0;
        }
        if let Some(b) = scene.bush_hidden(h) {
            // Inside a bush (orders 134–136): only a guard fighting him at close range, or one
            // looking at that very bush (`ambush`), sees him **[inf]**.
            let hp_map = sp.motion.as_deref().map_or((0.0, 0.0), |m| m.pos);
            let d_ground = dist(self.pos(scene, i), hp_map);
            let in_combat = self.npcs[i].main == ATTACKING && self.npcs[i].target == Some(h) && d_ground <= 60.0;
            let checking = self.checked_bush(scene, i) == Some(b) && d_ground <= ambush::AMBUSH_FIND_DIST;
            if !in_combat && !checking {
                return 0.0;
            }
        }
        let forest_friendly = self.forest && !self.sheriff_side(scene, i);
        if !forest_friendly && sp.kind == SpriteKind::Hero {
            let hp_map = sp.motion.as_deref().map_or((sp.pos.0 as f32, sp.pos.1 as f32), |m| m.pos);
            let h_layer = sp.motion.as_deref().map(|m| m.layer);
            if crouched
                && !sp.motion.as_deref().is_some_and(|m| m.running)
                && scene.is_in_bush(hp_map, h_layer)
            {
                let d_ground = dist(self.pos(scene, i), hp_map);
                let in_combat = self.npcs[i].main == ATTACKING && self.npcs[i].target == Some(h) && d_ground <= 60.0;
                if d_ground > 20.0 && !in_combat {
                    return 0.0;
                }
            }
        }
        let on_hands = matches!(
            sp.motion.as_deref().and_then(|m| m.climb.legup.as_ref()),
            Some(crate::actions::legup::LegUp::Rider {
                phase: crate::actions::legup::RiderPhase::OnHands,
                ..
            })
        );
        let tz = if scene.is_down(h) {
            perception::TARGET_LYING
        } else if on_hands {
            perception::EYE_HANDS
        } else if crouched {
            TARGET_CROUCHED
        } else {
            TARGET_HEIGHT
        };
        let filter_patches = self.prisms.len() == scene.level.obstacles.len();
        let cart_prisms: Vec<Prism> = if scene.world.carts.carts.is_empty() {
            Vec::new()
        } else {
            scene.world.carts.sight_obstacles().iter().map(Prism::new).collect()
        };
        let enabled = |k: usize| !filter_patches || scene.world.patches.is_obstacle_enabled(k);
        let target = [t[0], t[1], t[2] + tz];
        // `FUN_0048db80`: the reach on the target's plane, longer at night when the cone covers a
        // visible lamp. The score below still divides by the plain range `+0x6cc` [bin].
        let plane = sp.motion.as_deref().and_then(|m| self.mover_prism(scene, m)).map(|p| &self.prisms[p]);
        let eye_height = plane.map_or(v.eye[2], |p| p.height_above_top(v.eye));
        let mut reach = perception::plane_reach(v.range, eye_height);
        if matches!(scene.mission.mode, 2 | 4) && reach > 0.0 && reach < RANGE_DAY {
            let layer = plane.and(sp.motion.as_deref()).map_or(0, |m| m.layer);
            let probes = perception::light_probes(&v, reach, |x, y| plane.map_or(0.0, |p| p.top.at(x, y)));
            let lit = |c: (f32, f32)| {
                let mut at = self.lift_in(scene.nav.as_ref().and_then(|n| n.locate(c, Some(layer))), c);
                at[2] += 0.1;
                perception::line_of_sight_if(&self.prisms, enabled, &cart_prisms, v.eye, at)
            };
            reach = perception::lit_effective_range(
                &probes,
                perception::lamps(&scene.level, scene.mission.mode, layer),
                lit,
                reach,
                RANGE_DAY,
            );
        }
        // `FUN_00489680` (`0x4897aa..0x489809`) → `FUN_0048a350`: side-0 observers in forest
        // levels use a 0/1 test: within `range`, close bypass (`d² < 50²` and `|delta - dot·fwd|²
        // >= dot`), else front half-plane (`dot >= 0`), within plane reach (`FUN_0048db80`), and
        // line of sight (`FUN_004eff80`) [bin].
        if forest_friendly {
            let dx = t[0] - v.eye[0];
            let dy = (t[1] - v.eye[1]) * Y_STRETCH;
            let d2 = dx * dx + dy * dy;
            if d2 > v.range * v.range {
                return 0.0;
            }
            let f = v.forward();
            let dot = dx * f.0 + dy * f.1;
            if d2 < 2500.0 {
                let rx = dx - dot * f.0;
                let ry = dy - dot * f.1;
                if rx * rx + ry * ry >= dot {
                    return 1.0;
                }
            }
            if dot < 0.0 || d2 > reach * reach {
                return 0.0;
            }
            return if perception::line_of_sight_if(&self.prisms, enabled, &cart_prisms, v.eye, target) {
                1.0
            } else {
                0.0
            };
        }
        let seen = v.sees_point_reach_if(&self.prisms, enabled, &cart_prisms, target, reach);
        match seen {
            // `FUN_00489d00`: the 60 px rule tests the ground vector (x, y·1.743) only [C].
            Some(_) if (t[0] - v.eye[0]).powi(2) + ((t[1] - v.eye[1]) * Y_STRETCH).powi(2) <= perception::NEAR2 => 1.0,
            Some(d) => perception::distance_score(d, v.range),
            None => 0.0,
        }
    }

    /// One 40 ms tick, before the movers step (`tick` = the clock after this step).
    pub fn step(&mut self, scene: &mut Scene, tick: u64) {
        self.events.clear();
        self.radio_barks.clear();
        // Restore drunk walk anim `143` back to `WALK` (`6`) before `Mover::step` so `Mover::step`
        // keeps advancing `frame` / `frame_tick` without resetting the cycle; `step_actions` swaps
        // the displayed anim/group back to `143` right after `Mover::step`.
        for s in &mut scene.sprites {
            if let Some(m) = s.motion.as_deref_mut()
                && m.anim == crate::actions::ids::DRUNK_WALK
                && m.is_moving()
                && !m.running
                && m.climb.transit.is_none()
                && m.climb.shaft.is_none()
            {
                m.anim = crate::anim::ids::WALK;
            }
        }
        if !self.enabled || scene.nav.is_none() {
            return;
        }
        let heroes: Vec<usize> = (0..scene.sprites.len())
            .filter(|&i| scene.sprites[i].kind == SpriteKind::Hero && !scene.sprites[i].hidden && !scene.hero_down(i))
            .collect();
        self.form_patrols(scene, tick);
        self.update_fights(scene);
        self.stimuli(scene, tick);
        self.prune_phalanx(scene);
        self.prune_archery(scene);
        self.straighten_archers(scene);
        for i in 0..self.npcs.len() {
            let si = self.npcs[i].sprite;
            // Only skip truly absent/hidden sprites. An NPC crossing a `BuildingDoor` has
            // `climb.inside == true` and `hidden == true` while traversing the interior
            // (`Game.exe` `FUN_0051b2a0` [bin]); skipping it here freezes its patrol mid-door.
            let climb_inside = scene.sprites[si].motion.as_deref().is_some_and(|m| m.climb.inside);
            if scene.sprites[si].hidden && !climb_inside {
                self.release_seek_sprite(si);
                continue;
            }
            // A downed or carried NPC releases its `RHSeekPoint` reservation so other searchers
            // can still inspect it (a dead/tied searcher never resumes).
            if scene.npc_disabled(si) {
                self.release_seek_sprite(si);
                self.queued_events.remove(&si);
                if self.npcs[i].role == Role::Civilian {
                    self.civilian_out_cold(scene, i);
                }
                continue;
            }
            // A combat hold (hit reaction) keeps the NPC's state: it fights on afterwards.
            if self.npcs[i].locks == LockOwner::Combat as u8 {
                continue;
            }
            self.patrol_tick(scene, i, tick);
            if self.npcs[i].locked {
                if self.npcs[i].sub != sub::SCRIPT_DRIVEN {
                    self.release_seek_sprite(si);
                    let n = &mut self.npcs[i];
                    (n.sub, n.main, n.prog, n.goal, n.tracking, n.head) = (sub::SCRIPT_DRIVEN, DEFAULT, VecDeque::new(), None, false, 0.0);
                }
                // Held by a script, he still watches and hears (`FUN_00487d00` + `FUN_00410620`).
                if self.perception
                    && self.npcs[i].role != Role::Friendly
                    && self.npcs[i].locks == LockOwner::Script as u8
                    && self.script_watch.contains_key(&si)
                    && !climb_inside
                {
                    self.prune_known(scene, i);
                    self.perceive(scene, i, &heroes, tick);
                    self.perceive_bodies(scene, i, tick);
                }
                continue;
            }
            // `SetAIState(npc, 7)` keeps the NPC in SCRIPT-DRIVEN after the script lets go of it;
            // any other SCRIPT-DRIVEN NPC was only locked and goes back to its route.
            let held = self.npcs[i].sub == sub::SCRIPT_DRIVEN && self.script_hold.contains(&si);
            if self.npcs[i].sub == sub::SCRIPT_DRIVEN && !held {
                self.resume(scene, i);
            }
            // Replay events queued while a script held him (`FUN_0048a980` `0x48ad1f..0x48aee5`) [bin].
            if let Some(events) = self.queued_events.remove(&si) {
                for e in events {
                    self.handle_event(scene, i, e.ev, e.relayed, tick);
                }
            }
            // Scroll hand-over (`FUN_0048be40` `+0x500 != 0`: elements `0x7f` LockAI + `0x1b`
            // TurnTo + `0x80` UnlockAI): while a hero approaches to take a scroll from this NPC
            // (and the NPC is not in combat), halt and face the hero until the hand-over finishes [C].
            if let Some((hero, target_npc)) = scene.world.beggars.take_pending
                && target_npc == si
                && self.npcs[i].main < ATTACKING
                && !scene.npc_busy(si)
            {
                scene.npc_cancel_glance(si);
                self.halt(scene, i);
                if matches!(self.npcs[i].sub, sub::GOTOROUTE | sub::ENROUTE) {
                    self.npcs[i].goal = None;
                }
                self.face_point(scene, i, scene.feet_of(hero));
                continue;
            }
            // View mode 8 (`FUN_00486fa0` `0x487192..0x4871bb`): after `EVENT-WASP-AWAY`, regrow
            // sight range from 5 by +8/tick until reaching `self.range`, then return to mode 1 [C].
            if let Some(cur) = sight_regrow(&self.npcs[i]) {
                let next = cur.saturating_add(WASP_REGROW_STEP);
                if f32::from(next) >= self.range {
                    set_sight_regrow(&mut self.npcs[i], 0);
                } else {
                    set_sight_regrow(&mut self.npcs[i], next);
                }
            }
            // An NPC crossing a building interior (`climb.inside`, hidden) neither sees nor hears
            // the outside world: it only advances its route until it walks out again. The
            // original's sight tick runs only for an observer not flagged out of the world
            // (`FUN_00487d00` `0x487f2b..`: vcall `+0x48` == 0 and byte `+0x1ce` == 0) [C]; that
            // this is the flag set inside a `FARM` building is **[inf]**.
            // It does see who is in the same building ([`house`]).
            if climb_inside {
                if self.perception && self.perceive_indoors(scene, i, tick) {
                    continue;
                }
                if !scene.npc_busy(si) {
                    self.behave(scene, i, tick);
                }
                continue;
            }
            if self.perception && self.npcs[i].role != Role::Friendly {
                self.prune_known(scene, i);
                self.perceive(scene, i, &heroes, tick);
                self.perceive_bodies(scene, i, tick);
                self.perceive_beggars(scene, i, tick);
                self.perceive_items(scene, i, tick);
                // No "sees a comrade fighting" check: Game.exe never posts
                // `EVENT-SEESFRIENDINTROUBLE` (0xc), and its soldier / civilian routers have no
                // case for it [bin] (notes/ai.md, Round 41). Guards join a fight through the
                // victim's hit cry, the alert call and ENEMY-NEAR instead.
                self.check_squad(scene, i, tick);
            }
            if self.perception {
                self.perceive_foes(scene, i, tick);
            }
            if self.npcs[i].sub == sub::SCRIPT_DRIVEN && self.script_hold.contains(&si) {
                continue; // waits for the script (`SetAIState` 7); events above still reach it
            }
            if scene.npc_busy(si) {
                continue; // striking, shooting, kneeling: the action runs its course
            }
            self.behave(scene, i, tick);
        }
        self.step_back_from_parapet(scene);
    }

    // ------------------------------------------------------------------ perception

    /// Sight half of the human tick (`FUN_00487d00` → `FUN_00488f60` per seen human).
    ///
    /// Per tick, `meter += Σ floor(raw * 20.0)` over the humans in view (`FUN_00487d00` `0x488258`:
    /// `fmul [0x6774a0]` = 20.0 normal, `0x488250`: `fmul [0x677568]` = 200.0 when lookout posture
    /// `0x13` sets `[ebx+0x654] == 1`) **[C]**, where `raw` from `FUN_00488f60` is:
    /// - enemy soldier seeing a PC: `V × 2 × s / 100` (`V` = profile `+0x92` forest / `+0x90`
    ///   town; recomputed every 2 ticks and reused in between, so it counts every tick);
    /// - civilians on the sheriff's side: the same ([`informer`]); other civilians: `16 × s` (recomputed every 16 ticks, reused in between)
    ///   **[C]**; the engine recomputes every tick **[inf: same rate, finer sampling]**;
    /// - `s` = `FUN_00489680`: distance score × 0.5 for a crouched target (posture 10, no
    ///   movement factor), else × the movement factor (walk 3, run 20, bow 2, idle 1).
    ///
    /// Meter ≥ 1000, or a guard in SEEKING (main state > 2) with a non-zero sum, posts
    /// `EVENT-VIEW` and resets the meter. Without input the meter loses 1 on mission ticks that
    /// are multiples of 20. `EVENT-SEES-SHADOW` fires when a hero's value is non-zero while the
    /// meter is ≥ 100, on the rising edge of that condition (`FUN_00488e00`).
    fn perceive(&mut self, scene: &mut Scene, i: usize, heroes: &[usize], tick: u64) {
        let role = self.npcs[i].role;
        let sheriff = self.sheriff_side(scene, i);
        let mut added_input = false;
        {
            let me = self.pos(scene, i);
            let mut input = 0.0;
            let mut best: Option<(f32, usize)> = None;
            let mut fighter: Option<usize> = None;
            let mut seen: Vec<usize> = Vec::new();
            let observer = self.npcs[i].sprite;
            // `FUN_00488f60` case 0: a man the player has not made out yet (`+8`, the grey silhouette)
            // does not see heroes either, unless he is indoors (`FUN_00485e60`) [bin].
            let unknown = self.reveals && scene.is_blipped(observer) && self.outdoors(scene, i);
            for &h in heroes.iter().filter(|_| !unknown) {
                if self.invisible.contains(&h) || perception::disguise_hides(scene, observer, h) {
                    continue;
                }
                let score = self.visibility(scene, i, h);
                if score <= 0.0 {
                    continue;
                }
                perception::note_disguise_change(scene, observer, h);
                if fighter.is_none() && self.has_opponents(scene, h) {
                    fighter = Some(h);
                }
                let hs = &scene.sprites[h];
                let mv = hs.motion.as_deref();
                let crouched = scene.crouched(h);
                let moving = mv.is_some_and(|m| m.is_moving());
                let running = mv.is_some_and(|m| m.is_moving() && m.running);
                // `FUN_00489680`: posture 10 (crouched) returns score × 0.5 before the movement
                // switch; otherwise movement/sub-posture `+0x144`: {2,8,0xe} ×3, {3,9} ×20,
                // {4,5,6} (bow stance) ×2, {7,10,11} (sword stance) ×1.5, else ×1 [C].
                let in_melee = self.has_opponents(scene, h);
                let mult = perception::movement_vis_mult(crouched, moving, running, hs.anim, in_melee);
                let hp_map = mv.map_or((hs.pos.0 as f32, hs.pos.1 as f32), |m| m.pos);
                let h_layer = mv.map(|m| m.layer);
                let bush = if !crouched && !running && scene.is_in_bush(hp_map, h_layer) && dist(me, hp_map) > 40.0 {
                    0.25
                } else {
                    1.0
                };
                let suspicious = if sheriff
                    && scene
                        .actions
                        .heroes
                        .get(&h)
                        .is_some_and(|hero| hero.carrying.is_some())
                {
                    CARRY_SUSPICION_MULTIPLIER
                } else {
                    1.0
                };
                let s = if self.forest && !sheriff {
                    // `0x4897aa..0x489809`: returns `FUN_0048a350` (0 / 1) directly, skipping
                    // crouch, movement and bush multipliers [bin].
                    score
                } else {
                    score * mult * bush * suspicious
                };
                let raw = if sheriff {
                    let vis = hero_visibility(&hs.label, self.forest);
                    vis * 2.0 * s / 100.0
                } else {
                    16.0 * s
                };
                // `FUN_00487d00` (`0x488258`): multiply by 20.0 (normal) before `_ftol()` [C].
                let lookout = if scene.npc_bent(self.npcs[i].sprite) { PERCEPTION_LOOKOUT_MULT } else { PERCEPTION_MULT };
                let value = (raw * lookout).floor();
                input += value;
                if value > 0.0 {
                    seen.push(h);
                }
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, h));
                }
            }
            if sheriff && role == Role::Civilian {
                self.npcs[i].score = best.map_or(0.0, |b| b.0);
                self.informer_sight(scene, i, &seen, input, tick);
                return;
            }
            if self.npcs[i].main == FLEEING {
                // Heroes do not frighten civilians unless they fight (`0x40d244`) [bin].
                let enemy = if role == Role::Civilian { fighter } else { best.map(|b| b.1) };
                let at = enemy.map(|h| scene.feet_of(h));
                self.npcs[i].score = best.map_or(0.0, |b| b.0);
                if let Some(at) = at.filter(|_| role == Role::Guard) {
                    self.npcs[i].last_seen = at;
                }
                self.sight_in_flight(scene, i, at, tick);
                return;
            }
            // `0x40d440`: a hero with melee opponents makes a civilian run at once, without a report [bin].
            if role == Role::Civilian
                && !self.npcs[i].locked
                && matches!(self.npcs[i].main, DEFAULT | WONDERING)
                && let Some(h) = fighter
                && self.allow(i, Some(h), filter::event::VIEW)
            {
                self.npcs[i].meter = 0.0;
                self.flee_from(scene, i, Some(scene.feet_of(h)), flee::RUNS, tick);
                return;
            }
            let n = &mut self.npcs[i];
            n.score = best.map_or(0.0, |b| b.0);
            // Shadow flag (`FUN_00488e00`, item `+0xc`): value ≠ 0 while the meter is ≥ 100.
            let was_shadow = n.idle_ticks & SHADOW_FLAG != 0;
            let shadow = input > 0.0 && n.meter >= METER_SHADOW;
            n.idle_ticks = if shadow { n.idle_ticks | SHADOW_FLAG } else { n.idle_ticks & !SHADOW_FLAG };
            if let Some((_, h)) = best {
                let hp = scene.sprites[h].motion.as_deref().map_or((0.0, 0.0), |m| m.pos);
                // Seeking / attacking / menacing soldiers react at once (`FUN_004887a0`: state > 2).
                if role == Role::Guard && n.main >= SEEKING && (n.main != SEEKING || input > 0.0) {
                    if n.main == MENACING {
                        self.on_view(scene, i, h, tick);
                        return;
                    }
                    if n.main == SEEKING || n.target.is_none() {
                        n.last_seen = hp;
                        n.lost = 0;
                        self.on_view(scene, i, h, tick);
                        return;
                    }
                    let cur = n.target.unwrap();
                    let cur_ok = cur == h || (!scene.sprites[cur].hidden && !scene.hero_down(cur) && self.visibility(scene, i, cur) > 0.0);
                    if cur == h {
                        let n = &mut self.npcs[i];
                        n.last_seen = hp;
                        n.lost = 0;
                    } else if !cur_ok {
                        let n = &mut self.npcs[i];
                        n.target = Some(h);
                        n.last_seen = hp;
                        n.lost = 0;
                        self.face_point(scene, i, hp);
                    }
                    return;
                }
                if role == Role::Guard && shadow && !was_shadow && !self.npcs[i].locked {
                    self.on_shadow(scene, i, h, hp, tick);
                }
                let n = &mut self.npcs[i];
                if input > 0.0 {
                    added_input = true;
                    n.meter += input;
                    if n.meter >= METER_VIEW {
                        n.meter = 0.0;
                        self.on_view(scene, i, h, tick);
                    }
                }
            }
        }
        // Decay: −1 on mission ticks that are multiples of 20 when nothing added input.
        if !added_input && tick.is_multiple_of(20) {
            let n = &mut self.npcs[i];
            n.meter = (n.meter - 1.0).max(0.0);
        }
        // Hearing (guards only, every 3 ticks while not in state 4, `FUN_0048cec0`).
        // Script-held guards with `ScriptWatch` still hear and route through `FUN_00410620` [bin].
        if self.npcs[i].locked && self.script_watching(scene, i).is_none() {
            return;
        }
        if role == Role::Guard && tick.is_multiple_of(3) {
            if self.npcs[i].main >= ATTACKING {
                self.npcs[i].heard = false;
                return;
            }
            let me = self.point3(scene, self.npcs[i].sprite);
            let mut heard: Option<(f32, Vec2, usize)> = None;
            for &h in heroes {
                let Some(m) = scene.sprites[h].motion.as_deref() else { continue };
                let p = self.point3(scene, h);
                let mut r = perception::walk_noise(m.is_moving(), m.running, self.materials.at((m.pos.0, m.pos.1)));
                if m.crouched && m.is_moving() {
                    r *= 0.5;
                }
                let s = perception::hear(me, p, r, 0.0);
                if s > 0.0 && heard.is_none_or(|b| s > b.0) {
                    heard = Some((s, m.pos, h));
                }
            }
            let rising = heard.is_some() && !self.npcs[i].heard;
            self.npcs[i].heard = heard.is_some();
            // `EVENT-HEAR` (2) through the script filter: a dropped one is not reacted to.
            if let Some((_, at, h)) = heard
                && rising
                && self.allow(i, Some(h), filter::event::HEAR)
            {
                // `FUN_00488a40` posts the event when the hero starts to be heard (`0x488aba`), type
                // 3, or 0xd while he has melee opponents (`0x488ad9`) [bin].
                let ty = if self.has_opponents(scene, h) { crate::actions::noise_type::FIGHT_STEPS } else { crate::actions::noise_type::FOOTSTEPS };
                let ev = QueuedEvent::Noise { pos: at, ty, radius: 0.0 };
                if self.npcs[i].locked {
                    self.queue_script_event(self.npcs[i].sprite, ev);
                    return;
                }
                self.handle_event(scene, i, ev, false, tick);
            }
        }
    }

    fn on_shadow(&mut self, scene: &mut Scene, i: usize, h: usize, at: Vec2, tick: u64) {
        if self.npcs[i].main != DEFAULT || !self.allow(i, Some(h), filter::event::SEES_SHADOW) {
            return;
        }
        self.handle_event(scene, i, QueuedEvent::Shadow { hero: h, pos: at }, false, tick);
    }

    /// Reaction time scaled by intelligence (`FUN_00438620(base)`):
    /// `floor(base · (100 − intel) · 0.01 · m + 1)` with the raw profile `+0x32` and `m` = 2 for an
    /// enemy on Easy or Hard, 1 on Normal; merry men in a forest mission take 3 ticks [bin].
    fn reaction_ticks(&self, scene: &Scene, i: usize, base: u64) -> u64 {
        let si = self.npcs[i].sprite;
        let rider = scene.actions.npcs.get(&si).is_some_and(|x| x.rider);
        let enemy = scene.is_enemy_soldier(si);
        if !enemy && self.forest && !rider {
            return 3;
        }
        let m = if enemy && matches!(scene.difficulty(), 0 | 2) { 2.0 } else { 1.0 };
        (base as f32 * (100.0 - f32::from(scene.soldier_raw_intel(si))) * 0.01 * m + 1.0).max(1.0) as u64
    }

    /// Soldier reaction to a typed noise (`FUN_00433830`, Game.exe noise types in
    /// [`crate::actions::noise_type`]) [bin]:
    /// - 1 / 2 / 9 (net, arrow impact, purse): only in DEFAULT → `(2, 0x1d)`, look for 50 ticks and
    ///   go back to duty; 0xb / 0xc (script `MakeNoise`): the same, `70 + rand() % 60` ticks;
    /// - 10 (whistle): curiosity 0 → `(3, 0x52)` look for 60 ticks, side glance, duty; else
    ///   `(2, 0x42)` → `(2, 0x43)`, then curiosity >= 2 searches around the spot
    ///   ([`Self::behave_noise`]);
    /// - 3 / 0xd (footsteps), 7 (cry), 8 (netted wriggle; ignored by riders and in 0x52), unless the
    ///   substate is a money / ale reaction (0x29..=0x34) or already 0x47 / 0xf8: `(3, 0xf8)` where
    ///   he stands, then 0x47 and the walk 0x48 — or only a look if he keeps his post;
    /// - a guard already SEEKING (not 0xfc, profile tier ≠ 1) turns to a whistle, step or cry and
    ///   walks there at once (0x47, 1 tick) — if it gets his [`attention`] at all: a searching guard
    ///   only minds the steps of a fighting hero, a guard who was shot minds no noise;
    /// - 0 / 4 / 5 / 6 (projectile impact, startled animals) and engine-only noises: nothing.
    fn hear_noise(&mut self, scene: &mut Scene, i: usize, pos: Vec2, ty: u8, tick: u64) {
        use crate::actions::noise_type as nt;
        if ty == nt::NONE {
            return;
        }
        // `0x43383a` / `0x43384d`.
        let rank = if ty == nt::FIGHT_STEPS { attention::FIGHT_STEPS } else { attention::NOISE };
        if !self.attends(i, rank) {
            return;
        }
        self.attention.insert(i, rank);
        let (main, sub) = (self.npcs[i].main, self.npcs[i].sub);
        let si = self.npcs[i].sprite;
        let officer = scene.soldier_tier(si) == Some(1);
        let (state, s, wait, turn) = match ty {
            nt::NET_LANDING | nt::ARROW_IMPACT | nt::PURSE if main == DEFAULT => {
                (WONDERING, sub::WONDERING_WATCHING, NOISE_LOOK_TICKS, true)
            }
            nt::SCRIPT_400 | nt::SCRIPT_500 if main == DEFAULT => {
                (WONDERING, sub::WONDERING_WATCHING, 70 + u64::from(self.next_rand() % 60), true)
            }
            nt::WHISTLE if scene.soldier_curiosity(si) == 0 => (SEEKING, sub::SEEKING_JUST_WATCHING, NOISE_WATCH_TICKS, true),
            nt::WHISTLE if main != SEEKING || officer => (WONDERING, sub::HEARD_WHISTLING, self.reaction_ticks(scene, i, 50), false),
            nt::WHISTLE => (SEEKING, sub::SEEKING_HEARDSTEPS_REACTIONTIME, 1, true),
            nt::FOOTSTEPS | nt::FIGHT_STEPS | nt::CRY | nt::NET_WRIGGLE => {
                if ty == nt::NET_WRIGGLE
                    && (sub == sub::SEEKING_JUST_WATCHING || scene.actions.npcs.get(&si).is_some_and(|x| x.rider))
                {
                    return;
                }
                if (0x29..=0x34).contains(&sub)
                    || matches!(sub, sub::SEEKING_HEARDSTEPS_REACTIONTIME | sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME)
                {
                    return;
                }
                if main != SEEKING || sub == 0xfc || officer {
                    let wait = if ty != nt::CRY && main == DEFAULT { self.reaction_ticks(scene, i, 60) } else { 1 };
                    (SEEKING, sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME, wait, false)
                } else {
                    (SEEKING, sub::SEEKING_HEARDSTEPS_REACTIONTIME, 1, true)
                }
            }
            _ => return,
        };
        self.release_seek_sprite(si);
        self.halt(scene, i);
        if turn {
            self.face_point(scene, i, pos);
        }
        let n = &mut self.npcs[i];
        (n.last_seen, n.body, n.body_meter, n.head) = (pos, None, 0.0, 0.0);
        self.set(i, state, s, tick + wait);
    }

    /// Noise substates in `behave` (`FUN_00424d50`, case label = substate − 4) [bin]; true when
    /// handled. A soldier who sees an officer asks him first, an officer sends a man ([`dispatch`]).
    fn behave_noise(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        if self.npcs[i].role == Role::Civilian {
            return false;
        }
        let (cur, at) = (self.npcs[i].sub, self.npcs[i].last_seen);
        let timed_out = tick >= self.npcs[i].until;
        let si = self.npcs[i].sprite;
        let officer = scene.soldier_tier(si) == Some(1);
        match cur {
            sub::SEEKING_JUST_WATCHING if timed_out => {
                let left = self.next_rand() & 1 == 0;
                self.npcs[i].head = if left { -LOOK_SIDE } else { LOOK_SIDE };
                let started = scene.npc_side_glance(si, left, true);
                let until = if started { 0 } else { tick + SEEK_LOOK_TICKS };
                self.set(i, SEEKING, sub::SEEKING_JUST_WATCHING_SIDEWARDS, until);
            }
            // Case 0x4f: an officer now looks for a man to send.
            sub::SEEKING_JUST_WATCHING_SIDEWARDS if timed_out && officer => self.look_for_man(scene, i, tick),
            sub::SEEKING_JUST_WATCHING_SIDEWARDS | sub::APPLE_SAUCE_IN_THE_VISOR if timed_out => self.resume(scene, i),
            sub::HEARD_WHISTLING if timed_out => {
                self.face_point(scene, i, at);
                self.set(i, WONDERING, sub::WATCHING_WHISTLING, tick + NOISE_WATCH_TICKS);
            }
            sub::WATCHING_WHISTLING if timed_out => {
                let curiosity = scene.soldier_curiosity(si);
                if curiosity < 2 {
                    self.resume(scene, i);
                } else if officer && self.sends_men(scene, i) {
                    // An enterprising officer without men goes himself.
                    self.look_for_man(scene, i, tick);
                } else if officer || !self.ask_officer(scene, i, tick) {
                    let radius = u32::from(curiosity - 2) * 400 / 98;
                    let flags = SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_WALK;
                    self.start_seek_search_with_flags(scene, i, at, radius as f32, flags, tick);
                }
            }
            sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME if timed_out => {
                self.face_point(scene, i, at);
                // Case 0xf4: an officer stays if he has men or the noise is over 100 px away.
                let stays = if officer {
                    dist(self.pos(scene, i), at) > 100.0 || !self.patrol_men(i).is_empty()
                } else {
                    scene.soldier_keeps_post(si)
                };
                let next = if stays { sub::SEEKING_JUST_WATCHING } else { sub::SEEKING_HEARDSTEPS_REACTIONTIME };
                self.set(i, SEEKING, next, tick + NOISE_WATCH_TICKS);
            }
            sub::SEEKING_HEARDSTEPS_REACTIONTIME if timed_out && self.ask_officer(scene, i, tick) => {}
            sub::SEEKING_HEARDSTEPS_REACTIONTIME if timed_out => {
                self.set(i, SEEKING, sub::SEEKING_HEARDSTEPS, tick + NOISE_WALK_TICKS);
                self.go(scene, i, at, false);
            }
            sub::SEEKING_HEARDSTEPS if timed_out || !self.moving(scene, i) => {
                // Case 0x44: a search of radius 0 from where he stands, i.e. the 4-way look only.
                let here = self.pos(scene, i);
                self.halt(scene, i);
                self.start_seek_search_with_flags(scene, i, here, 0.0, SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_WALK, tick);
            }
            sub::SEEKING_JUST_WATCHING
            | sub::SEEKING_JUST_WATCHING_SIDEWARDS
            | sub::APPLE_SAUCE_IN_THE_VISOR
            | sub::HEARD_WHISTLING
            | sub::WATCHING_WHISTLING
            | sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME
            | sub::SEEKING_HEARDSTEPS_REACTIONTIME
            | sub::SEEKING_HEARDSTEPS => {}
            _ => return false,
        }
        true
    }

    /// Whether a script-held NPC `i` can watch/hear under [`ScriptWatch`] (locked only by
    /// `LockOwner::Script`, visible, outdoors, and not disabled).
    fn script_watching(&self, scene: &Scene, i: usize) -> Option<ScriptWatch> {
        let n = &self.npcs[i];
        if n.locks != LockOwner::Script as u8 {
            return None;
        }
        let si = n.sprite;
        if scene.npc_disabled(si)
            || scene.sprites[si].hidden
            || scene.sprites[si].motion.as_deref().is_some_and(|m| m.climb.inside)
        {
            return None;
        }
        self.script_watch.get(&si).copied()
    }

    /// Route an event for a script-held NPC through [`ScriptWatch`] (`FUN_00410620`) [bin]:
    /// `Drop` loses it, `Queue` appends to `queued_events`, `React` also breaks out of the script.
    fn queue_script_event(&mut self, si: usize, ev: QueuedEvent) -> bool {
        self.queue_event(si, ev, false)
    }

    fn queue_event(&mut self, si: usize, ev: QueuedEvent, relayed: bool) -> bool {
        use QueuedEvent as E;
        let Some(&watch) = self.script_watch.get(&si) else {
            return false;
        };
        match watch {
            ScriptWatch::Drop => return false,
            ScriptWatch::Walk if ev != E::Stop => {}
            ScriptWatch::Queue => {}
            ScriptWatch::React | ScriptWatch::Walk => self.script_breaks.push(si),
        }
        let q = self.queued_events.entry(si).or_default();
        if matches!(ev, E::View(_) | E::Body(_) | E::Item(_))
            && let Some(slot) = q.iter_mut().find(|e| e.ev == ev)
        {
            slot.relayed |= relayed;
            return true;
        }
        // A newer event of these kinds replaces the last one and moves to the back to keep FIFO order.
        if let Some(k) = q.iter().rposition(|e| match (&e.ev, &ev) {
            (E::Noise { ty: a, .. }, E::Noise { ty: b, .. }) => a == b,
            (E::View(_) | E::Body(_) | E::Item(_), _) => false,
            (a, b) => a.id() == b.id(),
        }) {
            q.remove(k);
        }
        if q.len() < 16 {
            q.push_back(Queued { ev, relayed });
        }
        true
    }

    /// Whether a soldier reacts to Game.exe noise type `ty` (`FUN_00433830`) [bin].
    fn guard_noise_reacts(&self, scene: &Scene, i: usize, ty: u8) -> bool {
        use crate::actions::noise_type as nt;
        let si = self.npcs[i].sprite;
        match ty {
            nt::NET_LANDING | nt::ARROW_IMPACT | nt::PURSE | nt::SCRIPT_400 | nt::SCRIPT_500 => {
                self.npcs[i].main == DEFAULT
            }
            nt::WHISTLE | nt::FOOTSTEPS | nt::FIGHT_STEPS | nt::CRY => true,
            nt::NET_WRIGGLE => {
                self.npcs[i].sub != sub::SEEKING_JUST_WATCHING
                    && !scene.actions.npcs.get(&si).is_some_and(|x| x.rider)
            }
            _ => false,
        }
    }

    /// The dispatcher `FUN_0042e450` for an event that passed the entry (script filter and lock) [bin]:
    /// the main state it needs, then a chance for the patrol to pass it on ([`Self::relay`]) unless
    /// the chief just did (`relayed`), then the reaction.
    fn handle_event(&mut self, scene: &mut Scene, i: usize, ev: QueuedEvent, relayed: bool, tick: u64) {
        let n = &self.npcs[i];
        if n.role != Role::Civilian {
            let open = match ev {
                QueuedEvent::Shadow { .. } => n.main == DEFAULT,
                QueuedEvent::LookThere { .. } => {
                    n.main <= WONDERING
                        || (n.main == SEEKING
                            && matches!(n.sub, sub::SEEKING_JUST_WATCHING | sub::SEEKING_JUST_WATCHING_SIDEWARDS))
                }
                _ => n.main < ATTACKING,
            };
            // `0x410620`: wasps in the armour and the net leave him no ear for anything.
            if !open || matches!(n.sub, sub::WASP_IN_ARMOUR | sub::UNDER_NET) {
                return;
            }
        }
        if relayed || !self.relay(scene, i, ev, tick) {
            self.react(scene, i, ev, tick);
        }
    }

    /// What NPC `i` himself does about `ev`.
    fn react(&mut self, scene: &mut Scene, i: usize, ev: QueuedEvent, tick: u64) {
        match ev {
            QueuedEvent::View(h) => {
                if !scene.sprites[h].hidden && !scene.hero_down(h) && self.npcs[i].main < ATTACKING {
                    self.engage(scene, i, h, tick);
                }
            }
            QueuedEvent::Shadow { pos, .. } => {
                self.halt(scene, i);
                self.face_point(scene, i, pos);
                self.set(i, DEFAULT, sub::LOOKING_SHADOW, tick + 10);
            }
            QueuedEvent::Item(s) => self.on_item(scene, i, s, tick),
            QueuedEvent::Noise { pos, ty, .. } => match self.npcs[i].role {
                Role::Guard if self.npcs[i].main < ATTACKING => self.hear_noise(scene, i, pos, ty, tick),
                // `0x40d690`: civilians mind a victim's cry (type 7), and children (`0x470cc0`,
                // profile `+0x30 == 3`) come to a whistle (type 10) [bin].
                Role::Civilian if self.npcs[i].main <= SEEKING => match ty {
                    crate::actions::noise_type::CRY => self.civilian_hears_cry(scene, i, pos, tick),
                    crate::actions::noise_type::WHISTLE if self.is_child(scene, i) => {
                        self.child_hears_whistle(scene, i, pos, tick);
                    }
                    _ => {}
                },
                _ => {}
            },
            QueuedEvent::Apple { pos } => {
                if self.npcs[i].role == Role::Guard && self.npcs[i].main < ATTACKING {
                    self.on_apple(scene, i, pos, tick);
                }
            }
            QueuedEvent::Body(b) => {
                let still_body = scene.actions.npcs.get(&b).is_some_and(|bn| {
                    (bn.down() || bn.netted.is_some()) && bn.carried_by.is_none() && !scene.sprites[b].hidden
                });
                // Already at a body: this one is kept for later (`0x43445f`, the list `+0x58`).
                let busy = self.npcs[i].body.is_some() && matches!(self.npcs[i].sub, 0x6d..=0x72);
                if still_body && self.npcs[i].main < ATTACKING && !busy {
                    self.on_body_seen(scene, i, b, tick);
                }
            }
            QueuedEvent::LookThere { pos } => {
                // `FUN_00439e70`: no test of his state; only the caller picks whom he calls.
                if self.npcs[i].main > WONDERING {
                    let si = self.npcs[i].sprite;
                    self.release_seek_sprite(si);
                    let o = &mut self.npcs[i];
                    (o.target, o.tracking, o.body, o.body_meter) = (None, false, None, 0.0);
                }
                self.halt(scene, i);
                self.face_point(scene, i, pos);
                let o = &mut self.npcs[i];
                (o.last_seen, o.head) = (pos, 0.0);
                self.set(i, WONDERING, sub::WONDERING_WATCHING, tick + LOOK_THERE_TICKS);
            }
            QueuedEvent::Shot { pos, layer } => self.on_shot(scene, i, pos, layer, tick),
            QueuedEvent::Stop => {
                if matches!(self.npcs[i].main, DEFAULT..ATTACKING) {
                    let si = self.npcs[i].sprite;
                    self.set_item_state(si, SEEKING, sub::SEEKING_GOT_STOP_EVENT, tick + STOP_EVENT_TICKS);
                    self.halt(scene, i);
                }
            }
            QueuedEvent::CombatAlert { pos } => {
                let o = &self.npcs[i];
                if o.role == Role::Guard
                    && o.main < ATTACKING
                    && !matches!(o.sub, sub::SEEKING_COMBAT_ALERT | sub::SEEKING_COMBAT_ALERT_REACTIONTIME)
                {
                    let os = o.sprite;
                    scene.npc_cancel_glance(os);
                    self.release_seek_sprite(os);
                    self.halt(scene, i);
                    self.face_point(scene, i, pos);
                    let o = &mut self.npcs[i];
                    (o.last_seen, o.body, o.body_meter, o.head) = (pos, None, 0.0, 0.0);
                    self.set(i, SEEKING, sub::SEEKING_COMBAT_ALERT_REACTIONTIME, tick + 10);
                }
            }
        }
    }

    fn on_apple(&mut self, scene: &mut Scene, i: usize, pos: Vec2, tick: u64) {
        self.halt(scene, i);
        self.release_seek_sprite(self.npcs[i].sprite);
        let n = &mut self.npcs[i];
        (n.last_seen, n.body, n.body_meter, n.head) = (pos, None, 0.0, 0.0);
        set_sight_regrow(n, WASP_REGROW_START);
        self.set(i, WONDERING, sub::APPLE_SAUCE_IN_THE_VISOR, tick + APPLE_BLIND_TICKS);
    }

    /// `EVENT-GET-ARROW` (`FUN_00433f90`, main states 0..3) [bin]: a soldier an arrow did not kill
    /// turns to a guessed spot near the shooter ([`Self::shot_guess`]). Then:
    /// - already searching and no officer: he runs there at the next tick;
    /// - an officer stays, makes the men around him look, and calls a group after
    ///   [`SHOT_OFFICER_TICKS`];
    /// - anybody else makes his neighbours look and runs there after his reaction time.
    ///
    /// He does not learn who shot him. Civilians have no case for the event (`FUN_0040d150`).
    fn on_shot(&mut self, scene: &mut Scene, i: usize, from: Vec2, layer: u16, tick: u64) {
        let (main, cur) = (self.npcs[i].main, self.npcs[i].sub);
        if self.npcs[i].role == Role::Civilian || main >= ATTACKING || matches!(cur, sub::WASP_IN_ARMOUR | sub::UNDER_NET) {
            return;
        }
        let si = self.npcs[i].sprite;
        self.attention.insert(i, attention::ENEMY);
        let spot = self.shot_guess(scene, i, from, layer);
        scene.npc_cancel_glance(si);
        self.release_seek_sprite(si);
        self.halt(scene, i);
        self.face_point(scene, i, spot);
        let n = &mut self.npcs[i];
        (n.last_seen, n.body, n.body_meter, n.head) = (spot, None, 0.0, 0.0);
        if scene.soldier_tier(si) == Some(1) {
            // His group goes to where the arrow really came from.
            self.npcs[i].last_seen = from;
            self.set(i, SEEKING, sub::ARROW_JUST_WATCHING, tick + SHOT_OFFICER_TICKS);
            self.call_look_there(scene, i, from, SHOT_CALL_RADIUS, tick);
        } else if main == SEEKING {
            self.set(i, SEEKING, sub::ARROW_REACTIONTIME, tick + 1);
        } else {
            let wait = self.reaction_ticks(scene, i, 100);
            self.set(i, SEEKING, sub::ARROW_REACTIONTIME, tick + wait);
            self.call_look_there(scene, i, from, SHOT_CALL_RADIUS, tick);
        }
    }

    /// `FUN_004139d0(pos, 0.3, 0)` [bin]: a random level seek point closer to `from` (+100 on another
    /// layer) than [`SHOT_GUESS_RATIO`] of the soldier's distance to it, else `from` itself.
    fn shot_guess(&mut self, scene: &Scene, i: usize, from: Vec2, layer: u16) -> Vec2 {
        let reach = dist(self.pos(scene, i), from) * SHOT_GUESS_RATIO;
        let near: Vec<Vec2> = self
            .seek_points
            .iter()
            .filter(|p| dist(p.pos, from) + if p.layer == layer { 0.0 } else { 100.0 } < reach)
            .map(|p| p.pos)
            .collect();
        if near.is_empty() { from } else { near[self.next_rand() as usize % near.len()] }
    }

    /// Substates of a shot soldier (`FUN_00424d50` `0x4271b1` / `0x42721f`) [bin]; true when handled.
    fn behave_shot(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let timed_out = tick >= self.npcs[i].until;
        let (si, at) = (self.npcs[i].sprite, self.npcs[i].last_seen);
        match self.npcs[i].sub {
            sub::ARROW_REACTIONTIME if timed_out => {
                self.emit_radio_bark(si, BARK_WHAT, radio::BARK_FLAGS_PLAIN);
                self.set(i, SEEKING, sub::SEEKING_ARROW, tick + SHOT_RUN_TICKS);
                self.go(scene, i, at, true);
                self.call_look_there(scene, i, at, SHOT_RUN_CALL_RADIUS, tick);
            }
            sub::SEEKING_ARROW if timed_out || !self.moving(scene, i) => {
                // A search of radius 0 where he stands: the 4-way look only.
                self.halt(scene, i);
                let quick = if scene.soldier_tier(si).unwrap_or(0) == 0 { SEEK_FLAG_QUICK } else { 0 };
                let here = self.pos(scene, i);
                self.start_seek_search_with_flags(scene, i, here, 0.0, SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_WALK | quick, tick);
            }
            sub::ARROW_JUST_WATCHING if timed_out => {
                // The bark's end (event 0x3b) starts the group call in Game.exe; here both fall
                // together [eng].
                self.emit_radio_bark(si, BARK_WHAT, radio::BARK_FLAGS_PLAIN);
                if self.npcs[i].role != Role::Guard || !self.officer_call_group(scene, i, at, 0, tick) {
                    self.resume(scene, i);
                }
            }
            sub::ARROW_REACTIONTIME | sub::SEEKING_ARROW | sub::ARROW_JUST_WATCHING => {}
            _ => return false,
        }
        true
    }

    /// `FUN_00438cb0(0xf)` [bin]: a WONDERING or SEEKING guard ignores an event of lower
    /// [`attention`] rank than what he is busy with; in any other state everything gets through.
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
        self.attention.insert(i, attention::BODY);
        self.npcs[i].body = Some(b);
        // `EVENT-SEESBODY` (`0x4345c1..0x4345d8`): call nearby guards within radius 100 to look at
        // the body [C], before he changes state himself: his patrol looks there through him.
        self.call_look_there(scene, i, bp, BODY_SIGHT_CALL_RADIUS, tick);
        self.halt(scene, i);
        self.face_point(scene, i, bp);
        self.npcs[i].last_seen = bp;
        self.set(i, SEEKING, sub::BODY_REACTIONTIME, tick + 20);
    }

    /// `EVENT-VIEW` (0) of hero `h` for NPC `i`, through the script filter.
    fn on_view(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) {
        if !self.allow(i, Some(h), filter::event::VIEW) {
            return;
        }
        if self.npcs[i].locked {
            self.queue_script_event(self.npcs[i].sprite, QueuedEvent::View(h));
            return;
        }
        if self.npcs[i].role == Role::Guard && self.npcs[i].main < ATTACKING {
            self.handle_event(scene, i, QueuedEvent::View(h), false, tick);
        } else {
            self.engage(scene, i, h, tick);
        }
    }

    /// React to hero `h` (seen, or striking this NPC): civilians admire, guards attack.
    fn engage(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) {
        let hp = scene.sprites[h].motion.as_deref().map_or((0.0, 0.0), |m| m.pos);
        if self.is_informer(scene, i) {
            self.informer_view(scene, i, h, tick);
            return;
        }
        self.events.push(AiEvent::Detected { npc: i, hero: h });
        let me = self.pos(scene, i);
        if self.npcs[i].role == Role::Civilian {
            self.halt(scene, i);
            self.face_point(scene, i, hp);
            self.set(i, WONDERING, sub::CIVILIAN_ADMIRING_HERO, tick + 50);
            return;
        }
        self.attention.insert(i, attention::ENEMY);
        let prev_main = self.npcs[i].main;
        if prev_main < ATTACKING {
            // `FUN_00433060` `0x4332d5`: `FUN_00439cb0(hero, 100)` only makes the comrades next to him
            // look there, before he changes state; the others learn of the hero from his patrol chief
            // (`ai::patrol`) or an officer (`ai::radio`) [bin].
            self.events.push(AiEvent::Alert { npc: i, pos: hp });
            self.call_look_there(scene, i, hp, SIGHT_CALL_RADIUS, tick);
        }
        let si = self.npcs[i].sprite;
        scene.npc_cancel_glance(si);
        self.release_seek_sprite(si);
        let n = &mut self.npcs[i];
        (n.target, n.last_seen, n.lost, n.tracking, n.head, n.contact, n.body, n.body_meter) =
            (Some(h), hp, 0, true, 0.0, false, None, 0.0);
        self.halt(scene, i);
        self.face_point(scene, i, hp);
        if dist(me, hp) < 50.0 || prev_main == SEEKING {
            self.set(i, ATTACKING, sub::ATTACKING_REACTIONTIME, tick + 5);
        } else {
            self.set(i, ATTACKING, sub::ATTACKING_REACTIONTIME_TURNING, tick + 20);
        }
    }

    /// `FUN_00439cb0(pos, radius)` -> `CALL-LOOKTHERE` (`0x27`) -> `FUN_00439e70` [C]:
    /// alerts same-side guards within `radius` (100 px on first body sighting, `0x4345c1`, and on spotting an enemy) whose
    /// state is `DEFAULT`, `WONDERING`, or `SEEKING_JUST_WATCHING` (`0x52`/`0x53`), halting them,
    /// facing `at`, and holding `(WONDERING, WONDERING_WATCHING)` for `LOOK_THERE_TICKS` (100).
    fn call_look_there(&mut self, scene: &mut Scene, caller: usize, at: Vec2, radius: f32, tick: u64) {
        let origin = self.pos(scene, caller);
        let role = self.npcs[caller].role;
        let mut relayed_chiefs: Vec<usize> = Vec::new();
        for j in 0..self.npcs.len() {
            if j == caller {
                continue;
            }
            // If `caller` is already relaying a primary event to his patrol, don't bounce LookThere
            // back through `caller` (which would clobber `last_event[caller]` and double-notify).
            if self.active_relay == Some(caller) && self.patrol_chief(j) == Some(caller) {
                continue;
            }
            let o = &self.npcs[j];
            if o.role != role
                || (o.locked && self.script_watching(scene, j).is_none())
                || matches!(o.sub, sub::WASP_IN_ARMOUR | sub::UNDER_NET)
                || scene.npc_disabled(o.sprite)
                || scene.sprites[o.sprite].hidden
            {
                continue;
            }
            let eligible = o.main <= WONDERING
                || (o.main == SEEKING
                    && matches!(o.sub, sub::SEEKING_JUST_WATCHING | sub::SEEKING_JUST_WATCHING_SIDEWARDS));
            if !eligible || dist(self.pos(scene, j), origin) >= radius {
                continue;
            }
            // Skip patrol chiefs and men whose patrol already relayed this LookThere call.
            if relayed_chiefs.contains(&j)
                || self
                    .patrol_chief(j)
                    .is_some_and(|c| relayed_chiefs.contains(&c) && self.patrol_sees(scene, c, j))
            {
                continue;
            }
            let caller_sprite = self.npcs[caller].sprite;
            if !self.allow(j, Some(caller_sprite), filter::event::CALL_LOOKTHERE) {
                continue;
            }
            if self.npcs[j].locked {
                self.queue_script_event(self.npcs[j].sprite, QueuedEvent::LookThere { pos: at });
                continue;
            }
            let chief_before = self
                .patrol_chief(j)
                .filter(|&c| self.patrol_sees(scene, j, c))
                .or_else(|| (!self.patrol_men(j).is_empty()).then_some(j))
                .filter(|&c| {
                    !self.patrol_men(c).is_empty()
                        && self.chief_able(scene, c)
                        && (self.npcs[c].main == WONDERING
                            || (self.npcs[c].main == DEFAULT && self.npcs[c].sub != patrol::RUNNING))
                });
            let ev = QueuedEvent::LookThere { pos: at };
            self.handle_event(scene, j, ev, false, tick);
            if let Some(c) = chief_before
                && self.patrols.last_event.get(&c) == Some(&ev)
                && !relayed_chiefs.contains(&c)
            {
                relayed_chiefs.push(c);
            }
        }
    }

    /// Squad and enemy soldiers within [`CALL_RADIUS`] run to `at` (`EVENT-CALL-COMBAT-ALERT`).
    fn call_help(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        self.events.push(AiEvent::Alert { npc: i, pos: at });
        let me = self.pos(scene, i);
        for j in 0..self.npcs.len() {
            let o = &self.npcs[j];
            if j == i
                || o.role != Role::Guard
                || (o.locked && self.script_watching(scene, j).is_none())
                || o.main >= ATTACKING
                || matches!(o.sub, sub::SEEKING_COMBAT_ALERT | sub::SEEKING_COMBAT_ALERT_REACTIONTIME)
                || scene.npc_disabled(o.sprite)
                || scene.sprites[o.sprite].hidden
            {
                continue;
            }
            if self.npcs[i].squad.contains(&j) || dist(self.pos(scene, j), me) <= CALL_RADIUS {
                let caller = self.npcs[i].sprite;
                if !self.allow(j, Some(caller), filter::event::CALL_COMBAT_ALERT) {
                    continue;
                }
                if self.npcs[j].locked {
                    self.queue_script_event(self.npcs[j].sprite, QueuedEvent::CombatAlert { pos: at });
                    continue;
                }
                let os = self.npcs[j].sprite;
                scene.npc_cancel_glance(os);
                self.release_seek_sprite(os);
                self.halt(scene, j);
                self.face_point(scene, j, at);
                let o = &mut self.npcs[j];
                (o.last_seen, o.body, o.body_meter, o.head) = (at, None, 0.0, 0.0);
                self.set(j, SEEKING, sub::SEEKING_COMBAT_ALERT_REACTIONTIME, tick + 10);
            }
        }
    }

    /// Hits and action noises of the last tick (`Scene::actions.stimuli`).
    fn stimuli(&mut self, scene: &mut Scene, tick: u64) {
        // Exhaustion is queued until read: it can also start inside the AI step (an NPC strike).
        let exhausted = std::mem::take(&mut scene.actions.stimuli.exhausted);
        if !self.perception {
            return;
        }
        let st = scene.actions.stimuli.clone();
        // `EVENT-ADVERSARY-WEAK` (`0x38`): `FUN_00481d40` (`0x481df4..0x481e2e`) notifies opposing
        // soldiers when a fighter reaches melee exhaustion; `FUN_0042c9c0` (`0x42df51`) handles it
        // in swordfight substates (`0xa0/0xa1/0xa2/0xac/0xad/0xec`) by calling `FUN_0043db20(1)`
        // (reclaiming the melee turn immediately, exploiting the opening, and emitting the
        // `0x09`/`0x70` attack bark) [C].
        // A fighter frozen by its own hit reaction (combat lock) still takes the message [inf].
        for weak in exhausted {
            for i in 0..self.npcs.len() {
                let n = &self.npcs[i];
                if n.locks & LockOwner::Script as u8 != 0
                    || n.role == Role::Civilian
                    || n.sprite == weak
                    || n.main != ATTACKING
                    || n.target != Some(weak)
                    || scene.npc_disabled(n.sprite)
                    || !matches!(n.sub, sub::SWORDFIGHT | sub::RUNNING_TO_ENEMY)
                {
                    continue;
                }
                let si = n.sprite;
                self.turn_wait.remove(&si);
                self.npcs[i].next_act = tick;
                self.events.push(AiEvent::AdversaryWeak { npc: si, target: weak });
            }
        }
        // `EVENT-GET-ARROW` (0x20 → script 31): an arrow hit a human (`0x4a69d9`, source kind 2 so
        // P0 = 0); H05's crossbowmen start the "FuiteGuy" scene from it **[bin]**.
        for a in &st.arrow_hits {
            let Some(i) = self.npc_of(a.victim) else { continue };
            if !self.allow(i, None, filter::event::GET_ARROW) || scene.npc_disabled(a.victim) || self.npcs[i].role == Role::Civilian {
                continue;
            }
            if self.npcs[i].locks & LockOwner::Script as u8 != 0 {
                self.queue_script_event(a.victim, QueuedEvent::Shot { pos: a.from, layer: a.layer });
            } else {
                self.handle_event(scene, i, QueuedEvent::Shot { pos: a.from, layer: a.layer }, false, tick);
            }
        }
        self.unconscious.retain(|s| scene.actions.npcs.get(s).is_some_and(|n| matches!(n.state, crate::actions::NpcState::KnockedOut { .. })));
        for (victim, source) in st.hits {
            let Some(i) = self.npc_of(victim) else { continue };
            // An arrow's damage (element 0x28, `0x473976`) posts no GOTHIT: only blows do
            // (`0x473665..0x473740`) [bin].
            if source.is_some_and(|s| st.arrow_hits.iter().any(|a| a.victim == victim && a.shooter == s)) {
                continue;
            }
            // Every blow reaches the victim's event entry (`EVENT-GOTHIT` 0x0e → script 13; Tac03's
            // officer calls his reinforcements on it), a knock-out also `EVENT-LOSE-CONSCIOUSNESS`
            // (0x0f → 14, S02 beggar killers); the filter runs before the lock tests of `0x410620`.
            let hit_ok = self.allow(i, source, filter::event::GOTHIT);
            let ko = scene.actions.npcs.get(&victim).is_some_and(|n| matches!(n.state, crate::actions::NpcState::KnockedOut { .. }));
            if ko && self.unconscious.insert(victim) {
                self.allow(i, source, filter::event::LOSE_CONSCIOUSNESS);
            }
            // A surviving, conscious soldier struck by a hero fights back at once.
            let Some(src) = source.filter(|_| hit_ok) else { continue };
            let n = &self.npcs[i];
            if n.role == Role::Guard
                && !matches!(n.sub, sub::WASP_IN_ARMOUR | sub::UNDER_NET)
                && !scene.npc_disabled(victim)
                && scene.actions.heroes.contains_key(&src)
            {
                if n.locks & LockOwner::Script as u8 != 0 {
                    self.queue_event(victim, QueuedEvent::View(src), true); // GOTHIT is not passed on
                    continue;
                }
                if n.main != ATTACKING {
                    self.engage(scene, i, src, tick);
                } else if n.target != Some(src) {
                    // Flanked while already attacking another hero: switch to the attacker if our
                    // current target is lost or farther away.
                    let me = self.pos(scene, i);
                    let src_pos = scene.feet_of(src);
                    let switch = n.lost > 0
                        || n.target.is_none_or(|cur| dist(me, src_pos) + 10.0 < dist(me, scene.feet_of(cur)));
                    if switch {
                        let n = &mut self.npcs[i];
                        (n.target, n.last_seen, n.lost, n.contact) = (Some(src), src_pos, 0, false);
                        self.face_point(scene, i, src_pos);
                    }
                }
            }
        }
        for n_ev in st.noises {
            let (pos, z, radius, src, ty) = (n_ev.pos, n_ev.z, n_ev.radius, n_ev.source, n_ev.game_type);
            for i in 0..self.npcs.len() {
                let n = &self.npcs[i];
                if (n.locked && self.script_watching(scene, i).is_none())
                    || n.role == Role::Friendly
                    || n.sprite == src
                    || scene.npc_disabled(n.sprite)
                    || scene.sprites[n.sprite].hidden
                {
                    continue;
                }
                let me = self.point3(scene, n.sprite);
                if perception::hear(me, perception::noise_point3(pos, z), radius, 0.0) <= 0.0 {
                    continue;
                }
                let from = (src < scene.sprites.len()).then_some(src);
                if !self.allow(i, from, filter::event::HEAR) {
                    continue;
                }
                let n = &self.npcs[i];
                if n.locked {
                    let si = n.sprite;
                    let reacts = match n.role {
                        Role::Guard => self.guard_noise_reacts(scene, i, ty),
                        Role::Civilian => {
                            ty == crate::actions::noise_type::CRY
                                || (ty == crate::actions::noise_type::WHISTLE && self.is_child(scene, i))
                        }
                        Role::Friendly => false,
                    };
                    if reacts {
                        self.queue_script_event(si, QueuedEvent::Noise { pos, ty, radius });
                    }
                    continue;
                }
                match n.role {
                    // Soldier `EVENT-HEAR` (dispatcher `FUN_0042e450` case 2: main states 0..3 only,
                    // then `FUN_00433830`, which switches on the noise type) [bin].
                    Role::Guard | Role::Civilian => self.handle_event(scene, i, QueuedEvent::Noise { pos, ty, radius }, false, tick),
                    Role::Friendly => {}
                }
            }
        }
        for h in st.heard {
            for i in 0..self.npcs.len() {
                let n = &self.npcs[i];
                let hears = n.role == Role::Guard
                    || (n.role == Role::Civilian
                        && h.kind == HeardKind::Whistle
                        && self.is_child(scene, i));
                if (n.locked && self.script_watching(scene, i).is_none())
                    || !hears
                    || n.sprite == h.source
                    || scene.npc_disabled(n.sprite)
                    || scene.sprites[n.sprite].hidden
                {
                    continue;
                }
                if h.to.is_some_and(|t| t != n.sprite) {
                    continue;
                }
                if h.to.is_none() {
                    let me = self.point3(scene, n.sprite);
                    if perception::hear(me, perception::noise_point3(h.pos, h.z), h.radius, 0.0) <= 0.0 {
                        continue;
                    }
                }
                let ev = if h.kind == HeardKind::Apple { filter::event::APPLE } else { filter::event::HEAR };
                let from = (h.source < scene.sprites.len()).then_some(h.source);
                if !self.allow(i, from, ev) {
                    continue;
                }
                // `EVENT-APPLE` (`FUN_0042e450` case 0x1c, main states 0..3): blinded, view mode 8
                // regrows the sight range from 5 (`FUN_00486f70`); he does not turn [bin].
                let noise = |ty| QueuedEvent::Noise { pos: h.pos, ty, radius: h.radius };
                let ev = match h.kind {
                    HeardKind::Whistle => noise(crate::actions::noise_type::WHISTLE),
                    HeardKind::Purse => noise(crate::actions::noise_type::PURSE),
                    HeardKind::Apple => QueuedEvent::Apple { pos: h.pos },
                };
                if self.npcs[i].locked {
                    self.queue_script_event(self.npcs[i].sprite, ev);
                } else {
                    self.handle_event(scene, i, ev, false, tick);
                }
            }
        }
    }

    /// Bodies (knocked out, dead, tied) in sight fill meter kind 1 (`EVENT-SEESBODY`, `FUN_00487d00`).
    /// Value: `FUN_00488f60` case 1 returns sight score × 24 (recomputed every 8 ticks, cached between, so
    /// it counts every tick), and `FUN_00487d00` multiplies by 20 → 480 × score per tick [bin]; the
    /// trigger level is the common 1000.
    fn perceive_bodies(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        // Kinds 1..5 are worth nothing to an observer on the heroes' side (`0x489559..0x489582`) [bin].
        if self.npcs[i].main >= ATTACKING || self.npcs[i].body.is_some() || !self.sheriff_side(scene, i) {
            return;
        }
        let me_sprite = self.npcs[i].sprite;
        let mut best: Option<(f32, usize)> = None;
        for (&b, bn) in &scene.actions.npcs {
            // A comrade under a net counts as a body (`FUN_0044a750` tests the human's net counter
            // `+0x23c` after the sighting) [bin].
            let netted = bn.netted.is_some() && !bn.down();
            if b == me_sprite || !(bn.down() || netted) || bn.carried_by.is_some() || scene.sprites[b].hidden || self.npcs[i].known.contains(&b) {
                continue;
            }
            let score = self.visibility(scene, i, b);
            // `actions.npcs` is a HashMap: break ties by sprite so that the pick does not depend on
            // its iteration order (a reloaded save iterates differently) **[eng]**.
            if score > 0.0 && best.is_none_or(|x| score > x.0 || (score == x.0 && b < x.1)) {
                best = Some((score, b));
            }
        }
        let Some((score, b)) = best else { return };
        self.npcs[i].body_meter += BODY_VALUE * PERCEPTION_MULT * score;
        if self.npcs[i].body_meter < METER_VIEW {
            return;
        }
        self.npcs[i].body_meter = 0.0;
        // `EVENT-SEESBODY` (9) through the script filter (S02 `Soldat_tour_ouest__1` drops it):
        // a dropped sighting is forgotten for this body **[inf]**.
        if !self.allow(i, Some(b), filter::event::SEESBODY) {
            self.npcs[i].known.push(b);
            return;
        }
        if self.npcs[i].locked {
            self.queue_script_event(me_sprite, QueuedEvent::Body(b));
            return;
        }
        self.handle_event(scene, i, QueuedEvent::Body(b), false, tick);
    }

    /// Merry men (`Role::Friendly`: SDMD, the soldier AI with the side flipped) and guards fight each other
    /// [bin: `FUN_00488f60` kind 0 gives an enemy observer `s × 16` (× 20 per tick) for a visible
    /// soldier-type human (type 0x14) of the other side, so a clear sighting fills the meter in a few
    /// ticks]. The engine checks every 4 ticks and attacks on any sighting **[inf]**; only free (not
    /// script-locked, visible, standing) characters are targets, so scripted scenes are left alone.
    fn perceive_foes(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let n = &self.npcs[i];
        if !(tick + i as u64).is_multiple_of(4) || n.main >= ATTACKING || n.role == Role::Civilian || n.body.is_some() {
            return;
        }
        if n.role == Role::Friendly && scene.strikes_against(n.sprite, n.sprite).is_empty() && !n.ranged {
            return; // unarmed allies stay out of fights
        }
        let foe = if n.role == Role::Friendly { Role::Guard } else { Role::Friendly };
        let me = self.pos(scene, i);
        let best = (0..self.npcs.len())
            .filter(|&j| {
                let o = &self.npcs[j];
                o.role == foe && !o.locked && !scene.sprites[o.sprite].hidden && !scene.is_down(o.sprite) && !scene.npc_disabled(o.sprite)
            })
            .filter(|&j| self.visibility(scene, i, self.npcs[j].sprite) > 0.0)
            .map(|j| (dist(self.pos(scene, j), me), j))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, j)) = best else { return };
        let (t, at) = (self.npcs[j].sprite, self.pos(scene, j));
        self.halt(scene, i);
        self.face_point(scene, i, at);
        let n = &mut self.npcs[i];
        (n.target, n.last_seen, n.lost, n.contact) = (Some(t), at, 0, false);
        self.set(i, ATTACKING, sub::ATTACKING_REACTIONTIME, tick + 10);
    }

    /// Placed items and netted comrades in sight (`EVENT-SEESOBJECT` 0xa for the ale, type 3, and the
    /// coins, type 8; `EVENT-NET` for a comrade under the net) [bin]. Checked every 4 ticks **[inf]**.
    ///
    /// - Ale (`FUN_00434710`, main states 0..3): speech 0x21, face it, (2, 0x35 ALE-REACTIONTIME),
    ///   timer 60 [bin].
    /// - Coin: (2, 0x29 MONEY-REACTIONTIME) [bin]; timer 20 **[inf]**.
    /// - A netted comrade is noticed like a body ([`Self::perceive_bodies`]): `BODY-REACTIONTIME`, then
    ///   `FUN_0044a750` sees the net counter `+0x23c` and calls `FUN_0044a830`: (3, 0x6f SEEKING-NET),
    ///   run to the nearest netted human [bin].
    fn perceive_items(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let n = &self.npcs[i];
        if !(tick + i as u64).is_multiple_of(4) || n.role != Role::Guard || n.main >= ATTACKING || n.body.is_some() {
            return;
        }
        for (_, sprite, _) in scene.seen_items() {
            if self.npcs[i].known.contains(&sprite) || self.visibility(scene, i, sprite) <= 0.0 {
                continue;
            }
            self.handle_event(scene, i, QueuedEvent::Item(sprite), false, tick);
            return;
        }
    }

    /// `FUN_00434710`: to the ale or coin `sprite`, unless he is busy with one of its kind (it is found
    /// again afterwards).
    fn on_item(&mut self, scene: &mut Scene, i: usize, sprite: usize, tick: u64) {
        use crate::actions::items::SeenItem;
        let Some((kind, _, pos)) = scene.seen_items().into_iter().find(|x| x.1 == sprite) else { return };
        let (busy, state, wait) = match kind {
            SeenItem::Ale => (0x35..=0x38, sub::ALE_REACTIONTIME, 60),
            SeenItem::Coin => (0x29..=0x34, sub::MONEY_REACTIONTIME, 20),
        };
        if busy.contains(&self.npcs[i].sub) {
            return;
        }
        self.release_seek_sprite(self.npcs[i].sprite);
        self.halt(scene, i);
        self.face_point(scene, i, pos);
        let n = &mut self.npcs[i];
        (n.body, n.last_seen, n.head) = (Some(sprite), pos, 0.0);
        if !n.known.contains(&sprite) {
            n.known.push(sprite);
        }
        self.set(i, WONDERING, state, tick + wait);
    }

    /// Set the state of the NPC on `sprite` from an item (net capture, release, wasp sting).
    pub fn set_item_state(&mut self, sprite: usize, main: u8, s: u8, until: u64) {
        let Some(i) = self.npc_of(sprite) else { return };
        self.release_seek_sprite(sprite);
        let n = &mut self.npcs[i];
        (n.goal, n.target, n.tracking, n.body, n.head) = (None, None, false, None, 0.0);
        set_sight_regrow(n, 0);
        n.prog.clear();
        self.set(i, main, s, until);
    }

    /// `EVENT-STOP` (0x46) to the NPC on `sprite`, from the hero about to punch or strangle him
    /// (`Scene::pursue`): soldier `0x42ed93`, civilian `0x40d37d`. Off duty (main state 0) or in a fight
    /// he goes on; otherwise he stops, `(3, 0xfc)` for [`STOP_EVENT_TICKS`], and then looks around
    /// (`(2, 0x1e)`, 30 ticks) [bin]. Any fight counts here, the original goes by seven melee substates
    /// [eng].
    ///
    /// Like every event it passes the script filter and the script lock first (`FUN_00410620`): locked he
    /// walks on and, with the queue flag, stops after the unlock; a man a sequence only walks about stops
    /// at once and the sequence loses him [bin].
    pub fn on_event_stop(&mut self, scene: &mut Scene, sprite: usize) {
        let Some(i) = self.npc_of(sprite) else { return };
        let ev = QueuedEvent::Stop;
        if self.npcs[i].locks & LockOwner::Combat as u8 != 0 || !self.allow(i, ev.source(), ev.id()) {
            return;
        }
        if self.npcs[i].locked {
            if self.script_watching(scene, i).is_some() {
                self.queue_script_event(sprite, ev);
            }
            return;
        }
        self.handle_event(scene, i, ev, true, scene.actions.now);
    }

    /// `EVENT-ENTER-SWORDFIGHT` (0x17) to a walking guard: hero `h` has come up to him sword in hand.
    /// He stops, turns to the hero and fights (`0x42e87f`, `(4, 0xa0)`) [bin].
    pub fn on_enter_swordfight(&mut self, scene: &mut Scene, sprite: usize, h: usize) {
        let Some(i) = self.npc_of(sprite) else { return };
        let n = &self.npcs[i];
        if n.locked || n.main == 0 || n.sub == sub::SCRIPT_DRIVEN || n.role != Role::Guard {
            return;
        }
        let hp = scene.feet_of(h);
        self.release_seek_sprite(sprite);
        self.halt(scene, i);
        self.face_point(scene, i, hp);
        let n = &mut self.npcs[i];
        n.prog.clear();
        (n.target, n.last_seen, n.lost, n.body, n.head, n.next_repath) = (Some(h), hp, 0, None, 0.0, 0);
        self.set(i, ATTACKING, sub::SWORDFIGHT, u64::MAX);
    }

    /// `EVENT-WASP-AWAY` (`0x1b`): posted when element `0x89` finishes (`FUN_0048d790` `0x48d8bd`)
    /// and handled by `FUN_0042c9c0` (`0x42d8cd..0x42d92b`): if still in `WASP-IN-ARMOUR` (`0x24`),
    /// start view mode 8 (`FUN_00486f70`: sight range regrows from 5 at +8/tick) and enter
    /// `(WONDERING, WONDERING-LOOKING-1)` for 30 ticks (`0x1e`) [C].
    pub fn on_wasp_away(&mut self, sprite: usize, tick: u64) {
        let Some(i) = self.npc_of(sprite) else { return };
        if self.npcs[i].sub != sub::WASP_IN_ARMOUR {
            return;
        }
        set_sight_regrow(&mut self.npcs[i], WASP_REGROW_START);
        self.npcs[i].head = -LOOK_SIDE;
        self.set(i, WONDERING, sub::WONDERING_LOOKING_1, tick + WASP_AWAY_TICKS);
    }

    /// Item substates (ale, money, net) in `behave`; true when handled.
    fn behave_items(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let n = &self.npcs[i];
        let timed_out = tick >= n.until;
        let arrived = !self.moving(scene, i);
        let si = n.sprite;
        let obj = n.body;
        let cur = n.sub;
        match cur {
            // `FUN_00424d50` (case labels = substate − 4) on the 0x35 timeout: the ale still there →
            // (2, 0x36 APPROACHING-ALE), speech 0x22, walk to it (reach 20); else speech 0x23 and
            // resume [bin].
            sub::ALE_REACTIONTIME | sub::MONEY_REACTIONTIME => {
                if timed_out {
                    match obj.and_then(|o| scene.item_pos(o)) {
                        Some(at) => {
                            self.npcs[i].last_seen = at;
                            self.leave_patrol(scene, i);
                            let next = if cur == sub::ALE_REACTIONTIME { sub::APPROACHING_ALE } else { sub::APPROACHING_MONEY };
                            self.set(i, WONDERING, next, u64::MAX);
                            if !self.go(scene, i, at, false) {
                                if dist(self.pos(scene, i), at) > CONTACT {
                                    self.resume(scene, i);
                                } else {
                                    self.npcs[i].goal = None;
                                }
                            }
                        }
                        None => self.resume(scene, i),
                    }
                }
            }
            // Reaching the ale: gone → (2, 0x38 ALE-AWAY), timer 30; else element 0x8d → (2, 0x37
            // DRINKING-ALE) [bin].
            sub::APPROACHING_ALE | sub::APPROACHING_MONEY => {
                let Some(at) = obj.and_then(|o| scene.item_pos(o)) else {
                    self.halt(scene, i);
                    self.set(i, WONDERING, sub::ALE_AWAY, tick + 30);
                    return true;
                };
                if arrived {
                    let o = obj.unwrap();
                    if dist(self.pos(scene, i), at) > CONTACT {
                        // Unreachable item: resume instead of acting telepathically from afar.
                        self.resume(scene, i);
                        return true;
                    }
                    self.face_point(scene, i, at);
                    if cur == sub::APPROACHING_ALE {
                        if scene.npc_drink(si, o) {
                            self.set(i, WONDERING, sub::DRINKING_ALE, tick + 1);
                        } else {
                            self.resume(scene, i);
                        }
                    } else if scene.npc_take_coin(si, o) {
                        self.forget_known(o);
                        self.set(i, WONDERING, sub::TAKING_MONEY, tick + 20);
                    } else {
                        self.resume(scene, i);
                    }
                }
            }
            // After drinking (or ALE-AWAY): the next seen ale, else resume [bin]; perception finds
            // the next one again **[inf]**.
            // `SEEKING-TAKING-NET` ends once the net is off and the rescuer is back on his feet.
            sub::TAKING_NET => {
                if timed_out && !scene.npc_busy(si) {
                    if let Some(b) = obj.filter(|&b| scene.net_of(b).is_none()) {
                        self.forget_known(b);
                    }
                    self.resume(scene, i);
                }
            }
            sub::DRINKING_ALE | sub::ALE_AWAY | sub::TAKING_MONEY => {
                if timed_out {
                    self.resume(scene, i);
                }
            }
            sub::SEEKING_NET => {
                let still = obj.is_some_and(|b| scene.net_of(b).is_some());
                if !still {
                    self.resume(scene, i);
                } else if arrived || obj.is_some_and(|b| dist(self.pos(scene, i), scene.feet_of(b)) < CONTACT) {
                    self.halt(scene, i);
                    let b = obj.unwrap();
                    let bp = scene.feet_of(b);
                    self.face_point(scene, i, bp);
                    if dist(self.pos(scene, i), bp) > CONTACT * 1.5 {
                        // Could not get there.
                        self.resume(scene, i);
                    } else {
                        // (3, 0x70 SEEKING-TAKING-NET), no timer: it ends with his orders (`0x427b38`) [bin].
                        scene.npc_take_net_off(si, b);
                        self.set(i, SEEKING, sub::TAKING_NET, tick);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// Squad mates gone from their post (carried off, removed) are looked for (`EVENT-MISSES-CHARLY`,
    /// `SUBSTATE-DEFAULT-LOOKING-FOR-CHARLY`) **[inf: when the game notices; here every 25 ticks, within
    /// 400 px of the mate's post]**.
    fn check_squad(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        if !(tick + i as u64).is_multiple_of(25) || self.npcs[i].main != DEFAULT || self.npcs[i].role != Role::Guard {
            return;
        }
        let me = self.pos(scene, i);
        for k in 0..self.npcs[i].squad.len() {
            let j = self.npcs[i].squad[k];
            let sj = self.npcs[j].sprite;
            let gone = scene.actions.npcs.get(&sj).is_some_and(|n| n.carried_by.is_some()) || (scene.sprites[sj].hidden && scene.npc_disabled(sj));
            let home = self.npcs[j].home.0;
            if gone && !self.npcs[i].known.contains(&sj) && dist(me, home) < 400.0 {
                self.npcs[i].known.push(sj);
                self.npcs[i].last_seen = home;
                self.set(i, DEFAULT, sub::LOOKING_FOR_CHARLY, u64::MAX);
                if !self.go(scene, i, home, false) {
                    self.set(i, DEFAULT, sub::LOOKING_SIDEWARDS_FOR_CHARLY, tick + 50);
                }
                return;
            }
        }
    }

    // ------------------------------------------------------------------ behaviour

    fn set(&mut self, i: usize, main: u8, s: u8, until: u64) {
        let si = self.npcs[i].sprite;
        if s != sub::SCRIPT_DRIVEN {
            self.script_hold.remove(&si);
        }
        if self.filtered.contains(&si) {
            // Swordfight entry / exit (`EVENT-ENTER-SWORDFIGHT` 0x17 / `QUIT` 0x18, P0 = the
            // opponent): the engine has no separate event, so the substate switch stands for it
            // and the verdict is not used **[inf]**.
            let (old, target) = (self.npcs[i].sub, self.npcs[i].target);
            if s == sub::SWORDFIGHT && old != sub::SWORDFIGHT {
                self.allow(i, target, filter::event::ENTER_SWORDFIGHT);
            } else if old == sub::SWORDFIGHT && s != sub::SWORDFIGHT {
                self.allow(i, target, filter::event::QUIT_SWORDFIGHT);
            }
            self.notify_state(i, main);
        }
        if main == DEFAULT {
            self.attention.remove(&i); // the duty function, `0x4356d4`
        }
        let n = &mut self.npcs[i];
        (n.main, n.sub, n.until) = (main, s, until);
    }

    /// `FilterAIEvent` verdict for internal event `ev` reaching NPC `i` from sprite `src`
    /// (`0x410620` → `FUN_004032a0`, [`filter`]): `true` when the NPC has no filter.
    pub(crate) fn allow(&mut self, i: usize, src: Option<usize>, ev: u8) -> bool {
        let si = self.npcs[i].sprite;
        if !self.filtered.contains(&si) {
            return true;
        }
        match self.filter.0.as_mut() {
            Some(f) => f.filter(si, src, filter::script_code(ev)),
            None => true,
        }
    }

    /// Main-state notification `100 + main` (`FUN_0040dcb0` `0x40ddc4`): P0 = the NPC for mains
    /// 0–3, its target for 4–6; the verdict is ignored **[bin]**. Sent before the state is stored,
    /// so `GetAIState` in the handler still reads the previous one.
    fn notify_state(&mut self, i: usize, main: u8) {
        let si = self.npcs[i].sprite;
        if !self.filtered.contains(&si) {
            return;
        }
        let src = if main <= SEEKING { Some(si) } else { self.npcs[i].target };
        if let Some(f) = self.filter.0.as_mut() {
            f.filter(si, src, filter::state_code(main));
        }
    }

    /// Script `SetAIState(npc, state)` (#125, `FUN_00575c80`) **[bin]** on a human NPC (type
    /// `& 0xf == 4`):
    /// - 1 → `FUN_004169c0(1, 0)`: `EVENT-RETURN-TO-DUTY` (0x15) through the event entry, back
    ///   to the route / post (calm);
    /// - 3 → soldiers only (`& 0x1f == 0x14`): `FUN_004169c0(3, 0)`, a seek search of radius 300
    ///   around itself (`FUN_0043a220(…, 300, …, 666)`);
    /// - 5 → `FUN_004169c0(6, 0)`: flee (`FUN_004132d0(7, 0, 2)`);
    /// - 7 → `vfunc +0x10(1, 0xe)`: `(DEFAULT, SCRIPT-DRIVEN)`, the NPC waits for the script;
    /// - 0, 2, 4, 6 and anything else are script errors (`false`).
    ///
    /// The NPC stops where it is on 7 **[inf]**.
    pub fn script_set_state(&mut self, scene: &mut Scene, sprite: usize, state: i32, tick: u64) -> bool {
        let Some(i) = self.npc_of(sprite) else { return false };
        match state {
            1 => {
                self.script_hold.remove(&sprite);
                if self.allow(i, None, 0x15) && !self.npcs[i].locked {
                    self.resume(scene, i);
                }
                true
            }
            3 if self.npcs[i].role != Role::Civilian => {
                self.script_hold.remove(&sprite);
                let here = self.pos(scene, i);
                self.release_seek_sprite(sprite);
                let n = &mut self.npcs[i];
                (n.last_seen, n.body, n.body_meter, n.head, n.prog) = (here, None, 0.0, 0.0, VecDeque::new());
                self.set(i, SEEKING, sub::SEEKPOINT, u64::MAX);
                self.start_seek_search(scene, i, here, BODY_SEARCH_RADIUS, tick);
                true
            }
            5 => {
                self.script_hold.remove(&sprite);
                self.flee_from(scene, i, None, flee::SCRIPT_RUNS, tick);
                true
            }
            7 => {
                self.release_seek_sprite(sprite);
                self.halt(scene, i);
                let n = &mut self.npcs[i];
                (n.prog, n.goal, n.tracking, n.head, n.target) = (VecDeque::new(), None, false, 0.0, None);
                self.set(i, DEFAULT, sub::SCRIPT_DRIVEN, u64::MAX);
                self.script_hold.insert(sprite);
                true
            }
            _ => false,
        }
    }

    /// NPCs held in `SCRIPT-DRIVEN` by `SetAIState(npc, 7)` (save state).
    pub fn script_hold_entries(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.script_hold.iter().copied().collect();
        v.sort_unstable();
        v
    }

    /// Pending commands, searches and deferred events for long-session diagnostics.
    pub fn queued_count(&self) -> usize {
        self.queued_events.values().map(VecDeque::len).sum::<usize>()
            + self.seek_queue.values().map(VecDeque::len).sum::<usize>()
            + self.seek_beggars.values().map(VecDeque::len).sum::<usize>()
            + self.npcs.iter().map(|n| n.prog.len()).sum::<usize>()
    }

    pub fn serialize_script_watch(&self, w: &mut crate::save::codec::BinWriter) {
        let watch: Vec<(usize, u8)> = self.script_watch.iter().map(|(&s, &k)| (s, k as u8)).collect();
        w.vec(&watch, |w, &(s, k)| {
            w.usize(s);
            w.u8(k);
        });
        w.btree_map(
            &self.queued_events,
            |w, &s| w.usize(s),
            |w, q| {
                w.deque(q, |w, e| {
                    e.ev.write(w);
                    w.since(35, |w| w.bool(e.relayed));
                })
            },
        );
        w.vec(&self.script_breaks, |w, &s| w.usize(s));
        let ranks: Vec<(usize, u8)> = self.attention.iter().map(|(&i, &r)| (i, r)).collect();
        w.vec(&ranks, |w, &(i, r)| {
            w.usize(i);
            w.u8(r);
        });
    }

    pub fn restore_script_watch(&mut self, r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<()> {
        let watch = r.vec(|r| {
            let s = r.usize()?;
            let k = match r.u8()? {
                0 => ScriptWatch::Drop,
                1 => ScriptWatch::Queue,
                2 => ScriptWatch::React,
                3 => ScriptWatch::Walk,
                k => anyhow::bail!("bad script watch {k}"),
            };
            Ok((s, k))
        })?;
        self.script_watch = watch.into_iter().collect();
        self.queued_events = r.btree_map(
            |r| r.usize(),
            |r| r.deque(|r| Ok(Queued { ev: QueuedEvent::read(r)?, relayed: r.since(35, |r| r.bool())?.unwrap_or(false) })),
        )?;
        self.script_breaks = r.vec(|r| r.usize())?;
        self.attention = r.vec(|r| Ok((r.usize()?, r.u8()?)))?.into_iter().collect();
        Ok(())
    }

    pub fn restore_script_hold(&mut self, sprites: Vec<usize>) {
        self.script_hold = sprites.into_iter().collect();
    }

    fn behave(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        if self.behave_items(scene, i, tick) || self.behave_noise(scene, i, tick) || self.behave_shot(scene, i, tick) || self.behave_dispatch(scene, i, tick) || self.behave_informer(scene, i, tick) || self.behave_radio(scene, i, tick) || self.behave_ambush(scene, i, tick) || self.behave_patrol(scene, i, tick) {
            return;
        }
        let n = &self.npcs[i];
        let timed_out = tick >= n.until;
        let arrived = !self.moving(scene, i);
        match n.sub {
            sub::GOTOROUTE | sub::ENROUTE => {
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
            sub::ONPOST | sub::ONPOST_LOOKING_SIDEWARDS => {
                if timed_out {
                    self.npcs[i].head = 0.0;
                    if self.npcs[i].prog.is_empty() && self.npcs[i].posted {
                        self.npcs[i].sub = sub::ONPOST;
                    } else {
                        self.run_program(scene, i, tick);
                    }
                }
            }
            sub::LOOKING_SHADOW | sub::CIVILIAN_ADMIRING_HERO | sub::WONDERING_WATCHING => {
                if timed_out {
                    self.resume(scene, i);
                }
            }
            sub::BODY_REACTIONTIME => {
                if timed_out && self.delegate_body(scene, i, tick) {
                    // An officer deals with it.
                } else if timed_out && let Some(b) = self.npcs[i].body.filter(|&b| scene.net_of(b).is_some()) {
                    // `FUN_0044a750`: a netted "body" (net counter `+0x23c != 0`) → `FUN_0044a830`
                    // (3, 0x6f SEEKING-NET) toward it [bin].
                    let bp = scene.feet_of(b);
                    self.set(i, SEEKING, sub::SEEKING_NET, u64::MAX);
                    if !self.go(scene, i, bp, true) {
                        self.npcs[i].goal = None;
                    }
                } else if timed_out {
                    let at = self.npcs[i].last_seen;
                    self.set(i, SEEKING, sub::SEEKING_BODY, u64::MAX);
                    if !self.go(scene, i, at, true) {
                        if dist(self.pos(scene, i), at) <= CONTACT {
                            self.at_body(scene, i, tick);
                        } else {
                            self.body_alarm(scene, i, tick);
                        }
                    }
                }
            }
            sub::SEEKING_BODY => {
                let b = self.npcs[i].body;
                let gone = b.is_none_or(|b| {
                    scene.sprites.get(b).is_none_or(|s| s.hidden)
                        || scene.actions.npcs.get(&b).is_none_or(|n| !n.down() || n.carried_by.is_some())
                });
                if gone {
                    let at = self.npcs[i].last_seen;
                    self.npcs[i].body = None;
                    if arrived {
                        self.start_body_search(scene, i, at, tick);
                    } else {
                        self.set(i, SEEKING, sub::SEEKPOINT, u64::MAX);
                        if !self.go(scene, i, at, false) {
                            self.start_body_search(scene, i, at, tick);
                        }
                    }
                    return;
                }
                let near = b.is_some_and(|b| dist(self.pos(scene, i), scene.feet_of(b)) <= CONTACT);
                if near {
                    self.at_body(scene, i, tick);
                } else if arrived {
                    self.body_alarm(scene, i, tick);
                }
            }
            sub::LOOKING_DEAD_BODY | sub::AWAKENING_SLEEPER => {
                // Kneeling is over (the NPC action ran while `npc_busy`): raise the alarm, then
                // walk level `RHSeekPoint`s around the body site (`0x427754` / `0x427840` -> `0x43ccc0` -> `0x43a220`).
                let at = self.npcs[i].last_seen;
                self.npcs[i].body = None;
                self.call_help(scene, i, at, tick);
                self.start_body_search(scene, i, at, tick);
            }
            sub::LOOKING_FOR_CHARLY => {
                if arrived {
                    self.npcs[i].head = -LOOK_SIDE;
                    self.set(i, DEFAULT, sub::LOOKING_SIDEWARDS_FOR_CHARLY, tick + 50);
                }
            }
            sub::LOOKING_SIDEWARDS_FOR_CHARLY => {
                if tick + 25 >= n.until && self.npcs[i].head < 0.0 {
                    self.npcs[i].head = LOOK_SIDE;
                }
                if timed_out {
                    self.npcs[i].head = 0.0;
                    self.set(i, DEFAULT, sub::DETECTED_CHARLY, tick + 10);
                }
            }
            sub::DETECTED_CHARLY => {
                if timed_out {
                    let at = self.npcs[i].last_seen;
                    self.call_help(scene, i, at, tick);
                    self.missing_comrade_search(scene, i, tick);
                }
            }
            sub::RUN_TO_ALERT_SOLDIERS => self.flee(scene, i, tick),
            sub::RUN_FOR_ARROWS => self.run_for_arrows(scene, i, arrived, tick),
            sub::MERRY_MAN_RUN_TO_LEAVE_MAP => self.run_to_leave_map(scene, i, arrived, timed_out, tick),
            sub::MERRY_MAN_LEAVE_MAP => self.leave_map_offscreen(scene, i, arrived),
            sub::RUN_TO_DOOR | sub::FLEEING_PANIC | sub::HIDING => {
                self.behave_flee(scene, i, tick);
            }
            sub::MENACING_PC_IN_COMA => {
                let t = self.npcs[i].target;
                if timed_out || t.is_some_and(|h| scene.sprites[h].hidden || !scene.hero_down(h)) {
                    let n = &mut self.npcs[i];
                    (n.target, n.contact) = (None, false);
                    if let Some(h) = t.filter(|&h| !scene.sprites[h].hidden && !scene.hero_down(h) && self.visibility(scene, i, h) > 0.0) {
                        self.on_view(scene, i, h, tick);
                    } else {
                        self.resume(scene, i);
                    }
                }
            }
            sub::SEEKING_COMBAT_ALERT_REACTIONTIME => {
                if timed_out {
                    let at = self.npcs[i].last_seen;
                    self.set(i, SEEKING, sub::SEEKING_COMBAT_ALERT, u64::MAX);
                    if !self.go(scene, i, at, true) {
                        self.start_seek_search(scene, i, at, BODY_SEARCH_RADIUS, tick);
                    }
                }
            }
            sub::SEEKPOINT | sub::SEEKING_COMBAT_ALERT => {
                if arrived {
                    let si = self.npcs[i].sprite;
                    if self.seek_queue.contains_key(&si) {
                        self.arrive_at_seek(scene, i, tick);
                    } else {
                        let at = self.npcs[i].last_seen;
                        self.start_seek_search(scene, i, at, BODY_SEARCH_RADIUS, tick);
                    }
                }
            }
            sub::SEEKPOINT_WATCHING => {
                if timed_out {
                    let si = self.npcs[i].sprite;
                    if self.seek_queue.contains_key(&si) {
                        // `FUN_00424d50` (`0x427cc0..0x427cf1`) → `FUN_0043d890` modes 2/3: after
                        // the 20-tick look in the seek-point direction, play the left/right glance
                        // animations (`0x87` / `0x88` → anims `205`/`204` alert, `203`/`202` calm)
                        // and advance when the animation finishes (`0x427cf6` event 5 DONE); fall
                        // back to 20 ticks if the sprite lacks those animations [C].
                        let left_first = self.next_rand() & 1 != 0;
                        self.npcs[i].head = if left_first { -LOOK_SIDE } else { LOOK_SIDE };
                        let started = scene.npc_side_glance(si, left_first, true);
                        let until = if started { 0 } else { tick + SEEK_LOOK_TICKS };
                        self.set(i, SEEKING, sub::SEEKPOINT_LOOKING_LEFT_OR_RIGHT, until);
                    } else {
                        let main = self.npcs[i].main;
                        self.npcs[i].head = 0.0;
                        self.set(i, main, sub::WONDERING_LOOKING_1, tick + WONDER_LOOK_FIRST_TICKS);
                    }
                }
            }
            sub::SEEKPOINT_LOOKING_LEFT_OR_RIGHT => {
                if timed_out {
                    // `FUN_00424d50` (`0x427cf6..0x427d6a` & `0x4282a7`): step to the next look
                    // direction at this `RHSeekPoint`, or advance to the next queued `RHSeekPoint`
                    // (`FUN_0043d530`), or resume when exhausted [C].
                    self.npcs[i].head = 0.0;
                    self.begin_seek_look(scene, i, tick);
                }
            }
            sub::SEEKPOINT_APPROACHING_BEGGAR => {
                let beggar = self.npcs[i].body;
                let near = beggar.is_some_and(|b| {
                    !scene.sprites[b].hidden
                        && !scene.npc_disabled(b)
                        && dist(self.pos(scene, i), scene.feet_of(b)) <= 55.0
                });
                if near || arrived {
                    if let Some(b) = beggar.filter(|&b| !scene.sprites[b].hidden && !scene.npc_disabled(b))
                        && dist(self.pos(scene, i), scene.feet_of(b)) <= 120.0
                    {
                        self.halt(scene, i);
                        self.face_point(scene, i, scene.feet_of(b));
                        self.set(i, SEEKING, sub::SEEKPOINT_IDENTIFYING_BEGGAR_1, tick + identify_ticks(scene, b));
                    } else {
                        self.npcs[i].body = None;
                        self.advance_seek(scene, i, tick);
                    }
                }
            }
            sub::SEEKPOINT_IDENTIFYING_BEGGAR_1 => {
                if timed_out {
                    // A disguised hero looked at for 100 ticks is seen through (state 0x51: HEY, then
                    // (3, 0x56)) **[inf]** (`crate::actions::disguise`).
                    if let Some(h) = self.npcs[i].body.filter(|&b| scene.is_disguised(b) && !scene.hero_down(b)) {
                        let si = self.npcs[i].sprite;
                        scene.note_disguise_witness(si, h);
                        self.npcs[i].body = None;
                        self.on_view(scene, i, h, tick);
                        return;
                    }
                    self.npcs[i].body = None;
                    self.advance_seek(scene, i, tick);
                }
            }
            sub::WONDERING_LOOKING_1 | sub::WONDERING_LOOKING_2 | sub::WONDERING_LOOKING_3 => {
                if timed_out {
                    let cur = n.sub;
                    // `FUN_00424d50` cases 0x1a / 0x1c / 0x1e (TIMER): `(2, sub + 1)` SIDEWARDS and a
                    // side glance, view mode 2 (left) when `rand() & 1 == 0`, else 3 (`0x427093`) [C].
                    let left = self.next_rand() & 1 == 0;
                    let (si, main) = (self.npcs[i].sprite, self.npcs[i].main);
                    self.npcs[i].head = if left { -LOOK_SIDE } else { LOOK_SIDE };
                    let started = scene.npc_side_glance(si, left, main >= SEEKING);
                    let until = if started { 0 } else { tick + SEEK_LOOK_TICKS };
                    self.set(i, main, cur + 1, until);
                }
            }
            sub::WONDERING_LOOKING_1_SIDEWARDS | sub::WONDERING_LOOKING_2_SIDEWARDS => {
                if timed_out {
                    // Cases 0x1b / 0x1d (glance DONE): `(2, sub + 1)`, body turned five sixteenths
                    // clockwise (`facing + 5 & 15`, `FUN_00412f70`), timer `(rand() & 7) + 30` [C].
                    let next = n.sub + 1;
                    let main = self.npcs[i].main;
                    let si = self.npcs[i].sprite;
                    let dir = scene.sprites[si].motion.as_deref().map_or(0, |m| m.dir);
                    self.npcs[i].head = 0.0;
                    self.face(scene, i, dir.wrapping_add(WONDER_TURN_STEP) & 15);
                    let wait = WONDER_LOOK_TICKS + u64::from(self.next_rand() & 7);
                    self.set(i, main, next, tick + wait);
                }
            }
            sub::WONDERING_LOOKING_3_SIDEWARDS => {
                if timed_out {
                    // Case 0x1f (glance DONE): the look is over, back to the route / post [C].
                    let n = &mut self.npcs[i];
                    (n.head, n.tracking, n.target) = (0.0, false, None);
                    self.resume(scene, i);
                }
            }
            sub::SEEKING_GOT_STOP_EVENT => {
                if timed_out && n.role == Role::Civilian {
                    self.resume(scene, i); // `0x40ca7f`
                } else if timed_out {
                    self.set(i, WONDERING, sub::WONDERING_LOOKING_1, tick + WONDER_LOOK_FIRST_TICKS);
                }
            }
            sub::ATTACKING_REACTIONTIME | sub::ATTACKING_REACTIONTIME_TURNING => {
                if let Some(h) = n.target
                    && !scene.sprites[h].hidden
                    && !scene.is_down(h)
                    && self.visibility(scene, i, h) > 0.0
                {
                    let hp = scene.sprites[h].motion.as_deref().map_or((0.0, 0.0), |m| m.pos);
                    self.face_point(scene, i, hp);
                    let n = &mut self.npcs[i];
                    (n.last_seen, n.lost) = (hp, 0);
                }
                if timed_out {
                    self.set(i, ATTACKING, sub::RUNNING_TO_ENEMY, u64::MAX);
                    self.npcs[i].next_repath = 0;
                    self.chase(scene, i, tick);
                }
            }
            sub::RUNNING_TO_ENEMY
            | sub::SWORDFIGHT
            | sub::BOW_AIMING
            | sub::BOW_SHOOTING
            | sub::BOW_LOADING
            | sub::BOW_OBSERVING
            | sub::ARCHER_RETIRE
            | sub::ARCHER_RETIRE_TURN
            | sub::ARCHER_RUN_ON_PATH
            | sub::ARCHER_FINAL_SPRINT => self.chase(scene, i, tick),
            sub::PROTECTING_WITH_SHIELD
            | sub::ADVANCING_WITH_SHIELD
            | sub::BOW_RUNNING_BEHIND_SHIELD_BEARER
            | sub::PHALANX
            | sub::RUNNING_TO_PHALANX => self.behave_shield(scene, i, tick),
            _ => {
                if timed_out {
                    self.resume(scene, i);
                }
            }
        }
    }

    fn chase(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Some(h) = self.npcs[i].target else {
            self.resume(scene, i);
            return;
        };
        let hp = scene.sprites[h].motion.as_deref().map_or((0.0, 0.0), |m| m.pos);
        let h_layer = scene.sprites[h].motion.as_deref().map(|m| m.layer);
        let me = self.pos(scene, i);
        if self.archer_running(scene, i, hp) {
            return;
        }
        if !scene.sprites[h].hidden && self.visibility(scene, i, h) > 0.0 {
            let n = &mut self.npcs[i];
            (n.last_seen, n.lost) = (hp, 0);
        } else {
            self.npcs[i].lost += 1;
        }
        let at_last = !self.moving(scene, i) && dist(me, self.npcs[i].last_seen) < 20.0;
        // An archer on his shooting point keeps watching from there for a long while.
        let holds = self.holds_shooting_point(i) && !scene.sprites[h].hidden && !scene.is_down(h);
        if holds && self.npcs[i].lost > 0 && self.npcs[i].lost < archery::HOLD_LOST_TICKS {
            self.hold_shooting_point(scene, i);
            return;
        }
        if self.npcs[i].ranged && self.npcs[i].lost > 0 && !scene.sprites[h].hidden && !scene.is_down(h) && self.hold_bent(scene, i) {
            return;
        }
        if self.npcs[i].ranged
            && self.npcs[i].lost > 0
            && self.npcs[i].sub != sub::SWORDFIGHT
            && !scene.sprites[h].hidden
            && !scene.is_down(h)
            && dist(me, hp) > archery::MELEE_MAX
        {
            self.archer_lost_sight(scene, i, h, tick);
            return;
        }
        if self.npcs[i].lost >= 75 || scene.sprites[h].hidden || (at_last && self.npcs[i].lost >= 12) {
            // Lost: search level `RHSeekPoint`s around where the hero was last seen (`FUN_0043a220`).
            // `FUN_0042c9c0` / `FUN_004303e0`: a lost hero is searched for in the way he faced
            // (`FUN_0043a220(last_pos, 300, 0x102, heading)`) [C].
            let at = self.npcs[i].last_seen;
            let pref = scene.actions.heroes.contains_key(&h).then(|| scene.sprites[h].motion.as_deref().map(|m| m.dir)).flatten();
            let n = &mut self.npcs[i];
            (n.target, n.contact) = (None, false);
            if at_last || scene.sprites[h].hidden {
                self.start_lost_enemy_search(scene, i, at, pref, tick);
            } else {
                self.set(i, SEEKING, sub::SEEKPOINT, u64::MAX);
                if !self.go(scene, i, at, true) {
                    self.start_lost_enemy_search(scene, i, at, pref, tick);
                }
            }
            return;
        }
        if !scene.actions.heroes.contains_key(&h) && scene.is_down(h) {
            // An NPC foe (merry man / guard) is down: `0x42cef4` (`EVENT-QUIT-SWORDFIGHT`) sends an
            // on-foot merry man in a forest level off the map (`FUN_0044d1d0`) once his swordfight
            // ends with no remaining melee opponent [bin]; otherwise return to duty.
            let was_melee = self.npcs[i].sub == sub::SWORDFIGHT;
            let si = self.npcs[i].sprite;
            self.npcs[i].target = None;
            if was_melee
                && self.is_forest_merry_man(scene, i)
                && !self
                    .npcs
                    .iter()
                    .any(|o| o.target == Some(si) && o.sub == sub::SWORDFIGHT && !scene.is_down(o.sprite))
                && self.start_leave_map(scene, i, tick)
            {
                return;
            }
            self.resume(scene, i);
            return;
        }
        if scene.hero_down(h) {
            // `SUBSTATE-MENACING-PC-IN-COMA`: stand over the beaten hero **[inf: 100 ticks]**.
            self.halt(scene, i);
            self.face_point(scene, i, hp);
            self.set(i, MENACING, sub::MENACING_PC_IN_COMA, tick + 100);
            return;
        }
        // Shield soldiers against archers (`FUN_00447070`, `ai::phalanx`).
        if !self.npcs[i].ranged && self.chase_try_shield(scene, i, tick) {
            return;
        }
        let d = dist(me, hp);
        let si = self.npcs[i].sprite;
        let drunk = scene.actions.npcs.get(&si).map_or(0, |npc| npc.drunk);
        let visible = self.npcs[i].lost == 0;
        let strikes = scene.strikes_against(si, h);
        // Bow / crossbow soldiers (`ai::archery`); one fought hand to hand uses the sword below.
        if self.npcs[i].ranged && visible && self.chase_archer(scene, i, h, hp, h_layer, tick) {
            return;
        }
        let skill = scene.soldier_skill(si);
        let hero_crouched = scene.crouched(h);
        // Count active standing/crouched heroes within close melee reach for multi-target sweep
        // gating (`FUN_00485240` `0x4854d0..0x4854d8`: slots 5..=8 require >1 enemy in reach).
        let max_reach = strikes
            .iter()
            .filter_map(|&k| scene.sword_of(si).map(|p| p.reach(k).1))
            .fold(0.0f32, f32::max)
            .max(CONTACT);
        let nearby_heroes: Vec<usize> = (0..scene.sprites.len())
            .filter(|&hi| {
                scene.sprites[hi].kind == SpriteKind::Hero
                    && !scene.sprites[hi].hidden
                    && !scene.hero_down(hi)
                    && dist(me, scene.feet_of(hi)) <= max_reach + crate::actions::STRIKE_SLACK
            })
            .collect();
        // Close to 0.9 × the longest reach of strikes this guard can actually select right now,
        // so a sober single-target guard never halts outside his usable single-target strike reach.
        let eligible_reach = strikes
            .iter()
            .copied()
            .filter(|&k| {
                if k >= 9 {
                    return true;
                }
                if drunk > 0 {
                    k == 7 || k == 8 || drunk <= STRIKE_MAX_DRUNK[k]
                } else if (5..=8).contains(&k) {
                    nearby_heroes.len() > 1 || (hero_crouched && (k == 7 || k == 8))
                } else {
                    skill >= STRIKE_MIN_SKILL[k]
                }
            })
            .filter_map(|k| scene.sword_of(si).map(|p| p.reach(k).1))
            .fold(0.0f32, f32::max);
        let reach = (if eligible_reach > 0.0 { eligible_reach } else { max_reach }) * 0.9;
        if d <= reach {
            if !self.npcs[i].contact {
                self.npcs[i].contact = true;
                self.events.push(AiEvent::ReachedHero { npc: i, hero: h });
            }
            self.halt(scene, i);
            self.face_point(scene, i, hp);
            self.npcs[i].sub = sub::SWORDFIGHT;
            // Choose strike following `FUN_00485240` / `FUN_00485590` / `FUN_00482240` [C]:
            // - decay per-slot fatigue counters `-10` (floored at 0), `+50` when chosen (`-3.0 * f`);
            // - gate slots by `STRIKE_MIN_SKILL` (`0x6779b0`) and `STRIKE_MAX_DRUNK` (`0x6779bc`);
            // - slots 5..=8 require >1 enemy in reach when sober (unless drunk, where sweeps 7/8
            //   bypass skill and receive `+500` at `0x4854c1`, or target is crouched so sweeps can
            //   knock them flat).
            // Turn taking (`FUN_0047dc00` `0x47de5b..0x47deef`, `FUN_0047ebc0`, `FUN_0047f420`,
            // `FUN_00481d93`) [C]:
            // - `+0x28a` = `turn_handover_chance(my_skill, opp_skill_sum)` from `FUN_0047ebc0`
            //   (`50` when equal, else `my_skill * 100 / (my_skill + opp_skill_sum)`).
            // - Against an opponent fighting this soldier back, a strike hands the turn over when
            //   `rand() % 100 <= +0x28a` or `FUN_0047f420` (opponent in their reach while outside
            //   ours). Exhaustion (`+0x1cc >= 100`, `0x481d93`) also hands the turn over immediately.
            // - Turn returns when the opponent strikes back (hit or parried), stops fighting back,
            //   becomes exhausted (`0x481d93`), falls out of their reach while in ours (`0x47f420`),
            //   or yields on an idle stance beat via their own `+0x28a`.
            let fights_back = scene.hero_melee_target(h) == Some(si) || self.npc_of(h).is_some_and(|j| self.npcs[j].target == Some(si));
            let my_skill = scene.melee_skill(si);
            let mut opp_skill_sum: u16 = 0;
            for &hi in scene.actions.heroes.keys() {
                if scene.hero_melee_target(hi) == Some(si) {
                    opp_skill_sum = opp_skill_sum.saturating_add(scene.melee_skill(hi));
                }
            }
            for o in &self.npcs {
                if o.target == Some(si) && !scene.is_down(o.sprite) {
                    opp_skill_sum = opp_skill_sum.saturating_add(scene.melee_skill(o.sprite));
                }
            }
            if opp_skill_sum == 0 {
                opp_skill_sum = scene.melee_skill(h);
            }
            let handover = crate::actions::sword::turn_handover_chance(my_skill, opp_skill_sum);
            let my_def_reach = scene.sword_of(si).map_or(CONTACT, |p| f32::from(p.dist[2]));
            let opp_def_reach = scene.sword_of(h).map_or(CONTACT, |p| f32::from(p.dist[2]));
            if self.turn_wait.contains_key(&si) {
                let opp_struck = scene.actions.stimuli.hits.iter().any(|&(v, a)| v == si && a == Some(h));
                let opp_out_my_in = d > opp_def_reach && d <= my_def_reach;
                if !fights_back || scene.is_exhausted(h) || opp_struck || opp_out_my_in {
                    self.turn_wait.remove(&si);
                } else {
                    // Respect opponent's `+0x289 = 1` (guaranteed turn): don't reclaim while they
                    // are still recovering from a blow or mid-swing; only roll once truly idle.
                    let opp_busy = scene
                        .actions
                        .heroes
                        .get(&h)
                        .is_some_and(|x| x.busy() || scene.hero_floored(h))
                        || scene.npc_busy(h);
                    if opp_busy {
                        self.turn_wait.insert(si, tick + TURN_BEAT_TICKS * 2);
                    } else if self.turn_wait.get(&si).is_some_and(|&beat| tick >= beat) {
                        let opp_foe_skill_sum: u16 = self
                            .npcs
                            .iter()
                            .filter(|o| o.target == Some(h) && !scene.is_down(o.sprite))
                            .fold(0u16, |acc, o| acc.saturating_add(scene.melee_skill(o.sprite)))
                            .max(my_skill);
                        let opp_handover = crate::actions::sword::turn_handover_chance(scene.melee_skill(h), opp_foe_skill_sum);
                        if (self.next_rand() % 100) <= opp_handover {
                            self.turn_wait.remove(&si);
                        } else {
                            self.turn_wait.insert(si, tick + TURN_BEAT_TICKS);
                        }
                    }
                }
            }
            let waiting = self.turn_wait.contains_key(&si);
            // An opponent that is not fighting this soldier back: 90 % of ticks do nothing (`0x47dedf`) [C].
            let idle_tick = !fights_back && (self.next_rand() % 100) >= 10;
            // Cheat PAM: `FUN_0043db20` returns at `0x43e329` before choosing a strike [bin].
            if tick >= self.npcs[i].next_act && !waiting && !idle_tick && !self.stupid_melee {
                if let Some(k) = self.pick_strike(scene, i, h, d, &strikes, &nearby_heroes, skill, drunk, hero_crouched) {
                    if scene.npc_strike(si, h, k) {
                        self.npcs[i].next_act = tick + 5 + (self.roll() as u64 % 20);
                        let my_out_opp_in = d > my_def_reach && d <= opp_def_reach;
                        if fights_back && ((self.next_rand() % 100) <= handover || my_out_opp_in) {
                            self.turn_wait.insert(si, tick + TURN_BEAT_TICKS * 2);
                        }
                    } else if scene.is_exhausted(si) && fights_back {
                        // Exhausted (`0x481d93`): immediately hand turn over to opponent.
                        self.turn_wait.insert(si, tick + TURN_BEAT_TICKS * 2);
                    }
                }
            }
            return;
        }
        // `DeclareAsCombatTrainer` (#214, `+0xa39`): in the sword stance an opponent out of reach is
        // normally met with a step (`FUN_0047dc00` → `FUN_0047e1e0`), which returns at `0x47e263`
        // for a trainer soldier: it holds its ground until the stance drops beyond twice its reach
        // [bin]. Only trainers carry the NPC `+0x496` byte (`invulnerable`) [eng].
        if self.npcs[i].sub == sub::SWORDFIGHT && d <= 2.0 * max_reach && scene.actions.invulnerable.contains(&si) {
            self.halt(scene, i);
            self.face_point(scene, i, hp);
            return;
        }
        self.npcs[i].contact = false;
        self.npcs[i].sub = sub::RUNNING_TO_ENEMY;
        let repath_interval = if d < 150.0 { 4 } else { 8 };
        if tick >= self.npcs[i].next_repath || !self.moving(scene, i) {
            self.npcs[i].next_repath = tick + repath_interval;
            let target = self.npcs[i].last_seen;
            let layer = if visible { h_layer } else { None };
            self.go_to(scene, i, target, layer, true);
        }
    }

    /// Melee strike selector modelled on `FUN_00485240` / `FUN_00485590` / `FUN_00482240` [C].
    ///
    /// Scores each in-reach strike by expected parry/KO-resist-weighted damage + KO (`+30` per
    /// enemy reached), applies per-slot fatigue (`-10` per call, `+50` when chosen, `-3.0 * f`),
    /// enforces `STRIKE_MIN_SKILL` (`0x6779b0`) and `STRIKE_MAX_DRUNK` (`0x6779bc`), restricts
    /// multi-target slots `5..=8` to `> 1` enemies when sober (except sweeps 7/8 against a crouched
    /// target so guards can knock them flat), and gives drunk guards `+500` on sweeps 7/8.
    #[allow(clippy::too_many_arguments)]
    fn pick_strike(
        &mut self,
        scene: &Scene,
        i: usize,
        h: usize,
        d: f32,
        strikes: &[usize],
        nearby_heroes: &[usize],
        skill: u16,
        drunk: u8,
        hero_crouched: bool,
    ) -> Option<usize> {
        let si = self.npcs[i].sprite;
        let Some(ap) = scene.sword_of(si) else {
            return None;
        };
        let fit: Vec<usize> = strikes
            .iter()
            .copied()
            .filter(|&k| d <= ap.reach(k).1 + crate::actions::STRIKE_SLACK)
            .collect();
        let pool = if fit.is_empty() { strikes } else { &fit };
        if pool.is_empty() {
            return None;
        }
        // Decay fatigue counters by 10 (`0x485332..0x485357`).
        let fatigue = self.strike_fatigue.entry(si).or_insert([0; 9]);
        for f in fatigue.iter_mut() {
            *f = f.saturating_sub(10);
        }
        let fatigue_snap = *fatigue;

        let me = self.pos(scene, i);
        let expected_value = |slot: usize, target: usize| -> i32 {
            let st = match ap.strikes.get(slot) {
                Some(s) => *s,
                None => return 1,
            };
            let hp = scene
                .actions
                .heroes
                .get(&target)
                .map_or(100, |x| x.health.max(0) as u16);
            let dmg = st.damage.min(hp);
            let ko = st.ko;
            let (exp_dmg, exp_ko) = if let Some(vp) = scene.sword_of(target) {
                let tp = scene.feet_of(target);
                let atk_dir = dir_from_vector(me.0 - tp.0, me.1 - tp.1);
                let vic_dir = scene.sprites[target]
                    .motion
                    .as_deref()
                    .map_or(0, |m| m.dir);
                let parry = vp.parry_chance(atk_dir, vic_dir, ap.side(slot), false).min(100);
                let ed = ((u32::from(dmg) * u32::from(100 - parry)) / 100) as i32;
                let kr = vp.ko_resist.min(100);
                let ek = ((u32::from(ko) * u32::from(100 - kr)) / 100) as i32;
                (ed, ek)
            } else {
                (i32::from(dmg), i32::from(ko))
            };
            exp_dmg + exp_ko
        };

        let mut best: Option<(i32, usize)> = None;
        let mut fallback: Vec<usize> = Vec::new();
        for &k in pool {
            // Low strikes (0xc / 0xd) are only offered against crouched heroes; treat them as
            // occasional stance exchanges alongside sweeps.
            if k >= 9 {
                let jitter = (self.roll() % 25) as i32;
                let score = 15 + jitter;
                if best.is_none_or(|(bs, _)| score > bs) {
                    best = Some((score, k));
                }
                continue;
            }
            let is_sweep = k == 7 || k == 8;
            let is_multi = (5..=8).contains(&k);
            let mut drunk_sweep = false;
            let allowed = if is_sweep {
                if drunk > 0 {
                    drunk_sweep = true;
                    true
                } else if hero_crouched {
                    true
                } else {
                    skill >= STRIKE_MIN_SKILL[k] && nearby_heroes.len() > 1
                }
            } else {
                let drunk_ok = drunk <= STRIKE_MAX_DRUNK[k];
                let skill_ok = skill >= STRIKE_MIN_SKILL[k];
                let multi_ok = !is_multi || nearby_heroes.len() > 1;
                if drunk_ok && multi_ok {
                    fallback.push(k);
                }
                drunk_ok && skill_ok && multi_ok
            };
            if !allowed {
                continue;
            }
            let rmax = ap.reach(k).1 + crate::actions::STRIKE_SLACK;
            let mut sum = 0i32;
            let mut hits = 0usize;
            for &hi in nearby_heroes {
                if !is_multi && hi != h {
                    continue;
                }
                if dist(me, scene.feet_of(hi)) <= rmax {
                    let ev = expected_value(k, hi);
                    sum += ev;
                    if ev > 0 || hero_crouched {
                        hits += 1;
                        sum += 30;
                    }
                }
            }
            if hits == 0 {
                continue;
            }
            let score = if drunk_sweep {
                sum + 500
            } else {
                // `0x4854b2`: `score - 3.0 * fatigue[k]` plus small random tie-breaker so equal
                // slots (e.g. left/right swings 3 & 4) vary naturally.
                sum - 3 * i32::from(fatigue_snap[k]) + (self.roll() % 8) as i32
            };
            if best.is_none_or(|(bs, _)| score > bs) {
                best = Some((score, k));
            }
        }
        let chosen = if let Some((_, k)) = best {
            k
        } else if !fallback.is_empty() {
            fallback[self.roll() as usize % fallback.len()]
        } else {
            pool[self.roll() as usize % pool.len()]
        };
        if chosen < 9 {
            let f = self.strike_fatigue.entry(si).or_insert([0; 9]);
            f[chosen] = f[chosen].saturating_add(50);
        }
        Some(chosen)
    }

    /// Arrived by a body: kneel by it; a knocked-out (untied) comrade is woken
    /// (`SEEKING-BODY-AWAKENING-SLEEPER`), a dead or tied one looked at (`SEEKING-BODY-LOOKING-DEAD-BODY`).
    fn at_body(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.halt(scene, i);
        let si = self.npcs[i].sprite;
        let Some(b) = self.npcs[i].body else {
            let at = self.npcs[i].last_seen;
            self.start_seek_search(scene, i, at, BODY_SEARCH_RADIUS, tick);
            return;
        };
        let bp = scene.feet_of(b);
        if dist(self.pos(scene, i), bp) > CONTACT {
            self.resume(scene, i);
            return;
        }
        self.face_point(scene, i, bp);
        let wake = scene.actions.npcs.get(&b).is_some_and(|n| matches!(n.state, crate::actions::NpcState::KnockedOut { .. }) && !n.tied);
        let s = if wake { sub::AWAKENING_SLEEPER } else { sub::LOOKING_DEAD_BODY };
        if !wake {
            self.examined.insert((i, b));
        }
        self.set(i, SEEKING, s, tick + 50);
        scene.npc_kneel(si, b, wake);
    }

    /// Run away from the event point ([`flee`]).
    fn flee(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let at = self.npcs[i].last_seen;
        self.flee_from(scene, i, Some(at), flee::RUNS, tick);
    }

    /// The body cannot be reached (path blocked or ends short): the soldier still raises the alarm
    /// from where it stands and searches, instead of silently going back on patrol **[inf]** (the
    /// original's `0x6e` handler always ends in the alarm chain of `FUN_00424d50` cases 0x69..0x6b).
    fn body_alarm(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let at = self.npcs[i].last_seen;
        self.npcs[i].body = None;
        self.halt(scene, i);
        self.face_point(scene, i, at);
        self.call_help(scene, i, at, tick);
        self.start_body_search(scene, i, at, tick);
    }

    /// `FUN_0043a220` (`0x43a2cf..0x43a391`) + `EVENT-SEES-BEGGAR` (`0x1f`): a searching guard
    /// with difficulty-scaled intel `>= 30` (`0x438600`, `profile +0x32`) registers beggars in
    /// seen-list 5 (`0x485990` / `0x48c700`) and queues visible beggars for inspection in
    /// `FUN_0043d530` (`0x43d593..0x43d6ae`, `0x4f` → `0x50`) [C].
    fn perceive_beggars(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        if !(tick + i as u64).is_multiple_of(4) || self.npcs[i].role != Role::Guard {
            return;
        }
        let si = self.npcs[i].sprite;
        if self.npcs[i].main != SEEKING
            || !self.seek_queue.contains_key(&si)
            || scene.soldier_intel(si) < SEEK_INTEL_BEGGAR_MIN
        {
            return;
        }
        self.scan_visible_beggars(scene, i);
    }

    fn scan_visible_beggars(&mut self, scene: &Scene, i: usize) {
        let si = self.npcs[i].sprite;
        if self.npcs[i].role != Role::Guard || scene.soldier_intel(si) < SEEK_INTEL_BEGGAR_MIN {
            return;
        }
        let beggars: Vec<usize> = scene
            .world
            .beggars
            .beggars
            .iter()
            .map(|b| b.sprite)
            // `FUN_00485990`: a PC in beggar-disguise posture 0x14 counts as a beggar [C].
            .chain(scene.heroes().into_iter().filter(|&h| scene.is_disguised(h)))
            .filter(|&bs| {
                !scene.sprites[bs].hidden
                    && !scene.npc_disabled(bs)
                    && !self.npcs[i].known.contains(&bs)
                    && !self.seek_beggars.get(&si).is_some_and(|q| q.contains(&bs))
            })
            .collect();
        for bs in beggars {
            if self.visibility(scene, i, bs) > 0.0 {
                self.npcs[i].known.push(bs);
                self.seek_beggars.entry(si).or_default().push_back(bs);
            }
        }
    }

    /// Post-body search (`0x427754` / `0x427840` / `0x42753e` → `0x43ccc0` → `FUN_0043a220(at, radius,
    /// flags, 666)`): walks level `RHSeekPoint`s within `soldier_search_radius` (300 px, or 150 px
    /// with profile `+0x5c` bit `0x10`) with flag `0x29` when `role == 0 && profile +0x36 >= 50`
    /// (`FUN_00438cb0(10, 0)`), else `0x21` [C].
    ///
    /// By rank (`0x43ccc0`) [C]: a soldier without the quick search runs to report to an officer
    /// (`FUN_0043c960`, `radio`); an officer calls the soldiers around him (`FUN_0043b1b0(own
    /// pos, 0x20)`); when neither works, or for a knight, the guard searches himself.
    fn start_body_search(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        let si = self.npcs[i].sprite;
        let radius = scene.soldier_search_radius(si);
        let rank = scene.soldier_ai_role(si);
        // `0x43ce02`: a man sent by an officer always reports.
        let quick = rank == 0 && scene.soldier_quick_skill(si) >= SEEK_QUICK_SKILL_MIN && self.officer_waiting_for(i).is_none();
        if !quick && self.npcs[i].role == Role::Guard {
            let me = self.pos(scene, i);
            let reported = match rank {
                0 => self.report_to_officer(scene, i, at, radio::REPORT_BODY, tick),
                1 => self.officer_call_group(scene, i, me, radio::REPORT_BODY, tick),
                _ => false,
            };
            if reported {
                return;
            }
        }
        let flags = if quick { SEEK_FLAG_QUICK_DEFAULT } else { SEEK_FLAG_DEFAULT };
        self.start_seek_search_with_flags(scene, i, at, radius, flags, tick);
    }

    /// RAIL patrol index of the missing squad comrade for kind-3 (`REPORT_MISSING`) route spread.
    fn missing_comrade_route(&self, scene: &Scene, i: usize) -> Option<usize> {
        let last = self.npcs[i].last_seen;
        let squad = &self.npcs[i].squad;
        for &sj in self.npcs[i].known.iter().rev() {
            if let Some(j) = self.npc_of(sj)
                && squad.contains(&j)
                && dist(self.npcs[j].home.0, last) <= 4.0
                && let Some(p) = self.npcs[j].path
            {
                return Some(p);
            }
        }
        squad
            .iter()
            .copied()
            .find(|&j| dist(self.npcs[j].home.0, last) <= 4.0 && self.npcs[j].path.is_some())
            .or_else(|| {
                squad.iter().copied().find(|&j| {
                    let sj = self.npcs[j].sprite;
                    let gone = scene.actions.npcs.get(&sj).is_some_and(|n| n.carried_by.is_some())
                        || scene.npc_disabled(sj)
                        || scene.sprites[sj].hidden;
                    gone && self.npcs[j].path.is_some()
                })
            })
            .and_then(|j| self.npcs[j].path)
    }

    /// `FUN_0043cec0` (`DETECTED-CHARLY`, a comrade is missing from his post): report kind 3 from
    /// the guard's own spot — a soldier runs to an officer, an officer calls his group (spreading
    /// them along the missing comrade's `RAIL` route when present), anyone else searches around
    /// himself, radius 400 (200 with profile `+0x5c & 0x10`), flags `0x42` [C].
    fn missing_comrade_search(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        let me = self.pos(scene, i);
        let route = self.missing_comrade_route(scene, i);
        let reported = self.npcs[i].role == Role::Guard
            && match scene.soldier_ai_role(si) {
                0 => self.report_to_officer_with_route(scene, i, me, radio::REPORT_MISSING, route, tick),
                1 => self.officer_call_group_with_route(scene, i, me, radio::REPORT_MISSING, route, tick),
                _ => false,
            };
        if !reported {
            let radius = scene.soldier_search_radius(si) * 4.0 / 3.0;
            self.start_seek_search_with_flags(
                scene,
                i,
                me,
                radius,
                radio::GROUP_MISSING_FLAG | SEEK_FLAG_LOOK_DIRECTED,
                tick,
            );
        }
    }

    /// Lost enemy (`FUN_0042c9c0` attack substates / `FUN_004303e0`): a hero is searched for
    /// toward his facing with flags `0x102`; any other foe gets the plain search [C].
    fn start_lost_enemy_search(&mut self, scene: &mut Scene, i: usize, at: Vec2, pref: Option<u8>, tick: u64) {
        match pref.filter(|_| lost_enemy_search_allowed(0, false, 0)) {
            Some(d) => self.start_seek_search_dir(scene, i, at, BODY_SEARCH_RADIUS, SEEK_FLAG_LOST_ENEMY, Some(d), tick),
            None => self.start_seek_search(scene, i, at, BODY_SEARCH_RADIUS, tick),
        }
    }

    /// Queue and begin an `RHSeekPoint` search with default flags `0x21` (`FUN_0043a220` with
    /// `preferred_dir = 666` → `0x43d0c0` → `FUN_0043d530`) [C].
    pub fn start_seek_search(&mut self, scene: &mut Scene, i: usize, at: Vec2, radius: f32, tick: u64) {
        self.start_seek_search_with_flags(scene, i, at, radius, SEEK_FLAG_DEFAULT, tick);
    }

    /// Queue and begin an `RHSeekPoint` search with explicit `flags` (`FUN_0043a220`,
    /// `preferred_dir = 666` → `0x43d0c0` → `FUN_0043d530`) [C].
    ///
    /// - When `soldier_intel >= 30` (`0x43a2d1..0x43a391`), resets beggar sight memory so visible
    ///   beggars encountered during this search are queued for inspection (`0x4f` → `0x50`) [C].
    /// - Level seek points scored `dx² + dy² + 100·|Δlayer|` below `1e6` are sorted nearest first.
    ///   The visit target is `(1 + #scored below radius²) × 1.2^k`, where `k` counts the other
    ///   soldiers within 500 px whose AI `+0x658` is set (`0x43a82b..0x43a9c0`) [C]; the engine
    ///   reads `+0x658` as "alerted" (main state SEEKING or above) [inf].
    /// - Quick-search mode (`SEEK_FLAG_QUICK = 0x08`): cleared if the nearest candidate's
    ///   availability is `< 90` (`0x43a81e`) or another seeking soldier within 500 px already
    ///   holds flag 8 (`0x43a971..0x43a98f`); if still set, shrinks target via `FUN_00416800(0,
    ///   floor(target * 0.1), target)` (`lo + 50 * (target - lo) / 100`, `0x43a9c7..0x43aa03`) and
    ///   suppresses the `0x2d` end-of-search bark (`0x43d6d2`) [C].
    /// - Points are taken nearest first, each with chance `availability %`; a taken point adds
    ///   `availability / 100` to the running total until the target is met, and lands at a random
    ///   slot of the pick list (`0x43aa34..0x43ab60`).
    /// - Picks are merged into the route by cheapest insertion from `at` (`0x43d0c0`).
    /// - Flag bit 0 (`SEEK_FLAG_LOOK_ORIGIN`) or an empty route appends the 4-way look at `at`
    ///   (`0x521d50`, id `0x8ae`, `0x43ae2f`).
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

    /// [`Self::start_seek_search_with_flags`] with `FUN_0043a220`'s preferred direction (`None` =
    /// 666) [C]:
    /// - With a direction, every same-layer point with `dx² + dy² < 65432` is binned by
    ///   `((dir_from_vector(point − pos) − pref) + 16) % 15` (the `% 15` is the original's): bins
    ///   0/1 are ahead, 2/14 to the side. The nearest point ahead, else the nearest to the side, is
    ///   appended after the regular picks.
    /// - Flag `2` appends a look from `pos`: the 4-way look without a direction (`FUN_00521d50`),
    ///   else one look toward `pref` (`FUN_00521c10`).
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
        let si = self.clear_seek(i);
        // Soldiers on the heroes' side never search (`FUN_0043a220`, side 0): back to duty [bin].
        if self.npcs[i].role == Role::Friendly {
            self.resume(scene, i);
            return;
        }
        self.attention.insert(i, attention::SEARCH); // `0x43a2bc`
        // `0x43a2cf..0x43a391`: intel >= 30 resets seen-list 5 (beggars) so live beggars spotted
        // during this search get queued for inspection (`0x4f` → `0x50`) [C].
        if scene.soldier_intel(si) >= SEEK_INTEL_BEGGAR_MIN {
            self.npcs[i]
                .known
                .retain(|&s| !(scene.world.beggars.is_beggar(s) && !scene.is_down(s)));
        }
        let origin_layer = self.place_layer(scene, i, at);
        let r2 = radius * radius;
        let mut in_radius = 1u32;
        let mut candidates: Vec<(f32, usize)> = Vec::new();
        // `param_5 != 0`: a radius of 0 visits no seek point at all (`0x43a3f0`) [bin].
        for (k, sp) in self.seek_points.iter().enumerate().filter(|_| radius > 0.0) {
            let dx = sp.pos.0 - at.0;
            let dy = sp.pos.1 - at.1;
            let mut score = dx * dx + dy * dy;
            if sp.layer != origin_layer {
                score += (i32::from(sp.layer) - i32::from(origin_layer)).unsigned_abs() as f32 * 100.0;
            }
            if score < r2 {
                in_radius += 1;
            }
            if score < SEEK_CANDIDATE_SCORE {
                candidates.push((score, k));
            }
        }
        // Stable insertion keeps the level order among equal scores (`0x43a774` stops on `<=`).
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        // `0x43a7ff..0x43a829`: nearest candidate availability < 90 (`0x5a`) clears quick-search.
        if let Some(&(_, nearest)) = candidates.first()
            && self.seek_points[nearest].availability(tick) < SEEK_QUICK_MIN_AVAIL
        {
            flags &= !SEEK_FLAG_QUICK;
        }
        let me = self.pos(scene, i);
        let mut factor = 1.0f32;
        for n in &self.npcs {
            if n.sprite != si
                && n.role == Role::Guard
                && n.main >= SEEKING
                && !scene.is_down(n.sprite)
                && !scene.sprites[n.sprite].hidden
                && dist(scene.feet_of(n.sprite), me) < SEEK_CROWD_RADIUS
            {
                factor *= SEEK_CROWD_FACTOR;
                // `0x43a971..0x43a98f`: if another guard within 500 px is in seek substates
                // `0x49..=0x51` with flag 8 set, clear flag 8 on this guard.
                if (0x49..=0x51).contains(&n.sub)
                    && self.seek_flags.get(&n.sprite).is_some_and(|&f| f & SEEK_FLAG_QUICK != 0)
                {
                    flags &= !SEEK_FLAG_QUICK;
                }
            }
        }
        let mut target_u32 = (in_radius as f32 * factor) as u32;
        // `0x43a9c7..0x43aa03`: quick-search shrinks target via `FUN_00416800(0, floor(t*0.1), t)`.
        // `0x43a9d7` calls `0x486f50(0x14, 1)` (no-op `ret 8` in release `Game.exe`); `0x416740`
        // returns 50 (`0x32`) with its zeroed globals, giving `lo + 50 * (hi - lo) / 100` [C].
        if flags & SEEK_FLAG_QUICK != 0 {
            let lo = (target_u32 as f32 * SEEK_QUICK_MIN_RATIO) as u32;
            target_u32 = lo + (50 * target_u32.saturating_sub(lo)) / 100;
        }
        let target = target_u32 as f32;
        let mut picked: Vec<usize> = Vec::new();
        let mut total = 0.0f32;
        let mut it = candidates.into_iter();
        while total < target {
            let Some((_, k)) = it.next() else { break };
            let avail = self.seek_points[k].availability(tick);
            if u32::from(self.next_rand()) % 100 < u32::from(avail) {
                let slots = picked.len() + 1;
                let r = usize::from(self.next_rand()) % slots;
                if r == picked.len() {
                    picked.push(k);
                } else {
                    picked.insert(r, k);
                }
                total += f32::from(avail) * 0.01;
            }
        }
        // Cheapest insertion (`0x43d0c0`): appending costs `|last→new| + 100·(new.layer −
        // last.layer)`; inserting before `j` costs `|prev→new| + |new→j| − |prev→j|` plus 200 per
        // layer change. A strictly smaller cost wins, so appending wins ties.
        let mut route: Vec<usize> = Vec::with_capacity(picked.len());
        for k in picked {
            let (p, l) = (self.seek_points[k].pos, self.seek_points[k].layer);
            let Some(&last) = route.last() else {
                route.push(k);
                continue;
            };
            let lp = &self.seek_points[last];
            let mut best = dist(p, lp.pos);
            if l != lp.layer {
                best += ((i32::from(l) - i32::from(lp.layer)) * 100) as f32;
            }
            let mut slot = route.len();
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
                    best = cost;
                    slot = j;
                }
                (prev_pos, prev_layer) = (qp, ql);
            }
            route.insert(slot, k);
        }
        if let Some(pref) = pref {
            let (mut ahead, mut side): (Option<(f32, usize)>, Option<(f32, usize)>) = (None, None);
            for (k, sp) in self.seek_points.iter().enumerate() {
                let (dx, dy) = (sp.pos.0 - at.0, sp.pos.1 - at.1);
                let score = dx * dx + dy * dy;
                if sp.layer != origin_layer || score >= SEEK_DIR_SCORE {
                    continue;
                }
                let bin = (i32::from(dir_from_vector(dx, dy)) - i32::from(pref & 15) + 16) % 15;
                let slot = match bin {
                    0 | 1 => &mut ahead,
                    2 | 14 => &mut side,
                    _ => continue,
                };
                if slot.is_none_or(|b| score < b.0) {
                    *slot = Some((score, k));
                }
            }
            if let Some((_, k)) = ahead.or(side)
                && !route.contains(&k)
            {
                route.push(k);
            }
        }
        let mut queue: VecDeque<SeekStep> = route
            .into_iter()
            .map(|k| SeekStep {
                pos: self.seek_points[k].pos,
                layer: self.seek_points[k].layer,
                dirs: self.seek_points[k].dirs.iter().copied().collect(),
                point: Some(k),
                active: false,
                house: None,
            })
            .collect();
        if flags & SEEK_FLAG_LOOK_DIRECTED != 0 {
            let dirs: Vec<u8> = match pref {
                Some(d) => vec![d & 15],
                None => SEEK_FALLBACK_DIRS[(self.next_rand() & 3) as usize].to_vec(),
            };
            let indoors = pref
                .filter(|_| flags & SEEK_FLAG_DOOR != 0)
                .and_then(|d| self.house_search_step(scene, i, at, origin_layer, d));
            queue.push_back(indoors.unwrap_or(SeekStep {
                pos: at,
                layer: origin_layer,
                dirs: dirs.into(),
                point: None,
                active: false,
                house: None,
            }));
        }
        if flags & SEEK_FLAG_LOOK_ORIGIN != 0 || queue.is_empty() {
            let dirs: &[u8] = SEEK_FALLBACK_DIRS[(self.next_rand() & 3) as usize];
            queue.push_back(SeekStep { pos: at, layer: origin_layer, dirs: dirs.iter().copied().collect(), point: None, active: false, house: None });
        }
        self.seek_queue.insert(si, queue);
        self.seek_flags.insert(si, flags);
        if self.perception {
            self.scan_visible_beggars(scene, i);
        }
        self.advance_seek(scene, i, tick);
    }

    /// Layer of a searched place, part of the position `FUN_0043a220` is given (`param_5`): it scores
    /// the seek points, decides the "same layer" test of the preferred direction and is where the
    /// looks at the place itself happen — not the layer the guard stands on [bin].
    ///
    /// The engine's remembered places have no layer, but 97 % of the walkable points of the shipped
    /// levels lie on one layer only. Elsewhere the hero he looks for, then somebody standing on the
    /// spot, then the topmost layer decides **[eng]**.
    pub(super) fn place_layer(&self, scene: &Scene, i: usize, at: Vec2) -> u16 {
        let layer_of = |s: usize| scene.sprites[s].motion.as_deref().map(|m| m.layer);
        let own = layer_of(self.npcs[i].sprite).unwrap_or(0);
        let Some(nav) = scene.nav.as_ref() else { return own };
        let layers: Vec<u16> = nav.areas_at(at).into_iter().map(|a| nav.areas[a].layer).collect();
        match layers.iter().max() {
            None => nav.resolve(at, Some(own), 48).map_or(own, |(a, _)| nav.areas[a].layer),
            Some(&top) if layers.iter().all(|&l| l == top) => top,
            Some(&top) => {
                let there = (0..scene.sprites.len()).filter(|&s| {
                    scene.sprites[s].motion.is_some() && dist(scene.feet_of(s), at) <= 4.0
                });
                self.npcs[i]
                    .target
                    .into_iter()
                    .chain(there)
                    .filter_map(layer_of)
                    .find(|l| layers.contains(l))
                    .unwrap_or(top)
            }
        }
    }

    /// Does an allied soldier see the enemy soldier on `sprite`, still a grey silhouette to the player?
    /// `FUN_00488b80` case 0 (`0x488b80`): the sight event of a soldier on the heroes' side (vfunc
    /// `+0x130` = 0) about an enemy soldier reveals him (vfunc `+0x34`). Sight alone counts: no meter
    /// (`FUN_004887a0` is 1 for that side), no AI state, and a script may hold the observer [bin].
    pub fn ally_sees(&self, scene: &Scene, sprite: usize) -> bool {
        self.perception
            && self.npc_of(sprite).is_some_and(|t| self.npcs[t].role == Role::Guard)
            && (0..self.npcs.len()).any(|i| {
                let s = self.npcs[i].sprite;
                self.npcs[i].role == Role::Friendly
                    && !scene.sprites[s].hidden
                    && !scene.is_down(s)
                    && !scene.npc_disabled(s)
                    && self.visibility(scene, i, sprite) > 0.0
            })
    }

    /// Drop NPC `i`'s seek route and free the level point it was heading for (`+0x39`) [inf].
    fn clear_seek(&mut self, i: usize) -> usize {
        let si = self.npcs[i].sprite;
        self.release_seek_sprite(si);
        si
    }

    fn release_seek_sprite(&mut self, si: usize) {
        self.seek_flags.remove(&si);
        self.seek_beggars.remove(&si);
        if let Some(q) = self.seek_queue.remove(&si)
            && let Some(front) = q.front()
            && front.active
            && let Some(sp) = front.point.and_then(|k| self.seek_points.get_mut(k))
        {
            sp.taken = false;
        }
    }

    /// `FUN_0043d530`: free the finished point, inspect any beggar queued by an `intel >= 30`
    /// searcher (`0x43d593..0x43d6ae`), then take the next queued point that no other searcher
    /// holds (`+0x39`) and that passes `rand() % 100 < availability`. Taking it adds 5000 ticks
    /// to its busy time (`FUN_00522330(0x32)`), and the guard walks there in `(3, 0x49)`.
    /// An empty route ends the search (`vfunc 0(0)`, then bark `0x2d` when `(flags & 0x18) == 0`,
    /// `0x43d6af..0x43d6ee`) [C]. There is no time limit on a search.
    ///
    /// He runs from stop to stop unless [`SEEK_FLAG_WALK`] is set; a stop he cannot path to, the
    /// search spot included, is skipped (`EVENT-COULDNT-REACHPOINT`, `0x42cdc8`) [bin].
    fn advance_seek(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        self.attention.insert(i, attention::SEARCH); // `0x43d54b`
        let run = self.seek_flags.get(&si).is_none_or(|f| f & SEEK_FLAG_WALK == 0);
        // Free the finished active point first so beggar inspection or the next stop starts clean.
        if let Some(q) = self.seek_queue.get_mut(&si)
            && q.front().is_some_and(|s| s.active)
        {
            let done = q.pop_front().unwrap();
            if let Some(sp) = done.point.and_then(|k| self.seek_points.get_mut(k)) {
                sp.taken = false;
            }
        }
        // `0x43d593..0x43d6ae`: `intel >= 30` searcher inspects queued beggars (`0x4f` → `0x50`) [C].
        while let Some(beggar) = self.seek_beggars.get_mut(&si).and_then(VecDeque::pop_front) {
            if scene.sprites.get(beggar).is_none_or(|s| s.hidden) || scene.npc_disabled(beggar) {
                continue;
            }
            let bp = scene.feet_of(beggar);
            let bl = scene.sprites[beggar].motion.as_deref().map(|m| m.layer);
            self.npcs[i].body = Some(beggar);
            self.npcs[i].last_seen = bp;
            self.npcs[i].head = 0.0;
            if dist(self.pos(scene, i), bp) <= 50.0 {
                self.halt(scene, i);
                self.face_point(scene, i, bp);
                self.set(i, SEEKING, sub::SEEKPOINT_IDENTIFYING_BEGGAR_1, tick + identify_ticks(scene, beggar));
                return;
            }
            if self.go_to(scene, i, bp, bl, false) {
                self.set(i, SEEKING, sub::SEEKPOINT_APPROACHING_BEGGAR, u64::MAX);
                return;
            }
            self.npcs[i].body = None;
        }
        loop {
            let Some(q) = self.seek_queue.get_mut(&si) else { break };
            if q.front().is_some_and(|s| s.active) {
                let done = q.pop_front().unwrap();
                if let Some(sp) = done.point.and_then(|k| self.seek_points.get_mut(k)) {
                    sp.taken = false;
                }
                continue;
            }
            let Some(step) = q.front() else { break };
            let (pos, layer, point, house) = (step.pos, step.layer, step.point, step.house);
            if let Some(k) = point {
                let avail = self.seek_points[k].availability(tick);
                if self.seek_points[k].taken || u32::from(self.next_rand()) % 100 >= u32::from(avail) {
                    self.seek_queue.get_mut(&si).unwrap().pop_front();
                    continue;
                }
                let sp = &mut self.seek_points[k];
                sp.visit(tick);
                sp.taken = true;
            }
            self.seek_queue.get_mut(&si).unwrap().front_mut().unwrap().active = true;
            self.npcs[i].last_seen = pos;
            self.npcs[i].head = 0.0;
            let indoors = scene.sprites[si].motion.as_deref().filter(|m| m.climb.inside).and_then(|m| m.area);
            if indoors == house && dist(self.pos(scene, i), pos) <= 16.0 {
                self.arrive_at_seek(scene, i, tick);
                return;
            }
            if self.go_into(scene, i, pos, Some(layer), house, run) {
                self.set(i, SEEKING, sub::SEEKPOINT, u64::MAX);
                return;
            }
        }
        let flags = self.seek_flags.get(&si).copied().unwrap_or(0);
        self.release_seek_sprite(si);
        let n = &mut self.npcs[i];
        (n.head, n.tracking, n.target) = (0.0, false, None);
        if flags & SEEK_FLAG_QUIET == 0 || !self.return_to_officer(scene, i, tick) {
            self.resume(scene, i);
        }
        // `0x43d6d2..0x43d6ee`: emit "nothing found" bark `0x2d` (`45`) unless `(flags & 0x18) != 0` [C].
        if (flags & (SEEK_FLAG_QUICK | SEEK_FLAG_QUIET)) == 0 {
            self.events.push(AiEvent::SearchNothingFound { npc: si });
        }
    }

    /// Arrival at a seek point (`0x427bb0..0x427c61`): the look directions back to where he came
    /// from (within 1/16 of the opposite of his heading) are dropped, the others are shuffled [bin].
    fn arrive_at_seek(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        let facing = scene.sprites[si].motion.as_deref().map_or(0, |m| m.dir);
        let dirs = self.seek_queue.get_mut(&si).and_then(|q| q.front_mut()).map(|s| std::mem::take(&mut s.dirs)).unwrap_or_default();
        let mut left: VecDeque<u8> = VecDeque::new();
        for d in dirs {
            if !matches!((d.wrapping_sub(facing) ^ 8) & 15, 0 | 1 | 15) {
                let k = if left.is_empty() { 0 } else { self.next_rand() as usize % left.len() };
                left.insert(k, d);
            }
        }
        if let Some(step) = self.seek_queue.get_mut(&si).and_then(|q| q.front_mut()) {
            step.dirs = left;
        }
        self.begin_seek_look(scene, i, tick);
    }

    /// Arrival at a seek point (`0x427c61`) or the end of a side look (`0x427d04`): face the next
    /// look direction for 20 ticks in `SEEKPOINT_WATCHING`, or go on to the next point [C].
    fn begin_seek_look(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        let next_dir = self
            .seek_queue
            .get_mut(&si)
            .and_then(|q| q.front_mut())
            .and_then(|step| step.dirs.pop_front());
        if let Some(dir) = next_dir {
            self.halt(scene, i);
            self.face(scene, i, dir);
            self.npcs[i].head = 0.0;
            self.set(i, SEEKING, sub::SEEKPOINT_WATCHING, tick + SEEK_LOOK_TICKS);
        } else {
            self.advance_seek(scene, i, tick);
        }
    }

    /// Active queued seek steps for sprite `sprite` (used by tests & diagnostics).
    pub fn seek_queue_of(&self, sprite: usize) -> Option<&VecDeque<SeekStep>> {
        self.seek_queue.get(&sprite)
    }

    /// Active `FUN_0043a220` search flags (`[esi+0x134]`) for sprite `sprite`.
    pub fn seek_flags_of(&self, sprite: usize) -> Option<u16> {
        self.seek_flags.get(&sprite).copied()
    }

    /// Stop NPC `sprite` and face `target` (used for immediate scroll hand-over when the hero is
    /// already within [`crate::world::NPC_SCROLL_REACH`], `FUN_0048be40` elements `0x7f` + `0x1b`).
    pub fn halt_and_face(&mut self, scene: &mut Scene, sprite: usize, target: Vec2) {
        let Some(i) = self.npc_of(sprite) else { return };
        if self.npcs[i].main < ATTACKING && !self.npcs[i].locked && !scene.npc_disabled(sprite) {
            scene.npc_cancel_glance(sprite);
            self.halt(scene, i);
            if matches!(self.npcs[i].sub, sub::GOTOROUTE | sub::ENROUTE) {
                self.npcs[i].goal = None;
            }
            self.face_point(scene, i, target);
        }
    }

    /// Back to the patrol route (or the post).
    fn resume(&mut self, scene: &mut Scene, i: usize) {
        let si = self.npcs[i].sprite;
        self.script_hold.remove(&si);
        self.release_seek_sprite(si);
        self.attention.remove(&i); // `0x4356d4`
        self.notify_state(i, DEFAULT);
        let n = &mut self.npcs[i];
        (n.main, n.head, n.tracking, n.target, n.goal, n.until, n.body, n.body_meter) =
            (DEFAULT, 0.0, false, None, None, 0, None, 0.0);
        n.prog.clear();
        if !self.patrol_duty(scene, i) {
            self.go_to_post(scene, i);
        }
    }

    /// To his own route or post (the rest of `FUN_00411a00`).
    fn go_to_post(&mut self, scene: &mut Scene, i: usize) {
        let n = &mut self.npcs[i];
        let si = n.sprite;
        if n.posted || n.path.is_none() {
            let (home, dir) = n.home;
            n.sub = sub::GOTOROUTE;
            n.posted = true;
            let inside = scene.sprites[si].motion.as_deref().is_some_and(|m| m.climb.inside);
            if (inside || dist(self.pos(scene, i), home) > 4.0) && self.go(scene, i, home, false) {
                return;
            }
            self.halt(scene, i);
            self.face(scene, i, dir);
            self.npcs[i].sub = sub::ONPOST;
            self.npcs[i].until = u64::MAX;
        } else {
            n.sub = sub::GOTOROUTE;
        }
    }

    fn head_to_waypoint(&mut self, scene: &mut Scene, i: usize) {
        let n = &self.npcs[i];
        if n.posted {
            self.resume(scene, i);
            return;
        }
        let Some(path) = n.path else { return };
        let Some(wp) = self.rails[path].get(n.cursor.index) else { return };
        let (pos, run) = (wp.pos, n.running);
        if self.go(scene, i, pos, run) {
            self.npcs[i].fails = 0;
            return;
        }
        // Unreachable waypoint: handle it as reached where we stand (the game posts
        // EVENT-COULDNT-REACHPOINT); after a full round of failures stand guard.
        let here = self.pos(scene, i);
        let n = &mut self.npcs[i];
        n.fails += 1;
        if n.fails as usize > self.rails[path].len() * 2 {
            n.posted = true;
            n.home.0 = here;
            return;
        }
        self.npcs[i].goal = Some(pos);
    }

    fn at_waypoint(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Some(path) = self.npcs[i].path else { return };
        if self.npcs[i].sub == sub::GOTOROUTE {
            self.regroup(scene, i); // `0x410ef5`
        }
        let idx = self.npcs[i].cursor.index;
        let forward = self.npcs[i].cursor.forward;
        let len = self.rails[path].len();
        if let Program::Script(_) = self.rails[path][idx].program {
            self.events.push(AiEvent::ReachPoint { sprite: self.npcs[i].sprite, path, wp: idx });
        }
        let roll = self.roll();
        let mut cmds: VecDeque<Cmd> = self.rails[path][idx].pick(forward, roll).map(|c| c.iter().copied().collect()).unwrap_or_default();
        if len == 1 {
            // A one-point path is a post: the program is re-run with a wait of 100 (`FUN_00410de0`).
            cmds.push_back(Cmd::Wait(100));
        }
        let n = &mut self.npcs[i];
        n.prog = cmds;
        n.advance = 1;
        n.sub = sub::ENROUTE;
        self.run_program(scene, i, tick);
    }

    /// Run waypoint commands until one waits (`FUN_00410010`); when they are done move on.
    fn run_program(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        while let Some(c) = self.npcs[i].prog.pop_front() {
            let here = self.pos(scene, i);
            let n = &mut self.npcs[i];
            match c {
                Cmd::Reverse => n.cursor.forward = !n.cursor.forward,
                Cmd::Skip => {
                    n.advance = 2;
                    break;
                }
                Cmd::Goto(w) => {
                    n.cursor.goto(w as usize);
                    n.advance = 0;
                    break;
                }
                Cmd::Face(d) => self.face(scene, i, d as u8),
                Cmd::Wait(t) | Cmd::Bend(t) => {
                    self.set(i, DEFAULT, sub::ONPOST, tick + t as u64);
                    return;
                }
                Cmd::CheckFor(..) | Cmd::CheckForSync(..) => {
                    // **[inf]** looks at another NPC's post: a short pause.
                    self.set(i, DEFAULT, sub::ONPOST, tick + 25);
                    return;
                }
                Cmd::LookLeft | Cmd::LookRight => {
                    n.head = if c == Cmd::LookLeft { -LOOK_SIDE } else { LOOK_SIDE };
                    self.set(i, DEFAULT, sub::ONPOST_LOOKING_SIDEWARDS, tick + 25);
                    return;
                }
                Cmd::Post => {
                    n.posted = true;
                    let dir = scene.sprites[n.sprite].motion.as_deref().map_or(0, |m| m.dir);
                    n.home = (here, dir);
                    self.set(i, DEFAULT, sub::ONPOST, u64::MAX);
                    n_clear(&mut self.npcs[i]);
                    return;
                }
                Cmd::SetPath(p) => {
                    if self.rails.get(p as usize).is_some_and(|r| !r.is_empty()) {
                        let me = self.pos(scene, i);
                        let pts = &self.rails[p as usize];
                        let near = (0..pts.len()).min_by(|&a, &b| dist(pts[a].pos, me).total_cmp(&dist(pts[b].pos, me))).unwrap_or(0);
                        let n = &mut self.npcs[i];
                        (n.path, n.cursor, n.advance) = (Some(p as usize), Cursor::new(near), 0);
                        n.prog.clear();
                        break;
                    }
                }
                Cmd::Run => n.running = true,
                Cmd::Walk => n.running = false,
                Cmd::PatrolStop | Cmd::PatrolDirection(_) | Cmd::PatrolStart => self.patrol_command(scene, i, c),
                Cmd::End(_) => {
                    n.prog.clear();
                    break;
                }
            }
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
        (n.main, n.sub, n.goal) = (DEFAULT, sub::ENROUTE, None);
    }

    // ------------------------------------------------------------------ movement helpers

    fn pos(&self, scene: &Scene, i: usize) -> Vec2 {
        let s = &scene.sprites[self.npcs[i].sprite];
        s.motion.as_deref().map_or((s.pos.0 as f32, s.pos.1 as f32), |m| m.pos)
    }

    fn moving(&self, scene: &Scene, i: usize) -> bool {
        scene.sprites[self.npcs[i].sprite].motion.as_deref().is_some_and(|m| m.is_moving())
    }

    /// Steer non-attacking NPC path segments around script repulsive zones (`#224`/`#227`).
    fn avoid_repulsive_points(
        nav: &NavMesh,
        path: &mut Vec<crate::nav::PathPoint>,
        repulsors: &[((f32, f32), f32, f32, i32)],
    ) {
        if repulsors.is_empty() || path.len() < 2 {
            return;
        }
        let mut next = Vec::with_capacity(path.len() * 2);
        next.push(path[0]);
        for w in path.windows(2) {
            let (prev, cur) = (w[0], w[1]);
            if next.len() < 63
                && prev.link.is_none()
                && cur.link.is_none()
                && prev.area == cur.area
                && let Some(area) = nav.areas.get(prev.area)
                && area.lift == 0
            {
                let (dx, dy) = (cur.pos.0 - prev.pos.0, cur.pos.1 - prev.pos.1);
                let len = dx.hypot(dy);
                if len >= 1.0
                    && let Some((rpos, radius)) = repulsors.iter().find_map(|&(rp, rad, _, _)| {
                        if rad <= 1.0 {
                            return None;
                        }
                        let t = (((rp.0 - prev.pos.0) * dx + (rp.1 - prev.pos.1) * dy) / (len * len))
                            .clamp(0.0, 1.0);
                        let cp = (prev.pos.0 + t * dx, prev.pos.1 + t * dy);
                        ((cp.0 - rp.0).hypot(cp.1 - rp.1) < rad).then_some((rp, rad))
                    })
                {
                    let t = (((rpos.0 - prev.pos.0) * dx + (rpos.1 - prev.pos.1) * dy) / (len * len))
                        .clamp(0.0, 1.0);
                    let cp = (prev.pos.0 + t * dx, prev.pos.1 + t * dy);
                    let perp = (-dy / len, dx / len);
                    let to_r = (rpos.0 - cp.0) * perp.0 + (rpos.1 - cp.1) * perp.1;
                    let prefer = if to_r >= 0.0 { -1.0f32 } else { 1.0f32 };
                    'search: for clear in [radius + 16.0, radius + 32.0, radius + 48.0] {
                        for side in [prefer, -prefer] {
                            let cand = (rpos.0 + side * perp.0 * clear, rpos.1 + side * perp.1 * clear);
                            let safe_all = !repulsors
                                .iter()
                                .any(|&(op, or, _, _)| or > 1.0 && (cand.0 - op.0).hypot(cand.1 - op.1) < or);
                            if (cand.0 - rpos.0).hypot(cand.1 - rpos.1) >= radius
                                && safe_all
                                && area.point_free(cand, nav.half)
                                && area.segment_free(prev.pos, cand, nav.half)
                                && area.segment_free(cand, cur.pos, nav.half)
                            {
                                next.push(crate::nav::PathPoint {
                                    pos: cand,
                                    area: cur.area,
                                    layer: cur.layer,
                                    link: None,
                                });
                                break 'search;
                            }
                        }
                    }
                }
            }
            next.push(cur);
        }
        *path = next;
    }

    /// Path to `to` and start walking/running. False if no path.
    fn go(&mut self, scene: &mut Scene, i: usize, to: Vec2, run: bool) -> bool {
        self.go_to(scene, i, to, None, run)
    }

    /// Path to `to` (optionally resolving on `to_layer`) and start walking/running.
    fn go_to(&mut self, scene: &mut Scene, i: usize, to: Vec2, to_layer: Option<u16>, run: bool) -> bool {
        self.go_into(scene, i, to, to_layer, None, run)
    }

    /// [`Self::go_to`]; with `house`, `to` lies in that building interior node.
    fn go_into(&mut self, scene: &mut Scene, i: usize, to: Vec2, to_layer: Option<u16>, house: Option<usize>, run: bool) -> bool {
        let si = self.npcs[i].sprite;
        let drunk = scene.actions.npcs.get(&si).map_or(0, |npc| npc.drunk);
        let mut path = {
            let Some(nav) = scene.nav.as_ref() else { return false };
            let Some(m) = scene.sprites[si].motion.as_deref() else { return false };
            let user = crate::scene::door_user(&scene.actions, self, si);
            let Some(p) = plan(nav, m, to, to_layer, house, user) else { return false };
            p
        };
        if self.npcs[i].main != ATTACKING
            && !scene.repulsive_points.is_empty()
            && let Some(nav) = scene.nav.as_ref()
        {
            Self::avoid_repulsive_points(nav, &mut path, &scene.repulsive_points);
        }
        if drunk > 0
            && let Some(nav) = scene.nav.as_ref()
        {
            self.stagger_drunk_path(nav, &mut path, drunk, run);
        }
        let s = &mut scene.sprites[si];
        let rhs = s.rhs.clone();
        let obj = &rhs.objects[s.object];
        let table = AnimTable::new(obj);
        let m = s.motion.as_deref_mut().unwrap();
        self.npcs[i].goal = Some(to);
        if !m.follow(path, run, obj, &table) {
            // Already there.
            return true;
        }
        s.anim = m.anim;
        s.anim_hold = false;
        true
    }

    /// Direct straight-line move without pathfinding (element `0x14` with flag `0x2`, used by
    /// `(6, 0xe9)` `MERRY_MAN_LEAVE_MAP` to run past the map edge off the walk mesh) [bin].
    pub(super) fn go_direct(&mut self, scene: &mut Scene, i: usize, to: Vec2, run: bool) -> bool {
        let si = self.npcs[i].sprite;
        let s = &mut scene.sprites[si];
        let rhs = s.rhs.clone();
        let obj = &rhs.objects[s.object];
        let table = AnimTable::new(obj);
        let Some(m) = s.motion.as_deref_mut() else { return false };
        let path = vec![crate::nav::PathPoint { pos: to, area: m.area.unwrap_or(0), layer: m.layer, link: None }];
        self.npcs[i].goal = Some(to);
        if !m.follow(path, run, obj, &table) {
            return false;
        }
        s.anim = m.anim;
        s.anim_hold = false;
        true
    }

    /// True once a forest merry man has finished `(6, 0xe9) MERRY_MAN_LEAVE_MAP` and left the map
    /// (`0x42c04e..0x42c065`: AI disabled, sprite hidden) [bin].
    pub fn has_left_map(&self, sprite: usize) -> bool {
        self.npc_of(sprite)
            .is_some_and(|i| self.npcs[i].main == main_state::NONE && self.npcs[i].sub == sub::MERRY_MAN_LEAVE_MAP)
    }

    /// Fractal midpoint stagger on a drunk soldier's path (`0x4a44d0`, loop `0x4a4597..0x4a4911`) [C].
    ///
    /// For each pass (`pass = 0; pass < drunk; pass += 30` walking, `+= 60` running), inserts a
    /// randomly offset midpoint on every same-area non-crossing segment using
    /// `scale = max(drunk, 30) * (0.01 walk | 0.003 run)` and up to 3 attempts of
    /// `dir_offset(rand & 15, (rand & 15) * seg_len * scale * 0.03)` validated against the walk area.
    fn stagger_drunk_path(&mut self, nav: &NavMesh, path: &mut Vec<crate::nav::PathPoint>, drunk: u8, run: bool) {
        if drunk == 0 || path.len() < 2 {
            return;
        }
        let step_stride = if run { 60u16 } else { 30u16 };
        let scale = f32::from(drunk.max(30)) * if run { 0.003 } else { 0.01 };
        let mut pass = 0u16;
        while pass < u16::from(drunk) && path.len() < 64 {
            let mut next = Vec::with_capacity(path.len() * 2);
            next.push(path[0]);
            for w in path.windows(2) {
                let (prev, cur) = (w[0], w[1]);
                if next.len() < 63
                    && prev.link.is_none()
                    && cur.link.is_none()
                    && prev.area == cur.area
                    && let Some(area) = nav.areas.get(prev.area)
                    && area.lift == 0
                {
                    let seg_len = (cur.pos.0 - prev.pos.0).hypot(cur.pos.1 - prev.pos.1);
                    if seg_len >= 12.0 {
                        let mid = ((prev.pos.0 + cur.pos.0) * 0.5, (prev.pos.1 + cur.pos.1) * 0.5);
                        for _ in 0..3 {
                            let dir = (self.next_rand() & 0xf) as u8;
                            let rmag = (self.next_rand() & 0xf) as f32;
                            let mag = rmag * seg_len * scale * 0.03;
                            let (ox, oy) = crate::actions::items::dir_offset(dir, mag);
                            let cand = (mid.0 + ox, mid.1 + oy);
                            if area.point_free(cand, nav.half)
                                && area.segment_free(prev.pos, cand, nav.half)
                                && area.segment_free(cand, cur.pos, nav.half)
                            {
                                next.push(crate::nav::PathPoint { pos: cand, area: cur.area, layer: cur.layer, link: None });
                                break;
                            }
                        }
                    }
                }
                next.push(cur);
            }
            *path = next;
            pass += step_stride;
        }
    }

    /// Script `SwitchToAlertPath` (#220, `FUN_0057ad30` → `FUN_0044cae0`, soldiers only): patrol the
    /// BORG alert path (`path2`) from its nearest waypoint **[inf: what `FUN_0044cae0` does beyond
    /// selecting the second path]**. False if the sprite has no AI or no alert path.
    pub fn switch_to_alert_path(&mut self, scene: &Scene, sprite: usize) -> bool {
        let Some(i) = self.npc_of(sprite) else { return false };
        let Some(p2) = self.npcs[i].path2 else { return false };
        let here = self.pos(scene, i);
        let pts = &self.rails[p2];
        let near = (0..pts.len()).min_by(|&a, &b| dist(pts[a].pos, here).total_cmp(&dist(pts[b].pos, here))).unwrap_or(0);
        let n = &mut self.npcs[i];
        (n.path, n.path2, n.cursor, n.posted, n.fails) = (Some(p2), n.path, Cursor::new(near), false, 0);
        n_clear(n);
        if n.main == DEFAULT {
            n.sub = sub::GOTOROUTE;
        }
        true
    }

    /// Patrol path (RAIL index) of the NPC on `sprite`, if any.
    pub fn patrol_path(&self, sprite: usize) -> Option<usize> {
        self.npc_of(sprite).and_then(|i| self.npcs[i].path)
    }

    /// Script `SetPatrolPath(npc, path)` (#132): the soldier walks the new RAIL from its nearest waypoint
    /// (H01: when a straw target is shot, the level script re-routes the courtyard soldiers 62/68..77
    /// away) **[inf: start waypoint and keeping a calm/alert state not traced]**.
    pub fn set_patrol_path(&mut self, scene: &Scene, sprite: usize, path: usize) -> bool {
        let Some(i) = self.npc_of(sprite) else { return false };
        if path >= self.rails.len() || self.rails[path].is_empty() || self.npcs[i].path == Some(path) {
            return false;
        }
        let here = self.pos(scene, i);
        let pts = &self.rails[path];
        let near = (0..pts.len()).min_by(|&a, &b| dist(pts[a].pos, here).total_cmp(&dist(pts[b].pos, here))).unwrap_or(0);
        let n = &mut self.npcs[i];
        (n.path, n.cursor, n.posted, n.fails) = (Some(path), Cursor::new(near), false, 0);
        n_clear(n);
        if n.main == DEFAULT {
            n.sub = sub::GOTOROUTE;
        }
        true
    }

    /// Script `StareAtActor` / `StareAtLocation` (#130/#131, `FUN_00486f50`): stop and look at `at`
    /// for `ticks`, then resume **[inf: modelled as a calm WONDERING-WATCHING without alert]**.
    pub fn stare_at(&mut self, scene: &mut Scene, sprite: usize, at: Vec2, ticks: u64, tick: u64) -> bool {
        let Some(i) = self.npc_of(sprite) else { return false };
        if self.npcs[i].main != DEFAULT {
            return false;
        }
        self.halt(scene, i);
        self.face_point(scene, i, at);
        self.set(i, DEFAULT, sub::WONDERING_WATCHING, tick + ticks.max(1));
        true
    }

    /// Stop where the NPC stands.
    fn halt(&mut self, scene: &mut Scene, i: usize) {
        let s = &mut scene.sprites[self.npcs[i].sprite];
        let rhs = s.rhs.clone();
        let obj = &rhs.objects[s.object];
        let table = AnimTable::new(obj);
        if let Some(m) = s.motion.as_deref_mut()
            && m.is_moving()
        {
            m.stop(obj, &table);
            sync(s);
        }
        self.npcs[i].goal = None;
    }

    /// Turn to facing `dir` at once **[inf: the game turns over a few ticks, `FUN_00412f70`]**.
    fn face(&mut self, scene: &mut Scene, i: usize, dir: u8) {
        let s = &mut scene.sprites[self.npcs[i].sprite];
        let obj = &s.rhs.objects[s.object];
        let table = AnimTable::new(obj);
        if let Some(m) = s.motion.as_deref_mut() {
            m.dir = dir & 15;
            if let Some(g) = table.group(obj, m.anim, m.dir) {
                m.group = g;
                s.group = g;
            }
        }
    }

    pub fn rng_state(&self) -> u32 {
        self.rng
    }

    pub fn set_rng_state(&mut self, rng: u32) {
        self.rng = rng;
    }

    pub fn rebuild_sprite_index(&mut self) {
        self.sprite_npc.clear();
        self.strike_fatigue.clear();
        for (i, n) in self.npcs.iter().enumerate() {
            self.sprite_npc.insert(n.sprite, i);
        }
    }

    /// Sorted per-NPC strike fatigue counters for deterministic save/restore.
    pub fn strike_fatigue_entries(&self) -> Vec<(usize, [u16; 9])> {
        let mut out: Vec<_> = self.strike_fatigue.iter().map(|(&k, &v)| (k, v)).collect();
        out.sort_unstable_by_key(|&(k, _)| k);
        out
    }

    /// Restore per-NPC strike fatigue counters from a mission save.
    pub fn restore_strike_fatigue(&mut self, entries: Vec<(usize, [u16; 9])>) {
        self.strike_fatigue = entries.into_iter().collect();
    }

    /// Sorted invisible sprite set (`SetInvisible` #180) for deterministic save/restore.
    pub fn invisible_sprites(&self) -> Vec<usize> {
        let mut out: Vec<_> = self.invisible.iter().copied().collect();
        out.sort_unstable();
        out
    }

    /// Restore invisible sprite set from a mission save.
    pub fn restore_invisible(&mut self, sprites: Vec<usize>) {
        self.invisible = sprites.into_iter().collect();
    }

    /// Sorted melee turn-wait deadlines for deterministic save/restore.
    pub fn turn_wait_entries(&self) -> Vec<(usize, u64)> {
        let mut out: Vec<_> = self.turn_wait.iter().map(|(&k, &v)| (k, v)).collect();
        out.sort_unstable_by_key(|&(k, _)| k);
        out
    }

    /// Restore melee turn-wait deadlines from a mission save.
    pub fn restore_turn_wait(&mut self, entries: Vec<(usize, u64)>) {
        self.turn_wait = entries.into_iter().collect();
    }

    /// Sorted active `RHSeekPoint` search queues for deterministic save/restore.
    pub fn seek_queue_entries(&self) -> Vec<(usize, Vec<SeekStep>)> {
        let mut out: Vec<_> = self
            .seek_queue
            .iter()
            .map(|(&k, q)| (k, q.iter().cloned().collect()))
            .collect();
        out.sort_unstable_by_key(|(k, _)| *k);
        out
    }

    /// Restore active `RHSeekPoint` search queues from a mission save.
    pub fn restore_seek_queue(&mut self, entries: Vec<(usize, Vec<SeekStep>)>) {
        self.seek_queue = entries.into_iter().map(|(k, v)| (k, v.into())).collect();
    }

    /// Sorted active `FUN_0043a220` search flags for deterministic save/restore.
    pub fn seek_flags_entries(&self) -> Vec<(usize, u16)> {
        let mut out: Vec<_> = self.seek_flags.iter().map(|(&k, &v)| (k, v)).collect();
        out.sort_unstable_by_key(|&(k, _)| k);
        out
    }

    /// Restore active `FUN_0043a220` search flags from a mission save.
    pub fn restore_seek_flags(&mut self, entries: Vec<(usize, u16)>) {
        self.seek_flags = entries.into_iter().collect();
    }

    /// Sorted active `intel >= 30` beggar inspection queues for deterministic save/restore.
    pub fn seek_beggars_entries(&self) -> Vec<(usize, Vec<usize>)> {
        let mut out: Vec<_> = self
            .seek_beggars
            .iter()
            .map(|(&k, q)| (k, q.iter().copied().collect()))
            .collect();
        out.sort_unstable_by_key(|(k, _)| *k);
        out
    }

    /// Restore active `intel >= 30` beggar inspection queues from a mission save.
    pub fn restore_seek_beggars(&mut self, entries: Vec<(usize, Vec<usize>)>) {
        self.seek_beggars = entries.into_iter().map(|(k, v)| (k, v.into())).collect();
    }

    /// Per level `RHSeekPoint` `(busy-until tick, taken)` for save/restore.
    pub fn seek_point_states(&self) -> Vec<(u64, bool)> {
        self.seek_points.iter().map(|sp| (sp.busy, sp.taken)).collect()
    }

    /// Restore level `RHSeekPoint` state; entries beyond the level's points are ignored.
    pub fn restore_seek_point_states(&mut self, states: &[(u64, bool)]) {
        for (sp, &(busy, taken)) in self.seek_points.iter_mut().zip(states) {
            (sp.busy, sp.taken) = (busy, taken);
        }
        let n = self.seek_points.len();
        for q in self.seek_queue.values_mut() {
            for st in q.iter_mut() {
                st.point = st.point.filter(|&k| k < n);
            }
        }
    }

    fn face_point(&mut self, scene: &mut Scene, i: usize, p: Vec2) {
        let me = self.pos(scene, i);
        if dist(me, p) > 1.0 {
            self.face(scene, i, dir_from_vector(p.0 - me.0, p.1 - me.1));
        }
    }
}

/// Merge raw `HIRN/HOLE` records within [`SEEK_MERGE_RADIUS`] (10 px) on the same layer into
/// level `RHSeekPoint`s (`0x418390`, `0x521c10`, `0x522070`) [C].
pub fn build_seek_points(raw: &[crate::formats::mission::SeekPointRecord]) -> Vec<SeekPoint> {
    let mut out: Vec<SeekPoint> = Vec::new();
    for rec in raw {
        let pos = (f32::from(rec.x), f32::from(rec.y));
        let dir = (rec.dir & 15) as u8;
        if let Some(existing) = out
            .iter_mut()
            .rev()
            .find(|sp| sp.layer == rec.layer && (sp.pos.0 - pos.0).hypot(sp.pos.1 - pos.1) <= SEEK_MERGE_RADIUS)
        {
            if !existing.dirs.contains(&dir) {
                existing.dirs.push(dir);
            }
        } else {
            out.push(SeekPoint {
                pos,
                area: rec.area,
                layer: rec.layer,
                dirs: vec![dir],
                busy: 0,
                taken: false,
            });
        }
    }
    out
}

fn sight_regrow(n: &Npc) -> Option<u16> {
    let r = ((n.idle_ticks & SIGHT_REGROW_MASK) >> SIGHT_REGROW_SHIFT) as u16;
    (r > 0).then_some(r)
}

fn set_sight_regrow(n: &mut Npc, range: u16) {
    n.idle_ticks = (n.idle_ticks & !SIGHT_REGROW_MASK) | (u32::from(range) << SIGHT_REGROW_SHIFT);
}

fn n_clear(n: &mut Npc) {
    n.prog.clear();
    n.goal = None;
}

fn plan(nav: &NavMesh, m: &Mover, to: Vec2, to_layer: Option<u16>, house: Option<usize>, user: crate::nav::DoorUser) -> Option<Vec<crate::nav::PathPoint>> {
    let (start_area, start_pos) = m.plan_from();
    let start_layer = m.climb.transit.as_ref().map_or(m.layer, |t| t.end().layer);
    let fa = start_area.or_else(|| nav.resolve(start_pos, Some(start_layer), 32).map(|r| r.0))?;
    let (ta, tp) = house
        .map(|a| (a, to))
        .or_else(|| nav.resolve(to, to_layer.or(Some(start_layer)), 48))
        .or_else(|| nav.resolve(to, None, 48))?;
    // Guards use doors, stairs and ladders but never jump or climb walls; each kind of character has
    // its own door lock (`crate::nav::DoorUser`).
    nav.find_path_caps(fa, start_pos, ta, tp, crate::nav::Caps::npc(user))
}

/// Copy mover state into the sprite fields (as `scene::sync_motion`).
fn sync(s: &mut crate::scene::Sprite) {
    let Some(m) = s.motion.as_deref() else { return };
    let a = s.rhs.objects[s.object].anchor;
    s.pos = m.feet();
    s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32);
    s.sort_y = s.pos.1;
    s.group = m.group;
    s.anim = m.anim;
    if !m.is_moving() {
        s.anim_start = m.anim_start;
    }
}

pub fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.0 - b.0).powi(2) + ((a.1 - b.1) * Y_STRETCH).powi(2)).sqrt()
}

/// Walk area → the WOAW obstacles that name it (`FUN_004ef63c` registers every WOAW with `has_area`
/// bit 2, `+0x15c`, onto the area's list `+0xa4`, without requiring `WOAW_PROJECTION` bit 0) [bin].
fn area_prisms(scene: &Scene) -> HashMap<usize, Vec<usize>> {
    let mut out: HashMap<usize, Vec<usize>> = HashMap::new();
    let Some(nav) = scene.nav.as_ref() else { return out };
    for (k, o) in scene.level.obstacles.iter().enumerate() {
        if let Some((flat, _)) = o.area
            && let Some(Some(a)) = nav.flat.get(usize::from(flat))
        {
            out.entry(*a).or_default().push(k);
        }
    }
    out
}

#[cfg(test)]
mod tests;
