# Guard and civilian AI

Tags: **[C]** / **[bin]** confirmed in Game.exe code, **[D]** checked on the shipped data, **[eng]** engine-only
choice, with its reason. No **[inf]** or **[unk]** is left in this file or in `engine/src/ai/`.

## RAIL patrol paths

- Waypoint record (`FUN_00551bb0`) **[C]**: `s16 x, s16 y` (+0x64/+0x66), `u16 area` (+0x68),
  `u16 layer` (+0x6c), `u8 is_script` (+0x6e), `u16 len`, then `len` bytes: a script class name
  (+0x78, its `ReachPoint` handler runs on arrival) or a binary program (+0x74).
- Program (`FUN_00410de0` selection, `FUN_00419cc0` look-ahead) **[C]**: `u16 nb` (1 or 2) ×
  `{u8 cond, u16 offset}`; cond 0 = always, 1 = only walking forward, 2 = only backward. At the offset:
  `u16 n` × `{u8 percent, u16 offset}` options picked with `rand()%100+1` (`FUN_00419c50`) by
  subtracting percents; at that offset `u16 len` + command bytes.
- Interpreter `FUN_00410010` **[C]**:

  | op | command | effect |
  |---|---|---|
  | 0 | Reverse | `cursor.forward ^= 1` |
  | 1 | Skip | cursor moves twice; ends the program |
  | 2 | Goto n | `FUN_005505b0(n)`; no automatic advance; ends |
  | 3 | Face n | turn to facing n (`FUN_00412f70`) |
  | 4 | Wait n | timer `+0x540` = mission tick (`DAT_006c08a4` → engine+0x4a94) + n |
  | 5 / 6 | CheckFor / CheckForSync | look at another NPC's post (soldiers) |
  | 7 | Post | `FUN_00418600(0xffff)`: stand guard here, leave the path |
  | 8 | SetPath n | `FUN_00418600(n)` |
  | 9 / 10 | Run / Walk | bit 0 of `+0x22c` |
  | 0xb / 0xc | LookLeft / LookRight | view modes 2 / 3 (head ∓0.785 rad) |
  | 0xd | Bend n | |
  | 0xe–0x10 | PatrolStop / PatrolDirection / PatrolStart | squad patrols |
  | > 0x10 | end | cart (TING) paths use 0x81/0x82 with floats |

  Ops 3–7 and 0xb–0xd make the NPC stop at the waypoint (`FUN_00419cc0` returns 1).
- Cursor `FUN_005505c0` **[C]**: `u8 index, prev, forward`. Forward: index+1 until the last point,
  then turn back; backward: index−1 until 0, then forward with index 1. **Every path ping-pongs**;
  loops are made with `Goto 0` on the last point. A one-point path is a post: its program is re-run
  with a wait of 100.
- Data over all missions **[D]** (review r8 recount: 2,859 non-cart programs, 82 branch sets with >1 option, cond 1 ×225, cond 2 ×304, 2,463 BORG + 427 OILE actors; the figures below are the earlier count): 2,868 programs; op counts op3 2203, op4 3450, op7 370, 0xb/0xc 364
  each; 285 probabilistic options; cond 1 ×217, cond 2 ×298. Path users: soldier `path` 2686,
  soldier `path2` 1466 (311 valid indices), civilians 465.
- `path2` is the alert path, see [alert route](#alert-route-path2) **[bin]**.
- LookLeft / LookRight **[C]**: ops 0xb / 0xc (`0x4103c9`, `0x41040f`) call the look vfunc `+4` = `FUN_0043d890`
  with mode 0 / 1 (element 0x87 / 0x88: anim 203 / 202 calm, 205 / 204 alert) and set (DEFAULT,
  INMACRO-WAITING-FOR-DONE 0x10); the program goes on at the look's DONE (12 ticks for H01's guard). Engine:
  `Scene::npc_glance` in `ONPOST_LOOKING_SIDEWARDS`, a 25-tick look only without the anim
  (`ai::tests::waypoint_look_plays_the_glance_and_waits_for_its_end`).
- **Face** (op 3, `0x4102fe`) **[bin]**: (DEFAULT, INMACRO-WAITING-FOR-DONE 0x10), then `FUN_00412f70(dir, 0)`. Already
  facing `dir` with posture `+0x144 <= 1`: no element, the program goes on. Otherwise element 0x1a (0x1c fast) → order
  0x32: weapon ready (`+0xa2c`) and posture not 7..0xb → anim 150 (`0x4a3819`) and `0x55f0f0` (`0x55f140` for 0x1c);
  else `0x48d510` → `0x475bd0` → `0x464b20` case `0x4657fc`, anim 50, 1/16 a tick. The program goes on at its DONE.
  Engine: `Scene::npc_turn` (anim 50 / 150, `NpcEffect::Turn`), `run_program` waits while the NPC is busy
  (`ai::tests::waypoint_face_turns_a_sector_a_tick_before_the_program_goes_on`). Other turns
  (`Ai::face` → `Actions::turning`, `Scene::step_turns`) go a sector a tick too while the state's timer runs
  **[bin]**; an action queued meanwhile takes the turn first. They keep the standing anim instead of 50 / 150, for 8 ticks
  at most **[eng]**: half a turn is over before the pose would show.
- **CheckFor / CheckForSync**: see [Checking on a comrade](#checking-on-a-comrade-checkfor-fun_00439080-bin).
- **Route entry** (`FUN_00411a00` `0x411b06..0x411e4a`) **[bin]**: a man without a visible chief and with a route takes
  the nearest waypoint `k` (the first minimum; `0x5505b0` keeps the direction and sets prev = the old index). If
  `k < n - 1` and he is nearer than 10 (`[0x677438]`) or `(wp[k] - me) · (next - wp[k]) < 0`, he advances
  (`0x5505c0`; next = `wp[1]` from index 0, `index + 1` forward, else `index - 1`). Then (1, GOTOROUTE 9). Engine:
  `Ai::reentry` for the first walk, the alert path, op 8, `SetPatrolPath` and every return to duty. A man with a visible
  chief goes to him (1, 0xef) and re-enters at the nearest point only after a failed walk (`+0x16c`, set by
  `FUN_00412240` at `0x412614` / `0x412b20`).
- **Unreachable waypoint** **[eng]**: the game posts `EVENT-COULDNT-REACHPOINT` 4; the router sends it to `FUN_0042c9c0`
  → `0x42cd9e`, which for the route substates goes to `FUN_0044d0b0`: in main 0/1/2/5 `vfunc 0 (2)`, back to duty and
  so to the nearest waypoint again (`+0x16c`). The engine counts the point as reached (its walk graph differs, and a
  re-entry would retry the same point), standing guard after two rounds of failures.
- **Post arrival** (`FUN_00410de0`, substates 7 / 8) **[bin]**: GOTOPOST REACHPOINT → `FUN_00412f40` (turn to the post's
  facing, element 0x1a) and (1, GOTOPOST-TURN 8) (`0x410e2c..0x410e52`); DONE → the post pose (`+0x16f` → vfunc
  `+0x44 (8)`, `+0x170` → `(0x18)`), (1, ONPOST 0xb), timer `0x41a420` (`0x410e57..0x410ea4`). Engine: `go_to_post`
  → `Scene::npc_turn` and `GOTOPOST_TURN`, `on_post` at its end.

- **SetPatrolPath** (#132) **[bin]**: `0x418620..0x41888a` calls `FUN_00550f60` (`0x550f78..0x550f7b`), resetting waypoint index to **0** and direction to **+1**, then posts event `0x15` if unlocked and in `DEFAULT`; the router sends 0x15 to `vfunc 0 (0)` (`0x424ca4`), back to duty,
  which re-enters at the nearest point (route entry above) **[bin]**. Engine `Ai::set_patrol_path` → `Ai::reentry`.
  - H01: each straw target (`Cible1..4`, `ActivatedByArrow`) plays anim 210 on actor 95 and sends msg 1
    to the level.
  - `StartUp::ProcessMessage` msg 1 then: CompleteObjective 5; AddAsSubordinate 71 ← 68..74; and
    `SetPatrolPath` 76→51, 75→50, 77→52, 62→2, 71→38, 68→71, 69→70, 70→69, 72→68, …

### Checking on a comrade (`CheckFor`, `FUN_00439080`) **[bin]**

Ops 5 `CheckFor(npc, ticks)` and 6 `CheckForSync(npc, ticks, wp)` (104 and 12 uses in the shipped paths) call the
soldier AI vfunc `+0x40` = `FUN_00439080(npc, ticks, wp)`, `wp = 0xffff` for op 5. Engine: `ai::charly`.

- `npc` indexes the BORG list `[level+0x4d4c]` (as squad ids do); not type 4 → log "Can only check NPCs".
  `0x41a300(man)` keeps him at AI `+0x1fc` and adds him to sight kind 4 (`0x48c700(man, 4)`); `0x41a300(0)` drops him
  and zeroes the meter `+0xaa`.
- Skipped, the program goes on ((1, 0xf) and `0x410010`): the man is on the list AI `+0x2c`, or less than 3000 ticks
  passed since the last alarm `+0x2a8` (`0x439394`; written by the enemy reaction `0x43314a` and the missing report
  `0x43cf72`). Engine: `Npc::alarmed_at`.
- `ticks == 0` with a waypoint (`0x43943d`): only a sync. He goes on if the man is not in DEFAULT (`+0x4a8`), is dead
  (vfunc `+0x48`, `0x470160`) or is at `wp` (`+0x4cc` standing, flag `+0x51a`; `+0x4cd` while ENROUTE 0xd); else he
  joins the man's waiters and waits in (1, SYNCHRONIZING 0x16), no timer.
- Otherwise `+0x200` = the man, `+0x52` = wp (above 500 relative), count = `ticks / 10 + 1`, step `+0x2a` = 1000 / count,
  (1, LOOKING-SIDEWARDS-FOR-CHARLY 0x14) and a glance (vfunc `+4`, mode `(~rand & 1) | 2`).
  - 0x14 DONE (`0x42508e`) → (1, LOOKING-FOR-CHARLY 0x13), timer 10.
  - 0x13 TIMER (`0x424faf`): `rand % 5000 < acc + 10` → 0x14 and another glance; `acc += step`; above 1000 → acc 0 and
    `FUN_004444a0` (he misses him); the 10-tick timer again.
- Sight kind 4 scores `FUN_00489680 × 8` (`[0x677690]`) every 8 ticks, 0 for a dead or KO man (`+0x1ce`) and for an
  observer in a building, ×20 in the list loop (`[0x6774a0]`); at 1000 SEES-CHARLY 0x12 once (`0x488c8c`).
- SEES-CHARLY in main 3 or 0x13 / 0x14 (`0x42d63b`) → `FUN_00444bb0`: in DEFAULT bark 0x17, meter 0, `0x41a300(0)`;
  no sync: halt, face him, (1, DETECTED-CHARLY 0x15), timer 50; sync: go on if he is not in DEFAULT or at `wp`, else
  wait (1, 0x16), timer 20.
  - 0x15 TIMER (`0x4250b6`): `+0x7e` set → go on; else vfunc 0 (back to duty).
  - 0x16 (`0x4250e4`): SYNC-CHARLY 0x13 with `wp == +0x52` → go on; TIMER: man not in DEFAULT or dead → `0x4289d0`
    (duty), else 20 more.
- `FUN_004444a0`: an officer (profile `+0x58 == 1`) reports at once (`0x43cec0`). Others bark 0x15 ("Où est-il ?"),
  walk the man's path points from the nearest `k` (`k + 1` when the dot test is negative), ascending with wrap, or
  his post without a path, in (3, SEEKING-CHARLY 0x80) with `0x412240`.
  - 0x80 REACHPOINT: the next point; at the end, still missing (`+0x1fc`) → (3, 0x81) and a glance, mode 2; else back
    to duty. SEES-CHARLY there → `FUN_00444bb0` (bark 0x17, back to duty).
  - 0x81 DONE → `0x43cec0` (bark 0x16 SD_NOT_FOUND, report kind 3; see Who reports). 0x82 TIMER: ranks 0 / 2 resume.
- Tests: `ai::tests::check_for_sees_the_comrade_and_goes_on`, `check_for_misses_a_comrade_out_of_sight`.

### Posts and interiors [C + D]

- **EmbTut (`EmbTut_FoC_EC`) soldier 58 (`Lancier06_800000eb`, Path 11)** **[C + D]**: not a patrol stall.
  Path 11 has 10 waypoints (`wp 9 = (474, 614)` → `wp 0 = (880, 609)`), with `[Face(7), Post]` (`op 7` = `Cmd::Post`,
  `Game.exe` `0x41058c` → `0x41032f` → `0x418600(0xffff)`) on `wp 0`. Soldier 58 unlocks at tick 254, walks all 10
  waypoints (`wp 9..0`), and posts permanently at `(880, 609)` facing 7 at tick 520.

- **`BuildingDoor` interiors (`H02_Not_EC` path 16, `S02_Lei_MP` path 4)** **[C]**: in `Game.exe`
  (`FUN_0051b2a0`, `0x51b4e4..0x51b521`), `FARM` building doors hide the actor (`inside = true`) while traversing
  the interior. Hidden sprites keep moving while `climb.inside`.

## Patrols, one for all (`ai::patrol`)

Data **[D]**: some 60 BORG soldiers have a squad list (file field → human `+0x79c`, AI `+0x300`); most are officers
with a route of many points, their men stand 30..300 px away, mostly without a path of their own.

### Passing events on (`FUN_0044d750`) **[bin]**

Called by the soldier dispatcher `FUN_0042e450` before the handler; 1 = the handler does not run:

| event | main states | call |
|---|---|---|
| VIEW 0 | 1..3 | `0x42e4ba` |
| HEAR 2 | 0..3 | `0x42e812` |
| SEESBODY 9 | 0..3 | `0x42e8dc` |
| SEESOBJECT 0xa | 0..3 | `0x42eaad` |
| GET-ARROW 0x20 | 0..3 | `0x42e84d` |
| CALL-LOOKTHERE 0x27 | any | `0x42e8fd` |
| CALL-TOWER-GUARD-ALERT 0x2e | 1..2 | `0x42e93d` (nobody ever calls it) |
| SEES-SHADOW 0x35 | 1 | `0x42e6b2` |

Blows (0xe, 0x17), apples (0x1c) and the calls of officers (0x22..0x24) are nobody else's business.

1. Event flag `+0x28` set (the chief sent it) → 0: he handles it himself.
2. HEAR, SEESBODY, SEESOBJECT equal to the last event he kept at soldier AI `+0x2b0` (`FUN_0040f840`: same x, y and
   noise type; same body; same object) → 1: nobody minds. This comes before the state test and holds for a soldier
   without a patrol too: a lone guard ignores a noise repeated on the same spot with nothing in between.
3. Main state neither WONDERING nor DEFAULT, or substate 0xee (running after his patrol) → 0.
4. He sees his chief (AI `+0x2b0`, a soldier) → the result of the chief's own `FUN_0044d750`. So a chief who searches
   or fights passes nothing on and the man reacts alone.
5. Else he is the chief: the event is kept at `+0x2b0`; no men (`+0x2bc`) → 0. He sends himself, then every man of his
   he sees, a copy with the flag, through the normal event entry (`FUN_00424bc0`: script filter, AI lock and queue, rank,
   dispatcher) → 1.

- Who noticed it reacts **only** as one of the chief's men (present and seen by him).
- "Sees" = `FUN_0048a130`: both in the world and outside buildings, 3D distance within the sight reach `+0x6cc`, free
  line of sight; **no cone**. Round a corner a patrol does not pass anything on (S02, patrol 46).
- No distance limit besides and no attention rank here; every handler still asks `FUN_00438cb0(0xf)`.
- The "look there" calls for a hero (`0x4332d5`) or a body (`0x4345d8`) go out before the caller changes state: his whole
  patrol looks there through him. A shot soldier changes state first.

### Groups (`FUN_0041ac50`) **[bin]**

- Formed at mission start (`0x435dd8`), on every return to duty (`0x435b9e`), at PatrolStart (`0x4101d1`), when a chief
  reaches his route (`0x410ef5`) and by `AddAsSubordinate` (`0x57ac94`). Assigned men the chief sees, in DEFAULT and
  alive: present list, nearest first, the right one of each pair first; the others: absent list. The chief pointer of a man stays
  once set. `RemoveAllSubordinates` (`FUN_0041b0e0`) clears it and sends calm men to their own duty.
- An alarm does not change the lists: men leave the formation by their state. On return to duty (`FUN_00411a00`) a man
  who sees his living chief walks to within 70 px of him, `(1, 0xef)` GOTOCHIEF, **before** his own route or post counts;
  no way there: route or post. All soldiers do this at tick 0, so a man with a chief never walks his own path.
- A chief who left his men for ale or money first goes back to where he left them, `(1, 0xf0)` (`0x435530`).

### Formation **[bin]**

- Chief's tick `FUN_0041a530`: in DEFAULT, not 0xf0, with a route, not stopped (`+0x344`), not on a ladder or jump. Every tick
  a trail point (`FUN_005512a0`: position, facing, layer, ground distance so far); every 8 ticks the places
  (`FUN_00551530`): ranks 30 px of trail apart, each 20 px right / left of it across the facing at that point (0.6, 0.3 or 0
  of that where something is in the way), a last single man on the trail. Afterwards absent men he sees again, able and
  in DEFAULT, join at the end. Duty empties the trail; at tick 0 a chief within 50 px of his waypoint starts with the waypoints
  before it (`FUN_005510b0`).
- A man over 3 px from his place gets `CALL-PATROL-COORDINATE` 0x2d (`FUN_0041be60`; only on post, on his way there, at his
  route stops or in the formation): `v = d / 30 + 0.3`; `v > 2` → `(1, 0xee)` running, else `(1, 0x17)` walking at `v` times
  the stride. Within 30 px and the place lies away from the chief: he only turns to the chief. There: the chief's facing
  at that trail point, `(1, 0x18)` for 200 ticks, again as long as the chief is in state 1 or 2, else duty.
- Waypoint commands: 0xe PatrolStop (`+0x344` = 1), 0xf PatrolDirection (all present men turn, `FUN_0041a960`), 0x10
  PatrolStart (moves on, forms anew). Officers bark 0x3b / 0x3c.
- "Officer with men" in noise reactions (`FUN_00438cb0(0xc)`, case 0xf4, `0x443af0`) means the **present** list.

### Engine

- `Ai::relay` / `Ai::handle_event` (dispatcher) / `Ai::react`: sight, steps, noises, bodies, items, shots, shadows and look-there
  calls all go through `handle_event`, queued ones too. `Ai::queued_events` holds `Queued { ev, relayed }`: an event the
  chief passed on is not passed on again after the unlock, one the man noticed himself is **[bin]**.
- Script-held men queue or drop what the chief sends like anything else. A script-held chief still leads: his trail runs on
  and he passes events on, as nothing in either function tests the lock **[bin]**.
- **[eng]**: coordinates to held or busy men are skipped. Game.exe queues them only under the lock `+0x174` (`0x410957`), and the next one replaces them within 8 ticks: no visible difference; no trail is recorded inside
  buildings; an unreachable place sends the man to duty at once.
- Natives 218 / 219 change the AI's squads; `Entity::subordinates` starts with the file's squads (same list in the game).
- Save v35: groups, trails, last events, `Queued::relayed`, `Mover::speed`. Older saves form their groups at the next step.
- The tower guard call 0x2e is dead code in the game.

### Sleeping sentries

- **[bin + data]** The soldier beside the arch in `S01_Not_VL` at (1266, 2278) is one of 26
  placements with action 0xa2. At `0x4147d4..0x414803` he enters (0, 3) SLEEPING-NAPPING.
  Posture (1, 0x10) selects standing idle 162 at `0x472379`. `0x486f60` turns vision off and
  `0x419fb0(4)` selects the persistent green Z above his head. He has no KO meter or timer.
- **[bin]** The human tick (`0x48aa2c`) continues to call perception. View mode 0 fails sight
  (`0x4896fa`, `0x489ef0`). The KO recovery event (`0x42d5b6`) only accepts substate 2.
  Both look-there and combat calls skip main state 0 (`0x439da8`, `0x42d586`).
- **[bin]** HEAR still reaches main 0 (`0x42e7f5`, `0x433830`). An audible PC, a hit cry or
  net wriggle (except for riders) gives (3, 0xf8) for one tick (`0x433c42..0x433cf4`),
  then the ordinary turn / investigation or watch-at-post behaviour. Whistles go through the
  curiosity branch. Landings, purses and scripted 0xb/0xc noises require DEFAULT. Being struck,
  including a direct arrow hit (`0x42e830`), can also interrupt the nap.
- **[bin]** Leaving main 0 for a nonzero state immediately selects view mode 1
  (`0x434fde..0x434ff5` → `0x486f30`). Mode 0 (`0x486f60`) preserved the range and angle.
  HEAR runs synchronously at `0x487fbc` → `0x488a40`, before the sight loop at `0x48817c`.
  The mode check at `0x4896fa` can therefore pass on the wake tick, even in 0xf8.
  The ordinary cone update (`0x48aa2c` → `0x486fa0`) runs again next tick. There is no
  wake animation delay or range regrowth. Engine: `Npc::napping` gates sight and the marker.

## Sight

NPC sight state (constructor `FUN_004863f0`, cone update `FUN_00486fa0`) **[C]**:

- `+0x65c` view mode: 0 off, 1 normal, 2 look left (−0.785), 3 look right (+0.785), 4 wide (half
  angle 1.52), 5 fading, 6/7 tracking a target (half angle ×0.7, range ×1.4), 8 range growing +8
  per tick after temporary blindness. A nap uses mode 0.
- Half angle 0.5 rad (`+0x674`). Head turn rate π/8 per tick, limited to ±0.8.
- Max range `+0x6c0` = level `+0x4cc0`, set in `FUN_004c1ab0`: **400** for modes 1/8/0x10–0x80,
  **300** for fog (2) and night (4). Effective range `+0x6cc` = cur ×1.4 when tracking, ×1.4 again
  if `vfunc 0xf4` (`0x4a5680`: profile `+0x5c` bit 1 = mounted rider `Knight01..03`) **[C]**.
- Soldier drunk byte `+0x4c0` (`0..=100`, never decays) **[C]**: in `FUN_00486fa0` (`0x4877ed..0x487973`),
  four phase floats (`+0x6d0..+0x6dc`, mod `2π`) advance per tick by `(0.1, 0.07634, 0.12321, 0.04546)`.
  With `d = 0.01 · drunk`:
  - `range *= 1 − d · (0.1 · (cos p0 + sin p1) + 0.6)` (at drunk=100: 20%–60%, mean 40%);
  - `half_angle *= 1 − d · (0.1 · (sin p2 + cos p3) + 0.2)`, clamped `≤ 0.95` (at drunk=100: 60%–100%, mean 80%).
- Eye (`FUN_00478c20`): z+45 standing (+60 if `vfunc 0xf4` rider), +25 crouched, +5 lying, +85 posture 0x10 **[C]**.

Seeing a human, `FUN_00489680` **[C]**:

1. 0 for the GOLDENEYE cheat, target postures 0x15–0x17 (hidden), view modes 0/5.
2. Distance vector `(dx, dy·1.7434468, dz)` (y un-squashed); must be ≤ range, and the target in
   front (dot ≥ 0) unless d² ≤ 3600.
3. d² < 400 → 1.0 at once.
4. Lighting `FUN_0048db80(eye, …)`: in fog/night the usable range depends on the lamps in the
   observer's cone **[bin]**.
5. Cone + LOS `FUN_00489eb0`: at 20..60 px in 3D use the nearest of 16 directions within ±4
   of the body facing (`0x48a099..0x48a120`, about ±101.25°) independently of the head.
   The <20 px case above bypasses both facing and LOS (`0x4898fb`).
   Beyond 60 px use two cone-edge half-plane tests. Both cases require LOS `FUN_004eff80(eye, target, 2)`.
6. Score `FUN_00489d00`, f = d / range: within 60 px 1; f < 0.3: 1 − f/6; f < 0.7:
   0.95 − 1.75 (f − 0.3); else 0.25 − (f − 0.7)/3, floored at 0.
7. Target posture 10 → ×0.5. Target movement state `+0x144` (set by `FUN_0046bcf0`/`FUN_0046bd10`,
   walk/run toggle `FUN_0046e980`, table `0x489afc`): `{2, 8, 0xe}` ×3 (`2` walk incl. carry `187`
   `0x498f8f` & leg-up `201` `0x4968c9`, `8` sword walk `0x46e9da`/`0x4765cb`, `0xe` shield walk
   `0x46e9e4`/`0x499d33`), `{3, 9}` ×20 (`3` run, `9` sword run `0x46e9c8`/`0x4765c7`), `{4, 5, 6}`
   ×2 (bow stance `0x475c94..0x477c76`, `0x4a41ce`), `{7, 10, 11}` ×1.5 (sword stance incl. idle/draw/strikes,
   parries `76..=79` and finishing blow `100`: `0x476163..0x4772ef`), else ×1 (`0/1` unarmed idle,
   `12/13` shield hold/hit `0x477e95`/`0x499d43`, carry idle `186` `0x498e54`, `15..17` soldier states) **[bin]**.
   Engine: `perception::movement_vis_mult` matches all groups (`×0.5` crouched, `×20` run, `×3` walk,
   `×2` bow stance, `×1.5` sword stance including `52..=54`, `76..=79`, `100`, `×1` idle/carry-idle/shield-hold) **[bin]**.

- Target point height (WP-8, **[bin]**): z+45 standing (riders z+60), z+25 crouched, z+2 lying, z+85 on Little John's hands — target vfunc `+0x30` = `0x478960`.
- Bushes (`HIRN/BUSH`, `0x6c0718`) **[bin]**: `Game.exe` has **no** bush visibility multiplier and **no** `HIRN/BUSH` hiding check; exhaustive xrefs of `0x6c0718..0x6c0724` show `BUSH` is only ctor/dtor (`0x40ee90`/`0x40eec4`), loaded/cleared (`0x4fa957`/`0x4faf50`/`0x5215f0`), lifted `z+32` (`0x413f2c`), initialized/serialized per soldier (`0x4362cc`/`0x436ca7`/`0x4371bc`), and glanced at by searching guards (`0x4387e0`). Instead, foliage/cover hides a crouched hero through **3D `WOAW_SIGHT` prisms** (`FUN_004eff80(…, 2)` → `FUN_004f0230`) paired with target height (`0x478960`: standing `z+45` clears low foliage prisms with `25 < z_top <= 45`, while crouched `z+25` sits below/inside them so rays from outside are blocked except under `TOUCH2 = 400` = 20 px at `0x4898ee`; e.g. 4,142 of 5,498 `HIRN/BUSH` spots across shipped missions sit within 30 px of a `WOAW_SIGHT` prism, with `25 < z_top <= 45` dominating forest maps like `Emb04` 119/170, `Emb05` 206/328, `Tac01` 47/54). `FACE` masks (`0x4ede00`/`0x4ee120`/`0x4ee470`) are rendering-only (sprite blit `0x5bbc4e`/`0x5bbc7d` and view-cone draw `0x58ef57`), never AI sight. `FUN_00489680` itself hides only mission-start ambush postures `0x15..=0x17` (`0x4896ec..0x4896f4`). Engine: removed the earlier unverified `is_in_bush` crouched/>20 px and ×0.25 factors; `WOAW_SIGHT` + `TARGET_CROUCHED` and engine crouch-dive (`scene.bush_hidden`) remain.
- Dynamic sight obstacles (`Ai::visibility`) **[D/I]**: static `WOAW` prisms are filtered by toggled patches (`world.patches.is_obstacle_enabled`), and moving carts contribute their translated `WOAW` prisms (`world.carts.sight_obstacles()`), matching `Scene::active_sight_obstacles`.
- **Doors and sight** [bin]: Game.exe has no door test in
  its sight path. `FUN_004eff80(…, 2)` gathers only WOAW obstacles (`FUN_004eef30` grid cells →
  `FUN_004ee770`: `flags & mode == mode` and the `+8` enabled byte) plus moving carts (`FUN_004eea50`);
  FARM doors are never consulted. A door changes sight only through its owning patch, which toggles
  WOAW `+8` bytes (`FUN_0054fe50`: list `+0x6c` = `!active`, list `+0x90` = `active`; engine
  `PatchSystem::recompute_masks_and_obstacles`, unchanged). The one door-related rule is the
  **building interior**: FARM building objects (`FUN_0057e4d0`, kind != 0) are area objects with
  `+0x30 = 0x2003` (bit 13 = "building", the only writer; plain STAT areas are `3 | 0x40`); a
  character inside one has sprite `+0xe0` = the building. `FUN_00489680` `0x489710..0x489756`: an
  observer inside a building scores a target 0.5 only when the target is in the same building (no
  LOS, not `vfunc +0x48`, not `+0x1ce`, not `FUN_0046e960`), else 0; an observer outside scores 0 for
  a target inside a building (`0x48979b..0x4897a4`). `FUN_0048a130` (same pair of tests) and script
  `IsActorInBuilding` (`0x577cf0`, native 98) read the same bit. Engine: characters crossing a
  building are hidden (`climb.inside`), so outside guards never see them and NPCs inside neither see
  nor hear (`Ai::step`). A soldier and a hero in the **same** building score 0.5 (`0x489680`) **[bin]**: see
  "Searching a house" below.
  Data (all 39 missions, LOS between each door's two approach points at eye height
  45 with the initial patch states): of 425 on-map door links (kind 0), 338 have clear LOS and 72 are
  blocked by WOAW; only 5 are a narrow gap in an otherwise blocking WOAW wall (lines 30 px to either
  side blocked). So a guard seeing through a doorway with no sight prism is Game.exe behaviour.

### 3D model and occlusion

- `FUN_0055f290` **[C]**: a character has ground (X, Y) and height Z, drawn at screen (X, Y − Z).
  On a projection area (a WOAW obstacle, given by the character's `sight_area`) whose top plane is
  z = p·x + q·y + r: Z = (p·sx + q·sy + r)/(1 − q), Y = sy + Z. With no area Z = 0.
- WOAW points are (x, y, z_bottom, z_top) (`FUN_005a3810`; bottoms `< 0.1` read as 0). The top and
  bottom planes go through points **0, 1, 2** (`FUN_005df860`), not a fit over all points; if every
  bottom is 0 the obstacle is flat-bottomed (`+0x158`) and only its top plane is tested **[bin]**.
- WOAW flag bytes after the min/max box (`FUN_005a3810` → obstacle `+0x00`): has-area (`|4`, then
  u16 area `+0x15c`, u16 layer `+0x15a`), **sight** (`|2`), projection / stand-on (`|1`), `|8` (with
  1), `|0x20`, then a byte kept at `+0x168` **[bin]**. H01: 141 of 466 obstacles are flag 0x29
  (stand-on only, no sight bit).
- LOS `FUN_004eff80(a, b, mode)` **[bin]**: 0 if a and b are on opposite sides of z = 0; else a
  2000-slot result cache keyed by a coordinate hash (`0x4effed`, not modelled); else
  `FUN_004eef30` gathers, from 64 px grid cells (layer 0) the 2D segment touches, the obstacles
  with `flags & mode == mode` and the `+8` enabled byte (patches) (`FUN_004ee770`), plus moving cart
  obstacles whatever their flags (`FUN_004eea50`, `mode & 3`), drops those whose box misses the
  segment, and runs `FUN_004f0230`. Sight uses mode 2, leg-up headroom mode 1.
- `FUN_004f0230`, per obstacle **[bin]**: ends both above the top plane or both below the bottom plane
  → skip. Each footprint edge the ground segment touches (`FUN_0060a990`: box overlap + inclusive
  cross-product sign tests): with both ends between the planes it blocks at once, else at the single
  crossing point (`FUN_0060ada0`, `FUN_0063b9a0` = 1) it blocks when bottom ≤ z ≤ top. Then a
  segment crossing the top (or bottom) plane blocks if that crossing point is in the box and the
  polygon (`FUN_00608400`, `FUN_0060c660`). No chord tolerance; the footprint need not be convex; a
  segment wholly inside the footprint and between the planes is not blocked.
- Engine: `Prism` (`Plane::three`, `flat`, `flags`), `Prism::blocks` (the rules above),
  `Prism::blocks_sight`, `Prism::blocks_vertical` (projection obstacles only), `line_of_sight_if`.
- Target point (WP-8, **[bin]**): `FUN_00489680` asks the target's vfunc `+0x30`, which is `0x478960`
  in every human vtable (base `0x6779d0`, PC `0x677dfc`, soldier `0x677ff4`, civilian `0x677824`,
  generic `0x677bf8`; it is not a Ghidra function, decompile it by address). It is the sibling of the
  eye function `FUN_00478c20` and switches on the sprite posture `+0x8c`: `1,4,5,6,9,0xb,0xe,0xf,0x15,
  0x17,0x18` → z + 45 (z + 60 when vfunc `+0xf4` says rider); `7,8,10,0x14,0x16` → z + 25; lying
  `3,0xc,0xd,0x11,0x12` → z + 2 (no head offset, unlike the eye's lying case); `0x10` → z + 85;
  `0x13` → 40 px ahead (`0x42200000`) at z + 45; other postures leave the feet point. The
  `0x6777d8` / `0x677bac` / `0x677fa8` tables previously checked are secondary (this-adjusting)
  vtables, not the primary ones. Engine: `TARGET_HEIGHT` 45 / `TARGET_CROUCHED` 25 (replacing the
  earlier guesses 30 / 18); lying targets are not scored by this path in the engine. For a lying body
  `FUN_00478e50` gives the head's screen point lifted by z + 5 on both y and z.
- `sight_area` is set on 1,337 characters, all of WOAW obstacles with flag b0 = 1 **[D]**. How
  the engine finds it for moving people: "The ground under a person".

## Terrain, bodies and search positions

### The ground under a person (`FUN_0057d800`) **[bin]**

- The WOAW header has the walk area (`+0x15c`) and layer (`+0x15a`) of the people standing on the obstacle
  (`SightObstacle::area`). A person stands on the obstacle of his area whose top face, as drawn on the screen,
  holds his map point; of several, the one with the highest maximum z. With none he is at z 0.
- The rule gives the `sight_area` in the level files for 3405 of 3408 placed people **[data]**. Exceptions: targets
  H10 9, S02 0, S03 1.
- This replaces the guess "one prism per area, none on layer 0". Courtyards on layer 0 can be high: S02's is at
  z 50. Between points of patrol routes on layer 0, the old heights blocked 45 % (H10), 25 % (H01) and 8 % (S02)
  of the lines that are free.
- Engine: `Ai::{prism_under, lift_in, eye_point}`, `Ai::area_prism` (area → obstacles), `Prism::screen`. Somebody a
  script placed without an area gets the one at his point (`Ai::ground_area`).

### Revealing grey shadows (`FUN_004a0a30`) **[bin]**

- Range × 1.3 on Easy and × 0.7 on Hard; the eyes of both sides follow the posture.
- A soldier who is still a shadow does not notice heroes outdoors (`FUN_00488f60` case 0). Bodies, noises and
  arrows reach him. Engine: only while the mission script runs (`Ai::reveals`), which does the revealing.
  Loading a save restores who is revealed before the first step.
- An allied soldier who sees a shadow also reveals it.

### Allies reveal shadows (`FUN_00488b80` case 0) **[bin]**

- Observer on the heroes' side (vfunc `+0x130` == 0), target a man (`type & 0xf == 4`) still blipped (`+8`): vfunc `+0x34`
  (`0x487ce0`) reveals him. `FUN_004887a0` returns 1 for that side, so there is no meter; sight is taken every 16 ticks.
  The list of seen people of an allied soldier holds only enemy soldiers (`FUN_0048c700` case 0). A script lock does not matter.
- Engine: `Ai::ally_sees`, asked by `update_hero_sight_unblips`.

## Hearing

- Noise registry `FUN_0048cca0(type, pos2d, float z, source)` stores map `(x, y)` at `noise+0x00/+0x04`
  and `u16` height `ftol(z)` at `noise+0x16` (each emitter passes `[actor+0x50]+0x18`; `MakeNoise`
  calls `FUN_0048ce80` → `FUN_00414360` to lift `(x, y, area, layer)` onto its obstacle and take `z`),
  and posts `EVENT-HEAR` to civilians and enemy soldiers **[C]**.
  Radius by noise type (`FUN_0048cc20`): 0:300, 1/7:70, 2:50, 4/0xc:500, 5/6/8/9:200, 10/0xb:400,
  0xe:0.
- Hear test `FUN_0048cec0` (`0x48ceec..0x48cf2f`): builds the noise's 3D point `(x, y + z, z)` and
  compares against the listener's 3D feet `[listener+0x50]+0x10`; strength = radius − 3D distance
  (y × 1.7434468) − deafness (`FUN_0048a830`: temporary deafness decaying, plus ambient LOUD sources).
  Truncate to whole units at `0x48cfe1` and check for a positive result **[C]**. Engine: `actions::Noise::z` / `Heard::z` (mission save v30), `Scene::height_at`
  for `MakeNoise`, `perception::noise_point3` + `perception::hear`; deafness 0.
  WP-8 **[bin + data]**: the LOUD part is `max` over active sources of `FUN_005b3c40` = source
  `+0x16` − distance to its point / polyline (`0x5b3c20`; global sources return `+0x16` unreduced).
  `+0x16` (`PositionalArea::volume_extra[1]`) is 0 in all 115 shipped positional sources, so the
  ambient deafness is exactly 0 in retail data; only the temporary deafness `+0x4fa` remains unmodelled.
- Noise emitters (WP-8, **[bin]**): every `call 0x48cca0` / `0x48ce80` in Game.exe —
  `0x46f31a/37/54` startled-animal calls (types 4/6/5, see below; earlier mislabelled "PC footsteps"), `0x478238` netted wriggle
  (type 8, 200), `0x48ed82` hit/KO/death cry (7), `0x497c4c` whistle (10), `0x4b0a75` net landing (1),
  `0x4b82c7` arrow impact (2), `0x4b87c4` projectile impact in the flight step `0x4b82e0` (0, 300),
  `0x4b941f` purse (9), `0x48cea4` / `0x5711e5` script `MakeNoise` (0xb / 0xc). There is **no**
  separate bowstring or sword-blow event. PC sword orders are audible below. Both tags remain for saves. Netted wriggle radius: 200.

- **`0x46f290` is not a footstep emitter** **[bin]**: it belongs to the animal class (`type & 7 == 0`,
  `IsActorAnimal` #83; its only callers are the animal state machine `FUN_0046ec50` and the script
  unlock `FUN_00576e00`, which takes the `& 7 == 0` branch). `FUN_0046ec50(5)` (startle) calls it:
  by the animal kind `+0x1d0` it posts noise 4 (kind 1, 500 px), 6 (kind 3, 200) or 5 (kind 5, 200)
  at the animal, sets `+0x1d4 = 1` and runs `FUN_0046ec50(0)`; kinds 0/2/4/6/7 post nothing. The
  same `+0x1d0` indexes the animal tables `0x6ae2e4` (flee distance), `0x6ae2f8` / `0x6ae30c` /
  `0x6ae320` / `0x6ae334` (wander) **[bin]**. Soldiers ignore all three types: `FUN_00433830` has no
  case for 0 / 4 / 5 / 6 **[bin]** (civilians `0x40d690`: 4 / 5 / 6 not handled in the engine). The engine has no animal
  actors, so nothing models these; `noise_type::ANIMAL_*` only names them: no mission has one to hear.
- PC footsteps (noise radius at PC `+0x1e4`, `FUN_0047ef70`) by action and ground material
  (`sprite+0xfc`; the SCOT/actor "light" field is the material) **[C]**:
  idle 15; walk: material 0/2/7 → 20, 1/3/6 → 40, 4 → 10, 5 → 200; run: 0 → 70, 1/3/6 → 150,
  2/7 → 75, 4 → 50, 5 → 400.
- The engine takes the material from the level TEXT chunk (`u16 n × {u8 material, poly}` **[D]**:
  parses exactly in all tested levels).
- **[bin]** `0x47f32c` includes crouch walk (16) in the ordinary material walk table.
  `0x47f364` sends orders `59..=79`, `96`, `100` (sword swings, parries, strangle victim, finishing blow) to `0x47f101` for a continuous
  **200 px** radius, even on a miss. Bow orders `85..=94` use idle 15; `127`/`188` use drop(mat) (`50/100/30/300`). The source is the
  current order at actor `+0x134`, field `+0x24` (`0x47f02d..0x47f06c`). When `[+0x134]` is `NULL` (`0x47f03c`, e.g. scripted pose without an `RHorder` or paused between orders), `FUN_0047ef70` forces `0x11b` (**0 px**, silent); when idle, `0x46434c → 0x464630` queues idle element `0xa1` (order `0`/`3`/`14` → 15 px, or `186`/`171`/`136`/`242`/`252`/`54` → 0 px). Special movement orders `187` carry walk (`0x498e78`), `201` leg-up walk (`0x4966ea`), and `305` shield walk (`0x499cc3`) are absent from `FUN_0047ef70`'s walk/run tables and emit **0 px** (silent).
- **[eng + bin]** `Ai::hero_stimulus` reads `Hero::action` for active swings/parries/actions, returns `0` (`0x11b`) for special movement (`carrying` / `187`, `in_legup_stance` / `201`, `shield_raised` / `174..=177`) and held scripted poses (`anim_hold`), uses `s.anim` during climb/jump transit, and maps stale `59..=79 | 96 | 100` frames with no active action to `STAND` (15 px).
- **[bin]** The human tick staggers sampling by actor ID every three ticks outside ATTACKING
  (`0x487dfb`, `0x487f33`). `0x488ab4..0x488ad9` posts a separate HEAR on each PC's rising
  edge, type 3 normally or type 13 when the PC has melee opponents. The latter takes priority
  over ordinary sounds. Sampling uses `((tick + id) & 0xffff) % 3 == 0` (`0x487dfb..0x487e05`,
  `0x487f4a`). The base actor constructor stores the old value of counter `0x6c081c` at +0xc
  and increments it (`0x462063..0x462078`). The mission resets it to zero at `0x4bed09`.
- **[bin + data]** One projectile (`0x4bf184`) and 30 objects (`0x4c0b91` → `0x4e27a0`)
  precede FLIM (`0x4c36e6`), TUPO and POUF (`0x54eeec`), OILE (`0x4c1d86`) and TOTO
  (`0x4e3620`). BORG (`0x4c1e5e`) follows those records. SCOT only records slots until
  `0x4c2761`. Thus a placed guard's ID is 31 + those five counts + his zero-based BORG
  index. In H01 the first is 88. Engine structure: rebuild the offset at level load and store a bit
  per hero in `Npc::heard`. The shipped combat missions have at most five PCs.
  The sound supplies a location. Seeing a hero after turning still uses the sight test.

## Suspicion meter (`FUN_00487d00`, `FUN_00488f60`, `FUN_004887a0`, `FUN_00488e00`, `FUN_00488b80`)

[C] unless marked. Multiplier site `0x488239..0x488263`. Civilian coefficient 16.0 at `0x677dcc`.

- Driver: the human tick `FUN_0048a980` (every 40 ms tick, after `FUN_00471b00`) calls the cone
  update `FUN_00486fa0`, then `FUN_00487d00`. No other path posts `EVENT-VIEW` for a PC: the soldier
  tick `0x4a5890` only adds `FUN_0044da40` (ENEMY-NEAR 0x43, only while in 0x98/0x99/0xa6/0xa7).
- 6 stimulus kinds, each a list of seen objects and a u16 meter at human `+0x63c + 2k`:
  - 0 humans (`EVENT-VIEW` 0)
  - 1 bodies (`SEESBODY` 9)
  - 2 objects (0xa)
  - 3 soldiers (0xb)
  - 4 missing guard "charly" (0x12)
  - 5 beggars (0x1f)
- Per tick and kind: `sum = Σ ftol(value * mult)` (truncation) over the list, where `FUN_00487d00`
  multiplies `FUN_00488f60`'s return value by **`20.0`** (`0x488258`: `fmul [0x6774a0]`, normal) or
  **`200.0`** (`0x488250`: `fmul [0x677568]`, when lookout flag `[ebx+0x654] == 1` for posture `0x13`
  at `0x487112`) BEFORE `_ftol()` (`0x642b7c`) and adding `meter += sum` **[C]**.

- Value (`FUN_00488f60(item, tick + npc[3])`) for kind 0:
  - enemy observer (vfunc `+0x130` == 1) seeing a PC: `V × (s + s) × 0.01`, recomputed when
    `tick & 1 == 0` (every tick in view modes 6/7 or with `+0x658` set) and **reused from the item
    cache (`item+0x10`) on the other ticks**, so it counts every tick;
  - enemy observer seeing a soldier-type human (type 0x14): `s × 16`, recomputed every 16 ticks,
    reused in between;
  - other observers (friendly civilians; the sheriff's use the soldiers' formula): `s × 16`, recomputed every 16 ticks, reused in between, no V.
    In forest levels with side-0 observers `s` is the 0/1 test `FUN_0048a350` (front half-plane +
    LOS, no cone) **[C]**. Engine: `Ai::visibility_from` uses it for everyone not on the sheriff's side
    (`Ai::sheriff_side`: soldier rank / civilian profile);
  - V = PC profile u16 `+0x92` when `engine+0x4aa8` is set (forest), `+0x90` otherwise.
  - PC action `0xf2` forces the value to 0; actions `0xf6`/`0xf7` (beggar disguise on/off) set the observer's "saw the
    change" byte `+0x7e4` (`0x489126..0x489184`, checked every tick even on cached ticks) **[bin]**. Engine: `Disguises::witnesses`; a disguised hero (posture 0x14) is skipped by
    non-witnesses (`perception::disguise_hides`) **[bin]**, see `notes/actions.md` (disguise).
- `s` = `FUN_00489680` (sight test, see above): 1.0 when d² < 400; else the distance score
  `FUN_00489d00` (1.0 when the ground distance (x, y·1.743)² ≤ 3600, else the 0.3/0.7 curve with
  f = d / range, range = u16 `+0x6cc` = `+0x6c2` × `+0x6c8` (1.0), ×1.4 in view modes 6/7 and for
  riders) then:
  - target posture (`sprite+0x8c`) 10 = crouched → `× 0.5` and **return** (no movement factor);
  - else movement state `+0x144`: {2, 8, 0xe} ×3 (walk), {3, 9} ×20 (run), {4, 5, 6} ×2 (bow
    stance), {7, 10, 11} ×1.5 (sword stance standing / fighting / parries `76..=79` / finish `100`), else ×1 **[bin]** (`0x4899ba..0x489acc`, `0x476163..0x4772ef`).
    `FUN_0046bcf0` is called with 1 at 82 sites: 1 = idle. Engine: `perception::movement_vis_mult` **[bin]**.
- Thresholds:
  - `EVENT-VIEW` (`FUN_00488b80` case 0) when `meter ≥ 1000`, or when `FUN_004887a0(k)` and
    `sum ≠ 0`; then the meter is reset to 0. `FUN_004887a0(0)` for an enemy observer is
    `main state (AI +0xc = human +0x4a8) > 2` (SEEKING, ATTACKING, …) or < 0.
  - `EVENT-SEES-SHADOW` 0x35 (`FUN_00488e00`, before the meter add, kinds 0–2): item flag `+0xc` =
    `value ≠ 0 && meter ≥ 100`; posted on its rising edge. The soldier dispatcher `FUN_0042e450`
    handles 0x35 only in main state 1: `FUN_00433790` → (1, 0x19 LOOKING-SHADOW), look at the
    point, 10-tick timer; the timer (`FUN_00424d50` case 0x15 at `0x42515e`) re-arms the 10-tick timer
    if `[human+0x650] != 0` (still seeing something that tick, `0x42a69b`), else calls AI vfunc 0 (resume duty) **[bin]**. No WONDERING/SEEKING follows from a shadow.
  - Decay: when `sum == 0`, `meter != 0` and the **mission tick % 20 == 0**, `meter −= 1`.
- No close-range or front-cone instant detection exists for DEFAULT/WONDERING soldiers: inside
  20 px the score is only 1.0. A standing V=100 PC therefore needs ≥ 500 ticks (score 1) and about
  1000 ticks at 100–250 px (`floor(2 × s) = 1`); the visible early reaction is the shadow look.
- Decoded times (V = 100, 40 ms ticks). The test `guard_detection_times_match_game_formula` checks
  them on H01_Lin_VL (Robin V = 80: stand 1000, walk 3/tick → 334, crouch 50 px 0/tick → never)
  and H03_Der_MK (V = 100: stand 1000, walk 334, run 23/tick → 44, crouch 50 px → 1000). A run can
  be detected sooner: heard footsteps put the guard in HEARDSTEPS (main state 3), and the first
  non-zero sum then posts VIEW at once.

  | hero | per tick | SEES-SHADOW | EVENT-VIEW |
  |---|---|---|---|
  | standing, 100 px (s ≈ 0.96) | 1 | ~101 (4 s) | 1000 (40 s) |
  | standing, ≤ 60 px | 2 | ~51 | 500 (20 s) |
  | walking, 150 px (s ≈ 0.82) | floor(4.9) = 4 | ~26 (1 s) | 250 (10 s) |
  | running, 150 px | floor(32.8) = 32 | ~5 | 32 (1.3 s) |
  | crouched (any speed), 150 px | floor(0.82) = 0 | never | never |
  | crouched, ≤ 60 px | 1 | ~101 | 1000 |
  | Will (V = 200) | ×2 | | standing 100 px: 334 |

- PC table (profile `+0x92` forest / `+0x90` town):

  | PC | forest / town |
  |---|---|
  | Robin | 100 / 80 |
  | LittleJohn | 100 / 100 |
  | Tuck | 50 / 100 |
  | Stuteley | 100 / 100 |
  | Will | 200 / 200 |
  | Marian | 50 / 100 |
  | MerryMen | 100 / 100 |

- Engine: crouching replaces movement with ×0.5. Friendly civilians ignore V. Decay on mission ticks divisible by 20 without input. Shadow on the rising edge of `value ≠ 0 && meter ≥ 100` (idle_ticks bit 0). SEEKING requires nonzero input to detect again.

  - **Recompute cadence & multipliers (`FUN_00487d00`, `FUN_00488f60`, `FUN_00489680`) [bin]**:
    - `key = (mission_tick + actor_id) & 0xffff` (`0x487dfb..0x487e0d`). Side-1 PC sight recomputes every **2 ticks** (`key & 1 == 0`, `0x4890af..0x4890d5`), forced every tick when tracking (view modes 6/7, `0x489648`) or alert `+0x658 != 0` (`0x488fd9`); side-1 soldiers (`0x489054..0x489082`) and side-0 observers (`0x4895b9..0x489609`) recompute every **16 ticks** (`& 0xf == 0`); bodies (`0x4891e5..0x489238`) and kinds 3/4/5 (`0x489295`, `0x489354`, `0x489411`) every **8 ticks** (`& 7 == 0`); objects (`0x4894d5..0x48952a`) every **4 ticks** (`& 3 == 0`). Non-recompute ticks reuse cached `item+0x10` (`Ai::sight_cache`, saved in `.rhsav` v43).
    - No ×4 carry multiplier (`0x489099..0x489184`, `0x498e54`, `0x498f89`) and no `HIRN/BUSH` visibility factors (`0x489680`, `0x6c0718` xrefs) exist in `Game.exe`; both unverified engine factors have been removed.
  - Within 60 px use ground vector (x, y·1.743), `FUN_00489d00`.

## Head markers (`ai::marker`) **[bin]**

- One marker per NPC (`+0x260`, expiry beside it): `0x419fb0(kind)` until replaced, `0x419fd0(kind, ticks)`
  timed; the calls sit beside `SetState` (`call [eax+0x10]` with `push sub; push main`). `0x48b510` (reset
  to (0,1)) clears it. `#228 SetEmoticon(npc, kind, ticks)` (`0x57aed0`) uses the timed form.
- Kinds (switch `0x5c5156`, table `0x5c71e4`; art = `DEFAULT.RES` `PICC`, lift above the head): 1 suspicion
  `0x36` (16 sizes x 8 frames, lift 12), 2 `?` `0x37` (12), 3 `!` `0x38` (12), 4 Z `0x39` (naps), 5 rain `0x78`
  (25), 6 sun `0x7a` (15), 7 storm `0x77` (25), 8 tornado `0x79` (15).
- Which state sets which: the table in `marker::on_enter`. "!" runs with him at an enemy (`0x432f80`:
  `0x432ff5` before `0x42ef80` sets 0x9b / 0x9c) and goes when the fight starts (`0x42ff4e`); ENTER-SWORDFIGHT
  (event 0x17, case `0x42e86b`) shows it 30 ticks; raising a shield not from 0xb8, 30 (`0x447351`); off for
  arrows `(6, 0xdf)`, 100 (`0x433731`).
- Not tied to a state: rain cloud 50 ticks on refusing ale (`0x425667`, question 6 of `FUN_00438cb0` = profile
  `+0x50`, `0x438d5f`) or coins (`0x425b19`, question 7 = `+0x54`; also when `0x44b120` finds another man there,
  not modelled); after looting a body, sun 20 ticks if richer, else rain (`0x4261a2..0x4261c5`).
- No kind-8 (tornado) call with a constant was found; scripts can ask for it.
- Selection `0x419e40`: nothing if vfunc `+0x48`, byte `+0x1ce` or posture 0x12. Meter = max(`+0x648` (largest
  sight meter of kinds 0 people, 1 bodies, 2 objects; `0x4884ad`), AI `+0x546`), capped 1000; size =
  `min(meter * 0.016, 15)` (`0x6774e8`, `0x6774e4`). No marker: the meter shows while nonzero. With one, by AI
  main state (table `0x419f94`): 0/1 the meter wins; 2 only for `+0x64c >= 2`; 3/5/6 for `>= 1`; 4 never
  (`+0x64c` = lowest kind that has risen since `+0x648` was last 0, `0x4882d8`, `0x4884e0`).
- Draw (titbit type 9, `0x5c4fff`): not while the man is hidden (`+0x12 == 0`), in a sector with bit 13, or
  still blipped (`+8`).
- Engine: people = `Npc::meter`, bodies = `body_meter`, objects = `object_meter` (save v58). AI `+0x546` is not modelled. Saved since v53.

## Events and states

- Event ids (`FUN_0041f540`) **[C]**:
  - 0 VIEW, 1 OUTOFVIEW, 2 HEAR, 3 REACHPOINT, 4 COULDNT-REACHPOINT, 5 DONE, 6 IMPOSSIBLE, 7 TIMER
  - 8 PC-SHOT-AT-ME, 9 SEESBODY, 0xa SEESOBJECT, 0xb SEES-SOLDIER, 0xc SEESFRIENDINTROUBLE (never posted, see Friend in trouble)
  - 0x12 SEES-CHARLY, 0x1f SEES-BEGGAR
  - 0x22 CALL-ALERT, 0x23 CALL-COMBAT-ALERT, 0x24 HEY, 0x2d PATROL-COORDINATE
  - 0x35 SEES-SHADOW, 0x43 ENEMY-NEAR, 0x46 STOP
- Main states (`vfunc+0x10(main, sub)`) **[C]**: 1 DEFAULT, 2 WONDERING, 3 SEEKING, 4 ATTACKING.
- Substate names (`FUN_0041c130`) **[C]**: see `ai::sub` (GOTOROUTE 9, ONPOST 0xb, ENROUTE 0xd,
  SCRIPT-DRIVEN 0xe, LOOKING-SHADOW 0x19, SEEKPOINT 0x49/0x4a, COMBAT-ALERT 0x8c/0x8d,
  REACTIONTIME 0x98/0x99, RUNNING-TO-ENEMY 0x9b, SWORDFIGHT 0xa0, HEARDSTEPS 0xf8, …).
- Reactions **[C]**:
  - **Sees an enemy** (`FUN_00433060`): remark 3, view mode 6 (`FUN_00487aa0`).
    - Distance < 50 → (4, 0x99) + `FUN_004303e0`.
    - Flag +0x285 set → (4, 0x99) with a 5-tick timer.
    - Otherwise (4, 0x98): face the enemy, 20-tick timer.
    - `FUN_00439cb0(hero, 100)` at `0x4332d5` **[bin]**: comrades within 100 px look there.
  - **Shadow** (`FUN_00433790`): (1, 0x19), look at the position, 10-tick timer.
  - **Hear** (`FUN_00433830`):
    - Reached only in main states 0..3 (dispatcher `FUN_0042e450` case 2) and through the gate
      `FUN_00438cb0(0xf, 0)` (is this more important than what he is busy with?). Full switch on the noise type (**[bin]**):
    - Noise types 1/2/9 in DEFAULT only → (2, 0x1d), look, 50 ticks (type 2 adds remark 0x1c).
    - Types 3/13 (footsteps; 13 while the hero has melee opponents, `0x488ad9`), 7 (hit cry), 8 (netted wriggle; ignored by riders `vfunc +0xf4` and in
      0x52): ignored in substates 0x29..0x34 (money/ale), 0x47, 0xf8. Else, if main ≠ 3 or sub = 0xfc
      or profile `+0x58` = 1 → (3, 0xf8) at the noise (type 7: no remark, timer 1; others: remark
      0x2f, timer 60 via `FUN_00438620` when main reads 1, else 1). Already SEEKING → (3, 0x47),
      remark 0x2f unless type 7, walk/look at the noise (`FUN_00412d60`), timer 1.
    - Type 10 → (3, 0x52), 60 ticks (whistle; with `FUN_00438cb0(0xd)` → (2, 0x42) 50 / (3, 0x47)).
      See “Noise reactions”.
    - Types 0xb/0xc (script `MakeNoise`) in DEFAULT only → (2, 0x1d), look, `70 + rand() % 60`.
    - Types 0 (projectile impact), 4/5/6 (animals), 0xe: no case → no reaction.
    - Engine: `Ai::hear_noise` implements the 1/2/9/7/8/0xb/0xc cases on `Stimuli::noises`, which
      now carry the Game.exe type (`actions::noise_type`, save v23); the rest of the chain is in
      `Ai::behave_noise`.
- After these (the 0x9b re-path timer and the 0xa0 hand-over: see Melee):
  - Reaction **[bin]** (`FUN_00432f80`): nearer than 50 px → `(4, 0x99)` and the decision at once (`0x4333be`), else
    `(4, 0x98)`, the turn, timer 20 as a limit (`0x433449..0x43349b`). Its DONE → 0x99 with 10 ticks, 1 within 30 px
    (`0x42a39e..0x42a448`); the branch with `FUN_00438620(30)` tests the main state after it was set to 4 and is dead.
    0x99 TIMER → decision `FUN_004303e0`; 0x9b re-paths every 10 ticks.
  - Within `dist[1]`: `AiEvent::ReachedHero` (combat hook) and 0xa0 (see Melee).
  - A lost hero can trigger a directional seek-point search on the loss tick (see **Lost enemy**).

  - A body or missing comrade leads to a search or a physical report (`0x43ccc0`, `0x43cec0`).
    The officer combat order is a separate event (see below).
  - Friendly civilians: VIEW → (2, 0x3b) admire, facing the hero, for 50 ticks.
  - Allied soldiers and TOTO PCs only patrol.

## Bodies and visibility

- **Body sighting rate** [C]: `FUN_00488f60` case 1 (bodies) returns sight score × **24.0**, recomputed
  every 8 ticks and cached in between (so it counts every tick); `FUN_00487d00` multiplies by 20 →
  `480 × s` per tick (`BODY_VALUE × PERCEPTION_MULT`).
- [bin] A corner graze blocks sight. `FUN_004eff80` / `FUN_004f0230` use inclusive edge tests (1e-9 slack in `FUN_0060ada0`). H01 prism 289 blocks all three target heights from the east walkway.

- **Unreachable body** [bin]: SEEKING-BODY 0x6e on `EVENT-COULDNT-REACHPOINT` (`0x42c9c0` → table `0x42e210` →
  `0x42cdd4`) takes the next body of the list `+0x54` (`FUN_0044cf00`), else searches (`FUN_0043a220`) around the walk's
  destination (`FUN_004165e0(me, 1, 300, 0, 666)`). Engine: `Ai::body_alarm`, `Npc::bodies` (list since v61).

- **SetInvisible** [C]: `FUN_00488f60` kind 0 skips a target with human `+0x23e` set (`SetInvisible` #180,
  `FUN_00579760`) or dead. H07 `InitializePCs` sets it on Robin. `Ai::set_invisible` is synced from
  `Entity::invisible` in `ScriptRuntime::sync_ai`.
- **H07 NPC 11** (sprite 161, a rich woman on the sheriff's side) never notices a hero placed 60 px before her **[obs]**:
  she stands at the edge of a grandstand (area 45, z 250) and that spot is the arena 150 px below, under her cone. A hero on
  her own stand (30 px before her) fills her meter and sends her for a soldier. No fault. Robin himself is `SetInvisible` in that mission.
- **`SetPosture(Robin, 100)` = sprite posture 0x17** [bin]: `0x5765ec` runs `FUN_0046bcf0(0x17, 0)` (jump table
  `0x576660` / index bytes `0x576688`; 0..17 set other postures). `FUN_00489680` returns 0 for target postures
  0x15..0x17, so **nobody sees him** at any distance, from any sight path (not only `FUN_00488f60` kind 0, which
  `SetInvisible` already blanks). The other readers (all `cmp [sprite+0x8c], 0x17`): the bow click `0x4df183`
  (a soldier target → bark E14, no shot), the bow elements in `FUN_00472070` (0x1d → orders 272 / 274 instead of
  85 / 87, 0x20 → 275 / 273, 0x21 / 0x22 → 278 / 277, 0x23 / 0xb2 → `+187` on 90 / 91 / 93 / 94), and `0x475f42`
  (`FUN_0046bcf0(0x17, 4)`: the bow stance keeps posture 0x17). Head and target points treat it as standing
  (`0x478960`). Anims 272..=281 exist only for RobinTown [data]. Engine: `Actions::contest_posture` (save v44), set
  by the script sync (`ScriptHost::posture_changes`), cleared when the hero does anything but stand or use the bow
  [bin] (idle orders `0x494b45` and bow shots keep it; every other call of `FUN_0046bcf0` sets another posture); `Ai::visibility_from` gives 0, `can_order(Shoot)` refuses soldiers. The anim swap is not applied:
  the engine's H07 Robin is RobinHood, who lacks 272..=281.
- **[bin]** Sword stance flags `+0x288/+0x289/+0x28a`: see melee turn-taking. Against a passive opponent, skip 90% of ticks (`0x47dedf..0x47deef`: `rand() % 100 >= 10`).

- **Merry men vs guards** **[bin]**: kind 0 gives `s × 16` for a type-0x14 human of the other side, looked at every 16
  ticks (every tick on alert) and kept in between, x 20 into the same meter as heroes (`0x489057..0x489094`, `0x677dcc`);
  VIEW at 1000. Engine: `Ai::perceive_foes` (the nearest in sight becomes the target, `FUN_0043d780(0)` **[bin]**). Free Friendly
  (SDMD) fighters attack visible free guards, and guards attack visible free merry men, through the normal
  `chase` (NPC targets supported; a downed NPC foe → resume). Script-locked or hidden characters are not
  targets.

### Bodies **[bin]**

- Knock-out (`0x48d990`) and death (`0x48b510`) both set `+0x4ee` when a hero did it. The victim's next tick
  (`FUN_0048a980`, dead men included) puts him on the body list of every NPC (`FUN_0048c4d0`). Nothing treats
  DEAD apart. A man killed after his knock-out is listed again, so he is noticed again (`Ai::forget_body`).
- A man shot by his own side (`+0x748`) is noticed only from more than 700 px away. Bodies felled by
  other NPCs (merry men, a brawl) are not listed: nobody takes note of them (`0x48b56e..0x48b57f`, `0x48da14..0x48da29`).
  Engine: `actions::Npc::unnoted`; brawl victims go on a separate loot list. A hit without a culprit comes from scripts only and is noted (`0x57652d`).
- A lying body is looked at 2 px above the ground.

## Engine integration

- OILE/BORG/TOTO sprites use movers. AI steps before movement. Scripted moves use pathfinding.
- Script locks suppress autonomous movement. See “Script locks” for perception. ReachPoint calls the waypoint handler with the actor. Events clear each step (ReachPoint, Detected, Alert, ReachedHero).

- **[eng]** F1 and Alt shade where a standing hero's feet could be while his head is in sight.
  Each two-pixel row projects the highest enabled walkable floor, tests the same plane and lamp
  reach as perception, and traces eye to target height +45. This shows exposure over parapets.
  The close sectors and all-round <20 px area share `View::in_cone` with detection. This
  projection is an engine aid, not evidence that the original drew a separate circle.
  Crouching, hiding, disguises, sound and remembered positions are independent of that preview.
  Thin gaps can fall between samples. The cache keys include body facing, head angle, patches and carts.
  The colour follows the NPC's main state.
  - green: default (civilians blue)
  - yellow: wondering
  - orange: seeking
  - red: attacking

  Also: meter bar (yellow, orange past 100), `main SUBSTATE` label, cyan line to the route target.

## Post-detection behaviour

- Carriers remain visible hero targets: carrying does not set `hidden` or `hero_down` **[D]**. `Game.exe` has **no** carry suspicion multiplier on the PC (`FUN_00488f60` `0x489099..0x489184`, `FUN_00489680`): carry orders `186`/`187` set `+0x144 = 0` standing (`×1.0`, `0x498e54`) and `2` walking (`×3.0`, `0x498f89`), while the carried body itself stays on list 1 (`SEESBODY`, `24 × s`, posture 7 / `z+25`, `0x498e67`, `0x498f9c`) **[bin]**. A shipped-data test verifies guards detect, attack, and hit a carrier; being hit drops the body at the carrier's feet **[bin]** (PC hit vfuncs `+0xb4` `0x49e850` & `+0xb8` `0x49e8a0` test `sprite+0x8c == 0xb` and call `FUN_0049bb20(0xc, 1)` at `0x49e881`/`0x49e8d1`).
- Full substate and event name tables, read from `FUN_0041c130` / `FUN_0041f540`, are in
  `engine/src/ai/names.rs` **[C]**; `sub::name` falls back to them.
- Main states 5 MENACING (`0x42ac7d` pushes `5, 0xd9`) and 6 FLEEING (`0x4132d0`, `0x44d1d0` push `6`) **[bin]**.
- Engine chain (substate names **[C]**; transitions and timings **[bin]** unless noted):
  - **Stimuli** (`Actions::stimuli`, filled by `noise()` and hits, cleared each action step):
    - a hero hit on a surviving, conscious guard counts as a VIEW (disabled/KO/dead guards do not shout alerts);
    - [bin] Strike code emits no clash noise.

    - civilians hear only a victim's cry (type 7) **[bin]**.
  - [bin] No sender for EVENT-SEESFRIENDINTROUBLE (0xc). Seeing an attacking comrade alone elicits no response. FilterAIEvent never receives code 11.

    - **Posters [bin]**: none found. AI events are a 0x2c-byte struct (`+0x20` id, `+0x1c` source
      kind) handed to the AI vfunc `+0x24`. Checked: every `call [reg+0x24]` site with the id
      stores in the preceding 150 instructions (no 0xc; the hits at `0x4265bc` / `0x46a42d` /
      `0x53200c` are SEH state / unrelated); the id builders `0x42c790`, `0x42c7b0`, `0x4188d0`,
      `0x41a930` and the id-parameter posters `0x40d980` (+ wrapper `0x42c980`), `0x42c890`,
      `0x42c8f0`, `0x4a5dc0`, `0x4a64a0` with all direct callers (ids 3–6, 0xd–0xf, 0x11, 0x15,
      0x16, 0x18, 0x19, 0x1b, 0x1c, 0x1e, 0x21, 0x24, 0x26, 0x28–0x2d, 0x30, 0x33, 0x38, 0x39,
      0x3e–0x40; never 0xc); every `push 0xc` before a call (only `FUN_00422b70(1, 0xc)` at `0x410adc`,
      the base entry's drop logger, and `FUN_00418c40(0xc, 0x1000)` at `0x42d13c`, not posts); a
      Ghidra pseudocode grep of all 1,760 functions in `0x401000..0x4e0000`. The deferred queue
      (AI `+0x17c`, drained by `FUN_0048a980`, saved by `FUN_00414be0`) only re-delivers posted
      events. Settled: the only computed ids come from `FUN_00488b80` (3, 9, 0xa, 0x12, 0xb, 0x1f, 1), and the queue is filled
      only at `0x41093c`, `0x410978`, `0x488c76..0x488dc3` **[bin]**: 0xc is never posted.
    - **Handlers [bin]**: both AI routers that call the event entry `FUN_00410620` ignore 0xc. Soldier
      (`FUN_00424bc0`, thunks in vtables `0x67752c` / `0x677fcc`; also officers, archers,
      crossbowmen, riders, shield bearers and Merry men, which share the soldier AI **[bin]**: its constructor
      `0x424540` has one caller, the BORG class constructor `FUN_004a1bc0` at `0x4a1c3b`): byte table
      `0x424cfc` → `FUN_0042e450`, whose table `0x42ee64` sends 0xc to the default `0x42ee09`
      (return). The only trace is `FUN_00438f80` (called for every event before the switch) storing
      stimulus rank 7 in AI `+0x14`, the word the hearing gate `FUN_00438cb0(0xf)` compares with
      `+0x10`; each later event rewrites it first (`FUN_00438f80` runs before every switch, `0x424c58`), so it has no
      visible effect **[bin]**. The other
      router (`FUN_0040bfd0`, thunks `0x40eb70` / `0x471550`; the non-soldier AI, built by `0x40bf20` from the
      OILE civilian constructor `FUN_0046ffe0` at `0x47007c` **[bin]**) maps
      0xc to `FUN_0040d150`, whose table `0x40d3d8` only handles 0, 2, 9, 0x16, 0x46: 0xc → return 0.
    - **Scripts [obs]**: of 249 `FilterAIEvent` handlers in the 39 shipped `.scb`, only S03 FoB
      `Hunter01` tests code 11, falling through into the same block as 8 / 13 / 33 / 34
      (`SetScriptGlobal(0, 0)`, sequence `Stub58(GetActor(57))`, return 1): dead code in Game.exe.

  - **How Game.exe draws guards to a fight** (**[bin]**): (1) the victim's **hit cry**:
    every NPC hit reaction (`FUN_004748f0` standing hit / killed, `FUN_00474ad0` KO, `FUN_00474d60`
    blow, `FUN_00483d90` knock-down) first calls the human vfunc `+0x164` = `0x48ec70`: a speech
    line plus `FUN_0048cca0(7, pos)` (70 px) unless AI substate `0x29..0x34` or flag `+0x1ce`; soldiers
    within 70 px go (3, 0xf8) at the cry (engine: `Scene::npc_cry` → `NoiseKind::Cry`); (2) the
    detecting soldier's look-there call (`FUN_00439cb0(pos, 100)`, posts only 0x27); (3) ENEMY-NEAR 0x43 from the soldier tick
    (`FUN_0044da40`, only in 0x98/0x99/0xa6/0xa7). PC sword orders are audible at 200 px
    (see Hearing), and an officer can give combat orders. Merely seeing a comrade fighting
    posts no event.
  - **Bodies**: dead / KO / tied NPCs in the cone fill a body meter (100 × sight score every 2 ticks;
    trigger at 1000) → BODY_REACTIONTIME 0x6d → SEEKING_BODY 0x6e (run to the body; if carried away or woken before arrival, search `last_seen`; if unreachable beyond 40 px `CONTACT`, resume) →
    LOOKING_DEAD_BODY 0x71 (dead: turn to the body, 50 ticks, no animation, `0x42759c..0x42766b`) or AWAKENING_SLEEPER 0x72
    (KO / tied: posts element 0x4b to himself → wake anim 189, `0x427704`; not the kneel 158..160 [bin]; the body gets up) → report or search (`AiEvent::Alert` is an engine notification). Woken comrades are cleared from `Npc::known` so guards react if they are downed again.
  - **Missing comrade**: only through a waypoint's `CheckFor`, see
    [Checking on a comrade](#checking-on-a-comrade-checkfor-fun_00439080-bin); the engine's earlier every-25-ticks squad
    check is gone.
  - **Civilians**: friendly ones flee from a hero in a sword fight and from a victim's cry, and never notice
    bodies; the sheriff's ones run to a soldier.
  - **Melee** (RUNNING_TO_ENEMY → SWORDFIGHT 0xa0):
    - **Approach** (`FUN_0042ef80`) **[bin]**: runs to the enemy's present place with stop radius `sword.dist[1]` (`0x42f8cd`, `0x42fb0a`, `0x42fbe4`, `0x42fc80`), on a flat **10-tick** timer (`0x42fc61`, `0x42fcf2`, `0x42f967`). At a check with map distance (raw, no y stretch) `<= dist[1] + 10` (`0x42f69f..0x42f6bb`) he draws (element 0x32) and enters `(4, 0xa0)` with timer 20 (`FUN_0042fe00`, `0x42ff63`).
    - **Decision** (`FUN_0043db20`, every 20 ticks) **[bin]**, in this order: no opponent → QUIT-SWORDFIGHT; relieve a comrade (below); cheat PAM; one time in three a tactical position (`FUN_00441650`, see [Several men at one enemy](#several-men-at-one-enemy-bin)); farther than `dist[2]` of both → `(4, 0xad)`, walk up to `dist[1]` (`0x43e69b..0x43e769`; not a combat trainer) and decide again on arrival (`0x42aba0`); enemy in a hit reaction (orders 0x66, 0x68..0x6e) or not in a sword stance → nothing; else the strike, `(4, 0xa1)`. Its end sets `(4, 0xa0)`, timer 20 (`0x42a589`); a strike broken off by a blow reports DONE at that moment (`0x48d868..0x48d8b3`), so the timer runs while he reels.
    - **Answer to a known blow** (event 0x19, `0x476f8b..0x476fff` → `FUN_00442190`) **[bin]**: at the start of a blow every man
      it will reach gets the event (substates 0xa0, 0xa1, 0xac, 0xad). He knows the last blows he met (AI `+0x288..+0x290`, strikes
      0..8, `FUN_0044d400` from `0x473395`): one, two with skill 50, three with 80; strikes 7 / 8 are also taught to fighting
      comrades of skill 70 in a 400 x 400 box. Unknown → nothing. Known, `FUN_00485240(1)`: with chance max(skill, 50) the strike
      chooser, limited to anims over 2 ticks before the opponent's; else nothing with chance skill. No strike and anim 76 is short
      enough: against a knock-down blow with skill >= 50 a run to 20 px beyond its reach, `(4, 0xec)` (`FUN_00445210`: directions
      0, +-1, +-2, +-3, 10 px shorter until free), then 0xa0 / 20; else the guard, element 0x34, `(4, 0xa2)`, anims 76 / 77 for the
      blow's length + 10, then 78. On the raised guard (sub-posture 10) only strikes 0xc / 0xd count (`0x47e954..0x47e984`).
      Either breaks off a blow of his own (`0x41a3e0`). Engine: `ai/parade.rs`.
    - **Relief** (`0x43dfcc..0x43e2fe`) **[bin]**: when his opponent has two or more opponents, he looks for the nearest comrade within 500 px with two or more, takes that man's opponent nearest to himself, and changes over if he is the nearest to him among those around his present one. If that is his present one, this decision is spent.
    - **Leash** (`0x47dcc7..0x47dd7a`) **[bin]**: beyond the smaller `dist[3]` (150 everywhere), or with dz > 40 on different areas, the fight breaks; `(4, 0xa3)` sword away, two 3-tick timers (`0x42cec9`, `0x42abd0`), then the approach again.
    - Engine (`Ai::chase`): 0xa1 / 0xa3 / 0xad are not substates of their own but a running action, a delay and a goal within 0xa0 **[eng]**: the same times, one state less to save. The blocked line of `0x47dd7a` is covered by the LOST-VIEW rule. The step back at `d < dist[0]` (`FUN_0047e1e0`), the low strikes and the ducks are the stance's: `actions/stance.rs`, [actions](actions.md).
    - `rhcombat --stats --seeds 8` (Robin against each sword soldier of H01, H02, H12, S01, a blow 30 ticks after each), before → after (with the answers): Robin wins 517 of 591 → 586 of 620, loses 52 → 30, no end 22 → 4; mean fight 122 → 104 ticks; a soldier's blows per fight 2.0 → 1.0; Robin's health left 68 → 83. By skill 0-20 / 30-60 / 70-100, losses 0/18/34 → 0/3/27, length 116/119/134 → 74/112/144 ticks **[obs]**.
    - he picks a strike via the weighted chooser `Ai::pick_strike` (`FUN_00485240`, `FUN_00485590`, `FUN_00482240` **[bin]**), plus low strikes 59 / 60 when the hero is crouched;
    - he uses the fixed **20-tick** (`0x14`) `SWORDFIGHT` (`0xa0`) decision interval (`0x42ff68`, `0x42e8b5`, `0x42a59a`, `0x42a62c`, `0x42a657`, `0x42aaee`, `0x42ab78`, `0x42abb6`, `0x43db83`) **[bin]**;
    - strikes are resolved by `actions::sword::resolve` (`FUN_0047e7d0` **[C]**). A type 2/4/6 strike knocks a
      crouched hero flat (`FUN_00483d90`) **[C]**, so crouching does not protect a hero in melee.
  - **SWORDFIGHT in the game** **[C]**:
    - `FUN_00424d50` case 0xa0 on TIMER (event 7): for every PC fighting in substate 0xa4 it calls
      `FUN_0042c890(0x28, …)`, then `FUN_00430020` (rebuilds the list of visible enemies), substate 0xa5
      RESERVE-OVERVIEW, timer 20. The strike itself is not chosen there.
    - The swordfight decision `FUN_0043db20` (re-arming `0xa0` timer **20 ticks** at `0x43db83`): quits (0xa3) when the opponent is gone,
      faces him, may switch to a closer opponent, may back off (0xad / 0xac), and finally, **if the opponent's `+0x144` is 7..11** (sword stance / parry) and he is not
      in a hit reaction, picks a strike with `FUN_00485240(0)` and posts it (substate 0xa1, priority 2).
    - The strikes of a fighter in the sword stance (order 54) come from the human tick `FUN_0047dc00`: turn taking
      (`+0x288/+0x289/+0x28a`), chooser strike for soldiers, then a low strike 59/60 and a duck 61/62 (see
      `notes/actions.md` §6, "Attack turn").
    - `FUN_00424d50` case 0x9e (TIMER): a soldier in parry/crouch (`+0x144` = 10) posts element 0x36 to
      itself before going to 0xa0. In `FUN_00472070`, element `0x36` queues order **78** (`0x47670a..0x476830`: parry-hold/loop order, setting `+0x144 = 0xb` for element `0x35` or `0xa` otherwise and counting down `[+0x492]` from 30 **[bin]**; `0x35` queues `320`/`77` parry enter `+0x144 = 0xa`, `76` parry hold `+0x144 = 0xb`, `79` parry exit `+0x144 = 7` at `0x47662b..0x476705`).
  - **Ranged** (`rhs` starts with archer / crossbow, or — set in `actions::attach` from the NPC's own actor —
    a soldier type whose profile has a ranged record (`Stats::soldier_ranged > 0`), which adds `MerryManBow`
    (record 1, 250 px): Debut's freed hidden archers and Tac21's allies used to stand idle on post
    **[D: profile.cpf section 4 u32 `+0x4c` is 3 for all 7 Archer* records, 4 for all 7 Crossbowman*, 2 for MerryManBow and 0 for the other 54]**):
    - 70..400 px: BOW_LOADING 0xb1 / BOW_AIMING 0xb2 / BOW_SHOOTING 0xb0 (85 → 93 + arrow → 86), with a
      40-tick reload;
    - closer than 70: ARCHER_RETIRE 0xb5, which backs off once, then turns to face the target (`BOW_AIMING`) and shoots or engages in melee.
  - **Hero down (`MENACING_PC_IN_COMA` `0xd9`) [bin]**: entered in `(5 MENACING, 0xd9)` (`0x42ac7d`, setting `PC+0x5e8` via `0x447030` at `0x42adaf`) with a **20-tick** (`0x14`) timer (`0x42ad32`, `0x42adb7`); on each 20-tick TIMER (`0x42bd52..0x42bdb1`), checks `dist < 100.0` (`[0x67755c]`), target KO (`+0x1ce != 0`), and `0x49f510() != 0`, re-arming 20 ticks indefinitely until the target wakes, moves `>= 100` px away, dies, or another standing hero interrupts.
  - **No time limit [bin]**: an ignored LOST-VIEW leaves the chase on, to the enemy's true place (`0x42f90e`). No way there →
    `FUN_0044d0b0` (table `0x44d1a8`): main 3 searches around himself, main 4 with an opponent → 0xa0, else back to duty.
    `FUN_00430300(0)` looks for another enemy and decides again after 10 ticks; for a visible one out of reach that is the wait the engine does.
  - **Hit / combat lock [bin]**: substate `0xa9` (`GOT_HIT`) is **never entered** in `Game.exe` (`0x42c0d4` maps `0xa9..0xab` to no-op `0x42c0b6`); `EVENT-GOTHIT` (`0xe`, `0x42eacb`) either adds an attacker to melee opponents or chases (`FUN_00432f80`). AI pause lock `+0x174` bit 1 (`0x48aa91` via `0x46d710`) triggers only during postures `4, 5, 9` (climb / knockdown fall) or elements `0x13`/`0x2d` and FIFO-queues incoming AI events into `+0x178` (`0x410957`), draining them when the posture ends (`0x48aacf`, `0x48ad21`). Engine: `LockOwner::Combat` holds hit-reaction / knocked-out NPCs while keeping their state; busy NPCs skip behaviour.
- **Script feed** (`Ai::script_state`, `ScriptRuntime::sync_ai`) **[bin]**: sets `e.alert` (`human+0x658`, `0x4351be..0x435309` & `0x413640..0x413795`: **0** for `NONE`/`DEFAULT`/`(WONDERING, UNDER_NET 0x3a)`, **1** for `WONDERING` other / `SEEKING` / `MENACING` / `FLEEING`, **2** for `ATTACKING`) and `e.ai_state` (main state). Natives 121–126
  read these. Script-locked or disabled NPCs are not overwritten. `SetAlwaysAttentive` (#177)
  sets a minimum alert of 1 (`0x41376e`) and immediately requests a weapon raise on enable
  (`0x444440`). Disabling it changes the default for the next state transition. See
  [Soldier weapon-ready stance](animation.md#soldier-weapon-ready-stance-bin).
- Hero reach comes from the sword profile. [bin] Sight call 100 px.

- **WONDERING-LOOKING chain (WP-8) [C]** (`FUN_00424d50`, case = substate − 4; names `0x6a9dc4..`):
  - Entering `(2, 0x1e)` LOOKING-1 always sets timer 30 (`FUN_00416710(0x1e)`; e.g. case 0, wasp-away `0x42d91f`).
  - LOOKING-n TIMER (cases 0x1a / 0x1c / 0x1e) → `(2, n-SIDEWARDS = sub + 1)` and a side glance, view mode 2
    when `rand() & 1 == 0`, else 3 (`0x427093`, same glance as `0x4b`).
  - SIDEWARDS-1/2 DONE (cases 0x1b / 0x1d) → `(2, next LOOKING)`, body facing `+5` sixteenths (`FUN_00412f70`),
    timer `(rand() & 7) + 30`. SIDEWARDS-3 DONE (case 0x1f) → vfunc 0 (resume).
  - Engine (`ai::sub::WONDERING_LOOKING_n_SIDEWARDS`, `WONDER_LOOK_FIRST_TICKS`, `WONDER_LOOK_TICKS`,
    `WONDER_TURN_STEP`): as above with `npc_side_glance` (alert anims when main ≥ SEEKING) and a 20-tick fallback
    for sprites without glance anims. The states always come with main 2 (`0x425352`, `0x425366`) **[bin]**.

## Alert route (`path2`)

The BORG record's second path index is the AI object's `+0x0a` (the AI is the virtual base at actor `+0x49c`, so
BORG `+0x4a6` = AI `+0x0a`, and `path` `+0x4a4` = AI `+0x08`) **[bin]**. It is read in three places, all
alike: if AI `+0x22f` is clear and `path2 != -1`, set `+0x22f`, give the route follower (actor `+0x4cc`) that path
(`FUN_00550f60`) and set AI `+0x70` **[bin]**. `+0x22f` is cleared only at construction (`0x424859`), so the
switch happens at most once and there is no way back to `path`.

- Native `SwitchToAlertPath` (`0x44cae0`); in main state 1 it then calls the duty function, so he sets out at once.
- **Coming round from a knockout.** `LOSE-CONSCIOUSNESS` sets `(0, 2)` and view mode 0 (`0x410b25`). Event `0xd`
  (`0x42d5b6`), only from substate 2, enters `(0, 4 SLEEPING-AWAKENING)` with timer 100. On DONE or TIMER
  (`FUN_00424d50` case 4, `0x424db6`): alert route, view mode 2, `(2, 0x1e WONDERING-LOOKING-1)` for 30, the usual
  look around, then duty. A combat-knocked-out soldier therefore forgets what he was doing.
- **After `EVENT-STOP`.** When `(3, 0xfc GOT-STOP-EVENT)` times out (`0x42a2f3`): alert route, then the same look
  around.

Engine: `Ai::take_alert_path` (`path2` is taken, so it doubles as the flag), `Ai::on_wake`,
`sub::SLEEPING_AWAKENING`. Civilians are not affected.

## Script locks

- `LockAI(actor, q)` (`0x576d80` -> `FUN_00418b80`) sets AI `+0x1c4 = 1` and `+0x1c5 = q`; `RecordLockAI` always
  passes `q = 0` (`0x48daac`); unlock = `FUN_00418bc0` **[bin]**.
- The sight tick does not test the lock. The event entry `FUN_00410620` does, after the script filter: with
  `+0x1c4` set the event is lost (`q = 0`) or appended to the FIFO list at `+0x178` (`q = 1`, every event except 3 `REACHPOINT` and 5 `DONE`) **[bin]**;
  the list is drained FIFO on unlock by `FUN_0048a980` (`0x48ad1f..0x48aee5`) **[bin]**. The KO flag `+0x1ce` blocks events separately.
- Engine: `ScriptWatch::{Drop, Queue, React}` and `Ai::queued_events` (`QueuedEvent::{View, Noise, Apple, Body, LookThere, CombatAlert}`, save v31). A character busy with a sequence but *not* locked (`React`, e.g. `Tac04`'s digging soldiers) reacts at once to sight, hits, noises (footsteps, whistles, purses, cries, script `MakeNoise`), apples, bodies, and comrade calls, and the sequence loses him; one locked with `q = 1` or walking under a script (`Queue`) queues those same events and replays them FIFO on unlock. KO interrupts sequence steps.

### EVENT-STOP (0x46) **[bin]**

- Sent by a hero who walks up to a moving man to punch or strangle him (`notes/actions.md`). Soldier `0x42ed93`:
  ignored in main state 0 and in `(4, 0xa0..0xa2, 0xac, 0xad, 0xec)`; else he stops, attention 2, `(3, 0xfc)
  GOT-STOP-EVENT` for 100 ticks, then `(2, 0x1e)` for 30 and the usual look around. Civilian `0x40d37d`: the same 100 ticks.
- It goes through the normal event entry (script filter, AI lock), so a man held by a script walks on.
- **Engine**: `Ai::on_event_stop`. The three of `0xa1`, `0xac`, `0xad` are part of its 0xa0. Script filter and lock.

### EVENT-STOP and scripts (`FUN_00410620`) **[bin]**

- It passes the event entry like all others: script filter (code −2, P0 0), then the AI lock. Locked: lost; locked with the queue
  flag: he walks on and stops for 100 ticks after the unlock. Walked about by a sequence without a lock: he stops at once
  and the sequence loses him.
- Engine: `QueuedEvent::Stop`, `ScriptWatch::Walk` (a man walking in a sequence: other events still wait for his arrival **[eng]**: he may be off the map).
  New tags 9 and 3 in the save, layout v36 unchanged.

## Reactions to hero items

- **EVENT-APPLE 0x1c** **[C]**: soldier dispatcher `FUN_0042e450`. Unless flag `+0x268` is set, it stores the thrower's position at AI `+0xd0` and sets main state 2 (WONDERING).
  - Engine: `HeardKind::Apple` goes only to the guard hit; it blinds him (`(2, 0xed)`).
- **Purse** **[C]** noise type 9 (radius 200).
  - [bin] `0x4b9200` returns sound 506. Landing (`0x4b9220`) posts noise 9 at `0x4b941f` and
    scatters coins of type 8. In `FUN_00433830`, types 1 (net), 2 (arrow) and 9 share the turn
    and 50-tick watch in (2, 0x1d) from DEFAULT. **Only type 2** passes the compare at
    `0x433d2c` and plays SD 28 at `0x433d36`. The purse makes him look silently.
    It supplies no target for a walk. The coins have to be seen or reported by the patrol.
- **Whistle** **[C]** noise type 10 (radius 400).
  - Engine: by curiosity (`profile.cpf` `+0x56`).
- **Stone dodge** (`0x4baa30`) **[C]**: armoured VIPs (`vfunc 0xf8`) or soldiers rolling `rand() % 100 < swordprofile +0x14` dodge catapult stones and receive `EVENT-APPLE` (`0x1c`, thrower pos) instead of damage (wired in `Scene::missile_landed`).

## Ale, coins, net and wasps

Code: `ai/mod.rs` `perceive_items` / `behave_items`; `actions/items.rs`.

- **Ale** (object type 3, `FUN_004a5fe0`, registered by `FUN_0048c5b0(obj, 2)` as a seen object, kind 2 → EVENT-SEESOBJECT 0xa) **[C]**. Only a soldier with profile `+0x50 != 0` goes for it (`0x425583`).
  - Reaction `FUN_00434710`, main states 0..3: speech 0x21, face the ale, (2, 0x35 ALE-REACTIONTIME), timer 60 **[C]**.
  - The timer handler `FUN_00424d50` has case labels equal to substate − 4 **[C]**:
    - 0x35 timeout: the ale still there → (2, 0x36 APPROACHING-ALE), speech 0x22, walk to it (reach 20), timer 20. Otherwise speech 0x23 / 0x73 and resume.
    - Reaching it: if gone → walk back, (2, 0x38 ALE-AWAY), timer 30. Otherwise element 0x8d → (2, 0x37 DRINKING-ALE).
    - After drinking or ALE-AWAY: the next seen ale, or resume.
  - Soldier accept 0x8d → order 0xa5 (anim 165). Dispatcher 0x4a3040 case 0xa5 clears the ale's active flag (consumed); at the end, drunk byte `+0x4c0` += profile u16 `+0x50`, capped at 100 **[C]**.
  - Engine: guards see an ale (object sight checked every 4 ticks) → (2, 0x35), 60 ticks → walk → verify ground distance ≤ 40 px (`CONTACT`; if unreachable, resume) → `npc_drink` (anim 165, `NpcEffect::Drink` at the key frame) → (2, 0x37) → resume. Gone on arrival → (2, 0x38), 30 ticks. Drunk += profile `+0x50` (`Npc::ale_drunk`, capped at 100) **[C]**. Consumed/recycled prop sprites are cleared from `Npc::known` (`Ai::forget_known` / `prune_known`) so guards notice subsequent ales/coins reusing the same sprite.
  - **Drunkenness effects (`+0x4c0`)** **[C]**:
    - Sight cone (`FUN_00486fa0`, `0x4877ed..0x487973`): 4-oscillator range & half-angle shrinkage/wobble (wired in `Ai::view`).
    - Ranged skill (`vfunc +0x128` = `0x4a5ba0`, called at `0x42af45`, `0x431d2c`, `0x47be5d`): `effective_skill = floor(skill · (1 − 0.01 · drunk))`, lengthening aim time and reducing hit chance (`0x47be5d` feeds `FUN_004500c0`; wired in `Scene::arrow_scatter` via `Scene::ranged_skill`). The engine's extra drunk reload is gone (the skill already includes the drink).
    - Melee strikes (`vfunc +0x158` = `0x4701a0`; `FUN_00485240` `0x485373`/`0x4853bd`, `FUN_00485590` `0x4855f4`): rejects strike slots `0..=6` when `drunk > [80, 50, 0, 20, 20, 0, 0, 80, 80][slot]`, bypasses skill cap on wide sweeps 7/8 and adds `+500` score when `drunk > 0` (wired in `Ai::chase`).
    - Walk anim & lateral stagger (`0x4a3040` order `6` at `0x4a348a`; `0x4a44d0` loop `0x4a4597..0x4a4911`) **[C]**:
      - Soldier order `6` (`WALK`) plays anim 143 only while the weapon-ready flag `+0xa2c` is set, drunk or not; a calm
        drunk soldier walks with anim 6. `drunk > 0` only swaps the turn step for `0x4a4a40`, a slower one (`0x4a34de`
        ready, `0x4a3565` calm) **[bin]**. See the [weapon stance state table](animation.md#soldier-weapon-ready-stance-bin).
      - Path stagger `0x4a44d0` (vtable `+0x98`, `0x67808c`, loop `0x4a4597..0x4a4911`) skips crossings (`[cur+0x10] == 0x13`) and runs `pass = 0; pass < drunk; pass += stride` (`stride = 30` walking, `60` running) with `scale = max(drunk, 30) * (0.01 walk | 0.003 run)`. On each segment it tries up to 3 times to insert `mid + dir_offset(rand & 15, (rand & 15) * seg_len * scale * 0.03)` validated against walk-area containment (`0x4f9170`) and clear segment (`0x4f6c20`).
      - Engine: `Ai::stagger_drunk_path` applies this fractal midpoint stagger in `Ai::go_to` when `drunk > 0` **[C]**. Drunkenness alone leaves the walk animation unchanged.
- **Coins** (object type 8) and purses (type 7) **[bin]**
  - Object vision (`0x4894d5..0x489525`, `0x489b30`) samples every fourth tick and reuses
    the last value between samples. It skips +0xfc (alms), tests ground z + 1 against 3D range
    and the forward half-plane, then checks cone and LOS (`0x489eb0`). Kind 2 contributes
    four times the distance score, × 20 a tick into the object meter; at 1000 he notices every object in view, and at
    once when he is wondering or searching already (`0x4887df`, jump table `0x48883c`; people and bodies need
    SEEKING, `0x4887c0`). So a coin takes 13 ticks close by, about 50 at the edge of sight. Engine:
    `Ai::perceive_items`.
  - `EVENT-SEESOBJECT` in main 0..3 passes through the patrol (`0x42eaad..0x42eac1`).
    `0x4347c7..0x434892` asks SD 33, faces and tracks the object (view mode 6), and sets
    (2, 0x29) for 30 ticks, 60 for rank 1. Further sightings go on a list (`0x434762`).
  - At timeout (`0x4259fd`) the usual profile check is `FUN_00438cb0(7,0)` → +0x54 nonzero
    (`0x438d75`, loaded at `0x56aaa7`). Refusal plays SD 41 or VP 119. Acceptance plays
    SD 40 (`0x425a77`) and starts (2, 0x2a) with reach 20. After 5 ticks, then every 20
    (`0x425afc`, `0x42bda2`), a visible rival in `0x2a..0x34` on the same side makes him run (`0x2b`,
    `0x425b83..0x425bda`, `0x4460f0` → `FUN_0048a350`: front half-plane or `< 50` px + LOS, matching the engine's `sees_coin_rival` **[bin]**). Arrival needs an active object
    closer than 25 (`0x425c7b..0x425d32`). Order 0x7e plays anim 122, removes the coin and
    credits 10 at its key frame (`0x4a3f8a..0x4a3fd7`). The engine saves that pending effect as
    `NpcEffect::TakeCoin` (tag 6).
  - `0x445d40` selects the nearest remembered coin with a 300 penalty across walk areas.
    `0x425ec9..0x425f03` goes back to 0x29 with a one-tick timer. The engine uses `Npc::known`
    to retain sightings across turns and pickups. It takes the prop's area on the observer's layer
    **[eng]**: props have no area here.
  - **Brawl** **[bin]**. Before the pickup key frame, `0x425e26..0x425e6c` sends event 0x11
    to other collectors. `0x4461a0` tests sight of the taker, the coin being sought or remembered,
    and profile check 9 (also +0x54). Table `0x4463f0` sends 0x29..0x2c to 0x2d, the rest
    add the claimant to their rival list. At `0x4468a0` rank 0 with greed below 100 stops
    when the integer percentage of visible brawl victims among victims and collectors (self included)
    reaches greed. Rivals are ranked by distance with 300 added across areas (`0x446400`).
  - `0x4262c8..0x42661c`: after 30 ticks, bark 0x2a and run (0x2e) to 30 px, update when the target
    moves over 3 px, accept within 33. Element 0x56 (0x2f) punches for 40 KO (`0x477a59`).
    A conscious victim goes through 0x30 and 0x31 and retaliates (`0x42ec9b`, `0x426834`,
    `0x4267bc`). Repeat after 30 ticks, or 10 on switching rivals. `0x4469e0` returns to a remaining
    coin at a run. Collectors see each other by `FUN_0048a350` (range, then within 50 px all around but straight ahead,
    else before the body within the night reach and with a free line; also the forest rule of `0x4897aa`) **[bin]**.
    The engine uses the normal hit recovery, and keeps the list made at the end of 0x32 (`0x425f18`, `Npc::loot` since v61).
  - **Watching and looting** **[bin]**. No more money → 0x32, left then right
    (`0x425eae`, vfunc +4(2) → `0x43d988`). `0x473749..0x473793` marks a same-side knockout
    (+0x748, unclaimed +0x749). `0x446a70` sorts visible victims by distance. Claim before walking
    (0x33, `0x425fbe`) to 20 px. Within 100 px search (0x34, element 0x55), transferring the
    entire purse (`0x48d690`). Bark 0x2b on a gain or 0x2c otherwise (`0x42619b..0x4261d6`),
    then try the next. Save v45 records rivals, claims and pending punch and loot effects
    (tags 8 and 9).
- **Net** **[C]**: a caught soldier gets AI message 0x1d EVENT-NET → (2, 0x3a WONDERING-UNDER-NET), view mode 0 (off, `0x410bde`); base AI pre-filter (`0x4109b7`) drops all AI events except `0x0f` (`LOSE-CONSCIOUSNESS`) and `0x1e` (`EVENT-NET-AWAY`). Comrades free him through (3, 0x6f SEEKING-NET), (3, 0x70 SEEKING-TAKING-NET; no timer, orders 4 × 122 then 169, see `actions.md`), then `EVENT-NET-AWAY` 0x1e (`0x42d930` → view mode 1, `(2, 0x1e WONDERING-LOOKING-1)`, timer 30).
  - **Rescue trigger** [bin]: a netted human is noticed like a body. `FUN_0044a750` (body
    reaction) tests the body's net counter `human+0x23c` (incremented per catch by `FUN_004b0e50`
    `0x4b1142`): non-zero → `FUN_0044a830`: nearest netted human of the catch list (`FUN_004857b0`),
    (3, 0x6f SEEKING-NET), walk there (`FUN_00412cf0`), else (3, 0x6e SEEKING-BODY). `FUN_00424d50`
    `0x427b4b` re-enters `FUN_0044a830` on `EVENT-DONE` while the counter is set. Engine: netted,
    standing NPCs join `Ai::perceive_bodies` (body meter, `EVENT-SEESBODY` filter, 20-tick
    BODY-REACTIONTIME), which then goes to SEEKING-NET; on arrival `Scene::npc_take_net_off` kneels for
    the 30-tick SEEKING-TAKING-NET (3, 0x70, anims 158/159/160). Release at completion.
  - **[bin]** Net capture (`0x4b0e50`) puts victims in `(2, 0x3a)` blind (`0x410bde`, `0x4109b7`). Release (`0x4b1270` → `0x4b131a`) calls `0x48c6a0(victim, 1)` clearing body-sight lists for re-netting, and sends `EVENT-NET-AWAY 0x1e` (`0x42d930..0x42d981`) → view mode 1, **`(2, 0x1e WONDERING_LOOKING_1)` for 30 ticks** (`0x1e`, followed by the `WONDERING_LOOKING_1..3` glance chain). Engine matches `0x42d930` (`release_from_net` → `WONDERING_LOOKING_1`, `now + len + 30`).

- **Wasps** **[C]**:
  - Sting (`0x4a2590` case `0x89`) posts AI message `0x1a` (`EVENT-WASP`). Base AI pre-filter (`0x410ab3` → `0x410b74..0x410bc6`) clears AI state (`0x410600`), cancels timer 7 (`0x419fb0`), sets `(2 WONDERING, 0x24 SUBSTATE-WONDERING-WASP-IN-ARMOUR)`, and turns sight off (`FUN_00486f30(0)`).
  - While in `0x24` (`0x410996..0x4109b2`), all AI events except `0x0f` (`LOSE-CONSCIOUSNESS`) and `0x1b` (`EVENT-WASP-AWAY`) are dropped.
  - When element `0x89` finishes (`0x4a5774` → `FUN_0048d790` `0x48d8bd..0x48d8db`), `[+0x4f4]` is cleared and `0x1b` (`EVENT-WASP-AWAY`) is posted. Soldier AI `FUN_0042c9c0` (`0x42d8cd..0x42d92b`) checks substate `0x24`, calls `FUN_00486f70` (`0x486f70..0x486f9a`: mode `[+0x65c] = 8`, cur range `WORD [+0x6c2] = 5`, target range `WORD [+0x6c0] = [DAT_006c0a88 + 0x4cc0]`, regrowing `+8/tick` in `FUN_00486fa0` case 8 `0x487192..0x4871bb` until reaching target and returning to mode 1), and enters `(2 WONDERING, 0x1e WONDERING-LOOKING-1)` with a 30-tick (`0x1e`) timer (`0x416710(30)`).
  - Engine: sting sets `(WONDERING, sub::WASP_IN_ARMOUR 0x24)` under combat lock (blind in `visibility` and F1 overlay, ignores `st.hits`); when `ids::STUNG` finishes (`recover_at` expiry), `Ai::on_wasp_away` enters `(WONDERING, WONDERING_LOOKING_1, tick + 30)` → `WONDERING_LOOKING_2..3` → `resume` and starts view mode 8 (`WASP_REGROW_START = 5`, `WASP_REGROW_STEP = 8` per tick in `Ai::step`, packed in `Npc::idle_ticks` bits `8..=23` to preserve save format; read by `Ai::view` and F1 overlay) **[C]**.
- **Mid-crossing path planning (`Mover::plan_from`)** in `ai/mod.rs::plan`: plans from `m.plan_from()` (and landing layer `t.end().layer`) so patrol/chase/item re-paths while crossing a door, stairs, or ladder finish the crossing cleanly instead of warping back.

## Strike selection

- **Weighted melee strike chooser (`FUN_00485240`, `FUN_00485590`, `FUN_00482240`, `0x4a1cc0`)** **[C]**:
  - `Ai::pick_strike` gates and scores slots as follows.
    - Skill gate `STRIKE_MIN_SKILL` (`0x6779b0`: `[0, 40, 95, 20, 20, 70, 70, 80, 80]`) against soldier
      profile `+0x3e` (`vfunc +0x124` = `0x4a1cc0`, read from `profile.cpf` section 4 `FUN_0056a7d0` `0x56aa29`).
    - Drunk gate `STRIKE_MAX_DRUNK` (`0x6779bc`: `[80, 50, 0, 20, 20, 0, 0, 80, 80]`); drunk guards bypass
      skill/multi-target caps on sweeps 7/8 and add `+500` (`0x1f4` at `0x4854c1`).
    - Multi-target sweeps `5..=8` require `enemies_hit > 1` (`0x4854d0..0x4854d8`) unless drunk or target is
      crouched (`knock_flat` fallback).
    - Expected score (`FUN_00482240` / `FUN_00485590`): `dmg.min(target_hp) * (100 - parry) / 100 + ko * (100 - ko_resist) / 100 + 30` per hit enemy, minus `3.0 * fatigue[slot]` (`0x677480` at `0x4854b2`; per-NPC `strike_fatigue` decays `-10` per call, `+50` when chosen at `0x485511`).
- **Struck by somebody else in a fight** (`EVENT-GOTHIT`, `0x42eacb`) **[bin]**: the striker only joins his
  opponents; he changes over at a decision (**Relief** above). Outside a fight he goes for the striker (`FUN_00432f80`).

## Body searches and melee turns

- **First body sighting call (`EVENT-SEESBODY` `0x4345c1..0x4345d8` → `FUN_00439cb0(body_pos, 100)` → `CALL-LOOKTHERE` `0x27` → `FUN_00439e70`)** **[C]**:
  - When a guard first crosses `METER_VIEW` on a body, `0x4345c1` (`push 0x64`) calls `FUN_00439cb0(body_pos, 100)`.
  - `FUN_00439cb0` iterates over same-side soldiers within 100 px of the caller whose state is `DEFAULT`, `WONDERING`, or `SEEKING` in substates `0x52`/`0x53` (`SEEKING_JUST_WATCHING*`), delivering `CALL-LOOKTHERE` (`0x27`).
  - `FUN_00439e70` halts each nearby guard, faces `body_pos`, stores it at `+0xd0`, and sets `(WONDERING, WONDERING_WATCHING 0x1d)` for `100` ticks (`0x439f48`: `push 0x64`).
  - Wired in `Ai::perceive_bodies` → `Ai::call_look_there(scene, i, bp, BODY_SIGHT_CALL_RADIUS, tick)`.
- **Post-body search (`0x427754` / `0x427840` / `0x42753e` → `0x43ccc0` → `FUN_0043a220(pos, radius, flags, preferred_dir)`)** **[C]**:
  - `0x29a` (**666**) pushed at `0x42776f`/`0x42753e`/`0x43cd27`/`0x43d04d` is actually the 4th argument `preferred_dir = 666` sentinel ("no preferred direction / full 360° search", tested at `0x43a634` and `0x43ad3b`), matching Spellbound's `666` sentinel convention (`GetPosture`, `SetMinimapDisplay`) **[C]**.
  - `FUN_0043a220` queues level `RHSeekPoint`s (`0x6c06f4`) within radius `300` (`0x12c`, or `400`/`200` in `0x43d04d`/`0x43d06c`) plus a 4-direction fallback seekpoint at `pos` (`0x521d50`), and `FUN_0043d530` walks between them pausing `20` ticks (`0x14` at `0x427caf`) in `SEEKPOINT_WATCHING` + side-looks per direction **[C]**.

- **Melee turn-taking `+0x28a` (`FUN_0047ebc0`, `FUN_0047ea20`, `FUN_0047dc00`, `FUN_0047f420`, `FUN_00481d93`)** **[C]**:
  - `FUN_0047ebc0` (called at `0x47ceda` and `0x47d2da` on opponent-list changes) computes `my_skill = vfunc +0x124` (PC `0x48f9b0` = section 3 `+0x38`; soldier `0x4a1cc0` = difficulty-scaled section 4 `+0x3e`, `0x438710`: `×0.5` Easy / `×1.0` Normal / `×2.0` Hard capped at 100) vs `opp_skill_sum = FUN_0047ea20` (sum of `vfunc +0x124` over active melee opponents): `50` when equal (`0x47ebdc`), else `(my_skill * 100) / (my_skill + opp_skill_sum)` (`0x47ec04`).
  - `FUN_0047dc00` (`0x47de78..0x47deac`) hands the turn over when `rand() % 100 <= +0x28a` or `FUN_0047f420` (`dist > my_reach[2] && dist <= opp_reach[2]`). There is no fixed 60-tick timeout in `Game.exe`; turn ownership returns when the opponent hands it back (`0x47de9d` / `0x4765d6`), becomes exhausted (`0x481d93`), or drops out of combat (`0x47d4c0`).
  - The turns gate only the harmless low-strike loop of `FUN_0047dc00`; the damaging strikes of the 20-tick decision do not wait for them **[bin]**. So the better man passes his turn more often. Engine: `sword::turn_handover_chance`, exhaustion, reach (`FUN_0047f420`); the loop is `actions/stance.rs`.
  - Note: `FUN_0047df57` (`type & 0xf == 0xc`) is actually a **PC** check (unselected PCs not in `DAT_006c0a88+0x49f8` call `FUN_00485240(0)`), whereas soldiers (`type & 0x1f == 0x14`) use `FUN_0043db20` / `FUN_00442190` for special strikes **[C]**.

## `RHSeekPoint` searches, `EVENT-ADVERSARY-WEAK`, difficulty

- **Seek points (`HIRN/HOLE`)** **[C]**:
  - Each 10-byte record is `s16 x, s16 y, s16 area, u16 layer, u16 dir` (`FUN_005223f0`). `FUN_00522070` merges
    records within 10 px into one `RHSeekPoint`, whose list holds the deduplicated look directions (`dir & 15`).
  - Runtime fields: `+0x14` busy-until mission tick, `+0x38` availability %, `+0x39` taken by a searcher.
  - H01_Lin_VL has 95 records, which merge into 42 points **[obs: test]**.
  - Engine: `Mission::seek_points` → `ai::build_seek_points` → `Ai::seek_points` (`SeekPoint`).
- **Availability** **[C]**:
  - `FUN_005222e0`: 100 once `busy <= now`, else `100 + (now − busy) × 100 / 10000`, and 0 below −10000.
  - `FUN_00522330(0x32)` runs on each visit. It sets `busy = min(max(busy, now) + 5000, now + 10000)`.
  - `+0x4a94` is the mission tick counter, so one visit halves the chance and it recovers over 200 s.
- **`FUN_0043a220(pos, radius, flags, preferred_dir)`** **[C unless tagged]**:
  - The body search (`0x43ccc0`) passes `flags 0x21` or `0x29`, `radius 300` (150 with an actor flag `0x10`),
    and `preferred_dir 666`. 666 means "no preferred direction" and is not a duration.
  - **Candidates.** Every seek point with score `dx² + dy² + 100·|Δlayer|` below `1e6` is sorted nearest first.
  - **Target count.** `count = 1 + #(score < radius²)`.
    - Every other soldier within 500 px with AI `+0x658 > 0` (`SetState` `0x4351be..0x435309`, `0x413640..0x413795`: `WONDERING` except `UNDER_NET 0x3a`, `SEEKING`, `ATTACKING`, `MENACING`, `FLEEING`) multiplies the count by 1.2 (`0x43a8af`) **[bin]**. Engine uses `Ai::alert_level(n) > 0` **[bin]**.
  - **Picking.** Points are popped nearest first while the running total is below the target.
    - A point is picked when `rand % 100 < availability`. It goes into a random slot of the pick list, and the
      total grows by `availability / 100`.
    - Flag 8 makes the target `FUN_00416800(0, floor(target × 0.1), target)` (`lo + 50·(hi − lo)/100` in
      release builds, since `FUN_00416740`'s 6 globals are only ever zeroed and it returns `50`), after
      calling `0x486f50(0x14, 1)` (a release-build no-op `ret 8`, not a bark). Flag 8 is passed by `0x43ccc0`
      when `profile +0x58 == 0`, `FUN_00438cb0(10, 0)` (`profile +0x36 >= 50`), and no chief (`[ai+0x90] == 0`),
      and cleared in `FUN_0043a220` if the nearest candidate has availability `< 90` (`0x43a807`) or a nearby
      alerted searcher within 500 px (`0x49..=0x51`) already holds flag 8 (`0x43a957`) **[C]**.
  - **Route order (`0x43d0c0`, cheapest insertion from `pos`).**
    - Appending costs `|last→new| + 100·(new.layer − last.layer)`.
    - Inserting before `j` costs `|prev→new| + |new→j| − |prev→j|`, plus 200 for each layer change.
    - A strictly smaller cost wins, so appending wins ties.
  - **4-way look.** Flag bit 0 (or an empty route) always appends the look at `pos` (`FUN_00521d50`). Its
    directions are picked by `rand & 3` from `{0,3,7,11}`, `{2,5,10,14}`, `{2,7,13}` or `{4,10,15}`.
  - **`preferred_dir ≠ 666`** picks a same-layer point in that direction sector, plus a directional look at
    `pos` when flag 2 is set. Engine (`Ai::start_seek_search_dir`, see “Officer reports”)
    **[C]**.
- **Walking the route** **[C unless tagged]**:
  - `FUN_0043d530` pops the next stop and frees the previous point's `+0x39`.
  - It skips a stop that another searcher holds, or that fails `rand % 100 < availability`. Otherwise it visits
    the stop, sets `+0x39`, and goes there in `(3, 0x49)`, running unless flag 4 is set.
  - At the stop (`0x427c61`), each direction gets `(3, 0x4a SEEKPOINT_WATCHING)` facing it for 20 ticks, then
    `(3, 0x4b)`, a random side glance.
    - `0x427cc0` calls `FUN_0043d890(2 | 3)` (elements `0x87`/`0x88` → soldier accept `0x4a2590` anims
      `205`/`204` alert or `203`/`202` calm) and `0x427cf6` ends `(3, 0x4b)` on event `5` (`DONE` = animation
      finish) **[C]**. Engine: `Scene::npc_side_glance` queues the animation pair and exits when it finishes
      (20-tick fallback only if an `.rhs` lacks `202..=205`).
  - An empty route ends the search: `vfunc 0(0)`, then bark `0x2d` (`FUN_00418c40(0x2d, 0)` = global remark 45
    `SD_RETURN_POST`, priority Low) when `(flags & 0x18) == 0` (`0x43d6ca..0x43d6ee`) **[C]**. Engine:
    `AiEvent::SearchNothingFound` → `audio::triggers` (`npc_sit::SD_RETURN_POST`).
  - A spot without a way to it is skipped: COULDNT-REACHPOINT in 0x49 → `FUN_0043d530` (`0x42cdc8`) **[bin]**.
  - Engine: aborting a search, disabling a searcher (dead, KO, tied, carried, hidden), or script-locking it into
      `SCRIPT_DRIVEN` frees the held `RHSeekPoint` reservation (`Ai::release_seek_sprite`).
- **Engine** **[impl]**:
  - `Ai::start_seek_search` / `advance_seek` / `begin_seek_look` replace the old
    `SEEKPOINT_WATCHING → WONDERING_LOOKING_1..3` loop. They are used by the body search, the lost-target search,
    the noise and `CALL-LOOKTHERE` follow-ups, and arrival at a `SEEKPOINT` goal.
  - The route (`SeekStep`), the per-point `busy` / `taken` state and the related AI fields
    (`invisible`, `turn_wait`) are saved.
  - These saves fixed the rhsmoke mismatches:
    - Emb02 / H04: a soldier in `3/73` reloaded as `1/9` because the body-search state was dropped.
    - H07: a civilian's meter diverged after the reload because unsaved AI state changed later ticks.
  - The rhsmoke run of 2026-12-06 is clean: 78 runs (seeds 1 and 2), 0 mismatches **[obs]**.
- **`EVENT-ADVERSARY-WEAK` (`0x38`)** **[C]**:
  - `FUN_00481d40` posts it to the opponents when a fighter starts panting at fatigue 100.
  - `FUN_0042c9c0` (`0x42df51`) handles it in the swordfight substates by calling `FUN_0043db20(1)`, which
    attacks at once.
  - Engine: `Stimuli::exhausted` (kept until the AI reads it, because an NPC can exhaust inside the AI step).
    - Every non-script-locked guard or friendly NPC targeting the fighter in `SWORDFIGHT` / `RUNNING_TO_ENEMY`
      drops its turn wait and may strike now. In `Game.exe` (`0x46d710`, `0x48aa91`, `0x410957`) **[bin]**, standing hit reactions do not set the `+0x174` pause lock (so `0x38` arrives immediately), while knockdown posture `9` queues it in `+0x178` until get-up finishes.
    - It emits `AiEvent::AdversaryWeak`. `audio::triggers` turns that into the attack bark (`0x09` / `0x70`).
- **Difficulty (`FUN_00438710(base, easy, hard, cap)`)** **[C]**:
  - Only enemy soldiers are scaled (`vfunc +0x130 == 1`). The campaign difficulty is `FUN_0055dbb0() +0x1c`.
  - Easy only: an idle hero (health 1..99, no opponents) regains 1 health every 100 ticks (`0x493789`) **[bin]** (`EASY_HEAL_TICKS`), and a net
    that would crumple is announced (`actions.md`). All 13 places that read the setting were checked against the engine.
    - Easy (0): `base × easy`.
    - Normal (1): `base`.
    - Hard (2): `min(base × hard, cap)`.
  - Callers:
    | Function | Stat | Section 4 field | easy / hard / cap |
    |---|---|---|---|
    | `0x4a1cc0` (`vfunc +0x124`) | melee skill | `+0x3e` | 0.5 / 2.0 / 100 |
    | `0x4a5ba0` (`vfunc +0x128`) | ranged skill (then × `(1 − 0.01·drunk)`) | `+0x3c` | 0.5 / 2.0 / 100 |
    | `0x438600` | "intel", gates beggar inspection in `FUN_0043a220` (`>= 30`) and bush checks (`0x438821`) | `+0x32` | 0.5 / 2.0 / 100 |
    | `0x4a1d00` / `0x435ec6` | health, skipped for armoured actors (`vfunc +0xf8`) | `+0x30` | 0.5 / 1.5 / 10000 |
  - The bow aim timer is `(110 − ranged skill) / 2` ticks in `(4, 0xb2)` (`0x42af45`, `0x431d2c`).
  - Engine: `sword::scale_by_difficulty`, `Scene::set_difficulty` (applied once at mission load from
    `Campaign::difficulty` in a campaign or `MenuSettings::difficulty` standalone; save restores keep their
    saved soldier health and difficulty, and closing Options mid-mission does not rescale live soldiers or
    rewrite an active campaign's difficulty), and `Scene::soldier_skill` / `melee_skill` / `ranged_skill` /
    `soldier_intel` / `soldier_max_health`.
- **Intel beggar inspection (`0x438600` in `FUN_0043a220` `0x43a2cf..0x43a391` & `FUN_0043d530` `0x43d593..0x43d6ae`)** **[C]**:
  - Disassembling all 5 callers of `0x438600` (`0x438821`, `0x43a2d1`, `0x440fb5`, `0x440fc8`, `0x48c660`)
    corrects the earlier "intel radio call" assumption: `FUN_0043a220` does **not** radio other soldiers.
  - When `intel >= 30` (`> 0x1d`) and `[esi+0x351] == 0`, `FUN_0043a220` clears the soldier's own seen-list #5
    (`+0x608`, beggars) and registers every actor passing `(type & 7) == 4` and `FUN_00485990` (civilian beggar
    `kind == 4` via `0x470ca0`, or PC in beggar-disguise posture `0x14`) via `FUN_0048c700(this, actor, 5)`.
    `0x48c660` is in `FUN_0048c620`, run when a PC's disguise sets in (end of 246, `0x49aa51`): every soldier with
    `intel >= 30` searching (`0x49..=0x51`) gets him on list 5 at once, at any distance (the list's meter is
    sight-gated). Engine: `Ai::register_new_disguises`.
  - `FUN_0043d530` drains the soldier's queued beggars (`[esi+0x78]`) before the next seek point: walking up in
    `(3, 0x4f SEEKPOINT_APPROACHING_BEGGAR)` then inspecting in `(3, 0x50 SEEKPOINT_IDENTIFYING_BEGGAR_1)`
    (`0x427ed8..0x4280d0`: bark `0x30`, timer `50` ticks for real beggars / `100` for disguised PCs).
  - Engine: `Ai::perceive_beggars`, `Ai::seek_beggars`, `sub::SEEKPOINT_APPROACHING_BEGGAR` /
    `SEEKPOINT_IDENTIFYING_BEGGAR_1`, saved in `.rhsav` v12 alongside `seek_flags`.

## Officer reports, directional searches, bush checks

Engine: `ai/radio.rs`, `ai/ambush.rs`, `Ai::start_seek_search_dir`, `Ai::missing_comrade_search`,
`Ai::start_lost_enemy_search`; saved at the end of the AI section of `.rhsav` v13 (`Ai::serialize_radio`).

### How an alarm reaches other squads **[C unless tagged]**

There is no horn or radio. A soldier **runs to an officer** and reports; the officer gathers the soldiers
around him and sends them searching. Rank is `profile.cpf` section 4 `+0x58` (0 soldier, 1 officer,
2 lone/knight; `Scene::soldier_ai_role`).

- **Who reports** (`RHReconnaissanceReport` at `+0x26c`: point, kind `+0x27c`; kinds 3 missing comrade,
  4 body, 5 look-there, 6 officer's own call; `FUN_004439a0` merges reports by mask):
  - Body search `0x43ccc0`: rank 0 with quick search (`FUN_00438cb0(10)`, intel ≥ 50, no chief) searches
    itself (`0x29`); other rank 0 run to an officer (`FUN_0043c960`), else search (`0x21`); rank 1 calls
    the group around himself (`FUN_0043b1b0(own pos, 0x20)`), else searches; rank 2 searches.
  - Missing comrade `0x43cec0` (end of `0x81`): bark `0x16`, report kind 3 from the guard's own spot;
    rank 0 runs, rank 1 calls the group (`0x40`), else a search around himself, radius 400 (200 with
    profile `+0x5c & 0x10`), flags `0x42`. Engine: SEEKING-CHARLY-WATCHING's DONE → `missing_comrade_search`
    for the man checked.
  - Also `0x43a080` (kind 5) and code 0xc of `FUN_004303e0` (kind 5 from `0x433240`): `Ai::give_way`.
- **`FUN_0043c960` runner**: no run if another rank-0 soldier is already in `0x5b..0x62`, `0x6a..0x6c`,
  `0x79`, `0x7a` and `FUN_0048a130` holds (both awake, `+0x12`, and outside buildings, area bit 13, then a
  distance test, `0x43cb8a..0x43cb9b`). Otherwise the nearest
  officer alive (vfunc `+0x11c`), in DEFAULT, not busy (`+0x660`), cost = straight-line 3D distance (`0x43cb00 → 0x41a0b0`, `Y_STRETCH`) + `100·|Δlayer|` if the officer is in a building (`0x43cb15..0x43cb50`) `< 1400` (`0x43ca4d`) **[bin]**. `(3, 0x79)`, runs to within 70 px, re-path every 50 ticks.
- **Report**: `0x79` within 70 px of an officer in DEFAULT/`0x58`/`0x69`/`0x82` → CALL-ALERT `0x22`
  → officer `(3, 0x7b)`, timer 20, facing the runner; runner `0x7a` → `0x60` (bark `0xf`/`0xd`/`0x10`/`0xe`
  by kind, priority `0x102`, timer 150 or the officer's `0x3b`) → `0x61` (pointing anim `0x3e`) → `0x62`
  (30 ticks) → duty. Officer takes a report of kind ≥ 3 above his own (`FUN_004436e0`): `(3, 0x5a)`,
  timer 30 → `FUN_0043b1b0(point, 0)`; nobody comes → duty.
- **`FUN_0043b1b0` group call**: rank-0 soldiers of the side, alive (`+0x120`), free (`FUN_0044dc80`),
  < 500 px, at most 20, accepting in DEFAULT/WONDERING or SEEKING `0x5f..0x62` (so the reporter joins).
  Each: `(3, 0x6a)` facing the officer, timer 20 → walk to within 70 px `0x6b` → wait `0x6c`. Officer bark
  `0x43`, `(3, 0x64)` timer 20 (house variant `0x65`: see "Searching a house"; flag `0x80` delays via `0x63`).
- **Instructions**: `0x64` drops members out of `0x6a..0x6c`, waits while any is still coming, then
  `0x67` (timer 10) → `0x68` facing the point (bark `0x44`, or `0x45` for kind 3) → on anim end each member
  gets `0x26` and searches `FUN_0043a220(point, 300, 0x10 | 2 if officer–point > 100, 666)`; officer
  `0x69` 30 ticks → duty. Only the **first** member keeps flag 2 (`and 0xfffd` at `0x428e13`) [bin].
  Kind 3 adds `0x40`; when the missing man (`+0x2a4`) has a route (`+0x50c`), every member gets flag 2
  and point `idx` of his `+0x4cc` list (`FUN_0042c730` count `n`, `FUN_0042c830` short x/y/area/layer),
  `idx` starting at 0 and advancing by `step = (n − 1) / (count − 1)` (0 for one member) mod `n`
  (`0x428d1b..0x428e0c`) **[bin]**. `+0x4cc` is the soldier's `RHrail` (loaded via `FUN_00550f60` at `0x436182` / `0x44cb18`) **[bin]**. Engine: `radio::spread_route_targets` reads his `RAIL` via `missing_comrade_route`.
- **Radio barks (WP-3) [bin]**: `0x60` report start `FUN_00418c40(bark, 0x102)` via jump table
  `0x42c64c` on kind: 0/1 → `0x0f`, 2/4 → `0x0d`, 3 → `0x10`, 5 → `0x0e`, > 5 (6) → no bark; timer
  150 (`0x429625`); `0x102` = interrupt `0x02` + `0x100` "post `0x3b` at bark end". `0x61` (event 7 /
  `0x3e`) → bark `0x11` flags 0, then `FUN_004130b0(point)` (`0x42977d`). Officer group call
  `0x43` flags 0 (`0x43bf61`); `0x68` → `0x44` (`0x45` for kind 3) flags 0 (`0x428bcd`). Engine:
  `Ai::radio_barks` → `GameplayAudio` (step 2c); `GameplayAudio::drain_bark_ends` feeds
  `Ai::radio_bark_ended` (`main.rs` sets `Ai::bark_end_feedback`), so with audio `0x60` ends on the
  bark end or 150 ticks like the original; headless runs keep the fixed 30 ticks **[eng]**: no sound, no end of a bark. A bark
  that is refused (mouth closed, cooldown, overlap) posts 0x3b at once (`FUN_004195f0`); one that starts lasts as long as its
  file whether anybody hears it or not (`0x5a8b70`, `0x5a9749..0x5a97ab`) **[bin]**.
- **[bin]**: 0x7a → 0x60 plays the bark (flags 0x102, timer 150) and ends on its end (event 0x3b) or the timer, sending 0x29 to the officer; the officer's 0x61 / 0x68 turn (element 0x1a) and point (element 0x77 = anim **206**, `FUN_0048d1b0`) and act on its DONE; 0x64 (gather) has no time limit. Engine: `Scene::npc_point` (`radio::POINT_ANIM`), ended on the anim; report 30 ticks stands in for the bark when there is no audio **[eng]**;
  a group that does not gather in 400 ticks is instructed anyway; barks: see *Radio barks* above.

### Search variants **[C]**

- **Directional** (`FUN_0043a220` 4th argument ≠ 666): every same-layer seek point with `dx² + dy² < 65432`
  is binned by `((dir_from_vector(point − pos) − pref) + 16) % 15` (the `% 15` is the original's quirk):
  bins 0/1 ahead, 2/14 to the side; the nearest ahead (else to the side) is appended after the regular
  picks. Flag 2 then appends a look from `pos`: with 666 the 4-way look (`FUN_00521d50`, id `0x457`),
  else one look toward `pref` (`FUN_00521c10`).
- **Lost enemy [bin]** A recognized character's sight value falling to zero generates event 1
  (`0x488299`, `0x488331`, `0x4883e7..0x488401`, dispatched at `0x4885e9`). In 0x9b/0xa0
  the soldier ignores loss of his target while all-round sight (`0x48a130`) still passes,
  or when the tracked point is behind him (`0x42ca66..0x42cb86`). Otherwise he gets the
  loss position and facing (`0x485a40`) and refreshes opponents (`0x42cbc8`). Another enemy in sight: nothing
  (`0x42cbd5`). Else a lost hero is searched for at once; from anybody else he turns to the place and goes back to duty
  (`0x42cc75..0x42cd2c`, `FUN_00430300(0)`).
  Substates 0x99 and 0xa3 go straight to the loss-position check at `0x42cba0`.
- **Directional search** (`FUN_0042c9c0`, `FUN_004303e0`): when the enemy is a PC
  (`type & 0xf == 0xc`) and `FUN_00438cb0(2, 0)` passes — base-AI byte `+0x24` ≤ 1, AI `+0x351` clear and AI `+0x338` ≠ 100, all three only ever zeroed by the constructors, so it always passes **[bin]** (`ai::lost_enemy_search_allowed`), bark 4 and
  `FUN_0043a220(last_pos, 300, 0x102, enemy facing +0xd8)`. Engine: `chase` → `start_lost_enemy_search`.
- Flag `0x100` (`FUN_0043afc0`): the search spot jumps through the nearest door (type-1 object within
  300 px, same layer, direction within ±1 of `pref`) to its far side (`ai::house`, below).

### Guards and bushes

- **Bush checks** `FUN_004387e0` **[C]**: intel (`0x438600`) ≥ 31; only in `(3, 0x49)` or `0x4c/0x4d`,
  else the per-bush memory resets. Per bush of the guard's area/layer accepted by `FUN_00608400`: state 0 →
  LOS to the bush eye point (z + 32, `FUN_00413e40`) via `FUN_004eff80(…, 2)`: 2 visible / 1 hidden;
  1 → visible again → `FUN_00438aa0` and 2; 2 → 0 once out of range. `FUN_00438aa0`: side = sign of
  cross(bush − guard, heading); alone → `(3, 0x4e CHECKING-AMBUSH-POINT)` with the look anim (element
  `0x86`, `FUN_0043d890`), on DONE back to `0x49`; several uncovered → `0x4c`/`0x4d`, timer 3.
- **[bin]**: `FUN_00608400` is point-in-AABB; the box (`FUN_005215f0`) is the bush ±(100, 57.358) (100 ground px), and the guard's area and layer must equal the bush's. The look `FUN_0043d890` plays element 0x87 (anim 205 alert / 203 calm) for mode 0 or 0x88 (204 / 202) for mode 1, ending on its DONE. Engine: `ambush::in_bush_box`, `Scene::npc_glance`; a bush with area −1 gets the level's default area `+0x4184` (`FUN_005215f0` `0x521681..0x5216c7`), so only a man off every walk area checks it **[bin]**; none of the 250 shipped bushes has area −1 [data].
- **Hidden hero**: a mission-start pose 134 / 136 is posture 0x15 / 0x16 (`FUN_004a1450`), which
  `FUN_00489680` never sees [bin] (`Scene::ambush_posture`, `notes/actions.md`). The engine's own
  crouch-dive (not in Game.exe) keeps the **[eng]** rule: a hero in pose 134–136 on a `BUSH` spot
  (`Scene::bush_hidden`) has visibility 0, except to a guard fighting him within 60 px or checking that bush
  (`0x4e`) within 120 px. `0x4bcec0` is the wasp, not a flush-out, so the original has no reveal at all; ordinary crouching behind/inside foliage relies on `WOAW_SIGHT` prisms (`25 < z_top <= 45`) vs `TARGET_CROUCHED = 25` (`0x478960`, `0x4f0230`), with `TOUCH2 = 20 px` (`0x4898ee`) bypassing LOS at point-blank range **[bin]**.

### Why a wall guard runs to the bridge outside **[bin]**

- `FUN_0043a220` sorts the search spots by `dx² + dy² + 100·|Δlayer|`. The way there is not looked at, only
  whether there is one. In S02 spot 2 (589, 1574) is 450 px from the gate wall in a straight line and 2340 px on
  foot. It enters the route once the near spots were visited in the last 200 s (15 of 20 second searches, 0 of 20
  first ones).
- `Δlayer` and the "same layer" test of the preferred direction use the layer of the searched place (`param_5`).

### Layer of a search (`FUN_0043a220` param_5) **[bin]**

- Kept at AI `+0x108`; used for `100·|Δlayer|` and for the "same layer" test of direction bins 0 / 1 and 2 / 14.
- Engine: `Ai::place_layer` reads it off the searched place, so the save is unchanged. 2.6 % of the walkable ground lies on
  more than one layer **[data]**; there: the target hero's layer, else that of somebody standing there, else the topmost. Game.exe has the layer in the stored place (`+0xd0..+0xdc`): the same but for that last case.

### Flight (`FUN_004132d0(runs, known, music)`, `ai::flee`) **[bin]**

- **Yes, they run into houses.** Nearest door of type 1 (`FUN_00417ed0`) on the side away from the enemy, else the nearest of all;
  +500 in another area, +300 on another layer; the sheriff's people skip a house with a hero in it. `(6, 0xdd)` on the run,
  inside `(6, 0xde) HIDING` for 500 + rand % 500 ticks (`0x411462`), then back to duty.
- No door, or no way to it: `(6, 0xe0)`, runs + 1 straight runs of 50 + rand % 120 px away from the enemy (`0x411502`). Blocked: the
  nearest search spot (`FUN_004137a0`: +1000 other area, +5000 toward the enemy). After the last run he hides where he is.
- A new sighting starts it again: civilian `0x40d244` fewer than 7 times, soldier `0x42e4f7` fewer than 20; always while hiding.
  Civilians on the heroes' side run only from a hero with melee opponents, at once (`0x40d440`). 8 runs; by script
  (`SetAIState` 5) 7, with the enemy unknown.
- The old engine rule "civilians panic at any sword fight in view" is gone: they look at the hero, not at the guard.
- Engine: counters are packed into `Npc::lost`, the save is unchanged. The runs stay on his own walk area, straight and free (`0x412240` flags 0x15, `FUN_004f9170`) **[bin]**.

### "Has melee opponents" (`+0x264`, count `+0x268`) **[bin]**

- `FUN_0047c600` puts both fighters on each other's list once one has come up to the other sword in hand; `FUN_0047cb00` ends it
  once they are further apart than the reach (sword record `+0x06`) of both, `0x47ca50` at death or knock-out. Fists never make an opponent.
- Engine: `Ai::fights` keeps the pairs (saved since v38, `Ai::update_fights`). One begins when somebody is in `0xa0`
  against him, or he strikes at somebody in front of him (`Scene::hero_sword_opponent`). Game.exe: within `dist[3]` of both, one area or 40 px of height, a free line (`0x47c600`); the difference is only in noise and visibility. Used for the noise type of his steps, for civilians, and for the sword stance factor
  x 1.5 of his visibility. A guard who has to run after him (`0x9f`) still counts while within reach.

## Soldier shields and the phalanx (substates 0xb7–0xbc)

Code: `engine/src/ai/phalanx.rs` (`Ai::try_shield`, `behave_shield`, `lead_phalanx`, `archer_take_cover`), hooks in
`Ai::chase` / `Ai::behave` / `Ai::step` (`prune_phalanx`); the bearer side is `actions/shield.rs`
(`npc_raise_shield` / `npc_lower_shield`). `FUN_00424d50` switches on substate − 4 with the event in `param_1[8]`
(3 REACHPOINT, 5 DONE, 7 TIMER, 0x26 CALL-INSTRUCTION) [bin]. AI object = human `+0x6e8` (so AI `+0x224` =
human `+0x90c`, AI `+0x228` = human `+0x910`) [bin].

- **Raise decision `FUN_00447070(param)`** [bin], callers `0x4424a9`, `0x42efd9` (param 0), `0x434bc8` (param 1),
  the 0xb8 timer (`0x42b323`, param 0). Only from substates 0x98–0x9f, 0xa4–0xa8, 0xbf, 0xf9 (and 0xb8 with
  param 0). Needs the sword profile byte `+0x17` and the shield anim (`FUN_005b5e00` → `+0x156 != -1`). Nearest
  enemy `FUN_0043d780(4)` (no sight filter) must be ≥ 100 px (`10000.0`). Then the visible-human list `+0x50c` /
  `+0x510` (`+0x10 == 1`): the first PC ≥ 150 px (`22500.0`) in posture 4..6 (bow stance) is the target; with none,
  `FUN_00449170() > 0` is required and the nearest enemy is the target. Faces it (`FUN_00487aa0`). If
  `FUN_004477c0` gives a slot: bark 0x35, slot → `+0xd0`, heading → `+0x22c`, neighbours via vfuncs `+0x148` /
  `+0x14c`, (4, 0xbc), run (`FUN_00412240(pt, 1, 1.0)`). Else stop (`FUN_0041a3e0`), element 0x6a toward the
  target (`+0x1a` = target `+0x50 + 0x10`), timer cancel (from 0xb8 or no bow target) or `FUN_00419fd0(3, 0x1e)` (a `!` for 30 ticks)
  + bark 0x34, (4, 0xb7), timer 10.
- **`FUN_00449170`** [bin]: same side (`DAT_006c0a88 + 0x4d0c + side·0x20`), < 500 px (`250000.0`), main `+0x4a8`
  2..4: an archer (`+0x6e8…+600 != 0`, no `+0x910`, no `+0xa38`) counts +1; a shield soldier without archer
  (`+0x90c == 0`), not self, in 0xb7 / 0xb8 / 0xbb / 0xbc counts −1.
- **`FUN_004474e0`** [bin]: nearest same-side shield soldier < 500 px in 0xb7 or 0xbb / 0xbc; a caller without the
  shield (an archer) skips bearers with `+0x90c` set.
- **`FUN_004477c0`** [bin]: none after `+0x22e`. From that bearer walk `vfunc +0x138` (prev, `+0x33c`) to the head
  and `+0x13c` (next, `+0x340`) to the tail. Per end: `FUN_00447da0` (pos + facing, or the 0xbc slot / `+0x22c`),
  unit vector rotated (`FUN_005fc880(0|1, 1.0)`), × 25 (`0x41c80000`), y × `0.57357645`, segment checked with
  `FUN_004f9170` on the caller's walk area. Both ok → the closer to the caller.
- **0xb7 PROTECTING-WITH-SHIELD** (case 0xb3, TIMER) [bin]: posture not 0xc / 0xd and a target → raise again,
  timer 20 (`0x42b5ea`). Neighbours (`+0x33c` / `+0x340`) → (4, 0xbb), face, timer 5. Archer partner (`+0x224`)
  → face the target, timer 30. Target (or `FUN_0043d780(4)`) in posture 4..6: `rand() & 3` → timer 10, else
  (4, 0xb8) + element 0x6b (lower). Otherwise `FUN_00430300(0)` (back to melee, 0x9e).
- **0xb8 ADVANCING-WITH-SHIELD** (case 0xb4) [bin]: DONE → `FUN_00412cf0(target, 0x4b = 75, 1)`, timer 10; TIMER →
  `FUN_00447070(0)`, else `FUN_00430300(1)`.
- **0xb9 BOW-RUNNING-BEHIND-SHIELD-BEARER** (case 0xb5) [bin]: REACHPOINT → `FUN_0042c7d0(target, 0)` (turn to it);
  DONE → timer 5, face; TIMER → `FUN_00430020`, `FUN_004303e0` (re-decide).
- **0xbb PHALANX** (case 0xb7) [bin]: CALL-INSTRUCTION 0x26 → `+0xd0` = `+0x13c..`, `+0x22c` = `+0x14c`, (4, 0xbc),
  run there; an archer partner (`+0x224`) in 0xb0..0xb2 gets CALL-COORDINATE 0x28. TIMER → re-raise if needed;
  `FUN_00447e50()` true → done; else face the target, timer 20; no target → `FUN_00430300(0)`.
- **0xbc RUNNING-TO-PHALANX** (case 0xb8) [bin]: REACHPOINT → turn to `+0x22c` (`FUN_00412f70`); DONE → target from
  a neighbour of type 0x14 (its AI `+0x80`, human `+0x51c`) else `FUN_0043d780(0)`; → (4, 0xbb), element 0x6a,
  face, timer 20; no target → `0x42bec6`: `FUN_004303e0` (a fresh combat decision); he alone leaves, as in the engine **[bin]**.
- **Line logic `FUN_00447e50`** [bin]: an enemy (`FUN_0043d780(0)`) < 100 px → `FUN_00449940(1)`. A member with a
  prev neighbour returns 0 (only the head leads). `FUN_00449310` refreshes the enemy list / target; none →
  `FUN_00430300(0)`. Walk next: every member's target = the head's, any not in 0xbb → 0; one member → 0. Turn =
  dir(middle member → target) vs. the facing: 0 / 1 / 0xf → `FUN_00449810` (a visible enemy outside ±3 dirs) breaks
  the line, `FUN_00449ac0` (an archer behind any member) holds it, else `rand() % 3 == 0` advances 70 px
  (`0x428c0000`), 25 px apart, walk-area checked; 2..8 / 9..0xe → re-form around the middle member facing the
  target (order reversed for 2..8), first walkable placement used, none → break. Members get CALL-INSTRUCTION with
  point `+0x824`, heading `+0x834` (AI `+0x13c` / `+0x14c`).
- **`FUN_00449940(a, b)`** [bin]: recursively along prev (b) and next (a), clears both links, `+0x22e = 1`, then
  `FUN_004303e0` (fresh combat decision).
- **Archer, `FUN_004303e0` code 0xe** [bin]: chosen when `+0x350 == 0`, `FUN_00445510` fails and either the paired
  bearer (`+0x228`, unless `+0x24`) puts the cover point ≥ 25 px away, or (no `+0x278`, `FUN_0044b4e0` fails)
  `FUN_004474e0` finds a bearer. Code 0xe: `FUN_00447490` pairs (archer `+0x228` ↔ bearer `+0x90c`), target = the
  bearer's; `FUN_00447640`: point = bearer anchor − 30 px (`0x41f00000`) along its facing, walk-area checked; within
  `DAT+0x4cc0` of the target → (4, 0xb9), run, bark 0x36; else unpair → code 0xa (shoot).
- Engine: a bearer has the byte `+0x17` of his sword profile (`SwordProfile::extra[1]`, four records **[data]**) and anim 170;
  `FUN_00447070` is asked at each re-path and each decision in the fight (`0x42efd9`, `0x4424a9`); rotation sides of `0x5fc880` as at `0x4478ac`
  (head, 0) and `0x447a11` (tail, 1) **[bin]**. **[eng]**: bow stance read from the hero anim (85 / 93 / 86 / 111 / 114 / 117, not crouched), as heroes
  have no posture field; lowering takes a fixed 10 ticks. The barks 0x34 / 0x35 / 0x36 go out through `Ai::radio_barks`; the 30-tick `!` of `0x447351`
  comes with 0xb7 (`ai::marker`). Saved in the mission save since **v18** (`Phalanx`).

## Perception and ranged combat

Substate handlers are in `FUN_00424d50`, whose case label is the substate − 4; event 3 = REACHPOINT,
5 = DONE, 7 = TIMER.

### Sight reach at night and in fog (`FUN_0048db80`) **[bin]**

- All modes: the reach on the target's plane is `r = sqrt(range² − h²)`, with `h` the eye's height over
  the target's projection obstacle (over z = 0 without one); 0 if the plane is out of range. A target is
  in reach when its 3D distance (y × 1.7434) is ≤ r. The distance score still divides by `+0x6cc`.
- Mode 2 or 4 only: light `f` starts at 0.5. Three probe points lie at `r / 2` from the eye: straight
  ahead (`+0x69c`, y not compressed) and on both cone edges (`+0x6a4`, `+0x6ac`, y × 0.5736), moved
  onto the target's plane. Lamps are the active `DARK` zones (type 0x4000) of the target's layer within
  ±400 px of the middle probe whose 3D centre (`+0x64`, `FUN_0057ef70`: mean of the vertices on their
  area's plane) the eye sees (`FUN_004eff80(…, 2)`). Per lamp and probe: d < 10 → 1, d ≤ 110 →
  `1.05 − 0.005·d`, else 0.5; the best one counts. Reach = `(1 − t)·r + t·400`, `t = 2f − 1`.
- A lamp in the cone increases sight range.

### Noise reactions, from the first look to the end **[bin]**

- Net landing / arrow / purse (types 1, 2, 9) and script noises (0xb, 0xc): `(2, 0x1d)`, TIMER → duty.
  **Nobody walks to the noise**; the purse lures by its coins.
- Reaction time `FUN_00438620(base)` = `floor(base · (100 − intel) · 0.01 · m + 1)`, raw intel `+0x32`,
  `m` = 2 for enemies when the difficulty field is 0 or 2, else 1; merry men on foot in a forest: 3 ticks.
- Footsteps (3, 0xd), cry (7), wriggle (8): `(3, 0xf8)` for T(60) if he was in DEFAULT (main 1); 1 tick for a
  cry or from any other state. TIMER: profile flag `+0x5c & 0x10` ("keeps his post":
  Guard A, the archers, the trainer) → face, `(3, 0x52)` 60 ticks → side glance `(3, 0x53)` → duty.
  Others: face, `(3, 0x47)` 60 ticks → walk `(3, 0x48)` for at most 200 ticks → `FUN_0043a220(own
  place, 0, 6, 666)`: radius 0 visits no seek point, he only looks four ways → duty. An officer (rank 1)
  stays if he has men or the noise is over 100 px away. Already SEEKING (not 0xfc, not an officer):
  `(3, 0x47)` with 1 tick, then the same walk.
- Whistle (10): curiosity (`+0x56`, `FUN_00438cb0(0xd)`) 0 → `(3, 0x52)` as above. Else `(2, 0x42)` T(50)
  → face, `(2, 0x43)` 60 ticks → curiosity < 2 (`FUN_00438cb0(0xe)`): duty; rank 0 / 2: search
  `FUN_0043a220(noise, (curiosity − 2)·400/98, 6, 666)`.
  Data: Soldier A 75..55, Archer 50..30, Guard A and Knights 25..5, Officers 100..80; Soldier B, Guard B,
  Crossbowman, VIPs and merry men 0: whistling does not lure those.
- Apple (`EVENT-APPLE`, `FUN_0042e450` case 0x1c): `(2, 0xed)` for 60 ticks and view mode 8 (`FUN_00486f70`):
  the sight range drops to 5 and grows back by 8 per tick; he does not turn to the thrower.
- Engine: `Ai::hear_noise`, `Ai::behave_noise`. Officers and
  their errands: next section.

### Officers send a man to a noise (`ai::dispatch`) **[bin]**

- **Asking** (`0x443d10`): a rank-0 soldier about to walk to a whistle (`(2, 0x43)`) or a step / cry
  (`(3, 0x47)`) who **sees** an officer of his side that heard the same noise (equal `+0xd0`) turns to him and
  waits 100 ticks in `(1, 0x12)`; not called → back to duty, he does not look himself.
- **Looking for a man** (`0x443af0`): an officer after `(2, 0x43)` or `(3, 0x53)` enters `(3, 0x73)`, turned to
  his first man, else the nearest soldier on duty within 200 px (`0x443e20`), else +5 sixteenths; side glance
  `0x74`, turn `0x75` (30 ticks), … `0x78`, then duty.
- **Call**: the first rank-0 soldier he sees meanwhile (event 0xb in `0x42c9c0`) → `(3, 0x55)`, CALL 0x24,
  accepted in DEFAULT / WONDERING and 0x47, 0x6d, 0x79, 0x7a. Officer `0x56` (bark 0x41); soldier `0x5b` 20
  ticks → `0x5c` walks to 40 px → `0x5d` (bark 0x12); officer `0x57` points at the noise (bark 0x42) → `0x58`.
- **Errand**: search of radius 0 at the noise with flags 0x12; the duty function `0x435530` sends a man with
  flag 0x10 back to his officer (`0x5e`), report `0x5f` (bark 0x13, 100 ticks), officer `0x59`, both → duty. An
  officer who has not seen his man for 100 ticks calls the group (0x43), or searches himself.
- **Speech** **[bin]**: the talks go on at event 0x3b, the end of a bark: 0x5f (`0x428a6a`: 20 ticks more, the officer answers
  with bark 0x40, `0x4285f3`), 0x59 (`0x4285d8`), 0x7e (`0x427280`: only then the group call), the lecture 0x8a / 0xf5
  (`0x42a005`, `0x429f11`). Engine: `Ai::radio_bark_ended`, `Ai::speech`; without audio fixed times. There is no
  "new in view" edge: his list is made anew at each look (`FUN_0041a140`), and he calls the first on it he sees **[bin]**.
- **Bodies** (case 0x69, `0x4272e3`, timer of `(3, 0x6d)`): a rank-0 soldier who sees an unlocked officer of his side
  that has noticed the same body (`0x443c40`: no longer in his list 1) leaves it to him, `(1, 0x12)`, 100 ticks. An
  officer more than 150 px off (`0x677430`) who has men or initiative < 50 (`FUN_00438cb0(0xc)`) looks for a man
  (`0x443af0(2)`), else goes himself; rank 2 always goes himself. The errand is the one above, at the body; it is
  put back on the man's list 1 (`0x42881b`), so he notices and examines it himself. One who has examined it before
  (`+0x230`, a dead or tied body he knelt by; `Ai::examined`, save v39) reports at once (`0x428799`).
- **Coming back** [bin]: a man with an officer (`+0x90`) and flag 0x10 never uses the quick search
  (`0x43ce02`). When he finds a body (`0x43c995`), he runs to an officer in `0x58` to report it like any reporter,
  or goes back (`0x5e`) to one in `0x69`. Members of a group search also come back when their search is over; the
  officer stays in `0x69`, checking every 30 ticks, while one of them is in the substates of table `0x42c610`
  (searching, at a body, reporting), also one searching inside a house, where the engine does not draw him
  [eng: drawing only]. He turns to each who comes; only a worse report during the search for a
  missing comrade makes him call again (`FUN_004436e0(…, 1)`).
- **Reports weighed** [bin]: `+0x718` of the officer is his AI `+0x27c` (0x49c + 0x27c), the kind he deals with
  himself: 0 on duty, 2 a body noticed, 3 missing comrade, 4 body examined, 5 enemy. He takes a report above his own
  kind and at least 3, else listens (`0x59`) and goes back to duty. The reporter points only for kinds 1 / 3 at 0,
  2 / 4 up to 1, 5 up to 4 (table `0x42c664`). Officers in `0x58` / `0x69` take reports too (`0x42d423`).
- **[bin]** A searcher who spots the missing soldier calls out (0x83, bark 0x17). At bark end
  (event 0x3b), he sends the man to the officer (call 0x2a, `0x444ceb..0x444da9`, `0x429ce5`).
  The missing man waits 30 ticks (0x85), walks to 40 px (0x86) and
  checks every 10 ticks (`0x42d68f`, `0x429d60`). Even with no searchers left the officer checks
  this particular soldier (+0x2a4) every 30 ticks in 0x69 while he is in 0x85 or 0x86
  (`0x428f95..0x428fe4`). Call 0x2b → 0x87 / 0x89, arrival → 0x88 / 0x8a, answer and point
  back to route or post (0xf5 / 0x8b, `0x429e4f..0x42a278`). Speech times: see *Speech* above.
- **[bin]** The dispatched soldier remembers his officer's position (+0x174, `0x428883`, `0x429216`).
  He returns there even if the officer has moved on (`0x435625`). Every 20 ticks in 0x5e, if the
  officer is outside 0x58 / 0x69 / 0x82, go to duty within sight *range of that spot* (no ray test).
  On arrival report only in 0x58 / 0x69 (`0x4288e3..0x428a11`). Save v45 keeps the position and
  the missing soldier's identity in the report chain.
- Every noise (`actions::Noise::z`, `Heard::z`, script `MakeNoise`
  via `Scene::height_at`, save v30) now carries its source height `z` and `perception::hear` compares
  against `perception::noise_point3(pos, z) = [pos.0, pos.1 + z, z]`, matching `FUN_0048cca0` /
  `FUN_0048cec0` (`0x48ceec..0x48cf2f`) **[bin]**.

### Searching a house (`ai::house`) **[bin]**

- Flag `0x100` (`0x43afc0`), set when an enemy is lost (`0x102`): the last stop of the directed search moves into
  the nearest house whose type-1 door opens on the spot's area (< 300 px, direction ±1 of `pref`), lets him in and is
  not the building he is in. Doors locked for soldiers (`+0x8d`) keep him out.
- Same building: `0x489680` gives a fixed score 0.5, whatever the target does, except in a doorway. VIEW
  indoors (`0x433060` / `0x42e450` → `0x41b220` → `0x41b5c0`) starts no fight inside: both sides come out by the
  nearest house door open to heroes and soldiers (no such door: nothing happens) and the soldiers attack.
- **[bin]** Civilians inside flee (`0x41b423`). The stagger is on **exit** after an encounter.
  Smaller side first (heroes on ties, `0x41b42c`), delays 10, 20, … ticks. The other side follows
  at `10 × (smaller count + 2 + index)` (`0x41b7b2`, `0x41ba5f`, `0x41bc85..0x41bcc3`).
  Extra men get random opponents. The engine saves the queue in v45 and moves each participant
  to the doorway when due (`0x41b220`, `0x41b5c0`). No corresponding stagger found in the door traversal
  handlers at `0x51abe0` and `0x51b2a0` **[bin: none found]**.
- **[bin]** An officer inside (area flag 0x2000) needs a door at +0x1d0 (`0x43b8a0..0x43b904`).
  With a valid exterior formation, skip bark 0x43, enter 0x65 for 50 ticks (`0x43be64`, `0x43c06f`),
  walk out (0x66), turn and enter 0x64 for one tick (`0x428fee..0x429060`). Men accept 0x64..0x66
  while gathering (`0x42910b`).
  - Try 16 headings at the door, then move the formation out in 30 px steps (`0x43ba21..0x43bc3c`).
    The first row starts 50 px ahead. Add 30 px per row and alternate sides in 50 px steps.
    Start with three columns and widen to avoid a lone last man (`0x443fa0`, `0x44401d..0x4440bc`).
  - Reached by the officer of code 8 (below). **[eng]**: the door he came by is not kept; the engine takes the
    nearest open soldier exit, and checks slots against the exterior walk area.

### The call on sighting an enemy **[bin]**

- `FUN_00433060` `0x4332d5` → `FUN_00439cb0(hero, 100)`: same-side soldiers **within 100 px of the caller**
  in DEFAULT / WONDERING / 0x52 / 0x53 get `CALL-LOOKTHERE` 0x27: `(2, 0x1d)`, facing the hero, 100 ticks.
  `0x439dce..0x439e27` uses a strict radius on raw XYZ feet, without stretching Y.
  `0x439f0b` sets view mode 7, tracking a point. This turns the guard and leaves him
  to identify the hero himself. Patrols can relay the stimulus through a visible chief.

### Combat orders

- **[bin]** The combat decision (`0x430601..0x43079d`, `0x430ead`) can choose case 7
  for a non-archer officer (profile +0x58 = 1) who sees a rank-0 soldier in main 1..4.
  `0x431625` sets the one-shot flag +0x172. `0x431667` calls `0x43c1a0`, the sender
  of CALL-COMBAT-ALERT (0x23). Rank-0 soldiers must themselves have sight of the officer
  (`0x48a130`, range and LOS in any direction) and be within 500 map px (`0x43c32c..0x43c49c`).
- **[bin]** Main states 1..3 take the order (`0x42d56b`). A soldier already fighting keeps
  his opponent. The others receive a point and turn toward it in mode 7
  (`0x43a170`), (3, 0x8c) for T(50), then (3, 0x8d) to run within 50 px and search
  around the point at radius 300 (`0x42a27d..0x42a2b2`). A sighting during this search can
  turn into an attack immediately. No hero ID is broadcast.
- **[bin]** The officer stores the target point at +0xd0 (`0x43c258`) and sums unit vectors
  toward accepting soldiers (`0x43c4b7..0x43c522`). If max(|dx|, |dy|) to the target exceeds
  150 map px (`0x43c6c0`, `0x5fc700`), turn toward that sum in alert idle 150, one sector
  per tick until aligned (element 0x1a, `0x4a37d3..0x4a3855`, `0x55f0f0`), then play
  command 216 once (element 0x8c, `0x4a2b33`, `0x4a4076`). Always point at the original
  target, turning during playback (element 0x77, order 206, `0x43c7c7`, `0x48d226`,
  `0x48d5fc..0x48d634`). **[data]** Officer groups 216 and 206 last 30 and 23 ticks.
- **[bin]** (4, 0xbd) sets 20 at `0x43c81a` but only DONE advances it (`0x42b7a9`).
  (4, 0xbe) starts a fresh 20-tick wait. TIMER refreshes opponents (`0x42b7e2`), then
  resumes combat or searches +0xd0 at radius 300 with flags 2 (`0x42c07b..0x42c0b1`).
- It is code 7 of the decision before a fight (`0x430ead`), taken at the end of the reaction and at every later one **[bin]**. Save v42 stores the turn directions in the action queue.
  Older saves finish their existing deadline. Bit 1 of `idle_ticks` represents +0x172.
  The two receiver IDs were reversed in older saves and can be distinguished by the
  indefinite running timer.

### NLIP archery paths
- Sector class 0x84 (`FUN_0057f360`) [bin]: `+0x5c` point vector, `+0x7c` first shooting point index
  (−1 if none), `+0x7e` last, `+0x80` count; a shooting point at either end of the path logs
  "Archery path with shooting point". The runtime consumer is `FUN_0044b4e0` (called at `0x430e3b`), see “Archers”.

### Archers (`FUN_004303e0`) **[bin]**

- Order: too close → retire (0xb); behind the shield bearer; on a shooting point → shoot (0xa);
  `FUN_0044b4e0` archery path (0x13); look for a bearer (0xe); shoot (0xa) or, with no one in range, watch
  (0x12, `(4, 0xb3)`, 50 ticks, no step towards the enemy).
- **Too close** (`FUN_00445510`, false with a bearer and for merry men on foot in a forest), ground
  distance by the sector of the archer seen from the enemy's heading and the enemy's gait:

  | sector | standing | walking {2, 8, 0xe} | running {3, 9} |
  |---|---|---|---|
  | 0 (straight at him) | 150 | 250 | 300 |
  | 1, 15 | 100 | 150 | 250 |
  | 2, 14 | 100 | 150 | 180 |
  | 3, 4, 12, 13 | 100 | 100 | 100 |
  | 5..11 | 80 | 80 | 80 |

- **Retire** (`FUN_00445210(threat, 250, 50)`): run `250 − d` px, shortened by 10 while above
  `max(50 − d, 10)`, in the directions 0, ±1, ±2, ±3 sixteenths off straight away; first free straight
  segment (`FUN_004f9170`) → `(4, 0xb5)` → `(4, 0xb6)` turn → decide again, as often as needed. No room:
  he shoots anyway. He draws the sword only on `EVENT-ENTER-SWORDFIGHT` (0x17).
- **Shoot**: range `FUN_004500a0` (400 for Archer / Crossbowman, 250 for the merry men's bow), ground
  distance. Bow up `(4, 0xb1)`, aim `(4, 0xb2)` for `(110 − ranged skill) / 2` ticks, danger check, shot
  `(4, 0xb0)`, decide again: so a shot every aim time + shot animation.
- **Archery path** (`FUN_0044b4e0`): first `NLIP` path with fewer archers than shooting points whose
  polygon (and its layer) holds the enemy; none of its points may be "too close". Start at the nearest
  plain point if it lies outside the shooting points' index range, else next to the nearest free shooting
  point; run point to point `(4, 0xc6)`, skipping taken shooting points, final sprint `(4, 0xc7)`, turn
  `(4, 0xc8)`. There he shoots, and waits up to 1000 ticks for an enemy he lost. The point's last field
  (`+0x16`, `ArcheryPoint::u2`) is his facing in sixteenths: in the data it points at the polygon's centre
  within ±2 sixteenths for most shooting points.
- Engine: `ai::archery`, saved since **v25**. The bow goes up once per fight (order 85, 87), stays
  drawn between shots (87, idle 89) and is put away before he walks or draws the sword (88, 86; `0x431cc8`, `0x472a7c`, `0x475970`):
  `Npc::bow_up` since v61. **[eng]**: an archer already on a free shooting point stays (Game.exe joins the path at the plain
  point beside it, `0x44b75a..0x44b786`, and comes back); one who cannot walk his path shoots from where he is.

- **Forest archers leave the map [bin]**: a ranged merry man on foot in a forest level starts with 3 arrows
  (`0x435d2b..0x435d84`). Without any (`0x43210b`), drawn into a swordfight (`0x43e1fb`), or after his last sword opponent
  falls (`0x42cef4`, any merry man on foot), he runs (`FUN_0044d1d0`, `(6, 0xe8)`) to the nearest `HIRN/POW ` point and from
  there straight off the map (`(6, 0xe9)`, target from `FUN_004fc8f0`), where his AI is switched off and he is hidden. Without
  a reachable exit he flees **[eng]**, or he would stand still. `Ai::start_leave_map`, `Ai::has_left_map` in `ai/archery.rs`.
- **Empty quiver [bin]**: a soldier starts with 20 arrows (`0x48646a`, `+0x4ca`). Without any, decision code
  0x14 (`FUN_00433680`) sends him to the nearest open building with a reserve (`FUN_00417ed0(0, 1)`, skipping closed/soldier-locked doors via `door->vfunc0(1, human)` at `0x417fff`, the building he is already in at `0x417fdb`, and for enemy soldiers any building containing a hero at `0x4181b7..0x418324`; +300 for another
  layer, +500 for another area) in `(6, 0xdf)`; enemies in sight do not stop him. `FUN_00417ed0` does **not** check pathability and `FUN_00433680` / `0x42cd9e` → `FUN_0044d0b0` does **not** try a second stocked building when the nearest open reserve is unreachable (on `COULDNT-REACHPOINT`, Game.exe returns to duty via `vfunc 0(2)`; the engine flees cleanly instead of looping **[eng]**). At the door he has 20 again
  (`0x42c06f`) and searches around the enemy's last place (`FUN_0043a220(pos, 300, 2, 666)`). Without a reserve: code 3,
  he flees (`FUN_00413240` / `FUN_004132d0`). Reserve = last byte of a building's `CAVE` record (`0x4c2078`), one record per
  enterable `FARM` entry: H07 34; S01 7, 19, 37; Str03 2, 45, 67 [data].

## Tower guards, archers at the parapet, EVENT-STOP

### Tower guard call (0x2e / 0x2f): never happens **[bin]**

- Sender `FUN_0044a2d0` (posts at `0x44a49b` through `FUN_0044a730`), only from DONE of `(4, 0xc4) TOWER-GUARD-ALERT` in
  `FUN_00424d50`: bark 0x33, then 0x2e (enemy's place, caller) to every able man of his side outdoors within 800 px. The
  nearest officer within 800 px gets 0x2f; with none there, the soldier nearest to the nearest officer gets it.
- Hearers: main states 1..2, the patrol relay first (`FUN_0044d750`), then `FUN_00439f60`: attention 2, the enemy's place is
  noted, `(2, 0x39) WATCHING-TOWER-GUARD` (knights `(3, 0x54)`), turn to the **caller**, 100 ticks.
- `(4, 0xc4)` / `(4, 0xc5)` come from decision codes 0x10 / 0x11 of `FUN_004303e0`, which need the soldier AI byte `+0x350`.
  It is read at `0x42af85`, `0x430bb7`, `0x430e72`, `0x438db7` and **written nowhere**: not by the constructor `0x424540` (it
  sets `+0x351` only), not by the loader `0x4a1e90`, not by a native. The memory is a fresh heap block (`0x6428b5`, no clear), so 0 in practice **(c): allocator contents, not readable from the files**. No guard
  is a tower guard and the engine rightly has no such call.

### Archers bend over the parapet **[bin]**

The "crouch" is a bow stance of its own, posture 0x13, flag AI `+0x285`. All 13 bowman / crossbowman files and `MerryManBow`
have the animations **[data]**.

- When (`FUN_004334b0`): the archer is bent already; or `dz = enemy z - own z < 0` and `dz < -50` or screen distance
  `<= |dz|`. Never level or uphill. Set on seeing an enemy (`FUN_00433060`), on seeing him again in 0xc9 / 0xca / 0xd5, and
  on arrival at a shooting point 50 above the path's polygon (`(4, 0xc8)`, `+0x286`).
- Down: element 0x1f instead of 0x1d: orders 85 draw, 87 stretch, 234 bend; then 236. Shot: 237 always straight
  (`0x47b8a0`), arrow from 40 up and 20 px out (`FUN_004795f0`), then 87 and 234 for the next arrow (`0x472cfb`).
- Up: 235 before a level or raised shot or with the bow put away (element 0x20: 88, 86); 208 when he runs off
  (`FUN_0046e2e0`). The flag is cleared by ENTER-SWORDFIGHT (`0x42e87f`) and when the enemy is too close after a shot (he
  retires, case 0xae of `FUN_00424d50`).
- Enemy lost: on a shooting point `(4, 0xca)` (bent) or `(4, 0xc9)` (below the 50 px) for 1000 ticks (`0x432512`), elsewhere
  `(4, 0xd5) WAIT-ON-BEND-POINT` for 500 (`0x4325be`); then duty, no search (`0x42740c`).
- Sight: view mode 4 (half angle 1.5208, no head turn) and suspicion x200 (`+0x654`, `0x487112`).
- **Engine**: `archery::bends_over`, `Ai::hold_bent`, `Ai::straighten_archers`, `Scene::npc_bend` / `npc_unbend`,
  `actions::Npc::bent` (save v36). The rule is asked at the decision before he aims, not on the sight event, and by the
  enemy's height, not the path's (`+0x286`): the same wherever the wall is 50 px high, as it is at every shooting point.

### Archers out of sight (`FUN_004303e0`, `FUN_00430020`) **[bin]**

- He collects the enemies in range all round him. With none in range he watches (`(4, 0xb3)`) for 50 ticks without
  a step closer. With none in sight he searches from the last place (`FUN_0043a220(last, 300, 0x102)`), running.
  On a shooting path or bent over a parapet he stays. Engine: `Ai::archer_lost_sight`.

### Leaving the parapet (order 208, `FUN_0046e2e0`) **[bin]**

- The walk element itself puts 208 before any *run* (gait 10) from posture 0x13, whatever the reason. A walk (gait 6) has none.
- Engine: `Ai::step_back_from_parapet`, `Scene::npc_leaves_parapet`: his way waits while 208 plays.

## Attention, being shot, how long a search lasts

### Attention: the gate `FUN_00438cb0(0xf)` **[bin]**

- 0xf is only the number of the question ("does this event matter more than what I am doing?").
  `FUN_00438f80`, called for every event (`0x424c58`), puts the event's rank in AI `+0x14`; AI `+0x10` holds the
  rank of what occupies him.

  | rank | event |
  |---|---|
  | 10 | VIEW 0, 8, GOTHIT 0xe, 0x17, 0x19, CALL-COMBAT-ALERT 0x23 |
  | 9 | GET-ARROW 0x20; HEAR of type 0xd (steps of a hero with melee opponents, count `+0x268`, `0x488ad9`) |
  | 8 | calls 0x16, 0x22, 0x24, 0x25, 0x26, 0x2b |
  | 7 / 6 / 4 | 0xc / SEESBODY 9 / 0xb, 0x10, 0x12 |
  | 3 / 2 | LOOKTHERE 0x27 / SEESOBJECT 0xa, every other HEAR |

- The answer is no only in WONDERING or SEEKING (main 2, 3) and for a rank below `+0x10`. In any other state
  everything passes (base rank `+0x12` is always 0, mode byte `+0x24` never above 1).
- `+0x10` becomes: the noise's rank (`0x43384d`), 10 on seeing an enemy (`0x433080`) or being shot (`0x433f9b`), 6 for
  a body (`0x43447a`), 8 for orders and reports (`0x43b388`, `0x43c286`, `0x43cbd4`, `0x42d21d`), 5 for a search, again at
  each stop (`0x43a2bc`, `0x43d54b`), 0 back on duty (`0x4356d4`). Asked for noises (`0x43383a`), views (`0x43306d`),
  bodies (`0x434467`, after noting them), calls (`0x42d209`, `0x42d48e`). LOOKTHERE and objects do not ask.
- So a **searching guard is deaf** to walking and running steps, cries, whistles and net wriggles; only a hero in a
  sword fight gets his ear. A guard who was shot hears nothing until he is back on duty.
- A hero's steps post HEAR only when they *begin* to be heard (`FUN_00488a40`).
- `Ai::attends` (`FUN_00438cb0(0xf)`) gates reactions, including footsteps during searches. `Ai::has_opponents` tests melee involvement. Attention persists in save v33 onward.

### Being shot (`EVENT-GET-ARROW` 0x20)

- `FUN_004a68e0`: nothing for an armoured NPC or an arrow turned aside. A hit queues the damage element 0x28 (`0x473976`:
  damage, cry, then the victim is turned to where the arrow came from, `dir ^ 8`, `0x4739cb..0x4739e4`) and, for an NPC, event
  0x20 (`0x4a69d9`) with the shooter's position **when he shot** (arrow `+0x118`, `0x47c0dc`). **No GOTHIT**: that comes only
  from blows (`0x473665..0x473740`), so the victim does not learn who shot him **[bin]**.
- Soldier, `FUN_00433f90`, main states 0..3 only **[bin]**. He turns to a guess `FUN_004139d0(pos, 0.3, 0)`: a random seek point
  closer to the shooter's place (+100 on another layer) than 0.3 × his own distance to it, else that place.
  - Already SEEKING, no officer: `(3, 0x7c)`, 1 tick, no call.
  - Officer (rank 1): `(3, 0x7e)`, comrades within 200 px look at the shooter's place; 60 ticks → bark 0x1c → at its
    end a group call for that place (`FUN_0043b1b0`), nobody there → duty.
  - Others: `(3, 0x7c)`, the same call, T(100) ticks.
  - 0x7c TIMER (`0x4271b1`): bark 0x1c, `(3, 0x7d)`, he **runs** to the guess, comrades within 100 px of him look there, at
    most 200 ticks. Then (`0x42721f`) `FUN_0043a220(own place, 0, 0xe for rank 0 else 6, 666)`: four looks → duty.
- A near miss is only the arrow's landing noise (type 2, 50 px, `0x4b82c7`): soldiers in DEFAULT look there for 50 ticks. EVENT 8
  (PC-SHOT-AT-ME) has no case. Civilians have no case for 0x20 (`FUN_0040d150`) nor for the landing noise (`FUN_0040d690`):
  they react only to a victim's cry **[bin]**.
- Engine: `Ai::on_shot`, `Ai::shot_guess`, `Ai::behave_shot`, `actions::ArrowHit`, `QueuedEvent::Shot`. Before, an arrow made the
  victim attack the archer at once, however far away. The officer's group call waits for the bark's end, if there is audio.

### How long a search lasts **[bin]**

- There is **no time limit**. See RHSeekPoint for stop counts and chances. The search ends when
  the list is empty (`0x43d6af`) → duty, bark 0x2d.
- `FUN_0043d530` runs to each stop unless flag 4 is set (`!flags >> 2 & 1` → `FUN_00412240`). Noise searches (6) and the one after a
  shot (6 / 0xe) walk; the searches for a lost hero (0x102), a body, a comrade run.
- Arrival (`0x427bb0..0x427c61`): look directions within 1/16 of straight back (`((dir − facing) ^ 8) & 15` ∈ {0, 1, 15}) are dropped, the
  rest shuffled. Each takes 20 ticks and one side glance; none left → next stop.
- A stop he cannot reach, the search spot included, is skipped (`0x42cdc8`). Soldiers on the heroes' side never search.
- Engine: `advance_seek` walked everywhere, looked in every direction, and looked around on the spot for an unreachable
  place. With that fixed the hunt's 96 guards still searching after 4500 ticks became 8, and all finish within 9000.

## Civilians on the sheriff's side (`engine/src/ai/informer.rs`)

### Who **[bin + data]**

- vfunc `+0x130`, civilians `0x470460`: 1 when profile u32 `+0x34` == 0. Classes CVTC (tax collector), CVRM / CVRW (rich man /
  woman) and the civilian profile "Friar Tuck" of H02. Beggars, children and all VIP civilians are on the heroes' side.
- Missions (people): Emb02 1, Emb07 1, Emb08 1, H01 1, H02 6, H03 1, H04 2, H07 11, H09 3, H12 5, S01 5, S02 3, S05 13, Str03 15,
  Tac21 1. None in the others. Tax collectors: Emb02, Emb07, Emb08, H07, S01, S05, Str03.
- Engine: `ProfileEntry::sheriff_civilian` → `Actor::sheriff_civilian` → `Scene::is_sheriff_civilian`.

### What else asks for the side **[bin]**

| Asks | Sheriff's civilian | Friendly civilian |
|---|---|---|
| punch (armed item) | yes | refused, cursor 0x5f |
| plain click on him standing (`0x48be40`, `0x483500`) | nothing | nothing |
| bow, strangle, apple, stone, finishing blow | refused: soldiers only | refused |
| sword strikes | pass him | pass him |
| soldiers' arrows | pass him | pass him |
| heroes' arrows | wound him on Hard only | the same |
| carry, tie, search a downed one | no side test | no side test |
| spared lives, enemy counts | not counted: soldiers only | not counted |
| `GetAttitude` (#128) | 1 | 0 |

- Pickpocketing is the engine's own order and has no side test **[eng]**: kept on request.
- `GetAttitude` is used in Emb02, Emb07, Emb08 and Tac21 of the missions above: the pits take who is not a hero, not a rider and
  has 1. So a tax collector falls in, `ConfiscateMoney` empties his purse and the robbery is won.

### Seeing a hero **[bin]**

- Sight: the soldiers' formula (2 V s / 100 x 20, meter 1000 in main 0..2, at once above). A hero counts once until he was out of
  sight (`FUN_00488b80`, flag `+8`). Disguise, begging and `SetInvisible` hide as from soldiers. Still a grey silhouette: he sees nobody.
- EVENT-VIEW `0x40d440`: hero in a sword fight → flees at once. In a building → "help!" 0x53, flees. Else `(2, 0x3c)` 30 ticks.
- EVENT-SEESBODY `0x40d800`: the same, `(2, 0x3d)` 60 ticks. Kinds 1..5 give a friendly civilian no body at all.
- EVENT-HEAR `0x40d690`: only type 7, a victim's cry. The sheriff's run to a soldier without a place to tell, the friendly ones flee.
  Arrows, blows and steps: no reaction on either side.
- The soldier, `FUN_0040e290`: conscious, AI free, in DEFAULT, nearest (3D, +1000 on another layer, `0x40e3ee`), no distance limit, a way to him. None,
  or a fighting soldier in sight → flees (8 runs).
- `(3, 0x8e)` to within 70 px. Any soldier he sees on the way, or the one he reaches, gets CALL-ALERT 0x22. Refused (busy, script filter) →
  flees. The chosen one busy when he arrives → another one, else back to duty.
- `0x8f` runs up, `0x90` 10 ticks, `0x91` report 0x29 + speech 0x51 + pointing 206, `0x92` 30 ticks. Then he flees from that place, hides
  500..999 ticks and goes back to duty.
- Stopped: EVENT-STOP 100 ticks, then duty (the errand is gone). Knocked out: forgets everything.

### The soldier (`FUN_0042c9c0`, `FUN_00424d50`) **[bin]**

- `(3, 0x93)` turns to him and waits. A hero or a body: `(3, 0x95)` 30 ticks, `(3, 0xfd)` looks there 30 ticks. Then a soldier searches
  300 px around the place or runs to a free officer; an officer calls his men, or looks himself with intelligence ≥ 50; a knight searches.
- Only a cry: `(3, 0x94)` 30 ticks, duty.

### Recognising them **[bin]**

Outline (blue), minimap dot and bow cursor are those of all civilians. The cone colour (`0x48a650`) shows the alarm state, not the side.
Only the cursor of the armed punch differs (0x5e / 0x5f), and their rich clothes.

### Engine

- The errand lives in the report table of `ai::radio`, "already seen" in `Npc::known`: save v37 unchanged. 0xe5 of old saves flees.
- Soldiers inside houses are chosen too **[bin]**; an informer counts 1000 px more for a soldier on another layer (`0x40e3ee`) **[bin]**; the states 0x8e..0x92 count as alarm for the music.

## Event and call ids (`FUN_0041f540`) [bin]

From 0x00 on, `EVENT-` unless it says `CALL-`:

0x00 VIEW, OUTOFVIEW, HEAR, REACHPOINT, COULDNT-REACHPOINT, DONE, IMPOSSIBLE, TIMER, 0x08 PC-SHOT-AT-ME,
SEESBODY, SEESOBJECT, SEES-SOLDIER, SEESFRIENDINTROUBLE, FITAGAIN, GOTHIT, LOSE-CONSCIOUSNESS, 0x10
MISSES-CHARLY, OBJECT-AWAY, SEES-CHARLY, SYNC-CHARLY, AFTER-SCRIPT-GO-ON, RETURN-TO-DUTY, PANIC,
ENTER-SWORDFIGHT, 0x18 QUIT-SWORDFIGHT, SWORDSTRIKE, WASP, WASP-AWAY, APPLE, NET, NET-AWAY, SEES-BEGGAR, 0x20
GET-ARROW, SEES-BRAWL, CALL-ALERT, CALL-COMBAT-ALERT, CALL-HEY, CALL-HINT, CALL-INSTRUCTION, CALL-LOOKTHERE,
0x28 CALL-COORDINATE, CALL-REPORT, CALL-GO-TO-OFFICER, CALL-MR-OFFICER-I-AM-BACK, CALL-CHARLY-IS-BACK,
CALL-PATROL-COORDINATE, CALL-TOWER-GUARD-ALERT, CALL-TOWER-GUARD-CALLS-ME, 0x30 CALL-FINISH-BRAWL,
CALL-YOU-JUST-WAIT, APPLE-CHASE-NEAR, DOOR-COMBAT, GALOPP-LOOP-END, SEES-SHADOW, ARROW-LAUNCHED, STONE, 0x38
ADVERSARY-WEAK, AFTER-COMBAT-INJURY, CALL-CLEAN-UP-AFTER-BRAWL, MYTALK-1, MYTALK-2, MYTALK-3, CALL-YOURTALK-1,
CALL-YOURTALK-2, 0x40 CALL-YOURTALK-3, GOOD-STRIKE, LETHAL-STRIKE, ENEMY-NEAR, MYTALK-0, CALL-YOURTALK-0, STOP

## The decision before a fight (`FUN_004303e0`) **[bin]**

Code: `engine/src/ai/decision.rs`. Taken at the end of the reaction (0x99), after an officer's orders (0xbe), when a shield goes
down or a line breaks (`FUN_00430300` → 0x9f, 10 ticks), by the men who stand aside, and by an archer after each shot.

- **Situation**: enemies in sight plus those his fighting comrades have; comrades = same side, awake, main state 1..4, seen
  all round (`FUN_0048a130`). `+0x200` of an enemy = comrades at him (0x9b..0x9d, 0xa0..0xa2, 0xac, 0xad, 0xec), 1 if he fights
  with nobody of these. `closer` = other fighting comrades nearer to the nearest enemy than he.
- **Heart** (`FUN_00432d30`): `r = 100·A / (100·enemies + 1)`, A = 100 for each comrade and himself plus his worth (profile
  `+0x38`: officers 35..75, knights 50..100, the rest 0). `r >= 100`: `min(50 + (r − 100)/4, 100)`, else `max(0, (r − 20)·5/8)`;
  times health / full health; x 30 for an ordinary soldier who sees an officer. Below `50 − courage/2` (profile `+0x34`:
  guards 40..60, archers 0..20, crossbowmen 30..50, officers 50..70, knights 80..100) he gives way unless `rand % 100 <=
  courage`. Not scaled by the difficulty. So one sound guard fights one hero, but may run from two.
- **Giving way**: an ordinary soldier who faces a hero runs for an officer (`FUN_0043c960`, code 0xc), once in his life
  (`+0x172`), unless a comrade is on his way already; else he flees from the enemy (code 3, 8 runs), a forest merry man
  leaves the map. Bark 0x0b or 0x2e.
- **Orders** (code 7): an officer who sees an ordinary soldier, once (`+0x172`).
- **Too proud** (code 0xf, `FUN_0044a090`): somebody of less worth is in sight, and the enemy is fought already, or he has just
  noticed him, or a lesser man is at him or observes him; not if a free enemy is within `dist[2]`. Under 100 px he steps back
  to 150 (0xc1, 0xc2), over 200 he comes up to 150 (0xc3), else he watches, sword away: 0xbf, 0xc0, 20 ticks each, and decides
  again. One time in 16 he looks to both sides instead, turns back and waits 5 ticks more (`0x42a797..0x42a7c8`, `0x42a848`).
- **Hanging back** (code 5): sheriff's men with nobody of less worth around, when `closer >= (1 + 0.045·courage)·enemies`: he
  walks up for 50 ticks (0xa6), then observes.
- **Observing** (`FUN_00442470`, 0xa7 / 0xa8): he attacks when the enemy looks away from him, has no opponent, his opponent has
  three or more himself, or he is within 30 px, and no comrade is running at that enemy. Else he keeps `200 − courage` px from
  the enemy (or his opponent, if nearer), slack 50; on the ring one time in two a step of 50 px aside, away from the other
  observers (`FUN_00443500`); every 20 ticks. The morale test in there has no effect: the state it sets is overwritten.
- **Going for him** (code 4): the nearest, each comrade at him counting 100 px (`FUN_0043d780(1)`), so men spread out.
- `rhcombat --stats --sight` starts the men at this decision.

## Several men at one enemy **[bin]**

`FUN_00441650`, engine `ai/tactics.rs`: one decision in three when a comrade is within 500 px or he has several opponents. Places
weighed: his own; a ring of 16 at `dist[1]` around every enemy; for guards of the line (profile `+0x3a`) only the place in the
line between or 30 px beside two comrades who look the same way (+500). Dropped: over 200 px off, under 20 px from an enemy or 10
from a comrade, or leaving an enemy nobody else holds. Worth = mean of his nine blows from there against the parry of that side,
+5000 behind the back of an enemy who does not watch him (intelligence over 70), −20 per other enemy in reach, −0.1 per px; three
times that less 2000 for each enemy left alone.

- `rhcombat --stats --seeds 8 --foes K`, H01 / H02 / H12 / S01, Robin's wins before v61 → after: 1 man 95 % → 94 %, 2 men 86 % →
  85 %, 3 men 72 % → 71 %; fight against two 170 → 203 ticks, three 185 → 206 **[obs]**; since the merge `975bdae` 92 / 81 / 69 %, 102 / 206 / 222 ticks, and the
  same with the v65 rules (92 / 80 / 69 %) **[obs]**.
- Parried knock-down blows floor too (22 Dec 2026), H02 alone, 8 seeds, before → after: 1 man 89 → 93 %, 2 men 79 → 78 %, 3 men 75 → 74 %; with
  `--sight` 94 → 97, 87 → 87, 70 → 73 % **[obs]**.

## Mounted knights' charge (`engine/src/ai/charge.rs`) [bin]

`Knight01..03` (`vfunc +0xf4`, `Npc::rider`) charge instead of closing on foot. Substates (names in `ai/names.rs`):
`0xcf APPROACHING-BLINDLY`, `0xd0 APPROACHING`, `0xd1 PASSING`, `0xd2 GETTING-DISTANCE`, `0xd3 RETURNING`.

- **Entry** (`FUN_00432f80` `0x432f9d`, `FUN_00430300`, `0x42e686`, `0x42f692`, state `0xd0` event `0x34`): `FUN_0044b940` tries
  his man (alive, not `0x12`), then each other opponent, with `FUN_0044bc70`. Engine: `Ai::start_charge`, from the end
  of `ATTACKING_REACTIONTIME` and from every decision below.
- **The pass** (`0x44bc70`): ground vector `D = target - me` with `y × 1.7434`. The man must be ahead (`F · D >= 0`) and
  more than 40 px away. The pass point `V` is the tangent point of the 40 px circle around him on the `(D.y, -D.x)` side
  (length `d·cos θ`, `sin θ = 40 / d`), back in screen space. The ride ends at `me + V + 80 · V / |V|`. A straight, free
  line to it (`0x4f9170`) and no comrade standing and awake in the 80 × 65 rectangle at its end (`0x44b870`: living,
  same layer, same side) are required. `|V| < 80` is "close": state `0xd1` and flag `0xc001` (order 290), else `0xd0` and
  `0x4001` (run to the end, re-tested on the way).
- **The charge** (`FUN_00481150`, order 290): on its first tick (`+0x148`) the standing humans of any side with line of
  sight in the box `-20..180` along the facing and `-20..80` to the right (`dir + 4`) are listed (`+0x20c`,
  `FUN_00483070`: no friend or foe test). The movement animation is **156** (one cycle: 31 ticks, 155 px, the run has 32 ticks
  and 160 px). Each tick a listed man inside the quad `(-min(5·frame, 50)..0 along, 0..60 right)` (15 px further ahead on
  the last frame) is struck once by element 0x27 with strike slot 9 (knock-down) and unlisted. At the last frame the
  order becomes 10 (run) for the rest of the path.
- **After** (`0xd2`, `FUN_0044c850`): the straight ride on, 500 px, 10 px shorter until the line is free, headings `dir, dir+1, dir-1`;
  there he turns to the man's point (`0xd3`, `FUN_00412d60`) and `FUN_0044ca90` decides again (no opponent: `0xcf`, walk to the
  point, then `(2, 0x1e)`).
- **Re-test and turn** **[bin]**: the order step posts GALOPP-LOOP-END 0x34 while a `0x4000` ride (`+0x88`) shows the middle
  or last frame of its group (`+0x186 == count / 2 - 1` or `count - 1`, `0x4a371d..0x4a37c9`); in `0xd0` it calls
  `FUN_0044b940` again, no charge → `(4, 0x9b)` and the chase (`0x42ba22..0x42ba54`). At `0xd2`'s REACHPOINT he turns to
  the man's point with `FUN_00412d60` (`0x42badd`), `0xd3`; its DONE calls `FUN_0044ca90` (`0x42bb08`).
- Engine: `Npc::victims` (save version 48); `charge::gallop_mark` re-tests, `Scene::npc_turn` turns him back
  (`ai::tests::knight_charges_past_rides_on_and_turns_back`); `0xcf`
  is not modelled (a chase that loses his man is the ordinary search). `Scene::ride_down` lands the strike whatever the
  reach; the `RIDER_*` states are ignored by `on_enter_swordfight`.

## Bowing and kneeling men, and the stoop at a beggar [bin]

- **Posture 0x18 / 8**: mission start action 270 (bow, posture 0x18, anim 270) or 159 (kneel, posture 8) (`0x414550`). A move order
  in posture 24 queues 269 first (`0x475750`); back at his post (`FUN_00411a00`, `0x412240` flag `0x20`) he turns and plays 268
  (element 0x90) or 158 (element 0x7a), which end in 270 / 159. Engine: `Scene::npc_straighten` (the walk waits for 269,
  as for the parapet step 208), `Scene::npc_take_pose` from `Ai::go_to_post`.
- **Stoop** (elements 0x8a / 0x8b → orders 153 / 154, idle 152): a soldier inspecting a real beggar (`SEEKPOINT-IDENTIFYING-BEGGAR-1`,
  `0x4280f7`) bends down, and stands up when the look is over (`0x42a1f2`); a disguised hero gets element 0x1d instead.
  Engine: `Ai::begin_identify`, `Scene::npc_stoop`.

## Open questions

- Reinforcements go through officers. There are no bells or horns.
- Noises do reach a man during `SLEEPING-AWAKENING`: HEAR passes in main states 0..3 (`0x42e7f5..0x42e826`) **[bin]**.
- Closed (a / b / c):
  - (b) Codes 6, 0x15 and the tactics by `+0x32c`, `+0x338`, `+0x350`, `+0x351`: nothing sets these fields.
  - (c) `+0x350` is never written; the block it lies in is not cleared, so its value is only 0 in practice. Not readable from the files.
  - (c) The false answers of the original's sight cache on a hash collision (`0x4effed`) depend on memory addresses.
- What is left for the AI stands in [open items](open-items.md).

## The way to an enemy (`ai::approach`) **[bin]**

- **Low jump** (`FUN_00484870`, `FUN_00484bb0`): two men on the two sides of a jump whose ends differ by at most 40 in height, on
  neighbouring areas, fight across it, each from his own end line, 15 px apart from a comrade there. The chase goes to that place
  (`0x42f978..0x42fad2`) and the fight has one place per enemy (`0x43ed8f..0x43f0c5`). 173 jump links, all in pairs **[data]**; low ones in
  Croisement, Leicester, Lincoln, Nottingham, York. Engine: `NavMesh::strike_line`. A hero ordered at
  such an enemy walks to his own end too and strikes from there (`0x4a4d70..0x4a4f5e`; `Scene::own_end`). While a QuickAction is planned
  (`FUN_00546050()+0x20`) Game.exe records the ordinary follow instead; the engine's playback walks to the end as well **[eng]**.
- **Ladder** (`0x42f4ca..0x42f588`, `0x42bb88`): an enemy on a ladder or wall: he runs to its foot `(4, 0xf6)` and waits there `(4, 0xf7)`.
- **As far as he can** (`FUN_0044dd70`, `(4, 0xfa)`, `(4, 0xfb)`): no way to the enemy, but the enemy came one: he runs that way up to the first
  link he cannot use, waits 100 ticks, then looks every 30: he keeps watching while he sees the enemy, else he searches 300 px around
  himself. In 0xfb a new sighting starts nothing (VIEW counts in 0x98..0xd5 only). Used by the chase and by the men who hang back.
- **Whom he may attack** (`FUN_0044afa0`): an armoured boss fights only Robin; no soldier goes for an armoured boss. Without anybody
  left he hangs back (`0x4310b6`).
- **On somebody's hands** (`0x42f008`): not the hero up there but the one who holds him is the enemy.
- **Swap** (`0x42f1c8..0x42f4c0`): two men on the run swap enemies if that shortens the two ways together.
- **Neighbours in the battle line** (`+0x33c`, `+0x340`; `FUN_0043f740`, `0x43f8df`): the man beside whom he took a place stays his neighbour as
  long as he fits, also when another is nearer. Set both ways (`0x4a55b0`, `0x4a5610`), cut when a fight begins or ends (`0x42feed`,
  `0x42cf5d`, `0x4350b2`). `Npc::beside`, save v65.

## Soldiers in houses during play **[bin]**

- They get in: in flight (`(6, 0xdd)`, hiding 500..999 ticks) and for the last look of a search. No mission starts with one inside **[data]**.
- **Officer who loses heart** (code 8, `0x431018..0x43103d`, `FUN_00449af0`): against a hero, once (`+0x172`), he runs `(6, 0xe5)` to the house door with
  the least (way + 1000 on another layer) / (ordinary men inside), three men at least. There (`0x42bde6`) he calls the group; it walks out in
  formation. Men in flight do not listen: then he hides with them. Else, and later, he flees. Engine: `Ai::run_for_house_guards`.
- Informers and officers calling a group count men indoors too: Game.exe has no test for it (`0x4a5460`, `0x43b494..0x43b869`).
- **End-of-search bark 0x2d** is withheld while the report kind `+0x27c` > 1 (`0x43d6cc`). Duty clears it (`0x411a7c`), except for a chief on
  the way back to the patrol he left for ale or money (`0x4358ce..0x435924`). `Group::reported`, save v65.
