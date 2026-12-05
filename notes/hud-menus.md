# In-Game HUD and Menus Layout & Assets

Notes and exact resource mappings for Workstream R (`engine/src/ui/` and `engine/src/bin/rhui.rs`).
Tags match the project convention: verified from binary assets/`Game.exe` vs inferred (`**[inf]**`).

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
| `0x32` | `160×110` | `[320 .. (W-384)/2]` and `[(W+384)/2 .. W-320]` at `y = H - 110` | Horizontal foliage filler for `W > 1024` (e.g. `1280×720`) **[inf]** |

`BTTN` slot convention in `DEFAULT.RES`: `s0` = disabled (omitted on `mask = 0xe` buttons), `s1` = normal, `s2` = hover, `s3` = pressed/active.

## 2. Hero Portrait Bar & Health Bars

Mapped in `Game.exe` (`0x492300..0x492b00`) and verified pixel-by-pixel against `BTTN` + `PIC` (`112×50` each):

| Character / `SCOT` label | Portrait `BTTN` | KO `PIC` |
| --- | --- | --- |
| `RobinHood`, `RobinTown` | `0x47` | `0x12b` |
| `Friar Tuck` | `0x48` | `0x12f` |
| `LadyMarian` | `0x49` | `0x130` |
| `LittleJohn` | `0x4a` | `0x12c` |
| `WillScarlet` | `0x4b` | `0x12d` |
| `Stuteley` | `0x2a` | `0x12e` |
| `MerryManA` | `0x71` | `0x131` |
| `MerryManB` | `0x72` | `0x132` |
| `MerryManC` | `0x73` | `0x133` |

- Portrait layout **[inf]**: Centered in the bottom tray at `y = H - 58`, `gap = 8 px` (compressed cleanly to `2..8 px` and clamped right of `x = 198` so `BTTN 0xf1` Select-All never collides on narrow viewports with 5+ heroes).
- Health bar depletion (`BTTN 0x47 s1` pixel bounds + `PIC 0x46` `1×18`): the right-hand green plate spans `x = 50..106` (`w = 56`), `y = 11..40` (`h = 29`). When `0 < hp < max_hp`, `PIC 0x46` is stretched over the missing right sub-rect `[x + 50 + filled_w .. x + 106]`, `y = 11..40`. When `hp <= 0`, the KO `PIC` is drawn instead.

## 3. Minimap & HUD Action Buttons

- **Minimap source**: `DATA/Levels/{Day,Fog,Night}/{level}.min` (same mode/fallback lookup as [`GameData::backdrop_path`]), loaded with `formats::backdrop::read_images`. Corners contain chroma-green (`0x07e0`) transparent keys around a rolled parchment scroll (`158×246` up to `225×246`), so `UiTextures::ensure_img565_keyed` decodes `.min` into `ABGR8888` with green transparency.
- **Minimap placement & projection** **[inf]**: Top-right at `(W - mw - 16, 66)` — sits cleanly below the top-right buttons and clear of centered `Popups` (`496 px` wide, `x <= 760` at `1024×768`). World `(0..map_w, 0..map_h)` is mapped into the inner scroll area inset by `(14, 12, mw - 28, mh - 24)` to avoid plotting hero/soldier blips or the yellow camera rectangle onto the rolled parchment border. Left click/drag inside the minimap emits `UiAction::MoveCamera(wx, wy)`.
- **HUD Action Buttons** **[inf]** (`DEFAULT.RES` native sizes):
  - Bottom-left: `0x02` (`43×45`, Crouch, tooltip `0xf443b[283]`) at `(18, H - 104)`, `0x03` (`43×62`, Stand, `[284]`) at `(64, H - 112)`, `0xf1` (`74×60`, Select all, `[294]`) at `(114, H - 68)`.
  - Bottom-right: `0x17` (`29×95`, Horn, `[286]` `"Launch a QuickAction"`) at `(W - 39, H - 105)`. Wired to `UiAction::SoundHorn` / `QuickActions` (saves pending orders and starts playback on click, or clears while playing), showing a muted/bright gold border highlight when `quick_action_ready` or `quick_action_playing` is active.
  - Top-right: `0x0e` (`33×33`, Pause/Menu) at `(W - 42, 12)`, `0x01` (`43×41`, Toggle objectives) at `(W - 92, 10)`, `0xfb` (`74×53`, Toggle minimap) at `(W - 172, 6)`, `0x3c` (`74×60`, Enemy FOV, `[288]`) at `(W - 252, 4)`, and a custom themed Walkable Areas & Pathing Graph toggle button (`44×42`, `Hud::show_walk_overlay` / `UiAction::ToggleWalkOverlay`, hotkey `Tab`) immediately left of Enemy FOV at `(W - 304, 10)`.
  - Zoom towers: `0x04` (`26×46`, Zoom in, `[289]`) and `0x05` (`26×54`, Zoom out, `[290]`) placed just left of the minimap (`x = minimap.x - 34`, `y = 68 / 118`), shifting to `(W - 36)` when the minimap is hidden.
  - **Pause indicator (`Hud::paused`)** **[inf]**: Pressing `Space` pauses/unpauses simulation while keeping WASD/arrow camera scrolling active (`Shift+Space` plays QuickActions); when `Hud::paused` is `true`, draws a top-center dark parchment/gold `"PAUSED"` badge (`y = 14`, with `||` pause bars) so toggling gameplay pause gives unmistakable visual feedback.
- **Objectives display** **[inf]**: Loaded initially from `BriefingRecord.objectives.text_id` (and updated dynamically via `Hud::sync_objectives(&[Objective], &TextSystem)`) in a translucent top-left panel `(18, 68)` sized `232 px` wide at `W <= 1120` (avoiding overlap with top-center `Popups`) and `276 px` wide at wider resolutions.

## 4. Context-Sensitive Mouse Cursors (`CUR `)

Rendered with each entry's `(hot_x, hot_y)` offset anchored at `mouse_pos` and frame stepping every `meta.delay` ticks:
- `Default`: `0x11` (`hot = (0, 0)`)
- `HoverUi`: `0x5d` (`hot = (1, 1)`)
- `SelectHero(0..=4)`: `0xca..=0xce` (`hot = (17, 40)`)
- `Walk` / `Run` / `Blocked`: `0x3a` (`(10, 31)`) / `0x112` / `0x3b` (`(10, 31)`)
- `Attack` / `AttackRed` / `Knockout` / `Bow`: `0xc4` / `0xc5` / `0x5e` / `0x60`
- `Interact` / `Talk` / `Door` / `Locked` / `Target` / `TargetRed` / `Cancel`: `0x5b` / `0xf8` / `0x10e` / `0x110` / `0x34` / `0x35` / `0x1d`

## 5. Menus, Widgets, Strings & Audio (`DEFAULT.RES`, `Level.res`, `menu.fxg`)

- **Main Menu (`MenuScreen::Main`)**: Renders `2047/data/Interface/Start.sxt` (`1024×768` bzip2 `Image565`, aspect-preserved). The 5-button `BTTN 0xbe` stack is anchored at `y = 0.56 * H` so Robin Hood's eyes remain uncovered above `"Play!"`. Strings from `Level.res TEXT 0xF443B`: `[0]` `"Play!"`, `[297]` `"Select mission"`, `[10]` `"Load"`, `[12]` `"Options"`, `[4]` `"Exit to windows"`.
- **Pause Menu (`MenuScreen::Pause`)**: Dark scrim over the live HUD/scene with centered `PIC 0x93` (`496×463`) scroll and `PIC 0x11b` (`422×3`) divider. Buttons (`BTTN 0xbe`): `[9]` `"Continue"`, `[10]` `"Load"`, `[11]` `"Save"`, `[12]` `"Options"`, `[13]` `"Restart"`, `[14]` `"Quit"`.
- **Options Menu (`MenuScreen::Options`)**: Standalone renders over `PIC 0xba` (`1024×512` Sherwood Forest backdrop stretched to viewport); Pause-originated renders dimmed over Pause. Uses vertical 3-sliced `PIC 0xa2` (`496 px` wide, stretched to `568 px` tall).
  - Volume sliders (`SLID 0xc9`, `mask = 0x3f`): `s0` (`25×21`) left bracket, `s2` (`25×21`) right bracket, `s4` (`23×1`) wooden track rail (drawn 5px high between brackets), `s3` (`23×22`) normal knob, `s5` (`23×21`) active/hovered knob. Strings: `[56]` `"FX volume"`, `[58]` `"Music volume"`, `[57]` `"Dialogue volume"`.
  - Graphics checkboxes (`RDO 0xd3`, `44×47`, `mask = 0x7e`): `s2`/`s5` unchecked (normal/hover), `s3`/`s4` checked (normal/hover), `s1` disabled. Strings: `[48]` `"Transparent shadows"` (`SceneRenderer::transparent_shadows` / `DrawOptions::transparent_shadows`), `[47]` `"Alpha field of vision"` (`ai::overlay::draw_with_alpha`), `[168]` `"Display outlines"` (`SceneRenderer::outlines`), plus `"Auto-continue melee"` (`Actions::auto_continue_melee`, default `true`). Filtering row (`UpscaleMode`): `"Nearest"`, `"Smooth"` (`Linear`, default), `"Sharp 2x"` (`Sharp2x`), applied live via `SceneRenderer::set_upscale_mode`. All options persist in `settings.toml` and apply live at startup, mission load, and `Command::ApplySettings`.
  - Difficulty presets (`[34]` `"Easy"`, `[35]` `"Medium"`, `[36]` `"Hard"`) and actions (`[15]` `"OK"`, `[16]` `"Cancel"`).
- **Action slots & purse availability (`FUN_00456d20`)**: Hero action slots (`PICC 0xf3` / `PIC 0x11c..=0x127`) sit centered above the lead selected hero's portrait. In campaign missions, Robin's purse (`Order::ThrowPurse`, item `4`) is disabled visually and refused on click/hotkey whenever `campaign.money + session_purse_delta < 50`, matching `FUN_00456d20` (`0x456d7f`: `[campaign+0x98] < 0x32`), while standalone (`!in_campaign`) missions keep it unrestricted.
- **Mission Select (`MenuScreen::MissionSelect`)**: Scans all 39 `DATA/Levels/*.rhm` files, pairs each with [`mission_to_red_code`] and `BriefingRecord.title_text_id` (`[0]` title, `[1]` subtitle, `[2]` paragraph), displays a scrollable `NPTF 0xbf` list with `0xb8`/`0xb9` arrows beside `PIC 0x7b` (`629×480`) campaign map, and starts the selected mission via `UiAction::StartMission(stem)` on `[323]` `"Play this mission"`.
- **Menu SFX (`Audio::play_menu_sfx`)**: hover `42`, button click/toggle `2`, confirm/back `11`, slider drag/mission row pick `20`.

## 6. Open Questions

- Exact original per-pixel coordinates inside `DEFAULT.RES` dialogs (`0x538a8a` slider bounds, `0x492300` portrait spacing, `0x50e500` minimap inset) were approximated cleanly around image dimensions rather than duplicating every absolute retail offset at fixed `1024×768`, so the layout scales across `1024×768` and `1280×720` **[inf]**.
- Multiple custom player profiles (the retail profile selector) are not implemented; campaign progress (`campaign.toml`), mission save/load slots (`MenuScreen::SaveLoad` + `.rhsav` / `.campaign.toml` sidecars), Bink movie playback (`video::Cinematic`), and all Options sliders/checkboxes are live.
