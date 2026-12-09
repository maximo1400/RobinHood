#!/usr/bin/env python3
"""Audit all 265 native registrations, thunks, and impls in Game.exe against notes/natives.json."""
import json
import re
import struct
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import pe_disasm as pd
import check_scripts as cs

NATIVES_JSON = (Path(__file__).resolve().parents[2] / "notes/natives.json")


def parse_registration_table():
    """Extract all 265 (idx -> thunk_va) stored by 0x4075c0 into [reg+idx*4]."""
    txt = pd.disasm_va(0x4075c0, 0x1600)
    table = {}
    for line in txt.splitlines():
        # Examples:
        # mov DWORD PTR [eax],0x404a80
        # mov DWORD PTR [eax+0x4],0x404ab0
        # mov DWORD PTR [ecx+0x120],0x405...
        m = re.search(r"mov\s+DWORD PTR \[(?:eax|ecx|edx|ebx|esi|edi)(?:\+0x([0-9a-f]+))?\],0x([0-9a-f]+)", line)
        if m:
            off = int(m.group(1), 16) if m.group(1) else 0
            va = int(m.group(2), 16)
            if 0x404a00 <= va <= 0x640000 and off % 4 == 0 and off // 4 < 265:
                table[off // 4] = va
    return table


def inspect_thunk(thunk_va):
    """Disassemble a thunk and determine nargs, impl_va, thunk_ret."""
    txt = pd.disasm_va(thunk_va, 96)
    lines = [l.strip() for l in txt.splitlines() if ":" in l]
    # Look for `call 0x...` to impl (not 0x63a3b0/etc? Wait: let's see what thunks actually look like!)
    return lines


def main():
    nj = json.loads(NATIVES_JSON.read_text())
    natives = {e["index"]: e for e in nj["natives"]}

    reg = parse_registration_table()
    print(f"Extracted {len(reg)}/265 entries from 0x4075c0")
    missing = [i for i in range(265) if i not in reg]
    if missing:
        print("Missing indices in reg parse:", missing)

    # Show first 5 thunks to see exact thunk patterns
    for idx in [0, 3, 18, 22, 58, 111, 224]:
        print(f"\n--- Thunk #{idx} ({natives[idx]['name']}) at {reg[idx]:#x} ---")
        for l in inspect_thunk(reg[idx])[:18]:
            print(" ", l)
        if "ret" in " ".join(inspect_thunk(reg[idx])[:18]):
            pass

    # Compare thunk VAs against natives.json
    thunk_mism = []
    for idx in range(265):
        exp = int(natives[idx]["thunk"], 16)
        if reg.get(idx) != exp:
            thunk_mism.append((idx, hex(reg.get(idx, 0)), hex(exp)))
    print(f"\nThunk VA mismatches: {thunk_mism}")

    # Now inspect ALL 265 thunks for:
    # 1) nargs (number of args popped/read from argbuf, or `add ...` / `call 0x57...`)
    # 2) impl VA (last `call 0x...` before ret/cleanup, excluding `0x63...` VM helpers? Let's check!)
    # 3) thunk_ret ('void' if `xor eax,eax`, 'bool' if `and eax,0xff`, 'int' otherwise)
    d = pd.EXE.read_bytes()
    _, secs = pd.load_pe_sections(d)

    impl_mism = []
    ret_mism = []
    float_impls = []
    for idx in range(265):
        tva = reg[idx]
        # Disassemble up to first `ret`
        lines = inspect_thunk(tva)
        thunk_lines = []
        for l in lines:
            thunk_lines.append(l)
            if re.search(r"\bret\b", l):
                break
        body = "\n".join(thunk_lines)
        calls = re.findall(r"call\s+0x([0-9a-f]+)", body)
        impl_va = int(calls[-1], 16) if calls else None
        if "xor    eax,eax" in body and "and    eax,0xff" not in body:
            tret = "void"
        elif "and    eax,0xff" in body:
            tret = "bool"
        else:
            tret = "int"
        if idx in (58, 111, 159) and not calls:
            # 58, 111, 159 might be tiny direct functions without a call!
            pass
        exp_impl = int(natives[idx]["impl"], 16)
        if impl_va != exp_impl and tva != exp_impl:
            impl_mism.append((idx, natives[idx]["name"], hex(impl_va or 0), hex(exp_impl)))
        if tret != natives[idx]["thunk_return"]:
            ret_mism.append((idx, natives[idx]["name"], tret, natives[idx]["thunk_return"]))

        # Check if impl uses x87 float instructions (d8..df opcode? Better: disassemble impl!)
        impl_txt = pd.disasm_va(exp_impl, 240)
        if re.search(r"\b(fld|fild|fstp|fst|fadd|fsub|fmul|fdiv|fcomp|fucom)\b", impl_txt):
            float_impls.append((idx, natives[idx]["name"], natives[idx]["args"]))

    print(f"Impl VA mismatches: {impl_mism}")
    print(f"Thunk ret mismatches: {ret_mism}")
    print(f"\nImpls with x87 float instructions ({len(float_impls)}):")
    for x in float_impls:
        print(" ", x)


if __name__ == "__main__":
    main()
