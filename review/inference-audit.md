# Inference audit (round 28)

Scope: the items in `notes/*.md` still tagged **[inf]** / **[I]** / **[unk]** / "guess" / "engine choice"
that a player meets in normal play. They are ranked by how much a player would notice them. The top of the
list was checked against `Game.exe` this round.

## Resolved this round (now [bin])

| # | Item | Finding | Engine change / test |
|---|---|---|---|
| 1 | Where the disguise lets Stuteley pass guards | `FUN_00488f60` kind 0 `0x48915c`: when the PC's current order is **242** (posture 0x14's begging idle), the value is 0, unless the observer's byte `+0x7e4` is set. That byte is set by seeing order 246 / 247 and is never cleared. The engine rule (`disguise_hides`) was already right. The disguised idle is **anim 242** (idle element 0xa0, sub = posture 0x14 → `0x494ab7`), not 246's last frame. | Stuteley loops 242 while disguised (`disguise::anims::BEG`). Test `stuteley_puts_on_and_takes_off_the_beggar_disguise`. |
| 2 | `+0xfc` flag set by the disguise | It is set on **coins** (projectile vtable `0x678410`, `+0xb0 == 8`) within 100 px. `0x489b30` gives such a coin sight value 0, so guards ignore the beggar's coins. Case 50 (`0x49ab05`) calls `FUN_004a0670` on every tick: passers-by with a purse of 200 or more who walk past facing him give **alms** (−10, a coin with `+0xfc`). | Documented. Not ported, because civilian purses (`+0x4f0`) are not loaded. |
| 3 | How the original reveals a hero hidden in a bush | `0x4bcec0` is the **wasp** tick (kind 0xa, it targets `type & 0x1f == 0x14` soldiers), not a flush-out. Bush hiding in Game.exe is only the mission-start pose: 134 → posture 0x15, 136 → 0x16 (`FUN_004a1450`). `FUN_00489680` never sees postures 0x15..0x17. No observer sees such a hero, with no distance or combat exception, until he leaves the pose. | `Scene::ambush_posture` → visibility 0. Test `mission_ambush_pose_is_unseen_by_everyone`. H01 (and others) start Robin in 134, so he is unseen until he moves. Seven tests now stand the hero up first (`stand`). |
| 4 | Leg-up headroom `FUN_0049ff70` | `FUN_004eff80((x, y, z+90), (x, y, z+50), 1)` above Little John. On a vertical segment `FUN_004f0230` blocks only when the point is inside a prism footprint and the segment crosses the prism's bottom or top plane. | `Prism::blocks_vertical`, `Scene::legup_headroom`. Without headroom the rider stays and Little John drops the stance (181). Test `low_ceiling_refuses_the_mount`. |
| 5 | 4 px sight-line clip threshold | `FUN_004f0230` / `FUN_0060a990` have **no** tolerance: an edge crossing is inclusive, and it blocks when the crossing height lies between the planes. | Kept `MIN_CHORD` as a documented deviation, see below. |

## Still open (ranked by visibility to the player)

| Rank | Item | Engine now | Why it is still open |
|---|---|---|---|
| 1 | `MIN_CHORD` = 4 px sight-line graze | A guard sees past chords shorter than 4 px | The original has no tolerance (traced this round). Removing it brings back the H01 walkway bug, where every body on the walkway was hidden. So the walkway bug comes from a geometry difference that has not been found yet. One candidate is the engine's least-squares plane fit (`Plane::fit`). The fix belongs there, not in a tolerance. |
| 2 | Body-box hitbox sizes for cursor picking (`game.rs` `BODY_HALF_W` 14, `BODY_ABOVE` 64, `BODY_BELOW` 6; lying 32 / 26 / 8) | Engine sizes | The original picks through the sprite's `+0x294` shape and the drawn frame. The pick code (`RHWidget` cursor class) was not traced. Every click goes through it. |
| 3 | Leg-up get-off spot `FUN_004f5e50` | 20 px in front of Little John, placed directly | Decoded this round: an iterative push of the rider's footprint out of nearby shapes (≤ 50 passes), after which the rider **walks** there. Porting it needs the shape collectors `FUN_004ed370` / `FUN_004ed070` and the footprint box `FUN_0055fa10`. |
| 4 | Shield-walk side, 176 vs 177 (`FUN_0049f6c0`) | 176 for one side, 177 for the other, chosen by guess | The angle comes from `FUN_005fca90` (an angle between two vectors after the 0.5736 squash). Its sign convention, and so which side is which, needs the rest of `0x5fcb66..` traced. |
| 5 | Shield-walk speed reading (`0x46de1d`: 1.0 / 1.5 / 2.0 by the distance measured to `+0x98`) | "Remaining walk" | The quantity measured is not confirmed as the remaining path length. |
| 6 | Drawbridge rope reach `TARGET_APPROACH_REACH` 72 / `TARGET_INTERACT_REACH` 48 | Engine reach values | The target interaction reach in the PC accept for target elements was not traced. Only H01's rope is affected. |
| 7 | Bush-check range and look time (`FUN_00608400` read as 150 px; look 25 ticks) | 150 px, 25 ticks | `FUN_00608400` is a point-in-polygon test (it is used so in `FUN_004f0230`), not a distance. The polygon it gets in `FUN_004387e0` (bush zone or view cone?) was not identified. The look really ends on the anim's DONE. |
| 8 | Radio report / pointing times (30 / 40 ticks) and the 400-tick gather timeout | Engine timers | The original ends these on messages and on the pointing anim's end. The engine would need the message plumbing. |
| 9 | KO star anchor (anim 48's point for a held 44) and phase offset by sprite index | Engine | The original draws on the live fall anim. `rand()` is the phase, which is not reproducible across save and load. |
| 10 | Seek-point preferred direction: the lost-enemy search runs only when `FUN_00438cb0(2)` passes | Always | `FUN_00438cb0` is the intel/difficulty roll used elsewhere and was not decoded. |
| 11 | QuickActions `[285]` plan button location | Horn stands in for it | Built at `0x50c46c`. Its rectangle and art were not identified. |
| 12 | Alms (item 2) and the coin `+0xfc` flag | Not ported | Needs civilian purses (`+0x4f0`, source not decoded) and a per-coin flag in the saved item state. |
| 13 | Engine crouch-dive into bushes (135 → 136 hidden, reveal at 60 / 120 px) | Engine feature | No player trigger exists in Game.exe (135 / 137 end in posture 1, which is visible). It is kept as a playtest feature and marked [inf]. |
| 14 | EmbTut soldier 58's patrol stalls on its first post | Pre-existing | Found by `embtut_soldiers_patrol_merry_men_join_and_gold_wins`. Soldier 58 "moved" before only because he fought the hidden ambush merry men. His 10-point route stops in DEFAULT/ONPOST. This is a patrol bug to investigate separately. |

Lower-visibility [inf] items (noise radii for the bowstring, missile speeds, net timings, AI timers in
`notes/ai.md` "Engine-only") were not reviewed this round.
