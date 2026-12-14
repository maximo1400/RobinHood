//! In-game HUD and menus (Workstream R).
//!
//! Public entry points for the main game loop:
//! - [`Hud::new`], [`Hud::draw`], [`Hud::handle_event`] — leafy frame, hero portrait bar with
//!   selection & health bars, clickable `.min` minimap, objectives display, and context cursors.
//! - [`Menu::new`], [`Menu::draw`], [`Menu::handle_event`] — Main, Pause, Options, and
//!   39-mission Mission-Select screens using `DEFAULT.RES` widgets, `TEXT 0xF443B`, `.red` titles,
//!   and `menu.fxg` sound effects.
//! - [`UiTextures`] — shared SDL3 texture cache for `DEFAULT.RES` UI sprites and `Image565` bitmaps.

pub mod dagger;
pub mod assets;
pub mod campaign_map;
pub mod console;
pub mod dialogue;
pub mod hud;
pub mod leave_prompt;
pub mod loading;
pub mod menu;
pub mod production_report;
pub mod stats;
pub mod workplaces;

pub use assets::{UiTextures, WidgetState};
pub use hud::{CursorKind, Hud, HudActionSlot, HudHero, HudObjective, find_minimap_path, hero_portrait_spec};
pub use loading::{LoadingScreen, LoadingTexture};
pub use menu::{Difficulty, KeySet, Menu, MenuScreen, MenuSettings, MissionEntry, SaveLoadMode, UiScale, discover_missions};
pub use stats::MissionStats;

/// Semantic actions emitted by [`Hud::handle_event`] and [`Menu::handle_event`].
#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    /// Center the camera on world coordinates `(x, y)` (e.g. from clicking/dragging the minimap).
    MoveCamera(f32, f32),
    /// Adjust camera zoom by `delta` (`ZoomIn` / `ZoomOut`).
    ZoomDelta(f32),
    /// Select hero sprite index `sprite_idx`.
    SelectHero(usize),
    /// Select every living hero in the mission.
    SelectAllHeroes,
    /// Toggle crouched posture (`true` = crouch, `false` = stand).
    SetCrouch(bool),
    /// Toggle display of the enemy field-of-vision cones.
    ToggleEnemyFov,
    /// Toggle display of the accessible walk-areas & pathing-graph overlay.
    ToggleWalkOverlay,
    /// Toggle visibility of the minimap panel.
    ToggleMinimap,
    /// Sherwood HQ: open the campaign map ("Select mission") or, with a chosen mission, the team
    /// screen ("Select team") (`GameFlow::open_map`).
    OpenCampaignMap,
    /// Toggle visibility of the objectives panel.
    ToggleObjectives,
    /// Arm (or put away) action slot `0..=2` of the selected heroes, like keys G/H/J.
    ArmActionSlot(usize),
    /// Arm (or put away) slot `.1` of hero sprite `.0` (a HUD slot button; with several heroes
    /// selected each one shows his own slots).
    ArmHeroSlot(usize, usize),
    /// Centre the camera on hero sprite `sprite_idx` (double click on his portrait).
    CenterOnHero(usize),
    /// Trigger Robin Hood's horn signal (`BTTN 0x17`).
    SoundHorn,
    /// Launch QuickAction slot `.1` of hero sprite `.0`, or of every hero when `None` (msg 1).
    LaunchQuickAction(Option<usize>, usize),
    /// Clear QuickAction slot `.1` of hero sprite `.0`, or of every hero when `None` (msg 3).
    ClearQuickAction(Option<usize>, usize),
    /// Plan QuickAction slot `.0` (a portrait slot button clicked while planning), or toggle plan
    /// mode on the first free slot when `None`.
    PlanQuickAction(Option<usize>),
    /// Clover button on a lucky hero's portrait (`0x5d8353` → `FUN_004a05a0`).
    CloverRevive(usize),
    /// The HUD leave button after a victory (`0x510a8b`): ask "leave now?" again.
    LeaveMission,
    /// Open the in-game pause menu (`BTN_MENU` or `Escape`).
    OpenPauseMenu,
    /// Resume gameplay from the pause menu.
    ResumeGame,
    /// "Play!" / "Continue": start or continue the campaign with its next mission (`crate::campaign`).
    PlayCampaign,
    /// "New game": reset campaign progress and start from the first mission.
    NewCampaign,
    /// Start a mission by `.rhm` stem (e.g. `"H01_Lin_VL"`).
    StartMission(String),
    /// Restart the current mission from the pause menu.
    RestartMission,
    /// Save the active mission into `slot`.
    SaveSlot(crate::save::SaveSlot),
    /// Load a saved mission from `slot`.
    LoadSlot(crate::save::SaveSlot),
    /// Apply updated audio/graphics/difficulty/keyset settings from [`MenuScreen::Options`] /
    /// [`MenuScreen::Shortcuts`].
    UpdateSettings(MenuSettings),
    /// Run a cheat code from Options → Cheats (`MenuScreen::Cheats`) as if typed in the console.
    RunCheat(String),
    /// Play a cinematic from [`MenuScreen::Movies`] (`"Intro"` or `"Outro"`).
    PlayMovie(String),
    /// Switch active player profile to `id` (`MenuScreen::Profiles`).
    SelectProfile(u32),
    /// Create a new player profile (`MenuScreen::Profiles` New modal) and make it active.
    CreateProfile { name: String, difficulty: Difficulty },
    /// Rename player profile `id`.
    RenameProfile { id: u32, name: String },
    /// Delete player profile `id` and its `Profile_%03i` folder.
    DeleteProfile(u32),
    /// Leave the active mission and return to [`MenuScreen::Main`].
    QuitToMainMenu,
    /// Exit the application.
    QuitGame,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::render::Camera;
    use crate::scene::Scene;
    use crate::text::{TextRenderer, TextSystem};
    use sdl3::event::Event;
    use sdl3::mouse::{MouseButton, MouseState};
    use sdl3::pixels::PixelFormat;
    use sdl3::render::Canvas;
    use sdl3::surface::Surface;

    #[test]
    fn hud_portraits_minimap_and_click_routing() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut hud = Hud::new(&gd, &sys, &scene).unwrap();
        hud.set_view_size(1280, 720);

        assert!(!hud.heroes.is_empty(), "expected heroes in H01_Lin_VL");
        assert!(hud.minimap.is_some(), "expected .min minimap for H01_Lin_VL");
        assert!(!hud.objectives.is_empty(), "expected briefing objectives");

        let mm = hud.minimap_rect();
        assert!(mm.w > 100 && mm.h > 100);
        let cx = (mm.x + mm.w / 2) as f32;
        let cy = (mm.y + mm.h / 2) as f32;
        assert!(hud.hits_ui(cx, cy));

        let ev = Event::MouseButtonDown {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: cx,
            y: cy,
        };
        let act = hud.handle_event(&ev, &sys);
        match act {
            Some(UiAction::MoveCamera(wx, wy)) => {
                assert!((wx - hud.map_size.0 as f32 * 0.5).abs() < 40.0);
                assert!((wy - hud.map_size.1 as f32 * 0.5).abs() < 40.0);
            }
            other => panic!("expected MoveCamera, got {other:?}"),
        }
    }

    #[test]
    fn menu_discovers_all_missions_and_transitions() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut menu = Menu::new(&gd, &sys).unwrap();
        menu.set_view_size(1024, 768);

        assert_eq!(menu.missions.len(), 39, "expected 39 .rhm missions in DATA/Levels/");
        assert!(menu.start_backdrop.is_some(), "expected Start.sxt backdrop");

        // Selecting MissionSelect & clicking "Play this mission" emits StartMission
        menu.open(MenuScreen::MissionSelect);
        assert_eq!(menu.screen, MenuScreen::MissionSelect);
        let down = Event::MouseButtonDown {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: 550.0,
            y: 675.0,
        };
        let up = Event::MouseButtonUp {
            timestamp: 1,
            window_id: 0,
            which: 0,
            mouse_btn: MouseButton::Left,
            clicks: 1,
            x: 550.0,
            y: 675.0,
        };
        assert!(menu.handle_event(&down, &sys, None).is_none());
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

        let surf = Surface::new(1024, 768, PixelFormat::ABGR8888).unwrap();
        let mut canvas = Canvas::from_surface(surf).unwrap();
        let tc = canvas.texture_creator();
        let mut tex = UiTextures::new(&tc);
        let mut tr = TextRenderer::new(&tc);
        let cam = Camera::centered_on((scene.backdrop.width as f32 / 2.0, scene.backdrop.height as f32 / 2.0), (1024, 768), 1.0);

        hud.draw(&mut canvas, &mut tex, &mut tr, &sys, &cam, 0).unwrap();
        for screen in [
            MenuScreen::Main,
            MenuScreen::Pause,
            MenuScreen::Options,
            MenuScreen::MissionSelect,
            MenuScreen::SaveLoad,
            MenuScreen::Profiles,
            MenuScreen::Movies,
            MenuScreen::Credits,
            MenuScreen::Shortcuts,
            MenuScreen::Cheats,
        ] {
            menu.open(screen);
            menu.draw(&mut canvas, &mut tex, &mut tr, &sys, 0).unwrap();
        }
        let _ = MouseState::from_sdl_state(0);
    }
}
