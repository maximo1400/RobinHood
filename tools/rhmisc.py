#!/usr/bin/env python3
"""Robin Hood: The Legend of Sherwood -- fonts, audio metadata and key configs.

Formats (little-endian). "observed" = seen in Game.exe code, "data" = verified by parsing every
shipped file to the exact byte, "inferred" = meaning guessed from values.

.bfn / dialog.fnt  ("SBFONT", bitmap font; data)
    0x00 char  magic[6] = "SBFONT"; u8 0; u8 version (2); u16 0
    0x0a char  name[36]                 (e.g. "Lydian", "Scroll", "Title")
    0x2e u32   style        (0 or 2; inferred: 2 = the "Lydian" family)
    0x32 u32   height       (= strip image height)
    0x36 u32   unk          (0, 15 or 25)
    0x3a u32   baseline?    (inferred)
    0x3e u32   glyph_count  (161/162)
    0x42 i32   spacing      (extra advance, -4..1; inferred)
    0x46 glyph_count x { u16 char (Unicode); u32 x; u32 width; i32 pre; i32 post }   // 18 bytes
    image colour : u16 w, u16 h, u32 codec (2 = bzip2), u32 size, RGB565 strip (w = sum of glyph cells)
    image alpha  : same header; RGB565 grey, alpha = (v & 0x1f) / 31
    Advance per glyph (inferred) = pre + width + post + spacing.

.tfn  ("SBTTFT", TrueType font descriptor; data, 90 bytes)
    0x00 "SBTTFT", u8 0, u8 version (1), u16 0
    0x0a char name[36]   ("New font")
    0x2e u32  bold (0/1, inferred)
    0x32 u32  size (pixels/points, 11..34)
    0x36 char face[32]   ("SimSun", "Arial")
    0x56 u8   r, g, b, a(0)    text colour
manager.cfg  text: "<FontRole> : <file.bfn|.fnt>, <file.tfn>" (bitmap font, optional TTF variant)

.fxg  ("FXBK" sound-effect bank; observed in FUN_005ab960, RHsoundcache.cpp)
    char magic[4] "FXBK"; u32 (16, skipped); u32 (1, skipped); u32 node_count
    node_count x node (flat, pre-order):
        u32 type; u32 id (< 0x10000, = sound number); u16 a
        type 0/1 (group): u16 param; u32 child_count   -> FUN_005ab840(type, id, param)
        type 2  (sample): u16 len; char name[len]       -> "<name>.wav" if no extension
    Group children are the next child_count nodes (recursive). Sample names are fx_%04d == id.
    Playing (FUN_005ae380): type 0 = the child the caller names (ground material, menu widget
    event; param unused), type 1 = random over child_count + param slots, silent past the children.

.sfk  ("SFPK"): Sony Sound Forge peak file (authoring leftover, not read by the game; data)
    "SFPK"; u32 version 1; u32 header_size 64; u32 unk (timestamp/checksum?); u32 bits (16);
    u32 channels; u32 samples_per_peak (512/1024); u32 total_samples (= wav frame count)
    then ceil(total/spp) x channels x { i16 max?; i16 min? }

Sounds/Exclamations/actorXXXX.dat ("NEUF"; data; loaded via "actor%s.dat")
    "NEUF"; u32 version 1; u32 res_id (WAVE entry in actors.res, 2000000+); u32 n_slots
    n_slots x { u32 count; count x u32 index into the WAVE entry's file list }
    Slot i = exclamation E{i:02}; indices pick its variants (V00, V01, ...).

Configuration/keyset{1,2}.cfg (RHKeyConfig; observed FUN_0051ece0 / FUN_0051ec40, RHkeyconfig.cpp)
    u8  class_hash[16] = MD5("RHKeyConfig")   (written/checked by FUN_005e1b70)
    u16 keyset_id      (index + 2)
    u16 keys[29]       (0x3a bytes) DirectInput DIK_* scan codes; action order unknown

Usage:
    rhmisc.py font FILE.bfn [OUT.png]        dump metrics, write glyph strip (RGBA)
    rhmisc.py fontsheet FONTDIR OUT.png      sample sheet of all .bfn/.fnt fonts
    rhmisc.py tfn FILE.tfn...
    rhmisc.py fxg FILE.fxg
    rhmisc.py sfk FILE.sfk...
    rhmisc.py dat ACTORS.res FILE.dat...
    rhmisc.py cfg FILE.cfg...
"""
import bz2
import hashlib
import struct
import sys
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))


# ------------------------------------------------------------------ helpers
def _png(path, w, h, rgba):
    def chunk(tag, body):
        return struct.pack(">I", len(body)) + tag + body + struct.pack(">I", zlib.crc32(tag + body))

    stride = w * 4
    rows = b"".join(b"\x00" + rgba[y * stride:(y + 1) * stride] for y in range(h))
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(bytes(rows), 6)) + chunk(b"IEND", b"")
    Path(path).write_bytes(data)


def _img(d, off):
    w, h, codec, size = struct.unpack_from("<HHII", d, off)
    blob = d[off + 12:off + 12 + size]
    raw = {0: lambda b: b, 1: zlib.decompress, 2: bz2.decompress}[codec](blob)
    if len(raw) != w * h * 2:
        raise ValueError("bad font image size")
    return off + 12 + size, w, h, struct.unpack(f"<{w * h}H", raw)


def _c565(v):
    r, g, b = v >> 11 & 31, v >> 5 & 63, v & 31
    return (r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2)


# ------------------------------------------------------------------ fonts
class BitmapFont:
    def __init__(self, data: bytes):
        if data[:6] != b"SBFONT":
            raise ValueError("not an SBFONT file")
        self.version = data[7]
        self.name = data[10:0x2E].split(b"\0")[0].decode("latin1")
        (self.style, self.height, self.unk, self.baseline, n,
         self.spacing) = struct.unpack_from("<5Ii", data, 0x2E)
        self.glyphs = {}
        off = 0x46
        for _ in range(n):
            ch, x, w, pre, post = struct.unpack_from("<HIIii", data, off)
            self.glyphs[chr(ch)] = (x, w, pre, post)
            off += 18
        off, self.w, h, self.color = _img(data, off)
        off, w2, h2, self.alpha = _img(data, off)
        if (w2, h2) != (self.w, h) or h != self.height or off != len(data):
            raise ValueError("unexpected SBFONT layout")

    def rgba(self, x0=0, w=None):
        w = self.w if w is None else w
        out = bytearray(w * self.height * 4)
        for y in range(self.height):
            for x in range(w):
                i = y * self.w + x0 + x
                o = (y * w + x) * 4
                out[o:o + 3] = bytes(_c565(self.color[i]))
                out[o + 3] = (self.alpha[i] & 31) * 255 // 31
        return out

    def advance(self, ch):
        x, w, pre, post = self.glyphs[ch]
        return pre + w + post + self.spacing

    def draw(self, canvas, cw, ch_, text, ox, oy):
        """Alpha-blend `text` into an RGB canvas (bytearray, width cw)."""
        pen = ox
        for c in text:
            if c not in self.glyphs:
                c = "?"
            x, w, pre, post = self.glyphs[c]
            if c == " ":  # several fonts give ' ' the same x as '!' (no blank cell): never draw it
                w = 0
            for yy in range(self.height):
                py = oy + yy
                if not 0 <= py < ch_:
                    continue
                for xx in range(w):
                    px = pen + pre + xx
                    if not 0 <= px < cw:
                        continue
                    i = yy * self.w + x + xx
                    a = (self.alpha[i] & 31) / 31
                    if a <= 0:
                        continue
                    col = _c565(self.color[i])
                    o = (py * cw + px) * 4
                    for k in range(3):
                        canvas[o + k] = int(canvas[o + k] * (1 - a) + col[k] * a)
            pen += self.advance(c)
        return pen


def parse_tfn(data: bytes):
    if data[:6] != b"SBTTFT" or len(data) != 90:
        raise ValueError("not an SBTTFT file")
    bold, size = struct.unpack_from("<II", data, 0x2E)
    return {
        "version": data[7],
        "name": data[10:0x2E].split(b"\0")[0].decode("latin1"),
        "bold": bold,
        "size": size,
        "face": data[0x36:0x56].split(b"\0")[0].decode("latin1"),
        "color": "#%02x%02x%02x" % tuple(data[0x56:0x59]),
        "pad": data[0x59],
    }


def font_sheet(fontdir, out):
    fontdir = Path(fontdir)
    files = sorted(fontdir.glob("*.bfn")) + sorted(fontdir.glob("*.fnt"))
    fonts = [(f.name, BitmapFont(f.read_bytes())) for f in files]
    lines = []
    for name, f in fonts:
        lines.append((name, f, f"{name}: Robin Hood - The Legend of Sherwood"))
        chars = "".join(sorted(f.glyphs))
        lines.append((name, f, chars[:len(chars) // 2]))
        lines.append((name, f, chars[len(chars) // 2:]))
    W = 1400
    H = sum(f.height + 4 for _, f, _ in lines) + 10
    canvas = bytearray(b"\x20\x20\x20\xff" * (W * H))
    y = 5
    for name, f, text in lines:
        # fonts drawn on parchment in-game (dark ink) get a parchment background band
        if name.split(".")[0] in ("Debrief", "Scroll"):
            band = b"\xd8\xc8\xa0\xff" * W
            for yy in range(y - 2, y + f.height + 2):
                canvas[yy * W * 4:(yy + 1) * W * 4] = band
        f.draw(canvas, W, H, text, 5, y)
        y += f.height + 4
    _png(out, W, H, canvas)


# ------------------------------------------------------------------ audio
def parse_fxg(data: bytes):
    if data[:4] != b"FXBK":
        raise ValueError("not an FXBK file")
    _, _, count = struct.unpack_from("<III", data, 4)
    off = 16
    seen = 0

    def node():
        nonlocal off, seen
        typ, nid, a = struct.unpack_from("<IIH", data, off)
        off += 10
        seen += 1
        if typ == 2:
            n = struct.unpack_from("<H", data, off)[0]
            name = data[off + 2:off + 2 + n].decode("latin1")
            off += 2 + n
            return {"type": 2, "id": nid, "a": a, "name": name}
        param, nchild = struct.unpack_from("<HI", data, off)
        off += 6
        return {"type": typ, "id": nid, "a": a, "param": param,
                "children": [node() for _ in range(nchild)]}

    roots = []
    while seen < count:
        roots.append(node())
    if off != len(data):
        raise ValueError(f"FXBK: {len(data) - off} trailing bytes")
    return roots


def print_fxg(nodes, depth=0):
    for n in nodes:
        pad = "  " * depth
        if n["type"] == 2:
            print(f"{pad}{n['id']:5d} sample {n['name']}")
        else:
            print(f"{pad}{n['id']:5d} group type={n['type']} param={n['param']} ({len(n['children'])})")
            print_fxg(n["children"], depth + 1)


def parse_sfk(data: bytes):
    if data[:4] != b"SFPK":
        raise ValueError("not an SFPK file")
    ver, hsize, unk, bits, ch, spp, total = struct.unpack_from("<7I", data, 4)
    nblocks = -(-total // spp)
    peaks = struct.unpack_from(f"<{nblocks * ch * 2}h", data, hsize)
    if hsize + len(peaks) * 2 != len(data):
        raise ValueError("SFPK size mismatch")
    return {"version": ver, "header": hsize, "unk": unk, "bits": bits, "channels": ch,
            "samples_per_peak": spp, "samples": total, "peaks": peaks}


def parse_actor_dat(data: bytes):
    if data[:4] != b"NEUF":
        raise ValueError("not a NEUF file")
    ver, res_id, n = struct.unpack_from("<III", data, 4)
    off, slots = 16, []
    for _ in range(n):
        c = struct.unpack_from("<I", data, off)[0]
        slots.append(list(struct.unpack_from(f"<{c}I", data, off + 4)))
        off += 4 + 4 * c
    if off != len(data):
        raise ValueError("NEUF size mismatch")
    return {"version": ver, "res_id": res_id, "slots": slots}


# ------------------------------------------------------------------ keys
DIK = {0x01: "ESC", 0x0E: "BACKSPACE", 0x0F: "TAB", 0x1C: "ENTER", 0x1D: "LCTRL", 0x2A: "LSHIFT",
       0x36: "RSHIFT", 0x37: "NUM*", 0x38: "LALT", 0x39: "SPACE", 0x3A: "CAPSLOCK", 0x47: "NUM7",
       0x48: "NUM8", 0x49: "NUM9", 0x4A: "NUM-", 0x4B: "NUM4", 0x4C: "NUM5", 0x4D: "NUM6", 0x4E: "NUM+",
       0x4F: "NUM1", 0x50: "NUM2", 0x51: "NUM3", 0x52: "NUM0", 0x53: "NUM.", 0x9C: "NUMENTER",
       0x9D: "RCTRL", 0xB5: "NUM/", 0xB8: "RALT", 0xC7: "HOME", 0xC8: "UP", 0xC9: "PGUP", 0xCB: "LEFT",
       0xCD: "RIGHT", 0xCF: "END", 0xD0: "DOWN", 0xD1: "PGDN", 0xD2: "INSERT", 0xD3: "DELETE",
       0x27: ";", 0x28: "'", 0x29: "`", 0x2B: "\\", 0x33: ",", 0x34: ".", 0x35: "/", 0x0C: "-", 0x0D: "="}
for _i, _c in enumerate("1234567890"):
    DIK[0x02 + _i] = _c
for _row, _start in (("QWERTYUIOP", 0x10), ("ASDFGHJKL", 0x1E), ("ZXCVBNM", 0x2C)):
    for _i, _c in enumerate(_row):
        DIK[_start + _i] = _c
for _i in range(10):
    DIK[0x3B + _i] = f"F{_i + 1}"
DIK[0x57], DIK[0x58] = "F11", "F12"

RHKEYCONFIG_HASH = hashlib.md5(b"RHKeyConfig").digest()


def parse_keyset(data: bytes):
    if len(data) != 76 or data[:16] != RHKEYCONFIG_HASH:
        raise ValueError("not an RHKeyConfig file")
    kid = struct.unpack_from("<H", data, 16)[0]
    return {"keyset_id": kid, "keys": list(struct.unpack_from("<29H", data, 18))}


# ------------------------------------------------------------------ CLI
def main(argv):
    if len(argv) < 3:
        print(__doc__)
        return 1
    cmd, args = argv[1], argv[2:]
    if cmd == "font":
        f = BitmapFont(Path(args[0]).read_bytes())
        print(f"name={f.name} v{f.version} style={f.style} height={f.height} unk={f.unk} "
              f"baseline={f.baseline} spacing={f.spacing} glyphs={len(f.glyphs)} strip={f.w}x{f.height}")
        for c, (x, w, pre, post) in sorted(f.glyphs.items()):
            print(f"  U+{ord(c):04X} {c!r:6} x={x:5d} w={w:3d} pre={pre:3d} post={post:3d}")
        if len(args) > 1:
            _png(args[1], f.w, f.height, f.rgba())
    elif cmd == "fontsheet":
        font_sheet(args[0], args[1])
    elif cmd == "tfn":
        for p in args:
            print(Path(p).name, parse_tfn(Path(p).read_bytes()))
    elif cmd == "fxg":
        print_fxg(parse_fxg(Path(args[0]).read_bytes()))
    elif cmd == "sfk":
        for p in args:
            s = parse_sfk(Path(p).read_bytes())
            s["peaks"] = f"{len(s['peaks'])} values"
            print(Path(p).name, s)
    elif cmd == "dat":
        import rhres
        by_id = {e.id: e for e in rhres.load_res(args[0])}
        for p in args[1:]:
            d = parse_actor_dat(Path(p).read_bytes())
            files = by_id[d["res_id"]].strings
            print(f"=== {Path(p).name} res {d['res_id']}")
            for i, s in enumerate(d["slots"]):
                print(f"  E{i:02d}: " + ", ".join(files[j].rsplit('\\', 1)[-1] for j in s))
    elif cmd == "cfg":
        for p in args:
            k = parse_keyset(Path(p).read_bytes())
            print(f"{Path(p).name}: keyset_id={k['keyset_id']}")
            print("  " + " ".join(f"{i}:{DIK.get(c, hex(c))}" for i, c in enumerate(k["keys"])))
    else:
        print(__doc__)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
