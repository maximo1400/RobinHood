# Round 4 Independent Review — Script Runtime, Pathfinding & Movement, Text & Audio

Independent verification of Round 4 documentation and implementations across [NOTES.md](/home/max/Projects/RobinHood/NOTES.md), [notes/script-runtime.md](/home/max/Projects/RobinHood/notes/script-runtime.md), [notes/movement.md](/home/max/Projects/RobinHood/notes/movement.md), [notes/text-ui.md](/home/max/Projects/RobinHood/notes/text-ui.md), [notes/audio.md](/home/max/Projects/RobinHood/notes/audio.md), [notes/natives.json](/home/max/Projects/RobinHood/notes/natives.json), and `engine/src/{script,nav,orders,text,audio,formats}/` against all original data files and `game/Game.exe` (read-only x86/PE disassembly).

All throwaway verification tools live under [review/round4-scripts/](/home/max/Projects/RobinHood/review/round4-scripts/). No files in `game/`, `tools/`, `notes/` (other than creating [notes/movement.md](/home/max/Projects/RobinHood/notes/movement.md)), or `engine/` were edited. Baseline `cargo test` in `engine/` passed **48 / 48** prior to parallel `ai` edits by another agent (during final review runs, `engine/` was mid-edit on `crate::ai`).

---

## 1. Script Runtime (`engine/src/script/`, `notes/script-runtime.md`, `notes/natives.json`)

- **Check scripts:** [check_scripts_runtime.py](/home/max/Projects/RobinHood/review/round4-scripts/check_scripts_runtime.py), [check_218_more.py](/home/max/Projects/RobinHood/review/round4-scripts/check_218_more.py), [disasm_batch.py](/home/max/Projects/RobinHood/review/round4-scripts/disasm_batch.py)
- **Counts verified:**
  - **39 / 39** mission `.scb` scripts checked statically for `GetActor`, `GetLocation`, `GetPatch`, `GetGate`, `GetPath`, typed native arguments, and `.red` text/dialog/objective indices.
  - **0** out-of-bounds static constants passed to `GetActor`, `GetLocation`, `GetPatch`, `GetGate`, or `GetPath`.
  - **0** `Location`-for-`Zone` handle mismatches.
  - **7,744** static `GetActor(const)` -> typed-native call sites checked: **7,705** matched `natives.json` types cleanly; **37** were `#218 AddAsSubordinate` / `#219 RemoveAllSubordinates` on `Civilian`s; the only other `2` (`Str02_Der_MP` `StartUp` quads `41`/`45`, `#140`/`#177` seeing `Element 0`) come from a `0..GetNumberOfActors` loop guarded at runtime by `IsActorSoldier`.
  - **30** missions use constant `#202`/`#203` popup IDs, **13** use constant `#41` dialog IDs, and **38** use constant `#26`/`#27` objective IDs: **0** out-of-range indices against their mapped `.red` files.

### Findings

1. **[confirmed OK] `GetActor` (`#3`) and sibling index spaces (`GetLocation`, `GetPatch`, `GetGate`, `GetPath`)**
   - **Docs & Engine:** [notes/script-runtime.md:9-48](/home/max/Projects/RobinHood/notes/script-runtime.md#L9-L48), [engine/src/script/world.rs](/home/max/Projects/RobinHood/engine/src/script/world.rs).
   - **Evidence:** Disassembly of `Game.exe` `0x571590` (`GetActor`, reading `0x6c0f34` then `engine+0x497c`), `0x5714f0` (`GetLocation`, reading `[ecx+0x4200]` points then sectors), `0x571700` (`GetPatch`), `0x5716a0` (`GetGate`), and `0x571780` (`GetPath`) confirms the documented `FLIM -> TUPO -> POUF -> BOYZ (OILE, TOTO, BORG, BOOM) -> ZORG -> SKRO -> TING -> SCOT` actor order and `GULP` point-then-sector order. Across all `7,744` static typed-actor call sites in the `39` `.scb` files, **0** genuine actor-kind errors occur outside `#218`/`#219`.

2. **[confirmed problem] `#218 AddAsSubordinate` and `#219 RemoveAllSubordinates` accept `npc` (not `soldier`), and `#218` has an argument-order conflict**
   - **Docs & Engine:** [notes/natives.json:3373-3395](/home/max/Projects/RobinHood/notes/natives.json#L3373-L3395), [notes/scripts.md:436-437](/home/max/Projects/RobinHood/notes/scripts.md#L436-L437), [notes/script-runtime.md:30](/home/max/Projects/RobinHood/notes/script-runtime.md#L30), [engine/src/script/host.rs:600-608](/home/max/Projects/RobinHood/engine/src/script/host.rs#L600-L608).
   - **Evidence (type mask):** Disassembly of `0x57aa70` (`#218`, at `0x57aaa3..0x57aaa9` and `0x57ab57..0x57ab5d`) and `0x57acc0` (`#219`, at `0x57aced..0x57acf3`) shows `Game.exe` checks `([actor+4] & 0xf) == 4` (**`npc`**, covering soldiers AND civilians), rejecting only non-NPCs (`"Trying to AddAsSubordinate with non-NPC as subordinate"`, `"non-NPC as chief"`, `"Trying to RemoveAllSubordinates with non-NPC as chief"`). Shipped scripts intentionally pass civilians in `H03_Der_MK` (`VPPJ`, `VPGL`, `VPSK`, `VPGG`, `VPSN`), `H07_Not_MK` (`CVCH`, `CVPW`, `CVPM`), `S05_Yrk_EC` (`CVCH`, `CVRW`), and `Emb02_FoC_MK` (`CVTC`, `#219`). `natives.json` (`soldier`) is too narrow.
   - **Evidence (argument order):** Comparing `#97` (`0x405ac0` -> `0x571de0`) and `#218` (`0x406e20` -> `0x57aa70`) confirms `NATIVEPARAM` pushes left-to-right (`arg0` at `[esp+4]`, `arg1` at `[esp+8]`). Inside `0x57aa70`:
     - `ebx` (`[esp+0xc]`, **`arg0`**) is checked with `"invalid subordinate"` / `"non-NPC as subordinate"` (`0x57aa85..0x57aaad`, though `0x57ab0a` copy-pasted `"chief who is himself in a patrol"` on `ebx+0x7a0`), and
     - `esi` (`[esp+0x14]`, **`arg1`**) is checked with `"invalid chief"` / `"non-NPC as chief"`, after which `0x57abeb` (`mov [esi+0x31c], ebx`) appends **`arg0` (`ebx`)** to **`arg1` (`esi`)'s** subordinate list.
     - Paradoxically, Spellbound's `.scb` scripts themselves pass `(chief, subordinate)`: e.g. `H01_Lin_VL` `StartUp` `q[772..774]` passes `arg0 = 71 (SergentArchers / SDOF)` six times with six distinct `arg1` soldiers (`[68..70, 72..74]`), `H03_Der_MK` passes `arg0 = 23 (VPPJ Prince Jean)` six times, and `H07_Not_MK` calls `AddAsSubordinate(66, 68)` paired with `RemoveAllSubordinates(66)`. So [engine/src/script/host.rs:601](/home/max/Projects/RobinHood/engine/src/script/host.rs#L601) (`(c, s) = (h(0), h(1))`) matches the script writers' intent rather than `Game.exe`'s swapped `(subordinate, chief)` C++ implementation.

3. **[confirmed problem] `#229 ConfiscateMoney` claim in `notes/script-runtime.md` is wrong; root cause is `#97 IsCharacterInside` + a script bug in `Tac03`/`Tac21`**
   - **Docs & Engine:** [notes/script-runtime.md:30-31](/home/max/Projects/RobinHood/notes/script-runtime.md#L30-L31) and [engine/src/script/tests.rs:92-93](/home/max/Projects/RobinHood/engine/src/script/tests.rs#L92-L93) claim `#229 ConfiscateMoney`'s `natives.json` type (`human`) is "narrower than what scripts pass" (`Target`).
   - **Evidence:** Disassembly of `0x5729a0` (`#229`, lines `0x5729cd..0x5729da`) shows `Game.exe` explicitly tests `([esi+4] & 7) == 4` (**`human`**) and logs `"Script Error: Trying to confiscate money of non-human."` before clearing money at `[esi+0x4f0]` for non-PC humans. Thus `natives.json` (`human`) is **exact**.
   - **Real cause:** In `Tac03_FoC_MP` (`StartUp` `q[93..97]`) and `Tac21_FoB_EC`, `tuage(zone)` loops over `0..GetNumberOfActors()` calling `#97 IsCharacterInside(actor, zone)` without checking `IsActorCharacter`, then calls `ConfiscateMoney(actor)` on non-PCs. Disassembly of `0x571de0` (`#97`) shows it only rejects `type & 3 == 3` objects and tests layer/area/poly containment (`0x57ff00` -> `0x4626e0`), allowing active `BOOM` (`type & 3 == 1`) traps inside `GULP` sectors (`buches_b1..b3` in `Tac03`; `cible_merry_men05`, `buches_b2..b3`, `rocher_b1` in `Tac21`) to pass `IsCharacterInside` and hit `ConfiscateMoney` with `Target`. Note also that [engine/src/script/host.rs:396-402](/home/max/Projects/RobinHood/engine/src/script/host.rs#L396-L402) omits `Game.exe`'s `layer` and `area.id == sector.id` checks inside `0x57ff00`/`0x4626e0`.

4. **[confirmed OK] Popup IDs (`#202`/`#203`) are `.red` hint indices (with inferred mission->`.red` table)**
   - **Docs & Engine:** [notes/script-runtime.md:93-98](/home/max/Projects/RobinHood/notes/script-runtime.md#L93-L98), [engine/src/text/mod.rs:513-557](/home/max/Projects/RobinHood/engine/src/text/mod.rs#L513-L557).
   - **Evidence:** Disassembly of `0x579f30` (`#202`) -> `0x53a0b0` -> `0x53a4c0` -> `0x53a660` (`0x53a703`: `mov eax, [esi+0x18]` -> `call 0x6009e0`) confirms `popup_id` indexes the mission `.red`'s hint array (`hints[id].text_id`). Checking all `39` missions via [check_scripts_runtime.py](/home/max/Projects/RobinHood/review/round4-scripts/check_scripts_runtime.py) shows **0** out-of-range constant popup IDs across all **30** missions that use `#202`/`#203` (e.g. `H01` `[0..22]` vs `23`, `sherwood` `[0..36]` vs `37`, `Tac21` `[0..4]` vs `5`), **0** OOB dialog IDs across **13** missions, and **0** OOB objective IDs across **38** missions. The prefix table `mission_to_red_code` remains **inferred** (39/39 fit, `18` unused defense/extra/intro `.red` files remain outside the `.scb` set).

---

## 2. Pathfinding & Movement (`engine/src/nav.rs`, `engine/src/orders.rs`, `engine/src/main.rs`, `notes/movement.md`)

- **Check tool:** [review/round4-scripts/nav_audit/src/main.rs](/home/max/Projects/RobinHood/review/round4-scripts/nav_audit/src/main.rs) (`cargo run --release`) + visual renders [h01_order.png](/home/max/Projects/RobinHood/review/round4-scripts/h01_order.png) and [emb01_order.png](/home/max/Projects/RobinHood/review/round4-scripts/emb01_order.png).
- **Counts verified across all 9 `.rhp` levels:**
  - **0 / 31,094** directed `STAT` adjacency edges fail `segment_free(..., (5.0, 3.0))`.
  - **4,498 / 4,500** random free same-area point pairs (`500` per level) returned valid paths (`2` failures, both in `york` area `0`).
  - **5,105 / 5,105** random link-reachable cross-area pairs returned valid paths.
  - **3,328 / 3,328** random link-unreachable cross-area pairs returned `None` (`0` unexpected paths).
  - **0** polygon boundary exits (`poly_fail=0`) and **0** swept-box `(5.0, 3.0)` segment violations (`half_fail=0`) across all `9,603` sampled paths.
  - **0** non-free `group_targets` points across all areas; **0** `Jump` endpoints outside their area polygons.

### Findings

1. **[confirmed OK] `STAT` graph geometry, swept-box visibility, cross-area linking, and `Game.exe` movement constants**
   - **Evidence:** `Game.exe` `0x556b85` confirms `CELL = 64.0f` (`0x42800000`), and `0x5b8ac7..0x5b8ae2` confirms turning factor `0.6f` (`[0x679e40]`) and floor `0.7f` (`0x3f333333`) for misaligned headings. Every sampled path across all 9 levels stays strictly inside its walk areas and uses only valid `Door`/`BuildingDoor`/`Lift`/`Jump` transitions (`0` polygon or half-box failures).
   - **Note on the 2 `york` same-area `None` results:** Both sampled `(269.0, 937.0)` in `york` area `0`. Inspecting `york.rhp` `STAT` layer `0` area `0` shows outer wall vertices `v[74..76] = (227,867)-(242,915)-(335,947)` pass within `~1.4` px of overlapping `hole[18]` / `hole[21]`, enclosing a genuine disconnected 2-waypoint pocket (`wps [176, 177]`) unreachable with `half = (5, 3)` from the other `530` connected waypoints of area `0`.

2. **[unverifiable / minor observations] Clean-room inferences & stale test exception**
   - **`Croisement02` test note:** [engine/src/nav.rs:961](/home/max/Projects/RobinHood/engine/src/nav.rs#L961) still checks `assert!(!nav.links.is_empty() || name == "Croisement02");`, even though `Croisement02` has `4` `Jump` links (`1` `Jump(0)`, `3` `Jump(1)`).
   - **Inferred parts:** Hero turn rate (`1/16` step/tick in `orders.rs:142`), `SPEED = 1.0`, `switch_holes` assumed always passable, and `LINK_PENALTY = 16.0` remain clean-room designs (accurate against observed behavior, exact turn-rate instruction in `Game.exe` not located).

---

## 3. Text, UI & Audio (`engine/src/text/`, `engine/src/audio/`, `engine/src/formats/{sres,bfn,red,fxg,loud}.rs`, `notes/text-ui.md`, `notes/audio.md`)

- **Check script:** [check_text_audio.py](/home/max/Projects/RobinHood/review/round4-scripts/check_text_audio.py)
- **Counts verified:**
  - `2,088` `.wav` files + `8` `.sfk` files across `game/`, `0` unknown codecs.
  - `DEFAULT.RES`: `292` entries (`79` `CUR ` / `101` frames, `54` `BTTN`, `52` `PICC` incl. `0x10b` `5× 120×160`, `77` `PIC `, `26` `RDO `, `2` `TEXT`, `1` `NPTF`, `1` `SLID`, `1,134` images; `13` HUD frame slot images); `Level.res`: `508` entries (`317` `TEXT`, `160` `PIC `, `31` `WAVE`; total `1,294` images across `DEFAULT.RES` + `Level.res`); `actors.res`: `34` entries (`2` identical copies).
  - `10` `.bfn` files (`161`–`162` glyphs) + `dialog.fnt`, `16` `.tfn` files, `20` lines in `manager.cfg`.
  - `57` `.red` briefing files, `Robin Hood.fxg` (`417` nodes, `50` groups, `367` samples), `menu.fxg` (`12` nodes, `4` groups, `8` samples), `119` `LOUD` sources (`72` unique `snd_NNN.wav`), `21` `DATA/Musics/*.wav` tracks.

### Findings

1. **[confirmed OK] `.red` -> `Level.res` IDs & `Dialogues/*.wav` resolution**
   - **Evidence:** All `57 / 57` `RHLevel*.red` files resolve every `title`, `picture`, `dialogs` (`TEXT`, `WAVE`, `SPEAKERS`), `hints`, `victory`, `defeat`, and `objectives` ID against `2047/data/Text/Level.res`, and all `166` `Dialogues/*.wav` references exist case-insensitively (`RHLevelSD.red` references lowercase `robin.wav` vs `Robin.wav` on disk).

2. **[confirmed problem] Three inventory errors in `notes/audio.md` §1 table**
   - **Docs:** [notes/audio.md:17,20,25](/home/max/Projects/RobinHood/notes/audio.md#L17).
   - **Evidence (`Menu/fx_*.wav`):** Disk contains **`8`** files in `game/DATA/Sounds/Menu/` (`fx_0003, 0004, 0012, 0013, 0021, 0022, 0043, 0044`), matching `menu.fxg` (`notes/audio.md:33`), NOT `4` (`notes/audio.md:17`).
   - **Evidence (`jingle_01..08.wav`):** Checking Ogg Vorbis headers shows **`3` are mono** and **`5` are stereo**, NOT `8` stereo (`notes/audio.md:20`).
   - **Evidence (`2047/data/Text/Dialogues/*.wav`):** Disk contains **`166`** files, NOT `170` (`notes/audio.md:25`).

3. **[confirmed OK] `.fxg`, `LOUD` ambients, and music mapping**
   - **Evidence:** `Robin Hood.fxg` (`367 / 367` `DATA/Sounds/fx_*.wav`) and `menu.fxg` (`8 / 8` `DATA/Sounds/Menu/fx_*.wav`) have `0` missing files; `119 / 119` `LOUD` sources (`72 / 72` unique `snd_NNN.wav`, incl. `2` `(0,0,0)` periodic sources in `leicester` and `lincoln`) resolve cleanly. `level_music_name` ([engine/src/audio/mod.rs:495-516](/home/max/Projects/RobinHood/engine/src/audio/mod.rs#L495-L516)) maps `39 / 39` missions to valid tracks in `DATA/Musics/` (note: `Cross_Tact` and the `Cast_*`/`Cross_Alarm`/`Cross_Fight`/`Menu`/`Mission_*`/`The_Last_Dance` tracks are not assigned by `level_music_name`; `actors.res` stores `1,821` `Expressions\...` paths that require remapping to `Exclamations\` if loaded).

4. **[minor precision] `.bfn` space glyph overlap & `mission_to_red_code`**
   - **Evidence:** [notes/text-ui.md:14](/home/max/Projects/RobinHood/notes/text-ui.md#L14) says "several fonts map `' '` to `x=0` overlapping `'!'`"; raw headers confirm `6` `.bfn` fonts put `' '` and `'!'` at `x=0` with nonzero width, `Title.bfn` puts `' '` at `x=0, w=0` (`'!'` `x=0, w=7`), while `InfoScroll.bfn` / `tooltips.bfn` put `'!'` at `x=16` and `ShortBriefingInactive.bfn` puts `' '` at `x=75`. Synthesizing `' '` as blank advance handles all variants safely.

---

## 4. Prioritized List of Fixes

1. **[P1 — Native metadata & VM type bug]** Fix `#218 AddAsSubordinate` and `#219 RemoveAllSubordinates` arg kinds from `soldier` to `npc` in [notes/natives.json:3373-3395](/home/max/Projects/RobinHood/notes/natives.json#L3373-L3395) and [notes/scripts.md:436-437](/home/max/Projects/RobinHood/notes/scripts.md#L436-L437), and document the `Game.exe` (`0x57aa70`, `(subordinate, chief)`) vs shipped `.scb` script (`(chief, subordinate)`) parameter swap ([engine/src/script/host.rs:601](/home/max/Projects/RobinHood/engine/src/script/host.rs#L601) intentionally matches the `.scb` scripts).
2. **[P1 — Misdiagnosis in script-runtime docs & tests]** Fix the `#229 ConfiscateMoney` note in [notes/script-runtime.md:31](/home/max/Projects/RobinHood/notes/script-runtime.md#L31) and [engine/src/script/tests.rs:92-93](/home/max/Projects/RobinHood/engine/src/script/tests.rs#L92-L93): `#229` really requires `human` (`0x5729a0`), and the `Target` mismatches in `Tac03`/`Tac21` happen because `#97 IsCharacterInside` (`0x571de0`) passes `BOOM` traps (`type & 3 == 1`) in `tuage` when `layer`/`area.id` match. Also consider matching `Game.exe` `0x57ff00` `layer` and `area.id == sector.id` filters in `#97` ([engine/src/script/host.rs:396-402](/home/max/Projects/RobinHood/engine/src/script/host.rs#L396-L402)).
3. **[P2 — Audio documentation]** Fix the three table errors in [notes/audio.md:17,20,25](/home/max/Projects/RobinHood/notes/audio.md#L17): `DATA/Sounds/Menu/fx_*.wav` count `4` -> `8`, `DATA/Sounds/jingle_*` `8 stereo` -> `3 mono + 5 stereo`, and `2047/data/Text/Dialogues/*.wav` count `170` -> `166`.
4. **[P2 — Minor cleanup]** Remove the obsolete `|| name == "Croisement02"` branch in [engine/src/nav.rs:961](/home/max/Projects/RobinHood/engine/src/nav.rs#L961) (it has `4` `Jump` links) and link [notes/movement.md](/home/max/Projects/RobinHood/notes/movement.md) from [NOTES.md](/home/max/Projects/RobinHood/NOTES.md).
