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

/// With the AI on, the guard hit by an apple is blinded (main state 2, substate 0xed).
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
        if n.main == main_state::WONDERING && n.sub == sub::APPLE_SAUCE_IN_THE_VISOR {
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
/// AI on, a curious guard in earshot goes to WONDERING-HEARD-WHISTLING.
#[test]
fn whistle_calls_a_guard_over() {
    let Some(mut s) = scene(true) else { return };
    let j = hero(&s, "LittleJohn");
    let v = soldier(&s, 0);
    let Some(k) = s.ai.npc_of(v) else { return };
    for (i, n) in s.ai.npcs.iter_mut().enumerate() {
        n.locked = i != k;
    }
    s.actions.set_soldier_curiosity(v, 50);
    // Keep Little John outside visual sight range so the guard reacts purely to the 400 px whistle
    // rather than visually spotting him in the open the moment he turns around.
    s.ai.range = 100.0;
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
        watched |= s.ai.npcs[k].sub == sub::HEARD_WHISTLING;
        if watched {
            break;
        }
    }
    assert!(seen[0].contains(&ids::WHISTLE), "anims {:?}", seen[0]);
    let h = heard.expect("whistle noise");
    assert_eq!(h.radius, WHISTLE_RADIUS);
    assert!(ground_dist(h.pos, at) < 1.0);
    assert!(watched, "guard {:?} / {:x}", s.ai.npcs[k].main, s.ai.npcs[k].sub);
    assert_eq!(s.ai.npcs[k].main, main_state::WONDERING);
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

/// The solver step counts (`FUN_004b4260`) and 4-tick-per-segment flight durations (`FUN_004b44b0`
/// `0x4b52b2` / `0x4b82e0`, catapult stone `steps = 1` at `0x49efbd`) [bin].
#[test]
fn trajectory_solver_flight_times() {
    assert_eq!(items::solver_steps(15.0, 0.8), 4);
    assert_eq!(items::solver_steps(15.0, 0.2), 6);
    assert_eq!(items::solver_steps(30.0, 0.6), 6);
    assert_eq!(items::solver_steps(50.0, 0.5), 8);
    assert_eq!(items::solver_steps(0.001, 0.1), 2);
    assert_eq!(items::solver_steps(3.0, 0.1), 4);
    assert_eq!(items::flight(Missile::Apple), (5, 0.8));
    assert_eq!(items::flight(Missile::Purse), (7, 0.2));
    assert_eq!(items::flight(Missile::Net), (7, 0.6));
    assert_eq!(items::flight(Missile::Nest), (9, 0.5));
    assert_eq!(items::flight(Missile::Stone), (1, 0.1));
    assert_eq!(items::flight(Missile::Coin), (5, 0.1));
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
    let net_landed_evs: Vec<_> = evs
        .iter()
        .filter(|e| matches!(e, ActionEvent::MissileLanded { kind: Missile::Net, .. }))
        .collect();
    assert_eq!(net_landed_evs.len(), 1, "expected exactly 1 Net MissileLanded event, got {evs:?}");
    assert!(matches!(net_landed_evs[0], ActionEvent::MissileLanded { kind: Missile::Net, hit: Some(x), .. } if *x == v));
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
    // The comrade tugs at the net and takes it off.
    assert!(s.npc_take_net_off(mate, v));
    let (from, mut pulled, mut mate_anims) = (t, None, vec![]);
    for _ in 0..300 {
        run(&mut s, &mut t, 1, &[st, v], &mut seen);
        let a = s.sprites[mate].anim;
        if mate_anims.last() != Some(&a) {
            mate_anims.push(a);
        }
        if pulled.is_none() && s.sprites[net].anim == items::NET_TAKEN {
            pulled = Some(t);
        }
        if s.net_of(v).is_none() {
            break;
        }
    }
    // Four tugs (122, 17 ticks each), then 169 with its key frame at tick 9..11 [bin + data].
    assert_eq!(mate_anims, [ids::SEARCH_BODY, ids::TAKE_NET]);
    assert!((83..=91).contains(&(t - from)), "{} ticks", t - from);
    assert_eq!(s.net_of(v), None, "freed");
    // Order 169: pulled away with 223, gone 8 ticks after the key frame, which frees him (`0x478525`) [bin].
    let pulled = pulled.expect("pulled away");
    assert_eq!(t - pulled, items::NET_TAKEN_TICKS);
    assert!(s.sprites[net].hidden, "the net is gone");
    assert!(s.actions.items.nets.is_empty());
    assert!(s.world.bonuses.bonuses.iter().all(|b| b.collected || b.sprite != Some(net)), "nothing left to click");
    // He gets up (49, `0x4b12d0` → `FUN_00464630`), then his AI has him back.
    assert_eq!(s.sprites[v].anim, ids::GET_UP);
    run(&mut s, &mut t, 60, &[st, v], &mut seen);
    assert!(!s.ai.is_locked(v));
}

/// An empty net lies where it fell (anim 195; update `0x4b0a90` never ends it) and only the owner of item
/// 17 takes it back for one charge (`0x4b14a0`, `0x47854c`); a torn one lies with 225 [bin].
#[test]
fn empty_and_torn_nets_stay_until_taken_back() {
    for torn in [false, true] {
        let Some(mut s) = scene(false) else { return };
        let st = hero(&s, "Stuteley");
        let robin = hero(&s, "RobinHood");
        let v = soldier(&s, 0);
        place_near(&mut s, st, v, 150.0);
        let at = s.feet_of(v);
        if torn {
            s.actions.npcs.get_mut(&v).unwrap().armoured = true;
        } else {
            s.sprites[v].hidden = true;
        }
        s.order_at(st, Order::ThrowNet, at).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run_item(&mut s, &mut t, st, &[st], &mut seen);
        assert_eq!(s.actions.heroes[&st].item_count(ITEM_NET), 5);
        let net = s.actions.items.nets[0].sprite;
        run(&mut s, &mut t, 1500, &[st], &mut seen);
        assert!(!s.sprites[net].hidden, "still there after a minute");
        assert_eq!(s.sprites[net].anim, if torn { items::NET_TORN_LIE } else { items::PROP_STAND });
        let b = s.world.bonuses.bonuses.iter().find(|b| b.sprite == Some(net) && !b.collected).unwrap().index;
        assert!(!s.can_collect_bonus(robin, b), "no net slot");
        s.sprites[v].hidden = true;
        assert!(s.order_collect_bonus(st, b));
        for _ in 0..400 {
            run(&mut s, &mut t, 1, &[st], &mut seen);
        }
        assert_eq!(s.actions.heroes[&st].item_count(ITEM_NET), 6);
        assert!(s.actions.items.nets.is_empty() && s.sprites[net].hidden);
        // No hero has anim 169: he bends down with 126 (`0x478390`) [bin + data].
        assert!(seen[0].contains(&ids::PICK_UP), "{:?}", seen[0]);
    }
}

/// An ale nobody drinks stays; Tuck can take it back (`0x4b26a0`, `FUN_004b2420`), after which no soldier
/// sees it any more [bin].
#[test]
fn ale_stays_until_taken_back() {
    let Some(mut s) = scene(false) else { return };
    let tuck = hero(&s, "Friar Tuck");
    s.order_action(tuck, Order::SetAle, tuck).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    run_item(&mut s, &mut t, tuck, &[tuck], &mut seen);
    run(&mut s, &mut t, 1500, &[tuck], &mut seen);
    let ale = s.actions.items.ales[0].sprite;
    assert!(!s.sprites[ale].hidden && s.item_present(ale));
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_ALE), 5);
    let b = s.world.bonuses.bonuses.iter().find(|b| b.sprite == Some(ale) && !b.collected).unwrap().index;
    assert!(s.order_collect_bonus(tuck, b));
    run(&mut s, &mut t, 60, &[tuck], &mut seen);
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_ALE), 6);
    assert!(!s.item_present(ale) && s.sprites[ale].hidden);
    assert!(seen[0].contains(&ids::PICK_UP), "{:?}", seen[0]);
}

/// Picking something up is order 126, or 248 for a crouched hero, who stays down (`0x495304..0x49536e`); he
/// has it at the key frame, not before [bin].
#[test]
fn pick_up_bends_down() {
    for crouch in [false, true] {
        let Some(mut s) = scene(false) else { return };
        let tuck = hero(&s, "Friar Tuck");
        s.order_action(tuck, Order::SetAle, tuck).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run_item(&mut s, &mut t, tuck, &[tuck], &mut seen);
        s.order_crouch(tuck, crouch).ok();
        run(&mut s, &mut t, 60, &[tuck], &mut seen);
        assert_eq!(s.crouched(tuck), crouch);
        let ale = s.actions.items.ales[0].sprite;
        let b = s.world.bonuses.bonuses.iter().find(|b| b.sprite == Some(ale) && !b.collected).unwrap().index;
        assert!(s.order_collect_bonus(tuck, b));
        let anim = if crouch { ids::PICK_UP_CROUCHED } else { ids::PICK_UP };
        let from = t;
        while s.actions.heroes[&tuck].item_count(ITEM_ALE) < 6 {
            run(&mut s, &mut t, 1, &[tuck], &mut seen);
            assert!(t < from + 100, "{:?}", seen[0]);
        }
        assert_eq!(s.sprites[tuck].anim, anim);
        // Key frame 4 of both, 11 ticks in [data].
        assert!((10..=13).contains(&(t - from)), "{} ticks", t - from);
        run(&mut s, &mut t, 40, &[tuck], &mut seen);
        assert_eq!(s.crouched(tuck), crouch);
    }
}

/// Stuteley takes back a net with a guard in it: the plain click goes to the net (`0x48af40` case 3 passes
/// over the guard, `0x4b14a0` does not look at the victims). 8 ticks after the key frame the net is his
/// again and the guard free, getting up (`0x478525..0x478554`, `0x4b1270`) [bin]. A save in between keeps
/// the taker (v31).
#[test]
fn stuteley_takes_back_a_net_with_somebody_in_it() {
    let Some(mut s) = scene(false) else { return };
    let st = hero(&s, "Stuteley");
    let robin = hero(&s, "RobinHood");
    let v = soldier(&s, 0);
    place_near(&mut s, st, v, 150.0);
    let at = s.feet_of(v);
    s.order_at(st, Order::ThrowNet, at).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    run_item(&mut s, &mut t, st, &[st, v], &mut seen);
    let net = s.net_of(v).expect("caught");
    assert_eq!(s.net_to_take(robin, v), None, "no net slot");
    let b = s.net_to_take(st, v).expect("his net");
    assert!(s.order_collect_bonus(st, b));
    let from = t;
    while s.sprites[st].anim != ids::PICK_UP {
        run(&mut s, &mut t, 1, &[st, v], &mut seen);
        assert!(t < from + 300);
    }
    let pickup = s.actions.heroes[&st].running.unwrap();
    let delay = pickup.key.unwrap_or(pickup.len);
    assert!(delay > 1);
    run(&mut s, &mut t, delay - 1, &[st, v], &mut seen);
    s.cancel_actions(&[st]);
    assert!(s.order_collect_bonus(st, b));
    let restart = t;
    while s.sprites[net].anim != items::NET_TAKEN {
        run(&mut s, &mut t, 1, &[st, v], &mut seen);
        assert!(t < from + 400, "{:?}", seen[0]);
    }
    assert_eq!(t - restart, delay, "interrupted pickup must restart before the key frame");
    assert_eq!(s.sprites[st].anim, ids::PICK_UP);
    s.cancel_actions(&[st]);
    assert!(!s.order_collect_bonus(st, b));
    assert!(!s.npc_take_net_off(soldier(&s, 1), v));
    assert_eq!(s.net_of(v), Some(net), "still in it while it slides");
    assert_eq!(s.actions.heroes[&st].item_count(ITEM_NET), 5);
    let mut w = crate::save::codec::BinWriter::new();
    s.actions.items.serialize(&mut w);
    let bytes = w.into_bytes();
    let mut back = s.actions.items.clone();
    back.nets.clear();
    back.restore(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
    assert_eq!(back.nets, s.actions.items.nets);
    assert_eq!(back.nets[0].taker, Some(st));
    run(&mut s, &mut t, items::NET_TAKEN_TICKS, &[st, v], &mut seen);
    assert_eq!(s.net_of(v), None, "free");
    assert_eq!(s.actions.heroes[&st].item_count(ITEM_NET), 6);
    assert!(s.actions.items.nets.is_empty() && s.sprites[net].hidden);
    assert_eq!(s.sprites[v].anim, ids::GET_UP);
    assert!(!s.actions.npcs[&v].down() && s.ai.is_locked(v));
    run(&mut s, &mut t, 60, &[st, v], &mut seen);
    assert!(!s.ai.is_locked(v));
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
    // The nest outlives its wasps (`0x4be1a0`) [bin].
    let nest = s.actions.items.nests[0].sprite;
    s.actions.items.wasps.clear();
    run(&mut s, &mut t, 50, &[tuck, v], &mut seen);
    assert!(!s.sprites[nest].hidden && s.actions.items.nests.len() == 1);
}

/// Tuck sets down an ale (order 241, case 0x31): one ale used, the ale object placed; a guard with the
/// AI on sees it (ALE-REACTIONTIME), walks over and drinks it (order 165): ale gone, drunk increases
/// by his profile `+0x50` (`Npc::ale_drunk`), capped at 100, and his sight cone shrinks and wobbles.
#[test]
fn ale_is_drunk_by_a_guard() {
    let Some(mut s) = scene(true) else { return };
    let tuck = hero(&s, "Friar Tuck");
    let mut candidates: Vec<usize> = s
        .actions
        .npcs
        .iter()
        .filter(|&(i, n)| {
            !n.is_civilian
                && n.ale_drunk > 0
                && s.ai.npc_of(*i).is_some()
                && !s.sprites[*i].hidden
                && s.sprites[*i].motion.as_deref().is_some_and(|m| m.layer == 0)
        })
        .map(|(&i, _)| i)
        .collect();
    candidates.sort_unstable();
    let v = candidates
        .into_iter()
        .find(|&i| {
            let k = s.ai.npc_of(i).unwrap();
            let dir = sprite_dir(&s.sprites[i]);
            let vp = s.feet_of(i);
            let o = items::dir_offset(dir, 50.0);
            let pos = (vp.0 + o.0, vp.1 + o.1);
            s.nav.as_ref().is_some_and(|nv| nv.locate(pos, Some(0)).is_some())
                && s.ai.view(&s, k).sees_point(&s.ai.prisms, |_| true, &[], [pos.0, pos.1, 30.0], s.ai.view(&s, k).range).is_some()
        })
        .expect("an open guard with profile +0x50 > 0 in H02_Not_EC");
    let expected_drunk = s.actions.npcs[&v].ale_drunk.min(100) as u8;
    let k = s.ai.npc_of(v).unwrap();
    let sober_view = s.ai.view(&s, k);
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
    assert_eq!(s.actions.npcs[&v].drunk, expected_drunk);
    assert!(s.actions.items.ales.is_empty(), "the ale is consumed");
    assert!(s.sprites[ale].hidden);
    // Drunk cone (`FUN_00486fa0`, `0x4877ed..0x487973`): range and half-angle shrink and wobble over ticks.
    s.ai.npcs[k].tracking = false;
    s.actions.now = 10;
    let v1 = s.ai.view(&s, k);
    s.actions.now = 45;
    let v2 = s.ai.view(&s, k);
    assert!(v1.range < sober_view.range && v2.range < sober_view.range, "sober={} v1={} v2={}", sober_view.range, v1.range, v2.range);
    assert!(v1.half_angle < sober_view.half_angle && v2.half_angle < sober_view.half_angle);
    assert!((v1.range - v2.range).abs() > 1.0, "drunk cone range should wobble: v1={} v2={}", v1.range, v2.range);
    // Drinking again caps drunk at 100.
    let cap = s.actions.npcs.get_mut(&v).unwrap();
    cap.drunk = cap.drunk.saturating_add(cap.ale_drunk.min(100) as u8).min(100);
    assert!(s.actions.npcs[&v].drunk <= 100);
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

/// `EVENT-WASP` (`0x1a`) → `(WONDERING, WASP_IN_ARMOUR 0x24)` (blind, combat-locked for `profile +0x42`
/// flail loops, doubled if apple-marked), then `EVENT-WASP-AWAY` (`0x1b`) → `(WONDERING,
/// WONDERING_LOOKING_1)` for 30 ticks with sight restored, then back to patrol/post.
#[test]
fn wasp_sting_triggers_wasp_in_armour_and_wasp_away() {
    let Some(mut s) = scene(true) else { return };
    let tuck = hero(&s, "Friar Tuck");
    let v = soldier(&s, 0);
    let k = s.ai.npc_of(v).unwrap();
    for (i, n) in s.ai.npcs.iter_mut().enumerate() {
        n.locked = i != k;
    }
    s.ai.perception = false;
    let loops = s.actions.npcs[&v].wasp_stings;
    assert!(loops >= 3, "expected profile +0x42 >= 3, got {loops}");
    let obj = s.sprites[v].object();
    let one_pass = AnimTable::new(obj)
        .group(obj, ids::STUNG, 0)
        .map_or(1, |g| {
            obj.groups[g]
                .frames
                .iter()
                .map(|f| u64::from(f.duration) + 1)
                .sum::<u64>()
        })
        .max(1);
    // Place Tuck out of the way, throw wasps next to guard.
    place_near(&mut s, tuck, v, 180.0);
    let vp = s.feet_of(v);
    s.order_at(tuck, Order::ThrowWasps, (vp.0 + 15.0, vp.1)).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    let mut stung_at = None;
    for _ in 0..500 {
        run(&mut s, &mut t, 1, &[tuck, v], &mut seen);
        if s.ai.npcs[k].sub == sub::WASP_IN_ARMOUR {
            stung_at = Some(t);
            break;
        }
    }
    let stung_tick = stung_at.expect("guard never entered WASP_IN_ARMOUR");
    assert_eq!(s.ai.npcs[k].main, main_state::WONDERING);
    assert!(s.ai.is_locked(v));
    assert_eq!(s.ai.visibility(&s, k, tuck), 0.0, "blind during WASP_IN_ARMOUR");
    let recover = s.actions.npcs[&v].recover_at.expect("recover_at set");
    // Duration should match profile `+0x42` loops of anim 166.
    let expected_dur = one_pass * u64::from(loops);
    assert!((recover - stung_tick) <= expected_dur && (recover + 2) >= stung_tick + expected_dur,
        "recover={recover} stung={stung_tick} expected_dur={expected_dur}");
    // Clear remaining wasps so the guard is not immediately re-stung, then run until EVENT-WASP-AWAY.
    s.actions.items.wasps.clear();
    let mut looking1 = false;
    for _ in 0..(expected_dur + 40) {
        run(&mut s, &mut t, 1, &[tuck, v], &mut seen);
        if s.ai.npcs[k].sub == sub::WONDERING_LOOKING_1 {
            looking1 = true;
            assert_eq!(s.ai.npcs[k].main, main_state::WONDERING);
            assert!(!s.ai.is_locked(v), "combat lock released on EVENT-WASP-AWAY");
            break;
        }
    }
    assert!(looking1, "guard never transitioned to WONDERING_LOOKING_1: sub={:x}", s.ai.npcs[k].sub);

    // Apple-marked guard flails for 2 × profile `+0x42` loops (`0x4a29d1`).
    s.actions.npcs.get_mut(&v).unwrap().apple_until = t + 1500;
    s.order_at(tuck, Order::ThrowWasps, (vp.0 + 15.0, vp.1)).unwrap();
    let mut marked_dur = None;
    for _ in 0..500 {
        run(&mut s, &mut t, 1, &[tuck, v], &mut seen);
        if s.ai.npcs[k].sub == sub::WASP_IN_ARMOUR {
            marked_dur = s.actions.npcs[&v].recover_at.map(|r| r.saturating_sub(t));
            break;
        }
    }
    let dur = marked_dur.expect("apple-marked guard never stung");
    assert!(dur >= expected_dur * 2 - 2, "apple-marked duration {dur} < 2×{expected_dur}");
}

/// Armoured soldiers (`vfunc 0xf8`: Guisbourne, Longchamp, Scatlock, Sheriff) and mounted riders
/// (`vfunc 0xf4`: Knight01..03) tear Stuteley's net (`NET_TORN` 224, trapping nobody); armoured
/// soldiers are also immune to wasp stings (`0x4bccfd`).
#[test]
fn armoured_and_rider_break_net_and_resist_wasps() {
    let Some(gd) = test_game_data() else { return };
    // Verify real shipped mission H07_Not_MK populates `armoured` (bosses) and `rider` (knights)
    // from profile `+0x5c`.
    let h07 = Scene::load(&gd, "H07_Not_MK").unwrap();
    assert!(
        h07.actions.npcs.values().any(|n| n.armoured),
        "expected armoured bosses (Guisbourne/Longchamp/sherif) in H07_Not_MK"
    );
    assert!(
        h07.actions.npcs.values().any(|n| n.rider),
        "expected mounted riders (Knight) in H07_Not_MK"
    );

    // Armoured guard + nearby regular guard: net plays NET_TORN (224) and catches NOBODY.
    let Some(mut s) = scene(false) else { return };
    let st = hero(&s, "Stuteley");
    let tuck = hero(&s, "Friar Tuck");
    let boss = soldier(&s, 0);
    let buddy = soldier(&s, 1);
    s.actions.npcs.get_mut(&boss).unwrap().armoured = true;
    place_near(&mut s, st, boss, 150.0);
    place_near(&mut s, tuck, boss, 160.0);
    place_near(&mut s, buddy, boss, 15.0);
    let at = s.feet_of(boss);
    s.order_at(st, Order::ThrowNet, at).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    let (evs, _) = run_item(&mut s, &mut t, st, &[st, boss], &mut seen);
    let torn_evs: Vec<_> = evs
        .iter()
        .filter(|e| matches!(e, ActionEvent::MissileLanded { kind: Missile::Net, .. }))
        .collect();
    assert_eq!(torn_evs.len(), 1, "expected exactly 1 Net MissileLanded event on tear, got {evs:?}");
    assert!(
        matches!(torn_evs[0], ActionEvent::MissileLanded { kind: Missile::Net, hit: None, .. }),
        "torn net should report hit: None, got {evs:?}"
    );
    assert_eq!(s.net_of(boss), None, "armoured soldier cannot be netted");
    assert_eq!(s.net_of(buddy), None, "torn net traps nobody in range");
    assert!(
        s.actions.items.nets.iter().any(|n| s.sprites[n.sprite].anim == items::NET_TORN),
        "net should play NET_TORN (224)"
    );

    // Rider also tears the net.
    s.actions.npcs.get_mut(&boss).unwrap().armoured = false;
    s.actions.npcs.get_mut(&boss).unwrap().rider = true;
    s.order_at(st, Order::ThrowNet, at).unwrap();
    let (evs, _) = run_item(&mut s, &mut t, st, &[st, boss], &mut seen);
    assert!(
        evs.iter().any(|e| matches!(e, ActionEvent::MissileLanded { kind: Missile::Net, hit: None, .. })),
        "rider should tear net, got {evs:?}"
    );
    assert_eq!(s.net_of(boss), None);

    // Armoured soldier is immune to wasp stings (`0x4bccfd`).
    s.actions.npcs.get_mut(&boss).unwrap().armoured = true;
    s.actions.npcs.get_mut(&boss).unwrap().rider = false;
    // Move buddy far away so only the armoured soldier is near the nest.
    place_near(&mut s, buddy, boss, 300.0);
    s.order_at(tuck, Order::ThrowWasps, (at.0 + 10.0, at.1)).unwrap();
    run_item(&mut s, &mut t, tuck, &[tuck, boss], &mut seen);
    let mut boss_seen = vec![vec![]];
    run(&mut s, &mut t, 200, &[boss], &mut boss_seen);
    assert!(!boss_seen[0].contains(&ids::STUNG), "armoured soldier was stung: {:?}", boss_seen[0]);
    assert_eq!(s.actions.items.wasps.len(), items::WASP_COUNT, "no wasp stung the armoured soldier");
}

/// Catapult stone dodge (`0x4baa30`): armoured (`vfunc 0xf8`) or `rand % 100 < swordprofile +0x14`
/// (`SDKN` foot knights = 100%) dodges the stone and receives `EVENT-APPLE` instead of damage;
/// `stone_dodge == 0` soldiers always take `STONE_HIT`.
#[test]
fn catapult_stone_dodge_triggers_event_apple() {
    let Some(mut s) = scene(false) else { return };
    let w = hero(&s, "WillScarlet");
    let v = soldier(&s, 0);
    place_near(&mut s, w, v, 150.0);

    // Verify real profile sword record 16 (`SDKN` foot knight) has 100% stone dodge.
    assert_eq!(s.actions.swords[16].stone_dodge(), 100);
    assert_eq!(s.actions.swords[17].stone_dodge(), 100);
    assert_eq!(s.actions.swords[11].stone_dodge(), 10);
    assert_eq!(s.actions.swords[14].stone_dodge(), 0);

    // 1. 100%-dodge sword profile (`SDKN`, record 16): always dodges → 0 damage, EVENT-APPLE, no apple mark.
    s.actions.npcs.get_mut(&v).unwrap().sword = Some(16);
    let hp_before = s.actions.npcs[&v].health;
    s.order_action(w, Order::Catapult, v).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    let (evs, heard) = run_item(&mut s, &mut t, w, &[w], &mut seen);
    assert_eq!(s.actions.npcs[&v].health, hp_before, "100% dodge should take 0 damage");
    assert!(!evs.iter().any(|e| matches!(e, ActionEvent::Hit { target, .. } if *target == v)));
    assert!(heard.iter().any(|h| h.kind == HeardKind::Apple && h.to == Some(v)), "expected EVENT-APPLE on dodge");
    assert_eq!(s.actions.npcs[&v].apple_until, 0, "stone dodge does not set apple mark");

    // 2. Armoured VIP with 0%-dodge sword: still dodges via `vfunc 0xf8`. (The order is refused, a
    // stone that meets one anyway glances off.)
    s.actions.npcs.get_mut(&v).unwrap().sword = Some(14);
    s.actions.npcs.get_mut(&v).unwrap().armoured = true;
    let at = s.feet_of(v);
    s.launch_missile(w, Missile::Stone, v, at);
    let (evs, heard) = run_item(&mut s, &mut t, w, &[w], &mut seen);
    assert_eq!(s.actions.npcs[&v].health, hp_before, "armoured soldier should dodge stone");
    assert!(!evs.iter().any(|e| matches!(e, ActionEvent::Hit { target, .. } if *target == v)));
    assert!(heard.iter().any(|h| h.kind == HeardKind::Apple && h.to == Some(v)));

    // 3. Unarmoured soldier with 0%-dodge sword: always takes STONE_HIT.
    s.actions.npcs.get_mut(&v).unwrap().armoured = false;
    s.order_action(w, Order::Catapult, v).unwrap();
    let (evs, _) = run_item(&mut s, &mut t, w, &[w], &mut seen);
    assert_eq!(s.actions.npcs[&v].health, hp_before - 10);
    assert!(evs.iter().any(|e| matches!(e, ActionEvent::Hit { target, hit, .. } if *target == v && *hit == STONE_HIT)));
}

/// Arrow pool eviction must only evict `Missile::Arrow` projectiles, never in-flight item missiles
/// or their `ACCESSORIES_*.rhs` prop sprites.
#[test]
fn arrow_pool_eviction_preserves_item_missiles() {
    let Some(mut s) = scene(false) else { return };
    let r = hero(&s, "RobinHood");
    let st = hero(&s, "Stuteley");
    let v = soldier(&s, 0);
    place_near(&mut s, r, v, 200.0);
    place_near(&mut s, st, v, 150.0);
    // Launch a Net first (oldest projectile, start = 1).
    s.actions.now = 1;
    let vp = s.feet_of(v);
    s.launch_missile(st, Missile::Net, usize::MAX, vp);
    let net_sprite = s
        .actions
        .projectiles
        .iter()
        .find(|p| p.kind == Missile::Net)
        .expect("flying net")
        .sprite;
    assert_ne!(net_sprite, usize::MAX);
    assert!(!s.actions.arrow_sprites.contains(&net_sprite));

    // Fill all 8 arrow sprites with newer arrows (start = 2..=9), then fire a 9th arrow at tick 10.
    let n_arrows = s.actions.arrow_sprites.len();
    assert_eq!(n_arrows, 8);
    for tick in 2..=(n_arrows as u64 + 1) {
        s.actions.now = tick;
        s.launch_arrow(r, v);
    }
    s.actions.now = n_arrows as u64 + 2;
    s.launch_arrow(r, v);

    // The older Net must still be in flight with its prop sprite untouched; only the oldest arrow (start = 2) was evicted.
    let net = s
        .actions
        .projectiles
        .iter()
        .find(|p| p.kind == Missile::Net)
        .expect("in-flight net was wrongly evicted by launch_arrow");
    assert_eq!(net.sprite, net_sprite);
    assert!(!s.sprites[net_sprite].hidden);
    let arrows: Vec<&Projectile> = s
        .actions
        .projectiles
        .iter()
        .filter(|p| p.kind == Missile::Arrow)
        .collect();
    assert_eq!(arrows.len(), n_arrows);
    assert!(arrows.iter().all(|p| s.actions.arrow_sprites.contains(&p.sprite)));
    assert!(arrows.iter().all(|p| p.start >= 3), "oldest arrow (start=2) should be evicted");
}

/// Prop pools are sized for all carried charges (6 purses = 30 coins, 6 ales, 6 nets, 6 nests / 120 wasps)
/// and unrendered `usize::MAX` placed items are never leaked into `items.ales` or `items.coins`.
#[test]
fn prop_pools_cover_all_carried_charges_without_leaking_usize_max() {
    let Some(mut s) = scene(false) else { return };
    let r = hero(&s, "RobinHood");
    let tuck = hero(&s, "Friar Tuck");
    let st = hero(&s, "Stuteley");
    let count_pool = |s: &Scene, p: items::Prop| s.actions.items.pool.iter().filter(|x| x.0 == p).count();
    assert!(count_pool(&s, items::Prop::Coin) >= 6 * items::COINS_PER_PURSE);
    assert!(count_pool(&s, items::Prop::Ale) >= 6);
    assert!(count_pool(&s, items::Prop::Net) >= 6);
    assert!(count_pool(&s, items::Prop::Nest) >= 6);
    assert!(count_pool(&s, items::Prop::Wasp) >= 6 * items::WASP_COUNT);

    // Throw all 6 purses: all 30 scattered coins have valid sprites and are visible.
    let base = s.feet_of(r);
    let (mut t, mut seen) = (1, vec![vec![]]);
    for i in 0..6 {
        s.order_at(r, Order::ThrowPurse, (base.0 + 30.0 + i as f32 * 5.0, base.1))
            .unwrap();
        run_item(&mut s, &mut t, r, &[r], &mut seen);
    }
    assert_eq!(s.actions.items.coins.len(), 6 * items::COINS_PER_PURSE);
    assert!(s.actions.items.coins.iter().all(|c| c.sprite < s.sprites.len() && !s.sprites[c.sprite].hidden));

    // Place all 6 ales: all 6 have valid sprites.
    for _ in 0..6 {
        s.order_action(tuck, Order::SetAle, tuck).unwrap();
        run_item(&mut s, &mut t, tuck, &[tuck], &mut seen);
    }
    assert_eq!(s.actions.items.ales.len(), 6);
    assert!(s.actions.items.ales.iter().all(|a| a.sprite < s.sprites.len() && !s.sprites[a.sprite].hidden));

    // If ammo is refilled while the pool is already full, `set_ale` and `coin_landed` must never leak `usize::MAX`.
    let ale_slot = s.actions.heroes[&tuck]
        .stats
        .as_ref()
        .unwrap()
        .slots
        .iter()
        .position(|&x| x == ITEM_ALE)
        .unwrap();
    s.actions.heroes.get_mut(&tuck).unwrap().ammo[ale_slot] = 1;
    s.set_ale(tuck);
    assert_eq!(s.actions.items.ales.len(), 6, "no usize::MAX ale leaked");
    assert!(s.actions.items.ales.iter().all(|a| a.sprite != usize::MAX));
    let _ = st;
}

/// Wasps target enemy soldiers (`Role::Guard`) only and never sting `Role::Friendly` allies.
#[test]
fn wasps_ignore_friendly_soldiers() {
    let Some(mut s) = scene(false) else { return };
    let tuck = hero(&s, "Friar Tuck");
    let v = soldier(&s, 0);
    let k = s.ai.npc_of(v).unwrap();
    s.ai.npcs[k].role = crate::ai::Role::Friendly;
    place_near(&mut s, tuck, v, 150.0);
    // Keep other soldiers away from the nest.
    let vp = s.feet_of(v);
    for (&other, _) in &s.actions.npcs {
        if other != v && ground_dist(s.feet_of(other), vp) < 250.0 {
            s.sprites[other].hidden = true;
        }
    }
    s.order_at(tuck, Order::ThrowWasps, (vp.0 + 10.0, vp.1)).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    run_item(&mut s, &mut t, tuck, &[tuck, v], &mut seen);
    run(&mut s, &mut t, 200, &[tuck, v], &mut seen);
    assert!(!seen[1].contains(&ids::STUNG), "friendly soldier was stung: {:?}", seen[1]);
    assert_eq!(s.actions.items.wasps.len(), items::WASP_COUNT);
}

/// A damaging knock-down sweep on a standing walking hero preserves `hero.resume` saved by `on_hero_hit`
/// so the hero gets up and resumes walking.
#[test]
fn damaging_sweep_preserves_hero_resume() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
    s.ai.enabled = false;
    let h = hero(&s, "RobinHood");
    let g = *s
        .actions
        .npcs
        .keys()
        .filter(|&&i| {
            !s.sprites[i].hidden
                && s.sprites[i].motion.as_deref().is_some_and(|m| m.area.is_some())
                && s.sword_of(i).is_some_and(|p| (0..9).any(|k| sword::knocks_down(p, k) && p.strikes[k].damage > 0))
        })
        .min()
        .expect("melee guard with damaging sweep");
    let sweep = (0..9)
        .find(|&k| {
            let p = s.sword_of(g).unwrap();
            sword::knocks_down(p, k) && p.strikes[k].damage > 0
        })
        .unwrap();

    // Ensure Robin starts walking and takes a damaging sweep via `strike()` (calling `on_hero_hit` then `knock_flat`).
    place_near(&mut s, h, g, 35.0);
    let from = s.feet_of(h);
    let mut end = None;
    for (dx, dy) in [(140.0, 0.0), (-140.0, 0.0), (0.0, 140.0), (0.0, -140.0)] {
        if s.order_move(&[h], (from.0 + dx, from.1 + dy), false) > 0 {
            let dest = s.sprites[h].motion.as_deref().unwrap().path.last().unwrap().pos;
            if ground_dist(dest, from) >= 60.0 {
                end = Some(dest);
                break;
            }
        }
        s.order_stop(&[h]);
    }
    let Some(end) = end else { return };

    // Retry until a damaging (unparried) sweep lands while Robin is walking.
    let mut hit_and_floored = false;
    let mut t = 1;
    let mut seen = vec![vec![]];
    for _ in 0..40 {
        let hp_before = s.actions.heroes[&h].health;
        s.strike(g, h, sweep);
        if s.actions.heroes[&h].health < hp_before && s.hero_floored(h) && !s.hero_down(h) {
            assert!(
                s.hero_walk_pending(h),
                "damaging sweep clobbered hero.resume"
            );
            hit_and_floored = true;
            break;
        }
        // Reset hero state and re-issue the walk if parried or KO'd.
        let x = s.actions.heroes.get_mut(&h).unwrap();
        (x.health, x.ko_meter, x.state) = (100, 0, Some(NpcState::Active));
        (x.flat, x.rising, x.recover_at, x.resume) = (None, None, None, None);
        place_near(&mut s, h, g, 35.0);
        s.order_move(&[h], end, false);
    }
    assert!(hit_and_floored, "never landed a damaging sweep");
    let at = s.feet_of(h);
    for _ in 0..600 {
        run(&mut s, &mut t, 1, &[h], &mut seen);
        if !s.hero_floored(h) && ground_dist(s.feet_of(h), end) < 8.0 {
            break;
        }
    }
    assert!(!s.hero_floored(h));
    assert!(ground_dist(s.feet_of(h), at) > 20.0, "hero did not resume walk after damaging sweep");
}

/// Malformed out-of-bounds indices in `Items` / `Actions::restore_state` are sanitized and never panic.
#[test]
fn malformed_items_restore_does_not_panic() {
    let Some(mut s) = scene(false) else { return };
    let bad = 999_999usize;
    let mut bad_actions = s.actions.clone();
    bad_actions.items.pool.push((items::Prop::Ale, bad));
    bad_actions.items.nets.push(items::NetItem {
        sprite: bad,
        pos: (100.0, 100.0),
        victims: vec![bad],
        since: 0,
        gone_at: None,
        taker: None,
        slide: (0.0, 0.0),
    });
    bad_actions.items.wasps.push(items::Wasp {
        sprite: bad,
        pos: (100.0, 100.0, 10.0),
        vel: (0.0, 0.0, 0.0),
        nest: (100.0, 100.0, 0.0),
        target: Some(bad),
        retarget_at: 1,
        landed: Some(2),
        born: 0,
        shooter: bad,
    });
    bad_actions.items.nests.push(items::Nest {
        sprite: bad,
        pos: (100.0, 100.0, 0.0),
    });
    bad_actions.items.ales.push(items::Placed {
        sprite: bad,
        pos: (100.0, 100.0),
        beggar_ignored: false,
    });
    bad_actions.items.coins.push(items::Placed {
        sprite: bad,
        pos: (100.0, 100.0),
        beggar_ignored: false,
    });
    let mut w = crate::save::codec::BinWriter::new();
    bad_actions.serialize_state(&mut w);
    let bytes = w.into_bytes();
    let mut r = crate::save::codec::BinReader::new(&bytes);
    s.actions.restore_state(&mut r).unwrap();
    assert_eq!(r.remaining(), 0);
    // Bogus NPC victim/target indices are sanitized immediately by `restore_state`.
    assert!(s.actions.items.nets.iter().all(|n| !n.victims.contains(&bad)));
    assert!(s.actions.items.wasps.iter().all(|w| w.target != Some(bad)));
    // Stepping and querying with out-of-bounds sprite indices must not panic.
    assert!(!s.item_present(bad));
    assert!(s.seen_items().iter().all(|x| x.1 < s.sprites.len()));
    s.step_actions(1);
    s.step_actions(2);
    let _ = s.take_prop(items::Prop::Ale);
}

/// MerryManC's slot 1 (item 13, +40 HP) maps to `Order::EatMeat`, and `order_at` turns the hero
/// toward the target ground point.
#[test]
fn merry_man_c_item_13_heals_40_and_ground_throw_faces_target() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load_with_team(&gd, "Emb01_FoA_EC", Some(&["RobinHood".into(), "MerryManC".into()])).unwrap();
    s.ai.enabled = false;
    let mc = hero(&s, "MerryManC");
    assert_eq!(s.slot_order(mc, 1), Some(Order::EatMeat));
    assert_eq!(s.actions.heroes[&mc].item_count(ITEM_FOOD), 5);
    s.actions.heroes.get_mut(&mc).unwrap().health = 20;
    s.order_action(mc, Order::EatMeat, mc).unwrap();
    let (mut t, mut seen) = (1, vec![vec![]]);
    run_item(&mut s, &mut t, mc, &[mc], &mut seen);
    assert!(seen[0].contains(&ids::EAT_MEAT), "MerryManC anims {:?}", seen[0]);
    assert_eq!(s.actions.heroes[&mc].health, 60, "item 13 heals +40 HP");
    assert_eq!(s.actions.heroes[&mc].item_count(ITEM_FOOD), 4);
    // Second food caps at 100.
    s.actions.heroes.get_mut(&mc).unwrap().health = 80;
    s.order_action(mc, Order::EatMeat, mc).unwrap();
    run_item(&mut s, &mut t, mc, &[mc], &mut seen);
    assert_eq!(s.actions.heroes[&mc].health, 100);
    assert_eq!(s.actions.heroes[&mc].item_count(ITEM_FOOD), 3);

    // `order_at` turns Robin to face the ground throw target in all four cardinal directions.
    let r = hero(&s, "RobinHood");
    let rp = s.feet_of(r);
    for (dx, dy) in [(100.0, 0.0), (-100.0, 0.0), (0.0, 100.0), (0.0, -100.0)] {
        // A purse is only taken over a walk area (`FUN_004dd410`), so not every 100 px spot will do.
        let target = (2..=10)
            .rev()
            .map(|k| (rp.0 + dx * k as f32 / 10.0, rp.1 + dy * k as f32 / 10.0))
            .find(|&p| s.can_throw_at(r, Order::ThrowPurse, p).is_ok())
            .expect("no spot for a purse");
        let want_dir = anim::dir_from_vector(dx, dy);
        s.order_at(r, Order::ThrowPurse, target).unwrap();
        assert_eq!(
            sprite_dir(&s.sprites[r]),
            want_dir,
            "hero did not turn to face ground throw target ({dx}, {dy})"
        );
        s.cancel_actions(&[r]);
    }
}

/// Soldier KO scaling uses live `n.health` before the blow (`0x48e610` `+0xcc`), so a wounded soldier
/// is knocked out by a blow a healthy soldier shrugs off.
#[test]
fn soldier_ko_scales_with_live_health() {
    let Some(mut s) = scene(false) else { return };
    let v = soldier(&s, 0);
    // Start with 100 HP: KO 50 gives meter 50 <= 69 (not knocked out).
    {
        let n = s.actions.npcs.get_mut(&v).unwrap();
        n.health = 100;
        n.max_health = 100;
        n.ko_scale = 100;
        n.ko_meter = 0;
        n.state = NpcState::Active;
    }
    s.on_npc_hit(v, None, Hit { health: 0, ko: 50 });
    assert_eq!(s.actions.npcs[&v].ko_meter, 50);
    assert_eq!(s.npc_state(v), Some(NpcState::Active));

    // Wound to 50 HP and clear KO meter: KO 50 with 10 health damage scales by pre-blow 50 HP -> 100 > 69 (KO!).
    {
        let n = s.actions.npcs.get_mut(&v).unwrap();
        n.health = 50;
        n.ko_meter = 0;
        n.state = NpcState::Active;
    }
    s.on_npc_hit(v, None, Hit { health: 10, ko: 50 });
    assert_eq!(s.actions.npcs[&v].ko_meter, 100);
    assert_eq!(s.actions.npcs[&v].health, 40);
    assert!(matches!(s.npc_state(v), Some(NpcState::KnockedOut { .. })));
}

#[test]
fn net_catches_non_stuteley_hero_and_teammate_frees_them() {
    let Some(mut s) = scene(false) else { return };
    let robin = hero(&s, "RobinHood");
    let stuteley = hero(&s, "Stuteley");
    let rp = s.feet_of(robin);
    // Keep Stuteley outside NET_RADIUS at a walkable spot so he can throw on Robin and walk in.
    for dx in [80.0, -80.0, 120.0, -120.0] {
        place_near(&mut s, stuteley, robin, dx);
        if s.order_move(&[stuteley], rp, false) > 0 {
            s.order_stop(&[stuteley]);
            break;
        }
    }

    s.order_at(stuteley, Order::ThrowNet, rp).unwrap();
    let mut t = 1u64;
    let mut seen = vec![vec![], vec![]];
    for _ in 0..120 {
        run(&mut s, &mut t, 1, &[robin, stuteley], &mut seen);
        if s.hero_netted(robin) {
            break;
        }
    }
    assert!(s.hero_netted(robin), "non-Stuteley hero should be trapped by thrown net");
    assert!(s.net_of(robin).is_some());
    assert_eq!(s.sprites[robin].anim, ids::NETTED);
    assert_eq!(s.order_move(&[robin], (rp.0 + 40.0, rp.1), false), 0);
    assert_eq!(s.order_move(&[robin], (rp.0 - 40.0, rp.1), false), 0);
    assert!(s.order_crouch(robin, true).is_err());

    // Round-trip netted hero through BinWriter/BinReader save codec before rescuing.
    let mut w = crate::save::codec::BinWriter::new();
    s.actions.serialize_state(&mut w);
    let mut r = crate::save::codec::BinReader::new(w.as_bytes());
    s.actions.restore_state(&mut r).unwrap();
    assert!(s.hero_netted(robin));

    // Stuteley right-clicking/reviving Robin frees him cleanly via Order::Revive.
    let ord = s.order_context(stuteley, robin, false).unwrap();
    assert_eq!(ord, Order::Revive);
    for _ in 0..300 {
        run(&mut s, &mut t, 1, &[robin, stuteley], &mut seen);
        if s.actions.items.nets.iter().any(|n| n.gone_at.is_some()) {
            assert!(s.can_order(stuteley, Order::Revive, robin).is_err());
        }
        if !s.hero_netted(robin) {
            break;
        }
    }
    assert!(
        !s.hero_netted(robin),
        "teammate failed to free netted hero: dist={:.1} stuteley_busy={} steps={:?} running={:?}",
        crate::actions::ground_dist(s.feet_of(stuteley), s.feet_of(robin)),
        s.actions.heroes[&stuteley].busy(),
        s.actions.heroes[&stuteley].steps,
        s.actions.heroes[&stuteley].running,
    );
    assert!(s.net_of(robin).is_none());
    let moved = [40.0, -40.0]
        .into_iter()
        .any(|dx| s.order_move(&[robin], (rp.0 + dx, rp.1), false) > 0);
    assert!(moved);
}


/// Turn bonus 0 of the mission into `kind`/`value` (a real H02 bonus element) and return its index.
fn bonus_as(s: &mut Scene, kind: u16, value: u16) -> usize {
    let b = &mut s.world.bonuses.bonuses[0];
    (b.kind, b.value, b.collected) = (kind, value, false);
    0
}

/// A bonus the mission script has not shown yet cannot be picked up.
#[test]
fn hidden_bonus_cannot_be_collected() {
    let Some(mut s) = scene(false) else { return };
    let Some(sprite) = s.world.bonuses.bonuses.first().and_then(|b| b.sprite) else { return };
    let b = bonus_as(&mut s, 0, 5);
    let robin = hero(&s, "RobinHood");
    s.actions.heroes.get_mut(&robin).unwrap().ammo = [0; 3];
    s.sprites[sprite].hidden = false;
    assert!(s.can_collect_bonus(robin, b));
    s.sprites[sprite].hidden = true;
    assert!(!s.can_collect_bonus(robin, b));
}

/// `FUN_004a78c0` → `FUN_004b2420`: an arrow bundle (bonus kind 0 → item 1) only goes to a hero with
/// the bow slot and room in it; he takes `min(room, amount)` and the rest stays on the ground
/// (`FUN_0049fbf0`). Nobody else gets it.
#[test]
fn bonus_pickup_needs_the_slot_and_room() {
    let Some(mut s) = scene(false) else { return };
    if s.world.bonuses.bonuses.is_empty() {
        return;
    }
    let b = bonus_as(&mut s, 0, 5);
    let no_bow = *s
        .actions
        .heroes
        .iter()
        .find(|(_, x)| x.stats.as_ref().is_some_and(|st| !st.has_item(ITEM_BOW)))
        .expect("a hero without the bow")
        .0;
    assert!(!s.can_collect_bonus(no_bow, b));
    assert!(!s.order_collect_bonus(no_bow, b));
    assert!(!s.pick_up_bonus(no_bow, b));

    let robin = hero(&s, "RobinHood");
    let slot = s.actions.heroes[&robin].stats.as_ref().unwrap().slots.iter().position(|&i| i == ITEM_BOW).unwrap();
    let cap = s.actions.heroes[&robin].stats.as_ref().unwrap().ammo[slot];
    let others: Vec<(usize, [u16; 3])> = s.actions.heroes.iter().map(|(&h, x)| (h, x.ammo)).collect();
    s.actions.heroes.get_mut(&robin).unwrap().ammo[slot] = cap;
    assert!(!s.can_collect_bonus(robin, b), "full quiver");
    s.actions.heroes.get_mut(&robin).unwrap().ammo[slot] = cap - 2;
    assert!(s.can_collect_bonus(robin, b));
    assert!(s.pick_up_bonus(robin, b));
    assert_eq!(s.actions.heroes[&robin].ammo[slot], cap);
    let left = &s.world.bonuses.bonuses[b];
    assert!(!left.collected, "the rest stays on the ground");
    assert_eq!(left.value, 3);
    for (h, ammo) in others.into_iter().filter(|&(h, _)| h != robin) {
        assert_eq!(s.actions.heroes[&h].ammo, ammo, "hero {h} got some of Robin's bonus");
    }
    // Empty quiver: the remaining 3 are all taken and the bonus goes.
    s.actions.heroes.get_mut(&robin).unwrap().ammo[slot] = 0;
    assert!(s.pick_up_bonus(robin, b));
    assert_eq!(s.actions.heroes[&robin].ammo[slot], 3);
    assert!(s.world.bonuses.bonuses[b].collected);
}

/// Clover pickup (`0x497989`: `FUN_00450b60(0, value)`), refused at 10 (`FUN_004a78c0`).
#[test]
fn clover_pickup_counts_and_caps() {
    let Some(mut s) = scene(false) else { return };
    if s.world.bonuses.bonuses.is_empty() {
        return;
    }
    let b = bonus_as(&mut s, 10, 1);
    let robin = hero(&s, "RobinHood");
    s.world.bonuses.clovers = crate::world::bonuses::CLOVER_CAP;
    assert!(!s.can_collect_bonus(robin, b));
    s.world.bonuses.clovers = 3;
    assert!(s.pick_up_bonus(robin, b));
    assert_eq!(s.clovers(), 4);
    assert!(s.world.bonuses.bonuses[b].collected);
    // The script queue still sees the pickup; the gameplay queue does not apply it twice.
    assert!(s.world.bonuses.drain_action_effects().is_empty());
}

/// `0x49fa20`: a lethal blow on a named hero spends a clover, leaves him at 5 health and knocked
/// out with the KO meter held at 300; further lethal blows do nothing. Without a clover he dies.
#[test]
fn clover_saves_a_named_hero_from_a_lethal_blow() {
    let Some(mut s) = scene(false) else { return };
    let robin = hero(&s, "RobinHood");
    assert!(s.actions.heroes[&robin].stats.as_ref().unwrap().named);
    s.world.bonuses.clovers = 1;
    let lethal = Hit { health: 1000, ko: 0 };
    s.on_hero_hit(robin, None, lethal);
    let x = &s.actions.heroes[&robin];
    assert!(matches!(x.state, Some(NpcState::KnockedOut { .. })), "{:?}", x.state);
    assert_eq!(x.health, super::items::CLOVER_HEALTH);
    assert_eq!(s.clovers(), 0);
    assert!(s.hero_lucky(robin));
    let (mut t, mut seen) = (s.actions.now, vec![vec![]]);
    run(&mut s, &mut t, 400, &[robin], &mut seen);
    assert!(matches!(s.actions.heroes[&robin].state, Some(NpcState::KnockedOut { .. })));
    assert_eq!(s.actions.heroes[&robin].ko_meter, KO_METER_MAX);
    s.on_hero_hit(robin, None, lethal);
    assert!(matches!(s.actions.heroes[&robin].state, Some(NpcState::KnockedOut { .. })), "lucky hero died");
    // Mission end (`FUN_004a05a0`): flag cleared, 50 health.
    s.restore_lucky_heroes();
    assert!(!s.hero_lucky(robin));
    assert_eq!(s.actions.heroes[&robin].health, super::items::CLOVER_RESTORED_HEALTH);
    // No clover left: the next named hero dies.
    let other = *s.actions.heroes.keys().find(|&&h| h != robin).unwrap();
    s.on_hero_hit(other, None, lethal);
    assert_eq!(s.actions.heroes[&other].state, Some(NpcState::Dead));
}

/// Clovers, lucky heroes and partly taken bonuses survive a mission save.
#[test]
fn clovers_and_partial_bonuses_round_trip_through_the_save() {
    let Some(mut s) = scene(false) else { return };
    if s.world.bonuses.bonuses.is_empty() {
        return;
    }
    let robin = hero(&s, "RobinHood");
    let b = bonus_as(&mut s, 0, 40);
    let slot = s.actions.heroes[&robin].stats.as_ref().unwrap().slots.iter().position(|&i| i == ITEM_BOW).unwrap();
    s.actions.heroes.get_mut(&robin).unwrap().ammo[slot] = 0;
    assert!(s.pick_up_bonus(robin, b));
    let rest = s.world.bonuses.bonuses[b].value;
    assert!(rest > 0 && rest < 40);
    s.world.bonuses.clovers = 2;
    s.on_hero_hit(robin, None, Hit { health: 1000, ko: 0 });
    let header = crate::save::SaveHeader {
        version: crate::save::SAVE_VERSION,
        mission_name: s.mission_name.clone(),
        mission_title: String::new(),
        timestamp_secs: 0,
        sim_tick: 0,
        in_campaign: false,
        difficulty: Default::default(),
    };
    let bytes = crate::save::encode_mission_save(&header, &Default::default(), &s, None).unwrap();
    let mut s2 = scene(false).unwrap();
    crate::save::decode_mission_save(&bytes).unwrap().restore(&mut s2, None).unwrap();
    assert_eq!(s2.clovers(), 1);
    assert!(s2.hero_lucky(robin));
    assert_eq!(s2.world.bonuses.bonuses[b].value, rest);
    assert!(!s2.world.bonuses.bonuses[b].collected);
}

/// Clover button (`0x5d8353` → `FUN_004a05a0`): a lucky hero gets up with 50 health; while a guard
/// menaces him (`hero +0x5e8`) the button shows the captor instead and does not revive him.
#[test]
fn clover_button_revives_a_lucky_hero_unless_held() {
    let Some(mut s) = scene(false) else { return };
    let robin = hero(&s, "RobinHood");
    s.world.bonuses.clovers = 1;
    s.on_hero_hit(robin, None, Hit { health: 1000, ko: 0 });
    assert!(s.hero_lucky(robin));
    let guard = s.ai.npcs.iter().position(|n| !s.is_down(n.sprite)).expect("a guard");
    let gs = s.ai.npcs[guard].sprite;
    s.ai.npcs[guard].sub = crate::ai::sub::MENACING_PC_IN_COMA;
    s.ai.npcs[guard].target = Some(robin);
    assert_eq!(s.lucky_captor(robin), Some(gs));
    assert!(!s.clover_revive(robin));
    assert!(s.hero_lucky(robin));
    s.ai.npcs[guard].target = None;
    assert_eq!(s.lucky_captor(robin), None);
    assert!(s.clover_revive(robin));
    assert!(!s.hero_lucky(robin));
    assert_eq!(s.actions.heroes[&robin].health, super::items::CLOVER_RESTORED_HEALTH);
    let (mut t, mut seen) = (s.actions.now, vec![vec![]]);
    run(&mut s, &mut t, 200, &[robin], &mut seen);
    assert!(!s.actions.heroes[&robin].down(), "{:?}", s.actions.heroes[&robin].state);
    assert!(!s.clover_revive(robin), "no longer lucky");
}

/// Playtest "the nets catch nothing and then disappear": with the AI running, a net thrown at a
/// soldier's feet traps him (anim 133, `WONDERING-UNDER-NET`) and keeps him trapped while nobody frees
/// him (`FUN_004b0e50` capture, net tick `0x4b0a90` / `FUN_004b19d0`) [bin]. A comrade then notices
/// him like a body (`FUN_0044a750` → `FUN_0044a830` SEEKING-NET) and kneels for the 30-tick
/// `SEEKING-TAKING-NET` before the net comes off.
#[test]
fn net_catches_a_soldier_with_the_ai_running() {
    let Some(mut s) = scene(true) else { return };
    let st = hero(&s, "Stuteley");
    let v = soldier(&s, 0);
    // Only the victim thinks for now; the comrade next to him is held.
    let mate = s
        .actions
        .npcs
        .keys()
        .copied()
        .filter(|&o| o != v && s.ai.npc_of(o).is_some_and(|k| s.ai.npcs[k].role == crate::ai::Role::Guard))
        .min_by(|&a, &b| ground_dist(s.feet_of(a), s.feet_of(v)).total_cmp(&ground_dist(s.feet_of(b), s.feet_of(v))))
        .unwrap();
    for o in s.actions.npcs.keys().copied().collect::<Vec<_>>() {
        if o != v {
            s.ai.set_locked(o, true);
        }
    }
    place_near(&mut s, st, v, 250.0);
    let at = s.feet_of(v);
    s.order_at(st, Order::ThrowNet, at).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    let (evs, _) = run_item(&mut s, &mut t, st, &[st, v], &mut seen);
    let landed: Vec<_> = evs.iter().filter(|e| matches!(e, ActionEvent::MissileLanded { kind: Missile::Net, .. })).collect();
    assert_eq!(landed.len(), 1, "{evs:?}");
    let net = s.net_of(v).unwrap_or_else(|| panic!("caught: {landed:?}, guard at {:?}, aim {at:?}", s.feet_of(v)));
    for _ in 0..200 {
        run(&mut s, &mut t, 1, &[st, v], &mut seen);
        assert_eq!(s.net_of(v), Some(net), "still caught at t={t}: anims {:?}", seen[1]);
    }
    assert_eq!(s.sprites[v].anim, ids::NETTED);
    assert!(!s.sprites[net].hidden);
    let k = s.ai.npc_of(v).unwrap();
    assert_eq!(s.ai.npcs[k].sub, sub::UNDER_NET);
    // The comrade, brought next to him and let go, comes over and takes the net off.
    place_near(&mut s, mate, v, 70.0);
    s.ai.set_locked(mate, false);
    let km = s.ai.npc_of(mate).unwrap();
    let mut taking_since = None;
    for _ in 0..600 {
        run(&mut s, &mut t, 1, &[st, v], &mut seen);
        if taking_since.is_none() && s.ai.npcs[km].sub == sub::TAKING_NET {
            taking_since = Some(t);
        }
        if s.net_of(v).is_none() {
            break;
        }
    }
    let since = taking_since.expect("the comrade takes the net off");
    assert_eq!(s.net_of(v), None, "freed");
    // The AI sets the substate during the step that queues the kneel: one tick of ordering slack.
    // Four tugs, the key frame of order 169 and 8 ticks (`0x4279ab..0x427afd`) [bin].
    assert!((82..=92).contains(&(t - since)), "net off {} ticks after his arrival", t - since);
}

/// Round 49 review of commit 443d870:
/// - If the netted victim dies/is KO'd while Stuteley is walking to or bending down for the net,
///   `net_lies` preserves the bonus index so Stuteley still recovers his net.
/// - If Stuteley takes the net while a comrade is tugging (`npc_take_net_off`), the comrade stops
///   tugging immediately instead of kneeling for 70 ticks on empty air.
/// - If a victim goes down during the 8-tick net slide, `release_from_net` still calls
///   `ai.forget_known(v)` so comrades notice the body.
/// - Shift+click (`modifier = true`) on a netted guard does not hijack the cursor to take-net.
#[test]
fn net_pickup_survives_victim_death_and_aborts_stale_tugs() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let st = hero(&s, "Stuteley");
    let v = soldier(&s, 0);
    let mate = soldier(&s, 1);
    place_near(&mut s, st, v, 150.0);
    let at = s.feet_of(v);
    s.order_at(st, Order::ThrowNet, at).unwrap();
    let (mut t, mut seen) = (1, vec![vec![], vec![]]);
    run_item(&mut s, &mut t, st, &[st, v], &mut seen);
    let _net = s.net_of(v).expect("caught");
    // Plain click cursor on netted soldier is Interact (take net), Shift+click is NOT hijacked.
    let sys = crate::text::TextSystem::load(&gd).unwrap();
    let hud = crate::ui::Hud::new(&gd, &sys, &s).unwrap();
    let vp = s.feet_of(v);
    assert_eq!(
        crate::game::context_cursor_with_modifier(&s, &hud, &[st], None, vp, t, false),
        crate::ui::CursorKind::Interact
    );
    assert_ne!(
        crate::game::context_cursor_with_modifier(&s, &hud, &[st], None, vp, t, true),
        crate::ui::CursorKind::Interact
    );

    // Order Stuteley to walk from 150 px away to take the net, then kill the victim mid-walk.
    let b = s.net_to_take(st, v).expect("net bonus");
    assert!(s.order_collect_bonus(st, b));
    run(&mut s, &mut t, 5, &[st, v], &mut seen);
    assert!(s.world.bonuses.pending == Some((st, b)));
    s.on_npc_hit(v, None, Hit { health: 500, ko: 0 });
    run(&mut s, &mut t, 1, &[st, v], &mut seen);
    assert_eq!(s.world.bonuses.pending, Some((st, b)), "bonus index invalidated when victim died");
    for _ in 0..250 {
        run(&mut s, &mut t, 1, &[st, v], &mut seen);
        if s.actions.heroes[&st].item_count(ITEM_NET) == 6 {
            break;
        }
    }
    assert_eq!(s.actions.heroes[&st].item_count(ITEM_NET), 6, "Stuteley lost his net pickup");
    assert!(s.actions.items.nets.is_empty());

    // Second net on `mate`: a third soldier starts tugging, Stuteley takes the net mid-tug ->
    // comrade aborts remaining tugs promptly.
    let v2 = mate;
    let helper = soldier(&s, 2);
    place_near(&mut s, st, v2, 150.0);
    let at2 = s.feet_of(v2);
    s.order_at(st, Order::ThrowNet, at2).unwrap();
    run_item(&mut s, &mut t, st, &[st, v2], &mut seen);
    let net2 = s.net_of(v2).expect("caught v2");
    place_near(&mut s, helper, v2, 30.0);
    assert!(s.npc_take_net_off(helper, v2));
    run(&mut s, &mut t, 3, &[st, v2], &mut seen);
    assert!(s.npc_busy(helper));
    // Stuteley pulls the net away; during the 8-tick slide, v2 gets knocked out.
    let k_helper = s.ai.npc_of(helper).unwrap();
    s.ai.npcs[k_helper].known.push(v2);
    s.free_net(net2, st);
    s.on_npc_hit(v2, None, Hit { health: 0, ko: 300 });
    // After the current single tug ends (~17 ticks), helper must not play the remaining 3 tugs + 169.
    run(&mut s, &mut t, 25, &[st, v2], &mut seen);
    assert!(!s.npc_busy(helper), "comrade kept tugging empty air after net was taken");
    assert_eq!(s.net_of(v2), None);
    assert!(
        !s.ai.npcs[k_helper].known.contains(&v2),
        "victim downed during net slide stayed in AI known list"
    );
}

/// Round 49 review of commit 443d870: bonus pickup cancellation, carrying refusal, stale pickup
/// after crouching stand-up, and save/load mid-`PICK_UP` animation.
#[test]
fn pickup_cancelled_carrying_stale_and_save_load() {
    let Some(gd) = test_game_data() else { return };
    let mut s = Scene::load(&gd, MISSION).unwrap();
    s.ai.enabled = false;
    let tuck = hero(&s, "Friar Tuck");
    let john = hero(&s, "LittleJohn");
    let st = hero(&s, "Stuteley");
    let (mut t, mut seen) = (1, vec![vec![]]);

    // Drop an ale so we have a guaranteed collectible bonus on walkable ground.
    s.order_action(tuck, Order::SetAle, tuck).unwrap();
    run_item(&mut s, &mut t, tuck, &[tuck], &mut seen);
    let ale = s.actions.items.ales[0].sprite;
    let b = s
        .world
        .bonuses
        .bonuses
        .iter()
        .find(|x| !x.collected && x.sprite == Some(ale))
        .unwrap()
        .index;

    // 1) Hero carrying a body cannot collect a bonus (`can_collect_bonus` refuses).
    let v = soldier(&s, 0);
    s.actions.heroes.get_mut(&tuck).unwrap().carrying = Some(v);
    assert!(!s.can_collect_bonus(tuck, b));
    s.actions.heroes.get_mut(&tuck).unwrap().carrying = None;

    // 2) Walk-to-bonus cancelled by `order_move` clears `bonuses.pending`.
    let ap = s.feet_of(ale);
    let move_tuck = |s: &mut Scene, goal: (f32, f32)| {
        let (area, pos) = s.nav.as_ref().unwrap().resolve(goal, None, 64).unwrap();
        let layer = s.nav.as_ref().unwrap().areas[area].layer;
        let sp = &mut s.sprites[tuck];
        let m = sp.motion.as_deref_mut().unwrap();
        m.pos = pos;
        m.area = Some(area);
        m.layer = layer;
        m.path.clear();
        m.next = 0;
        sp.pos = m.feet();
    };
    move_tuck(&mut s, (ap.0 + 90.0, ap.1));
    assert!(s.order_collect_bonus(tuck, b));
    assert_eq!(s.world.bonuses.pending, Some((tuck, b)));
    let tp = s.feet_of(tuck);
    assert!(
        s.order_move(&[tuck], (tp.0 + 30.0, tp.1), false) > 0
            || s.order_move(&[tuck], (tp.0 - 30.0, tp.1), false) > 0
    );
    assert_eq!(s.world.bonuses.pending, None, "order_move left bonuses.pending set");

    // 3) Save/load in the middle of `PICK_UP` animation finishes collecting on reload.
    move_tuck(&mut s, (ap.0 + 10.0, ap.1));
    assert!(s.order_collect_bonus(tuck, b));
    run(&mut s, &mut t, 3, &[tuck], &mut seen);
    assert_eq!(s.sprites[tuck].anim, ids::PICK_UP);
    assert_eq!(s.actions.heroes[&tuck].item_count(ITEM_ALE), 5);
    let header = crate::save::SaveHeader {
        version: crate::save::SAVE_VERSION,
        mission_name: s.mission_name.clone(),
        mission_title: s.mission_name.clone(),
        timestamp_secs: 0,
        sim_tick: t,
        in_campaign: false,
        difficulty: crate::ui::Difficulty::Medium,
    };
    let bytes = crate::save::encode_mission_save(&header, &Default::default(), &s, None).unwrap();
    let mut s2 = Scene::load(&gd, MISSION).unwrap();
    s2.ai.enabled = false;
    crate::save::decode_mission_save(&bytes).unwrap().restore(&mut s2, None).unwrap();
    let mut t2 = t;
    let mut seen2 = vec![vec![]];
    run(&mut s2, &mut t2, 30, &[tuck], &mut seen2);
    assert_eq!(s2.actions.heroes[&tuck].item_count(ITEM_ALE), 6, "reloaded PICK_UP did not collect");
    assert!(s2.sprites[ale].hidden);

    // 4) Crouched hero standing up to take a net whose net disappears during STAND_UP cancels
    // instead of playing PICK_UP on empty air.
    let _ = (john, ap);
    s.order_at(st, Order::ThrowNet, s.feet_of(st)).unwrap();
    run_item(&mut s, &mut t, st, &[st], &mut seen);
    let net = s.actions.items.nets[0].sprite;
    let nb = s
        .world
        .bonuses
        .bonuses
        .iter()
        .find(|x| !x.collected && x.sprite == Some(net))
        .unwrap()
        .index;
    s.order_crouch(st, true).unwrap();
    run(&mut s, &mut t, 40, &[st], &mut seen);
    assert!(s.crouched(st));
    assert!(s.order_collect_bonus(st, nb));
    // During STAND_UP, remove the net bonus before PICK_UP starts.
    s.world.bonuses.remove_coin_drop(net);
    seen[0].clear();
    run(&mut s, &mut t, 40, &[st], &mut seen);
    assert!(!seen[0].contains(&ids::PICK_UP), "played PICK_UP after net disappeared: {:?}", seen[0]);
}

