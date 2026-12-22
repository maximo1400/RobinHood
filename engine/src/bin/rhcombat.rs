//! Screenshots of sword fights, a guard finding a body, and a crossbowman shooting (workstream U,
//! `notes/actions.md` §6, `notes/ai.md`), rendered offscreen with the AI on.
//!
//! `rhcombat OUT_DIR [--data DIR] [--mission M] [--zoom Z]`
//! `rhcombat --stats [--data DIR] [--mission M] [--seeds N] [--pause T] [--foes K] [--sight] [--difficulty 0|1|2]`: Robin against every sword soldier of the map,
//! `K` (1) at a time, summed up per type of the first (no screenshots). He strikes `T` ticks (30) after the last blow or first contact.

#[path = "support/stage.rs"]
mod stage;

use anyhow::{Context, Result};
use rhviewer::actions::{ActionEvent, Hit, Order};
use rhviewer::ai::sub;
use rhviewer::formats::bank::SpriteBank;
use rhviewer::gamedata::GameData;
use rhviewer::scene::Scene;
use stage::{hero, place_near, report, soldiers};
use std::path::PathBuf;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut data, mut mission, mut zoom) = (PathBuf::from("../game"), "H02_Not_EC".to_string(), 2.0f32);
    let (mut out, mut stats, mut seeds, mut pause) = (None, false, 4u32, 30u64);
    let mut foes = 1usize;
    let mut difficulty = 1u8;
    let mut sight = false; // the men start at the decision before the fight, not on the run
    while let Some(a) = args.next() {
        let mut val = || args.next().context("missing value");
        match a.as_str() {
            "--data" => data = val()?.into(),
            "--mission" => mission = val()?,
            "--stats" => stats = true,
            "--seeds" => seeds = val()?.parse()?,
            "--pause" => pause = val()?.parse()?,
            "--foes" => foes = val()?.parse()?,
            "--sight" => sight = true,
            "--difficulty" => difficulty = val()?.parse()?,
            "--zoom" => zoom = val()?.parse()?,
            _ => out = Some(PathBuf::from(a)),
        }
    }
    if stats {
        return fight_stats(&GameData::new(data)?, &mission, seeds, pause, foes, sight, difficulty);
    }
    let out = out.context("usage: rhcombat OUT_DIR [--data DIR] [--mission M] [--zoom Z]")?;
    std::fs::create_dir_all(&out)?;
    let gd = GameData::new(data)?;
    let bank = SpriteBank::open_game(&gd)?;
    let shot = |s: &Scene, t: u64, name: &str, focus: (f32, f32)| {
        stage::screenshot(&bank, s, t, focus, zoom, &out.join(format!("{name}.png")))
    };

    // 1. Sword fight: an alerted soldier attacks Robin, Robin answers with the sword.
    let mut s = Scene::load(&gd, &mission)?;
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let robin = hero(&s, "RobinHood");
    let v = soldiers(&s)[2];
    place_near(&mut s, robin, v, 45.0);
    let g = s.ai.npc_of(v).context("soldier without AI")?;
    let hp = s.feet_of(robin);
    let n = &mut s.ai.npcs[g];
    (n.locked, n.locks, n.target, n.main, n.sub, n.lost, n.last_seen) = (false, 0, Some(robin), 4, sub::RUNNING_TO_ENEMY, 0, hp);
    let mut t = 1u64;
    let (mut n_soldier, mut n_robin, mut hit_shot) = (0, 0, false);
    for _ in 0..1500 {
        t += 1;
        s.step(t);
        let mid = mid(s.feet_of(robin), s.feet_of(v));
        for e in s.drain_action_events() {
            eprintln!("  [fight] {e:?}");
            if let ActionEvent::Strike { by, .. } = e {
                if by == v {
                    n_soldier += 1;
                } else {
                    n_robin += 1;
                }
            }
            if !hit_shot && matches!(e, ActionEvent::Hit { target, .. } if target == v) {
                hit_shot = true;
                shot(&s, t, "combat_03_soldier_hit", mid)?;
            }
        }
        if n_soldier == 1 && s.npc_action(v).is_some() && !out.join("combat_01_soldier_strikes.png").exists() {
            shot(&s, t, "combat_01_soldier_strikes", mid)?;
        }
        if n_robin == 0 && s.actions.heroes[&robin].action().is_some() && !out.join("combat_02_robin_strikes.png").exists() {
            shot(&s, t, "combat_02_robin_strikes", mid)?;
        }
        if s.is_down(robin) || s.is_down(v) {
            for _ in 0..30 {
                t += 1;
                s.step(t);
            }
            shot(&s, t, "combat_04_fight_over", mid)?;
            break;
        }
        if n_soldier > 0 && !s.actions.heroes[&robin].busy() && s.can_order(robin, Order::Sword, v).is_ok() {
            s.order_action(robin, Order::Sword, v).ok();
        }
    }
    eprintln!("fight: robin {:?} hp, soldier {:?} hp", s.actions.heroes[&robin].health, s.actions.npcs[&v].health);

    // 2. A guard finds a knocked-out comrade, kneels, wakes him and raises the alarm.
    let mut s = Scene::load(&gd, &mission)?;
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let (body, guard) = (soldiers(&s)[3], soldiers(&s)[4]);
    s.on_npc_hit(body, None, Hit { health: 0, ko: 1000 });
    place_near(&mut s, guard, body, 120.0);
    let bp = s.feet_of(body);
    let gp = s.feet_of(guard);
    let g = s.ai.npc_of(guard).context("guard without AI")?;
    s.sprites[guard].motion.as_deref_mut().unwrap().dir = rhviewer::anim::dir_from_vector(bp.0 - gp.0, 0.0);
    let n = &mut s.ai.npcs[g];
    (n.locked, n.locks, n.sub, n.main, n.posted, n.until) = (false, 0, sub::ONPOST, 1, true, u64::MAX);
    let mut t = 1u64;
    let mut done = (false, false);
    for _ in 0..600 {
        t += 1;
        s.step(t);
        report(&mut s, "body");
        let sb = s.ai.npcs[g].sub;
        if sb == sub::SEEKING_BODY && !done.0 {
            done.0 = true;
            shot(&s, t, "combat_05_guard_runs_to_body", mid(bp, s.feet_of(guard)))?;
        }
        if s.sprites[guard].anim == rhviewer::actions::ids::KNEELING && !done.1 {
            done.1 = true;
            shot(&s, t, "combat_06_guard_wakes_body", bp)?;
        }
        if done.1 && s.ai.npcs[g].sub == sub::SEEKPOINT_WATCHING {
            shot(&s, t, "combat_07_alarm_search", bp)?;
            break;
        }
    }

    // 3. A crossbowman shoots at a hero.
    let dir = gd.find(&["DATA", "Levels"]).context("Levels")?;
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".rhm").map(str::to_string))
        .collect();
    names.sort();
    for m in names {
        let Ok(mut s) = Scene::load(&gd, &m) else { continue };
        let Some(g) = (0..s.ai.npcs.len()).find(|&i| {
            let n = &s.ai.npcs[i];
            let sp = &s.sprites[n.sprite];
            !sp.hidden
                && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
                && s.actors[n.actor].rhs.as_deref().is_some_and(|r| r.to_ascii_lowercase().starts_with("crossbow"))
        }) else {
            continue;
        };
        let Some(&h) = s.heroes().first() else { continue };
        eprintln!("crossbowman in {m}");
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        let cb = s.ai.npcs[g].sprite;
        place_near(&mut s, h, cb, 200.0);
        let hp = s.feet_of(h);
        let n = &mut s.ai.npcs[g];
        (n.locked, n.locks, n.target, n.main, n.sub, n.lost, n.last_seen) = (false, 0, Some(h), 4, sub::RUNNING_TO_ENEMY, 0, hp);
        let mut t = 1u64;
        let mut shots = 0;
        for _ in 0..300 {
            t += 1;
            s.step(t);
            let ev = s.drain_action_events();
            for e in &ev {
                eprintln!("  [crossbow] {e:?}");
            }
            let focus = mid(s.feet_of(cb), s.feet_of(h));
            if ev.iter().any(|e| matches!(e, ActionEvent::ArrowShot { .. })) && shots == 0 {
                shots = 1;
                t += 1;
                s.step(t);
                shot(&s, t, "combat_08_crossbow_shot", focus)?;
            }
            if ev.iter().any(|e| matches!(e, ActionEvent::Hit { target, .. } if *target == h)) {
                shot(&s, t, "combat_09_hero_hit_by_bolt", focus)?;
                break;
            }
        }
        break;
    }
    Ok(())
}

fn mid(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

#[derive(Default)]
struct Tally {
    fights: u32,
    wins: u32,
    losses: u32,
    ticks: u64,
    /// Blows given, and those that did damage.
    robin: (u32, u32),
    soldier: (u32, u32),
    robin_health: i64,
    /// Mean ground distance at the soldier's blows.
    dist: f32,
}

/// Robin, who strikes `pause` ticks after first contact and after each of his blows, against each sword soldier who comes at him from 150 px.
fn fight_stats(gd: &GameData, mission: &str, seeds: u32, pause: u64, foes: usize, sight: bool, difficulty: u8) -> Result<()> {
    const LIMIT: u64 = 3000;
    let start = if sight { sub::ATTACKING_REACTIONTIME } else { sub::RUNNING_TO_ENEMY };
    let mut table = std::collections::BTreeMap::<(String, u16), Tally>::new();
    let men = {
        let s = Scene::load(gd, mission)?;
        let mut v = soldiers(&s);
        v.retain(|&i| s.ai.npc_of(i).is_some_and(|g| !s.ai.npcs[g].ranged) && s.sword_of(i).is_some());
        let mut kinds = std::collections::BTreeMap::<_, u32>::new();
        v.retain(|&i| {
            let n = kinds.entry((s.sprites[i].object().name.clone(), s.melee_skill(i))).or_default();
            *n += 1;
            *n <= 4
        });
        v
    };
    for (k, &v) in men.iter().enumerate() {
        for seed in 0..seeds {
            let mut s = Scene::load(gd, mission)?;
            s.set_difficulty(difficulty);
            s.ai.prisms.clear();
            s.ai.area_prism.clear();
            s.ai.rng = (seed * 7919 + k as u32 * 104_729) | 1;
            let robin = hero(&s, "RobinHood");
            s.actions.selected = vec![robin];
            s.ai.npcs.iter_mut().for_each(|n| n.locked = true);
            place_near(&mut s, robin, v, if seed % 2 == 0 { 150.0 } else { -150.0 });
            let hp = s.feet_of(robin);
            let gang: Vec<usize> = (0..foes.min(men.len())).map(|j| men[(k + j) % men.len()]).collect();
            for (j, &m) in gang.iter().enumerate() {
                if j > 0 {
                    let step = 35.0 * j.div_ceil(2) as f32;
                    place_near(&mut s, m, v, if j % 2 == 1 { step } else { -step });
                }
                let Some(g) = s.ai.npc_of(m) else { continue };
                let n = &mut s.ai.npcs[g];
                (n.locked, n.locks, n.target, n.main, n.sub, n.lost, n.last_seen) =
                    (false, 0, Some(robin), 4, start, 0, hp);
            }
            let key = (s.sprites[v].object().name.clone(), s.melee_skill(v));
            let mut one = Tally { fights: 1, ..Tally::default() };
            let (mut met, mut over, mut ready) = (None, false, None);
            for t in 2..LIMIT {
                s.step(t);
                for e in s.drain_action_events() {
                    if let ActionEvent::Strike { by, target, health, ko, .. } = e {
                        met.get_or_insert(t);
                        let side = if target == robin {
                            let (a, b) = (s.feet_of(by), s.feet_of(robin));
                            one.dist += (a.0 - b.0).hypot(a.1 - b.1);
                            &mut one.soldier
                        } else {
                            &mut one.robin
                        };
                        side.0 += 1;
                        side.1 += u32::from(health > 0 || ko > 0);
                    }
                }
                if s.is_down(robin) || gang.iter().all(|&m| s.is_down(m)) {
                    one.losses = u32::from(s.is_down(robin));
                    one.wins = 1 - one.losses;
                    one.ticks = t - met.unwrap_or(t);
                    over = true;
                    break;
                }
                let gap = |m: usize| (s.feet_of(m).0 - s.feet_of(robin).0).hypot(s.feet_of(m).1 - s.feet_of(robin).1);
                let reach = s.sword_of(robin).map_or(80, |p| p.dist[2]);
                let fights = |m: &usize| {
                    !s.is_down(*m) && s.blow_dist(robin, *m) <= f32::from(reach) && s.ai.npc_of(*m).is_some_and(|g| s.ai.npcs[g].target == Some(robin))
                };
                let near = gang.iter().copied().filter(fights).min_by(|&a, &b| gap(a).total_cmp(&gap(b)));
                let Some(m) = near.filter(|_| !s.actions.heroes[&robin].busy()) else {
                    ready = None;
                    continue;
                };
                if t >= *ready.get_or_insert(t + pause) && s.can_order(robin, Order::Sword, m).is_ok() {
                    s.order_action(robin, Order::Sword, m).ok();
                }
            }
            if !over && one.soldier.0 + one.robin.0 == 0 {
                continue; // no way to him
            }
            one.robin_health = i64::from(s.actions.heroes[&robin].health);
            let a = table.entry(key).or_default();
            a.fights += 1;
            a.wins += one.wins;
            a.losses += one.losses;
            a.ticks += one.ticks;
            a.robin = (a.robin.0 + one.robin.0, a.robin.1 + one.robin.1);
            a.soldier = (a.soldier.0 + one.soldier.0, a.soldier.1 + one.soldier.1);
            a.robin_health += one.robin_health;
            a.dist += one.dist;
        }
    }
    println!("{mission}: soldier, skill, fights, Robin wins/loses, mean ticks, blows (that hurt) per fight Robin / soldier, Robin's health left, px at soldier's blows");
    for ((name, skill), a) in table {
        let per = |n: u32| f64::from(n) / f64::from(a.fights);
        println!(
            "{name:<12} {skill:>3} {:>4} {:>3}/{:<3} {:>5} {:>5.1} ({:.1}) / {:.1} ({:.1}) {:>4} {:>4.0}",
            a.fights,
            a.wins,
            a.losses,
            a.ticks / u64::from((a.wins + a.losses).max(1)),
            per(a.robin.0),
            per(a.robin.1),
            per(a.soldier.0),
            per(a.soldier.1),
            a.robin_health / i64::from(a.fights),
            a.dist / a.soldier.0.max(1) as f32,
        );
    }
    Ok(())
}
