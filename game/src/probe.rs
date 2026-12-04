//! Self-describing UI probe (`uiprobe.json`) for CI smoke automation and
//! on-device debugging.
//!
//! After the first rendered frame, and whenever the screen or logical viewport
//! changes, the app atomically writes a small JSON document into the same
//! app-private data directory as `save.json` (see [`crate::persist`]):
//!
//! ```json
//! {"screen":"welcome","widgets":{"play":{"x":226.5,"y":180.0,"w":46.5,"h":46.5},"settings":{"x":413.5,"y":180.0,"w":46.5,"h":46.5}},"screen_w":640.0,"screen_h":360.0}
//! ```
//!
//! Coordinates are **device** pixels as macroquad reports them on Android
//! (`dpi_scale == 1.0`); the CI smoke script taps them raw. `x` and `y` are
//! the widget CENTER; `w` and `h` are its extent. Rects come from the same
//! [`crate::layout`] helpers the screens draw
//! with, so they cannot silently drift from the rendered UI.
//!
//! Writes use a temp file plus rename, so readers never observe a partial
//! document. Every I/O error is intentionally ignored: this file is
//! diagnostics and must never affect gameplay.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::persist;
use crate::ui::Button;

/// File name inside [`persist::data_dir()`].
pub const PROBE_FILENAME: &str = "uiprobe.json";

/// One interactive widget in logical screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WidgetRect {
    /// Center X in logical screen pixels (serialized as `x`).
    #[serde(rename = "x")]
    pub cx: f32,
    /// Center Y in logical screen pixels (serialized as `y`).
    #[serde(rename = "y")]
    pub cy: f32,
    /// Hit/visual width in logical pixels.
    pub w: f32,
    /// Hit/visual height in logical pixels.
    pub h: f32,
}

impl WidgetRect {
    pub fn new(cx: f32, cy: f32, w: f32, h: f32) -> Self {
        Self { cx, cy, w, h }
    }

    /// Center + drawn size of a bitmap [`Button`] (its padded hit box is never
    /// smaller, so the center is always tappable).
    pub fn from_button(button: &Button) -> Self {
        Self::new(button.cx, button.cy, button.size, button.size)
    }

    /// Center + size of a top-left based rect.
    pub fn from_rect(rect: macroquad::prelude::Rect) -> Self {
        let c = rect.center();
        Self::new(c.x, c.y, rect.w, rect.h)
    }

    /// One decimal is plenty for input coordinates and keeps the file readable.
    fn rounded(self) -> Self {
        Self {
            cx: round1(self.cx),
            cy: round1(self.cy),
            w: round1(self.w),
            h: round1(self.h),
        }
    }
}

fn round1(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

/// Gameplay snapshot published beside the widget rects. CI asserts that a
/// scripted fire tap increments `shots_fired` and that `tick` advances, so a
/// green smoke run can no longer be produced by an animated menu alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GameStateProbe {
    pub shots_fired: u64,
    pub score: i32,
    pub wave: i32,
    pub planes: usize,
    pub projectiles: usize,
    pub tick: u64,
    pub paused: bool,
}

#[derive(Serialize)]
struct ProbeDoc<'a> {
    screen: &'a str,
    widgets: BTreeMap<&'a str, WidgetRect>,
    screen_w: f32,
    screen_h: f32,
    /// Gameplay state captured for CI verification.
    shots_fired: u64,
    score: i32,
    wave: i32,
    planes: usize,
    projectiles: usize,
    tick: u64,
    paused: bool,
}

/// Write-on-change probe publisher. Cheap to call every frame: an unchanged
/// screen and viewport return before allocating or touching the filesystem.
#[derive(Debug, Default)]
pub struct Probe {
    dir: Option<PathBuf>,
    last_screen: Option<&'static str>,
    last_size: (u32, u32),
    last_game: Option<GameStateProbe>,
    /// Backoff after a failed resolve/write so a read-only filesystem is not
    /// hammered every frame.
    retry_after: Option<Instant>,
}

impl Probe {
    /// Publish the current screen and its widget rects. `sw`/`sh` are the
    /// logical screen dimensions used by the draw code.
    pub fn update(
        &mut self,
        screen: &'static str,
        sw: f32,
        sh: f32,
        widgets: &[(&'static str, WidgetRect)],
        game: GameStateProbe,
    ) {
        let size = (sw.round() as u32, sh.round() as u32);
        // `tick` changes every simulation step; writing the file 25x/second is
        // pointless flash I/O. Publish when anything the smoke test consumes
        // changes, and let `tick` ride along with those writes.
        let game_changed = match self.last_game {
            None => true,
            Some(prev) => {
                prev.shots_fired != game.shots_fired
                    || prev.score != game.score
                    || prev.wave != game.wave
                    || prev.planes != game.planes
                    || prev.projectiles != game.projectiles
                    || prev.paused != game.paused
            }
        };
        if self.last_screen == Some(screen) && self.last_size == size && !game_changed {
            return;
        }
        if self.retry_after.is_some_and(|t| Instant::now() < t) {
            return;
        }
        if self.dir.is_none() {
            self.dir = persist::data_dir();
        }
        let Some(dir) = self.dir.as_deref() else {
            self.retry_after = Some(Instant::now() + Duration::from_secs(1));
            return;
        };

        let doc = ProbeDoc {
            screen,
            widgets: widgets
                .iter()
                .map(|(name, rect)| (*name, rect.rounded()))
                .collect(),
            screen_w: round1(sw),
            screen_h: round1(sh),
            shots_fired: game.shots_fired,
            score: game.score,
            wave: game.wave,
            planes: game.planes,
            projectiles: game.projectiles,
            tick: game.tick,
            paused: game.paused,
        };
        let Ok(bytes) = serde_json::to_vec(&doc) else {
            return;
        };
        if write_atomic(dir, &bytes).is_ok() {
            self.last_screen = Some(screen);
            self.last_size = size;
            self.last_game = Some(game);
            self.retry_after = None;
        } else {
            self.retry_after = Some(Instant::now() + Duration::from_secs(1));
        }
    }
}

/// Temp file + rename. On platforms where `rename` cannot replace an existing
/// destination (Windows), fall back to remove + rename. Failures are surfaced
/// to the caller only so it can retry later; they are never propagated.
fn write_atomic(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let dst = dir.join(PROBE_FILENAME);
    let tmp = dir.join(format!(".{PROBE_FILENAME}.tmp"));
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, &dst) {
        Ok(()) => Ok(()),
        Err(first_error) => {
            // Windows refuses to replace an existing file with rename(2).
            match std::fs::remove_file(&dst) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(first_error);
                }
            }
            let result = std::fs::rename(&tmp, &dst);
            if result.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_document_has_the_documented_schema() {
        let mut widgets = BTreeMap::new();
        widgets.insert(
            "play",
            WidgetRect::new(226.535, 180.0, 46.5, 46.5).rounded(),
        );
        widgets.insert(
            "settings",
            WidgetRect::new(413.465, 180.0, 46.5, 46.5).rounded(),
        );
        let doc = ProbeDoc {
            screen: "welcome",
            widgets,
            screen_w: round1(640.0),
            screen_h: round1(360.0),
            shots_fired: 0,
            score: 0,
            wave: 0,
            planes: 0,
            projectiles: 0,
            tick: 0,
            paused: false,
        };
        let json = serde_json::to_string(&doc).expect("probe document serializes");
        assert_eq!(
            json,
            r#"{"screen":"welcome","widgets":{"play":{"x":226.5,"y":180.0,"w":46.5,"h":46.5},"settings":{"x":413.5,"y":180.0,"w":46.5,"h":46.5}},"screen_w":640.0,"screen_h":360.0,"shots_fired":0,"score":0,"wave":0,"planes":0,"projectiles":0,"tick":0,"paused":false}"#
        );

        // Round-trip as the smoke script's json.load() would see it.
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["screen"], "welcome");
        assert_eq!(value["widgets"]["play"]["x"], 226.5);
        assert_eq!(value["widgets"]["settings"]["y"], 180.0);
        assert_eq!(value["screen_w"], 640.0);
        assert_eq!(value["screen_h"], 360.0);
    }

    #[test]
    fn empty_widget_map_serializes_as_an_object() {
        let doc = ProbeDoc {
            screen: "playing",
            widgets: BTreeMap::new(),
            screen_w: 640.0,
            screen_h: 360.0,
            shots_fired: 0,
            score: 0,
            wave: 0,
            planes: 0,
            projectiles: 0,
            tick: 0,
            paused: false,
        };
        let json = serde_json::to_string(&doc).unwrap();
        assert_eq!(
            json,
            r#"{"screen":"playing","widgets":{},"screen_w":640.0,"screen_h":360.0,"shots_fired":0,"score":0,"wave":0,"planes":0,"projectiles":0,"tick":0,"paused":false}"#
        );
    }

    #[test]
    fn atomic_write_replaces_the_previous_document() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "loyal-defender-probe-test-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        write_atomic(&dir, br#"{"screen":"welcome"}"#).unwrap();
        write_atomic(&dir, br#"{"screen":"settings"}"#).unwrap();

        let got = std::fs::read(dir.join(PROBE_FILENAME)).unwrap();
        assert_eq!(got, br#"{"screen":"settings"}"#);
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "temp file must be renamed away: {names:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
