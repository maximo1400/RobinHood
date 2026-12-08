# Movement & Pathfinding (`engine/src/nav.rs`, `engine/src/orders.rs`, `engine/src/main.rs`)

Walk-area navigation, inter-area linking (doors, lifts, jumps), and hero movement orders implemented in Rust (`rhviewer::nav`, `rhviewer::orders`).

Confidence tags: **[obs]** observed in `Game.exe` disassembly / strings, **[data]** verified across all 9 shipped `.rhp` levels, **[inf]** inferred or clean-room design choice.

---

## 1. Walk-Area Corner Graph (`STAT`, `engine/src/nav.rs`)

### Geometry & Corner Expansion **[obs]**
- **`FUN_00558670` (`STAT` loader / graph builder)**: parses per-layer walk areas and their hole polygons (indexed flat as `level+0x4064`, see [notes/levels.md](/home/max/Projects/RobinHood/notes/levels.md)), corner nodes with one quadrant mask per character size class, and **directed** edges between corners of the **same walk area**.
  - Edge records store corner-to-corner cost (Euclidean distance) and an extra record specifying which quadrant is active at each endpoint.
- **`FUN_00553d20` (quadrant offset expansion)**: converts each active `(corner, quadrant)` into a waypoint inside free walkable space by offsetting the corner by the size-class box (`DEFAULT_BOX = (6.0, 4.0)` for size class `0`, `DAT_006c0db8`):
  - Mask bits: `1 = (-dx, -dy)`, `2 = (+dx, -dy)`, `4 = (+dx, +dy)`, `8 = (-dx, +dy)`.
  - Saddle corners (masks `5` and `10`) are never expanded (`FUN_00556490`).
  - Note on shipped `STAT` edge data **[data]**: the two endpoint quadrant masks encoded in `STAT` edge extra records require swapped `(from, to)` pairing on free-space checks (`engine/src/nav.rs:957`); verified across all 9 `.rhp` levels, **`0 / 31,094`** directed adjacency entries fail swept-box clearance with `half = (5.0, 3.0)` when switchable holes are treated as passable.

### Swept-Box Visibility & Search **[obs]**
- **`FUN_00556990` (segment clearance / box sweep)**: a straight segment `a -> b` is clear if a box of half-extents `(size.0 - 1.0, size.1 - 1.0)` = `(5.0, 3.0)` swept from `a` to `b` does not cross the walk-area outer boundary or any active hole polygon. Spatial queries bucket polygon boundary segments into `64 × 64` px grid cells (`0x42800000 = 64.0f` at `0x556b85`, `EdgeGrid` in [engine/src/nav.rs:101](/home/max/Projects/RobinHood/engine/src/nav.rs#L101)).
- **`FUN_005547c0` & `FUN_00556490` (in-area A* & string pulling)**:
  1. Direct segment check (`segment_free(from, to, half)` first).
  2. Otherwise A* over the precomputed corner-waypoint graph, connecting `from` and `to` to all waypoints visible via `segment_free`.
  3. **String pulling**: intermediate path points whose predecessor and successor have mutual line-of-sight (`segment_free`) are pruned, followed by endpoint snapping (`nearest_free` radii `16` for start, `24` for goal in `NavMesh::find_path`).

### Inter-Area Links **[obs] / [inf]**
`STAT` contains **no edges between distinct walk areas** **[obs]**. In `Game.exe`, doors and lifts are traversed via chained actor orders (`FUN_00467a50`, `"P:\Robin Hood\RHelementactor.cpp"`, `"VERBOTEN: Dead man walking !"` at `0x467d28`) **[obs]**. The engine models four inter-area link types in [engine/src/nav.rs:36-47](/home/max/Projects/RobinHood/engine/src/nav.rs#L36-L47) **[inf]**:
1. **`Door` (`FARM` outside doors/gates)**: links two outdoor walk areas across `FARM` door records (`(x, y, area, layer)`, types `0`, `3`, `7`). Bidirectional.
2. **`BuildingDoor` (doors of `FARM` building records)** — corrected in round 41 (round 40 review H1):
   - **The building is a node of the route graph [bin].** `FUN_004ebc80` creates a building object for every FARM record with kind != 0 (`FUN_0057e4d0`, `+0x30 = 0x2003`, bit 13 = building) and appends it to the building list (`GetBuilding`); its loader `FUN_0057e710` reads each door with `FUN_0051b2a0(stream, building)`. With a building, `FUN_0051b2a0` stores the building itself as the door's side B (`door+0x10`, `0x51b4e4..0x51b51e`; side-B layer `+0x16` = layer count − 1); the stored side-B (area, layer) only picks the door polygon's draw layer (`0x51b4ad..0x51b4c7`). Side A (`+0xc`) is the stored area. `FUN_0057d760` adds the door to the side-A area (`0x51b42e`) and to the building (`0x51b521`).
     - So a building with ≥ 2 doors is a passage, a single-door house a dead end, and **no building door ever lands on a STAT walk area**.
     - Doors of kind-0 records (and ` AZ ` lift stops, `FUN_0057e060` → `FUN_0051b2a0(stream, 0)`) keep their stored side-B area.
   - **Crossing [bin]** (`FUN_00467a50` case 0x13, door types 1/2): an actor whose area `+0xe0` is the building gets `FUN_00469300(order, 0)`: doorway `+0x94`, then the **outside point `+0x18`** (side A, coming out). Otherwise `FUN_00469300(order, 1)` sets `+0x1a4 = 1`: doorway, then the **inside point `+0x20`** (side B, going in), and type 2 plays action 0x26 there. (The round-39 note had `+0x18` / `+0x20` swapped.) The engine walks both legs and skips 0x132 and 0x26 **[eng]**.
   - **Inside, a move is instant [bin]**: the move order (case 0x14) skips path planning when the actor's area has bit 13, copies the order target into the sprite position, sets `sprite+8 = 2` and completes the order.
   - **Engine** (`NavMesh::build` / `add_interior`, `climb`):
     - every building record with a resolvable door gets one hidden `NavArea` (`interior`, `building` = its `GetBuilding` index **[inf: list order = record order]**), a rectangle around the inside points, ignored by point queries (`areas_at`, `locate`, `resolve`);
     - each door links its side A to it (`b.pos` = the stored inside point), so per-door locks, `SetDoorActivation` and `door_links[i]` (scripts address doors by FARM index) work as for any door;
     - before round 41 the engine resolved side B by point, so 33 building doors landed on walk areas (H07 corner towers 68–73 into the courtyard, Derby walkways 4–7 to the ground, Sherwood treehouses 2–4 to the ground, house 3 up to Nottingham area 74, Leicester house rooms 3–7, York areas 4/14/34/47/52, Lincoln area 7) and 6 doors plus every single-door house were dropped **[eng, fixed]**. The round-40 review probes (`review/round40-scripts/building_routes.rs`) now find no NPC route through such a link and the same area reachability as the Game.exe model in all six towns;
     - `climb::prepare` hides the character going in (`a → b`) and shows it coming out; `climb::skip_interior` puts a mover in an interior straight onto the next door's inside point (or its goal);
     - single-door houses are enterable (click the door: `Scene::order_through_door`), e.g. H01 gates 20 / 28.
   - **Hidden while inside**: `Sprite::hidden` from `climb.inside`, kept by `ScriptRuntime::apply` (round 40 review H2) **[bin: area bit 13 gives observers 0 visibility, `FUN_00489680`; hiding the sprite inf]**. `IsActorInBuilding` (#98, `0x577cf0`) reads the actor's area: building 0 = bit 13 set, else area == that building **[bin]**; the engine answers from `Entity::area_building` (the mover's interior) or `PutActorInBuilding`.
   - **[unk]** The interior node's layer: Game.exe gives side B layer count − 1; the engine uses the first door's side-A layer (only visible to a script `GetActorLayer` during a crossing).
3. **`Lift { kind }` (` AZ ` stops)**: vertical connectors (`kind`: `1` stairs, `2` ladder, `3` inferred lift/passage) linking `AZ` record stops (`door` pairs). Bidirectional.
4. **`Jump { kind }` (`PPPP` jumps)**: one link per jump joining the midpoints of the two end segments, heights `(ha, hb)` kept. **Both directions** can be jumped (`FUN_0049dbc0` has a jump-up and a drop-down sequence) **[obs]**; `FUN_0051e800` flags an end (`+0x39`) lying > 40 above the other when either zone's flag `+0x9c` is set (`0x6790d8 = -40.0f`) **[bin]**; the crossing test `0x51b870` (jump link vtable `0x67909c` slot 4) lets a PC with skill 0x16 onto a flagged end only in posture 0x10, i.e. from Little John's hands **[bin]**. Round 24: the flag closes the **jump up onto** the high end (`Link::legup[side]`, `start_ok[side] = !legup[side]`); the drop down is free **[inf: the direction argument of `0x51b870` was not traced to a caller; posture 0x10 only exists at the foot of the wall and `FUN_0049dbc0` handles it only for jumps up]**. Before Round 24 the engine closed the high end as a take-off instead. `Caps::legup` (rider on the hands) opens them (`Caps::can_enter`). `Link::oneway` = `start_ok[0] != start_ok[1]` **[C]**. PCs with skill 0x16 only (`0x51b870`). See §5 and `notes/actions.md` Round 24 (WP-B).

- **Cross-area search (`NavMesh::find_path` / `find_path_caps`)**: a link costs its length plus its type's constant, the link's `+0x28` **[bin constants; the planner's use of `+0x28` inf]**: jumps + 200 (`FUN_0051b6e0`); building doors (door types 1 / 2) + 100 (`[0x67755c]`) and every other door type, gate and ` AZ ` lift stop + 50 (`[0x677484]`), both stored by `FUN_0051b2a0` at `0x51b5c5..0x51b621`. Before round 41 doors and lift stops cost + 16 **[eng]**, so NPCs cut through buildings far more readily. Walking inside a building interior costs 0 (the move is instant) **[inf]**. `Caps` filters links: jumps need skill 0x16 "jump", climbing walls skill 0x15 "climb" **[inf]**; NPCs (`Caps::NPC`, `ai::plan`) use doors, stairs and ladders. Then Dijkstra over the `links` graph picks the minimum-cost sequence of `(area, entry -> exit)` legs, runs in-area `find_path` for each leg (snapping link endpoints with `nearest_free(..., 16)`), and retries up to `12` times banning any `(ka, kb)` leg pair whose internal A* finds no unobstructed corner route inside that area.

---

## 2. Per-Level `STAT` & Link Statistics (`game/DATA/Levels/*.rhp`) **[data]**

Verified against all 9 `.rhp` files using [nav_audit](/home/max/Projects/RobinHood/review/round4-scripts/nav_audit/src/main.rs) (default box `DEFAULT_BOX = (6, 4)`, swept `half = (5, 3)`):

| Level | Layers | Areas | Flat (`STAT` + holes) | Static holes | Switch holes | Waypoints (free) | Directed adj (blocked half) | Links (oneway) | Link breakdown | SCCs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|
| `Croisement01` | 2 | 8 | 54 | 38 | 8 | 449 (447) | 3,190 (0) | 16 (4) | `Door:3, Jump(0):4, Jump(1):9` | 2 |
| `Croisement02` | 2 | 5 | 47 | 32 | 10 | 504 (503) | 2,968 (0) | 4 (1) | `Jump(0):1, Jump(1):3` | 4 |
| `Croisement03` | 2 | 11 | 35 | 13 | 11 | 335 (334) | 1,566 (0) | 15 (10) | `Door:5, Jump(0):10` | 6 |
| `derby` | 12 | 40 | 53 | 13 | 0 | 597 (592) | 1,888 (0) | 49 (2) | `BldgDoor:4, Door:17, Jump(0):2, Lift(1):22, Lift(2):4` | 9 |
| `leicester` | 7 | 51 | 105 | 54 | 0 | 1,108 (1,103) | 4,058 (0) | 87 (1) | `BldgDoor:7, Door:35, Jump(0):3, Jump(1):19, Lift(1):16, Lift(2):2, Lift(3):5` | 1 |
| `lincoln` | 14 | 52 | 93 | 41 | 0 | 1,089 (1,087) | 3,986 (0) | 56 (3) | `BldgDoor:5, Door:21, Jump(0):3, Jump(1):7, Lift(1):12, Lift(2):2, Lift(3):6` | 11 |
| `nottingham` | 9 | 80 | 141 | 57 | 4 | 1,505 (1,505) | 5,638 (0) | 113 (14) | `BldgDoor:11, Door:31, Jump(0):15, Jump(1):22, Lift(1):34` | 17 |
| `sherwood` | 9 | 11 | 39 | 28 | 0 | 460 (450) | 2,162 (0) | 13 (0) | `BldgDoor:3, Jump(1):1, Lift(1):2, Lift(2):7` | 2 |
| `york` | 7 | 109 | 155 | 43 | 3 | 1,498 (1,498) | 5,638 (0) | 162 (19) | `BldgDoor:5, Door:28, Jump(0):20, Jump(1):50, Lift(1):43, Lift(2):2, Lift(3):14` | 11 |

Notes from geometry checks:
- **0 / 31,094** directed graph edges fail `segment_free(..., (5, 3))` across all 9 levels.
- `york` area `0` contains a geometric pinch between the outer wall (`v[74..76] = (227,867)-(242,915)-(335,947)`) and overlapping `hole[18]`/`hole[21]`, enclosing an isolated 2-waypoint pocket (`wps [176, 177]` around `(269, 937)`) disconnected from the remaining `530`-waypoint connected component of area `0`.

---

## 3. Hero Order Execution & Frame Stepping (`engine/src/orders.rs`)

- **Move action IDs **[obs]****: `RecordMove` (`0x5740b0`) selects action `6` (walk) or `10` (run). `FUN_005b86b0` → `FUN_005b8050` resolves animation group `table[anim] + facing` (`facing` `0..15`, clockwise from up).
- **Tick & frame-driven stride **[obs]****: `FUN_005b7820` advances each animation frame for `duration + 1` ticks (at `40 ms` / `25 Hz`). When a frame begins, `FUN_005bdc20` steps the actor along its heading by `|frame.extra| * speed` pixels (`SPEED = 1.0` for heroes **[inf]**).
- **Turning speed penalty **[obs]****: Verified in `FUN_005b86b0` (`0x5b8ac7..0x5b8ae2`): when current facing (`+0xd8`) differs from desired facing (`+0xda`), step size is multiplied by `0.6f` (`[0x679e40] = 0.6000000238418579`) and clamped up to `0.7f` (`0x3f333333`). [engine/src/orders.rs:142](/home/max/Projects/RobinHood/engine/src/orders.rs#L142) turns `1/16` step per tick toward `dir_from_vector` **[inf]** (exact turn rate in `Game.exe` not yet disassembled).
- **Arrival **[obs]****: Order completion (`FUN_00467a50`, state `2`) transitions the actor back to action `0` (idle).
- **Orders vs camp scripts (round 41)**: a direct order also ends the hero's script sequence steps (`ScriptRuntime::player_ordered`, `notes/script-runtime.md` Sequences). This was the "crowded Sherwood walk orders get dropped" playtest bug. Pathfinding, group targets and click resolution were ruled out: 150 crowd clicks, 4/8/50-hero group orders and a 24-px right-click sweep of the whole camp floor all walked (only the Trainer NPC and the isolated layer-2 area 4 refuse). There is no character-vs-character blocking in the engine **[eng]**.
- **Group formations **[inf]****: `group_targets(nav, area, target, count)` ([engine/src/orders.rs:210](/home/max/Projects/RobinHood/engine/src/orders.rs#L210)) fans multi-hero selections out onto nearby concentric rings around `target`, accepting points only if `area.point_free(p, nav.half)` and `nav.find_path(area, target, area, p)` succeed (with `16`-px fallback offsets).

---

## 4. Viewer & `keyset1` Controls ([engine/src/main.rs](/home/max/Projects/RobinHood/engine/src/main.rs#L315-L440))

| Input | Action |
|---|---|
| Left click (walk area) | Move selected hero(es) to clicked position (`walk`) |
| Left double-click | Run selected hero(es) to clicked position (`run`, action `10`) |
| Left click on hero / Left drag box | Select hero (feet position) / box-select heroes (`Shift` adds/toggles) |
| Right or Middle click (without drag) | Order selected heroes to stop |
| `1`–`5` (scancodes DIK `2`–`6` per `keyset1.cfg`) | Select hero `1`–`5` (`Shift` adds/toggles) |
| `Q` / `D` (scancodes) | Select all heroes / Deselect all heroes |
| `G` | Toggle `STAT` corner graph + pink switchable holes overlay |
| `F1` | Toggle debug overlay + area links (doors cyan, lifts magenta, jumps orange) |
| `L` / `O` / `M` / `N` | Toggle labels / outlines / occlusion masks / night-fog lighting tint |
| `Space` / `Enter` | Pause-resume simulation / Close active script popup |
| `+` (`=`) / `-` / `0` / Mouse wheel | Zoom camera `×2` / `×0.5` / reset zoom to `1.0` / wheel zoom |
| Arrow keys / Numpad `4,6,8,2` (`Shift` × 3) / Right- or Middle-drag | Pan viewport (`rhviewer --order <X> <Y> --hero <N> [--run] --graph`) |

---

## 5. Layer transitions (`engine/src/climb.rs`) **[obs]** unless marked

Skill names: table at `0x56c700` pairs names with ids: **0x15 "climb"**, **0x16 "jump"** (also "megajump"). Climbers (skill 21) are exactly the characters with anims 19–24; jumpers (skill 22: Robin, Will, MerryManA) exactly those with 25–33.

**Door / lift crossing = order 0x13 of `FUN_00467a50`.** It records the door at actor `+0xf4` and the side at `+0xf8`, then switches on the door type `door+0x88`:
| type | handler | sequence |
|---|---|---|
| 0, 3, 7, 8 | inline | walk (order move action) to doorway `+0x94`; action 0x127 (change area); [PC through a low door: crouch 0xd, sneak 0x10]; walk to the far point (`+0x18` from side `+0x10`, else `+0x20`); 0x127 |
| 1, 2 (building) | `FUN_00469300` | walk to doorway, action 0x132, 0x127, walk to the inside point `+0x20` (type 2: action 0x26) going in, or the outside point `+0x18` coming out, 0x127 |
| 4/6 (top stop), 5 (bottom stop) | lift area `+0xf0`: 1 `FUN_0046a900`, 2 `FUN_00469770`, 3 `FUN_0046a000` | below |

AZ data **[data]**: every lift is a walk area of its own (the stair flight / ladder shaft, `area` = flat index); stop type 5 is at the bottom (inner point above the doorway), type 4 at the top. Stop `a` = outside (other layer), `c` = inside the shaft.

- **Stairs (type 1)**: the move action 6 → **7** (stairs walk, 12 frames, 5 px/tick), run 10 → 0x126 (not present in any `.rhs`; the engine keeps run) on the stair side.
- **Ladder (type 2) / climbing wall (type 3)**, anim ids ladder (wall):
  - bottom stop, from the ground: walk to doorway (stopping short by the mount anim's length), **34 (19)** mount, 0x127, **35 (20)** climb up into the shaft;
  - bottom stop, from the shaft: **38 (21)** climb down to the doorway, **39 (23)** step off, 0x127, walk out;
  - top stop, from the top: walk, 0x32 turn, 0xd crouch (PCs), **37 (24)** mount, 0x127, **38 (21)** climb down;
  - top stop, from the shaft: **35 (20)** climb up to the doorway (distance 45 / 60), **36 (22)** get off, 0x12 stand up (PCs), 0x127, walk out.
  - Climb anims play in mode 2 (one frame per tick): 36 px per 12 frames = 3 px/tick. Soldier variants 0xe3–0xe8 for class 0x14 with `+0xa2c` set **[obs, not used]**.
- **Jumps (`FUN_0049dbc0`)**: take-off = actor projected on the near jump line, heights interpolated; world point = `(x, y + h, h)`, screen y = world y − z. Threshold 60 (100 in state 0x10).
  - `kind` 0, Δh ≥ 60 (up): 25 take-off (faces the target, `FUN_005fcc50(1.0)`), 26 flight to 60 below the landing point, 27 pull up, 0x12.
  - `kind` 0, Δh ≤ −60 (down): 28 hang, 29 fall, 30 land.
  - otherwise (hop): 31, 32 along trajectory points (`FUN_004b6170`), 33; carrying (`+0x268`): 0x61, 0x63, 0x62; crouched: 0x84 / 0x81 / 0x83.
  - Flight (PC dispatcher case 3, 0x496914): speed 15 (26), 20 (29), 8 (32, 0x63) px/tick (`0x6774e4`, `0x6774a0`, `0x677690`), constant 3-D velocity for `max(1, round(L·(1/speed) − 1))` ticks, anim in mode 8; at the end the actor is snapped to the target and its area recomputed (`FUN_0057d800`).

Engine: `nav` keeps lift type per area (`NavArea::lift`), stop type (`Link::stop`) and jump heights; `climb::prepare` (called by `Scene::step` before each `Mover::step`) turns a reached link point into phases (walk / play / fly / switch area), `climb::step` runs them. In a shaft the mover walks with 7 or climbs with 35/38 (20/21) facing up the shaft. **[inf]**: hop arc height `clamp(L/4, 6, 24)`; the top-mount turn/crouch is skipped; building doors hide the hero while inside the building (`Sprite::hidden`); 0x132 / 0x26 not decoded.

**Interrupted crossings (Round 17, engine) [inf: the game's own handling of a KO'd climber not decoded]**:
- A hero knocked out or killed mid-crossing (`Scene::hero_down`) drops the door / ladder / jump on the spot: `Scene::step` and `Scene::order_stop` call `Mover::cancel_transit` (path cleared, `lift = 0`, kept where he is if inside a walk area of his layer, else `NavMesh::resolve` within 64 px on that layer, else the crossing's landing point) and then skip `climb::prepare` / `Mover::step` / `sync_motion`, so the `HIT_DEAD` / `FALL_KO` anim played by `crate::actions` stays. A plain (non-downing) blow still finishes the crossing first, as before.
- A new move order during a crossing is planned from the landing point (`Mover::plan_from` → `Transit::end()`), not from the side being left; `Mover::follow` stores it with `next = 0`, and `climb::step` picks it up on landing from the first point past the landing point (or a link point right there, crossed next). `Mover::stop` during a re-ordered crossing stops on the landing point.

Tests: `climb::tests` (Derby ladder up/down incl. an archer, Derby stairs, Croisement03 jump up / drop, Leicester hop arc, Derby building door hide/show, Nottingham building passage hidden and instant inside, NPC caps avoid jumps), `climb::scene_tests` (S04 Tuck climbs the ladder via `Scene::order_move`; Emb02 Will hops a PPPP jump; a hero KO'd / killed on the S04 ladder stays put with his KO / death anim; a re-order while mounting the ladder is planned from the landing point and never leaves its area), `nav::tests::jump_oneway_either_end`. Screenshots: `extracted/round10/climb_ladder_derby*.png`, `climb_hop_*.png`.

### Climb get-off / mount positions (playtest fix)
- `FUN_0046a000` (wall, lift type 3) stops the climb **60** px below the top doorway (`0x46a4fa`) and `FUN_00469770` (ladder, type 2) **45** px (`0x469a49`) [bin]; the get-off anim then starts there.
- `.rhs` group `unk` is the key frame: 22/27 frames 0–3 are drawn with the hero 60 px below the ledge, from frame 4 at the ledge (bank frame dims are continuous only that way); 24 is the reverse (key 5) [obs]. `Phase::Play { from, to }` keeps the mover at `from` until the key frame, then puts him at `to` (and applies the following area/layer switch at once) [inf].
- Engine: wall climbers stop at `WALL_TOP_REACH` below the door (`top_reached`), play 22 from there to the door; top mount plays 24 from the door to 60 below and climbs on only if the target is further down. Climbs past a stop keep their position (no snap back to the stop point). Type-6 top stops use anims 0xff/0x100 in the original, which Robin lacks → 22/24 fallback [inf].
- **Ladder get-off (round 23)**: `FUN_00469770(door, 1, 0)` queues element 0x23 (35) aimed at the doorway `+0x94` with stop distance `+4` = 45.0 and `+0x2a` = 0, then element 0x24 (36) aimed at `+0x94`, [0x12 stand-up for PCs], 0x127, walk 6 to `+0x18`, 0x127 [bin]. From the ground (`(0, 1)`): walk 6 to `+0x94` stopping `FUN_005bddb0(0x22)` short (= group `+0x10`, Σ frame `extra` of anim 34 = 0), 34, 0x127, 35 to `+0x20`, 0x127; from the top (`(1, 1)`): walk stopping |Σ37 + Σ13| short, 0x32 turn, [13], 37, 0x127, 38 to `+0x20` [bin]. 36's own motion is its frame `extra`: 0 on every frame but 10 on the last [data]. Robin's 36 frames are exactly 22's frames 4..8 (the half 22 draws at the ledge) and its last frame matches the standing frame at the doorway (Tuck: bottom 159 vs 158) [data], so the engine climbs to `LADDER_TOP_REACH` below the doorway (`top_reached`, now for kind 2 too) and draws 36 at the doorway from its first frame, the layer switch applied with it [inf]. The frame top then rises 14–20 px at the handover (a pull-up) where the old placement (climb to the door, 36 there) dropped it 23–31 px [data, Derby ladder, Tuck]. Test `climb::scene_tests::ladder_get_off_pulls_up_at_the_doorway`. The executor of a sequence element with a point and `+0x2a = 0` (whether it snaps the actor onto the point) was not found **[open]**.
- Hidden at the ledge: fixed, see `notes/rendering.md` "Climbers and the ledge masks".

**Leg-up jumps (Round 24, `crate::actions::legup`)** [bin]: from Little John's hands (posture 0x10) `FUN_0049dbc0` uses the threshold 100: Δh ≥ 100 → 131 (take-off from the hands, the rider's height + 40 at its key frame, `0x6774c8`), 26, 27; otherwise 132, 32, 33. Engine: `ClimbState::from_hands` (set by `legup`, saved) makes `climb::prepare` play 131 / 132 with a `Play` from the feet to 40 px up (key frame) and fly from there **[inf: screen lift = world height]**; drops are never taken from the hands. Leg-up ledges in the data: Croisement02 link 0 (54 up), Nottingham link 83 (129 up) with no other route; Nottingham link 103, Derby 47/48 with other routes [data].

Open: zone flag byte behind `+0x9c` (now known: zone `+0x9c`, read by `FUN_0051e800`; its PPPP source byte is the zone record's `u8 flag`) **[inf]**; actions 0x127 / 0x132 / 0x124 bodies; real door costs.

**Click floor = top-down layer scan (round 39)** **[bin]**: the mouse pick `FUN_004debf0` calls `FUN_004e9760` (or `FUN_004e9920`), which walks the layers from the top (`level+0x3e9c − 1` down to 0) and keeps the first layer whose sector (`FUN_004e8fc0`) lies under the point; the selected hero's layer is not consulted. The engine had preferred the hero's own layer, and since the Sherwood ground area runs under every treehouse, a click on a deck sent a ground hero underneath it (playtest "the treehouses are on the ground"). `Scene::order_move` now uses `NavMesh::resolve(p, None, ..)` (highest layer). Test `world::tests::click_on_treehouse_targets_the_platform`.
