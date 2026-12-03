//! Mission scripts in the engine: the `.scb` VM (`rhvm`) wired to the scene.
//!
//! - [`world`]: script-side model (actor / location / patch / gate index spaces, entity state);
//! - [`host`]: [`host::EngineHost`], the `NativeHost` for the 265 natives;
//! - [`player`]: plays recorded `BeginSequence`/`Record*` sequences level by level;
//! - [`runtime`]: [`runtime::ScriptRuntime`] runs startup and per-tick events and applies the
//!   result to [`crate::scene::Scene`] sprites.
//!
//! Semantics and their Game.exe evidence: `notes/script-runtime.md`.

pub mod host;
pub mod player;
pub mod runtime;
pub mod world;

pub use host::{EngineHost, Outcome, SoundEvent, UiEvent};
pub use runtime::ScriptRuntime;

#[cfg(test)]
mod tests;
