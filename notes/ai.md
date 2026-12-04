# Guard and civilian AI (round 5, workstream P)

Engine code: `engine/src/ai/` (`rail.rs` patrol data, `perception.rs` sight/LOS/hearing,
`mod.rs` state machine, `overlay.rs` F1 drawing, `tests.rs` real-data tests).
Tags: **[C]** confirmed in Game.exe code, **[D]** checked on the shipped data, **[I]** inferred or
an engine stand-in.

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
- `path2` **[I]**: probably the alert path (native #220 `SwitchToAlertPath`); not used yet.
- Engine stand-ins **[I]**: turns are instant (game turns over several ticks);
  `CheckFor*` = 25-tick pause; LookLeft/Right last 25 ticks; patrol squad commands are ignored;
  NPCs start by walking to the nearest waypoint of their path; an unreachable waypoint is handled
  as reached where the NPC stands (the game posts `EVENT-COULDNT-REACHPOINT` 4).

## Sight

NPC sight state (constructor `FUN_004863f0`, cone update `FUN_00486fa0`) **[C]**:

- `+0x65c` view mode: 0 off, 1 normal, 2 look left (−0.785), 3 look right (+0.785), 4 wide (half
  angle 1.52), 5 fading, 6/7 tracking a target (half angle ×0.7, range ×1.4), 8 range growing +8
  per tick after waking up.
- Half angle 0.5 rad (`+0x674`). Head turn rate π/8 per tick, limited to ±0.8.
- Max range `+0x6c0` = level `+0x4cc0`, set in `FUN_004c1ab0`: **400** for modes 1/8/0x10–0x80,
  **300** for fog (2) and night (4). Effective range `+0x6cc` = cur ×1.4 when tracking, ×1.4 again
  if vfunc `0xf4` (**[I]** rider).
- BORG `u_4c0` flag = drunk wobble of the cone.
- Eye (`FUN_00478c20`): z+45 standing (+60 if vfunc 0xf4), +25 crouched, +5 lying, +85 posture 0x10.

Seeing a human, `FUN_00489680` **[C]**:

1. 0 for the GOLDENEYE cheat, target postures 0x15–0x17 (hidden), view modes 0/5.
2. Distance vector `(dx, dy·1.7434468, dz)` (y un-squashed); must be ≤ range, and the target in
   front (dot ≥ 0) unless d² ≤ 3600.
3. d² < 400 → 1.0 at once.
4. Lighting `FUN_0048db80(eye, …)`: in fog/night the usable range depends on lit zones **[I: details
   open; the engine uses the 300 range only]**.
5. Cone + LOS `FUN_00489eb0`: within 60 px the relative direction must be within ±4 of 16 sectors;
   otherwise two cone-edge half-plane tests; then LOS `FUN_004eff80(eye, target, 2)`.
6. Score `FUN_00489d00`, f = d / range: within 60 px 1; f < 0.3: 1 − f/6; f < 0.7:
   0.95 − 1.75 (f − 0.3); else 0.25 − (f − 0.7)/3, floored at 0.
7. Target posture 10 → ×0.5. Target movement state `+0x144` (set by `FUN_0046bcf0`/`FUN_0046bd10`,
   walk/run toggle `FUN_0046e980`): {2, 8, 0xe} ×3, {3, 9} ×20, {4, 5, 6} ×2, {7, 10, 11} ×1.5, else
   ×1 **[C]**. 2/3 are walk/run (8/9 the same in a second stance) **[I from the toggle]**.
   Engine: idle ×1, walk ×3, run ×20.

- Target point height: z+30 standing **[I]**, z+18 crouched **[inf]** (target vfunc +0x30 not traced).
- Bushes (`Scene::is_in_bush`) **[inf]**: a crouched hero inside a `HIRN/BUSH` spot is hidden beyond 20 px unless already in close melee (`ATTACKING` within 60 px); a standing/walking hero in a bush gets ×0.25 visibility beyond 40 px.

### 3D model and occlusion

- `FUN_0055f290` **[C]**: a character has ground (X, Y) and height Z, drawn at screen (X, Y − Z).
  On a projection area (a WOAW obstacle, given by the character's `sight_area`) whose top plane is
  z = p·x + q·y + r: Z = (p·sx + q·sy + r)/(1 − q), Y = sy + Z. With no area Z = 0.
- WOAW points are (x, y, z_bottom, z_top). LOS `FUN_004f0230`: segment vs prism between bottom and
  top planes, with a 2000-entry cache **[C]**. Engine: `Prism` (least-squares planes) and
  `Prism::blocks`.
- `sight_area` is set on 1,337 characters, all of WOAW obstacles with flag b0 = 1 **[D]**. The engine
  does not keep the BOYZ header field (`formats/actors.rs` drops it). Walk area → prism comes from
  the hero starts (`SCOT c`). Other areas on layers above 0 use the tallest prism whose top face
  covers the area's centre **[I]**.

## Hearing

- Noise registry `FUN_0048cca0` posts `EVENT-HEAR` to civilians and enemy soldiers **[C]**.
  Radius by noise type (`FUN_0048cc20`): 0:300, 1/7:70, 2:50, 4/0xc:500, 5/6/8/9:200, 10/0xb:400,
  0xe:0.
- Hear test `FUN_0048cec0`: strength = radius − distance − deafness (`FUN_0048a830`: temporary
  deafness decaying, plus ambient LOUD sources). Heard if > 0 **[C]**. Engine: deafness 0.
- PC footsteps (noise at PC+0x1d0, radius `FUN_0047ef70`) by action and ground material
  (`sprite+0xfc`; the SCOT/actor "light" field is the material) **[C]**:
  idle 15; walk: material 0/2/7 → 20, 1/3/6 → 40, 4 → 10, 5 → 200; run: 0 → 70, 1/3/6 → 150,
  2/7 → 75, 4 → 50, 5 → 400.
- The engine takes the material from the level TEXT chunk (`u16 n × {u8 material, poly}` **[D]**:
  parses exactly in all tested levels).
- NPCs check every 3 ticks while not in state 4. On the rising edge they get HEAR type 3 (walk) or
  13 (run) **[C]**; crouched sneak-walking scales footstep noise by ×0.5 **[inf]**. Both `DEFAULT` and `WONDERING` guards react with `HEARDSTEPS`, and `SEEKING` guards (non-combat-alert) redirect to fresh footsteps **[inf]**.

## Suspicion meter (`FUN_00487d00`, `FUN_00488f60`, `FUN_004887a0`, `FUN_00488e00`, `FUN_00488b80`)

- 6 stimulus kinds **[C]**:
  - 0 humans (`EVENT-VIEW` 0)
  - 1 bodies (`SEESBODY` 9)
  - 2 objects (0xa)
  - 3 soldiers (0xb)
  - 4 missing guard "charly" (0x12)
  - 5 beggars (0x1f)
- Per tick, `meter[k] += Σ floor(value)`. Without input it decays by 1 every 20 ticks.
- Meter ≥ 1000, or an immediate trigger, fires the event and resets the meter.
- Enemy soldiers trigger kind 0 at once when their state is < 0 or > 2 (seeking/attacking) **[C]**.
- PC seen by an enemy: value = V·2·score/100, recomputed every 2 ticks. V is the PC profile `+0x92`
  in forest or `+0x90` in town **[C]**:

  | PC | forest / town |
  |---|---|
  | Robin | 100 / 80 |
  | LittleJohn | 100 / 100 |
  | Tuck | 50 / 100 |
  | Stuteley | 100 / 100 |
  | Will | 200 / 200 |
  | Marian | 50 / 100 |
  | MerryMen | 100 / 100 |

- Soldier seen: ×16. Non-enemy observers: vis×16 every 16 ticks **[C]**.
- Crossing 100 on a PC fires `EVENT-SEES-SHADOW` (0x35).
- Consequence **[D]**: a hero standing still at mid range (score < 0.5) never raises the meter. A
  walking hero needs about 10–20 s in view and a running one about 2 s.

## Events and states

- Event ids (`FUN_0041f540`) **[C]**:
  - 0 VIEW, 1 OUTOFVIEW, 2 HEAR, 3 REACHPOINT, 4 COULDNT-REACHPOINT, 5 DONE, 6 IMPOSSIBLE, 7 TIMER
  - 8 PC-SHOT-AT-ME, 9 SEESBODY, 0xa SEESOBJECT, 0xb SEES-SOLDIER, 0xc SEESFRIENDINTROUBLE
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
    - `FUN_00439cb0(pos, 100)` **[I]**: the alert call.
  - **Shadow** (`FUN_00433790`): (1, 0x19), look at the position, 10-tick timer.
  - **Hear** (`FUN_00433830`):
    - Noise types 1/2/9 in DEFAULT → (2, 0x1d), look, 50 ticks.
    - Footsteps 3/13 → remark 0x2f, (3, 0xf8), look, 60 ticks.
    - Type 10 → (3, 0x52), 60 ticks.
- Engine chain after these **[I]** (later game substates not traced):
  - 0x98/0x99 → 0x9b runs at the hero and re-paths every 10 ticks.
  - Within 40 px: `AiEvent::ReachedHero` (combat hook) and 0xa0.
  - Hero out of sight 75 ticks → 0x49 to the last seen point → 0x4a + 0x1e/0x20/0x22 looks
    (25 ticks each) → back to the route (GOTOROUTE).
  - HEARDSTEPS → walk to the noise, same search.
  - Detection calls the squad and enemy soldiers within 300 px: (3, 0x8d) for 10 ticks, then 0x8c
    runs to the spot and searches.
  - Civilians: VIEW → (2, 0x3b) admire, facing the hero, for 50 ticks.
  - Allied soldiers and TOTO PCs only patrol.

## Engine integration

- `Scene::ai` (`Ai::attach` in `Scene::load`) gives every OILE/BORG/TOTO sprite a `Mover` (the
  `Sprite::walk` placeholder is dropped). `Scene::step` runs `Ai::step` before the movers.
  `Scene::heroes()` now means `SpriteKind::Hero`.
- Script runtime (`ScriptRuntime::sync_ai`, every tick):
  - It locks an NPC while it is `ai_locked`, `scripted`, moving under a script, absent, dead, KO or
    tied. A locked NPC is SCRIPT-DRIVEN and returns to its route when released.
  - `AiEvent::ReachPoint` runs the waypoint's `ReachPoint(actor)`.
  - Scripted NPC moves now use the pathfinder (`delegate_moves`).
- Hooks in `Ai::events` (cleared each step): `ReachPoint`, `Detected`, `Alert`, `ReachedHero`.
- F1 overlay: cone at the feet, coloured by main state:
  - green: default (civilians blue)
  - yellow: wondering
  - orange: seeking
  - red: attacking

  Also: meter bar (yellow, orange past 100), `main SUBSTATE` label, cyan line to the route target.

## Round 6 (workstream U): post-detection behaviour

- Carriers remain visible hero targets: carrying does not set `hidden` or `hero_down` **[D]**. Guards build suspicion 4× faster against a carrier **[I: multiplier not checked in Game.exe]**. A shipped-data test verifies guards detect, attack, and hit a carrier; being hit drops the body **[I: plausible reaction; not verified against Game.exe]**.
- Full substate and event name tables, read from `FUN_0041c130` / `FUN_0041f540`, are in
  `engine/src/ai/names.rs` **[C]**; `sub::name` falls back to them.
- Main states 5 MENACING and 6 FLEEING **[inf: numbering from the substate groups, not seen in a
  `vfunc+0x10` call]**.
- Engine chain (substate names **[C]**, transitions and timings **[inf]** unless noted):
  - **Stimuli** (`Actions::stimuli`, filled by `noise()` and hits, cleared each action step):
    - a hero hit on a surviving, conscious guard counts as a VIEW (disabled/KO/dead guards do not shout alerts);
    - a sword clash (`radius >= 200`) puts nearby guards (`main < ATTACKING`) into `SEEKING_COMBAT_ALERT_REACTIONTIME` (10 ticks) to reinforce **[inf]**; smaller noises put a `DEFAULT`/`WONDERING` guard in (2, `WONDERING_WATCHING`), then a `SEEKPOINT` walk to the noise (and redirect `SEEKPOINT`/`LOOKING` searches);
    - a civilian who hears a loud noise flees or reports.
  - **Friend in trouble** (`EVENT-SEESFRIENDINTROUBLE`) **[inf]**: a guard spotting an active `ATTACKING` comrade enters `SEEKING_COMBAT_ALERT_REACTIONTIME` toward the fight.
  - **Bodies**: dead / KO / tied NPCs in the cone fill a body meter (100 × sight score every 2 ticks;
    trigger at 1000) → BODY_REACTIONTIME 0x6d → SEEKING_BODY 0x6e (run to the body; if carried away or woken before arrival, search `last_seen`) →
    LOOKING_DEAD_BODY 0x71 (dead) or AWAKENING_SLEEPER 0x72 (KO / tied: kneel 158/159/160, the
    body gets up) → alert call (`AiEvent::Alert`, squad and `CALL_RADIUS` SEEKING_COMBAT_ALERT).
  - **Missing comrade**: a squad member whose sprite is gone or down is noticed
    (LOOKING_FOR_CHARLY 0x13 / 0x14 → DETECTED_CHARLY 0x15) → alert.
  - **Civilians**: they see a hero in a fight or a body (CIVILIAN_ENEMY_REACTIONTIME 0x3c /
    CIVILIAN_BODY_REACTIONTIME 0x3d). Then either RUN_TO_ALERT_SOLDIERS 0xe5 (the nearest guard gets
    SEEKING_COMBAT_ALERT_REACTIONTIME and an `Alert` event) or FLEEING_PANIC 0xe0 away from the hero.
  - **Melee** (RUNNING_TO_ENEMY → SWORDFIGHT 0xa0):
    - the soldier closes to 0.9 × the longest reach of his sword profile (re-pathing every 4 ticks when < 150 px, 8 ticks otherwise, with cross-layer fallback **[inf]**); if the hero steps out of reach, he immediately resumes chasing;
    - he picks a random usable strike, action 67..75;
    - he waits 5..24 ticks between strikes;
    - strikes are resolved by `actions::sword::resolve` (`FUN_0047e7d0` **[C]**).
  - **Ranged** (`rhs` starts with archer / crossbow):
    - 70..400 px: BOW_LOADING 0xb1 / BOW_AIMING 0xb2 / BOW_SHOOTING 0xb0 (85 → 93 + arrow → 86), with a
      40-tick reload;
    - closer than 70: ARCHER_RETIRE 0xb5, which backs off once, then turns to face the target (`BOW_AIMING`) and shoots or engages in melee.
  - **Hero down**: MENACING_PC_IN_COMA 0xd9 for 100 ticks (interrupted immediately if another standing hero is seen), then back to the route.
  - **Search fallback** **[inf]**: a chasing guard arriving at `last_seen` without sight for 12 ticks begins searching immediately (`SEEKPOINT_WATCHING` → `WONDERING_LOOKING_1..3`), instead of waiting the full 75 ticks stationary.
  - **Hit**: GOT_HIT 0xa9 while the hit animation plays.
- Combat lock: an NPC held only by `LockOwner::Combat` is skipped, and its state is kept. Busy NPCs
  (an action queued in `Actions`) skip behaviour.
- **Script feed** (`Ai::script_state`, `ScriptRuntime::sync_ai`): it sets `e.alert` (0 calm,
  1 WONDERING/SEEKING, 2 ATTACKING or above **[inf]**) and `e.ai_state` (main state). Natives 121–126
  read these. Script-locked or disabled NPCs are not overwritten.
- Round-5 values checked:
  - REACTIONTIME 0x98/0x99 and the 20 / 5-tick timers **[C]**;
  - the 40 px "reached hero" distance is replaced by the sword reach **[inf → profile data]**;
  - the 75-tick lost-target and 25-tick look timings, and the 300 px alert radius, stay **[inf]**.

## Open questions

- `FUN_0048db80` lighting range (lit DARK zones at night/fog).
- What `path2` is for exactly; squad patrol commands (0xe–0x10) and `PatrolCoordinate`.
- How `sight_area` is stored for OILE/BORG: it would need the BOYZ header field in `formats/actors.rs`.
- Not traced in the game:
  - how a soldier chooses his strikes and their rhythm;
  - the body meter rate;
  - the noise radii;
  - the archer distances and reload;
  - alarm objects (bells, horns) and reinforcement spawns;
  - whistles and the remaining noise types.
- Whether main states 5 / 6 are MENACING / FLEEING, and how the script `alert` values map.
