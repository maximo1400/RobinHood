# Open items

One place for what the engine still does not do, or does only approximately. Details live in the linked
notes; keep this list in sync when an item is closed or found.

## Gameplay not modelled
- A placed walker replans from the new spot instead of walking on along its old waypoints (deliberate). → [script-runtime](script-runtime.md)
- Marks over heads (stars, icons) are painted over everything, not right after their character (deliberate, for the far zoom). → [rendering](rendering.md)
- Walkers go round each other, but wall corners and carts are plain obstacles to a detour, without the original's arcs. → [movement](movement.md)
- Scripted moves are planned when they start, not when they are recorded (deliberate). → [script-runtime](script-runtime.md)
- A get-off from a ladder or wall is masked from its lower end, not from the doorway (deliberate: by its code the original hides him for ~10 ticks). → [rendering](rendering.md)
- A hero ordered against an enemy across a low jump goes round to him or strikes over it only when they are within reach; Game.exe walks him to his own end of the jump (`0x4a4cf0..0x4a4f5e`). → [ai](ai.md)
- Observers of a fight do not show their occasional look round (deliberate, only a pose). → [ai](ai.md)
- Heroes the player has not selected do not step aside in a sword fight (deliberate: they fight with the auto-counter). → [actions](actions.md)
- A standing hero is floored by a knock-down blow only when it did damage (deliberate: Game.exe floors him through his parry too). → [actions](actions.md)

## Approximate (inferred values)
- Remaining `[inf]` tags across the notes. In script-runtime they are only original paths that have not been traced. The AI has none left. Engine-only choices are tagged `[eng]`, in the AI each with its reason.
