#!/usr/bin/env python3
"""Investigate area index space, sight_area, CAVE vs FARM, and Sherwood.scb."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
import check_levels as cl

prof = cl.parse_profile()
levels = {f.stem.lower(): cl.parse_rhp(f) for f in sorted(cl.LEVELS.glob("*.rhp"))}

print("=== Level chunk & STAT/WOAW/FARM counts ===")
for lname, lv in sorted(levels.items()):
    layers = lv["STAT"]["layers"]
    n_areas = sum(len(l) for l in layers)
    n_holes = sum(len(a["holes"]) for l in layers for a in l)
    # Also check STAT graph B-blocks!
    graph = lv["STAT"]["graph"]
    n_g_areas = sum(len(la) for la in graph)
    n_g_bs = sum(len(ar) for la in graph for ar in la)
    n_g_nodes = sum(len(bs) for la in graph for ar in la for bs in ar)
    n_farm_all = len(lv["FARM"])
    n_farm_bldg = sum(1 for b in lv["FARM"] if b["kind"] != 0)
    print(f"{lname:14s}: layers={len(layers):2d} stat_areas={n_areas:3d} holes={n_holes:3d} "
          f"g_areas={n_g_areas:3d} g_bs={n_g_bs:3d} g_nodes={n_g_nodes:4d} "
          f"woaw_areas={len(lv['WOAW']['areas']):3d} woaw_obs={len(lv['WOAW']['obstacles']):3d} "
          f"face={len(lv['FACE']):3d} farm={n_farm_all:2d}(bldg={n_farm_bldg:2d})")

print("\n=== Check CAVE vs FARM(kind!=0) across all 39 missions ===")
for mf in sorted(cl.LEVELS.glob("*.rhm")):
    m = cl.parse_rhm(mf, prof)
    lv = levels[m["FOOT"]["level"].lower()]
    n_bldg = sum(1 for b in lv["FARM"] if b["kind"] != 0)
    cave = m["CAVE"]
    if len(cave) != n_bldg:
        print(f"  MISMATCH {mf.name}: len(CAVE)={len(cave)} vs FARM(kind!=0)={n_bldg} (total FARM={len(lv['FARM'])})")
print("CAVE vs FARM(kind!=0) check done.")

print("\n=== Check CAVE actor indices in H01_Lin_VL.rhm and H07_Not_MK.rhm ===")
for mname in ["H01_Lin_VL.rhm", "H07_Not_MK.rhm", "H04_Lei_VL.rhm", "S04_Der_EC.rhm"]:
    m = cl.parse_rhm(cl.LEVELS / mname, prof)
    bz = m["BOYZ"]
    print(f"  {mname}: SCOT={len(bz.get('SCOT',[]))} OILE={len(bz.get('OILE',[]))} "
          f"TOTO={len(bz.get('TOTO',[]))} BORG={len(bz.get('BORG',[]))} BOOM={len(bz.get('BOOM',[]))} "
          f"SKRO={len(m['SKRO'])} TING={len(m['TING'])} "
          f"total_boyg={sum(len(bz.get(k,[])) for k in ('SCOT','OILE','TOTO','BORG','BOOM'))}")
    nonempty = [(i, c["actors"], c["flag"]) for i, c in enumerate(m["CAVE"]) if c["actors"]]
    print(f"    nonempty CAVE entries ({len(nonempty)}): {nonempty[:10]}")

print("\n=== Check STAT area IDs and B-blocks in Croisement02 and lincoln ===")
for lname in ["croisement02", "lincoln"]:
    lv = levels[lname]
    print(f"  {lname}:")
    for li, layer in enumerate(lv["STAT"]["layers"]):
        ids = [a["id"] for a in layer]
        bs = [len(lv["STAT"]["graph"][li][ai]) for ai in range(len(layer))]
        print(f"    layer {li}: n_areas={len(layer)}, ids={ids}, graph_B_counts={bs}")

print("\n=== Check area index vs cumulative graph B-blocks or something else! ===")
for mname in ["Emb02_FoC_MK.rhm", "H01_Lin_VL.rhm", "H02_Not_EC.rhm"]:
    m = cl.parse_rhm(cl.LEVELS / mname, prof)
    lv = levels[m["FOOT"]["level"].lower()]
    # Build mapping of STAT areas and B-blocks
    # Wait: what is total B-blocks per layer? And what are WOAW area indices?
    print(f"  {mname} ({m['FOOT']['level']}):")
    print(f"    WOAW.areas[:30] = {lv['WOAW']['areas'][:30]}")
    for sub in ["SCOT", "BORG", "OILE"]:
        for i, rec in enumerate(m["BOYZ"].get(sub, [])[:5]):
            print(f"    {sub}[{i}]: x={rec['x']}, y={rec['y']}, area={rec['area']}, layer={rec['layer']}, sight_area={rec['sight_area']}")
