# World objects: scrolls, carts, bushes/archery, gates & patches (workstream W)

Implementation: `engine/src/world/` (`scrolls.rs`, `carts.rs`, `bushes.rs`, `patches.rs`, `mod.rs`),
with hooks in `engine/src/scene.rs`, `engine/src/render.rs`, `engine/src/nav.rs`, and parsers in
`engine/src/formats/{level,mission}.rs`.
Tags: **[obs]** observed in Game.exe or game files, **[inf]** inferred, **[unk]** unknown.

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
  The sprite remains at its original floating height throughout.
- **Script natives involved** (for `script/host.rs` & `script/runtime.rs` wiring):
  - `#192 GetSelfObject`, `#193 GetScrollStatus`, `#194 SetScrollStatus` (`0..=3`, anim `190 + status`)
  - `#202 DisplayPopupText`, `#203 RecordDisplayPopupText`, `#209 PlayDialog`
  - `#233 AttachScrollToNPC` (currently stubbed in `script/host.rs`)
  - VM handler `IsTaken(hero)` (called on pickup; return value controls whether the scroll stays or disappears)

---

## 2. Carts (`TING`)

- **Count**: 10 across 39 missions (one cart in each of `Emb01`, `Emb03`, `Emb04`, `Emb05`, `Emb06`, `Emb09`, `EmbTut`, `Tac17`, `Tac18`, `Tac19`) **[obs]**.
- **Format (`TING` v3)**: Each entry holds a nested `FLIM` v2 (`elements`, 1 entry `chariot0N_cart` in `chariot0N.rhs` under `DATA/Animations/<mode>/`), a nested `WOAW` v3 (no leading `areas[]`, `n = 0` in all 10 shipped files), `poly` footprint, `pos`, `pos_a` / `pos_b` (both `None` in all 10 files), `path` (RAIL index), `path_start` (`0` in all 10 files), `u` (`3`), `sight_area` (`-1`) **[obs]**.
- **Sprite placement & animation**: `element.(x, y)` equals `-anchor` (up to 2 px, e.g. `(-70, -152)` for `anchor=(70, 150)`), so drawing at `cart.pos + element.(x, y) + frame.(x, y)` (element anchoring relative to the moving cart position) places the cart's axle/ground point at `cart.pos` **[obs]**.
  Each `chariot0N_cart` object has 1 group of 15 wheel-rolling frames (the art is pre-oriented to its road) **[obs]**.
- **`RAIL` movement**: Cart `RAIL` paths use binary opcode `0x81 <f32>` (speed in px/tick: `5.0` in `Emb01`/`Emb04`/`Tac18`, `6.0` in the other 7 missions, and `0.0` at the final off-map exit waypoint) followed by `0x82 <f32>` (`8.0`) and trailing `u16` (`1` or `2`) **[obs+inf]**.
  `Cart::step` follows the `RAIL` polyline at the `0x81` speed, computes `facing` (`0..15`) via `dir_from_vector`, animates wheels while moving, holds frame 0 when stopped, and translates both `base_poly` and nested `WOAW` `SightObstacle`s by `delta = pos - initial_pos` **[obs+inf]**.
- **Hero hiding / riding**: `CartSystem` exposes `cart_at`, `board_cart`, and `disembark_cart` (hiding the rider's sprite and moving their feet with `cart.pos`). Note: shipped `TING` records have `pos_a = None`, `pos_b = None`, and `chariot0N_cart` has no mount/hide animation groups **[obs]**.
- **Script natives involved**:
  - `#3 GetActor` (carts follow `SKRO` in the actor list), `#84 IsActorCart` (`type & 3 == 2`)
  - `#67 RecordStartMobileElement`, `#68 RecordStopMobileElement`, `#72 RecordActiveMobileElement`, `#73 RecordDeactivateMobileElement` (all 4 currently stubbed in `script/host.rs`)

---

## 3. Hiding spots (`HIRN/BUSH`) and archery paths (`HIRN/NLIP`)

- **Counts**: 5,498 `BUSH` spots (`area 0..149`) and 39 `NLIP` archery paths (3..43 points each, `shoot` in `{0, 1}`) across 39 missions **[obs]**.
- **F1 overlay (`render.rs`)**:
  - `BUSH`: green squares (`RGB(40, 200, 80)`)
  - `NLIP`: amber polygons (`RGB(255, 180, 40)`), orange path segments (`RGB(255, 130, 0)`), bright yellow dots (`RGB(255, 255, 100)`) on `shoot == true` points
  - `SKRO` (uncollected/visible): pale yellow dots (`RGB(255, 255, 160)`)
  - `TING`: brown footprint + centre (`RGB(180, 110, 50)`)
- **Queries (`Scene` / `BushSystem`)**:
  - `Scene::bush_at(p)`, `Scene::bush_at_layer(p, layer)`, `Scene::is_in_bush(p, layer)` — checks ground distance `dx.hypot(dy / ISO_Y) <= BUSH_RADIUS` (`28.0` px **[inf]**) so AI (`crate::ai`) can treat heroes inside bushes as hidden.
  - `Scene::archery_at(p)` — `point_in_poly` against `ArcheryPath::poly`; `BushSystem::shooting_points()` iterates all `(path_idx, &ArcheryPoint)` with `shoot == true`.

---

## 4. Gates and background patches (`TUPO` / `POUF`)

- **Counts**: 80 `TUPO` patches across 9 `.rhp` levels + 349 `POUF` patches across 39 `.rhm` missions = 429 total **[obs]**.
- **Index mapping (verified across all 9 levels and 39 missions)**:
  - `cells_on` / `cells_off`: `(layer, mask_index_within_layer)` pairs into `Level::masks` (`FACE` occlusion masks). Verified `< layer_face_count` for 100% of entries **[obs]**.
  - `obs_on` / `obs_off`: indices into `Level::obstacles` (`WOAW` sight obstacles). Verified `< obstacles.len()` for 100% of entries **[obs]**.
  - `doors`: flat indices into `Level::buildings` `FARM` doors (`GetGate(i)`), matching `NavMesh::door_links` **[obs]**.
- **Visual & initial state**:
  - **Every patch starts inactive**: the constructor clears `[patch+0]` (`0x54ec14`) **[C, bin]**.
  - `flags[0]` is a repeatable flag, not an initial state: the loader reads it into `[patch+1]` and inverts it (`0x54f011..0x54f027`: `test al, al; sete al`), so `[patch+1]` is a one-shot guard **[C, bin]**. `ActivatePatch` (`0x570e30 -> 0x550150`): inactive → active (`0x5501d1`); active and repeatable (`flags[0] != 0`: only `derby TUPO[6]` and `lincoln TUPO[9]`) → toggled off (`0x550174..0x5501cf`); active one-shot → ignored (`0x550179: jne 0x550218`). `DeactivatePatch` (`0x570e50 -> 0x550220`) always sets `[patch+0] = 0` (`0x550240`) **[C, bin]**. Engine: `PatchState::repeatable`, `PatchSystem::activate_patch` / `Scene::activate_patch`, script `World::patch_repeatable` (Round 17; Round 8 open issue closed).
  - `0x94` / `0x95` / `0x96` passed to `FUN_005b76e0` in `0x5500ab`, `0x550117`, `0x550194`, `0x5501dd`, `0x550261` are **`SetAnimation` ids** (the 148 / 149 groups below), not sound effects; the script host no longer emits them as `SoundEvent::Effect` **[C, bin]**.
  - Multi-group patches (`.rhs` object has `>= 2` groups, e.g. `Pont_levis`, `Patch05`, `Patch09`, `piege01e`): inactive plays group 0 (`anim_id = 148`), active plays group 1 (`anim_id = 149`, held on last frame if multi-frame) **[obs+inf]**.
  - Single-group patches (e.g. `Lincoln - Patch03`, `pixel_vert`): hidden when inactive, shown when active **[obs+inf]**.
- **Engine API (`Scene` / `world::PatchSystem` / `NavMesh`)**:
  - `Scene::set_patch_active(patch_idx, active, tick)` / `Scene::is_patch_active(patch_idx)` — updates sprite state, `mask_enabled` (used in `render.rs`), `obstacle_enabled` (`Scene::active_sight_obstacles`), and `NavMesh::set_door_enabled` (changes `NavMesh::find_path` reachability).
  - `Scene::set_patch_anim_active(patch_idx, active)` / `Scene::set_patch_flag_c(patch_idx, value)`
  - `Scene::set_gate_open(gate_idx, open)` / `Scene::is_gate_open(gate_idx)` — toggles a `FARM` door directly in `NavMesh`.
- **Script native ids to wire in `script/host.rs` / `script/runtime.rs`**:
  - Patches: `#5 GetPatch`, `#12 GetPatchIndex`, `#144 IsPatchActive`, `#145 ActivatePatch`, `#146 DeactivatePatch`, `#244 SetPatchAnimationActive`, `#254 SetPatchFlagC` (stub), `#263 LinkTargetToPatch` (stub)
  - Gates / doors: `#4 GetGate`, `#11 GetGateIndex`, `#182..#185 GetGateFlag8c/8f/8e/8d`, `#186..#189 SetGateFlag8c/8f/8e/8d`, `#191 SetDoorActivation` (needs to call `Scene::set_gate_open` / `NavMesh::set_door_enabled`)

---

## Open questions

- **Scrolls**: `SKRO.flag` (`0`/`1`) and `b16f` (`0`/`1`) exact semantics (`FUN_004ba7a0(1)` when `flag != 0`); `AttachScrollToNPC` (#233) visual/drop behavior; 7 `SKRO` entries have `script = None` (the 23 `Sherwood.rhm` scrolls are scripted by `sherwood.scb`).
- **Carts**: RAIL opcode `0x82 <f32>` (`8.0`) and trailing `u16` (`1`/`2`) exact meaning in `RHelementmobile.cpp`; `TING.u` (`3`) meaning; `pos_a` / `pos_b` (always `None` in shipped data).
- **Patches**: `TUPO.frames` (`1, 3, 5, ...` on `pixel_vert` trap/hole patches in `Croisement01..03`) vs `STAT` `switch_holes` (`hole.id` bitmasks); `b4` (`(1, 0)` vs `(0, 1)` on 4 gate patches in `leicester`/`lincoln`/`nottingham`) exact role; third animation group (`150`) on 3-group traps/mechanisms.
- **AI / Scripts**: `crate::ai` needs to query `Scene::is_in_bush` and `Scene::active_sight_obstacles` (or patch obstacle flags); `script/runtime.rs` needs to forward `ActivatePatch`/`DeactivatePatch`/`SetDoorActivation`/`Record*MobileElement` and `IsTaken` to `Scene::world`.
