//! Draw order of the map sprites as Game.exe rebuilds it every frame (`FUN_004d1d00`) [bin]. See
//! `notes/rendering.md` "Draw order".
use crate::formats::level::{Element, Point};
use crate::scene::{Scene, SpriteKind};

/// Where a map element or patch goes (`FUN_004d8460`).
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// z = 0: painted first, in file order (list `+0x49b8`).
    Flat(usize),
    /// Has a depth line: characters are tested against the line at their x (list `+0x4998`).
    Line(Vec<Point>),
    /// Sorted by world y like a character (list `+0x49d8`).
    Sorted(i32),
}

/// `FUN_004aa980`: feet `p` lie behind the depth line, so they are painted before it.
pub fn behind_line(line: &[Point], p: (f32, f32)) -> bool {
    let at = |k: usize| (f32::from(line[k].0), f32::from(line[k].1));
    let last = line.len() - 1;
    if p.0 < at(0).0 {
        return p.1 < at(0).1;
    }
    if p.0 > at(last).0 {
        return p.1 < at(last).1;
    }
    let k = (1..last).find(|&k| at(k).0 >= p.0).unwrap_or(last);
    let ((ax, ay), (bx, by)) = (at(k - 1), at(k));
    (p.1 - ay) * (bx - ax) < (p.0 - ax) * (by - ay)
}

/// Places of the map elements, patches and `BOOM` targets by sprite index; `None` for everything else.
pub fn places(scene: &Scene) -> Vec<Option<Place>> {
    let mut out = vec![None; scene.sprites.len()];
    let lv = &scene.level;
    let patches = lv.patches.iter().chain(&scene.mission.patches).map(|p| &p.element);
    for (k, e) in lv.elements.iter().chain(patches).enumerate() {
        let of = |s: &crate::scene::Sprite| {
            matches!(s.kind, SpriteKind::Element | SpriteKind::Patch) && (e.x as i32, e.y as i32) == s.pos && e.object == s.label
        };
        for (i, s) in scene.sprites.iter().enumerate().filter(|(_, s)| of(s)) {
            if out[i].is_none() {
                out[i] = Some(place(e, k, s.object().anchor.1 as i32));
            }
        }
    }
    // `0x4bb97c` reads a target's line; without one it sorts by its world y (`FUN_004bb820`).
    for t in &scene.world.targets.targets {
        let Some(i) = t.sprite.filter(|&i| i < out.len()) else { continue };
        out[i] = Some(if t.poly.is_empty() { Place::Sorted(scene.target_foot(i).1 as i32) } else { Place::Line(t.poly.clone()) });
    }
    out
}

fn place(e: &Element, k: usize, anchor_y: i32) -> Place {
    if e.z == 0 {
        Place::Flat(k)
    } else if !e.poly.is_empty() {
        Place::Line(e.poly.clone())
    } else {
        // World y, 0x5b6838..0x5b685e.
        Place::Sorted(i32::from(e.y) + anchor_y + i32::from(e.z))
    }
}

/// Sort `items` = (sprite, item) into draw order.
pub fn sort<T>(scene: &Scene, places: &[Option<Place>], tick: u64, items: &mut Vec<(usize, T)>) {
    // (list, depth, file order or sprite) of the flat (0), line (1) and sorted (2) lists.
    let key = |i: usize| match places.get(i).and_then(Option::as_ref) {
        Some(Place::Flat(k)) => (0, 0.0, *k),
        Some(Place::Line(l)) => (1, f32::from(l.iter().map(|p| p.1).min().unwrap_or(0)), i),
        Some(Place::Sorted(y)) => (2, *y as f32, i),
        None => (2, scene.depth_at(i, tick), i),
    };
    let mut keyed: Vec<_> = items.drain(..).map(|(i, t)| (key(i), i, t)).collect();
    keyed.sort_by(|(a, ..), (b, ..)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let movers = keyed.split_off(keyed.partition_point(|(k, ..)| k.0 < 2));
    let lines = keyed.split_off(keyed.partition_point(|(k, ..)| k.0 < 1));
    items.extend(keyed.into_iter().map(|(_, i, t)| (i, t)));
    let mut movers: Vec<_> = movers.into_iter().map(|(k, i, t)| (k.1, i, Some(t))).collect();
    for (_, s, t) in lines {
        let Some(Place::Line(line)) = &places[s] else { continue };
        for (depth, i, m) in &mut movers {
            // The engine's own floor and overlay sprites ([eng], `sort_y` at either extreme) stay there.
            let behind = *depth != i32::MAX as f32 && (*depth == i32::MIN as f32 || behind_line(line, scene.draw_feet(*i, tick)));
            if m.is_some() && behind {
                items.push((*i, m.take().expect("checked")));
            }
        }
        items.push((s, t));
    }
    items.extend(movers.into_iter().filter_map(|(_, i, m)| Some((i, m?))));
}

impl Scene {
    /// Sort key among characters: world y (`sprite+0x1c4` = `+0x14`), i.e. the feet's screen y plus their
    /// height, so a guard on a wall walk is in front of what stands below him [bin].
    pub fn depth_at(&self, i: usize, tick: u64) -> f32 {
        let s = &self.sprites[i];
        let y = s.sort_y_at(tick);
        if !matches!(s.kind, SpriteKind::Hero | SpriteKind::Actor) || y == i32::MIN || y == i32::MAX {
            return y as f32;
        }
        let bearer = self.actions.npcs.get(&i).and_then(|n| n.carried_by).unwrap_or(i);
        y as f32 + self.foot3(bearer).2
    }

    /// Screen point tested against the depth lines (`sprite+0x24`).
    fn draw_feet(&self, i: usize, tick: u64) -> (f32, f32) {
        let s = &self.sprites[i];
        match s.kind {
            SpriteKind::Hero | SpriteKind::Actor => self.feet_of(i),
            SpriteKind::Element | SpriteKind::Patch => {
                let a = s.object().anchor;
                ((s.pos.0 + a.0 as i32) as f32, (s.pos.1 + a.1 as i32) as f32)
            }
            _ => (s.pos.0 as f32, s.sort_y_at(tick) as f32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_lines_are_tested_at_the_feet() {
        // "Croisement01 - hidden archer02".
        let line = [(1096, 842), (1270, 957), (1325, 957)];
        for (p, behind) in [
            ((1183.0, 895.0), true),
            ((1183.0, 903.0), false),
            ((1300.0, 950.0), true),
            ((1300.0, 958.0), false),
            ((900.0, 841.0), true),
            ((900.0, 843.0), false),
            ((1400.0, 956.0), true),
        ] {
            assert_eq!(behind_line(&line, p), behind, "{p:?}");
        }
    }

    /// The rolling rock of Croisement01 lies across a slanting line: a hero above it is painted first, one below it last,
    /// whatever his depth against its highest point.
    #[test]
    fn targets_are_painted_at_their_depth_line() {
        let Some(mut s) = Scene::test_load("Tac01_FoA_MP") else { return };
        let (i, line) = s.world.targets.targets.iter().find_map(|t| {
            let dy = t.poly.iter().map(|p| p.1).max()? - t.poly.iter().map(|p| p.1).min()?;
            (dy > 50).then(|| (t.sprite.unwrap(), t.poly.clone()))
        }).expect("a target with a slanting line");
        let h = s.heroes()[0];
        let low = *line.iter().max_by_key(|p| p.1).unwrap();
        let places = places(&s);
        for (dy, first) in [(-20.0, true), (20.0, false)] {
            let p = (f32::from(low.0), f32::from(low.1) + dy);
            s.sprites[h].motion.as_deref_mut().unwrap().pos = p;
            s.sprites[h].sort_y = p.1 as i32;
            let mut items = vec![(h, ()), (i, ())];
            sort(&s, &places, 0, &mut items);
            assert_eq!(items[0].0 == h, first, "{dy}");
        }
    }

    /// A guard on a wall walk is painted over what stands on the ground below him, even lower on screen.
    #[test]
    fn height_counts_in_the_draw_order() {
        let Some(mut s) = Scene::test_load("H01_Lin_VL") else { return };
        let up = s.actions.npcs.keys().copied().find(|&i| s.foot3(i).2 > 80.0).expect("a guard on a wall");
        let h = s.heroes()[0];
        let f = s.feet_of(up);
        // Still in his own ground area.
        s.sprites[h].motion.as_deref_mut().unwrap().pos = (f.0, f.1 + 40.0);
        s.sprites[h].sort_y = f.1 as i32 + 40;
        assert_eq!(s.foot3(h).2, 0.0);
        let mut items = vec![(up, ()), (h, ())];
        sort(&s, &places(&s), 0, &mut items);
        assert_eq!(items, [(h, ()), (up, ())]);
    }
}
