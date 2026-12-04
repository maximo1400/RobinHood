//! Hero items on the shipped data (skipped when `game/` is missing): the slot → order mapping, the
//! animation, the charge used and the effect each item has on a guard.

use super::tests::{MISSION, hero, place_near, run, soldier};
use super::*;
use crate::ai::{main_state, sub};
use crate::gamedata::test_game_data;

fn scene(ai: bool) -> Option<Scene> {
    let gd = test_game_data()?;
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = ai;
    Some(s)
}

/// Run until hero `h` is idle (at most `max` ticks), collecting the action events and the item
/// stimuli the AI would read.
fn run_item(
    s: &mut Scene,
    t: &mut u64,
    h: usize,
    watch: &[usize],
    seen: &mut [Vec<u16>],
) -> (Vec<ActionEvent>, Vec<Heard>) {
    let (mut evs, mut heard) = (Vec::new(), Vec::new());
    for _ in 0..600 {
        run(s, t, 1, watch, seen);
        evs.extend(s.drain_action_events());
        heard.extend(s.actions.stimuli.heard.iter().copied());
        if !s.actions.heroes[&h].busy() && s.actions.projectiles.iter().all(|p| p.kind == Missile::Arrow) {
            break;
        }
    }
    (evs, heard)
}

/// Every action slot of the H02 band maps to an order; the counts come from profile.cpf.
#[test]
fn item_slots_map_to_orders() {
    let Some(s) = scene(false) else { return };
    let r = hero(&s, "RobinHood");
    let w = hero(&s, "WillScarlet");
    let j = hero(&s, "LittleJohn");
    let tuck = hero(&s, "Friar Tuck");
    let st = hero(&s, "Stuteley");
    assert_eq!(s.slot_order(r, 0), Some(Order::Shoot));
    assert_eq!(s.slot_order(r, 1), Some(Order::Punch), "item 2 = knock out");
    assert_eq!(s.slot_order(r, 2), Some(Order::ThrowPurse));
    assert_eq!(s.slot_order(w, 0), Some(Order::Catapult));
    assert_eq!(s.slot_order(j, 0), Some(Order::Whistle));
    assert_eq!(s.slot_order(tuck, 2), Some(Order::EatMeat));
    assert_eq!(s.slot_order(st, 1), Some(Order::ThrowApple));
    assert_eq!(s.actions.heroes[&r].item_count(ITEM_PURSE), 6);
    assert_eq!(s.actions.heroes[&w].item_count(ITEM_CATAPULT), 12);
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_MEAT), 6);
    assert_eq!(s.actions.heroes[&st].item_count(ITEM_APPLE), 6);
    assert_eq!(s.armed_hero(&[r, w], Order::Catapult), Some(w));
    // Items a hero does not carry are refused.
    let v = soldier(&s, 0);
    assert_eq!(s.can_order(r, Order::Catapult, v), Err("no such item"));
    assert_eq!(s.can_order(j, Order::Whistle, v), Err("used on oneself"));
    assert!(s.can_order(j, Order::Whistle, j).is_ok(), "the whistle needs no charge");
}

/// Will's catapult: anim 220, one stone used, the stone hits the soldier (element 0x29: health 10,
/// KO 100).
#[test]
fn catapult_stone_hits_a_guard() {
    let Some(mut s) = scene(false) else { return };
    let w = hero(&s, "WillScarlet");
    let v = soldier(&s, 0);
    place_near(&mut s, w, v, 150.0);
    let health = s.actions.npcs[&v].health;
    s.order_action(w, Order::Catapult, v).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    let (evs, _) = run_item(&mut s, &mut t, w, &[w, v], &mut seen);
    assert!(seen[0].contains(&ids::CATAPULT), "will anims {:?}", seen[0]);
    assert_eq!(s.actions.heroes[&w].item_count(ITEM_CATAPULT), 11);
    assert!(
        evs.iter().any(|e| matches!(e, ActionEvent::MissileLanded { kind: Missile::Stone, hit: Some(x), .. } if *x == v)),
        "events {evs:?}"
    );
    assert!(evs.iter().any(|e| matches!(e, ActionEvent::Hit { target, hit, .. } if *target == v && *hit == STONE_HIT)));
    assert_eq!(s.actions.npcs[&v].health, health - 10);
}

/// Stuteley's apple: anim 218, one apple used, no damage, and `EVENT-APPLE` for the guard hit, carrying
/// Stuteley's position.
#[test]
fn apple_hits_a_guard_with_event_apple() {
    let Some(mut s) = scene(false) else { return };
    let st = hero(&s, "Stuteley");
    let v = soldier(&s, 0);
    place_near(&mut s, st, v, 150.0);
    let from = s.feet_of(st);
    let health = s.actions.npcs[&v].health;
    s.order_action(st, Order::ThrowApple, v).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    let (evs, heard) = run_item(&mut s, &mut t, st, &[st], &mut seen);
    assert!(seen[0].contains(&ids::THROW_APPLE), "anims {:?}", seen[0]);
    assert_eq!(s.actions.heroes[&st].item_count(ITEM_APPLE), 5);
    assert!(evs.iter().any(|e| matches!(e, ActionEvent::MissileLanded { kind: Missile::Apple, hit: Some(x), .. } if *x == v)));
    let h = heard.iter().find(|h| h.kind == HeardKind::Apple).expect("EVENT-APPLE");
    assert_eq!(h.to, Some(v));
    assert!(ground_dist(h.pos, from) < 1.0, "the thrower's position");
    assert_eq!(s.actions.npcs[&v].health, health, "an apple does no damage");
}

/// With the AI on, the guard hit by an apple turns to watch where it came from (main state 2).
#[test]
fn apple_makes_the_guard_wonder() {
    let Some(mut s) = scene(true) else { return };
    let st = hero(&s, "Stuteley");
    let v = soldier(&s, 0);
    let Some(k) = s.ai.npc_of(v) else { return };
    // Only this guard acts; the others would spot the band.
    for (i, n) in s.ai.npcs.iter_mut().enumerate() {
        n.locked = i != k;
    }
    place_near(&mut s, st, v, 150.0);
    s.order_action(st, Order::ThrowApple, v).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    let mut wondered = false;
    for _ in 0..300 {
        run(&mut s, &mut t, 1, &[st], &mut seen);
        let n = &s.ai.npcs[k];
        if n.main == main_state::WONDERING && n.sub == sub::WONDERING_WATCHING {
            wondered = true;
            break;
        }
    }
    assert!(wondered, "guard {:?} / {:x}", s.ai.npcs[k].main, s.ai.npcs[k].sub);
}

/// Robin's purse: aimed at a ground point (not a character), anim 124, one purse used, and the hearing
/// noise type 9 (radius 200) where it lands.
#[test]
fn purse_lands_on_the_ground_as_a_lure() {
    let Some(mut s) = scene(false) else { return };
    let r = hero(&s, "RobinHood");
    let v = soldier(&s, 0);
    place_near(&mut s, r, v, 160.0);
    assert_eq!(s.order_action(r, Order::ThrowPurse, v), Err("needs a ground point"));
    let vp = s.feet_of(v);
    let at = (vp.0 + 60.0, vp.1);
    s.order_at(r, Order::ThrowPurse, at).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    let (evs, heard) = run_item(&mut s, &mut t, r, &[r], &mut seen);
    assert!(seen[0].contains(&ids::THROW_PURSE), "anims {:?}", seen[0]);
    assert_eq!(s.actions.heroes[&r].item_count(ITEM_PURSE), 5);
    assert!(evs.iter().any(|e| matches!(e, ActionEvent::MissileLanded { kind: Missile::Purse, .. })));
    let h = heard.iter().find(|h| h.kind == HeardKind::Purse).expect("purse noise");
    assert!(ground_dist(h.pos, at) < 2.0);
    assert_eq!(h.radius, PURSE_RADIUS);
    assert!(ground_dist(h.pos, s.feet_of(v)) < PURSE_RADIUS, "the guard is in earshot");
}

/// Little John's whistle: anim 254 in place, hearing noise type 10 (radius 400) at his feet; with the
/// AI on, a guard in earshot goes to SEEKING-JUST-WATCHING.
#[test]
fn whistle_calls_a_guard_over() {
    let Some(mut s) = scene(true) else { return };
    let j = hero(&s, "LittleJohn");
    let v = soldier(&s, 0);
    let Some(k) = s.ai.npc_of(v) else { return };
    for (i, n) in s.ai.npcs.iter_mut().enumerate() {
        n.locked = i != k;
    }
    place_near(&mut s, j, v, 250.0);
    let at = s.feet_of(j);
    s.order_action(j, Order::Whistle, j).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    let (mut heard, mut watched) = (None, false);
    for _ in 0..300 {
        run(&mut s, &mut t, 1, &[j], &mut seen);
        if let Some(h) = s.actions.stimuli.heard.iter().find(|h| h.kind == HeardKind::Whistle) {
            heard = Some(*h);
        }
        watched |= s.ai.npcs[k].sub == sub::SEEKING_JUST_WATCHING;
        if watched {
            break;
        }
    }
    assert!(seen[0].contains(&ids::WHISTLE), "anims {:?}", seen[0]);
    let h = heard.expect("whistle noise");
    assert_eq!(h.radius, WHISTLE_RADIUS);
    assert!(ground_dist(h.pos, at) < 1.0);
    assert!(watched, "guard {:?} / {:x}", s.ai.npcs[k].main, s.ai.npcs[k].sub);
    assert_eq!(s.ai.npcs[k].main, main_state::SEEKING);
}

/// Tuck eats a leg of lamb: anim 238 in place, health + 80 capped at 100, one leg used.
#[test]
fn leg_of_lamb_heals_tuck() {
    let Some(mut s) = scene(false) else { return };
    let tuck = hero(&s, "Friar Tuck");
    s.actions.heroes.get_mut(&tuck).unwrap().health = 10;
    s.order_action(tuck, Order::EatMeat, tuck).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    run_item(&mut s, &mut t, tuck, &[tuck], &mut seen);
    assert!(seen[0].contains(&ids::EAT_MEAT), "anims {:?}", seen[0]);
    assert_eq!(s.actions.heroes[&tuck].health, 90);
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_MEAT), 5);
    s.order_action(tuck, Order::EatMeat, tuck).unwrap();
    run_item(&mut s, &mut t, tuck, &[tuck], &mut seen);
    assert_eq!(s.actions.heroes[&tuck].health, 100, "capped at 100");
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_MEAT), 4);
    // None left: refused.
    let slot = 2;
    s.actions.heroes.get_mut(&tuck).unwrap().ammo[slot] = 0;
    assert_eq!(s.can_order(tuck, Order::EatMeat, tuck), Err("none left"));
}

// ------------------------------------------------------------------ round 15: net, wasps, ale, strangle

/// The solver step counts (`FUN_004b4260` with steps 0) for the thrown missiles [bin].
#[test]
fn trajectory_solver_flight_times() {
    assert_eq!(items::solver_steps(15.0, 0.8), 4);
    assert_eq!(items::solver_steps(15.0, 0.2), 6);
    assert_eq!(items::solver_steps(30.0, 0.6), 6);
    assert_eq!(items::solver_steps(50.0, 0.5), 8);
    assert_eq!(items::solver_steps(0.001, 0.1), 2);
    assert_eq!(items::solver_steps(3.0, 0.1), 4);
    assert_eq!(items::flight(Missile::Apple), (5, 15.0));
    assert_eq!(items::flight(Missile::Nest), (9, 50.0));
    // A facing offset goes back to the same facing.
    for d in 0..16 {
        let o = items::dir_offset(d, 30.0);
        assert_eq!(anim::dir_from_vector(o.0, o.1), d);
    }
}

/// Stuteley's net, Tuck's wasps and ale and Will's strangle are on their action slots.
#[test]
fn round15_item_slots() {
    let Some(s) = scene(false) else { return };
    let w = hero(&s, "WillScarlet");
    let tuck = hero(&s, "Friar Tuck");
    let st = hero(&s, "Stuteley");
    assert_eq!(s.slot_order(st, 0), Some(Order::ThrowNet));
    assert_eq!(s.slot_order(tuck, 0), Some(Order::ThrowWasps));
    assert_eq!(s.slot_order(tuck, 1), Some(Order::SetAle));
    assert_eq!(s.slot_order(w, 1), Some(Order::Strangle));
    assert_eq!(s.actions.heroes[&st].item_count(ITEM_NET), 6);
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_WASPS), 6);
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_ALE), 6);
    let v = soldier(&s, 0);
    assert!(s.can_order(w, Order::Strangle, v).is_ok(), "the strangle needs no charge");
    assert!(s.can_order(tuck, Order::SetAle, tuck).is_ok());
    // Pool sprites for the carried items, hidden until used.
    for p in [items::Prop::Net, items::Prop::Nest, items::Prop::Wasp, items::Prop::Ale, items::Prop::Coin, items::Prop::Apple] {
        let n = s.actions.items.pool.iter().filter(|x| x.0 == p).count();
        assert!(n > 0, "{p:?} pool");
    }
    assert!(s.actions.items.pool.iter().all(|&(_, i)| s.sprites[i].hidden));
}

/// Thrown missiles are drawn: the apple flies with anim 196 of `ACCESSORIES_Apple` and is hidden again
/// once it lands.
#[test]
fn thrown_apple_is_drawn_in_flight() {
    let Some(mut s) = scene(false) else { return };
    let st = hero(&s, "Stuteley");
    let v = soldier(&s, 0);
    place_near(&mut s, st, v, 150.0);
    s.order_action(st, Order::ThrowApple, v).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    let mut flew = false;
    for _ in 0..300 {
        run(&mut s, &mut t, 1, &[st], &mut seen);
        if let Some(p) = s.actions.projectiles.iter().find(|p| p.kind == Missile::Apple) {
            let sp = &s.sprites[p.sprite];
            assert_eq!(sp.label, "ACCESSORIES_Apple");
            flew |= !sp.hidden && sp.anim == items::PROP_FLY;
        } else if flew {
            break;
        }
    }
    assert!(flew, "apple drawn in flight");
    assert!(s.actions.items.pool.iter().filter(|x| x.0 == items::Prop::Apple).all(|&(_, i)| s.sprites[i].hidden));
}

/// The net (order 168, `FUN_0049f380`) lands on a guard: one net used, the guard caught (anim 133
/// looped, AI held, WONDERING-UNDER-NET), the net drawn holding him; he stays caught until a comrade
/// takes the net off.
#[test]
fn net_catches_a_guard_until_freed() {
    let Some(mut s) = scene(false) else { return };
    let st = hero(&s, "Stuteley");
    let v = soldier(&s, 0);
    let mate = soldier(&s, 1);
    place_near(&mut s, st, v, 150.0);
    place_near(&mut s, mate, v, 60.0);
    assert_eq!(s.order_action(st, Order::ThrowNet, v), Err("needs a ground point"));
    let at = s.feet_of(v);
    s.order_at(st, Order::ThrowNet, at).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    let (evs, _) = run_item(&mut s, &mut t, st, &[st, v], &mut seen);
    assert!(seen[0].contains(&ids::THROW_NET), "anims {:?}", seen[0]);
    assert_eq!(s.actions.heroes[&st].item_count(ITEM_NET), 5);
    assert!(evs.iter().any(|e| matches!(e, ActionEvent::MissileLanded { kind: Missile::Net, hit: Some(x), .. } if *x == v)), "{evs:?}");
    let net = s.net_of(v).expect("caught");
    assert_eq!(s.net_of(mate), None, "60 px away: outside the net");
    assert!(s.npc_busy(v));
    assert!(s.ai.is_locked(v));
    if let Some(k) = s.ai.npc_of(v) {
        assert_eq!(s.ai.npcs[k].sub, sub::UNDER_NET);
    }
    run(&mut s, &mut t, 200, &[st, v], &mut seen);
    assert_eq!(s.net_of(v), Some(net), "still caught");
    assert_eq!(s.sprites[v].anim, ids::NETTED);
    assert!(!s.sprites[net].hidden);
    assert_eq!(s.sprites[net].anim, items::NET_HOLD);
    // The comrade kneels and takes the net off.
    assert!(s.npc_free_net(mate, v));
    for _ in 0..300 {
        run(&mut s, &mut t, 1, &[st, v], &mut seen);
        if s.net_of(v).is_none() {
            break;
        }
    }
    assert_eq!(s.net_of(v), None, "freed");
    assert!(!s.ai.is_locked(v));
    run(&mut s, &mut t, 100, &[st, v], &mut seen);
    assert!(s.sprites[net].hidden, "the torn net is cleared");
    assert!(s.actions.items.nets.is_empty());
}

/// Tuck's wasps' nest (order 243, `FUN_0049f210`): 20 wasps take off and sting the guard by it
/// (element 0x89: flailing order 166, no damage).
#[test]
fn wasps_sting_a_guard() {
    let Some(mut s) = scene(false) else { return };
    let tuck = hero(&s, "Friar Tuck");
    let v = soldier(&s, 0);
    place_near(&mut s, tuck, v, 150.0);
    let health = s.actions.npcs[&v].health;
    let vp = s.feet_of(v);
    s.order_at(tuck, Order::ThrowWasps, (vp.0 + 20.0, vp.1)).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    run_item(&mut s, &mut t, tuck, &[tuck, v], &mut seen);
    assert!(seen[0].contains(&ids::THROW_WASPS), "anims {:?}", seen[0]);
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_WASPS), 5);
    assert_eq!(s.actions.items.wasps.len(), items::WASP_COUNT);
    assert!(s.actions.items.wasps.iter().any(|w| !s.sprites[w.sprite].hidden), "wasps drawn");
    for _ in 0..400 {
        run(&mut s, &mut t, 1, &[tuck, v], &mut seen);
        if seen[1].contains(&ids::STUNG) {
            break;
        }
    }
    assert!(seen[1].contains(&ids::STUNG), "guard anims {:?}", seen[1]);
    assert_eq!(s.actions.npcs[&v].health, health, "stings do no damage");
    assert!(s.actions.items.wasps.len() < items::WASP_COUNT, "a stinging wasp dies");
}

/// Tuck sets down an ale (order 241, case 0x31): one ale used, the ale object placed; a guard with the
/// AI on sees it (ALE-REACTIONTIME), walks over and drinks it (order 165): ale gone, drunk + 50.
#[test]
fn ale_is_drunk_by_a_guard() {
    let Some(mut s) = scene(true) else { return };
    let tuck = hero(&s, "Friar Tuck");
    let v = soldier(&s, 0);
    let Some(k) = s.ai.npc_of(v) else { return };
    for (i, n) in s.ai.npcs.iter_mut().enumerate() {
        n.locked = i != k;
    }
    s.ai.perception = false;
    // Tuck far behind, out of the way.
    place_near(&mut s, tuck, v, 300.0);
    s.order_action(tuck, Order::SetAle, tuck).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    run_item(&mut s, &mut t, tuck, &[tuck, v], &mut seen);
    assert!(seen[0].contains(&ids::SET_ALE), "anims {:?}", seen[0]);
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_ALE), 5);
    assert_eq!(s.actions.items.ales.len(), 1);
    // Move the ale 50 px in front of the guard.
    let ale = s.actions.items.ales[0].sprite;
    let dir = sprite_dir(&s.sprites[v]);
    let vp = s.feet_of(v);
    let o = items::dir_offset(dir, 50.0);
    let pos = (vp.0 + o.0, vp.1 + o.1);
    s.actions.items.ales[0].pos = pos;
    s.show_prop(ale, items::PROP_STAND, 0, pos, 0.0, true);
    s.ai.perception = true;
    let (mut reacted, mut drank) = (false, false);
    for _ in 0..600 {
        run(&mut s, &mut t, 1, &[tuck, v], &mut seen);
        reacted |= s.ai.npcs[k].sub == sub::ALE_REACTIONTIME;
        drank |= s.sprites[v].anim == ids::DRINK_ALE;
        if s.actions.npcs[&v].drunk > 0 {
            break;
        }
    }
    assert!(reacted, "guard {:x}", s.ai.npcs[k].sub);
    assert!(drank, "guard anims {:?}", seen[1]);
    assert_eq!(s.actions.npcs[&v].drunk, items::ALE_DRUNK);
    assert!(s.actions.items.ales.is_empty(), "the ale is consumed");
    assert!(s.sprites[ale].hidden);
}

/// Will's strangle (order 244, `FUN_004df330`): he walks up behind (reach 25), the guard is held
/// (EVENT-STOP → order 96) and dies at the end (damage = his whole health).
#[test]
fn strangle_kills_a_guard() {
    let Some(mut s) = scene(false) else { return };
    let w = hero(&s, "WillScarlet");
    let v = soldier(&s, 0);
    place_near(&mut s, w, v, 80.0);
    s.order_action(w, Order::Strangle, v).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    run_item(&mut s, &mut t, w, &[w, v], &mut seen);
    assert!(seen[0].contains(&ids::STRANGLE), "will anims {:?}", seen[0]);
    assert!(seen[1].contains(&ids::STOPPED), "guard anims {:?}", seen[1]);
    assert_eq!(s.npc_state(v), Some(NpcState::Dead));
}

/// The purse costs 50 (`FUN_00450b60(1, -50)`) and scatters 5 coins 10..41 px around the landing point
/// (`FUN_004b9220`); a guard picking one up gets 10.
#[test]
fn purse_costs_money_and_scatters_coins() {
    let Some(mut s) = scene(false) else { return };
    let r = hero(&s, "RobinHood");
    let v = soldier(&s, 0);
    place_near(&mut s, r, v, 160.0);
    let vp = s.feet_of(v);
    let at = (vp.0 + 60.0, vp.1);
    let purse = s.actions.purse;
    s.order_at(r, Order::ThrowPurse, at).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    run_item(&mut s, &mut t, r, &[r], &mut seen);
    assert_eq!(s.actions.purse, purse - PURSE_COST);
    assert!(s.actions.stolen.contains(&(usize::MAX, -PURSE_COST)));
    let coins = s.actions.items.coins.clone();
    assert_eq!(coins.len(), items::COINS_PER_PURSE);
    for c in &coins {
        let d = ground_dist(c.pos, at);
        assert!((9.0..=42.0).contains(&d), "coin at {d}");
        assert!(!s.sprites[c.sprite].hidden);
        assert_eq!(s.sprites[c.sprite].anim, items::PROP_LYING);
    }
    let money = s.actions.npcs[&v].money;
    assert!(s.npc_take_coin(v, coins[0].sprite));
    assert_eq!(s.actions.npcs[&v].money, money + items::COIN_VALUE);
    assert_eq!(s.actions.items.coins.len(), items::COINS_PER_PURSE - 1);
}

/// Item state (net with its victim, coins) survives the save round trip.
#[test]
fn item_state_round_trips() {
    let Some(mut s) = scene(false) else { return };
    let st = hero(&s, "Stuteley");
    let v = soldier(&s, 0);
    place_near(&mut s, st, v, 150.0);
    let at = s.feet_of(v);
    s.order_at(st, Order::ThrowNet, at).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    run_item(&mut s, &mut t, st, &[st], &mut seen);
    assert!(s.net_of(v).is_some());
    let mut w = crate::save::codec::BinWriter::new();
    s.actions.serialize_state(&mut w);
    let bytes = w.into_bytes();
    let mut a = Actions::default();
    let mut r = crate::save::codec::BinReader::new(&bytes);
    a.restore_state(&mut r).unwrap();
    assert_eq!(r.remaining(), 0);
    assert_eq!(a.npcs[&v].netted, s.actions.npcs[&v].netted);
    assert_eq!(a.items.nets, s.actions.items.nets);
    assert_eq!(a.items.pool, s.actions.items.pool);
}
