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
typed natives always have the right kind, except #218 `AddAsSubordinate` (scripts pass civilians)
and #229 `ConfiscateMoney` (scripts pass targets) — natives.json types are narrower than real use.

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
  `FUN_00550150` and clears `0x6c0fa8+0x48d0`.
- `SetActorLocation(a, loc)` (#96, `FUN_005718d0`): `loc == NULL` deactivates the actor (+0x12 = 0)
  and marks it removed (+0x88 = 1); a later non-NULL location re-activates a removed actor. Only
  point locations are accepted (`loc+0x18 == 0`, else "Trying to set the actor location to a zone").

## Timers and victory (`FUN_004c6ef0`, the per-tick mission update) [O]
Mission tick counter `T` (`engine+0x4a94`, one per 40 ms tick, incremented after the checks):
- `T % 25 == 0`: `StartUp.Hourglass(T / 25)` — the parameter is **seconds since mission start**.
- In the same branch, when `(T/25) % 3 == 0` or the flag `engine+0x4a56` is set (native #29
  `SetMissionEndFlag` sets it, so it means "check now"): flag cleared, then
  `r = StartUp.CheckVictoryCondition(T / 25)`; `r == 1` → victory (`FUN_004e3220`), `r == 2` →
  defeat (`FUN_004e3260`). So the int parameter is also the second count.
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
  Waits: Timer (ticks), DisplayPopupText / PlayDialog (until the popup is closed), Speak/SpeakPC
  (75 ticks), Move / MoveAndFace / MoveNear / SeekActor* / EnterBuilding (until arrival; walk 4 px/tick,
  run 7 px/tick, straight line), ScrollCameraTo / MoveCameraTo (until the camera arrives;
  20 px/tick, 10 px/tick per speed unit), PlayAnim / PlayAnimFreeze (one pass of the animation).
  Everything else is instant. H01 PostInitialize: popup 0 → popup 1 → popup 2 → camera jump to the main PC.

## Events
- EnterZone / ExitZone (1 param: the actor; context actor = it): fired on transitions of the set of
  present characters inside a script sector that has a script class (bound by the sector name, e.g.
  `ZP06Sud_80000170`). Initial contents after startup do not fire **[I]**.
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

## Native coverage
202 of 265 natives have a real implementation (`host::is_real`); 63 are stubs that return 0 and are
counted in `EngineHost::stub_calls`. Stubs hit by the shipped scripts in the first 60 s: 130
StareAtActor, 137 MakeNoise, 172/173 campaign/game flags, 214 DeclareAsCombatTrainer, 215
GetSpecialItem, 220 SwitchToAlertPath, 221 IsActorRider, 247 TransformHandleTargetToTakeTarget,
253 TestPCActionTable, 254 SetPatchFlagC, 256 GetPCType, 261 GetCampaignFlag1c0, 264 ForbidNPCRemark.
The rest are AI perception/attitude, sound sources (agent O), mission team/HQ, screen effects.

## Open
- Mission → `.red` file mapping; popup / dialog layout (agent N renders text).
- Patch initial active state (viewer draws all patches; scripts activate 659 times).
- Original movement/pathfinding for scripted moves (straight lines here); what PlayAnimLoop waits for.
- `GetMainPC` = first living hero **[I]**; PC list order (heroes then TOTO) **[I]**.
- Camera speeds (#18 passes 2.0; unit unknown).
