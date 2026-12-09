#!/usr/bin/env python3
"""Independent verification of .scb files, VM opcodes, and notes/natives.json against Game.exe."""
import json
import struct
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import pe_disasm as pd

GAME = (Path(__file__).resolve().parents[2] / "game")
LEVELS = GAME / "DATA" / "Levels"
NATIVES_JSON = (Path(__file__).resolve().parents[2] / "notes/natives.json")


class R:
    def __init__(self, d, o=0):
        self.d = d
        self.o = o

    def b(self, n):
        assert self.o + n <= len(self.d), f"EOF at {self.o:#x}"
        out = self.d[self.o : self.o + n]
        self.o += n
        return out

    def u8(self):
        return self.b(1)[0]

    def u32(self):
        return struct.unpack("<I", self.b(4))[0]

    def f32(self):
        return struct.unpack("<f", self.b(4))[0]

    def str8(self):
        return self.b(self.u8()).decode("latin1")

    def str32(self):
        return self.b(self.u32()).decode("latin1")


def parse_scb(path: Path):
    d = path.read_bytes()
    r = R(d)
    magic = r.b(8)
    assert magic == b"SBSCRIPT", f"{path.name}: bad magic {magic!r}"
    ver = r.f32()
    assert abs(ver - 1.5) < 1e-6, f"{path.name}: ver {ver}"
    nc = r.u32()
    classes = []
    for _ in range(nc):
        src = r.str32()
        cname = r.str32()
        nv = r.u32()
        vsz = r.u32()
        vars_ = []
        for _ in range(nv):
            vt = r.u8()
            tn = r.str8()
            vn = r.str32()
            off = r.u32()
            vars_.append((vt, tn, vn, off))
        nf = r.u32()
        funcs = []
        for _ in range(nf):
            fn = r.str32()
            fvals = struct.unpack("<6I", r.b(24))
            funcs.append((fn, *fvals))
        nq = r.u32()
        quads = []
        for _ in range(nq):
            op = r.u8()
            raw = r.b(8)
            quads.append((op, raw))
        classes.append({"source": src, "name": cname, "var_size": vsz, "vars": vars_, "funcs": funcs, "quads": quads})
    assert r.o == len(d), f"{path.name}: {len(d) - r.o} trailing bytes"
    return classes


def extract_game_natives():
    """Verify the 265-entry registration routine at 0x4075c0 and inspect each thunk."""
    d = pd.EXE.read_bytes()
    _, secs = pd.load_pe_sections(d)
    # 0x4075c0 sets *0x6c1948 = 0x109, allocates table, and fills 265 entries!
    # Let's check 0x4075c0..0x407f00 for `mov dword ptr [eax + idx*4], thunk_va` or similar.
    raw = pd.va_to_raw(secs, 0x4075c0)
    code = d[raw : raw + 0x1200]
    # Let's disassemble 0x4075c0 briefly first, or scan for thunk addresses in 0x404a80..0x4075c0
    return code


def main():
    nj = json.loads(NATIVES_JSON.read_text())
    natives = {e["index"]: e for e in nj["natives"]}
    print(f"Loaded {len(natives)} natives from natives.json")
    print("name_source counts:", Counter(e["name_source"] for e in nj["natives"]))
    print("purpose_confidence counts:", Counter(e["purpose_confidence"] for e in nj["natives"]))

    # 1. Verify Game.exe native registration table at 0x4075c0
    d = pd.EXE.read_bytes()
    _, secs = pd.load_pe_sections(d)
    raw0 = pd.va_to_raw(secs, 0x4075c0)
    # Inspect first 200 bytes of 0x4075c0 via pe_disasm to see exact pattern
    print("=== Sample of 0x4075c0 ===")
    print(pd.disasm_va(0x4075c0, 140))

    # 2. Parse all 39 .scb files
    scb_files = sorted(LEVELS.glob("*.scb"))
    print(f"Found {len(scb_files)} .scb files")

    op_counts = Counter()
    var_types = Counter()
    sources = set()
    total_classes = 0
    total_quads = 0
    total_native_calls = 0
    goto_minus1 = []
    f1_anomalies = []
    f2_anomalies = []
    f3_anomalies = []
    call_target_bad = []
    arg_count_bad = []
    void_ret_used = []

    # Track operand types pushed to each native arg!
    # Track simple intraprocedural type flow: 'I' (int const / int op / bool), 'F' (LDF / MOVF / float op),
    # or ('N', ret_idx) from NATIVEGETRETURN, or ('G', idx) from GETRETURN
    native_arg_sources = defaultdict(lambda: defaultdict(Counter))
    native_ret_uses = defaultdict(Counter)
    native_samples = defaultdict(list)

    for sf in scb_files:
        classes = parse_scb(sf)
        total_classes += len(classes)
        for cls in classes:
            sources.add(cls["source"])
            for vt, tn, vn, off in cls["vars"]:
                var_types[(vt, tn)] += 1
            quads = cls["quads"]
            total_quads += len(quads)
            starts = {f[1]: f for f in cls["funcs"]}

            # Check func headers
            fs = sorted(cls["funcs"], key=lambda x: x[1])
            for fi, f in enumerate(fs):
                fname, start, f1, f2, f3, f4, f5 = f
                end = fs[fi + 1][1] if fi + 1 < len(fs) else len(quads)
                op0, raw0 = quads[start]
                assert op0 == 0x03
                loc_sz, tmp_sz = struct.unpack_from("<HH", raw0, 0)
                assert (loc_sz, tmp_sz) == (f4, f5), f"{sf.name} {cls['name']}.{fname}: BEGINFUNC {(loc_sz, tmp_sz)} != {(f4, f5)}"
                has_retv = any(quads[q][0] == 0x07 for q in range(start, end))
                if (f2 == 4) != has_retv:
                    f2_anomalies.append((sf.name, cls["name"], fname, f2, has_retv))
                max_gp = max((struct.unpack_from("<I", quads[q][1], 4)[0] + 4 for q in range(start, end) if quads[q][0] == 0x08), default=0)
                if max_gp > f3:
                    f3_anomalies.append((sf.name, cls["name"], fname, f3, max_gp))

            # Walk quads
            sym_val = {}   # u16 -> ('I', val) | ('F', val) | ('NAT', idx) | ('CALL', fname) | ('VAR', hname) | ('UNK', op)
            pending_nat = []
            pending_call = 0
            last_nat_idx = None
            for qi, (op, raw) in enumerate(quads):
                op_counts[op] += 1
                a, b, c16 = struct.unpack_from("<HHH", raw, 0)
                c32, = struct.unpack_from("<I", raw, 4)
                i32, = struct.unpack_from("<i", raw, 4)
                f32, = struct.unpack_from("<f", raw, 4)
                u32a, = struct.unpack_from("<I", raw, 0)

                # Clear sym_val on branch targets (conservatively)
                if op == 0x02:  # PARAM
                    pending_call += 1
                elif op == 0x05:  # CALL
                    if u32a not in starts:
                        call_target_bad.append((sf.name, cls["name"], qi, u32a))
                    else:
                        tf = starts[u32a]
                        exp = (tf[4] - tf[3]) // 4
                        if pending_call != exp:
                            f3_anomalies.append((sf.name, cls["name"], qi, tf[0], pending_call, exp))
                    pending_call = 0
                elif op == 0x0b:  # NATIVEPARAM
                    pending_nat.append(sym_val.get(a, ("SYM", a)))
                elif op == 0x0c:  # NATIVECALL
                    idx = u32a
                    total_native_calls += 1
                    ne = natives.get(idx)
                    if ne is None or len(ne["args"]) != len(pending_nat):
                        arg_count_bad.append((sf.name, cls["name"], qi, idx, len(pending_nat)))
                    else:
                        for ai, src in enumerate(pending_nat):
                            native_arg_sources[idx][ai][src[0]] += 1
                        if len(native_samples[idx]) < 5:
                            native_samples[idx].append((sf.name, cls["name"], qi, list(pending_nat)))
                    pending_nat = []
                    last_nat_idx = idx
                elif op == 0x0d:  # NATIVEGETRETURN
                    if last_nat_idx is not None:
                        native_ret_uses[last_nat_idx]["used"] += 1
                        if natives[last_nat_idx]["thunk_return"] == "void":
                            void_ret_used.append((sf.name, cls["name"], qi, last_nat_idx))
                        sym_val[a] = ("NAT", last_nat_idx)
                    else:
                        sym_val[a] = ("UNK", op)
                elif op == 0x0e:  # GOTO
                    if u32a == 0xFFFFFFFF:
                        goto_minus1.append((sf.name, cls["name"], qi))
                    sym_val.clear()
                elif op in (0x0f, 0x10):  # IFNZ / IFZ
                    sym_val.clear()
                elif op == 0x11:  # MOVI
                    sym_val[a] = sym_val.get(b, ("MOVI", b))
                elif op == 0x12:  # MOVF
                    sym_val[a] = sym_val.get(b, ("MOVF", b))
                elif op == 0x13:  # LDI
                    sym_val[a] = ("I", i32)
                elif op == 0x14:  # LDF
                    sym_val[a] = ("F", f32)
                elif op in (0x16, 0x18, 0x20, 0x21, 0x22, 0x23, 0x2a, 0x2b, 0x2c, 0x2d, 0x2e, 0x2f):
                    sym_val[a] = ("FLOAT_OP", op)
                elif op in (0x15, 0x17, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29):
                    sym_val[a] = ("INT_OP", op)
                elif op in (0x08, 0x0a):
                    sym_val[a] = ("PARAM_OR_RET", op)

    print(f"Classes: {total_classes}, Quads: {total_quads}, NativeCalls: {total_native_calls}")
    print("Sources:", sources)
    print("Var types:", dict(var_types))
    print("GOTO -1:", goto_minus1)
    print("f2 anomalies:", f2_anomalies)
    print("f3 anomalies:", f3_anomalies)
    print("call target bad:", call_target_bad)
    print("arg count bad:", arg_count_bad)
    print("void ret used:", void_ret_used)
    print("op_counts:", {hex(k): v for k, v in sorted(op_counts.items())})

    # Check float mismatches at native call sites!
    print("\n=== Float vs Int argument checks at NATIVECALL sites ===")
    for idx, ne in sorted(natives.items()):
        for ai, akind in enumerate(ne["args"]):
            srcs = native_arg_sources[idx][ai]
            if not srcs:
                continue
            has_f = srcs.get("F", 0) + srcs.get("FLOAT_OP", 0)
            has_i = srcs.get("I", 0) + srcs.get("INT_OP", 0)
            if akind == "float" and has_i > 0:
                print(f"  WARNING #{idx} {ne['name']} arg {ai} is 'float' in json, but receives INT/I ({has_i}x): {dict(srcs)}")
            if akind != "float" and has_f > 0:
                print(f"  WARNING #{idx} {ne['name']} arg {ai} is '{akind}' in json, but receives FLOAT/F ({has_f}x): {dict(srcs)}")
                print(f"    samples: {native_samples[idx][:3]}")


if __name__ == "__main__":
    main()
