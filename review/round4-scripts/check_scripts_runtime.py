#!/usr/bin/env python3
"""Independent verification of Round 4 script-runtime claims across all 39 missions."""
import json
import struct
import sys
from pathlib import Path
from collections import Counter, defaultdict

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
import rhlevel
import rhscript

GAME = (Path(__file__).resolve().parents[2] / "game")
LV = GAME / "DATA" / "Levels"
TEXT_DIR = GAME / "DATA" / "Text"
RHPS = {p.name.lower(): p for p in LV.glob("*.rhp")}
PROF = rhlevel.profile_for(LV / "H01_Lin_VL.rhm")
NATIVES = {n["index"]: n for n in json.loads((Path(__file__).resolve().parents[2] / "notes/natives.json").read_text())["natives"]}


RHMS = {p.stem.lower(): p for p in LV.glob("*.rhm")}


def chunks_dict(path):
    res, _ = rhlevel.parse_file(path)
    return {c: v["data"] for c, v in res["chunks"].items()}


def parse_red(path):
    d = path.read_bytes()
    o = 0
    def u32():
        nonlocal o
        v = struct.unpack_from("<I", d, o)[0]
        o += 4
        return v
    title = u32()
    pic = u32()
    nd = u32()
    dlgs = []
    for _ in range(nd):
        tid, wid, ns = u32(), u32(), u32()
        sp = [u32() for _ in range(ns)]
        dlgs.append((tid, wid, sp))
    nh = u32()
    htid = u32()
    hpics = [u32() for _ in range(nh)]
    nv, vtid = u32(), u32()
    ndf, dftid = u32(), u32()
    no, otid = u32(), u32()
    assert o == len(d), f"{path}: {o} != {len(d)}"
    return {
        "title": title, "pic": pic, "dialogs": dlgs,
        "n_hints": nh, "hints_tid": htid, "hint_pics": hpics,
        "n_victory": nv, "n_defeat": ndf, "n_objectives": no,
    }


MISSION_TO_RED = {
    "str01": "aa", "str02": "ab", "str03": "ac",
    "emb01": "ea", "emb02": "eb", "emb03": "ec", "emb04": "ed", "emb05": "ee",
    "emb06": "ef", "emb07": "eg", "emb08": "eh", "emb09": "ei", "embtut": "ez",
    "h01": "ha", "h02": "hb", "h03": "hc", "h04": "hd", "h05": "he",
    "h07": "hf", "h09": "hg", "h10": "hh", "h12": "hi",
    "sherwood": "hq", "sherwoodoutro": "vo",
    "s01": "sa", "s02": "sb", "s03": "sc", "s04": "sd", "s05": "se",
    "tac01": "ta", "tac02": "tb", "tac03": "tc", "tac04": "td", "tac05": "te",
    "tac06": "tf", "tac17": "tq", "tac18": "tr", "tac19": "ts", "tac21": "tu",
}


def build_world(mstem):
    rhm_path = RHMS[mstem.lower()]
    rhm = chunks_dict(rhm_path)
    lvname = rhm["FOOT"]["level"]
    rhp_path = RHPS[f"{lvname.lower()}.rhp"]
    rhp = chunks_dict(rhp_path)

    ents = []
    for e in rhp["FLIM"]:
        ents.append(("Element", e["object"], e))
    for p in rhp["TUPO"]:
        ents.append(("Patch", p["element"]["object"], p))
    for p in rhm["POUF"]:
        ents.append(("Patch", p["element"]["object"], p))
    for sub in rhm["BOYZ"]:
        tag, items = sub["tag"], sub["data"]
        if tag in ("SCOT", "MEOW"):
            continue
        kind = {"OILE": "Civilian", "TOTO": "Pc", "BORG": "Soldier", "BOOM": "Target"}[tag]
        for a in items:
            nm = a.get("script") or a.get("object") or ""
            if tag == "OILE":
                c = PROF.civilians[a["type"]]
                nm = f"{nm} ({c['code']} {c['label']})"
            elif tag == "BORG":
                s = PROF.soldiers[a["type"]]
                nm = f"{nm} ({s['code']} {s['label']})"
            elif tag == "TOTO":
                p = PROF.pcs[a["type"]]
                nm = f"{nm} ({p['code']} {p['rhs']})"
            elif tag == "BOOM":
                nm = f"{nm} ({a['rhs']}/{a['object']})"
            ents.append((kind, nm.strip(), a))
    for b in rhm["ZORG"]:
        ents.append(("Bonus", f"type={b['type']}", b))
    for s in rhm["SKRO"]:
        ents.append(("Scroll", s.get("script") or "", s))
    for t in rhm["TING"]:
        ents.append(("Cart", "cart", t))
    for sub in rhm["BOYZ"]:
        if sub["tag"] == "SCOT":
            for h in sub["data"]:
                ents.append(("Hero", h.get("script") or "", h))

    locs = [("Point", p) for p in rhm["GULP"]["points"]] + [("Sector", s) for s in rhm["GULP"]["sectors"]]
    return rhp, rhm, ents, locs


def kind_matches(ekind, argkind):
    if argkind == "pc":
        return ekind in ("Pc", "Hero")
    if argkind == "npc":
        return ekind in ("Civilian", "Soldier")
    if argkind == "soldier":
        return ekind == "Soldier"
    if argkind == "human":
        return ekind in ("Civilian", "Pc", "Soldier", "Hero")
    if argkind == "scroll":
        return ekind == "Scroll"
    if argkind == "target":
        return ekind == "Target"
    if argkind == "anim":
        return ekind in ("Element", "Patch")
    if argkind in ("actor", "object"):
        return True
    return True


def main():
    static_mismatches = []
    static_checked = 0
    oob_actors = []
    oob_locs = []
    oob_patches = []
    oob_gates = []
    oob_paths = []
    loc_zone_mismatches = []
    sub_218_calls = []
    popup_stats = []
    dialog_stats = []
    obj_stats = []
    speak_stats = []

    for scb_path in sorted(LV.glob("*.scb")):
        m = scb_path.stem
        rhp, rhm, ents, locs = build_world(m)
        n_patches = len(rhp["TUPO"]) + len(rhm["POUF"])
        n_gates = sum(len(b["doors"]) for b in rhp["FARM"])
        n_paths = len(rhm["RAIL"])

        sc = rhscript.Script(str(scb_path))

        # Per-mission text/popup/dialog/obj tracking
        popups = set()
        dialogs = set()
        objs = set()
        speaks = set()

        for cls in sc.classes:
            regs = {}  # operand -> tag
            nparams = []
            last_ret = None
            for qi, q in enumerate(cls.quads):
                op = q.op
                if op == 0x01:  # NOP
                    continue
                elif op == 0x03:  # BEGINFUNC
                    regs.clear()
                    nparams.clear()
                    last_ret = None
                elif op == 0x13:  # LDI
                    regs[q.a] = ("const", q.c32)
                elif op == 0x11:  # MOVI
                    regs[q.a] = regs.get(q.b)
                elif op == 0x0b:  # NATIVEPARAM
                    nparams.append(regs.get(q.a))
                elif op == 0x0c:  # NATIVECALL
                    idx = q.u32a
                    nat = NATIVES[idx]
                    args = nat["args"]

                    # Check index-lookup natives with const args
                    if len(nparams) == 1 and nparams[0] and nparams[0][0] == "const":
                        val = nparams[0][1]
                        if idx == 3:
                            if val != -1 and not (0 <= val < len(ents)):
                                oob_actors.append((m, cls.name, qi, val, len(ents)))
                            last_ret = ("actor", val)
                        elif idx == 6:
                            if val != -1 and not (0 <= val < len(locs)):
                                oob_locs.append((m, cls.name, qi, val, len(locs)))
                            last_ret = ("loc", val)
                        elif idx == 5:
                            if val != -1 and not (0 <= val < n_patches):
                                oob_patches.append((m, cls.name, qi, val, n_patches))
                            last_ret = ("patch", val)
                        elif idx == 4:
                            if val != -1 and not (0 <= val < n_gates):
                                oob_gates.append((m, cls.name, qi, val, n_gates))
                            last_ret = ("gate", val)
                        elif idx == 9:
                            if val != -1 and not (0 <= val < n_paths):
                                oob_paths.append((m, cls.name, qi, val, n_paths))
                            last_ret = ("path", val)
                        else:
                            last_ret = None
                    else:
                        last_ret = None

                    # Check typed handle arguments
                    for ai, (ak, pv) in enumerate(zip(args, nparams)):
                        if not pv:
                            continue
                        if pv[0] == "actor" and pv[1] != -1:
                            aidx = pv[1]
                            if 0 <= aidx < len(ents):
                                ekind = ents[aidx][0]
                                if ak in ("pc", "npc", "soldier", "human", "scroll", "target", "anim", "actor", "object"):
                                    static_checked += 1
                                    if not kind_matches(ekind, ak):
                                        static_mismatches.append((m, cls.name, qi, idx, nat["name"], ai, ak, aidx, ekind, ents[aidx][1]))
                                if idx == 218:
                                    sub_218_calls.append((m, cls.name, qi, ai, aidx, ekind, ents[aidx][1]))
                        elif pv[0] == "loc" and pv[1] != -1:
                            lidx = pv[1]
                            if 0 <= lidx < len(locs) and ak == "zone":
                                if locs[lidx][0] != "Sector":
                                    loc_zone_mismatches.append((m, cls.name, qi, idx, nat["name"], lidx, locs[lidx][0]))

                    # Collect popup/dialog/objective/speak const IDs
                    if idx in (202, 203) and len(nparams) >= 1 and nparams[0] and nparams[0][0] == "const":
                        popups.add(nparams[0][1])
                    elif idx == 41 and len(nparams) >= 1 and nparams[0] and nparams[0][0] == "const":
                        dialogs.add(nparams[0][1])
                    elif idx in (26, 27) and len(nparams) >= 1 and nparams[0] and nparams[0][0] == "const":
                        objs.add(nparams[0][1])
                    elif idx in (62, 69) and len(nparams) >= 2 and nparams[1] and nparams[1][0] == "const":
                        speaks.add((idx, nparams[1][1]))

                    nparams.clear()
                elif op == 0x0d:  # NATIVEGETRETURN
                    regs[q.a] = last_ret
                    last_ret = None
                elif op in (0x02, 0x08, 0x0a, 0x12, 0x14, 0x15, 0x16, 0x17, 0x18) or op >= 0x19:
                    if op in (0x08, 0x0a, 0x12, 0x14, 0x15, 0x16, 0x17, 0x18) or op >= 0x19:
                        regs[q.a] = None

        prefix = m.split("_")[0].lower()
        code = MISSION_TO_RED.get(prefix)
        red = parse_red(TEXT_DIR / f"RHLevel{code.upper()}.red") if code else None
        popup_stats.append((m, code, sorted(popups), red["n_hints"] if red else None))
        dialog_stats.append((m, code, sorted(dialogs), len(red["dialogs"]) if red else None))
        obj_stats.append((m, code, sorted(objs), red["n_objectives"] if red else None))
        if speaks:
            speak_stats.append((m, sorted(speaks)))

    print(f"Static typed-actor checks: {static_checked}, mismatches: {len(static_mismatches)}")
    by_nat = Counter((x[3], x[4], x[6], x[8]) for x in static_mismatches)
    for k, cnt in by_nat.most_common():
        print(f"  Mismatch {k}: {cnt}x")
    for x in static_mismatches:
        if x[3] != 218:
            print("  Non-218 mismatch:", x)

    print(f"\nOOB GetActor: {len(oob_actors)} {oob_actors[:5]}")
    print(f"OOB GetLocation: {len(oob_locs)} {oob_locs[:5]}")
    print(f"OOB GetPatch: {len(oob_patches)} {oob_patches[:5]}")
    print(f"OOB GetGate: {len(oob_gates)} {oob_gates[:5]}")
    print(f"OOB GetPath: {len(oob_paths)} {oob_paths[:5]}")
    print(f"Location-instead-of-Zone mismatches: {len(loc_zone_mismatches)} {loc_zone_mismatches[:5]}")

    print("\n=== #218 AddAsSubordinate static calls (non-Soldier args) ===")
    by_pair = Counter()
    for scb_path in sorted(LV.glob("*.scb")):
        pass
    for item in sub_218_calls:
        if item[5] != "Soldier":
            print(" ", item)

    print("\n=== Popup IDs vs .red hint count ===")
    bad_popups = []
    for m, code, pops, nh in popup_stats:
        if pops:
            max_p = max(pops)
            min_p = min(pops)
            ok = (nh is not None and min_p >= 0 and max_p < nh)
            if not ok:
                bad_popups.append((m, code, pops, nh))
            print(f"  {m:16} red={code} hints={nh} popups={pops} {'OK' if ok else 'OUT OF RANGE!'}")
    print(f"Total missions with popups: {sum(1 for x in popup_stats if x[2])}, out-of-range: {len(bad_popups)}")

    print("\n=== Dialog IDs vs .red dialog count ===")
    for m, code, dlgs, nd in dialog_stats:
        if dlgs:
            ok = (nd is not None and min(dlgs) >= 0 and max(dlgs) < nd)
            print(f"  {m:16} red={code} ndlgs={nd} dlgs={dlgs} {'OK' if ok else 'OOB!'}")

    print("\n=== Objective IDs vs .red objective count ===")
    bad_objs = []
    for m, code, obs, no in obj_stats:
        if obs:
            ok = (no is not None and min(obs) >= 0 and max(obs) < no)
            if not ok:
                bad_objs.append((m, code, obs, no))
    print(f"Missions with objectives: {sum(1 for x in obj_stats if x[2])}, OOB: {len(bad_objs)} {bad_objs}")

    print("\n=== Speak / SpeakPC text IDs ===")
    for m, sp in speak_stats:
        print(f"  {m:16}: {sp[:10]}{'...' if len(sp)>10 else ''} (max={max(x[1] for x in sp)})")


if __name__ == "__main__":
    main()
