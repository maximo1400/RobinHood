# In-Game HUD and Menus Layout & Assets

Notes and exact resource mappings for Workstream R (`engine/src/ui/` and `engine/src/bin/rhui.rs`).
**[bin]** marks Game.exe evidence, **[data]** shipped assets, **[eng]** engine choices.

## 1. Screen Regions & Leafy HUD Frame (`DEFAULT.RES`)

In `Game.exe` (`0x50c000..0x50e000`), the top-level UI partitions screen height `H` into:
- Playfield region: `(0, 0) .. (W, H - 80)`
- Bottom HUD tray: `(0, H - 80) .. (W, H)`

`DEFAULT.RES` corner and bottom foliage `PIC` pieces stitch seamlessly at `1024 px` width (`320 + 384 + 320 = 1024`):

| `DEFAULT.RES` ID | Size | Screen placement `(x, y)` | Notes |
| --- | --- | --- | --- |
| `0x2e` | `46×63` | `(0, 0)` | Top-left ivy corner |
| `0x2f` | `46×63` | `(W - 46, 0)` | Top-right ivy corner |
| `0x30` | `320×165` | `(0, H - 165)` | Bottom-left foliage (`rel y = -85` above tray) |
| `0x33` | `384×110` | `((W - 384) / 2, H - 110)` | Bottom-center foliage |
| `0x31` | `320×165` | `(W - 320, H - 165)` | Bottom-right foliage |
| `0x32` | `160×110` | `[320 .. (W-384)/2]` and `[(W+384)/2 .. W-320]` at `y = H - 110` | HUD `+0x2704` uses PIC 0x32 (`0x50d9a9..0x50d9c6`) at `(320, H − 110)` (`0x50b12f..0x50b167`) **[bin]**. Tiling and cropping both gaps for `W > 1024` **[eng]** |

`BTTN` slot convention in `DEFAULT.RES`: `s0` = disabled (omitted on `mask = 0xe` buttons), `s1` = normal, `s2` = hover, `s3` = pressed/active.

## 2. Hero Portrait Bar & Health Bars

Mapped in `Game.exe` (`0x492300..0x492b00`) and verified pixel-by-pixel against `BTTN` + `PIC` (`112×50` each):

| Character / `SCOT` label | Portrait `BTTN` | Fight `PIC` |
| --- | --- | --- |
| `RobinHood`, `RobinTown` | `0x47` | `0x12b` |
| `Friar Tuck` | `0x48` | `0x12f` |
| `LadyMarian` | `0x49` | `0x130` |
| `LittleJohn` | `0x2a` | `0x12e` |
| `WillScarlet` | `0x4b` | `0x12d` |
| `Stuteley` | `0x4a` | `0x12c` |
| `MerryManA` | `0x71` | `0x131` |
| `MerryManB` | `0x72` | `0x132` |
| `MerryManC` | `0x73` | `0x133` |

- Portraits start at `H − 111` (`0x5d69b2`) **[bin]**. The engine centres the row horizontally with a 2–8 px gap and reserves the first 144 px for the bottom-left buttons **[eng]**. See Hero slot strip and Portrait carousel.
- Health bar depletion (`BTTN 0x47 s1` pixel bounds + `PIC 0x46` `1×18`): the right-hand green plate spans `x = 50..106` (`w = 56`), `y = 11..40` (`h = 29`). When `0 < hp < max_hp`, `PIC 0x46` is stretched over the missing right sub-rect `[x + 50 + filled_w .. x + 106]`, `y = 11..40`. A dead hero keeps his card with the whole plate dark. **[bin]**
- Fight `PIC` (crossed swords on red, widget "Sword" `portrait+0x888`): over the card while the hero has melee opponents (`pc+0x268`, `0x5d8cfe`), steady when he was drawn on the screen (`pc+0x605`), else 10 ticks on, 10 off (`0x5c9430`, `0x5c9320`) **[bin]**.
- Name: `member+0x2c` in font `PCPortrait`, centred at `x + 52, y + 10`, 56 px wide; a merry man's first space becomes a line break (`0x5d85a2`, `0x5da340`). The shadow font `PCPortraitBackground` is not in `manager.cfg`: no shadow (`0x502270` → 0). `0x55bf00`: heroes `TEXT 0xf443b[144..150]`, merry men `[100 + r % 22] + " " + [122 + r % 22]`, drawn again up to 10 times when taken in the campaign **[bin]**.

## 3. Minimap & HUD Action Buttons

- **Minimap source**: `DATA/Levels/{Day,Fog,Night}/{level}.min` (same mode/fallback lookup as [`GameData::backdrop_path`]), loaded with `formats::backdrop::read_images`. Corners contain chroma-green (`0x07e0`) transparent keys around a rolled parchment scroll (`158×246` up to `225×246`), so `UiTextures::ensure_img565_keyed` decodes `.min` into `ABGR8888` with green transparency.
- **Beggar scroll reveal (`Hud::reveal`, `MinimapReveal`)** **[obs]** (`RHminimap.cpp`): `RHMinimap +0xd0` is a
  vector of 8-byte `(object, shown)` entries. `FUN_0054a440(obj)` appends an object not yet queued
  (`FUN_0054ae90`) and sets the timer `+0xdc = 25`. `FUN_00549f50`: `+0xe0 = !visible(+0x120)`; if the minimap
  was hidden it stores its rect at `+0xe4..+0xf0`, sets `+0xe1` and moves it to `((screen_w − w) / 2,
  (screen_h − h) / 2)` — the minimap pops up in the screen centre (no camera move) — then `FUN_0054b150(1, 0)`
  shows it (animated, `+0x124 = 1.0`). Per tick `FUN_0054b4c0`: when the timer is 0, the first entry not yet shown
  gets `shown = 1` and the timer 25 (50 if it is the last entry); with none left the queue empties and, if
  `+0xe0`, the minimap closes again (`FUN_0054b150(0, 0)`, `+0x124 = 0.1` fade). Shown entries draw `PICC 0x1e`
  frame `0x12` (`19×13` red/green scroll) centred on the object position (`obj+0x50 → +0x24`) and clipped to the
  minimap (`FUN_0054b490` → `FUN_0054b5e0`). The serializer (`FUN_00549650`, version > `0x18`) saves `+0xdc`,
  `+0xe0`, `+0xe1` and the queue. Engine: `Hud::{reveal_scrolls, tick_reveal, restore_reveal}`, `minimap_rect`
  centred while `reveal.popped`; the minimap toggle button cancels the pop-up; the queue (`entries`, `timer`,
  `popped`) is saved in `.rhsav` v12 (`SessionState::minimap_reveal`);
  `+0x124` is the open/close zoom (1 = collapsed): opening halves it per frame and snaps to 0 under 0.05,
  closing starts at 0.1, doubles and ends past 0.8 (`0x54aa68..0x54aac3`, `0x54a738`) **[bin]**. Engine:
  `ui::hud::minimap_size`, towards the toggle button, the
  closed map's own rect `+0x10c` (`0x549da5`, `0x549efd`, used when `+0x120` is off, `0x54a773`) **[bin]**.
- **HQ campaign button** **[bin]**: `BTTN 0xfb` is `hud+0x22b0` (ctor `0x50d2b3`, tooltip `0x129` =
  `[297]` "Select mission"); a click (`0x510cc8`) runs `FUN_0050e880`, which builds the campaign map `FUN_00525de0`.
  It shares its rect with `hud+0x21e4` = `BTTN 0xf1` (`0x50d107`, `[299]` "Select team", click `FUN_00578d80(0,
  1000)` = script message 1000). `0x514424` shows `+0x21e4` when a mission is chosen (`campaign+0x17c != 0`) and
  `+0x22b0` otherwise. The engine had used `0xfb` as its minimap toggle, so in Sherwood the "next mission" button
  toggled the minimap. Now `Hud::hq_campaign` (set from `GameFlow::in_hq` / `Campaign::chosen`) shows
  `HudBtnId::Campaign` (`0xfb` / `0xf1`) in that slot in the HQ → `UiAction::OpenCampaignMap` →
  `GameFlow::open_map`. Outside the HQ the slot keeps the engine's minimap toggle **[eng]**.

- **Select All = `BTTN 0xf0`** [bin]: the HUD widget `+0x1de0` is named `"Select All"` (string `0x6b0344`
  at `0x50c4bf`), created with `BTTN 0xf0` at `0x50c53c` (`128×72`, the band of merry men), tooltip `0x126` = `[294]`
  at `0x50c7ce`; a click (`0x510c69`) posts command `0xd` (`FUN_00549250(0xd, 0)` → `FUN_005460c0`). `0xf1` (`74×60`,
  a horseman) is only the HQ "Select team" `+0x21e4`. `FUN_0050a670` places `+0x1de0` only when HUD `+0x5a` is set
  (`0x50bb21`: `+0x5a = (game mode == 8)`), at `((W − w) / 2, H − h − 10)`
  (`0x50b245..0x50b293`) **[bin]**; mode 8 also adds `+0x21e4 / +0x22b0 / +0x1de0 / +0x1c48 / +0x1d14` to a container
  (`0x50e147..0x50e18a`, vfunc `+0x30` = add, the
  same call as for the mission widgets `0x50e0b7..0x50e0dc`) **[bin]**.

- **Minimap placement & projection** **[eng]**: Top-right at `(W - mw - 16, 66)` — sits cleanly below the top-right buttons and clear of centered `Popups` (`496 px` wide, `x <= 760` at `1024×768`). World `(0..map_w, 0..map_h)` is mapped into the inner scroll area inset by `(14, 12, mw - 28, mh - 24)` to avoid plotting hero/soldier blips or the yellow camera rectangle onto the rolled parchment border. Left click/drag inside the minimap emits `UiAction::MoveCamera(wx, wy)`.
- **HUD Action Buttons** **[eng: arrangement]** (`DEFAULT.RES` native sizes):
  - Bottom-left: `0x02` (`43×45`, Crouch, tooltip `0xf443b[283]`), `0x03` (`43×62`, Stand, `[284]`), `0xf0` (`128×72`, Select All, `[294]`) at `(8, H - 80)` with Crouch `(18, H - 131)` and Stand `(64, H - 148)` stacked on it **[eng: layout]**.
  - Bottom-right: `0x17` (`29×95`, Horn, `[286]` `"Launch a QuickAction"`) at `(W - 39, H - 105)`. Original tooltip is `[287]` "Launch each character's first QuickAction" (`0x50dba0`) **[bin]**. Left click launches every hero's slot-0 QuickAction (while planning it only leaves plan mode **[eng]**); right click clears every hero's first QuickAction **[bin]**; gold border while a plan exists / runs. Portrait cards carry three QuickAction pips (`[286]`) — see `notes/actions.md` QuickActions.
  - Top-right: `0x01` (`43×41`, map scroll) is the QuickAction **plan button** — HUD `+0x204c` "Clock", created at `0x50c3dd` with tooltip `0x11d` = `[285]` "Plan a QuickAction", laid out by `FUN_0050a670` at `(W - 60, 13)`; a click with a PC selected (`0x510891`) acts as the Save QuickAction key (`FUN_00514470` → msg 5, or msg 9 while planning) **[bin]**. The rest of the row is the engine's **[eng]**: `0x0e` (`33×33`, Pause/Menu) at `(W - 100, 12)`, `0xfb` (`74×53`, Toggle minimap) at `(W - 178, 6)`, `0x3c` (`74×60`, Enemy FOV, `[288]`) at `(W - 256, 4)`, a custom themed Walkable Areas & Pathing Graph toggle (`44×42`, `Hud::show_walk_overlay`, hotkey `Tab`) at `(W - 304, 10)`, and an Objectives toggle (`[269]` "What I need to do") using `BTTN 0x3d` (`61×52`, rolled parchment scrolls, 3 states; not used by the retail HUD) **[eng: art choice]** at `(W - 369, 5)` (drawn `44×42` plate if the art is missing). The `PAUSED` badge sits at `y = 14` unless it would overlap a top-row button or the clover badge (e.g. at `800×600`), then just below the row; the window minimum is `800×600`.
  - Zoom towers: `0x04` (`26×46`, Zoom in, `[289]`) and `0x05` (`26×54`, Zoom out, `[290]`) placed just left of the minimap (`x = minimap.x - 34`, `y = 68 / 118`), shifting to `(W - 36)` when the minimap is hidden.
  - **Pause indicator (`Hud::paused`)** **[eng]**: Pressing `Space` pauses/unpauses simulation while keeping WASD/arrow camera scrolling active (`Shift+Space` launches QuickActions); when `Hud::paused` is `true`, draws a top-center dark parchment/gold `"PAUSED"` badge (`y = 14`, with `||` pause bars) so toggling gameplay pause gives unmistakable visual feedback.
- **Objectives display** **[eng]**: Loaded initially from `BriefingRecord.objectives.text_id` (and updated dynamically via `Hud::sync_objectives(&[Objective], &TextSystem)`) in a translucent top-left panel `(18, 68)` sized `232 px` wide at `W <= 1120` (avoiding overlap with top-center `Popups`) and `276 px` wide at wider resolutions.
- **Clover counter & lucky portrait badge (`FUN_004c8140`, `RHWidgetPortrait.cpp`)**:
  - In `Game.exe` (`0x5105d0` → `0x51061b` → `FUN_004c8140`), every in-game frame draws two outlined text lines via `0x5c8570` (`Titbits` foreground / `Background` 4-way 1 px outline) at top-left: `Level.res TEXT 0xf443b[244]` (`0xf4`, `"Money: £%i"`, campaign counter 1) at `(0, 0)` and `Level.res TEXT 0xf443b[245]` (`0xf5`, `"Clover: %i"`, campaign counter 0) at `(0, 15)` **[bin]**.
  - `DEFAULT.RES BTTN 0x0a5` (`33×39`, 4 states) is the four-leaved clover sprite, loaded by `RHWidgetPortrait` (`0x48fd19` → `0x5d7930`, `[portrait+0x5fc]`) and shown on a lucky hero's portrait when unthreatened (`0x5d8df4..0x5d8eb2`; clicking calls `FUN_004a05a0` at `0x5d8353`) **[bin]**.
  - Engine (`hud.rs`): draws the band's money over its clover count in a compact top-left badge at `(52, 8)` (clear of `HUD_TOP_LEFT`, Objectives at `y = 68`, and top-center `Popups`/`PAUSED`), in the `Titbits` font (`tooltips.bfn`): row 1 the purse marker `PIC 0x11d` + `TEXT 0xf443b[244]` (`"Money: £%i"`, `Hud::money` = campaign money + this mission's takings − thrown purses, set by `Session::sync_hud`, clamped at 0; standalone missions count from 0), row 2 `BTTN 0x0a5` + `TEXT 0xf443b[245]` (`"Clover: %i"`); `BTTN 0x0a5` also overlays portraits of clover-saved heroes (`HudHero::lucky`) **[bin: content/text/font] [eng: badge layout, purse icon]**. Playtest: "I don't see any cash indicator" — the money line was missing until then.

## 4. Context-Sensitive Mouse Cursors (`CUR `)

Rendered with each entry's `(hot_x, hot_y)` offset anchored at `mouse_pos` and frame stepping every `meta.delay` ticks:
- `Default`: `0x11` (`hot = (0, 0)`)
- `HoverUi`: `0x5d` (`hot = (1, 1)`)
- `SelectHero(0..=4)`: `0xca..=0xce` (`hot = (17, 40)`)
- `Walk`: `0x3a` (`hot = (10, 31)`); no separate run cursor in the engine (`0x112` is the boot of a kick target)
- Game.exe shows the cross over every area without a door (`area+0x64`), so over roofs only jumps lead to **[bin]**. Walks
  here take the jumps, so the cross shows only where no way leads (`NavMesh::areas_linked`) **[eng]**.
- An armed action goes with its hero: selecting him again or another one puts it away; arming one of a hero who is not
  selected selects him alone **[eng]**.
- Scrolls sold by a beggar stay on the minimap until read (`Hud::sold_scrolls`); the original only flashes them **[eng]**.
- `Blocked` `0x23`, `Climb` `0x24`, `Melee` `0x40`, `Behind` `0x1c` / `0x1d` **[bin]**: when, see movement.md §1
- `GiveMoney` / `GiveMoneyShort`: `0x67` / `0x68` (`24×22`, hand holding out a purse; pay a beggar / purse under 50,
  `FUN_00470f70`) **[obs]**
- `Attack` / `AttackRed` / `Knockout` / `Bow`: `0xc4` / `0xc5` / `0x5e` / `0x60`
- `Interact` / `InteractDisabled` / `Talk` / `Door` / `Locked` / `Target` / `TargetRed` / `Cancel`: `0x5b` / `0x5c` (`hot = (17, 34)`, greyed-out hand with red arrow for bonuses the hero cannot take, `RHElementBonus::vfunc+0x1c` `0x4b2a55` **[bin]**) / `0xf8` / `0x10e` / `0x10f` / `0x34` / `0x35` / `0x1d`
- `PickLock` / `PickLockNo`: `0x60` / `0x61` (`0x4cc970` **[bin]**, `notes/world-objects.md` doors)
- `Item(order, ok)` **[bin]**: the armed item's own green / red cursor, ids in `notes/actions.md`
- `TargetWalk` **[eng]**: `0x34` with `0x3a` at 0.75 scale over its lower-left corner (`CursorKind::badge`): armed bow
  over a character out of range, the hero walks into range first (`notes/actions.md`, walk-to-range indication)
- `BOOM` targets **[bin]**: `RHElementTarget` vtable `0x6789a4`: `+0x18` = `0x4bb240` (hit test; mode 3,
  the default pointer, accepts the flags of `FUN_004baeb0(pc)` = `0x406`, `| 0x100` with skill `0x17`, `| 0x10`
  with skill 9, `| 8` for a named hero, and only with `[game+0x4a00] <= 1` PCs selected), `+0x1c` = `0x4bb320` →
  cursor `FUN_004baff0`: skill-`0x17` target `CUR 0x70`; kick (`0x10` + skill 9) `0x112` (boot), or `0xb6` (an
  orange fist on a pole, the same art as the meat item cursor) when `vfunc+0xf8` holds (`0x4bb034..0x4bb042`:
  `0x112 - 0x5c`); lever / mechanism (`0x2`) `0xc5` (sword: the drawbridge and portcullis ropes are cut,
  `ActivatedBySword`); handle / search (`0x4`) `0xc6` (cog wheel); take (`0x400`) `0x5b` (hand); named-hero
  handle (`0x8`) `0x67`; none → `FUN_00463d90`. On a PC, `vfunc+0xf8` (vtable `0x677dfc`) is `0x48f9e0`, which returns
  profile `+0x35`, the named-hero byte. That byte is set for Robin, RobinTown, Little John, Tuck, Stuteley, Will and
  Marian, not for the merry men (`Scene::named_hero`). On a soldier the same slot is `0x4a5690`, armour, hence the
  old "armoured" label [bin]. So Little John gets the fist and MerryManC the boot. No shipped `BOOM` has flag
  `0x8` (all `.rhm` targets: flags `0`, `1`, `2`, `4`, `0x10`, `0x44`, `0x61`, `0x80`), and the only native that
  changes flags, #247, xors `0x404` [data, bin]. The handle cursor is still wired for a mod level. Engine:
  `CursorKind::{TargetSkill, TargetKick, TargetPush, TargetMechanism, TargetHandle, GiveMoney}` via
  `game::target_cursor(kind, named)`.

  The pick is pixel-exact on the drawn frame, plus the far-zoom item slack below zoom 1
  (`game::near_pick`; for targets measured to the frame's edge, not its centre, so a tall lever is found
  beside its lower corner; frames ≤ 2×2 are never offered) **[eng]**. A used mechanism is frozen on anim 160
  (`RecordPlayAnimFreeze(.., 160)`), whose only frame is a blank 1×1: H04 StartUp does this to two of its three
  drawbridge mechanisms, so only the third (82×153) answers the pointer in play [obs] — consistent with the
  pixel test, no cursor over a mechanism that draws nothing (test
  `mechanism_pick_aid_uses_the_frame_and_skips_blank_frames`). In H02 the portcullis mechanism is inactive
  (`[target+0x12] == 0`) a few seconds into the mission, so it shows no cursor then either [obs]. Verified in every mission with a mechanism (test
  `gate_mechanisms_show_the_mechanism_cursor`): H01, H02, H04 (3 drawbridges), H05, H07, H09, H10, H12, S02
  (3), S04, S05, Str01, Str02, Str03. The target cursor path (`0x4cc536` → `0x4bb320` → `0x4bb055` for mechanisms)
  returns the cursor without setting the character hover flag `+0x92` (compare `0x4dd5b3`, `0x4ddcd7`) **[bin]**. Not covered: in H01 / H05 / Str01 the rope mechanism is deactivated at StartUp until a PC
  reaches the rampart zone (no cursor before that, as in Game.exe); the gate (patch / door) itself has no
  cursor of its own.

## 5. Menus, Widgets, Strings & Audio (`DEFAULT.RES`, `Level.res`, `menu.fxg`)

- **Main Menu (`MenuScreen::Main`)**: Renders `2047/data/Interface/Start.sxt` (`1024×768` bzip2 `Image565`, aspect-preserved). Two columns of `BTTN 0xbe` buttons sit below Robin Hood's eyes (`y = 0.54 * H`): Play/Continue (`[0]`/`[9]`), New game, Select mission (`[297]`), Load (`[10]`), Exit (`[4]`) on the left, and Select player (`[1]`), Options (`[12]`), Show movies (`[2]`), Credits (`[3]`) on the right, plus a compact active-profile status strip at the bottom (`RHMenuMain` `0x52f180..0x52f372`: name, difficulty `[34..=36]`, progress `[66]`, money `[63]`, score `[64]`) **[obs: strings & fields] [eng: 2-column layout]**.
- **Player Profiles (`MenuScreen::Profiles`, `save/paths.rs`)**:
  - `RHPlayerProfileManager` (`0x55dea0`, file `\Profiles`, magic `'PROF'` v6) manages up to `10` (`0xa`, `RHMenuSelectPlayer` `0x53f9a6`) player profiles; each profile owns a `Profile_%03i` folder (`0x55cf73`, `0x6b17bc`) storing its own saves/campaign plus per-profile `RHKeyConfig` active (`+0x34`) & user-defined (`+0x3c`), `RHSoundConfig` (`+0x44`), and `RHGraphicConfig` (`+0x50`) **[obs]**.
  - `RHPlayerProfile` summary fields (`0x55d1a0`, `0x55d370`, `0x52f180..0x52f372`): `+0x18` folder id, `+0x1c` difficulty (`0..=2`), `+0x20` score (`TEXT[64]`), `+0x24` money (`TEXT[63]`), `+0x28` spared lives % (`TEXT[65]`), `+0x2c` campaign progress % (`TEXT[66]`, computed by `FUN_00456db0`: `HI` → `100`, `DD` → `95`, else `done * 100 / total` excluding Ambush `3` and Tactical `6`), `+0x30` game length seconds (`TEXT[258]`), `+0x5c` wide-string name (default `TEXT[62]` `"Anonymous"`, `0x538330`) **[obs]**.
  - `RHMenuSelectPlayer` (`0x53e900..0x53f9ef`) exposes Select (`[5]`), New (`[6]`, opens `RHMenuNewPlayer` `0x537a00` with `[30]` `"New player"`, `[61]` `"Name"`, `[67]` `"Difficulty level"`), Rename (`[7]`), and Delete (`[8]`, confirms with `[254]` `"Do you want to erase this Player Profile?"`). `New` is enabled while `count < 10` (`0x53f9a6`) **[obs]**.
  - Engine (`save/paths.rs::ProfileStore`, `ui/menu.rs::MenuScreen::Profiles`): persists `profiles.toml` in `data_dir()` and routes active-profile `settings.toml`, `campaign.toml`, and `saves/` into `profiles/Profile_%03i/` (migrating legacy root files into `Profile_000` on first run; refuses deleting the last remaining profile) **[eng]**.
- **Show Movies (`MenuScreen::Movies`)**:
  - `RHMenuMovies` (`0x536b70..0x5374a0`) displays title `TEXT[2]` `"Show movies"`, OK button `TEXT[15]` (`BTTN 0xbe`), and two thumbnail buttons: `DEFAULT.RES BTTN 0x129` (`264×134`, `0x53700f`) launching `\Intro.vid` (`0x5372e0`) and `DEFAULT.RES BTTN 0x12a` (`264×134`, `0x537094`) launching `\Outro.vid` (`0x537370`) **[obs]**.
  - Unlock rule (`0x5371d0..0x5371e9`): `Intro.vid` is always unlocked; `Outro.vid` is unlocked iff `current_profile.progress_pct >= 100` (`cmp dword [profile+0x2c], 0x64`) **[obs]**.
  - Engine reuses `video::Cinematic` (`State::Cinematic` → `GameFlow::play_movie`), returning to `MenuScreen::Movies` on finish or skip **[eng]**.
- **Credits (`MenuScreen::Credits`)**:
  - `FUN_0052f540` (`0x52f540..0x52fd50`) renders `DEFAULT.RES PIC 0x135` (`1024×768`) as full-screen backdrop and scrolls `DEFAULT.RES PIC 0x134` (`400×7659`, colorkey `0x07c0` + shadow key `0x001f`) horizontally centered from bottom to top at `1 px / 20 ms` (`50 px/s`, `0x52fcf7`), stopping at the bottom edge of `PIC 0x134` and exiting on key press or mouse click **[obs]**.
  - Engine slices `PIC 0x134` into ≤1024 px-tall textures (`UiTextures::draw_tall_pic`) to stay within GPU texture height limits, scrolls at `50 px/s` via `Menu::update(dt)` (plus arrow/wheel manual nudge), and returns to `MenuScreen::Main` on Esc/Space/Enter/click **[eng]**.
- **Shortcuts / Custom Key Bindings (`MenuScreen::Shortcuts`)**:
  - Opened from Options via the `"Shortcuts"` / `"User defined"` button (`RHMenuShortcuts` `0x53ff00..0x540800`; see `notes/keys.md` §1 & §3) **[obs]**.
- **Pause Menu (`MenuScreen::Pause`)**: Dark scrim over the live HUD/scene with centered `PIC 0x93` (`496×463`) scroll and `PIC 0x11b` (`422×3`) divider. Buttons (`BTTN 0xbe`): `[9]` `"Continue"`, `[10]` `"Load"`, `[11]` `"Save"`, `[12]` `"Options"`, `[13]` `"Restart"`, `[14]` `"Quit"`.
- **Options Menu (`MenuScreen::Options`)**: Standalone renders over `PIC 0xba` (`1024×512` Sherwood Forest backdrop stretched to viewport); Pause-originated renders dimmed over Pause. Uses vertical 3-sliced `PIC 0xa2` (`496 px` wide, stretched to `568 px` tall). Engine layout (2026-12-17, after the user found the single sheet poor): a dark framed panel like Shortcuts (`736×536`, fits `800×600`) with four tabs, Sounds (5 sliders with their value), Graphics (7 switches, UI size steps, zoom range), Game (difficulty, auto-continue melee, key set, Shortcuts, Cheats), and Accessibility (`Colours: Standard / Colour-blind safe`, `Voice captions`, `Field of vision key: Hold / Toggle`, `Reduced flashes`; settings v8, all off by default, migrating older files with them off); one option per row, labels left and controls in one column **[eng]**. Arrow keys move between widgets and change sliders, Tab shows the next tab, Enter/Space use the widget, Enter with none picked is OK, Esc cancels. The Cheats screen keeps the parchment.
  - **Accessibility options (`engine/src/accessibility.rs`)** **[eng]**:
    - `Colours` (`color_palette = "standard" | "colorblind"`): keeps the standard palette byte-for-byte identical, and in `colorblind` mode switches red/green gameplay signals to an Okabe-Ito-inspired blue/orange/yellow palette with extra shape/pattern cues (AI sight cones with centre/arc/hatch patterns for seeking/attacking, walk-overlay areas and `×`-marked blocked doors/jumps, net throw orange `×` warning arcs, minimap blips and hollow pending objective bullets, sky-blue selection rings and double-ring hostile hover rings, character outlines, informer eyes, portrait/team health bars, and remapped paired cursors with an `×` badge on refused states).
    - `Voice captions` (`voice_captions`): displays up to 3 concise situational closed-caption lines above the portrait bar for audible guard alerts, civilian calls and hero status barks (`GameplayAudio::drain_spoken_barks`). Shipped `actors.res` holds only `WAVE` tables (0 `TEXT` entries) and `Level.res` has no bark transcripts (all 31 `WAVE` entries are `.red` dialogues already shown in `RHMenuDialogue`; beggar replies already use `Hud::beggar_caption`).
    - `Field of vision key` (`fov_toggle`): `Hold` matches Game.exe; `Toggle` turns `BindAction::DisplayFov` into a press toggle wired to `Hud::show_enemy_fov`.
    - `Reduced flashes` (`reduced_flashes`): keeps blinking HUD indicators (off-screen combat swords, HQ mission button, victory captor button, campaign map markers/report), alarmed informer eyes, boost-spot ghosts steady, and caps `#262 ScreenEffect` fade-to-black peak alpha.
  - Volume sliders (`SLID 0xc9`, `mask = 0x3f`): `s0` (`25×21`) left bracket, `s2` (`25×21`) right bracket, `s4` (`23×1`) wooden track rail (drawn 5px high between brackets), `s3` (`23×22`) normal knob, `s5` (`23×21`) active/hovered knob. Strings: `[56]` `"FX volume"`, `[58]` `"Music volume"`, `[57]` `"Dialogue volume"`.
  - Graphics checkboxes (`RDO 0xd3`, `44×47`, `mask = 0x7e`): `s2`/`s5` unchecked (normal/hover), `s3`/`s4` checked (normal/hover), `s1` disabled. Strings: `[48]` `"Transparent shadows"` (`SceneRenderer::transparent_shadows` / `DrawOptions::transparent_shadows`), `[47]` `"Alpha field of vision"` (`ai::overlay::draw_with_alpha`), `[168]` `"Display outlines"` (`SceneRenderer::outlines`), `[50]` `"Background animations"` / `[49]` `"Effect animations"` (`Scene::background_animations` / `effect_animations`, settings v5, see `notes/rendering.md`), plus `"Auto-continue melee"` (`Actions::auto_continue_melee`, default `true`). The renderer always uses `UpscaleMode::Linear` (smooth), settings v6 no longer write `upscale_mode` and ignore it in older files **[eng]**. Its row now holds a `Cheats...` button (enabled only from the pause menu, i.e. in a mission) that opens `MenuScreen::Cheats` (§7) **[eng]**. All options persist in `settings.toml` and apply live at startup, mission load, and `Command::ApplySettings`.
  - Difficulty presets (`[34]` `"Easy"`, `[35]` `"Medium"`, `[36]` `"Hard"`) and actions (`[15]` `"OK"`, `[16]` `"Cancel"`).
- **Purse availability (`FUN_00456d20`)**: In campaign missions, Robin's purse (`Order::ThrowPurse`, item `4`) is disabled visually and refused on click/hotkey whenever `campaign.money + session_purse_delta < 50`, matching `FUN_00456d20` (`0x456d7f`: `[campaign+0x98] < 0x32`; also `FUN_0048fa30` at `0x4900c0` disables the slot button at creation when `FUN_00452030(1) < 0x32`), while standalone (`!in_campaign`) missions keep it unrestricted **[bin]**.
- **Hero slot strip (`RHWidgetPortrait`)**: each portrait owns its own row of slot buttons, built by `FUN_0048fa30` for `profile+0x48/+0x4c/+0x50` **[bin]**:
  - Art: `FUN_00492f50(profile, item, slot)` returns a `DEFAULT.RES RDO` per **character name and slot** (not per item): `"Robin des bois"`/`"Robin des villes"` `0x4c 0x4d 0x4e`, `"Petit Jean"` `0x2b 0x2c 0x2d`, `"Frere Tuck"` `0x4f 0x50 0x51`, `"Stutely"` `0x55 0x56 0x57`, `"Will Ecarlate"` `0x58 0x59 0x5a`, `"Lady Marianne"` `0x52 0x53 0x54`, `"Paysan A"` `0xc0 0xc1`, `"Paysan B"` `0x74 0x75`, `"Paysan C"` `0xc2 0xc3`, else `-1` **[bin]**. These match `profile.cpf` slot items (Robin 1/2/4 arrow/fist/purse, Little John 20/3/10 whistle/fist/leg-up, Tuck 19/12/14 wasps/beer/lamb, Marian 1/16/15 arrow/herbs/ear, Stuteley 17/11/18 net/apple/beggar's hand, Will 5/8/7 sling/strangle/shield, MerryManA 1/6, B 11/16, C 20/13) **[data + obs]**. Each `RDO` has 7 states (`mask 0x7f`, `40×35`, `32×35` or `56×35`): `s0` grey (disabled), `s1` normal, `s2` lit (hover), `s3` armed (green corner arrows), `s4` armed + hover, `s5` and `s6` unused by the portrait. Slot vtable `0x67a3d0` (`0x5d5af9`), entry `+0x24` → `0x5da970`, table `0x5da9e0`: states 6/7 → 1, 9/10 → 3, 5/8 → 2 or 4 according to `+0xcc` when hover is enabled. Left press checks an unchecked slot immediately (state 9, `0x5dad18`), leaving an already checked slot hovered (`0x5dad0b`) **[bin]**. Click commands are `FUN_005492a0(0x16 | 0x23 | 0x24, portrait, item)` objects (`0x23`/`0x24` when the slot has ammunition `+0x54..` ≠ 0) **[bin]** (`0x4dc8a9`: 0x23 drops one, 0x24 five: element 0x67 on that hero, property 0xb = item, 0x19 = 1 / 5); tooltip `FUN_00492d30(item)` → `TEXT 0xf443b[0x130..0x13f]` **[bin]**.
  - Layout: `FUN_005d6940(index)` lays portrait `index` into column `col = (W − 64) / 5` at `x = (col − 112) / 2 + 32 + col · index`: a `23` px row at `H − 134`, the `112×50` portrait at `H − 111 .. H − 61`, the slot buttons **directly under it** at `H − 61 .. H − 26` (`x .. +40, +40 .. +72, +72 .. +112`, or `x .. +56, +56 .. +112` when the third slot is empty: `FUN_005d9920` sets `+0xca8`), and a `23` px row at `H − 26 .. H − 3`; the three QuickAction buttons are `33×33` boxes at `y − 20` of their rects **[bin]**. The two rows are the rolls of the parchment, `BTTN 0x27` above and `0x29` below (`0x5d75c0`). Selecting a hero unrolls his card (`0x5d6690`); deselecting rolls it up (`0x5d67e0`): slots hidden, card at the screen edge. Engine: every card stays open, without rolls, so each slot is one click away **[eng]**.
  - **Counts** **[bin]**: `0x4900f0..0x490170` fills three words at portrait `+0xe50` (`0x49f572` updates after spending ammo). With the strip shown (`+0xca6`), `0x5d85e5..0x5d8cf7` formats each non-`0xffff` count as `%d` (`0x6ae03c`). The row `+0xcc8` runs from `H − 26` to `H − 3` (`0x5d6cbf..0x5d6ce3`). Text starts 2 px down, inside the button's horizontal span with 8 px taken off the outer edges. The engine keeps `count/max` in the tooltip **[eng]**.
  - `Hud::sync_action_slots` and `draw_action_slots` use the character's own RDO by slot even for a changed item (`0x492f50` reads the name and slot, ignores the item argument) **[bin]**. No matching slot means no image. All shown portraits have their strip, with unavailable orders greyed. Clicking sends `ArmHeroSlot(hero, slot)` and puts that hero first in the selection **[eng]**.
- **Portraits** **[bin]**: a click posts selection message `0xe` (`0x5d818f..0x5d81bd`). A second left press within the timer sets flag 8 (`0x5f462b..0x5f464b`). On a portrait this checks selectability (`0x5d80ec`, `0x5d8290`), posting the same message or centring directly (`0x5d82ec`). With no group modifier, clicking a current member also posts `0x13` (`0x5465ec..0x54662d`) → `0x4dc323` → `0x4c8120`, camera on sprite `+0x24` (feet). The engine uses SDL click counts for the double click and checks membership on ordinary selection.
- **Pause and game speed** **[eng]**: Space (when unbound or bound to Start QuickActions; Shift+Space launches) or the Pause key stops the simulation clock only, so selection, orders, QuickAction planning, scrolling and zoom keep working and orders run on resume. `[` / `]` (by scancode, so any layout; only when not rebound) step the speed through 0.5× / 1× / 2× / 3× (`SPEEDS`, `Session::change_speed`): `advance` scales the frame time, so every tick is still one 40 ms Game.exe tick and the simulation is unchanged, only more or fewer ticks run per frame (frame time stays capped at 0.25 s). The speed is not saved. The badge at the top centre (`Hud::badge_text`) shows PAUSED, else SPEED n× / SLOW n×. Game.exe runs at 1× only.
- **Esc order** **[eng]**: cancel an armed action → close the pathing (`show_walk_overlay`) and enemy-vision (`show_enemy_fov`) overlays → deselect → pause menu.
- **Portrait carousel (many PCs)** **[bin]**: the portrait bar (`hud+0x196c`) lays out at most 5
  portraits. `FUN_0055ec40` lays columns `0..min(n, 5)`; `FUN_0055ea80` (re-layout, from `FUN_0055eda0` when the
  list changed or `bar+0x38` is set): with `n < 6` every portrait `i` goes to column `i` and `bar+0x34 = 0`;
  otherwise hero `i` goes to column `(n − bar+0x34 + i) mod n` and is shown only if that column `< 5`
  (`vfunc+0x48(1/0)`). `FUN_0055ed40` / `FUN_0055ed70` rotate `bar+0x34` by −1 / +1 (`mod n`, only for
  `n > 5`) and set `bar+0x38`. They are called from the HUD message handler `FUN_005107a0` for the two arrow
  buttons `hud+0x1c48` (`BTTN 0xb8`, gold left chevron `31×72`, created at `0x50c644`) and `hud+0x1d14`
  (`BTTN 0xb9`, right chevron, `0x50c744`): left click `0x510c49` / `0x510c61`, event 3 `0x510ead` /
  `0x510ec5`. `FUN_0050a670` places them at `x = 10` and `x = W − 40` on the bar row (`y = H − 80`). No
  tooltips `TEXT [295]` "Previous character" on `0xb8`, `[296]` "Next character" on `0xb9` (`0x50c819` / `0x50c85e`)
  **[bin]**. Ring order wraps (hero 0 follows the last one).
  - Engine (`Hud::portrait_layout`, `rotate_portraits`, `wheel_portraits`, `follow_selection`): a band that
    fits between Select All (`x ≥ 144`) and the Horn (`W − 72`) keeps the centred layout (gap 8 → 2 px)
    **[eng]**. Otherwise the original's ring with the same rotation rule, but with as many columns as the
    window holds (gap 6) and the `0xb8` / `0xb9` arrows right beside the outer cards, centred on the card +
    slot-strip column **[eng: column count, arrow position]** (Game.exe's 5 fixed columns at 1024 px
    would hit the engine's Crouch / Stand / Select All stack). The mouse wheel over the bar rotates it
    instead of zooming (up = left arrow) **[eng]**; a newly selected hero who is off the ring (portrait,
    hotkey, map click, Select All's lead) is scrolled in by the fewest columns **[eng]**. Hit-testing,
    slot strips and hover all follow the shown cards (`portrait_rects`), all in logical UI pixels, so every
    UI size works (1.25× / 1.5× / 2× just give fewer columns).

- **Options help line** **[eng]**: for the picked widget (pointer or arrow keys), or the row under the pointer, a one-line explanation is shown above OK / Cancel (wrapped to 2 lines). Difficulty texts follow the victory-recruit formula in `notes/campaign.md` (`+0x64/+0x66`), the only use of difficulty found so far.
- **Cursor target picking (`game::pick_character`)** **[bin]**: `FUN_005b9e30` is pixel-exact; a candidate (hero or NPC, not carried or hidden) is hit when the pixel under the cursor in its drawn frame is neither transparent nor the shadow tint (`game +0x4aa6`), which counts only for a blipped element (`+8`). Engine: `SpriteBank::pixel` + `Scene::sprite_placement_at` in `game::on_body`; the old body boxes (standing `|dx| ≤ 14`, `−64 ≤ dy ≤ 6`; lying `|dx| ≤ 32`, `−26 ≤ dy ≤ 8`) are only a fallback without the sprite bank **[eng]**. The highest tier wins — 3: standing hostile NPCs and standing heroes, 2: other standing NPCs, 1: bodies — then the front-most (`sort_y`). `context_cursor` and the main.rs left/right-click and sword-drag paths use `pick_hero` / `pick_npc`, so a corpse lying on or in front of a live enemy no longer takes the attack cursor. A blipped beggar or civilian is never found (`0x470d00` and `0x48b1d4` want `+8 == 0`) **[bin]**: no cursor, hover ring or order until a hero has seen him; an unseen enemy can still be attacked.
- **Debug overlays** **[eng]**: the Tab overlay draws walk areas (reachability-tinted), obstacle holes, and the transitions themselves (short link segments between the two ends, door markers, one-way arrows; doors green/red, jumps yellow, stairs/ladders/walls cyan). The white area-anchor lines (one per pair of linked areas) and the corner visibility graph are no longer drawn. In the enemy-vision overlay (`ai/overlay.rs`) dead / knocked-out / tied NPCs are labelled `DEAD` / `KO` / `TIED` instead of `main SUBSTATE`, and **no sight cone is drawn** for an NPC that is dead, knocked out, tied, carried (`Scene::npc_disabled`) or in a `SUBSTATE-SLEEPING-*` state (main 0, sub 1..=4) (`ai::overlay::cone_suppressed`). A sleeping sentry shows `0 NAPPING`. He still hears in view mode 0. The overlay includes all-round touch range and the wider close sectors [eng].
- **Sleeping Z [bin + data]** — `0x4147fa` calls `0x419fb0(4)` for a persistent head marker. `0x5c5134` reads it via `0x419e40`, and case 4 at `0x5c5261` draws group 14 centred 12 px above the head. `0x5c2885..0x5c28a3` loads `DEFAULT.RES` PICC 0x39, ten 26×26 frames of a rising green Z. The engine shares the KO stars' frame clock and hides the marker on unrevealed silhouettes [eng].
- **Mission Select (`MenuScreen::MissionSelect`)**: Scans all 39 `DATA/Levels/*.rhm` files, pairs each with [`mission_to_red_code`] and `BriefingRecord.title_text_id` (`[0]` title, `[1]` subtitle, `[2]` paragraph), displays a scrollable `NPTF 0xbf` list with `0xb8`/`0xb9` arrows beside `PIC 0x7b` (`629×480`) campaign map, and starts the selected mission via `UiAction::StartMission(stem)` on `[323]` `"Play this mission"`.
- **Menu SFX (`Audio::play_menu_sfx`)**: hover `42`, button click/toggle `2`, confirm/back `11`, slider drag/mission row pick `20`.
- **Loading screen (`RHloadingscreen.cpp` `0x5229a0..0x5239ab`, `ui/loading.rs`)**:
  - `DATA/Interface/Loading.pak` (`0x52389a..0x52391a` fallback; per-mission `.pak` checked first at `0x5236a0`, none ship in retail) stores 3 `1024×768` bzip2 `Image565` frames **[bin] / [data]**: frame 0 = unlit progress bar `(193, 611)..(830, 622)`, frame 1 = lit progress bar, frame 2 = grayscale reveal mask (`0x522e40..0x52310a`).
  - Mask conversion (`0x522f4f..0x52310a`): RGB565 `luma = (39*r8 + 50*g8 + 11*b8) / 100`, linearly normalized over `[min..=max]` to `0..=255` (gradient runs high→low left-to-right). At progress `p ∈ [0, 1]`, `threshold = trunc((1 - p)^2 * 256)` (`0x523387..0x5233a2`); pixels with `mask[i] > threshold` take frame 1 else frame 0 **[bin]**.
  - Stage labels live in `DEFAULT.RES TEXT 0x25` (`0x5233e5`): `[7]` `"Loading map"`, `[9]` `"Loading actors"`, `[12]` `"Loading 3D Elements"`, `[20]` `"Loading scripts"`, `[26]` `"Loading sound"`, `[28]` `"Loading bonus items"`; fallback `Level.res TEXT 0xf443b[262]` `"Please wait a moment…"` **[bin] / [data]**. Fonts (`manager.cfg`): `"Loading"` (`dialog.fnt`), `"Version"` (`tooltips.bfn`).
  - The only draw call of `0x523300` is the version string `"v%d.%d %s"` at the top (`0x523406..0x5234c7`); the stage text is fetched but not drawn there **[bin]**. Mission title and stage label above and below the bar are the engine's, on dark plates **[eng]**.
- **End-of-mission debrief & statistics (`RHMissionStat.cpp` `0x54cf60..0x54e45b`, `0x528e00..0x52a340`, `ui/stats.rs`)**:
  - Two sequential modal screens (`0x529ab0`) centered on `DEFAULT.RES PIC 0x93` (`496×463`) with `"MissionTitle"` (`Title.bfn`) title `Level.res TEXT 0xf443b[24]` `"Mission won"` / `[25]` `"Mission lost"` (`0x52a300`) and `"Debrief"` (`Debrief.bfn`) body **[bin]**: page 1 shows the `.red` victory/defeat debrief text (`0x529e60`, `"Continue"` `TEXT[9]`), page 2 shows `RHMissionStat::BuildSummary` (`0x54e090`, `TEXT 0xf443b[73..=85]`: money raised, money in coffers/characters, lives spared, new men + `#232` joined PCs, Merry Men lost, allied soldiers lost, mission score, `HH:MM` duration from `0x5e2bf0`, plus campaign running totals `[79]/[81]/[83]` from `0x55d370`) **[bin]**. Engine uses `BTTN 0xbe` labeled buttons (`Next mission` / `Return to Sherwood`, `Retry`, `Main menu`) along `y = panel.y + 389` instead of retail icon buttons `0x91`/`0x116`/`0x115` **[eng]**.
- **Dialogue menu (`RHMenuDialogue.cpp`, `0x52a6e0..0x52bfd0`, `ui/dialogue.rs`)**:
  - `ShowDialogBox` (#17, `0x5714a0` → `FUN_0052b070`) builds one modal menu per `.red` dialogue (`FUN_0052b2e0`: `0x18`-byte dialogue records, lines at record `+0xc..+0x10`, 4 bytes each) and runs it (`FUN_00544b80(1, 1)`) **[bin]**. Debug helper `FUN_0052b1b0` → `FUN_0052afd0` plays every dialogue of the level in turn.
  - Layout (`FUN_0052a9a0`) **[bin]**: background `DEFAULT.RES PIC 0x93` (`496×463`, ctor `FUN_00544e60(.., 0x93, ..)`); text box `(50, 50)..(450, 350)` in `"PopupScroll"`; speaker portrait `(330, 50)..(450, 210)` with a `130×170` text exclusion (`FUN_005cb9d0(0x82, 0xaa)`); icon buttons `BTTN 0x91` (green check, `41×44`, tooltip `Level.res TEXT 0xf443b[338]` "Skip to next line") and `BTTN 0x92` (red seal, `41×44`, tooltip `[339]` "End of dialogue") appended in that order to a row at `y = 384` with an `8` px gap (`FUN_005fc060(0, 384.0)`, `FUN_005449e0(list, 8)`) **[bin]**; `0x544a1d..0x544a88` sums widths plus gaps and halves the remaining width (`0x6775d8 = 0.5`), giving x = 203 and 252 **[bin]**.
  - Behaviour (`FUN_0052a660`) **[bin]**: `BTTN 0x91` → `FUN_0052b510` → next line `FUN_0052b560` (stops the previous voice `FUN_005a9c10`, sets text, speaker portrait index clamped to `0..=15` via table `0x6b0b6c`, plays `DLG_*.wav` via `FUN_005a99d0`; past the last line it closes the menu); `BTTN 0x92` → `FUN_0052b520` → close (`FUN_00544b30`). Per-frame message `0x1000` → `FUN_0052b530`: once the voice's end callback (`LAB_005a77e0`, flag `RHSoundManager+0x278`, read by `FUN_005a9bf0`) fired, the menu **auto-advances** to the next line; otherwise it updates the lip-sync mouth frame (`FUN_0052b760`: `FSOUND_GetCurrentLevels` scaled to `0..1`, thresholds `0.01 / 0.02 / 0.15 / 0.3` → frames `0..=4`; after the same frame 3 times in a row it picks a random `0/1`) **[bin]**.
  - Ducking: the ctor calls `FUN_005a99b0` (duck on), the dtor `FUN_0052a830` calls `FUN_005a9c10` (stop voice) and `FUN_005a99c0` (duck off) — see `notes/audio.md` §3 **[bin]**.
  - `TEXT [340]` "Stop dialogue" is not referenced by `RHMenuDialogue` (no code pushes text 0x154): a text the game never shows **[bin]**.
  - **FMOD voice-level estimator (`Fmod.dll` unpacked)** **[bin]**: `Game.exe` calls `FSOUND_Init(44100, 16|32, 8)` (`0x5a6d58..0x5a6d6a`; flag `8` = `FSOUND_INIT_ACCURATEVULEVELS`), plays every mono 44.1 kHz Ogg Vorbis `DLG_*.wav` stream (`0x5a9a27..0x5a9ad7`) at default mono center pan `128` (`Fmod.dll` `0x10021985..0x1002199e`, `0x1001dd45`), and sets channel volume to `dialogue_vol` (`0..=255` from `0x5b3500`). `Fmod.dll` computes the software mix block length `[system+0x48] = max(256, ((mixrate * 25) / 1000) & ~0xff)` = **`1024` output samples** (`23.22 ms` at 44.1 kHz, `0x1000f9bd..0x1000f9e9`), scales channel volume by the equal-power pan table (`0x10033390..0x1003378c`: `pan_table[127] = 180`, `pan_table[128] = 181`, `0x1001042e..0x100104a1`), and per mix block (`0x1000f6e7..0x1000f71b`) calls `0x100106cb` to scan `1024` output steps and take `2 * max(|s * vol_{l,r}| >> 8)` (16-bit PCM, `0x1001085a..0x100109a5`, `0x10010a09..0x10010a1c`) into the per-channel ring buffer `[ch+0x88]`. `_FSOUND_GetCurrentLevels@12` (`0x1001ec60` → `0x10010a2e`) reads `ring[(cur_block + 1) % block_count]` (`0x10010a5a..0x10010aa5`), scales by `1 / 65536` (`0x1002f2e8`), and clamps each channel to `[0, 1]` (`0x10010ae4..0x10010b49`). `Game.exe` `0x5a9b30` returns `min(l + r, 1.0) * (255.0 / max(dialogue_vol, 1.0))` — for mono centered dialogue with non-zero volume, `(peak_l * 180 + peak_r * 181) / 256` = `peak * 361 / 256` (≈ `1.410 * peak`) below the `1.0` clamp.
  - Engine **[eng]**: keeps the auto-sized parchment popup (`Ui::popup`) and scales the scroll, portrait, bitmap font (`BitmapFont::scaled`, cached per scale step), and retail icon buttons (`dialogue::button_rects`) cleanly with the logical UI size (`popup_scale`: `1.0` at 800×600/1024×768, `1.25` at 1280×720, `1.5` at 1600×900/1920×1080, `2.0` at 2560×1440) while respecting the HUD margins and `Ui::scaled`. One ShowDialogBox call = one group of lines (`Session::dialog_groups`), Skip pops the front line, End drops the rest of the group; `Return`/`Space` skip, `Escape` ends; clicks elsewhere are ignored like the retail modal. Lines auto-advance when their spoken WAV ends; a line without a voice waits for the player. Mouths move: `ui::dialogue::Mouth`, stepped every 40 ms **[eng]** (retail: each drawn frame) from `Mixer::voice_level`, which matches `Fmod.dll` + `Game.exe` `0x5a9b30` (`1024`-sample window and `(peak_l * 180 + peak_r * 181) / 256` L+R sum) **[bin]**.

## 6. Open Questions

- The engine scales dialogs and uses its own slider bounds, portrait spacing and minimap margins **[eng]**. See the decoded portrait grid in §5.
- Multiple custom player profiles (`MenuScreen::Profiles`, `save/paths.rs::ProfileStore` + `profiles/Profile_%03i/`), Show movies (`MenuScreen::Movies`), scrolling Credits (`MenuScreen::Credits`), Shortcuts key rebinding (`MenuScreen::Shortcuts`, `settings.toml` v4), campaign progress (`campaign.toml`), mission save/load slots (`MenuScreen::SaveLoad` + `.rhsav` / `.campaign.toml` sidecars), Bink movie playback (`video::Cinematic`), and all Options sliders/checkboxes are live.

## 7. Cheat Console (`F11` in Game.exe; engine: Options → Cheats, `ui/cheats.rs`)

Decoded from `Game.exe`. The following console behaviour is original-game reference material.

**Engine:** there is no console. The codes run only from Options → Cheats (below); `F11` does nothing. The console
description is kept as a record of the original **[eng]**.

- **Object and tables** **[bin]**: the console lives at `game+0x10` (`FUN_0045ad00` builds it). It holds two command
  tables of `{word count, words, help, handler}`: the developer table (`+0x5b8`, 66 commands from `FUN_0045b620`, e.g. `HELP`,
  `WIN`, `HIGHLANDER`, `NUKE`, `HONOLULU`, `I AM THE WINNER`, with help strings) and the retail table (`+0x5d8`, 9 codes from
  `FUN_0045b900`, no help). The codes are stored in upper case, so a plain-ASCII search for `goodluck` finds nothing.
  `+0x5b6` (locked) starts at 1, and `FUN_00460600` then returns the retail table. Typing the line whose MD5 is
  `8f986776f01f52c1225231ae93ab634f` (`0x6ac948`, MD5 via `FUN_005e1b20`) unlocks the developer table, printing
  "Praised be His Name." (`FUN_0045c1a0`). The files hold the pass phrase only as this MD5, so it cannot be
  read from them; it opens nothing but the developers' console, which the engine does not have.
- **Opening** **[bin]**: `F11` (a reserved key, `notes/keys.md` §3) posts a HUD message that calls `FUN_005138b0` (`0x512879`).
  While locked, the console opens only if the state of the Kneel toggle button (`BTTN 0x02`, `hud+0x1f7c`, state `+0x7c`
  = `hud+0x1ff8`) is 5 or 8 (`0x5138da`). In `FUN_005167b0`, states 5 and 8 mean the mouse is over the button (unchecked or
  checked); 6 and 9 are the same states without hover, and 7 and 10 are pressed. Hover is only set on an enabled button
  (`+5`). `0x4ded90` skips PCs rejected by `0x4db7b0` and posture 5, groups postures 3/10 together,
  and counts all other postures (including standing) toward Kneel. The latter group alone or mixed (results 1/3) enables the button (`0x513b0b`, table `0x513cec`, store `0x513cda`) **[bin]**. Unlocked, the console opens anywhere. On opening it clears the window (`0x5ef390`), prints `"Enter Code:"`
  (`0x6b0550`) when locked, and runs a **modal** key loop (`0x51393b..0x51395c`), so the game is frozen while it is open.
- **Keys (`FUN_0045bc80`)** **[bin]**: printable characters are upper-cased (`toupper`) and inserted at the cursor;
  Backspace, Delete, Left and Right edit the line. Up and Down walk a 10-line history ring (`+0x8b`, stride `0x84`, index
  `+0x5b4`). Tab returns immediately while locked (`0x45c3f5..0x45c3fd`). Only the developer console cycles matches, comparing the current word with command prefixes from the next table entry (`0x45c408..0x45c4d0`) **[bin]**.
  Enter on an empty line closes the console. Otherwise Enter stores the line in the history and runs it. Afterwards the
  console also closes when the mission has ended (`game+0x4a52..0x4a54`) or the command set `+0x684` (only `WIN`). The
  original ignores Escape.
- **Dispatch (`FUN_0045c1a0`, tokenizer `FUN_0045c360`)** **[bin]**: the line is split on single spaces (two spaces make
  an empty word). The first entry whose words all match is called with `(argc, argv)`. An unknown line prints nothing.
  Output goes to the console window (`FUN_005edae0` / `FUN_005ede40`).
- **Look** **[bin + eng]**: GDI text, white (`0xffffff`) on black (`SetBkColor(0)`), in the console's fixed font ("Lucida
  Sans Console" `0x6bba10`). Output lines scroll up; the input line is drawn with a cursor bar (`FUN_005ed740`). No
  `DEFAULT.RES` resource is used.
- **Retail codes** (shared handler = the developer command name; every effect **[bin]** unless marked). No code toggles
  except `PAM` and `EINSTEIN`.

| Code | Handler | Effect | Console text |
|---|---|---|---|
| `GOODLUCK [n]` | `AMULETS` `0x45eaa0` | **Sets** clovers (campaign value 0, `FUN_004520e0(0, n)`) to `n` (`%u`), default **100**; above the pick-up cap of 10 | `Amulets [amount]`, `%u amulets added to the campaign.` |
| `EINSTEIN` | `0x45e290` | Toggles the 3D-obstacle debug display (`game+0x4b36`). Engine: the F1 debug overlay, which draws the obstacles **[eng]** | `3D-obstacles displayed.` / `hidden.` |
| `CASH [arg]` | `EZB` `0x45f0c0` | `FUN_00450b60(1, n)`: band money and mission "money raised" `+n`. `n` = **1000**; `HUNDRED` 100, `THOUSAND` 1000, `TENTHOUSAND` 10000, `HUNDREDTHOUSAND` 100000, else `%u`. `CENT`, shown in the help, is not recognised and adds 0 | `Money !`; with no argument also `Try also the following :` and four `CASH …` lines |
| `IMMUNITY` | `HIGHLANDER` `0x45d840` | Sets `+0x496 = 1` on every PC (`game+0x4ccc`); never cleared. `+0x496` skips KO damage (`0x471e54`) and keeps health (`0x482203`). It is saved with the character (`0x479b84`) | `Friends invulnerable` |
| `MERRYMAN` | `KOLKOZ` `0x4600b0` | `FUN_004524b0(0xffff)` on the campaign: a lost member returns (odd `rand`) or a random merry man joins (`Campaign::recruit`). Only the campaign band changes; nobody appears in the mission | `New member !` |
| `PAM` | `PAMELA ANDERSON` `0x45dce0` | Toggles `DAT_006c07de`, saved by the AI serializer (`0x4148b0`). The soldier swordfight decision `FUN_0043db20` returns at `0x43e329`: no back-off and no strike choice. Engine: guards in `SWORDFIGHT` never pick a strike (`Ai::stupid_melee`). Being a process global it lasts across missions until toggled again; the engine keeps it in `ui::cheats::pam()` and seeds each new mission's `Ai::stupid_melee` from it, and a loaded mission save sets it (R35, review R33 L3) | `Pamela Anderson`, then `Soldiers are stupid !` / `smart !` |
| `UNBLIP` | `UBIQUITY` `0x4600e0` | Every blipped (`+8`) human NPC (`type & 0xf == 4`: soldiers and civilians) gets vfunc `+0x34` (UnBlip): their full sprites show, not the blip silhouettes (`notes/world-objects.md`) | `Unblip !` |
| `WINNER` | `WIN` `0x45cda0` | Does nothing in Sherwood (mission location `+0x3c == 8`). Otherwise: `+0x684 = 1` (closes the console). Money: `+= (stat+0x0c on characters − stat+0x04 raised) + stat+0x08 coffers`, i.e. all the money still in the level. Story missions also get their rescue: S01 Stuteley + "Paysan A/B/C", S02 Will, S03 Little John, S04 Tuck, S05 Marian, H07 "Paysan A/B/C". The three names (`0x45ceed..0x45cfa2`) map to fight plates `0x131..0x133` (`0x492b07..0x492cd3`) and the corresponding MerryMan A/B/C slot pairs (`0x493402..0x493644`, `profile.cpf`) **[bin + data]**. Each live (`+0x12 != 0`) element of `game+0x48dc` with `type & 0xf == 3` and subtype `0x12` (`BONUS_Shield`, the coats of arms) adds its `+0xae` value to campaign value 3 (`0x45d4eb..0x45d538`, `FUN_00450b60(3, sum)`) **[bin]**; engine: the uncollected static shield bonuses not already won by `WinBlazon` add to `Campaign::blazons`. Ends with `FUN_004e3220(1)` = victory | `Mission won !` |
| `BINGO` | `FULLHOUSE` `0x45f050` | Every PC (`FUN_0057aa20`): all 3 action slots set to **999** (`FUN_0049f640`) | `Ammunition !` |

- **The printed guide's `timeless` ("Stop time") does not exist** in Game.exe 1.1 (build 80557): no such string, in any
  case or encoding. Its place in the retail table (2nd) holds `EINSTEIN`.
- **Engine extras** **[eng]** (matched after the retail table):

| Code | Effect | Console text |
|---|---|---|
| `TIMELESS` | Toggles `Scene::timeless`: `Scene::step` skips the NPC AI, holds every non-hero mover in place and slides each knocked-out NPC's wake-up tick, so the guards and civilians stand still while the heroes act. Scripts, arrows in flight, carts and the heroes run on. Not saved | `Time stands still !` / `Time flows again.` |
| `UNLOCK` | `PatchSystem::unlock_all`: clears every lock flag (`+0x8c..+0x8f`) of every `FARM` gate/door through `set_gate_flag` (which re-activates the nav door), clears the alternate flags a patch toggle would swap in, and any stray locked nav door. A script may lock a door again later | `N locked doors opened !` |

- **Options → Cheats** **[eng]** (`MenuScreen::Cheats`): from the in-mission Options, `Cheats...` lists every code
  (`ui::cheats::CHEAT_INFO`) as a button with a short description; toggles (`PAM`, `EINSTEIN`, `TIMELESS`) show
  `ON` / `OFF` (`cheats::toggle_state`). A click emits `UiAction::RunCheat(code)`, which `main.rs` runs on the paused
  mission through `Session::run_cheat` (`cheats::execute`); the code's answer is shown at the foot of the
  scroll, and `WINNER` resumes the game so the victory plays. Cheats apply at once (Options' Cancel does not undo them).
  OK / Escape go back to Options with its unconfirmed edits kept.
- **Save/load** **[bin]**: `PAM` (`DAT_006c07de`) and `IMMUNITY` (`+0x496`) are saved by the original. Engine `.rhsav`
  v16 saves `Ai::stupid_melee` after the radio state and `Actions::invulnerable` after the disguises. Clovers, money,
  recruits and ammunition are ordinary saved state. `EINSTEIN` is a display toggle and is not saved.

## 8. Playing from afar: pick sizes and UI size [eng]

Engine extra; see `notes/rendering.md` *Far zoom* for the camera side.

- **Minimum pick size** (`scene::PickSlack`, `game::near_pick`): `Scene::set_pick_zoom(cam.zoom)`
  (before map clicks and the cursor update) turns the zoom into map-space slack. At zoom >= 1 there
  is none. From 1 to 0.75 slack ramps up to the full minimum screen radii and stays there

  below: `PICK_CHARACTER_PX = 24` around a character's body line (feet → head point) and
  `PICK_ITEM_PX = 20` around the centre of a scroll, bonus, interactive / shootable target or hot
  door outline. Proximity only applies when nothing is hit exactly at the pointer (an exact hit on
  any kind always wins, so a click on drawn pixels never changes meaning), and among the candidates
  the nearest wins (ties: characters, then items, targets, doors). `pick_character`,
  `Scene::{scroll_at_tick, bonus_at_tick, target_at_tick, door_at}` all fall back to it, so the
  context cursor, the hover ring and the clicks agree.
- **UI size** (`MenuSettings::ui_scale`, `ui::UiScale`, Options "UI size: auto / 1x / 1.25x / 1.5x / 2x"):
  the HUD, story / dialogue popups, the console, menus, briefing, campaign map, outcome screens and
  toasts are drawn by `UiTextures::with_ui_scale` into an off-screen layer of `view / scale`
  logical pixels, then stretched over the window (premultiplied-alpha composite; nearest at 2×,
  linear at 1.25× / 1.5×). Auto uses 1× up to 1440p, 1.25× from 1600 px of height,

  1.5× from 2000 (4K); every choice is capped so the logical screen stays at least 800×600. The
  saved value is the choice (`"auto"`), not the factor, so existing v7 files with `auto` get the new
  smaller size without a settings version bump. Pointer events for the UI are divided by the scale (`scale_event`, `ui_point`);
  map clicks keep window pixels (`Session::handle_event_inner` splits them). `Hud::ui_scale` maps
  the cursor back to the map and sizes the minimap's view rectangle.
- **Cursor under modal popups**: the in-mission cursor is drawn by `Hud::draw` at
  `Hud::mouse_pos`, which only the HUD's own event handler updated; the victory "leave now?"
  prompt, story popups and dialogue boxes return before it, so the drawn cursor froze while the
  pointer moved (at every UI size). `Session::handle_event_inner` now calls `Hud::track_pointer`
  (logical UI coordinates) before the modal branches, and `sync_hud` shows the plain arrow while a
  popup is open instead of a context cursor of the map underneath. Menus, briefing, campaign map,
  team select, production report and outcome screens draw their cursor from the main loop's pointer
  and were not affected.
- **Options row** (where the "Cheats" label was): `UI size: …` (cycles), `Zoom: far / classic`
  (`MenuSettings::wide_zoom`, default far), `Cheats...`. Both persist in `settings.toml` v7
  (`wide_zoom`, `ui_scale`); older files load with far zoom and auto size.

## 9. Gamepad [eng]

Game.exe reads a DirectInput joystick only for QuickActions (`FUN_00519c70`, `notes/actions.md`): button 7
released plans, button 5 held + one tap launches the current hero's first QuickAction, two taps (250 ms)
everyone's. The engine plays the whole game from an SDL3 gamepad (`engine/src/input/gamepad.rs`); the button
layout is the table in `engine/README.md`.

- **One input path.** `GamepadMapper` turns pad events into the SDL mouse and keyboard events the game
  already handles (`MouseMotion` with `xrel`/`yrel` and the held buttons, `MouseButtonDown/Up`,
  `MouseWheel` at the cursor, `KeyDown`/`KeyUp` for Esc, Enter, Tab and the arrows), each with the
  modifiers it is to be seen with. `run_game` dispatches them through the same per-state code as real
  input, so the HUD, popups, the dialogue box, script locks, menus, briefing, campaign map, team select
  and outcome screens all behave as with the mouse. Only what has no single key is a `PadCommand` run by
  `Session::pad_command`: previous / next hero, next action slot, crouch toggle, plan / launch / clear
  QuickActions, pause toggle, pause menu, speed step, rewind. They are gated like the keys: nothing under a
  popup, only pause and the pause menu under a script lock.
- **Contexts.** In a mission the face buttons and D-pad are orders; on every other screen the pad is a
  cursor plus Enter (Y), Esc (B, Start), Tab (Back) and arrows (D-pad, auto-repeat 0.35 s then every
  0.09 s), which the keyboard-navigable screens (Options, lists) already take.
- **Cursor.** Radial dead zone 0.18; speed 0.75 window heights per second at full tilt, quadratic
  response (fine aiming near the centre), ramping ×2.5 over 0.6 s held at ≥ 90 % tilt; L3 toggles a ×0.3
  precise mode; Options → Game multiplies it (Slow 0.6, Normal 1, Fast 1.5, Faster 2.2; `settings.toml`
  `gamepad_cursor_speed`, 0.25–3). The drawn cursor is the game's own, so the hardware mouse and the pad
  share it: a real mouse motion moves it back under the mouse and the pad carries on from there. Triggers
  press at 0.5 and release at 0.3.
- **Modifiers.** LT held is Shift (add to the selection, Shift-click orders, faster scrolling); an RT press
  with LT held is a Ctrl right click instead (finishing off).
- **Hot-plug.** `Gamepads` opens a pad on `GamepadAdded` (SDL sends it for pads present at start too) and
  closes it on `GamepadRemoved`, which also lets go of any button the pad held (no stuck drag). With no pad,
  or with Options → Game → Gamepad off (`settings.toml` `gamepad`, version 9; older files load with it on),
  nothing changes.
- Not covered: typing a profile name needs the keyboard. The mapping is unit-tested with synthetic SDL
  gamepad events (`input::gamepad` tests, `a_gamepad_plays_the_mission_through_mouse_and_key_events`,
  `a_gamepad_works_the_menus`); it has not been tried on a physical pad yet.
