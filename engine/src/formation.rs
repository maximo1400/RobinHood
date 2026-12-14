//! [eng] Assign in order along the line. Uncross pairs when both can take the
//! other's spot. Never issue a partial formation or stack two men on a wall.
use rhviewer::nav::Vec2;
use rhviewer::scene::Scene;

pub type Spot = (usize, usize, Vec2);

pub fn line(scene: &Scene, heroes: &[usize], a: Vec2, b: Vec2) -> Option<Vec<Spot>> {
    if heroes.len() < 2 {
        return None;
    }
    let nav = scene.nav.as_ref()?;
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len < 1.0 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    let mut who = heroes.to_vec();
    who.sort_by(|&h, &k| {
        let project = |i| {
            let p = scene.feet_of(i);
            p.0 * ux + p.1 * uy
        };
        project(h).total_cmp(&project(k))
    });
    let mut spots: Vec<Spot> = Vec::new();
    let step = (len / (who.len() - 1) as f32).max(22.0);
    for i in 0..who.len() {
        let t = step * i as f32;
        let p = (a.0 + ux * t, a.1 + uy * t);
        let (hero, area, q) =
            [0., 22., -22., 44., -44., 66., -66.]
                .into_iter()
                .find_map(|off| {
                    let (area, q) = nav.resolve((p.0 - uy * off, p.1 + ux * off), None, 28)?;
                    if spots
                        .iter()
                        .any(|&(_, _, r)| (r.0 - q.0).hypot(r.1 - q.1) < 16.)
                    {
                        return None;
                    }
                    // A wall or jump may require the only climber. Prefer the projected
                    // order, then another available hero, then a feasible reassignment.
                    if let Some(j) = (i..who.len()).find(|&j| scene.can_walk_to(who[j], area, q)) {
                        who.swap(i, j);
                        return Some((who[i], area, q));
                    }
                    for (hero, old_area, old_goal) in &mut spots {
                        if scene.can_walk_to(*hero, area, q)
                            && scene.can_walk_to(who[i], *old_area, *old_goal)
                        {
                            return Some((std::mem::replace(hero, who[i]), area, q));
                        }
                    }
                    None
                })?;
        spots.push((hero, area, q));
    }
    // A crossing strictly increases the sum of the two distances.
    for i in 0..spots.len() {
        for j in i + 1..spots.len() {
            let (h, ah, p) = spots[i];
            let (k, ak, q) = spots[j];
            let dist = |hero, to: Vec2| {
                let f = scene.feet_of(hero);
                (f.0 - to.0).hypot(f.1 - to.1)
            };
            if dist(h, q) + dist(k, p) + 0.01 < dist(h, p) + dist(k, q)
                && scene.can_walk_to(h, ak, q)
                && scene.can_walk_to(k, ah, p)
            {
                spots[i].0 = k;
                spots[j].0 = h;
            }
        }
    }
    Some(spots)
}
