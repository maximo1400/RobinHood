
use super::*;
use crate::actions::NpcState;
use crate::gamedata::test_game_data;

#[test]
fn tokenizer_upper_cases_and_splits_on_single_spaces() {
    assert_eq!(tokenize("cash  tenthousand"), ["CASH", "", "TENTHOUSAND"]);
    // The guide's `timeless` is not in Game.exe 1.1: the engine adds it (and `UNLOCK`) after the
    // retail table; the developer names stay locked.
    for (line, cheat) in [
        ("goodluck", Some(Cheat::GoodLuck)),
        ("Bingo 5", Some(Cheat::Bingo)),
        ("timeless", Some(Cheat::Timeless)),
        ("Unlock", Some(Cheat::Unlock)),
        ("win", None),
        ("highlander", None),
        ("goodluc", None),
        ("", None),
        (" cash", None),
    ] {
        assert_eq!(lookup(&tokenize(line)), cheat, "{line}");
    }
    assert!(CHEAT_INFO.iter().all(|i| lookup(&tokenize(i.code)) == Some(i.cheat)));
}

#[test]
fn cash_and_goodluck_arguments_follow_the_handlers() {
    // `CENT` is advertised but unknown: sscanf fails.
    let numbers = [("HUNDRED", 100), ("THOUSAND", 1000), ("TENTHOUSAND", 10_000), ("HUNDREDTHOUSAND", 100_000), ("CENT", 0), ("250X", 250)];
    for (arg, n) in numbers.map(|(a, n)| (Some(a), n)).into_iter().chain([(None, 1000)]) {
        assert_eq!(cash_amount(arg), n, "{arg:?}");
    }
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

struct Game {
    stem: &'static str,
    scene: Scene,
    rt: ScriptRuntime,
    obstacles: bool,
}

impl Game {
    fn new(stem: &'static str) -> Option<Self> {
        let gd = test_game_data()?;
        let scene = Scene::load(&gd, stem).unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        rt.start(&scene);
        Some(Self { stem, scene, rt, obstacles: false })
    }

    fn run(&mut self, line: &str) -> CheatResult {
        self.run_in(None, line)
    }

    fn run_in(&mut self, campaign: Option<&mut Campaign>, line: &str) -> CheatResult {
        execute(line, &mut CheatCtx {
            scene: &mut self.scene,
            script: Some(&mut self.rt),
            campaign,
            mission: Some(self.stem),
            in_hq: self.stem == "Sherwood",
            obstacles: &mut self.obstacles,
        })
    }
}

#[test]
fn retail_codes_on_a_real_mission() {
    let Some(gd) = test_game_data() else { return };
    let Some(mut g) = Game::new("H01_Lin_VL") else { return };
    let mut c = Campaign::load(&gd, 1).unwrap();
    let r = g.run_in(Some(&mut c), "goodluck");
    assert_eq!(r.lines, ["Amulets [amount]", "100 amulets added to the campaign."]);
    assert_eq!((g.scene.world.bonuses.clovers, c.clovers), (100, 100));
    g.run_in(Some(&mut c), "goodluck 7");
    assert_eq!(g.scene.world.bonuses.clovers, 7, "sets, does not add");

    let purse = g.rt.host.purse;
    let r = g.run("cash");
    assert_eq!(r.lines.len(), 6, "Money ! + help");
    assert_eq!(g.rt.host.purse, purse + 1000);
    g.run("CASH TENTHOUSAND");
    assert_eq!(g.rt.host.purse, purse + 11_000);

    let r = g.run("bingo");
    assert_eq!(r.lines, ["Ammunition !"]);
    assert!(!g.scene.actions.heroes.is_empty());
    assert!(g.scene.actions.heroes.values().all(|h| h.ammo == [999; 3]));

    g.run("immunity");
    let h = g.scene.heroes()[0];
    assert!(g.scene.actions.invulnerable.contains(&h));
    let before = g.scene.actions.heroes[&h].health;
    g.scene.on_hero_hit(h, None, crate::actions::Hit { health: 500, ko: 500 });
    assert_eq!(g.scene.actions.heroes[&h].health, before, "no damage");
    assert!(!g.scene.actions.heroes[&h].down(), "no knock-out");

    let r = g.run("pam");
    assert_eq!(r.lines, ["Pamela Anderson", "Soldiers are stupid !"]);
    assert!(g.scene.ai.stupid_melee);
    let r = g.run("pam");
    assert_eq!(r.lines[1], "Soldiers are smart !");
    assert!(!g.scene.ai.stupid_melee, "PAM toggles");

    g.run("einstein");
    assert!(g.obstacles);

    let band = c.band.len();
    let r = g.run_in(Some(&mut c), "merryman");
    assert!(r.campaign_changed);
    assert!(c.lost.is_empty());
    assert_eq!(c.band.len(), band + 1, "a merry man joins (no lost member to bring back)");

    let r = g.run("timeless now");
    assert_eq!(r.lines, ["Time stands still !"]);
    assert!(g.scene.timeless);
    g.run("timeless");
    assert!(!g.scene.timeless, "TIMELESS toggles");

    let r = g.run("highlander");
    assert_eq!(r, CheatResult::default(), "unknown lines print nothing");

    let raised = g.rt.host.purse;
    let want = g.rt.counters.money_on_characters as i32 + g.rt.counters.money_in_coffers as i32;
    let r = g.run("winner");
    assert!(r.close);
    assert_eq!(g.rt.host.outcome, Some(Outcome::Victory));
    assert_eq!(g.rt.host.purse, raised + (want - raised), "all money still in the level");
}

#[test]
fn unblip_reveals_every_blipped_npc() {
    // A city mission: soldiers and civilians start blipped.
    let Some(mut g) = Game::new("H01_Lin_VL") else { return };
    assert!((0..g.scene.sprites.len()).any(|i| g.scene.is_blipped(i)), "blipped NPCs to reveal");
    g.run("unblip");
    assert!((0..g.scene.sprites.len()).all(|i| !g.scene.is_blipped(i)));
    assert!(g.rt.host.world.entities.iter().all(|e| !e.blipped || !matches!(e.kind, EntityKind::Soldier | EntityKind::Civilian)));
}

#[test]
fn winner_rescues_heroes_and_does_nothing_in_sherwood() {
    let Some(mut g) = Game::new("S02_Lei_MP") else { return };
    g.run("winner");
    assert!(g.rt.host.hq.gang_added.contains(&5), "Will Scarlet joins");
    assert_eq!(winner_rescues("S01_Not_VL"), [4, 7, 8, 9]);

    let Some(mut g) = Game::new("Sherwood") else { return };
    let r = g.run("WINNER");
    assert!(r.lines.is_empty() && !r.close);
    assert_eq!(g.rt.host.outcome, None);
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
    let Some(mut g) = Game::new("Str02_Der_MP") else { return };
    let shields = g.scene.world.bonuses.bonuses.iter().filter(|b| b.kind == SHIELD_BONUS_KIND);
    let shields: Vec<(usize, u16)> = shields.map(|b| (b.index, b.value)).collect();
    assert_eq!(shields.iter().map(|s| s.1).sum::<u16>(), 12, "3+2+1+2+3+1");
    let hero = g.scene.heroes()[0];
    g.scene.world.bonuses.collect_now(hero, shields[0].0, &mut g.scene.sprites).unwrap();
    let e = g.rt.host.world.slot_entity(EntityKind::Bonus, shields[1].0).unwrap();
    g.rt.host.blazons.insert(e, true);
    let mut c = Campaign::load(&gd, 1).unwrap();
    c.blazons = 1;
    g.run_in(Some(&mut c), "winner");
    assert_eq!(c.blazons, 1 + 12 - shields[0].1 as i32 - shields[1].1 as i32);
}

/// `TIMELESS` [eng]: NPC AI and movers stop, knocked-out NPCs stay down, heroes keep walking.
#[test]
fn timeless_freezes_everyone_but_the_heroes() {
    let Some(mut g) = Game::new("H01_Lin_VL") else { return };
    for t in 1..=25 {
        g.scene.step(t);
    }
    g.run("timeless");
    assert_eq!(toggle_state(Cheat::Timeless, &g.scene, g.obstacles), Some(true));
    let npc_pos = |s: &Scene| -> Vec<(usize, (f32, f32))> {
        s.ai.npcs.iter().filter_map(|n| s.sprites[n.sprite].motion.as_deref().map(|m| (n.sprite, m.pos))).collect()
    };
    let before = npc_pos(&g.scene);
    let ai_before: Vec<(u8, u8)> = g.scene.ai.npcs.iter().map(|n| (n.main, n.sub)).collect();
    // Knock one NPC out with a wake-up in 10 ticks.
    let ko = *g.scene.actions.npcs.keys().next().expect("NPCs");
    {
        let n = g.scene.actions.npcs.get_mut(&ko).unwrap();
        n.state = NpcState::KnockedOut { until: 35 };
        n.ko_meter = 300;
    }
    let hero = g.scene.heroes()[0];
    let from = g.scene.sprites[hero].motion.as_deref().unwrap().pos;
    let target = (from.0 + 120.0, from.1);
    let ordered = g.scene.order_move(&[hero], target, false) > 0;
    for t in 26..=100 {
        g.scene.step(t);
    }
    assert_eq!(npc_pos(&g.scene), before, "NPC movers hold still");
    assert_eq!(g.scene.ai.npcs.iter().map(|n| (n.main, n.sub)).collect::<Vec<_>>(), ai_before, "AI frozen");
    assert!(matches!(g.scene.npc_state(ko), Some(NpcState::KnockedOut { until }) if until > 100));
    assert_eq!(g.scene.actions.npcs[&ko].ko_meter, 300, "KO meter frozen");
    if ordered {
        assert_ne!(g.scene.sprites[hero].motion.as_deref().unwrap().pos, from, "the hero still walks");
    }
}

/// `UNLOCK` [eng]: every PC / soldier / civilian lock flag of every door goes.
#[test]
fn unlock_opens_every_locked_door() {
    let Some(mut g) = Game::new("H01_Lin_VL") else { return };
    let locked = |s: &Scene| s.world.patches.door_flags.iter().filter(|f| f[..3].iter().any(|&b| b)).count();
    let n = locked(&g.scene);
    assert!(n > 0, "Lincoln has locked gates");
    let r = g.run("unlock");
    assert_eq!(r.lines, [format!("{n} locked doors opened !")]);
    assert_eq!(locked(&g.scene), 0);
    let nav = g.scene.nav.as_ref().unwrap();
    assert!(nav.links.iter().all(|l| !l.door_flags[0]), "no nav door locked for PCs");
}
