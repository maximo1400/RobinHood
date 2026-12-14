//! Recorded action sequences: scripts have no wait opcode, so timed scenes are recorded with
//! `BeginSequence` (#30), `Record*`, `IncrementSequenceLevel` (#32) and `EndSequence` (#31).

use core::fmt;

use crate::natives_table::native_sig;
use crate::value::NativeArg;

/// A field of a [`RecordedAction`] from the raw argument of its native.
trait Field: Copy {
    fn from_raw(raw: u32) -> Self;
    fn to_raw(self) -> u32;
}

macro_rules! field {
    ($ty:ty, $raw:ident => $from:expr, $val:ident => $to:expr) => {
        impl Field for $ty {
            fn from_raw($raw: u32) -> Self {
                $from
            }
            fn to_raw(self) -> u32 {
                let $val = self;
                $to
            }
        }
    };
}
field!(u32, raw => raw, v => v);
field!(i32, raw => raw as i32, v => v as u32);
field!(bool, raw => raw != 0, v => u32::from(v));
field!(f32, raw => f32::from_bits(raw), v => v.to_bits());

/// The table of `Record*` natives: number, name without `Record`, arguments in order (`u32` = handle).
macro_rules! recorded_actions {
    ($($index:literal $name:ident { $($field:ident: $ty:ident),* })*) => {
        /// One action recorded into a [`Sequence`] by a `Record*` native.
        #[derive(Clone, Debug, PartialEq)]
        pub enum RecordedAction {
            $($name { $($field: $ty),* },)*
        }

        impl RecordedAction {
            /// The natives that record an action, in the order of the variants.
            pub const NATIVES: &[u16] = &[$($index),*];

            /// The action of `Record*` native `index`; `None` for any other native.
            pub fn from_native(index: u16, args: &[NativeArg]) -> Option<Self> {
                let mut raw = args.iter().map(|a| a.raw_u32());
                Some(match index {
                    $($index => Self::$name { $($field: Field::from_raw(raw.next()?)),* },)*
                    _ => return None,
                })
            }

            /// The native call that records this action (inverse of [`Self::from_native`]).
            pub fn to_native(&self) -> (u16, Vec<NativeArg>) {
                let (index, raw): (u16, Vec<u32>) = match *self {
                    $(Self::$name { $($field),* } => ($index, vec![$($field.to_raw()),*]),)*
                };
                let kinds = native_sig(index).map_or(&[][..], |s| s.args);
                (index, kinds.iter().zip(raw).map(|(&k, r)| NativeArg::from_raw(k, r)).collect())
            }
        }
    };
}

recorded_actions! {
    33 ScrollCameraTo { location: u32 }
    34 JumpCameraTo { location: u32 }
    35 SetZoom { zoom: f32 }
    36 DisplayMap { state: i32 }
    37 ActionAvailable { pc: u32, action: i32, available: bool }
    38 CharacterAvailable { pc: u32, available: bool }
    39 LockCameraOn { actor: u32 }
    40 ClearCameraLock {}
    41 PlayDialog { text_id: i32 }
    42 MoveCameraTo { location: u32, speed: i32 }
    43 SendMessage { target: u32, msg: i32 }
    44 SendMessageWithArguments { target: u32, msg: i32, arg1: i32, arg2: i32 }
    45 Move { actor: u32, location: u32, style: i32 }
    46 EnterGame { actor: u32, location: u32, dir: i32, style: i32 }
    47 MoveAndFace { actor: u32, location: u32, dir: i32, style: i32 }
    48 TurnTo { actor: u32, location: u32 }
    49 PlayAnim { actor: u32, anim_id: i32 }
    50 PlayAnimLoop { actor: u32, anim_id: i32 }
    51 PlayAnimFreeze { actor: u32, anim_id: i32 }
    52 LockAI { actor: u32 }
    53 UnlockAI { actor: u32 }
    54 LockUser {}
    55 UnlockUser {}
    56 Timer { ticks: i32 }
    57 SeekActor { actor: u32, target: u32, style: i32, distance: f32 }
    59 Action { actor: u32, action: i32, arg: i32 }
    60 ReplaceAnim { actor: u32, old_anim_id: i32, new_anim_id: i32 }
    61 RestoreAnim { actor: u32, anim_id: i32 }
    62 SpeakPC { pc: u32, text_id: i32, arg: i32 }
    63 TakeCorpse { pc: u32, corpse: u32, run: bool }
    64 EnterBuilding { actor: u32, location: u32, style: i32 }
    65 LeaveCorpse { pc: u32 }
    66 RestartAnimation { anim: u32 }
    67 StartMobileElement { id: i32 }
    68 StopMobileElement { id: i32 }
    69 Speak { human: u32, text_id: i32 }
    70 SeekActorMessage { actor: u32, target: u32, style: i32, distance: f32, msg_target: u32, msg: i32 }
    71 SeekActorMessageWithArguments {
        actor: u32, target: u32, style: i32, distance: f32, msg_target: u32, msg: i32, arg1: i32, arg2: i32
    }
    72 ActiveMobileElement { id: i32 }
    73 DeactivateMobileElement { id: i32 }
    203 DisplayPopupText { text_id: i32 }
    212 MoveNear { actor: u32, location: u32, style: i32, distance: i32 }
    226 FreezeAll { freeze: bool }
    243 UnBlip { actor: u32 }
}

/// One step of a [`Sequence`]; the steps of one `level` run together.
#[derive(Clone, Debug, PartialEq)]
pub struct SequenceStep {
    pub level: u32,
    pub action: RecordedAction,
}

/// What was recorded between `BeginSequence` and `EndSequence`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sequence {
    pub steps: Vec<SequenceStep>,
}

impl fmt::Display for Sequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Sequence({} steps):", self.steps.len())?;
        self.steps.iter().try_for_each(|s| writeln!(f, "  [L{}] {:?}", s.level, s.action))
    }
}
