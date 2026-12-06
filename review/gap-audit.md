# Feature-gap audit: Game.exe vs. the `rhviewer` engine (2026-12-06)

Reviewer: Claude (review sub-agent). Scope: what the original game has that the engine lacks, stubs out or only
approximates. Nothing in `engine/` was changed for this audit.

**Method**
- Ghidra (via rea) on `game/Game.exe` (SHA-256 `b0963242…f08e`). The binary was closed afterwards.
- The human order jump table (`FUN_00475bd0`, byte table 0x47881c → dword 0x4786e8) and the PC table (0x496510,
  byte table 0x49af28 → dword 0x49ae18) were decoded with a small PE reader. The ids per case are listed in the
  appendix.
- Item-mode handlers decompiled: `FUN_004e0d80`, `FUN_004e09d0`, `FUN_004e0bf0`, `FUN_004e0fb0` and
  `FUN_004e0770`.
- Source-file inventory from the `P:\Robin Hood\*.cpp` assert paths (RTTI is stripped, so no `RHWidget*`/`RHScreen*`
  class names remain except `RHWidgetPortrait`).
- Menu strings from `Level.res` TEXT `0xf443b` (dumped with `tools/rhres.py text`).
- Engine greps: `TODO`, `stub`, `[inf]`, `[unk]` and unused ids.
- `cargo run --release --bin rhsmoke` (seed 1, all 39 missions): **39/39 OK**, no panics, no script errors, no
  stuck heroes and no save mismatches. Only two missions log diagnostics:
  - **Tac21:** 8 × "Trying to confiscate money from a non-human". This is faithful: the script passes BOOM
    targets, and `FUN_005729a0` errors in the same way (`notes/script-runtime.md:155`).
  - **Sherwood:** 2 × "HQMissionMethod outside the HQ mission". This is expected in a standalone (non-campaign)
    run, because `host.rs:762` gates #174 on `hq.in_hq`.
- **Stub natives** (`engine/src/script/host.rs:205`): 17 remain (#22, 23, 25, 104–108, 136, 141, 153, 154, 157,
  176, 190, 225, 238). None is called by any shipped `.scb` (0 static uses, `notes/scripts.md:510`) and none fired
  in the smoke run, so they are not player-visible (P3-11).
- **Multiplayer:** none.
  - Game.exe imports no DirectPlay or Winsock.
  - The only `DPERR_*` strings are in the generic DirectX error-name table (0x6ba3e8 / 0x6ba544).
  - No item needed.
- **Animals:** none. `RHelementactoranimal.cpp` and native #83 `IsActorAnimal` exist, but `DATA/Characters` has no
  animal `.rhs`. The code is dead and no item is needed.

Size: **S** ≤ 1 day for an agent, **M** 1–3 days, **L** > 3 days or needs substantial new RE.
Tags: [bin] = read in Game.exe, [data] = from the game files, [inf] = inferred.

---

## P1 — player-visible features missing in normal play

### P1-1 Will / MerryManA "Protect with the shield" (items 7 / 6) — **L**
- **Evidence:**
  - The item handler `FUN_004e0fb0` [bin] queues element `0x6a` (`FUN_005866a0(1,0x6a,pc)`) and, for a target at
    `+0x4d94`, an escort element `0x15` (`FUN_00588530(1,0x15,pc,10,target,50.0f,0)`). It is a toggle
    (`+0x4d85`), with a target picked through `FUN_004c7e10(…,0xc,…)`.
  - String `[314]`.
  - Will carries item 7 in 41 missions, and MerryManA carries item 6 [data] (`notes/actions.md:666`).
  - In the engine, `slot_order` has no arm for 6/7, so it returns `None` (`engine/src/actions/mod.rs:2573-2588`).
    The tooltip exists (`engine/src/ui/hud.rs:184`).
- **Effect:** Will's third action slot does nothing. The original lets him raise a shield (and walk to cover a
  teammate, per the 50 px escort element) against arrows and crossbow bolts.
- **Open RE:**
  - The order id that element `0x6a` maps to in PC accept 0x494920.
  - Arrow blocking in the projectile hit code.
  - PC ids 128–132 [inf: Robin/Will/MerryManA anims] are candidates for the shield animations.

### P1-2 Little John "Give someone a leg-up" (item 10) — **L**
- **Evidence:**
  - `FUN_004e0d80` [bin] is a toggle on HUD posture `0xe/0xf`. It queues element `0x5d` on the PC and uses
    cursor/target class `0x34` (`FUN_005c2ec0(…,3,pc,0x34,…)`).
  - String `[317]`. Little John has item 10 in 41 missions [data].
  - The LittleJohn-only PC orders 180–188 and 199–201 (PC cases 32–41, `0x497f1f…0x4966ea`) have no engine handler
    (appendix).
  - The receivers' anims 25–33 (jump_up / hop) exist only in the climb code.
  - In the engine, `slot_order` has no arm for item 10 (`actions/mod.rs:2587`).
- **Effect:**
  - Little John's third action does nothing.
  - Ledges and walls that the original reaches by a leg-up are unreachable.
  - Missions designed around the leg-up need an alternative route, or cannot be completed as intended.
- **Open RE:** element `0x5d` → order mapping, the partner-selection rule and the nav link type that the leg-up
  unlocks.

### P1-3 Stuteley "Imitate a beggar" disguise (item 18) — **M**
- **Evidence:**
  - `FUN_004e09d0` [bin] toggles on posture `0x14`. On, it queues element `0x61` with cursor class `0x22`.
    Off, it reverts through `FUN_004cd600` / `FUN_0046bb80`.
  - String `[318]`. Stuteley has item 18 in 35 missions [data].
  - The engine has no arm (`actions/mod.rs:2587`). Beggar NPC logic exists (`engine/src/world/beggars.rs`), but
    not the hero disguise.
- **Effect:** Stuteley cannot disguise himself and walk past guards, which is a core stealth tool for him.
- **Open RE:** how the AI treats posture `0x14` (sight checks in `FUN_00488xxx`), and what breaks the disguise.

### P1-4 Marian "Spy" / listen (item 15) and listenable targets — **M**
- **Evidence:**
  - `FUN_004e0bf0` [bin] queues element `0x63` (99) with cursor class `0x18`.
  - Marian Listen `0x49ac82` → `FUN_004a05f0` reveals blipped actors within 750 iso px
    (`notes/world-objects.md:173`).
  - Target flag `0x0200` ActivatedByListenable (`0x4bc3d0`) is parsed (`engine/src/world/targets.rs:38`), but
    `TargetSystem::interact_kind` never handles it (`targets.rs:305-316` checks only skill17, kick, lever, search,
    take and armour).
  - Marian has item 15 in 8 missions [data].
- **Effect:**
  - Marian's spy slot is dead.
  - Listen-activated script targets (overheard conversations) never fire.
  - In city missions, the area-unblip she provides is missing.

### P1-5 Sherwood production zones and the between-mission production report — **L**
- **Evidence:**
  - `RHSectorProduction.cpp` (assert refs `0x580a7c`, `0x580b3b`, `0x5819dc` in `FUN_005818c0`) [bin].
  - #199 / #200 `SetProductionZone` / `AddProductionZonePoint` are only recorded in `EngineHost::production`
    (`engine/src/script/host.rs:770-779`; `notes/campaign.md:139` "recorded only").
  - Strings `[68]`–`[75]`: "Merry Men trained in combat/archery: %i", "Merry Men treated: %i", "We have produced:",
    "You have raised: £%i", "New Men: %i".
  - Item counters `[89]`–`[97]` (arrows, apples, wasps' nests, meat, herbs, stones, ale, nets, purses).
- **Effect:**
  - Merry men in the camp never train (combat / archery experience), heal through the infirmary, or produce
    ammunition between missions.
  - Hero ammo does not grow with the band.
  - The campaign economy (Sherwood → the next mission's consumables) is missing, and so is its report screen.
- **Open RE:** the zone kinds, the per-turn production rates, and how the produced stock feeds the PCs' slot
  charges at mission start.

### P1-6 Mission statistics / score screen — **M**
- **Evidence:**
  - `RHMissionStat.cpp` (0x6b1320) [bin].
  - Strings `[64]` Score, `[65]` Spared lives, `[66]` Progress, `[73]`–`[85]` (money raised, lives spared, new
    men, men lost, mission score, total score, duration, total spared %, allied losses, money in level).
  - The engine outcome panel (`engine/src/game.rs:1517-1555`) shows only a title, the `.red` text and the buttons.
- **Effect:**
  - No end-of-mission debrief with score, spared lives, money or recruits.
  - The player gets no feedback on the non-lethal play that drives victory recruits (`FUN_004e3260`).

---

## P2 — partial or approximate features

| # | Feature | Evidence | User-visible effect | Size |
|---|---|---|---|---|
| P2-1 | **Active bush hiding** (PC orders 134 start, 135 enter, 136 in bush, 137 exit) | PC cases 24–26 (`0x497289`, `0x4972b1`, `0x49729f`) [bin]. The engine has passive concealment only (`engine/src/world/bushes.rs:47`) and no 134–137 handler (appendix) | Heroes never play the dive-into-bush and stay-hidden animations. Concealment rules may differ from the original's explicit hidden state | M |
| P2-2 | **Revive a "lucky" (clover) hero from the portrait** | `RHWidgetPortrait.cpp` `0x5d8353` / `0x5d8df4`, `BTTN 0x0a5` (`notes/world-objects.md:137`, "not yet wired") | The clover revive button on a downed hero's portrait does nothing | S |
| P2-3 | **QuickActions state machine** | `notes/keys.md:60` [inf]: the engine replays "successful orders since last save". The original recorder was not recovered | Horn and Space behave plausibly, but not like the original (per-hero queues, `[287]` "Launch each character's first QuickAction") | M |
| P2-4 | **Soldier intel radio call / reconnaissance report** | `RHReconnaissanceReport` serializer `FUN_0056df30`, used by AI at `0x414be0` [bin]. Gate `FUN_0043a220` intel `> 0x1d` (`notes/ai.md:530`, "not wired") | Guards never radio a sighting to other squads, so alarms spread less than in the original | M |
| P2-5 | **Seek-point search variants** | `notes/ai.md:470` (flag 8 random target and bark `0x14` not implemented), `notes/ai.md:479` (`preferred_dir ≠ 666` directional search not implemented) | Searches after noise or body discovery are less varied, and no directional sweep follows a sighting | S |
| P2-6 | **Hero hit and knock-down reactions in crouch and bow stance** | Human cases for 104–117 (`0x477691…0x477a32`). The engine references 104/105/107/111/113/114/116/117 only once or twice each (appendix) | A crouched or aiming hero who is hit plays the standing reaction, or snaps posture | S |
| P2-7 | **Inferred bark mapping and cooldowns** | ~40 `[inf]` bark ids (`engine/src/audio/triggers.rs:56-130`). Unmapped PC situations E03…E31 (`notes/barks.md:107-110`). Cooldowns `[inf]` (`triggers.rs:176-186`) | Wrong or missing voice lines in some situations | M |
| P2-8 | **Options: Comments volume / frequency** | Strings `[59]` and `[60]`. Frequency switch `0x49c029` on `[ecx+0x4c]` (`notes/barks.md:110`). The engine stores only FX, music and dialogue volume (`engine/src/save/settings.rs:30-49`) | Players cannot turn down or thin out the barks | S |
| P2-9 | **Hero constants still inferred** | PC health 100, PC skill 0, strike slack 15 px and clash noise radius 200 (`notes/actions.md:657`). Punch and tie reach, bow range and arrow speed (`engine/src/actions/mod.rs:52-85`) | Combat balance and ranges differ from the original by unknown amounts | M (RE) |
| P2-10 | **Hero-freeing from nets** | `engine/src/actions/items.rs:426` ("hero-freeing UI/order not yet implemented"). `Order::Revive` covers it | Partly done; check that the original's free-teammate cursor and anim match | S |

---

## P3 — cosmetic or rare

| # | Feature | Evidence | Effect | Size |
|---|---|---|---|---|
| P3-1 | Loading screen | `RHloadingscreen.cpp`, `\Loading.pak` (0x6b0870); `DATA/Interface/Loading.pak` exists. No engine code | A blank or instant transition instead of the illustrated loading screen | S |
| P3-2 | Player profiles ("Select player", New / Rename / Delete) | `RHplayerprofilemanager.cpp`, `%s\Profile_%03i`, `\Profiles` (0x6b17bc / 0x6b18dc). Strings `[1]`, `[6]`–`[8]`, `[30]`, `[61]`, `[62]`. `notes/hud-menus.md:106` | A single implicit profile | M |
| P3-3 | Credits and "Show movies" menu entries | Strings `[2]` and `[3]`. The main menu (`engine/src/ui/menu.rs:767-784`) has neither | Intro and outro cannot be replayed; no credits | S |
| P3-4 | User-defined key set (rebinding UI) | String `[23]`, `RHkeyconfig.cpp`. The engine offers WASD / Default 1 / Default 2 only (`engine/src/input/mod.rs`) | No custom bindings | M |
| P3-5 | Graphics options: effect / background animation toggles, resolution | Strings `[42]`–`[46]`, `[49]`, `[50]`, `[54]`, `[55]`, `RHMenuGraphics.cpp`, `RHgraphicconfig.cpp` | Map animations cannot be switched off. Resolution is moot with the scaled renderer | S |
| P3-6 | Dialogue menu buttons (Skip line / End / Stop dialogue) | Strings `[338]`–`[340]`, `RHMenuDialogue.cpp`. Engine popups close on click (`engine/src/main.rs:693-720`) | No explicit skip / stop controls during scripted dialogue | S |
| P3-7 | Rider height and special sprite mode 9 | `engine/src/scene.rs:184` (`+60` for a rider, vfunc `+0xf4`, not modelled). Mask modes 1/2 for state 9 (`notes/rendering.md:67`) | Mounted knights' head-point titbits and occlusion slightly off | S |
| P3-8 | Hero/civilian outline colours | `notes/rendering.md:82` (`[unk]`, the engine uses blue) | Cosmetic | S |
| P3-9 | Exact FMOD 3D rolloff and `.fxg` `param` meaning | `notes/audio.md:90-95` | Positional volume curve approximate | S |
| P3-10 | Turn rate | `engine/src/orders.rs:11` (1/16 step per tick `[inf]`). The Game.exe 0.6/0.7 factor is known (`notes/movement.md:63`) | Slightly different turning feel | S |
| P3-11 | 17 stub natives | `engine/src/script/host.rs:205`. 0 static uses in shipped `.scb` | None with retail data (matters only for mods) | S |
| P3-12 | Item 9 (`FUN_004e0770`, targeted element `0x6e`, HUD frame 5) | No hero carries item 9 in shipped `profile.cpf` slots (`notes/actions.md:666-675`) | None with retail data | S |
| P3-13 | Debug cheats (GOLDENEYE, UBIQUITY, teleport, "Honolulu") | Strings 0x6ac550, 0x6ad17c…, 0x6afad0 | Not part of normal play. The engine has its own F12 debug keys | — |

---

## Proposed work packages (1–3 items each, disjoint file ownership)

Shared hot files (`actions/mod.rs`, `ui/hud.rs`, `main.rs`) are split so that each package owns a **new module**
and touches the shared file only at the one listed hook. The lead merges the hooks.

| WP | Items | Owns (new or primary) | Hooks into (one small edit each) | Notes |
|---|---|---|---|---|
| **WP-A: Hero disguise & spy** | P1-3 beggar disguise, P1-4 spy/listen | new `engine/src/actions/disguise.rs`; `engine/src/world/targets.rs` (listenable arm) | `actions/mod.rs::slot_order` (items 15/18); `ai/perception.rs` (posture `0x14` check) | RE first: element `0x61`/`0x63` → order in PC accept 0x494920, AI disguise test |
| **WP-B: Leg-up** | P1-2 | new `engine/src/actions/legup.rs`; `engine/src/climb.rs` | `actions/mod.rs::slot_order` (item 10); `nav.rs` link caps | RE LittleJohn orders 180–188/199–201 (PC cases 32–41) |
| **WP-C: Shield** | P1-1 | new `engine/src/actions/shield.rs` | `actions/mod.rs::slot_order` (items 6/7); `actions/items.rs` projectile hit (block check) | RE element `0x6a`/`0x15`, anims 128–132 |
| **WP-D: Sherwood production** | P1-5 | `engine/src/campaign.rs` (production model), new `engine/src/ui/production_report.rs` | `script/host.rs` #199/#200 (already recorded); `save/campaign.rs` (version bump) | RE `RHSectorProduction` `FUN_005818c0` and its neighbours |
| **WP-E: Mission stats screen** | P1-6, P3-1 loading screen | new `engine/src/ui/stats.rs`, new `engine/src/ui/loading.rs` | `game.rs::draw_outcome` and the outcome state; `script/runtime.rs` (counters: kills, spares, time, money) | RE `RHMissionStat.cpp` score formula |
| **WP-F: AI completeness** | P2-4 radio call, P2-5 seek variants, P2-1 bush hiding (AI side) | `engine/src/ai/mod.rs`, `engine/src/ai/perception.rs` | — | Bush hiding hero orders 134–137 need one hook in `orders.rs`; give it to this WP if WP-A has not touched perception, otherwise sequence it after WP-A |
| **WP-G: HUD and portrait** | P2-2 clover revive button, P2-3 QuickActions recorder | `engine/src/ui/hud.rs`, `engine/src/actions/quick.rs` | `main.rs` input dispatch | RE `RHWidgetPortrait` `0x5d8353`, QuickAction keys |
| **WP-H: Combat reactions & constants** | P2-6, P2-9, P3-10 | `engine/src/actions/sword.rs`, `engine/src/actions/stats.rs`, `engine/src/orders.rs` | `actions/ids.rs` (new consts) | Mostly RE of `FUN_00475bd0` cases 30–44 |
| **WP-I: Audio options & barks** | P2-7, P2-8, P3-9 | `engine/src/audio/triggers.rs`, `engine/src/audio/spatial.rs`, `engine/src/save/settings.rs` | `ui/menu.rs` Options rows | Settings version bump |
| **WP-J: Menus** | P3-2 profiles, P3-3 credits and movies, P3-4 rebinding | `engine/src/ui/menu.rs`, `engine/src/input/mod.rs`, `engine/src/save/paths.rs` | `game.rs` menu commands | Low priority. Run it after WP-I, because both edit `ui/menu.rs` |

**Suggested order:** WP-A, WP-B and WP-C (dead hero action slots are the most visible gap) in parallel with WP-E;
then WP-D, WP-F and WP-G; then WP-H, WP-I and WP-J. WP-A, WP-B and WP-C each add one arm to
`actions/mod.rs::slot_order`, so the lead should merge them in sequence or pre-create the three match arms that
call into the new modules.

---

## Appendix: decoded order-dispatch tables [bin]

**PC dispatcher 0x496510** (68 cases; ids not listed fall through to the human dispatcher).

Handled by the engine (an engine constant or order exists):
- 14, 16 (crouch)
- 40 (hit)
- 93, 94 (bow)
- 122, 282 (search)
- 124 (purse / pickpocket)
- 168 (net)
- 217, 238 (heal / eat)
- 218 (apple)
- 220 (catapult)
- 241, 248, 323 (ale)
- 243 (wasps)
- 244 (strangle)
- 254 (whistle)
- 25–33 (jump / hop, in the climb code)

No engine handler:

| ids | case target | candidate meaning |
|---|---|---|
| 97–99 | 0x497583, 0x497702, 0x496914 | Robin / Will specials [inf] |
| 125 | 0x49a49a | throw |
| 126 | 0x497850 | pick up item (the engine picks up without this order) |
| 128–132 | 0x498141, 0x498367, 0x4980d9, 0x496c4a, 0x496df6 | |
| 134–137 | 0x497289, 0x4972b1, 0x49729f | bush |
| 138, 139 | 0x49a2c0 | fist / staff blow |
| 170, 171, 173 | 0x499ac5, 0x499d4f, 0x499c8d | |
| 180–188 | 0x497f1f…0x498b7a | LittleJohn |
| 199–201 | 0x498067, 0x49865f, 0x4966ea | LittleJohn |
| 239/271 | 0x49a24b | |
| 240 | 0x49a607 | |
| 242 | 0x49ab05 | |
| 246, 247 | 0x49a9dd, 0x49aa60 | |
| 249 | 0x4990cd | |
| 251–253 | 0x49ab38, 0x49ac34, 0x49aba3 | |
| 301 | 0x498faa | |
| 303/304 | 0x49657a | |
| 305 | 0x499cc3 | |
| 306 | 0x4965cb | |
| 319 | 0x499e57 | |
| 321/322 | 0x49915f | |
| 326 | 0x497289 | |
| 327 | 0x49a3a7 | |

**Human dispatcher `FUN_00475bd0`** (77 cases; ids below 0x28 go to `FUN_00464b20`).

Partly modelled: 40–49 hit / KO / get-up, 59–75 sword, 85–94 bow, 101–103 bodies, 119 carried, 123 punch,
133 netted, 189 wake, 300 KO.

Thin or no engine use:

| ids | case target | meaning |
|---|---|---|
| 104–117 | | crouched and bow-stance reactions |
| 127 | 0x477f76 | |
| 169–173 | 0x47834d…0x477eab | |
| 268, 269 | 0x47868a, 0x4786b2 | |
| 270–281 | | bow-aim variants |
| 295 | | |
| 303–325 | | pseudo-orders |

The pseudo-orders 307–318 are KO / knock-down variants, partly covered through `KNOCKED_FLAT` and `FALL_KO`.
