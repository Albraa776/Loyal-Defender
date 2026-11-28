//! Asset loading: textures, the joystix font and the sound pack.
//!
//! Paths are relative to the packaged `assets/` folder
//! (`set_pc_assets_folder("assets")` on desktop; APK asset root on Android).
//! Sounds are committed as `.wav` masters; CI converts them to `.ogg`, so the
//! loader prefers `sfx/<name>.ogg` and falls back to `.wav` for dev checkouts.

use std::collections::HashMap;

use macroquad::audio::{load_sound, Sound};
use macroquad::prelude::*;
use macroquad::text::Font;

/// Every gameplay/menu sound shipped in `assets/sfx` (no extension).
pub const SFX_FILES: [&str; 32] = [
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
    "menu_theme_loop",
    "game_theme_loop",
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
];

/// Textures loaded from `assets/art/` (file names, kept flat).
const ART: &[&str] = &[
    // World
    "background.png",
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
    "crashingplane.png",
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
    "button_next.png",
    "button_next_controls.png",
    "button_prev_controls.png",
    "button_ok_controls.png",
    "musictoggle.png",
    "particletoggle.png",
    // Help pages (jpg shots)
    "move.jpg",
    "jump.jpg",
    "fire.jpg",
    "dig.jpg",
    // FX / clouds (NEW effect textures)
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
    sfx: HashMap<&'static str, Option<Sound>>,
}

impl Assets {
    /// Load every asset once. Missing committed art is a hard error (the APK
    /// would be broken anyway); missing sounds degrade to silence.
    pub async fn load() -> Self {
        let font = load_ttf_font("font/joystix.otf")
            .await
            .expect("assets/font/joystix.otf is missing");

        let mut tex = HashMap::new();
        for name in ART {
            let path = format!("art/{name}");
            let t = load_texture(&path)
                .await
                .unwrap_or_else(|e| panic!("missing art asset {path}: {e:?}"));
            tex.insert(*name, t);
        }

        let mut sfx = HashMap::new();
        for name in SFX_FILES {
            let ogg = load_sound(&format!("sfx/{name}.ogg")).await;
            let sound = match ogg {
                Ok(s) => Some(s),
                Err(_) => load_sound(&format!("sfx/{name}.wav")).await.ok(),
            };
            sfx.insert(name, sound);
        }

        Self { font, tex, sfx }
    }

    /// Texture lookup by file name (static registry, always present).
    pub fn t(&self, name: &str) -> Texture2D {
        self.tex
            .get(name)
            .cloned()
            .unwrap_or_else(|| panic!("texture {name} not registered"))
    }

    /// Sound lookup; `None` when the file failed to load (dev checkouts
    /// without the wav and CI without ffmpeg).
    pub fn sound(&self, name: &str) -> Option<&Sound> {
        self.sfx.get(name).and_then(|s| s.as_ref())
    }
}
