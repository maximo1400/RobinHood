//! What is marked on the map for the player: outlined characters and the doors of a house with selected
//! heroes in it. See notes/rendering.md, "Outlines and building highlight".

use crate::formats::level::Point;
use crate::scene::{Scene, SpriteKind};
use crate::ui::CursorKind;

/// Length of the outline flash of a newly selected hero (`+0x484`, `0x48f681`) [bin].
const FLASH_TICKS: u64 = 20;

/// Opacity of a fading outline: 1 falling to 0.4 (`0x47a8a0`) [bin].
pub fn fade(left: u64, total: u64) -> Option<f32> {
    (left > 0).then(|| 0.4 + 0.6 * left as f32 / total.max(1) as f32)
}

#[derive(Debug, Clone, Default)]
pub struct Highlights {
    /// The character the cursor would act on (`actor+0x92`), see [`hovered`].
    pub hover: Option<usize>,
    /// Selected heroes and the tick they were selected at.
    selected: Vec<(usize, u64)>,
}

impl Highlights {
    /// `0x491570` [bin]
    pub fn select(&mut self, heroes: &[usize], tick: u64) {
        self.selected.retain(|(h, _)| heroes.contains(h));
        for &h in heroes {
            if !self.selected.iter().any(|&(x, _)| x == h) {
                self.selected.push((h, tick));
            }
        }
    }

    /// Opacity of the outline around character `i`, `None` without one.
    /// 0x4913f0 0x486af4 0x486bb6 0x486d62 [bin]
    pub fn outline(&self, scene: &Scene, i: usize, tick: u64) -> Option<f32> {
        let s = scene.sprites.get(i)?;
        let passing = || s.motion.as_deref().and_then(|m| m.climb.glow_opacity());
        if self.hover == Some(i) {
            return Some(1.0);
        }
        match s.kind {
            SpriteKind::Hero => passing().or_else(|| {
                let &(_, since) = self.selected.iter().find(|&&(h, _)| h == i)?;
                fade(FLASH_TICKS.saturating_sub(tick.saturating_sub(since)), FLASH_TICKS)
            }),
            SpriteKind::Actor => {
                let n = scene.actions.npcs.get(&i)?;
                if n.carried_by.is_some() { passing() } else { (n.down() && body_in_visited_house(scene, i)).then_some(1.0) }
            }
            _ => None,
        }
    }

    /// Door polygons filled for the selected heroes inside a house, once per hero.
    /// 0x4d0cf5..0x4d0d57 0x57eb80 [bin]
    pub fn doors<'a>(&'a self, scene: &'a Scene) -> impl Iterator<Item = &'a [Point]> {
        self.selected.iter().flat_map(move |&(h, _)| house_doors(scene, h))
    }
}

/// The house (nav area) sprite `i` is inside of.
fn house(scene: &Scene, i: usize) -> Option<usize> {
    scene.inside_building(i).then(|| scene.sprites[i].motion.as_deref()?.area)?
}

/// A body on the floor of a house shows while a hero is in there (`0x57ec6d`, `0x57ec80`) [bin].
fn body_in_visited_house(scene: &Scene, i: usize) -> bool {
    house(scene, i).is_some_and(|a| scene.actions.heroes.keys().any(|&h| house(scene, h) == Some(a)))
}

fn house_doors(scene: &Scene, h: usize) -> impl Iterator<Item = &[Point]> {
    let nav = scene.nav.as_ref();
    let area = house(scene, h).and_then(|a| nav?.areas.get(a)).filter(|a| a.building.is_some());
    area.into_iter().flat_map(|a| &a.links).filter_map(move |&li| {
        let nav = nav?;
        let door = scene.level.buildings.iter().flat_map(|b| &b.doors).nth(nav.door_of_link(li)?)?;
        (nav.links[li].trigger_active && door.poly.len() > 2).then_some(door.poly.as_slice())
    })
}

/// The character at `p` when `cursor` says that a click acts on them; none under the plain, the refusing and the
/// hero-selection cursors.
/// 0x4a51f3 0x470ff2 0x48c3b3 0x48c40f 0x48c460 0x48c4a1 0x4838b5 0x490e82 0x490ee2 0x4dd6fe 0x4dd87a 0x4ddcd7 [bin]
pub fn hovered(scene: &Scene, cursor: CursorKind, p: (f32, f32), tick: u64) -> Option<usize> {
    use CursorKind::*;
    let acts = matches!(
        cursor,
        Attack | AttackRed | Knockout | Revive | Mount | Interact | Tie | Finish(_) | Talk | Target | TargetWalk
            | TargetSkill | GiveMoney | Item(_, true) | Shield { over_hero: true, .. }
    );
    acts.then(|| crate::game::pick_character(scene, p, tick)).flatten()
}
