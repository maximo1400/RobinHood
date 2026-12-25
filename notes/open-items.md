# Open items

One place for what the engine still does not do, or does only approximately. Details live in the linked
notes; keep this list in sync when an item is closed or found.

## Gameplay not modelled
- None known.

## Approximate (inferred values)
- None left. No `[inf]` is left in the code. Engine-only choices are tagged `[eng]`, in the AI each with its reason.

## Upgrades queue [eng]
Engine-only improvements over Game.exe, in the order they are being done. Move an item to "done" with its commit.
- In progress: accessibility options (colour-blind palette, voice captions); built-in Bink decoder (no ffmpeg);
  HD character sprites (optional upscaled pack, like the HD backgrounds).
- Gamepad: SDL3 gamepad support (cursor, select, orders, QuickActions, camera, pause and speed).
- Autosave and rewind: autosave at mission start and every few minutes, plus a short in-memory rewind.
- Windows and macOS builds with CI (build and data-free tests on all three).
- Done: language folder found like the launcher, `$RH_LANG` to choose (untested on a non-English copy).
- Done: game speed `[` / `]` and the Pause key (e058c75); pause-and-order was already there (Space).
