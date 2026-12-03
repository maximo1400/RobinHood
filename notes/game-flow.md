# Game flow and campaign (round 6, workstream T)

Engine: `engine/src/game.rs` (state machine, briefing / outcome screens, context cursor, defeat
check), `engine/src/campaign.rs` (mission table + offer rules), `engine/src/main.rs` (window loop).

## State machine (`GameFlow`)

```
Menu (main / mission select / options)
  ├─ "Play!" ───────────────> campaign.next() ─┐
  └─ "Select mission" → row ──────────────────>├─> Briefing ──Enter/Start──> Playing
                                               │      │ Esc → Menu             │  Esc / HUD menu button
                                               │      │                        v
                                               │      │                     Paused (pause menu; Options → back to Pause)
                                               │      │                        │ Continue → Playing
                                               │      │                        │ Restart → Briefing (reload)
                                               │      │                        │ Quit → Menu
Outcome(Victory|Defeat) <─ CheckVictoryCondition 1/2, or every hero dead/tied ─┘ (from Playing)
  ├─ Next mission (campaign victory, a next mission exists) → Briefing
  ├─ Retry (R) → Briefing (reload)
  └─ Main menu (Esc) → Menu
```

- `GameFlow` is SDL-free and returns a `Command` (`Load`, `Unload`, `OpenMenu`, `ApplySettings`,
  `Quit`) for the window loop. Tests: `game::tests` (menu → briefing → play → pause → resume /
  restart / quit, victory advances the campaign, defeat retries, mission select outside the campaign).
- Victory/defeat: `ScriptRuntime::outcome()` (the `.scb` `StartUp.CheckVictoryCondition` result,
  1 = victory, 2 = defeat, `notes/script-runtime.md`), else **[inf]** defeat when every hero bound to
  a script entity is dead or tied (captured). Heroes have no damage model yet (HUD health is the
  profile health, 0 when dead/tied, half when KO — stand-in).
- Screen texts come from the mission's `.red` record: title `TEXT [name, subtitle, paragraph]`
  (subtitle/paragraph are `NOTUSED` in most missions; the briefing body then is dialog 0, one
  `Speaker: line` per line, plus the objectives), victory / defeat `TEXT` (all strings joined).
  The screens themselves (parchment `PIC 0xa2`, button row) are an engine layout **[inf]**; the
  original shows the briefing as a talking-heads dialog and the result on the campaign map.
- Settings: volumes → mixer (`set_sfx_volume`, `set_music_volume`; dialogue volume has no mixer
  channel yet), "display outlines" → `SceneRenderer::outlines`. Difficulty is stored only.

## Campaign (`profile.cpf` section 5, `RHCampaign.cpp`)

The mission table (63 records, compiled from `Missions.csv`; serializer `FUN_00566570`, layout in
the `campaign.rs` module doc) holds per mission: two-letter id (= `.red` code `RHLevelXX`), location,
`.rhm` file (or `Impossible_mission`), type (0 story, 1 attack, 3 ambush, 4 HQ, 5 defence,
6 tactical), location id, lifetime, obligatory flag, a (min, max) window (renown? **[inf]**),
required / excluded mission ids, appearance chance %, priority, required PCs, three music names.

Offer for one campaign turn (`FUN_00451b70` and filters), confirmed in Game.exe:
1. Candidates: all required ids done, no excluded id done. Story missions exclude themselves (played
   once); ambush/tactical missions mostly do not (replayable side missions).
2. Lifetime (`FUN_004526f0`): each candidate has an age (turns on offer). A story mission whose age
   is `lifetime − 1` becomes the only candidate and every other age resets to 0. A candidate whose
   age reached its lifetime drops out *for this turn* with its age reset to 0 (it can come back); a
   strategic one (attack 1 / defence 5) not played calls `FUN_00456540` (its consequence) — the
   engine treats it as lost.
3. Obligatory (`FUN_00452e70`): an obligatory candidate is the only one.
4. Appearance chance (`FUN_00452810`, `FUN_00452a50`): a fresh candidate (age 0) is dropped when
   `rand() % 101 > chance`.
5. One per location (`FUN_00452d20`): sorted by location name then priority (`FUN_0054c780`); per
   location id only the lowest priority number stays (equal priorities = assertion "two candidate
   missions").

Engine choices **[inf / stand-in]**:
- Ages grow by one for every mission on offer when a mission is won (the played one included);
  the original advances them per campaign-map turn, which also passes on HQ visits.
- "Play!" starts the campaign's next mission and `Next mission` continues it: the first of the
  offer sorted story first, then missions a pending story mission requires (Emb09 `EI` gates H09
  `HG`), then priority. The original lets the player pick a location on the campaign map; that map,
  HQ (Sherwood) visits, the renown window, defence missions fought by the strategy layer (counted as
  won as soon as they are due, so the attack/defence chain behind H12 advances) and `FUN_00452c90`
  (drops a mission tied to the last location) are not reproduced.
- Campaign progress lives for the session only (no save games yet); "Play!" continues it.
- The story order with random appearance: H01 → S01 → ambush tutorial → H02 / S02 → H03 → S03 → H04
  → H05 → S04 → H07 → S05 → (attack Str01 and tactical side missions until Emb09 shows) → H09 → H10
  → Str03 → H12
  (`campaign::tests`).

## AI locks

Scripts (`LockAI`, `Freeze`, scripted moves, removed/dead/tied entities — `ScriptRuntime` each
tick) and combat (hit reactions, knocked out, carried — `actions`) both hold NPCs off the AI.
`Ai::set_lock(sprite, LockOwner::{Script, Combat}, on)` keeps one bit per owner; the AI runs only
when no owner holds the NPC, so a hit recovering no longer frees a script's `LockAI`.
`Ai::set_locked` = the script owner. Test: `game::tests::combat_lock_does_not_release_script_lock`.
