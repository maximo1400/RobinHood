//! Background patches and gates (`TUPO` / `POUF`, `FUN_0054eea0`):
//! toggling draw state, `FACE` occlusion cells, `WOAW` sight obstacles, and `FARM` doors.
//!
//! Script native ids involved (`notes/natives.json`, `engine/src/script/host.rs`):
//! - `#4 GetGate`, `#5 GetPatch`, `#11 GetGateIndex`, `#12 GetPatchIndex`
//! - `#144 IsPatchActive`, `#145 ActivatePatch`, `#146 DeactivatePatch`
//! - `#182..#189 Get/SetGateFlag8c/8f/8e/8d`, `#191 SetDoorActivation`
//! - `#244 SetPatchAnimationActive`, `#254 SetPatchFlagC` (stored + saved; no reader, see
//!   [`PatchState::flag_c`]), `#263 LinkTargetToPatch` (`script/runtime.rs`)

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
    /// `TUPO`/`POUF` `flags[0] != 0`: a second `ActivatePatch` toggles the patch off again.
    /// `Game.exe` loader `0x54f011..0x54f027` stores the inverse (`[patch+1] = flags[0] == 0`,
    /// a one-shot guard tested by `ActivatePatch` at `0x550174`) **[C]**.
    pub repeatable: bool,
    /// `patch+0` (`IsPatchActive`, #144): set / cleared only when an activation completes
    /// (`FUN_00550070`) or by `DeactivatePatch`; stays unchanged while group 149 plays.
    pub active: bool,
    pub anim_active: bool,
    /// `patch+0xc`, set only by `SetPatchFlagC` (#254, `FUN_0057ba50`; H04 patch 0 on then off, S02
    /// patch 5 on), cleared by the constructor (`0x54ec2c`) and saved by the serializer
    /// (`FUN_0054f870`, file version >= 0x13). A scan of every byte read at displacement `+0xc`
    /// found no other reader: no gameplay effect in the shipped binary **[bin]** (static scan;
    /// an indirect read cannot be excluded [unk]).
    pub flag_c: bool,
    /// True when the patch's `.rhs` object has distinct inactive (`g0`) and active (`g1`) groups.
    pub multi_group: bool,
    /// `TUPO`/`POUF` anim bytes `[a0, a1, a2]` (`patch+8/+9/+10`, `FUN_0054eea0`): the patch draws
    /// group 148 while inactive, plays 149 on activation and draws 150 once active. In the shipped
    /// data `a[i] != 0` exactly when the `.rhs` object has group `148 + i`.
    pub anim_flags: [bool; 3],
    /// `TUPO`/`POUF` `flags[1]` (`patch+7`, read after the repeat flag by `FUN_0054eea0`, which then
    /// calls `FUN_004aa0a0`): once open, the last frame of group 149 is painted into the backdrop
    /// (`FUN_00550070` → `FUN_0054fc40(1)`: `SetAnimation(0x95)`, seek to the end, draw with
    /// `FUN_004a9990`) and wiped again on deactivation (`FUN_0054fc40(0)` → `FUN_004a9df0`) [bin].
    /// Set on every 2-group drawbridge, gate, hole, hidden archer and hiding place but one.
    pub bakes: bool,
    /// `patch+0xb`: group 149 is playing between an `ActivatePatch` call and the state change —
    /// forwards while `!active` (opening), backwards while `active` (a repeatable patch closing).
    /// `FUN_004aa2f0` (the patch element's tick) waits for it to end (`FUN_005b7f60(..) == 3`),
    /// then calls `FUN_00550070`, which flips `active` **[bin]**. See [`PatchSystem::activate_patch`].
    pub opening: bool,
    pub activated_at: u64,
    pub cells_on: Vec<(u16, u16)>,
    pub obs_on: Vec<u16>,
    pub cells_off: Vec<(u16, u16)>,
    pub obs_off: Vec<u16>,
    pub doors: Vec<u16>,
}

/// Manages all `TUPO` (level) + `POUF` (mission) patches and `FARM` gate/door open states.
#[derive(Debug, Clone, Default)]
pub struct PatchSystem {
    pub patches: Vec<PatchState>,
    /// Enabled flag per `Level::masks` entry.
    pub mask_enabled: Vec<bool>,
    /// Enabled flag per `Level::obstacles` (`WOAW`) entry.
    pub obstacle_enabled: Vec<bool>,
    /// Door trigger activation per flat `FARM` door (`GetGate(i)`, `SetDoorActivation` #191),
    /// mirrored into `NavMesh` as `Link::trigger_active`: see [`Self::set_gate_open`].
    pub door_enabled: Vec<bool>,
    /// Current lock flags `[+0x8c, +0x8d, +0x8e, +0x8f]` per flat `FARM` door.
    pub door_flags: Vec<[bool; 4]>,
    /// Alternate lock flags `[+0x90, +0x91, +0x92, +0x93]` swapped with `door_flags` by
    /// `FUN_0051b660` when an owning `TUPO`/`POUF` patch toggles.
    door_alt_flags: Vec<[bool; 4]>,
    /// Maps `(mask.layer, per_layer_mask_index)` -> global index in `Level::masks`.
    layer_masks: HashMap<(u16, u16), usize>,
}

impl PatchSystem {
    /// Build patch state from `level.patches` (TUPO) followed by `mission.patches` (POUF),
    /// bind to `sprites`, and apply initial cell/obstacle/door states.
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
            });
        }
        sys.rebind_sprites(sprites);
        // A patch never enables or disables its doors: toggling it only swaps their lock flags
        // (`FUN_0054fe10` -> `FUN_0051b660`), so every door starts passable per its own flags.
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

    /// Script-level switch used by `WorldOp::Patch` and `#263` linked targets: `true` runs
    /// `ActivatePatch` on an inactive patch (so it may first play group 149, see
    /// [`Self::activate_patch`]); `false` is `DeactivatePatch` (`FUN_00550220`), which always ends
    /// inactive at once. Returns `false` for a bad index.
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

    /// The patch plays group 149 between the `ActivatePatch` call and its state change: `a1`
    /// (`patch+9`) set **[bin]** and, as an engine guard, its object really has group 149
    /// (in the shipped data `a1 != 0` exactly when it does) **[eng]**.
    fn animates(p: &PatchState) -> bool {
        p.anim_flags[1] && p.multi_group && p.sprite.is_some()
    }

    /// `ActivatePatch` (#145, `0x570e30 -> FUN_00550150`) **[bin]**:
    /// - an activation animation still playing (`+0xb`, `patch+6` is always 1) is cut short first:
    ///   the element is hidden and `FUN_00550070` completes it (`0x550158..0x55016b`);
    /// - inactive: with `a1` the element shows group 149 played forwards (`SetAnimation(0x95)`,
    ///   `FUN_005bd5b0(0)`), `+0xb = 1` and the call returns: `patch+0` (**`active`**, read by
    ///   `IsPatchActive`), the door flag swap and the FACE / WOAW / sector lists only change when
    ///   the element's tick sees 149 end (`FUN_004aa2f0` → `FUN_00550070`, [`Self::step`]).
    ///   Without `a1` the element is hidden and `FUN_00550070` switches the patch on at once;
    /// - active and one-shot (`[patch+1] != 0`): ignored (`0x550179`);
    /// - active and repeatable: the backdrop bake is wiped (`FUN_0054fc40(0)`), then with `a1`
    ///   group 149 plays **backwards** (`FUN_005bd5b0(1)`) and the patch switches off when it ends,
    ///   otherwise it switches off at once (`FUN_00550070`).
    ///
    /// Returns the patch's `active` flag after the call, or `None` for a bad index.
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

    /// `DeactivatePatch` (#146, `0x570e50 -> FUN_00550220`) **[bin]**: an active patch wipes its
    /// backdrop bake and, unless an animation is still playing (`+0xb`), swaps its doors' lock flags
    /// back (`FUN_0054fe10`); then `patch+0 = 0`, `+0xb = 0`, the element shows group 148 (`a0`)
    /// or is hidden, and the FACE / WOAW lists return to the inactive set (`FUN_0054fe50(0, 1)`).
    /// A forward opening in progress is thus cancelled without touching the doors; a reverse close
    /// in progress leaves them swapped (the original's own order of tests).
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
        if swap {
            self.swap_doors(patch_idx, nav);
        }
        self.recompute_masks_and_obstacles();
        self.apply_sprite(patch_idx, sprites);
        true
    }

    /// `FUN_00550070` **[bin]**: the end of an activation. The doors' lock flags are swapped
    /// (`FUN_0054fe10`); an inactive patch switches on (`patch+0 = 1`, bake `FUN_0054fc40(1)`,
    /// FACE / WOAW lists `FUN_0054fe50(1, ..)`, element group 150 if `a2` else hidden); an active
    /// repeatable one switches off (group 148 if `a0` else hidden, `FUN_0054fe50(0, ..)`).
    fn finish_patch(&mut self, patch_idx: usize, tick: u64, sprites: &mut [Sprite], nav: Option<&mut NavMesh>) {
        let p = &mut self.patches[patch_idx];
        let animated = p.opening;
        p.opening = false;
        if !p.active {
            p.active = true;
            // `activated_at` keeps the activation tick: group 150 / the baked end frame of 149
            // follow the forward 149 (see `apply_sprite`). Cut short or unanimated: open now.
            // A forward 149 cut short by a second `ActivatePatch` (`0x550158`) counts as played.
            let len = p.sprite.and_then(|si| sprites.get(si)).and_then(|sp| sp.object().groups.get(1)).map_or(0, crate::anim::group_ticks);
            p.activated_at = if animated { p.activated_at.min(tick.saturating_sub(len)) } else { tick };
        } else if p.repeatable {
            p.active = false;
        }
        self.swap_doors(patch_idx, nav);
        self.recompute_masks_and_obstacles();
        self.apply_sprite(patch_idx, sprites);
    }

    /// `FUN_0054fe10` → `FUN_0051b660` on each door of the patch: swap `+0x8c..+0x8f` with
    /// `+0x90..+0x93` **[bin]**. Nothing else about the door changes.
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

    /// Patch element tick (`FUN_004aa2f0`): once group 149 has played (`FUN_005b7f60(..) == 3`,
    /// forwards while opening, mode `0xd` = backwards while an active patch closes) with `+0xb`
    /// still set, it clears `+0xb` and calls `FUN_00550070` [`Self::finish_patch`] **[bin]**.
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

    /// Patch `patch_idx` is open and its end frame belongs to the backdrop (see [`PatchState::bakes`]):
    /// the renderer draws its sprite before every sorted sprite, so characters always pass over it.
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

    /// `SetDoorActivation` (#191, `FUN_005787f0`): sets `*(door+0xac)+0x34`, the active flag of the
    /// door's own trigger sector (a 0x5c-byte `FUN_0057ed80` object, flags `0x1040`, built by the
    /// FARM loader `FUN_0051b2a0`, back-pointer at +0x58). The sector query `FUN_004e89d0` skips
    /// inactive sectors, so the door drops out of the mouse pick: no door cursor and no
    /// click-through-door order (`Link::trigger_active`) **[obs]**. Route planning and the door
    /// traversal test (`0x51abe0`) ignore it, for heroes and NPCs alike **[obs]**.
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

    /// Update one lock flag (`slot`: `0`=+0x8c PC, `1`=+0x8d soldier, `2`=+0x8e civilian,
    /// `3`=+0x8f lockpickable) on a `FARM` gate/door (`SetGateFlag8c..8f`, `#186..#189`).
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

    /// `UNLOCK` cheat **[eng]** (`ui::console`): clear every lock flag (`+0x8c..+0x8f`) of every
    /// `FARM` gate/door, and of the alternate set a patch toggle would swap in, so no door can be
    /// relocked by a later patch. Each cleared PC/soldier/civilian flag goes through
    /// [`Self::set_gate_flag`] (the nav door is activated like `#186..#188` do, `door+0x08`).
    /// Doors without a lock are untouched, and `SetDoorActivation` (#191) switches the trigger
    /// sector (`Link::trigger_active`), not `door+0x08`, so a door a script switched off stays off.
    /// Returns how many doors had a lock.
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

    /// `FUN_0054fe50(on)`: the patch's *first* FACE / WOAW lists (`cells_on` / `obs_on`, vectors
    /// `+0x20` / `+0x68`) are enabled while the patch is **inactive** (`= !on`; the loader
    /// `FUN_0054eea0` sets them to 1), the second lists (`cells_off` / `obs_off`, `+0x44` / `+0x8c`)
    /// while it is active (`= on`; loader 0) **[bin]**. E.g. H01 `Lincoln - Patch01` (drawbridge
    /// tower): closed wall + mask (2,23) while inactive, cutaway + masks (2,24)/(2,25) once open.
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
            // Inactive: group 148 (`a0`); opening: 149 played once from the activation (`+0xb`);
            // open (`FUN_00550070`): 150 if `a2` (`SetAnimation(0x96, 0)`, looped **[inf]**), else
            // the element is hidden (`+10 == 0` → `element+0x12 = 0`) [bin]. With `bakes` the end
            // frame of 149 was painted into the backdrop first: the engine keeps that frame and
            // draws it in the backdrop pass instead ([`Self::is_baked`], `render.rs`).
            let obj = &sp.rhs.objects[sp.object];
            // A repeatable patch closing plays 149 backwards (`FUN_005bd5b0(1)`, `0x5501ae`) [bin];
            // the engine has no reverse playback and shows the closed group 148 meanwhile [eng].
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
            // Single-group patches (anim flags `[1, 0, 0]`: only group 148) are the *closed* state:
            // drawn while inactive (loader `0x54eea0`: `+8` set → `SetAnimation(0x94)`), hidden once
            // activated (`0x550150`: `+9 == 0` → `element+0x12 = 0`, which `FUN_004a9990` skips;
            // `FUN_00550070`: `+10 == 0` → stays hidden) **[bin]**. A zone script opening a cutaway
            // (H01 `ZP01TourPtLevis` → `ActivatePatch(5)`) thus removes the wall overlay.
            sp.hidden = p.active;
            sp.group = 0;
            sp.anim_hold = false;
            sp.anim_start = if p.active { p.activated_at } else { 0 };
        }
    }
}

/// Whether a parsed `Patch` may be toggled off by a repeated `ActivatePatch` (`flags[0] != 0`).
/// Every patch starts inactive regardless (`0x54ec14`).
pub fn patch_repeatable(p: &Patch) -> bool {
    p.flags[0] != 0
}

/// State after `ActivatePatch` (`0x550150`) on a patch that is `active` / `repeatable` once any
/// activation animation has played (immediately when the patch has no `a1` group 149).
pub fn activate_result(active: bool, repeatable: bool) -> bool {
    !active || !repeatable
}

/// The patch plays its activation group 149 before switching (`a1`, `patch+9`, `0x550186`).
pub fn patch_animates(p: &Patch) -> bool {
    p.anim[1] != 0
}
