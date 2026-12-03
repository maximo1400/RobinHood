# Unpaletted sprite-bank frames (palette = 0xFFFF)

Tool: `tools/rhsprites_raw.py` (`decode_raw(bank, frame_id) -> (w, h, rgba)`, `decode_any`, CLI `verify` / `png`).
Samples: `extracted/rawsprites/frame_*.png` (2603/2605 building overlays, 9517 church cutaway, 6200 prop, ...).

## Format — row-span ("one span per row") 16-bit
Each frame at `bks_offset` is `h` rows, each:

```
u16 x_start        // pixels [0, x_start) transparent
u16 x_end          // inclusive; 0xFFFF = empty row (no pixel data follows)
(x_end - x_start + 1) × u16 RGB565   // pixels [x_start, x_end]; (x_end, w) transparent
```
- **observed (bytes + code):** exactly one span per row, no RLE inside the span; data is raw RGB565.
- **observed (bytes):** empty rows are always encoded `00 00 FF FF` (x_start = 0). 11,947 empty rows total.
- **observed (bytes):** inside spans 0x07C0 (transparent key) occurs 5.07M times and 0x001F (shadow key) 0.96M times;
  0x07E0 never occurs (so no loader rewrite needed). 0x0000 (black, 1.06M) is a normal opaque color — **inferred**.
- **inferred:** these are large/high-colour sprites (map building "patch" overlays, interiors, props) that would not
  fit the 4-pixel-entry palette scheme. Frame-ID ranges (15 runs): 2603-2855, 3663-3894, 4127-4159, 4373-4457,
  4971-5067, 5553, 6025-6040, 6062-6077, 6125-7250, 9516-9616, 9983-17996, 18037-18051, 58692-58707,
  286263-286390, 387641.

## Verification (observed)
`python3 -I tools/rhsprites_raw.py verify`:
**10,134 / 10,134 frames consume exactly `byte_size` bytes**, 0 bad; 764,582 rows, 31,832,261 span pixels; every
`x_end < w`. Runs in ~1 s. Visual check of several PNGs: clean, correct colours, no shear.

## Game.exe functions (Ghidra, image base 0x400000)
| Address | Role | Status |
|---|---|---|
| `FUN_00504040` | Index loader (RHframeholder.cpp). Builds 20-byte runtime frame: `+0 u16 w, +2 u16 h, +4 u32 byte_size, +8 ptr decoded/cached data (0), +0xC ptr into bks (even-aligned), +0x10 u8 "from bank" flag (=1), +0x12 u16 palette slot` (0xFFFF passes through a slot map whose 0xFFFF key maps to 0xFFFF). | observed |
| `FUN_00504600` | Get frame data ptr; lazily loads it (`FUN_005058a0`) when +0x10 set and +8 null; counts hits/misses at +0xBC/+0xB8. | observed |
| `FUN_005058a0` | Allocates `byte_size` and copies raw bytes from the mapped bks (or reads from file if +0xE8 flag). | observed |
| `FUN_00504660/680/6a0/6c0` | Accessors: flag +0x10, palette +0x12, width +0, height +2. | observed |
| `FUN_00504cd0` | Unpack frame into a 16-bit surface: `palette != 0xFFFF` → `FUN_005050a0` (paletted path); else → raw span path below. Then optional tint (`FUN_005046e0`) and, if surface depth != 16, `FUN_00504bd0` (RGB565→RGB555 in place, skipping the shadow key). Callers `0x5b9e30`, `0x5bba00`. | observed |
| `FUN_005e3730` | Raw span decoder (flag +0x10 == 0): per row read x_start (fill that many with key 0x07C0 unless 0/0xFFFF), read x_end; 0xFFFF → fill whole row with key; else copy `x_end+1-x_start` pixels and fill `w-x_end-1` with key; advance dest by pitch. | observed |
| `FUN_005e3919` | Same, used when flag +0x10 != 0 (all bank frames): additionally replaces 0x001F with a runtime shadow color `FUN_004d2340(0xF)` (= `*(this+0x4aa6)`), bumping real pixels equal to that color by +1. | observed |
| `FUN_005046e0` | Tint: blend non-key pixels toward a colour by percent; mode 1 = 50% toward `FUN_005ef320(0,30,60)`, mode 2 = 60% toward white (selection/highlight?). | observed code, purpose inferred |
| `FUN_00504bd0` | RGB565→RGB555 conversion for 15-bit displays. | observed |

## Open questions
- What the runtime shadow colour (`+0x4aa6`, getter case 0xF of `FUN_004d2340`) is and how the surface blitter
  blends it (translucent black is still an inferred rendering). Same question as paletted frames.
- Decoder would misbehave on `x_start != 0` with `x_end == 0xFFFF` (fills x_start + w pixels); never occurs in data.
- Which callers (`0x5b9e30`, `0x5bba00`) pass tint modes 1/2 and why — unknown.
