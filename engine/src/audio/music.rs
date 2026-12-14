//! Dynamic mission music controller (`CampaignMission.music = [ambient, alarm, fight]`).
//!
//! Tracks the live tactical threat level of a [`Scene`] and crossfades smoothly between:
//! - [`MusicMood::Ambient`] (`music[0]`): calm stealth / exploration,
//! - [`MusicMood::Alarm`] (`music[1]`): guards alerted, seeking, or running to raise the alarm,
//! - [`MusicMood::Fight`] (`music[2]`): active combat (hero in swordfight or guard attacking).
//!
//! Asymmetric hysteresis and switch cooldowns prevent thrashing on momentary sight glitches or
//! brief pauses between melee exchanges, while respecting restored music tracks from mission saves.

use crate::actions::{NpcState, ids};
use crate::ai::{Role, main_state, sub};
use crate::audio::{Audio, level_music_name};
use crate::campaign::Campaign;
use crate::scene::Scene;

/// Ticks a higher mood (`Ambient -> Alarm/Fight`, `Alarm -> Fight`) must persist before switching
/// (0.2 s at 25 ticks/s) **[eng]**.
pub const ESCALATE_HOLD_TICKS: u64 = 5;
/// Ticks a lower mood (`Fight -> Alarm/Ambient`, `Alarm -> Ambient`) must persist continuously
/// before stepping down (5.0 s at 25 ticks/s) **[eng]**.
pub const DEESCALATE_HOLD_TICKS: u64 = 125;
/// Minimum ticks between any two dynamic music switches on escalation (1.0 s) **[eng]**.
pub const ESCALATE_COOLDOWN_TICKS: u64 = 25;
/// Minimum ticks between any two dynamic music switches on de-escalation (3.0 s) **[eng]**.
pub const DEESCALATE_COOLDOWN_TICKS: u64 = 75;

/// Crossfade time (seconds) when escalating into alarm or combat **[eng]**.
pub const ESCALATE_CROSSFADE_SECS: f32 = 0.8;
/// Crossfade time (seconds) when calming down from combat or alarm **[eng]**.
pub const DEESCALATE_CROSSFADE_SECS: f32 = 2.0;

/// Three-tier mission music mood matching `CampaignMission::music` `[ambient, alarm, fight]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MusicMood {
    Ambient = 0,
    Alarm = 1,
    Fight = 2,
}

impl MusicMood {
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Default `[ambient, alarm, fight]` tracks for a level/mode when the mission is not found in
/// `profile.cpf` or a slot is blank **[inf]**.
pub fn level_music_tracks(level: &str, mode: u32) -> [Option<String>; 3] {
    let amb = level_music_name(level, mode).map(str::to_string);
    let lower = level.to_ascii_lowercase();
    if lower == "sherwood" {
        return [amb.clone(), amb.clone(), amb];
    }
    if lower.starts_with("croisement") {
        return [
            amb,
            Some("Cross_Alarm".to_string()),
            Some("Cross_Fight".to_string()),
        ];
    }
    if matches!(lower.as_str(), "derby" | "leicester" | "lincoln" | "nottingham" | "york") {
        return [
            amb,
            Some("Cast_Alarm".to_string()),
            Some("Cast_Fight".to_string()),
        ];
    }
    [amb.clone(), amb.clone(), amb]
}

/// Resolve `[ambient, alarm, fight]` track names for `mission_name`, preferring the
/// `CampaignMission::music` table from `profile.cpf` and falling back per-slot to
/// [`level_music_tracks`].
pub fn resolve_mission_music(
    campaign: Option<&Campaign>,
    mission_name: &str,
    level: &str,
    mode: u32,
) -> [Option<String>; 3] {
    let fallback = level_music_tracks(level, mode);
    let Some(c) = campaign else {
        return fallback;
    };
    // Prefer the active campaign mission record if its file matches (handles duplicate stems),
    // otherwise look up by `.rhm` file stem.
    let rec = c
        .current
        .as_deref()
        .and_then(|id| c.by_id(id))
        .filter(|m| m.file.eq_ignore_ascii_case(mission_name))
        .or_else(|| c.by_file(mission_name));
    let Some(m) = rec else {
        return fallback;
    };
    let pick = |idx: usize| {
        let s = m.music[idx].trim();
        if !s.is_empty() {
            Some(s.to_string())
        } else {
            fallback[idx].clone()
        }
    };
    [pick(0), pick(1), pick(2)]
}

/// Classify the live mission threat mood from hero melee state and enemy AI states.
pub fn classify_mission_mood(scene: &Scene) -> MusicMood {
    // Any active hero executing a sword strike (anim 67..=75) triggers Fight immediately.
    let hero_fighting = scene.actions.heroes.iter().any(|(&sp, h)| {
        !scene.sprites.get(sp).is_none_or(|s| s.hidden)
            && !h.down()
            && h.action()
                .is_some_and(|a| (ids::SWORD_STRIKE_FIRST..=ids::SWORD_STRIKE_FIRST + 8).contains(&a))
    });
    if hero_fighting {
        return MusicMood::Fight;
    }

    let mut alarmed = false;
    for npc in &scene.ai.npcs {
        if scene.sprites.get(npc.sprite).is_none_or(|s| s.hidden) {
            continue;
        }
        if scene
            .actions
            .npcs
            .get(&npc.sprite)
            .is_some_and(|a| a.state != NpcState::Active || a.tied)
        {
            continue;
        }
        if npc.role == Role::Guard
            && matches!(npc.main, main_state::ATTACKING | main_state::MENACING)
        {
            return MusicMood::Fight;
        }
        if (npc.role == Role::Guard && npc.main == main_state::SEEKING)
            || (sub::CIVILIAN_RUNNING_TO_SOLDIER..=sub::CIVILIAN_REPORT_END).contains(&npc.sub)
        {
            alarmed = true;
        }
    }

    if alarmed {
        MusicMood::Alarm
    } else {
        MusicMood::Ambient
    }
}

/// Action requested by [`MissionMusic::step`] when a track crossfade should occur.
#[derive(Debug, Clone, PartialEq)]
pub struct MusicTransition {
    pub mood: MusicMood,
    pub track: String,
    pub crossfade_secs: f32,
}

/// Stateful mission music controller with asymmetric hysteresis and switch cooldowns.
#[derive(Debug, Clone)]
pub struct MissionMusic {
    tracks: [Option<String>; 3],
    current_mood: MusicMood,
    active_track: Option<String>,
    pending_mood: Option<(MusicMood, u64)>,
    last_switch_tick: u64,
    has_switched: bool,
}

impl MissionMusic {
    /// Start a fresh mission controller in [`MusicMood::Ambient`].
    pub fn new(tracks: [Option<String>; 3]) -> Self {
        let active_track = tracks[0].clone();
        Self {
            tracks,
            current_mood: MusicMood::Ambient,
            active_track,
            pending_mood: None,
            last_switch_tick: 0,
            has_switched: false,
        }
    }

    /// Initialize from a saved mission's restored track and tick so the saved track continues
    /// smoothly without restarting or immediately thrashing away on load.
    pub fn from_restored(
        tracks: [Option<String>; 3],
        saved_track: Option<&str>,
        tick: u64,
    ) -> Self {
        let inferred_mood = saved_track
            .and_then(|name| Self::mood_for_track(&tracks, name))
            .unwrap_or(MusicMood::Ambient);
        let active_track = saved_track
            .map(str::to_string)
            .or_else(|| tracks[inferred_mood.index()].clone())
            .or_else(|| tracks[0].clone());
        Self {
            tracks,
            current_mood: inferred_mood,
            active_track,
            pending_mood: None,
            last_switch_tick: tick,
            has_switched: saved_track.is_some(),
        }
    }

    fn mood_for_track(tracks: &[Option<String>; 3], name: &str) -> Option<MusicMood> {
        fn strip_wav(s: &str) -> &str {
            s.strip_suffix(".wav")
                .or_else(|| s.strip_suffix(".WAV"))
                .unwrap_or(s)
        }
        let target = strip_wav(name);
        // Check Ambient first so identical tracks (e.g. Sherwood = [Sherwood; 3]) stay Ambient.
        for mood in [MusicMood::Ambient, MusicMood::Alarm, MusicMood::Fight] {
            if tracks[mood.index()]
                .as_deref()
                .is_some_and(|t| strip_wav(t).eq_ignore_ascii_case(target))
            {
                return Some(mood);
            }
        }
        None
    }

    pub fn tracks(&self) -> &[Option<String>; 3] {
        &self.tracks
    }

    /// Track to start on initial mission load (ambient `music[0]`, if any).
    pub fn initial_track(&self) -> Option<&str> {
        self.tracks[0].as_deref()
    }

    pub fn current_mood(&self) -> MusicMood {
        self.current_mood
    }

    pub fn active_track(&self) -> Option<&str> {
        self.active_track.as_deref()
    }

    fn track_for(&self, mood: MusicMood) -> Option<&str> {
        self.tracks[mood.index()]
            .as_deref()
            .or_else(|| self.tracks[0].as_deref())
    }

    /// Advance the state machine to `tick` with observed `desired` mood.
    /// Returns `Some(MusicTransition)` only when the audio track actually needs to crossfade.
    pub fn step(&mut self, desired: MusicMood, tick: u64) -> Option<MusicTransition> {
        if desired == self.current_mood {
            self.pending_mood = None;
            return None;
        }

        let since_pending = match self.pending_mood {
            Some((m, since)) if m == desired => tick.saturating_sub(since),
            _ => {
                self.pending_mood = Some((desired, tick));
                0
            }
        };

        let escalating = desired > self.current_mood;
        let hold = if escalating { ESCALATE_HOLD_TICKS } else { DEESCALATE_HOLD_TICKS };
        if since_pending < hold {
            return None;
        }

        let cooldown = if escalating { ESCALATE_COOLDOWN_TICKS } else { DEESCALATE_COOLDOWN_TICKS };
        if self.has_switched && tick.saturating_sub(self.last_switch_tick) < cooldown {
            return None;
        }

        self.current_mood = desired;
        self.pending_mood = None;
        self.last_switch_tick = tick;
        self.has_switched = true;

        let next_track = self.track_for(desired)?.to_string();
        let same_track = self
            .active_track
            .as_deref()
            .is_some_and(|cur| cur.eq_ignore_ascii_case(&next_track));
        if same_track {
            return None;
        }

        let crossfade_secs = if escalating {
            ESCALATE_CROSSFADE_SECS
        } else {
            DEESCALATE_CROSSFADE_SECS
        };
        self.active_track = Some(next_track.clone());
        Some(MusicTransition {
            mood: desired,
            track: next_track,
            crossfade_secs,
        })
    }

    /// Observe `scene` at `tick` and crossfade `audio` if a transition fires.
    pub fn update(&mut self, scene: &Scene, tick: u64, audio: &mut Audio) -> Option<MusicTransition> {
        let desired = classify_mission_mood(scene);
        let tr = self.step(desired, tick)?;
        if let Err(e) = audio.play_music_with_crossfade(&tr.track, tr.crossfade_secs, true) {
            eprintln!("warning: dynamic music {:?}: {e:#}", tr.track);
        }
        Some(tr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    fn sample_tracks() -> [Option<String>; 3] {
        [
            Some("Lincoln_D".into()),
            Some("Cast_Alarm".into()),
            Some("Cast_Fight".into()),
        ]
    }

    #[test]
    fn hysteresis_escalates_promptly_and_deescalates_slowly_without_thrashing() {
        let mut mm = MissionMusic::new(sample_tracks());
        assert_eq!(mm.current_mood(), MusicMood::Ambient);

        // Brief 2-tick alarm spike does not trigger a switch.
        assert_eq!(mm.step(MusicMood::Alarm, 10), None);
        assert_eq!(mm.step(MusicMood::Alarm, 12), None);
        assert_eq!(mm.step(MusicMood::Ambient, 13), None);
        assert_eq!(mm.current_mood(), MusicMood::Ambient);

        // Sustained alarm for ESCALATE_HOLD_TICKS switches to Cast_Alarm.
        assert_eq!(mm.step(MusicMood::Alarm, 20), None);
        assert_eq!(mm.step(MusicMood::Alarm, 20 + ESCALATE_HOLD_TICKS - 1), None);
        let tr = mm.step(MusicMood::Alarm, 20 + ESCALATE_HOLD_TICKS).expect("switch to Alarm");
        assert_eq!(tr.mood, MusicMood::Alarm);
        assert_eq!(tr.track, "Cast_Alarm");
        assert_eq!(tr.crossfade_secs, ESCALATE_CROSSFADE_SECS);

        // Immediate escalation to Fight respects ESCALATE_COOLDOWN_TICKS.
        let t_alarm = 20 + ESCALATE_HOLD_TICKS;
        assert_eq!(mm.step(MusicMood::Fight, t_alarm + 1), None);
        assert_eq!(mm.step(MusicMood::Fight, t_alarm + ESCALATE_COOLDOWN_TICKS - 1), None);
        let tr2 = mm
            .step(MusicMood::Fight, t_alarm + ESCALATE_COOLDOWN_TICKS)
            .expect("switch to Fight after cooldown");
        assert_eq!(tr2.mood, MusicMood::Fight);
        assert_eq!(tr2.track, "Cast_Fight");

        // Dropping back to Ambient briefly must NOT thrash down before DEESCALATE_HOLD_TICKS.
        let t_fight = t_alarm + ESCALATE_COOLDOWN_TICKS;
        assert_eq!(mm.step(MusicMood::Ambient, t_fight + 10), None);
        assert_eq!(mm.step(MusicMood::Ambient, t_fight + 10 + DEESCALATE_HOLD_TICKS - 1), None);
        // A single Fight tick resets the de-escalation timer!
        assert_eq!(mm.step(MusicMood::Fight, t_fight + 10 + DEESCALATE_HOLD_TICKS), None);
        assert_eq!(mm.current_mood(), MusicMood::Fight);

        // Continuous calm for DEESCALATE_HOLD_TICKS transitions cleanly back to Ambient.
        let t_calm = t_fight + 200;
        assert_eq!(mm.step(MusicMood::Ambient, t_calm), None);
        let tr3 = mm
            .step(MusicMood::Ambient, t_calm + DEESCALATE_HOLD_TICKS)
            .expect("calm down to Ambient");
        assert_eq!(tr3.mood, MusicMood::Ambient);
        assert_eq!(tr3.track, "Lincoln_D");
        assert_eq!(tr3.crossfade_secs, DEESCALATE_CROSSFADE_SECS);
    }

    #[test]
    fn identical_tracks_never_retrigger_crossfade() {
        let sherwood = [
            Some("Sherwood".into()),
            Some("Sherwood".into()),
            Some("Sherwood".into()),
        ];
        let mut mm = MissionMusic::new(sherwood);
        assert_eq!(mm.step(MusicMood::Fight, 0), None);
        // Mood updates internally, but no crossfade transition is emitted since track is identical.
        assert_eq!(mm.step(MusicMood::Fight, ESCALATE_HOLD_TICKS), None);
        assert_eq!(mm.current_mood(), MusicMood::Fight);
        assert_eq!(mm.active_track(), Some("Sherwood"));
    }

    #[test]
    fn restored_track_sets_initial_mood_and_respects_cooldown() {
        let mut mm = MissionMusic::from_restored(sample_tracks(), Some("Cast_Fight"), 500);
        assert_eq!(mm.current_mood(), MusicMood::Fight);
        assert_eq!(mm.active_track(), Some("Cast_Fight"));

        // Ongoing combat does not re-trigger Cast_Fight.
        assert_eq!(mm.step(MusicMood::Fight, 501), None);
        assert_eq!(mm.step(MusicMood::Fight, 600), None);

        // Calming down waits the full de-escalation hold window.
        assert_eq!(mm.step(MusicMood::Ambient, 601), None);
        assert_eq!(mm.step(MusicMood::Ambient, 601 + DEESCALATE_HOLD_TICKS - 1), None);
        let tr = mm
            .step(MusicMood::Ambient, 601 + DEESCALATE_HOLD_TICKS)
            .expect("de-escalate after hold");
        assert_eq!(tr.track, "Lincoln_D");

        // Custom restored track (not in the 3-slot table) is preserved while mood stays Ambient.
        let mut custom = MissionMusic::from_restored(sample_tracks(), Some("The_Last_Dance"), 100);
        assert_eq!(custom.active_track(), Some("The_Last_Dance"));
        assert_eq!(custom.step(MusicMood::Ambient, 200), None);
        assert_eq!(custom.active_track(), Some("The_Last_Dance"));
    }

    #[test]
    fn campaign_mission_music_tracks_resolve_and_crossfade_offline() {
        let Some(gd) = test_game_data() else { return };
        let c = Campaign::load(&gd, 1).unwrap();
        let mut audio = Audio::new_offline(&gd).unwrap();

        // Every playable campaign mission's 3 music tracks resolve in DATA/Musics/.
        for m in c.missions.iter().filter(|m| m.playable()) {
            for (slot, name) in m.music.iter().enumerate() {
                assert!(
                    !name.trim().is_empty(),
                    "mission {} ({}) has empty music[{slot}]",
                    m.id,
                    m.file
                );
                assert!(
                    audio.resolve_music_path(name).is_ok(),
                    "mission {} ({}) music[{slot}] = {:?} missing on disk",
                    m.id,
                    m.file,
                    name
                );
            }
        }

        // Offline crossfade test on H01_Lin_VL: Ambient -> Alarm -> Fight -> Ambient.
        let tracks = resolve_mission_music(Some(&c), "H01_Lin_VL", "lincoln", 1);
        assert_eq!(tracks[0].as_deref(), Some("Lincoln_D"));
        assert_eq!(tracks[1].as_deref(), Some("Cast_Alarm"));
        assert_eq!(tracks[2].as_deref(), Some("Cast_Fight"));

        let mut mm = MissionMusic::new(tracks);
        audio.play_music(mm.initial_track().unwrap()).unwrap();
        assert_eq!(audio.current_music().map(|(n, _)| n), Some("Lincoln_D"));

        // Step into Alarm and Fight using an offline scene.
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        assert_eq!(classify_mission_mood(&scene), MusicMood::Ambient);

        let guard_idx = scene
            .ai
            .npcs
            .iter()
            .position(|n| n.role == Role::Guard && !scene.sprites[n.sprite].hidden)
            .expect("H01 has at least one visible guard");

        scene.ai.npcs[guard_idx].main = main_state::SEEKING;
        assert_eq!(classify_mission_mood(&scene), MusicMood::Alarm);
        assert!(mm.update(&scene, 0, &mut audio).is_none());
        let tr_alarm = mm
            .update(&scene, ESCALATE_HOLD_TICKS, &mut audio)
            .expect("transition to alarm");
        assert_eq!(tr_alarm.track, "Cast_Alarm");
        assert_eq!(audio.current_music().map(|(n, _)| n), Some("Cast_Alarm"));

        scene.ai.npcs[guard_idx].main = main_state::ATTACKING;
        assert_eq!(classify_mission_mood(&scene), MusicMood::Fight);
        let t_fight = ESCALATE_HOLD_TICKS + ESCALATE_COOLDOWN_TICKS;
        assert!(mm.update(&scene, ESCALATE_HOLD_TICKS + 1, &mut audio).is_none());
        let tr_fight = mm
            .update(&scene, t_fight, &mut audio)
            .expect("transition to fight");
        assert_eq!(tr_fight.track, "Cast_Fight");
        assert_eq!(audio.current_music().map(|(n, _)| n), Some("Cast_Fight"));

        // Verify mixer renders non-silent crossfaded frames without clipping.
        let pcm = audio.render_frames(crate::audio::FRAMES_PER_TICK * 5);
        let peak = pcm.iter().fold(0.0f32, |acc, &x| acc.max(x.abs()));
        assert!(peak > 0.001 && peak <= 1.0, "peak={peak}");
    }
}
