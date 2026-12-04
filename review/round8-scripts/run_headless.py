#!/usr/bin/env python3
"""Run rhviewer headless across all --ui screens and all 39 missions."""
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path("/home/max/Projects/RobinHood")
ENGINE = ROOT / "engine"
BIN = ENGINE / "target/release/rhviewer"
OUT = Path("/tmp/rh8_shots")
OUT.mkdir(parents=True, exist_ok=True)


def run_cmd(args):
    p = subprocess.run(
        [str(BIN), "--data", str(ROOT / "game"), *args],
        cwd=str(ENGINE),
        capture_output=True,
        text=True,
        timeout=60,
    )
    return p.returncode, p.stdout, p.stderr


def main():
    rc, out, err = run_cmd(["--list"])
    assert rc == 0, f"--list failed: {rc} {err}"
    missions = [line.strip() for line in out.splitlines() if line.strip()]
    print(f"Missions listed: {len(missions)}")

    print("\n=== UI screens (no mission) ===")
    for scr in ["menu", "select", "options", "saveload", "map", "team"]:
        png = OUT / f"ui_{scr}.png"
        rc, out, err = run_cmd(["--ui", scr, "--screenshot", str(png)])
        sz = png.stat().st_size if png.exists() else -1
        print(f"  --ui {scr:10s}: rc={rc} png={sz}B stderr={err.strip()!r}")

    print("\n=== UI screens (H01_Lin_VL) ===")
    for scr in ["briefing", "hud", "pause", "victory", "defeat"]:
        png = OUT / f"ui_h01_{scr}.png"
        rc, out, err = run_cmd(["H01_Lin_VL", "--ui", scr, "--screenshot", str(png)])
        sz = png.stat().st_size if png.exists() else -1
        print(f"  --ui {scr:10s}: rc={rc} png={sz}B stderr={err.strip()!r}")

    print("\n=== All missions (--skip-briefing --time 5) ===")
    failures = []
    warnings_all = []
    for m in missions:
        png = OUT / f"{m}.png"
        rc, out, err = run_cmd([m, "--skip-briefing", "--screenshot", str(png), "--time", "5"])
        sz = png.stat().st_size if png.exists() else -1
        lines = [l for l in err.splitlines() if l.strip()]
        warns = [l for l in lines if "warning" in l.lower() or "error" in l.lower() or "panic" in l.lower() or "stub" in l.lower() or "script" in l.lower()]
        status = "OK" if rc == 0 and sz > 0 else "FAIL"
        print(f"  {m:16s}: {status} rc={rc} png={sz:7d}B lines={len(lines)} warns={len(warns)}")
        if status != "OK":
            failures.append((m, rc, err))
        for w in warns:
            warnings_all.append((m, w))
            print(f"    ! {w}")

    print(f"\nSummary: {len(missions) - len(failures)}/{len(missions)} OK, {len(warnings_all)} warning/error lines")
    if failures:
        print("FAILURES:")
        for m, rc, err in failures:
            print(f"  {m} rc={rc}:\n{err}")
        sys.exit(1)


if __name__ == "__main__":
    main()
