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
| 20 | wall_climb_up | binary+visual | FUN_0046a000 (climbing wall, AZ lift type 3): move order toward the shaft/doorway, mode 2 (one frame per tick), 3 px/frame |
| 21 | wall_climb_down | binary+visual | FUN_0046a000 (climbing wall, AZ lift type 3): move order down the shaft, mode 2 |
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
| 35 | ladder_climb_up | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): move order up the shaft, mode 2 (0x128 in notes: action that plays it) |
| 36 | ladder_off_top | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): top stop (type 4) from the shaft, then 0x12 stand up (PCs) |
| 37 | ladder_mount_top | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): top stop from the top, after 0x32 turn and 0xd crouch (PCs) |
| 38 | ladder_climb_down | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): move order down the shaft, mode 2 |
| 39 | ladder_off_bottom | binary+visual | FUN_00469770 (ladder, AZ lift type 2, order 0x13 of FUN_00467a50): bottom stop from the shaft |
| 40 | hit_stagger | binary+visual | FUN_004748f0 (blow reaction): standing and alive -> 40 |
| 41 | hit_dead | binary+visual | FUN_004748f0 / FUN_00474ad0: standing and killed -> 41 (falls forward) |
| 42 | hit_lying | binary | FUN_004748f0: hit while lying/other posture, alive -> 42 |
| 43 | hit_lying_dead | binary | FUN_004748f0 / FUN_00474ad0: lying/other posture, killed -> 43 |
| 44 | knocked_down | binary+visual | FUN_00474ad0: standing, knocked out -> 44; pseudo-action 315 (FUN_00475bd0 case 0x45) plays 44; falls backward and lies |
| 45 | lying_dead | data+visual | 1 frame; initial action of 11 actors |
| 46 | knocked_down_other | binary | FUN_00474ad0: other posture, knocked out -> 46; pseudo-action 318; also a crouched PC (sprite posture 10) hit by a knock-down strike (type 2/4/6 or slot 9: vfunc +0xb4 = FUN_00483d90) -> 318, ending lying (posture 3) |
| 47 | lying_face_down | data+visual | 1 frame; initial action of 57 actors |
| 48 | lying_on_back | data+visual | 1 frame |
| 49 | get_up | binary+visual | FUN_00483d90 queues 0x31 after a knock-out; frames lying -> standing |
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
| 85 | bow_draw | binary+visual | FUN_00475bd0 case 0x11; ends with FUN_0046bd10(4) (bow stance) |
| 86 | bow_put_away | binary+visual | FUN_00475bd0 case 0x12; FUN_0046bd10(0) |
| 87 | bow_aim_1 | inferred | 87-92: bow aiming / holding in bow stance [inf] |
| 88 | bow_aim_2 | inferred | see 87 |
| 89 | bow_aim_3 | inferred | see 87 |
| 90 | bow_aim_4 | inferred | see 87 |
| 91 | bow_aim_5 | inferred | see 87 |
| 92 | bow_aim_6 | inferred | see 87 |
| 93 | bow_shoot | binary+visual | FUN_00475bd0 case 0x18: key frame spawns the arrow (FUN_0047bb60), then posture 4 |
| 94 | bow_shoot_crouched | binary+visual | FUN_00475bd0 case 0x19: as 93, crouched |
| 95 | arrow_flight | binary+visual | ACCESSORIES_Arrow.rhs "ACCESSOIRES Fleche": 16 directions x 9 frames (pitch [inf]); projectile object vtable 0x678288 |
| 101 | take_body | binary+visual | RecordTakeCorpse 0x574a70 -> action 0x65; visual: bend down and lift |
| 102 | leave_body | binary+visual | RecordLeaveCorpse 0x574db0 -> action 0x66; visual: straighten up |
| 103 | get_up_2 | binary | FUN_00483d90 queues 0x67 (get up after 46) |
| 104 | crouched_hit | binary | FUN_004748f0: crouched, alive -> 104 |
| 105 | crouched_hit_dead | binary | FUN_004748f0 / FUN_00474ad0: crouched, killed -> 105 |
| 107 | crouched_knocked_down | binary | FUN_00474ad0: crouched, knocked out -> 107; pseudo-action 317 |
| 110 | crouched_get_up | binary | FUN_00483d90 queues 0x6e |
| 111 | bow_stance_hit | binary | FUN_004748f0: bow stance, alive -> 111 |
| 112 | bow_stance_hit_dead | binary | FUN_004748f0 / FUN_00474ad0: bow stance, killed -> 112 |
| 114 | bow_stance_knocked_down | binary | FUN_00474ad0: bow stance, knocked out -> 114; pseudo-action 316 |
| 117 | bow_stance_get_up | binary | FUN_00483d90 queues 0x75 |
| 118 | body_lifted | visual | played by the carried character: lying -> over the carrier shoulder (5 frames) |
| 119 | body_carried | visual | carried character on the shoulder (1 frame) |
| 120 | body_to_hanging | visual | carried character: shoulder -> hanging upright (purpose unknown) |
| 121 | body_hanging | visual | carried character hanging upright (1 frame; purpose unknown) |
| 122 | search_body | binary | crouched search of a body; key frame takes the purse at +0x4f0 |
| 123 | punch | binary+visual | FUN_00475bd0 case 0x2e (0x477a59): key frame FUN_00586210 KO hit 150 (item 3) / 80 / 40 (NPC) |
| 125 | throw | visual | arm swing releasing an object (purse/apple) [inf] |
| 126 | pick_up_item | binary | pick up a bonus item standing |
| 133 | lying_unconscious | visual | lying, small loop (breathing) |
| 134 | hide_bush_start | inferred | 134-137 hide in a bush; mission initial action 134 seen |
| 135 | hide_bush_enter | inferred | see 134 |
| 136 | in_bush | inferred | hidden in a bush; mission initial action 136 seen |
| 137 | hide_bush_exit | inferred | see 134 |
| 138 | fist_blow | binary | key frame posts 149 to the target |
| 139 | staff_blow | binary | key frame posts 148 to the target |
| 155 | shield_over_head | visual | soldier holds the shield over his head |
| 158 | kneel_down | visual | scripts play 158..160 (RecordPlayAnim*) Used by the engine for a guard kneeling by a body (SEEKING-BODY-AWAKENING-SLEEPER / LOOKING-DEAD-BODY) [inf]. |
| 159 | kneeling | data+visual | initial action of 94 actors Used by the engine for a guard kneeling by a body (SEEKING-BODY-AWAKENING-SLEEPER / LOOKING-DEAD-BODY) [inf]. |
| 160 | kneel_stand_up | visual |  Used by the engine for a guard kneeling by a body (SEEKING-BODY-AWAKENING-SLEEPER / LOOKING-DEAD-BODY) [inf]. |
| 178 | body_put_down | visual | carried character: shoulder -> lying on the ground (5 frames); used as the drop |
| 179 | body_hanging_to_shoulder | visual | reverse of 120 |
| 248 | pick_up_item_crouched | binary | crouched variant of 126 |
| 282 | search_body_crouched | binary | variant of 122 |
