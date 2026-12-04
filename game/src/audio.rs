//! Audio director: maps core `Event`s to the sound pack, manages the three
//! music slots (menu / game / game-over), applies the per-sample mix budget,
//! guards polyphony and provides positional SFX playback.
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
//! Mixing has two layers:
//! - Every sample has a fixed gain from [`sample_gain`] (explosions stay under
//!   0.55, gunfire 0.35, music 0.34, ...), so a barrage cannot pin the output
//!   at full scale and clip.
//! - A soft global voice limiter watches all *recent* plays. Once more than
//!   [`VOICE_LIMIT`] voices started in the last [`VOICE_WINDOW`] seconds, each
//!   new voice is scaled by `VOICE_LIMIT / live_voices` instead of being cut.
//!   The older "6 of the same sample per 100 ms" guard still applies first.
//!
//! Music is lazy: theme loops (`assets::MUSIC_FILES`) hold tens of MB of
//! decoded PCM, so they decode on FIRST use of their slot and the previous
//! loop is dropped when the slot switches — at most one loop stays resident
//! (2 GB Android Go LMK safety). `duck_music` / `unduck_music` change the live
//! gain without touching the slot, so pause/resume never restarts a theme.

use std::collections::HashMap;

use macroquad::audio::{play_sound, set_sound_volume, stop_sound, PlaySoundParams};
use macroquad::prelude::get_time;

use crate::assets::{Assets, MUSIC_FILES};

// ---------------------------------------------------------------------------
// Mix budget

/// Gain for explosions and heavy impact cues.
pub const GAIN_EXPLOSION: f32 = 0.55;
/// Gain for rapid-fire weapons (player, flak, chopper guns, rocket launches).
pub const GAIN_GUNFIRE: f32 = 0.35;
/// Gain for menu/UI feedback.
pub const GAIN_UI: f32 = 0.45;
/// Gain for music beds and stings.
pub const GAIN_MUSIC: f32 = 0.34;
/// Gain for non-combat ambience (digging, parachutes, whistles, ...).
pub const GAIN_AMBIENCE: f32 = 0.3;
/// Gain for aircraft damage cues (`plane_hit`, `plane_debris`): audible but
/// below a full explosion so they layer with the crash instead of masking it.
pub const GAIN_MID: f32 = 0.5;
/// Fallback for a sample that is not in the table yet.
pub const GAIN_UNKNOWN: f32 = 0.6;

/// Per-sample gain applied on top of the channel volume. Keeping this lookup
/// in one place means a new cue cannot arrive at full scale by accident.
pub fn sample_gain(name: &str) -> f32 {
    match name {
        // --- explosions / heavy impacts -----------------------------------
        "bombexplosion"
        | "clusterbombexplosion"
        | "clusterfragmentexplode"
        | "gasbombexplosion"
        | "napalmexplosion"
        | "rocketexplosion"
        | "nuke_part2"
        | "crash"
        | "crashland" => GAIN_EXPLOSION,

        // --- rapid-fire weapons -------------------------------------------
        "gunfire" | "rocketlaunch" => GAIN_GUNFIRE,

        // --- aircraft damage ----------------------------------------------
        // Mid gain: hit/debris cues must read over the engine and explosion.
        "plane_hit" | "plane_debris" => GAIN_MID,

        // --- UI ------------------------------------------------------------
        "mouseclick" | "ui_hover" | "ui_select" | "nextwave" | "upgrade_fanfare"
        | "supplycratepickup" => GAIN_UI,

        // --- music ---------------------------------------------------------
        "menu_theme_loop" | "game_theme_loop" | "gameover" => GAIN_MUSIC,

        // --- ambience ------------------------------------------------------
        "bullethitsground"
        | "clusterfragmentbounce"
        | "digging"
        | "dudbombticking"
        | "jump"
        | "nuke_part1"
        | "ooh"
        | "parachute"
        | "parachute_cut"
        | "pilotcapture"
        | "splash"
        | "bomb_whistle" => GAIN_AMBIENCE,

        _ => GAIN_UNKNOWN,
    }
}

/// Max plays of the *same* sample inside the per-sample guard window.
const POLYPHONY_WINDOW: f64 = 0.1;
const POLYPHONY_MAX: usize = 6;

/// Soft global voice limiter: voices started within this window are counted.
pub const VOICE_WINDOW: f64 = 0.05;
/// Voice budget inside [`VOICE_WINDOW`] before the limiter scales new plays.
pub const VOICE_LIMIT: usize = 14;

/// Volume multiplier for the next voice given the live voice count (including
/// the one about to start). At or below the budget this is exactly `1.0`, so
/// ordinary play is untouched; above it the new voice gets a fair share.
fn limiter_factor(live_voices: usize) -> f32 {
    if live_voices > VOICE_LIMIT {
        VOICE_LIMIT as f32 / live_voices as f32
    } else {
        1.0
    }
}

/// Distance attenuation for [`Audio::play_at`]: full gain at the listener,
/// tapering to 35 % at the far edge of the world. `world_w` is the world width
/// used as the audible radius; non-positive values disable attenuation.
pub fn distance_gain(distance: f32, world_w: f32) -> f32 {
    if world_w <= 0.0 || !world_w.is_finite() || !distance.is_finite() {
        return 1.0;
    }
    let t = (distance / world_w).clamp(0.0, 1.0);
    1.0 - (1.0 - 0.35) * t
}

// ---------------------------------------------------------------------------
// Music slots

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

// ---------------------------------------------------------------------------
// Director

pub struct Audio {
    recent: HashMap<&'static str, Vec<f64>>,
    slot: MusicSlot,
    music_playing: bool,
    /// Channel-level music volume from settings, *before* [`GAIN_MUSIC`] and
    /// the duck factor. Kept so duck/unduck can restore exactly the user's
    /// level without a slot change or a restart.
    base_vol: f32,
    /// Temporary duck multiplier in `0..=1` (pause, dialog, ...).
    duck: f32,
    /// Which lazily decoded theme loop is currently resident, if any. Tracked
    /// separately from `slot` so `stop_music` can leave the loop decoded for a
    /// seamless resume while a later slot switch still drops it.
    resident: Option<&'static str>,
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
            base_vol: 0.0,
            duck: 1.0,
            resident: None,
        }
    }

    /// The slot the director is currently running (useful to the app for
    /// pause/transition bookkeeping).
    pub fn music_slot(&self) -> MusicSlot {
        self.slot
    }

    /// Play one SFX at `volume` (the fully mixed channel factor from settings).
    /// The per-sample gain and the soft voice limiter are applied inside;
    /// `volume` is never expected to include them.
    ///
    /// Enforces the "no more than 6 of the same sample per 100 ms" guard.
    pub fn play(&mut self, assets: &Assets, name: &'static str, volume: f32) {
        self.play_scaled(assets, name, volume, 1.0);
    }

    /// Play a positional SFX. `world_w` is the world width (in world units) and
    /// doubles as the audible radius; the channel volume, per-sample gain and
    /// distance attenuation are all applied here.
    #[allow(clippy::too_many_arguments)]
    pub fn play_at(
        &mut self,
        assets: &Assets,
        name: &'static str,
        volume: f32,
        x: f32,
        y: f32,
        listener_x: f32,
        listener_y: f32,
        world_w: f32,
    ) {
        let dx = x - listener_x;
        let dy = y - listener_y;
        let attenuation = distance_gain((dx * dx + dy * dy).sqrt(), world_w);
        self.play_scaled(assets, name, volume, attenuation);
    }

    /// Shared playback path: `volume` is the channel factor, `attenuation` is
    /// `1.0` for non-positional plays.
    fn play_scaled(&mut self, assets: &Assets, name: &'static str, volume: f32, attenuation: f32) {
        if !volume.is_finite() || volume <= 0.001 || attenuation <= 0.0 {
            return;
        }
        let Some(sound) = assets.sound(name) else {
            return;
        };

        // Same-sample guard first: a burst of one cue is the usual source of
        // phasing/clipping, and the limiter should not "pay" for dropped plays.
        let now = get_time();
        {
            let list = self.recent.entry(name).or_default();
            list.retain(|t| now - *t < POLYPHONY_WINDOW);
            if list.len() >= POLYPHONY_MAX {
                return;
            }
        }

        // Account for this voice before counting, so the 15th live voice sees
        // 15 and is scaled by 14/15 rather than the 16th being the first one
        // attenuated.
        self.recent.entry(name).or_default().push(now);
        let live = self.live_voices(now);
        let mixed = volume * sample_gain(name) * attenuation * limiter_factor(live);

        play_sound(
            sound,
            PlaySoundParams {
                looped: false,
                volume: mixed.clamp(0.0, 1.5),
            },
        );
    }

    /// Number of voice starts (all samples) inside [`VOICE_WINDOW`].
    fn live_voices(&self, now: f64) -> usize {
        self.recent
            .values()
            .flat_map(|times| times.iter())
            .filter(|t| now - **t < VOICE_WINDOW)
            .count()
    }

    /// Switch the music slot or update the live volume of the current track.
    /// Switching restarts the track (matches the original restarting themes on
    /// state entry), but an *in-slot* volume change never restarts it.
    ///
    /// Theme loops are lazy: the first audible use of a slot decodes its loop
    /// (a one-frame hitch), and switching away drops the previous loop's
    /// decoded PCM so at most one loop stays resident. Entering a slot while
    /// music is muted keeps the slot armed; the same-slot `0 -> >0` path then
    /// decodes on demand, so a muted match can never strand `any_sound` at
    /// `None` forever.
    pub async fn set_music(&mut self, assets: &mut Assets, slot: MusicSlot, volume: f32) {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.5)
        } else {
            0.0
        };

        if slot == self.slot {
            self.base_vol = clamped;
            let Some((name, looped)) = slot.track() else {
                return;
            };

            // Keep a stopped/ducked track resident and merely move its live
            // gain. This is the no-restart path used every frame.
            if self.music_playing {
                if let Some(sound) = assets.any_sound(name) {
                    set_sound_volume(sound, self.music_gain());
                } else {
                    self.music_playing = false;
                }
            }

            let target = self.music_gain();
            if target <= 0.001 || self.music_playing {
                return;
            }

            // Resume: reuse the resident sample when possible, otherwise decode
            // lazily now (the 0 -> >0 fix).
            if let Some(sound) = assets.any_sound(name) {
                play_sound(
                    sound,
                    PlaySoundParams {
                        looped,
                        volume: target,
                    },
                );
                self.music_playing = true;
                self.note_resident(slot);
            } else if MUSIC_FILES.contains(&name) {
                if let Some(sound) = assets.decode_music(name).await {
                    play_sound(
                        sound,
                        PlaySoundParams {
                            looped,
                            volume: target,
                        },
                    );
                    self.music_playing = true;
                    self.resident = Some(name);
                }
            }
            return;
        }

        // --- slot switch ---------------------------------------------------
        // Order matters: stop the outgoing track, drop its PCM, then decode
        // and start the incoming track. The incoming sample is never stopped
        // after it starts, so there is no double-start click/pop.
        let (drop_name, lazy_name) = music_transition(self.slot, slot);
        self.stop_slot(assets, self.slot);

        // `resident` also catches the case where `stop_music` was called
        // (slot == None) while a decoded loop was still resident.
        let next_name = slot.track().map(|(name, _)| name);
        let stale = self
            .resident
            .filter(|name| Some(*name) != next_name && MUSIC_FILES.contains(name));
        for name in [drop_name, stale] {
            if let Some(name) = name {
                assets.drop_music(name);
                if self.resident == Some(name) {
                    self.resident = None;
                }
            }
        }

        self.slot = slot;
        self.music_playing = false;
        self.base_vol = clamped;

        let Some((name, looped)) = slot.track() else {
            return;
        };
        let target = self.music_gain();
        if target <= 0.001 {
            // Muted entry: arm the slot without paying for a decode. The
            // same-slot 0 -> >0 branch above decodes when it becomes audible.
            return;
        }

        if let Some(sound) = assets.any_sound(name) {
            play_sound(
                sound,
                PlaySoundParams {
                    looped,
                    volume: target,
                },
            );
            self.music_playing = true;
            self.note_resident(slot);
        } else if lazy_name == Some(name) {
            // First audible use of this theme loop: decode it now, then play.
            if let Some(sound) = assets.decode_music(name).await {
                play_sound(
                    sound,
                    PlaySoundParams {
                        looped,
                        volume: target,
                    },
                );
                self.music_playing = true;
                self.resident = Some(name);
            }
        }
    }

    /// Duck the live music gain by `factor` (clamped to `0..=1`) without
    /// stopping it, changing slots or forgetting its position.
    pub fn duck_music(&mut self, assets: &Assets, factor: f32) {
        self.duck = if factor.is_finite() {
            factor.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.apply_music_volume(assets);
    }

    /// Restore the gain the user's settings asked for.
    pub fn unduck_music(&mut self, assets: &Assets) {
        self.duck = 1.0;
        self.apply_music_volume(assets);
    }

    /// Stop whatever music is playing (hard stop). The decoded loop is kept
    /// resident so a later resume of the same slot starts without decoding or
    /// a restart; a different slot drops it in `set_music`.
    pub fn stop_music(&mut self, assets: &Assets) {
        self.stop_slot(assets, self.slot);
        self.slot = MusicSlot::None;
        self.music_playing = false;
        self.base_vol = 0.0;
    }

    /// Live music gain: channel volume × category gain × duck.
    fn music_gain(&self) -> f32 {
        let Some((name, _)) = self.slot.track() else {
            return 0.0;
        };
        (self.base_vol * sample_gain(name) * self.duck).clamp(0.0, 1.5)
    }

    fn apply_music_volume(&self, assets: &Assets) {
        if !self.music_playing {
            return;
        }
        let Some((name, _)) = self.slot.track() else {
            return;
        };
        if let Some(sound) = assets.any_sound(name) {
            set_sound_volume(sound, self.music_gain());
        }
    }

    fn stop_slot(&self, assets: &Assets, slot: MusicSlot) {
        if let Some((name, _)) = slot.track() {
            if let Some(sound) = assets.any_sound(name) {
                stop_sound(sound);
            }
        }
    }

    fn note_resident(&mut self, slot: MusicSlot) {
        if let Some((name, _)) = slot.track() {
            if MUSIC_FILES.contains(&name) {
                self.resident = Some(name);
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

        let (drop, decode) = music_transition(MusicSlot::Game, MusicSlot::Menu);
        assert_eq!(drop, Some("game_theme_loop"));
        assert_eq!(decode, Some("menu_theme_loop"));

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
        assert_eq!(music_transition(MusicSlot::Game, MusicSlot::Game).0, None);
    }

    #[test]
    fn mix_table_matches_the_headroom_budget() {
        assert_eq!(sample_gain("bombexplosion"), GAIN_EXPLOSION);
        assert_eq!(sample_gain("gunfire"), GAIN_GUNFIRE);
        assert_eq!(sample_gain("ui_hover"), GAIN_UI);
        assert_eq!(sample_gain("menu_theme_loop"), GAIN_MUSIC);
        assert_eq!(sample_gain("digging"), GAIN_AMBIENCE);
        assert_eq!(sample_gain("plane_hit"), GAIN_MID);
        assert_eq!(sample_gain("plane_debris"), GAIN_MID);
        assert_eq!(
            sample_gain("not_a_real_sample"),
            GAIN_UNKNOWN,
            "unregistered samples must not arrive at full scale"
        );
    }

    #[test]
    fn every_shipped_sample_has_a_bounded_gain() {
        let samples = [
            "bombexplosion",
            "bullethitsground",
            "clusterbombexplosion",
            "clusterfragmentbounce",
            "clusterfragmentexplode",
            "crash",
            "crashland",
            "digging",
            "dudbombticking",
            "gameover",
            "gasbombexplosion",
            "gunfire",
            "jump",
            "mouseclick",
            "napalmexplosion",
            "nextwave",
            "nuke_part1",
            "nuke_part2",
            "ooh",
            "parachute",
            "parachute_cut",
            "pilotcapture",
            "rocketexplosion",
            "rocketlaunch",
            "splash",
            "supplycratepickup",
            "upgrade_fanfare",
            "ui_hover",
            "ui_select",
            "bomb_whistle",
            "plane_hit",
            "plane_debris",
            "menu_theme_loop",
            "game_theme_loop",
        ];
        for name in samples {
            let gain = sample_gain(name);
            assert!(
                gain > 0.0 && gain <= 1.0,
                "{name} gain {gain} outside (0, 1]"
            );
            assert_ne!(
                gain, GAIN_UNKNOWN,
                "{name} is missing from the per-sample gain table"
            );
        }
    }

    #[test]
    fn limiter_only_kicks_in_above_the_voice_budget() {
        assert_eq!(limiter_factor(0), 1.0);
        assert_eq!(limiter_factor(1), 1.0);
        assert_eq!(
            limiter_factor(VOICE_LIMIT),
            1.0,
            "the budget itself is not attenuated"
        );
        let over = limiter_factor(VOICE_LIMIT + 1);
        assert!((over - 14.0 / 15.0).abs() < 1e-6);
        let double = limiter_factor(VOICE_LIMIT * 2);
        assert!((double - 0.5).abs() < 1e-6);
        assert!(
            limiter_factor(VOICE_LIMIT * 4) < limiter_factor(VOICE_LIMIT * 2),
            "more voices means a smaller share"
        );
    }

    #[test]
    fn live_voice_count_only_sees_the_limiter_window() {
        let mut audio = Audio::new();
        audio.recent.insert("a", vec![10.0, 10.02, 10.04]);
        audio.recent.insert("b", vec![9.90, 10.049]);
        assert_eq!(
            audio.live_voices(10.05),
            3,
            "10.02/10.04/10.049 are inside 50 ms; 10.0 and 9.90 are not"
        );
        assert_eq!(audio.live_voices(11.0), 0, "old voices expire");
    }

    #[test]
    fn duck_scales_live_music_gain_without_touching_the_base() {
        let mut audio = Audio::new();
        audio.slot = MusicSlot::Menu;
        audio.base_vol = 1.0;
        audio.duck = 1.0;
        assert!((audio.music_gain() - GAIN_MUSIC).abs() < 1e-6);

        audio.duck = 0.25;
        assert!((audio.music_gain() - GAIN_MUSIC * 0.25).abs() < 1e-6);
        assert_eq!(
            audio.base_vol, 1.0,
            "ducking must not rewrite the user's base volume"
        );

        audio.slot = MusicSlot::None;
        assert_eq!(audio.music_gain(), 0.0, "no slot means no music gain");
    }

    #[test]
    fn distance_attenuation_tapers_from_one_to_the_floor() {
        assert!((distance_gain(0.0, 800.0) - 1.0).abs() < 1e-6);
        assert!((distance_gain(800.0, 800.0) - 0.35).abs() < 1e-6);
        assert!(
            (distance_gain(1200.0, 800.0) - 0.35).abs() < 1e-6,
            "offscreen distances clamp to the far floor"
        );
        let mid = distance_gain(400.0, 800.0);
        assert!(mid < 1.0 && mid > 0.35, "mid distance is between near/far");
        assert_eq!(
            distance_gain(500.0, 0.0),
            1.0,
            "no world width disables attenuation"
        );
    }
}
