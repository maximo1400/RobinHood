# rhviewer — Robin Hood: The Legend of Sherwood engine (first piece)

Rust + SDL3 mission viewer. It is the first part of the open-source reimplementation. It loads a mission
(`.rhm`) and its level (`.rhp`), decodes the backdrop picked by the lighting mode, and draws the animated
map sprites, the hero start points and every BOYZ actor: soldiers, civilians, extra PCs and targets/props. The data comes from the sprite bank, and the sprites are
depth-sorted. A debug overlay shows walk areas, obstacles and paths.

You need your own copy of the game data (GOG version). It is never copied into this repo.

## Build

Requirements: Rust (edition 2024, tested with 1.99) and the system SDL3 (≥ 3.4, found via the normal
linker search path; on Arch: `pacman -S sdl3`).

```sh
cd engine
cargo build --release
cargo test            # parser tests run against ../game (or $RH_GAME_DIR) and are skipped if it is missing
```

## Run

```sh
cd engine
cargo run --release -- Emb01_FoA_EC                 # open a window
cargo run --release -- --list                       # list mission names
cargo run --release -- H01_Lin_VL --data /path/to/game --zoom 2 --overlay
```

`--data` is the game directory that contains `DATA/`. The default is `../game`, relative to the current directory.

Window keys: arrows / WASD scroll (Shift = faster), left or right mouse drag pans, mouse wheel or `+`/`-`
zooms, `0` resets the zoom, **F1** toggles the debug overlay, `L` toggles hero labels, `O` occlusion outlines, `M` wall masks, `N` night/fog tint, Space pauses the animation, Esc quits.

### Headless screenshots

```sh
rhviewer MISSION --screenshot out.png [--at X,Y] [--size WxH] [--zoom Z] [--time SECONDS] [--overlay]
rhviewer MISSION --screenshot full.png --full [--zoom 0.5] [--overlay]
```

This draws one frame into an offscreen SDL surface with the software renderer and does not open a window.
`--at` is the map pixel at the centre of the image. The default is the first hero start.
`--time` selects the animation time.

## Layout

```
src/lib.rs              library crate `rhviewer` (reusable by the engine)
src/formats/            pure-Rust parsers, no SDL
  reader.rs             little-endian cursor
  chunk.rs              MEUH/DUTY chunk container, sub-chunk lists
  backdrop.rs           .map/.min/.pak RGB565 images (bzip2 or zlib)
  bank.rs               robinhood.dic + memory-mapped robinhood.bks; paletted and raw row-span frames
  rhs.rs                .rhs animation sets, frame timing
  level.rs              .rhp: SPOK, STAT (walk areas + graph), WOAW, 007, FLIM, FARM, TUPO; other chunks kept raw
  mission.rs            .rhm: FOOT, POUF, BOYZ/SCOT, ZORG, RAIL, GULP; other BOYZ sub-chunks kept raw
  profile.rs            DATA/Configuration/profile.cpf character tables (PCs, soldiers, civilians)
  actors.rs             BOYZ TOTO/OILE/BORG/BOOM -> unified Actor list (needs profile.cpf)
src/gamedata.rs         case-insensitive file lookup, lighting-mode directories and fallbacks
src/scene.rs            mission -> animated, depth-sorted sprites (TICK_SECONDS lives here)
src/render.rs           SDL3 drawing (generic over window/surface), texture cache, debug overlay
src/main.rs             CLI, window loop, screenshot mode
```

## Conventions and assumptions

- One tick is 40 ms (25 ticks/s; main loop `FUN_0050f710`). A frame lasts `duration + 1` ticks (`FUN_005b7820`). See `notes/animation.md`.
- Map elements and patches: the frame's top-left = element `(x, y)` + frame `(x, y)`. The `.rhs` anchor is
  **not** applied. This was checked by comparing sprite pixels with the backdrop (for example,
  `Tronc_masquage` matches 70 % of its pixels; every alternative matches fewer).
- Characters: the frame's top-left = start `(x, y)` − object anchor (usually 150,150, the feet) + frame `(x, y)`.
- Depth sort by y. Elements use the largest y of their baseline polygon. Without a polygon they use y + anchor y,
  and without an anchor y + height. Characters use their feet.
- Actors (TOTO/OILE/BORG): `type` -> profile.cpf -> `Characters/<rhs>.rhs`, drawn in the idle animation (anim_id 0)
  with facing `dir & 15` (0 = up, clockwise) as the group index, anchored like heroes. A BOOM target uses its
  `anim`/`dir` group. If its .rhs is in `Characters/` it is anchored like a character, otherwise (`Animations/`)
  like an element, and it is depth-sorted by the min y of its outline.
- Not drawn yet: SKRO scrolls (no sprite known) and TING carts (their nested FLIM elements are relative to the cart).
- SCOT start points: the record's last byte fixes a hero (1 Tuck, 2 Marian, 3 Little John, 4 Robin, 5 Stuteley,
  6 Will); 0 means the team the player picked, filled here with a default team (`anim.rs`). Actors start in their
  mission action (anim_id), facing = SCOT/actor direction.
- Colour keys: `0x07C0` (and `0x07E0`) are transparent. `0x001F` is the shadow: the background under it is darkened to 153/256 (`FUN_005ec5f0`). Night/fog tint, FACE wall masks and DARK lit zones: see `notes/rendering.md`.
