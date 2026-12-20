# Open items

One place for what the engine still does not do, or does only approximately. Details live in the linked
notes; keep this list in sync when an item is closed or found.

## Gameplay not modelled
- Guard brawl, further watching and looting states after picking up a dropped prop (`0x2d..0x34`). → [ai](ai.md)
- Officer waiting while a man walks back after a missing-comrade search (`0x85` / `0x86`, `0x428fcc`); a man whose
  officer left returns to duty at once. → [ai](ai.md)
- Officer group call from inside a house (`0x65`, `0x43b1b0`), practically unreachable. → [ai](ai.md)
- No 10-tick stagger between several soldiers entering a house. → [ai](ai.md)
- Disguise: HUD events 0x16 / 0x17, the immediate queueing of `FUN_0048c620`, the `+0x148` listen reset. → [actions](actions.md)
- `SetPosture(Robin, 100)` (state 0x17) has no effect on perception. → [ai](ai.md)
- Head points for postures 0x10 (`z + 85`) and 0x13 (40 px ahead). → [rendering](rendering.md)
- Armoured-handle target cursors (no armoured PCs in the engine). → [hud-menus](hud-menus.md)
- `TestPCActionTable253/255` skills / items check (`FUN_0049d4f0`): any PC passes. → [script-runtime](script-runtime.md)
- 17 script natives remain stubs (22, 23, 25, 104–108, 136, 141, 153, 154, 157, 176, 190, 225, 238); no shipped
  script calls them. → [script-runtime](script-runtime.md#native-coverage)
- Soldier weapon-ready stance: the `+0xa2c` walk / run set (143, 144, 146..151) and raising / lowering the weapon
  (141, 142, 233). The situations that raise it are not traced. → [animation](animation.md#soldier-weapon-ready-stance-bin)
- A placed walker replans from the new spot instead of walking on along its old waypoints (deliberate). → [script-runtime](script-runtime.md)

## Approximate (inferred values)
- Visibility multipliers: carry ×4 and bush factors not verified; the engine samples visibility every tick
  instead of the original cadence. → [ai](ai.md)
- Soldier combat: closing distance re-path cadence, 5..24-tick wait between strikes, combat-lock timings. → [ai](ai.md)
- Sword noise for scripted poses and special movement without an explicit order. → [ai](ai.md)
- About 200 further `[inf]` tags across the notes (most in actions.md, ai.md, hud-menus.md, levels.md).

## Format / data questions
- `menu.fxg` widget sounds: which widget event plays which of the two samples of a group (the engine picks
  at random). → [audio](audio.md)
- Animation ids 145, 156, 216, 245, 268 and 269, and the use of a few visually named ones. → [anim-ids](anim-ids.md)
