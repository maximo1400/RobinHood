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
  ├─ Next mission / Return to Sherwood (campaign victory, or lost strategic Attack) → Campaign::advance (below)
  ├─ Retry (R) → Briefing (reload; the campaign goes back to how it was when the mission started)
  └─ Main menu (Esc) → Menu
```

Round 8 — campaign turn (`Campaign::advance` = Game.exe `FUN_004539f0`, details `notes/campaign.md`):

```
advance ─┬─ a mission was chosen on the map ─────────────────────────────> Briefing (team = chosen)
         ├─ exactly one offered, table byte +0x38 == 0 (H01, S01) ───────> Briefing (whole band)
         ├─ level 10 (H12 won): Outro.vid, then the epilogue SherwoodOutro ─> Playing (heroes)
         ├─ level 11 (epilogue won) / nothing offered and the story is won ──> Menu
         └─ else: load Sherwood (HQ) ─> Playing (camp) ─ HUD "Select mission" / M ─> CampaignMap
                                         ^                       ┌─ "Select team" ─> TeamSelect ─ Send ─> advance
                                         │                       └─ "Return to Sherwood" / Esc ─> Playing (camp)
                                         └──── CampaignMap <─ "Select another mission" ┘
```

Round 43: arrival (and "Continue" in the camp) is the camp itself, as in Game.exe (the map is
built only from the HUD button `hud+0x22b0` or after a settled defence, `game+0x54`) **[bin]**; the
production report is no longer forced (map button + toast) **[eng]**, see `notes/campaign.md`
"Arriving in Sherwood". In the camp `M` / the HUD button opens the map (or the team screen once a
mission is chosen); `sherwood.scb` objectives completed by the deployment zone (= script victory)
also send the team. The camp has no outcome screen.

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
  The briefing screen uses parchment `PIC 0xa2` **[inf]**; the end-of-mission sequence (`OutcomePage::Debrief` → `OutcomePage::Stats`, `ui/stats.rs`) follows `Game.exe` `0x529ab0` on `PIC 0x93` (`496×463`): page 1 shows the `.red` debrief text (`0x529e60`), page 2 shows `RHMissionStat::BuildSummary` (`0x54e090`) fed by `ScriptRuntime::counters` (`MissionCounters`) and `GameFlow::finish_mission`. Mission loading displays `DATA/Interface/Loading.pak` (`ui/loading.rs`, `RHloadingscreen.cpp`) progressively across load steps **[bin]**.
- **Mission score formula (`AddCampaignValue(2, delta)` `0x450b60` + `FUN_004e3260`)** **[bin]**:
  `+50` per hostile soldier killed (`0x4a5a3d`), `+70` per living KO'd or tied hostile soldier on victory (`0x4e3315`), `+1000` on winning a non-ambush mission (`mission_type != 3`, `0x4e33be`), `+(amount * 10) / 100` per money coffer bonus collected (`0x497a68`), `+1000` per royal treasure / relic collected (`0x497ae6`), `+100` per hero experience level-up (`0x49fcbb`). Duration is recorded in seconds (`0x50e824`) and formatted `HH:MM` (`0x5e2bf0`).
- Settings: volumes → mixer (`set_sfx_volume`, `set_music_volume`; dialogue volume has no mixer
  channel yet), "display outlines" → `SceneRenderer::outlines`. Difficulty is stored only.

## Mission end: victory flag and end tally (`FUN_004e3220` / `FUN_004e3260`, audit B1)

There is no separate "battle mode". `game+0x4a50` is the **victory reached** flag of every mission
(the review's "battle mode" reading was wrong) **[bin]**:
- `FUN_004e3220(show)` (`0x4e3220`): `+0x4a50 = 1`, `+0x4a51 = show`; with `show == 0` it calls
  `FUN_0050eca0(1)`, `FUN_0050eb80(0)` instead of asking **[bin]**: on the HUD (`DAT_006c0b3c`) these
  enable the **leave** button `+0x27d0` (flag `+0x3558`, `DEFAULT.RES BTTN 0x119`, green check,
  `0x50dc83`) and disable the **abort** button `+0x28bc` (flag `+0x3559`, `BTTN 0x11a`, red cross,
  `0x50dd9a`). HUD click handler (`0x510a8b`): in a mission (`+0x5a == 0`) the leave button opens
  "You've won the mission. Do you want to leave now?" (`[0xeb]`, `FUN_0050ea80(text, 0x2a, 1)`),
  the abort button "Do you really want to abort this mission?" (`[0xee]`, `FUN_0050ea80(text,
  0x2a, 0)`; message `0x2a` with `+0x4a50` clear = lost). At mission start (`0x50e0e7`) the abort
  button is enabled only for mission `+0x34` types 1/3/6 **[bin; inf: `+0x34` = type]**. Callers:
  - script `CheckVictoryCondition == 1` while `+0x4a50 == 0` (`0x4c7215..0x4c7243`), with `show = 0`
    when the current mission (`**(campaign+0x178)`) has type 3 (ambush) or 6 (tactical), else 1;
  - `WinBlazon` #178 (`0x5795c0` → `0x579654`, `show = 1`);
  - `FUN_00514730` mission branch (`0x5148c4`, `show = 1`);
  - console `WINNER` (`0x45cda0`, `0x45d563` / `0x45d5b5`).
- `FUN_004c6ef0` (level tick, `0x4c6fbe`): `+0x4a51` set and **no PC held by an enemy**
  (`FUN_004e3cd0` = some PC of `+0x493c` has `+0x5e8 != 0`; it also drives `FUN_0050ec40` /
  `FUN_0050ebe0` on the HUD) → flag cleared, yes/no popup `Level.res TEXT 0xf443b[0xeb]` "You've won
  the mission. Do you want to leave now?" (`FUN_0050ea80(text, 0x2a, 1)`, `FUN_004238c0(1)`), then
  `FUN_0050eb80(0)` (abort button off). Its confirm posts game message `(kind 0, code 0x2a)`: handler
  `0x4dc2c0`, second jump table (`0x4dcdac` / index `0x4dcde8`), case `0x2a` → `0x4dcd07` →
  `FUN_004e3260` (`0x4dcd0a`) **[bin]**. While `+0x4a50` is set and a PC is held, each held PC's
  portrait gets `FUN_005d9160` **[bin; unk: effect]**.
- **"No"** **[bin]**: `FUN_0050ea80` binds the popup (class `FUN_00535a30`, `0x478` bytes) to the
  leave button when its third argument is 1 (`popup+0xc0 = 1`, `+0xc4 = HUD+0x27d0`), else to the
  abort button. Opening it disables that button (`0x536475` → `FUN_0050eca0(0)`); closing it
  (`0x5367ce` / `0x53696c`) enables it again (`FUN_0050eca0(1)`). So after "no" the player keeps
  playing with `+0x4a50` set and the leave button enabled, and can leave at any time: the button
  asks the same question (`0x510ac9`). Ambush / tactical missions (`show == 0`) never ask: they get
  the leave button at once and the player leaves with it (they do **not** end by themselves).
  `[236]` "Quit" / `[237]` "Continue" follow the question in the table **[obs; inf: popup labels]**.
- Reinforcements (same handler, first jump table `0x4dcd2c` / index `0x4dcd84`, kind 2 code `0x28`
  → `0x4dc956`, also console `0x45eb44`): `FUN_004e2390(pc)` brings in a random undeployed unnamed
  band member (`FUN_00452130`, same profile first, band record `+0x44 = 1` = deployed) for a dead PC
  and hides the dead PC's portrait (`FUN_004936a0(0)`) **[bin; unk: who posts 2/0x28]**.
- `FUN_004e3260` (`0x4e3260`) is the **one mission-end routine** for every end (party down
  `0x4c72eb`, script 2 `0x4c7201`, the two camera defeats `0x4c731f` / `0x4c73b7`, `+0x4a53`
  `0x4c708e`, the popup `0x4dcd0a`) **[bin]**:
  1. `FUN_00456540(+0x4a50, 0)` (record won / lost in the campaign);
  2. counts enemy soldiers (`type & 0x1f == 0x14`, `vfunc+0x130() == 1`): alive (`vfunc+0xcc() > 0`,
     also `+0x4a6c += 1`) / dead; +70 score per living one whose class `[+0x50]+0x8c == 0x12` or with
     `+0x1ce` set (KO'd / tied);
  3. `FUN_004a05a0` on each lucky PC (`FUN_0049f510`);
  4. `+0x4a50 == 0` → `+0x4a74 = 0`, `+0x4a54 = 1` (**lost**). Else campaign values 4 += alive,
     5 += dead, 2 += the +70s, 2 += 1000 unless the current mission's type is 3; recruits =
     `__ftol(FUN_0055dbb0())` (the `+0x64/+0x66` formula in `campaign.md`), each `FUN_004524b0(0xffff)`,
     `+0x4a74 = recruits`; with an active strategic mission (`campaign+0x180`)
     `FUN_00514730(0, 0, 0, 1)`; `+0x4a52 = 1` (**won**).
- `FUN_004c6ef0` then returns 2 on `+0x4a52` (won; `Finalize(0)` `0x404480`), 1 on `+0x4a53`
  (after another `FUN_004e3260`), 3 on `+0x4a54` (lost; `Finalize(1)`). So any end after the victory
  flag (even the party down) is a won mission **[bin]**.
- `0x4c4acd` (in `FUN_004c4570`) is only the mission save/load serializer reading `+0x4a50` (then
  `+0x4a51`, error lines `0xa1c` / `0xa1d`) **[bin]**, not a per-mission setting.

**Strategic attacks (type 1: Str01 AA, Str02 AB, Str03 AC; goal 12, reserve 5 / 6 / 7)** **[bin]**:
their `CheckVictoryCondition` never returns 1; they end on coats of arms. `WinBlazon` #178
(`0x5795c0`): the bonus must be live (`+0x12`, else script error), `+0x12 = 0`, campaign value 3 +=
`+0xae`; if the current mission's type is 1 and value 3 ≥ its `+0x68` → `FUN_004e3220(1)`; then (unless
`DAT_006c05c4`) `FUN_0050ed40()` and `FUN_00514730(0, 0, 0, 0)`, whose mission branch (`+0x5a == 0`)
for type 1 calls `FUN_005cc900(0)` and repeats the goal test. `LoseBlazon` #179 (`0x5796d0`): only
on a taken bonus (`+0x12 == 0`): `+0x12 = 1`, value 3 −= `+0xae` (`FUN_00450be0`); it never clears
`+0x4a50`. At the tally, `FUN_00514730(…, 1)` sets value 3 to 0 once the goal is reached. The levels
hold coats worth exactly 12 (Str01 9 shields 2+1+2+2+1+1+1+1+1, Str02 6 shields 3+2+1+2+3+1, Str03 12
× 1) **[obs]**, so the level must win the `reserve` share on top of the map's `goal − reserve`.
Losing = the usual mission failure (party down, `+0x4a54`) → `FUN_00456540(0)` strategic loss.

Engine **[eng]**: `GameFlow::check_blazon_victory` (game.rs), called once per tick from `main.rs`
after the script tick: when the level's net coats (`game::level_coats`, #178 minus #179, bonus
values) rise and the campaign's coats + level coats (`GameFlow::blazon_goal`) reach the goal of an
`MissionType::Attack` mission, the script outcome becomes `Victory` (the victory flag, asked about
below); the existing end path then
does the tally (`collect_mission_stats` +70 / +1000, `GameFlow::absorb_script` survivors and coats,
`Campaign::complete` recruits, level +0x60, `strategic_mission_end` coats → 0). Outside the
campaign the map share `goal − reserve` is assumed. `rhsmoke` (mission runs) and the audit explorer `rhaudit` call
`check_blazon_victory` per tick too.

Victory flow **[eng]** (R39): `host.outcome == Some(Victory)` is the flag `+0x4a50`;
`script::host::VictoryGate` holds `FUN_004e3220`'s effects (`ask` = `+0x4a51`, the leave button,
the open popup, "yes", a later script 2) and is saved (mission save v22). `GameFlow::mission_end`
(main loop, no popup open) ends a defeat at once; on the flag it runs `VictoryGate::reach(show)`
(`GameFlow::victory_asks`: false for `MissionType::Ambush` / `Tactical`), ends won after "yes", a
later script result 2 (`runtime.rs`, was ignored) or the party down, and otherwise opens the pending
question once no hero is held (`game::hero_held`). The popup (`ui::leave_prompt`) uses the dialogue
menu look (green check = leave, red seal = keep playing; Return/Y, Esc/N); the HUD shows the leave
button (`BTTN 0x119`, engine position left of the objectives toggle) while enabled. The HQ and the
epilogue still end at once. Smoke / audit runs count the flag as won (= answering yes). Victory-flow tests:
`game::tests::victory_asks_to_leave_and_yes_ends_as_won`,
`victory_no_keeps_playing_and_a_later_party_down_still_wins`,
`ambush_and_tactical_victories_enable_the_leave_button_without_asking`,
`defeat_ends_at_once_and_the_victory_gate_is_saved`. Tests: `game::tests::strategic_attacks_are_won_with_coats_of_arms`,
`strategic_attacks_are_lost_when_the_party_is_down`, `coats_of_arms_victory_needs_the_goal`.
`Finalize(0/1)` (audit B7) still needs a runtime entry point (WP-C) **[unk: engine]**.

## Campaign (`profile.cpf` section 5, `RHCampaign.cpp`)

The mission table (63 records, compiled from `Missions.csv`; serializer `FUN_00566570`, layout in
the `campaign.rs` module doc) holds per mission: two-letter id (= `.red` code `RHLevelXX`), location,
`.rhm` file (or `Impossible_mission`), type (0 story, 1 attack, 3 ambush, 4 HQ, 5 defence,
6 tactical), location id, lifetime, obligatory flag, money window (`+0x40/+0x44`, campaign value 1),
required / excluded mission ids, band size window (`+0x48/+0x4a`), appearance chance %, priority,
required PCs, strategic level gate (`+0x54/+0x55..+0x5d`), level changes (`+0x60..+0x62`), victory
recruit range (`+0x64/+0x66`), coat-of-arms strategy (`+0x68..+0x70`), and three music names.

Offer for one campaign turn (`FUN_00451a90` + `FUN_00451b70`), confirmed in Game.exe:
1. Candidates (`FUN_0054c800` / `FUN_0054c6f0`): money window (`200000` = open), band size window,
   strategic level gate, all required ids resolved (`1` won or `2` lost), no excluded id resolved.
   Strategic missions newly entering the offer reset their resolved state (`0x451b26`) while keeping
   coat price. Story missions exclude themselves; tactical/ambush missions do not.
2. Lifetime (`FUN_004526f0`): each candidate has an age (turns on offer). A story mission whose age
   is `lifetime − 1` becomes the only candidate and every other age resets to 0. A candidate whose
   age reached its lifetime drops out *for this turn* with its age reset to 0 (it can come back); a
   strategic one (attack 1 / defence 5) not played calls `FUN_00456540(0)` (defeated, level `+0x61`,
   coats cleared).
3. Obligatory (`FUN_00452e70`): an obligatory candidate is the only one.
4. Strategic appearance (`FUN_00452810`) & strategic split (`FUN_00455f00`): the first strategic
   candidate becomes the active one (`+0x180`); other strategic candidates drop, and tactical (type 6)
   missions move to the ambush list (`+0x164`) while a strategic mission is active (or drop otherwise).
5. Recently played (`FUN_00452c90`) & other appearance (`FUN_00452a50`): a fresh candidate (age 0) is
   dropped when `rand() % 101 > chance`.
6. One per location (`FUN_00452d20`): sorted by location name then priority (`FUN_0054c780`); per
   location id only the lowest priority number stays (equal priorities = assertion "two candidate
   missions"). A second pass runs steps 2, 3, 5, 6 on the ambush list.

Engine choices **[inf / stand-in]**:
- Round 8: ages advance on the map pick (`FUN_004560d0`, see `notes/campaign.md`), not on victory.
- Round 15: the strategic/defence coat-of-arms rules (`FUN_00514730`, `FUN_00525040`, `FUN_005145b0`,
  `FUN_00456190`, `FUN_004561d0`, `FUN_00456230`) and victory recruits (`FUN_004e3260`) are wired
  into the campaign map (`ui/campaign_map.rs`) and `GameFlow`. Defences (`DA`..`DD`) are settled on
  the map (buying coats, converting merry men, or playing ambushes from `+0x164`). Tactical missions
  no longer sit in main map slots (`FUN_00455f00`), so `Emb09` (`EI`) is no longer delayed by 10–30
  side missions.
- A won attack mission is not offered again **[inf]** (otherwise Str02 crowds out Str03 for ever).
- Campaign progress is saved in `campaign.toml` (version 3, `notes/campaign.md`), and mission saves
  (`.rhsav`) carry `<slot>.campaign.toml` sidecars (`FUN_00511340`).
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

Result (`rhsmoke --campaign --seeds 1,7,42`, round 15, all OK):

| seed | won | HQ visits | levels loaded | retries | quit/continue | save round trips |
|---|---|---|---|---|---|---|
| 1 | 23 | 30 | 55 | 6 | 12 | 27 |
| 7 | 20 | 30 | 49 | 6 | 12 | 25 |
| 42 | 20 | 30 | 49 | 6 | 12 | 25 |

Story path (side missions omitted; seed 7):
HA H01 → SA S01 → EZ EmbTut → HB H02 → SB S02 → HC H03 → SC S03 → HD H04 → HE H05 → SD S04 → HF H07 →
SE S05 → EI Emb09 → HG H09 → HH H10 → AB Str02 (with DB/DC/DD defences settled via coats of arms on
the campaign map) → AC Str03 → HI H12 → `Outro.vid` → EY SherwoodOutro (epilogue, 91.8 s) → main menu.
Moving tactical missions into the ambush list per `FUN_00455f00` lets `EI` (Emb09) appear right after
`SE` instead of waiting 10–30 side missions.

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
- **Mid-mission save of another mission** — loading a `.rhsav` (v7) restores its deployed hero team directly from the payload (passing it to `Scene::load_with_team`, preventing sprite-count mismatches on custom teams even without a sidecar) and restores its `<slot>.campaign.toml` sidecar (`MissionCampaign` start + live state, matching `FUN_00511340`), rewinding the campaign when an older save is loaded; a save without a sidecar still plays as a free mission if it does not match the current campaign mission. Failed loads clear `loading_slot`.
- **Defeated strategic Attack loop & stale defence banner** — losing a strategic Attack mission (`AA`/`AB`/`AC`) records `defeated`, drops the strategic level, and clears blazons; `Outcome::Defeat` now offers `"Return to Sherwood"` (`OutcomeChoice::Next`) alongside `Retry` and `Main menu`, and `play_campaign` (`Continue`) skips reloading a defeated strategic mission so it returns to HQ instead of looping. `Campaign::defence_result` is cleared once dismissed/acted on from the campaign map or when departing for a mission, and the strategic map panel includes a clickable `"Return to Sherwood"` button.
- **Victory recruits & negative money clamp** — `GameFlow::absorb_script` counts spared vs killed enemy soldiers (`Role::Guard`, matching `FUN_004e3260` `0x4e32bf..0x4e3330`) instead of player heroes; `Campaign::absorb` clamps `money >= 0` so negative purse deltas can never softlock `Campaign::eligible`.

- **Mission start (review R36 H2/M1/L3)** — after `load_script` (`start`), the session pushes the scripts'
  `Initialize` state into the scene (`ScriptRuntime::apply`) before the HUD, selection and audio read `heroes()`,
  so TOTO PCs that `Initialize` deactivates are never visible [eng]. The initial selection is `Scene::start_hero()`:
  the first visible SCOT start hero, else the first visible hero [eng]. In the epilogue (`SherwoodOutro`), while its
  script holds `RecordLockUser` (#54, "lock player input"), the session drops the selection and ignores mouse
  buttons and keys other than Esc, so its 11 TOTO PCs and Robin cannot be ordered [eng: Game.exe locks input in
  every mission; the engine gates only the epilogue].

Left open:
- Whether the epilogue really waits for `RecordUnLockUser` in Game.exe (rather than for some other end)
  is not confirmed.
- Whether Game.exe's HUD portraits list TOTO PCs before `AddPCToGang` (gang list vs the level PC list
  `+0x4940`) is [unk].

