# Game flow and campaign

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

Campaign turn (`Campaign::advance` = Game.exe `FUN_004539f0`, details `notes/campaign.md`):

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

arrival (and "Continue" in the camp) is the camp itself, as in Game.exe (the map is
built only from the HUD button `hud+0x22b0` or after a settled defence, `game+0x54`) **[bin]**; the
production report is no longer forced (map button + toast) **[eng]**, see `notes/campaign.md`
"Arriving in Sherwood". In the camp `M` / the HUD button opens the map (or the team screen once a
mission is chosen); `sherwood.scb` objectives completed by the deployment zone (= script victory)
also send the team. The camp has no outcome screen.

- `GameFlow` is SDL-free and returns a `Command` (`Load`, `Unload`, `OpenMenu`, `ApplySettings`,
  `Quit`) for the window loop.
- Victory/defeat: `ScriptRuntime::outcome()` (the `.scb` `StartUp.CheckVictoryCondition` result,
  1 = victory, 2 = defeat, `notes/script-runtime.md`), else **[bin]** (`FUN_004c6ef0`
  `0x4c728a..0x4c73b7`) defeat when any active named hero dies without clovers (`RHPC::OnDie`
  `0x493c10` → msg `0x14` → `0x4dc91d` sets `game+0x4a40`, checked at `0x4c72fd`), any non-`placed_dead`
  civilian (`type & 0x1f == 4`, `+0x490 == 0`) dies (`0x4c7331..0x4c73b7`), or no active PC (`+0x4e8`)
  remains unheld (`+0x5e8 == 0`, set by `0x447030` → `0x49fbb0`) (`0x4c728a..0x4c72f8`; dead/tied heroes
  also count out **[eng]**). HUD portraits use live action health; PC profile `+0x92` is visibility, not
  health.
- Screen texts come from the mission's `.red` record: title `TEXT [name, subtitle, paragraph]`
  (subtitle/paragraph are `NOTUSED` in most missions; the briefing body then is dialog 0, one
  `Speaker: line` per line, plus the objectives), victory / defeat `TEXT` (all strings joined).
  The standalone pre-mission briefing screen on parchment `PIC 0xa2` is an engine screen **[eng]** (in
  Game.exe, `PIC 0xa2` is unused by menus; briefings are shown inside the campaign map via
  `RHShortBriefings` `0x5a3030`; its scroll grows with the text and shrinks the body font on a short window
  **[eng]**, `game::fit_briefing`); the end-of-mission sequence (`OutcomePage::Debrief` → `OutcomePage::Stats`, `ui/stats.rs`) follows `Game.exe` `0x529ab0` on `PIC 0x93` (`496×463`): page 1 shows the `.red` debrief text (`0x529e60`), page 2 shows `RHMissionStat::BuildSummary` (`0x54e090`) fed by `ScriptRuntime::counters` (`MissionCounters`) and `GameFlow::finish_mission`. Mission loading displays `DATA/Interface/Loading.pak` (`ui/loading.rs`, `RHloadingscreen.cpp`) progressively across load steps **[bin]**.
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
  button is enabled only for mission `+0x34` types 1/3/6 (`FUN_00566570` `0x56685d` reads `u32` type into
  `+0x34`) **[bin]**. Callers:
  - script `CheckVictoryCondition == 1` while `+0x4a50 == 0` (`0x4c7215..0x4c7243`), with `show = 0`
    when the current mission (`**(campaign+0x178)`) has type 3 (ambush) or 6 (tactical), else 1;
  - `WinBlazon` #178 (`0x5795c0` → `0x579654`, `show = 1`);
  - `FUN_00514730` mission branch (`0x5148c4`, `show = 1`);
  - console `WINNER` (`0x45cda0`, `0x45d563` / `0x45d5b5`).
- The check's place **[bin]**: layout `0x50a670` makes the bottom bar `+0x1970` at `(0, H − 80)` (`0x50a6fc..0x50a791`) and puts the check in it at
  `(W − 45, 185 − H)` (`0x50b36e..0x50b40b`), i.e. screen `(W − 45, 105)` (child
  coordinates are relative to the bar: as absolute ones the y would be off the screen). Engine **[eng]**: top row left of the objectives button, because its minimap and zoom buttons occupy that spot.
- `FUN_004c6ef0` (level tick, `0x4c6fbe`): `+0x4a51` set and **no PC held by an enemy**
  (`FUN_004e3cd0` = some PC of `+0x493c` has `+0x5e8 != 0`; it also drives `FUN_0050ec40` /
  `FUN_0050ebe0` on the HUD) → flag cleared, yes/no popup `Level.res TEXT 0xf443b[0xeb]` "You've won
  the mission. Do you want to leave now?" (`FUN_0050ea80(text, 0x2a, 1)`, `FUN_004238c0(1)`), then
  `FUN_0050eb80(0)` (abort button off). Its confirm posts game message `(kind 0, code 0x2a)`: handler
  `0x4dc2c0`, second jump table (`0x4dcdac` / index `0x4dcde8`), case `0x2a` → `0x4dcd07` →
  `FUN_004e3260` (`0x4dcd0a`) **[bin]**. While `+0x4a50` is set and a PC is held, each held PC's
  captor button (`BTTN 0xd1`) on his portrait blinks, 25 ticks each way (`FUN_005d9160` → `0x5c9430`) **[bin]**.
- **"No"** **[bin]**: `FUN_0050ea80` binds the popup (class `FUN_00535a30`, `0x478` bytes) to the
  leave button when its third argument is 1 (`popup+0xc0 = 1`, `+0xc4 = HUD+0x27d0`), else to the
  abort button. Opening it disables that button (`0x536475` → `FUN_0050eca0(0)`); closing it
  (`0x5367ce` / `0x53696c`) enables it again (`FUN_0050eca0(1)`). So after "no" the player keeps
  playing with `+0x4a50` set and the leave button enabled, and can leave at any time: the button
  asks the same question (`0x510ac9`). Ambush / tactical missions (`show == 0`) never ask: they get
  the leave button at once and the player leaves with it (they do **not** end by themselves).
  Once the zoom animation (`0x535a30` on `PIC 0xed`) finishes, `0x5368d0` opens the modal `RHMenuYesNo`
  (`0x545220`, also on `PIC 0xed`) whose `BTTN 0x91` (green check) and `BTTN 0x92` (red seal) carry
  tooltips `TEXT 0xf443b[330]` (`0x14a` `"Yes"`, `0x5454e6`) and `[331]` (`0x14b` `"No"`, `0x5454a9`)
  **[bin]**; `[236]` `"Quit"` / `[237]` `"Continue"` are unused by `0x5e23d0`.
- **Reinforcements** **[bin]**: when an unnamed merry man dies (`RHPC::OnDie` `0x493c10`) and `FUN_00452130(profile)`
  finds an unnamed member who is not in the mission (`+0x44 == 0`; one of the same profile if there is one, at random),
  his portrait shows the button `BTTN 0xe0` in its middle (`0x5d9070`, `0x5da1f0`). A click (`0x5d8392`, kind 2 code
  `0x27` → `0x4dc93a`) plays jingle 0 and sets `pc+0x5ec = 100`, counted down per tick (`0x49fbc0`); then code `0x28` →
  `FUN_004e2390`: a member chosen the same way appears off the map behind a random `HIRN/POW ` point, walks in through it
  and on to a free spot within ±50 px (10 tries, `0x4e25e0..0x4e2712`), and the dead man's portrait goes
  (`FUN_004936a0(0)`). Without such a point there is only a log line. Engine: `crate::reinforce`. The new man's sprite is
  the last of the scene; the offer is made once, at the death.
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
epilogue still end at once. Smoke / audit runs count the flag as won (= answering yes). See [runtime](script-runtime.md) for Finalize(0/1).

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

Engine implementation notes:
- ages advance on the map pick (`FUN_004560d0`, see `notes/campaign.md`), not on victory **[bin]**.
- the strategic/defence coat-of-arms rules (`FUN_00514730`, `FUN_00525040`, `FUN_005145b0`,
  `FUN_00456190`, `FUN_004561d0`, `FUN_00456230`) and victory recruits (`FUN_004e3260`) are wired
  into the campaign map (`ui/campaign_map.rs`) and `GameFlow`. Defences (`DA`..`DD`) are settled on
  the map (buying coats, converting merry men, or playing ambushes from `+0x164`). Tactical missions
  no longer sit in main map slots (`FUN_00455f00`), so `Emb09` (`EI`) is no longer delayed by 10–30
  side missions **[bin]**.
- Attack missions are gated to a single strategic level by `+0x54/+0x55` (`FUN_0054c800` `0x54c865`:
  `AA` level 2, `AB` level 4, `AC` level 6) and winning advances the level (`+0x60`), so a won attack
  leaves the offer until a later strategic loss drops the level back (when `0x451b26` resets `+8 = 0`)
  **[bin]**.
- Campaign progress is saved in `campaign.toml` (version 6, `notes/campaign.md`), and mission saves
  (`.rhsav`) carry snapshots (`FUN_00511340`, [save format](save-format.md)).
- The story order with random appearance: H01 → S01 → ambush tutorial → H02 / S02 → H03 → S03 → H04
  → H05 → S04 → H07 → S05 → (attack Str01 and tactical side missions until Emb09 shows) → H09 → H10
  → Str03 → H12

## AI locks

Scripts (`LockAI`, `Freeze`, scripted moves, removed/dead/tied entities — `ScriptRuntime` each
tick) and combat (hit reactions, knocked out, carried — `actions`) both hold NPCs off the AI.
`Ai::set_lock(sprite, LockOwner::{Script, Combat}, on)` keeps one bit per owner; the AI runs only
when no owner holds the NPC, so a hit recovering no longer frees a script's `LockAI`.
`Ai::set_locked` = the script owner.

## Campaign route and endings

Story path (side missions omitted; seed 7):
HA H01 → SA S01 → EZ EmbTut → HB H02 → SB S02 → HC H03 → SC S03 → HD H04 → HE H05 → SD S04 → HF H07 →
SE S05 → EI Emb09 → HG H09 → HH H10 → AB Str02 (with DB/DC/DD defences settled via coats of arms on
the campaign map) → AC Str03 → HI H12 → `Outro.vid` → EY SherwoodOutro (epilogue, 91.8 s) → main menu.
`FUN_00455f00` places tactical missions in the ambush list, allowing EI directly after SE.

- WinMain (`0x40b436`..`0x40b726`, confirmed): a won mission with +0x60 = 9
  at level 9 plays `Data\Cinematics\Outro.vid` (when cinematics are on, `DAT_006c0685`) and sets
  level 10; level 10 loads `Sherwood` + `SherwoodOutro` with the heroes (`FUN_00455810`, only when at
  least 7 royal treasures exist in `campaign+0x84`, `0x40b5be..0x40b5d9` → `FUN_005cb6f0` / `FUN_00456af0`
  **[bin]**) and
  sets 11; a level above 9 after a mission returns to the main menu. Engine: `Campaign::complete`
  (level 10), `Campaign::advance` (epilogue, level 11, then `Finished`), `Campaign::outro_due/over`,
  `GameFlow::advance_campaign` wraps the epilogue in the `Outro` cinematic, `has_next` uses `over()`.
- **Epilogue** — `SherwoodOutro`'s `CheckVictoryCondition` returns 1 on its first poll.
  Its show locks the user at tick 1 and `RecordUnLockUser`s at tick 2294 (~92 s), after which
  crowd sequences loop for ever. `GameFlow::outcome_ready` holds the epilogue's outcome until that
  lock is released (cap 5 min) **[eng]**; the epilogue has no briefing **[eng]**.
- **Cinematics** — `Intro.vid` plays at start-up before the main menu (WinMain
  `0x40b0b0`, skipped for `--mission`, as Game.exe skips it when a level is launched directly); New
  game plays it only if it did not play at start-up **[eng]**; `Outro.vid` before the epilogue. There
  are no other movies (no between-chapter cinematics exist in the data). `State::Cinematic` +
  `Command::PlayCinematic`; the window loop plays it with `video::Cinematic` (skip: Esc / Space /
  Enter / click) and calls `cinematic_done`. Without `ffmpeg` (`Cinematic::finished()` at once) or
  without the file, the flow goes straight on; `--no-cinematics` turns them off.

## Campaign continuity

- New game retains `profile.cpf` skills (Str01–03 need 23/25/27).
- Between strategic and other appearance filters, `FUN_00452c90` excludes the last three missions (`+0x188`, newest first) while at least two remain. Reset their ages. `FUN_00452d20` also resets ages for location exclusions. Persist `history`.
- Continue uses saved `current_over` for the current attempt, including repeats. HQ restores the map or team screen with the same offer. Only v1 rebuilds an empty offer.
- [eng] Defeat, retry and restart restore the mission-start snapshot except failure count and strategic defeat level. Save after each campaign step (`campaign_dirty`).
- Mission saves restore deployed heroes and rewind the campaign (`FUN_00511340`, [snapshot format](save-format.md)). Without a snapshot, an unrelated mission loads as free play. Failure clears `loading_slot`.

- **Strategic defeat** — losing a strategic Attack mission (`AA`/`AB`/`AC`) records `defeated`, drops the strategic level, and clears blazons; `Outcome::Defeat` now offers `"Return to Sherwood"` (`OutcomeChoice::Next`) alongside `Retry` and `Main menu`, and `play_campaign` (`Continue`) skips reloading a defeated strategic mission so it returns to HQ instead of looping. `Campaign::defence_result` is cleared once dismissed/acted on from the campaign map or when departing for a mission, and the strategic map panel includes a clickable `"Return to Sherwood"` button.
- **Victory recruits & negative money clamp** — `GameFlow::absorb_script` counts spared vs killed enemy soldiers (`Role::Guard`, matching `FUN_004e3260` `0x4e32bf..0x4e3330`) instead of player heroes; `Campaign::absorb` clamps `money >= 0` so negative purse deltas can never softlock `Campaign::eligible`.

- **Mission start (review R36 H2/M1/L3)** — after `load_script` (`start`), the session pushes the scripts'
  `Initialize` state into the scene (`ScriptRuntime::apply`) before the HUD, selection and audio read `heroes()`,
  so TOTO PCs that `Initialize` deactivates are never visible. The initial selection is `Scene::start_hero()`:
  the first visible SCOT start hero, else the first visible hero [eng]. In the epilogue (`SherwoodOutro`), while its
  script holds `RecordLockUser`, the session also drops the selection, so its 11 TOTO PCs and Robin cannot be ordered
  [eng]; the input lock itself works in every mission ([runtime](script-runtime.md#input-lock)).

- **Epilogue end** **[bin]**: Game.exe does not wait for the unlock. The script answers 1 at the first check (T = 0), so "You've won
  the mission. Do you want to leave now?" opens in the first second; "No" leaves the show running until the leave button is
  used. The engine plays the show and then ends by itself **[eng]**.
- **TOTO PCs on the HUD** **[bin]**: every PC gets a portrait at load (`0x492006`). `Deactivate` (`0x575695` → `0x4e3660`: `+0x4e8 = 0`,
  message 0xc) takes it off, `Activate` (message 0xb) brings it back; `AddPCToGang` does not touch it. So portrait = active, as
  in the engine. `Deactivate` also empties his three QuickAction slots (`0x57569c`).
