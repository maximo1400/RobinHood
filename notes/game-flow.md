# Game flow and campaign (round 6, workstream T; round 8 campaign map / HQ)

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
  ├─ Next mission (campaign victory, a next mission exists) → Campaign::advance (below)
  ├─ Retry (R) → Briefing (reload)
  └─ Main menu (Esc) → Menu
```

Round 8 — campaign turn (`Campaign::advance` = Game.exe `FUN_004539f0`, details `notes/campaign.md`):

```
advance ─┬─ a mission was chosen on the map ─────────────────────────────> Briefing (team = chosen)
         ├─ exactly one offered, table byte +0x38 == 0 (H01, S01) ───────> Briefing (whole band)
         ├─ nothing offered and the story is won ────────────────────────> Menu
         └─ else: load Sherwood (HQ) ─> CampaignMap ─┬─ "Select team" ─> TeamSelect ─ Send ─> advance
                                         ^  M key    └─ "Return to Sherwood" / Esc ─> Playing (camp)
                                         └──── Playing (camp, M) <─ "Select another mission" ┘
```

In the camp `M` opens the map (or the team screen once a mission is chosen); `sherwood.scb`
objectives completed by the deployment zone (= script victory) also send the team. The camp has no
outcome screen.

- `GameFlow` is SDL-free and returns a `Command` (`Load`, `Unload`, `OpenMenu`, `ApplySettings`,
  `Quit`) for the window loop. Tests: `game::tests` (menu → briefing → play → pause → resume /
  restart / quit, victory advances the campaign, defeat retries, mission select outside the campaign).
- Victory/defeat: `ScriptRuntime::outcome()` (the `.scb` `StartUp.CheckVictoryCondition` result,
  1 = victory, 2 = defeat, `notes/script-runtime.md`), else **[inf]** defeat when every active hero
  bound to a script entity is dead, tied (captured), or has zero live action health. HUD portraits use
  live action health; PC profile `+0x92` is visibility, not health.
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
- Round 8: ages advance on the map pick (`FUN_004560d0`, see `notes/campaign.md`), not on victory.
- The player picks the next mission on the campaign map in Sherwood (round 8). Auto-play
  (`Campaign::autoplay_turn`, tests) takes the first of the offer sorted story first, then missions
  a pending story mission needs (transitively: H12 ← DD ← AC), then priority. The four non-playable
  defence records (DA, DB, DC, DD) are resolved when their requirements are done: `FUN_00456190`
  checks campaign value #3 against `+0x68 - +0x6a` and non-hero band size against `+0x70`
  (`FUN_00456270`). Treating this predicate as the battle outcome is **[inf]**; no tactical battle
  is simulated. Still not reproduced: the renown window and `FUN_00452c90` (drops a mission tied to
  the last location).
- A won attack mission is not offered again **[inf]** (otherwise Str02 crowds out Str03 for ever).
- Campaign progress is saved in `campaign.toml` (version 2, `notes/campaign.md`).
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
