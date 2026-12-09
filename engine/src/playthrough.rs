//! Headless campaign playthrough: drives [`GameFlow`] from "New game" to the end of the campaign
//! without a window (no SDL, no rendering), the way a player would — intro, map pick, team, briefing,
//! a forced mission victory, the outcome screen, the HQ again … the outro movie, the epilogue level
//! and back to the main menu. Along the way it checks the campaign rules and exercises
//! defeat → retry, quitting to the menu and "Continue", and the `campaign.toml` / `settings.toml`
//! round trips. Used by `rhsmoke --campaign` (which also loads every mission) and `playthrough::tests`.
//! See `notes/game-flow.md` ("Playthrough check").
//!
//! The strategic layer is played through the map buttons: a defence on offer is settled with coats
//! of arms bought ([`MapHit::Buy`]) or merry men converted ([`MapHit::SendMen`] + the team screen),
//! else an ambush is set ([`MapHit::Ambush`]) and played. A forced victory stands in for what the
//! level would have given: [`AUTOPLAY_LOOT`] in the purse, all enemy soldiers spared (recruits), the
//! mission's royal treasure (`Campaign::autoplay_relics`, needed for the epilogue) and, in an
//! ambush, one coat of arms (`WinBlazon`) **[eng]**.

use crate::campaign::{AUTOPLAY_LOOT, Campaign, MemberState, MissionType, OUTRO_FILE, ProductionKind};
use crate::game::{Command, GameFlow, OutcomeChoice, State};
use crate::save::CampaignProgress;
use crate::script::host::Outcome;
use crate::ui::campaign_map::MapHit;
use crate::ui::{MenuSettings, UiAction};
use std::path::PathBuf;

/// What the walk exercises besides the straight path.
#[derive(Debug, Clone)]
pub struct WalkOptions {
    /// Directory for `campaign.toml` / `settings.toml` round trips (`None` = skip them).
    pub save_dir: Option<PathBuf>,
    /// Save and reload the campaign after every n-th victory (0 = never).
    pub save_every: usize,
    /// Lose every n-th mission once before winning it (0 = never): defeat → retry.
    pub defeat_every: usize,
    /// Quit to the main menu and "Continue" at every n-th HQ visit / mission (0 = never).
    pub quit_every: usize,
    /// Safety cap on state-machine steps.
    pub max_steps: usize,
}

impl Default for WalkOptions {
    fn default() -> Self {
        WalkOptions { save_dir: None, save_every: 3, defeat_every: 4, quit_every: 5, max_steps: 5000 }
    }
}

/// Result of a walk.
#[derive(Debug, Default)]
pub struct WalkReport {
    /// One line per notable step.
    pub log: Vec<String>,
    /// Mission ids won, in order.
    pub played: Vec<String>,
    /// Cinematics requested, in order.
    pub cinematics: Vec<String>,
    /// Broken rules / transitions found.
    pub issues: Vec<String>,
    /// The campaign ended (epilogue won, back at the main menu).
    pub finished: bool,
    pub hq_visits: usize,
    pub saves_checked: usize,
    pub retries: usize,
    pub resumes: usize,
    /// Strategic layer: coats of arms bought, merry men converted, ambushes set, defences won / lost.
    pub coats_bought: usize,
    pub men_sent: usize,
    pub ambushes: usize,
    pub defences_won: Vec<String>,
    pub strategic_lost: Vec<String>,
    /// Sherwood production reports shown and total items produced between missions.
    pub production_reports: usize,
    pub production_items_made: u32,
}

/// Called when a mission is on screen (state `Playing`), before its forced outcome: `rhsmoke` loads
/// the level and runs its script there. An error is recorded as an issue.
pub type MissionHook<'a> = dyn FnMut(&mut GameFlow, &str) -> Result<(), String> + 'a;

/// Progress snapshot used to compare campaign states.
fn progress(flow: &GameFlow) -> Option<CampaignProgress> {
    flow.campaign.as_ref().map(CampaignProgress::from_campaign)
}

fn load_stem(cmd: &Command) -> Option<&str> {
    match cmd {
        Command::Load(s) | Command::NewCampaign(s) => Some(s),
        _ => None,
    }
}

/// Walk the campaign from the main menu to its end. `template` is a freshly loaded campaign (its
/// mission table and PC skills are reused when a saved `campaign.toml` is read back).
pub fn walk(flow: &mut GameFlow, template: &Campaign, opts: &WalkOptions, hook: &mut MissionHook<'_>) -> WalkReport {
    let mut r = WalkReport::default();
    macro_rules! issue {
        ($($t:tt)*) => {{
            let m = format!($($t)*);
            r.log.push(format!("ISSUE: {m}"));
            r.issues.push(m);
        }};
    }
    if flow.campaign.is_none() {
        issue!("no campaign (profile.cpf mission table missing)");
        return r;
    }
    if let Some(dir) = &opts.save_dir {
        check_settings(dir, &mut r);
    }

    // Start-up: the intro before the main menu.
    let cmd = flow.startup();
    if flow.cinematics {
        if cmd != Command::PlayCinematic("Intro".into()) || flow.state != State::Cinematic {
            issue!("start-up did not play the intro: {cmd:?} in {:?}", flow.state);
        } else {
            r.cinematics.push("Intro".into());
            let after = flow.cinematic_done();
            if after != Command::None || flow.state != State::Menu {
                issue!("after the intro: {after:?} in {:?}, expected the main menu", flow.state);
            }
        }
    }

    // "New game".
    let cmd = flow.on_ui(&UiAction::NewCampaign);
    let first = flow.campaign.as_ref().and_then(|c| c.by_id("HA")).map(|m| m.file.clone());
    match &cmd {
        Command::NewCampaign(f) if Some(f) == first.as_ref() && flow.state == State::Briefing => {
            r.log.push(format!("new campaign -> {f}"));
        }
        other => issue!("New game gave {other:?} in {:?}, expected NewCampaign(H01) + briefing", flow.state),
    }
    if flow.campaign.as_ref().is_some_and(|c| c.band.len() != 1 || !c.done.is_empty()) {
        issue!("New game did not reset the band / progress");
    }

    let mut defeated: Option<String> = None;
    let mut wins = 0usize;
    let mut missions_seen = 0usize;
    let mut tried_map_close = false;
    let mut tried_team_back = false;
    let mut hq_hooked = false;
    let mut tested_infirmary = false;
    let mut infirmary_healed = false;
    let mut tested_restock = false;
    let mut restock_applied = false;
    let mut steps = 0usize;
    while steps < opts.max_steps {
        steps += 1;
        match flow.state {
            State::Cinematic => {
                let name = flow.cinematic.clone().unwrap_or_default();
                r.log.push(format!("cinematic {name}"));
                r.cinematics.push(name);
                let cmd = flow.cinematic_done();
                if load_stem(&cmd).is_none() && flow.state != State::Menu {
                    issue!("cinematic resumed with {cmd:?} in {:?}", flow.state);
                }
            }
            State::Briefing => {
                let stem = flow.mission.clone().unwrap_or_default();
                let c = flow.campaign.as_ref().expect("campaign");
                let cur = c.current.as_deref().and_then(|id| c.by_id(id));
                if !cur.is_some_and(|m| m.file.eq_ignore_ascii_case(&stem)) {
                    issue!("briefing for {stem} but the campaign's current mission is {:?}", c.current);
                }
                if !flow.in_campaign {
                    issue!("{stem} started outside the campaign");
                }
                if flow.team_for_load(&stem).is_none_or(|t| t.is_empty()) {
                    issue!("{stem}: no team to deploy");
                }
                flow.briefing_closed();
                if flow.state != State::Playing {
                    issue!("briefing for {stem} did not start the mission");
                    break;
                }
            }
            State::ProductionReport => {
                if !flow.in_hq() || flow.production_report.is_none() {
                    issue!("production report open outside HQ or without report data");
                    break;
                }
                if let Some(rep) = flow.production_report.as_ref() {
                    r.production_reports += 1;
                    r.production_items_made += rep.items.iter().map(|i| u32::from(i.produced)).sum::<u32>();
                    r.log.push(format!(
                        "production report #{}: {} item kinds, {} activities",
                        r.production_reports,
                        rep.items.len(),
                        rep.activities.len()
                    ));
                }
                flow.close_production_report();
                if !matches!(flow.state, State::CampaignMap | State::Playing) {
                    issue!("closing production report did not return to the camp / map ({:?})", flow.state);
                    break;
                }
            }
            State::CampaignMap => {
                r.hq_visits += 1;
                if !hq_hooked {
                    hq_hooked = true;
                    if let Err(e) = hook(flow, crate::campaign::HQ_FILE) {
                        issue!("{}: {e}", crate::campaign::HQ_FILE);
                    }
                }
                let c = flow.campaign.as_ref().expect("campaign");
                if !flow.in_hq() {
                    issue!("campaign map outside the HQ ({:?})", flow.mission);
                }
                if tested_infirmary
                    && c.production[ProductionKind::Healing.index()]
                        .workers
                        .iter()
                        .all(|&w| c.band.get(w).is_none_or(|m| m.health == 100 && m.state == MemberState::Ready))
                {
                    infirmary_healed = true;
                }
                let marks = c.map_marks();
                if marks.is_empty() {
                    issue!("empty campaign map (done {:?})", sorted(&c.done));
                    break;
                }
                for m in &marks {
                    let mission = &c.missions[m.mission];
                    let settled_on_map = mission.kind == MissionType::Defence;
                    if !(mission.playable() || settled_on_map) || m.location == crate::campaign::HQ_LOCATION || !(1..=9).contains(&m.location) {
                        issue!("map offers {} at location {}", mission.id, m.location);
                    }
                    if !c.eligible(mission) {
                        issue!("map offers {} outside its money / level window", mission.id);
                    }
                }
                // Tactical missions only show through an ambush (`FUN_00455f00`).
                if marks.iter().any(|m| c.missions[m.mission].kind == MissionType::Tactical) {
                    issue!("a tactical mission holds a map slot");
                }
                let offer: Vec<String> = marks.iter().map(|m| c.missions[m.mission].id.clone()).collect();
                r.log.push(format!("HQ #{}: offer {offer:?}", r.hq_visits));
                // Quit to the menu from the map and continue: same HQ, same offer, no new turn.
                if opts.quit_every > 0 && r.hq_visits.is_multiple_of(opts.quit_every) {
                    let before = progress(flow);
                    let q = flow.on_ui(&UiAction::QuitToMainMenu);
                    reload(flow, template, opts, &mut r, "quit at the map");
                    let cont = flow.on_ui(&UiAction::PlayCampaign);
                    r.resumes += 1;
                    // Continue lands in the camp (as on arrival); the HUD button reopens the map.
                    if q != Command::Unload || load_stem(&cont) != Some(crate::campaign::HQ_FILE) || flow.state != State::Playing {
                        issue!("quit at the map / Continue: {q:?} then {cont:?} in {:?}", flow.state);
                    }
                    flow.open_map();
                    if flow.state != State::CampaignMap {
                        issue!("Continue in the camp: the map did not reopen ({:?})", flow.state);
                    }
                    if progress(flow) != before {
                        issue!("Continue at the map changed the campaign");
                    }
                }
                if !tried_map_close {
                    // "Return to Sherwood" and M again.
                    tried_map_close = true;
                    flow.map_close();
                    let in_camp = flow.state == State::Playing;
                    flow.open_map();
                    if !in_camp || flow.state != State::CampaignMap {
                        issue!("map close / reopen in the camp failed ({:?})", flow.state);
                    }
                }
                // The active defence: coats of arms first (buy, then convert merry men).
                if let Some(s) = flow.campaign.as_ref().and_then(Campaign::active_strategic).filter(|&s| flow.campaign.as_ref().is_some_and(|c| c.missions[s].kind == MissionType::Defence)) {
                    flow.map_select(s);
                    let (id, can_buy, can_send, can_ambush, before) = {
                        let c = flow.campaign.as_ref().expect("campaign");
                        (
                            c.missions[s].id.clone(),
                            c.can_buy(s),
                            c.can_send_men(s),
                            c.can_ambush(s),
                            (c.blazons, c.money, c.merry_men()),
                        )
                    };
                    if can_buy || can_send {
                        if can_buy {
                            flow.map_click(MapHit::Buy);
                            r.coats_bought += 1;
                        } else {
                            flow.map_click(MapHit::SendMen);
                            if flow.state != State::TeamSelect || !flow.campaign.as_ref().is_some_and(|c| c.sending_men) {
                                issue!("{id}: Swap companions did not open the team screen");
                                break;
                            }
                            flow.team_send();
                            r.men_sent += 1;
                        }
                        let c = flow.campaign.as_ref().expect("campaign");
                        let after = (c.blazons, c.money, c.merry_men());
                        let won = c.done.contains(&id);
                        if won {
                            r.defences_won.push(id.clone());
                            if c.offer.contains(&s) || c.blazons < 0 {
                                issue!("{id}: won defence still on the map");
                            }
                        } else if after.0 <= before.0 || (can_buy && after.1 >= before.1) || (!can_buy && after.2 >= before.2) {
                            issue!("{id}: coat-of-arms action changed nothing ({before:?} -> {after:?})");
                        }
                        r.log.push(format!("{id}: coats {} (money {}, merry men {}){}", after.0, after.1, after.2, if won { ", defence won" } else { "" }));
                        if flow.state != State::CampaignMap {
                            issue!("after a coat-of-arms action: {:?}", flow.state);
                            break;
                        }
                        continue;
                    }
                    if can_ambush {
                        flow.map_click(MapHit::Ambush);
                        let c = flow.campaign.as_ref().expect("campaign");
                        let t = c.tactical_marks();
                        if !c.ambush_view || t.is_empty() || flow.map_pick != t.first().map(|m| m.mission) {
                            issue!("{id}: ambush view did not show the ambush list");
                            break;
                        }
                        r.ambushes += 1;
                        r.log.push(format!("{id}: ambush {}", c.missions[t[0].mission].id));
                        flow.map_confirm(true);
                        if flow.state != State::TeamSelect {
                            issue!("ambush pick did not open the team screen ({:?})", flow.state);
                            break;
                        }
                        continue;
                    }
                }
                let Some(pick) = flow.campaign.as_ref().and_then(|c| c.map_marks().iter().map(|m| m.mission).find(|&i| c.missions[i].playable())) else {
                    issue!("nothing playable on the map ({offer:?})");
                    break;
                };
                flow.map_select(pick);
                if flow.map_pick != Some(pick) {
                    issue!("map pick of mission #{pick} ignored");
                }
                flow.map_confirm(true);
                if flow.state != State::TeamSelect {
                    issue!("Select team did not open the team screen ({:?})", flow.state);
                    break;
                }
            }
            State::TeamSelect => {
                if !tried_team_back {
                    tried_team_back = true;
                    let chosen = flow.campaign.as_ref().and_then(|c| c.chosen.clone());
                    flow.team_back();
                    let back = flow.state == State::CampaignMap && flow.campaign.as_ref().is_some_and(|c| c.chosen.is_none());
                    let idx = chosen.as_deref().and_then(|id| flow.campaign.as_ref()?.missions.iter().position(|m| m.id == id));
                    let reoffered = idx.is_some_and(|i| flow.campaign.as_ref().is_some_and(|c| c.offer.contains(&i)));
                    if !back || !reoffered {
                        issue!("Select another mission did not put {chosen:?} back on the map");
                    }
                    continue;
                }
                let c = flow.campaign.as_mut().expect("campaign");
                let chosen = c.chosen.clone().unwrap_or_default();
                // Fill the team until the mission's PCs and skills are there (the player's job).
                for b in 0..c.band.len() {
                    if c.team_complete() {
                        break;
                    }
                    if !c.team.contains(&b) {
                        if c.team.len() >= crate::campaign::MAX_TEAM
                            && let Some(k) = c.team.iter().rposition(|&x| x != 0)
                        {
                            c.team.remove(k);
                        }
                        c.toggle_member(b);
                    }
                }
                if !c.team_complete() {
                    issue!("{chosen}: no valid team (required PCs {:?}, missing skills {:?}, band {:?})", c.required(), c.missing_skills(), c.band.iter().map(|m| m.rhs()).collect::<Vec<_>>());
                }
                // Assign non-deployed band members to Sherwood production zones so between-mission
                // production (items, combat/archery training, infirmary healing) runs on real turns.
                let spare: Vec<usize> = (0..c.band.len()).filter(|b| !c.team.contains(b)).collect();
                for (k, &b) in spare.iter().enumerate() {
                    if !tested_infirmary && c.band[b].health == 100 {
                        c.band[b].health = 40;
                        c.band[b].state = MemberState::Wounded;
                        c.assign_production(b, Some(ProductionKind::Healing));
                        tested_infirmary = true;
                    } else if c.band[b].health < 100 {
                        c.assign_production(b, Some(ProductionKind::Healing));
                    } else {
                        let zone = match k % 3 {
                            0 => ProductionKind::Arrows,
                            1 => ProductionKind::Combat,
                            _ if c.member_can_archery(b) => ProductionKind::Archery,
                            _ => ProductionKind::Herbs,
                        };
                        c.assign_production(b, Some(zone));
                    }
                }
                // Once Arrows stock has built up, spend 2 arrows from Robin and verify departure restocks him.
                let stock_before = c.production[ProductionKind::Arrows.index()].stock;
                if !tested_restock && stock_before >= 2 && c.team.contains(&0) {
                    tested_restock = true;
                    c.band[0].ammo = Some([10, 0, 6]);
                }
                let file = c.by_id(&chosen).map(|m| m.file.clone());
                let cmd = flow.team_send();
                if tested_restock && !restock_applied {
                    if let Some(c) = flow.campaign.as_ref()
                        && c.band[0].ammo == Some([12, 0, 6])
                        && c.production[ProductionKind::Arrows.index()].stock <= stock_before - 2
                    {
                        restock_applied = true;
                    } else {
                        issue!("{chosen}: departure did not restock Robin's arrows from Sherwood reserve");
                    }
                }
                if load_stem(&cmd) != file.as_deref() || flow.state != State::Briefing {
                    issue!("Send team for {chosen}: {cmd:?} in {:?}", flow.state);
                    break;
                }
            }
            State::Playing if flow.in_hq() => {
                // Arrival is the camp itself: read a new production report (the map's button, or
                // the camp's #239 scroll), then the HUD "Select mission" button.
                if flow.report_unread {
                    if flow.report_button() != Some(true) {
                        issue!("unread production report has no map button");
                    }
                    flow.open_production_report(State::Playing);
                    continue;
                }
                flow.open_map();
                if flow.state == State::Playing {
                    issue!("M in the camp did not open the map");
                    break;
                }
            }
            State::Playing => {
                let stem = flow.mission.clone().unwrap_or_default();
                let Some((id, kind, level_change)) = flow.campaign.as_ref().and_then(|c| c.by_file(&stem)).map(|m| (m.id.clone(), m.kind, m.level_change)) else {
                    issue!("{stem} is not in the mission table");
                    break;
                };
                missions_seen += 1;
                hq_hooked = false;
                // Baseline for the defeat check: the hook may run the script and hand its effects back.
                let before_hook = progress(flow);
                if let Err(e) = hook(flow, &stem) {
                    issue!("{stem}: {e}");
                }
                let epilogue = stem.eq_ignore_ascii_case(OUTRO_FILE);
                // Quit mid-mission, restart the game (campaign.toml) and Continue.
                if opts.quit_every > 0 && missions_seen.is_multiple_of(opts.quit_every) && !epilogue {
                    flow.on_ui(&UiAction::OpenPauseMenu);
                    let q = flow.on_ui(&UiAction::QuitToMainMenu);
                    reload(flow, template, opts, &mut r, "quit mid-mission");
                    let cont = flow.on_ui(&UiAction::PlayCampaign);
                    r.resumes += 1;
                    if q != Command::Unload || load_stem(&cont) != Some(stem.as_str()) || flow.state != State::Briefing {
                        issue!("quit in {stem} / Continue: {q:?} then {cont:?} in {:?}", flow.state);
                        break;
                    }
                    continue;
                }
                // Defeat → retry restores the campaign (only the failure count moves).
                if opts.defeat_every > 0 && missions_seen.is_multiple_of(opts.defeat_every) && defeated.as_deref() != Some(&stem) && !epilogue {
                    defeated = Some(stem.clone());
                    let before = before_hook;
                    // Something the failed attempt did (a recruit) must not stick.
                    if let Some(c) = flow.campaign.as_mut() {
                        c.recruit(1, 5, 5);
                    }
                    flow.mission_over(Outcome::Defeat);
                    let choices = flow.outcome_choices();
                    let expected = if kind == MissionType::Attack {
                        vec![OutcomeChoice::Next, OutcomeChoice::Retry, OutcomeChoice::Menu]
                    } else {
                        vec![OutcomeChoice::Retry, OutcomeChoice::Menu]
                    };
                    if choices != expected {
                        issue!("{stem} defeat screen offers {choices:?}");
                    }
                    let mut after = progress(flow);
                    if let (Some(a), Some(b)) = (after.as_mut(), before.as_ref()) {
                        if a.failed.get(&id).copied().unwrap_or(0) != b.failed.get(&id).copied().unwrap_or(0) + 1 {
                            issue!("{stem} defeat not counted");
                        }
                        a.failed = b.failed.clone();
                        if kind.strategic() {
                            // `FUN_00456540(0)`: level +0x61, state 2, the coats of arms gone.
                            if !a.defeated.contains(&id) || a.blazons != 0 {
                                issue!("{id} defeat not recorded as a strategic loss");
                            }
                            r.strategic_lost.push(id.clone());
                            a.level = b.level;
                            a.defeated = b.defeated.clone();
                            a.done = b.done.clone();
                            a.blazons = b.blazons;
                            a.defence_result = b.defence_result.clone();
                        }
                        if a != b {
                            issue!("{stem} defeat changed the campaign beyond the failure count");
                        }
                    }
                    let cmd = flow.choose(OutcomeChoice::Retry);
                    r.retries += 1;
                    if load_stem(&cmd) != Some(stem.as_str()) || flow.state != State::Briefing {
                        issue!("{stem} retry: {cmd:?} in {:?}", flow.state);
                        break;
                    }
                    r.log.push(format!("{id} lost, retried"));
                    continue;
                }
                let renown = flow.campaign.as_ref().map_or(0, |c| c.renown);
                let defences = |f: &GameFlow| f.campaign.as_ref().map_or(0, |c| c.done.iter().filter(|d| c.by_id(d).is_some_and(|m| m.kind == MissionType::Defence)).count());
                let defences_before = defences(flow);
                // What the level would have given (loot, survivors, an ambush's coat of arms).
                let mut recruits = 0;
                if let Some(c) = flow.campaign.as_mut() {
                    c.money += AUTOPLAY_LOOT;
                    c.survivors = (c.team.len() as u32, 0);
                    if kind == MissionType::Tactical && c.strategic.is_some() {
                        c.blazons += 1;
                    }
                    if let Some(i) = c.missions.iter().position(|m| m.id == id) {
                        recruits = c.victory_recruits(i);
                        c.autoplay_relics(i);
                    }
                }
                let band_before = flow.campaign.as_ref().map_or(0, |c| c.band.len());
                // The mission save carries its campaign (sidecar of the `.rhsav`).
                if let Some(dir) = &opts.save_dir
                    && missions_seen.is_multiple_of(3)
                {
                    check_mission_campaign(flow, dir, &stem, &mut r);
                }
                flow.mission_over(Outcome::Victory);
                if let Some(c) = flow.campaign.as_ref()
                    && c.band.len() < band_before + recruits as usize
                {
                    issue!("{id}: {recruits} recruits expected, band {band_before} -> {}", c.band.len());
                }
                // The rescue scripts' #232 AddPCToGang (scripts do not run to their end here).
                if let Some(c) = flow.campaign.as_mut() {
                    c.band_from_history();
                }
                // An ambush that fills a defence's coats of arms wins it (`FUN_00514730`), with its level.
                let defence_resolved = defences(flow) != defences_before;
                if defence_resolved {
                    r.defences_won.push(flow.campaign.as_ref().and_then(|c| c.defence_result.as_ref().map(|d| d.0.clone())).unwrap_or_default());
                }
                let c = flow.campaign.as_ref().expect("campaign");
                if !c.done.contains(&id) || c.renown != renown + 1 {
                    issue!("{id} victory not recorded");
                }
                if level_change[0] != 0xff && !defence_resolved && !(c.level == Some(level_change[0]) || (level_change[0] == 9 && c.outro_due())) {
                    issue!("{id} victory set level {:?}, table says {}", c.level, level_change[0]);
                }
                if kind == MissionType::Story && c.offer.iter().any(|&i| c.missions[i].id == id) {
                    issue!("{id} offered again after its victory");
                }
                wins += 1;
                r.played.push(id.clone());
                r.log.push(format!("{id} ({stem}) won; level {:?}, band {}", c.level, c.band.len()));
                if opts.save_every > 0 && wins.is_multiple_of(opts.save_every) {
                    reload(flow, template, opts, &mut r, &format!("after {id}"));
                }
                let over = flow.campaign.as_ref().is_some_and(Campaign::over);
                let choices = flow.outcome_choices();
                if over != !choices.contains(&OutcomeChoice::Next) {
                    issue!("{id} victory screen offers {choices:?} (campaign over: {over})");
                }
                let cmd = flow.choose(if over { OutcomeChoice::Menu } else { OutcomeChoice::Next });
                if over {
                    if cmd != Command::Unload || flow.state != State::Menu {
                        issue!("the end did not go back to the menu: {cmd:?}");
                    }
                } else if cmd == Command::None {
                    issue!("{id}: Next did nothing");
                    break;
                }
            }
            State::Menu => {
                let over = flow.campaign.as_ref().is_some_and(Campaign::over);
                if !over {
                    issue!("back at the main menu before the end");
                }
                r.finished = over;
                break;
            }
            s => {
                issue!("unexpected state {s:?}");
                break;
            }
        }
    }
    if steps >= opts.max_steps {
        issue!("step cap reached ({steps})");
    }
    // The end: every story mission, the outro movie, the epilogue, "Continue" has nothing left.
    if let Some(c) = flow.campaign.as_ref() {
        let missing: Vec<&str> = c.missions.iter().filter(|m| m.kind == MissionType::Story && m.playable() && !c.done.contains(&m.id)).map(|m| m.id.as_str()).collect();
        if !missing.is_empty() {
            issue!("story missions never played: {missing:?}");
        }
        if !r.played.last().is_some_and(|id| c.by_id(id).is_some_and(|m| m.file.eq_ignore_ascii_case(OUTRO_FILE))) {
            issue!("the epilogue ({OUTRO_FILE}) was not the last mission: {:?}", r.played.last());
        }
        if r.production_reports == 0 || r.production_items_made == 0 {
            issue!("Sherwood production did not run (reports={}, items={})", r.production_reports, r.production_items_made);
        }
        // Members start from their profile base (campaign v5), so compare against it.
        if !c.band.iter().any(|m| m.exp_progress != [0, 0] || (0..2).any(|k| m.exp[k] > c.base_experience(m.profile)[k])) {
            issue!("Sherwood training did not raise any band member's combat/archery experience");
        }
        if tested_infirmary && !infirmary_healed {
            issue!("Sherwood infirmary did not heal the wounded member between missions");
        }
        if tested_restock && !restock_applied {
            issue!("Sherwood arrow reserve did not restock Robin on mission departure");
        }
    }
    if flow.cinematics && !r.cinematics.iter().any(|c| c == "Outro") {
        issue!("the outro movie never played");
    }
    if r.finished && flow.on_ui(&UiAction::PlayCampaign) != Command::None {
        issue!("Continue after the end still starts something");
    }
    r
}

fn sorted(s: &std::collections::HashSet<String>) -> Vec<&str> {
    let mut v: Vec<&str> = s.iter().map(String::as_str).collect();
    v.sort();
    v
}

/// Save `campaign.toml`, read it back into a fresh campaign (as a restarted game would) and swap it in.
fn reload(flow: &mut GameFlow, template: &Campaign, opts: &WalkOptions, r: &mut WalkReport, when: &str) {
    let Some(dir) = opts.save_dir.as_ref() else { return };
    let Some(c) = flow.campaign.as_ref() else { return };
    let path = dir.join("campaign.toml");
    let res = crate::save::save_campaign_to(&path, c).and_then(|()| crate::save::load_campaign_from(&path));
    match res {
        Ok(p) => {
            let mut fresh = template.clone();
            fresh.reset(1);
            p.apply_to(&mut fresh);
            let (a, b) = (CampaignProgress::from_campaign(c), CampaignProgress::from_campaign(&fresh));
            r.saves_checked += 1;
            if a != b {
                let m = format!("campaign.toml {when}: reloaded progress differs:\n  saved  {a:?}\n  loaded {b:?}");
                r.log.push(format!("ISSUE: {m}"));
                r.issues.push(m);
            }
            flow.campaign = Some(fresh);
        }
        Err(e) => {
            let m = format!("campaign.toml {when}: {e:#}");
            r.issues.push(m);
        }
    }
}

/// Mission save sidecar round trip: the live and mission-start campaign come back unchanged.
fn check_mission_campaign(flow: &GameFlow, dir: &std::path::Path, stem: &str, r: &mut WalkReport) {
    use crate::save::campaign::{MissionCampaign, load_mission_campaign, save_mission_campaign};
    let Some(c) = flow.campaign.as_ref() else { return };
    let slot = dir.join("walk.rhsav");
    let m = MissionCampaign { mission: stem.to_string(), start: Some(CampaignProgress::from_campaign(c)), live: CampaignProgress::from_campaign(c) };
    match save_mission_campaign(&slot, &m).and_then(|()| load_mission_campaign(&slot)) {
        Ok(Some(back)) if back == m => r.saves_checked += 1,
        Ok(back) => r.issues.push(format!("mission save campaign round trip in {stem}: {back:?}")),
        Err(e) => r.issues.push(format!("mission save campaign in {stem}: {e:#}")),
    }
}

fn check_settings(dir: &std::path::Path, r: &mut WalkReport) {
    let mut s = MenuSettings::default();
    s.display_outlines = !s.display_outlines;
    let path = dir.join("settings.toml");
    match crate::save::save_settings_to(&path, &s).and_then(|()| crate::save::load_settings_from(&path)) {
        Ok(back) if back == s => r.saves_checked += 1,
        Ok(back) => r.issues.push(format!("settings.toml round trip: {s:?} -> {back:?}")),
        Err(e) => r.issues.push(format!("settings.toml: {e:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    /// The whole campaign through the state machine, with save/reload, defeats, quits and the
    /// cinematics, for a few seeds (random appearance on).
    #[test]
    fn campaign_plays_from_new_game_to_the_outro() {
        let Some(gd) = test_game_data() else { return };
        let template = Campaign::load(&gd, 1).unwrap();
        let dir = std::env::temp_dir().join(format!("rh-playthrough-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for seed in [1, 7, 42] {
            let mut c = template.clone();
            c.reset(seed);
            let mut flow = GameFlow::new(Some(c));
            let opts = WalkOptions { save_dir: Some(dir.clone()), ..Default::default() };
            let r = walk(&mut flow, &template, &opts, &mut |_, _| Ok(()));
            if std::env::var_os("RH_PLAYTHROUGH_LOG").is_some() {
                eprintln!("seed {seed}:\n{}", r.log.join("\n"));
            }
            assert!(r.issues.is_empty(), "seed {seed}: {:#?}\n{}", r.issues, r.log.join("\n"));
            assert!(r.finished, "seed {seed}");
            assert_eq!(r.cinematics, ["Intro", "Outro"], "seed {seed}");
            assert!(r.retries > 0 && r.resumes > 0 && r.saves_checked > 2, "seed {seed}: {r:?}");
            assert_eq!(r.played.first().map(String::as_str), Some("HA"));
            assert_eq!(r.played.last().map(String::as_str), Some("EY"));
            // The strategic chain: DB, DC and DD defended, AB and AC taken, on the way to H12.
            for id in ["DB", "DC", "DD"] {
                assert!(r.defences_won.iter().any(|d| d == id), "seed {seed}: {id} not defended: {:?}", r.defences_won);
            }
            for id in ["AB", "AC"] {
                assert!(r.played.iter().any(|p| p == id), "seed {seed}: {id} not played");
            }
            assert!(r.coats_bought + r.men_sent > 0, "seed {seed}: {r:?}");
            assert!(r.production_reports > 0 && r.production_items_made > 0, "seed {seed}: {r:?}");
        }
        // Without cinematics (or without ffmpeg) the flow goes straight on.
        let mut c = template.clone();
        c.reset(3);
        let mut flow = GameFlow::new(Some(c));
        flow.cinematics = false;
        let r = walk(&mut flow, &template, &WalkOptions::default(), &mut |_, _| Ok(()));
        assert!(r.issues.is_empty() && r.finished && r.cinematics.is_empty(), "{:#?}", r.issues);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
