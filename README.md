# rhtlos-rs — Robin Hood: The Legend of Sherwood, open-source engine reimplementation

A clean-room reimplementation of the engine of *Robin Hood: The Legend of Sherwood* (Spellbound, 2002),
written in Rust + SDL3, together with the reverse-engineering notes and tools it is built from.

> ⚠️ **No game data is included.** You need your own copy of the original game (the GOG release was used).
> The engine reads the original files at run time; nothing from the game is distributed here.

## Status

Work in progress, but playable from the main menu to the end of the campaign:
- **Presentation:** missions render with the original art, animations, wall occlusion, shadows and night/fog
  lighting. The intro and outro cinematics play through a built-in Bink decoder.
- **Audio:** ambient soundscapes, music, spoken mission dialogue, positional actor voice barks, footsteps,
  and combat/item sound effects play through the mixer.
- **Missions:** mission scripts run.
- **Campaign:** Sherwood, the campaign map (including strategic defences, coats of arms and ambushes), team selection and save/load work.
- **Heroes** can be moved RTS-style, climb ladders and stairs, jump gaps, sneak, fight with swords
  (context melee with optional auto-continue, and right-drag sword strokes, which also open one), punch, shoot,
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
- **SDL3 ≥ 3.4** installed system-wide (Arch: `pacman -S sdl3`), or let Cargo build it: the
  `sdl3-from-source` feature compiles the SDL3 source bundled with the `sdl3` crate and links it statically
  (needs CMake and a C compiler). Use that where SDL3 is not packaged, and on Windows and macOS.

Nothing else is needed. ffmpeg is no longer used: the Bink cutscenes are decoded in the engine, with tables
read from the game's own `binkw32.dll`.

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

### Windows and macOS (or Linux without SDL3 3.4)

Add `--features sdl3-from-source` to every `cargo build`, `cargo test` and `cargo run`; the first build takes a
few minutes longer while SDL3 compiles.

- **Windows:** install Rust with rustup (MSVC toolchain), Visual Studio Build Tools with the C++ workload, and
  CMake (`winget install Kitware.CMake`).
- **macOS:** `xcode-select --install`, then `brew install cmake`.
- **Linux:** CMake plus the X11/Wayland/audio development headers SDL should support (see
  `.github/workflows/ci.yml` for a Debian/Ubuntu list).

```sh
cd engine
cargo build --release --features sdl3-from-source
cargo test --release --features sdl3-from-source -- --test-threads=4
cargo run --release --features sdl3-from-source -- --data /path/to/game
```

Profiles, saves and HD packs go to `%LOCALAPPDATA%\robinhood-rs` on Windows (profile-less settings to
`%APPDATA%\robinhood-rs`) and to `~/Library/Application Support/robinhood-rs` on macOS; on Linux, to the XDG
data and config directories.

CI ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)) builds and runs the data-free tests on Linux,
Windows and macOS. Pushing a `v*` tag runs [`release.yml`](.github/workflows/release.yml), which attaches
per-OS `rhviewer` + `rhhdpack` archives (no game data) to a GitHub release.

### Optional: HD backgrounds

Options → *HD scenery and menus* draws the level backdrops from a 2× AI-upscaled copy when you zoom in
(character art has a separate option below). The copy is built on your machine, from your own game data, with an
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

   Packs go to `<data dir>/robinhood-rs/hd/` (Linux `~/.local/share`, see above for Windows/macOS; or `--out DIR` / `$RH_HD_DIR`); the upscaler can also come
   from `$RH_UPSCALER` or `PATH`. All 20 backdrops take about 2.5–3 hours on an integrated Intel Iris Xe and
   about 770 MB of disk. The build is resumable: run it again to finish or update (packs made from a
   different version of a game file are rebuilt).
3. Turn on Options → *HD scenery and menus*. Levels without a pack keep the original backdrop.

### Remade textures

Options → Game → *Remade textures* (on by default) draws new art in the original's style in place of the parts that look
worst when enlarged: the ground and trees of Sherwood
and of the three crossroads maps, the parchment
behind messages and the pause menu, the campaign map, and all interface lettering, which is now sharp at any size. It
needs no pack. The pictures and how they were made: [`engine/art/remade`](engine/art/remade/README.md).

### Optional: HD characters

Options → Graphics → *HD characters* uses locally built 2× sprite frames above 1× zoom.
Start with Robin or the six heroes. Use your own installation and the same Real-ESRGAN
download as above. No upscaled art ships with the engine. Keep your packs local.

```sh
cd engine
cargo run --release --bin rhhdpack -- --characters RobinHood --upscaler /path/to/realesrgan-ncnn-vulkan
cargo run --release --bin rhhdpack -- --characters heroes --upscaler /path/to/realesrgan-ncnn-vulkan
cargo run --release --bin rhhdpack -- --characters "RobinHood,Guard A00,Blip00" --list
```

`--characters scenery` builds the map animations, opened-up buildings, drawbridges, trees, carts and animals
(17,794 frames, about 320 MB). They are switched with *HD scenery and menus*, so they match what is around them.

Use comma-separated file names from `DATA/Characters/` without `.rhs`. `Blip00` is the silhouette
used for unrevealed enemies. The builder skips completed poses on reruns. Missing poses draw
normally, and picking always uses the original art. For a quick non-AI trial use
`--upscaler builtin`. A later Real-ESRGAN build replaces those frames.

The six heroes need about 210 MB with the built-in scaler. `--characters all` includes
387,013 unique frames and may take about 40 hours on an Iris Xe, extrapolating from the
backdrop benchmark. Allow several GB. See the [measurements and limitations](notes/rendering.md#hd-characters-eng).

### Optional: build the HD packs on a Google Colab GPU

A slow or missing GPU is no obstacle: [`tools/colab/upscale.py`](tools/colab/upscale.py) runs the same
Real-ESRGAN model on Colab (Linux and macOS, through Google's official command-line tool).

```sh
uv tool install google-colab-cli && colab usage   # once: sign in; only the Colab permission is needed
cd engine
D=~/.cache/robinhood-rs/colab/heroes
cargo run --release --bin rhhdpack -- --characters heroes --batch $D   # writes the images to upscale
python3 ../tools/colab/upscale.py $D                                   # up, upscale, down
cargo run --release --bin rhhdpack -- --characters heroes --batch $D   # builds the packs
```

The model smooths fine grain (soil, straw, stone) away, so `rhhdpack` puts it back from the original art. Use
`--detail 0.5` for half of it or `--detail 0` for the smooth look, `--texture 0`
to leave out the finer grain added where the result is still too soft; only the last step runs again, without a GPU.

`--batch` works for `--levels`, `--all` and `--interface` (menus, HUD, fonts, loading screen, minimaps) too, and
`tools/colab/video.py MOVIE.vid WORK_DIR` makes an HD copy of a cutscene. All of these follow Options → *HD scenery
and menus*. The interface pack shows at UI sizes above 1×, so choose 1.5× or 2× if your window has room. The images go only to your own private runtime, which is
released (and so deleted) at the end, even after an error. Colab bills no overage: an account without
compute units drops to the free limits, and buying more is always a manual step. The script also stops
by itself when the balance reaches `--reserve` (5 units unless you say otherwise).

## Layout

| Path | What |
|---|---|
| `engine/` | The engine (`rhviewer` crate): formats, rendering, scripts, navigation, AI, actions, text, audio, UI |
| `rhvm/` | Standalone interpreter for the game's `.scb` mission-script bytecode |
| `tools/` | Python format decoders used for the reverse engineering |
| `notes/`, `NOTES.md` | File formats and engine behaviour, with Game.exe addresses and confidence marks |

## Legal

This project contains no code or assets from the original game. Behaviour was documented by analysing the
game's files and executable and then reimplemented independently. *Robin Hood: The Legend of Sherwood* is a
trademark of its respective owners.
