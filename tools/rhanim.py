#!/usr/bin/env python3
"""Animation tables of .rhs character files, as the engine builds them.

Game.exe evidence (see notes/animation.md):
  * FUN_005bf160 (RHSpriteScriptor.cpp) allocates a 283-entry (0x11b) u16 table per sprite, filled with 0xFFFF,
    and FUN_005bfef0 fills table[group.anim_id] = index of the FIRST group with that anim_id.
  * Playing action/animation A with facing d uses group table[A] + d (FUN_005b8050: sprite+0x184).
    table[A] == 0xFFFF -> "Trying to play non-existing animation %i of sprite %s".
  * Per group: unk = key ("action") frame; per frame: duration = extra ticks (shown duration+1 ticks of 40 ms),
    extra = movement step in pixels when the frame starts (abs value used), flags = SFX id of the frame.

Usage:
    rhanim.py table FILE.rhs [--object N]           anim_id -> first group, directions, frames, ticks, step
    rhanim.py sheet FILE.rhs -o OUT.png [--dir 8] [--ids 0:283] [--frames 12]
                                                    one row per existing anim id (facing --dir)
    rhanim.py ids [DIR]                              which anim ids exist in which Characters/*.rhs
"""
import argparse
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rhsprites import SpriteBank, contact_sheet, read_rhs, write_png_rgba  # noqa: E402

TABLE_SIZE = 0x11B  # 283
TICK_MS = 40

# anim id -> (name, confidence, evidence). confidence: "binary" = from Game.exe code paths,
# "data" = from mission/script usage, "visual" = from looking at the frames (tools/rhanim.py sheet).
NAMES = {
    0: ("idle_rest", "binary+visual", "FUN_00464b20 case 0 plays 0 then switches the order to 1 (and 1 back to 0); weapon planted"),
    1: ("idle_rest_2", "binary+visual", "alternates with 0 (FUN_00464b20 case 1)"),
    2: ("rest_to_ready", "visual", "weapon lifted from the ground; ends in posture 1"),
    3: ("stand", "data+visual", "most common initial action of SCOT/TOTO/OILE/BORG (2,500+ actors); weapon ready, loops"),
    4: ("ready_to_rest", "visual", "weapon put down"),
    5: ("walk_start", "binary+visual", "2 frames, move mode 5 (FUN_005b86b0); ends in posture 1"),
    6: ("walk", "binary", "RecordMove style 0/2 -> 6 (0x5740b0); 22 frames, 4 px/tick"),
    7: ("walk_2", "visual", "12-frame walk cycle, 5 px/tick; purpose unknown (FUN_00464b20 case 7 moves with order speed)"),
    8: ("walk_stop", "binary+visual", "2 frames, mode 5, ends in posture 1"),
    9: ("run_start", "binary+visual", "2 frames, mode 5"),
    10: ("run", "binary", "RecordMove style 1/3 -> 10 (0x5740b0); 16 frames, 7 px/tick"),
    11: ("run_stop", "visual", "mode 5, ends in posture 1"),
    12: ("run_stop_2", "visual", "mode 5, ends in posture 1"),
    13: ("crouch_down", "binary+visual", "FUN_00464b20 case 0xd sets posture 10 when done"),
    14: ("crouch_idle", "data+visual", "initial action of 6 SCOT heroes; PCs only"),
    15: ("crouch_walk_start", "binary+visual", "mode 5, posture 10"),
    16: ("crouch_walk", "visual", "sneaking cycle, 14 frames"),
    17: ("crouch_walk_stop", "binary+visual", "posture 10"),
    18: ("stand_up", "binary+visual", "case 0x12: posture 1 when done"),
    19: ("ladder_mount", "binary+visual", "case 0x13: posture 5 (climbing); only climbing heroes have 19..24"),
    20: ("climb_up", "binary+visual", "action 0x12a plays anim 0x14 in mode 2 (frame per tick)"),
    21: ("climb_down", "binary+visual", "action 0x12b plays anim 0x15 in mode 2"),
    22: ("ladder_exit_top", "binary+visual", "case 0x16: posture 10 or 1"),
    23: ("ladder_exit_bottom", "binary+visual", "case 0x17: posture 1"),
    24: ("ladder_mount_top", "binary+visual", "case 0x18: posture 5"),
    35: ("guard_loop", "binary+visual", "played in mode 2 by action 0x128; shield/weapon raised"),
    38: ("guard_loop_2", "binary+visual", "played in mode 2 by action 0x129"),
    40: ("hit_stagger", "visual", ""),
    41: ("fall_forward", "visual", "collapses face down"),
    44: ("fall_backward", "visual", "knocked onto the back"),
    45: ("lying_dead", "data+visual", "1 frame; initial action of 11 actors"),
    47: ("lying_face_down", "data+visual", "1 frame; initial action of 57 actors"),
    48: ("lying_on_back", "data+visual", "1 frame"),
    49: ("get_up", "visual", "from lying on the back"),
    118: ("carried_body", "visual", "body over a shoulder (118..121, 178, 179 similar)"),
    133: ("lying_unconscious", "visual", "lying, small loop (breathing)"),
    158: ("kneel_down", "visual", "scripts play 158..160 (RecordPlayAnim*)"),
    159: ("kneeling", "data+visual", "initial action of 94 actors"),
    160: ("kneel_stand_up", "visual", ""),
}


def anim_table(obj):
    """anim_id -> (first group index, number of consecutive groups with that id)."""
    table = {}
    groups = obj["groups"]
    for gi, g in enumerate(groups):
        aid = g["flags"]  # rhsprites.py calls the group anim_id 'flags'
        if aid not in table:
            n = 0
            while gi + n < len(groups) and groups[gi + n]["flags"] == aid:
                n += 1
            table[aid] = (gi, n)
    return table


def group_info(g):
    frames = g["frames"]
    ticks = sum(f[1] + 1 for f in frames)
    step = sum(abs(f[5]) for f in frames)
    sfx = sorted({f[4] for f in frames if f[4]})
    return len(frames), ticks, step, g["unk"], sfx


def write_json(char_dir: Path, out: Path):
    import json
    files, anims = {}, defaultdict(dict)
    for p in sorted(char_dir.glob("*.rhs")):
        obj = read_rhs(p)[0]
        t = anim_table(obj)
        files[p.stem] = sorted(t)
        for aid, (gi, n) in t.items():
            nf, ticks, step, key, sfx = group_info(obj["groups"][gi])
            anims[aid][p.stem] = {"first_group": gi, "directions": n, "frames": nf, "ticks": ticks,
                                  "step_px": step, "key_frame": key, "sfx": sfx}
    doc = {
        "about": "Animation/action ids of Robin Hood: The Legend of Sherwood (Game.exe evidence in notes/animation.md). "
                 "Action id == .rhs group anim_id; group played = first group with that anim_id + facing (0..15).",
        "tick_ms": TICK_MS,
        "frame_ticks": "duration + 1",
        "table_size": TABLE_SIZE,
        "facing": {"vector": "(sin(d*22.5deg), -cos(d*22.5deg) * 0.5736) on screen, 0 = up, clockwise",
                   "from_vector": "round(atan2(dx * 0.5736, -dy) / 22.5deg) mod 16"},
        "scot_last_hero": {"1": "Friar Tuck", "2": "LadyMarian", "3": "LittleJohn", "4": "RobinHood|RobinTown",
                           "5": "Stuteley", "6": "WillScarlet", "0": "chosen team member"},
        "anims": {},
        "files": files,
    }
    for aid in sorted(anims):
        name, conf, ev = NAMES.get(aid, (None, None, None))
        per = anims[aid]
        ref = next((per[k] for k in ("RobinHood", "Soldier A00", "Guard A00") if k in per), next(iter(per.values())))
        doc["anims"][str(aid)] = {"name": name, "confidence": conf, "evidence": ev,
                                  "used_by": sorted(per), "example": ref}
    out.write_text(json.dumps(doc, indent=1) + "\n")
    print(f"wrote {out}: {len(doc['anims'])} anim ids, {sum(1 for v in doc['anims'].values() if v['name'])} named")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("table")
    p.add_argument("file", type=Path)
    p.add_argument("--object", type=int, default=0)
    p = sub.add_parser("sheet")
    p.add_argument("file", type=Path)
    p.add_argument("--object", type=int, default=0)
    p.add_argument("--dir", type=int, default=8)
    p.add_argument("--ids", default="0:283")
    p.add_argument("--frames", type=int, default=12)
    p.add_argument("--scale", type=int, default=1)
    p.add_argument("-o", "--out", type=Path, required=True)
    p = sub.add_parser("json", help="write anim_table.json (groups and example frames per id; meanings: notes/anim-ids.md)")
    p.add_argument("-o", "--out", type=Path, default=Path("anim_table.json"))
    p.add_argument("--dir", type=Path, default=Path("game/DATA/Characters"))
    p = sub.add_parser("ids")
    p.add_argument("dir", type=Path, nargs="?", default=Path("game/DATA/Characters"))
    a = ap.parse_args()

    if a.cmd == "table":
        obj = read_rhs(a.file)[a.object]
        for aid, (gi, n) in sorted(anim_table(obj).items()):
            nf, ticks, step, unk, sfx = group_info(obj["groups"][gi])
            print(f"anim {aid:3d}: group {gi:4d} dirs {n:2d} frames {nf:2d} ticks {ticks:3d} "
                  f"({ticks * TICK_MS} ms) step {step:3d} key {unk:2d} sfx {sfx}")
    elif a.cmd == "sheet":
        obj = read_rhs(a.file)[a.object]
        table = anim_table(obj)
        lo, hi = (int(x) for x in a.ids.split(":"))
        rows, ids = [], []
        for aid in range(lo, hi):
            if aid in table:
                gi, n = table[aid]
                rows.append(gi + (a.dir if a.dir < n else 0))
                ids.append(aid)
        bank = SpriteBank(Path("game/DATA"))
        res = contact_sheet(bank, obj, rows, a.frames, a.scale)
        if res:
            write_png_rgba(a.out, *res)
        print("rows:", " ".join(map(str, ids)))
    elif a.cmd == "json":
        write_json(a.dir, a.out)
    else:
        where = defaultdict(list)
        for p in sorted(a.dir.glob("*.rhs")):
            for obj in read_rhs(p):
                for aid, (_gi, n) in anim_table(obj).items():
                    where[aid].append(f"{p.stem}({n})")
        for aid in sorted(where):
            w = where[aid]
            print(f"{aid:3d} [{len(w):3d}] {' '.join(w[:8])}{' ...' if len(w) > 8 else ''}")


if __name__ == "__main__":
    main()
