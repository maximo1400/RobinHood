#!/usr/bin/env python3
"""Check Tac03/Tac21 BOOM vs GULP zones and H03/H07/S05 #218 actors."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "review/round4-scripts"))
import rhlevel
from check_scripts_runtime import build_world, chunks_dict, LV, RHPS

for m in ["Tac03_FoC_MP", "Tac21_FoB_EC"]:
    rhm = chunks_dict(LV / f"{m}.rhm")
    rhp = chunks_dict(RHPS[f"{rhm['FOOT']['level'].lower()}.rhp"])
    print(f"=== {m} ===")
    for sub in rhm["BOYZ"]:
        if sub["tag"] == "BOOM":
            for a in sub["data"]:
                print(f"  BOOM {a.get('script')} pos=({a['x']},{a['y']}) area={a['area']} layer={a['layer']}")
    for zi, z in enumerate(rhm["GULP"]["sectors"]):
        print(f"  ZONE[{zi}] {z.get('script')} id={z['id']} layer={z['layer']} poly={z['poly'][:3]}")

print("\n=== #218 actors path check ===")
for m, pairs in [
    ("H03_Der_MK", [(23,24),(23,25),(23,27),(23,26),(23,64),(23,65)]),
    ("H07_Not_MK", [(66,68),(120,121),(120,122)]),
    ("S05_Yrk_EC", [(104,106),(104,107),(104,109),(104,110),(104,111),(104,112)]),
]:
    _, _, ents, _ = build_world(m)
    print(f"Mission {m}:")
    for s, c in pairs:
        print(f"  sub[{s}]={ents[s][0]} {ents[s][1]} path={ents[s][2].get('path')} squad={ents[s][2].get('squad')} -> chief[{c}]={ents[c][0]} {ents[c][1]} path={ents[c][2].get('path')} squad={ents[c][2].get('squad')}")
