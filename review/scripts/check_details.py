#!/usr/bin/env python3
"""Detailed inspection of specific anomalies found in round 1 checks."""
import struct
from pathlib import Path

GAME = (Path(__file__).resolve().parents[2] / "game")
DATA = GAME / "DATA"


def inspect_rhs_samples():
    print("=== Allan.rhs sample groups ===")
    b = (DATA / "Characters" / "Allan.rhs").read_bytes()
    magic, nobj = struct.unpack_from("<IH", b, 0)
    off = 6
    name = b[off : off + 32].split(b"\0")[0].decode("latin-1")
    ng, mw, mh, ax, ay = struct.unpack_from("<HHHII", b, off + 32)
    off += 46
    print(f"obj={name} ng={ng} max=({mw},{mh}) anchor=({ax},{ay})")
    groups = []
    for gi in range(ng):
        nf, unk, px, py, gflags = struct.unpack_from("<HHIIH", b, off)
        off += 14
        frames = []
        for fi in range(nf):
            fid, dur_u32, fx, fy, fflags = struct.unpack_from("<IIHHH", b, off)
            dur_lo, dur_hi = struct.unpack_from("<Hh", b, off + 4)
            off += 14
            frames.append((fid, dur_lo, dur_hi, fx, fy, fflags))
        groups.append((gi, nf, unk, px, py, gflags, frames))

    # Print anim 5 (groups 80..95) and anim 16 (groups 256..271) and anim 0 (groups 0..3)
    for target_g in [0, 1, 80, 81, 82, 84, 88, 92, 256, 257]:
        gi, nf, unk, px, py, gflags, frames = groups[target_g]
        print(f"  g{gi:3d} anim={gflags:2d} nf={nf:2d} unk={unk:2d} pt=({px},{py})")
        for fi, (fid, dlo, dhi, fx, fy, ffl) in enumerate(frames):
            print(f"    f{fi}: id={fid} dur_lo={dlo} dur_hi={dhi} xy=({fx},{fy}) flags={ffl}")

    # Also check range of dur_lo across ALL .rhs files
    max_dlo = 0
    min_dlo = 10**9
    dlo_vals = set()
    for p in sorted(DATA.rglob("*.rhs")):
        rb = p.read_bytes()
        _, no = struct.unpack_from("<IH", rb, 0)
        ro = 6
        for _ in range(no):
            rng = struct.unpack_from("<H", rb, ro + 32)[0]
            ro += 46
            for _ in range(rng):
                rnf = struct.unpack_from("<H", rb, ro)[0]
                ro += 14
                for _ in range(rnf):
                    dlo, dhi = struct.unpack_from("<Hh", rb, ro + 4)
                    ro += 14
                    dlo_vals.add(dlo)
                    max_dlo = max(max_dlo, dlo)
                    min_dlo = min(min_dlo, dlo)
    print(f"All .rhs dur_lo range: {min_dlo}..{max_dlo}, distinct={sorted(dlo_vals)}")


def inspect_wav_anomalies():
    print("\n=== WAV format anomalies ===")
    for p in sorted((DATA / "Musics").rglob("*.wav")):
        hdr = p.read_bytes()[:4]
        if hdr != b"OggS":
            print("  Musics non-OggS:", p.relative_to(GAME), hdr, "size=", p.stat().st_size)
    for p in sorted(list((DATA / "Sounds").rglob("*.wav")) + list((GAME / "2047" / "data" / "Sounds").rglob("*.wav"))):
        hdr = p.read_bytes()[:4]
        if hdr != b"RIFF":
            print("  Sounds non-RIFF:", p.relative_to(GAME), hdr, "size=", p.stat().st_size)


def inspect_font_overlaps():
    print("\n=== SBFONT overlaps & strip padding ===")
    font_dir = DATA / "Interface" / "Fonts"
    for fn in ("ShortBriefingActive.bfn", "ShortBriefingInactive.bfn", "Title.bfn", "Debrief.bfn"):
        d = (font_dir / fn).read_bytes()
        gcount = struct.unpack_from("<I", d, 0x3E)[0]
        glyphs = []
        off = 0x46
        for _ in range(gcount):
            ch, x, w, pre, post = struct.unpack_from("<HIIii", d, off)
            glyphs.append((ch, x, w, pre, post))
            off += 18
        cw = struct.unpack_from("<H", d, off)[0]
        cells = sorted((x, x + w, ch, w, pre, post) for ch, x, w, pre, post in glyphs if ch != 0x20 and w > 0)
        ovlps = [(cells[i], cells[i + 1]) for i in range(len(cells) - 1) if cells[i][1] > cells[i + 1][0]]
        print(f"  {fn}: strip_w={cw}, max_x_end={max(x + w for _, x, w, _, _ in glyphs)}, ovlps={ovlps}")
        print(f"    space glyph: {[g for g in glyphs if g[0] in (0x20, 0x21)]}")


def inspect_level_res_unref():
    print("\n=== Level.res unreferenced entries ===")
    import sys
    sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
    import rhres

    entries = rhres.load_res(GAME / "2047/data/Text/Level.res")
    ref_ids = set()
    for p in sorted((DATA / "Text").glob("*.red")):
        red = rhres.parse_red(p.read_bytes())
        ref_ids.update([red["title"], red["picture"], red["hints"]["text"]])
        ref_ids.update(red["hints"]["pictures"])
        for d in red["dialogs"]:
            ref_ids.update([d["text"], d["wave"]])
        for k in ("victory", "defeat", "objectives"):
            ref_ids.add(red[k]["text"])

    unref = [e for e in entries if e.id not in ref_ids]
    print(f"Total entries={len(entries)}, referenced={len(ref_ids)}, unreferenced={len(unref)}")
    for e in unref:
        s_info = f"{len(e.strings)} strings" if e.strings is not None else f"{len(e.images)} imgs"
        preview = e.strings[:3] if e.strings else e.images
        print(f"  {e.tag} {e.id:#x} ({e.id}) flags={e.flags:#x} {s_info}: {preview}")

    # Check keyset DIK coverage
    import rhmisc
    for name in ("keyset1.cfg", "keyset2.cfg"):
        k = rhmisc.parse_keyset((DATA / "Configuration" / name).read_bytes())
        missing = [(i, hex(c)) for i, c in enumerate(k["keys"]) if c not in rhmisc.DIK]
        print(f"  {name} missing from rhmisc.DIK: {missing}")


def inspect_sxt_and_cpf():
    print("\n=== Start.sxt and profile.cpf ===")
    sxt = GAME / "2047/data/Interface/Start.sxt"
    raw = sxt.read_bytes()
    print(f"Start.sxt size={len(raw)}, first 200 bytes={raw[:200]!r}")
    cpf = DATA / "Configuration/profile.cpf"
    craw = cpf.read_bytes()
    print(f"profile.cpf size={len(craw)}, first 64 bytes={craw[:64]!r}")


if __name__ == "__main__":
    inspect_rhs_samples()
    inspect_wav_anomalies()
    inspect_font_overlaps()
    inspect_level_res_unref()
    inspect_sxt_and_cpf()
