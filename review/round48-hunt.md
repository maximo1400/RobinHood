# Round 48: bug hunt over every mission

`rhsmoke --hunt` loads each of the 39 missions and checks 1974 guards, 3997 links and 290 bonuses, in
about 100 s. `--mission M` runs one mission and `HUNT_NPC=<index>` traces one guard.

Per guard: does he see a hero standing in front of him, does a punch knock him out, does he wake and
see again, can he be tied, searched and carried, does he fight, does he go back to his route.

## Bugs fixed
| Bug | Fix | Test |
|---|---|---|
| A punch at a guard up or down the screen fell short | reach in plain map pixels (`FUN_0047ac90`) | `punch_reach_is_measured_on_the_map` |
| An untied guard stayed tied for the mission script | `e.tied` follows the character | `untied_guard_is_free_for_the_script` |
| A bonus the script had not shown yet could be picked up | hidden sprites refused | `hidden_bonus_cannot_be_collected` |
| A hidden or unseen hero counted as menacing a guard in a coma | visibility checked | none |
| Script-held guards lost noises, bodies and calls | one event list, `Ai::queued_events` (save v32) | `script_held_guards_react_to_noises_and_bodies` |

Tried and dropped: preferring the asked layer in `NavMesh::resolve`. It broke three tests (body alarm,
scroll handover, Emb tutorial) and the hunt found nothing more with it than without it.

## Remaining reports: 124, then 29 (round 49)
Round 49 compared the search with Game.exe: searchers run between stops and skip the looks back the way
they came. 8 of the 96 `return_route` guards were then still searching after 4500 ticks. Game.exe has no time
limit on a search, so the hunt now waits 9000 ticks, and none is left. `swordfight` went from 9 to 10: H07
npc 177, beside three guards already listed, loses the hero and, searching, no longer minds his steps.

| Check | Count | Reading |
|---|---|---|
| `return_route` | 96 | Still searching after 4500 ticks, moving from point to point. **Fixed in round 49.** |
| `punch_ko` | 14 | Mostly guards walking away from the puncher; two are scripted (Tac04). Not all traced. |
| `swordfight` | 9 | Mostly archers and crossbowmen backing off. Not all traced. |
| `wake_sees` | 2 | H09 npc 138 turns away while looking round (meter 791 of 1000). Tac01 npc 28 walks off; not traced. |
| `wake_locked` | 1 | S03 npc 34 is held by his own script. |
| `sight` | 1 | S03 npc 14 reached 971 of 1000 and went on to state 2. Not traced. |
| `tie` | 1 | S05 npc 87, Tuck stops 53 px away. **Not explained.** |

When a script takes the hero over during a check the hunt writes a note, not an issue: 151 links of H07
(the arena contest starts) and three guards of S05.
