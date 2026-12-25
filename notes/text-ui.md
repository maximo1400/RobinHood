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
   - [bin] `0x6170d0` loads the bitmap font. `0x6146b8..0x614738` centres text vertically using the 0x3a metric when the box exceeds the strip height.
   - [bin] Advance = `pre + width + post + spacing` (`0x617090`, `0x617080`, `0x61ea50`). **Space (`' '`) quirk**: several `.bfn` fonts map `' '` to `x=0` overlapping `'!'`, so `' '` advances the pen without blitting strip pixels.
   - `SBTTFT` (`.tfn`, 90 bytes): 16 TrueType descriptors (SimSun/Arial, size, bold, RGB color). [bin] Game.exe reads the face and colour at `0x616947` and calls GDI `CreateFontA` at `0x6167d6`.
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
  - `PIC 0x32` (`160×110`, bottom foliage at x = 320, `0x50b146` [bin], tiled across wide-screen gaps [eng])
  - `PIC 0x31` (`320×165`, bottom-right foliage frame)
  - `NPTF 0xbf` (6 slots: `424×39` / `8×28` text/bar frame)
  - `PIC 0x11b` (`422×3`, horizontal divider)
- **Mouse cursors**: 79 `CUR ` entries (101 total frames) with hotspot `(hot_x, hot_y)` and delay `d` (`0` or `2`). [bin] Draw at pointer minus hotspot (`0x5f1e27`). Reset on cursor change (`0x5f14ec`) and advance one frame after strictly more than `25 × d` ms (`0x5f4790`).
- **Buttons** [bin] `0x516330` and the jump table at `0x516378` map `BTTN` slots 0–3 to disabled, normal, hover and pressed. Portrait action buttons use [different RDO states](hud-menus.md) (`0x5da970`).
- **Menu strings** [bin] `Level.res TEXT 0xF443B` (`0x5e2414`) supplies button labels and tooltips. See `0x5cee0f..0x5cee9e` for shortcut labels and `0x492d30` for item tooltips.

## Runtime text

Bind the mission first. H01_Lin_VL uses RHLevelHA.red for hints below 1000. Popup 0 selects hint[0], 0xf4240 selects Level.res TEXT, and `push_line(0xf442b, 0, …)` selects one dialogue line. Tick at 25 Hz (150 ticks = 6 s).

- `TextRenderer::draw_line(canvas, font, text, x, y)` and `TextRenderer::draw_wrapped(canvas, font, text, (x, y, w, h), line_gap)` draw arbitrary strings with any `.bfn` font.
- `TextSystem::export_cursors_and_hud(&out_dir)` exports all 79 cursors (101 frames) and 13 HUD frame slot images as RGBA PNGs.
- With *Remade textures* on, `text/lettering.rs` stands in for every `.bfn`: see `rendering.md`, "Remade textures".

## Mission texts

- The `.red` file is "RHLevel" + the mission's two-letter id from `profile.cpf` + ".red" (`0x63c7c0`, strings `0x6beeb0`,
  `0x6beea8`) **[bin]**; `mission_to_red_code` gives the same id for every mission but SherwoodOutro, whose own `EY` holds the
  text of an unrelated ambush. It only speaks and shows no text, so nothing is seen of it **[data]**; the engine uses `vo` **[eng]**.
- `SBFONT` `0x2e` and `0x36` have no effect on bitmap fonts: [ui-text-audio](ui-text-audio.md).
