//! Animation (= action) ids used by hero actions and combat. Evidence per id in `notes/anim_table.json`.

/// Crouch down (`FUN_00475bd0`; keyset1 C).
pub const CROUCH_DOWN: u16 = 13;
/// Crouched idle loop (idle actions 0, 1, 3 and 0xe in the noise code).
pub const CROUCH_IDLE: u16 = 14;
/// Crouched (sneak) walk loop.
pub const CROUCH_WALK: u16 = 16;
/// Get up from crouching (keyset1 S).
pub const STAND_UP: u16 = 18;
/// Hit while standing, alive (`FUN_004748f0`, `FUN_00475bd0` case 0) [bin].
pub const HIT: u16 = 40;
/// Hit while standing, killed (`FUN_004748f0` / `FUN_00474ad0`, `FUN_00475bd0` case 1) [bin].
pub const HIT_DEAD: u16 = 41;
/// Hit while crouched (`sprite+0x8c == 10`), alive (`FUN_004748f0`, `FUN_00475bd0` case 2:
/// ends `FUN_0046bcf0(0xa, 0)`, staying crouched; PC-only) [bin + data].
pub const HIT_CROUCHED: u16 = 42;
/// Hit while crouched, killed (`FUN_004748f0` / `FUN_00474ad0`, `FUN_00475bd0` case 3:
/// ends `FUN_0046bcf0(0xc, 0)`; PC-only) [bin + data].
pub const HIT_DEAD_CROUCHED: u16 = 43;
/// Knocked down while standing, knocked out (`FUN_00474ad0` / `FUN_00483d90` pseudo-order 315,
/// `FUN_00475bd0` case 4) [bin].
pub const FALL_KO: u16 = 44;
/// Dead-lie loop after a standing fall (`FUN_00475bd0` case 5: `FUN_0046bcf0(0xd, 0)`) [bin].
pub const DEAD_FALL_LIE: u16 = 45;
/// Knocked flat / KO while crouched (`FUN_00474ad0` / `FUN_00483d90` pseudo-order 318 = case 0x48
/// of `FUN_00475bd0`, `FUN_00484050(order, 0x2e)`; ends in posture 3 lying or 13 dead; PC-only) [bin].
pub const KNOCKED_FLAT: u16 = 46;
/// Dead-lie loop after a standing hit (`FUN_00475bd0` case 6: `FUN_0046bcf0(0xc, 0)`) [bin].
pub const DEAD_HIT_LIE: u16 = 47;
/// Knocked-out lie loop while unarmed (`FUN_00475bd0` case 7: `FUN_0046bcf0(3, 0)`) [bin].
pub const KO_LIE: u16 = 48;
/// Get up after standing or crouched knock-down (`FUN_00483d90` / `FUN_00474d60` queue `0x31`;
/// `FUN_00475bd0` case 0 ends `FUN_0046bcf0(1, 0)`) [bin].
pub const GET_UP: u16 = 49;
/// Legacy alias for [`SWORD_DAZED`] (`0x67 = 103`), previously mistaken for crouched get-up;
/// `FUN_00474d60` pairs crouched `46` with [`GET_UP`] (`49`), while `103` is the sword-stance
/// dazed stagger queued after [`GET_UP_SWORD`] (`110`) when `ko_meter > 40` [bin].
pub const GET_UP_FLAT: u16 = 103;
/// Heavy / sword-blow stagger in sword stance (`human+0x144` in `7..=11, 15`), alive without KO
/// (`FUN_00474ad0` / `FUN_00474d60`, `FUN_00475bd0` case 29: ends `FUN_0046bcf0(1, 7)`) [bin].
pub const HIT_SWORD_STAGGER: u16 = 102;
/// Sword-stance dazed / weakened stagger queued after [`GET_UP_SWORD`] when `ko_meter > 40`
/// (`FUN_00474d60` `0x47520b`, `FUN_00483d90` `0x483ed3`, `FUN_00475bd0` case 30: spawns titbit 2
/// stars and ends `FUN_0046bcf0(1, 7)`) [bin].
pub const SWORD_DAZED: u16 = 103;
/// Light hit while in sword stance (`FUN_004748f0` `0x474983`, `FUN_00475bd0` case 31:
/// faces opponent if fighting, ends `FUN_0046bcf0(1, 7)`) [bin].
pub const HIT_SWORD: u16 = 104;
/// Killed while in sword stance (`FUN_004748f0` / `FUN_00474ad0` / `FUN_00474d60`,
/// `FUN_00475bd0` case 32: ends `vfunc+0x44(dead ? 12 : 3)`, sub-posture 7) [bin].
pub const HIT_DEAD_SWORD: u16 = 105;
/// Dead-lie loop after [`HIT_DEAD_SWORD`] (`FUN_00475bd0` case 33: `FUN_0046bcf0(0xc, 7)`) [bin].
pub const DEAD_HIT_LIE_SWORD: u16 = 106;
/// Knocked down / KO while in sword stance (`FUN_00474ad0` / `FUN_00474d60` / `FUN_00483d90`
/// pseudo-order 317, `FUN_00475bd0` case 34: ends `FUN_0046bcf0(dead ? 13 : 3, 7)`) [bin].
pub const FALL_KO_SWORD: u16 = 107;
/// KO lie loop in sword stance (`FUN_00475bd0` case 35: `FUN_0046bcf0(3, 7)`) [bin].
pub const KO_LIE_SWORD: u16 = 108;
/// Dead-lie loop after [`FALL_KO_SWORD`] (`FUN_00475bd0` case 36: `FUN_0046bcf0(0xd, 7)`) [bin].
pub const DEAD_FALL_LIE_SWORD: u16 = 109;
/// Get up into sword stance after [`FALL_KO_SWORD`] (`FUN_00474d60` / `FUN_00483d90`,
/// `FUN_00475bd0` case 37: faces opponent if fighting, ends `FUN_0046bcf0(1, 7)`) [bin].
pub const GET_UP_SWORD: u16 = 110;
/// Light hit while in bow stance (`human+0x144` in `4..=6`, `FUN_004748f0` `0x47498f`,
/// `FUN_00475bd0` case 38: ends `FUN_0046bcf0(1, 4)`; bowmen only) [bin + data].
pub const HIT_BOW: u16 = 111;
/// Killed while in bow stance (`FUN_004748f0` / `FUN_00474ad0` / `FUN_00474d60`,
/// `FUN_00475bd0` case 39: ends `vfunc+0x44(dead ? 12 : 3)`, sub-posture 4) [bin].
pub const HIT_DEAD_BOW: u16 = 112;
/// Dead-lie loop after [`HIT_DEAD_BOW`] (`FUN_00475bd0` case 40: `FUN_0046bcf0(0xc, 4)`) [bin].
pub const DEAD_HIT_LIE_BOW: u16 = 113;
/// Knocked down / KO while in bow stance (`FUN_00474ad0` / `FUN_00474d60` / `FUN_00483d90`
/// pseudo-order 316, `FUN_00475bd0` case 41: ends `FUN_0046bcf0(dead ? 13 : 3, 4)`) [bin].
pub const FALL_KO_BOW: u16 = 114;
/// KO lie loop in bow stance (`FUN_00475bd0` case 42: `FUN_0046bcf0(3, 4)`) [bin].
pub const KO_LIE_BOW: u16 = 115;
/// Dead-lie loop after [`FALL_KO_BOW`] (`FUN_00475bd0` case 43: `FUN_0046bcf0(0xd, 4)`) [bin].
pub const DEAD_FALL_LIE_BOW: u16 = 116;
/// Get up into bow stance after [`FALL_KO_BOW`] (`FUN_00474d60` / `FUN_00483d90`,
/// `FUN_00475bd0` case 44: calls `vfunc+0x44(1)`, keeping sub-posture 4) [bin].
pub const GET_UP_BOW: u16 = 117;
/// Draw the bow (case 0x11 of `FUN_00475bd0`; ends in bow stance, posture 4).
pub const BOW_DRAW: u16 = 85;
/// Put the bow away (case 0x12; posture 0).
pub const BOW_PUT_AWAY: u16 = 86;
/// Shoot standing (case 0x18): the arrow leaves at the key frame (`FUN_0047bb60`).
pub const BOW_SHOOT: u16 = 93;
/// Shoot an arc, aiming up (case 0x19, sub-posture 5). A standing pose: earlier rounds took it for
/// the crouched shot, which does not exist (a crouched archer stands up) [bin + vis].
pub const BOW_SHOOT_ARC: u16 = 94;
/// From the level aim to the raised one (order 0x5a before an arc shot, `0x472b88`) [bin + vis].
pub const BOW_RAISE: u16 = 90;
/// The bow is up: nock and stretch, after [`BOW_DRAW`] and after every shot (`0x472747`) [bin].
pub const BOW_STRETCH: u16 = 87;
/// Let the string go without a shot, before [`BOW_PUT_AWAY`] (element 0x20) [bin].
pub const BOW_RELAX: u16 = 88;
/// An archer above his enemy bends over the parapet (element 0x1f, order 0xea: posture 0x13), stays
/// so (0xec), shoots down (0xed), straightens up (0xeb), or steps back to run (0xd0,
/// `FUN_0046e2e0`). All bowmen and crossbowmen have them [bin + data].
pub const BOW_BEND: u16 = 234;
pub const BOW_STRAIGHTEN: u16 = 235;
pub const BOW_BENT: u16 = 236;
pub const BOW_SHOOT_DOWN: u16 = 237;
pub const LEAVE_PARAPET: u16 = 208;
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
/// Body lifted to hang from the carrier's arms (drawn by order 185 when the carrier lacks skill 25:
/// MerryManC, skill 26) [bin `0x498914`, `+0x1dc` = 0x78].
pub const BODY_TO_HANGING: u16 = 120;
/// Body hanging (orders 186 / 187 without skill 25) [bin, `+0x1dc` = 0x79].
pub const BODY_HANGING: u16 = 121;
/// Hanging body put down (order 188 without skill 25) [bin, `+0x1dc` = 0xb3].
pub const BODY_HANGING_DROPPED: u16 = 179;
/// Little John's / MerryManC's own take-a-body: PC accept 0x494920 turns element 0x65 into order
/// 0xb9 (`0x494f99`), dispatcher 0x496510 case 0x24 (`0x4988da`) [bin]. Only the skill-25 / 26 PCs
/// (Little John 25, MerryManC 26 in `profile.cpf`) have anims 185–188 [data].
pub const CARRY_LIFT: u16 = 185;
/// Holding the body (order 186, case 0x25 `0x498d4a`; one frame) [bin + data].
pub const CARRY_HOLD: u16 = 186;
/// Walking with the body (order 187 = 0xbb, case 0x26 `0x498e78`): `FUN_00468f40` swaps any move
/// order to 0xbb in posture 0xb (carrying), so running is a carry walk too [bin].
pub const CARRY_WALK: u16 = 187;
/// Putting the body down (order 188, element 0x66 at `0x494fe6`; case 0x27 `0x498b7a`) [bin].
pub const CARRY_PUT_DOWN: u16 = 188;
/// Little John walking with a rider on his hands (order 201 = 0xc9, case 0x2a `0x4966ea`):
/// `FUN_00468f40` swaps any move order to 0xc9 in posture 0xf [bin].
pub const LEGUP_WALK: u16 = 201;
/// Take cover behind a raised shield (order 319 = 0x13f, element 0x6d; case 0x40 `0x499e57`) [bin].
/// No anim of its own: a walk to the bearer [bin].
pub const TAKE_COVER: u16 = 319;
/// Punch / knock out (case 0x2e of `FUN_00475bd0`).
pub const PUNCH: u16 = 123;
/// Pickpocket a standing unaware NPC (RobinHood / RobinTown only) **[vis]**.
pub const PICKPOCKET: u16 = 124;
/// Finishing blow on a knocked-out soldier (element 0x45 → order 0x64, `0x474016`; skill 29: Will and
/// MerryManB, who alone among the heroes have the anim [data]): the key frame kills (`0x477166`) [bin].
pub const FINISH_OFF: u16 = 100;
/// Tie up a knocked-out character (element 0x72 → order 0xf0, `0x495cfa`; PC dispatcher case 0x30,
/// `0x49a607`). Only Tuck, Stuteley and MerryManA have it, the owners of skill 27 [bin + data].
pub const TIE_UP: u16 = 240;
/// Lying tied up, one frame looped (posture 0x12 → order 0xdb, `0x4725a3`) [bin].
pub const TIED_LIE: u16 = 219;
/// Search a knocked-out, tied, or dead body for money (key frame takes `+0x4f0`; Robin / Marian).
pub const SEARCH_BODY: u16 = 122;
/// Pick up something from the ground (element 0x54 → order 126, crouched 248: `0x495304..0x49536e`) [bin].
/// Every hero has both [data].
pub const PICK_UP: u16 = 126;
pub const PICK_UP_CROUCHED: u16 = 248;
/// Take a thrown net, with or without somebody in it (element 0x54 on a type 9 element → order 169,
/// `0x4953ac` PC, `0x474590` soldier; 126 for who lacks the anim, `0x47839b`) [bin]. Only soldiers have it
/// [data].
pub const TAKE_NET: u16 = 169;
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
