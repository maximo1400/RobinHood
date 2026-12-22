//! Carts (`TING`, `RHelementmobile.cpp`): drawing, `RAIL` motion, their `WOAW` sight geometry, boarding.

use crate::anim::{AnimTable, dir_from_vector};
use crate::formats::level::{Point, SightObstacle, point_in_poly};
use crate::formats::mission::{CartRecord, Mission};
use crate::formats::rhs::Rhs;
use crate::gamedata::GameData;
use crate::scene::{Sprite, SpriteKind};
use std::collections::HashMap;
use std::sync::Arc;

/// Fallback cart speed in screen pixels per 40 ms tick when the RAIL waypoint specifies none.
pub const DEFAULT_CART_SPEED: f32 = 5.0;
/// Click / board proximity radius around a cart's position.
pub const CART_HIT_RADIUS: f32 = 48.0;

/// One `FLIM` element attached to a cart, placed at `cart.pos + offset`.
#[derive(Debug, Clone)]
pub struct CartPart {
    pub sprite: usize,
    pub label: String,
    pub offset: (i16, i16),
}

/// A `RAIL` waypoint of a cart: its spot, the speed set there and the speed to reach by another waypoint.
#[derive(Debug, Clone, Copy)]
pub struct CartWaypoint {
    pub pos: (f32, f32),
    pub speed: Option<f32>,
    pub ramp: Option<(f32, u16)>,
}

/// One mobile cart from `.rhm` `TING`.
#[derive(Debug, Clone)]
pub struct Cart {
    pub index: usize,
    pub initial_pos: (f32, f32),
    pub pos: (f32, f32),
    pub facing: u8,
    pub path: u16,
    pub waypoints: Vec<CartWaypoint>,
    /// Next waypoint index to move toward along `waypoints`.
    pub next_wp: usize,
    pub speed: f32,
    /// Change of speed a tick (`+0x1a4`, 0 = steady) and the speed it ends at (`+0x1a0`).
    pub accel: f32,
    pub target_speed: f32,
    pub active: bool,
    pub moving: bool,
    pub anim_start: u64,
    pub parts: Vec<CartPart>,
    pub base_poly: Vec<Point>,
    pub base_obstacles: Vec<SightObstacle>,
    /// Hero sprite indices currently hidden inside / riding this cart.
    pub riders: Vec<usize>,
}

impl Cart {
    /// Translation from initial placement `(dx, dy)`.
    pub fn delta(&self) -> (f32, f32) {
        (
            self.pos.0 - self.initial_pos.0,
            self.pos.1 - self.initial_pos.1,
        )
    }

    /// Footprint polygon translated by [`Self::delta`].
    pub fn transformed_poly(&self) -> Vec<(f32, f32)> {
        let (dx, dy) = self.delta();
        self.base_poly
            .iter()
            .map(|&(x, y)| (x as f32 + dx, y as f32 + dy))
            .collect()
    }

    /// Nested `WOAW` sight obstacles translated by [`Self::delta`] so occlusion moves with the cart.
    pub fn transformed_obstacles(&self) -> Vec<SightObstacle> {
        let (dx, dy) = self.delta();
        self.base_obstacles
            .iter()
            .map(|o| SightObstacle {
                area: None,
                points: o
                    .points
                    .iter()
                    .map(|p| [p[0] + dx, p[1] + dy, p[2], p[3]])
                    .collect(),
                min: [o.min[0] + dx, o.min[1] + dy, o.min[2]],
                max: [o.max[0] + dx, o.max[1] + dy, o.max[2]],
                areas: o.areas.clone(),
                flags: o.flags,
            })
            .collect()
    }

    /// The codes of waypoint `i`, run where the cart stands (`0x4ac350`) [bin]: a ramp changes the speed evenly so that
    /// it is reached at the waypoint named, `(v1² - v0²) / 2d` a tick.
    fn run_waypoint(&mut self, i: usize) {
        let Some(&w) = self.waypoints.get(i) else { return };
        if let Some(s) = w.speed {
            self.speed = s;
        }
        if let Some((v1, by)) = w.ramp
            && let Some(at) = self.waypoints.get(by as usize)
        {
            self.target_speed = if v1 == 0.0 { 0.1 } else { v1 };
            let d = (at.pos.0 - self.pos.0).hypot(at.pos.1 - self.pos.1).max(1.0);
            self.accel = (self.target_speed + self.speed) * (self.target_speed - self.speed) / (2.0 * d);
        }
    }

    /// A waypoint of speed 0, the end of every shipped path, takes the cart off the map (`0x4ac468` → `0x4af1d0`) [bin].
    pub fn off_map(&self) -> bool {
        self.speed <= 0.0
    }

    /// Advance the cart along its `RAIL` path by one 40 ms tick.
    pub fn step(&mut self, tick: u64, sprites: &mut [Sprite]) {
        if !self.active || self.speed <= 0.0 || self.next_wp >= self.waypoints.len() {
            self.moving = false;
            self.sync_sprites(tick, sprites);
            return;
        }
        // `0x4ab720` [bin].
        if self.accel != 0.0 {
            self.speed += self.accel;
            if (self.speed - self.target_speed) * self.accel >= 0.0 {
                (self.speed, self.accel) = (self.target_speed, 0.0);
            }
        }
        let mut budget = self.speed;
        let mut moved = false;
        while budget > 1e-4 && self.next_wp < self.waypoints.len() && self.speed > 0.0 {
            let target = self.waypoints[self.next_wp].pos;
            let dx = target.0 - self.pos.0;
            let dy = target.1 - self.pos.1;
            let d = dx.hypot(dy);
            if d > 1e-3 {
                self.facing = dir_from_vector(dx, dy);
            }
            if d <= budget {
                self.pos = target;
                budget -= d;
                moved = true;
                self.run_waypoint(self.next_wp);
                self.next_wp += 1;
                if self.speed <= 0.0 {
                    break;
                }
            } else {
                self.pos = (
                    self.pos.0 + dx * (budget / d),
                    self.pos.1 + dy * (budget / d),
                );
                budget = 0.0;
                moved = true;
            }
        }
        if moved && !self.moving {
            self.anim_start = tick.saturating_sub(1);
        }
        self.moving = moved && self.speed > 0.0 && self.next_wp < self.waypoints.len();
        self.sync_sprites(tick, sprites);
        self.sync_riders(sprites);
    }

    /// `SetActorLocation` (#96, `0x5718d0`) only moves the position of the cart's mover (`[cart+0x50]+4`); the RAIL
    /// order goes on, so it rolls on from `pos` to its next waypoint (`0x4ab600`) [bin]. Parts and riders follow
    /// the cart at once.
    pub fn relocate(&mut self, pos: (f32, f32), sprites: &mut [Sprite]) {
        self.pos = pos;
        self.place_parts(sprites);
        self.sync_riders(sprites);
    }

    fn place_parts(&self, sprites: &mut [Sprite]) {
        let ipos = (self.pos.0.round() as i32, self.pos.1.round() as i32);
        for part in &self.parts {
            let Some(sp) = sprites.get_mut(part.sprite) else {
                continue;
            };
            sp.pos = ipos;
            sp.origin = (ipos.0 + part.offset.0 as i32, ipos.1 + part.offset.1 as i32);
            sp.sort_y = ipos.1;
        }
    }

    fn sync_sprites(&self, tick: u64, sprites: &mut [Sprite]) {
        self.place_parts(sprites);
        for part in &self.parts {
            let Some(sp) = sprites.get_mut(part.sprite) else {
                continue;
            };
            let obj = &sp.rhs.objects[sp.object];
            if let Some(g) = AnimTable::new(obj).group(obj, sp.anim, self.facing) {
                sp.group = g;
            }
            if self.moving {
                sp.anim_hold = false;
                sp.anim_start = self.anim_start;
            } else {
                // Keep frame 0 when stationary.
                sp.anim_hold = true;
                sp.anim_start = tick;
            }
        }
    }

    fn sync_riders(&self, sprites: &mut [Sprite]) {
        let ipos = (self.pos.0.round() as i32, self.pos.1.round() as i32);
        for &h in &self.riders {
            let Some(hs) = sprites.get_mut(h) else {
                continue;
            };
            hs.hidden = true;
            hs.pos = ipos;
            hs.sort_y = ipos.1;
            if let Some(m) = hs.motion.as_deref_mut() {
                m.pos = self.pos;
            }
        }
    }
}

/// Manages all `TING` carts of a mission.
#[derive(Debug, Clone, Default)]
pub struct CartSystem {
    pub carts: Vec<Cart>,
}

impl CartSystem {
    /// Spawn sprites for every `TING` cart in `mission.carts`.
    pub fn attach(
        gd: &GameData,
        mission: &Mission,
        sprites: &mut Vec<Sprite>,
        warnings: &mut Vec<String>,
    ) -> Self {
        let mut cache: HashMap<String, Option<Arc<Rhs>>> = HashMap::new();
        let mut carts = Vec::with_capacity(mission.carts.len());
        for (index, rec) in mission.carts.iter().enumerate() {
            let mut parts = Vec::new();
            for elem in &rec.elements {
                let key = elem.rhs.to_ascii_lowercase();
                let rhs = cache
                    .entry(key)
                    .or_insert_with(|| {
                        let p = gd.animation_path(&elem.rhs, mission.mode)?;
                        Rhs::load_shared(&p).ok()
                    })
                    .clone();
                let Some(rhs) = rhs else {
                    warnings.push(format!("missing cart animation {}.rhs", elem.rhs));
                    continue;
                };
                let Some(oi) = rhs.objects.iter().position(|o| o.name == elem.object) else {
                    warnings.push(format!("{}.rhs has no object {:?}", elem.rhs, elem.object));
                    continue;
                };
                if rhs.objects[oi].groups.is_empty() {
                    continue;
                }
                let ipos = (rec.pos.0 as i32, rec.pos.1 as i32);
                let si = sprites.len();
                let label = format!("cart#{index}:{}", elem.object);
                sprites.push(Sprite {
                    kind: SpriteKind::Cart,
                    label: label.clone(),
                    rhs: rhs.clone(),
                    object: oi,
                    group: 0,
                    pos: ipos,
                    origin: (ipos.0 + elem.x as i32, ipos.1 + elem.y as i32),
                    sort_y: ipos.1,
                    anim: rhs.objects[oi].groups[0].anim_id,
                    walk: None,
                    hidden: false,
                    anim_start: 0,
                    anim_hold: true,
                    motion: None,
                });
                parts.push(CartPart {
                    sprite: si,
                    label,
                    offset: (elem.x, elem.y),
                });
            }
            carts.push(build_cart(index, rec, mission, parts));
        }
        Self { carts }
    }

    /// Re-bind `CartPart::sprite` indices after `Scene::sprites` is sorted by `sort_y`.
    pub fn rebind_sprites(&mut self, sprites: &[Sprite]) {
        let mut used = vec![false; sprites.len()];
        for c in &mut self.carts {
            for part in &mut c.parts {
                if let Some(i) = sprites.iter().enumerate().position(|(i, sp)| {
                    !used[i] && sp.kind == SpriteKind::Cart && sp.label == part.label
                }) {
                    used[i] = true;
                    part.sprite = i;
                }
            }
        }
    }

    pub fn set_cart_active(&mut self, cart_idx: usize, active: bool) -> bool {
        let Some(c) = self.carts.get_mut(cart_idx) else {
            return false;
        };
        c.active = active;
        true
    }

    pub fn step(&mut self, tick: u64, sprites: &mut [Sprite]) {
        for c in &mut self.carts {
            c.step(tick, sprites);
        }
    }

    /// Cart whose rendered component covers `p`; footprint proximity is a fallback for interaction.
    pub fn cart_at(
        &self,
        p: (f32, f32),
        sprites: &[Sprite],
        frame_sizes: &[(u16, u16)],
        tick: u64,
    ) -> Option<usize> {
        let visible_hit = self
            .carts
            .iter()
            .flat_map(|c| {
                c.parts.iter().filter_map(move |part| {
                    let sp = sprites.get(part.sprite)?;
                    (!sp.hidden
                        && crate::scene::sprite_contains_point(
                            sp,
                            frame_sizes,
                            p,
                            tick,
                            crate::scene::PICK_TOLERANCE,
                        ))
                    .then_some((sp.sort_y_at(tick), part.sprite, c.index))
                })
            })
            .max_by_key(|&(depth, sprite, _)| (depth, sprite))
            .map(|(_, _, cart)| cart);
        visible_hit.or_else(|| {
            self.carts.iter().position(|c| {
                if c.parts.iter().any(|part| sprites[part.sprite].hidden) {
                    return false;
                }
                let poly = c.transformed_poly();
                let in_poly = poly.len() >= 3 && crate::ai::perception::point_in_poly(p, &poly);
                in_poly || (p.0 - c.pos.0).hypot(p.1 - c.pos.1) <= CART_HIT_RADIUS
            })
        })
    }

    /// Hide/board a hero inside `cart_idx` if within reach (`CART_HIT_RADIUS * 1.5`).
    pub fn board_cart(&mut self, cart_idx: usize, hero: usize, sprites: &mut [Sprite]) -> bool {
        let Some(c) = self.carts.get_mut(cart_idx) else {
            return false;
        };
        let Some(hs) = sprites.get(hero) else {
            return false;
        };
        let hpos = hs
            .motion
            .as_deref()
            .map_or((hs.pos.0 as f32, hs.pos.1 as f32), |m| m.pos);
        if (hpos.0 - c.pos.0).hypot(hpos.1 - c.pos.1) > CART_HIT_RADIUS * 1.5 {
            return false;
        }
        if !c.riders.contains(&hero) {
            c.riders.push(hero);
        }
        c.sync_riders(sprites);
        true
    }

    /// Disembark a hero riding `cart_idx` beside the cart's current position.
    pub fn disembark_cart(&mut self, cart_idx: usize, hero: usize, sprites: &mut [Sprite]) -> bool {
        let Some(c) = self.carts.get_mut(cart_idx) else {
            return false;
        };
        let Some(pos_in_riders) = c.riders.iter().position(|&r| r == hero) else {
            return false;
        };
        c.riders.remove(pos_in_riders);
        if let Some(hs) = sprites.get_mut(hero) {
            hs.hidden = false;
            let drop = (c.pos.0 + 24.0, c.pos.1 + 12.0);
            hs.pos = (drop.0.round() as i32, drop.1.round() as i32);
            hs.sort_y = hs.pos.1;
            if let Some(m) = hs.motion.as_deref_mut() {
                m.pos = drop;
            }
        }
        true
    }

    /// All transformed nested `WOAW` sight obstacles currently carried by all carts.
    pub fn sight_obstacles(&self) -> Vec<SightObstacle> {
        self.carts
            .iter()
            .flat_map(Cart::transformed_obstacles)
            .collect()
    }
}

fn build_cart(index: usize, rec: &CartRecord, mission: &Mission, parts: Vec<CartPart>) -> Cart {
    let initial_pos = (rec.pos.0 as f32, rec.pos.1 as f32);
    let waypoints: Vec<CartWaypoint> = mission
        .paths
        .get(rec.path as usize)
        .map(|p| {
            p.iter()
                .map(|w| CartWaypoint { pos: (w.x as f32, w.y as f32), speed: w.cart_speed, ramp: w.cart_ramp })
                .collect()
        })
        .unwrap_or_default();
    let start_idx = (rec.path_start as usize).min(waypoints.len().saturating_sub(1));
    let next_wp = if waypoints.len() > start_idx + 1 {
        start_idx + 1
    } else {
        start_idx
    };
    let facing = waypoints
        .get(next_wp)
        .map(|w| dir_from_vector(w.pos.0 - initial_pos.0, w.pos.1 - initial_pos.1))
        .unwrap_or(0);
    let _ = point_in_poly; // keep imported helper available if needed
    let mut cart = Cart {
        index,
        initial_pos,
        pos: initial_pos,
        facing,
        path: rec.path,
        waypoints,
        next_wp,
        speed: DEFAULT_CART_SPEED,
        accel: 0.0,
        target_speed: 0.0,
        active: true,
        moving: false,
        anim_start: 0,
        parts,
        base_poly: rec.poly.clone(),
        base_obstacles: rec.sight_obstacles.clone(),
        riders: Vec::new(),
    };
    cart.run_waypoint(start_idx);
    cart.moving = cart.speed > 0.0 && next_wp < cart.waypoints.len();
    cart
}
