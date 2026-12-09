#!/usr/bin/env python3
"""Independent verification of robinhood.dic, robinhood.bks, and all .rhs files."""
import os
import struct
from collections import Counter
from pathlib import Path

DATA = (Path(__file__).resolve().parents[2] / "game/DATA")


def check_bank():
    dic_path = DATA / "robinhood.dic"
    bks_path = DATA / "robinhood.bks"
    dic = dic_path.read_bytes()
    bks_size = bks_path.stat().st_size

    magic, npal = struct.unpack_from("<IH", dic, 0)
    assert magic == 0x0003EBC9, f"bad dic magic {magic:#x}"
    off = 6
    palettes = []
    c_07c0 = c_07e0 = c_001f = c_0000 = total_pal_slots = 0
    for pi in range(npal):
        (n,) = struct.unpack_from("<H", dic, off)
        off += 2
        vals = struct.unpack_from(f"<{n * 4}H", dic, off)
        off += n * 8
        palettes.append((n, vals))
        total_pal_slots += n * 4
        for v in vals:
            if v == 0x07C0:
                c_07c0 += 1
            elif v == 0x07E0:
                c_07e0 += 1
            elif v == 0x001F:
                c_001f += 1
            elif v == 0x0000:
                c_0000 += 1

    (nframes,) = struct.unpack_from("<I", dic, off)
    off += 4
    expected_dic_len = off + nframes * 14
    print(f"DIC: magic={magic:#x} palettes={npal} total_pal_slots={total_pal_slots} "
          f"frames={nframes} dic_len={len(dic)} expected={expected_dic_len}")
    print(f"DIC palette colors: 0x07C0={c_07c0} 0x07E0={c_07e0} 0x001F={c_001f} 0x0000={c_0000}")
    assert expected_dic_len == len(dic), f"dic len mismatch {expected_dic_len} != {len(dic)}"

    frames = []
    pal_count = 0
    raw_count = 0
    bad_pal_idx = 0
    bad_pal_size = 0
    bad_pal_entry_oob = 0
    zero_dim_frames = []
    raw_ids = []

    spans_in_bks = []

    with open(bks_path, "rb") as fbks:
        bks = fbks.read()

        # Check paletted and raw frames
        raw_rows = 0
        raw_empty_rows = 0
        raw_empty_nonzero_xstart = []
        raw_span_pixels = 0
        raw_bad_frames = []
        raw_c_07c0 = raw_c_07e0 = raw_c_001f = raw_c_0000 = 0

        for fid in range(nframes):
            w, h, boff, bsize, pal = struct.unpack_from("<HHIIH", dic, off + fid * 14)
            frames.append((w, h, boff, bsize, pal))
            if w == 0 or h == 0:
                zero_dim_frames.append((fid, w, h, boff, bsize, pal))
            if boff + bsize > bks_size:
                raise ValueError(f"frame {fid}: bks OOB {boff}+{bsize} > {bks_size}")
            spans_in_bks.append((boff, boff + bsize, fid))

            if pal != 0xFFFF:
                pal_count += 1
                if pal >= npal:
                    bad_pal_idx += 1
                    continue
                stride = (w + 3) // 4
                exp_bsize = stride * h * 2
                if bsize != exp_bsize:
                    bad_pal_size += 1
                n_entries = palettes[pal][0]
                idxs = struct.unpack_from(f"<{bsize // 2}H", bks, boff)
                if max(idxs, default=0) >= n_entries:
                    bad_pal_entry_oob += 1
            else:
                raw_count += 1
                raw_ids.append(fid)
                p = boff
                end = boff + bsize
                ok = True
                for y in range(h):
                    if p + 4 > end:
                        raw_bad_frames.append((fid, f"row {y} header past end"))
                        ok = False
                        break
                    x0, x1 = struct.unpack_from("<HH", bks, p)
                    p += 4
                    raw_rows += 1
                    if x1 == 0xFFFF:
                        raw_empty_rows += 1
                        if x0 != 0:
                            raw_empty_nonzero_xstart.append((fid, y, x0))
                    else:
                        if x0 > x1 or x1 >= w:
                            raw_bad_frames.append((fid, f"row {y} span {x0}..{x1} w={w}"))
                            ok = False
                            break
                        n = x1 - x0 + 1
                        if p + 2 * n > end:
                            raw_bad_frames.append((fid, f"row {y} pixels past end"))
                            ok = False
                            break
                        px = struct.unpack_from(f"<{n}H", bks, p)
                        p += 2 * n
                        raw_span_pixels += n
                        for c in px:
                            if c == 0x07C0:
                                raw_c_07c0 += 1
                            elif c == 0x07E0:
                                raw_c_07e0 += 1
                            elif c == 0x001F:
                                raw_c_001f += 1
                            elif c == 0x0000:
                                raw_c_0000 += 1
                if ok and p != end:
                    raw_bad_frames.append((fid, f"consumed {p - boff} of {bsize}"))

    print(f"Paletted frames: {pal_count}, bad_pal_idx={bad_pal_idx}, bad_size={bad_pal_size}, "
          f"entry_oob={bad_pal_entry_oob}")
    print(f"Zero-dim frames: {len(zero_dim_frames)} {zero_dim_frames[:5]}")
    print(f"Raw frames: {raw_count}, bad={len(raw_bad_frames)} {raw_bad_frames[:5]}")
    print(f"Raw stats: rows={raw_rows}, empty_rows={raw_empty_rows}, empty_nonzero_xstart={len(raw_empty_nonzero_xstart)}, "
          f"span_pixels={raw_span_pixels}")
    print(f"Raw colors: 0x07C0={raw_c_07c0} 0x07E0={raw_c_07e0} 0x001F={raw_c_001f} 0x0000={raw_c_0000}")

    # Compute raw ID runs
    runs = []
    for fid in raw_ids:
        if runs and runs[-1][1] == fid - 1:
            runs[-1][1] = fid
        else:
            runs.append([fid, fid])
    print(f"Raw ID runs ({len(runs)}):", [f"{a}-{b}" if a != b else f"{a}" for a, b in runs])

    # Check BKS coverage: gaps, overlaps, alignment
    spans_in_bks.sort()
    gaps = []
    overlaps = []
    odd_offsets = sum(1 for s, e, _ in spans_in_bks if s & 1)
    odd_sizes = sum(1 for s, e, _ in spans_in_bks if (e - s) & 1)
    cur = 0
    for s, e, fid in spans_in_bks:
        if s > cur:
            gaps.append((cur, s, s - cur))
        elif s < cur:
            overlaps.append((s, cur, fid))
        if e > cur:
            cur = e
    tail_gap = bks_size - cur
    print(f"BKS size={bks_size}, covered_end={cur}, tail_gap={tail_gap}, gaps={len(gaps)} "
          f"(sum={sum(g[2] for g in gaps)}), overlaps={len(overlaps)}, odd_offsets={odd_offsets}, odd_sizes={odd_sizes}")
    if gaps:
        print("  sample gaps:", gaps[:10])
    if overlaps:
        print("  sample overlaps:", overlaps[:10])

    return frames


def check_rhs(bank_frames):
    rhs_files = sorted(DATA.rglob("*.rhs")) + sorted(DATA.rglob("*.RHS"))
    rhs_files = sorted(set(rhs_files))
    print(f"\nRHS files found: {len(rhs_files)}")

    total_objs = 0
    total_groups = 0
    total_refs = 0
    anchors = Counter()
    unk_mismatches = []
    group_flags = Counter()
    frame_flags = Counter()
    durations = Counter()
    oob_frames = []
    xy_out_of_300 = []
    max_wh_mismatches = []
    point_ranges = {"min_x": 10**9, "max_x": -10**9, "min_y": 10**9, "max_y": -10**9}
    negative_points = []
    non_multiple_16_chars = []
    char_anim_id_issues = []
    referenced_fids = set()
    raw_in_rhs = 0

    for p in rhs_files:
        b = p.read_bytes()
        magic, nobj = struct.unpack_from("<IH", b, 0)
        assert magic == 0x0003EBC9, f"{p}: bad magic {magic:#x}"
        off = 6
        rel = p.relative_to(DATA)
        is_char = rel.parts[0].lower() == "characters"

        for oi in range(nobj):
            raw_name = b[off : off + 32]
            name = raw_name.split(b"\0")[0].decode("latin-1")
            ng, mw, mh, ax, ay = struct.unpack_from("<HHHII", b, off + 32)
            off += 46
            total_objs += 1
            anchors[(ax, ay)] += 1

            if is_char and ng % 16 != 0:
                non_multiple_16_chars.append((str(rel), oi, name, ng))

            actual_mw, actual_mh = 0, 0
            groups = []
            for gi in range(ng):
                nf, unk, px, py, gflags = struct.unpack_from("<HHIIH", b, off)
                px_s, py_s = struct.unpack_from("<ii", b, off + 4)
                off += 14
                total_groups += 1
                if unk != nf - 1:
                    unk_mismatches.append((str(rel), name, gi, nf, unk))
                group_flags[gflags] += 1
                point_ranges["min_x"] = min(point_ranges["min_x"], px_s)
                point_ranges["max_x"] = max(point_ranges["max_x"], px_s)
                point_ranges["min_y"] = min(point_ranges["min_y"], py_s)
                point_ranges["max_y"] = max(point_ranges["max_y"], py_s)
                if px_s < 0 or py_s < 0:
                    negative_points.append((str(rel), name, gi, px_s, py_s))

                g_frames = []
                for fi in range(nf):
                    fid, dur, fx, fy, fflags = struct.unpack_from("<IIHHH", b, off)
                    off += 14
                    total_refs += 1
                    frame_flags[fflags] += 1
                    durations[dur] += 1
                    if fid >= len(bank_frames):
                        oob_frames.append((str(rel), name, gi, fi, fid))
                    else:
                        referenced_fids.add(fid)
                        bw, bh, _, _, bpal = bank_frames[fid]
                        if bpal == 0xFFFF:
                            raw_in_rhs += 1
                        actual_mw = max(actual_mw, bw)
                        actual_mh = max(actual_mh, bh)
                        if fx + bw > 300 or fy + bh > 300:
                            xy_out_of_300.append((str(rel), name, gi, fi, fx, fy, bw, bh))
                    g_frames.append((fid, dur, fx, fy, fflags))
                groups.append((nf, unk, (px_s, py_s), gflags, g_frames))

            if (mw, mh) != (actual_mw, actual_mh):
                max_wh_mismatches.append((str(rel), oi, name, (mw, mh), (actual_mw, actual_mh)))

            if is_char and ng % 16 == 0:
                for block in range(ng // 16):
                    ids = [groups[block * 16 + d][3] for d in range(16)]
                    if len(set(ids)) != 1 or ids[0] != block:
                        char_anim_id_issues.append((str(rel), oi, name, block, ids))

        if off != len(b):
            raise ValueError(f"{p}: trailing {len(b) - off} bytes")

    print(f"Total objects: {total_objs}, groups: {total_groups}, frame refs: {total_refs}")
    print(f"Unique bank frames referenced: {len(referenced_fids)} / {len(bank_frames)} "
          f"(unreferenced: {len(bank_frames) - len(referenced_fids)})")
    print(f"Raw (0xFFFF) frame refs in .rhs: {raw_in_rhs}")
    print(f"Anchors: {dict(anchors)}")
    print(f"unk != frame_count - 1 count: {len(unk_mismatches)} {unk_mismatches[:10]}")
    print(f"Group flags/anim_id top 20: {group_flags.most_common(20)}, total distinct: {len(group_flags)}")
    print(f"Frame flags: {dict(frame_flags)}")
    print(f"Durations top 20: {durations.most_common(20)}, min={min(durations)}, max={max(durations)}")
    print(f"OOB frame IDs: {len(oob_frames)}")
    print(f"Point signed ranges: {point_ranges}, negative_count={len(negative_points)} {negative_points[:5]}")
    print(f"xy+wh > 300 count: {len(xy_out_of_300)} {xy_out_of_300[:5]}")
    print(f"max_w/max_h != max(frame w/h) count: {len(max_wh_mismatches)} {max_wh_mismatches[:10]}")
    print(f"Character objects with groups % 16 != 0: {len(non_multiple_16_chars)} {non_multiple_16_chars[:10]}")
    print(f"Character 16-dir anim_id != block index issues: {len(char_anim_id_issues)} {char_anim_id_issues[:10]}")


if __name__ == "__main__":
    bf = check_bank()
    check_rhs(bf)
