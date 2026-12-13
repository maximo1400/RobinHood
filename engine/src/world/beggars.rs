//! Beggars who sell information (civilian kind 4, `OILE` lists read by `FUN_00470a10`).
//!
//! A named hero with at least [`BEGGAR_PRICE`] in the purse right-clicks a beggar (cursor `0x67`,
//! `0x68` when the purse is short, `FUN_00470f70`) [obs]. The beggar's action vfunc
//! (`FUN_00470e50`) posts element `0x71` with a 36 px approach; the PC accept function
//! (`FUN_00494920`) turns it into order `0x7d` = 125 [obs]. The hero plays anim 125 facing the
//! beggar; at its end the beggar gets element `0x76` and the purse loses 50 (`FUN_00450b60(1, -50)`,
//! case `0x11` of `FUN_00496510`) [obs]. The beggar plays order `0x109` (anim 265) and at its key
//! frame `FUN_00471090` reveals the scrolls of list `paid` (`+0x704`) and barks [obs]
//! (element `0x76` → order `0x109` [inf]).
//!
//! `FUN_00471090`: after ten payments the beggar barks `0x66` (`FUN_00418c40(0x66, 0)`). Otherwise
//! list `paid` is checked for scrolls still on the map and unrevealed (`FUN_004ba4c0`: `+0x12 &&
//! +0x164 == 0`, `+0x164` = scroll status); each one gets status 1 (`FUN_004ba7a0(1)`) or, when an
//! NPC carries it, status 2 and a marker on the carrier (`FUN_004ba550` / `FUN_004ba5d0`), and is
//! queued on the minimap (`FUN_0054a440`, see `crate::ui::hud::MinimapReveal`) [obs]. The bark is 99
//! when a list from `paid` on still holds such a scroll (`FUN_00470310`), else 101; with nothing to
//! reveal it is 100 / 102 (`FUN_00418c40(id, 10)`) [obs]. Then `+0x6fc = 3`, `paid += 1` [obs].
//!
//! Any NPC holding a scroll (`AttachScrollToNPC`, `+0x500`), a beggar included, is not paid: the
//! action vfunc falls back to `FUN_0048be40`, whose `+0x500 != 0` branch builds a talk sequence
//! (elements `0x7f`, `0x1b` hero→NPC and NPC→hero, `0x80`, then `0xaf` with params `0x28` scroll,
//! `0x29` hero, `0x2a` NPC; approach 30..50 px, `FUN_004a0340(.., 0x1e, 0x32, ..)`) [obs]. Element
//! `0xaf` (`FUN_004ca410` case `0xaf`) calls `FUN_004ba4e0(hero)` on the scroll: the same "taken"
//! routine as a ground pickup (status 3, sound `0xc0`, script `IsTaken`) [obs]. The NPC's cursor is
//! `0xf8` (talk, `FUN_0048c380`) except a beggar facing a named hero, who keeps `0x67` / `0x68` [obs].
//! Engine: [`BeggarSystem::take_pending`] / [`BeggarSystem::step_take`]; the NPC keeps walking
//! (elements `0x7f` / `0x80` / `0x1b` are AI-side) [unk/impl].

use crate::formats::actors::Actor;

/// Price of one piece of information (`FUN_00470f70` / `FUN_00470e50` purse test) [obs].
pub const BEGGAR_PRICE: i32 = 50;
/// Approach distance of the give-money element `0x71` (`0x24`) [obs].
pub const BEGGAR_REACH: f32 = 36.0;
/// Hero order / animation 125 (`0x7d`) [obs].
pub const GIVE_MONEY_ANIM: u16 = 125;
/// Beggar order / animation 265 (`0x109`) [obs].
pub const BEGGAR_THANKS_ANIM: u16 = 265;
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
/// Approach of the take-scroll talk sequence (`FUN_004a0340(.., 0x1e, 0x32, ..)`: 30..50 px) [obs];
/// the engine takes the scroll anywhere within the outer bound [inf].
pub const NPC_SCROLL_REACH: f32 = 50.0;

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

/// Something a beggar did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeggarEvent {
    /// `hero` paid `beggar` (sprite) [`BEGGAR_PRICE`]; `revealed` scrolls got shown on the map
    /// (minimap reveal queue) and the beggar barks `bark`, a global NPC remark id (civilian
    /// situation `bark - 78`, `notes/barks.md`).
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
    /// NPC sprites that handed their scroll over; `crate::script` clears `carried_scroll`.
    pub detached: Vec<usize>,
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

    /// `FUN_00471090`: beggar `sprite` was paid. `available(scroll)` tells whether a scroll is
    /// still on the map and not taken. Returns the scrolls to reveal (with their new status),
    /// the bark id and its `FUN_00418c40` priority (10 normal, 0 paid-out), and counts the payment.
    pub fn sell_info(
        &mut self,
        sprite: usize,
        available: impl Fn(usize) -> bool,
    ) -> Option<(Vec<(usize, u8)>, u16, u8)> {
        let carried = self.carried_scrolls.clone();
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
        let later = b.info.iter().skip(b.paid + 1).any(|l| !live(l).is_empty());
        let bark = match (now.is_empty(), later) {
            (false, true) => BARK_REVEALED_MORE,
            (false, false) => BARK_REVEALED_LAST,
            (true, true) => BARK_NOTHING_MORE,
            (true, false) => BARK_NOTHING_LAST,
        };
        b.paid += 1;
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

    /// Advance the take-scroll order: within [`NPC_SCROLL_REACH`] of the NPC the hero takes its
    /// scroll (element `0xaf` → `FUN_004ba4e0`, as a ground pickup); the order is dropped when the
    /// hero stops short, the NPC no longer holds a scroll or either one goes away.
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
        if crate::actions::ground_dist((hx, hy), (nx, ny)) <= NPC_SCROLL_REACH {
            self.take_pending = None;
            self.take_now(hero, npc, scroll, scrolls, sprites);
        } else if !moving {
            self.take_pending = None;
        }
    }

    /// `hero` takes `npc`'s scroll at once (element `0xaf`).
    pub fn take_now(
        &mut self,
        hero: usize,
        npc: usize,
        scroll: usize,
        scrolls: &mut super::ScrollSystem,
        sprites: &mut [crate::scene::Sprite],
    ) -> bool {
        if scrolls.collect_now(hero, scroll, sprites).is_none() {
            return false;
        }
        self.held.retain(|&(n, _)| n != npc);
        self.holding.retain(|&n| n != npc);
        self.carried_scrolls.retain(|&s| s != scroll);
        self.detached.push(npc);
        true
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

    /// `FUN_00471090` bark selection: 99 / 101 with a reveal, 100 / 102 without, `0x66` when
    /// paid out; carried scrolls get status 2.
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

    /// An NPC holding a scroll (`AttachScrollToNPC`) hands it over to a hero who talks to it
    /// (element `0xaf`): the scroll is taken like a ground pickup and the script detaches it from
    /// the NPC.
    #[test]
    fn hero_takes_scroll_held_by_npc() {
        use crate::gamedata::test_game_data;
        use crate::scene::Scene;
        use crate::script::ScriptRuntime;
        let Some(gd) = test_game_data() else { return };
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
                    && rt.host.world.entity_of_sprite(s).is_some()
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
        assert_eq!(scene.world.beggars.held_scroll(npc), None);
        let e = rt.host.world.entity_of_sprite(npc).unwrap();
        assert_eq!(rt.host.world.entities[e].carried_scroll, None);
        assert_eq!(scene.npc_scroll_for(h, npc), None);
    }

    /// H01's beggar (actor 6, `CVMT Mendicant`, lists `[12] [11] [10] [9] [13]`) as a player meets
    /// him: Robin selected, hover, right click, then ticks until the order ends. Under 50 in the
    /// band purse (H01 opens the campaign with £0) the cursor is `0x68` and the click does nothing
    /// (`FUN_00470e50` returns 0); with the money (campaign or a theft) the cursor is `0x67`, Robin
    /// walks up, plays anim 125, the purse loses 50, scroll 12 is revealed and the beggar barks 99
    /// while playing anim 265. A beggar holding a scroll hands it over whatever the purse.
    #[test]
    fn h01_player_pays_beggar() {
        use crate::game::{context_cursor, pick_npc};
        use crate::gamedata::test_game_data;
        use crate::scene::Scene;
        use crate::script::ScriptRuntime;
        use crate::text::TextSystem;
        use crate::ui::{CursorKind, Hud};
        let Some(gd) = test_game_data() else { return };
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
            let p = (0..60).map(|dy| (feet.0, feet.1 - dy as f32)).find(|&p| pick_npc(&scene, p, t) == Some(b)).expect("hover the beggar");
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

        // A beggar holding a scroll (`AttachScrollToNPC`) is talked to and hands it over, even with
        // an empty purse (cursor still `0x68`, the `+0x500` test comes first) [obs].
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
        assert_eq!(scene.world.beggars.held_scroll(b), None);
        assert_eq!(scene.band_money(), 0);
    }
}
