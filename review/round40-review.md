# Round 37–40 review (commits 0ff5d3f, 899e681, 6ee29ca)

Reviewer: read-only review against `game/Game.exe` (Ghidra via `rea`) and the shipped level data.
Diff reviewed: `git diff 0d2ece2..6ee29ca`. File:line references point at **6ee29ca** (the working
tree has moved on since; other agents are editing `engine/`).

Checks run on a clean `git archive 6ee29ca` snapshot (outside the repo):

- `cargo test --release -q -- --test-threads=4`: **510 passed, 0 failed** (plus the bin/doc suites).
- `rhsmoke --seeds 1,2`: 78 runs, 0 failed, 0 stuck, 0 save mismatches.
- Probes (sources and outputs in `review/round40-scripts/`):
  - `building_doors.rs`: every FARM building door and the link the engine made for it.
  - `building_routes.rs`: compares the engine's routes with the Game.exe building model.
  - `interior_visibility.rs`: checks whether characters inside a building stay hidden while the script runtime runs.

Tags: **[verified]** = checked in the binary and/or by a probe; **[suspected]** = read from code, not reproduced.

---

## Summary

| # | Sev | Finding | Status |
|---|-----|---------|--------|
| H1 | High | Building doors: Game.exe always links a building record's door to the building itself (side B). The engine links 33 such doors straight onto walk areas and drops 6. The result is shortcuts Game.exe does not have (H07 towers into the courtyard, Sherwood treehouses down to the ground, house 3 up to Nottingham area 74, …) and missing passages | verified |
| H2 | High | In every mission with a script, `ScriptRuntime::apply` un-hides characters inside a building interior on every tick. They are drawn walking through the house and guards can see them | verified (probe) |
| M1 | Med | Route cost of a door crossing: Game.exe uses `\|A−B\| + 50` (doors) or `+ 100` (building doors). The engine uses `+ 16`, so it routes through buildings far more readily | verified (constants) |
| M2 | Med | Inside a building Game.exe moves the actor to the next door instantly. The engine walks it, hidden, across a rectangle (seconds in H07's keep) | verified (branch); position write [inf] |
| M3 | Med | `IsActorInBuilding` (#98, used about 20 times in the scripts) ignores characters crossing a building; Game.exe reads the area's bit 13 | verified |
| M4 | Med | Three tests were loosened to accept the new building detours, so a patroller stuck walking would now pass | verified |
| L1–L9 | Low | Doc offsets swapped, single-door buildings, the UNLOCK cheat re-activates doors, net id clash, TIMELESS gaps, SetAIState side event, TOTO unique-profile PCs, debug tools | see below |

No issues found in: the victory leave prompt / `VictoryGate` (matches `FUN_004e3220` / `FUN_004e3260`),
the `FilterAIEvent` code table (matches the switch at `0x410620` exactly), `SetAIState`'s state
dispatch (matches `FUN_00575c80`), the top-layer click (matches `FUN_004e9760`), the save version bumps.

---

## H1 — Building door linkage does not follow Game.exe [verified]

**Where:** `engine/src/nav.rs:700-715` (`NavMesh::build` FARM loop), `nav.rs:741` (`side_area`),
`nav.rs:765` (`add_interior`). It also undermines `engine/src/climb.rs:370-384` (the "passage"
show-on-landing rule).

### Game.exe

- **The loader.** `FUN_004ebc80` (FARM) creates a building object (`FUN_0057e4d0`, `+0x30 = 0x2003`, bit 13 = building) for every record with kind != 0. Its loader `FUN_0057e710` reads the doors with `FUN_0051b2a0(stream, building)`: at `0x57e72d` `this` is saved in `[esp+0xc]`, and at `0x57e795..0x57e79c` it is pushed as the 2nd argument.
- **Side B is the building.** In `FUN_0051b2a0` at `0x51b4e4..0x51b51e`: `mov ecx,[esp+0x44]` (the building) / `test ecx,ecx` / `jnz`. With a building, `door+0x10` (side-B area) **is the building** and `+0x16 = special_layer − 1`. The stored side-B `(area, layer)` is used only for the draw layer of the door polygon (`0x51b4ad..0x51b4c7`). Side A (`+0xc`) always uses the stored area index (`0x51b428`).
- **Both areas list the door.** `FUN_0057d760` is called with ECX = side-A area (`0x51b42e`) and ECX = the building (`0x51b521`). So the building is a node of the area graph that holds every one of its doors:
  - a building with ≥ 2 doors is a passage (the round-39 idea is right);
  - a building with 1 door is a dead end;
  - **no door of a building record ever lands on a STAT walk area**.
- **Which point is which.** `FUN_00467a50` case 0x13, door types 1/2: an actor whose area `+0xe0` is the building (side B) gets `FUN_00469300(order, 0)`: doorway `+0x94` → side-A point `+0x18` (coming out). Otherwise it gets `FUN_00469300(order, 1)`: `+0x1a4 = 1`, doorway → side-B point `+0x20`, then for type 2 action 0x26 (going in).

### Engine

`add_door` resolves side b by point or by flat index. A stored `(0, 0)` side b counts as flat area 0 whenever area 0's polygon contains the point, which is the common case: the ground polygon runs under the houses. Only doors left with no area on side b go into `add_interior`, and only when there are ≥ 2 of them. Probe `building_doors.rs` output (`round40-scripts/building_doors.out.txt`):

- **Building doors linked to a STAT walk area instead of the building** (33 doors):
  - derby 4, 5, 6, 7 (layer-2 walkways → ground area 0);
  - leicester 10, 11, 17–21;
  - lincoln 51, 52, 54, 57, 58;
  - nottingham 3, 31, 32, 68–73, 78, 82;
  - york 22, 35, 39, 40, 113;
  - sherwood 2, 3, 4 (the treehouses: platforms on layers 8 / 4 / 2 → ground area 0).
- **Building doors dropped although Game.exe links them:**
  - derby 3, leicester 12, lincoln 53, nottingham 30, york 21;
  - every single-door house (see L2).

### Impact (probe `building_routes.rs`)

The probe takes one free point per STAT area and plans NPC routes (`Caps::NPC`) between all pairs, at 6ee29ca:

| level | routes | through a non-Game.exe building-door link | main offenders |
|---|---:|---:|---|
| nottingham | 2652 | **1616** | door 31 (area 33 l2 → area 2 l0, 1302 routes), 32, 68–73 (battlements → courtyard area 36), 3, 78 |
| derby | 1260 | **736** | doors 4–7 (walkways → ground) |
| york | 1504 | 410 | 113, 22, 40 |
| lincoln | 1646 | 164 | 52, 58 |
| leicester | 672 | 98 | 10, 11 |
| sherwood | 72 | 34 | treehouse doors 2, 3, 4 |

Reachability also changes. These NPC area pairs are connected only in the engine:

- leicester: 380 pairs (ground ↔ the house rooms 3–7);
- york: 424 pairs (areas 4, 14, 34, 47, 52);
- nottingham: 102 pairs (**area 74, layer 8, reachable from the street through house 3**);
- lincoln: 90 pairs (area 7).

**Known unknown resolved (H07 doors 31 / 32 / 3).**

- Doors 30 / 31 / 32 all belong to building 21: Game.exe links street (door 30, side A) ↔ area 86 ↔ area 85 through that building. The engine instead links 31 and 32 to ground area 2 at their inner points and drops door 30.
- Door 3 is a single-door house: a dead end in Game.exe, but in the engine a passage from the street to area 74 (layer 8).
- Doors 68–73 (buildings 41 and 42) join battlement areas 104 / 105 / 109 and 105 / 103 / 110 among themselves. **They never reach the courtyard (flat 89)**, so the round-39 "door 68 is a passage to the courtyard" premise in `climb.rs:371-375` is wrong.

### Failure scenarios

- H07 / H02 / S01 / H09 / H12 patrols and search routes come down from the battlements into the courtyard through the corner towers (doors 68–73). They pop out visible in the middle of the courtyard, at the tower's inner point.
- Sherwood: merry men's walk orders and scroll pickups (`scrolls.rs:323-326` even works around "the route to a scroll may cross a hut") take a treehouse door from a platform and land on the ground under the treehouse. The other agent's "treehouse draw order" and "Sherwood walk orders" issues may share this cause.
- Nottingham: a guard (or Robin) reaches area 74 (layer 8) through a house door.

### Suggested fix

In `NavMesh::build`, for `b.is_building`, ignore `d.b`'s stored area entirely:

- create one hidden building area per building record (any door count);
- link each door's side a (`side_area(raw.a)`) to it, with `b.pos = d.b.0` (inner point) and `door = d.door`.

Single-door buildings then become dead ends: harmless for routing, and needed for L2. Keep `door_links[di]` pointing at the new links (scripts address doors by index). Then:

- remove the `hide && !into` passage branch in `climb.rs:380-382`, since every building door now leads into an interior;
- restore the original `building_door_hides_and_shows` test, and drop `building_door_passage_shows_on_landing`;
- bump the mission save version, because area indices of interiors change.

---

## H2 — Interior hiding is undone every script tick [verified by probe]

**Where:** `engine/src/script/runtime.rs:1484`:
`scene.sprites[si].hidden = !e.present() || carried || picked;`. It runs in `ScriptRuntime::apply` on every script tick (`runtime.rs:514`) for every entity, heroes and NPCs. `climb.rs` sets `Sprite::hidden` only once, through `vis_change` on the switch tick (`scene.rs` `sync_motion`). The very next `apply` sets `hidden = false`, and nothing hides the sprite again until it leaves the building.

**Probe** (`interior_visibility.rs`, runtime stepped in `main.rs` order): every tick that an NPC spent inside an interior, its sprite was visible.

- H02_Not_EC: 330 interior ticks, all visible.
- H03_Der_MK: 573 interior ticks, all visible.

The existing test `npcs_inside_buildings_ignore_the_outside` runs without a script runtime, so it misses this.

**Game.exe:** a character inside a building is in the building area (`+0xe0`, bit 13). `FUN_00489680` `0x48979b..0x4897a4` gives an outside observer 0 visibility on it; `notes/ai.md:93-101` has the details.

**Failure scenario:**

- In any scripted mission (all of them), a hero walking through H07's keep or a Lincoln house is drawn walking across the roof.
- `Ai::step` lists heroes by `!sprites[i].hidden` (`ai/mod.rs:929`), so guards outside can spot that hero and shoot at it.
- NPCs crossing a building are drawn too.

**Fix:** in `apply`, keep the climb state: `hidden = !e.present() || carried || picked || sp.motion.as_deref().is_some_and(|m| m.climb.inside)`. Better still, let one owner decide `Sprite::hidden` (a `hidden_by_script` flag plus `climb.inside`). Add a regression test that runs `ScriptRuntime::step_scene` + `tick` (as `interior_visibility.rs` does) and asserts `hidden` while `climb.inside`.

---

## M1 — Door crossing costs too low in the route planner [verified constants; planner use inferred]

**Where:** `engine/src/nav.rs:1123` and `nav.rs:1159` (`LINK_PENALTY = 16.0 [inf]`).

**Game.exe:** `FUN_0051b2a0` `0x51b5c5..0x51b621` stores the door's link cost in `+0x28`:

- the length `|+0x20 − +0x18|`;
- plus `100.0` (`[0x67755c] = 0x42c80000`) for types 1–2 (building doors);
- plus `50.0` (`[0x677484] = 0x42480000`) for every other type.

The jump links' `+0x28 = |B−A| + 200` is the same field, and the engine already uses that one (`JUMP_PENALTY`).

**Failure scenario:**

- Crossing a building costs the engine `2 × 16` extra; Game.exe charges at least `2 × 100`.
- So engine NPCs take a building shortcut whenever it saves more than ~32 px. Game.exe needs it to save more than ~200 px.
- More of the round-39 detours (H05 Archer05 "a long way round … through building interior 56", `ai/tests.rs:65`) are engine-only.

**Fix:** per-link cost = crossing length + 50 (`Door`) or + 100 (`BuildingDoor`), taken from the FARM type. Lift stops have their own (untraced) cost; keep 16 there until traced. Re-run `patrols_follow_rails_on_walk_areas` with the loosened clause removed (M4).

## M2 — Moving inside a building is instant in Game.exe [verified branch; position write inf]

**Where:** `engine/src/nav.rs:765-809` (hidden rectangle walked at walk speed).

**Game.exe:** `FUN_00467a50` move order (case 0x14):

- If the actor's area has bit 13 (`(area+0x30 >> 13) & 1`, i.e. a building), it skips path planning.
- It copies the order target (`order+0x6c`) into the sprite position (`FUN_005fc090` / `FUN_00607da0`) and sets `sprite+8 = 2`.
- It calls `FUN_0055f290` and completes the order (`vfunc+0xc(0,1)`).

So the leg from one door's inner point to the next takes zero time.

**Failure scenario:**

- H07 keep (doors 87 / 88 / 89, inner points ~430–500 px apart): engine guards and heroes stay hidden for several seconds, while in Game.exe they come out at once.
- This shifts patrol timing and breaks "dash through the keep" tactics.

**Fix:** in `climb::prepare` / the mover, when the current area is `interior`, jump straight to the next link point. Alternatively, give the interior leg zero length in both the path and the planner cost.

## M3 — `IsActorInBuilding` (#98) does not see building crossings [verified]

**Where:** `engine/src/script/host.rs:699-701` reads only `Entity::building` (set by `PutActorInBuilding` / the `EnterBuilding` arrival). `runtime.rs:1321` does fill `in_building` from `climb.inside`, but only for script zones.

**Game.exe:** `0x577cf0` tests the actor's area bit 13 / building, the same bit as `FUN_00489680`, so it is true for an actor that walked in through a door.

**Failure scenario:** a script that waits with `IsActorInBuilding(robin, 0)` never fires when Robin walks into a house (about 20 call sites, `notes/scripts.md:316`).

**Fix:** after H1, map an entity whose mover area is an interior to that building's index, and answer #98 from it (also #158 / #204 `inside`).

## M4 — Tests loosened around the new detours [verified]

- `engine/src/ai/tests.rs:65-71`: `patrols_follow_rails_on_walk_areas` now passes a patroller that never reaches a second waypoint as long as it is `walking && goal.is_some() && fails == 0`. A patrol that walks forever (an engine-only building loop) passes.
- `engine/src/actions/combat_tests.rs:363-370` and `ai/tests.rs:670-679` drop candidate points whose NPC path is longer than `2×direct + 40`. That hides the H1 / M1 detours instead of flagging them.
- `climb.rs:944` switched `building_door_hides_and_shows` from "first building door" to "first door into an interior". The first derby building door is door 4 (walkway → ground area 0), which is exactly an H1 case.

**Fix:** after H1 and M1, revert these three, or make the patrol clause bounded: `visited ≥ 2` within N ticks.

---

## Low

- **L1 Doc offsets swapped** (`nav.rs:753-764`, `notes/movement.md:30-36`, `climb.rs:6`). "Going in = walk … to the inner point `+0x18`; coming out = … outer point `+0x20`, (type 2: action 0x26)" is reversed. `+0x18` is side A (outside), `+0x20` side B (inside). Going in (`FUN_00469300(…, 1)`) walks to `+0x20` and, for type 2, plays 0x26 there. The code is unaffected (a = first point, b = second). The engine also skips 0x132 / 0x127 and the type-2 action 0x26 (pre-existing).
- **L2 Single-door buildings have no node** (`nav.rs:713`). In Game.exe every house is enterable: a dead-end building node. The click lookup `FUN_004e9760` also redirects a click on a door polygon (bit 10 → `+0x58`, the door) to that door. Heroes cannot hide in houses in the engine. A follow-up, made easy by the H1 fix.
- **L3 `UNLOCK` cheat re-activates doors** (`engine/src/world/patches.rs:440-444`). Any link with a lock flag gets `door_active = true`, which also re-opens doors the script deactivated (`SetDoorActivation`, `door+0x08`). Lock flags and activation are separate fields in Game.exe (`0x51b2e4` vs `+0x8c..`). Clear the flags only.
- **L4 Net identity** (`actions/items.rs:614-620`, `npc_take_net_off`). `FreeNet { net }` finds the net by its sprite id. Every sprite-less net has id `usize::MAX`, so a rescuer can free another sprite-less net [suspected]. The same applies if a net sprite is reused within the 30-tick kneel. Key nets by a unique id.
- **L5 `TIMELESS` is partial** (`scene.rs` `step`). It stops the AI, the non-hero movers and the KO timers, but not NPC action queues (a swing in progress still lands), projectiles in flight, or script timers. Fine for an [eng] cheat; worth one line in the help text.
- **L6 `SetAIState` 3 / 5 side event** (`ai/mod.rs:1932`). `FUN_004169c0(3|6)` first posts event 0x47 through `FUN_00410620`, which calls `FilterAIEvent(0, −2)` on the NPC's script (the return value is ignored). The engine skips that call; a script that counts filter calls would differ. Low.
- **L7 TOTO unique-profile PCs** (`scene.rs` `is_toto_pc`, `game.rs:760-773`). The engine's own doc cites `0x4a0f10` / `0x455ce0`: a TOTO PC with hero flag `+0x35` uses the *campaign's registered* member object. The engine excludes every TOTO PC from pairing, though. Example: H09's `RobinTown (PCRH)` neither starts from nor writes back campaign Robin's state [suspected; check `0x455ce0`].
- **L8 Debug tools see interiors.** `bin/rhsmoke.rs:270` can pick a hidden interior as a random destination, and the nav overlay (`render.rs:1152`) draws the interior rectangles as walkable. Filter `interior`.
- **L9 Interior layer.** `add_interior` gives the interior the layer of the first door's side-A area (`nav.rs:782`). A character crossing between doors on layers 2 and 6 carries layer 2 while inside. That is harmless while hidden, but a script `GetActorLayer` during a crossing would read it.

## Other changes reviewed, no findings

- **Victory leave prompt** (`ui/leave_prompt.rs`, `script/host.rs` `VictoryGate`, `game.rs:928` `mission_end`). It matches `FUN_004e3220`:
  - `+0x4a50 = 1` and `+0x4a51 = show`;
  - without `show`, `FUN_0050eca0(1)` enables the leave button and `FUN_0050eb80(0)` disables abort;
  - `FUN_004e3260` counts any end after the flag as won.

  Script result 2 after the victory sets `victory.end` (`runtime.rs:493`) and party-down ends as a win.
- **FilterAIEvent** (`ai/filter.rs`). `script_code` equals the `0x410620` switch for all of 0x00–0x35. P0 is the source only for source kind 3. The filter runs before the lock tests, as in Game.exe.
- **SetAIState** (#125). The states match `FUN_00575c80`: 1 → `FUN_004169c0(1,0)` (event 0x15 through the event entry); 3 → soldiers only, seek radius 300 / 666; 5 → flee (`FUN_004132d0(7,0,2)`); 7 → `vfunc+0x10(1, 0xe)`; 0 / 2 / 4 / 6 → error.
- **Top-layer click** (`scene.rs` `order_move`). `FUN_004e9760` scans layers from `+0x3e9c − 1` down and takes the first with a sector under the point; the hero's layer plays no part.
- **Hidden papers / beggars** (`world/scrolls.rs`). The status gate (1 or 3 shown) and the walk-point reach are consistent. The status rule was not re-verified in `FUN_004ba7e0`.
- **Strategic wins, objective-done transition.** The blazon goal goes through `VictoryGate`; +1000 is skipped for mission type 3 (`0x4e33be`).
- **TOTO pairing / `absorb`.** Pairing happens before removal, and `created` indices are taken after the losses, so they stay valid.
- **Saves.** Mission v21 (script holds, Finalize) and v22 (`VictoryGate`) are written and read symmetrically, and old versions are rejected by design. Settings v6 ignores `upscale_mode`.

## Test / smoke status (6ee29ca snapshot)

- `cargo test --release -q -- --test-threads=4`: 510 passed, 0 failed.
- `rhsmoke --seeds 1,2`: 78 runs, 0 failed (52 party-down defeats, which is normal for random orders), 0 stuck, 0 save mismatches.
- Neither suite catches H1 or H2: no test runs the script runtime while an NPC crosses a building, and no test compares building doors with the FARM ownership.
