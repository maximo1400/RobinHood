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
2. **`BuildingDoor` (`FARM` interior doors)**: connects an outdoor door side to a walk area inside/attached to the building when `area_of` resolves its interior endpoint. Bidirectional.
3. **`Lift { kind }` (` AZ ` stops)**: vertical connectors (`kind`: `1` stairs, `2` ladder, `3` inferred lift/passage) linking `AZ` record stops (`door` pairs). Bidirectional.
4. **`Jump { kind }` (`PPPP` drop/climb zones)**: pairs of jump zones (`add_jumps`, [engine/src/nav.rs:660](/home/max/Projects/RobinHood/engine/src/nav.rs#L660); end `a` = higher end). `kind == 0` with `ha > hb` is marked **`oneway: true`** (drop-down only); `kind == 1` is bidirectional **[inf]**.

- **Cross-area search (`NavMesh::find_path`, `LINK_PENALTY = 16.0`)** **[inf]**: Dijkstra over the `links` graph picks the minimum-cost sequence of `(area, entry -> exit)` legs, runs in-area `find_path` for each leg (snapping link endpoints with `nearest_free(..., 16)`), and retries up to `12` times banning any `(ka, kb)` leg pair whose internal A* finds no unobstructed corner route inside that area.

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
