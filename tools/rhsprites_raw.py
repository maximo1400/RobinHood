#!/usr/bin/env python3
"""Decoder for the unpaletted (palette == 0xFFFF) frames of the Robin Hood sprite bank.

Format (observed in Game.exe FUN_005e3730 / FUN_005e3919, verified on all 10,134 frames):

    for each of h rows:
        u16 x_start                 # pixels [0, x_start) are transparent
        u16 x_end                   # inclusive; 0xFFFF = whole row transparent (no pixel data)
        (x_end - x_start + 1) x u16 RGB565 pixels for [x_start, x_end]
                                    # pixels (x_end, w) are transparent
    byte_size == sum over rows of 4 + 2 * span_len   (exact for every frame)

Inside a span, 0x07C0 is still the transparent key and 0x001F the shadow key (the engine's
FUN_005e3919 swaps 0x001F for a runtime shadow color). Rendering of those keys matches
rhsprites.SpriteBank.decode.

Usage:
    rhsprites_raw.py verify                 # check every unpaletted frame consumes exactly byte_size
    rhsprites_raw.py png FRAME_ID... -o DIR  # export PNGs
"""
import argparse
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rhsprites import SHADOW, SHADOW_RGBA, TRANSPARENT, SpriteBank, write_png_rgba  # noqa: E402

EMPTY_ROW = 0xFFFF


def _rgba(c: int) -> bytes:
    r, g, b = (c >> 11) & 31, (c >> 5) & 63, c & 31
    return bytes(((r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2), 255))


_LUT = None


def _lut():
    global _LUT
    if _LUT is None:
        lut = [_rgba(c) for c in range(65536)]
        for c in TRANSPARENT:
            lut[c] = b"\0\0\0\0"
        lut[SHADOW] = SHADOW_RGBA
        _LUT = lut
    return _LUT


def parse_rows(bank: SpriteBank, frame_id: int):
    """Yield (y, x_start, pixel_tuple) per row; raises ValueError on a malformed frame.
    Returns via StopIteration; use consumed_bytes() for size checks."""
    w, h, off, size, pal = bank.frames[frame_id]
    if pal != 0xFFFF:
        raise ValueError(f"frame {frame_id} is paletted")
    p, end = off, off + size
    for y in range(h):
        if p + 4 > end:
            raise ValueError(f"frame {frame_id}: row {y} header past byte_size")
        x0, x1 = struct.unpack_from("<HH", bank.bks, p)
        p += 4
        if x1 == EMPTY_ROW:
            yield y, 0, ()
            continue
        n = x1 - x0 + 1
        if n <= 0 or x1 >= w:
            raise ValueError(f"frame {frame_id}: row {y} bad span {x0}..{x1} (w={w})")
        if p + 2 * n > end:
            raise ValueError(f"frame {frame_id}: row {y} pixels past byte_size")
        yield y, x0, struct.unpack_from(f"<{n}H", bank.bks, p)
        p += 2 * n
    if p != end:
        raise ValueError(f"frame {frame_id}: consumed {p - off} of {size} bytes")


def decode_raw(bank: SpriteBank, frame_id: int):
    """Return (w, h, rgba bytes) for an unpaletted frame."""
    w, h = bank.frames[frame_id][:2]
    lut = _lut()
    out = bytearray(w * h * 4)
    for y, x0, px in parse_rows(bank, frame_id):
        if px:
            q = (y * w + x0) * 4
            out[q : q + 4 * len(px)] = b"".join(lut[c] for c in px)
    return w, h, bytes(out)


def decode_any(bank: SpriteBank, frame_id: int):
    """Paletted or unpaletted frame -> (w, h, rgba)."""
    return bank.decode(frame_id) or decode_raw(bank, frame_id)


def verify(bank: SpriteBank):
    ids = [i for i, f in enumerate(bank.frames) if f[4] == 0xFFFF]
    bad, rows, empty, pixels = [], 0, 0, 0
    for i in ids:
        try:
            for _y, _x0, px in parse_rows(bank, i):
                rows += 1
                empty += not px
                pixels += len(px)
        except ValueError as e:
            bad.append(str(e))
    print(f"unpaletted frames: {len(ids)}  exact: {len(ids) - len(bad)}  bad: {len(bad)}")
    print(f"rows: {rows}  empty rows: {empty}  span pixels: {pixels}")
    for b in bad[:20]:
        print("  ", b)
    return not bad


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("verify")
    p = sub.add_parser("png")
    p.add_argument("frames", nargs="+", type=lambda s: int(s, 0))
    p.add_argument("-o", "--out", type=Path, default=Path("."))
    a = ap.parse_args()
    bank = SpriteBank()
    if a.cmd == "verify":
        sys.exit(0 if verify(bank) else 1)
    a.out.mkdir(parents=True, exist_ok=True)
    for fid in a.frames:
        w, h, rgba = decode_any(bank, fid)
        path = a.out / f"frame_{fid:06d}.png"
        write_png_rgba(path, w, h, rgba)
        print(f"frame {fid}: {w}x{h} -> {path}")


if __name__ == "__main__":
    main()
