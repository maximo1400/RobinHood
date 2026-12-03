#!/usr/bin/env python3
"""Robin Hood: The Legend of Sherwood level (.rhp) and mission (.rhm) parser.

File layout (observed, Toolbox.cpp chunk reader FUN_005e1d50/FUN_005e1d00/FUN_005e20c0):
    chunk  = char tag[4] (FourCC, stored in reading order, e.g. b"MEUH")
             u32 size      (bytes that follow the size field; includes the version)
             u32 version
             payload
    .rhp = MEUH v2 { SPOK STAT TEXT WOAW '007 ' FACE FLIM FARM ' AZ ' DARK TUPO LOUD PPPP }
    .rhm = DUTY v2 { FOOT POUF BOYZ ZORG HIRN RAIL SKRO TING GULP CAVE }
Sub-chunks are NOT nested chunk lists: each payload is a bespoke serialization (see notes/levels.md).
.rhm parsing reads DATA/Configuration/profile.cpf (character type tables): OILE record length depends on it.
All integers little-endian. Coordinates are map pixels (same space as the .map backdrop).

Usage:
    rhlevel.py tags [DIR]                 inventory of chunk tags over all .rhp/.rhm
    rhlevel.py dump FILE [--json OUT]     parse every chunk, print summary (or write JSON; .rhm JSON gets "actors")
    rhlevel.py actors RHM [--json OUT]    unified actor list (heroes, PCs, civilians, soldiers, targets,
                                          scrolls, carts) as stable JSON; fields in notes/levels.md
    rhlevel.py check [FILE...]            verify every chunk parses to its exact end (default: all of
                                          game/DATA/Levels) and print a summary line
    rhlevel.py overlay RHP MAP OUT.png [--rhm RHM] [--scale N]
                                          render walk areas / objects over the backdrop
"""
import json
import struct
import sys
from pathlib import Path


class ParseError(Exception):
    pass


class R:
    """Little-endian cursor."""

    def __init__(self, data, off=0, end=None):
        self.d = data
        self.o = off
        self.end = len(data) if end is None else end

    def u(self, fmt):
        st = struct.Struct("<" + fmt)
        if self.o + st.size > self.end:
            raise ParseError(f"read past end at {self.o:#x}")
        v = st.unpack_from(self.d, self.o)
        self.o += st.size
        return v if len(v) > 1 else v[0]

    def u8(self): return self.u("B")
    def u16(self): return self.u("H")
    def s16(self): return self.u("h")
    def u32(self): return self.u("I")
    def f32(self): return self.u("f")

    def bytes(self, n):
        if self.o + n > self.end:
            raise ParseError(f"read past end at {self.o:#x}")
        b = self.d[self.o:self.o + n]
        self.o += n
        return b

    def str16(self):
        """u16 length + chars, no terminator (Toolbox FUN_005e0c90)."""
        return self.bytes(self.u16()).decode("latin1")

    def list(self, fn, count_fmt="H"):
        return [fn() for _ in range(self.u(count_fmt))]


# ---------------------------------------------------------------- chunk walker

def walk_chunks(data, off=0, end=None):
    """Yield (tag, payload_start, payload_end, version) for a flat run of chunks."""
    end = len(data) if end is None else end
    while off < end:
        if off + 12 > end:
            raise ParseError(f"truncated chunk header at {off:#x}")
        tag = data[off:off + 4].decode("latin1")
        size, ver = struct.unpack_from("<II", data, off + 4)
        cend = off + 8 + size
        if cend > end:
            raise ParseError(f"chunk {tag!r} at {off:#x} overruns parent")
        yield tag, off + 12, cend, ver
        off = cend


def read_container(data):
    """Return (root_tag, root_version, [(tag, start, end, version), ...])."""
    root = data[0:4].decode("latin1")
    size, ver = struct.unpack_from("<II", data, 4)
    if size + 8 != len(data):
        raise ParseError(f"root size {size} != file size-8 {len(data) - 8}")
    return root, ver, list(walk_chunks(data, 12, len(data)))


# ------------------------------------------------------------- shared records

def poly(r):
    """Polygon (FUN_0057cd60, vtable slot 1 of every RHsector/area class).
    u8 pad, u16 n, n*(s16 x, s16 y), u8 pad. Pad bytes look like uninitialised junk."""
    r.u8()
    pts = [r.u("hh") for _ in range(r.u16())]
    r.u8()
    return pts


def sprite2(r):
    """RHsprite base in mode 2 (FUN_005bc920 + FUN_005b6790 case 2), used by elements/patches.
    rhs = .rhs file stem under Data/Animations/<Day|Fog|Night>/, object = object name inside it.
    Modes 0/1 (characters) and 3 (objects) read more fields; see notes/levels.md."""
    s = {"rhs": r.str16(), "object": r.str16()}
    s["x"], s["y"], s["z"] = r.u("hhH")
    return s


def element(r):
    """RHelement (vtable+0x38 = 0x4a9ec0): sprite(mode 2) + 3 flags + occlusion line/polygon."""
    s = sprite2(r)
    s["flags"] = r.u("BBB")
    s["poly"] = poly(r)
    return s


def door(r):
    """Building door / lift stop (FUN_0051b2a0). Field meanings partly inferred."""
    d = {"type": r.u8(), "flags": r.u("BBBBBBBBB"), "poly": poly(r)}
    d["a"] = r.u("hhHH")   # x, y, area-index, layer (0x51b41e)
    d["b"] = r.u("hh")     # x, y (door point, +0x94/+0x98)
    d["c"] = r.u("hhHH")   # x, y, area-index, layer (other side)
    return d


# ------------------------------------------------------------- .rhp chunks

def p_SPOK(r, ver):  # FUN_004c38d0 "Loading misc info"
    return {"proto_id": r.u32(), "flag": r.u8(), "value": r.u32()}


def p_STAT(r, ver):  # FUN_004c3630 -> FUN_004eb120 (areas) + FUN_00558670 (pathfinder graph)
    layers = []
    for _ in range(r.u16()):
        areas = []
        for _ in range(r.u16()):
            a = {"kind": r.u8(), "id": r.u32(), "poly": poly(r)}
            a["segments"] = [r.u("hhhh") for _ in range(r.u16())]
            a["flag"] = r.u32()
            a["holes"] = []
            for _ in range(r.u16()):
                a["holes"].append({"id": r.u32(), "poly": poly(r)})
            areas.append(a)
        layers.append(areas)
    vecs = [r.u("ff") for _ in range(r.u16())]
    graph = []
    for _ in range(r.u16()):
        la = []
        for _ in range(r.u16()):
            ar = []
            for _ in range(r.u16()):
                nodes = []
                for _ in range(r.u16()):
                    n = {"bytes": list(r.bytes(r.u16()))}
                    n["pos"] = r.u("hh")
                    n["p1"] = r.u("hh")
                    n["p2"] = r.u("hh")
                    n["u32"] = r.u32()
                    n["links"] = [r.u16() for _ in range(r.u16())]
                    nodes.append(n)
                ar.append(nodes)
            la.append(ar)
        graph.append(la)
    edges = []
    for _ in range(r.u16()):
        e = {"from": r.u("HHHH"), "to": r.u("HHHH"), "a": r.u32(), "b": r.u32()}
        e["list"] = [r.u16() for _ in range(r.u16())]
        edges.append(e)
    extra = []
    for _ in range(r.u16()):
        c = r.u8()
        if c == 0xFF:
            extra.append(None)
        else:
            x = {"c": c, "d": r.u8()}
            x["l1"] = list(r.bytes(r.u16()))
            x["l2"] = list(r.bytes(r.u16()))
            extra.append(x)
    return {"layers": layers, "vecs": vecs, "graph": graph, "edges": edges, "edge_extra": extra}


def p_TEXT(r, ver):  # FUN_004eb830 "Loading material": ground material polygons
    return [{"material": r.u8(), "poly": poly(r)} for _ in range(r.u16())]


def p_WOAW(r, ver):  # FUN_004ef340 "Loading sight info" (RHsightobstacle.cpp FUN_005a3810)
    areas = [r.u16() for _ in range(r.u16())]
    obs = [woaw_obstacle(r) for _ in range(r.u16())]
    return {"areas": areas, "obstacles": obs}


def woaw_obstacle(r):  # FUN_005a3810
    o = {"pts": [r.u("ffff") for _ in range(r.u16())]}  # x, y, z(<0.1 -> 0), y2 (y - height?)
    o["p0"] = r.u("fff")
    o["p1"] = r.u("fff")
    if r.u8():
        o["link"] = r.u("HH")
    o["b"] = r.u("BBBBB")
    o["areas"] = [r.u16() for _ in range(r.u16())]
    return o


def p_007(r, ver):  # FUN_004ed9b0 "Loading bond info" (FUN_0051faf0): links between WOAW sight obstacles
    out = []
    for _ in range(r.u16()):
        out.append({"p0": r.u("hh"), "p1": r.u("hh"), "area0": r.s16(), "area1": r.s16(),
                    "layer": r.u16()})
    return out


def p_FACE(r, ver):  # FUN_004fbc30 "Loading mask and sector info" (RHmask.cpp FUN_00523df0)
    out = []
    for _ in range(r.u16()):
        m = {"layer": r.u16(), "flags": r.u8()}
        if m["flags"] & 1:
            m["poly1"] = poly(r)
        if m["flags"] & 2:
            m["poly2"] = poly(r)
        m["pos"] = r.u("hh")
        m["vec"] = r.u("hh")
        m["mask"] = r.bytes(r.u16()).hex()
        if m["flags"] & 0x10:
            m["areas"] = [r.u16() for _ in range(r.u16())]
        out.append(m)
    return out


def p_FLIM(r, ver):  # FUN_004c3680 "Loading elements": static sprites from .rhs
    return [element(r) for _ in range(r.u16())]


def p_FARM(r, ver):  # FUN_004ebc80 "Loading buildings"
    out = []
    for _ in range(r.u16()):
        kind = r.u8()
        out.append({"building": kind != 0, "doors": [door(r) for _ in range(r.u16())]})
    return out


def p_AZ(r, ver):  # FUN_004ebbd0 "Loading lifts": area index + area vfunc+0x10 (FUN_0057e060)
    out = []
    for _ in range(r.u16()):
        lift = {"area": r.u16(), "skip": r.u16(), "type": r.u8(), "poly": poly(r)}
        lift["stops"] = [door(r) for _ in range(r.u16())]
        lift["tail"] = r.u16()
        out.append(lift)
    return out


def p_DARK(r, ver):  # FUN_004ebab0: shadow/dark zones, enabled per lighting mode
    return [{"layer": r.u16(), "poly": poly(r), "modes": r.u32()} for _ in range(r.u16())]


def patch(r):
    """Background patch (FUN_0054eea0): animated/state overlay sprite on the backdrop."""
    p = {"element": element(r), "b2": r.u8()}
    v = r.u32()
    p["frames"] = v
    if v:
        p["range"] = r.u("HH")
    p["anim"] = r.u("BBB")
    p["pos"] = r.u("hh")
    p["u13e"], p["u13c"] = r.u("HH")
    p["flags"] = r.u("BB")
    p["cells_on"] = [r.u("HH") for _ in range(r.u16())]
    p["areas_on"] = [r.u16() for _ in range(r.u16())]
    p["poly_44a"] = poly(r)
    p["poly_42a"] = poly(r)
    p["cells_off"] = [r.u("HH") for _ in range(r.u16())]
    p["areas_off"] = [r.u16() for _ in range(r.u16())]
    p["poly_44b"] = poly(r)
    p["poly_42b"] = poly(r)
    p["poly_184"] = poly(r)
    p["poly_84"] = poly(r)
    p["b4"] = r.u("BB")
    p["doors"] = [r.u16() for _ in range(r.u16())]
    p["tail"] = r.u16()
    return p


def p_TUPO(r, ver):  # FUN_004c3930(.,1) "Loading background patch"
    return [patch(r) for _ in range(r.u16())]


def p_LOUD(r, ver):  # FUN_005a8470 -> FUN_005b4b50 "Loading sound sources" (FUN_005b3f30)
    out = []
    for _ in range(r.u16()):
        s = {"sound": r.u32(), "b": r.u8(), "type": r.u8()}
        if s["type"] == 2:
            s["timing"] = r.u("HHH")
        s["shape"] = r.u8()
        if s["shape"] == 0:
            s["s"] = r.u("HHB")
            s["poly"] = [r.u("hh") for _ in range(r.u16())]
            r.u8()
            s["vol"] = r.u("HHH")
        s["c"] = r.u8()
        s["modes"] = r.u32()
        out.append(s)
    return out


def jump_end(r):  # FUN_0051e230
    return {"p": r.u("hhh"), "q": r.u("hhh"), "zone": r.u16()}  # index into PPPP zones


def p_PPPP(r, ver):  # FUN_004fb510: jump zones (RHfastfindgrid "Jump zone")
    zones = []
    for _ in range(r.u16()):
        zones.append({"poly": poly(r), "area": r.u16(), "id": r.u16(), "b": r.u8()})
    jumps = []
    for _ in range(r.u16()):
        jumps.append({"a": jump_end(r), "b": jump_end(r), "kind": r.u8()})
    return {"zones": zones, "jumps": jumps}


# ------------------------------------------------------------- .rhm chunks

def p_FOOT(r, ver):  # FUN_004c1ab0: mission header
    return {"proto_id": r.u32(), "mode": r.u32(), "level": r.str16(), "u32": r.u32()}


def p_POUF(r, ver):  # same serializer as TUPO
    return [patch(r) for _ in range(r.u16())]


def subchunks(r, handlers, where):
    """u16 count + count nested chunks (tag,size,version,payload)."""
    n = r.u16()
    out = []
    for tag, s, e, ver in walk_chunks(r.d, r.o, r.end):
        if len(out) == n:
            break
        fn = handlers.get(tag)
        sub = R(r.d, s, e)
        item = {"tag": tag, "version": ver}
        if fn:
            item["data"] = fn(sub)
            if sub.o != e:
                raise ParseError(f"{where}/{tag}: {e - sub.o} bytes left")
        else:
            item["count"] = struct.unpack_from("<H", r.d, s)[0] if e - s >= 2 else None
            item["raw"] = r.d[s:e].hex()
        out.append(item)
        r.o = e
    if len(out) != n:
        raise ParseError(f"{where}: expected {n} sub-chunks, got {len(out)}")
    return out


def scot(r):
    """Player hero start (FUN_004c2200, "Beam me at" errors)."""
    h = {"x": r.s16(), "y": r.s16(), "a": r.u32(), "b": r.u32(), "c": r.u16(),
         "area": r.u16(), "layer": r.u16(), "light": r.u32(), "flags": list(r.u("10B"))}
    if r.u8():
        h["name"] = r.str16()
    h["last"] = r.u8()
    return h


# ------------------------------------------------------------- character profiles

class Profile:
    """Character type tables from DATA/Configuration/profile.cpf (RHProfileManager.cpp, FUN_00564580).
    The engine's singleton DAT_006c0e84 holds vectors: +0x34 sec1, +0x44 sec2, +0x14 PCs, +0x24 soldiers,
    (+0x54? sec5, not decoded), +0x64 civilians. Mission actors index these tables with their u32 `type`.
    Section readers (in file order): FUN_00568e00, FUN_00569f40, FUN_00565490 (PC), FUN_0056a7d0 (soldier),
    FUN_00566570 (sec5, skipped by locating the civilian table from the end), FUN_00564ea0 (civilian)."""

    def __init__(self, path):
        d = Path(path).read_bytes()
        r = R(d)
        n = r.u32(); r.o += n * 348            # sec1: 0x15c-byte records (13 u16, 2 u8, 2 u16, 10 x 32 bytes)
        n = r.u32(); r.o += n * 81             # sec2: 81-byte records
        self.pcs = [self._pc(r) for _ in range(r.u32())]
        self.soldiers = [self._soldier(r) for _ in range(r.u32())]
        self.civilians = self._find_civilians(d, r.o)

    @staticmethod
    def _common(r):
        return {"rhs": r.str16(), "name_fr": r.str16(), "label": r.str16()}

    def _pc(self, r):  # FUN_00565490
        p = self._common(r)
        p["b34"], p["hero"] = r.u8(), r.u8()        # +0x35 != 0: full hero (else spawned helper)
        p["stats"] = list(r.u("HHH"))
        p["code"] = r.bytes(4).decode("latin1")     # e.g. PCRH, PCLJ
        p["rest"] = list(r.u("IIIHIHIHIIIIB"))
        p["bound"] = list(r.u("ffffB"))             # SBGeoBound
        p["anchor"] = list(r.u("ff"))               # SBGeoPoint
        p["tail"] = list(r.u("HIIHH"))
        return p

    def _soldier(self, r):  # FUN_0056a7d0
        p = self._common(r)
        p["health"] = r.u16()                        # +0x30 -> vfunc+0xc4 (80..170, VIPs 250) [inf: hit points]
        p["stats"] = list(r.u("HHHH"))
        p["b3a"] = r.u8()
        p["stats2"] = list(r.u("HHH"))
        p["u58"] = r.u32()
        p["code"] = r.bytes(4).decode("latin1")     # +0x44: SDHL halberd, SDSW sword, SDBW bow, SDOF officer,
        #   SDKN knight, SDLN lancer, SDCB crossbow, SDRD rider, SDMD merry man (ally), SDTM trainer, VPxx VIP
        p["u42"] = r.u16()
        p["b5c"] = r.u8()
        p["stats3"] = list(r.u("HHHH"))
        p["u48"], p["u4c"] = r.u32(), r.u32()
        p["light_class"] = r.u8()                    # +0x5d
        p["bound"] = list(r.u("ffffB"))
        p["anchor"] = list(r.u("ff"))
        p["tail"] = list(r.u("HII"))
        return p

    def _find_civilians(self, d, start):  # FUN_00564ea0: last section, runs to EOF
        for off in range(start, len(d) - 4):
            n = struct.unpack_from("<I", d, off)[0]
            if not 0 < n < 200:
                continue
            try:
                r = R(d, off + 4)
                out = []
                for _ in range(n):
                    c = self._common(r)
                    c["kind"], c["u34"] = r.u32(), r.u32()   # +0x30 kind: 4 = beggar (extra lists), 5 = tinted
                    c["code"] = r.bytes(4).decode("latin1")
                    out.append(c)
                if r.o == len(d) and all(c["rhs"].isprintable() and c["rhs"] for c in out):
                    return out
            except ParseError:
                pass
        raise ParseError("civilian table not found in profile.cpf")


_PROFILE = {}


def profile_for(level_path):
    """Profile for the game tree containing level_path (…/DATA/Levels/x.rhm → …/DATA/Configuration/profile.cpf)."""
    p = Path(level_path).resolve().parent.parent / "Configuration" / "profile.cpf"
    if p not in _PROFILE:
        _PROFILE[p] = Profile(p) if p.exists() else None
    return _PROFILE[p]


_CUR = {"profile": None}   # set by parse_file; OILE needs civilian kinds to know the record length


# ------------------------------------------------------------- actors (BOYZ)

def actor_head(r):
    """Common actor header, read by every character class (TOTO FUN_004a0f10, OILE 0x470480, BORG 0x4a1e90;
    SCOT uses the same first 22 bytes). 30 bytes."""
    a = {"x": r.s16(), "y": r.s16()}
    a["dir"] = r.u32()          # facing = dir & 15 (0 = up/north, clockwise, 4 = east; 16 sprite directions)
    a["action"] = r.u32()       # initial action/state id (FUN_004a1450: 0,3,14,45,47,48,134,136,159,162,219,270)
    a["sight_area"] = r.s16()   # index into level table +0x4144 ("projection area"), -1 = none
    a["area"] = r.s16()         # walk area (global index, -1 = default)
    a["layer"] = r.u16()        # -> sprite +0xde (walk layer)
    a["light"] = r.u32()        # -> sprite +0xfc (lighting class, as SCOT)
    a["type"] = r.u32()         # index into the profile.cpf table of the actor's class
    return a


def script_name(r):
    """u8 hasName [str16]: script object name, e.g. "Archer03_80000042" (suffix = .scb object id)."""
    return r.str16() if r.u8() else None


def toto(r):
    """TOTO: extra player characters / merry men (RHelementactorpc.cpp, factory FUN_004a0f10). type -> PC table."""
    a = actor_head(r)
    a["u3c"] = r.u32()
    a["script"] = script_name(r)
    return a


def oile(r):
    """OILE: civilians (rhelementactorcivilian.cpp, class 0xa9c, read 0x470480). type -> civilian table."""
    a = actor_head(r)
    a["path"] = r.s16()         # RAIL path index (vbase+0x4a4), -1 = none
    a["wealth"] = r.u32()       # +0x4f0, summed into the mission total (+0x4a68): money to steal [inf]
    prof = _CUR["profile"]
    if prof is None:
        raise ParseError("OILE needs profile.cpf (civilian kinds)")
    if prof.civilians[a["type"]]["kind"] == 4:   # FUN_00470ca0: beggar -> FUN_00470a10
        a["lists"] = [[r.u16() for _ in range(r.u16())] for _ in range(10)]
    a["script"] = script_name(r)
    return a


def borg(r):
    """BORG: soldiers/enemies (RHelementactorsoldier.cpp, class 0xdd0, read 0x4a1e90). type -> soldier table."""
    a = actor_head(r)
    a["b_a38"] = r.u8()
    a["u_a20"] = r.u32()        # stored as u16 at +0xa20 (0..100)
    a["u_4c0"] = r.u32()        # stored as u8 at vbase+0x4c0 (always 0)
    a["wealth"] = r.u32()       # +0x4f0, summed into mission total like civilians
    a["squad"] = [r.u16() for _ in range(r.u16())]   # BORG indices of soldiers this officer commands [inf]
    a["path"] = r.s16()         # RAIL path index (vbase+0x4a4), -1 = none
    a["path2"] = r.s16()        # vbase+0x4a6: second route index (alarm / archery?) [unk]
    a["script"] = script_name(r)
    return a


def boom(r):
    """BOOM: targets / destructible props (RHelementtarget.cpp, class 0x18c, read FUN_004bb820)."""
    a = {"x": r.s16(), "y": r.s16(), "z": r.s16()}   # z < 0: no height
    a["dir"] = r.u32()
    a["anim"] = r.u32()         # with dir -> FUN_005b76e0
    a["sight_area"] = r.s16()
    a["area"] = r.s16()
    a["layer"] = r.u16()
    a["rhs"] = r.str16()        # sprite file (Data/Characters/<rhs>.rhs)
    a["object"] = r.str16()     # object inside the .rhs
    a["u168"] = r.u32()
    a["hit"] = r.u("hh")        # second point (target centre / hit point) [inf]
    a["u2"] = r.u("HH")
    a["poly"] = poly(r)         # outline (u8 pad, u16 n, pts, u8 pad); min y -> +0xf8 (depth line)
    a["flag"] = r.u8()          # +0xa8
    a["script"] = script_name(r)
    return a


def p_BOYZ(r, ver):  # FUN_004c1be0: actors, as sub-chunks
    return subchunks(r, {
        "SCOT": lambda s: [scot(s) for _ in range(s.u16())],
        "MEOW": lambda s: [None for _ in range(s.u16())],   # skipped by the engine ("Unimplemented chunk")
        "OILE": lambda s: [oile(s) for _ in range(s.u16())],
        "TOTO": lambda s: [toto(s) for _ in range(s.u16())],
        "BORG": lambda s: [borg(s) for _ in range(s.u16())],
        "BOOM": lambda s: [boom(s) for _ in range(s.u16())],
    }, "BOYZ")


def p_ZORG(r, ver):  # FUN_004c2830 -> FUN_004a74f0: bonus elements (RHElementBonus.cpp)
    out = []
    for _ in range(r.u16()):
        out.append({"type": r.u16(), "value": r.u16(), "x": r.u16(), "y": r.u16(),
                    "dir": r.u32(), "u": r.u32(), "sight": r.s16(), "area": r.s16(), "layer": r.u16()})
    return out


def hole(r):  # FUN_005223f0
    return {"x": r.s16(), "y": r.s16(), "area": r.u16(), "a": r.u16(), "b": r.u16()}


def bush(r):  # FUN_005215f0 (0x38 class): bush hiding spot
    return {"x": r.s16(), "y": r.s16(), "area": r.s16(), "layer": r.u16()}


def pow_(r):  # FUN_004faaa0: 'POW ' points (fast-find grid objects, area must have flags 1|2)
    return {"x": r.s16(), "y": r.s16(), "dir": r.u32(), "u": r.u32(), "u2": r.u16(), "area": r.s16(),
            "layer": r.u16()}


def nlip_point(r):  # FUN_005225a0
    return {"x": r.u16(), "y": r.u16(), "area": r.s16(), "u": r.u16(), "shoot": r.u8(), "u2": r.u16()}


def nlip(r):  # FUN_0057f360 (RHsector.cpp, class 0x84): archery path with shooting points
    n = {"area": r.s16(), "u": r.u16(), "poly": poly(r)}
    n["points"] = [nlip_point(r) for _ in range(r.u16())]
    return n


def p_HIRN(r, ver):  # FUN_004fa8e0: hiding places etc. as sub-chunks NLIP/BUSH/HOLE/'POW '
    return subchunks(r, {
        "HOLE": lambda s: [hole(s) for _ in range(s.u16())],
        "BUSH": lambda s: [bush(s) for _ in range(s.u16())],
        "POW ": lambda s: [pow_(s) for _ in range(s.u16())],
        "NLIP": lambda s: [nlip(s) for _ in range(s.u16())],
    }, "HIRN")


def waypoint(r):  # FUN_00551bb0 (RHpath.cpp)
    w = {"x": r.s16(), "y": r.s16(), "area": r.u16(), "u": r.u16(), "is_script": r.u8()}
    b = r.bytes(r.u16())
    w["data"] = b.decode("latin1") if w["is_script"] else b.hex()
    return w


def p_RAIL(r, ver):  # FUN_0051cd10: patrol paths
    return [[waypoint(r) for _ in range(r.u16())] for _ in range(r.u16())]


def p_SKRO(r, ver):  # FUN_004c20a0: scrolls / readable parchments (RHElementScroll.cpp, read FUN_004ba030)
    out = []
    for _ in range(r.u16()):
        a = {"x": r.s16(), "y": r.s16(), "dir": r.u32(), "action": r.u32(), "sight_area": r.s16(),
             "area": r.s16(), "layer": r.u16()}
        a["b16c"] = list(r.u("BBB"))
        a["b16f"] = r.u8()
        a["flag"] = r.u8()      # != 0 -> FUN_004ba7a0(1)
        a["script"] = script_name(r)
        out.append(a)
    return out


def p_TING(r, ver):  # FUN_004c1ee0: mobile objects, i.e. carts (RHelementmobile.cpp, read FUN_004ad5f0)
    out = []
    for _ in range(r.u16()):
        m = {}
        for tag, s, e, v in walk_chunks(r.d, r.o, r.end):   # nested FLIM then WOAW chunk
            sub = R(r.d, s, e)
            if tag == "FLIM":
                m["elements"] = [element(sub) for _ in range(sub.u16())]
            elif tag == "WOAW":
                m["sight_obstacles"] = [woaw_obstacle(sub) for _ in range(sub.u16())]
            if sub.o != e:
                raise ParseError(f"TING/{tag}: {e - sub.o} bytes left")
            r.o = e
            if tag == "WOAW":
                break
        m["poly"] = poly(r)          # footprint: polygon of the area object at +0xec (vfunc+4)
        m["pos"] = r.u("hh")
        m["pos_a"] = r.u("hh") if r.u8() else None
        m["pos_b"] = r.u("hh") if r.u8() else None
        m["path"] = r.u16()          # RAIL path the cart follows (FUN_00550f60)
        m["path_start"] = r.u32()    # +0x184 (FUN_005505b0): waypoint index [inf]
        m["u"] = r.u32()
        m["sight_area"] = r.s16()
        out.append(m)
    return out


def p_GULP(r, ver):  # FUN_004fb8e0: script points + script sectors (RHsector.cpp FUN_0057f8c0)
    pts = [{"x": r.s16(), "y": r.s16(), "area": r.s16(), "layer": r.u16()} for _ in range(r.u16())]
    secs = []
    for _ in range(r.u16()):
        s = {"poly": poly(r), "id": r.u16(), "layer": r.u16()}
        if r.u8():
            s["script"] = r.str16()
        secs.append(s)
    return {"points": pts, "sectors": secs}


def p_CAVE(r, ver):  # FUN_004c1f90: building tenants (actor indices per FARM building)
    out = []
    for _ in range(r.u16()):
        out.append({"actors": [r.u16() for _ in range(r.u16())], "flag": r.u8()})
    return out


PARSERS = {
    "SPOK": p_SPOK, "STAT": p_STAT, "TEXT": p_TEXT, "WOAW": p_WOAW, "007 ": p_007,
    "FACE": p_FACE, "FLIM": p_FLIM, "FARM": p_FARM, " AZ ": p_AZ, "DARK": p_DARK,
    "TUPO": p_TUPO, "LOUD": p_LOUD, "PPPP": p_PPPP,
    "FOOT": p_FOOT, "POUF": p_POUF, "BOYZ": p_BOYZ, "ZORG": p_ZORG, "HIRN": p_HIRN,
    "RAIL": p_RAIL, "SKRO": p_SKRO, "TING": p_TING, "GULP": p_GULP, "CAVE": p_CAVE,
}


def parse_file(path):
    data = Path(path).read_bytes()
    if str(path).lower().endswith(".rhm"):
        _CUR["profile"] = profile_for(path)
    root, rver, chunks = read_container(data)
    out = {"root": root, "version": rver, "chunks": {}}
    status = {}
    for tag, s, e, ver in chunks:
        fn = PARSERS.get(tag)
        if fn is None:
            out["chunks"][tag] = {"version": ver, "raw_size": e - s}
            status[tag] = "raw"
            continue
        r = R(data, s, e)
        try:
            val = fn(r, ver)
            st = "ok" if r.o == e else f"leftover {e - r.o}"
        except (ParseError, struct.error, UnicodeDecodeError) as ex:
            val, st = None, f"error {ex}"
        out["chunks"][tag] = {"version": ver, "data": val}
        status[tag] = st
    return out, status


# ------------------------------------------------------------- CLI

def cmd_tags(d):
    files = sorted(Path(d).glob("*.rh[pm]"))
    inv = {}
    for f in files:
        data = f.read_bytes()
        root, rver, chunks = read_container(data)
        for tag, s, e, ver in chunks:
            k = (f.suffix, tag)
            i = inv.setdefault(k, {"n": 0, "vers": set(), "min": 1 << 30, "max": 0})
            i["n"] += 1
            i["vers"].add(ver)
            i["min"] = min(i["min"], e - s)
            i["max"] = max(i["max"], e - s)
    for (ext, tag), i in inv.items():
        print(f"{ext} {tag!r:7} n={i['n']:3} ver={sorted(i['vers'])} payload {i['min']}..{i['max']}")


def summarize(v):
    if isinstance(v, list):
        return f"list[{len(v)}]"
    if isinstance(v, dict):
        return "{" + ", ".join(f"{k}: {summarize(x)}" for k, x in list(v.items())[:6]) + "}"
    return repr(v)


# ------------------------------------------------------------- unified actor list (stable JSON)

ACTOR_KEYS = ("kind", "chunk", "index", "team", "x", "y", "facing", "area", "layer", "sight_area", "light", "action",
              "type", "rhs", "object", "class_code", "class_kind", "script", "script_id", "path", "path2",
              "squad", "wealth")


def _script_id(name):
    """'Cible1_800001bb' -> '800001bb' (.scb object id), else None."""
    if name and "_" in name:
        tail = name.rsplit("_", 1)[1]
        if len(tail) == 8 and all(c in "0123456789abcdefABCDEF" for c in tail):
            return tail.lower()
    return None


def mission_actors(parsed, prof):
    """Flatten SCOT/TOTO/OILE/BORG/BOOM/SKRO/TING into one list of dicts with ACTOR_KEYS (+ 'extra')."""
    ch = parsed["chunks"]
    subs = {s["tag"]: s.get("data") or [] for s in ch["BOYZ"]["data"]}
    out = []

    def add(kind, chunk, i, rec, **kw):
        a = dict.fromkeys(ACTOR_KEYS)
        a.update(kind=kind, chunk=chunk, index=i, x=rec["x"], y=rec["y"], area=rec.get("area"),
                 layer=rec.get("layer"), sight_area=rec.get("sight_area"), light=rec.get("light"),
                 action=rec.get("action"), type=rec.get("type"), path=rec.get("path"), path2=rec.get("path2"),
                 squad=rec.get("squad"), wealth=rec.get("wealth"))
        if "dir" in rec:
            a["facing"] = rec["dir"] & 15
        a["script"] = rec.get("script", rec.get("name"))
        a["script_id"] = _script_id(a["script"])
        a.update(kw)
        if a["path"] == -1:
            a["path"] = None
        if a["path2"] == -1:
            a["path2"] = None
        a["extra"] = {k: v for k, v in rec.items() if k not in ACTOR_KEYS and k not in ("dir", "name")}
        out.append(a)

    def cls(table, t):
        if prof is None or table is None or t is None or t >= len(table):
            return {}
        c = table[t]
        code = c["code"].strip("\0") or None
        team = None
        if table is getattr(prof, "soldiers", None):
            team = "ally" if code in ("SDMD", "SDTM") else "enemy"
        return {"rhs": c["rhs"], "class_code": code, "class_kind": c.get("kind", c.get("hero")), "team": team}

    for i, h in enumerate(subs.get("SCOT", [])):
        rec = {k: v for k, v in h.items() if k not in ("a", "b", "c")}
        add("hero", "SCOT", i, {**rec, "dir": h["a"], "action": h["b"], "sight_area": h["c"]}, team="player")
    for i, a in enumerate(subs.get("TOTO", [])):
        add("pc", "TOTO", i, a, **{**cls(prof and prof.pcs, a["type"]), "team": "player"})
    for i, a in enumerate(subs.get("OILE", [])):
        add("civilian", "OILE", i, a, **{**cls(prof and prof.civilians, a["type"]), "team": "neutral"})
    for i, a in enumerate(subs.get("BORG", [])):
        add("soldier", "BORG", i, a, **cls(prof and prof.soldiers, a["type"]))
    for i, a in enumerate(subs.get("BOOM", [])):
        add("target", "BOOM", i, a, rhs=a["rhs"], object=a["object"])
    for i, a in enumerate(ch["SKRO"].get("data") or []):
        add("scroll", "SKRO", i, a)
    for i, m in enumerate(ch["TING"].get("data") or []):
        e = (m.get("elements") or [{}])[0]
        add("cart", "TING", i, {"x": m["pos"][0], "y": m["pos"][1], "path": m["path"], **m},
            rhs=e.get("rhs"), object=e.get("object"))
    return out


def cmd_dump(path, json_out=None):
    out, status = parse_file(path)
    if out["root"] == "DUTY":
        out["actors"] = mission_actors(out, _CUR["profile"])
    if json_out:
        Path(json_out).write_text(json.dumps(out, indent=1, default=list))
    print(f"{path}: {out['root']} v{out['version']}")
    for tag, c in out["chunks"].items():
        print(f"  {tag!r:7} v{c['version']} [{status[tag]}] {summarize(c.get('data', c.get('raw_size')))}")


def main(argv):
    if len(argv) < 2 or argv[1] not in ("tags", "dump", "overlay", "check", "actors"):
        print(__doc__)
        return 1
    if argv[1] == "tags":
        cmd_tags(argv[2] if len(argv) > 2 else "game/DATA/Levels")
    elif argv[1] == "dump":
        j = argv[argv.index("--json") + 1] if "--json" in argv else None
        cmd_dump(argv[2], j)
    elif argv[1] == "actors":
        out, _ = parse_file(argv[2])
        acts = mission_actors(out, _CUR["profile"])
        text = json.dumps(acts, indent=1, default=list)
        if "--json" in argv:
            Path(argv[argv.index("--json") + 1]).write_text(text)
            print(f"{len(acts)} actors")
        else:
            print(text)
    elif argv[1] == "check":
        files = argv[2:] or sorted(str(f) for f in Path("game/DATA/Levels").glob("*.rh[pm]"))
        nfiles = nok = nchunks = 0
        for f in files:
            _, st = parse_file(f)
            bad = {k: v for k, v in st.items() if v != "ok"}
            print(Path(f).name, "all ok" if not bad else bad)
            nfiles += 1
            nok += not bad
            nchunks += sum(v == "ok" for v in st.values())
        print(f"summary: {nok}/{nfiles} files fully parsed to the exact byte, {nchunks} chunks ok")
    elif argv[1] == "overlay":
        from_overlay(argv)
    return 0


class Canvas:
    def __init__(self, w, h, rgb, scale):
        self.w, self.h, self.px, self.k = w, h, rgb, scale

    def dot(self, x, y, c, r=0):
        x, y = int(x / self.k), int(y / self.k)
        for yy in range(y - r, y + r + 1):
            for xx in range(x - r, x + r + 1):
                if 0 <= xx < self.w and 0 <= yy < self.h:
                    i = (yy * self.w + xx) * 3
                    self.px[i:i + 3] = bytes(c)

    def line(self, a, b, c):
        (x0, y0), (x1, y1) = a, b
        n = int(max(abs(x1 - x0), abs(y1 - y0)) / self.k) + 1
        for i in range(n + 1):
            t = i / n
            self.dot(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, c)

    def poly(self, pts, c, closed=True):
        for i in range(len(pts) - (0 if closed else 1)):
            self.line(pts[i], pts[(i + 1) % len(pts)], c)


LAYER_COLORS = [(255, 255, 0), (0, 255, 255), (255, 0, 255), (0, 255, 0), (255, 128, 0),
                (128, 128, 255), (255, 255, 255), (255, 0, 0), (0, 128, 255), (128, 255, 128),
                (255, 128, 192), (192, 192, 0), (0, 192, 192), (192, 0, 192)]


ACTOR_COLORS = {"hero": (170, 90, 255), "pc": (0, 200, 255), "civilian": (255, 255, 255),
                "soldier": (255, 40, 40), "target": (255, 140, 0), "scroll": (255, 230, 120), "cart": (180, 90, 30),
                "ally": (200, 255, 0)}


def facing_vector(f):
    """Sprite direction 0..15 -> unit-ish screen vector. 0 = up, clockwise; y squashed like the .rhs group
    points (an isometric ellipse, x radius 30 / y radius 14)."""
    import math
    t = f * math.pi / 8
    return math.sin(t), -math.cos(t) * 14 / 30


def from_overlay(argv):
    """overlay RHP MAP OUT.png [--rhm RHM] [--scale N]"""
    sys.path.insert(0, str(Path(__file__).parent))
    import rhimg
    rhp, mp, outp = argv[2], argv[3], argv[4]
    k = int(argv[argv.index("--scale") + 1]) if "--scale" in argv else 1
    w, h, kind, raw = next(rhimg.read_images(Path(mp).read_bytes()))
    rgb = rhimg.rgb565_to_rgb888(raw, w, h)
    if k > 1:  # nearest-neighbour downscale
        ow, oh = w // k, h // k
        small = bytearray(ow * oh * 3)
        for y in range(oh):
            src = (y * k) * w * 3
            for x in range(ow):
                j = src + x * k * 3
                small[(y * ow + x) * 3:(y * ow + x) * 3 + 3] = rgb[j:j + 3]
        rgb, w, h = small, ow, oh
    # darken backdrop so overlay reads
    rgb = bytearray(v // 2 for v in rgb)
    cv = Canvas(w, h, rgb, k)
    lvl, _ = parse_file(rhp)
    ch = lvl["chunks"]
    for li, areas in enumerate(ch["STAT"]["data"]["layers"]):
        col = LAYER_COLORS[li % len(LAYER_COLORS)]
        for a in areas:
            cv.poly(a["poly"], col)
            for hole in a["holes"]:
                cv.poly(hole["poly"], (255, 0, 0))
    for e in ch["FLIM"]["data"]:
        if len(e["poly"]) >= 2:
            cv.poly(e["poly"], (255, 255, 255), closed=False)
    for b in ch["007 "]["data"]:
        cv.line(b["p0"], b["p1"], (255, 128, 0))
    for d in ch["FARM"]["data"]:
        for door in d["doors"]:
            cv.dot(*door["b"], (0, 0, 255), 3)
    if "--rhm" in argv:
        m, _ = parse_file(argv[argv.index("--rhm") + 1])
        mc = m["chunks"]
        for path in mc["RAIL"]["data"]:
            pts = [(wp["x"], wp["y"]) for wp in path]
            if len(pts) > 1:
                cv.poly(pts, (0, 255, 0), closed=False)
            for p in pts:
                cv.dot(*p, (0, 160, 0), 1)
        for sec in mc["GULP"]["data"]["sectors"]:
            cv.poly(sec["poly"], (255, 0, 255))
        for z in mc["ZORG"]["data"]:
            cv.dot(z["x"], z["y"], (255, 215, 0), 3)
        for a in mission_actors(m, _CUR["profile"]):
            col = ACTOR_COLORS["ally" if a["team"] == "ally" else a["kind"]]
            if a["kind"] == "soldier" and a["path"] is not None:   # patroller: link to its RAIL path start
                path = mc["RAIL"]["data"][a["path"]]
                if path:
                    cv.line((a["x"], a["y"]), (path[0]["x"], path[0]["y"]), (0, 120, 0))
            cv.dot(a["x"], a["y"], (0, 0, 0), 4 if a["kind"] == "hero" else 3)
            cv.dot(a["x"], a["y"], col, 3 if a["kind"] == "hero" else 2)
            if a["facing"] is not None and a["kind"] not in ("scroll", "cart"):
                dx, dy = facing_vector(a["facing"])
                cv.line((a["x"], a["y"]), (a["x"] + dx * 20 * k, a["y"] + dy * 20 * k), col)
    rhimg.write_png(Path(outp), w, h, bytes(cv.px))
    print(f"wrote {outp} ({w}x{h}, scale 1/{k})")


if __name__ == "__main__":
    sys.exit(main(sys.argv))
