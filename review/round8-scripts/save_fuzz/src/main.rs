use flate2::Compression;
use flate2::write::ZlibEncoder;
use rhviewer::campaign::Campaign;
use rhviewer::formats::bank::SpriteBank;
use rhviewer::gamedata::GameData;
use rhviewer::save::{
    CampaignProgress, SaveHeader, SessionState, decode_campaign, decode_mission_save,
    decode_save_header, decode_settings, encode_campaign, encode_mission_save, encode_settings,
};
use rhviewer::scene::Scene;
use rhviewer::script::ScriptRuntime;
use rhviewer::ui::{Difficulty, MenuSettings};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn check_no_panic<F: FnOnce() -> anyhow::Result<T>, T>(label: &str, f: F) -> Option<anyhow::Result<T>> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(res) => Some(res),
        Err(e) => {
            let msg = if let Some(s) = e.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = e.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic".to_string()
            };
            println!("PANIC in {label}: {msg}");
            None
        }
    }
}

fn main() {
    let gd = GameData::new(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../game"))).expect("open game");
    let _bank = SpriteBank::open_game(&gd).expect("bank");
    let mut scene = Scene::load(&gd, "H01_Lin_VL").expect("load H01");
    let mut script = ScriptRuntime::load(&gd, &scene).expect("load script").expect("H01 has script");
    script.start(&scene);
    for t in 1..=50u64 {
        scene.step(t);
        script.tick(&mut scene);
    }

    let header = SaveHeader {
        version: 1,
        mission_name: "H01_Lin_VL".to_string(),
        mission_title: "Lincoln".to_string(),
        timestamp_secs: 1_700_000_000,
        sim_tick: 50,
        in_campaign: true,
        difficulty: Difficulty::Medium,
    };
    let session = SessionState {
        time_bits: 2.0f64.to_bits(),
        sim_tick: 50,
        cam_x: 100.0,
        cam_y: 200.0,
        cam_zoom: 1.0,
        selected_heroes: vec![0],
        ..Default::default()
    };

    let valid = encode_mission_save(&header, &session, &scene, Some(&script)).expect("encode");
    println!("Encoded valid save: {} bytes", valid.len());

    // Sanity roundtrip
    let dec = decode_mission_save(&valid).expect("decode valid");
    let mut s2 = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let mut rt2 = ScriptRuntime::load(&gd, &s2).unwrap().unwrap();
    dec.restore(&mut s2, Some(&mut rt2)).expect("restore valid");
    println!("Valid roundtrip OK");

    // 1. Truncation at every byte offset 0..valid.len()
    let mut trunc_panics = 0;
    let mut trunc_accepted = 0;
    for len in 0..valid.len() {
        let slice = &valid[..len];
        let _ = check_no_panic(&format!("header trunc len={len}"), || decode_save_header(slice));
        match check_no_panic(&format!("decode trunc len={len}"), || decode_mission_save(slice)) {
            Some(Ok(_)) => trunc_accepted += 1,
            Some(Err(_)) => {}
            None => trunc_panics += 1,
        }
    }
    println!("Truncation (0..{}): panics={trunc_panics}, unexpected_ok={trunc_accepted}", valid.len());

    // 2. Single-byte flips across entire save file
    let mut flip_panics = 0;
    let mut flip_accepted = 0;
    for pos in 0..valid.len() {
        let mut bad = valid.clone();
        bad[pos] ^= 0x55;
        let _ = check_no_panic(&format!("header flip pos={pos}"), || decode_save_header(&bad));
        match check_no_panic(&format!("decode flip pos={pos}"), || decode_mission_save(&bad)) {
            Some(Ok(_)) => {
                // Note: flipping inside unparsed header padding (none) or unused zlib trailer?
                flip_accepted += 1;
            }
            Some(Err(_)) => {}
            None => flip_panics += 1,
        }
    }
    println!("Byte flip (all {} offsets): panics={flip_panics}, ok={flip_accepted}", valid.len());

    // 3. Targeted header corruptions
    // Find offset of raw_len, crc32, comp_len:
    // magic(6) + ver(2) + str(4+10) + str(4+7) + ts(8) + tick(8) + in_camp(1) + diff(1) = 51
    let off_raw_len = 6 + 2 + (4 + header.mission_name.len()) + (4 + header.mission_title.len()) + 8 + 8 + 1 + 1;
    let cases: Vec<(&str, Box<dyn Fn(&mut Vec<u8>)>)> = vec![
        ("bad_magic", Box::new(|b| b[0] = b'X')),
        ("ver_0", Box::new(|b| b[6..8].copy_from_slice(&0u16.to_le_bytes()))),
        ("ver_2", Box::new(|b| b[6..8].copy_from_slice(&2u16.to_le_bytes()))),
        ("ver_ffff", Box::new(|b| b[6..8].copy_from_slice(&0xffffu16.to_le_bytes()))),
        ("bad_bool", Box::new(move |b| b[off_raw_len - 2] = 2)),
        ("bad_diff", Box::new(move |b| b[off_raw_len - 1] = 9)),
        ("raw_len_0", Box::new(move |b| b[off_raw_len..off_raw_len + 4].copy_from_slice(&0u32.to_le_bytes()))),
        ("raw_len_huge", Box::new(move |b| b[off_raw_len..off_raw_len + 4].copy_from_slice(&(65 * 1024 * 1024u32).to_le_bytes()))),
        ("raw_len_max", Box::new(move |b| b[off_raw_len..off_raw_len + 4].copy_from_slice(&u32::MAX.to_le_bytes()))),
        ("crc_flip", Box::new(move |b| b[off_raw_len + 4] ^= 0xff)),
        ("comp_len_0", Box::new(move |b| b[off_raw_len + 8..off_raw_len + 12].copy_from_slice(&0u32.to_le_bytes()))),
        ("comp_len_huge", Box::new(move |b| b[off_raw_len + 8..off_raw_len + 12].copy_from_slice(&u32::MAX.to_le_bytes()))),
        ("str_len_huge", Box::new(|b| b[8..12].copy_from_slice(&u32::MAX.to_le_bytes()))),
    ];
    for (name, mutator) in cases {
        let mut bad = valid.clone();
        mutator(&mut bad);
        let r = check_no_panic(name, || decode_mission_save(&bad));
        println!("  case {name:15}: {:?}", r.map(|x| x.map(|_| "OK").map_err(|e| e.to_string())));
    }

    // 4. Wrong mission name in restore()
    {
        let mut bad_hdr = header.clone();
        bad_hdr.mission_name = "H02_Not_EC".to_string();
        let bad_m = encode_mission_save(&bad_hdr, &session, &scene, Some(&script)).unwrap();
        let dec_m = decode_mission_save(&bad_m).unwrap();
        let r = check_no_panic("wrong_mission_restore", || dec_m.restore(&mut s2, Some(&mut rt2)));
        println!("  case wrong_mission_restore: {:?}", r.map(|x| x.map(|_| "OK").map_err(|e| e.to_string())));
    }

    // 5. Payload corruption with valid container CRC (tests restore() robustness)
    // Extract raw payload by decompressing valid[off_raw_len+12..]
    {
        use flate2::read::ZlibDecoder;
        use std::io::Read;
        let mut z = ZlibDecoder::new(&valid[off_raw_len + 12..]);
        let mut payload = Vec::new();
        z.read_to_end(&mut payload).unwrap();

        let wrap_payload = |p: &[u8]| -> Vec<u8> {
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(p).unwrap();
            let comp = enc.finish().unwrap();
            let mut out = valid[..off_raw_len].to_vec();
            out.extend_from_slice(&(p.len() as u32).to_le_bytes());
            out.extend_from_slice(&crc32(p).to_le_bytes());
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&comp);
            out
        };

        // Sample payload truncations and byte flips
        let t_load = std::time::Instant::now();
        let _tmp_st = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let _tmp_rt = ScriptRuntime::load(&gd, &_tmp_st).unwrap().unwrap();
        println!("Single H01 Scene+Script load took {:?}", t_load.elapsed());

        let mut restore_panics = 0;
        let mut offsets: Vec<usize> = (0..32.min(payload.len())).step_by(2).collect();
        offsets.extend((32..payload.len()).step_by(997));
        offsets.push(payload.len().saturating_sub(1));
        for (idx, &off) in offsets.iter().enumerate() {
            let bad_bytes = wrap_payload(&payload[..off]);
            let dec = decode_mission_save(&bad_bytes).unwrap();
            let mut st = Scene::load(&gd, "H01_Lin_VL").unwrap();
            let mut rtt = ScriptRuntime::load(&gd, &st).unwrap().unwrap();
            if check_no_panic(&format!("restore trunc off={off}"), || dec.restore(&mut st, Some(&mut rtt))).is_none() {
                restore_panics += 1;
            }
            if idx % 10 == 0 {
                eprintln!("  trunc {}/{}: off={off}", idx + 1, offsets.len());
            }
        }
        for (idx, &off) in offsets.iter().enumerate() {
            let mut p2 = payload.clone();
            p2[off] ^= 0x55;
            let bad_bytes = wrap_payload(&p2);
            let dec = decode_mission_save(&bad_bytes).unwrap();
            let mut st = Scene::load(&gd, "H01_Lin_VL").unwrap();
            let mut rtt = ScriptRuntime::load(&gd, &st).unwrap().unwrap();
            if check_no_panic(&format!("restore flip off={off}"), || dec.restore(&mut st, Some(&mut rtt))).is_none() {
                restore_panics += 1;
            }
            if idx % 10 == 0 {
                eprintln!("  flip {}/{}: off={off}", idx + 1, offsets.len());
            }
        }
        println!("Valid-CRC payload corruption ({} offsets): restore_panics={restore_panics}", offsets.len());

        // Zlib-bomb check: small raw_len header claiming 16 bytes, compressed 1 MiB of zeros
        let big_zeros = vec![0u8; 1024 * 1024];
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
        enc.write_all(&big_zeros).unwrap();
        let comp = enc.finish().unwrap();
        let mut bomb = valid[..off_raw_len].to_vec();
        bomb.extend_from_slice(&16u32.to_le_bytes());
        bomb.extend_from_slice(&crc32(&big_zeros[..16]).to_le_bytes());
        bomb.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        bomb.extend_from_slice(&comp);
        let t0 = std::time::Instant::now();
        let r = check_no_panic("zlib_bomb_1mb", || decode_mission_save(&bomb));
        println!("  case zlib_bomb_1mb ({} -> 1MiB): {:?} in {:?}", comp.len(), r.map(|x| x.map(|_| "OK").map_err(|e| e.to_string())), t0.elapsed());
    }

    // 6. Settings & Campaign TOML corruption
    let valid_set = encode_settings(&MenuSettings::default());
    let mut set_panics = 0;
    for end in 0..=valid_set.len() {
        if let Ok(sub) = std::str::from_utf8(&valid_set.as_bytes()[..end]) {
            if check_no_panic(&format!("settings trunc {end}"), || decode_settings(sub)).is_none() {
                set_panics += 1;
            }
        }
    }
    for bad in [
        "version = 99\n",
        "fx_volume = NaN\n",
        "difficulty = \"impossible\"\n",
        "key_set = \"dvorak\"\n",
        "broken line without equals\n",
        "fx_volume = -inf\n",
    ] {
        let r = check_no_panic(&format!("settings {bad:?}"), || decode_settings(bad));
        println!("  settings {bad:?} -> {:?}", r.map(|x| x.map(|_| "OK").map_err(|e| e.to_string())));
    }
    println!("Settings truncation panics: {set_panics}");

    let missions = rhviewer::campaign::parse_missions(&gd.read(&["DATA", "Configuration", "profile.cpf"]).unwrap()).unwrap();
    let camp = Campaign::new(missions, 42);
    let valid_camp = encode_campaign(&CampaignProgress::from_campaign(&camp));
    let mut camp_panics = 0;
    for end in 0..=valid_camp.len() {
        if let Ok(sub) = std::str::from_utf8(&valid_camp.as_bytes()[..end]) {
            if check_no_panic(&format!("campaign trunc {end}"), || decode_campaign(sub)).is_none() {
                camp_panics += 1;
            }
        }
    }
    for bad in [
        "version = 99\n",
        "[]\n",
        "[\n",
        "done = [\"HA\", \"unclosed\n",
        "[values]\nbad = 1\n",
        "team = [\"abc\"]\n",
    ] {
        let r = check_no_panic(&format!("campaign {bad:?}"), || decode_campaign(bad));
        println!("  campaign {bad:?} -> {:?}", r.map(|x| x.map(|_| "OK").map_err(|e| e.to_string())));
    }
    println!("Campaign truncation panics: {camp_panics}");
}
