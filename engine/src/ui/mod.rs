//! HUD, menus and shared DEFAULT.RES textures. Menu labels use TEXT 0xF443B.

pub mod assets;
pub mod dagger;
pub mod campaign_map;
pub mod cheats;
pub mod dialogue;
mod faces;
pub(crate) mod icons;
mod glyphs;
pub mod hud;
pub mod leave_prompt;
pub mod loading;
pub mod menu;
pub mod paint;
pub mod production_report;
pub mod stats;
pub mod workplaces;

pub use crate::accessibility::ColorPalette;
pub use assets::{RectI, WidgetState};
pub use hud::{CursorKind, Hud, hero_portrait, pc_name};
pub use loading::LoadingScreen;
pub use menu::{Difficulty, KeySet, Menu, MenuScreen, MenuSettings, SaveLoadMode, UiScale};
pub use paint::{Ui, UiTextures};
pub use stats::MissionStats;

#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    MoveCamera(f32, f32),
    /// Go back to an earlier moment of the mission (F6) **[eng]**.
    Rewind,
    /// Adjust camera zoom by `delta` (`ZoomIn` / `ZoomOut`).
    ZoomDelta(f32),
    SelectHero(usize),
    SelectAllHeroes,
    SetCrouch(bool),
    ToggleEnemyFov,
    ToggleWalkOverlay,
    ToggleMinimap,
    OpenCampaignMap,
    ToggleObjectives,
    /// Arm (or put away) action slot `0..=2` of the selected heroes, like keys G/H/J.
    ArmActionSlot(usize),
    /// Arm (or put away) slot `.1` of hero sprite `.0` (a HUD slot button; with several heroes
    /// selected each one shows his own slots).
    ArmHeroSlot(usize, usize),
    DisarmHeroSlot(usize),
    CenterOnHero(usize),
    SoundHorn,
    LaunchQuickAction(Option<usize>, usize),
    ClearQuickAction(Option<usize>, usize),
    /// Plan QuickAction slot `.0` (a portrait slot button clicked while planning), or toggle plan
    /// mode on the first free slot when `None`.
    PlanQuickAction(Option<usize>),
    /// Clover button on a lucky hero's portrait (`0x5d8353` → `FUN_004a05a0`).
    CloverRevive(usize),
    /// "Send a merry man" on the portrait of a fallen one (`0x5d8392`, message 0x27).
    CallReinforcement(usize),
    /// The HUD leave button after a victory (`0x510a8b`): ask "leave now?" again.
    LeaveMission,
    OpenPauseMenu,
    ResumeGame,
    /// "Play!" / "Continue": start or continue the campaign with its next mission (`crate::campaign`).
    PlayCampaign,
    /// "New game": reset campaign progress and start from the first mission.
    NewCampaign,
    StartMission(String),
    RestartMission,
    SaveSlot(crate::save::SaveSlot),
    LoadSlot(crate::save::SaveSlot),
    UpdateSettings(MenuSettings),
    RunCheat(String),
    PlayMovie(String),
    SelectProfile(u32),
    CreateProfile { name: String, difficulty: Difficulty },
    RenameProfile { id: u32, name: String },
    DeleteProfile(u32),
    QuitToMainMenu,
    QuitGame,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::render::Camera;
    use crate::scene::Scene;
    use crate::text::TextSystem;
    use sdl3::event::Event;
    use sdl3::mouse::MouseButton;

    fn press(x: f32, y: f32) -> Event {
        Event::MouseButtonDown { timestamp: 0, window_id: 0, which: 0, mouse_btn: MouseButton::Left, clicks: 1, x, y }
    }

    #[test]
    fn hud_portraits_minimap_and_click_routing() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        hud.set_view_size(1280, 720);
        assert!(!hud.heroes.is_empty() && !hud.objectives.is_empty());
        let mm = hud.minimap_rect();
        assert!(mm.w > 100 && mm.h > 100);
        let (x, y) = mm.mid();
        assert!(hud.hits_ui(x, y));
        let Some(UiAction::MoveCamera(wx, wy)) = hud.handle_event(&press(x, y), &sys) else { panic!("no camera move") };
        assert!((wx - hud.map_size.0 as f32 * 0.5).abs() < 40.0 && (wy - hud.map_size.1 as f32 * 0.5).abs() < 40.0);
    }

    #[test]
    fn menu_discovers_all_missions_and_starts_one() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut menu = Menu::new(&gd, &sys).unwrap();
        menu.set_view_size(1024, 768);
        assert_eq!(menu.missions.len(), 39);
        menu.open(MenuScreen::MissionSelect);
        // "Play this mission".
        let (x, y) = (550.0, 675.0);
        let up = Event::MouseButtonUp { timestamp: 1, window_id: 0, which: 0, mouse_btn: MouseButton::Left, clicks: 1, x, y };
        assert_eq!(menu.handle_event(&press(x, y), &sys, None), None);
        let act = menu.handle_event(&up, &sys, None);
        assert!(matches!(act, Some(UiAction::StartMission(_))), "got {act:?}");
    }

    #[test]
    fn headless_hud_and_menu_draw_smoke() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        hud.set_cursor(CursorKind::Attack);
        let mut menu = Menu::new(&gd, &sys).unwrap();
        let cam = Camera::centered_on((hud.map_size.0 as f32 / 2.0, hud.map_size.1 as f32 / 2.0), (1024, 768), 1.0);
        use MenuScreen::*;
        paint::headless(&sys, (1024, 768), |ui| {
            hud.draw(ui, &cam, 0)?;
            for screen in [Main, Pause, Options, MissionSelect, SaveLoad, Profiles, Movies, Credits, Shortcuts, Cheats] {
                menu.open(screen);
                menu.draw(ui, 0)?;
            }
            Ok(())
        });
    }
}
