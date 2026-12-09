#!/usr/bin/env python3
"""Extra verification: rhs dur_hi/unk bounds, Start.sxt, Level.res 0xf443b keystrings, and existing tools."""
import bz2
import struct
from collections import Counter
from pathlib import Path

GAME = (Path(__file__).resolve().parents[2] / "game")
DATA = GAME / "DATA"


def check_rhs_bounds():
    dhi_vals = Counter()
    unk_ge_nf = []
    for p in sorted(DATA.rglob("*.rhs")):
        b = p.read_bytes()
        _, no = struct.unpack_from("<IH", b, 0)
        off = 6
        for _ in range(no):
            name = b[off : off + 32].split(b"\0")[0].decode("latin-1")
            ng = struct.unpack_from("<H", b, off + 32)[0]
            off += 46
            for gi in range(ng):
                nf, unk = struct.unpack_from("<HH", b, off)
                off += 14
                if unk >= nf:
                    unk_ge_nf.append((p.name, name, gi, nf, unk))
                for _ in range(nf):
                    dlo, dhi = struct.unpack_from("<Hh", b, off + 4)
                    off += 14
                    dhi_vals[dhi] += 1
    print("RHS unk >= nf:", unk_ge_nf)
    print("RHS dur_hi (i16) min/max:", min(dhi_vals), max(dhi_vals), "distinct:", sorted(dhi_vals))


def check_start_sxt():
    d = (GAME / "2047/data/Interface/Start.sxt").read_bytes()
    w, h, codec, csize = struct.unpack_from("<HHII", d, 0)
    raw = bz2.decompress(d[12 : 12 + csize])
    print(f"Start.sxt: {w}x{h} codec={codec} csize={csize} total_file={len(d)} raw_len={len(raw)} expected={w*h*2}")


def check_level_res_strings():
    import sys
    sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
    import rhres
    entries = {e.id: e for e in rhres.load_res(GAME / "2047/data/Text/Level.res")}
    e = entries[0xF443B]
    print(f"0xF443B string count: {len(e.strings)}")
    # Print indices around keybindings
    for i, s in enumerate(e.strings):
        if s in ("Zoom In", "Quick Load", "Robin Hood", "Up Arrow", "Yes", "Finish"):
            print(f"  [{i}] {s!r}")
    print("  [140..175]:", list(enumerate(e.strings[140:175], 140)))


if __name__ == "__main__":
    check_rhs_bounds()
    check_start_sxt()
    check_level_res_strings()
