# Script runtime in the engine (workstream L)

Engine side of the `.scb` VM: `engine/src/script/` (`world.rs`, `host.rs`, `player.rs`, `runtime.rs`),
using the `rhvm` crate. This file records the native semantics confirmed in Game.exe (Ghidra via REA)
and the assumptions the runtime makes. Tags: **[O]** observed in code, **[I]** inferred, **[?]** open.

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
SCOT slot). The test `all_missions_run` checks this on all 39 missions over 60 s: handles passed to
typed natives always have the right kind, except #229 `ConfiscateMoney` (Tac03/Tac21 pass targets,
a script error in Game.exe too).

### Locations: `GetLocation(i)` (#6, `FUN_005714f0`) [O]
Table `+0x4200` / level `+0x40e4` (reverse lookup #13 `FUN_00579d70` scans `+0x40e4`), filled by the
GULP loader `FUN_004fb8e0`: first the script points (`u16 n` × point object, pushed as obj+0x14),
then the script sectors (`FUN_0057f8c0`, pushed as obj+0xb8). Entry kind at +4: 0 point, 2 sector.
Sectors with fewer than 3 points are rejected with a warning.

### Others [O]
- `GetPatch` (#5, `FUN_00571700`): level `+0x40a4`; `GetGate` (#4, `FUN_005716a0`): level `+0x4084`;
  `GetPath` (#9, `FUN_00571780`): `0x6c0b9c+8` (RAIL). The runtime assumes TUPO then POUF for
  patches and FARM doors in building order for gates **[I]**.
- `IsPatchActive` (#144) returns the patch's first byte; `ActivatePatch` (#145, `FUN_00570e30`) calls
  `FUN_00550150` and clears `0x6c0fa8+0x48d0`. `FUN_00550150`: an inactive patch switches on
  (`0x5501d1`); an active one switches off only when repeatable (`[patch+1] == 0`, loader
  `0x54f011..0x54f027` stores `flags[0] == 0` there), else the call is ignored (`0x550179`) [O].
  `DeactivatePatch` (#146, `FUN_00570e50` → `FUN_00550220`) always clears `[patch+0]` (`0x550240`) [O].
- `SetActorLocation(a, loc)` (#96, `FUN_005718d0`): `loc == NULL` deactivates the actor (+0x12 = 0)
  and marks it removed (+0x88 = 1); a later non-NULL location re-activates a removed actor. Only
  point locations are accepted (`loc+0x18 == 0`, else "Trying to set the actor location to a zone").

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
- Playback **[I]**: all steps of a level start together; the next level starts when all are done.
  Waits: Timer (ticks), DisplayPopupText (until the popup is closed), Speak/SpeakPC
  (75 ticks), Move / MoveAndFace / MoveNear / SeekActor* / EnterBuilding (until arrival; walk 4 px/tick,
  run 7 px/tick, straight line), ScrollCameraTo / MoveCameraTo (until the camera arrives;
  20 px/tick, 10 px/tick per speed unit), PlayAnim / PlayAnimFreeze (one pass of the animation).
  Everything else is instant. H01 PostInitialize: popup 0 → popup 1 → popup 2 → camera jump to the main PC.
- **A player order ends the hero's sequence steps (round 41)**: `ScriptRuntime::player_ordered(sprite)` (called from
  `Session::plan_each` for every direct order) drops that hero's actor steps still to come (Move, MoveAndFace,
  MoveNear, EnterGame, EnterBuilding, TurnTo, PlayAnim*, SeekActor*, Action, Take/LeaveCorpse), stops the running
  level waiting for his move (`Player::drop_actor`) and clears his scripted move / anim. Camera, timer, message and
  popup steps go on **[inf: Game.exe hands each actor step to the actor as an element (`FUN_00582560` →
  `FUN_0058bb80`), and a player order replaces the actor's elements; the element-completion path back to the
  sequence was not traced]**. Playtest bug: in a crowded Sherwood, `sherwood.scb`'s work routines
  (`MakeRandom*Actions` → `CustomRecordWork` + `CustomRecordReturnToDuty`: walk to a work point, anims, walk back to
  the spot the PC was picked at) kept going after the player ordered the PC away. The delegated move "arrived" when
  the player's walk ended (`sync_from_scene`), so the next steps walked him back, or a pending step re-targeted him
  the next tick. `ChooseRandomPCInScriptZone` itself only picks idle PCs (`IsActorPC`, `GetAction == 0`, no
  `HasAnyActionSelected`) [bin: script], so an idle hero who stops in a work zone being taken for work is faithful,
  as is the deployment zone's SendAway while no mission is chosen. Test
  `tests::player_order_ends_a_heros_script_work_routine` (main.rs).
- Handing NPCs back to the AI **[I]**: `UnlockAI` (#135) and `RecordUnlockAI` (#53) clear the engine's
  script hold (`Entity::scripted`, the last anim) as well as `ai_locked`, unless a scripted move is still
  running (`Entity::release_to_ai`). After each tick, `release_idle_npcs` also frees soldiers / civilians that
  are not AI-locked and whose scripted move ended and whose play-once anim finished; looping / frozen anims stay
  held. Without this, Debut (`EmbTut_FoC_EC`) soldiers stayed frozen after their `RecordLockAI → TurnTo → Move →
  RecordUnlockAI + SetPatrolPath` intro and the merry men 37..39 (shown and `UnlockAI`'d by msgs 3003..3005 from
  `cible_merry_men02`) never acted. Test: `script::tests::embtut_soldiers_patrol_merry_men_join_and_gold_wins`.
- Emb09 `ejectage` loops over every actor with `IsCharacterInside` (`FUN_00571de0`, accepts any element) and
  `GetAttitude` on a patch logs an error and returns 0 (`FUN_00575f00`) [O]: the kind diagnostic is faithful.

## Events
- EnterZone / ExitZone (1 param: the actor; context actor = it): fired on transitions of the set of
  present characters inside a script sector that has a script class (bound by the sector name, e.g.
  `ZP06Sud_80000170`). Initial contents after startup do not fire **[I]**.
  Characters hidden inside a building (`climb.inside`) are in no sector (`ScriptRuntime::in_building`):
  H07's tower interior (building 56) lies under `DIalogMarianne`, and msg 22 used to fire while Robin
  was still walking through it **[inf: Game.exe puts the actor on the door's inner point `+0x18`, off
  every walk area (`FUN_00469300`); the sector test `FUN_0057fcc0` was not traced for this]**.
- `SendMessage` (#109/#110) and recorded messages are queued and dispatched after the running handler
  (the VM cannot re-enter itself); Game.exe calls `ProcessMessage` synchronously **[deviation]**.
- ProcessMessage on an actor with no script class is dropped with a diagnostic.
- Script classes bind to entities by script name (BOYZ/SKRO/SCOT names), to sectors (GULP names),
  or to RAIL waypoints: classes named `<path>__<wp>___<id>` hold `ReachPoint` and match
  `Waypoint.script`. `ScriptRuntime::reach_point(path, wp, actor)` calls it; the patrol AI (agent M)
  does not call it yet. Test `all_classes_bound`: every class of every mission is bound.
- Scripted moves of heroes that have a `Mover` are delegated to `Scene::order_move` (real
  pathfinding); arrival is detected from the Mover. NPC moves are straight lines (no NPC pathing yet).

## Text ids [I]
`DisplayPopupText(n)` / `RecordDisplayPopupText(n)`: H01 shows 0, 1, 2 at start, and H01's `.red`
(Lincoln, `RHLevelAA`) has 5 hints with pictures. The popup id is most likely the hint index of the
mission's `.red` (the hint picture is the popup portrait); not confirmed (the popup builder
`FUN_0053a0b0` → `FUN_0053a4c0` was not traced) and the mission → `.red` mapping is still open.
`AddObjective(text, primary)` / `CompleteObjective(text)` index the `.red` objectives list **[I]**.

## World objects (round 7, workstream X)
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
- **Doors**: `SetDoorActivation(on, gate)` (#191, `FUN_005787f0`) writes door+0xac→+0x34, the trigger sector's active flag (`Scene::set_gate_open` → `Link::trigger_active`). An inactive door is never picked: no door cursor, no door order. Routes ignore it (`notes/world-objects.md` §7, round 25) [O]. Gate lock flags `+0x8c..+0x8f` (#182–#189) are initialized from `FARM` (`FUN_0051b2a0`), swapped with `+0x90..+0x93` on patch toggle (`FUN_0051b660`), and pushed into `PatchSystem` / `NavMesh::set_door_flag` (`NavMesh::is_door_open_for_pc` gates PC pathfinding on `enabled && door_active && !door_flags[0]`; clearing `+0x8c..+0x8e` also sets `door_active = true` per `0x579850..0x5798b6`) [O].
- **Targets (`BOOM`)**: `ScriptRuntime::targets_activated` drains `Scene::world.targets.drain_events()` and dispatches `ActivatedByArrow` / `ActivatedBySword` (for `0x0002` levers) / `ActivatedByLever` (for `0x0010` kickables) / `ActivatedByHand` (for `0x0004`/`0x0400`/`0x0008`/`0x0100`) / `ActivatedByStone` / `ActivatedByApple` / `ActivatedByHeal` (`RHElementTarget::HandleEvent`, `0x4bc1d0..0x4bc374`, `0x4bae60`) with the acting hero handle as argument and context [O]. `#247 TransformHandleTargetToTakeTarget` toggles `TargetSystem` flags `^= 0x404`; `#263 LinkTargetToPatch` (`0x57c500`) records linked anim/patch entities.
- **`SetInvisible` (#180, `0x579760` → `BYTE [actor+0x23e]`)**: ONLY hides characters from AI sight cone checks (`0x489021`), **never** hides their rendered sprite [O]. (`H07_Not_MK` calls `SetInvisible(RobinHood, 1)` during the archery contest disguise.)
- **Property 0 (`GetProperty`/`SetProperty` _, 0, `0x571ff4`/`0x57234f`)**: PC arrow ammo, synced with `Scene::actions.heroes` (used by `H07_Not_MK` `iNumberOfArrowAtTheBeginning`) [O].
- **Properties 2 / 3 (life / concussion)** [bin]: `SetProperty` (`FUN_00572300`) case 2 calls human vfunc `+0xd4(v, 0, 0)`
  (set life), case 3 `+0xdc(v, 0, 1)` (set the KO meter). **[eng]** (Silver Arrow round): the runtime reads both from
  `Scene::actions` (`Npc`/`Hero::health`, `ko_meter`) every tick, and `SetProperty(_, 2 | 3, v)` writes go back through
  `EngineHost::vital_writes` → `sync_money_to_scene` (life set as given, at least 1 [inf]: H07 sets the Sheriff to 250,
  above his profile maximum). Before, both were a script-only map, so `GetProperty(Sheriff, 2)` never dropped.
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
  `GetCurrentAction` value) once per tick for entities whose class has `ActionChange` [inf: per tick,
  not per element switch; the `+0x100` gate is modelled as "class has the handler"]. Last ids are saved (save v20).
  Review R36 L1: an absent (inactive/removed) entity's last id is cleared, so a re-activated one does not report
  against an action from before it left **[eng]**. A standing character reports 0 (the engine's `GetAction` #101
  value), not 283 **[inf]**: `GetAction` (`0x578060`) also returns element `+0x24` or `0x11b` without an element
  **[bin]**, and `sherwood.scb` tests `GetAction(pc) != 0`, which would be vacuous if idle characters had no element.
  Whether idle characters hold an element whose `+0x24` is 0 is **[unk]**.
  Shipped users: H07 Sheriff (duel: flees at life <= 150, msg 6), H07 Robin (first shot 280/281, bush 135, KO 102/107),
  31 `hidden_pc*` / `BeamMe*` classes (Emb/Tac bush exits), H01 archers (previous 141 → msg 2), H10 `OffBEP01`.
- **Carts**: `Record{Start,Stop,Active,Deactivate}MobileElement(i)` (#67/#68/#72/#73) index the cart
  list `engine+0x497c` (`FUN_005783b0`: order types 0x9c..0x9f) [O], not the actor list. The player
  sets the cart entity's `active`; the runtime pushes it into `Scene::set_cart_active` (an inactive
  cart holds still, stays drawn **[I]**). Shipped scripts only use Deactivate → Timer 255 → Activate.
  #84 `IsActorCart` = entity kind Cart.
- **Scrolls**: on pickup (`ScrollEvent::Collected`) the runtime calls the scroll class's
  `IsTaken(hero)` (`FUN_004ba4e0`) [O]: state 3 while it runs, sound 0xc0; non-zero return → state 2,
  +0x8c = 0 (taken off the map); zero → the scroll stays and can be taken again; no script → returns 0.
  `ScrollSystem::set_taken` applies it (the static `consumable` guess of `world/scrolls.rs` is only the
  fallback without a runtime). `GetSelfObject` (#192) = the entity of the running class.
  `SetScrollStatus` (#194) → `ScrollSystem::set_status` (anim 190 + status). All 39 missions: 235
  pickups run IsTaken, 181 take the scroll, 61 stay (test `scrolls_run_is_taken`).
  `AttachScrollToNPC(npc, scroll|NULL)` (#233, `FUN_005785f0` → `FUN_0048ec00`): NPC humans only; the
  scroll is hidden and follows the NPC; it drops where the NPC goes down (dead / KO / tied / removed) **[I]**.

## AI, sound and other natives (round 7)
- `MakeNoise(loc, 0|1)` (#137, `FUN_00571160`): noise type 0xb / 0xc, radius 400 / 500 (radius table
  `FUN_0048cc20`) [O] → `Scene::actions.stimuli.noises` (heard by guards / civilians next step).
- `StareAtActor` / `StareAtLocation` (#130/#131, `FUN_00575fc0`, humans only) → `Ai::stare_at`: halt,
  face, calm WONDERING-WATCHING for the duration **[I]**. `SwitchToAlertPath` (#220, soldiers,
  `FUN_0044cae0`) → `Ai::switch_to_alert_path`: patrol BORG `path2` from its nearest waypoint **[I]**.
- `IsActorRider` (#221): soldiers whose vfunc +0xf4 is true; modelled as profile class `SDRD` **[I]**.
- `GetAttitude` (#128, `FUN_00575f00`): humans; 1 iff vfunc +0x130 returns 1: enemy soldiers (BORG not
  `ally`) and civilians with profile `+0x34` == 0 (Round 56, `notes/ai.md`) **[bin]**. Before this fix it returned 0, so Tac04–Tac06/Tac17–Tac19's
  `AreAllSoldiersHSorInHoles` was vacuously true and those missions were won at second 0.
- Property 1 (#117/#118, `FUN_00571fb0`) is the NPC's money +0x4f0 = OILE / BORG `wealth` (now parsed in
  `formats/actors.rs`) [O]. It was 0 for everyone, which made Emb02/Emb07/Emb08 ("steal the money")
  instant victories. Hero theft (search body, `notes/actions.md`) does not move money yet.
- `ConfiscateMoney` (#229, `FUN_005729a0`) [O]: `(type & 7) != 4` (not a human: Tac03/Tac21 pass BOOM
  targets) → script error, nothing happens; PCs (`& 0xf == 0xc`) keep their money; NPCs' +0x4f0 goes
  to the purse (`FUN_00450b60(1, n)`, campaign money; `EngineHost::purse`) and is zeroed.
- `AddAsSubordinate` (#218) [O]: the thunk 0x406e20 pops 8 bytes and calls `FUN_0057aa70(stack[sp-8],
  stack[sp-4])`, i.e. the first pushed NATIVEPARAM is the first C argument. `FUN_0057aa70` validates
  its *second* argument first (must be a human, not already a chief or subordinate) and appends it to
  the first argument's list +0x79c, so (arg0 = chief, arg1 = subordinate) — the scripts' order is right;
  the round-4 doubt came from reading the validation order. Both must be NPC humans; self → error.
  The list starts with the mission file's squad; the AI's patrols follow (`ai::patrol`, `notes/ai.md` Round 50).
- `GetSpecialItem(i)` (#215, `FUN_0057a950`): first active object (`type & 3 == 3`) whose subtype +0xb0
  is `0x1a + i` (i ≤ 6); modelled as ZORG bonuses with `kind == 0x1a + i` **[I: ZORG kind = subtype]**.
- `GetPCType` (#256, `FUN_0057ba60`): RobinHood/RobinTown 0, LittleJohn 1, Friar Tuck 2, Stuteley 3,
  WillScarlet 4, LadyMarian 5, MerryManA/B/C 6/7/8; non-PC → error, -1 [O].
- `ForbidNPCRemark` (#264): id < 120, per-NPC list (no bark playback consults it yet).
  `DeclareAsCombatTrainer` (#214, `FUN_00579160`, soldiers only): `+0x496 = 1` (the human invulnerability byte: shared handlers `0x471e54` skip KO damage, `0x482203` keeps health 100, in the soldier vtable too) and `+0xa39 = 1` (`FUN_0047e1e0`, the sword-stance step towards an opponent, returns at `0x47e263`) **[bin]**. Engine: runtime adds the sprite to `Actions::invulnerable` (`Scene::on_npc_hit` honours it); the AI keeps a trainer in place in `SWORDFIGHT` within twice its reach. Only `sherwood.scb` calls it (actor 21, the camp sparring soldier). Test `script::tests::sherwood_combat_trainer_is_invulnerable`. The sparring itself (`MakeRandomSwordTraining`, `RecordAction(pc, 5, trainer)`) is in `notes/campaign.md` round 44 (`EngineHost::spars`). `TransformHandleTargetToTakeTarget` (#247, toggles target+0x168
  bits 0x404): wired to `TargetSystem::toggle_take_target`. `LinkTargetToPatch` (#263, `0x57c500`): records
  linked anim/patch entities on the target. `TestPCActionTable253/255` (#253/#255): any PC on the map **[I]** (skills /
  items `FUN_0049d4f0` not modelled), like #209/#210.
- Sound: #147–#151 queue `host::SoundEvent`s (play / stop / destroy a LOUD source, stop all, restart
  ambients, plus effect 0xc0); `ScriptRuntime::take_sound_events` hands them to the
  audio layer (not consumed by the game loop yet). `GetSoundSource` returns `FUN_005b4e00(i)` [O].
- #172 / #173 / #261 return `EngineHost::campaign_current` / `game_flag_57` / `campaign_flag_1c0`
  (default 0; the campaign shell should set them). #139 stores `engine+0x4d84`. #162 DebugPrint → diag.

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
  `ScriptRuntime::apply_ai_state_writes` → `Ai::script_set_state`; state 7 is held (`Ai::script_hold`,
  mission save v21) until state 1 or another main state.
- **#210 / #253 / #255** [bin]: #210 `0x57a4c0` any PC with the action, no state test; #253 `0x57b800`
  any PC with the action that is alive (PC vtable `0x677dfc` `+0x48` = `0x470160`: `health < 1`, so a
  KO'd PC counts) **or** a dead unnamed merry man (`+0xf8` = `0x48f9e0`, profile `+0x35 == 0`) whose
  portrait (`+0x4ec`) is still listed (`+0xca9`) while the band holds an undeployed member
  (`+0x44 == 0`) of his profile (`FUN_00456ce0(+0x5fc)`): the reinforcement `FUN_004e2390` (game
  message kind 2 code `0x28`) could still replace him (details in `script::host::PcTest::NotOut`)
  [bin]. Engine: no reinforcements, so only "alive" (on the map, not dead) [eng]; #255 `0x57a6d0` any PC with `+0x4e8`
  (alive) [inf: on the map, not dead]. None tests `CharacterAvailable` (H10 duel fix).
- **`Finalize(arg)`** (`FUN_00404480`) [bin]: from the end tally `FUN_004c6ef0`, `Finalize(0)` on a won
  mission (`+0x4a52`, `0x4c7036`), `Finalize(1)` on a lost one (`+0x4a54`, `0x4c70c5`). **[eng]**
  `ScriptRuntime::finalize` (once), called on a script defeat and from `GameFlow::finish_mission`.
- **#27 `CompleteObjective`**: `UiEvent::ObjectiveDone` only on the transition to done **[eng]**.
- `UnlockAI` **[eng]**: a character keeps its `scripted` hold until `release_idle_npcs` (after
  `apply`), so `EnterGame` + `UnlockAI` in one tick hands the AI the entered position (Tac03).

## Native coverage
248 of 265 natives are real (`host::is_real` = `!host::is_stub`), including Game.exe no-ops
(#58, #127 obsolete error, #129, #155). 17 remain stubs returning 0 (counted in
`EngineHost::stub_calls`): 22, 23, 25, 104–108, 136, 141, 153, 154, 157, 176, 190, 225, 238. None is
called by a shipped script (`review/gap-audit-2.md` P3-5). The Sherwood HQ / campaign natives
(165–171, 174, 199, 200, 241, 242, 257, 258) and 17 / 262 were stubs in earlier rounds and are now
implemented.
Test `all_missions_full_systems`: every mission 3 min of game time with scene step (AI, actions,
world) + scripts: no VM errors, no stub hit at all (`ALLOWED_STUB_HITS` is empty since WP-7: the
HQ / experience / 17 / 262 natives above are real now, and `host::is_stub` = 22, 23, 25, 104–108,
136, 141, 153, 154, 157, 176, 190, 225, 238, none statically called), no kind
mismatches except #229. Missions that end on their own: only `SherwoodOutro` (victory at 0 s, by
design: its CheckVictoryCondition returns 1 on the first poll).

## Open
- Mission → `.red` file mapping; popup / dialog layout (agent N renders text).
- Sound events / scroll pickup sound are produced but the game loop does not feed them to `crate::audio`.
- `EngineHost` round-7 fields (`purse`, `world_ops`, campaign values, entity money / carried scroll /
  remarks) need to be covered by the save/load serializer.
- Hero theft should move NPC money (property 1) to the purse; `SetDoorActivation` vs gate flags +0x8c..f.
- Original movement/pathfinding for scripted moves (straight lines here); what PlayAnimLoop waits for.
- `GetMainPC` = first living hero **[I]**; PC list order (heroes then TOTO) **[I]**.
- Camera speeds (#18 passes 2.0; unit unknown).

### Round 55 — smoke diagnostics

The two-seed run on this checkout produced 19 calls before the changes (12 on seed 1, 7 on seed 2). Counts vary with which handlers run before and after a reload. Smoke now keeps the diagnostic history across its restore checkpoints. The two redundant data calls log once per handler per run. Other errors, including conflicting chiefs and invalid handles, remain visible.

- Emb09, `SQ3WAY_Officer__5___800001a5.ReachPoint` (2 calls). Actor 72 already led 76 and 77 when the script tried to add each again. The rejection keeps the same followers and queues no second AI change. No missing men or change in formation results from these calls. Retaining diagnostics across reloads also exposes the same duplicate assignment in H07 (`Touristes__76___800007e8.ReachPoint`, both seeds).
- Sherwood, deployment zone `EnterZone` (3 calls). Standalone loading lacked the campaign link, so #174 incorrectly returned zero available places. The script can now use the five-place default for no chosen mission. A linked campaign still supplies the chosen mission's deployment count. This only changes the standalone query, leaving the campaign roster and production alone.
- Tac03 (1 + 3 calls, actors 0x73–0x75) and Tac21 (6 + 4, 0x52–0x53), `StartUp.ProcessMessage`. All are BOOM targets. #229 takes money only from NPC humans. No purse change, lost loot or target change occurs on these calls. See the ConfiscateMoney notes above.
