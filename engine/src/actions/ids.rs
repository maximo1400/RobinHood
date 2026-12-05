//! Animation (= action) ids used by hero actions and combat. Evidence per id in `notes/anim_table.json`.

/// Crouch down (`FUN_00475bd0`; keyset1 C).
pub const CROUCH_DOWN: u16 = 13;
/// Crouched idle loop (idle actions 0, 1, 3 and 0xe in the noise code).
pub const CROUCH_IDLE: u16 = 14;
/// Crouched (sneak) walk loop.
pub const CROUCH_WALK: u16 = 16;
/// Get up from crouching (keyset1 S).
pub const STAND_UP: u16 = 18;
/// Hit while standing, alive (`FUN_004748f0`).
pub const HIT: u16 = 40;
/// Hit while standing, killed (`FUN_004748f0` / `FUN_00474ad0`).
pub const HIT_DEAD: u16 = 41;
/// Knocked down while standing, knocked out (`FUN_00474ad0`; pseudo-action 315).
pub const FALL_KO: u16 = 44;
/// Get up after a knock-out (`FUN_00483d90` queues 0x31).
pub const GET_UP: u16 = 49;
/// Knocked flat from lying / crouched (pseudo-order 318 = case 0x48 of `FUN_00475bd0`,
/// `FUN_00484050(order, 0x2e)`; ends in posture 3).
pub const KNOCKED_FLAT: u16 = 46;
/// Get up after [`KNOCKED_FLAT`] (`FUN_00483d90` pairs 0x67 with the crouched knock-down).
pub const GET_UP_FLAT: u16 = 103;
/// Draw the bow (case 0x11 of `FUN_00475bd0`; ends in bow stance, posture 4).
pub const BOW_DRAW: u16 = 85;
/// Put the bow away (case 0x12; posture 0).
pub const BOW_PUT_AWAY: u16 = 86;
/// Shoot standing (case 0x18): the arrow leaves at the key frame (`FUN_0047bb60`).
pub const BOW_SHOOT: u16 = 93;
/// Shoot crouched (case 0x19).
pub const BOW_SHOOT_CROUCHED: u16 = 94;
/// Flying arrow (`ACCESSORIES_Arrow.rhs`, object "ACCESSOIRES Fleche", 16 directions × 9 frames).
pub const ARROW: u16 = 95;
/// Bend down and take a body (`RecordTakeCorpse` 0x574a70 → action 0x65).
pub const TAKE_BODY: u16 = 101;
/// Put a body down / straighten up (`RecordLeaveCorpse` 0x574db0 → action 0x66).
pub const LEAVE_BODY: u16 = 102;
/// Body being lifted onto a shoulder (played by the carried character).
pub const BODY_LIFTED: u16 = 118;
/// Body on a shoulder (one frame).
pub const BODY_CARRIED: u16 = 119;
/// Body put down from the shoulder, ends lying (visual: frames go shoulder → lying).
pub const BODY_DROPPED: u16 = 178;
/// Punch / knock out (case 0x2e of `FUN_00475bd0`).
pub const PUNCH: u16 = 123;
/// Pickpocket a standing unaware NPC (RobinHood / RobinTown only) **[vis]**.
pub const PICKPOCKET: u16 = 124;
/// Search a knocked-out, tied, or dead body for money (key frame takes `+0x4f0`; Robin / Marian).
pub const SEARCH_BODY: u16 = 122;
/// Crouched variant of [`SEARCH_BODY`] (Robin / Marian).
pub const SEARCH_BODY_CROUCHED: u16 = 282;
/// Wake a knocked-out comrade (order 189: `FUN_00475bd0` case 189 zeroes the target's KO meter at
/// the key frame) [bin]. Soldiers, Little John, Marian, MerryManB and a few others have it [data].
pub const WAKE_COMRADE: u16 = 189;
/// Heal a teammate (order 217, PC dispatcher 0x496510 case 0x2b) [bin]; LadyMarian and MerryManB
/// have it [data].
pub const HEAL: u16 = 217;
/// Heal oneself: the same order plays 238 when the target is the healer (0x497e3d) [bin].
pub const HEAL_SELF: u16 = 238;
/// Kneel down (soldiers; a guard bending over a body) **[vis]**.
pub const KNEEL_DOWN: u16 = 158;
/// Kneeling loop **[data+vis]**.
pub const KNEELING: u16 = 159;
/// Stand up from kneeling **[vis]**.
pub const KNEEL_UP: u16 = 160;
/// Sword strikes 67..75 (`FUN_004820e0` maps them to strike slots 0, 1, 4, 3, 8, 7, 6, 5, 2).
pub const SWORD_STRIKE_FIRST: u16 = 67;
/// Throw a purse (item 4): order 0x7c = 124, the pickpocket animation id, built from element 0x5a
/// (`FUN_004df950` → PC accept case 0x5a) [bin].
pub const THROW_PURSE: u16 = 124;
/// Throw an apple (item 11): order 0xda, element 0x58 (`FUN_004df7b0`) [bin].
pub const THROW_APPLE: u16 = 218;
/// Use the catapult (item 5): order 0xdc, element 0x59 (`FUN_004dfb50`) [bin].
pub const CATAPULT: u16 = 220;
/// Eat a leg of lamb (items 13 / 14): order 0xee, element 0x69 (`FUN_004e14a0`) [bin]; the same id as
/// the heal-oneself animation [`HEAL_SELF`].
pub const EAT_MEAT: u16 = 238;
/// Whistle (item 20): order 0xfe, element 0x75 (`FUN_004e1630`) [bin].
pub const WHISTLE: u16 = 254;
/// Throw the net (item 17): order 0xa8, element 0x5c (`FUN_004dfe70`) [bin].
pub const THROW_NET: u16 = 168;
/// Throw the wasps' nest (item 19): order 0xf3, element 0x5b (`FUN_004dfcf0`) [bin].
pub const THROW_WASPS: u16 = 243;
/// Set down an ale (item 12): order 0xf1, element 0x68 (`FUN_004e0030`) [bin].
pub const SET_ALE: u16 = 241;
/// Crouched variant of [`SET_ALE`]: order 0x143, played as 0xf8 = 248 by case 0x31 of 0x496510 [bin].
pub const SET_ALE_CROUCHED: u16 = 248;
/// Strangle (item 8): order 0xf4, element 0x73 (`FUN_004df330`) [bin].
pub const STRANGLE: u16 = 244;
/// A soldier stopped by `EVENT-STOP` (element 0x46 in the soldier accept 0x4a2590 queues order 0x60) [bin].
pub const STOPPED: u16 = 96;
/// Struggling under the net: element 0x2c → order 0x144 (pseudo case 0x4a of `FUN_00475bd0`) plays 0x85
/// looped [bin].
pub const NETTED: u16 = 133;
/// Drink an ale: element 0x8d → order 0xa5 (soldier dispatcher 0x4a3040) [bin].
pub const DRINK_ALE: u16 = 165;
/// Flail at a wasp: element 0x89 → order 0xa6, queued `profile +0x42` times [bin].
pub const STUNG: u16 = 166;
/// Soldier walk anim `0x8f` (143): played by soldier dispatcher `0x4a3040` case 6 when alert posture
/// `[+0xa2c] != 0` (66 px / 22 ticks = 3 px/tick vs walk 6's 88 px / 22 ticks); used by the engine
/// for drunk walking guards when present in `.rhs` (`0x4a34de`/`0x4a3565`).
pub const DRUNK_WALK: u16 = 143;
