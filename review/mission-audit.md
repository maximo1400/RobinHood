# Mission playability audit (all 39 `.scb` scripts)

Read-only audit, 2026-12-07, against `0ff5d3f` (Round 37). I did not change engine code or commit
anything. Scope: every campaign mission, the stand-alone Emb/Tac missions, Sherwood HQ and the
epilogue. For each one I checked three things. Does the engine raise every event the script waits for?
Do the natives the script calls do what it expects? Can objectives, dialogues and the end condition
actually happen?

## How this was checked

1. **Disassembly.** Every `.scb` was run through `tools/rhscript.py disasm`, which gave 244k lines.
   I listed every engine-called handler name in the scripts (`Initialize`, `PostInitialize`, `Hourglass`,
   `CheckVictoryCondition`, `ProcessMessage`, `EnterZone`/`ExitZone`, `ReachPoint`, `IsTaken`,
   `ActionChange`, the nine `ActivatedBy*`, `FilterAIEvent`, `HandleEvent`, `Finalize`) and checked which
   of them the engine dispatches (`script/runtime.rs`). For each handler name with a non-trivial body,
   I confirmed in Game.exe (Ghidra via `rea`) who calls it.
2. **Coverage explorer** (scratch harness `rhaudit`, kept in `review/mission-audit-scripts/`). It runs on
   a copy of `engine/` + `rhvm/` with two small changes: quad-level coverage, and a per-handler call
   counter in `rhvm::vm::call_handler`. Each mission loads with `Scene::load` (default team) and
   `ScriptRuntime`, with popups auto-closed and dialogue boxes drained. Heroes are invulnerable. Then:
   - 240 s passive play.
   - 3 rounds of: teleport every live PC into every script zone and back; fire every target event
     (arrow, lever, kick, search, stone, apple, heal, listen) on every active target; collect every
     scroll and bonus; 30 s idle.
   - KO every soldier, then 60 s idle.
   - Place all PCs in each sector in turn, 4 s each, to find an end zone.

   Results are cross-referenced with the disassembly, so every call site of a progression native
   (objectives, dialogues, popups, gang joins, activation, doors, patches, messages, `#253`/`#255`,
   `SetAIState` and so on) is marked covered or not.
3. Every "broken" item below was confirmed in Game.exe with `rea`. Addresses are given inline.
   `[bin]` = read from the binary, `[inf]` = inferred.

What the explorer **cannot** do: fight or sneak for real, pickpocket, tie, carry, or play the
campaign team screen. So a step marked *unverified* means the script branch was not reached by this
crude driver. It does **not** mean the step is broken. Emb02 and Emb08 victories are covered by
existing tests (`actions::tests::search_body_wins_emb02_steal_mission`,
`pickpocket_unaware_npc_and_crouched_search`).

## Summary

| Result under the explorer | Missions |
|---|---|
| Victory reached by the script | Emb01, Emb03–06, Emb09, Debut, H01, H05, Tac01–06, Tac17–19, epilogue |
| Victory after all PCs were placed in an exit sector | H03, H04, H07, H09, S01, S02, S03, S04, S05 |
| No outcome; needs player actions the explorer lacks (steal, tie, exit with a carried prisoner) | Emb02, Emb07, Emb08, H02, H12, Tac21 |
| **Cannot be won** | **H10** (lost when the duel starts, B2); **Str01–Str03** (no win path, B1) |
| HQ (no victory by design) | sherwood |

No mission raised a VM error. Earlier playtest bugs are confirmed fixed in a script-level run:
- S01: the four freed TOTO PCs end present, in `scene.heroes()`, with a mover, unlocked.
- Debut: merry men 37–39 are placed and handed to the AI; victory is reached.
- H07 (Silver Arrow): dialogues 0 and 1 show, `ActionChange` advances the contest, 8 objectives are
  added and 7 completed, victory at the north exit.

## Broken items, ranked

### B1 — Str01–Str03 (strategic missions) can never be won — **High**
- **Status: FIXED (WP-D/WP-E).** The RE below was partly wrong: `+0x4a50` is not a "battle mode" but
  the **victory-reached flag** of every mission (`FUN_004e3220`), and `FUN_004e3260` is the single
  mission-end routine (tally when the flag is set → `+0x4a52` won, else `+0x4a54` lost). `0x4c4acd`
  is only the save serializer; `0x4dcd0a` is game message `0x2a`, the "You've won the mission. Do
  you want to leave now?" popup (`TEXT 0xf443b[0xeb]`) [bin]. Attack missions (type 1: AA/AB/AC,
  goal 12, reserve 5/6/7) are won by **`WinBlazon` #178** (`0x5795c0`): value 3 ≥ the mission's
  `+0x68` → `FUN_004e3220(1)`. Engine: `GameFlow::check_blazon_victory` (per tick from `main.rs`),
  the existing tally/campaign path does the rest; party down = strategic loss. Details:
  `notes/game-flow.md` "Mission end". Tests: `game::tests::strategic_attacks_are_won_with_coats_of_arms`,
  `strategic_attacks_are_lost_when_the_party_is_down`, `coats_of_arms_victory_needs_the_goal`.
  **R39:** the "leave now?" question is modelled (`script::host::VictoryGate`, `GameFlow::mission_end`,
  `ui::leave_prompt`, HUD leave button `BTTN 0x119`, mission save v22): script and coat-of-arms
  victories ask instead of ending; "no" keeps playing with the leave button, which asks again; a
  later party down or script result 2 is still a won mission; ambush/tactical victories (`show = 0`)
  only enable the leave button [bin, `notes/game-flow.md`]. `rhsmoke` mission runs and `rhaudit` now
  call `check_blazon_victory` per tick, so Str01–03 coat victories are reported. Tests:
  `game::tests::victory_asks_to_leave_and_yes_ends_as_won`,
  `victory_no_keeps_playing_and_a_later_party_down_still_wins`,
  `ambush_and_tactical_victories_enable_the_leave_button_without_asking`,
  `defeat_ends_at_once_and_the_victory_gate_is_saved`.
- **Script evidence:** `CheckVictoryCondition` always returns 0:
  - Str01 3114..3120
  - Str02 1050..1055
  - Str03 runs `RefreshBlazons/EasternArmy/SouthernArmy`, then `RETURN 0`.

  They only collect coats of arms (`WinBlazon`/`LoseBlazon`, all called in the explorer). After 6–8
  minutes the explorer still had no outcome. The only engine way out is `party_down` → **Defeat**.
- **Game.exe** (`FUN_004c6ef0`):
  - A script result of 1 only wins while `game+0x4a50 == 0` (`0x4c7215`).
  - With `+0x4a50` set, the "defeat" routine `FUN_004e3260` instead runs a **battle tally** and ends
    the mission with result 2 (via `+0x4a52`), calling `Finalize(0)`. It:
    - counts surviving and fallen allied soldiers (type 0x14, vfunc+0x130 == 1) into campaign values
      4 and 5, and value 2 (+70 per type-0x12 soldier or flagged soldier, +1000 unless the campaign
      state is 3);
    - adds merry men (`FUN_004524b0(0xffff)` × n);
    - may run the campaign end hook `FUN_00514730`.
  - It runs when no PC has `+0x4e8 != 0 && +0x5e8 == 0` (`0x4c72bd..0x4c72eb`), or from a UI path at
    `0x4dcd0a` (outside any analysed procedure: probably an "end battle" button) [bin].
  - `+0x4a50` is written in mission setup `FUN_004c4570` (`0x4c4acd`); the condition was not read.
- **Root cause:** the engine has no "battle" mode (`+0x4a50`): no end-of-battle tally and no
  end-battle path, and it turns "all PCs out" into a defeat.
- **Fix:**
  1. RE `FUN_004c4570`@`0x4c4acd` (which missions set `+0x4a50`) and `0x4dcd0a` (the UI trigger).
  2. Model `+0x4a50` in `game.rs`: suppress script victory; on all-PCs-out or the end-battle command, run
     the tally (campaign values 2/4/5, merry men) and end with the "battle over" result (not Defeat).
  3. Call `Finalize` (see B7).

  Package WP-D, with an RE step first.

### B2 — H10 is lost the moment Robin enters the duel zone — **High**
- **Status: FIXED (WP-A).** `host.rs` `any_pc_has_action(action, PcTest)`: #210 `Any` (no state
  test), #253 `NotOut` (R39 [bin]: PC `vfunc+0x48` = `0x470160` is `health < 1`, so a KO'd PC still
  counts; the "out but …" branch is a dead unnamed merry man whose portrait is still listed while
  the band has an undeployed member of his profile, i.e. one the reinforcement `FUN_004e2390` could
  still bring in — never true in the engine, which has no reinforcements [eng]; test
  `script::tests::pc_action_253_counts_knocked_out_but_not_dead_pcs`), #255 `Alive` (`+0x4e8`: on the map, not dead
  [inf]). None tests `CharacterAvailable`. Other callers re-checked: H02/Tac21/S03/S04 (#253) and
  Emb07/08 (#255) only lose when no carrier/hero is left standing; Sherwood/S02/H04/H05/H02 (#210)
  read the PC list as is. Test `script::tests::b2_h10_duel_zone_is_not_a_defeat`.
- **Script:** `DuelZone.EnterZone` calls `RecordCharacterAvailable(pc, 0)` on every PC except the
  main one, then `RecordPlayDialog(1)`. `StartUp.CheckVictoryCondition` returns 2 (defeat) when
  `TestPCActionTable253(26) == 0 && TestPCActionTable253(25) == 0`.
- **Engine:** `host.rs:915` maps **#210, #253 and #255 to one function**, `any_pc_has_action`
  (`host.rs:1507`). That function requires `present && !dead && !tied && character_available`. Robin
  has neither carry skill, and the carriers have just been made unavailable, so the result is defeat.
  The explorer reproduces it: `DIALOG 1` at t10842, `OUTCOME Defeat` at t10876. The final PC dump
  shows LittleJohn/Will/Tuck/Stuteley with `avail=false`.
- **Game.exe [bin]**, three different natives:
  - **#210** `HasAnyPCAction` (`0x57a4c0`): any PC in the list has the action (`FUN_0049d4f0` /
    `FUN_0049d560`). No state test.
  - **#253** (`0x57b800`): any PC that has the action **and** (`vfunc+0x48()` false **or** (not
    `vfunc+0xf8` and `+0x4ec` set and `[+0x4ec]+0xca9` and `FUN_00456ce0(+0x5fc)`)). There is no
    availability test. `vfunc+0x48` is the same "down" test the tick uses for VIPs [inf: "is out of
    action"].
  - **#255** (`0x57a6d0`): any PC with `+0x4e8 != 0` that has the action.
- **Other scripts affected:**
  - #253: H02 (27/26 defeat test), H10, Tac21 (27), S04, S03.
  - #255: Emb07, Emb08 (1/2/23 "no heroes left" defeat test).
  - #210: sherwood (11 calls), S02, H04, H05, H02.
- **Fix:** split the three natives as in Game.exe. #210 = any PC (ignore state); #253 = any PC not
  down/out (do not test `character_available`); #255 = any PC with the engine equivalent of `+0x4e8`
  (alive and on the map; `game.rs::party_down` already documents `+0x4e8` as "alive"). Add a test: H10,
  place Robin in `DuelZone`, run 5 s, expect no defeat. Package WP-A.

### B3 — `FilterAIEvent` is never dispatched — **High** (fidelity), Medium (completion)
- **Status: FIXED (WP-B/WP-C).** Decoded `FUN_00410620` [bin]: the filter runs first (gate
  `actor+0x100 && DAT_006c0691`), before the lock/net/wasp pre-filters; P0 = the event source only
  when its kind (`+0x1c`) is 3 (an actor), else 0; code table 0–7 = id, 8 → −2 (not sent),
  0x09–0x23 and 0x31–0x35 → id−1, 0x24 → 0x24, 0x25–0x2d → id+2, 0x2e → 0x25, 0x2f → 0x26,
  0x30 → 0x23, else −2. Main-state notifications `FUN_0040dcb0` (also `0x434fc7`): code 100+main,
  sent before the store, return ignored; P0 = the NPC (mains 0–3) or its target (4–6).
  `EVENT-GET-ARROW` 0x20 (code 31) is posted at `0x4a69d9` by an arrow hitting a human (source kind
  2 → P0 = 0). Engine: `ai/filter.rs` (`EventFilter`, `script_code`), `Ai::allow` at each delivery
  (VIEW, HEAR, SEES-SHADOW, SEESBODY, SEESFRIENDINTROUBLE, CALL-LOOKTHERE, CALL-COMBAT-ALERT,
  GOTHIT, LOSE-CONSCIOUSNESS, ENTER/QUIT-SWORDFIGHT, APPLE, GET-ARROW) and `notify_state` in
  `Ai::set`; `runtime::step_scene` lends the VM to the AI for `Scene::step` (synchronous, the
  return value drops the event). Tests: `b3_tac03_officer_hit_calls_reinforcements`,
  `b3_s04_vip_is_blind_to_heroes`, `b3_h05_crossbowman_arrow_starts_escape_scene`. Side fix:
  `UnlockAI` no longer drops the `scripted` hold before `apply` has pushed the scripted position into
  the sprite (Epee15 was handed to the AI at its off-map spot inside Tac03's `trou02` pit zone).
- **Game.exe [bin]:** `FUN_004032a0` calls the NPC's class `FilterAIEvent(P0 = source actor or 0,
  P1 = code)` with the NPC as the context actor. It is called from two places:
  1. The AI event entry `FUN_00410620`, before every AI event (`0x4108bc`). **A return of 0 drops the
     event** (`FUN_00422b70(1,0)`). The code is the internal event id remapped by the switch at
     `0x410620`: 0–7 unchanged, 9→8, 0xa→9, …, 0x17→22, 0x20→31, 0x22→33, 0x23→34, 0x24→36,
     0x25→39 … 0x35→52, 0x30→35. Event names are in `notes/ai.md`: 8 = SEESBODY,
     11 = SEESFRIENDINTROUBLE, 33/34 = CALL-ALERT / CALL-COMBAT-ALERT, 52 = SEES-SHADOW.
  2. On every AI main-state change, from `FUN_0040dcb0` (`0x40ddc4`): code `100 + state`, P0 = the
     NPC (states 0–3) or its target (`+0x64`, states 4–6).

  Native #108 `CallFilterAIEvent` (`0x578690`) is a script-side caller. It is still a stub, and no
  script uses it.
- **Engine:** `runtime.rs` never calls it; `ai/` has no hook. The explorer recorded 0 calls in all 18
  non-trivial handlers.
- **Mission impact:**
  - **Tac03:** `Officier.FilterAIEvent` (on code 13 or 22) records `SendMessage(1002)` to actors
    89/90/99/91/98/95/97. Their `ProcessMessage` brings 3 knights and 4 swordsmen into play
    (`RecordEnterGame`). The reinforcement wave **never comes**; 7 `ProcessMessage` handlers were
    never called.
  - **S04:** `PrinceJohn/Sheriff/Guisbourne/Scathlock/LongChamps.FilterAIEvent` return 0 for codes
    0 (VIEW), 2 (HEAR) and 52 (SEES-SHADOW): the VIPs are meant to be **blind and deaf** to PCs. In the
    engine they detect PCs and raise alarms, so the mission is harder or can be failed in ways it can't
    in the original.
  - **H05:** `J_Arbalet01b/02b` drop **every** event except code 31. Code 31 sends message 17 to
    StartUp, which starts the "FuiteGuy" escape cut-scene (`StartUp.ProcessMessage` 1445ff: camera,
    `SetNPCCustomValue(53)`, msg 20). Those crossbowmen react to everything in the engine, and the
    cut-scene trigger is missing.
  - **S02:** `Beggarkiller01–03` switch to paths 28–30 and reset globals 100–102 on an AI event (the
    beggar-killing scene).
  - **S03:**
    - `YellowKnight` sets global 7777 on code 22 from the main PC. Global 7777 is also set elsewhere
      (lines 1381 and 4043), so it is redundant.
    - `Hunter01` (codes 8/11/13/33/34) resets global 0 and runs a sequence.
    - `Hunter_3_1/3_2` toggle globals 70/71 (hunt coordination).
  - **H04:** `paysanNord01` switches to path 63 depending on its AI state.
  - **S01:** `PaysanSud` stops its "work" animation (160) when its AI state leaves 1.
- **Fix:**
  - WP-B: give the AI a hook for an event filter. Each AI event delivery (`Detected`, hear, sees body,
    calls, …) gets an internal id and goes through an `Ai::event_filter: Option<&dyn Fn(npc, src, code)
    -> bool>` or a queue. Emit main-state changes as `100 + state` notifications.
  - WP-C: `ScriptRuntime` dispatches `FilterAIEvent` for NPCs whose class defines it, maps internal id
    → code with the `0x410620` table, and drops the event on 0.

  Because the VM cannot re-enter itself, either evaluate synchronously before the AI acts on the
  event, or keep pending events in the AI for one tick.

### B4 — `SetAIState` (#125) is discarded — **Medium**
- **Status: FIXED (WP-A/B/C).** `FUN_00575c80` [bin]: humans only; 1 → RETURN-TO-DUTY (event
  0x15), 3 → soldier seek search (radius 300), 5 → flee, 7 → (DEFAULT, SCRIPT-DRIVEN 0xe); 0/2/4/6 →
  script error, returns 0. `host.set_ai_state` validates and queues `ai_state_writes`;
  `runtime.apply_ai_state_writes` → `Ai::script_set_state`. State 7 holds the NPC (`script_hold`,
  saved; mission save v21) until state 1 or another main state. Test `b4_set_ai_state_is_respected`.
- **Engine:** `host.rs:657` writes `Entity::ai_state`. `runtime.rs:1039` overwrites it from
  `scene.ai.script_state` on the next tick, and the AI never sees it.
- **Game.exe** `FUN_00575c80` [bin]:
  - 1 → `FUN_004169c0(1,0)`: back to DEFAULT.
  - 3 → seeking (soldiers only).
  - 5 → `FUN_004169c0(6,0)`.
  - **7** → controller `vfunc+0x10(1, 0xe)`: DEFAULT + substate **SCRIPT-DRIVEN** (`notes/ai.md`
    substate 0xe).
  - 0, 4 and 6 are script errors.
- **Uses:** 43 call sites:
  - S04: 25 (9× state 1, 16× state 7)
  - Tac04: 17× state 7
  - H02, H03, H07, S03, S05, Emb09, sherwood: 1–4 each

  They hand an NPC to script control during a scene (7) and calm it back down afterwards (1). Without
  them, NPCs the script puts in SCRIPT-DRIVEN keep running their own AI between sequence steps, and
  alerted NPCs are not calmed after cut-scenes.
- **Fix:**
  - WP-A: queue `(entity, state)` in the host.
  - WP-B: add `Ai::script_set_state(sprite, main, sub)`.
  - WP-C: apply the queue after `tick` and before the mirror refresh.

  Test: S04, call `SetAIState(soldier, 7)`, step 2 ticks, `GetAIState` returns 1 and the soldier does
  not move.

### B5 — 23 `ReachPoint` waypoint classes never fired — **Low / unverified**
- **Status: VERIFIED (WP-B).** Every bound `<path>__<wp>___<id>` class is a `Program::Script` rail
  point, so `Ai::at_waypoint` reports it. An NPC put on a scripted wp 0 and given that path
  "arrives" where it stands (`head_to_waypoint` → `go`, or the unreachable fallback sets `goal`) and
  reports `ReachPoint` for wp 0. The unreached classes are on branches/alert paths the explorer
  never took. Test `b5_reach_point_fires_on_first_waypoint`.
- Not reached in the explorer run:
  - Emb02 `Garde_de_corps_R 0`
  - H01 `GirlWay01/02 1`
  - H02 `VN_Off01_ChangeState 0`
  - H03 `Chevalier 0`, `Cassos_civil 0`
  - H05 `Ch_Patrouille_Alerted 13`
  - H07 `Jump_gate_to_Honolulu 0`, `Patrouille_cour_init 0`
  - H12 `OfficierNoir 3`, `Noir 0`, `ApplegoadVieux 3`, `Thomas 0`, `Luke02 6`, `Luke03 3`
  - S02 `Aller_au_pont_levis 9`, `Aller_au_pont_levis_2 1`
  - Str01 five `*Chev01` classes
  - Tac04 `Eclaireur1 9`
- Most sit on alert paths or on paths set in branches the explorer never took. Some are **wp 0**
  (`… 0`): a patrol that *starts* at wp 0 might never "reach" it if the AI only reports arrivals after
  leaving. Check that `AiEvent::ReachPoint` also fires when an NPC is assigned a path while standing on
  a scripted wp 0, and when it comes back to it. Package WP-B.

### B6 — `CompleteObjective` is not de-duplicated — **Low**
- **Status: FIXED (WP-A).** #27 pushes `UiEvent::ObjectiveDone` only on the transition to done.
  Test `b6_objective_done_only_on_transition`.
- H02 re-completes objective 7 every second (365 `ObjectiveDone` events in 11 min); Str01 does the same
  (144).
- `host.rs:448` pushes `UiEvent::ObjectiveDone` on every call. Nothing consumes it audibly today
  (`audio/triggers.rs` ignores it), but any future "objective completed" toast or jingle would spam.
- **Fix:** emit only on the transition to done. Package WP-A.

### B7 — `Finalize` is never called — **Low**
- **Status: FIXED (WP-C, one call in WP-D's `GameFlow::finish_mission`).** `ScriptRuntime::finalize(arg)`
  runs `StartUp.Finalize` once per mission: `Finalize(1)` on a script defeat (CheckVictoryCondition 2),
  and from `finish_mission` `Finalize(0)` won / `Finalize(1)` lost (`FUN_004c6ef0`, `0x4c7036` /
  `0x4c70c5`) [bin]. Saved in the runtime's private state. Test `b7_defeat_runs_finalize`.
- Game.exe calls StartUp `Finalize(0)` on the battle-over path (`+0x4a52`) and `Finalize(1)` on
  `+0x4a54` (`FUN_00404480`, from `0x4c7036`/`0x4c70c5`). `+0x4a54` is set by `FUN_004e3260` when
  `+0x4a50 == 0`, i.e. a normal defeat [bin].
- 17 missions (all Emb, most Tac, Str01) have `Finalize = SetMissionEndState(1)`. It only affects the
  end text and state chosen for the debrief.
- **Fix:** call it on defeat with arg 1, and on the B1 battle end with arg 0. Package WP-C/D.

### Notes (not counted as bugs)
- **H05 `HandleEvent`** (2 classes): Game.exe has no `HandleEvent` handler string, so the body is dead
  in the original as well.
- **H09:** with the default team, both the SCOT `RobinHood` and the TOTO `RobinTown` are live
  controllable PCs. Check that the campaign team screen keeps Robin off the H09 team (the TOTO PC is the
  town Robin) **[unverified]**.
- **Tac21:** the explorer lost once (non-invulnerable run) through `#253(27)`. That is legitimate (no PC
  with action 27 left) but depends on B2's semantics. Victory needs the messenger (actor 40) tied or
  removed, which the explorer cannot do.
- **Sherwood:** 30 band PCs end with `Entity::scripted` (looping HQ activity anims `MakeRandom*`).
  They are released only when the loop ends; check that the HQ deployment still lets the player pick
  them.
- **Emb09 / Tac03 / Tac21 `ConfiscateMoney` on targets** logs "non-human". That is faithful (the
  original also reports it).
- **Stubs:** none of the remaining stubs (#22, 23, 25, 104–108, 136, 141, 153, 154, 157, 176, 190, 225,
  238) is called by a shipped script, so no step depends on them.

## Work packages (disjoint by file)

| WP | Files (exclusive) | Items | Depends on |
|---|---|---|---|
| **WP-A host natives** | `engine/src/script/host.rs` (+ host tests) | B2: split #210/#253/#255 per `0x57a4c0`/`0x57b800`/`0x57a6d0`; B4: queue `SetAIState` writes (`ai_state_writes: Vec<(entity, i32)>`); B6: `ObjectiveDone` only on transition | — |
| **WP-B AI hooks** | `engine/src/ai/**` | B3: event-filter hook with internal event ids + main-state-change notifications (codes 100+n); B4: `Ai::script_set_state` (1 → DEFAULT, 3 → seek, 5 → main 6, 7 → DEFAULT/SCRIPT-DRIVEN 0xe); B5: `ReachPoint` on wp 0 / path assignment | — |
| **WP-C runtime dispatch** | `engine/src/script/runtime.rs`, `script/tests.rs` | B3: dispatch `FilterAIEvent` (id→code table `0x410620`, return 0 drops); B4: apply queued writes via WP-B API; B7: `Finalize` entry point; tests: Tac03 reinforcements arrive, S04 VIP ignores a visible PC, H05 crossbow event 31 → msg 17, H10 duel no defeat | WP-A, WP-B |
| **WP-D battle end** | `engine/src/game.rs`, `engine/src/campaign.rs` | B1: `+0x4a50` battle mode for strategic missions, end-battle tally (campaign values 2/4/5, merry men), not a defeat; B7 callers | RE task below |
| **WP-E RE (notes only)** | `notes/ai.md`, `notes/game-flow.md`, `notes/script-runtime.md` | Read the `+0x4a50` condition in `FUN_004c4570`@`0x4c4acd`; identify the UI caller at `0x4dcd0a`; name internal AI events 0x0d, 0x0e, 0x17, 0x20 (script codes 12, 13, 22, 31); confirm `vfunc+0x48` (PC "out") and `+0x4e8` | — |

## Per-mission progression tables

How to read the tables:
- **Step** is the script handler that carries the progression.
- **Script effects** lists the progression natives inside it (`obj+ n` AddObjective, `obj✓ n`
  CompleteObjective, `dialog n` PlayDialog/ShowDialogBox, `popup n`, `msg n` SendMessage,
  `joins gang`, `avail` CharacterAvailable, `endstate`, `#253 n` …).
- **Status:**
  - *works*: every listed call ran in the explorer.
  - *partial*: some of them ran.
  - *unverified*: the handler ran but this branch was not taken.
  - *not reached*: the handler never ran.
  - **broken**: tied to B1–B7.
- **Evidence:** coverage plus the handler call count from the run. Classes with the same body are
  grouped (`name* ×n`). Scroll `IsTaken` handlers that only show a hint popup are counted in the header
  line instead.
- Strategic missions also carry B1, and S04 carries the VIP filters of B3 (those filters call no
  progression native, so they do not appear as rows).

#### Emb01_FoA_EC — `Emb01_FoA_EC`

Explorer: **Victory at 366 s**; objectives added 1, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×7, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup, obj+ 0, msg 3, msg 2999, msg 5555, speak×5, msg 1 | works | covered; calls 1 |
| `StartUp.Hourglass` | obj✓ 0, popup | works | covered; calls 367 |
| `StartUp.CheckVictoryCondition` | obj+ 1, endstate 2, endstate | unverified | handler ran, branch not taken; calls 123 |
| `StartUp.ProcessMessage` | activate×3, unlockAI×4, deactivate×3, patch×3 | partial (12/13) | some branches not taken; calls 17 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc01.ActionChange` | patch | unverified | handler ran, branch not taken; calls 6 |
| `hidden_pc* ×3.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `buches_b1.ActivatedByLever` | msg 2998, msg 2997, msg 2996, msg 2995, msg 2994, msg 2993, msg 2992, msg 2 | partial (7/8) | some branches not taken; calls 1 |
| `cible_filet01.ejectage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `cible_filet01.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 1 |
| `cible_merry01.ActivatedByArrow` | msg 4000, msg 4001, msg 4002 | works | covered; calls 1 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 2 |
| `filet01.EnterZone` | global 1 | works | covered; calls 7 |
| `filet01.ExitZone` | global 0 | works | covered; calls 7 |
| `trou01_v2.EnterZone` | patch, msg 3003 | works | covered; calls 6 |
| `trou02_v2.EnterZone` | patch, msg 3004 | works | covered; calls 8 |
| `trou03_v2.EnterZone` | patch, msg 3005 | works | covered; calls 6 |

#### Emb02_FoC_MK — `Emb02_FoC_MK`

Explorer: **no outcome**; objectives added 1, distinct completed 0; popups 1; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.SaveRiders` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.AlertSoldier` | msg 0 | works | script-internal function (CALL); calls 0 |
| `StartUp.RunToAlertPath` | msg 0 | works | script-internal function (CALL); calls 0 |
| `StartUp.EnterGame` | enter, msg, unlockAI | works | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | patch×2 | works | covered; calls 1 |
| `StartUp.PostInitialize` | obj+ 0, popup 0, popup 2 | partial (2/3) | some branches not taken; calls 1 |
| `StartUp.CheckVictoryCondition` | obj✓ 0, popup 1, popup 3 | unverified | handler ran, branch not taken; calls 278 |
| `StartUp.ProcessMessage` | path×2, patch×4, unlockAI×3 | partial (7/9) | some branches not taken; calls 39 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `cible_filet01.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet01.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 3 |
| `cible_merry_men03.ActivatedByArrow` | msg 3006, msg 3007, msg 3008 | works | covered; calls 3 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 6 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 100, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 3 |
| `Officier__20__.ReachPoint` | unlockAI | works | covered; calls 1 |
| `Officier__26__.ReachPoint` | speak, msg 2, unlockAI | works | covered; calls 1 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 47 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 47 |
| `trou01_v1.EnterZone` | patch, msg 4000 | unverified | handler ran, branch not taken; calls 20 |
| `trou02_v1.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 20 |
| `trou03_v1.EnterZone` | patch, msg 4002 | unverified | handler ran, branch not taken; calls 20 |
| `Declenchement_filet.EnterZone` | msg 1, patch×2 | works | covered; calls 26 |

#### Emb03_FoC_MP — `Emb03_FoC_MP`

Explorer: **Victory at 465 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×9, obj+ 0, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup, msg 5001, msg 5000, msg 0×19 | works | covered; calls 1 |
| `StartUp.CheckVictoryCondition` | obj+ 1, obj✓ 0, popup, endstate 2, endstate | partial (4/5) | some branches not taken; calls 156 |
| `StartUp.ProcessMessage` | patch×6, deactivate×2, unlockAI×6, activate×3 | works | covered; calls 18 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `Lancier* ×8.ProcessMessage` | unlockAI, path | works | covered; calls 8 |
| `Epee01.ProcessMessage` | speak, unlockAI, path | works | covered; calls 1 |
| `Epee* ×2.ProcessMessage` | unlockAI, path | works | covered; calls 2 |
| `Lancier01.ProcessMessage` | speak, unlockAI, path | works | covered; calls 1 |
| `Officier01.ProcessMessage` | speak×6, unlockAI, path | works | covered; calls 1 |
| `Archer01.ProcessMessage` | speak, unlockAI, path | works | covered; calls 1 |
| `Archer* ×5.ProcessMessage` | unlockAI, path | works | covered; calls 5 |
| `cible_filet* ×2.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 2 |
| `cible_merry_men02.ActivatedByArrow` | msg 3003, msg 3004, msg 3005 | works | covered; calls 1 |
| `cible_merry_men03.ActivatedByArrow` | msg 3006, msg 3007, msg 3008 | works | covered; calls 1 |
| `cible_hidden_archer* ×3.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 3 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 1 |
| `rocher_b1.ActivatedByLever` | deactivate, msg 2994, msg 2993, msg 2992 | works | covered; calls 1 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 32 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 32 |
| `trou02_v1.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 5 |
| `trou01_v2.EnterZone` | patch, msg 4003 | works | covered; calls 9 |
| `trou03_v2.EnterZone` | patch, msg 4005 | works | covered; calls 11 |

#### Emb04_FoA_MP — `Emb04_FoA_MP`

Explorer: **Victory at 396 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | obj+ 0, deactivate×9, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup, msg 2999, msg 5000, msg 1×21, msg 1004 | works | covered; calls 1 |
| `StartUp.CheckVictoryCondition` | obj+ 1, obj✓ 0, endstate 2, endstate, popup | partial (4/5) | some branches not taken; calls 133 |
| `StartUp.ProcessMessage` | msg 1005, msg 1006, msg 1003×8, deactivate×2, activate×4, patch×4, unlockAI×3 | partial (20/23) | some branches not taken; calls 13 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc01.ActionChange` | patch | unverified | handler ran, branch not taken; calls 278 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `A_Officier01.ProcessMessage` | speak×8, unlockAI, msg 1002×20, msg 1003×12, msg 1005, msg 1006 | works | covered; calls 1 |
| `A_Epee01.ProcessMessage` | speak×2, unlockAI | works | covered; calls 3 |
| `A_Epee02.ProcessMessage` | speak, unlockAI | works | covered; calls 3 |
| `A_Epee* ×3.ProcessMessage` | unlockAI | works | covered; calls 9 |
| `A_Lancier01.ProcessMessage` | speak×2, unlockAI | works | covered; calls 3 |
| `A_Lancier02.ProcessMessage` | speak, unlockAI | works | covered; calls 3 |
| `A_Lancier* ×4.ProcessMessage` | unlockAI | works | covered; calls 12 |
| `A_Epee05.ProcessMessage` | unlockAI, speak | works | covered; calls 3 |
| `G_Chevalier02.ProcessMessage` | unlockAI×2 | works | covered; calls 3 |
| `G_Chevalier01.ProcessMessage` | unlockAI×2, global 1, speak | works | covered; calls 3 |
| `G_Lancier* ×6.ProcessMessage` | unlockAI×2 | works | covered; calls 18 |
| `rochers_b1.ActivatedByLever` | activate×2, msg 2991, msg 2990, msg 2989, msg 2988, msg 2987 | works | covered; calls 1 |
| `cible_filet* ×2.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 2 |
| `cible_merry02.ActivatedByArrow` | msg 4003, msg 4004, msg 4005 | works | covered; calls 1 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 2 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 13 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 13 |
| `trou02_v1.EnterZone` | patch, msg 3001 | unverified | handler ran, branch not taken; calls 5 |
| `trou01_v2.EnterZone` | patch, msg 3003 | unverified | handler ran, branch not taken; calls 5 |
| `trou02_v2.EnterZone` | patch, msg 3004 | unverified | handler ran, branch not taken; calls 5 |

#### Emb05_FoB_MP — `Emb05_FoB_MP`

Explorer: **Victory at 591 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, msg | not reached | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | obj+ 0, deactivate×10 | works | covered; calls 1 |
| `StartUp.PostInitialize` | msg 0×2, popup, msg 1000, msg 1001 | works | covered; calls 1 |
| `StartUp.CheckVictoryCondition` | obj✓ 0, obj+ 1, popup, endstate 2, endstate | partial (4/5) | some branches not taken; calls 198 |
| `StartUp.ProcessMessage` | unlockAI×16, patch×5, activate×3, msg 1000×15 | partial (38/39) | some branches not taken; calls 29 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `Chevalier* ×2.ProcessMessage` | path, speak, unlockAI | works | covered; calls 2 |
| `Chevalier02.ProcessMessage` | path, unlockAI | works | covered; calls 1 |
| `Archer01.ProcessMessage` | path, speak, unlockAI | works | covered; calls 1 |
| `Archer* ×5.ProcessMessage` | path, unlockAI | works | covered; calls 5 |
| `Lancier01.ProcessMessage` | path, speak, unlockAI | works | covered; calls 1 |
| `Lancier* ×5.ProcessMessage` | path, unlockAI | works | covered; calls 5 |
| `cible_filet* ×2.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 2 |
| `cible_merry_men01.ActivatedByArrow` | msg 3000, msg 3001, msg 3002 | works | covered; calls 1 |
| `cible_merry_men02.ActivatedByArrow` | msg 3003, msg 3004, msg 3005 | works | covered; calls 1 |
| `cible_merry_men03.ActivatedByArrow` | msg 3006, msg 3007, msg 3008 | works | covered; calls 1 |
| `cible_merry_men05.ActivatedByArrow` | msg 3012, msg 3013, msg 3014 | works | covered; calls 1 |
| `cible_merry_men06.ActivatedByArrow` | msg 3015, msg 3016, msg 3017 | works | covered; calls 1 |
| `cible_hidden_archer01.ActivatedByArrow` | patch×2, unlockAI×2 | works | covered; calls 1 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 2 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 1 |
| `rocher_b1.ActivatedByLever` | deactivate, msg 2994, msg 2993, msg 2990, msg 2991, msg 2992 | works | covered; calls 1 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 37 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 37 |
| `hole02.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 5 |
| `hole03.EnterZone` | patch, msg 4002 | unverified | handler ran, branch not taken; calls 5 |
| `hole08.EnterZone` | patch, msg 4007 | unverified | handler ran, branch not taken; calls 5 |
| `hole09.EnterZone` | patch, msg 4008 | unverified | handler ran, branch not taken; calls 5 |

#### Emb06_FoC_EC — `Emb06_FoC_EC`

Explorer: **Victory at 462 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×7, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup, obj+ 0, speak×5, msg 4, msg 5000, msg×18 | works | covered; calls 1 |
| `StartUp.Hourglass` | popup, obj✓ 0, obj+ 1 | works | covered; calls 463 |
| `StartUp.CheckVictoryCondition` | endstate 2, endstate | partial (1/2) | some branches not taken; calls 155 |
| `StartUp.ProcessMessage` | activate×3, msg 1, msg 0, msg, unlockAI×7, patch×7 | partial (19/20) | some branches not taken; calls 88 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `BeamMe.ActionChange` | patch | unverified | handler ran, branch not taken; calls 280 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `cible_filet01.ejectage` | deactivate, confiscate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet01.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 1 |
| `cible_merry_men01.ActivatedByArrow` | msg 3000, msg 3001, msg 3002 | works | covered; calls 1 |
| `cible_merry_men02.ActivatedByArrow` | msg 3003, msg 3004, msg 3005 | works | covered; calls 1 |
| `cible_hidden_archer* ×3.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 3 |
| `buches_b1.ActivatedByLever` | msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 1 |
| `rocher_b1.ActivatedByLever` | deactivate, msg 2994, msg 2993, msg 2992 | works | covered; calls 1 |
| `filet01.EnterZone` | global 1 | works | covered; calls 6 |
| `filet01.ExitZone` | global 0 | works | covered; calls 6 |
| `trou02_v1.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 5 |
| `trou03_v1.EnterZone` | patch, msg 4002 | unverified | handler ran, branch not taken; calls 5 |
| `trou01_v2.EnterZone` | patch, msg 4003 | unverified | handler ran, branch not taken; calls 5 |
| `trou03_v2.EnterZone` | patch, msg 4005 | unverified | handler ran, branch not taken; calls 5 |

#### Emb07_FoB_JMS — `Emb07_FoB_JMS`

Explorer: **no outcome**; objectives added 1, distinct completed 0; popups 1; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.ejectage` | confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, msg | not reached | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | obj+ 0, patch×7, deactivate×6 | partial (10/14) | some branches not taken; calls 1 |
| `StartUp.Hourglass` | popup | unverified | handler ran, branch not taken; calls 757 |
| `StartUp.CheckVictoryCondition` | obj✓ 0, obj+ 1, endstate 2, endstate, #255 1, #255 2, #255 23, endstate 0 | partial (2/8) | some branches not taken; calls 253 |
| `StartUp.ProcessMessage` | unlockAI, patch×4, speak, msg 1000×5 | partial (8/11) | some branches not taken; calls 7 |
| `StartUp.PostInitialize` | popup, msg 1000 | works | covered; calls 1 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `SQD1_Soldat* ×2.ProcessMessage` | path | works | covered; calls 2 |
| `SQD1_Archer* ×2.ProcessMessage` | path | works | covered; calls 2 |
| `SQD1_Officier.ProcessMessage` | path | works | covered; calls 1 |
| `cible_filet* ×2.ejectage` | confiscate, deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | works | covered; calls 6 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 6 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 3 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 57 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 59 |
| `hole02.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 20 |
| `hole03.EnterZone` | patch, msg 4002 | unverified | handler ran, branch not taken; calls 21 |
| `hole04.EnterZone` | patch, msg 4003 | works | covered; calls 21 |
| `hole06.EnterZone` | patch, msg 4005 | unverified | handler ran, branch not taken; calls 20 |

#### Emb08_FoA_JMS — `Emb08_FoA_JMS`

Explorer: **no outcome**; objectives added 1, distinct completed 0; popups 1; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.ejectage` | confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | msg, deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | patch×2, deactivate×2, obj+ 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | popup | unverified | handler ran, branch not taken; calls 804 |
| `StartUp.CheckVictoryCondition` | obj✓ 0, obj+ 1, endstate 2, endstate, #255 1, #255 2, #255 23, endstate 0 | partial (2/8) | some branches not taken; calls 268 |
| `StartUp.ProcessMessage` | unlockAI, patch×5, speak×4, msg 1000, msg 1001×8 | partial (15/19) | some branches not taken; calls 12 |
| `StartUp.PostInitialize` | popup, msg 1000 | works | covered; calls 1 |
| `Heros.ProcessMessage` | speak | works | covered; calls 1 |
| `hidden_pc* ×3.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `hidden_pc02.ActionChange` | patch | unverified | handler ran, branch not taken; calls 6 |
| `JeuneCollecteur.ProcessMessage` | speak×3, msg 1000×2, unlockAI | works | covered; calls 2 |
| `Lancier00_DEAD.ProcessMessage` | msg 1001×2 | works | covered; calls 2 |
| `Lancier* ×4.ProcessMessage` | unlockAI | works | covered; calls 4 |
| `OfficierCape.ProcessMessage` | unlockAI | works | covered; calls 1 |
| `Knight* ×2.ProcessMessage` | unlockAI | works | covered; calls 2 |
| `Archer* ×4.ProcessMessage` | unlockAI | works | covered; calls 4 |
| `Soldat* ×2.ProcessMessage` | unlockAI | works | covered; calls 2 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2998, msg 2997, msg 2996, msg 2995, msg 2994, msg 2993, msg 2992 | works | covered; calls 3 |
| `cible_filet* ×2.ejectage` | confiscate, deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 6 |
| `cible_hidden_archer03.ActivatedByArrow` | patch×3, unlockAI×3 | works | covered; calls 3 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 48 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 48 |
| `trou01_v1.EnterZone` | patch, msg 3000 | works | covered; calls 21 |
| `trou02_v1.EnterZone` | patch, msg 3001 | unverified | handler ran, branch not taken; calls 20 |
| `trou03_v1.EnterZone` | patch, msg 3002 | works | covered; calls 21 |
| `trou01_v2.EnterZone` | patch, msg 3003 | works | covered; calls 21 |
| `Script_area* ×4.ExitZone` | global 1, msg 1001×8 | unverified | handler ran, branch not taken; calls 196 |
| `Script_area.ExitZone` | global 1, msg 1001×8 | works | covered; calls 45 |

#### Emb09_FoB_JMS — `Emb09_FoB_JMS`

Explorer: **Victory at 444 s**; objectives added 2, distinct completed 1; popups 1; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, msg | not reached | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | obj+ 0, patch×7, deactivate×13 | partial (18/21) | some branches not taken; calls 1 |
| `StartUp.Hourglass` | popup | unverified | handler ran, branch not taken; calls 445 |
| `StartUp.CheckVictoryCondition` | obj✓ 0, obj+ 1, endstate 2, endstate | partial (3/4) | some branches not taken; calls 149 |
| `StartUp.ProcessMessage` | unlockAI×7, patch×5, activate×6, msg 1000×14 | partial (31/32) | some branches not taken; calls 19 |
| `StartUp.PostInitialize` | popup, msg 1000, msg 1001, msg 0 | works | covered; calls 1 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `SQD00_Chevalier.ProcessMessage` | unlockAI | works | covered; calls 1 |
| `SQD00_Arbaletrier.ProcessMessage` | msg 1002, path, unlockAI | works | covered; calls 3 |
| `SQD00_Soldat* ×2.ProcessMessage` | msg 1002, path, unlockAI | works | covered; calls 6 |
| `SQD00_Archer.ProcessMessage` | msg 1002, path, unlockAI, msg 1000×6 | works | covered; calls 3 |
| `SQD00_Officier.ProcessMessage` | speak, msg 1000×7, msg 1002, path, unlockAI | works | covered; calls 2 |
| `SQD00_Lancier* ×2.ProcessMessage` | msg 1004, msg 1002, path, unlockAI | works | covered; calls 6 |
| `SQD01_Knight.ProcessMessage` | msg 1002, path, unlockAI | works | covered; calls 2 |
| `SQD01_Soldat.ProcessMessage` | msg 1002, path, unlockAI | works | covered; calls 2 |
| `SQD01_Lancier* ×3.ProcessMessage` | msg 1002, path, unlockAI | works | covered; calls 6 |
| `SQD01_Archer.ProcessMessage` | msg 1002, path, unlockAI | works | covered; calls 2 |
| `SQD02_Knight.ProcessMessage` | msg 1002, path, msg 1004, unlockAI | works | covered; calls 3 |
| `SQD02_Lancier00.ProcessMessage` | msg 1002×6, path, msg 1004, unlockAI | works | covered; calls 3 |
| `SQD02_Lancier01.ProcessMessage` | path, msg 1004, unlockAI | works | covered; calls 3 |
| `SQD02_Soldat* ×2.ProcessMessage` | path, msg 1004, unlockAI | works | covered; calls 6 |
| `SQD02_Archer* ×2.ProcessMessage` | path, msg 1004, unlockAI | works | covered; calls 6 |
| `SQD03_Officier.ProcessMessage` | path, unlockAI | works | covered; calls 1 |
| `SQD03_Knight.ProcessMessage` | path, unlockAI | works | covered; calls 1 |
| `SQD03_Lancier.ProcessMessage` | path, unlockAI | works | covered; calls 1 |
| `SQD03_Chevalier.ProcessMessage` | path, unlockAI | works | covered; calls 1 |
| `SQD03_Soldat* ×2.ProcessMessage` | unlockAI | works | covered; calls 2 |
| `cible_filet* ×2.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 2 |
| `cible_merry_men03.ActivatedByArrow` | msg 3006, msg 3007, msg 3008 | works | covered; calls 1 |
| `cible_merry_men04.ActivatedByArrow` | msg 3009, msg 3010, msg 3011 | works | covered; calls 1 |
| `cible_hidden_archer03.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 1 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 1 |
| `rocher_b1.ActivatedByLever` | msg 2994, msg 2993, msg 2990, msg 2991, msg 2992 | works | covered; calls 1 |
| `SQ0WAY_Officier__5__.ReachPoint` | msg 1003×4, speak, unlockAI | works | covered; calls 1 |
| `SQ3WAY_Officer__7__.ReachPoint` | path×2, SetAIState 1×2 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 13 |
| `SQ3WAY_Officer__11__.ReachPoint` | path×2, SetAIState 1×2 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 12 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 37 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 37 |
| `hole01.EnterZone` | patch, msg 4000 | unverified | handler ran, branch not taken; calls 5 |
| `hole02.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 5 |
| `hole03.EnterZone` | patch, msg 4002 | unverified | handler ran, branch not taken; calls 5 |
| `hole06.EnterZone` | patch, msg 4005 | unverified | handler ran, branch not taken; calls 5 |

#### Debut (tutorial ambush) — `EmbTut_FoC_EC`

Explorer: **Victory at 381 s**; objectives added 3, distinct completed 2; popups 8; dialogues —; script scroll hint popups 5/5 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×5, patch×2 | works | covered; calls 1 |
| `StartUp.PostInitialize` | speak×3, msg 5001, msg 2, obj+ 0, popup 0, msg 0×13 | works | covered; calls 1 |
| `StartUp.Hourglass` | obj✓ 0, obj+ 1, obj✓ 1, popup 7 | works | covered; calls 382 |
| `StartUp.CheckVictoryCondition` | obj+ 2 | works | covered; calls 128 |
| `StartUp.ProcessMessage` | patch×4, unlockAI×3, deactivate | works | covered; calls 34 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `Lancier* ×9.ProcessMessage` | msg 1, msg 0, unlockAI, path | works | covered; calls 9 |
| `Epee* ×3.ProcessMessage` | msg 1, msg 0, unlockAI, path | works | covered; calls 3 |
| `Officier01.ProcessMessage` | msg 1, speak×4, msg 0, unlockAI, path | works | covered; calls 1 |
| `cible_filet02.ejectage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `cible_filet02.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 1 |
| `cible_merry_men02.ActivatedByArrow` | msg 3003, msg 3004, msg 3005 | works | covered; calls 1 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 2 |
| `rocher_b1.ActivatedByLever` | deactivate, msg 2994, msg 2993, msg 2992 | works | covered; calls 1 |
| `Tresor.IsTaken` | popup 1, activate×2 | works | covered; calls 1 |
| `filet02.EnterZone` | global 1 | works | covered; calls 7 |
| `filet02.ExitZone` | global 0 | works | covered; calls 7 |
| `trou01_v2.EnterZone` | patch, msg 4003 | unverified | handler ran, branch not taken; calls 5 |
| `trou02_v2.EnterZone` | patch, msg 4004 | unverified | handler ran, branch not taken; calls 5 |
| `trou03_v2.EnterZone` | patch, msg 4005 | unverified | handler ran, branch not taken; calls 5 |

#### H01 Lincoln — `H01_Lin_VL`

Explorer: **Victory at 300 s**; objectives added 5, distinct completed 3; popups 16; dialogues —; script scroll hint popups 3/3 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×27, door×6 | works | covered; calls 1 |
| `StartUp.PostInitialize` | obj+ 0, popup 0, popup 1, popup 2 | works | covered; calls 1 |
| `StartUp.Hourglass` | msg 1×2, path×3, obj✓ 3, obj✓ 4 | partial (1/7) | some branches not taken; calls 301 |
| `StartUp.CheckVictoryCondition` | endstate 0 | works | covered; calls 101 |
| `StartUp.ProcessMessage` | obj✓ 5, global 1×2, path×20, popup 6, patch×5, activate×18, door×7, unlockAI×5, msg 0×2, popup 8, popup 9, popup 10, msg 12 | partial (52/65) | some branches not taken; calls 24 |
| `PoorWeepingOne.ProcessMessage` | path×4, global 1, msg 10 | not reached | handler never ran; calls 0 |
| `Acher* ×3.ActionChange` | msg 2 | unverified | handler ran, branch not taken; calls 33 |
| `Acher01.ProcessMessage` | msg 1, msg 2 | works | covered; calls 15 |
| `SergentArchers.ActionChange` | msg 2 | unverified | handler ran, branch not taken; calls 45 |
| `SoldatCibles* ×3.ActionChange` | msg 2 | unverified | handler ran, branch not taken; calls 3 |
| `LancierEscalierHcour01.ActionChange` | msg 2 | unverified | handler ran, branch not taken; calls 2 |
| `LancierHCour02.ActionChange` | msg 2 | unverified | handler ran, branch not taken; calls 2 |
| `BouclierXT01.ActionChange` | path×2 | not reached | handler never ran; calls 0 |
| `Cible* ×4.ActivatedByArrow` | msg 1 | works | covered; calls 4 |
| `mecanisme_pont_levis.ActivatedBySword` | msg 15, patch×2 | works | covered; calls 1 |
| `OfficierdesArchers__6__.ReachPoint` | msg 0×7 | works | covered; calls 1 |
| `GirlWay01__1__.ReachPoint` | path×2 | not reached | handler never ran; calls 0 |
| `GirlWay02__1__.ReachPoint` | path×2 | not reached | handler never ran; calls 0 |
| `ParchArcherDebut.IsTaken` | obj+ 5, msg 0×2, speak, popup 5, popup 22, msg 11 | unverified | handler ran, branch not taken; calls 1 |
| `ParchArgent.IsTaken` | popup 19, activate | works | covered; calls 1 |
| `ParchEdwardSpeak.IsTaken` | obj+ 1, obj✓ 0, msg 14 | works | covered; calls 1 |
| `ParchFilsEdward.IsTaken` | obj+ 2, obj✓ 1, popup 11, global 1 | works | covered; calls 1 |
| `TutGrimper.IsTaken` | msg 0×2, popup 12 | works | covered; calls 1 |
| `TutGetObject.IsTaken` | popup 15, popup 17, activate | works | covered; calls 1 |
| `BeggarWorman.IsTaken` | obj+ 3, msg 0×2, msg 3, popup 4 | works | covered; calls 1 |
| `BeggarHaldric.IsTaken` | obj+ 4, msg 0×2, popup 7 | works | covered; calls 1 |
| `Beggarpatch01.IsTaken` | patch, activate, msg 0×2, popup 20 | partial (3/5) | some branches not taken; calls 1 |
| `TutOpenSalle.IsTaken` | msg 0×2, msg 7 | unverified | handler ran, branch not taken; calls 1 |
| `ArrowsAtEnd.IsTaken` | activate | works | covered; calls 1 |
| `PoorManScroll.IsTaken` | activate, speak, popup 3 | works | covered; calls 1 |
| `ZP06Sud.EnterZone` | msg 6 | works | covered; calls 17 |
| `ZP06Est.EnterZone` | msg 6 | unverified | handler ran, branch not taken; calls 5 |
| `ZP03TourOuest.EnterZone` | msg 3 | works | covered; calls 1 |
| `ZP01TourPtLevis.EnterZone` | patch, activate | works | covered; calls 2 |
| `ZP04CentralBas.EnterZone` | patch, activate, door×2 | works | covered; calls 1 |
| `ZP07Bas.EnterZone` | msg 7 | works | covered; calls 1 |
| `ZP07Haut.EnterZone` | msg 7 | unverified | handler ran, branch not taken; calls 16 |
| `ZP05GdSalle.EnterZone` | msg 5 | works | covered; calls 2 |
| `ZP09EscalierBas.EnterZone` | patch, activate×2 | unverified | handler ran, branch not taken; calls 1 |
| `ZP09EscalierHaut.EnterZone` | patch, activate×2 | unverified | handler ran, branch not taken; calls 10 |
| `EdwardZone.EnterZone` | msg 0×2, popup 18 | works | covered; calls 2 |
| `persecutionZone.ExitZone` | global 1, msg 1 | unverified | handler ran, branch not taken; calls 7 |

#### H02 Nottingham — `H02_Not_EC`

Explorer: **no outcome**; objectives added 7, distinct completed 5; popups 14; dialogues —; script scroll hint popups 4/5 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×50, patch, door×8 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0, obj+ 0, obj+ 1 | works | covered; calls 1 |
| `StartUp.Hourglass` | activate×2, door×2, obj✓ 7, global 1, popup 2, obj✓ 3, global 0 | partial (1/9) | some branches not taken; calls 667 |
| `StartUp.CheckVictoryCondition` | #253 27, #210 25, #253 26, endstate 1 | partial (3/4) | some branches not taken; calls 223 |
| `StartUp.ProcessMessage` | unlockAI×3, SetAIState 1, activate×32, deactivate×2, obj✓ 0, obj✓ 2, obj+ 4, global 1, door×7, patch×3 | partial (40/52), **SetAIState ignored** | B4: AI state write discarded; calls 169 |
| `mecanisme_herse.ActivatedBySword` | patch×2 | works | covered; calls 3 |
| `TG_Corps.ActivatedByHand` | obj✓ 5, popup 17, msg 100 | partial (2/3) | some branches not taken; calls 1 |
| `Vill_Arthur__4__.ReachPoint` | SetAIState 7, msg 0 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 36 |
| `VN_Off01__0__.ReachPoint` | SetAIState 7, msg 0×3 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 115 |
| `VN_Off01_ChangeState__0__.ReachPoint` | path | not reached | handler never ran; calls 0 |
| `Debut.IsTaken` | global 1, popup 7, obj+ 5, obj+ 6 | works | covered; calls 1 |
| `_2_Beauf1.IsTaken` | popup 5, msg 1, msg 4, msg 0, obj+ 7 | works | covered; calls 1 |
| `_1_Show_Mend2.IsTaken` | msg 1, msg 3, msg 0 | works | covered; calls 1 |
| `_0_Marian_Maison.IsTaken` | popup 14, obj+ 8 | works | covered; calls 1 |
| `_0_Marian_Dinner.IsTaken` | popup 16, msg 1×2, msg 3002, msg 0, obj✓ 8 | works | covered; calls 1 |
| `_0_Eglise.IsTaken` | popup 11, msg 1, msg 3000, msg 0, obj✓ 1, obj✓ 9, obj✓ 8, obj+ 2 | works | covered; calls 1 |
| `_1_Tuck.IsTaken` | popup 15, msg 1, msg 2, msg 0, obj+ 3 | works | covered; calls 1 |
| `prison_entree01.EnterZone` | msg 3001 | works | covered; calls 28 |
| `prison_entree02.EnterZone` | msg 3001 | unverified | handler ran, branch not taken; calls 38 |
| `prison02.EnterZone` | patch, activate×4, door×4, unlockAI | works | covered; calls 23 |
| `tour_herse.EnterZone` | patch, activate×4 | works | covered; calls 61 |
| `Ramene_Maison.EnterZone` | activate, obj✓ 6, popup 9, unlockAI | unverified | handler ran, branch not taken; calls 21 |
| `Confessionnal.EnterZone` | msg 1, msg 0×3, dialog 0, popup 3, popup 4 | partial (2/7) | some branches not taken; calls 20 |
| `Indication_Tuck.EnterZone` | popup 1, obj+ 3 | works | covered; calls 21 |
| `Zone_de_sortie_OUEST.EnterZone` | global | works | covered; calls 156 |
| `Zone_de_sortie_OUEST.ExitZone` | global | works | covered; calls 158 |
| `Zone_de_sortie_EST.EnterZone` | global | works | covered; calls 170 |
| `Zone_de_sortie_EST.ExitZone` | global | works | covered; calls 160 |
| `Zone_de_sortie_NORD.EnterZone` | global | works | covered; calls 64 |
| `Zone_de_sortie_NORD.ExitZone` | global | works | covered; calls 62 |
| `Zone_de_sortie_Ouest2.EnterZone` | global | works | covered; calls 20 |
| `Zone_de_sortie_Ouest2.ExitZone` | global | works | covered; calls 15 |

#### H03 Derby — `H03_Der_MK`

Explorer: **Victory at 648 s (after all PCs were placed in sector 25 )**; objectives added 4, distinct completed 4; popups 7; dialogues 0, 1; script scroll hint popups 2/2 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.ActivateNPC` | deactivate, unlockAI, activate | works | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×25, door, patch×3, activate | works | covered; calls 1 |
| `StartUp.PostInitialize` | obj+ 0, obj+ 3, unlockAI×7 | partial (8/9) | some branches not taken; calls 1 |
| `StartUp.CheckHQStatus` | popup 10, dialog 0, dialog 1, obj✓ 0, obj+ 1, obj✓ 1, obj+ 2, obj+ 4, obj✓ 4, endstate 1×2, activate, endstate 0 | partial | script-internal function (CALL); calls 0 |
| `StartUp.CheckPrison` | popup 2, path, SetAIState 1, unlockAI, obj✓ 3 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 0 |
| `StartUp.Hourglass` | obj✓ 4, popup 9, deactivate, activate | partial (2/4) | some branches not taken; calls 649 |
| `StartUp.CheckVictoryCondition` | obj✓ 2, endstate 0 | works | covered; calls 217 |
| `StartUp.ProcessMessage` | patch×4, activate×27, msg 10×2, patch-, door×4, msg 3, deactivate×2, SetAIState 7×2, msg 4×2, popup 3, popup 5×2, popup 4, popup 6×2, msg 9, unlockAI×2, path | partial (32/55), **SetAIState ignored** | B4: AI state write discarded; calls 263 |
| `__mecanisme01__.ActivatedBySword` | patch×2 | works | covered; calls 3 |
| `pont_levis02.ActivatedByArrow` | patch | works | covered; calls 3 |
| `Enfant_malade_target.ActivatedByHeal` | msg 8 | works | covered; calls 1 |
| `TargetEcouter_manger.ActivatedByListenable` | msg 3002 | not reached | handler never ran; calls 0 |
| `Prince_Jean__SCRIPT_IMPORTANT_WP_20__19__.ReachPoint` | unlockAI×3, path×16 | works | covered; calls 1 |
| `Prince_Jean__SCRIPT_IMPORTANT_WP_20__20__.ReachPoint` | popup 0, msg 11 | works | covered; calls 1 |
| `Chevalier__0__.ReachPoint` | SetAIState 7, msg 4 | not reached, **SetAIState ignored** | B4: AI state write discarded; calls 0 |
| `Civ_02__10__.ReachPoint` | unlockAI | works | covered; calls 45 |
| `Civ_03__14__.ReachPoint` | unlockAI | works | covered; calls 23 |
| `Ouvrier01__0__.ReachPoint` | unlockAI | works | covered; calls 70 |
| `Ouvrier01__6__.ReachPoint` | unlockAI | works | covered; calls 70 |
| `Ouvrier02__0__.ReachPoint` | unlockAI | works | covered; calls 85 |
| `Ouvrier02__1__.ReachPoint` | unlockAI | works | covered; calls 171 |
| `Ouvrier02__2__.ReachPoint` | unlockAI | works | covered; calls 86 |
| `Ouvrier03__0__.ReachPoint` | unlockAI | works | covered; calls 51 |
| `Ouvrier03__10__.ReachPoint` | unlockAI | works | covered; calls 52 |
| `Enfant_malade.IsTaken` | msg 7 | works | covered; calls 1 |
| `Scroll_scepter_patch.IsTaken` | msg 3002 | works | covered; calls 1 |
| `Scroll_patch_central.IsTaken` | msg 3000 | works | covered; calls 1 |
| `Scroll_treffle.IsTaken` | msg 12 | works | covered; calls 1 |
| `ouverture.EnterZone` | msg 3002 | works | covered; calls 67 |
| `ouverture.ExitZone` | msg 3002 | works | covered; calls 67 |
| `ouverture01.EnterZone` | msg 3000 | works | covered; calls 67 |
| `ouverture* ×2.EnterZone` | msg 3000 | unverified | handler ran, branch not taken; calls 75 |
| `ouverture* ×2.EnterZone` | msg 3003 | works | covered; calls 62 |
| `ouverture01.EnterZone` | msg 3001 | works | covered; calls 61 |
| `ouverture02.EnterZone` | msg 3001 | unverified | handler ran, branch not taken; calls 99 |
| `Zone_espionnage.EnterZone` | msg 0 | works | covered; calls 27 |
| `Zone_espionnage.ExitZone` | msg 0 | works | covered; calls 20 |
| `Oubliette.EnterZone` | msg 5 | works | covered; calls 15 |
| `Oubliette.ExitZone` | msg 6 | works | covered; calls 15 |

#### H04 Leicester — `H04_Lei_VL`

Explorer: **Victory at 765 s (after all PCs were placed in sector 28 )**; objectives added 6, distinct completed 5; popups 8; dialogues 0, 1; script scroll hint popups 1/1 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×25, door×2, obj+ 7, obj+ 3, obj+ 6 | partial (29/30) | some branches not taken; calls 1 |
| `StartUp.PostInitialize` | obj+ 0, obj+ 1, avail, popup 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | speak, path×5, global 1 | works | covered; calls 766 |
| `StartUp.CheckVictoryCondition` | endstate 1, global 2, endstate 0, global 0, global 1 | partial (3/5) | some branches not taken; calls 256 |
| `StartUp.ProcessMessage` | patch×8, door×2, activate×20, unlockAI×9, path×3, msg 8, dialog 1, msg 0, msg 12 | partial (31/46) | some branches not taken; calls 71 |
| `paysanNord01.FilterAIEvent` | path | **broken** | B3: FilterAIEvent never dispatched; calls 0 |
| `mecanisme_pont_levis* ×3.ActivatedBySword` | msg 0, patch×2 | works | covered; calls 9 |
| `BookDessription.IsTaken` | popup 5, obj✓ 4, obj+ 5 | works | covered; calls 1 |
| `RanulphP01.IsTaken` | msg 0×2, popup 3, msg 6 | works | covered; calls 1 |
| `Orangep01.IsTaken` | patch, obj+ 4, msg 0×2, popup 4, msg 3 | works | covered; calls 1 |
| `RanulphSaysOrange.IsTaken` | patch, obj+ 4, msg 0×2, popup 4, msg 3 | works | covered; calls 1 |
| `ScrollMariPerdu.IsTaken` | obj✓ 6, speak, popup 6, popup 9 | partial (3/4) | some branches not taken; calls 1 |
| `ScrollMariSauve.IsTaken` | obj✓ 3, speak×2, popup 1, unlockAI×2, activate | works | covered; calls 1 |
| `parchOfficier.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `parchPatrouilleSE.IsTaken` | msg 0×2 | unverified | handler ran, branch not taken; calls 1 |
| `parchPatrouilleSW.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `parchPatrouileurremparts.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `parchTourPontLevis.IsTaken` | msg 0×2, msg 2 | unverified | handler ran, branch not taken; calls 1 |
| `PMCRempartSW.IsTaken` | msg 0×2, msg 2 | unverified | handler ran, branch not taken; calls 1 |
| `pMCNESoldiers.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `Patch08GdSlRanulph.EnterZone` | msg 8 | works | covered; calls 20 |
| `Patch08GdSlRanulph02.EnterZone` | msg 8 | unverified | handler ran, branch not taken; calls 43 |
| `Patch06RanulphChamber.EnterZone` | msg 6 | works | covered; calls 20 |
| `Patch07Tourranulph.EnterZone` | msg 7 | works | covered; calls 42 |
| `Patch03Salleprison.EnterZone` | msg 3 | works | covered; calls 29 |
| `Patch03SallaPrisonBehind.EnterZone` | msg 3 | works | covered; calls 20 |
| `patch04PrisonHaut.EnterZone` | msg 4 | works | covered; calls 20 |
| `Patch02TEptlevis02.EnterZone` | msg 2 | works | covered; calls 30 |
| `Patch02TEptlevis01.EnterZone` | msg 2 | unverified | handler ran, branch not taken; calls 28 |
| `Patch02TEescalier.EnterZone` | msg 2 | unverified | handler ran, branch not taken; calls 22 |
| `Patch02TERempart.EnterZone` | msg 2 | unverified | handler ran, branch not taken; calls 22 |
| `patch01PtLevis01.EnterZone` | msg 1 | works | covered; calls 25 |
| `Patch01PtLevis* ×2.EnterZone` | msg 1 | unverified | handler ran, branch not taken; calls 99 |
| `debug.EnterZone` | unlockAI×2 | unverified | handler ran, branch not taken; calls 43 |
| `EnterRanulphZone.EnterZone` | obj+ 2, obj✓ 0, obj✓ 1, global 1, msg 0, dialog 0, msg 11, popup 2 | works | covered; calls 43 |

#### H05 Lincoln — `H05_Lin_EC`

**B3:** the crossbowmen's filter and the event-31 'FuiteGuy' cut-scene trigger never run.

Explorer: **Victory at 555 s**; objectives added 2, distinct completed 3; popups 7; dialogues 0, 1; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×38, door×7, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | obj+ 0, popup 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | patch, door, obj✓ 2, global 0 | partial (2/4) | some branches not taken; calls 556 |
| `StartUp.CheckVictoryCondition` | obj✓ 1, #253 28, endstate 1 | partial (2/3) | some branches not taken; calls 186 |
| `StartUp.ProcessMessage` | unlockAI×12, msg 0×2, dialog 1, msg 16×4, popup 1, msg 11, deactivate×4, activate×36, patch×8, door×11 | works | covered; calls 214 |
| `J_Arbalet* ×2.HandleEvent` | msg 17 | not reached | handler never ran; calls 0 |
| `J_Arbalet* ×2.FilterAIEvent` | msg 17 | **broken** | B3: FilterAIEvent never dispatched; calls 0 |
| `mecanisme_pont_levis.ActivatedBySword` | patch×2 | works | covered; calls 3 |
| `_0_Godwin.IsTaken` | popup 3, msg 0×2, msg 2 | works | covered; calls 1 |
| `_1_Guisbourne.IsTaken` | msg 0×2, msg 18 | unverified | handler ran, branch not taken; calls 1 |
| `_5_GroupeSoldat.IsTaken` | msg 0×2, msg 19 | works | covered; calls 1 |
| `LA_Parch_Prison_Archer.IsTaken` | popup 5, global, unlockAI, activate | works | covered; calls 1 |
| `LA_Parch_Garden.IsTaken` | popup 5, global, unlockAI, activate | works | covered; calls 1 |
| `LA_Parch_Arm.IsTaken` | popup 5, global, unlockAI, activate | works | covered; calls 1 |
| `LA_Parch_Cour.IsTaken` | popup 5, global, unlockAI, activate | works | covered; calls 1 |
| `Parch_Amulet.IsTaken` | popup 2, activate | works | covered; calls 1 |
| `Godwin_Liberation.IsTaken` | dialog 0, global 1, obj✓ 0, obj+ 1, path, popup 6 | partial (5/6) | some branches not taken; calls 1 |
| `LA_Parch_Indic.IsTaken` | popup 4, obj+ 2, msg 0×2, msg 12, msg 13, msg 14, msg 15 | works | covered; calls 1 |
| `Godwin_Indic_Aide.IsTaken` | popup 7, msg 0×2 | works | covered; calls 1 |
| `Geoles.EnterZone` | msg 2 | works | covered; calls 16 |
| `Barraque.EnterZone` | msg 3 | works | covered; calls 21 |
| `PontLevisTour01.EnterZone` | msg 1 | works | covered; calls 23 |
| `SousTerasse* ×2.EnterZone` | msg 4 | works | covered; calls 109 |
| `Chambre* ×2.EnterZone` | msg 7 | works | covered; calls 30 |
| `Manger01.EnterZone` | msg 9, msg 5 | works | covered; calls 35 |
| `Donjon01.EnterZone` | msg 6 | works | covered; calls 54 |
| `Escalier* ×2.EnterZone` | msg 9 | works | covered; calls 108 |
| `Declanche_Fuite.EnterZone` | msg 17 | works | covered; calls 57 |

#### H07 Nottingham (Silver Arrow) — `H07_Not_MK`

Explorer: **Victory at 819 s (after all PCs were placed in sector 57 Some("Zone_sortie_nord_8000088b"))**; objectives added 8, distinct completed 7; popups 10; dialogues 0, 1; script scroll hint popups 2/2 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.InitializeEricStuff` | deactivate×10 | works | script-internal function (CALL); calls 0 |
| `StartUp.InitializeFarmer` | deactivate | works | script-internal function (CALL); calls 0 |
| `StartUp.InitializeBeauf` | deactivate×4 | works | script-internal function (CALL); calls 0 |
| `StartUp.InitializePCs` | deactivate | works | script-internal function (CALL); calls 0 |
| `StartUp.InitializeDoors` | door×4 | works | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | msg 0, deactivate×9, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | msg 1 | works | covered; calls 1 |
| `StartUp.RefreshPatches` | door×2 | not reached | script-internal function (CALL); calls 0 |
| `StartUp.Hourglass` | activate×6, msg 38, obj✓ 8, path×8, msg 37, obj✓ 7 | partial (9/18) | some branches not taken; calls 820 |
| `StartUp.CheckVictoryCondition` | endstate 0×2, obj✓ 6 | partial (2/3) | some branches not taken; calls 274 |
| `StartUp.RecordCrowdCheers` | speak×9 | works | script-internal function (CALL); calls 0 |
| `StartUp.PushBackCrowd` | unlockAI | works | script-internal function (CALL); calls 0 |
| `StartUp.CivilianCassos` | unlockAI, path×20 | not reached | script-internal function (CALL); calls 0 |
| `StartUp.LockNPCAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.AlertSoldier` | path, SetAIState 7, msg 0 | not reached, **SetAIState ignored** | B4: AI state write discarded; calls 0 |
| `StartUp.AlertReserveSoldier` | path | not reached | script-internal function (CALL); calls 0 |
| `StartUp.AlertBeforeDuel` | msg 20 | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ProcessMessage` | door×4, patch×3, activate×18, obj+ 0, popup 0, msg 2, obj✓ 0, obj+ 1, msg 36, msg 4, speak×16, path×12, msg 9, msg 10, msg 11, dialog 0, obj✓ 1, obj+ 2, dialog 2, msg 7, msg 12, msg 13, msg 14, msg 15, msg 21, unlockAI×10, popup 13, SetAIState 7, msg 17, msg 34, SetAIState 1, SetAIState 3, obj✓ 2, obj+ 6, obj+ 3, msg 26, dialog 1, obj✓ 3, obj+ 5, obj+ 4, joins gang×3, popup 2, obj✓ 5, popup 3, obj✓ 4, popup 4, deactivate×2, msg 39, obj✓ 9, popup 11, popup 8, obj+ 7, obj+ 8, obj+ 9 | partial (69/114), **SetAIState ignored** | B4: AI state write discarded; calls 148 |
| `Robin.ActionChange` | msg 19, msg 33, speak | unverified | handler ran, branch not taken; calls 965 |
| `Sheriff.ActionChange` | speak, msg 6 | unverified | handler ran, branch not taken; calls 61 |
| `mecanisme_herse.ActivatedBySword` | patch×2 | not reached | handler never ran; calls 0 |
| `Target_concours_* ×3.ActivatedByArrow` | msg 3 | works | covered; calls 9 |
| `Homme_au_Pilori.ActivatedByApple` | msg 35 | not reached | handler never ran; calls 0 |
| `Homme_au_Pilori.ActivatedByHand` | msg 31 | works | covered; calls 1 |
| `Fleche_d_argent.ActivatedByHand` | deactivate | works | covered; calls 1 |
| `Sheriff__23__.ReachPoint` | msg 5×2 | works | covered; calls 1 |
| `Patrouille_cour_init__0__.ReachPoint` | path | not reached | handler never ran; calls 0 |
| `Client__14__.ReachPoint` | unlockAI | works | covered; calls 21 |
| `Client__17__.ReachPoint` | path | works | covered; calls 21 |
| `Client__32__.ReachPoint` | path | works | covered; calls 21 |
| `Beauf_info.IsTaken` | msg 38, popup | works | covered; calls 1 |
| `Church_info_sword.IsTaken` | msg 3000, msg 37 | works | covered; calls 1 |
| `Stocks_info.IsTaken` | popup 10, msg 39 | works | covered; calls 1 |
| `Fisc_info.IsTaken` | msg 40×6 | works | covered; calls 1 |
| `Church_info_deblip.IsTaken` | msg 3000 | works | covered; calls 1 |
| `eglise01.EnterZone` | msg 3000 | works | covered; calls 51 |
| `eglise02.EnterZone` | msg 3000 | unverified | handler ran, branch not taken; calls 44 |
| `Arena.ExitZone` | msg 16 | works | covered; calls 27 |
| `DialogPaysanA.EnterZone` | msg 0 | works | covered; calls 19 |
| `DialogPaysanB.EnterZone` | msg 0 | works | covered; calls 12 |
| `DialogPaysanC.EnterZone` | msg 0 | works | covered; calls 49 |
| `DIalogMarianne.EnterZone` | msg 22 | works | covered; calls 11 |
| `TravailChamp.EnterZone` | unlockAI | works | covered; calls 1130 |
| `Zone_sortie_nord.EnterZone` | msg 30, msg 28 | works | covered; calls 86 |
| `Zone_sortie_nord.ExitZone` | msg 29, msg 27 | works | covered; calls 82 |
| `Zone_de_sortie_sud.EnterZone` | msg 30, msg 28 | works | covered; calls 48 |
| `Zone_de_sortie_sud.ExitZone` | msg 29, msg 27 | works | covered; calls 48 |
| `Zone_de_sortie_ouest.EnterZone` | msg 30, msg 28 | works | covered; calls 15 |
| `Zone_de_sortie_ouest.ExitZone` | msg 29, msg 27 | works | covered; calls 15 |
| `Zone_de_sortie_sud_ouest.EnterZone` | msg 30, msg 28 | works | covered; calls 14 |
| `Zone_de_sortie_sud_ouest.ExitZone` | msg 29, msg 27 | works | covered; calls 14 |

#### H09 Nottingham — `H09_Not_VL`

Explorer: **Victory at 759 s (after all PCs were placed in sector 18 )**; objectives added 6, distinct completed 6; popups 11; dialogues —; script scroll hint popups 1/1 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×42, door×8 | works | covered; calls 1 |
| `StartUp.PostInitialize` | obj+ 0, popup 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | door×2, path×6, global 5, obj✓ 7 | partial (8/10) | some branches not taken; calls 760 |
| `StartUp.ProcessMessage` | door×14, patch×4, activate×16, unlockAI×6 | works | covered; calls 26 |
| `mecanisme_herse.ActivatedBySword` | patch×2 | works | covered; calls 3 |
| `PaysanPilori.ActivatedByHand` | activate×2, deactivate, popup 7 | works | covered; calls 1 |
| `ParchPrisonSud.IsTaken` | popup 2, msg 3001 | works | covered; calls 1 |
| `ParchPrisonNord.IsTaken` | popup 2, msg 1 | works | covered; calls 1 |
| `NoticeParch.IsTaken` | popup 3, obj+ 3, obj+ 4 | works | covered; calls 1 |
| `BeggarHereIsTheTraitorParch.IsTaken` | obj+ 3, obj+ 4, obj✓ 4, msg 0×2, popup 4 | works | covered; calls 1 |
| `TraitorSpeaksParch.IsTaken` | popup 5, activate, obj✓ 3, obj✓ 4, msg 0×2 | works | covered; calls 1 |
| `Sigilparch.IsTaken` | popup 9, obj✓ 5, obj+ 6 | works | covered; calls 1 |
| `BeggarRegaliaParch.IsTaken` | popup 8, obj+ 5 | works | covered; calls 1 |
| `SheriffIsOutparch.IsTaken` | msg 0×2, popup 10 | works | covered; calls 1 |
| `PiloriParch.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `SudEstEgliseParch.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `HighOnTheTower.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `ParchEatingSoldiers.IsTaken` | activate×2, msg 0×2 | works | covered; calls 1 |
| `ParchCloverKnight.IsTaken` | activate, msg 0×2 | works | covered; calls 1 |
| `ParchApples.IsTaken` | activate×2, msg 0×2 | works | covered; calls 1 |
| `CourChateauparch.IsTaken` | activate, msg 0×2 | works | covered; calls 1 |
| `chateau_entree01.EnterZone` | msg 3002 | works | covered; calls 19 |
| `chateau_entree02.EnterZone` | msg 3002 | unverified | handler ran, branch not taken; calls 19 |
| `eglise01.EnterZone` | msg 3000 | works | covered; calls 37 |
| `eglise02.EnterZone` | msg 3000 | unverified | handler ran, branch not taken; calls 19 |
| `prison_entree01.EnterZone` | msg 3001 | works | covered; calls 210 |
| `prison_entree02.EnterZone` | msg 3001 | unverified | handler ran, branch not taken; calls 45 |
| `prison02.EnterZone` | msg 1 | works | covered; calls 54 |
| `tour_herse.EnterZone` | patch, activate×2 | works | covered; calls 45 |
| `PrisonSudZone.EnterZone` | deactivate×2, activate×4, unlockAI, global 1, obj✓ 0, obj+ 1, global 3, obj✓ 1, obj+ 7, popup 11 | partial (6/14) | some branches not taken; calls 21 |
| `PrisonNordZone.EnterZone` | deactivate×2, activate×4, unlockAI, global 2, obj✓ 0, obj+ 1, global 3, obj✓ 1, obj+ 7, popup 11 | partial (8/14) | some branches not taken; calls 64 |
| `ZonePaysanfree.ExitZone` | unlockAI, path | works | covered; calls 22 |
| `MarianitemZone.EnterZone` | activate×2 | works | covered; calls 21 |

#### H10 York — `H10_Yor_VL`

**B2:** the mission is lost when the duel starts.

Explorer: **Defeat at 435 s**; objectives added 5, distinct completed 3; popups 10; dialogues 0, 1; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×45, patch×3, door×4, obj+ 7, obj+ 0 | partial (52/54) | some branches not taken; calls 1 |
| `StartUp.PostInitialize` | popup 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | activate×3, global 3, obj✓ 2, obj+ 3, dialog 2, msg 4, global 1, popup 14, obj✓ 4 | unverified | handler ran, branch not taken; calls 440 |
| `StartUp.CheckVictoryCondition` | #253 26, #253 25, endstate 1 | **broken** | B2: entering DuelZone makes the other PCs unavailable (#38); engine #253 skips unavailable PCs, so the 25/26 check fails → defeat at the duel start; calls 147 |
| `StartUp.ProcessMessage` | popup 16, msg 0, avail, unlockAI×5, global 4, obj✓ 3, global 5, endcheck, patch×4, msg 101, door×6, activate×15 | partial (31/38) | some branches not taken; calls 49 |
| `mecanisme.ActivatedBySword` | msg 5, patch×2 | works | covered; calls 2 |
| `AllanParch.IsTaken` | obj✓ 0, obj+ 1, global 1, msg 0×2, popup 8, msg 100, msg 6 | works | covered; calls 1 |
| `SpyParch.IsTaken` | obj✓ 1, obj+ 2, global 2, msg 0×2, dialog 0 | works | covered; calls 1 |
| `SpyParchEst.IsTaken` | obj✓ 1, obj+ 2, global 2, msg 0×2, dialog 0 | unverified | handler ran, branch not taken; calls 1 |
| `SecretParch.IsTaken` | msg 0×2, popup 11, door | works | covered; calls 1 |
| `CrownParch.IsTaken` | activate, popup 12, obj+ 6, obj✓ 5 | partial (3/4) | some branches not taken; calls 1 |
| `ChurchmoneyParch.IsTaken` | activate, popup 13, obj✓ 5 | partial (2/3) | some branches not taken; calls 1 |
| `RevealHideAwaysInChurch.IsTaken` | popup 15, obj+ 5 | works | covered; calls 1 |
| `Bad* ×2.IsTaken` | popup, global | works | covered; calls 2 |
| `Good01.IsTaken` | popup 5, activate, obj✓ 7 | works | covered; calls 1 |
| `ZparchPatrouilleSud.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `ZPBraseroSud.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `ZPBraseroPortesEst.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `ZPBrasero3.IsTaken` | msg 0×2 | unverified | handler ran, branch not taken; calls 1 |
| `ZPDevantChateau.IsTaken` | msg 0×2 | unverified | handler ran, branch not taken; calls 1 |
| `ZPInChateau.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `Applemarketparch.IsTaken` | activate | works | covered; calls 1 |
| `GigotPArch.IsTaken` | activate | works | covered; calls 1 |
| `tavernaleParch.IsTaken` | activate | works | covered; calls 1 |
| `RoofArrowsParch.IsTaken` | activate | works | covered; calls 1 |
| `SouthCloverparch.IsTaken` | activate | works | covered; calls 1 |
| `PlantMarketParch.IsTaken` | activate | works | covered; calls 1 |
| `NorthCloverParch.IsTaken` | activate | works | covered; calls 1 |
| `ArgetnCourparch.IsTaken` | activate×2 | works | covered; calls 1 |
| `chateau_entree.EnterZone` | patch | works | covered; calls 48 |
| `chateau_piece_discussion.EnterZone` | msg 100, unlockAI | unverified | handler ran, branch not taken; calls 17 |
| `chateau_piece_discussion2.EnterZone` | msg 100, unlockAI | partial (1/2) | some branches not taken; calls 36 |
| `chateau_piece02.EnterZone` | msg 101 | works | covered; calls 49 |
| `eglise_entree.EnterZone` | msg 102 | works | covered; calls 10 |
| `DuelZone.EnterZone` | msg 0, avail, dialog 1, unlockAI | works → triggers B2 | RecordCharacterAvailable(0) on every other PC, then defeat 1 s later; calls 22 |
| `ZoneOnlyRobin* ×2.EnterZone` | obj+ 4, global 0, msg 0×2, popup, speak | partial (4/6) | some branches not taken; calls 11 |
| `EndZoneEst.EnterZone` | popup 2, popup 4, popup 3, msg 1 | partial (1/4) | some branches not taken; calls 5 |
| `EndZoneSud.EnterZone` | popup 2, popup 4, popup 3, msg 1 | partial (1/4) | some branches not taken; calls 22 |
| `ZoneDebugDuel.ExitZone` | unlockAI | works | covered; calls 27 |

#### H12 Nottingham — `H12_Not_MP`

Explorer: **no outcome**; objectives added 3, distinct completed 2; popups 16; dialogues 0; script scroll hint popups 7/7 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAIEverybody` | unlockAI×8 | not reached | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | door×8, deactivate×55, obj+ 0, msg 777 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0 | works | covered; calls 1 |
| `StartUp.ArcherShoot` | unlockAI | works | script-internal function (CALL); calls 0 |
| `StartUp.Hourglass` | activate×5, path×2, unlockAI, msg 55555, door×2 | partial (3/11) | some branches not taken; calls 868 |
| `StartUp.ProcessMessage` | dialog 1, msg 888, msg 55554, path×3, unlockAI×8, global 1, enter, door×10, patch×3, activate×16 | partial (38/45) | some branches not taken; calls 25 |
| `mecanisme_herse.ActivatedBySword` | patch×2, global 1, path, unlockAI×9 | works | covered; calls 3 |
| `Target.Magie` | activate×5 | works | script-internal function (CALL); calls 0 |
| `Maison01_duty__19__.ReachPoint` | unlockAI | works | covered; calls 18 |
| `Maison01_duty__20__.ReachPoint` | unlockAI | works | covered; calls 25 |
| `Maison01_duty__25__.ReachPoint` | unlockAI | works | covered; calls 15 |
| `Officier_GardeRapprochee__1__.ReachPoint` | unlockAI×3 | works | covered; calls 44 |
| `Cavalier01__20__.ReachPoint` | msg 777 | works | covered; calls 7 |
| `Arc_SouthRoad__6__.ReachPoint` | unlockAI, global 0 | works | covered; calls 8 |
| `Off_SouthRoad__0__.ReachPoint` | msg 2222, msg 1111 | works | covered; calls 7 |
| `OfficierNoir__3__.ReachPoint` | path×8, unlockAI×8 | not reached | handler never ran; calls 0 |
| `Noir__0__.ReachPoint` | path×8 | not reached | handler never ran; calls 0 |
| `Jardinier02__3__.ReachPoint` | unlockAI | works | covered; calls 26 |
| `Jardinier02__4__.ReachPoint` | unlockAI | works | covered; calls 26 |
| `Jardinier02__5__.ReachPoint` | unlockAI | works | covered; calls 26 |
| `Jardinier02__6__.ReachPoint` | unlockAI | works | covered; calls 26 |
| `Enfant06__0__.ReachPoint` | unlockAI | works | covered; calls 24 |
| `Enfant06__4__.ReachPoint` | unlockAI | works | covered; calls 49 |
| `Enfant06__7__.ReachPoint` | unlockAI | works | covered; calls 49 |
| `Enfant06__11__.ReachPoint` | unlockAI | works | covered; calls 25 |
| `Thomas__0__.ReachPoint` | unlockAI | not reached | handler never ran; calls 0 |
| `Luke02__6__.ReachPoint` | msg 3333 | not reached | handler never ran; calls 0 |
| `MendiantScroll01.IsTaken` | obj✓ 3, popup 2 | works | covered; calls 1 |
| `MendiantScroll02.IsTaken` | obj+ 4, popup 3 | works | covered; calls 1 |
| `MendiantScroll03.IsTaken` | obj+ 1, popup 4 | works | covered; calls 1 |
| `Kent.IsTaken` | popup 7, global 1, unlockAI | partial (2/3) | some branches not taken; calls 1 |
| `AppleGoadVieux.IsTaken` | obj✓ 1, unlockAI, global 1, popup 12 | works | covered; calls 1 |
| `Luke.IsTaken` | popup 16, global 1 | works | covered; calls 1 |
| `chateau_entree01.EnterZone` | msg 3002 | works | covered; calls 36 |
| `chateau_entree02.EnterZone` | msg 3002 | unverified | handler ran, branch not taken; calls 84 |
| `eglise01.EnterZone` | msg 3000 | works | covered; calls 20 |
| `eglise02.EnterZone` | msg 3000 | unverified | handler ran, branch not taken; calls 20 |
| `prison_entree01.EnterZone` | msg 3001 | works | covered; calls 32 |
| `prison_entree02.EnterZone` | msg 3001, global 0 | partial (1/2) | some branches not taken; calls 25 |
| `prison02.EnterZone` | patch, activate×12, door×4, unlockAI×9 | works | covered; calls 44 |
| `tour_herse.EnterZone` | patch, activate×2, global 0 | works | covered; calls 62 |
| `Duel.EnterZone` | dialog 0, unlockAI | works | covered; calls 21 |
| `RobinOnly.EnterZone` | unlockAI×2 | works | covered; calls 29 |
| `Piege.EnterZone` | unlockAI×6 | works | covered; calls 29 |
| `AppelgoadJeune.EnterZone` | popup 13 | works | covered; calls 35 |
| `AvantPiege.EnterZone` | popup 11 | works | covered; calls 29 |
| `Repousse_sheriff.EnterZone` | unlockAI×2 | works | covered; calls 21 |
| `Script_area00.EnterZone` | global 0 | works | covered; calls 46 |
| `Script_area01.EnterZone` | global 1 | works | covered; calls 46 |
| `Script_area02.EnterZone` | global 2 | works | covered; calls 46 |
| `Script_area03.EnterZone` | activate×15, global 7777 | works | covered; calls 46 |

#### S01 Nottingham (free Stuteley) — `S01_Not_VL`

Explorer: **Victory at 843 s (after all PCs were placed in sector 13 )**; objectives added 2, distinct completed 1; popups 21; dialogues 0; script scroll hint popups 22/22 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×37, door×8, obj+ 0 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | door×2, unlockAI×3, path×6 | partial (9/11) | some branches not taken; calls 844 |
| `StartUp.CheckVictoryCondition` | obj✓ 1 | unverified | handler ran, branch not taken; calls 282 |
| `StartUp.ProcessMessage` | obj✓ 0, obj+ 1, activate×25, deactivate×2, joins gang×2, dialog 0, msg 3×2, unlockAI×7, door×9, patch×3, path | works | covered; calls 21 |
| `PaysanSud.FilterAIEvent` | unlockAI | **broken** | B3: FilterAIEvent never dispatched; calls 0 |
| `mecanisme_herse.ActivatedBySword` | patch×2 | works | covered; calls 3 |
| `StuelyTarget.ActivatedByHand` | msg 0, popup 22 | partial (1/2) | some branches not taken; calls 1 |
| `MMaTarget.ActivatedBySword` | msg | works | covered; calls 1 |
| `MMbtarget.ActivatedBySword` | activate×4, msg | works | covered; calls 1 |
| `MMCTarget.ActivatedBySword` | activate×2, msg | works | covered; calls 1 |
| `GuillaumeBeggarParch.IsTaken` | msg 0×2, popup 13 | works | covered; calls 1 |
| `GuillaumeCloverParch.IsTaken` | popup 14, activate | works | covered; calls 1 |
| `HeyThereIsMoneyOnTheRoof.IsTaken` | activate | works | covered; calls 1 |
| `ShowThePrisonnerParch.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `ShowTheChrchEntrancePArch.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `ShowBlocNordParch.IsTaken` | msg 0×2 | works | covered; calls 1 |
| `TheCAstleIsclosed.IsTaken` | msg 0×2, popup 19 | works | covered; calls 1 |
| `chateau_entree01.EnterZone` | msg 3002 | works | covered; calls 19 |
| `chateau_entree02.EnterZone` | msg 3002 | unverified | handler ran, branch not taken; calls 16 |
| `eglise01.EnterZone` | msg 3000 | works | covered; calls 17 |
| `eglise02.EnterZone` | msg 3000 | unverified | handler ran, branch not taken; calls 46 |
| `prison_entree01.EnterZone` | msg 3001 | works | covered; calls 22 |
| `prison02.EnterZone` | patch, activate×2, door×4 | works | covered; calls 25 |
| `tour_herse.EnterZone` | patch, activate×2 | works | covered; calls 43 |
| `GSZone.EnterZone` | path | works | covered; calls 13 |

#### S02 Leicester (Will) — `S02_Lei_MP`

Explorer: **Victory at 1062 s (after all PCs were placed in sector 62 )**; objectives added 2, distinct completed 2; popups 11; dialogues 0; script scroll hint popups 5/5 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×56, obj+ 0, patch×2, door×5, msg 1003 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | msg 5, msg 1004×3 | partial (3/4) | some branches not taken; calls 1063 |
| `StartUp.CheckVictoryCondition` | #253 28, endstate 1, endstate 0, obj✓ 1 | partial (3/4) | some branches not taken; calls 355 |
| `StartUp.ProcessMessage` | msg 0×2, patch×7, door×4, activate×33, unlockAI×17 | partial (61/63) | some branches not taken; calls 37 |
| `Femme_officier.ProcessMessage` | msg 1003 | works | covered; calls 176 |
| `Beggarkiller* ×2.ProcessMessage` | unlockAI | unverified | handler ran, branch not taken; calls 308 |
| `Beggarkiller* ×3.FilterAIEvent` | path, global 0 | **broken** | B3: FilterAIEvent never dispatched; calls 0 |
| `Beggarkiller02.ProcessMessage` | unlockAI | works | covered; calls 132 |
| `Renfort01_Officier.ProcessMessage` | path | works | covered; calls 1 |
| `mecanisme_pont_levis* ×2.ActivatedBySword` | patch×2 | works | covered; calls 6 |
| `mecanisme_pont_levis03.ActivatedBySword` | msg 0×2, patch×2 | works | covered; calls 3 |
| `Officier_jaloux__0__.ReachPoint` | unlockAI | works | covered; calls 132 |
| `Officier_jaloux__1__.ReachPoint` | unlockAI | works | covered; calls 132 |
| `Aller_au_pont_levis__9__.ReachPoint` | path | not reached | handler never ran; calls 0 |
| `Aller_au_pont_levis_2__1__.ReachPoint` | path | not reached | handler never ran; calls 0 |
| `ParchmentAvantPrison.IsTaken` | msg 1005, popup 3, msg 7, msg 1006 | works | covered; calls 1 |
| `ParchmentWill.IsTaken` | popup 5, msg 4, msg 1006 | works | covered; calls 1 |
| `ParchmentEnfant.IsTaken` | popup 2, unlockAI, popup 7 | partial (2/3) | some branches not taken; calls 1 |
| `Patch08GdSlRanulph.EnterZone` | msg 8 | works | covered; calls 67 |
| `Patch08GdSlRanulph02.EnterZone` | msg 8 | unverified | handler ran, branch not taken; calls 101 |
| `Patch06RanulphChamber.EnterZone` | msg 6 | works | covered; calls 44 |
| `Patch07Tourranulph.EnterZone` | msg 7 | works | covered; calls 75 |
| `Patch03Salleprison.EnterZone` | msg 3 | works | covered; calls 52 |
| `Patch03SallaPrisonBehind.EnterZone` | msg 3 | unverified | handler ran, branch not taken; calls 47 |
| `patch04PrisonHaut.EnterZone` | msg 4 | works | covered; calls 43 |
| `Patch02TEptlevis02.EnterZone` | msg 2 | works | covered; calls 29 |
| `Patch02TEptlevis01.EnterZone` | msg 2 | unverified | handler ran, branch not taken; calls 31 |
| `Patch02TEescalier.EnterZone` | msg 2 | unverified | handler ran, branch not taken; calls 39 |
| `Patch02TERempart.EnterZone` | msg 2 | unverified | handler ran, branch not taken; calls 51 |
| `patch01PtLevis01.EnterZone` | msg 1 | works | covered; calls 56 |
| `Patch01PtLevis* ×2.EnterZone` | msg 1 | unverified | handler ran, branch not taken; calls 51 |
| `Zone_protection_coffre.EnterZone` | unlockAI×3 | works | covered; calls 71 |
| `Zone_mendiant.EnterZone` | popup 8 | works | covered; calls 52 |
| `Zone_mendiant.ExitZone` | popup 8 | unverified | handler ran, branch not taken; calls 52 |
| `Prison.EnterZone` | obj+ 1, obj✓ 0, global 1, activate×11, joins gang, door×2, dialog 0, msg 12345, enter×9, unlockAI×9, msg 1008, popup 9 | partial (38/39) | some branches not taken; calls 52 |
| `Script_area.EnterZone` | activate, unlockAI, path | works | covered; calls 42 |

#### S03 Forest (Little John) — `S03_FoB_MP`

Explorer: **Victory at 699 s (after all PCs were placed in sector 26 )**; objectives added 5, distinct completed 5; popups 11; dialogues 0, 1; script scroll hint popups 1/1 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Strike` | msg 1005 | not reached | script-internal function (CALL); calls 0 |
| `StartUp.FighterProcessMessage` | msg 1008 | not reached | script-internal function (CALL); calls 0 |
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.InitPatches` | patch×5 | works | script-internal function (CALL); calls 0 |
| `StartUp.InitHunters` | SetAIState 7×2 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 0 |
| `StartUp.InitHunted` | SetAIState 7 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 0 |
| `StartUp.InitPC` | avail | works | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×18, joins gang, obj+ 0 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0 | works | covered; calls 1 |
| `StartUp.CheckChase` | speak, path, global 0, global 1 | works | script-internal function (CALL); calls 0 |
| `StartUp.CheckPoorWomanFree` | global 1, speak | works | script-internal function (CALL); calls 0 |
| `StartUp.Hourglass` | global 1×2, obj✓ 2, speak×2, msg 200, msg 110, msg 111, msg 112, msg 106×2 | partial (10/11) | some branches not taken; calls 700 |
| `StartUp.CheckVictoryCondition` | endstate 0 | works | covered; calls 234 |
| `StartUp.ProcessMessage` | patch×2 | works | covered; calls 8 |
| `Hunted_3.ProcessMessage` | msg 101, msg 102×2, msg 103×2, msg 104 | works | covered; calls 124 |
| `YellowKnight.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `YellowKnight.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `YellowKnight.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `YellowKnight.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `YellowKnight.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `YellowKnight.tuage` | deactivate, confiscate | not reached | script-internal function (CALL); calls 0 |
| `YellowKnight.FilterAIEvent` | global 1 | **broken** | B3: FilterAIEvent never dispatched; calls 0 |
| `Hunter01.ProcessMessage` | speak×2, msg 1001 | works | covered; calls 37 |
| `Hunter01.FilterAIEvent` | global 0 | **broken** | B3: FilterAIEvent never dispatched; calls 0 |
| `Hunter_3_* ×2.ProcessMessage` | unlockAI | works | covered; calls 228 |
| `Hunter_3_* ×2.FilterAIEvent` | global 0×2, global 1 | **broken** | B3: FilterAIEvent never dispatched; calls 0 |
| `LittleJohn_target_active.Plipa` | global 1, dialog 0, unlockAI | works | script-internal function (CALL); calls 0 |
| `LittleJohn_target_active.Magie` | global 1, avail, msg 777, dialog 1, unlockAI, activate×5, obj✓ 0, obj+ 1 | works | script-internal function (CALL); calls 0 |
| `LittleJohn_target_active.ActivatedBySword` | popup 16 | unverified | handler ran, branch not taken; calls 2 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 3000, msg 3001, msg 3002, msg 3003, msg 3004 | works | covered; calls 3 |
| `Parchment.IsTaken` | popup 11, speak | works | covered; calls 1 |
| `ParchmentVieux1.IsTaken` | popup 2, obj+ 3 | works | covered; calls 1 |
| `ParchmentVieux2.IsTaken` | obj✓ 3, popup 3, speak | works | covered; calls 1 |
| `ParchmentHunted3.IsTaken` | obj+ 2, popup 1 | works | covered; calls 1 |
| `ParchmentNorthCivil1.IsTaken` | activate, popup 9, popup 10, speak | works | covered; calls 1 |
| `ParchmentPeter.IsTaken` | obj✓ 4, obj+ 5, popup 7, global 1 | works | covered; calls 1 |
| `ParchmentMamanPeter.IsTaken` | obj+ 4, popup 4, obj✓ 5, popup 5, speak, msg 201 | partial (4/6) | some branches not taken; calls 1 |
| `ParchmentSpecial.IsTaken` | activate×5 | works | covered; calls 1 |
| `Enclos_sud.EnterZone` | global | works | covered; calls 35 |
| `Enclos_sud.ExitZone` | global | works | covered; calls 46 |
| `MendiantZone.EnterZone` | popup 8 | works | covered; calls 21 |

#### S04 Derby (Tuck) — `S04_Der_EC`

**B3:** the `PrinceJohn/Sheriff/Guisbourne/Scathlock/LongChamps.FilterAIEvent` filters (drop VIEW/HEAR/SHADOW) never run, so these VIPs see and hear PCs in the engine.

Explorer: **Victory at 795 s (after all PCs were placed in sector 27 Some("Victoire_800002cf"))**; objectives added 6, distinct completed 3; popups 12; dialogues 0, 1; script scroll hint popups 4/4 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×32, door×3 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0, obj+ 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | activate×2, popup 12, obj✓ 5, obj+ 6, obj✓ 4 | partial (4/6) | some branches not taken; calls 796 |
| `StartUp.ProcessMessage` | SetAIState 1, unlockAI×6, patch×3, activate×16, door×4, global 1×2, obj✓ 1, obj+ 2, deactivate, joins gang, obj+ 1, obj✓ 0, msg 103 | partial (38/39), **SetAIState ignored** | B4: AI state write discarded; calls 129 |
| `mecanisme01.ActivatedBySword` | patch×2 | works | covered; calls 3 |
| `target_cage.ActivatedByHand` | popup 13 | unverified | handler ran, branch not taken; calls 3 |
| `cible_pont.ActivatedByArrow` | patch | works | covered; calls 3 |
| `Ech03__0__.ReachPoint` | SetAIState 7, msg 0 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 23 |
| `Ech03__8__.ReachPoint` | SetAIState 7, msg 0 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 23 |
| `Ech04__0__.ReachPoint` | SetAIState 7, msg 0 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 24 |
| `Ech04__6__.ReachPoint` | SetAIState 7, msg 0 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 24 |
| `Recr_Paysan__7__.ReachPoint` | SetAIState 7, msg 0 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 1 |
| `Recr_Paysan__12__.ReachPoint` | SetAIState 7×2, msg 0×2 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 1 |
| `Recr_Paysan__16__.ReachPoint` | deactivate, activate, unlockAI | works | covered; calls 1 |
| `Recr_Lancier__16__.ReachPoint` | deactivate, activate, unlockAI | works | covered; calls 1 |
| `Sud_Patrouille__6__.ReachPoint` | SetAIState 7×9, msg 0 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 12 |
| `Sud_Patrouille__12__.ReachPoint` | SetAIState 1×8 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 11 |
| `PauvreTuck.IsTaken` | msg 1, popup 7×2, msg 0 | partial (1/4) | some branches not taken; calls 1 |
| `LesSoldats.IsTaken` | msg 0×2, popup 4×2, unlockAI×9 | partial (12/13) | some branches not taken; calls 1 |
| `_5_Regalia.IsTaken` | obj+ 5, msg 1, msg 0×2, popup 3 | works | covered; calls 1 |
| `_2_Sergent_recruteur.IsTaken` | msg 0×3, popup 5, obj+ 4 | works | covered; calls 1 |
| `_0_CourOuest.IsTaken` | msg 0×2, popup 9, msg 3 | works | covered; calls 1 |
| `Faim_Demande.IsTaken` | popup 1, popup 2, obj✓ 3, activate, popup 8, obj+ 3 | partial (3/6) | some branches not taken; calls 1 |
| `ouverture.EnterZone` | patch, door, activate×11, unlockAI | works | covered; calls 71 |
| `ouverture01.EnterZone` | msg 3001 | works | covered; calls 31 |
| `ouverture02.EnterZone` | msg 3001 | unverified | handler ran, branch not taken; calls 32 |
| `Robin_Libere_Tuck.EnterZone` | msg 1, dialog 0, msg 3000, msg 101, msg 100, msg 0 | works | covered; calls 19 |
| `Ecoute.EnterZone` | msg 1, dialog 1, msg 200, msg 0 | works | covered; calls 25 |
| `Victoire.EnterZone` | popup 10 | unverified | handler ran, branch not taken; calls 67 |

#### S05 York (Marian) — `S05_Yrk_EC`

Explorer: **Victory at 675 s (after all PCs were placed in sector 50 Some("Sortie_Est_80000392"))**; objectives added 8, distinct completed 4; popups 12; dialogues 0, 1; script scroll hint popups 2/2 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×10, door×4, msg 102, patch×2 | works | covered; calls 1 |
| `StartUp.PostInitialize` | obj+ 0, obj+ 1, popup 0, msg 0×2 | works | covered; calls 1 |
| `StartUp.Hourglass` | msg 30, obj✓ 2, obj✓ 0, obj+ 3, activate×2, confiscate, obj✓ 7, global 1, obj✓ 5, global, unlockAI, global 0, obj✓ 4, obj+ 6, popup 5 | partial (12/16) | some branches not taken; calls 676 |
| `StartUp.CheckVictoryCondition` | obj✓ 3 | unverified | handler ran, branch not taken; calls 237 |
| `StartUp.ProcessMessage` | popup 6, obj+ 7, msg 0×101, unlockAI×6, global 1×2, popup 15, global 2, popup 8, activate×8, global 3, global, dialog 0, dialog 1, msg 31, joins gang, msg 2×4, msg 1×69, speak×11, msg 6, msg 5, msg 14, path×25, patch×6, msg 101, door×6, SetAIState 1, msg | partial (252/255), **SetAIState ignored** | B4: AI state write discarded; calls 813 |
| `mecanisme.ActivatedBySword` | msg 103 | works | covered; calls 3 |
| `target_mat_declenchement.ActivatedByHand` | popup 1, msg 10, obj✓ 1, obj+ 2 | works | covered; calls 3 |
| `Eglise_PorteSud__17__.ReachPoint` | path×9 | works | covered; calls 24 |
| `Eglise_PorteEst__19__.ReachPoint` | path×9 | works | covered; calls 22 |
| `Eglise_Chateau__18__.ReachPoint` | msg 103, path×6 | works | covered; calls 12 |
| `FemmeCheck__0__.ReachPoint` | path, unlockAI | unverified | handler ran, branch not taken; calls 1 |
| `Point1__0__.ReachPoint` | SetAIState 7, msg 1 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 31 |
| `Point2__0__.ReachPoint` | SetAIState 7, msg 2 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 36 |
| `Point3__0__.ReachPoint` | SetAIState 7, msg 3 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 33 |
| `_1_AutreMendiant.IsTaken` | popup 12, msg 0×4 | works | covered; calls 1 |
| `_0_Cathedrale.IsTaken` | popup 11, msg 0×2, msg 2, msg 1 | works | covered; calls 1 |
| `_1_Ampulla.IsTaken` | popup 4, obj+ 4, obj+ 5, global 7, msg 0×12, unlockAI | partial (8/17) | some branches not taken; calls 1 |
| `_6_PassageSecret.IsTaken` | popup 13, msg 0×2, door | works | covered; calls 1 |
| `Intro.IsTaken` | msg | works | covered; calls 1 |
| `Merci.IsTaken` | msg | works | covered; calls 1 |
| `Attention.IsTaken` | msg | works | covered; calls 1 |
| `chateau_entree.EnterZone` | patch | works | covered; calls 50 |
| `chateau_piece_discussion* ×2.EnterZone` | msg 100 | works | covered; calls 38 |
| `chateau_piece02.EnterZone` | msg 101 | works | covered; calls 53 |
| `eglise_entree.EnterZone` | popup 14 | unverified | handler ran, branch not taken; calls 47 |
| `Ampulla.EnterZone` | global 0, path | works | covered; calls 29 |
| `Ampulla* ×2.ExitZone` | global 1 | works | covered; calls 50 |
| `Ampulla2.EnterZone` | global 0, path | unverified | handler ran, branch not taken; calls 17 |
| `Guisbourne.EnterZone` | msg 20, unlockAI×2 | partial (1/3) | some branches not taken; calls 37 |
| `Sortie_Est.EnterZone` | endcheck, global | works | covered; calls 16 |
| `Sortie_Est.ExitZone` | global | works | covered; calls 12 |
| `Sortie_Sud.EnterZone` | endcheck, global | works | covered; calls 12 |
| `Sortie_Sud.ExitZone` | global | works | covered; calls 12 |

#### Epilogue — `SherwoodOutro`

Explorer: **Victory at 0 s**; objectives added 0, distinct completed 0; popups 0; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×19 | works | covered; calls 1 |
| `StartUp.PostInitialize` | msg 2000 | works | covered; calls 1 |
| `StartUp.ProcessMessage` | speak×13, msg 2010, msg 2001, msg 3000, msg 3002, msg 2000×9, unlockAI×18, msg 2002, msg 2003, msg 2004, msg 2005, msg 2006, msg 2007, msg 3005, msg 3006, msg 3007, msg 3008, msg 3009, msg 3010, msg 3001 | partial (7/57) | some branches not taken; calls 1 |
| `Robin.ProcessMessage` | msg 2002, msg 2001×2 | not reached | handler never ran; calls 0 |
| `Scarlett.ProcessMessage` | msg 2001×2 | not reached | handler never ran; calls 0 |
| `LittleJohn.ProcessMessage` | msg 2001×2 | not reached | handler never ran; calls 0 |
| `Mariane.ProcessMessage` | msg 2001×2 | not reached | handler never ran; calls 0 |
| `Officier.ProcessMessage` | msg 2001×2 | not reached | handler never ran; calls 0 |
| `SoldatB.ProcessMessage` | msg 2001×2 | not reached | handler never ran; calls 0 |
| `SoldatA.ProcessMessage` | msg 2001×2 | not reached | handler never ran; calls 0 |
| `Archer.ProcessMessage` | msg 2001×2 | not reached | handler never ran; calls 0 |
| `GuardB.ProcessMessage` | msg 2001×2 | not reached | handler never ran; calls 0 |

#### Str01 Lincoln (strategic) — `Str01_Lin_EC`

**B1:** `CheckVictoryCondition` never returns 1 or 2, so there is no victory path in the engine.

Explorer: **no outcome**; objectives added 6, distinct completed 5; popups 3; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | deactivate×35, door×7 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0, obj+ 0, obj+ 2, obj+ 3, obj+ 4, obj+ 5, obj+ 6 | works | covered; calls 1 |
| `StartUp.Hourglass` | blazon+×7, global 1×9, obj✓ 4, blazon-×7, global 0×7, obj✓ 5, obj✓ 6, patch, door, path×57, global 3×3 | partial (41/95) | some branches not taken; calls 755 |
| `StartUp.ProcessMessage` | patch×8, door×11, activate×34, unlockAI×13 | works | covered; calls 382 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `mecanisme_pont_levis.ActivatedBySword` | patch×2, blazon+, global 1, obj✓ 3 | works | covered; calls 3 |
| `Jardin.IsTaken` | popup 2, activate, unlockAI, blazon+, global 1, obj✓ 2 | works | covered; calls 1 |
| `_02_Prison.IsTaken` | popup 3, msg 2 | works | covered; calls 1 |
| `_00_Pont.IsTaken` | msg 10 | works | covered; calls 1 |
| `Pont_Levis_Interieur* ×2.EnterZone` | msg 1 | works | covered; calls 62 |
| `Geoles.EnterZone` | msg 2 | works | covered; calls 20 |
| `Barraque.EnterZone` | msg 3 | works | covered; calls 25 |
| `Sous_Terrasse* ×3.EnterZone` | msg 4 | works | covered; calls 101 |
| `Chambre_fille* ×2.EnterZone` | msg 7 | works | covered; calls 59 |
| `Manger* ×2.EnterZone` | msg 5, msg 9 | works | covered; calls 42 |
| `Donjon* ×4.EnterZone` | msg 6 | works | covered; calls 149 |
| `Escalier* ×2.EnterZone` | msg 9 | works | covered; calls 144 |
| `PontLevis.EnterZone` | global 2×2 | unverified | handler ran, branch not taken; calls 50 |
| `Pont.EnterZone` | global 5 | unverified | handler ran, branch not taken; calls 42 |
| `Cour.EnterZone` | global 4×3 | unverified | handler ran, branch not taken; calls 48 |

#### Str02 Derby (strategic) — `Str02_Der_MP`

**B1:** `CheckVictoryCondition` never returns 1 or 2, so there is no victory path in the engine.

Explorer: **no outcome**; objectives added 2, distinct completed 0; popups 1; dialogues 0; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.Initialize` | patch, deactivate×18, door, obj+ 0, obj+ 3, obj+ 2 | partial (21/23) | some branches not taken; calls 1 |
| `StartUp.PostInitialize` | popup 0, endstate 1, endstate 2, popup 1 | partial (2/4) | some branches not taken; calls 1 |
| `StartUp.Hourglass` | blazon+×5, endstate 0, obj✓ 2, obj✓ 3 | partial (3/8) | some branches not taken; calls 632 |
| `StartUp.ProcessMessage` | blazon+×2, patch×3, activate×11, door×2 | works | covered; calls 5 |
| `mecanisme01.ActivatedBySword` | msg 1000, patch×2 | works | covered; calls 3 |
| `cible_pont.ActivatedByArrow` | msg 1003, patch | works | covered; calls 3 |
| `ouverture.EnterZone` | patch, door×2, activate×5 | works | covered; calls 98 |
| `ouverture01.EnterZone` | msg 3000 | works | covered; calls 132 |
| `ouverture* ×2.EnterZone` | msg 3000 | unverified | handler ran, branch not taken; calls 41 |
| `ouverture01.EnterZone` | msg 3002 | works | covered; calls 28 |
| `ouverture02.EnterZone` | msg 3002 | unverified | handler ran, branch not taken; calls 20 |
| `ouverture01.EnterZone` | msg 3001 | works | covered; calls 86 |
| `ouverture02.EnterZone` | msg 3001 | unverified | handler ran, branch not taken; calls 76 |
| `Script_area.EnterZone` | path×2, dialog 0 | partial (2/3) | some branches not taken; calls 21 |

#### Str03 York (strategic) — `Str03_Yor_MK`

**B1:** `CheckVictoryCondition` only refreshes blazons and armies and returns 0.

Explorer: **no outcome**; objectives added 15, distinct completed 14; popups 9; dialogues —; script scroll hint popups 2/2 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.InitializeEricStuff` | door×3 | works | script-internal function (CALL); calls 0 |
| `StartUp.InitializeTextStuff` | obj+ 0, obj+ 2, obj+ 8, obj+ 9, obj+ 11, obj+ 12, obj+ 3, obj+ 4, obj+ 5, obj+ 6, obj+ 7, obj+ 10, obj+ 13, obj+ 14, popup 0, door | works | script-internal function (CALL); calls 0 |
| `StartUp.CheckZone` | blazon+, obj✓ | works | script-internal function (CALL); calls 0 |
| `StartUp.CheckGeneral` | blazon+, obj✓ | works | script-internal function (CALL); calls 0 |
| `StartUp.RefreshBlazons` | popup 8, obj✓ 0, obj✓ 2, obj+ 1 | works | script-internal function (CALL); calls 0 |
| `StartUp.Attack` | path | works | script-internal function (CALL); calls 0 |
| `StartUp.FirstAttack` | enter, unlockAI | works | script-internal function (CALL); calls 0 |
| `StartUp.Defend` | path | works | script-internal function (CALL); calls 0 |
| `StartUp.Hourglass` | blazon+×2, obj✓ 8, obj✓ 9, popup 10, popup 4 | partial (5/6) | some branches not taken; calls 748 |
| `StartUp.ProcessMessage` | patch×4, msg 101, door×6, blazon+×3, obj✓ 11, popup 6, obj✓ 12, popup 9, popup 11, obj✓ 13, msg 8 | partial (19/21) | some branches not taken; calls 17 |
| `mecanisme.ActivatedBySword` | patch×2, msg 5 | works | covered; calls 3 |
| `Cloches.ActivatedByHand` | msg 1 | works | covered; calls 3 |
| `drapeau_mat.ActivatedByHand` | msg 2 | works | covered; calls 3 |
| `QG_Alerte_portail_offz__0__.ReachPoint` | msg 9, unlockAI, path | works | covered; calls 1 |
| `BannerInfo.IsTaken` | popup 2, deactivate | works | covered; calls 1 |
| `SecretPassageInfo.IsTaken` | popup 7, door | works | covered; calls 1 |
| `ID_Patch_Cathedrale.IsTaken` | msg 102 | works | covered; calls 1 |
| `ID_Patch_forteresse.IsTaken` | msg 101, msg 100 | works | covered; calls 1 |
| `chateau_entree.EnterZone` | patch | works | covered; calls 125 |
| `chateau_piece_discussion* ×2.EnterZone` | msg 100 | works | covered; calls 150 |
| `chateau_piece02.EnterZone` | msg 101 | works | covered; calls 44 |
| `eglise_entree.EnterZone` | msg 102 | works | covered; calls 68 |
| `offc_controle_rempart.NewPost` | path | works | script-internal function (CALL); calls 0 |
| `ouverture_portail_int.EnterZone` | patch×2 | works | covered; calls 51 |
| `ouverture_portail_ext.EnterZone` | patch×2 | works | covered; calls 66 |

#### Tac01_FoA_MP — `Tac01_FoA_MP`

Explorer: **Victory at 414 s**; objectives added 1, distinct completed 0; popups 1; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×6, obj+ 0 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0, speak×4, msg 1001, msg 1002, msg 1003, msg 1004 | works | covered; calls 1 |
| `StartUp.Hourglass` | blazon+×2, obj✓ 0, obj+ 1, popup 1 | partial (1/5) | some branches not taken; calls 415 |
| `StartUp.ProcessMessage` | path×20, speak×4, patch×4, unlockAI×6 | partial (30/34) | some branches not taken; calls 16 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc01.ActionChange` | patch | unverified | handler ran, branch not taken; calls 408 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `rochers_b1.ActivatedByLever` | activate×2, msg 2991, msg 2990, msg 2989, msg 2988, msg 2987 | works | covered; calls 1 |
| `cible_filet* ×2.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 2 |
| `cible_merry01.ActivatedByArrow` | msg 4000, msg 4001, msg 4002 | works | covered; calls 1 |
| `cible_merry02.ActivatedByArrow` | msg 4003, msg 4004, msg 4005 | works | covered; calls 1 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 2 |
| `cible_hidden_archer03.ActivatedByArrow` | patch×3, unlockAI×3 | works | covered; calls 1 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 39 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 39 |
| `trou01_v1.EnterZone` | patch, msg 3000 | unverified | handler ran, branch not taken; calls 5 |
| `trou02_v1.EnterZone` | patch, msg 3001 | unverified | handler ran, branch not taken; calls 5 |
| `trou03_v1.EnterZone` | patch, msg 3002 | unverified | handler ran, branch not taken; calls 5 |
| `trou01_v2.EnterZone` | patch, msg 3003 | unverified | handler ran, branch not taken; calls 5 |
| `trou02_v2.EnterZone` | patch, msg 3004 | unverified | handler ran, branch not taken; calls 5 |
| `trou03_v2.EnterZone` | patch, msg 3005 | works | covered; calls 6 |

#### Tac02_FoB_EC — `Tac02_FoB_EC`

Explorer: **Victory at 657 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×7, patch×2 | works | covered; calls 1 |
| `StartUp.PostInitialize` | msg 2, speak×7, msg 3, popup 0, obj+ 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | blazon+×2, popup 1×2, obj+ 1×2, obj✓ 0×2 | partial (4/8) | some branches not taken; calls 665 |
| `StartUp.ProcessMessage` | unlockAI×14, patch×5 | partial (18/19) | some branches not taken; calls 33 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc* ×2.ActionChange` | patch | unverified | handler ran, branch not taken; calls 2099 |
| `hidden_pc* ×3.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `cible_filet* ×2.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 4 |
| `cible_merry_men01.ActivatedByArrow` | msg 3000, msg 3001, msg 3002 | works | covered; calls 2 |
| `cible_merry_men02.ActivatedByArrow` | msg 3003, msg 3004, msg 3005 | works | covered; calls 2 |
| `cible_merry_men03.ActivatedByArrow` | msg 3006, msg 3007, msg 3008 | works | covered; calls 2 |
| `cible_merry_men06.ActivatedByArrow` | msg 3015, msg 3016, msg 3017 | works | covered; calls 2 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 4 |
| `cible_hidden_archer05.ActivatedByArrow` | patch×2, unlockAI×2 | works | covered; calls 2 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997, msg 1×2 | works | covered; calls 2 |
| `rocher_b1.ActivatedByLever` | msg 2994, msg 2993, msg 2990, msg 2991, msg 2992, msg 2×2 | works | covered; calls 2 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 32 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 32 |
| `hole01.EnterZone` | patch, msg 4000 | unverified | handler ran, branch not taken; calls 10 |
| `hole02.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 10 |
| `hole03.EnterZone` | patch, msg 4002 | works | covered; calls 19 |
| `hole04.EnterZone` | patch, msg 4003 | works | covered; calls 51 |
| `hole05.EnterZone` | patch, msg 4004 | works | covered; calls 24 |
| `hole06.EnterZone` | patch, msg 4005 | unverified | handler ran, branch not taken; calls 10 |
| `hole07.EnterZone` | patch, msg 4006 | unverified | handler ran, branch not taken; calls 10 |
| `hole08.EnterZone` | patch, msg 4007 | works | covered; calls 20 |
| `hole09.EnterZone` | patch, msg 4008 | works | covered; calls 17 |

#### Tac03_FoC_MP — `Tac03_FoC_MP`

**B3:** the officer's reinforcement wave never arrives.

Explorer: **Victory at 954 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.GoldorakGo` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×6, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | msg 1002, popup 0, obj+ 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | blazon+, obj✓ 0, obj+ 1, popup 1 | works | covered; calls 955 |
| `StartUp.ProcessMessage` | msg 1000×32, patch×6, unlockAI×6 | partial (43/44) | some branches not taken; calls 21 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `BeamMe.ActionChange` | patch | unverified | handler ran, branch not taken; calls 280 |
| `hidden_pc* ×2.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `hidden_pc* ×2.ActionChange` | patch | unverified | handler ran, branch not taken; calls 24 |
| `Cavalier.ProcessMessage` | msg 1003 | works | covered; calls 3 |
| `Officier.ProcessMessage` | speak×12, msg 1004×31, path | works | covered; calls 2 |
| `Officier.FilterAIEvent` | msg 1002×7 | **broken** | B3: officer sighting call (msg 1002 to 7 knights/swordsmen) never sent; calls 0 |
| `Epee* ×6.ProcessMessage` | path | works | covered; calls 12 |
| `Lancier* ×12.ProcessMessage` | path | works | covered; calls 24 |
| `Arbaletrier* ×6.ProcessMessage` | path | works | covered; calls 12 |
| `Archer* ×6.ProcessMessage` | path | works | covered; calls 12 |
| `Chevalier* ×3.ProcessMessage` | path, enter, unlockAI | **broken** | B3: only reached from Officier.FilterAIEvent; calls 0 |
| `Epee* ×4.ProcessMessage` | path, enter, msg 1004, unlockAI | **broken** | B3: only reached from Officier.FilterAIEvent; calls 0 |
| `cible_filet* ×2.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 6 |
| `cible_merry_men02.ActivatedByArrow` | msg 3003, msg 3004, msg 3005 | works | covered; calls 3 |
| `cible_merry_men03.ActivatedByArrow` | msg 3006, msg 3007, msg 3008 | works | covered; calls 3 |
| `cible_hidden_archer* ×3.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 9 |
| `buches_b1.ActivatedByLever` | msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 3 |
| `rocher_b1.ActivatedByLever` | deactivate, msg 2994, msg 2993, msg 2992 | works | covered; calls 1 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 62 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 62 |
| `trou02_v1.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 15 |
| `trou01_v2.EnterZone` | patch, msg 4003 | works | covered; calls 62 |
| `Script_area.EnterZone` | msg 1000 | works | covered; calls 62 |

#### Tac04_FoA_EC — `Tac04_FoA_EC`

Explorer: **Victory at 777 s**; objectives added 2, distinct completed 1; popups 3; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×3, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | speak×12, popup 0, obj+ 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | global 1, blazon+, popup 1, obj+ 1, obj✓ 0 | works | covered; calls 778 |
| `StartUp.ProcessMessage` | msg 1×4, msg 2×2, msg 0×16, msg 5×4, popup 2, deactivate, unlockAI×20, path×17, patch×3 | partial (67/68) | some branches not taken; calls 50 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc* ×2.ActionChange` | patch | unverified | handler ran, branch not taken; calls 287 |
| `hidden_pc* ×3.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `buches_b1.ActivatedByLever` | msg 2998, msg 2997, msg 2996, msg 2995, msg 2994, msg 2993, msg 2992 | works | covered; calls 3 |
| `cible_filet* ×2.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 6 |
| `cible_merry01.ActivatedByArrow` | msg 4000, msg 4001, msg 4002 | works | covered; calls 3 |
| `cible_hidden_archer01.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 3 |
| `cible_hidden_archer03.ActivatedByArrow` | patch×3, unlockAI×3 | works | covered; calls 3 |
| `Off01__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 747 |
| `Lan01__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 963 |
| `Arb01__1__.ReachPoint` | SetAIState 7 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 1 |
| `Hal04__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 781 |
| `Arc03__1__.ReachPoint` | SetAIState 7 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 1 |
| `Hal03__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 745 |
| `Lan02__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 745 |
| `Arc01__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 590 |
| `Sold02__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 607 |
| `Arc04__1__.ReachPoint` | SetAIState 7 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 1 |
| `Arc02__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 747 |
| `Hal02__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 750 |
| `Sold01__1__.ReachPoint` | SetAIState 7 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 1 |
| `Arb02__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 763 |
| `Hal01__1__.ReachPoint` | SetAIState 7 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 1 |
| `Arc06__1__.ReachPoint` | SetAIState 7 | runs, **SetAIState ignored** | B4: AI state write discarded; calls 1 |
| `Arc05__1__.ReachPoint` | SetAIState 7 | unverified, **SetAIState ignored** | B4: AI state write discarded; calls 794 |
| `Eclaireur1__9__.ReachPoint` | msg 1 | not reached | handler never ran; calls 0 |
| `Eclaireur2__9__.ReachPoint` | msg 1 | works | covered; calls 1 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 30 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 30 |
| `trou01_v1.EnterZone` | patch, msg 3000 | unverified | handler ran, branch not taken; calls 15 |
| `trou03_v1.EnterZone` | patch, msg 3002 | unverified | handler ran, branch not taken; calls 15 |
| `trou01_v2.EnterZone` | patch, msg 3003 | unverified | handler ran, branch not taken; calls 15 |
| `trou02_v2.EnterZone` | patch, msg 3004 | unverified | handler ran, branch not taken; calls 15 |
| `trou03_v2.EnterZone` | patch, msg 3005 | unverified | handler ran, branch not taken; calls 15 |

#### Tac05_FoC_MP — `Tac05_FoC_MP`

Explorer: **Victory at 453 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.SwapPath` | path×2 | works | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×3, obj+ 0, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | obj✓ 0, obj+ 1, popup 1, blazon+ | works | covered; calls 454 |
| `StartUp.ProcessMessage` | patch×5 | works | covered; calls 8 |
| `StartUp.Finalize` | endstate 1, endstate 0 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `buches_b1.ActivatedByLever` | msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 3 |
| `rocher_b1.ActivatedByLever` | deactivate, msg 2994, msg 2993, msg 2992 | works | covered; calls 1 |

#### Tac06_FoB_EC — `Tac06_FoB_EC`

Explorer: **Victory at 885 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×6, patch×3 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0, obj+ 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | speak, popup 1, obj+ 1, obj✓ 0, blazon+ | works | covered; calls 886 |
| `StartUp.ProcessMessage` | patch×5, unlockAI×9 | partial (13/14) | some branches not taken; calls 22 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `cible_merry_men01.ActivatedByArrow` | msg 3000, msg 3001, msg 3002 | works | covered; calls 3 |
| `cible_merry_men03.ActivatedByArrow` | msg 3006, msg 3007, msg 3008 | works | covered; calls 3 |
| `cible_merry_men06.ActivatedByArrow` | msg 3015, msg 3016, msg 3017 | works | covered; calls 3 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 6 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 3 |
| `rocher_b1.ActivatedByLever` | msg 2994, msg 2993, msg 2990, msg 2991, msg 2992 | works | covered; calls 3 |
| `hole01.EnterZone` | patch, msg 4000 | works | covered; calls 16 |
| `hole02.EnterZone` | patch, msg 4001 | works | covered; calls 16 |
| `hole03.EnterZone` | patch, msg 4002 | works | covered; calls 16 |

#### Tac17_FoC_EC — `Tac17_FoC_EC`

Explorer: **Victory at 458 s**; objectives added 2, distinct completed 1; popups 1; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×10, patch | works | covered; calls 1 |
| `StartUp.PostInitialize` | speak×5, popup 0, obj+ 0, msg 4, msg 5000, msg 0×25, msg 1×25 | works | covered; calls 1 |
| `StartUp.Hourglass` | obj✓ 0×2, obj+ 1×2, blazon+×2, endcheck, popup 1 | partial (4/8) | some branches not taken; calls 459 |
| `StartUp.ProcessMessage` | activate×6, msg 1, msg 0, msg, unlockAI×8, patch×7, deactivate | partial (23/25) | some branches not taken; calls 141 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `BeamMe.ActionChange` | patch | unverified | handler ran, branch not taken; calls 427 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `cible_filet01.ejectage` | deactivate, confiscate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet01.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 1 |
| `cible_merry_men01.ActivatedByArrow` | msg 3000, msg 3001, msg 3002 | works | covered; calls 1 |
| `cible_merry_men02.ActivatedByArrow` | msg 3003, msg 3004, msg 3005 | works | covered; calls 1 |
| `cible_hidden_archer* ×3.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 3 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997, msg 0 | works | covered; calls 1 |
| `rocher_b1.ActivatedByLever` | deactivate, msg 2994, msg 2993, msg 2992, msg 0 | works | covered; calls 1 |
| `filet01.EnterZone` | global 1 | works | covered; calls 5 |
| `filet01.ExitZone` | global 0 | works | covered; calls 5 |
| `trou02_v1.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 5 |
| `trou03_v1.EnterZone` | patch, msg 4002 | unverified | handler ran, branch not taken; calls 5 |
| `trou01_v2.EnterZone` | patch, msg 4003 | unverified | handler ran, branch not taken; calls 5 |
| `trou03_v2.EnterZone` | patch, msg 4005 | unverified | handler ran, branch not taken; calls 5 |

#### Tac18_FoA_EC — `Tac18_FoA_EC`

Explorer: **Victory at 396 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | patch, deactivate×11 | works | covered; calls 1 |
| `StartUp.PostInitialize` | msg 2999, msg 5000, msg 1×21, speak×3, msg 1004, popup 0, obj+ 0 | works | covered; calls 1 |
| `StartUp.Hourglass` | obj+ 1×2, obj✓ 0×2, popup 1×2, blazon+×2 | partial (4/8) | some branches not taken; calls 397 |
| `StartUp.ProcessMessage` | msg 1005, msg 1006, msg 1003×8, deactivate×2, activate×10, patch×4, unlockAI×3 | partial (26/29) | some branches not taken; calls 13 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc01.ActionChange` | patch | unverified | handler ran, branch not taken; calls 299 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `A_Officier01.ProcessMessage` | unlockAI, speak×8, msg 1002×20, msg 1003×12, msg 1005, msg 1006 | works | covered; calls 1 |
| `A_Epee* ×6.ProcessMessage` | unlockAI | works | covered; calls 18 |
| `A_Lancier* ×6.ProcessMessage` | unlockAI | works | covered; calls 18 |
| `G_Chevalier02.ProcessMessage` | unlockAI | works | covered; calls 3 |
| `G_Chevalier01.ProcessMessage` | unlockAI, global 1 | works | covered; calls 3 |
| `G_Lancier* ×6.ProcessMessage` | unlockAI | works | covered; calls 18 |
| `rochers_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `rochers_b1.ActivatedByLever` | activate×2, msg 2991, msg 2990, msg 2989, msg 2988, msg 2987 | works | covered; calls 1 |
| `cible_filet* ×2.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet* ×2.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 2 |
| `cible_merry02.ActivatedByArrow` | msg 4003, msg 4004, msg 4005 | works | covered; calls 1 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 2 |
| `filet* ×2.EnterZone` | global 1 | works | covered; calls 11 |
| `filet* ×2.ExitZone` | global 0 | works | covered; calls 11 |
| `trou02_v1.EnterZone` | patch, msg 3001 | unverified | handler ran, branch not taken; calls 5 |
| `trou01_v2.EnterZone` | patch, msg 3003 | unverified | handler ran, branch not taken; calls 5 |
| `trou02_v2.EnterZone` | patch, msg 3004 | unverified | handler ran, branch not taken; calls 5 |

#### Tac19_FoB_EC — `Tac19_FoB_EC`

Explorer: **Victory at 486 s**; objectives added 2, distinct completed 1; popups 2; dialogues —; script scroll hint popups 0/0 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×8 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0, obj+ 0, speak×6, msg 0×2, msg 1000, msg 1001 | works | covered; calls 1 |
| `StartUp.Hourglass` | obj✓ 0×2, obj+ 1×2, popup 1×2, blazon+×2 | partial (4/8) | some branches not taken; calls 487 |
| `StartUp.ProcessMessage` | patch×5, unlockAI×9, activate×2, msg 1000×15 | works | covered; calls 23 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc* ×3.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `hidden_pc05.ActionChange` | patch | unverified | handler ran, branch not taken; calls 18 |
| `Soldat* ×2.ProcessMessage` | path, unlockAI | works | covered; calls 2 |
| `Chevalier01.ProcessMessage` | path, unlockAI | works | covered; calls 1 |
| `Archer* ×6.ProcessMessage` | path, unlockAI | works | covered; calls 6 |
| `Lancier* ×6.ProcessMessage` | path, unlockAI | works | covered; calls 6 |
| `cible_filet03.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet03.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 1 |
| `cible_merry_men01.ActivatedByArrow` | msg 3000, msg 3001, msg 3002 | works | covered; calls 1 |
| `cible_merry_men05.ActivatedByArrow` | msg 3012, msg 3013, msg 3014 | works | covered; calls 1 |
| `cible_merry_men06.ActivatedByArrow` | msg 3015, msg 3016, msg 3017 | works | covered; calls 1 |
| `cible_hidden_archer01.ActivatedByArrow` | patch×2, unlockAI×2 | works | covered; calls 1 |
| `cible_hidden_archer* ×2.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 2 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 1 |
| `rocher_b1.ActivatedByLever` | deactivate, msg 2994, msg 2993, msg 2990, msg 2991, msg 2992 | works | covered; calls 1 |
| `filet03.EnterZone` | global 1 | works | covered; calls 6 |
| `filet03.ExitZone` | global 0 | works | covered; calls 6 |
| `hole08.EnterZone` | patch, msg 4007 | unverified | handler ran, branch not taken; calls 5 |
| `hole09.EnterZone` | patch, msg 4008 | unverified | handler ran, branch not taken; calls 5 |

#### Tac21_FoB_EC — `Tac21_FoB_EC`

Explorer: **no outcome**; objectives added 1, distinct completed 0; popups 2; dialogues —; script scroll hint popups 1/1 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.UnlockAllSoldiersAI` | unlockAI | not reached | script-internal function (CALL); calls 0 |
| `StartUp.KillActorsInZone` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ActivateAllPCs` | activate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.DeactivateAllPCs` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `StartUp.ejectage` | confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.tuage` | deactivate, confiscate | works | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | deactivate×8, patch×3 | works | covered; calls 1 |
| `StartUp.PostInitialize` | popup 0, obj+ 2, speak×7, msg 3 | works | covered; calls 1 |
| `StartUp.Hourglass` | obj✓ 2, obj+ 1, blazon+, endcheck, popup 1 | unverified | handler ran, branch not taken; calls 928 |
| `StartUp.CheckVictoryCondition` | #253 27, endstate 2 | partial (1/2) | some branches not taken; calls 310 |
| `StartUp.ProcessMessage` | activate, patch×5, deactivate, unlockAI×6 | partial (12/13) | some branches not taken; calls 162 |
| `StartUp.Finalize` | endstate 1 | not reached | B7: Finalize only runs on Game.exe end/abort paths; engine never calls it; calls 0 |
| `hidden_pc01__Robin.ActionChange` | patch | unverified | handler ran, branch not taken; calls 353 |
| `hidden_pc* ×4.ActionChange` | patch | n/a (harness) | SCOT bush slot empty with the harness team; calls 0 |
| `cible_filet01.ejectage` | deactivate | not reached | script-internal function (CALL); calls 0 |
| `cible_filet01.ActivatedByArrow` | patch×4 | partial (2/4) | some branches not taken; calls 3 |
| `cible_merry_men02.ActivatedByArrow` | msg 3003, msg 3004, msg 3005 | works | covered; calls 3 |
| `cible_merry_men05.ActivatedByArrow` | msg 3012, msg 3013, msg 3014 | works | covered; calls 3 |
| `cible_hidden_archer01.ActivatedByArrow` | patch×2, unlockAI×2 | works | covered; calls 3 |
| `cible_hidden_archer02.ActivatedByArrow` | patch×2, unlockAI×3 | works | covered; calls 3 |
| `buches_b1.Initialize` | deactivate×2 | works | covered; calls 1 |
| `buches_b1.ActivatedByLever` | activate×2, msg 2999, msg 2998, msg 2995, msg 2996, msg 2997 | works | covered; calls 3 |
| `rocher_b1.ActivatedByLever` | msg 2994, msg 2993, msg 2990, msg 2991, msg 2992 | works | covered; calls 3 |
| `filet01.EnterZone` | global 1 | works | covered; calls 17 |
| `filet01.ExitZone` | global 0 | works | covered; calls 17 |
| `hole01.EnterZone` | patch, msg 4000 | unverified | handler ran, branch not taken; calls 17 |
| `hole02.EnterZone` | patch, msg 4001 | unverified | handler ran, branch not taken; calls 17 |
| `hole07.EnterZone` | patch, msg 4006 | unverified | handler ran, branch not taken; calls 17 |
| `hole08.EnterZone` | patch, msg 4007 | works | covered; calls 22 |
| `Script_area.EnterZone` | activate×2, path×14, msg 2999, msg 2998, msg 1×5, msg 2995, msg 2, msg 0, msg 2996, msg 2997, unlockAI×14 | works | covered; calls 87 |

#### Sherwood HQ — `sherwood`

Explorer: **no outcome**; objectives added 2, distinct completed 0; popups 24; dialogues —; script scroll hint popups 22/22 shown.

| Step (class.handler) | Script effects | Status | Evidence |
|---|---|---|---|
| `StartUp.StartRobinsSpeech` | msg 2 | not reached | script-internal function (CALL); calls 0 |
| `StartUp.CheckNewRegalia` | popup 24, popup 25, popup 27, popup 30, popup 29, popup 26, popup 28, popup 32, deactivate | partial | script-internal function (CALL); calls 0 |
| `StartUp.Initialize` | #210 0, #210 11, #210 3, #210 4, #210 16, #210 12, #210 13, #210 18, #210 15, #210 10, deactivate×2 | partial (10/12) | some branches not taken; calls 1 |
| `StartUp.PostInitialize` | popup 0, popup 34, popup 36, popup 35, obj+ 0, obj+ 6 | partial (4/6) | some branches not taken; calls 1 |
| `StartUp.Hourglass` | #255 26, activate, joins gang, obj✓ 6, obj+ 1, obj+ 2, obj+ 3, obj+ 4, popup 23, obj+ 5, unlockAI×2, SetAIState 1, confiscate | partial (1/14), **SetAIState ignored** | B4: AI state write discarded; calls 812 |
| `StartUp.ProcessMessage` | speak, msg 2 | unverified | handler ran, branch not taken; calls 9 |
| `TargetA.ActivatedByArrow` | msg 0 | works | covered; calls 3 |
| `TargetB.ActivatedByArrow` | msg 0 | works | covered; calls 3 |
| `TargetC.ActivatedByArrow` | msg 0 | works | covered; calls 3 |
| `Production_Rapport.IsTaken` | debrief | works | covered; calls 3 |
| `Zone_de_deployement.SendAway` | speak | works | script-internal function (CALL); calls 0 |
| `Zone_de_deployement.EnterZone` | obj✓ 1, obj✓ 2, obj✓ 3 | unverified | handler ran, branch not taken; calls 199 |

