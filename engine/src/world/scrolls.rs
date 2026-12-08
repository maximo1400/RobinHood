//! Scrolls (`SKRO`, `RHElementScroll.cpp`): drawing, hero collection, and `.scb` text id lookup.

use crate::anim::{self, AnimTable};
use crate::formats::mission::{Mission, ScrollRecord};
use crate::formats::rhs::Rhs;
use crate::gamedata::GameData;
use crate::scene::{Sprite, SpriteKind};
use crate::text::{DEFAULT_POPUP_TICKS, Popups, TextSystem};
use rhvm::{Instruction, Script};
use std::collections::HashMap;
use std::rc::Rc;

/// Fallback pickup distance for a scroll with no walk point (moved by `AttachScrollToNPC` / a
/// drop); the hero must also stand on the scroll's layer **[eng]**. Scrolls with a walk point use
/// the `BOOM` target reach (`FUN_004b26a0`: 6 px standing, 16 crouched) [bin].
pub const SCROLL_PICKUP_REACH: f32 = 48.0;
/// A walk point further than this from the scroll's current position is stale (the scroll was
/// moved) and the fallback applies **[eng]**.
const APPROACH_STALE: f32 = 64.0;

/// `FUN_004ba7e0`: a scroll is drawn and pickable (`+0x8c`, filter `0x4ba470`) only while its
/// status (`+0x164`) is 1 (revealed) or 3 (taken, still on the map) [bin]. Status 0 = not yet
/// revealed (a beggar or the script shows it), 2 = carried by an NPC / taken off the map.
pub fn status_shown(status: u8) -> bool {
    matches!(status, 1 | 3)
}
/// Legacy proximity radius; scroll picking uses the rendered sprite bounds.
pub const SCROLL_HIT_RADIUS: f32 = 22.0;
/// Base animation id on `Characters/BONUS_parchment.rhs` (`190..=193` for status `0..=3`).
pub const SCROLL_BASE_ANIM: u16 = 190;

/// Metadata extracted from a scroll's `.scb` class (`IsTaken` handler).
#[derive(Debug, Clone, Default)]
pub struct ScrollScriptInfo {
    /// `.red` hint / popup / dialog indices passed to `DisplayPopupText`,
    /// `RecordDisplayPopupText`, or `PlayDialog` inside `IsTaken`.
    pub text_ids: Vec<i32>,
    /// True when `IsTaken` returns non-zero (scroll disappears after being taken).
    pub consumable: bool,
}

/// One placed scroll in the scene.
#[derive(Debug, Clone)]
pub struct Scroll {
    pub index: usize,
    pub x: i16,
    pub y: i16,
    pub facing: u8,
    pub layer: u16,
    pub area: i16,
    pub flag: u8,
    pub b16f: u8,
    pub script: Option<String>,
    pub text_ids: Vec<i32>,
    pub consumable: bool,
    /// Status `+0x164` `0..=3` (`BONUS_parchment.rhs` anim `190 + status`); the scroll is only
    /// drawn and pickable with status 1 or 3 ([`status_shown`]). Starts at 1 when the SKRO flag
    /// byte is set (`FUN_004ba030` → `FUN_004ba7a0(1)`), else 0 [bin].
    pub status: u8,
    pub collected: bool,
    pub sprite: Option<usize>,
}

impl Scroll {
    /// Primary text id referenced by this scroll's `IsTaken` handler, if any.
    pub fn primary_text_id(&self) -> Option<i32> {
        self.text_ids.first().copied()
    }
}

/// Event emitted when a hero picks up a scroll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrollEvent {
    Collected {
        scroll: usize,
        hero: usize,
        text_id: Option<i32>,
        consumable: bool,
    },
}

/// Manages all `SKRO` scrolls of a mission.
#[derive(Debug, Clone, Default)]
pub struct ScrollSystem {
    pub scrolls: Vec<Scroll>,
    /// `(hero_sprite_idx, scroll_idx)` of an in-flight walk-to-collect order.
    pub pending: Option<(usize, usize)>,
    /// Walk point `(nav area, point)` per scroll: its own point on its own area (`+0xe0`) and layer
    /// (`+0xde`), as the generic target action `FUN_004b26a0` walks to it [bin]
    /// (`Scene::scroll_approaches`, static level data).
    pub approach: Vec<Option<(usize, (f32, f32))>>,
    pub events: Vec<ScrollEvent>,
}

impl ScrollSystem {
    /// Spawn `SKRO` sprites into `sprites` and extract text ids from `<mission>.scb` if present.
    pub fn attach(
        gd: &GameData,
        mission: &Mission,
        mission_name: &str,
        sprites: &mut Vec<Sprite>,
        warnings: &mut Vec<String>,
    ) -> Self {
        let mut script_info = HashMap::new();
        if !mission.scrolls.is_empty()
            && let Some(scb_path) = gd.find(&["DATA", "Levels", &format!("{mission_name}.scb")])
            && let Ok(bytes) = std::fs::read(&scb_path)
            && let Ok(script) = Script::from_bytes(&bytes)
        {
            script_info = extract_all_scroll_scripts(&script);
        }

        let rhs = if mission.scrolls.is_empty() {
            None
        } else {
            let loaded = gd
                .character_path("BONUS_parchment")
                .and_then(|p| std::fs::read(&p).ok())
                .and_then(|d| Rhs::parse(&d).ok())
                .map(Rc::new);
            if loaded.is_none() {
                warnings.push("missing character BONUS_parchment.rhs for SKRO scrolls".to_string());
            }
            loaded
        };

        let mut scrolls = Vec::with_capacity(mission.scrolls.len());
        for (index, rec) in mission.scrolls.iter().enumerate() {
            let info = rec
                .script
                .as_deref()
                .and_then(|name| script_info.get(name))
                .cloned()
                .unwrap_or_else(|| ScrollScriptInfo {
                    text_ids: Vec::new(),
                    consumable: rec.flag == 0,
                });
            let sprite = rhs
                .as_ref()
                .and_then(|r| spawn_scroll_sprite(r, rec, index, sprites));
            let status = u8::from(rec.flag != 0);
            if let Some(sp) = sprite.and_then(|i| sprites.get_mut(i)) {
                sp.hidden = !status_shown(status);
            }
            scrolls.push(Scroll {
                index,
                x: rec.x,
                y: rec.y,
                facing: rec.facing,
                layer: rec.layer,
                area: rec.area,
                flag: rec.flag,
                b16f: rec.b16f,
                script: rec.script.clone(),
                text_ids: info.text_ids,
                consumable: info.consumable,
                status,
                collected: false,
                sprite,
            });
        }
        Self {
            scrolls,
            pending: None,
            approach: Vec::new(),
            events: Vec::new(),
        }
    }

    /// Re-bind `Scroll::sprite` indices after `Scene::sprites` is sorted by `sort_y`.
    pub fn rebind_sprites(&mut self, sprites: &[Sprite]) {
        let mut used = vec![false; sprites.len()];
        for s in &mut self.scrolls {
            let pos = (s.x as i32, s.y as i32);
            let label = scroll_label(s.script.as_deref(), s.index);
            s.sprite = sprites.iter().enumerate().position(|(i, sp)| {
                !used[i] && sp.kind == SpriteKind::Scroll && sp.pos == pos && sp.label == label
            });
            if let Some(i) = s.sprite {
                used[i] = true;
            }
        }
    }

    /// Scroll whose rendered parchment covers `p`; overlapping scrolls resolve to the front-most.
    pub fn scroll_at(
        &self,
        p: (f32, f32),
        sprites: &[Sprite],
        frame_sizes: &[(u16, u16)],
        tick: u64,
    ) -> Option<usize> {
        self.scrolls
            .iter()
            .filter(|s| !s.collected || !s.consumable)
            .filter_map(|s| {
                let i = s.sprite?;
                let sp = sprites.get(i)?;
                (!sp.hidden
                    && crate::scene::sprite_contains_point(
                        sp,
                        frame_sizes,
                        p,
                        tick,
                        crate::scene::PICK_TOLERANCE,
                    ))
                .then_some((sp.sort_y_at(tick), i, s.index))
            })
            .max_by_key(|&(depth, sprite, _)| (depth, sprite))
            .map(|(_, _, scroll)| scroll)
    }

    /// Apply the result of the scroll script's `IsTaken(hero)` (`FUN_004ba4e0`): a non-zero return
    /// takes the scroll off the map (state 2, +0x8c = 0); zero leaves it there to be taken again.
    pub fn set_taken(&mut self, scroll_idx: usize, taken: bool, sprites: &mut [Sprite]) -> bool {
        let Some(s) = self.scrolls.get_mut(scroll_idx) else {
            return false;
        };
        (s.collected, s.consumable) = (taken, taken);
        if let Some(sp) = s.sprite.and_then(|si| sprites.get_mut(si)) {
            sp.hidden = taken || !status_shown(s.status);
            apply_scroll_status(sp, s.status, s.facing);
        }
        true
    }

    /// Move scroll `scroll_idx` to map point `pos` and show or hide it (carried by an NPC with
    /// `AttachScrollToNPC`, dropped where the NPC goes down).
    pub fn place(
        &mut self,
        scroll_idx: usize,
        pos: (f32, f32),
        visible: bool,
        sprites: &mut [Sprite],
    ) -> bool {
        let Some(s) = self.scrolls.get_mut(scroll_idx) else {
            return false;
        };
        (s.x, s.y) = (pos.0.round() as i16, pos.1.round() as i16);
        if let Some(sp) = s.sprite.and_then(|si| sprites.get_mut(si)) {
            let (dx, dy) = (s.x as i32 - sp.pos.0, s.y as i32 - sp.pos.1);
            sp.pos = (s.x as i32, s.y as i32);
            sp.origin = (sp.origin.0 + dx, sp.origin.1 + dy);
            sp.sort_y = s.y as i32;
            sp.hidden = !visible || (s.collected && s.consumable);
        }
        true
    }

    /// Collect scroll `scroll_idx` immediately with `hero`.
    pub fn collect_now(
        &mut self,
        hero: usize,
        scroll_idx: usize,
        sprites: &mut [Sprite],
    ) -> Option<ScrollEvent> {
        let s = self.scrolls.get_mut(scroll_idx)?;
        if s.collected && s.consumable {
            return None;
        }
        s.collected = true;
        if s.status == 0 {
            s.status = 1;
        }
        if let Some(si) = s.sprite
            && let Some(sp) = sprites.get_mut(si)
        {
            if s.consumable {
                sp.hidden = true;
            } else {
                apply_scroll_status(sp, s.status, s.facing);
            }
        }
        if self
            .pending
            .is_some_and(|(h, sc)| h == hero && sc == scroll_idx)
        {
            self.pending = None;
        }
        let ev = ScrollEvent::Collected {
            scroll: scroll_idx,
            hero,
            text_id: s.primary_text_id(),
            consumable: s.consumable,
        };
        self.events.push(ev.clone());
        Some(ev)
    }

    /// Set a scroll's visual status (`0..=3`), matching script native #194 `SetScrollStatus`.
    pub fn set_status(&mut self, scroll_idx: usize, status: u8, sprites: &mut [Sprite]) -> bool {
        let Some(s) = self.scrolls.get_mut(scroll_idx) else {
            return false;
        };
        s.status = status.min(3);
        let gone = s.collected && s.consumable;
        if let Some(si) = s.sprite
            && let Some(sp) = sprites.get_mut(si)
        {
            sp.hidden = gone || !status_shown(s.status);
            apply_scroll_status(sp, s.status, s.facing);
        }
        true
    }

    /// Advance pending hero walk-to-collect orders.
    pub fn step(&mut self, sprites: &mut [Sprite]) {
        let Some((hero, scroll_idx)) = self.pending else {
            return;
        };
        let Some(s) = self.scrolls.get(scroll_idx) else {
            self.pending = None;
            return;
        };
        if s.collected && s.consumable {
            self.pending = None;
            return;
        }
        let Some(hs) = sprites.get(hero) else {
            self.pending = None;
            return;
        };
        let moving = hs.motion.as_deref().is_some_and(|m| m.is_moving());
        // A hero walking through a building door is hidden while inside (`ClimbState::inside`):
        // the route to a scroll may cross a hut (Sherwood treehouses), so only a hidden hero who
        // stopped drops the order **[eng]**.
        if (hs.hidden && !moving) || s.sprite.and_then(|i| sprites.get(i)).is_some_and(|sp| sp.hidden) {
            self.pending = None;
            return;
        }
        if self.in_reach(scroll_idx, hs) {
            self.collect_now(hero, scroll_idx, sprites);
        } else if !moving {
            // Hero stopped short or was redirected elsewhere.
            self.pending = None;
        }
    }

    pub fn drain_events(&mut self) -> Vec<ScrollEvent> {
        std::mem::take(&mut self.events)
    }

    /// Current walk point of `scroll_idx` (see [`Self::approach`]); `None` once the scroll was
    /// moved away from it.
    pub fn approach_of(&self, scroll_idx: usize) -> Option<(usize, (f32, f32))> {
        let s = self.scrolls.get(scroll_idx)?;
        let (a, q) = self.approach.get(scroll_idx).copied().flatten()?;
        ((q.0 - s.x as f32).hypot(q.1 - s.y as f32) <= APPROACH_STALE).then_some((a, q))
    }

    /// True if hero sprite `hs` can take `scroll_idx` where it stands: within the target reach
    /// of the scroll's walk point (`FUN_004b26a0`, element 0x15) [bin], or, without a walk point,
    /// within [`SCROLL_PICKUP_REACH`] on the scroll's own layer **[eng]**.
    pub fn in_reach(&self, scroll_idx: usize, hs: &Sprite) -> bool {
        let Some(s) = self.scrolls.get(scroll_idx) else { return false };
        let (pos, layer, crouched) = hs
            .motion
            .as_deref()
            .map_or(((hs.pos.0 as f32, hs.pos.1 as f32), None, false), |m| (m.pos, Some(m.layer), m.crouched));
        match self.approach_of(scroll_idx) {
            // On the scroll's own layer (`+0xde`): the ground under a treehouse deck shares its
            // map coordinates [bin: the walk targets area `+0xe0` / layer `+0xde`].
            Some((_, q)) => {
                layer.is_none_or(|l| l == s.layer) && (q.0 - pos.0).hypot(q.1 - pos.1) <= super::target_reach(crouched)
            }
            None => {
                layer.is_none_or(|l| l == s.layer)
                    && crate::actions::ground_dist(pos, (s.x as f32, s.y as f32)) <= SCROLL_PICKUP_REACH
            }
        }
    }

    /// Push the scroll's popup text into `popups` using `text_sys` (sets the mission briefing if needed).
    pub fn show_scroll_text(
        &self,
        scroll_idx: usize,
        mission_name: &str,
        text_sys: &mut TextSystem,
        popups: &mut Popups,
    ) -> bool {
        let Some(text_id) = self
            .scrolls
            .get(scroll_idx)
            .and_then(Scroll::primary_text_id)
        else {
            return false;
        };
        if text_id < 0 {
            return false;
        }
        text_sys.set_mission(mission_name);
        let title = text_sys
            .active_briefing
            .as_deref()
            .and_then(|k| text_sys.briefing(k))
            .and_then(|b| text_sys.text(b.title_text_id, 0))
            .map(str::to_string);
        popups.push(text_id as u32, title.as_deref(), DEFAULT_POPUP_TICKS);
        popups
            .active()
            .last()
            .is_some_and(|p| text_sys.resolve_popup_entry(p).text.is_some())
    }

    /// Resolve the display text for `scroll_idx` via [`TextSystem`], without queueing a popup.
    pub fn resolve_scroll_text(
        &self,
        scroll_idx: usize,
        mission_name: &str,
        text_sys: &mut TextSystem,
    ) -> Option<String> {
        let text_id = self
            .scrolls
            .get(scroll_idx)
            .and_then(Scroll::primary_text_id)?;
        if text_id < 0 {
            return None;
        }
        text_sys.set_mission(mission_name);
        let mut popups = Popups::new();
        popups.push(text_id as u32, None, 1);
        let entry = popups.active().first()?;
        text_sys.resolve_popup_entry(entry).text
    }
}

fn scroll_label(script: Option<&str>, index: usize) -> String {
    script.map_or_else(|| format!("scroll_{index}"), str::to_string)
}

fn apply_scroll_status(sp: &mut Sprite, status: u8, facing: u8) {
    let anim_id = SCROLL_BASE_ANIM + status as u16;
    let obj = &sp.rhs.objects[sp.object];
    if let Some(g) = AnimTable::new(obj).group(obj, anim_id, facing) {
        sp.anim = anim_id;
        sp.group = g;
    }
}

fn spawn_scroll_sprite(
    rhs: &Rc<Rhs>,
    rec: &ScrollRecord,
    index: usize,
    sprites: &mut Vec<Sprite>,
) -> Option<usize> {
    let obj = rhs.objects.first()?;
    let anim = u16::try_from(rec.action).unwrap_or(SCROLL_BASE_ANIM);
    let table = AnimTable::new(obj);
    let gi = table
        .group(obj, anim, rec.facing)
        .or_else(|| table.group(obj, SCROLL_BASE_ANIM, rec.facing))
        .or((!obj.groups.is_empty()).then_some(0))?;
    let pos = (rec.x as i32, rec.y as i32);
    let origin = (pos.0 - obj.anchor.0 as i32, pos.1 - obj.anchor.1 as i32);
    let idx = sprites.len();
    sprites.push(Sprite {
        kind: SpriteKind::Scroll,
        label: scroll_label(rec.script.as_deref(), index),
        rhs: rhs.clone(),
        object: 0,
        group: gi,
        pos,
        origin,
        sort_y: pos.1,
        anim: obj.groups[gi].anim_id,
        walk: None,
        hidden: false,
        anim_start: 0,
        anim_hold: false,
        motion: None,
    });
    Some(idx)
}

/// Scan every class in `script` for an `IsTaken` handler and extract popup/dialog text ids and
/// return behavior.
pub fn extract_all_scroll_scripts(script: &Script) -> HashMap<String, ScrollScriptInfo> {
    let mut out = HashMap::new();
    for cls in &script.classes {
        let Some(func) = cls.func("IsTaken") else {
            continue;
        };
        let mut regs: HashMap<rhvm::Operand, i32> = HashMap::new();
        let mut params: Vec<rhvm::Operand> = Vec::new();
        let mut text_ids = Vec::new();
        let mut consumable = false;
        let quads = cls
            .quads
            .get(func.start as usize..=func.end as usize)
            .or_else(|| cls.quads.get(func.start as usize..))
            .unwrap_or(&[]);
        for q in quads {
            match q.instr {
                Instruction::LdI { dst, value } => {
                    regs.insert(dst, value);
                }
                Instruction::MovI { dst, src } => {
                    if let Some(&v) = regs.get(&src) {
                        regs.insert(dst, v);
                    }
                }
                Instruction::NativeParam(op) => {
                    params.push(op);
                }
                Instruction::NativeCall(native) => {
                    // #202 DisplayPopupText(text), #203 RecordDisplayPopupText(text), #209 PlayDialog(text)
                    if matches!(native, 202 | 203 | 209)
                        && let Some(op) = params.first()
                        && let Some(&val) = regs.get(op)
                        && !text_ids.contains(&val)
                    {
                        text_ids.push(val);
                    }
                    params.clear();
                }
                Instruction::ReturnV(op) if regs.get(&op).is_some_and(|&v| v != 0) => {
                    consumable = true;
                }
                _ => {}
            }
        }
        out.insert(
            cls.name.clone(),
            ScrollScriptInfo {
                text_ids,
                consumable,
            },
        );
    }
    out
}

/// Ground distance helper kept consistent with `anim::ISO_Y`.
pub fn scroll_anim_ticks(sp: &Sprite) -> u64 {
    anim::group_ticks(sp.group())
}
