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
  Windows and macOS builds with CI.
- Done: gamepad (SDL3, hot-plug; virtual cursor, clicks, camera, QuickActions, pause and speed, menus;
  Options → Game switch and cursor speed). Tested with synthetic SDL gamepad events only, not on a real pad yet;
  a profile name still needs the keyboard.
- Done: HD character packs (rhhdpack, Options → HD characters); the AI upscaler run itself is untested here.
- Done: autosave (start, then every 3 min) and F6 rewind (2 minutes in 10 s steps).
- Done: language folder found like the launcher, `$RH_LANG` to choose (untested on a non-English copy).
- Done: game speed `[` / `]` and the Pause key (e058c75); pause-and-order was already there (Space).
