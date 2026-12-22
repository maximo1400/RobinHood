# Open items

One place for what the engine still does not do, or does only approximately. Details live in the linked
notes; keep this list in sync when an item is closed or found.

## Gameplay not modelled
- A placed walker replans from the new spot instead of walking on along its old waypoints (deliberate). → [script-runtime](script-runtime.md)
- Marks over heads (stars, icons) are painted over everything, not right after their character (deliberate, for the far zoom). → [rendering](rendering.md)
- Walkers go round each other, but wall corners and carts are plain obstacles to a detour, without the original's arcs. → [movement](movement.md)
- Scripted moves are planned when they start, not when they are recorded (deliberate). → [script-runtime](script-runtime.md)
- A get-off from a ladder or wall is masked from its lower end, not from the doorway (deliberate: by its code the original hides him for ~10 ticks). → [rendering](rendering.md)
- An officer who loses heart does not fetch the soldiers inside a house (no mission starts with any). → [ai](ai.md#open-questions)
- An observer whose way to a fight is blocked stays where he is instead of going as near as he can. → [ai](ai.md#open-questions)
- A standing hero is floored by a knock-down blow only when it did damage (deliberate: Game.exe floors him through his parry too). → [actions](actions.md)

## Approximate (inferred values)
- Remaining `[inf]` tags across the notes. Only ai, movement and rendering have any: original paths that have not been traced. Engine-only choices are tagged `[eng]`.
