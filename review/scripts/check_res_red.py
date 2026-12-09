#!/usr/bin/env python3
"""Independent verification of SRES .res archives and .red level briefings."""
import bz2
import hashlib
import os
import struct
import zlib
from collections import Counter
from pathlib import Path

GAME = (Path(__file__).resolve().parents[2] / "game")


def parse_res_strict(path: Path):
    d = path.read_bytes()
    assert d[:4] == b"SRES", f"{path}: bad magic {d[:4]!r}"
    ver, count = struct.unpack_from("<II", d, 4)
    assert ver == 0x100, f"{path}: bad version {ver:#x}"
    off = 12
    entries = []
    img_size_mismatches = []
    cur_details = []
    mask_details = Counter()
    flags_by_tag = {}
    codecs_by_tag = {}
    total_images = 0

    def read_img(tag, eid, slot):
        nonlocal off, total_images
        w, h, codec, size = struct.unpack_from("<HHII", d, off)
        off += 12
        blob = d[off : off + size]
        assert len(blob) == size
        off += size
        total_images += 1
        codecs_by_tag.setdefault(tag, Counter())[codec] += 1
        if codec == 0:
            raw = blob
        elif codec == 1:
            raw = zlib.decompress(blob)
        elif codec == 2:
            raw = bz2.decompress(blob)
        else:
            raise ValueError(f"{path}: unknown codec {codec}")
        need = w * h * 2
        if len(raw) != need:
            img_size_mismatches.append((tag, hex(eid), slot, w, h, codec, need, len(raw)))
        return (w, h, codec, size, raw[:need])

    for idx in range(count):
        start = off
        tag = d[off : off + 4].decode("latin1")
        eid, flags = struct.unpack_from("<II", d, off + 4)
        off += 12
        flags_by_tag.setdefault(tag, Counter())[flags] += 1

        imgs = []
        strings = None
        params = None
        if tag == "PIC ":
            imgs.append((0, read_img(tag, eid, 0)))
        elif tag == "PICC":
            (n,) = struct.unpack_from("<I", d, off)
            off += 4
            for i in range(n):
                imgs.append((i, read_img(tag, eid, i)))
        elif tag == "CUR ":
            a, b, c, dd, n = struct.unpack_from("<HHHHI", d, off)
            off += 12
            params = (a, b, c, dd, n)
            for i in range(n):
                imgs.append((i, read_img(tag, eid, i)))
            ws = [im[0] for _, im in imgs]
            hs = [im[1] for _, im in imgs]
            cur_details.append((hex(eid), a, b, c, dd, n, ws[0] if ws else 0, hs[0] if hs else 0))
        elif tag in ("BTTN", "SLID", "NPTF", "RDO ", "TOGL"):
            (mask,) = struct.unpack_from("<I", d, off)
            off += 4
            params = mask
            mask_details[(tag, hex(mask))] += 1
            for bit in range(32):
                if (mask >> bit) & 1:
                    imgs.append((bit, read_img(tag, eid, bit)))
        elif tag in ("TEXT", "WAVE"):
            (n,) = struct.unpack_from("<H", d, off)
            off += 2
            strings = []
            for _ in range(n):
                (slen,) = struct.unpack_from("<H", d, off)
                off += 2
                if tag == "TEXT":
                    s = d[off : off + slen * 2].decode("utf-16le")
                    off += slen * 2
                else:
                    s = d[off : off + slen].decode("cp1252")
                    off += slen
                strings.append(s)
        else:
            raise ValueError(f"{path}: unknown tag {tag!r} at {start:#x}")
        entries.append({
            "idx": idx, "offset": start, "tag": tag, "id": eid,
            "flags": flags, "params": params, "images": imgs, "strings": strings,
        })

    has_table = False
    if off < len(d):
        rem = len(d) - off
        assert rem == (count + 1) * 4, f"{path}: trailing {rem} bytes (expected {(count+1)*4})"
        table = list(struct.unpack_from(f"<{count + 1}I", d, off))
        assert table[:-1] == [e["offset"] for e in entries], f"{path}: offset table mismatch"
        assert table[-1] == off, f"{path}: table end {table[-1]} != {off}"
        has_table = True

    ids = [e["id"] for e in entries]
    dup_ids = len(ids) - len(set(ids))
    print(f"\n=== {path.relative_to(GAME)} ===")
    print(f"entries={count}, images={total_images}, dup_ids={dup_ids}, offset_table={has_table}, "
          f"id_range={min(ids):#x}..{max(ids):#x}")
    print("tag counts:", dict(Counter(e["tag"] for e in entries)))
    print("flags by tag:", {k: {hex(fk): fv for fk, fv in v.items()} for k, v in flags_by_tag.items()})
    print("codecs by tag:", {k: dict(v) for k, v in codecs_by_tag.items()})
    print("masks:", dict(mask_details))
    print("img size mismatches:", img_size_mismatches)
    if cur_details:
        a_vals = set(x[1] for x in cur_details)
        d_vals = Counter((x[4], x[5] > 1) for x in cur_details)
        bad_hot = [x for x in cur_details if x[2] >= x[6] or x[3] >= x[7]]
        print(f"CUR summary: count={len(cur_details)}, a_vals={a_vals}, (d, n>1)={dict(d_vals)}, "
              f"hotspot>=dim={bad_hot}")
        # Also print any CUR where d==0 and n>1 or d!=0 and n==1
        weird_cur = [x for x in cur_details if (x[4] == 0 and x[5] > 1) or (x[4] != 0 and x[5] == 1)]
        if weird_cur:
            print("CUR weird (d vs n>1):", weird_cur[:10])
    # Check max string len
    max_slen = max((len(s) for e in entries if e["strings"] for s in e["strings"]), default=0)
    if max_slen:
        print("max string len:", max_slen)
    return entries


def check_reds(level_entries):
    by_id = {e["id"]: e for e in level_entries}
    reds = sorted((GAME / "DATA" / "Text").glob("*.red"))
    print(f"\n=== .red files: {len(reds)} ===")
    ref_ids = set()
    speakers_seen = Counter()
    speaker_wav_samples = {}
    issues = []
    ranges = {"dialogs": [], "hints": [], "victory": [], "defeat": [], "objectives": []}

    for p in reds:
        d = p.read_bytes()
        off = 0

        def u32():
            nonlocal off
            v = struct.unpack_from("<I", d, off)[0]
            off += 4
            return v

        title_id = u32()
        pic_id = u32()
        ref_ids.update([title_id, pic_id])
        if title_id not in by_id or by_id[title_id]["tag"] != "TEXT" or len(by_id[title_id]["strings"]) != 3:
            issues.append((p.name, "title", hex(title_id)))
        if pic_id not in by_id or by_id[pic_id]["tag"] != "PIC ":
            issues.append((p.name, "pic", hex(pic_id)))

        n_dlg = u32()
        ranges["dialogs"].append(n_dlg)
        for di in range(n_dlg):
            tid, wid, n = u32(), u32(), u32()
            sps = [u32() for _ in range(n)]
            ref_ids.update([tid, wid])
            if tid not in by_id or by_id[tid]["tag"] != "TEXT" or len(by_id[tid]["strings"]) != n:
                issues.append((p.name, f"dlg{di}_text", hex(tid), n))
            if wid not in by_id or by_id[wid]["tag"] != "WAVE" or len(by_id[wid]["strings"]) != n:
                issues.append((p.name, f"dlg{di}_wave", hex(wid), n))
            else:
                for sp, wav in zip(sps, by_id[wid]["strings"]):
                    speakers_seen[sp] += 1
                    speaker_wav_samples.setdefault(sp, set()).add(wav.rsplit("\\", 1)[-1])

        n_hints = u32()
        ranges["hints"].append(n_hints)
        htext = u32()
        hpics = [u32() for _ in range(n_hints)]
        ref_ids.add(htext)
        ref_ids.update(hpics)
        if htext not in by_id or by_id[htext]["tag"] != "TEXT" or len(by_id[htext]["strings"]) != n_hints:
            issues.append((p.name, "hints_text", hex(htext), n_hints))
        for hi, hpic in enumerate(hpics):
            if hpic not in by_id or by_id[hpic]["tag"] != "PIC ":
                issues.append((p.name, f"hint{hi}_pic", hex(hpic)))

        for k in ("victory", "defeat", "objectives"):
            n = u32()
            tid = u32()
            ranges[k].append(n)
            ref_ids.add(tid)
            if tid not in by_id or by_id[tid]["tag"] != "TEXT" or len(by_id[tid]["strings"]) != n:
                issues.append((p.name, k, hex(tid), n))

        if off != len(d):
            issues.append((p.name, "trailing", len(d) - off))

    print("Count ranges:", {k: (min(v), max(v)) for k, v in ranges.items()})
    print("Issues:", issues)
    print("Speakers seen:", sorted(speakers_seen.keys()))
    for sp in sorted(speakers_seen):
        samples = sorted(speaker_wav_samples[sp])[:4]
        print(f"  speaker {sp:2d} (count={speakers_seen[sp]:4d}): {samples}")
    unref = [e for e in level_entries if e["id"] not in ref_ids]
    print(f"Unreferenced Level.res entries ({len(unref)}):", [(e["tag"], hex(e["id"]), e["strings"]) for e in unref[:20]])


def main():
    res_files = sorted(set(list(GAME.rglob("*.res")) + list(GAME.rglob("*.RES"))))
    print("RES files:", [str(p.relative_to(GAME)) for p in res_files])
    h1 = hashlib.sha256((GAME / "DATA/Sounds/Exclamations/actors.res").read_bytes()).hexdigest()
    h2 = hashlib.sha256((GAME / "DATA/Text/actors.res").read_bytes()).hexdigest()
    print("actors.res identical?", h1 == h2)

    parsed = {}
    for p in res_files:
        parsed[str(p.relative_to(GAME))] = parse_res_strict(p)

    check_reds(parsed["2047/data/Text/Level.res"])


if __name__ == "__main__":
    main()
