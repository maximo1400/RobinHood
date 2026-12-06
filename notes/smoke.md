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

## Run 2026-12-04, round 14 (seeds 1 and 2, all 39 missions)
- **78 runs, 0 flagged**: no panics, no script errors, no stuck heroes, no save mismatches. 24 runs reached an
  outcome within 3000 ticks (15 victories, 9 defeats); four runs logged 1–3 script diagnostics.
- **Fixed during the round:**
  - Save mismatches (H05, Str03): the hero knock-down state (`flat`, `get_up`, `rising`, `resume`) is now
    serialized. Save version is now 4.
  - S05 "stand-up": the crouched Little John was not standing up on his own. A guard sweep floored him
    (anim 46, which un-crouches) two ticks after the walk order, and with no KO points he lay until the
    next order. In Game.exe the sweep element only suspends the move element (`FUN_0046ad00` code 2,
    `notes/actions.md` §4), so the engine now resumes the walk after the get-up.
  - The other "stuck" heroes were walks stopped by a hit reaction (40). That is a pause in Game.exe too, so
    the walk now resumes after the reaction. The detector skips a hero whose walk is paused
    (`Scene::hero_walk_pending`) instead of ignoring recent hits.
  - PC KO: period 64 (profile `+0x8e`) and scale = current health (was 500 / 100, read from the wrong vtable).

## Run 2026-12-06 (seed 1, all 39 missions; Debut release + beggars round)
- **Debut (`EmbTut_FoC_EC`) is OK.** No errors or diagnostics. Its soldiers now leave the script hold after
  `RecordUnlockAI`: 11 of them hold one-point guard posts, while 49 and 58 walk under AI control. The merry men
  join once `cible_merry_men02` is hit **[obs: test]**.
- **36 of 39 runs are OK.** No panics and no script errors.
- **3 runs flag AI save mismatches.** These come from AI fields that are not serialized yet (`ai/*`):
  - **Emb02 and H04:** a soldier in `main=3, sub=73` with `until=u64::MAX` reloads as `main=1, sub=9`.
  - **H07:** a `CVPM` civilian's AI `meter` reloads with a different value.
  - **[inf]:** these may show up now because the NPCs the script released are live AI agents earlier than
    before.
- **Beggar payment counters** (`BeggarSystem::paid_counts`) are not saved yet. rhsmoke never pays a beggar, so
  this run does not exercise them.

## Run 2026-12-06, round 22 (seeds 1 and 2, all 39 missions)
- **78 runs, 0 flagged**: no panics, no script errors, no stuck heroes, and no save mismatches.
- The Emb02, H04 and H07 mismatches from the earlier run are fixed. They came from AI state that was not saved:
  - the seek-point route and the `RHSeekPoint` busy/taken state;
  - the `invisible` set and `turn_wait`;
  - melee fatigue and exhaustion.
- Save version is 11.

## Run 2026-12-06, round 24 (seeds 1 and 2, all 39 missions)
- **78 runs, 0 flagged**: no panics, no script errors, no stuck heroes, and 0 save mismatches **[obs]**.
- Save version is 12 (adds `SessionState::minimap_reveal`, `AiEvent::SearchNothingFound`, `Ai::seek_flags`, and `Ai::seek_beggars`).


## Run 2026-12-06, round 27 (seeds 1 and 2, all 39 missions)
- `rhsmoke` now mirrors the game's second defeat path: when the script reports no outcome, `game::party_down`
  (every living hero dead, tied or held, `0x4c72bd`) ends the run as a defeat, printed `outcome=PartyDown@t`,
  and the summary counts `party-down defeats` (review R26 P3-4).
- **78 runs, 0 failed** (stuck=0, savemismatch=0 everywhere). Outcomes: 8 victories, 9 script defeats,
  **52 party-down defeats**. These were invisible before (the runs carried on with a dead party). Spot checks
  (H01, H02, Tac06, S05 seed 1): every hero dead (health ≤ 0); none were false positives from the `hero_held`
  rule. The random smoke orders simply get the party killed. A party-down count much higher than the death
  count in a later run would point at `hero_held`.
