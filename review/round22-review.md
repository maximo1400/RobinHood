# Round 20–22 review (a3cd14f..747e7b2)

Scope: the commits e1e7686 (round 20), 6db37e2 (round 21) and 747e7b2 (round 22), read for integration bugs between
the parallel agents. The review covered:

- the save/restore coverage of the new state;
- the `context_cursor` ↔ `order_context` / `context_order` agreement;
- AI lock and seek-point lifetimes;
- the decoded constants.

No engine code was changed.

## Evidence

- **`cargo run --release --bin rhsmoke -- --seeds 1,2`:** 78 runs, 0 failed, with no save mismatches. This matches
  the round 22 entry in `notes/smoke.md`.
- **`cargo test --release`:** 310 passed and 2 failed (`render::tests::ko_stars_anchor_on_lying_head_point`,
  `video::tests::decodes_intro_frames_and_audio_in_sync_and_skips`). Both pass when run alone, so they are flaky
  under parallel execution (see P3-4). `cargo test --release -- --test-threads=1` passes everything: 313 lib tests
  and 16 integration tests.
- **Game.exe (Ghidra via rea), binary closed afterwards:**
  - `FUN_00470f70` and `FUN_00470e50` (the beggar cursor and action);
  - `FUN_00452030` (campaign value getter, `[this + 0x94 + 4·n]`);
  - `FUN_00522330` and `FUN_005222e0` (seek-point busy time and availability).
- **Probes:** a scratch crate depending on `rhviewer` (outside the repo) checked the hero anim tables, order dispatch,
  beggar money and the seek-point lifetime.

### Checked and found consistent (no finding)

- **Save v11 coverage:**
  - The AI writes every `Npc` field, plus `strike_fatigue`, `invisible`, `turn_wait`, `seek_queue` and the seek-point
    `(busy, taken)` state.
  - `Actions` writes the hero `auto_counter`, `melee_lock` and `netted` fields, plus `melee_fatigue`, `exhausted`,
    `npc_knock_grace`, `difficulty`, `target_arrow_hits` and `auto_continue_melee`.
  - The world writes the clovers and `lucky`, the beggar `paid_counts`, `held`, `take_pending`, `detached` and
    `script_sync`, and the bonus pending action effects.
  - `Npc::{wasp_stings, ale_drunk, armoured, rider, vip_civilian}` are not saved. They are profile-derived and
    rebuilt by `attach`, so that is correct.
- **Seek-point constants:**
  - `SeekPoint::visit` matches `FUN_00522330(0x32)`: busy = max(busy, now) + 50·100, capped at now + 10000.
  - `SeekPoint::availability` matches `FUN_005222e0`: 100 − ⌊late·100/10000⌋, and 0 once late reaches 10000.
- **Fatigue:** the idle recovery gate `((id & 0x1f) ^ tick) & 0x3f == 0` and the pant decay of 5 per tick match the
  notes.
- **Clovers:**
  - Campaign → mission at `main.rs:382`, and mission → campaign at `game.rs:567`.
  - A clover pickup goes through `collect_applied`, which pops the matching gameplay effect, so it is not
    double-applied.
  - Loading a save restores the clovers from the save, not from the campaign.
- **Beggar bark ids:** 99..102. The paid-out bark `0x66` = 102 matches the notes.
- **Beggars holding a scroll:** the cursor shows give-money while the click takes the scroll. This matches the
  `FUN_00470f70` / `FUN_00470e50` split (`+0x500` is tested only in the action).
- **Beggar with a short purse:** the click falls through to the generic `order_context`. All shipped beggars have
  `money == 0`, so it ends in `Err("not hostile")`, the same as the original's no-op (`return 0`).

---

## P1 — gameplay-breaking

### P1-1 Beggars test the mission-local `actions.purse` instead of the band's money

- **Where:**
  - `engine/src/scene.rs:1006` (`beggar_cursor`);
  - `engine/src/scene.rs:1055` (`order_give_money`);
  - `engine/src/scene.rs:1078–1081` (`beggar_paid`).
- **Original:**
  - `FUN_00470f70` (cursor) and `FUN_00470e50` (action) both call `FUN_00452030(1)`, which returns
    `[campaign + 0x98]`. That is campaign value 1, the band's money; value 0 at `+0x94` is the clovers.
  - The payment `FUN_00450b60(1, -50)` debits the same counter.
- **Engine:**
  - `Actions::purse` starts at 0 on every mission load. Nothing seeds it from `Campaign::money`.
  - It grows only from thefts made in this scene, and it is *decremented* by thrown purses (`actions/mod.rs:4395`),
    even though `can_afford_purse` (`main.rs:833`) lets Robin throw purses on the strength of the campaign money.
- **Failure scenario:**
  1. In the campaign, the band holds 400 gold. The player starts H03 and right-clicks the Mendicant with Robin.
  2. The cursor is `GiveMoneyShort` (0x68) and the click does nothing. The beggar can never be paid unless ≥ 50 gold
     is pickpocketed *in this mission*.
  3. Worse: throwing one purse first (allowed, since the campaign money ≥ 50) drives `actions.purse` to −50. Robin
     then has to steal 100 before the beggar accepts.
- **Fix:**
  - Give `Scene` the session's effective money and use it in all three places. One option is a
    `campaign_money: Option<i32>` that `main.rs` sets, compared as `campaign_money + session_purse_delta()`, the
    same formula as `can_afford_purse`.
  - Without a campaign, keep the current `actions.purse`.
  - Add a test: in a campaign with money 100 and `actions.purse == 0`, `beggar_cursor` returns `Some(true)` and
    `order_give_money` succeeds.

### P1-2 Friar Tuck and Will Scarlet cannot right-click-attack an unalerted soldier, but the cursor promises it

- **Where:**
  - `engine/src/actions/mod.rs:2541–2544` (`order_context`: a sword only when `alerted`, else `Order::Punch`);
  - `engine/src/game.rs:1219–1225` (`context_cursor`: `Attack` if Punch **or** Sword is OK).
- **Evidence:** the probe on H04 with Friar Tuck and a calm `SDLN Guard B05` returned
  `can_order(Punch) = Err("cannot punch")`, `can_order(Sword) = Ok`, and `order_context(..) = Err("cannot punch")`.
  - The anim tables show that `Friar Tuck.rhs` and `WillScarlet.rhs` lack anim 123 (punch); both have 9 sword strikes.
  - The test `game::tests::context_cursor_accepts_sword_only_heroes` locks in the cursor half only.
- **Failure scenario:** the player selects Tuck and hovers a patrolling guard, and the sword cursor (`Attack`) shows.
  The right-click only logs "cannot punch" and plays the refusal bark, so a sword-only hero can only open a fight
  after the guard is already alerted.
- **Fix:** in `order_context`, fall back to `Order::Sword` when Punch is refused:
  `(false, _) if self.can_order(h, Order::Punch, target).is_err() && self.can_order(h, Order::Sword, target).is_ok() => Order::Sword`.
  Alternatively, make the cursor mirror the exact `order_context` decision through a shared `fn context_order_for(..) -> Option<Order>`.
  Add a test that drives `order_context` with Tuck on an unalerted guard.

---

## P2 — wrong behaviour, not blocking

### P2-1 A searcher who dies, or stays knocked out, keeps its `RHSeekPoint` `taken` for the rest of the mission

- **Where:**
  - `engine/src/ai/mod.rs:785` (`Ai::step` skips `npc_disabled` and combat-locked NPCs before any cleanup);
  - `release_seek_sprite` (`ai/mod.rs:2458`) is reached only from `clear_seek`, `advance_seek`, `resume`, `on_view`
    and `set_item_state`.
- **Evidence:** the probe on H04 started a seek search, then killed the searcher (`on_npc_hit`, health 10000) and ran
  400 `Scene::step`s. The result was `state = Dead`, seek point 33 `taken` before and after, and the queue still
  present.
- **Failure scenario:**
  1. Robin kills or ties up a guard who is walking to a seek point.
  2. `advance_seek` skips any point with `taken == true` (`ai/mod.rs:2488`), so every later search in the level
     ignores that point forever.
  3. The `taken` flag and the dead NPC's queue are saved too (v11), so the leak survives save and load.
- **A KO'd guard:** it keeps the point until it gets up and resumes. That matches the original's "heading for or
  looking from" semantics only loosely; Dead and tied guards never resume.
- **Fix:** in `Ai::step`, before the `continue` for a disabled NPC, call `self.release_seek_sprite(si)` when
  `scene.is_down(si)` (Dead, KO or tied) or when it is carried. Do the same on the script-lock transition to
  `SCRIPT_DRIVEN` (`ai/mod.rs:789`), where a cut-scene that never unlocks the NPC leaks the point the same way.
  Add a regression test along the lines of the probe.

### P2-2 `set_difficulty` reruns on every settings apply and rescales live soldiers mid-mission

- **Where:**
  - `engine/src/main.rs:795` (`apply_graphics_settings` → `scene.set_difficulty`), called after every options-menu
    close (`main.rs:1945`);
  - `sync_difficulty` (`main.rs:1606`) also rewrites `Campaign::difficulty`;
  - `engine/src/actions/mod.rs:1719–1751`.
- **Original:** difficulty is a campaign property read when soldiers are built (`0x438710` from
  `0x4a1d00` / `0x435ec6`). It is not re-applied to live soldiers.
- **Failure scenario:**
  - The player opens Options mid-mission, changes Hard to Easy and closes it. Every enemy's max health drops ×⅓ and
    its current health is rescaled proportionally with `round()`. A wounded Hard guard on 1 HP becomes 1 HP on Easy,
    because of `clamp(1, ..)`.
  - Toggling back and forth accumulates rounding drift.
  - Every apply also clamps health ≥ 1 for any non-Dead soldier.
  - The skill getters (`soldier_skill` and friends) switch at once, mid-fight.
- **Fix:**
  - Lock the difficulty for the running mission: apply it once in `load` / `load_from_save` (as now) and skip it in
    `apply_graphics_settings`.
  - Also skip `sync_difficulty` during a campaign, since the original fixes difficulty at campaign start. If live
    changes stay intentional, document it as **[eng]** and at least skip the call when the level is unchanged.

---

## P3 — minor

### P3-1 Non-hostile, non-civilian NPCs with money show `Interact`, but the click refuses

- **Where:** `engine/src/game.rs:1212–1217` against `engine/src/actions/mod.rs:2530–2540`.
- **Mismatch:** the cursor checks only `can_order(Pickpocket)`, which checks the anim, alert state and money. The
  order also requires `is_civ || tie`, so a friendly soldier (`Role::Friendly`) with BORG wealth gets the hand
  cursor, and the right-click returns `Err("not hostile")`.
- **Fix:** apply the same `is_civilian || modifier` test in the cursor, or route both through one helper.

### P3-2 The cursor ignores the Shift (tie) modifier

- **Where:** `engine/src/game.rs:1188–1194` against `order_context(.., tie = true)`.
- **Mismatch:** Shift + right-click on a KO'd body ties it, but the cursor shows the Carry `Interact`, and `Cancel`
  when Carry is refused even if Tie would succeed.
- **Similar case:** when Carry fails but Search would succeed (e.g. the body cannot be carried, `BODY_CARRIED`
  missing), the cursor shows `Cancel` while the click searches.
- **Fix:** pass the modifier into `context_cursor` and mirror the `(down, tie)` match.

### P3-3 `BARK_PAID_OUT` priority

- **Where:** `engine/src/world/beggars.rs:46`.
- **Detail:** the original plays the paid-out bark with `FUN_00418c40(0x66, 0)` (priority 0). The others use
  priority 10. The engine sends every beggar bark at the same (high) priority, through `observe_beggars` →
  `on_npc_remark`.
- **Fix:** carry the priority in `BeggarEvent::Paid`.

### P3-4 Two tests are flaky under the default parallel test runner

- **Where:**
  - `engine/src/render.rs:1703` (`ko_stars_anchor_on_lying_head_point`);
  - `engine/src/video/mod.rs:659` (`decodes_intro_frames_and_audio_in_sync_and_skips`).
- **Detail:** both failed in the full `cargo test --release` run and both pass alone.
  - The video test's `Cinematic::update(0.0)` returns no frame, probably because of ffmpeg subprocess timing under
    load.
  - The KO-star test is likely contending on the same resource.
- **Fix:**
  - Make the video test wait or poll for the first frame instead of expecting it at t = 0.
  - Mark both `#[serial]`, or give them their own SDL and ffmpeg contexts.

---

## Summary

| ID | Sev | Area | One line |
|----|-----|------|----------|
| P1-1 | P1 | beggars / money | Uses the mission-local `actions.purse`, not the band money `FUN_00452030(1)`, so beggars are unpayable in the campaign |
| P1-2 | P1 | cursor ↔ order | Tuck and Will (no punch anim) see `Attack` on calm guards, but the click orders Punch and fails |
| P2-1 | P2 | AI seek points | A dead, tied or script-locked searcher never frees its `taken` seek point (leak also saved) |
| P2-2 | P2 | difficulty | The options menu rescales live soldiers' health and skills mid-mission |
| P3-1 | P3 | cursor ↔ order | Friendly non-civilians with money show `Interact`; the click refuses |
| P3-2 | P3 | cursor ↔ order | The cursor ignores Shift (tie) and Search-only bodies |
| P3-3 | P3 | barks | The paid-out bark uses the wrong priority |
| P3-4 | P3 | tests | Two tests are flaky in parallel runs |
