//! Plays recorded sequences level by level.
//!
//! `EndSequence` launches a sequence (`FUN_00571020` → `FUN_0058a3d0`); several can run at once. All steps
//! of a level (`0x6c0fa4`) start together, the next level when all of them are finished **[I]**.

use super::host::{CAMERA_SPEED_UNIT, EngineHost, Message, SCROLL_SPEED, Spar, UiEvent};
use super::world::{AnimMode, AnimState, Arrival, Entity, EntityKind, Movement, tag, unhandle};
use crate::actions::ids;
use crate::anim::{self, AnimTable};
use crate::save::codec::{BinReader, BinWriter, read_sequence, write_sequence};
use crate::scene::Scene;
use rhvm::{RecordedAction, Sequence};

/// Ticks a speech line blocks its sequence **[I]**.
const SPEECH_TICKS: u64 = 75;

/// What a started step waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wait {
    Until(u64),
    /// Popup with this serial is open.
    Popup(u64),
    /// Entity is moving.
    Move(usize),
    Camera,
}

#[derive(Debug, Clone)]
pub struct Running {
    pub seq: Sequence,
    /// Level being played (`None` before the first one starts).
    pub level: Option<u32>,
    waits: Vec<Wait>,
}

#[derive(Debug, Default)]
pub struct Player {
    pub running: Vec<Running>,
    pub finished: usize,
}

impl Player {
    pub fn launch(&mut self, seq: Sequence) {
        self.running.push(Running { seq, level: None, waits: Vec::new() });
    }

    /// Advance every sequence by one tick.
    pub fn tick(&mut self, host: &mut EngineHost, scene: &Scene) {
        let mut runs = std::mem::take(&mut self.running);
        for r in &mut runs {
            // Start levels until one has to wait (empty or instant levels fall through in one tick).
            loop {
                r.waits.retain(|w| !Self::done(*w, host));
                if !r.waits.is_empty() {
                    break;
                }
                let next = r.seq.steps.iter().map(|s| s.level).filter(|&l| r.level.is_none_or(|c| l > c)).min();
                let Some(level) = next else {
                    r.level = Some(u32::MAX);
                    break;
                };
                r.level = Some(level);
                let actions: Vec<RecordedAction> =
                    r.seq.steps.iter().filter(|s| s.level == level).map(|s| s.action.clone()).collect();
                for a in &actions {
                    if let Some(w) = self.start(a, host, scene) {
                        r.waits.push(w);
                    }
                }
            }
        }
        let before = runs.len();
        runs.retain(|r| r.level != Some(u32::MAX));
        self.finished += before - runs.len();
        // Sequences launched while ticking (by messages) were pushed to self.running.
        runs.append(&mut self.running);
        self.running = runs;
    }

    /// A direct player order to hero `e` replaces his steps still to come, and the running step stops waiting
    /// for his move **[inf: in Game.exe a sequence hands each actor step to the actor as an element (`FUN_00582560` →
    /// `FUN_0058bb80`), and a player order replaces those; the camp's work routines (`sherwood.scb`
    /// `CustomRecordWork`) otherwise walked an ordered hero back]**.
    pub fn drop_actor(&mut self, host: &EngineHost, e: usize) {
        for r in &mut self.running {
            let current = r.level;
            r.seq.steps.retain(|st| {
                current.is_some_and(|c| st.level <= c)
                    || actor_element(&st.action).and_then(|h| Self::ent(host, h)) != Some(e)
            });
            r.waits.retain(|w| *w != Wait::Move(e));
        }
    }

    fn done(w: Wait, host: &EngineHost) -> bool {
        match w {
            Wait::Until(t) => host.tick >= t,
            Wait::Popup(s) => !host.popups.iter().any(|p| p.0 == s),
            Wait::Move(e) => host.world.entities.get(e).is_none_or(|e| e.moving.is_none()),
            Wait::Camera => host.camera.moving.is_none(),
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
            (en.scripted, en.moving) = (true, None);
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
        Some(Wait::Until(host.tick + ticks))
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
        en.scripted = true;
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
                host.ui_events.push(UiEvent::Speech { speaker, text: text_id });
                return Some(Wait::Until(tick + SPEECH_TICKS));
            }
            A::JumpCameraTo { location } => {
                if let Some(p) = place(host, location) {
                    host.camera_to(p, None);
                }
            }
            A::ScrollCameraTo { location } | A::MoveCameraTo { location, .. } => {
                let speed = match *a {
                    A::MoveCameraTo { speed, .. } => speed.max(1) as f32 * CAMERA_SPEED_UNIT,
                    _ => SCROLL_SPEED,
                };
                let p = place(host, location)?;
                host.camera_to(p, Some(speed));
                return host.camera.moving.is_some().then_some(Wait::Camera);
            }
            A::SetZoom { zoom } => host.camera.zoom = Some(zoom),
            A::LockCameraOn { actor } => host.camera.lock = Self::ent(host, actor),
            A::ClearCameraLock {} => host.camera.lock = None,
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
            A::EnterGame { actor, location, dir, .. } => {
                let p = place(host, location);
                let en = host.world.entity_mut(actor)?;
                en.pos = p.unwrap_or(en.pos);
                if dir >= 0 {
                    en.dir = (dir & 15) as u8;
                }
                (en.active, en.removed, en.scripted, en.moving) = (true, false, true, None);
            }
            A::TurnTo { actor, location } => {
                let p = place(host, location)?;
                let en = host.world.entity_mut(actor)?;
                en.scripted |= en.face(p);
            }
            A::PlayAnim { actor, anim_id } | A::PlayAnimFreeze { actor, anim_id } => {
                let e = Self::ent(host, actor)?;
                let id = u16::try_from(anim_id).ok()?;
                let mode = if matches!(a, A::PlayAnim { .. }) { AnimMode::Once } else { AnimMode::Freeze };
                let t = Self::anim_ticks(host, scene, e, id);
                Self::set_anim(host, e, id, mode);
                return (t > 0).then_some(Wait::Until(tick + t));
            }
            A::PlayAnimLoop { actor, anim_id } => {
                let e = Self::ent(host, actor)?;
                Self::set_anim(host, e, u16::try_from(anim_id).ok()?, AnimMode::Loop);
            }
            A::LockAI { actor } => {
                let en = host.world.entity_mut(actor)?;
                (en.ai_locked, en.ai_lock_queues) = (true, false);
            }
            A::UnlockAI { actor } => {
                let en = host.world.entity_mut(actor)?;
                (en.ai_locked, en.ai_lock_queues) = (false, false);
                en.release_to_ai();
            }
            A::LockUser {} => host.user_locked = true,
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
            // **[I: start/stop vs activate/deactivate; the shipped scripts only use the latter]**.
            A::StartMobileElement { id } | A::ActiveMobileElement { id } => Self::set_cart(host, id, true),
            A::StopMobileElement { id } | A::DeactivateMobileElement { id } => Self::set_cart(host, id, false),
        }
        None
    }

    fn set_cart(host: &mut EngineHost, id: i32, active: bool) {
        match usize::try_from(id).ok().and_then(|k| host.world.slot_entity(EntityKind::Cart, k)) {
            Some(e) => host.world.entities[e].active = active,
            None => host.diag(format!("mobile element {id} out of range")),
        }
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
    Some(AnimTable::new(obj).group(obj, id, en.dir).map_or(0, |g| anim::group_ticks(&obj.groups[g])))
}

/// The actor an actor element of a sequence is given to (the steps a player order replaces).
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

/// A scripted move ended: stand, face, enter the building or send the arrival message.
pub fn arrive(en: &mut Entity, msgs: &mut Vec<Message>) {
    let Some(m) = en.moving.take() else { return };
    en.anim = None;
    match m.arrival {
        Arrival::Stand => {}
        Arrival::Face(d) => en.dir = d,
        Arrival::EnterBuilding => en.building = Some(usize::MAX),
        Arrival::Message(target, msg, a1, a2) => msgs.push(Message { target, msg, a1, a2 }),
    }
}

/// Advance scripted (non-delegated) moves by one tick in a straight line; arrivals may queue messages.
pub fn step_movement(host: &mut EngineHost) {
    let tick = host.tick;
    let mut msgs = Vec::new();
    for en in &mut host.world.entities {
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
    if let (Some(pos), Some((to, speed))) = (host.camera.pos, host.camera.moving) {
        let (dx, dy) = (to.0 - pos.0, to.1 - pos.1);
        let d = dx.hypot(dy);
        (host.camera.pos, host.camera.moving) = if d <= speed {
            (Some(to), None)
        } else {
            (Some((pos.0 + dx / d * speed, pos.1 + dy / d * speed)), host.camera.moving)
        };
    }
    if let Some(e) = host.camera.lock.and_then(|e| host.world.entities.get(e)) {
        host.camera.pos = Some(e.pos);
    }
}

impl Player {
    pub fn serialize_state(&self, w: &mut BinWriter) {
        w.usize(self.finished);
        w.vec(&self.running, |w, r| {
            write_sequence(w, &r.seq);
            w.opt(r.level.as_ref(), |w, &lv| w.u32(lv));
            w.vec(&r.waits, |w, wt| match *wt {
                Wait::Until(t) => { w.u8(0); w.u64(t); }
                Wait::Popup(s) => { w.u8(1); w.u64(s); }
                Wait::Move(e) => { w.u8(2); w.usize(e); }
                Wait::Camera => { w.u8(3); }
            });
        });
    }

    pub fn restore_state(&mut self, r: &mut BinReader<'_>) -> anyhow::Result<()> {
        self.finished = r.usize()?;
        self.running = r.vec(|r| {
            let seq = read_sequence(r)?;
            let level = r.opt(|r| r.u32())?;
            let waits = r.vec(|r| {
                Ok(match r.u8()? {
                    0 => Wait::Until(r.u64()?),
                    1 => Wait::Popup(r.u64()?),
                    2 => Wait::Move(r.usize()?),
                    3 => Wait::Camera,
                    t => anyhow::bail!("unknown Wait tag {t}"),
                })
            })?;
            Ok(Running { seq, level, waits })
        })?;
        Ok(())
    }
}
