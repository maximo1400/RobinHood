# UI, text and audio support formats

Tools: `tools/rhres.py` (SRES `.res`, `.red`, text) and `tools/rhmisc.py` (fonts, `.fxg`, `.sfk`,
actor `.dat`, keyset `.cfg`). Samples in `extracted/ui/`.

**[bin]** and **[obs]** mark Game.exe evidence, **[data]** shipped files and **[eng]** engine choices.

[data] Four SRES archives (two identical actors.res), 57 .red, 10 .bfn plus dialog.fnt, 16 .tfn (90 bytes each), two .fxg, eight .sfk, 34 actor .dat and two keysets.

## SRES resource archive (`.res`)
Loader `FUN_005fd5c0` (magic `0x53455253`, version `0x100`, errors from `P:\Robin Hood\SBLibNG\SBResource...`),
entry loop `FUN_005fd710` [obs]:

```
char magic[4] = "SRES"; u32 version = 0x100; u32 count
count x { char tag[4]; u32 id; body }
[optional] (count+1) x u32 : file offsets of each entry, last = offset of the table itself
```
The trailing table is present in Level.res and actors.res and absent in DEFAULT.RES [data].
All three archives (`Default.res` `0x40ab1c`, `Level.res` `0x40ac25`, `actors.res` `0x40ad2e`) load
through `FUN_005fd5c0` → `FUN_005fd710`: `0x5fd726` reads `count` and the loop exits immediately
after entry `count` (`0x5fd88a..0x5fd8a8`) without reading past it, and every `SBFile::Seek`
(`0x5f5370`) in `SBResourceManager` (`0x5fd000..0x602000`) either seeks (`SEEK_SET`) to an
in-memory `+0x54` tree offset recorded by `SBFile::Tell` (`0x5f5440`) on initial load (`0x5fda12`,
`0x5fddf3`, `0x5fe132`, `0x5ff4d2`, `0x5ff862`, `0x5ffbf2`, `0x5fff82`) or skips clamped string
tails (`SEEK_CUR`, `0x5fe572`, `0x5feb6c`). Nothing in `Game.exe` or any other shipped binary
reads the trailing table [bin] (any unshipped authoring tool that wrote it is not present).
Game.exe's deferred reads use a separate in-memory index (below).

Bodies (every one starts with `u32 flags`) [obs]:

| Tag | Reader | Body after `flags` | Count (DEFAULT / Level / actors) |
|---|---|---|---|
| `PIC ` | FUN_005fdcc0 | image | 77 / 160 / 0 |
| `PICC` | FUN_005fe000 | u32 n; n x image (animation / image list) | 52 / 0 / 0 |
| `CUR ` | FUN_005fef60 | u16 a, hot_x, hot_y, d; u32 n; n x image | 79 |
| `BTTN` | FUN_005ff730 | u32 mask; one image per set bit, 4 slots | 54 |
| `SLID` | FUN_005ff3a0 | u32 mask; 6 slots | 1 |
| `NPTF` | FUN_005fd8e0 | u32 mask; 6 slots | 1 |
| `RDO ` | FUN_005ffac0 | u32 mask; 7 slots (`0x5ffccd`) [bin] | 26 |
| `TOGL` | FUN_005ffe50 | u32 mask; 5 slots (`0x60004c`) [bin]; none shipped | 0 |
| `TEXT` | FUN_005fe380 | u16 n; n x {u16 len; len x UTF-16LE} | 2 / 317 / 0 |
| `WAVE` | FUN_005fe970 | u16 n; n x {u16 len; len x char} (ANSI paths) | 0 / 31 / 34 |

- `flags` bit 0 defers surface creation [bin]. For PIC, `0x5fde35..0x5fde63` reads the image but
  skips the surface for a flagged initial load. A cache miss (e.g. `0x600968`) calls `0x600db0`,
  looks up the id in the resource manager's `+0x54` tree and re-enters the reader with the id
  (`0x600e4d` for PIC, `0x600e5f` for CUR). Bit 1 (BTTN/SLID/NPTF) selects surface kind 2
  instead of 1 in `FUN_005e4ed0` [obs].
- Strings are clamped to 0x1000 chars by the readers [obs].
- `CUR ` [bin]: `0x5ff0bd..0x5ff125` reads a, x, y and d. The draw mode uses the low nibble
  of a (`0x5f1ffb..0x5f200d`, always 2 in DEFAULT.RES). The two floats are the hotspot.
  `0x5f1522..0x5f1543` copies them to `0x6c1298` and `0x5f1e27..0x5f1e32` subtracts them from the
  pointer (`0x5fc200`). Changing id resets frame and timestamp (`0x5f14ec..0x5f151d`).
  `0x5f4790..0x5f47fc` reads d via `0x600390` and advances one frame only when
  `GetTickCount() − last > 25 * d`, resetting last to now and wrapping at the frame count.
  Thus d = 2 means strictly more than 50 ms. The engine uses a monotonic clock in `UiTextures`.
- BTTN masks 0x0F/0x0E/0x01 [data]. `0x516330` and table `0x516378` select 0 disabled, 1 normal,
  2 hover, 3 pressed [bin].

**Image** (`FUN_00611710`) [obs]: `u16 w, u16 h, u32 codec, u32 size, data`; codec 0 = raw, 1 = zlib
(FUN_006277e0), 2 = bzip2 (FUN_006273d0). Output w*h RGB565; transparent key **0x07C0** (same as the sprite
bank) [data]. Same header as `.map/.min/.pak` images. DEFAULT.RES uses raw+zlib, Level.res bzip2.
Quirk: 5 frames of PICC 0x10b inflate to 1.5x w*h*2; the engine passes destLen = w*h*2 so only the first
w*h*2 bytes count (rendering confirms) [obs+data].

Contents:
- **DEFAULT.RES** (ids 0x1..0x135): all UI art: menu backgrounds (1024x768, 1024x512, 640x480), buttons, radio
  buttons, cursors (79), the scroll texture 400x7659, CD image, etc. Two TEXT entries: 0x25 = 34 engine
  strings ("Mission Failed", "Loading map", ... "Please insert CD", "Yes", "No") and 0xa3 = the French
  intro/back-story text (leftover; English UI text is not here).
- **Level.res** [bin]: `0x40abd6..0x40ac25` requests `Data\Text\Level.res`. The launcher includes
  `2047` in its language folders (`0x409112`, string `0x6a6da4`) and registers a search prefix
  via `0x4094ac` → `0x5f56b0`. SRES opens in mode 1 (`0x5fd608`), trying the direct path
  first (`0x5f510d..0x5f5135`), then each prefix + backslash + path (`0x5f58d8..0x5f5a4a`).
  This install has only `2047/data/Text/Level.res` [data]. The language folder [bin]: the launcher reads the
  registry value `HKLM\Software\Spellbound Software\Robin Hood 1.0\Language` (`0x4091a5..0x4092ef`) and uses that
  folder if it exists; else it tries the folders `1031 2047 1036 1040 2070 3082 1049 1041 1029 1045 1046 1028 1042 2052
  1054` in that order (`0x40910a`, strings `0x6a6d34..0x6a6dac`, `0000` ends the table) and takes the first that is
  there. Windows LANGIDs in decimal, with `2047` for English. Engine: `GameData::lang` / `find_lang`, `$RH_LANG` in
  place of the registry value. Only the English edition was tried; Asian editions may also need their TTF fonts. IDs 1,000,000+ (0xF4240+): level titles/briefings/hints/objectives/
  victory/defeat texts, dialogue text, briefing portraits (158x154, 120x160) and WAVE dialogue lists
  (`Dialogues\DLG_HB_D00_S00_Robin.wav`). `TEXT 0xF443B` holds the English menu strings
  and tooltips (e.g. `0x492d30`).
- **actors.res** (ids 2,000,000+, `Data\Sounds\Exclamations\actors.res`; identical copy in Data\Text): 34
  WAVE lists of exclamation wavs per actor voice (`Expressions\X_PC_RH_E00_V00.wav`).

Dumps: `extracted/ui/text_Level_en.txt`, `text_DEFAULT.txt`, `waves_actors.txt`, `levels_red.txt`.

## HUD action slots (see [HUD](hud-menus.md), Hero slot strip)

- **Layout** [bin]: despite H01 hint [22] saying “above”, `0x5d6940` places the 112×50 card at
  H − 111 and the 35 px slot strip immediately below at H − 61. The widths are 40/32/40 or
  56/56 (`0x5d6ab9..0x5d6ce3`). The engine centres the group horizontally [eng].
- **Arming** [bin]: HUD event 0x15 (`FUN_005460c0`, posted with the slot index by the keyset handler at
  0x518329.. for slots 0/1/2) only acts with **exactly one** PC selected (`+0x4a00 == 1`); it reads the
  item at profile `+0x48 + slot*4`, checks the slot enable flag (`FUN_005d9a20`: PC `+0x348/+0x430/+0x518`),
  and posts event 0x16, which stores the item in mode `+0xa2`; event 0x17 with the same item clears it.
  The engine's G/H/J keys use the first selected hero with that slot [eng]. A portrait button
  targets its own hero (`UiAction::ArmHeroSlot`).
- **Tooltips** [bin]: `FUN_00492d30` maps item → `TEXT 0xF443B` index: 1 → 304 "Use bow", 2/3 → 309
  "Knock out an enemy", 4 → 305 purse, 5 → 308 catapult, 6/7 → 314 shield, 8 → 310 strangle, 10 → 317
  leg-up, 11 → 307 apple, 12 → 313 beer, 13/14 → 312 leg of lamb, 15 → 316 spy, 16 → 311 "Heal a character",
  17 → 306 net, 18 → 318 beggar, 19 → 315 wasps' nest, 20 → 319 whistle.
- **Counts** [bin]: the item lookup at `0x55c220` (table `0x55c2a8`) covers items 1, 4, 5, 11–14,
  16, 17 and 19. `0x5d85e5..0x5d8cf7` prints the remaining amount alone in the row below the
  slot, skipping `0xffff`. The tooltip also shows the maximum [eng].
- **Icons**: `PICC 0xf3` (11 frames 40x50, green plate, pale-yellow border at x 3..36, y 7..42) is the
  action-icon strip of the mission "Required action" screen (`FUN_005db920`); `FUN_005dcb10` picks the
  frame: item 1 → 1 (arrow + dagger), 2/3 → 7 (fist), 9 → 5, 13/14 → 9 (meat), skill 0x15 → 3 (climb),
  0x16 → 4 (jump), 0x17 → 10, 0x19/0x1a → 2 (hand), 0x1b → 8 (rope), 0x1c → 6 (keys), else 0 ("?") [bin].
  `PIC 0x11c..0x127` (30x38, item over a green pointer) show over a hero in a Sherwood workplace what he makes
  → [rendering](rendering.md), marks of `RHtitbit.cpp` [bin]. The actual HUD buttons are per-character RDOs picked by slot (`0x492f50`),
  with frames 0–4 selected by `0x5da970` [bin].

## `.red` level briefing records (Data/Text/RHLevelXX.red) [data]
All u32. IDs refer to Level.res. No loader located yet (string "RHLevel" at 0x6beeb0 is a candidate class name).
```
title_text      TEXT[3]: name, subtitle, briefing
picture         PIC
n_dialogs (0..4) x { text_id TEXT[n]; wave_id WAVE[n]; u32 n; n x u32 speaker }
n_hints; hints_text TEXT[n]; n x hint_picture PIC
n; victory_text TEXT[n]        (n = 1..3)
n; defeat_text TEXT[n]
n; objectives_text TEXT[n]     (n = 1..15)
```
Speaker codes (from wav names) [data]: 0 Robin, 1 Godwin, 2 Guisbourne, 3 Scarlet, 4 Knight, 5 LittleJohn,
6 Marian, 7 Prince, 8 Longchamps, 9 Sheriff, 10 Scathlock, 11 Ranulph, 12 Allan, 13 Stutely, 14 Tuck,
15 Richard, 16 PoorMan, 17 PoorWoman, 18 Child, 19 Officer, 20 Crossbowman.
The scripts choose which popup, hint and objective is shown, by index (`AddObjective` #26, `CompleteObjective` #27, `RecordDisplayPopup`) **[bin]**.

## Fonts (Data/Interface/Fonts)
`manager.cfg` (text, loaded by FUN_005016f0 from `data\interface\fonts\` [obs]) maps UI roles to a bitmap font
and optional TTF descriptor: `Role : file.bfn, file.tfn`. Game.exe also references `MINGLIU.TTF`, `KAIU.TTF`,
`MSMINCHO.TTF`, `MSGOTHIC.TTF`, `MERLINN.TTF`, `CloisterBlackEU.ttf`, ... (Asian/localised builds) [obs].
The TrueType path [bin] constructs the descriptor at `0x502468`. `0x616930` reads the common
header then 36 bytes (face and colour). `0x616790..0x6167d6` passes the face, size and style
(bit 0 sets weight 700 instead of 400, bit 1 italic) to GDI `CreateFontA`. SimSun is a face
in the descriptors [data]. The explicit `AddFontResourceA` list (`0x50189b..0x501c82`) does
not name the shipped `simsun.ttc`. The Rust engine parses these descriptors and draws bitmap fonts [eng].

**SBFONT (`.bfn`, `dialog.fnt`)** [bin]: vtable `0x67a96c`, magic `0x617040`, loader `0x6170d0`.
`0x61eb00` reads the six-byte signature, version and 44 common bytes, then `0x6170f3..0x617126`
reads the three words at 0x36..0x3e and v2 spacing. `0x617154..0x61716f` reads each glyph.
```
0x00 "SBFONT" 00 02 00 00      magic + version 2
0x0a char name[36]             "Lydian" / "Scroll" / "Title" / "ShortBriefing"
0x2e u32 style (0|2), read back (`0x61e970`) for TrueType fonts only [bin]  0x32 u32 height  0x36 u32 (0/15/25) read (`0x6170f3`), never used [bin]
0x3a u32 vertical centring height [bin: 0x616f40]
0x3e u32 glyph_count (161/162)  0x42 i32 spacing (-4..1) [bin: 0x617080]
0x46 glyph_count x { u16 unicode; u32 x; u32 width; i32 pre; i32 post }
image: colour strip (RGB565, bzip2)   image: alpha strip (RGB565 grey, alpha = (v & 31)/31)
```
Glyph set: ASCII 0x20-0x7E + Latin-1 accents + Œœ…€. Advance = pre + width + post + spacing
[bin]: `0x617090` supplies the metrics, `0x61e9d0..0x61ea3e` measures the run, `0x61ea50` adds
back the outer bearings. Vertical centring (flag 0x10, `0x614669..0x614738`) adds half the
difference between box height and the 0x3a metric only if the box exceeds the strip height.
In several fonts the space shares x with `!` and advances without drawing ink.
Colours are baked in (e.g. orange digits in InfoScroll). Sheet: `extracted/ui/font_sheet.png`.

**SBTTFT (`.tfn`, 90 bytes)** [data]: `"SBTTFT" 00 01 00 00; name[36]; u32 bold; u32 size; face[32]; u8 r,g,b,0`.
Faces: SimSun, Arial.

## Audio metadata
**FXBK `.fxg`** (`\robin hood.fxg`, `\menu\menu.fxg`), loader FUN_005ab960 in RHsoundcache.cpp [obs]:
```
"FXBK"; u32 16 (ignored); u32 1 (ignored); u32 node_count
node: u32 type; u32 id (<0x10000, error "Found an invalid FX ID"); u16 a
  type 0/1: u16 param; u32 child_count   (next child_count nodes are children)  -> FUN_005ab840
  type 2  : u16 len; char name[len]      (".wav" appended if no extension)
```
Sample ids equal their fx_%04d names [data]. Groups: type 0 (menu.fxg, 24 in Robin Hood.fxg) and type 1 (26),
type 0 is **indexed**: the caller picks the child (ground material in `Robin Hood.fxg`, widget event in
`menu.fxg`), and its `param` is not stored. Type 1 is **random** over `child_count + param` slots, silent
when the slot has no child (`FUN_005ae380`, loader `0x5ab840`) [bin]; see [audio](audio.md). Field `a` is
read and discarded [bin]. The loader then registers several hard-coded
families of names: weapon-pair clashes (`0x6b8100`, 10) and weapon-on-armour hits (`0x6b8128`, 12), see
[audio](audio.md) [obs].

**SFPK `.sfk`** [data]: Sony Sound Forge peak file left next to some wavs; not referenced by Game.exe
(no "SFPK" constant) [obs]. `"SFPK"; u32 1; u32 64 (header); u32 unk; u32 bits; u32 channels;
u32 samples_per_peak; u32 total_samples; ...pad to 64; ceil(total/spp) x channels x (i16,i16)`.
Note: `Musics/*.wav` are actually **Ogg Vorbis** (44.1 kHz stereo) despite the extension; `Sounds/*.wav` RIFF PCM.

**NEUF actor `.dat`** (`actor%s.dat` at 0x6b8314 [obs]) [data]:
`"NEUF"; u32 1; u32 res_id (WAVE in actors.res); u32 n_slots; n_slots x {u32 c; c x u32 index}`.
Slot i = exclamation `E{i}`; indices pick variants `V00..`. Slot counts: PC (player chars) 32, SD (soldiers) 78,
CV (civilians) 28, VP (VIPs) 14.

## Keysets (`Data/Configuration/keyset{1,2}.cfg`)
RHkeyconfig.cpp, FUN_0051ece0 (open) / FUN_0051ec40 (serialize) [obs]:
`u8 hash[16] = MD5("RHKeyConfig")` (class tag written/checked by FUN_005e1b70 — probably the same scheme
for other serialized classes) [obs+data]; `u16 keyset_id` (stored as index+2) [obs]; `u16 keys[29]`
(0x3a bytes) [obs] as DirectInput DIK scan codes [bin]. `0x5f9c45` creates DirectInput,
`0x5fa299` selects GUID_SysKeyboard and `0x5fa313` sets the 256-byte keyboard format
(`0x67c5c0`). `0x60e2a0` processes the 256 keys and `0x60e240` indexes the state by scan code.
`0x51ebc0` searches the first 28 bindings. Keyset 1 uses arrows/QWERTY, keyset 2 the numpad.
See [key bindings](keys.md) for slot order and controls.

## Settled
- All cursors have draw mode 2 [data]; the other modes are never drawn.
- Key order: [keys](keys.md). `.red` files: [text-ui](text-ui.md). `profile.cpf`: [levels](levels.md).
