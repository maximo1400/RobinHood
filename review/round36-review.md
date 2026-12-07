# Round 34–36 review (`git diff 8e34c59..HEAD`)

Scope: correctness of the Round 34 review fixes and Round 35-36 (TOTO actors as PCs, ActionChange,
life/KO property writes, relics and the epilogue gate, save v20 / campaign v6). I did not edit any
engine code. To check behaviour I used a scratch harness outside the repo: it loads each mission
with its script and prints `scene.heroes()` and the TOTO entity state at t=0 and t=75, and it
autoplays a campaign printing team, band and relics. I also disassembled every `.scb` and used
`rea` on Game.exe.

## Summary

| # | Sev | Area | One line | Status |
|---|-----|------|----------|--------|
| H1 | High | TOTO as PC | Campaign pairing (health/ammo/exp/wounded/lost/production) now includes TOTO PCs and steals or overwrites the wrong band members | **Fixed** |
| H2 | High | TOTO as PC | At load, TOTO PCs are visible before the first script `apply`, so `apply_campaign_to_scene` pairs them before the scripts hide them | **Fixed** |
| M1 | Med | TOTO as PC | Initial selection = `heroes()[0]` is a TOTO PC in 6 missions, then it is hidden, so no hero is selected at start | **Fixed** |
| M2 | Med | TOTO as PC | `Campaign::absorb` maps `(down, tied)` to the *first* band member of the profile, so a tied TOTO merry man sends a real band member to `lost` | **Fixed** |
| L1 | Low | ActionChange | Stale "previous action" for entities that were inactive when sampled; the 283 sentinel is used for a standing NPC | **Fixed** (1, 2 [inf]); 3 no change |
| L2 | Low | Vital writes | `SetProperty(_,3,0)` on a knocked-out NPC resets the meter but not the KO state (H07 Sheriff duel) | **Already OK** (+ test) |
| L3 | Low | Epilogue | SherwoodOutro: 11 TOTO PCs + Robin are live, selectable heroes during the cut-scene | **Fixed** (input lock) |
| — | OK | Relics / gate / saves / [bin] spot-checks | Verified, see the end | — |

---

## H1 — TOTO PCs are now fed into every campaign band↔hero pairing

**Where:** `engine/src/scene.rs:521` (TOTO actors become `SpriteKind::Hero`) combined with
`Scene::heroes()` (`scene.rs:676`), which every campaign hook uses:
- `GameFlow::apply_campaign_to_scene`, `game.rs:644-690` (health and ammo in; HQ ammo)
- `GameFlow::absorb_script`, `game.rs:729-807`: `Campaign::absorb` (wounded/lost),
  production-zone assignment (`game.rs:764-782`), `absorb_hero_ammo` (`:786`),
  `absorb_hero_inventory` (`:793`), `absorb_hero_experience` (`:802`)
- `Campaign::member_for_hero`, `campaign.rs:2184`, searches the team first and then **the whole
  band**, by profile only.

`pc_index` maps every TOTO label to a band profile: `MerryManA (PCMA)` → 7, `RobinTown (PCRH)` →
Robin via `same_pc`. Before this round TOTO PCs were `SpriteKind::Actor` and none of these hooks
saw them, so this is a regression.

**Which missions have TOTO PCs** (from the `rhlevel actors` dump): S01 (Stuteley, MerryMan A/B/C),
S02 (Will), S03 (Little John), S04 (Tuck), S05 (Marian), H03 (Marian), H04 (Marian), H07 (Marian,
MerryMan A/B/C), H09 (RobinTown), Sherwood (MerryManC), SherwoodOutro (11).

**Concrete failures** (team and band taken from the autoplay campaign run):
- **H07**: the team is Robin, Stuteley, MerryManC×2, MerryManB. When the scene loads, TOTO
  `MerryManC (PCMC)` is sprite 0, and `member_for_hero` gives it the team's MerryManC. The TOTO
  MerryManA/B take band merry men the same way. The script later shows them (3× `AddPCToGang`). At
  mission end `absorb_hero_inventory` and `absorb_hero_experience` then write the TOTO PCs' health,
  ammo and level-file experience over those band members. A veteran merry man's trained
  combat/archery levels go back to the profile base. If one of those TOTO PCs ends the mission KO'd,
  a band member is marked `Wounded`; see M2 for the tied case.
- **H09**: the team is LadyMarian, RobinHood, … The TOTO `RobinTown (PCRH)` is sprite 0, so it takes
  the band's Robin. The SCOT `RobinHood (start)` then finds no unused Robin, so the campaign never
  applies its health and ammo. A Robin who came back wounded starts H09 at full health with the
  default ammo instead of his carried ammo.
- **Sherwood**: TOTO MerryManC is visible at load (see H2) and takes a band MerryManC in the
  in-HQ ammo branch. Harmless today because it is hidden before the HQ is left. If a script ever
  shows it, it would also be paired by the production-zone assignment (`game.rs:774`) and by
  `absorb_hero_ammo`.
- **H03/H04**: TOTO Marian is `active` from the start. In the autoplay order Marian (S05) joins after
  H03/H04, so nothing breaks on that path. But any order where Marian is already in the band gives
  TOTO Marian band Marian's record, both on the way in and out. If Marian is also on the team, there
  are two controllable Marians, and the SCOT one gets no band state.

**Suggested fix:** add a helper such as `Scene::is_toto_pc(sprite)`, true when
`actor_of_sprite(sprite)` is `Some(ActorKind::Pc)`. Skip those sprites in
`apply_campaign_to_scene`, `absorb_script` (the hero list for `absorb`, the production loop, ammo,
inventory and experience) and in anything else that pairs sprites with band members. A TOTO PC is
its own level object: it joins the band only through `AddPCToGang` (`gang_added` already does
that). If a rescued PC's end state should reach the band (for example S04's Tuck at life 27), pair
it only with the member that `gang_added` created in this mission, not with any member of the same
profile. Add a test: H07 in a campaign with a veteran MerryManC (exp 40/60), activate the TOTO PCs,
run `absorb_script`, and assert the veteran keeps his exp.

## H2 — TOTO PCs are visible until the first script `apply`

**Where:** `main.rs:389-403`. `load_scene` runs, then `apply_campaign_to_scene` (`:399`), then
`load_script`. TOTO sprites are created unhidden (`scene.rs:521-540`). The scripts' `Initialize`
deactivates them, but `ScriptRuntime::apply` only hides them on the first tick.

**Evidence (harness):** at t=0 `heroes()` includes the TOTO PC in S01, S02, S03, S04, S05, H07, H09
and Sherwood (e.g. S04: `["Friar Tuck (PCFT)*", "Friar Tuck (start)", …]`). By t=75 they are hidden
everywhere except H03, H04 and SherwoodOutro, where the TOTO PCs stay active.

**Impact:** this is what makes the pairing in H1 happen even in missions where the TOTO PC is only
shown much later or never. It also causes M1. Anything else that reads `heroes()` before the first
tick (`Hud::new`, audio init) sees phantom heroes.

**Fix:** besides H1's exclusion, run the script's `start` + `apply` before the campaign application
and the initial selection. Alternatively, start TOTO sprites hidden whenever the script's
`Initialize` deactivates them. Keeping H1's exclusion is the robust part.

## M1 — The mission starts with no hero selected

**Where:** `main.rs:418`, `Selection { heroes: scene.heroes().into_iter().take(1) … }`.

**Scenario:** in S01, S02, S04, S05, H07 and H09, `heroes()[0]` is the TOTO PC (sprite order). After
the first tick it is hidden and `sel.heroes.retain(!hidden)` (`main.rs:1011`) empties the
selection. Before this round the first SCOT hero (Robin) was selected. S03 is not affected: its TOTO
Little John is last.

**Fix:** pick the first SCOT hero: `heroes()` filtered by `actor_of_sprite(h).is_none()`, falling
back to the first visible hero. Or make the choice after the first `apply`.

## M2 — `Campaign::absorb` sends the first band member of the profile to `lost`

**Where:** `campaign.rs:1565-1574`. `self.band.iter().position(|m| same_pc(m.profile, p))`: the first
band member of that profile, not the paired one. Tied and not a hero means `remove_band_member` and
a push to `lost`; down or tied means `Wounded`.

**Scenario:** H07 or S01. A TOTO merry man that the script made visible (or one that is visible at
mission end in H03/H04) is tied or KO'd when the mission ends. The band's *first* MerryManX goes to
`lost` or becomes `Wounded`, even if that member stayed in Sherwood. This was a latent bug, but
before this round only SCOT heroes reached it. TOTO PCs make it reachable without any deployed hero
being tied.

**Fix:** H1's TOTO exclusion. Separately, switch this loop to `member_for_hero` with a `used` list
so that two deployed members with the same profile are told apart.

## L1 — ActionChange sampling details

`script/runtime.rs:985-1016`.
1. If an entity is skipped while not present (`!en.present()`, `:1006`), its stored last action is
   not updated. When it is activated again, the first sample compares against an action from before
   it was deactivated and can fire `ActionChange(now, stale)`. Shipped handlers on such entities
   (the `hidden_pc*` classes) only test `P0 == 137` / `P4 == 136/137`, so this is unlikely to bite.
   Fix: set `self.actions[e] = None` while the entity is not present.
2. A standing NPC has `cur_act = 0` (`runtime.rs:921-926`), which becomes `NO_ACTION` (283). Game.exe
   has a stand element with its own id, and 283 is used only when there is no element at all. The
   only NPC handlers that read P4 (H01 archers, `P4 == 141`) and H10 `OffBEP01` (any change, guarded
   by `bOnce`) are unaffected.
3. For the record: every `.scb` defines `ActionChange` on 243 more classes than the doc lists, all
   with empty bodies (S01-S05, sherwood, SherwoodOutro, H04, H05, Tac/Emb…). They are now called on
   every action change. That is harmless but costs one VM call per change.

The non-empty handlers fire correctly in all the missions I checked. I verified the argument order
in Game.exe: `0x4644ed` pushes `EAX` (the new id, `elem+0x24` or `0x11b`) and `0x4644ec` pushes
`[ESI+0x10c]` (the previous id) before `CALL 0x403190`, and `0x403190` reads the first stack argument
as P0. So P0 = new and P4 = previous, matching the engine. The gates are also confirmed: `+0x100`
(`0x464496`) and `*0x6c0691` (`0x4644be`).

## L2 — `SetProperty(_, 3, 0)` does not revive a knocked-out NPC

`script/runtime.rs:944-966`. A KO write only sets `ko_meter`. H07's Sheriff handler runs
`SetProperty(ctx, 3, 0)` on every action change while `mbDuelRunning == 0`. Because the engine
samples once per tick (and applies the write at the end of the tick), a hit that crosses the KO
threshold in the same step leaves the Sheriff `KnockedOut` with a 0 meter. In Game.exe the reset
runs at the element switch. Plausible only, not reproduced. A fix would clear
`NpcState::KnockedOut` when a KO write of 0 lands, if `+0xdc(0,0,1)` turns out to revive.

Other shipped life writes are fine and reach the real combat state: S04 sets Tuck to 27
(`S04_Der_EC` quad 1317), H09 sets actor 81 to 50, and H07 sets the Sheriff to 250 and then 200.
Every `GetProperty(_,2|3)` reader is in H07.

## L3 — SherwoodOutro has 12 live heroes

In the harness, all 11 TOTO PCs are `active` and visible for the whole epilogue, next to the SCOT
Robin, so the HUD lists them and the player can select and move them during the cut-scene. No
`AddPCToGang` appears in SherwoodOutro.scb. Check whether Game.exe shows TOTO PCs in the HUD at all,
since the gang list may differ from `+0x4940`. If it does not, the HUD and selection should use the
gang (`world.pcs` / added PCs) rather than every visible hero sprite.

---

## Verified OK

- **Relic data:** exactly one relic `ZORG` record per mission. Kind 12 is in S05, 13 in S04, 14 in
  H10, 15 in H09, 16 in H03, 17 in H04, 18 in H07; SherwoodOutro holds all seven. This matches
  `RELIC_MISSIONS` (`campaign.rs:333`).
- **Can a normal campaign reach 7 relics?** Yes. All seven missions are on the story path. In the
  autoplay run the count rises 1→7 and reaches 7 at H10, before H12. In live play it needs every
  relic picked up, so a relic left behind in a won mission closes the epilogue for good. That is the
  Game.exe behaviour, but it is worth a hint in the notes.
- **Duplicates:** a defeat or a restart restores `mission_start` (`game.rs:1034`, `:1184`). Mid-mission
  saves clear `relics_taken`, and the sidecar's live campaign does not yet hold the relic, because
  `absorb_script` runs only at mission end or at the HQ. Sherwood trophies cannot be picked up. So
  live play cannot duplicate a relic.
- **[bin] gate:** `0x40b5d6` is `CMP EDX, 0x7`, which confirms `RELICS_FOR_EPILOGUE = 7`.
- **Save v20:** `serialize_private_state` / `restore_private_state` write and read `actions` in the
  same order. The version check is strict (`save/mission.rs:181`), so v19 saves are rejected rather
  than misread. `vital_writes` is drained every tick, so not saving it is correct.
- **Campaign v6:** `relics` round-trips in order, duplicates included. A v<6 file falls back to
  `relics_from_history`. This credits relics for won relic missions even if the player never picked
  them up; it is lenient but documented as [eng].
- **Blazons:** the sum of the bonus value for each `WinBlazon` is correct for bonus entities, and
  non-bonus entities count 1.

---

## Status (fix round)

- **H1 — Fixed.** Game.exe check: the RHPC factory `0x4a0f10` gives each TOTO PC its own member object. It is a
  fresh one for merry men (profile hero flag `+0x35` = 0). For named heroes it is the campaign's registered member of
  the *same profile record* (`0x455ce0`), healed to 100. `AddPCToGang` (`0x57afe0` → `0x4522e0`) then adds that
  object to the gang. The engine now has `Scene::is_toto_pc` / `Scene::campaign_heroes`. TOTO PCs are excluded from
  `apply_campaign_to_scene` and from all of `absorb_script`: the wounded/lost list, production zones, HQ ammo,
  inventory and experience. `Campaign::absorb` adds a fresh member for every `gang_added` merry man, even when the
  band has one of that profile, and returns the created members. A visible TOTO PC of that profile hands its end
  state only to that member (`absorb_joined_pc`), so S04's Tuck still comes back at 27/wounded. Not modelled
  ([eng], in `notes/campaign.md`): a named-hero TOTO PC sharing an existing band member (H03/H04 Marian once she is
  in the band). Tests: `r36_h07_toto_merry_men_leave_veteran_levels_alone`,
  `r36_h09_scot_robin_keeps_campaign_health_and_ammo`, `r36_gang_join_adds_a_fresh_merry_man`.
- **H2 — Fixed.** `Session::load_with_progress` (and rhsmoke) call `ScriptRuntime::apply` right after `start`, so
  TOTO PCs that `Initialize` deactivates are hidden before the HUD, the first selection and the audio read
  `heroes()`. The campaign pairing no longer depends on this order (H1). The H07 test asserts that no TOTO PC is
  visible after `start` + `apply`.
- **M1 — Fixed.** `Scene::start_hero()` gives the first visible SCOT hero, falling back to the first visible hero.
  main.rs and rhsmoke use it. Test: `r36_initial_selection_is_a_scot_start_hero` (S01, S02, S04, S05, H07, H09: the
  hero is not a TOTO PC and is still visible after the first ticks).
- **M2 — Fixed.** The `(down, tied)` loop uses `member_for_hero` with a `used` list (team first), the same pairing
  as the way in. Lost members are removed after pairing, highest index first. Test:
  `r36_absorb_loses_the_deployed_member_not_the_first_of_its_profile`.
- **L1 — Fixed (1), changed [inf] (2), no change (3).** (1) `actions[e] = None` while the entity is absent.
  (2) Game.exe `GetAction` (`0x578060`) also returns element `+0x24`, or `0x11b` without one. `sherwood.scb` tests
  `GetAction(pc) != 0`, which suggests idle characters hold an element with id 0. The engine now reports 0 (its
  `GetAction` value) for a standing character instead of 283 [inf]. The idle element is [unk]. (3) Empty handlers
  are left as they are: one VM call per change is cheap.
- **L2 — Already OK.** The `+0xdc` setter `FUN_00471c00` gets a character up when the meter falls below 30 [bin],
  so a write of 0 does revive. The engine's `npc_ko_timer` applies the same rule on the next tick, so the Sheriff
  gets up. Test: `r36_ko_meter_write_zero_gets_a_knocked_out_npc_up`.
- **L3 — Fixed.** The epilogue runs under `RecordLockUser` (#54, "lock player input"). While the lock holds in
  `SherwoodOutro`, the session drops the selection and ignores mouse buttons and every key except Esc. Whether
  Game.exe's HUD lists TOTO PCs before `AddPCToGang` stays [unk]. Input lock in the other missions is still not
  modelled [eng].
- Save formats unchanged (no new fields), so there is no version bump.
