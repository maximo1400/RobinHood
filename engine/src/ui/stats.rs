//! RHMissionStat.cpp [bin] 0x54cf60..0x54e45b, 0x528e00..0x52a340. Summary at engine+0x4a5c
//! (vtable 0x679bc4 → 0x54e090). Money +0x04 raised, +0x08 initial ZORG, +0x0c actor wealth.
//! Enemies +0x10 spared / +0x14 total. Recruits +0x18 (FUN_004e3260), deaths +0x1c PCs
//! (0x493cc6) / +0x20 allies (0x4a2577). Joined names +0x28 (#232 0x57b066), minus deaths.
//! Score +0x24 (0x450b60) awards +50 per kill (0x4a5a3d), +70 per living KO/tied enemy
//! on victory (0x4e3315), +1000 non-ambush victory (0x4e33be), coffer × 10 / 100 (0x497a68),
//! +1000 relic (0x497ae6), +100 level-up (0x49fcbb). Seconds 0x50e824 → HH:MM 0x5e2bf0.
//! 0x529ab0 shows .red debrief (0x529e60) then stats (0x52a090 → 0x528e00,
//! Level.res TEXT 0xf443b [73..=85]) on PIC 0x93.

use super::assets::{BTTN_MENU, PIC_DIVIDER, PIC_PAUSE_SCROLL, RectI, WidgetState, format_text, menu_text_or};
use super::paint::Ui;
use crate::game::{OutcomeChoice, PanelButton};
use crate::script::host::Outcome;
use crate::formats::bfn::BitmapFont;
use crate::text::{TextSystem, block_height};
use anyhow::Result;
use sdl3::render::RenderTarget;

/// Score awarded per hostile enemy soldier killed (`0x4a5a3d`: `0x32`) **[bin]**.
pub const SCORE_ENEMY_KILLED: i32 = 50;
/// Score awarded per living hostile enemy soldier KO'd or tied at victory (`0x4e3315`: `0x46`) **[bin]**.
pub const SCORE_ENEMY_NEUTRALIZED: i32 = 70;
/// Score awarded on winning a non-ambush mission (`0x4e33be`: `0x3e8`, `mission_type != 3`) **[bin]**.
pub const SCORE_MISSION_WIN_BONUS: i32 = 1000;
/// Score awarded per royal treasure / relic collected (`0x497ae6`: `0x3e8`) **[bin]**.
pub const SCORE_RELIC_BONUS: i32 = 1000;
/// Score awarded per hero experience level-up (`0x49fcbb`: `0x64`) **[bin]**.
pub const SCORE_LEVEL_UP_BONUS: i32 = 100;

/// Score awarded for collecting a money coffer of `amount` gold (`0x497a68..0x497a83`) **[bin]**.
pub const fn coffer_score(amount: i32) -> i32 {
    amount * 10 / 100
}

/// `PC_PROFILES` (`0..=6`) display name in `Level.res TEXT 0xf443b` **[data]**.
pub fn pc_profile_display_name(sys: &TextSystem, profile: u32) -> &str {
    const NAMES: [(usize, &str); 8] = [
        (144, "Robin Hood"),
        (145, "Robin Town"),
        (147, "Little John"),
        (148, "Friar Tuck"),
        (150, "Stuteley"),
        (146, "Will Scarlet"),
        (149, "Maid Marian"),
        (98, "Merry Man"),
    ];
    let (idx, name) = NAMES[(profile as usize).min(7)];
    menu_text_or(sys, idx, name)
}

/// Duration as `HH:MM` (`%02i:%02i`, `Game.exe` `0x5e2bf0`) **[bin]**.
pub fn format_duration_hhmm(secs: u32) -> String {
    format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// End-of-mission statistics snapshot mirroring `RHMissionStat` (`0x54cf60..0x54e45b`) **[bin]**.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissionStats {
    pub outcome: Outcome,
    /// Gold collected during the mission (`RHMissionStat +0x04`).
    pub money_raised: i32,
    /// Initial gold in `ZORG` money coffers (`RHMissionStat +0x08`).
    pub money_in_coffers: u32,
    /// Initial gold carried by civilians and soldiers (`RHMissionStat +0x0c`).
    pub money_on_characters: u32,
    /// Hostile enemy soldiers alive at mission end (`RHMissionStat +0x10`).
    pub lives_spared: u32,
    /// Total hostile enemy soldiers in the mission (`RHMissionStat +0x14`).
    pub total_enemies: u32,
    /// Hostile enemy soldiers killed in the mission (for score breakdown & campaign totals).
    pub enemies_killed: u32,
    /// Living hostile enemy soldiers knocked out or tied at mission end (`+70` score on victory).
    pub enemies_neutralized: u32,
    /// Generic recruits earned on victory (`RHMissionStat +0x18`, 0 on defeat).
    pub new_men_recruited: u32,
    pub merry_men_lost: u32,
    pub allied_soldiers_lost: u32,
    pub mission_score: i32,
    /// Elapsed mission duration in whole seconds (campaign value 6, `0x50e824`).
    pub duration_secs: u32,
    /// Named PC profiles recruited via `#232 AddPCToGang` who survived (`RHMissionStat +0x28`).
    pub joined_profiles: Vec<u32>,
    /// Running campaign total score (`TEXT[79]`), when played in campaign mode.
    pub campaign_total_score: Option<i32>,
    /// Running campaign percentage of spared lives (`TEXT[81]`), when played in campaign mode.
    pub campaign_spared_pct: Option<u32>,
    /// Running campaign total mission time in seconds (`TEXT[83]`), when played in campaign mode.
    pub campaign_total_duration_secs: Option<u32>,
}

impl MissionStats {
    /// The summary lines of `RHMissionStat::BuildSummary` (`0x54e090`) **[bin]**, then the campaign
    /// totals (`0x55d370`).
    pub fn format_summary_lines(&self, sys: &TextSystem) -> Vec<String> {
        let t = |idx, english, args: &[&dyn std::fmt::Display]| format_text(menu_text_or(sys, idx, english), args);
        let mut lines = Vec::new();
        if self.money_raised != 0 {
            lines.push(t(73, "You have raised: £%i.", &[&self.money_raised]));
        }
        let money = self.money_in_coffers.saturating_add(self.money_on_characters);
        if money > 0 {
            let text = "Money in this level: £%i\n(£%i in the coffers, £%i on characters).";
            let text = t(85, text, &[&money, &self.money_in_coffers, &self.money_on_characters]);
            lines.extend(text.split('\n').map(str::to_string));
        }
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(t(74, "Lives spared: %i (%i).", &[&self.lives_spared, &self.total_enemies]));
        let new_men = self.new_men_recruited.saturating_add(self.joined_profiles.len() as u32);
        lines.push(t(75, "New Men: %i.", &[&new_men]));
        let joined = menu_text_or(sys, 76, "has joined the band!");
        lines.extend(self.joined_profiles.iter().map(|&p| format!("{} {joined}", pc_profile_display_name(sys, p))));
        lines.push(t(77, "Merry Men lost in combat: %i.", &[&self.merry_men_lost]));
        if self.allied_soldiers_lost > 0 {
            lines.push(t(84, "Allied soldiers lost in combat: %i.", &[&self.allied_soldiers_lost]));
        }
        lines.push(String::new());
        lines.push(t(78, "Score for this mission: %i.", &[&self.mission_score]));
        lines.push(t(80, "Duration of the mission: %s.", &[&format_duration_hhmm(self.duration_secs)]));
        let totals = campaign_total_lines(sys, self.campaign_total_score, self.campaign_spared_pct, self.campaign_total_duration_secs);
        if !totals.is_empty() {
            lines.push(String::new());
        }
        lines.extend(totals);
        lines
    }
}

/// Running campaign totals (`0x55d370`, `0x5a1900`).
pub fn campaign_total_lines(sys: &TextSystem, score: Option<i32>, spared_pct: Option<u32>, secs: Option<u32>) -> Vec<String> {
    let score = score.map(|v| format_text(menu_text_or(sys, 79, "Your total score is %i."), &[&v]));
    let spared = spared_pct.map(|v| format_text(menu_text_or(sys, 81, "Total percentage of spared lives : %i."), &[&v]));
    let time = secs.map(|v| format_text(menu_text_or(sys, 83, "Total time spent on missions: %s."), &[&format_duration_hhmm(v)]));
    [score, spared, time].into_iter().flatten().collect()
}

/// Spacing of a [`scroll_page`].
pub struct PageLayout {
    /// Under the title and under the divider.
    pub gaps: (i32, i32),
    /// Body margin left and right, and below.
    pub margin: (i32, i32),
    pub blank: i32,
    pub line_gap: i32,
    pub paragraph_gap: i32,
    /// Button width: padding around the label, and minimum.
    pub button: (i32, i32),
}

impl PageLayout {
    /// For a list of `lines` short lines: closer together when there are more than `many`, so that
    /// they fit on the scroll.
    pub fn list(lines: usize, many: usize) -> Self {
        let (blank, gap) = if lines > many { (5, 1) } else { (8, 2) };
        Self { gaps: (2, 5), margin: (50, 82), blank, line_gap: gap, paragraph_gap: gap, button: (28, 112) }
    }
}

/// A page on the scroll `PIC 0x93` (title from `0x528e00`): title, subtitle, divider, body and a row
/// of buttons, which it returns.
pub fn scroll_page<T: RenderTarget, A: Copy>(
    ui: &mut Ui<T>,
    layout: &PageLayout,
    (title, subtitle): (&str, &str),
    body: &[String],
    items: &[(A, &str)],
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<A>>> {
    let (view_w, view_h) = ui.view();
    let page = RectI::new(0, 0, view_w, view_h).centre(496, 463);
    let (base, button_font) = (ui.sys.font("Debrief"), ui.sys.font("MenuButtonEnabled"));
    let title_font = ui.sys.font("MissionTitle");
    let divider = ui.sys.pic(PIC_DIVIDER).map_or(0, |p| p.height as i32 + layout.gaps.1);
    // The largest text that fits [eng].
    let mut font = ui.tex.scaled_font(base, 1.);
    for scale in [1.25, 1.12] {
        let larger = ui.tex.scaled_font(base, scale);
        let line = larger.height as i32;
        let head = 30 + title_font.height as i32 + layout.gaps.0 + if subtitle.trim().is_empty() { 0 } else { line + 3 } + divider;
        let mut h = 0;
        for text in body {
            h += if text.trim().is_empty() {
                layout.blank
            } else {
                let lines = ui.wrap(&larger, text, page.w - 2 * layout.margin.0, None).len();
                block_height(&larger, lines, layout.line_gap).max(line) + layout.paragraph_gap
            };
        }
        if head + h <= page.h - layout.margin.1 {
            font = larger;
            break;
        }
    }
    let font: &BitmapFont = &font;
    ui.dim(145)?;
    ui.pic(PIC_PAUSE_SCROLL, page.x, page.y)?;

    let mut y = page.y + 30;
    ui.centered_at(title_font, title, page, y)?;
    y += title_font.height as i32 + layout.gaps.0;
    if !subtitle.trim().is_empty() {
        ui.centered_at(font, subtitle, page, y)?;
        y += font.height as i32 + 3;
    }
    if let Some(div) = ui.sys.pic(PIC_DIVIDER) {
        ui.pic(PIC_DIVIDER, page.x + (page.w - div.width as i32) / 2, y)?;
        y += div.height as i32 + layout.gaps.1;
    }

    let bottom = page.y + page.h - layout.margin.1;
    for line in body {
        if y >= bottom {
            break;
        }
        if line.trim().is_empty() {
            y += layout.blank;
            continue;
        }
        let r = RectI::new(page.x + layout.margin.0, y, page.w - 2 * layout.margin.0, bottom - y);
        y += ui.wrapped(font, line, r, layout.line_gap)?.max(font.height as i32) + layout.paragraph_gap;
    }

    const GAP: i32 = 8;
    let gaps = GAP * (items.len() as i32 - 1);
    let room = page.w - 48;
    let mut widths: Vec<i32> = items.iter().map(|(_, s)| (button_font.measure_line(s) + layout.button.0).max(layout.button.1)).collect();
    let sum: i32 = widths.iter().sum();
    if sum + gaps > room {
        widths.iter_mut().for_each(|w| *w = (*w * (room - gaps) / sum).max(70));
    }
    let mut x = page.x + (page.w - widths.iter().sum::<i32>() - gaps) / 2;
    let mut out = Vec::new();
    for (&(action, label), w) in items.iter().zip(widths) {
        let r = RectI::new(x, page.y + page.h - 74, w, 36);
        ui.bttn_in(BTTN_MENU, WidgetState::of(r.contains(mouse.0, mouse.1), false), r)?;
        ui.centered(button_font, label, r)?;
        out.push(PanelButton { rect: r.into(), action });
        x += w + GAP;
    }
    Ok(out)
}

/// "Mission won" / "Mission lost" (`0x52a300`) **[bin]**.
fn outcome_title(sys: &TextSystem, outcome: Outcome) -> &str {
    match outcome {
        Outcome::Victory => menu_text_or(sys, 24, "Mission won"),
        Outcome::Defeat => menu_text_or(sys, 25, "Mission lost"),
    }
}

/// Page 1 of the end of a mission: the `.red` debrief text (`0x529e60`) and "Continue".
pub fn draw_debrief_scroll<T: RenderTarget>(
    ui: &mut Ui<T>,
    outcome: Outcome,
    subtitle: &str,
    body: &str,
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<OutcomeChoice>>> {
    let sys = ui.sys;
    let blank = (sys.font("Debrief").height as i32 / 2).max(5);
    let layout = PageLayout { margin: (38, 78), blank, line_gap: 1, paragraph_gap: 4, ..PageLayout::list(0, 0) };
    let body: Vec<String> = body.split('\n').map(str::to_string).collect();
    let items = [(OutcomeChoice::Continue, menu_text_or(sys, 9, "Continue"))];
    scroll_page(ui, &layout, (outcome_title(sys, outcome), subtitle), &body, &items, mouse)
}

/// Page 2: the statistics (`0x52a090` → `0x528e00`) and the ways on.
pub fn draw_stats_screen<T: RenderTarget>(
    ui: &mut Ui<T>,
    stats: &MissionStats,
    subtitle: &str,
    choices: &[OutcomeChoice],
    mouse: (f32, f32),
) -> Result<Vec<PanelButton<OutcomeChoice>>> {
    let sys = ui.sys;
    let lines = stats.format_summary_lines(sys);
    let label = |&c: &OutcomeChoice| {
        (c, match c {
            OutcomeChoice::Continue => menu_text_or(sys, 9, "Continue"),
            OutcomeChoice::Next if stats.outcome == Outcome::Defeat => "Return to Sherwood",
            OutcomeChoice::Next => "Next mission",
            OutcomeChoice::Retry => "Retry",
            OutcomeChoice::Menu => "Main menu",
        })
    };
    let items: Vec<_> = choices.iter().map(label).collect();
    scroll_page(ui, &PageLayout::list(lines.len(), 12), (outcome_title(sys, stats.outcome), subtitle), &lines, &items, mouse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::ui::paint::headless;

    #[test]
    fn coffer_score_and_duration_match_binary() {
        for (gold, score) in [(100, 10), (500, 50), (2500, 250), (5000, 500)] {
            assert_eq!(coffer_score(gold), score);
        }
        for (secs, text) in [(0, "00:00"), (59, "00:00"), (60, "00:01"), (3665, "01:01"), (45296, "12:34")] {
            assert_eq!(format_duration_hhmm(secs), text);
        }
    }

    fn sample() -> MissionStats {
        MissionStats {
            money_raised: 750,
            money_in_coffers: 500,
            money_on_characters: 320,
            lives_spared: 14,
            total_enemies: 18,
            enemies_killed: 4,
            enemies_neutralized: 6,
            new_men_recruited: 2,
            allied_soldiers_lost: 1,
            mission_score: 1670,
            duration_secs: 425,
            joined_profiles: vec![2],
            campaign_total_score: Some(2670),
            campaign_spared_pct: Some(77),
            campaign_total_duration_secs: Some(900),
            ..MissionStats::default()
        }
    }

    #[test]
    fn summary_lines_use_retail_level_res_strings() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let text = sample().format_summary_lines(&sys).join("\n");
        let wanted = ["750", "820", "500", "320", "14 (18)", "New Men: 3", "Little John", "1670", "00:07", "2670", "77", "00:15"];
        for part in wanted {
            assert!(text.contains(part), "{part} missing:\n{text}");
        }
    }

    #[test]
    fn debrief_and_stats_screens_return_their_buttons() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mouse = (512.0, 560.0);
        let (_, rgba) = headless(&sys, (1024, 768), |ui| {
            let buttons = draw_debrief_scroll(ui, Outcome::Victory, "Lincoln", "You have rescued Stuteley.", mouse)?;
            assert!(matches!(buttons[..], [PanelButton { action: OutcomeChoice::Continue, .. }]));
            let choices = [OutcomeChoice::Next, OutcomeChoice::Retry, OutcomeChoice::Menu];
            let buttons = draw_stats_screen(ui, &sample(), "Lincoln", &choices, mouse)?;
            assert_eq!(buttons.iter().map(|b| b.action).collect::<Vec<_>>(), choices);
            Ok(())
        });
        assert!(rgba.chunks(4).any(|p| p[..3].iter().any(|&c| c > 40)));
    }
}
