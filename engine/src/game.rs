//! Game shell: the state machine that turns the mission viewer into a game (workstream T).
//!
//! ```text
//!            ┌──────────── QuitToMainMenu / "Main menu" ─────────────┐
//!            v                                                        │
//!   Menu (main / mission select / options) ──StartMission / Play!──> Briefing ──Enter──> Playing
//!                                                                     ^   ^               │  ^
//!                                                      Retry/Restart ─┘   │        Esc    v  │ Resume
//!                                                                         │            Paused (pause menu, options)
//!                                         "Next mission" (campaign) ──────┘               │
//!   Outcome(Victory | Defeat) <── CheckVictoryCondition = 1/2, or the whole party down ───┘ (from Playing)
//!        │ "Next" when the campaign goes through the HQ (`Campaign::advance`)
//!        v
//!   CampaignMap (over Sherwood.rhm) ──pick + "Select team"──> TeamSelect ──"Send"──> Briefing (next mission)
//!        │ "Return to Sherwood" / Esc                    "Select another mission" ┘
//!        v
//!   Playing in the HQ (camp; M reopens the map)
//! ```
//!
//! [`GameFlow`] is pure state (no SDL) and answers every input with a [`Command`] the window loop
//! carries out (load a mission, apply settings, quit). The SDL side lives in `main.rs`; the helpers
//! here (texts, context cursor, defeat check, screen drawing) are shared by the window loop and the
//! headless screenshot mode. See `notes/game-flow.md`.

use crate::actions::Order;
use crate::campaign::{Campaign, Destination, HQ_FILE, HqLink};
use crate::render::Camera;
use crate::scene::{Scene, SpriteKind};
use crate::script::ScriptRuntime;
use crate::script::host::Outcome;
use crate::text::{TextRenderer, TextSystem, mission_to_red_code};
use crate::ui::campaign_map::MapHit;
use crate::ui::hud::item_cursor;
use crate::ui::{CursorKind, Hud, MenuScreen, MenuSettings, UiAction, UiTextures};
use anyhow::Result;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget};

/// Where the game is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Front-end menus (the [`crate::ui::Menu`] screen says which one).
    Menu,
    /// Mission loaded, its briefing on screen; the simulation waits.
    Briefing,
    Playing,
    /// Pause menu (and the options reached from it) over the frozen mission.
    Paused,
    /// Victory or defeat screen over the frozen mission.
    Outcome(Outcome),
    /// Campaign map over the HQ (`RHMenuCampaignMap`): pick the next mission.
    CampaignMap,
    /// Team selection for the chosen mission (the HQ's deployment zone as a screen).
    TeamSelect,
    /// Sherwood production report scroll (`0x57b160` `#239 Debrief` → `0x5a1c30` / `0x539530`).
    ProductionReport,
    /// A Bink cinematic (`Intro`, `Outro`) plays full screen; [`GameFlow::cinematic_done`] resumes.
    Cinematic,
    Quit,
}

/// What the window loop must do after a transition.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    None,
    /// (Re)load this mission (`.rhm` stem) and show its briefing.
    Load(String),
    /// Reset campaign progress and load this first mission (`.rhm` stem).
    NewCampaign(String),
    /// Load a saved mission from `slot` (skips briefing and enters Playing).
    LoadSave(crate::save::SaveSlot),
    /// Save the active mission into `slot`.
    SaveToSlot(crate::save::SaveSlot),
    /// Drop the current mission.
    Unload,
    /// Switch the menu to this screen.
    OpenMenu(MenuScreen),
    /// Play this cinematic (`Data/Cinematics/<name>.vid`), then call [`GameFlow::cinematic_done`]
    /// (also when it cannot play, e.g. without `ffmpeg`).
    PlayCinematic(String),
    ApplySettings(MenuSettings),
    /// Switch active player profile to `id` (reload settings, campaign, save slots).
    SelectProfile(u32),
    /// Create a new player profile, activate it, and reload settings/campaign/saves.
    CreateProfile { name: String, difficulty: crate::ui::Difficulty },
    /// Rename player profile `id`.
    RenameProfile { id: u32, name: String },
    /// Delete player profile `id` and its folder (switching active profile if needed).
    DeleteProfile(u32),
    Quit,
}

/// Which page of the two-step end-of-mission sequence (`0x529ab0`) is shown **[bin]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutcomePage {
    /// Page 1 (`0x529e60`): `.red` mission victory/defeat debrief scroll.
    #[default]
    Debrief,
    /// Page 2 (`0x52a090` → `0x528e00`): `RHMissionStat` statistics scroll.
    Stats,
}

/// Buttons of the victory/defeat screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeChoice {
    /// Advance from the debrief scroll to the mission statistics scroll (`0x529e60` → `0x52a090`).
    Continue,
    /// Next campaign mission (victory in the campaign only).
    Next,
    Retry,
    Menu,
}

/// Game state machine.
pub struct GameFlow {
    pub state: State,
    /// Mission loaded (`.rhm` stem).
    pub mission: Option<String>,
    /// Campaign progress (`None` when `profile.cpf` has no mission table).
    pub campaign: Option<Campaign>,
    /// The current mission was started from the campaign (a victory advances it).
    pub in_campaign: bool,
    /// Mission highlighted on the campaign map (index into `Campaign::missions`), not yet confirmed.
    pub map_pick: Option<usize>,
    /// Message line of the map / team screens (e.g. string [301]).
    pub notice: Option<String>,
    /// Play the cinematics (`DAT_006c0685`, on by default; off for `--mission` / tests).
    pub cinematics: bool,
    /// The intro already played this session (at start-up, WinMain `0x40b0b0`).
    pub intro_seen: bool,
    /// Cinematic on screen, and the state / command it resumes with.
    pub cinematic: Option<String>,
    after_cinematic: Option<(State, Command)>,
    /// Campaign as it was when the current campaign mission started: a defeat or a restart goes
    /// back to it (only the failure counter is kept), so a lost attempt changes nothing **[eng]**.
    mission_start: Option<Campaign>,
    /// The campaign changed since the window loop last saved `campaign.toml`.
    pub campaign_dirty: bool,
    /// The epilogue's show locked the user (see [`Self::outcome_ready`]).
    epilogue_locked: bool,
    /// Coats of arms (`WinBlazon`, #178) of the running mission already added to the campaign.
    blazons_taken: usize,
    /// Coats of arms of the running level at the last [`Self::check_blazon_victory`]: only a new
    /// `WinBlazon` checks the goal (`0x5795c0`).
    blazons_checked: usize,
    /// Mission relics (static `ZORG` bonus indices) already pushed onto `Campaign::relics`.
    relics_taken: Vec<usize>,
    /// Mission save slot being loaded: its campaign sidecar is applied by [`Self::save_loaded`].
    loading_slot: Option<crate::save::SaveSlot>,
    /// Write / read the campaign sidecar of mission saves (off in unit tests).
    pub save_sidecars: bool,
    /// Active page of [`State::Outcome`] (`Debrief` → `Stats`).
    pub outcome_page: OutcomePage,
    /// Debrief text index set by script native `#28 SetMissionEndState` (`[level+0x4a58]`,
    /// `Game.exe` `0x50fde4` / `0x50fe60` → `0x52a130`) **[bin]**.
    pub mission_end_state: i32,
    /// Statistics collected at mission end (`RHMissionStat`), shown on [`OutcomePage::Stats`].
    pub mission_stats: Option<crate::ui::stats::MissionStats>,
    /// Running campaign totals across completed missions in this session (`TEXT[79]/[81]/[83]`).
    campaign_total_score: i32,
    campaign_total_spared: u32,
    campaign_total_killed: u32,
    campaign_total_duration_secs: u32,
    /// Sherwood production report currently shown in [`State::ProductionReport`].
    pub production_report: Option<crate::campaign::ProductionReport>,
    /// State to resume when [`State::ProductionReport`] is dismissed (`CampaignMap` or `Playing`).
    production_report_return: State,
    /// Sherwood production of the last turn not looked at yet: arriving in the camp no longer
    /// opens the report (Game.exe only opens it from the camp's `Production_Rapport` scroll, #239);
    /// the campaign map offers it instead **[eng]**.
    pub report_unread: bool,
    /// One-line message for the camp (shown as a toast by the window loop) **[eng]**.
    pub camp_notice: Option<String>,
    /// First visible portrait row of the team screen's scrolling grid **[eng]**.
    pub team_scroll: usize,
    /// Band indices of the merry men the last "Send" swapped for coats of arms
    /// ([`Self::team_send_from_camp`] takes them).
    sent_men: Vec<usize>,
}

/// Longest the epilogue runs when its script never locks the user (5 minutes of game time).
pub const EPILOGUE_MAX_TICKS: u64 = 25 * 300;

impl GameFlow {
    pub fn new(campaign: Option<Campaign>) -> GameFlow {
        GameFlow {
            state: State::Menu,
            mission: None,
            campaign,
            in_campaign: false,
            map_pick: None,
            notice: None,
            cinematics: true,
            intro_seen: false,
            cinematic: None,
            after_cinematic: None,
            mission_start: None,
            campaign_dirty: false,
            epilogue_locked: false,
            blazons_taken: 0,
            blazons_checked: 0,
            relics_taken: Vec::new(),
            loading_slot: None,
            save_sidecars: true,
            outcome_page: OutcomePage::Debrief,
            mission_end_state: 0,
            mission_stats: None,
            campaign_total_score: 0,
            campaign_total_spared: 0,
            campaign_total_killed: 0,
            campaign_total_duration_secs: 0,
            production_report: None,
            production_report_return: State::CampaignMap,
            report_unread: false,
            camp_notice: None,
            team_scroll: 0,
            sent_men: Vec::new(),
        }
    }

    /// Game start-up: the intro plays before the main menu (WinMain `0x40b0b0`, skipped when a
    /// mission is launched directly).
    pub fn startup(&mut self) -> Command {
        self.intro_seen = true;
        self.with_cinematic("Intro", Command::None)
    }

    /// Show cinematic `name` first, then go on with `then` (whose state transition is already done).
    fn with_cinematic(&mut self, name: &str, then: Command) -> Command {
        if !self.cinematics {
            return then;
        }
        self.after_cinematic = Some((self.state, then));
        self.state = State::Cinematic;
        self.cinematic = Some(name.to_string());
        Command::PlayCinematic(name.to_string())
    }

    /// Play a cinematic explicitly chosen in [`MenuScreen::Movies`], returning to the Movies screen
    /// when playback ends or is skipped (`RHMenuMovies` `0x5372e0` / `0x537370`).
    pub fn play_movie(&mut self, name: &str) -> Command {
        self.after_cinematic = Some((State::Menu, Command::OpenMenu(MenuScreen::Movies)));
        self.state = State::Cinematic;
        self.cinematic = Some(name.to_string());
        Command::PlayCinematic(name.to_string())
    }

    /// Running campaign totals `(score, spared_pct, duration_secs)` for updating the active profile.
    pub fn campaign_profile_stats(&self) -> (i32, u32, u32) {
        let spared_pct = if self.campaign_total_spared == 0 && self.campaign_total_killed == 0 {
            0
        } else {
            self.campaign_spared_pct()
        };
        (self.campaign_total_score, spared_pct, self.campaign_total_duration_secs)
    }

    /// Seed the running campaign score / play-time totals from the active player profile, so a
    /// new session keeps accumulating instead of regressing the profile's stored totals.
    pub fn seed_campaign_totals(&mut self, score: i32, duration_secs: u32) {
        self.campaign_total_score = score.max(0);
        self.campaign_total_duration_secs = duration_secs;
    }

    /// Replace the loaded campaign (used when switching or creating a player profile).
    pub fn replace_campaign(&mut self, campaign: Option<Campaign>) {
        self.campaign = campaign;
        self.mission = None;
        self.in_campaign = false;
        self.mission_start = None;
        self.campaign_dirty = false;
        self.map_pick = None;
        self.notice = None;
        self.campaign_total_score = 0;
        self.campaign_total_spared = 0;
        self.campaign_total_killed = 0;
        self.campaign_total_duration_secs = 0;
    }

    /// The cinematic ended, was skipped, or could not play: carry on.
    pub fn cinematic_done(&mut self) -> Command {
        if self.state != State::Cinematic {
            return Command::None;
        }
        self.cinematic = None;
        match self.after_cinematic.take() {
            Some((state, then)) => {
                self.state = state;
                then
            }
            None => {
                self.state = State::Menu;
                Command::None
            }
        }
    }

    /// The loaded mission is the epilogue (`SherwoodOutro`).
    pub fn in_epilogue(&self) -> bool {
        self.in_campaign
            && self
                .mission
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case(crate::campaign::OUTRO_FILE))
    }

    /// Whether a script outcome may end the mission now. The epilogue's `CheckVictoryCondition`
    /// answers 1 on its first poll, while its show runs with the user locked (`RecordLockUser` at
    /// once, `RecordUnLockUser` ~92 s later, then looping crowd sequences); the engine lets the
    /// victory through once the lock is released, or after [`EPILOGUE_MAX_TICKS`] **[eng]**.
    pub fn outcome_ready(&mut self, rt: Option<&ScriptRuntime>) -> bool {
        if !self.in_epilogue() {
            return true;
        }
        let Some(rt) = rt else { return true };
        if rt.host.user_locked {
            self.epilogue_locked = true;
            return false;
        }
        self.epilogue_locked || rt.tick >= EPILOGUE_MAX_TICKS
    }

    /// The loaded mission is the HQ.
    pub fn in_hq(&self) -> bool {
        self.mission
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case(HQ_FILE))
    }

    /// Team for loading `stem`: the campaign team when `stem` is the campaign's current mission,
    /// and the whole band in the HQ.
    ///
    /// Sherwood (round 44, playtest "the team screen only shows Robin and Merry Men"): going to the
    /// HQ (`FUN_004539f0`) makes the team the whole gang (`FUN_00455650`: `+0x1b4` := `+0x118..`), and
    /// the level loader (`FUN_00453e60`, location 8 branch `0x454290..`) puts only those members on the
    /// SCOT start points (a member's remembered point `+0x3c` first, the other points shuffled 100
    /// times); points left over stay empty **[bin]**. The engine used to load Sherwood with no team,
    /// so every one of its 39 points got the viewer's default heroes: the camp showed Little John,
    /// Will, Marian and Tuck clones who were not in the band. Members fill the points in band order
    /// (no remembered point, no shuffle) **[eng]**.
    pub fn team_for_load(&self, stem: &str) -> Option<Vec<String>> {
        let c = self.campaign.as_ref().filter(|_| self.in_campaign)?;
        if stem.eq_ignore_ascii_case(HQ_FILE) {
            return Some(c.band.iter().map(|m| m.rhs().to_string()).collect());
        }
        let cur = c.current.as_deref().and_then(|id| c.by_id(id))?;
        (cur.file.eq_ignore_ascii_case(stem) && cur.playable() && !c.team.is_empty())
            .then(|| c.team_rhs())
    }

    /// Go to the campaign's next stop (`Campaign::advance`): a mission (briefing first), the HQ with
    /// the campaign map, or the main menu when the campaign is over.
    pub fn advance_campaign(&mut self) -> Command {
        let Some(c) = self.campaign.as_mut() else {
            return Command::None;
        };
        self.campaign_dirty = true;
        // The final victory: `Outro.vid` before the epilogue (WinMain 0x40b45a).
        let outro = c.outro_due();
        let cmd = self.advance_inner();
        if outro { self.with_cinematic("Outro", cmd) } else { cmd }
    }

    fn advance_inner(&mut self) -> Command {
        let Some(c) = self.campaign.as_mut() else {
            return Command::None;
        };
        match c.advance() {
            Destination::Mission(i) => {
                let file = c.missions[i].file.clone();
                self.start_mission(&file, true)
            }
            Destination::Hq => {
                self.mission = Some(HQ_FILE.to_string());
                self.in_campaign = true;
                self.mission_start = None;
                let spared_pct = self.campaign_spared_pct();
                let produced = if let Some(c) = self.campaign.as_mut() {
                    c.ambush_view = false;
                    c.map_message = None;
                    if std::mem::take(&mut c.production_report_ready) {
                        self.production_report = Some(c.production_report(
                            self.campaign_total_score,
                            spared_pct,
                            self.campaign_total_duration_secs,
                        ));
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                // Arriving in Sherwood is just the camp: the main loop builds the campaign map
                // only while `game+0x54` is set, which only the HUD "Select mission" button
                // (`hud+0x22b0` → `FUN_0050e880`) and a settled defence (`FUN_00514730` →
                // `0x50e850`) do [bin]. The production report is not forced either (#239 is the
                // camp's `Production_Rapport` scroll) [bin]; the engine offers it from the map
                // and says so once [eng].
                self.report_unread = produced;
                self.camp_notice = Some(if produced {
                    CAMP_NOTICE_REPORT.to_string()
                } else {
                    CAMP_NOTICE.to_string()
                });
                self.state = State::Playing;
                self.map_pick = self
                    .campaign
                    .as_ref()
                    .and_then(|c| c.map_marks().first().map(|m| m.mission));
                self.notice = None;
                Command::Load(HQ_FILE.to_string())
            }
            Destination::Finished => self.back_to_menu(),
        }
    }

    /// Campaign map: highlight an offered mission.
    pub fn map_select(&mut self, idx: usize) {
        if self.state == State::CampaignMap
            && self
                .campaign
                .as_ref()
                .is_some_and(|c| if c.ambush_view { c.tactical.contains(&idx) } else { c.offer.contains(&idx) })
        {
            self.map_pick = Some(idx);
        }
    }

    /// Campaign map: a click on the info panel (see [`MapHit`]). Mission markers select
    /// ([`Self::map_select`]); "Select team" / "Return to Sherwood" confirm ([`Self::map_confirm`]);
    /// the coat-of-arms buttons of a strategic mission act on the campaign (`FUN_00534770`).
    pub fn map_click(&mut self, hit: MapHit) -> Command {
        if self.state != State::CampaignMap {
            return Command::None;
        }
        match hit {
            MapHit::Mission(i) => {
                self.map_select(i);
                Command::None
            }
            MapHit::SelectTeam => self.map_confirm(true),
            MapHit::Camp => {
                let close_only = self.map_pick.is_none()
                    || self.campaign.as_ref().is_some_and(|c| {
                        (!c.ambush_view && c.active_strategic() == self.map_pick)
                            || self.map_pick.is_some_and(|i| !c.missions[i].playable())
                    });
                if close_only {
                    self.map_close();
                    Command::None
                } else {
                    self.map_confirm(false)
                }
            }
            MapHit::Buy => {
                let (Some(c), Some(i)) = (self.campaign.as_mut(), self.map_pick) else { return Command::None };
                let price = c.coat_price(i);
                let prev_defence = c.defence_result.take();
                if c.buy_coat(i) {
                    self.campaign_dirty = true;
                    c.map_message = Some(format!("Coat of Arms bought for £{price}."));
                    self.after_strategic_action();
                } else {
                    c.defence_result = prev_defence;
                }
                Command::None
            }
            MapHit::SendMen => {
                let (Some(c), Some(i)) = (self.campaign.as_mut(), self.map_pick) else { return Command::None };
                if c.begin_send_men(i) {
                    if c.defence_result.take().is_some() {
                        self.campaign_dirty = true;
                    }
                    c.map_message = None;
                    self.notice = None;
                    self.state = State::TeamSelect;
                }
                Command::None
            }
            MapHit::Ambush => {
                let Some(c) = self.campaign.as_mut() else { return Command::None };
                if self.map_pick.is_some_and(|i| c.can_ambush(i)) {
                    if c.defence_result.take().is_some() {
                        self.campaign_dirty = true;
                    }
                    c.ambush_view = true;
                    self.map_pick = c.tactical.first().copied();
                }
                Command::None
            }
            MapHit::BackToMap => {
                let Some(c) = self.campaign.as_mut() else { return Command::None };
                c.ambush_view = false;
                self.map_pick = c.active_strategic().or_else(|| c.map_marks().first().map(|m| m.mission));
                Command::None
            }
            MapHit::Report => {
                if self.in_hq() {
                    self.open_production_report(State::CampaignMap);
                }
                Command::None
            }
        }
    }

    /// After buying or converting: a defence that was won leaves the map (`FUN_00514730`).
    fn after_strategic_action(&mut self) {
        let Some(c) = self.campaign.as_ref() else { return };
        if self.map_pick.is_none_or(|i| !c.offer.contains(&i)) {
            self.map_pick = c.map_marks().first().map(|m| m.mission);
        }
    }

    /// Campaign map: confirm the highlighted mission. `prepare` = "Select team" (flag +0x57 = 1,
    /// team screen next); otherwise back to the camp with the mission chosen (flag 0).
    pub fn map_confirm(&mut self, prepare: bool) -> Command {
        if self.state != State::CampaignMap {
            return Command::None;
        }
        let (Some(c), Some(i)) = (self.campaign.as_mut(), self.map_pick) else {
            return Command::None;
        };
        if !c.choose(i, prepare) {
            return Command::None;
        }
        c.ambush_view = false;
        c.map_message = None;
        c.defence_result = None;
        self.campaign_dirty = true;
        self.notice = None;
        self.team_scroll = 0;
        self.state = if prepare {
            State::TeamSelect
        } else {
            State::Playing
        };
        Command::None
    }

    /// Esc on the map: back to the camp (only in the HQ).
    pub fn map_close(&mut self) {
        if self.state == State::CampaignMap && self.in_hq() {
            if let Some(c) = self.campaign.as_mut() {
                c.ambush_view = false;
                c.map_message = None;
                if c.defence_result.take().is_some() {
                    self.campaign_dirty = true;
                }
            }
            self.state = State::Playing;
        }
    }

    /// In the HQ: open the campaign map (a mission already chosen goes back on offer) or, with a
    /// chosen mission, the team screen.
    pub fn open_map(&mut self) {
        if self.state != State::Playing || !self.in_hq() {
            return;
        }
        let Some(c) = self.campaign.as_mut() else {
            return;
        };
        if c.chosen.is_some() {
            c.prepare = true;
            self.state = State::TeamSelect;
        } else {
            c.ambush_view = false;
            self.map_pick = c.map_marks().first().map(|m| m.mission);
            self.state = State::CampaignMap;
        }
    }

    /// Team screen: toggle band member `b`.
    pub fn team_toggle(&mut self, b: usize) {
        if self.state != State::TeamSelect {
            return;
        }
        let Some(c) = self.campaign.as_mut() else {
            return;
        };
        let required = c.band.get(b).is_some_and(|m| {
            c.team.contains(&b)
                && c.required()
                    .iter()
                    .any(|&r| r == m.profile || (r <= 1 && m.profile <= 1))
        });
        if !c.toggle_member(b) {
            self.notice = Some(
                if required {
                    NOTICE_REQUIRED
                } else {
                    NOTICE_FULL
                }
                .to_string(),
            );
        } else {
            self.notice = None;
        }
    }

    /// Team screen: scroll the portrait grid by `rows` (clamped when drawn).
    pub fn team_scroll_by(&mut self, rows: i32) {
        if self.state == State::TeamSelect {
            self.team_scroll = self.team_scroll.saturating_add_signed(rows as isize);
        }
    }

    /// Team screen: the team can leave now ("Send" enabled): everything [`Campaign::team_complete`]
    /// asks, or the merry men to swap for coats of arms.
    pub fn team_send_ready(&self) -> bool {
        self.state == State::TeamSelect
            && self.campaign.as_ref().is_some_and(|c| {
                if c.sending_men {
                    c.active_strategic()
                        .is_some_and(|i| c.team.len() >= usize::from(c.missions[i].strategy.men_per_coat).max(1))
                } else {
                    c.team_complete()
                }
            })
    }

    /// Team screen: toggle the "Auto-assign camp jobs" option (`Campaign::auto_jobs`) **[eng]**.
    pub fn toggle_auto_jobs(&mut self) {
        if self.state != State::TeamSelect {
            return;
        }
        if let Some(c) = self.campaign.as_mut() {
            c.auto_jobs = !c.auto_jobs;
            self.campaign_dirty = true;
        }
    }

    /// Team screen: "Select another mission".
    pub fn team_back(&mut self) {
        if self.state != State::TeamSelect {
            return;
        }
        if let Some(c) = self.campaign.as_mut() {
            if c.sending_men {
                c.sending_men = false;
                c.prepare = false;
                c.team.clear();
                self.map_pick = c.active_strategic().or_else(|| c.map_marks().first().map(|m| m.mission));
            } else {
                c.unchoose();
                self.map_pick = c.map_marks().first().map(|m| m.mission);
            }
        }
        self.notice = None;
        self.state = State::CampaignMap;
    }

    /// [`Self::team_send`] with the camp running behind the screen: merry men swapped for coats of
    /// arms left the band (`FUN_00455a70`), so their characters leave the camp too. Otherwise the
    /// camp's heroes would no longer pair with the band ([`Campaign::hq_member_for_hero`]) and a man
    /// who stays would be taken for one who left **[eng]**.
    pub fn team_send_from_camp(&mut self, rt: &mut ScriptRuntime, scene: &mut Scene) -> Command {
        let mut used = Vec::new();
        let mut pairs = Vec::new();
        if let Some(c) = self.campaign.as_ref().filter(|c| c.sending_men) {
            for h in scene.campaign_heroes() {
                let Some(p) = crate::campaign::pc_index(&scene.sprites[h].label) else { continue };
                let Some(b) = c.hq_member_for_hero(p, &used) else { continue };
                used.push(b);
                pairs.push((h, b));
            }
        }
        self.sent_men.clear();
        let cmd = self.team_send();
        let sent = std::mem::take(&mut self.sent_men);
        for (h, _) in pairs.into_iter().filter(|(_, b)| sent.contains(b)) {
            if let Some(e) = rt.host.world.entities.iter_mut().find(|e| e.sprite == Some(h)) {
                e.removed = true;
            }
        }
        if !sent.is_empty() {
            rt.apply(scene);
            if let Some(c) = self.campaign.as_ref() {
                rt.host.hq.band_profiles = c.band.iter().map(|m| m.profile).collect();
                rt.host.hq.team = rt
                    .host
                    .hq
                    .team
                    .iter()
                    .copied()
                    .filter(|b| !sent.contains(b))
                    .map(|b| b - sent.iter().filter(|&&s| s < b).count())
                    .filter(|&b| b < c.band.len())
                    .collect();
            }
        }
        cmd
    }

    /// Team screen: "Send the selected characters on a mission".
    pub fn team_send(&mut self) -> Command {
        if self.state != State::TeamSelect {
            return Command::None;
        }
        // Converting merry men into coats of arms (`FUN_005145b0`): back to the map.
        if let Some(c) = self.campaign.as_mut().filter(|c| c.sending_men) {
            let r = c.send_men();
            self.sent_men = r.members;
            c.map_message = Some(format!(
                "{} Coat(s) of Arms won; {} Merry Men captured, {} killed.",
                r.coats,
                r.captured.len(),
                r.killed.len()
            ));
            self.campaign_dirty = true;
            self.notice = None;
            self.state = State::CampaignMap;
            self.map_pick = c.active_strategic().or_else(|| c.map_marks().first().map(|m| m.mission));
            return Command::None;
        }
        if let Some(c) = self.campaign.as_ref()
            && !c.team_complete()
        {
            // Say what is missing (`Level.res TEXT 0xf443b` [301] / [302] / [303]).
            self.notice = Some(
                if c.team.is_empty() {
                    NOTICE_EMPTY.to_string()
                } else if c.missing_required().is_empty() {
                    let names: Vec<&str> = c.missing_skills().into_iter().map(crate::campaign::skill_name).collect();
                    format!("{NOTICE_SKILL} ({})", names.join(", "))
                } else {
                    let names: Vec<&str> = c.missing_required().into_iter().map(crate::campaign::pc_display_name).collect();
                    format!("{NOTICE_REQUIRED} ({})", names.join(", "))
                },
            );
            return Command::None;
        }
        self.notice = None;
        self.team_scroll = 0;
        self.advance_campaign()
    }

    /// Running percentage of enemy lives spared across completed campaign missions (`TEXT[81]`).
    pub fn campaign_spared_pct(&self) -> u32 {
        let denom = self.campaign_total_spared.saturating_add(self.campaign_total_killed);
        if denom == 0 {
            100
        } else {
            ((self.campaign_total_spared as f64 * 100.0) / denom as f64).floor() as u32
        }
    }

    /// What the map's production-report button shows: `Some(unread)` in the camp (the report
    /// is the one the camp's scroll opens, `#239`).
    pub fn report_button(&self) -> Option<bool> {
        (self.in_hq() && self.campaign.is_some()).then_some(self.report_unread)
    }

    /// Open the Sherwood production report modal (`0x57b160` `#239 Debrief` → `0x5a1c30`),
    /// returning to `return_to` when dismissed.
    pub fn open_production_report(&mut self, return_to: State) {
        self.report_unread = false;
        let spared_pct = self.campaign_spared_pct();
        let report = match self.campaign.as_ref() {
            Some(c) => c.production_report(
                self.campaign_total_score,
                spared_pct,
                self.campaign_total_duration_secs,
            ),
            None => crate::campaign::ProductionReport {
                total_score: self.campaign_total_score,
                spared_pct,
                total_duration_secs: self.campaign_total_duration_secs,
                ..Default::default()
            },
        };
        self.production_report = Some(report);
        self.production_report_return = return_to;
        self.state = State::ProductionReport;
    }

    /// Dismiss the Sherwood production report modal and resume `production_report_return`.
    pub fn close_production_report(&mut self) {
        if self.state == State::ProductionReport {
            self.state = self.production_report_return;
        }
    }

    /// Apply campaign band health and Sherwood-restocked slot ammunition to the loaded mission's
    /// deployed heroes (`0x49d5e0`, `0x49f520`) **[bin]**. In Sherwood only the carried slot
    /// charges: the PC's inventory is the same object in camp and on missions, so what a hero
    /// brought back is what he has at the reserve piles (and what he picks up there leaves with
    /// him, `Campaign::absorb_hero_ammo`) **[bin: `0x580430` recounts only the ground; inf: the
    /// inventory persists with the PC]**.
    pub fn apply_campaign_to_scene(&self, scene: &mut Scene) {
        let Some(c) = self.campaign.as_ref().filter(|_| self.in_campaign) else {
            return;
        };
        let in_hq = self.in_hq();
        let mut used_members = Vec::new();
        // TOTO PCs carry their own member objects (`0x4a0f10`), never a deployed one (R36 H1).
        for h in scene.campaign_heroes() {
            let Some(p) = crate::campaign::pc_index(&scene.sprites[h].label) else { continue };
            let b = if in_hq { c.hq_member_for_hero(p, &used_members) } else { c.member_for_hero(p, &used_members) };
            let Some(b) = b else { continue };
            used_members.push(b);
            let m = &c.band[b];
            if in_hq {
                if let Some(hero) = scene.actions.heroes.get_mut(&h) {
                    if let Some(ammo) = m.ammo {
                        hero.ammo = ammo;
                    } else if let Some(st) = hero.stats.as_ref() {
                        hero.ammo = st.ammo.map(|a| crate::campaign::max_slot_ammo(a, c.difficulty));
                    }
                }
                continue;
            }
            if let Some(hero) = scene.actions.heroes.get_mut(&h) {
                hero.health = i32::from(m.health).clamp(1, i32::from(hero.max_health));
                if let Some(ammo) = m.ammo {
                    hero.ammo = ammo;
                } else if let Some(st) = hero.stats.as_ref() {
                    hero.ammo = st.ammo.map(|a| crate::campaign::max_slot_ammo(a, c.difficulty));
                }
            }
            // The PC's experience object (`+0x1c4`) is its band member (`0x55bc90`) [bin].
            scene.actions.experience.insert(h, m.experience());
        }
        // A named TOTO PC is built on the band's member of its profile (`0x4a0f10` →
        // `0x455ce0`, `FUN_0048f280(member)`) [bin]: that member's experience.
        for (h, b) in self.toto_shared_members(scene) {
            scene.actions.experience.insert(h, c.band[b].experience());
        }
    }

    /// Named TOTO PCs (profile flag `+0x35`) whose exact profile record already has a band member:
    /// the RHPC factory (`FUN_004a0f10`, `0x4a1053`) takes the campaign's registered member of that
    /// profile (`FUN_00455ce0`: first of `campaign+0x108` with `member+0x40 == profile`) instead of
    /// building one, heals it to 100 (`0x4a1079`: `member+0x14 = 100`) and builds the PC on it, so
    /// the PC's end state is that member's [bin]. `(sprite, band index)`; RobinTown and RobinHood
    /// are different records. **[eng]**: members paired with a deployed SCOT hero are skipped (in
    /// Game.exe both PCs would share the object), and lost members (`+0x128`, still registered in
    /// `+0x108`) are not looked up.
    pub fn toto_shared_members(&self, scene: &Scene) -> Vec<(usize, usize)> {
        let Some(c) = self.campaign.as_ref().filter(|_| self.in_campaign) else {
            return Vec::new();
        };
        let mut used = Vec::new();
        for h in scene.campaign_heroes() {
            if let Some(b) = crate::campaign::pc_index(&scene.sprites[h].label).and_then(|p| c.member_for_hero(p, &used)) {
                used.push(b);
            }
        }
        let mut toto: Vec<usize> = scene.actions.heroes.keys().copied().filter(|&h| scene.is_toto_pc(h)).collect();
        toto.sort_unstable();
        let mut out = Vec::new();
        for h in toto {
            let named = scene.actions.heroes[&h].stats.as_ref().is_some_and(|st| st.named);
            let Some(p) = crate::campaign::pc_index(&scene.sprites[h].label).filter(|_| named) else { continue };
            if let Some(b) = (0..c.band.len()).find(|&b| c.band[b].profile == p) {
                if !used.contains(&b) && !out.iter().any(|&(_, ob)| ob == b) {
                    out.push((h, b));
                }
            }
        }
        out
    }

    /// The RHPC factory's heal of a shared member (`0x4a1079`, see [`Self::toto_shared_members`]),
    /// once the mission is loaded [bin].
    pub fn heal_toto_members(&mut self, scene: &Scene) {
        let shared = self.toto_shared_members(scene);
        if let Some(c) = self.campaign.as_mut() {
            for (_, b) in shared {
                c.band[b].health = 100;
                c.band[b].state = crate::campaign::MemberState::Ready;
                self.campaign_dirty = true;
            }
        }
    }

    /// Hand the campaign state to a freshly loaded mission's script host (HQ natives, #172/#173/#261,
    /// campaign values).
    pub fn link_script(&self, rt: &mut ScriptRuntime) {
        let (Some(c), Some(m)) = (
            self.campaign.as_ref().filter(|_| self.in_campaign),
            self.mission.as_deref(),
        ) else {
            return;
        };
        let h = &mut rt.host;
        h.hq = c.hq_link(m);
        h.campaign_current = h.hq.chosen;
        h.game_flag_57 = c.prepare;
        h.campaign_flag_1c0 = c.flag_1c0;
        for (k, v) in &c.values {
            h.campaign.insert(*k, *v);
        }
        if h.hq.in_hq {
            // `Game.exe` `0x50f8b4`: trigger `sherwood.scb` `ProcessMessage(1001)` (`InitializeProductionZones`).
            h.messages.push_back(crate::script::host::Message {
                target: None,
                msg: 1001,
                a1: 0,
                a2: 0,
            });
        }
    }

    /// Refresh the HQ values a running HQ script reads after a map pick (#172, #173, #174, required PCs).
    pub fn relink_hq(&self, rt: &mut ScriptRuntime) {
        let Some(c) = self.campaign.as_ref().filter(|_| self.in_hq()) else {
            return;
        };
        let l = c.hq_link(HQ_FILE);
        let h = &mut rt.host;
        h.campaign_current = l.chosen;
        h.game_flag_57 = c.prepare;
        h.hq.chosen = l.chosen;
        h.hq.hq_method = l.hq_method;
        h.hq.required = l.required;
        h.hq.required_skills = l.required_skills;
        h.hq.profile_skills = l.profile_skills;
        h.hq.band_profiles = l.band_profiles;
        if self.state == State::TeamSelect || !c.team.is_empty() || h.hq.team.is_empty() || c.chosen.is_none() {
            h.hq.team = l.team;
        }
    }

    /// Take back what the mission's scripts did (team, recruits, experiences, values, money) and the
    /// heroes' state, before the outcome is recorded or the HQ is left.
    pub fn absorb_script(&mut self, rt: &mut ScriptRuntime, scene: &Scene) {
        let shared = if self.in_hq() { Vec::new() } else { self.toto_shared_members(scene) };
        let Some(c) = self.campaign.as_mut().filter(|_| self.in_campaign) else {
            return;
        };
        // A named TOTO PC built on an existing member leaves its end state on it (same object,
        // `0x4a0f10`) [bin]; before `absorb`, which may add members (indices stay valid).
        for (h, b) in shared {
            if let Some(hero) = scene.actions.heroes.get(&h) {
                c.absorb_joined_pc(b, hero.health.clamp(0, 100) as u8, hero.ammo, scene.actions.experience.get(&h).copied());
            }
        }
        // Only the deployed SCOT heroes pair with band members; TOTO PCs join through
        // `AddPCToGang` below (review R36 H1).
        let heroes: Vec<(String, bool, bool)> = scene
            .campaign_heroes()
            .into_iter()
            .filter_map(|h| {
                let e = hero_entity(rt, h)?;
                Some((scene.sprites[h].label.clone(), e.dead || e.ko, e.tied))
            })
            .collect();
        // Spared vs killed enemy soldiers set the victory's recruits (`FUN_004e3260`
        // `0x4e32bf..0x4e3330`): type & 0x1f == 0x14 (soldier) and enemy side (`Role::Guard`).
        let mut survivors = (0u32, 0u32);
        for npc in scene.ai.npcs.iter().filter(|n| n.role == crate::ai::Role::Guard) {
            let dead = hero_entity(rt, npc.sprite).is_some_and(|e| e.dead)
                || scene.actions.npcs.get(&npc.sprite).is_some_and(|a| {
                    a.state == crate::actions::NpcState::Dead || a.health <= 0
                });
            if dead {
                survivors.1 += 1;
            } else {
                survivors.0 += 1;
            }
        }
        let link = std::mem::take(&mut rt.host.hq);
        let money = std::mem::take(&mut rt.host.purse);
        // On the team screen the screen's selection is the team: the camp script's copy (#165 /
        // #166 from the deployment zone, e.g. a hero pushed out of it by SendAway) must not
        // replace it (playtest: Robin left the team on "Send") **[eng]**.
        let screen_team = (self.state == State::TeamSelect && link.in_hq).then(|| c.team.clone());
        let keep_team = screen_team.is_some();
        if !link.in_hq {
            // Before `absorb`: a captured merry man leaves the band there, and the pairing of every
            // later hero of his profile would shift onto the wrong member.
            let inv: Vec<(String, u8, [u16; 3])> = scene
                .campaign_heroes()
                .into_iter()
                .filter_map(|h| {
                    let hero = scene.actions.heroes.get(&h)?;
                    Some((scene.sprites[h].label.clone(), hero.health.clamp(0, 100) as u8, hero.ammo))
                })
                .collect();
            c.absorb_hero_inventory(&inv);
            let exp: Vec<(String, crate::actions::stats::Experience)> = scene
                .campaign_heroes()
                .into_iter()
                .filter_map(|h| Some((scene.sprites[h].label.clone(), *scene.actions.experience.get(&h)?)))
                .collect();
            c.absorb_hero_experience(&exp);
        }
        let created = c.absorb(&link, &rt.host.campaign, money, &heroes);
        if let Some(team) = screen_team {
            c.team = team;
        }
        // A rescued TOTO PC brings its end state to the member `AddPCToGang` created for it (its
        // own member object): S04's Tuck at life 27 comes back wounded. `gang_added` is keyed by
        // profile, so the visible TOTO PC of that profile stands for it **[eng]**.
        if !link.in_hq {
            let mut used = Vec::new();
            for h in scene.heroes().into_iter().filter(|&h| scene.is_toto_pc(h)) {
                let Some(p) = crate::campaign::pc_index(&scene.sprites[h].label) else { continue };
                let Some(&(_, b)) = created.iter().find(|&&(cp, b)| cp == p && !used.contains(&b)) else { continue };
                let Some(hero) = scene.actions.heroes.get(&h) else { continue };
                used.push(b);
                c.absorb_joined_pc(b, hero.health.clamp(0, 100) as u8, hero.ammo, scene.actions.experience.get(&h).copied());
            }
        }
        if link.in_hq {
            // Sync `#199`/`#200` production zone metadata and snapshot PCs standing in camp zones (`0x580520`).
            c.sync_production_zones(&rt.host.production);
            if !rt.host.production.is_empty() {
                // `0x580520` empties each sector's worker list (`0x581a90`) before re-adding the PCs
                // standing in its zone, so a PC who walked out is unassigned [bin].
                for b in 0..c.band.len() {
                    c.assign_production(b, None);
                }
                let mut paired_members = Vec::new();
                for h in scene.campaign_heroes() {
                    let Some(p) = crate::campaign::pc_index(&scene.sprites[h].label) else { continue };
                    let Some(b) = c.hq_member_for_hero(p, &paired_members) else { continue };
                    paired_members.push(b);
                    let pos = scene.feet_of(h);
                    let zone_kind = rt.host.production.iter().find_map(|(&sec_idx, &(loc_h, _, _))| {
                        let kind = crate::campaign::ProductionKind::from_index(usize::try_from(sec_idx).ok()?)?;
                        let loc_idx = crate::script::world::unhandle(loc_h, crate::script::world::tag::LOCATION)?;
                        let loc = rt.host.world.locations.get(loc_idx)?;
                        loc.contains(pos).then_some(kind)
                    });
                    if let Some(kind) = zone_kind {
                        c.assign_production(b, Some(kind));
                    }
                }
            }
            // Piles picked up from the reserve left `stock` (the recount above); they ride on in
            // the heroes' inventories (review R33 H2).
            let ammo: Vec<(String, [u16; 3])> = scene
                .campaign_heroes()
                .into_iter()
                .filter_map(|h| Some((scene.sprites[h].label.clone(), scene.actions.heroes.get(&h)?.ammo)))
                .collect();
            c.absorb_hero_ammo(&ammo);
        }
        c.survivors = survivors;
        // Coats of arms won in the level: `WinBlazon` #178 adds the bonus' `+0xae` value to campaign
        // value 3 (`0x5795c0`: `FUN_00450b60(3, +0xae)`), `LoseBlazon` #179 takes it back **[bin]**.
        let won = level_coats(rt, scene);
        c.blazons += i32::try_from(won.saturating_sub(self.blazons_taken)).unwrap_or(0);
        self.blazons_taken = won;
        // Relics picked up (`0x497ade` → `FUN_00456af0`: pushed onto `campaign+0x84`) **[bin]**.
        for (bi, relic) in scene.world.bonuses.relics_collected() {
            if !self.relics_taken.contains(&bi) {
                self.relics_taken.push(bi);
                c.relics.push(relic);
            }
        }
        // Clovers picked up or spent in the mission (campaign value 0).
        c.clovers = scene.world.bonuses.clovers;
        rt.host.hq = HqLink {
            in_hq: link.in_hq,
            chosen: link.chosen,
            previous: link.previous,
            hq_method: link.hq_method,
            team: if keep_team { c.team.clone() } else { link.team },
            band_profiles: if link.in_hq { c.band.iter().map(|m| m.profile).collect() } else { Vec::new() },
            required: link.required,
            required_skills: link.required_skills,
            profile_skills: link.profile_skills,
            ..Default::default()
        };
    }

    /// Coats of arms of an attack mission (type 1, Str01–Str03): `(goal, value 3 now)`, `None` for
    /// any other mission. Campaign value 3 is the campaign's coats plus those won in the level and
    /// not yet absorbed. Outside the campaign (mission select, `--mission`) the map's share
    /// (`goal − reserve`) stands in for the coats bought / sent before the attack, so the level
    /// itself must win the last `reserve` coats as in a campaign run **[eng]**.
    pub fn blazon_goal(&self, level_coats: usize) -> Option<(i32, i32)> {
        let stem = self.mission.as_deref()?;
        let c = self.campaign.as_ref()?;
        let m = c.missions.iter().find(|m| m.file.eq_ignore_ascii_case(stem))?;
        if m.kind != crate::campaign::MissionType::Attack {
            return None;
        }
        let won = i32::try_from(level_coats).unwrap_or(i32::MAX / 2);
        let base = if self.in_campaign {
            c.blazons - i32::try_from(self.blazons_taken).unwrap_or(0)
        } else {
            m.strategy.fillable()
        };
        Some((i32::from(m.strategy.goal), base + won))
    }

    /// Attack missions are won with coats of arms, not by `CheckVictoryCondition` (it returns 0 in
    /// Str01–Str03). `WinBlazon` #178 (`0x5795c0`) adds the bonus value to campaign value 3 and,
    /// when the current mission's type (`+0x34`) is 1 and value 3 reaches its `+0x68` goal, calls
    /// `FUN_004e3220(1)`, the same victory as a script result of 1 (`0x4c7243`); `FUN_00514730(0,
    /// 0, 0, 0)` right after repeats the test **[bin]**. Call once per tick after the script tick:
    /// a new coat that reaches the goal sets the script outcome to victory. `LoseBlazon` #179
    /// (`0x5796d0`) only lowers value 3 and never takes a victory back **[bin]**.
    ///
    /// The outcome is the victory flag (`+0x4a50`); [`Self::mission_end`] then asks "You've won
    /// the mission. Do you want to leave now?" as for a script victory (`VictoryGate`).
    pub fn check_blazon_victory(&mut self, rt: &mut ScriptRuntime, scene: &Scene) -> bool {
        let won = level_coats(rt, scene);
        let new = won > self.blazons_checked;
        self.blazons_checked = won;
        if !new || rt.host.outcome.is_some() || self.in_hq() {
            return false;
        }
        match self.blazon_goal(won) {
            Some((goal, value)) if value >= goal => {
                rt.host.outcome = Some(Outcome::Victory);
                true
            }
            _ => false,
        }
    }

    /// Type of the loaded mission in the campaign's mission table (also outside the campaign).
    pub fn mission_kind(&self) -> Option<crate::campaign::MissionType> {
        let stem = self.mission.as_deref()?;
        let c = self.campaign.as_ref()?;
        c.missions.iter().find(|m| m.file.eq_ignore_ascii_case(stem)).map(|m| m.kind)
    }

    /// `show` of `FUN_004e3220` for a script victory: 0 when the current mission's type is 3
    /// (ambush) or 6 (tactical) (`0x4c7215..0x4c7243`), else 1 **[bin]**. Coat-of-arms victories
    /// (`WinBlazon` `0x579654`) always pass 1; they only happen in attack missions, so the same
    /// answer holds.
    pub fn victory_asks(&self) -> bool {
        !matches!(
            self.mission_kind(),
            Some(crate::campaign::MissionType::Ambush | crate::campaign::MissionType::Tactical)
        )
    }

    /// Whether the mission ends now, and how; call once per frame while no popup is open, after
    /// the script tick. A defeat (script 2 before any victory) or the party down without a victory
    /// ends it lost. The victory flag (`host.outcome == Some(Victory)`) runs `FUN_004e3220`
    /// ([`crate::script::host::VictoryGate::reach`], `show` from [`Self::victory_asks`]); the mission then ends won when
    /// the player answers "yes" to "leave now?" (or clicks the leave button and does), when the
    /// script returns 2 later, or when the party goes down (`FUN_004e3260` with `+0x4a50` set)
    /// **[bin]**. The question opens on the first frame with no hero held by an enemy
    /// (`FUN_004e3cd0`). The HQ and the epilogue keep ending at once **[eng]**.
    pub fn mission_end(&mut self, scene: &Scene, rt: Option<&mut ScriptRuntime>) -> Option<Outcome> {
        let rt = rt?;
        let o = rt.outcome().or_else(|| party_down(scene, Some(rt)).then_some(Outcome::Defeat))?;
        if !self.outcome_ready(Some(rt)) {
            return None;
        }
        if o == Outcome::Defeat || self.in_hq() || self.in_epilogue() {
            return Some(o);
        }
        let show = self.victory_asks();
        rt.host.victory.reach(show);
        let v = rt.host.victory;
        if v.leave || v.end || party_down(scene, Some(rt)) {
            return Some(Outcome::Victory);
        }
        let held = scene.heroes().into_iter().any(|h| hero_held(scene, h));
        rt.host.victory.open_pending(held);
        None
    }

    /// Start `stem` (from mission select, `--mission` or the campaign): load it, briefing first.
    pub fn start_mission(&mut self, stem: &str, in_campaign: bool) -> Command {
        self.mission = Some(stem.to_string());
        self.in_campaign = in_campaign;
        self.mission_start = self.campaign.clone().filter(|_| in_campaign);
        self.epilogue_locked = false;
        self.blazons_taken = 0;
        self.blazons_checked = 0;
        self.relics_taken.clear();
        self.outcome_page = OutcomePage::Debrief;
        self.mission_end_state = 0;
        self.mission_stats = None;
        // The epilogue is a cut-scene: no briefing **[eng]**.
        self.state = if self.in_epilogue() { State::Playing } else { State::Briefing };
        Command::Load(stem.to_string())
    }

    /// Put the campaign back as it was when the mission started, keeping the failure counts.
    fn restore_mission_start(&mut self) {
        if let (Some(start), Some(c)) = (self.mission_start.as_ref(), self.campaign.as_mut()) {
            let failed = std::mem::take(&mut c.failed);
            *c = start.clone();
            c.failed = failed;
            self.campaign_dirty = true;
        }
    }

    /// "Play!" / "Continue": the campaign's next stop (a chosen or direct mission, else the HQ).
    pub fn play_campaign(&mut self) -> Command {
        let Some(c) = self.campaign.as_mut() else {
            return Command::None;
        };
        // Continue an interrupted mission (quit to the menu mid-mission).
        if let Some(m) = c
            .current
            .as_deref()
            .and_then(|id| c.by_id(id))
            .filter(|m| {
                m.playable()
                    && !c.current_over
                    && !(m.kind == crate::campaign::MissionType::Story && c.done.contains(&m.id))
                    && !(m.kind.strategic() && c.defeated.contains(&m.id))
            })
        {
            let file = m.file.clone();
            return self.start_mission(&file, true);
        }
        if c.over() {
            return Command::None;
        }
        // Interrupted in the camp: back to the HQ and its map, same offer (no new turn).
        if c.current.as_deref() == Some("HQ") && !c.outro_due() {
            self.mission = Some(HQ_FILE.to_string());
            self.in_campaign = true;
            self.mission_start = None;
            self.notice = None;
            // Back in the camp, as on arrival (the HUD button reopens the map / team screen).
            self.map_pick = c.map_marks().first().map(|m| m.mission);
            self.state = State::Playing;
            return Command::Load(HQ_FILE.to_string());
        }
        self.advance_campaign()
    }

    /// Set the campaign difficulty (`0` Easy, `1` Normal, `2` Hard) on both the live campaign and
    /// the current mission's defeat-rollback snapshot (used when starting a new campaign).
    pub fn set_campaign_difficulty(&mut self, difficulty: u8) {
        let diff = difficulty.min(2);
        if let Some(c) = self.campaign.as_mut() {
            c.difficulty = diff;
        }
        if let Some(s) = self.mission_start.as_mut() {
            s.difficulty = diff;
        }
    }

    /// "New game": reset campaign progress and start from the first mission.
    pub fn new_campaign(&mut self) -> Command {
        if let Some(c) = self.campaign.as_mut() {
            let next_seed = c.rng_state().wrapping_add(1).max(1);
            c.reset(next_seed);
        }
        self.campaign_total_score = 0;
        self.campaign_total_spared = 0;
        self.campaign_total_killed = 0;
        self.campaign_total_duration_secs = 0;
        self.campaign_dirty = true;
        let cmd = match self.advance_campaign() {
            Command::Load(file) => Command::NewCampaign(file),
            other => other,
        };
        // A new campaign opens with the intro unless it already played at start-up **[eng]**.
        if self.intro_seen {
            cmd
        } else {
            self.intro_seen = true;
            self.with_cinematic("Intro", cmd)
        }
    }

    /// Update state after a mid-mission save was loaded successfully.
    pub fn save_loaded(&mut self, mission: String, in_campaign: bool) {
        self.blazons_taken = 0;
        self.blazons_checked = 0;
        self.relics_taken.clear();
        // The save's own campaign (sidecar, as the original's mission save holds `Campaign.bck` and
        // the live campaign, `FUN_00511340`) replaces the current one.
        if let Some(slot) = self.loading_slot.take()
            && in_campaign
            && self.save_sidecars
            && let Some(path) = crate::save::slot_path(slot)
        {
            match crate::save::campaign::load_mission_campaign(&path) {
                Ok(Some(mc)) if mc.mission.eq_ignore_ascii_case(&mission) => {
                    if let Some(c) = self.campaign.as_mut() {
                        let mut live = c.clone();
                        mc.live.apply_to(&mut live);
                        let start = mc.start.map(|p| {
                            let mut s = c.clone();
                            p.apply_to(&mut s);
                            s
                        });
                        *c = live;
                        self.campaign_dirty = true;
                        self.mission = Some(mission);
                        self.in_campaign = true;
                        self.mission_start = start.or_else(|| self.campaign.clone());
                        self.epilogue_locked = false;
                        self.state = State::Playing;
                        return;
                    }
                }
                Ok(_) => {}
                Err(e) => eprintln!("warning: mission save campaign: {e:#}"),
            }
        }
        // Without its campaign a save only counts for the campaign when it is the campaign's current
        // mission: an older save plays as a free mission.
        let in_campaign = in_campaign
            && self.campaign.as_ref().is_some_and(|c| {
                mission.eq_ignore_ascii_case(HQ_FILE) && c.current.as_deref() == Some("HQ")
                    || c.current.as_deref().and_then(|id| c.by_id(id)).is_some_and(|m| m.file.eq_ignore_ascii_case(&mission))
            });
        self.mission = Some(mission);
        self.in_campaign = in_campaign;
        self.mission_start = self.campaign.clone().filter(|_| in_campaign);
        self.epilogue_locked = false;
        self.state = State::Playing;
    }

    /// Loading a mission save failed: clear any pending sidecar slot so a later load does not reuse it.
    pub fn save_load_failed(&mut self) {
        self.loading_slot = None;
    }

    /// Loading the mission failed: back to the menu.
    pub fn load_failed(&mut self) -> Command {
        self.loading_slot = None;
        self.mission = None;
        self.state = State::Menu;
        Command::OpenMenu(MenuScreen::Main)
    }

    /// The briefing was dismissed.
    pub fn briefing_closed(&mut self) {
        if self.state == State::Briefing {
            self.state = State::Playing;
        }
    }

    /// The mission ended (script victory check, or the party is down). A campaign victory advances
    /// the campaign by one turn; a defeat increments the failure counter.
    pub fn mission_over(&mut self, outcome: Outcome) {
        if self.state != State::Playing {
            return;
        }
        self.state = State::Outcome(outcome);
        let Some(m) = self.mission.clone().filter(|_| self.in_campaign && self.campaign.is_some()) else {
            return;
        };
        self.campaign_dirty = true;
        if outcome == Outcome::Defeat {
            // A lost attempt leaves the campaign as it was (band, recruits, values), apart from the
            // failure counter and a strategic mission's defeat level.
            self.restore_mission_start();
        }
        if let Some(c) = self.campaign.as_mut() {
            match outcome {
                Outcome::Victory => c.complete_file(&m),
                Outcome::Defeat => c.fail_file(&m),
            };
        }
    }

    /// End-of-mission transition (`FUN_004e3260` `0x4e3333..0x4e3374` → `FUN_004a05a0` **[bin]**):
    /// restore any clover-saved heroes (lucky flag cleared, KO reset, health ≥ 50) and clear their
    /// script KO flag before absorbing mission state into the campaign and entering
    /// [`State::Outcome`]. Returns the sprite indices of heroes restored from lucky state.
    pub fn finish_mission(
        &mut self,
        scene: &mut Scene,
        mut rt: Option<&mut ScriptRuntime>,
        outcome: Outcome,
    ) -> Vec<usize> {
        if self.state != State::Playing {
            return Vec::new();
        }
        let mut end_state = 0i32;
        if let Some(rt) = rt.as_deref_mut() {
            // End tally `FUN_004c6ef0`: `Finalize(0)` won / `Finalize(1)` lost (audit B7) [bin].
            rt.finalize(i32::from(outcome != Outcome::Victory));
            end_state = rt.host.mission_end_state;
        }
        let restored: Vec<usize> = scene.world.bonuses.lucky.iter().copied().collect();
        if !restored.is_empty() {
            scene.restore_lucky_heroes();
            if let Some(rt) = rt.as_deref_mut() {
                for &h in &restored {
                    if let Some(e) = rt.host.world.entities.iter_mut().find(|e| e.sprite == Some(h)) {
                        e.ko = false;
                    }
                }
            }
        }
        let mission_idx = self.mission.as_deref().and_then(|stem| {
            self.campaign
                .as_ref()
                .and_then(|c| c.missions.iter().position(|m| m.file.eq_ignore_ascii_case(stem)))
        });
        let is_ambush = mission_idx.is_some_and(|i| {
            self.campaign
                .as_ref()
                .is_some_and(|c| c.missions[i].kind == crate::campaign::MissionType::Ambush)
        });
        let mut stats = match rt.as_deref_mut() {
            Some(rt) => rt.collect_mission_stats(scene, outcome, is_ambush, 0),
            None => collect_scene_mission_stats(scene, outcome, is_ambush),
        };
        if let Some(rt) = rt {
            self.absorb_script(rt, scene);
        }
        if outcome == Outcome::Victory
            && self.in_campaign
            && let (Some(c), Some(i)) = (self.campaign.as_ref(), mission_idx)
        {
            stats.new_men_recruited = c.victory_recruits(i);
        }
        if self.in_campaign {
            if outcome == Outcome::Victory {
                self.campaign_total_score = self.campaign_total_score.saturating_add(stats.mission_score);
                self.campaign_total_spared = self.campaign_total_spared.saturating_add(stats.lives_spared);
                self.campaign_total_killed = self.campaign_total_killed.saturating_add(stats.enemies_killed);
                self.campaign_total_duration_secs = self
                    .campaign_total_duration_secs
                    .saturating_add(stats.duration_secs);
            }
            stats.campaign_total_score = Some(self.campaign_total_score);
            let denom = self.campaign_total_spared.saturating_add(self.campaign_total_killed);
            stats.campaign_spared_pct = Some(if denom == 0 {
                100
            } else {
                ((self.campaign_total_spared as f64 * 100.0) / denom as f64).floor() as u32
            });
            stats.campaign_total_duration_secs = Some(self.campaign_total_duration_secs);
        }
        self.mission_over(outcome);
        self.outcome_page = OutcomePage::Debrief;
        self.mission_end_state = end_state;
        self.mission_stats = Some(stats);
        restored
    }

    /// Advance from the debrief page to the mission statistics page (`0x529e60` → `0x52a090`).
    /// Returns `true` if the page changed.
    pub fn advance_outcome_page(&mut self) -> bool {
        if matches!(self.state, State::Outcome(_)) && self.outcome_page == OutcomePage::Debrief {
            self.outcome_page = OutcomePage::Stats;
            true
        } else {
            false
        }
    }

    /// Whether the outcome screen is a lost strategic Attack mission (which settles on defeat and
    /// can return to Sherwood via [`Self::advance_campaign`]).
    pub fn defeated_strategic_attack(&self) -> bool {
        self.state == State::Outcome(Outcome::Defeat)
            && self.in_campaign
            && self.campaign.as_ref().is_some_and(|c| {
                !c.over()
                    && self
                        .mission
                        .as_deref()
                        .and_then(|stem| c.by_file(stem))
                        .is_some_and(|m| {
                            m.kind == crate::campaign::MissionType::Attack && c.defeated.contains(&m.id)
                        })
            })
    }

    /// Whether the outcome screen offers "Next mission" (or "Return to Sherwood" after a lost
    /// strategic Attack mission).
    pub fn has_next(&self) -> bool {
        (self.state == State::Outcome(Outcome::Victory)
            && self.in_campaign
            && self.campaign.as_ref().is_some_and(|c| !c.over()))
            || self.defeated_strategic_attack()
    }

    /// The buttons of the outcome screen, in order.
    pub fn outcome_choices(&self) -> Vec<OutcomeChoice> {
        let mut v = Vec::new();
        if self.has_next() {
            v.push(OutcomeChoice::Next);
        }
        v.push(OutcomeChoice::Retry);
        v.push(OutcomeChoice::Menu);
        v
    }

    pub fn choose(&mut self, choice: OutcomeChoice) -> Command {
        if !matches!(self.state, State::Outcome(_)) {
            return Command::None;
        }
        match choice {
            OutcomeChoice::Continue => {
                self.advance_outcome_page();
                Command::None
            }
            OutcomeChoice::Next if self.has_next() => self.advance_campaign(),
            OutcomeChoice::Next => Command::None,
            OutcomeChoice::Retry => self.restart(),
            OutcomeChoice::Menu => self.back_to_menu(),
        }
    }

    fn restart(&mut self) -> Command {
        match self.mission.clone() {
            Some(m) => {
                let c = self.in_campaign;
                if c && !self.in_hq() {
                    self.restore_mission_start();
                }
                self.start_mission(&m, c)
            }
            None => Command::None,
        }
    }

    fn back_to_menu(&mut self) -> Command {
        self.state = State::Menu;
        self.mission = None;
        self.in_campaign = false;
        self.outcome_page = OutcomePage::Debrief;
        self.mission_end_state = 0;
        self.mission_stats = None;
        Command::Unload
    }

    /// Stage campaign data before writing the mission. A failed mission write must leave the
    /// previous slot's campaign intact, even when overwriting it with a standalone mission.
    pub fn save_with_campaign(&self, path: &std::path::Path, write_mission: impl FnOnce() -> Result<()>) -> Result<()> {
        use crate::save::campaign::{MissionCampaign, delete_mission_campaign, mission_campaign_path, save_mission_campaign};

        if !self.save_sidecars {
            return write_mission();
        }
        let (Some(c), Some(m)) = (self.campaign.as_ref().filter(|_| self.in_campaign), self.mission.as_ref()) else {
            write_mission()?;
            return delete_mission_campaign(path);
        };
        let pending = path.with_extension("pending");
        save_mission_campaign(&pending, &MissionCampaign {
            mission: m.clone(),
            start: self.mission_start.as_ref().map(crate::save::CampaignProgress::from_campaign),
            live: crate::save::CampaignProgress::from_campaign(c),
        })?;
        if let Err(e) = write_mission() {
            let _ = delete_mission_campaign(&pending);
            return Err(e);
        }
        std::fs::rename(mission_campaign_path(&pending), mission_campaign_path(path))?;
        Ok(())
    }

    /// Answer a HUD/menu action. Scene-level actions (camera, selection, crouch …) are the caller's
    /// and come back as [`Command::None`].
    pub fn on_ui(&mut self, action: &UiAction) -> Command {
        match (self.state, action) {
            (State::Menu, UiAction::StartMission(s)) => {
                let c = self
                    .campaign
                    .as_ref()
                    .is_some_and(|c| c.next().is_some_and(|m| m.file.eq_ignore_ascii_case(s)));
                self.start_mission(s, c)
            }
            (State::Menu, UiAction::PlayCampaign) => self.play_campaign(),
            (State::Menu, UiAction::NewCampaign) => self.new_campaign(),
            (State::Menu | State::Playing | State::Paused, UiAction::LoadSlot(slot)) => {
                self.loading_slot = Some(*slot);
                Command::LoadSave(*slot)
            }
            (State::Playing | State::Paused, UiAction::SaveSlot(slot)) => {
                Command::SaveToSlot(*slot)
            }
            // HQ campaign button (`hud+0x22b0` → `FUN_0050e880`, `Hud::hq_campaign`) [bin].
            (State::Playing, UiAction::OpenCampaignMap) => {
                self.open_map();
                Command::None
            }
            (State::Playing, UiAction::OpenPauseMenu) => {
                self.state = State::Paused;
                Command::OpenMenu(MenuScreen::Pause)
            }
            (State::Paused, UiAction::ResumeGame) => {
                self.state = State::Playing;
                Command::None
            }
            (State::Paused | State::Outcome(_), UiAction::RestartMission) => self.restart(),
            (
                State::Paused
                | State::Outcome(_)
                | State::Briefing
                | State::CampaignMap
                | State::TeamSelect
                | State::ProductionReport,
                UiAction::QuitToMainMenu,
            ) => {
                let c = self.back_to_menu();
                debug_assert_eq!(c, Command::Unload);
                Command::Unload
            }
            (_, UiAction::UpdateSettings(s)) => Command::ApplySettings(*s),
            (State::Menu, UiAction::PlayMovie(name)) => self.play_movie(name),
            (State::Menu, UiAction::SelectProfile(id)) => Command::SelectProfile(*id),
            (State::Menu, UiAction::CreateProfile { name, difficulty }) => Command::CreateProfile {
                name: name.clone(),
                difficulty: *difficulty,
            },
            (State::Menu, UiAction::RenameProfile { id, name }) => Command::RenameProfile {
                id: *id,
                name: name.clone(),
            },
            (State::Menu, UiAction::DeleteProfile(id)) => Command::DeleteProfile(*id),
            (_, UiAction::QuitGame) => {
                self.state = State::Quit;
                Command::Quit
            }
            _ => Command::None,
        }
    }
}

/// Team screen messages (`Level.res TEXT 0xf443b` [301] / [303]).
pub const NOTICE_REQUIRED: &str = "This character must take part in this mission.";
/// `[302]`: a mission skill nobody in the team has.
pub const NOTICE_SKILL: &str = "At least one of the characters sent on this mission must be able to do this action.";
/// `[303]`.
pub const NOTICE_EMPTY: &str = "Select a character to send on a mission.";
pub const NOTICE_FULL: &str = "The team is full.";
/// Toasts on arriving in Sherwood **[eng]** (the camp itself is what Game.exe shows).
pub const CAMP_NOTICE: &str = "Sherwood: click the map button (top right) or press M to choose the next mission.";
pub const CAMP_NOTICE_REPORT: &str =
    "Sherwood: the band has produced new supplies. Open the mission map (top right, or M) to read the production report.";

/// PC-local bark situation played by `FUN_004a05a0` (`0x4a05c8`: `vfunc+0x104(0x13, 0, 0xff)`)
/// when a clover-saved hero recovers (`X_PC_{RH,LJ,FT,LM,ST,WS}_E19_V00.wav`, populated exclusively
/// for the 6 named heroes) **[bin]**.
pub const PC_BARK_CLOVER_LUCKY: usize = 0x13;

/// Non-blocking HUD notice shown when a four-leaved clover saves a named hero from a lethal blow.
/// Note: `Game.exe` `0x6aab64` `"Oh! Quelle chance!"` is NPC global bark #96 (`CV E18`, `0x4223c8`),
/// not a clover popup, and `Level.res` has no dedicated clover-save message string; the original
/// signals the save via portrait `BTTN 0x0a5` (`0x5d73d0`) and plays PC bark `E19` on recovery
/// (`FUN_004a05a0`) **[bin]** / **[eng]**.
pub fn clover_saved_message(hero_name: &str) -> String {
    if hero_name.is_empty() {
        "Saved by a four-leaved clover!".to_string()
    } else {
        format!("{hero_name} was saved by a four-leaved clover!")
    }
}

/// Mission title, subtitle and briefing body. The `.red` title `TEXT` is `[name, subtitle,
/// paragraph]`, but most missions mark the last two `NOTUSED`; the briefing then is the first
/// dialog (one `Speaker: line` per line), followed by the objectives.
pub fn briefing_text(sys: &TextSystem, mission: &str) -> Option<(String, String, String)> {
    let code = mission_to_red_code(mission)?;
    let red = sys.briefing(code)?;
    let t = sys.text_strings(red.title_text_id)?;
    let get = |i: usize| {
        let s = t.get(i).map(|s| s.trim()).unwrap_or_default();
        if s.eq_ignore_ascii_case("NOTUSED") {
            String::new()
        } else {
            s.to_string()
        }
    };
    let mut body = get(2);
    if body.is_empty() {
        let lines: Vec<String> = (0..)
            .map_while(|i| sys.dialog_line(code, 0, i))
            .filter(|(_, l, _)| !l.trim().is_empty())
            .map(|(who, l, _)| format!("{who}: {}", l.trim()))
            .collect();
        body = lines.join("\n");
    }
    let goals: Vec<String> = sys
        .text_strings(red.objectives.text_id)
        .unwrap_or_default()
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("NOTUSED"))
        .map(|s| format!("- {s}"))
        .collect();
    if !goals.is_empty() {
        body = format!("{body}\n\nObjectives:\n{}", goals.join("\n"));
    }
    Some((get(0), get(1), body.trim().to_string()))
}

/// Filter out blank and placeholder debrief strings (`"notused"`, `"not used"`, `"notsued"`).
fn usable_debrief_line(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty()
        || t.eq_ignore_ascii_case("notused")
        || t.eq_ignore_ascii_case("not used")
        || t.eq_ignore_ascii_case("notsued")
    {
        None
    } else {
        Some(t.to_string())
    }
}

/// The mission's `.red` victory or defeat text for `end_state` (`#28 SetMissionEndState`,
/// `Game.exe` `0x50fde4`/`0x50fe60` → `0x52a130` `GetText(text_id, mission_end_state)`) **[bin]**.
///
/// Falls back to the first usable string when `end_state` is out of range or points at a blank /
/// `"notused"` placeholder.
pub fn outcome_text_for(
    sys: &TextSystem,
    mission: &str,
    outcome: Outcome,
    end_state: i32,
) -> Option<String> {
    let red = sys.briefing(mission_to_red_code(mission)?)?;
    let r = match outcome {
        Outcome::Victory => &red.victory,
        Outcome::Defeat => &red.defeat,
    };
    let t = sys.text_strings(r.text_id)?;
    usize::try_from(end_state)
        .ok()
        .and_then(|i| t.get(i))
        .and_then(|s| usable_debrief_line(s))
        .or_else(|| t.iter().find_map(|s| usable_debrief_line(s)))
}

/// The mission's default (index 0) `.red` victory or defeat text.
pub fn outcome_text(sys: &TextSystem, mission: &str, outcome: Outcome) -> Option<String> {
    outcome_text_for(sys, mission, outcome, 0)
}

/// Script entity of hero sprite `h`, if the script runs.
/// Coats of arms won in the running level (`WinBlazon` #178 minus `LoseBlazon` #179), each worth
/// its bonus' `+0xae` value (1 when the actor is not a bonus) **[bin]**.
pub fn level_coats(rt: &ScriptRuntime, scene: &Scene) -> usize {
    rt.host
        .blazons
        .iter()
        .filter(|&(_, &v)| v)
        .map(|(&e, _)| {
            rt.host
                .world
                .entities
                .get(e)
                .filter(|ent| ent.kind == crate::script::world::EntityKind::Bonus)
                .and_then(|ent| scene.world.bonuses.bonuses.get(ent.slot))
                .map_or(1, |b| usize::from(b.value))
        })
        .sum()
}

fn hero_entity(rt: &ScriptRuntime, h: usize) -> Option<&crate::script::world::Entity> {
    rt.host.world.entities.iter().find(|e| e.sprite == Some(h))
}

/// Live hero health for the HUD: `(hp, max)`. Script deaths and captures also show zero.
pub fn hero_health(scene: &Scene, script: Option<&ScriptRuntime>, h: usize) -> (f32, f32) {
    let hero = scene.actions.heroes.get(&h);
    let max_health = hero.map_or(100, |hero| hero.max_health.max(1));
    let max = f32::from(max_health);
    match script.and_then(|rt| hero_entity(rt, h)) {
        Some(e) if e.dead || e.tied => (0.0, max),
        _ => (
            hero.map_or(max, |hero| {
                hero.health.clamp(0, i32::from(max_health)) as f32
            }),
            max,
        ),
    }
}

/// The whole party is out: no hero is both alive and free. `FUN_004c6ef0` (`0x4c72bd..0x4c72eb`)
/// scans the PCs every tick and fails the mission (`FUN_004e3260`) unless one has `+0x4e8 != 0`
/// (alive) and `+0x5e8 == 0` (no enemy holds him) [bin]. So a party whose living heroes are all
/// downed and held by a guard loses, like a dead one. The engine reads "held" as a standing guard in
/// `MENACING_PC_IN_COMA` targeting the downed hero ([`hero_held`], the same mapping as
/// `Scene::lucky_captor`, **[inf]**) and keeps counting a tied (captured) hero as out **[inf]**.
/// False when the script does not run or no hero is bound to it.
pub fn party_down(scene: &Scene, script: Option<&ScriptRuntime>) -> bool {
    let Some(rt) = script else { return false };
    let states: Vec<bool> = scene
        .heroes()
        .into_iter()
        .filter(|&h| scene.sprites[h].kind == SpriteKind::Hero)
        .filter_map(|h| {
            let e = hero_entity(rt, h)?;
            (e.active && !e.removed).then_some(
                e.dead
                    || e.tied
                    || scene
                        .actions
                        .heroes
                        .get(&h)
                        .is_some_and(|hero| hero.health <= 0)
                    || hero_held(scene, h),
            )
        })
        .collect();
    !states.is_empty() && states.iter().all(|&d| d)
}

/// Downed hero `h` is held by an enemy (PC `+0x5e8`, set by the soldier AI menacing a PC in a coma,
/// `0x42adaf`, cleared when it leaves that state, `0x434e7b`) [bin; engine mapping inf].
pub fn hero_held(scene: &Scene, h: usize) -> bool {
    scene.actions.heroes.get(&h).is_some_and(|x| x.down())
        && scene.ai.npcs.iter().any(|n| {
            n.sub == crate::ai::sub::MENACING_PC_IN_COMA && n.target == Some(h) && !scene.is_down(n.sprite)
        })
}

/// Fallback body box around a character's feet, used only when the sprite bank is not open (the
/// pixel-exact pick needs it): a standing figure is about 28×70 px, a lying one about 60×30 px
/// **[eng: no pixels to test]**.
const BODY_HALF_W: f32 = 14.0;
const BODY_ABOVE: f32 = 64.0;
const BODY_BELOW: f32 = 6.0;
const LYING_HALF_W: f32 = 32.0;
const LYING_ABOVE: f32 = 26.0;
const LYING_BELOW: f32 = 8.0;

/// Pick priority: standing hostile NPCs and standing heroes first, then other standing NPCs, then
/// bodies (knocked out, tied, dead, netted).
fn pick_tier(scene: &Scene, i: usize) -> u8 {
    if let Some(h) = scene.actions.heroes.get(&i) {
        return if h.down() || h.netted.is_some() { 1 } else { 3 };
    }
    match scene.actions.npcs.get(&i) {
        Some(n) if n.down() || n.tied || n.netted.is_some() => 1,
        Some(_) if scene.is_hostile_npc(i) => 3,
        Some(_) => 2,
        None => 0,
    }
}

/// True if map point `p` lies on character `i`'s drawn body. Every character class's cursor test
/// (soldier `0x4a4aa0`, civilian `0x470d00`, PC `0x48af40`) ends in `FUN_005b9e30`: inside the
/// current frame's rectangle (`FUN_00608400`), the frame is drawn into a scratch surface and the
/// pixel under the cursor must be neither the transparent key nor the shadow tint (`game+0x4aa6`,
/// set per lighting mode in `0x4c0510`); shadow pixels count only for a blipped element (byte `+8`,
/// passed as the third argument) **[bin]**. So the pick is pixel-exact, with no margin and no box.
pub fn on_body(scene: &Scene, i: usize, p: (f32, f32), tick: u64) -> bool {
    let Some(s) = scene.sprites.get(i) else { return false };
    if s.hidden {
        return false;
    }
    if let Some(bank) = scene.bank.as_deref() {
        let Some(pl) = scene.sprite_placement_at(i, tick) else { return false };
        let (x, y) = (p.0.floor() as i32 - pl.x, p.1.floor() as i32 - pl.y);
        return match bank.pixel(pl.bank_frame, x, y) {
            Some(crate::formats::KEY_TRANSPARENT) | None => false,
            Some(crate::formats::KEY_SHADOW) => scene.is_blipped(i),
            Some(_) => true,
        };
    }
    // No pixel bank: fall back to the frame rectangle (when the `.dic` sizes are known) and the
    // feet-anchored body box.
    if !scene.frame_sizes.is_empty()
        && !crate::scene::sprite_contains_point(s, &scene.frame_sizes, p, tick, crate::scene::PICK_TOLERANCE)
    {
        return false;
    }
    let lying = pick_tier(scene, i) == 1;
    let (hw, above, below) = if lying {
        (LYING_HALF_W, LYING_ABOVE, LYING_BELOW)
    } else {
        (BODY_HALF_W, BODY_ABOVE, BODY_BELOW)
    };
    let f = scene.feet_of(i);
    (p.0 - f.0).abs() <= hw && p.1 >= f.1 - above && p.1 <= f.1 + below
}

/// Characters the player can point at: heroes and NPCs, not carried, not hidden.
fn pickable_characters(scene: &Scene) -> impl Iterator<Item = usize> + '_ {
    scene
        .actions
        .heroes
        .keys()
        .chain(scene.actions.npcs.keys())
        .copied()
        .filter(|&i| !scene.actions.npcs.get(&i).is_some_and(|n| n.carried_by.is_some()))
        .filter(|&i| scene.sprites.get(i).is_some_and(|s| !s.hidden))
}

/// Character whose drawn body covers `p` (no slack): the highest [`pick_tier`] (a live enemy
/// beats the corpse he stands on), then the front-most.
fn character_hit(scene: &Scene, p: (f32, f32), tick: u64) -> Option<usize> {
    pickable_characters(scene)
        .filter(|&i| on_body(scene, i, p, tick))
        .max_by_key(|&i| (pick_tier(scene, i), scene.sprites[i].sort_y_at(tick), i))
}

/// Character under map point `p` for the cursor and clicks: the one whose drawn body covers `p`
/// ([`character_hit`]), else, zoomed out, the nearest within the pick slack ([`near_pick`]).
pub fn pick_character(scene: &Scene, p: (f32, f32), tick: u64) -> Option<usize> {
    character_hit(scene, p, tick).or_else(|| match near_pick(scene, p, tick) {
        Some(NearPick::Character(i)) => Some(i),
        _ => None,
    })
}

/// A thing picked by proximity rather than by its pixels ([`near_pick`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NearPick {
    Character(usize),
    Scroll(usize),
    Bonus(usize),
    Target(usize),
    /// A door link (as [`Scene::door_at`]).
    Door(usize),
}

/// Bonus a plain right click at `p` sends hero `h` to: the net over the character under the cursor when he
/// can take it ([`Scene::net_to_take`]). Characters come before bonuses otherwise.
pub fn net_under(scene: &Scene, h: usize, p: (f32, f32), tick: u64) -> Option<usize> {
    scene.net_to_take(h, pick_character(scene, p, tick)?)
}

/// Distance from `p` to the segment `a`–`b`.
fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - (a.0 + t * dx)).hypot(p.1 - (a.1 + t * dy))
}

/// Zoomed-out proximity pick **[eng]**: with a non-zero [`Scene::pick_slack`] (camera zoom
/// below 1, [`crate::scene::PickSlack::for_zoom`]) and nothing hit exactly at `p` (no character
/// body, scroll, bonus, target or door outline under it), the nearest clickable thing within
/// the minimum on-screen pick size: a character within `slack.character` of its body line
/// (feet → head), a scroll / bonus / interactive or shootable target / hot door within
/// `slack.item` of its centre. Nearest wins; at equal distance characters first. Exact picks
/// always beat proximity, so zooming out never changes what a click on drawn pixels does, and
/// at zoom >= 1 there is no slack at all (hitboxes match the sprites). The cursor and the
/// clicks go through the same picks (`pick_character`, `Scene::scroll_at_tick`, ...).
pub fn near_pick(scene: &Scene, p: (f32, f32), tick: u64) -> Option<NearPick> {
    let slack = scene.pick_slack;
    if slack.is_exact() {
        return None;
    }
    if character_hit(scene, p, tick).is_some()
        || scene.scroll_hit(p, tick).is_some()
        || scene.bonus_hit(p, tick).is_some()
        || scene.target_hit(p, tick).is_some()
        || scene.door_hit(p).is_some()
    {
        return None;
    }
    let mut best: Option<(f32, u8, NearPick)> = None;
    let mut offer = |d: f32, rank: u8, pick: NearPick| {
        if best.is_none_or(|(bd, br, _)| d < bd || (d == bd && rank < br)) {
            best = Some((d, rank, pick));
        }
    };
    let fs = &scene.frame_sizes;
    if slack.character > 0.0 {
        for i in pickable_characters(scene) {
            let feet = scene.feet_of(i);
            let head = scene.head_point(i, tick).unwrap_or((feet.0, feet.1 - crate::scene::HEAD_Z_STANDING));
            let d = segment_distance(p, feet, head);
            if d <= slack.character {
                offer(d, 0, NearPick::Character(i));
            }
        }
    }
    if slack.item > 0.0 {
        let near = |sprite: Option<usize>| -> Option<f32> {
            let sp = scene.sprites.get(sprite?)?;
            if sp.hidden {
                return None;
            }
            crate::scene::sprite_centre_distance(sp, fs, p, tick).filter(|&d| d <= slack.item)
        };
        // Same filters as `ScrollSystem::scroll_at` / `BonusSystem::bonus_at` / `TargetSystem::target_at`.
        let scrolls = &scene.world.scrolls.scrolls;
        for sc in scrolls.iter().filter(|s| !s.collected || !s.consumable) {
            if let Some(d) = near(sc.sprite) {
                offer(d, 1, NearPick::Scroll(sc.index));
            }
        }
        let bonuses = &scene.world.bonuses;
        for b in bonuses.bonuses.iter().filter(|b| !b.collected && !bonuses.is_trophy(b.index)) {
            if let Some(d) = near(b.sprite) {
                offer(d, 1, NearPick::Bonus(b.index));
            }
        }
        let targets = &scene.world.targets;
        for t in targets.targets.iter().filter(|t| t.active && (t.flags != 0 || targets.is_shootable(t.index))) {
            let d = match t.sprite {
                // Distance to the drawn frame, not its centre: a tall lever or gate mechanism is
                // still found just beside its edge. A 1×1 placeholder frame (a used mechanism
                // frozen on its anim 160, H04 bridges) draws nothing and is never offered **[eng]**.
                Some(si) => scene
                    .sprites
                    .get(si)
                    .filter(|sp| !sp.hidden)
                    .and_then(|sp| crate::scene::sprite_rect_at(sp, fs, tick))
                    .filter(|&(_, _, w, h)| w > 2.0 || h > 2.0)
                    .map(|(x, y, w, h)| {
                        let dx = (x - p.0).max(p.0 - (x + w)).max(0.0);
                        let dy = (y - p.1).max(p.1 - (y + h)).max(0.0);
                        dx.hypot(dy)
                    })
                    .filter(|&d| d <= slack.item),
                None => poly_centre(&t.poly).map(|c| (p.0 - c.0).hypot(p.1 - c.1)).filter(|&d| d <= slack.item),
            };
            if let Some(d) = d {
                offer(d, 2, NearPick::Target(t.index));
            }
        }
        for (link, poly) in scene.hot_doors() {
            if let Some(c) = poly_centre(poly) {
                let d = (p.0 - c.0).hypot(p.1 - c.1);
                if d <= slack.item {
                    offer(d, 3, NearPick::Door(link));
                }
            }
        }
    }
    best.map(|b| b.2)
}

/// Centre of `poly`'s bounding box.
fn poly_centre(poly: &[crate::formats::level::Point]) -> Option<(f32, f32)> {
    let xs = poly.iter().map(|p| p.0 as f32);
    let ys = poly.iter().map(|p| p.1 as f32);
    let (x0, x1) = xs.fold(None, |a: Option<(f32, f32)>, x| Some(a.map_or((x, x), |(l, h)| (l.min(x), h.max(x)))))?;
    let (y0, y1) = ys.fold(None, |a: Option<(f32, f32)>, y| Some(a.map_or((y, y), |(l, h)| (l.min(y), h.max(y)))))?;
    Some(((x0 + x1) / 2.0, (y0 + y1) / 2.0))
}

/// Hero picked at `p` ([`pick_character`]).
pub fn pick_hero(scene: &Scene, p: (f32, f32), tick: u64) -> Option<usize> {
    pick_character(scene, p, tick).filter(|i| scene.actions.heroes.contains_key(i))
}

/// NPC (or body) picked at `p` ([`pick_character`]).
pub fn pick_npc(scene: &Scene, p: (f32, f32), tick: u64) -> Option<usize> {
    pick_character(scene, p, tick).filter(|i| scene.actions.npcs.contains_key(i))
}

/// Context cursor for the map point `p` (map pixels): what a click there would do for the selected
/// heroes. `armed` = order armed by G/H/J. HUD hits are checked by the caller **[inf: the original
/// cursor modes, `notes/hud-menus.md`]**.
pub fn context_cursor(
    scene: &Scene,
    hud: &Hud,
    selected: &[usize],
    armed: Option<Order>,
    p: (f32, f32),
    tick: u64,
) -> CursorKind {
    context_cursor_with_modifier(scene, hud, selected, armed, p, tick, false)
}

/// Walk-up preview of an armed bow over a character out of bow range **[eng]**: `(shooter,
/// target, stop)` when [`context_cursor`] shows [`CursorKind::TargetWalk`] at map point `p`,
/// `stop` being [`Scene::shoot_walk_stop`]. Drawn by `main.rs::draw_shoot_walk_preview`.
pub fn shoot_walk_preview(
    scene: &Scene,
    selected: &[usize],
    armed: Option<Order>,
    p: (f32, f32),
    tick: u64,
) -> Option<(usize, usize, (f32, f32))> {
    let (h, v) = shoot_walk_pair(scene, selected, armed, p, tick)?;
    Some((h, v, scene.shoot_walk_stop(h, v)?))
}

/// Shooter and target of [`shoot_walk_preview`], without the search for the spot (a few ms).
pub fn shoot_walk_pair(
    scene: &Scene,
    selected: &[usize],
    armed: Option<Order>,
    p: (f32, f32),
    tick: u64,
) -> Option<(usize, usize)> {
    if armed != Some(Order::Shoot) || pick_hero(scene, p, tick).is_some() {
        return None;
    }
    let lead = selected.first().copied()?;
    let v = pick_npc(scene, p, tick)?;
    let h = scene.armed_hero(selected, Order::Shoot).unwrap_or(lead);
    scene.can_order(h, Order::Shoot, v).ok()?;
    Some((h, v))
}

/// Like [`context_cursor`], with `modifier` (`Shift` held for tie-up / forced pickpocket).
pub fn context_cursor_with_modifier(
    scene: &Scene,
    hud: &Hud,
    selected: &[usize],
    armed: Option<Order>,
    p: (f32, f32),
    tick: u64,
    modifier: bool,
) -> CursorKind {
    // Ground-targeting (purse, net, wasps) and self-targeting (meat, whistle, ale) armed orders
    // fire on any map click (`main.rs::fire_armed_at`), so show an actionable cursor everywhere
    // when the armed hero can execute them, or `Cancel` otherwise.
    if let Some(o) = armed
        && (o.targets_ground() || o.on_self())
    {
        let Some(h) = scene.armed_hero(selected, o) else {
            return CursorKind::Cancel;
        };
        let ok = if o.on_self() || o == Order::Shield {
            scene.can_order(h, o, if o.on_self() { h } else { usize::MAX }).is_ok()
        } else {
            scene.can_throw_at(h, o, p).is_ok()
        };
        let owns = (0..3).any(|k| scene.slot_order(h, k) == Some(o));
        return match (item_cursor(o).filter(|_| owns), ok) {
            (Some(_), _) => CursorKind::Item(o, ok),
            (None, true) if o.targets_ground() => CursorKind::Target,
            (None, true) => CursorKind::Interact,
            (None, false) => CursorKind::Cancel,
        };
    }
    if let Some(h) = pick_hero(scene, p, tick) {
        // Heal armed (item 16): any hero, the healer included (`FUN_004df550`, target pick mode 0x10).
        if armed == Some(Order::Heal)
            && let Some(healer) = scene.armed_hero(selected, Order::Heal)
        {
            return CursorKind::Item(Order::Heal, scene.can_order(healer, Order::Heal, h).is_ok());
        }
        // Little John with his hands cupped: a selected jumper climbs onto them (`0x490f10`).
        if scene.legup_rider_for(selected, h).is_some() {
            return CursorKind::Interact;
        }
        // Stuteley takes the net off a teammate like off anybody (`0x4b14a0`) on a plain click.
        if !modifier && selected.first().is_some_and(|&x| scene.net_to_take(x, h).is_some()) {
            return CursorKind::Interact;
        }
        // A knocked-out or netted teammate: wake / free them (`FUN_00483500`).
        if (scene.hero_down(h) || scene.hero_netted(h))
            && let Some(&lead) = selected.iter().find(|&&x| x != h)
        {
            return if scene.can_order(lead, Order::Revive, h).is_ok() {
                CursorKind::Interact
            } else {
                CursorKind::Cancel
            };
        }
        let slot = hud
            .heroes
            .iter()
            .position(|x| x.sprite_idx == h)
            .unwrap_or(0)
            .min(4) as u8;
        return CursorKind::SelectHero(slot);
    }
    let lead = selected.first().copied();
    if let Some(v) = pick_npc(scene, p, tick) {
        let Some(h) = lead else {
            return CursorKind::Default;
        };
        if let Some(o) = armed {
            let h = scene.armed_hero(selected, o).unwrap_or(h);
            let ok = scene.can_order(h, o, v).is_ok();
            let in_range = scene.in_throw_range(h, o, scene.feet_of(v), Some(v));
            return match (o, ok) {
                _ if item_cursor(o).is_some() => CursorKind::Item(o, ok && in_range),
                // Out of bow range the hero walks up first **[eng]** (`shoot_walk_preview`).
                (Order::Shoot, true) if !scene.target_in_bow_range(h, v) => CursorKind::TargetWalk,
                (Order::Shoot, true) => CursorKind::Target,
                (Order::Shoot, false) => CursorKind::TargetRed,
                (_, true) => CursorKind::Knockout,
                (_, false) => CursorKind::AttackRed,
            };
        }
        if !modifier && scene.net_to_take(h, v).is_some() {
            return CursorKind::Interact;
        }
        let down = scene.actions.npcs.get(&v).is_some_and(|n| n.down());
        if !down && !modifier {
            // Beggar (`FUN_00470f70`): give money `0x67`, or `0x68` when the purse holds under 50 [obs].
            // The test ignores a scroll the beggar holds; the click then takes the scroll [obs].
            if let Some(can_pay) = scene.beggar_cursor(h, v) {
                return if can_pay {
                    CursorKind::GiveMoney
                } else {
                    CursorKind::GiveMoneyShort
                };
            }
            // An NPC holding a scroll (`AttachScrollToNPC`): talk cursor `0xf8`, the right click takes
            // the scroll (`FUN_0048c380` / `FUN_0048be40`, `+0x500 != 0`) [obs].
            if scene.npc_scroll_for(h, v).is_some() {
                return CursorKind::Talk;
            }
        }
        return match scene.npc_context_order(h, v, modifier) {
            Ok(order @ (Order::Tie | Order::Finish | Order::Search | Order::Carry)) => {
                if scene.can_order(h, order, v).is_ok() {
                    if order == Order::Finish { CursorKind::Attack } else { CursorKind::Interact }
                } else {
                    CursorKind::Cancel
                }
            }
            Ok(Order::Pickpocket) => CursorKind::Interact,
            Ok(order @ (Order::Punch | Order::Sword)) => {
                if scene.can_order(h, order, v).is_ok() {
                    CursorKind::Attack
                } else {
                    CursorKind::AttackRed
                }
            }
            Ok(_) => CursorKind::Interact,
            Err(_) => CursorKind::Default,
        };
    }
    if let Some(order) = armed
        && let Some(ti) = scene.aim_target_at(order, p, tick)
    {
        // `FUN_004dd410` case 1: the bow cursor is green only when `FUN_0047b760` finds the
        // target in range; out of range it is `CUR 0x113` (red target art) and the click shoots
        // nothing (`FUN_004df070`) [bin]. Same test as the order (`Scene::can_aim_target`).
        let sprite = scene.world.targets.targets.get(ti).and_then(|t| t.sprite);
        let can_shoot = scene
            .armed_hero(selected, order)
            .zip(sprite)
            .is_some_and(|(h, s)| scene.can_aim_target(h, order, s).is_ok());
        return if order != Order::Shoot {
            CursorKind::Item(order, can_shoot)
        } else if can_shoot {
            CursorKind::Target
        } else {
            CursorKind::TargetRed
        };
    }
    match armed {
        // The bow keeps its aiming cursor everywhere; red where there is nothing to shoot.
        Some(Order::Shoot) => return CursorKind::TargetRed,
        Some(o) if item_cursor(o).is_some() && scene.armed_hero(selected, o).is_some() => return CursorKind::Item(o, false),
        Some(_) => return CursorKind::Cancel,
        None => {}
    }
    if scene.scroll_at_tick(p, tick).is_some() {
        return CursorKind::Interact;
    }
    // Bonus pickup cursor (`RHElementBonus::vfunc+0x18` `0x4a7840` → `vfunc+0x1c` `0x4b29c0`):
    // with no hero selected, fall through to ground cursor (`0x4a7851`); otherwise `vfunc+0x6c`
    // (`FUN_004a78c0` = `can_collect_bonus`) chooses `CUR 0x5b` (`Interact`) or `CUR 0x5c`
    // (`InteractDisabled`, greyed-out hand with red arrow, `0x4b2a55`) **[bin]**.
    // (The original restricts bonus hover to 1 selected hero `[game+0x4a00] <= 1` and uses
    // `0xca..=0xce` for normal bonuses of value 1..=5; our engine also supports multi-select via
    // `selected.first()`, matching `main.rs` bonus click dispatch.)
    if let Some(h) = lead
        && let Some(b) = scene.bonus_at_tick(p, tick)
    {
        return if scene.can_collect_bonus(h, b) {
            CursorKind::Interact
        } else {
            CursorKind::InteractDisabled
        };
    }
    if let Some(ti) = scene.target_at_tick(p, tick) {
        if let Some(kind) = selected.iter().find_map(|&h| scene.target_interact_kind(h, ti)) {
            return target_cursor(kind);
        }
        if let Some(t) = scene.world.targets.targets.get(ti)
            && t.flags & !crate::world::TARGET_FLAG_ARROW != 0
        {
            return CursorKind::Cancel;
        }
    }
    if let Some(h) = lead
        && let Some((_, _, up)) = scene.crossing_at(h, p)
    {
        return if up { CursorKind::JumpUp } else { CursorKind::JumpDown };
    }
    let Some(nav) = scene.nav.as_ref() else {
        return CursorKind::Default;
    };
    if lead.is_some()
        && let Some(i) = scene.door_at(p)
    {
        // `FUN_004cc970` [bin]: the lock picks for exactly one selected hero with skill 0x1c.
        return match nav.is_door_open_for_pc(i) {
            true => CursorKind::Door,
            false if !lock_picker_alone(scene, selected) => CursorKind::Locked,
            false if nav.is_door_lockpickable(i) => CursorKind::PickLock,
            false => CursorKind::PickLockNo,
        };
    }
    if lead.is_some() && scene.locked_door_frame_at(p).is_some() {
        return if lock_picker_alone(scene, selected) { CursorKind::PickLockNo } else { CursorKind::Locked };
    }
    match (lead, nav.locate(p, None)) {
        // Plain arrow over walkable ground (playtest: the sandal cursor read as "no cursor").
        (None, _) | (Some(_), Some(_)) => CursorKind::Default,
        (Some(_), None) => CursorKind::Blocked,
    }
}

/// One hero is selected and holds skill 0x1c (`FUN_004e34f0`).
fn lock_picker_alone(scene: &Scene, selected: &[usize]) -> bool {
    matches!(selected, &[h] if scene.actions.heroes.contains_key(&h)
        && scene.door_user_of(h) == crate::nav::DoorUser::Pc { pick: true })
}

/// Cursor over a `BOOM` target the hero can use, by interaction kind (`RHElementTarget::vfunc+0x1c`
/// `0x4bb320` → `FUN_004baff0`) [bin]: the castle gate / drawbridge mechanisms show the sword
/// `CUR 0xc5`, handles the cog `0xc6`, kickable logs and rocks the boot `0x112`, skill-`0x17`
/// targets `0x70`, take targets the hand `0x5b`, an armoured handle `0x67`. Game.exe shows them
/// only with one PC selected (`0x4bb240`: `[game+0x4a00] <= 1`); the engine takes the first
/// selected hero who can use the target **[eng]**.
pub fn target_cursor(kind: crate::world::TargetInteractKind) -> CursorKind {
    use crate::world::TargetInteractKind as K;
    match kind {
        K::Skill17 => CursorKind::TargetSkill,
        K::Kick => CursorKind::TargetKick,
        K::Lever => CursorKind::TargetMechanism,
        K::Search => CursorKind::TargetHandle,
        K::Take => CursorKind::Interact,
        K::ArmourHandle => CursorKind::GiveMoney,
    }
}

/// A clickable button of the briefing / outcome screens.
#[derive(Debug, Clone, Copy)]
pub struct PanelButton<A> {
    pub rect: FRect,
    pub action: A,
}

fn contains(r: &FRect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// The button under `(x, y)`.
pub fn hit<A: Copy>(buttons: &[PanelButton<A>], x: f32, y: f32) -> Option<A> {
    buttons
        .iter()
        .find(|b| contains(&b.rect, x, y))
        .map(|b| b.action)
}

/// Layout of a centred parchment panel with a title, a body and a row of buttons.
struct Panel {
    rect: FRect,
}

/// Panel as wide as the parchment `PIC 0xa2` (one strip, stretched vertically only).
fn panel_rect(sys: &TextSystem, view: (u32, u32), h: f32) -> Panel {
    let w = sys
        .pic(0xa2)
        .map_or(560.0, |p| p.width as f32)
        .min(view.0 as f32 - 16.0);
    let h = h.min(view.1 as f32 - 40.0);
    Panel {
        rect: FRect::new((view.0 as f32 - w) / 2.0, (view.1 as f32 - h) / 2.0, w, h),
    }
}

fn button_rects(p: &Panel, n: usize) -> Vec<FRect> {
    let (bh, gap) = (32.0f32, 10.0f32);
    let bw = if n <= 1 {
        130.0
    } else {
        ((p.rect.w - 36.0 - (n - 1) as f32 * gap) / n as f32).clamp(130.0, 160.0)
    };
    let total = n as f32 * bw + (n.saturating_sub(1)) as f32 * gap;
    let x0 = p.rect.x + (p.rect.w - total) / 2.0;
    let y = p.rect.y + p.rect.h - bh - 22.0;
    (0..n)
        .map(|i| FRect::new(x0 + i as f32 * (bw + gap), y, bw, bh))
        .collect()
}

/// Draw a panel: dimmed backdrop, parchment, title, body text, buttons (hovered one highlighted).
#[allow(clippy::too_many_arguments)]
fn draw_panel<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    p: &Panel,
    title: &str,
    subtitle: &str,
    body: &str,
    buttons: &[(FRect, String)],
    mouse: (f32, f32),
) -> Result<()> {
    let view = canvas.output_size()?;
    canvas.set_blend_mode(BlendMode::Blend);
    canvas.set_draw_color(Color::RGBA(0, 0, 0, 140));
    canvas.fill_rect(FRect::new(0.0, 0.0, view.0 as f32, view.1 as f32))?;
    // Parchment body (tiled `PIC 0xa2` strips across the panel width), else a brown box.
    let r = p.rect;
    let drawn = tex
        .draw_vertical_parchment(canvas, sys, 0xa2, r.x as i32, r.y as i32, r.h as u32)?
        .is_some();
    if !drawn {
        canvas.set_draw_color(Color::RGBA(196, 168, 112, 240));
        canvas.fill_rect(r)?;
    }
    if !drawn {
        canvas.set_draw_color(Color::RGB(70, 45, 20));
        canvas.draw_rect(r)?;
    }
    let title_font = sys
        .font("MissionTitle")
        .or_else(|| sys.font("MenuButtonEnabled"))
        .or_else(|| sys.font("PopupScroll"));
    let body_font = sys
        .font("PopupScroll")
        .or_else(|| sys.font("ActiveShortBriefing"));
    let mut y = r.y as i32 + 26;
    let inner = (r.x as i32 + 40, (r.w as i32 - 80).max(40) as u32);
    if let Some(f) = title_font {
        let w = line_width(f, title);
        tr.draw_line(canvas, f, title, r.x as i32 + (r.w as i32 - w) / 2, y)?;
        y += f.height as i32 + 8;
    }
    if let Some(f) = body_font {
        if !subtitle.is_empty() {
            let w = line_width(f, subtitle);
            tr.draw_line(canvas, f, subtitle, r.x as i32 + (r.w as i32 - w) / 2, y)?;
            y += f.height as i32 + 12;
        }
        let bottom = r.y as i32 + r.h as i32 - 70;
        for para in body.split('\n') {
            if y >= bottom {
                break;
            }
            y += tr
                .draw_wrapped(
                    canvas,
                    f,
                    para,
                    (inner.0, y, inner.1, (bottom - y).max(0) as u32),
                    2,
                )?
                .max(f.height as i32 / 2)
                + 6;
        }
    }
    let bfont = sys.font("MenuButtonEnabled").or(body_font);
    for (br, label) in buttons {
        let hover = contains(br, mouse.0, mouse.1);
        canvas.set_draw_color(if hover {
            Color::RGBA(120, 80, 30, 230)
        } else {
            Color::RGBA(80, 52, 22, 220)
        });
        canvas.fill_rect(*br)?;
        canvas.set_draw_color(Color::RGB(230, 200, 120));
        canvas.draw_rect(*br)?;
        if let Some(f) = bfont {
            let w = line_width(f, label);
            tr.draw_line(
                canvas,
                f,
                label,
                (br.x + (br.w - w as f32) / 2.0) as i32,
                (br.y + (br.h - f.height as f32) / 2.0) as i32,
            )?;
        }
    }
    Ok(())
}

fn line_width(f: &crate::formats::bfn::BitmapFont, s: &str) -> i32 {
    f.measure_line(s)
}

/// Draw the briefing screen of `mission`; returns its single button ("Start", Enter).
#[allow(clippy::too_many_arguments)]
pub fn draw_briefing<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    mission: &str,
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<()>>> {
    let (title, sub, body) = briefing_text(sys, mission)
        .unwrap_or_else(|| (mission.to_string(), String::new(), String::new()));
    let p = panel_rect(sys, canvas.output_size()?, 560.0);
    let rects = button_rects(&p, 1);
    draw_panel(
        canvas,
        tex,
        tr,
        sys,
        &p,
        &title,
        &sub,
        &body,
        &[(rects[0], "Start".into())],
        mouse,
    )?;
    Ok(vec![PanelButton {
        rect: rects[0],
        action: (),
    }])
}

/// Fallback mission statistics builder when running without a [`ScriptRuntime`] (`--no-script`).
fn collect_scene_mission_stats(
    scene: &Scene,
    outcome: Outcome,
    is_ambush: bool,
) -> crate::ui::stats::MissionStats {
    let counters = crate::script::runtime::MissionCounters::from_scene(scene);
    let mut total_enemies = 0u32;
    let mut lives_spared = 0u32;
    let mut enemies_killed = 0u32;
    let mut enemies_neutralized = 0u32;
    for npc in scene.ai.npcs.iter().filter(|n| n.role == crate::ai::Role::Guard) {
        total_enemies += 1;
        if let Some(a) = scene.actions.npcs.get(&npc.sprite) {
            if a.state == crate::actions::NpcState::Dead || a.health <= 0 {
                enemies_killed += 1;
            } else {
                lives_spared += 1;
                if matches!(a.state, crate::actions::NpcState::KnockedOut { .. }) || a.tied {
                    enemies_neutralized += 1;
                }
            }
        } else {
            lives_spared += 1;
        }
    }
    if total_enemies == 0 {
        total_enemies = counters.total_enemies;
        lives_spared = total_enemies;
    }
    let merry_men_lost = scene
        .actions
        .heroes
        .values()
        .filter(|h| h.state == Some(crate::actions::NpcState::Dead) || h.health <= 0)
        .count() as u32;
    let mut mission_score = enemies_killed as i32 * crate::ui::stats::SCORE_ENEMY_KILLED;
    if outcome == Outcome::Victory {
        mission_score += enemies_neutralized as i32 * crate::ui::stats::SCORE_ENEMY_NEUTRALIZED;
        if !is_ambush {
            mission_score += crate::ui::stats::SCORE_MISSION_WIN_BONUS;
        }
    }
    crate::ui::stats::MissionStats {
        outcome,
        money_raised: scene.actions.purse,
        money_in_coffers: counters.money_in_coffers,
        money_on_characters: counters.money_on_characters,
        lives_spared,
        total_enemies,
        enemies_killed,
        enemies_neutralized,
        new_men_recruited: 0,
        merry_men_lost,
        allied_soldiers_lost: 0,
        mission_score,
        duration_secs: 0,
        joined_profiles: Vec::new(),
        campaign_total_score: None,
        campaign_spared_pct: None,
        campaign_total_duration_secs: None,
    }
}

/// Draw the two-step victory/defeat screen (`0x529ab0`): page 1 shows the `.red` debrief scroll
/// (`0x529e60`), page 2 shows the `RHMissionStat` statistics scroll (`0x52a090` → `0x528e00`).
#[allow(clippy::too_many_arguments)]
pub fn draw_outcome<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    flow: &GameFlow,
    outcome: Outcome,
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<OutcomeChoice>>> {
    let mission = flow.mission.as_deref().unwrap_or("");
    let sub = briefing_text(sys, mission)
        .map(|t| t.0)
        .unwrap_or_else(|| mission.to_string());
    if flow.outcome_page == OutcomePage::Debrief
        && let Some(body) = outcome_text_for(sys, mission, outcome, flow.mission_end_state)
    {
        return crate::ui::stats::draw_debrief_scroll(
            canvas, tex, tr, sys, outcome, &sub, &body, mouse,
        );
    }
    let fallback;
    let stats = match flow.mission_stats.as_ref() {
        Some(s) => s,
        None => {
            fallback = crate::ui::stats::MissionStats {
                outcome,
                ..Default::default()
            };
            &fallback
        }
    };
    let choices = flow.outcome_choices();
    crate::ui::stats::draw_stats_screen(canvas, tex, tr, sys, stats, &sub, &choices, mouse)
}

/// Draw the Sherwood production report modal (`0x57b160` `#239 Debrief` → `0x5a1c30` / `0x539530`).
#[allow(clippy::too_many_arguments)]
pub fn draw_production_report<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    flow: &GameFlow,
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<crate::ui::production_report::ProductionReportChoice>>> {
    let fallback;
    let report = match flow.production_report.as_ref() {
        Some(r) => r,
        None => {
            fallback = crate::campaign::ProductionReport::default();
            &fallback
        }
    };
    crate::ui::production_report::draw_production_report(canvas, tex, tr, sys, report, mouse)
}

/// Camera after a minimap click: centred on `(x, y)`, clamped to the map.
pub fn camera_on(scene: &Scene, view: (u32, u32), zoom: f32, at: (f32, f32)) -> Camera {
    let map = (scene.backdrop.width, scene.backdrop.height);
    let mut cam = Camera::centered_on(at, view, zoom);
    cam.clamp(map, view);
    // A level smaller than the window (far zoom) is centred on that axis (R44) [eng].
    cam.centre_small_axes(map, view);
    cam
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::{CampaignMission, MissionType};

    /// Review R33 H2: a reserve pile picked up in Sherwood leaves `stock` (the `0x580430` recount)
    /// and rides on in the hero's band ammo, so stock + band ammo is unchanged after leaving.
    #[test]
    fn sherwood_reserve_pickup_rides_on_in_band_ammo() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.production[0].stock = 12;
        let rb = c.band.iter().position(|m| m.profile <= 1).expect("Robin in the band");
        c.band[rb].ammo = Some([0, 0, 0]);
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        f.mission = Some(HQ_FILE.to_string());
        let mut scene = Scene::load(&gd, HQ_FILE).unwrap();
        f.apply_campaign_to_scene(&mut scene);
        let robin = scene
            .heroes()
            .into_iter()
            .find(|&h| crate::campaign::pc_index(&scene.sprites[h].label).is_some_and(|p| p <= 1))
            .expect("Robin in Sherwood");
        assert_eq!(scene.actions.heroes[&robin].ammo, [0, 0, 0], "camp heroes carry their band ammo");
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        f.link_script(&mut rt);
        rt.start(&scene);
        for t in 1..5 {
            scene.step(t);
            rt.tick(&mut scene);
            rt.apply(&mut scene);
        }
        let base = scene.world.bonuses.base_count();
        let pile = (base..scene.world.bonuses.bonuses.len())
            .find(|&i| scene.world.bonuses.bonuses[i].kind == 0)
            .expect("an arrow pile in the reserve");
        assert!(scene.pick_up_bonus(robin, pile));
        let taken: u16 = scene.actions.heroes[&robin].ammo.iter().sum();
        assert!(taken > 0);
        for t in 5..7 {
            scene.step(t);
            rt.tick(&mut scene);
            rt.apply(&mut scene);
        }
        f.absorb_script(&mut rt, &scene);
        let c = f.campaign.as_ref().unwrap();
        let carried: u16 = c.band[rb].ammo.unwrap().iter().sum();
        assert_eq!((c.production[0].stock, carried), (12 - taken, taken));
    }

    fn scene_with_team_character(gd: &crate::gamedata::GameData, rhs: &str) -> (Scene, usize) {
        let dir = gd.find(&["DATA", "Levels"]).unwrap();
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rhm"))
            })
            .collect();
        files.sort();
        let team = vec![rhs.to_string()];
        for path in files {
            let stem = path.file_stem().unwrap().to_string_lossy();
            let scene = Scene::load_with_team(gd, &stem, Some(&team)).unwrap();
            if let Some(h) = scene
                .actions
                .heroes
                .keys()
                .copied()
                .find(|&h| scene.sprites[h].label.starts_with(rhs))
            {
                return (scene, h);
            }
        }
        panic!("{rhs} was not assigned to a hero start in any mission");
    }

    fn mission(id: &str, file: &str, requires: &[&str]) -> CampaignMission {
        CampaignMission {
            id: id.into(),
            location: id.into(),
            file: file.into(),
            name: id.into(),
            kind: MissionType::Story,
            location_id: 0,
            lifetime: 1,
            obligatory: true,
            effort: 600,
            window: (0, 1),
            requires: requires.iter().map(|s| s.to_string()).collect(),
            excludes: vec![id.into()],
            chance: 100,
            priority: 1,
            pcs: vec![],
            required_skills: vec![],
            deployment_count: 5,
            music: Default::default(),
            via_hq: false,
            level_change: [0xff; 3],
            recruits: (0, 0),
            band_window: (0, 10000),
            level_gate: None,
            strategy: Default::default(),
        }
    }

    fn flow() -> GameFlow {
        let c = Campaign::new(
            vec![
                mission("HA", "H01_Lin_VL", &[]),
                mission("SA", "S01_Not_VL", &["HA"]),
            ],
            1,
        );
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.save_sidecars = false;
        f
    }

    #[test]
    fn cinematics_wrap_the_flow_and_defeat_restores_the_campaign() {
        let mut f = flow();
        f.cinematics = true;
        // Start-up intro, then the menu; New game does not repeat it.
        assert_eq!(f.startup(), Command::PlayCinematic("Intro".into()));
        assert_eq!(f.state, State::Cinematic);
        assert_eq!(f.cinematic_done(), Command::None);
        assert_eq!(f.state, State::Menu);
        assert_eq!(f.on_ui(&UiAction::NewCampaign), Command::NewCampaign("H01_Lin_VL".into()));
        // Without the start-up intro, New game plays it first and then loads H01.
        let mut g = flow();
        g.cinematics = true;
        assert_eq!(g.on_ui(&UiAction::NewCampaign), Command::PlayCinematic("Intro".into()));
        assert_eq!(g.cinematic_done(), Command::NewCampaign("H01_Lin_VL".into()));
        assert_eq!(g.state, State::Briefing);
        // A lost attempt leaves no trace but the failure count.
        f.briefing_closed();
        let before = crate::save::CampaignProgress::from_campaign(f.campaign.as_ref().unwrap());
        f.campaign.as_mut().unwrap().recruit(1, 0, 0);
        f.mission_over(Outcome::Defeat);
        let c = f.campaign.as_ref().unwrap();
        assert_eq!(c.band.len(), 1);
        assert_eq!(c.failed.get("HA"), Some(&1));
        let mut after = crate::save::CampaignProgress::from_campaign(c);
        after.failed.clear();
        assert_eq!(after, before);
        // Quit mid-mission and Continue: the same mission again.
        assert_eq!(f.choose(OutcomeChoice::Retry), Command::Load("H01_Lin_VL".into()));
        f.briefing_closed();
        assert_eq!(f.on_ui(&UiAction::OpenPauseMenu), Command::OpenMenu(MenuScreen::Pause));
        assert_eq!(f.on_ui(&UiAction::QuitToMainMenu), Command::Unload);
        assert_eq!(f.on_ui(&UiAction::PlayCampaign), Command::Load("H01_Lin_VL".into()));
        // A mid-mission save of another mission does not count for the campaign.
        f.save_loaded("S01_Not_VL".into(), true);
        assert!(!f.in_campaign);
        f.save_loaded("H01_Lin_VL".into(), true);
        assert!(f.in_campaign && f.state == State::Playing);
        f.mission_over(Outcome::Victory);
        // Won and quit to the menu: Continue moves on instead of replaying it.
        assert_eq!(f.choose(OutcomeChoice::Menu), Command::Unload);
        assert_eq!(f.on_ui(&UiAction::PlayCampaign), Command::Load("S01_Not_VL".into()));
    }

    #[test]
    fn movies_and_profile_commands() {
        let mut f = flow();
        assert_eq!(f.state, State::Menu);
        assert_eq!(
            f.on_ui(&UiAction::PlayMovie("Intro".into())),
            Command::PlayCinematic("Intro".into())
        );
        assert_eq!(f.state, State::Cinematic);
        assert_eq!(f.cinematic_done(), Command::OpenMenu(MenuScreen::Movies));
        assert_eq!(f.state, State::Menu);

        assert_eq!(f.on_ui(&UiAction::SelectProfile(2)), Command::SelectProfile(2));
        assert_eq!(
            f.on_ui(&UiAction::CreateProfile {
                name: "Marian".into(),
                difficulty: crate::ui::Difficulty::Easy,
            }),
            Command::CreateProfile {
                name: "Marian".into(),
                difficulty: crate::ui::Difficulty::Easy,
            }
        );
        assert_eq!(
            f.on_ui(&UiAction::RenameProfile { id: 2, name: "Tuck".into() }),
            Command::RenameProfile { id: 2, name: "Tuck".into() }
        );
        assert_eq!(f.on_ui(&UiAction::DeleteProfile(2)), Command::DeleteProfile(2));
    }

    #[test]
    fn menu_briefing_play_pause_resume() {
        let mut f = flow();
        assert_eq!(f.state, State::Menu);
        assert_eq!(
            f.on_ui(&UiAction::PlayCampaign),
            Command::Load("H01_Lin_VL".into())
        );
        assert_eq!(f.state, State::Briefing);
        assert!(f.in_campaign);
        // Esc in the briefing does not pause; Enter starts.
        assert_eq!(f.on_ui(&UiAction::OpenPauseMenu), Command::None);
        f.briefing_closed();
        assert_eq!(f.state, State::Playing);
        assert_eq!(
            f.on_ui(&UiAction::OpenPauseMenu),
            Command::OpenMenu(MenuScreen::Pause)
        );
        assert_eq!(f.state, State::Paused);
        assert!(matches!(
            f.on_ui(&UiAction::UpdateSettings(MenuSettings::default())),
            Command::ApplySettings(_)
        ));
        assert_eq!(f.state, State::Paused);
        assert_eq!(f.on_ui(&UiAction::ResumeGame), Command::None);
        assert_eq!(f.state, State::Playing);
        // Restart from the pause menu reloads the same mission.
        f.on_ui(&UiAction::OpenPauseMenu);
        assert_eq!(
            f.on_ui(&UiAction::RestartMission),
            Command::Load("H01_Lin_VL".into())
        );
        assert_eq!(f.state, State::Briefing);
        assert_eq!(f.on_ui(&UiAction::QuitToMainMenu), Command::Unload);
        assert_eq!((f.state, f.mission.as_deref()), (State::Menu, None));
        assert_eq!(f.on_ui(&UiAction::QuitGame), Command::Quit);
        assert_eq!(f.state, State::Quit);
    }

    #[test]
    fn victory_advances_the_campaign_defeat_retries() {
        let mut f = flow();
        f.on_ui(&UiAction::PlayCampaign);
        f.briefing_closed();
        f.mission_over(Outcome::Defeat);
        assert_eq!(f.state, State::Outcome(Outcome::Defeat));
        assert_eq!(
            f.outcome_choices(),
            vec![OutcomeChoice::Retry, OutcomeChoice::Menu]
        );
        assert_eq!(
            f.choose(OutcomeChoice::Retry),
            Command::Load("H01_Lin_VL".into())
        );
        f.briefing_closed();
        f.mission_over(Outcome::Victory);
        // A second outcome report is ignored.
        f.mission_over(Outcome::Defeat);
        assert_eq!(f.state, State::Outcome(Outcome::Victory));
        assert!(f.campaign.as_ref().unwrap().done.contains("HA"));
        assert_eq!(f.outcome_choices()[0], OutcomeChoice::Next);
        assert_eq!(
            f.choose(OutcomeChoice::Next),
            Command::Load("S01_Not_VL".into())
        );
        f.briefing_closed();
        f.mission_over(Outcome::Victory);
        // Campaign finished: no next mission.
        assert!(!f.has_next());
        assert_eq!(f.choose(OutcomeChoice::Next), Command::None);
        assert_eq!(f.choose(OutcomeChoice::Menu), Command::Unload);
        assert_eq!(f.state, State::Menu);
    }

    #[test]
    fn mission_select_outside_the_campaign_does_not_advance_it() {
        let mut f = flow();
        assert_eq!(
            f.on_ui(&UiAction::StartMission("S01_Not_VL".into())),
            Command::Load("S01_Not_VL".into())
        );
        assert!(!f.in_campaign);
        f.briefing_closed();
        f.mission_over(Outcome::Victory);
        assert!(f.campaign.as_ref().unwrap().done.is_empty());
        assert!(!f.has_next());
        // Picking the campaign's next mission in mission select counts as campaign play.
        let mut f = flow();
        f.on_ui(&UiAction::StartMission("h01_lin_vl".into()));
        assert!(f.in_campaign);
        assert_eq!(f.load_failed(), Command::OpenMenu(MenuScreen::Main));
        assert_eq!(f.state, State::Menu);
    }

    #[test]
    fn failed_mission_write_preserves_previous_campaign() {
        use crate::save::campaign::{load_mission_campaign, mission_campaign_path};
        let dir = std::env::temp_dir().join(format!("rh-save-pair-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("slot.rhsav");
        let sidecar = mission_campaign_path(&path);
        std::fs::write(&sidecar, "previous").unwrap();
        let mut f = GameFlow::new(Some(Campaign::new(vec![], 1)));
        f.mission = Some("test".into());
        for campaign in [false, true] {
            f.in_campaign = campaign;
            assert!(f.save_with_campaign(&path, || anyhow::bail!("disk full")).is_err());
            assert_eq!(std::fs::read_to_string(&sidecar).unwrap(), "previous");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        }
        f.save_with_campaign(&path, || Ok(())).unwrap();
        assert_eq!(load_mission_campaign(&path).unwrap().unwrap().mission, "test");
        f.in_campaign = false;
        f.save_with_campaign(&path, || Ok(())).unwrap();
        assert!(!sidecar.exists());
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn new_campaign_resets_and_save_load_commands_work() {
        let mut f = flow();
        f.on_ui(&UiAction::PlayCampaign);
        f.briefing_closed();
        f.mission_over(Outcome::Victory);
        assert!(f.campaign.as_ref().unwrap().has_progress());
        assert_eq!(f.on_ui(&UiAction::QuitToMainMenu), Command::Unload);
        assert_eq!(
            f.on_ui(&UiAction::NewCampaign),
            Command::NewCampaign("H01_Lin_VL".into())
        );
        assert!(!f.campaign.as_ref().unwrap().has_progress());
        assert_eq!(f.state, State::Briefing);
        f.briefing_closed();
        assert_eq!(
            f.on_ui(&UiAction::SaveSlot(crate::save::SaveSlot::Quicksave)),
            Command::SaveToSlot(crate::save::SaveSlot::Quicksave)
        );
        assert_eq!(
            f.on_ui(&UiAction::LoadSlot(crate::save::SaveSlot::Manual(1))),
            Command::LoadSave(crate::save::SaveSlot::Manual(1))
        );
    }

    #[test]
    fn combat_lock_does_not_release_script_lock() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut ai = scene.ai.clone();
        let Some(g) = ai.npcs.first().map(|n| n.sprite) else {
            return;
        };
        use crate::ai::LockOwner;
        ai.set_locked(g, true);
        ai.set_lock(g, LockOwner::Combat, true);
        ai.set_lock(g, LockOwner::Combat, false);
        assert!(
            ai.is_locked(g),
            "a hit recovering must not free the script's lock"
        );
        ai.set_lock(g, LockOwner::Combat, true);
        ai.set_locked(g, false);
        assert!(
            ai.is_locked(g),
            "the script unlocking must not free a knocked-out NPC"
        );
        ai.set_lock(g, LockOwner::Combat, false);
        assert!(!ai.is_locked(g));
        // Taking the same lock twice is still one hold.
        ai.set_locked(g, true);
        ai.set_locked(g, true);
        ai.set_locked(g, false);
        assert!(!ai.is_locked(g));
    }

    #[test]
    fn red_texts_and_context_cursor() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let sys = TextSystem::load(&gd).unwrap();
        let (title, _, body) = briefing_text(&sys, "H01_Lin_VL").unwrap();
        assert!(!title.is_empty() && !body.is_empty());
        assert!(outcome_text(&sys, "H01_Lin_VL", Outcome::Victory).is_some());
        assert!(outcome_text(&sys, "H01_Lin_VL", Outcome::Defeat).is_some());
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        let heroes = scene.heroes();
        let h = heroes[0];
        let feet = scene.sprites[h].pos;
        assert!(matches!(
            context_cursor(
                &scene,
                &hud,
                &heroes,
                None,
                (feet.0 as f32, feet.1 as f32 - 20.0),
                0
            ),
            CursorKind::SelectHero(_)
        ));
        // Nothing selected over empty ground: plain cursor; far outside the walk areas: blocked.
        assert_eq!(
            context_cursor(&scene, &hud, &[], None, (1.0, 1.0), 0),
            CursorKind::Default
        );
        assert_eq!(
            context_cursor(&scene, &hud, &[h], None, (1.0, 1.0), 0),
            CursorKind::Blocked
        );
        assert_eq!(
            context_cursor(
                &scene,
                &hud,
                &[h],
                None,
                (feet.0 as f32 + 3.0, feet.1 as f32 + 60.0),
                0
            )
            .clone(),
            {
                let p = (feet.0 as f32 + 3.0, feet.1 as f32 + 60.0);
                if scene.hero_at(p, 0).is_some() || scene.npc_at(p, 0).is_some() {
                    context_cursor(&scene, &hud, &[h], None, p, 0)
                } else if scene.nav.as_ref().unwrap().locate(p, None).is_some() {
                    CursorKind::Default
                } else {
                    CursorKind::Blocked
                }
            }
        );
        // Every standing hostile NPC under the cursor is an attack target for Robin.
        if let Some((&v, _)) = scene
            .actions
            .npcs
            .iter()
            .find(|&(&v, n)| !n.down() && scene.is_hostile_npc(v))
        {
            let f = scene.feet_of(v);
            if pick_npc(&scene, (f.0, f.1 - 20.0), 0) == Some(v) {
                let c = context_cursor(&scene, &hud, &[h], None, (f.0, f.1 - 20.0), 0);
                assert!(
                    matches!(c, CursorKind::Attack | CursorKind::AttackRed),
                    "{c:?}"
                );
            }
        }
    }

    #[test]
    fn hud_and_party_defeat_use_live_hero_health() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let h = scene.heroes()[0];
        let max = scene.actions.heroes[&h].max_health;
        scene.actions.heroes.get_mut(&h).unwrap().health = 37;
        assert_eq!(hero_health(&scene, None, h), (37.0, f32::from(max)));

        let rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        assert!(!party_down(&scene, Some(&rt)));
        for hero in scene.actions.heroes.values_mut() {
            hero.health = 0;
        }
        assert_eq!(hero_health(&scene, Some(&rt), h), (0.0, f32::from(max)));
        assert!(party_down(&scene, Some(&rt)));
    }

    /// `FUN_004c6ef0` (`0x4c72bd`): the mission fails once no hero is alive and free, so every living
    /// hero downed and held by a guard (a lucky hero's captor) loses it; one free hero keeps it going.
    #[test]
    fn mission_fails_when_every_living_hero_is_held() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        let heroes: Vec<usize> = scene
            .heroes()
            .into_iter()
            .filter(|&h| scene.sprites[h].kind == SpriteKind::Hero && hero_entity(&rt, h).is_some_and(|e| e.active && !e.removed))
            .collect();
        assert!(!heroes.is_empty());
        let guards: Vec<usize> = (0..scene.ai.npcs.len()).filter(|&i| !scene.is_down(scene.ai.npcs[i].sprite)).take(heroes.len()).collect();
        assert_eq!(guards.len(), heroes.len());
        scene.world.bonuses.clovers = heroes.len() as i32;
        for (&h, &g) in heroes.iter().zip(&guards) {
            scene.on_hero_hit(h, None, crate::actions::Hit { health: 1000, ko: 0 });
            assert!(scene.hero_lucky(h), "named hero {h} saved by a clover");
            assert!(!party_down(&scene, Some(&rt)), "hero {h} is down but nobody holds him yet");
            scene.ai.npcs[g].sub = crate::ai::sub::MENACING_PC_IN_COMA;
            scene.ai.npcs[g].target = Some(h);
            assert!(hero_held(&scene, h));
            assert_eq!(scene.lucky_captor(h), Some(scene.ai.npcs[g].sprite));
        }
        assert!(party_down(&scene, Some(&rt)), "every living hero is held");
        // One captor leaves: that hero is down but free, the mission goes on.
        scene.ai.npcs[guards[0]].target = None;
        assert!(!party_down(&scene, Some(&rt)));
        // A lucky hero lying alone (no captor) is not held either.
        assert!(!hero_held(&scene, heroes[0]));
    }

    /// Robin walks into bow range and shoots every enemy within a screen or two of his H01 start,
    /// including ones on wall walks whose straight stand-off point is off the walk areas.
    #[test]
    fn bow_reaches_and_shoots_nearby_enemies() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let base = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let robin = *base
            .actions
            .heroes
            .keys()
            .find(|&&h| base.sprites[h].label.starts_with("RobinHood"))
            .unwrap();
        let mut targets: Vec<usize> = base
            .actions
            .npcs
            .keys()
            .copied()
            .filter(|&v| {
                let d = crate::actions::ground_dist(base.feet_of(robin), base.feet_of(v));
                d < 1100.0 && !base.sprites[v].hidden && base.can_order(robin, Order::Shoot, v).is_ok()
            })
            .collect();
        targets.sort_unstable();
        assert!(targets.len() >= 5, "{targets:?}");
        for v in targets {
            let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
            s.ai.enabled = false;
            s.order_action(robin, Order::Shoot, v).unwrap();
            let shot = (1..=750).any(|t| {
                s.step(t);
                s.actions.heroes[&robin].arrows() < 12
            });
            assert!(shot, "Robin never shot {v} {}", s.sprites[v].label);
        }
    }

    #[test]
    fn armed_bow_belongs_to_the_selected_archer() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let s = Scene::load(&gd, "H02_Not_EC").unwrap();
        let by = |stem: &str| *s.actions.heroes.keys().find(|&&h| s.sprites[h].label.starts_with(stem)).unwrap();
        let (robin, john) = (by("RobinHood"), by("LittleJohn"));
        assert_eq!(s.armed_hero(&[john, robin], Order::Shoot), Some(robin));
        assert_eq!(s.armed_hero(&[john], Order::Shoot), Some(john));
        assert_eq!(s.armed_hero(&[], Order::Shoot), None);
        assert_eq!(s.slot_order(john, 0), Some(Order::Whistle));
        assert_eq!(s.slot_order(robin, 0), Some(Order::Shoot));
    }

    /// A corpse lying on / next to a live enemy never steals the cursor: picking prefers living,
    /// hostile, standing characters (playtest: the attack cursor was displaced by a body).
    #[test]
    fn picking_prefers_the_live_enemy_over_a_corpse_in_front() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut live: Vec<usize> = scene
            .actions
            .npcs
            .iter()
            .filter(|&(&v, n)| !n.down() && scene.is_hostile_npc(v) && !scene.sprites[v].hidden)
            .map(|(&v, _)| v)
            .collect();
        live.sort_unstable();
        let Some((&v, rest)) = live.split_first() else { return };
        let Some(&b) = rest.first() else { return };
        // Kill `b` and move it just in front of `v` (larger y sorts in front).
        scene.actions.npcs.get_mut(&b).unwrap().state = crate::actions::NpcState::Dead;
        let (fv, fb) = (scene.feet_of(v), scene.feet_of(b));
        let d = ((fv.0 - fb.0 + 6.0) as i32, (fv.1 - fb.1 + 4.0) as i32);
        let sb = &mut scene.sprites[b];
        sb.origin = (sb.origin.0 + d.0, sb.origin.1 + d.1);
        sb.pos = (sb.pos.0 + d.0, sb.pos.1 + d.1);
        sb.sort_y += d.1;
        if let Some(m) = sb.motion.as_deref_mut() {
            m.pos = (m.pos.0 + d.0 as f32, m.pos.1 + d.1 as f32);
        }
        for dy in [8.0, 20.0, 40.0] {
            let p = (fv.0, fv.1 - dy);
            if on_body(&scene, v, p, 0) {
                assert_eq!(pick_character(&scene, p, 0), Some(v), "dy {dy}: the live enemy must win");
            }
        }
    }

    /// Pick slack [eng]: none at zoom >= 1, ramping to the full minimum on-screen radii (24 px
    /// characters, 20 px items) at 0.75 and below.
    #[test]
    fn pick_slack_follows_the_zoom() {
        use crate::scene::{PICK_CHARACTER_PX, PICK_ITEM_PX, PickSlack};
        for z in [1.0, 1.5, 2.0] {
            assert!(PickSlack::for_zoom(z).is_exact(), "zoom {z}: hitboxes match the sprites");
        }
        for z in [0.4, 0.6, 0.75] {
            let sl = PickSlack::for_zoom(z);
            assert!((sl.character * z - PICK_CHARACTER_PX).abs() < 1e-3, "zoom {z}");
            assert!((sl.item * z - PICK_ITEM_PX).abs() < 1e-3, "zoom {z}");
        }
        let mid = PickSlack::for_zoom(0.875);
        assert!(mid.character * 0.875 > 1.0 && mid.character * 0.875 < PICK_CHARACTER_PX);
        assert_eq!(segment_distance((3.0, 4.0), (0.0, 0.0), (0.0, 0.0)), 5.0);
        assert_eq!(segment_distance((3.0, -5.0), (0.0, 0.0), (0.0, -10.0)), 3.0);
    }

    /// Zoomed out, a click beside a character (off its pixels) picks it, the nearest of two
    /// wins, exact hits are unchanged, and at zoom 1 the same click picks nothing [eng].
    #[test]
    fn zoomed_out_picks_have_a_minimum_size_and_nearest_wins() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let zoom = 0.6;
        // A point `dx` screen pixels right of character `v`'s body line, clear of any exact hit.
        let mut npcs: Vec<usize> = scene.actions.npcs.keys().copied().filter(|&i| !scene.sprites[i].hidden).collect();
        npcs.sort_unstable();
        let found = npcs.iter().find_map(|&v| {
            let f = scene.feet_of(v);
            [16.0f32, 18.0, 20.0, 14.0].into_iter().find_map(|dx| {
                let p = (f.0 + dx / zoom, f.1 - 25.0);
                let clear = character_hit(&scene, p, 0).is_none()
                    && scene.scroll_hit(p, 0).is_none()
                    && scene.bonus_hit(p, 0).is_none()
                    && scene.target_hit(p, 0).is_none()
                    && scene.door_hit(p).is_none();
                // No other character is as close (the nearest must be `v`).
                let alone = pickable_characters(&scene).filter(|&o| o != v).all(|o| {
                    let fo = scene.feet_of(o);
                    (fo.0 - p.0).hypot(fo.1 - p.1) > 120.0
                });
                (clear && alone).then_some((v, p))
            })
        });
        let Some((v, p)) = found else { panic!("no isolated NPC in H01") };
        scene.set_pick_zoom(1.0);
        assert_eq!(pick_character(&scene, p, 0), None, "zoom 1: no slack");
        scene.set_pick_zoom(zoom);
        assert_eq!(pick_character(&scene, p, 0), Some(v), "zoom {zoom}: picked off its pixels");
        assert_eq!(near_pick(&scene, p, 0), Some(NearPick::Character(v)));
        // Far beyond the minimum size: nothing.
        let far = (p.0 + 60.0 / zoom, p.1);
        assert_ne!(pick_character(&scene, far, 0), Some(v));
        // A second character placed a little further away loses to the nearer one, and wins
        // once it is nearer.
        let Some(&w) = npcs.iter().find(|&&o| o != v) else { return };
        let place = |scene: &mut Scene, at: (f32, f32)| {
            let fw = scene.feet_of(w);
            let d = ((at.0 - fw.0) as i32, (at.1 - fw.1) as i32);
            let sw = &mut scene.sprites[w];
            sw.origin = (sw.origin.0 + d.0, sw.origin.1 + d.1);
            sw.pos = (sw.pos.0 + d.0, sw.pos.1 + d.1);
            sw.sort_y += d.1;
            if let Some(m) = sw.motion.as_deref_mut() {
                m.pos = (m.pos.0 + d.0 as f32, m.pos.1 + d.1 as f32);
            }
        };
        let fv = scene.feet_of(v);
        let gap = p.0 - fv.0;
        place(&mut scene, (p.0 + gap + 6.0 / zoom, fv.1));
        if character_hit(&scene, p, 0).is_none() {
            assert_eq!(pick_character(&scene, p, 0), Some(v), "the nearer body line wins");
            place(&mut scene, (p.0 + gap - 4.0 / zoom, fv.1));
            if character_hit(&scene, p, 0).is_none() {
                assert_eq!(pick_character(&scene, p, 0), Some(w), "now the other one is nearer");
            }
        }
        // Exact hits are untouched by the slack.
        let bank_hit = (0..80).map(|dy| (fv.0, fv.1 - dy as f32)).find(|&q| character_hit(&scene, q, 0) == Some(v));
        if let Some(q) = bank_hit {
            assert_eq!(pick_character(&scene, q, 0), Some(v));
        }
    }

    /// The cursor pick is pixel-exact (`FUN_005b9e30`): inside the drawn frame, a transparent or
    /// shadow pixel misses and any other pixel hits; shadow pixels hit only a blipped element.
    #[test]
    fn cursor_pick_is_pixel_exact() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let bank = scene.bank.clone().expect("sprite bank");
        let mut npcs: Vec<usize> = scene.actions.npcs.keys().copied().collect();
        npcs.sort_unstable();
        let v = npcs.into_iter().find(|&v| !scene.sprites[v].hidden).unwrap();
        scene.set_blipped(v, false);
        let pl = scene.sprite_placement_at(v, 0).unwrap();
        let (w, h, px) = bank.decode_565(pl.bank_frame).unwrap();
        let at = |k: usize| ((pl.x + (k % w as usize) as i32) as f32 + 0.5, (pl.y + (k / w as usize) as i32) as f32 + 0.5);
        let (mut hit, mut miss, mut shadow) = (0, 0, None);
        for (k, &c) in px.iter().enumerate() {
            let on = on_body(&scene, v, at(k), 0);
            match c {
                crate::formats::KEY_TRANSPARENT => {
                    assert!(!on, "transparent pixel {k} picked");
                    miss += 1;
                }
                crate::formats::KEY_SHADOW => {
                    assert!(!on, "shadow pixel {k} picked");
                    shadow = Some(k);
                }
                _ => {
                    assert!(on, "opaque pixel {k} missed");
                    hit += 1;
                }
            }
        }
        assert!(hit > 0 && miss > 0, "{w}x{h}: {hit} hits, {miss} misses");
        // Just outside the frame: no tolerance margin.
        assert!(!on_body(&scene, v, (pl.x as f32 - 0.5, pl.y as f32 + h as f32 / 2.0), 0));
        if let Some(k) = shadow {
            // Same frame, blipped flag set: the shadow pixel now picks (frames swapped back so
            // only the flag differs).
            let blip_rhs = scene.blip_rhs.take();
            scene.set_blipped(v, true);
            assert_eq!(scene.sprite_placement_at(v, 0), Some(pl));
            assert!(on_body(&scene, v, at(k), 0), "a blipped element picks on its shadow");
            scene.blip_rhs = blip_rhs;
        }
    }

    /// Without a pixel bank the pick falls back to the frame rectangle and the feet-anchored body
    /// box, and the frame sizes still come from the `.dic` index (shared bank reused across loads).
    #[test]
    fn cursor_pick_falls_back_without_sprite_bank() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let again = Scene::load(&gd, "H01_Lin_VL").unwrap();
        assert!(std::rc::Rc::ptr_eq(scene.bank.as_ref().unwrap(), again.bank.as_ref().unwrap()), "bank not shared");
        let mut npcs: Vec<usize> = scene.actions.npcs.keys().copied().collect();
        npcs.sort_unstable();
        let v = npcs.into_iter().find(|&v| !scene.sprites[v].hidden).unwrap();
        let f = scene.feet_of(v);
        let p = (f.0, f.1 - 20.0);
        scene.bank = None;
        assert!(on_body(&scene, v, p, 0), "frame-rect + body-box fallback");
        assert_eq!(pick_character(&scene, p, 0), Some(v));
        // No frame sizes either (no `.dic`): the body box alone still picks.
        scene.frame_sizes.clear();
        assert!(on_body(&scene, v, p, 0), "body-box fallback with no frame sizes");
        assert!(!on_body(&scene, v, (f.0 + 200.0, f.1), 0));
        // The `.dic`-only fallback agrees with the bank's frame sizes.
        let dic = gd.read(&["DATA", "robinhood.dic"]).unwrap();
        let dims = crate::formats::bank::SpriteBank::frame_dimensions(&dic).unwrap();
        assert_eq!(dims, again.frame_sizes);
    }

    /// R44 playtest ("no hover icon to know where to click to open the castle door"): every castle
    /// gate / drawbridge / portcullis mechanism (`0x0002`) shows Game.exe's sword `CUR 0xc5`
    /// (`FUN_004baff0`) over its drawn pixels, and from afar (zoom 0.3) also just beside them
    /// (pick slack).
    #[test]
    fn gate_mechanisms_show_the_mechanism_cursor() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let sys = TextSystem::load(&gd).unwrap();
        let missions = [
            "H01_Lin_VL", "H02_Not_EC", "H04_Lei_VL", "H05_Lin_EC", "H07_Not_MK", "H09_Not_VL", "H10_Yor_VL",
            "H12_Not_MP", "S02_Lei_MP", "S04_Der_EC", "S05_Yrk_EC", "Str01_Lin_EC", "Str02_Der_MP", "Str03_Yor_MK",
        ];
        let (mut checked, mut far_checked) = (0, 0);
        for m in missions {
            let mut scene = Scene::load(&gd, m).unwrap();
            let hud = Hud::new(&gd, &sys, &scene).unwrap();
            let h = scene.start_hero().unwrap();
            let levers: Vec<(usize, usize)> = scene
                .world
                .targets
                .targets
                .iter()
                .filter(|t| t.active && t.flags & crate::world::TARGET_FLAG_LEVER != 0)
                .filter_map(|t| Some((t.index, t.sprite?)))
                .collect();
            assert!(!levers.is_empty(), "{m}: no mechanism");
            for (ti, si) in levers {
                let (x, y, w, hh) = crate::scene::sprite_rect_at(&scene.sprites[si], &scene.frame_sizes, 0).unwrap();
                // Exact pick: the drawn pixel nearest the frame centre.
                scene.set_pick_zoom(1.0);
                let c = (x + w / 2.0, y + hh / 2.0);
                let mut best: Option<(f32, (f32, f32))> = None;
                for yy in (y as i32)..((y + hh) as i32) {
                    for xx in (x as i32)..((x + w) as i32) {
                        let p = (xx as f32 + 0.5, yy as f32 + 0.5);
                        if scene.target_hit(p, 0) == Some(ti) && pick_npc(&scene, p, 0).is_none() && pick_hero(&scene, p, 0).is_none() {
                            let d = (p.0 - c.0).hypot(p.1 - c.1);
                            if best.is_none_or(|b| d < b.0) {
                                best = Some((d, p));
                            }
                        }
                    }
                }
                let (_, p) = best.unwrap_or_else(|| panic!("{m}: mechanism {ti} has no visible pixel"));
                assert_eq!(context_cursor(&scene, &hud, &[h], None, p, 0), CursorKind::TargetMechanism, "{m} t{ti} at {p:?}");
                assert_eq!(CursorKind::TargetMechanism.cur_id(), 0xc5);
                // Far zoom: a point a few screen pixels right of the frame still finds it.
                scene.set_pick_zoom(0.3);
                let beside = (x + w + 6.0, c.1);
                // (Skipped where something else is under the point: an exact pick, e.g. the gate's
                // own door poly, always beats proximity.)
                let exact_other = scene.target_hit(beside, 0).is_some()
                    || scene.door_hit(beside).is_some()
                    || pick_npc(&scene, beside, 0).is_some()
                    || pick_hero(&scene, beside, 0).is_some();
                // (And where another pick is nearer, e.g. H04's third drawbridge sits beside a hot
                // door: nearest wins.)
                let near = near_pick(&scene, beside, 0);
                if !exact_other && !matches!(near, Some(NearPick::Character(_) | NearPick::Door(_) | NearPick::Scroll(_) | NearPick::Bonus(_))) {
                    far_checked += 1;
                    assert_eq!(near, Some(NearPick::Target(ti)), "{m} t{ti}: far-zoom pick aid at {beside:?}");
                    assert_eq!(context_cursor(&scene, &hud, &[h], None, beside, 0), CursorKind::TargetMechanism, "{m} t{ti} far");
                }
                checked += 1;
            }
        }
        assert!(checked >= 16, "{checked}");
        assert!(far_checked >= 10, "{far_checked}");
    }

    /// Far-zoom pick aid for mechanisms (round 44): measured to the drawn frame, so a tall lever is
    /// found beside its lower corner, and a used mechanism frozen on its blank 1×1 anim-160 frame
    /// (H04 StartUp lowers two drawbridges) is not offered at all.
    #[test]
    fn mechanism_pick_aid_uses_the_frame_and_skips_blank_frames() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut scene = Scene::load(&gd, "H04_Lei_VL").unwrap();
        scene.set_pick_zoom(0.3);
        let lever = |scene: &Scene, ti: usize| scene.world.targets.targets[ti].sprite.unwrap();
        // t1: the tall (82×153) mechanism, far more than the slack from its centre at the corner.
        let si = lever(&scene, 1);
        let (x, y, w, h) = crate::scene::sprite_rect_at(&scene.sprites[si], &scene.frame_sizes, 0).unwrap();
        let corner = (x + w + 4.0, y + h - 2.0);
        assert!(crate::scene::sprite_centre_distance(&scene.sprites[si], &scene.frame_sizes, corner, 0).unwrap() > scene.pick_slack.item);
        assert_eq!(near_pick(&scene, corner, 0), Some(NearPick::Target(1)));
        // t0 frozen on anim 160 (as `RecordPlayAnimFreeze(.., 160)` leaves it): nothing to pick.
        let si = lever(&scene, 0);
        let (x, y, w, h) = crate::scene::sprite_rect_at(&scene.sprites[si], &scene.frame_sizes, 0).unwrap();
        let c = (x + w / 2.0, y + h / 2.0);
        assert_eq!(scene.target_at_tick(c, 0), Some(0));
        let g = scene.sprites[si].object().groups.iter().position(|g| g.anim_id == 160).unwrap();
        scene.sprites[si].group = g;
        scene.sprites[si].anim_hold = true;
        let (bx, by, bw, bh) = crate::scene::sprite_rect_at(&scene.sprites[si], &scene.frame_sizes, 0).unwrap();
        assert!(bw <= 2.0 && bh <= 2.0, "{bw}x{bh}");
        let beside = (bx + 3.0, by + 3.0);
        assert_ne!(scene.target_at_tick(beside, 0), Some(0));
        assert_ne!(scene.target_at_tick(c, 0), Some(0));
    }

    #[test]
    fn context_cursor_accepts_sword_only_heroes() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let (scene, h) = scene_with_team_character(&gd, "Friar Tuck");
        let target = scene
            .actions
            .npcs
            .iter()
            .find_map(|(&v, npc)| {
                let feet = scene.feet_of(v);
                let p = (feet.0, feet.1 - 20.0);
                (!npc.down()
                    && scene.is_hostile_npc(v)
                    && scene.can_order(h, Order::Punch, v).is_err()
                    && scene.can_order(h, Order::Sword, v).is_ok()
                    && pick_npc(&scene, p, 0) == Some(v))
                .then_some(p)
            })
            .expect("no visible standing sword target for Friar Tuck");
        let sys = TextSystem::load(&gd).unwrap();
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        assert_eq!(
            context_cursor(&scene, &hud, &[h], None, target, 0),
            CursorKind::Attack
        );
    }

    #[test]
    fn armed_item_context_cursor() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut scene = Scene::load(&gd, "H02_Not_EC").unwrap();
        let sys = TextSystem::load(&gd).unwrap();
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        let by = |stem: &str| {
            *scene
                .actions
                .heroes
                .keys()
                .find(|&&h| scene.sprites[h].label.starts_with(stem))
                .unwrap()
        };
        let (robin, will, john, tuck, stuteley) = (
            by("RobinHood"),
            by("WillScarlet"),
            by("LittleJohn"),
            by("Friar Tuck"),
            by("Stuteley"),
        );
        let open = (1.0, 1.0);

        // Ground-targeting orders (purse, net, wasps): the item's green cursor within range, its red
        // one out of range (`FUN_004dd410`).
        let near = |s: &Scene, h: usize, o: Order| {
            let f = s.feet_of(h);
            (0..16u8)
                .map(|d| crate::actions::items::dir_offset(d, 80.0))
                .map(|q| (f.0 + q.0, f.1 + q.1))
                .find(|&p| s.can_throw_at(h, o, p).is_ok())
                .expect("a spot to throw at")
        };
        for (h, o) in [(robin, Order::ThrowPurse), (stuteley, Order::ThrowNet), (tuck, Order::ThrowWasps)] {
            let p = near(&scene, h, o);
            assert_eq!(context_cursor(&scene, &hud, &[h], Some(o), p, 0), CursorKind::Item(o, true));
            assert_eq!(context_cursor(&scene, &hud, &[h], Some(o), open, 0), CursorKind::Item(o, false));
        }
        // Mixed selection picks the hero who owns the armed slot.
        assert_eq!(
            context_cursor(&scene, &hud, &[john, stuteley], Some(Order::ThrowNet), near(&scene, stuteley, Order::ThrowNet), 0),
            CursorKind::Item(Order::ThrowNet, true)
        );
        // Wrong hero or empty selection → Cancel.
        assert_eq!(
            context_cursor(&scene, &hud, &[john], Some(Order::ThrowNet), open, 0),
            CursorKind::Cancel
        );
        assert_eq!(
            context_cursor(&scene, &hud, &[], Some(Order::ThrowPurse), open, 0),
            CursorKind::Cancel
        );

        // Nobody eats at full health (order 0x69, `FUN_0047ac90`).
        assert_eq!(
            context_cursor(&scene, &hud, &[tuck], Some(Order::EatMeat), open, 0),
            CursorKind::Item(Order::EatMeat, false)
        );
        scene.actions.heroes.get_mut(&tuck).unwrap().health = 50;
        // Self-targeting orders (meat, whistle, ale) → the item's green or red cursor.
        assert_eq!(
            context_cursor(&scene, &hud, &[tuck], Some(Order::EatMeat), open, 0),
            CursorKind::Item(Order::EatMeat, true)
        );
        assert_eq!(
            context_cursor(&scene, &hud, &[tuck], Some(Order::SetAle), open, 0),
            CursorKind::Item(Order::SetAle, true)
        );
        assert_eq!(
            context_cursor(&scene, &hud, &[john], Some(Order::Whistle), open, 0),
            CursorKind::Interact
        );
        assert_eq!(
            context_cursor(&scene, &hud, &[robin], Some(Order::Whistle), open, 0),
            CursorKind::Cancel
        );

        // Character-targeting non-bow orders (catapult, apple) are red over open ground.
        assert_eq!(
            context_cursor(&scene, &hud, &[will], Some(Order::Catapult), open, 0),
            CursorKind::Item(Order::Catapult, false)
        );
        assert_eq!(
            context_cursor(&scene, &hud, &[stuteley], Some(Order::ThrowApple), open, 0),
            CursorKind::Item(Order::ThrowApple, false)
        );

        // Out of ammo → red even for ground / self orders.
        scene.actions.heroes.get_mut(&tuck).unwrap().ammo = [0, 0, 0];
        assert_eq!(
            context_cursor(&scene, &hud, &[tuck], Some(Order::ThrowWasps), open, 0),
            CursorKind::Item(Order::ThrowWasps, false)
        );
        assert_eq!(
            context_cursor(&scene, &hud, &[tuck], Some(Order::SetAle), open, 0),
            CursorKind::Item(Order::SetAle, false)
        );
        assert_eq!(
            context_cursor(&scene, &hud, &[tuck], Some(Order::EatMeat), open, 0),
            CursorKind::Item(Order::EatMeat, false)
        );
    }

    #[test]
    fn victory_recruits_count_spared_enemy_soldiers_per_difficulty() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut c = Campaign::load(&gd, 1).unwrap();
        let ha_idx = c.missions.iter().position(|m| m.id == "HA").unwrap();
        c.missions[ha_idx].recruits = (2, 10);
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.save_sidecars = false;
        f.on_ui(&UiAction::PlayCampaign);
        f.briefing_closed();

        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        rt.start(&scene);

        let guards: Vec<usize> = scene
            .ai
            .npcs
            .iter()
            .filter(|n| n.role == crate::ai::Role::Guard)
            .map(|n| n.sprite)
            .collect();
        let total = guards.len() as u32;
        assert!(total >= 4, "expected enemy guards in H01, got {total}");

        // Knocking out (non-lethal) a guard still counts as spared; killing a player hero does not reduce enemy survivors.
        if let Some(g0) = scene.actions.npcs.get_mut(&guards[0]) {
            g0.state = crate::actions::NpcState::KnockedOut { until: 999 };
            assert!(g0.health > 0);
        }
        let h0 = scene.heroes()[0];
        if let Some(e) = rt.host.world.entities.iter_mut().find(|e| e.sprite == Some(h0)) {
            e.dead = true;
        }
        f.absorb_script(&mut rt, &scene);
        {
            let c = f.campaign.as_mut().unwrap();
            assert_eq!(c.survivors, (total, 0));
            for diff in [0u8, 1, 2] {
                c.difficulty = diff;
                assert_eq!(c.victory_recruits(ha_idx), 10, "sparing all guards gives max recruits on diff {diff}");
            }
        }

        // Killing half the guards reduces recruits, scaled by difficulty (Easy > Medium > Hard).
        let kill_n = (total / 2) as usize;
        for &g in &guards[..kill_n] {
            if let Some(a) = scene.actions.npcs.get_mut(&g) {
                a.state = crate::actions::NpcState::Dead;
                a.health = 0;
            }
        }
        f.absorb_script(&mut rt, &scene);
        {
            let c = f.campaign.as_mut().unwrap();
            assert_eq!(c.survivors, (total - kill_n as u32, kill_n as u32));
            c.difficulty = 0;
            let easy = c.victory_recruits(ha_idx);
            c.difficulty = 1;
            let med = c.victory_recruits(ha_idx);
            c.difficulty = 2;
            let hard = c.victory_recruits(ha_idx);
            assert!(easy > med && med > hard, "expected easy ({easy}) > med ({med}) > hard ({hard})");
        }

        // Killing every enemy guard gives minimum recruits on Medium/Hard.
        for &g in &guards {
            if let Some(a) = scene.actions.npcs.get_mut(&g) {
                a.state = crate::actions::NpcState::Dead;
                a.health = 0;
            }
        }
        f.absorb_script(&mut rt, &scene);
        {
            let c = f.campaign.as_mut().unwrap();
            assert_eq!(c.survivors, (0, total));
            c.difficulty = 0;
            assert_eq!(c.victory_recruits(ha_idx), 6); // 2 + 8 * 0.5
            c.difficulty = 1;
            assert_eq!(c.victory_recruits(ha_idx), 2);
            c.difficulty = 2;
            assert_eq!(c.victory_recruits(ha_idx), 2);
        }
    }

    #[test]
    fn walking_out_of_a_sherwood_zone_unassigns_the_member() {
        use crate::campaign::ProductionKind;
        use crate::script::world::{Location, LocationKind, handle, tag};
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let c = Campaign::load(&gd, 1).unwrap();
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        let Some(robin) = scene
            .heroes()
            .into_iter()
            .find(|&h| crate::campaign::pc_index(&scene.sprites[h].label) == Some(0))
        else {
            return;
        };
        let (x, y) = scene.feet_of(robin);
        let square = |cx: f32, cy: f32| -> Vec<(i16, i16)> {
            let (cx, cy) = (cx as i16, cy as i16);
            vec![(cx - 30, cy - 30), (cx + 30, cy - 30), (cx + 30, cy + 30), (cx - 30, cy + 30)]
        };
        let li = rt.host.world.locations.len();
        rt.host.world.locations.push(Location {
            pos: (x, y),
            area: -1,
            layer: 0,
            kind: LocationKind::Sector { poly: square(x, y), name: None },
        });
        rt.host.production.clear();
        rt.host
            .production
            .insert(ProductionKind::Combat.index() as i32, (handle(tag::LOCATION, li), 100, vec![]));
        rt.host.hq.in_hq = true;
        f.absorb_script(&mut rt, &scene);
        assert_eq!(f.campaign.as_ref().unwrap().member_production_zone(0), Some(ProductionKind::Combat));
        // Robin no longer stands in the zone (`0x580520` rebuilds the worker list) [bin].
        rt.host.world.locations[li].kind = LocationKind::Sector { poly: square(x + 500.0, y + 500.0), name: None };
        rt.host.hq.in_hq = true;
        f.absorb_script(&mut rt, &scene);
        assert_eq!(f.campaign.as_ref().unwrap().member_production_zone(0), None);
    }

    #[test]
    fn campaign_experience_reaches_the_mission_and_comes_back() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut c = Campaign::load(&gd, 1).unwrap();
        // A new Robin starts at his profile levels (`0x51d480`: combat +0x38 = 20, archery +0x36 = 100).
        assert_eq!(c.band[0].exp, [20, 100]);
        c.band[0].exp = [55, 40];
        c.band[0].exp_progress = [10, 90];
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        f.mission = Some("H01_Lin_VL".into());
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let Some(robin) = scene
            .heroes()
            .into_iter()
            .find(|&h| crate::campaign::pc_index(&scene.sprites[h].label) == Some(0))
        else {
            return;
        };
        f.apply_campaign_to_scene(&mut scene);
        let e = scene.actions.experience[&robin];
        assert_eq!((e.level, e.progress), ([55, 40], [10, 90]));
        // An arrow kill in the mission: +20 archery points level him up (`0x4739af`, `0x49fcbb`).
        scene.actions.add_experience(robin, 1, crate::actions::stats::ARROW_KILL_XP);
        assert_eq!(scene.actions.experience[&robin].level, [55, 41]);
        assert_eq!(scene.actions.level_ups, 1);
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        rt.update_counters(&scene);
        assert_eq!(rt.counters.xp_score, crate::ui::stats::SCORE_LEVEL_UP_BONUS);
        f.absorb_script(&mut rt, &scene);
        let m = &f.campaign.as_ref().unwrap().band[0];
        assert_eq!((m.exp, m.exp_progress), ([55, 41], [10, 10]));
    }

    #[test]
    fn defeated_strategic_attack_returns_to_sherwood_and_continue_does_not_loop() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;
        c.done.extend(["HA", "SA", "EZ", "HB", "SB", "HC", "SC", "HD", "HE", "SD", "HF", "SE", "DB"].map(String::from));
        c.level = Some(4);
        c.money = 10_000;
        c.refresh();
        let ab_idx = c.missions.iter().position(|m| m.id == "AB").unwrap();
        assert!(c.offer.contains(&ab_idx));
        c.choose(ab_idx, true);
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.save_sidecars = false;
        assert_eq!(f.advance_campaign(), Command::Load("Str02_Der_MP".into()));
        f.briefing_closed();
        f.mission_over(Outcome::Defeat);
        assert_eq!(
            f.outcome_choices(),
            vec![OutcomeChoice::Next, OutcomeChoice::Retry, OutcomeChoice::Menu]
        );
        // Choosing Main Menu then Continue must not loop on the defeated Attack mission.
        assert_eq!(f.choose(OutcomeChoice::Menu), Command::Unload);
        assert_eq!(f.on_ui(&UiAction::PlayCampaign), Command::Load(HQ_FILE.into()));
        // Back in the camp, not on the map (Game.exe opens the map only from its HUD button).
        assert_eq!(f.state, State::Playing);

        // Choosing Next ("Return to Sherwood") directly from Defeat also returns to HQ.
        let mut c2 = Campaign::load(&gd, 1).unwrap();
        c2.random_appearance = false;
        c2.done.extend(["HA", "SA", "EZ", "HB", "SB", "HC", "SC", "HD", "HE", "SD", "HF", "SE", "DB"].map(String::from));
        c2.level = Some(4);
        c2.money = 10_000;
        c2.refresh();
        c2.choose(ab_idx, true);
        let mut f2 = GameFlow::new(Some(c2));
        f2.cinematics = false;
        f2.save_sidecars = false;
        assert_eq!(f2.advance_campaign(), Command::Load("Str02_Der_MP".into()));
        f2.briefing_closed();
        f2.mission_over(Outcome::Defeat);
        assert_eq!(f2.choose(OutcomeChoice::Next), Command::Load(HQ_FILE.into()));
        assert_eq!(f2.state, State::Playing);
        f2.open_map();
        assert_eq!(f2.state, State::CampaignMap);
    }

    #[test]
    fn arriving_in_sherwood_is_the_camp_and_the_report_waits_on_the_map() {
        // Game.exe builds the map only from the HUD button / a settled defence (`game+0x54`,
        // `0x50e880`); the production report is the camp's scroll (#239) [bin].
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;
        c.done.extend(["HA", "SA", "EZ"].map(String::from));
        c.band_from_history();
        c.refresh();
        let pick = c.map_marks().iter().map(|m| m.mission).find(|&i| c.missions[i].playable()).unwrap();
        c.choose(pick, true);
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.save_sidecars = false;
        let Command::Load(_) = f.advance_campaign() else { panic!("mission load") };
        f.briefing_closed();
        f.mission_over(Outcome::Victory);
        assert_eq!(f.choose(OutcomeChoice::Next), Command::Load(HQ_FILE.into()));
        assert_eq!(f.state, State::Playing, "no map on arrival");
        assert!(f.camp_notice.is_some());
        assert_eq!(f.report_button().is_some(), true);
        f.open_map();
        assert_eq!(f.state, State::CampaignMap);
        f.map_click(MapHit::Report);
        assert_eq!(f.state, State::ProductionReport);
        assert!(!f.report_unread);
        f.close_production_report();
        assert_eq!(f.state, State::CampaignMap);
    }

    #[test]
    fn team_screen_says_what_is_missing_and_keeps_its_team_on_send() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;
        let mut mission = c.missions[0].clone();
        mission.id = "ZZ".into();
        mission.pcs = vec![0];
        mission.required_skills = vec![23, 25];
        c.missions.push(mission);
        c.band = vec![crate::campaign::Member::new(0), crate::campaign::Member::new(7)];
        c.band[0].health = 50;
        c.band[0].state = crate::campaign::MemberState::Wounded;
        c.chosen = Some("ZZ".into());
        c.team = vec![0, 1];
        let mut f = GameFlow::new(Some(c));
        f.mission = Some(HQ_FILE.into());
        f.in_campaign = true;
        f.state = State::TeamSelect;
        // Robin (wounded) searches; nobody carries bodies: the notice names the action, not [301].
        assert!(!f.team_send_ready());
        assert_eq!(f.team_send(), Command::None);
        let n = f.notice.clone().unwrap();
        assert!(n.starts_with(NOTICE_SKILL) && n.contains("Carry a body"), "{n}");
        // Required Robin cannot leave the team.
        f.team_toggle(0);
        assert!(f.campaign.as_ref().unwrap().team.contains(&0));
        assert_eq!(f.notice.as_deref(), Some(NOTICE_REQUIRED));
        // The camp script's copy of the team (#166 removed Robin) does not replace the screen's.
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        rt.host.hq = f.campaign.as_ref().unwrap().hq_link(HQ_FILE);
        rt.host.hq.team = vec![1];
        rt.host.production.clear();
        let before = f.campaign.as_ref().unwrap().team.clone();
        f.absorb_script(&mut rt, &scene);
        assert_eq!(f.campaign.as_ref().unwrap().team, before);
        // Outside the team screen (the deployment zone's victory) the script's team is the team.
        f.state = State::Playing;
        rt.host.hq = f.campaign.as_ref().unwrap().hq_link(HQ_FILE);
        rt.host.hq.team = vec![1];
        f.absorb_script(&mut rt, &scene);
        assert_eq!(f.campaign.as_ref().unwrap().team, vec![1]);
    }

    #[test]
    fn defence_result_clears_on_map_dismissal_and_failed_load_clears_slot() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;
        c.done.extend(["HA", "SA", "EZ", "HB", "SB", "HC", "SC", "HD", "HE", "SD", "HF"].map(String::from));
        c.level = Some(3);
        c.refresh();
        let db_idx = c.missions.iter().position(|m| m.id == "DB").unwrap();
        assert_eq!(c.active_strategic(), Some(db_idx));
        c.defence_result = Some(("DB".into(), false));

        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.save_sidecars = false;
        f.mission = Some(HQ_FILE.into());
        f.in_campaign = true;
        f.state = State::CampaignMap;
        f.map_pick = Some(db_idx);

        // Clicking "Return to Sherwood" (MapHit::Camp) with a Defence selected closes the map and clears defence_result.
        assert_eq!(f.map_click(MapHit::Camp), Command::None);
        assert_eq!(f.state, State::Playing);
        assert!(f.campaign.as_ref().unwrap().chosen.is_none());
        assert!(f.campaign.as_ref().unwrap().defence_result.is_none());
        assert!(f.campaign_dirty);

        // Failed quickload during gameplay clears loading_slot.
        assert_eq!(
            f.on_ui(&UiAction::LoadSlot(crate::save::SaveSlot::Quicksave)),
            Command::LoadSave(crate::save::SaveSlot::Quicksave)
        );
        assert!(f.loading_slot.is_some());
        f.save_load_failed();
        assert!(f.loading_slot.is_none());
    }

    #[test]
    fn context_cursor_civilians_locked_doors_and_boom_targets() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let sys = TextSystem::load(&gd).unwrap();

        // 1. H01_Lin_VL: civilians never show Attack cursor; armed bow highlights hay target.
        let mut h01 = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let hud01 = Hud::new(&gd, &sys, &h01).unwrap();
        let robin = *h01
            .actions
            .heroes
            .keys()
            .find(|&&h| h01.sprites[h].label.starts_with("RobinHood"))
            .unwrap();
        let civ = h01
            .actions
            .npcs
            .iter()
            .find(|&(&v, n)| {
                !n.down()
                    && !h01.is_hostile_npc(v)
                    && {
                        let f = h01.feet_of(v);
                        pick_npc(&h01, (f.0, f.1 - 15.0), 0) == Some(v)
                    }
            })
            .map(|(&v, _)| v);
        if let Some(v) = civ {
            let f = h01.feet_of(v);
            let cur = context_cursor(&h01, &hud01, &[robin], None, (f.0, f.1 - 15.0), 0);
            assert!(
                matches!(
                    cur,
                    CursorKind::Default
                        | CursorKind::Interact
                        | CursorKind::Talk
                        | CursorKind::GiveMoney
                        | CursorKind::GiveMoneyShort
                ),
                "expected non-hostile cursor, got {cur:?}"
            );
        }
        let hay_idx = h01
            .world
            .targets
            .targets
            .iter()
            .position(|t| t.active && t.flags & crate::world::TARGET_FLAG_ARROW != 0)
            .expect("H01 shootable hay target");
        let hay_pos = {
            let t = &h01.world.targets.targets[hay_idx];
            (t.x as f32, t.y as f32 - 8.0)
        };
        if h01.target_at_tick(hay_pos, 0) == Some(hay_idx) {
            // Green only within bow range (`FUN_004dd410` → `FUN_0047b760`); Robin's start is
            // out of range of the archery butts, so the aim is the red target (`CUR 0x113`).
            let hay_sprite = h01.world.targets.targets[hay_idx].sprite.unwrap();
            let want = if h01.target_in_bow_range(robin, hay_sprite) {
                CursorKind::Target
            } else {
                CursorKind::TargetRed
            };
            assert_eq!(context_cursor(&h01, &hud01, &[robin], Some(Order::Shoot), hay_pos, 0), want);
        }

        // 2. Locked vs unlocked FARM door distinguishes Locked vs Door cursor.
        if let Some(di) = (0..h01.nav.as_ref().unwrap().links.len()).find(|&i| {
            h01.nav.as_ref().unwrap().links[i].door.is_some()
                && matches!(
                    h01.nav.as_ref().unwrap().links[i].kind,
                    crate::nav::LinkKind::Door | crate::nav::LinkKind::BuildingDoor
                )
        }) {
            let door_pos = h01.nav.as_ref().unwrap().links[di].door.unwrap();
            let pick_pos = (door_pos.0, door_pos.1 - 10.0);
            if h01.door_at(pick_pos) == Some(di)
                && h01.hero_at(pick_pos, 0).is_none()
                && h01.npc_at(pick_pos, 0).is_none()
                && h01.target_at_tick(pick_pos, 0).is_none()
            {
                let nav = h01.nav.as_mut().unwrap();
                nav.links[di].enabled = true;
                nav.links[di].door_active = true;
                nav.links[di].door_flags[0] = true;
                assert_eq!(
                    context_cursor(&h01, &hud01, &[robin], None, pick_pos, 0),
                    CursorKind::Locked
                );
                h01.nav.as_mut().unwrap().links[di].door_flags[0] = false;
                assert_eq!(
                    context_cursor(&h01, &hud01, &[robin], None, pick_pos, 0),
                    CursorKind::Door
                );
            }
        }

        // 3. Kickable rock (`0x0010`) shows the boot (`CUR 0x112`) for Little John, Cancel for Robin.
        let mut s = Scene::load_with_team(
            &gd,
            "Sherwood",
            Some(&["RobinHood".into(), "LittleJohn".into()]),
        )
        .unwrap();
        let john = *s
            .actions
            .heroes
            .keys()
            .find(|&&h| s.sprites[h].label.starts_with("LittleJohn"))
            .unwrap();
        let robin2 = *s
            .actions
            .heroes
            .keys()
            .find(|&&h| s.sprites[h].label.starts_with("RobinHood"))
            .unwrap();
        if let Some(ti) = s
            .world
            .targets
            .targets
            .iter()
            .position(|t| t.active && t.flags & crate::world::TARGET_FLAG_KICK != 0)
        {
            let hud_s = Hud::new(&gd, &sys, &s).unwrap();
            let t = &s.world.targets.targets[ti];
            let p = (t.x as f32, t.y as f32);
            if s.target_at_tick(p, 0) == Some(ti)
                && s.hero_at(p, 0).is_none()
                && s.npc_at(p, 0).is_none()
            {
                assert_eq!(
                    context_cursor(&s, &hud_s, &[john], None, p, 0),
                    CursorKind::TargetKick
                );
                assert_eq!(
                    context_cursor(&s, &hud_s, &[robin2], None, p, 0),
                    CursorKind::Cancel
                );
            }
        } else {
            // Synthetic fallback: turn target 0 into a 0x0010 rock if Sherwood has none.
            s.world.targets.targets[0].flags = crate::world::TARGET_FLAG_KICK;
            s.world.targets.targets[0].active = true;
            let t0 = s.world.targets.targets[0].clone();
            if let Some(si) = t0.sprite {
                s.sprites[si].hidden = false;
            }
            let p = (t0.x as f32, t0.y as f32);
            let hud_s = Hud::new(&gd, &sys, &s).unwrap();
            if s.target_at_tick(p, 0) == Some(0) {
                assert_eq!(
                    context_cursor(&s, &hud_s, &[john], None, p, 0),
                    CursorKind::TargetKick
                );
                assert_eq!(
                    context_cursor(&s, &hud_s, &[robin2], None, p, 0),
                    CursorKind::Cancel
                );
            }
        }
    }

    #[test]
    fn finish_mission_restores_lucky_heroes_and_clears_script_ko() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let c = Campaign::load(&gd, 1).unwrap();
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.save_sidecars = false;
        f.on_ui(&UiAction::PlayCampaign);
        f.briefing_closed();

        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        rt.start(&scene);

        let h = scene.heroes()[0];
        scene.world.bonuses.clovers = 2;
        scene.world.bonuses.lucky.insert(h);
        if let Some(hero) = scene.actions.heroes.get_mut(&h) {
            hero.health = 5;
            hero.ko_meter = 300;
            hero.state = Some(crate::actions::NpcState::KnockedOut { until: u64::MAX });
        }
        if let Some(e) = rt.host.world.entities.iter_mut().find(|e| e.sprite == Some(h)) {
            e.ko = true;
        }

        let restored = f.finish_mission(&mut scene, Some(&mut rt), Outcome::Victory);
        assert_eq!(restored, vec![h]);
        assert_eq!(f.state, State::Outcome(Outcome::Victory));
        assert!(!scene.hero_lucky(h));
        let hero = &scene.actions.heroes[&h];
        assert!(hero.health >= 50, "expected >= 50 health after restore, got {}", hero.health);
        assert_eq!(hero.ko_meter, 0);
        assert_eq!(hero.state, Some(crate::actions::NpcState::Active));
        let e = hero_entity(&rt, h).unwrap();
        assert!(!e.ko, "script KO flag cleared for restored lucky hero");
        assert_eq!(f.campaign.as_ref().unwrap().clovers, 2);
        // Second call is a no-op once out of State::Playing.
        assert!(f.finish_mission(&mut scene, Some(&mut rt), Outcome::Defeat).is_empty());
    }

    #[test]
    fn bonus_cursor_matches_game_exe_interact_and_disabled_hand() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let sys = TextSystem::load(&gd).unwrap();
        let mut scene = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        let hero = scene.heroes()[0];
        let b_idx = scene
            .world
            .bonuses
            .bonuses
            .iter()
            .position(|b| !b.collected && b.sprite.is_some_and(|si| !scene.sprites[si].hidden))
            .expect("Emb01 has at least one visible bonus");
        // Make it a four-leaved clover (kind 10) so we can deterministically toggle can_collect_bonus via cap.
        scene.world.bonuses.bonuses[b_idx].kind = 10;
        scene.world.bonuses.bonuses[b_idx].value = 1;
        let si = scene.world.bonuses.bonuses[b_idx].sprite.unwrap();
        let frame = scene.sprites[si].placement_at(0).unwrap();
        let (fw, fh) = scene.frame_sizes[frame.bank_frame as usize];
        // Emb01 bonus 0 has a transparent centre. Aim at the item below it.
        let p = (frame.x as f32 + fw as f32 * 0.5, frame.y as f32 + fh as f32 * 0.75);
        assert_eq!(scene.bonus_at_tick(p, 0), Some(b_idx));

        // No hero selected: falls through to default cursor (Game.exe 0x4a7851).
        assert_eq!(context_cursor(&scene, &hud, &[], None, p, 0), CursorKind::Default);
        // Under clover cap: golden hand Interact (CUR 0x5b).
        scene.world.bonuses.clovers = 0;
        assert_eq!(context_cursor(&scene, &hud, &[hero], None, p, 0), CursorKind::Interact);
        // At clover cap (10): disabled grey/red hand InteractDisabled (CUR 0x5c, 0x4b2a55).
        scene.world.bonuses.clovers = crate::world::bonuses::CLOVER_CAP;
        assert_eq!(
            context_cursor(&scene, &hud, &[hero], None, p, 0),
            CursorKind::InteractDisabled
        );
        assert_eq!(PC_BARK_CLOVER_LUCKY, 0x13);
        assert!(clover_saved_message("Robin Hood").contains("Robin Hood"));
    }

    /// Zoomed out, a bonus gets the minimum item pick radius around its centre (cursor and click
    /// agree); at zoom 1 only its frame counts [eng].
    #[test]
    fn zoomed_out_items_have_a_minimum_pick_radius() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let sys = TextSystem::load(&gd).unwrap();
        let mut scene = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        let hero = scene.heroes()[0];
        scene.world.bonuses.clovers = 0;
        let zoom = 0.5;
        let found = scene.world.bonuses.bonuses.iter().filter(|b| !b.collected).find_map(|b| {
            let si = b.sprite.filter(|&si| !scene.sprites[si].hidden)?;
            let (x, y, w, h) = crate::scene::sprite_rect_at(&scene.sprites[si], &scene.frame_sizes, 0)?;
            let c = (x + w / 2.0, y + h / 2.0);
            // 16 screen px left of the centre: outside the frame (+ tolerance) for small bonuses.
            let p = (c.0 - 16.0 / zoom, c.1);
            let clear = p.0 < x - crate::scene::PICK_TOLERANCE
                && character_hit(&scene, p, 0).is_none()
                && scene.scroll_hit(p, 0).is_none()
                && scene.bonus_hit(p, 0).is_none()
                && scene.target_hit(p, 0).is_none()
                && scene.door_hit(p).is_none();
            clear.then_some((b.index, p))
        });
        let Some((b, p)) = found else { return };
        scene.set_pick_zoom(1.0);
        assert_eq!(scene.bonus_at_tick(p, 0), None);
        scene.set_pick_zoom(zoom);
        if pick_character(&scene, p, 0).is_none() {
            assert_eq!(scene.bonus_at_tick(p, 0), Some(b));
            if scene.can_collect_bonus(hero, b) {
                assert_eq!(context_cursor(&scene, &hud, &[hero], None, p, 0), CursorKind::Interact);
            }
        }
    }

    /// Playtest R43: an armed bow over a character out of bow range shows the composite
    /// "walk, then shoot" cursor ([`CursorKind::TargetWalk`]) and [`shoot_walk_preview`] returns
    /// the stop inside range; in range it is the plain green target with no preview; a `BOOM`
    /// target out of range keeps Game.exe's red target (refused, no walk).
    #[test]
    fn armed_bow_cursor_shows_walk_to_range_for_characters_only() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        scene.ai.enabled = false;
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        let robin = scene
            .heroes()
            .into_iter()
            .find(|&h| scene.sprites[h].label.starts_with("RobinHood"))
            .expect("Robin in H01");
        let put = |sc: &mut Scene, pos: (f32, f32)| {
            let sp = &mut sc.sprites[robin];
            let a = sp.object().anchor;
            let m = sp.motion.as_deref_mut().unwrap();
            m.pos = pos;
            if let Some(a) = sc.nav.as_ref().and_then(|n| n.locate(pos, None)) {
                (m.area, m.layer) = (Some(a), sc.nav.as_ref().unwrap().areas[a].layer);
            }
            m.path.clear();
            m.next = 0;
            sp.pos = m.feet();
            sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
        };
        let range = scene.shoot_range_of(robin);
        let shoot = Some(Order::Shoot);

        // A standing character the cursor picks.
        let mut npcs: Vec<usize> = scene.actions.npcs.iter().filter(|(_, n)| !n.down()).map(|(&v, _)| v).collect();
        npcs.sort_unstable();
        // Enemies Robin may shoot, none up on a tower: the range is measured on the ground.
        npcs.retain(|&v| {
            let f = scene.feet_of(v);
            put(&mut scene, (f.0 + range * 0.5, f.1));
            scene.can_order(robin, Order::Shoot, v).is_ok() && scene.target_in_bow_range(robin, v)
        });
        let (v, vp) = npcs
            .into_iter()
            .find_map(|v| {
                let f = scene.feet_of(v);
                [15.0f32, 25.0, 35.0, 5.0]
                    .into_iter()
                    .map(|dy| (f.0, f.1 - dy))
                    .find(|&p| pick_npc(&scene, p, 0) == Some(v))
                    .map(|p| (v, p))
            })
            .expect("a pickable character in H01");
        assert!(scene.can_order(robin, Order::Shoot, v).is_ok(), "Robin has a bow and arrows");
        let vf = scene.feet_of(v);

        // In range: green target, no walk preview.
        put(&mut scene, (vf.0 + range * 0.5, vf.1));
        assert!(scene.target_in_bow_range(robin, v));
        assert_eq!(context_cursor(&scene, &hud, &[robin], shoot, vp, 0), CursorKind::Target);
        assert_eq!(shoot_walk_preview(&scene, &[robin], shoot, vp, 0), None);
        assert_eq!(scene.shoot_walk_stop(robin, v), None);

        // Out of range: walk-then-shoot cursor, a preview stop inside bow range on the way.
        let walkable = |sc: &Scene, p: (f32, f32)| sc.nav.as_ref().and_then(|n| n.locate(p, None)).is_some();
        let out = [(1.6f32, 0.1f32), (-1.6, 0.1), (1.3, 0.5), (-1.3, 0.5), (1.3, -0.5), (-1.3, -0.5), (0.0, 1.0), (0.0, -1.0)]
            .into_iter()
            .map(|(kx, ky)| (vf.0 + range * kx, vf.1 + range * ky))
            .find(|&p| walkable(&scene, p))
            .expect("walkable point out of range");
        put(&mut scene, out);
        assert!(!scene.target_in_bow_range(robin, v));
        assert_eq!(context_cursor(&scene, &hud, &[robin], shoot, vp, 0), CursorKind::TargetWalk);
        assert_eq!(CursorKind::TargetWalk.cur_id(), CursorKind::Target.cur_id());
        assert!(CursorKind::TargetWalk.badge().is_some() && CursorKind::Target.badge().is_none());
        let (h, t, stop) = shoot_walk_preview(&scene, &[robin], shoot, vp, 0).expect("walk preview");
        assert_eq!((h, t), (robin, v));
        let rf = scene.feet_of(robin);
        assert!(crate::actions::bow_dist(stop, vf) < range, "the stop is in bow range");
        let gd = crate::actions::ground_dist;
        assert!(gd(stop, vf) < gd(rf, vf) && gd(stop, rf) > 0.0, "the stop lies between Robin and the target");
        // Not armed, or another order armed: no preview.
        assert_eq!(shoot_walk_preview(&scene, &[robin], None, vp, 0), None);
        // The order agrees: an out-of-range shot at a character queues the walk-up.
        scene.order_action(robin, Order::Shoot, v).unwrap();
        for t in 1..20 {
            scene.step(t);
        }
        // The drawn stop must be the endpoint even if the route detours.
        assert_eq!(scene.sprites[robin].motion.as_ref().unwrap().path.last().unwrap().pos, stop);
        assert!(scene.actions.heroes[&robin].busy() && scene.feet_of(robin) != rf, "Robin walks up");
        scene.cancel_actions(&[robin]);

        // A `BOOM` target out of range: Game.exe's red target, no walk preview.
        let ti = scene
            .world
            .targets
            .targets
            .iter()
            .position(|t| t.active && t.flags & crate::world::TARGET_FLAG_ARROW != 0)
            .expect("H01 shootable hay target");
        let (tp, si) = {
            let t = &scene.world.targets.targets[ti];
            ((t.x as f32, t.y as f32 - 8.0), t.sprite.unwrap())
        };
        if scene.target_at_tick(tp, 0) == Some(ti) {
            let tf = scene.feet_of(si);
            let far = scene.shoot_range_at(robin, si) * 1.5;
            put(&mut scene, (tf.0 + far, tf.1));
            assert!(!scene.target_in_bow_range(robin, si));
            assert!(pick_npc(&scene, tp, 0).is_none());
            assert_eq!(context_cursor(&scene, &hud, &[robin], shoot, tp, 0), CursorKind::TargetRed);
            assert_eq!(shoot_walk_preview(&scene, &[robin], shoot, tp, 0), None);
        }
    }

    /// P3-1 & P3-2 regression: `context_cursor_with_modifier` agrees with `order_context` for:
    /// - friendly non-civilians carrying money (Default without Shift, Interact with Shift);
    /// - Shift (tie) modifier on downed bodies (Interact when KO'd and untied, Cancel when tied/dead);
    /// - downed bodies with money where Carry is refused but Search succeeds (Interact, not Cancel).
    #[test]
    fn context_cursor_matches_order_context_for_friendly_shift_and_search() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut scene = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        scene.ai.enabled = false;
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        let robin = scene
            .heroes()
            .into_iter()
            .find(|&h| scene.sprites[h].label.starts_with("RobinHood"))
            .expect("Robin in Emb01");

        // Helper: find a map point that `pick_npc` resolves to `npc`.
        let pick_pt = |sc: &Scene, npc: usize| -> (f32, f32) {
            let f = sc.feet_of(npc);
            for dy in [15.0f32, 25.0, 5.0, 35.0, 0.0] {
                let pt = (f.0, f.1 - dy);
                if pick_npc(sc, pt, 0) == Some(npc) {
                    return pt;
                }
            }
            let pl = sc.sprites[npc].placement_at(0).expect("placement");
            let (w, h) = sc.frame_sizes[pl.bank_frame as usize];
            (pl.x as f32 + w as f32 * 0.5, pl.y as f32 + h as f32 * 0.5)
        };

        // P3-1: Friendly non-civilian with money -> Default without Shift, Interact with Shift.
        let friendly = scene
            .ai
            .npcs
            .iter()
            .find(|n| {
                n.role == crate::ai::Role::Friendly
                    && !scene.sprites[n.sprite].hidden
                    && scene.actions.npcs.get(&n.sprite).is_some_and(|a| !a.down() && !a.is_civilian)
            })
            .expect("friendly non-civilian in Emb01")
            .sprite;
        scene.actions.npcs.get_mut(&friendly).unwrap().money = 100;
        let fp = pick_pt(&scene, friendly);
        assert_eq!(pick_npc(&scene, fp, 0), Some(friendly));
        assert_eq!(scene.order_context(robin, friendly, false), Err("not hostile"));
        assert_eq!(context_cursor(&scene, &hud, &[robin], None, fp, 0), CursorKind::Default);
        assert_eq!(
            context_cursor_with_modifier(&scene, &hud, &[robin], None, fp, 0, true),
            CursorKind::Interact
        );
        assert_eq!(scene.npc_context_order(robin, friendly, true), Ok(Order::Pickpocket));

        // P3-2 (Shift tie): KO'd guard -> Shift shows Interact while untied, Cancel once tied.
        let guard = scene
            .ai
            .npcs
            .iter()
            .find(|n| {
                n.role == crate::ai::Role::Guard
                    && !scene.sprites[n.sprite].hidden
                    && scene.actions.npcs.get(&n.sprite).is_some_and(|a| !a.down())
            })
            .expect("guard in Emb01")
            .sprite;
        {
            let gn = scene.actions.npcs.get_mut(&guard).unwrap();
            gn.state = crate::actions::NpcState::KnockedOut { until: u64::MAX };
            gn.tied = false;
            gn.money = 0;
        }
        let gp = pick_pt(&scene, guard);
        assert_eq!(pick_npc(&scene, gp, 0), Some(guard));
        // Robin lacks skill 27 (Tuck, Stuteley, MerryManA: `0x48c243` [bin]): his cursor refuses.
        assert_eq!(scene.can_order(robin, Order::Tie, guard), Err("cannot tie"));
        assert_eq!(
            context_cursor_with_modifier(&scene, &hud, &[robin], None, gp, 0, true),
            CursorKind::Cancel
        );
        let tier = *scene
            .actions
            .heroes
            .keys()
            .find(|&&h| scene.hero_has_skill(h, crate::actions::SKILL_TIE))
            .expect("a hero with skill 27 in Emb01");
        assert_eq!(scene.can_order(tier, Order::Tie, guard), Ok(()));
        assert_eq!(
            context_cursor_with_modifier(&scene, &hud, &[tier], None, gp, 0, true),
            CursorKind::Interact
        );
        // Once tied: Shift+Tie fails -> Cancel. Robin cannot carry (only Little John /
        // MerryManC may take a body [bin]).
        scene.actions.npcs.get_mut(&guard).unwrap().tied = true;
        assert_eq!(scene.can_order(robin, Order::Carry, guard), Err("cannot carry"));
        assert_eq!(scene.can_order(tier, Order::Tie, guard), Err("already tied"));
        assert_eq!(
            context_cursor_with_modifier(&scene, &hud, &[robin], None, gp, 0, true),
            CursorKind::Cancel
        );

        // P3-2 (Search-only body): hero who can Search but cannot Carry (e.g. Lady Marian) or
        // body with money when Carry fails shows Interact instead of Cancel.
        let mut checked_search_only = false;
        let marian = scene
            .heroes()
            .into_iter()
            .find(|&h| {
                scene.can_order(h, Order::Carry, guard).is_err()
                    && {
                        scene.actions.npcs.get_mut(&guard).unwrap().money = 50;
                        let ok = scene.can_order(h, Order::Search, guard).is_ok();
                        scene.actions.npcs.get_mut(&guard).unwrap().money = 0;
                        ok
                    }
            });
        if let Some(h) = marian {
            scene.actions.npcs.get_mut(&guard).unwrap().money = 50;
            assert!(scene.can_order(h, Order::Carry, guard).is_err());
            assert!(scene.can_order(h, Order::Search, guard).is_ok());
            assert_eq!(context_cursor(&scene, &hud, &[h], None, gp, 0), CursorKind::Interact);
            assert_eq!(scene.npc_context_order(h, guard, false), Ok(Order::Search));
            checked_search_only = true;
        } else {
            let uncarryable = scene
                .actions
                .npcs
                .keys()
                .copied()
                .find(|&i| {
                    !scene.sprites[i].hidden
                        && !crate::anim::AnimTable::new(scene.sprites[i].object()).has(119)
                });
            if let Some(u) = uncarryable {
                {
                    let un = scene.actions.npcs.get_mut(&u).unwrap();
                    un.state = crate::actions::NpcState::Dead;
                    un.money = 50;
                }
                let up = pick_pt(&scene, u);
                assert_eq!(pick_npc(&scene, up, 0), Some(u));
                assert!(scene.can_order(robin, Order::Carry, u).is_err());
                assert!(scene.can_order(robin, Order::Search, u).is_ok());
                assert_eq!(context_cursor(&scene, &hud, &[robin], None, up, 0), CursorKind::Interact);
                assert_eq!(scene.npc_context_order(robin, u, false), Ok(Order::Search));
                checked_search_only = true;
            }
        }
        assert!(checked_search_only, "expected a Search-only body case in Emb01");
    }

    #[test]
    fn finish_mission_populates_stats_and_transitions_debrief_to_stats() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        rt.start(&scene);
        // Simulate 1 enemy killed (+50), 1 enemy KO'd (+70 on victory), 1 coffer (+50 for 500 gold),
        // 1 relic (+1000), 1 hero level-up (+100), and 125 seconds elapsed (00:02).
        let mut enemies = rt
            .host
            .world
            .entities
            .iter()
            .enumerate()
            .filter_map(|(i, e)| (e.kind == crate::script::world::EntityKind::Soldier && !e.ally).then_some(i));
        let killed_ei = enemies.next().expect("enemy 1 in H01");
        let ko_ei = enemies.next().expect("enemy 2 in H01");
        rt.host.world.entities[killed_ei].dead = true;
        rt.host.world.entities[ko_ei].ko = true;
        rt.host.purse += 500;
        rt.counters.coffer_score += crate::ui::stats::coffer_score(500);
        rt.counters.relic_score += crate::ui::stats::SCORE_RELIC_BONUS;
        // An in-mission level-up scores (`0x49fcbb`); `#242 SetExperiences` alone does not.
        rt.host.hq.experiences.push((0, 1, 0));
        scene.actions.level_ups += 1;
        rt.host.hq.gang_added.push(4); // Stuteley
        rt.tick = 125 * crate::anim::TICKS_PER_SECOND;
        rt.update_counters(&scene);

        let mut f = flow();
        f.start_mission("H01_Lin_VL", true);
        f.briefing_closed();
        f.finish_mission(&mut scene, Some(&mut rt), Outcome::Victory);

        assert_eq!(f.state, State::Outcome(Outcome::Victory));
        assert_eq!(f.outcome_page, OutcomePage::Debrief);
        let stats = f.mission_stats.as_ref().expect("mission stats populated");
        assert_eq!(stats.money_raised, 500);
        assert!(stats.total_enemies >= 2);
        assert_eq!(stats.enemies_killed, 1);
        assert_eq!(stats.enemies_neutralized, 1);
        assert_eq!(stats.lives_spared, stats.total_enemies - 1);
        // +50 kill + 70 KO + 1000 win bonus + 50 coffer + 1000 relic + 100 xp = 2270
        assert_eq!(stats.mission_score, 2270);
        assert_eq!(stats.duration_secs, 125);
        assert_eq!(stats.joined_profiles, vec![4]);
        assert_eq!(stats.campaign_total_score, Some(2270));
        assert_eq!(stats.campaign_total_duration_secs, Some(125));

        // Clicking Continue advances Debrief -> Stats without leaving State::Outcome.
        assert_eq!(f.choose(OutcomeChoice::Continue), Command::None);
        assert_eq!(f.outcome_page, OutcomePage::Stats);
        assert_eq!(f.state, State::Outcome(Outcome::Victory));
    }

    /// Review R36 H1/H2: H07's TOTO merry men (A, B, C; hidden until the script's `AddPCToGang`)
    /// are their own level PCs. Shown and run through `absorb_script`, they must not take over the
    /// deployed veteran MerryManC's record: his trained levels survive.
    #[test]
    fn r36_h07_toto_merry_men_leave_veteran_levels_alone() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut c = Campaign::load(&gd, 1).unwrap();
        let robin = c.band.iter().position(|m| m.profile <= 1).expect("Robin");
        let vet = c.band.len();
        let mut m = c.new_member(9);
        m.exp = [40, 60];
        c.band.push(m);
        c.team = vec![robin, vet];
        let team = c.team_rhs();
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        f.mission = Some("H07_Not_MK".into());
        let mut scene = Scene::load_with_team(&gd, "H07_Not_MK", Some(&team)).unwrap();
        f.apply_campaign_to_scene(&mut scene);
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        f.link_script(&mut rt);
        rt.start(&scene);
        rt.apply(&mut scene);
        assert!(scene.heroes().iter().all(|&h| !scene.is_toto_pc(h)), "Initialize hides H07's TOTO PCs (H2)");
        // The script shows them later (`Activate` + `AddPCToGang`).
        for e in rt.host.world.entities.iter_mut().filter(|e| e.kind == crate::script::world::EntityKind::Pc) {
            e.active = true;
            e.removed = false;
        }
        rt.apply(&mut scene);
        let toto: Vec<usize> = scene.heroes().into_iter().filter(|&h| scene.is_toto_pc(h)).collect();
        let labels: Vec<&str> = toto.iter().map(|&h| scene.sprites[h].label.as_str()).collect();
        assert!(toto.len() >= 3, "TOTO MerryMan A/B/C shown: {labels:?}");
        assert!(toto.iter().any(|&h| crate::campaign::pc_index(&scene.sprites[h].label) == Some(9)));
        f.absorb_script(&mut rt, &scene);
        let c = f.campaign.as_ref().unwrap();
        assert_eq!(c.band[vet].exp, [40, 60], "the veteran keeps his levels");
        assert_eq!(c.band[vet].state, crate::campaign::MemberState::Ready);
    }

    /// `0x4a0f10` → `0x455ce0` / `0x4a1079`: H03's TOTO LadyMarian, with Marian already in the band
    /// (not deployed), is built on her member: her experience, the member healed to 100 at load,
    /// and the PC's end state written back to it. A TOTO merry man never shares.
    #[test]
    fn named_toto_pc_shares_the_band_member_of_its_profile() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut c = Campaign::load(&gd, 1).unwrap();
        let robin = c.band.iter().position(|m| m.profile <= 1).expect("Robin");
        c.band.retain(|m| m.profile != 6);
        let marian = c.band.len();
        let mut m = c.new_member(6);
        m.exp = [40, 30];
        m.health = 55;
        m.state = crate::campaign::MemberState::Wounded;
        c.band.push(m);
        c.team = vec![robin];
        let team = c.team_rhs();
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        f.mission = Some("H03_Der_MK".into());
        let mut scene = Scene::load_with_team(&gd, "H03_Der_MK", Some(&team)).unwrap();
        f.apply_campaign_to_scene(&mut scene);
        let shared = f.toto_shared_members(&scene);
        assert_eq!(shared.len(), 1, "H03's TOTO Marian shares the band Marian");
        let (h, b) = shared[0];
        assert!(scene.is_toto_pc(h) && scene.sprites[h].label.starts_with("LadyMarian"));
        assert_eq!(b, marian);
        assert_eq!(scene.actions.experience[&h].level, [40, 30]);
        f.heal_toto_members(&scene);
        assert_eq!(f.campaign.as_ref().unwrap().band[marian].health, 100);
        // End of the mission: the PC's state is the member's.
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        f.link_script(&mut rt);
        rt.start(&scene);
        scene.actions.heroes.get_mut(&h).unwrap().health = 70;
        scene.actions.experience.get_mut(&h).unwrap().level = [45, 30];
        f.absorb_script(&mut rt, &scene);
        let c = f.campaign.as_ref().unwrap();
        assert_eq!(c.band.iter().filter(|m| m.profile == 6).count(), 1, "no second Marian");
        assert_eq!(c.band[marian].health, 70);
        assert_eq!(c.band[marian].state, crate::campaign::MemberState::Wounded);
        assert_eq!(c.band[marian].exp, [45, 30]);
    }

    /// Review R36 H1: in H09 the TOTO `RobinTown (PCRH)` sorts first; the SCOT Robin still gets the
    /// band Robin's health and carried ammunition.
    #[test]
    fn r36_h09_scot_robin_keeps_campaign_health_and_ammo() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut c = Campaign::load(&gd, 1).unwrap();
        let robin = c.band.iter().position(|m| m.profile <= 1).expect("Robin");
        c.band[robin].health = 60;
        c.band[robin].ammo = Some([3, 0, 0]);
        let marian = c.band.len();
        let m = c.new_member(6);
        c.band.push(m);
        c.team = vec![marian, robin];
        let team = c.team_rhs();
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        f.mission = Some("H09_Not_VL".into());
        let mut scene = Scene::load_with_team(&gd, "H09_Not_VL", Some(&team)).unwrap();
        assert!(
            scene.heroes().iter().any(|&h| scene.is_toto_pc(h) && scene.sprites[h].label.starts_with("RobinTown")),
            "H09 has a TOTO RobinTown"
        );
        f.apply_campaign_to_scene(&mut scene);
        let scot: Vec<usize> = scene
            .campaign_heroes()
            .into_iter()
            .filter(|&h| crate::campaign::pc_index(&scene.sprites[h].label).is_some_and(|p| p <= 1))
            .collect();
        assert_eq!(scot.len(), 1, "one SCOT Robin");
        let hero = &scene.actions.heroes[&scot[0]];
        assert_eq!(hero.health, 60);
        assert_eq!(hero.ammo, [3, 0, 0]);
        for h in scene.heroes().into_iter().filter(|&h| scene.is_toto_pc(h)) {
            assert_eq!(scene.actions.heroes[&h].health, i32::from(scene.actions.heroes[&h].max_health), "TOTO untouched");
        }
    }

    /// Review R36 M1/H2: in the six missions whose TOTO PC sorts first, the start selection is a
    /// SCOT start hero that stays visible once the scripts' `Initialize` state is applied.
    #[test]
    fn r36_initial_selection_is_a_scot_start_hero() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        for stem in ["S01_Not_VL", "S02_Lei_MP", "S04_Der_EC", "S05_Yrk_EC", "H07_Not_MK", "H09_Not_VL"] {
            let mut scene = Scene::load(&gd, stem).unwrap();
            let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
            rt.start(&scene);
            rt.apply(&mut scene);
            let h = scene.start_hero().unwrap_or_else(|| panic!("{stem}: no start hero"));
            assert!(!scene.is_toto_pc(h), "{stem}: start hero {} is a TOTO PC", scene.sprites[h].label);
            for t in 1..3 {
                scene.step(t);
                rt.tick(&mut scene);
                rt.apply(&mut scene);
            }
            assert!(!scene.sprites[h].hidden, "{stem}: start hero {} hidden after the first ticks", scene.sprites[h].label);
        }
    }

    /// Shield bonuses (`BONUS_Shield`) of the level's script world, with their `+0xae` value.
    fn level_shields(scene: &Scene, rt: &ScriptRuntime) -> Vec<(usize, u16)> {
        rt.host
            .world
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind == crate::script::world::EntityKind::Bonus)
            .filter_map(|(i, e)| scene.world.bonuses.bonuses.get(e.slot).map(|b| (i, b.kind, b.value)))
            .filter(|&(_, k, _)| k == crate::world::bonuses::SHIELD_BONUS_KIND)
            .map(|(i, _, v)| (i, v))
            .collect()
    }

    /// A campaign at the attack `id`, its map share of coats (`goal − reserve`) filled, launched.
    fn attack_flow(gd: &crate::gamedata::GameData, id: &str) -> (GameFlow, usize) {
        let mut c = Campaign::load(gd, 1).unwrap();
        c.random_appearance = false;
        c.refresh();
        let idx = c.missions.iter().position(|m| m.id == id).unwrap();
        if !c.offer.contains(&idx) {
            c.offer.push(idx);
        }
        c.strategic = Some(id.to_string());
        c.blazons = c.missions[idx].strategy.fillable();
        assert!(c.choose(idx, true));
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.save_sidecars = false;
        let stem = f.campaign.as_ref().unwrap().missions[idx].file.clone();
        assert_eq!(f.advance_campaign(), Command::Load(stem));
        f.briefing_closed();
        assert_eq!(f.state, State::Playing);
        (f, idx)
    }

    fn load_attack(gd: &crate::gamedata::GameData, f: &GameFlow) -> (Scene, ScriptRuntime) {
        let stem = f.mission.clone().unwrap();
        let team = f.team_for_load(&stem);
        let mut scene = Scene::load_with_team(gd, &stem, team.as_deref()).unwrap();
        f.apply_campaign_to_scene(&mut scene);
        let mut rt = ScriptRuntime::load(gd, &scene).unwrap().unwrap();
        f.link_script(&mut rt);
        rt.start(&scene);
        (scene, rt)
    }

    /// B1: Str01–Str03 (attack missions, type 1) are won with coats of arms: `WinBlazon` →
    /// `FUN_004e3220(1)` once campaign value 3 reaches the mission's goal (`0x5795c0`), never by
    /// `CheckVictoryCondition` (always 0). The victory feeds the campaign through the usual
    /// `FUN_004e3260` tally (recruits, +1000, coats back to 0, strategic level +0x60).
    #[test]
    fn strategic_attacks_are_won_with_coats_of_arms() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        for (id, stem) in [("AA", "Str01_Lin_EC"), ("AB", "Str02_Der_MP"), ("AC", "Str03_Yor_MK")] {
            let (mut f, idx) = attack_flow(&gd, id);
            assert_eq!(f.mission.as_deref(), Some(stem));
            let m = f.campaign.as_ref().unwrap().missions[idx].clone();
            assert_eq!(m.kind, MissionType::Attack);
            let (mut scene, mut rt) = load_attack(&gd, &f);
            // The script alone never ends the mission.
            for t in 1..=25 * 30 {
                scene.step(t);
                let _ = scene.drain_action_events();
                while rt.tick <= t {
                    rt.tick(&mut scene);
                }
            }
            assert_eq!(rt.outcome(), None, "{stem}: CheckVictoryCondition ended the attack");
            assert!(!f.check_blazon_victory(&mut rt, &scene));
            // The script's own coats may already be counted; start from none won.
            rt.host.blazons.clear();
            f.check_blazon_victory(&mut rt, &scene);
            let shields = level_shields(&scene, &rt);
            let total: i32 = shields.iter().map(|&(_, v)| i32::from(v)).sum();
            assert!(total >= i32::from(m.strategy.reserve), "{stem}: the level cannot win its {} reserve coats", m.strategy.reserve);
            let need = i32::from(m.strategy.reserve);
            let mut won = 0;
            let mut ended = false;
            for &(e, v) in &shields {
                // `LoseBlazon` on a coat never won changes nothing.
                rt.host.blazons.insert(e, false);
                assert!(!f.check_blazon_victory(&mut rt, &scene));
                rt.host.blazons.insert(e, true);
                won += i32::from(v);
                let now = f.check_blazon_victory(&mut rt, &scene);
                assert_eq!(now, won >= need, "{stem}: {won}/{need} coats won");
                if now {
                    assert_eq!(rt.outcome(), Some(Outcome::Victory));
                    ended = true;
                    break;
                }
            }
            assert!(ended, "{stem}: no victory with every coat won");
            let level_before = f.campaign.as_ref().unwrap().level;
            f.finish_mission(&mut scene, Some(&mut rt), Outcome::Victory);
            assert_eq!(f.state, State::Outcome(Outcome::Victory));
            let stats = f.mission_stats.as_ref().unwrap();
            assert!(stats.mission_score >= crate::ui::stats::SCORE_MISSION_WIN_BONUS, "{stem}: +1000 for a won attack");
            let c = f.campaign.as_ref().unwrap();
            assert!(c.done.contains(id), "{stem}: victory not recorded");
            assert!(!c.defeated.contains(id));
            assert_eq!(c.blazons, 0, "{stem}: the attack's coats are spent (`FUN_00514730(0,0,0,1)`)");
            let lv = m.level_change[0];
            assert_eq!(c.level, if lv == 0xff { level_before } else { Some(lv) }, "{stem}: strategic level on victory");
            assert!(f.has_next());
        }
    }

    /// B1: below the goal the attack goes on; standalone (mission select) the map's share stands
    /// in for the coats the campaign would bring **[eng]**; LoseBlazon never takes a victory back.
    #[test]
    fn coats_of_arms_victory_needs_the_goal() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.save_sidecars = false;
        assert_eq!(f.start_mission("Str02_Der_MP", false), Command::Load("Str02_Der_MP".into()));
        f.briefing_closed();
        let scene = Scene::load(&gd, "Str02_Der_MP").unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        let shields = level_shields(&scene, &rt);
        let m = f.campaign.as_ref().unwrap().by_id("AB").unwrap().clone();
        assert_eq!(f.blazon_goal(0), Some((i32::from(m.strategy.goal), m.strategy.fillable())));
        let mut won = 0;
        for &(e, v) in &shields {
            if won + i32::from(v) >= i32::from(m.strategy.reserve) {
                break;
            }
            rt.host.blazons.insert(e, true);
            won += i32::from(v);
            assert!(!f.check_blazon_victory(&mut rt, &scene));
        }
        assert_eq!(rt.outcome(), None);
        // Losing one back, then winning the rest: the victory comes with the coat that reaches it.
        let (first, _) = shields[0];
        rt.host.blazons.insert(first, false);
        assert!(!f.check_blazon_victory(&mut rt, &scene));
        for &(e, _) in &shields {
            rt.host.blazons.insert(e, true);
        }
        assert!(f.check_blazon_victory(&mut rt, &scene));
        assert_eq!(rt.outcome(), Some(Outcome::Victory));
        rt.host.blazons.insert(first, false);
        assert!(!f.check_blazon_victory(&mut rt, &scene));
        assert_eq!(rt.outcome(), Some(Outcome::Victory));
        // Story / tactical missions never end on coats.
        f.start_mission("H01_Lin_VL", false);
        assert_eq!(f.blazon_goal(99), None);
    }

    /// B1: an attack is lost when the party is down (`FUN_004c6ef0` `0x4c72bd` → `FUN_004e3260`
    /// with `+0x4a50 == 0` → `+0x4a54`, result 3): a strategic loss (`FUN_00456540(0)`), the
    /// coats of arms gone, "Return to Sherwood" offered.
    #[test]
    fn strategic_attacks_are_lost_when_the_party_is_down() {
        let Some(gd) = crate::gamedata::test_game_data() else {
            return;
        };
        for (id, stem) in [("AA", "Str01_Lin_EC"), ("AB", "Str02_Der_MP"), ("AC", "Str03_Yor_MK")] {
            let (mut f, _) = attack_flow(&gd, id);
            let (mut scene, mut rt) = load_attack(&gd, &f);
            assert!(!party_down(&scene, Some(&rt)), "{stem}: party down at start");
            for hero in scene.actions.heroes.values_mut() {
                hero.health = 0;
            }
            assert!(party_down(&scene, Some(&rt)), "{stem}: party not down");
            assert!(!f.check_blazon_victory(&mut rt, &scene));
            f.finish_mission(&mut scene, Some(&mut rt), Outcome::Defeat);
            assert_eq!(f.state, State::Outcome(Outcome::Defeat));
            assert_eq!(f.mission_stats.as_ref().unwrap().new_men_recruited, 0);
            let c = f.campaign.as_ref().unwrap();
            assert!(c.defeated.contains(id), "{stem}: strategic loss not recorded");
            assert!(!c.done.contains(id));
            assert_eq!(c.blazons, 0, "{stem}: coats of arms kept after a lost attack");
            assert_eq!(f.outcome_choices(), vec![OutcomeChoice::Next, OutcomeChoice::Retry, OutcomeChoice::Menu]);
        }
    }

    /// Mission-select flow for the first playable mission of `kind` (campaign table loaded).
    fn kind_flow(gd: &crate::gamedata::GameData, kind: MissionType) -> GameFlow {
        let c = Campaign::load(gd, 1).unwrap();
        let file = c.missions.iter().find(|m| m.kind == kind && m.playable()).unwrap().file.clone();
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.save_sidecars = false;
        assert_eq!(f.start_mission(&file, false), Command::Load(file.clone()));
        f.briefing_closed();
        assert_eq!(f.state, State::Playing);
        f
    }

    /// `FUN_004e3220(1)` + level tick `0x4c6fbe`: a story victory asks "leave now?" instead of
    /// ending; "yes" (game message `0x2a` → `FUN_004e3260`) ends it as won.
    #[test]
    fn victory_asks_to_leave_and_yes_ends_as_won() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut f = kind_flow(&gd, MissionType::Story);
        assert!(f.victory_asks());
        let (mut scene, mut rt) = load_attack(&gd, &f);
        assert_eq!(f.mission_end(&scene, Some(&mut rt)), None);
        rt.host.outcome = Some(Outcome::Victory);
        assert_eq!(f.mission_end(&scene, Some(&mut rt)), None, "a victory must ask first");
        assert!(rt.host.victory.prompt, "the leave-now popup did not open");
        assert!(!rt.host.victory.leave_button);
        rt.host.victory.answer(true);
        assert_eq!(f.mission_end(&scene, Some(&mut rt)), Some(Outcome::Victory));
        f.finish_mission(&mut scene, Some(&mut rt), Outcome::Victory);
        assert_eq!(f.state, State::Outcome(Outcome::Victory));
    }

    /// "No" keeps playing with the HUD leave button (`0x5367de` re-enables `+0x27d0`); the button
    /// asks again, and any later end — here the party down — is still a won mission
    /// (`FUN_004e3260` sees `+0x4a50`).
    #[test]
    fn victory_no_keeps_playing_and_a_later_party_down_still_wins() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut f = kind_flow(&gd, MissionType::Story);
        let (mut scene, mut rt) = load_attack(&gd, &f);
        rt.host.outcome = Some(Outcome::Victory);
        assert_eq!(f.mission_end(&scene, Some(&mut rt)), None);
        rt.host.victory.answer(false);
        assert!(!rt.host.victory.prompt);
        assert!(rt.host.victory.leave_button, "no leave button after \"no\"");
        for t in 1..=25 * 5 {
            scene.step(t);
            let _ = scene.drain_action_events();
            while rt.tick <= t {
                rt.tick(&mut scene);
            }
            assert_eq!(f.mission_end(&scene, Some(&mut rt)), None, "the mission ended after \"no\"");
        }
        assert!(!rt.host.victory.prompt, "the question came back by itself");
        // The leave button opens the same question; "no" again.
        assert!(rt.host.victory.press_leave());
        assert!(rt.host.victory.prompt && !rt.host.victory.leave_button);
        rt.host.victory.answer(false);
        assert_eq!(f.mission_end(&scene, Some(&mut rt)), None);
        for hero in scene.actions.heroes.values_mut() {
            hero.health = 0;
        }
        assert!(party_down(&scene, Some(&rt)));
        assert_eq!(f.mission_end(&scene, Some(&mut rt)), Some(Outcome::Victory));
        f.finish_mission(&mut scene, Some(&mut rt), Outcome::Victory);
        assert_eq!(f.state, State::Outcome(Outcome::Victory));
    }

    /// Ambush (3) and tactical (6) missions: `FUN_004e3220(0)` (`0x4c7215..0x4c7243`) asks nothing
    /// and only enables the leave button (`FUN_0050eca0(1)`); the mission goes on until the player
    /// leaves with it (or another end comes, here the script returning 2).
    #[test]
    fn ambush_and_tactical_victories_enable_the_leave_button_without_asking() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        for kind in [MissionType::Ambush, MissionType::Tactical] {
            let mut f = kind_flow(&gd, kind);
            assert!(!f.victory_asks(), "{kind:?}");
            let (scene, mut rt) = load_attack(&gd, &f);
            rt.host.outcome = Some(Outcome::Victory);
            assert_eq!(f.mission_end(&scene, Some(&mut rt)), None, "{kind:?}: ended at once");
            assert!(!rt.host.victory.prompt, "{kind:?}: asked");
            assert!(rt.host.victory.leave_button, "{kind:?}: no leave button");
            // Script result 2 after the flag: `FUN_004e3260` → won.
            rt.host.victory.end = true;
            assert_eq!(f.mission_end(&scene, Some(&mut rt)), Some(Outcome::Victory));
            rt.host.victory.end = false;
            assert!(rt.host.victory.press_leave());
            rt.host.victory.answer(true);
            assert_eq!(f.mission_end(&scene, Some(&mut rt)), Some(Outcome::Victory), "{kind:?}");
        }
    }

    /// A defeat before any victory still ends at once, and the victory gate survives a save.
    #[test]
    fn defeat_ends_at_once_and_the_victory_gate_is_saved() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut f = kind_flow(&gd, MissionType::Story);
        let (scene, mut rt) = load_attack(&gd, &f);
        rt.host.outcome = Some(Outcome::Defeat);
        assert_eq!(f.mission_end(&scene, Some(&mut rt)), Some(Outcome::Defeat));
        let mut g = crate::script::host::VictoryGate::default();
        g.reach(true);
        g.open_pending(false);
        g.answer(false);
        let mut w = crate::save::codec::BinWriter::new();
        g.serialize(&mut w);
        let bytes = w.into_bytes();
        let mut r = crate::save::codec::BinReader::new(&bytes);
        assert_eq!(crate::script::host::VictoryGate::restore(&mut r).unwrap(), g);
    }

    /// Review R44: a captured merry man leaves the band at the end of the mission; his comrade of the
    /// same profile must still get his own wounds, arrows and experience, and a member who set out
    /// wounded and was healed on the way comes back ready.
    #[test]
    fn mission_end_state_survives_a_captured_comrade_of_the_same_profile() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.band = vec![c.new_member(0), c.new_member(7), c.new_member(7), c.new_member(7)];
        c.band[0].health = 40;
        c.band[0].state = crate::campaign::MemberState::Wounded;
        c.band[3].exp = [77, 77]; // stays in Sherwood
        c.team = vec![0, 1, 2];
        let team = c.team_rhs();
        let (stem, mut scene) = ["H07_Not_MK", "H02_Not_EC", "H03_Der_MK", "H05_Lin_EC", "H09_Not_VL", "H12_Not_MP"]
            .into_iter()
            .map(|m| (m, Scene::load_with_team(&gd, m, Some(&team)).unwrap()))
            .find(|(_, s)| s.campaign_heroes().len() == 3)
            .expect("a mission with three starts");
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        f.mission = Some(stem.into());
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        f.link_script(&mut rt);
        f.apply_campaign_to_scene(&mut scene);
        let robin = scene.campaign_heroes().into_iter().find(|&h| scene.sprites[h].label.starts_with("Robin")).unwrap();
        let men: Vec<usize> = scene.campaign_heroes().into_iter().filter(|&h| h != robin).collect();
        rt.host.world.entities.iter_mut().find(|e| e.sprite == Some(men[0])).unwrap().tied = true;
        for (h, health, level) in [(robin, 100, 9), (men[0], 10, 11), (men[1], 70, 22)] {
            scene.actions.heroes.get_mut(&h).unwrap().health = health;
            scene.actions.experience.get_mut(&h).unwrap().level = [level, 0];
        }
        f.absorb_script(&mut rt, &scene);
        let c = f.campaign.as_ref().unwrap();
        let got: Vec<_> = c.band.iter().map(|m| (m.profile, m.health, m.exp[0], m.state)).collect();
        use crate::campaign::MemberState::{Ready, Wounded};
        assert_eq!(got, [(0, 100, 9, Ready), (7, 70, 22, Wounded), (7, 100, 77, Ready)]);
        assert_eq!(c.lost.len(), 1);
        assert_eq!(c.lost[0].exp[0], 11);
    }

    /// Review R44: merry men swapped for coats of arms leave the camp as well, so the ones who stay
    /// keep their own arrows; the jobs listed in the report follow the shifted band indices; and the
    /// camp script's team check (#170) knows the chosen mission's required actions.
    #[test]
    fn swapped_merry_men_leave_the_camp_and_the_others_keep_their_place() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;
        c.done.extend(["HA", "SA", "EZ", "HB", "SB", "HC", "SC", "HD", "HE", "SD", "HF"].map(String::from));
        c.level = Some(3);
        c.refresh();
        let s = c.active_strategic().expect("a defence at level 3");
        c.missions[s].strategy.men_per_coat = 1;
        c.band = vec![c.new_member(0), c.new_member(7), c.new_member(7), c.new_member(8)];
        c.band[1].ammo = Some([1, 1, 1]);
        c.band[2].ammo = Some([2, 2, 2]);
        c.auto_assigned = vec![(1, crate::campaign::ProductionKind::Arrows), (3, crate::campaign::ProductionKind::Herbs)];
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        f.mission = Some(HQ_FILE.into());
        let team = f.team_for_load(HQ_FILE).unwrap();
        let mut scene = Scene::load_with_team(&gd, HQ_FILE, Some(&team)).unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        f.link_script(&mut rt);
        f.apply_campaign_to_scene(&mut scene);
        assert_eq!(scene.campaign_heroes().len(), 4);
        assert!(f.campaign.as_mut().unwrap().begin_send_men(s));
        f.state = State::TeamSelect;
        f.campaign.as_mut().unwrap().team = vec![1];
        f.team_send_from_camp(&mut rt, &mut scene);
        assert_eq!(f.campaign.as_ref().unwrap().band.len(), 3);
        assert_eq!(scene.campaign_heroes().len(), 3, "he left the camp");
        assert_eq!(f.campaign.as_ref().unwrap().auto_assigned, [(2, crate::campaign::ProductionKind::Herbs)]);

        let c = f.campaign.as_mut().unwrap();
        let mut m = c.missions[0].clone();
        (m.id, m.required_skills) = ("ZZ".into(), vec![23]);
        c.missions.push(m);
        c.chosen = Some("ZZ".into());
        f.relink_hq(&mut rt);
        assert_eq!(rt.host.hq.required_skills, [23]);

        f.absorb_script(&mut rt, &scene);
        assert_eq!(f.campaign.as_ref().unwrap().band[1].ammo, Some([2, 2, 2]), "the one who stayed keeps his arrows");
    }

    /// Round 44 playtest: "the team screen only shows Robin and Merry Men" while the camp showed
    /// Little John, Will and Marian. Sherwood loaded with no team, so its 39 start points got the
    /// viewer's default heroes; Game.exe puts the whole gang there and nobody else (`FUN_00455650`,
    /// `FUN_00453e60`). Leaving the camp then hands out jobs to who stays (option, default on).
    #[test]
    fn sherwood_holds_the_band_and_leaving_it_hands_out_jobs() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.band = vec![c.new_member(0), c.new_member(4), c.new_member(7), c.new_member(7)];
        c.band[3].health = 50;
        c.band[3].state = crate::campaign::MemberState::Wounded;
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        let team = f.team_for_load(HQ_FILE).expect("the band goes to Sherwood");
        assert_eq!(team, ["RobinHood", "Stuteley", "MerryManA", "MerryManA"]);
        let scene = Scene::load_with_team(&gd, HQ_FILE, Some(&team)).unwrap();
        let mut camp: Vec<u32> =
            scene.campaign_heroes().iter().filter_map(|&h| crate::campaign::pc_index(&scene.sprites[h].label)).collect();
        camp.sort_unstable();
        assert_eq!(camp, [0, 4, 7, 7], "the camp shows the band and nobody else");
        for on in [true, false] {
            let c = f.campaign.as_mut().unwrap();
            for sec in &mut c.production {
                sec.workers.clear();
            }
            c.auto_jobs = on;
            c.current = Some("HQ".into());
            let i = c.missions.iter().position(|m| m.playable()).unwrap();
            c.chosen = Some(c.missions[i].id.clone());
            c.team = vec![0];
            assert_eq!(c.advance(), crate::campaign::Destination::Mission(i));
            if on {
                assert_eq!(c.member_production_zone(3), Some(crate::campaign::ProductionKind::Healing));
                assert!(c.member_production_zone(1).is_some() && c.member_production_zone(2).is_some());
                assert_eq!(c.member_production_zone(0), None, "the team is away");
                assert_eq!(c.auto_assigned.len(), 3);
            } else {
                assert!(c.auto_assigned.is_empty() && (0..4).all(|b| c.member_production_zone(b).is_none()));
            }
        }
    }

    /// Sherwood deployment team (#163/#164/#165/#166/#170, `0x579210` / `0x579280` -> `0x455400` /
    /// `0x4555f0`): with two merry men of the same profile, walking both into `Zone_de_deployement`
    /// keeps both on the team, walking one out drops only that member, and the campaign save, team
    /// screen and Send all keep the individual member.
    #[test]
    fn sherwood_deployment_team_tracks_same_profile_members_individually() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut c = Campaign::load(&gd, 1).unwrap();
        c.random_appearance = false;
        c.current = Some("HQ".into());
        c.band = vec![c.new_member(0), c.new_member(7), c.new_member(7)];
        c.band[1].exp = [10, 10];
        c.band[2].exp = [45, 30];
        let mut mission = c.missions[0].clone();
        mission.id = "ZZ".into();
        mission.pcs = vec![0];
        mission.required_skills.clear();
        mission.deployment_count = 5;
        c.missions.push(mission);
        c.chosen = Some("ZZ".into());
        c.prepare = false;
        c.team.clear();

        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.save_sidecars = false;
        f.mission = Some(HQ_FILE.into());
        f.state = State::Playing;

        let team = f.team_for_load(HQ_FILE).unwrap();
        let mut scene = Scene::load_with_team(&gd, HQ_FILE, Some(&team)).unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().unwrap();
        f.link_script(&mut rt);
        f.apply_campaign_to_scene(&mut scene);
        let step = |rt: &mut ScriptRuntime, scene: &mut Scene, t: u64| {
            rt.step_scene(scene, t);
            rt.tick(scene);
        };
        // Prime initial zone occupancy so only subsequent walks trigger EnterZone / ExitZone.
        step(&mut rt, &mut scene, 1);

        let heroes = scene.campaign_heroes();
        assert_eq!(heroes.len(), 3);
        let (robin, man1, man2) = (heroes[0], heroes[1], heroes[2]);
        let ent_of = |rt: &ScriptRuntime, sp: usize| rt.host.world.entity_of_sprite(sp).unwrap();
        let (e1, e2) = (ent_of(&rt, man1), ent_of(&rt, man2));

        let zone = rt
            .host
            .world
            .locations
            .iter()
            .find(|l| l.name().is_some_and(|n| n.starts_with("Zone_de_deployement")))
            .expect("Sherwood deployment zone");
        let inside = zone.pos;
        let outside = (inside.0 + 400.0, inside.1 + 400.0);
        assert!(zone.contains(inside) && !zone.contains(outside));
        let place = |scene: &mut Scene, sp: usize, p: (f32, f32)| {
            if let Some(m) = scene.sprites[sp].motion.as_deref_mut() {
                (m.pos, m.path, m.next) = (p, Vec::new(), 0);
            }
            scene.sprites[sp].pos = (p.0 as i32, p.1 as i32);
        };
        for h in [robin, man1, man2] {
            place(&mut scene, h, outside);
        }
        step(&mut rt, &mut scene, 2);
        rt.host.hq.team.clear();

        // Both same-profile merry men walk into the deployment zone.
        place(&mut scene, man1, inside);
        step(&mut rt, &mut scene, 3);
        place(&mut scene, man2, inside);
        step(&mut rt, &mut scene, 4);
        assert_eq!(rt.host.hq.team, [1, 2], "both merry men added individually");
        assert_eq!(rt.host.call_native_for_test(163, &[]), 2);
        let h0 = rt.host.call_native_for_test(164, &[0]) as u32;
        let h1 = rt.host.call_native_for_test(164, &[1]) as u32;
        assert_eq!(h0, crate::script::world::handle(crate::script::world::tag::ACTOR, e1));
        assert_eq!(h1, crate::script::world::handle(crate::script::world::tag::ACTOR, e2));

        // Across an Hourglass (`CheckDeploymentZone`) neither merry man is evicted.
        for t in 5..=30 {
            step(&mut rt, &mut scene, t);
        }
        assert_eq!(rt.host.hq.team, [1, 2], "CheckDeploymentZone recognises both merry men");

        // Walking the first merry man out removes only him; the second stays.
        place(&mut scene, man1, outside);
        step(&mut rt, &mut scene, 31);
        assert_eq!(rt.host.hq.team, [2], "only the exiting merry man was removed");
        assert_eq!(rt.host.call_native_for_test(163, &[]), 1);
        let remaining = rt.host.call_native_for_test(164, &[0]) as u32;
        assert_eq!(remaining, crate::script::world::handle(crate::script::world::tag::ACTOR, e2));

        // Robin enters: team is valid and absorbing keeps band member 2 (not 1).
        place(&mut scene, robin, inside);
        step(&mut rt, &mut scene, 32);
        assert_eq!(rt.host.hq.team, [2, 0]);
        assert_ne!(rt.host.call_native_for_test(170, &[]), 0);
        f.absorb_script(&mut rt, &scene);
        assert_eq!(f.campaign.as_ref().unwrap().team, [2, 0]);

        // Campaign save round-trips band member 2 specifically (not member 1).
        let saved = crate::save::encode_campaign(&crate::save::CampaignProgress::from_campaign(f.campaign.as_ref().unwrap()));
        let mut reloaded = Campaign::load(&gd, 9).unwrap();
        crate::save::decode_campaign(&saved).unwrap().apply_to(&mut reloaded);
        assert_eq!(reloaded.team, [2, 0]);
        assert_eq!(reloaded.band[2].exp, [45, 30]);

        // Team screen toggles individual members independently and Send deploys band member 2.
        f.state = State::TeamSelect;
        f.team_toggle(1);
        f.relink_hq(&mut rt);
        assert_eq!(f.campaign.as_ref().unwrap().team, [2, 0, 1]);
        assert_eq!(rt.host.hq.team, [2, 0, 1]);
        f.team_toggle(1);
        f.relink_hq(&mut rt);
        assert_eq!(f.campaign.as_ref().unwrap().team, [2, 0]);
        assert_eq!(rt.host.hq.team, [2, 0]);
        assert!(f.team_send_ready());
        f.absorb_script(&mut rt, &scene);
        let cmd = f.team_send_from_camp(&mut rt, &mut scene);
        assert!(matches!(cmd, Command::Load(_)), "expected mission load, got {cmd:?}");
        assert_eq!(f.campaign.as_ref().unwrap().team, [2, 0]);
    }

    /// C5 (`Game.exe` `0x52a130`): the outcome debrief scroll picks the single `.red` string
    /// selected by `#28 SetMissionEndState` instead of joining every variant (which duplicated the
    /// paragraph on `S02_Lei_MP` and printed `"notused"` on other missions).
    #[test]
    fn outcome_text_picks_mission_end_state_without_duplicating_sb_victory() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();

        let sb_win = outcome_text_for(&sys, "S02_Lei_MP", Outcome::Victory, 0).unwrap();
        assert!(sb_win.contains("doesn't care much"), "{sb_win}");
        assert!(!sb_win.contains("doesn't much care"), "must not append draft [1]: {sb_win}");
        assert!(!sb_win.contains('\n'), "single paragraph expected: {sb_win}");

        let sb_loss0 = outcome_text_for(&sys, "S02_Lei_MP", Outcome::Defeat, 0).unwrap();
        let sb_loss1 = outcome_text_for(&sys, "S02_Lei_MP", Outcome::Defeat, 1).unwrap();
        assert_ne!(sb_loss0, sb_loss1);
        assert!(sb_loss0.contains("captured"), "{sb_loss0}");
        assert!(sb_loss1.contains("skills required"), "{sb_loss1}");

        // Missions with `"notused"` in slot 1 fall back cleanly to slot 0 and never print `"notused"`.
        let aa_win = outcome_text_for(&sys, "Str01_Lin_EC", Outcome::Victory, 1).unwrap();
        assert!(!aa_win.to_ascii_lowercase().contains("notused"), "{aa_win}");
    }

    /// C6: returning to Sherwood produces supplies/healing whenever stay-behind members had camp
    /// jobs (as `auto_jobs` assigns on departure since Round 44), and reports "Nothing" only when
    /// no worker was assigned when the team left (e.g. a mission started before Round 44).
    #[test]
    fn sherwood_production_runs_on_return_from_auto_assigned_departure() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut c = Campaign::load(&gd, 1).unwrap();
        // Match the user's campaign state after SB: 12-member band, auto_jobs on, departing HQ for EF.
        c.done.extend(["HA", "SA", "EZ", "EH", "SB"].map(String::from));
        c.current = Some("HQ".into());
        c.previous = Some("SB".into());
        c.band = vec![
            crate::campaign::Member::new(0),  // 0 Robin
            crate::campaign::Member::new(9),  // 1 MerryManC
            crate::campaign::Member::new(9),  // 2 MerryManC
            crate::campaign::Member::new(8),  // 3 MerryManB
            crate::campaign::Member::new(4),  // 4 Stuteley
            crate::campaign::Member::new(7),  // 5 MerryManA
            crate::campaign::Member::new(8),  // 6 MerryManB
            crate::campaign::Member::new(7),  // 7 MerryManA (wounded 90 HP)
            crate::campaign::Member::new(7),  // 8 MerryManA
            crate::campaign::Member::new(9),  // 9 MerryManC
            crate::campaign::Member::new(5),  // 10 WillScarlet
            crate::campaign::Member::new(7),  // 11 MerryManA
        ];
        c.band[7].health = 90;
        c.band[7].state = crate::campaign::MemberState::Wounded;
        c.auto_jobs = true;
        c.chosen = Some("EF".into());
        c.team = vec![5, 3, 10, 0, 6];

        // Leaving HQ for EF auto-assigns the 7 stay-behind members.
        assert!(matches!(c.advance(), Destination::Mission(_)));
        assert_eq!(c.auto_assigned.len(), 7);
        // Winning EF and returning to HQ runs production (effort 600).
        assert!(c.complete_file("Emb06_FoC_EC"));
        assert_eq!(c.advance(), Destination::Hq);
        assert!(c.production_report_ready, "returning from won EF must produce");
        let rep = c.production_report(6160, 63, 1328);
        assert!(!rep.is_empty());
        let lines = crate::ui::production_report::format_report_lines(&rep, &sys);
        assert!(!lines[0].contains("Nothing"), "expected produced items, got {lines:?}");
        assert_eq!(c.band[7].health, 100, "wounded member in infirmary must heal");
        assert!(lines.iter().any(|l| l.starts_with("Jobs given out when the team left:")));
    }
}
