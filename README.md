# Robin Hood: The Legend of Sherwood — open-source engine reimplementation

A clean-room reimplementation of the engine of *Robin Hood: The Legend of Sherwood* (Spellbound, 2002),
written in Rust + SDL3, together with the reverse-engineering notes and tools it is built from.

> ⚠️ **No game data is included.** You need your own copy of the original game (the GOG release was used).
> The engine reads the original files at run time; nothing from the game is distributed here.

## Status

Work in progress, but playable from the main menu to the end of the campaign:
- **Presentation:** missions render with the original art, animations, wall occlusion, shadows and night/fog
  lighting. The intro and outro cinematics play when ffmpeg is installed.
- **Audio:** ambient soundscapes, music, spoken mission dialogue, positional actor voice barks, footsteps,
  and combat/item sound effects play through the mixer.
- **Missions:** mission scripts run.
- **Campaign:** Sherwood, the campaign map (including strategic defences, coats of arms and ambushes), team selection and save/load work.
- **Heroes** can be moved RTS-style, climb ladders and stairs, jump gaps, sneak, fight with swords
  (context melee with optional auto-continue or directional right-drag sword gestures), punch, shoot,
  carry and tie up bodies, revive and heal each other, free netted teammates, launch saved QuickActions
  from the HUD Horn or hotkeys, and use their items: purse (scatters coins), apple, catapult, whistle,
  meat, net, wasps' nest, ale and strangle, with thrown missiles drawn in flight.
- **Guards** patrol, see and hear (with bush concealment and dynamic cart/patch line-of-sight), chase, fight,
  dodge or resist with armour, react to lures/ale/wasps/nets, raise the alarm and wake their comrades.

Many details are still approximate. See [`NOTES.md`](NOTES.md) and `notes/`.

## Requirements

- **The original game data.** Extract the GOG installer with
  `innoextract --gog --language en-US -d game setup_robin_hood_*.exe`, so that `game/DATA/` sits next to
  `engine/`, or pass `--data /path/to/game`.
- **Rust** (edition 2024; tested with 1.99).
- **SDL3 ≥ 3.4** installed system-wide (Arch: `pacman -S sdl3`). Many distributions do not package SDL3
  yet; build it from source there.
- **ffmpeg** (optional) for the Bink cutscenes.

Without the game data the code still builds, and the tests that need the data are skipped.

## Build and run

```sh
cd engine
cargo build --release
cargo test --release -- --test-threads=4
cargo run --release -- --list          # mission names
cargo run --release -- H01_Lin_VL      # play a mission in a window
```

Controls and command-line options: [`engine/README.md`](engine/README.md).

## Layout

| Path | What |
|---|---|
| `engine/` | The engine (`rhviewer` crate): formats, rendering, scripts, navigation, AI, actions, text, audio, UI |
| `rhvm/` | Standalone interpreter for the game's `.scb` mission-script bytecode |
| `tools/` | Python format decoders used for the reverse engineering |
| `notes/`, `NOTES.md` | File formats and engine behaviour, with Game.exe addresses and confidence marks |
| `review/` | Independent reviews of the findings and their check scripts |

## Legal

This project contains no code or assets from the original game. Behaviour was documented by analysing the
game's files and executable and then reimplemented independently. *Robin Hood: The Legend of Sherwood* is a
trademark of its respective owners.
