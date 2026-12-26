//! Game state machine around the mission viewer. [`GameFlow`] is pure state (no SDL): it answers every input with
//! a [`Command`] the window loop (`main.rs`) carries out. The helpers here (texts, context cursor, defeat check,
//! screen drawing) are shared with the headless screenshot mode. State diagram: `notes/game-flow.md`.

use crate::actions::Order;
use crate::campaign::{Campaign, Destination, HQ_FILE, HqLink};
use crate::render::Camera;
use crate::scene::{Scene, SpriteKind};
use crate::script::ScriptRuntime;
use crate::script::host::Outcome;
use crate::formats::bfn::BitmapFont;
use crate::text::{TextSystem, block_height, mission_to_red_code};
use crate::ui::campaign_map::MapHit;
use crate::ui::hud::item_cursor;
use crate::ui::{CursorKind, Hud, MenuScreen, MenuSettings, RectI, Ui, UiAction};
use anyhow::{Context, Result};
use sdl3::render::{FRect, RenderTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Front-end menus (the [`crate::ui::Menu`] screen says which one).
    Menu,
    /// Mission loaded, its briefing on screen; the simulation waits.
    Briefing,
    Playing,
    Paused,
    Outcome(Outcome),
    CampaignMap,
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
    SaveToSlot(crate::save::SaveSlot),
    /// Load the mission's in-memory snapshot from a little earlier **[eng]**.
    Rewind,
    Unload,
    OpenMenu(MenuScreen),
    /// Play `Data/Cinematics/<name>.vid`, then call [`GameFlow::cinematic_done`] (also when it cannot play).
    PlayCinematic(String),
    ApplySettings(MenuSettings),
    /// Switch active player profile to `id` (reload settings, campaign, save slots).
    SelectProfile(u32),
    CreateProfile { name: String, difficulty: crate::ui::Difficulty },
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeChoice {
    /// Advance from the debrief scroll to the mission statistics scroll (`0x529e60` → `0x52a090`).
    Continue,
    /// Next campaign mission (victory in the campaign only).
    Next,
    Retry,
    Menu,
}

pub struct GameFlow {
    pub state: State,
    /// Mission loaded (`.rhm` stem).
    pub mission: Option<String>,
    /// Campaign progress (`None` when `profile.cpf` has no mission table).
    pub campaign: Option<Campaign>,
    pub in_campaign: bool,
    /// Mission highlighted on the campaign map (index into `Campaign::missions`), not yet confirmed.
    pub map_pick: Option<usize>,
    /// Message line of the map / team screens (e.g. string [301]).
    pub notice: Option<String>,
    /// Play the cinematics (`DAT_006c0685`, on by default; off for `--mission` / tests).
    pub cinematics: bool,
    /// The intro already played this session (at start-up, WinMain `0x40b0b0`).
    pub intro_seen: bool,
    pub cinematic: Option<String>,
    after_cinematic: Option<(State, Command)>,
    /// Campaign at the start of the current campaign mission; defeat and restart go back to it, keeping only the
    /// failure counter **[eng]**.
    mission_start: Option<Campaign>,
    /// The campaign changed since the window loop last saved `campaign.toml`.
    pub campaign_dirty: bool,
    /// The epilogue's show locked the user (see [`Self::outcome_ready`]).
    epilogue_locked: bool,
    /// Coats of arms (`WinBlazon`, #178) of the running mission already added to the campaign.
    blazons_taken: usize,
    /// Coats of arms at the last [`Self::check_blazon_victory`]: only a new `WinBlazon` checks the goal
    /// (`0x5795c0`).
    blazons_checked: usize,
    /// Mission relics (static `ZORG` bonus indices) already pushed onto `Campaign::relics`.
    relics_taken: Vec<usize>,
    /// Active page of [`State::Outcome`] (`Debrief` → `Stats`).
    pub outcome_page: OutcomePage,
    /// Debrief text index from script native #28 `SetMissionEndState` (`[level+0x4a58]`, `0x50fde4` / `0x50fe60` →
    /// `0x52a130`) [bin].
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
    /// Sherwood production not looked at yet. Game.exe only opens the report from the camp's `Production_Rapport`
    /// scroll (#239), so the campaign map offers it instead **[eng]**.
    pub report_unread: bool,
    /// One-line message for the camp (shown as a toast by the window loop) **[eng]**.
    pub camp_notice: Option<String>,
    /// First visible portrait row of the team screen's scrolling grid **[eng]**.
    pub team_scroll: usize,
    /// Band indices of the merry men the last "Send" swapped for coats of arms.
    sent_men: Vec<usize>,
}

/// Longest the epilogue runs when its script never locks the user (5 minutes of game time).
pub const EPILOGUE_MAX_TICKS: u64 = 25 * 300;

/// Pair SCOT sprites in scene order. Only eligible heroes consume a same-profile member.
/// Camp uses band order, missions give the deployed team priority.
fn member_pairs(c: &Campaign, scene: &Scene, camp: bool, eligible: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut used = Vec::new();
    // In Sherwood by the start point; a save from before the band had places by band order.
    if camp && c.band.iter().any(|m| m.camp_spot.is_some()) {
        return scene.campaign_heroes().into_iter().filter(|&h| eligible(h)).filter_map(|h| {
            let spot = scene.start_point_of(h)?;
            Some((h, c.band.iter().position(|m| m.camp_spot == Some(spot))?))
        }).collect();
    }
    let lookup = if camp { Campaign::hq_member_for_hero } else { Campaign::member_for_hero };
    scene.campaign_heroes().into_iter().filter_map(|h| {
        if !eligible(h) {
            return None;
        }
        let profile = crate::campaign::pc_index(&scene.sprites[h].label)?;
        let b = lookup(c, profile, &used)?;
        used.push(b);
        Some((h, b))
    }).collect()
}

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

    /// The intro plays before the main menu (WinMain `0x40b0b0`).
    pub fn startup(&mut self) -> Command {
        self.intro_seen = true;
        self.with_cinematic("Intro", Command::None)
    }

    fn with_cinematic(&mut self, name: &str, then: Command) -> Command {
        if !self.cinematics {
            return then;
        }
        self.after_cinematic = Some((self.state, then));
        self.state = State::Cinematic;
        self.cinematic = Some(name.to_string());
        Command::PlayCinematic(name.to_string())
    }

    /// Play a cinematic from [`MenuScreen::Movies`] and return there (`RHMenuMovies` `0x5372e0` / `0x537370`).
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

    /// Seed the campaign score / play time from the player profile, so a new session does not regress the stored
    /// totals.
    pub fn seed_campaign_totals(&mut self, score: i32, duration_secs: u32) {
        self.campaign_total_score = score.max(0);
        self.campaign_total_duration_secs = duration_secs;
    }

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

    pub fn in_epilogue(&self) -> bool {
        self.in_campaign
            && self
                .mission
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case(crate::campaign::OUTRO_FILE))
    }

    /// Whether a script outcome may end the mission now. The epilogue's `CheckVictoryCondition` answers 1 on its
    /// first poll, while its show runs with the user locked, so victory waits for the lock or
    /// [`EPILOGUE_MAX_TICKS`] **[eng]**.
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

    pub fn in_hq(&self) -> bool {
        self.mission
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case(HQ_FILE))
    }

    /// Team for loading `stem`: the campaign team on the campaign's current mission, the whole band in the HQ. The
    /// original puts exactly the gang on the SCOT start points (`FUN_00455650`, `0x454290..`) [bin].
    pub fn team_for_load(&self, stem: &str) -> Option<Vec<String>> {
        let c = self.campaign.as_ref().filter(|_| self.in_campaign)?;
        if stem.eq_ignore_ascii_case(HQ_FILE) {
            return Some(c.placed_band());
        }
        let cur = c.current.as_deref().and_then(|id| c.by_id(id))?;
        (cur.file.eq_ignore_ascii_case(stem) && cur.playable() && !c.team.is_empty())
            .then(|| c.placed_team(cur))
    }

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
                for b in c.team.clone() {
                    c.band[b].camp_spot = None;
                }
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
                    c.place_band();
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
                // The original builds the map only while `game+0x54` is set (HUD "Select mission" `0x50e880`,
                // settled defence `0x514730`) [bin] and never forces the production report [bin]; the engine
                // offers it from the map [eng].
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

    /// Campaign map click: markers select, "Select team" / "Return" confirm, coat-of-arms buttons act on the
    /// campaign (`0x534770`).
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

    /// Confirm the highlighted mission. `prepare` = "Select team" (flag +0x57 = 1); else back to camp with it
    /// chosen.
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

    /// In the HQ: open the campaign map (a chosen mission goes back on offer) or the team screen.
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

    pub fn team_scroll_by(&mut self, rows: i32) {
        if self.state == State::TeamSelect {
            self.team_scroll = self.team_scroll.saturating_add_signed(rows as isize);
        }
    }

    /// "Send" enabled: [`Campaign::team_complete`], or the merry men to swap for coats of arms.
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

    /// [`Self::team_send`] with the camp running: swapped merry men left the band (`0x455a70`), so their
    /// characters leave the camp too, else heroes no longer pair with the band **[eng]**.
    pub fn team_send_from_camp(&mut self, rt: &mut ScriptRuntime, scene: &mut Scene) -> Command {
        let pairs = self.campaign.as_ref().filter(|c| c.sending_men)
            .map(|c| member_pairs(c, scene, true, |_| true)).unwrap_or_default();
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
                rt.host.hq.band_spots = c.band.iter().map(|m| m.camp_spot).collect();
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

    /// The map's production-report button: `Some(unread)` in the camp.
    pub fn report_button(&self) -> Option<bool> {
        (self.in_hq() && self.campaign.is_some()).then_some(self.report_unread)
    }

    /// Production report modal (`0x57b160` #239 → `0x5a1c30`).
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

    pub fn close_production_report(&mut self) {
        if self.state == State::ProductionReport {
            self.state = self.production_report_return;
        }
    }

    /// Apply band health and slot ammunition to the deployed heroes (`0x49d5e0`, `0x49f520`) [bin]. In Sherwood
    /// only the carried slot: what a hero brought back is at the reserve piles [bin `0x580430`; inf inventory
    /// persists with the PC].
    pub fn apply_campaign_to_scene(&self, scene: &mut Scene) {
        let Some(c) = self.campaign.as_ref().filter(|_| self.in_campaign) else {
            return;
        };
        let in_hq = self.in_hq();
        // TOTO PCs have their own member objects (0x4a0f10).
        for (h, b) in member_pairs(c, scene, in_hq, |_| true) {
            let m = &c.band[b];
            if let Some(hero) = scene.actions.heroes.get_mut(&h) {
                if !in_hq {
                    hero.health = i32::from(m.health).clamp(1, i32::from(hero.max_health));
                }
                if let Some(ammo) = m.ammo {
                    hero.ammo = ammo;
                } else if let Some(st) = hero.stats.as_ref() {
                    hero.ammo = st.ammo.map(|a| crate::campaign::max_slot_ammo(a, c.difficulty));
                }
            }
            // The PC's experience object (`+0x1c4`) is its band member (`0x55bc90`) [bin].
            if !in_hq {
                scene.actions.experience.insert(h, m.experience());
            }
        }
        // A named TOTO PC has the experience of the band member it is built on [bin].
        for (h, b) in self.toto_shared_members(scene) {
            scene.actions.experience.insert(h, c.band[b].experience());
        }
    }

    /// Every merry man of the mission bears the name of his band member (`member+0x2c`), one from outside the band
    /// a free one (`0x4a0f10` → `0x55bf00`) [bin].
    pub fn name_heroes(&self, scene: &mut Scene) {
        let campaign = self.campaign.as_ref().filter(|_| self.in_campaign);
        let mut taken = campaign.map_or_else(Vec::new, Campaign::names);
        if let Some(c) = campaign {
            for (h, b) in member_pairs(c, scene, self.in_hq(), |_| true) {
                if let Some(hero) = scene.actions.heroes.get_mut(&h) {
                    hero.name = c.band[b].name;
                }
            }
        }
        taken.extend(scene.actions.heroes.values().filter_map(|h| h.name));
        let seed = campaign.map_or_else(|| std::process::id(), Campaign::rng_state);
        let mut heroes: Vec<usize> = scene.actions.heroes.keys().copied().collect();
        heroes.sort_unstable();
        for h in heroes {
            if !scene.named_hero(h)
                && let Some(hero) = scene.actions.heroes.get_mut(&h).filter(|x| x.name.is_none())
            {
                let name = crate::campaign::random_name(seed.wrapping_add(h as u32 * 7919), &taken);
                taken.push(name);
                hero.name = Some(name);
            }
        }
    }

    /// Named TOTO PCs (profile flag `+0x35`) whose profile already has a band member are built on that member and
    /// heal it to 100 (`FUN_004a0f10`, `0x4a1053` / `0x4a1079`) [bin]. `(sprite, band index)`. Members paired with
    /// a deployed SCOT hero are skipped [eng], lost members (`+0x128`) are not looked up.
    pub fn toto_shared_members(&self, scene: &Scene) -> Vec<(usize, usize)> {
        let Some(c) = self.campaign.as_ref().filter(|_| self.in_campaign) else {
            return Vec::new();
        };
        let deployed = member_pairs(c, scene, false, |_| true);
        let mut toto: Vec<usize> = scene.actions.heroes.keys().copied().filter(|&h| scene.is_toto_pc(h)).collect();
        toto.sort_unstable();
        let mut out = Vec::new();
        for h in toto {
            let named = scene.actions.heroes[&h].stats.as_ref().is_some_and(|st| st.named);
            let Some(p) = crate::campaign::pc_index(&scene.sprites[h].label).filter(|_| named) else { continue };
            if let Some(b) = (0..c.band.len()).find(|&b| c.band[b].profile == p) {
                if !deployed.iter().any(|&(_, member)| member == b) && !out.iter().any(|&(_, ob)| ob == b) {
                    out.push((h, b));
                }
            }
        }
        out
    }

    /// Fallen merry men and their replacements (`crate::reinforce`), after the mission's ticks up to `tick`.
    /// Returns whether somebody came.
    pub fn step_reinforcements(&mut self, scene: &mut Scene, mut rt: Option<&mut ScriptRuntime>, gd: &crate::gamedata::GameData, tick: u64) -> bool {
        if self.in_hq() || !self.in_campaign {
            return false;
        }
        let shared = self.toto_shared_members(scene);
        let Some(c) = self.campaign.as_mut() else { return false };
        let paired: Vec<usize> = member_pairs(c, scene, false, |_| true).into_iter().map(|(_, b)| b).collect();
        let mut deployed = c.team.clone();
        deployed.extend(paired.iter().copied().chain(shared.into_iter().map(|(_, b)| b)));
        crate::reinforce::note_deaths(c, &deployed, scene, rt.as_deref_mut());
        let came = crate::reinforce::arrivals(c, &deployed, scene, rt, gd, tick);
        for &(h, b) in &came {
            // Members pair with sprites in team order (`member_for_hero`): he comes after those already here.
            for b in paired.iter().copied().chain([b]) {
                if !c.team.contains(&b) {
                    c.team.push(b);
                }
            }
            let m = &c.band[b];
            scene.actions.experience.insert(h, m.experience());
            if let Some(hero) = scene.actions.heroes.get_mut(&h) {
                hero.name = m.name;
                hero.health = i32::from(m.health).clamp(1, i32::from(hero.max_health));
                if let Some(ammo) = m.ammo.or_else(|| hero.stats.as_ref().map(|st| st.ammo.map(|a| crate::campaign::max_slot_ammo(a, c.difficulty)))) {
                    hero.ammo = ammo;
                }
            }
        }
        !came.is_empty()
    }

    /// Heal the shared members (`0x4a1079`) once the mission is loaded [bin].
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
            // `0x50f8b4`: `sherwood.scb` `ProcessMessage(1001)` (`InitializeProductionZones`).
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
        h.hq.band_spots = l.band_spots;
        if self.state == State::TeamSelect || !c.team.is_empty() || h.hq.team.is_empty() || c.chosen.is_none() {
            h.hq.team = l.team;
        }
    }

    /// Take back the scripts' changes and the heroes' state, before the outcome is recorded or the HQ is left.
    pub fn absorb_script(&mut self, rt: &mut ScriptRuntime, scene: &Scene) {
        let shared = if self.in_hq() { Vec::new() } else { self.toto_shared_members(scene) };
        let Some(c) = self.campaign.as_mut().filter(|_| self.in_campaign) else {
            return;
        };
        // A shared TOTO PC leaves its end state on the member; before `absorb`, which may add members.
        for (h, b) in shared {
            if let Some(hero) = scene.actions.heroes.get(&h) {
                c.absorb_joined_pc(b, hero, scene.actions.experience.get(&h).copied());
            }
        }
        // Only deployed SCOT heroes pair with band members; TOTO PCs join through `AddPCToGang` below.
        // Dead merry men leave the band permanently (`0x493c8b` → `0x455b20`); surviving KO/tied PCs keep live HP.
        let heroes: Vec<(String, bool)> = scene
            .campaign_heroes()
            .into_iter()
            .filter_map(|h| {
                let e = hero_entity(rt, h)?;
                let dead = e.dead || scene.actions.heroes.get(&h).is_some_and(|a| a.health <= 0);
                Some((scene.sprites[h].label.clone(), dead))
            })
            .collect();
        // Spared vs killed enemy soldiers set the victory's recruits (`0x4e32bf..0x4e3330`): soldier type and
        // `Role::Guard`.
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
        // On the team screen its selection wins over the camp script's copy (#165 / #166) **[eng]**.
        let screen_team = (self.state == State::TeamSelect && link.in_hq).then(|| c.team.clone());
        let keep_team = screen_team.is_some();
        if !link.in_hq {
            // Before `absorb`, where a dead merry man leaves the band (`0x493c8b`) and pairing by profile would shift.
            use crate::campaign::MemberState::{Ready, Wounded};
            for (h, b) in member_pairs(c, scene, false, |h| scene.actions.heroes.contains_key(&h)) {
                let hero = &scene.actions.heroes[&h];
                let m = &mut c.band[b];
                m.ammo = Some(hero.ammo);
                m.health = hero.health.clamp(0, 100) as u8;
                m.state = if m.health < 100 { Wounded } else { Ready };
            }
            // The PC's experience belongs to the member (+0x1c4, 0x49fc80) [bin].
            let experience = &scene.actions.experience;
            for (h, b) in member_pairs(c, scene, false, |h| experience.contains_key(&h)) {
                c.band[b].set_experience(experience[&h]);
            }
        }
        let created = c.absorb(&link, &rt.host.campaign, money, &heroes);
        if let Some(team) = screen_team {
            c.team = team;
        }
        // A rescued TOTO PC brings its end state to the member `AddPCToGang` made, matched by profile **[eng]**.
        if !link.in_hq {
            let mut used = Vec::new();
            for h in scene.heroes().into_iter().filter(|&h| scene.is_toto_pc(h)) {
                let Some(p) = crate::campaign::pc_index(&scene.sprites[h].label) else { continue };
                let Some(&(_, b)) = created.iter().find(|&&(cp, b)| cp == p && !used.contains(&b)) else { continue };
                let Some(hero) = scene.actions.heroes.get(&h) else { continue };
                used.push(b);
                c.absorb_joined_pc(b, hero, scene.actions.experience.get(&h).copied());
            }
        }
        if link.in_hq {
            // Sync `#199`/`#200` production zone metadata and snapshot PCs standing in camp zones (`0x580520`).
            c.sync_production_zones(&rt.host.production);
            if !rt.host.production.is_empty() {
                // `0x580520` empties each sector's worker list before re-adding the PCs in its zone [bin].
                for b in 0..c.band.len() {
                    c.assign_production(b, None);
                }
                for (h, b) in member_pairs(c, scene, true, |_| true) {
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
            // Piles picked up from the reserve left `stock`; they ride on in the inventories.
            for (h, b) in member_pairs(c, scene, true, |h| scene.actions.heroes.contains_key(&h)) {
                c.band[b].ammo = Some(scene.actions.heroes[&h].ammo);
            }
        }
        c.survivors = survivors;
        // Coats of arms won in the level: `WinBlazon` #178 adds the bonus' `+0xae` to campaign value 3
        // (`0x5795c0`), `LoseBlazon` #179 takes it back [bin].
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
            band_spots: if link.in_hq { c.band.iter().map(|m| m.camp_spot).collect() } else { Vec::new() },
            required: link.required,
            required_skills: link.required_skills,
            profile_skills: link.profile_skills,
            ..Default::default()
        };
    }

    /// `(goal, value 3 now)` of an attack mission (type 1, Str01–Str03). Value 3 = campaign coats plus those won
    /// in the level. Outside the campaign the map's share stands in for the coats bought before **[eng]**.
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

    /// Attack missions are won with coats of arms, not `CheckVictoryCondition`: `WinBlazon` reaching the `+0x68`
    /// goal is a script victory (`0x5795c0` → `FUN_004e3220(1)`); `LoseBlazon` never takes it back [bin]. Call
    /// once per tick after the script tick.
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

    pub fn mission_kind(&self) -> Option<crate::campaign::MissionType> {
        let stem = self.mission.as_deref()?;
        let c = self.campaign.as_ref()?;
        c.missions.iter().find(|m| m.file.eq_ignore_ascii_case(stem)).map(|m| m.kind)
    }

    /// `show` of `FUN_004e3220`: false for ambush (type 3) and tactical (6) missions (`0x4c7215..0x4c7243`) [bin].
    pub fn victory_asks(&self) -> bool {
        !matches!(
            self.mission_kind(),
            Some(crate::campaign::MissionType::Ambush | crate::campaign::MissionType::Tactical)
        )
    }

    /// Whether the mission ends now; call once per frame with no popup open, after the script tick. Lost: script 2
    /// or party down before any victory. A victory runs `FUN_004e3220`
    /// ([`crate::script::host::VictoryGate::reach`]) and ends won on "leave now?" = yes, the leave button, a later
    /// script 2 or party down (`FUN_004e3260`) [bin]. The question waits until no hero is held. HQ and epilogue
    /// end at once **[eng]**.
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

    fn restore_mission_start(&mut self) {
        if let (Some(start), Some(c)) = (self.mission_start.as_ref(), self.campaign.as_mut()) {
            let failed = std::mem::take(&mut c.failed);
            *c = start.clone();
            c.failed = failed;
            self.campaign_dirty = true;
        }
    }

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

    /// `0` Easy, `1` Normal, `2` Hard; also in the defeat-rollback snapshot.
    pub fn set_campaign_difficulty(&mut self, difficulty: u8) {
        let diff = difficulty.min(2);
        if let Some(c) = self.campaign.as_mut() {
            c.difficulty = diff;
        }
        if let Some(s) = self.mission_start.as_mut() {
            s.difficulty = diff;
        }
    }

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

    pub fn save_loaded(&mut self, mission: String, in_campaign: bool, snapshot: Option<crate::save::campaign::MissionCampaign>) {
        self.blazons_taken = 0;
        self.blazons_checked = 0;
        self.relics_taken.clear();
        if in_campaign
            && let Some(mc) = snapshot
            && mc.mission.eq_ignore_ascii_case(&mission)
            && let Some(c) = self.campaign.as_mut()
        {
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
        // Without its campaign a save only counts when it is the current campaign mission, else it plays as a free
        // mission.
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

    pub fn load_failed(&mut self) -> Command {
        self.mission = None;
        self.state = State::Menu;
        Command::OpenMenu(MenuScreen::Main)
    }

    pub fn briefing_closed(&mut self) {
        if self.state == State::Briefing {
            self.state = State::Playing;
        }
    }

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
            // A lost attempt keeps only the failure counter and a strategic mission's defeat level.
            self.restore_mission_start();
        }
        if let Some(c) = self.campaign.as_mut() {
            match outcome {
                Outcome::Victory => c.complete_file(&m),
                Outcome::Defeat => c.fail_file(&m),
            };
        }
    }

    /// End of mission (`0x4e3333..0x4e3374` → `FUN_004a05a0`) [bin]: restore clover-saved heroes (health ≥ 50, KO
    /// flags cleared), absorb, enter [`State::Outcome`]. Returns the restored sprites.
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

    /// Debrief page → statistics page (`0x529e60` → `0x52a090`); `true` if the page changed.
    pub fn advance_outcome_page(&mut self) -> bool {
        if matches!(self.state, State::Outcome(_)) && self.outcome_page == OutcomePage::Debrief {
            self.outcome_page = OutcomePage::Stats;
            true
        } else {
            false
        }
    }

    /// A lost strategic attack: settles on defeat and can return to Sherwood.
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

    /// The outcome screen offers "Next mission" / "Return to Sherwood".
    pub fn has_next(&self) -> bool {
        (self.state == State::Outcome(Outcome::Victory)
            && self.in_campaign
            && self.campaign.as_ref().is_some_and(|c| !c.over()))
            || self.defeated_strategic_attack()
    }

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

    pub fn campaign_snapshot(&self) -> Option<crate::save::campaign::MissionCampaign> {
        let c = self.campaign.as_ref().filter(|_| self.in_campaign)?;
        Some(crate::save::campaign::MissionCampaign {
            mission: self.mission.clone()?,
            start: self.mission_start.as_ref().map(crate::save::CampaignProgress::from_campaign),
            live: crate::save::CampaignProgress::from_campaign(c),
        })
    }

    /// Answer a HUD/menu action; scene-level ones are the caller's and give [`Command::None`].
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
                Command::LoadSave(*slot)
            }
            (State::Playing | State::Paused, UiAction::SaveSlot(slot)) => {
                Command::SaveToSlot(*slot)
            }
            (State::Playing, UiAction::Rewind) => Command::Rewind,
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
    "Sherwood: new supplies! Read the production report on the map (top right, or M).";

/// PC bark when a clover-saved hero recovers (`0x4a05c8`: `vfunc+0x104(0x13, 0, 0xff)`, `*_E19_V00.wav`) [bin].
pub const PC_BARK_CLOVER_LUCKY: usize = 0x13;

/// HUD notice when a clover saves a hero. The original has no such string, only portrait `BTTN 0x0a5` and bark E19
/// [bin] / [eng].
pub fn clover_saved_message(hero_name: &str) -> String {
    if hero_name.is_empty() {
        "Saved by a four-leaved clover!".to_string()
    } else {
        format!("{hero_name} was saved by a four-leaved clover!")
    }
}

/// Mission title, subtitle, briefing body. The `.red` title `TEXT` is `[name, subtitle, paragraph]`; when the last
/// two are `NOTUSED`, the briefing is the first dialog and the objectives.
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

/// The `.red` victory / defeat text for `end_state` (`0x52a130`) [bin]; else the first usable string.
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

/// Script entity of hero sprite `h`. Coats of arms won in the level, each the bonus' `+0xae` (else 1) [bin].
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

/// Non-script mission defeat (`FUN_004c6ef0` `0x4c728a..0x4c73b7`) **[bin]**:
/// 1. Any active named hero (`vfunc+0xf8` = `profile+0x35`) died without clovers (`RHPC::OnDie` `0x493c10` → msg
///    `0x14` → `0x4dc91d` sets `game+0x4a40`, checked at `0x4c72fd`).
/// 2. Any civilian (`type & 0x1f == 4`) not laid out dead (`+0x490 == 0`) died (`0x4c7331..0x4c73b7`).
/// 3. No active PC (`+0x4e8 != 0`) is free (`+0x5e8 == 0`, [`hero_held`]) (`0x4c728a..0x4c72f8`). The check reads
///    no tied state: a tied hero would still be free [bin] (no shipped path ties one).
pub fn party_down(scene: &Scene, script: Option<&ScriptRuntime>) -> bool {
    let Some(rt) = script else { return false };
    // `0x4c7331..0x4c73b7`: any non-placed-dead civilian killed loses the mission.
    let civilian_killed = scene.actions.npcs.iter().any(|(&s, npc)| {
        npc.is_civilian
            && !scene.placed_dead(s)
            && (npc.state == crate::actions::NpcState::Dead || npc.health <= 0)
    });
    if civilian_killed {
        return true;
    }
    let mut any_active = false;
    let mut any_free = false;
    for h in scene.heroes().into_iter().filter(|&h| scene.sprites[h].kind == SpriteKind::Hero) {
        let Some(e) = hero_entity(rt, h) else { continue };
        if !e.active || e.removed {
            continue;
        }
        any_active = true;
        let dead = e.dead || scene.actions.heroes.get(&h).is_some_and(|hero| hero.health <= 0);
        // `0x4c72fd` / `0x4dc91d`: a named hero's death (without clover save) immediately ends the mission.
        if dead && scene.named_hero(h) {
            return true;
        }
        let out = dead || hero_held(scene, h);
        if !out {
            any_free = true;
        }
    }
    any_active && !any_free
}

/// A standing guard menaces the downed hero (PC `+0x5e8`, set at `0x42adaf` entering (5, 0xd9), cleared at `0x434e7b`
/// leaving main state 5, whose only substate is 0xd9) [bin].
pub fn hero_held(scene: &Scene, h: usize) -> bool {
    scene.actions.heroes.get(&h).is_some_and(|x| x.down())
        && scene.ai.npcs.iter().any(|n| {
            n.sub == crate::ai::sub::MENACING_PC_IN_COMA && n.target == Some(h) && !scene.is_down(n.sprite)
        })
}

/// Body box around the feet, used only without the sprite bank **[eng]**.
const BODY_HALF_W: f32 = 14.0;
const BODY_ABOVE: f32 = 64.0;
const BODY_BELOW: f32 = 6.0;
const LYING_HALF_W: f32 = 32.0;
const LYING_ABOVE: f32 = 26.0;
const LYING_BELOW: f32 = 8.0;

/// Pick priority: standing hostiles and heroes, other standing NPCs, then bodies.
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

/// Whether map point `p` hits character `i`'s pixels: not the transparent key nor the shadow tint; shadows count
/// only for a blipped element (`FUN_005b9e30`) [bin].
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
    // No pixel bank: the frame rectangle, else the body box.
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

/// Characters the mouse finds. Somebody of no side whom no hero has seen yet offers nothing: the filters refuse a
/// blipped beggar or civilian (`0x470d00`, `0x48b1d4`) [bin]; an unseen enemy can still be attacked.
fn pickable_characters(scene: &Scene) -> impl Iterator<Item = usize> + '_ {
    scene
        .actions
        .heroes
        .keys()
        .chain(scene.actions.npcs.keys())
        .copied()
        .filter(|&i| !scene.actions.npcs.get(&i).is_some_and(|n| n.carried_by.is_some()))
        .filter(|&i| scene.sprites.get(i).is_some_and(|s| !s.hidden))
        .filter(|&i| !scene.is_blipped(i) || scene.is_hostile_npc(i))
}

/// Highest [`pick_tier`], then front-most, among the characters drawn at `p`.
fn character_hit(scene: &Scene, p: (f32, f32), tick: u64) -> Option<usize> {
    pickable_characters(scene)
        .filter(|&i| on_body(scene, i, p, tick))
        .max_by(|&a, &b| {
            let key = |i| (pick_tier(scene, i), scene.depth_at(i, tick));
            let ((ta, da), (tb, db)) = (key(a), key(b));
            ta.cmp(&tb).then(da.total_cmp(&db)).then(a.cmp(&b))
        })
}

/// Character under `p`: [`character_hit`], else zoomed out the nearest within [`near_pick`].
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

pub fn net_under(scene: &Scene, h: usize, p: (f32, f32), tick: u64) -> Option<usize> {
    scene.net_to_take(h, pick_character(scene, p, tick)?)
}

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - (a.0 + t * dx)).hypot(p.1 - (a.1 + t * dy))
}

/// Shared by the hover cursor and both immediate and planned right-click orders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MovePick {
    /// The zone of a patch ([`Scene::patch_at`]).
    Patch(usize),
    Door(usize),
    Landing(crate::scene::Crossing),
    Ground,
}

pub fn movement_pick(scene: &Scene, selected: &[usize], p: (f32, f32)) -> MovePick {
    let Some(&hero) = selected.first() else { return MovePick::Ground };
    if let Some(k) = scene.patch_at(p) {
        return MovePick::Patch(k);
    }
    // An actual door sector (0x4cc6a0, 0x4cc970 [bin]) beats a nearby jump or ladder.
    if let Some(li) = scene.door_at(p) {
        return MovePick::Door(li);
    }
    let landing = scene.group_crossing_at(selected, p);
    // [eng] A frameless passage can overlap a jump zone (Lincoln gate 1).
    // Prefer its threshold only from an adjoining area, and only closer than the landing.
    if let Some(nav) = &scene.nav
        && let Some(area) = scene.sprites[hero].motion.as_ref().and_then(|m| m.area)
    {
        let mut best = None;
        let mut distance = landing.map_or(12., |(_, end, _)| (p.0 - end.0).hypot(p.1 - end.1).min(12.));
        for &li in &nav.areas[area].links {
            let l = &nav.links[li];
            if l.kind != crate::nav::LinkKind::Door || !l.trigger_active || !nav.is_door_open_for_pc(li) {
                continue;
            }
            // What it passes under, such as the rock at the third crossroads, is meant itself.
            if landing.is_some() && nav.locate(p, None).is_some_and(|on| on != l.a.area && on != l.b.area) {
                continue;
            }
            let d = segment_distance(p, l.a.pos, l.b.pos);
            if d < distance && nav.door_of_link(li)
                .and_then(|i| scene.level.buildings.iter().flat_map(|b| &b.doors).nth(i))
                .is_some_and(|door| door.poly.is_empty())
            {
                best = Some(li);
                distance = d;
            }
        }
        if let Some(li) = best && (landing.is_some() || nav.in_jump_zone(p)) {
            return MovePick::Door(li);
        }
    }
    landing.map_or(MovePick::Ground, MovePick::Landing)
}

/// Zoomed out only, with nothing hit exactly at `p`: the nearest clickable thing within the minimum on-screen pick
/// size, characters first at equal distance **[eng]**.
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
            let d = body_distance(scene, i, p, tick);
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
        for b in bonuses.bonuses.iter().filter(|b| bonuses.is_pickable(b)) {
            if let Some(d) = near(b.sprite) {
                offer(d, 1, NearPick::Bonus(b.index));
            }
        }
        let targets = &scene.world.targets;
        for t in targets.targets.iter().filter(|t| t.active && (t.flags != 0 || targets.is_shootable(t.index))) {
            let d = match t.sprite {
                // Distance to the drawn frame, so a tall lever is found beside its edge; a 1×1 placeholder frame
                // is never offered **[eng]**.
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

/// Distance from `p` to the line from the feet of character `i` to his head.
fn body_distance(scene: &Scene, i: usize, p: (f32, f32), tick: u64) -> f32 {
    let feet = scene.feet_of(i);
    let head = scene.head_point(i, tick).unwrap_or((feet.0, feet.1 - crate::scene::HEAD_Z_STANDING));
    segment_distance(p, feet, head)
}

/// The character nearest to `p`, at most `within` px from it.
pub fn character_near(scene: &Scene, p: (f32, f32), within: f32, tick: u64) -> Option<usize> {
    pickable_characters(scene)
        .map(|i| (body_distance(scene, i, p, tick), i))
        .filter(|c| c.0 <= within)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|c| c.1)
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

/// Ctrl + right click: the first selected hero who can finish off the man at `p` **[eng, user choice]**; Game.exe
/// does it on the plain click (`0x48c177`).
pub fn finish_target(scene: &Scene, selected: &[usize], p: (f32, f32), tick: u64) -> Option<(usize, usize)> {
    let v = pick_npc(scene, p, tick)?;
    let h = selected.iter().copied().find(|&h| scene.can_order(h, Order::Finish, v).is_ok())?;
    Some((h, v))
}

/// Cursor at map point `p`: what a click would do for the selected heroes. HUD hits are the caller's.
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

/// `(shooter, target, stop)` when an armed bow hovers a character out of range **[eng]**.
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
    use CursorKind::*;
    // Armed ground and self orders fire on any map click (`main.rs::fire_armed_at`).
    if let Some(o) = armed
        && (o.targets_ground() || o.on_self())
    {
        let Some(h) = scene.armed_hero(selected, o) else {
            return Cancel;
        };
        let ok = if o.on_self() || o == Order::Shield {
            scene.can_order(h, o, if o.on_self() { h } else { usize::MAX }).is_ok()
        } else {
            scene.can_throw_at(h, o, p).is_ok()
        };
        let owns = (0..3).any(|k| scene.slot_order(h, k) == Some(o));
        // The mode jump table (0x4ddf50) sends food, whistle and stance activation to CUR 0x16.
        if owns && o.on_self() && o != Order::SetAle {
            return SelfAction;
        }
        if owns && o == Order::Shield {
            let small = scene.actions.heroes[&h].stats.as_ref()
                .is_some_and(|st| st.has_item(crate::actions::shield::ITEM_SHIELD_A));
            if hud.shield_aim.is_some_and(|(bearer, _)| bearer == h) {
                return ShieldAim { small };
            }
            return Shield { small, over_hero: pick_hero(scene, p, tick).is_some() };
        }
        return match (item_cursor(o).filter(|_| owns), ok) {
            (Some(_), _) => Item(o, ok),
            (None, true) if o.targets_ground() => Target,
            (None, true) => Interact,
            (None, false) => Cancel,
        };
    }
    if let Some(h) = pick_hero(scene, p, tick) {
        // Heal armed (item 16): any hero, the healer included (`FUN_004df550`, target pick mode 0x10).
        if armed == Some(Order::Heal)
            && let Some(healer) = scene.armed_hero(selected, Order::Heal)
        {
            return Item(Order::Heal, scene.can_order(healer, Order::Heal, h).is_ok());
        }
        // Little John with his hands cupped: a selected jumper climbs onto them (`0x490f10`).
        if scene.legup_rider_for(selected, h).is_some() {
            return Mount;
        }
        // Stuteley takes the net off a teammate like off anybody (`0x4b14a0`) on a plain click.
        if !modifier && selected.first().is_some_and(|&x| scene.net_to_take(x, h).is_some()) {
            return Interact;
        }
        // A knocked-out or netted teammate: wake / free them (`FUN_00483500`).
        if (scene.hero_down(h) || scene.hero_netted(h))
            && let Some(&lead) = selected.iter().find(|&&x| x != h)
        {
            return if scene.can_order(lead, Order::Revive, h).is_ok() {
                if scene.hero_down(h) { Revive } else { Interact }
            } else {
                Cancel
            };
        }
        let slot = hud
            .heroes
            .iter()
            .position(|x| x.sprite_idx == h)
            .unwrap_or(0)
            .min(4) as u8;
        return SelectHero(slot);
    }
    let lead = selected.first().copied();
    if let Some(v) = pick_npc(scene, p, tick) {
        let Some(h) = lead else {
            return Default;
        };
        if let Some(o) = armed {
            let h = scene.armed_hero(selected, o).unwrap_or(h);
            let ok = scene.can_order(h, o, v).is_ok();
            let in_range = scene.in_throw_range(h, o, scene.feet_of(v), Some(v));
            return match (o, ok) {
                _ if item_cursor(o).is_some() => Item(o, ok && in_range),
                // Out of bow range the hero walks up first **[eng]** (`shoot_walk_preview`).
                (Order::Shoot, true) if !scene.target_in_bow_range(h, v) => TargetWalk,
                (Order::Shoot, true) => Target,
                (Order::Shoot, false) => TargetRed,
                (_, true) => Knockout,
                (_, false) => AttackRed,
            };
        }
        if !modifier && scene.net_to_take(h, v).is_some() {
            return Interact;
        }
        let down = scene.actions.npcs.get(&v).is_some_and(|n| n.down());
        if !down && !modifier {
            // Beggar (`0x470f70`): cursor `0x67`, `0x68` with under 50 money [obs]; a held scroll does not count
            // here [obs].
            if let Some(can_pay) = scene.beggar_cursor(h, v) {
                return if can_pay {
                    GiveMoney
                } else {
                    GiveMoneyShort
                };
            }
            // An NPC holding a scroll: talk cursor `0xf8`, right click takes it (`0x48c380` / `0x48be40`) [obs].
            if scene.npc_scroll_for(h, v).is_some() {
                return Talk;
            }
        }
        return match scene.npc_context_order(h, v, modifier) {
            // `FUN_0048c380`: coins with a question mark over loot (`0x48c404`), the rope (`0x48c496`) [bin].
            Ok(order @ (Order::Tie | Order::Search | Order::Carry)) => match order {
                _ if scene.can_order(h, order, v).is_err() => Cancel,
                Order::Tie => Tie,
                Order::Search => TargetSkill,
                _ => Interact,
            },
            Ok(order @ (Order::Punch | Order::Sword)) => {
                if scene.can_order(h, order, v).is_ok() {
                    Attack
                } else {
                    AttackRed
                }
            }
            Ok(_) => Interact,
            Err(_) => Default,
        };
    }
    if let Some(order) = armed
        && let Some(ti) = scene.aim_target_at(order, p, tick)
    {
        // Green only in range (`0x4dd410` → `0x47b760`), else `CUR 0x113` and no shot [bin].
        let sprite = scene.world.targets.targets.get(ti).and_then(|t| t.sprite);
        let can_shoot = scene
            .armed_hero(selected, order)
            .zip(sprite)
            .is_some_and(|(h, s)| scene.can_aim_target(h, order, s).is_ok());
        return if order != Order::Shoot {
            Item(order, can_shoot)
        } else if can_shoot {
            Target
        } else {
            TargetRed
        };
    }
    match armed {
        Some(Order::Shoot) => return TargetRed,
        Some(o) if item_cursor(o).is_some() && scene.armed_hero(selected, o).is_some() => return Item(o, false),
        Some(_) => return Cancel,
        None => {}
    }
    if scene.scroll_at_tick(p, tick).is_some() {
        return Interact;
    }
    // Bonus cursor (`0x4a7840` → `0x4b29c0`): `CUR 0x5b`, or `0x5c` when the lead hero cannot collect (`0x4b2a55`)
    // [bin]. The original wants one selected hero and has `0xca..=0xce` by value; here the first selected.
    if let Some(h) = lead
        && let Some(b) = scene.bonus_at_tick(p, tick)
    {
        return if scene.can_collect_bonus(h, b) {
            Interact
        } else {
            InteractDisabled
        };
    }
    // `0x4bb240` mode 3: the one selected PC's usable flags, else the ground cursor [bin].
    if let Some(ti) = scene.action_target_at(selected, p, tick)
        && let Some(kind) = scene.target_interact_kind(selected[0], ti)
    {
        return target_cursor(kind, scene.named_hero(selected[0]));
    }
    let Some(nav) = scene.nav.as_ref() else {
        return Default;
    };
    let pick = movement_pick(scene, selected, p);
    if let MovePick::Landing((_, _, up)) = pick {
        return if up { JumpUp } else { JumpDown };
    }
    let mut pick = pick;
    if let MovePick::Patch(k) = pick {
        // `0x4cc3d3`, `0x4cc983`: its first door's cursor, without doors by the flag `+0xc` [bin].
        let door = scene.world.patches.patches[k].doors.first().and_then(|&d| nav.door_links.get(usize::from(d)).copied().flatten());
        match door {
            Some(li) => pick = MovePick::Door(li),
            None => return if scene.patch_goal(k).is_some() { Door } else { Locked },
        }
    }
    if let MovePick::Door(i) = pick {
        // `FUN_004cc970` [bin]: the lock picks for exactly one selected hero with skill 0x1c.
        return match nav.is_door_open_for_pc(i) {
            true => Door,
            false if !lock_picker_alone(scene, selected) => Locked,
            false if nav.is_door_lockpickable(i) => PickLock,
            false => PickLockNo,
        };
    }
    if lead.is_some() && scene.locked_door_frame_at(p).is_some() {
        return if lock_picker_alone(scene, selected) { PickLockNo } else { Locked };
    }
    lead.map_or(Default, |_| ground_cursor(scene, selected, nav.locate(p, None)))
}

/// Cursor over the walk area `to` with somebody selected (`0x4cc571..0x4cc69a`, `0x4cc8e3..0x4cc91d`) [bin].
fn ground_cursor(scene: &Scene, selected: &[usize], to: Option<usize>) -> CursorKind {
    use crate::nav::LinkKind;
    let (Some(nav), Some(to)) = (&scene.nav, to) else { return CursorKind::Blocked };
    let from = scene.sprites[selected[0]].motion.as_deref().and_then(|m| m.area);
    if from != Some(to) {
        // Areas without a door (`area+0x64`) are out of reach, whatever jumps lead there [bin]. Walks here do take the
        // jumps, so there the way decides: no cross where the click sends somebody [eng].
        let has_door = |a: usize| nav.areas[a].links.iter().any(|&l| !matches!(nav.links[l].kind, LinkKind::Jump { .. }));
        if (!has_door(to) || !from.is_some_and(has_door))
            && !from.is_some_and(|a| selected.iter().any(|&h| nav.areas_linked(a, to, scene.caps_of(h))))
        {
            return CursorKind::Blocked;
        }
        match nav.areas[to].lift {
            2 => return CursorKind::Climb,
            // `0x4e21e0`
            3 if selected.iter().all(|&h| scene.caps_of(h).climb) => return CursorKind::Climb,
            3 => return CursorKind::Blocked,
            _ => {}
        }
    }
    if selected.iter().any(|&h| scene.ai.has_opponents(scene, h)) { CursorKind::Melee } else { CursorKind::Default }
}

/// `cursor` at `p` while "Go behind house" is held: that of the second walk layer, and outlines for the plain ones
/// (`0x4dec92`, `0x4cc688`, `0x4cc627`) [bin].
pub fn behind_cursor(scene: &Scene, selected: &[usize], p: (f32, f32), cursor: CursorKind) -> CursorKind {
    use CursorKind::*;
    if selected.is_empty() {
        return cursor;
    }
    let ground = match cursor {
        Default | Blocked | Melee | Climb | JumpUp | JumpDown | Door | Locked | PickLock | PickLockNo => {
            let nav = scene.nav.as_ref();
            let lower = nav.and_then(|n| n.locate_below_top(p).filter(|&a| Some(a) != n.locate(p, None)));
            lower.map_or(cursor, |a| ground_cursor(scene, selected, Some(a)))
        }
        c => c,
    };
    match ground {
        Default | Melee => Behind(true),
        Blocked => Behind(false),
        c => c,
    }
}

/// One hero is selected and holds skill 0x1c (`FUN_004e34f0`).
fn lock_picker_alone(scene: &Scene, selected: &[usize]) -> bool {
    matches!(selected, &[h] if scene.actions.heroes.contains_key(&h)
        && scene.door_user_of(h) == crate::nav::DoorUser::Pc { pick: true })
}

/// `BOOM` target cursor by kind (`0x4bb320` → `0x4baff0`): gate mechanisms `0xc5`, handles `0xc6`, kickables
/// `0x112`, or `0xb6` for a named hero (PC `vfunc +0xf8`, `0x4bb034..0x4bb042`: Little John's fist, the boot is
/// MerryManC's), skill `0x17` `0x70`, take `0x5b`, the named-hero handle `0x67` [bin]. The original wants one PC
/// selected;
/// here the first who can use it **[eng]**.
pub fn target_cursor(kind: crate::world::TargetInteractKind, named: bool) -> CursorKind {
    use crate::world::TargetInteractKind as K;
    match kind {
        K::Skill17 => CursorKind::TargetSkill,
        K::Kick if named => CursorKind::TargetPush,
        K::Kick => CursorKind::TargetKick,
        K::Lever => CursorKind::TargetMechanism,
        K::Search => CursorKind::TargetHandle,
        K::Take => CursorKind::Interact,
        K::NamedHandle => CursorKind::GiveMoney,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PanelButton<A> {
    pub rect: FRect,
    pub action: A,
}

fn contains(r: &FRect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

pub fn hit<A: Copy>(buttons: &[PanelButton<A>], x: f32, y: f32) -> Option<A> {
    buttons
        .iter()
        .find(|b| contains(&b.rect, x, y))
        .map(|b| b.action)
}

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

/// Room above the title: the rolled end of the parchment lies over the page.
const PANEL_HEAD: i32 = 38;
/// The title beside its own size.
const PANEL_TITLE: f32 = 1.2;

/// Draw a panel over the dimmed view: parchment, title, body text, buttons.
fn draw_panel<T: RenderTarget>(
    ui: &mut Ui<T>,
    p: &Panel,
    [title, subtitle, body]: [&str; 3],
    font: &BitmapFont,
    buttons: &[(FRect, &str)],
    mouse: (f32, f32),
) -> Result<()> {
    ui.dim(140)?;
    let r = p.rect;
    let (x, w) = (r.x as i32, r.w as i32);
    ui.parchment(x, r.y as i32, r.h as i32)?;
    let sys = ui.sys;
    let title_font = &*ui.tex.scaled_font(sys.font("MissionTitle"), PANEL_TITLE);
    let mut y = r.y as i32 + PANEL_HEAD;
    let whole = RectI::new(x, y, w, 0);
    ui.centered_at(title_font, title, whole, y)?;
    y += title_font.height as i32 + 8;
    if !subtitle.is_empty() {
        for line in ui.wrap(font, subtitle, (w - 80).max(40), None).iter() {
            ui.centered_at(font, line, whole, y)?;
            y += font.height as i32 + 2;
        }
        y += 10;
    }
    let bottom = r.y as i32 + r.h as i32 - 70;
    for para in body.split('\n') {
        if y >= bottom {
            break;
        }
        let h = ui.wrapped(font, para, RectI::new(x + 40, y, (w - 80).max(40), bottom - y), 2)?;
        y += h.max(font.height as i32 / 2) + 6;
    }
    for &(br, label) in buttons {
        let fill = if contains(&br, mouse.0, mouse.1) { (120, 80, 30, 230) } else { (80, 52, 22, 220) };
        ui.box_button(br, label, sys.font("MenuButtonEnabled"), fill, (230, 200, 120, 255))?;
    }
    Ok(())
}

/// The body font of a briefing and the height its scroll then needs: the largest that fits `view`.
fn fit_briefing<T: RenderTarget>(ui: &mut Ui<T>, sub: &str, body: &str, view: (u32, u32)) -> Result<(std::rc::Rc<BitmapFont>, i32)> {
    let width = (panel_rect(ui.sys, view, 560.0).rect.w as i32 - 80).max(40);
    let sys = ui.sys;
    let title_font = ui.tex.scaled_font(sys.font("MissionTitle"), PANEL_TITLE);
    let base = sys.font("PopupScroll");
    let mut fit = None;
    for scale in [1.3, 1.2, 1.1, 1.0, 0.9, 0.8, 0.7, 0.6] {
        let font = ui.tex.scaled_font(base, scale);
        let mut h = PANEL_HEAD + title_font.height as i32 + 8 + 70;
        if !sub.is_empty() {
            h += ui.wrap(&font, sub, width, None).len() as i32 * (font.height as i32 + 2) + 10;
        }
        for para in body.split('\n') {
            let lines = ui.wrap(&font, para, width, None).len();
            h += block_height(&font, lines, 2).max(font.height as i32 / 2) + 6;
        }
        fit = Some((font, h));
        if h <= view.1 as i32 - 40 {
            break;
        }
    }
    fit.context("no body font")
}

/// Draw the briefing screen of `mission`; returns its single button ("Start", Enter). The scroll
/// grows with its text, and a window too short for that gets a smaller body font, so that no
/// objective is cut off **[eng]**.
pub fn draw_briefing<T: RenderTarget>(ui: &mut Ui<T>, mission: &str, mouse: (f32, f32)) -> Result<Vec<PanelButton<()>>> {
    let (title, sub, body) =
        briefing_text(ui.sys, mission).unwrap_or_else(|| (mission.to_string(), String::new(), String::new()));
    let view = ui.view();
    let view = (view.0 as u32, view.1 as u32);
    let (font, h) = fit_briefing(ui, &sub, &body, view)?;
    let p = panel_rect(ui.sys, view, (h as f32).max(560.0));
    let rect = button_rects(&p, 1)[0];
    draw_panel(ui, &p, [&title, &sub, &body], &font, &[(rect, "Start")], mouse)?;
    Ok(vec![PanelButton { rect, action: () }])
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
    // Bodies laid out by the level were never the heroes' to spare or kill.
    for npc in scene.ai.npcs.iter().filter(|n| n.role == crate::ai::Role::Guard && !scene.placed_dead(n.sprite)) {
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

/// Victory/defeat screen (`0x529ab0`): debrief scroll (`0x529e60`), then statistics (`0x52a090` → `0x528e00`).
pub fn draw_outcome<T: RenderTarget>(
    ui: &mut Ui<T>,
    flow: &GameFlow,
    outcome: Outcome,
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<OutcomeChoice>>> {
    let mission = flow.mission.as_deref().unwrap_or("");
    let sub = briefing_text(ui.sys, mission).map_or_else(|| mission.to_string(), |t| t.0);
    if flow.outcome_page == OutcomePage::Debrief
        && let Some(body) = outcome_text_for(ui.sys, mission, outcome, flow.mission_end_state)
    {
        return crate::ui::stats::draw_debrief_scroll(ui, outcome, &sub, &body, mouse);
    }
    let fallback = crate::ui::stats::MissionStats { outcome, ..Default::default() };
    let stats = flow.mission_stats.as_ref().unwrap_or(&fallback);
    crate::ui::stats::draw_stats_screen(ui, stats, &sub, &flow.outcome_choices(), mouse)
}

/// Draw the Sherwood production report modal (`0x57b160` `#239 Debrief` → `0x5a1c30` / `0x539530`).
pub fn draw_production_report<T: RenderTarget>(
    ui: &mut Ui<T>,
    flow: &GameFlow,
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<()>>> {
    let fallback = crate::campaign::ProductionReport::default();
    crate::ui::production_report::draw_production_report(ui, flow.production_report.as_ref().unwrap_or(&fallback), mouse)
}

pub fn camera_on(scene: &Scene, view: (u32, u32), zoom: f32, at: (f32, f32)) -> Camera {
    let map = (scene.backdrop.width, scene.backdrop.height);
    let mut cam = Camera::centered_on(at, view, zoom);
    cam.clamp(map, view);
    // A level smaller than the window (far zoom) is centred on that axis [eng].
    cam.centre_small_axes(map, view);
    cam
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::{CampaignMission, MissionType};
    use crate::gamedata::GameData;
    use crate::actions::NpcState;

    fn campaign(gd: &GameData) -> Campaign {
        Campaign::load(gd, 1).unwrap()
    }

    fn lincoln(gd: &GameData) -> Scene {
        Scene::load(gd, "H01_Lin_VL").unwrap()
    }

    fn script(gd: &GameData, scene: &Scene) -> ScriptRuntime {
        ScriptRuntime::load(gd, scene).unwrap().unwrap()
    }

    fn hero_named(scene: &Scene, prefix: &str) -> usize {
        scene.actions.heroes.keys().copied().find(|&h| scene.sprites[h].label.starts_with(prefix)).unwrap()
    }

    /// No objective is cut off: every mission's briefing fits the smallest window.
    #[test]
    fn every_briefing_fits_an_800x600_window() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut canvas = sdl3::surface::Surface::new(800, 600, sdl3::pixels::PixelFormat::RGBA32).unwrap().into_canvas().unwrap();
        let creator = canvas.texture_creator();
        let mut tex = crate::ui::UiTextures::new(&creator);
        let mut ui = Ui { canvas: &mut canvas, tex: &mut tex, sys: &sys };
        let mut seen = 0;
        for entry in std::fs::read_dir(gd.require(&["DATA", "Levels"]).unwrap()).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "rhm") {
                continue;
            }
            let mission = path.file_stem().unwrap().to_str().unwrap().to_string();
            let Some((_, sub, body)) = briefing_text(&sys, &mission) else { continue };
            let (_, h) = fit_briefing(&mut ui, &sub, &body, (800, 600)).unwrap();
            assert!(h <= 560, "{mission}: {h}");
            seen += 1;
        }
        assert!(seen > 20, "{seen}");
    }

    #[test]
    fn sherwood_reserve_pickup_rides_on_in_band_ammo() {
        let gd = game_data!();
        let mut c = campaign(&gd);
        c.production[0].stock = 12;
        let rb = c.band.iter().position(|m| m.profile <= 1).expect("Robin in the band");
        c.band[rb].ammo = Some([0, 0, 0]);
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.mission = Some(HQ_FILE.to_string());
        let mut scene = Scene::load(&gd, HQ_FILE).unwrap();
        f.apply_campaign_to_scene(&mut scene);
        let robin = scene
            .heroes()
            .into_iter()
            .find(|&h| crate::campaign::pc_index(&scene.sprites[h].label).is_some_and(|p| p <= 1))
            .expect("Robin in Sherwood");
        assert_eq!(scene.actions.heroes[&robin].ammo, [0, 0, 0], "camp heroes carry their band ammo");
        let mut rt = script(&gd, &scene);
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

    fn scene_with_team_character(gd: &GameData, rhs: &str) -> (Scene, usize) {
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
            starts: vec![],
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
        f
    }

    #[test]
    fn cinematics_wrap_the_flow_and_defeat_restores_the_campaign() {
        let mut f = flow();
        f.cinematics = true;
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
        assert_eq!(f.choose(OutcomeChoice::Retry), Command::Load("H01_Lin_VL".into()));
        f.briefing_closed();
        assert_eq!(f.on_ui(&UiAction::OpenPauseMenu), Command::OpenMenu(MenuScreen::Pause));
        assert_eq!(f.on_ui(&UiAction::QuitToMainMenu), Command::Unload);
        assert_eq!(f.on_ui(&UiAction::PlayCampaign), Command::Load("H01_Lin_VL".into()));
        f.save_loaded("S01_Not_VL".into(), true, None);
        assert!(!f.in_campaign);
        f.save_loaded("H01_Lin_VL".into(), true, None);
        assert!(f.in_campaign && f.state == State::Playing);
        f.mission_over(Outcome::Victory);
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
        let mut f = flow();
        f.on_ui(&UiAction::StartMission("h01_lin_vl".into()));
        assert!(f.in_campaign);
        assert_eq!(f.load_failed(), Command::OpenMenu(MenuScreen::Main));
        assert_eq!(f.state, State::Menu);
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
        let gd = game_data!();
        let scene = lincoln(&gd);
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
        ai.set_locked(g, true);
        ai.set_locked(g, true);
        ai.set_locked(g, false);
        assert!(!ai.is_locked(g));
    }

    #[test]
    fn red_texts_and_context_cursor() {
        let gd = game_data!();
        let sys = TextSystem::load(&gd).unwrap();
        let (title, _, body) = briefing_text(&sys, "H01_Lin_VL").unwrap();
        assert!(!title.is_empty() && !body.is_empty());
        assert!(outcome_text(&sys, "H01_Lin_VL", Outcome::Victory).is_some());
        assert!(outcome_text(&sys, "H01_Lin_VL", Outcome::Defeat).is_some());
        let scene = lincoln(&gd);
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

    /// Over the roofs, which only jumps lead to, the cross shows exactly where a walk is refused.
    #[test]
    fn the_cursor_agrees_with_the_way_over_the_roofs() {
        let gd = game_data!();
        let mut scene = Scene::load(&gd, "H02_Not_EC").unwrap();
        let robin = scene.heroes().into_iter().find(|&h| scene.sprites[h].label.starts_with("RobinHood")).unwrap();
        let nav = scene.nav.as_ref().unwrap();
        let from = scene.sprites[robin].motion.as_deref().unwrap().area.unwrap();
        let mut roofs = Vec::new();
        for (a, ar) in nav.areas.iter().enumerate() {
            let jumps = |l: &usize| matches!(nav.links[*l].kind, crate::nav::LinkKind::Jump { .. });
            if ar.links.iter().all(jumps) && let Some(l) = ar.links.first().map(|&l| &nav.links[l]) {
                roofs.push((a, if l.a.area == a { l.a.pos } else { l.b.pos }));
            }
        }
        assert!(roofs.len() > 20);
        for &(a, p) in &roofs {
            let linked = scene.nav.as_ref().unwrap().areas_linked(from, a, scene.caps_of(robin));
            assert_eq!(linked, scene.can_walk_to(robin, a, p), "roof {a}");
            assert_eq!(ground_cursor(&scene, &[robin], Some(a)) == CursorKind::Blocked, !linked, "roof {a}");
        }
        // A hero who cannot jump gets the cross.
        let h = scene.heroes().into_iter().find(|&h| !scene.caps_of(h).jump);
        if let Some(h) = h {
            scene.sprites[h].motion.as_deref_mut().unwrap().area = Some(from);
            assert!(roofs.iter().all(|&(a, _)| ground_cursor(&scene, &[h], Some(a)) == CursorKind::Blocked));
        }
    }

    #[test]
    fn hud_and_party_defeat_use_live_hero_health() {
        let gd = game_data!();
        let mut scene = lincoln(&gd);
        let h = scene.heroes()[0];
        let max = scene.actions.heroes[&h].max_health;
        scene.actions.heroes.get_mut(&h).unwrap().health = 37;
        assert_eq!(hero_health(&scene, None, h), (37.0, f32::from(max)));

        let rt = script(&gd, &scene);
        assert!(!party_down(&scene, Some(&rt)));
        for hero in scene.actions.heroes.values_mut() {
            hero.health = 0;
        }
        assert_eq!(hero_health(&scene, Some(&rt), h), (0.0, f32::from(max)));
        assert!(party_down(&scene, Some(&rt)));
    }

    /// `0x4c72bd`: all living heroes downed and held loses; one free hero keeps going.
    #[test]
    fn mission_fails_when_every_living_hero_is_held() {
        let gd = game_data!();
        let mut scene = lincoln(&gd);
        let rt = script(&gd, &scene);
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

    /// `0x4c6ef0` reads only `+0x4e8` and `+0x5e8` of each PC: a hero whose script entity is tied is still free.
    #[test]
    fn a_tied_hero_is_still_free_for_the_party_check() {
        let gd = game_data!();
        let scene = lincoln(&gd);
        let mut rt = script(&gd, &scene);
        for h in scene.heroes() {
            if let Some(e) = rt.host.world.entities.iter_mut().find(|e| e.sprite == Some(h)) {
                e.tied = true;
            }
        }
        assert!(!party_down(&scene, Some(&rt)));
    }

    /// `0x4c72fd` (`0x4dc91d`): a named hero's death ends the mission even with a merry man alive,
    /// whereas a merry man dying alone does not. `0x4c7331`: a non-placed-dead civilian dying ends
    /// the mission, while `placed_dead` civilians do not.
    #[test]
    fn named_hero_or_living_civilian_death_fails_mission() {
        let gd = game_data!();
        // Two-hero mission: Robin (named) + MerryManA (unnamed).
        let team = vec!["RobinHood".to_string(), "MerryManA".to_string()];
        let mut scene = Scene::load_with_team(&gd, "H02_Not_EC", Some(&team)).unwrap();
        let rt = script(&gd, &scene);
        // H02 starts with a placed_dead civilian (hanged man); mission must NOT fail at start.
        assert!(scene.actions.npcs.iter().any(|(&s, n)| n.is_civilian && scene.placed_dead(s)));
        assert!(!party_down(&scene, Some(&rt)));

        let active: Vec<usize> = scene
            .heroes()
            .into_iter()
            .filter(|&h| hero_entity(&rt, h).is_some_and(|e| e.active && !e.removed))
            .collect();
        let named = active.iter().copied().find(|&h| scene.named_hero(h)).expect("named hero");
        let unnamed = active.iter().copied().find(|&h| !scene.named_hero(h)).expect("merry man");

        // Merry man dies: named hero still free -> mission continues (`0x4dc929`).
        scene.actions.heroes.get_mut(&unnamed).unwrap().health = 0;
        assert!(!party_down(&scene, Some(&rt)));
        scene.actions.heroes.get_mut(&unnamed).unwrap().health = 100;

        // Named hero dies with 0 clovers: mission fails even while merry man is alive (`0x4c72fd`).
        scene.actions.heroes.get_mut(&named).unwrap().health = 0;
        assert!(party_down(&scene, Some(&rt)));
        scene.actions.heroes.get_mut(&named).unwrap().health = 100;
        assert!(!party_down(&scene, Some(&rt)));

        // A living civilian dies -> mission fails (`0x4c7331`).
        let civ = scene
            .actions
            .npcs
            .iter()
            .find(|(s, n)| n.is_civilian && !scene.placed_dead(**s) && n.health > 0)
            .map(|(&s, _)| s)
            .expect("living civilian in H02");
        scene.actions.npcs.get_mut(&civ).unwrap().health = 0;
        assert!(party_down(&scene, Some(&rt)));
    }

    /// Robin walks into bow range and shoots the enemies around his H01 start, also on wall walks.
    #[test]
    fn bow_reaches_and_shoots_nearby_enemies() {
        let gd = game_data!();
        let base = lincoln(&gd);
        let robin = hero_named(&base, "RobinHood");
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
            let mut s = lincoln(&gd);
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
        let gd = game_data!();
        let s = Scene::load(&gd, "H02_Not_EC").unwrap();
        let by = |stem: &str| hero_named(&s, stem);
        let (robin, john) = (by("RobinHood"), by("LittleJohn"));
        assert_eq!(s.armed_hero(&[john, robin], Order::Shoot), Some(robin));
        assert_eq!(s.armed_hero(&[john], Order::Shoot), Some(john));
        assert_eq!(s.armed_hero(&[], Order::Shoot), None);
        assert_eq!(s.slot_order(john, 0), Some(Order::Whistle));
        assert_eq!(s.slot_order(robin, 0), Some(Order::Shoot));
    }

    #[test]
    fn picking_prefers_the_live_enemy_over_a_corpse_in_front() {
        let gd = game_data!();
        let mut scene = lincoln(&gd);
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
        scene.actions.npcs.get_mut(&b).unwrap().state = NpcState::Dead;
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

    /// Pick slack [eng]: none at zoom >= 1, full (24 px characters, 20 px items) at 0.75 and below.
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

    /// Zoomed out, a click beside a character picks the nearest; at zoom 1 it picks nothing [eng].
    #[test]
    fn zoomed_out_picks_have_a_minimum_size_and_nearest_wins() {
        let gd = game_data!();
        let mut scene = lincoln(&gd);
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
        let far = (p.0 + 60.0 / zoom, p.1);
        assert_ne!(pick_character(&scene, far, 0), Some(v));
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
        let bank_hit = (0..80).map(|dy| (fv.0, fv.1 - dy as f32)).find(|&q| character_hit(&scene, q, 0) == Some(v));
        if let Some(q) = bank_hit {
            assert_eq!(pick_character(&scene, q, 0), Some(v));
        }
    }

    /// Pixel-exact pick (`0x5b9e30`): transparent and shadow pixels miss; shadows hit only a blipped element.
    #[test]
    fn cursor_pick_is_pixel_exact() {
        let gd = game_data!();
        let mut scene = lincoln(&gd);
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
        assert!(!on_body(&scene, v, (pl.x as f32 - 0.5, pl.y as f32 + h as f32 / 2.0), 0));
        if let Some(k) = shadow {
            let blip_rhs = scene.blip_rhs.take();
            scene.set_blipped(v, true);
            assert_eq!(scene.sprite_placement_at(v, 0), Some(pl));
            assert!(on_body(&scene, v, at(k), 0), "a blipped element picks on its shadow");
            scene.blip_rhs = blip_rhs;
        }
    }

    #[test]
    fn cursor_pick_falls_back_without_sprite_bank() {
        let gd = game_data!();
        let mut scene = lincoln(&gd);
        let again = lincoln(&gd);
        assert!(std::sync::Arc::ptr_eq(scene.bank.as_ref().unwrap(), again.bank.as_ref().unwrap()), "bank not shared");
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

    /// Gate / drawbridge / portcullis mechanisms (`0x0002`) show the sword `CUR 0xc5` (`0x4baff0`), zoomed out
    /// also beside them.
    #[test]
    fn gate_mechanisms_show_the_mechanism_cursor() {
        let gd = game_data!();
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
                scene.set_pick_zoom(1.0);
                let c = (x + w / 2.0, y + hh / 2.0);
                let mut candidates: Vec<(f32, (f32, f32))> = ((y as i32)..((y + hh) as i32))
                    .flat_map(|yy| {
                        ((x as i32)..((x + w) as i32)).map(move |xx| {
                            let p = (xx as f32 + 0.5, yy as f32 + 0.5);
                            let d2 = (p.0 - c.0).powi(2) + (p.1 - c.1).powi(2);
                            (d2, p)
                        })
                    })
                    .collect();
                candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
                let p = candidates
                    .into_iter()
                    .find_map(|(_, p)| {
                        (scene.target_hit(p, 0) == Some(ti)
                            && pick_npc(&scene, p, 0).is_none()
                            && pick_hero(&scene, p, 0).is_none())
                        .then_some(p)
                    })
                    .unwrap_or_else(|| panic!("{m}: mechanism {ti} has no visible pixel"));
                assert_eq!(context_cursor(&scene, &hud, &[h], None, p, 0), CursorKind::TargetMechanism, "{m} t{ti} at {p:?}");
                assert_eq!(CursorKind::TargetMechanism.cur_id(), 0xc5);
                scene.set_pick_zoom(0.3);
                let beside = (x + w + 6.0, c.1);
                // (Skipped where an exact pick under the point wins.)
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

    /// A tall lever is found beside its lower corner; a used mechanism's blank 1×1 frame (H04) is not offered.
    #[test]
    fn mechanism_pick_aid_uses_the_frame_and_skips_blank_frames() {
        let gd = game_data!();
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
        let gd = game_data!();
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
        let gd = game_data!();
        let mut scene = Scene::load(&gd, "H02_Not_EC").unwrap();
        let sys = TextSystem::load(&gd).unwrap();
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        use Order::*;
        let [robin, will, john, tuck, stuteley] =
            ["RobinHood", "WillScarlet", "LittleJohn", "Friar Tuck", "Stuteley"].map(|name| hero_named(&scene, name));
        let open = (1.0, 1.0);

        // Item cursor green in range, red out of range (`0x4dd410`).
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
        assert_eq!(
            context_cursor(&scene, &hud, &[john, stuteley], Some(Order::ThrowNet), near(&scene, stuteley, Order::ThrowNet), 0),
            CursorKind::Item(Order::ThrowNet, true)
        );
        let at_open = |s: &Scene, heroes: &[usize], order| context_cursor(s, &hud, heroes, Some(order), open, 0);
        assert_eq!(at_open(&scene, &[john], ThrowNet), CursorKind::Cancel);
        assert_eq!(at_open(&scene, &[], ThrowPurse), CursorKind::Cancel);

        // Food (13/14) uses CUR 0x16 even when the order would fail. Mode 9 owns 0xb6/0xb7.
        assert_eq!(at_open(&scene, &[will], Shield).cur_id(), 0x10c);
        assert_eq!(at_open(&scene, &[john], Whistle).cur_id(), 0x16);
        assert_eq!(CursorKind::Item(Punch, false).cur_id(), 0x5f);
        assert_eq!(at_open(&scene, &[tuck], EatMeat), CursorKind::SelfAction);
        scene.actions.heroes.get_mut(&tuck).unwrap().health = 50;
        for (h, order, want) in [
            (tuck, EatMeat, CursorKind::SelfAction),
            (tuck, SetAle, CursorKind::Item(SetAle, true)),
            (john, Whistle, CursorKind::SelfAction),
            (robin, Whistle, CursorKind::Cancel),
            (will, Catapult, CursorKind::Item(Catapult, false)),
            (stuteley, ThrowApple, CursorKind::Item(ThrowApple, false)),
        ] {
            assert_eq!(at_open(&scene, &[h], order), want);
        }
        scene.actions.heroes.get_mut(&robin).unwrap().state = Some(crate::actions::NpcState::KnockedOut { until: 999 });
        let (x, y) = scene.feet_of(robin);
        let pt = (-64..=4).map(|dy| (x, y + dy as f32)).find(|&p| pick_hero(&scene, p, 0) == Some(robin)).unwrap();
        assert_eq!(context_cursor(&scene, &hud, &[john], None, pt, 0).cur_id(), 0x5d);
        assert_eq!(context_cursor(&scene, &hud, &[will], Some(Shield), pt, 0).cur_id(), 0x62);
        scene.actions.heroes.get_mut(&tuck).unwrap().ammo = [0, 0, 0];
        for order in [ThrowWasps, SetAle] {
            assert_eq!(at_open(&scene, &[tuck], order), CursorKind::Item(order, false));
        }
    }

    #[test]
    fn victory_recruits_count_spared_enemy_soldiers_per_difficulty() {
        let gd = game_data!();
        let mut c = campaign(&gd);
        let ha_idx = c.missions.iter().position(|m| m.id == "HA").unwrap();
        c.missions[ha_idx].recruits = (2, 10);
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.on_ui(&UiAction::PlayCampaign);
        f.briefing_closed();

        let mut scene = lincoln(&gd);
        let mut rt = script(&gd, &scene);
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

        // A knocked out guard counts as spared; a dead hero does not reduce the survivors.
        if let Some(g0) = scene.actions.npcs.get_mut(&guards[0]) {
            g0.state = NpcState::KnockedOut { until: 999 };
            assert!(g0.health > 0);
        }
        let h0 = scene.heroes()[0];
        if let Some(e) = rt.host.world.entities.iter_mut().find(|e| e.sprite == Some(h0)) {
            e.dead = true;
        }
        let mut recruits = |scene: &Scene, killed: u32| {
            f.absorb_script(&mut rt, scene);
            let c = f.campaign.as_mut().unwrap();
            assert_eq!(c.survivors, (total - killed, killed));
            [0, 1, 2].map(|diff| {
                c.difficulty = diff;
                c.victory_recruits(ha_idx)
            })
        };
        assert_eq!(recruits(&scene, 0), [10; 3]);
        for killed in [total / 2, total] {
            for g in &guards[..killed as usize] {
                if let Some(a) = scene.actions.npcs.get_mut(g) {
                    a.state = NpcState::Dead;
                    a.health = 0;
                }
            }
            let counts = recruits(&scene, killed);
            if killed == total {
                assert_eq!(counts, [6, 2, 2]);
            } else {
                let [easy, medium, hard] = counts;
                assert!(easy > medium && medium > hard, "{counts:?}");
            }
        }
    }

    #[test]
    fn walking_out_of_a_sherwood_zone_unassigns_the_member() {
        use crate::campaign::ProductionKind;
        use crate::script::world::{Location, LocationKind, handle, tag};
        let gd = game_data!();
        let c = campaign(&gd);
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        let scene = lincoln(&gd);
        let mut rt = script(&gd, &scene);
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
        let gd = game_data!();
        let mut c = campaign(&gd);
        // A new Robin starts at his profile levels (`0x51d480`: combat +0x38 = 20, archery +0x36 = 100).
        assert_eq!(c.band[0].exp, [20, 100]);
        c.band[0].exp = [55, 40];
        c.band[0].exp_progress = [10, 90];
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.mission = Some("H01_Lin_VL".into());
        let mut scene = lincoln(&gd);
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
        let mut rt = script(&gd, &scene);
        rt.update_counters(&scene);
        assert_eq!(rt.counters.xp_score, crate::ui::stats::SCORE_LEVEL_UP_BONUS);
        f.absorb_script(&mut rt, &scene);
        let m = &f.campaign.as_ref().unwrap().band[0];
        assert_eq!((m.exp, m.exp_progress), ([55, 41], [10, 10]));
    }

    #[test]
    fn defeated_strategic_attack_returns_to_sherwood_and_continue_does_not_loop() {
        let gd = game_data!();
        let mut c = campaign(&gd);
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
        assert_eq!(f.advance_campaign(), Command::Load("Str02_Der_MP".into()));
        f.briefing_closed();
        f.mission_over(Outcome::Defeat);
        assert_eq!(
            f.outcome_choices(),
            vec![OutcomeChoice::Next, OutcomeChoice::Retry, OutcomeChoice::Menu]
        );
        assert_eq!(f.choose(OutcomeChoice::Menu), Command::Unload);
        assert_eq!(f.on_ui(&UiAction::PlayCampaign), Command::Load(HQ_FILE.into()));
        assert_eq!(f.state, State::Playing);

        let mut c2 = campaign(&gd);
        c2.random_appearance = false;
        c2.done.extend(["HA", "SA", "EZ", "HB", "SB", "HC", "SC", "HD", "HE", "SD", "HF", "SE", "DB"].map(String::from));
        c2.level = Some(4);
        c2.money = 10_000;
        c2.refresh();
        c2.choose(ab_idx, true);
        let mut f2 = GameFlow::new(Some(c2));
        f2.cinematics = false;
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
        // The map opens only from the HUD button / a settled defence; the report is the camp's scroll (#239)
        // [bin].
        let gd = game_data!();
        let mut c = campaign(&gd);
        c.random_appearance = false;
        c.done.extend(["HA", "SA", "EZ"].map(String::from));
        c.band_from_history();
        c.refresh();
        let pick = c.map_marks().iter().map(|m| m.mission).find(|&i| c.missions[i].playable()).unwrap();
        c.choose(pick, true);
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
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
        let gd = game_data!();
        let mut c = campaign(&gd);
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
        f.team_toggle(0);
        assert!(f.campaign.as_ref().unwrap().team.contains(&0));
        assert_eq!(f.notice.as_deref(), Some(NOTICE_REQUIRED));
        // The camp script's copy of the team (#166 removed Robin) does not replace the screen's.
        let scene = lincoln(&gd);
        let mut rt = script(&gd, &scene);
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
        let gd = game_data!();
        let mut c = campaign(&gd);
        c.random_appearance = false;
        c.done.extend(["HA", "SA", "EZ", "HB", "SB", "HC", "SC", "HD", "HE", "SD", "HF"].map(String::from));
        c.level = Some(3);
        c.refresh();
        let db_idx = c.missions.iter().position(|m| m.id == "DB").unwrap();
        assert_eq!(c.active_strategic(), Some(db_idx));
        c.defence_result = Some(("DB".into(), false));

        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.mission = Some(HQ_FILE.into());
        f.in_campaign = true;
        f.state = State::CampaignMap;
        f.map_pick = Some(db_idx);

        assert_eq!(f.map_click(MapHit::Camp), Command::None);
        assert_eq!(f.state, State::Playing);
        assert!(f.campaign.as_ref().unwrap().chosen.is_none());
        assert!(f.campaign.as_ref().unwrap().defence_result.is_none());
        assert!(f.campaign_dirty);

        assert_eq!(
            f.on_ui(&UiAction::LoadSlot(crate::save::SaveSlot::Quicksave)),
            Command::LoadSave(crate::save::SaveSlot::Quicksave)
        );
    }

    #[test]
    fn context_cursor_civilians_locked_doors_and_boom_targets() {
        let gd = game_data!();
        let sys = TextSystem::load(&gd).unwrap();

        // 1. H01_Lin_VL: civilians never show Attack cursor; armed bow highlights hay target.
        let mut h01 = lincoln(&gd);
        let hud01 = Hud::new(&gd, &sys, &h01).unwrap();
        let robin = hero_named(&h01, "RobinHood");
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
            // Robin's start is out of bow range of the archery butts: red target `CUR 0x113`.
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

        // 3. Kickable rock (`0x0010`) shows the pushing fist (`CUR 0xb6`) for Little John, a named hero
        // (`0x4bb034`: PC `vfunc+0xf8` takes `0x5c` off the boot `0x112`), and nothing for Robin.
        let mut s = Scene::load_with_team(
            &gd,
            "Sherwood",
            Some(&["RobinHood".into(), "LittleJohn".into()]),
        )
        .unwrap();
        let john = hero_named(&s, "LittleJohn");
        let robin2 = hero_named(&s, "RobinHood");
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
                    CursorKind::TargetPush
                );
                // Not his target: ground for Robin (`0x4bb240` checks the PC's flags first).
                let c = context_cursor(&s, &hud_s, &[robin2], None, p, 0);
                assert!(!matches!(c, CursorKind::TargetPush | CursorKind::TargetKick | CursorKind::Cancel), "{c:?}");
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
                    CursorKind::TargetPush
                );
                // Not his target: ground for Robin (`0x4bb240` checks the PC's flags first).
                let c = context_cursor(&s, &hud_s, &[robin2], None, p, 0);
                assert!(!matches!(c, CursorKind::TargetPush | CursorKind::TargetKick | CursorKind::Cancel), "{c:?}");
            }
        }
    }

    #[test]
    fn finish_mission_restores_lucky_heroes_and_clears_script_ko() {
        let gd = game_data!();
        let c = campaign(&gd);
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        f.on_ui(&UiAction::PlayCampaign);
        f.briefing_closed();

        let mut scene = lincoln(&gd);
        let mut rt = script(&gd, &scene);
        rt.start(&scene);

        let h = scene.heroes()[0];
        scene.world.bonuses.clovers = 2;
        scene.world.bonuses.lucky.insert(h);
        if let Some(hero) = scene.actions.heroes.get_mut(&h) {
            hero.health = 5;
            hero.ko_meter = 300;
            hero.state = Some(NpcState::KnockedOut { until: u64::MAX });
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
        assert_eq!(hero.state, Some(NpcState::Active));
        let e = hero_entity(&rt, h).unwrap();
        assert!(!e.ko, "script KO flag cleared for restored lucky hero");
        assert_eq!(f.campaign.as_ref().unwrap().clovers, 2);
        assert!(f.finish_mission(&mut scene, Some(&mut rt), Outcome::Defeat).is_empty());
    }

    #[test]
    fn bonus_cursor_matches_game_exe_interact_and_disabled_hand() {
        let gd = game_data!();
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

    /// Zoomed out, a bonus has a minimum pick radius; at zoom 1 only its frame counts [eng].
    #[test]
    fn zoomed_out_items_have_a_minimum_pick_radius() {
        let gd = game_data!();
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

    #[test]
    fn armed_bow_cursor_shows_walk_to_range_for_characters_only() {
        let gd = game_data!();
        let sys = TextSystem::load(&gd).unwrap();
        let mut scene = lincoln(&gd);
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

        put(&mut scene, (vf.0 + range * 0.5, vf.1));
        assert!(scene.target_in_bow_range(robin, v));
        assert_eq!(context_cursor(&scene, &hud, &[robin], shoot, vp, 0), CursorKind::Target);
        assert_eq!(shoot_walk_preview(&scene, &[robin], shoot, vp, 0), None);
        assert_eq!(scene.shoot_walk_stop(robin, v), None);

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
        assert_eq!(shoot_walk_preview(&scene, &[robin], None, vp, 0), None);
        scene.order_action(robin, Order::Shoot, v).unwrap();
        for t in 1..20 {
            scene.step(t);
        }
        // The drawn stop must be the endpoint even if the route detours.
        assert_eq!(scene.sprites[robin].motion.as_ref().unwrap().path.last().unwrap().pos, stop);
        assert!(scene.actions.heroes[&robin].busy() && scene.feet_of(robin) != rf, "Robin walks up");
        scene.cancel_actions(&[robin]);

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

    #[test]
    fn context_cursor_matches_order_context_for_friendly_shift_and_search() {
        let gd = game_data!();
        let sys = TextSystem::load(&gd).unwrap();
        let mut scene = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        scene.ai.enabled = false;
        let hud = Hud::new(&gd, &sys, &scene).unwrap();
        let robin = scene
            .heroes()
            .into_iter()
            .find(|&h| scene.sprites[h].label.starts_with("RobinHood"))
            .expect("Robin in Emb01");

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

        // P3-2 (Shift tie): KO'd guard -> Shift shows the rope while untied, Cancel once tied.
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
            gn.state = NpcState::KnockedOut { until: u64::MAX };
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
            CursorKind::Tie
        );
        // `0x48b2e6` / `0x48b2f8`: no tie cursor on a knocked out rider or armoured boss [bin].
        for (rider, armoured) in [(true, false), (false, true)] {
            let npc = scene.actions.npcs.get_mut(&guard).unwrap();
            npc.rider = rider;
            npc.armoured = armoured;
            for shift in [false, true] {
                let cursor = context_cursor_with_modifier(&scene, &hud, &[tier], None, gp, 0, shift);
                assert_eq!(cursor, CursorKind::Cancel);
            }
        }
        scene.actions.npcs.get_mut(&guard).unwrap().armoured = false;
        // Tied: no Shift tie; only Little John / MerryManC carry [bin].
        scene.actions.npcs.get_mut(&guard).unwrap().tied = true;
        assert_eq!(scene.can_order(robin, Order::Carry, guard), Err("cannot carry"));
        assert_eq!(scene.can_order(tier, Order::Tie, guard), Err("already tied"));
        assert_eq!(
            context_cursor_with_modifier(&scene, &hud, &[robin], None, gp, 0, true),
            CursorKind::Cancel
        );

        let searcher = scene.heroes().into_iter().find(|&h| {
            if scene.can_order(h, Order::Carry, guard).is_ok() {
                return false;
            }
            scene.actions.npcs.get_mut(&guard).unwrap().money = 50;
            let ok = scene.can_order(h, Order::Search, guard).is_ok();
            scene.actions.npcs.get_mut(&guard).unwrap().money = 0;
            ok
        });
        let (h, body, pos) = if let Some(h) = searcher {
            scene.actions.npcs.get_mut(&guard).unwrap().money = 50;
            (h, guard, gp)
        } else {
            let body = scene.actions.npcs.keys().copied().find(|&i| {
                !scene.sprites[i].hidden && !crate::anim::AnimTable::new(scene.sprites[i].object()).has(119)
            }).expect("expected a Search-only body case in Emb01");
            let npc = scene.actions.npcs.get_mut(&body).unwrap();
            npc.state = NpcState::Dead;
            npc.money = 50;
            let pos = pick_pt(&scene, body);
            assert_eq!(pick_npc(&scene, pos, 0), Some(body));
            (robin, body, pos)
        };
        assert!(scene.can_order(h, Order::Carry, body).is_err());
        assert!(scene.can_order(h, Order::Search, body).is_ok());
        assert_eq!(context_cursor(&scene, &hud, &[h], None, pos, 0), CursorKind::TargetSkill);
        assert_eq!(scene.npc_context_order(h, body, false), Ok(Order::Search));
    }

    #[test]
    fn finish_mission_populates_stats_and_transitions_debrief_to_stats() {
        let gd = game_data!();
        let mut scene = lincoln(&gd);
        let mut rt = script(&gd, &scene);
        rt.start(&scene);
        // 1 kill (+50), 1 KO (+70), 500 gold (+50), 1 relic (+1000), 1 level-up (+100), 125 s.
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

        assert_eq!(f.choose(OutcomeChoice::Continue), Command::None);
        assert_eq!(f.outcome_page, OutcomePage::Stats);
        assert_eq!(f.state, State::Outcome(Outcome::Victory));
    }

    /// H07's TOTO merry men are their own PCs: added by script, they must not overwrite the deployed veteran's
    /// record.
    #[test]
    fn r36_h07_toto_merry_men_leave_veteran_levels_alone() {
        let gd = game_data!();
        let mut c = campaign(&gd);
        let robin = c.band.iter().position(|m| m.profile <= 1).expect("Robin");
        let vet = c.band.len();
        let mut m = c.new_member(9);
        m.exp = [40, 60];
        c.band.push(m);
        c.team = vec![robin, vet];
        let team = c.team_rhs();
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.mission = Some("H07_Not_MK".into());
        let mut scene = Scene::load_with_team(&gd, "H07_Not_MK", Some(&team)).unwrap();
        f.apply_campaign_to_scene(&mut scene);
        let mut rt = script(&gd, &scene);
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

    /// `0x4a0f10` → `0x455ce0`: H03's TOTO LadyMarian is built on the band's Marian and writes back to her; a TOTO
    /// merry man never shares.
    #[test]
    fn named_toto_pc_shares_the_band_member_of_its_profile() {
        let gd = game_data!();
        let mut c = campaign(&gd);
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
        let mut rt = script(&gd, &scene);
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

    /// H09: TOTO `RobinTown` sorts first; the SCOT Robin still gets the band Robin's health and ammunition.
    #[test]
    fn r36_h09_scot_robin_keeps_campaign_health_and_ammo() {
        let gd = game_data!();
        let mut c = campaign(&gd);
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

    /// Where a TOTO PC sorts first, the start selection is a SCOT hero that stays visible after `Initialize`.
    #[test]
    fn r36_initial_selection_is_a_scot_start_hero() {
        let gd = game_data!();
        for stem in ["S01_Not_VL", "S02_Lei_MP", "S04_Der_EC", "S05_Yrk_EC", "H07_Not_MK", "H09_Not_VL"] {
            let mut scene = Scene::load(&gd, stem).unwrap();
            let mut rt = script(&gd, &scene);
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
    fn attack_flow(gd: &GameData, id: &str) -> (GameFlow, usize) {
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
        let stem = f.campaign.as_ref().unwrap().missions[idx].file.clone();
        assert_eq!(f.advance_campaign(), Command::Load(stem));
        f.briefing_closed();
        assert_eq!(f.state, State::Playing);
        (f, idx)
    }

    fn load_attack(gd: &GameData, f: &GameFlow) -> (Scene, ScriptRuntime) {
        let stem = f.mission.clone().unwrap();
        let team = f.team_for_load(&stem);
        let mut scene = Scene::load_with_team(gd, &stem, team.as_deref()).unwrap();
        f.apply_campaign_to_scene(&mut scene);
        let mut rt = ScriptRuntime::load(gd, &scene).unwrap().unwrap();
        f.link_script(&mut rt);
        rt.start(&scene);
        (scene, rt)
    }

    /// Attack missions are won by `WinBlazon` reaching the goal (`0x5795c0`), and feed the campaign through the
    /// usual tally.
    #[test]
    fn strategic_attacks_are_won_with_coats_of_arms() {
        let gd = game_data!();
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

    /// Below the goal the attack goes on; standalone the map's share stands in **[eng]**; `LoseBlazon` never takes
    /// a victory back.
    #[test]
    fn coats_of_arms_victory_needs_the_goal() {
        let gd = game_data!();
        let mut c = campaign(&gd);
        c.random_appearance = false;
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        assert_eq!(f.start_mission("Str02_Der_MP", false), Command::Load("Str02_Der_MP".into()));
        f.briefing_closed();
        let scene = Scene::load(&gd, "Str02_Der_MP").unwrap();
        let mut rt = script(&gd, &scene);
        let shields = level_shields(&scene, &rt);
        for b in scene.world.bonuses.bonuses.iter().filter(|b| b.kind == crate::world::bonuses::SHIELD_BONUS_KIND) {
            assert!(!scene.world.bonuses.is_pickable(b), "a coat of arms is won, not picked up");
        }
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

    /// An attack is lost when the party is down (`0x4e3260`, result 3): coats gone, "Return to Sherwood".
    #[test]
    fn strategic_attacks_are_lost_when_the_party_is_down() {
        let gd = game_data!();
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

    fn kind_flow(gd: &GameData, kind: MissionType) -> GameFlow {
        let c = Campaign::load(gd, 1).unwrap();
        let file = c.missions.iter().find(|m| m.kind == kind && m.playable()).unwrap().file.clone();
        let mut f = GameFlow::new(Some(c));
        f.cinematics = false;
        assert_eq!(f.start_mission(&file, false), Command::Load(file.clone()));
        f.briefing_closed();
        assert_eq!(f.state, State::Playing);
        f
    }

    /// A story victory asks "leave now?"; "yes" (message `0x2a`) ends it won (`0x4c6fbe`).
    #[test]
    fn victory_asks_to_leave_and_yes_ends_as_won() {
        let gd = game_data!();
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

    /// "No" keeps playing with the leave button (`0x5367de`); any later end is still a win.
    #[test]
    fn victory_no_keeps_playing_and_a_later_party_down_still_wins() {
        let gd = game_data!();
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

    /// Ambush and tactical: nothing is asked, the leave button is enabled (`0x4c7215..0x4c7243`).
    #[test]
    fn ambush_and_tactical_victories_enable_the_leave_button_without_asking() {
        let gd = game_data!();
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

    #[test]
    fn defeat_ends_at_once_and_the_victory_gate_is_saved() {
        let gd = game_data!();
        let mut f = kind_flow(&gd, MissionType::Story);
        let (scene, mut rt) = load_attack(&gd, &f);
        rt.host.outcome = Some(Outcome::Defeat);
        assert_eq!(f.mission_end(&scene, Some(&mut rt)), Some(Outcome::Defeat));
        let mut g = crate::script::host::VictoryGate::default();
        g.reach(true);
        g.open_pending(false);
        g.answer(false);
        let mut w = crate::save::codec::BinWriter::new();
        w.put(&g);
        let bytes = w.into_bytes();
        let mut r = crate::save::codec::BinReader::new(&bytes);
        assert_eq!(r.get::<crate::script::host::VictoryGate>().unwrap(), g);
    }

    #[test]
    fn mission_end_state_survives_a_dead_comrade_and_keeps_live_hp_when_tied_or_ko() {
        let gd = game_data!();
        let mut c = campaign(&gd);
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
        f.mission = Some(stem.into());
        let mut rt = script(&gd, &scene);
        f.link_script(&mut rt);
        f.apply_campaign_to_scene(&mut scene);
        let robin = scene.campaign_heroes().into_iter().find(|&h| scene.sprites[h].label.starts_with("Robin")).unwrap();
        let men: Vec<usize> = scene.campaign_heroes().into_iter().filter(|&h| h != robin).collect();
        // First merry man dies (`0x493c8b` → `0x455b20` permanent removal); second is tied/KO'd with 70 HP (kept, not overwritten to 50 or moved to `lost`).
        rt.host.world.entities.iter_mut().find(|e| e.sprite == Some(men[0])).unwrap().dead = true;
        let e1 = rt.host.world.entities.iter_mut().find(|e| e.sprite == Some(men[1])).unwrap();
        e1.tied = true;
        e1.ko = true;
        for (h, health, level) in [(robin, 100, 9), (men[0], 0, 11), (men[1], 70, 22)] {
            scene.actions.heroes.get_mut(&h).unwrap().health = health;
            scene.actions.experience.get_mut(&h).unwrap().level = [level, 0];
        }
        f.absorb_script(&mut rt, &scene);
        let c = f.campaign.as_ref().unwrap();
        let got: Vec<_> = c.band.iter().map(|m| (m.profile, m.health, m.exp[0], m.state)).collect();
        use crate::campaign::MemberState::{Ready, Wounded};
        assert_eq!(got, [(0, 100, 9, Ready), (7, 70, 22, Wounded), (7, 100, 77, Ready)]);
        assert!(c.lost.is_empty(), "mission death removes permanently; only send_men (0x51460b) adds to lost");
    }

    /// Swapped merry men leave the camp; the others keep their arrows and jobs; script #170 knows the mission's
    /// actions.
    #[test]
    fn swapped_merry_men_leave_the_camp_and_the_others_keep_their_place() {
        let gd = game_data!();
        let mut c = campaign(&gd);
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
        c.place_band();
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
        f.mission = Some(HQ_FILE.into());
        let team = f.team_for_load(HQ_FILE).unwrap();
        let mut scene = Scene::load_with_team(&gd, HQ_FILE, Some(&team)).unwrap();
        let mut rt = script(&gd, &scene);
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

    /// Sherwood holds the whole gang and nobody else (`0x455650`, `0x453e60`); leaving it hands out jobs.
    #[test]
    fn sherwood_holds_the_band_and_leaving_it_hands_out_jobs() {
        let gd = game_data!();
        let mut c = campaign(&gd);
        c.band = vec![c.new_member(0), c.new_member(4), c.new_member(7), c.new_member(7)];
        c.band[3].health = 50;
        c.band[3].state = crate::campaign::MemberState::Wounded;
        let mut f = GameFlow::new(Some(c));
        f.in_campaign = true;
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

    /// Deployment zone (#163..#166, #170, `0x579210` / `0x579280`): members of one profile are kept individually.
    #[test]
    fn sherwood_deployment_team_tracks_same_profile_members_individually() {
        let gd = game_data!();
        let mut c = campaign(&gd);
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
        f.mission = Some(HQ_FILE.into());
        f.state = State::Playing;

        let team = f.team_for_load(HQ_FILE).unwrap();
        let mut scene = Scene::load_with_team(&gd, HQ_FILE, Some(&team)).unwrap();
        let mut rt = script(&gd, &scene);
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

    /// `0x52a130`: the debrief shows only the string chosen by `SetMissionEndState`.
    #[test]
    fn outcome_text_picks_mission_end_state_without_duplicating_sb_victory() {
        let gd = game_data!();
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

    #[test]
    fn sherwood_production_runs_on_return_from_auto_assigned_departure() {
        let gd = game_data!();
        let sys = TextSystem::load(&gd).unwrap();
        let mut c = campaign(&gd);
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
