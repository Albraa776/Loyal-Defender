//! # loyal-defender-core
//!
//! Pure-logic core of **Loyal Defender** — an enhanced open-source Rust rebuild
//! of the Android game *Air Attack* (`dk.logisoft.airattackfull` v4.52), a
//! Paratrooper-style defense game. This crate is the deterministic gameplay
//! simulation only: no rendering, no audio, no I/O. The macroquad app shell
//! consumes it through the API below; sound and particle triggers arrive as an
//! event stream.
//!
//! ## API surface (app-agent quick reference)
//!
//! - [`state::GameState`] — the simulation. Build with
//!   `GameState::new(width, height, difficulty, seed)` (Welcome/menu world),
//!   start a run with `start_game(difficulty, seed, &mut events)` (fresh world,
//!   gun + wave 1, events emitted) and drive it once per frame with
//!   `tick(&inputs, &mut events)`. Re-roll the world with
//!   `generate_new_terrain(seed)`.
//! - **Fixed 25 Hz step** (40 ms): call `tick` exactly once per game frame;
//!   all constants are expressed per-tick. States: `Welcome`/`GameOver` tick
//!   at menu cadence (world static); `Playing` simulates.
//! - [`state::Input`] — distilled touch/gamepad commands: `TapFire`, `Walk`,
//!   `WalkStop`, `Jump`, `DigStart`, `DigMove`, `DigEnd`.
//! - [`state::Event`] — every sound/particle/screen trigger the original had:
//!   `WaveStart`, `WaveComplete`, `BonusWarning`, `BonusBombs`, `RocketFired`,
//!   `ChopperFired`, `Explosion{x,y,radius,kind}`, `PlaneDestroyed`,
//!   `PlaneCrashStarted`, `PilotEjected`, `PilotCaptured`, `UnitDied`,
//!   `GunDestroyed`, `GunRespawned`, `GunDrowned`, `CrateDropped`,
//!   `CratePickup`, `CrateRejected`, `UpgradeLost`, `NukeDisarmed`,
//!   `NukeWarheadTraded`, `FalloutPhase1/2`, `DudBombTick`, `FlakDeflect`,
//!   `DigSound`, `FloatingText`, `GameOver`, `Jumped`. Map these to SFX/FX.
//! - Read accessors: `gun()`, `planes()`, `bombs()`, `units()`, `effects()`,
//!   `crates()`, `projectiles()`, `texts()`, `fallout()`, `score()`, `lives`,
//!   `state`, `terrain`.
//! - [`terrain::Terrain`] — per-pixel diggable terrain (`pixels` for
//!   rendering, `is_solid`/`is_air`/`surface_search`/`ground_below` queries,
//!   `dig(x, y, radius, op, remove_loose)` for craters, `highest_row()`).
//! - [`waves::WavePlanner`] / [`waves::WavePlan`] — exact wave budget
//!   (`(int)pow(w,1.12)`), plane/upgrade-star decisions and the bonus-wave
//!   schedule (wave 6 then +3..6, 40% nuke / 60% gas, Easy caps at 3).
//! - [`scoring`] — score = completed waves, 10 ranks, local highscores.
//! - [`difficulty::Difficulty`] — Easy/Hard/Classic speed ratios + water rules
//!   (`has_water`, `GROUND_FRACTION`, `HARD_RATIO`, `TICK_MS`).
//! - [`rng::GameRng`] — exact clone of the original's `XorShiftRandom`
//!   (xorshift32/64; `next_int_bounded` reproduces the power-of-two fold).
//!
//! ## Fidelity
//!
//! Mechanics, formulas and thresholds are ported 1:1 from the decompiled
//! sources (see `parity/README.md` for the resolved `[VERIFY]` gaps and the
//! recorded-behavior parity harness: 882 recorded Java cases, rust-anything
//! diff 882/882, gate passed, and `core/tests/parity_cases.rs` replays them
//! against this crate under `cargo test`). Determinism: all randomness flows
//! through two seeded [`GameRng`] streams (wave system + world) derived from
//! one seed. Wall-clock timers (rocket 200 ms, dud fuse 3 s, grenade 5 s) map
//! to 5/75/125 ticks at the fixed 25 Hz.

pub mod combat;
pub mod difficulty;
pub mod entities;
pub mod physics;
pub mod rng;
pub mod scoring;
pub mod state;
pub mod terrain;
pub mod waves;

pub use combat::UpgradeLoss;
pub use difficulty::Difficulty;
pub use entities::{
    Bomb, BombKind, Crate, CrateKind, Effect, Gun, Plane, ProjectileShooter, Unit, UnitKind,
};
pub use rng::GameRng;
pub use scoring::{rank_name, Highscores};
pub use state::{
    Event, ExplosionKind, GameState, Input, State, TXT_CAPTURE, TXT_PARATROOPER, TXT_PILOT,
};
pub use terrain::{DigOp, Terrain};
pub use waves::{PlaneKind, UpgradeStars, WavePlanner};
