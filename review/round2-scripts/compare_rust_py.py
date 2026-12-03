#!/usr/bin/env python3
"""Compare engine Rust parsers against tools/rhlevel.py across all 9 levels, 39 missions, and profile.cpf."""
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path("/home/max/Projects/RobinHood")
sys.path.insert(0, str(ROOT / "tools"))
import rhlevel

LEVELS = ROOT / "game" / "DATA" / "Levels"
RUST_DIR = ROOT / "review" / "round2-scripts" / "rust_compare"


def main():
    p = subprocess.run(["cargo", "run", "--release", "--quiet"], cwd=RUST_DIR, capture_output=True, text=True)
    if p.returncode != 0:
        print("Rust build/run failed:\n", p.stderr)
        return 1
    rust = json.loads(p.stdout)

    prof = rhlevel.Profile(ROOT / "game" / "DATA" / "Configuration" / "profile.cpf")
    diffs = []

    # 1. Profile comparison
    rp = rust["profile"]
    if len(rp["pcs"]) != len(prof.pcs):
        diffs.append(f"profile pcs len: rust={len(rp['pcs'])} py={len(prof.pcs)}")
    else:
        for i, (r, py) in enumerate(zip(rp["pcs"], prof.pcs)):
            py_code = py["code"].rstrip("\0")
            if (r["rhs"], r["name_fr"], r["label"], r["code"], r["kind"]) != (py["rhs"], py["name_fr"], py["label"], py_code, py["hero"]):
                diffs.append(f"profile pc[{i}]: rust={r} py={py}")

    if len(rp["soldiers"]) != len(prof.soldiers):
        diffs.append(f"profile soldiers len: rust={len(rp['soldiers'])} py={len(prof.soldiers)}")
    else:
        for i, (r, py) in enumerate(zip(rp["soldiers"], prof.soldiers)):
            py_code = py["code"].rstrip("\0")
            if (r["rhs"], r["name_fr"], r["label"], r["code"]) != (py["rhs"], py["name_fr"], py["label"], py_code):
                diffs.append(f"profile soldier[{i}]: rust={r} py={py}")

    if len(rp["civilians"]) != len(prof.civilians):
        diffs.append(f"profile civilians len: rust={len(rp['civilians'])} py={len(prof.civilians)}")
    else:
        for i, (r, py) in enumerate(zip(rp["civilians"], prof.civilians)):
            py_code = py["code"].rstrip("\0")
            if (r["rhs"], r["name_fr"], r["label"], r["code"], r["kind"]) != (py["rhs"], py["name_fr"], py["label"], py_code, py["kind"]):
                diffs.append(f"profile civilian[{i}]: rust={r} py={py}")

    # 2. Level (.rhp) comparison
    for fname, rl in sorted(rust["levels"].items()):
        py_out, st = rhlevel.parse_file(LEVELS / fname)
        assert all(v == "ok" for v in st.values()), f"{fname}: {st}"
        ch = py_out["chunks"]
        spok = ch["SPOK"]["data"]
        stat = ch["STAT"]["data"]
        n_areas = sum(len(l) for l in stat["layers"])
        n_holes = sum(len(a["holes"]) for l in stat["layers"] for a in l)
        n_nodes = sum(len(bs) for la in stat["graph"] for ar in la for bs in ar)
        py_summary = {
            "proto_id": spok["proto_id"],
            "forest": spok["flag"] != 0,
            "layers": len(stat["layers"]),
            "areas": n_areas,
            "holes": n_holes,
            "nodes": n_nodes,
            "edges": len(stat["edges"]),
            "obstacles": len(ch["WOAW"]["data"]["obstacles"]),
            "bonds": len(ch["007 "]["data"]),
            "elements": len(ch["FLIM"]["data"]),
            "buildings": len(ch["FARM"]["data"]),
            "patches": len(ch["TUPO"]["data"]),
        }
        for k, v in py_summary.items():
            if rl[k] != v:
                diffs.append(f"level {fname} {k}: rust={rl[k]} py={v}")

    # 3. Mission (.rhm) + Actors comparison
    for fname, rm in sorted(rust["missions"].items()):
        py_out, st = rhlevel.parse_file(LEVELS / fname)
        assert all(v == "ok" for v in st.values()), f"{fname}: {st}"
        ch = py_out["chunks"]
        foot = ch["FOOT"]["data"]
        subs = {s["tag"]: s.get("data") or [] for s in ch["BOYZ"]["data"]}
        py_summary = {
            "proto_id": foot["proto_id"],
            "mode": foot["mode"],
            "level": foot["level"],
            "number": foot["u32"],
            "patches": len(ch["POUF"]["data"]),
            "heroes": len(subs.get("SCOT", [])),
            "bonuses": len(ch["ZORG"]["data"]),
            "paths": len(ch["RAIL"]["data"]),
            "script_points": len(ch["GULP"]["data"]["points"]),
            "script_sectors": len(ch["GULP"]["data"]["sectors"]),
        }
        for k, v in py_summary.items():
            if rm[k] != v:
                diffs.append(f"mission {fname} {k}: rust={rm[k]} py={v}")

        # Compare actors (Rust excludes SKRO and TING!)
        py_actors_all = rhlevel.mission_actors(py_out, prof)
        py_actors = [a for a in py_actors_all if a["kind"] not in ("scroll", "cart")]
        if len(rm["actors"]) != len(py_actors):
            diffs.append(f"mission {fname} actors len: rust={len(rm['actors'])} py(no scroll/cart)={len(py_actors)}")
            continue
        for i, (ra, pa) in enumerate(zip(rm["actors"], py_actors)):
            checks = [
                ("kind", ra["kind"], pa["kind"]),
                ("index", ra["index"], pa["index"]),
                ("x", ra["x"], pa["x"]),
                ("y", ra["y"], pa["y"]),
                ("facing", ra["facing"], pa["facing"]),
                ("action", ra["action"], pa["action"]),
                ("area", ra["area"], pa["area"]),
                ("layer", ra["layer"], pa["layer"]),
                ("type", ra["type"], pa["type"]),
                ("rhs", ra["rhs"], pa["rhs"]),
                ("object", ra["object"], pa["object"]),
                ("class_code", ra["class_code"], pa["class_code"]),
                ("ally", ra["ally"], pa["team"] == "ally"),
                ("path", ra["path"], pa["path"]),
                ("path2", ra["path2"], pa["path2"]),
                ("squad", ra["squad"], pa["squad"] or []),
                ("script", ra["script"], pa["script"]),
            ]
            for fn, rv, pv in checks:
                if ra["kind"] == "target" and fn == "action":
                    continue
                if rv != pv:
                    diffs.append(f"mission {fname} actor[{i}] ({ra['kind']}#{ra['index']}) {fn}: rust={rv!r} py={pv!r}")
            if ra["kind"] == "target":
                if ra["anim"] != pa["extra"]["anim"]:
                    diffs.append(f"mission {fname} actor[{i}] target anim: rust={ra['anim']} py={pa['extra']['anim']}")
                if ra["poly_len"] != len(pa["extra"]["poly"]):
                    diffs.append(f"mission {fname} actor[{i}] target poly_len: rust={ra['poly_len']} py={len(pa['extra']['poly'])}")

    print(f"Compared 1 profile.cpf, {len(rust['levels'])} levels, {len(rust['missions'])} missions.")
    print(f"Total diffs: {len(diffs)}")
    for d in diffs[:50]:
        print(" ", d)
    return 0


if __name__ == "__main__":
    sys.exit(main())
