#!/usr/bin/env python3
"""Independent verification of Round 5-8 data claims against game/."""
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


def check_profile_cpf():
    print("=== 1. profile.cpf ===")
    data = (GAME / "DATA/Configuration/profile.cpf").read_bytes()
    r = rhlevel.R(data)

    # Section 1: Swords (348 bytes each)
    sword_n = r.u32()
    s1_start = r.o
    swords_raw = [r.bytes(348) for _ in range(sword_n)]
    print(f"Section 1 count={sword_n}, record_bytes=348, end={r.o:#x}")

    # Parse sword record fields according to notes/actions.md §6:
    # +0x00, +0x04? Wait: let's dump the first 0x1c bytes as u16s and inspect!
    for idx in [0, 1, 2, 3, 15, 16, 26]:
        rec = swords_raw[idx]
        hdr_u16 = struct.unpack_from("<14H", rec, 0)
        strikes = []
        for s in range(10):
            off = 0x1C + s * 0x20
            # file order per notes/actions.md: i32 ?, ko, damage, min, max, type, side, arc, 5*u16
            # wait: 1*i32 (4) + 2*u16 (4) + 2*u16 (4) + 2*i32? Let's check total = 32 bytes!
            # 4 (i32) + 2(ko)+2(dmg)+2(min)+2(max) + 4(type)+4(side) + 2(arc) + 10(5*u16) = 32 bytes!
            u0, ko, dmg, rmin, rmax, stype, side, arc, *rest = struct.unpack_from("<iHHHHiiH5H", rec, off)
            strikes.append((u0, ko, dmg, rmin, rmax, stype, side, arc, rest))
        print(f"  Sword[{idx:2d}] hdr_u16={hdr_u16}")
        if idx in (1, 2, 15, 16):
            for si, st in enumerate(strikes):
                print(f"    strike[{si}]: u0={st[0]} ko={st[1]} dmg={st[2]} reach=({st[3]},{st[4]}) type={st[5]} side={st[6]} arc={st[7]} tail={st[8]}")

    # Check Section 2
    s2_n = r.u32()
    s2_start = r.o
    r.bytes(s2_n * 81)
    print(f"Section 2 count={s2_n}, 81B each, end={r.o:#x}")

    # Section 3: PCs
    pc_n = r.u32()
    pcs = []
    for i in range(pc_n):
        rhs = r.str16()
        nfr = r.str16()
        lbl = r.str16()
        # notes/actions.md §3 table after three str16:
        # +0x34 u8, +0x35 hero u8, +0x36/+0x38/+0x3a 3*u16, +0x3c code(4B), +0x40/+0x44 2*u32,
        # +0x48/+0x4c/+0x50 3*u32 slots, +0x54/+0x56/+0x58 3*u16 ammo, +0x5c..+0x68 4*u32 skills,
        # +0x6c u8, 4*f32+u8 (17B), 2*f32 (8B), +0x8e u16, +0x94/+0x98? Wait: notes says u16 +0x8e, u32 +0x94,+0x98, u16 +0x92, u16 +0x90 -> total 14B!
        # Let's unpack raw bytes!
        raw_rest = r.bytes(2 + 6 + 4 + 8 + 12 + 6 + 16 + 1 + 17 + 8 + 14)
        u34, hero = struct.unpack_from("<BB", raw_rest, 0)
        u36, u38, u3a = struct.unpack_from("<HHH", raw_rest, 2)
        code = raw_rest[8:12].rstrip(b"\0").decode("latin1")
        sword_idx, u44 = struct.unpack_from("<II", raw_rest, 12)
        slots = struct.unpack_from("<3I", raw_rest, 20)
        ammo = struct.unpack_from("<3H", raw_rest, 32)
        skills = struct.unpack_from("<4I", raw_rest, 38)
        u6c = raw_rest[54]
        tail_vals = struct.unpack_from("<HIIHH", raw_rest, 80)  # 2+4+4+2+2 = 14 bytes
        pcs.append((i, rhs, code, hero, sword_idx, u44, slots, ammo, skills, tail_vals))
        print(f"  PC[{i}] {rhs:12s} code={code} hero={hero} u34={u34} sword={sword_idx} u44={u44} slots={slots} ammo={ammo} skills={skills} tail={tail_vals}")

    # Section 4: Soldiers
    sd_n = r.u32()
    soldiers = []
    for i in range(sd_n):
        rhs = r.str16()
        nfr = r.str16()
        lbl = r.str16()
        # Look at profile.rs: 2 + 8 + 1 + 6 + 4 + code(4) + 2 + 1 + 8 + 8 + 1 + 17 + 8 + 10 = 80 bytes
        raw_rest = r.bytes(80)
        hp = struct.unpack_from("<H", raw_rest, 0)[0]
        code = raw_rest[21:25].rstrip(b"\0").decode("latin1")
        # notes/actions.md §6: "the u32 at byte 36 after their three strings" -> offset 36
        sword_at_36 = struct.unpack_from("<I", raw_rest, 36)[0]
        # Wait let's also check neighboring u32s at 28..44!
        u32s = struct.unpack_from("<5I", raw_rest, 25)
        soldiers.append((i, rhs, code, hp, sword_at_36, raw_rest))
    print(f"Section 4 count={sd_n}, end={r.o:#x}")
    out_of_range = [(i, rhs, code, sw) for (i, rhs, code, hp, sw, _) in soldiers if sw >= sword_n]
    print(f"  Soldiers with sword_at_36 >= {sword_n}: {out_of_range}")
    for i, rhs, code, hp, sw, raw in soldiers:
        if "Mechant" in rhs or i in (0, 14, 21, 28, 35, 42, 49, 56, 63, 64, 65, 66, 67):
            w25_44 = struct.unpack_from("<HHHIII", raw, 25)
            print(f"  Soldier[{i:2d}] {rhs:22s} code={code} hp={hp} sword@36={sw} raw[25..45]={w25_44}")

    # Section 5: Missions
    m_n = r.u32()
    print(f"Section 5 count={m_n} at {r.o:#x}")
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
        missions.append((mid, loc, mfile, kind, loc_id, b38, lifetime, obli, chance, prio, req_pcs, lvl_chg, u64s))
    print(f"  Parsed {len(missions)} missions cleanly, end={r.o:#x}")
    direct_missions = [m[0] + ":" + m[2] for m in missions if m[5] == 0]
    print(f"  b38 == 0 missions: {direct_missions}")
    # Check strategic level changes in notes/campaign.md:
    # HD 1, DA 2, HE/AA 3, DB 4, AB 5, DC 6, AC 7, DD 8, HI 9; defence also 0/1/3/5 on loss
    non_ff = [(m[0], m[2], m[3], m[11]) for m in missions if m[11] != [255, 255, 255]]
    print("  Missions with level_change != [255,255,255]:")
    for row in non_ff:
        print(f"    {row[0]} ({row[1]}, kind={row[2]}): {row[3]}")

    # Section 6: Civilians
    c_n = r.u32()
    civs = []
    for i in range(c_n):
        rhs = r.str16()
        nfr = r.str16()
        lbl = r.str16()
        kind, unk = r.u("II")
        code = r.bytes(4).rstrip(b"\0").decode("latin1")
        civs.append((rhs, code, kind))
    print(f"Section 6 count={c_n}, end={r.o:#x} == file len {len(data):#x}")

    # Check all profile codes against actor*.dat
    all_codes = set()
    for _, rhs, code, *_ in pcs:
        if code: all_codes.add(code)
    for _, rhs, code, *_ in soldiers:
        if code: all_codes.add(code)
    for rhs, code, _ in civs:
        if code: all_codes.add(code)
    empty_civs = [rhs for rhs, code, _ in civs if not code]
    print(f"  Total profile entries={len(pcs)+len(soldiers)+len(civs)} (10+68+24=102), unique non-empty codes={len(all_codes)}, empty_civs={len(empty_civs)}: {empty_civs}")
    return all_codes


def check_barks(profile_codes):
    print("\n=== 2. NEUF Barks ===")
    excl_dir = GAME / "DATA/Sounds/Exclamations"
    dat_files = sorted(excl_dir.glob("actor*.dat"))
    print(f"actor*.dat count: {len(dat_files)}")
    actors_res_data = (excl_dir / "actors.res").read_bytes()
    text_actors_res = (GAME / "DATA/Text/actors.res").read_bytes()
    print(f"DATA/Sounds/Exclamations/actors.res == DATA/Text/actors.res: {actors_res_data == text_actors_res}")

    entries, _ = rhres.parse_res(actors_res_data)
    wave_map = {e.id: e.strings for e in entries if e.tag == "WAVE"}
    print(f"actors.res entries={len(entries)}, WAVE entries={len(wave_map)}")

    cat_stats = defaultdict(list)
    missing_wavs = []
    total_refs = 0
    dat_codes = set()
    for p in dat_files:
        b = p.read_bytes()
        magic, ver, res_id, sit_count = struct.unpack_from("<4sIII", b, 0)
        assert magic == b"NEUF" and ver == 1, f"{p}: {magic} {ver}"
        off = 16
        vars_counts = []
        refs = []
        for s in range(sit_count):
            vc = struct.unpack_from("<I", b, off)[0]
            off += 4
            idxs = struct.unpack_from(f"<{vc}I", b, off)
            off += 4 * vc
            vars_counts.append(vc)
            refs.extend(idxs)
        assert off == len(b), f"{p}: trailing bytes {off} != {len(b)}"
        code = p.stem[5:]  # after "actor"
        dat_codes.add(code)
        prefix = code[:2]
        cat_stats[prefix].append((code, len(b), sit_count, min(vars_counts), max(vars_counts), len(wave_map[res_id]), res_id))
        wave_paths = wave_map[res_id]
        for idx in refs:
            total_refs += 1
            rel = wave_paths[idx].replace("\\", "/")
            if rel.lower() == "expressions/x_empty.wav":
                continue
            full = GAME / "2047/data/Sounds/Exclamations" / rel
            if not full.exists():
                # case-insensitive fallback
                parent = full.parent
                matches = [x for x in parent.iterdir() if x.name.lower() == full.name.lower()] if parent.exists() else []
                if not matches:
                    missing_wavs.append((p.name, rel))

    for prefix, rows in sorted(cat_stats.items()):
        sizes = set(r[1] for r in rows)
        sits = set(r[2] for r in rows)
        vmin = min(r[3] for r in rows)
        vmax = max(r[4] for r in rows)
        pool_sum = sum(r[5] for r in rows)
        rids = sorted(r[6] for r in rows)
        print(f"  Prefix {prefix}: files={len(rows)}, sizes={sizes}, sits={sits}, variants={vmin}..{vmax}, pool_sum={pool_sum}, res_ids={rids[0]}..{rids[-1]}")
    print(f"  Missing non-empty WAVs: {len(missing_wavs)}")
    wav_on_disk = list((GAME / "2047/data/Sounds/Exclamations/Expressions").glob("*.wav"))
    print(f"  WAVs on disk in Expressions/: {len(wav_on_disk)}")
    print(f"  Profile codes missing from dat_codes: {profile_codes - dat_codes}")
    print(f"  dat_codes missing from profile_codes: {dat_codes - profile_codes}")


def check_keysets():
    print("\n=== 3. Keyset .cfg & Level.res TEXT 0xF443B ===")
    expected_md5 = hashlib.md5(b"RHKeyConfig").digest()
    level_res = (GAME / "2047/data/Text/Level.res").read_bytes()
    entries, _ = rhres.parse_res(level_res)
    strs = {e.id: e.strings for e in entries}[0xF443B]
    print(f"Level.res TEXT 0xF443B count={len(strs)}")
    for idx in range(150, 181):
        print(f"  TEXT[{idx}] = {strs[idx]!r}")

    for name in ("keyset1.cfg", "keyset2.cfg"):
        b = (GAME / "DATA/Configuration" / name).read_bytes()
        md5 = b[:16]
        kid = struct.unpack_from("<H", b, 16)[0]
        codes = struct.unpack_from("<29H", b, 18)
        print(f"  {name}: len={len(b)}, md5_match={md5 == expected_md5}, id={kid}, slot28={codes[28]:#x}")
        if name == "keyset1.cfg":
            k1 = codes
        else:
            k2 = codes
    print("  Slot comparison (0..28):")
    for i in range(29):
        lbl = strs[151 + i] if i < 28 else "(slot 28)"
        print(f"    slot {i:2d} (TEXT[{151+i if i<28 else -1:3d}] {lbl:40s}): k1={k1[i]:#04x}  k2={k2[i]:#04x}")


def check_levels_and_world_objects():
    print("\n=== 4. Levels, Missions, RAIL, SKRO, TING, BUSH, NLIP, TUPO, POUF ===")
    prof_data = (GAME / "DATA/Configuration/profile.cpf").read_bytes()
    rhp_files = sorted((GAME / "DATA/Levels").glob("*.rhp"))
    rhm_files = sorted((GAME / "DATA/Levels").glob("*.rhm"))
    print(f"Files: {len(rhp_files)} .rhp, {len(rhm_files)} .rhm")

    rhp_cache = {}
    tupo_total = 0
    for p in rhp_files:
        d = p.read_bytes()
        _, _, chunks = rhlevel.read_container(d)
        parsed = {}
        for tag, s, e, v in chunks:
            if tag in ("FACE", "WOAW", "FARM", "TUPO", "STAT", "FLIM"):
                parsed[tag] = rhlevel.PARSERS[tag](rhlevel.R(d, s, e), v)
        rhp_cache[p.stem.lower()] = parsed
        tupo_total += len(parsed.get("TUPO", []))
        # Check TUPO bounds
        masks_by_layer = Counter(m["layer"] for m in parsed["FACE"])
        n_obs = len(parsed["WOAW"])
        n_doors = sum(len(b["doors"]) for b in parsed["FARM"])
        for ti, t in enumerate(parsed.get("TUPO", [])):
            for lay, midx in t["cells_on"] + t["cells_off"]:
                assert midx < masks_by_layer[lay], f"{p.name} TUPO[{ti}] cell ({lay},{midx}) >= {masks_by_layer[lay]}"
            for oi in t["obs_on"] + t["obs_off"]:
                assert oi < n_obs, f"{p.name} TUPO[{ti}] obs {oi} >= {n_obs}"
            for di in t["doors"]:
                assert di < n_doors, f"{p.name} TUPO[{ti}] door {di} >= {n_doors}"

    pouf_total = 0
    skro_total = 0
    skro_with_script = 0
    skro_actions = Counter()
    skro_dirs = Counter()
    ting_total = 0
    bush_total = 0
    nlip_total = 0
    nlip_pts_range = [999, 0]
    rail_progs = 0
    rail_ops = Counter()
    rail_conds = Counter()
    rail_prob_opts = 0
    cart_progs = []
    sd_path_users = 0
    sd_path2_users = 0
    sd_path2_valid = 0
    civ_path_users = 0
    sight_area_set = 0

    for p in rhm_files:
        d = p.read_bytes()
        _, _, chunks = rhlevel.read_container(d)
        # Find corresponding rhp
        # Map via FOOT chunk or filename? Wait let's check rhlevel!
        foot = None
        parsed = {}
        for tag, s, e, v in chunks:
            if tag in rhlevel.PARSERS:
                if tag == "BOYZ":
                    parsed[tag] = rhlevel.parse_boyz(rhlevel.R(d, s, e), v, prof_data)
                else:
                    parsed[tag] = rhlevel.PARSERS[tag](rhlevel.R(d, s, e), v)
        rhp_name = parsed["FOOT"]["level"].lower()
        rhp = rhp_cache[rhp_name]
        masks_by_layer = Counter(m["layer"] for m in rhp["FACE"])
        n_obs = len(rhp["WOAW"])
        n_doors = sum(len(b["doors"]) for b in rhp["FARM"])

        poufs = parsed.get("POUF", [])
        pouf_total += len(poufs)
        for pi, t in enumerate(poufs):
            for lay, midx in t["cells_on"] + t["cells_off"]:
                assert midx < masks_by_layer[lay], f"{p.name} POUF[{pi}] cell ({lay},{midx}) >= {masks_by_layer[lay]}"
            for oi in t["obs_on"] + t["obs_off"]:
                assert oi < n_obs, f"{p.name} POUF[{pi}] obs {oi} >= {n_obs}"
            for di in t["doors"]:
                assert di < n_doors, f"{p.name} POUF[{pi}] door {di} >= {n_doors}"

        skros = parsed.get("SKRO", [])
        skro_total += len(skros)
        for sk in skros:
            if sk["script"]:
                skro_with_script += 1
            skro_actions[sk["action"]] += 1
            skro_dirs[sk["dir"]] += 1

        tings = parsed.get("TING", [])
        ting_total += len(tings)
        rails = parsed.get("RAIL", [])
        cart_rail_idxs = {tg["path"]: p.stem for tg in tings}
        for tg in tings:
            assert tg["woaw"]["areas"] == [] and len(tg["woaw"]["obstacles"]) == 0, f"{p.name} TING woaw={tg['woaw']}"
            assert tg["pos_a"] is None and tg["pos_b"] is None and tg["path_start"] == 0 and tg["u"] == 3 and tg["sight_area"] == -1, f"{p.name} TING fields {tg}"

        hirn = parsed.get("HIRN", {})
        bushes = hirn.get("bushes", [])
        nlips = hirn.get("archery", [])
        bush_total += len(bushes)
        nlip_total += len(nlips)
        for nl in nlips:
            npts = len(nl["points"])
            nlip_pts_range[0] = min(nlip_pts_range[0], npts)
            nlip_pts_range[1] = max(nlip_pts_range[1], npts)

        # Actor stats
        boyz = parsed.get("BOYZ", {})
        n_rails = len(rails)
        for c in boyz.get("OILE", []):
            if c["path"] != 0xFFFF:
                civ_path_users += 1
            if c["sight_area"] != 0xFFFF:
                sight_area_set += 1
        for s in boyz.get("BORG", []):
            if s["path"] != 0xFFFF:
                sd_path_users += 1
            if s["path2"] != 0xFFFF:
                sd_path2_users += 1
                if s["path2"] < n_rails:
                    sd_path2_valid += 1
            if s["sight_area"] != 0xFFFF:
                sight_area_set += 1

        # RAIL programs
        for ri, path in enumerate(rails):
            is_cart = ri in cart_rail_idxs
            for wi, wp in enumerate(path["waypoints"]):
                if wp["is_script"]:
                    continue
                prog = bytes.fromhex(wp["program"])
                if not prog:
                    continue
                if is_cart:
                    cart_progs.append((p.stem, ri, wi, len(path["waypoints"]), prog.hex()))
                    continue
                rail_progs += 1
                # Parse program per notes/ai.md:
                # u16 nb; nb * { u8 cond, u16 offset }
                nb = struct.unpack_from("<H", prog, 0)[0]
                assert nb in (1, 2), f"{p.name} rail {ri} wp {wi} nb={nb}"
                for bi in range(nb):
                    cond, off = struct.unpack_from("<BH", prog, 2 + bi * 3)
                    rail_conds[cond] += 1
                    n_opts = struct.unpack_from("<H", prog, off)[0]
                    if n_opts > 1:
                        rail_prob_opts += 1
                    for oi in range(n_opts):
                        pct, cmd_off = struct.unpack_from("<BH", prog, off + 2 + oi * 3)
                        cmd_len = struct.unpack_from("<H", prog, cmd_off)[0]
                        cmd = prog[cmd_off + 2 : cmd_off + 2 + cmd_len]
                        # Decode command bytes
                        ci = 0
                        while ci < len(cmd):
                            op = cmd[ci]
                            rail_ops[op] += 1
                            ci += 1
                            if op > 0x10:
                                raise AssertionError(f"Unexpected rail op {op:#x} in {p.name}")
                            # Check operand sizes! Wait let's inspect in Game.exe too!
                            if op in (2, 3, 4, 5, 6, 8, 0xd, 0xe, 0xf):
                                # let's check if 1-byte or 2-byte or 0-byte!
                                # Wait: if we don't assume, let's just print unknown/remaining bytes if needed!
                                break

    print(f"TUPO={tupo_total}, POUF={pouf_total}, total={tupo_total+pouf_total}")
    print(f"SKRO={skro_total} (script={skro_with_script}), actions={dict(skro_actions)}, dirs={dict(skro_dirs)}")
    print(f"TING={ting_total}, BUSH={bush_total}, NLIP={nlip_total} (pts {nlip_pts_range[0]}..{nlip_pts_range[1]})")
    print(f"Path users: soldier path={sd_path_users}, path2={sd_path2_users} (valid<n_rails={sd_path2_valid}), civ={civ_path_users}, sight_area_set={sight_area_set}")
    print(f"RAIL non-cart programs={rail_progs}, conds={dict(rail_conds)}, prob_opts(>1)={rail_prob_opts}")
    print(f"Cart RAIL waypoints ({len(cart_progs)}):")
    for cp in cart_progs:
        print(" ", cp)


def check_rhs_animations():
    print("\n=== 5. .rhs Animations & Claims ===")
    # Check BONUS_parchment.rhs
    bp = rhsprites.read_rhs(GAME / "DATA/Characters/BONUS_parchment.rhs")
    print("BONUS_parchment.rhs objects:", [(o.name, o.anchor_x, o.anchor_y, len(o.groups)) for o in bp])
    print("  anim_ids:", sorted(set(g.anim_id for g in bp[0].groups)))
    g193 = [g for g in bp[0].groups if g.anim_id == 193]
    g194 = [g for g in bp[0].groups if g.anim_id == 194]
    print(f"  193[0] bank={g193[0].frames[0].bank_frame}, 194[0] bank={g194[0].frames[0].bank_frame}")

    # Check chariot0N.rhs
    for cp in sorted((GAME / "DATA/Animations").rglob("chariot*.rhs")):
        objs = rhsprites.read_rhs(cp)
        for o in objs:
            if "cart" in o.name:
                print(f"{cp.relative_to(GAME)}: obj={o.name!r} anchor=({o.anchor_x},{o.anchor_y}) groups={len(o.groups)} frames0={len(o.groups[0].frames)}")

    # Check character .rhs files for claimed anim IDs!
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
    }

    char_files = sorted((GAME / "DATA/Characters").glob("*.rhs"))
    by_char = {}
    for cf in char_files:
        objs = rhsprites.read_rhs(cf)
        if not objs:
            continue
        # Main character object is usually objs[0]
        anims = defaultdict(list)
        for g in objs[0].groups:
            anims[g.anim_id].append(g)
        by_char[cf.stem] = anims

    heroes = ["RobinHood", "RobinTown", "LittleJohn", "Friar Tuck", "Stuteley", "WillScarlet", "LadyMarian", "MerryManA", "MerryManB", "MerryManC"]
    soldiers_sample = ["Guard A00", "Guard B00", "Soldier A00", "Soldier B00", "Knight01", "Officier B00", "Archer00", "Crossbowman00", "MerryManBow", "MerryManStaff", "Trainer"]
    civs_sample = ["ManCivilianPoor", "WomanCivilianPoor", "Child", "TaxeCollector", "Mendicant"]

    for group_name, ids in claimed_sets.items():
        print(f"\n-- {group_name} --")
        for cat_name, names in [("Heroes", heroes), ("Soldiers", soldiers_sample), ("Civilians", civs_sample)]:
            print(f"  {cat_name}:")
            for nm in names:
                anims = by_char.get(nm, {})
                present = {}
                for aid in ids:
                    if aid in anims:
                        gs = anims[aid]
                        g0 = gs[0]
                        fcs = set(len(g.frames) for g in gs)
                        unks = set(g.unk for g in gs)
                        durs = set(sum(f.duration + 1 for f in g.frames) for g in gs)
                        present[aid] = f"dirs={len(gs)},f={sorted(fcs)},unk={sorted(unks)},ticks={min(durs)}..{max(durs)}"
                if present or cat_name == "Heroes":
                    missing = [aid for aid in ids if aid not in anims]
                    print(f"    {nm:16s}: has={list(present.keys())} missing={missing}")
                    for aid, info in present.items():
                        print(f"      anim {aid:3d}: {info}")


if __name__ == "__main__":
    codes = check_profile_cpf()
    check_barks(codes)
    check_keysets()
    check_levels_and_world_objects()
    check_rhs_animations()
