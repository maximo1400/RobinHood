# Robin remade

The hero as a 3D figure in the original's costume, proportions and poses, for the packs of `src/hdcharacters.rs`.

- `poses.npz`: his joints in every frame remade so far, `ANIM_FRAME`: 0 to 12, 50, 51, 134 (standing, fidgets, walk, run).
  Fitted with `fit.py`, `track.py`, `track_more.py` to the original's 16 views at once (camera at 35°), then made steady by
  `smooth.py` and `finish_more.py`. `bow0` and `bow2` are the ends of the staff.
- `model.py`: the figure round the joints. Flat faces and straight edges, as the original's few-sided figure had (`FACES`).
- `bake.py POSES OUT ANIM:FRAME...` (Blender's `bpy`, about 8 s a pose): the 16 views. `PAD=40` where the staff swings wide.
- `compare.py`, original above new; reads `out2/`. `shadow.py`: the shadow lies straight below him.
- `pack.py ANIM...`: a copy of the HD folder in `hd/` (links) with his frames replaced. Try it with `RH_HD_DIR`.

Looked at and settled with the player: straight edges, dark lower chest, sloping shoulders, slim hands.
Run from the root of the repository, with `tools/` beside it. Left to do: fighting, bow, climbing, everything else he does.
