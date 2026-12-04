#!/usr/bin/env python3
"""Comprehensive independent verification of Round 5-8 data & behaviour claims."""
import hashlib
import struct
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path("/home/max/Projects/RobinHood")
GAME = ROOT / "game"
sys.path.insert(0, str(ROOT / "tools"))
import rhlevel
import rhres
import rhsprites


def verify_profile_cpf():
    print("=== 1. profile.cpf ===")
    data = (GAME / "DATA/Configuration/profile.cpf").read_bytes()
    r = rhlevel.R(data)

    # Section 1: Swords (27 x 348 bytes)
    sword_n = r.u32()
    assert sword_n == 27, f"sword_n={sword_n}"
    swords = []
    for i in range(sword_n):
        rec = r.bytes(348)
        h = struct.unpack_from("<11HBB2H", rec, 0)  # 22 + 2 + 4 = 28 = 0x1C bytes
        strikes = []
        for s in range(10):
            off = 0x1C + s * 0x20
            unk, ko, dmg, rmin, rmax, kind, side, arc, *extra = struct.unpack_from("<iHHHHiiH5H", rec, off)
            strikes.append({
                "unk": unk, "ko": ko, "dmg": dmg, "rmin": rmin, "rmax": rmax,
                "kind": kind, "side": side, "arc": arc, "extra": extra,
            })
        swords.append((h, strikes))
    print(f"Section 1: count={sword_n}, end={r.o:#x}")
    # Check unk==2 in all 27*10 strikes?
    non2 = [(si, j, st["unk"]) for si, (_, sts) in enumerate(swords) for j, st in enumerate(sts) if st["unk"] != 2]
    print(f"  Strikes with unk != 2: {non2}")
    print(f"  Sword[1] (Robin): header={swords[1][0][:11]} b16_17={swords[1][0][11:13]} e2_e3={swords[1][0][13:]}")
    print(f"    damages={[s['dmg'] for s in swords[1][1]]} kos={[s['ko'] for s in swords[1][1]]} rmax={[s['rmax'] for s in swords[1][1]]}")
    print(f"  Sword[2] (RobinTown): kos={[s['ko'] for s in swords[2][1]]} dmgs={[s['dmg'] for s in swords[2][1]]}")
    print(f"  Sword[15] (Sword soldier): header={swords[15][0][:11]}, dmgs={[s['dmg'] for s in swords[15][1]]}, kos={[s['ko'] for s in swords[15][1]]}")
    print(f"  Sword[16] (Officer): header={swords[16][0][:11]}")

    # Section 2
    s2_n = r.u32()
    r.bytes(s2_n * 81)
    print(f"Section 2: count={s2_n}, end={r.o:#x}")

    # Section 3: PCs
    pc_n = r.u32()
    pcs = []
    for i in range(pc_n):
        rhs = r.str16()
        nfr = r.str16()
        lbl = r.str16()
        # Let's check exact byte layout after the three str16s:
        # Total bytes after str16*3 = 99 bytes? Wait: verify_data.py read 2+6+4+8+12+6+16+1+17+8+14 = 94 bytes!
        # Let's verify against tools/rhlevel.py Profile._pc:
        # b34(1), hero(1), stats(3*2=6), code(4), rest(IIIHIHIHIIIIB = 12+2+4+2+4+2+16+1 = 43), bound(17), anchor(8), tail(HIIHH = 14) -> 1+1+6+4+43+17+8+14 = 94!
        raw = r.bytes(94)
        hero = raw[1]
        code = raw[8:12].rstrip(b"\0").decode("latin1")
        # Offset +0x40 in memory? If 3 strings take 0x34 bytes in memory? 0x34 + 0x0c = 0x40!
        # Wait: raw[0] is +0x34, raw[1] is +0x35, raw[2..8] is +0x36..+0x3c, raw[8..12] is +0x3c..+0x40!
        # So raw[12:16] is +0x40 (sword_idx)!
        sword_idx, u44 = struct.unpack_from("<II", raw, 12)
        slots_raw = struct.unpack_from("<IIIHIHIH", raw, 20)
        # Wait! Look at tools/rhlevel.py line 397: "IIIHIHIHIIIIB"!
        # Wait: verify_data.py unpacked slots as <3I at 20 and ammo as <3H at 32!
        # Let's inspect raw[20:42] as u16s and u32s to see what is really there!
        u16s_20 = struct.unpack_from("<10H", raw, 20)
        u32s_20 = struct.unpack_from("<5I", raw, 20)
        tail = struct.unpack_from("<HIIHH", raw, 80)  # +0x8e?, +0x94?, +0x98?, +0x92, +0x90
        pcs.append((i, rhs, code, hero, sword_idx, u44, u32s_20, u16s_20, tail))
        print(f"  PC[{i}] {rhs:12s} code={code} hero={hero} sword@+0x40={sword_idx} u44={u44} raw20_u32={u32s_20} raw20_u16={u16s_20} tail={tail}")

    # Section 4: Soldiers
    sd_n = r.u32()
    soldiers = []
    for i in range(sd_n):
        rhs = r.str16()
        nfr = r.str16()
        lbl = r.str16()
        raw = r.bytes(80)
        hp = struct.unpack_from("<H", raw, 0)[0]
        # tools/rhlevel.py: health(2), stats(8), b3a(1), stats2(6), u58(4), code(4), u42(2), b5c(1), stats3(8), u48(4), u4c(4), light_class(1), bound(17), anchor(8), tail(10) = 80B
        code = raw[21:25].rstrip(b"\0").decode("latin1")
        sword_at_36 = struct.unpack_from("<I", raw, 36)[0]
        u48_4c = struct.unpack_from("<II", raw, 36)
        soldiers.append((i, rhs, code, hp, sword_at_36, u48_4c[1]))
    print(f"Section 4: count={sd_n}, end={r.o:#x}")
    for i, rhs, code, hp, sw, u4c in soldiers:
        print(f"  SD[{i:2d}] {rhs:22s} code={code} hp={hp:3d} sword@36={sw:2d} next_u32={u4c}")

    # Section 5: Missions
    m_n = r.u32()
    missions = []
    for i in range(m_n):
        mid = r.bytes(4).rstrip(b"\0").decode("latin1")
        loc = r.str16()
        mfile = r.str16()
        mname = r.str16()
        kind, loc_id, b38 = r.u("IIB")
        lifetime, obli, u52 = r.u("HBH")
        wmin, wmax = r.u("II")
        req = [r.bytes(4).rstrip(b"\0").decode("latin1") for _ in range(r.u32())]
        exc = [r.bytes(4).rstrip(b"\0").decode("latin1") for _ in range(r.u32())]
        u48, u4a, chance, prio = r.u("HHHH")
        req_pcs = [r.u32() for _ in range(r.u32())]
        b54 = r.u8()
        b55 = list(r.bytes(9))
        lvl_chg = list(r.bytes(3))
        u64s = r.u("7H")
        mus = [r.str16(), r.str16(), r.str16()]
        missions.append((mid, loc, mfile, mname, kind, loc_id, b38, lifetime, obli, wmin, wmax, req, exc, chance, prio, req_pcs, lvl_chg, u64s, mus))
    print(f"Section 5: count={len(missions)}, end={r.o:#x}")
    print("  b38 == 0:", [(m[0], m[2], m[4]) for m in missions if m[6] == 0])
    print("  level_change != [255,255,255]:")
    for m in missions:
        if m[16] != [255, 255, 255]:
            print(f"    {m[0]} ({m[2]}, kind={m[4]}): {m[16]}")
    print("  team_range (u64s[:2]) != (0,0):", [(m[0], m[17][:2], m[15]) for m in missions if m[17][:2] != (0, 0)])

    # Section 6: Civilians
    c_n = r.u32()
    for i in range(c_n):
        rhs = r.str16()
        nfr = r.str16()
        lbl = r.str16()
        kind, unk = r.u("II")
        code = r.bytes(4).rstrip(b"\0").decode("latin1")
    print(f"Section 6: count={c_n}, end={r.o:#x} == file_len {len(data):#x}")


def decode_rail_cmds(cmd_bytes):
    out = []
    i = 0
    while i < len(cmd_bytes):
        op = cmd_bytes[i]
        i += 1
        if op > 0x10:
            out.append(("END", op, cmd_bytes[i - 1:]))
            break
        # Operand sizes from FUN_00410010 disassembly:
        if op in (0, 1, 7, 9, 10, 0xb, 0xc, 0xe, 0x10):
            out.append((op,))
        elif op in (2, 3, 4, 8, 0xd, 0xf):
            val = struct.unpack_from("<H", cmd_bytes, i)[0]
            i += 2
            out.append((op, val))
        elif op == 5:
            a, b = struct.unpack_from("<HH", cmd_bytes, i)
            i += 4
            out.append((op, a, b))
        elif op == 6:
            a, b, c = struct.unpack_from("<HHH", cmd_bytes, i)
            i += 6
            out.append((op, a, b, c))
    return out


def verify_levels_and_world():
    print("\n=== 2. Levels, Missions, RAIL, SKRO, TING, BUSH, NLIP, TUPO, POUF ===")
    prof_data = (GAME / "DATA/Configuration/profile.cpf").read_bytes()
    rhp_files = sorted((GAME / "DATA/Levels").glob("*.rhp"))
    rhm_files = sorted((GAME / "DATA/Levels").glob("*.rhm"))
    print(f"Files: {len(rhp_files)} .rhp, {len(rhm_files)} .rhm")

    rhp_cache = {}
    tupo_total = 0
    tupo_flags0 = Counter()
    for p in rhp_files:
        d = p.read_bytes()
        _, _, chunks = rhlevel.read_container(d)
        parsed = {}
        for tag, s, e, v in chunks:
            if tag in ("FACE", "WOAW", "FARM", "TUPO", "STAT", "FLIM"):
                parsed[tag] = rhlevel.PARSERS[tag](rhlevel.R(d, s, e), v)
        rhp_cache[p.stem.lower()] = parsed
        tupos = parsed.get("TUPO", [])
        tupo_total += len(tupos)
        masks_by_layer = Counter(m["layer"] for m in parsed["FACE"])
        n_obs = len(parsed["WOAW"]["obstacles"])
        n_doors = sum(len(b["doors"]) for b in parsed["FARM"])
        for ti, t in enumerate(tupos):
            tupo_flags0[(t["flags"][0], p.stem, ti)] += 1
            for lay, midx in t["cells_on"] + t["cells_off"]:
                assert midx < masks_by_layer[lay], f"{p.name} TUPO[{ti}] cell ({lay},{midx}) >= {masks_by_layer[lay]}"
            for oi in t["areas_on"] + t["areas_off"]:
                assert oi < n_obs, f"{p.name} TUPO[{ti}] obs {oi} >= {n_obs}"
            for di in t["doors"]:
                assert di < n_doors, f"{p.name} TUPO[{ti}] door {di} >= {n_doors}"

    pouf_total = 0
    pouf_flags0_nz = []
    skro_total = 0
    skro_scb = 0
    skro_sherwood = 0
    skro_with_script = 0
    skro_actions = Counter()
    skro_dirs = Counter()
    ting_total = 0
    ting_missions = []
    bush_total = 0
    bush_areas = [99999, -99999]
    nlip_total = 0
    nlip_pts_range = [999, 0]
    nlip_shoots = Counter()

    rail_progs = 0
    rail_ops = Counter()
    rail_conds = Counter()
    rail_prob_opts = 0
    rail_nb_vals = Counter()
    cart_progs = []
    non_cart_end_ops = []

    sd_path_users = 0
    sd_path2_users = 0
    sd_path2_valid = 0
    civ_path_users = 0
    sight_area_set = 0
    sight_area_b0_not1 = 0

    scb_stems = {q.stem.lower() for q in (GAME / "DATA/Levels").glob("*.scb")}
    tot_oile = 0
    tot_borg = 0
    for p in rhm_files:
        d = p.read_bytes()
        _, _, chunks = rhlevel.read_container(d)
        parsed = {}
        rhlevel._CUR["profile"] = rhlevel.profile_for(p)
        for tag, s, e, v in chunks:
            if tag in rhlevel.PARSERS:
                parsed[tag] = rhlevel.PARSERS[tag](rhlevel.R(d, s, e), v)
        rhp_name = parsed["FOOT"]["level"].lower()
        rhp = rhp_cache[rhp_name]
        masks_by_layer = Counter(m["layer"] for m in rhp["FACE"])
        n_obs = len(rhp["WOAW"]["obstacles"])
        n_doors = sum(len(b["doors"]) for b in rhp["FARM"])

        poufs = parsed.get("POUF", [])
        pouf_total += len(poufs)
        for pi, t in enumerate(poufs):
            if t["flags"][0] != 0:
                pouf_flags0_nz.append((p.stem, pi, t["flags"]))
            for lay, midx in t["cells_on"] + t["cells_off"]:
                assert midx < masks_by_layer[lay], f"{p.name} POUF[{pi}] cell ({lay},{midx}) >= {masks_by_layer[lay]}"
            for oi in t["areas_on"] + t["areas_off"]:
                assert oi < n_obs, f"{p.name} POUF[{pi}] obs {oi} >= {n_obs}"
            for di in t["doors"]:
                assert di < n_doors, f"{p.name} POUF[{pi}] door {di} >= {n_doors}"

        skros = parsed.get("SKRO", [])
        skro_total += len(skros)
        has_scb = p.stem.lower() in scb_stems
        if has_scb:
            skro_scb += len(skros)
        else:
            skro_sherwood += len(skros)
        for sk in skros:
            if sk["script"]:
                skro_with_script += 1
            skro_actions[sk["action"]] += 1
            skro_dirs[sk["dir"]] += 1

        tings = parsed.get("TING", [])
        ting_total += len(tings)
        if tings:
            ting_missions.append((p.stem, len(tings)))
        rails = parsed.get("RAIL", [])
        cart_rail_idxs = {tg["path"]: p.stem for tg in tings}
        for tg in tings:
            assert len(tg["sight_obstacles"]) == 0
            assert tg["pos_a"] is None and tg["pos_b"] is None and tg["path_start"] == 0 and tg["u"] == 3 and tg["sight_area"] == -1

        hirn = {sub["tag"]: sub.get("data", []) for sub in parsed.get("HIRN", [])}
        bushes = hirn.get("BUSH", [])
        nlips = hirn.get("NLIP", [])
        bush_total += len(bushes)
        for b in bushes:
            bush_areas[0] = min(bush_areas[0], b["area"])
            bush_areas[1] = max(bush_areas[1], b["area"])
        nlip_total += len(nlips)
        for nl in nlips:
            npts = len(nl["points"])
            nlip_pts_range[0] = min(nlip_pts_range[0], npts)
            nlip_pts_range[1] = max(nlip_pts_range[1], npts)
            for pt in nl["points"]:
                nlip_shoots[pt["shoot"]] += 1

        boyz = {sub["tag"]: sub.get("data", []) for sub in parsed.get("BOYZ", [])}
        n_rails = len(rails)
        tot_oile += len(boyz.get("OILE", []))
        tot_borg += len(boyz.get("BORG", []))
        for c in boyz.get("OILE", []):
            if c["path"] != -1:
                civ_path_users += 1
            if c["sight_area"] != -1:
                sight_area_set += 1
                if rhp["WOAW"]["obstacles"][c["sight_area"]]["b"][0] != 1:
                    sight_area_b0_not1 += 1
        for s in boyz.get("BORG", []):
            if s["path"] != -1:
                sd_path_users += 1
            if s["path2"] != -1:
                sd_path2_users += 1
                if s["path2"] < n_rails:
                    sd_path2_valid += 1
            if s["sight_area"] != -1:
                sight_area_set += 1
                if rhp["WOAW"]["obstacles"][s["sight_area"]]["b"][0] != 1:
                    sight_area_b0_not1 += 1

        for ri, path in enumerate(rails):
            is_cart = ri in cart_rail_idxs
            for wi, wp in enumerate(path):
                if wp["is_script"]:
                    continue
                prog = bytes.fromhex(wp["data"])
                if not prog:
                    continue
                if is_cart:
                    cart_progs.append((p.stem, ri, wi, len(path), prog.hex()))
                    continue
                rail_progs += 1
                nb = struct.unpack_from("<H", prog, 0)[0]
                rail_nb_vals[nb] += 1
                for bi in range(nb):
                    cond, off = struct.unpack_from("<BH", prog, 2 + bi * 3)
                    rail_conds[cond] += 1
                    n_opts = struct.unpack_from("<H", prog, off)[0]
                    if n_opts > 1:
                        rail_prob_opts += 1
                    for oi in range(n_opts):
                        pct, cmd_off = struct.unpack_from("<BH", prog, off + 2 + oi * 3)
                        cmd_len = struct.unpack_from("<H", prog, cmd_off)[0]
                        cmd_bytes = prog[cmd_off + 2 : cmd_off + 2 + cmd_len]
                        decoded = decode_rail_cmds(cmd_bytes)
                        for item in decoded:
                            if item[0] == "END":
                                non_cart_end_ops.append((p.stem, ri, wi, item))
                            else:
                                rail_ops[item[0]] += 1

    print(f"TUPO={tupo_total}, POUF={pouf_total}, total={tupo_total+pouf_total}")
    print(f"  TUPO flags[0]!=0: {[(lvl, ti, f) for (f, lvl, ti) in tupo_flags0 if f != 0]}")
    print(f"  POUF flags[0]!=0: {pouf_flags0_nz}")
    print(f"SKRO={skro_total} (scb_missions={skro_scb}, sherwood={skro_sherwood}, with_script={skro_with_script}), actions={dict(skro_actions)}, dirs={dict(skro_dirs)}")
    print(f"TING={ting_total}: {ting_missions}")
    print(f"BUSH={bush_total} (area={bush_areas[0]}..{bush_areas[1]}), NLIP={nlip_total} (pts {nlip_pts_range[0]}..{nlip_pts_range[1]}, shoot={dict(nlip_shoots)})")
    print(f"Actors: OILE={tot_oile} (civ_path={civ_path_users}), BORG={tot_borg} (sd_path={sd_path_users}, sd_path2={sd_path2_users}, valid<n_rails={sd_path2_valid}), sight_area_set={sight_area_set} (b0!=1: {sight_area_b0_not1})")
    print(f"RAIL non-cart programs={rail_progs}, nb={dict(rail_nb_vals)}, conds={dict(rail_conds)}, prob_opts(>1)={rail_prob_opts}")
    print(f"  rail_ops={dict(sorted(rail_ops.items()))}")
    print(f"  non_cart_end_ops={non_cart_end_ops}")
    print(f"Cart RAIL waypoints ({len(cart_progs)}):")
    for cp in cart_progs:
        # Decode cart program structure!
        prog = bytes.fromhex(cp[4])
        nb = struct.unpack_from("<H", prog, 0)[0]
        cond, off = struct.unpack_from("<BH", prog, 2)
        n_opts = struct.unpack_from("<H", prog, off)[0]
        pct, cmd_off = struct.unpack_from("<BH", prog, off + 2)
        cmd_len = struct.unpack_from("<H", prog, cmd_off)[0]
        cmd = prog[cmd_off + 2 : cmd_off + 2 + cmd_len]
        # parse 0x81 <f32> 0x82 <f32> tail
        spd = struct.unpack_from("<f", cmd, 1)[0] if cmd[0] == 0x81 else None
        op2 = cmd[5] if len(cmd) > 5 else None
        v2 = struct.unpack_from("<f", cmd, 6)[0] if len(cmd) >= 10 else None
        tail = cmd[10:].hex()
        op2_s = f"{op2:#x}" if op2 is not None else "None"
        print(f"  {cp[0]:12s} rail={cp[1]} wp={cp[2]}/{cp[3]}: cmd_len={cmd_len} op0={cmd[0]:#x} spd={spd} op2={op2_s} v2={v2} tail={tail}")


def verify_rhs_animations():
    print("\n=== 3. .rhs Animations vs Behaviour Claims ===")
    bp = rhsprites.read_rhs(GAME / "DATA/Characters/BONUS_parchment.rhs")
    print("BONUS_parchment.rhs:", [(o["name"], o["anchor"], len(o["groups"])) for o in bp])
    print("  anim_ids:", sorted(set(g["flags"] for g in bp[0]["groups"])))
    for aid in (190, 191, 192, 193, 194):
        gs = [g for g in bp[0]["groups"] if g["flags"] == aid]
        print(f"  anim {aid}: count={len(gs)}, bank0={gs[0]['frames'][0][0]}, frames={len(gs[0]['frames'])}")

    for cp in sorted((GAME / "DATA/Animations").rglob("chariot*.rhs")):
        objs = rhsprites.read_rhs(cp)
        for o in objs:
            if "cart" in o["name"]:
                print(f"{cp.relative_to(GAME)}: obj={o['name']!r} anchor={o['anchor']} groups={len(o['groups'])} frames0={len(o['groups'][0]['frames'])}")

    by_char = {}
    for cf in sorted((GAME / "DATA/Characters").glob("*.rhs")):
        objs = rhsprites.read_rhs(cf)
        if not objs:
            continue
        anims = defaultdict(list)
        for g in objs[0]["groups"]:
            anims[g["flags"]].append(g)
        by_char[cf.stem] = anims

    heroes = ["RobinHood", "RobinTown", "LittleJohn", "Friar Tuck", "Stuteley", "WillScarlet", "LadyMarian", "MerryManA", "MerryManB", "MerryManC"]
    soldiers = ["Guard A00", "Guard B00", "Soldier A00", "Soldier B00", "Knight01", "Officier B00", "Archer00", "Crossbowman00", "MerryManBow", "MerryManStaff", "Trainer", "Longchamp", "PrinceJohn", "Guisbourne", "sherif"]
    civs = ["ManCivilianPoor", "WomanCivilianPoor", "Child", "TaxeCollector", "Mendicant"]

    claimed_sets = {
        "strikes_67_75": list(range(67, 76)),
        "low_strikes_59_66": list(range(59, 67)),
        "search_122_282": [122, 282],
        "pickpocket_124": [124],
        "carry_hero_101_102": [101, 102],
        "carry_victim_118_119_178": [118, 119, 178],
        "punch_123": [123],
        "bow_85_93_94_86": [85, 93, 94, 86],
        "kneel_158_159_160": [158, 159, 160],
        "hit_ko_getup": [40, 41, 42, 43, 44, 46, 49, 103, 104, 105, 107, 110, 111, 112, 114, 117],
        "crouch_13_14_16_18": [13, 14, 16, 18],
        "pickup_126_248": [126, 248],
        "fist_staff_138_139": [138, 139],
    }

    for group_name, ids in claimed_sets.items():
        print(f"\n-- {group_name} --")
        for cat_name, names in [("Heroes", heroes), ("Soldiers", soldiers), ("Civilians", civs)]:
            print(f"  {cat_name}:")
            for nm in names:
                anims = by_char.get(nm, {})
                present = {}
                for aid in ids:
                    if aid in anims:
                        gs = anims[aid]
                        fcs = sorted(set(len(g["frames"]) for g in gs))
                        unks = sorted(set(g["unk"] for g in gs))
                        durs = [sum(f[1] + 1 for f in g["frames"]) for g in gs]
                        present[aid] = f"dirs={len(gs)},f={fcs},unk={unks},ticks={min(durs)}..{max(durs)}"
                missing = [aid for aid in ids if aid not in anims]
                print(f"    {nm:18s}: has={list(present.keys())} missing={missing}")
                for aid, info in present.items():
                    print(f"      anim {aid:3d}: {info}")


if __name__ == "__main__":
    verify_profile_cpf()
    verify_levels_and_world()
    verify_rhs_animations()
