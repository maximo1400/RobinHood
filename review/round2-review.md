# Round 2 Independent Review — Levels, Scripts & Rust Engine Parsers

Independent verification of [NOTES.md](/home/max/Projects/RobinHood/NOTES.md), [notes/levels.md](/home/max/Projects/RobinHood/notes/levels.md), [notes/scripts.md](/home/max/Projects/RobinHood/notes/scripts.md), [notes/natives.json](/home/max/Projects/RobinHood/notes/natives.json), [tools/rhlevel.py](/home/max/Projects/RobinHood/tools/rhlevel.py), [tools/rhscript.py](/home/max/Projects/RobinHood/tools/rhscript.py), and the Rust parsers in `engine/src/` against all shipped files in `game/DATA/Levels/`, `game/DATA/Configuration/profile.cpf`, `game/DATA/Characters/`, `game/DATA/Animations/`, and `game/Game.exe` (read-only x86/PE inspection).

All checks used newly written standalone scripts in `review/round2-scripts/` (no imports of `tools/rhlevel.py` or `tools/rhscript.py` during format verification, except `compare_rust_py.py` when diffing `engine/` against `tools/rhlevel.py`). No files in `game/`, `engine/`, `tools/`, or `notes/` were modified.

---

## 1. Levels, Missions & Character Profiles (`.rhp`, `.rhm`, `profile.cpf`)

- **Check scripts:** [check_levels.py](/home/max/Projects/RobinHood/review/round2-scripts/check_levels.py), [investigate_levels.py](/home/max/Projects/RobinHood/review/round2-scripts/investigate_levels.py), [pe_disasm.py](/home/max/Projects/RobinHood/review/round2-scripts/pe_disasm.py)
- **Counts verified:**
  - **48** level/mission files (**9** `.rhp`, **39** `.rhm`), **507** top-level chunks (`9×13 + 39×10`) plus **390** `BOYZ`/`HIRN` sub-chunks, all parsing to exact EOF with zero leftover bytes.
  - `FOOT.proto_id == SPOK.proto_id` on **39 / 39** missions.
  - `profile.cpf`: `sec1 = 27` (`348` B each), `sec2 = 4` (`81` B each), `pcs = 10`, `soldiers = 68`, `sec5 = 63` (`10,168` B total), `civilians = 24` (exact EOF). All `102` `rhs` stems in PCs/soldiers/civilians exist in `DATA/Characters/`.
  - Actors across **39** missions: `SCOT = 218`, `TOTO = 27`, `OILE = 427`, `BORG = 2,463`, `BOOM = 478`, `SKRO = 242`, `TING = 10`, `MEOW = 0`.
  - Backdrop bounds: **0** out-of-bounds actors across all 39 missions (using `FOOT.mode` directory resolution + `Day/` fallback).
  - `RAIL` references: **0** out-of-bounds `OILE.path`, `BORG.path`, `BORG.path2` (when `!= -1`), `TING.path`, or `TING.path_start`.
  - `BORG.squad`: **63** non-empty lists (`48` `SDOF`, `9` `SDSW`, `5` `SDKN`, `1` `SDLN`), **0** out-of-bounds or self-referential indices.
  - `.rhs` / object / `anim` references (`FLIM`, `TUPO`, `POUF`, `BOOM`, `TING`): **0** missing files, objects, or animation IDs.
  - Script class names (`SCOT`, `TOTO`, `OILE`, `BORG`, `BOOM`, `SKRO`, `GULP` sectors): **0** missing from `<mission>.scb` when matched case-insensitively (note `Sherwood.rhm` ↔ lowercase `sherwood.scb`).

### Findings

1. **[confirmed problem] `007 ` ("bond info") links `WOAW` sight/projection obstacles, NOT walk areas**
   - **Docs & Tools:** [notes/levels.md:68](/home/max/Projects/RobinHood/notes/levels.md#L68), [tools/rhlevel.py:212](/home/max/Projects/RobinHood/tools/rhlevel.py#L212), and [engine/src/formats/level.rs:203](/home/max/Projects/RobinHood/engine/src/formats/level.rs#L203) state `007 ` encodes "connections between walk areas" (`area0`, `area1`).
   - **Evidence:** Across the `9` `.rhp` files, **866** `007 ` endpoints have indices `>= len(STAT areas+holes)` (e.g. `Croisement01.rhp` has `(80, -1)` and `(79, -1)` when `STAT` has `54` areas+holes; `lincoln.rhp` has `(65, 383)` when `STAT` has `93` areas+holes). Conversely, **0** `007 ` endpoints exceed `len(WOAW.obstacles)` (`Croisement01` `max=81 < 85`, `lincoln` `max=409 < 466`, `york` `max=929 < 981`). Disassembly of `FUN_004ed9b0` (`0x4eda1a`: `lea eax, [ebp+0x4140]`) and `FUN_0051faf0` (`0x51fb94..0x51fbf0`) confirms `area0` and `area1` index `level+0x4144` (`WOAW.obstacles`), not walk areas (`+0x4064`).
2. **[confirmed problem] `FARM`/` AZ ` `door` records store `(x, y, area, layer)` — `layer` and `area` are swapped in docs and `rhlevel.py`**
   - **Docs & Tool:** [notes/levels.md:113-114](/home/max/Projects/RobinHood/notes/levels.md#L113-L114) and [tools/rhlevel.py:129,131](/home/max/Projects/RobinHood/tools/rhlevel.py#L129-L131) document `a` and `c` as `s16 x, y, u16 layer, u16 area`.
   - **Evidence:** In `lincoln.rhp` `FARM[0].doors[0]`, `a = (1399, 961, 86, 6)` and `c = (1427, 944, 82, 6)`: `lincoln` only has `14` layers (`0..13`), while `82` and `86` are `STAT` walk-area indices on layer `6` (`78..86`). Disassembly of `FUN_0051b2a0` (`0x51b41e..0x51b42b`) confirms the first `u16` indexes `level+0x4064` (`area`) and the second `u16` is stored as `layer` (`[esi+0x14]`).
3. **[confirmed problem] `PPPP` `jump_end` trailing `u16` is a jump-zone index, NOT a `STAT` walk area**
   - **Docs & Tool:** [notes/levels.md:133](/home/max/Projects/RobinHood/notes/levels.md#L133) and [tools/rhlevel.py:313](/home/max/Projects/RobinHood/tools/rhlevel.py#L313) label the trailing `u16` of `jump_end` as `area`.
   - **Evidence:** Across all `9` `.rhp` files, `jump_end`'s trailing `u16` spans `0 .. len(PPPP.zones) - 1` (`Croisement01`: `0..10` for `11` zones; `nottingham`: `0..41` for `42` zones; `york`: `0..85` for `86` zones), and `229` jump endpoints hit `STAT` holes if indexed into `STAT`.
4. **[confirmed problem] `BORG.path2` is NOT "always a valid RAIL index" (`2,152` are `-1`)**
   - **Docs:** [notes/levels.md:188](/home/max/Projects/RobinHood/notes/levels.md#L188) states `s16 path2 (vbase+0x4a6, also always a valid RAIL index; [inf] alternative/alarm route)`.
   - **Evidence:** Of `2,463` `BORG` soldiers, **`2,152`** (`87.4%`) have `path2 == -1` and **`311`** have a valid `RAIL` index. ([tools/rhlevel.py:747](/home/max/Projects/RobinHood/tools/rhlevel.py#L747) and [engine/src/formats/actors.rs:100](/home/max/Projects/RobinHood/engine/src/formats/actors.rs#L100) handle `-1` correctly; only `notes/levels.md` is wrong.)
5. **[confirmed problem] `SCOT.last` is `0` for all entries in `26 / 39` missions; `BORG.squad` non-empty count is `63`, not `59`**
   - **Docs:** [notes/levels.md:197](/home/max/Projects/RobinHood/notes/levels.md#L197) claims `last is 0 except one entry per mission (2/4/5)`. [notes/levels.md:186](/home/max/Projects/RobinHood/notes/levels.md#L186) claims `59 non-empty lists` for `BORG.squad`.
   - **Evidence:** **26 / 39** missions (all `Emb01..09`, `Tac01..21`, `H02`, `H07`, `S04`, `S05`, `Sherwood`, `Str03`) have `last == 0` on every `SCOT` entry; only `13 / 39` have one entry with `last` in `{2, 4, 5}`. `BORG.squad` has **63** non-empty lists (`48 SDOF`, `9 SDSW`, `5 SDKN`, `1 SDLN`).
6. **[confirmed problem] `TUPO` `cells_on` / `cells_off` pairs are NOT `(layer, area)` walk-area indices**
   - **Docs & Tool:** [notes/levels.md:122](/home/max/Projects/RobinHood/notes/levels.md#L122) says `u16 n×(u16 layer,u16 area) cells enabled` and [tools/rhlevel.py:274](/home/max/Projects/RobinHood/tools/rhlevel.py#L274) comments `cells (layer, area)`.
   - **Evidence:** `479` entries exceed per-layer walk-area and even per-layer `STAT.graph` node counts (e.g. `lincoln.rhp` `tupo[1]` contains `(3, 2)` and `(3, 3)` while `layer 3` has `0` graph nodes and `3` areas; `york.rhp` `tupo[9]` contains `(0, 524..567)` while `layer 0` has `524` graph nodes and `<= 109` total areas).
7. **[confirmed problem] `TING`'s nested `WOAW` v3 omits `.rhp` `WOAW`'s leading `areaIdx[]` list**
   - **Docs:** [notes/levels.md:223-224](/home/max/Projects/RobinHood/notes/levels.md#L223-L224) describes `TING`'s nested `WOAW v3` as `u16 n × sight obstacle, same record as .rhp WOAW`.
   - **Evidence:** Unlike `.rhp` `WOAW` (which starts with `u16 nAreas; u16 areas[nAreas]; u16 nObs`), `TING`'s `WOAW` payload is `2` bytes (`u16 nObs = 0`) with no `areas` list ([tools/rhlevel.py:616](/home/max/Projects/RobinHood/tools/rhlevel.py#L616) parses it correctly).
8. **[resolved unknown] `STAT` `area` index space (`notes/levels.md:93,261-262`), `sight_area` (`+0x4144`), and `CAVE` actor indices (`notes/levels.md:147,244`)**
   - **`area` index space:** `FUN_004eb120` (`STAT`) appends each **walk area (`0x4eb4d3`) AND then each of its holes (`0x4eb743`)** into `level+0x4064`. Indexing that flat `(area + holes)` sequence matches **100%** of on-walk-area actors across all `39` missions: `SCOT` `218/218`, `TOTO` `27/27`, `OILE` `425/425` (`2` off walk area), `BORG` `2,431/2,431` (`32` off walk area), `BOOM` `353/353` (`125` off walk area), `SKRO` `240/240` (`2` off walk area), `POW ` `250/250`, `NLIP` `39/39`, `AZ ` `69/69`, `ZORG` `446/449` (`3` off walk area), `RAIL` `8,338/8,494`. (Note also `SCOT.c` / `sight_area` in `rhlevel.py:362` is read as `u16` rather than `s16`, so `-1` prints as `65535`.)
   - **`sight_area` (`+0x4144`):** `FUN_004ef340` (`WOAW`, `0x4ef5ee`) stores `WOAW.obstacles` in `level+0x4144`; all `1,510` non-negative actor `sight_area` values satisfy `0 <= sight_area < len(WOAW.obstacles)`.
   - **`CAVE` (`len(CAVE)` and `actorIdx`):** `len(CAVE)` equals the count of `FARM` entries with `kind != 0` (excluding `kind == 0` door groups) on **39 / 39** missions. `FUN_004c1f90` (`0x4c2018`) indexes `engine+0x48dc` (populated by `0x4d8460` in load order: `FLIM`, `TUPO`, `POUF`, `OILE`, `TOTO`, `BORG`, `BOOM`, `ZORG`, `SKRO`, `TING`); all `CAVE` indices resolve to `OILE`/`BORG` humans (`[eax+4]&7 == 4`) positioned at/near the corresponding building's doors.
9. **[confirmed OK]** All `48` files / `507` chunks, `profile.cpf` lookups, actor counts, backdrop bounds, `RAIL` paths, `BORG` squads, `.rhs`/object/`anim` refs, and case-insensitive `.scb` script class matching are verified.

---

## 2. Scripts & Natives (`.scb`, `notes/scripts.md`, `notes/natives.json`, `tools/rhscript.py`)

- **Check scripts:** [check_scripts.py](/home/max/Projects/RobinHood/review/round2-scripts/check_scripts.py), [audit_natives.py](/home/max/Projects/RobinHood/review/round2-scripts/audit_natives.py), [audit_inferred.py](/home/max/Projects/RobinHood/review/round2-scripts/audit_inferred.py)
- **Counts verified:**
  - **39 / 39** `.scb` files (`SBSCRIPT` v1.5) parse to exact EOF: **1,448** classes, **208,679** quads, **42,734** `NATIVECALL`s, **43,965** `NATIVEPARAM`s.
  - **0** `CALL` targets outside function starts, **0** `NATIVECALL` pushed/popped arg mismatches, **0** `NATIVEGETRETURN` after `void` natives, **2** `GOTO 0xFFFFFFFF` (`H10_Yor_VL.scb` `EndZoneEst_80000224` & `EndZoneSud_80000225` quad `31`), **337** `HandleEvent` functions (`73` with `f1=3, f2=0, f3=4`).
  - `Game.exe` native registration (`0x4075c0`): all **265 / 265** `thunk` VAs, `impl` VAs, `nargs`, and `thunk_return` kinds in `notes/natives.json` match `Game.exe` (verified `246` arg-taking/standard thunks + `19` 0-arg `jmp` thunks).
  - VM opcode semantics verified in `Game.exe`: `0x06 RETURN` (`0x634dd0`), `0x07 RETURNV` (`0x634de0`), `0x0a GETRETURN` (`0x635090`), `0x16 NEGF` (`0x635b20`), `0x18 ITOF` (`0x635e50`), and `0x2b LTF` (`0x638650`, `fild`/`fstp` storing float `0.0`/`1.0`, used once in `sherwood.scb` `StartUp` quad `2728`).

### Findings

1. **[confirmed problem] `#224 CreateRepulsivePoint` takes `float, float` for args 1 and 2, NOT `int, int`**
   - **Docs & Tool:** [notes/scripts.md:210](/home/max/Projects/RobinHood/notes/scripts.md#L210) states floats appear *only* in `#19, #21, #35, #57/#70/#71, #213`; [notes/natives.json](/home/max/Projects/RobinHood/notes/natives.json) (`index: 224`) and [tools/rhscript.py:606](/home/max/Projects/RobinHood/tools/rhscript.py#L606) declare `args = ['location', 'int', 'int', 'int']`.
   - **Evidence:** Across **159 / 159** call sites in the `.scb` files (e.g. `Emb01_FoA_EC.scb` `StartUp` quad `341`, `378`, `394`), args 1 and 2 are converted with `ITOF` (`0x18`) before `NATIVEPARAM` (`ITOF(30)`, `ITOF(10)`). `0x57adf0` passes them unmodified to `0x4ec910(level, loc, f1, f2, flags)` → `0x520b60`.
2. **[confirmed problem] `#178 WinBlazon`, `#179 LoseBlazon`, and `#223 IsBlazonWon` take an `actor`/`object` pointer, NOT `int`**
   - **Docs & Tool:** [notes/natives.json](/home/max/Projects/RobinHood/notes/natives.json) (`indices 178, 179, 223`), [notes/scripts.md:396-397,441](/home/max/Projects/RobinHood/notes/scripts.md#L396-L397), and [tools/rhscript.py:560-561,605](/home/max/Projects/RobinHood/tools/rhscript.py#L560-L561) declare `args = ['int']` for all three.
   - **Evidence:** Disassembly of `0x5795c0` (`#178`), `0x5796d0` (`#179`), and `0x579730` (`#223`) shows all three dereference `arg0` directly as a pointer (`BYTE PTR [eax+0x12]` active/won flag and `WORD PTR [eax+0xae]` blazon index; error text `"the blazon pointer was null!"`). In `Str03_Yor_MK.scb` (e.g. quad `610..616`), scripts obtain the handle via `GetActor(285)` and pass it into `CheckZone` → `IsBlazonWon` / `WinBlazon`. Treating the parameter as an `int` would dereference an integer as a pointer.
3. **[confirmed problem] `#201 GetBeamMe` returns `pc` (`actor`), NOT `location`**
   - **Docs & Tool:** [notes/natives.json](/home/max/Projects/RobinHood/notes/natives.json) (`index: 201`), [notes/scripts.md:419](/home/max/Projects/RobinHood/notes/scripts.md#L419), and [tools/rhscript.py:583](/home/max/Projects/RobinHood/tools/rhscript.py#L583) declare `returns = 'location'`.
   - **Evidence:** Disassembly of `0x571610` (`#201`) shows it bounds-checks `arg0 < [edx+0x4a4c]` (`"non existing beam-me"`), loops over `[edx+0x493c]` (the PC actor list) matching `WORD PTR [eax+0x4ea] == arg0`, and returns `eax` (the **PC actor pointer**, paired with `#175 SetBeamMeLocation(int, location)` at `0x579000` which sets that PC's position/layer/area).
4. **[confirmed problem] `notes/scripts.md` inaccuracies on `source_path`, `ret_size`, and `RETURNV` frame bookkeeping**
   - **Docs:** [notes/scripts.md:30](/home/max/Projects/RobinHood/notes/scripts.md#L30) states `source_path` is `always "C:\DOCUME~1\ECoste\LOCALS~1\Temp\\script.scs"`. **6** distinct paths occur across the 39 `.scb` files (`ECoste`, `VLALYM~1.ROO`, `PARISO~1.ROO`, `STENGE~1.ROO`, `UROCKI~1.000`, `Kuppe`).
   - **Docs:** [notes/scripts.md:44](/home/max/Projects/RobinHood/notes/scripts.md#L44) states `ret_size` is `4 if function returns a value (RETURN a present), else 0`. In fact, hundreds of empty event handlers (`Initialize`, `EnterZone`, `ExitZone`, `ActivatedBy*`) have `ret_size == 4` without any `RETURNV` (`0x07`) opcode because `ret_size` reflects the declared return type (`int`/`bool`).
   - **Docs:** [notes/scripts.md:518](/home/max/Projects/RobinHood/notes/scripts.md#L518) states `RETURNV writes the top frame's +4`. Disassembly of `0x634e7b..0x634e97` shows `RETURNV` walks the call stack (`[esi+0x14]`) to write the **caller frame's `+0x4`** directly (plus `VMCore+0x2c`) before popping the top frame; `GETRETURN` (`0x63512b`) then reads the current top frame's `+0x4`.
5. **[possible problem] Stale `_NAT[158]` entry in `tools/rhscript.py`**
   - [tools/rhscript.py:250](/home/max/Projects/RobinHood/tools/rhscript.py#L250) still lists `_NAT[158]` as `'IsAnyCharacterInside'`, whereas `_SIG[158]` (line [540](/home/max/Projects/RobinHood/tools/rhscript.py#L540)) and `notes/natives.json` list `'GetFirstActorInSector'` (confirmed by `0x571ea0`, which returns the first actor pointer in the sector or `0`). Since `native_name()` prefers `_SIG`, `disasm` output is unaffected, but the internal table is inconsistent.
6. **[confirmed OK]** All 48 opcode layouts, storage bits (`G/H/S/T`), `PARAM`/`CALL`/`GETPARAM` counts (`f3 - f2 = 4 * nparams`), `BEGINFUNC` sizes (`f4, f5`), the unused-opcode list, and the remaining inferred native names checked (`#8`, `#9`, `#25`–`#28`, `#47`, `#64`, `#66`, `#92`, `#98`, `#102`, `#108`, `#119`–`#122`, `#136`, `#147`–`#151`, `#162`, `#170`, `#175`, `#182`–`#189`, `#191`, `#199`–`#200`, `#202`, `#211`–`#212`, `#215`, `#232`, `#234`, `#241`, `#244`–`#246`, `#249`, `#251`, `#260`, `#264`) match `Game.exe` and `.scb` call sites.

---

## 3. Rust Engine Parsers vs Python Tools (`engine/` vs `tools/rhlevel.py`)

- **Check tool:** [rust_compare](/home/max/Projects/RobinHood/review/round2-scripts/rust_compare/src/main.rs) + [compare_rust_py.py](/home/max/Projects/RobinHood/review/round2-scripts/compare_rust_py.py)
- **Test runs:**
  - `cargo test` in `engine/`: **25 passed; 0 failed**.
  - `cargo run --release --bin rhviewer -- Emb01_FoA_EC --screenshot ...` and `H01_Lin_VL --screenshot ...`: rendered `1280×720` PNGs cleanly (`0` warnings).
  - `Scene::load` across all **39** missions (via `rust_compare`): **0** warnings.
- **Scope compared:** `1` `profile.cpf`, all **9** `.rhp` levels, and all **39** `.rhm` missions (`3,613` `SCOT`/`TOTO`/`OILE`/`BORG`/`BOOM` actors).

### Findings

1. **[confirmed OK — full agreement on geometry, counts, and actor placements]**
   - `profile.cpf` (`10` PCs, `68` soldiers, `24` civilians), all `9` `.rhp` levels (`proto_id`, `forest`, `layers`, `areas`, `holes`, `nodes`, `edges`, `obstacles`, `bonds`, `elements`, `buildings`, `patches`), and all `39` `.rhm` missions (`proto_id`, `mode`, `level`, `number`, `patches`, `heroes`, `bonuses`, `paths`, `script_points`, `script_sectors`, and all `3,613` actor coordinates, facings, actions, walk areas, layers, types, `.rhs` stems, object names, `anim` IDs, `ally` flags, `path`, `path2`, `squad`, `script`, and `poly` lengths) match `tools/rhlevel.py` **100%**, with only two intentional representation differences:
     - `target` (`BOOM`) `action`: Rust `Actor.action` stores `0` (`u32`) while Python stores `None` (`478` targets; `BOOM` uses `anim`, not `action`).
     - `civilian` `class_code`: Rust stores `Some("")` for civilians whose 4-byte code in `profile.cpf` is all NUL (`17` actor instances across `8` missions), while Python stores `None`.
2. **[confirmed problem] Rust parser doc/type carry-overs from `notes/levels.md` & round 1**
   - [engine/src/formats/level.rs:203](/home/max/Projects/RobinHood/engine/src/formats/level.rs#L203): doc comment on `Bond` says `Connection between walk areas ('007 ')`; as shown in §1.1, `007 ` connects `WOAW.obstacles` (`sight_area`s), not walk areas.
   - [engine/src/formats/mission.rs:20](/home/max/Projects/RobinHood/engine/src/formats/mission.rs#L20): `HeroStart.c` (`sight_area`) is parsed as `u16` (`r.u16()?`) instead of `i16` (so `-1` / `0xFFFF` becomes `65535`, unlike `Actor`s in `actors.rs` which read `sight_area` as `s16`).
   - [engine/src/formats/rhs.rs:7](/home/max/Projects/RobinHood/engine/src/formats/rhs.rs#L7): header doc comment still says `u32 duration_ticks`, although lines [20-22](/home/max/Projects/RobinHood/engine/src/formats/rhs.rs#L20-L22) correctly parse `duration: u16` and `extra: i16`.
   - `Level::parse` and `Mission::parse` do not validate `chunk.version` (same as `rhlevel.py`, whereas `Game.exe` treats version mismatch as fatal).

---

## 4. Prioritized List of Fixes

1. **[P0 — Scripting / VM type bug]** Fix `#178 WinBlazon`, `#179 LoseBlazon`, and `#223 IsBlazonWon` arg type from `int` to `actor` (or `object`) in [tools/rhscript.py](/home/max/Projects/RobinHood/tools/rhscript.py#L560-L561), [notes/natives.json](/home/max/Projects/RobinHood/notes/natives.json), and [notes/scripts.md](/home/max/Projects/RobinHood/notes/scripts.md#L396-L397). Passing an integer instead of a handle will crash a VM implementation.
2. **[P0 — Scripting / VM type bug]** Fix `#224 CreateRepulsivePoint` arg types from `location,int,int,int` to `location,float,float,int` in [tools/rhscript.py:606](/home/max/Projects/RobinHood/tools/rhscript.py#L606), [notes/natives.json](/home/max/Projects/RobinHood/notes/natives.json), and [notes/scripts.md:210,442](/home/max/Projects/RobinHood/notes/scripts.md#L210).
3. **[P0 — Scripting / VM type bug]** Fix `#201 GetBeamMe` return type from `location` to `pc` in [tools/rhscript.py:583](/home/max/Projects/RobinHood/tools/rhscript.py#L583), [notes/natives.json](/home/max/Projects/RobinHood/notes/natives.json), and [notes/scripts.md:419](/home/max/Projects/RobinHood/notes/scripts.md#L419).
4. **[P1 — Level semantics bug]** Fix `007 ` ("bond info") documentation and comments (`WOAW` sight-obstacle connections, not walk-area connections) in [notes/levels.md:68](/home/max/Projects/RobinHood/notes/levels.md#L68), [tools/rhlevel.py:212](/home/max/Projects/RobinHood/tools/rhlevel.py#L212), and [engine/src/formats/level.rs:203](/home/max/Projects/RobinHood/engine/src/formats/level.rs#L203).
5. **[P1 — Level field-order bug]** Swap `layer` and `area` in `door` documentation and comments (`(x, y, area, layer)`) in [notes/levels.md:113-114](/home/max/Projects/RobinHood/notes/levels.md#L113-L114) and [tools/rhlevel.py:129,131](/home/max/Projects/RobinHood/tools/rhlevel.py#L129-L131).
6. **[P1 — Level index bug]** Update `PPPP` `jump_end` trailing `u16` from `area` to `zone` (jump-zone index `0..nZones-1`) in [notes/levels.md:133](/home/max/Projects/RobinHood/notes/levels.md#L133) and [tools/rhlevel.py:313](/home/max/Projects/RobinHood/tools/rhlevel.py#L313).
7. **[P1 — Level docs & resolved unknowns]** Update [notes/levels.md](/home/max/Projects/RobinHood/notes/levels.md) for: `BORG.path2` (`2,152` are `-1`, `311` valid), `BORG.squad` count (`63`, not `59`), `SCOT.last` (`0` in `26/39` missions), `TUPO` `cells_on/off` (not `(layer, area)`), `TING` `WOAW` (no leading `areas[]`), `STAT` `(area + holes)` index space, `sight_area` → `WOAW.obstacles`, and `CAVE` (`len == FARM(kind!=0)`, `actorIdx` → `engine+0x48dc`).
8. **[P2 — Minor docs & consistency]** Update [notes/scripts.md](/home/max/Projects/RobinHood/notes/scripts.md) (`source_path` has `6` hosts, `ret_size` vs empty handlers, `RETURNV` writes caller frame `+0x4`), sync `_NAT[158]` in [tools/rhscript.py:250](/home/max/Projects/RobinHood/tools/rhscript.py#L250), make `HeroStart.c` `i16` in [engine/src/formats/mission.rs:20](/home/max/Projects/RobinHood/engine/src/formats/mission.rs#L20), and update the doc comment in [engine/src/formats/rhs.rs:7](/home/max/Projects/RobinHood/engine/src/formats/rhs.rs#L7).
