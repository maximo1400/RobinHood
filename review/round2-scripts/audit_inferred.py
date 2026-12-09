#!/usr/bin/env python3
"""Audit all 265 thunks cleanly and inspect all 171 inferred natives + 20 unknown natives."""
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


def read_cstr(d, secs, va):
    try:
        raw = pd.va_to_raw(secs, va)
    except ValueError:
        return None
    s = d[raw : raw + 200].split(b"\0", 1)[0]
    try:
        t = s.decode("latin1")
        return t if t.isprintable() else None
    except Exception:
        return None


def main():
    nj = json.loads(NATIVES_JSON.read_text())
    natives = {e["index"]: e for e in nj["natives"]}
    d = pd.EXE.read_bytes()
    _, secs = pd.load_pe_sections(d)

    # 1. Clean thunk audit
    txt = pd.disasm_va(0x4075c0, 0x1600)
    reg = {}
    for line in txt.splitlines():
        m = re.search(r"mov\s+DWORD PTR \[(?:eax|ecx|edx|ebx|esi|edi)(?:\+0x([0-9a-f]+))?\],0x([0-9a-f]+)", line)
        if m:
            off = int(m.group(1), 16) if m.group(1) else 0
            va = int(m.group(2), 16)
            if 0x404a00 <= va <= 0x640000 and off % 4 == 0 and off // 4 < 265:
                reg[off // 4] = va

    bad_thunks = []
    for idx in range(265):
        tva = reg[idx]
        tlines = [l.strip() for l in pd.disasm_va(tva, 96).splitlines() if ":" in l]
        first = tlines[0]
        if "\tjmp " in first:
            impl_va = int(re.search(r"jmp\s+0x([0-9a-f]+)", first).group(1), 16)
            nargs = 0
            # Check return at impl_va for simple getters/stubs
            ilines = [l.strip() for l in pd.disasm_va(impl_va, 64).splitlines() if ":" in l]
            ibody = []
            for l in ilines:
                ibody.append(l)
                if re.search(r"\bret\b", l):
                    break
            ib = "\n".join(ibody)
            if "xor    eax,eax" in ib and len(ibody) <= 3:
                tret = "int"  # literal 0 ptr/handle (#111/#159)
            else:
                tret = "int"  # raw eax
        else:
            body = []
            for l in tlines:
                body.append(l)
                if re.search(r"\bret\b", l):
                    break
            bstr = "\n".join(body)
            calls = re.findall(r"call\s+0x([0-9a-f]+)", bstr)
            impl_va = int(calls[-1], 16)
            # Determine nargs popped from [ecx+4] / [edx+4] / [eax+4]
            m_sub = re.search(r"lea\s+\w+,\[(?:eax|ecx|edx)\-0x([0-9a-f]+)\]", bstr)
            if m_sub:
                nargs = int(m_sub.group(1), 16) // 4
            elif "add    ecx,0xfffffffc" in bstr or "add    eax,0xfffffffc" in bstr:
                nargs = 1
            elif "add    " in bstr:
                m_add = re.search(r"add\s+\w+,0xffffff([0-9a-f]{2})", bstr)
                nargs = (256 - int(m_add.group(1), 16)) // 4 if m_add else 0
            else:
                nargs = 0
            if "xor    eax,eax" in bstr and "and    eax,0xff" not in bstr:
                tret = "void"
            elif "and    eax,0xff" in bstr:
                tret = "bool"
            else:
                tret = "int"
        ne = natives[idx]
        if (tva != int(ne["thunk"], 16) or impl_va != int(ne["impl"], 16)
                or nargs != len(ne["args"]) or (tret != ne["thunk_return"] and not "\tjmp " in first)):
            bad_thunks.append((idx, ne["name"], (hex(tva), hex(impl_va), nargs, tret),
                               (ne["thunk"], ne["impl"], len(ne["args"]), ne["thunk_return"])))
    print(f"Clean thunk audit mismatches: {bad_thunks}")

    # 2. Collect .scb call-site details for ALL natives
    scb_files = sorted(cs.LEVELS.glob("*.scb"))
    call_examples = defaultdict(list)
    ret_comparisons = defaultdict(Counter)
    ret_passed_to = defaultdict(Counter)
    arg_passed_from = defaultdict(lambda: defaultdict(Counter))

    for sf in scb_files:
        for cls in cs.parse_scb(sf):
            quads = cls["quads"]
            sym = {}
            pending = []
            last_nat = None
            last_ret_sym = None
            for qi, (op, raw) in enumerate(quads):
                a, b, c16 = struct.unpack_from("<HHH", raw, 0)
                i32, = struct.unpack_from("<i", raw, 4)
                f32, = struct.unpack_from("<f", raw, 4)
                u32a, = struct.unpack_from("<I", raw, 0)
                if op == 0x0b:
                    pending.append(sym.get(a, f"S/T/H({a>>14},{a&0x3fff})"))
                elif op == 0x0c:
                    idx = u32a
                    for ai, p in enumerate(pending):
                        arg_passed_from[idx][ai][str(p) if not isinstance(p, tuple) else p[0]] += 1
                    if len(call_examples[idx]) < 4:
                        call_examples[idx].append((sf.name, cls["name"], qi, list(pending)))
                    pending = []
                    last_nat = idx
                elif op == 0x0d:
                    sym[a] = ("NAT", last_nat)
                    last_ret_sym = (a, last_nat)
                elif op == 0x0f and last_ret_sym and a == last_ret_sym[0]:
                    ret_comparisons[last_ret_sym[1]]["IFNZ"] += 1
                elif op in (0x24, 0x25, 0x26, 0x27, 0x28, 0x29):
                    if b in sym and isinstance(sym[b], tuple) and sym[b][0] == "NAT":
                        ret_comparisons[sym[b][1]][f"cmp({op:#x}, {sym.get(c16)})"] += 1
                    sym[a] = ("IC", op)
                elif op == 0x13:
                    sym[a] = ("I", hex(i32 & 0xffffffff) if i32 < -10000 else i32)
                elif op == 0x14:
                    sym[a] = ("F", round(f32, 3))
                elif op == 0x11:
                    sym[a] = sym.get(b, ("MOV", b))
                elif op == 0x12:
                    sym[a] = sym.get(b, ("MOVF", b))
                elif op == 0x18:
                    sym[a] = ("ITOF", sym.get(b))
                elif op in (0x0e, 0x0f, 0x10):
                    sym.clear()
                    last_ret_sym = None

    # 3. Inspect every inferred/unknown native's impl for strings & calls
    print("\n=== Auditing 171 'inferred' + 20 'unknown' natives ===")
    for idx in sorted(natives):
        ne = natives[idx]
        if ne["name_source"] == "error-string" and ne["purpose_confidence"] != "unknown":
            continue
        impl_va = int(ne["impl"], 16)
        itxt = pd.disasm_va(impl_va, 220)
        # Find pushed 0x6a../0x6b.. string VAs
        strs = []
        for m in re.finditer(r"push\s+0x(6[89ab][0-9a-f]{4})", itxt):
            sva = int(m.group(1), 16)
            s = read_cstr(d, secs, sva)
            if s and "RHScript" not in s:
                strs.append(s)
        calls = re.findall(r"call\s+0x([0-9a-f]+)", itxt)
        exs = call_examples[idx][:2]
        cmps = dict(ret_comparisons[idx])
        print(f"#{idx:3d} [{ne['purpose_confidence']:8s}] {ne['name']}({','.join(ne['args'])})->{ne['returns']} "
              f"(uses={ne['used_by_scripts']:4d}) | strs={strs[:2]} | ex={exs} | cmps={cmps if cmps else ''}")


if __name__ == "__main__":
    main()
