# Animation / action ids with a known meaning

`id | name | confidence | evidence`. Ids without a row have no name yet. Which characters have a group, with example
frames: `python3 -I tools/rhanim.py json`. Meaning of the fields: `notes/animation.md`.

| id | name | conf. | evidence |
|---|---|---|---|
| 0 | idle_rest | binary+visual | FUN_00464b20 case 0 plays 0 then switches the order to 1 (and 1 back to 0); weapon planted |
| 1 | idle_rest_2 | binary+visual | alternates with 0 (FUN_00464b20 case 1) |
| 2 | rest_to_ready | visual | weapon lifted from the ground; ends in posture 1 |
| 3 | stand | data+visual | most common initial action of SCOT/TOTO/OILE/BORG (2,500+ actors); weapon ready, loops |
| 4 | ready_to_rest | visual | weapon put down |
| 5 | walk_start | binary+visual | 2 frames, move mode 5 (FUN_005b86b0); ends in posture 1 |
| 6 | walk | binary | RecordMove style 0/2 -> 6 (0x5740b0); 22 frames, 4 px/tick |
| 7 | stairs_walk | binary | FUN_0046a900 (stairs, AZ lift type 1): move action 6 walk becomes 7 on the stair side (0x126 for run 10) |
| 8 | walk_stop | binary+visual | 2 frames, mode 5, ends in posture 1 |
| 9 | run_start | binary+visual | 2 frames, mode 5 |
| 10 | run | binary | RecordMove style 1/3 -> 10 (0x5740b0); 16 frames, 7 px/tick |
| 11 | run_stop | visual | mode 5, ends in posture 1 |
| 12 | run_stop_2 | visual | mode 5, ends in posture 1 |
| 13 | crouch_down | binary+visual | FUN_00464b20 case 0xd sets posture 10 when done |
| 14 | crouch_idle | data+visual | initial action of 6 SCOT heroes; PCs only |
| 15 | crouch_walk_start | binary+visual | mode 5, posture 10 |
| 16 | crouch_walk | visual | sneaking cycle, 14 frames |
| 17 | crouch_walk_stop | binary+visual | posture 10 |
| 18 | stand_up | binary+visual | case 0x12: posture 1 when done |
| 19 | wall_mount_bottom | binary+visual | FUN_0046a000 (climbing wall, AZ lift type 3): bottom stop from the ground, after walking to the doorway (stop short by this anim's length) |
| 20 | wall_climb_up | binary+visual | FUN_0046a000 (climbing wall, AZ lift type 3): move order toward the shaft/doorway, frame mode 0, 3 px/frame |
| 21 | wall_climb_down | binary+visual | FUN_0046a000 (climbing wall, AZ lift type 3): move order down the shaft, frame mode 0 |
| 22 | wall_off_top | binary+visual | FUN_0046a000 (climbing wall, AZ lift type 3): top stop from the shaft (0xff instead when the door type is 6) |
| 23 | wall_off_bottom | binary+visual | FUN_0046a000 (climbing wall, AZ lift type 3): bottom stop from the shaft |
| 24 | wall_mount_top | binary+visual | FUN_0046a000 (climbing wall, AZ lift type 3): top stop from the top, after 0x32 turn and 0xd crouch (PCs) |
| 25 | jump_up_takeoff | binary+visual | FUN_0049dbc0 (PC jump planner); flight in PC dispatcher case 3 at 0x496914: kind-0 jump with dh >= 60 (100 crouched): faces the target, plays once |
| 26 | jump_up_flight | binary | FUN_0049dbc0 (PC jump planner); flight in PC dispatcher case 3 at 0x496914: flies at 15 px/tick to 60 below the landing point, round(L/15-1) ticks, mode 8 |
| 27 | jump_up_pull_up | binary+visual | FUN_0049dbc0 (PC jump planner); flight in PC dispatcher case 3 at 0x496914: pulls up onto the landing point |
| 28 | drop_hang | binary+visual | FUN_0049dbc0 (PC jump planner); flight in PC dispatcher case 3 at 0x496914: kind-0 jump with dh <= -60: hang from the edge |
| 29 | drop_fall | binary | FUN_0049dbc0 (PC jump planner); flight in PC dispatcher case 3 at 0x496914: falls at 20 px/tick to the landing point |
| 30 | drop_land | binary+visual | FUN_0049dbc0 (PC jump planner); flight in PC dispatcher case 3 at 0x496914: lands |
| 31 | hop_takeoff | binary | FUN_0049dbc0 (PC jump planner); flight in PC dispatcher case 3 at 0x496914: small height difference or kind != 0 |
| 32 | hop_flight | binary | FUN_0049dbc0 (PC jump planner); flight in PC dispatcher case 3 at 0x496914: 8 px/tick along an arc (FUN_004b6170 points) |
| 33 | hop_land | binary | FUN_0049dbc0 (PC jump planner); flight in PC dispatcher case 3 at 0x496914: lands (then 0xd crouch if crouched before) |
| 34 | ladder_mount_bottom | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): bottom stop (type 5) from the ground |
| 35 | ladder_climb_up | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): move order up the shaft, frame mode 0 (0x128 in notes: action that plays it) |
| 36 | ladder_off_top | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): top stop (type 4) from the shaft, then 0x12 stand up (PCs) |
| 37 | ladder_mount_top | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): top stop from the top, after 0x32 turn and 0xd crouch (PCs) |
| 38 | ladder_climb_down | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): move order down the shaft, frame mode 0 |
| 39 | ladder_off_bottom | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): bottom stop from the shaft |
| 40 | hit_stagger | binary+visual | FUN_004748f0 (blow reaction): standing and alive -> 40 |
| 41 | hit_dead | binary+visual | FUN_004748f0 / FUN_00474ad0: standing and killed -> 41 (falls forward) |
| 42 | crouched_hit | binary | FUN_004748f0: sprite posture 10 (crouched PCs), alive; ends FUN_0046bcf0(10, 0) |
| 43 | crouched_hit_dead | binary | FUN_004748f0 / FUN_00474ad0: crouched, killed (dispatcher case 3) |
| 44 | knocked_down | binary+visual | FUN_00474ad0: standing, knocked out -> 44; pseudo-action 315 (FUN_00475bd0 case 0x45) plays 44; falls backward and lies |
| 45 | lying_dead | data+visual | 1 frame; initial action of 11 actors |
| 46 | knocked_down_other | binary | FUN_00474ad0: other posture, knocked out -> 46; pseudo-action 318; also a crouched PC (sprite posture 10) hit by a knock-down strike (type 2/4/6 or slot 9: vfunc +0xb4 = FUN_00483d90) -> 318, ending lying (posture 3) |
| 47 | lying_face_down | data+visual | 1 frame; initial action of 57 actors |
| 48 | lying_on_back | data+visual | 1 frame |
| 49 | get_up | binary+visual | FUN_00483d90 queues 0x31 after a knock-out; frames lying -> standing |
| 50 | weapon_shouldered | visual | in-place cycle with the pole / bow shouldered; also element 0x4b (FUN_00472070) |
| 51 | run_from_shouldered | binary+visual | FUN_00464b20 case 0x1e: move order, ends running (FUN_0046bcf0(1, 3)) |
| 52 | sword_stance_enter | binary+visual | FUN_00475bd0 case 8: faces the opponent, ends (1, 7); element 0x32 |
| 53 | sword_stance_leave | binary+visual | FUN_00475bd0 case 9: ends (1, 0); element 0x33 (no opponent) |
| 54 | sword_stance_idle | binary+visual | order 54, FUN_00475bd0 case 10: the attack turn FUN_0047dc00 runs on every tick of it |
| 55 | sword_step_forward | data+visual | frame steps +3 px; legs move in the stance |
| 56 | sword_step_back | data+visual | frame steps -3 px |
| 57 | sword_sidestep_1 | data+visual | frame steps +3 px, legs spread sideways; the program picks it by the heading ([actions](actions.md)) |
| 58 | sword_sidestep_2 | data+visual | frame steps -3 px, the other side |
| 59 | sword_low_strike_1 | binary | Byte table 0x47881c: 59, 60, 63, 64 -> case 0xb of FUN_00475bd0: at the key frame, if the target posture +0x144 is 7..11 posts element 0x27 with strike 0xc (60, 64) or 0xd (59, 63) = 1 health damage (FUN_005c1dd0); a crouched victim (posture 10) takes nothing (FUN_0047e7d0 code 0). Ends standing (FUN_0046bcf0(1)); then +0x1cc -= vfunc300()/10. Requested by element 0x37 (60, or 64 when the mover is 20+ higher) / 0x38 (59 / 63), FUN_00472070, posted each sword-stance attack turn by FUN_0047dc00. |
| 60 | sword_low_strike_2 | binary | Byte table 0x47881c: 59, 60, 63, 64 -> case 0xb of FUN_00475bd0: at the key frame, if the target posture +0x144 is 7..11 posts element 0x27 with strike 0xc (60, 64) or 0xd (59, 63) = 1 health damage (FUN_005c1dd0); a crouched victim (posture 10) takes nothing (FUN_0047e7d0 code 0). Ends standing (FUN_0046bcf0(1)); then +0x1cc -= vfunc300()/10. Requested by element 0x37 (60, or 64 when the mover is 20+ higher) / 0x38 (59 / 63), FUN_00472070, posted each sword-stance attack turn by FUN_0047dc00. |
| 61 | sword_duck_1 | binary | Byte table 0x47881c: 61, 62, 65, 66 -> case 0xc of FUN_00475bd0: duck, no blow; ends standing (FUN_0046bcf0(1)). Requested by element 0x3a (61, or 65 when the mover is 20+ higher) / 0x39 (62 / 66), FUN_00472070; FUN_0047d560 posts it on the stance tick after the low strike 0x38 / 0x37. |
| 62 | sword_duck_2 | binary | Byte table 0x47881c: 61, 62, 65, 66 -> case 0xc of FUN_00475bd0: duck, no blow; ends standing (FUN_0046bcf0(1)). Requested by element 0x3a (61, or 65 when the mover is 20+ higher) / 0x39 (62 / 66), FUN_00472070; FUN_0047d560 posts it on the stance tick after the low strike 0x38 / 0x37. |
| 63 | sword_low_strike_3 | binary | Byte table 0x47881c: 59, 60, 63, 64 -> case 0xb of FUN_00475bd0: at the key frame, if the target posture +0x144 is 7..11 posts element 0x27 with strike 0xc (60, 64) or 0xd (59, 63) = 1 health damage (FUN_005c1dd0); a crouched victim (posture 10) takes nothing (FUN_0047e7d0 code 0). Ends standing (FUN_0046bcf0(1)); then +0x1cc -= vfunc300()/10. Requested by element 0x37 (60, or 64 when the mover is 20+ higher) / 0x38 (59 / 63), FUN_00472070, posted each sword-stance attack turn by FUN_0047dc00. |
| 64 | sword_low_strike_4 | binary | Byte table 0x47881c: 59, 60, 63, 64 -> case 0xb of FUN_00475bd0: at the key frame, if the target posture +0x144 is 7..11 posts element 0x27 with strike 0xc (60, 64) or 0xd (59, 63) = 1 health damage (FUN_005c1dd0); a crouched victim (posture 10) takes nothing (FUN_0047e7d0 code 0). Ends standing (FUN_0046bcf0(1)); then +0x1cc -= vfunc300()/10. Requested by element 0x37 (60, or 64 when the mover is 20+ higher) / 0x38 (59 / 63), FUN_00472070, posted each sword-stance attack turn by FUN_0047dc00. |
| 65 | sword_duck_3 | binary | Byte table 0x47881c: 61, 62, 65, 66 -> case 0xc of FUN_00475bd0: duck, no blow; ends standing (FUN_0046bcf0(1)). Requested by element 0x3a (61, or 65 when the mover is 20+ higher) / 0x39 (62 / 66), FUN_00472070; FUN_0047d560 posts it on the stance tick after the low strike 0x38 / 0x37. |
| 66 | sword_duck_4 | binary | Byte table 0x47881c: 61, 62, 65, 66 -> case 0xc of FUN_00475bd0: duck, no blow; ends standing (FUN_0046bcf0(1)). Requested by element 0x3a (61, or 65 when the mover is 20+ higher) / 0x39 (62 / 66), FUN_00472070; FUN_0047d560 posts it on the stance tick after the low strike 0x38 / 0x37. |
| 67 | sword_strike_slot0 | binary | FUN_004820e0 maps action 67 (0x43) to strike slot 0 of the RHSword profile (profile.cpf section 1); case 0xd of FUN_00475bd0 dispatches on the strike type (FUN_00481ef0/004801d0/004808f0/00480e90) and posts element 0x27 (FUN_00586270). Round 5 called 67-75 parries: corrected. |
| 68 | sword_strike_slot1 | binary | FUN_004820e0 maps action 68 (0x44) to strike slot 1 of the RHSword profile (profile.cpf section 1); case 0xd of FUN_00475bd0 dispatches on the strike type (FUN_00481ef0/004801d0/004808f0/00480e90) and posts element 0x27 (FUN_00586270). Round 5 called 67-75 parries: corrected. |
| 69 | sword_strike_slot4 | binary | FUN_004820e0 maps action 69 (0x45) to strike slot 4 of the RHSword profile (profile.cpf section 1); case 0xd of FUN_00475bd0 dispatches on the strike type (FUN_00481ef0/004801d0/004808f0/00480e90) and posts element 0x27 (FUN_00586270). Round 5 called 67-75 parries: corrected. |
| 70 | sword_strike_slot3 | binary | FUN_004820e0 maps action 70 (0x46) to strike slot 3 of the RHSword profile (profile.cpf section 1); case 0xd of FUN_00475bd0 dispatches on the strike type (FUN_00481ef0/004801d0/004808f0/00480e90) and posts element 0x27 (FUN_00586270). Round 5 called 67-75 parries: corrected. |
| 71 | sword_strike_slot8 | binary | FUN_004820e0 maps action 71 (0x47) to strike slot 8 of the RHSword profile (profile.cpf section 1); case 0xd of FUN_00475bd0 dispatches on the strike type (FUN_00481ef0/004801d0/004808f0/00480e90) and posts element 0x27 (FUN_00586270). Round 5 called 67-75 parries: corrected. |
| 72 | sword_strike_slot7 | binary | FUN_004820e0 maps action 72 (0x48) to strike slot 7 of the RHSword profile (profile.cpf section 1); case 0xd of FUN_00475bd0 dispatches on the strike type (FUN_00481ef0/004801d0/004808f0/00480e90) and posts element 0x27 (FUN_00586270). Round 5 called 67-75 parries: corrected. |
| 73 | sword_strike_slot6 | binary | FUN_004820e0 maps action 73 (0x49) to strike slot 6 of the RHSword profile (profile.cpf section 1); case 0xd of FUN_00475bd0 dispatches on the strike type (FUN_00481ef0/004801d0/004808f0/00480e90) and posts element 0x27 (FUN_00586270). Round 5 called 67-75 parries: corrected. |
| 74 | sword_strike_slot5 | binary | FUN_004820e0 maps action 74 (0x4a) to strike slot 5 of the RHSword profile (profile.cpf section 1); case 0xd of FUN_00475bd0 dispatches on the strike type (FUN_00481ef0/004801d0/004808f0/00480e90) and posts element 0x27 (FUN_00586270). Round 5 called 67-75 parries: corrected. |
| 75 | sword_strike_slot2 | binary | FUN_004820e0 maps action 75 (0x4b) to strike slot 2 of the RHSword profile (profile.cpf section 1); case 0xd of FUN_00475bd0 dispatches on the strike type (FUN_00481ef0/004801d0/004808f0/00480e90) and posts element 0x27 (FUN_00586270). Round 5 called 67-75 parries: corrected. |
| 76 | parry_raise | binary+visual | element 0x34 (SWORDFIGHT-PARADE, 0x473058) queues 76 / 77; dispatcher case 0x0e, sub-posture 10 at frame 3 |
| 77 | parry_hold | binary+visual | held guard (dispatcher case 0x0f), queued by elements 0x34..0x36 |
| 78 | parry_lower | binary+visual | element 0x36 (0x47310d); back to sub-posture 7 |
| 79 | parry_jump | binary+visual | element 0x35 (0x47318b): jump with the weapon held across, back to sub-posture 7 |
| 81 | walk_to_crouch_walk | binary+visual | FUN_00464b20 case 0x1f: move order, ends crouched and walking (10, 2) |
| 82 | crouch_walk_to_walk | binary+visual | FUN_00464b20 case 0x20: move order, ends (1, 2) |
| 83 | run_to_crouch_walk | binary+visual | FUN_00464b20 case 0x21: move order, ends (10, 2) |
| 84 | crouch_walk_to_run | binary+visual | FUN_00464b20 case 0x22: move order, ends running (1, 3) |
| 85 | bow_draw | binary+visual | FUN_00475bd0 case 0x11; ends with FUN_0046bd10(4) (bow stance) |
| 86 | bow_put_away | binary+visual | FUN_00475bd0 case 0x12; FUN_0046bd10(0) |
| 87 | bow_stretch | binary | 0x472747: element handler; dispatcher case 0x13 |
| 88 | bow_relax | binary | let the string go without a shot (element 0x20), case 0x14 |
| 89 | bow_aim_hold | binary+visual | held pose (dispatcher case 0x15) |
| 90 | bow_raise | binary+visual | 0x472b88: aim up for an arc shot, sub-posture 5 |
| 91 | bow_lower | binary | dispatcher case 0x17: back to sub-posture 4 |
| 92 | bow_aim_raised | binary+visual | held pose with the bow raised (case 0x15) |
| 93 | bow_shoot | binary+visual | FUN_00475bd0 case 0x18: key frame spawns the arrow (FUN_0047bb60), then posture 4 |
| 94 | bow_shoot_crouched | binary+visual | FUN_00475bd0 case 0x19: as 93, crouched |
| 95 | arrow_flight | binary+visual | ACCESSORIES_Arrow.rhs "ACCESSOIRES Fleche": 16 directions x 9 frames, the frame is the pitch: `4 + round(deg / 15)` clamped 0..8, so 4 is level (`0x4a6da5..0x4a6dc8`, `FUN_004a6cb0` [bin]); projectile object vtable 0x678288 |
| 96 | held_still | binary | elements 0x55 / 0x4a27e3 (frozen victim of a strangle); ends (1, 7) |
| 97 | hop_takeoff_melee | binary | Hop variants of a hero with melee opponents (`human+0x268` = count of the list `+0x264`, ctor `0x47171f`): `FUN_0049dbc0` queues 0x61, 0x63, 0x62 instead of 31, 32, 33 for the hop branch (|dh| below the threshold or kind != 0) when the count is not 0 (`0x49e395`), before the crouched / hands variants; a big jump (up / down) first ends every melee (`0x49ddbb` → `0x47ca50`). Only the four jumpers have them (RobinHood, RobinTown, WillScarlet, MerryManA, as 31-33). Take-off 97 (`0x49e3e5`, PC case `0x497583` with 31): ends `FUN_0046bcf0(9, 8)` (`0x4976e7`), 31 ends `(9, 2)`. Engine: `climb::anims::HOP_MELEE` |
| 98 | hop_land_melee | binary | Landing of the melee hop (`0x49e47f`, PC case `0x497702` with 33): ends `FUN_0046bcf0(1, 7)`, the sword stance is kept (33 ends `(1, 0)`); a landing with an opponent whose `+0xe0` differs from the hero's calls `0x47e1e0` (`0x4977ef`): a spacing step, skipped for a selected hero and for the trainer, so only a hero deselected in mid-hop could show it |
| 99 | hop_flight_melee | binary | Flight of the melee hop (`0x49e422`, PC case `0x496914` with 26 / 29 / 32): 8 px/tick along the arc like 32, ends `FUN_0046bcf0(9, 8)` (`0x496c1d`; 32 ends `(9, 2)`) |
| 100 | finish_off | binary+visual | element 0x45 (0x474016): stab downwards |
| 101 | take_body / sword_exhausted | binary | PC: RecordTakeCorpse 0x574a70 (action 0x65); order 101 in the sword stance = panting at fatigue >= 100 (element 0x44, FUN_00481d40) |
| 102 | leave_body / sword_stagger | binary | PC: RecordLeaveCorpse 0x574db0 (action 0x66); order 102 in the sword stance = heavy blow without KO (dispatcher case 0x1d) |
| 103 | sword_dazed | binary | queued after 110 when ko_meter > 40 (0x4751d5 / 0x483f2a); stars + EVENT-ADVERSARY-WEAK |
| 104 | sword_hit | binary | FUN_004748f0 0x474983: sword stance (human+0x144 in 7..11, 15), alive |
| 105 | sword_hit_dead | binary | FUN_004748f0 / FUN_00474ad0: sword stance, killed |
| 106 | sword_lie_face_down | binary+visual | FUN_00475bd0 cases 0x21 / 0x28: as 47, keeps the stance |
| 107 | sword_knocked_down | binary | FUN_00474ad0: sword stance, knocked out; pseudo-action 317 |
| 108 | sword_lie_on_back | binary+visual | FUN_00475bd0 cases 0x23 / 0x2a: as 48 (posture 3) |
| 109 | sword_lie_dead | binary+visual | FUN_00475bd0 cases 0x24 / 0x2b: as 45 (posture 13) |
| 110 | sword_get_up | binary | FUN_00483d90 queues 0x6e after 107 |
| 111 | bow_stance_hit | binary | FUN_004748f0: bow stance, alive -> 111 |
| 112 | bow_stance_hit_dead | binary | FUN_004748f0 / FUN_00474ad0: bow stance, killed -> 112 |
| 113 | bow_lie_face_down | binary+visual | FUN_00475bd0 cases 0x21 / 0x28: as 47, keeps the stance |
| 114 | bow_stance_knocked_down | binary | FUN_00474ad0: bow stance, knocked out -> 114; pseudo-action 316 |
| 115 | bow_lie_on_back | binary+visual | FUN_00475bd0 cases 0x23 / 0x2a: as 48 (posture 3) |
| 116 | bow_lie_dead | binary+visual | FUN_00475bd0 cases 0x24 / 0x2b: as 45 (posture 13) |
| 117 | bow_stance_get_up | binary | FUN_00483d90 queues 0x75 |
| 118 | body_lifted | visual | played by the carried character: lying -> over the carrier shoulder (5 frames) |
| 119 | body_carried | visual | carried character on the shoulder (1 frame) |
| 120 | body_to_hanging | binary+visual | Body lifted by a carrier without skill 25 (MerryManC, skill 26): PC case `0x4988da` (order 185) draws the body with 120 (`0x498b2e`, `+0x1dc` = 0x78) instead of 118 (0x76); engine `legup::CarryAnims` |
| 121 | body_hanging | binary+visual | Carried body of such a carrier (orders 186 / 187): `0x498e13` (`+0x1dc` = 0x79) instead of 119 (`0x498db8`); a body an NPC carries uses 119 when the carrier is a named hero (vfunc `+0xf8`), else 121 (`0x472575` / `0x47258f`); the PC hold case picks it with `FUN_0049d560(0x19)` (`0x498f3e..0x498f47`) |
| 122 | search_body | binary | crouched search of a body; key frame takes the purse at +0x4f0 |
| 123 | punch | binary+visual | FUN_00475bd0 case 0x2e (0x477a59): key frame FUN_00586210 KO hit 150 (item 3) / 80 / 40 (NPC) |
| 124 | pickpocket / throw_purse | binary | FUN_004df950 (purse); pickpocket is [eng] |
| 125 | give_alms | binary | hero gives a beggar money; the beggar answers with 265 (world/beggars.rs) |
| 126 | pick_up_item | binary | pick up a bonus item standing |
| 127 | roll | visual | forward roll; nearly all humans |
| 128 | legup_mount | binary | leg-up rider (actions/legup.rs, notes/actions.md) |
| 129 | legup_get_off | binary | leg-up rider (actions/legup.rs, notes/actions.md) |
| 130 | legup_on_hands | binary | leg-up rider (actions/legup.rs, notes/actions.md) |
| 131 | legup_launch | binary | leg-up rider (actions/legup.rs, notes/actions.md) |
| 132 | legup_hop | binary | leg-up rider (actions/legup.rs, notes/actions.md) |
| 133 | lying_unconscious | visual | lying, small loop (breathing) |
| 134 | hide_bush_start | binary+data | PC dispatcher `0x496510` case `0x497289` (`FUN_005b8050(order, 0x86, 1, 0)`, looped pose); one frame, about to dive; mission initial action 134 seen (`notes/actions.md` §8b) |
| 135 | hide_bush_enter | binary+data | case `0x4972b1`: plays once (5 frames / 17 ticks), then idle `FUN_0046bcf0(1, 0)` and mission message 0xf |
| 136 | in_bush | binary+data | case `0x49729f` (looped pose, one frame); mission initial action 136 seen |
| 137 | hide_bush_exit | binary+data | case `0x4972b1`, as 135 (5 frames / 8 ticks) |
| 138 | fist_blow | binary | key frame posts 149 to the target |
| 139 | staff_blow | binary | key frame posts 148 to the target |
| 140 | ready_idle | binary+visual | soldier case 140 (0x4a387a) queues element 0x84 (lower the weapon) |
| 141 | weapon_raise | binary+visual | element 0x83 -> order 141, sets +0xa2c (0x4a390d) |
| 142 | weapon_lower | binary+visual | element 0x84 -> order 142, clears +0xa2c (0x4a3994) |
| 143 | ready_walk | binary | soldier dispatcher 0x4a3040 with the weapon-ready flag +0xa2c set: order 6 (walk) plays this, drunk or not (0x4a348a) |
| 144 | ready_walk_start | binary | soldier dispatcher 0x4a3040 with the weapon-ready flag +0xa2c set: order 5 plays this |
| 145 | ready_run_from_shouldered | binary | order 51 → 0x4a39a0, push 0x91 at 0x4a3a24 |
| 146 | ready_walk_stop | binary | soldier dispatcher 0x4a3040 with the weapon-ready flag +0xa2c set: order 8 plays this |
| 147 | ready_run_to_walk | binary | soldier dispatcher 0x4a3040 with the weapon-ready flag +0xa2c set: order 11 plays this |
| 148 | ready_run_stop | binary | soldier dispatcher 0x4a3040 with the weapon-ready flag +0xa2c set: order 12 plays this |
| 149 | ready_run_start | binary | soldier dispatcher 0x4a3040 with the weapon-ready flag +0xa2c set: order 9 plays this |
| 150 | ready_turn | binary+data | order 50 (0x4a37d3 → 0x4a3819), zero stride. Run 10 keeps 10 (0x4a3705) |
| 151 | ready_stairs_walk | binary | soldier dispatcher 0x4a3040 with the weapon-ready flag +0xa2c set: order 7 plays this |
| 152 | stoop_hold | visual+inferred | bent over, leaning on the weapon: the idle of posture 15 after 153 (the engine plays it until the soldier is done) |
| 153 | stoop_down | binary+visual | soldier 0x4a4016: ends (1, 15). Element 0x8a (order 0x34, then 153; `0x4a2b44`) is posted at `0x4280f7` when a soldier inspects a real beggar (a disguised hero gets element 0x1d), and at `0x429f8f`, `0x42ad7c` |
| 154 | stoop_up | binary+visual | soldier 0x4a4087: back to (1, 7). Element 0x8b (order 154; `0x4a2bc2`) is posted when the inspection ends (`0x42a1f2`) and when a man in posture 15 returns to his post (`0x412856`) |
| 155 | shield_over_head | visual | soldier holds the shield over his head |
| 156 | rider_charge | binary+visual | one cycle of a mounted knight's charge (`Knight01..03`; the art is in every sword-bearing soldier file). It is the movement animation of order 290 (`FUN_00481150`, `0x48162b`), which `FUN_0044b940` starts through `FUN_00412240` flag 0xc001 in the states `ATTACKING-RIDER-CHARGING-*` 0xd0..0xd3; at its last frame the order turns into 10 (run). Soldier case 10 of the order dispatcher (`0x4a3c42`, order 156 itself) is the foot soldier's turn-and-strike variant. See [ai](ai.md) |
| 158 | kneel_down | binary+visual | element 0x7a: the pose a soldier takes back at his post after a kneel (`0x412240` flag `0x20`), ends in 159 (`notes/ai.md` bowing and kneeling men). No dispatcher case plays it from an order (default of `0x4a3040`, `0x475bd0`, `0x496510`; `FUN_00464b20` refuses 0x55..0xe2). Scripts: 5 `RecordPlayAnim*` calls, all in H12. Not played by a guard at a body: `FUN_00424d50` `0x42759c..0x42774f` posts no anim for a dead body and element 0x4b (wake anim 189) for a sleeper |
| 159 | kneeling | binary+data+visual | the idle of posture 8: initial action of 94 actors (`0x414550`, `0x412240` pose chain 158 → 159). Scripts: 7 calls in H12 |
| 160 | kneel_stand_up | visual | frames show a rise from the kneel. None of the three order dispatchers plays it and no AI substate asks for it; the engine's guard kneel (158 → 159 → 160) is only the fallback of `Scene::npc_kneel` for a sprite without anim 189 **[eng]**. `RecordPlayAnimFreeze(actor, 160)` is called ~200 times by the mission scripts (Emb*, Tac*, H*, S*, Str*) on actors not classified here |
| 161 | doze_off | visual | standing guard lets the head drop |
| 162 | asleep_standing | binary+data+visual | soldier 0x4a403f: sub-posture 16; mission initial action 162 |
| 163 | wake_standing | visual | head comes up again (reverse of 161) |
| 164 | idle_gesture | visual | guard lifts the helmet / archer stretches an arm |
| 165 | drink_ale | binary | soldier case 0xa5 (0x4a4115): consumes the ale, raises drunkenness |
| 166 | flail_at_wasp | binary | element 0x89, queued profile+0x42 times |
| 168 | throw_net | binary | FUN_004dfe70 |
| 169 | take_net | binary | element 0x54 on a thrown net (0x4953ac / 0x474590) |
| 170 | shield_raise | binary | PC / human dispatcher (notes/actions.md, "Protect with the shield") |
| 171 | shield_hold | binary | PC / human dispatcher (notes/actions.md, "Protect with the shield") |
| 172 | shield_struck | binary | PC / human dispatcher (notes/actions.md, "Protect with the shield") |
| 173 | shield_lower | binary | PC / human dispatcher (notes/actions.md, "Protect with the shield") |
| 174 | shield_walk_forward | binary | FUN_0049f6c0: chosen by the angle between walk and facing |
| 175 | shield_walk_back | binary | FUN_0049f6c0: chosen by the angle between walk and facing |
| 176 | shield_walk_side_1 | binary | FUN_0049f6c0: chosen by the angle between walk and facing |
| 177 | shield_walk_side_2 | binary | FUN_0049f6c0: chosen by the angle between walk and facing |
| 178 | body_put_down | visual | carried character: shoulder -> lying on the ground (5 frames); used as the drop |
| 179 | body_hanging_put_down | binary+visual | Put-down (order 188, case `0x498b7a`) of that hanging body: `0x498ce4` (`+0x1dc` = 0xb3) instead of 178 (`0xb2`, `0x498c89`); not the reverse of 120 |
| 180 | legup_stance_up | binary | leg-up base (actions/legup.rs) |
| 181 | legup_stance_down | binary | leg-up base (actions/legup.rs) |
| 182 | legup_stance_idle | binary | leg-up base (actions/legup.rs) |
| 183 | legup_base_mount | binary | leg-up base (actions/legup.rs) |
| 184 | kick_staff_plant | binary+visual | The kick of a kickable rock or log (target flag `0x10`, skill 9: LittleJohn, MerryManC / MerryManStaff): `FUN_004baf50` returns action `0x6e`, the PC accept switch `0x494920` queues order 0xb8 (`0x495a99` / `0x495acf`), PC case `0x49a09c`; the boulder script `ActivatedByLever` runs. Engine: `TargetInteractKind::hero_action` |
| 185 | carry_lift | binary | Little John carrying a body (0x494920, 0x498d4a, 0x498e78, 0x494fe6) |
| 186 | carry_hold | binary | Little John carrying a body (0x494920, 0x498d4a, 0x498e78, 0x494fe6) |
| 187 | carry_walk | binary | Little John carrying a body (0x494920, 0x498d4a, 0x498e78, 0x494fe6) |
| 188 | carry_put_down | binary | Little John carrying a body (0x494920, 0x498d4a, 0x498e78, 0x494fe6) |
| 189 | wake_comrade | binary | FUN_00475bd0 case 0x36 (0x4779d2) |
| 190 | object_idle | binary | BONUS_* / RELIC_* / scroll base animation; a single wasp |
| 191 | object_state_1 | data | scrolls play 190 + status; same art on BONUS_* |
| 192 | object_state_2 | data | scrolls play 190 + status; same art on BONUS_* |
| 193 | object_state_3 | data | scrolls play 190 + status; same art on BONUS_* |
| 194 | object_state_4 | data | scrolls play 190 + status; same art on BONUS_* |
| 195 | prop_standing | binary | ACCESSORIES_*: placed (ale), the empty net |
| 196 | prop_flying | binary | in flight (0xc4) |
| 197 | prop_lying | binary | landed / spent (0xc5) |
| 199 | legup_base_hold | binary | leg-up base (actions/legup.rs) |
| 200 | legup_base_get_off | binary | leg-up base (actions/legup.rs) |
| 201 | legup_walk | binary | leg-up base (actions/legup.rs) |
| 202 | glance_right_calm | binary | soldier 0x4a3942 (FUN_00486f30(3)) |
| 203 | glance_left_calm | binary | soldier 0x4a3919 (FUN_00486f30(2)) |
| 204 | glance_right_alert | binary | as 202 |
| 205 | glance_left_alert | binary | as 203 |
| 206 | point | data+visual | scripts and the officer radio point with it (ai/radio.rs) |
| 207 | parapet_lean | binary+visual | soldier 0x4a40cf: ends sprite posture 0x13 (leaning over the wall) |
| 208 | parapet_leave | binary+visual | soldier 0x4a40f2: back to posture 1 |
| 209 | parapet_leaning | binary+visual | soldier 0x4a40ac: loop at posture 0x13 |
| 210 | target_activated | data+visual | straw targets and flags; scripts play it on a hit |
| 211 | flag_raise | data+visual | TG_York_flag: the new flag goes up |
| 212 | flag_raised | visual | TG_York_flag: the new flag waving |
| 215 | pit_stumble | data+script | scripts: the `EnterZone` of every covered pit (`trou0?_v?` / `hole0?` classes in Emb01-09, EmbTut, Tac01-04, 06, 17-19, 21: 76 calls) lets the first non-PC actor of attitude 1 (`GetAttitude`) walking in (once, `deja_fait`) open the pit patch and `RecordPlayAnimFreeze(actor, 215)` (played to its last frame, art = the guard lunges forward, spear levelled), then sends msg 3003 to actor -1. Game.exe never queues 215 itself: the PC dispatcher has no case and the generic chain (`0x475bd0` → `0x464b20`) refuses ids 0x55..0xe2. The engine plays it from the script (`RecordPlayAnimFreeze`) |
| 216 | officer_command | binary | element 0x8c (`0x4a2b00`, order 0xd8): the officer's gesture when he sends his men off (`0x43bf2a`, `0x43c782`); soldier case 20 (`0x4a4076`). The engine queues it with the officer's orders |
| 217 | heal | binary | PC dispatcher case 217 (0x496510) |
| 218 | throw_apple | binary | FUN_004df7b0 |
| 219 | tied_lie | binary | 0x4725a3 |
| 220 | catapult | binary | FUN_004dfb50 |
| 221 | net_fall | binary | net falling over the victims (44 ticks) |
| 222 | net_hold | binary | net holding them (loop) |
| 223 | net_taken | binary | 0x478487 |
| 224 | net_torn | binary | torn / failed |
| 225 | net_torn_lie | binary | 0x4b0d98 |
| 226 | net_torn_taken | binary | +0x1c4, 0x478447 |
| 227 | ready_ladder_mount_bottom | binary | soldier +0xa2c set, replaces 34 in the ladder sequence (0x469ce7) |
| 228 | ladder_climb_up_alias | binary+data | same dispatcher case as 35 in `FUN_00464b20` (`0x466334`); the shaft move-order mapper `FUN_0057dcf0` (lift type `+0xf0` = 2) returns 0xe4 for move action 0x8f (ready walk, `0x57dd41`). Frame data identical to 35 in every soldier file (12 frames, 3 px/frame), so the engine plays 35 |
| 229 | ready_ladder_off_top | binary | soldier +0xa2c set, replaces 36 in the ladder sequence (0x469aa2) |
| 230 | ready_ladder_mount_top | binary | soldier +0xa2c set, replaces 37 in the ladder sequence (0x469956) |
| 231 | ladder_climb_down_alias | binary+data | as 228 for 38 (`0x466340`; `FUN_0057dd90` returns 0xe7 for 0x8f, `0x57dde1`); frame data identical to 38, so the engine plays 38 |
| 232 | ready_ladder_off_bottom | binary | soldier +0xa2c set, replaces 39 in the ladder sequence (0x469e67) |
| 233 | weapon_lower_short | binary+visual | element 0x85 -> order 233 for reports and instructions, clears +0xa2c (0x4a3994) |
| 234 | bow_bend_over | binary+data | FUN_0046e2e0; soldier 0x4a41b1 (posture 0x13) |
| 235 | bow_straighten | binary+data | soldier 0x4a41da (1, 4) |
| 236 | bow_bent | binary+data | loop while bent over |
| 237 | bow_shoot_down | binary+data | soldier 0x4a4203 |
| 238 | eat / heal_self | binary | FUN_004e14a0 (meat), 0x497e3d |
| 239 | pick_lock | binary | door with a lockpickable lock: 0x494920 plays 239 once (notes/world-objects.md) |
| 240 | tie_up | binary | 0x495cfa / 0x49a607 |
| 241 | set_ale | binary | FUN_004e0030; crouched 248 |
| 242 | beg | binary | disguise (actions/disguise.rs) |
| 243 | throw_wasps | binary | FUN_004dfcf0 |
| 244 | strangle | binary | FUN_004df330 |
| 245 | unused | data | only `WillScarlet.rhs` has it (8 frames, a crouching motion, sfx 159, beside 244). The three order dispatchers send 245 to their default case, no element or order maker names it, and the immediates 0xf5 in Game.exe are AI states (`0x429efb`: `(3, 0xf5)`), an icon id (`0x4ddcea`), a resource id and a line number. No mission script plays it (the `GetActor(245)` hits are actor ids) [bin]. Left-over art |
| 246 | disguise_on | binary | order 246 (actions/disguise.rs) |
| 247 | disguise_off | binary | order 247 |
| 248 | pick_up_item_crouched | binary | crouched variant of 126 |
| 249 | legup_base_recover | binary | leg-up base (actions/legup.rs) |
| 250 | talk_gesture | data+visual | script-played hand movement while standing |
| 251 | listen_down | binary | actions/disguise.rs |
| 252 | listen | binary | actions/disguise.rs |
| 253 | listen_up | binary | actions/disguise.rs |
| 254 | whistle | binary | FUN_004e1630 |
| 255 | ledge_leap_down | visual | climbers: from hanging, drop into a leap and roll |
| 256 | ledge_leap_up | visual | climbers: leap from standing up to a hang |
| 264 | beggar_idle | visual | seated beggar (Mendicant only) |
| 265 | beggar_thanks | binary | order 0x109 after the hero gives money |
| 266 | beggar_fidget_1 | visual | Mendicant only |
| 267 | beggar_fidget_2 | visual | Mendicant only |
| 268 | reverence_down | binary+data | order 268 (human dispatcher case 55, `0x47868a`; element 0x90, `0x48d2ef`): standing → bent over (civilians, 4 frames) then posture 0x18; the soldiers' art is two standing frames |
| 269 | reverence_up | binary+data | order 269 (case 56, `0x4786b2`): bent → standing, then posture 1. A move order in posture 0x18 first queues it (`0x4757d6`) |
| 270 | reverence | binary+data | the bent-over loop of posture 0x18: mission start action 270 (`0x4147ae..0x4147cc`) and the idle of that posture (`0x4725ba`). Many soldiers and civilians start in it (H01, H02, H09, Tac06...). At its post a bower returns to it through 268 (`0x412240` flag 0x20) |
| 271 | pick_lock_type2 | binary | 239 for type-2 doors (none is pickable) |
| 272 | cloaked_bow_draw | binary+visual | same dispatcher case as 85; cloaked (disguised) archer |
| 273 | cloaked_bow_put_away | binary+visual | same dispatcher case as 86; cloaked (disguised) archer |
| 274 | cloaked_bow_stretch | binary+visual | same dispatcher case as 87; cloaked (disguised) archer |
| 275 | cloaked_bow_relax | binary+visual | same dispatcher case as 88; cloaked (disguised) archer |
| 276 | cloaked_bow_aim | binary+visual | same dispatcher case as 89; cloaked (disguised) archer |
| 277 | cloaked_bow_raise | binary+visual | same dispatcher case as 90; cloaked (disguised) archer |
| 278 | cloaked_bow_lower | binary+visual | same dispatcher case as 91; cloaked (disguised) archer |
| 279 | cloaked_bow_aim_raised | binary+visual | same dispatcher case as 92; cloaked (disguised) archer |
| 280 | cloaked_bow_shoot | binary+visual | same dispatcher case as 93; cloaked (disguised) archer |
| 281 | cloaked_bow_shoot_arc | binary+visual | same dispatcher case as 94; cloaked (disguised) archer |
| 282 | search_body_crouched | binary | variant of 122 |
