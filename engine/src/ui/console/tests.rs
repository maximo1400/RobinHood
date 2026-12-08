//! Cheat console tests: parsing, keys, and each retail code on real mission data.

use super::*;
use crate::gamedata::test_game_data;
use crate::scene::Scene;
use crate::script::runtime::ScriptRuntime;

fn words(s: &str) -> Vec<String> {
    tokenize(s)
}

#[test]
fn tokenizer_upper_cases_and_splits_on_single_spaces() {
    assert_eq!(words("cash  tenthousand"), ["CASH", "", "TENTHOUSAND"]);
    assert_eq!(lookup(&words("goodluck")), Some(Cheat::GoodLuck));
    assert_eq!(lookup(&words("Bingo 5")), Some(Cheat::Bingo));
    // The guide's `timeless` is not in Game.exe 1.1: the engine adds it (and `UNLOCK`) after the
    // retail table; the developer names stay locked.
    assert_eq!(lookup(&words("timeless")), Some(Cheat::Timeless));
    assert_eq!(lookup(&words("Unlock")), Some(Cheat::Unlock));
    for unknown in ["win", "highlander", "goodluc", "", " cash"] {
        assert_eq!(lookup(&words(unknown)), None, "{unknown}");
    }
    assert_eq!(RETAIL_CODES.len(), 9);
    // The Options → Cheats screen lists every code exactly once.
    let mut listed: Vec<&str> = CHEAT_INFO.iter().map(|i| i.code).collect();
    let mut known: Vec<&str> = all_codes().map(|(c, _)| c).collect();
    listed.sort_unstable();
    known.sort_unstable();
    assert_eq!(listed, known);
    assert!(CHEAT_INFO.iter().all(|i| lookup(&words(i.code)) == Some(i.cheat)));
}

#[test]
fn cash_and_goodluck_arguments_follow_the_handlers() {
    assert_eq!(cash_amount(None), 1000);
    assert_eq!(cash_amount(Some("HUNDRED")), 100);
    assert_eq!(cash_amount(Some("THOUSAND")), 1000);
    assert_eq!(cash_amount(Some("TENTHOUSAND")), 10_000);
    assert_eq!(cash_amount(Some("HUNDREDTHOUSAND")), 100_000);
    assert_eq!(cash_amount(Some("CENT")), 0, "advertised but unknown: sscanf fails");
    assert_eq!(cash_amount(Some("250X")), 250);
    assert_eq!(scan_u("-5"), Some(-5));
    assert_eq!(scan_u("abc"), None);
}

#[test]
fn keys_edit_history_and_close() {
    let mut c = Console::new();
    assert_eq!(c.key(ConsoleKey::Char('a')), ConsoleInput::None, "closed console ignores keys");
    c.open();
    assert_eq!(c.lines.back().map(String::as_str), Some(PROMPT));
    for ch in "cahs".chars() {
        c.key(ConsoleKey::Char(ch));
    }
    c.key(ConsoleKey::Backspace);
    c.key(ConsoleKey::Backspace);
    c.key(ConsoleKey::Char('s'));
    c.key(ConsoleKey::Char('h'));
    assert_eq!(c.input, "CASH");
    c.key(ConsoleKey::Left);
    c.key(ConsoleKey::Delete);
    assert_eq!(c.input, "CAS");
    c.key(ConsoleKey::Char('H'));
    assert_eq!(c.key(ConsoleKey::Enter), ConsoleInput::Execute("CASH".into()));
    assert!(c.is_open(), "the console stays open after a code");
    c.key(ConsoleKey::Up);
    assert_eq!(c.input, "CASH", "history");
    c.key(ConsoleKey::Down);
    assert_eq!(c.input, "");
    c.key(ConsoleKey::Char('u'));
    c.key(ConsoleKey::Tab);
    assert_eq!(c.input, "UNBLIP");
    c.input.clear();
    c.cursor = 0;
    assert_eq!(c.key(ConsoleKey::Enter), ConsoleInput::Closed, "Enter on an empty line closes");
    assert!(!c.is_open());
    assert_eq!(ConsoleKey::from_keycode(Keycode::G), Some(ConsoleKey::Char('g')));
    assert_eq!(ConsoleKey::from_keycode(Keycode::F11), None);
}

fn mission(stem: &str) -> Option<(Scene, ScriptRuntime)> {
    let gd = test_game_data()?;
    let scene = Scene::load(&gd, stem).unwrap();
    let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
    rt.start(&scene);
    Some((scene, rt))
}

fn run(line: &str, scene: &mut Scene, rt: &mut ScriptRuntime, campaign: Option<&mut Campaign>, stem: &str, obstacles: &mut bool) -> CheatResult {
    let mut ctx = CheatCtx { scene, script: Some(rt), campaign, mission: Some(stem), in_hq: false, obstacles };
    execute(line, &mut ctx)
}

#[test]
fn retail_codes_on_a_real_mission() {
    let Some(gd) = test_game_data() else { return };
    let stem = "H01_Lin_VL";
    let Some((mut scene, mut rt)) = mission(stem) else { return };
    let mut c = Campaign::load(&gd, 1).unwrap();
    let mut obs = false;

    let r = run("goodluck", &mut scene, &mut rt, Some(&mut c), stem, &mut obs);
    assert_eq!(r.lines, ["Amulets [amount]", "100 amulets added to the campaign."]);
    assert_eq!((scene.world.bonuses.clovers, c.clovers), (100, 100));
    run("goodluck 7", &mut scene, &mut rt, Some(&mut c), stem, &mut obs);
    assert_eq!(scene.world.bonuses.clovers, 7, "sets, does not add");

    let purse = rt.host.purse;
    let r = run("cash", &mut scene, &mut rt, None, stem, &mut obs);
    assert_eq!(r.lines.len(), 6, "Money ! + help");
    assert_eq!(rt.host.purse, purse + 1000);
    run("CASH TENTHOUSAND", &mut scene, &mut rt, None, stem, &mut obs);
    assert_eq!(rt.host.purse, purse + 11_000);

    let r = run("bingo", &mut scene, &mut rt, None, stem, &mut obs);
    assert_eq!(r.lines, ["Ammunition !"]);
    assert!(!scene.actions.heroes.is_empty());
    assert!(scene.actions.heroes.values().all(|h| h.ammo == [999; 3]));

    run("immunity", &mut scene, &mut rt, None, stem, &mut obs);
    let h = scene.heroes()[0];
    assert!(scene.actions.invulnerable.contains(&h));
    let before = scene.actions.heroes[&h].health;
    scene.on_hero_hit(h, None, crate::actions::Hit { health: 500, ko: 500 });
    assert_eq!(scene.actions.heroes[&h].health, before, "no damage");
    assert!(!scene.actions.heroes[&h].down(), "no knock-out");

    let r = run("pam", &mut scene, &mut rt, None, stem, &mut obs);
    assert_eq!(r.lines, ["Pamela Anderson", "Soldiers are stupid !"]);
    assert!(scene.ai.stupid_melee);
    let r = run("pam", &mut scene, &mut rt, None, stem, &mut obs);
    assert_eq!(r.lines[1], "Soldiers are smart !");
    assert!(!scene.ai.stupid_melee, "PAM toggles");

    run("einstein", &mut scene, &mut rt, None, stem, &mut obs);
    assert!(obs);

    let band = c.band.len();
    let r = run("merryman", &mut scene, &mut rt, Some(&mut c), stem, &mut obs);
    assert!(r.campaign_changed);
    assert!(c.lost.is_empty());
    assert_eq!(c.band.len(), band + 1, "a merry man joins (no lost member to bring back)");

    let r = run("timeless now", &mut scene, &mut rt, None, stem, &mut obs);
    assert_eq!(r.lines, ["Time stands still !"]);
    assert!(scene.timeless);
    run("timeless", &mut scene, &mut rt, None, stem, &mut obs);
    assert!(!scene.timeless, "TIMELESS toggles");

    let r = run("highlander", &mut scene, &mut rt, None, stem, &mut obs);
    assert_eq!(r, CheatResult::default(), "unknown lines print nothing");

    let raised = rt.host.purse;
    let want = rt.counters.money_on_characters as i32 + rt.counters.money_in_coffers as i32;
    let r = run("winner", &mut scene, &mut rt, None, stem, &mut obs);
    assert!(r.close);
    assert_eq!(rt.host.outcome, Some(Outcome::Victory));
    assert_eq!(rt.host.purse, raised + (want - raised), "all money still in the level");
}

#[test]
fn unblip_reveals_every_blipped_npc() {
    // A city mission: soldiers and civilians start blipped.
    let stem = "H01_Lin_VL";
    let Some((mut scene, mut rt)) = mission(stem) else { return };
    assert!((0..scene.sprites.len()).any(|i| scene.is_blipped(i)), "blipped NPCs to reveal");
    let mut obs = false;
    run("unblip", &mut scene, &mut rt, None, stem, &mut obs);
    assert!((0..scene.sprites.len()).all(|i| !scene.is_blipped(i)));
    assert!(rt.host.world.entities.iter().all(|e| !e.blipped || !matches!(e.kind, crate::script::world::EntityKind::Soldier | crate::script::world::EntityKind::Civilian)));
}

#[test]
fn winner_rescues_heroes_and_does_nothing_in_sherwood() {
    let stem = "S02_Lei_MP";
    let Some((mut scene, mut rt)) = mission(stem) else { return };
    let mut obs = false;
    run("winner", &mut scene, &mut rt, None, stem, &mut obs);
    assert!(rt.host.hq.gang_added.contains(&5), "Will Scarlet joins");
    assert_eq!(winner_rescues("S01_Not_VL"), [4, 7, 8, 9]);

    let Some((mut scene, mut rt)) = mission("Sherwood") else { return };
    let mut ctx = CheatCtx { scene: &mut scene, script: Some(&mut rt), campaign: None, mission: Some("Sherwood"), in_hq: true, obstacles: &mut obs };
    let r = execute("WINNER", &mut ctx);
    assert!(r.lines.is_empty() && !r.close);
    assert_eq!(rt.host.outcome, None);
}

#[test]
fn immunity_and_pam_survive_save_and_load() {
    use crate::save::{SAVE_VERSION, SaveHeader, SessionState, decode_mission_save, encode_mission_save};
    let Some(gd) = test_game_data() else { return };
    let stem = "H01_Lin_VL";
    let mut a = Scene::load(&gd, stem).unwrap();
    let mut obs = false;
    let mut ctx = CheatCtx { scene: &mut a, script: None, campaign: None, mission: Some(stem), in_hq: false, obstacles: &mut obs };
    execute("immunity", &mut ctx);
    execute("pam", &mut ctx);
    let hdr = SaveHeader {
        version: SAVE_VERSION,
        mission_name: stem.into(),
        mission_title: stem.into(),
        timestamp_secs: 0,
        sim_tick: 0,
        in_campaign: false,
        difficulty: crate::ui::Difficulty::Medium,
    };
    let bytes = encode_mission_save(&hdr, &SessionState::default(), &a, None).unwrap();
    let mut b = Scene::load(&gd, stem).unwrap();
    decode_mission_save(&bytes).unwrap().restore(&mut b, None).unwrap();
    assert!(b.ai.stupid_melee);
    assert_eq!(b.actions.invulnerable, a.actions.invulnerable);
    assert!(!b.actions.invulnerable.is_empty());
}

/// `WINNER` adds the value of every coat of arms (`BONUS_Shield`, subtype `0x12`) still live in the
/// level to campaign value 3 (`0x45d4eb`); one picked up or won by `WinBlazon` no longer counts [bin].
#[test]
fn winner_awards_the_coats_of_arms_left_in_the_level() {
    let Some(gd) = test_game_data() else { return };
    let stem = "Str02_Der_MP";
    let Some((mut scene, mut rt)) = mission(stem) else { return };
    let shields: Vec<(usize, u16)> = scene
        .world
        .bonuses
        .bonuses
        .iter()
        .filter(|b| b.kind == crate::world::bonuses::SHIELD_BONUS_KIND)
        .map(|b| (b.index, b.value))
        .collect();
    assert_eq!(shields.iter().map(|s| s.1).sum::<u16>(), 12, "3+2+1+2+3+1");
    // The first is picked up, the second won by `WinBlazon`.
    let hero = scene.heroes()[0];
    scene.world.bonuses.collect_now(hero, shields[0].0, &mut scene.sprites).unwrap();
    let e = rt.host.world.slot_entity(crate::script::world::EntityKind::Bonus, shields[1].0).unwrap();
    rt.host.blazons.insert(e, true);
    let mut c = Campaign::load(&gd, 1).unwrap();
    c.blazons = 1;
    let mut obs = false;
    run("winner", &mut scene, &mut rt, Some(&mut c), stem, &mut obs);
    assert_eq!(c.blazons, 1 + 12 - shields[0].1 as i32 - shields[1].1 as i32);
}

/// `TIMELESS` [eng]: NPC AI and movers stop, knocked-out NPCs stay down, heroes keep walking.
#[test]
fn timeless_freezes_everyone_but_the_heroes() {
    let stem = "H01_Lin_VL";
    let Some((mut scene, mut rt)) = mission(stem) else { return };
    let mut obs = false;
    for t in 1..=25 {
        scene.step(t);
    }
    run("timeless", &mut scene, &mut rt, None, stem, &mut obs);
    assert_eq!(toggle_state(Cheat::Timeless, &scene, obs), Some(true));
    let npc_pos = |s: &Scene| -> Vec<(usize, (f32, f32))> {
        s.ai.npcs.iter().filter_map(|n| s.sprites[n.sprite].motion.as_deref().map(|m| (n.sprite, m.pos))).collect()
    };
    let before = npc_pos(&scene);
    let ai_before: Vec<(u8, u8)> = scene.ai.npcs.iter().map(|n| (n.main, n.sub)).collect();
    // Knock one NPC out with a wake-up in 10 ticks.
    let ko = *scene.actions.npcs.keys().next().expect("NPCs");
    {
        let n = scene.actions.npcs.get_mut(&ko).unwrap();
        n.state = crate::actions::NpcState::KnockedOut { until: 35 };
        n.ko_meter = 300;
    }
    let hero = scene.heroes()[0];
    let from = scene.sprites[hero].motion.as_deref().unwrap().pos;
    let target = (from.0 + 120.0, from.1);
    let ordered = scene.order_move(&[hero], target, false) > 0;
    for t in 26..=100 {
        scene.step(t);
    }
    assert_eq!(npc_pos(&scene), before, "NPC movers hold still");
    assert_eq!(scene.ai.npcs.iter().map(|n| (n.main, n.sub)).collect::<Vec<_>>(), ai_before, "AI frozen");
    assert!(matches!(scene.npc_state(ko), Some(crate::actions::NpcState::KnockedOut { until }) if until > 100));
    assert_eq!(scene.actions.npcs[&ko].ko_meter, 300, "KO meter frozen");
    if ordered {
        assert_ne!(scene.sprites[hero].motion.as_deref().unwrap().pos, from, "the hero still walks");
    }
}

/// `UNLOCK` [eng]: every PC / soldier / civilian lock flag of every door goes.
#[test]
fn unlock_opens_every_locked_door() {
    let stem = "H01_Lin_VL";
    let Some((mut scene, mut rt)) = mission(stem) else { return };
    let locked = |s: &Scene| s.world.patches.door_flags.iter().filter(|f| f[..3].iter().any(|&b| b)).count();
    let n = locked(&scene);
    assert!(n > 0, "Lincoln has locked gates");
    let mut obs = false;
    let r = run("unlock", &mut scene, &mut rt, None, stem, &mut obs);
    assert_eq!(r.lines, [format!("{n} locked doors opened !")]);
    assert_eq!(locked(&scene), 0);
    let nav = scene.nav.as_ref().unwrap();
    assert!(nav.links.iter().all(|l| !l.door_flags[0]), "no nav door locked for PCs");
}
