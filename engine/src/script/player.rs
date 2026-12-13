//! Plays recorded sequences (`BeginSequence` … `Record*` … `EndSequence`) level by level.
//!
//! A sequence is launched on `EndSequence` (`FUN_00571020` → `FUN_0058a3d0`); several can run at
//! once. Every step of the current level starts together; the next level starts when all of them
//! are finished **[I]** (levels come from `IncrementSequenceLevel`, the order's level `0x6c0fa4`).
//! What "finished" means per action is listed in [`Player::start`].

use super::host::{CAMERA_SPEED_UNIT, EngineHost, Message, SCROLL_SPEED, UiEvent};
use super::world::{AnimMode, AnimState, Arrival, EntityKind, Movement, unhandle};
use crate::anim::{self, AnimTable};
use crate::scene::Scene;
use rhvm::{RecordedAction, Sequence};

/// Ticks a speech line (`RecordSpeak*`) blocks its sequence **[I]**.
pub const SPEECH_TICKS: u64 = 75;

/// Something a started step waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wait {
    Until(u64),
    /// Popup with this serial number is still open.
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

impl Running {
    pub fn new(seq: Sequence) -> Running {
        Running { seq, level: None, waits: Vec::new() }
    }
}

/// Plays all running sequences against the host state.
#[derive(Debug, Default)]
pub struct Player {
    pub running: Vec<Running>,
    pub finished: usize,
}

impl Player {
    pub fn launch(&mut self, seq: Sequence) {
        self.running.push(Running::new(seq));
    }

    pub fn is_idle(&self) -> bool {
        self.running.is_empty()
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

    /// A direct player order to `e` (a hero) replaces what the sequences had him do: his steps
    /// still to come (moves, anims, turns, seeks, actions) are dropped and the running step stops
    /// waiting for his move. Camera, timer, message and popup steps go on **[inf: in Game.exe a
    /// sequence hands each actor step to the actor as an element (`FUN_00582560` →
    /// `FUN_0058bb80`), and a player order replaces the actor's elements; the camp's work routines
    /// (`sherwood.scb` `CustomRecordWork` / `CustomRecordReturnToDuty`) otherwise walked an ordered
    /// hero back to his work spot when the order's walk ended]**.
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
        unhandle(h, super::world::tag::ACTOR).filter(|&i| i < host.world.entities.len())
    }

    fn set_anim(host: &mut EngineHost, e: usize, id: i32, mode: AnimMode) {
        let tick = host.tick;
        if let (Some(en), Ok(id)) = (host.world.entities.get_mut(e), u16::try_from(id)) {
            // Out cold, dead or tied: the body keeps lying whatever the sequence wanted played.
            if en.ko || en.dead || en.tied {
                return;
            }
            en.anim = Some(AnimState { id, start: tick, mode });
            en.scripted = true;
            en.moving = None;
        }
    }

    /// Ticks animation `id` of entity `e` lasts (one pass over its facing group).
    fn anim_ticks(host: &EngineHost, scene: &Scene, e: usize, id: i32) -> u64 {
        let Some(en) = host.world.entities.get(e) else { return 0 };
        let Some(sp) = en.sprite.and_then(|s| scene.sprites.get(s)) else { return 25 };
        let obj = sp.object();
        let Ok(id) = u16::try_from(id) else { return 0 };
        AnimTable::new(obj).group(obj, id, en.dir).map_or(0, |g| anim::group_ticks(&obj.groups[g]))
    }

    fn start_move(host: &mut EngineHost, actor: u32, loc: (f32, f32), style: i32, arrival: Arrival, near: f32) -> Option<Wait> {
        let e = Self::ent(host, actor)?;
        let en = &mut host.world.entities[e];
        if en.ko || en.dead || en.tied {
            return None;
        }
        let mut m = Movement::new(loc, style, arrival);
        m.near = near;
        en.moving = Some(m);
        en.scripted = true;
        if en.removed {
            en.removed = false;
            en.active = true;
        }
        Some(Wait::Move(e))
    }

    /// Execute one recorded action; returns what it waits for (None = finished at once).
    fn start(&mut self, a: &RecordedAction, host: &mut EngineHost, scene: &Scene) -> Option<Wait> {
        use RecordedAction as A;
        let tick = host.tick;
        match *a {
            A::Timer { ticks } => Some(Wait::Until(tick + ticks.max(0) as u64)),
            A::DisplayPopupText { text_id } => Some(Wait::Popup(host.open_popup(UiEvent::Popup { text: text_id }))),
            // Order 0xc (`RecordPlayDialog` 0x572a20, field 0x12 = dialogue index) runs
            // `FUN_0052b100` from the sequence executor `FUN_004ca410`: the same modal `.red`
            // dialogue menu as `ShowDialogBox` (#17, `FUN_0052b070` → `FUN_0052b260`), then the
            // element ends at once [bin]. It is not a hint popup: queue it as a dialogue box (the
            // session pauses the simulation while the menu is open).
            A::PlayDialog { text_id } => {
                host.dialog_boxes.push(text_id);
                None
            }
            A::Speak { human: actor, text_id } | A::SpeakPC { pc: actor, text_id, .. } => {
                let speaker = Self::ent(host, actor);
                host.ui_events.push(UiEvent::Speech { speaker, text: text_id });
                Some(Wait::Until(tick + SPEECH_TICKS))
            }
            A::JumpCameraTo { location } => {
                if let Some(p) = host.world.location_pos(location) {
                    host.camera_to(p, None);
                }
                None
            }
            A::ScrollCameraTo { location } | A::MoveCameraTo { location, .. } => {
                let speed = match *a {
                    A::MoveCameraTo { speed, .. } => speed.max(1) as f32 * CAMERA_SPEED_UNIT,
                    _ => SCROLL_SPEED,
                };
                let p = host.world.location_pos(location)?;
                host.camera_to(p, Some(speed));
                host.camera.moving.is_some().then_some(Wait::Camera)
            }
            A::SetZoom { zoom } => {
                host.camera.zoom = Some(zoom);
                None
            }
            A::LockCameraOn { actor } => {
                host.camera.lock = Self::ent(host, actor);
                None
            }
            A::ClearCameraLock => {
                host.camera.lock = None;
                None
            }
            A::SendMessage { target, msg } => {
                Self::message(host, target, msg, 0, 0);
                None
            }
            A::SendMessageWithArguments { target, msg, arg1, arg2 } => {
                Self::message(host, target, msg, arg1, arg2);
                None
            }
            A::Move { actor, location, style } => {
                let p = host.world.location_pos(location)?;
                Self::start_move(host, actor, p, style, Arrival::Stand, 0.0)
            }
            A::MoveAndFace { actor, location, dir, style } => {
                let p = host.world.location_pos(location)?;
                Self::start_move(host, actor, p, style, Arrival::Face((dir & 15) as u8), 0.0)
            }
            A::MoveNear { actor, location, style, distance } => {
                let p = host.world.location_pos(location)?;
                Self::start_move(host, actor, p, style, Arrival::Stand, distance.max(0) as f32)
            }
            A::EnterBuilding { actor, location, style } => {
                let p = host.world.location_pos(location)?;
                Self::start_move(host, actor, p, style, Arrival::EnterBuilding, 0.0)
            }
            A::SeekActor { actor, target, style, distance } => {
                let p = Self::ent(host, target).map(|t| host.world.entities[t].pos)?;
                Self::start_move(host, actor, p, style, Arrival::Stand, distance)
            }
            A::SeekActorMessage { actor, target, style, distance, msg_target, msg } => {
                let p = Self::ent(host, target).map(|t| host.world.entities[t].pos)?;
                let to = (msg_target != 0).then(|| Self::ent(host, msg_target)).flatten();
                Self::start_move(host, actor, p, style, Arrival::Message(to, msg, 0, 0), distance)
            }
            A::SeekActorMessageWithArguments { actor, target, style, distance, msg_target, msg, arg1, arg2 } => {
                let p = Self::ent(host, target).map(|t| host.world.entities[t].pos)?;
                let to = (msg_target != 0).then(|| Self::ent(host, msg_target)).flatten();
                Self::start_move(host, actor, p, style, Arrival::Message(to, msg, arg1, arg2), distance)
            }
            A::EnterGame { actor, location, dir, .. } => {
                let p = host.world.location_pos(location);
                if let Some(e) = Self::ent(host, actor) {
                    let en = &mut host.world.entities[e];
                    if let Some(p) = p {
                        en.pos = p;
                    }
                    if dir >= 0 {
                        en.dir = (dir & 15) as u8;
                    }
                    (en.active, en.removed, en.scripted, en.moving) = (true, false, true, None);
                }
                None
            }
            A::TurnTo { actor, location } => {
                let p = host.world.location_pos(location)?;
                let e = Self::ent(host, actor)?;
                let en = &mut host.world.entities[e];
                let (dx, dy) = (p.0 - en.pos.0, p.1 - en.pos.1);
                if dx != 0.0 || dy != 0.0 {
                    en.dir = anim::dir_from_vector(dx, dy);
                    en.scripted = true;
                }
                None
            }
            A::PlayAnim { actor, anim_id } | A::PlayAnimFreeze { actor, anim_id } => {
                let e = Self::ent(host, actor)?;
                let mode = if matches!(a, A::PlayAnim { .. }) { AnimMode::Once } else { AnimMode::Freeze };
                let t = Self::anim_ticks(host, scene, e, anim_id);
                Self::set_anim(host, e, anim_id, mode);
                (t > 0).then_some(Wait::Until(tick + t))
            }
            A::PlayAnimLoop { actor, anim_id } => {
                let e = Self::ent(host, actor)?;
                Self::set_anim(host, e, anim_id, AnimMode::Loop);
                None
            }
            A::LockAI { actor } | A::UnlockAI { actor } => {
                let lock = matches!(a, A::LockAI { .. });
                if let Some(e) = Self::ent(host, actor) {
                    let en = &mut host.world.entities[e];
                    (en.ai_locked, en.ai_lock_queues) = (lock, false);
                    if !lock {
                        en.release_to_ai();
                    }
                }
                None
            }
            A::LockUser => {
                host.user_locked = true;
                None
            }
            A::UnlockUser => {
                host.user_locked = false;
                None
            }
            A::FreezeAll { freeze } => {
                host.frozen = freeze;
                None
            }
            A::UnBlip { actor } => {
                if let Some(e) = Self::ent(host, actor) {
                    host.world.entities[e].blipped = false;
                }
                None
            }
            A::CharacterAvailable { pc, available } => {
                if let Some(e) = Self::ent(host, pc) {
                    host.world.entities[e].character_available = available;
                }
                None
            }
            A::RestartAnimation { anim } => {
                if let Some(e) = Self::ent(host, anim) {
                    host.world.entities[e].active = true;
                }
                None
            }
            A::ActionAvailable { pc, action, available } => {
                if let Some(e) = Self::ent(host, pc) {
                    host.set_action_available(e, action, available);
                }
                None
            }
            A::DisplayMap { state } => {
                host.set_map_displayed(state);
                None
            }
            A::Action { actor, action, arg } => {
                let e = Self::ent(host, actor)?;
                let face_target = |host: &mut EngineHost| {
                    if let Some(t) = usize::try_from(arg).ok().filter(|&t| t < host.world.entities.len()) {
                        let (dx, dy) = (
                            host.world.entities[t].pos.0 - host.world.entities[e].pos.0,
                            host.world.entities[t].pos.1 - host.world.entities[e].pos.1,
                        );
                        if dx != 0.0 || dy != 0.0 {
                            host.world.entities[e].dir = anim::dir_from_vector(dx, dy);
                        }
                    }
                };
                let play_once = |host: &mut EngineHost, anim_id: i32| -> Option<Wait> {
                    let t = Self::anim_ticks(host, scene, e, anim_id);
                    if t > 0 {
                        Self::set_anim(host, e, anim_id, AnimMode::Once);
                        Some(Wait::Until(tick + t))
                    } else {
                        host.world.entities[e].scripted = true;
                        None
                    }
                };
                match action {
                    // 0 -> order 0xa1: stand / get up from KO.
                    0 => {
                        let en = &mut host.world.entities[e];
                        let was_ko = en.ko;
                        en.anim = None;
                        en.ko = false;
                        en.scripted = true;
                        if was_ko {
                            play_once(host, crate::actions::ids::GET_UP as i32)
                        } else {
                            None
                        }
                    }
                    // 1 -> order 0x1a: face direction `arg & 15`.
                    1 => {
                        let en = &mut host.world.entities[e];
                        if arg >= 0 {
                            en.dir = (arg & 15) as u8;
                            en.scripted = true;
                        }
                        None
                    }
                    // 2 -> order 0x1d: crouch.
                    2 => {
                        host.world.entities[e].action_state = 10;
                        play_once(host, crate::actions::ids::CROUCH_DOWN as i32)
                    }
                    // 3 -> order 0x22: stand up.
                    3 => {
                        host.world.entities[e].action_state = 1;
                        play_once(host, crate::actions::ids::STAND_UP as i32)
                    }
                    // 4 -> order 0xb2: bow shoot at antagonist `arg`.
                    // 5 -> order 0x32: sword draw / strike against antagonist `arg`.
                    // Against the camp's combat trainer, element 0x32 starts a sword-stance bout
                    // (`super::host::Spar`) that the runtime plays out until action 6 [bin; eng].
                    5 if usize::try_from(arg)
                        .ok()
                        .and_then(|t| host.world.entities.get(t))
                        .is_some_and(|t| t.combat_trainer && t.present()) =>
                    {
                        face_target(host);
                        let opponent = arg as usize;
                        host.spars.insert(e, super::host::Spar { opponent, phase: 0, until: tick, strike: 59 });
                        host.world.entities[e].scripted = true;
                        None
                    }
                    4 | 5 => {
                        face_target(host);
                        let anim_id = if action == 4 {
                            crate::actions::ids::BOW_SHOOT as i32
                        } else {
                            crate::actions::ids::SWORD_STRIKE_FIRST as i32
                        };
                        play_once(host, anim_id)
                    }
                    // 6 -> order 0x33: end combat / stand; 7 -> order 0x34: sword guard stance.
                    6 | 7 => {
                        if let Some(sp) = host.spars.remove(&e) {
                            super::runtime::end_spar_opponent(host, sp.opponent);
                        }
                        let en = &mut host.world.entities[e];
                        en.anim = None;
                        en.scripted = true;
                        None
                    }
                    // 8..=16 -> orders 0x3b..=0x43: sword strike slots 0..=8 against `arg`.
                    8..=16 => {
                        face_target(host);
                        let strike = crate::actions::ids::SWORD_STRIKE_FIRST as i32 + (action - 8);
                        let anim_id = if Self::anim_ticks(host, scene, e, strike) > 0 {
                            strike
                        } else {
                            crate::actions::ids::SWORD_STRIKE_FIRST as i32
                        };
                        play_once(host, anim_id)
                    }
                    // 17 -> order 0x87: draw bow; 18 -> order 0x88: put bow away.
                    17 => play_once(host, crate::actions::ids::BOW_DRAW as i32),
                    18 => play_once(host, crate::actions::ids::BOW_PUT_AWAY as i32),
                    // 19 -> order 0x20: remark / talk posture.
                    19 => {
                        host.world.entities[e].scripted = true;
                        None
                    }
                    // 20 -> order 0x4d: kneel / bend over posture.
                    20 => play_once(host, crate::actions::ids::KNEEL_DOWN as i32),
                    _ => {
                        host.world.entities[e].scripted = true;
                        host.log_unknown_record_action(action);
                        None
                    }
                }
            }
            A::ReplaceAnim { actor, old_anim_id, new_anim_id } => {
                if let (Some(e), Ok(from), Ok(to)) =
                    (Self::ent(host, actor), u16::try_from(old_anim_id), u16::try_from(new_anim_id))
                {
                    host.replace_anim(e, from, to);
                }
                None
            }
            A::RestoreAnim { actor, anim_id } => {
                if let (Some(e), Ok(id)) = (Self::ent(host, actor), u16::try_from(anim_id)) {
                    host.restore_anim(e, id);
                }
                None
            }
            A::TakeCorpse { pc, corpse, run } => {
                let e = Self::ent(host, pc)?;
                let c = Self::ent(host, corpse)?;
                let p = host.world.entities[c].pos;
                host.take_corpse(e, c);
                Self::start_move(host, pc, p, i32::from(run), Arrival::Stand, 0.0)
            }
            A::LeaveCorpse { pc } => {
                if let Some(e) = Self::ent(host, pc) {
                    let pos = host.world.entities[e].pos;
                    if let Some(c) = host.leave_corpse(e)
                        && let Some(body) = host.world.entities.get_mut(c)
                    {
                        body.pos = pos;
                        body.removed = false;
                        body.active = true;
                    }
                }
                None
            }
            // Mobile elements: `id` indexes the cart list `engine+0x497c` (`FUN_005783b0`: order types
            // 0x9c start, 0x9e activate, ...). Start/activate let the cart drive its RAIL path,
            // stop/deactivate hold it **[I: start/stop vs activate/deactivate; only the latter pair is
            // used by the shipped scripts]**. The runtime pushes the cart entity's `active` into the scene.
            A::StartMobileElement { id } | A::ActiveMobileElement { id } | A::StopMobileElement { id } | A::DeactivateMobileElement { id } => {
                let on = matches!(a, A::StartMobileElement { .. } | A::ActiveMobileElement { .. });
                match usize::try_from(id).ok().and_then(|k| host.world.slot_entity(EntityKind::Cart, k)) {
                    Some(e) => host.world.entities[e].active = on,
                    None => host.diag(format!("mobile element {id} out of range")),
                }
                None
            }
        }
    }

    fn message(host: &mut EngineHost, target: u32, msg: i32, a1: i32, a2: i32) {
        let target = if target == 0 { None } else { Self::ent(host, target) };
        host.messages.push_back(Message { target, msg, a1, a2 });
    }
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
        | A::SeekActorMessageWithArguments { actor, .. } => Some(actor),
        A::TakeCorpse { pc, .. } | A::LeaveCorpse { pc } => Some(pc),
        _ => None,
    }
}

/// A scripted move ended: stand, face, enter the building or send the arrival message.
pub fn arrive(en: &mut super::world::Entity, msgs: &mut Vec<Message>) {
    let Some(m) = en.moving.take() else { return };
    en.anim = None;
    match m.arrival {
        Arrival::Stand => {}
        Arrival::Face(d) => en.dir = d,
        Arrival::EnterBuilding => en.building = Some(usize::MAX),
        Arrival::Message(t, msg, a1, a2) => msgs.push(Message { target: t, msg, a1, a2 }),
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
    // Camera scroll.
    if let (Some(pos), Some((to, speed))) = (host.camera.pos, host.camera.moving) {
        let (dx, dy) = (to.0 - pos.0, to.1 - pos.1);
        let d = dx.hypot(dy);
        if d <= speed {
            host.camera.pos = Some(to);
            host.camera.moving = None;
        } else {
            host.camera.pos = Some((pos.0 + dx / d * speed, pos.1 + dy / d * speed));
        }
    }
    if let Some(e) = host.camera.lock.and_then(|e| host.world.entities.get(e)) {
        host.camera.pos = Some(e.pos);
    }
}

impl Player {
    pub fn serialize_state(&self, w: &mut crate::save::codec::BinWriter) {
        w.usize(self.finished);
        w.vec(&self.running, |w, r| {
            crate::save::codec::write_sequence(w, &r.seq);
            w.opt(r.level.as_ref(), |w, &lv| w.u32(lv));
            w.vec(&r.waits, |w, wt| match *wt {
                Wait::Until(t) => { w.u8(0); w.u64(t); }
                Wait::Popup(s) => { w.u8(1); w.u64(s); }
                Wait::Move(e) => { w.u8(2); w.usize(e); }
                Wait::Camera => { w.u8(3); }
            });
        });
    }

    pub fn restore_state(&mut self, r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<()> {
        self.finished = r.usize()?;
        self.running = r.vec(|r| {
            let seq = crate::save::codec::read_sequence(r)?;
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
