# Repainted scenery

New art, made for this engine; no pixel of the game's own pictures is in it. `src/render/remade.rs` draws one
picture per object in place of the original sprite (Options → Game → *Repainted trees*).

| Object (Sherwood) | Bank frames | Picture | In use |
| --- | --- | --- | --- |
| `Arbre04`, the round tree by the camp fire | 5581–5589 | 600×474 | `astra` |
| `Arbre05`, the crown at the bottom edge | 5590–5598 | 736×462 | `astra` |
| `Arbre06`, the wasps' nest tree by the stream | 5599–5607 | 560×400 | `opus` |

- `astra/`: painted with GPT Astra's image generator, given the original's outline and the scene for style.
- `opus/`: grown and rendered by `tools/art/grow_tree.py` (Claude Opus), repeatable from a seed.

A picture is an 8-bit RGBA PNG, twice the size of the object's first frame, standing where that frame stands. It
holds the canopy only: the trunk is painted in the backdrop. The engine makes the nine sway frames from it.
To try others without a build: `RH_REMADE_DIR=/folder/with/ArbreNN.png rhviewer ...`, or
`rhshots OUT Sherwood@770,800 --zoom 2 --remade`.
