use super::*;
use crate::save::mission::save_snapshot;
use crate::actions::Order;
use crate::campaign::Campaign;
use crate::gamedata::{GameData, test_game_data};
use crate::scene::Scene;
use crate::script::ScriptRuntime;
use crate::ui::{Difficulty, KeySet, MenuSettings};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("robinhood_rs_test_{prefix}_{}_{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn settings_round_trip() {
    let dir = TempDir::new("settings");
    let path = dir.0.join("nested").join("settings.toml");
    let mut custom_keys = crate::input::InputBindings::preset_diks(KeySet::Wasd);
    custom_keys[crate::input::BindAction::CrouchDown.slot()] = 0x2f; // V
    custom_keys[crate::input::BindAction::Action1.slot()] = 0; // unbound
    let orig = MenuSettings {
        fx_volume: 0.42,
        music_volume: 0.15,
        dialogue_volume: 0.95,
        comments_volume: 0.65,
        comments_frequency: 7,
        transparent_shadows: false,
        stronger_shadows: true,
        hd_characters: true,
        remade_art: false,
        alpha_fov: false,
        background_animations: false,
        effect_animations: false,
        display_outlines: true,
        auto_continue_melee: false,
        difficulty: Difficulty::Hard,
        key_set: KeySet::UserDefined,
        custom_keys,
        wide_zoom: false,
        ui_scale: crate::ui::UiScale::X2,
        color_palette: crate::ui::ColorPalette::ColorBlind,
        voice_captions: true,
        fov_toggle: true,
        reduced_flashes: true,
        ..MenuSettings::default()
    };
    save_settings_to(&path, &orig).unwrap();
    let loaded = load_settings_from(&path).unwrap();
    assert!((loaded.fx_volume - orig.fx_volume).abs() < 1e-4);
    assert!((loaded.music_volume - orig.music_volume).abs() < 1e-4);
    assert!((loaded.dialogue_volume - orig.dialogue_volume).abs() < 1e-4);
    assert!((loaded.comments_volume - orig.comments_volume).abs() < 1e-4);
    assert_eq!(loaded.comments_frequency, orig.comments_frequency);
    assert_eq!((loaded.wide_zoom, loaded.ui_scale), (orig.wide_zoom, orig.ui_scale));
    assert_eq!(
        (loaded.color_palette, loaded.voice_captions, loaded.fov_toggle, loaded.reduced_flashes),
        (orig.color_palette, orig.voice_captions, orig.fov_toggle, orig.reduced_flashes),
    );
    assert_eq!(loaded.transparent_shadows, orig.transparent_shadows);
    assert_eq!(loaded.stronger_shadows, orig.stronger_shadows);
    assert!(loaded.hd_characters && !loaded.hd_backgrounds && !loaded.remade_art);
    assert_eq!(loaded.alpha_fov, orig.alpha_fov);
    assert_eq!(loaded.background_animations, orig.background_animations);
    assert_eq!(loaded.effect_animations, orig.effect_animations);
    assert_eq!(loaded.display_outlines, orig.display_outlines);
    assert_eq!(loaded.auto_continue_melee, orig.auto_continue_melee);
    assert_eq!(loaded.difficulty, orig.difficulty);
    assert_eq!(loaded.key_set, orig.key_set);
    assert_eq!(loaded.custom_keys, orig.custom_keys);

    // Omitted new keys keep their safe defaults on legacy files (v2 and v3).
    let legacy = decode_settings("version = 2\nfx_volume = 0.5\n").unwrap();
    assert!(legacy.auto_continue_melee);
    assert!((legacy.comments_volume - MenuSettings::default().comments_volume).abs() < 1e-4);
    assert_eq!(legacy.comments_frequency, MenuSettings::default().comments_frequency);
    assert!(!legacy.has_custom_keys());
    let v3 = decode_settings("version = 3\ncomments_volume = 0.4\ncomments_frequency = 3\n").unwrap();
    assert!((v3.comments_volume - 0.4).abs() < 1e-4);
    assert_eq!(v3.comments_frequency, 3);
    assert!(!v3.has_custom_keys());

    // v4 loads with both animation toggles on and re-encodes as v5.
    let v4 = decode_settings(
        "version = 4\nfx_volume = 0.25\nalpha_fov = false\nkey_set = \"default2\"\neffect_animations = false\n",
    )
    .unwrap();
    assert!(v4.background_animations && v4.effect_animations);
    assert!((v4.fx_volume - 0.25).abs() < 1e-4);
    assert!(!v4.alpha_fov);
    assert_eq!(v4.key_set, KeySet::Default2);
    let mut v5 = v4.clone();
    v5.effect_animations = false;
    let text = encode_settings(&v5);
    assert!(text.contains(&format!("version = {SETTINGS_VERSION}")) && SETTINGS_VERSION == 11);
    let back = decode_settings(&text).unwrap();
    assert!(back.background_animations && !back.effect_animations);

    // v5 -> v6: the texture filter is fixed; an old `upscale_mode` (any value, even an unknown
    // one) is ignored and no longer written.
    for mode in ["nearest", "linear", "sharp2x", "bogus"] {
        let old = decode_settings(&format!("version = 5\nupscale_mode = \"{mode}\"\nfx_volume = 0.3\n")).unwrap();
        assert!((old.fx_volume - 0.3).abs() < 1e-4, "{mode}");
    }
    assert!(!text.contains("upscale_mode"));

    // v6 -> v7 [eng]: far zoom and UI size; old files get far zoom on and auto size, and the
    // new keys round-trip.
    let v6 = decode_settings("version = 6\nwide_zoom = false\nui_scale = \"2\"\n").unwrap();
    assert!(v6.wide_zoom);
    assert_eq!(v6.ui_scale, crate::ui::UiScale::Auto);
    let mut v7 = v6.clone();
    v7.wide_zoom = false;
    v7.ui_scale = crate::ui::UiScale::X1_5;
    let back = decode_settings(&encode_settings(&v7)).unwrap();
    assert!(!back.wide_zoom);
    assert_eq!(back.ui_scale, crate::ui::UiScale::X1_5);
    assert!(decode_settings("version = 7\nui_scale = \"3\"\n").is_err());
    // [eng] a saved "auto" (the v7 default) now means the conservative size: 1x up to
    // 1440p. The new 1.25x step round-trips.
    let auto = decode_settings("version = 7\nui_scale = \"auto\"\n").unwrap();
    assert!(!auto.hd_characters);
    assert_eq!(auto.ui_scale, crate::ui::UiScale::Auto);
    assert_eq!(auto.ui_scale.factor((2560, 1440)), 1.0);
    assert_eq!(auto.ui_scale.factor((1920, 1080)), 1.0);
    let mut q = auto.clone();
    q.ui_scale = crate::ui::UiScale::X1_25;
    assert_eq!(decode_settings(&encode_settings(&q)).unwrap().ui_scale, crate::ui::UiScale::X1_25);

    // v7 -> v8 [eng]: accessibility options default to standard / off for older files and round-trip in v8.
    let v7_old = decode_settings(
        "version = 7\ncolor_palette = \"colorblind\"\nvoice_captions = true\nfov_toggle = true\nreduced_flashes = true\n",
    )
    .unwrap();
    assert_eq!(v7_old.color_palette, crate::ui::ColorPalette::Standard);
    assert!(!v7_old.voice_captions && !v7_old.fov_toggle && !v7_old.reduced_flashes);
    assert!(decode_settings("version = 8\ncolor_palette = \"bogus\"\n").is_err());
    let v8 = decode_settings(
        "version = 8\ncolor_palette = \"colorblind\"\nvoice_captions = true\nfov_toggle = true\nreduced_flashes = true\n",
    )
    .unwrap();
    assert_eq!(v8.color_palette, crate::ui::ColorPalette::ColorBlind);
    assert!(v8.voice_captions && v8.fov_toggle && v8.reduced_flashes);

    // v9 -> v10 [eng]: the gamepad is on at the normal cursor speed in older files (even one
    // that somehow carries the keys); its two keys round-trip, the speed clamped.
    let v9 = decode_settings("version = 9\nhd_characters = true\ngamepad = false\ngamepad_cursor_speed = 2.0\n").unwrap();
    assert!(v9.hd_characters && v9.gamepad && v9.gamepad_cursor_speed == 1.0);
    assert!(v9.remade_art, "on in files older than v11");
    let mut v10 = v9.clone();
    v10.gamepad = false;
    v10.gamepad_cursor_speed = 1.5;
    let text = encode_settings(&v10);
    assert!(text.contains("gamepad = false") && text.contains("gamepad_cursor_speed = 1.50"));
    let back = decode_settings(&text).unwrap();
    assert!(!back.gamepad && (back.gamepad_cursor_speed - 1.5).abs() < 1e-4);
    let wild = decode_settings("version = 10\ngamepad_cursor_speed = 40\n").unwrap();
    assert_eq!(wild.gamepad_cursor_speed, crate::input::gamepad::MAX_CURSOR_SPEED);
    assert!(decode_settings("version = 10\ngamepad = maybe\n").is_err());
    let defaults = MenuSettings::default();
    assert!(defaults.gamepad && defaults.gamepad_cursor_speed == 1.0);

    assert!(decode_settings("version = 999\n").is_err());
    // Version-1 "default1" (the old default) migrates to WASD; an explicit v2 choice is kept.
    assert_eq!(decode_settings("version = 1\nkey_set = \"default1\"\n").unwrap().key_set, KeySet::Wasd);
    assert_eq!(decode_settings("version = 2\nkey_set = \"default1\"\n").unwrap().key_set, KeySet::Default1);

    // Partial `[custom_keys]`: base preset kept, Escape ignored, a duplicated key leaves its previous slot.
    use crate::input::{BindAction, InputBindings};
    let base = InputBindings::preset_diks(KeySet::UserDefined);
    let crouch = BindAction::CrouchDown.slot();
    let select_all = BindAction::SelectAll.slot();
    let text = format!(
        "version = 4\nkey_set = \"user_defined\"\n[custom_keys]\n{} = \"0x01\"\n{} = \"0x2f\"\n{} = \"0x2f\"\n",
        BindAction::GetUp.config_key(),
        BindAction::CrouchDown.config_key(),
        BindAction::SelectAll.config_key(),
    );
    let partial = decode_settings(&text).unwrap();
    assert_eq!(partial.custom_keys[BindAction::GetUp.slot()], base[BindAction::GetUp.slot()], "reserved key ignored");
    assert_eq!(partial.custom_keys[select_all], 0x2f);
    assert_eq!(partial.custom_keys[crouch], 0, "duplicate holder cleared");
    for (i, &k) in partial.custom_keys.iter().enumerate() {
        if ![crouch, select_all, BindAction::GetUp.slot()].contains(&i) && base[i] != 0x2f {
            assert_eq!(k, base[i], "omitted slot {i} kept its default");
        }
    }
    let mut seen = std::collections::HashSet::new();
    assert!(partial.custom_keys.iter().filter(|&&k| k != 0).all(|k| seen.insert(*k)), "no duplicate keys");
}

#[test]
fn player_profiles_crud_migration_and_progress() {
    let dir = TempDir::new("profiles");
    let data_dir = dir.0.join("data");
    let cfg_dir = dir.0.join("config");
    std::fs::create_dir_all(data_dir.join("saves")).unwrap();
    std::fs::create_dir_all(&cfg_dir).unwrap();
    std::fs::write(cfg_dir.join("settings.toml"), "version = 3\nfx_volume = 0.33\n").unwrap();
    std::fs::write(data_dir.join("campaign.toml"), "version = 4\nmoney = 500\n").unwrap();
    std::fs::write(data_dir.join("saves").join("slot_01.rhsav"), b"dummy").unwrap();

    let idx = data_dir.join("profiles.toml");
    let root = data_dir.join("profiles");

    // First init creates Profile_000 ("Anonymous") and migrates legacy files into it.
    let mut store = ProfileStore::load_or_create_in(&idx, &root, Some(&data_dir), Some(&cfg_dir)).unwrap();
    assert_eq!(store.profiles.len(), 1);
    assert_eq!(store.active_id, 0);
    assert_eq!(store.profiles[0].name, DEFAULT_PROFILE_NAME);
    assert_eq!(store.profiles[0].folder_name(), "Profile_000");
    assert!(root.join("Profile_000").join("settings.toml").exists());
    assert!(root.join("Profile_000").join("campaign.toml").exists());
    assert!(root.join("Profile_000").join("saves").join("slot_01.rhsav").exists());

    // Create a second profile with Hard difficulty -> Profile_001.
    let p1_id = store.create_in(&root, "  Robin of Locksley  ", 2).unwrap().id;
    assert_eq!(p1_id, 1);
    assert_eq!(store.active_id, 1);
    assert_eq!(store.by_id(1).unwrap().name, "Robin of Locksley");
    assert_eq!(store.by_id(1).unwrap().difficulty, 2);
    assert!(root.join("Profile_001").join("settings.toml").exists());
    let p1_settings = load_settings_from(&root.join("Profile_001").join("settings.toml")).unwrap();
    assert_eq!(p1_settings.difficulty, Difficulty::Hard);

    assert!(store.rename(1, "Lady Marian"));
    assert!(!store.by_id(1).unwrap().outro_unlocked());
    store.active_mut().unwrap().progress_pct = 100;
    assert!(store.by_id(1).unwrap().outro_unlocked());
    store.save_to(&idx).unwrap();

    let reloaded = ProfileStore::load_or_create_in(&idx, &root, Some(&data_dir), Some(&cfg_dir)).unwrap();
    assert_eq!(reloaded, store);

    assert!(store.delete_in(&root, 1).unwrap());
    assert!(!root.join("Profile_001").exists());
    assert_eq!(store.active_id, 0);
    assert!(!store.delete_in(&root, 0).unwrap());
    assert_eq!(store.profiles.len(), 1);

    // Campaign progress formula (`FUN_00456db0`): HI -> 100%, DD -> 95%.
    if let Some(gd) = test_game_data() {
        let mut c = Campaign::load(&gd, 1).unwrap();
        assert_eq!(campaign_progress_pct(&c), 0);
        c.done.insert("HA".to_string());
        let p_ha = campaign_progress_pct(&c);
        assert!(p_ha > 0 && p_ha < 95, "HA progress={p_ha}");
        c.done.insert("DD".to_string());
        assert_eq!(campaign_progress_pct(&c), 95);
        c.done.insert("HI".to_string());
        assert_eq!(campaign_progress_pct(&c), 100);
    }
}

#[test]
fn profile_store_recovery_never_loses_data() {
    let dir = TempDir::new("profiles_recovery");
    let data_dir = dir.0.join("data");
    let idx = data_dir.join("profiles.toml");
    let root = data_dir.join("profiles");

    // Two profiles on disk; Bob (Profile_001) has progress.
    let mut store = ProfileStore::load_or_create_in(&idx, &root, None, None).unwrap();
    store.rename(0, "Alice");
    store.create_in(&root, "Bob", 1).unwrap();
    std::fs::write(root.join("Profile_001").join("campaign.toml"), "version = 4\nmoney = 900\n").unwrap();
    std::fs::create_dir_all(root.join("Profile_001").join("saves")).unwrap();
    std::fs::write(root.join("Profile_001").join("saves").join("slot_01.rhsav"), b"bob").unwrap();
    store.save_to(&idx).unwrap();

    let corrupt = "version = 1\nthis is not valid\n";
    std::fs::write(&idx, corrupt).unwrap();
    let mut recovered = ProfileStore::load_or_create_in(&idx, &root, None, None).unwrap();
    assert_eq!(std::fs::read_to_string(data_dir.join("profiles.toml.bak")).unwrap(), corrupt);
    let ids: Vec<u32> = recovered.profiles.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![0, 1]);
    assert_eq!(recovered.next_id, 2);

    let future = "version = 99\nnext_id = 5\n";
    std::fs::write(&idx, future).unwrap();
    let _ = ProfileStore::load_or_create_in(&idx, &root, None, None).unwrap();
    assert_eq!(std::fs::read_to_string(data_dir.join("profiles.toml.bak.1")).unwrap(), future);

    // Creating a profile never reuses Bob's folder, even with a stale next_id.
    recovered.next_id = 1;
    let charlie = recovered.create_in(&root, "Charlie", 1).unwrap().id;
    assert_eq!(charlie, 2);
    assert_eq!(std::fs::read(root.join("Profile_001").join("saves").join("slot_01.rhsav")).unwrap(), b"bob");
    assert!(root.join("Profile_001").join("campaign.toml").exists());
    assert!(recovered.delete_in(&root, charlie).unwrap());
    assert!(root.join("Profile_001").join("saves").join("slot_01.rhsav").exists());

    // An orphan folder above next_id in a valid index pushes next_id past it.
    std::fs::create_dir_all(root.join("Profile_007")).unwrap();
    recovered.save_to(&idx).unwrap();
    let reloaded = ProfileStore::load_or_create_in(&idx, &root, None, None).unwrap();
    assert_eq!(reloaded.next_id, 8);

    let mut named = reloaded.clone();
    named.rename(0, "Robin #1");
    let decoded = decode_profiles(&encode_profiles(&named)).unwrap();
    assert_eq!(decoded.by_id(0).unwrap().name, "Robin #1");
}

#[test]
fn legacy_profile_migration_is_per_file_and_retried() {
    let dir = TempDir::new("profiles_migration");
    let data_dir = dir.0.join("data");
    let legacy = dir.0.join("legacy");
    std::fs::create_dir_all(legacy.join("saves")).unwrap();
    std::fs::write(legacy.join("saves").join("slot_01.rhsav"), b"one").unwrap();
    std::fs::write(legacy.join("saves").join("slot_02.rhsav"), b"two").unwrap();
    let idx = data_dir.join("profiles.toml");
    let root = data_dir.join("profiles");

    // A partly migrated profile still receives the missing files; existing ones are kept.
    let p0_saves = root.join("Profile_000").join("saves");
    std::fs::create_dir_all(&p0_saves).unwrap();
    std::fs::write(p0_saves.join("slot_01.rhsav"), b"kept").unwrap();
    // A non-file legacy `campaign.toml` is ignored rather than failing the migration.
    std::fs::create_dir_all(legacy.join("campaign.toml")).unwrap();
    std::fs::write(legacy.join("campaign.toml").join("x"), b"").unwrap();
    let store = ProfileStore::load_or_create_in(&idx, &root, Some(&legacy), None).unwrap();
    assert_eq!(store.profiles.len(), 1);
    assert_eq!(std::fs::read(p0_saves.join("slot_01.rhsav")).unwrap(), b"kept");
    assert_eq!(std::fs::read(p0_saves.join("slot_02.rhsav")).unwrap(), b"two");
    assert!(idx.exists());

    // A failing copy aborts before profiles.toml is written so the migration is retried.
    let dir2 = TempDir::new("profiles_migration_fail");
    let idx2 = dir2.0.join("profiles.toml");
    let root2 = dir2.0.join("profiles");
    let legacy2 = dir2.0.join("legacy");
    std::fs::create_dir_all(legacy2.join("saves")).unwrap();
    std::fs::write(legacy2.join("saves").join("slot_01.rhsav"), b"one").unwrap();
    // Destination `saves` is a file -> creating the saves dir fails.
    std::fs::create_dir_all(root2.join("Profile_000")).unwrap();
    std::fs::write(root2.join("Profile_000").join("saves"), b"blocker").unwrap();
    assert!(ProfileStore::load_or_create_in(&idx2, &root2, Some(&legacy2), None).is_err());
    assert!(!idx2.exists(), "profiles.toml must not be written after a failed migration");
    std::fs::remove_file(root2.join("Profile_000").join("saves")).unwrap();
    ProfileStore::load_or_create_in(&idx2, &root2, Some(&legacy2), None).unwrap();
    assert_eq!(std::fs::read(root2.join("Profile_000").join("saves").join("slot_01.rhsav")).unwrap(), b"one");
}

#[test]
fn unsupported_versions_are_refused_before_reading_fields() {
    for (version, reason) in [(MIN_SAVE_VERSION - 1, "too old"), (SAVE_VERSION + 1, "too new")] {
        let mut bytes = SAVE_MAGIC.to_vec();
        bytes.extend_from_slice(&version.to_le_bytes());
        let msg = decode_save_header(&bytes).unwrap_err().to_string();
        assert!(msg.contains(&format!("v{version} is {reason}")), "{msg}");
        assert_eq!(decode_mission_save(&bytes).err().unwrap().to_string(), msg);
    }
}

#[test]
fn missing_fields_default_only_in_older_layouts() {
    use codec::BinReader;
    let bytes = [1];
    let mut old = BinReader::for_version(&bytes, 33);
    assert_eq!(old.since(34, BinReader::u32).unwrap().unwrap_or(7), 7);
    assert!(old.bool().unwrap());
    let mut current = BinReader::for_version(&bytes, 34);
    assert!(current.since(34, BinReader::u32).is_err());
}

#[test]
fn campaign_round_trip() {
    let gd = game_data!();
    let dir = TempDir::new("campaign");
    let path = dir.0.join("campaign.toml");

    let mut orig = Campaign::load(&gd, 4242).unwrap();
    assert!(!orig.has_progress());
    let first = orig.next().unwrap().id.clone();
    assert!(orig.complete_file("H01_Lin_VL"));
    orig.fail_file("S01_Not_VL");
    assert!(orig.complete_file("S01_Not_VL"));
    assert!(orig.complete_file("EmbTut_FoC_EC"));
    assert!(orig.has_progress());
    assert_eq!(orig.renown, 3);
    assert_eq!(orig.failed.get("SA").copied(), Some(1));
    assert!(orig.done.contains(&first));
    // HQ state (version 2).
    orig.band.push(crate::campaign::Member::new(4));
    orig.band[1].state = crate::campaign::MemberState::Wounded;
    orig.band[1].health = 50;
    orig.band[1].exp = [30, 70];
    orig.lost.push(crate::campaign::Member::new(8));
    orig.name_members();
    orig.team = vec![0, 1];
    orig.chosen = Some("SB".into());
    orig.current = Some("HQ".into());
    orig.previous = Some("EZ".into());
    orig.level = Some(3);
    orig.money = 120;
    orig.prepare = true;
    orig.flag_1c0 = true;
    orig.values.insert(10, 2);
    orig.values.insert(0, -1);
    orig.history = vec!["HA".into(), "SA".into(), "EZ".into()];
    orig.current_over = true;
    // Strategic state (version 3).
    orig.defeated.insert("DB".into());
    orig.blazons = 2;
    orig.strategic = Some("DA".into());
    orig.tactical = vec![orig.missions.iter().position(|m| m.id == "TA").unwrap()];
    orig.price.insert("DA".into(), 2500);
    orig.defence_result = Some(("DB".into(), false));
    orig.difficulty = 2;

    save_campaign_to(&path, &orig).unwrap();
    let prog = load_campaign_from(&path).unwrap();

    let mut restored = Campaign::load(&gd, 9999).unwrap();
    prog.apply_to(&mut restored);

    assert_eq!(restored.done, orig.done);
    assert_eq!(restored.expired, orig.expired);
    assert_eq!(restored.age, orig.age);
    assert_eq!(restored.failed, orig.failed);
    assert_eq!(restored.renown, orig.renown);
    assert_eq!(restored.offer, orig.offer);
    assert_eq!(restored.band, orig.band);
    assert_eq!(restored.lost, orig.lost);
    assert_eq!(restored.team, orig.team);
    assert_eq!((&restored.chosen, &restored.current, &restored.previous), (&orig.chosen, &orig.current, &orig.previous));
    assert_eq!((restored.level, restored.money, restored.prepare, restored.flag_1c0), (Some(3), 120, true, true));
    assert_eq!(restored.values, orig.values);
    assert_eq!((&restored.history, restored.current_over), (&orig.history, true));
    assert_eq!(restored.rng_state(), orig.rng_state());
    assert_eq!((&restored.defeated, restored.blazons, &restored.strategic), (&orig.defeated, 2, &orig.strategic));
    assert_eq!((&restored.tactical, &restored.price, &restored.defence_result), (&orig.tactical, &orig.price, &orig.defence_result));
    assert_eq!(restored.difficulty, 2);
    assert_eq!(restored.next().map(|m| &m.id), orig.next().map(|m| &m.id));

    for _ in 0..8 {
        let a = orig.next().map(|m| m.id.clone());
        let b = restored.next().map(|m| m.id.clone());
        assert_eq!(a, b);
        let Some(id) = a else { break };
        orig.complete(&id);
        restored.complete(&id);
    }
    assert_eq!(orig.done, restored.done);
    assert_eq!(orig.age, restored.age);
    assert_eq!(orig.rng_state(), restored.rng_state());
}

#[test]
fn campaign_v1_file_migrates() {
    let gd = game_data!();
    // A version 1 file (round 7): no HQ state.
    let v1 = "version = 1\nrenown = 2\nrng = 77\nrandom_appearance = true\n\
              done = [\"HA\", \"SA\", \"SB\", \"EZ\"]\nexpired = []\noffer = [\"SC\"]\n\n[age]\n\"SC\" = 1\n\n[failed]\n";
    let prog = decode_campaign(v1).unwrap();
    assert_eq!(prog.version, 1);
    let mut c = Campaign::load(&gd, 1).unwrap();
    prog.apply_to(&mut c);
    assert_eq!(c.renown, 2);
    // Robin + the heroes rescued in SA (Stuteley) and SB (Will Scarlet).
    let band: Vec<u32> = c.band.iter().map(|m| m.profile).collect();
    assert_eq!(band, vec![0, 4, 5]);
    assert!(c.team.is_empty() && c.chosen.is_none() && c.values.is_empty());
    let text = encode_campaign(&CampaignProgress::from_campaign(&c));
    assert!(text.contains(&format!("version = {CAMPAIGN_VERSION}")));
    let again = decode_campaign(&text).unwrap();
    assert_eq!(again.version, CAMPAIGN_VERSION);
    let mut d = Campaign::load(&gd, 5).unwrap();
    again.apply_to(&mut d);
    assert_eq!(d.band, c.band);
    assert!(decode_campaign(&format!("version = {}\n", CAMPAIGN_VERSION + 1)).is_err());
}

#[test]
fn mission_save_carries_its_campaign() {
    use crate::save::campaign::{MissionCampaign, load_mission_campaign, mission_campaign_path, save_mission_campaign};
    let gd = game_data!();
    let dir = TempDir::new("mission-campaign");
    let slot = dir.0.join("slot1.rhsav");
    let mut c = Campaign::load(&gd, 3).unwrap();
    let start = CampaignProgress::from_campaign(&c);
    c.complete("HA");
    c.money = 777;
    c.blazons = 1;
    let m = MissionCampaign { mission: "S01_Not_VL".into(), start: Some(start.clone()), live: CampaignProgress::from_campaign(&c) };
    save_mission_campaign(&slot, &m).unwrap();
    assert_eq!(mission_campaign_path(&slot), dir.0.join("slot1.rhsav.campaign.toml"));
    let back = load_mission_campaign(&slot).unwrap().unwrap();
    assert_eq!(back, m);
    assert_eq!(back.start.as_ref(), Some(&start));
    assert!(load_mission_campaign(&dir.0.join("none.rhsav")).unwrap().is_none());
}

fn step_sim(scene: &mut Scene, rt: &mut Option<ScriptRuntime>, tick: u64) {
    scene.step(tick);
    if let Some(script) = rt.as_mut() {
        while script.tick <= tick {
            script.tick(scene);
        }
    }
}

fn run(scene: &mut Scene, rt: &mut Option<ScriptRuntime>, ticks: std::ops::RangeInclusive<u64>) {
    for t in ticks {
        step_sim(scene, rt, t);
    }
}

/// The mission's script after its start, popups closing after `popup` ticks.
fn started(gd: &GameData, scene: &Scene, popup: u64) -> Option<ScriptRuntime> {
    let mut rt = ScriptRuntime::load(gd, scene).unwrap();
    if let Some(rt) = rt.as_mut() {
        rt.popup_auto_close = Some(popup);
        rt.start(scene);
    }
    rt
}

fn header(scene: &Scene, sim_tick: u64) -> SaveHeader {
    SaveHeader {
        version: SAVE_VERSION,
        mission_name: scene.mission_name.clone(),
        mission_title: scene.mission_name.clone(),
        timestamp_secs: 1_700_000_000,
        sim_tick,
        in_campaign: false,
        difficulty: Difficulty::Medium,
    }
}

fn session(sim_tick: u64) -> SessionState {
    let time_bits = (sim_tick as f64 * crate::scene::TICK_SECONDS).to_bits();
    SessionState { time_bits, sim_tick, ..Default::default() }
}

fn reload(gd: &GameData, bytes: &[u8]) -> (Scene, Option<ScriptRuntime>, SessionState) {
    let save = decode_mission_save(bytes).unwrap();
    let mut scene = Scene::load_with_team(gd, &save.header.mission_name, save.team_for_load()).unwrap();
    let mut rt = ScriptRuntime::load(gd, &scene).unwrap();
    let st = save.restore(&mut scene, rt.as_mut()).unwrap();
    (scene, rt, st)
}

fn canonical_bytes(scene: &Scene, rt: Option<&ScriptRuntime>, sim_tick: u64) -> Vec<u8> {
    let hdr = SaveHeader { in_campaign: true, timestamp_secs: 0, ..header(scene, sim_tick) };
    let st = SessionState {
        cam_x: 120.5,
        cam_y: 80.25,
        cam_zoom: 1.5,
        selected_heroes: scene.heroes().into_iter().take(1).collect(),
        armed: Some(Order::Punch),
        script_focus: Some((200.0, 300.0)),
        show_objectives: false,
        show_enemy_fov: true,
        music_track: Some("Sherwood".to_string()),
        music_pos_secs: 12.5,
        ..session(sim_tick)
    };
    encode_mission_save(&hdr, &st, scene, rt).unwrap()
}

#[test]
fn v33_without_header_checksum_restores_and_upgrades() {
    let gd = game_data!();
    let mission = "H01_Lin_VL";
    let scene = Scene::load(&gd, mission).unwrap();
    let current = canonical_bytes(&scene, None, 42);
    let crc_offset = SAVE_MAGIC.len() + 2 + 2 * (4 + mission.len()) + 8 + 8 + 1 + 1;
    let now = decode_mission_save(&current).unwrap();
    let session_now = now.restore(&mut Scene::load(&gd, mission).unwrap(), None).unwrap();
    // v33 has no header checksum and none of the v35 fields.
    let old = mission::encode_old_save(33, &now.header, &session_now, &scene, None).unwrap();
    assert_eq!(old[6..8], 33u16.to_le_bytes());
    let decoded = decode_mission_save(&old).unwrap();
    assert_eq!(decoded.header.version, 33);
    let mut restored = Scene::load(&gd, mission).unwrap();
    let session = decoded.restore(&mut restored, None).unwrap();
    let upgraded = encode_mission_save(&decoded.header, &session, &restored, None).unwrap();
    assert_eq!(upgraded, current);

    let mut damaged = current.clone();
    damaged[crc_offset - 2] ^= 1; // valid campaign flag, wrong checksum
    assert!(decode_save_header(&damaged).is_err());
    assert!(decode_mission_save(&damaged).is_err());
    for end in [0, crc_offset + 1, current.len() / 2, current.len() - 1] {
        assert!(decode_mission_save(&current[..end]).is_err());
    }
    let mut trailing = current.clone();
    trailing.push(0);
    assert!(decode_mission_save(&trailing).is_err());
    let mut truncated = current;
    truncated.pop();
    let length_offset = crc_offset + 12;
    let shorter = (truncated.len() - length_offset - 4) as u32;
    truncated[length_offset..length_offset + 4].copy_from_slice(&shorter.to_le_bytes());
    assert!(decode_mission_save(&truncated).is_err());
}

fn verify_mission_determinism(mission: &str, n_ticks: u64, m_ticks: u64) {
    let gd = game_data!();
    let dir = TempDir::new(&format!("mission_{mission}"));
    let save_path = dir.0.join("slot_01.rhsav");

    let mut scene_a = Scene::load(&gd, mission).unwrap();
    let mut rt_a = started(&gd, &scene_a, 10);

    // Exercise player input: move hero 0, toggle crouch, collect scroll or toggle patch if present.
    let heroes = scene_a.heroes();
    if let Some(&h0) = heroes.first() {
        let p = scene_a.sprites[h0].pos;
        let _ = scene_a.order_move(&[h0], (p.0 as f32 + 48.0, p.1 as f32 + 24.0), false);
        let _ = scene_a.order_crouch(h0, true);
    }
    if !scene_a.world.patches.patches.is_empty() {
        let cur = scene_a.is_patch_active(0);
        scene_a.set_patch_active(0, !cur, 0);
    }

    run(&mut scene_a, &mut rt_a, 0..=n_ticks);

    let hdr_n = SaveHeader { in_campaign: true, difficulty: Difficulty::Hard, ..header(&scene_a, n_ticks) };
    let st_n = SessionState {
        cam_x: 250.0,
        cam_y: 175.0,
        cam_zoom: 1.25,
        selected_heroes: heroes.iter().copied().take(2).collect(),
        armed: Some(Order::Shoot),
        show_minimap: false,
        show_enemy_fov: true,
        music_track: Some("Lincoln_D".to_string()),
        music_pos_secs: 4.25,
        ..session(n_ticks)
    };
    save_snapshot(&save_path, &hdr_n, &st_n, &scene_a, rt_a.as_ref(), &[], None).unwrap();

    let raw_bytes = std::fs::read(&save_path).unwrap();
    let parsed_hdr = decode_save_header(&raw_bytes).unwrap();
    assert_eq!(parsed_hdr, hdr_n);
    let mut corrupt = raw_bytes.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xff;
    assert!(decode_mission_save(&corrupt).is_err());

    let decoded = load_mission_from(&save_path).unwrap();
    let mut scene_b = Scene::load(&gd, mission).unwrap();
    let mut rt_b = ScriptRuntime::load(&gd, &scene_b).unwrap();
    let restored_st = decoded.restore(&mut scene_b, rt_b.as_mut()).unwrap();
    assert_eq!(restored_st, st_n);

    // Advance both A and B by M more ticks.
    let more = (n_ticks + 1)..=(n_ticks + m_ticks);
    run(&mut scene_a, &mut rt_a, more.clone());
    run(&mut scene_b, &mut rt_b, more);

    let bytes_a = canonical_bytes(&scene_a, rt_a.as_ref(), n_ticks + m_ticks);
    let bytes_b = canonical_bytes(&scene_b, rt_b.as_ref(), n_ticks + m_ticks);
    assert_eq!(
        bytes_a, bytes_b,
        "{mission}: state diverged after {n_ticks}+{m_ticks} ticks"
    );
}

#[test]
fn mission_save_determinism_three_missions() {
    // H01, Emb01 (carts, scrolls, 5 heroes), H03 (doors), H09 (many guards).
    for (mission, n, m) in [
        ("H01_Lin_VL", 40, 60),
        ("Emb01_FoA_EC", 35, 55),
        ("H03_Der_MK", 50, 75),
        ("H09_Not_VL", 30, 50),
        // Five patrols in formation (`ai::patrol`).
        ("S02_Lei_MP", 200, 100),
    ] {
        verify_mission_determinism(mission, n, m);
    }
}

#[test]
fn custom_team_mission_save_round_trip() {
    let gd = game_data!();
    let dir = TempDir::new("custom_team_mission");
    let save_path = dir.0.join("slot_custom.rhsav");
    let mission = "Emb01_FoA_EC";
    let team: Vec<String> = ["RobinHood", "Friar Tuck", "Stuteley"]
        .into_iter()
        .map(String::from)
        .collect();

    let default_scene = Scene::load(&gd, mission).unwrap();
    let mut scene_a = Scene::load_with_team(&gd, mission, Some(&team)).unwrap();
    // Tuck's item pools add sprites, so loading without the saved team fails.
    assert_ne!(
        default_scene.sprites.len(),
        scene_a.sprites.len(),
        "expected custom team to change sprite count on {mission}"
    );
    let mut rt_a = started(&gd, &scene_a, 10);
    run(&mut scene_a, &mut rt_a, 0..=25);

    let hdr = SaveHeader { in_campaign: true, ..header(&scene_a, 25) };
    let st = SessionState { selected_heroes: scene_a.heroes().into_iter().take(2).collect(), ..session(25) };
    save_snapshot(&save_path, &hdr, &st, &scene_a, rt_a.as_ref(), &team, None).unwrap();

    let decoded = load_mission_from(&save_path).unwrap();
    assert_eq!(decoded.team, team);
    assert_eq!(decoded.team_for_load(), Some(team.as_slice()));
    let (mut scene_b, mut rt_b, restored_st) = reload(&gd, &std::fs::read(&save_path).unwrap());
    assert_eq!(scene_b.sprites.len(), scene_a.sprites.len());
    assert_eq!(restored_st, st);

    run(&mut scene_a, &mut rt_a, 26..=50);
    run(&mut scene_b, &mut rt_b, 26..=50);
    let bytes_a = encode_mission_save_with_team(&hdr, &st, &scene_a, rt_a.as_ref(), &team).unwrap();
    let bytes_b = encode_mission_save_with_team(&hdr, &st, &scene_b, rt_b.as_ref(), &team).unwrap();
    assert_eq!(bytes_a, bytes_b, "custom-team restored mission diverged");
}

/// Stand hero `h` `dx` px east of sprite `npc` on the NPC's walk area (test setup helper).
fn place_hero_near(scene: &mut Scene, h: usize, npc: usize, dx: f32) {
    let (np, area, layer) = {
        let m = scene.sprites[npc].motion.as_deref().unwrap();
        (m.pos, m.area, m.layer)
    };
    let sp = &mut scene.sprites[h];
    let a = sp.object().anchor;
    let m = sp.motion.as_deref_mut().unwrap();
    (m.pos, m.area, m.layer) = ((np.0 + dx, np.1), area, layer);
    m.path.clear();
    m.next = 0;
    sp.pos = m.feet();
    sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
}

/// v11 keeps beggar payments and revealed scroll statuses.
#[test]
fn beggar_payment_round_trip() {
    let gd = game_data!();
    let mission = "H12_Not_MP";
    let dir = TempDir::new("beggar_payment");
    let save_path = dir.0.join("slot_beggar.rhsav");
    let mut scene_a = Scene::load(&gd, mission).unwrap();
    let mut rt_a = started(&gd, &scene_a, 5);
    let bi = scene_a.world.beggars.beggars.iter().position(|b| !b.info[0].is_empty()).expect("H12 beggar with info");
    let b = scene_a.world.beggars.beggars[bi].clone();
    let list0: Vec<usize> = b.info[0].iter().map(|&s| s as usize).collect();
    let h = scene_a
        .heroes()
        .into_iter()
        .find(|h| scene_a.actions.heroes.get(h).and_then(|x| x.stats.as_ref()).is_some_and(|st| st.named))
        .expect("a named hero");
    place_hero_near(&mut scene_a, h, b.sprite, 80.0);
    scene_a.actions.purse = 120;
    scene_a.order_give_money(h, b.sprite).expect("give money order");
    let mut t = 0;
    let mut paid = false;
    while t < 1000 && !paid {
        t += 1;
        step_sim(&mut scene_a, &mut rt_a, t);
        paid = !scene_a.world.beggars.drain_events().is_empty();
    }
    assert!(paid, "the hero never paid the beggar");
    // Let the script mirror the revealed statuses.
    run(&mut scene_a, &mut rt_a, t + 1..=t + 3);
    t += 3;
    assert_eq!(scene_a.world.beggars.paid_counts()[bi], 1);

    let (hdr, st) = (header(&scene_a, t), SessionState { sim_tick: t, ..Default::default() });
    save_snapshot(&save_path, &hdr, &st, &scene_a, rt_a.as_ref(), &[], None).unwrap();

    let decoded = load_mission_from(&save_path).unwrap();
    assert_eq!(decoded.header.version, SAVE_VERSION);
    let mut scene_b = Scene::load(&gd, mission).unwrap();
    let mut rt_b = ScriptRuntime::load(&gd, &scene_b).unwrap();
    assert_eq!(scene_b.world.beggars.paid_counts()[bi], 0);
    decoded.restore(&mut scene_b, rt_b.as_mut()).unwrap();
    assert_eq!(scene_b.world.beggars.paid_counts(), scene_a.world.beggars.paid_counts());
    for &s in &list0 {
        assert_eq!(scene_b.world.scrolls.scrolls[s].status, 1, "scroll {s}");
        if let Some(rt) = rt_b.as_ref() {
            let e = rt.host.world.slot_entity(crate::script::world::EntityKind::Scroll, s).unwrap();
            assert_eq!(rt.host.world.entities[e].scroll_status, 1, "script mirror of scroll {s}");
        }
    }
    run(&mut scene_a, &mut rt_a, t + 1..=t + 20);
    run(&mut scene_b, &mut rt_b, t + 1..=t + 20);
    let bytes_a = canonical_bytes(&scene_a, rt_a.as_ref(), t + 20);
    let bytes_b = canonical_bytes(&scene_b, rt_b.as_ref(), t + 20);
    assert_eq!(bytes_a, bytes_b, "beggar save diverged");
}

/// The minimap reveal queue (`0x549650`) survives a save mid-reveal.
#[test]
fn minimap_reveal_queue_round_trip() {
    let gd = game_data!();
    let mission = "H12_Not_MP";
    let scene_a = Scene::load(&gd, mission).unwrap();
    let rt_a = ScriptRuntime::load(&gd, &scene_a).unwrap();
    let sys = crate::text::TextSystem::load(&gd).unwrap();
    let mut hud_a = crate::ui::Hud::new(&gd, &sys, &scene_a).unwrap();

    // Start with minimap hidden so reveal_scrolls pops it open (`popped = true`).
    hud_a.show_minimap = false;
    assert!(scene_a.world.scrolls.scrolls.len() >= 2);
    hud_a.reveal_scrolls(&scene_a, &[0, 1]);
    assert!(hud_a.show_minimap);
    assert!(hud_a.reveal.popped);
    assert_eq!(hud_a.reveal.entries.len(), 2);

    // Advance partway so entry 0 is shown and entry 1 is still pending with a live timer.
    for _ in 0..30 {
        hud_a.tick_reveal();
    }
    assert!(hud_a.reveal.entries[0].shown);
    assert!(!hud_a.reveal.entries[1].shown);
    assert!(hud_a.reveal.timer > 0);
    assert!(hud_a.reveal.popped);

    let dir = TempDir::new("minimap_reveal");
    let save_path = dir.0.join("reveal.rhsav");
    let hdr = header(&scene_a, 30);
    let st = SessionState {
        sim_tick: 30,
        show_minimap: hud_a.show_minimap,
        minimap_reveal: hud_a.reveal.clone(),
        ..Default::default()
    };
    save_snapshot(&save_path, &hdr, &st, &scene_a, rt_a.as_ref(), &[], None).unwrap();

    let decoded = load_mission_from(&save_path).unwrap();
    assert_eq!(decoded.header.version, SAVE_VERSION);
    let (scene_b, _, restored) = reload(&gd, &std::fs::read(&save_path).unwrap());
    assert_eq!(restored.minimap_reveal, hud_a.reveal);

    let mut hud_b = crate::ui::Hud::new(&gd, &sys, &scene_b).unwrap();
    hud_b.show_minimap = restored.show_minimap;
    hud_b.restore_reveal(restored.minimap_reveal);
    assert_eq!(hud_b.reveal, hud_a.reveal);
    assert!(hud_b.show_minimap);

    let mut closed_tick = None;
    for k in 1..=200 {
        hud_a.tick_reveal();
        hud_b.tick_reveal();
        assert_eq!(hud_b.reveal, hud_a.reveal, "reveal diverged at step {k}");
        assert_eq!(hud_b.show_minimap, hud_a.show_minimap, "show_minimap diverged at step {k}");
        if !hud_a.show_minimap {
            closed_tick = Some(k);
            break;
        }
    }
    assert!(closed_tick.is_some(), "popped minimap never auto-closed after reveal finished");
    assert!(!hud_b.reveal.active());
}

/// Determinism during a patrol walk, a relayed event, a search and an arrow hit; loads v33 and v34.
#[test]
fn save_load_patrol_relay_search_shot_and_v33_v34_compat() {
    use crate::ai::{LockOwner, ScriptWatch, main_state, patrol, sub};
    let gd = game_data!();
    let mission = "S02_Lei_MP";
    let mut scene_a = Scene::load(&gd, mission).unwrap();
    scene_a.ai.perception = false;
    for t in 1..=200 {
        scene_a.step(t);
    }
    scene_a.ai.perception = true;

    // 1) Patrol 30 walking in formation (non-1.0 Mover::speed, trail, facing).
    let c = 30usize;
    let men = scene_a.ai.patrol_men(c).to_vec();
    assert_eq!(men.len(), 4);

    // 2) Script-held man in patrol 27 receives a relayed noise event (`Queued { relayed: true }`).
    let c2 = 27usize;
    let men2 = scene_a.ai.patrol_men(c2).to_vec();
    assert!(!men2.is_empty());
    let held_sprite = scene_a.ai.npcs[men2[0]].sprite;
    scene_a.ai.set_lock(held_sprite, LockOwner::Script, true);
    scene_a.ai.set_script_watch(held_sprite, Some(ScriptWatch::Queue));
    let trigger_s = scene_a.ai.npcs[men2[1]].sprite;
    let (npos, nz) = (scene_a.feet_of(trigger_s), scene_a.ai.point3(&scene_a, trigger_s)[2]);
    scene_a.actions.stimuli.noises.push(crate::actions::Noise {
        pos: npos,
        z: nz,
        radius: 20.0,
        source: usize::MAX,
        game_type: crate::actions::noise_type::FOOTSTEPS,
    });

    // 3) Lone guard hit by an arrow (`ARROW_REACTIONTIME` -> `SEEKING_ARROW` + attention rank 10).
    let shooter = *scene_a.actions.heroes.keys().min().unwrap();
    let lone = (0..scene_a.ai.npcs.len())
        .find(|&i| {
            scene_a.ai.npcs[i].role == crate::ai::Role::Guard
                && scene_a.ai.npcs[i].squad.is_empty()
                && scene_a.ai.patrol_chief(i).is_none()
                && !scene_a.sprites[scene_a.ai.npcs[i].sprite].hidden
        })
        .expect("lone guard");
    let lone_s = scene_a.ai.npcs[lone].sprite;
    let from = (scene_a.feet_of(lone_s).0 + 180.0, scene_a.feet_of(lone_s).1);
    scene_a.actions.stimuli.arrow_hits.push(crate::actions::ArrowHit {
        victim: lone_s,
        shooter,
        from,
        layer: 0,
    });

    // Step 2 ticks so relay, arrow reaction, and formation walk are all live.
    scene_a.step(201);
    scene_a.step(202);
    assert_eq!(scene_a.ai.npcs[lone].main, main_state::SEEKING);
    assert!(matches!(scene_a.ai.npcs[lone].sub, sub::ARROW_REACTIONTIME | sub::SEEKING_ARROW | sub::ARROW_JUST_WATCHING));

    // Save v35 mid-state and compare 120 more ticks (including unlocking `held_sprite` at tick 210).
    let bytes_v35 = canonical_bytes(&scene_a, None, 202);
    let dec_v35 = decode_mission_save(&bytes_v35).unwrap();
    let mut scene_b = Scene::load(&gd, mission).unwrap();
    let session = dec_v35.restore(&mut scene_b, None).unwrap();
    assert_eq!(scene_b.ai.patrols, scene_a.ai.patrols);

    // Also verify v33 and v34 compatibility loads on this exact mid-mission scene.
    for old_ver in [33u16, 34u16] {
        let old_bytes = mission::encode_old_save(old_ver, &dec_v35.header, &session, &scene_a, None).unwrap();
        assert_eq!(old_bytes[6..8], old_ver.to_le_bytes());
        let old_dec = decode_mission_save(&old_bytes).unwrap();
        assert_eq!(old_dec.header.version, old_ver);
        let mut restored = Scene::load(&gd, mission).unwrap();
        old_dec.restore(&mut restored, None).unwrap();
        assert!(!restored.ai.patrols.formed, "v{old_ver} save starts unformed");
        for t in 203..=240 {
            restored.step(t);
        }
        assert!(restored.ai.patrols.formed, "v{old_ver} save reformed patrols on next step");
        assert!(
            !restored.ai.patrol_men(c).is_empty(),
            "v{old_ver} save restored patrol {c} formation"
        );
    }

    for t in 203..=320 {
        if t == 210 {
            for sc in [&mut scene_a, &mut scene_b] {
                sc.ai.set_lock(held_sprite, LockOwner::Script, false);
                sc.ai.set_script_watch(held_sprite, None);
            }
        }
        scene_a.step(t);
        scene_b.step(t);
    }
    assert_eq!(
        canonical_bytes(&scene_a, None, 320),
        canonical_bytes(&scene_b, None, 320),
        "v35 save/load diverged across patrol formation, relayed queue, search, and arrow run"
    );
    assert!(
        men.iter().all(|&j| matches!(scene_a.ai.npcs[j].sub, patrol::ENROUTE | patrol::WAITING | patrol::RUNNING)),
        "patrol 30 broke formation"
    );
}

/// Determinism mid-chase, mid-crouched-approach, mid-shoot-walk etc.; v35 loads.
#[test]
fn save_load_round51_and_53_behaviours_and_v35_compat() {
    use crate::actions::quick::{QuickActions, QuickCommand};
    use crate::ai::{Role, main_state, sub};
    let gd = game_data!();

    // Mid-shoot-walk, crouched approach, EVENT-STOP, lost sight, bent archer, on H02_Not_EC.
    let mission = "H02_Not_EC";
    let mut scene_a = Scene::load(&gd, mission).unwrap();
    for t in 1..=25 {
        scene_a.step(t);
    }
    let heroes = scene_a.heroes();
    let robin = *heroes.iter().find(|&&h| scene_a.sprites[h].label.starts_with("RobinHood")).unwrap();
    let will = *heroes.iter().find(|&&h| scene_a.sprites[h].label.starts_with("WillScarlet")).unwrap();

    // Put Robin walking to shoot an out-of-range guard.
    let shoot_target = scene_a
        .ai
        .npcs
        .iter()
        .find_map(|n| {
            let v = n.sprite;
            (n.role == Role::Guard
                && !scene_a.sprites[v].hidden
                && scene_a.can_order(robin, Order::Shoot, v).is_ok()
                && !scene_a.target_in_bow_range(robin, v)
                && scene_a.shoot_walk_stop(robin, v).is_some())
            .then_some(v)
        })
        .expect("out-of-range shootable guard");
    scene_a.order_action(robin, Order::Shoot, shoot_target).unwrap();

    // Put Will crouched and sneaking up to strangle a nearby guard.
    let punch_target = scene_a
        .ai
        .npcs
        .iter()
        .find_map(|n| {
            let v = n.sprite;
            (n.role == Role::Guard
                && v != shoot_target
                && !scene_a.sprites[v].hidden
                && scene_a.can_order(will, Order::Strangle, v).is_ok())
            .then_some(v)
        })
        .expect("strangleable guard");
    scene_a.sprites[will].motion.as_deref_mut().unwrap().crouched = true;
    scene_a.order_action(will, Order::Strangle, punch_target).unwrap();

    // One guard in EVENT-STOP, one archer that lost sight, one bent over a parapet.
    let stop_guard = scene_a
        .ai
        .npcs
        .iter()
        .position(|n| {
            n.role == Role::Guard
                && !scene_a.sprites[n.sprite].hidden
                && n.sprite != shoot_target
                && n.sprite != punch_target
                && n.main != 0
                && n.main < main_state::ATTACKING
        })
        .expect("guard for EVENT-STOP");
    let stop_sprite = scene_a.ai.npcs[stop_guard].sprite;
    let mut ai_tmp = std::mem::take(&mut scene_a.ai);
    ai_tmp.on_event_stop(&mut scene_a, stop_sprite);
    scene_a.ai = ai_tmp;
    assert_eq!(scene_a.ai.npcs[stop_guard].sub, sub::SEEKING_GOT_STOP_EVENT);

    let archers: Vec<usize> = scene_a
        .ai
        .npcs
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            (n.role == Role::Guard
                && n.ranged
                && !scene_a.sprites[n.sprite].hidden
                && n.sprite != shoot_target
                && n.sprite != punch_target
                && i != stop_guard)
                .then_some(i)
        })
        .collect();
    assert!(archers.len() >= 2, "need 2 archers");
    let (lost_archer, bent_archer) = (archers[0], archers[1]);
    {
        let rf_seen = scene_a.feet_of(robin);
        let n = &mut scene_a.ai.npcs[lost_archer];
        (n.main, n.sub, n.target, n.last_seen, n.lost, n.until) = (
            main_state::ATTACKING,
            sub::BOW_OBSERVING,
            Some(robin),
            rf_seen,
            25,
            u64::MAX,
        );
    }
    let bent_sprite = scene_a.ai.npcs[bent_archer].sprite;
    {
        let rf_seen = scene_a.feet_of(robin);
        let n = &mut scene_a.ai.npcs[bent_archer];
        (n.main, n.sub, n.target, n.last_seen, n.lost, n.until) = (
            main_state::ATTACKING,
            sub::BOW_OBSERVING,
            Some(robin),
            rf_seen,
            10,
            u64::MAX,
        );
        if let Some(m) = scene_a.sprites[bent_sprite].motion.as_deref_mut() {
            m.path.clear();
            m.next = 0;
        }
    }
    scene_a.actions.npcs.get_mut(&bent_sprite).unwrap().bent = true;

    // Step 5 ticks so both heroes are mid-walk and timers are ticking.
    for t in 26..=30 {
        scene_a.step(t);
    }
    assert!(scene_a.crouched(will), "Will stays crouched while sneaking up");
    assert!(scene_a.actions.heroes[&robin].busy(), "Robin is mid shoot-walk");

    // Save v36 with a live V+right-click QuickActions queue and restore into scene_b.
    let mut qa = QuickActions::default();
    let rf = scene_a.feet_of(robin);
    qa.append(QuickCommand::Move { hero: robin, target: (rf.0 + 40.0, rf.1), run: true });
    qa.append(QuickCommand::Move { hero: robin, target: (rf.0 + 80.0, rf.1), run: false });
    let hdr = SaveHeader { in_campaign: true, timestamp_secs: 0, ..header(&scene_a, 30) };
    let st = SessionState {
        selected_heroes: vec![robin, will],
        show_objectives: false,
        quick_actions: qa.clone(),
        ..session(30)
    };
    scene_a.ai.fights.insert((robin, bent_sprite));
    scene_a.ai.examined.insert((stop_guard, bent_sprite));
    let bytes_v36 = encode_mission_save(&hdr, &st, &scene_a, None).unwrap();
    let dec = decode_mission_save(&bytes_v36).unwrap();
    let mut scene_b = Scene::load(&gd, mission).unwrap();
    let st_b = dec.restore(&mut scene_b, None).unwrap();
    assert_eq!(st_b.quick_actions, qa, "V-queue playback must round-trip exactly");
    assert_eq!(scene_b.ai.fights, scene_a.ai.fights, "sword opponents must survive save/load");
    assert_eq!(scene_b.ai.examined, scene_a.ai.examined);
    assert!(scene_b.npc_bent(bent_sprite), "parapet bent flag must survive save/load");
    assert_eq!(scene_b.ai.npcs[stop_guard].sub, sub::SEEKING_GOT_STOP_EVENT);
    assert_eq!(scene_b.ai.npcs[lost_archer].lost, scene_a.ai.npcs[lost_archer].lost);

    // v35 -> v36 compatibility load: loads cleanly with defaults (aimed_tick = 0, bent = false).
    let bytes_v35 = mission::encode_old_save(35, &hdr, &st, &scene_a, None).unwrap();
    let dec_v35 = decode_mission_save(&bytes_v35).unwrap();
    assert_eq!(dec_v35.header.version, 35);
    let mut scene_v35 = Scene::load(&gd, mission).unwrap();
    dec_v35.restore(&mut scene_v35, None).unwrap();
    assert!(!scene_v35.npc_bent(bent_sprite), "v35 save defaults bent to false");
    assert!(scene_v35.ai.fights.is_empty() && scene_v35.ai.examined.is_empty());
    for t in 31..=50 {
        scene_v35.step(t);
    }

    // Continue A and B identically for 100 ticks: states must stay bit-for-bit identical.
    for t in 31..=130 {
        scene_a.step(t);
        scene_b.step(t);
    }
    assert_eq!(
        canonical_bytes(&scene_a, None, 130),
        canonical_bytes(&scene_b, None, 130),
        "v36 save/load diverged across shoot_walk, crouched approach, EVENT-STOP, archer_lost_sight, and bent archer"
    );

    // A valid checksum does not guarantee valid sprite indices.
    let missing = scene_a.sprites.len();
    for bad_pair in [true, false] {
        let invalid = &mut scene_v35;
        if bad_pair {
            invalid.ai.fights.insert((robin, missing));
        } else {
            invalid.ai.fights.clear();
            invalid.ai.npcs[stop_guard].sprite = missing;
        }
        let bytes = encode_mission_save(&hdr, &st, invalid, None).unwrap();
        assert!(decode_mission_save(&bytes).unwrap().restore(&mut scene_b, None).is_err());
    }

    // 2. Blipped shadow guard restored with ScriptRuntime before tick 1: stays blipped & deterministic.
    let mut sc_a = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let mut rt_a = ScriptRuntime::load(&gd, &sc_a).unwrap().unwrap();
    rt_a.start(&sc_a);
    for t in 1..=15 {
        crate::script::runtime::step_scene(&mut sc_a, Some(&mut rt_a), t);
        rt_a.tick(&mut sc_a);
    }
    let blipped_guard = sc_a
        .ai
        .npcs
        .iter()
        .find_map(|n| (n.role == Role::Guard && sc_a.is_blipped(n.sprite)).then_some(n.sprite))
        .expect("blipped guard in H01");
    let snap = canonical_bytes(&sc_a, Some(&rt_a), 15);
    let dec_s = decode_mission_save(&snap).unwrap();
    let mut sc_b = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let mut rt_b = ScriptRuntime::load(&gd, &sc_b).unwrap().unwrap();
    rt_b.start(&sc_b);
    dec_s.restore(&mut sc_b, Some(&mut rt_b)).unwrap();
    assert!(sc_b.is_blipped(blipped_guard), "blipped state must be restored before first step");
    for t in 16..=45 {
        for (scene, rt) in [(&mut sc_a, &mut rt_a), (&mut sc_b, &mut rt_b)] {
            crate::script::runtime::step_scene(scene, Some(rt), t);
            rt.tick(scene);
        }
    }
    assert_eq!(
        canonical_bytes(&sc_a, Some(&rt_a), 45),
        canonical_bytes(&sc_b, Some(&rt_b), 45),
        "scripted save/load with blipped shadow guards diverged"
    );
}

#[test]
fn interrupted_slot_upgrade_never_mixes_snapshots() {
    use campaign::save_mission_campaign;
    use crate::game::GameFlow;
    let gd = game_data!();
    let dir = TempDir::new("atomic_slot");
    let path = dir.0.join("slot.rhsav");
    let mut scene = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
    let mut hdr = SaveHeader {
        mission_title: String::new(),
        timestamp_secs: 0,
        in_campaign: true,
        difficulty: Difficulty::Easy,
        ..header(&scene, 1)
    };
    let mut st = SessionState { sim_tick: 1, ..Default::default() };
    let old = mission::encode_old_save(36, &hdr, &st, &scene, None).unwrap();
    let mut c = Campaign::load(&gd, 1).unwrap();
    c.money = 1;
    let mut flow = GameFlow::new(Some(c));
    flow.start_mission(&hdr.mission_name, true);
    save_mission_campaign(&path, &flow.campaign_snapshot().unwrap()).unwrap();
    flow.campaign.as_mut().unwrap().money = 2;
    let mc = flow.campaign_snapshot().unwrap();
    hdr.sim_tick = 2;
    st.sim_tick = 2;
    for campaign in [true, false] {
        hdr.in_campaign = campaign;
        mission::save_snapshot(&path, &hdr, &st, &scene, None, &[], campaign.then_some(&mc)).unwrap();
        let new = std::fs::read(&path).unwrap();
        for stop in ["directory", "created", "partial", "written", "synced", "renamed", "durable"] {
            std::fs::write(&path, &old).unwrap();
            paths::publish(&path, &new, |stage| {
                if stage == stop { Err(std::io::Error::other("interrupted")) } else { Ok(()) }
            }).unwrap_err();
            let save = load_mission_from(&path).unwrap();
            let committed = matches!(stop, "renamed" | "durable");
            let tick = if committed { 2 } else { 1 };
            assert_eq!(save.restore(&mut scene, None).unwrap().sim_tick, tick);
            assert_eq!(save.header.sim_tick, tick);
            let mut loaded = GameFlow::new(flow.campaign.clone());
            loaded.campaign.as_mut().unwrap().money = 999;
            loaded.save_loaded(save.header.mission_name, save.header.in_campaign, save.campaign);
            assert_eq!(loaded.in_campaign, !committed || campaign);
            if loaded.in_campaign {
                assert_eq!(loaded.campaign.as_ref().unwrap().money, tick as i32);
                assert_eq!(loaded.campaign_snapshot().unwrap().start.unwrap().money, 1);
            } else {
                assert_eq!(loaded.campaign.as_ref().unwrap().money, 999);
            }
        }
    }
}

#[test]
fn placed_dead_stay_out_of_the_score_after_loading() {
    let gd = game_data!();
    let mut scene = Scene::load(&gd, "S03_FoB_MP").unwrap();
    let mut rt = started(&gd, &scene, 5);
    run(&mut scene, &mut rt, 1..=2);
    let bytes = canonical_bytes(&scene, rt.as_ref(), 2);
    let (scene, rt, _) = reload(&gd, &bytes);
    let mut rt = rt.unwrap();
    let mut bodies = 0;
    for e in rt.host.world.entities.iter().filter(|e| e.placed_dead) {
        let sprite = e.sprite.unwrap();
        assert!(e.dead && scene.placed_dead(sprite));
        assert_eq!(scene.npc_state(sprite), Some(crate::actions::NpcState::Dead));
        bodies += 1;
    }
    assert_eq!(bodies, 10);
    let stats = rt.collect_mission_stats(&scene, crate::script::host::Outcome::Defeat, false, 0);
    assert_eq!((stats.enemies_killed, stats.mission_score), (0, 0));
}

#[test]
fn h02_beggar_clover_survives_reload() {
    let gd = game_data!();
    let mut scene = Scene::load(&gd, "H02_Not_EC").unwrap();
    scene.set_difficulty(0);
    let seller = scene.world.beggars.beggars.iter().find(|b| b.actor == 15).unwrap().sprite;
    let h = scene.heroes().into_iter().find(|&h| scene.named_hero(h)).unwrap();
    place_hero_near(&mut scene, h, seller, 20.0);
    scene.actions.purse = 200;
    scene.beggar_paid(h, seller);
    scene.beggar_paid(h, seller);
    let bytes = canonical_bytes(&scene, None, 0);
    let (mut restored, _, _) = reload(&gd, &bytes);
    assert_eq!(restored.beggar_cursor(h, seller), None);
    assert_eq!(restored.band_money(), 100);
    let bonus = restored.world.bonuses.bonuses.last().unwrap();
    let sp = &restored.sprites[bonus.sprite.unwrap()];
    assert_eq!(sp.kind, crate::scene::SpriteKind::Bonus);
    assert_eq!(sp.placement_at(0).unwrap().bank_frame, scene.sprites[bonus.sprite.unwrap()].placement_at(0).unwrap().bank_frame);
    let before = restored.clovers();
    assert!(restored.pick_up_bonus(h, bonus.index));
    assert_eq!(restored.clovers(), before + 1);
}

#[test]
fn v42_compat_and_v43_sight_cache_round_trip() {
    let gd = game_data!();
    let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
    let g = scene.ai.npcs[0].sprite;
    let h = scene.heroes()[0];
    scene.ai.sight_cache.insert((g, h), (1.25, 0.8));
    let hdr = header(&scene, 10);
    let st = session(10);

    // v43 preserves sight_cache.
    let bytes = encode_mission_save(&hdr, &st, &scene, None).unwrap();
    let (restored, _, _) = reload(&gd, &bytes);
    assert_eq!(restored.ai.sight_cache, scene.ai.sight_cache);

    // v42 loads cleanly with an empty sight_cache.
    let bytes_v42 = mission::encode_old_save(42, &hdr, &st, &scene, None).unwrap();
    let dec_v42 = decode_mission_save(&bytes_v42).unwrap();
    assert_eq!(dec_v42.header.version, 42);
    let mut scene_v42 = Scene::load(&gd, "H01_Lin_VL").unwrap();
    dec_v42.restore(&mut scene_v42, None).unwrap();
    assert!(scene_v42.ai.sight_cache.is_empty());

    // Out-of-bounds sprite indices in sight_cache are rejected.
    let oob = scene.sprites.len();
    scene.ai.sight_cache.insert((g, oob), (1.0, 1.0));
    let bad_bytes = encode_mission_save(&hdr, &st, &scene, None).unwrap();
    assert!(decode_mission_save(&bad_bytes).unwrap().restore(&mut scene_v42, None).is_err());
}

#[test]
fn shield_aim_round_trips_and_v48_starts_at_target_selection() {
    let gd = game_data!();
    let scene = Scene::load(&gd, "H02_Not_EC").unwrap();
    let heroes = scene.heroes();
    let bearer = *heroes.iter().find(|&&i| scene.sprites[i].label.starts_with("WillScarlet")).unwrap();
    let target = *heroes.iter().find(|&&i| i != bearer).unwrap();
    let hdr = header(&scene, 0);
    let st = SessionState {
        selected_heroes: vec![bearer],
        armed: Some(Order::Shield),
        shield_aim: Some((bearer, target)),
        ..session(0)
    };
    let bytes = encode_mission_save(&hdr, &st, &scene, None).unwrap();
    assert_eq!(reload(&gd, &bytes).2.shield_aim, st.shield_aim);
    let old = mission::encode_old_save(48, &hdr, &st, &scene, None).unwrap();
    let loaded = reload(&gd, &old).2;
    assert_eq!(loaded.armed, Some(Order::Shield));
    assert_eq!(loaded.shield_aim, None);
}

/// Saves from before the overlapping jump links (S01 had 171 links, now 172) still load; the added
/// link keeps its loaded state.
#[test]
fn saves_with_fewer_jump_links_still_load() {
    let Some(gd) = test_game_data() else { return };
    let mut scene = Scene::load(&gd, "S01_Not_VL").unwrap();
    let nav = scene.nav.as_mut().unwrap();
    nav.links[0].enabled = !nav.links[0].enabled;
    let first = nav.links[0].enabled;
    nav.links.pop();
    let short = nav.links.len();
    let (hdr, st) = (header(&scene, 0), session(0));
    let old = mission::encode_old_save(39, &hdr, &st, &scene, None).unwrap();
    let mut loaded = Scene::load(&gd, "S01_Not_VL").unwrap();
    decode_mission_save(&old).unwrap().restore(&mut loaded, None).unwrap();
    let nav = loaded.nav.as_ref().unwrap();
    assert_eq!((nav.links.len(), nav.links[0].enabled), (short + 1, first));
}
