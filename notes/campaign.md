# Campaign map, Sherwood HQ and the band (round 8, workstream Z)

Engine: `engine/src/campaign.rs` (turn, band, team, recruits), `engine/src/game.rs` (states
`CampaignMap` / `TeamSelect`, script linking), `engine/src/ui/campaign_map.rs` (screens),
`engine/src/script/host.rs` (natives), `engine/src/save/campaign.rs` (save v2).
Mission table / offer rules: `notes/game-flow.md`. **[c]** = confirmed in Game.exe, **[inf]** =
inferred, **[eng]** = engine choice.

## Campaign object (`DAT_006c07fc`) [c]

| offset | meaning |
|---|---|
| +0x100 | strategic level (0xff none), set by `FUN_00456e40` from the mission's +0x60/+0x61/+0x62 |
| +0x118 | band: member objects (+0x40 profile ptr, +0x14 health ≤ 100) |
| +0x128 | lost members (captured); `FUN_00455bf0` returns one with health restored |
| +0x148 | campaign mission entries, 0xc bytes each (first = HQ) |
| +0x158/+0x15c | offer vector of `{mission*, u16 age}` |
| +0x174 / +0x178 / +0x17c | previous / current / chosen-on-map mission |
| +0x188 | history (max 3) |
| +0x1b4 | next mission team (members) |
| +0x1c0 | set when #241 brought back a lost member |

Game object flag `DAT_006c0b3c+0x57` ("select team" mode): set by the map's "Select team" button
(0x5358d0 → `FUN_0050ed10(1)`), cleared by the other confirm (0x535910). With 0 the HUD shows the
chosen-mission widget (`FUN_0050ed40` → `FUN_005db920`).

## Turn [c]

`FUN_004539f0` (next thing to load): chosen set → current = chosen; else rebuild the offer
(`FUN_00451a90`); exactly one offered and its table byte +0x38 == 0 → load it directly
(`FUN_00453b70` takes it off the offer, `FUN_00455650` team = whole band); else current = HQ
(Sherwood). previous = old current.

Map pick `FUN_004560d0`: chosen = entry, removed from the offer with age 0; every other offered
mission ages by one (only on its first turn when lifetime ≥ 1000). The engine does exactly this in
`Campaign::choose`; the old "age on victory" rule is gone.

Mission table extras (`FUN_00566570`): +0x38 direct flag (`via_hq` = byte != 0: only H01, S01,
SherwoodOutro are direct), +0x60..+0x62 level on victory / defeat / expiry (HD 1, DA 2, HE/AA 3,
DB 4, AB 5, DC 6, AC 7, DD 8, HI 9; defence also 0/1/3/5 on loss), seven `u16`s at +0x64,
required PCs (+0x78), and nine skill flags (+0x88, skill ids 21..29). The SCOT level loader writes
the number of deployment starts to +0x72 (read from the SCOT count at `0x56bd00`; fallback 5 for
out-of-date mission data at `0x56bfd4` / `0x56c05f`). #174 returns this count for the selected mission,
or 5 when no mission is selected.

The four non-playable type-5 records are DA, DB, DC and DD. Their `requires` links are DB, SD, AB and
AC respectively. `FUN_00456190` checks campaign value #3 (`campaign+0xa0`, confirmed by the getter
`FUN_00452030`) against mission `+0x68 - +0x6a`, then counts non-hero band members (`FUN_00456270`)
against `+0x70`. The engine resolves a due defence with these gates and the table's success/failure
level bytes; interpreting the predicate as the battle outcome is **[inf]**, not a recovered combat
simulation.

Location ids: 1–3 forest crossroads (Croisement01..03), 4 Derby, 5 Leicester, 6 Lincoln,
7 Nottingham, 8 Sherwood (HQ, no map slot), 9 York.

## Campaign map (`RHMenuCampaignMap.cpp`) [c]

Constructor `FUN_00525de0`, open `FUN_00527d20`, markers `FUN_00527c00`, banners `FUN_00527ae0`,
reset `FUN_005284b0`. `DEFAULT.RES PIC 0x7b` 629×480 (the blue flags are part of the picture).
Per location (positions relative to the map):

| loc | button BTTN @ | marker PIC @ | Richard banner `PIC 0xe1` @ |
|---|---|---|---|
| 1 | 0x82 (214,145) | 0xee (220,178) | – |
| 2 | 0x83 (240,298) | 0xee (246,331) | – |
| 3 | 0x84 (349,137) | 0xee (355,170) | – |
| 4 Derby | 0x80 (70,198) | 0xef (102,260) | (109,176) |
| 5 Leicester | 0x81 (413,339) | 0xef (443,369) | (452,316) |
| 6 Lincoln | 0x7e (427,57) | 0xef (474,106) | (486,33) |
| 7 Nottingham | 0x7f (307,238) | 0xef (349,299) | (319,217) |
| 9 York | 0x7d (126,48) | 0xef (171,89) | (173,33) |

Banners by level: 1–2 Leicester; 3–4 + Lincoln; 5–6 + Derby; 7–8 + York; 9 + Nottingham. A
mission's last turn blinks its marker (slot +0x9a). Army-arrow overlays `PIC 0xe3..0xec` per level
and the merry-men image `BTTN 0xf0` are not drawn **[eng]**. The info panel under the map (title,
type, location, required PCs, `.red` briefing text) and its buttons are an engine layout **[eng]**;
strings `Level.res TEXT 0xf443b` [253] [255] [297]–[303] [323] [324].

## Sherwood (HQ) and `sherwood.scb` [c]

- `Zone_de_deployement` EnterZone (PCs only): flag57 == 0 and #163 ≥ #174 → SendAway; #172 == 0
  (nothing chosen) → SendAway; else #165 AddPCToNextMissionTeam, and when #170 (team valid)
  complete objectives 1–3 (= victory → the engine leaves the camp). ExitZone → #166.
- ProcessMessage 1000 sends the selected PCs to the zone, 1001 InitializeProductionZones (#199,
  #200), 2 = Robin's "hurry" speech loop while flag57.
- PostInitialize: #261 → popup 36 (a lost man came back), campaign values 0/10 → popups 0/34/35;
  hourglass: #172 != 0 → map objectives; #172 == 'HB' special case.
- Engine: the team screen (`TeamSelect`) stands in for walking PCs into the zone **[eng]**; the
  camp still runs its script with the HQ link (natives below) so either path works.

## Natives (`script/host.rs`)

| # | name | Game.exe | engine |
|---|---|---|---|
| 163/164 | team size / member PC | 0x5791d0 / 0x5791f0 | `hq.team` in the HQ [c] |
| 165 | AddPCToNextMissionTeam | 0x579210 → `FUN_00455400` (pc +0x92=1, +0xa0=0, +0xa4=2) | adds profile [c] |
| 166 | RemovePCFromNextMissionTeam | `FUN_004555f0` | [c] |
| 167/168 | required PC count / PC i | chosen +0x78, `FUN_004e3090` by profile +0x5fc | [c] |
| 169 | IsPCRequired | profile in +0x78 | [c] |
| 170 | IsTeamValid | `FUN_00453cd0` (all required in team + skill list +0x88) | required PCs and profile skills (IDs 21..29); `FUN_00457480` / `FUN_004574b0` |
| 171 | previous mission id | +0x174 | [c] |
| 172 | chosen mission id | +0x17c, 0 none | [c] |
| 173 | flag57 | | [c] |
| 174 | needs location 8 else error; chosen +0x72 or 5 | 0x579300 | deployment-start count from SCOT; 5 if no chosen mission |
| 199/200 | SetProductionZone / AddProductionZonePoint | `FUN_00456a10`, `FUN_00580330/220` | recorded only |
| 232 | AddPCToGang | 0x57afe0 → `FUN_004522e0` | band join [c] |
| 241 | SetProfileExperiences(i, a, b) | 0x57b2b0 → `FUN_004524b0(i−1)` | recruit [c], see below |
| 242 | SetExperiences(pc, a, b) | 0x57b2f0 → `FUN_00485220` | [c] |
| 257 | SelectPC | 0x57bdb0 (UI cmd 0x12 / 0xd) | selection [c] |
| 258 | HasAnyActionSelected | 0x57bed0 (HUD slot +0xa2) | armed order [c] |
| 261 | flag +0x1c0 | | [c] |
| 17 | ShowDialogBox | 0x5714a0 → `FUN_0052b070` | recorded (H05) |
| 262 | ScreenEffect | 0x57bff0: fade out then in over n frames | black fade overlay (H04) |

Recruits (#241, `FUN_004524b0`): when lost members exist and `rand() & 1`, a lost member returns
(+0x1c0 = 1); else a new member with non-hero profile `i − 1` (profiles with +0x35 == 0: 7–9 merry
men) or a random one when out of range; then experiences (combat, archery) via `FUN_0051d540`.
Rescues via #232: S01 (Stuteley), S02–S05, H04, H05, H07 (H07: two + `#241(3, 50, 0)`).

## Band between missions [inf / eng]

- Robin starts alone; members join through #232 / #241 when the mission script ran (absorbed at
  mission end). A v1 save or the autoplay tests rebuild rescues from the won story missions
  (`band_from_history`: SA Stuteley, SB Will Scarlet, SC Little John, SD Friar Tuck, SE Marian).
- After a mission: a hero down (dead/KO) is wounded (health 50); a tied (captured) merry man goes to
  the lost list; tied heroes only wounded. A visit to Sherwood heals everybody. **[inf]**
- Team cap 5 (`MAX_TEAM`) **[inf]**; required PCs (+0x78) cannot leave; Robin's two profiles
  (RobinHood / RobinTown) count as one.
- Team → level: `Scene::load_with_team` fills SCOT hero slots whose `last` is 0 with the chosen team
  (`campaign::assign_team`); slots with a fixed hero keep it.

## Save (`campaign.toml`, version 2)

Adds `chosen`, `current`, `previous`, `level`, `money`, `prepare` (flag57), `flag_1c0`,
`band`/`lost` (`profile:health:R|W:combat:archery`), `team` (band indices), `[values]`
(`SetCampaignValue`). A version 1 file loads with defaults and `band_from_history`; tests
`save::tests::campaign_round_trip`, `campaign_v1_file_migrates`.

## Open questions

- The defence predicate is confirmed, but whether it means battle success, battle eligibility, or a
  separate strategy transition remains uncertain; no battle simulation has been recovered.
- How the original wounds / captures band members after a defeat; healing rule.
- Renown window (+0x64 words) and army overlays `PIC 0xe3..0xec` unused.
