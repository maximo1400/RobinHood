# Round 8 Independent Review

Scope: independent verification of Rounds 5–8 claims and engine subsystems ([NOTES.md](file:///home/max/Projects/RobinHood/NOTES.md#L1-L141), [notes/ai.md](file:///home/max/Projects/RobinHood/notes/ai.md), [notes/actions.md](file:///home/max/Projects/RobinHood/notes/actions.md), [notes/campaign.md](file:///home/max/Projects/RobinHood/notes/campaign.md), [notes/game-flow.md](file:///home/max/Projects/RobinHood/notes/game-flow.md), [notes/world-objects.md](file:///home/max/Projects/RobinHood/notes/world-objects.md), [notes/barks.md](file:///home/max/Projects/RobinHood/notes/barks.md), [notes/keys.md](file:///home/max/Projects/RobinHood/notes/keys.md), [notes/save-format.md](file:///home/max/Projects/RobinHood/notes/save-format.md), [notes/script-runtime.md](file:///home/max/Projects/RobinHood/notes/script-runtime.md)), cross-checked against `game/` assets, `game/Game.exe` disassembly (`pe_disasm.py` / `disasm_batch.py`), `cargo test --release`, headless `rhviewer`, and save corruption testing. Throwaway verification tools live in [review/round8-scripts/](file:///home/max/Projects/RobinHood/review/round8-scripts).

---

## 1. Data Claims Verification (Rounds 5–8)

### `profile.cpf` Section 1 Sword Records — **Confirmed** (with engine lookup bug + 1 minor doc omission)
* **Evidence (`verify_all.out`, `Game.exe` disassembly):**
  * Section 1 contains `27 × 348`-byte records ending at `0x24b8`. All strike slots have `unk == 2`.
  * Spot-checked values match `profile.cpf` bytes:
    * `Sword[1] (Robin)`: header `(25, 50, 70, 150, 0, 0, 0, 0, 0, 0, 0)`, `damages=[20, 50, 100, 40, 40, 40, 40, 30, 30, 0]`, `kos=[0; 10]`, `rmax=[65, 70, 55, 60, 60, 60, 60, 60, 60, 0]`.
    * `Sword[2] (RobinTown)`: `kos=[20, 30, 150, 50, 50, 60, 60, 60, 60, 0]`, `dmgs=[0, 0, 30, 10, 10, 30, 30, 35, 35, 0]`.
    * `Sword[15] (Sword soldier)` and `Sword[16] (Officer)` match recorded offsets and damage/parry fields.
  * `Game.exe` `0x568e00`, `0x47e7d0`, `0x5c1b70`, and jump table `0x4820e0` / `0x48212c` confirm the 9-way strike anim mapping (`67..75 -> slots 0, 1, 4, 3, 8, 7, 6, 5, 2`) and key-tick hit resolution (`0x5b7720`).
  * **Important `Game.exe` data quirk:** `SD[51] Crossbowman05` has `sword@+36 = 27`, which is an out-of-bounds index for the 27-entry sword table `[0..26]` (also unguarded in `Game.exe` `0x56d28d`).
* **Discrepancy (`engine` & `notes/actions.md`):**
  * `[P1]` [stats.rs:120-128](file:///home/max/Projects/RobinHood/engine/src/actions/stats.rs#L120-L128) (`soldier()` and `soldier_sword()`) looks up section-4 records by `.rhs` stem (`rhs.eq_ignore_ascii_case`), taking the first match. This shadows the 7 `"Mechant"` variants `SD[45..51]` (`Guard A05`, `Soldier A05`, `Archer05`, `Officer05`, `Soldier B05`, `Guard B05`, `Crossbowman05` — used 48 times in `.rhm` files, with `-10` HP and distinct sword indices `21..27`) as well as HP variants `Knight02` (`SD[54]`) and `Officer02` (`SD[65]`).
  * `notes/actions.md` overlooks `SD[43] MerryManStaff`, whose record has `sword@+36 = 11` (nonzero staff weapon slot).

### `RAIL` Waypoint Program Opcodes & Cart Speed `0x81` — **Confirmed** (doc corpus counts wrong)
* **Evidence (`verify_all.out`, `Game.exe` `0x410010` + jump table `0x41058c`):**
  * All 17 `RAIL` commands `0x00..=0x10` and their exact operand byte sizes are confirmed in `Game.exe` `0x410010`.
  * Across all 39 `.rhm` files: `op0=159, op1=35, op2=122, op3=2203, op4=3450, op5=104, op6=12, op7=370, op8=12, op9=111, op10=76, op11=364, op12=364, op13=101, op14=3, op15=2, op16=2`.
  * All 10 `TING` carts use `END` (`0x81`) blocks (`20` waypoints): waypoint `0/4` (`cmd_len=12`) encodes `0x81 <f32 speed>` (`5.0` on `Emb01_FoA_EC`, `Emb04_FoA_MP`, `Tac18_FoA_EC` with tail `0x0002`; `6.0` on the other 7 with tail `0x0001`) followed by `0x82 <f32 8.0>`; waypoint `3/4` (`cmd_len=5`) encodes `0x81 0.0`.
* **Wrong corpus counts in [notes/ai.md](file:///home/max/Projects/RobinHood/notes/ai.md#L40-L42):**
  * `notes/ai.md` claims `"2,868 programs; ... 285 probabilistic options; cond 1 ×217, cond 2 ×298. Path users: soldier path 2686, soldier path2 1466 (311 valid indices), civilians 465"`.
  * Actual `.rhm` corpus counts (`verify_all.out`): `2,859` non-cart programs (`2,879` total including 20 cart programs; `2,827` excluding `32` leftover non-`TING` `0x81` waypoints across 11 missions), `82` branch sets with `n_opts > 1`, `cond 1 = 225`, `cond 2 = 304`; total `BORG` actors = `2,463` (`715` with `sd_path`, `311` with `sd_path2 < n_rails`), total `OILE` civilians = `427` (`105` with `civ_path`). Both `2686` and `465` exceed the total `BORG`/`OILE` actor counts in the game.

### `NEUF` Bark Tables — **Confirmed**
* **Evidence (`verify_data.py`, `Game.exe` `0x5acd50`):**
  * `34` `actor*.dat` files parse byte-exact; `actors.res` is identical across both directories; all `1,362` referenced `.wav` paths exist (`0` missing). Confirmed in both static verification and engine unit test `audio::barks::tests::all_34_dat_files_parse_byte_exact_and_resolve_to_wavs`.

### Keyset `.cfg` Slot ↔ Action-Name Mapping — **Confirmed**
* **Evidence (`verify_data.py`, `Game.exe` `0x51eb20`/`0x51ebb0`/`0x51ebc0`/`0x51ec40`/`0x5cee0f`):**
  * Both `keyset1.cfg` and `keyset2.cfg` are `76` bytes with valid MD5 checksum of `"RHKeyConfig"` and format IDs `2` / `3`.
  * `28` active key slots (`0..27`) align 1:1 with `Level.res` `TEXT 0xF443B[151..178]`; trailing word `28` holds `0x3f`.

### `SKRO` / `TING` / `BUSH` / `NLIP` / `TUPO` / `POUF` Parsing Counts & Bounds — **Counts Confirmed, 2 Discrepancies**
* **Verified counts (`verify_all.out`, `check_details.py`):**
  * `TUPO = 80` across 9 `.rhp` files, `POUF = 349` across 39 `.rhm` files (`429` total; only `derby[6]` and `lincoln[9]` have `flags[0] != 0`).
  * `SKRO = 242` reported across `verify_all.out` (`action=190`, `dir=0` for all `242`; `235` with script, `scb_missions=242`, `sherwood=0`), plus `23` `SKRO`s in `Sherwood.rhm` matching `23/23` `sherwood.scb` `IsTaken` handlers (`check_details.py`).
  * `TING = 10` (`1` each in `Emb01_FoA_EC, Emb03_FoC_MP, Emb04_FoA_MP, Emb05_FoB_MP, Emb06_FoC_EC, Emb09_FoB_JMS, EmbTut_FoC_EC, Tac17_FoC_EC, Tac18_FoA_EC, Tac19_FoB_EC`).
  * `BUSH = 5,498` (`area` values `0..149`), `NLIP = 39` (`3..43` points, `shoot=0` `220` / `shoot=1` `227`).
* **Wrong claim in [notes/world-objects.md](file:///home/max/Projects/RobinHood/notes/world-objects.md):**
  * Claims `"23 in Sherwood.rhm which has no .scb"`. **False:** `game/DATA/Levels/sherwood.scb` exists and defines `IsTaken` handlers matching all `23/23` `Sherwood.rhm` `SKRO` records (`check_details.py`).
* **Patch `flags[0]` initialization in [patches.rs:76,292-294](file:///home/max/Projects/RobinHood/engine/src/world/patches.rs#L76) and `notes/world-objects.md`:**
  * Both treat `flags[0] != 0` as `initial_active = true` (`derby[6]`, `lincoln[9]`). In `Game.exe` (`0x54ec14`, `0x54f01e..0x54f027`, `0x550174`), patch structs initialize with `active = 0` (`[esi] = 0`) and write `!flags[0]` into `[esi+1]` as a re-activation guard; in `H03_Der_MK.scb`, script bytecode calls `ActivatePatch(6)` before `DeactivatePatch(6)`.

### Campaign Mission Table, Banners & Script `#218` — **Mostly Confirmed (minor doc gaps)**
* **Evidence (`verify_all.out`, `Game.exe` `0x566570`, `0x4539f0`, `0x4560d0`, `0x527ae0`, `0x526200`, `0x406e20` + `0x57aa70`):**
  * `profile.cpf` section 5 has `63` records (`end=0x7218`). `+0x38 == 0` appears only on `HQ (Sherwood)`, `HA (H01_Lin_VL)`, `SA (S01_Not_VL)`, `EY (SherwoodOutro)`. `level_change` (`+0x60..+0x62 != 0xff`) matches the documented transitions (`DA..DD`, `HD`, `HE`, `HI`, `AA..AC`, `EY`).
  * Turn resolution (`0x4539f0`), ambush/tactical ageing (`0x4560d0`), banner table (`0x527ae0` / jump table `0x527bd4`), and map button layout (`0x526200`) are confirmed.
  * Round 7 `#218 AddAsSubordinate` argument order `(chief, subordinate)` is **confirmed** via `0x406e20` and `0x57aa70`.
* **Minor doc inaccuracies:**
  * [notes/campaign.md](file:///home/max/Projects/RobinHood/notes/campaign.md) & `campaign.rs` state `team_range` (`u64s[0..2]`) is `(0, 0)` on missions with fixed heroes, whereas `HG` (`H07_Not_MK`) has `req_pcs = [6]` AND `team_range = (1, 5)`.
  * [notes/save-format.md](file:///home/max/Projects/RobinHood/notes/save-format.md) still documents `campaign.toml` `version = 1`, while the engine writes `CAMPAIGN_VERSION = 2`.

---

## 2. Behaviour Claims vs `.rhs` Evidence

All `.rhs` files referenced by the `102` entries of `profile.cpf` (`83` unique `.rhs` paths) were inspected ([verify_all.out](file:///home/max/Projects/RobinHood/review/round8-scripts/verify_all.out#L140-L1611), `check_details.py`):

| Anim Set | Characters Expected | Actual `.rhs` Presence & Frame/Key-Frame Evidence | Verdict |
|---|---|---|---|
| Strikes `67..75` | All PCs, combat soldiers, bosses | Present (`16` dirs) on all 10 PCs (`f=5..13`, `unk=3..10`, Tuck `75`: `f=31, unk=16, ticks=79`) and all combat soldiers/bosses (`Knight01` `f=6..14`, `unk=2..9`). Absent only on `PrinceJohn`, `sherif`, civilians. | **Confirmed** |
| Low strikes `59..66` | All PCs, combat soldiers, bosses | Present (`16` dirs, `f=6`, `unk=4`, `ticks=14`) on all 10 PCs and combat soldiers/bosses (`PrinceJohn`, `sherif`, civilians lack them). | **Confirmed** |
| Search `122`, `282` | Robin, Marian | Both `122` & `282` present on `RobinHood`, `RobinTown` (`f=14, unk=9, ticks=46` / `f=6, unk=5, ticks=31`) and `LadyMarian` (`f=12, unk=7, ticks=40` / `f=5, unk=4, ticks=26`). Soldiers/bosses have only `122` (except `MerryManBow`/`MerryManStaff` `1`-frame `f=1, unk=0` stubs; `Knight01`/`PrinceJohn`/`sherif` lack both). | **Confirmed** |
| Pickpocket `124` | Robin only | Present (`16` dirs, `f=6, unk=5, ticks=18`) ONLY on `RobinHood` and `RobinTown`. Absent on all other PCs, soldiers, civilians. | **Confirmed** |
| Carry hero `101`, `102` | Heroes & soldiers | Present on all 10 PCs (`101: f=8..10, unk=7..9, ticks=29..34`; `102: f=3..5, unk=2..4, ticks=6..9`) and all soldiers/bosses except `PrinceJohn` & `sherif`. | **Confirmed** |
| Carry victim `118`, `119`, `178` | Carried victims | Present (`118: f=5, unk=4, ticks=13`; `119: f=1, unk=0, ticks=2`; `178: f=5, unk=1\|4, ticks=13`) on 9/10 PCs, common soldiers, bosses (`Longchamp`, `PrinceJohn`, `Guisbourne`), and 4/5 civilians. **Absent** on `LittleJohn`, `Knight01/02/03`, `sherif`, `Mendicant`. | **Confirmed** (missing on heavyweight/VIP actors) |
| Punch `123` | Robin, Little John | Present (`f=8, unk=5, ticks=19`) ONLY on `RobinHood`, `RobinTown`, `LittleJohn` (plus soldiers/bosses; `MerryManBow`/`MerryManStaff`/`Trainer` have `1`-frame `f=1, unk=0` stubs). Absent on the other 7 PCs. | **Confirmed** |
| Hit/KO `40/41/44/49` | Combat targets | Present on all PCs and combat soldiers; absent on `sherif`, `Mendicant`, `Longchamp Dead`. In [actions/mod.rs:1531-1533](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L1531-L1533), `play()` returns `0` cleanly without panicking if missing. | **Safe fallback** |

### Gameplay Integration Bugs Found
* **`[P1]` [game.rs:572-586](file:///home/max/Projects/RobinHood/engine/src/game.rs#L572-L586) (`hero_health()`):** Still reads `s.health` from PC `profile.cpf` (`+0x92` AI forest visibility factor: Friar Tuck/Marian = `50`, Will Scarlet = `200`, others = `100`) instead of `actions.heroes[&h].health / max_health`, leaving HUD hero HP disconnected from combat damage.
* **`[P2]` [game.rs:645-649](file:///home/max/Projects/RobinHood/engine/src/game.rs#L645-L649) (`context_cursor()`):** Default left-click enemy hover checks `can_order(h, Order::Punch, v)`, which fails for the 7 PCs that lack anim `123` (`Tuck`, `Stuteley`, `Will`, `Marian`, `MerryMen`), returning `AttackRed` even when `Order::Sword` is available against an alerted enemy.

---

## 3. Engine Robustness & Save File Testing

### Unit & Integration Tests (`engine/`)
* **Command:** `cd engine && cargo test --release -- --test-threads=4`
* **Latest Result:** **124 passed, 0 failed, 0 ignored** (`122` in `src/lib.rs`, `2` in `src/main.rs`, `0` doctests, finished in `84.59s`). Compiler emitted 1 warning (`main.rs:1500` unused `mut canvas`).
  * *(Note: an earlier test run mid-review caught a transient failure in `climb::tests::ladder_up_and_down_plays_climb_anims` referencing non-existent `Soldier1.rhs`; another agent updated [climb.rs:526](file:///home/max/Projects/RobinHood/engine/src/climb.rs#L526) to `Archer00`, after which the full suite passed 124/124.)*

### Headless `rhviewer` Sweep (`review/round8-scripts/run_headless.py`)
* `--ui menu|select|options|saveload|map|team` (no mission): **6/6 OK** (`rc=0`, `386 KB–1.97 MB` `1280×720` PNGs, zero errors/warnings).
* `H01_Lin_VL --ui briefing|hud|pause|victory|defeat`: **5/5 OK** (`rc=0`, `1.84 MB–2.09 MB` `1280×720` PNGs, zero errors/warnings).
* All **39/39 missions** (`MISSION --skip-briefing --screenshot OUT --time 5`): **39/39 OK** (`rc=0`, `1.32 MB–2.36 MB` PNGs, zero panics, zero crashes, zero stderr warnings/errors/stubs — only normal `script @t: ObjectiveAdded / Popup / Speech` trace lines in [run_headless.out](file:///home/max/Projects/RobinHood/review/round8-scripts/run_headless.out)).

### Save File Corruption Sweep (`review/round8-scripts/save_fuzz/`)
Tested against a valid `H01_Lin_VL` save at `sim_tick = 50` (`5,985` bytes compressed, `31,933` bytes raw):
* **Sanity round-trip:** `encode_mission_save` -> `decode_mission_save` -> `restore()` succeeded cleanly (`Valid roundtrip OK`).
* **Truncation (`0..5985` bytes):** `panics = 0`, `unexpected_ok = 0` (`100%` cleanly rejected by `decode_mission_save`).
* **Single-byte XOR `0x55` flips (`0..5985` bytes):** `panics = 0`; `33` accepted by `decode_mission_save` correspond to the `33` un-checksummed header metadata bytes (`mission_name` 10 B + `mission_title` 7 B + `timestamp_secs` 8 B + `sim_tick` 8 B), and `mission_name` corruption is caught at `restore()` (`save is for mission ..., but loaded scene is "H01_Lin_VL"`).
* **Targeted container/header errors (14/14 rejected cleanly):** `bad_magic`, `ver_0`, `ver_2`, `ver_ffff`, `bad_bool`, `bad_diff`, `raw_len_0`, `raw_len_huge`, `raw_len_max`, `crc_flip`, `comp_len_0`, `comp_len_huge`, `str_len_huge`, `wrong_mission_restore`.
* **Valid-CRC payload corruption (`49` sampled offsets: `49` payload truncations + `49` byte flips, re-zlib'd with valid CRC32):** `restore_panics = 0`.
* **Zlib-bomb vector ([mission.rs:201-206](file:///home/max/Projects/RobinHood/engine/src/save/mission.rs#L201-L206)):** `ZlibDecoder::new(comp).read_to_end(&mut payload)` reads the entire decompressed stream into RAM before checking `payload.len() != raw_len` (verified with `zlib_bomb_1mb`: `1,039 B` claiming `raw_len = 16` decompressed all `1,048,576 B` before failing with `save payload length mismatch`).
* **Settings & Campaign TOML fuzzing:** `0` truncation panics across all UTF-8 prefixes; `version = 99`, malformed types/lists rejected cleanly (`settings "fx_volume = -inf\n"` and `campaign "[]\n"` returned `Ok`).

---

## 4. Prioritized List of Fixes

1. **`[P1]` Wire `hero_health()` to live combat HP instead of `profile.cpf +0x92`** — [engine/src/game.rs:572-586](file:///home/max/Projects/RobinHood/engine/src/game.rs#L572-L586)
   * Read `actions.heroes[&h].health / max_health` instead of `s.health` (`+0x92` AI forest visibility factor: `50` on Tuck/Marian, `200` on Will).
2. **`[P1]` Index section-4 soldiers by `BORG.sd_type` instead of `.rhs` stem** — [engine/src/actions/stats.rs:120-128](file:///home/max/Projects/RobinHood/engine/src/actions/stats.rs#L120-L128)
   * `.rhs` stem lookup shadows `SD[45..51]` (`"Mechant"` variants used `48×` in `.rhm`s, including `Crossbowman05` `sword=27` — guard `sword_profile` against `>= 27` too) and `Knight02`/`Officer02` (`SD[54]`/`SD[65]`). Also document `SD[43] MerryManStaff` having `sword=11`.
3. **`[P2]` Fix `context_cursor()` for heroes without punch anim `123`** — [engine/src/game.rs:645-649](file:///home/max/Projects/RobinHood/engine/src/game.rs#L645-L649)
   * Check `Order::Sword` (when alerted) / `Order::Pickpocket` / `Order::Search` rather than unconditionally testing `Order::Punch` on standing enemies, which shows `AttackRed` for 7 of 10 PCs.
4. **`[P2]` Bound `ZlibDecoder` decompression in `decode_mission_save`** — [engine/src/save/mission.rs:201-206](file:///home/max/Projects/RobinHood/engine/src/save/mission.rs#L201-L206)
   * Wrap `ZlibDecoder::new(comp).take((raw_len + 1) as u64)` so a crafted zlib stream cannot exhaust memory when `raw_len` is small.
5. **`[P2]` Align patch `flags[0]` re-activation guard and fix stale notes**
   * Verify patch activation semantics in [patches.rs:76,292-294](file:///home/max/Projects/RobinHood/engine/src/world/patches.rs#L76) against `Game.exe` `0x54ec14`/`0x54f01e`/`0x550174` (`active` starts `0`; `!flags[0]` guards re-activation; `H03_Der_MK.scb` activates patch 6 before deactivating it).
   * Fix wrong corpus counts in [notes/ai.md](file:///home/max/Projects/RobinHood/notes/ai.md#L40-L42) (`2,859` non-cart programs, `82` branch choices `>1`, `cond 1 = 225`, `cond 2 = 304`, `2,463 BORG`, `427 OILE`).
   * Remove false claim in [notes/world-objects.md](file:///home/max/Projects/RobinHood/notes/world-objects.md) (`game/DATA/Levels/sherwood.scb` exists and handles all `23/23` `Sherwood.rhm` `SKRO`s).
   * Update [notes/save-format.md](file:///home/max/Projects/RobinHood/notes/save-format.md) to `campaign.toml` v2, and note `HG` (`H07_Not_MK`) has `req_pcs = [6]` with `team_range = (1, 5)` in [notes/campaign.md](file:///home/max/Projects/RobinHood/notes/campaign.md).
