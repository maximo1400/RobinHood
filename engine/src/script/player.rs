//! Plays recorded sequences level by level.
//!
//! `EndSequence` launches a sequence (`FUN_00571020` → `FUN_0058a3d0`); several can run at once. All steps
//! of a level (`0x6c0fa4`) start together (`FUN_00582560`), the next level when all of them are finished
//! (`FUN_00582620`). A cancelled or refused step takes every later level of its sequence with it and never
//! counts as finished (`FUN_00585320`); the other steps of its level go on **[bin]**.

use super::host::{EngineHost, Message, SCROLL_SPEED, Spar, UiEvent, WorldOp, scroll_ramp};
use super::world::{AnimMode, AnimState, Arrival, Entity, EntityKind, Movement, tag, unhandle};
use crate::actions::ids;
use crate::anim;
use crate::save::codec::{Bin, BinReader, BinWriter, Part, part, record, tagged};
use anyhow::{Result, bail};
use crate::scene::Scene;
use rhvm::{RecordedAction, Sequence};

/// What a started step waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wait {
    Until(u64),
    /// Popup with this serial is open.
    Popup(u64),
    /// Entity is moving or turning.
    Move(usize),
    /// The camera scrolls (saves before 55).
    Camera,
    /// Entity plays an animation until this tick.
    Anim(usize, u64),
    /// Entity loops an animation: ends only when another order replaces it (`0x466dd7`).
    Loop(usize),
    /// The camera scrolls for the camera step with this serial.
    Scroll(u32),
}

impl Wait {
    /// The actor whose order this is.
    fn actor(self) -> Option<usize> {
        match self {
            Wait::Move(e) | Wait::Anim(e, _) | Wait::Loop(e) => Some(e),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Running {
    pub seq: Sequence,
    /// Level being played (`None` before the first one starts).
    pub level: Option<u32>,
    waits: Vec<Wait>,
    /// The steps of this level from the second index on wait until this entity has only his last leg to walk.
    held: Option<(usize, usize)>,
}

impl Running {
    /// The order of actor `e` is cancelled: so are the later levels. Returns [`Self::cut`].
    fn cancel(&mut self, e: usize) -> bool {
        let before = self.waits.len();
        self.waits.retain(|w| w.actor() != Some(e));
        self.waits.len() != before && self.cut()
    }

    /// Drops the later levels; whether a `RecordUnLockUser` went with them.
    fn cut(&mut self) -> bool {
        let lost = self.unlock_ahead();
        self.held = None;
        self.seq.steps.retain(|s| self.level.is_some_and(|l| s.level <= l));
        lost
    }

    /// A later level gives the player his input back.
    fn unlock_ahead(&self) -> bool {
        self.seq.steps.iter().any(|s| self.level.is_none_or(|l| s.level > l) && matches!(s.action, RecordedAction::UnlockUser {}))
    }

    fn next_level(&self) -> Option<u32> {
        self.seq.steps.iter().map(|s| s.level).filter(|&l| self.level.is_none_or(|c| l > c)).min()
    }
}

#[derive(Debug, Default)]
pub struct Player {
    pub running: Vec<Running>,
    pub finished: usize,
    /// A cancelled sequence took its `RecordUnLockUser` with it.
    lost_unlock: bool,
}

/// Ticks the player's input may stay locked without a step that leads to the unlock: the scripts lock it for a
/// character's walk to a waypoint or a zone (Emb02, H03, Tac21) **[eng: Game.exe has no limit]**.
pub const LOCK_LIMIT: u32 = 60 * anim::TICKS_PER_SECOND as u32;

impl Player {
    pub fn launch(&mut self, seq: Sequence) {
        self.running.push(Running { seq, level: None, waits: Vec::new(), held: None });
    }

    /// Advance every sequence by one tick.
    pub fn tick(&mut self, host: &mut EngineHost, scene: &Scene) {
        self.tick_from(0, host, scene);
        self.mind_lock(host);
    }

    /// Gives the input back when nothing else will **[eng]**.
    fn mind_lock(&mut self, host: &mut EngineHost) {
        let lost = std::mem::take(&mut self.lost_unlock);
        let mut ahead = self.running.iter().filter(|r| r.unlock_ahead()).peekable();
        if !host.user_locked {
            host.lock_idle = 0;
        } else if host.lock_idle == u32::MAX && ahead.peek().is_some() {
            // A save from before 55.
            host.lock_idle = 0;
        } else if (lost && ahead.peek().is_none()) || host.lock_idle >= LOCK_LIMIT {
            (host.user_locked, host.lock_idle) = (false, 0);
            host.diag("input unlocked without RecordUnLockUser");
        } else if ahead.any(|r| r.waits.iter().any(|w| matches!(w, Wait::Until(_) | Wait::Popup(_) | Wait::Scroll(_)))) {
            host.lock_idle = 0;
        } else {
            host.lock_idle += 1;
        }
    }

    /// [`Self::tick`] for the sequences from index `first` on.
    pub fn tick_from(&mut self, first: usize, host: &mut EngineHost, scene: &Scene) {
        for e in std::mem::take(&mut host.stopped) {
            self.cancel(e);
        }
        for i in first..self.running.len() {
            for e in self.running[i].waits.iter().filter_map(|w| w.actor()).collect::<Vec<_>>() {
                if host.world.entities.get(e).is_some_and(Entity::hs) {
                    self.lost_unlock |= self.running[i].cancel(e);
                }
            }
            // Start levels until one has to wait (empty or instant levels fall through in one tick).
            loop {
                let r = &mut self.running[i];
                r.waits.retain(|w| !Self::done(*w, host));
                let next = r.next_level();
                if next.is_none() {
                    r.waits.retain(|w| !matches!(w, Wait::Loop(_)));
                }
                let (level, first) = match (r.held, r.level) {
                    (Some((e, _)), _) if crossing_ahead(host, scene, e) => break,
                    (Some((_, first)), Some(level)) => (level, first),
                    _ if !r.waits.is_empty() => break,
                    _ => match next {
                        Some(level) => (level, 0),
                        None => {
                            r.level = Some(u32::MAX);
                            break;
                        }
                    },
                };
                r.held = None;
                if r.unlock_ahead() {
                    host.lock_idle = 0;
                }
                r.level = Some(level);
                let actions: Vec<RecordedAction> =
                    r.seq.steps.iter().filter(|s| s.level == level).map(|s| s.action.clone()).collect();
                for (k, a) in actions.iter().enumerate().skip(first) {
                    if let Some(e) = actor_element(a).and_then(|h| Self::ent(host, h)) {
                        let en = &host.world.entities[e];
                        // Script action 0 (order 0xa1) wakes a knocked out body; every other order is
                        // ignored without ever ending (`0x475810`).
                        let wakes = en.ko && !en.dead && matches!(a, RecordedAction::Action { action: 0, .. });
                        if en.hs() && !wakes {
                            self.lost_unlock |= self.running[i].cut();
                            continue;
                        }
                        // The new order replaces the running one (`FUN_0046ad00`, 8 against 8).
                        self.cancel(e);
                        // His own walk ends too; `order_stop` lets a crossing finish first.
                        if !is_walk(a) {
                            host.world_ops.push(WorldOp::AbortOrder { entity: e });
                        }
                    }
                    if let Some(w) = self.start(a, host, scene) {
                        self.running[i].waits.push(w);
                        // A move is recorded as one level per leg (`FUN_00582640`), and the steps recorded with it
                        // share the last one (`0x57431b`) [bin].
                        if let Wait::Move(e) = w
                            && k + 1 < actions.len()
                            && crosses(host, scene, e)
                        {
                            self.running[i].held = Some((e, k + 1));
                            break;
                        }
                    }
                }
            }
        }
        let before = self.running.len();
        self.running.retain(|r| r.level != Some(u32::MAX));
        self.finished += before - self.running.len();
    }

    /// The order the sequences gave actor `e` is cancelled (by a player order, `StopActor`, his removal):
    /// their later levels are lost, whoever they are for **[bin: `FUN_00585320`]**. A step for him in a
    /// sequence that waits for something else still comes and replaces the player's order.
    pub fn cancel(&mut self, e: usize) {
        for r in &mut self.running {
            self.lost_unlock |= r.cancel(e);
        }
    }

    fn done(w: Wait, host: &EngineHost) -> bool {
        match w {
            Wait::Until(t) => host.tick >= t,
            Wait::Popup(s) => !host.popups.iter().any(|p| p.0 == s),
            Wait::Move(e) => {
                host.world.entities.get(e).is_none_or(|e| e.moving.is_none() && e.turn_to.is_none())
            }
            Wait::Camera => host.camera.moving.is_none(),
            Wait::Anim(_, t) => host.tick >= t,
            Wait::Loop(_) => false,
            // A new camera step ends the one before it (`engine+0x45ac`).
            Wait::Scroll(serial) => host.camera.moving.is_none() || host.camera.serial != serial,
        }
    }

    fn ent(host: &EngineHost, h: u32) -> Option<usize> {
        unhandle(h, tag::ACTOR).filter(|&i| i < host.world.entities.len())
    }

    /// A dead, tied or knocked out body keeps lying.
    fn set_anim(host: &mut EngineHost, e: usize, id: u16, mode: AnimMode) {
        let en = &mut host.world.entities[e];
        if !en.hs() {
            en.anim = Some(AnimState { id, start: host.tick, mode });
            (en.scripted, en.moving, en.turn_to) = (true, None, None);
        }
    }

    fn anim_ticks(host: &EngineHost, scene: &Scene, e: usize, id: u16) -> u64 {
        anim_ticks(&host.world.entities[e], scene, id).unwrap_or(25)
    }

    /// Plays `id` once if the sprite has it.
    fn play_once(host: &mut EngineHost, scene: &Scene, e: usize, id: u16) -> Option<Wait> {
        let ticks = Self::anim_ticks(host, scene, e, id);
        if ticks == 0 {
            host.world.entities[e].scripted = true;
            return None;
        }
        Self::set_anim(host, e, id, AnimMode::Once);
        Some(Wait::Anim(e, host.tick + ticks))
    }

    /// Scripted move of `actor` to within `near` of `to`.
    fn start_move(
        host: &mut EngineHost,
        actor: u32,
        to: Option<(f32, f32)>,
        style: i32,
        arrival: Arrival,
        near: f32,
    ) -> Option<Wait> {
        let (to, e) = (to?, Self::ent(host, actor)?);
        let en = &mut host.world.entities[e];
        if en.hs() {
            return None;
        }
        en.moving = Some(Movement { near, ..Movement::new(to, style, arrival) });
        (en.scripted, en.turn_to, en.building) = (true, None, None);
        en.active |= en.removed;
        en.removed = false;
        Some(Wait::Move(e))
    }

    /// Execute one recorded action; returns what it waits for (None = finished at once).
    fn start(&mut self, a: &RecordedAction, host: &mut EngineHost, scene: &Scene) -> Option<Wait> {
        use RecordedAction as A;
        let tick = host.tick;
        let place = |host: &EngineHost, h: u32| host.world.location_pos(h);
        let actor_pos = |host: &EngineHost, h: u32| Self::ent(host, h).map(|e| host.world.entities[e].pos);
        match *a {
            A::Timer { ticks } => return Some(Wait::Until(tick + ticks.max(0) as u64)),
            A::DisplayPopupText { text_id } => {
                return Some(Wait::Popup(host.open_popup(UiEvent::Popup { text: text_id })));
            }
            // Order 0xc (`0x572a20`) runs `FUN_0052b100` from `FUN_004ca410`: the modal `.red` dialogue menu
            // of `ShowDialogBox` (#17), then the element ends at once [bin].
            A::PlayDialog { text_id } => host.dialog_boxes.push(text_id),
            A::Speak { human: actor, text_id } | A::SpeakPC { pc: actor, text_id, .. } => {
                let speaker = Self::ent(host, actor);
                // Ends at once (`0x48da80`, `0x49d400`): the scripts pace speech with timers [bin].
                host.ui_events.push(UiEvent::Speech { speaker, text: text_id });
            }
            A::JumpCameraTo { location } => {
                if let Some(p) = place(host, location) {
                    host.camera_to(p, None);
                }
            }
            A::ScrollCameraTo { location } | A::MoveCameraTo { location, .. } => {
                let p = place(host, location)?;
                match *a {
                    A::MoveCameraTo { speed, .. } if speed != 0 => host.camera_to(p, Some(speed.max(1) as f32)),
                    _ => host.scroll_camera(p, SCROLL_SPEED),
                }
                return host.camera.moving.is_some().then_some(Wait::Scroll(host.camera.serial));
            }
            A::SetZoom { zoom } => {
                let ticks = host.set_zoom(zoom);
                host.camera.serial += 1;
                return (ticks > 0).then_some(Wait::Until(tick + ticks));
            }
            A::LockCameraOn { actor } => {
                host.camera.lock = Self::ent(host, actor);
                host.camera.serial += 1;
            }
            A::ClearCameraLock {} => {
                host.camera.lock = None;
                host.camera.serial += 1;
            }
            A::SendMessage { target, msg } => Self::message(host, target, msg, 0, 0),
            A::SendMessageWithArguments { target, msg, arg1, arg2 } => Self::message(host, target, msg, arg1, arg2),
            A::Move { actor, location, style } => {
                return Self::start_move(host, actor, place(host, location), style, Arrival::Stand, 0.0);
            }
            A::MoveAndFace { actor, location, dir, style } => {
                let arrival = Arrival::Face((dir & 15) as u8);
                return Self::start_move(host, actor, place(host, location), style, arrival, 0.0);
            }
            A::MoveNear { actor, location, style, distance } => {
                let near = distance.max(0) as f32;
                return Self::start_move(host, actor, place(host, location), style, Arrival::Stand, near);
            }
            A::EnterBuilding { actor, location, style } => {
                return Self::start_move(host, actor, place(host, location), style, Arrival::EnterBuilding, 0.0);
            }
            A::SeekActor { actor, target, style, distance } => {
                return Self::start_move(host, actor, actor_pos(host, target), style, Arrival::Stand, distance);
            }
            A::SeekActorMessage { actor, target, style, distance, msg_target, msg } => {
                let arrival = Arrival::Message(Self::ent(host, msg_target), msg, 0, 0);
                return Self::start_move(host, actor, actor_pos(host, target), style, arrival, distance);
            }
            A::SeekActorMessageWithArguments { actor, target, style, distance, msg_target, msg, arg1, arg2 } => {
                let arrival = Arrival::Message(Self::ent(host, msg_target), msg, arg1, arg2);
                return Self::start_move(host, actor, actor_pos(host, target), style, arrival, distance);
            }
            // Straight in from the spot `place_entering` put him on (order 0x14, flags 2).
            A::EnterGame { actor, location, style, .. } => {
                let w = Self::start_move(host, actor, place(host, location), style, Arrival::Stand, 0.0)?;
                host.world.entity_mut(actor)?.moving.as_mut()?.direct = true;
                return Some(w);
            }
            // Order 0x32: a sixteenth per tick (`0x55f0f0`).
            A::TurnTo { actor, location } => {
                let p = place(host, location)?;
                let e = Self::ent(host, actor)?;
                let en = &mut host.world.entities[e];
                if en.hs() || p == en.pos {
                    return None;
                }
                (en.scripted, en.moving) = (true, None);
                en.turn_to = Some(anim::dir_from_vector(p.0 - en.pos.0, p.1 - en.pos.1));
                return Some(Wait::Move(e));
            }
            A::PlayAnim { actor, anim_id } | A::PlayAnimFreeze { actor, anim_id } => {
                let e = Self::ent(host, actor)?;
                let id = u16::try_from(anim_id).ok()?;
                let mode = if matches!(a, A::PlayAnim { .. }) { AnimMode::Once } else { AnimMode::Freeze };
                Self::set_anim(host, e, id, mode);
                // BOOM starts the animation and completes the element immediately
                // (0x4bc33f..0x4bc362) [bin]. Timers pace the crusher's successive parts.
                if host.world.entities[e].kind != EntityKind::Target {
                    let t = Self::anim_ticks(host, scene, e, id);
                    return (t > 0).then_some(Wait::Anim(e, tick + t));
                }
            }
            A::PlayAnimLoop { actor, anim_id } => {
                let e = Self::ent(host, actor)?;
                Self::set_anim(host, e, u16::try_from(anim_id).ok()?, AnimMode::Loop);
                return host.world.entities[e].kind.is_character().then_some(Wait::Loop(e));
            }
            A::LockAI { actor } => {
                let e = Self::ent(host, actor)?;
                let en = &mut host.world.entities[e];
                (en.ai_locked, en.ai_lock_queues) = (true, false);
                // His own walk ends (`0x418bb0`); a move of a sequence goes on [eng].
                if en.moving.is_none() {
                    host.world_ops.push(WorldOp::AbortOrder { entity: e });
                }
            }
            A::UnlockAI { actor } => {
                let en = host.world.entity_mut(actor)?;
                (en.ai_locked, en.ai_lock_queues) = (false, false);
                en.release_to_ai();
                host.world_ops.extend(unhandle(actor, tag::ACTOR).map(|entity| WorldOp::Unlocked { entity }));
            }
            A::LockUser {} => (host.user_locked, host.lock_idle) = (true, 0),
            A::UnlockUser {} => host.user_locked = false,
            A::FreezeAll { freeze } => host.frozen = freeze,
            A::UnBlip { actor } => host.world.entity_mut(actor)?.blipped = false,
            A::CharacterAvailable { pc, available } => host.world.entity_mut(pc)?.character_available = available,
            A::RestartAnimation { anim } => host.world.entity_mut(anim)?.active = true,
            A::ActionAvailable { pc, action, available } => {
                let e = Self::ent(host, pc)?;
                host.set_action_available(e, action, available);
            }
            A::DisplayMap { state } => host.map_displayed = Some(state),
            A::Action { actor, action, arg } => {
                let e = Self::ent(host, actor)?;
                return Self::script_action(host, scene, e, action, arg);
            }
            A::ReplaceAnim { actor, old_anim_id, new_anim_id } => {
                let e = Self::ent(host, actor)?;
                let (from, to) = (u16::try_from(old_anim_id).ok()?, u16::try_from(new_anim_id).ok()?);
                host.anim_replacements.insert((e, from), to);
            }
            A::RestoreAnim { actor, anim_id } => {
                let e = Self::ent(host, actor)?;
                host.anim_replacements.remove(&(e, u16::try_from(anim_id).ok()?));
            }
            A::TakeCorpse { pc, corpse, run } => {
                let (e, c) = (Self::ent(host, pc)?, Self::ent(host, corpse)?);
                host.carried_corpses.insert(e, c);
                return Self::start_move(host, pc, actor_pos(host, corpse), i32::from(run), Arrival::Stand, 0.0);
            }
            A::LeaveCorpse { pc } => {
                let e = Self::ent(host, pc)?;
                let pos = host.world.entities[e].pos;
                let body = host.carried_corpses.remove(&e)?;
                let body = host.world.entities.get_mut(body)?;
                (body.pos, body.removed, body.active) = (pos, false, true);
            }
            // `id` indexes the cart list `engine+0x497c` (`FUN_005783b0`: order types 0x9c start, 0x9e activate, ...)
            // [bin]; the shipped scripts only activate and deactivate [data], so start / stop do the same here.
            A::StartMobileElement { id } | A::StopMobileElement { id }
            | A::ActiveMobileElement { id } | A::DeactivateMobileElement { id } => {
                let Some(e) = usize::try_from(id).ok().and_then(|k| host.world.slot_entity(EntityKind::Cart, k)) else {
                    host.diag(format!("mobile element {id} out of range"));
                    return None;
                };
                // 0x4af218 [bin]: stop (+0xa8) and remove from the map (+0x12)
                // are independent. Only the latter hides the attached elements.
                let cart = &mut host.world.entities[e];
                match a {
                    A::StartMobileElement { .. } => cart.active = true,
                    A::StopMobileElement { .. } => cart.active = false,
                    A::ActiveMobileElement { .. } => cart.removed = false,
                    _ => cart.removed = true,
                }
            }
        }
        None
    }

    /// `RecordAction` (#59): script action `action` of entity `e` → element order.
    fn script_action(host: &mut EngineHost, scene: &Scene, e: usize, action: i32, arg: i32) -> Option<Wait> {
        let antagonist = usize::try_from(arg).ok().filter(|&t| t < host.world.entities.len());
        if let (4 | 5 | 8..=16, Some(t)) = (action, antagonist) {
            let pos = host.world.entities[t].pos;
            host.world.entities[e].face(pos);
        }
        let en = &mut host.world.entities[e];
        let anim = match action {
            // Order 0xa1: stand / get up from KO.
            0 => {
                en.anim = None;
                en.scripted = true;
                if !std::mem::take(&mut en.ko) {
                    return None;
                }
                ids::GET_UP
            }
            // 0x1a: face a direction.
            1 => {
                if arg >= 0 {
                    en.dir = (arg & 15) as u8;
                    en.scripted = true;
                }
                return None;
            }
            // 0x1d / 0x22.
            2 => {
                en.action_state = 10;
                ids::CROUCH_DOWN
            }
            3 => {
                en.action_state = 1;
                ids::STAND_UP
            }
            // 0xb2: bow shot.
            4 => ids::BOW_SHOOT,
            // 0x32: sword stance. Against the combat trainer a [`Spar`] until action 6 [bin; eng].
            5 => {
                let trainer = antagonist.filter(|&t| {
                    let t = &host.world.entities[t];
                    t.combat_trainer && t.present()
                });
                if let Some(opponent) = trainer {
                    host.spars.insert(e, Spar { opponent, phase: 0, until: host.tick, strike: 59 });
                    host.world.entities[e].scripted = true;
                    return None;
                }
                ids::SWORD_STRIKE_FIRST
            }
            // 0x33: end combat; 0x34: guard stance.
            6 | 7 => {
                (en.anim, en.scripted) = (None, true);
                if let Some(sp) = host.spars.remove(&e) {
                    super::runtime::end_spar_opponent(host, sp.opponent);
                }
                return None;
            }
            // 0x3b..=0x43: sword strikes.
            8..=16 => {
                let strike = ids::SWORD_STRIKE_FIRST + (action - 8) as u16;
                if Self::anim_ticks(host, scene, e, strike) > 0 { strike } else { ids::SWORD_STRIKE_FIRST }
            }
            // 0x87 / 0x88.
            17 => ids::BOW_DRAW,
            18 => ids::BOW_PUT_AWAY,
            // 0x4d.
            20 => ids::KNEEL_DOWN,
            // 19 = 0x20: remark / talk posture.
            _ => {
                en.scripted = true;
                if action != 19 {
                    host.log_unknown_record_action(action);
                }
                return None;
            }
        };
        Self::play_once(host, scene, e, anim)
    }

    fn message(host: &mut EngineHost, target: u32, msg: i32, a1: i32, a2: i32) {
        host.messages.push_back(Message { target: Self::ent(host, target), msg, a1, a2 });
    }
}

/// Ticks animation `id` of `en` lasts (one pass over its facing group); `None` without a sprite.
pub(super) fn anim_ticks(en: &Entity, scene: &Scene, id: u16) -> Option<u64> {
    let obj = scene.sprites.get(en.sprite?)?.object();
    Some(obj.anim_table().group(obj, id, en.dir).map_or(0, |g| anim::group_ticks(&obj.groups[g])))
}

/// `RecordEnterGame` (`0x577650`, `FUN_004fc8f0`) puts its actor on the map when it is recorded: from the location
/// against `dir` (-1 = his facing) to the map edge, then on in steps of 10 until his box is outside **[bin]**.
pub fn place_entering(host: &mut EngineHost, seq: &Sequence) {
    let (w, h) = host.map_size;
    for step in &seq.steps {
        let RecordedAction::EnterGame { actor, location, dir, .. } = step.action else { continue };
        let Some(mut p) = host.world.location_pos(location) else { continue };
        let Some(en) = host.world.entity_mut(actor) else { continue };
        if dir >= 0 {
            en.dir = (dir & 15) as u8;
        }
        let v = anim::dir_vector(en.dir);
        let on_map = |p: (f32, f32)| p.0 + 50.0 > 0.0 && p.0 - 50.0 < w && p.1 + 20.0 > 0.0 && p.1 - 70.0 < h;
        while on_map(p) {
            p = (p.0 - 10.0 * v.0, p.1 - 10.0 * v.1);
        }
        (en.pos, en.active, en.removed, en.scripted) = (p, true, false, true);
        (en.moving, en.turn_to, en.anim) = (None, None, None);
    }
}

/// The move just given to entity `e` leads through a door or over a lift.
fn crosses(host: &EngineHost, scene: &Scene, e: usize) -> bool {
    let en = &host.world.entities[e];
    let Some(m) = en.moving.filter(|m| !m.direct) else { return false };
    if m.arrival == Arrival::EnterBuilding {
        return true;
    }
    let route = || {
        let (nav, si) = (scene.nav.as_ref()?, en.sprite?);
        let mover = scene.sprites.get(si)?.motion.as_deref()?;
        let (area, from) = if mover.feet() == en.ipos() { mover.plan_from() } else { (None, en.pos) };
        let area = area.or_else(|| nav.resolve(from, Some(mover.layer), 32).map(|r| r.0))?;
        let (to_area, to) = nav.resolve(m.target, None, 32)?;
        nav.find_path_caps(area, from, to_area, to, scene.caps_of(si))
    };
    route().is_some_and(|p| p.iter().any(|p| p.link.is_some()))
}

/// Entity `e` still has a crossing before the last leg of his scripted move.
fn crossing_ahead(host: &EngineHost, scene: &Scene, e: usize) -> bool {
    let Some(m) = host.world.entities.get(e).and_then(|en| Some((en.moving?, en.sprite?))) else { return false };
    let Some(mover) = scene.sprites.get(m.1).and_then(|s| s.motion.as_deref()) else { return false };
    m.0.arrival == Arrival::EnterBuilding
        || !m.0.delegated
        || mover.climb.transit.is_some()
        || mover.path[mover.next.min(mover.path.len())..].iter().any(|p| p.link.is_some())
}

/// The actor an actor element of a sequence is given to.
fn actor_element(a: &RecordedAction) -> Option<u32> {
    use RecordedAction as A;
    match *a {
        A::Move { actor, .. }
        | A::EnterGame { actor, .. }
        | A::MoveAndFace { actor, .. }
        | A::TurnTo { actor, .. }
        | A::PlayAnim { actor, .. }
        | A::PlayAnimLoop { actor, .. }
        | A::PlayAnimFreeze { actor, .. }
        | A::SeekActor { actor, .. }
        | A::Action { actor, .. }
        | A::EnterBuilding { actor, .. }
        | A::MoveNear { actor, .. }
        | A::SeekActorMessage { actor, .. }
        | A::SeekActorMessageWithArguments { actor, .. }
        | A::TakeCorpse { pc: actor, .. }
        | A::LeaveCorpse { pc: actor } => Some(actor),
        _ => None,
    }
}

/// Steps that replace the actor's walk by another one (`ScriptRuntime::delegate_moves`).
fn is_walk(a: &RecordedAction) -> bool {
    use RecordedAction as A;
    !matches!(
        a,
        A::EnterGame { .. }
            | A::TurnTo { .. }
            | A::PlayAnim { .. }
            | A::PlayAnimLoop { .. }
            | A::PlayAnimFreeze { .. }
            | A::Action { .. }
            | A::LeaveCorpse { .. }
    )
}

/// A scripted move ended: stand, face, enter the building or send the arrival message.
pub fn arrive(en: &mut Entity, msgs: &mut Vec<Message>) {
    let Some(m) = en.moving.take() else { return };
    en.anim = None;
    match m.arrival {
        Arrival::Stand => {}
        Arrival::Face(d) => en.turn_to = Some(d),
        // Through the door he is in the building's own area; else he only goes out of sight [eng].
        Arrival::EnterBuilding => en.building = en.area_building.is_none().then_some(usize::MAX),
        Arrival::Message(target, msg, a1, a2) => msgs.push(Message { target, msg, a1, a2 }),
    }
}

/// Advance scripted (non-delegated) moves by one tick in a straight line; arrivals may queue messages.
pub fn step_movement(host: &mut EngineHost) {
    let tick = host.tick;
    let mut msgs = Vec::new();
    for en in &mut host.world.entities {
        if let Some(to) = en.turn_to {
            match (to + 16 - en.dir) & 15 {
                0 => en.turn_to = None,
                d => en.dir = (en.dir + if d <= 8 { 1 } else { 15 }) & 15,
            }
        }
        let Some(m) = en.moving.filter(|m| !m.delegated) else { continue };
        let (dx, dy) = (m.target.0 - en.pos.0, m.target.1 - en.pos.1);
        let dist = dx.hypot(dy);
        if dist > m.near + 0.5 {
            en.dir = anim::dir_from_vector(dx, dy);
        }
        let left = dist - m.near;
        if left <= m.speed {
            if left > 0.0 {
                en.pos = (en.pos.0 + dx / dist * left, en.pos.1 + dy / dist * left);
            }
            arrive(en, &mut msgs);
        } else {
            en.pos = (en.pos.0 + dx / dist * m.speed, en.pos.1 + dy / dist * m.speed);
            if en.anim.is_none_or(|a| a.id != m.anim) {
                en.anim = Some(AnimState { id: m.anim, start: tick, mode: AnimMode::Loop });
            }
        }
    }
    host.messages.extend(msgs);
    let cam = &mut host.camera;
    if let (Some(pos), Some((to, speed))) = (cam.pos, cam.moving) {
        let (dx, dy) = (to.0 - pos.0, to.1 - pos.1);
        let d = dx.hypot(dy);
        if d <= speed {
            (cam.pos, cam.moving) = (Some(to), None);
        } else {
            cam.pos = Some((pos.0 + dx / d * speed, pos.1 + dy / d * speed));
            if let Some(k) = &mut cam.ramp {
                *k = (*k + 1).min(31);
                cam.moving = Some((to, scroll_ramp(*k)));
            }
        }
    }
    if let Some(e) = host.camera.lock.and_then(|e| host.world.entities.get(e)) {
        host.camera.pos = Some(e.pos);
    }
}

tagged!(Wait, "Wait" { 0 => Until(t), 1 => Popup(s), 2 => Move(e), 3 => Camera, 4 => Anim(e, t), 5 => Loop(e), 6 => Scroll(n) });
record!(Running { seq, level, waits, held since 57 = None });
part!(Player { finished, running, lost_unlock since 55 = false });
