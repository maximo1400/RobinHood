# Round 15 Independent Review

Scope: independent audit of **Rounds 9–15** across the engine and reverse-engineering notes ([notes/movement.md](file:///home/max/Projects/RobinHood/notes/movement.md), [notes/actions.md](file:///home/max/Projects/RobinHood/notes/actions.md), [notes/ai.md](file:///home/max/Projects/RobinHood/notes/ai.md), [notes/campaign.md](file:///home/max/Projects/RobinHood/notes/campaign.md), [notes/game-flow.md](file:///home/max/Projects/RobinHood/notes/game-flow.md), [notes/save-format.md](file:///home/max/Projects/RobinHood/notes/save-format.md), [notes/world-objects.md](file:///home/max/Projects/RobinHood/notes/world-objects.md)) plus the open Round 8 issue (`patches.rs` `flags[0]`). Cross-checked read-only against `game/` data, `game/Game.exe` (`objdump -d -M intel` and Python scripts in `/tmp/verify_r15*.py`), `cargo test --release` at Round 15 HEAD (`226b97b`), and prebuilt Round 15 `rhsmoke`.

---

## 1. Confirmed Claims (Checked Against `game/Game.exe` & Shipped Data)

### Round 8 Open-Issue Closure Check
* **Resolved since Round 8:**
  * `hero_health()` ([engine/src/game.rs:891-904](file:///home/max/Projects/RobinHood/engine/src/game.rs#L891-L904)) now reads live `actions.heroes[&h].health / max_health` (zeroed on script death/capture).
  * `Stats::soldier()` / `Stats::soldier_sword()` ([engine/src/actions/stats.rs:135-154](file:///home/max/Projects/RobinHood/engine/src/actions/stats.rs#L135-L154)) now index section-4 records by `BORG.type_idx` instead of `.rhs` stem, and 1-based conversion (`number - 1`) makes `SD[51] Crossbowman05` (`sword = 27 -> 26`) in-bounds.
  * `context_cursor()` ([engine/src/game.rs:933-980](file:///home/max/Projects/RobinHood/engine/src/game.rs#L933-L980)) now supports sword-only heroes, heal, and revive.
  * `decode_mission_save` ([engine/src/save/mission.rs:202](file:///home/max/Projects/RobinHood/engine/src/save/mission.rs#L202)) now bounds `ZlibDecoder` with `.take(raw_len as u64 + 1)`.
  * Stale Round 8 notes (`notes/ai.md` RAIL recount, `notes/world-objects.md` `sherwood.scb` scrolls, `notes/save-format.md` campaign version) were updated.
* **Still open from Round 8:** Patch `flags[0]` initial-active semantics — **confirmed wrong** in `patches.rs` and `notes/world-objects.md` (see §2, `[P2]` #7).

### Climbing, Stairs, Jumps (`climb.rs`, `nav.rs`, `notes/movement.md` §5) — **Confirmed** (2 movement bugs in engine)
* **Binary evidence (`Game.exe`):**
  * Jump flight speeds confirmed in `.rdata`: `15.0` (`0x6774e4`), `20.0` (`0x6774a0`), `8.0` (`0x677690`).
  * Jump drop restriction confirmed in `0x51e800` (`0x6790d8 = -40.0f` sets `end+0x39 = 1` when `dh < -40` and either zone has byte `+0x9c` set) and `0x51b870` (requires PC `type & 0xf == 0xc`, skill `0x16` via `0x49d560`, and posture `0x10` crouched when `end+0x39` is set).
  * `AZ` lift types (`1` stairs, `2` ladder, `3` climbing wall) and anim sets (`7`, `34..39`, `19..24`, `25..33`) match `climb.rs`.

### 1-Based Sword Profiles, KO Meter, Combat, Healing & Revive (`actions/`, `notes/actions.md`) — **Confirmed** (with engine bugs & minor doc inaccuracies)
* **Binary & data evidence (`Game.exe`, `profile.cpf`):**
  * **1-based sword/ranged indices:** confirmed at `0x48fc9a..0x48fcb0` (PC setup `FUN_0048fa30`) and `0x4a2087..0x4a2099` (soldier setup `FUN_004a1e90`), both `dec`ing `+0x40/+0x44` (PC) and `+0x48/+0x4c` (soldier) before calling `FUN_0047ab00`. All 27 section-1 sword records verified; the four all-zero damage/KO records are `[12, 19, 21, 26]` (1-based `13, 20, 22, 27`: Archer, Crossbowman, Mechant Archer, Mechant Crossbowman). Zero out-of-range soldier sword indices remain (`0` with `sw == 0` or `sw > 27`).
  * **Vtables & KO meter:** verified directly in `.rdata`:
    * Human base `0x6779d0`: `+0x28 = 0x471b00`, `+0xb4 = 0x483d90`, `+0xb8 = 0x474d60`, `+0xd8 = 0x471e50`, `+0xdc = 0x471c00`.
    * PC `0x677dfc`: `+0x8c = 0x496510`, `+0xb4 = 0x49e850`, `+0xc0 = 0x49ff60` (`+0x8e = 64` for all 10 PCs in `profile.cpf`), `+0xcc = 0x49f500` (current health), `+0xd8 = 0x471e50`, `+0xdc = 0x49b9c0`, `+0xe0 = 0x49f520`.
    * Soldier `0x677ff4`: `+0x28 = 0x4a5890`, `+0x8c = 0x4a3040`, `+0xb4 = 0x483d90`, `+0xc0 = 0x4a5b90`, `+0xcc = 0x48e610`, `+0xd8 = 0x471e50`, `+0xdc = 0x48d990`.
  * **Healing (`0x497e3d..0x497f12`):** confirmed — self-heal plays anim `0xee` (`238`), other target `0xd9` (`217`); `type & 0xf == 0xc` calls `FUN_00484360(0x4b)` (`+75` HP capped at `100`), `+0xdc(0, 0, 0)` (zeroes KO meter), `+0x104(0x16, 0, 0xff)`, and consumes 1 charge of item `0x10` (`16`) via `+0xe0(0x10, 1, 1)`.
  * **PC slots/ammo/skills/visibility:** all 10 section-3 records match `notes/actions.md:288-298` and `notes/ai.md:174-184` (`vis_f` / `vis_t` = `100/80` Robin, `50/100` Tuck & Marian, `200/200` Will, `100/100` others; all 10 have `ko_period = 64`).

### Guard Detection, Alerts & Item Reactions (`ai/`, `notes/ai.md`) — **Mostly Confirmed** (3 AI logic bugs)
* Round 12 perception fixes (crouched `×0.5` replacing movement factor, civilian `floor(16 × s)` without `V`, decay on `tick % 20 == 0`, rising-edge `EVENT-SEES-SHADOW`, 60 px ground-vector rule) match the documented `Game.exe` formulas.
* Noise/item hearing hooks (`Whistle` radius `400`, `Purse` radius `200`, `Apple` directed `EVENT-APPLE`) match `notes/ai.md`.

### Hero Items, Throwers & Trajectory Solver (`actions/items.rs`, `notes/actions.md` §7) — **Thrower Params Confirmed, Flight Duration 4× Wrong**
* **Confirmed in `Game.exe` & `game/DATA/Characters/`:**
  * Solver calls to `FUN_004b4260`: apple `15.0 / 0.8 / steps=0` (`0x49edef..0x49edfd`), stone `0.001 / 0.1 / steps=1` (`0x49efbd..0x49efcd`), purse `15.0 / 0.2` + `FUN_00450b60(1, -50)` (`0x49f138..0x49f1f0`), wasp nest `50.0 / 0.5` (`0x49f2be..0x49f2d4`), net `30.0 / 0.6` (`0x49f430..0x49f446`).
  * `FUN_004b4260` float constants confirmed: `0x6787ec = 16.02f`, `0x6787e8 = -8.01f`, `0x6775d8 = 0.5f`, `0x6777c4 = 4.0f`.
  * All 9 `ACCESSORIES_{Apple,Stone,MoneyBag,Net,Wasp,WaspSting,Coin,Ale,Arrow}.rhs` files exist and parse.
* **Discrepancy:** `FUN_004b44b0` + `0x4b82e0` execute **4 ticks per trajectory segment**, making `items::flight` **4× too fast** (see §2, `[P1]` #4).

### Campaign Flow, Money Window, SCOT Skill Flags, Recruits & Sidecars (`campaign.rs`, `game.rs`, `save/campaign.rs`) — **Mostly Confirmed** (3 critical discrepancies)
* **Confirmed in `Game.exe` & `profile.cpf`:**
  * `FUN_0054c800` (`0x54c800..0x54c89a`): money window (`+0x40..+0x44`, `0x30d40 = 200000` open upper bound), band size window (`+0x48..+0x4a`), `age < lifetime` (`0x54c85b..0x54c863`), strategic level gate (`+0x54 == 1`, `movsx edx, bl` turns `0xff` into `-1` so `[edx+ecx+0x55]` reads `+0x54 == 1` and passes).
  * `FUN_0056b8d0` (`0x56bd43..0x56bf49`): exact 10 `SCOT_FLAG_SKILLS` order confirmed `[0x15, 0x16, 0x1c, 1, 0x19, 0x1b, 2, 9, 0xd, 0x17]`.
  * `FUN_004574b0` (`0x4574b0..0x457550`): checks slots `+0x48..+0x54` (equivalences `3 -> 2`, `14 -> 13`) and skills `+0x5c..+0x6c` (equivalence `26 -> 25`).
  * `FUN_004e3260` (`0x4e33c8..0x4e349f`): difficulty bending (`0` easy `1 - (1-f)/2`, `1` normal `f`, `2` hard `max(1 - 2(1-f), 0)`), `lo + (hi - lo) * f` truncation, `flag_1c0 = 0` reset (`0x4e3484`), and `FUN_004524b0(0xffff)` loop confirmed. (However, the counted actors are **enemy soldiers**, not PCs — see §2, `[P1]` #2.)
  * `profile.cpf` section 5 has 63 records; only `Impossible_mission` is shared across multiple records (`DA..DD`, `EJ..EO`, `TG..TZ`, `ET..EX`).

---

## 2. Concrete Bugs & Discrepancies

### `[P1]` Critical / High

1. **Campaign mission saves fail to load with `sprite count mismatch` whenever the deployed team differs from default SCOT heroes**
   * **Locations:** [engine/src/main.rs:368](file:///home/max/Projects/RobinHood/engine/src/main.rs#L368), [engine/src/main.rs:1293-1306](file:///home/max/Projects/RobinHood/engine/src/main.rs#L1293-L1306), [engine/src/save/mission.rs:410-413](file:///home/max/Projects/RobinHood/engine/src/save/mission.rs#L410-L413)
   * **Details:** On `Command::LoadSave(slot)`, `main.rs:1295` calls `Session::load_saved(...)` **before** `flow.save_loaded(...)` reads the `<slot>.campaign.toml` sidecar, and `Session::load_saved` (`main.rs:368`) unconditionally calls `load_scene(gd, &decoded.header.mission_name, None)` (passing `team = None`). Because `Scene::load_with_team` loads the selected team and `items::attach` ([engine/src/actions/items.rs:219-297](file:///home/max/Projects/RobinHood/engine/src/actions/items.rs#L219-L297)) appends a variable number of prop sprites per hero (e.g., Friar Tuck adds `+67` sprites, Stuteley adds `+8`, Robin adds `+12`), saving any campaign mission with a chosen team and loading it fails immediately at `read_scene` with `sprite count mismatch (save N, scene M)`. Even when sprite counts happen to match, the scene loads the wrong hero `.rhs` files.
   * **Secondary issue:** If `load_saved` fails while `flow.state != State::Menu` (e.g. pressing `F9` during gameplay on a missing/corrupt quicksave), `flow.loading_slot` is never cleared.
   * **Fix:** Read `<slot>.campaign.toml` before `load_scene` (or persist the deployed hero `.rhs` stem list in `SaveHeader` / payload) and pass `Some(&team)` to `Scene::load_with_team`, then clear `loading_slot` on error.

2. **Victory recruit survivor share counts player heroes instead of spared enemy soldiers**
   * **Locations:** [engine/src/game.rs:507-522](file:///home/max/Projects/RobinHood/engine/src/game.rs#L507-L522), [engine/src/campaign.rs:554-556](file:///home/max/Projects/RobinHood/engine/src/campaign.rs#L554-L556), [engine/src/campaign.rs:1266-1279](file:///home/max/Projects/RobinHood/engine/src/campaign.rs#L1266-L1279), [notes/campaign.md:47](file:///home/max/Projects/RobinHood/notes/campaign.md#L47)
   * **Binary evidence (`Game.exe` `FUN_004e3260` at `0x4e32bf..0x4e3330`):** Loops over the level's actors, filters `type & 0x1f == 0x14` (soldier, **not** PC `0xc`) and `vfunc +0x130() == 1` (enemy side), and increments alive (`[esp+0x10]`, campaign value 4) when `health > 0` or dead (`[esp+0x18]`, campaign value 5) when `health <= 0`. (Each KO'd/tied enemy soldier also adds `+0x46` = `70` to campaign value 2 at `0x4e331d`, and non-ambush missions add `+1000` at `0x4e33ba`.)
   * **Impact:** `game.rs:508-522` counts `scene.heroes()` alive vs dead, so slaughtering every enemy guard on the map still awards maximum recruits as long as heroes survive — breaking the game's core non-lethal recruitment mechanic.

3. **Throwing a purse with `< 50` gold drives `Campaign::money` negative and permanently softlocks the campaign map**
   * **Locations:** [engine/src/actions/mod.rs:1045-1240](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L1045-L1240), [engine/src/actions/mod.rs:2894-2898](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L2894-L2898), [engine/src/campaign.rs:699-703](file:///home/max/Projects/RobinHood/engine/src/campaign.rs#L699-L703), [engine/src/campaign.rs:1179](file:///home/max/Projects/RobinHood/engine/src/campaign.rs#L1179)
   * **Reproduction:** Start a new campaign (`money = 0`), play `H01_Lin_VL` or `S01_Not_VL`, throw one purse (`actions.purse -= 50`, `stolen.push((usize::MAX, -50))`), and complete the mission without stealing 50 gold. `Campaign::absorb` sets `self.money = -50`. In `Campaign::eligible`, `i64::from(m.window.0) <= money` (`0 <= -50`) returns `false` for **every** mission in `profile.cpf`, producing an empty map offer (`offer = []`) with no way to earn money.
   * **Fix:** Gate `Order::ThrowPurse` on having at least `PURSE_COST` (or sync campaign money into the mission purse) and clamp `self.money = (self.money + money).max(0)` in `Campaign::absorb`.

4. **Thrown-missile flight times are 4× too fast (`FUN_004b44b0` / `0x4b82e0`), and catapult stone `steps = 1` was misread**
   * **Locations:** [engine/src/actions/items.rs:142-153](file:///home/max/Projects/RobinHood/engine/src/actions/items.rs#L142-L153), [notes/actions.md:752-761](file:///home/max/Projects/RobinHood/notes/actions.md#L752-L761)
   * **Binary evidence (`Game.exe`):**
     * `FUN_004b44b0` (`0x4b5228..0x4b52b8` non-bouncing and `0x4b47d1` bouncing) precomputes `steps + 1` trajectory nodes (`x += 2*vx` matching `FUN_004b4260`'s `delta * 0.5 / (steps + 1)`) and stamps **`WORD PTR [node + 0xc] = 4`** (`0x4b52b2`).
     * The per-tick projectile updater `0x4b82e0` (`0x4b8359..0x4b83f0`) interpolates across each node over `[node + 0xc]` = **4 game ticks** (`[esi+0x130] = 4 - 1 = 3` remaining ticks, velocity divided by `4`).
     * Catapult stone (`0x49eeb0` at `0x49efbd`) pushes **`steps = 1`** (not `0`), hitting `FUN_004b4260`'s special case `cmp si, 1` (`0x4b42c4`) -> **1 segment × 4 = 4 ticks** (`0.16 s`).
   * **Actual vs engine flight durations:**
     | Missile | `Game.exe` segments × 4 | `Game.exe` time | Current `items::flight` |
     |---|---:|---:|---:|
     | Apple (`15 / 0.8`, `steps=0->4`) | `5 × 4 = 20` ticks | `0.80 s` | `5` ticks (`0.20 s`) |
     | Purse (`15 / 0.2`, `steps=0->6`) | `7 × 4 = 28` ticks | `1.12 s` | `7` ticks (`0.28 s`) |
     | Net (`30 / 0.6`, `steps=0->6`) | `7 × 4 = 28` ticks | `1.12 s` | `7` ticks (`0.28 s`) |
     | Wasp nest (`50 / 0.5`, `steps=0->8`) | `9 × 4 = 36` ticks | `1.44 s` | `9` ticks (`0.36 s`) |
     | Stone (`0.001 / 0.1`, `steps=1`) | `1 × 4 = 4` ticks | `0.16 s` | `3` ticks (`0.12 s`) |
     | Coin (`3.0 / 0.1`, `steps=0->4`) | `5 × 4 = 20` ticks | `0.80 s` | `5` ticks (`0.20 s`) |

5. **Arrow pool eviction can destroy in-flight item missiles and leak prop sprites**
   * **Location:** [engine/src/actions/mod.rs:3163-3176](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L3163-L3176)
   * **Details:** When all 8 arrow sprites are visible, `launch_arrow` evicts `self.actions.projectiles.iter().enumerate().min_by_key(|(_, p)| p.start)` without filtering `p.kind == Missile::Arrow`. If an older `Net`/`Nest`/`Purse`/`Apple`/`Stone`/`Coin` is in flight, it is silently removed without landing and its non-arrow `ACCESSORIES_*.rhs` sprite is stolen by the arrow (never rendered as anim `95` and permanently leaked from `Items::pool`).

6. **Mid-transit climbing/jumping breaks on hit/death and on player re-orders**
   * **Locations:** [engine/src/scene.rs:626-633](file:///home/max/Projects/RobinHood/engine/src/scene.rs#L626-L633), [engine/src/scene.rs:675-691](file:///home/max/Projects/RobinHood/engine/src/scene.rs#L675-L691), [engine/src/orders.rs:111-114,135-138](file:///home/max/Projects/RobinHood/engine/src/orders.rs#L111-L138), [engine/src/climb.rs:414-419](file:///home/max/Projects/RobinHood/engine/src/climb.rs#L414-L419)
   * **Details:**
     1. **Dead/KO'd hero keeps climbing/jumping:** `on_hero_hit` / `knock_flat` call `self.order_stop(&[h])`, which preserves `m.climb.transit` and leaves `m.is_moving() == true` (`orders.rs:135-138`). On the next tick, `Scene::step` runs `climb::step` + `sync_motion`, overwriting `HIT_DEAD` / `FALL_KO` and moving the downed/dead hero to the far side of the link.
     2. **Mid-transit re-order warps across walls/areas:** If the player clicks a new destination while `m.climb.transit.is_some()`, `Scene::order_move_into` plans from `(m.area, m.pos)` (old side) instead of `(t.end.area, t.end.pos)`. When transit completes on `t.end` (far side), `climb.rs:418` sets `m.next = 0` (old side), walking straight through walls/air back to `path[0]` and snapping area/layer.

---

### `[P2]` Medium

7. **(Open from Round 8) Patch `flags[0]` inverted as `initial_active`, and `ActivatePatch`/`DeactivatePatch` emit anim IDs `0x95`/`0x94` as sound effects**
   * **Locations:** [engine/src/world/patches.rs:76,292-294](file:///home/max/Projects/RobinHood/engine/src/world/patches.rs#L76), [engine/src/script/host.rs:70,1228-1230](file:///home/max/Projects/RobinHood/engine/src/script/host.rs#L1228-L1230), [notes/world-objects.md:77](file:///home/max/Projects/RobinHood/notes/world-objects.md#L77), [notes/scripts.md:363-364](file:///home/max/Projects/RobinHood/notes/scripts.md#L363-L364)
   * **Binary evidence (`Game.exe`):**
     * Constructor `0x54ec14`: `[esi] = 0` (`active = false`) for **all** patches.
     * Loader `0x54f011..0x54f027`: reads `flags[0]` into `[esi+1]`, then inverts it (`test al, al; sete al; mov [edi], al`), so `[esi+1] = (flags[0] == 0)` (a **one-shot** flag).
     * `ActivatePatch` (`0x570e30 -> 0x550150`): if `[esi] == 0`, activates (`0x5501d1` / `0x550070`); if `[esi] == 1 && [esi+1] == 0` (`flags[0] != 0`, repeatable — i.e., `derby[6]` and `lincoln[9]`), toggles **off** (`0x550174..0x5501cf`); if `[esi+1] != 0` (`flags[0] == 0`, one-shot), ignores re-activation (`0x550179: jne 0x550218`). `DeactivatePatch` (`0x570e50 -> 0x550220`) unconditionally resets `[esi] = 0`.
     * In `0x5500ab`, `0x550117`, `0x550194`, `0x5501dd`, `0x94` (`148`), `0x95` (`149`), and `0x96` (`150`) are passed to `FUN_005b76e0` (**SetAnimation**, not PlaySound — matching `notes/world-objects.md:78` anim IDs 148/149). `script/host.rs:1230` mistakenly pushes `SoundEvent::Effect { id: 0x95 / 0x94 }`.

8. **Guards permanently ignore recycled pooled items (ales/coins) and re-netted / re-downed comrades via `n.known`**
   * **Location:** [engine/src/ai/mod.rs:973,999,1034,1042,1050,1057](file:///home/max/Projects/RobinHood/engine/src/ai/mod.rs#L1034-L1063)
   * **Details:** `Npc::known` stores raw sprite indices and never removes entries. When a guard drinks an ale or collects a coin, `release_prop` returns that sprite index to `Items::pool`. The next ale or coin that reuses that sprite index is permanently ignored by every guard that saw the previous one. Likewise, once a guard frees a netted comrade or wakes a KO'd comrade, that comrade's sprite index remains in `known`, so the guard permanently ignores them if netted or downed a second time.

9. **Guards telepathically drink unreachable ales, take unreachable coins, and wake unreachable bodies; civilians can overwrite disabled/locked guards**
   * **Locations:** [engine/src/ai/mod.rs:1094-1120](file:///home/max/Projects/RobinHood/engine/src/ai/mod.rs#L1094-L1120), [engine/src/ai/mod.rs:1243-1245](file:///home/max/Projects/RobinHood/engine/src/ai/mod.rs#L1243-L1245), [engine/src/ai/mod.rs:1328-1335](file:///home/max/Projects/RobinHood/engine/src/ai/mod.rs#L1328-L1335)
   * **Details:**
     * In `APPROACHING_ALE | APPROACHING_MONEY`, if `self.go(scene, i, at, false)` returns `false` (item across a wall/ledge), `arrived = !self.moving` is immediately `true` on the next tick and calls `npc_drink` / `npc_take_coin` with **no distance check** (unlike `SEEKING_NET` at `ai/mod.rs:1138`).
     * In `BODY_REACTIONTIME` (`ai/mod.rs:1243-1245`), if `self.go(...)` fails, `at_body` runs immediately from afar.
     * In `RUN_TO_ALERT_SOLDIERS` (`ai/mod.rs:1328-1335`), when a civilian arrives within `50 px` of guard `j`, it does not re-check whether `j` became disabled, script-locked, or `ATTACKING` while the civilian was running, overwriting `j`'s state to `SEEKING_COMBAT_ALERT_REACTIONTIME`.

10. **Damaging knock-down sweep on a walking hero clobbers `hero.resume`**
    * **Locations:** [engine/src/actions/mod.rs:1980-2000](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L1980-L2000), [engine/src/actions/mod.rs:2038-2046,2072](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L2038-L2072)
    * **Details:** When a standing walking hero takes a knock-down strike (`type 2/4/6`) that deals damage/KO, `strike()` calls `on_hit()` first — which saves `hero.resume = walk` and calls `order_stop(&[h])` (clearing `m.path`). Then `strike()` immediately calls `knock_flat()`, which calls `let walk = self.walk_left(h)` (`None`, since `m.path` was just cleared) and executes `hero.resume = walk`, overwriting the saved walk with `None`.

11. **Undersized prop sprite pools cause excess coins/ales to become invisible, unnoticeable, and permanently leaked**
    * **Locations:** [engine/src/actions/items.rs:224-241](file:///home/max/Projects/RobinHood/engine/src/actions/items.rs#L224-L241), [engine/src/actions/items.rs:787-795](file:///home/max/Projects/RobinHood/engine/src/actions/items.rs#L787-L795)
    * **Details:** Robin carries 6 purses (up to 30 coins) but `attach()` allocates only `2 * 5 = 10` coin sprites; Tuck carries 6 ales (only 4 sprites allocated) and Stuteley 6 nets (only 4 sprites). Any 3rd purse's coins or 5th ale gets `sprite = usize::MAX`, is filtered out by `seen_items()` (`x.1 != usize::MAX`), can never be seen/consumed by guards, and leaks in `items.coins`/`items.ales`.

12. **Wasps target and sting allied/friendly soldiers (`Role::Friendly`)**
    * **Location:** [engine/src/actions/items.rs:546-548](file:///home/max/Projects/RobinHood/engine/src/actions/items.rs#L546-L548)
    * **Details:** `wasp_target()` filters `!n.is_civilian` but does not check enemy allegiance (`Role::Guard`), whereas `Game.exe` (`FUN_004bcad0`) targets enemy soldiers only.

13. **Unvalidated indices in `Items::restore` and `Campaign::send_men` can panic on malformed saves**
    * **Locations:** [engine/src/actions/items.rs:314,608,635,641,950-988](file:///home/max/Projects/RobinHood/engine/src/actions/items.rs#L950-L988), [engine/src/campaign.rs:1410-1412](file:///home/max/Projects/RobinHood/engine/src/campaign.rs#L1410-L1412)
    * **Details:** `Items::restore` accepts arbitrary `usize` sprite/victim indices without checking `< scene.sprites.len()` or `actions.npcs.contains_key(&v)`, which can panic in `take_prop` / `step_items`. `Campaign::send_men` sorts `men` descending and removes from `self.band` without deduplicating, which panics if a saved `campaign.toml` has duplicate `team` indices.

14. **Losing a strategic Attack mission traps `Continue` in a loop; `defence_result` is never cleared**
    * **Locations:** [engine/src/game.rs:566-574,689-707](file:///home/max/Projects/RobinHood/engine/src/game.rs#L566-L574), [engine/src/campaign.rs:549-550,735](file:///home/max/Projects/RobinHood/engine/src/campaign.rs#L735), [engine/src/ui/campaign_map.rs:416-418](file:///home/max/Projects/RobinHood/engine/src/ui/campaign_map.rs#L416-L418)
    * **Details:** After losing an Attack mission (`AA`/`AB`/`AC`), `Outcome::Defeat` sets `defeated` + defeat level + `blazons = 0` and persists `campaign.toml`, but offers no "Return to Sherwood" button; choosing Main Menu -> Continue reloads the defeated Attack mission forever because `play_campaign` only skips won `Story` missions (not defeated `Attack` missions). Separately, `Campaign::defence_result` is never cleared after being shown on the map.

---

### `[P3]` Low / Minor & Documentation Inaccuracies

15. **Duplicate `ActionEvent::MissileLanded` for every `Missile::Net`:** [engine/src/actions/mod.rs:3255-3260](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L3255-L3260) emits `MissileLanded { hit: None }` and then `net_landed` ([engine/src/actions/items.rs:434-439](file:///home/max/Projects/RobinHood/engine/src/actions/items.rs#L434-L439)) emits a second `MissileLanded { hit: victims.first().copied() }`.
16. **Item 13 (MerryManC's +40 HP food) unmapped & ground throws don't face target:** [engine/src/actions/mod.rs:1582-1599,2927-2944](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L1582-L1599) maps only `ITEM_MEAT` (`14`, +80 HP), leaving MerryManC's slot 1 (`item = 13`, `ammo = 5`, +40 HP per `notes/actions.md:712`) dead. Also `order_at` ([engine/src/actions/mod.rs:1625-1632](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L1625-L1632)) passes `face: None`, so heroes throwing purses/nets/wasps do not turn toward the target point.
17. **NPC KO scale uses max health rather than current health:** [engine/src/actions/mod.rs:1772](file:///home/max/Projects/RobinHood/engine/src/actions/mod.rs#L1772) (already noted as deferred in `notes/actions.md:99`; in `Game.exe` soldier vtable `+0xcc` returns current health `+0x4c8`).
18. **Minor code / UI / doc slips:**
    * [engine/src/nav.rs:755](file:///home/max/Projects/RobinHood/engine/src/nav.rs#L755): `oneway: !start_ok[1]` reports `false` when `start_ok == [false, true]` (should be `start_ok[0] != start_ok[1]`).
    * [engine/src/ui/campaign_map.rs:294-310](file:///home/max/Projects/RobinHood/engine/src/ui/campaign_map.rs#L294-L310): no `"Return to Sherwood"` button when a strategic mission is selected (only `Esc` closes).
    * [notes/actions.md:131](file:///home/max/Projects/RobinHood/notes/actions.md#L131): soldier KO period (`+0x7c`) is `10` for records `59..62` (4 records, not just `59`) and `64` for `0..51` + `63..67` (`57` records total).
    * [notes/actions.md:562](file:///home/max/Projects/RobinHood/notes/actions.md#L562) & [engine/src/actions/sword.rs:198-199](file:///home/max/Projects/RobinHood/engine/src/actions/sword.rs#L198-L199): residual 0-based shift — `kind = 2` thrust in slot 0 belongs to Knights (`Sword[16]`/`[25]`, 1-based `17`/`26`), not Officers (`Sword[15]`, 1-based `16`); `kind = 6` sweeps in slots 7–8 belong to Riders (`Sword[17]`, 1-based `18`) and Will (`Sword[3]`), while Bosses (`Sword[18]`, 1-based `19`) have `kind = 4`.

---

## 3. Automated Test & Headless Verification

* **Unit & integration suite (Round 15 HEAD `226b97b`):** `cd engine && cargo test --release -- --test-threads=4` — **204 passed, 0 failed, 0 ignored** (`197` in `src/lib.rs`, `7` in `src/main.rs`, `0` doctests).
* **Headless `rhsmoke` (prebuilt Round 15 binary at `226b97b`):**
  * `./target/release/rhsmoke --campaign --seeds 1,7,42,99 --no-load`: **4/4 passed** (`20–23` wins, `28–30` HQ visits, `6–7` retries, `11–12` quit/continue, `25–27` campaign save round trips each, `0` issues).
  * `./target/release/rhsmoke --mission H01_Lin_VL --mission H02_Not_EC --mission S03_FoB_MP --mission Emb01_FoA_EC --seeds 1 --ticks 1000`: **4/4 passed** (`0` warnings, `0` errors, `0` stuck heroes, `0` save mismatches).
  * *(Note: `rhsmoke`'s mission save test uses `Scene::load` with default SCOT heroes, which is why `[P1]` #1 was not caught by existing smoke tests.)*

---

## 4. Prioritized Recommendations for Round 17

1. **`[P1]` Fix campaign save/load team restoration** (`main.rs:368,1293-1306`, `save/mission.rs`): load the campaign sidecar (or store the deployed hero `.rhs` list in `.rhsav`) and pass `Some(&team)` into `Scene::load_with_team` before `decoded.restore()`; add a regression test saving & loading a campaign mission with a custom team (e.g. Robin + Friar Tuck + Stuteley).
2. **`[P1]` Count enemy soldiers spared vs killed for victory recruits** (`game.rs:507-522`, `campaign.rs:1266-1279`): iterate enemy guards (`Role::Guard`, alive `health > 0` vs `NpcState::Dead`) instead of `scene.heroes()`, matching `FUN_004e3260` (`0x4e32bf..0x4e3330`).
3. **`[P1]` Prevent negative-money campaign softlock** (`actions/mod.rs:2894-2898`, `campaign.rs:1179`): check available money before allowing `Order::ThrowPurse` (or clamp `campaign.money >= 0` in `absorb`).
4. **`[P1]` Fix missile trajectory flight ticks (`× 4` ticks/segment and stone `steps = 1 -> 4` ticks)** (`actions/items.rs:142-153`, `actions/item_tests.rs`, `notes/actions.md:752-761`).
5. **`[P1]` Filter `p.kind == Missile::Arrow` in arrow-pool eviction** (`actions/mod.rs:3163-3176`).
6. **`[P1]` Fix climbing/jump transit on hit/KO/death and mid-transit re-orders** (`scene.rs:626-633,675-691`, `orders.rs:111-114,135-138`, `climb.rs:414-419`): cancel transit or skip `Mover::step` when hero is down/dead, and plan mid-transit re-orders from `(t.end.area, t.end.pos)`.
7. **`[P2]` Close the remaining Round 8 patch `flags[0]` issue & fix patch sound/anim confusion** (`world/patches.rs:76,292-294`, `script/host.rs:1228-1230`, `notes/world-objects.md:77`, `notes/scripts.md:363-364`): start all patches inactive (`active = false`), store `repeatable = p.flags[0] != 0` for `ActivatePatch` toggle semantics, and stop emitting anim IDs `0x94`/`0x95` as `SoundEvent::Effect`.
8. **`[P2]` Fix AI item/body bugs** (`ai/mod.rs`): clear recycled prop sprites / woken or freed NPCs from `n.known` (or key items by unique generation ID), add distance checks before `npc_drink` / `npc_take_coin` / `at_body`, and guard `RUN_TO_ALERT_SOLDIERS` against disabled/locked/attacking target guards.
9. **`[P2]` Fix sweep `hero.resume` clobber, item pool sizing, wasp target allegiance, and save-restore bounds validation** (`actions/mod.rs:2072`, `actions/items.rs:224-241,546-548,950-988`, `campaign.rs:1410-1412`).
10. **`[P2]` Allow returning to HQ after a defeated Attack mission & clear `defence_result` once displayed**, plus `[P3]` cleanups (duplicate `Net` `MissileLanded` event, MerryManC item `13`, `order_at` facing, NPC live-health KO scale, and `notes/actions.md` table corrections).
