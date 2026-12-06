# World objects: scrolls, carts, bushes/archery, gates & patches (workstream W)

Implementation: `engine/src/world/` (`scrolls.rs`, `bonuses.rs`, `carts.rs`, `bushes.rs`, `patches.rs`, `targets.rs`, `mod.rs`),
with hooks in `engine/src/scene.rs`, `engine/src/render.rs`, `engine/src/nav.rs`, and parsers in
`engine/src/formats/{level,mission,actors}.rs`.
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
- **Script native ids wired in `script/host.rs` / `script/runtime.rs`**:
  - Patches: `#5 GetPatch`, `#12 GetPatchIndex`, `#144 IsPatchActive`, `#145 ActivatePatch`, `#146 DeactivatePatch`, `#244 SetPatchAnimationActive`, `#254 SetPatchFlagC`, `#263 LinkTargetToPatch`
  - Gates / doors: `#4 GetGate`, `#11 GetGateIndex`, `#182..#185 GetGateFlag8c/8f/8e/8d`, `#186..#189 SetGateFlag8c/8f/8e/8d`, `#191 SetDoorActivation`.
  - **`FARM` door flags (`FUN_0051b2a0` `0x51b2c8..0x51b370`, traversal `0x51abe0..0x51ae09`, patch swap `FUN_0051b660` via `0x54fe3d`) [obs]**:
    - 9 bytes after `kind`: `active` (`+0x08`), `flags` (`+0x8c` PC lock, `+0x8f` lockpickable by skill `0x1c`, `+0x8d` soldier lock, `+0x8e` civilian lock), and alternate flags (`+0x90`, `+0x93`, `+0x91`, `+0x92`) swapped with `+0x8c..+0x8f` when an owning patch toggles.
    - Clearing `+0x8c`/`+0x8d`/`+0x8e` via `#186/#188/#189` also sets `door+0x08 = 1` (`0x579850..0x5798b6`).
    - `NavMesh::is_door_open_for_pc(link_idx)` checks `enabled && door_active && !door_flags[0]`; `NavMesh::is_door_lockpickable(link_idx)` checks `door_flags[0] && door_flags[3]`.

---

## 5. `BOOM` Targets (`world/targets.rs`, `RHElementTarget`)

- **Count**: 478 across 39 missions **[obs]**.
- **`target_flags` (`[target+0x168]`, loader `FUN_004bb820` at `0x4bb903`, interaction priority `0x4baf50..0x4bafea`, dispatch `RHElementTarget::HandleEvent` `0x4bc1d0..0x4bc374` & `0x4bae60`) [obs]**:
  - `0x0001`: shootable arrow target (hay bales, bullseyes, H07 `Target_concours_01..03`) → `ActivatedByArrow`
  - `0x0002`: lever / drawbridge / portcullis mechanism (action `0x70`) → all 23 shipped `.scb` scripts implement `ActivatedBySword`
  - `0x0004`: handle / search target (action `0x6f`) → shipped `.scb` scripts implement `ActivatedByHand`
  - `0x0008`: armoured handle (`vfunc +0xf8`, action `0x71`)
  - `0x0010`: kick / push rock or log (checks PC skill `0x09` — Little John / MerryManC; action `0x6e`) → all 31 shipped `.scb` scripts implement `ActivatedByLever`
  - `0x0020`: stone (`ActivatedByStone`), `0x0040`: apple (`ActivatedByApple`), `0x0080`: heal (`ActivatedByHeal`), `0x0100`: skill `0x17` (Robin / Marian; action `0x55`), `0x0200`: listenable (`0x4bc3d0`, `ActivatedByListenable`), `0x0400`: take target (action `0x74`, toggled from `0x0004` via `xor 0x404` by `#247 TransformHandleTargetToTakeTarget`, `0x57b450..0x57b4cb`).
  - `TargetSystem` (`Scene::world.targets`) provides `target_at`, `is_shootable`, `interact_kind`, `order_walk_to_interact`, `step`, `on_arrow_hit_sprite`, `toggle_take_target`, and `drain_events` (consumed by `ScriptRuntime::targets_activated`).

---

## 6. `ZORG` Bonus Pickup Effects (`world/bonuses.rs`, `RHElementBonus`)

- **Verified in `Game.exe` (`0x4a7240`, `0x4a7380`, `0x4a7b30`, `0x49795b..0x497b15`, `0x49fbf0`) [obs]**:
  - `0..=7`: inventory items `1` (Arrows), `5` (Stones), `11` (Apples), `12` (Ale), `13` (LegOfLamb), `16` (Plants), `17` (Nets), `19` (WaspsNest).
  - `8` (`BONUS_MoneyBag`, subtype `0x16`): **throwable money pouch item `4`** (`0x4a7288`), NOT purse gold.
  - `9` (`BONUS_GoldBagsRansom`, subtype `0x17`): credits campaign purse gold (`FUN_00450b60(1, amount)`), where `0x4a7b30` maps `value 1..=5` → `100 / 500 / 1000 / 2500 / 5000` (other values literal).
  - `10` (`BONUS_FourLeavedClover`), `11` (`BONUS_Shield`), `12..=18` (`RELIC_*` → relic index `0..=6`).
  - `BonusSystem::drain_action_effects()` exposes a second queue independent of `drain_events()` (consumed by `ScriptRuntime::bonuses_taken`, which also credits `AddMoney` to `host.purse`).

### 6a. Who may take a bonus (playtest fix) [bin]
- Bonus vfunc `+0x6c` = `FUN_004a78c0` ("can take"): a clover (subtype `0xe`) is refused when campaign counter 0 > 9 (cap **10**); then `FUN_004b2420`: a bonus without an inventory item (`FUN_004a7240` → 0: gold, clover, shield, relics) is always allowed; an item only when the hero has its slot (`FUN_0049d4f0`, profile slots `+0x48..`, item 13 falls back to 14) **and** room (`FUN_0049d5e0` max − vfunc `+0xe4` count > 0).
- Pickup (PC dispatcher `0x497982`, jump tables `0x49b0dc` / `0x49b0c0` on subtype − 7): the default case `0x497b0b` calls `FUN_0049fbf0(item, 1)`: the taker gets `min(room, amount)`; if amount > room the element **stays** with `amount − room`, else it is removed. Only the taker gets anything (the old engine party fallback was wrong).
- Engine: `Scene::can_collect_bonus` / `Scene::pick_up_bonus` (`actions/items.rs`); `order_collect_bonus` refuses heroes that cannot take it; arrivals of walk-to-collect orders go through `BonusSystem::take_arrivals` → `pick_up_bonus`; a partial take keeps the element (`BonusSystem::leave_rest`, the value is saved). The cursor shows `Cancel` instead of `Interact` over a bonus the first selected hero cannot take **[inf]** (the vfunc `+0x6c` caller for the cursor was not traced).

### 6b. Four-leaved clover (`BONUS_FourLeavedClover`, kind 10, subtype `0xe`) [bin]
- Pickup `0x497989`: `FUN_00450b60(0, value)` adds to campaign counter 0 (`campaign+0x94`; `FUN_00452030(0)` reads it), element removed. Refused at 10.
- Use: PC health-damage vfunc `+0xbc` (`0x49fa20`): when the blow ≥ current health, the hero is not already lucky (`+0x600` → `+0x16`, `FUN_0049f510`), is **named** (vfunc `+0xf8` → profile `+0x35`: Robin, RobinTown, LittleJohn, Tuck, Stuteley, Will, Marian; not the MerryMen) and clovers ≥ 1: set lucky, health 5 (`+0xd4`), KO 300 (`+0xdc`; `0x49b9c0` pins KO at 300 while lucky), three FX (`FUN_005492a0(3, self, i)`), `+0x44(3)`, clovers − 1 (`0x49fb6a`). While lucky, lethal damage is ignored. So the clover is not a revive: it turns a death into a KO that lasts for the rest of the mission.
- Mission end: `FUN_004e3260` → `FUN_004a05a0`: flag cleared, KO 0, sound 0x13, health 50.
- Engine: `Scene::clover_saves` (hook in `on_hero_hit`), `BonusSystem::{clovers, lucky}` (mission save v10), `Campaign::clovers` (campaign text save `clovers = N`, carried into the mission by `main.rs`, absorbed by `GameFlow::absorb_script`), `Scene::restore_lucky_heroes`, HUD getter `Scene::clovers()`.
- **[inf]/open**: a teammate reviving a lucky hero is allowed (the flag drops when he is up); the "Oh! Quelle chance!" string (`0x6aab64`) and the HUD readers of counter 0 are not traced (`0x54c800` is the mission-select money window, not the HUD); the engine does not call `restore_lucky_heroes` at mission end yet (hero health is not carried between missions).

## 7. Doors, mechanisms, info scrolls, beggars (playtest round, 2026-12)

- **`SetDoorActivation` #191** (`FUN_005787f0`) **[obs]**: writes `*(door+0xac)+0x34`, the activation flag of the door's
  0x5c-byte trigger sector (built by the FARM loader `FUN_0051b2a0` via `FUN_0057ed80`, back-pointer `+0x58`,
  registered by `FUN_004e8bd0`; only when the door poly has points, `FUN_00610f30`). Door traversal `0x51abe0`
  never reads it → **not a passability switch**. Engine: `PatchSystem::set_gate_open` only records it.
- **Patch toggle** `FUN_0054fe10` (call `0x54fe3d`) **[obs]**: per owned door only `FUN_0051b660` = swap lock
  flags `+0x8c..8f` ↔ `+0x90..93`; never enables/disables a door. Fixes H02's prison tower (gates 81/83, test
  `h02_prison_tower_interior_reachable`).
- **Door / padlock cursor** **[inf]**: only doors with a drawn frame poly (the ones with a trigger sector) are hot,
  hit-tested point-in-poly (`Scene::door_at`). The 120 poly-less kind-0 connectors (open doorways, bridges) show no
  door icon. Padlock = `!is_door_open_for_pc` (flag set of the current patch state).
- **BOOM map-file targets** **[obs]**: anchored at `pos − anchor` like characters (Emb `chariot05` wreck lands on
  the road at origin (0,378); drawbridge rope/mechanism targets hang from their frames).
- **Mechanism / rope (`0x0002`, `ActivatedBySword`)** **[inf]**: hero order switch `FUN_00464b20` plays each order id
  as its animation (`FUN_005b86b0(order, path, id, …)`); 0x70 has no own case (default `LAB_00466c6a`). The engine
  plays anim 112 once on interaction (`Scene::play_hero_action`, `TargetInteractKind::hero_action`); only Robin's
  `.rhs` has 112, others just fire the trigger.
- **Info ("red") scrolls** **[obs]**: ~50 IsTaken handlers (H03/H04/H07/H09/H10/S01/Str01/Str03 …) have **no text**:
  `RecordScrollCameraTo(enemy)`, `RecordTimer`, `RecordUnBlip(enemy)`, `RecordJumpCameraTo` back. `UnBlip`
  (`FUN_00570e70`) calls vfunc `+0x34`; soldier `0x677ff4+0x34 = FUN_00487ce0` → `FUN_005bd8b0` toggles `+0x194`
  so `FUN_005b5e00` picks sprite resource `+0x160` instead of `+0x15c`, then clears `+8`. `Characters/Blip00.rhs`
  is a grey silhouette set. **[unk]** which resource is the blip one (likely: blipped actors draw/show as the
  `Blip00` silhouette until unblipped, or the reverse); engine only records `blipped`. `RecordSpeak`
  (`FUN_00572ef0`) **[obs]**: element 0x92, param 0xf = NPC bark id (< 0x78), 0x10 = 0xc — a voiced bark, no text.
- **Beggars** **[partial]**: beggars (civilian `kind == 4`, `FUN_00470ca0`) carry their info scroll via
  `AttachScrollToNPC` #233 (H01: actor 53 ← scroll 113). `FUN_0040dbe0` = random begging barks (0x62/0x5b/0x57
  when `+600 == 0x79`). `FUN_00483160` (actor context-action filter, param 3 = 0x10) admits a kind-4 beggar for a
  hero passing vfunc `+0xf8` (named hero). **[unk]**: the give-money order id, cost, and how the scroll is handed over.
- **Silver Arrow (H07_Not_MK) start** **[obs]**: `InitializePCs` does `SetInvisible(Robin 282, 1)` (#180,
  `FUN_00579760` "HollowMan": human `+0x23e`) and `SetPosture(Robin, 100)` (`FUN_005763e0` case 100:
  `FUN_0046bcf0(0x17, 0)` + element 0xf). The engine stores `Entity::invisible`/`posture` but AI perception reads
  neither → Robin is seen at once (AI side).

---

## Open questions

- **Scrolls**: `SKRO.flag` (`0`/`1`) and `b16f` (`0`/`1`) exact semantics (`FUN_004ba7a0(1)` when `flag != 0`); `AttachScrollToNPC` (#233) visual/drop behavior; 7 `SKRO` entries have `script = None` (the 23 `Sherwood.rhm` scrolls are scripted by `sherwood.scb`).
- **Carts**: RAIL opcode `0x82 <f32>` (`8.0`) and trailing `u16` (`1`/`2`) exact meaning in `RHelementmobile.cpp`; `TING.u` (`3`) meaning; `pos_a` / `pos_b` (always `None` in shipped data).
- **Patches**: `TUPO.frames` (`1, 3, 5, ...` on `pixel_vert` trap/hole patches in `Croisement01..03`) vs `STAT` `switch_holes` (`hole.id` bitmasks); `b4` (`(1, 0)` vs `(0, 1)` on 4 gate patches in `leicester`/`lincoln`/`nottingham`) exact role; third animation group (`150`) on 3-group traps/mechanisms.
- **AI / Scripts**: `crate::ai` needs to query `Scene::is_in_bush` and `Scene::active_sight_obstacles` (or patch obstacle flags); `script/runtime.rs` needs to forward `ActivatePatch`/`DeactivatePatch`/`SetDoorActivation`/`Record*MobileElement` and `IsTaken` to `Scene::world`.
