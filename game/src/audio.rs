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
//!
//! Music is lazy: theme loops (`assets::MUSIC_FILES`) hold tens of MB of
//! decoded PCM, so they decode on FIRST use of their slot and the previous
//! loop is dropped when the slot switches — at most one loop stays resident
//! (2 GB Android Go LMK safety). SFX stay eager.

use std::collections::HashMap;

use macroquad::audio::{play_sound, set_sound_volume, stop_sound, PlaySoundParams};
use macroquad::prelude::get_time;

use crate::assets::{Assets, MUSIC_FILES};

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
            // "gameover" is a small eagerly-loaded SFX, not a theme loop.
            MusicSlot::GameOver => Some(("gameover", false)),
        }
    }
}

/// Pure lazy-music slot machine used by `set_music` when switching slots:
/// `(track_to_drop, track_that_may_need_lazy_decode)`.
///
/// - `track_to_drop`: the previous slot's theme loop, dropped so at most one
///   loop stays resident. `None` when the previous slot had no loop (eager
///   gameover sting / silence) or is the same track as the next slot.
/// - `decode_request`: the next slot's theme loop, if any. At call time the
///   caller plays it directly when a decoded sample is already resident and
///   decodes it on demand otherwise (`Assets::decode_music`).
fn music_transition(
    prev: MusicSlot,
    next: MusicSlot,
) -> (Option<&'static str>, Option<&'static str>) {
    let prev_name = prev.track().map(|(name, _)| name);
    let next_name = next.track().map(|(name, _)| name);
    let drop = prev_name.filter(|name| MUSIC_FILES.contains(name) && Some(*name) != next_name);
    let decode = next_name.filter(|name| MUSIC_FILES.contains(name));
    (drop, decode)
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
    ///
    /// Theme loops are lazy: the first use of a slot decodes its loop (a
    /// one-frame hitch), and switching away drops the previous loop's decoded
    /// PCM so at most one loop stays resident.
    pub async fn set_music(&mut self, assets: &mut Assets, slot: MusicSlot, volume: f32) {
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
                if let Some(sound) = assets.any_sound(name) {
                    play_sound(
                        sound,
                        PlaySoundParams {
                            looped,
                            volume: clamped,
                        },
                    );
                    self.music_playing = true;
                    self.music_vol = clamped;
                }
            } else if (clamped - self.music_vol).abs() > 0.005 {
                if let Some(sound) = assets.any_sound(name) {
                    set_sound_volume(sound, clamped);
                }
                self.music_vol = clamped;
            }
            return;
        }

        let (drop_name, lazy_name) = music_transition(self.slot, slot);

        self.stop_current_music(assets);
        if let Some(name) = drop_name {
            assets.drop_music(name);
        }
        self.slot = slot;
        self.music_playing = false;
        self.music_vol = clamped;
        let Some((name, looped)) = slot.track() else {
            return;
        };
        if clamped <= 0.001 {
            return;
        }
        if let Some(sound) = assets.any_sound(name) {
            play_sound(
                sound,
                PlaySoundParams {
                    looped,
                    volume: clamped,
                },
            );
            self.music_playing = true;
        } else if lazy_name == Some(name) {
            // First use of this theme loop: decode it now, then play.
            if let Some(sound) = assets.decode_music(name).await {
                play_sound(
                    sound,
                    PlaySoundParams {
                        looped,
                        volume: clamped,
                    },
                );
                self.music_playing = true;
            }
        }
    }

    /// Stop whatever music is playing (pause).
    pub fn stop_music(&mut self, assets: &Assets) {
        self.stop_current_music(assets);
        self.slot = MusicSlot::None;
        self.music_playing = false;
    }

    fn stop_current_music(&mut self, assets: &Assets) {
        for name in ["menu_theme_loop", "game_theme_loop", "gameover"] {
            if let Some(sound) = assets.any_sound(name) {
                stop_sound(sound);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_mapping_matches_the_three_slots() {
        assert_eq!(MusicSlot::None.track(), None);
        assert_eq!(
            MusicSlot::Menu.track(),
            Some(("menu_theme_loop", true)),
            "menu theme loops"
        );
        assert_eq!(
            MusicSlot::Game.track(),
            Some(("game_theme_loop", true)),
            "game theme loops"
        );
        assert_eq!(
            MusicSlot::GameOver.track(),
            Some(("gameover", false)),
            "gameover sting plays once and is an eager SFX"
        );
    }

    #[test]
    fn switching_slots_drops_the_previous_loop() {
        let (drop, decode) = music_transition(MusicSlot::Menu, MusicSlot::Game);
        assert_eq!(drop, Some("menu_theme_loop"));
        assert_eq!(decode, Some("game_theme_loop"));

        let (drop, decode) = music_transition(MusicSlot::Game, MusicSlot::None);
        assert_eq!(drop, Some("game_theme_loop"));
        assert_eq!(decode, None);
    }

    #[test]
    fn first_use_of_a_loop_requests_a_lazy_decode() {
        let (drop, decode) = music_transition(MusicSlot::None, MusicSlot::Menu);
        assert_eq!(drop, None, "nothing resident before the first slot");
        assert_eq!(decode, Some("menu_theme_loop"));

        let (drop, decode) = music_transition(MusicSlot::GameOver, MusicSlot::Menu);
        assert_eq!(drop, None, "the gameover sting is an eager SFX, not a loop");
        assert_eq!(decode, Some("menu_theme_loop"));
    }

    #[test]
    fn gameover_slot_never_triggers_a_lazy_decode() {
        let (drop, decode) = music_transition(MusicSlot::Menu, MusicSlot::GameOver);
        assert_eq!(drop, Some("menu_theme_loop"));
        assert_eq!(decode, None, "gameover is eagerly loaded");
    }

    #[test]
    fn same_slot_keeps_its_loop() {
        let (drop, decode) = music_transition(MusicSlot::Menu, MusicSlot::Menu);
        assert_eq!(drop, None, "never drop the track we are switching to");
        assert_eq!(decode, Some("menu_theme_loop"));
    }
}
