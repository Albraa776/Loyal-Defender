//! Audio director: maps core `Event`s to the sound pack, manages the three
//! music slots (menu / game / game-over) and guards polyphony.
//!
//! Sound selection follows GAME_SPEC §10 (`res/raw` trigger map). Two small
//! deviations requested by the app brief:
//! - `BonusWarning` additionally plays the `nuke_part1` air-raid riser as the
//!   "incoming high-altitude bomber" cue.
//! - `GunRespawned` plays `parachute` (the gun visibly drops from the sky).
//!
//! Everything else matches the original trigger table exactly (`Jumped` is
//! kept silent — the original loaded jump.ogg but never played it).

use std::collections::HashMap;

use macroquad::audio::{play_sound, stop_sound, PlaySoundParams};
use macroquad::prelude::get_time;

use crate::assets::Assets;

/// Which music track should currently be playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MusicSlot {
    #[default]
    None,
    /// Title/menu theme (loops).
    Menu,
    /// In-game underscore (loops).
    Game,
    /// Game-over sting (plays once, like the original's non-looping restart).
    GameOver,
}

/// Max plays of the *same* sample inside the guard window.
const POLYPHONY_WINDOW: f64 = 0.1;
const POLYPHONY_MAX: usize = 6;

pub struct Audio {
    recent: HashMap<&'static str, Vec<f64>>,
    slot: MusicSlot,
}

impl Default for Audio {
    fn default() -> Self {
        Self::new()
    }
}

impl Audio {
    pub fn new() -> Self {
        Self {
            recent: HashMap::new(),
            slot: MusicSlot::None,
        }
    }

    /// Play one SFX at `volume` (already the fully mixed channel factor).
    /// Enforces the "no more than 6 of the same sample per 100 ms" guard.
    pub fn play(&mut self, assets: &Assets, name: &'static str, volume: f32) {
        if volume <= 0.0 {
            return;
        }
        let Some(sound) = assets.sound(name) else {
            return;
        };
        let now = get_time();
        let list = self.recent.entry(name).or_default();
        list.retain(|t| now - *t < POLYPHONY_WINDOW);
        if list.len() >= POLYPHONY_MAX {
            return;
        }
        list.push(now);
        play_sound(
            sound,
            PlaySoundParams {
                looped: false,
                volume: volume.clamp(0.0, 1.5),
            },
        );
    }

    /// Switch the music slot. Switching restarts the track (matches the
    /// original restarting themes on state entry).
    pub fn set_music(&mut self, assets: &Assets, slot: MusicSlot, volume: f32) {
        if slot == self.slot {
            return;
        }
        self.stop_current_music(assets);
        self.slot = slot;
        let (name, looped) = match slot {
            MusicSlot::None => return,
            MusicSlot::Menu => ("menu_theme_loop", true),
            MusicSlot::Game => ("game_theme_loop", true),
            MusicSlot::GameOver => ("gameover", false),
        };
        let Some(sound) = assets.sound(name) else {
            return;
        };
        play_sound(
            sound,
            PlaySoundParams {
                looped,
                volume: volume.clamp(0.0, 1.5),
            },
        );
    }

    /// Stop whatever music is playing (pause).
    pub fn stop_music(&mut self, assets: &Assets) {
        self.stop_current_music(assets);
        self.slot = MusicSlot::None;
    }

    fn stop_current_music(&mut self, assets: &Assets) {
        for name in ["menu_theme_loop", "game_theme_loop", "gameover"] {
            if let Some(sound) = assets.sound(name) {
                stop_sound(sound);
            }
        }
    }
}
