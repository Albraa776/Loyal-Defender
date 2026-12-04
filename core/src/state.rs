//! `GameState` — the deterministic 25 Hz simulation core.
//!
//! Contract for the app agent:
//! - Construct with width/height/difficulty (surface size; scale is derived as
//!   `max(1, height/480)` exactly like `bzg.d()`).
//! - Drive it with `tick(&mut self, inputs, &mut events)` once per 40 ms frame.
//! - Every sound/particle/screen-shake trigger the original had arrives as an
//!   [`Event`]; map them to SFX/FX in the app layer.
//! - Read `game.gun()`, `game.planes()`, `game.terrain()` etc. for rendering.

use std::collections::HashSet;

use crate::combat::{self, UpgradeLoss};
use crate::difficulty::{has_water, Difficulty, HARD_RATIO, TICK_MS};
use crate::entities::{
    sizes, Body, Bomb, BombKind, Contour, Crate, CrateKind, Effect, FloatText, Gun, Parachute,
    Plane, Projectile, ProjectileKind, ProjectileShooter, Unit, UnitKind,
};
use crate::physics;
use crate::rng::{scale_for_height, GameRng};
use crate::terrain::{DigOp, Terrain};
use crate::waves::{PlaneKind, WavePlanner};

/// Simulation states (`GameStateController.State`). `WaveReady` is transient:
/// the original enters and leaves it within the same frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Welcome,
    Playing,
    WaveReady,
    GameOver,
}

/// Everything the original triggered via `bxg` (SoundPool), `bxc` (particles)
/// or screen effects, emitted per tick for the app layer.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// `nextwave.ogg` + "Wave N" text (48 pt at screen center - 60).
    WaveStart {
        wave: i32,
    },
    /// Wave fully resolved; 40 frames later the next wave starts.
    WaveComplete {
        wave: i32,
    },
    /// "High Altitude Bomber Detected" (24 pt, 100 frames).
    BonusWarning,
    /// Bonus bombs released (nuke/gas split 40/60).
    BonusBombs {
        count: i32,
    },
    /// Player rocket launch (`rocketlaunch.ogg`).
    RocketFired {
        x: f32,
        y: f32,
    },
    /// Chopper/paragunner fire (`gunfire.ogg` for bullets, `rocketlaunch.ogg`
    /// for rockets).
    ChopperFired {
        x: f32,
        y: f32,
        rocket: bool,
    },
    /// Explosion with radius; kind maps to the matching ogg + particle style.
    Explosion {
        x: f32,
        y: f32,
        radius: f32,
        kind: ExplosionKind,
    },
    /// A player hit landed on an aircraft but did not down it (v1.1).
    PlaneHit {
        x: f32,
        y: f32,
        hp_left: i32,
        kind: PlaneKind,
    },
    /// Plane fully destroyed: midair fireball (`crash.ogg`) or terrain wreck
    /// (`crashland.ogg`).
    PlaneDestroyed {
        x: f32,
        y: f32,
        midair_fireball: bool,
        kind: PlaneKind,
    },
    /// Plane caught fire / began crashing (spin + smoke).
    PlaneCrashStarted {
        x: f32,
        y: f32,
        kind: PlaneKind,
    },
    /// Wounded pilot ejected (`parachute.ogg` + one-time text).
    PilotEjected {
        x: f32,
        y: f32,
    },
    /// Pilot captured (`pilotcapture.ogg`, "Prisoner Exchange - Extra Life!").
    PilotCaptured {
        x: f32,
        y: f32,
    },
    /// Any parachuting unit died (`ooh.ogg`).
    UnitDied {
        x: f32,
        y: f32,
        kind: UnitKind,
    },
    /// Gun destroyed (`ooh.ogg`).
    GunDestroyed {
        x: f32,
        y: f32,
    },
    /// Gun respawned (initial spawn, death respawn, prisoner exchange).
    GunRespawned {
        x: f32,
        y: f32,
    },
    /// Gun fell below the screen (`splash.ogg` + 60-frame sink).
    GunDrowned {
        x: f32,
        y: f32,
    },
    /// Supply crate released (plane destroyed / disarmed warhead).
    CrateDropped {
        x: f32,
        y: f32,
    },
    /// Crate consumed (`supplycratepickup.ogg`).
    CratePickup {
        x: f32,
        y: f32,
        kind: CrateKind,
    },
    /// Crate present but not consumable (stays on the ground).
    CrateRejected {
        x: f32,
        y: f32,
        kind: CrateKind,
    },
    /// Crate came to rest on the terrain; the app announces its gift name.
    CrateLanded {
        x: f32,
        y: f32,
        kind: CrateKind,
    },
    /// The gun survived an enemy hit but lost one of its three hit points.
    PlayerHit {
        x: f32,
        y: f32,
        remaining: i32,
    },
    /// Helper-bot gift spawned (it descends by parachute).
    HelperSpawned {
        x: f32,
        y: f32,
    },
    /// Auto-flak tracer fired by the gun at a paratrooper.
    AutoFlakFired {
        x: f32,
        y: f32,
    },
    /// Helper bot fired a rocket at an aircraft.
    HelperFired {
        x: f32,
        y: f32,
    },
    /// Helper bot service time ended.
    HelperExpired {
        x: f32,
        y: f32,
    },
    /// Upgrade lost on respawn (`lost_*` texts).
    UpgradeLost {
        loss: UpgradeLoss,
    },
    /// Nuke shot mid-air → always disarms ("Disarmed! Get the warhead!").
    NukeDisarmed {
        x: f32,
        y: f32,
    },
    /// Disarmed nuke touched → crate spawns 250 px above.
    NukeWarheadTraded {
        x: f32,
        y: f32,
    },
    /// Uranium detonation phase 1 (`nuke_part1.ogg`) / phase 2 (`nuke_part2.ogg`).
    FalloutPhase1 {
        x: i32,
        y: i32,
    },
    FalloutPhase2 {
        x: i32,
        y: i32,
    },
    /// Dud bomb fuse tick (`dudbombticking.ogg`, each second).
    DudBombTick {
        x: f32,
        y: f32,
        seconds_left: i32,
    },
    /// Flak plane deflected a bullet (`bombexplosion.ogg` on the hull).
    FlakDeflect {
        x: f32,
        y: f32,
    },
    /// Dig gesture finished (`digging.ogg`).
    DigSound,
    /// Floating text ("Wave N", bonus warning, in-game hints).
    FloatingText {
        text: String,
        x: f32,
        y: f32,
        size: i32,
        one_time: bool,
    },
    /// Game over (`gameover.ogg`); score = completed waves.
    GameOver {
        score: i32,
        wave: i32,
    },
    /// Gun jumped (`jump.ogg` was loaded but never played in the original —
    /// kept silent; emitted so the rebuild may add its own SFX).
    Jumped {
        x: f32,
        y: f32,
    },
}

/// Explosion kinds for [`Event::Explosion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplosionKind {
    Rocket,
    Bomb,
    Napalm,
    Cluster,
    Gas,
    NukeAir,
    Fragment,
    Grenade,
    BulletGround,
    /// Crashing aircraft slamming into the ground: dust, dirt and a heavy
    /// impact crater, distinct from the midair fireball.
    CrashImpact,
}

/// Player input, distilled from `bzi` gesture handling (§7 of the spec).
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// Tap anywhere → aim + fire rocket at the point.
    TapFire { x: f32, y: f32 },
    /// Hold → walk toward the finger (`bwm.a(int)`).
    Walk { dir: i8 },
    /// Release → stop walking (`bwm.k()`).
    WalkStop,
    /// Swipe → jump with the impulse vector (`bwm.a(float, float)`).
    Jump { dx: f32, dy: f32 },
    /// Press on the gun held > 300 ms → dig mode (`bwm.i()`).
    DigStart { x: f32, y: f32 },
    /// Drag in dig mode → carve the tunnel path (`GameStateController.a(x1..)`).
    DigMove { x: f32, y: f32 },
    /// Release → dig mode off (`bwm.o()`).
    DigEnd,
}

/// The complete simulation.
pub struct GameState {
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    pub difficulty: Difficulty,
    pub state: State,
    pub terrain: Terrain,
    pub wave: WavePlanner,
    /// 25 Hz tick counter.
    pub ticks: u64,
    /// Remaining gun lives (`Game.o`).
    pub lives: i32,
    pub gun: Option<Gun>,
    pub planes: Vec<Plane>,
    pub bombs: Vec<Bomb>,
    pub units: Vec<Unit>,
    pub effects: Vec<Effect>,
    pub crates: Vec<Crate>,
    pub helpers: Vec<crate::entities::HelperBot>,
    pub projectiles: Vec<Projectile>,
    pub texts: Vec<FloatText>,
    pub fallout: Vec<crate::entities::Fallout>,
    /// Wave-complete / game-over shared frame counter (`GameStateController.h`).
    delay_counter: i32,
    /// One-time floating texts (`bwa` static HashSet; reset per game here).
    one_time_texts: HashSet<&'static str>,
    /// RNG stream of the wave system (`buz.a`).
    wave_rng: GameRng,
    /// RNG stream of everything else (`bvh.a`).
    world_rng: GameRng,
    /// Last dig cursor position for path carving.
    last_dig_pos: Option<(f32, f32)>,
}

// Texts (res/values/strings.xml) used by the simulation.
pub const TXT_PILOT: &str = "Wounded Pilot - Take him Captive!";
pub const TXT_PARATROOPER: &str = "Paratrooper - beware!";
pub const TXT_CAPTURE: &str = "Prisoner Exchange - Extra Life!";
pub const TXT_DISARMED: &str = "Disarmed! Get the warhead!";
pub const TXT_WARHEAD_TRADED: &str = "Warhead traded on black market!";
pub const TXT_URANIUM: &str = "Depleted Uranium Polution. Clean before it spreads.";
pub const TXT_BREATH: &str = "Taking a deep breath";

impl GameState {
    /// Create the world in `Welcome` state (menu backdrop, no gun yet).
    pub fn new(width: i32, height: i32, difficulty: Difficulty, seed: i64) -> Self {
        let (ws, w) = GameRng::split(seed);
        let mut wave_rng = GameRng::new(ws);
        let world_rng = GameRng::new(w);
        let scale = scale_for_height(height as f32);
        let terrain = Terrain::generate(&mut wave_rng, width, height);
        Self {
            width,
            height,
            scale,
            difficulty,
            state: State::Welcome,
            terrain,
            wave: WavePlanner::new(),
            ticks: 0,
            lives: combat::START_LIVES,
            gun: None,
            planes: Vec::new(),
            bombs: Vec::new(),
            units: Vec::new(),
            effects: Vec::new(),
            crates: Vec::new(),
            helpers: Vec::new(),
            projectiles: Vec::new(),
            texts: Vec::new(),
            fallout: Vec::new(),
            delay_counter: 0,
            one_time_texts: HashSet::new(),
            wave_rng,
            world_rng,
            last_dig_pos: None,
        }
    }

    // ------------------------------------------------------------------
    // Read accessors for rendering

    pub fn gun(&self) -> Option<&Gun> {
        self.gun.as_ref()
    }

    pub fn planes(&self) -> &[Plane] {
        &self.planes
    }

    pub fn bombs(&self) -> &[Bomb] {
        &self.bombs
    }

    pub fn units(&self) -> &[Unit] {
        &self.units
    }

    pub fn effects(&self) -> &[Effect] {
        &self.effects
    }

    pub fn crates(&self) -> &[Crate] {
        &self.crates
    }

    pub fn helpers(&self) -> &[crate::entities::HelperBot] {
        &self.helpers
    }

    pub fn projectiles(&self) -> &[Projectile] {
        &self.projectiles
    }

    pub fn texts(&self) -> &[FloatText] {
        &self.texts
    }

    pub fn fallout(&self) -> &[crate::entities::Fallout] {
        &self.fallout
    }

    pub fn score(&self) -> i32 {
        self.wave.wave - 1
    }

    /// Milliseconds per tick (40 ms → 25 FPS).
    pub const TICK_MS: u32 = TICK_MS;

    /// `GameStateController.c()` — Generate New Terrain: fresh world, same
    /// difficulty, still in Welcome.
    pub fn generate_new_terrain(&mut self, seed: i64) {
        let (ws, w) = GameRng::split(seed);
        self.wave_rng = GameRng::new(ws);
        let mut new_wave_rng = GameRng::new(ws);
        self.world_rng = GameRng::new(w);
        self.terrain = Terrain::generate(&mut new_wave_rng, self.width, self.height);
        self.terrain.set_bottomless(!has_water(self.difficulty));
    }

    /// `GameStateController.m()/n()/o()` + `v()` — start playing on a fresh
    /// world with the chosen difficulty (bottomless for Classic). The gun
    /// spawn and wave-1 events land in `events`.
    pub fn start_game(&mut self, difficulty: Difficulty, seed: i64, events: &mut Vec<Event>) {
        self.generate_new_terrain(seed);
        self.difficulty = difficulty;
        self.state = State::Playing;
        self.lives = combat::START_LIVES;
        self.wave = WavePlanner::new();
        self.planes.clear();
        self.bombs.clear();
        self.units.clear();
        self.effects.clear();
        self.crates.clear();
        self.helpers.clear();
        self.projectiles.clear();
        self.texts.clear();
        self.fallout.clear();
        self.delay_counter = 0;
        self.one_time_texts.clear();
        self.spawn_gun(events);
        // `buz.b()` → wave 1 + plane spawns.
        self.advance_wave(events);
    }

    // ------------------------------------------------------------------
    // Spawning helpers

    fn scaled(size: (i32, i32)) -> (i32, i32) {
        // Sizes scale by d(); at 480p they are the source pixels.
        // The caller applies `scale` explicitly where the original does.
        size
    }

    fn spawn_gun(&mut self, events: &mut Vec<Event>) {
        if self.lives <= 0 {
            return;
        }
        let (w, h) = Self::scaled(sizes::GUN);
        let (w, h) = (
            (w as f32 * self.scale).round() as i32,
            (h as f32 * self.scale).round() as i32,
        );
        let mut body = Body::new(
            self.width as f32 / 2.0 - w as f32 / 2.0,
            0.0,
            w,
            h,
            Contour::BottomLeft,
        );
        body.facing = false;
        let gun = Gun {
            body,
            hp: combat::HP,
            blink: 100,
            jumps_left: 2,
            max_jumps: 2,
            jump_vx: 0.0,
            jump_vy: 0.0,
            airborne: false,
            walk_vel: 0.0,
            walk_speed: 0.0,
            walk_steps: 0,
            walking_timed: false,
            hit_points: combat::PLAYER_HIT_POINTS,
            hurt_cooldown: 0,
            aura_ticks: 0,
            volley_pending: 0,
            volley_timer: 0,
            auto_fire_timer: 0,
            ammo: 1,
            rockets_in_air: 0,
            piercing: false,
            rocket_cooldown: 0,
            aim: (self.width as f32 / 2.0, self.height as f32),
            dig_cursor: None,
            dying: false,
            drowning: false,
            anim_ticks: 0,
        };
        self.gun = Some(gun);
        // `Game.a(bwm, i)` → `bwm.h()` → `bwm.P()` (d/bwm.java:135-165): every
        // gun spawn rolls the upgrade-loss loop, consuming its RNG even when a
        // fresh gun has nothing to lose (100 iterations × the two rolls).
        let _loss = combat::upgrade_loss(&mut self.world_rng, false, false, 1);
        events.push(Event::GunRespawned {
            x: self.width as f32 / 2.0,
            y: 0.0,
        });
    }

    /// Respawn without consuming a life (prisoner exchange while dead).
    fn respawn_gun_free(&mut self, events: &mut Vec<Event>) {
        if self.gun.is_none() {
            // bzr.c(-2): a fresh gun consumes a life (net zero after the +1).
            self.spawn_gun(events);
        } else {
            self.reset_gun(events);
        }
    }

    pub fn spawn_plane(&mut self, spawn: &crate::waves::PlaneSpawn, _events: &mut Vec<Event>) {
        let size = match spawn.kind {
            PlaneKind::Bomber | PlaneKind::NapalmBomber | PlaneKind::ClusterBomber => sizes::PLANE,
            PlaneKind::Paradropper => sizes::PARADROPPER,
            PlaneKind::RocketChopper => sizes::CHOPPER_ROCKET,
            PlaneKind::BulletChopper => sizes::CHOPPER_BULLET,
            PlaneKind::Supply => sizes::SUPPLY_PLANE,
        };
        let (w, h) = (
            (size.0 as f32 * self.scale).round() as i32,
            (size.1 as f32 * self.scale).round() as i32,
        );
        let mut body = Body::new(spawn.x as f32, spawn.y as f32, w, h, Contour::PlaneInner);
        body.inset_x = (w as f32 * 0.05).round() as i32;
        body.inset_y = (h as f32 * 0.2).round() as i32;
        if spawn.kind == PlaneKind::RocketChopper || spawn.kind == PlaneKind::BulletChopper {
            body.inset_x = (w as f32 * 0.1).round() as i32;
            body.inset_y = (h as f32 * 0.3).round() as i32;
        }
        body.no_terrain = true;
        let dir = if (spawn.x as f32) < self.width as f32 / 2.0 {
            1.0
        } else {
            -1.0
        };
        body.facing = dir < 0.0;
        let (lo, hi) = crate::waves::speed_roll_range(spawn.kind);
        let roll = self.world_rng.next_int_bounded(hi - lo) + lo;
        let mut speed = self.difficulty.speed_ratio() * roll as f32;
        if spawn.stars.fast {
            speed *= 1.6;
        }
        if spawn.kind == PlaneKind::Supply {
            speed = self.difficulty.speed_ratio() * 14.0;
        }
        let interval = crate::waves::drop_interval(
            crate::waves::base_drop_interval(spawn.kind),
            spawn.stars.firerate,
        );
        let plane = Plane {
            body,
            kind: spawn.kind,
            stars: spawn.stars,
            dir,
            speed,
            fire_timer: self.world_rng.next_int_bounded(interval.max(1)) * 2,
            interval,
            crashing: false,
            on_fire: false,
            crash_spin: 0.0,
            crash_fall: 0.0,
            crash_grow: 1.0,
            crash_drift: 0.0,
            flak_cooldown: 0,
            hovering: false,
            hover_ticks: 0,
            bob_vel: 0.0,
            bob_timer: 0,
            aim_jitter: if spawn.kind == PlaneKind::RocketChopper {
                25
            } else {
                80
            },
            has_crate: spawn.supply,
            hit_points: combat::PLANE_HIT_POINTS,
            max_hit_points: combat::PLANE_HIT_POINTS,
            hit_flash: 0,
        };
        self.planes.push(plane);
    }

    /// Spawn a bomb (test/app hook).
    pub fn spawn_bomb(&mut self, kind: BombKind, x: f32, y: f32, scale: f32) {
        let (bw, bh) = if matches!(kind, BombKind::Gas | BombKind::Nuke) {
            sizes::BIG_BOMB
        } else {
            sizes::BOMB
        };
        let (w, h) = (
            (bw as f32 * self.scale * scale).round() as i32,
            (bh as f32 * self.scale * scale).round() as i32,
        );
        // 1/80 dud roll (`bvh.a(80) == 0`); gas and nuke never dud at spawn.
        let dud = !matches!(kind, BombKind::Gas | BombKind::Nuke)
            && self.world_rng.next_int_bounded(80) == 0;
        let speed = match kind {
            BombKind::Gas | BombKind::Nuke => self.difficulty.speed_ratio() * 18.0,
            _ => self.difficulty.speed_ratio() * 30.0,
        };
        let bomb = Bomb {
            body: Body::new(x, y, w, h, Contour::VerticalEdge),
            kind,
            dud,
            fuse_started: false,
            fuse_ticks: combat::DUD_FUSE_TICKS,
            spin: -1.5,
            speed,
            disarmed: false,
            removed: false,
        };
        self.bombs.push(bomb);
    }

    /// Spawn a parachuting unit (test/app hook).
    pub fn spawn_parachute_unit(
        &mut self,
        kind: UnitKind,
        x: f32,
        y: f32,
        events: &mut Vec<Event>,
    ) {
        let (w, h) = (
            (sizes::GUN.0 as f32 * self.scale).round() as i32,
            (sizes::GUN.1 as f32 * self.scale).round() as i32,
        );
        let mut unit = Unit {
            body: Body::new(x, y, w, h, Contour::BottomLeft),
            kind,
            hp: combat::HP,
            poisoned: false,
            parachute: None,
            drift: 0.0,
            freefall: 0.0,
            dead_anim: 0,
            dying: false,
            drowning: false,
            chase_speed: 0.0,
            anim_ticks: 0,
        };
        if kind == UnitKind::GasCarrier {
            unit.chase_speed = self.world_rng.next_float() / 6.0 + 0.15;
        }
        // Attach a parachute (`bwj`), hanging below its center.
        let (pw, ph) = (
            (sizes::PARACHUTE.0 as f32 * self.scale).round() as i32,
            (sizes::PARACHUTE.1 as f32 * self.scale).round() as i32,
        );
        let parachute = Parachute {
            body: Body::new(
                x - pw as f32 / 2.0 + w as f32 / 2.0,
                y - ph as f32,
                pw,
                ph,
                Contour::BottomLeft,
            ),
            drift: 0.0,
        };
        unit.parachute = Some(parachute);
        self.units.push(unit);
        self.world_rng_x(1); // parachute.ogg is sound-only
        events.push(Event::PilotEjected { x, y });
        if kind == UnitKind::Pilot {
            self.one_time_text(TXT_PILOT, x, y, 12, events);
        } else if kind == UnitKind::GasCarrier {
            self.one_time_text(TXT_PARATROOPER, x, y, 12, events);
        }
    }

    /// Placeholder for sounds with no RNG side effects (kept for parity of
    /// event ordering); does nothing today.
    fn world_rng_x(&mut self, _n: u32) {}

    pub fn one_time_text(
        &mut self,
        text: &'static str,
        x: f32,
        y: f32,
        size: i32,
        events: &mut Vec<Event>,
    ) {
        if self.one_time_texts.insert(text) {
            self.texts.push(FloatText {
                text: text.to_string(),
                x,
                y,
                size,
                ticks: 100,
            });
            events.push(Event::FloatingText {
                text: text.to_string(),
                x,
                y,
                size,
                one_time: true,
            });
        }
    }

    fn show_text(&mut self, text: &str, x: f32, y: f32, size: i32, events: &mut Vec<Event>) {
        self.texts.push(FloatText {
            text: text.to_string(),
            x,
            y,
            size,
            ticks: 100,
        });
        events.push(Event::FloatingText {
            text: text.to_string(),
            x,
            y,
            size,
            one_time: false,
        });
    }

    // ------------------------------------------------------------------
    // Wave flow

    fn advance_wave(&mut self, events: &mut Vec<Event>) {
        let terrain_top = self.terrain.highest_row();
        let plan = self.wave.next(
            &mut self.wave_rng,
            &mut self.world_rng,
            self.width,
            self.height,
            terrain_top,
            self.scale,
            self.difficulty == Difficulty::Easy,
        );
        if plan.bonus_text {
            events.push(Event::BonusWarning);
            self.show_text(
                "High Altitude Bomber Detected",
                self.width as f32 / 2.0,
                self.height as f32 / 2.0 - 60.0,
                24,
                events,
            );
            return;
        }
        if !plan.bonus_bombs.is_empty() {
            events.push(Event::BonusBombs {
                count: plan.bonus_bombs.len() as i32,
            });
            for (x, y, is_nuke) in plan.bonus_bombs {
                let kind = if is_nuke {
                    BombKind::Nuke
                } else {
                    BombKind::Gas
                };
                self.spawn_bomb(kind, x as f32, y as f32, 0.8);
            }
            return;
        }
        if plan.waiting {
            // The "High Altitude Bomber Detected" banner is still up; the
            // planner deliberately returned an empty plan. Do not announce the
            // same wave again.
            return;
        }
        events.push(Event::WaveStart { wave: plan.wave });
        self.show_text(
            &format!("Wave {}", plan.wave),
            self.width as f32 / 2.0,
            self.height as f32 / 2.0 - 60.0,
            48,
            events,
        );
        for spawn in &plan.planes {
            self.spawn_plane(spawn, events);
        }
        if self.wave.wants_supply_plane() {
            let supply = self.wave.spawn_supply_plane(
                &mut self.world_rng,
                plan.wave,
                self.width,
                self.height,
                terrain_top,
                self.scale,
            );
            self.spawn_plane(&supply, events);
        }
    }

    /// `Game.m()` — wave completion blocked by armed nukes, gas bombs or fallout.
    fn has_blocking_bombs(&self) -> bool {
        self.bombs
            .iter()
            .any(|b| matches!(b.kind, BombKind::Gas) || (b.kind == BombKind::Nuke && !b.disarmed))
            || !self.fallout.is_empty()
    }

    /// Restore the gun's hit points (level cleared / respawn).
    fn heal_gun(&mut self) {
        if let Some(gun) = self.gun.as_mut() {
            if !gun.dying && !gun.drowning {
                gun.hp = combat::HP;
                gun.hit_points = combat::PLAYER_HIT_POINTS;
                gun.hurt_cooldown = 0;
            }
        }
    }

    fn game_over(&mut self, events: &mut Vec<Event>) {
        self.state = State::GameOver;
        let score = self.score();
        events.push(Event::GameOver {
            score,
            wave: self.wave.wave,
        });
    }

    // ------------------------------------------------------------------
    // The tick

    /// One deterministic 25 Hz step. `inputs` are processed first (dispatch of
    /// queued touches, `GameUiController.o()`), then the world updates.
    pub fn tick(&mut self, inputs: &[Input], events: &mut Vec<Event>) {
        self.ticks += 1;
        match self.state {
            State::Welcome | State::GameOver => {
                // 10 FPS menus: the world is static; texts still age so the
                // menu backdrop matches the original's dim overlay behavior.
                self.update_texts(events);
                return;
            }
            State::WaveReady | State::Playing => {}
        }
        for input in inputs {
            self.handle_input(input, events);
        }
        self.update_gun(events);
        self.update_units(events);
        self.update_planes(events);
        self.update_bombs(events);
        self.update_effects(events);
        self.update_projectiles(events);
        self.update_crates(events);
        self.update_helpers(events);
        self.update_fallout(events);
        self.update_parachutes(events);
        self.update_texts(events);
        self.sweep_dead();
        self.terrain.recompute_highest();
        // Bonus announcement lifetime (`bwa` 100 frames).
        if self.wave.bonus_text_alive_ticks > 0 {
            self.wave.bonus_text_alive_ticks -= 1;
        }
        // Wave completion + game over (`GameStateController.w()`), sharing one
        // 40-frame counter exactly like the original.
        if self.state != State::Playing {
            return;
        }
        // While the bonus announcement is on screen the planner intentionally
        // returns an empty plan; do not emit WaveComplete for the same wave
        // every 40 ticks while it waits.
        if !self.wave.bonus_active && self.wave.planes_resolved() && !self.has_blocking_bombs() {
            let prev = self.delay_counter;
            self.delay_counter += 1;
            if prev >= combat::STATE_DELAY_FRAMES {
                self.delay_counter = 0;
                events.push(Event::WaveComplete {
                    wave: self.wave.wave,
                });
                // Clearing a level restores the gun's three hit points.
                self.heal_gun();
                self.advance_wave(events);
            }
        }
        if self.gun.is_none() {
            let prev = self.delay_counter;
            self.delay_counter += 1;
            if prev >= combat::STATE_DELAY_FRAMES {
                self.delay_counter = 0;
                self.game_over(events);
            }
        }
    }

    // ------------------------------------------------------------------
    // Input

    /// Process one input command without ticking (test/app hook; `tick` also feeds this).
    pub fn handle_input(&mut self, input: &Input, events: &mut Vec<Event>) {
        {
            let Some(gun) = self.gun.as_mut() else {
                return;
            };
            if gun.dying || gun.drowning {
                return;
            }
            match input {
                Input::TapFire { x, y } => {
                    gun.aim = (*x, *y);
                    if !gun.airborne {
                        gun.body.facing = *x < gun.body.x + gun.body.w as f32 / 2.0;
                    }
                }
                Input::Walk { dir } => {
                    gun.walk_vel = if *dir < 0 {
                        -combat::WALK_SPEED
                    } else {
                        combat::WALK_SPEED
                    };
                    gun.body.facing = gun.walk_vel < 0.0;
                    gun.walking_timed = false;
                }
                Input::WalkStop => {
                    gun.walk_vel = 0.0;
                    gun.walking_timed = false;
                }
                Input::Jump { dx, dy } => {
                    let (gx, gy) = gun.body.center();
                    if gun.jumps_left > 0 {
                        // `bwm.l()`: cancel walk; airborne jumps clamp fall speed.
                        gun.walk_vel = 0.0;
                        if gun.airborne {
                            gun.jump_vy = gun.jump_vy.max(-2.25);
                        }
                        gun.body.facing = *dx < 0.0;
                        gun.airborne = true;
                        gun.jumps_left -= 1;
                        let last = gun.jumps_left == 0;
                        let (vx, vy) = physics::jump_impulse(*dx, *dy, last);
                        gun.jump_vx = vx * combat::JUMP_IMPULSE_MULT;
                        gun.jump_vy = vy * combat::JUMP_IMPULSE_MULT;
                        events.push(Event::Jumped { x: gx, y: gy });
                    }
                }
                Input::DigStart { x, y } => {
                    gun.dig_cursor = Some((*x, *y));
                }
                Input::DigMove { x, y } => {
                    if gun.dig_cursor.is_none() {
                        return;
                    }
                    let (gx, gy) = gun.body.center();
                    // Moving > 110 px from the gun cancels dig mode.
                    let dx = *x - gx;
                    let dy = *y - gy;
                    if dx * dx + dy * dy > 110.0 * 110.0 * self.scale * self.scale {
                        gun.dig_cursor = None;
                        return;
                    }
                    gun.aim = (*x, *y);
                }
                Input::DigEnd => {
                    if gun.dig_cursor.take().is_some() {
                        events.push(Event::DigSound);
                    }
                }
            }
        }
        // Post-command side effects that need `&mut self`.
        match input {
            Input::TapFire { .. } => self.fire_rocket(events),
            Input::DigStart { x, y } => {
                self.last_dig_pos = Some((*x, *y));
            }
            Input::DigMove { x, y } => {
                if self.gun.as_ref().is_some_and(|g| g.dig_cursor.is_some()) {
                    if let Some((lx, ly)) = self.last_dig_pos {
                        self.carve_dig_path(lx, ly, *x, *y);
                    }
                    self.last_dig_pos = Some((*x, *y));
                }
            }
            Input::DigEnd => {
                self.last_dig_pos = None;
            }
            _ => {}
        }
    }

    /// `GameStateController.a(x1, y1, x2, y2)` — carve along the segment in
    /// `4*d()` steps, each a `4*d()`-radius carve without loose removal.
    fn carve_dig_path(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        let step = combat::DIG_PATH_STEP * self.scale;
        let dx = x2 - x1;
        let dy = y2 - y1;
        let len = (dx * dx + dy * dy).sqrt();
        if len == 0.0 {
            return;
        }
        let mut t = 0.0;
        while t < len {
            let px = x1 + dx * (t / len);
            let py = y1 + dy * (t / len);
            self.terrain.dig_path_step(px as i32, py as i32);
            t += step;
        }
        self.terrain.dig_path_step(x2 as i32, y2 as i32);
    }

    /// Fire on every press: the first rocket leaves immediately and the rest
    /// of the wave-scaled volley follows a couple of ticks apart. No cooldown
    /// and no "wait until the previous rocket explodes" lock.
    fn fire_rocket(&mut self, events: &mut Vec<Event>) {
        let Some(gun) = self.gun.as_ref() else {
            return;
        };
        if gun.dying || gun.drowning {
            return;
        }
        let lx = gun.body.x + gun.body.w as f32 / 2.0;
        let ly = gun.body.y + gun.body.h as f32 / 15.0 + 4.0;
        let (tx, ty) = gun.aim;
        self.spawn_player_rocket(lx, ly, tx, ty, true, events);
        let volley = combat::volley_count(self.wave.wave);
        if let Some(gun) = self.gun.as_mut() {
            gun.volley_pending =
                (gun.volley_pending + (volley - 1).max(0)).min(combat::VOLLEY_MAX_PENDING);
            if gun.volley_pending > 0 && gun.volley_timer == 0 {
                gun.volley_timer = combat::VOLLEY_GAP_TICKS;
            }
        }
    }

    /// Spawn one player rocket from `(lx, ly)` toward `(tx, ty)`.
    fn spawn_player_rocket(
        &mut self,
        lx: f32,
        ly: f32,
        tx: f32,
        ty: f32,
        count_gun: bool,
        events: &mut Vec<Event>,
    ) {
        let piercing = self.gun.as_ref().map(|g| g.piercing).unwrap_or(false);
        let (w, h) = (
            (sizes::ROCKET.0 as f32 * self.scale).round() as i32,
            (sizes::ROCKET.1 as f32 * self.scale).round() as i32,
        );
        let dx = tx - lx;
        let dy = ty - ly;
        let len = (dx * dx + dy * dy).sqrt().max(0.001);
        // Per-frame displacement = dir · f5² · 10 · d() with f5 = 6·f().
        let f5 = HARD_RATIO * 6.0;
        let speed = f5 * f5 * 10.0 * self.scale;
        let projectile = Projectile {
            body: Body::new(
                lx - w as f32 / 2.0,
                ly - h as f32 / 2.0,
                w,
                h,
                Contour::Nose,
            ),
            kind: ProjectileKind::PlayerRocket { piercing },
            vx: dx / len * speed,
            vy: dy / len * speed,
            radius: (combat::PLAYER_ROCKET_RADIUS * self.scale) as i32,
            shooter: None,
        };
        self.projectiles.push(projectile);
        if count_gun {
            if let Some(gun) = self.gun.as_mut() {
                gun.rockets_in_air += 1;
            }
            events.push(Event::RocketFired { x: lx, y: ly });
        }
    }

    /// Auto-flak tracer aimed at an enemy ground unit.
    fn spawn_player_bullet(&mut self, lx: f32, ly: f32, tx: f32, ty: f32, events: &mut Vec<Event>) {
        let (w, h) = (
            (10.0 * self.scale).round().max(4.0) as i32,
            (3.0 * self.scale).round().max(2.0) as i32,
        );
        let dx = tx - lx;
        let dy = ty - ly;
        let len = (dx * dx + dy * dy).sqrt().max(0.001);
        let speed = combat::AUTO_BULLET_SPEED * self.scale;
        self.projectiles.push(Projectile {
            body: Body::new(
                lx - w as f32 / 2.0,
                ly - h as f32 / 2.0,
                w,
                h,
                Contour::Nose,
            ),
            kind: ProjectileKind::PlayerBullet,
            vx: dx / len * speed,
            vy: dy / len * speed,
            radius: (combat::AUTO_BULLET_RADIUS * self.scale) as i32,
            shooter: None,
        });
        events.push(Event::AutoFlakFired { x: lx, y: ly });
    }

    // ------------------------------------------------------------------
    // Gun

    fn update_gun(&mut self, events: &mut Vec<Event>) {
        self.update_gun_extras(events);
        let Some(gun) = self.gun.as_mut() else {
            return;
        };
        if gun.rocket_cooldown > 0 {
            gun.rocket_cooldown -= 1;
        }
        if gun.hurt_cooldown > 0 {
            gun.hurt_cooldown -= 1;
        }
        // Smooth walk speed toward the requested direction (accelerate and
        // brake instead of snapping). `walk_vel` is the target ±WALK_SPEED.
        let target = gun.walk_vel;
        let step = combat::WALK_ACCEL;
        gun.walk_speed += (target - gun.walk_speed).clamp(-step, step);
        if gun.dying {
            gun.anim_ticks += 1;
            if gun.anim_ticks >= combat::DEATH_ANIM_FRAMES {
                // `bwm.j()` — `lives` counts guns remaining including the one
                // that just died.
                self.lives -= 1;
                if self.lives > 0 {
                    let mut evs = Vec::new();
                    self.respawn_gun_free(&mut evs);
                    events.extend(evs);
                } else {
                    events.push(Event::GunDestroyed {
                        x: gun.body.center().0,
                        y: gun.body.center().1,
                    });
                    self.gun = None;
                }
            }
            return;
        }
        if gun.drowning {
            gun.anim_ticks += 1;
            gun.body.y += 1.0 * self.scale;
            if gun.anim_ticks >= combat::DROWN_FRAMES {
                self.lives -= 1;
                if self.lives > 0 {
                    let mut evs = Vec::new();
                    self.respawn_gun_free(&mut evs);
                    events.extend(evs);
                } else {
                    self.gun = None;
                }
            }
            return;
        }
        // hp regen (`bwt.d()`).
        if gun.hp < combat::HP {
            gun.hp += 1;
        }
        if gun.blink > 0 {
            gun.blink -= 1;
        }
        let depth = (combat::SURFACE_SEARCH_DEPTH as f32 * self.scale) as i32;
        if gun.airborne {
            // `bwm.O()` — jump integration.
            let iy = physics::move_vertical(&self.terrain, &mut gun.body, gun.jump_vy * self.scale);
            let ix = physics::move_walking(
                &self.terrain,
                &mut gun.body,
                gun.jump_vx * self.scale,
                depth,
            );
            if (ix != 2 && iy != 2) || (iy != 2 && gun.jump_vy > 0.0) {
                gun.airborne = false;
                gun.jumps_left = gun.max_jumps;
                return;
            }
            // Air control: holding a walk direction steers the jump.
            if gun.walk_speed.abs() > 0.01 {
                physics::move_horizontal(
                    &self.terrain,
                    &mut gun.body,
                    gun.walk_speed * combat::AIR_CONTROL * HARD_RATIO * 15.0 * self.scale,
                );
            }
            gun.jump_vx = physics::decay_axis(gun.jump_vx);
            gun.jump_vy = physics::decay_axis(gun.jump_vy);
            gun.jump_vy += if iy == 2 {
                combat::JUMP_GRAVITY_FREE
            } else {
                combat::JUMP_GRAVITY_BLOCKED
            };
        } else {
            // Grounded: gravity pull, walk.
            gun.jump_vy = gun.jump_vy.min(combat::MAX_FALL_SPEED) + 0.0;
            let vy = (gun.jump_vy + 0.2).min(combat::MAX_FALL_SPEED);
            gun.jump_vy = vy;
            match physics::move_vertical(&self.terrain, &mut gun.body, vy * self.scale) {
                0 => {
                    gun.jumps_left = gun.max_jumps;
                    // v1.1: land flush instead of slamming downward at 1 px/tick.
                    gun.jump_vy = 0.0;
                }
                1 if gun.body.y >= self.terrain.height as f32 && has_water(self.difficulty) => {
                    // Drown (`bwm.d()` case 1 → `K()`).
                    gun.drowning = true;
                    gun.anim_ticks = 0;
                    let (gx, gy) = gun.body.center();
                    events.push(Event::GunDrowned { x: gx, y: gy });
                    return;
                }
                _ => {}
            }
            if gun.walk_vel != 0.0 {
                physics::move_walking(
                    &self.terrain,
                    &mut gun.body,
                    gun.walk_speed * HARD_RATIO * 15.0 * self.scale,
                    depth,
                );
                if gun.walking_timed {
                    gun.walk_steps -= 1;
                    if gun.walk_steps == 0 {
                        gun.walk_vel = 0.0;
                        gun.walking_timed = false;
                    }
                }
            }
        }
    }

    /// Timed gun systems: protection aura, queued volley rockets and the
    /// auto-flak tracer that keeps firing at paratroopers after they land.
    fn update_gun_extras(&mut self, events: &mut Vec<Event>) {
        let mut volley_aim: Option<(f32, f32)> = None;
        let mut auto_aim: Option<(f32, f32, f32, f32)> = None;
        let target = self.nearest_unit_target();
        {
            let Some(gun) = self.gun.as_mut() else {
                return;
            };
            if gun.dying || gun.drowning {
                return;
            }
            if gun.aura_ticks > 0 {
                gun.aura_ticks -= 1;
            }
            if gun.volley_timer > 0 {
                gun.volley_timer -= 1;
            }
            if gun.volley_pending > 0 && gun.volley_timer == 0 {
                gun.volley_pending -= 1;
                gun.volley_timer = combat::VOLLEY_GAP_TICKS;
                volley_aim = Some(gun.aim);
            }
            if gun.auto_fire_timer > 0 {
                gun.auto_fire_timer -= 1;
            }
            if gun.auto_fire_timer == 0 && gun.dig_cursor.is_none() {
                if let Some((tx, ty)) = target {
                    let lx = gun.body.x + gun.body.w as f32 / 2.0;
                    let ly = gun.body.y + gun.body.h as f32 / 15.0 + 4.0;
                    auto_aim = Some((lx, ly, tx, ty));
                    gun.auto_fire_timer = combat::AUTO_FIRE_INTERVAL;
                }
            }
        }
        if let Some((tx, ty)) = volley_aim {
            if let Some(gun) = self.gun.as_ref() {
                let lx = gun.body.x + gun.body.w as f32 / 2.0;
                let ly = gun.body.y + gun.body.h as f32 / 15.0 + 4.0;
                self.spawn_player_rocket(lx, ly, tx, ty, true, events);
            }
        }
        if let Some((lx, ly, tx, ty)) = auto_aim {
            self.spawn_player_bullet(lx, ly, tx, ty, events);
        }
    }

    /// Nearest enemy ground unit (airborne or already landed) from the gun.
    fn nearest_unit_target(&self) -> Option<(f32, f32)> {
        let gun = self.gun.as_ref()?;
        let (gx, gy) = gun.body.center();
        let mut best: Option<(f32, (f32, f32))> = None;
        for unit in &self.units {
            if unit.dying || unit.drowning {
                continue;
            }
            // Wounded pilots are friendly: auto-flak never targets them.
            if unit.kind == UnitKind::Pilot {
                continue;
            }
            let (ux, uy) = unit.body.center();
            let d2 = (ux - gx).powi(2) + (uy - gy).powi(2);
            if best.map(|(bd, _)| d2 < bd).unwrap_or(true) {
                best = Some((d2, (ux, uy)));
            }
        }
        best.map(|(_, p)| p)
    }

    /// Kill the gun instantly (`bwt.g()` → death anim).
    fn kill_gun(&mut self, events: &mut Vec<Event>) {
        let Some(gun) = self.gun.as_mut() else {
            return;
        };
        if gun.dying || gun.drowning {
            return;
        }
        gun.dying = true;
        gun.anim_ticks = 0;
        gun.dig_cursor = None;
        let (gx, gy) = gun.body.center();
        events.push(Event::Explosion {
            x: gx,
            y: gy,
            radius: 20.0 * self.scale,
            kind: ExplosionKind::Bomb,
        });
    }

    /// Enemy attack hit: three hits destroy the gun. The protection-aura gift
    /// absorbs every hit while active, and a short grace window prevents a
    /// single bullet burst from draining all hit points at once.
    fn damage_gun(&mut self, hits: i32, events: &mut Vec<Event>) {
        let (gx, gy, remaining, kill) = {
            let Some(gun) = self.gun.as_mut() else {
                return;
            };
            if gun.dying || gun.drowning {
                return;
            }
            if gun.aura_ticks > 0 || gun.hurt_cooldown > 0 {
                return;
            }
            gun.hit_points = (gun.hit_points - hits.max(1)).max(0);
            gun.hurt_cooldown = 20;
            let (gx, gy) = gun.body.center();
            (gx, gy, gun.hit_points, gun.hit_points == 0)
        };
        if kill {
            self.kill_gun(events);
        } else {
            events.push(Event::PlayerHit {
                x: gx,
                y: gy,
                remaining,
            });
        }
    }

    /// Toxic gas contact: one hit per touch window.
    fn poison_gun(&mut self, events: &mut Vec<Event>) {
        self.damage_gun(1, events);
    }

    // ------------------------------------------------------------------
    // Parachuting units

    fn nearest_gun_x(&self) -> Option<f32> {
        self.gun
            .as_ref()
            .filter(|g| !g.dying && !g.drowning)
            .map(|g| g.body.center().0)
    }

    fn update_units(&mut self, events: &mut Vec<Event>) {
        let unit_count = self.units.len();
        for i in 0..unit_count {
            let mut just_died: Option<(f32, f32, UnitKind)> = None;
            let gun_x = self.nearest_gun_x();
            {
                let Some(unit) = self.units.get_mut(i) else {
                    continue;
                };
                if unit.dying || unit.drowning {
                    continue;
                }
                // hp regen / poison (`bwt.d()`).
                if unit.poisoned {
                    unit.poisoned = false;
                    if unit.hp == 0 {
                        let (x, y) = unit.body.center();
                        just_died = Some((x, y, unit.kind));
                    } else {
                        unit.hp -= 1;
                    }
                } else if unit.hp < combat::HP {
                    unit.hp += 1;
                }
                // Attached riders are moved by the parachute (`update_parachutes`,
                // which also runs their `bvu.b()` contour/touch hooks); only free
                // units run `bvu.d()` here.
                if just_died.is_none() && unit.parachute.is_none() {
                    // Freefall / standing (`bvu.d()`): drift re-roll + drift move
                    // only while the freefall counter is at or under the death
                    // threshold (`bvu.d()` guards both with `f660d <= 9.5`).
                    if unit.freefall <= combat::FREEFALL_DEATH_FRAMES {
                        // Drift re-roll (`bvu.a()` / overrides): 1/150 per frame.
                        if self
                            .world_rng
                            .next_int_bounded(combat::DRIFT_REROLL_DIVISOR)
                            == 0
                        {
                            match unit.kind {
                                UnitKind::Pilot => {
                                    unit.drift =
                                        (self.world_rng.next_int_bounded(5) - 2) as f32 / 10.0;
                                }
                                UnitKind::DudCarrier => {
                                    unit.drift = ((self.world_rng.next_int_bounded(5) - 2) * 2)
                                        as f32
                                        / 10.0;
                                }
                                UnitKind::GasCarrier => {
                                    let (ux, _) = unit.body.center();
                                    unit.drift = match gun_x {
                                        None => 0.0,
                                        Some(gxx) => {
                                            if gxx < ux {
                                                -unit.chase_speed
                                            } else {
                                                unit.chase_speed
                                            }
                                        }
                                    };
                                }
                            }
                        }
                        physics::move_horizontal(
                            &self.terrain,
                            &mut unit.body,
                            unit.drift * self.scale,
                        );
                    }
                    let fall = 2.0 * self.difficulty.speed_ratio() * 30.0 * self.scale;
                    match physics::move_vertical(&self.terrain, &mut unit.body, fall) {
                        0 => {
                            if unit.freefall > combat::FREEFALL_DEATH_FRAMES {
                                let (x, y) = unit.body.center();
                                just_died = Some((x, y, unit.kind));
                            } else {
                                unit.freefall = 0.0;
                            }
                        }
                        1 => {
                            // Below screen: silently removed (`bvu.d()` case 1).
                            let (x, y) = unit.body.center();
                            just_died = Some((x, y, unit.kind));
                        }
                        _ => {}
                    }
                    if just_died.is_none() {
                        unit.freefall += 1.0;
                        if unit.kind == UnitKind::GasCarrier
                            && self
                                .world_rng
                                .next_int_bounded(combat::GAS_CARRIER_BLOOD_DIVISOR)
                                == 0
                        {
                            // blood particles — app layer only
                        }
                    }
                }
                if just_died.is_some() {
                    kill_unit_mark(unit);
                }
            }
            if let Some((x, y, kind)) = just_died {
                events.push(Event::UnitDied { x, y, kind });
                continue;
            }
            // Touch resolution (`bvu.d()` → `i()`); attached riders are checked
            // in `update_parachutes` right after their reposition (`bvu.b()`).
            if self.units[i].parachute.is_none() {
                self.unit_touch_checks(i, events);
            }
            if self.units[i].kind == UnitKind::DudCarrier && !self.units[i].dying {
                self.paragunner_fire(i, events);
            }
        }
    }

    /// Gun-touch resolution for one unit (test hook; runs inside `tick`).
    pub fn unit_touch_checks(&mut self, index: usize, events: &mut Vec<Event>) {
        let (unit_kind, ux, uy, intersects) = {
            let Some(gun) = self.gun.as_ref() else {
                return;
            };
            if gun.dying || gun.drowning {
                return;
            }
            let unit = &self.units[index];
            (
                unit.kind,
                unit.body.center().0,
                unit.body.center().1,
                unit.body.intersects(&gun.body),
            )
        };
        if !intersects {
            return;
        }
        match combat::unit_touch(unit_kind) {
            combat::UnitTouch::Capture => {
                // `bvu.a(bwt)`: remove unit, +1 life, respawn gun if dead.
                kill_unit_mark(&mut self.units[index]);
                self.lives += 1;
                events.push(Event::PilotCaptured { x: ux, y: uy });
                self.show_text(TXT_CAPTURE, ux, uy, 12, events);
                // v1.1: a capture while the gun is alive only grants the extra
                // life. It must not call `reset_gun` — that healed the hull,
                // teleported the gun to the top of the screen, and consumed
                // `upgrade_loss` RNG. Dead-gun revival is handled by the
                // respawn path when the gun actually dies.
            }
            combat::UnitTouch::KillGun => {
                // Gas-carrier kamikaze: the deadliest touch still ends the run
                // for this gun (three hits at once).
                self.damage_gun(combat::PLAYER_HIT_POINTS, events);
            }
            combat::UnitTouch::Harmless => {}
        }
    }

    /// `bwk.c()` (d/bwk.java:29-41): the 1/200 roll comes first, then the gun
    /// lookup (`Game.b`, nearest by |Δx| — **no distance gate**, the spec's
    /// "when the gun is near" is a misnomer), then the 1/2 grenade/rocket
    /// roll. The grenade spawns at the paragunner's own center (`bvy.a`
    /// receives `(int) v(), (int) w()`); it is blast-only (`bvy` overrides
    /// `bvv.c()` with an empty body) and its blast has no thrower exemption
    /// (`Game.a(x, y, radius)` scans every ground unit, d/Game.java:364-378).
    fn paragunner_fire(&mut self, index: usize, events: &mut Vec<Event>) {
        if self
            .world_rng
            .next_int_bounded(combat::PARAGUNNER_FIRE_DIVISOR)
            != 0
        {
            return;
        }
        let Some(gx) = self.nearest_gun_x() else {
            return;
        };
        let Some(unit) = self.units.get(index) else {
            return;
        };
        let (ux, uy) = unit.body.center();
        if self.world_rng.next_int_bounded(2) == 0 {
            // Grenade (`bwk.c()` → `bvy.a`): random angle, magnitude
            // `(rnd·1.5 + 3)·0.75`, flipped toward the gun, restitution 2.0.
            let angle = self.world_rng.next_float() * std::f32::consts::TAU;
            let magnitude = (self.world_rng.next_float() * 1.5 + 3.0) * 0.75;
            let mut vx = angle.cos() * magnitude;
            let vy = angle.sin() * magnitude;
            if gx < ux {
                if vx > 0.0 {
                    vx = -vx;
                }
            } else if vx < 0.0 {
                vx = -vx;
            }
            let (w, h) = (
                (sizes::GRENADE.0 as f32 * self.scale * 0.75).round() as i32,
                (sizes::GRENADE.1 as f32 * self.scale * 0.75).round() as i32,
            );
            self.effects.push(Effect::Grenade {
                body: Body::new(
                    ux - w as f32 / 2.0,
                    uy - h as f32 / 2.0,
                    w,
                    h,
                    Contour::BottomEdge,
                ),
                vx,
                vy,
                fuse: combat::GRENADE_FUSE_TICKS,
                restitution: 2.0,
            });
        } else {
            // Paragun rocket (`bxe.a()`, d/bxe.java:16-23): spawns at the
            // shooter's center, aimed at the gun ± 22 px (`bvh.b(45)`), with
            // the shooter recorded so `bvo.d()` spares it.
            let tx = gx + self.world_rng.next_bounded_centered(45) as f32;
            let ty = self.gun.as_ref().map(|g| g.body.center().1).unwrap_or(0.0)
                + self.world_rng.next_bounded_centered(45) as f32;
            self.spawn_enemy_bullet(
                ux,
                uy,
                tx,
                ty,
                ProjectileKind::ChopperBullet,
                Some(ProjectileShooter::Unit(index)),
            );
        }
        events.push(Event::ChopperFired {
            x: ux,
            y: uy,
            rocket: false,
        });
    }

    fn kill_unit(&mut self, index: usize, events: &mut Vec<Event>) {
        let Some(unit) = self.units.get_mut(index) else {
            return;
        };
        if unit.dying {
            return;
        }
        let (ux, uy) = unit.body.center();
        let kind = unit.kind;
        kill_unit_mark(unit);
        events.push(Event::UnitDied { x: ux, y: uy, kind });
    }

    /// Apply `dmg` to a ground unit's hp (auto-flak); kills at zero.
    fn damage_unit(&mut self, index: usize, dmg: i32, events: &mut Vec<Event>) {
        let died = {
            let Some(unit) = self.units.get_mut(index) else {
                return;
            };
            if unit.dying || unit.drowning {
                return;
            }
            unit.hp = (unit.hp - dmg.max(1)).max(0);
            unit.poisoned = false;
            unit.hp == 0
        };
        if died {
            self.kill_unit(index, events);
        }
    }

    // ------------------------------------------------------------------
    // Parachutes (misc list `bwj`)

    fn update_parachutes(&mut self, events: &mut Vec<Event>) {
        for i in 0..self.units.len() {
            let mut popped = false;
            let mut chute_left_bottom = false;
            {
                let Some(unit) = self.units.get_mut(i) else {
                    continue;
                };
                let Some(parachute) = unit.parachute.as_mut() else {
                    continue;
                };
                if unit.dying {
                    continue;
                }
                // `bwj.d()`: drift re-roll 1/10 per frame, slow descent, detach
                // on rocket/bullet/bomb hits.
                if self.world_rng.next_int_bounded(10) == 0 {
                    parachute.drift = (self.world_rng.next_int_bounded(5) - 2) as f32 / 10.0;
                }
                let fall = 0.3 * self.difficulty.speed_ratio() * 30.0 * self.scale;
                let r = physics::move_vertical_aggressive(
                    &self.terrain,
                    &mut parachute.body,
                    fall,
                    false,
                );
                if r == 1 {
                    // Bottom exit: detach and let the rider fall out instead of
                    // dangling below the screen firing forever. A horizontal
                    // exit is not a fall — clamp it back on screen so a
                    // capturable pilot is not deleted mid-air.
                    if parachute.body.y + parachute.body.h as f32 >= self.height as f32 {
                        chute_left_bottom = true;
                    } else {
                        parachute.body.x = parachute
                            .body
                            .x
                            .clamp(0.0, self.width as f32 - parachute.body.w as f32);
                    }
                }
                physics::move_horizontal(
                    &self.terrain,
                    &mut parachute.body,
                    parachute.drift * self.scale,
                );
                // Shot-off parachute (`bwj.d()` collision scan → `bwj.a()`):
                // player rocket, chopper rocket, fire patch, or any bomb pops
                // the chute; the rider detaches and snaps up (`bvu.e()` →
                // `bwh.A()`) and starts freefalling from 0.
                let hit = self.projectiles.iter().any(|p| {
                    matches!(
                        p.kind,
                        ProjectileKind::PlayerRocket { .. } | ProjectileKind::ChopperRocket
                    ) && p.body.intersects(&parachute.body)
                }) || self
                    .bombs
                    .iter()
                    .any(|b| b.body.intersects(&parachute.body));
                if hit {
                    unit.parachute = None;
                    physics::snap_up(&self.terrain, &mut unit.body);
                    popped = true;
                }
            }
            if chute_left_bottom {
                let unit = &mut self.units[i];
                unit.parachute = None;
                // Push the rider just below the world; the normal off-screen
                // cleanup in `update_units` removes it next tick.
                unit.body.y = self.height as f32 + 4.0;
            }
            if !popped && !chute_left_bottom {
                // `bwh.s()` → `bvu.b()`: reposition the rider under the
                // parachute center, then detach when its contour touches
                // terrain (`bvu.e()` → `bwj.a()` + `bwh.A()` snap-up). The
                // freefall counter stays 0 while attached, so a landed
                // parachutist is a normal standing unit — capturable,
                // gas-carrier touch kills, etc.
                let unit = &mut self.units[i];
                if let Some(parachute) = unit.parachute.as_ref() {
                    let (px, py) = parachute.body.center();
                    let (uw, uh) = (unit.body.w, unit.body.h);
                    unit.body.x = px - uw as f32 / 2.0;
                    unit.body.y = py + parachute.body.h as f32 / 2.0 - uh as f32 / 2.0;
                    let (fx, fy) = unit.body.contour_points()[0];
                    if self.terrain.is_solid(fx as i32, fy as i32) {
                        unit.parachute = None;
                        physics::snap_up(&self.terrain, &mut unit.body);
                    }
                }
            }
            // Touch resolution for attached / just-landed / just-popped riders
            // (`bvu.b()` → `i()`), on the freshly repositioned body.
            self.unit_touch_checks(i, events);
        }
    }

    // ------------------------------------------------------------------
    // Planes

    fn update_planes(&mut self, events: &mut Vec<Event>) {
        let count = self.planes.len();
        for i in 0..count {
            // Crashing planes are handled in their own pass below.
            if self.planes[i].crashing {
                continue;
            }
            let mut touch_gun = false;
            let plane_kind;
            let mut should_drop = false;
            {
                let Some(plane) = self.planes.get_mut(i) else {
                    continue;
                };
                if plane.hit_flash > 0 {
                    plane.hit_flash -= 1;
                }
                // `bvk.e()` — plane touching the gun kills it.
                if let Some(gun) = self.gun.as_ref() {
                    if !gun.dying && !gun.drowning && plane.body.intersects(&gun.body) {
                        touch_gun = true;
                    }
                }
                if plane.flak_cooldown > 0 {
                    plane.flak_cooldown -= 1;
                }
                // Fly. A hovering chopper holds position while it strafes/fires;
                // otherwise horizontal flight is continuous so it can never
                // become a stationary wave-blocking hulk.
                if !plane.hovering {
                    let _ = physics::move_horizontal(
                        &self.terrain,
                        &mut plane.body,
                        plane.dir * plane.speed * self.scale,
                    );
                }
                plane_kind = Some(plane.kind);
                if plane.kind == PlaneKind::Supply {
                    // `bxa` (d/bxa.java) drops its crate ONLY when destroyed
                    // mid-air (`c_()` → `n()`); there is no mid-crossing drop
                    // in the original (`m()` is overridden empty, `a()` too),
                    // so an undisturbed crossing just leaves the screen.
                    // Only retire after crossing the *far* edge (never while
                    // still approaching from the off-screen spawn margin).
                    let exited_far = (plane.dir > 0.0 && plane.body.x > self.width as f32 + 100.0)
                        || (plane.dir < 0.0 && (plane.body.x + plane.body.w as f32) < -100.0);
                    if exited_far {
                        // Leaves the screen without dropping (`bxa.h()`).
                        plane.crashing = true;
                        plane.on_fire = false;
                        plane.crash_spin = f32::NEG_INFINITY; // removal marker
                        self.wave.planes_destroyed += 1;
                    }
                } else if !matches!(
                    plane.kind,
                    PlaneKind::RocketChopper | PlaneKind::BulletChopper
                ) {
                    // Transports bounce at the screen edges (`bwl.d()`).
                    let left = plane.body.x;
                    if left > self.width as f32 + 100.0 && plane.dir > 0.0 {
                        plane.dir = -plane.dir;
                        plane.body.facing = true;
                    } else if left < -100.0 - plane.body.w as f32 && plane.dir < 0.0 {
                        plane.dir = -plane.dir;
                        plane.body.facing = false;
                    }
                    // Drop bombs while over the screen.
                    if plane.body.x >= 0.0
                        && plane.body.x + plane.body.w as f32 <= self.width as f32
                    {
                        plane.fire_timer -= 1;
                        if plane.fire_timer <= 0 {
                            plane.fire_timer =
                                self.world_rng.next_int_bounded(plane.interval.max(1)) * 2;
                            should_drop = true;
                        }
                    }
                }
            }
            if touch_gun {
                // The only aircraft interaction that hurts the player is a
                // direct plane collision (one hit of three).
                self.damage_gun(1, events);
            }
            if should_drop {
                self.plane_drops_payload(i, events);
            }
            if matches!(
                plane_kind,
                Some(PlaneKind::RocketChopper | PlaneKind::BulletChopper)
            ) {
                self.update_chopper(i, events);
            }
        }
        // Crashing planes (spin + terrain impact) run after flight updates.
        let crashing: Vec<usize> = (0..self.planes.len())
            .filter(|&i| self.planes[i].crashing && self.planes[i].crash_spin != f32::NEG_INFINITY)
            .collect();
        for i in crashing {
            self.update_crashing_plane(i, events);
        }
        // Supply planes that left the screen are removed silently.
        self.planes.retain(|p| p.crash_spin != f32::NEG_INFINITY);
    }

    fn plane_drops_payload(&mut self, index: usize, events: &mut Vec<Event>) {
        let (kind, cx, cy) = {
            let Some(plane) = self.planes.get(index) else {
                return;
            };
            let (cx, cy) = plane.body.center();
            (plane.kind, cx, cy)
        };
        match kind {
            PlaneKind::Bomber => self.spawn_bomb(BombKind::Regular, cx, cy, 1.0),
            PlaneKind::NapalmBomber => self.spawn_bomb(BombKind::Napalm, cx, cy, 1.0),
            PlaneKind::ClusterBomber => self.spawn_bomb(BombKind::Cluster, cx, cy, 1.0),
            PlaneKind::Paradropper => {
                let kind = combat::paradropper_payload(&mut self.world_rng);
                self.spawn_parachute_unit(kind, cx, cy, events);
            }
            _ => {}
        }
    }

    fn update_chopper(&mut self, index: usize, events: &mut Vec<Event>) {
        let width = self.width as f32;
        let mut should_fire = false;
        {
            let Some(plane) = self.planes.get_mut(index) else {
                return;
            };
            if plane.crashing {
                return;
            }
            if !plane.hovering {
                // Edge checks (`bvz.d()`).
                let left = plane.body.x;
                let hover = self
                    .gun
                    .as_ref()
                    .map(|g| !g.dying && !g.drowning)
                    .unwrap_or(false);
                if left + plane.body.w as f32 >= width && plane.dir > 0.0 {
                    plane.hovering = hover;
                    plane.hover_ticks = 100;
                    plane.dir = -plane.dir;
                    plane.body.facing = true;
                } else if left <= 0.0 && plane.dir < 0.0 {
                    plane.hovering = hover;
                    plane.hover_ticks = 100;
                    plane.dir = -plane.dir;
                    plane.body.facing = false;
                }
                return;
            }
            // Hovering (`bvz.L()`).
            plane.hover_ticks -= 1;
            if plane.hover_ticks >= 30 {
                plane.bob_timer += 1;
                if plane.bob_timer % 10 == 0 {
                    plane.bob_vel = (self.world_rng.next_int_bounded(3) - 1) as f32 / 1.5;
                }
                let top = plane.body.y;
                let bottom = plane.body.bottom();
                let allow = (plane.bob_vel < 0.0
                    || bottom + plane.bob_vel < self.terrain.highest_row() as f32)
                    && (plane.bob_vel > 0.0 || top + plane.bob_vel > 0.0);
                if allow {
                    physics::move_vertical(
                        &self.terrain,
                        &mut plane.body,
                        plane.bob_vel * self.scale,
                    );
                }
            } else if plane.hover_ticks > 0 {
                plane.fire_timer -= 1;
                if plane.fire_timer <= 0 {
                    plane.fire_timer = self.world_rng.next_int_bounded(plane.interval.max(1)) * 2;
                    should_fire = true;
                }
            }
            if plane.hover_ticks <= 0 {
                // Resume flight immediately: the direction was already flipped
                // inward when the hover began, so the chopper leaves the edge
                // instead of oscillating there forever.
                plane.hover_ticks = 0;
                plane.hovering = false;
            }
        }
        if should_fire {
            self.chopper_fire(index, events);
        }
    }

    fn chopper_fire(&mut self, index: usize, events: &mut Vec<Event>) {
        let Some(gx) = self.nearest_gun_x() else {
            return;
        };
        let Some(plane) = self.planes.get(index) else {
            return;
        };
        let (cx, cy) = plane.body.center();
        let gy = self.gun.as_ref().map(|g| g.body.center().1).unwrap_or(0.0);
        let jitter = plane.aim_jitter;
        let tx = gx + self.world_rng.next_bounded_centered(jitter) as f32;
        let ty = gy + self.world_rng.next_bounded_centered(jitter) as f32;
        let rocket = plane.kind == PlaneKind::RocketChopper;
        // Plane-fired chopper projectiles carry no unit owner (`bvp.m()` /
        // `bws.m()` pass none) — they kill every ground unit they touch.
        self.spawn_enemy_bullet(
            cx,
            cy,
            tx,
            ty,
            if rocket {
                ProjectileKind::ChopperRocket
            } else {
                ProjectileKind::ChopperBullet
            },
            Some(ProjectileShooter::Plane(index)),
        );
        events.push(Event::ChopperFired {
            x: cx,
            y: cy,
            rocket,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_enemy_bullet(
        &mut self,
        x: f32,
        y: f32,
        tx: f32,
        ty: f32,
        kind: ProjectileKind,
        shooter: Option<ProjectileShooter>,
    ) {
        let size = match kind {
            ProjectileKind::ChopperRocket => sizes::ROCKET,
            _ => sizes::FRAGMENT, // bullet.png is small; fragment size is close
        };
        let (w, h) = (
            (size.0 as f32 * self.scale).round() as i32,
            (size.1 as f32 * self.scale).round() as i32,
        );
        let dx = tx - x;
        let dy = ty - y;
        let len = (dx * dx + dy * dy).sqrt().max(0.001);
        // `bwo`: per-frame displacement = dir · f5² · 10 · d(); f5 = e()·k.
        let k = match kind {
            ProjectileKind::ChopperRocket => 4.0,
            ProjectileKind::ChopperBullet => 4.5,
            _ => 3.5,
        };
        let f5 = self.difficulty.speed_ratio() * k;
        let speed = f5 * f5 * 10.0 * self.scale;
        let radius = match kind {
            ProjectileKind::ChopperRocket => (combat::PLAYER_ROCKET_RADIUS * self.scale) as i32,
            _ => (2.0 * self.scale) as i32,
        };
        self.projectiles.push(Projectile {
            body: Body::new(x - w as f32 / 2.0, y - h as f32 / 2.0, w, h, Contour::Nose),
            kind,
            vx: dx / len * speed,
            vy: dy / len * speed,
            radius,
            shooter,
        });
    }

    fn update_crashing_plane(&mut self, index: usize, events: &mut Vec<Event>) {
        // `bvk.g()`.
        let drift;
        let move_r;
        let vert_r;
        let mut hit_gun = false;
        let (px, py);
        let width_half;
        {
            let plane = &mut self.planes[index];
            let d = plane.crash_drift;
            drift = d;
            move_r = physics::move_horizontal(&self.terrain, &mut plane.body, drift);
            // Gradual dive: the nose tilts down toward the flight direction
            // instead of the plane spinning/flipping, and the descent speed
            // builds up smoothly until impact.
            let tilt_target = combat::CRASH_TILT_MAX * plane.dir.signum();
            plane.crash_spin += (tilt_target - plane.crash_spin)
                .clamp(-combat::CRASH_TILT_STEP, combat::CRASH_TILT_STEP);
            plane.crash_fall =
                (plane.crash_fall + combat::CRASH_FALL_ACCEL).min(combat::CRASH_FALL_MAX);
            let fall = plane.crash_fall;
            vert_r = physics::move_vertical(&self.terrain, &mut plane.body, fall * self.scale);
            // A crashing aircraft that slams into the gun costs it one hit.
            if let Some(gun) = self.gun.as_ref() {
                if !gun.dying
                    && !gun.drowning
                    && gun.hurt_cooldown == 0
                    && plane.body.intersects(&gun.body)
                {
                    hit_gun = true;
                }
            }
            let c = plane.body.center();
            px = c.0;
            py = c.1;
            width_half = plane.body.w as f32 / 2.0;
        }
        if hit_gun {
            self.damage_gun(1, events);
        }
        if move_r == 0 || vert_r == 0 {
            // Ground impact: a heavy dust/dirt explosion with its own crater,
            // always distinct from the midair fireball.
            let crater = (width_half * 0.8) as i32;
            self.terrain
                .dig(px as i32, py as i32, crater, DigOp::Carve, false);
            events.push(Event::Explosion {
                x: px,
                y: py,
                radius: width_half * 1.1,
                kind: ExplosionKind::CrashImpact,
            });
            events.push(Event::PlaneDestroyed {
                x: px,
                y: py,
                midair_fireball: false,
                kind: self.planes[index].kind,
            });
            self.planes[index].crash_spin = f32::NEG_INFINITY; // removal marker
            self.wave.planes_destroyed += 1;
            return;
        }
        // Off-screen while crashing → silent removal (counts as resolved so
        // the wave cannot soft-lock).
        if px > self.width as f32 + width_half
            || px < -width_half
            || py < 0.0
            || py > self.height as f32
        {
            self.planes[index].crash_spin = f32::NEG_INFINITY;
            self.wave.planes_destroyed += 1;
        }
    }

    /// `bvk.c_()` — mid-air fireball destruction (bullets, supply-plane hits).
    fn destroy_plane_fireball(&mut self, index: usize, events: &mut Vec<Event>) {
        let (px, py, radius, drop_crate, kind) = {
            let Some(plane) = self.planes.get_mut(index) else {
                return;
            };
            let c = plane.body.center();
            let had_crate = plane.has_crate;
            let kind = plane.kind;
            plane.has_crate = false;
            (c.0, c.1, plane.body.w as f32 / 2.0, had_crate, kind)
        };
        if drop_crate {
            // `bxa.n()` (d/bxa.java:24-44): the crate drops at the plane's x
            // clamped so it stays on screen — the clamp band is the crate
            // sprite half-width (`bxi.L()` is supplycrate.png) to screen
            // width minus the same. The original drops the crate only here
            // (on mid-air destruction), never on mid-crossing flight.
            let half = (sizes::CRATE.0 as f32 * self.scale) / 2.0;
            let cx = px.max(half).min(self.width as f32 - half - 1.0);
            self.spawn_crate(cx, py, events);
        }
        events.push(Event::Explosion {
            x: px,
            y: py,
            radius,
            kind: ExplosionKind::Rocket,
        });
        events.push(Event::PlaneDestroyed {
            x: px,
            y: py,
            midair_fireball: true,
            kind,
        });
        self.planes[index].crash_spin = f32::NEG_INFINITY;
        self.wave.planes_destroyed += 1;
    }

    /// `bvk.c()` — catch fire and start crashing (bullet roll hit).
    fn start_plane_crash(&mut self, index: usize, events: &mut Vec<Event>) {
        let on_fire;
        let eject_at;
        {
            let Some(plane) = self.planes.get_mut(index) else {
                return;
            };
            let (px, py) = plane.body.center();
            plane.crashing = true;
            plane.body.no_terrain = false;
            plane.body.facing = plane.dir < 0.0;
            let (drift, _grow) = combat::roll_crash_params(&mut self.world_rng);
            plane.crash_drift = drift;
            plane.crash_spin = 0.0;
            plane.crash_fall = combat::CRASH_FALL_START;
            plane.hovering = false;
            on_fire = plane.on_fire;
            eject_at = Some((px, py));
            events.push(Event::PlaneCrashStarted {
                x: px,
                y: py,
                kind: plane.kind,
            });
        }
        // Roll the ejection BEFORE the wreck is marked burning: an on-fire
        // plane never ejects (`bvk.c()`), but every crash should still have a
        // chance to produce the signature wounded-pilot capture.
        let should_eject = combat::pilot_ejects(&mut self.world_rng, on_fire);
        if let Some(plane) = self.planes.get_mut(index) {
            plane.on_fire = true;
        }
        if should_eject {
            let (px, py) = eject_at.unwrap();
            self.spawn_parachute_unit(UnitKind::Pilot, px, py, events);
        }
    }

    /// `Game.g()` (Game.java:393-403) — EMP: every aircraft whose body
    /// overlaps the `[-10, width+10]` band calls `bvk.a()` — `f = true`
    /// (on fire) then `c()` = catch fire and start the spin crash; the planes
    /// crash into the terrain afterwards rather than instantly exploding
    /// (`bvk.c()` line 99: `bvh.a(i) != 0 || this.f` suppresses the pilot
    /// eject, so EMP-fired planes never eject). Supply planes are immune:
    /// `bxa.a()` (d/bxa.java:10-12) is an empty override.
    /// `Game.g()` — EMP: every aircraft whose body overlaps the `[-10,
    /// width+10]` band catches fire. Kept as an internal capability (the new
    /// gift set no longer ships an EMP crate).
    #[allow(dead_code)]
    fn emp_explode_all_planes(&mut self, events: &mut Vec<Event>) {
        let targets: Vec<usize> = (0..self.planes.len())
            .filter(|&i| {
                let plane = &self.planes[i];
                if plane.kind == PlaneKind::Supply {
                    return false;
                }
                let left = plane.body.x;
                let right = left + plane.body.w as f32;
                right >= -10.0 && left <= self.width as f32 + 10.0
            })
            .collect();
        for i in targets {
            // EMP fires the plane before crash starts so no pilot ejects.
            if let Some(p) = self.planes.get_mut(i) {
                p.on_fire = true;
            }
            self.start_plane_crash(i, events);
        }
    }

    // ------------------------------------------------------------------
    // Bullets hitting planes (`bvk.a(bwq)`)

    /// Apply one player hit to an aircraft. Enhanced v1.1 durability: the hull
    /// absorbs two hits and the third downs it. The kill roll (catch fire vs
    /// immediate fireball) is consumed only on the final hit so the RNG stream
    /// stays close to the original single-roll behavior.
    fn damage_plane(&mut self, index: usize, events: &mut Vec<Event>) {
        let (kind, px, py, hp_left) = {
            let Some(plane) = self.planes.get_mut(index) else {
                return;
            };
            if plane.crashing {
                return;
            }
            plane.hit_points -= 1;
            let c = plane.body.center();
            (plane.kind, c.0, c.1, plane.hit_points)
        };
        if hp_left > 0 {
            // Flash only the survivable hits; a downed hull immediately enters
            // the crash path, where it would never tick the flash back down.
            self.planes[index].hit_flash = combat::PLANE_HIT_FLASH_TICKS;
            events.push(Event::PlaneHit {
                x: px,
                y: py,
                hp_left,
                kind,
            });
            return;
        }
        let catch_fire = self.world_rng.next_int_bounded(8) == 0;
        if catch_fire && kind != PlaneKind::Supply {
            self.start_plane_crash(index, events);
        } else {
            self.destroy_plane_fireball(index, events);
        }
    }

    fn bullet_hits_plane(&mut self, plane_index: usize, events: &mut Vec<Event>) {
        let (crashing, flak, cooldown_left, px, py) = {
            let Some(plane) = self.planes.get(plane_index) else {
                return;
            };
            let c = plane.body.center();
            (
                plane.crashing,
                plane.stars.flak,
                plane.flak_cooldown,
                c.0,
                c.1,
            )
        };
        if crashing {
            self.destroy_plane_fireball(plane_index, events);
            return;
        }
        if flak != 0 && cooldown_left == 0 {
            self.planes[plane_index].flak_cooldown = crate::waves::flak_cooldown_frames(flak);
            events.push(Event::FlakDeflect { x: px, y: py });
            events.push(Event::Explosion {
                x: px,
                y: py,
                radius: 10.0 * self.scale,
                kind: ExplosionKind::Rocket,
            });
            return;
        }
        // `bvk.a(bwq)`: each bullet removes one of the three durability points.
        // A supply plane still goes straight to a fireball on its last hit
        // (`bxa.c()` override) and drops its crate.
        self.damage_plane(plane_index, events);
    }

    // ------------------------------------------------------------------
    // Bombs

    fn update_bombs(&mut self, events: &mut Vec<Event>) {
        let count = self.bombs.len();
        for i in 0..count {
            if self.bombs[i].disarmed && self.bombs[i].dud {
                self.update_disarmed_nuke(i, events);
                continue;
            }
            if self.bombs[i].dud {
                self.update_dud_bomb(i, events);
                continue;
            }
            // Spin + fall (`bvm.d()`).
            self.bombs[i].spin += 0.1;
            self.bombs[i].body.rotation = self.bombs[i].spin;
            let fall = self.bombs[i].speed * self.scale;
            let r = physics::move_vertical_aggressive(
                &self.terrain,
                &mut self.bombs[i].body,
                fall,
                true,
            );
            match r {
                0 => {
                    self.explode_bomb(i, true, events);
                    continue;
                }
                1 => {
                    // Below-screen exit (`bvm.d()` case 1): removed at once
                    // once the top has entered the screen — no dud fuse, no
                    // lingering, no `nuke_dud` rendering.
                    if self.bombs[i].body.y > 0.0 {
                        self.bombs[i].removed = true;
                    }
                    continue;
                }
                _ => {}
            }
            // Explosions never hurt the player (explicit game-feel rule):
            // a bomb that reaches the gun just detonates.
            if self.gun_touches_bomb(i) {
                self.explode_bomb(i, false, events);
            } else if let Some(unit_index) = self.bomb_touches_unit(i) {
                self.kill_unit(unit_index, events);
                self.explode_bomb(i, false, events);
            }
        }
        self.bombs.retain(|b| !b.removed && b.fuse_ticks != -1);
    }

    /// `bvm.d()` → `Game.j(bwh)`: the gun is a `bwt` in the ground-unit list.
    fn gun_touches_bomb(&self, bomb_index: usize) -> bool {
        self.gun
            .as_ref()
            .map(|g| g.body.intersects(&self.bombs[bomb_index].body))
            .unwrap_or(false)
    }

    fn bomb_touches_unit(&self, bomb_index: usize) -> Option<usize> {
        let bomb = &self.bombs[bomb_index];
        for (i, unit) in self.units.iter().enumerate() {
            if !unit.dying && !unit.drowning && bomb.body.intersects(&unit.body) {
                return Some(i);
            }
        }
        None
    }

    fn update_dud_bomb(&mut self, index: usize, events: &mut Vec<Event>) {
        let mut explode = false;
        // `bvm.c()` (d/bvm.java:82-95): ANY ground-unit touch starts the fuse
        // — `Game.j(bwh)` scans the whole `bwt` list, so the gun, pilots and
        // paragunners all count. Touching never detonates a dud early; it
        // only arms the 3 s countdown (`g()`), which plays the first tick.
        let touching = self.gun_touches_bomb(index) || self.bomb_touches_unit(index).is_some();
        {
            let bomb = &mut self.bombs[index];
            bomb.spin += 0.1;
            bomb.body.rotation = bomb.spin;
            if !bomb.fuse_started {
                if touching {
                    bomb.fuse_started = true;
                    bomb.fuse_ticks = combat::DUD_FUSE_TICKS;
                    let (bx, by) = bomb.body.center();
                    events.push(Event::DudBombTick {
                        x: bx,
                        y: by,
                        seconds_left: 2,
                    });
                }
            } else {
                bomb.fuse_ticks -= 1;
                if bomb.fuse_ticks % 25 == 0 && bomb.fuse_ticks > 0 {
                    let (bx, by) = bomb.body.center();
                    events.push(Event::DudBombTick {
                        x: bx,
                        y: by,
                        seconds_left: (bomb.fuse_ticks + 24) / 25 - 1,
                    });
                }
                if bomb.fuse_ticks <= 0 {
                    explode = true;
                }
            }
            if !explode {
                // A fused dud keeps falling (`bvm.c()`); the below-screen exit
                // (`bvm.c()` case 1) removes it outright.
                let fall = bomb.speed * self.scale;
                if physics::move_vertical_aggressive(&self.terrain, &mut bomb.body, fall, true) == 1
                {
                    bomb.removed = true;
                }
            }
        }
        if explode {
            self.explode_bomb(index, false, events);
        }
    }

    fn update_disarmed_nuke(&mut self, index: usize, events: &mut Vec<Event>) {
        // `bwf.d()` (d/bwf.java:42-56): the gun touching a disarmed nuke
        // trades the warhead for a supply crate 250 px above and removes it.
        let touch = self
            .gun
            .as_ref()
            .filter(|g| !g.dying && !g.drowning)
            .map(|g| g.body.intersects(&self.bombs[index].body))
            .unwrap_or(false);
        if touch {
            let (nx, ny) = self.bombs[index].body.center();
            events.push(Event::NukeWarheadTraded { x: nx, y: ny });
            self.show_text(TXT_WARHEAD_TRADED, nx, ny, 12, events);
            self.spawn_crate(nx, ny - 250.0 * self.scale, events);
            self.bombs[index].removed = true;
            return;
        }
        let unit_touch = self.bomb_touches_unit(index).is_some();
        let mut explode = false;
        {
            let bomb = &mut self.bombs[index];
            // `bvm.c()` — the disarmed nuke keeps falling (it lands and waits
            // forever for the gun; there is no timed vanish in the original).
            // A ground-unit touch starts the dud fuse (`bvm.c()` → `g()`),
            // whose expiry detonates it into uranium fallout (`bwf.a(boolean)`).
            if bomb.fuse_started {
                bomb.fuse_ticks -= 1;
                if bomb.fuse_ticks % 25 == 0 && bomb.fuse_ticks > 0 {
                    let (bx, by) = bomb.body.center();
                    events.push(Event::DudBombTick {
                        x: bx,
                        y: by,
                        seconds_left: (bomb.fuse_ticks + 24) / 25 - 1,
                    });
                }
                if bomb.fuse_ticks <= 0 {
                    explode = true;
                }
            } else if unit_touch {
                bomb.fuse_started = true;
                bomb.fuse_ticks = combat::DUD_FUSE_TICKS;
                let (bx, by) = bomb.body.center();
                events.push(Event::DudBombTick {
                    x: bx,
                    y: by,
                    seconds_left: 2,
                });
            }
            if !explode {
                bomb.spin += 0.1;
                bomb.body.rotation = bomb.spin;
                let fall = bomb.speed * self.scale;
                if physics::move_vertical_aggressive(&self.terrain, &mut bomb.body, fall, true) == 1
                {
                    // Below-screen exit (`bvm.c()` case 1): gone for good.
                    bomb.removed = true;
                }
            }
        }
        if explode {
            self.explode_bomb(index, false, events);
        }
    }

    /// `bvm.a(boolean)` + subclass overrides.
    /// Detonate a bomb (test hook; runs inside `tick`).
    ///
    /// The `with_crater` flag is kept for call-site parity but is only the
    /// *particle palette* selector in the original (`bvm.a(boolean)`,
    /// d/bvm.java:120-131): BOTH branches run `game.c.a(x, y, radius, false)`
    /// → `bve.a(x, y, r, z)` → `bzf.a(x, y, r, 1, true)` (carve) — so the
    /// crater is dug on every bomb explosion, including the mid-air
    /// unit-touch detonation (the spec's "explodes without crater" is wrong).
    pub fn explode_bomb(&mut self, index: usize, _with_crater: bool, events: &mut Vec<Event>) {
        let (kind, cx, cy) = {
            let bomb = &self.bombs[index];
            let c = bomb.body.center();
            (bomb.kind, c.0, c.1)
        };
        let radius = combat::BOMB_RADIUS * self.scale;
        match kind {
            BombKind::Napalm => {
                // 4 fire fragments at the bomb (`bwd.a(boolean)`).
                for _ in 0..4 {
                    let (w, h) = (
                        (combat::FIRE_PATCH_SIZE * self.scale) as i32,
                        (combat::FIRE_PATCH_SIZE * self.scale) as i32,
                    );
                    self.effects.push(Effect::FirePatch {
                        body: Body::new(
                            cx - w as f32 / 2.0,
                            cy - h as f32,
                            w,
                            h,
                            Contour::BottomEdge,
                        ),
                        pursuit: 20,
                        fire_timer: 0,
                    });
                }
                events.push(Event::Explosion {
                    x: cx,
                    y: cy,
                    radius,
                    kind: ExplosionKind::Napalm,
                });
            }
            BombKind::Cluster => {
                for _ in 0..3 {
                    let angle = self.world_rng.next_float() * std::f32::consts::TAU;
                    let magnitude = (self.world_rng.next_float() * 1.5 + 3.0) * 0.7;
                    let (w, h) = (
                        (sizes::FRAGMENT.0 as f32 * self.scale * 0.7).round() as i32,
                        (sizes::FRAGMENT.1 as f32 * self.scale * 0.7).round() as i32,
                    );
                    self.effects.push(Effect::Fragment {
                        body: Body::new(cx, cy, w, h, Contour::BottomEdge),
                        vx: angle.cos() * magnitude,
                        vy: angle.sin() * magnitude,
                        bounces: 0,
                        restitution: 1.5,
                        first_contact: true,
                    });
                }
                events.push(Event::Explosion {
                    x: cx,
                    y: cy,
                    radius,
                    kind: ExplosionKind::Cluster,
                });
            }
            BombKind::Gas => {
                for _ in 0..6 {
                    let (w, h) = (
                        (combat::GAS_CLOUD_SIZE.0 * self.scale) as i32,
                        (combat::GAS_CLOUD_SIZE.1 * self.scale) as i32,
                    );
                    let lifetime = self.world_rng.next_int_bounded(250) + 650;
                    self.effects.push(Effect::GasCloud {
                        body: Body::new(
                            cx - w as f32 / 2.0,
                            cy - h as f32 + 1.0,
                            w,
                            h,
                            Contour::BottomEdge,
                        ),
                        lifetime,
                        pursuit: 20,
                        gas_timer: 0,
                    });
                }
                events.push(Event::Explosion {
                    x: cx,
                    y: cy,
                    radius,
                    kind: ExplosionKind::Gas,
                });
            }
            BombKind::Nuke => {
                // Ground/fuse detonation (`bwf.a(boolean)`, d/bwf.java:21-27):
                // remove + spawn uranium fallout only — the crater and the
                // first sound come from the fallout timeline itself
                // (`bwg.a()` at frame 1), so no separate explosion event.
                self.fallout.push(crate::entities::Fallout {
                    x: cx as i32,
                    y: cy as i32,
                    frame: 0,
                    kill_radius: (combat::NUKE_RADIUS * self.scale) as i32,
                    crater_radius: (combat::NUKE_RADIUS * self.scale) as i32,
                    rising: false,
                    rise_y: cy,
                });
            }
            BombKind::Regular => {
                events.push(Event::Explosion {
                    x: cx,
                    y: cy,
                    radius,
                    kind: ExplosionKind::Bomb,
                });
            }
        }
        // Crater + kill radius (`bvm.a(boolean)` tail): plain, napalm and
        // cluster bombs dig and kill; gas bursts spawn their clouds instead
        // (handled above; nukes hand off to the fallout timeline).
        if matches!(
            kind,
            BombKind::Regular | BombKind::Napalm | BombKind::Cluster
        ) {
            self.terrain
                .dig(cx as i32, cy as i32, radius as i32, DigOp::Carve, false);
            self.radius_kill(cx, cy, radius, events);
        }
        self.bombs[index].removed = true;
    }

    /// Center-distance radius kill (test/app hook; `Game.a(x, y, radius)`).
    /// Explosions kill enemy ground units but never the player.
    pub fn radius_kill(&mut self, cx: f32, cy: f32, radius: f32, events: &mut Vec<Event>) {
        for i in 0..self.units.len() {
            if self.units[i].dying {
                continue;
            }
            let (ux, uy) = self.units[i].body.center();
            if combat::within_radius(cx, cy, ux, uy, radius) {
                self.kill_unit(i, events);
            }
        }
    }

    fn spawn_crate(&mut self, x: f32, y: f32, events: &mut Vec<Event>) {
        let kind = combat::roll_crate_kind(&mut self.world_rng);
        let (w, h) = (
            (sizes::CRATE.0 as f32 * self.scale).round() as i32,
            (sizes::CRATE.1 as f32 * self.scale).round() as i32,
        );
        self.crates.push(Crate {
            body: Body::new(x, y, w, h, Contour::BottomLeft),
            kind,
            speed: self.difficulty.speed_ratio() * 25.0,
            landed: false,
            label_shown: false,
        });
        events.push(Event::CrateDropped { x, y });
    }

    /// `bwm.h()` (d/bwm.java:124-133) — death/drown respawn. The upgrade-loss
    /// roll (`bwm.P()`, d/bwm.java:135-165) runs FIRST, while the gun still
    /// sits at its death position, then the stats reset and the gun
    /// repositions at the screen center. `P()` strips at most one upgrade:
    /// 1/3 boots (max jumps back to 2), else 1/2 armor, else one extra rocket.
    fn reset_gun(&mut self, events: &mut Vec<Event>) {
        let loss = {
            let Some(gun) = self.gun.as_ref() else {
                return;
            };
            combat::upgrade_loss(
                &mut self.world_rng,
                gun.has_unlimited_jumps(),
                gun.piercing,
                gun.ammo,
            )
        };
        let Some(gun) = self.gun.as_mut() else {
            return;
        };
        match loss {
            UpgradeLoss::Boots => {
                gun.max_jumps = 2;
            }
            UpgradeLoss::Armor => {
                gun.piercing = false;
            }
            UpgradeLoss::Rocket => {
                gun.ammo = (gun.ammo - 1).max(1);
            }
            UpgradeLoss::None => {}
        }
        if loss != UpgradeLoss::None {
            events.push(Event::UpgradeLost { loss });
        }
        gun.body.x = self.width as f32 / 2.0 - gun.body.w as f32 / 2.0;
        gun.body.y = 0.0;
        gun.body.rotation = 0.0;
        gun.hp = combat::HP;
        gun.hit_points = combat::PLAYER_HIT_POINTS;
        gun.hurt_cooldown = 0;
        gun.blink = 100;
        gun.jumps_left = gun.max_jumps;
        gun.jump_vx = 0.0;
        gun.jump_vy = 0.0;
        gun.airborne = false;
        gun.walk_vel = 0.0;
        gun.walk_speed = 0.0;
        gun.walking_timed = false;
        gun.dying = false;
        gun.drowning = false;
        gun.anim_ticks = 0;
        gun.dig_cursor = None;
        gun.rockets_in_air = 0;
        gun.rocket_cooldown = 0;
        gun.volley_pending = 0;
        gun.volley_timer = 0;
        gun.auto_fire_timer = 0;
    }

    // ------------------------------------------------------------------
    // Effects: fire patches, gas clouds, fragments, grenades

    fn update_effects(&mut self, events: &mut Vec<Event>) {
        let count = self.effects.len();
        // Cross-entity actions deferred to after each movement scope.
        let mut dissipate: Option<(f32, f32)> = None;
        let mut grenade_blast: Option<(f32, f32)> = None;
        for i in 0..count {
            let fall_speed = 2.0 * self.difficulty.speed_ratio() * 10.0 * self.scale;
            // Pursuit target resolved before the mutable scope (`bvq.d()`).
            let pursuit_target = match &self.effects[i] {
                Effect::FirePatch { .. } => self.find_other_effect(i, true),
                Effect::GasCloud { .. } => self.find_other_effect(i, false),
                _ => None,
            };
            {
                match &mut self.effects[i] {
                    Effect::FirePatch {
                        body,
                        pursuit,
                        fire_timer,
                    } => {
                        *fire_timer += 1;
                        if *pursuit > 0 {
                            *pursuit -= 1;
                            // Cluster toward other fire patches (`bvq.d()`).
                            if let Some(target) = pursuit_target {
                                let (tx, ty) = target;
                                let (ex, ey) = body.center();
                                let dx = ex - tx;
                                let dy = ey - ty;
                                let len = (dx * dx + dy * dy).sqrt().max(0.001);
                                let jitter = self.world_rng.next_float() - 0.5;
                                let mx = dx / len * 2.0 + jitter;
                                let my = dy / len * 2.0 - jitter;
                                if physics::move_horizontal(&self.terrain, body, mx * self.scale)
                                    == 0
                                {
                                    physics::move_vertical(&self.terrain, body, -self.scale);
                                } else {
                                    physics::move_vertical(&self.terrain, body, my * self.scale);
                                }
                            }
                        } else {
                            if physics::move_vertical(&self.terrain, body, fall_speed) == 1 {
                                body.h = 0
                            }
                        }
                        // Shrink (`bwc.a()`): 1/5 chance per frame.
                        if self.world_rng.next_int_bounded(5) == 0 && body.h > 0 {
                            body.h -= 1;
                            physics::snap_up(&self.terrain, body);
                            if body.h <= 3 {
                                body.h = 0; // removal marker
                            }
                        }
                        if body.h > 0 {
                            let (ex, ey) = body.center();
                            if ex <= 0.0 || ex >= self.width as f32 || ey > self.height as f32 {
                                body.h = 0;
                            }
                        }
                    }
                    Effect::GasCloud {
                        body,
                        lifetime,
                        pursuit,
                        gas_timer,
                    } => {
                        *lifetime -= 1;
                        *gas_timer += 1;
                        if *lifetime <= 0 {
                            body.h = 0; // removal marker
                        } else {
                            if *pursuit > 0 {
                                *pursuit -= 1;
                                if let Some(target) = pursuit_target {
                                    let (tx, ty) = target;
                                    let (ex, ey) = body.center();
                                    let dx = ex - tx;
                                    let dy = ey - ty;
                                    let len = (dx * dx + dy * dy).sqrt().max(0.001);
                                    let jitter = self.world_rng.next_float() - 0.5;
                                    let mx = dx / len * 2.0 + jitter;
                                    let my = dy / len * 2.0 - jitter;
                                    if physics::move_horizontal(
                                        &self.terrain,
                                        body,
                                        mx * self.scale,
                                    ) == 0
                                    {
                                        physics::move_vertical(&self.terrain, body, -self.scale);
                                    } else {
                                        physics::move_vertical(
                                            &self.terrain,
                                            body,
                                            my * self.scale,
                                        );
                                    }
                                }
                            } else {
                                if physics::move_vertical(&self.terrain, body, fall_speed) == 1 {
                                    body.h = 0
                                }
                            }
                            if body.h > 0 {
                                let (ex, ey) = body.center();
                                if ex <= 0.0 || ex >= self.width as f32 || ey > self.height as f32 {
                                    body.h = 0;
                                }
                            }
                        }
                    }
                    Effect::Fragment {
                        body,
                        vx,
                        vy,
                        bounces,
                        restitution,
                        first_contact,
                    } => {
                        *vy += 0.15;
                        if vx.abs() < 0.15 {
                            *vx = 0.0;
                        }
                        let mut done = false;
                        match physics::move_vertical(&self.terrain, body, *vy * self.scale) {
                            0 => {
                                if *first_contact && self.world_rng.next_int_bounded(2) == 0 {
                                    let c = body.center();
                                    dissipate = Some(c);
                                    done = true;
                                } else {
                                    if vy.abs() > 0.15 && vx.abs() > 0.15 {
                                        *vy = -*vy / *restitution;
                                    }
                                    *bounces += 1;
                                }
                            }
                            1 => {
                                body.h = 0; // off-screen
                                done = true;
                            }
                            _ => {}
                        }
                        if !done {
                            match physics::move_horizontal(&self.terrain, body, *vx * self.scale) {
                                0 => {
                                    if *first_contact && self.world_rng.next_int_bounded(2) == 0 {
                                        let c = body.center();
                                        dissipate = Some(c);
                                    } else {
                                        *vx = -*vx / *restitution;
                                        *bounces += 1;
                                    }
                                }
                                1 => body.h = 0,
                                _ => {}
                            }
                        }
                        if body.h > 0 && vx.abs() > 0.15 && vy.abs() > 0.15 {
                            body.rotation += 0.2;
                        }
                    }
                    Effect::Grenade {
                        body,
                        vx,
                        vy,
                        fuse,
                        restitution,
                    } => {
                        *vy += 0.15;
                        let mut done = false;
                        match physics::move_vertical(&self.terrain, body, *vy * self.scale) {
                            0 => {
                                if vy.abs() > 0.15 && vx.abs() > 0.15 {
                                    *vy = -*vy / *restitution;
                                }
                            }
                            1 => {
                                body.h = 0;
                                done = true;
                            }
                            _ => {}
                        }
                        if !done {
                            match physics::move_horizontal(&self.terrain, body, *vx * self.scale) {
                                0 => {
                                    *vx = -*vx / *restitution;
                                }
                                1 => body.h = 0,
                                _ => {}
                            }
                        }
                        if body.h > 0 {
                            *fuse -= 1;
                            if *fuse <= 0 {
                                grenade_blast = Some(body.center());
                                body.h = 0;
                            }
                        }
                    }
                }
            }
            if let Some(at) = dissipate.take() {
                self.dissipate_fragment(at, events);
                self.effects[i].set_removed();
            }
            if let Some(at) = grenade_blast.take() {
                // Grenade blast (`bvy.e()`, d/bvy.java:38-43): 45‰ radius,
                // `Game.a(x, y, radius)` kills every ground unit whose center
                // is inside — including the thrower if the grenade comes back
                // (no shooter exemption exists in the original).
                let radius = combat::GRENADE_RADIUS * self.scale;
                events.push(Event::Explosion {
                    x: at.0,
                    y: at.1,
                    radius,
                    kind: ExplosionKind::Grenade,
                });
                self.radius_kill(at.0, at.1, radius, events);
            }
            // Touch effects for the still-live effect. Grenades have none:
            // `bvy` overrides `bvv.c()` with an empty body (d/bvy.java:12-14),
            // so a grenade only ever damages through its blast (spec §8.2).
            if !matches!(self.effects[i], Effect::Grenade { .. }) {
                let body_copy = self.effects[i].touch_body();
                if let Some(body) = body_copy {
                    let kills = !matches!(self.effects[i], Effect::GasCloud { .. });
                    self.effect_body_touch(&body, kills, events);
                }
            }
        }
        self.effects.retain(|e| !e.is_removed());
    }

    fn find_other_effect(&self, index: usize, fire: bool) -> Option<(f32, f32)> {
        for (i, e) in self.effects.iter().enumerate() {
            if i == index {
                continue;
            }
            let same_kind = matches!(e, Effect::FirePatch { .. }) == fire;
            if !same_kind {
                continue;
            }
            let (other_x, other_y) = match e {
                Effect::FirePatch { body, .. } | Effect::GasCloud { body, .. } => body.center(),
                _ => continue,
            };
            let (my_x, my_y) = match &self.effects[index] {
                Effect::FirePatch { body, .. } | Effect::GasCloud { body, .. } => body.center(),
                _ => continue,
            };
            let dx = my_x - other_x;
            let dy = my_y - other_y;
            if dx * dx + dy * dy < (50.0 * self.scale).powi(2) {
                return Some((other_x, other_y));
            }
        }
        None
    }

    /// Touch resolution for fire patches / fragments (kill) and gas clouds
    /// (poison) — `bwc/bvv.a(bwt)` and `bvx.a(bwt)` → `bwt.g()`/`bwt.N()`.
    fn effect_body_touch(&mut self, body: &Body, kills: bool, events: &mut Vec<Event>) {
        for i in 0..self.units.len() {
            if !self.units[i].dying && body.intersects(&self.units[i].body) {
                if kills {
                    self.kill_unit(i, events);
                } else {
                    self.units[i].poisoned = true;
                }
            }
        }
        let touches_gun = self
            .gun
            .as_ref()
            .filter(|g| !g.dying && !g.drowning)
            .map(|g| body.intersects(&g.body))
            .unwrap_or(false);
        if touches_gun && !kills {
            // Fire patches are explosions and cannot hurt the player; only
            // toxic gas still lands a hit.
            self.poison_gun(events);
        }
    }
    fn dissipate_fragment(&mut self, at: (f32, f32), events: &mut Vec<Event>) {
        let radius = (combat::FRAGMENT_RADIUS * self.scale) as i32;
        self.terrain
            .dig(at.0 as i32, at.1 as i32, radius / 2, DigOp::Carve, false);
        self.radius_kill(at.0, at.1, radius as f32, events);
        events.push(Event::Explosion {
            x: at.0,
            y: at.1,
            radius: radius as f32,
            kind: ExplosionKind::Fragment,
        });
    }

    // ------------------------------------------------------------------
    // Projectiles

    /// Mark projectile `index` for removal and return player rocket ammo slot
    /// (`bwq.b(boolean)` → `launcher.h()`). Idempotent if already removed.
    fn remove_projectile(&mut self, index: usize) {
        let Some(p) = self.projectiles.get_mut(index) else {
            return;
        };
        if p.body.h == 0 {
            return;
        }
        let is_player_rocket = matches!(p.kind, ProjectileKind::PlayerRocket { .. });
        p.body.h = 0;
        if is_player_rocket {
            if let Some(gun) = self.gun.as_mut() {
                gun.rockets_in_air = (gun.rockets_in_air - 1).max(0);
            }
        }
    }

    fn update_projectiles(&mut self, events: &mut Vec<Event>) {
        let count = self.projectiles.len();
        for i in 0..count {
            // Movement (vertical then horizontal, like `bwo.d()`).
            let mut impact = false;
            let mut gone = false;
            {
                let Some(p) = self.projectiles.get_mut(i) else {
                    continue;
                };
                if p.body.h == 0 {
                    continue; // removal marker
                }
                let rv = physics::move_vertical(&self.terrain, &mut p.body, p.vy);
                let rh = if rv == 0 {
                    impact = true;
                    2
                } else if rv == 1 {
                    let (px, py) = p.body.center();
                    let far_out = px < -50.0
                        || px > self.width as f32 + 50.0
                        || p.body.y > self.height as f32
                        || py < -50.0
                        || (py < 0.0 && !matches!(p.kind, ProjectileKind::PlayerRocket { .. }));
                    if !matches!(p.kind, ProjectileKind::PlayerRocket { .. }) || far_out {
                        gone = true;
                    }
                    2
                } else {
                    let rh = physics::move_horizontal(&self.terrain, &mut p.body, p.vx);
                    if rh == 0 {
                        impact = true;
                    } else if rh == 1 {
                        let (px, py) = p.body.center();
                        let far_out = px < -50.0
                            || px > self.width as f32 + 50.0
                            || py < -50.0
                            || p.body.y > self.height as f32;
                        if !matches!(p.kind, ProjectileKind::PlayerRocket { .. }) || far_out {
                            gone = true;
                        }
                    }
                    2
                };
                let _ = rh;
            }
            if gone {
                self.remove_projectile(i);
                continue;
            }
            if impact {
                self.explode_projectile(i, events);
                continue;
            }
            // Collision checks (no mutable borrow held).
            let (
                kind,
                _piercing,
                intersects_plane,
                plane_index,
                hit_unit,
                unit_index,
                hit_chute,
                chute_index,
                hit_bomb,
                bomb_index,
            ) = {
                let p = &self.projectiles[i];
                let mut ints_plane = false;
                let mut pi_hit = usize::MAX;
                let mut ints_unit = false;
                let mut ui_hit = usize::MAX;
                let mut ints_chute = false;
                let mut ci_hit = usize::MAX;
                let mut ints_bomb = false;
                let mut bi_hit = usize::MAX;
                match p.kind {
                    ProjectileKind::PlayerRocket { piercing } => {
                        for (pi, plane) in self.planes.iter().enumerate() {
                            if plane.crash_spin == f32::NEG_INFINITY {
                                continue;
                            }
                            if p.body.intersects(&plane.body) {
                                ints_plane = true;
                                pi_hit = pi;
                                break;
                            }
                        }
                        if !ints_plane {
                            for (ui, unit) in self.units.iter().enumerate() {
                                if !unit.dying && p.body.intersects(&unit.body) {
                                    ints_unit = true;
                                    ui_hit = ui;
                                    break;
                                }
                            }
                        }
                        if !ints_plane && !ints_unit {
                            for (ui, unit) in self.units.iter().enumerate() {
                                if !unit.dying {
                                    if let Some(chute) = unit.parachute.as_ref() {
                                        if p.body.intersects(&chute.body) {
                                            ints_chute = true;
                                            ci_hit = ui;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        if !ints_plane && !ints_unit && !ints_chute {
                            for (bi, bomb) in self.bombs.iter().enumerate() {
                                if bomb.removed {
                                    continue;
                                }
                                if p.body.intersects(&bomb.body) {
                                    ints_bomb = true;
                                    bi_hit = bi;
                                    break;
                                }
                            }
                        }
                        (
                            p.kind, piercing, ints_plane, pi_hit, ints_unit, ui_hit, ints_chute,
                            ci_hit, ints_bomb, bi_hit,
                        )
                    }
                    ProjectileKind::PlayerBullet => {
                        // Auto-flak targets enemy ground units in every state
                        // (descending or already landed).
                        for (ui, unit) in self.units.iter().enumerate() {
                            if unit.dying || unit.drowning {
                                continue;
                            }
                            if p.body.intersects(&unit.body) {
                                ints_unit = true;
                                ui_hit = ui;
                                break;
                            }
                        }
                        (
                            p.kind, false, ints_plane, pi_hit, ints_unit, ui_hit, ints_chute,
                            ci_hit, ints_bomb, bi_hit,
                        )
                    }
                    ProjectileKind::ChopperRocket | ProjectileKind::ChopperBullet => {
                        // `bvo.d()` / `bwr.d()` (`Game.j(bwh)`): the first
                        // colliding ground unit dies — except the paragun's
                        // own shooter (`bvo.b`, d/bvo.java:31-40 skips
                        // `bwtVarJ == this.b`). Plane-fired projectiles carry
                        // no unit owner and spare nobody.
                        for (ui, unit) in self.units.iter().enumerate() {
                            if unit.dying || p.shooter == Some(ProjectileShooter::Unit(ui)) {
                                continue;
                            }
                            if p.body.intersects(&unit.body) {
                                ints_unit = true;
                                ui_hit = ui;
                                break;
                            }
                        }
                        (
                            p.kind, false, ints_plane, pi_hit, ints_unit, ui_hit, ints_chute,
                            ci_hit, ints_bomb, bi_hit,
                        )
                    }
                }
            };
            match kind {
                ProjectileKind::PlayerRocket { piercing } => {
                    if intersects_plane {
                        self.bullet_hits_plane(plane_index, events);
                        if !piercing {
                            self.remove_projectile(i);
                            continue;
                        }
                    }
                    if hit_unit {
                        self.kill_unit(unit_index, events);
                        if !piercing {
                            self.remove_projectile(i);
                            continue;
                        }
                    }
                    if hit_chute {
                        self.units[chute_index].parachute = None;
                        if !piercing {
                            self.remove_projectile(i);
                            continue;
                        }
                    }
                    if hit_bomb {
                        if self.bombs[bomb_index].dud {
                            self.explode_bomb(bomb_index, false, events);
                        } else if matches!(self.bombs[bomb_index].kind, BombKind::Gas) {
                            // Gas bombs dissipate (`bvw.a()`).
                            let (gx, gy) = self.bombs[bomb_index].body.center();
                            events.push(Event::Explosion {
                                x: gx,
                                y: gy,
                                radius: 20.0 * self.scale,
                                kind: ExplosionKind::Gas,
                            });
                            self.bombs[bomb_index].removed = true;
                        } else if matches!(self.bombs[bomb_index].kind, BombKind::Nuke) {
                            // Air burst → disarm, ALWAYS (`bwf.a()`,
                            // d/bwf.java:33: `bvh.a(1) == 0` is nextInt(1) and
                            // therefore always true — the spec's 50% guess was
                            // wrong).
                            let (nx, ny) = self.bombs[bomb_index].body.center();
                            self.bombs[bomb_index].disarmed = true;
                            self.bombs[bomb_index].dud = true;
                            events.push(Event::NukeDisarmed { x: nx, y: ny });
                            self.one_time_text(TXT_DISARMED, nx, ny, 12, events);
                        } else {
                            // Live bombs silently vanish (`bwp/bwd/bvr.a()`).
                            self.bombs[bomb_index].removed = true;
                        }
                        if !piercing {
                            self.remove_projectile(i);
                            continue;
                        }
                    }
                }
                ProjectileKind::PlayerBullet => {
                    if hit_unit {
                        // Three auto-flak hits kill a paratrooper.
                        self.damage_unit(unit_index, combat::AUTO_BULLET_DAMAGE, events);
                        self.remove_projectile(i);
                    }
                }
                ProjectileKind::ChopperRocket | ProjectileKind::ChopperBullet => {
                    if hit_unit {
                        self.kill_unit(unit_index, events);
                        self.remove_projectile(i);
                        continue;
                    }
                    let touches_gun = self
                        .gun
                        .as_ref()
                        .filter(|g| !g.dying && !g.drowning)
                        .map(|g| self.projectiles[i].body.intersects(&g.body))
                        .unwrap_or(false);
                    if touches_gun {
                        self.damage_gun(1, events);
                        self.remove_projectile(i);
                    }
                }
            }
        }
        self.projectiles.retain(|p| p.body.h != 0);
    }

    /// `bwo.a()` — projectile explosion on terrain.
    fn explode_projectile(&mut self, index: usize, events: &mut Vec<Event>) {
        let (kind, ix, iy, radius) = {
            let p = &self.projectiles[index];
            let pts = p.body.contour_points();
            (p.kind, pts[0].0, pts[0].1, p.radius as f32)
        };
        match kind {
            ProjectileKind::PlayerRocket { .. } => {
                // Chain-detonate one dud bomb within radius (`bwq.a()`).
                if let Some(bi) = self.bomb_within(ix, iy, radius) {
                    if self.bombs[bi].dud {
                        self.explode_bomb(bi, false, events);
                    }
                }
                self.terrain
                    .dig(ix as i32, iy as i32, radius as i32, DigOp::Carve, false);
                events.push(Event::Explosion {
                    x: ix,
                    y: iy,
                    radius,
                    kind: ExplosionKind::Rocket,
                });
            }
            ProjectileKind::PlayerBullet => {
                // Tracer dissipates on terrain without a crater or blast.
            }
            ProjectileKind::ChopperRocket => {
                self.terrain
                    .dig(ix as i32, iy as i32, radius as i32, DigOp::Carve, false);
                events.push(Event::Explosion {
                    x: ix,
                    y: iy,
                    radius,
                    kind: ExplosionKind::BulletGround,
                });
            }
            ProjectileKind::ChopperBullet => {
                events.push(Event::Explosion {
                    x: ix,
                    y: iy,
                    radius,
                    kind: ExplosionKind::BulletGround,
                });
            }
        }
        self.remove_projectile(index);
    }

    fn bomb_within(&self, x: f32, y: f32, radius: f32) -> Option<usize> {
        for (i, b) in self.bombs.iter().enumerate() {
            if b.removed {
                continue;
            }
            let (bx, by) = b.body.center();
            if combat::within_radius(x, y, bx, by, radius) {
                return Some(i);
            }
        }
        None
    }

    // ------------------------------------------------------------------
    // Crates

    fn update_crates(&mut self, events: &mut Vec<Event>) {
        for i in 0..self.crates.len() {
            if self.crates[i].body.h == 0 {
                continue;
            }
            {
                let speed = self.crates[i].speed * self.scale;
                let r = physics::move_vertical(&self.terrain, &mut self.crates[i].body, speed);
                if r == 1 && self.crates[i].body.y >= self.terrain.height as f32 {
                    self.crates[i].body.h = 0;
                    continue;
                }
                if r == 0 && !self.crates[i].landed {
                    // Rested on the terrain: announce the gift name.
                    self.crates[i].landed = true;
                    if !self.crates[i].label_shown {
                        self.crates[i].label_shown = true;
                        let (cx, cy) = self.crates[i].body.center();
                        let kind = self.crates[i].kind;
                        events.push(Event::CrateLanded { x: cx, y: cy, kind });
                    }
                }
            }
            // A falling gift box smashes through any aircraft it touches.
            if !self.crates[i].landed {
                let hit_plane = self.planes.iter().position(|p| {
                    p.crash_spin != f32::NEG_INFINITY
                        && !p.crashing
                        && p.body.intersects(&self.crates[i].body)
                });
                if let Some(pi) = hit_plane {
                    self.destroy_plane_fireball(pi, events);
                }
            }
            // Crates wait for a live gun to pick them up.
            let pickup = self
                .gun
                .as_ref()
                .filter(|g| !g.dying && !g.drowning)
                .map(|g| g.body.intersects(&self.crates[i].body))
                .unwrap_or(false);
            if !pickup {
                continue;
            }
            let kind = self.crates[i].kind;
            let (cx, cy) = self.crates[i].body.center();
            let consumed = self.apply_crate_at(kind, cx, cy, events);
            if consumed {
                events.push(Event::CratePickup { x: cx, y: cy, kind });
                self.crates[i].body.h = 0;
            } else {
                events.push(Event::CrateRejected { x: cx, y: cy, kind });
            }
        }
        self.crates.retain(|c| c.body.h != 0);
    }

    /// Apply a gift crate at a world position (`bwv/bww/bwx/bwy` replaced by
    /// the Loyal Defender gift set).
    pub fn apply_crate_at(
        &mut self,
        kind: CrateKind,
        x: f32,
        y: f32,
        events: &mut Vec<Event>,
    ) -> bool {
        if self.gun.is_none() {
            return false;
        }
        match kind {
            CrateKind::ProtectionAura => {
                if let Some(gun) = self.gun.as_mut() {
                    gun.aura_ticks = combat::AURA_TICKS;
                }
                true
            }
            CrateKind::HelperBot => {
                self.spawn_helper(x, y, events);
                true
            }
        }
    }

    /// Apply a crate to the gun (test hook; runs inside `tick`).
    pub fn apply_crate(&mut self, kind: CrateKind, events: &mut Vec<Event>) -> bool {
        let (x, y) = self
            .gun
            .as_ref()
            .map(|g| g.body.center())
            .unwrap_or((0.0, 0.0));
        self.apply_crate_at(kind, x, y, events)
    }

    /// Spawn a friendly helper bot that parachutes in from above.
    fn spawn_helper(&mut self, x: f32, y: f32, events: &mut Vec<Event>) {
        let (w, h) = (
            (sizes::GUN.0 as f32 * self.scale).round() as i32,
            (sizes::GUN.1 as f32 * self.scale).round() as i32,
        );
        let body = Body::new(
            x - w as f32 / 2.0,
            (y - 280.0 * self.scale).max(0.0),
            w,
            h,
            Contour::BottomLeft,
        );
        let (pw, ph) = (
            (sizes::PARACHUTE.0 as f32 * self.scale).round() as i32,
            (sizes::PARACHUTE.1 as f32 * self.scale).round() as i32,
        );
        let parachute = Parachute {
            body: Body::new(
                body.x + w as f32 / 2.0 - pw as f32 / 2.0,
                body.y - ph as f32,
                pw,
                ph,
                Contour::BottomLeft,
            ),
            drift: 0.0,
        };
        let (hx, hy) = body.center();
        self.helpers.push(crate::entities::HelperBot {
            body,
            parachute: Some(parachute),
            landed: false,
            fire_timer: combat::HELPER_FIRE_INTERVAL,
            life_ticks: combat::HELPER_LIFETIME_TICKS,
            removed: false,
        });
        events.push(Event::HelperSpawned { x: hx, y: hy });
    }

    /// Advance helper bots: parachute down, follow the gun, fire at aircraft.
    fn update_helpers(&mut self, events: &mut Vec<Event>) {
        let count = self.helpers.len();
        let gun_x = self.nearest_gun_x();
        let plane_target = self.nearest_plane_target();
        for i in 0..count {
            let mut shot: Option<(f32, f32, f32, f32)> = None;
            let mut expired = false;
            {
                let Some(bot) = self.helpers.get_mut(i) else {
                    continue;
                };
                if bot.removed {
                    continue;
                }
                bot.life_ticks -= 1;
                if bot.life_ticks <= 0 {
                    bot.removed = true;
                    let (bx, by) = bot.body.center();
                    expired = true;
                    let _ = (bx, by);
                }
                if let Some(parachute) = bot.parachute.as_mut() {
                    let fall = 1.6 * self.scale;
                    let r = physics::move_vertical(&self.terrain, &mut bot.body, fall);
                    if r == 0 {
                        bot.parachute = None;
                        bot.landed = true;
                        physics::snap_up(&self.terrain, &mut bot.body);
                    } else {
                        parachute.body.y = bot.body.y - parachute.body.h as f32;
                        parachute.body.x =
                            bot.body.x + bot.body.w as f32 / 2.0 - parachute.body.w as f32 / 2.0;
                        if r == 1 {
                            bot.removed = true;
                        }
                    }
                } else if bot.landed {
                    // Walk toward the gun, keeping a small stand-off distance.
                    if let Some(gx) = gun_x {
                        let (bx, _) = bot.body.center();
                        let dx = gx - bx;
                        if dx.abs() > 20.0 * self.scale {
                            let dir = if dx < 0.0 { -1.0 } else { 1.0 };
                            physics::move_walking(
                                &self.terrain,
                                &mut bot.body,
                                dir * combat::HELPER_SPEED * self.scale,
                                combat::SURFACE_SEARCH_DEPTH,
                            );
                        }
                    }
                    if bot.fire_timer > 0 {
                        bot.fire_timer -= 1;
                    }
                    if bot.fire_timer == 0 {
                        if let Some((tx, ty)) = plane_target {
                            let (bx, by) = bot.body.center();
                            shot = Some((bx, by - bot.body.h as f32 * 0.75, tx, ty));
                            bot.fire_timer = combat::HELPER_FIRE_INTERVAL;
                        } else {
                            bot.fire_timer = 10;
                        }
                    }
                }
            }
            if expired {
                let (bx, by) = self.helpers[i].body.center();
                events.push(Event::HelperExpired { x: bx, y: by });
            }
            if let Some((sx, sy, tx, ty)) = shot {
                self.spawn_player_rocket(sx, sy, tx, ty, false, events);
                events.push(Event::HelperFired { x: sx, y: sy });
            }
        }
        self.helpers.retain(|h| !h.removed);
    }

    fn nearest_plane_target(&self) -> Option<(f32, f32)> {
        self.planes
            .iter()
            .filter(|p| p.crash_spin != f32::NEG_INFINITY && !p.crashing)
            .map(|p| p.body.center())
            .min_by(|a, b| {
                let ca = (a.0 - self.width as f32 / 2.0).abs();
                let cb = (b.0 - self.width as f32 / 2.0).abs();
                ca.partial_cmp(&cb).unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    // ------------------------------------------------------------------
    // Fallout (`bwg`)

    /// Advance the fallout timeline (test hook; runs inside `tick`).
    pub fn update_fallout(&mut self, events: &mut Vec<Event>) {
        let count = self.fallout.len();
        for i in 0..count {
            let (mut phase1, mut phase2, mut phase3, mut phase4, mut done, mut kill_at) =
                (false, false, false, false, false, None);
            {
                let f = &mut self.fallout[i];
                f.frame += 1;
                if f.frame == 1 {
                    phase1 = true;
                }
                if f.frame == 50 {
                    phase2 = true;
                }
                if f.frame == 60 {
                    phase3 = true;
                }
                if f.frame == 70 {
                    phase4 = true;
                }
                if f.frame == 180 {
                    f.kill_radius = -1; // removal marker
                    done = true;
                }
                if f.rising {
                    f.rise_y -= 1.2 * self.scale;
                }
                if !done && f.kill_radius > 0 {
                    kill_at = Some((f.x as f32, f.y as f32, f.kill_radius as f32));
                }
            }
            let (fx, fy, crater_radius) = (
                self.fallout[i].x,
                self.fallout[i].y,
                self.fallout[i].crater_radius,
            );
            if phase1 {
                self.terrain.dig(fx, fy, crater_radius, DigOp::Carve, false);
                events.push(Event::FalloutPhase1 { x: fx, y: fy });
            }
            if phase2 {
                // 4 fire fragments + scorch 1.8·r (`bwg.c()`).
                let (w, h) = (
                    (combat::FIRE_PATCH_SIZE * self.scale) as i32,
                    (combat::FIRE_PATCH_SIZE * self.scale) as i32,
                );
                for _ in 0..4 {
                    self.effects.push(Effect::FirePatch {
                        body: Body::new(
                            fx as f32 - w as f32 / 2.0,
                            (fy + crater_radius) as f32 - h as f32,
                            w,
                            h,
                            Contour::BottomEdge,
                        ),
                        pursuit: 20,
                        fire_timer: 0,
                    });
                }
                let p = (crater_radius as f32 * 1.8) as i32;
                self.terrain.dig(fx, fy, p, DigOp::Scorch, false);
                self.fallout[i].kill_radius = p;
                self.fallout[i].rising = true;
                events.push(Event::FalloutPhase2 { x: fx, y: fy });
                self.one_time_text(TXT_URANIUM, fx as f32, fy as f32, 12, events);
            }
            if phase3 {
                let m = (crater_radius as f32 * 1.9) as i32;
                self.terrain.dig(fx, fy, m, DigOp::Scorch, false);
                self.fallout[i].kill_radius = m;
            }
            if phase4 {
                let n = crater_radius * 2;
                self.terrain.dig(fx, fy, n, DigOp::Scorch, false);
                self.fallout[i].kill_radius = n;
            }
            if done {
                continue;
            }
            // Kills every ground unit inside the radius, every frame.
            if let Some((kx, ky, kr)) = kill_at {
                self.radius_kill(kx, ky, kr, events);
            }
        }
        self.fallout.retain(|f| f.kill_radius != -1);
    }

    // ------------------------------------------------------------------
    // Texts

    fn update_texts(&mut self, events: &mut Vec<Event>) {
        // `bwa` (d/bwa.java:18-36): speed multiplier `v = e()·10`, step `c = −1`
        // applied each frame through the aggressive vertical move
        // `a(this.c, true)` → `u += v·c·d()` — the rise is `ratio·10·scale`
        // px/frame (difficulty-dependent), NOT the flat 1 px/frame the spec
        // claims. Lifetime 100 frames.
        for t in &mut self.texts {
            t.y -= 1.0 * self.difficulty.speed_ratio() * 10.0 * self.scale;
            t.ticks -= 1;
        }
        let _ = events;
        self.texts.retain(|t| t.ticks > 0);
    }

    // ------------------------------------------------------------------
    // Death sweep

    fn sweep_dead(&mut self) {
        // Units: 30-frame death animation then removal; freefall deaths and
        // off-screen removals are instant.
        for unit in &mut self.units {
            if unit.dying {
                unit.anim_ticks += 1;
                if unit.anim_ticks >= combat::DEATH_ANIM_FRAMES {
                    unit.anim_ticks = combat::DEATH_ANIM_FRAMES + 1; // done
                }
            }
        }
        self.units
            .retain(|u| !(u.dying && u.anim_ticks > combat::DEATH_ANIM_FRAMES));
        self.planes.retain(|p| p.crash_spin != f32::NEG_INFINITY);
    }
}

/// Mark a unit dead without emitting the event (borrow-free helper).
fn kill_unit_mark(unit: &mut Unit) {
    unit.dying = true;
    unit.anim_ticks = 0;
    unit.dead_anim = 100;
    unit.parachute = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_state(seed: i64) -> GameState {
        GameState::new(480, 320, Difficulty::Easy, seed)
    }

    #[test]
    fn start_game_spawns_gun_and_wave() {
        let mut st = small_state(1);
        let mut events = Vec::new();
        st.start_game(Difficulty::Easy, 1, &mut events);
        assert!(st.gun.is_some());
        assert_eq!(
            st.lives,
            combat::START_LIVES,
            "five lives, including current"
        );
        assert_eq!(st.wave.wave, 1);
        assert!(!st.planes.is_empty(), "wave 1 spawns planes");
        assert!(events
            .iter()
            .any(|e| matches!(e, Event::WaveStart { wave: 1 })));
    }

    #[test]
    fn aircraft_survives_two_hits_and_dies_on_the_third() {
        let mut st = small_state(21);
        let mut events = Vec::new();
        let spawn = crate::waves::PlaneSpawn {
            kind: PlaneKind::Bomber,
            x: 180,
            y: 90,
            stars: Default::default(),
            supply: false,
        };
        st.spawn_plane(&spawn, &mut events);
        assert_eq!(st.planes.len(), 1);
        assert_eq!(st.planes[0].hit_points, combat::PLANE_HIT_POINTS);

        st.damage_plane(0, &mut events);
        assert_eq!(st.planes[0].hit_points, 2);
        assert!(!st.planes[0].crashing, "two hits left on the hull");
        st.damage_plane(0, &mut events);
        assert_eq!(st.planes[0].hit_points, 1);
        assert!(!st.planes[0].crashing, "one hit left on the hull");
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::PlaneHit { .. }))
                .count(),
            2
        );

        st.damage_plane(0, &mut events);
        assert_eq!(st.planes[0].hit_points, 0);
        assert!(
            st.planes[0].crashing || st.planes[0].crash_spin == f32::NEG_INFINITY,
            "third hit downs the aircraft"
        );
    }

    #[test]
    fn tick_is_deterministic() {
        let mut a = small_state(2);
        let mut b = small_state(2);
        let mut evs = Vec::new();
        a.start_game(Difficulty::Hard, 2, &mut evs);
        b.start_game(Difficulty::Hard, 2, &mut evs);
        let mut ea = Vec::new();
        let mut eb = Vec::new();
        for _ in 0..200 {
            a.tick(&[], &mut ea);
            b.tick(&[], &mut eb);
        }
        assert_eq!(a.wave.wave, b.wave.wave);
        assert_eq!(a.planes.len(), b.planes.len());
        assert_eq!(ea.len(), eb.len());
    }

    #[test]
    fn gun_dies_after_three_deaths_without_capture() {
        let mut st = small_state(3);
        let mut evs = Vec::new();
        st.start_game(Difficulty::Easy, 3, &mut evs);
        // Five lives: force five deaths; 80 ticks per death cover the 30-frame
        // death animation and the 40-frame game-over delay.
        for _ in 0..5 {
            if let Some(gun) = st.gun.as_mut() {
                gun.dying = true;
                gun.anim_ticks = 0;
            }
            for _ in 0..80 {
                st.tick(&[], &mut evs);
            }
        }
        assert!(st.gun.is_none(), "no lives left");
        assert_eq!(st.state, State::GameOver);
        assert_eq!(st.score(), 0);
    }

    #[test]
    fn classic_difficulty_bottomless() {
        let mut st = GameState::new(480, 320, Difficulty::Classic, 4);
        assert!(!st.terrain.bottomless());
        let mut evs = Vec::new();
        st.start_game(Difficulty::Classic, 4, &mut evs);
        assert!(st.terrain.bottomless());
    }

    #[test]
    fn dig_carves_terrain() {
        let mut st = small_state(5);
        let mut evs = Vec::new();
        st.start_game(Difficulty::Easy, 5, &mut evs);
        // Let the gun fall onto the terrain before digging.
        for _ in 0..60 {
            st.tick(&[], &mut evs);
        }
        let (gx, gy) = st.gun.as_ref().unwrap().body.center();
        let mut evs = Vec::new();
        st.handle_input(&Input::DigStart { x: gx, y: gy + 8.0 }, &mut evs);
        for i in 1..30 {
            st.handle_input(
                &Input::DigMove {
                    x: gx + i as f32,
                    y: gy + 8.0 + i as f32 * 0.5,
                },
                &mut evs,
            );
        }
        st.handle_input(&Input::DigEnd, &mut evs);
        assert!(evs.iter().any(|e| matches!(e, Event::DigSound)));
        // Some terrain was carved near the dig path.
        let carved = (0..30).any(|i| st.terrain.is_air(gx as i32 + i, gy as i32 + 8 + i / 2));
        assert!(carved, "dig path carved into terrain");
    }
}
