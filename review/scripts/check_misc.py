#!/usr/bin/env python3
"""Independent verification of fonts (.bfn/.fnt/.tfn/manager.cfg), .fxg, .sfk, actor .dat, .cfg, and .wav."""
import bz2
import hashlib
import os
import struct
import zlib
from collections import Counter
from pathlib import Path

GAME = (Path(__file__).resolve().parents[2] / "game")
DATA = GAME / "DATA"


def decode_img(d, off):
    w, h, codec, size = struct.unpack_from("<HHII", d, off)
    blob = d[off + 12 : off + 12 + size]
    assert len(blob) == size
    if codec == 0:
        raw = blob
    elif codec == 1:
        raw = zlib.decompress(blob)
    elif codec == 2:
        raw = bz2.decompress(blob)
    else:
        raise ValueError(f"unknown codec {codec}")
    assert len(raw) == w * h * 2, f"expected {w*h*2}, got {len(raw)}"
    return off + 12 + size, w, h, codec, raw


def check_fonts():
    font_dir = DATA / "Interface" / "Fonts"
    mgr = (font_dir / "manager.cfg").read_text("latin1")
    print("=== manager.cfg ===")
    print(mgr.strip())

    # Check referenced files exist (record case mismatches)
    by_lower = {f.name.lower(): f.name for f in font_dir.iterdir()}
    case_mismatches = []
    missing_refs = []
    for line in mgr.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if ":" in line:
            _, rhs = line.split(":", 1)
            for part in rhs.split(","):
                fn = part.strip()
                if fn:
                    if not (font_dir / fn).exists():
                        if fn.lower() in by_lower:
                            case_mismatches.append((fn, by_lower[fn.lower()]))
                        else:
                            missing_refs.append(fn)
    print(f"manager.cfg case_mismatches={case_mismatches}, missing_refs={missing_refs}")

    bfns = sorted(list(font_dir.glob("*.bfn")) + list(font_dir.glob("*.fnt")))
    print(f"\n=== SBFONT (.bfn/.fnt): {len(bfns)} files ===")
    for p in bfns:
        d = p.read_bytes()
        assert d[:6] == b"SBFONT", p
        b6, ver, u16_0 = struct.unpack_from("<BBH", d, 6)
        assert b6 == 0 and ver == 2 and u16_0 == 0, (p.name, b6, ver, u16_0)
        raw_name = d[0x0A:0x2E]
        name = raw_name.split(b"\0")[0].decode("latin1")
        style, height, unk, baseline, gcount, spacing = struct.unpack_from("<5Ii", d, 0x2E)
        off = 0x46
        glyphs = []
        for _ in range(gcount):
            ch, x, w, pre, post = struct.unpack_from("<HIIii", d, off)
            glyphs.append((ch, x, w, pre, post))
            off += 18
        off, cw, ch, ccodec, craw = decode_img(d, off)
        off, aw, ah, acodec, araw = decode_img(d, off)
        assert off == len(d), f"{p.name}: trailing {len(d) - off}"
        assert (cw, ch) == (aw, ah) and ch == height

        # Check glyph bounds, space-vs-! sharing, overlaps
        by_ch = {g[0]: g for g in glyphs}
        sp_same_x = (0x20 in by_ch and 0x21 in by_ch and by_ch[0x20][1] == by_ch[0x21][1])
        oob_glyphs = [(g[0], g[1], g[2], cw) for g in glyphs if g[1] + g[2] > cw]
        sum_w = sum(g[2] for g in glyphs)
        # Check non-space overlaps
        cells = sorted((g[1], g[1] + g[2], g[0]) for g in glyphs if g[0] != 0x20 and g[2] > 0)
        overlaps = [(cells[i], cells[i + 1]) for i in range(len(cells) - 1) if cells[i][1] > cells[i + 1][0]]
        print(f"  {p.name:28s}: name={name!r:15s} style={style} h={height:2d} unk={unk:2d} "
              f"base={baseline:2d} n={gcount} spc={spacing:2d} strip_w={cw} sum_w={sum_w} "
              f"codecs=({ccodec},{acodec}) sp_x==!:{sp_same_x} oob={len(oob_glyphs)} ovlp={len(overlaps)}")

    tfns = sorted(font_dir.glob("*.tfn"))
    print(f"\n=== SBTTFT (.tfn): {len(tfns)} files ===")
    for p in tfns:
        d = p.read_bytes()
        assert len(d) == 90 and d[:6] == b"SBTTFT", p
        b6, ver, u16_0 = struct.unpack_from("<BBH", d, 6)
        assert b6 == 0 and ver == 1 and u16_0 == 0
        name = d[0x0A:0x2E].split(b"\0")[0].decode("latin1")
        bold, size = struct.unpack_from("<II", d, 0x2E)
        face = d[0x36:0x56].split(b"\0")[0].decode("latin1")
        r, g, b, pad = d[0x56:0x5A]
        print(f"  {p.name:28s}: name={name!r} bold={bold} size={size:2d} face={face!r:8s} rgb=({r:3d},{g:3d},{b:3d}) pad={pad}")


def check_fxg():
    fxgs = sorted(DATA.rglob("*.fxg"))
    print(f"\n=== FXBK (.fxg): {len(fxgs)} files ===")
    wav_lower = {p.name.lower(): p for p in (DATA / "Sounds").rglob("*.wav")}
    for p in fxgs:
        d = p.read_bytes()
        assert d[:4] == b"FXBK", p
        f1, f2, ncount = struct.unpack_from("<III", d, 4)
        off = 16
        seen = 0
        types = Counter()
        a_vals = Counter()
        params = Counter()
        missing_wavs = []
        id_name_mismatch = []
        max_id = -1

        def read_node():
            nonlocal off, seen, max_id
            typ, nid, a = struct.unpack_from("<IIH", d, off)
            off += 10
            seen += 1
            types[typ] += 1
            a_vals[(typ, a)] += 1
            max_id = max(max_id, nid)
            assert nid < 0x10000, f"{p.name}: nid {nid:#x} >= 0x10000"
            if typ == 2:
                (slen,) = struct.unpack_from("<H", d, off)
                name = d[off + 2 : off + 2 + slen].decode("latin1")
                off += 2 + slen
                fn = name if "." in name else name + ".wav"
                if fn.lower() not in wav_lower:
                    missing_wavs.append((nid, name))
                if name.lower().startswith("fx_"):
                    try:
                        num = int(name[3:].split(".")[0])
                        if num != nid:
                            id_name_mismatch.append((nid, name))
                    except ValueError:
                        id_name_mismatch.append((nid, name))
                else:
                    id_name_mismatch.append((nid, name))
            elif typ in (0, 1):
                param, nchild = struct.unpack_from("<HI", d, off)
                off += 6
                params[(typ, param)] += 1
                for _ in range(nchild):
                    read_node()
            else:
                raise ValueError(f"unknown fxg node type {typ}")

        roots = 0
        while seen < ncount:
            read_node()
            roots += 1
        assert off == len(d), f"{p.name}: trailing {len(d)-off}"
        print(f"  {p.relative_to(DATA)}: f1={f1} f2={f2} nodes={ncount} roots={roots} max_id={max_id} "
              f"types={dict(types)} a={dict(a_vals)} params={dict(params)} "
              f"missing_wavs={missing_wavs[:5]} ({len(missing_wavs)}) id_name_mismatch={id_name_mismatch[:5]} ({len(id_name_mismatch)})")


def check_sfk():
    sfks = sorted(set(list(GAME.rglob("*.sfk")) + list(GAME.rglob("*.SFK"))))
    print(f"\n=== SFPK (.sfk): {len(sfks)} files ===")
    for p in sfks:
        d = p.read_bytes()
        assert d[:4] == b"SFPK", p
        ver, hsize, unk, bits, ch, spp, total = struct.unpack_from("<7I", d, 4)
        nblocks = -(-total // spp)
        expected = hsize + nblocks * ch * 4
        pad = d[32:hsize]
        assert expected == len(d), f"{p}: {expected} != {len(d)}"
        print(f"  {p.relative_to(GAME)}: ver={ver} hdr={hsize} unk={unk:#x} bits={bits} ch={ch} spp={spp} "
              f"total={total} pad_nonzero={any(pad)}")


def check_dat():
    # Need actors.res WAVE counts
    res_d = (DATA / "Sounds" / "Exclamations" / "actors.res").read_bytes()
    ver, count = struct.unpack_from("<II", res_d, 4)
    off = 12
    waves = {}
    for _ in range(count):
        tag = res_d[off : off + 4].decode("latin1")
        eid, flags = struct.unpack_from("<II", res_d, off + 4)
        off += 12
        assert tag == "WAVE"
        (n,) = struct.unpack_from("<H", res_d, off)
        off += 2
        lst = []
        for _ in range(n):
            (sl,) = struct.unpack_from("<H", res_d, off)
            lst.append(res_d[off + 2 : off + 2 + sl].decode("cp1252"))
            off += 2 + sl
        waves[eid] = lst

    dats = sorted((DATA / "Sounds" / "Exclamations").glob("*.dat"))
    print(f"\n=== NEUF actor .dat: {len(dats)} files ===")
    prefix_slots = Counter()
    oob_indices = []
    for p in dats:
        d = p.read_bytes()
        assert d[:4] == b"NEUF", p
        ver, res_id, n = struct.unpack_from("<III", d, 4)
        assert ver == 1
        assert res_id in waves, f"{p.name}: res_id {res_id} missing"
        wlist = waves[res_id]
        off = 16
        slots = []
        for si in range(n):
            (c,) = struct.unpack_from("<I", d, off)
            idxs = struct.unpack_from(f"<{c}I", d, off + 4)
            off += 4 + 4 * c
            for ix in idxs:
                if ix >= len(wlist):
                    oob_indices.append((p.name, si, ix, len(wlist)))
            slots.append(idxs)
        assert off == len(d), f"{p.name}: trailing {len(d) - off}"
        prefix = p.name[5:7]  # actorXX..
        prefix_slots[(prefix, n)] += 1
    print("  slot counts by actor prefix:", dict(prefix_slots))
    print("  oob wave indices:", oob_indices)


def check_cfg_and_wavs():
    cfgs = sorted(DATA.rglob("*.cfg"))
    print(f"\n=== .cfg files: {len(cfgs)} ===")
    md5_rhkc = hashlib.md5(b"RHKeyConfig").digest()
    for p in cfgs:
        d = p.read_bytes()
        if p.name.startswith("keyset"):
            assert len(d) == 76 and d[:16] == md5_rhkc
            kid = struct.unpack_from("<H", d, 16)[0]
            keys = struct.unpack_from("<29H", d, 18)
            print(f"  {p.relative_to(DATA)}: keyset_id={kid} keys={list(keys)}")
        else:
            print(f"  {p.relative_to(DATA)}: text/other len={len(d)}")

    # Check Musics/*.wav vs Sounds/*.wav headers
    music_hdrs = Counter()
    for p in sorted((DATA / "Musics").rglob("*.wav")):
        music_hdrs[p.read_bytes()[:4]] += 1
    sound_hdrs = Counter()
    for p in sorted((DATA / "Sounds").rglob("*.wav")) + sorted((GAME / "2047" / "data" / "Sounds").rglob("*.wav")):
        sound_hdrs[p.read_bytes()[:4]] += 1
    print("\n=== WAV headers ===")
    print("  Musics/*.wav:", dict(music_hdrs))
    print("  Sounds/*.wav (DATA+2047):", dict(sound_hdrs))


if __name__ == "__main__":
    check_fonts()
    check_fxg()
    check_sfk()
    check_dat()
    check_cfg_and_wavs()
