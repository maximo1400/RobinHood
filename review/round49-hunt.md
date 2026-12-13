# Round 49: remaining hunt reports and commit 443d870 review

Baseline on merged `main` (`b3d5be9`): `rhsmoke --hunt` checks 39 missions, 1972 guards, 3997 links,
290 pickups, reporting **28 issues** (0 `return_route`, 0 `sight`).

## Part A: cause of every report

| Check | Baseline | Cause | Resolution |
|---|---|---|---|
| `punch_ko` | 14 | **12 real engine bug**: hero stopped at static `PUNCH_REACH = 30` behind a walking guard (patrol or scripted); guard walked > 40 px away during the 10-tick wind-up, causing an infinite whiff/retry loop (`H07` 141, `H09` 115, `H10` 105, `H12` 165, `Tac03` 23/46, `Tac04` 10/22, `Tac17` 20/22/26, `Tac19` 30). **2 harmless script-moved hero**: `H07` 91 (`Arena_80000669::ExitZone` pushes Robin back toward arena center) and `S05` 87 (`eglise_entree_8000004b::EnterZone` pushes non-Robin PCs to `(1064, 500)`). | Engine fix: moving-target melee pursuit (`Scene::approach` / `approach_lead`) + test `punch_pursues_and_lands_on_walking_guard`. Harness notes `punch_script_moved_hero` when `script_moves(&script, h)`. |
| `swordfight` | 9 | **5 fixed by engine fixes**: `H12` 43, `Tac04` 24, `Tac06` 34 (retiring ranged troops; hero stopped at `0.8 * max_reach` and whiffed while `ARCHER_RETIRE` snapped 180° in 0 ticks instead of stepping through `(4, 0xb6) ARCHER_RETIRE_TURN`), plus `S05` 91 & 93 (caught and killed before luring Little John into `eglise_entree`). **4 harmless script-moved hero**: `H07` 172/173/177/179 (`Arena::ExitZone` pulls Robin back). | Engine fix: moving-target melee pursuit + `(4, 0xb6) ARCHER_RETIRE_TURN` (`step_turn` rate, `FUN_00412f70`) + test `sword_pursues_retiring_crossbowman_and_retire_turn_steps_facing`. Harness notes `sword_script_moved_hero` when `script_moves(&script, h)`. |
| `tie` | 1 | `S05_Yrk_EC` npc 87: **harmless script-moved hero**. Guard stands inside `eglise_entree_8000004b`; `EnterZone` rejects non-Robin PCs (`IsSame(P0, GetMainPC()) == 0`), shows popup 14, and `RecordMove`s Friar Tuck to Location 3 `(1064, 500)` — 53.1 px from the body. | Harness notes `tie_script_moved_hero` when `script_moves(&script, h)`. |
| `stays_down` | 1 | `Str01_Lin_EC` npc 100: **false alarm** — anim `114` is `ids::FALL_KO_BOW` (knocked out with bow drawn); `is_lying_or_down_anim` had sword-stance `105..=110` but missed bow-stance `112..=117`. | Harness accepts `ids::HIT_DEAD_BOW..=ids::GET_UP_BOW` in `is_lying_or_down_anim`. |
| `wake_sees` | 2 | **Both harmless patrol/script turns after active sight climb**: `H09` 138 (`max_m=791`, turned away `dir 9 -> 3 -> 9`, round-trip missed by `gd2 != gd_end`); `Tac01` 28 (`vis2=1.00`, `max_m=480`, `Hourglass` calls `SetPatrolPath(actor=70, path=15)` walking him 194 px east, 20 pts below the 500 cutoff). | Harness tracks `ever_lost_sight` and `turned_away` per tick in `sight` and `wake_sees`, noting `*_patrol_passed` when `max_meter >= 400.0 && ever_lost_sight && (moved > 30.0 || turned_away)`. |
| `wake_locked` | 1 | `S03_FoB_MP` npc 34 (`sub=SCRIPT_DRIVEN` / `0xe`): held by his own script (anim 53). | Harness notes `wake_locked_script_driven` when `orig_sub == sub::SCRIPT_DRIVEN`. |

Note on round-48 `sight` `S03_FoB_MP` npc 14: already cleared on `b3d5be9` (was a patrol look-away round-trip `dir 0 -> 6 -> 0` peaking at 971); `sight` now also tracks `ever_lost_sight` and `turned_away`.

## Part B: review of commit 443d870

Reviewed finishing blow (`Order::Finish`), taking nets with somebody inside (`net_to_take` / `free_net` / `net_taken`), pickup animations (`start_pick_up` / `Effect::PickUp`), and soldier order 169 (`npc_take_net_off`) across cancellation, save/load, victim death/waking, and two-hero races.

Confirmed bugs fixed (with regression tests):

1. **Net pickup broken when last victim dies or is KO'd mid-walk or mid-animation (`engine/src/actions/items.rs`)**: `step_items` called `net_lies` when `victims` emptied, which called `spawn_item_drop` → `remove_coin_drop` → invalidated the active bonus index and cleared `bonuses.pending`, leaving the net on the ground. Fix: `net_lies` updates the existing uncollected bonus for `sprite` in place.
2. **Stale `Effect::PickUp`, carrying-a-body pickup, and uncancelled walk-to-bonus (`engine/src/actions/mod.rs`, `engine/src/actions/items.rs`, `engine/src/scene.rs`)**:
   - `advance_hero` now re-checks `can_collect_bonus` before starting `Step::Play { effect: Effect::PickUp(b) }` (prevents a crouched hero standing up for a disappeared net from playing `PICK_UP` on empty air).
   - `can_collect_bonus` now rejects a hero carrying a body (`hero.carrying.is_some()`).
   - `order_move_into` and `start_steps` now clear `world.bonuses.pending` for the re-ordered hero.
3. **Shift+right-click hijacked on netted characters (`engine/src/main.rs`, `engine/src/game.rs`)**: `net_under` / `net_to_take` now only apply on a plain click (`armed.is_none() && !add` / `!modifier`), matching `0x48af40` / `0x4b14a0`.
4. **Victim downed during 8-tick net slide stayed in AI `known` lists (`engine/src/actions/items.rs`)**: `release_from_net` now calls `self.ai.forget_known(v)` before returning early on `n.down()`.
5. **Comrade kept tugging empty air after net was taken (`engine/src/actions/mod.rs`)**: `advance_npc` now drops remaining queued `SEARCH_BODY` / `TAKE_NET` (`NpcEffect::FreeNet { net }`) acts once `net` is already gone or empty.

Verified clean on `Order::Finish` (covered by `finishing_blow_edge_cases_and_save_load`): cancellation before key frame, target waking/dying/carried mid-animation, and full mission save/load mid-`FINISH_OFF` animation all work cleanly.

No save format change required (remains v35).

## Verification results

- `cargo build --release --all-targets`: 0 warnings, exit 0.
- `cargo test --release -- --test-threads=4`: 656 passed (627 lib + 29 bin), 0 failed, 0 ignored.
- `target/release/rhsmoke --hunt`: 39 missions, 1972 guards, 3997 links, 290 pickups, **0 issues** (91.4s). Notes: `{"bonus_no_eligible_hero": 202, "link_cross_script_moved_hero": 151, "punch_armoured": 5, "punch_no_hero": 5, "punch_rider": 15, "punch_script_moved_hero": 2, "sight_all_heroes_invisible": 103, "sight_blocked_start": 79, "sight_filtered": 4, "sight_lock_drop": 25, "sight_lock_queue": 7, "sight_no_front_spot": 146, "sight_patrol_passed": 4, "sword_script_moved_hero": 4, "tie_script_moved_hero": 1, "wake_locked_script_driven": 1, "wake_sees_patrol_passed": 71, "wake_sees_script_moved_hero": 3}`.
- `target/release/rhsmoke --seeds 1,2`: 78 runs, 0 failed, 52 party-down defeats (exit 0, 0 warn/err/stuck/savemismatch).
