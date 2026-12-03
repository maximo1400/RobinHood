#!/usr/bin/env python3
"""Robin Hood: The Legend of Sherwood -- SRES resource archives (.RES), level text refs (.red).

SRES layout (little-endian; observed in Game.exe FUN_005fd5c0 / FUN_005fd710, SBLibNG\\SBResource):
    char  magic[4] = "SRES"
    u32   version  = 0x100
    u32   count
    count x entry:
        char tag[4]          // "BTTN","PIC ","PICC","CUR ","TEXT","WAVE","RDO ","NPTF","SLID","TOGL"
        u32  id
        ...type-specific body (all start with u32 flags)
    [optional] (count+1) x u32 entry file offsets; last = offset of this table
               (present in Level.res / actors.res, absent in DEFAULT.RES)

Image (FUN_00611710): u16 w, u16 h, u32 codec, u32 size, data
    codec 0 = raw RGB565, 1 = zlib (FUN_006277e0), 2 = bzip2 (FUN_006273d0); decoded = w*h u16.

Bodies:
    PIC  : u32 flags; image
    PICC : u32 flags; u32 n; n x image                      (animation / picture list)
    CUR  : u32 flags; u16 a,b,c,d; u32 n; n x image         (mouse cursor, b/c converted to float)
    BTTN : u32 flags; u32 mask; image per set bit, 4 slots  (button states)
    SLID, NPTF : same as BTTN with 6 slots
    RDO, TOGL  : same masked form (slot count not confirmed; 7 bits used by RDO)
    TEXT : u32 flags; u16 n; n x (u16 len; len x UTF-16LE)  (len clamped to 0x1000 by the reader)
    WAVE : u32 flags; u16 n; n x (u16 len; len x char)      (wav paths, ANSI)

.red (per-level text/briefing references into Data\\Text\\Level.res, see parse_red).

Usage:
    rhres.py list FILE.res
    rhres.py extract FILE.res OUTDIR        # PNGs for every image, text.txt, waves.txt
    rhres.py text FILE.res                  # dump TEXT/WAVE entries
    rhres.py red LEVEL.res FILE.red...      # resolve .red files against Level.res
"""
import bz2
import struct
import sys
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rhimg import rgb565_to_rgb888, write_png  # noqa: E402

MASK_SLOTS = {"BTTN": 4, "SLID": 6, "NPTF": 6, "RDO ": 32, "TOGL": 32}
CODECS = {0: "raw", 1: "zlib", 2: "bzip2"}
COLOR_KEY = 0x07C0  # transparent colour, same as the sprite bank (observed in data: 0x07C0 borders)


def write_png_rgba(path, w, h, rgba):
    def chunk(tag, body):
        return struct.pack(">I", len(body)) + tag + body + struct.pack(">I", zlib.crc32(tag + body))

    stride = w * 4
    rows = b"".join(b"\x00" + rgba[y * stride : (y + 1) * stride] for y in range(h))
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b"")
    path.write_bytes(png)


class Image:
    __slots__ = ("w", "h", "codec", "data")

    def __init__(self, w, h, codec, data):
        self.w, self.h, self.codec, self.data = w, h, codec, data

    def pixels(self) -> bytes:
        if self.codec == 0:
            raw = self.data
        elif self.codec == 1:
            raw = zlib.decompress(self.data)
        elif self.codec == 2:
            raw = bz2.decompress(self.data)
        else:
            raise ValueError(f"unknown image codec {self.codec}")
        need = self.w * self.h * 2
        if len(raw) < need:
            raise ValueError(f"image {self.w}x{self.h}: got {len(raw)} bytes")
        # 5 PICC frames (id 0x10b) in DEFAULT.RES inflate to 1.5x the size; the game passes
        # destLen = w*h*2 to the decompressor, so only the first w*h*2 bytes are used.
        return raw[:need]

    def save_png(self, path, key=COLOR_KEY):
        """Write PNG; pixels equal to `key` (default 0x07C0) become transparent (RGBA)."""
        px = self.pixels()
        rgb = rgb565_to_rgb888(px, self.w, self.h)
        if key is None:
            write_png(Path(path), self.w, self.h, rgb)
            return
        vals = struct.unpack(f"<{self.w * self.h}H", px)
        rgba = bytearray(self.w * self.h * 4)
        for i, v in enumerate(vals):
            if v != key:
                rgba[i * 4 : i * 4 + 3] = rgb[i * 3 : i * 3 + 3]
                rgba[i * 4 + 3] = 255
        write_png_rgba(Path(path), self.w, self.h, bytes(rgba))

    def __repr__(self):
        return f"{self.w}x{self.h}/{CODECS.get(self.codec, self.codec)}"


class Entry:
    def __init__(self, tag, rid, offset):
        self.tag, self.id, self.offset = tag, rid, offset
        self.flags = 0
        self.images = []  # list of (slot, Image)
        self.strings = None
        self.params = None

    def __repr__(self):
        if self.strings is not None:
            body = f"{len(self.strings)} strings"
        else:
            body = " ".join(f"[{s}]{im!r}" for s, im in self.images)
        extra = f" params={self.params}" if self.params else ""
        return f"{self.tag} id={self.id:#x} flags={self.flags:#x}{extra} {body}"


class Reader:
    def __init__(self, data):
        self.d, self.o = data, 0

    def u16(self):
        v = struct.unpack_from("<H", self.d, self.o)[0]
        self.o += 2
        return v

    def u32(self):
        v = struct.unpack_from("<I", self.d, self.o)[0]
        self.o += 4
        return v

    def take(self, n):
        if self.o + n > len(self.d):
            raise ValueError(f"read past end at {self.o:#x}")
        b = self.d[self.o : self.o + n]
        self.o += n
        return b

    def image(self):
        w, h, codec, size = struct.unpack_from("<HHII", self.d, self.o)
        self.o += 12
        return Image(w, h, codec, self.take(size))


def parse_res(data: bytes):
    """Return (entries, offset_table or None). Raises on any inconsistency."""
    r = Reader(data)
    if r.take(4) != b"SRES":
        raise ValueError("not an SRES file")
    ver = r.u32()
    if ver != 0x100:
        raise ValueError(f"unsupported version {ver:#x}")
    count = r.u32()
    entries = []
    for _ in range(count):
        start = r.o
        tag = r.take(4).decode("latin1")
        e = Entry(tag, r.u32(), start)
        e.flags = r.u32()
        if tag in ("TEXT", "WAVE"):
            e.strings = []
            for _ in range(r.u16()):
                n = r.u16()
                if tag == "TEXT":
                    e.strings.append(r.take(2 * n).decode("utf-16le"))
                else:
                    e.strings.append(r.take(n).decode("cp1252"))
        elif tag == "PIC ":
            e.images.append((0, r.image()))
        elif tag == "PICC":
            for i in range(r.u32()):
                e.images.append((i, r.image()))
        elif tag == "CUR ":
            e.params = [r.u16() for _ in range(4)]
            for i in range(r.u32()):
                e.images.append((i, r.image()))
        elif tag in MASK_SLOTS:
            mask = r.u32()
            e.params = [mask]
            for bit in range(MASK_SLOTS[tag]):
                if mask >> bit & 1:
                    e.images.append((bit, r.image()))
        else:
            raise ValueError(f"unknown resource type {tag!r} at {start:#x}")
        entries.append(e)
    table = None
    if r.o < len(data):
        n = (len(data) - r.o) // 4
        table = list(struct.unpack_from(f"<{n}I", data, r.o))
        if (len(data) - r.o) % 4 or n != count + 1 or table[:-1] != [e.offset for e in entries] or table[-1] != r.o:
            raise ValueError(f"unexpected trailing data at {r.o:#x}")
    return entries, table


def load_res(path):
    return parse_res(Path(path).read_bytes())[0]


# ---------------------------------------------------------------- .red
SPEAKERS = ["Robin", "Godwin", "Guisbourne", "Scarlet", "Knight", "LittleJohn", "Marian", "Prince",
            "Longchamps", "Sheriff", "Scathlock", "Ranulph", "Allan", "Stutely", "Tuck", "Richard",
            "PoorMan", "PoorWoman", "Child", "Officer", "Crossbowman"]


def parse_red(data: bytes):
    """Level briefing record (layout inferred from data; all 57 files parse exactly).

    u32 title_text        TEXT[3]: level name, subtitle, briefing paragraph
    u32 briefing_pic      PIC (158x154 or 120x160 portrait)
    u32 n_dialogs         0..4
      n_dialogs x { u32 text_id (TEXT[n]); u32 wave_id (WAVE[n]); u32 n; n x u32 speaker }
    u32 n_hints; u32 hints_text (TEXT[n_hints]); n_hints x u32 hint_pic (PIC)
    u32 n; u32 victory_text (TEXT[n])     n = 1..3
    u32 n; u32 defeat_text  (TEXT[n])
    u32 n; u32 objectives_text (TEXT[n])
    Each count equals the string count of the referenced TEXT/WAVE (checked for all 57 files).
    Speaker codes (from the wav names): see SPEAKERS.
    """
    r = Reader(data)
    red = {"title": r.u32(), "picture": r.u32(), "dialogs": []}
    for _ in range(r.u32()):
        t, w, n = r.u32(), r.u32(), r.u32()
        red["dialogs"].append({"text": t, "wave": w, "speakers": [r.u32() for _ in range(n)]})
    n = r.u32()
    red["hints"] = {"count": n, "text": r.u32(), "pictures": [r.u32() for _ in range(n)]}
    for key in ("victory", "defeat", "objectives"):
        n = r.u32()
        red[key] = {"count": n, "text": r.u32()}
    if r.o != len(data):
        raise ValueError(f".red: {len(data) - r.o} trailing bytes")
    return red


# ---------------------------------------------------------------- CLI
def dump_text(entries, out):
    for e in entries:
        if e.strings is None:
            continue
        out.write(f"## {e.tag} {e.id:#x} ({e.id})\n")
        for i, s in enumerate(e.strings):
            out.write(f"  [{i}] {s!r}\n" if "\n" in s or "\r" in s else f"  [{i}] {s}\n")


def cmd_extract(path, outdir):
    entries = load_res(path)
    outdir = Path(outdir)
    outdir.mkdir(parents=True, exist_ok=True)
    nimg = 0
    for e in entries:
        for slot, im in e.images:
            name = f"{e.tag.strip()}_{e.id:07x}" + (f"_{slot}" if len(e.images) > 1 or e.tag != "PIC " else "")
            im.save_png(outdir / f"{name}.png")
            nimg += 1
    with open(outdir / "text.txt", "w", encoding="utf-8") as f:
        dump_text(entries, f)
    print(f"{len(entries)} entries, {nimg} images -> {outdir}")


def cmd_red(level_res, reds):
    by_id = {e.id: e for e in load_res(level_res)}

    def s(i, n=None):
        e = by_id.get(i)
        if e is None:
            return f"{i:#x} <missing>"
        if e.strings is None:
            return f"{i:#x} {e.tag.strip()} {e.images[0][1]!r}"
        return f"{i:#x} " + " | ".join(e.strings)

    for p in reds:
        red = parse_red(Path(p).read_bytes())
        print(f"=== {Path(p).name}")
        print(" title:   ", s(red["title"]))
        print(" picture: ", s(red["picture"]))
        for d in red["dialogs"]:
            texts = by_id[d["text"]].strings
            waves = by_id[d["wave"]].strings
            print(f" dialog {d['text']:#x}/{d['wave']:#x}:")
            for sp, t, w in zip(d["speakers"], texts, waves):
                who = SPEAKERS[sp] if sp < len(SPEAKERS) else sp
                print(f"   {who}: {t}    [{w}]")
        h = red["hints"]
        for i, (t, pic) in enumerate(zip(by_id[h["text"]].strings, h["pictures"])):
            print(f" hint {i} [{s(pic)}]: {t}")
        for k in ("victory", "defeat", "objectives"):
            print(f" {k}: {s(red[k]['text'])}")


def main(argv):
    if len(argv) < 3:
        print(__doc__)
        return 1
    cmd = argv[1]
    if cmd == "list":
        entries, table = parse_res(Path(argv[2]).read_bytes())
        for e in entries:
            print(f"{e.offset:#09x} {e!r}")
        print(f"{len(entries)} entries; offset table: {'yes' if table else 'no'}")
    elif cmd == "extract":
        cmd_extract(argv[2], argv[3])
    elif cmd == "text":
        dump_text(load_res(argv[2]), sys.stdout)
    elif cmd == "red":
        cmd_red(argv[2], argv[3:])
    else:
        print(__doc__)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
