# UI, text and audio support formats (workstream D)

Tools: `tools/rhres.py` (SRES `.res`, `.red`, text) and `tools/rhmisc.py` (fonts, `.fxg`, `.sfk`,
actor `.dat`, keyset `.cfg`). Samples in `extracted/ui/`.

Confidence tags: **[obs]** seen in Game.exe code, **[data]** every shipped file parses to the exact
byte with this layout, **[inf]** meaning inferred from values, **[unk]** unknown.

## Status

| Format | Files | Status | Verification |
|---|---|---|---|
| SRES `.res` | DEFAULT.RES, Level.res, actors.res (x2, identical) | **decoded** | all 3 parse exactly (292/508/34 entries), all 1,294 images decode |
| `.red` | 57 | **decoded** | all 57 parse exactly; every count matches the referenced TEXT/WAVE string count |
| `.bfn` / `dialog.fnt` | 10 + 1 | **decoded** (2 header fields unknown) | all parse exactly; sheet renders correctly |
| `.tfn` | 16 | **decoded** | all 90 bytes |
| `.fxg` | 2 | **decoded** (group semantics partial) | exact parse; node count matches header |
| `.sfk` | 8 | **decoded** (Sound Forge peak file, not used by game) | exact size formula on all 8 |
| actor `.dat` | 34 | **decoded** | exact parse; all indices in range |
| keyset `.cfg` | 2 | **decoded** (action names unknown) | MD5 header matches |

## SRES resource archive (`.res`)
Loader `FUN_005fd5c0` (magic `0x53455253`, version `0x100`, errors from `P:\Robin Hood\SBLibNG\SBResource...`),
entry loop `FUN_005fd710` [obs]:

```
char magic[4] = "SRES"; u32 version = 0x100; u32 count
count x { char tag[4]; u32 id; body }
[optional] (count+1) x u32 : file offsets of each entry, last = offset of the table itself
```
The trailing offset table is present in Level.res and actors.res, absent in DEFAULT.RES [data]; the
loader does not read it (it iterates `count` entries) [obs]; probably used by a tool / random access [inf].

Bodies (every one starts with `u32 flags`) [obs]:

| Tag | Reader | Body after `flags` | Count (DEFAULT / Level / actors) |
|---|---|---|---|
| `PIC ` | FUN_005fdcc0 | image | 77 / 160 / 0 |
| `PICC` | FUN_005fe000 | u32 n; n x image (animation / image list) | 52 / 0 / 0 |
| `CUR ` | FUN_005fef60 | u16 a, hot_x, hot_y, d; u32 n; n x image | 79 |
| `BTTN` | FUN_005ff730 | u32 mask; one image per set bit, 4 slots | 54 |
| `SLID` | FUN_005ff3a0 | u32 mask; 6 slots | 1 |
| `NPTF` | FUN_005fd8e0 | u32 mask; 6 slots | 1 |
| `RDO ` | FUN_005ffac0 | u32 mask (0x7f seen: 7 images) — slot limit not checked | 26 |
| `TOGL` | FUN_005ffe50 | masked, assumed same (none shipped) | 0 |
| `TEXT` | FUN_005fe380 | u16 n; n x {u16 len; len x UTF-16LE} | 2 / 317 / 0 |
| `WAVE` | FUN_005fe970 | u16 n; n x {u16 len; len x char} (ANSI paths) | 0 / 31 / 34 |

- `flags` bit0: if set the surface is not created at load time (`(flags&1)==0 || reload`) [obs]; meaning
  "lazy/deferred" [inf]. bit1 (BTTN/SLID/NPTF): surface kind 2 instead of 1 passed to FUN_005e4ed0 [obs].
- Strings are clamped to 0x1000 chars by the readers [obs].
- `CUR ` fields: a is always 2; b,c converted to float [obs], values fit a hotspot (e.g. 12,11 on a 32x25
  cursor) [inf]; d is 0 or 2, 2 on animated cursors [inf: frame delay].
- BTTN mask: 0x0F/0x0E/0x01 seen; slot meaning (normal/hover/pressed/disabled?) [unk].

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
- **Level.res** (`Data\Text\Level.res`; in this GOG install it exists only as `game/2047/data/Text/Level.res`,
  presumably an overlay dir [inf]): ids 1,000,000+ (0xF4240+): level titles/briefings/hints/objectives/
  victory/defeat texts, dialogue text, briefing portraits (158x154, 120x160) and WAVE dialogue lists
  (`Dialogues\DLG_HB_D00_S00_Robin.wav`). English only; no other languages shipped. One unreferenced
  TEXT 0xF443B "Play!".
- **actors.res** (ids 2,000,000+, `Data\Sounds\Exclamations\actors.res`; identical copy in Data\Text): 34
  WAVE lists of exclamation wavs per actor voice (`Expressions\X_PC_RH_E00_V00.wav`).

Dumps: `extracted/ui/text_Level_en.txt`, `text_DEFAULT.txt`, `waves_actors.txt`, `levels_red.txt`.

## HUD action slots (item buttons above the portrait)

- **Layout**: the selected hero's action items are drawn **above his portrait**: tutorial `H01` hint [22]
  "To use Robin's bow, click on the arrow drawn above his picture" [data]; [14] / [15] "select this icon"
  for the knock-out and the purse. Exact offsets not found in `Game.exe` [unk]; the engine centres one
  40x50 button per non-empty slot on the portrait card, overlapping its top by 4 px [inf].
- **Arming** [bin]: HUD event 0x15 (`FUN_005460c0`, posted with the slot index by the keyset handler at
  0x518329.. for slots 0/1/2) only acts with **exactly one** PC selected (`+0x4a00 == 1`); it reads the
  item at profile `+0x48 + slot*4`, checks the slot enable flag (`FUN_005d9a20`: PC `+0x348/+0x430/+0x518`),
  and posts event 0x16, which stores the item in mode `+0xa2`; event 0x17 with the same item clears it.
  The engine keeps its G/H/J rule (first selected hero with that slot) for both keys and buttons.
- **Tooltips** [bin]: `FUN_00492d30` maps item → `TEXT 0xF443B` index: 1 → 304 "Use bow", 2/3 → 309
  "Knock out an enemy", 4 → 305 purse, 5 → 308 catapult, 6/7 → 314 shield, 8 → 310 strangle, 10 → 317
  leg-up, 11 → 307 apple, 12 → 313 beer, 13/14 → 312 leg of lamb, 15 → 316 spy, 16 → 311 "Heal a character",
  17 → 306 net, 18 → 318 beggar, 19 → 315 wasps' nest, 20 → 319 whistle.
- **Counts**: `TEXT 0xF443B` [89..97] name the counted items (arrows, apples, wasps' nests, legs of meat,
  medicinal herbs, stones, ale, nets, purses) [data]; the engine shows the slot ammunition (`Hero::ammo`)
  on those items [inf: on-button display].
- **Icons**: `PICC 0xf3` (11 frames 40x50, green plate, pale-yellow border at x 3..36, y 7..42) is the
  action-icon strip of the mission "Required action" screen (`FUN_005db920`); `FUN_005dcb10` picks the
  frame: item 1 → 1 (arrow + dagger), 2/3 → 7 (fist), 9 → 5, 13/14 → 9 (meat), skill 0x15 → 3 (climb),
  0x16 → 4 (jump), 0x17 → 10, 0x19/0x1a → 2 (hand), 0x1b → 8 (rope), 0x1c → 6 (keys), else 0 ("?") [bin].
  `PIC 0x11c..0x127` (30x38, item over a green pointer: arrow, purse, stone, apple, wasps' nest, leg of meat,
  herb, net, ...) are registered as world overlays 0x1a..0x25 (0x5c2abd), i.e. markers over items lying in
  the level [bin], not HUD art. The in-game slot art itself was not located [unk]; the engine uses the
  `PICC 0xf3` frame, else the "?" plate with the item's 0x11c.. marker (pointer cropped) [inf].
- **Engine**: `Hud::sync_action_slots` / `HudActionSlot`, button → `UiAction::ArmActionSlot(slot)` →
  `Session::arm_slot` (shared with G/H/J); armed slot drawn pressed (sunk 1 px, darkened, gold outline).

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
Open: which hint/objective is shown when (likely script-driven by index).

## Fonts (Data/Interface/Fonts)
`manager.cfg` (text, loaded by FUN_005016f0 from `data\interface\fonts\` [obs]) maps UI roles to a bitmap font
and optional TTF descriptor: `Role : file.bfn, file.tfn`. Game.exe also references `MINGLIU.TTF`, `KAIU.TTF`,
`MSMINCHO.TTF`, `MSGOTHIC.TTF`, `MERLINN.TTF`, `CloisterBlackEU.ttf`, ... (Asian/localised builds) [obs].
`.tfn` + `simsun.ttc` are the TrueType path (GDI CreateFont) [inf].

**SBFONT (`.bfn`, `dialog.fnt`)** [data]; loader not located (SBLibNG\SBFont.cpp, glyph lookup FUN_0061ebd0
warns "Character 0x%02x is missing") [obs]:
```
0x00 "SBFONT" 00 02 00 00      magic + version 2
0x0a char name[36]             "Lydian" / "Scroll" / "Title" / "ShortBriefing"
0x2e u32 style (0|2) [unk]  0x32 u32 height  0x36 u32 unk (0/15/25)  0x3a u32 baseline [inf]
0x3e u32 glyph_count (161/162)  0x42 i32 spacing (-4..1) [inf]
0x46 glyph_count x { u16 unicode; u32 x; u32 width; i32 pre; i32 post }
image: colour strip (RGB565, bzip2)   image: alpha strip (RGB565 grey, alpha = (v & 31)/31)
```
Glyph set: ASCII 0x20-0x7E + Latin-1 accents + Œœ…€. Advance = pre + width + post + spacing [inf, renders
correctly]. In several fonts `' '` has the same x as `'!'` (no blank cell): spaces must not be drawn.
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
param 0/3/5/7 [unk: random vs sequence, weight/loop]. The loader then registers several hard-coded
families of names (tables at 0x6b8100 (10 entries) and 0x6b8128 (12 entries)) [obs, not decoded].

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
(0x3a bytes) [obs] as DirectInput DIK scan codes [inf]. keyset1 = arrows/QWERTY-oriented, keyset2 = numpad.
Order of the 29 actions [unk]; slots 0/1 = NUM+/NUM- (zoom?), 2-5 = arrow keys (scroll), 26 F1, 27/28 F5.

## Open questions
- RDO/TOGL slot limits; BTTN slot meanings; CUR field a/d.
- SBFONT fields 0x2e/0x36/0x3a exact meaning (font loader not located).
- FXBK group type 0 vs 1 and `param`; field `a`.
- Keyset action order (find the code that consumes RHKeyConfig+0 keys).
- `.red` loader address; where the in-game menu strings come from (not in any .res; maybe Game.exe or
  `2047/data/Interface/Start.sxt`).
- `Data/Configuration/profile.cpf` (30 KB) not examined.
