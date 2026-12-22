//! What is marked on the map for the player: outlined characters, and doors, jump zones and patches filled. See notes/rendering.md, "Outlines and building highlight".

use crate::formats::level::Point;
use crate::occlusion::rgb565;
use crate::scene::{Scene, SpriteKind};
use crate::ui::CursorKind;

/// Length of the outline flash of a newly selected hero (`+0x484`, `0x48f681`) and of a soldier about to strike
/// (`0x485940`) [bin].
const FLASH_TICKS: u64 = 20;

/// Opacity of a fading outline: 1 falling to 0.4 (`0x47a8a0`) [bin].
pub fn fade(left: u64, total: u64) -> Option<f32> {
    (left > 0).then(|| 0.4 + 0.6 * left as f32 / total.max(1) as f32)
}

#[derive(Debug, Clone, Default)]
pub struct Highlights {
    /// The character the cursor would act on (`actor+0x92`), see [`hovered`].
    pub hover: Option<usize>,
    /// The zone under the pointer, see [`pointed`].
    pub pointed: Pointed,
    /// Where a ghost of Little John shows that he is needed, see [`Scene::boost_spot`].
    pub boost: Option<(f32, f32)>,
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
                if n.carried_by.is_some() {
                    passing()
                } else if on_guard(scene, i) || n.down() && body_in_visited_house(scene, i) {
                    Some(1.0)
                } else {
                    strike_flash(scene, i, tick)
                }
            }
            _ => None,
        }
    }

    /// The colour of that outline when it is not the character's own: blue for a soldier on guard (`0x476891`), yellow for
    /// one who starts a blow at a hero (`0x43e900`); under the cursor always his own [bin].
    pub fn colour(&self, scene: &Scene, i: usize, tick: u64) -> Option<u16> {
        if self.hover == Some(i) || scene.sprites.get(i)?.kind != SpriteKind::Actor {
            None
        } else if on_guard(scene, i) {
            Some(rgb565(0, 0x78, 0xff))
        } else {
            strike_flash(scene, i, tick).map(|_| rgb565(0xff, 0xff, 0))
        }
    }

    /// The spots the selected shield bearers were told to hold (titbit type 10, `0x5c5f71`) [bin].
    pub fn held_spots(&self, scene: &Scene) -> Vec<(f32, f32)> {
        self.selected.iter().filter_map(|(h, _)| scene.actions.shields.raised.get(h)?.point).collect()
    }

    /// The zones to fill: the doors of the houses with selected heroes in them, once per hero (`0x4d0cf5..0x4d0d57`),
    /// then what the pointer means (`0x4d0d5d..0x4d0fd1`) [bin].
    pub fn fills<'a>(&self, scene: &'a Scene) -> Vec<Fill<'a>> {
        let mut out = Vec::new();
        for &(h, _) in &self.selected {
            if let Some(a) = house(scene, h) {
                house_doors(scene, a, &mut out);
            }
        }
        let patches = &scene.world.patches.patches;
        let door = |d: usize| scene.door_polygons().find(|&(i, _)| i == d && scene.world.patches.door_enabled[i]).map(|(_, d)| d);
        // The patch's own zone unless it is playing, and its doors, by its element's draw (`0x4a8670..0x4a8701`).
        let patch = |k: usize, out: &mut Vec<Fill<'a>>| {
            let p = &patches[k];
            let after = p.sprite.map(|s| (s, false));
            let zone = scene.patch_zone(k).filter(|z| !p.opening && z.len() > 2);
            out.extend(zone.map(|poly| Fill { poly, colour: DOOR_FILL, after }));
            out.extend(p.doors.iter().filter_map(|&d| Some(Fill { poly: &door(usize::from(d))?.poly, colour: DOOR_FILL, after })));
        };
        match self.pointed {
            Pointed::Nothing => {}
            // `0x4da7a0`
            Pointed::Everything => {
                let doors = scene.door_polygons().filter(|&(i, d)| scene.world.patches.door_enabled[i] && !matches!(d.kind, 4 | 5));
                out.extend(doors.map(|(_, d)| Fill { poly: &d.poly, colour: DOOR_FILL, after: None }));
                (0..patches.len()).for_each(|k| patch(k, &mut out));
                let jumps = scene.nav.iter().flat_map(|n| n.jump_zone_polys()).filter(|p| p.len() > 2);
                out.extend(jumps.map(|poly| Fill { poly, colour: JUMP_FILL, after: None }));
            }
            Pointed::Door(i) => {
                let of = patches.iter().find(|p| p.doors.contains(&(i as u16)));
                if let Some(d) = door(i) {
                    // A house door stands for its house, which has no zone of its own to fill with a patch (`0x4d0ed1`).
                    if !matches!(d.kind, 1 | 2) {
                        out.push(Fill { poly: &d.poly, colour: DOOR_FILL, after: of.and_then(|p| p.sprite).map(|s| (s, true)) });
                    } else if of.is_none()
                        && let Some(nav) = &scene.nav
                        && let Some(li) = nav.door_links[i]
                    {
                        house_doors(scene, nav.links[li].b.area, &mut out);
                    }
                }
            }
            Pointed::Jump(z) => {
                let poly = scene.nav.iter().flat_map(|n| n.jump_zone_polys()).nth(z).filter(|p| p.len() > 2);
                out.extend(poly.map(|poly| Fill { poly, colour: JUMP_FILL, after: None }));
            }
            Pointed::Patch(k) => patch(k, &mut out),
        }
        out
    }
}

/// RGB and opacity of the fills: doors `0x60d0` at 0x60 / 256, jumps `0xa5ff50` at 0x40 / 256 (`0x57d260`) [bin].
const DOOR_FILL: [u8; 4] = [0, 0x60, 0xd0, 0x60];
const JUMP_FILL: [u8; 4] = [0xa5, 0xff, 0x50, 0x40];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill<'a> {
    pub poly: &'a [Point],
    pub colour: [u8; 4],
    /// Painted on this sprite right after it, even if it is hidden with `true`; else on the ground, under everything
    /// that is sorted.
    pub after: Option<(usize, bool)>,
}

/// What the pointer means on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pointed {
    #[default]
    Nothing,
    /// "Go behind house" is held: every door, patch and jump zone.
    Everything,
    /// `FARM` door.
    Door(usize),
    /// Jump zone.
    Jump(usize),
    Patch(usize),
}

/// The zone at `p` with no action armed. A door only when the cursor is not one for a character or thing in front of it
/// (`+0x4718`), a jump zone only when the first selected jumper can jump into it from where he stands (`0x4e2150`) [bin].
pub fn pointed(scene: &Scene, selected: &[usize], cursor: CursorKind, p: (f32, f32)) -> Pointed {
    use CursorKind::*;
    if let Some(k) = scene.patch_at(p) {
        return Pointed::Patch(k);
    }
    let Some(nav) = &scene.nav else { return Pointed::Nothing };
    let door = scene.door_at(p).and_then(|li| nav.door_of_link(li)).or_else(|| scene.locked_door_frame_at(p));
    if let Some(d) = door {
        let free = matches!(cursor, Default | Walk | Blocked | Melee | Climb | Door | Locked | PickLock | PickLockNo);
        return if free { Pointed::Door(d) } else { Pointed::Nothing };
    }
    let jumper = selected.iter().find(|&&h| scene.caps_of(h).jump);
    let area = jumper.and_then(|&h| scene.sprites.get(h)?.motion.as_deref()?.area);
    area.and_then(|a| nav.jump_zone_at(a, p)).map_or(Pointed::Nothing, Pointed::Jump)
}

/// Soldier `i` holds his guard up (action 0x4d).
fn on_guard(scene: &Scene, i: usize) -> bool {
    let s = &scene.sprites[i];
    s.anim == crate::actions::ids::PARRY_HOLD && !s.hidden
}

fn strike_flash(scene: &Scene, i: usize, tick: u64) -> Option<f32> {
    let since = tick.checked_sub(*scene.strike_flash.get(&i)?)?;
    fade(FLASH_TICKS.saturating_sub(since), FLASH_TICKS).filter(|_| !scene.sprites[i].hidden)
}

/// The house (nav area) sprite `i` is inside of.
fn house(scene: &Scene, i: usize) -> Option<usize> {
    scene.inside_building(i).then(|| scene.sprites[i].motion.as_deref()?.area)?
}

/// A body on the floor of a house shows while a hero is in there (`0x57ec6d`, `0x57ec80`) [bin].
fn body_in_visited_house(scene: &Scene, i: usize) -> bool {
    house(scene, i).is_some_and(|a| scene.actions.heroes.keys().any(|&h| house(scene, h) == Some(a)))
}

/// The active doors of the house `area` (`0x57eb80`) [bin].
fn house_doors<'a>(scene: &'a Scene, area: usize, out: &mut Vec<Fill<'a>>) {
    let Some(nav) = &scene.nav else { return };
    for &li in nav.areas.get(area).filter(|a| a.building.is_some()).into_iter().flat_map(|a| &a.links) {
        let door = nav.door_of_link(li).and_then(|d| scene.level.buildings.iter().flat_map(|b| &b.doors).nth(d));
        if let Some(door) = door.filter(|d| nav.links[li].trigger_active && d.poly.len() > 2) {
            out.push(Fill { poly: &door.poly, colour: DOOR_FILL, after: None });
        }
    }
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
    let aimed = || {
        // A `BOOM` target in range of the armed bow (`0x4dd7ee`); no other cursor outlines a thing: the draw of a bonus
        // or scroll does not read the flag its cursor sets (`0x4b2a11`, `0x4b2b60`) [bin].
        let t = scene.aim_target_at(crate::actions::Order::Shoot, p, tick).filter(|_| cursor == Target)?;
        scene.world.targets.targets[t].sprite
    };
    acts.then(|| crate::game::pick_character(scene, p, tick).or_else(aimed)).flatten()
}
