# Round 1 Independent Review — Robin Hood Data Formats & Tools

Independent verification of [NOTES.md](/home/max/Projects/RobinHood/NOTES.md), [notes/rawsprites.md](/home/max/Projects/RobinHood/notes/rawsprites.md), [notes/ui-text-audio.md](/home/max/Projects/RobinHood/notes/ui-text-audio.md), and the five parsers in `tools/` (`rhimg.py`, `rhsprites.py`, `rhsprites_raw.py`, `rhres.py`, `rhmisc.py`) using Python 3 stdlib-only scripts executed with `python3 -I` against all shipped files in `game/DATA` and `game/2047`.

**Scope excluded per instructions:** `.scb`, `.rhm`, `.rhp`, `tools/rhlevel.py`, `tools/rhscript.py`, `notes/levels.md`, `notes/scripts.md`, `engine/`.

---

## 1. Backdrop & Packed Images (`.map`, `.min`, `.pak`)

- **Check script:** [check_images.py](/home/max/Projects/RobinHood/review/scripts/check_images.py) (`python3 -I review/scripts/check_images.py`)
- **Files checked:** **50** files (`20` `.map`, `28` `.min`, `2` `.pak`), **53** embedded images total.
  - `51 / 53` images use `type = 2` (bzip2) and decompress to exact `w * h * 2` bytes with 0 unused/trailing bytes.
  - `2 / 53` images use `type = 1` (zlib) and decompress to exact `w * h * 2` bytes.

### Findings

1. **[confirmed problem] `type` is the compression codec (`1` = zlib, `2` = bzip2), not a constant `2` ("16-bit"), and `rhimg.py` crashes on 2 `.min` files**
   - **Docs:** [NOTES.md:25](/home/max/Projects/RobinHood/NOTES.md#L25) states `u32 type(2), u32 csize, bzip2 stream`. [tools/rhimg.py:5](/home/max/Projects/RobinHood/tools/rhimg.py#L5) states `u32 type (2 = 16-bit)` and lines [21-22](/home/max/Projects/RobinHood/tools/rhimg.py#L21-L22) raise `ValueError("no bzip2 stream at offset 0x0")` unless the payload starts with `BZh`.
   - **Evidence:**
     - `game/DATA/Levels/Day/sherwood.min` offset `0x00`: header `e1 00 b6 00 01 00 00 00 78 cb 00 00 78 9c ec bd` → `w=225, h=182, type=1, csize=52088`, payload starts with `78 9c` (zlib), decompresses to `81,900` bytes (`225 * 182 * 2`).
     - `game/DATA/Levels/Fog/sherwood.min` offset `0x00`: identical `225 x 182, type=1, csize=52088` zlib stream.
     - Running `rhimg.read_images()` on either file raises `ValueError: no bzip2 stream at offset 0x0`.
     - Note: `type` here is the same `codec` field (`0`=raw, `1`=zlib, `2`=bzip2) documented for `SRES` images in [notes/ui-text-audio.md:56](/home/max/Projects/RobinHood/notes/ui-text-audio.md#L56).
2. **[confirmed problem] `.pak` file count in `NOTES.md` omits `2047/data/Interface/Slideshow_in.pak`**
   - **Docs:** [NOTES.md:25](/home/max/Projects/RobinHood/NOTES.md#L25) lists `.map .min .pak | 20/28/1`.
   - **Evidence:** `game/2047/data/Interface/Slideshow_in.pak` is a valid 2-image `.pak` (`640x480 type=2 csize=1919` and `640x480 type=2 csize=59738`), making the total `.pak` count **2** (and total `.map/.min/.pak` files **50**).
   - *(Note: `game/2047/data/Interface/Start.sxt` also uses this exact 12-byte header + bzip2 RGB565 layout: `1024x768, type=2, csize=182376`, total file `182,388` bytes; see §5.)*
3. **[confirmed OK]** All 20 `.map`, 26 other `.min`, `DATA/Interface/Loading.pak` (3 images), and `2047/data/Interface/Slideshow_in.pak` (2 images) use `type=2` bzip2 and match `w * h * 2` decoded bytes with zero trailing bytes.

---

## 2. Sprite Bank (`robinhood.dic` + `robinhood.bks`)

- **Check script:** [check_sprites.py](/home/max/Projects/RobinHood/review/scripts/check_sprites.py) (`python3 -I review/scripts/check_sprites.py`)
- **Counts verified:**
  - `robinhood.dic`: `magic = 0x0003EBC9`, `134` palettes (`2,015,716` total pixel slots = `503,929` 4-pixel entries), `404,855` frame records, exact size `9,699,680` bytes.
  - Palette colors: `0x07C0` = `348,201`, `0x07E0` = `4`, `0x001F` = `212,633`, `0x0000` = `12,380`.
  - Paletted frames: `394,721 / 394,721` valid (`palette < 134`, `byte_size == ceil(w/4) * h * 2`, all entry indices `< entry_count`, zero zero-dimension frames).
  - Unpaletted (`palette == 0xFFFF`) frames: `10,134 / 10,134` consume exact `byte_size` bytes across `764,582` rows (`11,947` empty rows, all with `x_start == 0`; `31,832,261` span pixels; `0 <= x_start <= x_end < w`; `0x07C0` = `5,073,299`, `0x07E0` = `0`, `0x001F` = `957,468`, `0x0000` = `1,062,266`; same 15 ID runs as documented).
  - `robinhood.bks`: `592,261,466` bytes covered end-to-end with `0` gaps, `0` overlaps, `0` tail bytes, `0` odd offsets, and `0` odd byte sizes.
  - Note: `48` paletted bank frames (`196600`..`198800+` range, all paletted) are never referenced by any `.rhs` file.

### Findings

1. **[confirmed OK]** All documented layout, size formulas, counts, color key statistics, and `notes/rawsprites.md` claims for `robinhood.dic` and `robinhood.bks` match the shipped data to the exact byte.
2. **[confirmed OK]** `tools/rhsprites_raw.py verify` independently agrees (`10,134 / 10,134` exact, `764,582` rows, `11,947` empty rows, `31,832,261` span pixels).

---

## 3. Animations (`.rhs`)

- **Check scripts:** [check_sprites.py](/home/max/Projects/RobinHood/review/scripts/check_sprites.py), [check_rhs_deep.py](/home/max/Projects/RobinHood/review/scripts/check_rhs_deep.py), [check_details.py](/home/max/Projects/RobinHood/review/scripts/check_details.py)
- **Counts verified:** **233** `.rhs` files, **1,076** objects, **149,921** groups, **948,586** frame references (`0` out-of-bounds bank frame IDs; `14,189` references to `0xFFFF` raw frames; exact byte consumption on all 233 files).

### Findings

1. **[confirmed problem] Frame `duration_ticks` is `u16`, NOT `u32` — upper 16 bits are a signed `i16` field (`-10..+15`)**
   - **Docs & Tool:** [NOTES.md:65](/home/max/Projects/RobinHood/NOTES.md#L65) and [tools/rhsprites.py:95](/home/max/Projects/RobinHood/tools/rhsprites.py#L95) declare the 14-byte frame record as `u32 bank_frame; u32 duration_ticks; u16 x; u16 y; u16 flags` (`<IIHHH`).
   - **Evidence:** Across **81** `.rhs` files and **272,080 / 948,586** frame records (`28.7%`), bytes `+6..+7` of the frame record are non-zero. Unpacking as `<IIHHH` yields bogus durations such as `131073` (`0x00020001`), `196609` (`0x00030001`), `327680` (`0x00050000`), and `4,294,836,227` (`0xFFFE0003`).
   - Unpacking bytes `+4..+7` as `<Hh` (`u16 duration, i16 param`):
     - `dur_lo` (`u16`) is always in `0..500` (47 distinct small tick counts).
     - `dur_hi` (`i16`) is always in `-10..15` (`[-10, -7, -5, -4, -3, -2, 0, 1, 2, 3, 4, 5, 6, 7, 10, 15]`, likely forward/vertical step or movement delta during walk/jump/climb animations).
     - Example in `game/DATA/Characters/Allan.rhs` group `80` (`anim=5`, offset `0x1b54`), frame 0 at `0x1b62`: bytes `8c 46 00 00 01 00 02 00 8a 00 66 00 00 00` → `bank_frame=18060`, `dur_lo=1`, `dur_hi=2`, `x=138, y=102, flags=0` (read by `rhsprites.py` as `duration=131073`).
2. **[confirmed problem] Group `unk` is NOT `frame_count - 1` (`35,904` exceptions)**
   - **Docs & Tool:** [NOTES.md:64](/home/max/Projects/RobinHood/NOTES.md#L64) states `u16 unk (= frame_count-1 so far)`; [tools/rhsprites.py:94](/home/max/Projects/RobinHood/tools/rhsprites.py#L94) states `u16 unk (usually frame_count-1)`.
   - **Evidence:** **35,904 / 149,921** groups (`24.0%`) have `unk != frame_count - 1`. It always satisfies `0 <= unk < frame_count` (`0` violations across all 149,921 groups), e.g.:
     - `Characters/Allan.rhs` group `256` at `0x7734` (`anim=36`): `frame_count = 8, unk = 1`.
     - `Characters/ACCESSORIES_Apple.rhs` group `32` (`anim=197`): `frame_count = 11, unk = 3`.
     - `Animations/Day/Cr01fx.rhs` (`Croisement01 - papillon01`) group `0`: `frame_count = 99, unk = 98` (matches), whereas `ACCESSORIES_*` and many character anims use e.g. `(6, 4)`, `(5, 3)`, `(10, 5)`, `(8, 1)` (possibly loop-start or action-trigger frame index).
3. **[confirmed problem] `anchor` is predominantly `(0, 0)`, not `(150, 150)`, and canvas exceeds `300x300`**
   - **Docs & Tool:** [NOTES.md:63,65](/home/max/Projects/RobinHood/NOTES.md#L63-L65) and [tools/rhsprites.py:96](/home/max/Projects/RobinHood/tools/rhsprites.py#L96) state `anchor usually (150,150)` and `x,y = top-left on 300×300 canvas`.
   - **Evidence:** Out of `1,076` objects, `(0, 0)` appears **635** times (`59.0%`), `(150, 150)` only **148** times (`13.8%`), and there are `126` distinct `(anchor_x, anchor_y)` pairs up to `(500, 400)`. Furthermore, **1,678** frame placements have `x + w > 300` or `y + h > 300` (e.g., `Animations/Day/Derpatch.rhs` `'Derby - Patch01'` has `419x363` at `(0, 0)`).
4. **[confirmed problem] Character `.rhs` files do not universally use 16-direction blocks or `0..N-1` `anim_id`s**
   - **Docs:** [NOTES.md:67](/home/max/Projects/RobinHood/NOTES.md#L67) states `Characters: groups come in blocks of 16 = 16 facing directions; anim_id = animation index`.
   - **Evidence:** In `DATA/Characters/`, **20** objects do not have `group_count % 16 == 0`: `Characters/ACCESSORIES_Net.rhs` (`8` groups) and `Characters/TG_MerryManStaff.rhs` (`19` objects × `3` groups). Also `Characters/ACCESSORIES_*.rhs` use sparse `anim_id` values (`95`, `190`, `195..197`) rather than sequential `0..N-1`.
5. **[possible problem] `max_w` in `.rhs` is unpadded width (`1..3` px smaller than `.dic` `w` on `353` objects)**
   - **Evidence:** `353 / 1,076` objects have `max(bank_frame.w) - max_w` equal to `1` (`103` objects), `2` (`104`), or `3` (`146`), while `max_h == max(bank_frame.h)` in all `1,076` objects. E.g., `Animations/Day/Cr01fx.rhs` obj `1` (`papillon02`) has `max_w=15` vs `dic` `w=16` (because paletted `.dic` widths are padded to multiples of 4).

---

## 4. SRES `.res` Archives & `.red` Level Briefings

- **Check script:** [check_res_red.py](/home/max/Projects/RobinHood/review/scripts/check_res_red.py) (`python3 -I review/scripts/check_res_red.py`)
- **Files checked:**
  - **4** `.res` files: `DATA/Interface/DEFAULT.RES` (`292` entries, `1,134` images, no offset table), `2047/data/Text/Level.res` (`508` entries, `160` images, `317` TEXT, `31` WAVE, offset table present), `DATA/Sounds/Exclamations/actors.res` (`34` WAVE entries, offset table present), `DATA/Text/actors.res` (SHA-256 identical to `Exclamations/actors.res`). Total `1,294` images across the 3 distinct `.res` files.
  - **57** `.red` files (`DATA/Text/RHLevel*.red`): all `57` parse with `0` trailing bytes, all referenced IDs exist in `Level.res` with matching tags (`TEXT`/`WAVE`/`PIC `) and exact string counts (`dialogs` `0..4`, `hints` `1..37`, `victory` `1..3`, `defeat` `1..3`, `objectives` `1..15`), and all `21` speaker IDs `0..20` match the corresponding `.wav` names.

### Findings

1. **[confirmed problem] `Level.res` entry `0xF443B` contains 343 UI/keybinding/menu strings, NOT a single `"Play!"` string**
   - **Docs:** [notes/ui-text-audio.md:70-71](/home/max/Projects/RobinHood/notes/ui-text-audio.md#L70-L71) says `One unreferenced TEXT 0xF443B "Play!"`, and [NOTES.md:31](/home/max/Projects/RobinHood/NOTES.md#L31) / [ui-text-audio.md:150](/home/max/Projects/RobinHood/notes/ui-text-audio.md#L150) say `Menu strings not found yet`.
   - **Evidence:** `2047/data/Text/Level.res` entry `TEXT 0xF443B` at offset `0x36aea3` actually holds **343** UTF-16LE strings (`['Play!', 'Select player', 'Show movies', ..., 'Yes', 'No', 'OK', 'Cancel', ..., 'Finish']`), including UI labels, save/load/CD prompts, character names, key names (`[179+]` `'Up Arrow', ...`), and **28 keybinding action names** at indices `[151..178]` (`'Zoom In'` through `'Quick Load'`).
2. **[confirmed problem] `CUR ` field `d` is `2` on 3 single-frame cursors (`n = 1`), contradicting `"2 on animated cursors"`**
   - **Docs:** [notes/ui-text-audio.md:53](/home/max/Projects/RobinHood/notes/ui-text-audio.md#L53) states `d is 0 or 2, 2 on animated cursors [inf: frame delay]`.
   - **Evidence:** In `DATA/Interface/DEFAULT.RES`, 3 single-frame cursors have `d = 2, n = 1`: `0x11` (offset `0x15adf`, `params=[2, 0, 0, 2]`), `0x23` (`0x1b6f3`, `params=[2, 16, 10, 2]`), and `0x24` (`0x1ba14`, `params=[2, 12, 14, 2]`). Only 2 cursors have `n > 1` (both `d = 2`); 74 have `d = 0, n = 1`.
3. **[possible problem] Minor `ui-text-audio.md` omission on `RDO ` masks**
   - [notes/ui-text-audio.md:44](/home/max/Projects/RobinHood/notes/ui-text-audio.md#L44) notes `0x7f seen: 7 images`; `DEFAULT.RES` also has `RDO  0xd3` at `0x36f12f` with `mask = 0x7e` (`6` images, bit 0 unset).
4. **[confirmed OK]** All 4 `.res` archives (including the `PICC 0x10b` 1.5× inflate quirk at `0x58fa1c` where `120x160` zlib inflates to `57,600` bytes vs `38,400` needed) and all 57 `.red` briefings parse and cross-reference cleanly.

---

## 5. Fonts (`.bfn` / `.fnt` / `.tfn`), `.fxg`, `.sfk`, Actor `.dat`, `.cfg`, and Audio

- **Check script:** [check_misc.py](/home/max/Projects/RobinHood/review/scripts/check_misc.py) (`python3 -I review/scripts/check_misc.py`)
- **Counts verified:**
  - `11` SBFONT (`10` `.bfn` + `dialog.fnt`): all parse to exact EOF, `style in {0, 2}`, `unk in {0, 15, 25}`, `glyph_count in {161, 162}`, `spacing in -4..1`, both strips `codec = 2` (bzip2), `0` out-of-bounds glyphs.
  - `16` SBTTFT (`.tfn`): all `90` bytes, `pad == 0`.
  - `2` FXBK (`.fxg`): `Sounds/Menu/menu.fxg` (`12` nodes, `4` roots) and `Sounds/Robin Hood.fxg` (`417` nodes, `158` roots); all `id < 0x10000`, `a == 0`, `0` missing `.wav` files, `0` `fx_%04d` ID mismatches.
  - `8` SFPK (`.sfk`): `5` in `DATA/` + `3` in `2047/data/`; all match exact size formula, header padding all zeros.
  - `34` NEUF (`actor*.dat`): all parse to exact EOF, slot counts `CV=28 (8), PC=32 (9), SD=78 (10), VP=14 (7)`, `0` out-of-bounds `actors.res` WAVE indices.
  - `3` `.cfg`: `keyset1.cfg` (`keyset_id=2`, 29 keys), `keyset2.cfg` (`keyset_id=3`, 29 keys), `Interface/Fonts/manager.cfg` (653-byte text).

### Findings

1. **[confirmed problem] `Musics/*.wav` vs `Sounds/*.wav` container split in `ui-text-audio.md` has 11 exceptions**
   - **Docs:** [notes/ui-text-audio.md:131](/home/max/Projects/RobinHood/notes/ui-text-audio.md#L131) and [NOTES.md:37](/home/max/Projects/RobinHood/NOTES.md#L37) state `Musics/*.wav are actually Ogg Vorbis ...; Sounds/*.wav RIFF PCM`.
   - **Evidence:**
     - In `DATA/Musics/`: `20` files have `OggS` magic, but `DATA/Musics/The_Last_Dance.wav` (`5,558` bytes) is `RIFF` PCM.
     - In `DATA/Sounds/` + `2047/data/Sounds/`: `1,891` files are `RIFF`, but **10** files in `DATA/Sounds/` have `OggS` magic (`jingle_01.wav`..`jingle_08.wav`, `snd_075.wav`, `snd_076.wav`).
2. **[confirmed problem] `rhmisc.py` SBFONT docstring falsely claims `w = sum of glyph cells`, and 3 fonts have overlapping glyph cells**
   - **Docs/Tool:** [tools/rhmisc.py:17](/home/max/Projects/RobinHood/tools/rhmisc.py#L17) says `RGB565 strip (w = sum of glyph cells)`.
   - **Evidence:** In `10 / 11` SBFONT files, `strip_w != sum(glyph.width)` (e.g., `Debrief.bfn` has `strip_w = 3520` vs `sum_w = 1419`, `max_x_end = 3511`; `Title.bfn` has `strip_w = 2144` vs `sum_w = 1997`). Additionally, 3 fonts have a 1-pixel overlap between adjacent non-space glyph cells: `ShortBriefingActive.bfn` & `ShortBriefingInactive.bfn` (`U+00D4` `[824..833)` vs `U+00D5` `[832..840)`), and `Title.bfn` (`'B'` `[358..378)` vs `'C'` `[377..393)`).
3. **[confirmed problem] `Start.sxt` is a `1024x768` bzip2 RGB565 image, not menu strings; `NOTES.md` `.sfk` and `.cfg` counts are inaccurate**
   - **Docs:** [notes/ui-text-audio.md:150-151](/home/max/Projects/RobinHood/notes/ui-text-audio.md#L150-L151) speculates menu strings may live in `2047/data/Interface/Start.sxt`. Actually `Start.sxt` begins with `00 04 00 03 02 00 00 00 68 c8 02 00 BZh...` (`1024x768, codec=2, csize=182376`, decompresses to `1,572,864` bytes).
   - [NOTES.md:34](/home/max/Projects/RobinHood/NOTES.md#L34) lists `.sfk` count as `5` (misses the `3` in `2047/`, whereas `ui-text-audio.md:18` correctly says `8`).
   - [NOTES.md:36](/home/max/Projects/RobinHood/NOTES.md#L36) lists `.cfg | 3 | decoded ... | MD5("RHKeyConfig")`, conflating the 2 binary keysets (`keyset1.cfg`, `keyset2.cfg`) with the 3rd `.cfg` file `DATA/Interface/Fonts/manager.cfg` (plain text).
4. **[possible problem] Case mismatch in `manager.cfg` (`Dialog.fnt` vs `dialog.fnt` on disk)**
   - `DATA/Interface/Fonts/manager.cfg` references `Dialog.fnt` twice (`Loading` and `Dialogue`), while the file on disk is lowercase `dialog.fnt` — any Linux engine loader must match filenames case-insensitively.
   - *(Note on keyset action order: `keyset1.cfg`/`keyset2.cfg` indices `0..27` align directly with the 28 strings `[151..178]` `'Zoom In'`..`'Quick Load'` in `Level.res` `TEXT 0xF443B`, with slot `26` = `F1` (`Quick Savegame`), slot `27` = `F5` (`Quick Load`), and slot `28` also `F5` (`63`).)*

---

## 6. Tool Code Review (`tools/`)

- **[confirmed problem] `tools/rhimg.py`**:
  - Line [21](/home/max/Projects/RobinHood/tools/rhimg.py#L21): hardcodes `BZh` check, crashing on `Day/sherwood.min` and `Fog/sherwood.min` (`type=1` zlib).
  - Lines [26-27](/home/max/Projects/RobinHood/tools/rhimg.py#L26-L27): prints a warning to `stderr` instead of raising if `1..11` trailing bytes remain (`off + 12 <= len(data)`).
  - Line [31](/home/max/Projects/RobinHood/tools/rhimg.py#L31): `raw[: w * h * 2]` silently truncates oversized input (note `rhres.py` imports `rgb565_to_rgb888`).
  - Line [57](/home/max/Projects/RobinHood/tools/rhimg.py#L57): silently skips unsupported images and exits `0`.
- **[confirmed problem] `tools/rhsprites.py`**:
  - Line [58](/home/max/Projects/RobinHood/tools/rhsprites.py#L58): `open(data_dir / "robinhood.bks", "rb")` leaks the file descriptor.
  - Lines [63, 68](/home/max/Projects/RobinHood/tools/rhsprites.py#L63): unpacks `size` (`byte_size`) and never validates `size == stride * h * 2`.
  - Line [111](/home/max/Projects/RobinHood/tools/rhsprites.py#L111): unpacks frame `duration` as `u32` instead of `(u16 duration, i16 param)`.
  - Lines [126-127](/home/max/Projects/RobinHood/tools/rhsprites.py#L126-L127): `contact_sheet` silently skips unpaletted (`0xFFFF`) frames instead of using `rhsprites_raw.decode_raw`.
  - Line [19](/home/max/Projects/RobinHood/tools/rhsprites.py#L19): stale docstring says unpaletted frames are `"not decoded yet"`.
- **[possible problem] `tools/rhsprites_raw.py`**:
  - Line [63](/home/max/Projects/RobinHood/tools/rhsprites_raw.py#L63): accepts any `x0` when `x1 == 0xFFFF` instead of asserting `x0 == 0` (safe on shipped data, since all `11,947` empty rows have `x0 == 0`, but hides invalid data that `FUN_005e3730` would mis-render).
- **[possible problem] `tools/rhres.py`**:
  - Lines [45, 181-183](/home/max/Projects/RobinHood/tools/rhres.py#L181-L183): `for bit in range(MASK_SLOTS[tag])` silently drops bits `>= 4` (`BTTN`) or `>= 6` (`SLID`/`NPTF`) without error if encountered, which would desync subsequent reads.
  - Lines [280, 284](/home/max/Projects/RobinHood/tools/rhres.py#L280): `zip(...)` without length assertion (safe on all 57 shipped `.red` files).
- **[possible problem] `tools/rhmisc.py`**:
  - Lines [100-116](/home/max/Projects/RobinHood/tools/rhmisc.py#L100-L116), [243-266](/home/max/Projects/RobinHood/tools/rhmisc.py#L243-L266): `BitmapFont`, `parse_sfk`, and `parse_actor_dat` do not validate header version fields (`SBFONT` v2, `SFPK` v1 / `spp != 0`, `NEUF` v1).
  - Line [137-138](/home/max/Projects/RobinHood/tools/rhmisc.py#L137-L138): silently replaces missing glyphs with `'?'`.
