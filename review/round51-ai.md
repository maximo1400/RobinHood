# Round 51: review of commits f1840971 (guard search / shot / attention) and d5b3590 (patrols)

Status: **done**. The reviewing agent ran out of quota before the last checks; the main thread ran them and merged.

## Scope

- `f1840971`: attention ranks (`ai::attention`), arrow-hit reaction (`EVENT-GET-ARROW` 0x20), searcher running between stops and arrival look pruning (save v33).
- `d5b3590`: patrol event relay (`FUN_0044d750`), patrol groups (`FUN_0041ac50`), two-file formation on chief's trail (`FUN_0041a530` / `FUN_00551530` / `FUN_0041be60`), waypoint commands `0xe..=0x10`, natives 218/219 (save v35).

## Confirmed bugs and fixes

1. **Removed, netted, wasp-stung, or indoor chief leaves patrol men frozen in `WAITING` / `GOTOCHIEF` forever (`engine/src/ai/patrol.rs`)**
   - **Cause**: `behave_patrol` (`WAITING` timeout) only checked `matches!(c.main, DEFAULT | WONDERING) && !scene.npc_disabled(cs)`. A removed chief (`hidden = true`), a chief permanently inside a building (`climb.inside`), or a netted/wasp-stung chief (`WONDERING, UNDER_NET | WASP_IN_ARMOUR`) satisfies that predicate, so his men reset `WAIT_TICKS` forever. Likewise, a man in `g.absent` (left behind when `GOTOCHIEF` walked to a moved chief's old spot) was never checked for membership in `patrol_men(c)` and stayed in `WAITING` forever; `GOTOCHIEF` also kept walking to a gone/disabled/netted chief and entered `WAITING`, and `patrol_duty` did not reject a netted chief.
   - **Confirmed by**: patrol hunt (`patrol_chief_removed` failed on 10/10 patrols across `S02_Lei_MP`, `H03_Der_MK`, `H07_Not_MK`, `H12_Not_MP`) and `ai::tests::patrol_men_recover_when_chief_removed_netted_indoors_or_stationary`.
   - **Fix**: added `chief_able(scene, c)` (`!npc_disabled && outdoors && !WASP_IN_ARMOUR && !UNDER_NET`); `WAITING` now requires `chief_able` and `patrol_men(c).contains(&i)`; `GOTOCHIEF` exits to `go_to_post` when `!chief_able` or chief left sight on arrival, and re-paths if chief moved > 20 px while still seen; `patrol_duty` requires `chief_able`.

2. **Stationary / stopped patrol chief never re-admits `g.absent` men (`engine/src/ai/patrol.rs`)**
   - **Cause**: `patrol_tick` returned early when `n.path.is_none()` or `g.stopped` before running the `absent -> men` rejoin loop. When a stationary officer (`path = None`, `ONPOST`, e.g. `H12_Not_MP` `npc[40]`) finished an alarm before his men, `regroup` moved all his men into `g.absent` (`g.men = []`); when they returned to within 42–60 px (`GOTOCHIEF` -> `WAITING`), `g.men` remained empty permanently, breaking relay and officer dispatch.
   - **Confirmed by**: patrol hunt (`patrol_alarm_reform` failed on `H12_Not_MP` `npc[40]`: 3 men in `sub=0x18` with `in_men=false`) and `ai::tests::patrol_men_recover_when_chief_removed_netted_indoors_or_stationary`.
   - **Fix**: gated only trail recording and `patrol_coordinate` on `!g.stopped && n.path.is_some() && transit.is_none() && shaft.is_none()`, allowing the 8-tick `absent -> men` rejoin loop to run for calm stationary/stopped chiefs too.

3. **Combat-locked shot patrol soldier/chief drops his own relayed `EVENT-GET-ARROW` (`engine/src/ai/patrol.rs`)**
   - **Cause**: `deliver` checked `self.npcs[j].locked` instead of `self.npcs[j].locks & LockOwner::Script as u8 != 0`. A surviving arrow hit sets `LockOwner::Combat` (`locked = true`, `script_watch = None`) via `Scene::freeze`; `stimuli` dispatches `Shot` through `handle_event` -> `relay` -> `deliver(victim, Shot)` -> `queue_event`, which sees `script_watch = None` and silently drops the event.
   - **Confirmed by**: `ai::tests::shot_patrol_soldier_with_combat_lock_reacts_to_arrow`.
   - **Fix**: `deliver` now queues only when `locks & LockOwner::Script as u8 != 0`, matching `stimuli`'s arrow-hit and blow handling.

4. **Relayed `LookThere` pulls fighting/searching patrol men out of combat, and `call_look_there` bounces back through the chief N times clobbering `last_event` (`engine/src/ai/mod.rs`, `engine/src/ai/patrol.rs`)**
   - **Cause**: `handle_event` set `open = true` for `QueuedEvent::LookThere` in every main state, so a calm chief relaying `LookThere` yanked patrol men already in `ATTACKING` (`SWORDFIGHT`), `FLEEING`, `MENACING`, or active `SEEKING` into `(WONDERING, WONDERING_WATCHING)`. Additionally, `engage` / `on_body_seen` called `call_look_there` before changing `main`, bouncing `LookThere` back through the relaying chief once per nearby subordinate (clobbering `last_event[chief]`, e.g. overwriting `Body(b)`).
   - **Confirmed by**: `ai::tests::relayed_look_there_does_not_interrupt_fighting_man_or_clobber_body_repeat`.
   - **Fix**: restricted `handle_event` (and `call_look_there`) for `LookThere` to `DEFAULT | WONDERING | SEEKING_JUST_WATCHING | SEEKING_JUST_WATCHING_SIDEWARDS`; tracked transient `active_relay` so `call_look_there` skips bouncing back through the chief currently relaying a primary event, and deduplicated per-patrol relays within a single `call_look_there` call.

5. **Netted/wasp-stung/disabled observer in `patrol_sees` & `relay`, and empty-men chief `last_event` poisoning (`engine/src/ai/patrol.rs`)**
   - **Cause**: `patrol_sees` did not check `npc_disabled(i)` or view-mode-0 (`WASP_IN_ARMOUR | UNDER_NET`), and `relay` did not reject `WASP_IN_ARMOUR | UNDER_NET` on `k` (letting a netted chief intercept/swallow his men's events). Also, when subordinate `i` relayed to a chief `k != i` whose `g.men` was empty, `relay` wrote `ev` to `last_event[k]` before returning `false`, causing `k` to ignore `ev` on the same tick even though `k` never reacted.
   - **Confirmed by**: `ai::tests::patrol_men_recover_when_chief_removed_netted_indoors_or_stationary` and `ai::tests::woken_body_is_noticed_again_and_empty_chief_last_event_not_poisoned`.
   - **Fix**: checked `npc_disabled` / `WASP_IN_ARMOUR | UNDER_NET` in `patrol_sees` and `relay`; when `men.is_empty()`, recorded `last_event[i]` instead of `last_event[k]`.

6. **Woken/freed comrade downed a second time ignored due to stale `Body(sprite)` in `patrols.last_event` (`engine/src/ai/mod.rs`)**
   - **Cause**: `forget_known(sprite)` removed `QueuedEvent::Item(sprite)` from `patrols.last_event`, but left `QueuedEvent::Body(sprite)`.
   - **Confirmed by**: `ai::tests::woken_body_is_noticed_again_and_empty_chief_last_event_not_poisoned`.
   - **Fix**: `forget_known(sprite)` now removes both `Item(sprite)` and `Body(sprite)` from `patrols.last_event`.

7. **Script-held `queue_event` replayed replaced events out of FIFO order and dropped `relayed = true` on duplicates (`engine/src/ai/mod.rs`)**
   - **Cause**: replacing an older event of the same kind overwrote `q[k]` in place instead of moving it to the back; duplicate `View`/`Body`/`Item` returned early without OR-ing `relayed`.
   - **Confirmed by**: `ai::tests::script_queue_preserves_order_and_relayed_flag`.
   - **Fix**: `q.remove(k)` + `q.push_back(...)` on replacement; `slot.relayed |= relayed` on duplicate `View`/`Body`/`Item`.

8. **`patrol_coordinate` interrupted a separated man's walk back to post every 8 ticks when `at` was unreachable (`engine/src/ai/patrol.rs`)**
   - **Cause**: `patrol_coordinate` halted and set `ENROUTE`/`RUNNING` before calling `go_to`, then called `resume` on failure, halting a `GOTOROUTE` (`posted = true`) man every 8 ticks.
   - **Confirmed by**: `ai::tests::patrol_men_recover_when_chief_removed_netted_indoors_or_stationary` (case 6).
   - **Fix**: only commit formation state after `go_to` succeeds, and only call `resume` on failure when already in a patrol formation substate (`ENROUTE | WAITING | RUNNING | GOTOCHIEF`).

9. **`regroup` permanently dropped temporarily indoor/hidden squad men from `g.absent` (`engine/src/ai/patrol.rs`)**
   - **Cause**: `regroup` only pushed non-present squad members to `g.absent` when `self.outdoors(scene, j)` was true. A man temporarily inside a building (`climb.inside == true`, e.g. searching a house) or revealed later by a script was dropped from both `g.men` and `g.absent`, so `patrol_tick` never re-admitted him when he came back outdoors.
   - **Confirmed by**: `ai::tests::patrol_men_recover_when_chief_removed_netted_indoors_or_stationary` (case 5).
   - **Fix**: keep all non-dead non-present squad members in `g.absent` (matching `[bin]` `FUN_0041ac50`), and skip trail recording in `patrol_tick` when `g.men.is_empty()`.

10. **Posted guard `GOTOROUTE` arrival wasted 1 tick in `at_waypoint` before snapping to `ONPOST` facing (`engine/src/ai/mod.rs`)**
    - **Cause**: `behave` for `sub::GOTOROUTE | sub::ENROUTE` always called `at_waypoint` on arrival; for posted guards (`n.posted == true`, `n.path == None`) `at_waypoint` returned immediately without transitioning, leaving the guard idle at `home` in `GOTOROUTE` facing his walk direction for an extra tick until `head_to_waypoint` called `resume`.
    - **Confirmed by**: `wake_sees` trace on `H03_Der_MK` `npc[66]`, `H12_Not_MP` `npc[42]`, `Str01_Lin_EC` `npc[76]`/`npc[85]` (all 4 already at exact `home` coordinates in `sub=0x9`).
    - **Fix**: call `self.resume(scene, i)` immediately on arrival when `self.npcs[i].posted`.

## Checked and found fine

- **Save/load (v33, v34, v35)**: `Ai::attention`, `QueuedEvent::Shot`, `Projectile::origin`, `Stimuli::arrow_hits`, `Ai::patrols`, `Queued::relayed`, and `Mover::speed` all serialize/restore cleanly and deterministically across formation walks, relayed script queues, searches, and arrow-hit runs; v33 (no header CRC) and v34 (with header CRC) mid-mission saves restore and reform patrols on the next step (`save::tests::save_load_patrol_relay_search_shot_and_v33_v34_compat`). No save format change needed (remains v35).
- **Mission patrol hierarchy**: audited all 39 shipped missions; 19 missions have patrols (0 nested chief cycles).
- **Per-tick performance on patrol-heavy missions** (measured over 1000 ticks after 100-tick warmup, release build):
  - `S01_Not_VL` (8 patrols, 23 men, 128 NPCs): avg 670 µs/tick (`t%8==0`: 713 µs, other: 663 µs; +6 µs/tick amortized).
  - `H09_Not_VL` (7 patrols, 20 men, 139 NPCs): avg 992 µs/tick (`t%8==0`: 1064 µs, other: 981 µs).
  - `S02_Lei_MP` (7 patrols, 30 men, 92 NPCs): avg 397 µs/tick (`t%8==0`: 681 µs, other: 355 µs).
  - `Str03_Yor_MK` (5 patrols, 16 men, 209 NPCs): avg 969 µs/tick (`t%8==0`: 1279 µs, other: 923 µs).
  - `H10_Yor_VL` (5 patrols, 17 men, 120 NPCs): avg 674 µs/tick (`t%8==0`: 938 µs, other: 634 µs).
  - `H02_Not_EC` (3 patrols, 20 men, 138 NPCs): avg 1528 µs/tick (`t%8==0`: 1986 µs, other: 1461 µs).
  - `H07_Not_MK` (2 patrols, 8 men, 185 NPCs): avg 1655 µs/tick (`t%8==0`: 1507 µs, other: 1675 µs).
  - `Tac02_FoB_EC` (2 patrols, 22 men, 77 NPCs): avg 1953 µs/tick (`t%8==0`: 1936 µs, other: 1954 µs).
  - All are well under 2 ms/tick (40 ms tick budget, >20× headroom); `patrol_sees` also now avoids allocating a cart `Vec` when `carts` is empty.
- **Search / attention / arrow-hit logic (`f1840971`)**: `arrive_at_seek` back-direction pruning, `SEEK_FLAG_WALK` run/walk distinction, `attends` gating, `shot_guess`, and `behave_shot` transitions are clean and match `notes/ai.md`.
- **Formation geometry (`places`)**: `segment_free` with `(half.0 + PLACE_REACH, half.1 + PLACE_REACH)` pulls files in (1.0, 0.6, 0.3, 0.0) in narrow passages and keeps places inside the chief's walk area.

## Hunt harness & verification

- Merged with the abilities round: 639 + 29 tests pass; `--hunt` 39 missions, 1972 guards, 56 patrols, 0 issues; `--seeds 1,2`, `--campaign` and `--abilities` without failures.
