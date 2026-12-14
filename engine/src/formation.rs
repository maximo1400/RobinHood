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
    let mut who: Vec<usize> = heroes
        .iter()
        .copied()
        .filter(|&h| !scene.hero_down(h) && !scene.hero_netted(h))
        .collect();
    if who.is_empty() {
        return None;
    }
    who.sort_by(|&h, &k| {
        let project = |i| {
            let p = scene.feet_of(i);
            p.0 * ux + p.1 * uy
        };
        project(h).total_cmp(&project(k))
    });
    // When dragging along an elevated wall walk or platform, try all offsets on that layer first
    // before falling back to other layers (avoids dropping a hero off a parapet onto layer 0).
    let start_layer = nav
        .resolve(a, None, 28)
        .map(|(ar, _)| nav.areas[ar].layer)
        .filter(|&l| l > 0);
    let resolve_on = |pt: Vec2, only_layer: Option<u16>| -> Option<(usize, Vec2)> {
        if let Some(layer) = only_layer {
            let r = 28.0;
            let mut best: Option<(f32, usize, Vec2)> = None;
            for (ai, area) in nav.areas.iter().enumerate() {
                if area.interior
                    || area.layer != layer
                    || pt.0 < area.bbox.0 - r
                    || pt.0 > area.bbox.2 + r
                    || pt.1 < area.bbox.1 - r
                    || pt.1 > area.bbox.3 + r
                {
                    continue;
                }
                if let Some(q) = area.nearest_free(pt, nav.half, 28) {
                    let d = (pt.0 - q.0).hypot(pt.1 - q.1);
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, ai, q));
                    }
                }
            }
            return best.map(|(_, ai, q)| (ai, q));
        }
        nav.resolve(pt, None, 28)
    };
    let mut spots: Vec<Spot> = Vec::new();
    let step = if who.len() > 1 {
        (len / (who.len() - 1) as f32).max(22.0)
    } else {
        0.0
    };
    let passes: &[Option<u16>] = if start_layer.is_some() {
        &[start_layer, None]
    } else {
        &[None]
    };
    for i in 0..who.len() {
        let t = step * i as f32;
        let p = (a.0 + ux * t, a.1 + uy * t);
        let (hero, area, q) = passes.iter().find_map(|&only_layer| {
            [0., 22., -22., 44., -44., 66., -66.]
                .into_iter()
                .find_map(|off| {
                    let (area, q) = resolve_on((p.0 - uy * off, p.1 + ux * off), only_layer)?;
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
                })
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
