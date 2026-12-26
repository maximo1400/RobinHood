# World objects

Tags: **[obs]** / **[bin]** observed in Game.exe or game files, **[data]** counted in the game files, **[eng]** engine choice.

---

## 1. Scrolls (`SKRO`)

- **Count**: 242 across 39 missions (219 in missions with a `.scb` script, 23 in `Sherwood.rhm`, whose `sherwood.scb` has `IsTaken` handlers for all 23 — review r8) **[obs]**.
- **Sprite**: `DATA/Characters/BONUS_parchment.rhs`, object 0 (`"BONUS Parchemin"`), `anchor = (150, 150)` **[obs]**.
  Contains 80 groups = 5 animations × 16 facing directions: `anim_id` 190..=194 (`0xbe..0xc2`; 193 and 194 share frames starting at bank frame 58889) **[obs]**.
  All 242 `SKRO` records have `action = 190` and `dir = 0` **[obs]**.
- **Floating placement**: the `SKRO` `(x, y)` is the ground point, and the parchment is drawn with the `.rhs` character anchor and each frame's own offset; do not lower it to the ground. For example, frame 58841 is 16×20 with offset `(142, 136)`, so its top-left is `(SKRO.x - 8, SKRO.y - 14)` with anchor `(150, 150)` **[obs]**.
- **Text ids**: `SKRO` records do **not** store a text id directly **[obs]**.
  Instead, 235/242 records carry a script class name (`<name>_<8-hex-id>`), and in the `.scb` file
  (`IsTaken` handler), 145 classes pass a `.red` hint index to `DisplayPopupText` (#202) or
  `RecordDisplayPopupText` (#203) (162 call sites across 39 missions), and 2 call `PlayDialog` (#209) **[obs]**.
  `engine/src/world/scrolls.rs` (`extract_all_scroll_scripts`) scans `IsTaken` quads in `rhvm::Script`
  to extract `text_ids` and `consumable` (`ReturnV` non-zero vs 0).
  `Scene::show_scroll_text` displays the text via `TextSystem::set_mission` + `Popups::push` + `TextSystem::resolve_popup_entry`.
- **Hint interaction**: scrolls are tutorial hints. Clicking a visible scroll picks the parchment by its
  current rendered frame bounds (with a small tolerance), not by the ground point; overlapping sprites
  resolve to the front-most one. With a hero selected, the context click orders that hero to walk to the
  scroll's ground point. `Scene::order_collect_scroll` and the pending walk collect it within
  `SCROLL_PICKUP_REACH = 48.0` ground px; on arrival, `ScrollEvent::Collected` runs the scroll class's
  `IsTaken(hero)` handler, whose popup text is displayed through the regular UI popup flow.
  The handler's non-zero return hides a consumable scroll; zero leaves it available to read again.
  Pickup is click-only (`0x4b26a0`: element 0x15 walk, then 0x54 take) **[bin]**: standing on a scroll never
  opens it, and the camera plays no part. Every hero keeps its own order (`ScrollSystem::pending` /
  `TargetSystem::pending` hold one `(hero, …)` entry per hero, save v40): before, one global slot meant a second
  hero's order silently dropped the first, leaving that hero standing on the scroll unread (EmbTut playtest).
  The sprite remains at its original floating height throughout.
- **Status and look** **[bin]**: 0 hidden, 1 to be read, 2 taken, 3 read; drawn in 1 and 3 only (`0x4ba7e0`). It starts at 1 if
  `SKRO.flag` is set (`0x4ba104`), else 0. Animation 190 = red ribbon, 191 = blue (`b16f`, `0x4ba42e`), 192 = untied: status 3,
  set before `IsTaken` runs (`0x4ba4e6`); a non-zero result then makes it 2. A scroll untied once stays untied (`0x4ba7a7`).
- **Script natives involved** (for `script/host.rs` & `script/runtime.rs` wiring):
  - `#192 GetSelfObject`, `#193 GetScrollStatus`, `#194 SetScrollStatus` (`0..=3`)
  - `#202 DisplayPopupText`, `#203 RecordDisplayPopupText`, `#209 PlayDialog`
  - `#233 AttachScrollToNPC` (`FUN_005785f0`: the NPC carries the scroll; dropped where it goes down, see `ScriptRuntime::drop_carried_scrolls`)
  - VM handler `IsTaken(hero)` (called on pickup; return value controls whether the scroll stays or disappears)

---

## 2. Carts (`TING`)

- **Count**: 10 across 39 missions (one cart in each of `Emb01`, `Emb03`, `Emb04`, `Emb05`, `Emb06`, `Emb09`, `EmbTut`, `Tac17`, `Tac18`, `Tac19`) **[obs]**.
- **Format (`TING` v3)**: Each entry holds a nested `FLIM` v2 (`elements`, 1 entry `chariot0N_cart` in `chariot0N.rhs` under `DATA/Animations/<mode>/`), a nested `WOAW` v3 (no leading `areas[]`, `n = 0` in all 10 shipped files), `poly` footprint, `pos`, `pos_a` / `pos_b` (both `None` in all 10 files), `path` (RAIL index), `path_start` (`0` in all 10 files), `u` (`3`), `sight_area` (`-1`) **[obs]**.
- **Sprite placement & animation**: `element.(x, y)` equals `-anchor` (up to 2 px, e.g. `(-70, -152)` for `anchor=(70, 150)`), so drawing at `cart.pos + element.(x, y) + frame.(x, y)` (element anchoring relative to the moving cart position) places the cart's axle/ground point at `cart.pos` **[obs]**.
  Each `chariot0N_cart` object has 1 group of 15 wheel-rolling frames (the art is pre-oriented to its road) **[obs]**.
- **`RAIL` movement**: Cart `RAIL` paths use binary opcode `0x81 <f32>` (speed in px/tick: `5.0` in `Emb01`/`Emb04`/`Tac18`, `6.0` in the other 7 missions; `0.0` at the final exit waypoint takes the cart off the map, `0x4ac421`, `0x4ac468`) and `0x82 <f32 v> <u16 wp>` (`8.0`, `1` or `2`): speed up evenly to `v` by waypoint `wp`, `a = (v² - v0²) / 2d` (`0x4ac485`, applied at `0x4ab720`) **[bin]**. Carts make no sound (`+0x200` is only cleared, `0x4ab28d`).
  `Cart::step` follows the `RAIL` polyline at the `0x81` speed, computes `facing` (`0..15`) via `dir_from_vector`, animates wheels while moving, holds frame 0 when stopped, and translates both `base_poly` and nested `WOAW` `SightObstacle`s by `delta = pos - initial_pos`. The wheels turn one frame step per moving tick (`0x4abe1e`) **[bin]**.
- **Script orders** **[bin]**: cart order handler `0x4af210` (vtable `0x6785c4`) switches on order type: 0x9c
  Start (`+0xa8 = 0`), 0x9d Stop (`+0xa8 = 1`), 0x9e Activate / 0x9f Deactivate (`0x4af1d0(1/0)`: `+0x12`, the
  visible flag, on the cart and every element of its `+0xb0` list). The cart tick `0x4ab600` runs only while
  `+0x12 != 0 && +0xa8 == 0`, so a deactivated cart is hidden **and** frozen. The loader sets `+0xa8 = 1` only
  when `pos_a` is present (`+0x1f1`; never in shipped data), so carts start rolling. Engine: `Cart::active`
  (Start/Stop) and `removed` (Deactivate/Activate); hidden carts are skipped by `cart_at`. EmbTut: the horses
  are deactivated at tick 0 and reappear driving away at tick 174 while the BOOM `chariot05` b1–b4 crash.
- **Hero hiding / riding**: `CartSystem` exposes `cart_at`, `board_cart`, and `disembark_cart` (hiding the rider's sprite and moving their feet with `cart.pos`). Note: shipped `TING` records have `pos_a = None`, `pos_b = None`, and `chariot0N_cart` has no mount/hide animation groups **[obs]**.
- **Script natives involved**:
  - `#3 GetActor` (carts follow `SKRO` in the actor list), `#84 IsActorCart` (`type & 3 == 2`)
  - `#67 RecordStartMobileElement`, `#68 RecordStopMobileElement`, `#72 RecordActiveMobileElement`, `#73 RecordDeactivateMobileElement` (sequence-recording natives: the VM builds the sequence, the host returns 1; not stubs)

---

## 3. Hiding spots (`HIRN/BUSH`) and archery paths (`HIRN/NLIP`)

- **Counts**: 5,498 `BUSH` spots (`area 0..149`) and 39 `NLIP` archery paths (3..43 points each, `shoot` in `{0, 1}`) across 39 missions **[obs]**.
- **F1 overlay (`render.rs`)**:
  - `BUSH`: green squares (`RGB(40, 200, 80)`)
  - `NLIP`: amber polygons (`RGB(255, 180, 40)`), orange path segments (`RGB(255, 130, 0)`), bright yellow dots (`RGB(255, 255, 100)`) on `shoot == true` points
  - `SKRO` (uncollected/visible): pale yellow dots (`RGB(255, 255, 160)`)
  - `TING`: brown footprint + centre (`RGB(180, 110, 50)`)
- **Queries (`Scene` / `BushSystem`)**:
  - `Scene::bush_at(p)`, `Scene::bush_at_layer(p, layer)`, `Scene::is_in_bush(p, layer)` — checks ground distance `dx.hypot(dy / ISO_Y) <= BUSH_RADIUS` (`28.0` px **[eng]**: only the engine's own crouch-dive uses it, `notes/actions.md` §8b) so AI (`crate::ai`) can treat heroes inside bushes as hidden.
  - `Scene::archery_at(p)` — `point_in_poly` against `ArcheryPath::poly`; `BushSystem::shooting_points()` iterates all `(path_idx, &ArcheryPoint)` with `shoot == true`.

---

## 4. Gates and background patches (`TUPO` / `POUF`)

- **Counts**: 80 `TUPO` patches across 9 `.rhp` levels + 349 `POUF` patches across 39 `.rhm` missions = 429 total **[obs]**.
- **Index mapping (verified across all 9 levels and 39 missions)**:
  - `cells_on` / `cells_off`: `(layer, mask_index_within_layer)` pairs into `Level::masks` (`FACE` occlusion masks). Verified `< layer_face_count` for 100% of entries **[obs]**.
  - **Semantics [bin]**: despite the names, the *first* lists (`cells_on`, `obs_on`) are enabled while the patch is **inactive** and the second (`cells_off`, `obs_off`) while it is **active** (`FUN_0054fe50(on)`: first = `!on`, second = `on`; loader `FUN_0054eea0`: first 1, second 0). See notes/rendering.md *Cutaway patches*.
  - `obs_on` / `obs_off`: indices into `Level::obstacles` (`WOAW` sight obstacles). Verified `< obstacles.len()` for 100% of entries **[obs]**.
  - `doors`: flat indices into `Level::buildings` `FARM` doors (`GetGate(i)`), matching `NavMesh::door_links` **[obs]**.
- **Visual & initial state**:
  - **Every patch starts inactive**: the constructor clears `[patch+0]` (`0x54ec14`) **[C, bin]**.
  - `flags[0]` is a repeatable flag, not an initial state: the loader reads it into `[patch+1]` and inverts it (`0x54f011..0x54f027`: `test al, al; sete al`), so `[patch+1]` is a one-shot guard **[C, bin]**. `ActivatePatch` (`0x570e30 -> 0x550150`): inactive → active (`0x5501d1`); active and repeatable (`flags[0] != 0`: only `derby TUPO[6]` and `lincoln TUPO[9]`) → toggled off (`0x550174..0x5501cf`); active one-shot → ignored (`0x550179: jne 0x550218`). `DeactivatePatch` (`0x570e50 -> 0x550220`) always sets `[patch+0] = 0` (`0x550240`) **[C, bin]**. Engine: `PatchState::repeatable`, `PatchSystem::activate_patch` / `Scene::activate_patch`, script `World::patch_repeatable`.
  - `0x94` / `0x95` / `0x96` passed to `FUN_005b76e0` in `0x5500ab`, `0x550117`, `0x550194`, `0x5501dd`, `0x550261` are **`SetAnimation` ids** (the 148 / 149 groups below), not sound effects; the script host no longer emits them as `SoundEvent::Effect` **[C, bin]**.
  - Multi-group patches (`.rhs` object has `>= 2` groups, e.g. `Pont_levis`, `Patch05`, `Patch09`, `piege01e`): inactive draws group 148; `ActivatePatch` plays 149 once (`+0xb` set, `0x550150`); when it ends (`FUN_004aa2f0`: `FUN_005b7f60(0xd) == 3`) `FUN_00550070` finishes opening: group 150 if `a2`, else the element is hidden (`+0x12 = 0`). Patches with `flags[1]` (`patch+7`) first paint 149's last frame into the backdrop (`FUN_0054fc40(1)`; wiped by `FUN_0054fc40(0)` → `FUN_004a9df0` on deactivation) **[bin]**. Data: every `[1, 1, 0]` patch has `flags[1] = 1` (drawbridges, gates, holes, hidden archers, hiding places, log/rock shadows) except one Tac19 `hiding Pc`; the `[1, 1, 1]` traps / `mecanisme` / `herse` have `flags[1] = 0` except two `piege0?g`. Engine: `PatchState::{anim_flags, bakes, opening}`, `PatchSystem::step` (from `WorldObjects::step`), `PatchSystem::is_baked` / `baked_sprites`: a baked patch keeps 149's last frame and `render.rs` draws it before every sorted sprite (under characters, like the backdrop); otherwise 150 (looped **[bin]**: `FUN_004aa2f0` ticks the element with mode 0 = loop once `+0xb` is clear, `0x4aa314` → `FUN_005b7f60` → `FUN_005b7820`; mode `0xd` only while 149 opens, `0x4aa310`) or hidden. **WP-7 [bin]:** `0x550150` with `a1` (`patch+9`) only shows 149 and sets `+0xb`, then returns: `patch+0` (`IsPatchActive`), the door lock swap (`FUN_0054fe10`) and the FACE / WOAW / sector lists (`FUN_0054fe50`) change in `FUN_00550070`, i.e. when 149 ends. Without `a1` the element is hidden and `FUN_00550070` runs at once. A call while `+0xb` is set first completes the pending activation (`0x550158..0x55016b`: hide, `FUN_00550070(0)`). Active + repeatable: wipe the bake, then with `a1` 149 plays **backwards** (`FUN_005bd5b0(1)`, element tick mode `0xd`) and `FUN_00550070` switches it off at the end; no shipped patch is both repeatable and `a1` (the two repeatable ones are `[1, 0, 0]` `pixel_vert`s), so the engine just shows 148 meanwhile **[eng]**. `DeactivatePatch` (`0x550220`): if active, wipe the bake and swap doors back unless `+0xb`; then `patch+0 = 0`, `+0xb = 0`, group 148 or hidden, `FUN_0054fe50(0, 1)`. `patch+6` is always 1 (constructor `0x54ec22`, no other writer). Engine: `PatchSystem::{activate_patch, deactivate_patch, finish_patch, step}`; script mirror `World::patch_animates` keeps `IsPatchActive` unchanged until the scene finishes.
  - **`patch+0xc` (`SetPatchFlagC` #254, `FUN_0057ba50`) [bin]:** cleared by the constructor, written only by #254 (H04 patch 0 on at start / off at 1148; S02 patch 5 on), saved by the serializer `FUN_0054f870` (version ≥ 0x13). Its one reader is the cursor over the patch's zone: set, the pointer shows the barred door 0x10f (`0x4cc3d3`, `0x4cc970`). Engine: `Scene::patch_at` and the door cursor.
  - Single-group patches (anim flags `[1, 0, 0]`, e.g. `Lincoln - Patch01/03`, `pixel_vert`): **shown when inactive, hidden when active** (`0x550150`: `+9 == 0` → element `+0x12 = 0`). They are the closed wall of a cutaway, removed by `ActivatePatch` **[bin]**.
  - **Walking holes** **[bin]**: a patch with `frames != 0` owns bit pair `n = (frames - 1) / 2` of its walk area's state word (starts
    `0x55555555`, `0x556473`; toggled by `0x5559b0`): the even bit is set while it is off, the odd one while it is on. A `STAT` hole
    or edge with mask `id` counts while `(state & id) == id` (`0x555a10`). So fallen rocks, logs and traps block the forest road,
    and Nottingham (patch 9 / 10, H07 / H02) and York (9, H10) open or close passages. At the end of an activation everybody standing
    in a hole that closes is killed: 1000 health, 1000 KO (`0x4d2a53..0x4d2a9e`); not on `DeactivatePatch` or loading. Engine:
    `NavMesh::switch_hole`, `Scene::crush_in_closed_holes`.
  - **Set off by its door** **[bin]**: with the byte at `+4` set, whoever passes one of its doors activates it (`0x54f64c`, `0x46d6fa..0x46d708`):
    the Nottingham prison doors (patches 1 and 6), Leicester 14, Lincoln 2. Engine: `PatchSystem::patch_of_door`.
  - **Set off by a step** **[bin]**: a PC stepping into the 0x184 polygon activates it (`0x46cd2b..0x46cda4`, lines built at `0x4e9b0a..0x4e9b71`).
    Only mission patches have one, 10 px triangles, and all but one place lie on ground nobody can walk on: at (1158, 234) a hero sets off
    the second trap of Croisement01 (`piege02`: Emb04, Emb08, Tac01, Tac04, Tac18) **[data]**. Engine: `PatchSystem::stepped_on`.
- **Engine API (`Scene` / `world::PatchSystem` / `NavMesh`)**:
  - `Scene::set_patch_active(patch_idx, active, tick)` / `Scene::is_patch_active(patch_idx)` — updates sprite state, `mask_enabled` (used in `render.rs`), `obstacle_enabled` (`Scene::active_sight_obstacles`), and `NavMesh::set_door_enabled` (changes `NavMesh::find_path` reachability).
  - `Scene::set_patch_anim_active(patch_idx, active)` / `Scene::set_patch_flag_c(patch_idx, value)`
  - `Scene::set_gate_open(gate_idx, open)` / `Scene::is_gate_open(gate_idx)` — toggles a `FARM` door directly in `NavMesh`.
- **Script native ids wired in `script/host.rs` / `script/runtime.rs`**:
  - Patches: `#5 GetPatch`, `#12 GetPatchIndex`, `#144 IsPatchActive` (`patch+0`: false while 149 opens), `#145 ActivatePatch`, `#146 DeactivatePatch`, `#244 SetPatchAnimationActive`, `#254 SetPatchFlagC` (barred cursor, see above), `#263 LinkTargetToPatch`
  - Gates / doors: `#4 GetGate`, `#11 GetGateIndex`, `#182..#185 GetGateFlag8c/8f/8e/8d`, `#186..#189 SetGateFlag8c/8f/8e/8d`, `#191 SetDoorActivation`.
  - **`FARM` door flags (`FUN_0051b2a0` `0x51b2c8..0x51b370`, traversal `0x51abe0..0x51ae09`, patch swap `FUN_0051b660` via `0x54fe3d`) [obs]**:
    - 9 bytes after `kind`: `active` (`+0x08`), `flags` (`+0x8c` PC lock, `+0x8f` lockpickable by skill `0x1c`, `+0x8d` soldier lock, `+0x8e` civilian lock), and alternate flags (`+0x90`, `+0x93`, `+0x91`, `+0x92`) swapped with `+0x8c..+0x8f` when an owning patch toggles.
    - Clearing `+0x8c`/`+0x8d`/`+0x8e` via `#186/#188/#189` also sets `door+0x08 = 1` (`0x579850..0x5798b6`).
    - `NavMesh::is_door_open_for_pc(link_idx)` checks `enabled && door_active && !door_flags[0]`; `NavMesh::is_door_lockpickable(link_idx)` checks `door_flags[0] && door_flags[3]`.
    - **Who may pass (`0x51abe0`, vtable `0x6790a4` slot 0) [bin]**: nobody when `+0x08 == 0`. PC: `+0x8c` clear, or
      skill 0x1c and `+0x8f` set. Soldier: `+0x8d` clear. Civilian: `+0x8e` clear. Riders never enter buildings or
      type-2 doors, civilians never type 2. Lift stops ignore the locks: riders never, civilians only stairs, walls need
      PC skill 0x15. Asked by the planners (`0x4f9a80`, `0x4fa080`) and again at every crossing for every actor
      (`0x467a50` case 0x13; refusal = error 5, he stops). Engine: `nav::DoorUser`, `NavMesh::is_link_open`,
      `climb::prepare`.
    - **[data]** The locks differ per kind in H01 1–7, 10, 20, 22, 28; H02 57–59, 76, 83; H03 3, 4, 15, 21–23, 29; H05
      (many), H07, H09, H10 15, 17, 20; H12, S01, S02 25, 26; S04 7, 24; S05, Str01, Str02 16, 17, 24, 26; Str03 52–57;
      Emb07 0. Only in the Lincoln levels does it change which rails are in reach at mission start: H05 guards gain
      several; one H01 Soldier B loses alert rail 23 behind gate 1 (heroes' passage).
    - **Lock picking [bin]**: the path builders (`0x582640`, `0x583630`) put a turn to the door (element 0x1a) and
      element 10 before the crossing. `0x494920` plays animation 239 once (271 for type-2 doors: none is pickable); its
      end (`0x496510` case 0x2f) clears all four flags `+0x8c..+0x8f`, so the door is open to **everybody** for good. No noise.
      Stopping or a new order before the end leaves it locked. Skill 0x1c: Friar Tuck, Stuteley, MerryManB.
      Pickable doors: H01 / H05 / Str01 8; H02 59, 76; H04 / S02 55; H10 15, 17, 20; H12 26, 30, 58, 83, 84, 88, 93;
      S01 9, 10, 13, 15, 24; S04 7. Engine: `climb::Pick`, `climb::step_pick`, saved since **v27**.

---

## 5. `BOOM` Targets (`world/targets.rs`, `RHElementTarget`)

- **Count**: 478 across 39 missions **[obs]**.
- **`target_flags` (`[target+0x168]`, loader `FUN_004bb820` at `0x4bb903`, interaction priority `0x4baf50..0x4bafea`, dispatch `RHElementTarget::HandleEvent` `0x4bc1d0..0x4bc374` & `0x4bae60`) [obs]**:
  - `0x0001`: shootable arrow target (hay bales, bullseyes, H07 `Target_concours_01..03`) → `ActivatedByArrow`
  - `0x0002`: lever / drawbridge / portcullis mechanism (action `0x70`) → all 23 shipped `.scb` scripts implement `ActivatedBySword`
  - `0x0004`: handle / search target (action `0x6f`) → shipped `.scb` scripts implement `ActivatedByHand`
  - `0x0008`: named-hero handle (PC `vfunc +0xf8` = `0x48f9e0`, profile `+0x35`: every hero but the merry men; action `0x71`, cursor `0x67`). No shipped level uses it [bin, data]
  - `0x0010`: kick / push rock or log (checks PC skill `0x09` — Little John / MerryManC; action `0x6e`) → all 31 shipped `.scb` scripts implement `ActivatedByLever`
  - `0x0020`: stone (`ActivatedByStone`), `0x0040`: apple (`ActivatedByApple`), `0x0080`: heal (`ActivatedByHeal`), `0x0100`: skill `0x17` (Robin / Marian; action `0x55`), `0x0200`: listenable (`0x4bc3d0`, `ActivatedByListenable`), `0x0400`: take target (action `0x74`, toggled from `0x0004` via `xor 0x404` by `#247 TransformHandleTargetToTakeTarget`, `0x57b450..0x57b4cb`).
  - **Pick test (R43) [bin]**: the target cursor test `0x4bb240` needs `[target+0x12]` (active), at most one
    selected PC (`[level+0x4a00] <= 1`), the armed mode's flag (`FUN_004baeb0` / `FUN_004baf00`) in
    `[target+0x168]`, then `FUN_005b9e30(p, [target+0x54], 0)`: `p` inside the drawn frame **and** the pixel
    there neither the transparent key (`0x7c0` 565 / `0x3e0` 555) nor the shadow colour (`FUN_004d2340(0xf)`,
    accepted only with the third argument). Pixel-exact, no margin, no `BOOM` polygon. Shootable targets are
    all sprites: Debut / forest `Bow Target` 36×40 (945 drawn pixels), H01 `Cible00..03` ~17×17 [obs]; the
    `BOOM` polygons of the 478 targets are degenerate 2-point lines except 46 on flag `0x0` / `0x10` rocks and
    logs [obs]. Engine: `TargetSystem::target_at` tests the bank pixel (`sprite_opaque_at`); without a bank the
    old frame rectangle + `PICK_TOLERANCE` / polygon stands in **[eng]**. The zoomed-out pick aid
    (`game::near_pick`, zoom < 1 only) still selects a target near the cursor; it changes only *which*
    target the click names, never the range (`Scene::can_shoot_target`) nor the arrow, which flies to the
    target point and hits it within 15 px (`FUN_004b8000`, see [actions](actions.md)).
    for targets the aid measures to the drawn frame's edge and skips blank ≤ 2×2 frames (used
    mechanisms frozen on anim 160); the hover cursors per flag are in `notes/hud-menus.md` ("`BOOM` targets").
  - `TargetSystem` (`Scene::world.targets`) provides `target_at`, `is_shootable`, `interact_kind`, `order_walk_to_interact`, `step`, `on_arrow_hit_sprite`, `toggle_take_target`, and `drain_events` (consumed by `ScriptRuntime::targets_activated`).

---

## 6. `ZORG` Bonus Pickup Effects (`world/bonuses.rs`, `RHElementBonus`)

- **Verified in `Game.exe` (`0x4a7240`, `0x4a7380`, `0x4a7b30`, `0x49795b..0x497b15`, `0x49fbf0`) [obs]**:
  - `0..=7`: inventory items `1` (Arrows), `5` (Stones), `11` (Apples), `12` (Ale), `13` (LegOfLamb), `16` (Plants), `17` (Nets), `19` (WaspsNest).
  - `8` (`BONUS_MoneyBag`, subtype `0x16`): **throwable money pouch item `4`** (`0x4a7288`), NOT purse gold.
  - `9` (`BONUS_GoldBagsRansom`, subtype `0x17`): credits campaign purse gold (`FUN_00450b60(1, amount)`), where `0x4a7b30` maps `value 1..=5` → `100 / 500 / 1000 / 2500 / 5000` (other values literal).
  - `10` (`BONUS_FourLeavedClover`), `11` (`BONUS_Shield`), `12..=18` (`RELIC_*` → relic index `0..=6`).
  - `BonusSystem::drain_action_effects()` exposes a second queue independent of `drain_events()` (consumed by `ScriptRuntime::bonuses_taken`, which also credits `AddMoney` to `host.purse`).

### 6a. Who may take a bonus [bin]
- Bonus vfunc `+0x6c` = `FUN_004a78c0` ("can take"): a clover (subtype `0xe`) is refused when campaign counter 0 > 9 (cap **10**); then `FUN_004b2420`: a bonus without an inventory item (`FUN_004a7240` → 0: gold, clover, shield, relics) is always allowed; an item only when the hero has its slot (`FUN_0049d4f0`, profile slots `+0x48..`, item 13 falls back to 14) **and** room (`FUN_0049d5e0` max − vfunc `+0xe4` count > 0).
- Pickup (PC dispatcher `0x497982`, jump tables `0x49b0dc` / `0x49b0c0` on subtype − 7): the default case `0x497b0b` calls `FUN_0049fbf0(item, 1)`: the taker gets `min(room, amount)`; if amount > room the element **stays** with `amount − room`, else it is removed. Only the taker gets anything (the old engine party fallback was wrong).
- Engine: `Scene::can_collect_bonus` / `Scene::pick_up_bonus` (`actions/items.rs`); `order_collect_bonus` refuses heroes that cannot take it; arrivals of walk-to-collect orders go through `BonusSystem::take_arrivals` → `pick_up_bonus`; each hero keeps his own walk-to-collect order (`BonusSystem::pending`, one `(hero, bonus)` per hero, save v41), as each PC owns his walk and take elements (`0x4b26a0`) **[bin]**: one global order let a second hero's order drop the first; a partial take keeps the element (`BonusSystem::leave_rest`, the value is saved).
- **Bonus cursor (`0x4cc29f..0x4cc44f` → `RHElementBonus::vfunc+0x18` `0x4a7840` → `0x4b23c0` → `vfunc+0x1c` `0x4b29c0`) [bin]**:
  - `0x4a7851` returns false when no hero is selected (cursor falls through to ground); `0x4a785a` / `0x4b23de` also reject `[game+0x4a00] > 1` (multi-selection) and `0x4a7897` rejects subtype `0x12` (shield).
  - `0x4b2a4a` calls `vfunc+0x6c` (`FUN_004a78c0`, `can_collect_bonus`): when false, sets **`CUR 0x5c`** (greyed-out hand with red arrow, `hot = (17, 34)` — NOT `CUR 0x1d` blue X); when true, sets `CUR 0x5b` (`CUR_HAND`) for relics (`0x4b2d70` true) or `CUR 0xca..=0xce` (hand with digits 1..5, `0x4b2aa6..0x4b2b34`) for normal bonuses `0x0e..=0x19` with value `1..=5` (else `0x5b`).
  - Engine (`game.rs::context_cursor`): falls through when `selected` is empty (`0x4a7851`), shows `CursorKind::Interact` (`CUR 0x5b`) when `can_collect_bonus` is true and `CursorKind::InteractDisabled` (`CUR 0x5c`, `0x4b2a55`) when false **[bin]**; retains `selected.first()` for multi-selection to stay consistent with `main.rs` bonus click dispatch **[eng]**.
  - Engine: `BonusSystem::is_pickable` leaves the shields (coats of arms) out of `bonus_at` and `near_pick`, so the mouse never finds them (`0x4a7897`) **[bin]**; they are won by the goal they stand for, not picked up.

### 6b. Four-leaved clover (`BONUS_FourLeavedClover`, kind 10, subtype `0xe`) [bin]
- Pickup `0x497989`: `FUN_00450b60(0, value)` adds to campaign counter 0 (`campaign+0x94`; `FUN_00452030(0)` reads it), element removed. Refused at 10.
- Use: PC health-damage vfunc `+0xbc` (`0x49fa20`): when the blow ≥ current health, the hero is not already lucky (`+0x600` → `+0x16`, `FUN_0049f510`), is **named** (vfunc `+0xf8` → profile `+0x35`: Robin, RobinTown, LittleJohn, Tuck, Stuteley, Will, Marian; not the MerryMen) and clovers ≥ 1: set lucky, health 5 (`+0xd4`), KO 300 (`+0xdc`; `0x49b9c0` pins KO at 300 while lucky), clear the 3 QuickAction slots (`FUN_005492a0(3, self, 0..=2)` → `0x5460c0`, msg 3), slide portrait (`[esi+0x4ec]->0x5d73d0`) to reveal `BTTN 0x0a5` (clover revive button, `[portrait+0x5fc]`, `0x48fd19` / `0x5d8df4..0x5d8eb2`), `+0x44(3)`, clovers − 1 (`0x49fb6a`). While lucky, lethal damage is ignored. So the clover is not a revive: it turns a death into a KO that lasts until revived via `BTTN 0x0a5` (`0x5d8353`) or mission end.
- **HUD counter & "lucky" message/bark [bin]**:
  - `FUN_005105d0` (`0x51061b`) → `FUN_004c8140` (`0x4c8140..0x4c837a`) draws `Level.res TEXT 0xf443b[244]` (`"Money: £%i"`, counter 1) at `(0, 0)` and `Level.res TEXT 0xf443b[245]` (`"Clover: %i"`, counter 0) at `(0, 15)` via `0x5c8570` (`Titbits`/`Background`).
  - `0x6aab64` `"Oh! Quelle chance!"` is **not** a clover popup: it is NPC global bark #96 (`CV E18`, jump table `0x422990` at `0x420d5d`, case 96 = `0x4223c8`, civilian spotting coins). `0x49fa20` pushes no text popup; `Level.res` has no dedicated clover-save message string (only tutorial `TEXT 0xf42f2[14]` and `TEXT 0xf443b[245]`).
  - `FUN_004a05a0` (`0x4a05c8`: `vfunc+0x104(0x13, 0, 0xff)`) is the **sole** call site in `Game.exe` for PC bark `E19` (`0x13`, `X_PC_{RH,LJ,FT,LM,ST,WS}_E19_V00.wav`, populated exclusively for the 6 named heroes).
- Mission end: `FUN_004e3260` (`0x4e3333..0x4e3374`) → `FUN_004a05a0`: flag cleared, KO 0, PC bark `E19` (`0x13`), health 50 (`0x32`), stand up (`0x464630`) **[bin]**.
- Engine: `Scene::clover_saves` (hook in `on_hero_hit`), `BonusSystem::{clovers, lucky}` (mission save v10), `Campaign::clovers` (campaign text save `clovers = N`, carried into the mission by `main.rs`, absorbed by `GameFlow::absorb_script`), `Scene::restore_lucky_heroes` called via `GameFlow::finish_mission` at mission end (clearing script `e.ko` before `absorb_script`), HUD clover counter (`Hud::clovers` + `BTTN 0x0a5` + `TEXT 0xf443b[245]`) and lucky portrait badge (`HudHero::lucky`), plus non-blocking HUD toast (`game::clover_saved_message`) and PC bark `E19` (`PC_BARK_CLOVER_LUCKY`) in `main.rs`.
- **Clover button [bin]**: `RHWidgetPortrait` event handler `FUN_005d7ea0`: while the portrait is slid open (`+0xca7`, set by `0x5d73d0`), a click on `[portrait+0x5fc]` (`BTTN 0x0a5`) calls `FUN_004a05a0` (flag cleared, KO 0, bark `E19`, health 50, stand up `0x464630`) then `FUN_005d7530` (slide back). No distance check: the button is simply replaced while an enemy holds the hero — soldier `+0x348` ↔ PC `+0x5e8` (`0x447030` → setter `0x49fbb0`, set in the soldier AI `FUN_00424d50` at `0x42adaf`, cleared when it leaves state 5 at `0x434e7b`): then the portrait shows `[portrait+0x6c8]` (`BTTN 0xd1`, a soldier's helmet, `0x48fd29`), blinking when the mission is won meanwhile (`0x5d9160`), whose click centres the camera on the captor (`FUN_004c8120(pc+0x5e8)` → `FUN_004c7f60`) (`0x5d8dfa..0x5d8eb2`). If every living PC is held, the mission fails (`0x4c72bd..0x4c72eb` → `FUN_004e3260`). Engine: `Scene::lucky_captor` (guard in `MENACING_PC_IN_COMA` targeting the hero **[bin]**: `+0x5e8` is set on entering `(5, 0xd9)` and cleared by the state setter `0x434e20` whenever main state 5 is left (`0x434e68..0x434e7b`); 0xd9 is the only MENACING substate, so the hold lasts exactly as long as that substate), `Scene::clover_revive`, `UiAction::CloverRevive`. The clover (33×39) and the helmet (27×46) stand in the middle of the portrait (`0x5d9c30`); jingle 7 plays when the clover comes up (`0x5d9e28`).
- **Mission failure when no PC is free [bin]**: the level tick `FUN_004c6ef0` (skipped while `+0x4790`/`+0x4791`/`+0xd0` are set or with cheat `DAT_006c0695`) scans the PC list `+0x493c` and fails the mission (`FUN_0054b150(0,1)` + `FUN_004e3260`) unless some PC has `+0x4e8 != 0` (alive) and `+0x5e8 == 0` (not held). It is the general "party down" check, so it also covers every PC dead. Two further defeat branches follow (camera on `+0x4a40`: a named hero dead; or a dead kind-4 civilian who was not placed dead, `+0x490 == 0`), see [game-flow](game-flow.md). Engine: `game::party_down` now also counts a downed hero held by a standing guard in `MENACING_PC_IN_COMA` (`game::hero_held`, any downed hero, not only a lucky one, as the soldier AI sets `+0x5e8` on any PC in a coma) as out. The check reads no tied state, so a tied hero would still be free **[bin]** (`0x4c72bd`; the engine no longer counts `e.tied`, which only NPCs ever have). main.rs turns it into `Outcome::Defeat`.
- **Lucky hero and a teammate's wake [bin]**: the flag (`+0x600` → `+0x16`) is written only by the damage vfunc (`0x49fa9a`, set) and `FUN_004a05a0` (`0x4a05af`, clear), and the wake (anim 189, `0x4779d2`) sets the KO meter through the PC setter vfunc `+0xdc` = `0x49b9c0`, which uses 300 while the hero is lucky (`0x49b9db..0x49b9e7`). So a teammate cannot bring a lucky hero round; only the clover button / mission end can. The order queued after it (`0x464630`, element 0xa1) takes the lying pose while the KO flag is set (`0x472107`, `0x47223e`); he only says bark `E23` (`0x477a25`; engine `ActionEvent::Shaken`). Engine: `wake_character` refuses a lucky hero **[bin]** (`a_teammate_cannot_wake_a_lucky_hero`).

## 7. Doors, mechanisms, information and beggars

- **`SetDoorActivation` #191** (`FUN_005787f0`) **[obs]**: writes `*(door+0xac)+0x34`, the activation flag of the door's
  0x5c-byte trigger sector (built by the FARM loader `FUN_0051b2a0` via `FUN_0057ed80`, back-pointer `+0x58`,
  registered by `FUN_004e8bd0`; only when the door poly has points, `FUN_00610f30`). Door traversal `0x51abe0`
  never reads it. Activation controls picking, not navigation.

- **What #191 does** **[obs]**:
  - The sector base class (`FUN_0057ca80`, vtable `0x679bf4`) has `+0x30` flags, `+0x34` active (default 1),
    `+0x36` layer and `+0x38` id. Door sectors (`FUN_0057ed80`, vtable `0x679c6c`) start with flags `0x1040`.
  - `FUN_004e8bd0` registers each sector in its grid cells (`level+0x3f80`, 0xa0 per cell, list at `+0x40`).
    `FUN_004e8070` bakes the grid into `level+0x403c` (0x28 per cell, sector list at `+0x10` / `+0x14`).
  - The sector-at-cell query `FUN_004e89d0(out, cell, mask)` keeps a sector only when `+0x34 != 0` and
    `(+0x30 & mask) == mask`.
  - The point lookup `FUN_004e8fc0` uses mask `0x40` and returns a door sector (bit `0x1000`) as soon as the
    point lies in it. It is called through `FUN_004e9760` / `FUN_004e9920` (scan the layers top-down) and
    `FUN_004e9800`.
  - The mouse pick `FUN_004debf0` stores the result at `view+0xc8`. The door frame highlight (`0x4d0df8`) and the
    click-through-door order (`0x4cc6a0`: door = `sector+0x58`) read it there. So does the move-order resolver
    `FUN_00519a90`.
  - **A deactivated door is therefore never picked:** no door highlight or cursor, and no door order. A click there
    falls through to whatever floor sector lies under the point.
  - Nothing else reads `door+0xac`: the 541 `+0xac` loads were scanned, and the only `+0xac → +0x34` access is
    the #191 writer. Route planning and traversal ignore the flag, for heroes and NPCs alike **[obs]**.
  - Scripts flip it when a cutaway opens, so the hot door follows the visible frame. In H01, `ZP04CentralBas`
    turns gate 37 on and the entrance gate 6 off. In H02, `prison02_800003cb` (the street-side doorstep of
    gate 81) turns gates 83/84 on and 81/82 off. Route planning ignores the flag **[obs]** (previous bullet), so
    heroes keep using the deactivated door while it is only unpickable; the engine matches **[eng]**.
  - **Engine:** `Link::trigger_active`, set by `PatchSystem::set_gate_open` → `NavMesh::set_door_trigger`, and
    restored from `door_enabled` by `sync_all` and the mission-save reader. `Scene::door_at` skips inactive
    doors, so no Door / Locked cursor shows. `Scene::order_through_door` refuses them. `find_path_caps` ignores
    the flag.

- **Padlock on single-door houses** **[obs pick; inf padlock]**: every building door leads into its
  building's interior node (`notes/movement.md` §Inter-Area Links), so single-door houses (H01 gates 20–50) have a
  nav link and go through `Scene::door_at` like any door: Door cursor when open, padlock when PC-locked (`+0x8c`,
  H01 #186 on gates 20 and 28). `Scene::locked_door_frame_at` only covers a door whose side A lies off every walk
  area.
- **Which door flag set applies when [bin]**: the FARM loader `FUN_0051b2a0` reads the file bytes into `+0x8c, +0x8f, +0x8d, +0x8e` then `+0x90, +0x93, +0x91, +0x92` (the engine's `Door::flags` / `Door::unknown`, normalised to `8c..8f` / `90..93`). `FUN_0054fe10` (swap every owned door) is called only from `FUN_00550070` (go active, and the repeatable toggle-off) and `FUN_00550220` (`DeactivatePatch`, when active and not mid-animation); the patch loader `FUN_0054eea0` never calls it and every patch starts inactive. So the file's first set (`+0x8c..`) always applies while the patch is inactive and the second while it is active; no pre-swap at load. The engine's `PatchSystem` already did this.
  - Door traversal `0x51abe0` (kinds 0/1/3/7/8): soldiers (type `0x14`) need `+0x8d == 0`, civilians (`4`) `+0x8e == 0`; a PC (`0xc`) passes unless `+0x8c` is set and he lacks skill `0x1c` or `+0x8f` is clear.
  - H01 patch-owned doors: 4 and 5 (Patch06), 6 (Patch04), 22 (Patch07) are kind 3/0 with `+0x8c..` = `[0, 1, 1, 0]` and an all-clear second set: heroes pass from the start, soldiers and civilians only once the cutaway is open. Doors 11–16 (drawbridge, patch 4 `mecanisme`) are `[1, 1, 1, 0]` → all-clear: shut until the bridge comes down.
  - H01 gate 22 (1739, 1009) links balcony 75 to room 69. PCs can pass at start. Entering ZP07Bas / ZP07Haut sends msg 7: ActivatePatch(7) cuts away the roof, activates gate 23 and disables 22.
    **[obs]** The balcony endpoint (1727,1013) is already in `ZP07Bas_80000178`. The room is
    concealed on load and visible by the time Robin stands there. The red-outlined opening on the
    lower roof around (1771,1193) is a permanent STAT hole (flat 59, id 0), drawn in the backdrop.
    No FARM door or TUPO/POUF patch covers that hole.
- **Patch toggle** `FUN_0054fe10` (call `0x54fe3d`) **[obs]**: per owned door only `FUN_0051b660` = swap lock
  flags `+0x8c..8f` ↔ `+0x90..93`; never enables/disables a door.

- **Door / padlock cursor** **[bin]** (sector pick `0x4e8fc0`, above): only doors with a drawn frame poly and an active
  trigger sector are hot,
  hit-tested point-in-poly (`Scene::door_at`). The 120 poly-less kind-0 connectors (open doorways, bridges) have no trigger polygon. Locked = `!is_door_open_for_pc` (flag set of the current patch state).
  **[bin]** (`0x4cc970`, `0x4e34f0`): open `0x10e`, locked `0x10f` (grey door, red mark); with exactly one hero selected
  who has skill 0x1c, the lock picks `0x60` (`+0x8f` set) or `0x61` (cannot be picked). `0x110` / `0x111` are never returned here.
  - **[eng]** `game::movement_pick` resolves hover and immediate/planned right-click orders together.
    Door sectors take priority over jump zones and the 40 px ladder snap. For a nearby landing
    competing with an open frameless passage adjoining the hero’s area, the closer threshold
    wins within 12 map px. H01 from flat 81 at (1246,724) now picks gate 1 to flat 82
    (door cursor `0x10e`, `0x4cca80` **[bin]**) instead of the descent at (1223,746.5).
    From take-off flat 88 the landing still offers a jump. This proximity rule is specific to the engine.
- **H01 drawbridge** [obs script; bin reach]:
  - The rope mechanism is BOOM slot 4: actor 99 `mecanisme_pont_levis_800001e9`, `Lincoln - Mecanisme_target`,
    flag `0x0002`.
  - StartUp deactivates it. The target cursor check `0x4bb240` requires `actor+0x12`.
  - Two things re-activate it, both guarded by `!IsPatchActive(5)`: a PC entering `ZP01TourPtLevis_80000175`
    (the rampart, area 16, just east of the tower door gate 10), or taking the `Beggarpatch01` scroll.
  - Its frame (1193..1237 × 1712..1771) is in the tower room (area 19, layer 2), entered only through gate 10.
    Building door 52 from the tower stairs (area 29) lands at (1300,1722), west of the zone, so a hero who comes
    up that way never triggers the zone. The same geometry applies in Game.exe.
  - **Fixed:** the mechanism lies outside every walk area, and `NavMesh::resolve` picked the ground below
    (layer 0). The Lever order then walked Robin downstairs, or failed from inside the room, because the
    room's closest floor is 48.2 px from the rope, beyond `TARGET_INTERACT_REACH` (48).
  - **[bin]**: the PC accept `FUN_004bb3a0` → `FUN_00582640` walks to the target's own point
    (`+0x24`), area (`+0xe0`) and layer (`+0xde`), turns to the target (order 0x1a) and plays the use. The 6 / 16 / 10
    in it are the move orders walk / crouched walk / run, not a reach.
  - **Stand point [bin]**: the reader `0x4bb820` first sets `+0x24` from `x, y`, takes the 3D point `+0x10` from it and
    at `0x4bbdc3` overwrites `+0x24` with the first two of the four `s16` after `target_flags`. So shots and throws aim at
    `x, y, z` and users walk to the stand point. All 63 usable targets have it on free ground [data]. Walking to the
    nearest free ground instead put Little John under his own logs (Emb01, Emb08, Tac04).
    Engine: `TargetItem::stand`, `TargetSystem::approach`, `TARGET_REACH` [eng].

- **BOOM map-file targets** **[obs]**: anchored at `pos − anchor` like characters (Emb `chariot05` wreck lands on
  the road at origin (0,378); drawbridge rope/mechanism targets hang from their frames).
- **Pick filter** **[bin]**: `0x4bb240(point, pc, mode)` (target vtable `0x6789a4` `+0x18`) needs the target shown
  (`+0x12`), a PC and at most one selected (`engine+0x4a00 <= 1`); the cursor/click loop passes the PC only when exactly
  one is selected (`0x4ccb46..0x4ccb65`). Mode 3 (plain action cursor) keeps the target only if `flags & 0x4baeb0(pc)`:
  `0x406` (mechanism, handle, take), `| 0x100` with skill 0x17, `| 0x10` with skill 9, `| 0x8` when PC vfunc `+0xf8`;
  the item modes use `0x4baf00` (4 → `0x1` arrow, 7 → `0x40`, 8 → `0x20`, 9 → `0x10`, 10 → `0x80`). The pixel test
  `0x5b9e30` comes after, so a target the PC cannot use, or with no interaction flags, is ground: Robin's click on a
  kick-only rock walks there, as does any click with two PCs selected. Engine: `world::action_mask`,
  `Scene::action_target_at` (click in `main.rs`, cursor in `game::context_cursor`). EmbTut stacks the flagless `rocher_b2`
  (BOOM 13, the falling boulder animation) on the kickable `rocher_b1` (BOOM 8, flags 0x10); `target_at` skips
  `flags == 0` targets, so Little John's click reaches b1 (`ActivatedByLever`: b1 hidden, b2 anim 160, then
  `tuage(loc 46)` → `InflictPain(a, 10, 1)` KOs the soldiers below).
- **Mechanism / rope (`0x0002`, `ActivatedBySword`)** **[bin]**: hero order switch `FUN_00464b20` plays each order id
  as its animation (`FUN_005b86b0(order, path, id, …)`); 0x70 has no own case (default `LAB_00466c6a`), so the
  hero plays anim 0x70 = 112, as the engine does: it
  plays anim 112 once on interaction (`Scene::play_hero_action`, `TargetInteractKind::hero_action`); only Robin's
  `.rhs` has 112, others just fire the trigger.
- **Info ("red") scrolls & blip silhouette system** **[obs]**: ~50 `IsTaken` handlers across 15 city missions
  (H01/H03/H04/H07/H09/H10/H12/S01/S04/Str01/Str03 …) have **no text**: `RecordScrollCameraTo(enemy)`,
  `RecordTimer`, `RecordUnBlip(enemy)`, `RecordJumpCameraTo` back. Decoded in `Game.exe`:
  - **Initial blipped state** (`FUN_00462010` `0x46213a..0x462170`, `FUN_004863f0` `0x486449`, `FUN_0048f280` `0x48f2a5`) **[obs]**:
    `actor+0x8 = (want_blip && level+0x4aa8 == 0) ? 1 : 0`, where `level+0x4aa8` is `SPOK.flag` (`Level::forest`:
    `1` for `Croisement01..03`/`sherwood`, `0` for cities `derby`/`leicester`/`lincoln`/`nottingham`/`york`).
    NPCs (soldiers `0x4a1c26`, civilians `0x470068`) pass `want_blip = 1`; PCs and non-human actors pass `0`.
    Allied soldiers (`vfunc +0x130` = `0x4a5d30`: `profile+0x5c & 1 == 0`) auto-unblip on their first 16-tick check
    (`0x487e52..0x487e69`). So in city missions, enemy soldiers and civilians start blipped; forest missions never blip.
  - **Sprite resource swap** (`FUN_005bd050`, `FUN_005bd8b0`, `FUN_005b5de0`, `FUN_005b5e00`) **[obs]**:
    primary slot (`sprite+0x154` object, `+0x15c` anim map) holds the character's real `.rhs`. When soldiers
    (`0x4a2116`) or civilians (`0x47062d`) load in a city (`SPOK.flag == 0`), `FUN_005bd050` is called with `kind = 1`,
    recursively loads `DATA/Characters/Blip00.rhs` object `"Blip 00"` (anchor `(150, 150)`, 2,480 groups, 154 anim ids,
    grey silhouette) into the secondary slot (`+0x158` / `+0x160`), and calls `FUN_005bd8b0()` to toggle `sprite+0x194`
    from `0` to `1`. While `sprite+0x194 != 0`, `FUN_005b5de0`/`FUN_005b5e00` return the `Blip 00` silhouette.
  - **Revealing (`UnBlip`)** (`FUN_00570e70` #99, `RecordUnBlip` #243 element `0x81` → `0x48daf2`, hero LOS
    `0x487df5..0x487f06` → `FUN_004a0a30`, Marian Listen `0x49ac82` → `FUN_004a05f0` 750 iso px, allied NPC sight
    `0x488c44`, cheat `UBIQUITY` `0x4600e0`) **[obs]**: calls vfunc `+0x34` (`FUN_00487ce0` on Civilian/PC/Soldier
    vtables `0x677824`/`0x677bf8`/`0x677ff4`), which calls `FUN_005bd8b0()` to flip `sprite+0x194` back to `0` (real
    character sprite) and clears `actor+0x8 = 0`. `UnBlip` #99 returns `true` only when `actor+0x8` was non-zero.
    Hero LOS (`0x487e2b`, every 16 ticks per NPC) checks unobstructed `WOAW` line of sight (`FUN_004eff80`) within
    `level+0x4cc0 × 1.5` (600 px day, 450 px fog/night; `× 1.95` in lookout posture `0x10`; Easy `×1.3`, Hard `×0.7`).
  - **Minimap** (`RHminimap.cpp` `0x54b8ee..0x54bb27`, `DEFAULT.RES PICC 0x1e`) **[obs]**: blipped soldiers (`0x54b91e`)
    and blipped civilians (`0x54ba30`) both draw dot frame `3` (grey); unblipped actors draw red (`4..6`, enemy),
    purple (`7..9`, boss/armoured), green (`10..12`, ally), or blue (`13..15`, civilian).
  - **Engine**: `Scene::{blip_rhs, is_blipped, set_blipped, sprite_placement_at}` (`scene.rs`), the occluded outline keeps the actor's own colour (`FUN_005bd8b0` only flips `sprite+0x194` and `FUN_005b5de0` the sprite object; `actor+0x94` is untouched **[bin]**; no grey override), city-only initial `blipped` + `UnBlip` return + 16-tick hero LOS reveal +
    `apply` sync (`script/{world,host,runtime}.rs`), and `MinimapDotKind::Blipped` (`ui/hud.rs`).

  - `RecordSpeak` (`FUN_00572ef0`) **[obs]**: element 0x92, param 0xf = NPC bark id (< 0x78), 0x10 = 0xc — a voiced bark, no text.
- **Beggars** **[partial]**: beggars (civilian `kind == 4`, `FUN_00470ca0`) carry their info scroll via
  `AttachScrollToNPC` #233 (H01: actor 53 ← scroll 113, only in the script's stage `P0 == 5`, quad 1331;
  actor 53 is not a beggar — H01's only beggar is actor 6 `CVMT Mendicant`, lists `[12] [11] [10] [9] [13]`). `FUN_0040dbe0` = random begging barks (0x62/0x5b/0x57
  when `+600 == 0x79`). `FUN_00483160` (actor context-action filter, param 3 = 0x10) admits a kind-4 beggar for a
  hero passing vfunc `+0xf8` (named hero).
- **Beggars sell information** **[obs]** unless marked (Game.exe decode, 2026-12; engine `world/beggars.rs`):
  - Civilian vtable `0x677824`: `+0x18` filter `FUN_00470d00` (param 3 refused while the beggar plays 0x108..0x10a),
    `+0x1c` cursor `FUN_00470f70`, `+0x20` action `FUN_00470e50`.
  - Cursor: live, conscious beggar (`+0x708 → +0x30 == 4`) and a named hero (vfunc `+0xf8`): campaign value 1
    (purse, `FUN_00452030(1)`) `< 50` → cursor `0x68` (refused), else `0x67` (give money). No scroll test.
    Otherwise `FUN_0048c380` (generic human): conscious NPC with `+0x500 != 0` → `0xf8` (talk) **[obs]**.
    `DEFAULT.RES CUR 0x67` / `0x68` = `24×22` hand holding out a purse (normal / refused) **[data]**.
    Engine: `CursorKind::GiveMoney` / `GiveMoneyShort` (`CUR_GIVE_MONEY` / `CUR_GIVE_MONEY_SHORT`),
    `CursorKind::Talk` over an unblipped, non-disabled NPC holding a scroll (`game::context_cursor`) **[C]**.
  - Action: not dead / KO, `+0x500 == 0` (no scroll attached by `AttachScrollToNPC` → `FUN_0048ec00`), beggar,
    named hero, purse ≥ 50 → element `0x71` (hero → beggar), approach 36 px (`0x24`), beggar `+0x6fc = 3`.
    A beggar holding a scroll falls back to `FUN_0048be40` (the generic human action) **[obs]**.
    With a named hero and a beggar holding no scroll, a purse **under 50 returns 0 without any fallback**
    (`0x470ec3`): the click does nothing, which the `0x68` cursor announces **[obs]** (re-checked 2026-12).
    Engine: `Scene::order_beggar_or_scroll` (scene.rs) runs before `order_context` (main.rs `context_order`,
    QuickActions included): held scroll → take it; beggar cursor → `order_give_money`, `Err("not enough
    money")` when short (main.rs plays the hero's "impossible" bark, `pc_sit::IMPOSSIBLE` **[eng]**). Before
    2026-12 a short purse fell through to the generic pickpocket / punch choice ("not hostile").
    H01 starts at £0. Steal ≥50 for scroll 12 (anim 125 / 265, bark 99). A held scroll costs nothing.

  - **Taking a scroll from an NPC** **[obs]** (`FUN_0048be40`, branch `+0x500 != 0`, checked before anything
    else, no hero test): a talk sequence — element `0x7f` (`FUN_00584d60(1, 0x7f, npc)`, skipped when a
    per-hero flag `npc+0x660+idx` is set), `0x1b` hero→NPC, `0x1b` NPC→hero, `0x80`, then level element `0xaf`
    with params `0x28` = scroll, `0x29` = hero, `0x2a` = NPC; approach `FUN_004a0340(.., 0x1e, 0x32, npc, 1)`:
    at once within 30 px, else he walks up to 30 px (`0x4a046b`; 0x32 is the plan icon) [bin]. Level dispatcher `FUN_004ca410` case `0xaf` calls `FUN_004ba4e0(hero)` on the scroll — the
    ground-pickup "taken" routine (`+0x164 = 3`, sound `0xc0`, script `IsTaken`, `+0x164 = 2` when it returns
    non-zero). So it is "talk", not pickpocket; a knocked-out carrier drops it (engine only, **[eng]**: Game.exe never clears `+0x500` when he goes down, see [script runtime](script-runtime.md)).
    **The NPC keeps it**: only `AttachScrollToNPC` writes `+0x500` (`0x48ec2a`), and `0x4ba4e0` doesn't look at the
    status, so he can be asked again [bin]. 37 `IsTaken` handlers detach it or put another in its place; H05's
    `Godwin_Liberation` does so only with Robin within 75 px, whoever else asked first gets popup 6.
    Engine: `Scene::{npc_scroll_for, order_take_npc_scroll}`, `BeggarSystem::{held, take_pending, step_take,
    take_now}` (reach `NPC_SCROLL_REACH` = 50); main.rs `context_order` runs it before `order_context`. During `take_pending`
    and immediate hand-over, `Ai::step` / `Ai::halt_and_face` stop the NPC (when `< ATTACKING`) and turn it
    to face the hero (`0x7f` / `0x1b` / `0x80`) **[C]**.
  - **Soldiers holding scrolls (`RHElementActorSoldier` vtable `0x677ff4`)** **[C]**:
    - Filter `+0x18` (`0x4a4aa0`, `0x4a4bf6`): for action mode `3`, when `[esi+0x500] != 0`, delegates to
      generic human filter `0x48af40(..., 3)` (`0x48b1b0`: admits when `+0x500 != 0`, unblipped `+0x8 == 0`,
      and not disabled `0x4860b0 == 0`).
    - Click `+0x20` (`0x4a4c30`): first refuses armoured bosses (`vfunc +0xf8`, `profile+0x5c & 8`) for
      non-Robin heroes (`vfunc +0x168`, `PC+0x5f5 == 0`) with element `0x52` (`0x4a4c4f..0x4a4cbf`). Then,
      if blipped, dead, KO, allied (`vfunc +0x130 != 1`), **or holding a scroll (`[ebp+0x500] != 0`, `0x4a4d51`)**,
      it jumps to `0x4a5168` → `FUN_0048be40` (talk & take scroll). Thus live, unblipped soldiers holding an
      attached scroll can be talked to (allied or hostile; armoured bosses by Robin only).
    - Cursor `+0x1c` (`0x4a5190`): falls back to `0x48c380` only when dead/KO; live soldiers return `0x23`
      (refused armoured boss) or `0x40` (sword) even with `+0x500 != 0`; the engine shows `CursorKind::Talk`
      via `npc_scroll_for` **[eng]**.

  - PC accept `FUN_00494920`: element `0x71` → order `0x7d` = 125. Dispatcher `FUN_00496510` case `0x11`
    (`0x49a49a`): hero turns to the beggar and plays anim 125; at its end a civilian target gets element `0x76`
    (type-9 target: `0x9b`), then `FUN_0049b520(1, -50)` + `FUN_00450b60(1, -50)`: purse − 50.
  - Beggar accept `FUN_00471240` takes only `0x76` / `0x8f` / `0xa1`; dispatcher `FUN_00470390` plays order
    `0x109` (anim 265) and at its key frame (ret 3) calls `FUN_00471090` (`0x76` → `0x109` **[bin]**: the beggar's element expander `0x4712e0` turns element `0x76` into the orders `0x108`, `0x109`, `0x10a` = 264, 265, 266 in that order (`0x471357`, `0x471396`, `0x4713d5`), and so does the engine; it reveals at once instead of at the key frame of 265 [eng]).
  - `FUN_00471090`: payments `+0x704 == 10` → bark `FUN_00418c40(0x66, 0)` and return. Else list `+0x700[paid]`
    (OILE, `levels.md`): scrolls still on the map and unrevealed (`FUN_004ba4c0`: `+0x12 && +0x164 == 0`;
    `+0x164` is the scroll status, `FUN_004ba7a0` writes it) are counted; if any, every scroll of the list goes
    through `FUN_00471060` → `FUN_004ba5d0`: status 1 (`FUN_004ba7a0(1)`) and the scroll itself, or for a scroll
    carried by an NPC (`FUN_004ba550`) a new marker element (`FUN_004a7150(10, 0, 1)`) attached to the carrier
    and status 2; the result is queued on the minimap (`FUN_0054a440`) and the minimap pops up
    (`FUN_00549f50`, see `hud-menus.md` §3). Bark 99 (`0x63`) if a list from `paid` on still has such a
    scroll (`FUN_00470310` → `FUN_00470350`), else 101 (`0x65`); nothing to reveal → 100 / 102 (`0x66`)
    **[obs]**. All but the paid-out bark use `FUN_00418c40(id, 10)`. Then `+0x6fc = 3`, `paid += 1`.
    Global NPC remark ids 99..102 = civilian situations `E21..E24` of the `CVMT` (Mendicant) table
    (`barks.md`, CV range 78..105) **[obs]**.
  - All `ActivatedByMoney` script handlers in the shipped `.scb` return 1 (no script side).
  - Beggars with info: H01, H02, H03, H04, H05, H07, H09, H10, H12, S01..S05, Str01, Str03 (many kind-4 civilians have
    ten empty lists). H12 actor 5: lists `[0] [1] [] [] [2] [3] …` (`MendiantScroll01..04`).
  - Engine: `Scene::{band_money, beggar_cursor, beggar_for, order_give_money, beggar_paid}` (`scene.rs`;
    beggars check and debit `Scene::band_money`, which combines `Scene::campaign_money` and the mission
    purse delta in campaigns and mirrors `FUN_00452030(1)` / `FUN_00450b60(1, -50)` back through
    `actions.stolen` → `EngineHost::purse` → `Campaign::money`), actions hook `Effect::GiveMoney` /
    `start_give_money` (key frame of anim 125, save tag 16) and an `order_context` branch,
    `game::context_cursor_with_modifier` beggar branch, `ScriptRuntime::sync_beggars` (held scrolls +
    `GetScrollStatus` mirror). main.rs `observe_beggars` drains `BeggarEvent::Paid` after every sim tick:
    the bark goes to `GameplayAudio::on_npc_remark` (global id + priority: `10` → high, `0` when paid
    out → low, dialogue bus) and the revealed scrolls to `Hud::reveal_scrolls` (`MinimapReveal`). Saves
    (v11+) keep `paid_counts`, the held-scroll lists and the take-scroll order; scroll statuses were
    already saved (`world.scrolls` + script `scroll_status`); v12 also saves `Hud::reveal` (`MinimapReveal`)
    in `SessionState::minimap_reveal`. Game.exe serializes it in `FUN_00549650`.

- **Scroll visibility and pickup** [bin]:
  - `FUN_004ba7e0` sets the scroll's drawn flag `+0x8c` only for status `+0x164` 1 (revealed) or 3 (taken, left on the
    map); 0 (unrevealed) and 2 (carried by an NPC / taken off the map) are not drawn. The filter `0x4ba470` (vtable
    `0x678898 +0x18`) likewise admits only status 1 / 3. The ctor `FUN_004b9b70` starts at status 0. The SKRO loader
    `FUN_004ba030` calls `FUN_004ba7a0(1)` only when the record's `flag` byte is set (H01 7/15, H04 0/14, Sherwood
    14/23, EmbTut 5/6). So in beggar missions the info scrolls are **not on the map until a beggar reveals them**
    (`FUN_00471090` → `FUN_004ba5d0` → status 1) or the script calls `SetScrollStatus`. Before this round the engine
    drew every scroll from the start. Engine: `world::scrolls::status_shown`, initial status from `flag`, and
    `set_status` / `set_taken` hide or show the sprite. The script mirror (`Entity::scroll_status`) starts at 1 for
    flagged scrolls.
  - Paying a beggar again is **faithful**: neither the cursor `FUN_00470f70` nor the action `FUN_00470e50` tests the
    payment count. Each payment reveals list `+0x700[paid]` (H01 actor 6: one scroll per payment, 12 → 11 → 10 → 9 →
    13). After ten payments the beggar only barks `0x66`. It looked broken because nothing visibly appeared: every
    scroll was already drawn.
  - Pickup: the scroll action is the generic target action `FUN_004b26a0` (vtable `+0x20`). It checks the scroll's
    point on its layer `+0xde` (`FUN_004f5890`), then element 0x15 walks the hero onto the scroll's own point
    (`+0x24`, area `+0xe0` from the record's `area` via `level+0x4064`, layer `+0xde`). Reach is 6 standing, 16
    crouched (`posture == 10`). Element 0x54 then takes it. The engine had used a 48 px ground distance on any
    layer, so a hero under a Sherwood treehouse deck read its scroll from the ground. Engine:
    `ScrollSystem::{approach, approach_of, in_reach}` and `Scene::scroll_approaches`. A moved scroll (NPC drop) has
    no walk point and keeps the 48 px rule, on the scroll's layer only **[eng]**.
  - A bonus is taken from its own floor (`BonusItem::layer`): from a wall walk the hero goes down for the bag at its
    foot. Every placed bonus of the missions has a free spot of its layer within the 48 px **[data]**. Drops lie on
    the topmost floor of the spot, ale on that of the hero **[eng]**.
  - A walk to a scroll or a `BOOM` target no longer drops when the hero is hidden inside a building door on the way
    (Sherwood huts between the treehouses and the ground). Only a hidden hero who has stopped cancels it **[eng]**.
  - The Sherwood production report (`Production_Rapport`, area 27, layer 1) is reachable only by PPPP jump link 12
    (a hop), so only jump-skilled heroes (Robin, Will) can take it [data].

- **Silver Arrow (H07_Not_MK) start** **[obs]**: `InitializePCs` does `SetInvisible(Robin 282, 1)` (#180,
  `FUN_00579760` "HollowMan": human `+0x23e`) and `SetPosture(Robin, 100)` (`FUN_005763e0` case 100:
  `FUN_0046bcf0(0x17, 0)` + element 0xf). The engine stores `Entity::invisible`/`posture` but AI perception reads
  neither → Robin is seen at once (AI side).
- **Silver Arrow (H07_Not_MK) flow** **[obs]** (script disassembly, `StartUp.ProcessMessage`): msg 1 intro (popup 0, phase
  0→1 via msg 2) → contest: hitting `Target_concours_01` (`ActivatedByArrow`) sends msg 3; with more than one arrow
  used, `AlertBeforeDuel` (disguise off, soldiers sent, phase 100) → otherwise phase 2, cheers, msg 4: **all soldiers and
  civilians AI-locked** (`LockAllSoldierAI(1)`), the Sheriff (140) walks path 0 → waypoint 23
  (`Sheriff__23___800005a7.ReachPoint`) sends msg 5 to StartUp and the Sheriff: phase 3, `SetInvisible(Robin, 0)`,
  `RecordPlayDialog(0)`, Robin `RecordAction(5, Sheriff)`, Sheriff life 250 and `mbDuelRunning`. The Sheriff's
  `ActionChange` sends msg 6 once his life is <= 150 (and sets it to 200): phase 5, `RecordPlayDialog(2)`, the Sheriff
  runs off (msg 7 removes him and locks gates 87–89), soldiers unlocked. The `Arena` sector's `ExitZone` sends msg 16,
  which walks Robin back to location 0 while phase <= 3.
  - [bin] No bow-release noise (`FUN_0047bb60` calls neither `0x48cca0` nor `0x48ce80`).

  - [obs] The contest itself works through the session loop. A shot from the start spot hits `Target_concours_01`
    (Robin's archery 100 → no scatter) → phase 2 → phase 3 about 460 ticks later.
  - [obs] Shield guard 161 (`SDHL Guard A02`, battlement path 44) is not in `LockAllSoldierAI`. When the disguise
    drops at msg 5, he joins the Sheriff against Robin. Robin dies in about 140 ticks unless the player fights.
    Answered with sword orders, the duel is won (phase 5). This is script data, unchanged.
  - `DIalogMarianne` (msg 22) requires area 53, layer 6. From battlement 46 take building 56 doors 93 → 94. Both inner sides are off mesh (flat 0, layer 0). Leave with Marian via `Zone_de_sortie_sud`.
  - [bin] Doors 68–73 (buildings 41 / 42) join battlements 104 / 105 / 109 and 105 / 103 / 110 via interior nodes. None reaches the courtyard.

---

## Without effect

- 7 `SKRO` have no script: the scroll is taken and shows nothing **[data]**.
- `TING.u` (3 in every file) has no reader found; `pos_a` / `pos_b` are absent from every file **[data]**.
- The byte at patch `+5` has no reader **[bin]**.
