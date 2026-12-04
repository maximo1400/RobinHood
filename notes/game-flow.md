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
  ├─ Retry (R) → Briefing (reload; the campaign goes back to how it was when the mission started)
  └─ Main menu (Esc) → Menu
```

Round 8 — campaign turn (`Campaign::advance` = Game.exe `FUN_004539f0`, details `notes/campaign.md`):

```
advance ─┬─ a mission was chosen on the map ─────────────────────────────> Briefing (team = chosen)
         ├─ exactly one offered, table byte +0x38 == 0 (H01, S01) ───────> Briefing (whole band)
         ├─ level 10 (H12 won): Outro.vid, then the epilogue SherwoodOutro ─> Playing (heroes)
         ├─ level 11 (epilogue won) / nothing offered and the story is won ──> Menu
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
  is simulated. Still not reproduced: the renown window. `FUN_00452c90` (round 14, confirmed) is the
  "recently played" filter (history `+0x188`, below), not a location rule.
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

## Playthrough check (round 14)

Driver: `engine/src/playthrough.rs` (`playthrough::walk`, test
`playthrough::tests::campaign_plays_from_new_game_to_the_outro`, seeds 1, 7, 42 + a run without
cinematics) and `rhsmoke --campaign [--no-load] [--seeds …] [--ticks N] [-v]`, which also loads every
level the walk reaches (with the campaign team, script linked to the campaign, 100 ticks; the
epilogue until it ends) and hands the script effects back (`absorb_script`). The walk only uses
`GameFlow` the way the window loop does: start-up intro → New game → briefing → mission → forced
outcome → outcome screen → HQ map (pick the first marker: story first) → team screen → … → Outro →
epilogue → main menu. On the way: every 4th mission is lost once and retried (the campaign must be
unchanged except the failure count), every 5th HQ visit / mission quits to the main menu, reloads
`campaign.toml` into a fresh campaign (as a restart) and "Continue"s, every 3rd victory saves and
reloads `campaign.toml` (the progress must round-trip exactly), `settings.toml` round-trips once; the
map close / reopen and "Select another mission" are tried once. Rescues the scripts would make
(#232) are applied with `band_from_history`.

Result (`rhsmoke --campaign --seeds 1,7,42`, all OK, ~25 s per run with levels):

| seed | won | HQ visits | levels loaded | retries | quit/continue | save round trips |
|---|---|---|---|---|---|---|
| 1 | 48 | 46 | 124 | 16 | 24 | 41 |
| 7 | 40 | 38 | 101 | 12 | 19 | 33 |
| 42 | 40 | 38 | 101 | 12 | 19 | 33 |

Story path (side missions omitted; seed 7):
HA H01 → SA S01 → EZ EmbTut → HB H02 → SB S02 → HC H03 → SC S03 → HD H04 → HE H05 → SD S04 → HF H07 →
SE S05 → AB Str02 (seed 42: AA Str01) → EI Emb09 → HG H09 → HH H10 → AC Str03 → HI H12 →
`Outro.vid` → EY SherwoodOutro (epilogue, 91.8 s) → main menu. Between S05 and Emb09 the forest
slots are held by tactical missions (priority 2–4 beat Emb09's 51 per location, as in Game.exe), so
10–30 side missions are played there. Without scripts no merry man is recruited, so the defences
(DA..DD) resolve as lost (`FUN_00456190` gate) and the level ends at 5 before H12 sets 9.

Issues found and fixed:
- **Outro never reached** — after H12 the outcome screen had no "Next" and the epilogue level was
  never loaded. Game.exe WinMain (`0x40b436`..`0x40b726`, confirmed): a won mission with +0x60 = 9
  at level 9 plays `Data\Cinematics\Outro.vid` (when cinematics are on, `DAT_006c0685`) and sets
  level 10; level 10 loads `Sherwood` + `SherwoodOutro` with the heroes (`FUN_00455810`, only when
  the 7 HQ production zones at campaign +0x84 exist — assumed once the HQ was visited **[inf]**) and
  sets 11; a level above 9 after a mission returns to the main menu. Engine: `Campaign::complete`
  (level 10), `Campaign::advance` (epilogue, level 11, then `Finished`), `Campaign::outro_due/over`,
  `GameFlow::advance_campaign` wraps the epilogue in the `Outro` cinematic, `has_next` uses `over()`.
- **Epilogue ended at once** — `SherwoodOutro`'s `CheckVictoryCondition` returns 1 on its first poll.
  Its show locks the user at tick 1 and `RecordUnLockUser`s at tick 2294 (~92 s), after which
  crowd sequences loop for ever. `GameFlow::outcome_ready` holds the epilogue's outcome until that
  lock is released (cap 5 min) **[eng]**; the epilogue has no briefing **[eng]**.
- **Cinematics not hooked** — `Intro.vid` plays at start-up before the main menu (WinMain
  `0x40b0b0`, skipped for `--mission`, as Game.exe skips it when a level is launched directly); New
  game plays it only if it did not play at start-up **[eng]**; `Outro.vid` before the epilogue. There
  are no other movies (no between-chapter cinematics exist in the data). `State::Cinematic` +
  `Command::PlayCinematic`; the window loop plays it with `video::Cinematic` (skip: Esc / Space /
  Enter / click) and calls `cinematic_done`. Without `ffmpeg` (`Cinematic::finished()` at once) or
  without the file, the flow goes straight on; `--no-cinematics` turns them off.
- **Missions that could not be selected** — `Campaign::reset` (New game) dropped the PC skill table
  read from `profile.cpf`, so every mission with a required skill (Str01–03 need skills 23/25/27)
  could never get a valid team after New game. Kept now.
- **"Recently played" filter missing** — `FUN_00452c90` (between the strategic and the other
  appearance filters): the last three missions played (`+0x188`) leave the candidates, newest first,
  while at least two remain, with their age reset. Without it the same tactical mission came back
  turn after turn (one seed needed ~140 missions to reach Emb09). Also `FUN_00452d20` resets the age
  of each mission it drops for its location. History is saved (`history` in `campaign.toml`).
- **Continue replayed / skipped the wrong mission** — "Continue" decided "mission in progress" from
  `done`, which is wrong for repeatable side missions (quitting a replayed Tac02 went to the HQ) and
  for a won mission left by "Main menu" (fine only for story missions). `Campaign::current_over`
  (saved) now says whether the current mission was won. "Continue" in the HQ goes back to the map
  (or team screen) with the same offer instead of starting a new turn (which re-rolled the random
  appearance and moved `previous`).
- **Save/load lost the empty offer** — `CampaignProgress::apply_to` rebuilt an empty offer, so a
  save made after picking the only offered mission re-offered it and rolled the RNG; it now only
  rebuilds for version 1 files.
- **Defeat → retry did not restore the state** — the script's effects (wounded / captured men,
  recruits, campaign values, money) were absorbed on a defeat and kept for the retry. `GameFlow`
  now snapshots the campaign when a campaign mission starts; a defeat or a restart / retry goes back
  to it, keeping only the failure counter (and a strategic mission's defeat level) **[eng]**.
- **Campaign saved too rarely** — only at New game and at a mission's end; a pick on the map or a sent
  team was lost when the game was closed. `GameFlow::campaign_dirty` makes the window loop save
  `campaign.toml` after every campaign step.
- **Mid-mission save of another mission** — loading a `.rhsav` marked "in campaign" for a mission
  that is not the campaign's current one would have recorded its victory into the campaign; it now
  plays as a free mission (the `.rhsav` holds no campaign progress).

Left open:
- Mission saves (`.rhsav`) do not carry the campaign, so loading an older campaign save cannot
  rewind the campaign; such a save plays outside the campaign.
- Defences are resolved by the `FUN_00456190` predicate only (no battle); with few merry men they
  are lost and Richard's level drops — the story still goes on, as in the table.
- The renown window (+0x40/+0x44) is not applied; whether the epilogue really waits for the unlock
  in Game.exe (rather than for some other end) is not confirmed.

