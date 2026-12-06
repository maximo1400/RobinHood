# Round 23–26 integration review

Scope: commits `759e1cd` (R23), `461070b` (R24), `3998e84` (R25) and `a7700cd` (R26, committed while
this review ran). The review looked mainly at how the new systems work together: shield, leg-up,
disguise/spy, bush hiding, QuickActions, clover revive / party-down, doors and cutaway patches,
Sherwood production and money, radio and ambush AI, and posture hit reactions.

## Evidence

| Check | Result |
|---|---|
| `cargo test --release` | lib 377 passed, bin 18 passed, 0 failed |
| `rhsmoke --seeds 1,2` | 78 runs, 0 failed (stuck=0, savemismatch=0 everywhere) |
| `rhsmoke --campaign` | 1 run OK: 23 missions won, 30 HQ visits, 27 save round trips |
| Game.exe (objdump + rea, binary closed) | `FUN_004c6ef0` 0x4c72bd..0x4c72eb, `0x447030`/`0x49fbb4` (+0x5e8 set), 0x434e7b (cleared when leaving main state 5), `FUN_00483d90` posture table 0x483fc8 / 0x484028 |

Checked and found correct:

- **Party-down "held" rule.** The 0x4c72bd loop stops at the first PC with `+0x4e8 != 0 && +0x5e8 == 0` and otherwise fails the mission. `+0x5e8` is set from the soldier menacing state (`0x42adaf → 0x447030 → 0x49fbb4`) and cleared at 0x434e7b when the soldier leaves main state 5. The engine's `hero_held` mapping (`game.rs:1306`) matches this.
- **Save v13.**
  - It covers QuickActions (slots, plan mode, playback, issued), radio/ambush, and `patch.opening`.
  - Bush state lives in `Sprite.anim` and `Mover.anim`/`crouched`. All three are saved (`save/mission.rs:425,510,516`), so bushes need no extra data.
  - Disguise, spy, shield and leg-up states are serialized in `Actions` (`actions/mod.rs:5723,5748`).
- **Money.** Tracing beggar → `actions.purse` / `stolen(usize::MAX,-50)` → `host.purse`, `band_money`, `session_purse_delta`, stats `money_raised` and `absorb` found no double count. `band_money` = base + host.purse + pending both before and after the sync.
- **Sherwood production.** `apply_production` runs once per HQ arrival, only for a won previous mission. Restocking happens only on deploy.
- **Hit-reaction anims.** Nothing outside `sword.rs` still compares against the old literal 40/41/44/49 anims.

## Findings

### P2-1 — A QuickAction queue skips moves that a disguise, spy or leg-up defers
`actions/quick.rs:210` (`next`), together with `actions/disguise.rs:324`, `actions/legup.rs:447`
and `scene.rs:764`.

`next()` counts a hero as finished when he is not `busy()` and not moving. A `Move` sent to a disguised Stuteley, a listening Marian or a Little John in the leg-up stance is taken by `disguise_take_moves` / `legup_take_moves`. These play 247 / 253 / 181 and keep the goal in `after`, with no steps and no path, so the hero is neither busy nor moving.

**Failure scenario:**
1. Plan for Stuteley, disguised: `[Move A, Action Pickpocket guard]`. Launch it.
2. Tick N: `Move A` is issued, and 247 starts with `after = A`.
3. Tick N+1: `issued.retain(is_busy)` drops Stuteley and issues the Pickpocket.
4. `order_action → cancel` makes him busy. `step_disguise` sees `busy()`, so it removes the disguise state together with its `after` goal.

The walk to A never happens, and the pickpocket runs from the wrong spot (or fails and aborts the queue). Leg-up has the same problem: `Move` on a Little John in stance → `base_lower(after)` → the next command cancels the lowering.

**Fix:** include "has a pending deferred goal" in the `is_busy` predicate. That is a disguise or spy in a non-`Held` phase, or any `legup_of(h)` phase other than `Ready`/`Hold` without a rider. A simpler alternative: expose `Scene::hero_transitioning(h)` and use it in `QuickActions::next`.

### P2-2 — Player orders do not cancel a running QuickAction sequence
`main.rs:1643` (`step_quick_action`): `quick_actions.abort` is only called when a replayed command fails. No manual order path (right-click move, context, armed fire, crouch, drop) touches `playback`.

**Failure scenario:**
1. Robin runs a 3-step QuickAction.
2. The player sees a patrol coming and right-clicks to pull Robin back.
3. As soon as that walk ends (`issued` empties), `next()` issues the next queued step and Robin walks back into the patrol.

In Game.exe the sequence is posted into the PC's own order queue (`FUN_004904c0`), which a new player order replaces **[inf]**.

**Fix:** call `self.quick_actions.abort(h)` for every hero that receives a direct (non-planned) order, in the `handle_event` order paths, `fire_armed*`, `crouch` and `context_order` callers.

### P2-3 — In plan mode, ground and self items, bonus pickups, drops and crouches run at once instead of being planned
`main.rs:1085` (`fire_armed_at`), `main.rs:1068` (`fire_armed_target`), `main.rs:1496` (bonus pickup), the carrier drop in `handle_event`, and `main.rs:1099` (`crouch`).

Only `fire_armed`, `plan_moves`, `Context` and `Collect` check `quick_actions.plan(...)`.

**Failure scenario:** while planning a slot, the player arms Stuteley's net (or Will's shield, Little John's leg-up, Stuteley's disguise, Marian's spy, a purse, the whistle) and clicks. The item fires immediately and spends a charge, and nothing is stored in the slot. The planning cursor therefore lies about what happens.

**Fix:**
1. Add a `QuickCommand::ActionAt { hero, order, at }` variant (serialized as tag 4) for `targets_ground() || on_self()` orders, and plan it in `fire_armed_at`.
2. Handle `fire_armed_target` the same way, or plan it as `Action` on the target's sprite.
3. Either plan or refuse bonus pickup, drop and crouch while `planning().is_some()`.

### P2-4 — A shield bearer who climbs onto Little John's hands breaks the leg-up at once
`actions/legup.rs:309` (`legup_rider_for`) / `:328` (`order_legup_mount`), `actions/shield.rs:456` (`step_shields`), `actions/legup.rs:599` (broken check).

Will and MerryManA have both a shield (items 7 / 6) and skill 0x16 (jump). `order_legup_mount` uses `cancel_actions` + `order_move_into`, and neither of them calls `start_steps`, so `shield_before_steps` never lowers the shield.

**Failure scenario:**
1. Will raises his shield, then is sent onto Little John's ready hands.
2. On arrival `step_legup` plays `RIDER_MOUNT`.
3. On the next tick `step_shields` (which runs in the actions step before `step_legup`, `scene.rs:885`) sees a raised shield on a hero who is idle (not busy, not moving). It replays `SHIELD_HOLD`.
4. `step_legup` then sees `anim != RIDER_MOUNT`, calls `legup_break`, and Will stands in `SHIELD_HOLD` at Little John's feet.

A shielded hero can never be given a leg-up. The same override happens to any bearer in a non-step pose: a moving-crouch (P3-3), disguise, or spy.

**Fix:** in `order_legup_mount` (and `begin_self_item` / `order_legup`), lower the shield first: `lower_shield(r)`, or have `legup_rider_for` reject `shield_raised(r)`. As defence in depth, `step_shields` should also skip heroes with `legup_of(b).is_some()`.

### P3-1 — Launching a QuickAction empties the slot even when its first order is bound to fail
`main.rs:1608` (`quick_command_valid`) checks only that the hero is not down or hidden and that the target is not hidden. It does not check that the target is still alive and standing for `Punch`/`Sword`/`Tie`/`Search`, item ammo (`item_count`), or `can_disguise` / `can_spy` / `can_legup` / `can_shield`.

**Failure scenario:**
1. Plan `[Action Punch guard7]`.
2. guard7 is then killed by an arrow, and the player launches the slot.
3. `launch` accepts, empties the slot, and `order_action` fails ("target down").
4. The playback aborts and the slot is gone.

Game.exe keeps the slot when any stored order fails the `+0x108` check (msg 2).

**Fix:** validate with the same `can_*` / `order_action` preconditions, for example a dry-run `Scene::can_action(h, order, target)`, before `launch` takes the list.

### P3-2 — The sword-stance knock-down never queues the dazed stagger (103)
`actions/sword.rs:636` (`get_up_for_fall`), `actions/mod.rs` wake paths (`:5173`, `:5321`, `:5478`).

`FUN_00483d90` was verified:
- The posture table (0x483fc8 → 0x484028 by `+0x144`) gives:
  - unarmed: order 0x13b, then get-up 0x31 (49);
  - bow: 0x13c, then 0x75 (117);
  - sword: 0x13d, then 0x6e (110), then **0x67 (103)** when the KO meter `+0x1c8 > 40` (`0x483f1e..0x483f77`);
  - crouched (postures 10/20/22 → 0x483ee0): 0x13e with **no** get-up queued.
- The engine never plays `SWORD_DAZED` (103). `ids::SWORD_DAZED` is used only by `HitPosture::from_anim`.

**Failure scenario:** a sword-stance hero or soldier knocked down with KO meter > 40 gets up with 110 and is immediately free to act. The original plays a further daze (with titbit-2 stars), during which he cannot act.

**Fix:**
- After `GET_UP_SWORD` ends, when `ko_meter > 40`, play `SWORD_DAZED` and hold `recover_at` to its end.
- Also tag the crouched 46 → 49 pairing as `[inf]` / `FUN_00474d60`-only. In `FUN_00483d90` the crouched branch queues no get-up.

### P3-3 — Crouching while walking with the shield up leaves a crouched hero in the standing shield pose
`actions/mod.rs:2963` (`order_crouch` moving branch).

The non-moving branch goes through `start_steps` → `shield_before_steps`, which lowers the shield. The moving branch only flips `m.crouched` and the gait.

**Failure scenario:** Will walks with his shield raised and the player presses crouch. He crouch-walks, and on arrival `step_shields` replays `SHIELD_HOLD` while `crouched` is still true. As a result:
- the HUD shows him crouched;
- the hit posture reads Crouched (46/42) while he stands;
- `step_bush` never dives him in, because the anim is not `CROUCH_IDLE`.

**Fix:** call `lower_shield(h)` (or `shield_before_steps`) in the moving branch before changing the gait.

### P3-4 — The smoke harness never exercises the party-down / held failure
`bin/rhsmoke.rs:542` reads only `rt.outcome()`, while the game also fails through `game::party_down` (`main.rs:849`). The new `hero_held` rule (R26) can produce false-positive defeats, for example one hero KO'd and menaced while the others are tied. Those defeats would not appear in smoke stats, so the `Defeat@…` lines in the seed logs come from scripts only.

**Fix:** mirror `main.rs:849` in rhsmoke, `rt.outcome().or_else(|| party_down(..).then_some(Defeat))`, and report `outcome=PartyDown@t` separately so regressions show up.

## Not reported (checked, intended or matching the binary)
- **Disguised hero in a bush.** `begin_self_item` clears `crouched`, so `step_bush` never fires. Crouching a disguised Stuteley drops the disguise without 247; the R25 notes record this as intended **[inf]**.
- **Radio / ambush.** The substate codes are globally unique, so `behave_radio` gating on `sub` alone is safe. Every officer/member wait either has a timer or a link-liveness exit, and no deadlock path was found. Members that leave the radio states are pruned at `OFFICER_WAIT_FOR_GROUP`.
- **Patches.** `anim_flags` are positional (groups 0/1/2 ↔ 148/149/150). The code relies on "`a[i] != 0` iff group `148+i` exists", which is documented as holding in the shipped data. If a patch ever had `[false, true, true]`, `groups.get(1)` would be 150. This was not verified against every `.rhs` and is worth a data assertion in a test.
