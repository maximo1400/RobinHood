# Text, Fonts, Briefings & UI Assets (`engine/src/text/`, `formats/{sres,bfn,red}.rs`)

## Formats Implemented

1. **`SRES` Resource Archives** (`engine/src/formats/sres.rs`):
   - Parses `"SRES"` v`0x100` archives byte-exactly, including all 10 entry types (`PIC `, `PICC`, `CUR `, `BTTN`, `SLID`, `NPTF`, `RDO `, `TOGL`, `TEXT`, `WAVE`) and the optional `(count + 1) * u32` trailing offset table.
   - `TEXT` strings are UTF-16LE; `WAVE` paths are Windows-1252.
   - Images use `u16 w, u16 h, u32 codec (0=raw, 1=zlib, 2=bzip2), u32 size`. Handles the `PICC 0x10b` over-inflating zlib frames by taking the first `w * h * 2` bytes.
   - **Colour keys in `DEFAULT.RES`**: `0x07C0` (and `0x07E0`) is transparent, and `0x001F` is the translucent shadow key (present in 208 images across `CUR`, `BTTN`, `PICC`, `NPTF`, `PIC` entries — e.g. cursor drop-shadow borders). `ResImage::decode_rgba()` uses `formats::sprite_pixel_rgba`.
   - **Verified on all 4 `.res` files**: `DEFAULT.RES` (292 entries, no offset table), `2047/data/Text/Level.res` (508 entries, offset table), `DATA/Sounds/Exclamations/actors.res` and `DATA/Text/actors.res` (34 entries each, offset table), decoding 1,294+ images.

2. **Fonts & `manager.cfg`** (`engine/src/formats/bfn.rs`):
   - `SBFONT` (`.bfn` / `dialog.fnt`): 11 bitmap fonts in `DATA/Interface/Fonts/` with 161–162 glyphs each, colour RGB565 strip + greyscale RGB565 alpha strip (`(v & 31) / 31`).
   - Advance = `pre + width + post + spacing`. **Space (`' '`) quirk**: several `.bfn` fonts map `' '` to `x=0` overlapping `'!'`, so `' '` advances the pen without blitting strip pixels.
   - `SBTTFT` (`.tfn`, 90 bytes): 16 TrueType descriptors (SimSun/Arial, size, bold, RGB color).
   - `manager.cfg`: maps 20 UI roles (`PopupScroll -> Scroll.bfn`, `Debrief -> Debrief.bfn`, `Dialogue -> Dialog.fnt`, `Tooltips -> tooltips.bfn`, `MissionTitle -> Title.bfn`, etc.).

3. **`.red` Level Briefings** (`engine/src/formats/red.rs`):
   - Parses all 57 `DATA/Text/RHLevelXX.red` files byte-exactly and validates every `title`, `picture`, `dialogs` (`TEXT` + `WAVE` + `SPEAKERS[0..21]`), `hints`, `victory`, `defeat`, and `objectives` ID against `Level.res`.

## Identified UI / HUD / Scroll Assets (`DEFAULT.RES`)

- **Parchment boxes**:
  - `PIC 0xa2` (`496×200`, wide top/bottom rolled scroll — 3-sliced vertically for `Popups`)
  - `PIC 0x26` / `0xed` (`400×200`, horizontal rolled scroll)
  - `PIC 0x93` (`496×463`, large rolled scroll)
  - `PIC 0x85` (`220×100`, torn parchment note)
- **HUD frame pieces** (bottom edge `320 + 384 + 320 = 1024 px` wide):
  - `PIC 0x2e` (`46×63`, top-left foliage corner)
  - `PIC 0x2f` (`46×63`, top-right foliage corner)
  - `PIC 0x30` (`320×165`, bottom-left foliage frame)
  - `PIC 0x33` (`384×110`, bottom-center foliage frame)
  - `PIC 0x32` (`160×110`, bottom-center filler foliage)
  - `PIC 0x31` (`320×165`, bottom-right foliage frame)
  - `NPTF 0xbf` (6 slots: `424×39` / `8×28` text/bar frame)
  - `PIC 0x11b` (`422×3`, horizontal divider)
- **Mouse cursors**: 79 `CUR ` entries (101 total frames) with hotspot `(hot_x, hot_y)` and frame delay `d` (`0` or `2`).

## Public Rust API (for Script VM & Engine Integration)

```rust
use rhviewer::text::{DEFAULT_POPUP_TICKS, Popups, TextRenderer, TextSystem};

let mut text_sys = TextSystem::load(&game_data)?;
text_sys.set_mission("H01_Lin_VL"); // binds RHLevelHA.red for hint indices < 1000

let mut popups = Popups::new();
popups.push(0, Some("Godwin"), DEFAULT_POPUP_TICKS); // resolves RHLevelHA hint[0] + portrait
popups.push(0xf4240, Some("Godwin"), 150);           // resolves Level.res TEXT 0xf4240 directly
popups.push_line(0xf442b, 0, Some("Scathlock"), 150);// single dialog line

// Per frame (25 ticks/s):
popups.tick();
popups.draw(&mut canvas, &mut text_renderer, &text_sys)?;
```

- `TextRenderer::draw_line(canvas, font, text, x, y)` and `TextRenderer::draw_wrapped(canvas, font, text, (x, y, w, h), line_gap)` draw arbitrary strings with any `.bfn` font.
- `TextSystem::export_cursors_and_hud(&out_dir)` exports all 79 cursors (101 frames) and 13 HUD frame slot images as RGBA PNGs.

## Open Questions

- Exact `.rhm` → `.red` lookup table inside `Game.exe` (currently mapped by mission prefix in `mission_to_red_code`).
- Menu UI strings (buttons, main options) are not in `DEFAULT.RES` or `Level.res` (likely in `Game.exe` or `Start.sxt`).
- `BTTN` 4-slot bitmask semantics and `SBFONT` header fields `0x2e` (`style`) / `0x36` (`unk`).
