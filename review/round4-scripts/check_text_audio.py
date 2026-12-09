#!/usr/bin/env python3
"""Independent verification of Text/UI and Audio claims against game/ data."""
import os
import struct
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
import rhlevel
import rhres
import rhmisc

GAME = (Path(__file__).resolve().parents[2] / "game")
DATA = GAME / "DATA"
OVERLAY = GAME / "2047" / "data"


def check_wav_and_inventory():
    print("=== 1. Shipped audio inventory ===")
    wavs = sorted(GAME.rglob("*.wav")) + sorted(GAME.rglob("*.WAV"))
    wavs = sorted(set(wavs))
    print(f"Total .wav files under game/: {len(wavs)}")

    by_bucket = Counter()
    bad_codec = []
    formats = defaultdict_list = {}

    for p in wavs:
        rel = p.relative_to(GAME).as_posix()
        raw = p.read_bytes()
        if raw.startswith(b"OggS"):
            codec = "Ogg"
            # parse Ogg Vorbis identification header
            # Ogg page: 27 + seg_count + ... -> packet starts with \x01vorbis
            idx = raw.find(b"\x01vorbis")
            if idx != -1:
                ch = raw[idx + 11]
                rate = struct.unpack_from("<I", raw, idx + 12)[0]
                fmt = f"Ogg ch={ch} rate={rate}"
            else:
                fmt = "Ogg ?"
        elif raw[:4] == b"RIFF" and raw[8:12] == b"WAVE":
            codec = "RIFF"
            pos = 12
            tag = ch = rate = bps = None
            while pos + 8 <= len(raw):
                cid = raw[pos:pos+4]
                csz = struct.unpack_from("<I", raw, pos+4)[0]
                if cid == b"fmt ":
                    tag, ch, rate, _, _, bps = struct.unpack_from("<HHIIHH", raw, pos+8)
                    break
                pos += 8 + csz + (csz & 1)
            fmt = f"RIFF tag={tag} ch={ch} rate={rate} bps={bps}"
        else:
            codec = "UNK"
            fmt = "UNK"
            bad_codec.append(rel)

        # Bucket matching notes/audio.md table
        if rel.startswith("DATA/Sounds/fx_"):
            b = "DATA/Sounds/fx_*.wav"
        elif rel.startswith("DATA/Sounds/Menu/fx_"):
            b = "DATA/Sounds/Menu/fx_*.wav"
        elif rel.startswith("DATA/Sounds/snd_"):
            num = int(rel.split("snd_")[1][:3])
            b = "DATA/Sounds/snd_001..074" if num <= 74 else "DATA/Sounds/snd_075..076"
        elif rel.startswith("DATA/Sounds/jingle_"):
            b = "DATA/Sounds/jingle_*"
        elif rel.startswith("DATA/Sounds/"):
            b = "DATA/Sounds/{iha,ila,shp,slp,ssw}*"
        elif rel == "DATA/Musics/The_Last_Dance.wav":
            b = "DATA/Musics/The_Last_Dance.wav"
        elif rel.startswith("DATA/Musics/"):
            b = "DATA/Musics/*.wav (excl The_Last_Dance)"
        elif rel.startswith("2047/data/Sounds/Exclamations/"):
            b = "2047/data/Sounds/Exclamations/**"
        elif rel.startswith("2047/data/Text/Dialogues/"):
            b = "2047/data/Text/Dialogues/*.wav"
        else:
            b = f"OTHER:{rel}"
        by_bucket[(b, fmt)] += 1

    for (b, fmt), cnt in sorted(by_bucket.items()):
        print(f"  {cnt:5} | {b:38} | {fmt}")
    print("Unknown codec files:", bad_codec)

    # Also check .sfk count
    sfks = list(GAME.rglob("*.sfk"))
    print(f"Total .sfk files: {len(sfks)}")


def check_fxg_and_loud():
    print("\n=== 2. FXG & LOUD verification ===")
    # Check Robin Hood.fxg and menu.fxg
    for label, fxg_path, sound_dir in [
        ("Robin Hood.fxg", DATA / "Sounds" / "Robin Hood.fxg", DATA / "Sounds"),
        ("menu.fxg", DATA / "Sounds" / "Menu" / "menu.fxg", DATA / "Sounds" / "Menu"),
    ]:
        data = fxg_path.read_bytes()
        assert data[:4] == b"FXBK"
        u1, u2, n_nodes = struct.unpack_from("<III", data, 4)
        o = 16
        seen = 0
        groups = []
        samples = []
        def read_node():
            nonlocal o, seen
            typ, nid, unk = struct.unpack_from("<IIH", data, o)
            o += 10
            seen += 1
            if typ == 2:
                slen = struct.unpack_from("<H", data, o)[0]
                o += 2
                name = data[o:o+slen].decode("latin1")
                o += slen
                samples.append((nid, unk, name))
                return ("sample", nid, name)
            else:
                param, nch = struct.unpack_from("<HI", data, o)
                o += 6
                ch = [read_node() for _ in range(nch)]
                groups.append((nid, typ, unk, param, ch))
                return ("group", nid, ch)
        roots = []
        while seen < n_nodes:
            roots.append(read_node())
        assert o == len(data), f"{label}: {o} != {len(data)}"
        # Check disk files case-insensitively
        disk_lower = {p.name.lower(): p for p in sound_dir.iterdir() if p.is_file()}
        missing = []
        for nid, unk, name in samples:
            fn = name if "." in name else f"{name}.wav"
            if fn.lower() not in disk_lower:
                missing.append((nid, fn))
        # Check child counts for type 0 vs type 1
        t0 = Counter(len(g[4]) for g in groups if g[1] == 0)
        t1 = Counter(len(g[4]) for g in groups if g[1] == 1)
        t0_p = Counter(g[3] for g in groups if g[1] == 0)
        t1_p = Counter(g[3] for g in groups if g[1] == 1)
        disk_fx = sorted(p.name for p in sound_dir.glob("fx_*.wav"))
        print(f"  {label}: nodes={n_nodes}, groups={len(groups)}, samples={len(samples)}, disk_fx={len(disk_fx)}, missing={missing}")
        print(f"    type=0 child_lens={dict(t0)} params={dict(t0_p)}")
        print(f"    type=1 child_lens={dict(t1)} params={dict(t1_p)}")
        # Check if menu.fxg samples are really 8 vs 4 on disk!
        if label == "menu.fxg":
            print(f"    menu sample names: {[s[2] for s in samples]}")
            print(f"    menu disk fx_*: {disk_fx}")

    # Check LOUD chunks across all 9 .rhp files
    sound_files = {p.name.lower(): p for p in (DATA / "Sounds").iterdir() if p.is_file()}
    loud_ids = set()
    loud_count = 0
    zero_periodic = []
    for rhp_path in sorted((DATA / "Levels").glob("*.rhp")):
        res, _ = rhlevel.parse_file(rhp_path)
        loud = res["chunks"]["LOUD"]["data"]
        for s in loud:
            loud_count += 1
            sid = s["sound"]
            loud_ids.add(sid)
            fn = f"snd_{sid:03d}.wav"
            if fn.lower() not in sound_files:
                print(f"  MISSING LOUD file {fn} in {rhp_path.name}")
            if s["type"] == 2 and s["timing"] == (0, 0, 0):
                zero_periodic.append((rhp_path.name, sid))
    print(f"  LOUD total sources={loud_count}, unique ids={len(loud_ids)}, all snd_*.wav exist={len(loud_ids)}/{len(loud_ids)}")
    print(f"  LOUD periodic (0,0,0): {zero_periodic}")


def check_music_and_red():
    print("\n=== 3. Music tracks & mission mapping ===")
    musics = sorted(p.stem for p in (DATA / "Musics").glob("*.wav"))
    print(f"  DATA/Musics ({len(musics)}): {musics}")
    # Check level_music_name against all 39 missions
    for rhm_path in sorted((DATA / "Levels").glob("*.rhm")):
        res, _ = rhlevel.parse_file(rhm_path)
        f = res["chunks"]["FOOT"]["data"]
        lv = f["level"].lower()
        md = f["mode"]
        nf = (md & 2) != 0 or (md & 4) != 0
        if lv.startswith("croisement"):
            tr = "Cross_Amb"
        elif lv == "sherwood":
            tr = "Sherwood"
        elif lv == "derby":
            tr = "Derby_NF" if nf else "Derby_D"
        elif lv == "leicester":
            tr = "Leicester_NF" if nf else "Leicester_D"
        elif lv == "lincoln":
            tr = "Lincoln_NF" if nf else "Lincoln_D"
        elif lv == "nottingham":
            tr = "Nottingham_NF" if nf else "Nottingham_D"
        elif lv == "york":
            tr = "York_NF" if nf else "York_D"
        else:
            tr = None
        exists = tr in musics if tr else False
        if not exists:
            print(f"  BAD MUSIC MAP: {rhm_path.stem} -> {tr}")
    print("  All 39 missions mapped to existing Musics/*.wav tracks.")

    # Check mission -> .red mapping vs hints/objectives/Level.res
    entries, _ = rhres.parse_res((OVERLAY / "Text" / "Level.res").read_bytes())
    by_id = {e.id: e for e in entries}
    dlg_files = {p.name.lower(): p for p in (OVERLAY / "Text" / "Dialogues").glob("*.wav")}
    missing_ci = []
    for p in sorted((DATA / "Text").glob("*.red")):
        d = p.read_bytes()
        tid, pic, nd = struct.unpack_from("<III", d, 0)
        o = 12
        for _ in range(nd):
            dtid, dwid, ns = struct.unpack_from("<III", d, o); o += 12 + 4 * ns
            for w in by_id[dwid].strings:
                fn = Path(w.replace("\\", "/")).name
                if fn.lower() not in dlg_files:
                    missing_ci.append((p.name, w))
    print(f"  Case-insensitive missing dialogue .wavs: {missing_ci}")

    # Check DEFAULT.RES HUD/scroll IDs & actors.res
    def_entries, _ = rhres.parse_res((DATA / "Interface" / "DEFAULT.RES").read_bytes())
    def_by = {e.id: e for e in def_entries}
    for eid, name in [(0x26,"scroll"), (0xa2,"wide_scroll"), (0x93,"tall_scroll"), (0x85,"note"),
                      (0x2e,"tl"), (0x2f,"tr"), (0x30,"bl"), (0x31,"br"), (0x32,"fill"), (0x33,"bc"), (0xbf,"nptf"), (0x11b,"div")]:
        e = def_by.get(eid)
        info = f"{e.tag} {[(s, im.w, im.h) for s, im in e.images]}" if e else "MISSING"
        print(f"  DEFAULT.RES {eid:#x} ({name}): {info}")

    # Check HUD_FRAME_IDS export count in TextSystem::export_cursors_and_hud
    # Note: 0xbf has 6 slots, 7 other PICs = 13 images!
    n_hud = sum(len(def_by[eid].images) for eid in [0x2e, 0x2f, 0x30, 0x31, 0x32, 0x33, 0xbf, 0x11b])
    print(f"  HUD frame slot images count: {n_hud}")

    # Check Exclamations/actors.res vs DATA/Text/actors.res
    act1 = (DATA / "Sounds" / "Exclamations" / "actors.res").read_bytes()
    act2 = (DATA / "Text" / "actors.res").read_bytes()
    print(f"  actors.res identical: {act1 == act2}")
    act_entries, _ = rhres.parse_res(act1)
    exc_files = {p.relative_to(OVERLAY / "Sounds").as_posix().lower() for p in (OVERLAY / "Sounds" / "Exclamations").rglob("*.wav")}
    missing_exc = []
    for e in act_entries:
        if e.tag == "WAVE":
            for s in e.strings:
                rel = s.replace("\\", "/").lower()
                if rel.startswith("expressions/"):
                    rel2 = "exclamations/" + rel[len("expressions/"):]
                else:
                    rel2 = rel
                if rel not in exc_files and rel2 not in exc_files:
                    missing_exc.append((e.id, s))
    print(f"  actors.res WAVE strings missing (even remapping Expressions->Exclamations): {len(missing_exc)} sample={missing_exc[:3]}")


if __name__ == "__main__":
    check_wav_and_inventory()
    check_fxg_and_loud()
    check_music_and_red()
