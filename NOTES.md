# Robin Hood: The Legend of Sherwood — reverse-engineering notes

Goal: open-source engine reimplementation (original game data required, not redistributed).

Source: GOG installer 1.1 (v3, build 80557), extracted with `innoextract --gog --language en-US -d game`.
Main binary: `game/Game.exe` — PE32 i386, MSVC, image base 0x400000, SHA-256
`b0963242470d96cdd8021e2cb81ccbc5e26b4fb2cb122febdec50ad30774f08e`. ~18.9k functions (Ghidra 12.2).
RTTI mostly stripped (only std:: classes, `CSVFileError`, `CResDataBase::SSerializeError`).

## Platform layer (Game.exe imports) → port mapping
| Original | Use | Port candidate |
|---|---|---|
| DDRAW (DirectDrawCreate) | 2D, 16-bit software rendering | SDL2/SDL3 texture blit |
| DINPUT (DirectInputCreateEx) | mouse/keyboard | SDL events |
| fmod.dll (FMOD 3.x FSOUND_*, 3D sound, streams) | sfx + music | miniaudio / SDL_mixer |
| binkw32 | cutscenes | FFmpeg (has Bink decoder) |
| GDI (CreateFontA, TextOutW, AddFontResourceA) | text via TTF (`.tfn` refs) | SDL_ttf / FreeType |
| AVIFIL32 | likely video capture/screenshots | not needed |
| ADVAPI32 Reg* | settings | config file |
| `ddraw.dll` in game dir | GOG compatibility wrapper, not original | ignore |

## Data formats (status)
| Ext | Count | Status | Notes |
|---|---|---|---|
| `.map` `.min` `.pak` | 20/28/2 | **decoded** (`tools/rhimg.py`) | Repeated: `u16 w, u16 h, u32 codec (2 = bzip2, 1 = zlib), u32 csize`, stream of w*h RGB565. zlib only in `{Day,Fog}/sherwood.min`. Second .pak: `2047/data/Interface/Slideshow_in.pak`; `Start.sxt` is the same format. `.map` = level backdrop (Nottingham 2304×3520), `.min` = minimap, `.pak` = multiple images |
| `.scb` | 39 | **decoded** (`tools/rhscript.py`) | Script VM bytecode: classes per level object, 9-byte quads, 48 opcodes. 265 natives all named + typed in `tools/rhscript.py` (94 names from error strings, 171 inferred; 20 purposes unknown). Timed behavior = `BeginSequence` + `Record*` natives played back by the engine. 39/39 parse exactly. → `notes/scripts.md` |
| `.rhm` | 39 | **decoded** (`tools/rhlevel.py`, `actors` cmd) | Mission (`DUTY`): all chunks byte-exact (48/48 level files, 507 chunks). Actors via BOYZ: SCOT heroes, TOTO extra PCs, OILE civilians, BORG soldiers (patrol RAIL, squads), BOOM targets/props; type → `Configuration/profile.cpf` character table. Also SKRO scrolls, TING carts, BUSH hiding spots, NLIP archery. → `notes/levels.md` |
| `.rhp` | 9 | **decoded** (`tools/rhlevel.py`) | Level (`MEUH`): walk areas + pathfinding graph, sight obstacles, buildings/doors, placed sprites, sounds, shadows. Coords = backdrop pixels. 9/9 exact. → `notes/levels.md` |
| `robinhood.dic` + `.bks` | 1+1 | **decoded** (`tools/rhsprites.py` + `rhsprites_raw.py`) | 404,855 frames: 394,721 paletted (4-px entries) + 10,134 raw row-span RGB565, all byte-exact. → "Sprite bank" below, `notes/rawsprites.md` |
| `.rhs` | 233 | **decoded** (`tools/rhsprites.py rhs/sheet`) | Animation sets over the sprite bank; 1,076 objects. See "Animations" below |
| `.RES` | 3(+1) | **decoded** (`tools/rhres.py`) | `SRES`: 10 entry types (PIC, PICC, CUR, BTTN, SLID, NPTF, RDO, TOGL, TEXT, WAVE); 1,294 images. English text in `2047/data/Text/Level.res`. Menu strings not found yet. → `notes/ui-text-audio.md` |
| `.red` | 57 | **decoded** (`tools/rhres.py red`) | Level briefings: IDs into Level.res text (title, dialogue + speakers, hints, objectives) |
| `.bfn` / `.tfn` | 10/16 | **decoded** (`tools/rhmisc.py`) | Bitmap font (18-byte glyph table + color/alpha strips) / TTF descriptor (face, size, bold, color) |
| `.sfk` | 8 | n/a | Sony Sound Forge peak files left over from authoring; not used by the game |
| `.fxg` | 2 | **decoded** (`tools/rhmisc.py`) | SFX groups → samples (`fx_NNNN` ids). Group type 0/1 meaning open |
| `.cfg` | 2 (+`manager.cfg`) | **decoded** (`tools/rhmisc.py`) | `keyset*.cfg`: MD5("RHKeyConfig") + keyset id + 29 DirectInput scan codes; action names likely Level.res TEXT 0xF443B [151..178]. `manager.cfg` is a different file |
| `.wav` | 560 | standard | `Musics/*.wav` are Ogg Vorbis except `The_Last_Dance.wav` (RIFF); `Sounds/jingle_01..08`, `snd_075`, `snd_076` are also Ogg. Sniff the header, never trust the extension |

## Useful strings in Game.exe
- `SCSerialize::OpenSCB`, `File version of .scb not good expecting %f got %f.`
- `RHOrder`, `RHPath`, `RHSeekPoint`, `RHSequence`, `RHSequenceElement` (`::Serialize*`) — gameplay order/path system
- `Data\Text\Level.res`, `Data\Interface\Default.res`, `Data\Sounds\Exclamations\actors.res`, `\menu\menu.fxg`, `\robin hood.fxg`

## Sprite bank (`Data/RobinHood.dic` + `Data/RobinHood.bks`)
Loader: `RHframeholder.cpp` → `FUN_00504040` (index), `FUN_005069d0` (palette read), `FUN_005051a0` (palette dedup by CRC).
All 233 .rhs + the index parse to the exact byte; 394,721 paletted frames all match the size formula.

```
dic: u32 magic 0x0003EBC9
     u16 palette_count (134)
     palette_count × { u16 n; n × 4 × u16 RGB565 }   // entry = colors of 4 horizontal pixels
     u32 frame_count (404,855)
     frame_count × { u16 w; u16 h; u32 bks_offset; u32 byte_size; u16 palette }   // 14 bytes
bks: no header. Paletted frame: h rows × ceil(w/4) u16 entry indices  (byte_size = ceil(w/4)*h*2)
```
- `0x07C0` = transparent (loader rewrites `0x07E0` → `0x07C0`). If display is 15-bit (`*(DAT_006c11d0+0x10c)==15`) palettes are converted (`FUN_00506b40`).
- `0x001F` = shadow key (confirmed): background darkened to 153/256 (`FUN_005ec5f0`, strength from `FUN_00503ba0`). → `notes/rendering.md`
- Palette `0xFFFF` frames (10,134): per row `u16 x_start, u16 x_end` (inclusive; `0xFFFF` = empty row) + that many RGB565 pixels. Decoder `FUN_005e3730`/`FUN_005e3919`. Details: `notes/rawsprites.md`.

## Animations (`.rhs`)
```
u32 magic 0x0003EBC9; u16 object_count
object: char name[32]; u16 group_count; u16 max_w; u16 max_h; u32 anchor_x; u32 anchor_y   // anchor (150,150) on 148 objects, (0,0) on 635, else other
  group: u16 frame_count; u16 unk (0 <= unk < frame_count; = frame_count-1 on 76%, loop start?); u32 point_x; u32 point_y; u16 anim_id
    frame: u32 bank_frame; u16 duration_ticks; i16 extra; u16 x; u16 y; u16 flags   // x,y = top-left on the object canvas
    // extra: nonzero on 272,080/948,586 frames, range -10..15, meaning unknown (offset? sound cue?)
```
- Characters: groups usually come in **blocks of 16 = 16 facing directions** (20 Character objects don't; `ACCESSORIES_*` use sparse anim_ids); `anim_id` = animation/action id, 0..282 across files (Allan has 46 of them × 16 dirs = 736 groups). Script/mission action ids ARE anim_ids (no mapping table). → `notes/animation.md`, `notes/anim-ids.md`
  Group `point` = head point of the lying anims 48 / 0x6c (ellipse 24 × 11 px around the anchor, opposite the facing; `FUN_00478e50`, used to place the KO stars); elsewhere the anchor or (0,0) [bin + data] (`notes/rendering.md`).
- Map animation files (`Animations/Day|Fog|Night`) hold several objects (butterflies, torches, birds, patches).
- Group `unk` = key frame (arrow released / blow lands). Frame `extra` = pixels moved at frame start (abs; walk 4, run 7). Frame `flags` = sound-effect id (footsteps).
- Tick = 40 ms (25/s, `FUN_0050f710`); a frame lasts `duration + 1` ticks. Facing d: screen vector (sin(d·22.5°), −cos(d·22.5°)·0.5736), 0 = up, clockwise.
- Known ids: 0/1 idles, 3 standing, 6 walk, 10 run. 231 of 270 ids still unnamed.

## Workstream notes (detail lives there)
- `notes/rawsprites.md` — unpaletted sprite frames, blitter/tint functions
- `notes/levels.md` — .rhp/.rhm chunk-by-chunk layouts, loaders (`FUN_004c0510`), file linkage, lighting mask → backdrop folder
- `notes/scripts.md` — .scb format, opcode table, VM model, full 265-entry native table
- `notes/ui-text-audio.md` — SRES, .red, fonts, .fxg, .cfg

## Open questions
- BORG `path2`; TUPO cell pairs; `profile.cpf` sections 1, 2, 5; 20 natives without a known purpose (no shipped script needs them);
  names of 158 anim ids (`notes/anim-ids.md`); FACE flag bit 2. Small known differences from Game.exe: "not modelled" in `notes/*.md`.

## Engine
`engine/` (Rust + SDL3, see its README) and `rhvm/` (script VM). What was found and decided is in `notes/`, one file per
subject; the history of the work (rounds 1–62) and the independent reviews are in git (`git show 2c5eacf:NOTES.md`,
`git ls-tree -r 2c5eacf review/`).
