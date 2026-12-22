//! Background patches and gates (`TUPO` / `POUF`, `0x54eea0`): toggling draw state, `FACE` occlusion cells, `WOAW`
//! sight obstacles and `FARM` doors. Natives: #4/#5/#11/#12, #144–#146, #182–#189, #191, #244, #254, #263.

use crate::formats::level::{Level, Patch};
use crate::formats::mission::Mission;
use crate::nav::NavMesh;
use crate::scene::{Sprite, SpriteKind};
use std::collections::HashMap;

/// Runtime state for one `TUPO` or `POUF` patch.
#[derive(Debug, Clone)]
pub struct PatchState {
    pub index: usize,
    pub name: String,
    pub pos: (i16, i16),
    pub sprite: Option<usize>,
    /// `flags[0] != 0`: a second `ActivatePatch` toggles it off again (`0x54f011`, `0x550174`) [C].
    pub repeatable: bool,
    /// `IsPatchActive` (#144): changes only when an activation completes (`0x550070`) or on `DeactivatePatch`.
    pub active: bool,
    pub anim_active: bool,
    /// `patch+0xc`, set by `SetPatchFlagC` (#254) and saved: the pointer shows the barred door over the zone [bin].
    pub flag_c: bool,
    /// True when the patch's `.rhs` object has distinct inactive (`g0`) and active (`g1`) groups.
    pub multi_group: bool,
    /// Anim bytes (`patch+8/+9/+10`): group 148 while inactive, 149 on activation, 150 once active. Set exactly
    /// when the `.rhs` object has the group.
    pub anim_flags: [bool; 3],
    /// `flags[1]` (`patch+7`): once open, the last frame of 149 is painted into the backdrop (`0x54fc40(1)`) and
    /// wiped on deactivation [bin].
    pub bakes: bool,
    /// `patch+0xb`: group 149 is playing, forwards while `!active`, backwards while `active`; its end flips
    /// `active` (`0x4aa2f0` → `0x550070`) [bin].
    pub opening: bool,
    pub activated_at: u64,
    pub cells_on: Vec<(u16, u16)>,
    pub obs_on: Vec<u16>,
    pub cells_off: Vec<(u16, u16)>,
    pub obs_off: Vec<u16>,
    pub doors: Vec<u16>,
    /// Passing one of `doors` activates it ([`Patch::by_door`]).
    pub by_door: bool,
    /// `(flat walk area, bit pair)` of the walking holes it switches ([`Patch::hole`]).
    pub hole: Option<(u16, u32)>,
    /// Layer and outline of the ground that sets it off when a PC steps in; empty for most.
    pub zone: (u16, Vec<(f32, f32)>),
}

/// Manages all `TUPO` (level) + `POUF` (mission) patches and `FARM` gate/door open states.
#[derive(Debug, Clone, Default)]
pub struct PatchSystem {
    pub patches: Vec<PatchState>,
    /// Enabled flag per `Level::masks` entry.
    pub mask_enabled: Vec<bool>,
    /// Enabled flag per `Level::obstacles` (`WOAW`) entry.
    pub obstacle_enabled: Vec<bool>,
    /// Trigger activation per flat `FARM` door (`GetGate`, #191), mirrored to `Link::trigger_active`.
    pub door_enabled: Vec<bool>,
    /// Current lock flags `[+0x8c, +0x8d, +0x8e, +0x8f]` per flat `FARM` door.
    pub door_flags: Vec<[bool; 4]>,
    /// Alternate lock flags `+0x90..+0x93`, swapped with `door_flags` when an owning patch toggles (`0x51b660`).
    door_alt_flags: Vec<[bool; 4]>,
    /// Maps `(mask.layer, per_layer_mask_index)` -> global index in `Level::masks`.
    layer_masks: HashMap<(u16, u16), usize>,
    /// Walking holes that closed this tick, with their nav area: whoever stands in one is crushed (`0x4d2a53`) [bin].
    pub crushing: Vec<(usize, Vec<(f32, f32)>)>,
}

impl PatchSystem {
    /// Build from `level.patches` then `mission.patches`, bind to `sprites` and apply the initial states.
    pub fn attach(
        level: &Level,
        mission: &Mission,
        sprites: &mut [Sprite],
        nav: Option<&mut NavMesh>,
    ) -> Self {
        let mut layer_counts: HashMap<u16, u16> = HashMap::new();
        let mut layer_masks = HashMap::new();
        for (gi, m) in level.masks.iter().enumerate() {
            let local = layer_counts.entry(m.layer).or_insert(0);
            layer_masks.insert((m.layer, *local), gi);
            *local += 1;
        }
        let door_flags: Vec<[bool; 4]> = level
            .buildings
            .iter()
            .flat_map(|b| b.doors.iter().map(|d| d.flags))
            .collect();
        let door_alt_flags: Vec<[bool; 4]> = level
            .buildings
            .iter()
            .flat_map(|b| b.doors.iter().map(|d| d.unknown.map(|u| u != 0)))
            .collect();
        let door_count = door_flags.len();
        let mut sys = Self {
            patches: Vec::with_capacity(level.patches.len() + mission.patches.len()),
            mask_enabled: vec![true; level.masks.len()],
            obstacle_enabled: vec![true; level.obstacles.len()],
            door_enabled: vec![true; door_count],
            door_flags,
            door_alt_flags,
            layer_masks,
            crushing: Vec::new(),
        };
        for (i, p) in level.patches.iter().chain(&mission.patches).enumerate() {
            // Constructor `0x54ec14` clears `[patch+0]` for every patch: all start inactive [C].
            sys.patches.push(PatchState {
                index: i,
                name: p.element.object.clone(),
                pos: (p.element.x, p.element.y),
                sprite: None,
                repeatable: patch_repeatable(p),
                active: false,
                anim_active: true,
                flag_c: false,
                multi_group: false,
                anim_flags: p.anim.map(|a| a != 0),
                bakes: p.flags[1] != 0,
                opening: false,
                activated_at: 0,
                cells_on: p.cells_on.clone(),
                obs_on: p.obs_on.clone(),
                cells_off: p.cells_off.clone(),
                obs_off: p.obs_off.clone(),
                doors: p.doors.clone(),
                by_door: p.by_door,
                hole: p.hole.map(|(area, _, n)| (area, n)),
                zone: (p.zone_to.1, p.polys[4].iter().map(|q| (q.0 as f32, q.1 as f32)).collect()),
            });
        }
        sys.rebind_sprites(sprites);
        // Patches never disable their doors, they only swap lock flags (`0x54fe10` → `0x51b660`).
        sys.sync_all(sprites, nav);
        sys
    }

    /// Re-bind `PatchState::sprite` indices after `Scene::sprites` is sorted by `sort_y`.
    pub fn rebind_sprites(&mut self, sprites: &[Sprite]) {
        let mut used = vec![false; sprites.len()];
        for p in &mut self.patches {
            let pos = (p.pos.0 as i32, p.pos.1 as i32);
            p.sprite = sprites.iter().enumerate().position(|(i, sp)| {
                !used[i] && sp.kind == SpriteKind::Patch && sp.pos == pos && sp.label == p.name
            });
            if let Some(si) = p.sprite {
                used[si] = true;
                p.multi_group = sprites[si].object().groups.len() >= 2;
            }
        }
    }

    /// Script switch (`WorldOp::Patch`, #263): `true` = `ActivatePatch` on an inactive patch (may animate first),
    /// `false` = `DeactivatePatch`, immediate. `false` returned for a bad index.
    pub fn set_patch_active(
        &mut self,
        patch_idx: usize,
        active: bool,
        tick: u64,
        sprites: &mut [Sprite],
        nav: Option<&mut NavMesh>,
    ) -> bool {
        let Some(p) = self.patches.get(patch_idx) else {
            return false;
        };
        if active {
            if !p.active && !p.opening {
                self.activate_patch(patch_idx, tick, sprites, nav);
            }
        } else {
            self.deactivate_patch(patch_idx, tick, sprites, nav);
        }
        true
    }

    /// `a1` set [bin] and the object really has group 149 [eng].
    fn animates(p: &PatchState) -> bool {
        p.anim_flags[1] && p.multi_group && p.sprite.is_some()
    }

    /// `ActivatePatch` (#145, `0x550150`) [bin]:
    /// - an activation still animating is completed first (`0x550158`);
    /// - inactive: with `a1`, play 149 and set `+0xb`; `active`, doors and lists change only when it ends
    /// ([`Self::step`]); without `a1`, switch on at once;
    /// - active and one-shot: ignored (`0x550179`);
    /// - active and repeatable: wipe the bake, then play 149 backwards, or switch off at once.
    /// Returns `active` after the call, `None` for a bad index.
    pub fn activate_patch(
        &mut self,
        patch_idx: usize,
        tick: u64,
        sprites: &mut [Sprite],
        mut nav: Option<&mut NavMesh>,
    ) -> Option<bool> {
        let p = self.patches.get(patch_idx)?;
        if p.opening {
            self.finish_patch(patch_idx, tick, sprites, nav.as_deref_mut());
        }
        let p = &self.patches[patch_idx];
        if p.active && !p.repeatable {
            return Some(true);
        }
        if Self::animates(p) {
            let p = &mut self.patches[patch_idx];
            p.opening = true;
            p.activated_at = tick;
            self.apply_sprite(patch_idx, sprites);
        } else {
            self.finish_patch(patch_idx, tick, sprites, nav);
        }
        Some(self.patches[patch_idx].active)
    }

    /// `DeactivatePatch` (#146, `0x550220`) [bin]: wipe the bake, swap the doors back unless animating, clear
    /// `active` and `+0xb`, show 148 or hide, restore the inactive lists. So cancelling an opening leaves the
    /// doors alone, cancelling a close leaves them swapped.
    pub fn deactivate_patch(
        &mut self,
        patch_idx: usize,
        _tick: u64,
        sprites: &mut [Sprite],
        nav: Option<&mut NavMesh>,
    ) -> bool {
        let Some(p) = self.patches.get_mut(patch_idx) else {
            return false;
        };
        let swap = p.active && !p.opening;
        p.active = false;
        p.opening = false;
        let mut nav = nav;
        self.switch_hole(patch_idx, nav.as_deref_mut(), false);
        if swap {
            self.swap_doors(patch_idx, nav);
        }
        self.recompute_masks_and_obstacles();
        self.apply_sprite(patch_idx, sprites);
        true
    }

    /// `0x550070` [bin], the end of an activation: swap the lock flags, then switch an inactive patch on (bake,
    /// lists, 150 or hidden) or an active repeatable one off (148 or hidden).
    fn finish_patch(&mut self, patch_idx: usize, tick: u64, sprites: &mut [Sprite], nav: Option<&mut NavMesh>) {
        let p = &mut self.patches[patch_idx];
        let animated = p.opening;
        p.opening = false;
        if !p.active {
            p.active = true;
            // A forward 149, also one cut short (`0x550158`), counts as played; 150 / the baked frame follow it.
            let len = p.sprite.and_then(|si| sprites.get(si)).and_then(|sp| sp.object().groups.get(1)).map_or(0, crate::anim::group_ticks);
            p.activated_at = if animated { p.activated_at.min(tick.saturating_sub(len)) } else { tick };
        } else if p.repeatable {
            p.active = false;
        }
        let mut nav = nav;
        self.switch_hole(patch_idx, nav.as_deref_mut(), true);
        self.swap_doors(patch_idx, nav);
        self.recompute_masks_and_obstacles();
        self.apply_sprite(patch_idx, sprites);
    }

    /// Opens and closes the patch's walking holes after `active` changed (`0x54fe50`); the end of an activation
    /// crushes who stands in one that closes, `DeactivatePatch` and a load do not [bin].
    fn switch_hole(&mut self, patch_idx: usize, nav: Option<&mut NavMesh>, crush: bool) {
        let p = &self.patches[patch_idx];
        if let (Some((area, n)), Some(nav)) = (p.hole, nav)
            && let Some((area, closed)) = nav.switch_hole(area, n, p.active)
            && crush
        {
            self.crushing.extend(closed.into_iter().map(|h| (area, h)));
        }
    }

    /// The walk areas of a loaded game follow the patches' states.
    pub fn sync_holes(&mut self, nav: &mut NavMesh) {
        for i in 0..self.patches.len() {
            self.switch_hole(i, Some(nav), false);
        }
    }

    /// The patches a PC on `layer` sets off by walking from `from` to `to`: he stepped into the zone. Stepping out
    /// again only matters to a repeatable patch, and none with a zone is (`0x46cd7a..0x46cda4`) [bin + data].
    pub fn stepped_on(&self, layer: u16, from: (f32, f32), to: (f32, f32)) -> Vec<usize> {
        let inside = |p: &PatchState, q| p.zone.0 == layer && !p.zone.1.is_empty() && crate::nav::in_poly(&p.zone.1, q);
        self.patches.iter().filter(|p| !p.active && inside(p, to) && !inside(p, from)).map(|p| p.index).collect()
    }

    /// The patch a man sets off by passing door `door` (`door+0xb0`).
    pub fn patch_of_door(&self, door: usize) -> Option<usize> {
        self.patches.iter().rposition(|p| p.by_door && p.doors.iter().any(|&d| d as usize == door))
    }

    /// Swap `+0x8c..+0x8f` with `+0x90..+0x93` on each door (`0x54fe10`) [bin].
    fn swap_doors(&mut self, patch_idx: usize, mut nav: Option<&mut NavMesh>) {
        let doors = self.patches[patch_idx].doors.clone();
        for d in doors {
            let di = d as usize;
            if di < self.door_flags.len() && di < self.door_alt_flags.len() {
                std::mem::swap(&mut self.door_flags[di], &mut self.door_alt_flags[di]);
            }
            if let (Some(n), Some(&flags)) = (&mut nav, self.door_flags.get(di)) {
                n.set_door_flags(di, flags);
            }
        }
    }

    /// Element tick (`0x4aa2f0`): once 149 has played (mode `0xd` = backwards) with `+0xb` set, finish [bin].
    pub fn step(&mut self, tick: u64, sprites: &mut [Sprite], mut nav: Option<&mut NavMesh>) {
        for i in 0..self.patches.len() {
            let p = &self.patches[i];
            if !p.opening {
                continue;
            }
            let done = p.sprite.and_then(|si| sprites.get(si)).and_then(|sp| sp.object().groups.get(1)).is_none_or(|g| {
                tick >= p.activated_at + crate::anim::group_ticks(g)
            });
            if done {
                self.finish_patch(i, tick, sprites, nav.as_deref_mut());
            }
        }
    }

    /// Open and baked: drawn before every sorted sprite, so characters pass over it.
    pub fn is_baked(&self, patch_idx: usize) -> bool {
        self.patches.get(patch_idx).is_some_and(|p| {
            p.multi_group && p.active && !p.opening && p.anim_active && p.bakes && p.anim_flags[1] && !p.anim_flags[2]
        })
    }

    /// Sprites of the baked patches ([`Self::is_baked`]).
    pub fn baked_sprites(&self) -> Vec<usize> {
        (0..self.patches.len()).filter(|&i| self.is_baked(i)).filter_map(|i| self.patches[i].sprite).collect()
    }

    /// Toggle whether a patch's sprite animation is visible (`SetPatchAnimationActive`, #244).
    pub fn set_patch_anim_active(
        &mut self,
        patch_idx: usize,
        anim_active: bool,
        sprites: &mut [Sprite],
    ) -> bool {
        let Some(p) = self.patches.get_mut(patch_idx) else {
            return false;
        };
        p.anim_active = anim_active;
        self.apply_sprite(patch_idx, sprites);
        true
    }

    /// Set `patch+0xc` flag (`SetPatchFlagC`, #254).
    pub fn set_patch_flag_c(&mut self, patch_idx: usize, value: bool) -> bool {
        let Some(p) = self.patches.get_mut(patch_idx) else {
            return false;
        };
        p.flag_c = value;
        true
    }

    /// `SetDoorActivation` (#191, `0x5787f0`) only toggles the door's trigger sector, so it drops out of the mouse
    /// pick; routes and traversal (`0x51abe0`) ignore it [obs].
    pub fn set_gate_open(
        &mut self,
        gate_idx: usize,
        open: bool,
        nav: Option<&mut NavMesh>,
    ) -> bool {
        let Some(slot) = self.door_enabled.get_mut(gate_idx) else {
            return false;
        };
        *slot = open;
        if let Some(n) = nav {
            n.set_door_trigger(gate_idx, open);
        }
        true
    }

    /// Lock flag `slot`: 0 PC (+0x8c), 1 soldier, 2 civilian, 3 lockpickable (`SetGateFlag8c..8f`).
    pub fn set_gate_flag(
        &mut self,
        gate_idx: usize,
        slot: usize,
        value: bool,
        nav: Option<&mut NavMesh>,
    ) -> bool {
        if slot >= 4 {
            return false;
        }
        let Some(flags) = self.door_flags.get_mut(gate_idx) else {
            return false;
        };
        flags[slot] = value;
        if let Some(n) = nav {
            n.set_door_flag(gate_idx, slot, value);
        }
        true
    }

    /// Replace all four lock flags `[+0x8c, +0x8d, +0x8e, +0x8f]` on a `FARM` gate/door.
    pub fn set_gate_flags(
        &mut self,
        gate_idx: usize,
        flags: [bool; 4],
        nav: Option<&mut NavMesh>,
    ) -> bool {
        let Some(dst) = self.door_flags.get_mut(gate_idx) else {
            return false;
        };
        *dst = flags;
        if let Some(n) = nav {
            n.set_door_flags(gate_idx, flags);
        }
        true
    }

    /// `UNLOCK` cheat [eng]: clear every lock flag, also in the alternate sets; switched-off triggers stay off.
    /// Returns the number of doors that had a lock.
    pub fn unlock_all(&mut self, mut nav: Option<&mut NavMesh>) -> usize {
        let mut n = 0;
        for di in 0..self.door_flags.len() {
            let flags = self.door_flags[di];
            if flags[..3].iter().any(|&f| f) {
                n += 1;
            }
            for slot in 0..4 {
                if flags[slot] {
                    self.set_gate_flag(di, slot, false, nav.as_deref_mut());
                }
            }
        }
        for f in &mut self.door_alt_flags {
            *f = [false; 4];
        }
        // Belt and braces: a nav door whose flags were set without a gate entry.
        if let Some(nav) = nav {
            for link in &mut nav.links {
                if link.door_flags[..3].iter().any(|&f| f) {
                    link.door_flags = [false; 4];
                    link.door_active = true;
                }
            }
        }
        n
    }

    /// Read one lock flag (`0..4`) on a `FARM` gate/door.
    pub fn gate_flag(&self, gate_idx: usize, slot: usize) -> bool {
        self.door_flags
            .get(gate_idx)
            .and_then(|f| f.get(slot))
            .copied()
            .unwrap_or(false)
    }

    pub fn is_patch_active(&self, patch_idx: usize) -> bool {
        self.patches.get(patch_idx).is_some_and(|p| p.active)
    }

    pub fn is_gate_open(&self, gate_idx: usize) -> bool {
        self.door_enabled.get(gate_idx).copied().unwrap_or(false)
    }

    pub fn is_mask_enabled(&self, mask_idx: usize) -> bool {
        self.mask_enabled.get(mask_idx).copied().unwrap_or(true)
    }

    pub fn is_obstacle_enabled(&self, obs_idx: usize) -> bool {
        self.obstacle_enabled.get(obs_idx).copied().unwrap_or(true)
    }

    /// Read alternate lock flags `[+0x90..+0x93]` swapped on patch toggles (for save determinism).
    pub fn door_alt_flags(&self) -> &[[bool; 4]] {
        &self.door_alt_flags
    }

    /// Restore alternate lock flags `[+0x90..+0x93]` from a mission save.
    pub fn set_door_alt_flags(&mut self, flags: Vec<[bool; 4]>) {
        self.door_alt_flags = flags;
    }

    /// Apply current patch/door states to `sprites`, `mask_enabled`, `obstacle_enabled`, and `nav`.
    pub fn sync_all(&mut self, sprites: &mut [Sprite], nav: Option<&mut NavMesh>) {
        self.recompute_masks_and_obstacles();
        for i in 0..self.patches.len() {
            self.apply_sprite(i, sprites);
        }
        if let Some(n) = nav {
            for (d, &flags) in self.door_flags.iter().enumerate() {
                n.set_door_flags(d, flags);
            }
            for (d, &on) in self.door_enabled.iter().enumerate() {
                n.set_door_trigger(d, on);
            }
        }
    }

    /// `0x54fe50(on)`: the first FACE / WOAW lists are enabled while the patch is inactive, the second while
    /// active [bin].
    fn recompute_masks_and_obstacles(&mut self) {
        self.mask_enabled.fill(true);
        self.obstacle_enabled.fill(true);
        for p in &self.patches {
            let (enable_cells, disable_cells) = if p.active {
                (&p.cells_off, &p.cells_on)
            } else {
                (&p.cells_on, &p.cells_off)
            };
            for &cell in enable_cells {
                if let Some(&mi) = self.layer_masks.get(&cell) {
                    self.mask_enabled[mi] = true;
                }
            }
            for &cell in disable_cells {
                if let Some(&mi) = self.layer_masks.get(&cell) {
                    self.mask_enabled[mi] = false;
                }
            }
            let (enable_obs, disable_obs) = if p.active {
                (&p.obs_off, &p.obs_on)
            } else {
                (&p.obs_on, &p.obs_off)
            };
            for &obs in enable_obs {
                if let Some(slot) = self.obstacle_enabled.get_mut(obs as usize) {
                    *slot = true;
                }
            }
            for &obs in disable_obs {
                if let Some(slot) = self.obstacle_enabled.get_mut(obs as usize) {
                    *slot = false;
                }
            }
        }
    }

    fn apply_sprite(&self, patch_idx: usize, sprites: &mut [Sprite]) {
        let p = &self.patches[patch_idx];
        let Some(si) = p.sprite else { return };
        let Some(sp) = sprites.get_mut(si) else {
            return;
        };
        if !p.anim_active {
            sp.hidden = true;
            return;
        }
        if p.multi_group {
            // Inactive 148, opening 149 once, open 150 (looped, mode 0 at `0x4aa314`) or hidden [bin]; a baked patch keeps the end
            // frame of 149 ([`Self::is_baked`]).
            let obj = &sp.rhs.objects[sp.object];
            // A closing patch plays 149 backwards (`0x5501ae`) [bin]; no reverse playback here, so group 148 shows
            // [eng].
            let (group, start, hold) = if p.opening && !p.active {
                (Some(1), p.activated_at, true)
            } else if !p.active || p.opening {
                (Some(0).filter(|_| p.anim_flags[0]), 0, false)
            } else if p.anim_flags[2] {
                let opened = p.activated_at
                    + if p.anim_flags[1] { obj.groups.get(1).map_or(0, crate::anim::group_ticks) } else { 0 };
                (Some(2), opened, false)
            } else if p.bakes && p.anim_flags[1] {
                (Some(1), p.activated_at, true)
            } else {
                (None, 0, false)
            };
            match group.and_then(|g| obj.groups.get(g).map(|grp| (g, grp))) {
                Some((g, grp)) => {
                    sp.hidden = false;
                    sp.group = g;
                    sp.anim = grp.anim_id;
                    sp.anim_hold = hold && grp.frames.len() > 1;
                    sp.anim_start = start;
                }
                None => sp.hidden = true,
            }
        } else {
            // Single-group patches (`[1, 0, 0]`) are the closed state: drawn while inactive, hidden once activated
            // (`0x54eea0`, `0x550150`) [bin].
            sp.hidden = p.active;
            sp.group = 0;
            sp.anim_hold = false;
            sp.anim_start = if p.active { p.activated_at } else { 0 };
        }
    }
}

/// `flags[0] != 0`; every patch starts inactive (`0x54ec14`).
pub fn patch_repeatable(p: &Patch) -> bool {
    p.flags[0] != 0
}

/// State after `ActivatePatch` (`0x550150`) once any animation has played.
pub fn activate_result(active: bool, repeatable: bool) -> bool {
    !active || !repeatable
}

/// The patch plays its activation group 149 before switching (`a1`, `patch+9`, `0x550186`).
pub fn patch_animates(p: &Patch) -> bool {
    p.anim[1] != 0
}
