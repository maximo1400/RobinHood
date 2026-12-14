//! Headless smoke test over every mission: loads scene + script + AI + actions like `main.rs`'s
//! `Session`, steps 3000 ticks (2 minutes of game time) while issuing scripted player orders,
//! saves and reloads mid-run, catches panics per mission, and reports panics, errors, warnings,
//! stuck states, and save/load mismatches.
//!
//! Usage: `rhsmoke [--data DIR] [--mission M]... [--seeds S1,S2,...] [--ticks N] [--no-script] [-v]`
//!
//! `rhsmoke --campaign [--no-load] [--seeds ...] [--ticks N] [-v]` walks the whole campaign through
//! the game state machine instead ([`rhviewer::playthrough`]): intro, map picks, teams, briefings,
//! forced victories (some lost and retried first), quits and "Continue", `campaign.toml` reloads,
//! the outro and the epilogue. Unless `--no-load`, every mission (and the HQ) is loaded with its
//! team and script, linked to the campaign and run for `--ticks` ticks (default 100); the epilogue runs
//! until its sequences end.

//! `--trace` prints a running hash of the events and the encoded state every 50 ticks, to compare two builds.
//! `rhsmoke --soak` keeps heroes invulnerable and exercises three busy missions
//! for a game hour each, reloading every five minutes. Override with --mission or --ticks.

#[path = "support/soak.rs"]
mod soak;
#[path = "support/hunt.rs"]
mod hunt;
#[path = "support/abilities.rs"]
mod abilities;

use anyhow::{Context, Result, bail};
use rhviewer::actions::Order;
use rhviewer::campaign::{Campaign, pc_index};
use rhviewer::game::GameFlow;
use rhviewer::playthrough::{WalkOptions, walk};
use rhviewer::gamedata::GameData;
use rhviewer::nav::{Caps, NavMesh, Vec2};
use rhviewer::save::{
    DecodedSave, SAVE_VERSION, SaveHeader, SessionState, decode_mission_save, encode_mission_save,
};
use rhviewer::scene::{Scene, TICK_SECONDS};
use rhviewer::script::ScriptRuntime;
use rhviewer::script::host::Outcome;
use rhviewer::ui::Difficulty;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

const DEFAULT_TICKS: u64 = 3000;
const SAVE_EARLY_TICK: u64 = 150;
const SAVE_MID_TICK: u64 = 1500;
const SAVE_VERIFY_TICKS: u64 = 50;

thread_local! {
    static LAST_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64, mission: &str) -> Self {
        let mut h = seed ^ 0x9e37_79b9_7f4a_7c15;
        for b in mission.as_bytes() {
            h = h.wrapping_mul(0x1000_0000_01b3) ^ (*b as u64);
        }
        if h == 0 {
            h = 1;
        }
        Self(h)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn usize(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            0
        } else {
            (self.next_u64() % (bound as u64)) as usize
        }
    }

    fn f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
}

#[derive(Default)]
struct HeroTracker {
    last_order_kind: &'static str,
    start_pos: Vec2,
    target_pos: Option<Vec2>,
    last_pos: Vec2,
    stall_ticks: u64,
    moved_since_order: bool,
    active_move_order: bool,
    crouch_expect: Option<(bool, u64)>,
    busy_ticks: u64,
    history: VecDeque<String>,
}

impl HeroTracker {
    fn log(&mut self, msg: String) {
        if self.history.len() >= 12 {
            self.history.pop_front();
        }
        self.history.push_back(msg);
    }
}

struct PendingVerify {
    scene_b: Scene,
    script_b: Option<ScriptRuntime>,
    /// Coat-of-arms victory check of the reloaded copy (`GameFlow::check_blazon_victory`).
    flow_b: GameFlow,
    session_b: SessionState,
    checkpoint_tick: u64,
    compare_at: u64,
}

#[derive(Default)]
struct MissionReport {
    panic: Option<String>,
    load_error: Option<String>,
    warnings: Vec<String>,
    script_errors: Vec<String>,
    script_diagnostics: Vec<String>,
    diagnostic_count: usize,
    growth: Vec<String>,
    stuck_events: Vec<String>,
    save_mismatches: Vec<String>,
    outcome: Option<(u64, Outcome)>,
    /// The defeat came from the game's party-down rule (`game::party_down`: every living hero
    /// dead, tied or held, `0x4c72bd`), not from the script.
    party_down: bool,
    orders_issued: usize,
    moves_issued: usize,
    actions_issued: usize,
    pickups_issued: usize,
    crouches_issued: usize,
    saves_checked: usize,
    ticks_run: u64,
    /// `--trace`: running hash of every event, and of the whole encoded state every 50 ticks.
    trace: Vec<(u64, u64)>,
}

impl MissionReport {
    fn has_failure(&self) -> bool {
        self.panic.is_some()
            || self.load_error.is_some()
            || !self.script_errors.is_empty()
            || !self.growth.is_empty()
            || !self.stuck_events.is_empty()
            || !self.save_mismatches.is_empty()
    }
}

struct Args {
    data: PathBuf,
    missions: Vec<String>,
    seeds: Vec<u64>,
    ticks: u64,
    no_script: bool,
    verbose: bool,
    campaign: bool,
    hunt: bool,
    abilities: bool,
    no_load: bool,
    ticks_set: bool,
    soak: bool,
    trace: bool,
}

fn parse_args() -> Result<Args> {
    let mut a = Args {
        data: PathBuf::from("../game"),
        missions: Vec::new(),
        seeds: vec![1],
        ticks: DEFAULT_TICKS,
        no_script: false,
        verbose: false,
        campaign: false,
        hunt: false,
        abilities: false,
        no_load: false,
        ticks_set: false,
        soak: false,
        trace: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "usage: rhsmoke [--abilities | --hunt | --soak] [--data DIR] [--mission M]... [--seeds S1,S2,...] [--ticks N] [--no-script] [-v]\n       rhsmoke --campaign [--no-load] [--seeds S1,S2,...] [--ticks N] [-v]"
                );
                std::process::exit(0);
            }
            "--data" => a.data = val()?.into(),
            "--mission" => a.missions.push(val()?),
            "--seed" => a.seeds = vec![val()?.parse().context("--seed")?],
            "--seeds" => {
                a.seeds = val()?
                    .split(',')
                    .map(|s| s.trim().parse::<u64>().context("--seeds"))
                    .collect::<Result<Vec<_>>>()?;
                if a.seeds.is_empty() {
                    bail!("--seeds must not be empty");
                }
            }
            "--ticks" => {
                a.ticks = val()?.parse().context("--ticks")?;
                a.ticks_set = true;
            }
            "--campaign" => a.campaign = true,
            "--soak" => a.soak = true,
            "--trace" => a.trace = true,
            "--hunt" => a.hunt = true,
            "--abilities" => a.abilities = true,
            "--no-load" => a.no_load = true,
            "--no-script" => a.no_script = true,
            "-v" | "--verbose" => a.verbose = true,
            s => bail!("unknown option {s}"),
        }
    }
    if a.soak {
        if a.hunt || a.campaign || a.abilities || a.no_load {
            bail!("--soak runs independently and requires reloading");
        }
        if !a.ticks_set {
            a.ticks = soak::HOUR;
        }
        if a.missions.is_empty() {
            a.missions = soak::MISSIONS.map(String::from).into();
        }
    }
    Ok(a)
}

fn list_missions(gd: &GameData) -> Result<Vec<String>> {
    let mut names: Vec<String> = std::fs::read_dir(gd.require(&["DATA", "Levels"])?)?
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".rhm").map(str::to_string))
        .collect();
    names.sort();
    Ok(names)
}

fn sync_script_selection(
    scene: &Scene,
    script: &mut Option<ScriptRuntime>,
    selected_heroes: &[usize],
    armed: Option<Order>,
) {
    let Some(rt) = script.as_mut() else { return };
    let mut selected_mask = 0i32;
    for &s in selected_heroes {
        if let Some(e) = rt.host.world.entity_of_sprite(s)
            && let Some(k) = rt.host.world.pcs.iter().position(|&pc| pc == e)
        {
            selected_mask |= 1i32 << k.min(30);
        }
    }
    let armed_mask = armed
        .and_then(|order| scene.armed_hero(selected_heroes, order))
        .and_then(|s| rt.host.world.entity_of_sprite(s))
        .and_then(|e| rt.host.world.pcs.iter().position(|&pc| pc == e))
        .map_or(0, |k| 1i32 << k.min(30));
    rt.host.set_selected_mask(selected_mask);
    rt.host.set_armed_mask(armed_mask);
}

fn hero_caps(scene: &Scene, h: usize) -> Caps {
    scene
        .actions
        .heroes
        .get(&h)
        .and_then(|hero| hero.stats.as_ref())
        .map_or(Caps::ALL, |st| Caps::from_skills(&st.skills))
}

fn is_hero_scripted(script: Option<&ScriptRuntime>, h: usize) -> bool {
    script.is_some_and(|rt| {
        rt.host
            .world
            .entity_of_sprite(h)
            .is_some_and(|e| rt.host.world.entities[e].scripted)
    })
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn pick_random_reachable(
    rng: &mut Rng,
    nav: &NavMesh,
    from_area: usize,
    from_pos: Vec2,
    caps: Caps,
    same_layer_only: Option<u16>,
) -> Option<(usize, Vec2)> {
    if nav.areas.is_empty() {
        return None;
    }
    let candidate_areas: Vec<usize> = (0..nav.areas.len())
        .filter(|&a| !nav.areas[a].interior && same_layer_only.is_none_or(|l| nav.areas[a].layer == l))
        .collect();
    if candidate_areas.is_empty() {
        return None;
    }
    for _ in 0..24 {
        let area_idx = candidate_areas[rng.usize(candidate_areas.len())];
        let area = &nav.areas[area_idx];
        let pt = if !area.waypoints.is_empty() && rng.usize(2) == 0 {
            area.waypoints[rng.usize(area.waypoints.len())]
        } else {
            let (min_x, min_y, max_x, max_y) = area.bbox;
            let rx = min_x + rng.f32() * (max_x - min_x).max(1.0);
            let ry = min_y + rng.f32() * (max_y - min_y).max(1.0);
            let Some((ra, rp)) = nav.resolve((rx, ry), Some(area.layer), 16) else {
                continue;
            };
            if same_layer_only.is_some_and(|l| nav.areas[ra].layer != l) {
                continue;
            }
            if dist(rp, from_pos) < 20.0 {
                continue;
            }
            if nav.find_path_caps(from_area, from_pos, ra, rp, caps).is_some() {
                return Some((ra, rp));
            }
            continue;
        };
        if dist(pt, from_pos) < 20.0 {
            continue;
        }
        if nav.find_path_caps(from_area, from_pos, area_idx, pt, caps).is_some() {
            return Some((area_idx, pt));
        }
    }
    None
}

fn make_save_header(scene: &Scene, sim_tick: u64) -> SaveHeader {
    SaveHeader {
        version: SAVE_VERSION,
        mission_name: scene.mission_name.clone(),
        mission_title: scene.mission_name.clone(),
        timestamp_secs: 0,
        sim_tick,
        in_campaign: false,
        difficulty: Difficulty::Medium,
    }
}

fn make_session_state(
    sim_tick: u64,
    selected_heroes: &[usize],
    armed: Option<Order>,
    script: Option<&ScriptRuntime>,
) -> SessionState {
    SessionState {
        time_bits: (sim_tick as f64 * TICK_SECONDS).to_bits(),
        sim_tick,
        cam_x: 0.0,
        cam_y: 0.0,
        cam_zoom: 1.0,
        selected_heroes: selected_heroes.to_vec(),
        armed,
        script_focus: script.and_then(|rt| rt.camera_focus()),
        show_minimap: true,
        show_objectives: true,
        show_enemy_fov: false,
        minimap_reveal: Default::default(),
        music_track: None,
        music_pos_secs: 0.0,
        quick_actions: Default::default(),
    }
}

fn describe_scene_diff(a: &Scene, b: &Scene, sa: Option<&ScriptRuntime>, sb: Option<&ScriptRuntime>) -> String {
    let mut diffs = Vec::new();
    if a.sprites.len() != b.sprites.len() {
        diffs.push(format!("sprites.len {} != {}", a.sprites.len(), b.sprites.len()));
    } else {
        for i in 0..a.sprites.len() {
            let (xa, xb) = (&a.sprites[i], &b.sprites[i]);
            if xa.pos != xb.pos || xa.hidden != xb.hidden || xa.anim != xb.anim || xa.group != xb.group {
                diffs.push(format!(
                    "sprite[{i}:{}] pos/vis/anim/grp {:?}/{}/{}/{} != {:?}/{}/{}/{}",
                    xa.label, xa.pos, xa.hidden, xa.anim, xa.group, xb.pos, xb.hidden, xb.anim, xb.group
                ));
                break;
            }
            if let (Some(ma), Some(mb)) = (xa.motion.as_deref(), xb.motion.as_deref()) {
                if ma.pos != mb.pos
                    || ma.area != mb.area
                    || ma.next != mb.next
                    || ma.crouched != mb.crouched
                    || ma.climb != mb.climb
                    || ma.frame != mb.frame
                    || ma.frame_tick != mb.frame_tick
                    || ma.anim_start != mb.anim_start
                    || ma.ticks != mb.ticks
                    || ma.dir != mb.dir
                    || ma.group != mb.group
                    || ma.running != mb.running
                    || ma.path.len() != mb.path.len()
                {
                    diffs.push(format!(
                        "motion[{i}:{}] (pos={:?},area={:?},next={},crouch={},frame={}/{},ticks={}/{},dir={},grp={},run={},path={},climb={:?}) != (pos={:?},area={:?},next={},crouch={},frame={}/{},ticks={}/{},dir={},grp={},run={},path={},climb={:?})",
                        xa.label,
                        ma.pos, ma.area, ma.next, ma.crouched, ma.frame, ma.frame_tick, ma.anim_start, ma.ticks, ma.dir, ma.group, ma.running, ma.path.len(), ma.climb,
                        mb.pos, mb.area, mb.next, mb.crouched, mb.frame, mb.frame_tick, mb.anim_start, mb.ticks, mb.dir, mb.group, mb.running, mb.path.len(), mb.climb
                    ));
                    break;
                }
            }
        }
    }
    if a.ai.npcs.len() == b.ai.npcs.len() {
        if a.ai.rng_state() != b.ai.rng_state() {
            diffs.push(format!("ai.rng {} != {}", a.ai.rng_state(), b.ai.rng_state()));
        }
        for i in 0..a.ai.npcs.len() {
            let (na, nb) = (&a.ai.npcs[i], &b.ai.npcs[i]);
            if (na.main, na.sub, na.target, na.locked, na.until, na.meter, na.head, na.next_repath)
                != (nb.main, nb.sub, nb.target, nb.locked, nb.until, nb.meter, nb.head, nb.next_repath)
                || na.prog.len() != nb.prog.len()
            {
                diffs.push(format!(
                    "ai.npcs[{i}:{}] (main={},sub={},tgt={:?},lock={},until={},meter={},head={},prog={}) != ({},{},{:?},{},{},{},{},{})",
                    a.sprites[na.sprite].label,
                    na.main, na.sub, na.target, na.locked, na.until, na.meter, na.head, na.prog.len(),
                    nb.main, nb.sub, nb.target, nb.locked, nb.until, nb.meter, nb.head, nb.prog.len()
                ));
                break;
            }
        }
    }
    if a.actions.now != b.actions.now {
        diffs.push(format!("actions.now {} != {}", a.actions.now, b.actions.now));
    }
    if let (Some(ra), Some(rb)) = (sa, sb) {
        if ra.tick != rb.tick {
            diffs.push(format!("script.tick {} != {}", ra.tick, rb.tick));
        }
        if ra.handler_calls != rb.handler_calls {
            diffs.push(format!("script.handler_calls {} != {}", ra.handler_calls, rb.handler_calls));
        }
        if ra.vm.g_vars != rb.vm.g_vars {
            diffs.push("script.vm.g_vars differ".to_string());
        }
        if ra.host.outcome != rb.host.outcome {
            diffs.push(format!("script.outcome {:?} != {:?}", ra.host.outcome, rb.host.outcome));
        }
        if ra.host.world.entities.len() == rb.host.world.entities.len() {
            for i in 0..ra.host.world.entities.len() {
                let (ea, eb) = (&ra.host.world.entities[i], &rb.host.world.entities[i]);
                if ea.pos != eb.pos
                    || ea.active != eb.active
                    || ea.dead != eb.dead
                    || ea.ko != eb.ko
                    || ea.dir != eb.dir
                    || ea.ai_state != eb.ai_state
                    || ea.action_state != eb.action_state
                {
                    diffs.push(format!(
                        "entity[{i}] pos/act/dead/ko/dir/ai/as {:?}/{}/{}/{}/{}/{}/{} != {:?}/{}/{}/{}/{}/{}/{}",
                        ea.pos, ea.active, ea.dead, ea.ko, ea.dir, ea.ai_state, ea.action_state,
                        eb.pos, eb.active, eb.dead, eb.ko, eb.dir, eb.ai_state, eb.action_state
                    ));
                    break;
                }
            }
        }
    }
    if diffs.is_empty() {
        "canonical bytes differ (other internal field)".to_string()
    } else {
        diffs.join("; ")
    }
}

/// Mission-select flow for `mission` (campaign table loaded, not in the campaign) so the per-tick
/// coat-of-arms victory check (`main.rs`, `WinBlazon` → `FUN_004e3220(1)`) runs as in the game:
/// Str01–Str03 are won with coats of arms, their `CheckVictoryCondition` never returns 1.
fn smoke_flow(campaign: Option<&Campaign>, mission: &str) -> GameFlow {
    let mut f = GameFlow::new(campaign.cloned());
    f.cinematics = false;
    let _ = f.start_mission(mission, false);
    f
}

/// FNV-1a.
fn hash(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h = (*h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
}

fn run_mission(gd: &GameData, mission: &str, seed: u64, ticks: u64, no_script: bool, soak: bool) -> MissionReport {
    let mut rep = MissionReport::default();
    let campaign = Campaign::load(gd, 1).ok();
    let mut flow = smoke_flow(campaign.as_ref(), mission);
    let mut rng = Rng::new(seed, mission);

    let mut scene = match Scene::load(gd, mission) {
        Ok(s) => s,
        Err(e) => {
            rep.load_error = Some(format!("Scene::load: {e:#}"));
            return rep;
        }
    };
    rep.warnings = scene.warnings.clone();
    let mut monitor = soak.then(soak::Monitor::default);
    if soak {
        scene.actions.invulnerable.extend(scene.heroes());
    }

    let mut script = if no_script {
        None
    } else {
        match ScriptRuntime::load(gd, &scene) {
            Ok(rt) => rt,
            Err(e) => {
                rep.load_error = Some(format!("ScriptRuntime::load: {e:#}"));
                return rep;
            }
        }
    };
    if let Some(rt) = script.as_mut() {
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
    }

    let mut selected_heroes: Vec<usize> = scene.start_hero().into_iter().collect();
    let mut armed: Option<Order> = None;

    // Tick 0 script run, matching `Session::advance` at time 0.
    sync_script_selection(&scene, &mut script, &selected_heroes, armed);
    if let Some(rt) = script.as_mut() {
        rt.tick(&mut scene);
        let _ = rt.host.dialog_boxes.drain(..);
        let _ = rt.take_ui_events();
        let _ = rt.take_sound_events();
        rep.script_errors.extend(rt.errors.drain(..));
    }
    let _ = scene.drain_action_events();
    let mut trace = 0xcbf2_9ce4_8422_2325;

    let mut trackers: HashMap<usize, HeroTracker> = HashMap::new();
    let mut pending_verify: Option<PendingVerify> = None;

    for t in 1..=ticks {
        rep.ticks_run = t;
        if t.is_multiple_of(50) {
            let state = make_session_state(t, &selected_heroes, armed, script.as_ref());
            if let Ok(bytes) = encode_mission_save(&make_save_header(&scene, t), &state, &scene, script.as_ref()) {
                hash(&mut trace, &bytes);
            }
            rep.trace.push((t, trace));
        }
        let started = soak.then(std::time::Instant::now);

        if let Some(rt) = script.as_mut() {
            let _ = rt.host.dialog_boxes.drain(..);
        }

        rhviewer::script::runtime::step_scene(&mut scene, script.as_mut(), t);
        for ev in scene.drain_action_events() {
            hash(&mut trace, format!("{ev:?}").as_bytes());
            let hero_idx = match ev {
                rhviewer::actions::ActionEvent::Crouched { hero, .. }
                | rhviewer::actions::ActionEvent::Cancelled { hero, .. }
                | rhviewer::actions::ActionEvent::Strike { by: hero, .. }
                | rhviewer::actions::ActionEvent::ArrowShot { by: hero, .. } => Some(hero),
                rhviewer::actions::ActionEvent::Hit { target, .. }
                | rhviewer::actions::ActionEvent::KnockedOut { target, .. }
                | rhviewer::actions::ActionEvent::Died { target, .. } => Some(target),
                _ => None,
            };
            if let Some(hi) = hero_idx
                && let Some(tr) = trackers.get_mut(&hi)
            {
                tr.log(format!("t={t} ev={ev:?}"));
                if matches!(
                    ev,
                    rhviewer::actions::ActionEvent::Hit { .. }
                        | rhviewer::actions::ActionEvent::KnockedOut { .. }
                        | rhviewer::actions::ActionEvent::Died { .. }
                        | rhviewer::actions::ActionEvent::Cancelled { .. }
                ) {
                    tr.active_move_order = false;
                    tr.crouch_expect = None;
                } else if let rhviewer::actions::ActionEvent::Crouched { crouched, .. } = ev
                    && tr.crouch_expect.is_some_and(|(exp, _)| exp == crouched)
                {
                    tr.crouch_expect = None;
                }
            }
        }

        sync_script_selection(&scene, &mut script, &selected_heroes, armed);
        if let Some(rt) = script.as_mut() {
            while rt.tick <= t {
                rt.tick(&mut scene);
            }
            let events = format!("{:?}{:?}{:?}", rt.host.dialog_boxes.drain(..).collect::<Vec<_>>(), rt.take_ui_events(), rt.take_sound_events());
            hash(&mut trace, events.as_bytes());
            rep.script_errors.extend(rt.errors.drain(..));
            flow.check_blazon_victory(rt, &scene);
            // The victory flag counts as won at once: the smoke run answers "yes" to "You've won
            // the mission. Do you want to leave now?" (`script::host::VictoryGate`).
            if rep.outcome.is_none()
                && let Some(out) = rt.outcome()
            {
                rep.outcome = Some((t, out));
            }
            // The game also fails the mission when the party is down (`main.rs` `outcome`).
            if rep.outcome.is_none() && rhviewer::game::party_down(&scene, Some(&*rt)) {
                rep.outcome = Some((t, Outcome::Defeat));
                rep.party_down = true;
            }
        }

        if let (Some(m), Some(start)) = (&mut monitor, started) {
            m.step(t, start.elapsed(), &scene, script.as_ref());
        }

        // Step any in-flight save/load comparison instance identically.
        if let Some(v) = pending_verify.as_mut() {
            rhviewer::script::runtime::step_scene(&mut v.scene_b, v.script_b.as_mut(), t);
            let _ = v.scene_b.drain_action_events();
            sync_script_selection(&v.scene_b, &mut v.script_b, &v.session_b.selected_heroes, v.session_b.armed);
            if let Some(rt_b) = v.script_b.as_mut() {
                while rt_b.tick <= t {
                    rt_b.tick(&mut v.scene_b);
                }
                let _ = rt_b.host.dialog_boxes.drain(..);
                let _ = rt_b.take_ui_events();
                let _ = rt_b.take_sound_events();
                let _ = rt_b.errors.drain(..);
                v.flow_b.check_blazon_victory(rt_b, &v.scene_b);
            }
        }

        if let Some(v) = pending_verify.take() {
            let hdr_a = make_save_header(&scene, t);
            let st_a = make_session_state(t, &selected_heroes, armed, script.as_ref());
            let hdr_b = make_save_header(&v.scene_b, t);
            let st_b = make_session_state(t, &selected_heroes, armed, v.script_b.as_ref());
            let diverged = match (
                encode_mission_save(&hdr_a, &st_a, &scene, script.as_ref()),
                encode_mission_save(&hdr_b, &st_b, &v.scene_b, v.script_b.as_ref()),
            ) {
                (Ok(ba), Ok(bb)) if ba != bb => {
                    let detail = describe_scene_diff(&scene, &v.scene_b, script.as_ref(), v.script_b.as_ref());
                    rep.save_mismatches.push(format!(
                        "tick {} -> {} mismatch: {}",
                        v.checkpoint_tick, t, detail
                    ));
                    true
                }
                (Err(e), _) | (_, Err(e)) => {
                    rep.save_mismatches.push(format!("tick {} encode error: {e:#}", t));
                    true
                }
                _ => false,
            };
            if diverged || t >= v.compare_at {
                rep.saves_checked += 1;
                // Continue the rest of the run on the reloaded state!
                scene = v.scene_b;
                script = v.script_b;
                flow = v.flow_b;
            } else {
                pending_verify = Some(v);
            }
        }

        // Track hero movement / action stalls.
        let popup_open = script.as_ref().is_some_and(|rt| rt.popup().is_some());
        let all_heroes = scene.heroes();
        for &h in &all_heroes {
            let scripted = is_hero_scripted(script.as_ref(), h);
            let down = scene.hero_down(h);
            let hidden = scene.sprites[h].hidden;
            let tr = trackers.entry(h).or_insert_with(|| HeroTracker {
                last_pos: scene.sprites[h].motion.as_deref().map_or((0.0, 0.0), |m| m.pos),
                ..Default::default()
            });
            if hidden || down || scripted || popup_open || rep.outcome.is_some() {
                tr.stall_ticks = 0;
                tr.busy_ticks = 0;
                tr.active_move_order = false;
                tr.crouch_expect = None;
                if let Some(m) = scene.sprites[h].motion.as_deref() {
                    tr.last_pos = m.pos;
                }
                continue;
            }
            if let Some(m) = scene.sprites[h].motion.as_deref() {
                if m.is_moving() {
                    if dist(m.pos, tr.last_pos) >= 0.1 {
                        tr.last_pos = m.pos;
                        tr.stall_ticks = 0;
                        tr.moved_since_order = true;
                    } else {
                        tr.stall_ticks += 1;
                        if tr.stall_ticks == 75 {
                            rep.stuck_events.push(format!(
                                "tick {t}: hero {} ({h}) stalled >=75 ticks while moving (order={}, pos={:?}, anim={}, area={:?}, layer={}, next={}/{}) hist={:?}",
                                scene.sprites[h].label,
                                tr.last_order_kind,
                                m.pos,
                                m.anim,
                                m.area,
                                m.layer,
                                m.next,
                                m.path.len(),
                                tr.history
                            ));
                        }
                    }
                } else if scene.hero_walk_pending(h) {
                    // A blow paused the walk (hit reaction or knock-down); it resumes afterwards,
                    // as in Game.exe (`FUN_0046ad00` code 2 suspends the move element).
                    tr.stall_ticks = 0;
                    tr.last_pos = m.pos;
                } else {
                    if tr.active_move_order {
                        let hero_busy = scene.actions.heroes.get(&h).is_some_and(|x| x.busy());
                        if !tr.moved_since_order
                            && !hero_busy
                            && tr.target_pos.is_some_and(|tp| dist(tp, tr.start_pos) > 20.0)
                        {
                            rep.stuck_events.push(format!(
                                "tick {t}: hero {} ({h}) stopped without moving after {} order from {:?} toward {:?} hist={:?}",
                                scene.sprites[h].label,
                                tr.last_order_kind,
                                tr.start_pos,
                                tr.target_pos,
                                tr.history
                            ));
                        }
                        tr.active_move_order = false;
                    }
                    tr.stall_ticks = 0;
                    tr.last_pos = m.pos;
                }
            }

            let hero_busy = scene.actions.heroes.get(&h).is_some_and(|x| x.busy());
            let moving = scene.sprites[h].motion.as_deref().is_some_and(|m| m.is_moving());
            if hero_busy && !moving {
                tr.busy_ticks += 1;
                if tr.busy_ticks == 150 {
                    rep.stuck_events.push(format!(
                        "tick {t}: hero {} ({h}) action busy for 150 ticks without moving (anim={})",
                        scene.sprites[h].label, scene.sprites[h].anim
                    ));
                }
            } else {
                tr.busy_ticks = 0;
            }

            if let Some((expected, ord_tick)) = tr.crouch_expect
                && t >= ord_tick + 35
                && !hero_busy
                && !moving
            {
                if scene.crouched(h) != expected {
                    rep.stuck_events.push(format!(
                        "tick {t}: hero {} ({h}) crouch={} expected {expected} (ordered at {ord_tick}) hist={:?}",
                        scene.sprites[h].label,
                        scene.crouched(h),
                        tr.history
                    ));
                }
                tr.crouch_expect = None;
            }
        }

        // Trigger save/load verification checkpoints mid-run.
        let should_save = if soak {
            t.is_multiple_of(soak::SAVE_INTERVAL)
        } else {
            rep.outcome.is_none() && matches!(t, SAVE_EARLY_TICK | SAVE_MID_TICK)
        };
        if pending_verify.is_none() && should_save {
            let hdr = make_save_header(&scene, t);
            let st = make_session_state(t, &selected_heroes, armed, script.as_ref());
            match encode_mission_save(&hdr, &st, &scene, script.as_ref()) {
                Ok(bytes) => match decode_mission_save(&bytes) {
                    Ok(decoded) => {
                        match load_and_restore(gd, mission, &decoded, no_script) {
                            Ok((scene_b, mut script_b, st_b)) => {
                                if st_b != st {
                                    rep.save_mismatches.push(format!(
                                        "tick {t}: SessionState mismatch after restore"
                                    ));
                                }
                                if let Some(rt_b) = script_b.as_mut() {
                                    rt_b.popup_auto_close = Some(5);
                                    // Diagnostics belong to this run, outside the saved game state.
                                    if let Some(rt) = &script {
                                        rt_b.host.diagnostics.clone_from(&rt.host.diagnostics);
                                        rt_b.host.diagnostic_count = rt.host.diagnostic_count;
                                    }
                                }
                                // Also check immediate re-encode byte equality.
                                match encode_mission_save(&hdr, &st_b, &scene_b, script_b.as_ref()) {
                                    Ok(re_bytes) if re_bytes == bytes => {}
                                    Ok(_) => {
                                        let diff = describe_scene_diff(&scene, &scene_b, script.as_ref(), script_b.as_ref());
                                        rep.save_mismatches.push(format!("tick {t}: immediate save/load mismatch: {diff}"));
                                    }
                                    Err(e) => rep.save_mismatches.push(format!("tick {t}: re-encode error: {e:#}")),
                                }
                                let mut flow_b = smoke_flow(campaign.as_ref(), mission);
                                if let Some(rt_b) = script_b.as_mut() {
                                    flow_b.check_blazon_victory(rt_b, &scene_b);
                                }
                                if soak {
                                    // Continue on the reloaded instance even after a mission outcome.
                                    scene = scene_b;
                                    script = script_b;
                                    flow = flow_b;
                                    selected_heroes = st_b.selected_heroes;
                                    armed = st_b.armed;
                                    rep.saves_checked += 1;
                                    continue;
                                }
                                pending_verify = Some(PendingVerify {
                                    scene_b,
                                    script_b,
                                    flow_b,
                                    session_b: st_b,
                                    checkpoint_tick: t,
                                    compare_at: (t + SAVE_VERIFY_TICKS).min(ticks),
                                });
                            }
                            Err(e) => rep.save_mismatches.push(format!("tick {t} restore error: {e:#}")),
                        }
                    }
                    Err(e) => rep.save_mismatches.push(format!("tick {t} decode error: {e:#}")),
                },
                Err(e) => rep.save_mismatches.push(format!("tick {t} encode error: {e:#}")),
            }
            continue;
        }

        // Skip issuing new orders while a save/load determinism comparison window is running.
        if pending_verify.is_some() || popup_open || (!soak && rep.outcome.is_some()) {
            continue;
        }

        // Issue scripted player orders periodically.
        if t % 45 == 10 {
            let eligible: Vec<usize> = all_heroes
                .into_iter()
                .filter(|&h| {
                    !scene.sprites[h].hidden
                        && !scene.hero_down(h)
                        && !is_hero_scripted(script.as_ref(), h)
                        && scene.sprites[h].motion.is_some()
                })
                .collect();
            if eligible.is_empty() {
                continue;
            }
            let h = eligible[rng.usize(eligible.len())];
            selected_heroes = vec![h];
            armed = None;

            // Drop body if carrying one so subsequent combat/crouch orders can proceed.
            if scene.actions.heroes.get(&h).is_some_and(|x| x.carrying.is_some()) {
                let _ = scene.order_drop(h);
                continue;
            }

            let tr = trackers.entry(h).or_default();
            let choice = rng.usize(10);
            match choice {
                // 0..=4: move to random reachable point (same layer or cross-layer via nav).
                0..=4 => {
                    if let Some(nav) = scene.nav.as_ref()
                        && let Some(m) = scene.sprites[h].motion.as_deref()
                    {
                        let from_area = m
                            .area
                            .or_else(|| nav.resolve(m.pos, Some(m.layer), 32).map(|r| r.0));
                        if let Some(fa) = from_area {
                            let caps = hero_caps(&scene, h);
                            let cross_layer = choice == 4;
                            let layer_filter = if cross_layer { None } else { Some(m.layer) };
                            if let Some((ta, tp)) =
                                pick_random_reachable(&mut rng, nav, fa, m.pos, caps, layer_filter)
                            {
                                let run = rng.usize(2) == 0;
                                let start_pos = m.pos;
                                let moved = if cross_layer {
                                    scene.order_move_into(&[h], ta, tp, run)
                                } else {
                                    scene.order_move(&[h], tp, run)
                                };
                                if moved > 0 {
                                    rep.orders_issued += 1;
                                    rep.moves_issued += 1;
                                    tr.last_order_kind = if cross_layer { "move_into" } else { "move" };
                                    tr.start_pos = start_pos;
                                    tr.target_pos = Some(tp);
                                    tr.last_pos = start_pos;
                                    tr.stall_ticks = 0;
                                    tr.moved_since_order = false;
                                    tr.active_move_order = true;
                                    tr.crouch_expect = None;
                                    let m2 = scene.sprites[h].motion.as_deref().unwrap();
                                    tr.log(format!(
                                        "t={t} {}({start_pos:?}->{tp:?}, run={run}) len={} next={} anim={} climb={:?}",
                                        tr.last_order_kind, m2.path.len(), m2.next, m2.anim, m2.climb.transit.is_some()
                                    ));
                                }
                            }
                        }
                    }
                }
                // 5..=6: punch or shoot nearest active NPC.
                5..=6 => {
                    let hp = scene.feet_of(h);
                    let mut npcs: Vec<(f32, usize)> = scene
                        .actions
                        .npcs
                        .iter()
                        .filter(|&(&i, n)| !scene.sprites[i].hidden && !n.down() && n.carried_by.is_none())
                        .map(|(&i, _)| (dist(hp, scene.feet_of(i)), i))
                        .collect();
                    npcs.sort_by(|a, b| a.0.total_cmp(&b.0));
                    if let Some(&(_, npc)) = npcs.first() {
                        let prefer_shoot = choice == 6;
                        let order = if prefer_shoot && scene.can_order(h, Order::Shoot, npc).is_ok() {
                            Some(Order::Shoot)
                        } else if scene.can_order(h, Order::Punch, npc).is_ok() {
                            Some(Order::Punch)
                        } else if scene.can_order(h, Order::Shoot, npc).is_ok() {
                            Some(Order::Shoot)
                        } else if scene.can_order(h, Order::Sword, npc).is_ok() {
                            Some(Order::Sword)
                        } else {
                            None
                        };
                        if let Some(ord) = order {
                            if ord == Order::Shoot {
                                armed = Some(Order::Shoot);
                            }
                            if scene.order_action(h, ord, npc).is_ok() {
                                rep.orders_issued += 1;
                                rep.actions_issued += 1;
                                tr.last_order_kind = match ord {
                                    Order::Shoot => "shoot",
                                    Order::Punch => "punch",
                                    Order::Sword => "sword",
                                    _ => "action",
                                };
                                tr.active_move_order = false;
                                tr.crouch_expect = None;
                            }
                        }
                    }
                }
                // 7..=8: collect nearest uncollected scroll or bonus.
                7..=8 => {
                    let hp = scene.feet_of(h);
                    let nearest_scroll = scene
                        .world
                        .scrolls
                        .scrolls
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| {
                            !(s.collected && s.consumable)
                                && s.sprite.is_some_and(|si| !scene.sprites[si].hidden)
                        })
                        .map(|(i, s)| (dist(hp, (s.x as f32, s.y as f32)), i))
                        .min_by(|a, b| a.0.total_cmp(&b.0));
                    let nearest_bonus = scene
                        .world
                        .bonuses
                        .bonuses
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| {
                            !b.collected && b.sprite.is_some_and(|si| !scene.sprites[si].hidden)
                        })
                        .map(|(i, b)| (dist(hp, (b.x as f32, b.y as f32)), i))
                        .min_by(|a, b| a.0.total_cmp(&b.0));
                    let try_scroll = choice == 7 || nearest_bonus.is_none();
                    if try_scroll
                        && let Some((_, si)) = nearest_scroll
                        && scene.order_collect_scroll(h, si)
                    {
                        rep.orders_issued += 1;
                        rep.pickups_issued += 1;
                        tr.last_order_kind = "collect_scroll";
                        tr.active_move_order = false;
                        tr.crouch_expect = None;
                    } else if let Some((_, bi)) = nearest_bonus
                        && scene.order_collect_bonus(h, bi)
                    {
                        rep.orders_issued += 1;
                        rep.pickups_issued += 1;
                        tr.last_order_kind = "collect_bonus";
                        tr.active_move_order = false;
                        tr.crouch_expect = None;
                    }
                }
                // 9: crouch or stand.
                _ => {
                    let want = !scene.crouched(h);
                    let was_moving = scene.sprites[h].motion.as_deref().is_some_and(|m| m.is_moving());
                    let was_transit = scene.sprites[h].motion.as_deref().is_some_and(|m| m.climb.transit.is_some());
                    if scene.order_crouch(h, want).is_ok() {
                        rep.orders_issued += 1;
                        rep.crouches_issued += 1;
                        tr.crouch_expect = Some((want, t));
                        tr.active_move_order = false;
                        tr.log(format!("t={t} crouch({want}) was_moving={was_moving} was_transit={was_transit}"));
                    }
                }
            }
        }
    }

    if let Some(rt) = script.as_ref() {
        rep.diagnostic_count = rt.host.diagnostic_count;
        rep.script_diagnostics = rt.host.diagnostics.clone();
    }
    if let Some(m) = monitor {
        rep.growth = m.finish();
    }
    rep
}

fn load_and_restore(
    gd: &GameData,
    mission: &str,
    decoded: &DecodedSave,
    no_script: bool,
) -> Result<(Scene, Option<ScriptRuntime>, SessionState)> {
    let mut scene_b = Scene::load(gd, mission)?;
    let mut script_b = if no_script {
        None
    } else {
        ScriptRuntime::load(gd, &scene_b)?
    };
    let st_b = decoded.restore(&mut scene_b, script_b.as_mut())?;
    Ok((scene_b, script_b, st_b))
}

fn run_mission_catching_panics(
    gd: &GameData,
    mission: &str,
    seed: u64,
    ticks: u64,
    no_script: bool,
    soak: bool,
) -> MissionReport {
    LAST_PANIC.with(|c| *c.borrow_mut() = None);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_mission(gd, mission, seed, ticks, no_script, soak)
    }));
    match res {
        Ok(rep) => rep,
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic payload".to_string()
            };
            let loc = LAST_PANIC.with(|c| c.borrow_mut().take());
            MissionReport {
                panic: Some(match loc {
                    Some(l) => format!("{l}: {msg}"),
                    None => msg,
                }),
                ..Default::default()
            }
        }
    }
}

/// Load `stem` like the game does for the campaign (team, script linked to the campaign), run it for
/// `ticks` ticks (the epilogue: until its sequences let the victory through) and hand the script's
/// effects back to the campaign. Returns the epilogue length in ticks.
fn campaign_mission(gd: &GameData, flow: &mut GameFlow, stem: &str, ticks: u64) -> std::result::Result<Option<u64>, String> {
    let team = flow.team_for_load(stem);
    let mut scene = Scene::load_with_team(gd, stem, team.as_deref()).map_err(|e| format!("Scene::load: {e:#}"))?;
    if let Some(team) = &team {
        let deployed: Vec<u32> = scene.heroes().iter().filter_map(|&h| pc_index(&scene.sprites[h].label)).collect();
        let on_map = |n: &String| pc_index(n).is_some_and(|p| deployed.iter().any(|&d| d == p || (d <= 1 && p <= 1)));
        if !team.iter().any(on_map) {
            return Err(format!("none of the team {team:?} is on the map (heroes {deployed:?})"));
        }
    }
    let mut rt = ScriptRuntime::load(gd, &scene).map_err(|e| format!("ScriptRuntime::load: {e:#}"))?.ok_or("no script")?;
    rt.popup_auto_close = Some(5);
    flow.link_script(&mut rt);
    rt.start(&scene);
    let epilogue = flow.in_epilogue();
    // Epilogue: at most 10 minutes of game time.
    let limit = if epilogue { 25 * 600 } else { ticks };
    let mut ended = None;
    for t in 1..=limit {
        rhviewer::script::runtime::step_scene(&mut scene, Some(&mut rt), t);
        let _ = scene.drain_action_events();
        while rt.tick <= t {
            rt.tick(&mut scene);
        }
        let _ = rt.host.dialog_boxes.drain(..);
        let _ = rt.take_ui_events();
        let _ = rt.take_sound_events();
        if epilogue && rt.outcome() == Some(Outcome::Victory) && flow.outcome_ready(Some(&rt)) {
            ended = Some(t);
            break;
        }
    }
    if !rt.errors.is_empty() {
        return Err(format!("script errors: {:?}", rt.errors));
    }
    if epilogue && ended.is_none() {
        return Err(format!("the epilogue did not end within {limit} ticks"));
    }
    flow.absorb_script(&mut rt, &scene);
    Ok(ended)
}

fn run_campaign(gd: &GameData, args: &Args, seed: u64) -> bool {
    let template = match Campaign::load(gd, seed as u32) {
        Ok(c) => c,
        Err(e) => {
            println!("[FAIL] campaign: {e:#}");
            return false;
        }
    };
    let mut c = template.clone();
    c.reset((seed as u32).max(1));
    let mut flow = GameFlow::new(Some(c));
    let dir = std::env::temp_dir().join(format!("rhsmoke-campaign-{}-{seed}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        println!("[FAIL] {}: {e}", dir.display());
        return false;
    }
    let opts = WalkOptions { save_dir: Some(dir.clone()), ..Default::default() };
    let ticks = if args.ticks_set { args.ticks } else { 100 };
    let load = !args.no_load;
    let mut loaded = 0usize;
    let mut epilogue_ticks = None;
    let verbose = args.verbose;
    let mut hook = |flow: &mut GameFlow, stem: &str| -> std::result::Result<(), String> {
        if !load {
            return Ok(());
        }
        LAST_PANIC.with(|c| *c.borrow_mut() = None);
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| campaign_mission(gd, flow, stem, ticks)));
        loaded += 1;
        match res {
            Ok(Ok(e)) => {
                if e.is_some() {
                    epilogue_ticks = e;
                }
                if verbose {
                    println!("  loaded {stem}");
                }
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            Err(p) => {
                let msg = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
                Err(format!("PANIC {}: {msg}", LAST_PANIC.with(|c| c.borrow_mut().take()).unwrap_or_default()))
            }
        }
    };
    let r = walk(&mut flow, &template, &opts, &mut hook);
    let _ = std::fs::remove_dir_all(&dir);
    if args.verbose {
        for l in &r.log {
            println!("  {l}");
        }
    }
    let ok = r.issues.is_empty() && r.finished;
    println!(
        "[{}] campaign seed={seed}: {} missions won, {} HQ visits, {} levels loaded, {} retries, {} quit/continue, {} save round trips, cinematics {:?}{}",
        if ok { "OK" } else { "FAIL" },
        r.played.len(),
        r.hq_visits,
        loaded,
        r.retries,
        r.resumes,
        r.saves_checked,
        r.cinematics,
        epilogue_ticks.map_or(String::new(), |t| format!(", epilogue {:.1} s", t as f64 * TICK_SECONDS)),
    );
    let story: Vec<&str> = r.played.iter().filter(|id| !id.starts_with('T') && !(id.starts_with('E') && id.as_str() != "EI" && id.as_str() != "EZ" && id.as_str() != "EY")).map(String::as_str).collect();
    println!("  path: {}", story.join(" → "));
    for i in &r.issues {
        println!("  ISSUE: {i}");
    }
    ok
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let gd = GameData::new(&args.data)?;
    if args.campaign {
        let mut failed = 0;
        for &seed in &args.seeds {
            if !run_campaign(&gd, &args, seed) {
                failed += 1;
            }
        }
        println!("Summary: {} campaign runs, {failed} failed", args.seeds.len());
        if failed > 0 {
            std::process::exit(1);
        }
        return Ok(());
    }
    let missions = if args.missions.is_empty() {
        list_missions(&gd)?
    } else {
        args.missions.clone()
    };

    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        LAST_PANIC.with(|c| *c.borrow_mut() = loc);
        let _ = &prev_hook;
    }));

    if args.abilities {
        if abilities::run(&args.data, &missions, args.verbose)? > 0 {
            std::process::exit(1);
        }
        return Ok(());
    }

    if args.hunt {
        let issues = hunt::run_hunt(&args.data, &missions, args.verbose)?;
        if issues > 0 {
            std::process::exit(1);
        }
        return Ok(());
    }

    if args.soak {
        println!("Soak sample columns: {:?}", soak::METRICS);
    }
    let mut total_runs = 0usize;
    let mut failed_runs = 0usize;
    let mut party_down_runs = 0usize;

    for &seed in &args.seeds {
        println!("=== rhsmoke seed={seed} ticks={} missions={} ===", args.ticks, missions.len());
        for m in &missions {
            total_runs += 1;
            let rep = run_mission_catching_panics(&gd, m, seed, args.ticks, args.no_script, args.soak);
            let status = if rep.has_failure() {
                failed_runs += 1;
                "FAIL"
            } else {
                "OK"
            };
            party_down_runs += usize::from(rep.party_down);
            let outcome_str = match rep.outcome {
                Some((t, _)) if rep.party_down => format!(" outcome=PartyDown@{t}"),
                Some((t, o)) => format!(" outcome={o:?}@{t}"),
                None => String::new(),
            };
            println!(
                "[{status}] {m} (seed={seed}): ticks={} orders={} (move={} act={} pick={} crouch={}) saves={} warn={} err={} diag={} stuck={} savemismatch={}{outcome_str}",
                rep.ticks_run,
                rep.orders_issued,
                rep.moves_issued,
                rep.actions_issued,
                rep.pickups_issued,
                rep.crouches_issued,
                rep.saves_checked,
                rep.warnings.len(),
                rep.script_errors.len(),
                rep.diagnostic_count,
                rep.stuck_events.len(),
                rep.save_mismatches.len(),
            );
            if args.trace {
                for (t, h) in &rep.trace {
                    println!("  {t} {h:016x}");
                }
            }
            if let Some(p) = &rep.panic {
                println!("  PANIC: {p}");
            }
            if let Some(e) = &rep.load_error {
                println!("  LOAD ERROR: {e}");
            }
            for e in &rep.script_errors {
                println!("  SCRIPT ERROR: {e}");
            }
            for s in &rep.growth {
                println!("  SOAK: {s}");
            }
            for s in &rep.stuck_events {
                println!("  STUCK: {s}");
            }
            for s in &rep.save_mismatches {
                println!("  SAVE MISMATCH: {s}");
            }
            if args.verbose {
                for w in &rep.warnings {
                    println!("  WARNING: {w}");
                }
                for d in rep.script_diagnostics.iter().take(10) {
                    println!("  DIAG: {d}");
                }
                if rep.diagnostic_count > 10 {
                    println!("  DIAG: ... ({} total)", rep.diagnostic_count);
                }
            }
        }
    }

    println!("Summary: {total_runs} runs, {failed_runs} failed, {party_down_runs} party-down defeats");
    if failed_runs > 0 {
        std::process::exit(1);
    }
    Ok(())
}
