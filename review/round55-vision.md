# Round 55, Part C — Multi-Floor & Tower Vision Audit

Review of cross-floor, tower, wall-walk, stair, ladder, platform, and interior vision in `engine/` against `Game.exe`, prompted by playtest feedback: *"what logic follow the vision between floors in towers? it feels a little too all seeing"*.

Marks: **[bin]** decoded from `Game.exe`, **[inf]** inferred, **[eng]** engine choice.

---

## 1. The Vision Rule in Plain Words (for a player)

- **Guards see in true 3D, with a vertical penalty.** A guard's vision is a 3D cone originating at his eyes (standing `ground + 50 px`, crouched `+ 20`, bent over a parapet `+ 35`, lying `+ 10`, on Little John's hands `+ 85`) **[bin]**. Looking up or down across floors shrinks horizontal reach to `sqrt(range² - Δz²)` (`FUN_0048db80`), where `range` is `400 px` by day (`300 px` at night/fog, or boosted if the target is lit by a `DARK` lamp) **[bin]**.
- **Only obstacles flagged as sight-blocking (`WOAW_SIGHT`, bit 1) stop a sightline.** `Game.exe`'s raycast (`FUN_004eff80(eye, target, 2)`) checks enabled `WOAW` prisms that have bit 1 set, plus moving carts (`FUN_004eea50`) **[bin]**. Solid tower floors, roofs, walls, and closed-room cutaway obstacles with `WOAW_SIGHT` completely block vision between floors.
- **Why towers can still feel "all-seeing" even in the original game:**
  1. **Floors/parapets without `WOAW_SIGHT`:** Across the 9 retail `.rhp` levels, **1,171 of 3,133** `WOAW` prisms are walkable/projection surfaces without `WOAW_SIGHT` (mostly flag `0x29` — e.g., 153 in Leicester, 143 in Lincoln, 74 in Derby, 261 in Nottingham, 530 in York). Because `Game.exe` requires bit 1 for LOS, guards in the original game **do** see through those floors/roofs and through open stairwells, hatches, and slab seams (e.g., Leicester Prison Tower L4↔L6 has 2 open stair-seam sightlines out of 240 pairs; Derby Keep L6↔L10 and Nottingham Keep L4↔L5 see directly over open steps/battlements). We preserve this exact `Game.exe` behaviour **[bin]**.
  2. **The engine's view-cone overlay was lying:** Previously, `ai/overlay.rs` drew an unoccluded flat wedge for every guard, painting solid green straight across blocked tower floors and through stone walls (up to 100% false-positive area in stacked rooms such as Leicester Prison Tower and East Gatehouse). Even after ray-clipping on the guard's standing plane, an open-rooftop guard's horizontal green cone can still visually overlap lower ground on screen when the guard cannot actually see down through the floor below (see §4).
- **Closed building interiors (`FARM` doors):** Anyone standing inside a closed building (invisible via `climb.inside` / `hidden`) cannot see out, cannot be seen by guards, and neither reveals nor is revealed as a grey silhouette **[bin]**.

---

## 2. Level-Wide Survey of Vertical Geometry (All 9 `.rhp` Levels / 39 Missions)

| Level (`.rhp`) | Missions | Walk areas (elev `L>0`) | Max layer | `WOAW` total | `WOAW_SIGHT` | Non-sight proj | `HAS_AREA` (`no_proj`) | `AZ` lifts | `FARM` bldgs | `TUPO` patches |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `Croisement01.rhp` | 3 | 8 (7) | 1 | 85 | 85 | 0 | 22 (0) | 0 | 3 | 6 |
| `Croisement02.rhp` | 3 | 5 (4) | 1 | 150 | 142 | 8 | 12 (0) | 0 | 1 | 9 |
| `Croisement03.rhp` | 3 | 11 (9) | 1 | 106 | 104 | 2 | 14 (0) | 0 | 4 | 9 |
| `derby.rhp` | 5 | 40 (36) | 11 | 271 | 196 | 74 | 64 (**1**) | 12 | 20 | 7 |
| `leicester.rhp` | 5 | 51 (41) | 6 | 392 | 236 | 153 | 60 (0) | 10 | 27 | 16 |
| `lincoln.rhp` | 6 | 52 (44) | 12 | 466 | 322 | 143 | 87 (0) | 10 | 33 | 12 |
| `nottingham.rhp` | 7 | 80 (70) | 8 | 555 | 293 | 261 | 102 (**1**) | 12 | 58 | 11 |
| `sherwood.rhp` | 2 | 11 (10) | 8 | 127 | 127 | 0 | 18 (0) | 4 | 5 | 0 |
| `york.rhp` | 5 | 109 (99) | 6 | 981 | 451 | 530 | 184 (**1**) | 21 | 84 | 10 |
| **Total** | **39** | **367 (320)** | **12** | **3,133** | **1,956** | **1,171** | **563 (3)** | **69** | **235** | **80** |

**Cutaway patches (`TUPO`, `FUN_0054fe50`) [bin]:** Verified across all 9 levels that zero `WOAW` obstacles are shared by multiple patches, and `PatchSystem::recompute_masks_and_obstacles` matches `FUN_0054fe50` (`obs_on` enabled while inactive, disabled when opened; `obs_off` enabled when opened). In `leicester.rhp`, `Patch03`/`04`/`05`/`06`/`08` toggle small doorway/archway blockers (25–66 px wide) when rooms open — intentional `Game.exe` behaviour.

**Zero `z = 0` elevated areas [data]:** Across all 9 levels, **0** walk areas with `layer > 0` lie at ground height `z = 0`. Every `layer > 0` area sits on one or more `WOAW_HAS_AREA` prisms with `z > 0`.

---

## 3. Headless Audit of 22 Places Across 10 Missions

Implemented in [`engine/tests/tower_vision.rs`](../engine/tests/tower_vision.rs) (`audit_places`, `audit_cross_floor_sightlines`, plus 5 automated regression tests). For each place, interior sample points on Area A and Area B were paired (`A→B` and `B→A`, standing and crouched, day and night, and closed vs. open cutaway where applicable) and compared against a direct implementation of `Game.exe`'s rules (`FUN_00489680`, `FUN_00489eb0`, `FUN_0048db80`, `FUN_00478c20`, `FUN_004eff80`, `0x4ef63c`).

| # | Mission | Place (Area A ↔ Area B) | `z` range (A / B) | Standing `Game.exe` vs Engine (Day A→B / B→A, Night A→B / B→A) | Cone lies (Day A→B / B→A: flat → clipped) | Notes |
|---|---|---|---|---|---|---|
| P01 | `S02_Lei_MP` | Leicester Prison Tower L2(`fa=62`) ↔ L4(`fa=84`) [closed & open] | 20 / 120 | 0/0, 0/0 (exact match) | 256→**0** / 256→**0** | Solid `WOAW_SIGHT` ceiling (`obs 248, 255`, `z=113..120`) seals floors. |
| P02 | `S02_Lei_MP` | Leicester Prison Tower L4(`fa=84`) ↔ L6 roof(`fa=103`) [closed & open] | 120 / 220 | **2/2, 2/2** (exact match) | 238→**0** / 238→**0** | Ceiling `obs 256, 257` (`z=209..220`) blocks 238/240 pairs; **2/240** see through the open stair/slab rim in `Game.exe` too **[bin]**. |
| P03 | `S02_Lei_MP` | Leicester East Gatehouse L0(`fa=33`) ↔ L4(`fa=82`) | 50 / 200–220 | 0/0 (exact match) | 3→**0** / 3→**0** | Blocked by gatehouse vault (`obs 164, 180, 182, 183`). |
| P04 | `S02_Lei_MP` | Leicester East Gatehouse L4(`fa=82`) ↔ L6(`fa=97`) | 200–220 / 330 | 0/0, 0/0 (exact match) | 160→**0** / 160→**0** | Blocked by upper slab (`obs 167, 184`, `z=318..330`). |
| P05 | `S02_Lei_MP` | Leicester Drawbridge Courtyard L0(`fa=33`) ↔ Wall L2(`fa=56`) | 50 / 150 | 0/0, 0/0 (exact match) | 28→**0** / 28→**0** | Blocked by curtain wall; raised L0 courtyard doorway fixed by Defect 3 (`mover_prism`). |
| P06 | `S02_Lei_MP` | Leicester Drawbridge Wall L2(`fa=56`) ↔ Tower L4(`fa=78`) | 150 / 206 | 0/0, 0/0 (exact match) | 224→115 / 224→**0** | Tower wall clips B→A completely; open parapet A→B still overhangs on 2D screen (§4). |
| P07 | `S02_Lei_MP` | Leicester Ranulph Great Hall L2(`fa=64`) ↔ Tower L4(`fa=86`) [closed & open] | 140 / 230 | 0/0 (exact match) | 22→10 / 22→**0** | Solid `obs 332, 333` ceiling; note L4(`fa=86`)→L3 stairs(`fa=73`) is open in `Game.exe`. |
| P08 | `H01_Lin_VL` | Lincoln Keep L2(`fa=54`) ↔ L6(`fa=78`) | 370 / 550 | 0/0 (exact match) | 1→**0** / 1→**0** | Solid keep floors; L2(`fa=54`)↔L0(`fa=27`) has open stairwell sightlines in `Game.exe`. |
| P09 | `H01_Lin_VL` | Lincoln Keep L6(`fa=79`) ↔ L8(`fa=90`) | 550 / 800 | 0/0, 0/0 (exact match) | 47→**0** / 47→47 | L6 clipped to 0; L8 is an open rooftop overlooking L6 on screen (§4). |
| P10 | `H01_Lin_VL` | Lincoln Drawbridge Courtyard L0(`fa=24`) ↔ Wall L4(`fa=64`) | 220 / 400 | 0/0, 0/0 (exact match) | 45→45 / 45→38 | Open wall-walk facing courtyard; steep vertical drop blocks LOS (`Δz=180`). |
| P11 | `H05_Lin_EC` | Lincoln Night L0(`fa=27`) ↔ Wall L4(`fa=67`) | 220 / 438 | 0/0, 0/0 (exact match) | 59→59 / 59→59 | Night mission; `Δz=218` shrinks night reach (`300 px`) sharply. |
| P12 | `H03_Der_MK` | Derby Keep L6(`fa=38`) ↔ L10(`fa=49`) | 445–470 / 530 | **42/41, 23/15** (exact match) | 27→8 / 27→27 | **Defect 1** broke diagonal pairs here before fix. Crouch diffs (2/22 day, 1/11 night) are heroes inside `HIRN/BUSH #192` (`[inf]` bush rule). |
| P13 | `H03_Der_MK` | Derby Keep L10(`fa=49`) ↔ L11(`fa=50`) | 530 / 690 | 0/0, 0/0 (exact match) | 228→194 / 228→228 | Open upper battlement above L10 terrace. |
| P14 | `H03_Der_MK` | Derby South Gate L0(`fa=0`) ↔ Wall L2(`fa=21`) via ladder | 0 / 150 | 0/0, 0/0 (exact match) | 36→15 / 36→36 | Ladder endpoints checked under Defect 3. |
| P15 | `S04_Der_EC` | Derby Night Keep L6(`fa=38`) ↔ `NO_PROJ` L11(`fa=51`) | 445–470 / **269** | `z` fixed `0→269.1` | — | **Defect 2**: `obs 270` lacked `WOAW_PROJECTION`, previously dropped L11 `fa=51` to `z=0`. |
| P16 | `H02_Not_EC` | Nottingham Night Keep L4(`fa=103`) ↔ L6(`fa=112`) | 250 / 420 | 0/0, 0/0 (exact match) | 6→3 / 6→**0** | Night keep tower floors sealed by `WOAW_SIGHT` slab. |
| P17 | `H12_Not_MP` | Nottingham Day Keep L4(`fa=104`) ↔ `NO_PROJ` L5(`fa=107`) | 250–272 / **289–292** | **54/51, 36/33** (exact match) | 10→10 / 13→13 | **Defect 2**: `obs 379` lacked `WOAW_PROJECTION`; engine saw **0/26 day & 0/17 night** before fix, now exact match! |
| P18 | `H12_Not_MP` | Nottingham Day South Wall L0(`fa=0`) ↔ Wall L2(`fa=87`) | 0 / 160–176 | Heights exact (`0` / `160–176`) | — | Open curtain wall over outer ground. |
| P19 | `H10_Yor_VL` | York Night Citadel L2(`fa=106`) ↔ L4(`fa=148`) | 90 / 225–240 | **2/2, 2/2** (exact match) | 51→16 / 51→34 | **Defect 1**: engine missed diagonal night/day sightlines over the citadel parapet before fix, now exact match. |
| P20 | `S05_Yrk_EC` | York Day `NO_PROJ` L1(`fa=49`) ↔ L2(`fa=74`) | **141–195** / 170–200 | 0/0 (exact match) | 1→**0** / 1→1 | **Defect 2**: `obs 372` lacked `WOAW_PROJECTION`, previously dropped L1 `fa=49` to `z=0`. |
| P21 | `Emb03_FoC_MP` | Forest Ambush L0(`fa=0`) ↔ Rock Platform L1(`fa=24`) | 0 / 21–85 | **78/58, 15/15** (exact match) | 140→74 / 160→124 | **Defect 1** broke diagonal rock-to-road sightlines. Crouch diffs (5 day, 2 night) are heroes inside road-side `HIRN/BUSH` spots. |
| P22 | `Sherwood` | Sherwood Camp L0(`fa=0`) ↔ Treehouse L4(`fa=31`) | 0 / 243–301 | 0/0, 0/0 (exact match) | 57→56 / 57→52 | Climbing shaft (`fa=26`, `z=208..290`) fixed by Defect 3; treehouse floor blocks LOS to ground below. |

Plus dedicated checks on **closed building interiors** (`S02_Lei_MP` sacristy building 18 and `H01_Lin_VL` houses) and **all 9 levels' `AZ` lifts (171 stops), `FARM` doorways (81 elevated doors), climbing walls (3 shafts), and `layer > 0` walkable edges (89 edge points)**.

**Post-fix result:** **0 standing discrepancies** across all 22 places (day & night, both directions, open & closed cutaways). The only remaining crouched diffs (`P12` Derby L6 and `P21` Emb03 L0) are hero spots falling inside `HIRN`/`BUSH` hiding spots (`[inf]` bush-hiding multiplier).

---

## 4. Drawn View Cones (`ai/overlay.rs` vs `Game.exe` `rhshadowpolygon.cpp`)

### How `Game.exe` Draws Cones **[bin]**
Disassembly of `0x5786b0` → `0x4d9330` → `0x487c47` → `0x58e7f0` (`P:\Robin Hood\rhshadowpolygon.cpp`):
1. `Game.exe` draws **one selected guard's cone at a time** (`[engine+0xd4]` via `0x4d9330`).
2. `0x58e7f0` constructs a true 3D shadow-clipped visibility polygon projected **separately onto `z = 0` AND every nearby enabled `WOAW` surface with `flags & 0x24 == 0x24`** (`0x58ddfb`: `push 0x24; call 0x4eec20`), using all enabled `WOAW_SIGHT` prisms (`0x595020`: `push 2; call 0x4eec20`) as shadow casters.
3. On each target floor at height `z_floor`, the projected cone radius shrinks to `sqrt(range² - (z_eye - z_floor)²)`, and vertices are projected to screen `(x, y - z_floor)`. Thus in `Game.exe`, a guard on a roof casts green onto lower courtyards only where unobstructed 3D rays reach that courtyard, and casts **no green** into walled/ceilinged rooms below.

### How `engine/src/ai/overlay.rs` Differs **[eng]**
- **Before fix (Defect 5):** `overlay.rs` drew an unoccluded 40-step flat wedge at `feet` for every guard simultaneously, ignoring all walls, floors, patches, and carts. In stacked tower interiors (`P01`, `P02`, `P04`, `P06` B→A), up to **100%** of sampled spots on the blocked adjacent floor lay inside the drawn green cone!
- **After fix:** `overlay::cone_points` ray-clips the cone fan against all enabled `WOAW_SIGHT` prisms and carts at the guard's standing eye elevation `z_eye` (plus viewport culling so off-screen guards are skipped).
  - Enclosed tower floors (`P01` 256→0, `P02` 238→0, `P04` 160→0, `P06` B→A 224→0, `P07` B→A 22→0, `P09` A→B 47→0, `P16` B→A 6→0) drop to **0 false-positive cone overlaps**.
  - **Remaining `[eng]` difference on open rooftops/parapets:** Because `overlay.rs` draws all guards at once on each guard's single standing plane rather than projecting per-surface onto every `flags & 0x24` polygon below, an open-rooftop or wall-walk guard's horizontal green fan (at `z_eye`) can still visually overlap lower floors on the 2D screen even when `Δz` or the slab below blocks real 3D LOS (e.g., `P09` Lincoln L8→L6: 47/47, `P13` Derby L11→L10: 228/228, `P22` Sherwood Treehouse→Ground: 52/57). Implementing full multi-surface 3D shadow projection (`0x58e7f0`) would match `Game.exe` completely on rooftops too, at the cost of per-surface polygon clipping (best paired with single-guard selection as in `Game.exe`).

---

## 5. Five Engine Defects Found & Fixed

| # | Defect | Root Cause (`Game.exe` vs Engine) | Fix | Regression Test (`engine/tests/tower_vision.rs`) |
|---|---|---|---|---|
| **1** | **Double-subtracted vertical distance** blinded guards on towers & platforms at diagonal range (`P12`, `P19`, `P21`) | `FUN_00489680` (`0x489872`, `0x489936..0x48994c`) compares **2D** ground distance² (`dx² + (dy·Y_STRETCH)²`) against `reach² = range² - Δz²` from `FUN_0048db80` **[bin]**. Engine passed `reach` into `sees_point_if`, which checked **3D** `d2_2d + Δz² <= reach²`, subtracting `Δz²` twice. | Added `View::sees_point_reach_if` in [`engine/src/ai/perception.rs`](../engine/src/ai/perception.rs) checking 2D distance² against `reach²` and switched `Ai::visibility` in [`engine/src/ai/mod.rs`](../engine/src/ai/mod.rs) to call it. | `cross_floor_visibility_uses_2d_distance_against_plane_reach` |
| **2** | **3 elevated castle areas dropped to `z = 0`** (`nottingham L5 fa=107`, `derby L11 fa=51`, `york L1 fa=49`) | `0x4ef63c` registers every `WOAW` obstacle with `WOAW_HAS_AREA` (bit 2), without requiring `WOAW_PROJECTION` (bit 0) **[bin]**. `area_prisms` filtered on `WOAW_PROJECTION`, dropping `obs 379` (`z=292.2`, Nottingham — caused 0/26 day & 0/17 night sightings in `P17`), `obs 270` (`z=269.1`, Derby), and `obs 372` (`z=195.0`, York). | Removed the `WOAW_PROJECTION` filter in `area_prisms` in [`engine/src/ai/mod.rs`](../engine/src/ai/mod.rs). | `area_prisms_registers_has_area_obstacles_without_projection_bit` |
| **3** | **Characters dropped to `z = 0` on stairs, ladders, climbing walls, elevated doorways, and floor edges** | `Game.exe` keeps `sprite+0xec` sticky across `007 ` bonds (`0x462aa0`) and switches it at doorways using the interior approach point (`0x46d6a4`), never an edge point **[bin]**. Stateless strict `point_in_poly` dropped **142/171** `AZ` stops, **75/81** elevated `FARM` doors, **3** climbing shafts (`lincoln fa=77`, `york fa=55`, `sherwood fa=26`), and **89** `layer > 0` walkable edge points (e.g., `lincoln L4 fa=75`, `z=472`) to `z = 0`. | Added `area_elevated` (`layer > 0`) nearest-prism fallback in `prism_under` and transit-endpoint fallback (`mover_prism`) for raised layer-0 doorways (e.g. `leicester fa=33` `z=50`) in [`engine/src/ai/mod.rs`](../engine/src/ai/mod.rs) + `dist_sq_to_poly` in [`engine/src/ai/perception.rs`](../engine/src/ai/perception.rs). Save format unchanged. | `elevated_stairs_ladders_and_floor_edges_never_drop_to_ground_zero` |
| **4** | **Closed building interior vision/unblip leaks + missing `EYE_HANDS` (`+85`)** | `update_hero_sight_unblips` (`runtime.rs`) did not skip hidden / `climb.inside` heroes or NPCs (`0x487eba`, `0x487d81`) **[bin]**; `Ai::sees_around` (`patrol.rs`) did not skip hidden / `climb.inside` targets (`0x48a17d..0x48a19d`) **[bin]**; `Ai::visibility` did not check `climb.inside` directly (`0x489710..0x4897a4`) **[bin]**; `eye_point` / `visibility` lacked `+85` for posture `0x10` on Little John's hands (`0x478c20` / `0x478960`) **[bin]**. | Guarded `hidden || climb.inside` in [`engine/src/script/runtime.rs`](../engine/src/script/runtime.rs), [`engine/src/ai/patrol.rs`](../engine/src/ai/patrol.rs), and [`engine/src/ai/mod.rs`](../engine/src/ai/mod.rs); added `EYE_HANDS = 85.0` in [`engine/src/ai/perception.rs`](../engine/src/ai/perception.rs) and wired it into `eye_point` and `visibility`. | `closed_building_interior_blocks_sight_and_shadow_reveals` |
| **5** | **Unoccluded drawn view cones painted green through tower walls and floors** | `overlay::draw_with_alpha` drew an unclipped 40-step wedge for every guard, ignoring all `WOAW_SIGHT` prisms and carts (vs. `Game.exe` `0x58e7f0` shadow clipping) **[bin]**. | Added `Prism::first_hit` in [`engine/src/ai/perception.rs`](../engine/src/ai/perception.rs) and ray-clipped `overlay::cone_points` against enabled `WOAW_SIGHT` prisms and carts on the guard's eye plane (with viewport culling) in [`engine/src/ai/overlay.rs`](../engine/src/ai/overlay.rs). | `drawn_view_cone_is_clipped_by_tower_walls` |

---

## 6. Verification & Unverified Items

### Completed Checks (from `engine/`)
- `cargo build --release`: **0 warnings**.
- `cargo test --release -- --test-threads=4`: **716 passed, 0 failed** (677 lib + 1 `rhsmoke` bin + 33 `rhviewer` bin [1 ignored] + 5 `tower_vision` [2 ignored audit runners]). Note: in `engine/src/script/tests.rs` (`building_interior_stays_hidden_under_the_script_runtime`), moved `scene.ai.enabled = false` ahead of Robin's walk to Derby door 2 because fixing Defects 1 and 3 let Derby's south-gate archers and stair guard (`npcs 48, 62, 63`) accurately spot and engage Robin climbing the stairs.
- `cargo test --release --test tower_vision audit_places -- --ignored`: **0 standing discrepancies** across all 22 places (day/night, both directions, open/closed cutaways).
- `target/release/rhsmoke --seeds 1,2`: **78 runs, 0 failed** (0 warnings, 0 errors, 0 stuck, 0 save mismatches).
- `target/release/rhsmoke --campaign`: **1 campaign run, 0 failed** (23 missions won, 30 HQ visits, 55 levels loaded, 27 save round trips).
- `target/release/rhsmoke --hunt`: **39 missions, 1,972 guards, 56 patrols, 3,997 links, 290 pickups, 0 issues**.
- `target/release/rhsmoke --abilities`: **39 missions, 7,281 checks, 0 issues**.

### Not Verified
- **Interactive SDL window / visual inspection of clipped cones:** All verification ran headlessly (`overlay::cone_points` + offscreen SDL surface tests); no interactive human playtest in a live window was performed.
- **Live `Game.exe` execution under Windows/Wine:** Reference behaviour was established by static x86 disassembly of `game/Game.exe` (`FUN_00489680`, `FUN_00489eb0`, `FUN_00489d00`, `FUN_0048db80`, `FUN_0048a130`, `FUN_00487d00`, `FUN_004a0a30`, `FUN_00478c20`, `FUN_004ef63c`, `FUN_0057d800`, `FUN_0055f290`, `0x462aa0`, `0x46d6a4`, `FUN_0054fe50`, `0x58e7f0`) and inspecting all 9 `.rhp` / 39 `.rhm` files, not by capturing live traces inside `Game.exe`.
- **Exact bush-hiding formula for crouched heroes (`[inf]`):** The engine's `is_in_bush` crouch-hiding rule (`d_ground > 20.0`) caused the only crouched diffs vs. the pure LOS reference (`P12` Derby L6 `HIRN/BUSH #192` and `P21` Emb03 L0 roadside bushes); its exact `Game.exe` multiplier remains `[inf]` (unchanged in this round).
- **Multi-surface 3D shadow-polygon view cones (`0x58e7f0`):** Intentionally not implemented in `overlay.rs` (`[eng]`); single-plane ray clipping removes enclosed tower floor bleed, while open rooftops/parapets can still visually overhang lower ground on screen.
