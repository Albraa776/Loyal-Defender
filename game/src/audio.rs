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

use macroquad::audio::{play_sound, set_sound_volume, stop_sound, PlaySoundParams};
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

impl MusicSlot {
    fn track(self) -> Option<(&'static str, bool)> {
        match self {
            MusicSlot::None => None,
            MusicSlot::Menu => Some(("menu_theme_loop", true)),
            MusicSlot::Game => Some(("game_theme_loop", true)),
            MusicSlot::GameOver => Some(("gameover", false)),
        }
    }
}

/// Max plays of the *same* sample inside the guard window.
const POLYPHONY_WINDOW: f64 = 0.1;
const POLYPHONY_MAX: usize = 6;

pub struct Audio {
    recent: HashMap<&'static str, Vec<f64>>,
    slot: MusicSlot,
    music_playing: bool,
    music_vol: f32,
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
            music_playing: false,
            music_vol: 0.0,
        }
    }

    /// Play one SFX at `volume` (already the fully mixed channel factor).
    /// Enforces the "no more than 6 of the same sample per 100 ms" guard.
    pub fn play(&mut self, assets: &Assets, name: &'static str, volume: f32) {
        if volume <= 0.001 {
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

    /// Switch the music slot or update the live volume of the current track.
    /// Switching restarts the track (matches the original restarting themes on
    /// state entry).
    pub fn set_music(&mut self, assets: &Assets, slot: MusicSlot, volume: f32) {
        let clamped = volume.clamp(0.0, 1.5);
        if slot == self.slot {
            let Some((name, looped)) = slot.track() else {
                return;
            };
            if clamped <= 0.001 {
                if self.music_playing {
                    self.stop_current_music(assets);
                    self.music_playing = false;
                    self.music_vol = 0.0;
                }
            } else if !self.music_playing {
                if looped {
                    if let Some(sound) = assets.sound(name) {
                        play_sound(
                            sound,
                            PlaySoundParams {
                                looped: true,
                                volume: clamped,
                            },
                        );
                        self.music_playing = true;
                        self.music_vol = clamped;
                    }
                }
            } else if (clamped - self.music_vol).abs() > 0.005 {
                if let Some(sound) = assets.sound(name) {
                    set_sound_volume(sound, clamped);
                }
                self.music_vol = clamped;
            }
            return;
        }

        self.stop_current_music(assets);
        self.slot = slot;
        self.music_playing = false;
        self.music_vol = clamped;
        let Some((name, looped)) = slot.track() else {
            return;
        };
        if clamped <= 0.001 {
            return;
        }
        let Some(sound) = assets.sound(name) else {
            return;
        };
        play_sound(
            sound,
            PlaySoundParams {
                looped,
                volume: clamped,
            },
        );
        self.music_playing = true;
    }

    /// Stop whatever music is playing (pause).
    pub fn stop_music(&mut self, assets: &Assets) {
        self.stop_current_music(assets);
        self.slot = MusicSlot::None;
        self.music_playing = false;
    }

    fn stop_current_music(&mut self, assets: &Assets) {
        for name in ["menu_theme_loop", "game_theme_loop", "gameover"] {
            if let Some(sound) = assets.sound(name) {
                stop_sound(sound);
            }
        }
    }
}
