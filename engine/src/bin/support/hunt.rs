//! Player-expectation bug-hunt harness (`rhsmoke --hunt [--mission M]... [-v]`).
//!
//! For every shipped mission:
//! 1. Warms up past the intro cutscene (`!user_locked`), snapshots `(Scene, ScriptRuntime)` into an
//!    in-memory `DecodedSave`, and runs isolated checks for every visible active enemy soldier:
//!    - `sight`: visible hero placed 40–60 px in front is noticed within ~8 s (200 ticks);
//!    - `punch_ko`: punch from behind knocks him out (unless profile forbids) and he stays lying
//!      down until waking;
//!    - `wake`: after waking he clears script `ko`, unlocks, moves / resumes route, and sees again;
//!    - `tie_loot_carry`: knocked-out guard can be looted (if holding money), tied, carried and
//!      dropped by the heroes allowed to;
//!    - `swordfight`: a melee fight with a sword-capable hero ends within 600 ticks (24 s);
//!    - `return_route`: after spotting a hero and losing sight of all heroes, he returns to
//!      `DEFAULT` within 1800 ticks (72 s).
//! 2. For every reachable door, building door, ladder, stairs, climbing wall, jump, scroll and
//!    bonus pick-up: verifies a capable hero can use/collect it without getting stuck.

use anyhow::Result;
use rhviewer::actions::{Hit, NpcState, Order, ids};
use rhviewer::actions::items::dir_offset;
use rhviewer::ai::{AiEvent, Role, main_state, patrol, sub};
use rhviewer::anim::AnimTable;
use rhviewer::gamedata::GameData;
use rhviewer::nav::{Caps, LinkKind, NavMesh, Vec2};
use rhviewer::save::{DecodedSave, SAVE_VERSION, SaveHeader, SessionState, decode_mission_save, encode_mission_save};
use rhviewer::scene::Scene;
use rhviewer::script::ScriptRuntime;
use rhviewer::ui::Difficulty;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

/// Is the mission script walking or posing hero `h`? Putting a hero somewhere he never stands in
/// play (the H07 arena) can set off a script that takes him over; the check then proves nothing.
fn script_moves(script: &Option<ScriptRuntime>, h: usize) -> bool {
    script.as_ref().is_some_and(|rt| {
        rt.host.world.entity_of_sprite(h).is_some_and(|e| {
            let e = &rt.host.world.entities[e];
            e.scripted || e.moving.is_some()
        })
    })
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn step_one(scene: &mut Scene, script: &mut Option<ScriptRuntime>, tick: u64) {
    rhviewer::script::runtime::step_scene(scene, script.as_mut(), tick);
    let _ = scene.drain_action_events();
    if let Some(rt) = script.as_mut() {
        while rt.tick <= tick {
            rt.tick(scene);
        }
        let _ = rt.host.dialog_boxes.drain(..);
        let _ = rt.take_ui_events();
        let _ = rt.take_sound_events();
        let _ = rt.errors.drain(..);
    }
}

fn snapshot(scene: &Scene, script: Option<&ScriptRuntime>, tick: u64) -> Result<DecodedSave> {
    let hdr = SaveHeader {
        version: SAVE_VERSION,
        mission_name: scene.mission_name.clone(),
        mission_title: scene.mission_name.clone(),
        timestamp_secs: 0,
        sim_tick: tick,
        in_campaign: false,
        difficulty: Difficulty::Medium,
    };
    let bytes = encode_mission_save(&hdr, &SessionState::default(), scene, script)?;
    decode_mission_save(&bytes)
}

fn hero_caps(scene: &Scene, h: usize) -> Caps {
    scene
        .actions
        .heroes
        .get(&h)
        .and_then(|hero| hero.stats.as_ref())
        .map_or(Caps::ALL, |st| Caps::from_skills(&st.skills))
}

fn place_sprite(scene: &mut Scene, si: usize, pos: Vec2, area: usize, layer: u16, dir: u8) {
    let interior = scene.nav.as_ref().is_some_and(|n| n.areas[area].interior);
    let sp = &mut scene.sprites[si];
    if let Some(m) = sp.motion.as_deref_mut() {
        m.pos = pos;
        m.area = Some(area);
        m.layer = layer;
        m.dir = dir & 15;
        m.path.clear();
        m.next = 0;
        m.crouched = false;
        m.climb.transit = None;
        m.climb.shaft = None;
        m.climb.pick = None;
        m.climb.at_link = None;
        m.climb.inside = interior;
        m.climb.vis_change = None;
        sp.pos = m.feet();
        sp.hidden = interior;
    }
}

/// Make a hero standing, visible, idle, non-carrying, non-ambush at `(pos, area, layer)`.
fn place_hero_ready(scene: &mut Scene, script: &mut Option<ScriptRuntime>, h: usize, pos: Vec2, area: usize, layer: u16, dir: u8) {
    scene.order_stop(&[h]);
    if let Some(hero) = scene.actions.heroes.get_mut(&h) {
        hero.carrying = None;
        hero.health = 100;
        hero.ko_meter = 0;
        hero.state = Some(NpcState::Active);
    }
    // Clear crouch / ambush posture / stand anim cleanly.
    let obj_rhs = scene.sprites[h].rhs.clone();
    let obj_idx = scene.sprites[h].object;
    let obj = &obj_rhs.objects[obj_idx];
    let table = AnimTable::new(obj);
    let stand = rhviewer::anim::ids::STAND;
    let grp = table.group(obj, stand, dir & 15).unwrap_or(0);
    if let Some(m) = scene.sprites[h].motion.as_deref_mut() {
        m.anim = stand;
        m.group = grp;
        m.frame = 0;
        m.frame_tick = 0;
        m.crouched = false;
    }
    scene.sprites[h].anim = stand;
    scene.sprites[h].group = grp;
    place_sprite(scene, h, pos, area, layer, dir);
    if let Some(rt) = script.as_mut() {
        rt.player_ordered(h);
        if let Some(e) = rt.host.world.entity_of_sprite(h) {
            rt.host.world.entities[e].pos = pos;
            rt.host.world.entities[e].posture = 1;
            rt.host.world.entities[e].anim = None;
            rt.host.world.entities[e].scripted = false;
        }
    }
}

/// Find a walkable point on `layer` at `distance` (trying several distances & sector offsets) around
/// `origin` along `base_dir` that is not inside a bush.
fn find_spot(
    scene: &Scene,
    origin: Vec2,
    layer: u16,
    base_dir: u8,
    distances: &[f32],
    sector_offsets: &[i8],
    avoid_bush: bool,
) -> Option<(Vec2, usize)> {
    let nav = scene.nav.as_ref()?;
    let half = nav.half;
    for &d in distances {
        for &off in sector_offsets {
            let dir = ((base_dir as i32 + off as i32).rem_euclid(16)) as u8;
            let v = dir_offset(dir, d);
            let p = (origin.0 + v.0, origin.1 + v.1);
        if let Some(area) = nav.locate(p, Some(layer)) {
            if nav.areas[area].layer != layer || nav.areas[area].interior {
                continue;
            }
            if !nav.areas[area].point_free(p, half) {
                continue;
            }
            if avoid_bush && scene.is_in_bush(p, Some(layer)) {
                continue;
            }
            return Some((p, area));
        }
        }
    }
    None
}

#[derive(Debug, Default)]
struct MissionHunt {
    mission: String,
    warmup_tick: u64,
    guards_total: usize,
    guards_checked: usize,
    patrols_checked: usize,
    links_checked: usize,
    pickups_checked: usize,
    issues: Vec<String>,
    notes: BTreeMap<String, usize>,
    verbose_notes: Vec<String>,
}

impl MissionHunt {
    fn note(&mut self, cat: &str, detail: String) {
        *self.notes.entry(cat.to_string()).or_insert(0) += 1;
        self.verbose_notes.push(format!("[{cat}] {detail}"));
    }

    fn issue(&mut self, cat: &str, detail: String) {
        self.issues.push(format!("[{cat}] {detail}"));
    }
}

fn guard_tag(scene: &Scene, script: Option<&ScriptRuntime>, i: usize) -> String {
    let n = &scene.ai.npcs[i];
    let si = n.sprite;
    let sp = &scene.sprites[si];
    let ent = script.and_then(|rt| rt.host.world.entity_of_sprite(si));
    let (ai_locked, q, scripted, trainer) = match (script, ent) {
        (Some(rt), Some(e)) => {
            let en = &rt.host.world.entities[e];
            (en.ai_locked, en.ai_lock_queues, en.scripted, en.combat_trainer)
        }
        _ => (false, false, false, false),
    };
    let act = scene.actions.npcs.get(&si);
    let (arm, rider, ks, kp, hp) = act.map_or((false, false, 0, 0, 0), |a| {
        (a.armoured, a.rider, a.ko_scale, a.ko_period, a.health)
    });
    let mut flags = Vec::new();
    if ai_locked {
        flags.push(if q { "LockAI(1)" } else { "LockAI(0)" });
    }
    if scripted {
        flags.push("scripted");
    }
    if scene.ai.filtered.contains(&si) {
        flags.push("FilterAIEvent");
    }
    if arm {
        flags.push("armoured");
    }
    if rider {
        flags.push("rider");
    }
    if n.ranged {
        flags.push("ranged");
    }
    if trainer {
        flags.push("trainer");
    }
    if n.sub == sub::SCRIPT_DRIVEN {
        flags.push("sub=SCRIPT_DRIVEN");
    }
    format!(
        "npc[{i}] sp={si} e={ent:?} {} (main={} sub={:#x} ks={ks} kp={kp} hp={hp} [{}])",
        sp.label,
        n.main,
        n.sub,
        flags.join(",")
    )
}

fn is_lying_or_down_anim(anim: u16) -> bool {
    matches!(
        anim,
        ids::FALL_KO
            | ids::DEAD_FALL_LIE
            | ids::KNOCKED_FLAT
            | ids::DEAD_HIT_LIE
            | ids::KO_LIE
            | ids::HIT_DEAD
            | ids::HIT_DEAD_CROUCHED
            | ids::GET_UP
            | ids::TIE_UP
            | 41..=51
            | 105..=110
            | ids::HIT_DEAD_BOW..=ids::GET_UP_BOW
            | 125..=132
            | 244..=248
    )
}

fn reachable_areas(nav: &NavMesh, starts: &[usize], caps: Caps) -> HashSet<usize> {
    let mut seen = HashSet::new();
    let mut q = VecDeque::new();
    for &a in starts {
        if a < nav.areas.len() && seen.insert(a) {
            q.push_back(a);
        }
    }
    while let Some(a) = q.pop_front() {
        for (li, l) in nav.links.iter().enumerate() {
            if !caps.allows(l.kind) || !nav.is_link_open(li, caps.user) {
                continue;
            }
            if l.a.area == a && caps.can_enter(l, 0) && seen.insert(l.b.area) {
                q.push_back(l.b.area);
            }
            if l.b.area == a && caps.can_enter(l, 1) && seen.insert(l.a.area) {
                q.push_back(l.a.area);
            }
        }
    }
    seen
}

fn hunt_mission(gd: &GameData, mission: &str) -> MissionHunt {
    let mut rep = MissionHunt { mission: mission.to_string(), ..Default::default() };
    let mut scene = match Scene::load(gd, mission) {
        Ok(s) => s,
        Err(e) => {
            rep.issue("load", format!("{e:#}"));
            return rep;
        }
    };
    let mut script = match ScriptRuntime::load(gd, &scene) {
        Ok(s) => s,
        Err(e) => {
            rep.issue("script_load", format!("{e:#}"));
            return rep;
        }
    };
    if let Some(rt) = script.as_mut() {
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        rt.apply(&mut scene);
    }
    // Warm up past intro cutscene (`!user_locked` and no scripted hero walk for 20 consecutive ticks, min tick 40, max 1200).
    let mut tick = 0u64;
    let mut unlocked_streak = 0u64;
    while tick < 1200 {
        tick += 1;
        step_one(&mut scene, &mut script, tick);
        let locked = script.as_ref().is_some_and(|rt| {
            rt.host.user_locked
                || rt.host.world.pcs.iter().any(|&pe| {
                    let e = &rt.host.world.entities[pe];
                    e.present() && (e.moving.is_some() || e.scripted)
                })
        });
        if !locked {
            unlocked_streak += 1;
            if tick >= 40 && unlocked_streak >= 20 {
                break;
            }
        } else {
            unlocked_streak = 0;
        }
    }
    rep.warmup_tick = tick;

    let heroes_init: Vec<usize> = scene
        .heroes()
        .into_iter()
        .filter(|&h| !scene.sprites[h].hidden && !scene.hero_down(h) && scene.sprites[h].motion.is_some())
        .collect();
    if heroes_init.is_empty() {
        rep.note("no_playable_heroes", format!("tick={tick} (cutscene/outro)"));
        return rep;
    }

    let snap = match snapshot(&scene, script.as_ref(), tick) {
        Ok(s) => s,
        Err(e) => {
            rep.issue("snapshot", format!("{e:#}"));
            return rep;
        }
    };

    // Collect enemy guards visible and active at warmup.
    let guards: Vec<usize> = (0..scene.ai.npcs.len())
        .filter(|&i| {
            let n = &scene.ai.npcs[i];
            let si = n.sprite;
            n.role == Role::Guard
                && !scene.sprites[si].hidden
                && !scene.npc_disabled(si)
                && scene.sprites[si].motion.as_deref().is_some_and(|m| !m.climb.inside)
        })
        .collect();
    rep.guards_total = guards.len();

    // Helper: pick a hero for a given predicate from snapshot state.
    let pick_visible_hero = |s: &Scene| -> Option<usize> {
        s.heroes().into_iter().find(|&h| {
            !s.sprites[h].hidden
                && !s.hero_down(h)
                && !s.ai.is_invisible(h)
                && !s.is_disguised(h)
                && s.sprites[h].motion.is_some()
        })
    };

    let only_npc: Option<usize> = std::env::var("HUNT_NPC").ok().and_then(|s| s.parse().ok());
    for &i in &guards {
        if only_npc.is_some_and(|want| want != i) {
            continue;
        }
        let trace = only_npc.is_some();
        rep.guards_checked += 1;
        // Restore base snapshot before inspecting guard `i`.
        let _ = snap.restore(&mut scene, script.as_mut());
        let si = scene.ai.npcs[i].sprite;
        let gtag = guard_tag(&scene, script.as_ref(), i);
        let ent = script.as_ref().and_then(|rt| rt.host.world.entity_of_sprite(si));
        let (orig_ai_locked, orig_lock_queues, orig_trainer) = match (script.as_ref(), ent) {
            (Some(rt), Some(e)) => {
                let en = &rt.host.world.entities[e];
                (en.ai_locked, en.ai_lock_queues, en.combat_trainer)
            }
            _ => (false, false, false),
        };
        let orig_armoured = scene.actions.npcs.get(&si).is_some_and(|a| a.armoured);
        let orig_rider = scene.actions.npcs.get(&si).is_some_and(|a| a.rider);
        let orig_ko_period = scene.actions.npcs.get(&si).map_or(25, |a| a.ko_period);
        let orig_money = scene.actions.npcs.get(&si).map_or(0, |a| a.money);
        let orig_sub = scene.ai.npcs[i].sub;

        // ------------------------------------------------------------
        // 1) SIGHT + RETURN TO ROUTE
        // ------------------------------------------------------------
        let mut saw_hero = false;
        if let Some(h) = pick_visible_hero(&scene) {
            let (gp, gdir, glayer) = {
                let m = scene.sprites[si].motion.as_deref().unwrap();
                (m.pos, m.dir, m.layer)
            };
            // Try 45..60 px directly in front (and ±1..2 sectors / 35 px if wall right in front).
            let spot = find_spot(&scene, gp, glayer, gdir, &[45.0, 55.0, 40.0, 60.0, 32.0], &[0, 1, -1, 2, -2], true);
            if let Some((hp, harea)) = spot {
                place_hero_ready(&mut scene, &mut script, h, hp, harea, glayer, (gdir + 8) & 15);
                let vis0 = scene.ai.visibility(&scene, i, h);
                if vis0 <= 0.0 {
                    // Check if blocked by a sight obstacle / prism right in front (e.g. facing a wall).
                    rep.note("sight_blocked_start", format!("{gtag} vis0=0 at ({:.0},{:.0}) from ({:.0},{:.0}) dir={gdir}", hp.0, hp.1, gp.0, gp.1));
                } else {
                    let mut t = tick;
                    let mut detected = false;
                    let mut max_meter = 0.0f32;
                    let mut ever_lost_sight = false;
                    let mut turned_away = false;
                    // Ticks with the hero in view, and those of them as an unrevealed silhouette.
                    let (mut seen_for, mut shadow_for) = (0u32, 0u32);
                    for step in 0..200 {
                        t += 1;
                        if let Some(hero) = scene.actions.heroes.get_mut(&h) {
                            hero.health = 100;
                            hero.ko_meter = 0;
                        }
                        step_one(&mut scene, &mut script, t);
                        let vis_now = scene.ai.visibility(&scene, i, h);
                        if vis_now <= 0.0 {
                            ever_lost_sight = true;
                        } else {
                            seen_for += 1;
                            shadow_for += u32::from(scene.is_blipped(si));
                        }
                        let cur_dir = scene.sprites[si].motion.as_deref().map_or(gdir, |m| m.dir);
                        if cur_dir != gdir {
                            turned_away = true;
                        }
                        let n = &scene.ai.npcs[i];
                        if trace && (step < 10 || step % 25 == 0) {
                            eprintln!("  sight t+{step}: vis={:.2} meter={:.1} main={} sub={:#x} locks={} gdir={} gpos={:?}",
                                vis_now, n.meter, n.main, n.sub, n.locks,
                                cur_dir, scene.feet_of(si));
                        }
                        max_meter = max_meter.max(n.meter);
                        let ev_det = scene.ai.events.iter().any(|e| matches!(e, AiEvent::Detected { npc, .. } if *npc == i));
                        if n.main >= main_state::ATTACKING || ev_det {
                            detected = true;
                            break;
                        }
                    }
                    saw_hero = detected;
                    if !detected {
                        let n = &scene.ai.npcs[i];
                        if orig_ai_locked {
                            rep.note(
                                if orig_lock_queues { "sight_lock_queue" } else { "sight_lock_drop" },
                                format!("{gtag} vis0={vis0:.2} max_meter={max_meter:.0} end_main={} end_sub={:#x}", n.main, n.sub),
                            );
                        } else if scene.ai.filtered.contains(&si) {
                            rep.note(
                                "sight_filtered",
                                format!("{gtag} vis0={vis0:.2} max_meter={max_meter:.0} end_main={} end_sub={:#x}", n.main, n.sub),
                            );
                        } else {
                            let (gp_end, gdir_end) = scene.sprites[si]
                                .motion
                                .as_deref()
                                .map_or(((0.0, 0.0), 0), |m| (m.pos, m.dir));
                            let moved = dist(gp, gp_end);
                            if max_meter >= 400.0 && ever_lost_sight && (moved > 30.0 || turned_away) {
                                rep.note(
                                    "sight_patrol_passed",
                                    format!("{gtag} vis0={vis0:.2} max_meter={max_meter:.0} moved={moved:.0}px dir={gdir}->{gdir_end}"),
                                );
                            } else if seen_for < 16 {
                                // He walked on or turned: too short to notice anybody, and a silhouette
                                // is revealed only every 16 ticks.
                                rep.note("sight_too_brief", format!("{gtag} seen_for={seen_for} shadow_for={shadow_for} moved={moved:.0}px"));
                            } else {
                                rep.issue(
                                    "sight",
                                    format!(
                                        "{gtag} NOT noticed in 200t! vis0={vis0:.2} max_meter={max_meter:.0} end_main={} end_sub={:#x} locks={} seen_for={seen_for} shadow_for={shadow_for} moved={moved:.0}px dir={gdir}->{gdir_end}",
                                        n.main, n.sub, n.locks
                                    ),
                                );
                            }
                        }
                    } else if !orig_ai_locked {
                        // ------------------------------------------------------------
                        // 6) RETURN TO ROUTE after losing all heroes (hide heroes & friendlies in BOTH scene and script!)
                        // ------------------------------------------------------------
                        for &hh in &scene.heroes() {
                            scene.sprites[hh].hidden = true;
                            scene.ai.set_invisible(hh, true);
                            if let Some(rt) = script.as_mut()
                                && let Some(e) = rt.host.world.entity_of_sprite(hh)
                            {
                                rt.host.world.entities[e].invisible = true;
                                rt.host.world.entities[e].active = false;
                            }
                        }
                        for other in &scene.ai.npcs {
                            if other.role == Role::Friendly {
                                let os = other.sprite;
                                scene.sprites[os].hidden = true;
                                if let Some(rt) = script.as_mut()
                                    && let Some(e) = rt.host.world.entity_of_sprite(os)
                                {
                                    rt.host.world.entities[e].active = false;
                                }
                            }
                        }
                        // Also hide other enemy guards so multi-guard searches / radio don't drag out 3000t.
                        for j in 0..scene.ai.npcs.len() {
                            if j != i {
                                let os = scene.ai.npcs[j].sprite;
                                scene.sprites[os].hidden = true;
                                if let Some(rt) = script.as_mut()
                                    && let Some(e) = rt.host.world.entity_of_sprite(os)
                                {
                                    rt.host.world.entities[e].active = false;
                                }
                            }
                        }
                        let mut returned = false;
                        let mut stuck_at: Option<u64> = None;
                        let mut last_progress = (
                            scene.ai.npcs[i].main,
                            scene.ai.npcs[i].sub,
                            scene.ai.seek_queue.get(&si).map_or(0, |q| q.len()),
                            scene.feet_of(si),
                        );
                        let mut stagnant = 0u64;
                        let mut t2 = t;
                        let limit = if trace { 12000 } else { 9000 };
                        for _ in 0..limit {
                            t2 += 1;
                            step_one(&mut scene, &mut script, t2);
                            if scene.npc_disabled(si) || scene.sprites[si].hidden {
                                returned = true;
                                break;
                            }
                            let n = &scene.ai.npcs[i];
                            if n.main == main_state::DEFAULT {
                                returned = true;
                                break;
                            }
                            let cur = (n.main, n.sub, scene.ai.seek_queue.get(&si).map_or(0, |q| q.len()), scene.feet_of(si));
                            if cur.0 != last_progress.0
                                || cur.1 != last_progress.1
                                || cur.2 != last_progress.2
                                || dist(cur.3, last_progress.3) > 4.0
                            {
                                last_progress = cur;
                                stagnant = 0;
                            } else {
                                stagnant += 1;
                                if stagnant > 350 {
                                    stuck_at = Some(t2 - t);
                                    break;
                                }
                            }
                        }
                        if !returned {
                            let n = &scene.ai.npcs[i];
                            let sq = scene.ai.seek_queue.get(&si).map_or(0, |q| q.len());
                            rep.issue(
                                "return_route",
                                format!(
                                    "{gtag} did NOT return to DEFAULT (stuck_at={stuck_at:?} sq={sq}): main={} sub={:#x} lost={} target={:?} goal={:?} pos={:?}",
                                    n.main,
                                    n.sub,
                                    n.lost,
                                    n.target,
                                    n.goal,
                                    scene.feet_of(si)
                                ),
                            );
                        }
                    }
                }
            } else {
                rep.note("sight_no_front_spot", gtag.clone());
            }
        } else {
            rep.note("sight_all_heroes_invisible", gtag.clone());
        }

        // ------------------------------------------------------------
        // 2) PUNCH FROM BEHIND + STAYS DOWN + 3) WAKE UP (MOVES & SEES AGAIN)
        // ------------------------------------------------------------
        let _ = snap.restore(&mut scene, script.as_mut());
        let punch_hero = scene
            .heroes()
            .into_iter()
            .find(|&h| !scene.sprites[h].hidden && !scene.hero_down(h) && scene.can_order(h, Order::Punch, si).is_ok());
        if let Some(h) = punch_hero {
            let (gp, gdir, glayer) = {
                let m = scene.sprites[si].motion.as_deref().unwrap();
                (m.pos, m.dir, m.layer)
            };
            let back_dir = (gdir + 8) & 15;
            if let Some((hp, harea)) = find_spot(&scene, gp, glayer, back_dir, &[26.0, 32.0, 20.0, 38.0], &[0, 1, -1, 2, -2, 4, -4, 8], false) {
                // Keep other NPCs out of the way in BOTH scene and script so they don't interrupt punch/wake.
                for j in 0..scene.ai.npcs.len() {
                    if j != i {
                        let os = scene.ai.npcs[j].sprite;
                        scene.sprites[os].hidden = true;
                        if let Some(rt) = script.as_mut()
                            && let Some(e) = rt.host.world.entity_of_sprite(os)
                        {
                            rt.host.world.entities[e].active = false;
                        }
                    }
                }
                place_hero_ready(&mut scene, &mut script, h, hp, harea, glayer, gdir);
                let mut t = tick;
                let mut ko_achieved = false;
                let mut died = false;
                let mut taken = false;
                for attempt in 0..3 {
                    if attempt > 0 {
                        // Re-position next to guard if he walked away between punches.
                        let (gp2, gd2, gl2) = {
                            let m = scene.sprites[si].motion.as_deref().unwrap();
                            (m.pos, m.dir, m.layer)
                        };
                        if let Some((hp2, ha2)) = find_spot(&scene, gp2, gl2, (gd2 + 8) & 15, &[26.0, 32.0], &[0, 2, -2, 4, -4], false) {
                            place_hero_ready(&mut scene, &mut script, h, hp2, ha2, gl2, gd2);
                        }
                    }
                    let _ = scene.order_action(h, Order::Punch, si);
                    if trace {
                        let s = &scene.sprites[h];
                        let obj = s.object();
                        let a = obj.anchor;
                        let lens: Vec<(usize, f32, f32)> = (0..16)
                            .filter_map(|d| {
                                let g = obj.group_for(ids::PUNCH, d)?;
                                let d2 = ((g.point.0 - a.0) as f32).hypot((g.point.1 - a.1) as f32);
                                let dg = ((g.point.0 - a.0) as f32).hypot(((g.point.1 - a.1) as f32) * 1.743);
                                Some((d, d2, dg))
                            })
                            .collect();
                        eprintln!("  punch_points {}: anchor={:?} lens(dir,2d,gnd)={:?}", s.label, a, &lens[..lens.len().min(6)]);
                    }
                    for step in 0..80 {
                        t += 1;
                        if let Some(hero) = scene.actions.heroes.get_mut(&h) {
                            hero.health = 100;
                            hero.ko_meter = 0;
                        }
                        step_one(&mut scene, &mut script, t);
                        taken |= script_moves(&script, h);
                        if trace && (step < 15 || step % 15 == 0) {
                            let d2 = dist(scene.feet_of(h), scene.feet_of(si));
                            let hm = scene.sprites[h].motion.as_deref().unwrap();
                            let gm = scene.sprites[si].motion.as_deref().unwrap();
                            eprintln!("  punch a={attempt} t+{step}: d2={d2:.1} h={:?} ha={} hrun={} | g={:?} ga={} gdir={} ko={}",
                                hm.pos, scene.sprites[h].anim, hm.running, gm.pos, scene.sprites[si].anim, gm.dir,
                                scene.actions.npcs.get(&si).map_or(0, |a| a.ko_meter));
                        }
                        match scene.npc_state(si) {
                            Some(NpcState::KnockedOut { .. }) => {
                                ko_achieved = true;
                                break;
                            }
                            Some(NpcState::Dead) => {
                                died = true;
                                break;
                            }
                            _ => {}
                        }
                    }
                    if ko_achieved || died {
                        break;
                    }
                }
                if !ko_achieved && !died {
                    let ko_m = scene.actions.npcs.get(&si).map_or(0, |a| a.ko_meter);
                    if orig_trainer || scene.actions.invulnerable.contains(&si) {
                        rep.note("punch_invulnerable", format!("{gtag} ko_meter={ko_m}"));
                    } else if taken {
                        rep.note("punch_script_moved_hero", format!("{gtag} hero={} ko_meter={ko_m}", scene.sprites[h].label));
                    } else if ko_m > 0 && scene.ai.npcs[i].main == main_state::ATTACKING {
                        // Punches landed but he took them and fights back (a tough guard walking away).
                        rep.note("punch_landed_guard_fights_back", format!("{gtag} ko_meter={ko_m}"));
                    } else {
                        rep.issue(
                            "punch_ko",
                            format!("{gtag} did NOT KO after 3 punches! ko_meter={ko_m} anim={} hero_anim={}", scene.sprites[si].anim, scene.sprites[h].anim),
                        );
                    }
                } else if ko_achieved {
                    // Hide all heroes in both scene & script so guard stays undisturbed while we check he stays lying down.
                    for &hh in &scene.heroes() {
                        scene.sprites[hh].hidden = true;
                        if let Some(rt) = script.as_mut()
                            && let Some(e) = rt.host.world.entity_of_sprite(hh)
                        {
                            rt.host.world.entities[e].active = false;
                        }
                    }
                    let mut stood_up: Option<(u64, u16)> = None;
                    for _ in 0..60 {
                        t += 1;
                        step_one(&mut scene, &mut script, t);
                        if matches!(scene.npc_state(si), Some(NpcState::KnockedOut { .. })) {
                            let anim = scene.sprites[si].anim;
                            if !is_lying_or_down_anim(anim) {
                                stood_up = Some((t, anim));
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    if let Some((st, anim)) = stood_up {
                        rep.issue("stays_down", format!("{gtag} stood up while KnockedOut at tick {st} anim={anim}"));
                    }
                    // 3) WAKE UP check (if ko_period > 0 and still KnockedOut)
                    if orig_ko_period > 0 && matches!(scene.npc_state(si), Some(NpcState::KnockedOut { .. })) {
                        if let Some(a) = scene.actions.npcs.get_mut(&si) {
                            a.ko_meter = 31;
                            a.ko_countdown = 1;
                        }
                        let mut woke = false;
                        for _ in 0..140 {
                            t += 1;
                            step_one(&mut scene, &mut script, t);
                            if matches!(scene.npc_state(si), Some(NpcState::Active))
                                && !scene.npc_busy(si)
                                && !scene.npc_disabled(si)
                            {
                                woke = true;
                                break;
                            }
                        }
                        if !woke {
                            rep.issue(
                                "wake",
                                format!(
                                    "{gtag} did NOT wake cleanly! state={:?} busy={} disabled={} anim={}",
                                    scene.npc_state(si),
                                    scene.npc_busy(si),
                                    scene.npc_disabled(si),
                                    scene.sprites[si].anim
                                ),
                            );
                        } else {
                            let script_ko = ent.and_then(|e| script.as_ref().map(|rt| rt.host.world.entities[e].ko)).unwrap_or(false);
                            if script_ko {
                                rep.issue("wake_script_ko", format!("{gtag} script e.ko still true after waking"));
                            }
                            let now_scripted = ent.and_then(|e| script.as_ref().map(|rt| rt.host.world.entities[e].scripted && !rt.host.world.entities[e].ai_locked)).unwrap_or(false);
                            if !orig_ai_locked && scene.ai.is_locked(si) && !now_scripted {
                                if orig_sub == sub::SCRIPT_DRIVEN {
                                    rep.note(
                                        "wake_locked_script_driven",
                                        format!("{gtag} AI held by script after waking (locks={})", scene.ai.npcs[i].locks),
                                    );
                                } else {
                                    rep.issue(
                                        "wake_locked",
                                        format!("{gtag} AI still locked after waking (locks={})", scene.ai.npcs[i].locks),
                                    );
                                }
                            }
                            // Check he sees again after waking (if he saw before!).
                            if saw_hero {
                                // Let him finish turning to his resumed facing / route for 10 ticks.
                                for _ in 0..10 {
                                    t += 1;
                                    step_one(&mut scene, &mut script, t);
                                }
                                // If a posted guard (e.g. patrol man whose chief is hidden above) is
                                // walking back to his home post, let him arrive and face post first.
                                for _ in 0..200 {
                                    if !(scene.ai.npcs[i].sub == sub::GOTOROUTE && scene.ai.npcs[i].posted) {
                                        break;
                                    }
                                    t += 1;
                                    step_one(&mut scene, &mut script, t);
                                }
                                scene.sprites[h].hidden = false;
                                if let Some(rt) = script.as_mut()
                                    && let Some(e) = rt.host.world.entity_of_sprite(h)
                                {
                                    rt.host.world.entities[e].active = true;
                                }
                                let (gp2, gd2, gl2) = {
                                    let m = scene.sprites[si].motion.as_deref().unwrap();
                                    (m.pos, m.dir, m.layer)
                                };
                                if let Some((hp2, ha2)) = find_spot(&scene, gp2, gl2, gd2, &[45.0, 55.0, 35.0], &[0, 1, -1, 2, -2], true) {
                                    place_hero_ready(&mut scene, &mut script, h, hp2, ha2, gl2, (gd2 + 8) & 15);
                                    let vis2 = scene.ai.visibility(&scene, i, h);
                                    if vis2 > 0.0 {
                                        let mut saw_again = false;
                                        let mut taken = false;
                                        let mut max_m2 = 0.0f32;
                                        let mut ever_lost_sight2 = false;
                                        let mut turned_away2 = false;
                                        for step in 0..200 {
                                            t += 1;
                                            if let Some(hero) = scene.actions.heroes.get_mut(&h) {
                                                hero.health = 100;
                                                hero.ko_meter = 0;
                                            }
                                            step_one(&mut scene, &mut script, t);
                                            taken |= script_moves(&script, h);
                                            let vis_now = scene.ai.visibility(&scene, i, h);
                                            if vis_now <= 0.0 {
                                                ever_lost_sight2 = true;
                                            }
                                            let cur_dir = scene.sprites[si].motion.as_deref().map_or(gd2, |m| m.dir);
                                            if cur_dir != gd2 {
                                                turned_away2 = true;
                                            }
                                            if trace && (step < 10 || step % 25 == 0) {
                                                let n = &scene.ai.npcs[i];
                                                let hm = scene.sprites[h].motion.as_deref().unwrap();
                                                let gm = scene.sprites[si].motion.as_deref().unwrap();
                                                eprintln!("  wake_sees t+{step}: vis={:.2} meter={:.1} main={} sub={:#x} locks={} gpos={:?} gdir={} hpos={:?} h_hid={} h_invis={} h_crouch={}",
                                                    vis_now, n.meter, n.main, n.sub, n.locks,
                                                    gm.pos, gm.dir, hm.pos, scene.sprites[h].hidden, scene.ai.is_invisible(h), hm.crouched);
                                            }
                                            max_m2 = max_m2.max(scene.ai.npcs[i].meter);
                                            if scene.ai.npcs[i].main >= main_state::ATTACKING {
                                                saw_again = true;
                                                break;
                                            }
                                        }
                                        if !saw_again {
                                            let n = &scene.ai.npcs[i];
                                            let (gp_end, gd_end) = scene.sprites[si].motion.as_deref().map_or(((0.0, 0.0), 0), |m| (m.pos, m.dir));
                                            let moved = dist(gp2, gp_end);
                                            if taken {
                                                rep.note("wake_sees_script_moved_hero", gtag.clone());
                                            } else if max_m2 >= 400.0 && ever_lost_sight2 && (moved > 30.0 || turned_away2) {
                                                rep.note(
                                                    "wake_sees_patrol_passed",
                                                    format!("{gtag} vis2={vis2:.2} max_m={max_m2:.0} moved={moved:.0}px dir={gd2}->{gd_end}"),
                                                );
                                            } else {
                                                rep.issue(
                                                    "wake_sees",
                                                    format!(
                                                        "{gtag} did NOT see hero after waking! vis2={vis2:.2} max_m={max_m2:.0} main={} sub={:#x} locks={} moved={moved:.0}px dir={gd2}->{gd_end}",
                                                        n.main, n.sub, n.locks
                                                    ),
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                rep.note("punch_no_spot", gtag.clone());
            }
        } else if orig_rider || orig_armoured {
            rep.note(if orig_rider { "punch_rider" } else { "punch_armoured" }, gtag.clone());
        } else {
            let reason = scene
                .heroes()
                .into_iter()
                .filter_map(|h| scene.can_order(h, Order::Punch, si).err())
                .next()
                .unwrap_or("no hero");
            rep.note("punch_no_hero", format!("{gtag} ({reason})"));
        }

        // ------------------------------------------------------------
        // 4) TIE / LOOT / CARRY (on knocked-out guard)
        // ------------------------------------------------------------
        if !orig_rider && !orig_armoured && !orig_trainer {
            let _ = snap.restore(&mut scene, script.as_mut());
            // Hide other NPCs BEFORE knocking out `si` so no comrade sees the body and starts waking him!
            scene.ai.perception = false;
            for j in 0..scene.ai.npcs.len() {
                if j != i {
                    let os = scene.ai.npcs[j].sprite;
                    scene.sprites[os].hidden = true;
                    if let Some(rt) = script.as_mut()
                        && let Some(e) = rt.host.world.entity_of_sprite(os)
                    {
                        rt.host.world.entities[e].active = false;
                    }
                }
            }
            // Knock guard out directly so we test tie/loot/carry even in missions without a puncher.
            scene.on_npc_hit(si, None, Hit { health: 0, ko: 300 });
            let mut t = tick;
            for _ in 0..30 {
                t += 1;
                step_one(&mut scene, &mut script, t);
                if matches!(scene.npc_state(si), Some(NpcState::KnockedOut { .. })) && !scene.npc_busy(si) {
                    break;
                }
            }
            if matches!(scene.npc_state(si), Some(NpcState::KnockedOut { .. })) {
                let (gp, glayer) = {
                    let m = scene.sprites[si].motion.as_deref().unwrap();
                    (m.pos, m.layer)
                };
                // 4a) Loot
                if orig_money > 0
                    && let Some(h) = scene.heroes().into_iter().find(|&h| {
                        !scene.sprites[h].hidden && !scene.hero_down(h) && scene.can_order(h, Order::Search, si).is_ok()
                    })
                    && let Some((hp, ha)) = find_spot(&scene, gp, glayer, 0, &[30.0, 22.0, 38.0], &[0, 2, 4, 6, 8, 10, 12, 14], false)
                {
                    place_hero_ready(&mut scene, &mut script, h, hp, ha, glayer, 0);
                    if scene.order_action(h, Order::Search, si).is_ok() {
                        for _ in 0..120 {
                            t += 1;
                            step_one(&mut scene, &mut script, t);
                            if scene.actions.npcs.get(&si).is_some_and(|a| a.money == 0) {
                                break;
                            }
                        }
                        if scene.actions.npcs.get(&si).is_some_and(|a| a.money > 0) {
                            let hpos = scene.feet_of(h);
                            let gpos = scene.feet_of(si);
                            let harea = scene.sprites[h].motion.as_deref().and_then(|m| m.area);
                            let garea = scene.sprites[si].motion.as_deref().and_then(|m| m.area);
                            rep.issue(
                                "loot",
                                format!(
                                    "{gtag} money={} not looted in 120t (h_area={harea:?} g_area={garea:?} dist={:.1} h_anim={} g_anim={})",
                                    scene.actions.npcs[&si].money,
                                    dist(hpos, gpos),
                                    scene.sprites[h].anim,
                                    scene.sprites[si].anim
                                ),
                            );
                        }
                    }
                }
                // 4b) Carry & drop
                if let Some(h) = scene.heroes().into_iter().find(|&h| {
                    !scene.sprites[h].hidden && !scene.hero_down(h) && scene.can_order(h, Order::Carry, si).is_ok()
                }) && let Some((hp, ha)) = find_spot(&scene, gp, glayer, 0, &[30.0, 22.0, 38.0], &[0, 2, 4, 6, 8, 10, 12, 14], false)
                {
                    place_hero_ready(&mut scene, &mut script, h, hp, ha, glayer, 0);
                    if scene.order_action(h, Order::Carry, si).is_ok() {
                        let mut carried = false;
                        for _ in 0..120 {
                            t += 1;
                            step_one(&mut scene, &mut script, t);
                            if scene.actions.heroes.get(&h).is_some_and(|a| a.carrying == Some(si)) {
                                carried = true;
                                break;
                            }
                        }
                        if !carried {
                            rep.issue("carry", format!("{gtag} not picked up by {} in 120t", scene.sprites[h].label));
                        } else {
                            let _ = scene.order_drop(h);
                            let mut dropped = false;
                            for _ in 0..100 {
                                t += 1;
                                step_one(&mut scene, &mut script, t);
                                if scene.actions.heroes.get(&h).is_some_and(|a| a.carrying.is_none())
                                    && scene.actions.npcs.get(&si).is_some_and(|a| a.carried_by.is_none())
                                {
                                    dropped = true;
                                    break;
                                }
                            }
                            if !dropped {
                                rep.issue("drop", format!("{gtag} not dropped cleanly by {} in 100t", scene.sprites[h].label));
                            }
                        }
                    }
                }
                // 4c) Tie
                if matches!(scene.npc_state(si), Some(NpcState::KnockedOut { .. }))
                    && let Some(h) = scene.heroes().into_iter().find(|&h| {
                        !scene.sprites[h].hidden && !scene.hero_down(h) && scene.can_order(h, Order::Tie, si).is_ok()
                    })
                {
                    let (gp2, gl2) = {
                        let m = scene.sprites[si].motion.as_deref().unwrap();
                        (m.pos, m.layer)
                    };
                    if let Some((hp, ha)) = find_spot(&scene, gp2, gl2, 0, &[30.0, 22.0, 38.0], &[0, 2, 4, 6, 8, 10, 12, 14], false) {
                        place_hero_ready(&mut scene, &mut script, h, hp, ha, gl2, 0);
                        if trace {
                            let gm = scene.sprites[si].motion.as_deref().unwrap();
                            let hm = scene.sprites[h].motion.as_deref().unwrap();
                            eprintln!("TRACE tie start: h={} hpos={:?} harea={:?} hlayer={} | gpos={:?} garea={:?} glayer={} ganim={} g_ent_pos={:?}",
                                scene.sprites[h].label, hm.pos, hm.area, hm.layer, gm.pos, gm.area, gm.layer, scene.sprites[si].anim,
                                script.as_ref().and_then(|rt| rt.host.world.entity_of_sprite(si).map(|e| rt.host.world.entities[e].pos)));
                        }
                        if scene.order_action(h, Order::Tie, si).is_ok() {
                            let mut tied = false;
                            let mut taken = false;
                            for step in 0..120 {
                                t += 1;
                                step_one(&mut scene, &mut script, t);
                                taken |= script_moves(&script, h);
                                if trace && (step < 10 || step % 20 == 0) {
                                    let gm = scene.sprites[si].motion.as_deref().unwrap();
                                    let hm = scene.sprites[h].motion.as_deref().unwrap();
                                    eprintln!("  tie t+{step}: hpos={:?} harea={:?} hlayer={} hanim={} path={:?} | gpos={:?} garea={:?} ganim={} gstate={:?}",
                                        hm.pos, hm.area, hm.layer, scene.sprites[h].anim, hm.path.last().map(|p| (p.area, p.pos)),
                                        gm.pos, gm.area, scene.sprites[si].anim, scene.npc_state(si));
                                }
                                if scene.actions.npcs.get(&si).is_some_and(|a| a.tied) {
                                    tied = true;
                                    break;
                                }
                            }
                            if !tied {
                                if taken {
                                    rep.note("tie_script_moved_hero", format!("{gtag} hero={}", scene.sprites[h].label));
                                } else {
                                    let hpos = scene.feet_of(h);
                                    let gpos = scene.feet_of(si);
                                    let harea = scene.sprites[h].motion.as_deref().and_then(|m| m.area);
                                    let garea = scene.sprites[si].motion.as_deref().and_then(|m| m.area);
                                    rep.issue(
                                        "tie",
                                        format!(
                                            "{gtag} not tied by {} in 120t (h_area={harea:?} g_area={garea:?} dist={:.1} h_anim={} g_anim={})",
                                            scene.sprites[h].label,
                                            dist(hpos, gpos),
                                            scene.sprites[h].anim,
                                            scene.sprites[si].anim
                                        ),
                                    );
                                }
                            } else {
                                // Fast-forward KO meter -> tied guard must NOT wake up!
                                if let Some(a) = scene.actions.npcs.get_mut(&si) {
                                    a.ko_meter = 31;
                                    a.ko_countdown = 1;
                                }
                                for _ in 0..40 {
                                    t += 1;
                                    step_one(&mut scene, &mut script, t);
                                }
                                if !matches!(scene.npc_state(si), Some(NpcState::KnockedOut { .. })) {
                                    rep.issue("tie_woke", format!("{gtag} woke up while tied!"));
                                }
                            }
                        }
                    }
                }
            }
        }

        // ------------------------------------------------------------
        // 5) SWORD FIGHT ENDS
        // ------------------------------------------------------------
        let _ = snap.restore(&mut scene, script.as_mut());
        let sword_hero = scene
            .heroes()
            .into_iter()
            .find(|&h| !scene.sprites[h].hidden && !scene.hero_down(h) && scene.can_order(h, Order::Sword, si).is_ok());
        if let Some(h) = sword_hero {
            let (gp, gdir, glayer) = {
                let m = scene.sprites[si].motion.as_deref().unwrap();
                (m.pos, m.dir, m.layer)
            };
            if let Some((hp, ha)) = find_spot(&scene, gp, glayer, gdir, &[42.0, 35.0, 52.0], &[0, 2, -2, 4, -4, 8], false) {
                for j in 0..scene.ai.npcs.len() {
                    if j != i {
                        let os = scene.ai.npcs[j].sprite;
                        scene.sprites[os].hidden = true;
                        if let Some(rt) = script.as_mut()
                            && let Some(e) = rt.host.world.entity_of_sprite(os)
                        {
                            rt.host.world.entities[e].active = false;
                        }
                    }
                }
                place_hero_ready(&mut scene, &mut script, h, hp, ha, glayer, (gdir + 8) & 15);
                if let Some(m) = scene.sprites[h].motion.as_deref_mut() {
                    m.running = true;
                }
                let _ = scene.order_action(h, Order::Sword, si);
                let mut t = tick;
                let mut ended = false;
                let mut taken = false;
                for step in 0..600 {
                    t += 1;
                    step_one(&mut scene, &mut script, t);
                    taken |= script_moves(&script, h);
                    if trace && (step < 10 || step % 60 == 0) {
                        let ghp = scene.actions.npcs.get(&si).map_or(0, |a| a.health);
                        let hhp = scene.actions.heroes.get(&h).map_or(0, |a| a.health);
                        eprintln!("  sword t+{step}: d2={:.1} ghp={ghp} hhp={hhp} g_main={} g_sub={:#x} g_anim={} g_pos={:?} | h_anim={} h_pos={:?} h_path={:?}",
                            dist(scene.feet_of(h), scene.feet_of(si)),
                            scene.ai.npcs[i].main, scene.ai.npcs[i].sub, scene.sprites[si].anim, scene.feet_of(si),
                            scene.sprites[h].anim, scene.feet_of(h),
                            scene.sprites[h].motion.as_deref().and_then(|m| m.path.last()).map(|p| (p.area, p.pos)));
                    }
                    let guard_done = scene.npc_disabled(si)
                        || scene.sprites[si].hidden
                        || scene.ai.npcs[i].main == main_state::FLEEING;
                    let hero_done = scene.hero_down(h) || scene.sprites[h].hidden;
                    let outcome = script.as_ref().is_some_and(|rt| rt.host.outcome.is_some());
                    if guard_done || hero_done || outcome {
                        ended = true;
                        break;
                    }
                    if step % 40 == 39 && scene.hero_melee_target(h).is_none() {
                        if let Some(m) = scene.sprites[h].motion.as_deref_mut() {
                            m.running = true;
                        }
                        let _ = scene.order_action(h, Order::Sword, si);
                    }
                }
                if !ended {
                    let ghp = scene.actions.npcs.get(&si).map_or(0, |a| a.health);
                    let hhp = scene.actions.heroes.get(&h).map_or(0, |a| a.health);
                    if orig_trainer || scene.actions.invulnerable.contains(&si) {
                        rep.note("sword_invulnerable", format!("{gtag} ghp={ghp} hhp={hhp}"));
                    } else if taken {
                        rep.note(
                            "sword_script_moved_hero",
                            format!("{gtag} hero={} ghp={ghp} hhp={hhp}", scene.sprites[h].label),
                        );
                    } else {
                        rep.issue(
                            "swordfight",
                            format!(
                                "{gtag} sword fight vs {} did NOT end in 600t! ghp={ghp} hhp={hhp} dist={:.1} g_sub={:#x} h_anim={}",
                                scene.sprites[h].label,
                                dist(scene.feet_of(si), scene.feet_of(h)),
                                scene.ai.npcs[i].sub,
                                scene.sprites[h].anim
                            ),
                        );
                    }
                }
            }
        } else if orig_armoured {
            rep.note("sword_armoured_no_robin", gtag.clone());
        }
    }

    // ----------------------------------------------------------------
    // 7) WORLD OBJECTS: REACHABLE DOORS, LADDERS, STAIRS, CLIMBING WALLS, JUMPS, PICK-UPS
    // ----------------------------------------------------------------
    if only_npc.is_some() {
        return rep;
    }
    let _ = snap.restore(&mut scene, script.as_mut());
    if let Some(nav) = scene.nav.clone() {
        let hero_list: Vec<usize> = scene
            .heroes()
            .into_iter()
            .filter(|&h| !scene.sprites[h].hidden && !scene.hero_down(h) && scene.sprites[h].motion.is_some())
            .collect();
        let hero_starts: Vec<usize> = hero_list
            .iter()
            .filter_map(|&h| scene.sprites[h].motion.as_deref()?.area)
            .collect();
        // Compute per-hero reachable sets.
        let hero_reach: Vec<(usize, Caps, HashSet<usize>)> = hero_list
            .iter()
            .map(|&h| {
                let c = hero_caps(&scene, h);
                let r = reachable_areas(&nav, &hero_starts, c);
                (h, c, r)
            })
            .collect();

        // 7a) Links (for shafts: traverse end-to-end across the shaft to the exit area!)
        for (li, l) in nav.links.iter().enumerate() {
            for side in [0usize, 1usize] {
                let (src, dst) = if side == 0 { (l.a, l.b) } else { (l.b, l.a) };
                // Skip starting inside a lift shaft (tested from both non-shaft entrances).
                if nav.areas[src.area].lift != 0 {
                    continue;
                }
                // Find a hero who can reach `src.area` and is allowed to cross this link from `side`.
                let Some(&(h, caps, _)) = hero_reach.iter().find(|(_, c, r)| {
                    r.contains(&src.area)
                        && c.allows(l.kind)
                        && c.can_enter(l, side)
                        && nav.is_link_open(li, c.user)
                }) else {
                    continue;
                };
                // If `dst.area` is a lift shaft, target the opposite non-shaft exit of that shaft!
                let (target_area, target_pos, is_shaft_trip) = if nav.areas[dst.area].lift != 0 {
                    let exit = nav.links.iter().enumerate().find_map(|(lj, l2)| {
                        if lj == li || !caps.allows(l2.kind) || !nav.is_link_open(lj, caps.user) {
                            return None;
                        }
                        if l2.a.area == dst.area && nav.areas[l2.b.area].lift == 0 && caps.can_enter(l2, 0) {
                            Some((l2.b.area, l2.b.pos))
                        } else if l2.b.area == dst.area && nav.areas[l2.a.area].lift == 0 && caps.can_enter(l2, 1) {
                            Some((l2.a.area, l2.a.pos))
                        } else {
                            None
                        }
                    });
                    let Some((ea, ep)) = exit else { continue };
                    (ea, ep, true)
                } else {
                    (dst.area, dst.pos, false)
                };
                rep.links_checked += 1;
                let _ = snap.restore(&mut scene, script.as_mut());
                scene.ai.perception = false;
                let src_layer = nav.areas[src.area].layer;
                let dst_layer = nav.areas[target_area].layer;
                place_hero_ready(&mut scene, &mut script, h, src.pos, src.area, src_layer, 0);
                let ordered = if !is_shaft_trip && matches!(l.kind, LinkKind::Door | LinkKind::BuildingDoor) && l.trigger_active {
                    scene.order_through_door(&[h], li, true) > 0
                } else {
                    scene.order_move_into(&[h], target_area, target_pos, true) > 0
                };
                if !ordered {
                    rep.issue(
                        "link_order",
                        format!(
                            "link[{li}] {:?} side={side} ({} -> {}, stop={}) hero={} refused order!",
                            l.kind, src.area, target_area, l.stop, scene.sprites[h].label
                        ),
                    );
                    continue;
                }
                let mut t = tick;
                let mut crossed = false;
                let mut taken = false;
                for _ in 0..350 {
                    t += 1;
                    step_one(&mut scene, &mut script, t);
                    taken |= script_moves(&script, h);
                    let m = scene.sprites[h].motion.as_deref().unwrap();
                    let stuck_free = m.climb.transit.is_none() && m.climb.shaft.is_none() && m.climb.pick.is_none();
                    let on_dst = m.area == Some(target_area) && m.layer == dst_layer;
                    if on_dst && stuck_free && !m.is_moving() {
                        crossed = true;
                        break;
                    }
                    if !is_shaft_trip && l.kind == LinkKind::BuildingDoor && side == 0 && m.climb.inside && m.area == Some(target_area) && stuck_free {
                        crossed = true;
                        break;
                    }
                }
                if !crossed && taken {
                    rep.note("link_cross_script_moved_hero", format!("link[{li}] side={side} hero={}", scene.sprites[h].label));
                } else if !crossed {
                    let m = scene.sprites[h].motion.as_deref().unwrap();
                    rep.issue(
                        "link_cross",
                        format!(
                            "link[{li}] {:?} side={side} (src={}:{:?} -> dst={}:{:?} stop={} flags={:?} trig={}) hero={} stuck! area={:?} layer={} pos={:?} moving={} transit={} shaft={} pick={} inside={}",
                            l.kind,
                            src.area,
                            src.pos,
                            target_area,
                            target_pos,
                            l.stop,
                            l.door_flags,
                            l.trigger_active,
                            scene.sprites[h].label,
                            m.area,
                            m.layer,
                            m.pos,
                            m.is_moving(),
                            m.climb.transit.is_some(),
                            m.climb.shaft.is_some(),
                            m.climb.pick.is_some(),
                            m.climb.inside,
                        ),
                    );
                }
            }
        }

        // 7b) Reachable Scrolls
        let _ = snap.restore(&mut scene, script.as_mut());
        let scrolls_info: Vec<(usize, Option<(usize, Vec2)>, bool, u8)> = scene
            .world
            .scrolls
            .scrolls
            .iter()
            .enumerate()
            .map(|(si, sc)| (si, scene.world.scrolls.approach.get(si).copied().flatten(), sc.collected, sc.status))
            .collect();
        for (si, approach, collected, status) in scrolls_info {
            if collected || !matches!(status, 1 | 3) {
                continue;
            }
            let Some((area, ap)) = approach else { continue };
            let Some(&(h, _, _)) = hero_reach.iter().find(|(_, _, r)| r.contains(&area)) else {
                continue;
            };
            rep.pickups_checked += 1;
            let _ = snap.restore(&mut scene, script.as_mut());
            scene.ai.perception = false;
            let layer = nav.areas[area].layer;
            // Start hero ~60 px away on the same area (or at `ap` if area is tiny).
            let start_pos = find_spot(&scene, ap, layer, 0, &[50.0, 30.0, 15.0], &[0, 2, 4, 6, 8, 10, 12, 14], false)
                .filter(|&(_, a)| a == area)
                .map_or(ap, |(p, _)| p);
            place_hero_ready(&mut scene, &mut script, h, start_pos, area, layer, 0);
            if !scene.order_collect_scroll(h, si) {
                rep.issue("scroll_order", format!("scroll[{si}] area={area} ap={ap:?} refused order"));
                continue;
            }
            let mut t = tick;
            let mut done = false;
            for _ in 0..300 {
                t += 1;
                step_one(&mut scene, &mut script, t);
                let sc = &scene.world.scrolls.scrolls[si];
                let m = scene.sprites[h].motion.as_deref().unwrap();
                if sc.collected || (scene.world.scrolls.pending.is_none() && !m.is_moving()) {
                    done = true;
                    break;
                }
            }
            if !done {
                let m = scene.sprites[h].motion.as_deref().unwrap();
                rep.issue(
                    "scroll_collect",
                    format!(
                        "scroll[{si}] area={area} ap={ap:?} stuck! pos={:?} dist={:.1} pending={:?}",
                        m.pos,
                        dist(m.pos, ap),
                        scene.world.scrolls.pending
                    ),
                );
            }
        }

        // 7c) Reachable static Bonuses
        let _ = snap.restore(&mut scene, script.as_mut());
        let bonus_info: Vec<(usize, u16, Vec2, u16, i16, bool, bool)> = scene
            .world
            .bonuses
            .bonuses
            .iter()
            .enumerate()
            .map(|(bi, b)| (bi, b.kind, (f32::from(b.x), f32::from(b.y)), b.layer, b.area, b.collected, b.sprite.is_some()))
            .collect();
        for (bi, kind, bp, blayer, barea, collected, has_sp) in bonus_info {
            if collected || !has_sp {
                continue;
            }
            let resolved = nav.area_of(bp, i32::from(barea), blayer).or_else(|| nav.resolve(bp, Some(blayer), 48).map(|r| r.0));
            let Some(area) = resolved else { continue };
            let _ = snap.restore(&mut scene, script.as_mut());
            scene.ai.perception = false;
            // Make heroes slightly hurt and 1 ammo short so consumable/ammo bonuses are eligible if the hero owns that slot.
            for &hh in &hero_list {
                if let Some(hero) = scene.actions.heroes.get_mut(&hh) {
                    hero.health = 50;
                    for slot in &mut hero.ammo {
                        if *slot > 0 {
                            *slot -= 1;
                        }
                    }
                }
            }
            let Some(&(h, _, _)) = hero_reach.iter().find(|&&(hh, _, ref r)| r.contains(&area) && scene.can_collect_bonus(hh, bi)) else {
                rep.note("bonus_no_eligible_hero", format!("bonus[{bi}] kind={kind} area={area}"));
                continue;
            };
            rep.pickups_checked += 1;
            let layer = nav.areas[area].layer;
            let start_pos = find_spot(&scene, bp, layer, 0, &[50.0, 30.0, 15.0], &[0, 2, 4, 6, 8, 10, 12, 14], false)
                .filter(|&(_, a)| a == area)
                .map_or_else(|| nav.resolve(bp, Some(layer), 48).map_or(bp, |r| r.1), |(p, _)| p);
            place_hero_ready(&mut scene, &mut script, h, start_pos, area, layer, 0);
            // Restore the slightly hurt / -1 ammo state after `place_hero_ready` topped up health.
            if let Some(hero) = scene.actions.heroes.get_mut(&h) {
                hero.health = 50;
            }
            if !scene.order_collect_bonus(h, bi) {
                let b = &scene.world.bonuses.bonuses[bi];
                let sp_hidden = b.sprite.is_some_and(|si| scene.sprites[si].hidden);
                let can = scene.can_collect_bonus(h, bi);
                if sp_hidden {
                    rep.note("bonus_hidden_sprite", format!("bonus[{bi}] kind={kind} area={area} bp={bp:?}"));
                } else {
                    rep.issue(
                        "bonus_order",
                        format!(
                            "bonus[{bi}] kind={kind} area={area} bp={bp:?} start={start_pos:?} hero={} can={can} refused order",
                            scene.sprites[h].label
                        ),
                    );
                }
                continue;
            }
            let mut t = tick;
            let mut done = false;
            for _ in 0..300 {
                t += 1;
                step_one(&mut scene, &mut script, t);
                let b = &scene.world.bonuses.bonuses[bi];
                let m = scene.sprites[h].motion.as_deref().unwrap();
                if b.collected || (scene.world.bonuses.pending.is_none() && !m.is_moving()) {
                    done = true;
                    break;
                }
            }
            if !done {
                let m = scene.sprites[h].motion.as_deref().unwrap();
                rep.issue(
                    "bonus_collect",
                    format!(
                        "bonus[{bi}] kind={kind} area={area} bp={bp:?} stuck! pos={:?} dist={:.1} pending={:?}",
                        m.pos,
                        dist(m.pos, bp),
                        scene.world.bonuses.pending
                    ),
                );
            }
        }
    }

    // ----------------------------------------------------------------
    // 8) PATROLS: alarm + reform, chief removed (calm), chief killed (alarmed)
    // ----------------------------------------------------------------
    let _ = snap.restore(&mut scene, script.as_mut());
    let patrol_chiefs: Vec<usize> = (0..scene.ai.npcs.len())
        .filter(|&c| {
            let n = &scene.ai.npcs[c];
            let cs = n.sprite;
            n.role == Role::Guard
                && !n.squad.is_empty()
                && !scene.sprites[cs].hidden
                && !scene.npc_disabled(cs)
                && scene.sprites[cs].motion.as_deref().is_some_and(|m| !m.climb.inside)
        })
        .collect();

    let hide_heroes_and_friendlies = |scene: &mut Scene, script: &mut Option<ScriptRuntime>| {
        for &hh in &scene.heroes() {
            scene.sprites[hh].hidden = true;
            scene.ai.set_invisible(hh, true);
            if let Some(rt) = script.as_mut()
                && let Some(e) = rt.host.world.entity_of_sprite(hh)
            {
                rt.host.world.entities[e].invisible = true;
                rt.host.world.entities[e].active = false;
            }
        }
        for other in &scene.ai.npcs {
            if other.role == Role::Friendly {
                let os = other.sprite;
                scene.sprites[os].hidden = true;
                if let Some(rt) = script.as_mut()
                    && let Some(e) = rt.host.world.entity_of_sprite(os)
                {
                    rt.host.world.entities[e].active = false;
                }
            }
        }
    };

    let man_standing = |scene: &Scene, j: usize| -> bool {
        let n = &scene.ai.npcs[j];
        let sj = n.sprite;
        !scene.sprites[sj].hidden
            && !scene.npc_disabled(sj)
            && !n.locked
            && n.sub != sub::SCRIPT_DRIVEN
    };

    let man_at_route_or_post = |scene: &Scene, j: usize| -> bool {
        let n = &scene.ai.npcs[j];
        if n.main != main_state::DEFAULT {
            return false;
        }
        if n.path.is_some() && !n.posted {
            matches!(n.sub, sub::ENROUTE | sub::ONPOST | sub::ONPOST_LOOKING_SIDEWARDS | sub::GOTOROUTE)
        } else {
            n.sub == sub::ONPOST && dist(scene.feet_of(n.sprite), n.home.0) <= 24.0
        }
    };

    let man_in_formation_or_duty = |scene: &Scene, c: usize, j: usize| -> bool {
        let n = &scene.ai.npcs[j];
        if n.main != main_state::DEFAULT {
            return false;
        }
        if scene.ai.patrol_men(c).contains(&j)
            && matches!(n.sub, patrol::ENROUTE | patrol::WAITING | patrol::RUNNING)
        {
            return true;
        }
        man_at_route_or_post(scene, j)
    };

    for &c in &patrol_chiefs {
        let _ = snap.restore(&mut scene, script.as_mut());
        let squad: Vec<usize> = scene.ai.npcs[c]
            .squad
            .iter()
            .copied()
            .filter(|&j| man_standing(&scene, j))
            .collect();
        if squad.is_empty() {
            continue;
        }
        rep.patrols_checked += 1;
        let ctag = guard_tag(&scene, script.as_ref(), c);

        // 8a) Alarm patrol, hide heroes -> every standing man returns to formation, route or post.
        {
            let _ = snap.restore(&mut scene, script.as_mut());
            hide_heroes_and_friendlies(&mut scene, &mut script);
            let trigger = squad[0];
            let ts = scene.ai.npcs[trigger].sprite;
            let (at, z) = (scene.feet_of(ts), scene.ai.point3(&scene, ts)[2]);
            scene.actions.stimuli.noises.push(rhviewer::actions::Noise {
                pos: at,
                z,
                radius: 30.0,
                source: usize::MAX,
                game_type: rhviewer::actions::noise_type::FOOTSTEPS,
            });
            let mut t = tick;
            let mut settled = false;
            for _ in 0..4500 {
                t += 1;
                step_one(&mut scene, &mut script, t);
                let chief_ok = !man_standing(&scene, c) || scene.ai.npcs[c].main == main_state::DEFAULT;
                let men_ok = squad
                    .iter()
                    .all(|&j| !man_standing(&scene, j) || man_in_formation_or_duty(&scene, c, j));
                if chief_ok && men_ok {
                    settled = true;
                    break;
                }
            }
            if !settled {
                let bad: Vec<String> = squad
                    .iter()
                    .copied()
                    .filter(|&j| man_standing(&scene, j) && !man_in_formation_or_duty(&scene, c, j))
                    .map(|j| {
                        let n = &scene.ai.npcs[j];
                        format!(
                            "npc[{j}](main={} sub={:#x} in_men={} d_home={:.0} d_chief={:.0})",
                            n.main,
                            n.sub,
                            scene.ai.patrol_men(c).contains(&j),
                            dist(scene.feet_of(n.sprite), n.home.0),
                            dist(scene.feet_of(n.sprite), scene.feet_of(scene.ai.npcs[c].sprite))
                        )
                    })
                    .collect();
                rep.issue(
                    "patrol_alarm_reform",
                    format!(
                        "{ctag} did not reform in 4500t: chief(main={} sub={:#x}) bad=[{}]",
                        scene.ai.npcs[c].main,
                        scene.ai.npcs[c].sub,
                        bad.join(", ")
                    ),
                );
            }
        }

        // 8b) Remove chief while in formation -> every standing man returns to route or post.
        {
            let _ = snap.restore(&mut scene, script.as_mut());
            hide_heroes_and_friendlies(&mut scene, &mut script);
            let cs = scene.ai.npcs[c].sprite;
            scene.sprites[cs].hidden = true;
            if let Some(rt) = script.as_mut()
                && let Some(e) = rt.host.world.entity_of_sprite(cs)
            {
                rt.host.world.entities[e].active = false;
            }
            let mut t = tick;
            let mut settled = false;
            for _ in 0..4500 {
                t += 1;
                step_one(&mut scene, &mut script, t);
                let men_ok = squad
                    .iter()
                    .all(|&j| !man_standing(&scene, j) || man_at_route_or_post(&scene, j));
                if men_ok {
                    settled = true;
                    break;
                }
            }
            if !settled {
                let bad: Vec<String> = squad
                    .iter()
                    .copied()
                    .filter(|&j| man_standing(&scene, j) && !man_at_route_or_post(&scene, j))
                    .map(|j| {
                        let n = &scene.ai.npcs[j];
                        format!(
                            "npc[{j}](main={} sub={:#x} path={:?} posted={} d_home={:.0})",
                            n.main,
                            n.sub,
                            n.path,
                            n.posted,
                            dist(scene.feet_of(n.sprite), n.home.0),
                        )
                    })
                    .collect();
                rep.issue(
                    "patrol_chief_removed",
                    format!("{ctag} men did not return to route/post in 4500t after chief removed: [{}]", bad.join(", ")),
                );
            }
        }

        // 8c) Alarm patrol, kill chief (body left on ground, unrelated guards hidden so city-wide
        //     corpse chains don't re-alarm) -> every standing man returns to route or post.
        {
            let _ = snap.restore(&mut scene, script.as_mut());
            hide_heroes_and_friendlies(&mut scene, &mut script);
            for j in 0..scene.ai.npcs.len() {
                if j != c && !squad.contains(&j) && scene.ai.npcs[j].role == Role::Guard {
                    let os = scene.ai.npcs[j].sprite;
                    scene.sprites[os].hidden = true;
                    if let Some(rt) = script.as_mut()
                        && let Some(e) = rt.host.world.entity_of_sprite(os)
                    {
                        rt.host.world.entities[e].active = false;
                    }
                }
            }
            let cs = scene.ai.npcs[c].sprite;
            let trigger = squad[0];
            let ts = scene.ai.npcs[trigger].sprite;
            let (at, z) = (scene.feet_of(ts), scene.ai.point3(&scene, ts)[2]);
            scene.actions.stimuli.noises.push(rhviewer::actions::Noise {
                pos: at,
                z,
                radius: 30.0,
                source: usize::MAX,
                game_type: rhviewer::actions::noise_type::FOOTSTEPS,
            });
            let mut t = tick + 1;
            step_one(&mut scene, &mut script, t);
            scene.on_npc_hit(cs, None, Hit { health: 1000, ko: 0 });
            let mut settled = false;
            for _ in 0..9000 {
                t += 1;
                step_one(&mut scene, &mut script, t);
                let men_ok = squad
                    .iter()
                    .all(|&j| !man_standing(&scene, j) || man_at_route_or_post(&scene, j));
                if men_ok {
                    settled = true;
                    break;
                }
            }
            if !settled {
                let bad: Vec<String> = squad
                    .iter()
                    .copied()
                    .filter(|&j| man_standing(&scene, j) && !man_at_route_or_post(&scene, j))
                    .map(|j| {
                        let n = &scene.ai.npcs[j];
                        format!(
                            "npc[{j}](main={} sub={:#x} path={:?} posted={} d_home={:.0})",
                            n.main,
                            n.sub,
                            n.path,
                            n.posted,
                            dist(scene.feet_of(n.sprite), n.home.0),
                        )
                    })
                    .collect();
                rep.issue(
                    "patrol_chief_killed",
                    format!("{ctag} men did not return to route/post in 9000t after chief killed: [{}]", bad.join(", ")),
                );
            }
        }
    }

    rep
}

pub fn run_hunt(data_dir: &Path, missions: &[String], verbose: bool) -> Result<usize> {
    let t0 = Instant::now();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    println!("=== rhsmoke --hunt missions={} threads={} ===", missions.len(), threads);

    let queue: Mutex<VecDeque<String>> = Mutex::new(missions.iter().cloned().collect());
    let results: Mutex<Vec<MissionHunt>> = Mutex::new(Vec::with_capacity(missions.len()));

    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let gd = match GameData::new(data_dir) {
                    Ok(g) => g,
                    Err(e) => {
                        results.lock().unwrap().push(MissionHunt {
                            mission: "<open>".into(),
                            issues: vec![format!("GameData::open: {e:#}")],
                            ..Default::default()
                        });
                        return;
                    }
                };
                loop {
                    let next = queue.lock().unwrap().pop_front();
                    let Some(m) = next else { break };
                    let m_t0 = Instant::now();
                    let rep = hunt_mission(&gd, &m);
                    eprintln!(
                        "  done {:<18} {:.1}s (g={} pat={} l={} p={} issues={})",
                        rep.mission,
                        m_t0.elapsed().as_secs_f32(),
                        rep.guards_checked,
                        rep.patrols_checked,
                        rep.links_checked,
                        rep.pickups_checked,
                        rep.issues.len()
                    );
                    results.lock().unwrap().push(rep);
                }
            });
        }
    });

    let mut reports = results.into_inner().unwrap();
    reports.sort_by(|a, b| a.mission.cmp(&b.mission));

    let mut total_guards = 0usize;
    let mut total_patrols = 0usize;
    let mut total_links = 0usize;
    let mut total_pickups = 0usize;
    let mut total_issues = 0usize;
    let mut issue_cats: BTreeMap<String, usize> = BTreeMap::new();
    let mut note_cats: BTreeMap<String, usize> = BTreeMap::new();

    for rep in &reports {
        total_guards += rep.guards_checked;
        total_patrols += rep.patrols_checked;
        total_links += rep.links_checked;
        total_pickups += rep.pickups_checked;
        total_issues += rep.issues.len();
        for iss in &rep.issues {
            if let Some(cat) = iss.strip_prefix('[').and_then(|s| s.split(']').next()) {
                *issue_cats.entry(cat.to_string()).or_insert(0) += 1;
            }
        }
        for (k, &v) in &rep.notes {
            *note_cats.entry(k.clone()).or_insert(0) += v;
        }
        let status = if rep.issues.is_empty() { "OK" } else { "ISSUE" };
        println!(
            "[{status}] {} (t={}, guards={}, patrols={}, links={}, pickups={}, issues={})",
            rep.mission, rep.warmup_tick, rep.guards_checked, rep.patrols_checked, rep.links_checked, rep.pickups_checked, rep.issues.len()
        );
        for iss in &rep.issues {
            println!("  ISSUE: {iss}");
        }
        if verbose {
            for n in &rep.verbose_notes {
                println!("  NOTE: {n}");
            }
        }
    }

    println!(
        "\nHunt finished in {:.1}s: {} missions, {} guards, {} patrols, {} links, {} pickups, {} issues",
        t0.elapsed().as_secs_f32(),
        reports.len(),
        total_guards,
        total_patrols,
        total_links,
        total_pickups,
        total_issues
    );
    if !issue_cats.is_empty() {
        println!("Issue breakdown: {:?}", issue_cats);
    }
    if !note_cats.is_empty() {
        println!("Notes (expected/skipped): {:?}", note_cats);
    }
    Ok(total_issues)
}
