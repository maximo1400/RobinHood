# Open items

One place for what the engine still does not do, or does only approximately. Details live in the linked
notes; keep this list in sync when an item is closed or found.

## Gameplay not modelled
- None known.

## Approximate (inferred values)
- None left. No `[inf]` is left in the code. Engine-only choices are tagged `[eng]`, in the AI each with its reason.

## Upgrades queue [eng]
Engine-only improvements over Game.exe, in the order they are being done. Move an item to "done" with its commit.
- In progress: characters made from scratch. The first prototype ("Sorrel", 30 of 142 actions, `RH_ARCHER`) is on branch
  `t3/prototype-original-archer-pipeline`, not merged; next would be a ladder climb, a sword exchange and a paired lift.
- Waiting (asked for on 2026-12-25, put off because the computer was overloaded): Robin remade, standing (3) and walking (6)
  first, in the original's style. Every frame is one 3D pose drawn from 16 sides, so: fit a skeleton to the 16 views of
  each original frame (soft capsules in the costume's colours), pose a detailed Robin in Blender with it, render at 2x
  in the original's boxes and pack as `Characters/*.rhc`, which needs no change to the engine. Unlike Sorrel he keeps the
  original's gait and costume. Begun in `~/.cache/robinhood-rs/remake/robin` (`look.py`, `hull.py`: finding the camera).
- Waiting for the same reason: trees of the towns, third try (branch `remake-town-trees-3`), and a check of the upscaled
  characters on the remade ground.
- Done: built-in Bink decoder, no ffmpeg (`engine/src/video/bink/`; reads its tables from the game's `binkw32.dll`).
- Done: CI on Linux, Windows and macOS, release workflow on `v*` tags (its publish step and the Windows / macOS binaries with game data are untried).
- Done: Options → Accessibility (colour-blind-safe colours, voice captions, sight key hold / toggle, reduced flashes).
- Done (2026-12-25): the AI upscaling run on Colab (x4plus): all characters, scenery, backdrops, interface and both cutscenes; sizes in `notes/rendering.md`. Left original: water splashes and the marks above heads. Checked in stills only, not yet by playing.
- Done: gamepad (SDL3, hot-plug; virtual cursor, clicks, camera, QuickActions, pause and speed, menus;
  Options → Game switch and cursor speed). Tested with synthetic SDL gamepad events only, not on a real pad yet;
  a profile name still needs the keyboard.
- Done: autosave (start, then every 3 min) and F6 rewind (2 minutes in 10 s steps).
- Done: language folder found like the launcher, `$RH_LANG` to choose (untested on a non-English copy).
- Done: game speed `[` / `]` and the Pause key (e058c75); pause-and-order was already there (Space).
