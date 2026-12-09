#!/usr/bin/env python3
"""Check AddAsSubordinate arg0/arg1 in soldier missions and Tac03/Tac21 BOOM inside sectors."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "review/round4-scripts"))
import rhlevel, rhscript
from check_scripts_runtime import build_world, chunks_dict, LV, RHPS

for m in ["H01_Lin_VL", "H04_Lei_VL", "H10_Yor_VL", "S01_Not_VL", "Emb01_FoA_EC", "Emb02_FoC_MK"]:
    _, _, ents, _ = build_world(m)
    sc = rhscript.Script(str(LV / f"{m}.scb"))
    for cls in sc.classes:
        regs = {}
        np = []
        last = None
        for qi, q in enumerate(cls.quads):
            if q.op == 0x13: regs[q.a] = ("c", q.c32)
            elif q.op == 0x11: regs[q.a] = regs.get(q.b)
            elif q.op == 0x0b: np.append(regs.get(q.a))
            elif q.op == 0x0c:
                idx = q.u32a
                if idx == 3 and len(np) == 1 and np[0] and np[0][0] == "c":
                    last = ("a", np[0][1])
                else:
                    last = None
                if idx == 218 and len(np) == 2 and np[0] and np[1] and np[0][0] == "a" and np[1][0] == "a":
                    i0, i1 = np[0][1], np[1][1]
                    e0, e1 = ents[i0], ents[i1]
                    p0, p1 = e0[2].get("path"), e1[2].get("path")
                    sq0, sq1 = e0[2].get("squad"), e1[2].get("squad")
                    print(f"{m:14}@{qi:<4}: a0[{i0}]={e0[1]} path={p0} squad={sq0} | a1[{i1}]={e1[1]} path={p1} squad={sq1}")
                np.clear()
            elif q.op == 0x0d:
                regs[q.a] = last
                last = None
            elif q.op not in (0x01,):
                if q.op in (0x03, 0x08, 0x0a, 0x12, 0x14, 0x15) or q.op >= 0x19:
                    regs[q.a] = None


def in_poly(poly, x, y):
    inside = False
    n = len(poly)
    for i in range(n):
        ax, ay = poly[i]
        bx, by = poly[(i - 1) % n]
        if (ay > y) != (by > y) and x < (bx - ax) * (y - ay) / (by - ay) + ax:
            inside = not inside
    return inside


print("\n=== Tac03 / Tac21 BOOM inside GULP sectors ===")
for m in ["Tac03_FoC_MP", "Tac21_FoB_EC"]:
    rhp, rhm, ents, locs = build_world(m)
    stat_areas = []
    for l in rhp["STAT"]["layers"]:
        for a in l:
            stat_areas.append(a)
            for _ in a["holes"]:
                stat_areas.append(None)
    print(f"Mission {m}:")
    for ei, e in enumerate(ents):
        if e[0] != "Target":
            continue
        a = e[2]
        for zi, z in enumerate(rhm["GULP"]["sectors"]):
            if in_poly(z["poly"], a["x"], a["y"]):
                area_id = stat_areas[a["area"]]["id"] if 0 <= a["area"] < len(stat_areas) and stat_areas[a["area"]] else None
                print(f"  BOOM[{ei}] {e[1]} pos=({a['x']},{a['y']}) layer={a['layer']} area={a['area']}(id={area_id}) inside ZONE[{zi}] {z.get('script')} layer={z['layer']} id={z['id']}")
