# Headless smoke run (`rhsmoke`)

`cargo run --release --bin rhsmoke -- [--mission M]... [--seeds 1,2] [--ticks N] [-v]`

For each mission, the tool loads the scene, script, AI and actions as `main.rs` does. It then plays 3000 ticks
with scripted player orders: move, act, pick up and crouch. It saves and reloads mid-run, and reports panics,
script errors, stuck heroes and save/load mismatches.

## Run 2026-12-04 (seed 1, all 39 missions)
- **No panics, and no script errors.**
- **Fixed during the round:**
  - Saves dropped mid-climb, door and jump state (`ClimbState` is now serialized).
  - Saves dropped the script host's `production`, `screen_effect` and `dialog_boxes`.
  - Save version is now 3.
- **9 missions flagged; none is a crash:**
  - **"Stuck" heroes:** H03, H05, H10, S04, S05, Str01, Str02, Tac19. In almost every case the hero was being
    hit by guards when the move order arrived. A hit interrupts movement, so these are expected **[inf]**. One
    exception: in S05, Little John stood up out of a crouch on the tick after the order. Check whether the
    stand-up cancels the walk.
  - **Save mismatch** (H05, Str03): after a reload a hero plays anim 40 instead of the knock-down anim 44.
    The new knock-down state (round 13) is not saved yet.
