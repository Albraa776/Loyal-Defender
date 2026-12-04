//! Asset loading: textures, cached CPU terrain images, the joystix font and
//! the sound pack.
//!
//! Paths are relative to the packaged `assets/` folder
//! (`set_pc_assets_folder("assets")` on desktop; APK asset root on Android).
//! Sounds are committed as `.wav` masters; CI converts them to `.ogg`, so the
//! loader prefers `sfx/<name>.ogg` and falls back to `.wav` for dev checkouts.
//!
//! Loading yields frames with a live progress screen so Android draws on
//! frame 1 and never stalls the UI/compositor while decoding textures or audio.

use std::collections::HashMap;

use macroquad::audio::{load_sound, Sound};
use macroquad::prelude::*;
use macroquad::text::Font;

use crate::theme;

/// Every gameplay/menu sound eagerly decoded at startup, shipped in
/// `assets/sfx` (no extension). The two theme loops are NOT here — they are
/// large (tens of MB of decoded PCM) and load lazily via [`MUSIC_FILES`] to
/// keep startup memory low on 2 GB Android Go devices.
pub const SFX_FILES: [&str; 32] = [
    "bombexplosion",
    "bullethitsground",
    "clusterbombexplosion",
    "clusterfragmentbounce",
    "clusterfragmentexplode",
    "crash",
    "crashland",
    "plane_debris",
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
    "plane_hit",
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
];

/// Music loops decoded lazily on FIRST use of their slot (menu theme when the
/// menu is entered, game theme when a match starts); when the music slot
/// switches, the previous loop's decoded PCM is dropped so at most one loop
/// stays resident (see `audio::Audio::set_music`).
pub const MUSIC_FILES: [&str; 2] = ["menu_theme_loop", "game_theme_loop"];

/// CPU-side PNGs cached once for [`crate::render::TerrainRenderer`].
/// Caching avoids re-reading PNGs from the APK on every match (which also
/// avoids miniquad's Android `load_asset` buffer allocation per reload).
pub const TERRAIN_IMAGES: &[&str] = &[
    "groundtexture.png",
    "house.png",
    "tree1.png",
    "tree2.png",
    "tree3.png",
    "stump1.png",
    "stump2.png",
    "stump3.png",
    "bush1.png",
    "bush2.png",
];

/// GPU textures loaded from `assets/art/` (all 8-bit PNGs).
pub const ART: &[&str] = &[
    // World
    "background.png",
    "house.png",
    "tree1.png",
    "tree2.png",
    "tree3.png",
    "stump1.png",
    "stump2.png",
    "stump3.png",
    "bush1.png",
    "bush2.png",
    // Player & friendly
    "soldier11.png",
    "soldier12.png",
    "soldier_small.png",
    "rocketlauncher.png",
    "rocket.png",
    "shovel.png",
    "cursor.png",
    "supplycrate.png",
    "supplyplane.png",
    "parachute.png",
    // Aircraft
    "bomberplane.png",
    "napalmbomber.png",
    "clusterbomber.png",
    "paradropper.png",
    "rocketchopper1.png",
    "rocketchopper2.png",
    "rocketchopper3.png",
    "rocketchopper4.png",
    "bulletchopper1.png",
    "bulletchopper2.png",
    "bulletchopper3.png",
    "bulletchopper4.png",
    // Bombs & projectiles
    "bomb.png",
    "napalmbomb.png",
    "clusterbomb.png",
    "gasbomb.png",
    "nuke.png",
    "nuke_dud.png",
    "fragment.png",
    "grenade.png",
    "bullet.png",
    // Enemy ground units
    "enemypilot_injured1.png",
    "enemypilot_injured2.png",
    "paratrooper1.png",
    "paratrooper2.png",
    "paragunner1.png",
    "paragunner2.png",
    "paragun.png",
    // Stars / icons
    "blackstar.png",
    "redstar.png",
    "bluestar.png",
    "greenstar.png",
    "star_big_on.png",
    // Menu buttons
    "button_play.png",
    "button_highscores.png",
    "button_controls.png",
    "button_settings.png",
    "button_exit.png",
    "button_easy.png",
    "button_hard.png",
    "button_bottomless.png",
    "button_terrain.png",
    "button_prev.png",
    "button_next_controls.png",
    "button_prev_controls.png",
    "button_ok_controls.png",
    // Help pages (PNG)
    "move.png",
    "jump.png",
    "fire.png",
    "dig.png",
    // FX / clouds
    "fx_glow.png",
    "fx_shockwave.png",
    "fx_smoke.png",
    "fx_spark.png",
    "fx_flash.png",
    "fx_muzzle.png",
    "fx_ground_scorch.png",
    "fx_grass_tuft.png",
    "cloud1.png",
    "cloud2.png",
    "cloud3.png",
];

pub struct Assets {
    pub font: Font,
    tex: HashMap<&'static str, Texture2D>,
    terrain_images: HashMap<&'static str, Image>,
    sfx: HashMap<&'static str, Option<Sound>>,
    /// Music loops (`MUSIC_FILES`), decoded on demand — `None` marks a track
    /// whose decode failed (silence, like missing SFX).
    music: HashMap<&'static str, Option<Sound>>,
}

/// Draw a responsive loading screen so the first frame appears immediately on
/// Android and stays responsive throughout asset decoding.
fn draw_loading_frame(font: Option<&Font>, progress: f32, label: &str) {
    clear_background(Color::new(0.07, 0.11, 0.21, 1.0));
    let sw = screen_width();
    let sh = screen_height();
    let u = (sw / 800.0).min(sh / 480.0).clamp(0.55, 2.0);
    let cx = sw / 2.0;

    let title = "LOYAL DEFENDER";
    let title_sz = (36.0 * u) as u16;
    let dims = measure_text(title, font, title_sz, 1.0);
    draw_text_ex(
        title,
        cx - dims.width / 2.0,
        sh * 0.40,
        TextParams {
            font,
            font_size: title_sz,
            color: theme::GOLD,
            ..Default::default()
        },
    );

    let bar_w = (sw * 0.56).clamp(180.0, 440.0 * u);
    let bar_h = (16.0 * u).max(10.0);
    let bx = cx - bar_w / 2.0;
    let by = sh * 0.52;
    draw_rectangle(
        bx - 2.0,
        by - 2.0,
        bar_w + 4.0,
        bar_h + 4.0,
        Color::new(0.0, 0.0, 0.0, 0.55),
    );
    draw_rectangle(bx, by, bar_w, bar_h, Color::new(0.18, 0.22, 0.30, 1.0));
    draw_rectangle(bx, by, bar_w * progress.clamp(0.0, 1.0), bar_h, theme::GOLD);
    draw_rectangle_lines(
        bx - 2.0,
        by - 2.0,
        bar_w + 4.0,
        bar_h + 4.0,
        1.5,
        theme::PANEL_EDGE,
    );

    let sub_sz = (12.0 * u) as u16;
    let sdims = measure_text(label, font, sub_sz, 1.0);
    draw_text_ex(
        label,
        cx - sdims.width / 2.0,
        by + bar_h + 24.0 * u,
        TextParams {
            font,
            font_size: sub_sz,
            color: theme::STEEL,
            ..Default::default()
        },
    );
}

impl Assets {
    /// Load every asset once while rendering a live loading progress screen.
    /// Missing committed art is a hard error (the APK would be broken anyway);
    /// missing sounds degrade cleanly to silence.
    pub async fn load() -> Self {
        let total = (1 + TERRAIN_IMAGES.len() + ART.len() + SFX_FILES.len()) as f32;
        let mut done = 0usize;

        // Frame 1 immediately visible before any I/O.
        draw_loading_frame(None, 0.02, "LOADING...");
        next_frame().await;

        let font = load_ttf_font("font/joystix.otf")
            .await
            .expect("assets/font/joystix.otf is missing");
        done += 1;
        draw_loading_frame(Some(&font), done as f32 / total, "LOADING ART...");
        next_frame().await;

        let mut terrain_images = HashMap::with_capacity(TERRAIN_IMAGES.len());
        for (idx, name) in TERRAIN_IMAGES.iter().enumerate() {
            let path = format!("art/{name}");
            let img = load_image(&path)
                .await
                .unwrap_or_else(|e| panic!("missing terrain image {path}: {e:?}"));
            terrain_images.insert(*name, img);
            done += 1;
            if idx % 4 == 3 {
                draw_loading_frame(Some(&font), done as f32 / total, "LOADING TERRAIN...");
                next_frame().await;
            }
        }

        let mut tex = HashMap::with_capacity(ART.len());
        for (idx, name) in ART.iter().enumerate() {
            let mut t = if let Some(img) = terrain_images.get(*name) {
                Texture2D::from_image(img)
            } else {
                let path = format!("art/{name}");
                load_texture(&path)
                    .await
                    .unwrap_or_else(|e| panic!("missing art asset {path}: {e:?}"))
            };
            // ART uses nearest filtering for crisp pixel art; the font is left
            // at its default (linear) filtering.
            t.set_filter(FilterMode::Nearest);
            tex.insert(*name, t);
            done += 1;
            if idx % 8 == 7 {
                draw_loading_frame(Some(&font), done as f32 / total, "LOADING SPRITES...");
                next_frame().await;
            }
        }

        let mut sfx = HashMap::with_capacity(SFX_FILES.len());
        for (idx, name) in SFX_FILES.iter().enumerate() {
            let ogg = load_sound(&format!("sfx/{name}.ogg")).await;
            let sound = match ogg {
                Ok(s) => Some(s),
                Err(_) => load_sound(&format!("sfx/{name}.wav")).await.ok(),
            };
            sfx.insert(*name, sound);
            done += 1;
            if idx % 4 == 3 {
                draw_loading_frame(Some(&font), done as f32 / total, "LOADING AUDIO...");
                next_frame().await;
            }
        }

        draw_loading_frame(Some(&font), 1.0, "READY!");
        next_frame().await;

        Self {
            font,
            tex,
            terrain_images,
            sfx,
            music: HashMap::new(),
        }
    }

    /// Texture lookup by file name (static registry, always present).
    pub fn t(&self, name: &str) -> Texture2D {
        self.tex
            .get(name)
            .cloned()
            .unwrap_or_else(|| panic!("texture {name} not registered"))
    }

    /// Cached CPU image for terrain shading/decoration masks.
    pub fn terrain_image(&self, name: &str) -> Option<&Image> {
        self.terrain_images.get(name)
    }

    /// Sound lookup; `None` when the file failed to load (dev checkouts
    /// without audio assets).
    pub fn sound(&self, name: &str) -> Option<&Sound> {
        self.sfx.get(name).and_then(|s| s.as_ref())
    }

    /// Sound lookup across the eager SFX set and the lazy music set.
    pub fn any_sound(&self, name: &str) -> Option<&Sound> {
        if let Some(s) = self.sfx.get(name).and_then(|s| s.as_ref()) {
            return Some(s);
        }
        self.music.get(name).and_then(|s| s.as_ref())
    }

    /// Whether `name` already has a decoded sample resident (eager SFX or a
    /// music loop decoded by a previous `decode_music`).
    pub fn sound_resident(&self, name: &str) -> bool {
        self.any_sound(name).is_some()
    }

    /// Decode one music loop on FIRST use (lazy). Returns `None` when the
    /// track is missing/unreadable (silence). The decoded PCM stays resident
    /// until [`Assets::drop_music`] frees it when the music slot switches.
    pub async fn decode_music(&mut self, name: &'static str) -> Option<&Sound> {
        debug_assert!(
            MUSIC_FILES.contains(&name),
            "unknown lazy music track {name}"
        );
        if !self.music.contains_key(name) {
            let ogg = load_sound(&format!("sfx/{name}.ogg")).await;
            let sound = match ogg {
                Ok(s) => Some(s),
                Err(_) => load_sound(&format!("sfx/{name}.wav")).await.ok(),
            };
            self.music.insert(name, sound);
        }
        self.music.get(name).and_then(|s| s.as_ref())
    }

    /// Drop a decoded music loop. Only one theme loop stays resident at a
    /// time: dropping keeps startup/mid-game memory bounded on 2 GB devices.
    pub fn drop_music(&mut self, name: &'static str) {
        self.music.remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn assets_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
    }

    #[test]
    fn font_exists_and_is_valid_opentype() {
        let path = assets_root().join("font/joystix.otf");
        let bytes = std::fs::read(&path).expect("font/joystix.otf missing");
        assert!(bytes.len() > 1000, "font file suspiciously small");
        assert!(
            &bytes[..4] == b"OTTO" || &bytes[..4] == b"\x00\x01\x00\x00",
            "unexpected font magic {:?}",
            &bytes[..4]
        );
    }

    #[test]
    fn every_registered_art_asset_is_a_valid_png_and_no_jpegs_exist() {
        let art_dir = assets_root().join("art");
        for name in ART.iter().chain(TERRAIN_IMAGES.iter()) {
            let path = art_dir.join(name);
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("missing art {name}: {e}"));
            assert!(
                bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n",
                "art/{name} is not a valid PNG (macroquad does not enable JPEG decoding)"
            );
        }
        // Also ensure no stale JPEG or unused files linger in assets/art/.
        for entry in std::fs::read_dir(&art_dir).expect("read assets/art") {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let lower = name.to_ascii_lowercase();
            assert!(
                !lower.ends_with(".jpg") && !lower.ends_with(".jpeg"),
                "JPEG asset {name} would crash macroquad at runtime"
            );
            assert!(
                ART.contains(&name.as_str()) || TERRAIN_IMAGES.contains(&name.as_str()),
                "unused art asset {name} in game/assets/art/"
            );
        }
    }

    #[test]
    fn every_registered_sound_exists_as_wav_or_ogg() {
        let sfx_dir = assets_root().join("sfx");
        for name in SFX_FILES.iter().chain(MUSIC_FILES.iter()) {
            let wav = sfx_dir.join(format!("{name}.wav"));
            let ogg = sfx_dir.join(format!("{name}.ogg"));
            assert!(
                wav.exists() || ogg.exists(),
                "missing sound sfx/{name}.wav (or .ogg)"
            );
            // Validate whichever extension(s) exist on disk. The loader opens
            // `.ogg` first and falls back to `.wav`, so malformed OGG bytes
            // would panic quad-snd on the device at first use — hence the
            // strict "OggS" magic check.
            if ogg.exists() {
                let bytes = std::fs::read(&ogg).unwrap();
                assert!(
                    bytes.len() > 64 && &bytes[..4] == b"OggS",
                    "sfx/{name}.ogg is not a valid OggS container (quad-snd would panic at load)"
                );
            }
            if wav.exists() {
                let bytes = std::fs::read(&wav).unwrap();
                assert!(
                    bytes.len() > 44 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE",
                    "sfx/{name}.wav is not a valid RIFF WAVE file"
                );
            }
        }
    }

    #[test]
    fn music_loops_are_not_in_the_eager_sfx_set() {
        // The lazy-memory fix depends on the two theme loops being excluded
        // from the eagerly decoded startup set.
        for name in MUSIC_FILES {
            assert!(
                !SFX_FILES.contains(&name),
                "{name} must stay lazy (decoded on first slot use), not eager"
            );
        }
        assert_eq!(MUSIC_FILES, ["menu_theme_loop", "game_theme_loop"]);
    }
}
