#!/usr/bin/env python3
"""Upscale a `rhhdpack --batch DIR` folder on a Google Colab GPU, with Google's `colab` CLI.

    uv tool install google-colab-cli      # once; the first command asks you to sign in
    rhhdpack --characters heroes --batch DIR
    tools/colab/upscale.py DIR
    rhhdpack --characters heroes --batch DIR

DIR/in/*.png goes up in parts, DIR/out/MODEL/*.png comes back; finished images are skipped, so an
interrupted run continues. The runtime is always released at the end. Colab has no overage
billing: with no compute units left it only falls back to the free limits. This script also stops by
itself at --reserve units, and never opens the purchase page. The images come from your own game
files and go only to your own private Colab runtime, which is deleted when it is released.
"""
import argparse
import os
import re
import signal
import subprocess
import sys
import tarfile
import time
from pathlib import Path

SESSION = f"rhhd-{os.getpid()}"  # two runs on different folders can work side by side


def colab(*args, quiet=False, check=True, limit=300):
    """Run the CLI for at most `limit` seconds: after a lost connection it can hang instead of exiting."""
    try:
        r = subprocess.run(["colab", *args], stdin=subprocess.DEVNULL, text=True, timeout=limit,
                           stdout=subprocess.PIPE if quiet else None, stderr=subprocess.STDOUT if quiet else None)
    except subprocess.TimeoutExpired:
        if check:
            raise RuntimeError(f"colab {args[0]} hung for {limit} s") from None
        print(f"colab {args[0]} hung for {limit} s", flush=True)
        return ""
    if check and r.returncode:
        raise RuntimeError(f"colab {args[0]} failed ({r.returncode}) {r.stdout or ''}")
    return r.stdout or ""


def new_session(gpu):
    """Colab keeps retrying while a GPU type is sold out: give it two minutes, then take a slower one."""
    order = ["A100", "L4", "T4"]
    for g in order[order.index(gpu):] if gpu in order else [gpu]:
        try:
            subprocess.run(["colab", "new", "-s", SESSION, "--gpu", g], stdin=subprocess.DEVNULL, check=True,
                           timeout=120)
            return print(f"using a {g}", flush=True)
        except (subprocess.TimeoutExpired, subprocess.CalledProcessError):
            print(f"no {g} available", flush=True)
            colab("stop", "-s", SESSION, check=False)
    sys.exit("no GPU available now, try again later (Colab may allow only one at a time)")


def balance():
    text = colab("usage", quiet=True)
    m = re.search(r"balance:\s*([\d.,]+)", text)
    if not m:
        raise RuntimeError(f"cannot read the compute-unit balance, stopping to be safe:\n{text}")
    return float(m[1].replace(",", ""))


def retry(what, *args, quiet=True, limit=300):
    for i in range(4):
        try:
            return colab(what, *args, quiet=quiet, limit=limit)
        except RuntimeError as e:
            if i == 3:
                raise
            print(f"  {what} failed, trying again: {str(e)[:200]}", flush=True)
            time.sleep(5 * (i + 1))


def unpack(path, out, names):
    """Store the expected files `names` of the tar `path` in `out`, and nothing else."""
    names = set(names)
    with tarfile.open(path) as tar:
        for m in tar:
            if m.name not in names or not m.isfile():
                raise RuntimeError(f"unexpected file in the result: {m.name!r}")
            tmp = out / (m.name + ".part")
            tmp.write_bytes(tar.extractfile(m).read())
            os.replace(tmp, out / m.name)
            names.remove(m.name)
    if names:
        raise RuntimeError(f"{len(names)} images missing from the result")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("dir", type=Path)
    p.add_argument("--model", default="realesrgan-x4plus", help="or realesrgan-x4plus-anime")
    p.add_argument("--gpu", default="T4")
    p.add_argument("--part-mb", type=int, default=16, help="input per round trip; about 4x comes back")
    p.add_argument("--reserve", type=float, default=5, help="stop when the balance is at or below this")
    p.add_argument("--limit", type=int, help="only the first N images")
    a = p.parse_args()

    out = a.dir / "out" / a.model
    out.mkdir(parents=True, exist_ok=True)
    todo = [f for f in sorted((a.dir / "in").glob("*.png")) if not (out / f.name).exists()][: a.limit]
    if not todo:
        return print("nothing to upscale")
    parts, size = [[]], 0
    for f in todo:
        if parts[-1] and size + f.stat().st_size > a.part_mb << 20:
            parts.append([])
            size = 0
        parts[-1].append(f)
        size += f.stat().st_size
    start = balance()
    print(f"{len(todo)} images in {len(parts)} parts; {start:.2f} compute units", flush=True)
    if start <= a.reserve:
        sys.exit(f"balance is not above --reserve {a.reserve}")

    # A plain kill must release the runtime too.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit("terminated"))
    tin, tout = a.dir / "in.tar", a.dir / "out.tar"
    try:
        new_session(a.gpu)
        for i, part in enumerate(parts):
            t = time.time()
            left = balance()
            if left <= a.reserve:
                sys.exit(f"stopping: {left:.2f} units left, --reserve is {a.reserve}")
            with tarfile.open(tin, "w") as tar:
                for f in part:
                    tar.add(f, f.name)
            retry("upload", "-s", SESSION, str(tin), "/content/in.tar")
            up = time.time() - t
            retry("exec", "-s", SESSION, "--timeout", "600", "--env", f"RH_MODEL={a.model}",
                  "-f", str(Path(__file__).with_name("remote.py")), quiet=False, limit=660)
            mid = time.time()
            retry("download", "-s", SESSION, "/content/out.tar", str(tout))
            unpack(tout, out, {f.name for f in part})
            print(f"part {i + 1}/{len(parts)}: up {up:.0f} s, down {time.time() - mid:.0f} s, "
                  f"{left:.2f} units before it", flush=True)
    finally:
        colab("stop", "-s", SESSION, check=False)
        for f in (tin, tout):
            f.unlink(missing_ok=True)
        left = balance()
        print(f"account balance {left:.2f} units, {start - left:.2f} less than at the start", flush=True)


if __name__ == "__main__":
    main()
