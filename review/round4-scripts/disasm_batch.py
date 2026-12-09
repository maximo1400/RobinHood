#!/usr/bin/env python3
"""Read-only Game.exe disassembler with string/immediate annotations."""
import re
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

EXE = (Path(__file__).resolve().parents[2] / "game/Game.exe")
DATA = EXE.read_bytes()

pe_off = struct.unpack_from("<I", DATA, 0x3C)[0]
nsec = struct.unpack_from("<H", DATA, pe_off + 6)[0]
opt_sz = struct.unpack_from("<H", DATA, pe_off + 20)[0]
IMAGE_BASE = struct.unpack_from("<I", DATA, pe_off + 24 + 28)[0]
sec_off = pe_off + 24 + opt_sz
SECS = []
for i in range(nsec):
    o = sec_off + i * 40
    name = DATA[o : o + 8].rstrip(b"\0").decode("latin1")
    vsz, va, rsz, ra = struct.unpack_from("<IIII", DATA, o + 8)
    SECS.append((name, IMAGE_BASE + va, max(vsz, rsz), ra, rsz))


def va_to_raw(va: int):
    for name, sva, vsz, ra, rsz in SECS:
        if sva <= va < sva + rsz:
            return ra + (va - sva)
    return None


def read_cstr(va: int, maxlen: int = 80):
    raw = va_to_raw(va)
    if raw is None:
        return None
    chunk = DATA[raw : raw + maxlen]
    nul = chunk.find(b"\x00")
    if nul <= 0:
        return None
    s = chunk[:nul]
    if all(32 <= b < 127 or b in (9, 10, 13) for b in s):
        return s.decode("ascii")
    return None


def disasm(va: int, length: int = 256):
    raw = va_to_raw(va)
    if raw is None:
        return f"<VA {va:#x} unmapped>"
    chunk = DATA[raw : raw + length]
    with tempfile.NamedTemporaryFile() as tf:
        tf.write(chunk)
        tf.flush()
        p = subprocess.run(
            ["objdump", "-D", "-b", "binary", "-m", "i386", "-M", "intel", f"--adjust-vma={va:#x}", tf.name],
            capture_output=True, check=True,
        )
    lines = []
    for line in p.stdout.decode("latin1").splitlines():
        if not re.match(r"^\s*[0-9a-f]+:", line):
            continue
        notes = []
        for m in re.finditer(r"0x([0-9a-f]{6,8})", line):
            v = int(m.group(1), 16)
            s = read_cstr(v)
            if s:
                notes.append(f'"{s}"')
        if notes:
            line += "    ; " + ", ".join(notes)
        lines.append(line)
    return "\n".join(lines)


if __name__ == "__main__":
    for arg in sys.argv[1:]:
        if ":" in arg:
            a, b = arg.split(":", 1)
            va, ln = int(a, 0), int(b, 0)
        else:
            va, ln = int(arg, 0), 256
        print(f"=== {va:#010x} ({ln} B) ===")
        print(disasm(va, ln))
        print()
