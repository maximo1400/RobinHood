#!/usr/bin/env python3
"""Upscale a cutscene on a Google Colab GPU and store it as an HD pack. See upscale.py for sign-in and costs.

    tools/colab/video.py game/2047/data/Cinematics/Intro.vid WORK_DIR [--pack ~/.local/share/robinhood-rs/hd]

The movie goes up once and 2x frames come back as JPEGs in WORK_DIR; finished parts are skipped, so an interrupted
run continues. The pack is PACK/Cinematics/NAME.rhm; sound still comes from the original file.
"""
import argparse
import signal
import struct
import sys
import time
from pathlib import Path

from upscale import SESSION, balance, colab, new_session, retry, unpack

PART = 250


def pack(movie, frames, size, path):
    """"RHMOVI01", source length, frames, width, height, frames + 1 offsets (all u32 LE), then the JPEGs."""
    path.parent.mkdir(parents=True, exist_ok=True)
    sizes = [f.stat().st_size for f in frames]
    at = 8 + 4 * (4 + len(frames) + 1)
    offsets = [at]
    for s in sizes:
        offsets.append(offsets[-1] + s)
    tmp = path.with_suffix(".part")
    with open(tmp, "wb") as out:
        out.write(b"RHMOVI01" + struct.pack("<4I", movie.stat().st_size, len(frames), *size))
        out.write(struct.pack(f"<{len(offsets)}I", *offsets))
        for f in frames:
            out.write(f.read_bytes())
    tmp.replace(path)
    print(f"{path}: {len(frames)} frames, {offsets[-1] / 1e6:.0f} MB")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("movie", type=Path)
    p.add_argument("work", type=Path)
    p.add_argument("--model", default="realesrgan-x4plus", help="or realesr-general-x4v3 (faster, softer)")
    p.add_argument("--detail", type=float, default=0.5, help="share of the smoothed grain to put back, 0 to 1")
    p.add_argument("--gpu", default="T4")
    p.add_argument("--reserve", type=float, default=5, help="stop when the balance is at or below this")
    p.add_argument("--only", type=int, help="just the part starting at this frame, for a look; no pack")
    p.add_argument("--pack", type=Path, default=Path("~/.local/share/robinhood-rs/hd").expanduser())
    a = p.parse_args()

    head = a.movie.read_bytes()[:28]
    if head[:4] != b"BIKi":
        sys.exit(f"{a.movie} is not a Bink movie")
    count, (w, h) = struct.unpack("<I", head[8:12])[0], struct.unpack("<2I", head[20:28])
    out = a.work / a.movie.stem / f"{a.model}-{a.detail:g}"
    out.mkdir(parents=True, exist_ok=True)
    frame = lambda i: out / f"{i:05}.jpg"
    parts = [(i, min(PART, count - i)) for i in range(0, count, PART)] if a.only is None else [(a.only, 50)]
    parts = [(i, n) for i, n in parts if not all(frame(k).exists() for k in range(i, i + n))]
    signal.signal(signal.SIGTERM, lambda *_: sys.exit("terminated"))
    if parts:
        start, tout = balance(), a.work / f"{a.movie.stem}.tar"
        if start <= a.reserve:
            sys.exit(f"balance {start} is not above --reserve {a.reserve}")
        print(f"{a.movie.name}: {count} frames {w}x{h}, {len(parts)} parts to do; {start:.2f} compute units", flush=True)
        try:
            new_session(a.gpu)
            retry("upload", "-s", SESSION, str(a.movie), "/content/movie.vid", limit=900)
            for k, (i, n) in enumerate(parts):
                t, left = time.time(), balance()
                if left <= a.reserve:
                    sys.exit(f"stopping: {left:.2f} units left, --reserve is {a.reserve}")
                env = {"RH_MODEL": a.model, "RH_W": w, "RH_H": h, "RH_FIRST": i, "RH_COUNT": n, "RH_DETAIL": a.detail}
                retry("exec", "-s", SESSION, "--timeout", "900", *(x for kv in env.items() for x in ("--env", "%s=%s" % kv)),
                      "-f", str(Path(__file__).with_name("remote_video.py")), quiet=False, limit=960)
                retry("download", "-s", SESSION, "/content/out.tar", str(tout))
                unpack(tout, out, {frame(j).name for j in range(i, i + n)})
                print(f"part {k + 1}/{len(parts)}: {time.time() - t:.0f} s, {left:.2f} units before it", flush=True)
        finally:
            colab("stop", "-s", SESSION, check=False)
            tout.unlink(missing_ok=True)
            left = balance()
            print(f"account balance {left:.2f} units, {start - left:.2f} less than at the start", flush=True)
    if a.only is None:
        pack(a.movie, [frame(i) for i in range(count)], (2 * w, 2 * h), a.pack / "Cinematics" / f"{a.movie.stem}.rhm")


if __name__ == "__main__":
    main()
