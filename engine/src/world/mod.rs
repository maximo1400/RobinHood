//! Interactive world objects: `SKRO` scrolls, `ZORG` bonuses, `TING` carts, `HIRN` bushes and archery paths,
//! `TUPO`/`POUF` patches and `FARM` gates, `BOOM` targets, beggars.

pub mod beggars;
pub mod bonuses;
pub mod bushes;
pub mod carts;
pub mod patches;
pub mod scrolls;
pub mod targets;

pub use beggars::{
    BEGGAR_BARK_PRIORITY, BEGGAR_PAID_OUT_PRIORITY, BEGGAR_PRICE, BEGGAR_REACH,
    BEGGAR_PAID_ANIMS, BEGGAR_THANKS_ANIM, Beggar, BeggarEvent, BeggarSystem, GIVE_MONEY_ANIM, NPC_SCROLL_REACH, NPC_SCROLL_SLACK,
};
pub use bonuses::{
    BONUS_BASE_ANIM, BONUS_PICKUP_REACH, BonusEffect, BonusEvent, BonusItem, BonusSystem,
    bonus_effect, bonus_rhs_stem, bonus_subtype,
};
pub use bushes::{BUSH_RADIUS, BushSystem};
pub use carts::{CART_HIT_RADIUS, Cart, CartPart, CartSystem, DEFAULT_CART_SPEED};
pub use patches::{PatchState, PatchSystem};
pub use scrolls::{
    SCROLL_HIT_RADIUS, SCROLL_PICKUP_REACH, Scroll, ScrollEvent,
    ScrollScriptInfo, ScrollSystem,
};
pub use targets::{
    SKILL_KICK, SKILL_SPECIAL_17, TARGET_FLAG_APPLE, TARGET_FLAG_NAMED_HANDLE, TARGET_FLAG_ARROW, action_mask,
    TARGET_FLAG_HEAL, TARGET_FLAG_KICK, TARGET_FLAG_LEVER, TARGET_FLAG_LISTENABLE,
    TARGET_FLAG_SEARCH, TARGET_FLAG_SKILL17, TARGET_FLAG_STONE, TARGET_FLAG_TAKE,
    TARGET_FLAG_TAKE_TOGGLE, TARGET_REACH, TARGET_REACH_CROUCHED, target_reach, TargetEvent, TargetInteractKind, TargetItem,
    TargetSystem,
};

use crate::formats::level::Level;
use crate::formats::mission::Mission;
use crate::gamedata::GameData;
use crate::nav::NavMesh;
use crate::scene::Sprite;

/// All non-actor world objects attached to a [`crate::scene::Scene`].
#[derive(Debug, Clone, Default)]
pub struct WorldObjects {
    pub scrolls: ScrollSystem,
    pub bonuses: BonusSystem,
    pub carts: CartSystem,
    pub bushes: BushSystem,
    pub patches: PatchSystem,
    pub targets: TargetSystem,
    /// Filled by `Scene::load` once sprites are sorted (needs `sprite_actor`).
    pub beggars: BeggarSystem,
}

impl WorldObjects {
    /// Spawn scroll, bonus, cart, patch and target state before the scene's sprite array is depth-sorted.
    pub fn attach(
        gd: &GameData,
        level: &Level,
        mission: &Mission,
        mission_name: &str,
        sprites: &mut Vec<Sprite>,
        nav: Option<&mut NavMesh>,
        warnings: &mut Vec<String>,
    ) -> Self {
        let scrolls = ScrollSystem::attach(gd, mission, mission_name, sprites, warnings);
        let bonuses = BonusSystem::attach(gd, mission, sprites, warnings);
        let carts = CartSystem::attach(gd, mission, sprites, warnings);
        let bushes = BushSystem::from_mission(mission);
        let patches = PatchSystem::attach(level, mission, sprites, nav);
        let mut targets = TargetSystem::from_mission(mission);
        targets.rebind_sprites(sprites);
        Self {
            scrolls,
            bonuses,
            carts,
            bushes,
            patches,
            targets,
            beggars: BeggarSystem::default(),
        }
    }

    /// Update stored sprite indices after `Scene::sprites` is sorted by `sort_y`.
    pub fn rebind_sprites(&mut self, sprites: &[Sprite]) {
        self.scrolls.rebind_sprites(sprites);
        self.bonuses.rebind_sprites(sprites);
        self.carts.rebind_sprites(sprites);
        self.patches.rebind_sprites(sprites);
        self.targets.rebind_sprites(sprites);
    }

    /// Advance scrolls, bonuses, carts, and target walk-to-interact orders by one 40 ms tick.
    pub fn step(&mut self, tick: u64, sprites: &mut [Sprite], nav: Option<&mut crate::nav::NavMesh>) {
        self.scrolls.step(sprites);
        self.beggars.step_take(&mut self.scrolls, sprites);
        self.bonuses.step(sprites);
        self.carts.step(tick, sprites);
        self.targets.step(sprites);
        self.patches.step(tick, sprites, nav);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::level::SightObstacle;
    use crate::scene::{Scene, SpriteKind};
    use crate::text::TextSystem;

    #[test]
    fn loads_all_39_missions_world_objects_and_scroll_texts() {
        let gd = game_data!();
        let mut text_sys = TextSystem::load(&gd).unwrap();
        let dir = gd.require(&["DATA", "Levels"]).unwrap();
        let mut missions = 0usize;
        let (mut scrolls, mut carts, mut bushes, mut archery, mut patches) = (0, 0, 0, 0, 0);
        let mut resolved_texts = 0usize;

        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "rhm") {
                let stem = e.path().file_stem().unwrap().to_str().unwrap().to_string();
                let s = Scene::load(&gd, &stem).unwrap_or_else(|err| panic!("{stem}: {err:#}"));
                let w = &s.world;
                assert_eq!(w.scrolls.scrolls.len(), s.mission.scrolls.len());
                assert_eq!(w.carts.carts.len(), s.mission.carts.len());
                assert_eq!(w.bushes.bushes.len(), s.mission.bushes.len());
                assert_eq!(w.bushes.archery.len(), s.mission.archery.len());
                assert_eq!(
                    w.patches.patches.len(),
                    s.level.patches.len() + s.mission.patches.len()
                );

                for (si, sc) in w.scrolls.scrolls.iter().enumerate() {
                    assert!(sc.sprite.is_some(), "{stem} scroll {si} missing sprite");
                    if sc.primary_text_id().is_some()
                        && w.scrolls
                            .resolve_scroll_text(si, &stem, &mut text_sys)
                            .is_some()
                    {
                        resolved_texts += 1;
                    }
                }
                assert_eq!(w.bonuses.bonuses.len(), s.mission.bonuses.len());
                for (bi, b) in w.bonuses.bonuses.iter().enumerate() {
                    assert!(b.sprite.is_some(), "{stem} bonus {bi} (kind {}) missing sprite", b.kind);
                }
                for (ci, c) in w.carts.carts.iter().enumerate() {
                    assert!(!c.parts.is_empty(), "{stem} cart {ci} missing sprite");
                }
                scrolls += w.scrolls.scrolls.len();
                carts += w.carts.carts.len();
                bushes += w.bushes.bushes.len();
                archery += w.bushes.archery.len();
                patches += w.patches.patches.len();
                missions += 1;
            }
        }
        assert_eq!(missions, 39);
        assert_eq!(
            (scrolls, carts, bushes, archery, patches),
            (242, 10, 5498, 39, 694)
        );
        assert!(
            resolved_texts >= 130,
            "resolved {resolved_texts} scroll texts"
        );
    }

    /// The drawn pixel nearest the middle of a sprite's first frame (a rolled parchment is transparent there).
    fn drawn_pixel(s: &Scene, sprite: usize) -> (f32, f32) {
        let f = s.sprites[sprite].placement_at(0).unwrap();
        let (w, h) = s.frame_sizes[f.bank_frame as usize];
        let (w, h) = (w as i32, h as i32);
        (0..w * h)
            .map(|i| (i % w, i / w))
            .filter(|&(x, y)| {
                let c = s.bank.as_ref().unwrap().pixel(f.bank_frame, x, y);
                !matches!(c, None | Some(crate::formats::KEY_TRANSPARENT | crate::formats::KEY_TRANSPARENT_ALT))
            })
            .min_by_key(|&(x, y)| (2 * x - w).pow(2) + (2 * y - h).pow(2))
            .map(|(x, y)| ((f.x + x) as f32 + 0.5, (f.y + y) as f32 + 0.5))
            .unwrap()
    }

    #[test]
    fn hero_walks_to_scroll_collects_and_shows_text() {
        let gd = game_data!();
        let mut s = Scene::load(&gd, "EmbTut_FoC_EC").unwrap();
        let mut text_sys = TextSystem::load(&gd).unwrap();

        // Scroll 0 is Archer01_8000012d at (1189, 452) with hint text id 2.
        assert_eq!(s.world.scrolls.scrolls.len(), 6);
        assert_eq!(s.world.scrolls.scrolls[0].primary_text_id(), Some(2));
        let sc_pos = (
            s.world.scrolls.scrolls[0].x as f32,
            s.world.scrolls.scrolls[0].y as f32,
        );
        let on = drawn_pixel(&s, s.world.scrolls.scrolls[0].sprite.unwrap());
        assert_eq!(s.scroll_at_tick(on, 0), Some(0));
        assert_eq!(s.scroll_at(sc_pos), Some(0));

        // Walk hero 0 to scroll 0 (or pick up directly if in reach).
        let h = s.heroes()[0];
        let mut collected = false;
        assert!(s.order_collect_scroll(h, 0));
        for t in 1..=2000 {
            s.step(t);
            let evs = s.drain_scroll_events();
            if let Some(ScrollEvent::Collected {
                scroll, text_id, ..
            }) = evs.first()
            {
                assert_eq!(*scroll, 0);
                assert_eq!(*text_id, Some(2));
                let text = s.world.scrolls.resolve_scroll_text(*scroll, &s.mission_name, &mut text_sys);
                assert!(text.is_some_and(|t| !t.is_empty()));
                collected = true;
                break;
            }
        }
        assert!(collected, "hero never collected scroll 0");
    }

    #[test]
    fn parchment_and_cart_frame_centres_are_pickable() {
        let gd = game_data!();
        let s = Scene::load(&gd, "EmbTut_FoC_EC").unwrap();
        for scroll in &s.world.scrolls.scrolls {
            let sprite = scroll.sprite.expect("scroll sprite");
            let on = drawn_pixel(&s, sprite);
            // Only revealed scrolls (status 1 / 3, `FUN_004ba7e0`) are drawn and pickable [bin].
            let want = crate::world::scrolls::status_shown(scroll.status).then_some(scroll.index);
            assert_eq!(s.scroll_at_tick(on, 0), want, "scroll {}", scroll.index);
        }

        let s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        for cart in &s.world.carts.carts {
            let part = cart.parts.first().expect("cart sprite");
            let frame = s.sprites[part.sprite].placement_at(0).unwrap();
            let (w, h) = s.frame_sizes[frame.bank_frame as usize];
            let centre = (
                frame.x as f32 + w as f32 / 2.0,
                frame.y as f32 + h as f32 / 2.0,
            );
            assert_eq!(s.cart_at(centre), Some(cart.index), "cart {}", cart.index);
        }
    }

    #[test]
    fn bush_and_archery_queries_match_real_missions() {
        let gd = game_data!();
        let s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let b0 = s.world.bushes.bushes[0];
        assert_eq!(s.bush_at((b0.x as f32, b0.y as f32)), Some(0));
        assert!(s.is_in_bush((b0.x as f32 + 5.0, b0.y as f32), Some(b0.layer)));
        assert!(!s.is_in_bush((5.0, 5.0), None));

        let str1 = Scene::load(&gd, "Str01_Lin_EC").unwrap();
        assert_eq!(str1.world.bushes.archery.len(), 9);
        let n0 = &str1.world.bushes.archery[0];
        let pt = n0.points.iter().find(|p| p.shoot).expect("shooting point");
        // Verify poly query or shooting point iterator finds entries.
        let cx = n0.poly.iter().map(|p| p.0 as f32).sum::<f32>() / n0.poly.len() as f32;
        let cy = n0.poly.iter().map(|p| p.1 as f32).sum::<f32>() / n0.poly.len() as f32;
        if crate::formats::level::point_in_poly(&n0.poly, cx, cy) {
            assert!(str1.archery_at((cx, cy)).is_some());
        }
        assert!(
            str1.world
                .bushes
                .shooting_points()
                .any(|(_, p)| p.x == pt.x && p.y == pt.y)
        );
    }

    /// Every patch starts inactive (`0x54ec14`); `flags[0]` makes it repeatable; `DeactivatePatch` always switches
    /// off (`0x550220`).
    #[test]
    fn patches_start_inactive_and_activate_toggles_only_repeatable() {
        let gd = game_data!();
        for (mission, repeatable) in [("H03_Der_MK", 6usize), ("H01_Lin_VL", 9)] {
            let mut s = Scene::load(&gd, mission).unwrap();
            let ps = &s.world.patches.patches;
            assert!(ps.iter().all(|p| !p.active), "{mission}: a patch starts active");
            let rep: Vec<usize> = ps.iter().filter(|p| p.repeatable).map(|p| p.index).collect();
            assert_eq!(rep, vec![repeatable], "{mission}: repeatable patches");
            for (i, p) in s.level.patches.iter().chain(&s.mission.patches).enumerate() {
                assert_eq!(ps[i].repeatable, p.flags[0] != 0);
            }
            // Repeatable: on, off, on.
            assert_eq!(s.activate_patch(repeatable, 1), Some(true));
            assert_eq!(s.activate_patch(repeatable, 2), Some(false));
            assert!(!s.is_patch_active(repeatable));
            assert_eq!(s.activate_patch(repeatable, 3), Some(true));
            // One-shot: a second activation is ignored; deactivate switches it off, then it can be
            // activated again.
            let one = (0..s.world.patches.patches.len()).find(|&i| i != repeatable).unwrap();
            assert_eq!(s.activate_patch(one, 4), Some(true));
            let at = s.world.patches.patches[one].activated_at;
            assert_eq!(s.activate_patch(one, 5), Some(true));
            assert!(s.is_patch_active(one));
            assert_eq!(s.world.patches.patches[one].activated_at, at, "ignored call restarted the patch");
            assert!(s.set_patch_active(one, false, 6));
            assert!(!s.is_patch_active(one));
            assert_eq!(s.activate_patch(one, 7), Some(true));
            assert_eq!(s.activate_patch(usize::MAX, 8), None);
        }
    }

    #[test]
    fn toggling_gate_and_patch_swaps_door_flags_masks_and_obstacles() {
        let gd = game_data!();
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        // TUPO[1] Patch03: doors [7]; the first cell list is on while inactive (`0x54fe50`).
        assert!(!s.is_patch_active(1));
        let sp = s.world.patches.patches[1].sprite.unwrap();
        assert!(
            !s.sprites[sp].hidden,
            "single-group patch (closed state) is drawn while inactive"
        );

        // A patch never disables its doors, so door 7 stays passable for PCs.
        let nav = s.nav.as_ref().unwrap();
        let li = nav.door_links[7].expect("door 7 has a nav link");
        let link = &nav.links[li];
        let (a_area, a_pos) = (link.a.area, link.a.pos);
        let (b_area, b_pos) = (link.b.area, link.b.pos);
        assert!(nav.links[li].enabled && nav.is_door_open_for_pc(li));
        assert_eq!(nav.links[li].door_flags, [false, true, true, false]);

        // Hides Patch03 (`0x550150`), swaps the cell lists and door 7's lock flags.
        assert!(s.set_patch_active(1, true, 10));
        assert!(s.is_patch_active(1));
        assert!(s.sprites[sp].hidden);
        let nav = s.nav.as_ref().unwrap();
        assert!(nav.links[li].enabled);
        assert_eq!(nav.links[li].door_flags, [false; 4], "alternate flags swapped in");
        let path_open = nav
            .find_path(a_area, a_pos, b_area, b_pos)
            .expect("door 7 open -> path exists");
        assert!(!path_open.is_empty());

        // TUPO[2] has WOAW sight obstacles: list 462 while inactive, 463 while active.
        assert!(!s.is_patch_active(2));
        assert!(s.world.patches.is_obstacle_enabled(462));
        assert!(!s.world.patches.is_obstacle_enabled(463));
        assert!(s.set_patch_active(2, true, 20));
        assert!(!s.world.patches.is_obstacle_enabled(462));
        assert!(s.world.patches.is_obstacle_enabled(463));

        // SetDoorActivation (#191) only toggles the door's trigger sector: reachability is unchanged.
        let (door_idx, ga, g_pos_a, gb, g_pos_b) = {
            let nav = s.nav.as_ref().unwrap();
            (0..s.world.patches.door_enabled.len())
                .find_map(|d| {
                    let li = nav.door_links[d]?;
                    if !nav.is_door_open_for_pc(li) {
                        return None;
                    }
                    let gl = &nav.links[li];
                    (gl.a.area != gl.b.area)
                        .then_some((d, gl.a.area, gl.a.pos, gl.b.area, gl.b.pos))
                })
                .expect("at least one open door connecting two distinct areas")
        };
        assert!(s.set_gate_open(door_idx, false));
        assert!(!s.is_gate_open(door_idx));
        assert!(s.nav.as_ref().unwrap().find_path(ga, g_pos_a, gb, g_pos_b).is_some());
        assert!(s.set_gate_open(door_idx, true));
        assert!(s.is_gate_open(door_idx));
    }

    #[test]
    fn carts_move_on_walkable_ground_and_translate_woaw() {
        let gd = game_data!();
        for mission in [
            "Emb01_FoA_EC",
            "Emb03_FoC_MP",
            "Emb05_FoB_MP",
            "Emb06_FoC_EC",
            "Emb09_FoB_JMS",
        ] {
            let mut s = Scene::load(&gd, mission).unwrap();
            assert_eq!(s.world.carts.carts.len(), 1);
            let start = s.world.carts.carts[0].pos;
            let nav = s.nav.as_ref().unwrap();
            assert!(
                !nav.areas_at(start).is_empty(),
                "{mission}: cart start {start:?} not on walkable ground"
            );

            let (w, h) = (s.backdrop.width as f32, s.backdrop.height as f32);
            for t in 1..=25 {
                s.step(t);
                let p = s.world.carts.carts[0].pos;
                if p.0 >= 80.0 && p.0 <= w - 80.0 && p.1 >= 80.0 && p.1 <= h - 80.0 {
                    let areas = s.nav.as_ref().unwrap().areas_at(p);
                    assert!(
                        !areas.is_empty(),
                        "{mission} tick {t}: cart at {p:?} left walkable ground"
                    );
                }
            }
            let after = s.world.carts.carts[0].pos;
            assert!(
                (after.0 - start.0).hypot(after.1 - start.1) > 50.0,
                "{mission}: cart did not advance"
            );
            let sp = s.world.carts.carts[0].parts[0].sprite;
            assert_eq!(s.sprites[sp].kind, SpriteKind::Cart);
            assert!(s.sprites[sp].placement_at(25).is_some());

            // Code 0x82: from 5 or 6 to 8 px a tick by the waypoint named; the last one (speed 0) takes it off the map.
            let c = &mut s.world.carts.carts[0];
            let by = c.waypoints[0].ramp.unwrap().1 as usize;
            assert!(c.speed > c.waypoints[0].speed.unwrap() && c.speed < 8.0);
            let mut t = 25;
            while !s.world.carts.carts[0].off_map() {
                t += 1;
                s.world.carts.step(t, &mut s.sprites);
                let c = &s.world.carts.carts[0];
                assert!(c.off_map() || c.next_wp <= by || c.speed > 7.9, "{mission}: {} past waypoint {by}", c.speed);
                assert!(t < 1000);
            }
        }

        // Verify nested WOAW obstacle translation follows cart delta.
        let mut cart = Cart {
            index: 0,
            initial_pos: (100.0, 200.0),
            pos: (150.0, 220.0),
            facing: 4,
            path: 0,
            waypoints: Vec::new(),
            next_wp: 0,
            speed: 5.0,
            accel: 0.0,
            target_speed: 0.0,
            active: true,
            moving: false,
            anim_start: 0,
            parts: Vec::new(),
            base_poly: vec![(90, 190), (110, 210)],
            base_obstacles: vec![SightObstacle {
                area: None,
                points: vec![[90.0, 190.0, 0.0, 40.0], [110.0, 210.0, 0.0, 40.0]],
                min: [90.0, 190.0, 0.0],
                max: [110.0, 210.0, 40.0],
                areas: vec![0],
                flags: crate::formats::level::WOAW_SIGHT,
            }],
            riders: Vec::new(),
        };
        let obs = cart.transformed_obstacles();
        assert_eq!(obs[0].points[0], [140.0, 210.0, 0.0, 40.0]);
        assert_eq!(obs[0].min, [140.0, 210.0, 0.0]);
        assert_eq!(obs[0].max, [160.0, 230.0, 40.0]);
        cart.pos = (100.0, 200.0);
        assert_eq!(
            cart.transformed_obstacles()[0].points[0],
            [90.0, 190.0, 0.0, 40.0]
        );
    }

    #[test]
    fn hero_walks_to_and_collects_bonus() {
        let gd = game_data!();
        let mut s = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        assert_eq!(s.world.bonuses.bonuses.len(), 3);
        let b0 = &s.world.bonuses.bonuses[0];
        let sprite = b0.sprite.expect("bonus 0 sprite");
        let frame = s.sprites[sprite].placement_at(0).unwrap();
        let (w, h) = s.frame_sizes[frame.bank_frame as usize];
        let centre = (
            frame.x as f32 + w as f32 / 2.0,
            frame.y as f32 + h as f32 / 2.0,
        );
        // Emb01's first bonus: its centre is in a gap of the frame.
        assert_eq!(s.bank.as_ref().unwrap().pixel(frame.bank_frame, i32::from(w / 2), i32::from(h / 2)), Some(crate::formats::KEY_TRANSPARENT));
        assert_eq!(s.bonus_at_tick(centre, 0), None);
        let item = (centre.0, centre.1 + h as f32 / 4.0);
        assert_eq!(s.bonus_at_tick(item, 0), Some(0));

        let hero = s.heroes()[0];
        assert!(s.order_collect_bonus(hero, 0));
        let mut collected = false;
        for t in 1..=2000 {
            s.step(t);
            let evs = s.drain_bonus_events();
            if let Some(BonusEvent::Collected { bonus, .. }) = evs.first() {
                assert_eq!(*bonus, 0);
                collected = true;
                break;
            }
        }
        assert!(collected, "hero never collected Emb01 bonus 0");
        assert!(s.world.bonuses.bonuses[0].collected);
        assert!(s.sprites[sprite].hidden);
        assert_eq!(s.bonus_at(item), None);
    }

    /// Scrolls start revealed only with the SKRO flag byte (`0x4ba030`); H01 shows 7 of 15.
    #[test]
    fn scrolls_start_hidden_unless_flagged() {
        let gd = game_data!();
        for (stem, shown) in [("H01_Lin_VL", 7), ("H04_Lei_VL", 0), ("Sherwood", 14), ("EmbTut_FoC_EC", 5)] {
            let s = Scene::load(&gd, stem).unwrap();
            let mut n = 0;
            for (i, sc) in s.world.scrolls.scrolls.iter().enumerate() {
                let rec = &s.mission.scrolls[i];
                assert_eq!(sc.status, u8::from(rec.flag != 0), "{stem} scroll {i}");
                let hidden = s.sprites[sc.sprite.unwrap()].hidden;
                assert_eq!(hidden, rec.flag == 0, "{stem} scroll {i}");
                n += usize::from(!hidden);
            }
            assert_eq!(n, shown, "{stem}");
        }
        // Revealing (beggar / `SetScrollStatus(1)`) shows it; status 2 (carried) hides it again.
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let i = s.mission.scrolls.iter().position(|r| r.flag == 0).unwrap();
        let sp = s.world.scrolls.scrolls[i].sprite.unwrap();
        let h = s.heroes()[0];
        assert!(!s.order_collect_scroll(h, i), "an unrevealed scroll cannot be taken");
        s.world.scrolls.set_status(i, 1, &mut s.sprites);
        assert!(!s.sprites[sp].hidden);
        // The ribbon is red, blue with the record's `+0x16f`; a read scroll is untied and stays so.
        let ribbon = |s: &Scene, i: usize| s.sprites[s.world.scrolls.scrolls[i].sprite.unwrap()].anim;
        let blue = s.mission.scrolls.iter().position(|r| r.b16f != 0).unwrap();
        assert_eq!((ribbon(&s, i), ribbon(&s, blue)), (190, 191));
        s.world.scrolls.collect_now(h, blue, &mut s.sprites).unwrap();
        s.world.scrolls.set_taken(blue, false, &mut s.sprites);
        s.world.scrolls.set_status(blue, 1, &mut s.sprites);
        assert_eq!((ribbon(&s, blue), s.sprites[s.world.scrolls.scrolls[blue].sprite.unwrap()].hidden), (192, false));
        s.world.scrolls.set_status(i, 2, &mut s.sprites);
        assert!(s.sprites[sp].hidden);
        s.world.scrolls.set_status(i, 3, &mut s.sprites);
        assert!(!s.sprites[sp].hidden);
    }

    /// A scroll is taken on its own area and layer (`0x4b26a0`): the Sherwood treehouse one not from the ground
    /// below.
    #[test]
    fn platform_scroll_needs_the_platform() {
        let gd = game_data!();
        let mut s = Scene::load(&gd, "Sherwood").unwrap();
        let i = s.world.scrolls.scrolls.iter().position(|sc| sc.script.as_deref() == Some("Info_filets_8000014a")).unwrap();
        let (sx, sy) = (s.world.scrolls.scrolls[i].x as f32, s.world.scrolls.scrolls[i].y as f32);
        let robin = s.heroes().into_iter().find(|&h| s.sprites[h].label.starts_with("RobinHood")).unwrap();
        // Stand Robin on the ground right under the scroll.
        let nav = s.nav.as_ref().unwrap();
        let ga = (0..nav.areas.len()).find(|&a| nav.areas[a].layer == 0).unwrap();
        let gp = nav.areas[ga].nearest_free((sx, sy), nav.half, 96).unwrap();
        place(&mut s, robin, ga, gp);
        assert!(crate::actions::ground_dist(gp, (sx, sy)) <= crate::world::SCROLL_PICKUP_REACH);
        assert!(!s.world.scrolls.in_reach(i, &s.sprites[robin]), "not from the ground");
        assert!(s.order_collect_scroll(robin, i));
        assert!(s.drain_scroll_events().is_empty(), "no pickup from below");
        let mut got = false;
        for t in 1..=3000 {
            s.step(t);
            if !s.drain_scroll_events().is_empty() {
                got = true;
                break;
            }
        }
        assert!(got, "Robin climbs up and takes the scroll");
        let m = s.sprites[robin].motion.as_deref().unwrap();
        assert_eq!(m.layer, 4);
    }

    /// The route to a Sherwood scroll runs through a building door, which hides the hero; the order survives.
    #[test]
    fn sherwood_heroes_reach_scrolls_through_huts() {
        let gd = game_data!();
        for name in ["Info_guepes_8000014e", "Info_cailloux_8000014b", "Info_filets_8000014a"] {
            let mut s = Scene::load(&gd, "Sherwood").unwrap();
            let i = s.world.scrolls.scrolls.iter().position(|sc| sc.script.as_deref() == Some(name)).unwrap();
            let h = s.heroes()[0];
            assert_eq!(s.sprites[h].motion.as_deref().unwrap().layer, 4, "starts in the treehouse");
            assert!(s.order_collect_scroll(h, i), "{name}");
            let mut got = false;
            for t in 1..=4000 {
                s.step(t);
                if !s.drain_scroll_events().is_empty() {
                    got = true;
                    break;
                }
            }
            assert!(got, "{name}");
        }
    }

    /// A click resolves to the highest layer with a floor (`0x4e9760`) [bin]: a treehouse floor sends a grounded
    /// hero up the ladder, while holding "Go behind house" (`0x4e9920`) skips the top layer to land underneath.
    #[test]
    fn click_on_treehouse_targets_the_platform() {
        let gd = game_data!();
        let mut s = Scene::load(&gd, "Sherwood").unwrap();
        let nav = s.nav.as_ref().unwrap();
        // A point of the big treehouse floor (layer 4) that the ground area also covers.
        let p = (773.0, 272.0);
        assert!(nav.areas_at(p).iter().any(|&a| nav.areas[a].layer == 0));
        let top = nav.locate(p, None).unwrap();
        assert_eq!(nav.areas[top].layer, 4);
        let below = nav.locate_below_top(p).unwrap();
        assert_eq!(nav.areas[below].layer, 0);
        let h = s.heroes().into_iter().find(|&h| s.sprites[h].motion.as_deref().is_some_and(|m| m.layer == 0)).unwrap();
        // Single-layer ground point: `locate_below_top` falls back to that layer (`0x4e9972`).
        let ground_only = s.feet_of(h);
        if s.nav.as_ref().unwrap().areas_at(ground_only).len() == 1 {
            assert_eq!(
                s.nav.as_ref().unwrap().locate_below_top(ground_only),
                s.nav.as_ref().unwrap().locate(ground_only, None),
            );
        }
        assert_eq!(s.order_move(&[h], p, false), 1);
        let m = s.sprites[h].motion.as_deref().unwrap();
        assert_eq!(m.path.last().map(|q| q.layer), Some(4));
        // With "Go behind house" (`0x4e9920`), the hero walks on layer 0 underneath the deck.
        assert_eq!(s.order_move_behind(&[h], p, false), 1);
        let m = s.sprites[h].motion.as_deref().unwrap();
        assert_eq!(m.path.last().map(|q| q.layer), Some(0));
    }

    fn place(s: &mut Scene, h: usize, area: usize, p: (f32, f32)) {
        let layer = s.nav.as_ref().unwrap().areas[area].layer;
        let sp = &mut s.sprites[h];
        let a = sp.object().anchor;
        let m = sp.motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer) = (p, Some(area), layer);
        m.path.clear();
        m.next = 0;
        sp.pos = m.feet();
        sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
    }
}
