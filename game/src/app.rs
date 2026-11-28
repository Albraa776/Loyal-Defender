//! Application driver: window conf, the fixed-timestep loop (25 Hz ticks,
//! interpolated 60 fps rendering), the screen stack and the core `Event` →
//! audio/FX dispatcher. Gameplay mechanics live entirely in
//! `loyal_defender_core` — this module only presents them.

use macroquad::prelude::*;

use loyal_defender_core::scoring::HighscoreEntry;
use loyal_defender_core::{Difficulty, Event, ExplosionKind, GameState, Input};

use crate::assets::Assets;
use crate::audio::{Audio, MusicSlot};
use crate::fx::{BannerStyle, Fx};
use crate::input::InputManager;
use crate::persist::{SaveData, VolumeChannel};
use crate::render::{draw_world, world_view, Snapshot, TerrainRenderer};
use crate::theme;
use crate::ui;

/// Fixed simulation step (core is 25 Hz).
const TICK: f32 = 0.04;

/// Window configuration (desktop cosmetics; Android uses the manifest).
pub fn conf() -> Conf {
    Conf {
        window_title: "Loyal Defender".to_owned(),
        window_width: 800,
        window_height: 480,
        window_resizable: true,
        high_dpi: true,
        ..Default::default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Welcome,
    Difficulty,
    Settings,
    Help(usize),
    Highscores,
    Playing,
    GameOver,
}

/// Deferred world transitions (terrain rebuild is async).
enum PendingWorld {
    NewGame(Difficulty),
    BackToMenu,
    NewTerrain,
}

/// Highscore name entry state (shown when a run made the top 10).
struct NameEntry {
    draft: String,
    entry: HighscoreEntry,
}

pub struct App {
    assets: Assets,
    audio: Audio,
    fx: Fx,
    input: InputManager,
    state: GameState,
    terrain: TerrainRenderer,
    prev: Snapshot,
    sim_acc: f32,
    screen: Screen,
    paused: bool,
    save: SaveData,
    pending: Option<PendingWorld>,
    name_entry: Option<NameEntry>,
    new_record_rank: Option<usize>,
    /// Hover-sound bookkeeping (index of the currently hovered widget).
    hover_slot: Option<usize>,
    /// Which slider row is currently accepting drags (master/music/sfx).
    slider_drag: Option<usize>,
}

fn now_seed() -> i64 {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0x5EED);
    if n == 0 {
        0x1_D0B
    } else {
        n
    }
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn difficulty_name(d: Difficulty) -> &'static str {
    match d {
        Difficulty::Easy => "Easy",
        Difficulty::Hard => "Hard",
        Difficulty::Classic => "Classic",
    }
}

impl App {
    pub async fn new() -> Self {
        let assets = Assets::load().await;
        let save = SaveData::load();
        let seed = now_seed();
        let (w, h) = (
            screen_width().max(320.0) as i32,
            screen_height().max(240.0) as i32,
        );
        let state = GameState::new(w, h, Difficulty::Easy, seed);
        let terrain = TerrainRenderer::new(&state.terrain).await;
        let fx = Fx::new(w as f32, h as f32, seed as u64, save.settings.particles);
        Self {
            audio: Audio::new(),
            fx,
            input: InputManager::new(),
            prev: Snapshot::default(),
            sim_acc: 0.0,
            screen: Screen::Welcome,
            paused: false,
            pending: None,
            name_entry: None,
            new_record_rank: None,
            hover_slot: None,
            slider_drag: None,
            assets,
            save,
            state,
            terrain,
        }
    }

    // ------------------------------------------------------------------
    // Volume helpers

    fn vol(&self, channel: VolumeChannel) -> f32 {
        let s = &self.save.settings;
        match channel {
            VolumeChannel::Master => s.factor(VolumeChannel::Master),
            VolumeChannel::Music => {
                s.factor(VolumeChannel::Master) * s.factor(VolumeChannel::Music)
            }
            VolumeChannel::Sfx => s.factor(VolumeChannel::Master) * s.factor(VolumeChannel::Sfx),
        }
    }

    fn sfx(&mut self, name: &'static str) {
        let vol = self.vol(VolumeChannel::Sfx);
        self.audio.play(&self.assets, name, vol);
    }

    /// Play the hover blip when a widget gains hover.
    fn hover(&mut self, slot: usize, hovered: bool) {
        if hovered && self.hover_slot != Some(slot) {
            self.sfx("ui_hover");
        }
        if hovered {
            self.hover_slot = Some(slot);
        }
    }

    // ------------------------------------------------------------------
    // Frame

    pub async fn frame(&mut self, dt: f32) {
        let dt = dt.min(0.25);

        // Deferred world transitions (terrain rebuild needs async loads).
        if let Some(p) = self.pending.take() {
            match p {
                PendingWorld::NewGame(diff) => {
                    let seed = now_seed();
                    let mut events = Vec::new();
                    self.state.start_game(diff, seed, &mut events);
                    self.terrain = TerrainRenderer::new(&self.state.terrain).await;
                    self.prev = Snapshot::of(&self.state);
                    self.screen = Screen::Playing;
                    self.paused = false;
                    self.sim_acc = 0.0;
                    self.post_tick(&events);
                }
                PendingWorld::BackToMenu => {
                    let seed = now_seed();
                    self.state = GameState::new(
                        self.state.width,
                        self.state.height,
                        self.state.difficulty,
                        seed,
                    );
                    self.terrain = TerrainRenderer::new(&self.state.terrain).await;
                    self.prev = Snapshot::of(&self.state);
                    self.screen = Screen::Welcome;
                    self.paused = false;
                    self.name_entry = None;
                    self.new_record_rank = None;
                }
                PendingWorld::NewTerrain => {
                    self.state.generate_new_terrain(now_seed());
                    self.terrain = TerrainRenderer::new(&self.state.terrain).await;
                    self.prev = Snapshot::of(&self.state);
                }
            }
        }

        // Live input.
        match self.screen {
            Screen::Playing if !self.paused => {
                let gun = self.live_gun_center();
                self.input.update_pointer(gun, self.state.scale);
                if is_key_pressed(KeyCode::Escape) || is_key_pressed(KeyCode::P) {
                    self.paused = true;
                    self.input.reset();
                    self.sfx("mouseclick");
                }
            }
            Screen::Playing => {
                // Paused: any ESC resumes via the overlay buttons below.
            }
            _ => {
                self.input.reset();
            }
        }

        // Fixed-timestep simulation.
        if !self.paused {
            self.sim_acc = (self.sim_acc + dt).min(0.5);
            while self.sim_acc >= TICK {
                self.tick_once();
                self.sim_acc -= TICK;
            }
        }

        // Music policy.
        let music = match (self.screen, self.paused) {
            (Screen::Playing, false) => MusicSlot::Game,
            (Screen::Playing, true) => MusicSlot::None,
            (Screen::GameOver, _) => MusicSlot::GameOver,
            _ => MusicSlot::Menu,
        };
        self.audio
            .set_music(&self.assets, music, self.vol(VolumeChannel::Music));

        // FX integration each frame (fire trails, gas wisps, bomb whistles).
        self.frame_visuals(dt);

        self.fx.update(dt);
        self.render(dt);
    }

    fn live_gun_center(&self) -> Option<Vec2> {
        self.state
            .gun()
            .filter(|g| !g.dying && !g.drowning)
            .map(|g| {
                let (x, y) = g.body.center();
                Vec2::new(x, y)
            })
    }

    /// Per-frame cosmetic emissions that don't come from events.
    fn frame_visuals(&mut self, _dt: f32) {
        if self.screen != Screen::Playing || self.paused {
            return;
        }
        // Bomb whistle on freshly spawned bombs (also covers bonus drops).
        if self.state.bombs().len() > self.prev.bombs.len() {
            self.sfx("bomb_whistle");
        }
    }

    fn tick_once(&mut self) {
        self.prev = Snapshot::of(&self.state);
        let gun_center = self.live_gun_center();
        let facing_left = self.state.gun().map(|g| g.body.facing).unwrap_or(false);
        let inputs = self
            .input
            .take_inputs(gun_center, facing_left, self.state.scale);
        // Dig inputs carve the terrain — mark dirty rects for the renderer.
        for input in &inputs {
            if let Input::DigStart { x, y } | Input::DigMove { x, y } = input {
                self.terrain.mark(*x, *y, 4.0 * self.state.scale + 3.0);
            }
        }
        let mut events = Vec::new();
        self.state.tick(&inputs, &mut events);
        self.post_tick(&events);
    }

    // ------------------------------------------------------------------
    // Event dispatch (core Event → SFX/FX)

    fn post_tick(&mut self, events: &[Event]) {
        // Flak deflects suppress the matching rocket-explosion sample in the
        // same tick (the original played a single bombexplosion there).
        let mut flak: Vec<(f32, f32)> = Vec::new();
        for e in events {
            if let Event::FlakDeflect { x, y } = e {
                flak.push((*x, *y));
            }
        }

        for e in events {
            match e {
                Event::WaveStart { .. } => {
                    self.sfx("nextwave");
                }
                Event::WaveComplete { .. } => {}
                Event::BonusWarning => {
                    self.sfx("nuke_part1");
                }
                Event::BonusBombs { .. } => {}
                Event::RocketFired { x, y } => {
                    self.sfx("rocketlaunch");
                    let angle = self
                        .state
                        .gun()
                        .map(|g| {
                            let (lx, ly) = (x, y);
                            let (tx, ty) = g.aim;
                            (ty - ly).atan2(tx - lx)
                        })
                        .unwrap_or(0.0);
                    self.fx.muzzle(*x, *y, angle, self.state.scale);
                    self.fx.shake(1.4);
                }
                Event::ChopperFired { x, y, rocket } => {
                    self.sfx(if *rocket { "rocketlaunch" } else { "gunfire" });
                    self.fx.muzzle(*x, *y, 0.0, self.state.scale * 0.7);
                }
                Event::Explosion { x, y, radius, kind } => {
                    let is_flak = flak.iter().any(|(fx_, fy)| {
                        let dx = x - fx_;
                        let dy = y - fy;
                        dx * dx + dy * dy < (radius * 1.3).powi(2)
                    });
                    if !is_flak {
                        let sample = explosion_sample(*kind, *radius, self.state.scale);
                        self.sfx(sample);
                    }
                    self.fx.explosion(*x, *y, *radius, *kind);
                    self.mark_explosion_dirty(*kind, *x, *y, *radius);
                }
                Event::PlaneDestroyed {
                    x,
                    y,
                    midair_fireball,
                } => {
                    if *midair_fireball {
                        self.sfx("crash");
                        self.fx
                            .explosion(*x, *y, 28.0 * self.state.scale, ExplosionKind::Rocket);
                    } else {
                        self.sfx("crashland");
                        self.fx
                            .explosion(*x, *y, 18.0 * self.state.scale, ExplosionKind::Bomb);
                        self.terrain.mark(*x, *y, 40.0 * self.state.scale);
                    }
                    self.fx.shake(5.0);
                }
                Event::PlaneCrashStarted { x, y } => {
                    self.fx
                        .explosion(*x, *y, 8.0 * self.state.scale, ExplosionKind::BulletGround);
                }
                Event::PilotEjected { .. } => {
                    self.sfx("parachute");
                }
                Event::PilotCaptured { x, y } => {
                    self.sfx("pilotcapture");
                    self.fx.glint(*x, *y, theme::GOLD);
                }
                Event::UnitDied { x, y, .. } => {
                    self.sfx("ooh");
                    self.fx
                        .explosion(*x, *y, 6.0 * self.state.scale, ExplosionKind::Fragment);
                }
                Event::GunDestroyed { x, y } => {
                    self.sfx("ooh");
                    self.fx
                        .explosion(*x, *y, 20.0 * self.state.scale, ExplosionKind::Bomb);
                    self.fx.hit_flash(0.6);
                    self.fx.shake(9.0);
                }
                Event::GunRespawned { .. } => {
                    self.sfx("parachute");
                }
                Event::GunDrowned { x, .. } => {
                    self.sfx("splash");
                    self.fx
                        .splash(*x, self.state.height as f32, self.state.scale);
                }
                Event::CrateDropped { .. } => {}
                Event::CratePickup { x, y, kind } => {
                    self.sfx("supplycratepickup");
                    self.sfx("upgrade_fanfare");
                    self.fx.glint(*x, *y, theme::crate_glint(kind));
                    self.fx
                        .float_label(theme::crate_label(kind), *x, *y - 20.0 * self.state.scale);
                }
                Event::CrateRejected { .. } => {}
                Event::UpgradeLost { .. } => {}
                Event::NukeDisarmed { x, y } => {
                    self.sfx("clusterfragmentexplode");
                    self.fx.glint(*x, *y, Color::new(0.4, 0.75, 1.0, 1.0));
                }
                Event::NukeWarheadTraded { x, y } => {
                    self.sfx("supplycratepickup");
                    self.fx.glint(*x, *y, theme::GOLD);
                }
                Event::FalloutPhase1 { x, y } => {
                    self.sfx("nuke_part1");
                    let r = loyal_defender_core::combat::NUKE_RADIUS * self.state.scale;
                    self.fx.nuke_detonation(*x as f32, *y as f32, r, false);
                    self.terrain.mark(*x as f32, *y as f32, r * 1.2);
                }
                Event::FalloutPhase2 { x, y } => {
                    self.sfx("nuke_part2");
                    let r = loyal_defender_core::combat::NUKE_RADIUS * self.state.scale;
                    self.fx.nuke_detonation(*x as f32, *y as f32, r, true);
                    self.terrain.mark(*x as f32, *y as f32, r * 2.1);
                }
                Event::DudBombTick { .. } => {
                    self.sfx("dudbombticking");
                }
                Event::FlakDeflect { x, y } => {
                    self.sfx("bombexplosion");
                    self.fx
                        .explosion(*x, *y, 8.0 * self.state.scale, ExplosionKind::BulletGround);
                }
                Event::DigSound => {
                    self.sfx("digging");
                }
                Event::FloatingText { text, size, .. } => {
                    if *size >= 24 {
                        // Banner territory: the plain core text is suppressed
                        // by the renderer and shown as a sliding banner.
                        let style = if text.starts_with("Wave") {
                            BannerStyle::Wave
                        } else {
                            BannerStyle::Bonus
                        };
                        self.fx.banner(text.clone(), style);
                    }
                }
                Event::GameOver { score, wave } => {
                    self.on_game_over(*score, *wave);
                }
                Event::Jumped { .. } => {
                    // Fidelity: the original loaded jump.ogg but never played it.
                }
            }
        }

        // Parachute cut: a unit lost its chute between ticks.
        let mut cuts: Vec<(f32, f32)> = Vec::new();
        for (i, unit) in self.state.units().iter().enumerate() {
            if unit.parachute.is_none() {
                if let Some(Some(pp)) = self.prev.parachutes.get(i) {
                    cuts.push(*pp);
                }
            }
        }
        for (x, y) in cuts {
            self.sfx("parachute_cut");
            self.fx.glint(x, y, Color::new(0.9, 0.9, 0.95, 1.0));
        }

        // Fallout scorch growth (core phases 3/4 dig without emitting events):
        // a growing kill radius means a bigger scorch → dirty the texture.
        for (i, f) in self.state.fallout().iter().enumerate() {
            let prev_r = self.prev.fallout_radii.get(i).copied().unwrap_or(0);
            if f.kill_radius > prev_r {
                self.terrain
                    .mark(f.x as f32, f.y as f32, f.kill_radius as f32 + 2.0);
            }
        }
    }

    fn mark_explosion_dirty(&mut self, kind: ExplosionKind, x: f32, y: f32, radius: f32) {
        match kind {
            ExplosionKind::Rocket
            | ExplosionKind::Bomb
            | ExplosionKind::Napalm
            | ExplosionKind::Cluster
            | ExplosionKind::Fragment
            | ExplosionKind::Grenade => self.terrain.mark(x, y, radius),
            // Chopper rockets dig a 10·d crater; plain bullets don't dig.
            ExplosionKind::BulletGround => {
                if radius >= 9.0 * self.state.scale {
                    self.terrain.mark(x, y, radius);
                }
            }
            ExplosionKind::Gas | ExplosionKind::NukeAir => {}
        }
    }

    fn on_game_over(&mut self, score: i32, _wave: i32) {
        let diff = difficulty_name(self.state.difficulty);
        let mut name = self.save.name.clone();
        if name.is_empty() {
            name = "PLAYER".to_owned();
        }
        let entry = HighscoreEntry {
            name,
            score,
            difficulty: diff.to_owned(),
            timestamp_ms: now_millis(),
        };
        let (rank, is_best) = self.save.submit(entry.clone());
        self.new_record_rank = if is_best { rank } else { None };
        self.name_entry = self.new_record_rank.map(|_| NameEntry {
            draft: String::new(),
            entry,
        });
        self.save.save();
        self.screen = Screen::GameOver;
    }

    // ------------------------------------------------------------------
    // Render

    fn render(&mut self, dt: f32) {
        let shake = self.fx.shake_offset(dt);
        let (cam, view) = world_view(self.state.width as f32, self.state.height as f32, shake);
        let alpha = (self.sim_acc / TICK).clamp(0.0, 1.0);
        set_camera(&cam);
        draw_world(
            &self.state,
            &mut self.terrain,
            &self.assets,
            &mut self.fx,
            &self.prev,
            alpha,
            get_time(),
            &view,
        );
        set_default_camera();

        match self.screen {
            Screen::Welcome => self.screen_welcome(),
            Screen::Difficulty => self.screen_difficulty(),
            Screen::Settings => self.screen_settings(),
            Screen::Help(page) => self.screen_help(page),
            Screen::Highscores => self.screen_highscores(),
            Screen::Playing => self.screen_playing(),
            Screen::GameOver => self.screen_game_over(),
        }

        let u = ui::ui_scale();
        self.fx
            .draw_banners(&self.assets, screen_width(), screen_height(), u);
        self.fx.draw_overlays();
    }

    // ------------------------------------------------------------------
    // Screens

    fn button_column(&self, names: &[&'static str]) -> Vec<ui::Button> {
        let u = ui::ui_scale();
        let size = 62.0 * u;
        let gap = size * 0.22;
        let total = names.len() as f32 * size + (names.len() as f32 - 1.0) * gap;
        let mut y = screen_height() / 2.0 - total / 2.0 + size / 2.0;
        let cx = screen_width() / 2.0;
        let mut out = Vec::new();
        for name in names {
            out.push(ui::Button::new(name, cx, y, size));
            y += size + gap;
        }
        out
    }

    fn screen_welcome(&mut self) {
        let u = ui::ui_scale();
        let sw = screen_width();
        // Title.
        let title = "LOYAL DEFENDER";
        let size = (54.0 * u) as u16;
        let dims = measure_text(title, Some(&self.assets.font), size, 1.0);
        let ty = screen_height() * 0.20;
        // Gold glow behind the title.
        glow_screen(
            &self.assets,
            sw / 2.0,
            ty - size as f32 * 0.35,
            dims.width * 1.5,
            Color::new(theme::GOLD.r, theme::GOLD.g, theme::GOLD.b, 0.35),
        );
        ui::draw_text_outlined(
            &self.assets,
            title,
            sw / 2.0 - dims.width / 2.0,
            ty,
            size,
            theme::GOLD,
        );
        ui::text_plain_centered(
            &self.assets,
            "AN ENHANCED REBUILD OF AIR ATTACK",
            sw / 2.0,
            ty + 22.0 * u,
            (11.0 * u) as u16,
            theme::STEEL,
        );

        // Decorative gun standing on the menu terrain.
        let scale = self.state.scale;
        let gx = self.state.width as f32 / 2.0;
        let gy = self
            .state
            .terrain
            .ground_below(self.state.width / 2, self.state.height / 3);
        sprite_screen(
            &self.assets,
            "soldier11.png",
            gx - 9.0 * scale,
            gy as f32 - 39.0 * scale,
            18.0 * scale,
            39.0 * scale,
            false,
            0.0,
            WHITE,
        );
        sprite_screen(
            &self.assets,
            "rocketlauncher.png",
            gx - 7.0 * scale,
            gy as f32 - 52.0 * scale,
            14.0 * scale,
            38.0 * scale,
            false,
            0.0,
            WHITE,
        );

        // Menu buttons.
        let mut names: Vec<&'static str> = vec![
            "button_play.png",
            "button_highscores.png",
            "button_controls.png",
            "button_settings.png",
        ];
        if !cfg!(target_os = "android") {
            names.push("button_exit.png");
        }
        let buttons = self.button_column(&names);
        for (i, b) in buttons.iter().enumerate() {
            self.hover(i + 1, b.hovered());
            if b.draw(&self.assets) {
                self.sfx("mouseclick");
                match i {
                    0 => {
                        self.sfx("ui_select");
                        self.screen = Screen::Difficulty;
                    }
                    1 => self.screen = Screen::Highscores,
                    2 => self.screen = Screen::Help(0),
                    3 => self.screen = Screen::Settings,
                    _ => std::process::exit(0),
                }
            }
        }
    }

    fn screen_difficulty(&mut self) {
        ui::draw_dim();
        let names = [
            "button_bottomless.png",
            "button_easy.png",
            "button_hard.png",
            "button_terrain.png",
            "button_prev.png",
        ];
        let buttons = self.button_column(&names);
        let u = ui::ui_scale();
        ui::text_plain_centered(
            &self.assets,
            "SELECT DIFFICULTY",
            screen_width() / 2.0,
            screen_height() * 0.10,
            (20.0 * u) as u16,
            theme::GOLD,
        );
        for (i, b) in buttons.iter().enumerate() {
            self.hover(10 + i, b.hovered());
            if b.draw(&self.assets) {
                self.sfx("mouseclick");
                match i {
                    0 => self.start(Difficulty::Classic),
                    1 => self.start(Difficulty::Easy),
                    2 => self.start(Difficulty::Hard),
                    3 => {
                        self.sfx("ui_select");
                        self.pending = Some(PendingWorld::NewTerrain);
                    }
                    _ => self.screen = Screen::Welcome,
                }
            }
        }
    }

    fn start(&mut self, diff: Difficulty) {
        self.sfx("ui_select");
        self.pending = Some(PendingWorld::NewGame(diff));
    }

    fn screen_settings(&mut self) {
        ui::draw_dim();
        let u = ui::ui_scale();
        let panel_w = 520.0 * u;
        let panel_h = 300.0 * u;
        let rect = Rect::new(
            screen_width() / 2.0 - panel_w / 2.0,
            screen_height() / 2.0 - panel_h / 2.0,
            panel_w,
            panel_h,
        );
        ui::draw_panel(rect);
        ui::text_plain_centered(
            &self.assets,
            "SETTINGS",
            screen_width() / 2.0,
            rect.y + 30.0 * u,
            (22.0 * u) as u16,
            theme::GOLD,
        );

        let row_x = rect.x + 36.0 * u;
        let mut y = rect.y + 56.0 * u;
        let mut drag_value = None;
        for (i, (label, key)) in [
            ("MASTER VOLUME", VolumeChannel::Master),
            ("MUSIC VOLUME", VolumeChannel::Music),
            ("SFX VOLUME", VolumeChannel::Sfx),
        ]
        .iter()
        .enumerate()
        {
            let value = match key {
                VolumeChannel::Master => self.save.settings.master,
                VolumeChannel::Music => self.save.settings.music,
                VolumeChannel::Sfx => self.save.settings.sfx,
            };
            let v = ui::slider(
                &self.assets,
                label,
                row_x,
                y,
                320.0 * u,
                value,
                (13.0 * u) as u16,
            );
            if v.is_some() {
                self.hover(20 + i, true);
            }
            if let Some(v) = v {
                drag_value = Some((i, v));
            }
            y += 62.0 * u;
        }
        if let Some((i, v)) = drag_value {
            self.slider_drag = Some(i);
            match i {
                0 => self.save.settings.master = v,
                1 => self.save.settings.music = v,
                _ => self.save.settings.sfx = v,
            }
        } else if self.slider_drag.is_some() && !ui::pointer_down() {
            self.slider_drag = None;
            self.save.save();
        }

        if let Some(new_particles) = ui::toggle(
            &self.assets,
            "PARTICLES",
            row_x,
            y + 4.0 * u,
            self.save.settings.particles,
            (13.0 * u) as u16,
        ) {
            self.save.settings.particles = new_particles;
            self.fx.enabled = new_particles;
            self.sfx("mouseclick");
            self.save.save();
        }

        // Music volume changes apply on the next track start; stop now so the
        // slider feels responsive.
        if self.slider_drag == Some(1) && self.save.settings.music == 0 {
            self.audio.stop_music(&self.assets);
        }

        // Back button.
        let back = ui::Button::new(
            "button_prev.png",
            screen_width() - 50.0 * u,
            screen_height() - 50.0 * u,
            62.0 * u,
        );
        self.hover(30, back.hovered());
        if back.draw(&self.assets) {
            self.sfx("mouseclick");
            self.save.save();
            self.screen = Screen::Welcome;
        }
    }

    fn screen_help(&mut self, page: usize) {
        ui::draw_dim();
        let u = ui::ui_scale();
        let pages: [( &str, &str, &str, &str); 5] = [
            (
                "move.jpg",
                "WALKING",
                "HOLD ON THE GROUND TO WALK TOWARD YOUR FINGER.\nDESKTOP: A / D OR ARROW KEYS.",
                "",
            ),
            (
                "jump.jpg",
                "JUMPING",
                "SWIPE UP TO JUMP. JUMP AGAIN IN MID-AIR.\nMULTI-JUMP BOOTS ALLOW UNLIMITED JUMPS.\nDESKTOP: W / UP / SPACE.",
                "",
            ),
            (
                "fire.jpg",
                "SHOOTING",
                "TAP ANYWHERE TO FIRE A ROCKET AT THAT POINT.\nONE ROCKET IN THE AIR AT A TIME.\nARMOR PIERCING ROCKETS FLY THROUGH EVERYTHING.",
                "",
            ),
            (
                "dig.jpg",
                "DIGGING",
                "TOUCH AND HOLD THE GUN, THEN DRAG TO DIG A TUNNEL.\nKEEP THE CURSOR NEAR THE GUN.\nDESKTOP: HOLD S AND STEER WITH A / D.",
                "",
            ),
            (
                "background.png",
                "HINTS",
                "CAPTURE WOUNDED PILOTS FOR EXTRA LIVES.\nGAS CARRIERS KILL ON TOUCH - SHOOT THEM.\nSHOOT DOWN THE HIGH ALTITUDE BOMBER.\nDISARMED WARHEADS TRADE FOR SUPPLY CRATES.",
                "",
            ),
        ];
        let (img, title, body, _) = pages[page.min(4)];

        // Image scaled into the left half.
        let tex = self.assets.t(img);
        let max_w = screen_width() * 0.46;
        let max_h = screen_height() * 0.70;
        let iw = tex.width();
        let ih = tex.height();
        let fit = (max_w / iw).min(max_h / ih);
        let dw = iw * fit;
        let dh = ih * fit;
        let ix = screen_width() * 0.06;
        let iy = screen_height() / 2.0 - dh / 2.0;
        draw_texture_ex(
            &tex,
            ix,
            iy,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(dw, dh)),
                ..Default::default()
            },
        );
        draw_rectangle_lines(ix, iy, dw, dh, 2.0, theme::PANEL_EDGE);

        // Title + body text on the right.
        let tx = screen_width() * 0.58;
        ui::text_plain_centered(
            &self.assets,
            title,
            tx + (screen_width() * 0.36) / 2.0,
            screen_height() * 0.22,
            (26.0 * u) as u16,
            theme::GOLD,
        );
        let mut by = screen_height() * 0.34;
        for line in body.lines() {
            ui::text_plain(
                &self.assets,
                line,
                tx,
                by,
                (12.0 * u) as u16,
                theme::GOLD_SOFT,
            );
            by += 22.0 * u;
        }

        // Prev / next / ok buttons.
        let size = 62.0 * u;
        let by = screen_height() - size / 2.0 - 20.0 * u;
        let cx = screen_width() / 2.0;
        let prev = ui::Button::new("button_prev_controls.png", cx - size * 1.2, by, size);
        let ok = ui::Button::new("button_ok_controls.png", cx, by, size);
        let next = ui::Button::new("button_next_controls.png", cx + size * 1.2, by, size);
        self.hover(40, prev.hovered());
        self.hover(41, ok.hovered());
        self.hover(42, next.hovered());
        if prev.draw(&self.assets) {
            self.sfx("mouseclick");
            self.screen = Screen::Help(page.saturating_sub(1));
        }
        if ok.draw(&self.assets) {
            self.sfx("mouseclick");
            self.screen = Screen::Welcome;
        }
        if next.draw(&self.assets) {
            self.sfx("mouseclick");
            self.screen = Screen::Help((page + 1).min(4));
        }
    }

    fn screen_highscores(&mut self) {
        ui::draw_dim();
        let u = ui::ui_scale();
        ui::text_plain_centered(
            &self.assets,
            "HIGHSCORES",
            screen_width() / 2.0,
            screen_height() * 0.14,
            (26.0 * u) as u16,
            theme::GOLD,
        );
        let rows = &self.save.scores;
        if rows.is_empty() {
            ui::text_plain_centered(
                &self.assets,
                "NO SCORES YET.",
                screen_width() / 2.0,
                screen_height() / 2.0 - 10.0 * u,
                (14.0 * u) as u16,
                theme::STEEL,
            );
            ui::text_plain_centered(
                &self.assets,
                "DEFEND THE VALLEY!",
                screen_width() / 2.0,
                screen_height() / 2.0 + 14.0 * u,
                (14.0 * u) as u16,
                theme::STEEL,
            );
        } else {
            let col_name = screen_width() * 0.30;
            let col_diff = screen_width() * 0.58;
            let col_score = screen_width() * 0.74;
            let mut y = screen_height() * 0.24;
            for (i, row) in rows.iter().enumerate() {
                let col = if i == 0 {
                    theme::GOLD
                } else {
                    theme::GOLD_SOFT
                };
                ui::text_plain(
                    &self.assets,
                    &format!("#{}", i + 1),
                    screen_width() * 0.18,
                    y,
                    (13.0 * u) as u16,
                    theme::STEEL,
                );
                ui::text_plain(&self.assets, &row.name, col_name, y, (13.0 * u) as u16, col);
                ui::text_plain(
                    &self.assets,
                    &row.difficulty,
                    col_diff,
                    y,
                    (13.0 * u) as u16,
                    theme::STEEL,
                );
                ui::text_plain(
                    &self.assets,
                    &row.score.to_string(),
                    col_score,
                    y,
                    (13.0 * u) as u16,
                    col,
                );
                y += 26.0 * u;
            }
        }
        let back = ui::Button::new(
            "button_prev.png",
            screen_width() - 50.0 * u,
            screen_height() - 50.0 * u,
            62.0 * u,
        );
        self.hover(50, back.hovered());
        if back.draw(&self.assets) {
            self.sfx("mouseclick");
            self.screen = Screen::Welcome;
        }
    }

    fn screen_playing(&mut self) {
        let u = ui::ui_scale();
        let sw = screen_width();
        let sh = screen_height();

        // HUD: score + wave top-left.
        ui::draw_text_outlined(
            &self.assets,
            &format!("SCORE {}", self.state.score()),
            14.0 * u,
            24.0 * u,
            (14.0 * u) as u16,
            theme::GOLD,
        );
        ui::draw_text_outlined(
            &self.assets,
            &format!("WAVE {}", self.state.wave.wave.max(1)),
            14.0 * u,
            44.0 * u,
            (11.0 * u) as u16,
            theme::STEEL,
        );

        // Upgrade indicators under the score.
        let mut ix = 14.0 * u;
        let iy = 58.0 * u;
        if let Some(gun) = self.state.gun() {
            let available = (gun.ammo - gun.rockets_in_air).max(0);
            for _ in 0..available.min(3) {
                sprite_screen(
                    &self.assets,
                    "rocket.png",
                    ix,
                    iy,
                    18.0 * u,
                    5.0 * u,
                    false,
                    0.0,
                    WHITE,
                );
                ix += 22.0 * u;
            }
            if gun.piercing {
                sprite_screen(
                    &self.assets,
                    "redstar.png",
                    ix,
                    iy - 6.0 * u,
                    12.0 * u,
                    12.0 * u,
                    false,
                    0.0,
                    WHITE,
                );
                ix += 16.0 * u;
            }
            if gun.has_unlimited_jumps() {
                sprite_screen(
                    &self.assets,
                    "greenstar.png",
                    ix,
                    iy - 6.0 * u,
                    12.0 * u,
                    12.0 * u,
                    false,
                    0.0,
                    WHITE,
                );
            }
        }

        // Lives icons top-right (soldier_small per spec §4.6).
        let lives = self.state.lives.max(0);
        let icon_h = 30.0 * u;
        let icon_w = icon_h * (12.0 / 26.0);
        for i in 0..lives.min(8) {
            sprite_screen(
                &self.assets,
                "soldier_small.png",
                sw - 16.0 * u - icon_w - i as f32 * (icon_w + 6.0 * u),
                12.0 * u,
                icon_w,
                icon_h,
                false,
                0.0,
                WHITE,
            );
        }

        // Pause button (top-left corner, clear of the score? use right side
        // below lives).
        let pb = ui::pause_button(&self.assets, sw - 26.0 * u, sh - 26.0 * u, 36.0 * u);
        self.hover(60, pb);
        if pb {
            self.sfx("mouseclick");
            self.paused = true;
            self.input.reset();
        }

        // Pause overlay.
        if self.paused {
            ui::draw_dim();
            let pw = 380.0 * u;
            let ph = 220.0 * u;
            let rect = Rect::new(sw / 2.0 - pw / 2.0, sh / 2.0 - ph / 2.0, pw, ph);
            ui::draw_panel(rect);
            ui::text_plain_centered(
                &self.assets,
                "PAUSED",
                sw / 2.0,
                rect.y + 44.0 * u,
                (24.0 * u) as u16,
                theme::GOLD,
            );
            let resume = ui::TextButton::new(
                "RESUME",
                sw / 2.0,
                rect.y + 90.0 * u,
                220.0 * u,
                44.0 * u,
                (16.0 * u) as u16,
            );
            self.hover(61, resume.hovered());
            if resume.draw(&self.assets) {
                self.sfx("mouseclick");
                self.paused = false;
            }
            let quit = ui::TextButton::new(
                "QUIT TO MENU",
                sw / 2.0,
                rect.y + 150.0 * u,
                220.0 * u,
                44.0 * u,
                (16.0 * u) as u16,
            );
            self.hover(62, quit.hovered());
            if quit.draw(&self.assets) {
                self.sfx("mouseclick");
                self.pending = Some(PendingWorld::BackToMenu);
            }
            if is_key_pressed(KeyCode::Escape) || is_key_pressed(KeyCode::P) {
                self.paused = false;
                self.sfx("mouseclick");
            }
        }
    }

    fn screen_game_over(&mut self) {
        ui::draw_dim();
        let u = ui::ui_scale();
        let sw = screen_width();
        let sh = screen_height();

        if self.name_entry.is_some() {
            // ----- Name entry for a new record (taken out to appease borrows) -----
            let mut ne = self.name_entry.take().unwrap();
            let mut confirmed = false;
            let pw = 560.0 * u;
            let ph = 380.0 * u;
            let rect = Rect::new(sw / 2.0 - pw / 2.0, sh / 2.0 - ph / 2.0, pw, ph);
            ui::draw_panel(rect);
            let star = 44.0 * u;
            sprite_screen(
                &self.assets,
                "star_big_on.png",
                sw / 2.0 - star / 2.0,
                rect.y + 18.0 * u,
                star,
                star,
                false,
                0.0,
                WHITE,
            );
            ui::text_plain_centered(
                &self.assets,
                "NEW RECORD!",
                sw / 2.0,
                rect.y + 84.0 * u,
                (22.0 * u) as u16,
                theme::GOLD,
            );
            ui::text_plain_centered(
                &self.assets,
                "CHOOSE YOUR NAME FOR THE HIGHSCORE:",
                sw / 2.0,
                rect.y + 112.0 * u,
                (11.0 * u) as u16,
                theme::STEEL,
            );
            ui::text_plain_centered(
                &self.assets,
                &format!("> {} _", ne.draft),
                sw / 2.0,
                rect.y + 140.0 * u,
                (16.0 * u) as u16,
                theme::GOLD_SOFT,
            );

            // Desktop typing.
            if let Some(c) = get_char_pressed() {
                if c.is_ascii_graphic() && ne.draft.len() < 12 {
                    ne.draft.push(c.to_ascii_uppercase());
                }
            }
            if is_key_pressed(KeyCode::Backspace) {
                ne.draft.pop();
            }

            // On-screen letter grid (touch friendly).
            let rows = ["ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZ0123"];
            let mut gy = rect.y + 158.0 * u;
            for row in rows {
                let n = row.len() as f32;
                let bw = 42.0 * u;
                let gap = 6.0 * u;
                let total = n * bw + (n - 1.0) * gap;
                let mut x = sw / 2.0 - total / 2.0;
                for c in row.chars() {
                    let b = ui::TextButton::new(
                        c.to_string(),
                        x + bw / 2.0,
                        gy + 14.0 * u,
                        bw,
                        28.0 * u,
                        (12.0 * u) as u16,
                    );
                    if b.draw(&self.assets) && ne.draft.len() < 12 {
                        ne.draft.push(c);
                        self.sfx("ui_hover");
                    }
                    x += bw + gap;
                }
                gy += 34.0 * u;
            }
            // Space / Del / OK.
            let oy = gy + 8.0 * u;
            let space = ui::TextButton::new(
                "SPACE",
                sw / 2.0 - 150.0 * u,
                oy + 16.0 * u,
                90.0 * u,
                32.0 * u,
                (11.0 * u) as u16,
            );
            let del = ui::TextButton::new(
                "DEL",
                sw / 2.0,
                oy + 16.0 * u,
                90.0 * u,
                32.0 * u,
                (11.0 * u) as u16,
            );
            let ok = ui::TextButton::new(
                "OK",
                sw / 2.0 + 150.0 * u,
                oy + 16.0 * u,
                90.0 * u,
                32.0 * u,
                (11.0 * u) as u16,
            );
            self.hover(70, space.hovered());
            self.hover(71, del.hovered());
            self.hover(72, ok.hovered());
            if space.draw(&self.assets) && ne.draft.len() < 12 {
                ne.draft.push(' ');
            }
            if del.draw(&self.assets) {
                ne.draft.pop();
            }
            let mut confirm = ok.draw(&self.assets);
            if is_key_pressed(KeyCode::Enter) {
                confirm = true;
            }
            if confirm {
                let final_name = if ne.draft.trim().is_empty() {
                    "PLAYER".to_owned()
                } else {
                    ne.draft.trim().to_owned()
                };
                self.save.name = final_name.clone();
                // Patch the stored row for this run.
                let key = (ne.entry.score, ne.entry.timestamp_ms);
                if let Some(row) = self
                    .save
                    .scores
                    .iter_mut()
                    .find(|r| (r.score, r.timestamp_ms) == key)
                {
                    row.name = final_name;
                }
                self.save.save();
                confirmed = true;
                self.sfx("ui_select");
            }
            if !confirmed {
                self.name_entry = Some(ne);
            }
            return;
        }

        // ----- Score dialog (spec §4.8) -----
        let score = self.state.score();
        let pw = 520.0 * u;
        let ph = 320.0 * u;
        let rect = Rect::new(sw / 2.0 - pw / 2.0, sh / 2.0 - ph / 2.0, pw, ph);
        ui::draw_panel(rect);
        let star = 44.0 * u;
        sprite_screen(
            &self.assets,
            "star_big_on.png",
            sw / 2.0 - star / 2.0,
            rect.y + 18.0 * u,
            star,
            star,
            false,
            0.0,
            WHITE,
        );
        ui::text_plain_centered(
            &self.assets,
            "GAME OVER",
            sw / 2.0,
            rect.y + 86.0 * u,
            (24.0 * u) as u16,
            theme::ALERT,
        );
        ui::text_plain_centered(
            &self.assets,
            &format!("YOUR SCORE: {score} (WAVES)"),
            sw / 2.0,
            rect.y + 122.0 * u,
            (15.0 * u) as u16,
            theme::GOLD_SOFT,
        );
        ui::text_plain_centered(
            &self.assets,
            &format!(
                "YOU ACHIEVED THE RANK OF {}",
                loyal_defender_core::rank_name(score).to_uppercase()
            ),
            sw / 2.0,
            rect.y + 150.0 * u,
            (13.0 * u) as u16,
            theme::GOLD,
        );
        let next_line = match loyal_defender_core::scoring::waves_to_next_rank(score) {
            Some(n) => {
                let next = loyal_defender_core::scoring::RANKS
                    [loyal_defender_core::scoring::rank_index(score) + 1];
                format!("{n} MORE WAVES TO REACH {}", next.to_uppercase())
            }
            None => "YOU HAVE REACHED THE HIGHEST POSSIBLE RANK!".to_owned(),
        };
        ui::text_plain_centered(
            &self.assets,
            &next_line,
            sw / 2.0,
            rect.y + 172.0 * u,
            (11.0 * u) as u16,
            theme::STEEL,
        );
        if let Some(rank) = self.new_record_rank {
            ui::text_plain_centered(
                &self.assets,
                &format!("NEW RECORD - RANK #{}", rank + 1),
                sw / 2.0,
                rect.y + 196.0 * u,
                (12.0 * u) as u16,
                theme::GOLD,
            );
        }

        let retry = ui::TextButton::new(
            "PLAY AGAIN",
            sw / 2.0 - 120.0 * u,
            rect.y + 254.0 * u,
            210.0 * u,
            44.0 * u,
            (15.0 * u) as u16,
        );
        let menu = ui::TextButton::new(
            "MENU",
            sw / 2.0 + 120.0 * u,
            rect.y + 254.0 * u,
            210.0 * u,
            44.0 * u,
            (15.0 * u) as u16,
        );
        self.hover(80, retry.hovered());
        self.hover(81, menu.hovered());
        if retry.draw(&self.assets) {
            self.sfx("ui_select");
            self.pending = Some(PendingWorld::NewGame(self.state.difficulty));
        }
        if menu.draw(&self.assets) {
            self.sfx("mouseclick");
            self.pending = Some(PendingWorld::BackToMenu);
        }
    }
}

/// The sound sample for an `Explosion` event (GAME_SPEC §10 trigger map).
fn explosion_sample(kind: ExplosionKind, radius: f32, scale: f32) -> &'static str {
    match kind {
        ExplosionKind::Rocket => "rocketexplosion",
        ExplosionKind::Bomb => "bombexplosion",
        ExplosionKind::Napalm => "napalmexplosion",
        ExplosionKind::Cluster => "clusterbombexplosion",
        // Gas: ground burst (radius 25·d) → gasbombexplosion; the smaller
        // 20·d burst is the shot-down gas bomb (clusterfragmentexplode).
        ExplosionKind::Gas => {
            if radius >= 25.0 * scale - 0.5 {
                "gasbombexplosion"
            } else {
                "clusterfragmentexplode"
            }
        }
        ExplosionKind::NukeAir => "clusterfragmentexplode",
        ExplosionKind::Fragment => "clusterfragmentexplode",
        ExplosionKind::Grenade => "clusterfragmentexplode",
        ExplosionKind::BulletGround => "bullethitsground",
    }
}

/// Screen-space sprite draw helper for UI layers.
#[allow(clippy::too_many_arguments)]
fn sprite_screen(
    assets: &Assets,
    name: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    facing: bool,
    rotation: f32,
    tint: Color,
) {
    let tex = assets.t(name);
    draw_texture_ex(
        &tex,
        x,
        y,
        tint,
        DrawTextureParams {
            dest_size: Some(vec2(w, h)),
            flip_x: facing,
            rotation,
            ..Default::default()
        },
    );
}

fn glow_screen(assets: &Assets, cx: f32, cy: f32, size: f32, color: Color) {
    let tex = assets.t("fx_glow.png");
    draw_texture_ex(
        &tex,
        cx - size / 2.0,
        cy - size / 2.0,
        color,
        DrawTextureParams {
            dest_size: Some(vec2(size, size)),
            ..Default::default()
        },
    );
}

/// Run the app (called from the binary's macroquad main).
pub async fn run() {
    set_pc_assets_folder("assets");
    let mut app = App::new().await;
    let vol = app.vol(VolumeChannel::Music);
    app.audio.set_music(&app.assets, MusicSlot::Menu, vol);
    loop {
        app.frame(get_frame_time()).await;
        next_frame().await;
    }
}
