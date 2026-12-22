# Open items

One place for what the engine still does not do, or does only approximately. Details live in the linked
notes; keep this list in sync when an item is closed or found.

## Gameplay not modelled
- A placed walker replans from the new spot instead of walking on along its old waypoints (deliberate). → [script-runtime](script-runtime.md)
- The original outlines the character under the mouse (`FUN_004913f0`, `+0x92`); the engine has only the hover ring when zoomed out. A body carried through a house door has no outline either, and the walk area of a building with selected heroes is not filled (`0x4d0d2e`). → [rendering](rendering.md), [movement](movement.md)
- Scripted moves are planned when they start, not when they are recorded (deliberate). → [script-runtime](script-runtime.md)
- A get-off from a ladder or wall is masked from its lower end, not from the doorway (deliberate). → [rendering](rendering.md)

## Approximate (inferred values)
- Remaining `[inf]` tags across the notes. In movement, ai and script-runtime they are only original paths that have not been traced. Engine-only choices are tagged `[eng]`.
