#!/usr/bin/env python3
"""Independent verification of .map, .min, .pak image files against NOTES.md spec."""
import bz2
import os
import struct
import zlib
from pathlib import Path

GAME = (Path(__file__).resolve().parents[2] / "game")
EXTS = {".map", ".min", ".pak"}


def check_file(path: Path):
    data = path.read_bytes()
    off = 0
    imgs = []
    errors = []
    while off < len(data):
        if off + 12 > len(data):
            errors.append(f"truncated header at {off:#x}, {len(data) - off} trailing bytes")
            break
        w, h, kind, csize = struct.unpack_from("<HHII", data, off)
        if off + 12 + csize > len(data):
            errors.append(
                f"img {len(imgs)} at {off:#x}: csize={csize} exceeds file size {len(data)} (rem={len(data) - off - 12})"
            )
            break
        payload = data[off + 12 : off + 12 + csize]
        raw = None
        if kind == 2:
            # Check spec: bzip2 stream of w*h RGB565
            if payload[:3] != b"BZh":
                errors.append(f"img {len(imgs)} at {off:#x}: kind=2 but magic={payload[:4]!r} (not BZh)")
            try:
                decomp = bz2.BZ2Decompressor()
                raw = decomp.decompress(payload)
                if not decomp.eof:
                    errors.append(f"img {len(imgs)} at {off:#x}: bzip2 stream incomplete (eof=False)")
                if decomp.unused_data:
                    errors.append(f"img {len(imgs)} at {off:#x}: {len(decomp.unused_data)} unused bytes after bzip2")
            except Exception as e:
                errors.append(f"img {len(imgs)} at {off:#x}: bzip2 error {e}")
        elif kind == 0:
            raw = payload
        elif kind == 1:
            try:
                raw = zlib.decompress(payload)
            except Exception as e:
                errors.append(f"img {len(imgs)} at {off:#x}: zlib error {e}")
        else:
            errors.append(f"img {len(imgs)} at {off:#x}: unexpected kind={kind}")
        if raw is not None:
            expected = w * h * 2
            if len(raw) != expected:
                errors.append(
                    f"img {len(imgs)} at {off:#x}: {w}x{h} expected {expected} bytes, got {len(raw)}"
                )
        imgs.append((w, h, kind, csize, len(raw) if raw is not None else None))
        off += 12 + csize
    return imgs, errors


def main():
    files = []
    for sub in ("DATA", "2047"):
        for r, _, fs in os.walk(GAME / sub):
            for f in sorted(fs):
                p = Path(r) / f
                if p.suffix.lower() in EXTS:
                    files.append(p)
    files.sort()

    by_ext = {}
    bad_files = []
    total_imgs = 0
    kinds_seen = set()
    for p in files:
        ext = p.suffix.lower()
        by_ext[ext] = by_ext.get(ext, 0) + 1
        imgs, errs = check_file(p)
        total_imgs += len(imgs)
        for w, h, k, cs, rlen in imgs:
            kinds_seen.add(k)
        if errs:
            bad_files.append((p, imgs, errs))
        print(f"{p.relative_to(GAME)}: {len(imgs)} img(s) " +
              ", ".join(f"{w}x{h} type={k} csize={cs}" for w, h, k, cs, _ in imgs) +
              (f"  ERRORS: {errs}" if errs else ""))

    print("\n--- SUMMARY ---")
    print("File counts by ext:", by_ext, "total:", len(files))
    print("Total images:", total_imgs, "types seen:", sorted(kinds_seen))
    print("Files with errors:", len(bad_files))
    for p, imgs, errs in bad_files:
        print("  FAIL:", p.relative_to(GAME), errs)


if __name__ == "__main__":
    main()
