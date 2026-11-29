//! `loyal-defender` — the macroquad app shell for **Loyal Defender**.
//!
//! This crate is presentation only: rendering, input, audio, UI screens, FX
//! juice and persistence. All gameplay mechanics live in
//! [`loyal_defender_core`] and are consumed exclusively through its public API
//! (`GameState::tick`, `Input`, `Event`, accessors).
//!
//! Module map:
//! - [`app`] — window conf, fixed-timestep driver, screen stack.
//! - [`assets`] — texture/font/sound loading and the sprite registry.
//! - [`audio`] — `Event` → SFX mapping, music slots, polyphony guard.
//! - [`fx`] — particles, shake, flashes, banners, decals, parallax clouds.
//! - [`input`] — touch/mouse/keyboard gestures distilled into core `Input`s.
//! - [`layout`] — pure screen-layout geometry shared by drawing and probes.
//! - [`persist`] — settings + local highscores (JSON).
//! - [`probe`] — `uiprobe.json` widget rects for CI smoke automation.
//! - [`render`] — world rendering incl. the diggable terrain texture.
//! - [`theme`] — shared palette.
//! - [`ui`] — screens and widgets (joystix everywhere).

pub mod app;
pub mod assets;
pub mod audio;
pub mod fx;
pub mod input;
pub mod layout;
pub mod persist;
pub mod probe;
pub mod render;
pub mod theme;
pub mod ui;

/// Entry points used by the binary target (`src/main.rs`).
pub use app::{conf, run};
