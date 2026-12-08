//! Scratch mission-coverage explorer (audit only, not part of the repo).
//! rhaudit OUTDIR [MISSION...]
use rhviewer::actions::Hit;
use rhviewer::campaign::Campaign;
use rhviewer::game::GameFlow;
use rhviewer::gamedata::test_game_data;
use rhviewer::scene::Scene;
use rhviewer::script::ScriptRuntime;
use rhviewer::script::host::UiEvent;
use rhviewer::script::world::EntityKind;
use rhviewer::world::{TargetEvent, TargetInteractKind};
use std::fmt::Write as _;
use std::io::Write as _;

struct Ctx {
    scene: Scene,
    rt: ScriptRuntime,
    /// Mission-select flow: per-tick coat-of-arms victory check (Str01–Str03, `WinBlazon`).
    flow: GameFlow,
    t: u64,
    log: String,
}

impl Ctx {
    fn run(&mut self, n: u64) {
        for _ in 0..n {
            if self.t > 0 {
                self.scene.step(self.t);
            }
            self.rt.tick(&mut self.scene);
            self.rt.apply(&mut self.scene);
            self.flow.check_blazon_victory(&mut self.rt, &self.scene);
            self.t += 1;
            let _ = self.rt.take_sound_events();
            for d in std::mem::take(&mut self.rt.host.dialog_boxes) {
                let _ = writeln!(self.log, "t{} DIALOG {d}", self.t);
            }
            for ev in self.rt.take_ui_events() {
                match ev {
                    UiEvent::Speech { .. } => {}
                    e => {
                        let _ = writeln!(self.log, "t{} {:?}", self.t, e);
                    }
                }
            }
            if let Some(o) = self.rt.outcome() {
                let _ = writeln!(self.log, "t{} OUTCOME {:?}", self.t, o);
                return;
            }
            if std::env::var("GOD").is_ok() {
                for h in self.scene.heroes() { self.scene.actions.invulnerable.insert(h); }
            }
        }
    }
    fn phase(&mut self, s: &str) {
        let _ = writeln!(self.log, "t{} == {s}", self.t);
    }
    fn hero_sprites(&self) -> Vec<usize> {
        self.rt
            .host
            .world
            .pcs
            .iter()
            .filter_map(|&e| {
                let en = &self.rt.host.world.entities[e];
                if en.present() && !en.hs() { en.sprite } else { None }
            })
            .collect()
    }
    fn teleport(&mut self, h: usize, pos: (f32, f32), layer: u16) {
        let area = self.scene.nav.as_ref().and_then(|n| n.locate(pos, Some(layer)));
        let sp = &mut self.scene.sprites[h];
        let a = sp.object().anchor;
        let Some(m) = sp.motion.as_deref_mut() else { return };
        m.pos = pos;
        m.area = area;
        if let Some(ar) = area {
            m.layer = self.scene.nav.as_ref().unwrap().areas[ar].layer;
        } else {
            m.layer = layer;
        }
        m.path.clear();
        m.next = 0;
        sp.pos = m.feet();
        sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    }
}

fn inside_point(loc: &rhviewer::script::world::Location) -> (f32, f32) {
    if loc.contains(loc.pos) {
        return loc.pos;
    }
    if let rhviewer::script::world::LocationKind::Sector { poly, .. } = &loc.kind {
        let n = poly.len() as f32;
        let c = poly.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 as f32 / n, a.1 + p.1 as f32 / n));
        if loc.contains(c) {
            return c;
        }
        // try points between centroid and each vertex
        for p in poly {
            for k in 1..10 {
                let f = k as f32 / 10.0;
                let q = (c.0 + (p.0 as f32 - c.0) * f, c.1 + (p.1 as f32 - c.1) * f);
                if loc.contains(q) {
                    return q;
                }
            }
        }
    }
    loc.pos
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&args[1]);
    std::fs::create_dir_all(&out).unwrap();
    let gd = test_game_data().expect("game data");
    let mut missions: Vec<String> = args[2..].to_vec();
    if missions.is_empty() {
        let dir = gd.require(&["DATA", "Levels"]).unwrap();
        missions = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".scb").map(str::to_string))
            .collect();
        missions.sort();
    }
    let passive: u64 = std::env::var("PASSIVE").ok().and_then(|v| v.parse().ok()).unwrap_or(25 * 240);
    for name in missions {
        eprintln!("== {name}");
        rhvm::COVER.with(|c| c.borrow_mut().clear());
        rhvm::CALLS.with(|c| c.borrow_mut().clear());
        let scene = Scene::load(&gd, &name).unwrap();
        let Some(rt) = ScriptRuntime::load(&gd, &scene).unwrap() else { continue };
        let mut flow = GameFlow::new(Campaign::load(&gd, 1).ok());
        flow.cinematics = false;
        flow.save_sidecars = false;
        let _ = flow.start_mission(&name, false);
        let mut c = Ctx { scene, rt, flow, t: 0, log: String::new() };
        c.rt.popup_auto_close = Some(5);
        c.rt.start(&c.scene);
        c.phase("passive");
        c.run(passive);
        for round in 0..3 {
            if c.rt.outcome().is_some() {
                break;
            }
            // zones
            c.phase(&format!("round {round}: zones"));
            let zones = c.rt.zones.clone();
            for (loc, ci) in zones {
                let l = c.rt.host.world.locations[loc].clone();
                let p = inside_point(&l);
                let cname = c.rt.vm.script.classes[ci].name.clone();
                for h in c.hero_sprites() {
                    let Some(m) = c.scene.sprites[h].motion.as_deref() else { continue };
                    let (back, bl) = (m.pos, m.layer);
                    c.teleport(h, p, l.layer);
                    c.run(8);
                    let inside = c.rt.occupancy_contains(loc, h);
                    let _ = writeln!(c.log, "t{} zone {cname} hero sprite {h} inside={inside}", c.t);
                    c.teleport(h, back, bl);
                    c.run(8);
                }
                if c.rt.outcome().is_some() {
                    break;
                }
            }
            // targets
            c.phase(&format!("round {round}: targets"));
            let nt = c.scene.world.targets.targets.len();
            for ti in 0..nt {
                let Some(h) = c.hero_sprites().first().copied() else { break };
                let evs = [
                    TargetEvent::Arrow { target: ti, hero: h },
                    TargetEvent::Interact { target: ti, hero: h, kind: TargetInteractKind::Lever },
                    TargetEvent::Interact { target: ti, hero: h, kind: TargetInteractKind::Kick },
                    TargetEvent::Interact { target: ti, hero: h, kind: TargetInteractKind::Search },
                    TargetEvent::Stone { target: ti, hero: h },
                    TargetEvent::Apple { target: ti, hero: h },
                    TargetEvent::Heal { target: ti, hero: h },
                    TargetEvent::Listen { target: ti, hero: h },
                ];
                for ev in evs {
                    if !c.scene.world.targets.targets[ti].active {
                        break;
                    }
                    c.scene.world.targets.events.push(ev);
                    c.run(30);
                }
            }
            // scrolls & bonuses
            c.phase(&format!("round {round}: scrolls"));
            for si in 0..c.scene.world.scrolls.scrolls.len() {
                if let Some(h) = c.hero_sprites().first().copied() {
                    c.scene.world.scrolls.collect_now(h, si, &mut c.scene.sprites);
                    c.run(30);
                }
            }
            for bi in 0..c.scene.world.bonuses.bonuses.len() {
                if let Some(h) = c.hero_sprites().first().copied() {
                    c.scene.world.bonuses.collect_now(h, bi, &mut c.scene.sprites);
                    c.run(10);
                }
            }
            c.run(25 * 30);
        }
        if c.rt.outcome().is_none() {
            c.phase("KO all NPCs");
            let npcs: Vec<usize> = c
                .rt
                .host
                .world
                .entities
                .iter()
                .filter(|e| e.kind == EntityKind::Soldier && e.present())
                .filter_map(|e| e.sprite)
                .collect();
            for s in npcs {
                c.scene.on_npc_hit(s, None, Hit { health: 0, ko: 2000 });
                c.run(3);
            }
            c.run(25 * 60);
        }
        if c.rt.outcome().is_none() && std::env::var("EXIT").is_ok() {
            c.phase("exit sectors");
            let nl = c.rt.host.world.locations.len();
            for li in 0..nl {
                let l = c.rt.host.world.locations[li].clone();
                if !l.is_sector() {
                    continue;
                }
                let p = inside_point(&l);
                for h in c.hero_sprites() {
                    c.teleport(h, p, l.layer);
                }
                c.run(100);
                if c.rt.outcome().is_some() {
                    let _ = writeln!(c.log, "EXIT via location {li} {:?}", l.name());
                    break;
                }
            }
        }
        let _ = writeln!(c.log, "END t{} outcome {:?} errors {:?}", c.t, c.rt.outcome(), &c.rt.errors[..c.rt.errors.len().min(5)]);
        let heroes = c.scene.heroes();
        for &e in &c.rt.host.world.pcs.clone() {
            let en = &c.rt.host.world.entities[e];
            let s = en.sprite;
            let _ = writeln!(
                c.log,
                "PC ent{e} {:?} present={} avail={} hs={} in_heroes={} mover={} ai_locked={} scripted={} hidden={}",
                en.profile,
                en.present(),
                en.character_available,
                en.hs(),
                s.is_some_and(|s| heroes.contains(&s)),
                s.is_some_and(|s| c.scene.sprites[s].motion.is_some()),
                en.ai_locked,
                en.scripted,
                s.is_some_and(|s| c.scene.sprites[s].hidden),
            );
        }
        for o in &c.rt.host.objectives {
            let _ = writeln!(c.log, "OBJ {o:?}");
        }
        let mut diags = c.rt.host.diagnostics.clone();
        diags.sort();
        diags.dedup();
        for d in diags.iter().take(60) {
            let _ = writeln!(c.log, "DIAG {d}");
        }
        let mut f = std::fs::File::create(out.join(format!("{name}.log"))).unwrap();
        f.write_all(c.log.as_bytes()).unwrap();
        let mut cov = String::new();
        rhvm::COVER.with(|cv| {
            let mut v: Vec<_> = cv.borrow().iter().copied().collect();
            v.sort();
            for (ci, pc) in v {
                let _ = writeln!(cov, "{} {}", c.rt.vm.script.classes[ci].name, pc);
            }
        });
        std::fs::write(out.join(format!("{name}.cov")), cov).unwrap();
        let mut calls = String::new();
        rhvm::CALLS.with(|cv| {
            for ((ci, f), n) in cv.borrow().iter() {
                let _ = writeln!(calls, "{} {} {}", c.rt.vm.script.classes[*ci].name, f, n);
            }
        });
        std::fs::write(out.join(format!("{name}.calls")), calls).unwrap();
    }
}
