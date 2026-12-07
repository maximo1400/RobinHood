# Round 27–29 Review

Scope: commits `a18e7df` (Round 27: bark rules, comments options, sound geometry, R26 fixes), `b1b4ecc` (Round 28: profiles, credits, movies, key rebinding, disguise/ambush/headroom), and `d6203d9` (Round 29: patrols through buildings, alms, pixel-exact picking, leg-up get-off push, HUD plan/objectives buttons).

## Evidence

| Check | Result |
|---|---|
| `cargo test --release -- --test-threads=4` | lib 404 passed, bin 21 passed, 0 failed |
| `cargo run --release --bin rhsmoke -- --seeds 1,2` | 78 runs, 0 failed (52 party-down defeats; `stuck=0`, `savemismatch=0` across all runs) |
| `Game.exe` (`objdump`, read-only) | `0x49bff0..0x49c26c` (PC bark frequency cascading switch and jump tables `0x49c1d8..0x49c269`) |

Checked and found correct:

- **Settings v1–v4 normal migration (`save/settings.rs`):** v1/unversioned `"default1"` migrates to `KeySet::Wasd`; explicit v2 `"default1"` is preserved; v2/v3 files omitting `comments_volume`, `comments_frequency`, or `[custom_keys]` safely take defaults; unsupported versions (`> 4`) are rejected.
- **PC bark frequency tier table (`audio/triggers.rs:266-285`):** verified against `Game.exe` `0x49c029..0x49c0e7` and jump tables `0x49c1d8..0x49c269` — all 10 levels (`0..=9`) and all 32 PC situations match exactly.
- **Sound fall-off and pan over retail zoom (`audio/spatial.rs`, `audio/mixer.rs`):** `ISO_Y_SCALE = 1.7434468`, linear fall-off across `[r0, r1]`, dead-zone linear pan across `[r0, r1]`, and equal-power center-normalized mono panning match `RHsoundgeometry.cpp` within the `0.5..=2.0` zoom range.
- **Single-pixel bank lookup (`formats/bank.rs:113-149`):** `SpriteBank::pixel` is O(1) for paletted frames, O(y) only for raw span-encoded frames whose bounds contain the cursor, normalizes `KEY_TRANSPARENT_ALT`, and matches `decode_565`.
- **Alms coin & prop-pool cleanup (`actions/disguise.rs`, `actions/items.rs`, `world/bonuses.rs`):** `set_beggar_coins` updates both lying and in-flight `Missile::Coin` projectiles within Chebyshev `< 100 px`; hero pickup (`pick_up_bonus`) removes the coin from `actions.items.coins` and releases the prop sprite; soldier pickup (`npc_take_coin`) removes the dynamic bonus drop and syncs `+10` via `npc_money_deltas`.
- **Last-profile delete guard (`save/paths.rs:373-391`, `main.rs:2424-2441`):** `delete_in` refuses deleting the last remaining profile and switches `active_id` + reloads settings/campaign/saves when deleting the active profile.

---

## Findings

### P1-1 — `SAVE_VERSION` was not bumped despite breaking binary changes in Round 29

- **Locations:** `engine/src/save/mission.rs:24`, `engine/src/save/mission.rs:908-918`, `engine/src/save/mission.rs:1024-1038`, `engine/src/actions/disguise.rs:182-183`, `engine/src/actions/disguise.rs:212`, `engine/src/actions/mod.rs:5788`, `engine/src/actions/mod.rs:5818-5821`, `engine/src/actions/mod.rs:6054`, `engine/src/actions/mod.rs:6079`, `engine/src/actions/items.rs:258`, `engine/src/actions/items.rs:1374`, `engine/src/actions/items.rs:1413`
- **Failure scenario:**
  1. A player has a save written by Round 26–28 (`SAVE_VERSION = 13`).
  2. Round 29 added five new binary fields (`Disguises::alms_given`, `Projectile::beggar_ignored`, `Actions::npc_money_deltas`, `Placed::beggar_ignored` on both `ales` and `coins`, and `extra_bonuses` dynamic coin drops) and 32 pooled coin sprites (`ALMS_COIN_POOL`) on missions with Stuteley, while keeping `SAVE_VERSION = 13`.
  3. Loading the old v13 `.rhsav` passes `version != SAVE_VERSION` (`save/mission.rs:177`) and fails mid-stream with a confusing sprite-count mismatch or `BinReader` corruption/EOF error instead of reporting an unsupported save version.
- **Suggested fix:** Bump `SAVE_VERSION` from `13` to `14` (or keep v13 readable via version-gated branches in `Actions::restore`, `Disguises::restore`, `Items::restore`, and `read_world_objects`).

### P1-2 — Profile recovery overwrites `profiles.toml` and lets `create_in` clobber existing `Profile_NNN` folders; legacy migration ignores copy errors

- **Locations:** `engine/src/save/paths.rs:330-359` (`create_in`), `engine/src/save/paths.rs:420-448` (`load_or_create_in`), `engine/src/save/paths.rs:480-514` (`migrate_legacy_profile`)
- **Failure scenario:**
  1. A user has `Profile_000` ("Alice") and `Profile_001` ("Bob", with campaign progress and saves).
  2. `profiles.toml` fails to load (e.g. a future `version = 2`, truncated file, or hand-edit syntax error). `load_or_create_in` (`paths.rs:437-447`) immediately overwrites `profiles.toml` with `ProfileStore::default()` (`next_id = 1`, `profiles = [Profile_000]`) without backing up the old file or scanning `profiles/` for existing `Profile_NNN` directories.
  3. Next time the user creates a profile ("Charlie"), `create_in` (`paths.rs:339-358`) allocates `id = self.next_id` (`1` → `Profile_001`) without checking whether `Profile_001` already exists on disk. It overwrites `Profile_001/settings.toml` and silently attaches Charlie to Bob's orphaned `campaign.toml` and `saves/`. Deleting Charlie later calls `remove_dir_all` on `Profile_001` and destroys Bob's data.
  4. In `migrate_legacy_profile` (`paths.rs:485-513`), every `std::fs::copy` error is ignored (`let _ =`), and `saves/` migration checks `!dst_saves.exists()` at the directory level instead of per-file. Any transient I/O error or pre-existing empty `Profile_000/saves/` leaves legacy saves uncopied while `load_or_create_in` writes `profiles.toml`, permanently skipping migration on subsequent launches.
- **Suggested fix:**
  - When `profiles.toml` exists but fails to parse, rename/copy it to a backup (e.g. `profiles.toml.bak`) and scan `profiles_root` for existing `Profile_NNN` folders to recover entries and set `next_id` strictly above every existing folder ID.
  - In `create_in`, advance `id` past any existing `profiles_root/Profile_{id:03}` folder so an existing directory is never reused or overwritten.
  - Have `migrate_legacy_profile` return `Result<()>`, copy each missing file inside `saves/` (`!dst_file.exists()`), and abort writing `profiles.toml` if a legacy copy fails.

### P1-3 — Patrols inside buildings still run full AI perception and noise reactions while `hidden == true`

- **Locations:** `engine/src/ai/mod.rs:877-945` (`Ai::step`), `engine/src/ai/mod.rs:1354-1427` (`Ai::stimuli`)
- **Failure scenario:**
  1. A patrolling guard (e.g. `H02_Not_EC` path 16 or `S02_Lei_MP` path 4) steps through a `BuildingDoor`, entering the interior with `climb.inside == true` and `sprite.hidden == true`.
  2. `Ai::step` (`ai/mod.rs:878`) lets `climb_inside` NPCs past the `hidden` guard and straight into lines `929-940` (`perceive`, `perceive_bodies`, `perceive_beggars`, `perceive_items`, `perceive_allies`, `check_squad`, `perceive_foes`). Likewise, `Ai::stimuli` (`ai/mod.rs:1357, 1416`) never filters out `scene.sprites[n.sprite].hidden`.
  3. If a hero runs, whistles, punches, or fights outside near the building, `perception::hear` (which has no wall occlusion) or sight checks fire on the invisible interior guard. `on_hear` / `on_shadow` / `on_view` / noise alerts call `self.halt(scene, i)` (`ai/mod.rs:3353`), which clears the guard's path once the door transit has ended (`climb.transit == None`), leaving an invisible, unclickable guard (`game::on_body` rejects `s.hidden`) alerted or fighting from inside the building. (The regression test `building_door_patrols_do_not_stall` set `s.ai.perception = false`, so it did not exercise this.)
- **Suggested fix:** In `Ai::step`, gate the perception block (`lines 929-940`) on `!climb_inside` so interior patrollers only advance their route/exit through `behave`; in `Ai::stimuli` (`lines 1357, 1416`), skip sprites with `scene.sprites[n.sprite].hidden`.

### P1-4 — Pixel-exact cursor picking's fallback is dead code when `scene.bank` is `None`

- **Locations:** `engine/src/scene.rs:344-351`, `engine/src/game.rs:1401-1421` (`on_body`), `engine/src/scene.rs:225-242` (`sprite_contains_point`)
- **Failure scenario:**
  1. `SpriteBank::open_game(gd)` fails in `Scene::load` (`scene.rs:344`, e.g. `robinhood.bks` missing or `mmap` error), leaving `scene.bank = None`.
  2. Because Round 29 derives `frame_sizes` from `bank` (`scene.rs:348-351`) instead of calling `SpriteBank::frame_dimensions`, `scene.frame_sizes` becomes empty (`Vec::new()`).
  3. In `game::on_body` (`game.rs:1410`), the fallback path calls `sprite_contains_point(s, &scene.frame_sizes, p, tick, PICK_TOLERANCE)`, which returns `false` at `scene.rs:235` whenever `frame_sizes` is empty. The body-box fallback at `game.rs:1413-1420` can never execute, and no hero, NPC, bonus, scroll, or target can be clicked.
- **Suggested fix:** When `SpriteBank::open_game(gd)` fails, fall back to `SpriteBank::frame_dimensions` on `robinhood.dic` to populate `frame_sizes`; in `game::on_body`, also skip `sprite_contains_point` when `scene.frame_sizes.is_empty()` so the feet-based body box actually serves as a fallback.

---

### P2-1 — Hardcoded `Space` and `Tab` handlers shadow custom key bindings; arrow/numpad scroll keys override rebound actions

- **Locations:** `engine/src/main.rs:1227-1246`, `engine/src/main.rs:2483-2494`, `engine/src/input/mod.rs:668-670` (`is_reserved_dik`)
- **Failure scenario:**
  1. In Shortcuts, the user rebinds any action (e.g. `CrouchDown` or `Action1`) to `Space` (`0x39`) or `Tab` (`0x0f`). Neither is in `is_reserved_dik`, so `rebind_slot` accepts it, clears any previous holder (including `StartQuickActions` on `Space`), and saves it to `settings.toml`.
  2. In gameplay, `Event::KeyDown` matches `Keycode::Space` (`main.rs:1227`) and `Keycode::Tab` (`main.rs:1236`) *before* `bindings.action_for(sc)` (`main.rs:1245`), so `Space` still pauses (or `Shift+Space` launches QuickActions) and `Tab` still toggles the walk overlay — the user's bound action silently never fires.
  3. In the camera-scroll loop (`main.rs:2483-2494`), `Right`/`Kp6`, `Left`/`Kp4`, `Down`/`Kp2`, and `Up`/`Kp8` are unconditionally ORed into scrolling even when bound to gameplay actions (e.g. `Default2` binds `Kp2/4/6/8` to hero selection and `Action2`, and `UserDefined` can bind arrows or numpad keys to anything).
- **Suggested fix:** Dispatch `bindings.action_for(sc)` before hardcoded `Space`/`Tab` defaults (or mark `Tab`/`Space` reserved if they are intended to be non-rebindable, and stop binding `StartQuickActions` to `Space`), and only treat arrow/`Kp2/4/6/8` keys as fallback scroll keys when `active_bindings.action_for(sc).is_none()`.

### P2-2 — Canceling Shortcuts after switching presets leaks discarded custom bindings into `self.settings`

- **Locations:** `engine/src/ui/menu.rs:1174-1188` (`BtnAction::ShortcutPreset`), `engine/src/ui/menu.rs:1219-1224` (`BtnAction::CancelShortcuts`)
- **Failure scenario:**
  1. The user opens Options → Shortcuts, rebinds a key (which sets `shortcuts_key_set = KeySet::UserDefined`), clicks a preset button such as `Default1`, and then clicks **Cancel** in Shortcuts.
  2. `BtnAction::ShortcutPreset` (`menu.rs:1180`) already mutated `self.settings.custom_keys = self.shortcuts_keys` directly. `CancelShortcuts` returns to Options without restoring `self.settings.custom_keys`.
  3. Clicking **OK** in Options (e.g. after changing a volume slider) writes the canceled custom key bindings to `settings.toml`.
- **Suggested fix:** Store a working copy `shortcuts_saved_custom: [u16; NUM_ACTIVE_KEYS]` in `Menu` initialized by `init_shortcuts_editor()`, update that draft on `ShortcutPreset`, and copy it into `self.settings.custom_keys` only on `ConfirmShortcuts`.

### P2-3 — Hero `DYING` (`E10`) and `KnockedOut` barks are blocked by the same-tick `Hit` bark, while NPC death and officer alarm barks double-fire and self-interrupt

- **Locations:** `engine/src/audio/triggers.rs:1130-1176` (`ActionEvent::Hit`), `engine/src/audio/triggers.rs:1230-1278` (`ActionEvent::Died`, `ActionEvent::KnockedOut`), `engine/src/audio/triggers.rs:1413-1454` (`try_play_bark`), `engine/src/audio/triggers.rs:683-707`, `engine/src/audio/triggers.rs:846-853`
- **Failure scenario:**
  1. **Fatal/KO hit on a hero:** `ActionEvent::Hit` queues `pc_sit::WOUNDED` (`8`) or `HIT_TAKEN` (`1`) before `ActionEvent::Died` queues `pc_sit::DYING` (`10`) with `flags = BARK_FLAG_INTERRUPT` (without `BARK_FLAG_BYPASS_COOLDOWN`). During `flush()`, the `Hit` bark plays first and sets `hero_global_cooldown_until = tick + 25` (`triggers.rs:1462`), which immediately blocks `DYING` (`triggers.rs:1414`). `KnockedOut` is blocked identically on the same tick.
  2. **Fatal hit on an NPC:** `ActionEvent::Hit` (`triggers.rs:1152-1174`) checks `npc.health <= 0` and queues `SD_DIE`/`CV_DIE`/`VP_DIE` with `BARK_FLAG_INTERRUPT`; `ActionEvent::Died` (`triggers.rs:1242-1262`) then queues the same death bark a second time on the same tick. Because death barks (`30, 85, 110`) have no cooldown (`triggers.rs:301-312`), the second trigger immediately stops the first voice (`triggers.rs:1450`) and replays a second death groan.
  3. **Officer alarm (`SDOF`):** `SD_OFFICER_ALARM` (`67`) is also un-throttled (`triggers.rs:306`), and is queued by both `classify_npc_transition` (`triggers.rs:848`) and `AiEvent::Alert` (`triggers.rs:690`) with `BARK_FLAG_INTERRUPT` on the same tick.
- **Suggested fix:** Skip queueing hit barks in `ActionEvent::Hit` when the target is dead (`health <= 0`), let `ActionEvent::Died` own death barks with `BARK_FLAG_INTERRUPT | BARK_FLAG_BYPASS_COOLDOWN` (and pass `BARK_FLAG_BYPASS_COOLDOWN` for hero `KnockedOut` or skip `Hit` when KO'd on the same tick), and deduplicate `(sprite, global_sit)` triggers within the same tick in `flush()`.

### P2-4 — `Scene::load` re-opens `robinhood.dic` (9.3 MB) and mmaps `robinhood.bks` (565 MB) on every mission load

- **Locations:** `engine/src/scene.rs:344-351`, `engine/src/main.rs:198`
- **Failure scenario:** `main.rs:198` opens `SpriteBank::open_game(&gd)` once for rendering, and `Scene::load` (`scene.rs:344`) opens a second independent `SpriteBank::open_game(gd)` on every mission start, quickload, restart, and campaign transition — re-reading the 9.3 MB `.dic`, reallocating all palette tables, re-validating every frame offset, and creating a duplicate 565 MB `Mmap` of `robinhood.bks`.
- **Suggested fix:** Add `Scene::load_with_bank(gd, mission, bank: Option<Rc<SpriteBank>>)` (or share `Arc<SpriteBank>`), pass the already-opened bank from `main.rs` and `rhsmoke`, and keep `Scene::load` as a thin wrapper for standalone callers/tests.

### P2-5 — Dynamic coin drops (thrown purses and alms) award `coffer_score`, allowing infinite score farming

- **Locations:** `engine/src/script/runtime.rs:546-558` (`bonuses_taken`), `engine/src/world/bonuses.rs:256-272` (`spawn_coin_drop`)
- **Failure scenario:** `spawn_coin_drop` creates dynamic coin bonuses with `kind = COIN_BONUS_KIND (9)` and `value = 10`. When a hero picks them up, `bonuses_taken` (`script/runtime.rs:550-553`) matches `BonusEffect::AddMoney(10)` and unconditionally adds `coffer_score(10)` to `self.counters.coffer_score`. Throwing Robin's purse (`-50` gold → 5 coins) and picking up the 5 coins (`+50` gold, net £0) repeatedly farms unbounded mission score, and alms coins are miscounted as coffer loot.
- **Suggested fix:** Guard the `coffer_score` increment in `script/runtime.rs:552` with `if !scene.world.bonuses.is_dynamic(bonus)`.

### P2-6 — New HUD top-right strip overlaps `PAUSED` at 800×600 (and Clover counter on narrow windows), and `draw_tooltip` panics on narrow windows

- **Locations:** `engine/src/ui/hud.rs:1100-1110`, `engine/src/ui/hud.rs:1142-1168`, `engine/src/ui/hud.rs:1749` (`draw_tooltip`), `engine/src/ui/hud.rs:1778-1792` (`clover_counter_rect`), `engine/src/ui/hud.rs:1854-1878` (`draw_paused_badge`), `engine/src/main.rs:1956`
- **Failure scenario:**
  1. Adding `PlanQuickAction` at `vw - 60` shifted the top-right row out to `Objectives` at `x = vw - 352` (`44×42`, `y = 10..52`). At `800×600` (and any width `< ~864 px`), `Objectives` (`x = 448..492`) overlaps the centered `PAUSED` badge (`x ≈ 320..480`, `y = 14..48`). Below `~570 px` width, `Objectives` overlaps the top-left `Clover` counter (`x = 52..220`, `y = 12..44`).
  2. The SDL window is `.resizable()` with no minimum size (`main.rs:1956`). When the window width is narrower than `bw + 32` while hovering a long tooltip (such as Horn's `"Launch each character's first QuickAction"`, `bw ≈ 350 px`), `hud.rs:1749` calls `.clamp(16, vw - bw - 16)` with `min > max`, panicking and crashing the application.
- **Suggested fix:**
  - In `hud.rs:1749`, guard the clamp upper bound: `let max_x = (vw - bw - 16).max(16); let bx = (self.mouse_pos.0 as i32 - bw / 2).clamp(16, max_x).max(0);` (or clamp to `0..=(vw - bw).max(0)`).
  - When `vw < 900`, drop `PAUSED` below the top button row (`by = 66`) so it clears `Objectives` at `800×600`, and wrap `WalkOverlay`/`Objectives` or enforce a minimum window size (e.g. `800×600`) so top-left and top-right HUD controls cannot collide.

---

### P3-1 — Profile names with `#` are corrupted on reload, and profile score/duration regress across restarts

- **Locations:** `engine/src/save/paths.rs:235-246`, `engine/src/save/paths.rs:554-575` (`decode_profiles`), `engine/src/save/paths.rs:394-416` (`update_active_from_campaign`), `engine/src/game.rs:185-188`
- **Failure scenario:**
  1. `sanitize_profile_name` permits `#`, so `"Robin #1"` is saved as `name = "Robin #1"`. On reload, `decode_profiles` strips comments with `raw.split('#').next()` before quote handling (`paths.rs:555`), yielding `val = "\"Robin"` and corrupting the profile name to `"\"Robin"`.
  2. `GameFlow` initializes `campaign_total_score = 0` and `campaign_total_duration_secs = 0` on every startup (`game.rs:185-188`). Completing a mission after restarting calls `update_active_from_campaign` (`paths.rs:406-414`) with only the new session's totals: `if score > 0` overwrites a higher saved `p.score` down to the single mission's score, and `p.duration_secs.max(duration_secs)` fails to accumulate play time across sessions.
- **Suggested fix:** Only strip `#` comments outside double quotes in `decode_profiles` (or strip `#` in `sanitize_profile_name`), and seed `GameFlow`'s cumulative score/duration from the active `PlayerProfile` on startup and profile switch.

### P3-2 — `decode_settings` skips reserved-key / duplicate validation and leaves omitted `[custom_keys]` slots unbound

- **Locations:** `engine/src/save/settings.rs:94-101`, `engine/src/input/mod.rs:288-305` (`from_dik_slots`)
- **Failure scenario:** A v4 `settings.toml` with a reserved DIK (e.g. `0x01`), duplicate DIK across two slots, or a partial `[custom_keys]` section (e.g. hand-edited to override one key, or migrated when a new action is added) bypasses `rebind_slot`: duplicate DIKs fire both actions in `is_pressed` while `action_for` silently drops the earlier action, and any omitted key remains `0` (unbound) while `has_custom_keys()` returns `true`, leaving all omitted actions unbound.
- **Suggested fix:** When `[custom_keys]` is entered in `decode_settings`, seed `out.custom_keys` from the preset defaults unless explicitly set to `"none"`, reject/clear reserved or unmapped DIKs, and clear duplicate holders consistently with `rebind_slot`.

### P3-3 — Spatial radii collapse at `zoom >= 3.0`, and zero-radius sources pan hard right at `dx == 0`

- **Locations:** `engine/src/audio/spatial.rs:51-76`, `engine/src/audio/spatial.rs:118-126`, `engine/src/audio/mod.rs:220-222`
- **Failure scenario:**
  1. `Audio::set_camera_zoom` (`audio/mod.rs:221`) allows `zoom` up to `4.0`, but `sfx_radii_for_zoom` and `bark_radii_for_zoom` extrapolate `t = 1.0 - z` linearly past `2.0`: at `z = 3.0`, `r1` collapses to `81 px`, and at `z = 4.0`, `(r0, r1)` collapses to `(1.0, 2.0)`, culling nearly every positional sound and bark on screen.
  2. In `attenuate_2d_with_vols` (`spatial.rs:119-122`), if `r0 == 0.0 && r1 <= 0.0` and `dx == 0.0`, `ax < r0` is false and `if dx < 0.0 { -1.0 } else { 1.0 }` outputs `pan = +1.0` (hard right) for a centered sound.
- **Suggested fix:** Clamp `z` in `sfx_radii_for_zoom` and `bark_radii_for_zoom` to `0.25..=2.0`, and handle `dx == 0.0` in `attenuate_2d_with_vols` (`if dx == 0.0 || ax < r0 { 0.0 }`).

### P3-4 — Leg-up `get_off_spot` stalls on collinear edges (`side == 0.0`) and treats open inter-area seams as walls

- **Locations:** `engine/src/actions/legup.rs:110-149` (`get_off_spot`), `engine/src/actions/legup.rs:513-529` (`rider_off`)
- **Failure scenario:**
  1. In `get_off_spot` (`legup.rs:127-132`), if an intersecting edge is collinear with `pos` (`side == 0.0`) or zero-length (`len <= 0.0`), the loop executes `continue` without moving the box. If no other edge pushes the box off that edge, `hits` remains non-empty across all 50 passes and `get_off_spot` returns `None`, leaving the dismounting rider stacked on Little John's feet.
  2. `rider_off` (`legup.rs:513-519`) puts *all* polygon edges of *all* areas on `layer` into `walls` — including open shared boundaries/portals between adjacent walk areas — and orients every normal toward `pos` instead of using polygon-interior wall normals, so dismounting near an open seam treats walkable ground as a wall (or stalls if Little John's feet lie on the seam).
- **Suggested fix:** Exclude degenerate/collinear edges (`len <= 0.0 || side == 0.0`) from blocking convergence (or orient normals from the walk polygon's winding rather than `pos`), and filter out shared open-portal edges between adjacent areas on the same layer.
