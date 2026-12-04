#!/usr/bin/env python3
"""Check specific discrepancies and full-roster animation/actor coverage."""
import struct
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path("/home/max/Projects/RobinHood")
GAME = ROOT / "game"
sys.path.insert(0, str(ROOT / "tools"))
import rhlevel
import rhsprites
import rhscript


def main():
    prof_data = (GAME / "DATA/Configuration/profile.cpf").read_bytes()
    prof = rhlevel.Profile(GAME / "DATA/Configuration/profile.cpf")
    rhm_files = sorted((GAME / "DATA/Levels").glob("*.rhm"))

    # 1. Check soldier & civilian type indices used across all 39 missions
    sd_types = Counter()
    civ_types = Counter()
    pc_types = Counter()
    tot_opts = 0
    tot_wps_with_prog = 0
    tot_rail_wps = 0
    for p in rhm_files:
        d = p.read_bytes()
        _, _, chunks = rhlevel.read_container(d)
        rhlevel._CUR["profile"] = prof
        parsed = {}
        for tag, s, e, v in chunks:
            if tag in ("BOYZ", "RAIL", "TING", "SKRO"):
                parsed[tag] = rhlevel.PARSERS[tag](rhlevel.R(d, s, e), v)
        boyz = {sub["tag"]: sub.get("data", []) for sub in parsed["BOYZ"]}
        for a in boyz.get("BORG", []):
            sd_types[a["type"]] += 1
        for a in boyz.get("OILE", []):
            civ_types[a["type"]] += 1
        for a in boyz.get("TOTO", []):
            pc_types[a["type"]] += 1

        tings = parsed.get("TING", [])
        cart_rails = {tg["path"] for tg in tings}
        for ri, path in enumerate(parsed.get("RAIL", [])):
            for wp in path:
                tot_rail_wps += 1
                if not wp["is_script"] and wp["data"]:
                    tot_wps_with_prog += 1
                    prog = bytes.fromhex(wp["data"])
                    nb = struct.unpack_from("<H", prog, 0)[0]
                    for bi in range(nb):
                        cond, off = struct.unpack_from("<BH", prog, 2 + bi * 3)
                        n_opts = struct.unpack_from("<H", prog, off)[0]
                        if n_opts > 1:
                            tot_opts += n_opts

    print("Soldier indices >= 45 used in .rhm:", {k: (v, prof.soldiers[k]["rhs"]) for k, v in sorted(sd_types.items()) if k >= 45})
    print("Duplicate soldier rhs names in profile.cpf:")
    by_rhs = defaultdict(list)
    for idx, sd in enumerate(prof.soldiers):
        by_rhs[sd["rhs"].lower()].append((idx, sd["health"], sd["u48"]))
    for rhs, lst in sorted(by_rhs.items()):
        if len(lst) > 1:
            used = [(idx, sd_types[idx]) for idx, _, _ in lst]
            print(f"  {rhs:18s}: entries={lst}, used={used}")

    print(f"\nRAIL tot_wps={tot_rail_wps}, with_prog={tot_wps_with_prog}, sum(n_opts where n_opts>1)={tot_opts}")

    # 2. Check Sherwood.rhm SKRO and sherwood.scb
    sh_data = (GAME / "DATA/Levels/Sherwood.rhm").read_bytes()
    _, _, sh_chunks = rhlevel.read_container(sh_data)
    sh_skro = [rhlevel.PARSERS[tag](rhlevel.R(sh_data, s, e), v) for tag, s, e, v in sh_chunks if tag == "SKRO"][0]
    print(f"\nSherwood.rhm SKRO count={len(sh_skro)}, with_script={sum(1 for x in sh_skro if x['script'])}")
    print("  sample Sherwood SKRO scripts:", [x["script"] for x in sh_skro[:5]])
    scb = rhscript.Script(str(GAME / "DATA/Levels/sherwood.scb"))
    scb_classes = {c.name: [f.name for f in c.funcs] for c in scb.classes}
    matched = [x["script"] for x in sh_skro if x["script"] in scb_classes]
    print(f"  sherwood.scb classes matching Sherwood SKRO: {len(matched)}/{len(sh_skro)}, sample methods={scb_classes[matched[0]] if matched else None}")

    # 3. Check ALL 102 profile characters' .rhs for anims
    by_char = {}
    for cf in sorted((GAME / "DATA/Characters").glob("*.rhs")):
        objs = rhsprites.read_rhs(cf)
        if objs:
            by_char[cf.stem] = {g["flags"]: g for g in objs[0]["groups"]}
    # Check unique rhs in profile.cpf
    all_rhs = sorted(set([e["rhs"] for e in prof.pcs + prof.soldiers + prof.civilians]))
    print(f"\nUnique profile.cpf .rhs stems: {len(all_rhs)}")
    for cat, entries in [("PC", prof.pcs), ("SD", prof.soldiers), ("CV", prof.civilians)]:
        seen = set()
        print(f"  {cat} missing anims among key sets:")
        for e in entries:
            nm = e["rhs"]
            if nm in seen:
                continue
            seen.add(nm)
            a = by_char.get(nm, {})
            miss_carry_v = [x for x in (118, 119, 178) if x not in a]
            miss_ko = [x for x in (40, 41, 44, 49) if x not in a]
            miss_strikes = [x for x in range(67, 76) if x not in a]
            miss_punch = [123] if 123 not in a else []
            if miss_carry_v or miss_ko or (cat != "CV" and miss_strikes) or (cat == "PC" and miss_punch):
                print(f"    {nm:20s}: miss_carry_victim={miss_carry_v} miss_ko={miss_ko} miss_strikes={miss_strikes if cat!='CV' else 'n/a'} miss_punch={miss_punch if cat=='PC' else 'n/a'}")


if __name__ == "__main__":
    main()
