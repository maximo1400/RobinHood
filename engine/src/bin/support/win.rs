//! `rhsmoke --win [--mission M]... [--ticks N] [-v]`: can the mission be won with player orders alone?
//!
//! The heroes cannot be hurt (cheat IMMUNITY), so this checks that a mission can be completed, not how hard it is.
//! They try everything: fight every enemy they can reach, pick up what lies about, read scrolls, work levers, shoot
//! targets, and walk into every script zone. Missions that need more than that have a [`Plan`], taken from what their
//! script tests in `CheckVictoryCondition`. The camp (`Sherwood`) has no victory and is left out.

use anyhow::Result;
use rhviewer::actions::{NpcState, Order};
use rhviewer::campaign::Campaign;
use rhviewer::gamedata::GameData;
use rhviewer::nav::Vec2;
use rhviewer::scene::Scene;
use rhviewer::script::ScriptRuntime;
use rhviewer::script::host::{EngineHost, Outcome};
use rhviewer::script::world::LocationKind;
use std::collections::{BTreeMap, BTreeSet};

/// Forty minutes of game time.
pub const TICKS: u64 = 60_000;
/// A goal that did not come off is left alone this long, times the number of tries.
const RETRY: u64 = 1500;
/// Longest a hero works at one goal.
const PATIENCE: u64 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Goal {
    Fight(usize),
    Bonus(usize),
    Scroll(usize),
    NpcScroll(usize),
    Work(usize),
    Shoot(usize),
    Zone(usize),
    /// Knock out and tie up.
    Tie(usize),
    /// Knock out and search.
    Rob(usize),
    Lift(usize),
    Door(usize),
    /// Fifty gold for a beggar's news.
    Pay(usize),
}

/// Actors are entity numbers and places location numbers, as in the script.
#[derive(Debug, Clone, Copy)]
enum Task {
    /// Everyone into one of these places, to stay there.
    Gather(&'static [usize]),
    Robin(usize),
    /// The hero of this name to a place, to stay there.
    Hero(&'static str, usize),
    /// Robin works a target.
    Use(usize),
    /// Robin shoots at a target.
    Aim(usize),
    /// Nobody does anything else.
    Wait,
    /// Robin takes the scroll an actor holds.
    Talk(usize),
    /// Through a door, picking its lock.
    Door(usize),
    Kill(usize),
    Tie(usize),
    Rob(usize),
    /// The body of an actor to one of these places.
    Bring(usize, &'static [usize]),
}

/// What a mission needs besides trying everything.
#[derive(Default)]
struct Plan {
    /// Nobody may die: fists only, and the men knocked out are tied.
    mercy: bool,
    /// Each from the time its condition holds, the first that has something to do going first.
    tasks: &'static [(fn(&EngineHost) -> bool, Task)],
}

fn done(h: &EngineHost, text: i32) -> bool {
    h.objectives.iter().any(|o| o.text == text && o.done)
}

fn shown(h: &EngineHost, text: i32) -> bool {
    h.objectives.iter().any(|o| o.text == text)
}

fn plan(mission: &str) -> Plan {
    use Task::*;
    let tasks: &'static [(fn(&EngineHost) -> bool, Task)] = match mission.split('_').next().unwrap_or_default() {
        // The collector's purse.
        "Emb02" => &[(|_| true, Rob(40))],
        "Emb07" => &[(|_| true, Rob(41))],
        "Emb08" => &[(|_| true, Rob(37))],
        // The false Friar Tuck, bound, for the confessional.
        "H02" => &[
            (|h| shown(h, 4), Gather(&[16, 17, 18, 19])),
            (|h| h.globals[1] == 1, Robin(14)),
            (|h| h.globals[1] != 1 && h.world.entities[62].active, Tie(62)),
            (|h| h.globals[1] != 1 && h.world.entities[62].active, Bring(62, &[13])),
        ],
        "H03" => &[
            (|h| shown(h, 2), Gather(&[25])),
            (|h| !shown(h, 2), Hero("RobinHood", 24)),
            (|h| !shown(h, 2), Hero("LadyMarian", 24)),
        ],
        "H04" => &[
            (|h| h.globals[3] == 1, Gather(&[28])),
            (|h| h.globals[3] != 1, Hero("RobinHood", 27)),
            (|h| h.globals[3] != 1, Hero("LadyMarian", 27)),
        ],
        "H05" => &[
            (|h| h.globals[0] == 0 && h.world.gates[8].flags[0], Door(8)),
            (|h| h.globals[0] == 0 && !h.world.gates[8].flags[0], Talk(52)),
        ],
        // A fight at the archery contest loses it.
        "H07" => &[
            (|h| !done(h, 0), Aim(249)),
            (|h| !done(h, 0), Wait),
            (|h| shown(h, 6), Gather(&[57, 58, 59, 60])),
        ],
        "H09" => &[(|h| shown(h, 7), Gather(&[19, 20, 21])), (|_| true, Robin(14)), (|_| true, Robin(15))],
        "H10" => &[(|h| h.globals[0] == 2, Kill(106)), (|h| h.globals[0] >= 3, Bring(73, &[18, 19])), (|h| h.globals[0] >= 3, Gather(&[18, 19]))],
        "H12" => &[(|_| true, Kill(97))],
        "S01" => &[(|h| !h.world.entities[99].present(), Use(192)), (|h| shown(h, 1), Gather(&[13, 14, 15, 16]))],
        "S02" => &[(|h| shown(h, 1), Gather(&[63, 64, 65, 66, 67, 68, 69, 70, 71, 72])), (|_| true, Robin(60))],
        "S03" => &[(|h| shown(h, 1), Gather(&[26, 27, 28, 29, 30])), (|h| !done(h, 0), Use(100))],
        "S04" => &[(|h| done(h, 0) && done(h, 1), Gather(&[27])), (|h| !done(h, 0), Robin(25)), (|h| done(h, 0), Robin(26))],
        "S05" => &[(|h| shown(h, 3), Gather(&[50, 51])), (|_| true, Robin(49)), (|_| true, Kill(143))],
        "Tac21" => &[(|_| true, Tie(40))],
        _ => &[],
    };
    Plan { mercy: mission.starts_with("H04"), tasks }
}

fn is_robin(scene: &Scene, h: usize) -> bool {
    scene.sprites[h].label.starts_with("RobinHood")
}

/// How arrows are spent; a mission lost one way is played again another.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Style {
    /// Every other try.
    Mixed,
    /// Kept for whom two tries with the sword did not reach.
    Saving,
    /// Two tries of three.
    Archer,
}

impl Style {
    const ALL: [Style; 3] = [Style::Mixed, Style::Saving, Style::Archer];

    fn shoots(self, tries: u64) -> bool {
        match self {
            Style::Mixed => tries % 2 == 1,
            Style::Saving => tries >= 2,
            Style::Archer => tries % 3 != 0,
        }
    }

    /// Tries after which an enemy is left to the archers.
    fn unreached(self) -> u64 {
        match self {
            Style::Mixed => 3,
            Style::Saving => 2,
            Style::Archer => 1,
        }
    }
}

struct Player {
    style: Style,
    plan: Plan,
    /// Goal of each hero and when he took it.
    now: BTreeMap<usize, (Goal, u64)>,
    /// Tries of a goal, and the tick from which it may be tried again.
    tried: BTreeMap<Goal, (u64, u64)>,
    /// When a hero may try a planned goal again.
    held: BTreeMap<(usize, Goal), u64>,
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// A point of sector `k` that is on the walk mesh.
fn zone_point(scene: &Scene, rt: &ScriptRuntime, k: usize) -> Option<(usize, Vec2)> {
    let l = &rt.host.world.locations[k];
    let LocationKind::Sector { poly, .. } = &l.kind else { return None };
    let n = poly.len().max(1) as f32;
    let c = poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 as f32 / n, a.1 + p.1 as f32 / n));
    // The points of a grid over it, those next to the middle first.
    let mut grid: Vec<Vec2> = vec![c];
    let (x0, x1) = (poly.iter().map(|p| p.0).min()?, poly.iter().map(|p| p.0).max()?);
    let (y0, y1) = (poly.iter().map(|p| p.1).min()?, poly.iter().map(|p| p.1).max()?);
    let step = usize::try_from((i32::from(x1) - i32::from(x0)).max(i32::from(y1) - i32::from(y0)) / 20).ok()?.max(4);
    grid.extend((x0..=x1).step_by(step).flat_map(|x| (y0..=y1).step_by(step).map(move |y| (f32::from(x), f32::from(y)))));
    grid.sort_by(|&a, &b| dist(a, c).total_cmp(&dist(b, c)));
    let nav = scene.nav.as_ref()?;
    let there = |&(a, q): &(usize, Vec2)| nav.areas[a].layer == l.layer && l.contains(q);
    grid.into_iter().filter(|&p| l.contains(p)).find_map(|p| nav.resolve(p, Some(l.layer), 4).filter(there))
}

impl Player {
    fn goals(&self, scene: &Scene, rt: &ScriptRuntime) -> Vec<(Goal, Vec2)> {
        let shown = |s: Option<usize>| s.is_none_or(|i| !scene.sprites[i].hidden);
        let mut g = Vec::new();
        for (&v, n) in &scene.actions.npcs {
            if scene.sprites[v].hidden {
                continue;
            }
            if scene.is_hostile_npc(v) && n.state == NpcState::Active && n.health > 0 {
                g.push((Goal::Fight(v), scene.feet_of(v)));
            }
            if self.plan.mercy && scene.is_hostile_npc(v) && matches!(n.state, NpcState::KnockedOut { .. }) && !n.tied {
                g.push((Goal::Tie(v), scene.feet_of(v)));
            }
            if scene.band_money() >= rhviewer::world::BEGGAR_PRICE && scene.heroes().iter().any(|&h| scene.beggar_for(h, v)) {
                g.push((Goal::Pay(v), scene.feet_of(v)));
            }
            if scene.world.beggars.held_scroll(v).is_some() {
                g.push((Goal::NpcScroll(v), scene.feet_of(v)));
            }
        }
        for (i, b) in scene.world.bonuses.bonuses.iter().enumerate() {
            if !b.collected && shown(b.sprite) {
                g.push((Goal::Bonus(i), (b.x as f32, b.y as f32)));
            }
        }
        for (i, s) in scene.world.scrolls.scrolls.iter().enumerate() {
            if !s.collected && shown(s.sprite) {
                g.push((Goal::Scroll(i), (s.x as f32, s.y as f32)));
            }
        }
        for (i, t) in scene.world.targets.targets.iter().enumerate() {
            if t.active && shown(t.sprite) {
                let p = (t.x as f32, t.y as f32);
                g.push((Goal::Work(i), p));
                if scene.world.targets.is_shootable(i) {
                    g.push((Goal::Shoot(i), p));
                }
            }
        }
        for (k, l) in rt.host.world.locations.iter().enumerate() {
            if l.name().is_some()
                && let Some((_, p)) = zone_point(scene, rt, k)
            {
                g.push((Goal::Zone(k), p));
            }
        }
        g
    }

    /// The goal the plan has for `h` now, or that he is to stay where he is.
    fn planned(&self, scene: &Scene, rt: &ScriptRuntime, h: usize) -> Vec<Option<Goal>> {
        let mut out = Vec::new();
        let sprite = |a: usize| rt.host.world.entities[a].sprite;
        let inside = |k: usize| {
            let layer = scene.sprites[h].motion.as_deref().map(|m| m.layer);
            let l = &rt.host.world.locations[k];
            layer == Some(l.layer) && l.contains(scene.feet_of(h))
        };
        let zones = |out: &mut Vec<Option<Goal>>, ks: &[usize]| {
            if ks.iter().any(|&k| inside(k)) {
                out.push(None);
                return;
            }
            let mut near: Vec<_> = ks.iter().filter_map(|&k| Some((k, zone_point(scene, rt, k)?.1))).collect();
            near.sort_by(|a, b| dist(scene.feet_of(h), a.1).total_cmp(&dist(scene.feet_of(h), b.1)));
            out.extend(near.into_iter().map(|(k, _)| Some(Goal::Zone(k))));
        };
        for &(when, task) in self.plan.tasks {
            if !when(&rt.host) {
                continue;
            }
            match task {
                Task::Gather(ks) => zones(&mut out, ks),
                Task::Robin(k) if is_robin(scene, h) && !inside(k) => out.push(Some(Goal::Zone(k))),
                Task::Use(a) if is_robin(scene, h) => out.push(Some(Goal::Work(rt.host.world.entities[a].slot))),
                Task::Talk(a) if is_robin(scene, h) => out.extend(sprite(a).map(|v| Some(Goal::NpcScroll(v)))),
                Task::Aim(a) if is_robin(scene, h) => out.push(Some(Goal::Shoot(rt.host.world.entities[a].slot))),
                Task::Robin(_) | Task::Use(_) | Task::Talk(_) | Task::Aim(_) => {}
                Task::Wait => out.push(None),
                Task::Hero(name, k) if scene.sprites[h].label.starts_with(name) => zones(&mut out, &[k]),
                Task::Hero(..) => {}
                Task::Door(d) => out.push(Some(Goal::Door(d))),
                Task::Kill(a) => {
                    let up = |v: &usize| scene.actions.npcs[v].state == NpcState::Active;
                    out.extend(sprite(a).filter(up).map(|v| Some(Goal::Fight(v))));
                }
                Task::Tie(a) => out.extend(sprite(a).filter(|v| !scene.actions.npcs[v].tied).map(|v| Some(Goal::Tie(v)))),
                Task::Rob(a) => out.extend(sprite(a).filter(|v| scene.actions.npcs[v].money > 0).map(|v| Some(Goal::Rob(v)))),
                Task::Bring(a, ks) => match sprite(a) {
                    Some(v) if scene.actions.heroes[&h].carrying == Some(v) => zones(&mut out, ks),
                    Some(v) if scene.actions.npcs[&v].carried_by.is_none() => {
                        let there = |k: &usize| rt.host.world.locations[*k].contains(scene.feet_of(v));
                        if !ks.iter().any(there) {
                            out.push(Some(Goal::Lift(v)));
                        }
                    }
                    _ => {}
                },
            }
        }
        out
    }

    /// `v` is wanted alive.
    fn spared(&self, rt: &ScriptRuntime, v: usize) -> bool {
        self.plan.mercy
            || self.plan.tasks.iter().any(|t| {
                matches!(t.1, Task::Tie(a) | Task::Rob(a) if rt.host.world.entities[a].sprite == Some(v))
            })
    }

    /// Gives `h` the order; false when it cannot be given.
    fn order(&self, scene: &mut Scene, rt: &ScriptRuntime, h: usize, goal: Goal) -> bool {
        match goal {
            Goal::Fight(v) if self.spared(rt, v) => scene.order_action(h, Order::Punch, v).is_ok(),
            // Whom swords did not reach may be in bow shot.
            Goal::Fight(v)
                if self.tried.get(&goal).is_some_and(|x| self.style.shoots(x.0)) && scene.order_action(h, Order::Shoot, v).is_ok() =>
            {
                true
            }
            Goal::Fight(v) => [Order::Sword, Order::Punch].into_iter().any(|o| scene.order_action(h, o, v).is_ok()),
            Goal::Tie(v) => [Order::Tie, Order::Punch].into_iter().any(|o| scene.order_action(h, o, v).is_ok()),
            Goal::Rob(v) => {
                [Order::Search, Order::Pickpocket, Order::Punch].into_iter().any(|o| scene.order_action(h, o, v).is_ok())
            }
            Goal::Door(d) => {
                let link = scene.nav.as_ref().and_then(|n| n.door_links.get(d).copied().flatten());
                scene.door_user_of(h) == rhviewer::nav::DoorUser::Pc { pick: true }
                    && link.is_some_and(|l| scene.order_through_door(&[h], l, true) > 0)
            }
            Goal::Lift(v) => scene.order_action(h, Order::Carry, v).is_ok(),
            Goal::Pay(v) => scene.beggar_for(h, v) && scene.order_give_money(h, v).is_ok(),
            Goal::NpcScroll(v) => scene.order_take_npc_scroll(h, v).is_ok(),
            Goal::Bonus(i) => scene.order_collect_bonus(h, i),
            Goal::Scroll(i) => scene.order_collect_scroll(h, i),
            Goal::Work(i) => match scene.target_interact_kind(h, i) {
                Some(kind) => scene.order_interact_target(h, i, kind),
                None => false,
            },
            Goal::Shoot(i) => {
                scene.world.targets.targets[i].sprite.is_some_and(|s| scene.order_shoot_target(h, s).is_ok())
            }
            Goal::Zone(k) => {
                zone_point(scene, rt, k).is_some_and(|(a, p)| scene.order_move_into(&[h], a, p, true) > 0)
            }
        }
    }

    fn shoots(scene: &Scene, h: usize, v: usize) -> bool {
        !scene.hero_down(h) && scene.can_order(h, Order::Shoot, v).is_ok()
    }

    /// The hero may be ordered about and has nothing to do.
    fn idle(scene: &Scene, rt: &ScriptRuntime, h: usize) -> bool {
        let e = rt.host.world.entity_of_sprite(h).map(|e| &rt.host.world.entities[e]);
        !rt.host.user_locked
            && e.is_some_and(|e| e.active && !e.removed && !e.scripted && e.moving.is_none())
            && scene.hero_in_play(h)
            && !scene.hero_down(h)
            && !scene.actions.heroes[&h].busy()
            && !scene.hero_walk_pending(h)
            && scene.sprites[h].motion.as_deref().is_some_and(|m| !m.is_moving())
    }

    fn step(&mut self, scene: &mut Scene, rt: &ScriptRuntime, t: u64, log: &mut Vec<String>) {
        // A scene has taken over, perhaps to turn a hero back: what he was at counts as tried.
        if rt.host.user_locked {
            self.now.clear();
        }
        for h in scene.heroes() {
            if let Some(&(goal, since)) = self.now.get(&h)
                && t - since > PATIENCE
                && !rt.host.user_locked
            {
                log.push(format!("{t}: {} gives up {goal:?} at {:?}", scene.sprites[h].label, scene.feet_of(h)));
                self.now.remove(&h);
                scene.order_stop(&[h]);
            }
            if !Self::idle(scene, rt, h) {
                continue;
            }
            let me = scene.feet_of(h);
            // A man who still stands is fought on; everything else is over when the hero is idle again.
            if let Some(&(Goal::Fight(v), since)) = self.now.get(&h)
                && t - since <= PATIENCE
                && scene.actions.npcs[&v].state == NpcState::Active
                && self.order(scene, rt, h, Goal::Fight(v))
            {
                continue;
            }
            self.now.remove(&h);
            let mut stay = false;
            let mut set = false;
            for g in self.planned(scene, rt, h) {
                let Some(g) = g else {
                    stay = true;
                    break;
                };
                // All may go to one place, and each comes back to the plan soon.
                let free = matches!(g, Goal::Zone(_)) || !self.now.values().any(|n| n.0 == g);
                if free && self.held.get(&(h, g)).is_none_or(|&again| t >= again) {
                    let ok = self.order(scene, rt, h, g);
                    self.held.insert((h, g), t + if ok { 100 } else { 500 });
                    if ok {
                        log.push(format!("{t}: {} at {me:?} plan {g:?}", scene.sprites[h].label));
                        self.now.insert(h, (g, t));
                        set = true;
                        break;
                    }
                }
            }
            if stay || set {
                continue;
            }
            let mut goals = self.goals(scene, rt);
            goals.retain(|(g, _)| {
                // Whom nobody reached (a guard on a high post) is left to the archers.
                if let Goal::Fight(v) = *g
                    && self.tried.get(g).is_some_and(|x| x.0 >= self.style.unreached())
                    && !Self::shoots(scene, h, v)
                    && scene.heroes().into_iter().any(|o| Self::shoots(scene, o, v))
                {
                    return false;
                }
                self.tried.get(g).is_none_or(|&(_, again)| t >= again) && !self.now.values().any(|n| n.0 == *g)
            });
            // Whoever is after him first, then the nearest; zones last.
            let worth = |g: &(Goal, Vec2)| {
                let far = match g.0 {
                    Goal::Fight(v) if scene.ai.npc_of(v).is_some_and(|k| scene.ai.npcs[k].target == Some(h)) => -2000.0,
                    Goal::Zone(_) => 1500.0,
                    _ => 0.0,
                };
                dist(me, g.1) + far + self.tried.get(&g.0).map_or(0.0, |x| x.0 as f32 * 1000.0)
            };
            goals.sort_by(|a, b| worth(a).total_cmp(&worth(b)));
            for (g, _) in goals.into_iter().take(12) {
                let ok = self.order(scene, rt, h, g);
                let tries = self.tried.entry(g).or_default();
                tries.0 += 1;
                tries.1 = t + RETRY * tries.0 / if ok { 1 } else { 5 };
                if ok {
                    log.push(format!("{t}: {} at {me:?} {g:?}", scene.sprites[h].label));
                    self.now.insert(h, (g, t));
                    break;
                }
            }
        }
    }
}

struct Run {
    outcome: Option<(u64, Outcome)>,
    party_down: bool,
    log: Vec<String>,
    objectives: Vec<(i32, bool)>,
    /// Who joined the band.
    joined: Vec<&'static str>,
    errors: Vec<String>,
}

fn play(gd: &GameData, mission: &str, ticks: u64, style: Style, dice: u32) -> Result<Run> {
    let campaign = Campaign::load(gd, 1).ok();
    let mut flow = crate::smoke_flow(campaign.as_ref(), mission);
    let mut scene = Scene::load(gd, mission)?;
    scene.set_difficulty(crate::difficulty());
    scene.ai.rng = scene.ai.rng.wrapping_add(dice * 7919);
    let mut rt = ScriptRuntime::load(gd, &scene)?.ok_or_else(|| anyhow::anyhow!("no script"))?;
    rt.popup_auto_close = Some(5);
    rt.start(&scene);
    rt.apply(&mut scene);
    rt.tick(&mut scene);
    let mut run = Run { outcome: None, party_down: false, log: Vec::new(), objectives: Vec::new(), joined: Vec::new(), errors: Vec::new() };
    let mut player = Player { style, plan: plan(mission), now: BTreeMap::new(), tried: BTreeMap::new(), held: BTreeMap::new() };
    for h in scene.heroes() {
        run.log.push(format!("hero {h} {} at {:?}", scene.sprites[h].label, scene.feet_of(h)));
    }
    let mut here = BTreeSet::new();
    for t in 1..=ticks {
        scene.actions.invulnerable.extend(scene.heroes());
        rhviewer::script::runtime::step_scene(&mut scene, Some(&mut rt), t);
        scene.drain_action_events();
        while rt.tick <= t {
            rt.tick(&mut scene);
        }
        let _ = rt.host.dialog_boxes.drain(..);
        let _ = rt.take_sound_events();
        for e in rt.take_ui_events() {
            run.log.push(format!("{t}: UI {e:?}"));
        }
        run.errors.extend(rt.errors.drain(..));
        for h in scene.actions.heroes.keys().copied().collect::<Vec<_>>() {
            let there = rt.host.world.entity_of_sprite(h).is_some_and(|e| {
                let e = &rt.host.world.entities[e];
                e.active && !e.removed && !e.dead
            });
            if there != here.contains(&h) {
                let (at, what) = (scene.feet_of(h), if there { "joins" } else { "is gone" });
                run.log.push(format!("{t}: {} {what} at {at:?}", scene.sprites[h].label));
                if there { here.insert(h) } else { here.remove(&h) };
            }
        }
        flow.check_blazon_victory(&mut rt, &scene);
        if let Some(o) = rt.outcome() {
            run.outcome = Some((t, o));
            break;
        }
        if rhviewer::game::party_down(&scene, Some(&rt)) {
            run.outcome = Some((t, Outcome::Defeat));
            run.party_down = true;
            break;
        }
        if t.is_multiple_of(5) {
            player.step(&mut scene, &rt, t, &mut run.log);
        }
    }
    run.joined = rt.host.hq.gang_added.iter().filter_map(|&p| rhviewer::campaign::PC_PROFILES.get(p as usize).copied()).collect();
    run.objectives = rt.host.objectives.iter().map(|o| (o.text, o.done)).collect();
    for h in scene.actions.heroes.keys().copied().collect::<Vec<_>>() {
        let hero = &scene.actions.heroes[&h];
        run.log.push(format!(
            "end: {h} {} at {:?} area {:?} hidden {} health {} state {:?}",
            scene.sprites[h].label, scene.feet_of(h), scene.sprites[h].motion.as_deref().and_then(|m| m.area),
            scene.sprites[h].hidden, hero.health, hero.state
        ));
    }
    for (&v, n) in scene.actions.npcs.iter().filter(|(v, n)| {
        run.outcome.is_none() && n.state == NpcState::Active && !scene.sprites[**v].hidden && scene.is_hostile_npc(**v)
    }) {
        let m = scene.sprites[v].motion.as_deref();
        run.log.push(format!(
            "end: enemy {v} {} at {:?} area {:?} health {} ai {:?}",
            scene.sprites[v].object().name, scene.feet_of(v), m.and_then(|m| m.area), n.health,
            scene.ai.npc_of(v).map(|k| (scene.ai.npcs[k].main, scene.ai.npcs[k].sub))
        ));
    }
    for (&v, n) in scene.actions.npcs.iter().filter(|(v, n)| n.is_civilian && n.health <= 0 && !scene.placed_dead(**v)) {
        run.log.push(format!("end: civilian {v} {} killed at {:?} {:?}", scene.sprites[v].object().name, scene.feet_of(v), n.state));
    }
    for (_, task) in player.plan.tasks {
        if let Task::Tie(a) | Task::Rob(a) | Task::Bring(a, _) = *task {
            let e = &rt.host.world.entities[a];
            let n = e.sprite.and_then(|v| scene.actions.npcs.get(&v).map(|n| (v, n)));
            run.log.push(format!(
                "end: actor {a} active {} {:?}",
                e.active,
                n.map(|(v, n)| (scene.feet_of(v), n.state, n.health, n.tied, n.money))
            ));
        }
    }
    Ok(run)
}

/// Plays `missions`; the number not won.
pub fn run(gd: &GameData, missions: &[String], ticks: u64, verbose: bool) -> Result<usize> {
    let mut lost = 0;
    for m in missions.iter().filter(|m| !m.eq_ignore_ascii_case(rhviewer::campaign::HQ_FILE)) {
        let won = |r: &Run| matches!(r.outcome, Some((_, Outcome::Victory)));
        let mut style = Style::Mixed;
        let mut r = play(gd, m, ticks, style, 0)?;
        // Every way twice, each try with other dice: a fight more or less decides who has arrows left at the end.
        for (dice, &s) in (0..6).zip(Style::ALL.iter().cycle()).skip(1) {
            if won(&r) || !r.errors.is_empty() {
                break;
            }
            style = s;
            r = play(gd, m, ticks, style, dice)?;
        }
        let won = won(&r);
        lost += usize::from(!won || !r.errors.is_empty());
        let end = match r.outcome {
            Some((t, _)) if r.party_down => format!("a hero or a civilian lost, or nobody free @{t}"),
            Some((t, o)) => format!("{o:?} @{t}"),
            None => "no end".into(),
        };
        println!("[{}] {m}: {end} ({style:?}), objectives {:?}, joined {:?}, errors {}", if won { "WON" } else { "LOST" }, r.objectives, r.joined, r.errors.len());
        for e in r.errors.iter().take(5) {
            println!("  SCRIPT ERROR: {e}");
        }
        if verbose {
            r.log.iter().for_each(|l| println!("  {l}"));
        }
    }
    Ok(lost)
}
