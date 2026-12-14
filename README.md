# Robin Hood: The Legend of Sherwood — open-source engine reimplementation

A clean-room reimplementation of the engine of *Robin Hood: The Legend of Sherwood* (Spellbound, 2002),
written in Rust + SDL3, together with the reverse-engineering notes and tools it is built from.

> ⚠️ **No game data is included.** You need your own copy of the original game (the GOG release was used).
> The engine reads the original files at run time; nothing from the game is distributed here.

## Status

The campaign is playable from menu to epilogue, including Sherwood, strategic defences, team selection and saves. Missions use the original scripts, art, lighting, music and voices. Install ffmpeg for cinematics.

[Hero actions](notes/actions.md) covers stealth, combat, items, rescues and QuickActions. [Guard AI](notes/ai.md) covers patrols, sight, hearing and alarms. [Technical notes](NOTES.md) identify approximations.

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

### Optional: HD backgrounds

Options → *HD backgrounds* draws the level backdrops from a 2× AI-upscaled copy when you zoom in
(characters and sprites stay original). The copy is built on your machine, from your own game data, with an
upscaler you download yourself; nothing upscaled ships with this project.

1. Download Real-ESRGAN ncnn-vulkan (`realesrgan-ncnn-vulkan-*-ubuntu|windows|macos.zip` from
   <https://github.com/xinntao/Real-ESRGAN/releases>) and unpack it anywhere. It needs a Vulkan GPU.
2. Build the packs:

   ```sh
   cd engine
   cargo run --release --bin rhhdpack -- --all --upscaler /path/to/realesrgan-ncnn-vulkan
   cargo run --release --bin rhhdpack -- --levels H01_Lin_VL,Sherwood --upscaler ...   # just some levels
   cargo run --release --bin rhhdpack -- --list                                        # what is built
   ```

   Packs go to `~/.local/share/robinhood-rs/hd/` (or `--out DIR` / `$RH_HD_DIR`); the upscaler can also come
   from `$RH_UPSCALER` or `PATH`. All 20 backdrops take about 2.5–3 hours on an integrated Intel Iris Xe and
   about 770 MB of disk. The build is resumable: run it again to finish or update (packs made from a
   different version of a game file are rebuilt).
3. Turn on Options → *HD backgrounds*. Levels without a pack keep the original backdrop.

See the [engine](engine/README.md) and [VM](rhvm/README.md) guides. Python format decoders live in `tools/`.

## Legal

This project contains no code or assets from the original game. Behaviour was documented by analysing the
game's files and executable and then reimplemented independently. *Robin Hood: The Legend of Sherwood* is a
trademark of its respective owners.
