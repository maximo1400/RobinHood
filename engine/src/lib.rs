//! Robin Hood: The Legend of Sherwood — open-source engine library.
//!
//! `formats` holds the file-format parsers (no SDL dependency); `scene` turns a parsed mission into
//! animated, depth-sorted drawables; `render` draws a scene with SDL3 (window or offscreen surface).

/// The game data, or return from the calling test when it is absent.
#[cfg(test)]
macro_rules! game_data {
    () => {
        match crate::gamedata::test_game_data() {
            Some(gd) => gd,
            None => return,
        }
    };
}

pub mod accessibility;
pub mod actions;
pub mod ai;
pub mod anim;
pub mod avoid;
pub mod audio;
pub mod campaign;
pub mod climb;
#[cfg(test)]
mod door_tests;
pub mod draw_order;
pub mod formats;
pub mod game;
pub mod gamedata;
pub mod hdinterface;
pub mod hdpack;
pub mod hdcharacters;
pub mod highlight;
pub mod input;
pub mod nav;
pub mod occlusion;
pub mod orders;
pub mod playthrough;
pub mod reinforce;
pub mod render;
pub mod save;
pub mod scene;
pub mod text;
pub mod script;
pub mod ui;
pub mod video;
pub mod world;
