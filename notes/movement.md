# Movement and pathfinding

Confidence tags: **[obs]** / **[bin]** observed in `Game.exe` disassembly / strings, **[data]** verified across all 9 shipped `.rhp` levels, **[eng]** engine-only choice, **[inf]** inferred.

---

## 1. Walk-Area Corner Graph (`STAT`, `engine/src/nav.rs`)

### Geometry & Corner Expansion **[obs]**
- **`FUN_00558670` (`STAT` loader / graph builder)**: parses per-layer walk areas and their hole polygons (indexed flat as `level+0x4064`, see [notes/levels.md](../notes/levels.md)), corner nodes with one quadrant mask per character size class, and **directed** edges between corners of the **same walk area**.
  - Edge records store corner-to-corner cost (Euclidean distance) and an extra record specifying which quadrant is active at each endpoint.
- **`FUN_00553d20` (quadrant offset expansion)**: converts each active `(corner, quadrant)` into a waypoint inside free walkable space by offsetting the corner by the size-class box (`DEFAULT_BOX = (6.0, 4.0)` for size class `0`, `DAT_006c0db8`):
  - Mask bits: `1 = (-dx, -dy)`, `2 = (+dx, -dy)`, `4 = (+dx, +dy)`, `8 = (-dx, +dy)`.
  - Saddle corners (masks `5` and `10`) are never expanded (`FUN_00556490`).
  - Note on shipped `STAT` edge data **[data]**: the two endpoint quadrant masks encoded in `STAT` edge extra records require swapped `(from, to)` pairing on free-space checks (`engine/src/nav.rs:957`); verified across all 9 `.rhp` levels, **`0 / 31,094`** directed adjacency entries fail swept-box clearance with `half = (5.0, 3.0)` when switchable holes are treated as passable.

- Patches open and close the switch holes at run time **[bin]**: see [world objects](world-objects.md). Engine: `NavMesh::switch_hole` drops the corner edges a closed hole cuts.

### Swept-Box Visibility & Search **[obs]**
- **`FUN_00556990` (segment clearance / box sweep)**: a straight segment `a -> b` is clear if a box of half-extents `(size.0 - 1.0, size.1 - 1.0)` = `(5.0, 3.0)` swept from `a` to `b` does not cross the walk-area outer boundary or any active hole polygon. Spatial queries bucket polygon boundary segments into `64 × 64` px grid cells (`0x42800000 = 64.0f` at `0x556b85`, `EdgeGrid` in [engine/src/nav.rs:101](../engine/src/nav.rs#L101)).
- **`FUN_005547c0` & `FUN_00556490` (in-area A* & string pulling)**:
  1. Direct segment check (`segment_free(from, to, half)` first).
  2. Otherwise A* over the precomputed corner-waypoint graph, connecting `from` and `to` to all waypoints visible via `segment_free`.
  3. **String pulling**: intermediate path points whose predecessor and successor have mutual line-of-sight (`segment_free`) are pruned, followed by endpoint snapping (`nearest_free` radii `16` for start, `24` for goal in `NavMesh::find_path`).

- **Area route costs [eng, kept on purpose after the playtest]**: the route over links prices a walk inside an area at its straight length. For heroes who can jump, a blocked walk is priced along the area's corner graph instead (lazily, A* toward the goal; link-end tables cached in `NavMesh::walks`), and a same-area move whose straight line is blocked may still use links. Without this a hero on Nottingham's riverbank walked round by the bridge instead of over the two stepping stones (both banks are area 3; playtest 2026-12-17, `nav::tests::stepping_stones_beat_the_bridge`). Non-jumpers (all NPCs) keep the straight-line Dijkstra.

### Inter-Area Links **[obs] / [eng]**
`STAT` contains **no edges between distinct walk areas** **[obs]**. In `Game.exe`, doors and lifts are traversed via chained actor orders (`FUN_00467a50`, `"P:\Robin Hood\RHelementactor.cpp"`, `"VERBOTEN: Dead man walking !"` at `0x467d28`) **[obs]**. The engine keeps them as four kinds of link (`nav::LinkKind`):
1. **`Door` (`FARM` outside doors/gates)**: links two outdoor walk areas across `FARM` door records (`(x, y, area, layer)`, types `0`, `3`, `7`). Bidirectional.
2. **`BuildingDoor` (doors of `FARM` building records)**:
   - **The building is a node of the route graph [bin].** `FUN_004ebc80` creates a building object for every FARM record with kind != 0 (`FUN_0057e4d0`, `+0x30 = 0x2003`, bit 13 = building) and appends it to the building list (`GetBuilding`); its loader `FUN_0057e710` reads each door with `FUN_0051b2a0(stream, building)`. With a building, `FUN_0051b2a0` stores the building itself as the door's side B (`door+0x10`, `0x51b4e4..0x51b51e`; side-B layer `+0x16` = layer count − 1); the stored side-B (area, layer) only picks the door polygon's draw layer (`0x51b4ad..0x51b4c7`). Side A (`+0xc`) is the stored area. `FUN_0057d760` adds the door to the side-A area (`0x51b42e`) and to the building (`0x51b521`).
     - So a building with ≥ 2 doors is a passage, a single-door house a dead end, and **no building door ever lands on a STAT walk area**.
     - Doors of kind-0 records (and ` AZ ` lift stops, `FUN_0057e060` → `FUN_0051b2a0(stream, 0)`) keep their stored side-B area.
   - **Crossing [bin]** (`FUN_00467a50` case 0x13, door types 1/2): an actor whose area `+0xe0` is the building gets `FUN_00469300(order, 0)`: doorway `+0x94`, then the **outside point `+0x18`** (side A, coming out). Otherwise `FUN_00469300(order, 1)` sets `+0x1a4 = 1`: doorway, then the **inside point `+0x20`** (side B, going in), and type 2 plays action 0x26 there. The engine walks both legs. It has no 0x26: only one door has type 2 (York) and the climb-down plays inside the house, where nobody is drawn (`0x4694e1`, `0x469525`; `0x491b94`) **[data + bin]**.
   - **Inside, a move is instant [bin]**: the move order (case 0x14) skips path planning when the actor's area has bit 13, copies the order target into the sprite position, sets `sprite+8 = 2` and completes the order.
   - **Engine** (`NavMesh::build` / `add_interior`, `climb`):
     - every building record with a resolvable door gets one hidden `NavArea` (`interior`, `building` = its `GetBuilding` index **[bin: `FUN_004ebc80` `0x4ebd2c..0x4ebd42` pushes each kind != 0 record onto the vector at level `+0x40c0` (`0x4582d0` inserts at its end `+0x40c8`), so the list is in record order]**), a rectangle around the inside points, ignored by point queries (`areas_at`, `locate`, `resolve`);
     - each door links its side A to it (`b.pos` = the stored inside point), so per-door locks, `SetDoorActivation` and `door_links[i]` (scripts address doors by FARM index) work as for any door;

     - `climb::prepare` hides the character going in (`a → b`) and shows it coming out; `climb::skip_interior` puts a mover in an interior straight onto the next door's inside point (or its goal);
     - single-door houses are enterable (click the door: `Scene::order_through_door`), e.g. H01 gates 20 / 28.
   - **Hidden while inside**: `Sprite::hidden` from `climb.inside`, kept by `ScriptRuntime::apply` **[bin: area bit 13 gives observers 0 visibility, `FUN_00489680`; hiding the sprite eng]**. `IsActorInBuilding` (#98, `0x577cf0`) reads the actor's area: building 0 = bit 13 set, else area == that building **[bin]**; the engine answers from `Entity::area_building` (the mover's interior) or `PutActorInBuilding`.
   - The interior node's layer: Game.exe gives side B layer count − 1; the engine uses the first door's side-A layer. No effect: only a script `GetActorLayer` could tell, and no shipped script calls it **[data]**.
3. **`Lift { kind }` (` AZ ` stops)**: vertical connectors (`kind`: `1` stairs, `2` ladder, `3` inferred lift/passage) linking `AZ` record stops (`door` pairs). Bidirectional.
4. **`Jump { kind }` (`PPPP` jumps)**. One link joins the two segment midpoints, with
   areas from the [paired zones](levels.md#pppp-jumps-obs). **[bin]** `0x51e800` stores the
   difference between the first height samples (destination minus source). When either
   zone has `+0x9c` set and the difference is below −40, the source of the drop is marked
   at `+0x39`. `0x51e7e0..0x51e7ea` passes the direction to `0x51b870` (jump vtable
   `0x6790ac`, slot 0). The check reads the opposite end's flag. A jumper (PC skill
   `0x16`) needs posture `0x10` on Little John's hands to jump **onto** that high end.
   The drop is free. See §5 and [actions](actions.md).

- **Jump cursor [bin]**. For a zone (`0x8000`, `0x4cc6df`), `0x4e2150` uses the first
  selected PC with skill `0x16`. `0x51e7b0` requires the PC's current area to equal
  the source area. `0x51e8e0` minimizes the sum of squared distances from feet to take-off
  and pointer to landing (`0x5fc6d0`, scale 1). `0x51e890` returns the signed difference.
  Negative gives down `0x43`, otherwise up `0x42` (`0x4cc73d..0x4cc87d`). With no eligible
  jump the normal ground case re-enters `0x4cc100` on the underlying area at `0x4cc8b0`.
  The cursor lookup passes 0 for the posture check and 1 for permission to preview a
  boost, so the up arrow can appear before mounting. Orders pass 1 for the posture
  check (`0x4d78fe..0x4d790c`). In the engine hover and orders share the zone picking, and
  pathfinding enforces the actual abilities.
- **Ladders and climbable walls under the pointer [bin]**. ` AZ ` stops and lifts have polygon fields (registered at
  `0x51b372..0x51b551` when valid), but all are empty in the nine levels [data], so only the walk area counts:
  `0x4e9760` / `0x4e9920`, top layer first. A lift area of type 2 or 3 shows the climb cursor 0x24
  (`0x4cc5c1..0x4cc698`; a wall only when every selected hero can climb, `0x4e21e0`), and a click keeps the pointed
  spot, on the ladder too. There is no radius around the stops. Engine: `game::ground_cursor`, `Scene::group_crossing_at`.
- **Ground cursors [bin]**: outside the map or in an area no door leads to (`+0x64` = 0) 0x23; else 0x11, or 0x40 when a
  selected hero has opponents (`+0x268`, `0x4e1890`). With "go behind house" held 0x1c instead of 0x11 and 0x1d instead
  of 0x23 (`game::behind_cursor`).
- **Nottingham [obs]**. On the bridge (flat 77), (982,1537) is ordinary ground.
  From the roof (115) it offers a drop. From 77 the roof at (1094,1482) offers a jump up.
  On the castle stairs (88), (655,1398) targets the ledge (107) via jump 7, a 129-unit
  boost. Jump 8 connects 107 to the wall behind it (104). Daytime S01 *First Companions*
  has no Little John. Hint 19 reports the castle closure, and StartUp sets gate 76
  locked and unpickable (#186, #187). S01 and nighttime H02 have no unassisted path
  from 88 to 107 after startup. The engine's debug option UNLOCK permits a detour via the portcullis
  (65–67), the stairs, flat 104 and jump 8. The direct boost still requires Little John.

- **Cross-area search (`NavMesh::find_path` / `find_path_caps`)**: `0x4f9a80` / `0x4f9d60` run an A* whose nodes are the links: g = straight distances between link ends (stored per pair at load, `0x51a739..0x51a9c7`) + the `+0x28` of every link crossed, h = straight distance from the far end to the goal. The crossing's own length does not count, and a move within one area never searches links (`0x58273f`) **[bin]**. The engine does the same, except for jumpers, whose walks are priced along the real path and whose crossings count their length **[eng, on purpose: see Area route costs]**. `+0x28` **[bin]**: jumps + 200 (`FUN_0051b6e0`); building doors (door types 1 / 2) + 100 (`[0x67755c]`) and every other door type, gate and ` AZ ` lift stop + 50 (`[0x677484]`), both stored by `FUN_0051b2a0` at `0x51b5c5..0x51b621`. For jumpers walking inside a building interior costs 0 (the move is instant) **[eng]**. `Caps` filters links: jumps need skill 0x16 "jump", climbing walls skill 0x15 "climb" **[bin]** (jump link vfunc 0 `0x51b870`: PC `type & 0xf == 0xc` with `FUN_0049d560(0x16)`; lift stop `0x57de30`: type 3 wall needs a PC with skill 0x15, type 2 ladder refuses class 4 civilians, type 1 stairs refuses animals except kind `+0x1d0 == 1`); NPCs (`Caps::NPC`, `ai::plan`) use doors, stairs and ladders. Then Dijkstra over the `links` graph picks the minimum-cost sequence of `(area, entry -> exit)` legs, runs in-area `find_path` for each leg (snapping link endpoints with `nearest_free(..., 16)`), and retries up to `12` times banning any `(ka, kb)` leg pair whose internal A* finds no unobstructed corner route inside that area.

---

## 2. Per-Level `STAT` & Link Statistics (`game/DATA/Levels/*.rhp`) **[data]**

The original audit below used all nine `.rhp` files with `DEFAULT_BOX = (6, 4)` and
swept `half = (5, 3)`. Its link and component counts predate building interiors
and the overlapping jump fix. **[obs]** The paired zones now give 23 jumps in
Leicester, 38 in Nottingham and 72 in York, matching every PPPP record.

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
- **Tick & frame-driven stride **[obs]****: `FUN_005b7820` advances each animation frame for `duration + 1` ticks (at `40 ms` / `25 Hz`). When a frame begins, `FUN_005bdc20` steps the actor along its heading by `|frame.extra| * speed` pixels (`SPEED = 1.0` **[bin]**: every walk / run call passes the current element's vfunc `+0x28` (`0x466031`, `0x46619e`), which is `0x584d30` = `[0x67749c]` = 1.0 in all four element vtables `0x679cd8`, `0x679d04`, `0x679d30`, `0x679d5c`; other calls push 1.0 directly).
- **Turning speed penalty **[obs]****: Verified in `FUN_005b86b0` (`0x5b8ac7..0x5b8ae2`): when current facing (`+0xd8`) differs from desired facing (`+0xda`), step size is multiplied by `0.6f` (`[0x679e40] = 0.6000000238418579`) and clamped up to `0.7f` (`0x3f333333`). [engine/src/orders.rs:142](../engine/src/orders.rs#L142) turns `1/16` step per tick toward `dir_from_vector` **[bin]** (`0x55f0f0`, `orders::step_turn`, called once per tick by the walk handler at `0x464d6a`; see [actions](actions.md) P3-10).
- **Arrival [bin]**: each path leg is an order of its own. After the step, `0x560460` tests dot(target − pos, heading) ≤ stop distance (order `+4`); with stop distance 0 the walker is put on the target (`0x5b9397..0x5b9465`) and the rest of the stride is lost; the next leg starts next tick. No slide, no deceleration. Engine: `Mover::advance`. The last order done, the actor goes back to action `0`.
- Direct orders end a hero’s script sequence (see [sequences](script-runtime.md#sequences-o-unless-marked)). Sherwood’s isolated layer-2 area 4 is unreachable [data].
- **Stepping round each other [bin]** (`FUN_00561040`, from the stride at `0x5b8b2f`; `avoid.rs`):
  - Everybody on the same layer and area is a circle with a hard core and a soft rim (`0x47a520`, table `0x47a810`):
    standing 4 + 12, in melee 4 + half the weapon distance, lying 10 + 15, rider 20 + 35; nobody on a ladder, a wall or in
    the air. Not counted: the walker's own load, somebody on the very same spot, anybody more than 60 px off or less
    than 5 px ahead, and for a hero in melee the lying.
  - The walker's radius is 4. A stride ending in a circle is bent along it, to the side it leans to (`0x520ce0`,
    `0x520e10`). It needs free ground (`0x4f9170`), a clear line to the target (`0x4f6c20`) and must not lead back where the
    leg has been (`0x563ed0`). Else he goes straight on through the others (`0x5631bd..0x563592`) and his radius shrinks
    by 0.2, down to 1; after 50 such tries he gives the walk up (`0x563e90`).
  - Walls bend a stride as well, but only while somebody is in the way (`0x561513`, `0x5618c7`): their sides and outer
    corners within 5 px of the walker (`0x4ed070`, `0x4ec560`, `0x561bac`, `0x561ccd`), core 0 and band 5 (`0x4e9a97`,
    `0x4ea0c2`; side `0x51fea0`, `0x51ff60`; a corner counts between the normals of its sides, `0x520ce0`). So he slides
    along at 4 px. A cart's footprint always counts, core 0 and band 15 (`0x4ecc60`, `0x4ad84c..0x4ad957`).
  - The one nearest to the line of the stride bends it first, and the line is drawn anew after each (`0x560840`,
    `0x562083..0x56259f`).
  - On a detour a corner is done once the next leg is clear, the end within 10 px (`0x560460`). So whoever is sent to a
    spot where somebody stands stops beside him.
  - The person the walk is *to* (order `+0x30` → `+0x124`, `0x5b8958`) is no obstacle (`0x5612e5..0x5612ed`), and the walk
    ends at the two radii + 10 from him (`0x5605b2..0x560620`).
  - Off for actions 7 and 8 (stairs) and for walks in from outside the map (order flag `+0x88 & 2`, `0x467d5c`).
  - Engine **[eng]**: a mover does not know that person. Whoever is on the end of the walk is left out, except on a hero's
    walk to a place (`Avoid::to_place`, set by `order_move`) and for NPCs, who leave out only their target and the
    lying. A cart's layer is not compared (10 carts, one per mission, all on open ground). A
    walker who already touches a wall follows his path without detours, as none of his strides would be free.
- **Group orders [bin]** (`FUN_004cac00`, the selected list at `+0x49f8`): a single hero goes to the point. Several are *in formation* when each in turn has a partner nearer than 70 px and farther than 10 (a pair counts once, except towards the last hero; so two heroes never are, `0x4cae34..0x4caf7b`): each keeps his offset from the group's mean. Otherwise the spots lie on a circle of 23 px around the point, spot i at angle 2π·i/n clockwise from the top (`0x4cb36a`), and each hero asks for the nearest spot, the farthest asker getting it, until all are dealt (`0x4cb805..0x4cbda8`). Every spot is first pushed out of the walls towards the clicked point (`0x4f5e50`, `0x4cb26b`), so nobody ends behind a wall; if that fails the hero says remark 0xe (`0x4cb276`) and stays. Skipped for a building (`+0x30` bit 12). Engine: `orders::group_targets`, `legup::PushOut`, `Scene::no_room`.

---

## 4. Viewer & `keyset1` Controls ([engine/src/main.rs](../engine/src/main.rs#L315-L440))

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
| 0, 3, 7, 8 | inline | walk (order move action) to doorway `+0x94`; action 0x127 (change area); [PC through a low door: crouch 0xd, sneak 0x10; no area of the nine levels is low, so it never happens [data]]; walk to the far point (`+0x18` from side `+0x10`, else `+0x20`); 0x127 |
| 1, 2 (building) | `FUN_00469300` | walk to doorway, action 0x132, 0x127, walk to the inside point `+0x20` (type 2: action 0x26) going in, or the outside point `+0x18` coming out, 0x127 |
| 4/6 (top stop), 5 (bottom stop) | lift area `+0xf0`: 1 `FUN_0046a900`, 2 `FUN_00469770`, 3 `FUN_0046a000` | below |

AZ data **[data]**: every lift is a walk area of its own (the stair flight / ladder shaft, `area` = flat index); stop type 5 is at the bottom (inner point above the doorway), type 4 at the top. Stop `a` = outside (other layer), `c` = inside the shaft.

- **Stairs (type 1)**: the move action 6 → **7** (stairs walk, 12 frames, 5 px/tick), ready soldiers walk with 151. Run 10 → 0x126 on the stair side: the stairs walk 7 stepped **twice per tick** (`0x466b75`) [bin].
- **Inside the shaft [bin]**: `0x57dcf0` (up) / `0x57dd90` (down), called from `0x468fa8`, `0x469190`, `0x469188`, choose the move by lift type: stairs 7 / run 0x126; ladder 35, 38 / run 0x128, 0x129; wall 20, 21 / run 0x12a, 0x12b. The run actions step the climb anim twice per tick (`0x466451`, `0x4663b9`, `0x466773`, `0x4666db`). The climb parts of the door crossings are always single. Engine: `climb::shaft_anim`.
- **Ladder (type 2) / climbing wall (type 3)**, anim ids ladder (wall):
  - bottom stop, from the ground: walk to doorway (stopping short by the mount anim's length), **34 (19)** mount, 0x127, **35 (20)** climb up into the shaft;
  - bottom stop, from the shaft: **38 (21)** climb down to the doorway, **39 (23)** step off, 0x127, walk out;
  - top stop, from the top: walk, 0x32 turn, 0xd crouch (PCs), **37 (24)** mount, 0x127, **38 (21)** climb down;
  - top stop, from the shaft: **35 (20)** climb up to the doorway (distance 45 / 60), **36 (22)** get off, 0x12 stand up (PCs), 0x127, walk out.
  - Climb anims play in frame mode 0 (frame durations count; the 1 or 2 pushed before the speed is the move mode, `0x4663af`): 12 frames of 3 px, 2 ticks each [data] = 1.5 px/tick, 3 when running in the shaft **[bin]**. With `+0xa2c` set, soldiers mount and dismount with 227, 229, 230 and 232, still climbing with 35 / 38 **[bin]**. See [weapon stance](animation.md#soldier-weapon-ready-stance-bin).
- **Jumps (`FUN_0049dbc0`)**: take-off = actor projected on the near jump line, heights interpolated; world point = `(x, y + h, h)`, screen y = world y − z. Threshold 60 (100 in state 0x10).
  - `kind` 0, Δh ≥ 60 (up): 25 take-off (faces the target, `FUN_005fcc50(1.0)`), 26 flight to 60 below the landing point, 27 pull up, 0x12.
  - `kind` 0, Δh ≤ −60 (down): 28 hang, 29 fall, 30 land.
  - otherwise (hop): 31, 32 along trajectory points (`FUN_004b6170`), 33; with melee opponents (`+0x268` = count of the opponent list `+0x264`, `0x49e395`; tested first): 0x61, 0x63, 0x62 = **97, 99, 98**; from Little John's hands (posture 0x10) the take-off is 0x84 = 132 (`0x49e547`, see [actions](actions.md)) [bin]. A big jump (up or down) with opponents first ends every melee (`0x49ddbb` → `0x47ca50`). Engine: `climb::anims::HOP_MELEE`, `climb::prepare(.., melee)` (`Ai::has_opponents`).
  - Flight (PC dispatcher case 3, 0x496914): speed 15 (26), 20 (29), 8 (32, 0x63) px/tick (`0x6774e4`, `0x6774a0`, `0x677690`), constant 3-D velocity for `max(1, round(L·(1/speed) − 1))` ticks, anim in mode 8; at the end the actor is snapped to the target and its area recomputed (`FUN_0057d800`).

Engine: `nav` keeps lift type per area (`NavArea::lift`), stop type (`Link::stop`) and jump heights; `climb::prepare` (called by `Scene::step` before each `Mover::step`) turns a reached link point into phases (walk / play / fly / switch area), `climb::step` runs them. In a shaft the mover walks with 7 or climbs with 35/38 (20/21) facing up the shaft. The hop's trajectory points (`FUN_004b6170`, from `0x49e390`): `FUN_004b4260(Δ, 0.5, 0.7, 0, 0)` gives the velocity
`Δ / 6 + (0, 0, 0.7 · 16.02)` (`[0x6787ec]`, `[0x6775d8] = 0.5`, two steps); each point is the last plus twice the
velocity, whose z then loses `11.214` (`[0x6787fc]`), up to 50 points, the target last. So the points at 1/3 and 2/3
are `22.43` px above the line, whatever its length, and the third lands on the target **[bin]**. Engine:
`climb::HOP_RISE`, a lift rising over the first third and falling over the last. Building doors hide the hero while he is inside (`Sprite::hidden`), as `0x491b94` does.
- **Turn, crouch and stand up around a climb or jump [bin]**: heroes turn (0x32, `0x4657fc`) and crouch (0xd) before a mount from
  the top and stand up (0x12) after a get-off or pull-up: ladder `0x4698c0`, `0x469ac4..0x469b09`; wall `0x46a122`,
  `0x46a45f..0x46a49c`; jumps `0x49de4e`, `0x49e048..0x49e08e`, `0x49e122`, `0x49e24f..0x49e295`, `0x49e4a5`, `0x49e63b..0x49e680`.
  Who was sneaking stays crouched and sneaks on (0x10, `0x46513e`). NPCs do none of it. Engine: `Phase::Turn`, `climb::prepare`.
- **Downed on a ladder or wall [bin]**: death (`0x4748f0`), knock-out (`0x474ad0`) in posture 4 or 5 issue action 0x12c
  (`FUN_004752d0`; `0x477334..0x47759c`): he drops 10 px a tick in anim 44 to the bottom stop's `+0x18` and lies there. If
  he is still mounting he finishes the mount first. Engine: `climb::fall_off`.
- **0x132 [bin]** (`0x4965cb`, PCs only, built by `FUN_00469300` both ways): an outline, no motion. `0x485940(0, 2, 1, t)`
  runs for `20 t` ticks (`+0x480` of `+0x484`), t = 0.03 × the distance doorway–point (`0x6777c8`), and the walk goes on
  at once; each tick (`0x47a8a0`) `+0x488` falls from 100 to 40. `FUN_004913f0` (all PCs, after the sprites, `0x4d12b5`)
  blits the outline of his frame (`0x5bb850`: 2 px left and right of each run, in the outline colour `+0x94`) at that
  opacity (`0x5eaa40` blends, `0x5eae6b`). The hero himself is not drawn in a building area (`0x491b94`).
  A carried body gets the same fade in its own colour (`0x4965dd..0x4965f4`), painted in its
  place among the sprites. Engine: `ClimbState::glow`, `highlight::Highlights::outline` → [rendering](rendering.md). **0x26** is the climb-down (38) to the inside point. **0x127** (`0x466bf9`
  → `0x46d5f0`) switches layer and area at once; **0x124** waits for the path planner.

**Interrupted crossings**
- A crossing is never broken off: its elements are class 0, and the knock-out or death order queues behind them **[bin]**. Engine: a hero or NPC felled mid-crossing finishes it (`Scene::step`), then plays the fall kept in `ClimbState::fall`. A plain blow also waits for the end.
- A new move order during a crossing is planned from the landing point (`Mover::plan_from` → `Transit::end()`), not from the side being left; `Mover::follow` stores it with `next = 0`, and `climb::step` picks it up on landing from the first point past the landing point (or a link point right there, crossed next). `Mover::stop` during a re-ordered crossing stops on the landing point.

### Climb get-off / mount positions
- `FUN_0046a000` (wall, lift type 3) stops the climb **60** px below the top doorway (`0x46a4fa`) and `FUN_00469770` (ladder, type 2) **45** px (`0x469a49`) [bin]; the get-off anim then starts there.
- `.rhs` group `unk` is the key frame: 22/27 frames 0–3 are drawn with the hero 60 px below the ledge, from frame 4 at the ledge (bank frame dims are continuous only that way); 24 is the reverse (key 5) [obs]. `Phase::Play { from, to }` keeps the mover at `from` until the key frame, then puts him at `to`: 22 the doorway `+0x94` (`0x4659a9`), 24 the inside point `+0x20` (`0x465b06`) **[bin]**; the area/layer switch comes when 24 ends [bin], but with the key frame of 22 [eng, for the visible climber: see rendering.md].
- Engine: wall climbers stop at `WALL_TOP_REACH` below the door (`top_reached`), play 22 from there to the door; top mount plays 24 (ladder: 37) from the door to the inside point (16–48 px below, [data]). Climbs past a stop keep their position (no snap back to the stop point). Type-6 top stops (Lincoln 2, Leicester 2, York) use anims 0xff / 0x100, a vault over the parapet (orders `0x46a3bf`, `0x46a260`; `0x46680b`, `0x4669bc`) [bin]. Will and Stuteley have them. Robin does not: `FUN_005b86b0` logs the missing anim and returns 4 (`0x5b87d3..0x5b882c`), which would leave him stuck, so the engine plays 22 / 24 for him [eng, on purpose].
- **Ladder get-off**: `FUN_00469770(door, 1, 0)` queues element 0x23 (35) aimed at the doorway `+0x94` with stop distance `+4` = 45.0 and `+0x2a` = 0, then element 0x24 (36) aimed at `+0x94`, [0x12 stand-up for PCs], 0x127, walk 6 to `+0x18`, 0x127 [bin]. From the ground (`(0, 1)`): walk 6 to `+0x94` stopping `FUN_005bddb0(0x22)` short (= group `+0x10`, Σ frame `extra` of anim 34 = 0), 34, 0x127, 35 to `+0x20`, 0x127; from the top (`(1, 1)`): walk stopping |Σ37 + Σ13| short, 0x32 turn, [13], 37, 0x127, 38 to `+0x20` [bin]. 36's own motion is its frame `extra`: 0 on every frame but 10 on the last [data]. Robin's 36 frames are exactly 22's frames 4..8 (the half 22 draws at the ledge) and its last frame matches the standing frame at the doorway (Tuck: bottom 159 vs 158) [data], so the engine climbs to `LADDER_TOP_REACH` below the doorway (`top_reached`, now for kind 2 too) and draws 36 at the doorway from its first frame, the layer switch applied with it [eng, for the visible climber]. The frame top then rises 14–20 px at the handover (a pull-up) where the old placement (climb to the door, 36 there) dropped it 23–31 px [data, Derby ladder, Tuck]. The executors confirm it: 36 sets the actor on the doorway on its first tick (`0x46655a`), 37 on the inside point at its end (`0x466633`) [bin].
- Hidden at the ledge: fixed, see `notes/rendering.md` "Climbers and the ledge masks".

**Leg-up jumps (`crate::actions::legup`)** [bin]: from Little John's hands (posture 0x10) `FUN_0049dbc0` uses the threshold 100: Δh ≥ 100 → 131 (take-off from the hands, the rider's height + 40 at its key frame, `0x6774c8`), 26, 27; otherwise 132, 32, 33. Engine: `ClimbState::from_hands` (set by `legup`, saved) makes `climb::prepare` play 131 / 132 with a `Play` from the feet to 40 px up (key frame) and fly from there (`0x496dd5` lifts z by 40, and screen y = y − z) **[bin]**; drops are never taken from the hands. Leg-up ledges in the data: Croisement02 link 0 (54 up), Nottingham jump 7 (129 up, see §1 above), and other ledges in Nottingham and Derby [data].

Nothing open here. Door costs: §1, cross-area search.

**Click floor = top-down layer scan** **[bin]**: the mouse pick `FUN_004debf0` calls `FUN_004e9760` (or `FUN_004e9920`), which walks the layers from the top (`level+0x3e9c − 1` down to 0) and keeps the first layer whose sector (`FUN_004e8fc0`) lies under the point; the selected hero's layer is not consulted. The engine had preferred the hero's own layer, and since the Sherwood ground area runs under every treehouse, a click on a deck sent a ground hero underneath it. `Scene::order_move` now uses `NavMesh::resolve(p, None, ..)` (highest layer).
