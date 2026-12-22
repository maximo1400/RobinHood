//! Animation (= action) ids used by hero actions and combat. Evidence per id in `notes/anim-ids.md`.

/// FUN_00475bd0
pub const CROUCH_DOWN: u16 = 13;
pub const CROUCH_IDLE: u16 = 14;
pub const CROUCH_WALK: u16 = 16;
pub const STAND_UP: u16 = 18;
/// FUN_004748f0 FUN_00475bd0 [bin]
pub const HIT: u16 = 40;
/// FUN_004748f0 FUN_00474ad0 FUN_00475bd0 [bin]
pub const HIT_DEAD: u16 = 41;
/// FUN_004748f0 FUN_00475bd0 FUN_0046bcf0 [bin + data]
pub const HIT_CROUCHED: u16 = 42;
/// FUN_004748f0 FUN_00474ad0 FUN_00475bd0 FUN_0046bcf0 [bin + data]
pub const HIT_DEAD_CROUCHED: u16 = 43;
/// FUN_00474ad0 FUN_00483d90 FUN_00475bd0 [bin]
pub const FALL_KO: u16 = 44;
/// FUN_00475bd0 FUN_0046bcf0 [bin]
pub const DEAD_FALL_LIE: u16 = 45;
/// FUN_00474ad0 FUN_00483d90 FUN_00475bd0 FUN_00484050 [bin]
pub const KNOCKED_FLAT: u16 = 46;
/// FUN_00475bd0 FUN_0046bcf0 [bin]
pub const DEAD_HIT_LIE: u16 = 47;
/// FUN_00475bd0 FUN_0046bcf0 [bin]
pub const KO_LIE: u16 = 48;
/// FUN_00483d90 FUN_00474d60 FUN_00475bd0 FUN_0046bcf0 [bin]
pub const GET_UP: u16 = 49;
/// Heavy / sword-blow stagger in sword stance (`human+0x144` in `7..=11, 15`), alive without KO
/// (`FUN_00474ad0` / `FUN_00474d60`, `FUN_00475bd0` case 29: ends `FUN_0046bcf0(1, 7)`) [bin].
pub const HIT_SWORD_STAGGER: u16 = 102;
/// FUN_00474d60 0x47520b FUN_00483d90 0x483ed3 FUN_00475bd0 FUN_0046bcf0 [bin]
pub const SWORD_DAZED: u16 = 103;
/// FUN_004748f0 0x474983 FUN_00475bd0 FUN_0046bcf0 [bin]
pub const HIT_SWORD: u16 = 104;
/// FUN_004748f0 FUN_00474ad0 FUN_00474d60 FUN_00475bd0 [bin]
pub const HIT_DEAD_SWORD: u16 = 105;
/// FUN_00474ad0 FUN_00474d60 FUN_00483d90 FUN_00475bd0 FUN_0046bcf0 [bin]
pub const FALL_KO_SWORD: u16 = 107;
/// FUN_00475bd0 FUN_0046bcf0 [bin]
pub const KO_LIE_SWORD: u16 = 108;
/// FUN_00474d60 FUN_00483d90 FUN_00475bd0 FUN_0046bcf0 [bin]
pub const GET_UP_SWORD: u16 = 110;
/// FUN_004748f0 0x47498f FUN_00475bd0 FUN_0046bcf0 [bin + data]
pub const HIT_BOW: u16 = 111;
/// FUN_004748f0 FUN_00474ad0 FUN_00474d60 FUN_00475bd0 [bin]
pub const HIT_DEAD_BOW: u16 = 112;
/// FUN_00474ad0 FUN_00474d60 FUN_00483d90 FUN_00475bd0 FUN_0046bcf0 [bin]
pub const FALL_KO_BOW: u16 = 114;
/// FUN_00475bd0 FUN_0046bcf0 [bin]
pub const KO_LIE_BOW: u16 = 115;
/// FUN_00474d60 FUN_00483d90 FUN_00475bd0 [bin]
pub const GET_UP_BOW: u16 = 117;
/// FUN_00475bd0
pub const BOW_DRAW: u16 = 85;
pub const BOW_PUT_AWAY: u16 = 86;
/// FUN_0047bb60
pub const BOW_SHOOT: u16 = 93;
/// [bin + vis]
pub const BOW_SHOOT_ARC: u16 = 94;
/// 0x472b88 [bin + vis]
pub const BOW_RAISE: u16 = 90;
/// 0x472747 [bin]
pub const BOW_STRETCH: u16 = 87;
/// Held pose of a drawn bow (dispatcher case 0x15) [bin].
pub const BOW_HOLD: u16 = 89;
/// Let the string go without a shot, before [`BOW_PUT_AWAY`] (element 0x20) [bin].
pub const BOW_RELAX: u16 = 88;
/// FUN_0046e2e0 [bin + data]
pub const BOW_BEND: u16 = 234;
pub const BOW_STRAIGHTEN: u16 = 235;
pub const BOW_BENT: u16 = 236;
pub const BOW_SHOOT_DOWN: u16 = 237;
pub const LEAVE_PARAPET: u16 = 208;
pub const ARROW: u16 = 95;
/// 0x574a70
pub const TAKE_BODY: u16 = 101;
/// 0x574db0
pub const LEAVE_BODY: u16 = 102;
pub const BODY_LIFTED: u16 = 118;
pub const BODY_CARRIED: u16 = 119;
pub const BODY_DROPPED: u16 = 178;
/// [bin `0x498914`, `+0x1dc` = 0x78]
pub const BODY_TO_HANGING: u16 = 120;
/// Body hanging (orders 186 / 187 without skill 25) [bin, `+0x1dc` = 0x79].
pub const BODY_HANGING: u16 = 121;
/// Hanging body put down (order 188 without skill 25) [bin, `+0x1dc` = 0xb3].
pub const BODY_HANGING_DROPPED: u16 = 179;
/// 0x494920 0x494f99 0x496510 0x4988da [bin] [data]
pub const CARRY_LIFT: u16 = 185;
/// 0x498d4a [bin + data]
pub const CARRY_HOLD: u16 = 186;
/// 0x498e78 FUN_00468f40 [bin]
pub const CARRY_WALK: u16 = 187;
/// 0x494fe6 0x498b7a [bin]
pub const CARRY_PUT_DOWN: u16 = 188;
/// 0x4966ea FUN_00468f40 [bin]
pub const LEGUP_WALK: u16 = 201;
/// FUN_00475bd0
pub const PUNCH: u16 = 123;
pub const PICKPOCKET: u16 = 124;
/// 0x474016 [data] 0x477166 [bin]
pub const FINISH_OFF: u16 = 100;
/// 0x495cfa 0x49a607 [bin + data]
pub const TIE_UP: u16 = 240;
/// 0x4725a3 [bin]
pub const TIED_LIE: u16 = 219;
/// Search a knocked-out, tied, or dead body for money (key frame takes `+0x4f0`; Robin / Marian).
pub const SEARCH_BODY: u16 = 122;
/// 0x495304..0x49536e [bin] [data]
pub const PICK_UP: u16 = 126;
pub const PICK_UP_CROUCHED: u16 = 248;
/// Take a thrown net, with or without somebody in it (element 0x54 on a type 9 element → order 169, `0x4953ac`
/// PC, `0x474590` soldier; 126 for who lacks the anim, `0x47839b`) [bin].
/// [data]
pub const TAKE_NET: u16 = 169;
pub const SEARCH_BODY_CROUCHED: u16 = 282;
/// FUN_00475bd0 [bin] [data]
pub const WAKE_COMRADE: u16 = 189;
/// 0x496510 [bin] [data]
pub const HEAL: u16 = 217;
/// 0x497e3d [bin]
pub const HEAL_SELF: u16 = 238;
pub const KNEEL_DOWN: u16 = 158;
/// [data+vis]
pub const KNEELING: u16 = 159;
pub const KNEEL_UP: u16 = 160;
/// A soldier stoops to look at a beggar: element 0x8a plays 153, the posture's idle is 152, element 0x8b plays 154
/// (`0x4280f7`, `0x42a1f2`, `0x412856`, `0x4a4016`, `0x4a4087`) [bin] (the idle is [inf]).
pub const STOOP_HOLD: u16 = 152;
pub const STOOP_DOWN: u16 = 153;
pub const STOOP_UP: u16 = 154;
/// The gallop of a charge with the lance or sword out (`0x48162b`) [bin].
pub const CHARGE: u16 = 156;
/// The civilians' and guards' deep bow (mission start action 270, sprite posture 24): 268 bows down, 270 holds it,
/// 269 straightens up (`0x4725ba`, `0x47868a`, `0x4786b2`) [bin] [data]
pub const BOW_DOWN_LOW: u16 = 268;
pub const BOW_UP: u16 = 269;
pub const BOWING_LOW: u16 = 270;
/// FUN_004820e0
pub const PARRY_RAISE: u16 = 76;
pub const PARRY_HOLD: u16 = 77;
pub const PARRY_LOWER: u16 = 78;
pub const SWORD_STRIKE_FIRST: u16 = 67;
/// FUN_004df950 [bin]
pub const THROW_PURSE: u16 = 124;
/// FUN_004df7b0 [bin]
pub const THROW_APPLE: u16 = 218;
/// FUN_004dfb50 [bin]
pub const CATAPULT: u16 = 220;
/// FUN_004e14a0 [bin]
pub const EAT_MEAT: u16 = 238;
/// FUN_004e1630 [bin]
pub const WHISTLE: u16 = 254;
/// FUN_004dfe70 [bin]
pub const THROW_NET: u16 = 168;
/// FUN_004dfcf0 [bin]
pub const THROW_WASPS: u16 = 243;
/// FUN_004e0030 [bin]
pub const SET_ALE: u16 = 241;
/// 0x496510 [bin]
pub const SET_ALE_CROUCHED: u16 = 248;
/// FUN_004df330 [bin]
pub const STRANGLE: u16 = 244;
/// 0x4a2590 [bin]
pub const STOPPED: u16 = 96;
/// FUN_00475bd0 [bin]
pub const NETTED: u16 = 133;
/// 0x4a3040 [bin]
pub const DRINK_ALE: u16 = 165;
/// Flail at a wasp: element 0x89 → order 0xa6, queued `profile +0x42` times [bin].
pub const STUNG: u16 = 166;
