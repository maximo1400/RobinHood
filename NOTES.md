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
| `.scb` | 39 | **decoded** (`tools/rhscript.py`) | Script VM bytecode: classes per level object, 9-byte quads, 48 opcodes. 265 natives all named + typed in `notes/natives.json` (94 names from error strings, 171 inferred; 20 purposes unknown). Timed behavior = `BeginSequence` + `Record*` natives played back by the engine. 39/39 parse exactly. → `notes/scripts.md` |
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
- Characters: groups usually come in **blocks of 16 = 16 facing directions** (20 Character objects don't; `ACCESSORIES_*` use sparse anim_ids); `anim_id` = animation/action id, 0..282 across files (Allan has 46 of them × 16 dirs = 736 groups). Script/mission action ids ARE anim_ids (no mapping table). → `notes/animation.md`, `notes/anim_table.json`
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

## Open questions (round 2 candidates)
- BORG `path2` semantics (311/2,463 set), TUPO cell pairs; `profile.cpf` sections 1, 2, 5 (walk-area index space and `sight_area` solved by review r2 → `notes/levels.md`)
- 20 natives with unknown purpose (#17, 22, 23, 29, 106, 107, 139, 157, 171–174, 190, 225, 238, 253–255, 261, 262); params of StartUp handlers, ReachPoint, IsTaken, ActionChange, FilterAIEvent
- ~~Action → animation table, tick length~~ solved in round 3 (`notes/animation.md`). Remaining: names for 231 anim ids (order dispatcher jump table 0x4787f4), SCOT flag bits ↔ skills, town vs forest Robin
- Rendering leftovers: FACE flag bit 2, mask modes 1/2, TUPO gates toggling masks, BOOM draw path, outline colours
- Menu/UI strings FOUND: Level.res TEXT 0xF443B (343 strings: menus, options, key-binding names). Keyset action order: confirm [151..178] ↔ 29 codes; .fxg group types

## Reviews
- `review/round1-review.md`: independent cross-model (agy / Gemini 4 Hydrogen) review of round-1 formats, 2026-12-03. Its confirmed problems are fixed in NOTES.md, `tools/rhimg.py` (zlib codec) and `tools/rhsprites.py` (.rhs frame layout).
- `review/round2-review.md` (agy, 2026-12-03): fixed — native signatures #178/#179/#223 take an actor, #224 is (location, float, float, int), #201 returns pc (natives.json, rhscript.py, scripts.md, rhvm table); FARM door fields are (x, y, area, layer); `007 ` links WOAW obstacles; PPPP jump end → zone; levels.md corrections section. Engine and Python parsers agree on all 39 missions / 3,613 actors.
- `review/round4-review.md` (agy, 2026-12-03): confirmed GetActor/GetLocation/GetPatch/GetGate/GetPath index orders (0 bad lookups over 7,744 typed call sites), popup ids = `.red` hint indices (0 out of range), pathfinding (0 violations over ~13k sampled pairs on 9 levels), all text/sound references resolve. Fixed: #218/#219 take any NPC; audio.md counts. Open: #218 param order (scripts pass chief, subordinate; 0x57aa70 reads arg0 as subordinate); #229 is human-only in Game.exe though two scripts pass traps. `notes/movement.md` written from the R4-M code.

## Engine (Rust + SDL3) — `engine/`
- `rhviewer` (round 2, 2026-12-03): loads any mission (`rhviewer --list`), picks the backdrop by the lighting mask, draws placed map sprites and all actors (heroes, extra PCs, civilians, soldiers, targets) animated and depth-sorted, with an F1 debug overlay. Headless `--screenshot`. 14 tests pass; build and clippy are warning-free. Details: `engine/README.md`.
- Parsers in `engine/src/formats/` (SDL-free): backdrop (bzip2/zlib), sprite bank (both encodings, mmap + lazy decode), .rhs, .rhp/.rhm chunks incl. BOYZ actors, profile.cpf.
- Gaps: #170 team skill requirements, defence missions (counted as won when due), QuickActions, map description text overflows its panel; ~20 natives never called by shipped scripts remain stubs.

## Script VM (Rust) — `rhvm/` (round 3, agy)
- Standalone crate, no SDL: `.scb` loader (39/39 byte-exact, 1,448 classes, 208,679 quads), all 48 opcodes, `NativeHost` trait with the 265-entry table generated from `notes/natives.json`, `TraceHost`, `BeginSequence`/`Record*` sequences as data. `rhvm-trace [--sequences] MISSION.scb`. 8 tests pass (incl. startup of all 39 missions), clippy clean. Details: `rhvm/README.md`.
- To confirm in Game.exe: `GOTO -1` = exit handler (H10); `Record*` after `EndSequence` (Tac17); #224 CreateRepulsivePoint args 1–2 are f32 (scripts ITOF them); handler order Initialize → objects' Initialize → PostInitialize; `RETURN` without value.

## Animation & timing (round 3, R3-I) — `notes/animation.md`
- Engine: `engine/src/anim.rs` (tick, frame timing, per-sprite anim table, facing, path walking, hero assignment). Actors start in their mission action; patrol soldiers/civilians walk their RAIL (back-and-forth placeholder, not the real AI).
- Hero per SCOT slot: last byte of the record (`FUN_00453e60`): 1 Tuck, 2 Marian, 3 Little John, 4 Robin, 5 Stuteley, 6 Will; 0 = the team the player chose. 10 SCOT flag bits = required item/skill ids (`FUN_00454c00`).
- Mission field `light` may actually be ground material 0..8 (footstep sound), inferred.

## Rendering (round 3, R3-H) — `notes/rendering.md`
- FACE masks (`.rhp`): 1-bpp row-RLE images (3027/3027 decode exactly). A character is hidden where it overlaps a mask on its layer and its feet are above the mask's front polyline; covered sprite pixels become transparent (`FUN_004ede00`, `FUN_005243a0`, `FUN_005bbf20`). Optional silhouette outline (`FUN_005bc3c0`, off by default).
- Night tint: 50% colour + 50% toward RGB(0,30,60); fog: 60% + 40% toward white; characters only; DARK zones (lit areas) are exempt.
- Engine: `engine/src/occlusion.rs`, `render.rs`; viewer keys O/M/N toggle outlines / masks / tint; `rhshots` renders before/after shots.

## Round 4 (2026-12-03) — the viewer becomes interactive
- **Scripts (R4-L, Claude)** `engine/src/script/`: `EngineHost` runs every mission's .scb (startup, 40 ms ticks, Hourglass, zones, victory checks, sequence player). 202/265 natives real, 63 stubbed. `GetActor` index order and other confirmed semantics → `notes/script-runtime.md`. `--no-script` disables.
- **Movement (R4-M, Claude; stopped by rate limit before writing notes)** `engine/src/nav.rs`, `orders.rs`: STAT corner graph + A* + string pulling (`FUN_005547c0`, `FUN_00556490`, `FUN_00556990`), doors/lifts chained, walk 6 / run 10 with per-frame `extra` steps. Controls (keyset1): left click select / move, drag box, double click run, 1-5 / Q / D, right click stop; G shows the graph. Findings are in the module docs; `notes/movement.md` not written yet.
- **Text & UI (R4-N, agy)** `engine/src/text/`, `formats/{sres,bfn,red}.rs`: SRES, fonts, briefings, popups with scroll + portrait, cursors, HUD frames → `notes/text-ui.md`. Script popup ids are `.red` hint indices (H01 popup 0 = the "Young Robin of Locksley…" intro), visually confirmed.
- **Audio (R4-O, agy)** `engine/src/audio/`, `formats/{fxg,loud}.rs`: decodes all 2,088 sound files (Ogg + WAV PCM/ADPCM), pure-Rust mixer on SDL3, LOUD ambients, music → `notes/audio.md`.
- Integration (lead): the viewer draws script popups with the original scroll/font and plays level ambients + music. 48 engine tests, clippy clean.

## Round 5 (2026-12-03) — gameplay systems
- **Guard/civilian AI (R5-P, Claude)** `engine/src/ai/` → `notes/ai.md`: RAIL waypoint programs (17 commands, `FUN_00410010`), ping-pong paths, ReachPoint scripts; sight cone 0.5 rad / 400 px (300 fog/night), suspicion 100 notice / 1000 detect, walking ×3 / running ×20; footstep hearing by ground material; states normal → suspicious → seeking → attacking, squad help. Chase/search after detection is a stand-in.
- **Hero actions (R5-Q, Claude)** `engine/src/actions/` → `notes/actions.md`: actions = anim ids fired at the key frame; punch 123 (150 KO with item 3 = Little John, 80 others), KO 300 ticks, bow 85 → 93 → 86, carry 101/102 + 118/119/178; 74 more anim ids named (162 left). Keys C/S crouch, G/H/J arm actions, right-click context (inferred).
- **HUD & menus (R5-R, agy)** `engine/src/ui/` → `notes/hud-menus.md`: frame, portrait bar with health, minimap, objectives, context cursors; main/pause/options/mission-select menus (`rhui` renders them). Layout coordinates inferred. Wired into the game loop in round 6.
- 70 engine tests (run with `--test-threads=4`; a full-parallel run can run out of memory), clippy clean.

## Round 6 (2026-12-03) — a playable game shell
- **Game flow (R6-T, Claude)** `engine/src/game.rs`, `campaign.rs` → `notes/game-flow.md`: menu → briefing → mission with HUD → pause → victory/defeat (.red texts) → next/retry/menu. Victory = script CheckVictoryCondition 1/2 or all heroes down. Campaign mission table + lifetime rules from Game.exe (`FUN_004526f0`, `FUN_00452d20`, `FUN_0054c780`); "next mission" is picked automatically (no campaign map yet). Owner-tagged AI locks. Debug keys behind F12 / `--debug`; headless `--ui SCREEN`.
- **Combat (R6-U, Claude)** `engine/src/actions/sword.rs`, `ai/` → `notes/actions.md` §6, `notes/ai.md`: profile.cpf section 1 = 27 sword records (reach, parry chances by direction, KO resistance, 10 strikes); strikes = anims 67..75 (not parries), low strikes 59..66; hit resolution `FUN_0047e7d0`. Soldiers fight back, crossbowmen/archers shoot, guards find bodies/missing comrades and raise alarms, civilians report or flee, noise draws searches; scripts read AI alert/state. PC profile +0x92 = visibility factor, not health (hero health 100, inferred).
- **Cinematics & barks (R6-V, agy)** `engine/src/video/`, `audio/barks.rs` → `notes/video.md`, `notes/barks.md`: Intro/Outro.vid = Bink 1, 640×320, 25 fps, played via ffmpeg pipes with A/V sync, skippable; `actor*.dat` = NEUF bark tables (34/34 exact) → 1,362 exclamation WAVs.
- **World objects (R6-W, agy)** `engine/src/world/` → `notes/world-objects.md`: SKRO scrolls (drawn, collectable, text via their script's IsTaken handler), TING carts move along RAIL (opcode 0x81 = speed) carrying their sight obstacles, BUSH/NLIP queries + overlay, TUPO/POUF patch and gate toggling incl. nav door links. Script natives for these (#4/#5/#11/#12/#67/#68/#72/#73/#144–146/#182–194/#233/#244/#254/#263) still to wire in `script/host.rs`.
- 93 engine tests + 8 rhvm, clippy clean. Not yet played interactively in a real window.

## Round 7 (2026-12-03) — scripts complete, persistence
- **Natives (R7-X, Claude)** → `notes/script-runtime.md`: 229/265 real (was 202). World-object natives queue `WorldOp`s applied to the scene each tick; scroll pickup runs `IsTaken(hero)` (non-zero return removes it, 0x4ba4e0); cart natives take a cart index (0x5783b0); MakeNoise radius 400/500. Fixed GetAttitude (#128) and NPC money (property 1, from mission `wealth`), which made Tac04–06/17–19 and Emb02/07/08 win at 0 s. #218 order (chief, subordinate) confirmed correct; #229 on non-humans is a no-op error as in the original. 36 stubs left: Sherwood HQ/team (165–171, 174, 199, 200, 257, 258, 241/242), two one-off UI effects (17, 262), 20 never called. `all_missions_full_systems`: every mission runs 3 min with all systems, no VM errors.
- **Persistence (R7-Y, agy)** `engine/src/save/` → `notes/save-format.md`: settings (`~/.config/robinhood-rs/settings.toml`), campaign (`~/.local/share/robinhood-rs/campaign.toml`, Continue/New game), full mission saves (quicksave + 8 slots, F5/F9; `RHSAV` header + CRC32 zlib payload). Save → load → continue is bit-exact vs. not saving on 4 missions. Debug victory/defeat moved to F7/F8.
- Lead: script sound effects (scroll taken, patch on/off) now play through the mixer.
- 100 engine tests, clippy clean.

## Round 8 (2026-12-03) — campaign map, Sherwood, stealing, key bindings
- **Campaign (R8-Z, Claude)** `engine/src/campaign.rs`, `ui/campaign_map.rs` → `notes/campaign.md`: next mission per `FUN_004539f0` (map pick, single auto offer when table +0x38 = 0, else Sherwood); ageing on map pick (`FUN_004560d0`); campaign object `DAT_006c07fc` layout; strategic level → Richard's banners; map screen + team screen (max 5, required heroes locked); team fills free SCOT slots; sherwood.scb deployment zone → team leaves. HQ/team natives #165–171, 174, 199, 200, 241, 242, 257, 258 implemented, #262 as fade. campaign.toml v2 with v1 migration. Engine choices: won attack missions are not re-offered; wounded/captured rules inferred.
- **Gameplay polish (R8-AA, agy)** `actions/`, `audio/`, `input/` → `notes/keys.md`: search bodies (anim 122/282) and pickpocket (124) into the purse — Emb02 now winnable headless; scripts start/stop/destroy LOUD sources by index; keyset1/2.cfg parsed (28 slots ↔ Level.res TEXT 0xF443B[151..178]) and used for input (quicksave/quickload kept on F5/F9); save overwrite/delete confirmation, save toasts, music resumes after load.
- 110 engine tests, clippy clean.

## Round 9–10 (2026-12-03) — review and playtest fixes
- **Review (R9-AB, agy)** `review/round8-review.md`: round 5–8 data claims confirmed (sword records, RAIL opcodes, NEUF, keysets, campaign table, #218 order) and anim ids present in the .rhs files; 39/39 missions and all `--ui` screens render headless without errors; save loader survives 5,985 truncations + 5,985 byte flips without panics. Fixed: bounded zlib inflate in the save loader, stale counts in notes. Passed to R10-CP3: hero_health reads visibility not health, soldier lookup by .rhs stem shadows "Mechant" variants (Crossbowman05 sword index 27 out of range), context cursor ignores the sword order. Open: patch `flags[0]` semantics — Game.exe starts every patch inactive and uses `!flags[0]` as a re-activation guard (0x54ec14, 0x54f01e, 0x550174); engine treats `flags[0]` as initially active (affects derby[6], lincoln[9]).
- **Playtest fixes (R10-CP1/CP2, Copilot)**: modal story popups (pause the game, close on click/Enter/Space/Esc), text shadow, RTS mouse (right-click move/context, left select), WASD camera (stand E, unselect X; Original/Numpad options), zoom 0.75×–2×, picking by drawn sprite bounds, scrolls (tutorial hints, floating as in the original) collected at their ground point, attacks walk into range and follow targets.

## Rounds 11–19 & Playtest Updates
- **Audio barks & dialogue (Rounds 12–16, `engine/src/audio/triggers.rs`)**: `GameplayAudio` emits positional actor barks, frame-flag footsteps, combat/item SFX, spoken mission dialogues (`DLG_*` WAVs), and `#264 ForbidNPCRemark` suppression (`notes/barks.md`).
- **Combat, items & net/wasp/ale/purse/strangle parity (Rounds 11–18, `engine/src/actions/`)**: full sword parry/damage/KO scaling (`profile.cpf`), heal (`217`/`238`), net capture for guards & non-Stuteley heroes (teammate rescue via `Order::Revive`, `SAVE_VERSION = 9`), wasps, ale drunkenness + AI penalties, strangle, purse coin lures, and directional right-drag sword gestures (`CombatGesture`, blade trail) layered with auto-continue melee (`notes/actions.md`).
- **Rendering, UI & HUD (Playtest + Rounds 18–19)**: seamless tile borders, outer map margin, `UpscaleMode` filtering (`Nearest` / `Linear` / `Sharp2x`), accessible walk-area/graph overlay (`Tab`), `PAUSED` badge, and HUD Horn (`UiAction::SoundHorn`) wired to `QuickActions` (`notes/rendering.md`, `notes/hud-menus.md`).
- **Script & AI integration (Round 19)**: `#263 LinkTargetToPatch` patch activation in `ScriptRuntime::targets_activated`, all shipped `RecordAction` (#59) order ids `0..=20`, and AI detour avoidance around `#224`/`#227` repulsive zones for non-attacking NPCs.
- **UI playtest round 20 (`ui/`, `render.rs`, `game.rs` picking)**: knock-out stars over KO'd characters (`RHtitbit.cpp` titbit type 1, `DEFAULT.RES PICC 0x0d..0x09` by `min(meter/50, 4)`, `notes/rendering.md`); per-hero grouped, enlarged action slots with `count/max`; portrait double-click centres the camera; Options help line; Esc closes overlays; pathing overlay shows areas + one line per adjacent pair; `DEAD` labels in the vision overlay; body-box cursor picking that prefers standing enemies (`notes/hud-menus.md`).
- **Playtest round 39 (scrolls, beggars, Sherwood HQ)**: scrolls are drawn and pickable only with status 1 / 3 (`FUN_004ba7e0` / `0x4ba470`) and start revealed only when the SKRO `flag` byte is set (`FUN_004ba030`), so beggar-sold scrolls now appear when paid for (repeat payments are faithful: each reveals the next list); a scroll is taken on its own area / layer (`FUN_004b26a0`, reach 6 / 16) instead of within 48 px on any layer; walk orders survive building doors on the way; clicks resolve to the topmost layer (`FUN_004debf0` → `FUN_004e9760`); the HQ's `BTTN 0xfb` / `0xf1` slot is "Select mission" / "Select team" (campaign map), not a minimap toggle → `notes/world-objects.md` §7, `notes/hud-menus.md` §3, `notes/movement.md` §5.
- **Playtest round 43 (Sherwood HQ flow)**: arriving in Sherwood is the camp itself. Game.exe builds the campaign map only from the HUD button or after a settled defence (`game+0x54`, `0x50e880` / `0x50e850`) **[bin]**. The production report is no longer forced: the map has a "Production report" button and a toast points to it **[eng]**. The team screen now shows the camp's requirement icons (`FUN_005db920`: `PICC 0xf2` / `0xf3` / `0x8e`), action names from `FUN_0056c700`, a scrolling grid, health and fighting/archery levels, and why "Send" is disabled. A wounded hero counts for the team (`FUN_00453cd0` checks no health) **[bin]**. The Send path no longer overwrites the team with the camp script's copy. Levels are also shown in the HUD portrait tooltip **[eng]**. How camp work zones work → `notes/campaign.md` "How work in the camp works".
- **Round 45 (review + parity)**: review of rounds 41–44 with nine fixes (`review/round44-review.md`: band member ↔ body pairing, wounds, camp jobs, heroes inside houses, door locks re-checked at the door, HD tile limits). Guard AI: call-on-sight radius 100, archers' shooting paths (`ai/archery.rs`), noise reactions per soldier type, apple blinding, lamp-based night sight → `notes/ai.md`. Arrows: arc shots, walls, interception, target leading, height, order refusals per target (`actions/flight.rs`) → `notes/actions.md`. Mission save v26. Open: NPC door locks, lock picking, officers sending a man to a noise, empty quivers, search through doors, thrown items vs obstacles, healing reactions.
- **Round 46 (doors, projectiles, scripted NPCs)**: soldier / civilian / hero door locks and lock picking (`climb::Pick`), guards searching houses (`ai/house.rs`), officers sending a man to a noise (`ai/dispatch.rs`); throws and arrows stopped by walls, water and voids, item cursors, soldiers' quivers and building reserves; script-held NPCs keep watching and a knock-out ends their sequence. → `notes/ai.md`, `notes/actions.md`, `notes/world-objects.md`. Mission save v29. Open: deployment team tracked by profile (#165/#166), healing reactions, tie-up animation, net / ale / leg-up timings, height of noises.
- **Round 47**: tie-up is order 240, skill 27 only (Tuck, Stuteley, MerryManA); nets, ale and nests stay on the map; deployment team tracked per member; noises carry a height (save v30); review of rounds 45–46 with eight fixes (`review/round46-review.md`: woken guards no longer frozen, script-held guards react to blows, guards follow into houses). Open: finishing blow (order 100, skill 29), net pick-up with a victim inside, scripted `SetAIState(7)` guards deaf to noises / bodies, second arrow reserve.
- **Round 48**: finishing blow (order 100, skill 29), nets taken up with somebody inside, pickup animations, order 169 (save v31); script-held guards queue sights, noises, bodies and calls in one list (`Ai::queued_events`, save v32); second arrow reserve (`FUN_00417ed0`). `rhsmoke --hunt [--mission M]` walks every mission: each guard is shown a hero, punched, woken, tied and searched, each link is crossed and each bonus picked up (`HUNT_NPC=<n>` traces one guard). Fixes from it: punch reach in plain map pixels, untied guards free for the script, hidden bonuses not collectable, invisible heroes not menacing. Results: `review/round48-hunt.md`.
- **Round 49 (AI)**: attention ranks (gate `FUN_00438cb0(0xf)`: a searching guard is deaf to ordinary noises), the reaction to an arrow (`FUN_00433f90`: run to where it came from, not to the archer), searchers run between stops and skip the looks back (save v33). `notes/ai.md`, Round 49.
- **Round 49 (saves)**: mission saves from v33 on keep loading (`MIN_SAVE_VERSION`, `BinReader::since`); later format changes must add a default or a migration, see the module docs of `engine/src/save/mod.rs`. v34 adds a header checksum. Too old, too new and damaged saves are refused with a message in the slot list.
- **Round 50 (patrols)**: what a patrol man notices goes to his chief and from him to all men he sees (`FUN_0044d750`), who then react together; men follow the chief in two files along his trail (`FUN_0041a530`, `FUN_00551530`), scatter on an alarm and fall in again (`FUN_00411a00`); waypoint commands 0xe–0x10 and natives 218 / 219 work. `ai/patrol.rs`, save v35 → `notes/ai.md`, Round 50.
- **Round 51 (abilities, `review/round51-abilities.md`)**: `rhsmoke --abilities [--mission M]` gives every hero every order he can take, in every mission, uninterrupted and interrupted (move, knock-out, target gone, save and load). Fixes: no effect on a character the script removed, carriers / leg-up partners / shield bearers let go of one, a walk ordered while raising the hands is obeyed, ground throws no longer aim at the height of a distant platform.
- **Round 51 (patrol review, `review/round51-ai.md`)**: ten fixes to rounds 49 and 50: men whose chief is removed, netted, stung or indoors go back to their post, separated men join a standing chief again, a patrol man shot by an arrow reacts, calls to look somewhere no longer pull men out of a fight, a comrade downed a second time is noticed again, script-held events replay in order. `rhsmoke --hunt` now tests patrols too.
- **Round 49 (interface)**: review of input, menus and saving (`review/round49-ui.md`): drags and held keys end on focus loss or a popup, global shortcuts are off while a menu asks for confirmation, menu hit areas follow a resize at once, a failed mission save leaves the slot's old campaign data alone. Open: a crash between the two file renames of a save can leave a mismatched pair.
- **Round 49 (hunt, `review/round49-hunt.md`)**: heroes lead a walking guard when they go to punch or strike him [eng]; archers who backed off turn round step by step (`(4, 0xb6)`); five fixes to nets and pickups from the review of 443d870. `rhsmoke --hunt` is down to 0 issues, so any new one is a regression to look at.
- **Round 51 (decoding)**: a hero walking up to a moving enemy aims every 25 ticks at where he is now, and the punch or strangle walk makes him stop (`EVENT-STOP`), so the lead of Round 49 is gone (`Scene::pursue`); archers bend over the parapet for enemies below them (posture 0x13, save v36); the tower guard call 0x2e is dead code (AI `+0x350` is never set). `notes/actions.md` and `notes/ai.md`, Round 51.
- **Round 52 (clicks, `review/round52-clicks.md`)**: `cargo test --release --bin rhviewer mission_clicks -- --ignored` plays mouse and key events into every mission at three window sizes, zooms and UI scales and compares cursor, order and target. Fixes: Heal by left click on a teammate, no orders through the HUD on right click, pickups picked by their drawn pixels, moves beside an archery target. Selecting and ordering during Space pause works and is now tested [eng].
- **Round 53 (guards and combat, `review/round53-playtest.md` part B)**: people on raised ground now have the height Game.exe gives them (`FUN_0057d800`), which fixes guards left as shadows beside a hero and men blind near walls; a knocked-out man who is killed is noticed again; archers watch for 2 s before they search; crouched heroes sneak up to their victim; teammates within 150 px of the shooter let arrows pass [eng, user choice]. The guard running to the bridge outside (S02) and arrows that cannot be taken back are original. `notes/ai.md` and `notes/actions.md`, Round 53.
- **Round 53, part C (missions, texts and data, `review/round53-playtest.md` C1–C7)**: fixed arrow pitch frame sign/scale and froze stuck arrows on their impact frame (`actions/flight.rs`, `0x4a66f0`/`0x4a6cb0` [bin]); switched `.red` dialogue portraits to `Game.exe`'s per-speaker `DEFAULT.RES` `PICC` table (`0x6b0b6c`, `formats/red.rs`, `text/mod.rs`, `text/render.rs` [bin]) and verified all 8 Scarlet/Robin lines and WAVs in `S02_Lei_MP`; made clicking an open door of a two-door building passage from outside route heroes straight through to the other exit (`nav.rs`, `scene.rs` [eng]); selected the single `.red` victory/defeat string by `#28 SetMissionEndState` instead of joining every variant (`game.rs`, `0x50fde4`/`0x52a130` [bin]). Confirmed engine matches `Game.exe` for C2 (Wielfried's 1st payment reveals `SKRO[2]`), C6 (pre-Round-44 departure had no workers; `auto_jobs` now populates and produces on return), and C7 (Sherwood stream blocked in `STAT`, fallen trunk walkable, `Zone_de_deployement` `SendAway` when no mission is chosen). 650 lib + 31 bin tests, `rhsmoke --seeds 1,2` (78/78) and `--campaign` green.
- **Round 53 (controls and interface, `review/round53-playtest.md` A1–A10)**: V + right click queues orders, double left click empty ground deselects, left drag with a group forms a line (Shift keeps box selection), Heal accepts portraits [eng]. Press Shield again to lower it [bin]. Smoothed map lines, shared bow preview and firing spot, distinct finishing cursor, named heroes first and labelled Options rows [eng]. QuickActions reuse the existing save format.
- **Round 54 (review of rounds 51 & 53, `review/round54-review.md`)**: eight fixes from code review and headless reproduction: friendly archers no longer target heroes in `Ai::archer_lost_sight`; `Ai::sees_around` uses crouched/lying target height so low cover no longer traps archers in a 50-tick loop; `Scene::pursue` requires same area or `|dz| <= 40 px` (no cross-wall swordfight pulls); `Order::Shoot` stands up before walking into range and `shoot_walk` evaluates sloped ramps/courtyard edges and matches path endpoints with 0.5 px tolerance; `V + double right click` upgrades walks to run in place and already-at-spot queued moves no longer abort the queue; `formation::line` is cached during drag, skips downed/netted heroes, and keeps wall-walk lines on the elevated layer; Shield is no longer lowered while planning QuickActions or on failed move/door orders. Save v36 unchanged; added save/load determinism and v35 compat tests. 668 lib + 33 bin tests, `rhsmoke` (`--seeds 1,2`, `--campaign`, `--hunt`, `--abilities`), and `mission_clicks` all green.
- **Round 55, part A (AI gaps)**: allied soldiers reveal grey enemies they see; search spots are scored with the layer of the searched place; frightened civilians run into the nearest house away from the enemy, hide 20–40 s and come out again (else panic runs, `ai/flee.rs`); EVENT-STOP passes the script filter and lock, so it stops men a sequence walks about; bent archers step back (208) before every run; with "Auto-continue melee" off a missed blow ends the order [bin]. Open: civilians on the sheriff's side (profile `+0x34` = 0) should alert guards on seeing any hero. Save v36 unchanged (new event tag 9, watch tag 3). `notes/ai.md` and `notes/actions.md`, Round 55.
