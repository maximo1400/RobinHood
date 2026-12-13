# Review of rounds 41–44 (`00bef1a~1..80aa2d7`, engine/src)

## Fixed

| # | Finding | Scenario | Fix / test |
|---|---|---|---|
| 1 | Hero pairing shifted at mission end | A merry man is captured; `Campaign::absorb` removed him from the band before health and items were read back, so the next man of the same profile got the wrong end state | `game.rs` `absorb_script` reads members back first. `mission_end_state_survives_a_captured_comrade_of_the_same_profile` |
| 2 | Wounded members kept old health | A member already wounded at mission start never got the new health written back | `campaign.rs` `absorb_hero_inventory` always writes health and Wounded/Ready (same test) |
| 3 | A merry man who joined could get health 0; healed shared members stayed "wounded" | `absorb_joined_pc`, `heal_toto_members` | Health 50 / state Ready at 100. No dedicated test |
| 4 | Automatic camp jobs and skills pointed at the wrong man | Band member removed (`auto_assigned` holds band indices); HQ relink dropped `required_skills` / `profile_skills` | Indices remapped, skills copied. No dedicated test |
| 5 | Send left swapped men standing in the camp | Sending a merry man changed the band but not the running Sherwood, shifting the others' pairing | `team_send_from_camp`. `swapped_merry_men_leave_the_camp_and_the_others_keep_their_place` |
| 6 | A hero inside a house dropped out of the party | `heroes()` skipped hidden sprites: portrait, selection, and quick commands were lost | `Scene::hero_in_play`, `script_absent`. Extended `building_interior_stays_hidden_under_the_script_runtime` (scene level; the HUD/selection code in `main.rs` has no test) |
| 7 | Bow and sword worked through the wall of a house | Enemy next to the wall, hero inside | Bow refused (`FUN_004df070`, area bit 13 [bin]); a sword order walks him out first. Same test |
| 8 | Heroes walked through a door locked after the order | H03: the script locks a house on tick 1, Robin was already on his way, went in and could not leave. Locks were only read when planning | Order 0x13 asks `0x51abe0` again at the crossing, both ways (`0x4684ca`, `0x468475`, `0x46852c`), and fails if shut [bin]. `climb::prepare` does the same for heroes. `a_door_locked_on_the_way_stops_the_hero` |
| 9 | Corrupt HD tile could allocate its claimed size | PNG header with a huge height | Header size checked before allocating. `tile_of_the_wrong_size_is_refused_by_its_header` |

## Round 40 review

H1, H2, M1, M2, M3 are fixed in the code. M4: the loosened tests were already reverted or bounded; nothing to revert.

## Open

- ~~NPC door locks~~, ~~lockpicking~~: done in round 46 (`notes/world-objects.md`, door flags).
- ~~Script calls #165/#166 track the deployment team by profile~~: fixed — `HqLink::team` now tracks
  band member indices (`0..band.len()`, matching `campaign.toml` `team` and `Game.exe` `0x579210` /
  `0x579280` → `0x455400` / `0x4555f0` member pointers), `#164` resolves each member's own PC entity
  (`0x4e3020`), and `absorb_script` pairs camp heroes individually (`game::tests::sherwood_deployment_team_tracks_same_profile_members_individually`).
- Bonus and scroll pickups are refused while the hero is in a house (he must be walked out first). Game.exe takes
  the order (`0x49c680` cases 0x55 / 0x72 → `0x493ae0(1, …)`) and refuses when the pickup runs inside (`0x493ae0(_, 0)`,
  area bit 13) **[bin]**: same result, left as it is. Throw, ground
  and self orders from inside were not checked against Game.exe.
- `FUN_004df070` also refuses the bow on ladders and walls (area bit 9, `+0xf0 != 1`); not implemented.
- The team list may overshoot slightly after a resize or a fast wheel.
- A panic in the HD worker could block preloading. HD tiles (about 16.8 MB each) are never evicted.
- Round 40 lows L4 (net identity), L5 and L6 are unchanged.

## Read without findings

Old-save compatibility, automatic job choice, trainer sparring save data, zoom limits and centring, UI scale
limits, portrait carousel layout, hotkey order, rebuild of stale HD packs.
