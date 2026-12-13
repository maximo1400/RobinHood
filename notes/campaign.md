# Campaign map, Sherwood HQ and the band (round 8, workstream Z)

Engine: `engine/src/campaign.rs` (turn, band, team, recruits, Sherwood production), `engine/src/game.rs` (states
`CampaignMap` / `TeamSelect` / `ProductionReport`, script linking), `engine/src/ui/campaign_map.rs` &
`engine/src/ui/production_report.rs` (screens), `engine/src/script/host.rs` (natives), `engine/src/save/campaign.rs`
(save v4 + mission-save sidecars).
Mission table / offer rules: `notes/game-flow.md`. **[c]** = confirmed in Game.exe, **[inf]** =
inferred, **[eng]** = engine choice.

## Campaign object (`DAT_006c07fc`) [c]

| offset | meaning |
|---|---|
| +0x78 | `std::vector<RHSectorProduction>` (13 sectors, stride 0x34, `0x45689a`) |
| +0x84 | royal treasures collected: `std::vector<u32>` of relic object subtypes `0x1a..=0x20` (begin `+0x88`, end `+0x8c`, cap `+0x90`), pushed in pickup order with no duplicate check (`FUN_00456af0`) **[bin]** — see "Royal treasures" |
| +0x100 | strategic level (0xff none), set by `FUN_00456e40` from the mission's +0x60/+0x61/+0x62 |
| +0x118 | band: member objects (+0x40 profile ptr, +0x14 health ≤ 100) |
| +0x128 | lost members (captured); `FUN_00455bf0` returns one with health restored |
| +0x148 | campaign mission entries, 0xc bytes each (first = HQ) |
| +0x158/+0x15c | offer vector of `{mission*, u16 age}` |
| +0x164 | ambush list (`Vec<mission_entry*>`, tactical type-6 missions) |
| +0x174 / +0x178 / +0x17c | previous / current / chosen-on-map mission |
| +0x180 | active strategic mission (`FUN_00455f00`) |
| +0x188 | history (max 3) |
| +0x1a8 / +0x1ac | last defence result (won/lost, mission id) |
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

Mission table extras (`FUN_00566570`):
- `+0x38` direct flag (`via_hq` = byte != 0: only H01, S01, SherwoodOutro are direct).
- `+0x40/+0x44` money window (`FUN_0054c800` checks campaign value 1, `Money: £%i`; `max == 200000` is open — this is the "renown" window from earlier guesses) **[c]**. `FUN_00450b60(1, delta)` does not clamp value 1 itself, instead calling `FUN_00456d20` which disables each PC's purse slot whenever `[campaign+0x98] < 50` (`0x32`) **[c]**; the engine additionally clamps `Campaign::money >= 0` in `Campaign::absorb` and on load so negative money can never softlock `Campaign::eligible`.
- `+0x48/+0x4a` band size window (`min <= band <= max`; `0..10000` in the table, `FUN_0054c800`) **[c]**.
- `+0x54` (1 = level-gated) and `+0x55..+0x5d` (nine strategic-level flags indexed by `campaign+0x100`; `0xff` indexes `+0x54` and passes) **[c]**.
- `+0x60..+0x62` strategic level on victory / defeat / expiry (HD 1, DA 2, HE/AA 3, DB 4, AB 5, DC 6, AC 7, DD 8, HI 9; defence also 0/1/3/5 on loss).
- `+0x64/+0x66` (`u16 × 2`) victory recruits (`FUN_004e3260` `0x4e32bf..0x4e349f`): counts **enemy soldiers** (`type & 0x1f == 0x14`, enemy side `vfunc +0x130() == 1`, alive `health > 0` — including KO'd/tied — vs dead `health <= 0`; engine counts `Role::Guard` in `GameFlow::absorb_script`), computing `lo + (hi − lo) × f`, where `f` is the spared enemy share `alive / (alive + dead)` bent by difficulty (`0` easy `1 − (1 − f)/2`, `1` normal `f`, `2` hard `max(1 − 2(1 − f), 0)`), recruiting via `FUN_004524b0(0xffff)` **[c]**.
- `+0x68..+0x70` (`u16 × 5`, `Strategy`) strategic coat-of-arms fields: `goal`, `reserve` (coats only the mission itself can win), initial `price` (entry `+6`), `price_step` (`+0x6e`), `men_per_coat` (`+0x70`) **[c]**.
- `+0x78` required PCs; `+0x88` required skill ids (#170): populated by the SCOT loader (`FUN_0056b8d0`) from the 10 SCOT start flags (`SCOT_FLAG_SKILLS = [0x15, 0x16, 0x1c, 1, 0x19, 0x1b, 2, 9, 0xd, 0x17]`), NOT from `+0x55..+0x5d`; `FUN_004574b0` checks PC action slots (`+0x48`) and skills (`+0x5c`) with equivalences `3 → 2`, `14 → 13`, `26 → 25` **[c]**.
- `+0x72` deployment start count from SCOT (`0x56bd00`, fallback 5 at `0x56bfd4` / `0x56c05f`); #174 returns it for the selected mission, or 5 when none is selected.

Selection and strategic layer (`FUN_00451a90`, `FUN_00451b70`, `FUN_00455f00`, `FUN_00514730`) **[c]**:
- Candidate check (`FUN_0054c800` / `FUN_0054c6f0`): money window, band size window, strategic level gate, required entries resolved (entry `+8` = `1` won or `2` lost), excluded entries unresolved. In `FUN_00451a90` (`0x451b26`), a mission newly entering the offer resets entry `+8` to `0` (unresolved) while keeping its escalated coat price (`+6`); thus a strategic mission re-triggered after a level drop must be settled again.
- Two-pass filter (`FUN_00451b70`): lifetime (`FUN_004526f0`; unresolved strategic missions expiring at lifetime settle as lost via `FUN_00456540(0)`), obligatory (`FUN_00452e70`), strategic chance (`FUN_00452810`), strategic split (`FUN_00455f00`: first strategic candidate becomes active at `+0x180`, other strategic candidates drop; tactical type-6 missions move to the ambush list `+0x164` while a strategic mission is active and are dropped otherwise, which resolves why `Emb09` previously appeared late), recent (`FUN_00452c90`), other chances (`FUN_00452a50`), one per location (`FUN_00452d20`), then the same lifetime/obligatory/recent/chance/location filters on the ambush list.
- The four non-playable type-5 defence records (`DA`, `DB`, `DC`, `DD`, `Impossible_mission`) are never played directly; they are settled on the map via coats of arms ("blazons", campaign value 3, `+0xa0`):
  - Buy coat (`FUN_00525040`, button `0x146`, `FUN_00456230`): pay `price`, add 1 coat, raise `price` by `price_step`.
  - Swap merry men (`FUN_005145b0` + `FUN_00455a70`, button `0x145`, `FUN_00456190`): via TeamSelect (`sending_men`, flag `0x57`), convert `k × men_per_coat` unique non-hero members into `k` coats (`<= goal − reserve − blazons`; team indices are deduplicated before counting/removal); each man is captured to `lost` when `rand() % 200 < health`, else killed.
  - Set an ambush (`FUN_004561d0`, button `0x147`, `FUN_004562a0`): play a tactical mission from `+0x164` (`WinBlazon` #178 → campaign value 3; capped at `goal − reserve` if below `goal`, else settles the defence/attack via `FUN_00514730`).
  - Settling a defence at `blazons >= goal` (`FUN_00514730`) subtracts `goal`, sets `+0x60` level and state `1` (`FUN_00456540(1)`), clears it from the offer, and records `+0x1a8/+0x1ac` (`defence_result`, cleared once dismissed/acted on from the map or on departing for a mission). Losing or expiring a strategic mission sets `+0x61` level and state `2` (`FUN_00456540(0)`) and clears `blazons`.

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
mission's last turn blinks its marker (slot +0x9a). Army-arrow overlays `PIC 0xe3..0xec` (10 slots
at `RHMenuCampaignMap + 0x1a74`, stride `0xcc`, `FUN_00525de0` `0x526e93..0x52756c`) are drawn
beneath banners/buttons/markers (`FUN_00527d20` `0x527e03..0x527e68`) and toggled by
`FUN_00527a70` via town lookup `FUN_00527cc0` (`0x527cf4`): shown only when `level` is `1..=8` and
that town's displayed map slot carries a strategic (`Attack` 1 / `Defence` 5) mission (`0xeb` level
0 and `0xec` level 9 at `(0, 0)` map to unused slot 0 and stay hidden):

| level | `PIC` | `(x, y)` | town slot (`FUN_00527cc0`) |
|---|---|---|---|
| 1 | `0xe3` | `(144, 173)` | 5 Leicester |
| 2 | `0xe4` | `(493, 159)` | 6 Lincoln |
| 3 | `0xe5` | `(255, 26)` | 6 Lincoln |
| 4 | `0xe6` | `(141, 322)` | 4 Derby |
| 5 | `0xe7` | `(65, 106)` | 4 Derby |
| 6 | `0xe8` | `(77, 24)` | 9 York |
| 7 | `0xe9` | `(250, 123)` | 9 York |
| 8 | `0xea` | `(179, 115)` | 7 Nottingham |

(`BTTN 0xf0` is actually the wide HUD `"Select All"` button at `0x50c4bf`/`0x50c53c`, not a
campaign-map widget.) The info panel under the map (title, type, location, required PCs, wrapped
`.red` briefing text with ellipsis clipping) and its buttons are an engine layout **[eng]**;
strings `Level.res TEXT 0xf443b` [253] [255] [297]–[303] [323] [324].

Strategic panel (`FUN_00534770`, `ui/campaign_map.rs`): shows the purse (`[244]` `Money: £%i`),
coat-of-arms boxes (filled `[322]`, open `[320]`, mission-reserve `+0x6a` hatched `[321]`,
engine-drawn since `BlazonBar` was not found **[eng]**), coat price `[240]`, men per coat `[242]`,
buttons `[326]` Buy a blazon (`0x146`), `[325]` Swap companions (`0x145`), `[327]` Set an ambush
(`0x147`, switches map markers to `+0x164`; `[324]` returns), `[323]` Play this mission (Attack only),
`"Return to Sherwood"` (closes the map to the HQ camp), last defence result (`[260]` won /
`[259]` lost, cleared once dismissed), and the money threshold of the next pending story mission.

## Sherwood (HQ) and `sherwood.scb` [c]

- `Zone_de_deployement` EnterZone (PCs only): flag57 == 0 and #163 ≥ #174 → SendAway; #172 == 0
  (nothing chosen) → SendAway; else #165 AddPCToNextMissionTeam, and when #170 (team valid)
  complete objectives 1–3 (= victory → the engine leaves the camp). ExitZone → #166.
- ProcessMessage 1000 sends the selected PCs to the zone, 1001 InitializeProductionZones (#199,
  #200), 2 = Robin's "hurry" speech loop while flag57.
- PostInitialize: #261 → popup 36 (a lost man came back), campaign values 0/10 → popups 0/34/35;
  hourglass: #172 != 0 → map objectives; #172 == 'HB' special case.
- Engine: the team screen (`TeamSelect`) stands in for walking PCs into the zone **[eng]**; the
  camp still runs its script with the HQ link (natives below) so either path works. See
  "Arriving in Sherwood, requirements and the team screen (round 43)" below.

## Natives (`script/host.rs`)

| # | name | Game.exe | engine |
|---|---|---|---|
| 163/164 | team size / member PC | 0x5791d0 / 0x5791f0 → `0x4e3020` (matches `pc+0x5f8 == member`) | `hq.team` (band indices) in the HQ [c] |
| 165 | AddPCToNextMissionTeam | 0x579210 → `FUN_00455400(pc+0x5f8)` (pc +0x92=1, +0xa0=0, +0xa4=2) | adds band member index [c] |
| 166 | RemovePCFromNextMissionTeam | 0x579280 → `FUN_004555f0(pc+0x5f8)` | removes band member index [c] |
| 167/168 | required PC count / PC i | chosen +0x78, `FUN_004e3090` by profile +0x5fc | [c] |
| 169 | IsPCRequired | profile in +0x78 | [c] |
| 170 | IsTeamValid | `FUN_00453cd0` (all required in team + skill list +0x88) | required PCs and profile skills (IDs 21..29); `FUN_00457480` / `FUN_004574b0` |
| 171 | previous mission id | +0x174 | [c] |
| 172 | chosen mission id | +0x17c, 0 none | [c] |
| 173 | flag57 | | [c] |
| 174 | needs location 8 else error; chosen +0x72 or 5 | 0x579300 | deployment-start count from SCOT; 5 if no chosen mission |
| 199/200 | SetProductionZone / AddProductionZonePoint | `FUN_00456a10`, `FUN_00580330/220` | synced into `Campaign::production` [c] |
| 232 | AddPCToGang | 0x57afe0 → `FUN_004522e0` | band join [c]; the PC's own member object `+0x5f8`, see "TOTO PCs and the band" |
| 239 | Debrief (Sherwood production report) | `0x57b160` → `0x5a1c30` → `0x53a000` | opens `ProductionReport` modal [c] |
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

## Sherwood production (`RHSectorProduction.cpp`, `0x580050..0x581a90`) [c]

`campaign+0x78` holds 13 `RHSectorProduction` sectors (stride `0x34`: `+0x00 kind`, `+0x04 rate`,
`+0x08 zone_ptr`, `+0x0c spawn_points`, `+0x1c workers`, `+0x2c stock`, `+0x2e last_produced`,
`+0x30 reserve_full`). On entering Sherwood (`0x50f8b4..0x50f8c9`), the engine posts
`ProcessMessage(1001)` (`InitializeProductionZones`, `#199`/`#200`) and runs
`RHCampaign::ApplyProduction` (`0x456a40` → `0x580d20`) with `campaign->previous` (`+0x174`). On
leaving Sherwood (`0x512ab5` → `0x456a70`), `0x5804e0` recounts remaining ground stock (`0x580430`)
and snapshots PCs standing inside each zone (`0x580520`; `0x580940` rejects sector 12 and requires
bow slot 1 via `0x49d4f0` for sector 9).

| sector | kind | item (`0x580350`) | rate (`#199`) | points (`#200`) / cap | leader (`0x5806c0`) | report string (`0x5a1370`/`0x5a1f80`) |
|---|---|---|---|---|---|---|
| 0 | Arrows | 1 | 5 | 10 / 50 | Robin (`0`/`1`) | `[89]` Arrows: %i |
| 1 | Purses | 4 | 5 | 5 / 25 | Robin (`0`/`1`) | `[97]` Purses: %i |
| 2 | Stones | 5 | 5 | 5 / 25 | Will Scarlet (`5`) | `[94]` Stones: %i |
| 3 | Apples | 11 | 5 | 5 / 25 | Stuteley (`4`) | `[90]` Apples: %i |
| 4 | Ale | 12 | 5 | 5 / 25 | Friar Tuck (`3`) | `[95]` Ale: %i |
| 5 | Legs of Meat | 13 | 5 | 5 / 25 | Friar Tuck (`3`) | `[92]` Legs of Meat: %i |
| 6 | Medicinal Herbs | 16 | 5 | 7 / 35 | Maid Marian (`6`) | `[93]` Medicinal Herbs: %i |
| 7 | Nets | 17 | 5 | 3 / 15 | Stuteley (`4`) | `[96]` Nets: %i |
| 8 | Wasps' Nests | 19 | 5 | 3 / 15 | Friar Tuck (`3`) | `[91]` Wasps Nests: %i |
| 9 | Archery training | — | 170 | — | Robin (`0`/`1`) | `[69]` Merry Men trained in archery: %i |
| 10 | Combat training | — | 340 | — | Little John (`2`) | `[68]` Merry Men trained in combat: %i |
| 11 | Healing (infirmary) | — | 20 | — | Friar Tuck (`3`) | `[70]` Merry Men treated: %i |
| 12 | Royal treasures | — | 5 | 7 | — | (spawns collected treasures, `0x580e80`) |

Production runs only when the previous mission was **won** (`entry+8 == 1`) with mission effort
`effort = mission +0x52` (0 HQ/defence, 200 tactical, 300–800 ambush, 600–800 story/attack) **[c]**:
- **Items `0..=8`** (`0x581020`, `0x580b70`): `produced = trunc(effort × workers × mult × rate × 0.001)`
  with `mult = 1.5` when the sector leader is assigned else `1.0`; added to `stock`, spawned in
  stacks of up to 5 per point (`cap = points × 5`), `reserve_full = stock >= cap`.
- **Reserve piles on the ground (WP-7) [bin]:** `FUN_00580b70` walks the sector's `#200` points
  (16-byte records: pos, `+8` layer → `element+0xde`, `+0xc` sector) and lays one bonus object
  `FUN_004a70c0(item, 0, min(5, left))` per point (`FUN_004d8460(obj, 0, 1)`) until the stock is used
  up; `reserve_full = points × 5 <= stock`. Sector 12 (`FUN_00580e80`) lays the collected relic
  list (`campaign+0x84`) one per point in list order (`FUN_004a71d0(subtype, 0, 1)`,
  `FUN_004d8460(obj, 1, 1)`) **[bin]** — see "Royal treasures".
  On leaving, `FUN_00580430` sets `stock` = the sum of `+0xae` (count) of the live bonus objects
  (`type & 0xf == 3`) of that item still in the world, plus, for arrows, each live arrow lying
  around (`type 7`, `+0xb0 == 5`, not kept by the engine **[eng]**). So piles the heroes pick up
  leave the reserve. Engine: `world::BonusSystem::{spawn_reserve, reserve_left}` (a hidden pile
  sprite pool `reserve_<kind>_<n>` is made when Sherwood loads, since the mission save needs a
  fixed sprite list **[eng]**), `ScriptRuntime::sync_reserve` (lays piles once the `#200` points exist,
  keeps `HqLink::reserve_left`), `Campaign::absorb` (stock = recount). Item → bonus kind: 1→0,
  5→1, 11→2, 12→3, 13→4, 16→5, 17→6, 19→7, 4→8. Test `script::tests::sherwood_reserve_piles_and_recount`.
- **Training `9..=10`** (`0x5810c0`, `0x51d4e0`): `xp = trunc(effort × mult × rate × 0.01)` with
  `mult = 2.0` with leader else `1.0`; `0x51d4e0` adds `xp` progress points (every 100 raises
  `exp[skill]` by 1 up to 100, remainder kept; skill `0` combat, `1` archery if bow slot `1` via
  `0x55bb00`).
  The member *is* the deployed PC's experience object (`PC +0x1c4`, `0x55bc90` → `0x51d480` seeds
  `[combat, archery] = profile [+0x38, +0x36]`), so trained levels set that PC's miss scatter and
  melee award, and in-mission gains come back with it (see `notes/actions.md`) **[bin]**. Engine:
  `Campaign::new_member`, `GameFlow::apply_campaign_to_scene`, `Campaign::absorb_hero_experience`;
  campaign save v5 adds the profile base to pre-v5 heroes' levels **[eng]**.
- **Worker snapshot (`0x580520`)** **[bin]**: each sector's worker list is erased (`0x581a90`) and
  rebuilt from the PCs standing in its zone (`0x580940`), so walking out of a zone unassigns.
- **Healing `11`** (`0x581180`, `0x484360`): `heal = trunc(effort × mult × rate × 0.01)` with
  `mult = 1.5` with Friar Tuck else `1.0`; heals each assigned worker `min(health + heal, 100)`.
- **Hero ammo capacity (`0x49d5e0` `GetMaxItemAmmo`)** **[c]**: Easy (`0`) scales base `12 → 15`,
  `6 → 8`; Hard (`2`) scales `12 → 9`, `6 → 4`; Normal (`1`) keeps profile base. In the engine,
  departing team members automatically refill spent slot charges from Sherwood's `stock` up to
  `GetMaxItemAmmo` (with item `14` drawing from sector `5` Meat) **[eng]**.
- **Production report (`#239 Debrief`, `0x57b160` → `0x5a1c30` → `0x53a000` / `0x539530`)** **[c]**:
  modal `PIC 0x93` (`496×463`) scroll (`ui/production_report.rs`), fonts `"MissionTitle"` /
  `"Debrief"` (`"PopupScroll"` fallback). Lists `[72]` `"We have produced:"`, item lines with
  `[86]` `"thanks to"` + `[98]`/`[99]`, `[87]` `" under the leadership of %s"` (when `workers > 1`),
  and `[71]` `"(the reserve is full)"`; training/healing lines with worker count excluding leader
  (`0x5a1fda`) + `[87]`; `[329]` `"Nothing"` when empty; and `[79]`/`[81]`/`[83]` campaign totals
  (`0x5a1900`). Opened in Sherwood via `Production_Rapport_800001a2` (`#239`) **[bin]**. Round 43:
  the engine no longer shows it on arrival (playtest: forced screens on arrival were annoying);
  the campaign map has a "Production report" button (blinking "(new)" while unread) and the
  arrival toast points to it **[eng]**.

## Arriving in Sherwood, requirements and the team screen (round 43)

- **Arrival is the camp** **[bin]**: the main loop (`FUN_0050f710`) builds the campaign map
  (`FUN_0050e880`) only while `game+0x54` is set. Only `FUN_0050e880` itself (re-entry) and
  `FUN_0050e850` set it. `FUN_0050e850` is called only by `FUN_00514730`, the defence settlement,
  so the map reopens after a defence is won from the map. The other way in is the HUD click
  `hud+0x22b0` → `FUN_005107a0` → `FUN_0050e880`. Entering Sherwood (`0x50f8b4..`) only applies
  production and posts msg 1001, and the production report is the `#239` scroll. Engine:
  `Destination::Hq` and "Continue" in the camp now land in `State::Playing` (before: the map, after
  a forced production report) with a toast (`GameFlow::camp_notice`, `CAMP_NOTICE[_REPORT]`)
  **[eng]**. `M` still opens the map **[eng]**. Walking into the deployment zone with no mission
  chosen does not open the map: the script sends the PC away (#172 == 0 → SendAway) **[obs: script]**.
- **Camp requirements widget** (`FUN_005db920`, shown by `FUN_0050ed40` while a mission is chosen
  and flag57 == 0) **[bin]**: a widget named `"Requirements"` with one row per entry, 50 px apart.
  Required characters come first (`"Required character"`: `PICC 0xf2` portrait, frame from
  `FUN_005dcbb0` by profile name: 1 Robin des bois / des villes, 2 Stutely, 3 Will Écarlate,
  4 Petit Jean, 5 Frère Tuck, 6 Lady Marianne, 0 "?"; tooltip `[301]`). Then required actions
  (`"Required action"`: `PICC 0xf3` icon, frame from `FUN_005dcb10`: 1 bow, 2/3 → 7 punch, 9 → 5
  lever, 13/14 → 9 eat, 21 → 3 climb, 22 → 4 jump, 23 → 10 search, 25/26 → 2 carry, 27 → 8 tie,
  28 → 6 lockpick, else 0 "?"; tooltip `[302]`). Then `+0x72 − required` `"Optional PC"` slots
  (`PICC 0xf4`, tooltip `[303]`). Each row has a `"Yes or No"` `PICC 0x8e` (tick / cross, 12×12) and
  a `"Selected"` `PIC 0x114` frame. The camp hint TEXT 0xf4364 [3] says: "The icons at the top of
  the screen show you which characters or which skills you need … You will only be able to start
  once all these icons have been greyed out" **[obs]**.
- **Action / skill names** **[bin]**: the profile parser's table `FUN_0056c700` (`none` 0, `bow` 1,
  `hit` 2, `hit hard`/`hit harder` 3, `purse` 4, `stone`/`slingshot` 5, `shield` 6, `big shield`/
  `bigger shield` 7, `strangle` 8, `lever` 9, `help to climb` 10, `apple` 11, `ale` 12, `eat` 13,
  `guzzle` 14, `listen` 15, `heal` 16, `net` 17, `beggar` 18, `wasp` 19, `whistle` 20, `climb` 21,
  `jump`/`megajump` 22, `search` 23, `resuscitate` 24, `little john carry` 25, `farmer carry` 26,
  `tie` 27, `lockpick` 28, `kill on ground`/`execute` 29, `test` 30). Engine
  `campaign::skill_name` (player wording from [304]–[319] where one exists **[eng]**),
  `skill_icon_frame`, `required_portrait_frame`.
- **Wounded members** **[bin]**: `IsTeamValid` (`FUN_00453cd0` → `FUN_00457480` profile in team,
  `FUN_004574b0` skills) checks no health, so a wounded hero may go and his skills count. A
  wounded member is just one whose member health (`+0x14`) is below 100. He starts the mission
  with that health and heals in the infirmary (sector 11). The engine's `missing_skills` used to skip wounded members, so a
  wounded Robin who was the only searcher blocked "The Apprentice" (playtest). It counts them now,
  and `default_team` falls back to a wounded member when no ready one has a mission skill **[eng]**.
- **Team screen** (`ui/campaign_map.rs::draw_team_select`) **[eng]**: Game.exe has no such screen
  (team = PCs walked across the river into `Zone_de_deployement`, TEXT 0xf4364 [1]). The screen shows:
  - the requirement icons above, with the original `PICC 0xf2`/`0xf3`/`0x8e` assets, greyed and
    ticked once met; hovering one names it and who in the band can do it;
  - a scrolling portrait grid (wheel, ↑/↓, PgUp/PgDn, arrow buttons with a scroll bar,
    "N more" hint);
  - per portrait a health bar, `*` for "must take part", and the experience levels `Fight N` /
    `Bow N` (bow-slot holders only);
  - a hover line with health, levels and the PC's actions;
  - a status line ("Still needed: …" or "Team ready …");
  - Send drawn disabled until the team is valid. A refused Send names what is missing (`[301]`
    + names, `[302]` + action names, `[303]` when empty), instead of always `[301]`.
- **"Robin gets unselected on Send"** (playtest) **[eng fix]**: Send ran `absorb_script`, whose
  HQ branch replaced `Campaign::team` with the camp script's copy (#165 / #166 from the
  deployment zone; a SendAway pushing a hero out of the zone runs #166), and it consumed the
  script's HQ link even when Send was then refused. Now the window loop absorbs only when the
  team really leaves (`GameFlow::team_send_ready`). `absorb_script` keeps the screen's team
  while in `TeamSelect`, and toggles are relinked to the script (`relink_hq`, #163 / #164).
  Tests: `game::tests::{arriving_in_sherwood_is_the_camp_and_the_report_waits_on_the_map,
  team_screen_says_what_is_missing_and_keeps_its_team_on_send}`,
  `campaign::tests::wounded_member_still_supplies_skills_and_joins_the_default_team`.
- **Experience display** **[eng]**: Game.exe shows no combat / archery level anywhere. There is no
  string for it, and the only trace is the production report's `[68]`/`[69]` "Merry Men trained
  in combat / archery: %i" **[bin: string search; inf: no numeric UI]**. The engine shows the
  levels on the team screen and in the HUD portrait tooltip ("Fighting N  Archery N",
  `HudHero::levels`). They matter: the archery level sets the arrow scatter, the fighting level
  the melee (see `notes/actions.md`).

## How work in the camp works (player answer) [obs + bin]

The game's own camp hints (TEXT 0xf4364, 0xf4319) say it. "The Merry Men that stay behind in
Sherwood … all you have to do is take them to one of the workplaces. The fruits of their labour
will appear next time you come to Sherwood." Robin's opening speech says "I have put scrolls in
the important places, to explain to you what we can do there". Each workplace has a hint scroll
(TEXT 0xf4319 [2]–[13]: arrows, combat trainer Robert, archery spot, apples, purses, herbs,
hunting, ale, nets, stones, wasps, infirmary feast).
So:
- There is no door or menu. A PC who is **standing inside a workplace zone when the team leaves
  Sherwood** works there for that turn. `0x580520` rebuilds each sector's workers from the PCs
  standing in its zone, and walking out unassigns. Only PCs who stay behind work; deployed ones
  leave their zones.
- The work pays off only after the next mission is **won**: production `effort` = that
  mission's `+0x52`. Items appear as piles at the zone's points; training adds experience
  points, every 100 = +1 level, ×2 with the leader (Robin for archery, Little John for combat);
  the infirmary heals (×1.5 with Friar Tuck). Archery training needs a bow-slot PC.
- The camp script also gives idle PCs in a work zone a work routine (`MakeRandom*Actions`), so
  a hero you park there starts working visibly.
- Hover aid (round 44) **[eng]**: in Sherwood the workplace zone under the pointer is outlined and
  labelled (`ui/workplaces.rs`): workplace, leader and multiplier, who stands in it now, the reserve
  against its cap (item workplaces), "bow users only" for archery. The zones are the `#199` sectors
  of `InitializeProductionZones`. The hint scrolls remain the original's way.

## Band between missions [c / inf / eng]

- Robin starts alone; members join through #232 / #241 when the mission script ran (absorbed at
  mission end). A v1 save or the autoplay tests rebuild rescues from the won story missions
  (`band_from_history`: SA Stuteley, SB Will Scarlet, SC Little John, SD Friar Tuck, SE Marian).
- After a mission: a hero down (dead/KO) is wounded (health 50); a tied (captured) merry man goes to
  the lost list; tied heroes only wounded **[inf]**. Wounded band members heal between missions via
  the Sherwood infirmary (sector 11, `0x581180`) **[c]**.
- Team cap 5 (`MAX_TEAM`) **[inf]**; required PCs (+0x78) cannot leave; Robin's two profiles
  (RobinHood / RobinTown) count as one.
- Team → level: `Scene::load_with_team` fills SCOT hero slots whose `last` is 0 with the chosen team
  (`campaign::assign_team`); slots with a fixed hero keep it.

## Save (`campaign.toml`, version 4; mission-save sidecars)

Version 2 added `chosen`, `current`, `previous`, `level`, `money`, `prepare` (flag57), `flag_1c0`,
`band`/`lost` (`profile:health:R|W:combat:archery`), `team` (band indices), `[values]`
(`SetCampaignValue`), `current_over`, and `history`. Version 3 adds `defeated`, `blazons`,
`strategic`, `tactical`, `[price]`, `defence_result`, and `difficulty`. Version 4 adds Sherwood
`[production]` sectors (`0..13`: `rate:spawn_points:stock:last_produced:full:workers`) and extends
`band`/`lost` entries with `exp_progress` and optional carried `ammo` (`p:h:R|W:c:a:pc:pa[:a0:a1:a2]`).
Version 1–3 files migrate cleanly. Mission saves (`.rhsav`) write a sibling `<slot>.campaign.toml`
sidecar (`MissionCampaign`: mission stem, mission-start `Campaign.bck`, and live campaign, matching
`FUN_00511340`) so loading an older mission save rewinds the campaign. Tests:
`save::tests::campaign_round_trip`, `save::tests::campaign_v1_file_migrates`,
`save::campaign::tests::campaign_v4_production_round_trips_and_v3_migrates`,
`save::tests::mission_save_carries_its_campaign`.

## Open questions

- How the original wounds / captures band members after a defeat.
- `BlazonBar` resource unused (coat-of-arms boxes are engine-drawn).

## Royal treasures (relics) [bin]

- Seven relics, `ZORG` bonus kinds `12..=18` (`RELIC_Ampulla`, `_Spoon`, `_Crown`, `_Stamp`, `_Sceptre`,
  `_Book`, `_Sword`; object subtypes `0x1a..=0x20`, `0x4a7389`). One lies in each of S05 (Ampulla),
  S04 (Spoon), H10 (Crown), H09 (Stamp), H03 (Sceptre), H04 (Book), H07 (Sword); `SherwoodOutro`
  shows all seven **[data: `tools/rhlevel.py dump`]**.
- Pickup (`0x49795b`: `subtype − 7` indexes byte table `0x49b0dc`; `0x1a..=0x20` → case 5 at
  `0x497ade`): `FUN_00456af0(obj)` pushes `obj+0xb0` onto `campaign+0x84`, then
  `FUN_00450b60(2, 1000)` (+1000 score), then the object leaves the world. No duplicate check, no
  rollback on defeat (the engine's retry restores the campaign as it was **[eng]**).
- Sherwood display: `FUN_00580e80` (sector 12) lays the list one relic per `#200` point in order
  until points or relics run out. Engine: `BonusSystem::spawn_trophies` (one hidden pool sprite per
  relic, so a duplicate is shown once **[eng]**). The laid relic is an ordinary bonus in Game.exe and
  picking it up would push it again; the engine makes trophies display only **[eng]**.
- **Epilogue gate** (WinMain `0x40b5a9..0x40b735`): when the strategic level is 10 (after
  `Outro.vid`), `SherwoodOutro` loads (heroes as the team, level 11) only if `campaign+0x84` holds
  **7 or more** entries; otherwise the game returns to the main menu. The engine's
  `Campaign::advance` checks `relics.len() >= RELICS_FOR_EPILOGUE` (before R35 an [inf] note
  guessed `+0x84` was the production-zone list).
- Campaign save v6 keeps `relics` (indices `0..=6`); older saves credit the relics of relic missions
  already won (`Campaign::relics_from_history`) **[eng]**. Auto-play credits a won mission's relic
  (`Campaign::autoplay_relics`) **[eng]**.

## TOTO PCs and the band (review R36 H1/M2)

- **[bin]** The RHPC factory `FUN_004a0f10` (TOTO level PCs) gives every PC a member object: for a profile with the
  hero flag `+0x35` (profile.cpf PC byte 2: 1 for RobinHood, RobinTown, LittleJohn, Friar Tuck, Stuteley,
  WillScarlet, LadyMarian; 0 for MerryMan A/B/C [obs]) it first looks up the campaign's registered member of that
  *profile record* (`0x455ce0`: campaign `+0x108` list, member `+0x40` == profile) and, if found, sets its health to
  100 (`0x4a1079`); otherwise (and always for merry men) it builds a fresh member (`0x55bad0`/`0x55bc90`) and
  registers it (`0x455d40`). RobinTown and RobinHood are different profile records, so H09's TOTO RobinTown never
  shares the band Robin's member.
- **[bin]** `AddPCToGang` (`0x57afe0`) passes that member (`pc+0x5f8`) to `FUN_004522e0`, which adds it to the gang
  (`+0x11c`) and registers it in `+0x108` unless already there (identity compare `0x455d10`).
- **[eng]** TOTO PCs (`Scene::is_toto_pc`) are excluded from every band↔hero pairing
  (`apply_campaign_to_scene`, `absorb_script`'s wounded/lost list, production zones, ammo, inventory, experience):
  `Scene::campaign_heroes()` = visible SCOT start heroes. `Campaign::absorb` adds a fresh member for every
  `gang_added` merry-man profile (even when the band already has one) and a named hero only when the band lacks
  him, and returns the created members; a visible TOTO PC of that profile then hands them its end state
  (`absorb_joined_pc`: health, ammo, experience; health < 100 → Wounded). `gang_added` is keyed by profile, so two
  TOTO PCs of one merry-man profile added in one mission would join as one **[eng]**.
- **Named TOTO PC on an existing member (round 41)** [bin]: `0x4a1053..0x4a10b3`: for a named profile the factory
  calls `FUN_00455ce0(profile)`; when found it writes `member+0x14 = 100` (health) and builds the PC on that member
  (`FUN_0048f280(member)`); a fresh member (`0x55bad0`) is registered with `0x455d40` otherwise. Both paths set
  `member+0x44 = 1` **[unk: meaning]**. `+0x108` is a registry: only the campaign reset (`0x450613`) clears it,
  so lost members (`+0x128`) stay findable. Engine: `GameFlow::toto_shared_members` pairs each named TOTO PC
  (`PcStats::named`) with the band's first member of the *exact* profile (RobinTown ≠ RobinHood);
  `apply_campaign_to_scene` gives the PC that member's experience, `heal_toto_members` (fresh mission loads, not
  save restores) heals it to 100, and `absorb_script` writes the PC's health / ammo / experience back
  (`absorb_joined_pc`, before `Campaign::absorb`; `AddPCToGang` then adds nobody since the band has her).
  Shipped named TOTO PCs [data]: LadyMarian in H03, H04, H07, S05; Stuteley S01; WillScarlet S02; LittleJohn S03;
  Friar Tuck S04; RobinTown H09; Tuck, Marian, Little John, Will in SherwoodOutro. The rescue missions (S0x) meet
  a band without that hero, so they share only if he is already in the band **[inf]**; Sherwood's TOTO PC is MerryManC (unaffected). Test `game::tests::named_toto_pc_shares_the_band_member_of_its_profile`.
  **[eng]** Differences: a member paired with a deployed SCOT hero is not shared (Game.exe would build both PCs on
  one object); lost members and members registered by an earlier TOTO PC but never added to the gang are not
  looked up (the engine keeps no `+0x108` registry).
- **[eng]** `Campaign::absorb` pairs `(down, tied)` heroes with `member_for_hero` (team first, then the band, a
  `used` list), the same pairing as `apply_campaign_to_scene`, instead of the band's first member of the profile.

## Round 44: the camp holds the band, the combat trainer, automatic camp jobs

- **Who is in Sherwood** **[bin]**: going to the HQ (`FUN_004539f0`) makes the team the whole gang
  (`FUN_00455650`: team `+0x1b4..` := gang `+0x118..`). The level loader (`FUN_00453e60`) then, for
  location 8 (`0x454290..`), puts each member with a remembered start point (`member+0x3c != -1`) on
  it, shuffles the SCOT records (100 random swaps), and places the other members; points left over
  stay empty, and members with `+0x44` set are skipped by the placement list **[unk: when `+0x44` is
  cleared]**. The engine loaded Sherwood with no team, so all 39 SCOT points got the viewer's default
  heroes (`anim::assign_heroes`, cycling Robin, Little John, Will, Tuck, Stuteley, Marian, MerryManA).
  That was the playtest's "Little John / Marian / Will in the camp but not on the team screen": the
  save's band was Robin, Stuteley and eight merry men (only SA was won). Fix:
  `GameFlow::team_for_load(HQ_FILE)` = every band member's `.rhs` (band order, no remembered point,
  no shuffle **[eng]**); camp hero ↔ member pairing in band order (`Campaign::hq_member_for_hero`,
  used for the carried ammo; the worker snapshot already paired that way). Test
  `game::tests::sherwood_holds_the_band_and_leaving_it_hands_out_jobs`.
- **Team rules** (`IsTeamValid`, `FUN_00453cd0`) **[bin]**: any band member can be sent, wounded ones
  too; required PCs and required actions must be covered. The team screen always listed the whole
  band; nothing was filtered.
- **Combat trainer** (`notes/script-runtime.md`, `DeclareAsCombatTrainer`): actor 21, the `SDTM`
  "Trainer" (red shield) in `Entrainement_epee` (location 222) near the river. `sherwood.scb`
  `MakeRandomSwordTraining` (every Hourglass second while flag57 is off) needs the trainer inside 222 in
  his sword stance (`GetAction == 54`), picks a random PC in 222 that is idle (`GetAction == 0`), has no
  action armed (#258) and is not selected (#248), and records `RecordAction(pc, 5, trainer)`, a 50-tick
  timer, `RecordAction(pc, 6)` and `CustomRecordReturnToDuty`. Script action 5 = element `0x32`; the
  human accept case `0x472d6e` engages the antagonist (`0x47c420` on him, vfunc `+0x118`), which puts
  both in the sword stance (order 54). In the stance a PC posts low strikes 59 / 60 and then ducks
  61 / 62, a soldier chooser strikes (`FUN_0047dc00`) **[bin]**. The trainer's sword record (13 → 12)
  is all zeros and `+0x496` keeps his health, so the bout hurts nobody and gives no experience
  (in-mission XP needs a kill); training XP only comes from sector 10 after a won mission **[bin]**.
  Engine: the trainer reports action 54 while he stands **[inf: how Game.exe puts him in the stance
  was not traced]**, and action 5 against a trainer starts `EngineHost::spars`, played by
  `ScriptRuntime::step_spars` (PC strike, PC duck, trainer strike 67..75, the waiting fighter in
  stance 54) until action 6 or a player order **[eng: animation-only; bouts are appended at the end of the mission-save script state, read only when present so older saves still load]**. Before, the
  engine's trainer never reported 54, so no bout ever started. Test
  `script::tests::sherwood_trainer_spars_with_an_idle_pc_in_the_training_zone`.
- **Automatic camp jobs** **[eng, user request]**: option `Campaign::auto_jobs` (team-screen checkbox
  "Auto-assign camp jobs to those who stay", default on, saved as `auto_jobs` in `campaign.toml`;
  absent = on). When the team leaves Sherwood for a mission (`Campaign::advance` from `HQ`, after the
  `0x580520` worker snapshot), `Campaign::auto_assign_camp_jobs(effort)` gives a job to every member
  not in the team and not standing in a workplace (the player's placements win): wounded (health
  < 100) → infirmary; level (best skill, archery only for bow users) above the band median → training
  in the best skill (archery needs the bow slot; the other skill when one is 100); the rest → item
  workplaces, a sector leader to his own while its reserve has room, otherwise the reserve that would
  be emptiest relative to its cap after the trip (stock + planned output for the departing mission's
  effort `+0x52`); every reserve full → combat training. Game.exe has no worker cap per zone (output
  grows with the count, stops at the reserve cap `0x580cf4`) **[bin]**. The jobs are ordinary worker
  entries, so production on return uses them; they are kept as `auto_assigned` (saved
  `"band:sector"`) and the production report adds "Jobs given out when the team left: …"
  (`ui::production_report::auto_jobs_line`). Tests
  `campaign::tests::leaving_sherwood_gives_the_members_who_stay_a_job`,
  `save::campaign::tests::auto_camp_jobs_round_trip_and_default_on`.
