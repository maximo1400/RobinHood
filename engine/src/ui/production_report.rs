//! Sherwood #239 Debrief [bin] 0x57b160 → 0x5a1c30 BuildProductionReport → 0x53a000 → 0x539530.
//! Debrief font 0x57b184, PopupScroll fallback 0x53964e, MissionTitle 0x6b0a50.
//! Level.res TEXT 0xf443b. Items 0..=8 (0x5a1550, 0x5a1370 table 0x5a152c)
//! credit leaders only with >1 workers (0x5a168b), reserve suffix 0x5a1749.
//! Training/healing 9..=11 (0x5a1f80) exclude the leader from worker counts
//! (0x5a1fd6..0x5a1fda) and always credit a present leader. Empty result 0x5a1d0d, totals 0x5a1900.

use super::assets::{format_text, menu_text_or};
use super::paint::Ui;
use super::stats::{PageLayout, campaign_total_lines, pc_profile_display_name, scroll_page};
use crate::campaign::{FIRST_MERRY_MAN, ProductionKind, ProductionReport};
use crate::game::PanelButton;
use crate::text::TextSystem;
use anyhow::Result;
use sdl3::render::RenderTarget;

/// `Level.res TEXT 0xf443b` line of sector `kind`: items (`0x5a1370` jump table `0x5a152c`),
/// training and healing (`0x5a1fb2..0x5a1fd0`) **[bin]**.
fn report_text(kind: ProductionKind) -> Option<(usize, &'static str)> {
    use ProductionKind::*;
    Some(match kind {
        Arrows => (89, "Arrows: %i"),
        Apples => (90, "Apples: %i"),
        Wasps => (91, "Wasps Nests: %i"),
        Meat => (92, "Legs of Meat: %i"),
        Herbs => (93, "Medicinal Herbs: %i"),
        Stones => (94, "Stones: %i"),
        Ale => (95, "Ale: %i"),
        Nets => (96, "Nets: %i"),
        Purses => (97, "Purses: %i"),
        Combat => (68, "Merry Men trained in combat: %i"),
        Archery => (69, "Merry Men trained in archery: %i"),
        Healing => (70, "Merry Men treated: %i"),
        Trophies => return None,
    })
}

/// The lines of the report (`0x5a1c30`, totals `0x5a1900`) **[bin]**.
pub fn format_report_lines(report: &ProductionReport, sys: &TextSystem) -> Vec<String> {
    let t = |idx, english| menu_text_or(sys, idx, english);
    let count = |kind, n: &dyn std::fmt::Display| report_text(kind).map(|(idx, english)| format_text(t(idx, english), &[n]));
    let led_by = |leader| format_text(t(87, " under the leadership of %s"), &[&pc_profile_display_name(sys, leader)]);

    let mut lines = vec![t(72, "We have produced:").to_string()];
    if report.is_empty() {
        lines[0] += &format!(" {}", t(329, "Nothing"));
    }
    for entry in &report.items {
        let Some(mut line) = count(entry.kind, &entry.produced) else { continue };
        if entry.workers >= 1 {
            let men = if entry.workers == 1 { t(98, "Merry Man") } else { t(99, "Merry Men") };
            line += &format!(" {} {} {men}", t(86, "thanks to"), entry.workers);
        }
        line.extend(entry.leader.filter(|_| entry.workers > 1).map(led_by));
        if entry.reserve_full {
            line += &format!(" {}", t(71, "(the reserve is full)"));
        }
        lines.push(line + ".");
    }
    for act in &report.activities {
        let Some(mut line) = count(act.kind, &act.men) else { continue };
        line.extend(act.leader.map(led_by));
        lines.push(line + ".");
    }
    lines.extend(auto_jobs_line(report, |p| pc_profile_display_name(sys, p).to_string()));
    lines.push(String::new());
    lines.extend(campaign_total_lines(sys, Some(report.total_score), Some(report.spared_pct), Some(report.total_duration_secs)));
    lines
}

/// Short name of a workplace for the camp-job line and the Sherwood hover label **[eng]**.
pub fn workplace_name(kind: ProductionKind) -> &'static str {
    use ProductionKind::*;
    match kind {
        Arrows => "Arrows",
        Purses => "Purses",
        Stones => "Stones",
        Apples => "Apples",
        Ale => "Ale",
        Meat => "Legs of meat",
        Herbs => "Medicinal herbs",
        Nets => "Nets",
        Wasps => "Wasps' nests",
        Archery => "Archery training",
        Combat => "Combat training",
        Healing => "Infirmary",
        Trophies => "Royal treasures",
    }
}

/// `names` followed by "1 Merry Man" or "`men` Merry Men".
pub fn with_merry_men(mut names: Vec<String>, men: usize) -> Vec<String> {
    match men {
        0 => {}
        1 => names.push("1 Merry Man".to_string()),
        n => names.push(format!("{n} Merry Men")),
    }
    names
}

/// The automatic camp jobs of the last departure as one report line **[eng]**: "Jobs given out
/// when the team left: Infirmary: Robin Hood; Arrows: 2 Merry Men." (`None` when there were none).
pub fn auto_jobs_line(report: &ProductionReport, name: impl Fn(u32) -> String) -> Option<String> {
    let group = |(kind, who): &(ProductionKind, Vec<u32>)| {
        let heroes: Vec<String> = who.iter().filter(|&&p| p < FIRST_MERRY_MAN).map(|&p| name(p)).collect();
        let men = who.len() - heroes.len();
        format!("{}: {}", workplace_name(*kind), with_merry_men(heroes, men).join(", "))
    };
    let groups: Vec<String> = report.auto_jobs.iter().map(group).collect();
    (!groups.is_empty()).then(|| format!("Jobs given out when the team left: {}.", groups.join("; ")))
}

/// Draw the report (`0x539530`) **[bin]**; returns its "OK" button.
pub fn draw_production_report<T: RenderTarget>(ui: &mut Ui<T>, report: &ProductionReport, mouse: (f32, f32)) -> Result<Vec<PanelButton<()>>> {
    let sys = ui.sys;
    let lines = format_report_lines(report, sys);
    let layout = PageLayout { gaps: (4, 6), margin: (44, 82), button: (40, 120), ..PageLayout::list(lines.len(), 11) };
    scroll_page(ui, &layout, ("Sherwood", ""), &lines, &[((), menu_text_or(sys, 332, "OK"))], mouse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::{ProductionActivityEntry, ProductionItemEntry};
    use crate::gamedata::test_game_data;
    use crate::ui::paint::headless;

    #[test]
    fn report_formatting_matches_binary_templates() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        // Each line must contain these parts (a leading `!`: must not).
        let check = |report: &ProductionReport, wanted: &[&[&str]]| {
            let lines = format_report_lines(report, &sys);
            assert_eq!(lines.len(), wanted.len(), "{lines:?}");
            for (line, parts) in lines.iter().zip(wanted) {
                for part in *parts {
                    let has = part.strip_prefix('!').map_or_else(|| line.contains(part), |p| !line.contains(p));
                    assert!(has, "{part:?} in {line:?}");
                }
            }
        };
        let empty = ProductionReport { total_score: 2500, spared_pct: 92, total_duration_secs: 3720, ..Default::default() };
        check(&empty, &[&["We have produced:", "Nothing"], &[], &["2500"], &["92"], &["01:02"]]);

        let item = |kind, produced, workers, leader, reserve_full| ProductionItemEntry {
            kind,
            produced,
            stock: 50,
            workers,
            leader: Some(leader),
            reserve_full,
        };
        let activity = |kind, men, leader| ProductionActivityEntry { kind, men, leader, amount: 180 };
        let full = ProductionReport {
            items: vec![item(ProductionKind::Arrows, 13, 3, 0, true), item(ProductionKind::Herbs, 3, 1, 6, false)],
            activities: vec![
                activity(ProductionKind::Archery, 2, Some(0)),
                activity(ProductionKind::Combat, 1, None),
                activity(ProductionKind::Healing, 1, Some(3)),
            ],
            total_score: 4800,
            spared_pct: 88,
            total_duration_secs: 5400,
            auto_jobs: Vec::new(),
        };
        check(&full, &[
            &["We have produced:", "!Nothing"],
            &["Arrows: 13", "3 Merry Men", "Robin Hood", "(the reserve is full)"],
            // `0x5a1693`: no leadership with a single worker.
            &["Medicinal Herbs: 3", "1 Merry Man", "!leadership"],
            &["trained in archery: 2", "Robin Hood"],
            &["trained in combat: 1", "!leadership"],
            &["treated: 1", "Friar Tuck"],
            &[],
            &["4800"],
            &["88"],
            &["01:30"],
        ]);
        let (buttons, _) = headless(&sys, (1024, 768), |ui| draw_production_report(ui, &full, (512.0, 560.0)));
        assert_eq!(buttons.len(), 1);
    }
}
