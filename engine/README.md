# rhviewer

Rust + SDL3 engine for the original missions. The debug overlay shows paths, walk areas and obstacles.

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
cargo run --release                                  # main menu: Play! (campaign), Select mission, Options
cargo run --release -- H01_Lin_VL                    # straight into a mission (briefing first); also --mission NAME
cargo run --release -- --list                        # list mission names
cargo run --release -- H01_Lin_VL --data /path/to/game --zoom 2 --debug --skip-briefing
```

`--data` is the game directory that contains `DATA/`. The default is `../game`, relative to the current directory.

The engine caches decoded mission backdrops and menu artwork in
`$XDG_CACHE_HOME/robinhood/rgb565-v1` (default `~/.cache/robinhood/rgb565-v1`).
Each image file is cached on first use. You can delete this directory at any time.
The engine checks the original file's size, modification time and checksum before reuse
and decodes directly if the cache is unavailable.

Flow: main menu → briefing → mission (HUD) → Esc pause menu (continue / options / restart / quit) →
victory or defeat screen (next campaign mission / retry / main menu). See `notes/game-flow.md`.

Game controls (default **WASD** preset; Options → Shortcuts also offers **Original keys** and **Numpad**):

| Input | Action |
|---|---|
| left click hero / portrait, 1-5 | select (Shift adds); puts an armed action away, also on the hero who has it |
| F5 / F9 | quick save / quick load (Options → Shortcuts rebinds them) |
| Space or Pause | pause / resume the game. Only the clock stops: you can still look around, select heroes and give orders, which start when the game resumes |
| [ / ] | slow down / speed up the game: 0.5×, 1×, 2×, 3× (a badge at the top shows any speed other than 1×; each mission starts at 1×) |
| right drag from an enemy (or right beside him) | draw a sword stroke; it opens the fight. During a fight a right drag anywhere is a stroke |
| left drag; Q all, X none | box-select; select / unselect all |
| Esc, X (Modern keys) | cancel an armed action, else deselect the heroes |
| right click ground | move selected heroes; double right-click runs |
| right drag empty ground (2+ heroes) | spread the selected heroes along the dragged line (otherwise right / middle drag pans) |
| right click character / body / scroll / door | context action: attack / knock out, search / pick up, collect, or move through door |
| Ctrl + right click a knocked-out soldier | finish him off (Will Scarlet and one kind of merry man); the cursor is a bloody dagger, grey without Ctrl |
| C / E, HUD crouch / stand | crouch (sneak) / stand up; crouch while carrying a body (or right click the carrier) puts it down |
| G / H / J, HUD slot buttons | arm action 1..3 (Robin's bow, Little John's knock-out, the heal; the same key or button again disarms), then left or right click a character; out of range, the hero walks into range first. A slot of a hero who is not selected selects him alone. The lead selected hero's slots sit above his portrait with their ammunition (arrows, heal charges); the armed one shows pressed, a tooltip names it, and slots the engine cannot use yet are greyed |
| WASD, arrows, or numpad 2/4/6/8 (Shift faster); right or middle drag | scroll / pan; minimap click/drag moves the camera |
| wheel, + / -, HUD zoom buttons | zoom in small steps; range is 0.75×–2× |
| 0 | reset zoom to 1× |
| Enter, Space, Esc, or left click | close a story popup; while it is open, gameplay and other input pause |
| Esc, HUD menu button | pause menu (Esc only with no hero selected and no popup; in the briefing: back to the menu) |
| victory/defeat screen | Enter = first button, R retry, Esc main menu |

The cursor shows what a click does (select, walk, blocked, attack / knockout / target, red when the
hero cannot, pick up a body, door).

### Accessibility options

Options → **Accessibility** (saved in `settings.toml` v8; all off by default so the standard look and
controls stay unchanged):

- **Colours (`Standard` / `Colour-blind safe`)**: swaps red/green gameplay signals to a deuteranopia- and
  protanopia-safe blue/orange/yellow palette with shape/pattern cues — enemy sight cones (sky-blue calm,
  yellow wondering, amber seeking with centre/arc guides, vermilion attacking with hatch lines),
  walk-overlay areas and doors (blue open vs orange locked with `×`), net throw warning arcs (blue dots
  vs orange `×` marks), minimap blips and objective markers, selection/hover rings (double ring on hostile
  hover), character outlines, informer eyes, portrait/team health bars, and paired green/red cursors
  (plus an `×` badge on refused cursors). `--colorblind` enables it from the command line.
- **Voice captions (`Off` / `On`)**: shows concise situational closed captions above the portrait bar
  for audible guard alerts, civilian calls and hero status barks (shipped `actors.res` / `Level.res`
  contain no transcripts for actor barks; mission dialogues and beggar replies already show on-screen text).
- **Field of vision key (`Hold` / `Toggle`)**: lets the enemy field-of-vision key (`Alt` by default)
  toggle enemy sight cones on/off on press instead of requiring the key to be held.
- **Reduced flashes (`Off` / `On`)**: replaces blinking HUD alerts (off-screen combat swords, HQ mission
  button, captor button, campaign map offers/report), blinking informer eyes, blinking boost ghosts and
  full-black `#262 ScreenEffect` fades with steady/gentler cues.
- Text and HUD scaling is already handled by Options → Graphics → **UI size** (`Auto` / `1x` / `1.25x` / `1.5x` / `2x`).

Debug keys (F12 toggles them, `--debug` starts with them on): F1 overlay, Shift+G pathfinder graph,
L hero labels, O occlusion outlines, M wall masks, N night/fog tint, Space freezes time, F7 / F8
force victory / defeat.

### Headless long-session check

Run `target/release/rhsmoke --soak` from `engine/` after a release build. It plays
Emb02, H04 and Tac03 for 90,000 ticks each (one game hour at 25 Hz). Use repeated
`--mission NAME` arguments to change the set, `--seeds 1,2` for more runs or
`--ticks N` to change the duration. The mode makes heroes invulnerable and continues
issuing orders after scripted outcomes to keep the simulation active.

Every five game minutes it saves to memory, loads a fresh scene, checks session state
and encoded bytes, then continues on the reloaded copy. No profile or slot is needed.
Minute samples cover Linux process RSS, sprites, projectiles, action and script queues,
AI commands and deferred events, temporary locations and mean simulation time per step.
Timing excludes checkpoint work. Counts are samples, so short bursts can fall between them.

The summary compares medians for three successive windows. With at least nine minutes of
samples it fails on increases in both windows exceeding these total allowances across the
run — 16 MiB RSS, 50% step time, 16 queue entries or four projectiles. Sprite and temporary
location counts have no allowance. A single warm-up increase followed by a plateau passes.
The timing check is sensitive to other processes using the CPU.

### Headless screenshots

```sh
rhviewer MISSION --screenshot out.png [--at X,Y] [--size WxH] [--zoom Z] [--time SECONDS] [--overlay] [--colorblind]
rhviewer MISSION --screenshot full.png --full [--zoom 0.5] [--overlay] [--colorblind]
```

`--ui SCREEN` draws a game screen instead: `menu`, `select`, `options`, `options-accessibility` (no mission needed), `briefing`,
`hud`, `pause`, `victory`, `defeat` (`--mouse X,Y` places the cursor; `--time` runs the mission first):

```sh
rhviewer --screenshot menu.png --ui menu --size 1024x768
rhviewer H01_Lin_VL --screenshot hud.png --ui hud --time 8 --mouse 700,330
```

This draws one frame into an offscreen SDL surface with the software renderer and does not open a window.
`--at` is the map pixel at the centre of the image. The default is the first hero start.
`--time` selects the animation time.

## Conventions and assumptions

- One tick is 40 ms (25 ticks/s; main loop `FUN_0050f710`). A frame lasts `duration + 1` ticks (`FUN_005b7820`). See `notes/animation.md`.
- Elements and patches: top-left = element (x, y) + frame (x, y). Ignore the .rhs anchor.

- Characters: the frame's top-left = start `(x, y)` − object anchor (usually 150,150, the feet) + frame `(x, y)`.
- Depth sort by y. Elements use the largest y of their baseline polygon. Without a polygon they use y + anchor y,
  and without an anchor y + height. Characters use their feet.
- Actors (TOTO/OILE/BORG): `type` -> profile.cpf -> `Characters/<rhs>.rhs`, drawn in the idle animation (anim_id 0)
  with facing `dir & 15` (0 = up, clockwise) as the group index, anchored like heroes. A BOOM target uses its
  `anim`/`dir` group. If its .rhs is in `Characters/` it is anchored like a character, otherwise (`Animations/`)
  like an element, and it is depth-sorted by the min y of its outline.
- TING nested FLIM coordinates are cart-relative. See [world objects](../notes/world-objects.md) for carts and scrolls.
- SCOT start points: the record's last byte fixes a hero (1 Tuck, 2 Marian, 3 Little John, 4 Robin, 5 Stuteley,
  6 Will); 0 means the team the player picked, filled here with a default team (`anim.rs`). Actors start in their
  mission action (anim_id), facing = SCOT/actor direction.
- Colour keys: `0x07C0` (and `0x07E0`) are transparent. `0x001F` is the shadow: the background under it is darkened to 153/256 (`FUN_005ec5f0`). Night/fog tint, FACE wall masks and DARK lit zones: see `notes/rendering.md`.
