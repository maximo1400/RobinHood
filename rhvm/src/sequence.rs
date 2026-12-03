//! Recorded action sequences (`BeginSequence` / `Record*` / `EndSequence`).
//!
//! Mission scripts have no `yield`/`wait` bytecode opcode; instead, timed cutscenes and
//! multi-step scripted behaviors are constructed via `BeginSequence` (#30),
//! `IncrementSequenceLevel` (#32), one or more `Record*` natives, and `EndSequence` (#31).
//! Each [`Sequence`] is a list of [`SequenceStep`]s tagged with their execution level.

use core::fmt;

use crate::value::NativeArg;

/// A single action recorded into a [`Sequence`] via one of the 44 `Record*` natives.
#[derive(Clone, Debug, PartialEq)]
pub enum RecordedAction {
    /// #33 `RecordScrollCameraTo(location)`
    ScrollCameraTo { location: u32 },
    /// #34 `RecordJumpCameraTo(location)`
    JumpCameraTo { location: u32 },
    /// #35 `RecordSetZoom(float)`
    SetZoom { zoom: f32 },
    /// #36 `RecordDisplayMap(int)`
    DisplayMap { state: i32 },
    /// #37 `RecordActionAvailable(pc, action, bool)`
    ActionAvailable { pc: u32, action: i32, available: bool },
    /// #38 `RecordCharacterAvailable(pc, bool)`
    CharacterAvailable { pc: u32, available: bool },
    /// #39 `RecordLockCameraOn(actor)`
    LockCameraOn { actor: u32 },
    /// #40 `RecordClearCameraLock()`
    ClearCameraLock,
    /// #41 `RecordPlayDialog(text)`
    PlayDialog { text_id: i32 },
    /// #42 `RecordMoveCameraTo(location, int)`
    MoveCameraTo { location: u32, speed: i32 },
    /// #43 `RecordSendMessage(actor, msg)`
    SendMessage { target: u32, msg: i32 },
    /// #44 `RecordSendMessageWithArguments(actor, msg, int, int)`
    SendMessageWithArguments { target: u32, msg: i32, arg1: i32, arg2: i32 },
    /// #45 `RecordMove(actor, location, style)`
    Move { actor: u32, location: u32, style: i32 },
    /// #46 `RecordEnterGame(actor, location, dir, style)`
    EnterGame { actor: u32, location: u32, dir: i32, style: i32 },
    /// #47 `RecordMoveAndFace(actor, location, dir, style)`
    MoveAndFace { actor: u32, location: u32, dir: i32, style: i32 },
    /// #48 `RecordTurnTo(actor, location)`
    TurnTo { actor: u32, location: u32 },
    /// #49 `RecordPlayAnim(actor, anim_id)`
    PlayAnim { actor: u32, anim_id: i32 },
    /// #50 `RecordPlayAnimLoop(actor, anim_id)`
    PlayAnimLoop { actor: u32, anim_id: i32 },
    /// #51 `RecordPlayAnimFreeze(actor, anim_id)`
    PlayAnimFreeze { actor: u32, anim_id: i32 },
    /// #52 `RecordLockAI(actor)`
    LockAI { actor: u32 },
    /// #53 `RecordUnlockAI(actor)`
    UnlockAI { actor: u32 },
    /// #54 `RecordLockUser()`
    LockUser,
    /// #55 `RecordUnLockUser()`
    UnlockUser,
    /// #56 `RecordTimer(int)`
    Timer { ticks: i32 },
    /// #57 `RecordSeekActor(actor, actor, style, float)`
    SeekActor { actor: u32, target: u32, style: i32, distance: f32 },
    /// #59 `RecordAction(actor, action, int)`
    Action { actor: u32, action: i32, arg: i32 },
    /// #60 `RecordReplaceAnim(actor, anim_id, anim_id)`
    ReplaceAnim { actor: u32, old_anim_id: i32, new_anim_id: i32 },
    /// #61 `RecordRestoreAnim(actor, anim_id)`
    RestoreAnim { actor: u32, anim_id: i32 },
    /// #62 `RecordSpeakPC(pc, text, int)`
    SpeakPC { pc: u32, text_id: i32, arg: i32 },
    /// #63 `RecordTakeCorpse(pc, actor, bool)`
    TakeCorpse { pc: u32, corpse: u32, run: bool },
    /// #64 `RecordEnterBuilding(actor, location, style)`
    EnterBuilding { actor: u32, location: u32, style: i32 },
    /// #65 `RecordLeaveCorpse(pc)`
    LeaveCorpse { pc: u32 },
    /// #66 `RecordRestartAnimation(anim)`
    RestartAnimation { anim: u32 },
    /// #67 `RecordStartMobileElement(int)`
    StartMobileElement { id: i32 },
    /// #68 `RecordStopMobileElement(int)`
    StopMobileElement { id: i32 },
    /// #69 `RecordSpeak(human, text)`
    Speak { human: u32, text_id: i32 },
    /// #70 `RecordSeekActorMessage(actor, actor, style, float, actor, msg)`
    SeekActorMessage {
        actor: u32,
        target: u32,
        style: i32,
        distance: f32,
        msg_target: u32,
        msg: i32,
    },
    /// #71 `RecordSeekActorMessageWithArguments(actor, actor, style, float, actor, msg, int, int)`
    SeekActorMessageWithArguments {
        actor: u32,
        target: u32,
        style: i32,
        distance: f32,
        msg_target: u32,
        msg: i32,
        arg1: i32,
        arg2: i32,
    },
    /// #72 `RecordActiveMobileElement(int)`
    ActiveMobileElement { id: i32 },
    /// #73 `RecordDeactivateMobileElement(int)`
    DeactivateMobileElement { id: i32 },
    /// #203 `RecordDisplayPopupText(text)`
    DisplayPopupText { text_id: i32 },
    /// #212 `RecordMoveNear(actor, location, style, int)`
    MoveNear { actor: u32, location: u32, style: i32, distance: i32 },
    /// #226 `RecordFreezeAll(bool)`
    FreezeAll { freeze: bool },
    /// #243 `RecordUnBlip(actor)`
    UnBlip { actor: u32 },
}

impl RecordedAction {
    /// Converts a `Record*` native call `(index, args)` into a [`RecordedAction`], if applicable.
    pub fn from_native(index: u16, args: &[NativeArg]) -> Option<Self> {
        let action = match index {
            33 => Self::ScrollCameraTo { location: args.first()?.as_handle() },
            34 => Self::JumpCameraTo { location: args.first()?.as_handle() },
            35 => Self::SetZoom { zoom: args.first()?.as_f32() },
            36 => Self::DisplayMap { state: args.first()?.as_i32() },
            37 => Self::ActionAvailable {
                pc: args.first()?.as_handle(),
                action: args.get(1)?.as_i32(),
                available: args.get(2)?.as_bool(),
            },
            38 => Self::CharacterAvailable {
                pc: args.first()?.as_handle(),
                available: args.get(1)?.as_bool(),
            },
            39 => Self::LockCameraOn { actor: args.first()?.as_handle() },
            40 => Self::ClearCameraLock,
            41 => Self::PlayDialog { text_id: args.first()?.as_i32() },
            42 => Self::MoveCameraTo {
                location: args.first()?.as_handle(),
                speed: args.get(1)?.as_i32(),
            },
            43 => Self::SendMessage {
                target: args.first()?.as_handle(),
                msg: args.get(1)?.as_i32(),
            },
            44 => Self::SendMessageWithArguments {
                target: args.first()?.as_handle(),
                msg: args.get(1)?.as_i32(),
                arg1: args.get(2)?.as_i32(),
                arg2: args.get(3)?.as_i32(),
            },
            45 => Self::Move {
                actor: args.first()?.as_handle(),
                location: args.get(1)?.as_handle(),
                style: args.get(2)?.as_i32(),
            },
            46 => Self::EnterGame {
                actor: args.first()?.as_handle(),
                location: args.get(1)?.as_handle(),
                dir: args.get(2)?.as_i32(),
                style: args.get(3)?.as_i32(),
            },
            47 => Self::MoveAndFace {
                actor: args.first()?.as_handle(),
                location: args.get(1)?.as_handle(),
                dir: args.get(2)?.as_i32(),
                style: args.get(3)?.as_i32(),
            },
            48 => Self::TurnTo {
                actor: args.first()?.as_handle(),
                location: args.get(1)?.as_handle(),
            },
            49 => Self::PlayAnim {
                actor: args.first()?.as_handle(),
                anim_id: args.get(1)?.as_i32(),
            },
            50 => Self::PlayAnimLoop {
                actor: args.first()?.as_handle(),
                anim_id: args.get(1)?.as_i32(),
            },
            51 => Self::PlayAnimFreeze {
                actor: args.first()?.as_handle(),
                anim_id: args.get(1)?.as_i32(),
            },
            52 => Self::LockAI { actor: args.first()?.as_handle() },
            53 => Self::UnlockAI { actor: args.first()?.as_handle() },
            54 => Self::LockUser,
            55 => Self::UnlockUser,
            56 => Self::Timer { ticks: args.first()?.as_i32() },
            57 => Self::SeekActor {
                actor: args.first()?.as_handle(),
                target: args.get(1)?.as_handle(),
                style: args.get(2)?.as_i32(),
                distance: args.get(3)?.as_f32(),
            },
            59 => Self::Action {
                actor: args.first()?.as_handle(),
                action: args.get(1)?.as_i32(),
                arg: args.get(2)?.as_i32(),
            },
            60 => Self::ReplaceAnim {
                actor: args.first()?.as_handle(),
                old_anim_id: args.get(1)?.as_i32(),
                new_anim_id: args.get(2)?.as_i32(),
            },
            61 => Self::RestoreAnim {
                actor: args.first()?.as_handle(),
                anim_id: args.get(1)?.as_i32(),
            },
            62 => Self::SpeakPC {
                pc: args.first()?.as_handle(),
                text_id: args.get(1)?.as_i32(),
                arg: args.get(2)?.as_i32(),
            },
            63 => Self::TakeCorpse {
                pc: args.first()?.as_handle(),
                corpse: args.get(1)?.as_handle(),
                run: args.get(2)?.as_bool(),
            },
            64 => Self::EnterBuilding {
                actor: args.first()?.as_handle(),
                location: args.get(1)?.as_handle(),
                style: args.get(2)?.as_i32(),
            },
            65 => Self::LeaveCorpse { pc: args.first()?.as_handle() },
            66 => Self::RestartAnimation { anim: args.first()?.as_handle() },
            67 => Self::StartMobileElement { id: args.first()?.as_i32() },
            68 => Self::StopMobileElement { id: args.first()?.as_i32() },
            69 => Self::Speak {
                human: args.first()?.as_handle(),
                text_id: args.get(1)?.as_i32(),
            },
            70 => Self::SeekActorMessage {
                actor: args.first()?.as_handle(),
                target: args.get(1)?.as_handle(),
                style: args.get(2)?.as_i32(),
                distance: args.get(3)?.as_f32(),
                msg_target: args.get(4)?.as_handle(),
                msg: args.get(5)?.as_i32(),
            },
            71 => Self::SeekActorMessageWithArguments {
                actor: args.first()?.as_handle(),
                target: args.get(1)?.as_handle(),
                style: args.get(2)?.as_i32(),
                distance: args.get(3)?.as_f32(),
                msg_target: args.get(4)?.as_handle(),
                msg: args.get(5)?.as_i32(),
                arg1: args.get(6)?.as_i32(),
                arg2: args.get(7)?.as_i32(),
            },
            72 => Self::ActiveMobileElement { id: args.first()?.as_i32() },
            73 => Self::DeactivateMobileElement { id: args.first()?.as_i32() },
            203 => Self::DisplayPopupText { text_id: args.first()?.as_i32() },
            212 => Self::MoveNear {
                actor: args.first()?.as_handle(),
                location: args.get(1)?.as_handle(),
                style: args.get(2)?.as_i32(),
                distance: args.get(3)?.as_i32(),
            },
            226 => Self::FreezeAll { freeze: args.first()?.as_bool() },
            243 => Self::UnBlip { actor: args.first()?.as_handle() },
            _ => return None,
        };
        Some(action)
    }
}

/// One step inside a [`Sequence`], tagged with its sequence level.
///
/// Steps at the same `level` execute concurrently; `IncrementSequenceLevel` (#32) advances `level`.
#[derive(Clone, Debug, PartialEq)]
pub struct SequenceStep {
    pub level: u32,
    pub action: RecordedAction,
}

/// Complete recorded action sequence submitted on `EndSequence` (#31).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sequence {
    pub steps: Vec<SequenceStep>,
}

impl Sequence {
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn actions(&self) -> Vec<&RecordedAction> {
        self.steps.iter().map(|s| &s.action).collect()
    }
}

impl fmt::Display for Sequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Sequence({} steps):", self.steps.len())?;
        for step in &self.steps {
            writeln!(f, "  [L{}] {:?}", step.level, step.action)?;
        }
        Ok(())
    }
}

/// Accumulates `Record*` actions between `BeginSequence` (#30) and `EndSequence` (#31).
#[derive(Clone, Debug, Default)]
pub struct SequenceBuilder {
    level: u32,
    steps: Vec<SequenceStep>,
}

impl SequenceBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn level(&self) -> u32 {
        self.level
    }

    pub fn increment_level(&mut self) -> u32 {
        self.level += 1;
        self.level
    }

    pub fn push(&mut self, action: RecordedAction) {
        self.steps.push(SequenceStep { level: self.level, action });
    }

    pub fn finish(self) -> Sequence {
        Sequence { steps: self.steps }
    }
}
