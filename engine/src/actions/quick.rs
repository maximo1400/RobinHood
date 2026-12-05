//! Recorded player command sequences, controlled by the three QuickAction keyset slots.

use super::Order;
use crate::scene::Scene;
use std::collections::VecDeque;

const MAX_RECORDED_COMMANDS: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum QuickCommand {
    Move { heroes: Vec<usize>, target: (f32, f32), run: bool },
    Action { hero: usize, order: Order, target: usize },
    Context { hero: usize, target: usize, modifier: bool },
    Collect { hero: usize, scroll: usize },
}

impl QuickCommand {
    fn heroes(&self) -> Vec<usize> {
        match self {
            Self::Move { heroes, .. } => heroes.clone(),
            Self::Action { hero, .. } | Self::Context { hero, .. } | Self::Collect { hero, .. } => vec![*hero],
        }
    }
}

/// One captured sequence and its current playback queue.
#[derive(Debug, Default)]
pub struct QuickActions {
    pending_recording: Vec<QuickCommand>,
    saved: Vec<QuickCommand>,
    playback: VecDeque<QuickCommand>,
    wait_for: Vec<usize>,
}

impl QuickActions {
    /// Add a successful player order to the sequence waiting to be saved.
    pub fn record(&mut self, command: QuickCommand) -> bool {
        if self.pending_recording.len() == MAX_RECORDED_COMMANDS {
            return false;
        }
        self.pending_recording.push(command);
        true
    }

    /// Save the accumulated commands for playback, replacing the previous quick action.
    pub fn save(&mut self) -> bool {
        if self.pending_recording.is_empty() {
            return false;
        }
        self.saved.clone_from(&self.pending_recording);
        self.pending_recording.clear();
        true
    }

    /// Start the saved sequence, unless no sequence has been saved yet.
    pub fn start(&mut self) -> bool {
        if self.saved.is_empty() || self.is_playing() {
            return false;
        }
        self.playback = self.saved.iter().cloned().collect();
        self.wait_for.clear();
        true
    }

    /// Remove captured, saved, and queued commands.
    pub fn clear(&mut self) {
        self.pending_recording.clear();
        self.saved.clear();
        self.playback.clear();
        self.wait_for.clear();
    }

    pub fn has_saved(&self) -> bool {
        !self.saved.is_empty()
    }

    pub fn has_pending(&self) -> bool {
        !self.pending_recording.is_empty()
    }

    pub fn is_playing(&self) -> bool {
        !self.playback.is_empty() || !self.wait_for.is_empty()
    }

    /// Take the next command once all heroes from the preceding command are idle.
    pub fn next(&mut self, scene: &Scene) -> Option<QuickCommand> {
        self.next_when(|hero| {
            scene.actions.heroes.get(&hero).is_some_and(|h| h.busy())
                || scene.sprites.get(hero).and_then(|s| s.motion.as_deref()).is_some_and(|m| m.is_moving())
        })
    }

    fn next_when(&mut self, mut is_busy: impl FnMut(usize) -> bool) -> Option<QuickCommand> {
        if self.wait_for.iter().copied().any(&mut is_busy) {
            return None;
        }
        self.wait_for.clear();
        let command = self.playback.pop_front()?;
        self.wait_for = command.heroes();
        Some(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_start_and_clear_control_the_saved_sequence() {
        let mut quick = QuickActions::default();
        let command = QuickCommand::Move { heroes: vec![2], target: (40.0, 60.0), run: true };
        assert!(!quick.save());
        assert!(quick.record(command.clone()));
        assert!(quick.save());
        assert!(quick.start());
        assert!(quick.is_playing());
        quick.clear();
        assert!(!quick.start());
        assert!(!quick.is_playing());
    }

    #[test]
    fn playback_waits_for_each_command_to_finish() {
        let mut quick = QuickActions::default();
        let first = QuickCommand::Move { heroes: vec![2], target: (40.0, 60.0), run: true };
        let second = QuickCommand::Action { hero: 2, order: Order::Punch, target: 4 };
        assert!(quick.record(first.clone()));
        assert!(quick.record(second.clone()));
        assert!(quick.save());
        assert!(quick.start());
        assert_eq!(quick.next_when(|_| false), Some(first));
        assert!(quick.next_when(|_| true).is_none());
        assert_eq!(quick.next_when(|_| false), Some(second));
        assert!(quick.next_when(|_| false).is_none());
    }

    #[test]
    fn recording_has_a_bounded_capacity() {
        let mut quick = QuickActions::default();
        let command = QuickCommand::Move { heroes: vec![0], target: (0.0, 0.0), run: false };
        for _ in 0..MAX_RECORDED_COMMANDS {
            assert!(quick.record(command.clone()));
        }
        assert!(!quick.record(command));
    }
}
