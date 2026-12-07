# Review: Rounds 31–33 (`25a193e..8e34c59`)

Scope: `git diff 25a193e..HEAD`. That covers Round 31 (F11 console, XP and arrow scatter, radio barks, animation
toggles), Round 32 (dialogue menu and ducking, shield flight check, Little John carry, patch timing), `d3aca31`
(carry restricted to skills 25/26) and Round 33 (phalanx AI, QuickActions icons and markers). This was a read-only
review. No engine code was changed.

Test run: `cargo test --release` passes in `engine/`: 457 lib tests and 22 tests in another suite, with no failures.

Game.exe spot-checks with rea/Ghidra:
- `0x483500` / `0x490f10` (take-a-body offer): **confirmed.** The element-0x65 sequence is built only when
  `FUN_0049d560(0x19)` or `(0x1a)` is true with `ECX = EDI` = the acting PC (`0x48368f..0x4836a7`). Otherwise the
  code falls through to the generic `0x463d80`.
- `FUN_0051d4e0` (experience add): **confirmed.** Progress is at `+4+8k` and the level at `+8+8k`. The level only
  rises while it is below 100, with `+= p/100` and `p %= 100`, capped at 100. This matches `stats::Experience::add`.
- `0x490f10` posts `FUN_00549250(6, 0)` right after the `+0x170` slot setter: **confirmed.** So "plan mode ends
  after one planned click" is the binary's behaviour, not an engine regression.
- `FUN_004524b0` (the `MERRYMAN` cheat's recruit): it **does not set experience**. See M3.

---

## High

### H1. Typing `M` in the console in Sherwood opens the campaign map
**Status: fixed (R34).** `playing_shortcut` (main.rs) routes every `State::Playing` event through `console_event` before the HQ `M` shortcut; F12 is also ignored while the console is open. Test `tests::console_takes_hq_keys_and_blocks_the_mouse` types `MERRYMAN` in Sherwood.
`engine/src/main.rs:2296-2304`

The `State::Playing if flow.in_hq() && !popup_open && KeyDown(M) && !dbg.keys` arm comes before the
`State::Playing` arm that calls `console_event`. The console never sees the key.

Failure: in Sherwood, press F11 over Kneel and type `MERRYMAN`, `IMMUNITY` or `PAM`. The first `M` opens the
campaign map, the console stays open in the background, and the code is never entered. `MERRYMAN` is the cheat
players are most likely to use in Sherwood.

Fix: add `&& !session.as_ref().is_some_and(|s| s.console.is_open())` to the HQ `M` guard. Alternatively, route every
key through `console_event` before any state-specific shortcut. Add a test that types `MERRYMAN` in HQ.

### H2. Items picked up from the Sherwood reserve piles are lost
**Status: fixed (R34).** `0x580430` only recounts the ground; the PC inventory persists with the PC **[bin/inf]**. `apply_campaign_to_scene` now gives Sherwood heroes their band ammo (only ammo), and `absorb_script` writes it back in the HQ branch (`Campaign::absorb_hero_ammo`). Heroes pair with members through one helper, `Campaign::member_for_hero` (team first, then band), which is also used by `absorb_hero_inventory` / `absorb_hero_experience`. Test `game::tests::sherwood_reserve_pickup_rides_on_in_band_ammo`.
`engine/src/campaign.rs:1527-1536`, `engine/src/game.rs:741-792`, `engine/src/game.rs:641-643`

On leaving Sherwood, `absorb` sets each item sector's `stock` to the recount of the piles still on the ground
(`reserve_left`). The comment says "what the heroes picked up now rides in their inventories". In HQ, however:
- `apply_campaign_to_scene` returns early (`if self.in_hq() { return; }`), so HQ heroes are not tied to band ammo;
- `absorb_hero_inventory` is called only in the `else` (non-HQ) branch, so HQ hero ammo is never written back to
  `Member::ammo`.

Failure: Sherwood has 50 arrows in stock. Robin picks up two piles (10 arrows) and the team leaves. Stock becomes 40,
but Robin's band ammo is unchanged, so the 10 arrows disappear. `restock_team_from_production` then draws from the
reduced stock. Every pickup in camp is a net loss.

Fix: in the HQ branch of `absorb_script`, also call `absorb_hero_inventory` for the heroes on the map. They must be
matched to band members the same way the HQ team is matched. Alternatively, don't apply `reserve_left` until hero
inventories are persisted. Add a campaign test: pick up a pile in HQ, leave, and check that stock plus band ammo
stays the same.

---

## Medium

### M1. The cheat console is not modal for the mouse
**Status: fixed (R34).** While open, `console_event` swallows every event except window events and drops any pending press (HUD, selection, pan, sword drag). The dialogue menu was already modal (`handle_event` returns early while `popup_open`). Covered by the H1 test.
`engine/src/main.rs:1205-1208`

`console_event` swallows only key, key-up and text events. Mouse clicks, the wheel and motion still reach
`handle_event`.

Failure: with the console open, a left-click on a HUD button (Save, Menu, horn, plan) or a right-click move order is
processed. The sim is frozen, but the menu opens or orders queue up behind the "modal" console. The original runs a
modal key loop that blocks all input.

Fix: when `self.console.is_open()`, return `true` for every event except `Quit` (and window events).

### M2. Radio reports can stall for 6 s when the bark doesn't play, and the timing depends on wall-clock audio
**Status: fixed (R34).** A bark end is now a sim tick: the start tick plus the WAV length in 40 ms ticks, taken at flush (`GameplayAudio::drain_bark_ends() -> (sprite, end_tick)`). A bark that is not voiced, filtered, or dropped (`discard_pending`) ends at its start tick. The deadline lands in the reporter's `until` on the frame the bark starts, so the mission save carries it and the watch never outlives a frame. Headless runs keep `REPORT_TICKS`. Test `ai::tests::report_bark_end_is_a_sim_tick_deadline`.
`engine/src/ai/radio.rs:433-440`, `engine/src/main.rs:911-922`, `engine/src/audio/triggers.rs:806-820`

When audio is attached, `bark_end_feedback` makes the `0x60` state wait up to `REPORT_BARK_TIMEOUT` (150 ticks). It
does so whenever `report_start_bark(kind)` is `Some`. The bark only reaches `bark_end_watch` if `actor_code(sprite)`
is in the Soldier category. A reporter whose actor code is missing or of another category is never queued, so no
end event arrives.

Failure: such a reporter stands for 150 ticks instead of 30.

There is a second, smaller problem. AI timing now depends on real-time voice playback in the mixer thread, so the
same input can give different AI outcomes with and without audio, or with different machine frame pacing. After a
quickload, `bark_end_watch` is empty, so a reporter that was mid-`0x60` waits the full 150 ticks.

Fix:
- Have `observe_tick` report the barks it could not queue (or the watch could emit "ended" for them), so that the
  150-tick wait applies only to barks that actually started.
- Convert the bark end into a sim-tick deadline (voice length ÷ 40 ms) taken when the bark starts, so AI stays
  deterministic.
- Document that saves don't carry the watch.

### M3. The `MERRYMAN` cheat and `#241` recruits overwrite experience
**Status: fixed (R34).** `Campaign::recruit_member` (`FUN_004524b0`): a returning lost member keeps his levels, and a new man starts from `new_member` (profile base). `recruit` (#241) calls it and then sets the explicit levels. Victory recruits and `MERRYMAN` call `recruit_member`. Test `campaign::tests::merryman_recruit_keeps_veteran_levels_and_seeds_new_men`.
`engine/src/ui/console.rs:202-206`, `engine/src/campaign.rs:1604-1619`

`Campaign::recruit` always sets `m.exp = [combat, archery]`. `MERRYMAN` calls `recruit(0x10000, 0, 0)`. In Game.exe,
`FUN_004524b0`:
- either returns a lost member unchanged (`FUN_00455bf0`),
- or constructs a new member, whose experience is seeded from the profile (`0x55bc90 → 0x51d480`).

It writes no experience in either case.

Failure:
- A lost veteran Merry Man who comes back through `MERRYMAN` has his levels reset to `[0, 0]`.
- A new cheat recruit gets `[0, 0]` instead of his profile base. Since v5, every other member starts from the
  profile base.

Fix: split `recruit` into the `FUN_004524b0` part, which uses `new_member(p)` for new men and leaves returning men
untouched, and the `#241` caller, which then sets the explicit levels. Make the cheat call only the first part.

### M4. Migrating a v4 campaign can double-add the profile base for heroes set by `#242`
**Status: documented (R34).** No shipped script calls `#242`: all 39 `.scb` files were disassembled, and the only experience native is H07's `#241(3, 50, 0)` on a Merry Man, which the migration skips. So the migration is safe for shipped content. The note is in `notes/save-format.md` §3.
`engine/src/save/campaign.rs:215-224`

The migration adds `base_experience` to every hero with a v<5 save. `#242 SetExperiences` (`link.experiences`, at
`campaign.rs:1567-1570`) already wrote absolute levels to heroes, and nothing prevents that for a hero.

Failure: a hero who got absolute `[60, 80]` from a `#242` script before v5 becomes `[80, 100]` after loading.

Fix: check whether any shipped script calls `#242` on a hero profile. If one does, the migration can't tell the two
cases apart, so accept the risk and note it in `notes/save-format.md`. Otherwise, document that it is safe.

### M5. Carry restricted to Little John and MerryManC: regression risks
**Status: fixed / checked (R34).** Mission check: no script reads a carried or hidden body. The SCOT skill-0x19 flag makes H02, H04, H10 and Tac21 require a carrier in the team (`IsTeamValid`, `26 → 25`). `AreAllEnemiesInsideHS` (`0x571ef0`, H03 and Str03) only needs the zone's soldiers to be dead, KO or tied. The restriction stays. `rhactions` now has Little John carry (verified run). `notes/actions.md` is updated. New test `actions::legup::tests::merrymanc_carries_a_body_hanging` covers skill 26, 185/186/188, the body at 120/121/179, and dir − 4.
`engine/src/actions/mod.rs:1829-1837`

The restriction matches Game.exe (confirmed above). But:
- **No mission has been checked** for objectives or AI situations that assume another hero can hide a body,
  especially in missions before Little John is rescued (S01/S02 and early H-missions) or ones where he is not
  deployed. Scripted carries (`RecordTakeCorpse` #63, in `script/player.rs:418`) bypass `can_order`, so scripted
  cutscenes are not affected. Hiding bodies so patrols don't raise the alarm is now impossible without Little John.
  The original is the same, but the automated playthrough (`playthrough.rs`) may have relied on Robin carrying
  bodies; it has no `Order::Carry` use, so it would not notice.
- `engine/src/bin/rhactions.rs:112` still orders **Robin** to carry a body. That diagnostic now fails at that step
  with "cannot carry". Switch it to Little John.
- `notes/actions.md:1059-1061` still says "Open [bin, not applied] … the engine still lets every hero with
  101 / 102 carry". That is stale after `d3aca31`; update it.
- The QuickAction launch check and the context cursor depend on `can_order`, so they follow the restriction. Their
  test coverage is only Robin's negative case in `game.rs:3299`. No test covers MerryManC (skill 26): the hanging
  anims 120/121/179 and order 185 with `carried_body`'s `CARRY_BODY_TURN`. MerryManC does have anims 101/102 and
  185/188 (checked with `tools/rhanim.py`), so the gate passes for him.

### M6. Plan mode now ends after one planned click
**Status: fixed (R34).** `settle()` moved from `sync_hud` to the end of `Session::handle_event` (one event = one click, after all of that click's orders are stored). The horn and settle lines in `notes/actions.md` are updated.
`engine/src/actions/quick.rs:369-373`, `main.rs:1013`

This matches the binary: `0x490f10` posts `FUN_00549250(6, 0)` after `+0x170`. It is still a behaviour change for
players:
- Building a multi-order slot (`MAX_SLOT_COMMANDS > 1`) is now only possible through engine expansions.
- Pressing the plan key again goes to the next slot (`plan_key` → `(s + 1) % 3`), which clears `fresh`.

Also, `settle()` runs inside `sync_hud`. If anything calls `sync_hud` between two `plan()` calls that belong to the
same click (`apply_hud` paths, for example), a group order would end plan mode after the first hero.

Suggestion:
- Call `settle()` only from the frame loop, not from `sync_hud`. Today it is effectively per-frame, but that is
  fragile.
- Update the stale `notes/actions.md` line 43 ("horn … leaves plan mode while planning **[eng]**").

---

## Low

### L1. `GOODLUCK -5` sets negative clovers
**Status: fixed (R34).** The value is read as u32 (the binary's unsigned store) and saturated to `i32::MAX`, so it can no longer go negative.
`engine/src/ui/console.rs:170-176`

`scan_u("-5")` wraps to `-5`. The handler assigns that to `bonuses.clovers` and `campaign.clovers`. The binary
stores the unsigned value, so `n as u32` is only printed. A negative clover count can break `CLOVER_CAP` checks and
the HUD. Fix: clamp to `0..=CLOVER_CAP*N`, or store it as u32 semantics.

### L2. Options panel is taller than the minimum window
**Status: fixed (R35).** The panel now uses the original scroll height, 568 px (`PIC 0xa2` 3-sliced, `notes/hud-menus.md`). The six graphics toggles sit in two columns of three, and every row offset is an `OPT_*` constant shared by layout and drawing. At 800×600, `py = 16`. The overlapping "Shortcuts" row label was dropped; the help line explains the key-set buttons on hover. Test `ui::menu::tests::options_fit_the_minimum_window` checks that nothing is off screen or overlapping at 800×600.
`engine/src/ui/menu.rs:1442, 2239`

The Options panel is now 696 px tall. The window minimum is 800×600 (`main.rs:2122`), so `py = (600-696)/2 = -48`
and the title and first slider are off-screen at that size. This was already true at 676 px; the two new toggles
make it worse. Fix: scroll the panel, or use a two-column toggle layout when `vh < ph`.

### L3. `PAM` is reset every mission
**Status: fixed (R35).** `DAT_006c07de` is a process global, not campaign state. It is saved and restored by the AI serializer (`0x4148b0`). The engine mirrors it with `ui::console::{pam, set_pam}`: the cheat sets it, every new mission's `Ai::stupid_melee` starts from it (`main.rs` session load), and loading a mission save sets it from the save. The campaign format is unchanged.
`engine/src/ai/mod.rs:472`

`DAT_006c07de` is a global in Game.exe, so it lasts across missions until the cheat toggles it again. The engine
stores it per `Ai` and resets it on each mission load. The value is saved in mission saves (good).
Fix: if fidelity matters, move it to the session or campaign.

### L4. A stale `dialog_box` can swallow the first click of the next dialogue
**Status: fixed (R34).** `dialogue_skip_line` clears `dialog_box` and `dialog_press` when the queue empties.
`engine/src/main.rs:1278-1283, 1976`

`dialog_box` is never cleared when the dialogue queue empties. A click before the first draw of a new dialogue is
hit-tested against the old rectangle. A click outside its buttons does nothing; before Round 32 any click advanced
the line. This needs a click within the same frame as the popup opening, so it is unlikely.
Fix: set `dialog_box = None` in `dialogue_skip_line` when the queue becomes empty.

### L5. Phalanx join can self-link if `i` is already an end of the line
**Status: fixed (R34).** `phalanx_slot` skips a line end that is `i` itself.
`engine/src/ai/phalanx.rs:296-332`

`try_shield` computes `phalanx_slot` (through `nearest_bearer` → `line(b)`) **before** `self.phalanx.unlink(i)`. If
`i` is still linked (for example, entering from `ADVANCING_WITH_SHIELD` before `prune_phalanx` has run that tick),
`pv` or `nx` can be `i` itself, which inserts `prev[i] = i`. `line()` stops on cycles, so this does not panic, but
the line state is wrong. Fix: call `unlink(i)` before `phalanx_slot`, or reject `pv == Some(i)` / `nx == Some(i)`.

### L6. The playthrough "training raised experience" check can no longer fail
**Status: fixed (R34).** The check compares against `base_experience(profile)` and also accepts nonzero `exp_progress`.
`engine/src/playthrough.rs:594`

Since v5, every member starts with the profile base (Robin is `[20, 100]`), so
`m.exp[0] > 0 || m.exp[1] > 0` is always true. Fix: compare against `c.base_experience(m.profile)`, or snapshot the
levels before the run.

### L7. `reserve_spawned()` treats any non-coin dynamic bonus as "piles already laid out"
**Status: fixed (R35).** There is no mission-save bump. Piles and trophies the camp lays carry `BonusItem::area == RESERVE_AREA` (`-2`), which the saved dynamic bonuses already hold. `reserve_spawned` and `reserve_left` count only those. A legacy save's area −1 pile counts while it sits on a pool sprite. Test `world::bonuses::tests::only_camp_laid_bonuses_mark_the_reserve`.
`engine/src/world/bonuses.rs` (`reserve_spawned`)

If a dynamic bonus appears in HQ before `#199/#200` names the points (for example an item dropped by a script), the
reserve is never spawned. Fix: keep an explicit `reserve_laid: bool` in `BonusSystem` and save it with the
bonuses.

### L8. Mission saves are rejected unless the version matches exactly
**Status: open (policy).** Exact-version rejection is kept.
`engine/src/save/mission.rs:178-181`

The version went from 14 to 18 in these rounds, and `read` refuses anything but 18. Existing quicksaves from
Round 30 and earlier no longer load, and the slot list shows the error. If that is the intended policy, say so in
the save/load UI ("save from an older build"). Otherwise, add per-field version gates: the new fields are
`stupid_melee`, `phalanx`, shield `cover`, `invulnerable`, `experience` and `level_ups`. Campaign v5 and settings v5
migrate correctly and have tests.

---

## Test gaps
- No test for console input routing in HQ (H1) or for mouse events while the console is open (M1).
- No campaign round-trip that picks up an HQ reserve pile and checks stock plus inventory (H2).
- No MerryManC carry test: skill 26, the hanging anims 120/121/179, and the `dir − 4` body facing.
- No test that a radio report proceeds after 30 ticks when its bark is filtered out with audio attached (M2).
- No test that the `MERRYMAN` cheat keeps a returning lost member's experience (M3).
- The arrow XP award is not tested against an already-dead target. `health_of(target) <= 0` is checked after
  `on_hit`; a corpse can't normally be targeted, but a `ShootTarget` / stray-arrow path could award 20 XP
  repeatedly. Add a test or guard on "alive before the hit".
- `rhactions` diagnostic (M5) is not covered by CI.

## Verified OK (no action)
- Settings v5 migration: v4 files force both animation toggles on, and this is tested.
- Campaign v5 migration: tested for Robin and a Merry Man.
- Mission save v18 round-trips the new action state (`invulnerable`, `experience`, `level_ups`), the shield `cover`
  flag, the phalanx and PAM.
- The deflected-missile path sets `target = usize::MAX`, and `missile_landed` guards that value, so there is no
  panic.
- Experience from Sherwood flows into the mission (`apply_campaign_to_scene`) and back out on mission end
  (`absorb_hero_experience`).
- The scene, AI and console are rebuilt per mission, so nothing leaks between missions except L3's intended global.
- Dialogue Escape / Skip / End handling and ducking follow the `dialog_popups` lifetime correctly.
