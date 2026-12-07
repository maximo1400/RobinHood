# Feature-gap audit #2: `rhviewer` after Rounds 24–30 (2026-12-06)

Reviewer: Antigravity (review sub-agent). Scope: re-verify every item from [`review/gap-audit.md`](gap-audit.md) and
[`review/inference-audit.md`](inference-audit.md) against `HEAD` (`25a193e`, Round 30), scan `notes/` and `engine/src/`
for remaining `[unk]` / `[inf]` / stub / unimplemented items, run `rhsmoke`, and produce a refreshed priority list and
work-package plan. Nothing in `engine/` or `game/` was modified.

Size: **S** ≤ 1 day, **M** 1–3 days, **L** > 3 days or substantial new RE.
Status: **Done** = implemented & wired, **Partial** = core works with noted gaps/approximations, **Missing** = not
implemented.

---

## 1. Smoke-test verification (`rhsmoke`)

| Command | Result | Diagnostics |
|---|---|---|
| `cargo run --release --bin rhsmoke -- --seeds 1,2` | **78/78 OK**, 0 failed, 54 party-down defeats, `warn=0 err=0 stuck=0 savemismatch=0` across all 39 missions × 2 seeds | Only 3 missions emitted script diagnostics (all expected / faithful to `Game.exe`): |
| `cargo run --release --bin rhsmoke -- --campaign` | **1/1 OK**, 0 failed — 23 missions won, 30 HQ visits, 55 levels loaded, 6 retries, 12 quit/continue, 27 save round trips, cinematics `["Intro", "Outro"]`, epilogue `91.6 s` | None (`0` errors, `0` warnings). |

**Exact `rhsmoke --seeds 1,2` diagnostics (verified with `-v`):**
- **`Tac03_FoC_MP`** (`diag=1` on seed 1, `diag=3` on seed 2): `[StartUp.ProcessMessage] Trying to confiscate money from a non-human 0x1000073 / 0x1000074 / 0x1000075`. Faithful to `Game.exe` `FUN_005729a0` (`notes/script-runtime.md:155`): the shipped script passes non-human targets to `#229 ConfiscateMoney`.
- **`Tac21_FoB_EC`** (`diag=4` on seed 1, `diag=4` on seed 2): `[StartUp.ProcessMessage] Trying to confiscate money from a non-human 0x1000052 / 0x1000053`. Same faithful `#229` diagnostic as above.
- **`Sherwood`** (`diag=2` on seed 1, `diag=0` on seed 2): `[Zone_de_deployement_8000002d.EnterZone] HQMissionMethod outside the HQ mission`. Expected in standalone (non-campaign) runs because `#174` is gated on `hq.in_hq`.

No stub natives fired in any smoke run.

---

## 2. Re-check of `review/gap-audit.md` (first audit)

### P1 items from Audit #1

| # | Item | Status | Evidence (`file:line`) & remaining delta |
|---|---|---|---|
| P1-1 | Will / MerryManA "Protect with the shield" (items 7 / 6) | **Partial** | Core implemented in `engine/src/actions/shield.rs:50-753`, wired in `actions/mod.rs:2797`, `actions/mod.rs:5511` (`shield_block`), including decoded walk anims 174–177 and escort speed (`shield.rs:180-268`). **Remaining:** blocking runs once at arrow landing (`actions/mod.rs:5511`) rather than per flight step (`FUN_004b82e0`); blocking shape `+0x294` is an inferred 16 px disc (`shield.rs:73`); cover order 319 and soldiers' own shields are not implemented (`notes/actions.md:976-978`). |
| P1-2 | Little John "Give someone a leg-up" (item 10) | **Partial** | Core implemented in `engine/src/actions/legup.rs:50-890`, wired in `actions/mod.rs:2798`, `climb.rs`, `nav.rs`, including decoded headroom (`legup.rs:83-84`) and wall-push get-off (`legup.rs:100-149`, Round 30 fixes). **Remaining:** order 201 (Little John walking with a rider on his hands) is not used (`legup.rs:36`; moving dismounts the rider first). |
| P1-3 | Stuteley "Imitate a beggar" disguise (item 18) | **Done** | Implemented in `engine/src/actions/disguise.rs:54-631`, wired in `actions/mod.rs:2799`, perception check (`disguise_hides`, witness `+0x7e4`), beggar idle anim 242 (`disguise.rs:67,566`), intel ≥ 30 guard inspection (`disguise.rs:81`), and Round 29 alms (`step_beggar_alms`, `set_beggar_coins` `+0xfc`, `OILE` wealth sync, `disguise.rs:82-95,571`). |
| P1-4 | Marian "Spy" / listen (item 15) & listenable targets | **Done** | Implemented in `engine/src/actions/disguise.rs:56-79,308,403,586-626` (orders 251–253, 25-tick listen, 750 iso px unblip scan), wired in `actions/mod.rs:2800` and `world/targets.rs:45,157,523-535` (`TARGET_FLAG_LISTENABLE` one-shot `ActivatedByListenable`). |
| P1-5 | Sherwood production zones & between-mission production report | **Partial** | Core production model (`engine/src/campaign.rs:444-650, 1904-2090`), report modal (`engine/src/ui/production_report.rs:1-426`), `#199/#200` + `#239 Debrief` wiring (`script/host.rs:774-795,1200-1205`), camp zone snapshot (`game.rs:746-770`), and ammo restocking (`campaign.rs:2042`, `game.rs:661-665`) are implemented and saved (`save/campaign.rs:183,370`). **Remaining:** (a) trained `Member::exp[0..2]` is never applied to hero `melee_skill`/`ranged_skill` in `game.rs:637-668` or `actions/mod.rs:1930-1962`; (b) walking a hero *out* of a Sherwood zone never calls `assign_production(b, None)` (`game.rs:760-768`); (c) `#200` spawn points do not spawn visual item stacks or trophies in Sherwood. |
| P1-6 | Mission statistics / score screen | **Done** | Implemented in `engine/src/ui/stats.rs:1-780` (two-page Debrief → Statistics modal on `PIC 0x93`, exact `RHMissionStat` score formula, spared %, duration, money, recruits, losses), fed by `script/runtime.rs:436-465` and `game.rs`. Round 30 excluded dynamic alms/purse coins from `coffer_score` (`script/runtime.rs:553`). |

### P2 items from Audit #1

| # | Item | Status | Evidence (`file:line`) & remaining delta |
|---|---|---|---|
| P2-1 | Active bush hiding (orders 134–137) | **Done** | Implemented in `engine/src/actions/bush.rs:1-148` (orders 134–137, `ambush_posture` unseen for mission-start 134/136 `[bin]`, crouch-dive 135→136→137 kept as `[inf]` playtest feature) and `engine/src/ai/ambush.rs:1-220` (decoded `FUN_004387e0`, ±(100, 57.358) box, glance anims 202–205). |
| P2-2 | Revive a "lucky" (clover) hero from portrait | **Done** | Portrait clover / show-captor button (`BTTN 0x0a5`) wired in `engine/src/ui/hud.rs:126-127, 1035-1085, 1349-1366, 1707-1710` and `engine/src/main.rs:984-988` (`UiAction::CloverRevive` → `scene.clover_revive`). |
| P2-3 | QuickActions state machine | **Done (WP-6)** | 3-slot per-hero `QuickActions` implemented in `engine/src/actions/quick.rs:1-566`, capturing all 13 `QuickCommand` types, plan mode, HUD plan button (`BTTN 0x01`, `ui/hud.rs`), horn launch/clear, portrait pips, precondition validation, direct-order abort, transitioning wait, and save v13 (`main.rs`, `notes/actions.md:335`). WP-6: `+0x538` = type-3 titbit marker id (icon = `PICC 0x10` sub-type, per-handler [bin]), msg `0xa` hover preview (`0x5c77f0`, blinking), selected heroes' markers always drawn, slot-button icons, simple types 1 crouch / 2 get up / 3 character click [bin], one order per plan (msg 6) [bin]. Residual [inf]: icons for engine-only commands, blink period, who clears the shown flag. |
| P2-4 | Soldier intel radio call / reconnaissance report | **Done (WP-3)** | Implemented in `engine/src/ai/radio.rs:1-493` (officer reach 1400, report states `0x79/0x7a/0x60..0x62`, officer gather `0x5a/0x63..0x69`, group states `0x6a..0x6c`, pointing anim 206). WP-3: barks `0x0d..0x11`/`0x43..0x45` emitted with decoded flags (`0x102` report, else 0) via `Ai::radio_barks` → `GameplayAudio`; `0x60` ends on bark end (`0x3b`, `drain_bark_ends` → `Ai::radio_bark_ended`) or 150 ticks [bin], 30 ticks headless [eng]; kind-3 route spread `step = (n-1)/(count-1)` and first-member-only look flag decoded (`0x428d1b..0x428e13`) [bin]; missing man's route = his `RAIL` [inf]. |
| P2-5 | Seek-point search variants | **Done** | Implemented in `engine/src/ai/mod.rs:170-185, 2617-2750` (`SEEK_FLAG_QUICK = 0x08` with availability `< 90` / neighbour clear and target shrink; directional search `preferred_dir != 666` with `% 15` binning and flag-2 directional look; `0x2d` end-of-search bark suppression; `0x486f50(0x14, 1)` verified as a release-build `ret 8` no-op at `ai/mod.rs:2737`). |
| P2-6 | Hero hit & knock-down reactions in crouch and bow stance | **Done** | Implemented in `engine/src/actions/sword.rs:528-655` (`HitPosture::{Standing, Crouched, Bow, Sword}` mapping 40/42/111/104, 41/43/112/105, 44/46/114/107, 49/117/110, plus Round 27 `SWORD_DAZED` 103 when KO meter > 40). |
| P2-7 | Inferred bark mapping and cooldowns | **Done** | Decoded in Round 27 across `engine/src/audio/triggers.rs:22-317` (all 37 PC `vtable+0x104` callers, all 115 NPC `FUN_00418c40` callers, exact global/per-hero/NPC scoped cooldowns, `#264 ForbidNPCRemark`, Round 30 same-tick dedup & fatal-hit priority). Only 3 minor NPC labels (`CV_ALE` 88, `CV_GOLD` 96, `VP_CRUSH` 108) and weapon/armor class lookup remain `[inf]` (`triggers.rs:156,162,170,1714-1729`), plus radio barks (`P2-1` below). |
| P2-8 | Options: Comments volume / frequency | **Done** | Implemented in `engine/src/save/settings.rs:12,40-53,140-147` (v3+), `engine/src/ui/menu.rs:93-95,1451-1463`, `engine/src/audio/mixer.rs`, and `engine/src/audio/triggers.rs:266-285` (exact 10-tier `0x49c029` cascading switch). |
| P2-9 | Hero constants still inferred | **Partial** | Most headline items from Audit #1 are now `[bin]`: PC health `100` (`actions/mod.rs:178`), PC melee/ranged skills (`actions/stats.rs:275-276`), strike slack `0.0` (`actions/mod.rs:181`), punch/body reaches `30/40/39` (`actions/mod.rs:58-64`), bow ranges/damages/flight (`actions/stats.rs:19-165`), throw ranges `345.9/230.6` (`actions/mod.rs:86-94`), hearing noise table (`actions/mod.rs:255-269`). **Remaining `[inf]`:** bowstring noise `60`, sword clash `200`, thrown missile speeds/arcs, net catch radius `40`/timers, ale offset `25`, KO accumulation formula (`notes/actions.md:667,739,792-817`). |
| P2-10 | Hero-freeing from nets | **Partial** | Non-Stuteley heroes *are* trapped (`engine/src/actions/items.rs:456-467`) and freed by teammates via `Order::Revive` (`actions/mod.rs:4725`, `game.rs:1518`, `main.rs:1492,1719`, `item_tests.rs:1071-1099`). **Remaining:** stale doc comment at `items.rs:438` claims heroes aren't trapped, and exact original free-teammate cursor/animation parity vs `Game.exe` is still unverified. |

### P3 items from Audit #1

| # | Item | Status | Evidence (`file:line`) & remaining delta |
|---|---|---|---|
| P3-1 | Loading screen | **Done** | Implemented in `engine/src/ui/loading.rs:1-382` (`Loading.pak` 3-frame RGB565 quadratic mask reveal, `DEFAULT.RES TEXT 0x25` stage labels). |
| P3-2 | Player profiles ("Select player", New / Rename / Delete) | **Done** | Implemented in `engine/src/save/paths.rs:4,223-575` (with Round 30 recovery backup, non-clobbering IDs, `#`-in-name fix, per-file migration), `engine/src/ui/menu.rs:44,1842-1845`, `main.rs`, and `game.rs`. |
| P3-3 | Credits and "Show movies" menu entries | **Done** | Implemented in `engine/src/ui/menu.rs:1375-1376, 2636-2750` (`PIC 0x134` sliced scrolling credits at 50 px/s, `Intro.vid` + `Outro.vid` unlocked at campaign progress 100 in `save/paths.rs:223`). |
| P3-4 | User-defined key set (rebinding UI) | **Done** | Implemented in `engine/src/ui/menu.rs:1563-1575` (`MenuScreen::Shortcuts`, 28 DIK slots, Round 30 cancel/preset draft fix), `engine/src/input/mod.rs`, `engine/src/save/settings.rs` (v4 `[custom_keys]` with validation), and `engine/src/main.rs` (Round 30 `Space`/`Tab`/arrow precedence fix). |
| P3-5 | Graphics options: effect / background animation toggles, resolution | **Done (WP-4)** | `MenuSettings` (`engine/src/ui/menu.rs:96-100,1465-1529`) has `transparent_shadows`, `alpha_fov`, `display_outlines`, `auto_continue_melee`, and `upscale_mode` (Nearest/Smooth/Sharp 2x). WP-4: `[50]`/`[49]` toggles in Options, `settings.toml` v5 (v4 migrates to both on), honoured by `Scene::ambient_frozen` (`*fx.rhs` elements = effects, other FLIM elements = background; split and freeze behaviour [inf], original consumer [unk]). Resolution remains moot with the resizable scaled renderer. |
| P3-6 | Dialogue menu buttons (Skip line / End / Stop dialogue) | **Missing** | `engine/src/main.rs:1151-1155, 1307` only dismisses the single front popup on click/key; `RHMenuDialogue.cpp` buttons (`TEXT [338]–[340]`) are not implemented. |
| P3-7 | Rider height (`+60`) and special sprite mode 9 | **Done / mode 9 [unk]** | WP-4: `Sprite::head_point_at(.., rider)` uses `HEAD_Z_RIDER = 60` instead of 45 for riders [bin `0x478c20`]. Posture 9 is set only by human action 0x12c (`0x477349`); no issuer found, so mask modes 1/2 stay unmodelled [unk] (`notes/rendering.md`). |
| P3-8 | Hero/civilian outline colours | **Done (WP-4)** | Decoded from the actor constructors [bin]: PCs green (`FUN_0048f280`), civilians blue (`FUN_0046ffe0`), VIP civilians / armoured soldiers purple, soldiers red; `render::sprite_infos`, test `outline_colours_follow_actor_constructors`. Allies green [inf]. |
| P3-9 | Exact FMOD 3D rolloff and `.fxg` `param` meaning | **Done (WP-8)** | `RHsoundgeometry.cpp` software rolloff, iso Y-scale `1.7434468`, dead-zone pan, and zoom radii are decoded and implemented in `engine/src/audio/spatial.rs:1-150` (Round 27 + Round 30 zoom cap). **Remaining:** `.fxg` `unk` (`a`) field and `LOUD` `count`/`volume_extra` meanings (`notes/audio.md:112-113`). |
| P3-10 | Turn rate | **Done** | Decoded and implemented in `engine/src/orders.rs:8-84, 331` (`step_turn`, `step_turn_fast`, `step_turn_inertial`, `TURN_SPEED_FACTOR = 0.6`, `TURN_MIN_STEP = 0.7` applied in `Mover::step`). |
| P3-11 | 17 stub natives | **Missing** | Unchanged at `engine/src/script/host.rs:208-212` (`22, 23, 25, 104–108, 136, 141, 153, 154, 157, 176, 190, 225, 238`); 0 static calls in shipped `.scb`. |
| P3-12 | Item 9 (`FUN_004e0770`, element `0x6e`, anim 184) | **Missing** | Still unimplemented; unused in shipped `profile.cpf` slots (`notes/actions.md:1007`). |
| P3-13 | Debug cheats (`GOLDENEYE`, `UBIQUITY`, `"Honolulu"`) | **Skipped** | Intentionally omitted (superseded by F12 debug keys). |

---

## 3. Re-check of `review/inference-audit.md` (Rounds 28–30)

All 16 items listed under "Resolved" were verified against current code, along with the 3 items in "Still open":

| # / Rank | Item | Status | Evidence (`file:line`) & residual notes |
|---|---|---|---|
| #1 | Beggar disguise sight rule & idle anim 242 | **Done** | `engine/src/actions/disguise.rs:24-28, 67, 563-567` (`BEG = 242`), `ai/perception.rs` (`disguise_hides`). |
| #2 / Rank 12 | Coin `+0xfc` flag & beggar alms | **Done** | `engine/src/actions/disguise.rs:82-95, 520-572` (`step_beggar_alms`, `set_beggar_coins`), `world/bonuses.rs:256-272` (`spawn_coin_drop`), `actions/items.rs:420-427`, `script/runtime.rs:553` (dynamic coins excluded from `coffer_score`). |
| #3 | Bush hiding reveal / mission ambush pose | **Done** | `engine/src/actions/bush.rs:86-92` (`ambush_posture`: 134/136 standing unseen by all observers). |
| #4 | Leg-up headroom `FUN_0049ff70` | **Done** | `engine/src/actions/legup.rs:15-17, 82-84` (`HEADROOM_TOP = 90`, `HEADROOM_BOTTOM = 50`), `ai/perception.rs:94-96` (`WOAW_PROJECTION` mode 1). |
| #5 / #16 | Exact sight-line test (no `MIN_CHORD`) | **Done** | `engine/src/ai/perception.rs:42-54, 84-97` (`Plane::three`, `Prism::{flat, flags}`, `WOAW_SIGHT` mode 2). Residual `[inf]`: target look height (`TARGET_HEIGHT = 30` / `TARGET_CROUCHED = 18`, `perception.rs:23-25`). |
| #6 | Pixel-exact cursor picking (`FUN_005b9e30`) | **Done** | `engine/src/formats/bank.rs` (`SpriteBank::pixel`), `engine/src/game.rs:1401-1421` (`on_body`, Round 30 fallback & shared bank). |
| #7 | Leg-up get-off spot (`FUN_004f5e50`) | **Done** | `engine/src/actions/legup.rs:93-149` (50 passes, Round 30 collinear/portal fixes). Residual `[inf]`: mover box size (`nav.size`) and wall-normal orientation (`notes/actions.md:1033`). |
| #8 | Shield-walk side 176 / 177 | **Done** | `engine/src/actions/shield.rs:18-21, 63-66, 193` (`walk_anim`). |
| #9 | Shield-walk escort speed | **Done** | `engine/src/actions/shield.rs:22-24, 253-267` (`walk_speed`: ×1 / ×1.5 / ×2). Residual `[inf]`: plain shield walk keeps ×1 (`shield.rs:252`). |
| #10 | Drawbridge rope reach (6 / 16 px) | **Done** | `engine/src/world/targets.rs` (`TARGET_REACH = 6`, `TARGET_REACH_CROUCHED = 16`, `approach`). |
| #11 | Bush-check box ±(100, 57.358) & side glance | **Done** | `engine/src/ai/ambush.rs:43-52` (`in_bush_box`, same-area check, `npc_glance` 202–205). Residual `[inf]`: area `-1` fallback & `AMBUSH_CHECK_TICKS` fallback (`ambush.rs:28-30, 47`). |
| #12 | Radio report / pointing anim 206 | **Partial** | `engine/src/ai/radio.rs:97-104` (`POINT_ANIM = 206`). Residual `[inf]`: radio barks unemitted, so `REPORT_TICKS = 30` stands in for bark-end event `0x3b`; `GATHER_MAX_TICKS = 400` kept as `[eng]` safety net. |
| #13 | KO star anchor (lying only) | **Done** | `engine/src/render.rs` (`KO_STAR_ACTIONS` = 48 / 108 / 115). Residual `[eng]`: phase offset by sprite index instead of `rand()`. |
| #14 | Lost-enemy search gate `FUN_00438cb0(2, 0)` | **Done** | `engine/src/ai/mod.rs:2618` (`lost_enemy_search_allowed(0, false, 0)`). |
| #15 | QuickActions `[285]` plan button (`BTTN 0x01`) | **Done** | `engine/src/ui/hud.rs` (`PlanQuickAction` at `W - 60, 13`; Round 30 gave Objectives `DEFAULT.RES BTTN 0x3d` parchment art and fixed 800×600 `PAUSED` overlap). |
| Rank 13 | Engine crouch-dive into bushes (135→136, reveal 60/120 px) | **Engine choice** | `engine/src/actions/bush.rs:22-27, 95-120`, `ai/ambush.rs:55-56`. No player trigger exists in `Game.exe`; intentionally kept as a playtest feature (`[inf]`). |
| Rank 14 | `EmbTut` soldier 58 patrol & building-door patrols | **Done** | Verified `Path 11 wp 0` ends in `[Face(7), Post]`; building-door interior patrol stall and Round 30 interior perception leak fixed (`ai/mod.rs`). |

---

## 4. New gaps found from notes, stub-handler greps, and code inspection

Grepping `notes/*.md`, `NOTES.md`, and `engine/src/` for `[unk]`, `[inf]`, `not implemented`, `not done`, `not yet`, `TODO`, and `stub` turned up these previously unlisted or newly visible gaps:

1. **Sherwood training & campaign hero XP loop is disconnected (`game.rs:637-668`, `actions/mod.rs:1930-1962`, `script/runtime.rs:426-431`):**
   - `Campaign::apply_production` (`campaign.rs:2009, 2019`) trains `Member::exp[0]` (combat) and `Member::exp[1]` (archery), and `save/campaign.rs:81` persists them, but `GameFlow::apply_campaign_to_scene` (`game.rs:637-668`) copies only `m.health` and `m.ammo`. Deployed heroes always use static `profile.cpf` `pc_skills` (`actions/mod.rs:1931`), and `Scene::ranged_skill` (`actions/mod.rs:1947-1962`) checks only `soldier_ranged_skills` (returning `0` for every hero).
   - Heroes also never gain combat/archery XP during missions (`SCORE_LEVEL_UP_BONUS` in `script/runtime.rs:429` only counts script `#242 SetExperiences`).
   - In Sherwood (`game.rs:749-770`), `c.assign_production(b, Some(kind))` is called only when `zone_kind` is `Some`; walking a hero *out* of a production zone never clears their previous assignment (`assign_production(b, None)`).
2. **`RangedProfile::hit_chance` is parsed and tested, never used (`actions/stats.rs:91-129`, `actions/mod.rs:5032-5065`):**
   - `notes/actions.md:358` notes the engine fires accurately without miss jitter. Because `launch_arrow` ignores `hit_chance`, hero archery training (`exp[1]`) has no accuracy effect and drunk enemy archers (`notes/ai.md:385`) only suffer slower reload, not missed shots.
3. **Live dialogue audio ducking missing (`notes/audio.md:115`, `audio/mixer.rs`):**
   - `Game.exe` `0x5a76f7` applies a `0.3` gain multiplier to FX, Comments, and Music while spoken dialogue plays. `Mixer` does not implement dynamic bus ducking yet.
4. **Little John's dedicated body-carry animations (`185–188`) unwired (`notes/actions.md:1007`, `actions/mod.rs:2430,2447`):**
   - Element `0x65` (skill 25/26) uses anims `185` take / `186` hold / `187` walk / `188` drop (with body drawn `118/120`, `119/121`, `178/179`). Currently all heroes use `TAKE_BODY` (`101`) / `LEAVE_BODY` (`102`).
5. **Parsed-only / stored-only stubs found in engine:**
   - `world/bushes.rs:52-66` (`NLIP` archery vantage paths / `shooting_points`): parsed from `.rhm` and exposed by `Scene::archery_at` (`scene.rs:941`), never queried by `ai/mod.rs`.
   - `world/patches.rs:29, 264-270` (`PatchState::flag_c`, `#254 SetPatchFlagC`): stored via `WorldOp::PatchFlagC` (`script/runtime.rs:643`), never read.
   - `script/world.rs:154` (`Entity::combat_trainer`, `#214 DeclareAsCombatTrainer`): stored & saved (`save/mission.rs:1447`), never read by AI/actions.
   - `world/patches.rs:436-465` (`notes/world-objects.md:81`): multi-group patches switch `active` (masks/obstacles/doors/`IsPatchActive`) immediately on `ActivatePatch` instead of waiting for opening anim 149 to finish.
   - `ai/perception.rs` (`notes/ai.md:229`): the `×1.5` visibility multiplier for moving targets is not modelled.
   - `campaign.rs:1936-1938`: `#200 AddProductionZonePoint` locations are only counted for `spawn_points * 5` reserve cap; no visual item stacks or trophies (`ProductionKind::Trophies`) are spawned on the Sherwood map.
6. **Stale comments / test allowlist (housekeeping):**
   - `engine/src/script/tests.rs:126` (`ALLOWED_STUB_HITS`) still lists 14 natives (`17, 165–171, 174, 199, 200, 241, 258, 262`) that are now real in `host.rs:208`.
   - `engine/src/actions/items.rs:438` claims non-Stuteley heroes are not trapped (they are at lines `456–467`).
   - `engine/src/world/patches.rs:8`, `notes/world-objects.md:35,51,332`, and `notes/script-runtime.md:179` still describe implemented features (`#233`, `#67/#68/#72/#73`, `#254`, `#263`, minimap reveal save) as stubs / not done.

*(Note: `NOTES.md:96` also mentioned `#170` team skill requirements, defence missions, and campaign map description overflow — all three are now **Done** in `campaign.rs:1453-1458`, `campaign.rs:1039-1040,1250`, and `ui/campaign_map.rs:245-307`.)*

---

## 5. Prioritised remaining gaps

### P1 — player-visible gaps in normal play

| # | Gap | Evidence (`file:line`) | Player-visible effect | Size |
|---|---|---|---|---|
| **P1-1** ✅ **Done (WP-1)** | **Sherwood training XP & zone-unassign loop** — decoded: member = PC experience object `+0x1c4` (`0x55bc90`/`0x51d480`); levels drive arrow scatter (`0x47bee9`) and melee award (`0x47e89b`), *not* vfunc `+0x124/+0x128` skills (static profile); in-mission XP `0x4739af` / `0x47e8d1`, level-up score `0x49fcbb`; zone list rebuilt by `0x580520` | `game.rs:637-668`, `game.rs:749-770`, `actions/mod.rs:1930-1962`, `script/runtime.rs:426-431` | Training Merry Men in Sherwood combat/archery zones raises `Member::exp` in the report, but has zero effect in missions; walking a hero out of a Sherwood zone leaves them stuck assigned; in-mission combat/archery XP level-ups never occur. | **M** |
| **P1-2** ✅ **Done (WP-1)** | **Arrow accuracy (`RangedProfile::hit_chance`) unused** — decoded `0x47be4e..0x47bf48` hit roll + velocity scatter, wired in `Scene::arrow_scatter` | `actions/stats.rs:91-129`, `actions/mod.rs:5032-5065`, `notes/actions.md:358`, `notes/ai.md:385` | All hero and enemy arrows fire with 100% accuracy regardless of distance, archery skill, or drunk penalty; archery training cannot improve hit chance. | **S** |
| **P1-3** | **Dialogue menu controls (Skip line / End / Stop)** | `main.rs:1151-1155, 1307`, `RHMenuDialogue.cpp`, `Level.res TEXT [338..=340]` | Players must click through every line of long scripted cutscenes one popup at a time with no "End/Stop dialogue" control. | **S** | **Done (round 32, WP-2)**: decoded `RHMenuDialogue` (`0x52a6e0..0x52bfd0`): `BTTN 0x91` Skip to next line (`[338]`) / `BTTN 0x92` End of dialogue (`[339]`), auto-advance on voice end (`FUN_0052b530`); `[340]` unused **[unk]**. `ui/dialogue.rs`, `main.rs` (`dialogue_skip_line` / `dialogue_end`, `dialog_groups`), notes/hud-menus.md. |
| **P1-4** | **Live dialogue audio ducking (0.3×)** | `notes/audio.md:115`, `audio/mixer.rs` (`Game.exe` `0x5a76f7`) | Full-volume ambient SFX, barks, and music play over spoken mission dialogue instead of ducking to 30%. | **S** | **Done (round 32, WP-2)**: FX/Music/Comments ×0.3 (Dialogue unducked), instant, for the whole dialogue-menu lifetime (ctor `FUN_005a99b0` / dtor `FUN_005a99c0`, `ApplyVolumes` `0x5a7660`). `Mixer::dialogue_duck`, `Audio::set_dialogue_ducking`, notes/audio.md §3. |

### P2 — partial or approximate features

| # | Gap | Evidence (`file:line`) | Player-visible effect | Size |
|---|---|---|---|---|
| **P2-1** ✅ WP-3 | **Radio report barks & missing-comrade route spread** | `ai/radio.rs:51-58, 97-98`, `audio/triggers.rs` | Guards reporting to an officer and officers instructing a search group are silent (and report duration is a fixed 30 ticks instead of bark length); missing-comrade searches cluster on one point instead of spreading along the comrade's patrol. | **S** |
| **P2-2** ✅ WP-5 (soldier AI open) | **Shield mid-flight blocking, cover order 319 & soldier shields** | `actions/mod.rs:5511`, `actions/shield.rs:73`, `notes/actions.md:976-978` | Arrows are checked against raised shields once at landing rather than per flight step; teammates cannot take cover behind a bearer (order 319); enemy shields are unmodelled. (Round 33: soldier shield / phalanx AI done, see WP-5 status.) | **M** |
| **P2-3** ✅ WP-6 | **QuickActions hover path preview, slot icons & simple actions** | `actions/quick.rs:1-20`, `ui/hud.rs`, `notes/actions.md:335` | Hovering a planned QuickAction pip does not preview the queued route (msg `0xa`), and pips lack per-action icons (`+0x538[3]`). | **M** |
| **P2-4** ✅ WP-5 | **Little John body-carry anims (185–188) & leg-up walk (201)** | `actions/mod.rs:2430,2447`, `actions/legup.rs:36`, `notes/actions.md:1007` | Little John carries bodies using standard animations instead of over-the-shoulder 185–188; ordering him to move with a rider dismounts the rider instead of walking with them (201). | **S** |
| **P2-5** ✅ WP-3 | **AI archery vantage paths (`NLIP`) & movement visibility (`×1.5`)** | `world/bushes.rs:52-66`, `ai/mod.rs`, `ai/perception.rs:23-25`, `notes/ai.md:229` | Enemy archers ignore authored `NLIP` shooting positions; running/walking heroes get the same visibility score as stationary ones (missing `×1.5` movement group); target look height `+30/+18` stays `[inf]`. | **M** |
| **P2-6** ◐ WP-8 (partial) | **Remaining `[inf]` combat, item & AI constants** | `actions/mod.rs:261,268`, `actions/items.rs:15-54`, `notes/actions.md:667,739,792-817`, `notes/ai.md:346,392,533` | Bowstring/clash noise radii, thrown missile speeds/arcs, net catch radius/timers, ale offset, KO accumulation, and AI search/look timers differ from `Game.exe` by unverified amounts. | **M (RE)** |
| **P2-7** ✅ WP-7 | **Multi-group patch activation delay, `#254 PatchFlagC` & `#214 CombatTrainer`** | `world/patches.rs:29,264,436-465`, `script/world.rs:154`, `notes/world-objects.md:81` | Drawbridges/gates toggle walk/sight/door state immediately on activation instead of when anim 149 finishes; `#254` and `#214` flags are recorded without runtime behaviour. | **S** |
| **P2-8** ✅ WP-7 (piles; trophies [unk]) | **Sherwood `#200` camp prop stacks & trophy display** | `campaign.rs:1929-1940`, `script/host.rs:786-795`, `game.rs:746-770` | Produced camp reserves and won trophies do not appear as physical piles/props at the `#200` production zone points in Sherwood. | **S** |

### P3 — cosmetic, minor parity, or rare

| # | Gap | Evidence (`file:line`) | Effect | Size |
|---|---|---|---|---|
| **P3-1** ✅ WP-4 | **Graphics options: background & effect animation toggles** | `ui/menu.rs:96-100,1465-1529`, `save/settings.rs`, `Level.res TEXT [42..50]` | Players cannot switch off background or effect animations in Options. | **S** |
| **P3-2** ✅ WP-4 (mode 9 [unk]) | **Rider head height (`+60`), sprite mask mode 9 & hero/civilian outline colours** | `scene.rs:184,212`, `render.rs:730-779`, `notes/rendering.md:67,82` | Mounted knights' head-point titbits sit 15 px low; state-9 mask modes 1/2 unmodelled; hero/civilian occluded outlines use inferred blue. | **S** |
| **P3-3** ◐ WP-8 (labels open) | **Audio format metadata & 3 `[inf]` NPC bark labels** | `notes/audio.md:112-114`, `audio/triggers.rs:156,162,170,1714-1729` | `.fxg` `unk` field and `LOUD` `count`/`volume_extra` unused; weapon/armor impact classes inferred from actor codes instead of `profile.cpf` vtable `+0x110/+0x114`; `CV_ALE`/`CV_GOLD`/`VP_CRUSH` callers unverified. | **S** |
| **P3-4** ✅ WP-7 (rescue order [inf]) | **Hero-freeing from nets cursor/anim parity & stale stub comments** | `actions/items.rs:438`, `world/patches.rs:8`, `script/tests.rs:126`, `notes/world-objects.md:35,51,332`, `notes/script-runtime.md:179` | Minor parity check for teammate net rescue; cleans up misleading stale stub comments and `ALLOWED_STUB_HITS`. | **S** |
| **P3-5** | **17 uncalled stub natives & unused item 9** | `script/host.rs:208-212`, `notes/scripts.md:510`, `notes/actions.md:1007` | Zero impact on shipped retail data (0 static calls in `DATA/Levels/*.scb`; item 9 absent from `profile.cpf` slots). Matters only for custom mods. | **S** |

---

## 6. Proposed work packages (1–3 items each, disjoint file ownership)

Work packages are grouped into waves so packages in the same wave have **strictly disjoint file ownership**. Shared
hooks are isolated to follow-up waves.

| Wave | WP | Items | Owns (exclusive) | Notes / sequencing |
|---|---|---|---|---|
| **1** | **WP-1: Sherwood XP, zone unassign & arrow accuracy** | P1-1, P1-2 | `engine/src/campaign.rs`, `engine/src/game.rs`, `engine/src/actions/stats.rs`, `engine/src/actions/mod.rs`, `engine/src/script/runtime.rs` | Wire `Member::exp[0..2]` into hero `melee_skill`/`ranged_skill`, clear unassigned Sherwood zones (`assign_production(b, None)`), add in-mission XP & `xp_score`, apply `RangedProfile::hit_chance` scatter in `launch_arrow`. |
| **1** | **WP-2: Dialogue controls & live ducking** | P1-3, P1-4 | `engine/src/audio/mixer.rs`, `engine/src/audio/mod.rs`, `engine/src/main.rs`, `engine/src/script/player.rs` | Add `0.3×` dynamic bus ducking during active dialogue voices (`0x5a76f7`); add Skip Line / End / Stop dialogue buttons (`TEXT [338..=340]`) to dialogue popups. |
| **1** | **WP-3: Radio barks, comrade spread & AI archery/vision** | P2-1, P2-5 | `engine/src/ai/radio.rs`, `engine/src/ai/mod.rs`, `engine/src/ai/perception.rs`, `engine/src/audio/triggers.rs`, `engine/src/world/bushes.rs` | Emit radio/officer barks (`0x0d..0x11`, `0x43..0x45`), spread kind-3 missing-comrade searchers along the comrade's `RAIL`, wire `NLIP` `shooting_points` into archer AI, and add the `×1.5` moving-target visibility multiplier. |
| **1** | **WP-4: Rendering polish & graphics toggles** | P3-1, P3-2 | `engine/src/render.rs`, `engine/src/scene.rs`, `engine/src/ui/menu.rs`, `engine/src/save/settings.rs` | Add background/effect animation toggles in Options & `settings.toml`; add `+60` rider head height in `head_point_at`, verify outline colours & sprite state-9 mask modes. |
| **2** | **WP-5: Shield flight check, Little John carry & leg-up walk** | P2-2, P2-4 | `engine/src/actions/shield.rs`, `engine/src/actions/legup.rs`, `engine/src/actions/ids.rs` (+ hook in `actions/mod.rs`) | Run after **WP-1** (touches `actions/mod.rs`). Move shield block check into projectile flight stepping, implement order 319 / soldier shields, wire Little John carry 185–188 and rider-walk 201. |
| **2** | **WP-6: QuickActions preview & slot icons** | P2-3 | `engine/src/actions/quick.rs`, `engine/src/ui/hud.rs` (+ hook in `main.rs`) | Run after **WP-2** (touches `main.rs`). Add hover route preview (`msg 0xa`), per-slot icons, and simple-action types 1–3. |
| **2** | **WP-7: Patch timing, Sherwood props & stub hygiene** | P2-7, P2-8, P3-4 | `engine/src/world/patches.rs`, `engine/src/world/bonuses.rs`, `engine/src/script/world.rs`, `engine/src/script/tests.rs`, `engine/src/actions/items.rs` (+ hooks in `script/runtime.rs`, `campaign.rs`) | Run after **WP-1** (touches `script/runtime.rs`, `campaign.rs`). Delay multi-group patch `active` until anim 149 completes, decode/wire `#254`/`#214`, spawn Sherwood `#200` visual reserve piles, verify hero net rescue, clean stale stub comments & `ALLOWED_STUB_HITS`. |
| **3** | **WP-8: RE constants, audio metadata & mod stubs** | P2-6, P3-3, P3-5 | `engine/src/formats/fxg.rs`, `engine/src/formats/loud.rs`, `engine/src/script/host.rs`, `notes/*.md` (+ constant hooks in `actions/` and `audio/triggers.rs`) | Run after Waves 1–2. Low-risk RE pass on remaining `[inf]` combat/item/AI constants, `profile.cpf` weapon/armor classes, `.fxg`/`LOUD` fields, and (optionally) the 17 uncalled mod natives. |

**Recommended priority:** Execute **Wave 1** (`WP-1` + `WP-2` + `WP-3` + `WP-4`) in parallel first — that clears all four remaining **P1** items in one pass without merge conflicts — then **Wave 2** (`WP-5`, `WP-6`, `WP-7`) in parallel, and treat **Wave 3** (`WP-8`) as optional polish.

---

## WP-3 / WP-4 status (completed)

- **WP-3** ✅ — radio barks [bin] with bark-end feedback; kind-3 route spread [bin] (route source [inf]);
  `×1.5` is the sword-stance group `{7,10,11}` of `FUN_00489680` [bin] (not a moving-target factor:
  walk ×3 / run ×20 were already modelled); `NLIP` archer vantage AI [inf] (sector fields `+0x7c..+0x80`
  [bin], consumer [unk]). Tests: `radio_barks_emit_and_play_through_gameplay_audio`,
  `missing_comrade_report_spreads_searchers_along_comrade_rail`, `archer_moves_to_nlip_shooting_point_and_fires`,
  `sword_stance_visibility_multiplier_is_one_point_five`, `movement_vis_mult_covers_all_groups`.
- **WP-4** ✅ — animation toggles + settings v5 (test `settings_round_trip` covers v4→v5); rider head +60
  [bin]; outline colours [bin]; state-9 mask modes remain [unk]. Tests: `animation_toggles_freeze_ambient_elements`,
  `fx_rhs_names_classify_effect_elements`, `rider_head_point_is_sixty_above_feet`,
  `outline_colours_follow_actor_constructors`.

## WP-7 status (completed)

- **P2-7** ✅ — `ActivatePatch` decoded [bin] (`FUN_00550150` / `FUN_00550070` / `FUN_00550220` /
  element tick `FUN_004aa2f0`): with `a1`, `patch+0` (`IsPatchActive`), the door lock swap and the
  FACE / WOAW lists change only when group 149 ends; a repeat call completes a pending opening; a
  repeatable `a1` patch closes with 149 played backwards (none shipped; engine shows 148 [eng]).
  `#254 SetPatchFlagC`: `patch+0xc` has no reader besides the serializer (byte-displacement scan)
  [bin], kept stored + saved. `#214 DeclareAsCombatTrainer`: `+0x496` invulnerable (`0x471e54`,
  `0x482203`, shared soldier handlers) and `+0xa39` no sword-stance step (`FUN_0047e1e0` returns at
  `0x47e263`) [bin]; wired via `Actions::invulnerable` + an AI hold-ground hook. Tests:
  `patch_activation_waits_for_group_149`, `sherwood_combat_trainer_is_invulnerable`,
  `multi_group_patches_finish_opening`.
- **P2-8** ✅ — Sherwood reserve piles `FUN_00580b70` [bin]: `min(5, left)` per `#200` point, laid
  as ordinary bonus pickups (hidden pile pool allocated at HQ load [eng]); leaving recounts the
  stock from the piles left (`FUN_00580430`) [bin]. Test `sherwood_reserve_piles_and_recount`.
  **R35:** the trophy relics are done. A pickup pushes the relic subtype onto `campaign+0x84` (`0x497ade` →
  `FUN_00456af0`) [bin], and `Campaign::relics` is saved in campaign v6. Sector 12 lays them in order
  (`FUN_00580e80`, `BonusSystem::spawn_trophies`, display only [eng]). The `SherwoodOutro` epilogue loads
  only with 7 or more relics (WinMain `0x40b5d6`) [bin]. Tests: `sherwood_lays_collected_relics_as_trophies`, and
  `campaign::tests::parses_mission_table_and_follows_the_story` (epilogue gate), `save::campaign` v6 round trip and v5 migration.
- **P3-4** ✅ — stale comments fixed (`items.rs` net doc, `patches.rs` header, notes), `ALLOWED_STUB_HITS`
  now empty (all remaining stubs have 0 static calls). Net rescue: the net holds while any victim
  still runs order `0x85` (`FUN_004b19d0`, state `0xde` in the net tick `0x4b0a90`) [bin]; the PC-side
  order that frees a trapped teammate was not located (the posture-`0x11` checks at `0x4dcf29`,
  `0x4ddee1`, `0x494c09` concern the selected PC's own special mode), so the engine's
  `Order::Revive` rescue stays [inf].

## WP-5 status (completed)

- **P2-2** ✅ — block test on every projectile flight step (`FUN_004b82e0` → `FUN_004b8890`) [bin]
  (`Scene::shield_flight_step`, `actions/shield.rs`); arrows stick, thrown missiles fly on but trigger 172 [bin];
  any human bearer counts (NPC bearers: `npc_raise_shield` / `npc_lower_shield`). Order 319 decoded (PC accept
  `0x4959d2`, case 0x40 `0x499e57`) and implemented as `Scene::order_take_cover` (cover spot 20 px behind [inf];
  no UI trigger found for PCs [unk]); `ShieldState::cover`, **mission save v17**.
  Tests: `arrow_sticks_in_the_shield_mid_flight`, `thrown_missiles_fly_past_the_shield`,
  `soldier_shield_blocks_arrows`, `take_cover_behind_a_shield`.
- **Round 33: soldier shield / phalanx AI** ✅ — substates 0xb7–0xbc decoded and wired in `engine/src/ai/phalanx.rs`
  (notes: `notes/ai.md` "Round 33"): raise decision `FUN_00447070` (bow-stance PC ≥ 150 px or uncovered archers
  `FUN_00449170`, nearest enemy ≥ 100 px), line slots `FUN_004477c0` (25 px beside an end), line logic
  `FUN_00447e50` (advance 70 px, re-form facing the target, break under 100 px / on a flank via `FUN_00449940`),
  0xb8 advance to 75 px, archers paired and run 30 px behind a bearer (0xb9, `FUN_004303e0` code 0xe) [bin].
  **Mission save v18** (`Phalanx`). Thrown missile deflected in its landing step no longer hits the bearer
  (`FlightBlock::Deflected`). Remaining **[inf]/[unk]**: shield flag = anim 170 (profile `+0x17` not in the parsed
  data), raise tried every 4 ticks, rotation sides, `LAB_0042bec6`, `FUN_00419fd0(3, 0x1e)`.
  Tests: `shield_soldier_shields_against_a_bow_and_lowers_it_for_melee`,
  `shield_soldiers_form_a_phalanx_and_break_it_up_close`, `archer_runs_behind_a_shield_bearer`,
  `phalanx::tests::*`, `missile_landing_on_the_bearer_in_the_blocking_step_misses_him`.
- **P2-4** ✅ — Little John / MerryManC carry with 185/186/187/188, body 118/119/178 (skill 25) or 120/121/179
  (skill 26) turned by −4 [bin]; `FUN_00468f40` move-order swap (posture 0xb → 187, 0xf → 201) [bin]; Little John
  walks with the rider (201) with per-tick headroom check [bin]. Tests: `little_john_carries_with_his_own_anims`,
  `little_john_walks_with_the_rider_on_his_hands`, `hanging_carry_uses_120_121_179`.
- **New finding [bin]:** only skill-25/26 PCs (Little John, MerryManC) are offered take-body in Game.exe; the
  engine still lets all heroes carry with 101/102 (not changed — gameplay decision).

## WP-6 status (completed)

- **WP-6** ✅ — QuickAction markers are titbits of type 3 (`FUN_005c2ec0`, id in `+0x538[slot]`), icon =
  `DEFAULT.RES PICC 0x10` frame given by each plan-mode handler [bin]; drawn for selected heroes and, blinking,
  for the slot hovered on the horn / portrait slot buttons (msg `0xa` → `0x5c77f0`) [bin; blink period inf];
  slot buttons show the icon; simple actions `+0x52c` decoded (1 crouch / 2 get up via msg `0x25`, 3 deferred
  character click via `0x4ccad0` → `0x490da0`) [bin]; plan mode ends after the planning click (msg 6) [bin,
  replaces the old append-per-session inference]. No save change. Tests:
  `a_planned_click_ends_plan_mode_after_every_hero_got_it`, `slot_icons_follow_the_decoded_marker_subtypes`,
  `plan_button_and_horn_run_first_quick_actions` (marker / hover blink assertions).

## WP-8 status (RE constants, audio metadata)

- **Done [bin]:**
  - Perception target point: vfunc `+0x30` = `0x478960` → `TARGET_HEIGHT` 45 / `TARGET_CROUCHED` 25 (were 30 / 18
    [inf]); lying z + 2, posture 0x10 z + 85 documented (`ai/perception.rs`, `notes/ai.md`).
  - Shield blocking shape `+0x294`: oriented wall from `FUN_005a4680` — PCs `0x49fcd0` (Will 40 wide, MerryManA 30;
    centre 30 px ahead), soldiers `0x4a5a50` (fighting-profile `+0x1a` width / `+0x18` height, centre 40 px ahead)
    replaces the 16 px disc (`actions/shield.rs` `Scene::shield_wall`).
  - `profile.cpf` weapon / armor classes: PC u32 `+0x94/+0x98`, soldier `+0x80/+0x84`, civilians 0/0, indexing the
    impact tables directly (`formats/profile.rs`, `audio/triggers.rs`; code/stem guess is only a no-data fallback).
  - Noise emitters enumerated: no bowstring or sword noise exists in Game.exe (engine stand-ins now tagged [eng]);
    the netted wriggle uses type 8 = 200 px (was 60).
  - Ale placement: hero position + current group `point − anchor` (`FUN_005bb520`), fallback 25 px [eng].
  - `.fxg` node `unk`: discarded by both loaders. `LOUD`: discarded pad bytes, inner / outer volume (outer is a floor
    beyond `max_radius`), deafness radius `+0x16` (0 in all data), altitude `+0x40` (`FUN_005b32e0`, zoom-dependent
    gain), periodic `count` has no effect and the countdown runs only while silent (`formats/loud.rs`,
    `audio/mod.rs`, `notes/audio.md` §6).
- **Done in the WP-8 continuation [bin]:**
  - Take-cover spot: `FUN_00588530(1, 0x15, protégé, 0x10, bearer, 0, 0x400)` → `FUN_0046bea0`: the free spot
    nearest the bearer's own feet (`FUN_004f5e50`), arrival 4 px. There is no "behind" offset. `COVER_BEHIND` is replaced by
    `COVER_GAP` 20 px on the approach side [eng, no footprint search] + `COVER_ARRIVE` 4 (`actions/shield.rs`).
  - Wasps: speed 5, random `rand() % 11 − 6` heading, climb within 20 of the nest's height, pull `× 0.08` beyond 50 px,
    steer every `rand() % 3 + 7`, land where they are, **no lifetime** (die only by stinging or after 10 blocked
    headings). `actions/items.rs` `step_wasps` / `wasp_heading`; `Wasp::vel` → **mission save v19**.
  - WONDERING-LOOKING chain: first timer 30; TIMER → SIDEWARDS glance (0x1f / 0x21 / 0x23); DONE → turn
    +5 sixteenths, timer `30 + rand() & 7`; the last SIDEWARDS → resume (`ai/mod.rs`, `notes/ai.md`).
  - Bark labels: `VP_CRUSH` = armoured VIP entering SWORDFIGHT (`0x42ff35`, soldiers say `SD_DEFEND` 5). Both
    are now wired. `CV_ALE` / `CV_GOLD` have no caller in Game.exe, so the engine stops playing them.
  - Already [bin] before this round (the notes were stale and are now corrected): missile flight/arcs (solver table, round 15) and
    KO accumulation (`+0xd8`, round 11/14).
- **Still open:** net empty-clear 100 ticks and catch-at-landing [inf]; lost-target 75 / 12-tick chase give-up
  [inf] (Game.exe works from perception events, not traced); wasp aim point (`FUN_00478c20`, engine feet + 40)
  and its obstacle probe `FUN_004eff80` (not modelled); P3-5 (17 uncalled natives, item 9) untouched.
