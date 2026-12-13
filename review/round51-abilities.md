# Round 51 hero abilities

Run `target/release/rhsmoke --abilities` from `engine/`. Add `--mission H02_Not_EC` to isolate a map or `-v` to list each action without a removable target. Failures name the mission, hero, order and interruption and give a nonzero exit status.

## Player-visible fixes

| Symptom and cause | Change | Regression test |
| --- | --- | --- |
| Heroes could spend ammo, strike, tie, search or help a character removed during the animation. The character record outlived the visible target. | Check the character at the effect frame. Already released missiles continue. | `removed_guard_cannot_be_shot_or_searched_during_windup` |
| When a script removed a body after pickup, Little John was left carrying an invisible guard and could not crouch. The two carrier references were still live. | Release both references when the script removes the body, without playing a drop or making a noise. | `removed_body_frees_the_carrier_after_lift` |
| Little John ignored a move while raising his hands. The raise finished in the ready pose even with a walk queued. | Lower the hands and run the queued walk. | `walk_while_raising_hands_lowers_them_and_reaches_the_goal` |
| A rider could finish climbing onto a missing partner. Both sides kept their leg-up state. | End the pair when a participant disappears. | `removing_the_base_mid_mount_releases_both_heroes` |
| A shield bearer could continue escorting a teammate the mission removed. The escort only checked combat state and membership. | Unlink the absent teammate, preserving the shield and allowing teammates inside buildings. | `shield_stops_escorting_a_removed_teammate` |
| A net thrown at an isolated guard missed on open ground in Str01_Lin_EC and Tac04_FoA_EC. A platform inferred from a spawn was applied to an entire layer-zero area. In Str01 the throw aimed at (714, 243) landed near (732, 463). | For projectile feet and ground aims, use that platform height only within its footprint on layer zero. The shared AI mapping and upper floors are unchanged. | `ground_throw_does_not_extend_a_distant_platform_across_the_street` |

## Method and scope

The runner warms up the default mission team and script, then selects one in-play representative per hero name. It snapshots the scene and script before each case, disables autonomous AI and repeating melee, and keeps running the mission VM. A short probe of the intro's remaining paths avoids other characters intercepting the shot or tearing a net. Tests use real levels, animation groups, item slots, skills and orders. Fixtures supply missing charges, health deficits, searchable money, knocked-out targets or a pickable lock. Standing, putting down and mounting begin after the corresponding setup order.

Checks cover bow, punches, a single sword strike, strangle, apple, stone, net, wasps, purse, whistle, ale, food, self and teammate healing, reviving, tying, searching, pickpocketing, carrying and dropping, finishing, lock picking, climbing walls, jumps, crouching and standing, both sides of a leg-up, directional shield and escort, disguise and listening. They count events or transitions, check all ammo slots, inspect the resulting effect and require idle or a stable stance that accepts a move.

The uninterrupted run supplies the midpoint (for locks, halfway to unlocking). Other runs replace the order with a move and check arrival, inflict a knockout and check cleanup, remove the target or revoke lock picking, or encode and decode a mid-action save and compare the resulting action state and timing. Committed effects can survive an interruption. A knockout clears crouch and releases a carried body. A crossing can finish before taking the new route. A stone dodge must produce the documented apple stimulus instead of damage. A fired arrow can miss or be turned aside. An unrelated intro arrow in Str01 lands far outside the test range.

The first full suite exposed a side effect of correcting projectile height. The digging guard in Tac04 no longer heard the nearby soldier's cry at the AI listener height. Character noises now use the AI positions for their source heights, keeping the projectile correction separate. The existing `script_held_guards_react_to_noises_and_bodies` test passed in isolation after that change.

No save format change. This exercises orders directly, without SDL input, rendering or audio. It does not enumerate campaign team permutations, every guard, every link or every combat roll. It checks lure stimuli and item placement, leaving subsequent guard decisions to AI tests. It compares the actors, inventory, effects, positions and action timing relevant to the order. It does not compare all VM and world bytes. Knockout checks end while the hero is down. Fixed terrain and self orders have no separate character to remove. The underlying AI height inference remains outside this change.

## Results and remaining reports

The release build of all targets was warning-free. The final full abilities run took 66.8 seconds across 39 missions. It reported 7,281 attempts, zero issues and 934 notes. Attempts include 29 interrupted by the script.

| Notes | Reason |
| ---: | --- |
| 707 | No removable target for that order, including self effects and fixed crossings. Use `-v` for the individual entries. |
| 84 | No usable wall-climbing link for the hero on that map. |
| 26 | No standing unarmoured guard in Sherwood. |
| 4 | No eligible leg-up partner in H01, H07, S01 or SherwoodOutro. |
| 2 | Script moved a participant during setup in H07 or SherwoodOutro. |
| 29 | Script took over a hero during the simulation in Emb08, H07, Sherwood or SherwoodOutro. |
| 82 | An interrupted baseline prevented a meaningful midpoint or reload comparison. |

No failing ability cases remain. A note is not a pass.

Final checks from `engine/` on the corrected code

- `cargo build --release --all-targets` passed with no warnings.
- `cargo test --release -- --test-threads=4` passed all 633 library and 29 application tests, including the six new regressions.
- `target/release/rhsmoke --seeds 1,2` completed 78 runs with zero failures. The runner counted 52 party-down defeats as game outcomes.
- `target/release/rhsmoke --abilities` exited successfully with the counts above.
