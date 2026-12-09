# Rendering: FACE occlusion masks, shadows, night/fog tint

Status tags as elsewhere: **[obs]** = read in Game.exe code or verified on data, **[inf]** = inferred.
Engine code: `engine/src/occlusion.rs` (pure maths), `engine/src/formats/level.rs` (FACE/DARK parsing),
`engine/src/render.rs` (SDL drawing). Screenshot tool: `engine/src/bin/rhshots.rs`.

## Per-character draw pipeline (`FUN_005bba00`) [obs]

Callers fill a small draw struct (e.g. `FUN_00491570`, the character draw):

| off | field | value for characters |
|---|---|---|
| +0 | frame holder | `+0x54` |
| +4 | u8 | flash/blink state |
| +5 | u8 outline option | `FUN_00546050()+0x17` (options singleton, ctor `FUN_00545bd0` sets 0) |
| +8 | u32 flags | 4 (bit 2: build the selection span list `FUN_005bb640`) |
| +0xc | mask mode | 0; 2 when `*(sprite+0x8c) == 9` |
| +0x10 | u8 apply masks | 1 for characters, 0 for map elements (`FUN_004a9990`) |
| +0x12 | u16 outline colour | `actor+0x94` |
| +0x18 | tint mode | `FUN_004c7d50()`; forced to 0 when `FUN_004e9570(pos, layer)` (feet in a DARK zone) |

Then:
1. unpack the frame to a 16-bit buffer (`FUN_00504cd0`), raw frames with tint (`FUN_005046e0`); paletted
   frames use a pre-tinted palette set (`+0x1c` normal, `+0x2c` tint 1, `+0x3c` tint 2, built by
   `FUN_00506930` → `FUN_00504830`, same arithmetic);
2. if `+0x10`: collect masks (mode 0: `FUN_004ede00`; modes 1/2: `FUN_004ee120`) and apply each one
   (`FUN_005bbf20`, or `FUN_005bc3c0` when the outline option `+5` is set);
3. blit (`FUN_005ec5f0` when `sprite+0x8e == 1`, which the base sprite ctor `FUN_00462010` sets).

## FACE masks (RHmask.cpp) [obs]

Loader `FUN_004fbc30`: `u16 n` × { `u16 layer`, object `FUN_00523b20` (0x90 bytes) read by `FUN_00523df0` }.

```
u8  flags                     // +4. bit0: front polyline, bit1: back polyline, bit4: obstacle list
[flags&1] poly front          // read_poly: u8, u16 n, n×(s16 x, s16 y), u8   → +0x28 (vector at +0x2c)
[flags&2] poly back           //                                               → +0x4c (vector at +0x50)
s16 x, y                      // bound min (+0x8)
s16 w, h                      // size; bound max = (x+w, y+h)
u16 len; u8 data[len]         // +0x20 / +0x24
[flags&0x10] u16 m; u16 obstacle[m]   // WOAW sight-obstacle indices → pointer vector +0x74
                                      // (m == 0 is an error: "VERBOTEN: Obstacle mask with no obstacle")
```
`+0` u8 "enabled" = 1 (ctor). `+0x1c` = max y of the polylines (not used for drawing here).
Registration `FUN_004eda80(mask, layer, 1)`: added to the layer's list (`level+0x3ea4`, 0xc0 per layer) and
to a 64-px grid (`+0x3f80`, 0xa0 per cell, `+0x3e98/+0x3e9a` = grid w/h). Masks with flag bit 1 are also
registered on the special layer index `level+0x3e9c`.

### Mask data encoding [obs, verified on all 3027 masks of the 9 levels]
`h` rows, each `u8 len` + `len` bytes of tokens. Token header `t`: `n = t & 0x7f` bytes of bitmap;
`t & 0x80 == 0` → `n` literal bytes follow; else one byte follows, repeated `n` times. Each bitmap byte is
8 pixels, bit 7 = leftmost. Every row decodes to exactly `ceil(w/8)` bytes; the whole blob is consumed.
Accessor `FUN_00524800(i)` = `data[i]`. Test: `level::tests::face_masks_decode_exactly`.

### Which masks hide a character (draw mode 0, `FUN_004ede00`) [obs]
Collect masks from the grid cells covering the sprite rectangle with `(flags & 1) == 1` and enabled
(`FUN_004edcf0(.., 1)`), on the character's layer (`sprite+0xde`). Keep a mask when its bound intersects the
sprite bound (`FUN_00608f10`) **and** `FUN_005243a0(sprite+0x24)` is true:

- `front` is sorted by x. False if `px < front[0].x` or `px > front[last].x`.
- find the first `i ≥ 1` with `front[i].x ≥ px`; `lineY` = linear interpolation between `front[i-1]` and
  `front[i]` (`FUN_00610520`; a flat segment returns its start y);
- behind ⇔ `lineY > py` (strict).

The point at `sprite+0x24` is taken to be the character's feet **[inf]** (the 3D variant uses `+0x10`).

Modes 1/2 (`FUN_004ee120`, used when `*(sprite+0x8c) == 9`, a special actor state **[unk]**) use the masks
with flag bit 1 registered on layer `+0x3e9c`, the `back` polyline (`FUN_00524530`), and additionally the
mask's sight obstacles with a height test (`FUN_005246c0`, mode 2 = strict, mode 1 = +0.1 tolerance). Not
implemented in the engine (no actor states yet).

### Applying a mask (`FUN_005bbf20`) [obs]
Offset = mask (x, y) − frame top-left; the overlap with the frame is clipped. For each covered pixel whose
mask bit is 1, the sprite pixel is replaced with the transparent key (0x07C0 on 16-bit, 0x03E0 on 15-bit).
So the wall is not redrawn: the hidden part of the character is simply not drawn.

Outline variant (`FUN_005bc3c0`, option `+5`): for a covered pixel `x`, with `a = buf[x]`, `b = buf[x+1]`
(the shadow colour counts as transparent), if `x` is not the last covered column and `a != b` and one of
them is transparent, write the outline colour, else transparent. Only horizontal edges are outlined.
Outline colours (`+0x94`): soldiers red RGB(255,0,0), or purple (0x73,0x28,0xcb) when
`(*(a1c)+0x5c) & 8` (`FUN_004a5c30`); script overrides (`FUN_005788a0`): green (0xa5,0xff,0x52),
red, blue (0,0xbe,0xff). Constructors [bin]: civilians blue (0,0xbe,0xff) (`FUN_0046ffe0` `0x4700f7`), VIP
civilians purple (OILE read `0x470574` when `FUN_00470ce0`), PCs green (0xa5,0xff,0x52) (`FUN_0048f280`
`0x48f62a`, from the PC factory `0x4a109f`); soldiers also set `+0x9a` yellow and `+0x9c` (0,0x78,0xff)
**[unk: use]**. Engine `render::sprite_infos` (allied soldiers green **[inf]**). The engine exposes the
option as `SceneRenderer::outlines` (default off, like the game's default).

## Shadows [obs]

- Bank frames: the 0x001F key is replaced by the level's *shadow colour* `+0x4aa6` (`FUN_005e3919`; real
  pixels equal to that colour are bumped by +1). Palettes: `FUN_00504b80`.
- `+0x4aa6` is set in `FUN_004c0510` after FOOT: fog (mode 2) RGB(0x55,0x4d,0x5a), night (mode 4) black,
  otherwise RGB(0x2d,0x2d,0x23). (notes/levels.md called this the "ambient colour".)
- Translucent blit `FUN_005ec5f0(src, srect, dst, dpt, key = shadow colour, pct, flags)`: alpha
  `a = (100 − pct) * 256 / 100`; inner loops `FUN_00622028` / `FUN_00622550` (MMX, flags&1 = also skip
  0x07C0): `src == shadow colour` → each RGB565 channel of the destination becomes `c * a >> 8`
  (`pmulhw` with `a << 6` on channels pre-shifted by 10; verified bit by bit); other pixels are copied.
- `pct = *(DAT_006c0b1c + 0x48)` = **40** (`FUN_00503ba0`; no other writer found) → `a = 153`, i.e. the
  ground under a shadow keeps 153/256 ≈ 60 % of its brightness. The shadow colour itself is never mixed in.
- Characters always use this blit (`+0x8e == 1`). Map elements (`FUN_004a9990`) use it only when their
  FLIM flag byte 0 (`+0xa8`, read in `0x4a9ec0`) is 1; otherwise a plain colour-keyed blit
  (`FUN_005e6440`, DDBLT_KEYSRC) draws the shadow key opaque in the shadow colour. In the shipped data the
  flag-0 elements are effects (butterflies, candles, torches, fires, smoke, chickens) and their frames have
  no shadow pixels, so this has no visible effect.
- `FUN_005eaa40(..., 0x32, 1)` (used when `DAT_006c0714` is set) draws the whole sprite at 50 % **[unk: when]**.

Engine: two passes per frame (colour texture with `Blend`, shadow texture with `Mod` holding 152/255 grey
on shadow pixels, white elsewhere). Pixels are disjoint, so this equals the single original blit up to the
8-bit vs 5/6-bit rounding.

## Night / fog tint [obs]

`FUN_004c7d50`: `+0x4ad0` (mission lighting mode) `== 2` (fog) → tint 2, `== 4` (night) → tint 1, else 0
(also 0 when `DAT_006c069b == 1`). Applied to characters only (map elements and patches come pre-lit from
`Animations/{Day,Fog,Night}`).

`FUN_005046e0(buf, n, keep%, colour)`, per pixel except 0x07C0 and the shadow colour (exact 16-bit math):
```
q = 100 - keep
g = (((c>>5 & 0x3e)*keep)/100 + ((col>>5 & 0x3e)*q)/100) * 0x20 & 0x7c0   // green loses its LSB
r = (((c>>11)*keep)/100 + ((col>>11)*q)/100) * 0x800
b = (((c & 0x1f)*keep)/100 + ((col & 0x1f)*q)/100) & 0x1f
```
- tint 1 (night): keep 50 %, colour `FUN_005ef320(0, 30, 60)` = 0x00E7 (dark blue);
- tint 2 (fog): keep 60 %, colour 0xFFFF (white).

**DARK zones** (`FUN_004ebab0`): `u16 n` × {`u16 layer`, poly, `u32 modeMask`}; object type `0x4000`,
only registered when `modeMask & mode`. `FUN_004e9570(pos, layer)` returns true when the point is inside
one; then the character's tint is cancelled. Despite the tag name these are *lit* areas (torches, fires,
lit doorways): almost all have modes = 4 (night) **[inf: purpose]**.

## Engine implementation

- `level.rs`: `FaceMask` (+ `row_bits`, `is_behind`), `DarkZone`, `polyline_above`, `point_in_poly`.
- `occlusion.rs`: `tint_pixel`, `tint_for_mode`, `shadow_color`, `darken`, `DecodedMask`, `masks_hiding`,
  `in_lit_zone`, `apply_mask` (+ outline), with unit tests for each formula.
- `render.rs`: per-sprite style (element soft/hard shadow, character, target), layer recovered by matching
  SCOT/actor positions; masks/tint evaluated per tick at the walker's current feet; masked frames cached
  by position. `SceneRenderer::{outlines, occlusion, lighting, transparent_shadows}` and
  `DrawOptions::{overlay, labels, transparent_shadows, alpha_fov}` toggles (all 3 Options graphics
  checkboxes — `transparent_shadows`, `alpha_fov`, and `display_outlines` — are wired live at startup,
  mission load, and `Command::ApplySettings`; disabling `transparent_shadows` draws soft shadows opaque
  in the level's shadow colour `+0x4aa6`, and disabling `alpha_fov` renders enemy FOV cones in
  `ai/overlay.rs` as non-blended wireframes with mid-range arc and center sight line). The debug overlay
  (F1) also draws mask rectangles (dark purple), front polylines (light purple) and active DARK zones (yellow).
- **Seam-free tiled backdrops & filtering (`render.rs`)**:
  - Backdrop 1024×1024 tiles are uploaded with a 1-pixel neighboring/clamped border (`(w+2)×(h+2)` in
    `Nearest`/`Linear`, or `(2w+4)×(2h+4)` with a 2-texel border in `Sharp2x`) and blitted with exact
    shared rounded corner coordinates (`p0 = cam.to_screen(r.x, r.y)`, `p1 = cam.to_screen(r.x + r.w, r.y + r.h)`)
    and `src = Some(tile.src)`, eliminating 1px black horizontal/vertical seams and bilinear edge bleed at
    fractional camera positions/zooms.
  - `UpscaleMode::{Nearest, Linear, Sharp2x}` (default `Linear`, live-switchable via
    `SceneRenderer::set_upscale_mode` / `SceneRenderer::upscale_mode`): `Linear` enables GPU bilinear
    filtering plus transparent-pixel RGB color bleed on sprites (`a == 0` copies nearest opaque neighbor RGB
    to prevent dark silhouette halos); `Sharp2x` applies CPU 2× EPX / Scale2x edge-preserving upscaling on
    backdrop tiles and sprite frames before `ScaleMode::Linear`.
  - `Camera::clamp` adds comfortable overscroll padding (`pad = min(view * 0.35, map * 0.45)`) when the
    viewport is smaller than the map (centering cleanly when larger) so map corners and edges can be scrolled
    toward the center of the view.
  - `draw_accessible_overlay(canvas, scene, cam, selected)` draws walkable `STAT` areas tinted by live
    BFS reachability for the lead selected hero (respecting `Caps` and `link.enabled`, cyan/emerald reachable
    vs muted amber unreachable, red hole outlines), the corner pathing graph (`waypoints`/`adj`), and
    color-coded transitions (`nav.links`: green open doors, red locked doors, cyan lifts/ladders, gold jumps).
- `bin/rhshots.rs`: before/after/outline screenshots (`rhshots OUT MISSION[@X,Y]...`).

Screenshots (`extracted/round3/`, `*_before` = round-2 rendering, `*_after`, `*_outline`):
day `H12_Not_MP_1326_389_*` (guards behind the gatehouse wall / under the arch),
night `H05_Lin_EC_1951_781_*` (guard behind the turret spire; night tint, lit guards near the lanterns),
fog `Str03_Yor_MK_*` (guards behind a roof ridge; fog tint). Others: `H09_Not_VL` (fog), `H02_Not_EC`,
`H10_Yor_VL`, `S04_Der_EC` (night), `H12_Not_MP` (day, rider behind a bush).

## Far zoom and readability from afar [eng]

Engine extra (round 42), not original parity: the player can play from higher up.

- **Zoom range** (`main.rs`): `MIN_ZOOM = 0.3` (round 44; 0.4 before) .. `MAX_ZOOM = 2.0`, missions
  start at `DEFAULT_ZOOM = 0.6` (`--zoom` overrides). `zoom_range` never lets the view zoom out
  further than the zoom at which the whole level fills `LEVEL_FIT_SHARE = 0.8` of the window on its
  tighter axis (a ~10 % border all round; capped at 1, so tiny levels never force a zoom-in). R44
  playtest "I'd like to zoom out a little more": the R42–R43 floor stopped exactly at the fit (H01
  at 1080p ≈0.86, now ≈0.69). While zooming out, each axis on which the level has become smaller
  than the window eases to the centred position with the zoom (`recentre_small_level`, finished on
  the last zoom step), since the wheel zooms about the cursor; panning afterwards still has the
  overscroll padding below. Test `zooming_out_centres_a_level_smaller_than_the_window`. Centring
  the camera on a point (`camera_on`: mission start, jump to hero) also centres any axis on which the
  level is smaller than the window (`Camera::centre_small_axes`) **[eng]**.
  `Camera::clamp` (round 43, after the R42 playtest "the map padding is gone"): the overscroll
  padding is `OVERSCROLL_SHARE = 0.35` of the window on each axis, in screen pixels, at every zoom
  (R42 had shrunk it to `0.35 · min(zoom, 1)`, which made edge play cramped — the map edge could
  not be pulled out from under the HUD bar). The allowed range `[-pad, map - view + pad]` is
  centred on the centred map, so an axis that exactly fits at the zoom floor (or a level a little
  smaller than the window) can still be nudged by the padding left over; only a level under
  `1 - 2·0.35 = 30 %` of the window is locked centred. Options "Zoom: classic"
  (`MenuSettings::wide_zoom = false`) restores the old 0.75 floor. The zoom (and camera) is saved
  with the mission as before (`cam_zoom`), clamped to the range on load.
- **Smooth zoom**: wheel / `+` `-` / HUD zoom towers / bound Zoom keys set a goal
  (`Session::zoom_by`, step ×1.12); `Session::step_zoom` eases toward it every frame
  (`1 - e^(-18·dt)`, ≈150 ms per notch) keeping the map point under the cursor (wheel) or the view
  centre fixed (`set_zoom`). `0` goes to the default zoom, pressed there to 1:1.
- **Filtering**: backdrop tiles and sprite frames are always `ScaleMode::Linear` (round 39 dropped
  the nearest / sharp2x choice), so zoom < 1 is bilinear-minified. SDL3's 2D renderer has no
  mipmaps; at 0.4 bilinear skips texels, which reads fine in stills but can shimmer slightly while
  scrolling **[open]**. FACE masks and outlines are baked into the frame textures, so they stay
  aligned at fractional zooms; tiles share rounded corners (no seams) — checked with `rhshots` at
  0.4 / 0.6 / 1 / 2.
- **Screen-space markers**: `Camera::marker_scale() = max(zoom, MARKER_MIN_SCALE = 0.8)` sizes the
  selection ellipses (doubled to a 2-px ring when zoomed out), KO / exhaustion stars (size and the
  10-px lift above the head) and QuickAction icons (size, the 50-px lift above the feet, the
  cross-layer shadow offset), so they never shrink below 80 % when zoomed out. (The engine has no
  on-map health bars or alert `!`/`?` icons; health is on the portraits.)
- **Occluded-enemy outline** (round 43, `SceneRenderer::occluded_outlines`, on with the "Display
  outlines" option, which defaults on): playtest "the enemy is basically invisible" behind a leafy
  tree. Not an engine bug: the animated tree canopies (bank frames 8793-8864, 8866-8929,
  8994-9057, e.g. 424×337 / 140×241 swaying leaves) are drawn with every other leaf pixel clear (a
  50 % checker) **[obs: data]**, y-sorted over characters behind them like any element, and FACE
  masks additionally clear the hidden part; Game.exe draws the same ghost (its only aid is the
  sparse horizontal-edge outline of FACE-hidden pixels, `FUN_005bc3c0`). Bilinear minification at
  far zoom blends the checker into the leaves, so the engine adds **[eng]**: an enemy soldier
  (`ActorKind::Soldier`, not ally, not blipped, not dead) whose body is ≥ `OCCLUDED_SHARE = 40 %`
  hidden — by his FACE masks or by opaque pixels of elements / patches / carts drawn after him; a
  sample counts as hidden when it or its right neighbour is covered, so a full canopy checker counts
  as 100 % (`hidden_share`) — gets a ring around his whole silhouette in his outline colour (red, or
  purple for armoured / VIP) with one dark edge pixel, drawn over everything. The ring is
  `ring_width(zoom) = clamp(round(1.6 / zoom), 1, 4)` sprite pixels (≈1.6–2 screen px from 0.4× to
  2×). Heroes keep only their original green FACE outline. Bodies and ring textures are cached
  per bank frame.
- **Hover ring**: below zoom 1, the character the cursor would act on gets a thin ring (red hostile,
  white otherwise), using the same pick as the click (`draw_hover_ring`).
- **Off-screen heroes**: selected heroes outside the view get a green arrow on the view edge (above
  the HUD tray) pointing at them (`draw_offscreen_hero_arrows`, `edge_arrow`).
- **Enemy vision**: holding Display field of vision (LAlt, keyset slot 25) already shows every cone
  while held; the HUD eye button toggles them.

## Knock-out stars ("titbits", `RHtitbit.cpp`) [obs unless tagged]

The tutorial (`H01`): "The size of the stars over the victim's head indicates how long it will be before
he comes to."

- Titbit manager: ctor `FUN_005c2240` (global `DAT_006c10e8`, sprite at `+4` built by `FUN_005b5890(0)`),
  list of 0x38-byte entries at `+0x24`; `FUN_005c2ec0(pos, ?, type, actor, …)` posts an entry; the draw
  loop `FUN_005c73e0` (called from the level draw `FUN_004d0a10`) renders each through `FUN_005c3fc0`
  (switch on the type). Serialized by `FUN_005c3a60` ("RHTitbits").
- The KO-meter setter `FUN_00471c00`, when the meter rises above 69 and the KO flag `+0x1ce` is set, calls
  `FUN_005c2ec0(.., 0, 1, actor, 0, 0, 0, -1)`: a **type-1** titbit attached to the actor.
- Type 1 in `FUN_005c3fc0`: drawn only for humans (`type & 7 == 4`) whose current action
  (`+0x134` → `+0x24`) is 0x30, 0x6c or 0x73 (`FUN_0047ac60`; 0x30 = 48 = lying on the back). Group =
  `min(meter / 50, 4) + 1`, frame = entry `+0x10`; centred (half the frame size, `0.5`) on the actor's
  head point from `FUN_00478e50` (for lying postures 3 / 0x11 / 0x12: a point of the current frame, z + 5)
  shifted 10 px up.
- The titbit sprite's 0x26 groups are filled by `FUN_005c2570` from `DEFAULT.RES` (`DAT_006c1840`):
  group 0 and 1 `PICC 0x0d`, 2 `0x0c`, 3 `0x0b`, 4 `0x0a`, 5 `0x09`, 6 `0x10`, … 0x1a..0x25 `0x11c..0x127`.
  `PICC 0x09..0x0d` are 10-frame rings of 30×27 stars, `0x0d` the smallest, `0x09` the largest [data].
- So meter < 50 → `0x0d` (tiny), 50..99 → `0x0c`, 100..149 → `0x0b`, 150..199 → `0x0a`, ≥ 200 → `0x09`.

- Head point `FUN_00478e50` [bin] (not a per-frame hotspot): for a non-rider it is `FUN_00478c20`, the
  3-D feet `sprite+0x10` `(x, y, z)` raised by posture `sprite+0x8c`: 1/4/5/6/9/0xb/0xe/0xf/0x15/0x17/0x18
  standing `z + 45` (`+60` when vfunc `+0xf4`, a rider), 8/10/0x14/0x16 crouched `z + 25`, 0x10 `z + 85`,
  0x13 `z + 45` shifted 40 along the facing; lying 3/0xc/0xd/0x11/0x12 `z + 5` (shifted along the facing
  table `0x6ae494`). `FUN_00478e50` overrides lying 3/0x11/0x12 with the **current `.rhs` group `point`**:
  `FUN_005bdd30(sprite+0x184)` = in-memory group `+8` (loader `FUN_005bfef0` stores the file `point` there
  as a float pair; `FUN_005bb180` zeroes it for built groups), added to the canvas origin `sprite+0x1c`,
  with `z + 5` added to both y and z, so on screen head = canvas origin + point [bin]. Data: only the lying
  anims 48 (0x30) and 0x6c carry a point; it lies on an ellipse 24 × 11 px around the anchor, opposite the
  facing (e.g. `Guard A00` 48: dir 0 → (0, +11), dir 4 → (−24, 0)); every other group's point equals the
  anchor (150,150) or is (0,0) [data]. Riders: feet − 10·facing, `z + 65`.
- Titbit placement (`FUN_005c3fc0` cases 1 and 2/0xd/0xe): sprite top-left `+0x1c` =
  `(head.x, head.y − head.z − 10) − 0.5 · frame size`, i.e. centred 10 px above the projected head [bin].
- Titbit frame timing [bin]: `FUN_005c2570` builds the groups with frame duration `2`
  (`FUN_005bb180(group, frames, n, 2, 0, ..)`); each draw calls `FUN_005b7f60` → `FUN_005b7820` mode 0
  (tick + 1; next frame when tick > duration), so a frame lasts **3 ticks**; the counters are kept in the
  entry (`+0x10` frame, `+0x12` tick); the KO entry starts on `rand() % frames`; pause (`+0x4d84`)
  freezes them. One draw per 40 ms tick **[inf]**.

Engine: `render::ko_star_picc`, `ko_star_targets` (NPCs and heroes in `KnockedOut`, not carried or
hidden), `draw_ko_stars` (called after the scene in `main.rs`, and in `rhui`). Titbits are centred
`TITBIT_ABOVE_HEAD` = 10 px above `Scene::head_point` (`Sprite::head_point_at`): lying (KO, dead, tied)
→ canvas origin + group point; the engine holds the fall anim 44 (its last frame is the 48 pose), whose
groups have no point, so the point of anim 48 (else 0x6c) with the same facing is used **[inf]**. Round 29 **[bin]**:
the type-1 titbit is drawn only while the current action is 0x30 / 0x6c / 0x73 (`FUN_0047ac60`) = KO_LIE 48 /
KO_LIE_SWORD 108 / KO_LIE_BOW 115, not during the fall (`render::ko_lying_pose`); no
authored point → feet − 5; crouched mover → feet − 25; else feet − 45 (exhaustion titbit) [bin]. Frame
step every 3 ticks [bin], phase offset by sprite index instead of `rand()` **[inf]**. Tied bodies keep
their stars **[inf]**. Test `render::tests::ko_stars_anchor_on_lying_head_point` (`RH_SHOT_DIR=dir` writes
`ko_stars_head.png`).

### Climbers and the ledge masks (playtest fix) [data + inf]
- Mask mode 2 (`FUN_004ee120`) is **not** the climbing state: posture 9 (`sprite+0x8c`) is set only by
  action 0x12c in the human dispatcher `FUN_00475bd0` (`0x477349`, jump-table index 260 of `0x47881c`,
  when `+0x148` is set) [bin]. Climbers use mode 0 like everybody else.
- Game.exe changes area/layer (element 0x127) only *after* the get-off / mount anims (22 / 24 / 36 / 37,
  pull-up 27) [bin: element order in `FUN_0046a000`, `FUN_00469770`, `FUN_0049dbc0`]. On lincoln the
  wall get-off 22 frames 4..8 are drawn at the doorway; tested from the doorway, the ledge masks of
  *both* layers (196 / 206 for wall link 40, 198 for link 42) cover 60–83 % of the frame (the hero
  vanished for ~10 ticks); tested from the hang point 60 px below, none do [data].
- Engine: during a key-frame `Play` (`from != to`) and the tick its last frame stays on screen, the masks
  are tested from its lower end, the hang point (`ClimbState::occlusion_feet`, used by
  `SceneRenderer::draw`) **[inf: Game.exe's `sprite+0x24` during these anims not traced]**. Test
  `climb::scene_tests::wall_get_off_is_not_hidden_by_the_ledge_masks`.

### Cutaway patches (playtest fix, H01 drawbridge tower) [bin + data]
Bug: on lincoln a hero entering the gate tower's room vanished, and the room was only visible
while he was away. The room interior is painted in the backdrop. The closed front wall is a
single-group `TUPO` patch (`Lincoln - Patch01`, anim flags `[1, 0, 0]`). The zone script
`ZP01TourPtLevis` calls `ActivatePatch(5)` when a PC enters. The engine had both patch rules
reversed:
- **Sprite** [bin]: the patch anim bytes `[a0, a1, a2]` are loaded into `+8/+9/+10` (`FUN_0054eea0`).
  - Inactive: the patch is drawn with group 148 (`0x94`) iff `a0`; otherwise the element's
    visibility flag `+0x12` is 0, and `FUN_004a9990` skips elements with `+0x12 == 0`.
  - `ActivatePatch` (`0x550150`): if `a1`, it shows and plays group 149 (`0x95`) and the patch goes
    active when that anim finishes. Otherwise it sets `+0x12 = 0` (hidden) and goes active at once
    (`FUN_00550070`).
  - Active: the patch is drawn with group 150 (`0x96`) iff `a2`, else it stays hidden.
  - Deactivation shows 148 again iff `a0`.
  - Data, all levels: `a[i] == 1` exactly when the `.rhs` object has group `148 + i`. Every
    single-group patch is `[1, 0, 0]`, i.e. it is the *closed* state, drawn while inactive and
    removed by activation.
- **FACE masks / WOAW obstacles** [bin]: `FUN_0054fe50(on)` sets the patch's first lists (`+0x20`
  cells, `+0x68` obstacles; the engine's `cells_on` / `obs_on`) to `!on`, and the second lists
  (`+0x44` / `+0x8c`, `cells_off` / `obs_off`) to `on`. The loader likewise sets the first lists
  to 1 and the second to 0. So the first lists are the inactive set.
  - Patch01: mask (2,23) is on while closed; (2,24)/(2,25) are on once open.
  - Patch08: sight obstacle 462 blocks while inactive; 463 blocks once active.
- Engine (`world/patches.rs`, `recompute_masks_and_obstacles` / `apply_sprite`):
  - Single-group patches are now shown while inactive and hidden while active, and the lists are
    swapped as above.
  - Multi-group patches (round 26): 149 plays once, then group 150 if `a2`; otherwise the element
    is hidden, but patches with `flags[1]` (`patch+7`) first paint 149's last frame into the
    backdrop (`FUN_0054fc40(1)`), so a lowered drawbridge stays. The engine keeps that frame and
    draws such "baked" patches before every sorted sprite (`PatchSystem::baked_sprites`), so
    characters always pass over them. The delayed `active` flag is not modelled **[eng]**. See
    notes/world-objects.md §4.
- Probe, lincoln, every walk area (hero frame at 12 px steps, enabled masks only):
  - Before the fix, area 19 (the tower room) was 100 % hidden, with the patch active as well as
    inactive. After it, the room is hidden ≥ 95 % while the patch is inactive (correct: closed
    tower) and on average 25 % (parapet) once the cutaway is open.
  - The round-23 ledge-mask test (`climb::scene_tests::wall_get_off_is_not_hidden_by_the_ledge_masks`)
    still passes.
- Test: `render::tests::h01_drawbridge_tower_cutaway_shows_the_hero`. `RH_SHOT_DIR=dir` writes
  `h01_tower_closed.png` / `h01_tower_cutaway.png`.

### Sherwood treehouse draw order (round 41 check)
- **[obs: engine]** The playtest said characters on and under the Sherwood treehouse platforms drew in the wrong
  order. Headless engine shots (scratch only, not in the repo) put heroes on the deck (area 3, layer 2), on the
  rope bridge (area 6, layer 4), on the trunk ladder (area 1) and on the ground below (area 2) at several feet-y
  offsets. Each time the y-sort of `Scene::placements` plus that layer's FACE masks gave the expected result:
  ground characters under the deck are hidden by the deck masks, and characters on the deck draw over the trunk
  and ground characters. No code change.
- **[bin]** In Game.exe, the comparator `0x4d1810` compares the float depth at `+0xf8`. The inlined `std::sort`
  `FUN_004d1f50` is called once at mission start (`0x4c37bd`) and sorts the FLIM elements. A PC draws through
  vtable `0x677dfc` slot `+0x24` (`FUN_00491570`). **[unk]** How Game.exe orders characters each frame (and so
  whether a character's layer counts before its y) was not decoded. If a real case turns up where a platform
  character draws wrongly, start from the callers of `FUN_00491570`.
- Walking between the platforms and the ground through treehouse doors is the nav building-door issue
  (review round 40 H1, owned by the R41-NAV work), not a draw-order bug.

## Open questions
- Mask flag bit 2 (0x04, present on most masks) — not read by any drawing code found; maybe used by the
  sector / sight code. Masks with only bit 2 (no front) are never used for characters.
- `sprite+0x8c == 9` state that switches to mask modes 1/2, and `level+0x3e9c`: posture 9 is set only by
  human action 0x12c with `+0x148` (`0x477349`); no issuer of that action was found (the many
  `push 0x12c` sites are KO = 300 via `vfunc +0xdc`) **[unk]**. Mask modes 1/2 stay unmodelled (WP-4).
- ~~Whether TUPO/POUF patches toggle mask `+0`~~: yes, see *Cutaway patches* (`FUN_0054fe50`).
- Is `sprite+0x24` exactly the feet for every actor (the frame offsets of some walking frames are large)?
- BOOM targets: which draw path (tint/mask) they use; the engine gives them a translucent shadow only.
- Hero / civilian outline colours; where the outline option is set in the UI.
- `DAT_006c069b` (disables tint) and `DAT_006c0714` (50 % alpha characters).

## Head point of riders (WP-4) [bin]
`FUN_00478c20`: standing postures (1, 4, 5, 6, 9, 0xb, 0xe, 0xf, 0x15, 0x17, 0x18) add `z + 60` when
`vfunc +0xf4` (rider) is true, else `z + 45`. Engine: `scene::HEAD_Z_RIDER`, `Scene::head_point` reads
`NpcCombat::rider`. Posture 0x10 (`z + 85`) and 0x13 (40 px ahead, `z + 45`) are not modelled.

## Options animation toggles (WP-4)
`Level.res TEXT [49]` "Effect animations" and `[50]` "Background animations" (`[46]` "Special effects" is
the section header) [obs]. `RHGraphicConfig` serializes 4 bytes in the order `+0, +1, +3, +2` then the
resolution string `+4` (`0x51ba00`); the menu keeps a copy at `+0xdbc..+0xdbf` (`0x52d0d0`) [bin]; which
byte is which toggle and what the renderer does with them is **[unk]**. Engine **[inf]**: FLIM elements
from `*fx.rhs` files (`Linfx`, `notfx`, `Cr01fx`, …) are effects, other FLIM elements background; with
the toggle off a map-clock loop (`anim_start == 0`) holds its first frame (`Scene::ambient_frozen`);
script-driven animations, patches and characters always play. Persisted in `settings.toml` v5.

## HD backgrounds (optional AI-upscaled backdrops) [eng]
Not in Game.exe. Options → *HD backgrounds* (`MenuSettings::hd_backgrounds`, `settings.toml` v7, default
off) draws the level backdrop from a 2× upscaled pack that the player builds locally with `rhhdpack`
(README). Characters, map elements, patches and animations stay original.

**What is "the background"** [data + code]. A level backdrop is one opaque RGB565 image per lighting mode,
`Levels/<ModeDir>/<level>.map` (`formats/backdrop.rs`: `u16 w, u16 h, u32 codec (2 = bzip2, 1 = zlib),
u32 size`, then the stream; `GameData::backdrop_path` falls back to `Day/`, then `Levels/`). Night, fog
and `Custom1` are separate pre-lit files, not a tint: the night/fog tint applies to character sprites only
(`occlusion::tint_pixel`). There is no alpha and no separate top layer: what hides characters behind
scenery are the FACE masks, 1-bit bitmaps in backdrop coordinates that *cut the character sprite*
(`apply_mask`) so the backdrop shows through. So only the `.map` needs upscaling, and masks stay exact
(they never get resampled). 20 `.map` files, 1408×960 to 3136×2318, 110.7 Mpx in all.

**Pack** (`hdpack.rs`): `<root>/<ModeDir>/<stem>/` (root `$RH_HD_DIR`, else `<data_dir>/hd`), with
`manifest.txt` (version, source `Day/Lincoln.map`, its CRC-32 + size, size, scale 2, tile 1024, border 2,
model) and `tile_CC_RR.png` (8-bit RGB). The tiles are the renderer's 1024-px grid, each `2w+4 × 2h+4`:
the tile ×2 plus 2 texels (1 source px) of real neighbours per side, for seam-free bilinear filtering. A
manifest whose CRC/size/layout/version differs is stale: the engine ignores it, `rhhdpack` rebuilds it.

**Build** (`bin/rhhdpack.rs`): per tile, crop with a 32-px margin of real neighbours (edge-replicated at
the map border), run Real-ESRGAN ncnn-vulkan `realesrgan-x4plus` (×4; its `-s 2` with this model writes
the top-left quarter of the ×4 result, so it is not used), box-filter ×4 → ×2, colour-fix, cut. One
upscaler run per backdrop on a work folder; finished tiles are skipped (resumable), interrupted model
outputs are reused. Upscaler from `--upscaler` / `$RH_UPSCALER` / `PATH`, models from `--models` /
`$RH_UPSCALER_MODELS` / `<exe dir>/models`, with a download hint when missing.
- *Colour fix*: x4plus darkens and re-contrasts (H01 view: mean RGB 88/71/43 → 79/65/38, about −10 %).
  `color_fix` adds `upsample(blur(orig) − blur(down(hd)))` (box blur r 4, twice, bilinear up): the
  model's detail stays, the original's local colour comes back (original vs HD after the fix: H01
  88.4/71.0/42.5 vs 88.7/71.2/42.8; Sherwood 104.6/74.7/27.2 vs 104.9/74.9/27.4; night Sherwood
  43.4/31.5/14.4 vs 43.5/31.6/14.6). Pack version 2.
- *Seams*: the 2 border columns of a tile against the first 2 of its neighbour differ by 0.5 % mean
  (≈1.3/255), against 4.3 % between ordinary adjacent columns: invisible at zoom 2.
- *Alignment*: `hdpack::tests::built_packs_line_up_with_the_backdrop_and_its_masks` (runs when a pack
  exists) box-filters each tile back to 1× and compares with the original: no ±1-px shift beats (0, 0),
  and the error on FACE-mask edge pixels is only 5–13 % above the error elsewhere (Lincoln 10.4 → 11.7,
  Sherwood 8.7 → 9.1 per 255, after the colour fix), i.e. no halo or drift where masks cut characters.
- Timings (Intel Iris Xe, Vulkan): Lincoln Day 2944×2176, 9 tiles: 527–557 s, 47.6 MB; Sherwood Day
  1920×1088, 4 tiles: 176–211 s, 14.7 MB; Night sherwood: 186 s, 11 MB. ≈11 kpx/s and ≈7.25 bytes/px:
  all 20 backdrops ≈ 2.7 h and ≈ 770 MB. Decoding a 2052² tile takes ≈60 ms (9 tiles in 0.28 s on 2
  threads).

**Engine** (`render/hd.rs`, `SceneRenderer::set_hd_backgrounds`): the pack opens per scene (CRC of the
`.map`); tiles are requested when within half a tile of the view, decoded on 2 worker threads, uploaded
(XRGB8888, ≤ 2 per frame) and drawn into the *same* screen rectangle as the original tile with
`src` = the texel rectangle inside the border, so world coordinates, picking and collision are untouched.
Only at `cam.zoom > 1` (at ≤ 1 the original is as sharp and minifying the pack would alias; the test
`render::hd::tests::hd_pack_replaces_the_backdrop_only_when_zoomed_in` checks pixel identity at 1 and
0.75, and texel alignment across the x = 1024 seam at 2). Tiles not loaded yet, missing, or over
`SDL_PROP_RENDERER_MAX_TEXTURE_SIZE_NUMBER` draw the original. Memory: 4 bytes per texel, only tiles that
came near the view (full Lincoln 98 MB, Nottingham ≈ 130 MB; one 2052² tile 16.8 MB); turning the option
off frees them. `rhshots ... --hd ROOT` writes `<mission>_hd.png` next to the other shots.

**Open**: animated map elements and patches drawn over the backdrop stay 1× and can look softer than the
HD scenery around them; x4plus renders foliage slightly "painterly"; no mipmaps, so the pack is not used
below zoom 1.
