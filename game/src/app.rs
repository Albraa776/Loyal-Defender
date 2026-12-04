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
use crate::layout;
use crate::persist::{self, SaveData, VolumeChannel};
use crate::probe;
use crate::render::{draw_world, world_view, Snapshot, TerrainRenderer};
use crate::theme;
use crate::ui;

/// Fixed simulation step (core is 25 Hz).
const TICK: f32 = 0.04;

/// Window configuration (desktop cosmetics; Android enables immersive fullscreen).
pub fn conf() -> Conf {
    Conf {
        window_title: "Loyal Defender".to_owned(),
        window_width: 800,
        window_height: 480,
        window_resizable: true,
        high_dpi: true,
        fullscreen: cfg!(target_os = "android"),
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

impl Screen {
    /// Stable identifier published in `uiprobe.json`.
    fn probe_name(self) -> &'static str {
        match self {
            Screen::Welcome => "welcome",
            Screen::Difficulty => "difficulty",
            Screen::Settings => "settings",
            Screen::Help(_) => "help",
            Screen::Highscores => "highscores",
            Screen::Playing => "playing",
            Screen::GameOver => "game_over",
        }
    }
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
    /// Seed chosen by "Generate New Terrain"; reused by the next match so the
    /// button actually affects the world the player is about to play.
    next_match_seed: Option<i64>,
    /// Monotonic count of player fire presses, published in the CI probe so a
    /// smoke test can prove the tap actually fired instead of trusting pixels.
    shots_fired: u64,
    /// Frozen render clock while paused (particles/rotors must not advance).
    world_time: f64,
    name_entry: Option<NameEntry>,
    new_record_rank: Option<usize>,
    /// Hover-sound bookkeeping (index of the currently hovered widget).
    hover_slot: Option<usize>,
    /// Which slider row is currently accepting drags (master/music/sfx).
    slider_drag: Option<usize>,
    /// Root-screen Back guard: armed by the first Back press on Welcome, so a
    /// second press within the window exits (the on-screen Exit button is
    /// desktop-only). A single stray Back never kills the app.
    back_quit_armed: Option<std::time::Instant>,
    /// Self-describing UI probe consumed by the CI emulator smoke test.
    probe: probe::Probe,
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

fn difficulty_from_name(name: &str) -> Difficulty {
    match name {
        "Hard" => Difficulty::Hard,
        "Classic" => Difficulty::Classic,
        _ => Difficulty::Easy,
    }
}

impl App {
    pub fn new(assets: Assets) -> Self {
        let save = SaveData::load();
        let seed = now_seed();
        let (w, h) = (
            screen_width().max(320.0) as i32,
            screen_height().max(240.0) as i32,
        );
        let menu_difficulty = difficulty_from_name(&save.settings.last_difficulty);
        let state = GameState::new(w, h, menu_difficulty, seed);
        let terrain = TerrainRenderer::new(&state.terrain, &assets);
        let fx = Fx::new(
            w as f32,
            h as f32,
            seed as u64,
            save.settings.particles_enabled(),
        );
        let mut input = InputManager::new();
        input.set_tap_window_ms(save.settings.tap_ms_clamped());
        Self {
            audio: Audio::new(),
            fx,
            input,
            prev: Snapshot::default(),
            sim_acc: 0.0,
            screen: Screen::Welcome,
            paused: false,
            pending: None,
            next_match_seed: None,
            shots_fired: 0,
            world_time: 0.0,
            name_entry: None,
            new_record_rank: None,
            hover_slot: None,
            slider_drag: None,
            back_quit_armed: None,
            probe: probe::Probe::default(),
            assets,
            save,
            state,
            terrain,
        }
    }

    fn current_world_dims() -> (i32, i32) {
        (
            screen_width().round().max(320.0) as i32,
            screen_height().round().max(240.0) as i32,
        )
    }

    fn pause_button_layout() -> (f32, f32, f32) {
        layout::pause_button_layout(screen_width(), screen_height())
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

    /// Rebuild the world at the current screen dimensions (Android fullscreen
    /// insets settling or a window resize changed the viewport). With
    /// `restart_match`, also (re)starts the match for the current difficulty —
    /// used when the viewport drifts during `Screen::Playing`, where the
    /// simulation state is dimension-dependent.
    fn rebuild_world(&mut self, restart_match: bool) {
        let seed = now_seed();
        let (w, h) = Self::current_world_dims();
        let difficulty = self.state.difficulty;
        let mut events = Vec::new();
        self.state = GameState::new(w, h, difficulty, seed);
        if restart_match {
            self.state.start_game(difficulty, seed, &mut events);
        }
        self.terrain = TerrainRenderer::new(&self.state.terrain, &self.assets);
        self.fx = Fx::new(
            w as f32,
            h as f32,
            seed as u64,
            self.save.settings.particles,
        );
        self.prev = Snapshot::of(&self.state);
        if restart_match {
            self.paused = false;
            self.sim_acc = 0.0;
            self.input.reset();
            self.post_tick(&events);
        }
    }

    // ------------------------------------------------------------------
    // Frame

    pub async fn frame(&mut self, dt: f32) {
        let dt = dt.min(0.25);

        // Adapt the menu diorama if the viewport changed. During a live match we
        // NEVER rebuild: the world is simulation state, not decoration, and a
        // resize/inset settle must not wipe the run. The renderer letterboxes
        // the existing world instead (render.rs `world_view`).
        if self.pending.is_none() {
            let (w, h) = Self::current_world_dims();
            let drifted = (w - self.state.width).abs() > 16 || (h - self.state.height).abs() > 16;
            if drifted && !matches!(self.screen, Screen::Playing | Screen::GameOver) {
                self.rebuild_world(false);
            }
        }

        // Deferred world transitions.
        if let Some(p) = self.pending.take() {
            match p {
                PendingWorld::NewGame(diff) => {
                    let seed = self.next_match_seed.take().unwrap_or_else(now_seed);
                    let (w, h) = Self::current_world_dims();
                    let mut events = Vec::new();
                    self.state = GameState::new(w, h, diff, seed);
                    self.state.start_game(diff, seed, &mut events);
                    self.terrain = TerrainRenderer::new(&self.state.terrain, &self.assets);
                    self.fx = Fx::new(
                        w as f32,
                        h as f32,
                        seed as u64,
                        self.save.settings.particles,
                    );
                    self.prev = Snapshot::of(&self.state);
                    self.screen = Screen::Playing;
                    self.paused = false;
                    self.sim_acc = 0.0;
                    self.shots_fired = 0;
                    self.world_time = 0.0;
                    self.input.reset();
                    self.post_tick(&events);
                }
                PendingWorld::BackToMenu => {
                    let seed = now_seed();
                    let (w, h) = Self::current_world_dims();
                    self.state = GameState::new(w, h, self.state.difficulty, seed);
                    self.terrain = TerrainRenderer::new(&self.state.terrain, &self.assets);
                    self.fx = Fx::new(
                        w as f32,
                        h as f32,
                        seed as u64,
                        self.save.settings.particles,
                    );
                    self.prev = Snapshot::of(&self.state);
                    self.screen = Screen::Welcome;
                    self.paused = false;
                    self.name_entry = None;
                    self.new_record_rank = None;
                    self.input.reset();
                }
                PendingWorld::NewTerrain => {
                    // Persist the chosen seed so "Generate New Terrain" changes
                    // the next match too, not just the menu diorama.
                    let seed = now_seed();
                    self.state.generate_new_terrain(seed);
                    self.next_match_seed = Some(seed);
                    self.terrain = TerrainRenderer::new(&self.state.terrain, &self.assets);
                    self.prev = Snapshot::of(&self.state);
                }
            }
        }

        // Live input.
        if !matches!(self.screen, Screen::Welcome) {
            self.back_quit_armed = None;
        }
        match self.screen {
            Screen::Playing if !self.paused => {
                let gun = self.live_gun_center();
                let (_, view) = world_view(
                    self.state.width as f32,
                    self.state.height as f32,
                    Vec2::ZERO,
                );
                let (pcx, pcy, psize) = Self::pause_button_layout();
                let pause_rect = ui::pause_button_rect(pcx, pcy, psize);
                self.input
                    .update_pointer(gun, self.state.scale, &view, Some(pause_rect));
                if is_key_pressed(KeyCode::Escape)
                    || is_key_pressed(KeyCode::P)
                    || is_key_pressed(KeyCode::Back)
                {
                    self.paused = true;
                    self.input.reset();
                    self.sfx("mouseclick");
                }
            }
            Screen::Playing => {
                // Paused: ESC / P / Back or overlay buttons resume.
                if is_key_pressed(KeyCode::Escape)
                    || is_key_pressed(KeyCode::P)
                    || is_key_pressed(KeyCode::Back)
                {
                    self.paused = false;
                    self.input.reset();
                    self.sfx("mouseclick");
                }
            }
            _ => {
                self.input.reset();
            }
        }

        // Android/TV Back navigation (the Java glue intercepts KEYCODE_BACK
        // before it can finish the activity; see game/android/ and quad.toml).
        // Back is the pause key in-game and back navigation on sub-screens; on
        // the Welcome screen (the app root) a second press within the arm
        // window exits — never a single stray press.
        if is_key_pressed(KeyCode::Back) {
            match self.screen {
                // Playing: the pause/resume branch above already handled Back.
                Screen::Playing => {}
                // Name entry must be confirmed before leaving the dialog.
                Screen::GameOver if self.name_entry.is_some() => {}
                Screen::GameOver => {
                    self.pending = Some(PendingWorld::BackToMenu);
                }
                Screen::Difficulty => {
                    self.sfx("mouseclick");
                    self.screen = Screen::Welcome;
                }
                Screen::Settings => {
                    self.sfx("mouseclick");
                    self.save.save();
                    self.screen = Screen::Welcome;
                }
                Screen::Help(_) => {
                    self.sfx("mouseclick");
                    self.screen = Screen::Welcome;
                }
                Screen::Highscores => {
                    self.sfx("mouseclick");
                    self.screen = Screen::Welcome;
                }
                Screen::Welcome => match self.back_quit_armed {
                    Some(t) if t.elapsed().as_secs_f32() <= 2.5 => {
                        std::process::exit(0);
                    }
                    _ => {
                        self.back_quit_armed = Some(std::time::Instant::now());
                        self.sfx("ui_hover");
                    }
                },
            }
        }

        // Fixed-timestep simulation.
        if !self.paused {
            self.sim_acc = (self.sim_acc + dt).min(0.5);
            while self.sim_acc >= TICK {
                self.tick_once();
                self.sim_acc -= TICK;
            }
            self.world_time += dt as f64;
        }

        // Music policy (lazy: theme loops decode on first use of their slot).
        // Pause keeps the SAME slot playing at reduced volume instead of
        // dropping the decoded loop and restarting it from 0:00.
        let music = match (self.screen, self.paused) {
            (Screen::Playing, _) => MusicSlot::Game,
            (Screen::GameOver, _) => MusicSlot::GameOver,
            _ => MusicSlot::Menu,
        };
        let music_vol = self.vol(VolumeChannel::Music);
        self.audio
            .set_music(&mut self.assets, music, music_vol)
            .await;
        if self.paused && self.screen == Screen::Playing {
            self.audio.duck_music(&self.assets, 0.25);
        } else {
            self.audio.unduck_music(&self.assets);
        }

        // FX integration each frame (fire trails, gas wisps, bomb whistles).
        if !self.paused {
            self.frame_visuals(dt);
            self.fx.update(dt);
        }
        self.render(dt);

        // Publish the self-describing UI probe after drawing, so any screen
        // change caused by this frame's clicks is already reflected.
        self.update_probe();
    }

    /// Build and publish `uiprobe.json` for the current screen. The writer
    /// only touches disk when the screen or logical viewport changed.
    fn update_probe(&mut self) {
        let sw = screen_width();
        let sh = screen_height();
        let widgets = match self.screen {
            Screen::Welcome => {
                let buttons = layout::welcome_layout(sw, sh, !cfg!(target_os = "android"));
                vec![
                    (
                        "play",
                        probe::WidgetRect::from_button(&buttons[layout::WELCOME_PLAY].button),
                    ),
                    (
                        "settings",
                        probe::WidgetRect::from_button(&buttons[layout::WELCOME_SETTINGS].button),
                    ),
                ]
            }
            Screen::Difficulty => {
                let buttons = layout::difficulty_layout(sw, sh);
                vec![(
                    "easy",
                    probe::WidgetRect::from_button(&buttons[layout::DIFFICULTY_EASY].button),
                )]
            }
            Screen::Settings => {
                let l = layout::settings_layout(sw, sh);
                vec![
                    ("toggle", probe::WidgetRect::from_rect(l.toggle_hit)),
                    ("back", probe::WidgetRect::from_button(&l.back)),
                ]
            }
            Screen::Playing => {
                let (cx, cy, size) = Self::pause_button_layout();
                vec![("pause", probe::WidgetRect::new(cx, cy, size, size))]
            }
            Screen::Help(_) | Screen::Highscores | Screen::GameOver => Vec::new(),
        };
        let game = probe::GameStateProbe {
            shots_fired: self.shots_fired,
            score: self.state.score(),
            wave: self.state.wave.wave,
            planes: self.state.planes().len(),
            projectiles: self.state.projectiles().len(),
            tick: self.state.ticks,
            paused: self.paused,
        };
        self.probe
            .update(self.screen.probe_name(), sw, sh, &widgets, game);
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
            match input {
                Input::DigStart { x, y } | Input::DigMove { x, y } => {
                    self.terrain.mark(*x, *y, 4.0 * self.state.scale + 3.0);
                }
                Input::TapFire { .. } => self.shots_fired += 1,
                _ => {}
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
                Event::WaveComplete { .. } => {
                    // Level cleared: the gun's three hit points come back.
                    if let Some(gun) = self.state.gun() {
                        let (gx, gy) = gun.body.center();
                        self.fx.glint(gx, gy, theme::OLIVE_BRIGHT);
                    }
                }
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
                Event::PlaneHit {
                    x,
                    y,
                    hp_left,
                    kind,
                } => {
                    self.sfx("plane_hit");
                    self.fx.plane_hit(*x, *y, self.state.scale);
                    self.fx.shake(1.2);
                    let _ = (hp_left, kind);
                }
                Event::PlaneDestroyed {
                    x,
                    y,
                    midair_fireball,
                    kind,
                } => {
                    // Physical wreck: the renderer sheds sprite-cut parts with
                    // their own gravity/spin, on top of the regular explosion.
                    self.sfx("plane_debris");
                    self.fx
                        .plane_wreck(*kind, *x, *y, false, self.state.scale, *midair_fireball);
                    if *midair_fireball {
                        self.sfx("crash");
                        self.fx
                            .explosion(*x, *y, 28.0 * self.state.scale, ExplosionKind::Rocket);
                    } else {
                        // The core already emitted a CrashImpact explosion
                        // (dust, dirt, crater) for this ground wreck; here we
                        // only add the heavy landing sample and shake.
                        self.sfx("crashland");
                        self.terrain.mark(*x, *y, 40.0 * self.state.scale);
                    }
                    self.fx.shake(5.0);
                }
                Event::PlaneCrashStarted { x, y, kind } => {
                    self.sfx("plane_hit");
                    self.fx.plane_hit(*x, *y, self.state.scale);
                    let _ = kind;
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
                Event::CrateLanded { x, y, kind } => {
                    // Gift name appears the moment the box hits the ground.
                    self.fx.glint(*x, *y, theme::crate_glint(kind));
                    self.fx
                        .float_label(theme::crate_label(kind), *x, *y - 26.0 * self.state.scale);
                }
                Event::PlayerHit { x, y, remaining } => {
                    self.sfx("ooh");
                    self.fx.hit_flash(0.45);
                    self.fx.shake(4.0);
                    self.fx.float_label(
                        format!("HIT  {}", remaining),
                        *x,
                        *y - 18.0 * self.state.scale,
                    );
                }
                Event::HelperSpawned { x, y } => {
                    self.sfx("parachute");
                    self.fx
                        .float_label("HELPER BOT", *x, *y - 14.0 * self.state.scale);
                }
                Event::AutoFlakFired { x, y } => {
                    // Machine-gun chatter, not another rocket launch.
                    self.sfx("gunfire");
                    self.fx.muzzle(*x, *y, 0.0, self.state.scale * 0.45);
                }
                Event::HelperFired { x, y } => {
                    self.sfx("rocketlaunch");
                    self.fx.muzzle(*x, *y, 0.0, self.state.scale * 0.7);
                }
                Event::HelperExpired { x, y } => {
                    self.sfx("ui_hover");
                    self.fx.glint(*x, *y, Color::new(0.55, 0.95, 0.45, 1.0));
                }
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
            | ExplosionKind::Grenade
            | ExplosionKind::CrashImpact => self.terrain.mark(x, y, radius),
            // Chopper rockets dig a 10·d crater; plain bullets don't dig.
            ExplosionKind::BulletGround => {
                if radius >= 9.0 * self.state.scale {
                    self.terrain.mark(x, y, radius);
                }
            }
            ExplosionKind::Gas | ExplosionKind::NukeAir => {}
        }
    }

    /// Record the current run's score without entering the game-over flow.
    /// Used by "Quit to menu" so abandoning a run does not lose the highscore.
    fn record_run_score(&mut self) {
        let score = self.state.score();
        if score <= 0 {
            return;
        }
        let diff = difficulty_name(self.state.difficulty).to_owned();
        let name = if self.save.name.is_empty() {
            "PLAYER".to_owned()
        } else {
            self.save.name.clone()
        };
        self.save.submit(HighscoreEntry {
            name,
            score,
            difficulty: diff,
            timestamp_ms: now_millis(),
        });
        self.save.save();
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
            self.world_time,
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

    fn screen_welcome(&mut self) {
        let u = ui::ui_scale();
        let sw = screen_width();
        let sh = screen_height();

        // Title.
        let title = "LOYAL DEFENDER";
        let size = ((48.0 * u).min(sw * 0.085)) as u16;
        let dims = measure_text(title, Some(&self.assets.font), size, 1.0);
        let ty = sh * 0.21;
        // Gold glow behind the title.
        glow_screen(
            &self.assets,
            sw / 2.0,
            ty - size as f32 * 0.35,
            dims.width * 1.4,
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
            ty + 20.0 * u,
            (11.0 * u) as u16,
            theme::STEEL,
        );

        // Decorative gun standing on the live menu terrain (mapped through WorldView).
        let (_, view) = world_view(
            self.state.width as f32,
            self.state.height as f32,
            Vec2::ZERO,
        );
        let scale = self.state.scale;
        let gx = self.state.width as f32 / 2.0;
        let gy = self
            .state
            .terrain
            .ground_below(self.state.width / 2, self.state.height / 3);
        let s_pos = view.to_screen(gx - 9.0 * scale, gy as f32 - 39.0 * scale);
        sprite_screen(
            &self.assets,
            "soldier11.png",
            s_pos.x,
            s_pos.y,
            18.0 * scale * view.scale,
            39.0 * scale * view.scale,
            false,
            0.0,
            WHITE,
        );
        let l_pos = view.to_screen(gx - 7.0 * scale, gy as f32 - 52.0 * scale);
        sprite_screen(
            &self.assets,
            "rocketlauncher.png",
            l_pos.x,
            l_pos.y,
            14.0 * scale * view.scale,
            38.0 * scale * view.scale,
            false,
            0.0,
            WHITE,
        );

        // Menu buttons in a horizontal row clear of header & terrain. Geometry
        // comes from layout.rs, shared with probe.rs.
        let buttons = layout::welcome_layout(sw, sh, !cfg!(target_os = "android"));
        let label_sz = (10.0 * u).max(8.0) as u16;
        for (i, item) in buttons.iter().enumerate() {
            let b = &item.button;
            self.hover(i + 1, b.hovered());
            let clicked = b.draw(&self.assets);
            ui::draw_text_outlined_centered(
                &self.assets,
                item.label,
                b.cx,
                b.cy + b.size / 2.0 + 16.0 * u,
                label_sz,
                theme::GOLD_SOFT,
            );
            if clicked {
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

        // Root-screen Back hint (armed by the first Back press; see the
        // Welcome arm in the Back handler).
        if let Some(t) = self.back_quit_armed {
            if t.elapsed().as_secs_f32() <= 2.5 {
                ui::text_plain_centered(
                    &self.assets,
                    "PRESS BACK AGAIN TO EXIT",
                    sw / 2.0,
                    sh * 0.93,
                    (10.0 * u).max(8.0) as u16,
                    theme::GOLD_SOFT,
                );
            }
        }
    }

    fn screen_difficulty(&mut self) {
        ui::draw_dim();
        let u = ui::ui_scale();
        let sw = screen_width();
        let sh = screen_height();
        ui::draw_text_outlined_centered(
            &self.assets,
            "SELECT DIFFICULTY",
            sw / 2.0,
            sh * 0.22,
            (22.0 * u) as u16,
            theme::GOLD,
        );
        ui::text_plain_centered(
            &self.assets,
            "CLASSIC: NO WATER  |  EASY / HARD: RISING SEA",
            sw / 2.0,
            sh * 0.22 + 22.0 * u,
            (10.0 * u).max(8.0) as u16,
            theme::STEEL,
        );
        let buttons = layout::difficulty_layout(sw, sh);
        let label_sz = (10.0 * u).max(8.0) as u16;
        for (i, item) in buttons.iter().enumerate() {
            let b = &item.button;
            self.hover(10 + i, b.hovered());
            let clicked = b.draw(&self.assets);
            ui::draw_text_outlined_centered(
                &self.assets,
                item.label,
                b.cx,
                b.cy + b.size / 2.0 + 16.0 * u,
                label_sz,
                theme::GOLD_SOFT,
            );
            if clicked {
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
        // Remember the player's last choice for the menu diorama next launch.
        self.save.settings.last_difficulty = difficulty_name(diff).to_owned();
        self.save.save();
        self.pending = Some(PendingWorld::NewGame(diff));
    }

    fn screen_settings(&mut self) {
        ui::draw_dim();
        let sw = screen_width();
        let sh = screen_height();
        let l = layout::settings_layout(sw, sh);
        let rect = l.panel;
        let su = l.su;
        ui::draw_panel(rect);
        ui::text_plain_centered(
            &self.assets,
            "SETTINGS",
            sw / 2.0,
            rect.y + 30.0 * su,
            (22.0 * su).max(12.0) as u16,
            theme::GOLD,
        );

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
            let row = &l.sliders[i];
            let v = ui::slider_at(
                &self.assets,
                label,
                row.label_y,
                row.track,
                row.hit,
                value,
                row.font,
            );
            if v.is_some() {
                self.hover(20 + i, true);
            }
            if let Some(v) = v {
                drag_value = Some((i, v));
            }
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

        if let Some(new_particles) = ui::toggle_at(
            &self.assets,
            "PARTICLES",
            l.toggle_box,
            l.toggle_hit,
            self.save.settings.particles_enabled(),
            l.toggle_font,
        ) {
            // Keep the 5-level density in sync: off -> 0, on -> default (2).
            self.save.settings.set_particle_level(if new_particles {
                persist::PARTICLE_LEVEL_DEFAULT
            } else {
                0
            });
            self.fx.enabled = new_particles;
            self.sfx("mouseclick");
            self.save.save();
        }

        // Tap-time slider (150..=700 ms): the input manager uses it for the
        // tap-vs-hold window, so changing it takes effect immediately.
        let tap_row = &l.tap_slider;
        let tap_label = format!("{} MS", self.save.settings.tap_ms_clamped());
        if let Some(v) = ui::slider_at_range(
            &self.assets,
            "TAP TIME",
            tap_row.label_y,
            tap_row.track,
            tap_row.hit,
            self.save.settings.tap_ms_clamped(),
            layout::TAP_TIME_MIN,
            layout::TAP_TIME_MAX,
            &tap_label,
            tap_row.font,
        ) {
            self.save.settings.set_tap_ms(v);
            self.input
                .set_tap_window_ms(self.save.settings.tap_ms_clamped());
            self.save.save();
        }

        // Particle density stepper (0..=4).
        let stepper = &l.particle_stepper;
        if let Some(change) = ui::stepper_at(
            &self.assets,
            "PARTICLE DENSITY",
            stepper.label_x,
            stepper.label_y,
            stepper.minus,
            stepper.plus,
            stepper.value_center,
            self.save.settings.particle_level,
            stepper.min,
            stepper.max,
            stepper.font,
        ) {
            let level = match change {
                ui::StepperChange::Decrease => self.save.settings.particle_level.saturating_sub(1),
                ui::StepperChange::Increase => self
                    .save
                    .settings
                    .particle_level
                    .saturating_add(1)
                    .min(stepper.max),
            };
            self.save.settings.set_particle_level(level);
            self.fx.enabled = self.save.settings.particles_enabled();
            self.sfx("mouseclick");
            self.save.save();
        }

        // Back button.
        let back = l.back;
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
        let sw = screen_width();
        let sh = screen_height();
        let pages: [(&str, &str, &str); 5] = [
            (
                "move.png",
                "WALKING",
                "HOLD ON THE GROUND TO WALK\nTOWARD YOUR FINGER.\nDESKTOP: A / D OR ARROWS.",
            ),
            (
                "jump.png",
                "JUMPING",
                "SWIPE TO JUMP. SWIPE AGAIN\nIN MID-AIR FOR A DOUBLE JUMP.\nLAND TO REFILL BOTH JUMPS.\nDESKTOP: W / UP / SPACE.",
            ),
            (
                "fire.png",
                "SHOOTING",
                "TAP ANYWHERE TO FIRE ROCKETS\nAT THAT POINT. EVERY PRESS\nFIRES; VOLLEYS GROW WITH\nTHE WAVE. DESKTOP: MOUSE TAP.",
            ),
            (
                "dig.png",
                "DIGGING",
                "HOLD ON THE GUN, THEN DRAG\nTO DIG A TRENCH NEARBY.\nDESKTOP: HOLD S + A / D.",
            ),
            (
                "background.png",
                "HINTS",
                "AIRCRAFT TAKE 3 HITS TO DOWN.\nCAPTURE PILOTS FOR +1 LIFE.\nGAS CARRIERS KILL ON TOUCH.\nSHOOT THE SUPPLY PLANE.",
            ),
        ];
        let (img, title, body) = pages[page.min(4)];

        // Prev / next / ok buttons dimensions (reserved at bottom).
        let size = (54.0 * u).min(sh * 0.16);
        let btn_y = sh - size / 2.0 - 12.0 * u;
        let content_h = (btn_y - size / 2.0 - 16.0 * u).max(120.0);

        // Image scaled into the left half cleanly above bottom buttons.
        let tex = self.assets.t(img);
        let max_w = sw * 0.42;
        let max_h = content_h * 0.86;
        let iw = tex.width();
        let ih = tex.height();
        let fit = (max_w / iw).min(max_h / ih);
        let dw = iw * fit;
        let dh = ih * fit;
        let ix = sw * 0.05;
        let iy = (content_h - dh) / 2.0 + 10.0 * u;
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
        let tx = sw * 0.52;
        let right_w = sw * 0.44;
        ui::text_plain_centered(
            &self.assets,
            title,
            tx + right_w / 2.0,
            sh * 0.18,
            (24.0 * u).max(14.0) as u16,
            theme::GOLD,
        );
        let body_sz = (11.0 * u).max(9.0) as u16;
        let mut ty = sh * 0.30;
        for line in body.lines() {
            ui::text_plain(&self.assets, line, tx, ty, body_sz, theme::GOLD_SOFT);
            ty += 22.0 * u;
        }

        // Prev / next / ok buttons.
        let cx = sw / 2.0;
        let prev = ui::Button::new("button_prev_controls.png", cx - size * 1.3, btn_y, size);
        let ok = ui::Button::new("button_ok_controls.png", cx, btn_y, size);
        let next = ui::Button::new("button_next_controls.png", cx + size * 1.3, btn_y, size);
        self.hover(40, prev.hovered());
        self.hover(41, ok.hovered());
        self.hover(42, next.hovered());
        let prev_clicked = if page == 0 {
            prev.draw_disabled(&self.assets)
        } else {
            prev.draw(&self.assets)
        };
        if prev_clicked {
            self.sfx("mouseclick");
            self.screen = Screen::Help(page.saturating_sub(1));
        }
        if ok.draw(&self.assets) {
            self.sfx("mouseclick");
            self.screen = Screen::Welcome;
        }
        let next_clicked = if page >= 4 {
            next.draw_disabled(&self.assets)
        } else {
            next.draw(&self.assets)
        };
        if next_clicked {
            self.sfx("mouseclick");
            self.screen = Screen::Help((page + 1).min(4));
        }
    }

    fn screen_highscores(&mut self) {
        ui::draw_dim();
        let u = ui::ui_scale();
        let sw = screen_width();
        let sh = screen_height();
        ui::text_plain_centered(
            &self.assets,
            "HIGHSCORES",
            sw / 2.0,
            sh * 0.12,
            (24.0 * u).max(14.0) as u16,
            theme::GOLD,
        );
        let rows = &self.save.scores;
        if rows.is_empty() {
            ui::text_plain_centered(
                &self.assets,
                "NO SCORES YET.",
                sw / 2.0,
                sh / 2.0 - 10.0 * u,
                (14.0 * u) as u16,
                theme::STEEL,
            );
            ui::text_plain_centered(
                &self.assets,
                "DEFEND THE VALLEY!",
                sw / 2.0,
                sh / 2.0 + 14.0 * u,
                (14.0 * u) as u16,
                theme::STEEL,
            );
        } else {
            let col_name = sw * 0.28;
            let col_diff = sw * 0.56;
            let col_score = sw * 0.74;
            let step = ((sh * 0.72) / 10.0).min(26.0 * u);
            let font_sz = (12.0 * u).max(9.0) as u16;
            let mut y = sh * 0.22;
            // The save keeps up to 10 rows PER difficulty; the screen shows the
            // overall best 10 and never draws over the Back button.
            for (i, row) in rows.iter().take(10).enumerate() {
                let col = if i == 0 {
                    theme::GOLD
                } else {
                    theme::GOLD_SOFT
                };
                ui::text_plain(
                    &self.assets,
                    &format!("#{}", i + 1),
                    sw * 0.16,
                    y,
                    font_sz,
                    theme::STEEL,
                );
                ui::text_plain(&self.assets, &row.name, col_name, y, font_sz, col);
                ui::text_plain(
                    &self.assets,
                    &row.difficulty,
                    col_diff,
                    y,
                    font_sz,
                    theme::STEEL,
                );
                ui::text_plain(
                    &self.assets,
                    &row.score.to_string(),
                    col_score,
                    y,
                    font_sz,
                    col,
                );
                y += step;
            }
        }
        let btn_s = (56.0 * u).min(sh * 0.16);
        let back = ui::Button::new(
            "button_prev.png",
            sw - btn_s * 0.72,
            sh - btn_s * 0.72,
            btn_s,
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

        // HUD: score + wave top-left. Keep a readable floor even on small
        // phones (the old 11*ui floor dropped to 6-7 px at 640x360).
        ui::draw_text_outlined(
            &self.assets,
            &format!("SCORE {}", self.state.score()),
            14.0 * u,
            24.0 * u,
            (14.0 * u).max(11.0) as u16,
            theme::GOLD,
        );
        ui::draw_text_outlined(
            &self.assets,
            &format!("WAVE {}", self.state.wave.wave.max(1)),
            14.0 * u,
            46.0 * u,
            (11.0 * u).max(10.0) as u16,
            theme::STEEL,
        );

        // Firepower + survivability indicators under the score.
        let ix = 14.0 * u;
        let iy = 58.0 * u;
        if let Some(gun) = self.state.gun() {
            let volley = loyal_defender_core::combat::volley_count(self.state.wave.wave);
            ui::draw_text_outlined(
                &self.assets,
                &format!("ROCKETS x{}", volley),
                ix,
                iy,
                (11.0 * u) as u16,
                theme::GOLD_SOFT,
            );
            // Three hit points, pips like a health bar.
            let pip_y = iy + 8.0 * u;
            for i in 0..loyal_defender_core::combat::PLAYER_HIT_POINTS {
                let col = if i < gun.hit_points {
                    theme::OLIVE_BRIGHT
                } else {
                    theme::STEEL
                };
                draw_rectangle(ix + i as f32 * 14.0 * u, pip_y, 10.0 * u, 6.0 * u, col);
            }
            if gun.aura_ticks > 0 {
                let secs = (gun.aura_ticks as f32 / 25.0).ceil() as i32;
                ui::draw_text_outlined(
                    &self.assets,
                    &format!("AURA {}s", secs),
                    ix + 46.0 * u,
                    iy,
                    (10.0 * u) as u16,
                    Color::new(0.45, 0.85, 1.0, 1.0),
                );
            }
        }

        // Lives icons top-right (soldier_small per spec §4.6). Show up to 8
        // icons plus a "+N" badge so pilot-capture lives never become invisible.
        let lives = self.state.lives.max(0);
        let icon_h = 30.0 * u;
        let icon_w = icon_h * (12.0 / 26.0);
        let shown = lives.min(8);
        for i in 0..shown {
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
        if lives > shown {
            ui::draw_text_outlined(
                &self.assets,
                &format!("+{}", lives - shown),
                sw - 16.0 * u - shown as f32 * (icon_w + 6.0 * u) - 4.0 * u,
                34.0 * u,
                (10.0 * u).max(9.0) as u16,
                theme::GOLD,
            );
        }

        // Pause button (bottom-right corner, excluded from tap-fire).
        let (pcx, pcy, psize) = Self::pause_button_layout();
        let pb = ui::pause_button(&self.assets, pcx, pcy, psize);
        if pb {
            self.sfx("mouseclick");
            self.paused = true;
            self.input.reset();
        }

        // Pause overlay.
        if self.paused {
            ui::draw_dim();
            let pw = (380.0 * u).min(sw * 0.86);
            let ph = (220.0 * u).min(sh * 0.82);
            let su = (ph / 220.0).min(pw / 380.0);
            let rect = Rect::new(sw / 2.0 - pw / 2.0, sh / 2.0 - ph / 2.0, pw, ph);
            ui::draw_panel(rect);
            ui::text_plain_centered(
                &self.assets,
                "PAUSED",
                sw / 2.0,
                rect.y + 44.0 * su,
                (24.0 * su).max(14.0) as u16,
                theme::GOLD,
            );
            let resume = ui::TextButton::new(
                "RESUME",
                sw / 2.0,
                rect.y + 92.0 * su,
                220.0 * su,
                44.0 * su,
                (16.0 * su).max(11.0) as u16,
            );
            self.hover(61, resume.hovered());
            if resume.draw(&self.assets) {
                self.sfx("mouseclick");
                self.paused = false;
                self.input.reset();
            }
            let quit = ui::TextButton::new(
                "QUIT TO MENU",
                sw / 2.0,
                rect.y + 154.0 * su,
                220.0 * su,
                44.0 * su,
                (16.0 * su).max(11.0) as u16,
            );
            self.hover(62, quit.hovered());
            if quit.draw(&self.assets) {
                self.sfx("mouseclick");
                // Quitting is not a reason to throw the run away: record the
                // waves completed before returning to the menu.
                self.record_run_score();
                self.pending = Some(PendingWorld::BackToMenu);
            }
            // Keyboard resume is handled once per frame in `frame()`; checking
            // it here as well paused and instantly unpaused on the same key
            // edge (the double-click bug).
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
            let pw = (560.0 * u).min(sw * 0.92);
            let ph = (370.0 * u).min(sh * 0.92);
            let su = (ph / 370.0).min(pw / 560.0);
            let rect = Rect::new(sw / 2.0 - pw / 2.0, sh / 2.0 - ph / 2.0, pw, ph);
            ui::draw_panel(rect);
            let star = 42.0 * su;
            sprite_screen(
                &self.assets,
                "star_big_on.png",
                sw / 2.0 - star / 2.0,
                rect.y + 14.0 * su,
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
                rect.y + 78.0 * su,
                (22.0 * su).max(12.0) as u16,
                theme::GOLD,
            );
            ui::text_plain_centered(
                &self.assets,
                "CHOOSE YOUR NAME FOR THE HIGHSCORE:",
                sw / 2.0,
                rect.y + 104.0 * su,
                (11.0 * su).max(8.0) as u16,
                theme::STEEL,
            );
            ui::text_plain_centered(
                &self.assets,
                &format!("> {} _", ne.draft),
                sw / 2.0,
                rect.y + 132.0 * su,
                (16.0 * su).max(10.0) as u16,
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
            let mut gy = rect.y + 148.0 * su;
            for row in rows {
                let n = row.len() as f32;
                let bw = 42.0 * su;
                let gap = 6.0 * su;
                let total = n * bw + (n - 1.0) * gap;
                let mut x = sw / 2.0 - total / 2.0;
                for c in row.chars() {
                    let b = ui::TextButton::new(
                        c.to_string(),
                        x + bw / 2.0,
                        gy + 14.0 * su,
                        bw,
                        28.0 * su,
                        (12.0 * su).max(8.0) as u16,
                    );
                    if b.draw(&self.assets) && ne.draft.len() < 12 {
                        ne.draft.push(c);
                        self.sfx("ui_hover");
                    }
                    x += bw + gap;
                }
                gy += 34.0 * su;
            }
            // Space / Del / OK.
            let oy = gy + 8.0 * su;
            let space = ui::TextButton::new(
                "SPACE",
                sw / 2.0 - 150.0 * su,
                oy + 16.0 * su,
                96.0 * su,
                32.0 * su,
                (11.0 * su).max(8.0) as u16,
            );
            let del = ui::TextButton::new(
                "DEL",
                sw / 2.0,
                oy + 16.0 * su,
                96.0 * su,
                32.0 * su,
                (11.0 * su).max(8.0) as u16,
            );
            let ok = ui::TextButton::new(
                "OK",
                sw / 2.0 + 150.0 * su,
                oy + 16.0 * su,
                96.0 * su,
                32.0 * su,
                (11.0 * su).max(8.0) as u16,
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
        let pw = (520.0 * u).min(sw * 0.90);
        let ph = (310.0 * u).min(sh * 0.88);
        let su = (ph / 310.0).min(pw / 520.0);
        let rect = Rect::new(sw / 2.0 - pw / 2.0, sh / 2.0 - ph / 2.0, pw, ph);
        ui::draw_panel(rect);
        let star = 42.0 * su;
        sprite_screen(
            &self.assets,
            "star_big_on.png",
            sw / 2.0 - star / 2.0,
            rect.y + 16.0 * su,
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
            rect.y + 82.0 * su,
            (24.0 * su).max(14.0) as u16,
            theme::ALERT,
        );
        ui::text_plain_centered(
            &self.assets,
            &format!("YOUR SCORE: {score} (WAVES)"),
            sw / 2.0,
            rect.y + 116.0 * su,
            (15.0 * su).max(10.0) as u16,
            theme::GOLD_SOFT,
        );
        ui::text_plain_centered(
            &self.assets,
            &format!(
                "YOU ACHIEVED THE RANK OF {}",
                loyal_defender_core::rank_name(score).to_uppercase()
            ),
            sw / 2.0,
            rect.y + 144.0 * su,
            (13.0 * su).max(9.0) as u16,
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
            rect.y + 168.0 * su,
            (11.0 * su).max(8.0) as u16,
            theme::STEEL,
        );
        if let Some(rank) = self.new_record_rank {
            ui::text_plain_centered(
                &self.assets,
                &format!("NEW RECORD - RANK #{}", rank + 1),
                sw / 2.0,
                rect.y + 194.0 * su,
                (12.0 * su).max(9.0) as u16,
                theme::GOLD,
            );
        }

        let retry = ui::TextButton::new(
            "PLAY AGAIN",
            sw / 2.0 - 118.0 * su,
            rect.y + 252.0 * su,
            204.0 * su,
            44.0 * su,
            (15.0 * su).max(10.0) as u16,
        );
        let menu = ui::TextButton::new(
            "MENU",
            sw / 2.0 + 118.0 * su,
            rect.y + 252.0 * su,
            204.0 * su,
            44.0 * su,
            (15.0 * su).max(10.0) as u16,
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
        // Heavy ground impact: the crater boom under the crash sample.
        ExplosionKind::CrashImpact => "bombexplosion",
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
    let assets = Assets::load().await;
    let mut app = App::new(assets);
    let vol = app.vol(VolumeChannel::Music);
    // Menu theme on entering the menu — this decodes the loop lazily here
    // (first use of the Menu slot); the game loop decodes on match start.
    app.audio
        .set_music(&mut app.assets, MusicSlot::Menu, vol)
        .await;
    loop {
        app.frame(get_frame_time()).await;
        next_frame().await;
    }
}
