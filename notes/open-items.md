# Open items

One place for what the engine still does not do, or does only approximately. Details live in the linked
notes; keep this list in sync when an item is closed or found.

## Gameplay not modelled
- A placed walker replans from the new spot instead of walking on along its old waypoints (deliberate). → [script-runtime](script-runtime.md)

## Approximate (inferred values)
- Remaining `[inf]` tags across the notes. In actions, movement, world-objects, rendering, ai and script-runtime they are now only original paths that have not been traced: the AI melee slot pick, the get-up on the next order, quick-action carrying checks, the cursors, the disguise and listen exits, shield details, the hop arc and the alert-path start waypoint. Engine-only choices there are tagged `[eng]`. The UI notes leave two questions about external software, how FMOD estimates voice levels ([HUD](hud-menus.md)) and whether a tool uses the trailing SRES offsets ([resources](ui-text-audio.md)). Also see levels.md.

## Format / data questions
- `menu.fxg` widget sounds: which widget event plays which of the two samples of a group (the engine picks
  at random). → [audio](audio.md)
- Animation ids 145, 156, 216, 245, 268 and 269, and the use of a few visually named ones. → [anim-ids](anim-ids.md)
