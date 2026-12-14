# Round 54: review of commits 1d426f7, 30fcaf4, f4a546e and 1508c07

Status: **done**.

## Scope

Reviewed real gameplay defects, cross-feature interactions (raised ground, stairs, walls, buildings), performance/stutter, and save/load determinism across:

1. `1d426f7`: `Scene::pursue` and `EVENT-STOP`, guards drawn into a sword fight, archers bending over parapets, save v36.
2. `30fcaf4` (Round 53 B): ground heights (`Ai::prism_under` / `lift_in`), unrevealed shadow guards not seeing heroes, crouched approach, `Ai::archer_lost_sight`, teammates letting arrows pass.
3. `f4a546e` and merge `1508c07` (Round 53 A): `actions/shoot_walk.rs`, `formation.rs`, V + right click queue, double left click to unselect, line drag, lowering the shield.

## Confirmed defects and fixes

1. **Friendly archers target heroes in `Ai::archer_lost_sight` (`engine/src/ai/archery.rs`)**
   - **Cause**: After waiting `OBSERVE_TICKS` (50 ticks) with a lost target, `archer_lost_sight` scanned `scene.actions.heroes` without checking `self.npcs[i].role == Role::Guard`. In forest ambush missions (reproduced in `Emb01_FoA_EC` with `SDMD MerryManBow`), a friendly archer who lost sight of an enemy guard switched `target` to Robin Hood instead of resuming duty.
   - **Fix**: Gated the `scene.actions.heroes` scan in `Ai::archer_lost_sight` on `self.npcs[i].role == Role::Guard`.
   - **Check**: `ai::tests::friendly_archer_lost_sight_does_not_target_heroes`.

2. **Enemy archer trapped in an infinite 50-tick loop on a crouched hero behind low cover (`engine/src/ai/patrol.rs`)**
   - **Cause**: `Ai::sees_around` always tested `t[2] + TARGET_HEIGHT` (45 px) regardless of target posture, whereas `Ai::visibility` uses `TARGET_CROUCHED` (25 px) or `TARGET_LYING` (2 px). When a crouched hero hid behind a 26–44 px sight obstacle, `visibility` returned `0.0` while `sees_around` returned `true`, so `archer_lost_sight` reset `lost = 0` every 50 ticks forever without shooting or searching.
   - **Fix**: Updated `Ai::sees_around` to add `TARGET_LYING` when `scene.is_down(target)`, `TARGET_CROUCHED` when `scene.crouched(target)`, else `TARGET_HEIGHT`.
   - **Check**: `ai::tests::archer_lost_sight_respects_crouched_cover`.

3. **Cross-layer `Scene::pursue` engages a wall guard through solid walls/floors (`engine/src/actions/mod.rs`)**
   - **Cause**: `Scene::pursue` treated `area == target_area || !moving` as arrived without checking vertical separation. A hero on ground level (`z = 0`) beneath a walking wall guard (`z = 160` in `H09_Not_VL`) satisfied `near && !moving`, swinging at empty air and pulling the wall guard into `sub::SWORDFIGHT` (`0xa0`) through 160 px of wall (`Game.exe` `FUN_0047c600` requires same area or height difference `<= 40 px`).
   - **Fix**: Required `area == target_area || (!moving && (self.foot3(h).2 - self.foot3(target).2).abs() <= 40.0)` in `Scene::pursue`.
   - **Check**: `actions::combat_tests::pursue_does_not_engage_guard_across_wall_height`.

4. **Crouched bow hero on raised ground fails to stand up before walking and cancels the shot on arrival (`engine/src/actions/mod.rs`, `engine/src/actions/shoot_walk.rs`)**
   - **Cause**: `Order::Shoot` pushed `stand(&mut steps)` *after* `Step::Approach` instead of before it (contradicting Round 53 B1: "Sword and bow still stand up first"). When a crouched bow hero with 250 range (reproduced with Lady Marian on raised ground `z = 104.7` in `H09_Not_VL`) shot an out-of-range guard below, `firing_spot` chose a stop for standing aim height (`q.2 + 25.0`), Marian crouch-walked to it, arrived still crouched (`arrow_aim` = `q.2 + 10.0`, 4.64 px shorter downhill bonus), failed `target_in_bow_range`, re-sampled the same spot (`order_move_into` returned 0), and cancelled the shot. Additionally, `approach_shot` stored raw `goal` and checked exact `p.pos != ap.goal` rather than the planned path endpoint with 0.5 px tolerance.
   - **Fix**: Moved `stand(&mut steps)` before `Step::Approach` in `Order::Shoot`; in `approach_shot`, stored `m.path.last().map_or(goal, |p| p.pos)` and matched with `> 0.5` tolerance like `pursue`/`approach_to`.
   - **Check**: `actions::combat_tests::crouched_bow_hero_on_raised_ground_stands_up_and_shoots`.

5. **`firing_spot` discards valid spots on sloped ramps and raised-ground edges (`engine/src/actions/shoot_walk.rs`)**
   - **Cause**: The 2-iteration height-refinement loop (`for _ in 0..2`) executed `if (q.2 - z).abs() > 1. { z = q.2; continue; }` on both iterations. On sloped projection prisms (1,036 across the levels, e.g. Leicester bridge ramp `S02_Lei_MP` area 16) or courtyard edges where shifting screen `y` by `-z` changed `q.2` by `> 1 px` again, both passes `continue`d and exited without evaluating the true lifted position `q`.
   - **Fix**: Only refine and `continue` on `iter == 0`, keeping the first pass's `(area, p, q)` as a fallback if `iter == 1` fails to resolve or pass validation.
   - **Check**: `actions::combat_tests::shoot_walk_finds_spot_on_sloped_ramp`.

6. **V + double right-click (run) and already-at-destination queued moves abort the rest of the queue (`engine/src/actions/quick.rs`, `engine/src/main.rs`)**
   - **Cause**: Holding V and double right-clicking `B`, then V + right-clicking `C` (reproduced in `H02_Not_EC`) appended both `Move { B, run: false }` and `Move { B, run: true }` ahead of `C`. On arriving at `B`, `Move { B, run: true }` called `order_move` which returned `0` (already at `B`), causing `run_quick_command` to return `false` and `quick_actions.abort(hero)` to drop `C`. Also, `V + right-drag` sword gestures ran before `self.sel.append = self.sel.queue_held`.
   - **Fix**: Upgraded a matching queued `run: false` `Move`/`MoveInto`/`Door` to `run: true` in place in `QuickActions::append`; treated an already-at-destination `Move`/`MoveInto` (`<= 4 px` on the same area, not down/netted) as completed in `run_quick_command`; set `self.sel.append = self.sel.queue_held` before handling right-drag sword gestures.
   - **Check**: `actions::quick::tests::append_upgrades_double_click_walk_to_run_in_place` and `tests::clicks::round54_formation_v_queue_and_shield_fixes`.

7. **Line-drag formation: per-frame pathfinding stutter, downed heroes breaking the whole group, and wall-walk spots dropping to layer 0 (`engine/src/formation.rs`, `engine/src/main.rs`)**
   - **Cause**: (a) `draw_orders` called `formation::line` every frame without caching — measured 14.2 ms/call on `H02_Not_EC` with 5 heroes over unreachable ground, risking frame drops at 60 FPS; (b) `formation::line` tested `can_walk_to` for every selected hero including downed/netted heroes (which `scene.heroes()` / Select All includes), returning `None` (red line) for the whole group; (c) dragging along an elevated wall (`layer > 0`) near the parapet edge snapped spots 6 px off the edge onto ground `layer 0` via `nav.resolve(..., None, 28)` instead of keeping them on the wall.
   - **Fix**: Cached the line-drag preview in `Selection::line_preview` (keyed by selection, hero feet, start, rounded end, and `tick / 25`); filtered `formation::line` to able heroes (`!hero_down && !hero_netted`); when the drag starts on `layer > 0`, tried all offsets on that elevated layer before falling back to other layers.
   - **Check**: `tests::clicks::round54_formation_v_queue_and_shield_fixes` and `tests::clicks::paused_formation_ground_click_queue_and_shield`.

8. **Shield lowered immediately in QuickAction plan mode and on failed move/door orders (`engine/src/main.rs`, `engine/src/actions/shield.rs`)**
   - **Cause**: `arm_slot` and `arm_hero_slot` called `lower_active_shield` even when `quick_actions.planning().is_some()`, immediately dropping Will's live shield when trying to plan a shield QuickAction. Also, `plan_each` and `run_quick_command` called `prepare_walk_order` (`lower_shield`) *before* `order_move` / `order_through_door` / pickup orders ran, lowering a raised shield even when the click targeted unreachable ground or a locked door.
   - **Fix**: Gated `lower_active_shield` on `self.quick_actions.planning().is_none()`; made `Scene::drop_shield` public and only dropped/lowered a raised shield after the walk, door, or pickup order actually succeeded.
   - **Check**: `tests::clicks::round54_formation_v_queue_and_shield_fixes`.

## What was checked and found fine

- **Parapet-bent archers (`1d426f7`)**: `bends_over`, `npc_bend`, `npc_unbend`, `hold_bent`, `straighten_archers`, `BOW_SHOOT_DOWN` 20 px forward `bow_point`, and `HitPosture` coverage match `Game.exe` (`FUN_004334b0`, `0x42740c`, `FUN_0046e2e0`). Verified `npc_busy` gates `behave` during `BOW_STRAIGHTEN` -> `BOW_RELAX` -> `BOW_PUT_AWAY`, so `hold_bent` cleanly resumes duty without falling into `archer_lost_sight`.
- **`EVENT-STOP` (`1d426f7`)**: `on_event_stop` and `SEEKING_GOT_STOP_EVENT` (100 ticks -> `WONDERING_LOOKING_1`) respect locked, off-duty, script-driven, and fighting NPCs and survive save/load cleanly.
- **Ground heights & patches (`30fcaf4`)**: Audited all 39 missions. `Ai::prism_under` matches `FUN_0057d800` (3405/3408 actors); the 3 patched `WOAW_PROJECTION` obstacles with walk areas (`S02_Lei_MP` / `H04_Lei_VL` patches 1, 8, 10) correspond to drawbridge/tower areas at `z = 50` whose access is gated by the same patch's doors, so keeping them in `area_prism` is right.
- **Unrevealed shadow guards (`30fcaf4`)**: `Ai::reveals` is set on every `ScriptRuntime::step_scene`, `DecodedSave::restore` syncs `scene.set_blipped(si, e.blipped)` before tick 1, and difficulty reveal multipliers (`1.3 / 1.0 / 0.7`) use `eye_point`.
- **Dead bodies noticed again (`30fcaf4`)**: `forget_body` clears `n.known` when a knocked-out NPC is killed (including via `Order::Finish`), while preserving patrol `last_event` semantics.
- **Teammates letting arrows pass (`30fcaf4`)**: `lets_arrow_pass` uses `Projectile::origin` (already serialized in save format), respects `v != p.target`, and skips hostiles and civilians.
- **Crouched approach for non-bow melee/body orders (`30fcaf4`)**: `Punch`, `Strangle`, `Tie`, `Finish`, `Carry`, `Search`, `Pickpocket`, `Revive`, and `Heal` sneak up crouched and stand up at the victim (`Search` stays crouched when `SEARCH_BODY_CROUCHED` is present). Crouched heroes move slower than a walking guard at long range, matching `Game.exe`.
- **Double left click to unselect & Heal portrait click (`f4a546e`)**: Separate `ground_clicks` tracker is properly cleared on HUD/key/right-click/popup/drag events; single left click never unselects; portrait Heal cursor and click routing work cleanly.
- **Anti-aliased strokes (`f4a546e`)**: `render/stroke.rs` clamps loop bounds to canvas output dimensions and restores canvas color and blend mode.
- **Save/load determinism & v35 -> v36 compatibility**: Added `save::tests::save_load_round51_and_53_behaviours_and_v35_compat` testing full save/load round-trips (bit-for-bit identical 100 ticks later) in the middle of `shoot_walk`, crouched approach, `EVENT-STOP`, `archer_lost_sight`, parapet-bent archer, `V + right click` playback queue, scripted blipped shadow guards, and v35 -> v36 migration. No save format bump was required (stays v36).

## Verification

All checks run from `engine/`:

- `cargo build --release`: passed, 0 warnings.
- `SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy cargo test --release`: 668 lib + 33 bin passed, 0 failed.
- `target/release/rhsmoke --seeds 1,2`: 78 runs, 0 failed.
- `target/release/rhsmoke --campaign`: 1 run, 0 failed (23 missions won, 30 HQ visits, 55 levels loaded, 27 save round trips).
- `target/release/rhsmoke --hunt`: 39 missions, 1972 guards, 56 patrols, 3997 links, 290 pickups, 0 issues.
- `target/release/rhsmoke --abilities`: 39 missions, 7281 checks, 0 issues.
- `SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy cargo test --release --bin rhviewer mission_clicks -- --ignored`: passed.

Not verified interactively on a live GPU display (all SDL UI/click checks ran headless under `SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy`).
