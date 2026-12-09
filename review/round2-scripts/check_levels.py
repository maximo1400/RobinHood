#!/usr/bin/env python3
"""Independent verification of .rhp, .rhm, and profile.cpf against game/DATA."""
import bz2
import os
import struct
import zlib
from collections import Counter, defaultdict
from pathlib import Path

GAME = (Path(__file__).resolve().parents[2] / "game")
DATA = GAME / "DATA"
LEVELS = DATA / "Levels"


class R:
    def __init__(self, d, off=0, end=None):
        self.d = d
        self.o = off
        self.e = len(d) if end is None else end

    def u(self, fmt):
        s = struct.Struct("<" + fmt)
        if self.o + s.size > self.e:
            raise ValueError(f"EOF at {self.o:#x} (need {s.size}, end {self.e:#x})")
        v = s.unpack_from(self.d, self.o)
        self.o += s.size
        return v if len(v) > 1 else v[0]

    def b(self, n):
        if self.o + n > self.e:
            raise ValueError(f"EOF at {self.o:#x}")
        out = self.d[self.o : self.o + n]
        self.o += n
        return out

    def str16(self):
        return self.b(self.u("H")).decode("latin1")

    def str32(self):
        return self.b(self.u("I")).decode("latin1")

    def poly(self):
        p0 = self.u("B")
        n = self.u("H")
        pts = [self.u("hh") for _ in range(n)]
        p1 = self.u("B")
        return pts, (p0, p1)


def ci_lookup(root: Path, *parts: str):
    cur = root
    for p in parts:
        cand = cur / p
        if cand.exists():
            cur = cand
            continue
        if not cur.is_dir():
            return None
        low = p.lower()
        match = None
        for entry in cur.iterdir():
            if entry.name.lower() == low:
                match = entry
                break
        if match is None:
            return None
        cur = match
    return cur


def walk_chunks(d, off, end):
    out = []
    while off < end:
        if off + 12 > end:
            raise ValueError(f"truncated chunk at {off:#x}")
        tag = d[off : off + 4].decode("latin1")
        sz, ver = struct.unpack_from("<II", d, off + 4)
        cend = off + 8 + sz
        if sz < 4 or cend > end:
            raise ValueError(f"bad chunk {tag!r} at {off:#x}")
        out.append((tag, off + 12, cend, ver))
        off = cend
    return out


def parse_profile():
    d = ci_lookup(DATA, "Configuration", "profile.cpf").read_bytes()
    r = R(d)
    n1 = r.u("I")
    sec1 = [r.b(348) for _ in range(n1)]
    n2 = r.u("I")
    sec2 = [r.b(81) for _ in range(n2)]

    n3 = r.u("I")
    pcs = []
    for _ in range(n3):
        rhs, name_fr, label = r.str16(), r.str16(), r.str16()
        b34, hero = r.u("BB")
        stats = r.u("HHH")
        code = r.b(4).decode("latin1").rstrip("\0")
        rest = r.u("IIIHIHIHIIIIB")
        bound = r.u("ffffB")
        anchor = r.u("ff")
        tail = r.u("HIIHH")
        pcs.append({"rhs": rhs, "name_fr": name_fr, "label": label, "hero": hero, "code": code,
                    "b34": b34, "stats": stats, "rest": rest, "bound": bound, "anchor": anchor, "tail": tail})

    n4 = r.u("I")
    soldiers = []
    for _ in range(n4):
        rhs, name_fr, label = r.str16(), r.str16(), r.str16()
        health = r.u("H")
        stats = r.u("HHHH")
        b3a = r.u("B")
        stats2 = r.u("HHH")
        u58 = r.u("I")
        code = r.b(4).decode("latin1").rstrip("\0")
        u42, b5c = r.u("HB")
        stats3 = r.u("HHHH")
        u48, u4c, lc = r.u("IIB")
        bound = r.u("ffffB")
        anchor = r.u("ff")
        tail = r.u("HII")
        soldiers.append({"rhs": rhs, "name_fr": name_fr, "label": label, "health": health, "code": code,
                         "light_class": lc, "bound": bound, "anchor": anchor})

    sec5_off = r.o
    # Try locating section 6 from EOF
    civilians = None
    sec6_off = None
    for off in range(sec5_off, len(d) - 4):
        nc = struct.unpack_from("<I", d, off)[0]
        if not (1 <= nc < 200):
            continue
        try:
            rr = R(d, off + 4)
            tmp = []
            for _ in range(nc):
                rhs, name_fr, label = rr.str16(), rr.str16(), rr.str16()
                kind, u34 = rr.u("II")
                code = rr.b(4).decode("latin1").rstrip("\0")
                tmp.append({"rhs": rhs, "name_fr": name_fr, "label": label, "kind": kind, "u34": u34, "code": code})
            if rr.o == len(d) and all(c["rhs"] and c["rhs"].isprintable() for c in tmp):
                civilians = tmp
                sec6_off = off
                break
        except Exception:
            pass
    assert civilians is not None

    # Also decode sec5 to verify it!
    r5 = R(d, sec5_off, sec6_off)
    n5 = r5.u("I")
    sec5_names = []
    return {
        "n1": n1, "n2": n2, "pcs": pcs, "soldiers": soldiers,
        "sec5_off": sec5_off, "sec5_count": n5, "sec5_len": sec6_off - sec5_off,
        "civilians": civilians,
    }


def parse_rhs_objects(path: Path):
    d = path.read_bytes()
    r = R(d)
    magic = r.u("I")
    assert magic == 0x0003EBC9, f"bad magic {magic:#x} in {path}"
    objs = {}
    for _ in range(r.u("H")):
        raw_name = r.b(32)
        name = raw_name.split(b"\0", 1)[0].decode("latin1")
        ng = r.u("H")
        mw, mh, ax, ay = r.u("HHII")
        groups = []
        for _ in range(ng):
            nf, unk, px, py, anim_id = r.u("HHIIH")
            frames = [r.u("IHhHHH") for _ in range(nf)]
            groups.append((anim_id, nf, unk, (px, py), frames))
        objs[name] = {"max": (mw, mh), "anchor": (ax, ay), "groups": groups}
    assert r.o == len(d)
    return objs


def backdrop_size(level_name: str, mode: int):
    modes = [(1, "Day"), (2, "Fog"), (4, "Night"), (8, "Attack"),
             (0x10, "Custom1"), (0x20, "Custom2"), (0x40, "Custom3"), (0x80, "Custom4")]
    dirs = [dn for bit, dn in modes if mode & bit]
    if "Day" not in dirs:
        dirs.append("Day")
    for dn in dirs:
        p = ci_lookup(LEVELS, dn, f"{level_name}.map")
        if p:
            d = p.read_bytes()
            w, h, codec, csize = struct.unpack_from("<HHII", d, 0)
            return w, h, p
    p = ci_lookup(LEVELS, f"{level_name}.map")
    if p:
        d = p.read_bytes()
        w, h, codec, csize = struct.unpack_from("<HHII", d, 0)
        return w, h, p
    return None


def point_in_poly(x, y, pts):
    n = len(pts)
    if n < 3:
        return False
    inside = False
    j = n - 1
    for i in range(n):
        xi, yi = pts[i]
        xj, yj = pts[j]
        if ((yi > y) != (yj > y)) and (x < (xj - xi) * (y - yi) / (yj - yi) + xi):
            inside = not inside
        j = i
    return inside


def point_on_segment(px, py, ax, ay, bx, by):
    cross = (px - ax) * (by - ay) - (py - ay) * (bx - ax)
    if cross != 0:
        return False
    return min(ax, bx) <= px <= max(ax, bx) and min(ay, by) <= py <= max(ay, by)


def point_in_area(x, y, area):
    pts = area["poly"]
    if not point_in_poly(x, y, pts):
        # Also check boundary
        on_edge = any(point_on_segment(x, y, *pts[i], *pts[(i + 1) % len(pts)]) for i in range(len(pts)))
        if not on_edge:
            return False
    for h in area["holes"]:
        if point_in_poly(x, y, h["poly"]):
            return False
    return True


def parse_rhp(path: Path):
    d = path.read_bytes()
    root = d[:4].decode("latin1")
    sz, rver = struct.unpack_from("<II", d, 4)
    assert root == "MEUH" and rver == 2 and sz + 8 == len(d)
    chunks = walk_chunks(d, 12, len(d))
    out = {}
    for tag, s, e, ver in chunks:
        r = R(d, s, e)
        if tag == "SPOK":
            out["SPOK"] = {"proto_id": r.u("I"), "flag": r.u("B"), "value": r.u("I")}
        elif tag == "STAT":
            layers = []
            for _ in range(r.u("H")):
                areas = []
                for _ in range(r.u("H")):
                    kind, aid = r.u("BI")
                    apoly, _ = r.poly()
                    segs = [r.u("hhhh") for _ in range(r.u("H"))]
                    flag = r.u("I")
                    holes = []
                    for _ in range(r.u("H")):
                        hid = r.u("I")
                        hpoly, _ = r.poly()
                        holes.append({"id": hid, "poly": hpoly})
                    areas.append({"kind": kind, "id": aid, "poly": apoly, "segs": segs, "flag": flag, "holes": holes})
                layers.append(areas)
            vecs = [r.u("ff") for _ in range(r.u("H"))]
            graph = []
            for _ in range(r.u("H")):
                la = []
                for _ in range(r.u("H")):
                    ar = []
                    for _ in range(r.u("H")):
                        nodes = []
                        for _ in range(r.u("H")):
                            bl = r.b(r.u("H"))
                            pos = r.u("hh")
                            p1 = r.u("hh")
                            p2 = r.u("hh")
                            u32 = r.u("I")
                            links = [r.u("H") for _ in range(r.u("H"))]
                            nodes.append((bl, pos, p1, p2, u32, links))
                        ar.append(nodes)
                    la.append(ar)
                graph.append(la)
            edges = []
            for _ in range(r.u("H")):
                fr = r.u("HHHH")
                to = r.u("HHHH")
                a, b = r.u("II")
                lst = [r.u("H") for _ in range(r.u("H"))]
                edges.append((fr, to, a, b, lst))
            edge_extra = []
            for _ in range(r.u("H")):
                c = r.u("B")
                if c == 0xFF:
                    edge_extra.append(None)
                else:
                    dd = r.u("B")
                    l1 = r.b(r.u("H"))
                    l2 = r.b(r.u("H"))
                    edge_extra.append((c, dd, l1, l2))
            out["STAT"] = {"layers": layers, "vecs": vecs, "graph": graph, "edges": edges, "edge_extra": edge_extra}
        elif tag == "TEXT":
            out["TEXT"] = [(r.u("B"), r.poly()[0]) for _ in range(r.u("H"))]
        elif tag == "WOAW":
            wareas = [r.u("H") for _ in range(r.u("H"))]
            obs = []
            for _ in range(r.u("H")):
                pts = [r.u("ffff") for _ in range(r.u("H"))]
                p0, p1 = r.u("fff"), r.u("fff")
                lnk = r.u("HH") if r.u("B") else None
                bb = r.u("BBBBB")
                oareas = [r.u("H") for _ in range(r.u("H"))]
                obs.append({"pts": pts, "p0": p0, "p1": p1, "link": lnk, "b": bb, "areas": oareas})
            out["WOAW"] = {"areas": wareas, "obstacles": obs}
        elif tag == "007 ":
            out["007 "] = [(r.u("hh"), r.u("hh"), r.u("h"), r.u("h"), r.u("H")) for _ in range(r.u("H"))]
        elif tag == "FACE":
            faces = []
            for _ in range(r.u("H")):
                layer, fl = r.u("HB")
                p1 = r.poly()[0] if fl & 1 else None
                p2 = r.poly()[0] if fl & 2 else None
                pos, vec = r.u("hh"), r.u("hh")
                mask = r.b(r.u("H"))
                fareas = [r.u("H") for _ in range(r.u("H"))] if fl & 0x10 else None
                faces.append({"layer": layer, "flags": fl, "pos": pos, "vec": vec, "areas": fareas})
            out["FACE"] = faces
        elif tag == "FLIM":
            out["FLIM"] = [read_element(r) for _ in range(r.u("H"))]
        elif tag == "FARM":
            bldgs = []
            for _ in range(r.u("H")):
                kind = r.u("B")
                doors = [read_door(r) for _ in range(r.u("H"))]
                bldgs.append({"kind": kind, "doors": doors})
            out["FARM"] = bldgs
        elif tag == " AZ ":
            lifts = []
            for _ in range(r.u("H")):
                area, skip, tp = r.u("HHB")
                ap, _ = r.poly()
                stops = [read_door(r) for _ in range(r.u("H"))]
                tail = r.u("H")
                lifts.append({"area": area, "skip": skip, "type": tp, "poly": ap, "stops": stops, "tail": tail})
            out[" AZ "] = lifts
        elif tag == "DARK":
            out["DARK"] = [(r.u("H"), r.poly()[0], r.u("I")) for _ in range(r.u("H"))]
        elif tag == "TUPO":
            out["TUPO"] = [read_patch(r) for _ in range(r.u("H"))]
        elif tag == "LOUD":
            out["LOUD"] = read_loud(r)
        elif tag == "PPPP":
            zones = [(r.poly()[0], r.u("H"), r.u("H"), r.u("B")) for _ in range(r.u("H"))]
            jumps = []
            for _ in range(r.u("H")):
                a = (r.u("hhh"), r.u("hhh"), r.u("H"))
                b = (r.u("hhh"), r.u("hhh"), r.u("H"))
                jumps.append((a, b, r.u("B")))
            out["PPPP"] = {"zones": zones, "jumps": jumps}
        else:
            raise ValueError(f"unknown rhp chunk {tag!r}")
        assert r.o == e, f"rhp {path.name} {tag}: leftover {e - r.o}"
    return out


def read_element(r):
    rhs, obj = r.str16(), r.str16()
    x, y, z = r.u("hhH")
    fl = r.u("BBB")
    p, _ = r.poly()
    return {"rhs": rhs, "object": obj, "x": x, "y": y, "z": z, "flags": fl, "poly": p}


def read_door(r):
    tp = r.u("B")
    fl = r.u("9B")
    p, _ = r.poly()
    a = r.u("hhHH")
    b = r.u("hh")
    c = r.u("hhHH")
    return {"type": tp, "flags": fl, "poly": p, "a": a, "b": b, "c": c}


def read_patch(r):
    el = read_element(r)
    b2 = r.u("B")
    v = r.u("I")
    rng = r.u("HH") if v else None
    anim = r.u("BBB")
    pos = r.u("hh")
    u13e, u13c = r.u("HH")
    fl = r.u("BB")
    cells_on = [r.u("HH") for _ in range(r.u("H"))]
    areas_on = [r.u("H") for _ in range(r.u("H"))]
    p44a, _ = r.poly()
    p42a, _ = r.poly()
    cells_off = [r.u("HH") for _ in range(r.u("H"))]
    areas_off = [r.u("H") for _ in range(r.u("H"))]
    p44b, _ = r.poly()
    p42b, _ = r.poly()
    p184, _ = r.poly()
    p84, _ = r.poly()
    b4 = r.u("BB")
    doors = [r.u("H") for _ in range(r.u("H"))]
    tail = r.u("H")
    return {"element": el, "b2": b2, "frames": v, "range": rng, "anim": anim, "pos": pos,
            "u13": (u13e, u13c), "flags": fl, "cells_on": cells_on, "areas_on": areas_on,
            "cells_off": cells_off, "areas_off": areas_off, "doors": doors, "tail": tail}


def read_loud(r):
    out = []
    for _ in range(r.u("H")):
        sid, b, tp = r.u("IBB")
        timing = r.u("HHH") if tp == 2 else None
        sh = r.u("B")
        if sh == 0:
            s = r.u("HHB")
            pts = [r.u("hh") for _ in range(r.u("H"))]
            pad = r.u("B")
            vol = r.u("HHH")
        c, modes = r.u("BI")
        out.append({"id": sid, "type": tp, "shape": sh, "modes": modes})
    return out


def parse_rhm(path: Path, prof):
    d = path.read_bytes()
    root = d[:4].decode("latin1")
    sz, rver = struct.unpack_from("<II", d, 4)
    assert root == "DUTY" and rver == 2 and sz + 8 == len(d)
    chunks = walk_chunks(d, 12, len(d))
    out = {}
    for tag, s, e, ver in chunks:
        r = R(d, s, e)
        if tag == "FOOT":
            out["FOOT"] = {"proto_id": r.u("I"), "mode": r.u("I"), "level": r.str16(), "u32": r.u("I")}
        elif tag == "POUF":
            out["POUF"] = [read_patch(r) for _ in range(r.u("H"))]
        elif tag == "BOYZ":
            n = r.u("H")
            subs = walk_chunks(d, r.o, e)
            assert len(subs) == n
            b = {}
            for st, ss, se, sver in subs:
                sr = R(d, ss, se)
                cnt = sr.u("H")
                if st == "MEOW":
                    assert cnt == 0
                    b["MEOW"] = []
                elif st == "SCOT":
                    scots = []
                    for _ in range(cnt):
                        x, y, a, bfield, c, area, layer, light = sr.u("hhIIHHHI")
                        fl = sr.u("10B")
                        nm = sr.str16() if sr.u("B") else None
                        last = sr.u("B")
                        scots.append({"x": x, "y": y, "dir": a, "action": bfield, "sight_area": c,
                                      "area": area, "layer": layer, "light": light, "flags": fl, "name": nm, "last": last})
                    b["SCOT"] = scots
                elif st == "TOTO":
                    totos = []
                    for _ in range(cnt):
                        x, y, dr, act, sa, ar, ly, lt, tp = sr.u("hhIIhhHII")
                        u3c = sr.u("I")
                        nm = sr.str16() if sr.u("B") else None
                        totos.append({"x": x, "y": y, "dir": dr, "action": act, "sight_area": sa,
                                      "area": ar, "layer": ly, "light": lt, "type": tp, "u3c": u3c, "script": nm})
                    b["TOTO"] = totos
                elif st == "OILE":
                    oiles = []
                    for _ in range(cnt):
                        x, y, dr, act, sa, ar, ly, lt, tp = sr.u("hhIIhhHII")
                        pth, wlth = sr.u("hI")
                        lists = None
                        if prof["civilians"][tp]["kind"] == 4:
                            lists = [[sr.u("H") for _ in range(sr.u("H"))] for _ in range(10)]
                        nm = sr.str16() if sr.u("B") else None
                        oiles.append({"x": x, "y": y, "dir": dr, "action": act, "sight_area": sa,
                                      "area": ar, "layer": ly, "light": lt, "type": tp, "path": pth,
                                      "wealth": wlth, "lists": lists, "script": nm})
                    b["OILE"] = oiles
                elif st == "BORG":
                    borgs = []
                    for _ in range(cnt):
                        x, y, dr, act, sa, ar, ly, lt, tp = sr.u("hhIIhhHII")
                        ba38, ua20, u4c0, wlth = sr.u("BIII")
                        squad = [sr.u("H") for _ in range(sr.u("H"))]
                        pth, pth2 = sr.u("hh")
                        nm = sr.str16() if sr.u("B") else None
                        borgs.append({"x": x, "y": y, "dir": dr, "action": act, "sight_area": sa,
                                      "area": ar, "layer": ly, "light": lt, "type": tp, "b_a38": ba38,
                                      "u_a20": ua20, "u_4c0": u4c0, "wealth": wlth, "squad": squad,
                                      "path": pth, "path2": pth2, "script": nm})
                    b["BORG"] = borgs
                elif st == "BOOM":
                    booms = []
                    for _ in range(cnt):
                        x, y, z, dr, anim, sa, ar, ly = sr.u("hhhIIhhH")
                        rhs, obj = sr.str16(), sr.str16()
                        u168 = sr.u("I")
                        hx, hy = sr.u("hh")
                        u2 = sr.u("HH")
                        bp, _ = sr.poly()
                        fl = sr.u("B")
                        nm = sr.str16() if sr.u("B") else None
                        booms.append({"x": x, "y": y, "z": z, "dir": dr, "anim": anim, "sight_area": sa,
                                      "area": ar, "layer": ly, "rhs": rhs, "object": obj, "u168": u168,
                                      "hit": (hx, hy), "u2": u2, "poly": bp, "flag": fl, "script": nm})
                    b["BOOM"] = booms
                else:
                    raise ValueError(f"unknown BOYZ sub {st!r}")
                assert sr.o == se, f"{path.name} BOYZ/{st}: leftover {se - sr.o}"
            out["BOYZ"] = b
            r.o = e
        elif tag == "ZORG":
            out["ZORG"] = [{"type": r.u("H"), "value": r.u("H"), "x": r.u("H"), "y": r.u("H"),
                            "dir": r.u("I"), "u": r.u("I"), "sight": r.u("h"), "area": r.u("h"), "layer": r.u("H")}
                           for _ in range(r.u("H"))]
        elif tag == "HIRN":
            n = r.u("H")
            subs = walk_chunks(d, r.o, e)
            assert len(subs) == n
            h = {}
            for st, ss, se, sver in subs:
                sr = R(d, ss, se)
                cnt = sr.u("H")
                if st == "HOLE":
                    h["HOLE"] = [sr.u("hhHHH") for _ in range(cnt)]
                elif st == "BUSH":
                    h["BUSH"] = [sr.u("hhhH") for _ in range(cnt)]
                elif st == "POW ":
                    h["POW "] = [sr.u("hhIIHhH") for _ in range(cnt)]
                elif st == "NLIP":
                    nlips = []
                    for _ in range(cnt):
                        ar, u = sr.u("hH")
                        np, _ = sr.poly()
                        pts = [sr.u("HHhHBH") for _ in range(sr.u("H"))]
                        nlips.append({"area": ar, "u": u, "poly": np, "points": pts})
                    h["NLIP"] = nlips
                else:
                    raise ValueError(f"unknown HIRN sub {st!r}")
                assert sr.o == se
            out["HIRN"] = h
            r.o = e
        elif tag == "RAIL":
            paths = []
            for _ in range(r.u("H")):
                wps = []
                for _ in range(r.u("H")):
                    x, y, ar, u, is_sc = sr.u("hhHHB") if False else r.u("hhHHB")
                    b = r.b(r.u("H"))
                    wps.append({"x": x, "y": y, "area": ar, "u": u, "is_script": is_sc, "data": b})
                paths.append(wps)
            out["RAIL"] = paths
        elif tag == "SKRO":
            skros = []
            for _ in range(r.u("H")):
                x, y, dr, act, sa, ar, ly = r.u("hhIIhhH")
                b16c = r.u("BBB")
                b16f, fl = r.u("BB")
                nm = r.str16() if r.u("B") else None
                skros.append({"x": x, "y": y, "dir": dr, "action": act, "sight_area": sa, "area": ar,
                              "layer": ly, "b16c": b16c, "b16f": b16f, "flag": fl, "script": nm})
            out["SKRO"] = skros
        elif tag == "TING":
            tings = []
            for _ in range(r.u("H")):
                # Read exactly 2 nested chunks: FLIM then WOAW
                def next_chunk(off):
                    tg = d[off : off + 4].decode("latin1")
                    sz, ver = struct.unpack_from("<II", d, off + 4)
                    return tg, off + 12, off + 8 + sz, ver
                flim_t, fs, fe, _ = next_chunk(r.o)
                woaw_t, ws, we, _ = next_chunk(fe)
                assert flim_t == "FLIM" and woaw_t == "WOAW"
                fr = R(d, fs, fe)
                els = [read_element(fr) for _ in range(fr.u("H"))]
                assert fr.o == fe
                wr = R(d, ws, we)
                wobs = wr.u("H")
                assert wr.o == we and wobs == 0
                r.o = we
                tp, _ = r.poly()
                px, py = r.u("hh")
                pa = r.u("hh") if r.u("B") else None
                pb = r.u("hh") if r.u("B") else None
                pth, pstart, uu, sa = r.u("HIIh")
                tings.append({"elements": els, "poly": tp, "x": px, "y": py, "pos_a": pa, "pos_b": pb,
                              "path": pth, "path_start": pstart, "u": uu, "sight_area": sa})
            out["TING"] = tings
        elif tag == "GULP":
            pts = [r.u("hhhH") for _ in range(r.u("H"))]
            secs = []
            for _ in range(r.u("H")):
                sp, _ = r.poly()
                sid, ly = r.u("HH")
                nm = r.str16() if r.u("B") else None
                secs.append({"poly": sp, "id": sid, "layer": ly, "script": nm})
            out["GULP"] = {"points": pts, "sectors": secs}
        elif tag == "CAVE":
            out["CAVE"] = [{"actors": [r.u("H") for _ in range(r.u("H"))], "flag": r.u("B")} for _ in range(r.u("H"))]
        else:
            raise ValueError(f"unknown rhm chunk {tag!r}")
        assert r.o == e, f"rhm {path.name} {tag}: leftover {e - r.o}"
    return out


def parse_scb_classes(path: Path):
    d = path.read_bytes()
    r = R(d)
    assert r.b(8) == b"SBSCRIPT"
    ver = r.u("f")
    n = r.u("I")
    classes = {}
    for _ in range(n):
        src = r.str32()
        cname = r.str32()
        nv, vsz = r.u("II")
        for _ in range(nv):
            r.u("B")
            r.b(r.u("B"))
            r.str32()
            r.u("I")
        nf = r.u("I")
        for _ in range(nf):
            r.str32()
            r.b(24)
        nq = r.u("I")
        r.b(nq * 9)
        classes[cname] = True
    return classes


def main():
    prof = parse_profile()
    print(f"profile.cpf: sec1={prof['n1']}, sec2={prof['n2']}, pcs={len(prof['pcs'])}, "
          f"soldiers={len(prof['soldiers'])}, sec5={prof['sec5_count']} ({prof['sec5_len']}B), "
          f"civilians={len(prof['civilians'])}")

    # Check profile .rhs existence
    missing_prof_rhs = []
    for tbl, name in [(prof["pcs"], "pc"), (prof["soldiers"], "soldier"), (prof["civilians"], "civilian")]:
        for i, e in enumerate(tbl):
            if ci_lookup(DATA, "Characters", f"{e['rhs']}.rhs") is None:
                missing_prof_rhs.append((name, i, e["rhs"]))
    print(f"profile missing .rhs: {missing_prof_rhs}")

    rhp_files = sorted(LEVELS.glob("*.rhp"))
    rhm_files = sorted(LEVELS.glob("*.rhm"))
    print(f"Found {len(rhp_files)} .rhp and {len(rhm_files)} .rhm files")

    levels = {}
    for f in rhp_files:
        levels[f.stem.lower()] = parse_rhp(f)

    rhs_cache = {}
    def get_rhs(folder_parts, stem):
        key = (folder_parts, stem.lower())
        if key not in rhs_cache:
            p = ci_lookup(DATA, *folder_parts, f"{stem}.rhs")
            rhs_cache[key] = parse_rhs_objects(p) if p else None
        return rhs_cache[key]

    def get_anim_rhs(stem, mode):
        modes = [(1, "Day"), (2, "Fog"), (4, "Night"), (8, "Attack"),
                 (0x10, "Custom1"), (0x20, "Custom2"), (0x40, "Custom3"), (0x80, "Custom4")]
        dirs = [dn for bit, dn in modes if mode & bit]
        if "Day" not in dirs:
            dirs.append("Day")
        for dn in dirs:
            r = get_rhs(("Animations", dn), stem)
            if r is not None:
                return r, dn
        return None, None

    counts = Counter()
    oob_backdrop = []
    not_on_walk = defaultdict(list)
    area_idx_stats = defaultdict(Counter)
    sight_area_stats = defaultdict(list)
    bad_rails = []
    bad_squads = []
    squad_details = []
    bad_rhs = []
    bad_scripts = []
    cave_stats = []
    borg_path2_vals = Counter()
    borg_extra_fields = {"b_a38": Counter(), "u_a20": [], "u_4c0": Counter()}
    scot_last_vals = []
    skro_actions = Counter()
    ting_details = []
    missing_scb = []

    # Also check FLIM/TUPO/POUF rhs
    for lname, lv in levels.items():
        w, h, _ = backdrop_size(lname, 1)
        for kind_name, items in [("FLIM", lv["FLIM"]), ("TUPO", [p["element"] for p in lv["TUPO"]])]:
            for idx, el in enumerate(items):
                r, _ = get_anim_rhs(el["rhs"], 1)
                if r is None:
                    bad_rhs.append((lname, kind_name, idx, el["rhs"], el["object"], "missing_file"))
                elif el["object"] not in r:
                    # Try case-insensitive
                    if not any(k.lower() == el["object"].lower() for k in r):
                        bad_rhs.append((lname, kind_name, idx, el["rhs"], el["object"], "missing_obj"))

    for mf in rhm_files:
        m = parse_rhm(mf, prof)
        ft = m["FOOT"]
        lv = levels[ft["level"].lower()]
        assert ft["proto_id"] == lv["SPOK"]["proto_id"], f"{mf.name}: proto mismatch"
        w, h, mpath = backdrop_size(ft["level"], ft["mode"])
        scb_path = mf.with_suffix(".scb")
        scb_classes = parse_scb_classes(scb_path) if scb_path.exists() else {}

        # Flatten STAT walk areas
        flat_areas = []
        area_layer = []
        for li, layer_areas in enumerate(lv["STAT"]["layers"]):
            for a in layer_areas:
                flat_areas.append(a)
                area_layer.append(li)

        # Also check POUF rhs
        for idx, ptch in enumerate(m["POUF"]):
            el = ptch["element"]
            r, _ = get_anim_rhs(el["rhs"], ft["mode"])
            if r is None:
                bad_rhs.append((mf.name, "POUF", idx, el["rhs"], el["object"], "missing_file"))
            elif el["object"] not in r and not any(k.lower() == el["object"].lower() for k in r):
                bad_rhs.append((mf.name, "POUF", idx, el["rhs"], el["object"], "missing_obj"))

        bz = m["BOYZ"]
        rails = m["RAIL"]

        # Check SCOT
        last_list = [sc["last"] for sc in bz.get("SCOT", [])]
        scot_last_vals.append((mf.name, last_list))

        for sub_name, cls_label in [("SCOT", "hero"), ("TOTO", "pc"), ("OILE", "civilian"),
                                     ("BORG", "soldier"), ("BOOM", "target"), ("SKRO", "scroll"), ("TING", "cart")]:
            recs = bz.get(sub_name, []) if sub_name in ("SCOT", "TOTO", "OILE", "BORG", "BOOM") else m.get(sub_name, [])
            counts[sub_name] += len(recs)
            for idx, rec in enumerate(recs):
                x, y = rec["x"], rec["y"]
                if not (0 <= x < w and 0 <= y < h):
                    oob_backdrop.append((mf.name, sub_name, idx, x, y, w, h))

                # Walk area check
                containing = [ai for ai, a in enumerate(flat_areas) if point_in_area(x, y, a)]
                if not containing:
                    not_on_walk[sub_name].append((mf.name, idx, x, y, rec.get("area"), rec.get("layer")))

                if sub_name != "TING":
                    ar = rec["area"]
                    if sub_name == "SCOT" and ar == 65535:
                        ar = -1
                    if ar == -1:
                        area_idx_stats[sub_name]["minus1"] += 1
                    elif ar in containing:
                        area_idx_stats[sub_name]["match_flat"] += 1
                    else:
                        area_idx_stats[sub_name]["mismatch"] += 1
                        if len(not_on_walk[f"_mismatch_{sub_name}"]) < 5:
                            not_on_walk[f"_mismatch_{sub_name}"].append(
                                (mf.name, idx, x, y, ar, rec["layer"], containing,
                                 [(c, area_layer[c], flat_areas[c]["id"]) for c in containing])
                            )

                # sight_area check
                sa = rec["sight_area"]
                if sub_name == "SCOT" and sa == 65535:
                    sa = -1
                if sa != -1:
                    sight_area_stats[sub_name].append((mf.name, sa, len(lv["WOAW"]["areas"]), len(lv["WOAW"]["obstacles"]), len(lv["FACE"]), len(flat_areas)))

                # script name check
                sc_name = rec.get("name") if sub_name == "SCOT" else rec.get("script")
                if sc_name:
                    if sc_name not in scb_classes:
                        bad_scripts.append((mf.name, sub_name, idx, sc_name))

        # Check BORG specifics
        borgs = bz.get("BORG", [])
        for idx, rec in enumerate(borgs):
            borg_extra_fields["b_a38"][rec["b_a38"]] += 1
            borg_extra_fields["u_a20"].append(rec["u_a20"])
            borg_extra_fields["u_4c0"][rec["u_4c0"]] += 1
            if rec["path"] != -1 and not (0 <= rec["path"] < len(rails)):
                bad_rails.append((mf.name, "BORG.path", idx, rec["path"], len(rails)))
            if rec["path2"] == -1:
                borg_path2_vals["minus1"] += 1
            elif not (0 <= rec["path2"] < len(rails)):
                bad_rails.append((mf.name, "BORG.path2", idx, rec["path2"], len(rails)))
                borg_path2_vals["oob"] += 1
            else:
                borg_path2_vals["valid"] += 1
            if rec["squad"]:
                code = prof["soldiers"][rec["type"]]["code"]
                squad_details.append((mf.name, idx, code, rec["squad"]))
                for sq in rec["squad"]:
                    if sq >= len(borgs) or sq == idx:
                        bad_squads.append((mf.name, idx, sq, len(borgs)))

        for idx, rec in enumerate(bz.get("OILE", [])):
            if rec["path"] != -1 and not (0 <= rec["path"] < len(rails)):
                bad_rails.append((mf.name, "OILE.path", idx, rec["path"], len(rails)))

        for idx, rec in enumerate(bz.get("BOOM", [])):
            r = get_rhs(("Characters",), rec["rhs"])
            loc = "Characters"
            if r is None or (rec["object"] not in r and not any(k.lower() == rec["object"].lower() for k in r)):
                r2, dn = get_anim_rhs(rec["rhs"], ft["mode"])
                if r2 is None:
                    bad_rhs.append((mf.name, "BOOM", idx, rec["rhs"], rec["object"], "missing_file"))
                    continue
                r = r2
                loc = f"Animations/{dn}"
            obj_match = next((k for k in r if k.lower() == rec["object"].lower()), None)
            if obj_match is None:
                bad_rhs.append((mf.name, "BOOM", idx, rec["rhs"], rec["object"], f"missing_obj_in_{loc}"))
            else:
                anims = {g[0] for g in r[obj_match]["groups"]}
                if rec["anim"] not in anims:
                    bad_rhs.append((mf.name, "BOOM", idx, rec["rhs"], rec["object"], f"missing_anim_{rec['anim']}_have_{sorted(anims)}"))

        for idx, rec in enumerate(m.get("SKRO", [])):
            skro_actions[rec["action"]] += 1

        for idx, rec in enumerate(m.get("TING", [])):
            if not (0 <= rec["path"] < len(rails)):
                bad_rails.append((mf.name, "TING.path", idx, rec["path"], len(rails)))
            else:
                if rec["path_start"] >= len(rails[rec["path"]]):
                    bad_rails.append((mf.name, "TING.path_start", idx, rec["path_start"], len(rails[rec["path"]])))
            for el in rec["elements"]:
                r, _ = get_anim_rhs(el["rhs"], ft["mode"])
                if r is None:
                    bad_rhs.append((mf.name, "TING", idx, el["rhs"], el["object"], "missing_file"))
                elif el["object"] not in r and not any(k.lower() == el["object"].lower() for k in r):
                    bad_rhs.append((mf.name, "TING", idx, el["rhs"], el["object"], "missing_obj"))
            ting_details.append((mf.name, rec["x"], rec["y"], rec["path"], rec["path_start"], rec["u"], rec["sight_area"]))

        # CAVE vs FARM
        cave = m.get("CAVE", [])
        farm = lv["FARM"]
        all_cave_actors = [ai for c in cave for ai in c["actors"]]
        cave_stats.append((mf.name, len(cave), len(farm), max(all_cave_actors) if all_cave_actors else None,
                           len(bz.get("OILE", [])), len(bz.get("BORG", [])),
                           len(bz.get("SCOT", [])) + len(bz.get("TOTO", [])) + len(bz.get("OILE", [])) + len(bz.get("BORG", []))))

    print("\n--- Actor counts ---")
    print(dict(counts))
    print(f"\n--- Out of backdrop bounds ({len(oob_backdrop)}) ---")
    for x in oob_backdrop[:20]:
        print(" ", x)
    print("\n--- Not on any walk area ---")
    for k, v in not_on_walk.items():
        if not k.startswith("_"):
            print(f"  {k}: {len(v)} off walk area, e.g. {v[:5]}")
    print("\n--- Area index stats (flat STAT areas) ---")
    for k, v in area_idx_stats.items():
        print(f"  {k}: {dict(v)}")
        if f"_mismatch_{k}" in not_on_walk:
            for ex in not_on_walk[f"_mismatch_{k}"]:
                print("    ex:", ex)
    print("\n--- sight_area ranges ---")
    for k, v in sight_area_stats.items():
        vals = [x[1] for x in v]
        over_woaw_areas = sum(1 for x in v if x[1] >= x[2])
        over_woaw_obs = sum(1 for x in v if x[1] >= x[3])
        over_face = sum(1 for x in v if x[1] >= x[4])
        over_stat = sum(1 for x in v if x[1] >= x[5])
        print(f"  {k}: n={len(v)} min={min(vals)} max={max(vals)} | >=woaw_areas:{over_woaw_areas} >=woaw_obs:{over_woaw_obs} >=face:{over_face} >=stat:{over_stat}")
    print(f"\n--- Bad RAIL refs ({len(bad_rails)}) ---")
    print(" ", bad_rails[:10])
    print(f"BORG.path2 vals: {dict(borg_path2_vals)}")
    print(f"BORG b_a38={dict(borg_extra_fields['b_a38'])}, u_4c0={dict(borg_extra_fields['u_4c0'])}, u_a20={min(borg_extra_fields['u_a20'])}..{max(borg_extra_fields['u_a20'])}")
    print(f"\n--- Bad squads ({len(bad_squads)}) --- total non-empty squads: {len(squad_details)}")
    print("  bad:", bad_squads[:10])
    print("  squad leader codes:", Counter(x[2] for x in squad_details))
    print(f"\n--- Bad .rhs / objects / anims ({len(bad_rhs)}) ---")
    for x in bad_rhs[:30]:
        print(" ", x)
    print(f"\n--- Script names missing from .scb ({len(bad_scripts)}) ---")
    for x in bad_scripts[:30]:
        print(" ", x)
    print("\n--- CAVE vs FARM ---")
    mism = [x for x in cave_stats if x[1] != x[2]]
    print(f"  len(CAVE)!=len(FARM): {mism}")
    for x in cave_stats:
        if x[3] is not None and x[3] >= x[5]:
            print("  CAVE max >= len(BORG):", x)
    print("  CAVE sample:", [x for x in cave_stats if x[3] is not None][:8])
    print(f"\n--- SKRO actions: {dict(skro_actions)} ---")
    print(f"--- TING details ({len(ting_details)}): {ting_details} ---")
    print(f"--- SCOT last values summary: non-(0..0,single 1) = {[x for x in scot_last_vals if Counter(x[1])[1] != 1 or any(v not in (0,1) for v in x[1])]} ---")


if __name__ == "__main__":
    main()
