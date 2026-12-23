# Script runtime in the engine

The engine supplies natives to [rhvm](../rhvm/README.md). [O] observed.

## Index spaces

### Actors: `GetActor(i)` (#3, `FUN_00571590`) [O]
`GetActor` reads the script actor list `0x6c0f34` (index < its length), then falls through to
`engine+0x497c` (carts, `type & 3 == 2`) for larger indices. Every actor written to `0x6c0f34` goes
through `FUN_004d8460(actor, addToScriptList = 1, addToAll = 1)` → `FUN_00570850` (append; stores the
index at actor+0x8a). The loaders that do this, in load order:

| order | chunk | loader | entity |
|---|---|---|---|
| 1 | `.rhp` FLIM | `FUN_004c3680` | background animation (type 0x1001) |
| 2 | `.rhp` TUPO | `FUN_004c3930(.., 1)` (tag `'POUF' + 0x405fb09` = `'TUPO'`) | patch animation (patch+0x18) |
| 3 | `.rhm` POUF | `FUN_004c3930(.., 0)` | patch animation |
| 4 | `.rhm` BOYZ sub-chunks, file order (MEOW, OILE, TOTO, BORG, BOOM) | `FUN_004c1d20` / `FUN_004e35f0` / `FUN_004c1df0` / `FUN_004c2150` | civilians, PCs, soldiers, targets |
| 5 | `.rhm` ZORG | `FUN_004c2830` | bonus objects |
| 6 | `.rhm` SKRO | `FUN_004c20a0` | scrolls |
| 7 | `.rhm` TING | `FUN_004c1ee0` | carts |
| 8 | one per SCOT start point | `FUN_004c2720` (after loading; the PC on that slot or NULL) | heroes |

SCOT itself (`FUN_004c2200`) does not register actors. Checked on H01 (38 FLIM + 12 TUPO = 50):
scripts use 19–32 with Deactivate (elements), 50/52/53 with LockAI + SetNPCCustomValue (OILE 50–56),
79/92 (BORG 57–94), 99 (BOOM 95–99), 102–110 (ZORG 100–110), 126 with SetProperty arrows (the single
SCOT slot). Exception: Tac03/Tac21 pass targets to #229, also a script error in Game.exe.

### Locations: `GetLocation(i)` (#6, `FUN_005714f0`) [O]
Table `+0x4200` / level `+0x40e4` (reverse lookup #13 `FUN_00579d70` scans `+0x40e4`), filled by the
GULP loader `FUN_004fb8e0`: first the script points (`u16 n` × point object, pushed as obj+0x14),
then the script sectors (`FUN_0057f8c0`, pushed as obj+0xb8). Entry kind at +4: 0 point, 2 sector.
Sectors with fewer than 3 points are rejected with a warning.

### Others [O]
- `GetPatch` (#5, `FUN_00571700`): level `+0x40a4`; `GetGate` (#4, `FUN_005716a0`): level `+0x4084`;
  `GetPath` (#9, `FUN_00571780`): `0x6c0b9c+8` (RAIL). Patches: TUPO then POUF, both
  pushed by `0x4efd10` from `0x4c3930`. Gates: the FARM doors in building order (`0x4ebc80`, `0x57e740`), then the
  ` AZ ` stops (`0x57e156`) **[bin]**; every shipped `GetGate` index is below the FARM count [data].
- `IsPatchActive` (#144) returns the patch's first byte; `ActivatePatch` (#145, `FUN_00570e30`) calls
  `FUN_00550150` and clears `0x6c0fa8+0x48d0`. `FUN_00550150`: an inactive patch switches on
  (`0x5501d1`); an active one switches off only when repeatable (`[patch+1] == 0`, loader
  `0x54f011..0x54f027` stores `flags[0] == 0` there), else the call is ignored (`0x550179`) [O].
  `DeactivatePatch` (#146, `FUN_00570e50` → `FUN_00550220`) always clears `[patch+0]` (`0x550240`) [O].
- `SetActorLocation(a, loc)` (#96, `FUN_005718d0`): `loc == NULL` deactivates the actor (+0x12 = 0)
  and marks it removed (+0x88 = 1); a later non-NULL location re-activates a removed actor. Only
  point locations are accepted (`loc+0x18 == 0`, else "Trying to set the actor location to a zone").
  On removal a character also drops its links (`0x47ca50`) and attached sounds (`0x5c38b0` on the sound manager
  `0x6c10e8`); a PC in the team gets `0x4e3660(0)`; an NPC (`type & 0xf == 4`) whose AI is not locked
  (`AI+0x1c4`, `+0x660`) gets `0x418b80(0)` = `LockAI(a, false)` (#134 calls it at `0x576dcf`), which aborts his
  current order (`0x46bcb0(8)`, unless order `0x7f`). So a removed NPC's walk ends where he was taken off and his AI
  stays locked after a later placement; under `LockAI`, and for PCs, the order goes on unseen: the mover tick only
  skips the anticollision while `+0x12` is clear (`0x5b8af3..0x5b8b03`). `Deactivate` (#113, `0x575640`) only clears
  `+0x12` on an NPC (carts: `0x4af1d0(0)`, PCs: `0x4e3660(0)`, then vfunc `+0x170` and `0x48a970` for slots 0..2), so a deactivated walker walks on
  **[bin]**. Engine: `EngineHost` #96 sets `ai_locked`, drops `moving` and pushes `WorldOp::AbortOrder` (the scene
  mover stops).
- A point location (`0x5719cd..0x571a2d`) works on the mover `[actor+0x50]` alone: `0x464530(mover+4, &loc+4)` sets
  the position, then the layer (`mover+0xde` = loc `+0x20`) and walk area (`mover+0xe0` = loc `+0x24`); if that area
  is a motion area (`area+0x30` bits 0 and 1), `0x57d800` finds the ground face, `0x55fa20` stores it (`mover+0xec/+0xf0`),
  `0x55f290` takes z from its plane and `0x5bd560(0, 1)` the depth `+0x1c4`; otherwise "VERBOTEN SCRIPT : Character not
  lying on motion area" and the native returns 0, the position already moved. The order, its path and the segment
  target are not touched, so a walk goes on from the new spot. The walk step `0x5b86b0` (walk mode 5, from
  `0x464b20`) takes a new segment when the order's path element changes (`mover+0x150 != seg+0x34`): target
  `+0x48`, heading `+0x70` = normalised (target − position) once (`0x55fc20` at `0x5b8953`); each tick the position
  moves `heading × stride` (`0x5b8b9e..0x5b8c42`, or the anticollision step `0x561040`) and the segment ends when
  `(target − position) · heading ≤ +0x7c` (`0x560460`). A placed walker therefore keeps his heading to the projected end
  of the segment, then aims at the next waypoint from wherever he is **[bin]**. Carts keep the same mover at `+0x50`
  (the cart tick `0x4ab600` saves the position `mover+0x24` to `+0x40`, moves its obstacles `0x4af540` and tests `0x560460`), so a
  placed cart rolls on from the new spot to its next RAIL point **[bin]**.
  Engine: #96 keeps `moving` (a sequence's `Wait::Move` still waits for the arrival), sets `pos` and `layer` and pushes
  `WorldOp::Place` (save tag 10). `Scene::relocate` moves the mover with the location's area (`NavMesh::area_of` of
  the GULP index) and layer, drops a door / ladder / jump under way and keeps the rest of his way. With a wall before the next
  corner, or that corner in another area, a new way to the same goal is planned **[eng: Game.exe heads on, through walls if
  need be]**. NPC goals, patrol waypoints and pending pickups are untouched.
  Carts: `Cart::relocate` (parts and riders follow at once); scrolls: `ScrollSystem::place`. Bonuses and targets have
  no mover in the engine and keep their place.

## Timers and victory (`FUN_004c6ef0`, the per-tick mission update) [O]
Mission tick counter `T` (`engine+0x4a94`, one per 40 ms tick, incremented after the checks):
- `T % 25 == 0`: `StartUp.Hourglass(T / 25)` — the parameter is **seconds since mission start**.
- In the same branch, when `(T/25) % 3 == 0` or the flag `engine+0x4a56` is set (native #29
  `SetMissionEndFlag` sets it, so it means "check now"): flag cleared, then
  `r = StartUp.CheckVictoryCondition(T / 25)`; `r == 1` → victory (`FUN_004e3220`, only while
  `+0x4a50 == 0`), `r == 2` → mission end (`FUN_004e3260`: a defeat unless the victory flag
  `+0x4a50` is already set). So the int parameter is also the second count. Attack missions
  (Str01–03) win through `WinBlazon` instead; see `game-flow.md` "Mission end" [bin].
- Scripting is skipped entirely when `0x6c0691 != 1` (scripts disabled).
- Object `Hourglass()` (`FUN_004b9f40`): per object while active (+0x12) and scripted (+0x158), its own
  counter +0x168 reaches 25 → call, reset. The runtime calls it on the global 25-tick boundary.
- Defeat also happens without scripts when no PC is left alive (same function).

## Sequences [O unless marked]
- `BeginSequence` (#30, `FUN_00570f00`): error if one is open; creates the sequence (`0x6c0f78`) and
  sets the level `0x6c0fa4 = 1`.
- `Record*` create an order element with the current level (`FUN_005866a0(level, type, 0)`), e.g.
  RecordTimer type 0xb with its tick count (`FUN_00586ed0(2, ticks)`), RecordDisplayPopupText type 0x10.
  They append via `FUN_0057a020`; **outside a sequence they only report "Script error in %s" and the
  order is dropped** — so Tac17's `RecordSendMessageWithArguments` after `EndSequence` does nothing.
  The runtime drops it too (and logs a diagnostic).
- `EndSequence` (#31, `FUN_00571020`): level reset to 0, the sequence is launched with
  `FUN_0058a3d0(0x6c0560, 0, seq)`; empty sequences are an error. Several sequences can run at once.
- RecordTimer values are ticks (25 = 1 s; shipped values 1–255, most common 25/100/50).
- Playback **[bin]**: `0x58a3d0` appends the sequence to the manager and starts its first level (`0x582560`): all
  steps of a level start together, the next level when the pending count is 0 (`0x582620`). Immediate steps run at
  once (`0x585b70`), the rest are drained once per tick (`0x4c7619` → `0x58ba60`, until empty), so instant levels
  fall through in one tick. Finished sequences leave at `0x58a430`.
  - Step states (`+0x58`, `0x585320`): 0 done, 2 running, 4 suspended, 5 refused, 6 cancelled. 5 and 6 never lower the
    pending count and pass on to every step of a later level: **a cancelled step kills the rest of its sequence**
    (camera, popups, messages, other actors); its own level goes on.
  - An actor takes a step by class (`+0x5c`, `0x46ad00`): moves, turns, anims, player and AI orders are 8 and replace
    each other (state 6); hits 5 suspend a move, which resumes; KO and death cancel; a crossing (0x13) is class 0 and
    is never interrupted, everything queues behind it; `RecordMove` style 2 / 3 (walk / run) is 6 (`0x57430e`) and a player order
    queues behind it: six shipped moves, walking a hero (or H07's actor 282) back from a guarded spot.
    Engine: `Movement::protected`; the order waits in the QuickAction playback (`plan_each`).
  - A dead, knocked out or tied actor ignores steps without ending them (`0x475810`): the sequence stops there.
    `StopActor` (`0x571b30`) and `SetActorLocation(NULL)` cancel (`0x46bcb0`).
    So does `LockAI` (#134 and the sequence step, `0x418b80`). What ends is any order: a walk, a hero's attack or his way
    to a target. Emb08's ambush and Tac21's messenger, who has to stop short of the logs, need it. Engine:
    `WorldOp::AbortOrder`; a move that a sequence has given since goes on [eng].
  - Ends: Timer n ticks (`0x4c7964`), popup when closed, Speak / SpeakPC at once (`0x48da80`, `0x49d400`), moves on
    arrival, TurnTo when the facing is reached at 1/16 per tick (`0x4657fc`, `0x55f0f0`), PlayAnim / PlayAnimFreeze after one
    pass, PlayAnimLoop on a character never (`0x466dd7`: `0x5b8050` mode 1 has no end; later levels wait until an order
    replaces it, then are lost: S02's crying woman, actor 63).
  - Camera: one pending step (`engine+0x45ac`); a new camera step ends it. MoveCameraTo goes `speed` px per tick
    (`0x4cea2a`). ScrollCameraTo starts at 2 px and follows the table `+0x4818` (`0x4bef7c`: even steps 6 → 32, one
    entry per tick). No key skips a cutscene: `engine+0xd1` is only cleared (`0x4bf047`).
  - `SetZoom` (`0x4ce79e..0x4ce8bf`): 0.5, 1 or 2 (`+0x489c`), one level after the other, 8 ticks each (`0x4c9119`); the step
    ends when the zoom is reached. Engine: shown only while the script holds the input, then the player's own zoom comes
    back **[eng]**.
  - `RecordEnterGame` (`0x577650`, `0x4fc8f0`): at record time the actor is put past the map edge, against `dir` from the
    location; the step walks him straight in.
  - `RecordMove` plans at record time (`0x5740b0`) and spreads over one level per leg (`0x582640` raises the level at each
    crossing, `0x57431b` takes the last raise back), so a step recorded with it on the same level starts with the last
    leg. `RecordEnterBuilding` goes the same way (`0x574a25`). Only the crossings are fixed then; the corners of a leg are
    searched while he walks (`0x4c6ef0` → `0x5532a0` → `0x5547c0`). An actor's first `RecordMove` plans from where he stands,
    later ones from the last recorded destination (`0x574690`) **[bin]**. Engine: `Running::held`; the way is planned when the
    move starts. All 2047 scripted walks of the missions take the same crossings either way **[data]**.
  - A `RecordMove` without a way is not recorded (`0x582640` returns 0) **[bin]**. H02's confession: Marian, still in the
    castle hall, gets a walk to the church before a message of the next step puts her there. The engine marched her
    through the walls, then she came in again. Engine: `delegate_moves` drops the walk (`Scene::no_way_to`) unless a
    message is still queued. `RecordEnterBuilding` ends inside, through the nearest building door within 300 px
    (`0x574860`, `Scene::door_inside_near`); it had only hidden the actor, so Robin never came out **[bin]**.
  - Once a second `Hourglass` runs before the queue (`0x4c71af`, `0x4c7619`): a timer it records starts in that tick.
  PlayAnim on a BOOM target completes at once (`0x4bc33f..0x4bc362`: SetAnimation, then vfunc+0xc(0,1)) **[bin]**,
  so EmbTut's chariot crash timers run from the anim start. Sequences recorded by a zone event in
  `update_zones` are launched and ticked in the same tick (pit `EnterZone` → Timer 3 → PlayAnimFreeze 215).
  `InflictPain` (#102, `0x577500`): characters only (`[esi+4] & 3 == 0`); `WorldOp::Pain` → `Scene::on_hit`
  with KO 100 or 0 **[bin]**.
  Everything else is instant. H01 PostInitialize: popup 0 → popup 1 → popup 2 → camera jump to the main PC.
- **A player order** (`ScriptRuntime::player_ordered`, `Player::cancel`) cancels the step the hero is on, and with it
  the later levels of that sequence **[bin]**. A sequence waiting for something else (timer, other actor) goes on, and
  its next step for the hero replaces the order. A script step also ends the actor's own walk (`WorldOp::AbortOrder`).
  - [bin: script] Sherwood’s `ChooseRandomPCInScriptZone` picks idle PCs only (IsActorPC, GetAction == 0, no HasAnyActionSelected). Work routines walk out, animate and return. Deployment sends PCs away without a chosen mission.

- Handing NPCs back to the AI **[eng]**: `UnlockAI` (#135) and `RecordUnlockAI` (#53) clear the engine's
  script hold (`Entity::scripted`, the last anim) as well as `ai_locked`, unless a scripted move is still
  running (`Entity::release_to_ai`). After each tick, `release_idle_npcs` also frees soldiers / civilians that
  are not AI-locked and whose scripted move ended and whose play-once anim finished; looping / frozen anims stay
  held. EmbTut releases soldiers via RecordUnlockAI + SetPatrolPath and merry men 37..39 via messages 3003..3005 from cible_merry_men02.
- Emb09 `ejectage` loops over every actor with `IsCharacterInside` (`FUN_00571de0`, accepts any element) and
  `GetAttitude` on a patch logs an error and returns 0 (`FUN_00575f00`) [O]: the kind diagnostic is faithful.

## Events
- EnterZone / ExitZone (1 param: the actor; context actor = it), for sectors with a script class (bound by name, e.g.
  `ZP06Sud_80000170`) **[bin]**: `0x46c8f0` takes each actor's step of the tick (previous position `+0x40`, set at
  `0x464351`), finds the zone lines it crosses on the actor's layer, and enters (`0x57fcc0`) or leaves (`0x57fdb0`)
  by point in polygon (`0x46cda8`). Who stands inside at load is listed without an event (`0x4fc7a6`).
  `SetActorLocation` (`0x5718d0`) fires nothing. Nothing in it looks at buildings, so the steps over a threshold count:
  S04's stairs come out in the room of Tuck's cage, with the line of `Robin_Libere_Tuck` between door and landing. Jumps
  from door to door indoors do not count [eng]. #97, #204, #205, #230, #231 (`0x57ff00`) need the
  zone's layer, area and outline. Engine: `ScriptRuntime::update_zones`, `EngineHost::in_zone`; the area id `+0xc8`
  is not compared (its numbering is not mapped to the engine's areas) [eng].
- `SendMessage` (#109/#110) and recorded messages are queued and dispatched after the running handler
  (the VM cannot re-enter itself); Game.exe calls `ProcessMessage` synchronously **[deviation]**.
- ProcessMessage on an actor with no script class is dropped with a diagnostic.
- Script classes bind to entities by script name (BOYZ/SKRO/SCOT names), to sectors (GULP names),
  or to RAIL waypoints: classes named `<path>__<wp>___<id>` hold `ReachPoint` and match
  `Waypoint.script`. `ScriptRuntime::reach_point(path, wp, actor)` runs on patrol arrival.
- Scripted movement delegates to scene movers for heroes and NPCs.
  A hero's walk goes to the pathfinder before its first step: H10's hall door turns heroes back mid-door, and a straight first step left the
  walk area and set the zone off for ever.
- `IsActorHS` (`0x579b60`) is dead, tied or knocked out only [bin]. A guard whom a pit takes off the map alive (`ejectage`) never counts, so Tac03
  cannot be won once one of its seven marked men has fallen in. The original has the same flaw; kept.

## Input lock
- `RecordLockUser` (#54, step type 4) / `RecordUnLockUser` (#55, type 5) post UI message 0x1c / 0x1d (`0x4ca45f`,
  `0x4ca4a1`); the dispatcher sets / clears `+0x23` (`0x546ba4`, `0x546bad`). So the player is locked out between these
  two steps, not during every sequence; the selection stays **[bin]**.
- While it is set the pointer stands still (`0x50f9ea`), the mouse does nothing (`0x517900`, `0x5460ee`), and of the keys
  only those tested before `0x517dc6` work: quick save, quick load, Esc and the system keys. Popups and dialogues run
  their own input. The flag is saved (`0x547460`) **[bin]**.
- Engine: `Session::input_locked` gates mouse buttons, wheel, scroll and game keys; Pause and the debug keys work, the
  pointer moves [eng].
- The shipped scripts balance the two steps, but the unlock is often in another sequence: started by a message
  (Emb07, Emb08, Emb09, H07, Tac03), by a guard's waypoint (Emb02, H03) or a zone (Tac21) [data]. S02's will scene
  (`ParchmentWill`) unlocks through message 1006.
- Game.exe has no way out if the unlock never comes. Engine **[eng]**, `Player::mind_lock`: a cancelled sequence that
  held the only pending unlock (order cancelled, actor down) unlocks at once; otherwise the lock ends after 60 s
  (`LOCK_LIMIT`) without a timer, popup, scroll or new level of a sequence that leads to the unlock. The count is saved;
  an older save with a stale lock unlocks on its first tick unless a running sequence still holds the unlock.

## Text ids [bin]
- `DisplayPopupText(n)` / `RecordDisplayPopupText(n)`: `0x53a660` takes text n of the mission's text table
  (`0x4e35a0` `+0x18`) and picture n of `mission+0x20` (`0x53a610`); a bad n only logs "Invalid popup text ID". See
  [text](text-ui.md).
- `AddObjective(text, primary)` (`0x5a2450`): primary list `+4`, else secondary `+0x14`; an id already listed is
  ignored (`0x5a2fa0`). `CompleteObjective(text)` (`0x5a2df0`) sets its done byte; an unknown id is ignored. The text
  comes by id from `mission+0x40` (`0x5a2e80`).

## World objects
Natives that change scene objects queue a `host::WorldOp`; `ScriptRuntime::apply_world_ops` applies
them to `Scene::world` / the AI / the action stimuli at the end of the tick. `sync_from_scene` reads
patch on/off, door state and cart positions back, so the query natives see the scene's state.
- **Patches** (#144–146, #244, #254) → `Scene::set_patch_active` / `set_patch_anim_active` /
  `set_patch_flag_c` (masks, sight obstacles, nav doors). Every patch starts inactive (constructor
  `0x54ec14`) [O]; `flags[0] != 0` only marks it repeatable (`World::patch_repeatable`,
  `PatchState::repeatable`). `Host::set_patch` resolves the `FUN_00550150` toggle itself and queues
  `WorldOp::Patch` with the resulting state. The `0x94` / `0x95` ids passed to `FUN_005b76e0` there
  are `SetAnimation` ids (the patch's 148 / 149 groups), not sounds: no `SoundEvent` is emitted [O].
  Patch *entities* hidden by `Deactivate` stay hidden; otherwise `PatchSystem` draws them.
- **Doors**: `SetDoorActivation(on, gate)` (#191, `FUN_005787f0`) writes door+0xac→+0x34, the trigger sector's active flag (`Scene::set_gate_open` → `Link::trigger_active`). An inactive door is never picked: no door cursor, no door order. Routes ignore it (`notes/world-objects.md` §7) [O]. Gate lock flags `+0x8c..+0x8f` (#182–#189) are initialized from `FARM` (`FUN_0051b2a0`), swapped with `+0x90..+0x93` on patch toggle (`FUN_0051b660`), and pushed into `PatchSystem` / `NavMesh::set_door_flag` (`NavMesh::is_door_open_for_pc` gates PC pathfinding on `enabled && door_active && !door_flags[0]`; clearing `+0x8c..+0x8e` also sets `door_active = true` per `0x579850..0x5798b6`) [O].
- **Targets (`BOOM`)**: `ScriptRuntime::targets_activated` drains `Scene::world.targets.drain_events()` and dispatches `ActivatedByArrow` / `ActivatedBySword` (for `0x0002` levers) / `ActivatedByLever` (for `0x0010` kickables) / `ActivatedByHand` (for `0x0004`/`0x0400`/`0x0008`/`0x0100`) / `ActivatedByStone` / `ActivatedByApple` / `ActivatedByHeal` (`RHElementTarget::HandleEvent`, `0x4bc1d0..0x4bc374`, `0x4bae60`) with the acting hero handle as argument and context [O]. `#247 TransformHandleTargetToTakeTarget` toggles `TargetSystem` flags `^= 0x404`; `#263 LinkTargetToPatch` (`0x57c500`) records linked anim/patch entities.
- **`SetInvisible` (#180, `0x579760` → `BYTE [actor+0x23e]`)**: ONLY hides characters from AI sight cone checks (`0x489021`), **never** hides their rendered sprite [O]. (`H07_Not_MK` calls `SetInvisible(RobinHood, 1)` during the archery contest disguise.)
- **`SetPosture(pc, 100)` (#92, `0x5765ec`)**: sprite posture 0x17, unseen by `FUN_00489680` and no bow shots at soldiers; `Scene::set_script_posture` / `Actions::contest_posture` (see `notes/ai.md`) [O].
- **Property 0 (`GetProperty`/`SetProperty` _, 0, `0x571ff4`/`0x57234f`)**: PC arrow ammo, synced with `Scene::actions.heroes` (used by `H07_Not_MK` `iNumberOfArrowAtTheBeginning`) [O].
- **Properties 2 / 3 (life / concussion)** [bin]: `SetProperty` (`FUN_00572300`) case 2 calls human vfunc `+0xd4(v, 0, 0)`
  (set life), case 3 `+0xdc(v, 0, 1)` (set the KO meter). **[eng]** (Silver Arrow round): the runtime reads both from
  `Scene::actions` (`Npc`/`Hero::health`, `ko_meter`) every tick, and `SetProperty(_, 2 | 3, v)` writes go back through
  `EngineHost::vital_writes` → `sync_money_to_scene` (life set as given [bin]: the setter `FUN_00482150` does nothing for
  the dead, turns a negative life into 0 and kills at 0 (`+0x5c`), with no upper bound: H07 sets the Sheriff to 250,
  above his profile maximum; `script::tests::life_write_is_taken_as_given_and_zero_kills`). Before, both were a script-only map, so `GetProperty(Sheriff, 2)` never dropped.
  A KO write below 30 gets a knocked-out character up, as the `+0xdc` setter `FUN_00471c00` does (meter < 30 → up,
  held at ≥ 30 while tied/carried) [bin]: the engine's KO timer (`npc_ko_timer`) applies that rule on the next tick
  [eng: one tick later than Game.exe] (review R36 L2, test `r36_ko_meter_write_zero_gets_a_knocked_out_npc_up`).
- **`RecordPlayDialog` (#41, `0x572a20`)** [bin]: order 0xc with field `0x12` = dialogue index. The sequence executor
  `FUN_004ca410` case 0xc runs `FUN_0052b100` (unless `+0xd1`): a modal `RHMenu` filled by `FUN_0052b260(menu, idx)`,
  the same `.red` dialogue menu as `ShowDialogBox` (#17, `FUN_0052b070`), then ends the element at once. **[eng]**:
  `Player` pushes the index to `EngineHost::dialog_boxes` (no popup, no wait); the session shows it with the
  dialogue menu and `Session::popup_open` counts queued boxes, so the simulation stops on the tick it is requested.
  Before, it opened hint popup `idx` (the wrong text, no voices): H07 dialogues 0/1/2 never appeared.
- **`ActionChange(new, previous)`** [bin]: `FUN_00464230` (per-character element controller) at `0x4644f4`: when the
  current element's action id (element `+0x24`, `0x11b` = 283 without an element) differs from the last reported one
  (`+0x10c`) and the `+0x100` flag and scripting (`*0x6c0691`) are set, it calls `FUN_00403190(new, previous)`, which
  pushes P0 = new, P1 (P4) = previous and runs the character's class `ActionChange` (context = the character).
  Action ids are `.rhs` anim ids. Confirmed by the scripts: `hidden_pc*` test P0 == 137 (leave bush), Emb02 P4 == 136
  (was inside bush). **[eng]** `ScriptRuntime::action_changes` samples `EngineHost::current_action` (the
  `GetCurrentAction` value) once per tick for entities whose class has `ActionChange` (the check is
  the end of the character's tick `0x471b51` → `0x464230`, so at most one report a tick [bin]; the `+0x100` gate, set
  by `0x456e40`, is modelled as "class has the handler"). Last ids are saved (save v20).
  Review R36 L1: an absent (inactive/removed) entity's last id is cleared, so a re-activated one does not report
  against an action from before it left **[eng]**. A standing character reports 0 (the engine's `GetAction` #101
  value): `GetAction` (`0x578060`) returns element `+0x24`, or `0x11b` without an element. An idle actor gets the idle
  element 0xa1, which reports 0 when upright; `0x11b` only shows between an element's end and the next tick
  (`0x464496`, `0x464630`, `0x4681ac`) **[bin]**.
  Shipped users: H07 Sheriff (duel: flees at life <= 150, msg 6), H07 Robin (first shot 280/281, bush 135, KO 102/107),
  31 `hidden_pc*` / `BeamMe*` classes (Emb/Tac bush exits), H01 archers (previous 141 → msg 2), H10 `OffBEP01`.
- **Carts**: `Record{Start,Stop,Active,Deactivate}MobileElement(i)` (#67/#68/#72/#73) index the cart
  list `engine+0x497c` (`FUN_005783b0`: order types 0x9c..0x9f) [O], not the actor list. The player
  sets the cart entity's `active` (Start/Stop) or `removed` (Deactivate/Activate); the runtime hides the cart's
  sprites while removed and calls `Scene::set_cart_active(active && !removed)` (`0x4af210`, `0x4ab600` **[bin]**,
  see world-objects.md §2). Shipped scripts use Deactivate → Timer → Activate (EmbTut: Timer 174).
  #84 `IsActorCart` = entity kind Cart.
- **Scrolls**: on pickup (`ScrollEvent::Collected`) the runtime calls the scroll class's
  `IsTaken(hero)` (`FUN_004ba4e0`) [O]: state 3 while it runs, sound 0xc0; non-zero return → state 2,
  +0x8c = 0 (taken off the map); zero → the scroll stays and can be taken again; no script → returns 0.
  `ScrollSystem::set_taken` applies it (the static `consumable` guess of `world/scrolls.rs` is only the
  fallback without a runtime). `GetSelfObject` (#192) = the entity of the running class.
  `SetScrollStatus` (#194) → `ScrollSystem::set_status` (anim 190 + status). All 39 missions: 235
  pickups run IsTaken, 181 take the scroll, 61 stay (test `scrolls_run_is_taken`).
  `AttachScrollToNPC(npc, scroll|NULL)` (#233, `FUN_005785f0` → `FUN_0048ec00`): NPC humans only; the
  scroll is hidden and follows the NPC; it drops where the NPC goes down (dead / KO / tied / removed) **[eng]**.
  Game.exe has no drop: NPC `+0x500` is written only by the constructor (`0x486765`), this native (`0x48ec2a`, its
  only caller `0x5785f0`) and the save loader (`0x48b7b3`), so a downed carrier keeps the scroll; the engine drops
  it so that a dead carrier cannot lock it away.

## AI, sound and other natives
- `MakeNoise(loc, 0|1)` (#137, `FUN_00571160`): noise type 0xb / 0xc, radius 400 / 500 (radius table
  `FUN_0048cc20`) [O] → `Scene::actions.stimuli.noises` (heard by guards / civilians next step).
- `StareAtActor` / `StareAtLocation` (#130/#131, `FUN_00575fc0` / `FUN_005760b0`, humans only) do nothing
  **[bin]**: after the argument checks both call `0x486f50`, which is `ret 8`. The engine keeps only the checks (it
  used to halt the NPC and turn him; the three shipped calls, H01, S02 and S03, pass 1 tick). `SwitchToAlertPath` (#220, soldiers,
  `FUN_0044cae0`) → `Ai::switch_to_alert_path`: the BORG alert route `path2`, once and for good, from its nearest
  waypoint **[bin]** ([ai](ai.md#alert-route-path2); `FUN_00550f60` resets the route cursor to waypoint 0, forward,
  and the duty function `FUN_00411a00` then enters at the nearest point, one further when he is within 10 px or the
  next leg points back, `0x411b06..0x411e4a`, `Ai::reentry`).
- `IsActorRider` (#221): soldiers whose vfunc +0xf4 is true; modelled as profile class `SDRD` **[bin + data]**: the vfunc
  is `0x4a5680`, profile `+0x5c` bit 1, which is set on exactly the 7 `SDRD` records of section 4.
- `GetAttitude` (#128, `FUN_00575f00`): humans; 1 iff vfunc +0x130 returns 1: enemy soldiers (BORG not
  `ally`) and civilians with profile `+0x34` == 0 (see [AI](ai.md)) **[bin]**.
- [O] Property 1 (#117/#118, `FUN_00571fb0`) is NPC money +0x4f0 (OILE/BORG wealth). Search and pickpocket transfer it to the purse.

- `ConfiscateMoney` (#229, `FUN_005729a0`) [O]: `(type & 7) != 4` (not a human: Tac03/Tac21 pass BOOM
  targets) → script error, nothing happens; PCs (`& 0xf == 0xc`) keep their money; NPCs' +0x4f0 goes
  to the purse (`FUN_00450b60(1, n)`, campaign money; `EngineHost::purse`) and is zeroed.
- `AddAsSubordinate` (#218) [O]: the thunk 0x406e20 pops 8 bytes and calls `FUN_0057aa70(stack[sp-8],
  stack[sp-4])`, i.e. the first pushed NATIVEPARAM is the first C argument. `FUN_0057aa70` validates
  its *second* argument first (must be a human, not already a chief or subordinate) and appends it to
  the first argument's list +0x79c, so (arg0 = chief, arg1 = subordinate) — the scripts' order is right;
  Both must be NPC humans; self → error.
  The list starts with the mission file's squad; the AI's patrols follow (`ai::patrol`, `notes/ai.md`).
- `GetSpecialItem(i)` (#215, `FUN_0057a950`): first active object (`type & 3 == 3`) whose subtype +0xb0
  is `0x1a + i` (i ≤ 6); the ZORG loader turns kind 12..18 into it (`0x4a7380` → `0x4a7aa9`): the relics
  **[bin]**.
- `PutActorInBuilding` (#156, `0x5781f0`) moves the character into the building's area at its first door's inside point;
  `RemoveActorFromBuilding` (#152, `0x57ec80`) only takes him off its list and makes him visible: his area stays the
  building. `UnlockAI` (`0x418bc0`) ends with event 0x15 = back on duty (`0x424ca4`), so S04's recruits, moved from the
  camp to the first house and unlocked, march out again without end **[bin]**. Engine: `WorldOp::{House, Unlocked}`;
  outdoors an unlocked man simply carries on **[eng]**.
- `GetPCType` (#256, `FUN_0057ba60`): RobinHood/RobinTown 0, LittleJohn 1, Friar Tuck 2, Stuteley 3,
  WillScarlet 4, LadyMarian 5, MerryManA/B/C 6/7/8; non-PC → error, -1 [O].
- `ForbidNPCRemark` (#264): id < 120, per-NPC list consulted by `GameplayAudio::sync_forbidden_remarks`.
  `DeclareAsCombatTrainer` (#214, `FUN_00579160`, soldiers only): `+0x496 = 1` (the human invulnerability byte: shared handlers `0x471e54` skip KO damage, `0x482203` keeps health 100, in the soldier vtable too) and `+0xa39 = 1` (`FUN_0047e1e0`, the sword-stance step towards an opponent, returns at `0x47e263`) **[bin]**. Engine: runtime adds the sprite to `Actions::invulnerable` (`Scene::on_npc_hit` honours it); the AI keeps a trainer in place in `SWORDFIGHT` within twice its reach. Only `sherwood.scb` calls it (actor 21, the camp sparring soldier). The sparring itself (`MakeRandomSwordTraining`, `RecordAction(pc, 5, trainer)`) is in `notes/campaign.md` (`EngineHost::spars`). `TransformHandleTargetToTakeTarget` (#247, toggles target+0x168
  bits 0x404): wired to `TargetSystem::toggle_take_target`. `LinkTargetToPatch` (#263, `0x57c500`): records
  linked anim/patch entities on the target. `HasPCAction` / `HasAnyPCAction` /
  `TestPCActionTable253/255` (#209/#210/#253/#255) test the item of the action (0..=21 → 1..=22, 22 a script error, 23..=29 → the same number, jump tables `0x57a448` ..) in the PC profile's slots
  (`FUN_0049d4f0`: profile `+0x5fc`, 3 dwords at `+0x48`) or skills (`FUN_0049d560`: 4 at `+0x5c`) [bin]
  = `profile.cpf` `slots` / `skills` (`EngineHost::pc_tables`, `pc_has_action`). None reads the HUD
  availability of #115, and #209 (`0x57a2b0`) has no state test (valid PC element only) [bin].
- `SetActionAvailable` (#115, `0x575760`): a PC and a HUD slot `0..=5` (else a script error, 0); posts HUD
  message 0x1d (on) / 0x1c (off) with (pc, slot), which `0x5460c0` broadcasts to its listeners
  (`0x546c3d`) [bin]. No shipped script calls #115 or #37; the engine records the slot
  (`disabled_actions`) and nothing reads it **[eng]**.
- Sound: #147–#151 queue `host::SoundEvent`s (play / stop / destroy a LOUD source, stop all, restart
  ambients, plus effect 0xc0); `ScriptRuntime::take_sound_events` hands them to the
  audio layer via `Audio::handle_script_sound`. `GetSoundSource` returns `FUN_005b4e00(i)` [O].
- #172 / #173 / #261 return `EngineHost::campaign_current` / `game_flag_57` / `campaign_flag_1c0`
  (default 0; the campaign shell should set them). #139 stores `engine+0x4d84`
  (`SetActorsFrozen`): while set, `FUN_0048a980` skips AI and sight and the sprite tick `FUN_005b7820` does not
  advance; also set by the sequence order case at `0x4ca959` [bin]. The engine does not act on it: S02 sets and
  clears it in one call, and Str02 sets it only on messages 1001 / 1002, which nothing sends [data].
  #162 DebugPrint → diag.

## AI event filter, SetAIState, PC-action tests, Finalize (audit B2–B7)
- **`FilterAIEvent(P0, code)`** [bin]: `FUN_004032a0`, called by the AI event entry `FUN_00410620`
  (`0x4108bc`) first, before the lock/net/wasp pre-filters, when `actor+0x100 && DAT_006c0691`.
  A return of 0 drops the event (`FUN_00422b70(1,0)`). P0 = the source actor only when the event
  source kind `+0x1c` is 3, else 0. Code table: 0–7 = id; 8 → −2 (not sent); 0x09–0x23 and
  0x31–0x35 → id−1; 0x24 → 0x24; 0x25–0x2d → id+2; 0x2e → 0x25; 0x2f → 0x26; 0x30 → 0x23; else −2.
  Main-state changes (`FUN_0040dcb0`, also `0x434fc7`) send code 100+main before the store (return
  ignored), P0 = the NPC (mains 0–3) or its target (4–6). `EVENT-GET-ARROW` 0x20 (code 31) is posted
  at `0x4a69d9` when an arrow hits a human (source kind 2 → P0 = 0).
  **[eng]** `ai::filter` (`EventFilter`, `script_code`), `Ai::allow` at each delivery,
  `Ai::notify_state` in `Ai::set`; `script::runtime::step_scene` lends the VM + host to the AI for one
  `Scene::step` (`ScriptFilter`), so filtering is synchronous like Game.exe. Callers of
  `Scene::step` with a script (main.rs, rhsmoke) go through it.
- **`SetAIState` #125** (`FUN_00575c80`) [bin]: humans only; 1 → RETURN-TO-DUTY (event 0x15),
  3 → soldier seek search radius 300, 5 → flee, 7 → (DEFAULT, SCRIPT-DRIVEN 0xe); 0/2/4/6 → error,
  returns 0. **[eng]** queued in `EngineHost::ai_state_writes`, applied by
  `ScriptRuntime::apply_ai_state_writes` → `Ai::script_set_state`; state 7 does not halt him, he stands at the end of his way (`0x575dda`) [bin]; it is held (`Ai::script_hold`,
  mission save v21) until state 1 or another main state.
- **#210 / #253 / #255** [bin]: "with the action" = `FUN_0049d4f0` / `FUN_0049d560` (above). #210 `0x57a4c0` any PC with the action, no state test; #253 `0x57b800`
  any PC with the action that is alive (PC vtable `0x677dfc` `+0x48` = `0x470160`: `health < 1`, so a
  KO'd PC counts) **or** a dead unnamed merry man (`+0xf8` = `0x48f9e0`, profile `+0x35 == 0`) whose
  portrait (`+0x4ec`) is still listed (`+0xca9`) while the band holds an undeployed member
  (`+0x44 == 0`) of his profile (`FUN_00456ce0(+0x5fc)`): the reinforcement `FUN_004e2390` (game
  message kind 2 code `0x28`) could still replace him (details in `script::host::PcTest::NotOut`)
  [bin]. Engine: `crate::reinforce` lists them in `EngineHost::replaceable`; "alive" = on the map, not dead; #255 `0x57a6d0` any PC with `+0x4e8`
  (alive). None tests `CharacterAvailable` (H10 duel fix).
- **`Finalize(arg)`** (`FUN_00404480`) [bin]: from the end tally `FUN_004c6ef0`, `Finalize(0)` on a won
  mission (`+0x4a52`, `0x4c7036`), `Finalize(1)` on a lost one (`+0x4a54`, `0x4c70c5`). **[eng]**
  `ScriptRuntime::finalize` (once), called on a script defeat and from `GameFlow::finish_mission`.
- **#27 `CompleteObjective`**: `UiEvent::ObjectiveDone` only on the transition to done **[eng]**.
- `UnlockAI` **[eng]**: a character keeps its `scripted` hold until `release_idle_npcs` (after
  `apply`), so `EnterGame` + `UnlockAI` in one tick hands the AI the entered position (Tac03).

## Native coverage
All 265 natives are modelled; none is a stub. Some are Game.exe no-ops (#58, #127 obsolete error, #129, #155)
and some do nothing the engine shows (below). No shipped script calls any of the 17 decoded last (22, 23, 25,
104–108, 136, 141, 153, 154, 157, 176, 190, 225, 238). #229 has a kind mismatch. SherwoodOutro returns victory
on its first poll.

The last 17, by what they do in Game.exe and in the engine:
- **Modelled.**
  - #22 `ShowMinimap(show)` (`0x5714b0`): `FUN_0054b150(show, 0)` on the minimap `0x6c0c50` (a slide; `(x, 1)`
    would be instant); returns 1 [bin]. It drives `map_displayed` like `RecordDisplayMap`.
  - #25 `ForceEmergencyBox(zone, n)` (`0x578c70`): errors unless the zone has no name (`+0xb8`, the `hasName` byte
    of a GULP sector, loader `0x57f8c0`). `0x57ff70`, called only from here, sets flags `+0x30 = 0x20000`
    (constructor `0x57f680` wrote `0x88`) and `+0xf0 = (float)n` [bin]. Without bit 8 the zone tracker `0x46ea20`
    (`test [sector+0x30], 8`) skips the zone, so its member list `+0xcc` (#158, #204, #205) freezes. A `.text`
    scan finds no reader of `0x20000` on sectors and none of `+0xf0` [bin]. The engine keeps the occupants of the
    moment in `EngineHost::frozen_zones` (save v46), and #158, #204, #205 and #153/#154 see that list. #153 can
    still take an actor out. An unnamed zone has no script class, so no EnterZone/ExitZone is lost.
  - #104 `NPCSees(npc, human)` (`0x578160`): `FUN_00489e80` = visibility `FUN_00489680(human) > 0` [bin]. The
    runtime builds a per-tick table of NPC × character pairs from `Ai::visibility`. It builds it only if the
    script calls #104.
  - #106 `GetDisplayOutlines()` / #107 `SetDisplayOutlines(b)` (`0x578820` / `0x578830`): options `+0x17`, the
    Display outlines option. #107 posts option message `0x27`, the same toggle as CapsLock (`0x517fce`), and
    only when the value changes [bin]. The engine reads and writes `SceneRenderer::outlines` (and the occluded
    outlines with it).
  - #108 `CallFilterAIEvent(actor, a, b)` (`0x578690`): `FUN_004032a0` on the actor's script object (`+0x108`)
    runs its `FilterAIEvent(a, b)`; the result is `!= 0` [bin]. The VM runs the handler nested
    (`NativeHost::nested_call` / `nested_return`, at most 8 deep [eng]) with `self` and the context of the
    actor. A class without the handler gives 0.
  - #141 `GetRank(soldier)` (`0x579a30`): `[+0xa1c]+0x58`, the soldier's AI role [bin]; `Scene::soldier_ai_role`.
  - #153 `RemoveActorFromScriptZone(actor, zone)` (`0x577220` → `0x57fdb0`) needs a script zone (`+0xbc == 2`)
    and an actor inside it ("wasn't inside" otherwise). It takes the actor out of the member list and runs
    ExitZone if the zone is named (`0x408af0`) [bin]. He is listed again when he next walks in over the outline. A carried body (`+0x5cc`) goes with it. `PC+0x5f0 = 0xc` runs only when zone `+0xf4 != 0xe`,
    and every GULP zone has `0xe`.
  - #154 `AddActorToScriptZone` (`0x577390` → `0x57fcc0`) has the same checks, so the actor is already inside.
    It warns "entering a script sector twice" and runs EnterZone again; it never adds anyone [bin]. Both
    return 1. The engine fires the handler after the calling handler returns [eng].
  - #225 `SetSightRange(n)` (`0x57ae60`): level `+0x4cc0 = (u16)n`, then `0x48ebe0` on every NPC of `+0x495c`:
    `+0x6c0 = +0x6c2 = n` (maximum and current sight range, 400 by day, 300 by fog or night) [bin].
    `Ai::set_sight_range`.
  - #238 `GetDifficulty()` (`0x57b150`): `0x6c0e48` → `0x55dbb0` (current profile, `+0x28`) → `+0x1c` [bin], the
    difficulty that the Hard punch `0x477bab` also reads. From `Actions::difficulty`.
- **No effect the engine can show.**
  - #23 `OpenCheatConsole()` (`0x576170`): `game+0xdc` → `0x5ef380(1)` and `0x5e5260`, then option message
    `0x24` through `0x546050` → `0x5460c0` [bin]. That message changes no option. The listener's jump table
    sends it to `0x512876` → `FUN_005138b0`, the cheat console that F11 opens (`0x517ca2`) [bin]. The engine
    has no console.
  - #105 `EnableViewCone(npc)` (`0x5786b0`): `game+0xd4 = npc`, the one NPC whose cone the original draws. The
    cursor code sets the same field in field-of-view mode (`0x4dd499`). With the debug flag `0x6c068d` (only
    the developer cheat at `0x45db20` sets it) it kills the NPC instead (element `0x26`, 10000) [bin]. The
    engine draws every cone.
  - #136 `ForceBattleDecision(soldier, n)` (`0x576eb0`) writes soldier `+0xa14` (`n + 3`, or 0 for 99) and `+0xa18`;
    only `0x576f91` and `0x576f9a` touch them [bin].
  - #157 `SetSectorActive(zone, b)` (`0x5782a0`): zone `+0x34` and byte `+8` of its grid entries (`+0x60`, count
    `+0x64`). Only the grid queries `0x4e89d0` and `0x4e8fc0` read them, not the tracker or #97, #158, #204, #205 [bin].
  - #176 `SetCompanyNumber(soldier, n)` (`0x5790b0`): soldier `+0xa20` (also loaded from BORG, `0x4a1f99`). Its
    only reader, `0x430737`, compares it with AI `+0x338`. The constructors set that to 0 and nothing changes it
    ([ai.md](ai.md)) [bin].
  - #190 `SetAreaCacheValid(obj, _, _)` (`0x5786f0` → `0x57dea0`): `obj+0xb4 = 1`, which on a walk area is the
    valid flag of its third cached list (`0x57d52d`) [bin]. The engine has no such cache.

The engine checks the arguments of the no-ops as Game.exe does. For example, #105 still needs an NPC and #176
a soldier.

### Redundant script calls
- Mission → `.red` file: [text-ui](text-ui.md).
Duplicate subordinates leave formation unchanged and log once per handler across reloads. Emb09 officer 72 already leads 76 and 77. H07 Touristes also repeats assignments.
- Sherwood #174 returns the chosen mission’s deployment count or five without a chosen mission.
- Tac03 (0x73–0x75) and Tac21 (0x52–0x53) call #229 on BOOM targets. Only human NPCs can lose money.
