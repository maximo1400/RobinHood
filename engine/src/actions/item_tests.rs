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
