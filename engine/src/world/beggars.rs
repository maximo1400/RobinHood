//! Beggars who sell information (civilian kind 4, `OILE` lists, `0x470a10`).
//! A named hero with [`BEGGAR_PRICE`] right-clicks one (cursor `0x67`, `0x68` when short, `0x470f70`; approach 36
//! px), plays anim 125, the purse loses 50 (`0x496510` case 0x11), the beggar plays anim 265 and at its key frame
//! `FUN_00471090` reveals the scrolls of list `paid` (`+0x704`) and barks [obs]. Easy substitutes a clover for
//! scrolls disabled at that difficulty; revealed ones are queued on the minimap. Bark 99 while a list from `paid` on still holds such a
//! scroll, else 101; 100 / 102 with nothing to reveal; 0x66 after ten payments [obs].
//! An NPC holding a scroll (`AttachScrollToNPC`, `+0x500`), beggar or not, is never paid: the hero talks to it
//! (within 30 px) and takes the scroll as a ground pickup (`0x48be40`, element 0xaf → `0x4ba4e0`) [obs]. Cursor
//! `0xf8`, but a beggar facing a named hero keeps `0x67` / `0x68` [obs]. The NPC stops and
//! turns to the hero (elements 0x7f, 0x1b) [bin].

use crate::formats::actors::Actor;

/// Price of one piece of information (`FUN_00470f70` / `FUN_00470e50` purse test) [obs].
pub const BEGGAR_PRICE: i32 = 50;
/// Approach distance of the give-money element `0x71` (`0x24`) [obs].
pub const BEGGAR_REACH: f32 = 36.0;
/// Hero order / animation 125 (`0x7d`) [obs].
pub const GIVE_MONEY_ANIM: u16 = 125;
/// Beggar order / animation 265 (`0x109`) [obs].
pub const BEGGAR_THANKS_ANIM: u16 = 265;
/// What a paid beggar plays (element 0x76, `0x471357..0x4713d5`) [bin].
pub const BEGGAR_PAID_ANIMS: [u16; 3] = [264, BEGGAR_THANKS_ANIM, 266];
/// Payments a beggar accepts (`+0x704 == 10`) [obs].
pub const BEGGAR_MAX_PAYMENTS: usize = 10;
/// Bark: scrolls revealed, more to come later [obs].
pub const BARK_REVEALED_MORE: u16 = 99;
/// Bark: nothing to reveal now, more later [obs].
pub const BARK_NOTHING_MORE: u16 = 100;
/// Bark: scrolls revealed, the last of them [obs].
pub const BARK_REVEALED_LAST: u16 = 101;
/// Bark: nothing to reveal, nothing left [obs].
pub const BARK_NOTHING_LAST: u16 = 102;
/// Bark: already paid ten times (`0x66`) [obs].
pub const BARK_PAID_OUT: u16 = 102;
/// Bark priority for normal beggar replies (`FUN_00418c40(id, 10)`) [obs].
pub const BEGGAR_BARK_PRIORITY: u8 = 10;
/// Bark priority once paid out (`FUN_00418c40(0x66, 0)`) [obs].
pub const BEGGAR_PAID_OUT_PRIORITY: u8 = 0;
/// He talks at once this close, or else walks until he is (`0x48c011..0x48c016`, `0x4a046b`) [bin].
pub const NPC_SCROLL_REACH: f32 = 30.0;
/// Good enough when he cannot get nearer [eng].
pub const NPC_SCROLL_SLACK: f32 = 50.0;

/// One beggar of the mission.
#[derive(Debug, Clone)]
pub struct Beggar {
    /// Sprite index of the beggar.
    pub sprite: usize,
    /// Mission actor index.
    pub actor: usize,
    /// Ten lists of `SKRO` scroll indices (`+0x700`).
    pub info: Vec<Vec<u16>>,
    /// Payments received (`+0x704`).
    pub paid: usize,
}

impl Beggar {
    /// Remaining OILE lists, including any gaps (e.g. H12).
    pub fn remaining(&self) -> impl Iterator<Item = usize> + '_ {
        self.info.iter().take(BEGGAR_MAX_PAYMENTS).skip(self.paid).flatten().map(|&i| i as usize)
    }

    /// The lists paid for.
    pub fn sold(&self) -> impl Iterator<Item = usize> + '_ {
        self.info.iter().take(self.paid).flatten().map(|&i| i as usize)
    }
}

/// Something a beggar did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeggarEvent {
    /// `hero` paid `beggar`: `revealed` scrolls go to the minimap and the beggar barks remark `bark` (situation
    /// `bark - 78`, `notes/barks.md`).
    Paid {
        hero: usize,
        beggar: usize,
        revealed: Vec<usize>,
        bark: u16,
        /// `FUN_00418c40` priority: `10` for normal replies, `0` once paid out [obs].
        priority: u8,
    },
}

/// All beggars of the mission.
#[derive(Debug, Clone, Default)]
pub struct BeggarSystem {
    pub beggars: Vec<Beggar>,
    /// Scroll indices currently carried by an NPC (synced by `crate::script`).
    pub carried_scrolls: Vec<usize>,
    /// Beggar sprites holding a scroll (`AttachScrollToNPC`), synced by `crate::script`.
    pub holding: Vec<usize>,
    /// `(npc sprite, scroll index)` of every NPC holding a scroll, synced by `crate::script`.
    pub held: Vec<(usize, usize)>,
    /// Walk-up take-scroll order `(hero, npc)` (`FUN_0048be40` `+0x500` branch).
    pub take_pending: Option<(usize, usize)>,
    pub events: Vec<BeggarEvent>,
    /// Scroll status changes for the script mirror (`GetScrollStatus`), drained by `crate::script`.
    pub script_sync: Vec<(usize, u8)>,
}

impl BeggarSystem {
    /// Beggars from the mission actors (`sprite_actor[sprite] = actor index`).
    pub fn from_actors(actors: &[Actor], sprite_actor: &[Option<usize>]) -> Self {
        let beggars = sprite_actor
            .iter()
            .enumerate()
            .filter_map(|(sprite, a)| {
                let actor = (*a)?;
                let info = &actors.get(actor)?.beggar_info;
                (!info.is_empty()).then(|| Beggar {
                    sprite,
                    actor,
                    info: info.clone(),
                    paid: 0,
                })
            })
            .collect();
        Self {
            beggars,
            ..Self::default()
        }
    }

    /// Beggar record of sprite `sprite`.
    pub fn of_sprite(&self, sprite: usize) -> Option<&Beggar> {
        self.beggars.iter().find(|b| b.sprite == sprite)
    }

    /// True if `sprite` is a beggar.
    pub fn is_beggar(&self, sprite: usize) -> bool {
        self.of_sprite(sprite).is_some()
    }

    /// True if beggar `sprite` holds a scroll (`+0x500 != 0`).
    pub fn is_holding(&self, sprite: usize) -> bool {
        self.holding.contains(&sprite)
    }

    /// `FUN_00471090`: counts the payment and returns the scrolls to reveal with their new status, the bark and
    /// its priority (10, or 0 when paid out). `available` = still on the map and not taken.
    pub fn sell_info(
        &mut self,
        sprite: usize,
        available: impl Fn(usize) -> bool,
    ) -> Option<(Vec<(usize, u8)>, u16, u8)> {
        let carried = &self.carried_scrolls;
        let b = self.beggars.iter_mut().find(|b| b.sprite == sprite)?;
        if b.paid >= BEGGAR_MAX_PAYMENTS {
            return Some((Vec::new(), BARK_PAID_OUT, BEGGAR_PAID_OUT_PRIORITY));
        }
        let live = |list: &Vec<u16>| -> Vec<usize> {
            list.iter()
                .map(|&s| s as usize)
                .filter(|&s| available(s))
                .collect()
        };
        let now = b.info.get(b.paid).map(&live).unwrap_or_default();
        b.paid += 1;
        // 0x470310 checks *after* the current list was revealed.
        let later = b.remaining().any(|i| !now.contains(&i) && available(i));
        let bark = match (now.is_empty(), later) {
            (false, true) => BARK_REVEALED_MORE,
            (false, false) => BARK_REVEALED_LAST,
            (true, true) => BARK_NOTHING_MORE,
            (true, false) => BARK_NOTHING_LAST,
        };
        let reveal = now
            .into_iter()
            .map(|s| (s, if carried.contains(&s) { 2 } else { 1 }))
            .collect();
        Some((reveal, bark, BEGGAR_BARK_PRIORITY))
    }

    /// Scroll held by NPC `sprite` (`+0x500`), if any.
    pub fn held_scroll(&self, sprite: usize) -> Option<usize> {
        self.held.iter().find(|&&(n, _)| n == sprite).map(|&(_, s)| s)
    }

    /// Within [`NPC_SCROLL_REACH`] the hero takes the NPC's scroll (element 0xaf); dropped when he stops short,
    /// the scroll is gone or either one goes away.
    pub fn step_take(&mut self, scrolls: &mut super::ScrollSystem, sprites: &mut [crate::scene::Sprite]) {
        let Some((hero, npc)) = self.take_pending else { return };
        let pos = |sp: &crate::scene::Sprite| {
            sp.motion
                .as_deref()
                .map_or((sp.pos.0 as f32, sp.pos.1 as f32, false), |m| (m.pos.0, m.pos.1, m.is_moving()))
        };
        let (Some(hs), Some(ns), Some(scroll)) = (sprites.get(hero), sprites.get(npc), self.held_scroll(npc)) else {
            self.take_pending = None;
            return;
        };
        if hs.hidden || ns.hidden {
            self.take_pending = None;
            return;
        }
        let ((hx, hy, moving), (nx, ny, _)) = (pos(hs), pos(ns));
        let d = crate::actions::ground_dist((hx, hy), (nx, ny));
        if d <= NPC_SCROLL_REACH || (!moving && d <= NPC_SCROLL_SLACK) {
            self.take_pending = None;
            self.take_now(hero, scroll, scrolls, sprites);
        } else if !moving {
            self.take_pending = None;
        }
    }

    /// `hero` hears `npc`'s scroll (element `0xaf`). The NPC keeps it and can be asked again until the script takes
    /// it from him (`AttachScrollToNPC`): `0x4ba4e0` leaves his `+0x500` alone and doesn't look at the status [bin].
    pub fn take_now(
        &mut self,
        hero: usize,
        scroll: usize,
        scrolls: &mut super::ScrollSystem,
        sprites: &mut [crate::scene::Sprite],
    ) {
        if let Some(s) = scrolls.scrolls.get_mut(scroll) {
            s.collected = false;
        }
        scrolls.collect_now(hero, scroll, sprites);
    }

    pub fn drain_events(&mut self) -> Vec<BeggarEvent> {
        std::mem::take(&mut self.events)
    }

    /// Payment counters for mission saves (one per beggar, in order).
    pub fn paid_counts(&self) -> Vec<usize> {
        self.beggars.iter().map(|b| b.paid).collect()
    }

    /// Restore payment counters from [`Self::paid_counts`].
    pub fn set_paid_counts(&mut self, counts: &[usize]) {
        for (b, &n) in self.beggars.iter_mut().zip(counts) {
            b.paid = n.min(BEGGAR_MAX_PAYMENTS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(info: Vec<Vec<u16>>) -> BeggarSystem {
        BeggarSystem {
            beggars: vec![Beggar { sprite: 7, actor: 0, info, paid: 0 }],
            ..BeggarSystem::default()
        }
    }

    /// Barks of `FUN_00471090`; carried scrolls get status 2.
    #[test]
    fn sell_info_barks_and_statuses() {
        let mut info = vec![Vec::new(); 10];
        info[0] = vec![1, 2];
        info[2] = vec![3];
        let mut b = system(info);
        b.carried_scrolls = vec![2];
        let avail = |s: usize| s != 9;
        assert_eq!(
            b.sell_info(7, avail),
            Some((vec![(1, 1), (2, 2)], BARK_REVEALED_MORE, BEGGAR_BARK_PRIORITY))
        );
        assert_eq!(
            b.sell_info(7, avail),
            Some((vec![], BARK_NOTHING_MORE, BEGGAR_BARK_PRIORITY))
        );
        assert_eq!(
            b.sell_info(7, avail),
            Some((vec![(3, 1)], BARK_REVEALED_LAST, BEGGAR_BARK_PRIORITY))
        );
        assert_eq!(
            b.sell_info(7, avail),
            Some((vec![], BARK_NOTHING_LAST, BEGGAR_BARK_PRIORITY))
        );
        b.set_paid_counts(&[10]);
        assert_eq!(
            b.sell_info(7, avail),
            Some((vec![], BARK_PAID_OUT, BEGGAR_PAID_OUT_PRIORITY))
        );
        assert_eq!(b.paid_counts(), vec![10]);
        assert_eq!(b.sell_info(8, avail), None);
    }

    /// A scroll held by an NPC is taken by talking to it, as often as one likes until the script detaches it.
    #[test]
    fn hero_takes_scroll_held_by_npc() {
        use crate::scene::Scene;
        use crate::script::ScriptRuntime;
        let gd = game_data!();
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().expect("H01 script");
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        // Attach a scroll to a civilian, as `AttachScrollToNPC` (#233) does.
        let npc = (0..scene.sprites.len())
            .find(|&s| {
                scene.actions.npcs.get(&s).is_some_and(|n| n.is_civilian && !n.down())
                    && !scene.is_hostile_npc(s)
                    && !scene.sprites[s].hidden
                    && scene.sprites[s].motion.is_some()
                    && rt.host.world.entity_of_sprite(s).is_some_and(|e| rt.host.world.entities[e].area_building.is_none())
            })
            .expect("a civilian");
        let scroll = (0..scene.world.scrolls.scrolls.len())
            .find(|&i| !scene.world.scrolls.scrolls[i].collected && rt.host.world.slot_entity(crate::script::world::EntityKind::Scroll, i).is_some())
            .expect("a scroll");
        let se = rt.host.world.slot_entity(crate::script::world::EntityKind::Scroll, scroll).unwrap();
        let ne = rt.host.world.entity_of_sprite(npc).unwrap();
        rt.host.world.entities[ne].carried_scroll = Some(se);
        let mut t = 1;
        scene.step(t);
        rt.tick(&mut scene);
        assert_eq!(scene.world.beggars.held_scroll(npc), Some(scroll));
        assert!(!scene.world.scrolls.scrolls[scroll].collected);
        let h = scene.heroes()[0];
        // Stand the hero 30 px from the NPC.
        let (np, area, layer) = {
            let m = scene.sprites[npc].motion.as_deref().unwrap();
            (m.pos, m.area, m.layer)
        };
        let sp = &mut scene.sprites[h];
        let a = sp.object().anchor;
        let m = sp.motion.as_deref_mut().unwrap();
        (m.pos, m.area, m.layer) = ((np.0 + 30.0, np.1), area, layer);
        m.path.clear();
        m.next = 0;
        sp.pos = m.feet();
        sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
        assert_eq!(scene.npc_scroll_for(h, npc), Some(scroll));
        scene.order_take_npc_scroll(h, npc).expect("take the scroll");
        assert!(scene.world.scrolls.scrolls[scroll].collected);
        t += 1;
        scene.step(t);
        rt.tick(&mut scene);
        assert_eq!(scene.npc_scroll_for(h, npc), Some(scroll));
        rt.host.world.entities[ne].carried_scroll = None;
        t += 1;
        scene.step(t);
        rt.tick(&mut scene);
        assert_eq!(scene.npc_scroll_for(h, npc), None);
    }

    /// H01's beggar (actor 6, lists `[12] [11] [10] [9] [13]`): under 50 nothing happens (`0x470e50`); with the
    /// money Robin walks up, pays, scroll 12 is revealed with bark 99; a held scroll is handed over whatever the
    /// purse.
    #[test]
    fn h01_player_pays_beggar() {
        use crate::game::{context_cursor, pick_npc};
        use crate::scene::Scene;
        use crate::script::ScriptRuntime;
        use crate::text::TextSystem;
        use crate::ui::{CursorKind, Hud};
        let gd = game_data!();
        let sys = TextSystem::load(&gd).unwrap();
        // (campaign money, mission purse, payable)
        for (campaign, purse, payable) in [(None, 0, false), (Some(0), 0, false), (Some(30), 0, false), (Some(100), 0, true), (None, 60, true), (Some(20), 40, true)] {
            let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
            // Four guards see Robin on the way and scare the beggar off; not the matter here.
            scene.ai.perception = false;
            let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().expect("H01 script");
            rt.popup_auto_close = Some(5);
            rt.start(&scene);
            scene.campaign_money = campaign;
            scene.actions.purse = purse;
            let mut t = 0;
            while t < 4 {
                t += 1;
                scene.step(t);
                rt.tick(&mut scene);
            }
            let b = scene.world.beggars.beggars.iter().find(|b| b.actor == 6).expect("H01 beggar").sprite;
            assert_eq!(scene.world.beggars.held_scroll(b), None);
            let robin = scene.heroes().into_iter().find(|&h| scene.sprites[h].label.starts_with("RobinHood")).unwrap();
            let hud = Hud::new(&gd, &sys, &scene).unwrap();
            let feet = scene.feet_of(b);
            let over = |scene: &Scene| (0..60).map(|dy| (feet.0, feet.1 - dy as f32)).find(|&p| pick_npc(scene, p, t) == Some(b));
            // Unseen, he does not give himself away.
            scene.set_blipped(b, true);
            assert_eq!(over(&scene), None);
            scene.set_blipped(b, false);
            let p = over(&scene).expect("hover the beggar");
            let cursor = context_cursor(&scene, &hud, &[robin], None, p, t);
            let robin_at = scene.feet_of(robin);
            // Scroll 12 (SKRO flag 0) is not on the map until the beggar tells where it is.
            let sp12 = scene.world.scrolls.scrolls[12].sprite.unwrap();
            assert!(scene.sprites[sp12].hidden && scene.world.scrolls.scrolls[12].status == 0);
            let click = scene.order_beggar_or_scroll(robin, b, false).expect("beggar click is handled");
            let money = scene.band_money();
            if !payable {
                assert_eq!(cursor, CursorKind::GiveMoneyShort, "{campaign:?}/{purse}");
                assert_eq!(click, Err("not enough money"));
                for _ in 0..300 {
                    t += 1;
                    scene.step(t);
                    rt.tick(&mut scene);
                }
                assert_eq!(scene.feet_of(robin), robin_at, "Robin stays put");
                assert!(scene.world.beggars.drain_events().is_empty());
                assert_eq!(scene.band_money(), money);
                continue;
            }
            assert_eq!(cursor, CursorKind::GiveMoney, "{campaign:?}/{purse}");
            assert_eq!(click, Ok(()));
            let (mut played, mut thanked, mut paid) = (false, false, None);
            for _ in 0..1500 {
                t += 1;
                scene.step(t);
                played |= scene.sprites[robin].anim == GIVE_MONEY_ANIM;
                thanked |= scene.sprites[b].anim == BEGGAR_THANKS_ANIM;
                rt.tick(&mut scene);
                if let Some(ev) = scene.world.beggars.drain_events().pop() {
                    paid = Some(ev);
                }
                if paid.is_some() && thanked {
                    break;
                }
            }
            assert!(played, "Robin plays anim 125");
            assert!(thanked, "the beggar plays anim 265");
            assert_eq!(
                paid,
                Some(BeggarEvent::Paid { hero: robin, beggar: b, revealed: vec![12], bark: BARK_REVEALED_MORE, priority: BEGGAR_BARK_PRIORITY })
            );
            assert_eq!(scene.band_money(), money - BEGGAR_PRICE);
            assert_eq!(scene.world.scrolls.scrolls[12].status, 1);
            assert!(!scene.sprites[sp12].hidden, "the paid-for scroll appears");
            assert!(crate::actions::ground_dist(scene.feet_of(robin), scene.feet_of(b)) <= BEGGAR_REACH * 2.0);
        }

        // The `+0x500` test comes first: a beggar holding a scroll hands it over even to an empty purse [obs].
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().expect("H01 script");
        rt.popup_auto_close = Some(5);
        rt.start(&scene);
        let b = scene.world.beggars.beggars.iter().find(|b| b.actor == 6).unwrap().sprite;
        let scroll = 113usize.min(scene.world.scrolls.scrolls.len() - 1);
        let scroll = (0..=scroll).rev()
            .find(|&i| !scene.world.scrolls.scrolls[i].collected && rt.host.world.slot_entity(crate::script::world::EntityKind::Scroll, i).is_some())
            .expect("a scroll");
        let se = rt.host.world.slot_entity(crate::script::world::EntityKind::Scroll, scroll).unwrap();
        let ne = rt.host.world.entity_of_sprite(b).unwrap();
        rt.host.world.entities[ne].carried_scroll = Some(se);
        let mut t = 1;
        scene.step(t);
        rt.tick(&mut scene);
        assert_eq!(scene.world.beggars.held_scroll(b), Some(scroll));
        let robin = scene.heroes().into_iter().find(|&h| scene.sprites[h].label.starts_with("RobinHood")).unwrap();
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        let feet = scene.feet_of(b);
        scene.set_blipped(b, false);
        let p = (0..60).map(|dy| (feet.0, feet.1 - dy as f32)).find(|&p| pick_npc(&scene, p, t) == Some(b)).unwrap();
        assert_eq!(context_cursor(&scene, &hud, &[robin], None, p, t), CursorKind::GiveMoneyShort);
        assert_eq!(scene.order_beggar_or_scroll(robin, b, false), Some(Ok(())));
        for _ in 0..1500 {
            t += 1;
            scene.step(t);
            rt.tick(&mut scene);
            if scene.world.scrolls.scrolls[scroll].collected {
                break;
            }
        }
        assert!(scene.world.scrolls.scrolls[scroll].collected, "the beggar hands his scroll over");
        assert_eq!(scene.band_money(), 0);
    }
}
