//! [eng] A character outside bow range can be approached. Use the same
//! reachable point for the preview, movement path and stop.
use super::*;

/// How far (px) a sampled spot may be moved onto free ground. A miss tests every pixel around it, and
/// the preview runs on every frame: 12 px took up to 170 ms for a target nobody can reach.
const SEARCH: i32 = 4;

impl Scene {
    pub fn shoot_walk_stop(&self, h: usize, target: usize) -> Option<(f32, f32)> {
        if self.target_in_bow_range(h, target) {
            return None;
        }
        self.firing_spot(h, target).map(|(_, p)| p)
    }

    fn firing_spot(&self, h: usize, target: usize) -> Option<(usize, (f32, f32))> {
        let nav = self.nav.as_ref()?;
        let m = self.sprites[h].motion.as_deref()?;
        if self.hero_down(h) || self.hero_netted(h) {
            return None;
        }
        let a = self.foot3(h);
        let b = self.arrow_aim(target);
        // A wall walk may project hundreds of pixels away from the ground
        // under it. Sample both floors even where they overlap on screen.
        let floor = self.foot3(target).2;
        let layer = self.sprites[target]
            .motion
            .as_deref()
            .map_or(m.layer, |t| t.layer);
        let floors = [(a.2, m.layer), (floor, layer)];
        let count = if layer == m.layer && (a.2 - floor).abs() < 1. {
            1
        } else {
            2
        };
        let dir = ((a.1 - b.1) * THROW_Y_STRETCH).atan2(a.0 - b.0);
        let range = self.shoot_range_at(h, target);
        let slope = BOW_DOWNHILL_SLOPE.tan() * range / self.shoot_range_of(h).max(1.);
        // Start on the nearest edge of the range ellipse. Try nearby bearings
        // before shortening the shot. Project back onto the actual walk layer.
        for fraction in [0.985, 0.94, 0.85, 0.7, 0.5, 0.3, 0.15, 0.1] {
            // In a narrow passage (H01, guard 65) the only clear bearings
            // may run almost parallel to the wall. Sweep the full circle
            // near the target, where neighbouring samples are a few pixels apart.
            let bearings = [0., 0.08, -0.08, 0.2, -0.2, 0.4, -0.4, 0.8, -0.8, 1.3, -1.3, 2., -2., std::f32::consts::PI];
            let close = fraction <= 0.15;
            let samples = if close { 64 } else { bearings.len() };
            for i in 0..samples {
                let turn = if close { i as f32 * std::f32::consts::TAU / samples as f32 } else { bearings[i] };
                let (sin, cos) = (dir + turn).sin_cos();
                let valid = |area: usize, p: (f32, f32), q: (f32, f32, f32)| {
                    bow_dist((q.0, q.1), (b.0, b.1)) < range + slope * (q.2 + 25. - b.2).max(0.) - 2.
                        && !self.line_blocked((q.0, q.1, q.2 + 40.), b)
                        && self.can_walk_to(h, area, p)
                };
                for &(mut z, preferred) in &floors[..count] {
                    let mut fallback = None;
                    for iter in 0..2 {
                        let r = (range + slope * (z + 25. - b.2).max(0.)) * fraction;
                        let at = (b.0 + cos * r, b.1 + sin * r / THROW_Y_STRETCH - z);
                        let Some((area, p)) = nav.resolve(at, Some(preferred), SEARCH) else {
                            break;
                        };
                        let q = self.flight_ground(p, Some(area));
                        if iter == 0 && (q.2 - z).abs() > 1. {
                            fallback = Some((area, p, q));
                            z = q.2;
                            continue;
                        }
                        if valid(area, p, q) {
                            return Some((area, p));
                        }
                        break;
                    }
                    if let Some((area, p, q)) = fallback
                        && valid(area, p, q)
                    {
                        return Some((area, p));
                    }
                }
            }
        }
        None
    }

    pub(super) fn approach_shot(&mut self, h: usize, target: usize, moving: bool) -> bool {
        let feet = self.feet_of(target);
        let aimed_at = (feet.0.round() as i32, feet.1.round() as i32);
        let prev = self.actions.heroes[&h].approaching;
        if moving && let Some(ap) = prev {
            if self.sprites[h]
                .motion
                .as_deref()
                .and_then(|m| m.path.last())
                .is_some_and(|p| (p.pos.0 - ap.goal.0).abs() + (p.pos.1 - ap.goal.1).abs() > 0.5)
            {
                self.cancel(h);
                return false;
            }
            if (ap.aimed_at.0 - aimed_at.0).abs() + (ap.aimed_at.1 - aimed_at.1).abs() <= 12 {
                return false;
            }
        }
        // Not midway on stairs: he cannot stop there, and his height still changes.
        let climbing = self.sprites[h].motion.as_deref().is_some_and(|m| m.climb.transit.is_some());
        if moving && climbing {
            return false;
        }
        if self.target_in_bow_range(h, target) && !self.inside_building(h) {
            let p = self.foot3(h);
            if !self.line_blocked((p.0, p.1, p.2 + 40.), self.arrow_aim(target)) {
                return true;
            }
        }
        let tries = prev
            .filter(|p| p.aimed_at == aimed_at)
            .map_or(1, |p| p.tries.saturating_add(1));
        if tries <= 3
            && let Some((area, goal)) = self.firing_spot(h, target)
            && self.order_move_into(&[h], area, goal, false) > 0
        {
            let goal = self.sprites[h]
                .motion
                .as_deref()
                .and_then(|m| m.path.last())
                .map_or(goal, |p| p.pos);
            self.actions.heroes.get_mut(&h).unwrap().approaching = Some(Approaching {
                goal,
                aimed_at,
                tries,
                aimed_tick: self.actions.now,
            });
        } else {
            self.cancel(h);
        }
        false
    }
}
