#!/usr/bin/env python3
"""Deep-dive into .rhs fields: unk, duration_ticks, group flags/anim_id, frame flags, max_w/h, unreferenced frames."""
import struct
from collections import Counter, defaultdict
from pathlib import Path

DATA = (Path(__file__).resolve().parents[2] / "game/DATA")


def load_dic_frames():
    dic = (DATA / "robinhood.dic").read_bytes()
    magic, npal = struct.unpack_from("<IH", dic, 0)
    off = 6
    for _ in range(npal):
        (n,) = struct.unpack_from("<H", dic, off)
        off += 2 + n * 8
    (nframes,) = struct.unpack_from("<I", dic, off)
    off += 4
    return [struct.unpack_from("<HHIIH", dic, off + 14 * i) for i in range(nframes)]


def main():
    bank_frames = load_dic_frames()
    rhs_files = sorted(set(list(DATA.rglob("*.rhs")) + list(DATA.rglob("*.RHS"))))

    unk_patterns = Counter()
    unk_samples = []
    dur_hi_lo = Counter()
    dur_samples_by_file = defaultdict(list)
    nonchar_groups = []
    char_non16 = []
    char_anim_ids = defaultdict(set)
    ref_fids = set()
    max_wh_diffs = Counter()

    for p in rhs_files:
        b = p.read_bytes()
        magic, nobj = struct.unpack_from("<IH", b, 0)
        off = 6
        rel = str(p.relative_to(DATA))
        is_char = rel.startswith("Characters/")

        for oi in range(nobj):
            name = b[off : off + 32].split(b"\0")[0].decode("latin-1")
            ng, mw, mh, ax, ay = struct.unpack_from("<HHHII", b, off + 32)
            off += 46
            if is_char and ng % 16 != 0:
                char_non16.append((rel, oi, name, ng))

            actual_mw = actual_mh = 0
            for gi in range(ng):
                nf, unk, px, py, gflags = struct.unpack_from("<HHIIH", b, off)
                off += 14
                if is_char:
                    char_anim_ids[rel].add(gflags)
                else:
                    nonchar_groups.append((rel, name, gi, nf, unk, px, py, gflags))

                if unk != nf - 1:
                    unk_patterns[(nf, unk)] += 1
                    if len(unk_samples) < 25:
                        unk_samples.append((rel, name, gi, nf, unk, gflags))

                for fi in range(nf):
                    fid, dur_u32, fx, fy, fflags = struct.unpack_from("<IIHHH", b, off)
                    dur_lo, dur_hi = struct.unpack_from("<Hh", b, off + 4)
                    off += 14
                    ref_fids.add(fid)
                    bw, bh, _, _, bpal = bank_frames[fid]
                    actual_mw = max(actual_mw, bw)
                    actual_mh = max(actual_mh, bh)
                    if dur_hi != 0:
                        dur_hi_lo[(dur_lo, dur_hi)] += 1
                        if len(dur_samples_by_file[rel]) < 3:
                            dur_samples_by_file[rel].append((name, gi, fi, dur_lo, dur_hi, hex(dur_u32), fflags))

            if (mw, mh) != (actual_mw, actual_mh):
                max_wh_diffs[(actual_mw - mw, actual_mh - mh)] += 1

    print("=== unk != frame_count - 1 ===")
    print("Top (nf, unk) mismatches:", unk_patterns.most_common(20))
    print("Samples:")
    for s in unk_samples[:20]:
        print(" ", s)

    print("\n=== duration_ticks high 16 bits != 0 ===")
    print("Total frames with dur_hi != 0:", sum(dur_hi_lo.values()))
    print("Top (dur_lo, dur_hi):", dur_hi_lo.most_common(25))
    print("Files with dur_hi != 0:", len(dur_samples_by_file))
    for k in sorted(dur_samples_by_file)[:10]:
        print(" ", k, dur_samples_by_file[k])

    print("\n=== max_w/h vs max(bank frame w/h) diffs (actual - mw, actual - mh) ===")
    print(dict(max_wh_diffs))

    print("\n=== Character files with ng % 16 != 0 ===")
    for x in char_non16:
        print(" ", x)

    print("\n=== Character anim_ids summary (files where anim_ids != 0..N-1) ===")
    for rel, aids in sorted(char_anim_ids.items()):
        sa = sorted(aids)
        if sa != list(range(len(sa))):
            print(" ", rel, sa[:20], f"(count={len(sa)})")

    print("\n=== Non-character .rhs summary ===")
    by_f = Counter(x[0] for x in nonchar_groups)
    print("Non-char files:", dict(by_f))
    for x in nonchar_groups[:15]:
        print(" ", x)

    unref = [i for i in range(len(bank_frames)) if i not in ref_fids]
    print(f"\n=== Unreferenced bank frames: {len(unref)} ===")
    unref_raw = [i for i in unref if bank_frames[i][4] == 0xFFFF]
    print("  raw:", len(unref_raw), "paletted:", len(unref) - len(unref_raw))
    print("  sample unref:", [(i, bank_frames[i]) for i in unref[:20]])


if __name__ == "__main__":
    main()
