//! cargo test --release --bin rhviewer mission_clicks -- --ignored --nocapture
use super::*;
use MouseButton::{Left, Right};
use rhviewer::{
    actions::NpcState,
    nav::LinkKind,
    ui::{CursorKind as Cursor, assets::RectI},
};
use std::collections::BTreeMap;

type Point = (f32, f32);

#[derive(Default)]
struct Report {
    passed: BTreeMap<&'static str, usize>,
    missing: BTreeMap<(&'static str, &'static str), usize>,
}

impl Report {
    fn count(&mut self, name: &'static str, result: Result<(), &'static str>) {
        match result {
            Ok(()) => *self.passed.entry(name).or_default() += 1,
            Err(reason) => *self.missing.entry((name, reason)).or_default() += 1,
        }
    }
}

// Sample the render placement and palette directly. Choosing test points
// through the same picker as the click would hide a broken hit area.
fn ink(sc: &Scene, i: usize, p: Point, tick: u64) -> bool {
    use rhviewer::formats::{KEY_SHADOW, KEY_TRANSPARENT, KEY_TRANSPARENT_ALT};
    let Some(pl) = sc.sprite_placement_at(i, tick) else { return false };
    let colour = sc
        .bank
        .as_ref()
        .unwrap()
        .pixel(pl.bank_frame, p.0.floor() as i32 - pl.x, p.1.floor() as i32 - pl.y);
    // A fog-of-war marker uses the shadow tint for its body [bin].
    !sc.sprites[i].hidden
        && match colour {
            None | Some(KEY_TRANSPARENT | KEY_TRANSPARENT_ALT) => false,
            Some(KEY_SHADOW) => sc.is_blipped(i),
            Some(_) => true,
        }
}

// Use a lying animation from this character's own bank. Save both the
// sprite and its visibility marker so the next case sees the original level.
fn lie_down(sc: &mut Scene, i: usize) -> Option<(rhviewer::scene::Sprite, bool)> {
    use rhviewer::actions::ids::{KO_LIE, KO_LIE_BOW, KO_LIE_SWORD};
    let sp = &sc.sprites[i];
    let obj = sp.object();
    let table = rhviewer::anim::AnimTable::new(obj);
    let (anim, group) = [KO_LIE, KO_LIE_SWORD, KO_LIE_BOW]
        .into_iter()
        .find_map(|a| Some((a, table.group(obj, a, 0)?)))?;
    let saved = (sp.clone(), sc.is_blipped(i));
    sc.set_blipped(i, false);
    let sp = &mut sc.sprites[i];
    sp.walk = None;
    sp.anim = anim;
    sp.group = group;
    Some(saved)
}

struct Mouse<'a> {
    sys: &'a TextSystem,
    view: (u32, u32),
    bindings: InputBindings,
    dbg: Debug,
    ms: u64,
}

impl<'a> Mouse<'a> {
    fn new(sys: &'a TextSystem, view: (u32, u32)) -> Self {
        Mouse { sys, view, bindings: InputBindings::wasd(), ms: 1000, dbg: Debug::default() }
    }

    fn send<C>(&mut self, s: &mut Session<C>, ev: Event, mods: Mod) -> Option<UiAction> {
        self.ms += 10;
        let result = s.handle_event(&ev, self.sys, &mut self.dbg, mods, self.ms, self.view, &self.bindings);
        s.sync_hud(self.sys);
        result
    }

    fn press<C>(&mut self, s: &mut Session<C>, sc: Scancode, k: Keycode) -> Option<UiAction> {
        self.send(s, key(sc, k), Mod::empty())
    }

    fn hover<C>(&mut self, s: &mut Session<C>, (x, y): Point) -> Cursor {
        self.send(s, motion(x, y), Mod::empty());
        s.hud.cursor
    }

    fn click<C>(&mut self, s: &mut Session<C>, btn: MouseButton, p: Point, mods: Mod) {
        self.hover(s, p);
        for ev in click(btn, p) {
            assert!(self.send(s, ev, mods).is_none());
        }
    }

    fn order<C>(&mut self, s: &mut Session<C>, p: Point, btn: MouseButton, cursor: Cursor, expected: QuickCommand) {
        self.ms += 1000;
        self.press(s, Scancode::Z, Keycode::Z);
        assert_eq!(s.quick_actions.planning(), Some(0));
        assert_eq!(self.hover(s, p), cursor, "{expected:?} at {p:?}");
        self.click(s, btn, p, Mod::empty());
        let mut actual = vec![];
        std::mem::take(&mut s.quick_actions).launch_all(0, |cmd| {
            actual.push(cmd.clone());
            true
        });
        assert_eq!(actual, [expected], "at {p:?}");
    }

    fn centre<C>(&self, s: &Session<C>, r: RectI) -> Point {
        (((r.x + r.w / 2) as f32) * s.ui_scale, ((r.y + r.h / 2) as f32) * s.ui_scale)
    }

    fn visible<C>(&self, s: &Session<C>, p: Point) -> bool {
        p.0 >= 0.
            && p.1 >= 0.
            && p.0 < self.view.0 as f32
            && p.1 < self.view.1 as f32
            && !s.hud.hits_interactive(self.sys, p.0 / s.ui_scale, p.1 / s.ui_scale)
    }

    fn focus<C>(&self, s: &mut Session<C>, at: Point) -> Point {
        s.cam = game::camera_on(&s.scene, self.view, s.cam.zoom, at);
        let p = s.cam.to_screen(at.0, at.1);
        (p.x.round(), p.y.round())
    }

    // Use real pixels, independently of the click picker. A second body on
    // the same pixel must lose on standing priority or draw order.
    fn body<C>(&self, s: &mut Session<C>, i: usize, down: bool) -> Option<Point> {
        let f = s.scene.feet_of(i);
        let c = self.focus(s, (f.0, f.1 - 24.));
        let tick = s.tick();
        let sc = &s.scene;
        let others: Vec<_> = sc
            .actions
            .heroes
            .keys()
            .chain(sc.actions.npcs.keys())
            .copied()
            .filter(|&j| j != i && !sc.sprites[j].hidden && !sc.actions.npcs.get(&j).is_some_and(|n| n.carried_by.is_some()))
            .filter(|&j| {
                let g = sc.feet_of(j);
                (g.0 - f.0).abs() < 120. && (g.1 - f.1).abs() < 120.
            })
            .collect();
        for dy in [0, -8, 8, 16, -16, 24, -24, 32] {
            for dx in [0, 4, -4, 8, -8, 12, -12] {
                let p = (c.0 + (dx as f32 * s.cam.zoom).round(), c.1 + (dy as f32 * s.cam.zoom).round());
                let at = s.to_map(p.0, p.1);
                if !self.visible(s, p) || !ink(sc, i, at, tick) {
                    continue;
                }
                if others
                    .iter()
                    .any(|&j| ink(sc, j, at, tick) && (down || sc.sprites[j].sort_y_at(tick) >= sc.sprites[i].sort_y_at(tick)))
                {
                    continue;
                }
                return Some(p);
            }
        }
        None
    }

    fn select<C>(&mut self, s: &mut Session<C>, h: usize, add: bool) -> Result<(), &'static str> {
        let p = self.body(s, h, false).ok_or("no exposed hero pixel")?;
        let slot = s.hud.heroes.iter().position(|x| x.sprite_idx == h).unwrap();
        assert_eq!(self.hover(s, p), Cursor::SelectHero(slot.min(4) as u8));
        let mut expected = if add { s.sel.heroes.clone() } else { vec![] };
        expected.push(h);
        self.click(s, Left, p, if add { Mod::LSHIFTMOD } else { Mod::empty() });
        assert_eq!(s.sel.heroes, expected);
        Ok(())
    }

    fn portrait<C>(&mut self, s: &mut Session<C>, h: usize) -> Result<(), &'static str> {
        let (_, r) = s
            .hud
            .portrait_rects()
            .into_iter()
            .find(|&(slot, _)| s.hud.heroes[slot].sprite_idx == h)
            .ok_or("off carousel")?;
        let p = self.centre(s, r);
        self.press(s, Scancode::X, Keycode::X);
        assert!(s.sel.heroes.is_empty());
        self.click(s, Left, p, Mod::empty());
        assert_eq!(s.sel.heroes, [h]);
        self.press(s, Scancode::Z, Keycode::Z);
        self.click(s, Right, p, Mod::empty());
        assert!(!s.quick_actions.any_first(), "right click through portrait");
        s.quick_actions = Default::default();
        Ok(())
    }

    fn group<C>(&mut self, s: &mut Session<C>, h: usize) -> Result<(), &'static str> {
        let other = s
            .scene
            .heroes()
            .into_iter()
            .find(|&j| j != h && self.body(s, j, false).is_some())
            .ok_or("no second exposed hero")?;
        self.select(s, other, true)?;
        let a = s.scene.feet_of(h);
        let b = s.scene.feet_of(other);
        self.focus(s, ((a.0 + b.0) / 2., (a.1 + b.1) / 2.));
        let lo = s.cam.to_screen(a.0.min(b.0) - 10., a.1.min(b.1) - 10.);
        let hi = s.cam.to_screen(a.0.max(b.0) + 10., a.1.max(b.1) + 10.);
        if !self.visible(s, (lo.x, lo.y)) || !self.visible(s, (hi.x, hi.y)) {
            return Err("box outside playfield");
        }
        self.press(s, Scancode::X, Keycode::X);
        self.send(s, click(Left, (lo.x, lo.y))[0].clone(), Mod::empty());
        self.hover(s, (hi.x, hi.y));
        self.send(s, click(Left, (hi.x, hi.y))[1].clone(), Mod::empty());
        let inside: Vec<_> = s
            .scene
            .heroes()
            .into_iter()
            .filter(|&i| {
                let f = s.scene.feet_of(i);
                let p = s.cam.to_screen(f.0, f.1);
                (lo.x..=hi.x).contains(&p.x) && (lo.y..=hi.y).contains(&p.y)
            })
            .collect();
        assert!(inside.contains(&h) && inside.contains(&other));
        assert_eq!(s.sel.heroes, inside);
        Ok(())
    }

    fn movement<C>(&mut self, s: &mut Session<C>) -> Result<(), &'static str> {
        let f = s.scene.feet_of(s.sel.heroes[0]);
        self.ms += 1000;
        for (dx, dy) in [(80., 0.), (-80., 0.), (0., 60.), (0., -60.), (40., 30.), (-40., -30.)] {
            let p = self.focus(s, (f.0 + dx, f.1 + dy));
            if !self.visible(s, p) || self.hover(s, p) != Cursor::Default {
                continue;
            }
            let at = s.to_map(p.0, p.1);
            if game::pick_character(&s.scene, at, s.tick()).is_some() {
                continue;
            }
            let sc = &s.scene;
            let nav = sc.nav.as_ref().ok_or("no nav")?;
            let Some((area, goal)) = nav.resolve(at, None, 32) else { continue };
            let from: Vec<_> = s.sel.heroes.iter().map(|&h| sc.feet_of(h)).collect();
            let goals = rhviewer::orders::group_targets(nav, area, goal, &from);
            if !s.sel.heroes.iter().zip(&goals).all(|(&h, &g)| {
                let m = sc.sprites[h].motion.as_ref().unwrap();
                let (a, Some(g)) = (area, g) else { return false };
                m.area == Some(a) && (m.pos.0 - g.0).hypot(m.pos.1 - g.1) > 5. && nav.find_path(a, m.pos, a, g).is_some()
            }) {
                continue;
            }
            for run in [false, true] {
                self.click(s, Right, p, Mod::empty());
                for (&h, &goal) in s.sel.heroes.iter().zip(&goals) {
                    let m = s.scene.sprites[h].motion.as_ref().unwrap();
                    assert_eq!(m.path.last().map(|pt| pt.pos), goal, "{h} at {at:?}");
                    assert_eq!(m.running, run);
                }
            }
            return Ok(());
        }
        Err("no shared reachable ground sample")
    }
    fn modals<C>(&mut self, s: &mut Session<C>, gd: &Gd, h: usize, report: &mut Report) {
        let p = self.body(s, h, false).unwrap();
        for name in ["story", "dialogue", "pause"] {
            self.press(s, Scancode::Z, Keycode::Z);
            match name {
                "story" => {
                    let Some(rt) = s.script.as_mut() else {
                        report.count(name, Err("no mission script"));
                        s.quick_actions = Default::default();
                        continue;
                    };
                    rt.host.open_popup(UiEvent::Popup { text: 0 });
                }
                "dialogue" => s.dialog_popups.push_back(Popup { text_override: Some("test".into()), ..Popup::default() }),
                _ => {
                    self.press(s, Scancode::Space, Keycode::Space);
                }
            }
            assert!(s.popup_open() || s.paused);
            if name == "pause" {
                s.quick_actions = Default::default();
                self.press(s, Scancode::X, Keycode::X);
                assert!(s.sel.heroes.is_empty());
                self.select(s, h, false).expect("selecting while paused");
                let tick = s.sim_tick;
                let moved = self.movement(s);
                assert!(s.paused && s.sim_tick == tick);
                self.press(s, Scancode::Space, Keycode::Space);
                assert!(!s.paused);
                report.count(name, moved);
                continue;
            }
            assert_eq!(self.hover(s, p), Cursor::Default);
            self.click(s, Right, p, Mod::empty());
            assert!(!s.quick_actions.any_first(), "{name} took a map order");
            s.quick_actions = Default::default();
            self.send(s, click(Left, p)[0].clone(), Mod::empty());
            assert!(s.sel.press.is_none(), "map press under {name}");
            self.send(s, click(Left, p)[1].clone(), Mod::empty());
            if name == "dialogue" {
                self.press(s, Scancode::Escape, Keycode::Escape);
            }
            assert!(!s.popup_open() && !s.paused);
            self.press(s, Scancode::X, Keycode::X);
            self.select(s, h, false).unwrap();
            report.count(name, Ok(()));
        }
        self.press(s, Scancode::X, Keycode::X);
        let mut flow = GameFlow::new(None);
        flow.state = State::Playing;
        let a = self.press(s, Scancode::Escape, Keycode::Escape).unwrap();
        assert_eq!(flow.on_ui(&a), Command::OpenMenu(MenuScreen::Pause));
        let mut menu = Menu::with_screen(gd, self.sys, MenuScreen::Pause).unwrap();
        for e in click(Right, p) {
            assert_eq!(flow.state, State::Paused);
            assert!(menu.handle_event(&scale_event(&e, s.ui_scale), self.sys, None).is_none());
        }
        let a = menu.handle_event(&key(Scancode::Escape, Keycode::Escape), self.sys, None).unwrap();
        flow.on_ui(&a);
        assert_eq!(flow.state, State::Playing);
        self.select(s, h, false).unwrap();
        report.count("menu", Ok(()));
    }

    fn edge<C>(&mut self, s: &mut Session<C>, hero: usize) -> Result<(), &'static str> {
        let map = (s.scene.backdrop.width as f32, s.scene.backdrop.height as f32);
        for at in [(0., 0.), map, (0., map.1), (map.0, 0.)] {
            self.focus(s, at);
            for y in 1..8 {
                for x in 1..10 {
                    let p = ((self.view.0 * x / 10) as f32, (self.view.1 * y / 10) as f32);
                    let q = s.to_map(p.0, p.1);
                    if self.visible(s, p)
                        && game::pick_character(&s.scene, q, s.tick()).is_none()
                        && s.scene.nav.as_ref().is_some_and(|n| n.locate(q, None).is_some())
                        && self.hover(s, p) == Cursor::Default
                    {
                        self.order(
                            s,
                            p,
                            Right,
                            Cursor::Default,
                            QuickCommand::Move {
                                hero,
                                target: q,
                                run: false,
                            },
                        );
                        return Ok(());
                    }
                }
            }
        }
        Err("no walkable corner sample")
    }

    fn overlap<C>(&mut self, s: &mut Session<C>, hero: usize) -> Result<(), &'static str> {
        let mut ids: Vec<_> = s
            .scene
            .actions
            .npcs
            .keys()
            .copied()
            .filter(|&i| {
                s.scene.is_hostile_npc(i)
                    && !s.scene.sprites[i].hidden
                    && !s.scene.actions.npcs[&i].down()
                    && s.context_valid(hero, i, false)
            })
            .collect();
        ids.sort_unstable();
        let &[back, ref rest @ ..] = ids.as_slice() else {
            return Err("no hostile");
        };
        let (target, p) = rest
            .iter()
            .find_map(|&i| Some((i, self.body(s, i, false)?)))
            .ok_or("no second exposed hostile")?;
        // Two standing guards with identical pixels and depth. Renderer tie-break is index.
        let copy = s.scene.sprites[target].clone();
        let saved = std::mem::replace(&mut s.scene.sprites[back], copy);
        let was_blipped = s.scene.is_blipped(back);
        s.scene.set_blipped(back, s.scene.is_blipped(target));
        assert!(ink(&s.scene, back, s.to_map(p.0, p.1), s.tick()));
        self.order(
            s,
            p,
            Right,
            Cursor::Attack,
            QuickCommand::Context {
                hero,
                target,
                modifier: false,
            },
        );
        s.scene.sprites[back] = saved;
        s.scene.set_blipped(back, was_blipped);
        Ok(())
    }

    fn guard<C>(&mut self, s: &mut Session<C>, hero: usize, down: bool) -> Result<(), &'static str> {
        let mut ids: Vec<_> = s
            .scene
            .actions
            .npcs
            .keys()
            .copied()
            .filter(|&i| s.scene.is_hostile_npc(i) && !s.scene.sprites[i].hidden && !s.scene.actions.npcs[&i].down())
            .collect();
        ids.sort_unstable();
        for target in ids {
            let old = s.scene.actions.npcs[&target].state;
            let pose = if down {
                let Some(saved) = lie_down(&mut s.scene, target) else { continue };
                s.scene.actions.npcs.get_mut(&target).unwrap().state = NpcState::KnockedOut { until: 500 };
                Some(saved)
            } else {
                None
            };
            let order = s.scene.npc_context_order(hero, target, false);
            let point = self.body(s, target, down);
            let valid = order.is_ok_and(|o| s.scene.can_order(hero, o, target).is_ok());
            if let (Some(p), true) = (point, valid) {
                self.order(
                    s,
                    p,
                    Right,
                    match order {
                        Ok(Order::Tie) => Cursor::Tie,
                        Ok(Order::Search) => Cursor::TargetSkill,
                        _ if down => Cursor::Interact,
                        _ => Cursor::Attack,
                    },
                    QuickCommand::Context {
                        hero,
                        target,
                        modifier: false,
                    },
                );
            }
            s.scene.actions.npcs.get_mut(&target).unwrap().state = old;
            if let Some((sprite, blip)) = pose {
                s.scene.sprites[target] = sprite;
                s.scene.set_blipped(target, blip);
            }
            if point.is_some() && valid {
                return Ok(());
            }
        }
        Err("no exposed actionable hostile")
    }

    fn teammate<C>(&mut self, s: &mut Session<C>, hero: usize) -> Result<(), &'static str> {
        let target = s.scene.heroes().into_iter().find(|&i| i != hero).ok_or("solo")?;
        let (sprite, blip) = lie_down(&mut s.scene, target).ok_or("no teammate knockout pose")?;
        let old = s.scene.actions.heroes[&target].state;
        s.scene.actions.heroes.get_mut(&target).unwrap().state = Some(NpcState::KnockedOut { until: 500 });
        let p = self.body(s, target, true);
        let valid = s.scene.can_order(hero, Order::Revive, target).is_ok();
        if let (Some(p), true) = (p, valid) {
            self.order(
                s,
                p,
                Right,
                Cursor::Revive,
                QuickCommand::Context {
                    hero,
                    target,
                    modifier: false,
                },
            );
        }
        s.scene.actions.heroes.get_mut(&target).unwrap().state = old;
        s.scene.sprites[target] = sprite;
        s.scene.set_blipped(target, blip);
        if !valid {
            return Err("cannot revive");
        }
        p.map(|_| ()).ok_or("teammate obscured")
    }

    fn ability<C>(&mut self, s: &mut Session<C>, order: Order) -> Result<(), &'static str> {
        let (hero, k, r) = s
            .hud
            .action_slots
            .iter()
            .filter(|x| x.usable && s.scene.slot_order(x.hero, x.slot) == Some(order))
            .find_map(|x| Some((x.hero, x.slot, s.hud.hero_slot_rect(x.hero, x.slot)?)))
            .ok_or("no visible usable slot")?;
        self.select(s, hero, false)?;
        let mut targets = if order == Order::Heal {
            s.scene.heroes()
        } else {
            s.scene.actions.npcs.keys().copied().collect()
        };
        targets.sort_by_key(|&i| (i == hero, i));
        for target in targets {
            let Some(p) = self.body(s, target, false) else { continue };
            let saved = if order == Order::Heal {
                Some(std::mem::replace(&mut s.scene.actions.heroes.get_mut(&target).unwrap().health, 25))
            } else {
                None
            };
            let valid = s.scene.can_order(hero, order, target).is_ok();
            if valid {
                let cursor = if order == Order::Heal {
                    Cursor::Item(order, true)
                } else if s.scene.target_in_bow_range(hero, target) {
                    Cursor::Target
                } else {
                    Cursor::TargetWalk
                };
                self.click(s, Left, self.centre(s, r), Mod::empty());
                assert_eq!(s.armed, Some(order));
                self.press(s, Scancode::Escape, Keycode::Escape);
                assert_eq!(s.armed, None);
                let (sc, key) = [(Scancode::G, Keycode::G), (Scancode::H, Keycode::H), (Scancode::J, Keycode::J)][k];
                self.press(s, sc, key);
                assert_eq!(s.armed, Some(order));
                if order == Order::Heal
                    && let Some((_, rect)) = s.hud.portrait_rects().into_iter().find(|&(slot, _)| s.hud.heroes[slot].sprite_idx == target)
                {
                    self.order(s, self.centre(s, rect), Left, cursor, QuickCommand::Action { hero, order, target });
                    assert_eq!(s.sel.heroes, [hero]);
                    self.press(s, sc, key);
                }
                self.order(s, p, Left, cursor, QuickCommand::Action { hero, order, target });
                assert_eq!(s.armed, None);
                assert_eq!(s.sel.heroes, [hero]);
            }
            if let Some(hp) = saved {
                s.scene.actions.heroes.get_mut(&target).unwrap().health = hp;
            }
            if valid {
                return Ok(());
            }
        }
        Err("no exposed legal ability target")
    }

    // At 1:1 even a pixel just beyond a pickup must belong to the ground.
    fn pickup_edge<C>(&mut self, s: &mut Session<C>, hero: usize, scroll: bool) -> Result<(), &'static str> {
        let sc = &s.scene;
        let sprites: Vec<_> = if scroll {
            sc.world
                .scrolls
                .scrolls
                .iter()
                .filter(|x| !x.collected)
                .filter_map(|x| x.sprite)
                .collect()
        } else {
            sc.world
                .bonuses
                .bonuses
                .iter()
                .filter(|x| sc.can_collect_bonus(hero, x.index))
                .filter_map(|x| x.sprite)
                .collect()
        };
        for i in sprites {
            if s.scene.sprites[i].hidden {
                continue;
            }
            let Some((x, y, w, h)) = rhviewer::scene::sprite_rect_at(&s.scene.sprites[i], &s.scene.frame_sizes, s.tick()) else {
                continue;
            };
            for at in [(x - 2., y + h / 2.), (x + w + 2., y + h / 2.)] {
                let p = self.focus(s, at);
                let q = s.to_map(p.0, p.1);
                let sc = &s.scene;
                if !self.visible(s, p)
                    || game::pick_character(sc, q, s.tick()).is_some()
                    || sc.door_at(q).is_some()
                    || sc.crossing_at(hero, q).is_some()
                    || sc.target_at_tick(q, s.tick()).is_some()
                {
                    continue;
                }
                if sc.sprites.iter().any(|sp| {
                    !sp.hidden
                        && matches!(sp.kind, rhviewer::scene::SpriteKind::Bonus | rhviewer::scene::SpriteKind::Scroll)
                        && rhviewer::scene::sprite_contains_point(sp, &sc.frame_sizes, q, s.tick(), 0.)
                }) {
                    continue;
                }
                if sc.nav.as_ref().is_some_and(|n| n.locate(q, None).is_some()) {
                    self.order(
                        s,
                        p,
                        Right,
                        Cursor::Default,
                        QuickCommand::Move {
                            hero,
                            target: q,
                            run: false,
                        },
                    );
                    return Ok(());
                }
            }
        }
        Err("no bare ground beside pickup")
    }

    fn world<C>(&mut self, s: &mut Session<C>, hero: usize, name: &str) -> Result<(), &'static str> {
        let sc = &s.scene;
        let nav = sc.nav.as_ref().ok_or("no nav")?;
        let mut samples = vec![];
        let sample = |sprite: Option<usize>| {
            let i = sprite?;
            let sp = &sc.sprites[i];
            let (x, y, w, h) = rhviewer::scene::sprite_rect_at(sp, &sc.frame_sizes, s.tick())?;
            // A floating icon can have a transparent centre (Emb01 bonus 0).
            [(0.5, 0.5), (0.5, 0.75), (0.5, 0.25), (0.25, 0.5), (0.75, 0.5)]
                .into_iter()
                .map(|(u, v)| (x + w * u, y + h * v))
                .find(|&p| ink(sc, i, p, s.tick()))
        };
        match name {
            "scroll" => {
                for x in &sc.world.scrolls.scrolls {
                    if !x.collected
                        && let Some(p) = sample(x.sprite)
                    {
                        samples.push((p, Cursor::Interact, QuickCommand::Collect { hero, scroll: x.index }))
                    }
                }
            }
            "bonus" => {
                for x in &sc.world.bonuses.bonuses {
                    if sc.can_collect_bonus(hero, x.index)
                        && !sc.world.bonuses.is_trophy(x.index)
                        && let Some(p) = sample(x.sprite)
                    {
                        samples.push((p, Cursor::Interact, QuickCommand::Bonus { hero, bonus: x.index }))
                    }
                }
            }
            "object" => {
                for x in &sc.world.targets.targets {
                    if let (Some(kind), Some(p)) = (sc.target_interact_kind(hero, x.index), sample(x.sprite)) {
                        samples.push((p, game::target_cursor(kind, sc.named_hero(hero)), QuickCommand::Interact { hero, target: x.index }))
                    }
                }
            }
            "door" => {
                for (di, d) in sc.level.buildings.iter().flat_map(|b| &b.doors).enumerate() {
                    if let Some(link) = nav.door_links[di]
                        && nav.is_door_open_for_pc(link)
                        && nav.links[link].trigger_active
                        && d.poly.len() >= 3
                    {
                        let n = d.poly.len() as f32;
                        let p = d.poly.iter().fold((0., 0.), |(x, y), &(a, b)| (x + a as f32 / n, y + b as f32 / n));
                        if !rhviewer::formats::level::point_in_poly(&d.poly, p.0, p.1) {
                            continue;
                        }
                        samples.push((p, Cursor::Door, QuickCommand::Door { hero, link, run: false }))
                    }
                }
            }
            "ladder" => {
                for l in &nav.links {
                    if matches!(l.kind, LinkKind::Lift { kind: 2 })
                        && l.enabled
                        && nav.locate(l.b.pos, None) == Some(l.b.area)
                    {
                        samples.push((l.b.pos, Cursor::Climb, QuickCommand::Move { hero, target: l.b.pos, run: false }))
                    }
                }
            }
            _ => unreachable!(),
        }
        if samples.is_empty() {
            return Err("no eligible level element");
        }
        for (at, cursor, mut cmd) in samples {
            let p = self.focus(s, at);
            if !self.visible(s, p) {
                continue;
            }
            let q = s.to_map(p.0, p.1);
            if let QuickCommand::Move { target, .. } = &mut cmd {
                *target = q;
                if s.scene.nav.as_ref().is_none_or(|n| n.areas[n.locate(q, None).unwrap_or(0)].lift != 2) {
                    continue;
                }
            }
            let sc = &s.scene;
            if game::pick_character(sc, q, s.tick()).is_some() {
                continue;
            }
            // A bonus by the ladder takes precedence at distant zoom.
            if matches!(cmd, QuickCommand::Move { .. })
                && let Some(bonus) = sc.bonus_at_tick(q, s.tick())
            {
                let hand = if sc.can_collect_bonus(hero, bonus) {
                    Cursor::Interact
                } else {
                    Cursor::InteractDisabled
                };
                self.order(s, p, Right, hand, QuickCommand::Bonus { hero, bonus });
                continue;
            }
            let exposed = match cmd {
                QuickCommand::Collect { scroll, .. } => ink(sc, sc.world.scrolls.scrolls[scroll].sprite.unwrap(), q, s.tick()),
                QuickCommand::Bonus { bonus, .. } => ink(sc, sc.world.bonuses.bonuses[bonus].sprite.unwrap(), q, s.tick()),
                QuickCommand::Interact { target, .. } => ink(sc, sc.world.targets.targets[target].sprite.unwrap(), q, s.tick()),
                QuickCommand::Door { .. } => sc.crossing_at(hero, q).is_none(),
                QuickCommand::Move { .. } => sc.door_at(q).is_none(),
                _ => unreachable!(),
            };
            if exposed {
                self.order(s, p, Right, cursor, cmd);
                return Ok(());
            }
        }
        Err("no exposed sample")
    }
}

#[test]
#[ignore = "loads all installed missions on software surfaces"]
fn mission_clicks() {
    let gd = rhviewer::gamedata::test_game_data().expect("install game or set RH_GAME_DIR");
    let mut names: Vec<_> = std::fs::read_dir(gd.require(&["DATA", "Levels"]).unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter_map(|n| n.strip_suffix(".rhm").map(str::to_owned))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    let report = check(
        &gd,
        &names,
        &[((1024, 768), 1., 1.), ((1600, 900), 0.6, 1.25), ((1920, 1080), 1.5, 1.5)],
    );
    for name in [
        "mission", "portrait", "group", "move", "guard", "down", "teammate", "overlap", "door", "ladder", "object", "scroll", "bonus",
        "bow", "heal", "edge", "story", "dialogue", "pause", "menu",
    ] {
        assert!(report.passed.contains_key(name), "no coverage for {name}");
    }
}

#[test]
fn portrait_pause_heal_and_pickup_boundaries() {
    let Some(gd) = rhviewer::gamedata::test_game_data() else {
        eprintln!("game data unavailable");
        return;
    };
    let report = check(
        &gd,
        &["Emb04_FoA_MP".into(), "EmbTut_FoC_EC".into(), "H03_Der_MK".into()],
        &[((1024, 768), 1., 1.)],
    );
    for name in ["portrait", "pause", "heal", "beside bonus", "beside scroll"] {
        assert!(report.passed.contains_key(name), "no coverage for {name}");
    }
}

#[test]
fn unarmed_ground_click_beside_bow_target() {
    let Some(gd) = rhviewer::gamedata::test_game_data() else {
        eprintln!("game data unavailable");
        return;
    };
    let report = check(&gd, &["Tac04_FoA_EC".into()], &[((1600, 900), 0.6, 1.25)]);
    assert_eq!(report.passed.get("move"), Some(&1));
}

/// Ends the intro's input lock.
fn unlock_input<C>(s: &mut Session<C>) {
    if let Some(rt) = s.script.as_mut() {
        rt.host.user_locked = false;
    }
}

type Display = ((u32, u32), f32, f32);

fn check(gd: &Gd, names: &[String], displays: &[Display]) -> Report {
    let bank = SpriteBank::open_game_shared(gd).unwrap();
    let mut sys = TextSystem::load(gd).unwrap();
    let mut report = Report::default();
    for &(view, zoom, scale) in displays {
        eprintln!("view {view:?} zoom {zoom} scale {scale}");
        for name in names {
            let canvas = Canvas::from_surface(Surface::new(view.0, view.1, PixelFormat::RGBA32).unwrap()).unwrap();
            let creator = canvas.texture_creator();
            let mut s = Session::load(
                &test_args(),
                gd,
                &bank,
                &creator,
                &mut sys,
                name,
                view,
                &MenuSettings::default(),
                None,
            )
            .unwrap();
            s.cam.zoom = zoom;
            s.ui_scale = scale;
            let mut m = Mouse::new(&sys, view);
            m.send(
                &mut s,
                Event::Window {
                    timestamp: 0,
                    window_id: 0,
                    win_event: sdl3::event::WindowEvent::Resized(view.0 as i32, view.1 as i32),
                },
                Mod::empty(),
            );
            for _ in 0..32 {
                if !s.popup_open() {
                    break;
                }
                m.press(&mut s, Scancode::Escape, Keycode::Escape);
            }
            assert!(!s.popup_open());
            if name.eq_ignore_ascii_case(rhviewer::campaign::OUTRO_FILE) {
                report.count("mission", Err("epilogue input lock"));
                continue;
            }
            // The clicks are tested on the start position, under the intro's lock.
            unlock_input(&mut s);
            let Some(h) = s.scene.heroes().into_iter().find(|&i| m.body(&mut s, i, false).is_some()) else {
                report.count("mission", Err("no exposed hero"));
                continue;
            };
            report.count("mission", Ok(()));
            m.press(&mut s, Scancode::X, Keycode::X);
            m.select(&mut s, h, false).unwrap();
            report.count("portrait", m.portrait(&mut s, h));
            m.modals(&mut s, gd, h, &mut report);
            report.count("edge", m.edge(&mut s, h));
            report.count("overlap", m.overlap(&mut s, h));
            report.count("guard", m.guard(&mut s, h, false));
            report.count("down", m.guard(&mut s, h, true));
            report.count("teammate", m.teammate(&mut s, h));
            for kind in ["scroll", "bonus", "object", "door", "ladder"] {
                report.count(kind, m.world(&mut s, h, kind));
            }
            if zoom >= 1. {
                report.count("beside scroll", m.pickup_edge(&mut s, h, true));
                report.count("beside bonus", m.pickup_edge(&mut s, h, false));
            }
            report.count("bow", m.ability(&mut s, Order::Shoot));
            report.count("heal", m.ability(&mut s, Order::Heal));
            m.select(&mut s, h, false).unwrap();
            report.count("group", m.group(&mut s, h));
            report.count("move", m.movement(&mut s));
        }
    }
    eprintln!(
        "{} missions, passed {:?}, unavailable {:?}",
        names.len(),
        report.passed,
        report.missing
    );
    report
}

#[test]
fn shield_selects_a_teammate_then_aims_and_records_both() {
    let Some((g, mut sys)) = TestGame::new() else { return };
    let mut s = g.mission(&mut sys, "H02_Not_EC");
    let mut m = Mouse::new(&sys, (1280, 720));
    play(&mut s, 1.);
    s.paused = true;
    let hero = s.scene.heroes().into_iter().find(|&h| s.scene.sprites[h].label.starts_with("WillScarlet")).unwrap();
    let slot = (0..3).find(|&k| s.scene.slot_order(hero, k) == Some(Order::Shield)).unwrap();
    s.sel.heroes = vec![hero];
    s.quick_actions.plan_slot(0);
    s.arm_slot(slot);
    let (target, p) = s.scene.heroes().into_iter().filter(|&t| t != hero)
        .find_map(|t| Some((t, m.body(&mut s, t, false)?))).unwrap();
    assert_eq!(m.hover(&mut s, p).cur_id(), 0x62);
    m.click(&mut s, Left, p, Mod::empty());
    assert_eq!(s.hud.shield_aim, Some((hero, target)));
    assert!(!s.quick_actions.has(hero, 0));
    let aim = (p.0 + 90., p.1);
    assert_eq!(m.hover(&mut s, aim).cur_id(), 0xf6);
    let at = s.to_map(aim.0, aim.1);
    m.click(&mut s, Left, aim, Mod::empty());
    assert_eq!(s.hud.shield_aim, None);
    assert_eq!(s.armed, None);
    let expected = QuickCommand::Protect { hero, target, at };
    assert!(s.quick_command_valid(&expected));
    assert!(s.quick_actions.launch(hero, 0, |c| *c == expected));
    s.step_quick_action();
    assert_eq!(s.scene.shield_protege(hero), Some(target));
}

#[test]
fn paused_formation_ground_click_queue_and_shield() {
    let Some((g, mut sys)) = TestGame::new() else { return };
    let view = (1280, 720);
    let mut s = g.mission(&mut sys, "H02_Not_EC");
    let mut m = Mouse::new(&sys, view);
    play(&mut s, 1.);
    s.paused = true;
    let heroes = s.scene.heroes();
    let h = *heroes
        .iter()
        .find(|&&i| s.scene.sprites[i].label.starts_with("WillScarlet"))
        .unwrap();
    let k = (0..3).find(|&k| s.scene.slot_order(h, k) == Some(Order::Shield)).unwrap();
    s.sel.heroes = vec![h];
    let f = s.scene.feet_of(h);
    for button in [false, true] {
        s.scene.order_shield(h, Some((f.0 + 100., f.1)), None).unwrap();
        s.sync_hud(&sys);
        assert!(s.hud.action_slots.iter().any(|a| a.hero == h && a.slot == k && a.armed));
        if button {
            let p = m.centre(&s, s.hud.hero_slot_rect(h, k).unwrap());
            m.click(&mut s, Left, p, Mod::empty());
        } else {
            s.arm_slot(k);
        }
        assert!(!s.scene.shield_raised(h));
        assert_eq!(s.armed, None);
        s.scene.cancel_actions(&[h]);
    }
    s.sel.heroes = heroes[..2].to_vec();
    m.focus(&mut s, f);
    let (a, b, spots) = (-4..=4)
        .flat_map(|i| (-4..=4).map(move |j| (i, j)))
        .find_map(|(i, j)| {
            let a = s.cam.to_screen(f.0 + i as f32 * 32., f.1 + j as f32 * 24.);
            let (a, b) = ((a.x, a.y), (a.x + 55., a.y));
            if !m.visible(&s, a) || !m.visible(&s, b) || !s.empty_ground(s.to_map(a.0, a.1), s.tick()) {
                return None;
            }
            let spots = formation::line(&s.scene, &s.sel.heroes, s.to_map(a.0, a.1), s.to_map(b.0, b.1))?;
            Some((a, b, spots))
        })
        .unwrap();
    // Playtest: left drag box-selects, right drag over empty ground forms the group up.
    let drag = |m: &mut Mouse, s: &mut Session<_>, btn| {
        m.send(s, click(btn, a)[0].clone(), Mod::empty());
        m.hover(s, b);
        m.send(s, click(btn, b)[1].clone(), Mod::empty());
    };
    let begin = |m: &mut Mouse, s: &mut Session<_>| {
        m.send(s, click(Right, a)[0].clone(), Mod::empty());
        let mut ev = motion(b.0, b.1);
        if let Event::MouseMotion { mousestate, xrel, .. } = &mut ev {
            *mousestate = sdl3::mouse::MouseState::from_sdl_state(4);
            *xrel = b.0 - a.0;
        }
        m.send(s, ev, Mod::empty());
        assert!(s.sel.line_drag.is_some());
    };
    let picked = s.sel.heroes.clone();
    let cam = (s.cam.x, s.cam.y);
    let hud = m.centre(&s, s.hud.portrait_rects()[0].1);
    // The middle button takes over panning, even during a right drag.
    begin(&mut m, &mut s);
    m.send(&mut s, click(MouseButton::Middle, b)[0].clone(), Mod::empty());
    let mut pan = motion(b.0 + 20., b.1);
    if let Event::MouseMotion { mousestate, xrel, .. } = &mut pan {
        *mousestate = sdl3::mouse::MouseState::from_sdl_state(6);
        *xrel = 20.;
    }
    m.send(&mut s, pan, Mod::empty());
    assert!(s.cam.x < cam.0);
    m.send(&mut s, click(Right, b)[1].clone(), Mod::empty());
    m.send(&mut s, click(MouseButton::Middle, b)[1].clone(), Mod::empty());
    (s.cam.x, s.cam.y) = cam;
    let mut interrupted = Vec::new();
    for reason in ["focus", "HUD", "Escape", "arm"] {
        s.quick_actions.plan_slot(0);
        begin(&mut m, &mut s);
        match reason {
            "focus" => {
                m.send(&mut s, Event::Window {
                    timestamp: 0, window_id: 0, win_event: sdl3::event::WindowEvent::FocusLost,
                }, Mod::empty());
            }
            "HUD" => { m.send(&mut s, click(Right, hud)[1].clone(), Mod::empty()); }
            "Escape" => {
                s.hud.show_walk_overlay = true;
                m.press(&mut s, Scancode::Escape, Keycode::Escape);
                assert!(!s.hud.show_walk_overlay);
            }
            _ => {
                s.arm_hero_slot(h, k);
                assert_eq!(s.armed, Some(Order::Shield));
            }
        }
        m.send(&mut s, click(Right, b)[1].clone(), Mod::empty());
        if s.quick_actions.any_first() {
            interrupted.push(reason);
        }
        s.quick_actions = Default::default();
        s.armed = None;
        s.sel.heroes = picked.clone();
    }
    assert!(interrupted.is_empty(), "cancelled drags issued orders: {interrupted:?}");
    assert_eq!((s.cam.x, s.cam.y), cam);
    m.press(&mut s, Scancode::V, Keycode::V);
    drag(&mut m, &mut s, Right);
    assert_eq!(s.quick_actions.markers(&s.scene, &picked, None, 0).len(), 2);
    assert!(!s.sel.append);
    s.quick_actions = Default::default();
    m.send(&mut s, key_up(Scancode::V, Keycode::V), Mod::empty());
    s.quick_actions.plan_slot(0);
    s.armed = Some(Order::Shoot);
    drag(&mut m, &mut s, Right);
    assert!(!s.quick_actions.any_first());
    s.armed = None;
    let (cam, picked) = ((s.cam.x, s.cam.y), s.sel.heroes.clone());
    drag(&mut m, &mut s, Left);
    assert!(!s.quick_actions.any_first(), "a left drag never forms a line");
    s.sel.heroes = picked;
    drag(&mut m, &mut s, Right);
    assert_eq!((s.cam.x, s.cam.y), cam, "a formation drag does not pan");
    assert_eq!(s.quick_actions.launch_all(0, |_| true), 2);
    let commands = s.quick_actions.next(&s.scene, |_| false);
    for (hero, area, target) in spots {
        assert!(commands.iter().any(|c| *c
            == QuickCommand::MoveInto {
                hero,
                area,
                target,
                run: false
            }));
    }
    s.quick_actions = Default::default();
    m.click(&mut s, Left, a, Mod::empty());
    assert_eq!(s.sel.heroes.len(), 2);
    s.script.as_mut().unwrap().host.open_popup(UiEvent::Popup { text: 0 });
    m.click(&mut s, Left, a, Mod::empty());
    m.click(&mut s, Left, a, Mod::empty());
    assert_eq!(s.sel.heroes.len(), 2, "closing a story interrupts the double click");
    m.click(&mut s, Left, a, Mod::empty());
    assert!(s.sel.heroes.is_empty());
    let (_, rect) = s
        .hud
        .portrait_rects()
        .into_iter()
        .find(|&(i, _)| s.hud.heroes[i].sprite_idx == h)
        .unwrap();
    for mut ev in click(Left, m.centre(&s, rect)) {
        if let Event::MouseButtonUp { clicks, .. } = &mut ev {
            *clicks = 2;
        }
        m.send(&mut s, ev, Mod::empty());
    }
    assert_eq!(s.sel.heroes, [h], "portrait double click centres the hero");
    m.focus(&mut s, f);
    m.press(&mut s, Scancode::V, Keycode::V);
    m.click(&mut s, Right, a, Mod::empty());
    assert_eq!(s.quick_actions.markers(&s.scene, &[h], None, 0).len(), 1);
    m.send(
        &mut s,
        key_up(Scancode::V, Keycode::V),
        Mod::empty(),
    );
    m.click(&mut s, Right, a, Mod::empty());
    assert!(!s.quick_actions.is_playing());

    // The same exposed body: the dagger for Will, grey until Ctrl is held, and the rope for a rope user.
    let mut guards: Vec<_> = s
        .scene
        .actions
        .npcs
        .keys()
        .copied()
        .filter(|&v| s.scene.is_hostile_npc(v) && !s.scene.sprites[v].hidden)
        .collect();
    guards.sort_unstable();
    let (target, p) = guards
        .into_iter()
        .find_map(|v| {
            lie_down(&mut s.scene, v)?;
            let n = s.scene.actions.npcs.get_mut(&v)?;
            n.money = 0;
            n.state = NpcState::KnockedOut { until: 500 };
            if s.scene.can_order(h, Order::Finish, v).is_err() {
                return None;
            }
            Some((v, m.body(&mut s, v, true)?))
        })
        .unwrap();
    assert_eq!(m.hover(&mut s, p), Cursor::Finish(false));
    s.quick_actions.plan_slot(0);
    m.click(&mut s, Right, p, Mod::LCTRLMOD);
    s.ctrl_held = true;
    s.sync_hud(m.sys);
    assert_eq!(s.hud.cursor, Cursor::Finish(true));
    let finish = QuickCommand::Action { hero: h, order: Order::Finish, target };
    assert!(s.quick_actions.launch(h, 0, |c| *c == finish));
    s.quick_actions = Default::default();
    // Without the key he leaves the man alone.
    assert_eq!(m.hover(&mut s, p), Cursor::Finish(false));
    m.click(&mut s, Right, p, Mod::empty());
    assert!(s.scene.order_context(h, target, false).is_err());
    let roper = heroes
        .into_iter()
        .find(|&id| s.scene.can_order(id, Order::Tie, target).is_ok())
        .unwrap();
    s.sel.heroes = vec![roper];
    assert_eq!(m.hover(&mut s, p), Cursor::Tie);
    s.quick_actions.plan_slot(0);
    m.click(&mut s, Right, p, Mod::LSHIFTMOD);
    assert!(s.quick_actions.launch(roper, 0, |c| *c
        == QuickCommand::Context {
            hero: roper,
            target,
            modifier: true
        }));
}

/// Round 54: formation line skips downed/netted heroes and stays on elevated wall layers near edges;
/// V + double right click upgrades to run without aborting subsequent queued orders; Shield stays
/// raised in plan mode and when a move order fails, and drops when a move succeeds.
#[test]
fn round54_formation_v_queue_and_shield_fixes() {
    let Some((g, mut sys)) = TestGame::new() else { return };
    let view = (1280, 720);
    let mut s = g.mission(&mut sys, "H02_Not_EC");
    let mut m = Mouse::new(&sys, view);
    play(&mut s, 0.5);
    let heroes = s.scene.heroes();
    let f = s.scene.feet_of(heroes[0]);

    s.scene.actions.heroes.get_mut(&heroes[2]).unwrap().state = Some(NpcState::KnockedOut { until: 500 });
    let spots = formation::line(&s.scene, &heroes[..3], (f.0 - 30., f.1), (f.0 + 30., f.1))
        .expect("able heroes should still form a line");
    assert_eq!(spots.len(), 2);
    assert!(spots.iter().all(|&(h, _, _)| h != heroes[2]));
    s.scene.actions.heroes.get_mut(&heroes[2]).unwrap().state = None;

    {
        let nav = s.scene.nav.as_ref().unwrap();
        let (wall_area, p0, p1) = (0..nav.areas.len())
            .find_map(|ai| {
                let a = &nav.areas[ai];
                if a.layer == 0 || a.interior || a.outline.is_empty() {
                    return None;
                }
                let p0 = a.nearest_free(a.outline[0], nav.half, 16)?;
                if heroes.iter().filter(|&&h| s.scene.can_walk_to(h, ai, p0)).count() < 2 {
                    return None;
                }
                let p1 = a.outline.iter().find_map(|&v| {
                    let (dx, dy) = (v.0 - p0.0, v.1 - p0.1);
                    let len = dx.hypot(dy);
                    if len < 35.0 {
                        return None;
                    }
                    let beyond = (v.0 + dx / len * 6.0, v.1 + dy / len * 6.0);
                    nav.locate(beyond, None)
                        .is_some_and(|oa| nav.areas[oa].layer == 0)
                        .then_some(beyond)
                })?;
                Some((ai, p0, p1))
            })
            .expect("wall walk reachable by 2 heroes with edge over layer 0");
        let a = &nav.areas[wall_area];
        let able: Vec<usize> = heroes
            .iter()
            .copied()
            .filter(|&h| s.scene.can_walk_to(h, wall_area, p0))
            .take(2)
            .collect();
        let wall_spots = formation::line(&s.scene, &able, p0, p1).expect("wall formation");
        assert!(
            wall_spots.iter().all(|&(_, area, _)| nav.areas[area].layer == a.layer),
            "hero dropped off wall layer {}: {:?}",
            a.layer,
            wall_spots.iter().map(|&(_, ar, _)| nav.areas[ar].layer).collect::<Vec<_>>()
        );
    }

    let h = heroes[0];
    s.sel.heroes = vec![h];
    s.scene.ai.enabled = false;
    m.focus(&mut s, f);
    let b_map = (f.0 + 40.0, f.1);
    let c_map = (f.0 + 80.0, f.1);
    let b_scr = s.cam.to_screen(b_map.0, b_map.1);
    let c_scr = s.cam.to_screen(c_map.0, c_map.1);
    m.press(&mut s, Scancode::V, Keycode::V);
    m.click(&mut s, Right, (b_scr.x, b_scr.y), Mod::empty());
    m.ms += 80;
    m.click(&mut s, Right, (b_scr.x, b_scr.y), Mod::empty());
    m.ms += 500;
    m.click(&mut s, Right, (c_scr.x, c_scr.y), Mod::empty());
    m.send(
        &mut s,
        key_up(Scancode::V, Keycode::V),
        Mod::empty(),
    );
    assert_eq!(s.quick_actions.markers(&s.scene, &[h], None, 0).len(), 2, "double click upgrades B in place");
    for _ in 0..200 {
        s.advance(0.04, view);
        s.step_quick_action();
        m.ms += 40;
    }
    let end_pos = s.scene.feet_of(h);
    assert!(
        (end_pos.0 - c_map.0).hypot(end_pos.1 - c_map.1) < 6.0,
        "hero stopped at {end_pos:?} instead of reaching C {c_map:?}"
    );

    let will = *heroes.iter().find(|&&i| s.scene.sprites[i].label.starts_with("WillScarlet")).unwrap();
    let k = (0..3).find(|&k| s.scene.slot_order(will, k) == Some(Order::Shield)).unwrap();
    s.sel.heroes = vec![will];
    let wf = s.scene.feet_of(will);
    s.scene.order_shield(will, Some((wf.0 + 100., wf.1)), None).unwrap();
    s.quick_actions.plan_slot(0);
    s.arm_slot(k);
    assert!(s.scene.shield_raised(will), "planning shield must not lower the live shield");
    assert_eq!(s.armed, Some(Order::Shield));
    s.armed = None;
    s.quick_actions.end_plan();

    let unreach = {
        let nav = s.scene.nav.as_ref().unwrap();
        nav.areas
            .iter()
            .enumerate()
            .find_map(|(ai, a)| {
                if a.interior || a.outline.is_empty() {
                    return None;
                }
                let p = a.nearest_free(a.outline[0], nav.half, 16)?;
                (!s.scene.can_walk_to(will, ai, p)).then_some(p)
            })
            .expect("unreachable area for Will")
    };
    m.focus(&mut s, unreach);
    let scr = s.cam.to_screen(unreach.0, unreach.1);
    m.click(&mut s, Right, (scr.x, scr.y), Mod::empty());
    assert!(s.scene.shield_raised(will), "failed move to unreachable ground must not lower shield");

    m.focus(&mut s, wf);
    let ok_pt = (wf.0 + 40.0, wf.1);
    let ok_scr = s.cam.to_screen(ok_pt.0, ok_pt.1);
    m.click(&mut s, Right, (ok_scr.x, ok_scr.y), Mod::empty());
    assert!(!s.scene.shield_raised(will), "successful move must drop shield");
}

/// Playtest requests: a single left click on the ground or an enemy keeps the selection, a quick
/// double click on empty ground clears it.
#[test]
fn ground_double_click_deselects_and_single_clicks_keep_the_selection() {
    let Some((g, mut sys)) = TestGame::new() else { return };
    let mut s = g.mission(&mut sys, "H02_Not_EC");
    let mut m = Mouse::new(&sys, (1280, 720));
    play(&mut s, 1.);
    s.paused = true;
    let h = s.scene.heroes().into_iter().find(|&h| m.body(&mut s, h, false).is_some()).expect("an exposed hero");
    m.select(&mut s, h, false).unwrap();
    let f = s.scene.feet_of(h);
    m.focus(&mut s, f);
    let tick = s.tick();
    let ground = (-12..=12)
        .flat_map(|i| (-8..=8).map(move |j| (i as f32 * 12., j as f32 * 12.)))
        .map(|(dx, dy)| { let p = s.cam.to_screen(f.0 + 60. + dx, f.1 + dy); (p.x.round(), p.y.round()) })
        .find(|&p| m.visible(&s, p) && s.empty_ground(s.to_map(p.0, p.1), tick))
        .expect("empty ground near the hero");
    m.click(&mut s, Left, ground, Mod::empty());
    assert_eq!(s.sel.heroes, [h], "one click on the ground keeps the selection");
    m.ms += 2000;
    m.click(&mut s, Left, ground, Mod::empty());
    assert_eq!(s.sel.heroes, [h], "a slow second click is not a double click");
    if let Some(p) = s.scene.actions.npcs.keys().copied().collect::<Vec<_>>().into_iter().find_map(|v| m.body(&mut s, v, false)) {
        m.ms += 2000;
        m.click(&mut s, Left, p, Mod::empty());
        assert_eq!(s.sel.heroes, [h], "a click on a character keeps the selection");
        m.focus(&mut s, f);
    }
    m.ms += 2000;
    m.click(&mut s, Left, ground, Mod::empty());
    m.click(&mut s, Left, ground, Mod::empty());
    assert!(s.sel.heroes.is_empty(), "a double click on empty ground deselects");
}

/// Playtest request: a carried body can be put down, with the crouch key or a right click on the carrier.
#[test]
fn carried_body_drops_by_crouch_key_and_right_click() {
    let Some((g, mut sys)) = TestGame::new() else { return };
    let ko = rhviewer::actions::Hit { health: 0, ko: 400 };
    let crouch = [Scancode::C, Scancode::LCtrl, Scancode::PageDown, Scancode::Q, Scancode::V, Scancode::Kp0]
        .into_iter()
        .find(|&k| InputBindings::wasd().action_for(k) == Some(rhviewer::input::BindAction::CrouchDown))
        .expect("a crouch key");
    let keycode = Keycode::from_scancode(crouch, Mod::empty(), false).unwrap();
    // A close lift (0x483726) can leave the dropped sprite behind the
    // crouched carrier. Exercise each input from a fresh, exposed body.
    for way in ["crouch", "right click"] {
        let mut tested = false;
        for mission in ["Tac03_FoC_MP", "H04_Lei_VL", "H02_Not_EC"] {
            let mut s = g.mission(&mut sys, mission);
            let mut m = Mouse::new(&sys, (1280, 720));
            play(&mut s, 1.);
            unlock_input(&mut s);
            let mut npcs: Vec<_> = s.scene.actions.npcs.keys().copied().collect();
            npcs.sort_unstable();
            // A carrier (only Little John's kind can carry) next to a knocked-out enemy he may lift.
            let Some((h, v)) = s.scene.heroes().into_iter().find_map(|h| {
                npcs.iter().copied().find(|&v| {
                    let f = s.scene.feet_of(v);
                    let d = s.scene.feet_of(h);
                    ((f.0 - d.0).powi(2) + (f.1 - d.1).powi(2)).sqrt() < 400. && s.scene.is_hostile_npc(v) && {
                        let saved = s.scene.actions.npcs[&v].clone();
                        s.scene.on_npc_hit(v, None, ko);
                        let ok = s.scene.can_order(h, Order::Carry, v).is_ok();
                        *s.scene.actions.npcs.get_mut(&v).unwrap() = saved;
                        ok
                    }
                }).map(|v| (h, v))
            }) else { continue };
            s.scene.ai.enabled = false;
            s.scene.on_npc_hit(v, None, ko);
            play(&mut s, 2.);
            m.select(&mut s, h, false).unwrap();
            let Some(p) = m.body(&mut s, v, true) else { continue };
            m.click(&mut s, Right, p, Mod::empty());
            for _ in 0..200 {
                play(&mut s, 0.04);
                if s.scene.actions.heroes[&h].carrying == Some(v) && !s.scene.actions.heroes[&h].busy() {
                    break;
                }
            }
            assert_eq!(s.scene.actions.heroes[&h].carrying, Some(v), "{mission}: picked up by right click");
            if way == "crouch" {
                m.press(&mut s, crouch, keycode);
            } else {
                let p = m.body(&mut s, h, false).expect("the carrier on screen");
                m.click(&mut s, Right, p, Mod::empty());
            }
            for _ in 0..100 {
                play(&mut s, 0.04);
            }
            assert_eq!(s.scene.actions.heroes[&h].carrying, None, "{mission}: dropped by {way}");
            assert_eq!(s.scene.actions.npcs[&v].carried_by, None);
            assert_eq!(s.scene.crouched(h), way == "crouch", "only the crouch key queues a crouch after drop");
            tested = true;
            break;
        }
        assert!(tested, "no carrier next to an exposed enemy for {way}");
    }
}

#[test]
fn planned_hall_crossing_targets_the_door() {
    let Some((game, mut sys)) = TestGame::new() else { return };
    let mut s = game.mission(&mut sys, "H01_Lin_VL");
    play(&mut s, 1.);
    let hero = s.scene.start_hero().unwrap();
    s.sel.heroes = vec![hero];
    let nav = s.scene.nav.as_ref().unwrap();
    let link = nav.door_links[1].unwrap();
    let m = s.scene.sprites[hero].motion.as_mut().unwrap();
    m.pos = (1340., 688.);
    m.layer = 6;
    m.area = Some(nav.links[link].b.area);
    let mut mouse = Mouse::new(&sys, (1280, 720));
    let p = mouse.focus(&mut s, (1246., 724.));
    mouse.order(&mut s, p, Right, Cursor::Door, QuickCommand::Door { hero, link, run: false });
}

#[test]
fn planned_rampart_move_uses_the_same_jump_zone_as_hover() {
    let Some((game, mut sys)) = TestGame::new() else { return };
    let mut s = game.mission(&mut sys, "S01_Not_VL");
    play(&mut s, 1.);
    unlock_input(&mut s);
    let hero = s.scene.heroes().into_iter().find(|&i| s.scene.sprites[i].label.starts_with("RobinHood")).unwrap();
    s.sel.heroes = vec![hero];
    let mut mouse = Mouse::new(&sys, (1280, 720));
    let p = mouse.focus(&mut s, (982., 1537.));
    let target = s.to_map(p.0, p.1);
    mouse.order(&mut s, p, Right, Cursor::Default, QuickCommand::Move { hero, target, run: false });

    let nav = s.scene.nav.as_ref().unwrap();
    let area = nav.flat[115].unwrap();
    let m = s.scene.sprites[hero].motion.as_mut().unwrap();
    (m.pos, m.area, m.layer) = ((1001., 1527.), nav.flat[77], 1);
    let p = mouse.focus(&mut s, (1094., 1482.));
    mouse.order(&mut s, p, Right, Cursor::JumpUp, QuickCommand::MoveInto { hero, area, target: (1094., 1482.5), run: false });
}

/// `0x518041` / `0x518086`: Start and Clear act on everyone's QuickActions, not on the selection.
#[test]
fn quick_action_keys_reach_everyone() {
    let Some((g, mut sys)) = TestGame::new() else { return };
    let mut s = g.mission(&mut sys, "H02_Not_EC");
    let mut m = Mouse::new(&sys, (1280, 720));
    play(&mut s, 0.5);
    let heroes = s.scene.heroes()[..2].to_vec();
    s.sel.heroes = vec![heroes[0]];
    let plan = |s: &mut Session<_>| {
        for &hero in &heroes {
            s.quick_actions.plan_slot(0);
            s.quick_actions.plan(QuickCommand::Crouch { hero, crouch: true });
        }
        s.quick_actions.end_plan();
        assert!(heroes.iter().all(|&h| s.quick_actions.has(h, 0)));
    };
    plan(&mut s);
    m.press(&mut s, Scancode::Backspace, Keycode::Backspace);
    assert!(!heroes.iter().any(|&h| s.quick_actions.has(h, 0)));
    plan(&mut s);
    m.send(&mut s, key(Scancode::Space, Keycode::Space), Mod::LSHIFTMOD);
    assert!(!heroes.iter().any(|&h| s.quick_actions.has(h, 0)));
    assert!(s.quick_actions.is_playing());
}

/// From the mouse to the outline or fill, and to the click (`0x4d0d5d..0x4d0fd1`, `0x4ccd8c`).
#[test]
fn the_mouse_marks_what_a_click_would_act_on() {
    use rhviewer::highlight::Pointed;
    let Some((game, mut sys)) = TestGame::new() else { return };
    let (mut s, robin, guard, at) = shooting_session(&game, &mut sys);
    unlock_input(&mut s);
    let mut mouse = Mouse::new(&sys, (1280, 720));
    let marks = |s: &Session<_>| (s.renderer.highlights.hover, s.renderer.highlights.pointed);
    mouse.hover(&mut s, at);
    s.point_out(true);
    assert_eq!(marks(&s), (Some(guard), Pointed::Nothing));
    s.point_out(false);
    assert_eq!(marks(&s), (None, Pointed::Nothing), "no marks in a cutscene");

    // The tower door that belongs to patch 10 is drawn far above its zone.
    let p = mouse.focus(&mut s, (1458., 1079.));
    assert_eq!(mouse.hover(&mut s, p), Cursor::Door);
    s.point_out(true);
    assert_eq!(marks(&s), (None, Pointed::Patch(10)));
    assert_eq!(s.renderer.highlights.fills(&s.scene).len(), 1);
    mouse.click(&mut s, Right, p, Mod::empty());
    let goal = s.scene.patch_goal(10).unwrap();
    let last = s.scene.sprites[robin].motion.as_ref().unwrap().path.last().unwrap().clone();
    assert_eq!((last.area, last.pos), goal);

    let shift = key(Scancode::LShift, Keycode::LShift);
    mouse.send(&mut s, shift, Mod::empty());
    s.point_out(true);
    assert_eq!(marks(&s).1, Pointed::Everything);
    assert!(s.renderer.highlights.fills(&s.scene).len() > 20);
}
