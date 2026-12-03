#!/usr/bin/env python3
"""Decode Robin Hood: The Legend of Sherwood bzip2 16-bit images (.map, .min, .pak) to PNG.

Observed layout (little-endian), repeated for each image in the file:
    u16 width, u16 height, u32 codec (2 = bzip2, 1 = zlib), u32 compressed_size, compressed stream
Pixels: width*height u16 values, assumed RGB565.

Usage: rhimg.py INPUT [OUTPUT_PREFIX]
"""
import bz2
import struct
import sys
import zlib
from pathlib import Path


def read_images(data: bytes):
    off = 0
    while off + 12 <= len(data):
        w, h, codec, csize = struct.unpack_from("<HHII", data, off)
        body = data[off + 12 : off + 12 + csize]
        if codec == 2:  # bzip2
            raw = bz2.decompress(body)
        elif codec == 1:  # zlib (e.g. Levels/{Day,Fog}/sherwood.min)
            raw = zlib.decompress(body)
        else:
            raise ValueError(f"unknown codec {codec} at offset {off:#x}")
        yield w, h, codec, raw
        off += 12 + csize
    if off != len(data):
        print(f"warning: {len(data) - off} trailing bytes", file=sys.stderr)


def rgb565_to_rgb888(raw: bytes, w: int, h: int) -> bytes:
    px = struct.unpack(f"<{w * h}H", raw[: w * h * 2])
    out = bytearray(w * h * 3)
    for i, p in enumerate(px):
        r, g, b = (p >> 11) & 0x1F, (p >> 5) & 0x3F, p & 0x1F
        out[i * 3] = (r << 3) | (r >> 2)
        out[i * 3 + 1] = (g << 2) | (g >> 4)
        out[i * 3 + 2] = (b << 3) | (b >> 2)
    return bytes(out)


def write_png(path: Path, w: int, h: int, rgb: bytes):
    def chunk(tag, body):
        return struct.pack(">I", len(body)) + tag + body + struct.pack(">I", zlib.crc32(tag + body))

    stride = w * 3
    rows = b"".join(b"\x00" + rgb[y * stride : (y + 1) * stride] for y in range(h))
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b"")
    path.write_bytes(png)


def main():
    src = Path(sys.argv[1])
    prefix = Path(sys.argv[2]) if len(sys.argv) > 2 else src.with_suffix("")
    for i, (w, h, codec, raw) in enumerate(read_images(src.read_bytes())):
        if len(raw) != w * h * 2:
            print(f"image {i}: {w}x{h} codec {codec}, {len(raw)} bytes: unexpected size, skipped")
            continue
        out = prefix.with_name(f"{prefix.name}_{i}.png")
        write_png(out, w, h, rgb565_to_rgb888(raw, w, h))
        print(f"image {i}: {w}x{h} -> {out}")


if __name__ == "__main__":
    main()
