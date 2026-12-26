# Robin remade

The hero as a 3D figure in the original's costume, proportions and poses, for the packs of `src/hdcharacters.rs`.

- `poses.npz`: his joints in every frame remade so far, `ANIM_FRAME`: standing, fidgets, walk, run, sword fight, climbing, bow,
  crouching, searching, punching, giving, hits, falls, lying and carried: all he does. A joint a pose does not have is NaN.
  Fitted with `fit.py`, `track.py`, `track_more.py` to the original's 16 views at once (camera at 35°), then made steady by
  `smooth.py` and `finish_more.py`. `fk_jointed.py`, `run_jointed.py`, `finish_jointed.py`: the later, better fitter, which turns
  limbs of fixed length instead of moving joints (climbing). `bow0` and `bow2` are the ends of the staff.
- `model.py`: the figure round the joints. Flat faces and straight edges, as the original's few-sided figure had (`FACES`).
- `sword.py`: the arrow he plucks out, and joints that only some poses have.
- `add_bow.py`: the bow in his hand, its arrow, and the purse.
- `gaps.py remade`: frames the pack lacks (only 136, a pile of leaves without him). `sheet.py`: packed frames beside the original. `todo.py N`: which poses still need rendering, in N lists.
- `bake.py POSES OUT ANIM:FRAME...` (Blender's `bpy`, about 8 s a pose): the 16 views. `PAD=40` where the staff swings wide.
- `compare.py`, original above new; reads `out2/`. `shadow.py`: the shadow lies straight below him.
- `pack.py ANIM...`: adds these animations to `remade/Characters`; put that folder at `<data_dir>/remade`, or name it in
  `RH_PEOPLE_DIR`.

Looked at and settled with the player: straight edges, dark lower chest, sloping shoulders, slim hands.
Run from the root of the repository, with `tools/` beside it.
