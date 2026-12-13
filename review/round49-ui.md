# Round 49 UI review

Line references describe the code before this change.

## Confirmed bugs

### Failed overwrites could change the old save’s campaign

- Cause. `game.rs` lines 1514–1534 and 1554–1556 replaced or removed the campaign file as soon as Save was requested. The mission write could still fail in `main.rs` lines 2849–2868. Campaign write errors only went to stderr.
- Fix. Queue the command without disk changes. Stage campaign data beside the slot, write the mission using the existing atomic writer, then publish the campaign file or remove a stale one. Propagate errors to the save toast. The file formats are unchanged.
- Test. `failed_mission_write_preserves_previous_campaign` injects a mission write error for both campaign and standalone overwrites and checks the old bytes and directory contents. It also checks successful replacement and removal.

### Quickload could bypass a confirmation

- Cause. `main.rs` lines 2545–2568 route global shortcuts before the menu. `ui/menu.rs` lines 522–527 excluded overwrite, save deletion and profile deletion prompts from input capture.
- Fix. Suppress global hotkeys for all menu confirmations and profile dialogs.
- Tests. `save_overwrite_and_delete_confirmation_flow` checks save confirmations. `menu_window_events_keep_logical_size_and_cancel_presses` checks profile deletion.

### Lost releases left gestures active

- Cause. In `ui/menu.rs` lines 676–681, 724–734 and 807–815, a missed release left the slider following the pointer or a button pressed. In `main.rs` lines 1476–1480, 1532–1536, 1645–1649 and 2003–2015, popups could swallow a release while retaining a drag or the held modifier. Focus loss had no cancellation path. Pause and map screens also receive releases for presses begun in play.
- Fix. Cancel pending input on focus loss and when the menu or a modal takes control. Clear the double-click history across interruptions. Preserve the selection and the popup’s own button handling.
- Tests. `focus_loss_and_modal_input_drop_unfinished_gestures` uses a software surface and checks focus loss and a victory prompt. The menu window test checks slider and button cancellation.

### Scaled menu hit areas shifted during resize

- Cause. `main.rs` lines 2527–2532 and 2554–2556 use logical pixels. `ui/menu.rs` lines 624–626 overwrote the logical size with raw dimensions until the next frame, so subsequent clicks in that event batch used the wrong layout.
- Fix. Apply the configured scale and rounding when handling resize events.
- Test. The menu window test checks a 1920 × 1200 resize at 2× before another frame is drawn.

## Checked and found fine

- The all-target release build finished without warnings. The release suite passed 615 library and 29 binary tests with four threads. Headless smoke seeds 1 and 2 completed all 78 runs with zero failures and 50 party-down defeats.

- Missing settings fall back to defaults. Invalid settings produce a warning and use defaults. Audio initialization failures disable sound. A missing movie or decoder advances the cinematic flow.
- The mission load path replaces the session only after successful decoding and reconstruction. Failed loads clear the pending campaign slot.
- The renderer caches frames and limits HD tile uploads. A release microbenchmark over 500,000 iterations measured binding resolution at 31 ns for WASD and 4,082 ns for custom bindings. Borrowing a cached value took under 1 ns per iteration in the same loop. This small saving did not justify adding cache invalidation. No performance edits.

## Open points

- The mission and campaign are separate files. A crash or filesystem error between the two final renames can still leave a mismatched pair. The simulated failure covers the mission write, not power loss or a physical full disk.
- Headless checks do not exercise a desktop compositor, hardware fullscreen transitions or real audio devices. No changes to original behavior marked [bin].
