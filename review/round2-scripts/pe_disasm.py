#!/usr/bin/env python3
"""Read-only PE helper to disassemble specific VAs from game/Game.exe via objdump."""
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

EXE = (Path(__file__).resolve().parents[2] / "game/Game.exe")


def load_pe_sections(data: bytes):
    assert data[:2] == b"MZ"
    pe_off = struct.unpack_from("<I", data, 0x3C)[0]
    assert data[pe_off : pe_off + 4] == b"PE\x00\x00"
    nsec = struct.unpack_from("<H", data, pe_off + 6)[0]
    opt_sz = struct.unpack_from("<H", data, pe_off + 20)[0]
    image_base = struct.unpack_from("<I", data, pe_off + 24 + 28)[0]
    sec_off = pe_off + 24 + opt_sz
    secs = []
    for i in range(nsec):
        o = sec_off + i * 40
        name = data[o : o + 8].rstrip(b"\0").decode("latin1")
        vsz, va, rsz, ra = struct.unpack_from("<IIII", data, o + 8)
        secs.append((name, image_base + va, max(vsz, rsz), ra, rsz))
    return image_base, secs


def va_to_raw(secs, va: int):
    for name, sva, vsz, ra, rsz in secs:
        if sva <= va < sva + rsz:
            return ra + (va - sva)
    raise ValueError(f"VA {va:#x} not in raw section")


def raw_to_va(secs, raw: int):
    for name, sva, vsz, ra, rsz in secs:
        if ra <= raw < ra + rsz:
            return sva + (raw - ra)
    raise ValueError(f"raw {raw:#x} not in section")


def disasm_va(va: int, length: int = 128):
    data = EXE.read_bytes()
    _, secs = load_pe_sections(data)
    raw = va_to_raw(secs, va)
    chunk = data[raw : raw + length]
    with tempfile.NamedTemporaryFile() as tf:
        tf.write(chunk)
        tf.flush()
        p = subprocess.run(
            ["objdump", "-D", "-b", "binary", "-m", "i386", "-M", "intel", f"--adjust-vma={va:#x}", tf.name],
            capture_output=True, check=True,
        )
    return p.stdout.decode("latin1")


if __name__ == "__main__":
    va = int(sys.argv[1], 0)
    ln = int(sys.argv[2], 0) if len(sys.argv) > 2 else 160
    print(disasm_va(va, ln))
