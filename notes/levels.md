# Level (.rhp) and mission (.rhm) formats

Tool: `tools/rhlevel.py` (`tags`, `dump FILE [--json OUT]`, `actors RHM [--json OUT]`, `check [FILE...]`,
`overlay RHP MAP OUT.png [--rhm RHM] [--scale N]`).

[obs] 9 levels (13 chunk types), 39 missions (10 types plus BOYZ/HIRN subchunks), 507 chunks. All lengths known.

`.rhm` parsing needs `DATA/Configuration/profile.cpf` (character type tables, see below) because the OILE record
length depends on the civilian's class.

Legend: **[bin]** / **[obs]** seen in code or bytes, **[eng]** engine choice.

## Container / chunk walker [obs]
Toolbox.cpp: `FUN_005e1d50` (open/expect chunk), `FUN_005e1d00` (peek tag), `FUN_005e2300` (skip), `FUN_005e20c0`
(close + size check "Read size %d does not match expected"). `FUN_005f52b0(ptr,n)` = raw read, `FUN_005e0c90` = string.
```
chunk:  char tag[4]   // file order; the code byte-swaps and compares with e.g. 0x4D455548 'MEUH'
        u32 size      // number of bytes after this field (version included)
        u32 version   // checked against the expected version, mismatch = fatal
        payload
str16:  u16 len, char[len]   (no terminator)
poly:   u8 junk, u16 n, n*(s16 x, s16 y), u8 junk     // FUN_0057cd60, vtable slot 1 of every sector class
```
- Root: `.rhp` = `MEUH` v2, `.rhm` = `DUTY` v2; the root payload is a flat chunk list in fixed order.
- Most child payloads are custom serializations, not chunk lists. Exceptions: `BOYZ` and `HIRN` start with `u16 count`
  followed by that many real sub-chunks.
- The loader is the dispatch switch in `FUN_004c0510` (RHengine.cpp). Unknown chunks are skipped with "ACHTUNG : Unknown chunk skipped".
  It also accepts a `DBGN` tag (ignored). The loading-screen strings name the chunks; they are quoted below.

## Coordinate system [obs]
All positions are **backdrop pixels**: x to the right, y down, with the origin at the top-left of the `.map` image.
Overlays line up exactly with the art: walk-area outlines follow paths, rock tops, walls and stairs (see the PNGs).
The isometric look is baked into the art. There is no world-to-screen transform. Height is a separate field
(`z` on elements, the third value in PPPP jump points, `h` in WOAW), and "layers" are walk planes stacked
on the same 2D image (ground, rock tops, wall walks, tower floors…). Polygons are clamped to `grid*64` pixels
(`DAT_006c0a9c+0x3e98/0x3e9a` = grid size, in 64-px cells) **[obs]**.

## How files link [obs unless noted]
- The `.rhm` `FOOT` chunk gives `level` (e.g. "lincoln") and `proto_id`. The `.rhp` `SPOK.proto_id` must match it,
  otherwise the game warns "ACHTUNG : Proto level and mission mismatch". All 39 missions match their level.
- The engine opens `<level>.rhp` (MEUH) and `<mission>.rhm` (DUTY) from `DATA\Levels\` (`.rhp`/`.rhm` suffixes at
  0x6af388/0x6af37c). The mission script is `<mission>.scb`, with the same base name.
- Backdrop: `FUN_004c28c0` builds `Levels\<modeDir>\<level>.map` and `.min`. `FOOT.mode` is a bitmask that selects the directory:
  `1=\Day\ 2=\Fog\ 4=\Night\ 8=\Attack\ 0x10=\Custom1\ 0x20..0x80=\Custom2..4\` (strings 0x6af54c..0x6af5a0).
  If the file is missing it falls back to `\Day\`, then to `Levels\`. That explains why `Fog/` only contains some
  `.map` files (e.g. Fog Leicester uses the Day map but has its own `.min`). H07_Not_MK uses mode 0x10 → `Custom1/Nottingham.map`.
  The mode also sets the ambient colour: fog = RGB565(0x55,0x4d,0x5a), night = black, otherwise (0x2d,0x2d,0x23). It also sets
  `+0x4cc0` (400 for day/custom `0x4c1b00`, 300 for fog/night `0x4c1b0b`): the level's default sight range in pixels, copied to soldier AI `+0x6c0`/`+0x6c2`/`+0x6cc` (`0x4865d3..0x486612`, `0x48ebe0`, changed by `#225 SetSightRange` `0x57ae60`) **[bin]**.
- Lighting masks: `DARK.modes`, `LOUD.modes` and the sprite-patch masks are ANDed with `FOOT.mode`, so objects only exist in some
  lighting variants (e.g. DARK modes=4 → night only) **[obs]**.
- Sprites: elements and patches name an `.rhs` file stem plus an object name inside it (e.g. `Linriver` / `Lincoln - Riviere_b1`,
  `Treecr01` / `Croisement01 - Arbre01`). These exist in `DATA/Animations/{Day,Fog,Night}/`. `RHSpriteScriptor.cpp` (`0x5bf46e..0x5bf568`) prefixes `Data\Animations` (`0x6a72bc` → `0x6c0630` at `0x40a541`) and appends the same `[level+0x4ad0]` lighting subdirectory (`\Day\`, `\Fog\`, `\Night\`, `\Attack\`, `\Custom1\`..`\Custom4\`) **[bin]**. A file missing there is tried in `\Day\`, then in `Data\Animations\` itself (`0x5bf6bd`, `0x5bf7d4`) **[bin]**. So Day-only files (e.g. `not_concours`, the Nottingham banners, whose frames carry patches of daylit wall) look daylit on fog maps in the original too.
- Script hooks: many names carry a script-object id suffix, e.g. hero `hidden_pc01_800000c1`, sector `ZP06Sud_80000170`,
  `BOOM` target `Cible1_800001bb`. `0x46e90c` binds the full name directly to a class in the `.scb` VM (`SBSimpleVirtualMachine::Bind` `0x639a30` → `0x639280`, logging `"Bind failed, unable to find the class %s"`) **[bin]**.

## .rhp chunks (`MEUH` v2), fixed order
| Tag | ver | Loader (Game.exe) | Meaning | Status |
|---|---|---|---|---|
| SPOK | 3 | FUN_004c38d0 "misc info" | `u32 proto_id, u8 flag(+0x4aa8), u32 (+0x42a4)`. flag=1 for Croisement*/sherwood (forest), 0 for cities | obs |
| STAT | 2 | FUN_004c3630 → FUN_004eb120 + FUN_00558670 "motion info" | walk areas + pathfinder graph | full parse |
| TEXT | 2 | FUN_004eb830 "material" | `u16 n; n×{u8 material, poly}`: ground material zones (`0..8`, else default `+0x4188`); queried into mover `+0xfc` (`0x46ce13..0x46ce51`) for walk/run noise (`FUN_0047ef70`), the burst of a purse and `.fxg` type-0 footsteps **[bin]** | obs |
| WOAW | 3 | FUN_004ef340 / FUN_005a3810 (RHsightobstacle.cpp) "sight info" | sight obstacles (3D boxes) | full parse |
| `007 ` | 2 | FUN_004ed9b0 / FUN_0051faf0 "bond info" | `u16 n; n×{s16 x0,y0,x1,y1; s16 a,b (-1 none); u16 layer}`: connections between WOAW sight obstacles (`level+0x4144`, `0x4eda1a`), not walk areas (review r2) | obs |
| FACE | 2 | FUN_004fbc30 / FUN_00523df0 (RHmask.cpp) "mask and sector info" | occlusion masks (the largest chunk) | parse, mask bytes opaque |
| FLIM | 2 | FUN_004c3680 "elements" | static `.rhs` sprites placed on the map | obs |
| FARM | 4 | FUN_004ebc80 "buildings" | buildings and doors | obs |
| ` AZ ` | 2 | FUN_004ebbd0 → area vfunc FUN_0057e060 "lifts" | ladders/lifts between layers | obs |
| DARK | 2 | FUN_004ebab0 | `u16 n; n×{u16 layer, poly, u32 modeMask}`: dark/shadow zones per lighting mode | obs |
| TUPO | 3 | FUN_004c3930(.,1) / FUN_0054eea0 "background patch" | animated/state backdrop patches (doors, gates) | parse, fields partly named |
| LOUD | 2 | FUN_005a8470 → FUN_005b4b50 / FUN_005b3f30 "sound sources" | ambient sound emitters | obs |
| PPPP | 4 | FUN_004fb510 (RHfastfindgrid "Jump zone") | jump zones + jump links | obs |

### STAT (walk areas) [obs]
```
u16 nLayers
  per layer: u16 nAreas
    per area: u8 kind (0 → class 0xf0 FUN_0057d490, else 0x108 FUN_0057dc80 = lift-capable area)
              u32 id(+0x54) ; poly outline
              u16 nSeg; nSeg × (s16 x0,y0,x1,y1)        // blocking border segments tested by straight-line path check FUN_00557e70 (0x4eb50a, 0x5548c6) [bin]
              u32 flag(+0xec != 0)
              u16 nHoles; nHoles × {u32 id; poly}     // obstacles inside the area (rocks, trunks, houses)
u16 n; n × (f32, f32)                                // always 1 × (6.0, 4.0): the one character size the corner masks are made for ([movement](movement.md))
graph: u16 nL; per L: u16 nA; per A: u16 nB; per B: u16 nNode;
   node: u16 k, u8[k]; s16 pos.x,pos.y; s16 p1.x,p1.y; s16 p2.x,p2.y; u32; u16 m, u16[m] links
u16 nEdge; nEdge × {u16 from[4] (layer,area,B,node), u16 to[4], u32, u32, u16 m, u16[m]}
u16 nEdge (same count); nEdge × { u8 c; if c!=0xFF: u8, u16 k, u8[k], u16 k2, u8[k2] }
```
Layer counts: Croisement 2, derby 12, leicester 7, lincoln 14, nottingham 9, sherwood 9, york 7. The global area index
used everywhere else (`area` fields, `DAT_006c0a9c+0x4064` list) is the running index over all layers' areas and holes (each pushed via `0x4e8bd0` at `0x4eb4d3` and `0x4eb743`, followed by the default area at `0x4eb7c8`) **[bin]**.

### WOAW (sight obstacles) [obs]
`u16 n; u16 areaIdx[n]` (areas marked as sight-relevant), then `u16 nObs` × {`u16 k; k×(f32 x, f32 y, f32 z(<0.1→0), f32 h)`;
`f32 min[3], max[3]`; `u8 hasLink [u16,u16]`; `u8 ×5 flags`; `u16 m, u16 areaIdx[m]`}. Box corners are the 4 ground points.
`z` is the bottom elevation (`< 0.1 → 0`, bottom plane `+0x100`) and `h` is the top elevation (`top` plane `+0xa8`; `0x5a38fe` computes `min/max(y − h)` for the 2D screen-Y bounds in `FUN_005a3810`) **[bin]**.

### FACE (masks) [obs]
`u16 n` × {`u16 layer`, `u8 flags`, `[flags&1] poly front`, `[flags&2] poly back`, `s16 pos.x,pos.y`, `s16 size.w,size.h`,
`u16 len, u8 mask[len]`, `[flags&0x10] u16 m, u16 obstacle[m]`}. `mask` is a row-RLE 1-bit occlusion mask (`FUN_005bbf20`).
`flags & 4`: the mask is also cut out of the enemy view cones, on floors of its layer and below ([rendering](rendering.md#masks-cut-the-view-cones-bin)).
- **Draw mode 0 (`FUN_004ede00`, normal characters)**: tests `layer == m.layer`, `flags & 1 != 0`, rect intersection, and `FUN_005243a0` (`front` polyline, `y_front > feet.y`). **Never tests `back`.**
- **Draw modes 1/2 (`FUN_004ee120`, 3D elevated sprites)**: masks with `flags & 2 != 0` are registered on the level's special layer (`level+0x3e9c`, `FUN_004eddb0`) and tested against `back` (`FUN_00524530`, same `y_back > py` check).

### FLIM / element (RHelement, vtable+0x38 = 0x4a9ec0) [obs]
`str16 rhs, str16 object, s16 x, s16 y, u16 z, u8 flag(+0xa8), u8 (+0x12), u8 (+0xd0), poly`. The poly (`+0xd4`, usually 2 points)
is the piecewise-linear depth-sort baseline tested against another actor's `(x, y)` in `0x4aa9a0..0x4aab15` (falling back to sprite Y `+0x50+0x28` if empty) **[bin]**.

### FARM (buildings) [obs]
`u16 n` × {`u8 kind` (0 = door group, else building object 0x11c FUN_0057e4d0 whose vfunc+0x10 = FUN_0057e710); `u16 m`; m × door}.
door (`FUN_0051b2a0`, `0x51b2c8..0x51b370`): `u8 type(0..7)`, `u8 active(+0x08)`, `u8 flags(+0x8c PC lock, +0x8f lockpickable skill 0x1c, +0x8d soldier lock, +0x8e civilian lock)`, `u8 alt_flags(+0x90, +0x93, +0x91, +0x92 — swapped with +0x8c..+0x8f by FUN_0051b660 when an owning patch toggles)`, `poly`, `s16 x,y, u16 area, u16 layer`,
`s16 doorX, doorY` (the blue dots in the overlay sit on doorways), `s16 x,y, u16 area, u16 layer` (other side; area/layer order confirmed at `0x51b41e..0x51b42b`).

### ` AZ ` (lifts) [obs]
`u16 n` × {`u16 areaIdx`, `u16 skipped`, then area vfunc+0x10: `u8 type(1..3)`, `poly`, `u16 m`, m × door (stops), `u16`}.

### TUPO / POUF (background patches) [obs layout]
`u16 n` × {element, `u8` (1 in every file), `u32 f` [if ≠0: `u16 flat area, u16 layer`: hole switch `(f - 1) / 2`], three `u8` animation flags (148/149/150),
`s16 x,y` (patch point), `u16 area, u16 layer`, `u8 repeatable, u8 bake`,
`u16 n×(u16,u16)` FACE (layer, mask index), `u16 n×u16` WOAW sight obstacles, poly(0x44), poly(0x42),
the same two lists for the active state, 4 polys (0x44,0x42,0x184 step-on zone,0x84), `u8` set off by its doors, `u8` (no reader), `u16 n×u16` FARM door indices, `u16`}.
The .rhm POUF chunk uses the same serializer. Patches start inactive. Switching swaps the associated
door lock sets (`0x54fe10` → `0x51b660`) and changes the active masks and obstacles (`0x54fe50`)
**[bin]**. See [world objects](world-objects.md) for animation timing and [rendering](rendering.md)
for the engine draw order of door facades.

### LOUD (sound sources) [obs]
`u16 n` × {`u32 soundId`, `u8`, `u8 type` [type==2: `u16 min,max,count` timing], `u8 shape` [0: `u16 r0, u16 r1, u8`,
`u16 k, k×(s16 x,y)`, `u8`, `u16 vol, u16, u16`], `u8`, `u32 modeMask`}.

### PPPP (jumps) [obs]
`u16 nZone` × {poly, `u16 area (-1 → default)`, `u16 id`, `u8`}; `u16 nJump` × {endA, endB, `u8 kind`},
end = `s16 x,y,h, s16 x,y,h, u16 zone` (`0x51e230`).
**[bin]** `0x51e700` resolves a zone's flat STAT area into `+0x98` and reads the final
restriction byte into `+0x9c`. Each end holds the **destination** zone for a jump
starting there. `0x4fb66c..0x4fb6e6` pairs the two ends at `+0x20` and assigns each
end's own area (`+0x1c`) from the other end's zone. **[obs]** Resolving both midpoints
by screen position instead loses four links on overlapping floors (zero-based PPPP
indices Nottingham 8, Leicester 9, York 57 and 58). **[eng]** The engine appends these
links to preserve saved path indices.

## .rhm chunks (`DUTY` v2), fixed order
| Tag | ver | Loader | Meaning | Status |
|---|---|---|---|---|
| FOOT | 4 | FUN_004c1ab0 | `u32 proto_id, u32 mode (lighting bitmask, see above), str16 level, u32` (mission number? 0..51) | obs |
| POUF | 3 | FUN_004c3930(.,0) | mission background patches (same as TUPO) | obs |
| BOYZ | 3 | FUN_004c1be0 "actor chunk" | `u16 n` + n sub-chunks, always MEOW, SCOT, OILE, TOTO, BORG, BOOM | full parse |
| ZORG | 2 | FUN_004c2830 → FUN_004a74f0 (RHElementBonus.cpp) | bonus pickups: `u16 n` × {u16 type, u16 value, u16 x, u16 y, u32 dir(&0xf), u32, s16 sightObs, s16 area, u16 layer} | obs |
| HIRN | 2 | FUN_004fa8e0 | `u16 n` + sub-chunks NLIP (FUN_004fb230), BUSH (FUN_004faf40), HOLE (FUN_004fb1d0), `POW ` (FUN_004faaa0): hiding spots, archery paths | full parse |
| RAIL | 3 | FUN_0051cd10 → FUN_0051cac0 / FUN_00551bb0 (RHpath.cpp) | patrol paths: `u16 nPath` × `u16 nWp` × {s16 x, s16 y, u16 area, u16, u8 isScript, u16 len, bytes} | obs |
| SKRO | 4 | FUN_004c20a0 | scrolls/parchments (RHElementScroll.cpp, class 0x170, read FUN_004ba030), see below | full parse |
| TING | 3 | FUN_004c1ee0 | mobile objects = carts (RHelementmobile.cpp, class 0x270, read FUN_004ad5f0), see below | full parse |
| GULP | 2 | FUN_004fb8e0 | `u16 n`×{s16 x,y, s16 area, u16 layer} script points; `u16 m`×{poly, u16 id, u16 layer, u8 hasName [str16 name]} script sectors (FUN_0057f8c0) | obs |
| CAVE | 3 | FUN_004c1f90 "building tenants" | `u16 n` (one per FARM building) × {u16 k, u16 actorIdx[k], u8} | obs |

### BOYZ sub-chunks
| Sub | ver | Loader → class, read method (vtable+0x3c) | Content | Count (39 files) |
|---|---|---|---|---|
| MEOW | 2 | skipped ("Unimplemented chunk") | always `u16 0` | 0 |
| SCOT | 4 | FUN_004c2200 | player heroes / start points ("Beam me at…") | 218 |
| OILE | 3 | FUN_004c1d20 → class 0xa9c ctor FUN_0046ffe0, vtable 0x677824, read **0x470480** (rhelementactorcivilian.cpp) | civilians + VIPs | 427 |
| TOTO | 2 | FUN_004e35f0 → factory **FUN_004a0f10** (RHelementactorpc.cpp) | extra player characters (merry men, Marian…) | 27 |
| BORG | 4 | FUN_004c1df0 → class 0xdd0 ctor FUN_004a1bc0, vtable 0x677ff4, read **0x4a1e90** (RHelementactorsoldier.cpp) | soldiers, incl. allied merry-men fighters | 2463 |
| BOOM | 5 | FUN_004c2150 → class 0x18c ctor FUN_004bac30, vtable 0x6789a4, read **FUN_004bb820** (RHelementtarget.cpp) | targets / destructible props | 478 |

(0x470480 and 0x4a1e90 are not Ghidra functions in the shared DB; decompile them by address.)

- **TOTO actors are player characters [bin]**: `FUN_004e35f0` builds each with the `RHPC` factory
  `FUN_004a0f10` and adds it with `FUN_004d8460(pc, 1, 1)`, which files every element of type
  `& 0xf == 0xc` — SCOT heroes and TOTO PCs alike — into the level PC list `+0x4940` (and the side-0
  list `+0x4cd0`). They are selectable heroes while active / on the map; scripts hide them at start
  (S01 Stutely + MerryManA/B/C, S02 Will, S03 Little John, S04 Tuck, H07 Marian + merry men,
  H09 RobinTown) and bring them in with `SetActorLocation` + `Activate` (+ `AddPCToGang`).
  Engine [eng]: `Scene::load` makes TOTO sprites `SpriteKind::Hero` (label `<rhs> (<class>)`, own
  `Mover`), `World::from_scene` binds them by that label; `ScriptRuntime::release_idle_npcs` also
  hands an idle script-placed PC (no `LockAI`, no loop/freeze anim) back to the player **[eng]** (Game.exe
  has no separate "scripted" hold on PCs). Previously they were NPC `Actor` sprites, so S01's untied merry men never
  became controllable ("after untying the heroes nothing changes").

#### Common character header (30 bytes) [obs: same read order in all three readers]
```
s16 x, s16 y            // backdrop pixels (feet)
u32 dir                 // facing = dir & 15 -> sprite +0xd8/+0xda
u32 action              // initial action/state (TOTO: FUN_004a1450 switch 0,3,14,45,47,48,134,136,159,162,219,270;
                        //   OILE/BORG store it at vbase+0x4c4). 3 is by far the most common.
                        //   Civilian/soldier AI init: see below.
s16 sight_area          // index into level table +0x4144 ("projection area"), -1 none; the engine warns
                        //   "Civilian (%d,%d) map position not lying in projection area screen box"
s16 area                // walk area, index into +0x4064 (-1 -> default +0x4184)
u16 layer               // -> sprite +0xde
u32 light               // -> sprite +0xfc (same as SCOT `light`)
u32 type                // index into the profile.cpf table for this class (TOTO: PCs, OILE: civilians, BORG: soldiers)
```
Civilian and soldier initial actions, `FUN_00414550` **[bin]**. Counts across all 39 missions **[obs]**.
The engine already selects the matching animation for each of the four poses 48, 159, 162 and 270.

| Action | AI (main, sub) | Placement and engine behaviour |
|---|---|---|
| 0, 1, 3 | (1, 0xb) | Normal duty. Other unsupported ids log “Initial action %u not supported by AI” and act like 3 in the original. |
| 0x2d, 0x2f | (0, 1) | Dead, zero health via vfunc `+0xc4`, actor `+0x490 = 1`. `Scene::placed_dead` covers 68 bodies including H02's hanged man and Str02's battlefield. |
| 0x30 | (0, 2) | Unconscious: `FUN_00414550` (`0x4146fb`) calls `vfunc +0xdc(300, 0, 0)` (`FUN_00471c00`), which sets the KO meter `+0x1c8 = 300` (`KO_METER_MAX`), sets KO flag `+0x1ce = 1` (`>= 70`) and seeds countdown `+0x1ca = ko_period` (`vfunc +0xc0`, `0x471e3b`) **[bin]**. The hero switch sets posture 3 (lying). H12_Not_MP sprite 67, SDBW Archer03, starts in the lying loop with full KO meter 300. |
| 0x9f | (1, 0xb) | Kneeling, posture set and `+0x16f = 1`. 41 civilians and 54 soldiers, including H12 sprite 249 with a route. |
| 0xa2 | (0, 3) | `SLEEPING-NAPPING` (`FUN_0041c130`), then `FUN_00486f60` and `FUN_00419fb0(4)`. 26 soldiers. AI starts off duty, with no KO meter or KO timer. |
| 0x10e | (1, 0xb) | `+0x170 = 1`. 21 civilians and 89 soldiers. |

`+0x16f` / `+0x170` are the pose he takes again whenever he is back on his post (`0x410e60..0x410ea4`, [ai](ai.md)) **[bin]**. Actors with routes
start on post and take up their routes on duty **[eng]**. For action 0xa2 see
[sleeping sentries](ai.md#sleeping-sentries). The sentry stays asleep until interrupted, even if assigned a path.

SCOT uses the same first 26 bytes (`a`=dir, `b`=action, `c`=sight_area) without `type`. Facing **[bin]** (`0x5fcd40`, tables `0x67a7a0`/`0x67a7e0`):
dir `0..15` indexes `(sin(d·π/8), -cos(d·π/8))` clockwise from `(0, -1)` (0 = up/north, 4 = east/right, 8 = south/down, 12 = west/left).

Per class, after the header:
- **TOTO** [obs]: `u32 u3c` (read, unused in loader) · `u8 hasName [str16 script]`.
  The PC's profile byte `hero` (+0x35) selects a full hero vs a helper object.
- **OILE** [obs]: `s16 path` (RAIL index, vbase+0x4a4, -1 none) · `u32 wealth` (+0x4f0, summed into the mission
  total +0x4a68; carried money stolen/searched at `0x48d686..0x48d6ae`, confiscated at `0x5729fc..0x572a17`, added to on pouch pickup `0x4a3fce..0x4a400f` **[bin]**) · if the civilian class `kind == 4` (beggar, FUN_00470ca0):
  10 × {`u16 n`, `n × u16`} (FUN_00470a10 → `+0x700`: `SKRO` scroll indices, payment n reveals list n via FUN_00471090 **[obs]**; `world-objects.md` §7) · `u8 hasName [str16 script]`.
  Civilian kind 5 (VIPs) gets a tinted colour (FUN_00470ce0).
- **BORG** [obs]: `u8 b_a38` · `u32 u_a20` (stored u16; 0..100) · `u32 u_4c0` (always 0) · `u32 wealth` (as OILE)
  · `u16 n, n × u16 squad` (AI `+0x320` = `vbase+0x7bc` at `0x4a1fa7..0x4a1ff9`, resolved from `[level+0x4d4c]` into subordinate list `AI+0x2fc` at `0x41ab78..0x41ac10` for patrol grouping `FUN_0041ac50` **[bin]**) · `s16 path` (RAIL index, vbase+0x4a4) · `s16 path2`
  (vbase+0x4a6; the **alert route**, -1 none, see [ai](ai.md#alert-route-path2) **[bin]**) · `u8 hasName [str16 script]`.
- **BOOM** [obs]: `s16 x, y, z` (z<0: none) · `u32 dir` · `u32 anim` (FUN_005b76e0 with dir) · `s16 sight_area,
  s16 area, u16 layer` · `str16 rhs, str16 object` (sprite; rhs may be in Characters/ e.g. `TG_BowTarget` or
  Animations/ e.g. `Trapcr01`) · `u32 target_flags` (`+0x168`: `0x0001` arrow, `0x0002` lever/mechanism, `0x0004` handle/search, `0x0008` named-hero handle, `0x0010` kick skill `0x09`, `0x0020` stone, `0x0040` apple, `0x0080` heal, `0x0100` skill `0x17`, `0x0200` listenable, `0x0400` take target; verified `0x4baf50..0x4bafea` & `0x4bb903`) · `s16 stand_x, stand_y` (where its user stands, `world-objects.md`) · `2 × s16` (dropped) · `poly`
  (min y → +0xf8 depth line) · `u8 flag` (+0xa8) · `u8 hasName [str16 script]`.

SCOT hero [obs]: `s16 x, s16 y, u32 dir (0..15 = one of the 16 sprite facings), u32 action, u16 sight_area, u16 area (-1 = default),
u16 layer, u32 light (<9, else level default SPOK+0x42a4), u8 flags[10] (bitfield), u8 hasName [str16 scriptName], u8 last`.
Script names link SCOT to .scb objects. Nonzero `last` fixes the hero. See [hero assignment](animation.md).

### Character profiles: `DATA/Configuration/profile.cpf` [obs]
Loaded by RHProfileManager (`FUN_00564580`, singleton `DAT_006c0e84`) as six sections, each `u32 count` + records:
| # | Reader | Vector | Record | Content |
|---|---|---|---|---|
| 1 | FUN_00568e00 | +0x34 | 348 bytes (13×u16, 2×u8, 2×u16, 10×{u32,4×u16,u32,u32,6×u16}) | 27 [sword profiles](actions.md) |
| 2 | FUN_00569f40 | +0x44 | 81 bytes | 4 [ranged profiles](actions.md) |
| 3 | FUN_00565490 | +0x14 | `str16 rhs, str16 name_fr, str16 label, u8, u8 hero, 3×u16, char code[4], …, bound(4×f32,u8), point(2×f32), u16,u32,u32,u16,u16` | 10 PCs (RobinHood, RobinTown, LittleJohn, Friar Tuck, Stuteley, WillScarlet, LadyMarian, MerryManA/B/C) |
| 4 | FUN_0056a7d0 | +0x24 | `str16 rhs, name_fr, label, u16 health, 4×u16, u8, 3×u16, u32, char code[4], u16, u8, 4×u16, u32, u32, u8 light_class, bound, point, u16, u32, u32` | 68 soldier types |
| 5 | FUN_00566570 | ? | 63 mission records | [campaign](game-flow.md) |
| 6 | FUN_00564ea0 | +0x64 | `str16 rhs, name_fr, label, u32 kind, u32, char code[4]` | 24 civilian types, runs to EOF |

`rhs` is the file stem in `DATA/Characters/` (e.g. `Guard A00` → `Guard A00.rhs`). Soldier `code`: SDHL halberdier,
SDSW swordsman, SDBW archer, SDOF officer, SDKN knight, SDLN lancer, SDCB crossbowman, SDRD rider, SDMD merry man
(**ally**, MerryManBow/Staff), SDTM trainer, VPxx VIP bosses (Guisbourne, Longchamp, Scatlock, Sheriff). Colour
variants 00..05 = Bleu/Jaune/Orange/Rouge/Noir/Vert (from `label`), with rising `health` (80→120).
Civilian `kind`: 0 man, 1 woman, 3 child, 4 beggar, 5 VIP (Ranulph, Godwin, PrinceJohn, Guisbourne, Sheriff…).
The tool finds section 6 by scanning for a count whose records end exactly at EOF (section 5 is skipped).

### SKRO (scrolls / parchments) [obs]
`u16 n` × { `s16 x, y`, `u32 dir`, `u32 action` (always 190), `s16 sight_area, s16 area, u16 layer`,
`u8[3]` (+0x16c), `u8` (+0x16f), `u8 flag` (→ FUN_004ba7a0(1)), `u8 hasName [str16 script]` }. 242 entries;
names like `ParchArcherDebut_80000258`, `Info_biere_80000143`: readable info/hint scrolls tied to script objects.

### TING (mobile objects: carts) [obs]
`u16 n` × { nested chunk `FLIM` v2 (`u16 n` × element, same as .rhp FLIM, coords relative to the cart), nested chunk
`WOAW` v3 (`u16 n` × sight obstacle, same record as .rhp WOAW, n=0 in all files), `poly` footprint (area object
+0xec vfunc+4), `s16 x, y` position, `u8 [s16,s16]`, `u8 [s16,s16]` optional points, `u16 path` (RAIL index the cart
follows, FUN_00550f60), `u32 path_start` (+0x184, `0x4adab2` → `FUN_005505b0` sets current waypoint byte stepped by `FUN_005505c0` **[bin]**), `u32` (3 in all ten files, no use found), `s16 sight_area` }.
10 entries (one `chariotNN` cart per Emb*/Tac* convoy mission).

### HIRN sub-chunks [obs]
- `HOLE` (FUN_005223f0): `{s16 x, y, u16 area, u16 a, u16 b}`.
- `BUSH` (FUN_005215f0): `{s16 x, s16 y, s16 area, u16 layer}`, bush hiding spots (up to 609 per mission).
- `POW ` (FUN_004faaa0): `{s16 x, y, u32 dir, u32, u16, s16 area, u16 layer}`; the area must have flags 1|2 or the
  engine warns (RHfastfindgrid.cpp); builds a 0xbc object (door-like, FUN_0051aa00): where men leave the map and [reinforcements](game-flow.md) come in **[bin]**.
- `NLIP` (FUN_0057f360, RHsector.cpp class 0x84): archery paths: `s16 area, u16, poly`, `u16 n` × point
  (FUN_005225a0) `{u16 x, y, s16 area, u16, u8 shoot, u16}`; `shoot` marks shooting points ("Archery path with
  shooting point" warning if it is first/last).

### Unified actor JSON (`rhlevel.py actors RHM`, also `"actors"` in `dump --json`) [tool contract]
A list; order = SCOT, TOTO, OILE, BORG, BOOM, SKRO, TING, each in file order. Every object has exactly these keys
(null when not applicable) plus `extra` (all remaining raw fields of that record, names as in the parser):
| key | meaning |
|---|---|
| `kind` | `hero` (SCOT), `pc` (TOTO), `civilian` (OILE), `soldier` (BORG), `target` (BOOM), `scroll` (SKRO), `cart` (TING) |
| `chunk`, `index` | source sub-chunk tag and index inside it (BORG `squad` refers to BORG indices; CAVE indices go into the vector `+0x48d8` in the order `FUN_004d8460` registered the actors **[bin]**; the same index as the scripts' `GetActor`, [table](script-runtime.md); see CAVE below) |
| `team` | `player` (hero/pc), `neutral` (civilian), `enemy`/`ally` (soldier; `RHSoldier::vfunc+0x130` `0x4a5d30`: `profile+0x5c & 1 == 0` → ally: `SDMD`, `*05` green soldiers, `Knight02`; `SDTM` `Trainer` has bit 0 = 1) **[bin]**; null otherwise |
| `x`, `y` | backdrop pixels (cart: its position field) |
| `facing` | `dir & 15`, 0 = up, clockwise (null for carts) |
| `area`, `layer`, `sight_area` | walk-area index (-1 default), walk layer, projection-area index (-1 none) |
| `light`, `action` | lighting class, initial action id |
| `type` | index into the profile table of the class |
| `rhs`, `object` | sprite: `.rhs` stem (Characters/ for people; targets/carts may use Animations/), object name (targets/carts) |
| `class_code`, `class_kind` | profile fourcc (e.g. `SDOF`, `CVPM`) and civilian kind / PC hero flag / soldier null |
| `script`, `script_id` | script object name and its 8-hex-digit .scb object id suffix (e.g. `80000042`) |
| `path`, `path2` | RAIL path indices (null = none) |
| `squad` | BORG indices commanded (soldiers only) |
| `wealth` | money carried (`+0x4f0`, civilians/soldiers; looted at `0x48d686` / `0x5729fc`) **[bin]** |

### Actor placement [obs]
- On a walk area: heroes 218/218, PCs 27/27, civilians 425/427, soldiers 2431/2463 (98.7 %), scrolls 240/242,
  targets 353/478 (targets often stand on rocks/walls outside walk areas), carts 8/10.
- Patrollers: 715 soldiers have `path`; median distance to their RAIL polyline 6.3 px, 447 within 16 px, 511 within
  64 px (the rest start elsewhere and walk to their route). `path2` routes start on average 100–400 px away.
  Overlay colours: hero purple, pc cyan, civilian white, enemy soldier red, ally soldier yellow-green, target orange,
  scroll pale yellow, cart brown; a tick shows the facing; dark-green line = soldier → start of its RAIL path.

## Ghidra addresses (all **[obs]**)
- Level load: `FUN_004c0510` (RHengine.cpp); background/minimap load `FUN_004c28c0`; FOOT `FUN_004c1ab0`.
- Chunk I/O: `FUN_005e1d50`, `FUN_005e1d00`, `FUN_005e2300`, `FUN_005e20c0`, string `FUN_005e0c90`, read `FUN_005f52b0`, tell `FUN_005f5440`.
- Polygon serializer `FUN_0057cd60` (vtables 0x679bf4, 0x679c14, 0x679c34, 0x679c44, 0x679c58, 0x679c6c, 0x679c7c, 0x679c8c).
- Sprite base `FUN_005bc920` + `FUN_005b6790` (RHsprite.cpp, mode 0/1 = character with two pathfinder rects, 2 = element, 3 = object).
- Actors: OILE loader FUN_004c1d20 / read 0x470480 (+ FUN_00470a10 beggar lists, FUN_00470ca0 kind==4, FUN_00470ce0 kind==5);
  BORG FUN_004c1df0 / read 0x4a1e90; BOOM FUN_004c2150 / FUN_004bb820; TOTO FUN_004e35f0 / FUN_004a0f10 (initial action FUN_004a1450);
  SKRO FUN_004c20a0 / FUN_004ba030 (vtable 0x678898); TING FUN_004c1ee0 / FUN_004ad5f0 (vtable 0x678570).
- HIRN subs: NLIP FUN_004fb230 → FUN_0057f360 + point FUN_005225a0; BUSH FUN_004faf40 → FUN_005215f0; `POW ` FUN_004faaa0.
- profile.cpf: FUN_00564580 (ctor/load), sections FUN_00568e00, FUN_00569f40, FUN_00565490, FUN_0056a7d0, FUN_00566570, FUN_00564ea0;
  SBGeoBound FUN_00607c70 (4×f32+u8), SBGeoPoint FUN_005fc2a0 (2×f32).

## Index spaces and record counts
- Walk `area` index space (`level+0x4064`): STAT pushes each walk area followed by each of its holes (`0x4eb4d3`, `0x4eb743`); indexing that flat (area + holes) list matches 100% of on-walk-area actors in all 39 missions.
- `sight_area` (`level+0x4144`) indexes WOAW obstacles (`0x4ef5ee`).
- BORG `path2` is -1 on 2,152 of 2,463 soldiers (311 valid RAIL indices).
- SCOT `last` is 0 for every entry in 26/39 missions; it selects a fixed hero when non-zero (see `notes/animation.md`).
- CAVE: entry count = FARM entries with kind != 0 (39/39); `actorIdx` indexes `engine+0x48dc` (`0x4c2018`, `0x4d8460`), i.e. `GetActor(i)`.
  **House tenants [bin]**: `0x57e680` puts the character into the building (first door's inside point, area = building,
  `+0x12 = 0`) and the AI starts in (1, HOME-SWEET-HOME 0x11) (`0x4145ae`), a state in which no event but an alert does
  anything (`0x42c0d4`): he does not walk his route. 69 people in 8 missions (26 houses): H01 1, H04 3, H05 35, H07 7, H09 3,
  S04 1, S05 3, Str03 16. They stay until `UnlockAI` (H05's reinforcements) sends them on duty through the door. Engine:
  `WorldOp::Tenant`, `Scene::put_in_building`, `Ai::stay_home`. The seek points built for the doors of such houses
  (`0x414147`) are never stored, and the queue number `human+0x662` has no reader: no effect.
- TING's nested WOAW has no leading `areas[]` (unlike the `.rhp` WOAW).

## Settled fields

- Inventory/equipment is not stored per actor in the mission: soldiers load sword/ranged profile IDs from `profile.cpf` (`0x4a208d` → `0x47ab00`), and PCs load slots/starting ammo from `profile.cpf` (`0x565490`) via campaign `RHHumanStatus` (`0x4a0f2d` / `0x4a1053`) plus script commands **[bin]**.
- FOOT's trailing u32 is read and thrown away (`0x4c1b2b`); SPOK's last u32 is the default light (`game+0x42a4`) **[bin]**.
- BORG `+0xa20` is the company number (`0x430737`); `+0xa38` keeps a man from being counted as an archer (`0x449240`,
  `0x44a435`); BOOM's second u32 is never used **[bin]**.
- (Settled) A RAIL waypoint with `isScript` holds a script class name: 110 of 8,494 waypoints in 14 missions [data].
  The engine runs that class's `ReachPoint` (`ai::rail::Program::Script`, `ScriptRuntime`).
