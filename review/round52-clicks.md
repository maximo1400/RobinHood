# Round 52 mission clicks

From `engine/`, with the installed game at `../game` or `RH_GAME_DIR`, run

```sh
SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy cargo test --release --bin rhviewer mission_clicks -- --ignored --nocapture
```

The long test is opt-in. The ordinary suite runs the four mission fixtures in `portrait_pause_heal_and_pickup_boundaries` and `unarmed_ground_click_beside_bow_target`. No window, audio device or extracted assets are needed.

## Bugs reproduced

| Player symptom | Cause and fix | Regression |
| --- | --- | --- |
| Right-clicking a portrait could send heroes walking behind the HUD. | Only left presses were intercepted after the HUD checked its own shortcuts. Consume right presses and releases over controls, preserving the horn and slot actions. | Emb01 reproduced this with a new move in the plan slot. The portrait case now requires an empty slot. |
| A click during Space pause could queue a map order or change selection. | Space stopped the clock while dispatch still processed map gestures. Cancel pending input at the transition and block map selection and orders while paused. Camera movement and zoom remain available. | Check the plan slot and unfinished press, then resume and click a hero again. |
| In H03, a valid Heal cursor over a wounded teammate led to selection instead of healing. | Only right click checked an armed Heal against heroes. Left click now sends Heal to the pointed hero before ordinary selection. | Arm from the portrait strip, cancel with Escape, rearm from the keyboard and require the exact healer, order and patient. |
| Clicking beside a pickup could give a hand cursor and a pickup order on bare ground. | Both pickup systems expanded the frame by five map pixels. Test the drawn pixels and use the same tick for hover and dispatch. Shaded bases remain clickable, including EmbTut scroll 0's anchor. Without a sprite bank the frame bounds apply. The existing distant-zoom aid remains. | Emb04 reproduced this two pixels outside a bonus. At 1× and 1.5× test clear ground beside bonuses and scrolls for a ground cursor and move. |
| In Tac04 two heroes ignored an unarmed move near an archery target at 0.6× zoom. | The proximity pick found bow target 11. Its arrow flag alone took the click into the interaction branch, where there was nothing to do. Unarmed dispatch and hover now fall through for arrow-only targets, consistent with the default pointer flags in the round 44 notes. | Check both paths and run flags at the Tac04 starting position with the 1600×900 view. |

## Method and limits

Each fresh Session uses a software surface and the mission's initial script state. The three configurations are 1024×768 at zoom 1 and UI scale 1, 1600×900 at 0.6 and 1.25, and 1920×1080 at 1.5 and 1.5. Cameras are positioned for each sample and clamped at the edges. The check reads sprite bank pixels, HUD geometry, navigation stops and door polygons. It sends SDL motion, button and key events through the session and reads the synchronized HUD cursor. The pause menu uses the actual GameFlow state transitions and Menu event handler separately from the running desktop event loop.

Z captures the next click in a real QuickAction slot. The test reads its complete command through the launch validation callback on a detached plan. This checks the hero and target ID or landing coordinates even when two objects have identical cursor art. The overlap fixture places a second guard sprite at the same depth and pixel as the first. Knockout fixtures supply a lying animation and character state, and Heal supplies missing health. The test restores these fixtures between cases. Ground movement bypasses planning and checks each selected mover's endpoint and walk/run state on consecutive clicks.

The sweep samples mission starts, without playing through objectives. It checks dispatch, not subsequent path completion, animation effects or damage. A stored context command identifies the recipient and modifier, with the final melee or body action chosen at execution. It does not exercise every facing, inventory item, locked gate, HUD carousel page, key remap or transition between screens. It checks cursor state, without comparing rendered cursor images. The smoke runs cover simulation separately.

## Other observations

- Emb02's destination shifted three pixels because the hero footprint needed clearance. Compare the exact resolved group destinations.
- S05's plain pointer over a poor civilian correctly produced no hostile action. The ground sample requires a clear point. At distant zoom, bonus 4 also overlaps the York ladder stop's interaction radius. The test checks that pickup's actual ID and cursor before looking for an exposed stop.
- Two existing Emb01 tests aimed at the transparent gap halfway down bonus 0's 12×30 frame. The bank reports the transparent key at (6, 15). The collection test now asserts the key and a miss there. Both tests use a drawn pixel lower in the frame for the positive hit, cursor eligibility, collection and disappearance checks.

## Results

The final sweep ran all 39 missions in each configuration in 63.37 s. It recorded 1,899 passes and 597 unavailable cases, with zero disagreements. Each row counts mission/display combinations. The pickup boundary probes only run at exact zoom and above, since distant zoom deliberately offers a larger minimum pick size.

| Case | Passed | Unavailable and why |
| --- | ---: | --- |
| Mission and sprite selection, portrait, map edge, story, dialogue, Space pause, pause menu | 117 each | 0 |
| Shift and box group | 104 | 9 without a second exposed hero, 4 boxes outside the playfield |
| Walk and double-click run | 106 | 11 without a reachable sample shared by the selection |
| Guard | 114 | 3 without an exposed actionable hostile |
| Overlapping guards | 114 | 3 without a hostile |
| Fallen guard | 108 | 9 without an exposed actionable body |
| Teammate | 39 | 69 without a valid revive for the lead, 9 solo |
| Bonus | 78 | 39 without an eligible pickup |
| Scroll | 37 | 78 without an eligible scroll, 2 without an exposed sample |
| Ground beside bonus / scroll | 52 / 26 | 26 / 52 without an eligible bare-ground sample |
| Open door | 78 | 39 without an eligible door |
| Ladder | 38 | 78 without an eligible stop, 1 without an exposed sample |
| Interactive object | 57 | 60 without an eligible object |
| Bow | 114 | 3 without an exposed legal target |
| Heal | 15 | 102 without a usable visible slot |

The release build of all targets was warning-free. The two-seed smoke run completed 78 runs with zero failures and 50 party-down defeats. A verbose follow-up traced 16 nonfatal script diagnostics to duplicate subordinate assignment in Emb09, an HQ method outside the HQ mission in Sherwood, and attempted money confiscation from non-human entities in Tac03 and Tac21. These remain outside input handling. The abilities sweep ran 7,281 checks across 39 missions with zero issues and 934 notes, including 707 cases without a removable target.

After merging local main at `0c77dac`, `cargo test --release -- --test-threads=4` passed all 643 library tests and 31 application tests. The application suite took 4.90 s including the two new short regressions. Its only ignored test was the separate full sweep reported above.
