# Remade textures

New art, made for this engine. The three big crowns follow the original's layout and colours leaf by leaf; the smaller
trees only its outline and style. `src/render/remade.rs` draws one
picture per object in place of the original sprite (Options → Game → *Remade textures*).

| Object (Sherwood) | Bank frames | Picture | In use |
| --- | --- | --- | --- |
| `Arbre01`, the tree-house oak's crown, top edge | 5554–5562 | 1344×682 | `guided` |
| `Arbre02`, the row of crowns, top left | 5563–5571 | 1456×548 | `guided` |
| `Arbre03`, the crown down the right edge | 5572–5580 | 928×980 | `guided` |
| `Arbre04`, the round tree by the camp fire | 5581–5589 | 600×474 | `astra` |
| `Arbre05`, the crown at the bottom edge | 5590–5598 | 736×462 | `astra` |
| `Arbre06`, the wasps' nest tree by the stream | 5599–5607 | 560×400 | `opus` |

- `astra/`: painted with GPT Astra's image generator, given the original's outline and the scene for style.
- `opus/`: grown and rendered by `tools/art/grow_tree.py` (Claude Opus), repeatable from a seed.
- `guided/`: repainted by `tools/art/repaint_tree.py`, repeatable from a seed: `repaint_tree.py ORIGINAL.png OUT.png N`,
  with the first bank frame as a PNG and N the tree's number. New leaves, coarse to fine, go where the canvas differs most
  from the original and take the (slightly blurred) colour there, so limbs, gaps and light stay.

Which way for which tree: judge at zoom 1 with the whole scene in view, not only close up. Freely painted crowns
(both other ways were tried for `Arbre01`-`03`) looked fine at zoom 2, but at zoom 1 were flat walls of oversized leaves
without limbs or gaps. The guided way turns the small, speckled trees to confetti; those are better painted freely.

A picture is an 8-bit RGBA PNG, twice the size of the object's first frame, standing where that frame stands. It
holds the canopy only: the trunk is painted in the backdrop. The engine bends it for the nine sway frames.
The three big crowns also hide unfinished backdrop (sawn-off trunks, a floating bough, bare patches), so a new
picture must be dense wherever the original was, clear over the huts and bridges, and run right off the map's edge.
To try others without a build: `RH_REMADE_DIR=/folder/with/ArbreNN.png rhviewer ...`, or
`rhshots OUT Sherwood@770,800 --zoom 2 --remade`.

## Ground pictures

`ground/NAME.jpg` replaces the whole backdrop `NAME.map`, at twice its size (`src/render/remade/ground.rs`). Painted with
GPT Astra in overlapping tiles straight over the original, then warped back into place, its large-scale light taken from
the original, and joined along quiet seams. Everything must stay within a pixel or two: paths, masks and see-through
trees keep the original's outlines. The four pictures moved at most 1 px.
`Sherwood` keeps the original's unfinished places under the crowns, but for a smooth patch by the wasps' nest tree,
which shows beside the new crown and was filled with leaf litter.
`tools/art/repaint_ground.py` cuts the tiles and puts the painted ones together (the prompt is in it).

## Interface

`src/ui/paint.rs` (`REMADE`) draws these at twice the size of the pictures of `DEFAULT.RES` they stand for.

- `astra/scroll.png`, 992×2000, for the scrolls `PIC 0xa2` and `0x93`: painted with GPT Astra. The last 96 rows are the
  lower roll; what is above can be cut at any height, so a message of any length gets a scroll that is not stretched.
- `astra/map.png`, 1258×960, for the campaign map `PIC 0x7b`: painted with GPT Astra, every place where it was, since
  markers and buttons lie over it. Towns with a mission light up in this map's own drawing.

`fonts/`: the lettering (`src/text/lettering.rs`) is drawn from two typefaces under the SIL Open Font License (texts
beside them): Fondamento by Astigmatic for the calligraphic hand, Pirata One by Rodrigo Fuenzalida and Nicolas Massi for
titles. Size, average width and colours are measured from the game's own bitmap fonts when it starts.

Look at them: `rhui --remade --out-dir DIR` (menus, HUD, map), `rhtext MISSION --show-text 0 --remade --out FILE`.
