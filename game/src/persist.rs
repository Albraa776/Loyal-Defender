//! Persistence — settings + local highscores as a single JSON document.
//!
//! Storage location, in priority order:
//! 1. `LOYAL_DEFENDER_DATA` env override (tests/CI).
//! 2. Android: the app's internal files dir
//!    `/data/user/0/<package>/files` (and the legacy `/data/data/...`
//!    spelling), where `<package>` is [`ANDROID_PACKAGE_NAME`]. The app process owns that UID, so it is
//!    writable without any permission. macroquad/miniquad expose no writable
//!    dir API, and miniquad has no `save` on Android, hence the fixed path.
//! 3. Desktop: `$HOME/.loyal-defender` (falls back to `%USERPROFILE%`).
//! 4. Last resort: `./.loyal-defender-save` next to the current directory.
//!
//! If every candidate fails (locked-down filesystem), the game keeps running
//! with in-memory state only and simply does not persist.
//!
//! # Save format (schema v2)
//!
//! The document is `save.json`. Writes are **atomic**: the new document is
//! serialized to `save.json.tmp`, the previous good `save.json` is copied to
//! `save.json.bak`, and `save.json.tmp` is renamed over `save.json`. Loading
//! reads `save.json` first, then falls back to `save.json.bak`; when both are
//! unreadable or unparseable, the offending file(s) are renamed to
//! `save.json.corrupt-<timestamp>` and defaults are returned.
//!
//! A document written by schema v1 (no `schema` field, legacy `particles`
//! bool, no per-difficulty handling) loads with no data loss: unknown fields
//! are ignored, missing fields take their serde defaults, the legacy
//! `particles` bool migrates to `particle_level` (`true -> 2`, `false -> 0`),
//! and the on-disk `schema` is upgraded to [`SAVE_SCHEMA_VERSION`] on the
//! next save.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use loyal_defender_core::scoring::HighscoreEntry;

/// The Android application id. MUST stay in sync with
/// `[package.metadata.android] package_name` in `game/Cargo.toml` (the
/// `android_package_name_matches_cargo_manifest` test below fails on drift,
/// and release.yml greps the same invariant). Single constant used for both
/// `/data/data/<pkg>/files` and `/data/user/0/<pkg>/files` spellings.
pub const ANDROID_PACKAGE_NAME: &str = "io.github.albraa776.loyaldefender";

/// On-disk schema version written by this build.
pub const SAVE_SCHEMA_VERSION: u32 = 2;

/// First schema version ever written (no `schema` field on disk).
pub const SAVE_SCHEMA_V1: u32 = 1;

/// Maximum highscore rows kept per difficulty (top 10 per difficulty).
pub const MAX_HIGHSCORES_PER_DIFFICULTY: usize = 10;

/// Hard cap on total highscore rows in one save document.
pub const MAX_SCORES_TOTAL: usize = 60;

/// Difficulty names the game can persist scores under.
pub const KNOWN_DIFFICULTIES: [&str; 3] = ["Easy", "Hard", "Classic"];

/// Fallback difficulty when nothing is stored.
pub const DEFAULT_DIFFICULTY: &str = "Easy";

/// Tap window bounds, in milliseconds.
pub const TAP_MS_MIN: u32 = 150;
pub const TAP_MS_MAX: u32 = 700;
/// Tap window default, in milliseconds.
pub const TAP_MS_DEFAULT: u32 = 300;

/// Maximum particle density level (0 = off).
pub const PARTICLE_LEVEL_MAX: u8 = 4;
/// Particle density default.
pub const PARTICLE_LEVEL_DEFAULT: u8 = 2;

/// True for a difficulty name the game knows.
pub fn is_known_difficulty(difficulty: &str) -> bool {
    KNOWN_DIFFICULTIES.contains(&difficulty)
}

/// Clamp a tap window to [`TAP_MS_MIN`]..=[`TAP_MS_MAX`].
pub fn clamp_tap_ms(ms: u32) -> u32 {
    ms.clamp(TAP_MS_MIN, TAP_MS_MAX)
}

/// Clamp a particle level to 0..=[`PARTICLE_LEVEL_MAX`].
pub fn clamp_particle_level(level: u8) -> u8 {
    level.min(PARTICLE_LEVEL_MAX)
}

/// Player preferences (all persisted; every field has a serde default).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Settings {
    /// Master volume 0..=100.
    pub master: u32,
    /// Music volume 0..=100.
    pub music: u32,
    /// SFX volume 0..=100.
    pub sfx: u32,
    /// Legacy particle on/off switch, kept in sync with `particle_level`
    /// (`particles == particle_level > 0`). Retained so v1 saves and existing
    /// call sites keep working; `particle_level` is authoritative.
    pub particles: bool,
    /// Last difficulty the player chose; default `"Easy"`.
    pub last_difficulty: String,
    /// Tap window in milliseconds; default 300, clamped to 150..=700.
    pub tap_ms: u32,
    /// Particle density level 0..=4; default 2. `0` disables particles.
    pub particle_level: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            master: 85,
            music: 75,
            sfx: 90,
            particles: true,
            last_difficulty: DEFAULT_DIFFICULTY.to_owned(),
            tap_ms: TAP_MS_DEFAULT,
            particle_level: PARTICLE_LEVEL_DEFAULT,
        }
    }
}

impl Settings {
    /// Channel volume as a linear 0..1 factor.
    pub fn factor(&self, channel: VolumeChannel) -> f32 {
        let raw = match channel {
            VolumeChannel::Master => self.master,
            VolumeChannel::Music => self.music,
            VolumeChannel::Sfx => self.sfx,
        };
        raw.clamp(0, 100) as f32 / 100.0
    }

    /// True when any particles should render (`particle_level > 0`).
    pub fn particles_enabled(&self) -> bool {
        self.particle_level > 0
    }

    /// Tap window in milliseconds, clamped to [`TAP_MS_MIN`]..=[`TAP_MS_MAX`].
    pub fn tap_ms_clamped(&self) -> u32 {
        clamp_tap_ms(self.tap_ms)
    }

    /// Set the tap window, clamping to [`TAP_MS_MIN`]..=[`TAP_MS_MAX`].
    pub fn set_tap_ms(&mut self, ms: u32) {
        self.tap_ms = clamp_tap_ms(ms);
    }

    /// Set the particle level, clamping to 0..=[`PARTICLE_LEVEL_MAX`], and
    /// keep the legacy `particles` bool in sync.
    pub fn set_particle_level(&mut self, level: u8) {
        self.particle_level = clamp_particle_level(level);
        self.particles = self.particle_level > 0;
    }

    /// Re-apply invariants after deserialization or external mutation:
    /// clamp volumes/tap/particle values and re-sync the legacy bool.
    pub fn sanitized(mut self) -> Self {
        self.master = self.master.clamp(0, 100);
        self.music = self.music.clamp(0, 100);
        self.sfx = self.sfx.clamp(0, 100);
        self.tap_ms = clamp_tap_ms(self.tap_ms);
        self.particle_level = clamp_particle_level(self.particle_level);
        self.particles = self.particle_level > 0;
        if self.last_difficulty.trim().is_empty() {
            self.last_difficulty = DEFAULT_DIFFICULTY.to_owned();
        }
        self
    }
}

/// Wire shape for tolerant `Settings` deserialization: every field optional,
/// missing values take defaults, and the two particle keys are detected
/// independently so a v1 `particles` bool can migrate into `particle_level`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SettingsWire {
    master: Option<u32>,
    music: Option<u32>,
    sfx: Option<u32>,
    /// Legacy v1 key.
    particles: Option<bool>,
    last_difficulty: Option<String>,
    tap_ms: Option<u32>,
    /// v2 key; when present it wins over `particles`.
    particle_level: Option<u8>,
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = SettingsWire::deserialize(deserializer)?;
        let defaults = Settings::default();
        let particle_level = match wire.particle_level {
            Some(level) => clamp_particle_level(level),
            None => match wire.particles {
                // v1 migration: `particles: true -> 2`, `false -> 0`.
                Some(false) => 0,
                Some(true) => PARTICLE_LEVEL_DEFAULT,
                None => PARTICLE_LEVEL_DEFAULT,
            },
        };
        Ok(Settings {
            master: wire.master.unwrap_or(defaults.master).clamp(0, 100),
            music: wire.music.unwrap_or(defaults.music).clamp(0, 100),
            sfx: wire.sfx.unwrap_or(defaults.sfx).clamp(0, 100),
            particles: particle_level > 0,
            last_difficulty: wire
                .last_difficulty
                .filter(|d| !d.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_DIFFICULTY.to_owned()),
            tap_ms: clamp_tap_ms(wire.tap_ms.unwrap_or(TAP_MS_DEFAULT)),
            particle_level,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeChannel {
    Master,
    Music,
    Sfx,
}

/// One row of the per-difficulty top-10 table (`HighscoreEntry` in a
/// persistable shape). All fields are optional on disk; invalid rows are
/// dropped on load (see [`ScoreRow::is_valid`]).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ScoreRow {
    pub name: String,
    pub score: i32,
    pub difficulty: String,
    pub timestamp_ms: i64,
}

/// Lenient wire shape: every field optional and `null`/missing tolerated;
/// invalid values fall back to defaults and are then dropped by validation.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ScoreRowWire {
    name: Option<String>,
    score: Option<i32>,
    difficulty: Option<String>,
    timestamp_ms: Option<i64>,
}

impl<'de> Deserialize<'de> for ScoreRow {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = Option::<ScoreRowWire>::deserialize(deserializer)?.unwrap_or_default();
        Ok(ScoreRow {
            name: wire.name.unwrap_or_default(),
            score: wire.score.unwrap_or(0),
            difficulty: wire.difficulty.unwrap_or_default(),
            timestamp_ms: wire.timestamp_ms.unwrap_or(0),
        })
    }
}

impl Default for ScoreRow {
    fn default() -> Self {
        Self {
            name: String::new(),
            score: 0,
            difficulty: String::new(),
            timestamp_ms: 0,
        }
    }
}

impl ScoreRow {
    pub fn from_entry(e: &HighscoreEntry) -> Self {
        Self {
            name: e.name.clone(),
            score: e.score,
            difficulty: e.difficulty.clone(),
            timestamp_ms: e.timestamp_ms,
        }
    }

    pub fn to_entry(&self) -> HighscoreEntry {
        HighscoreEntry {
            name: self.name.clone(),
            score: self.score,
            difficulty: self.difficulty.clone(),
            timestamp_ms: self.timestamp_ms,
        }
    }

    /// A persisted row is valid iff it has a non-empty name, a positive
    /// score, and a known difficulty.
    pub fn is_valid(&self) -> bool {
        !self.name.trim().is_empty() && self.score > 0 && is_known_difficulty(&self.difficulty)
    }
}

/// Everything written to disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveData {
    /// On-disk schema version; `#[serde(default)]` reads schema v1 documents
    /// (no key) and it is upgraded to [`SAVE_SCHEMA_VERSION`] on load.
    #[serde(default = "default_schema_version")]
    pub schema: u32,
    pub settings: Settings,
    /// Last player name (pre-fills the highscore entry).
    pub name: String,
    /// Top-10 table per difficulty, kept sorted by score desc, timestamp asc.
    pub scores: Vec<ScoreRow>,
}

fn default_schema_version() -> u32 {
    SAVE_SCHEMA_VERSION
}

impl Default for SaveData {
    fn default() -> Self {
        Self {
            schema: SAVE_SCHEMA_VERSION,
            settings: Settings::default(),
            name: String::new(),
            scores: Vec::new(),
        }
    }
}

impl SaveData {
    /// The file `save.json` inside the resolved data dir; falls back to
    /// `save.json.bak`, quarantines corrupt files, and returns defaults.
    pub fn load() -> SaveData {
        let Some(dir) = data_dir() else {
            return SaveData::default();
        };
        load_in_dir(&dir)
    }

    /// Write through, atomically; failures are silent (memory-only mode).
    pub fn save(&self) {
        let Some(dir) = data_dir() else { return };
        self.save_in_dir(&dir);
    }

    /// Load from an explicit directory (used by tests and tooling).
    pub fn load_in_dir(dir: &Path) -> SaveData {
        load_in_dir(dir)
    }

    /// Save into an explicit directory (used by tests and tooling).
    pub fn save_in_dir(&self, dir: &Path) {
        save_in_dir(self, dir);
    }

    /// Re-apply every invariant: schema version, settings sanitation,
    /// score validation, per-difficulty trim and total cap.
    pub fn sanitized(mut self) -> Self {
        self.schema = SAVE_SCHEMA_VERSION;
        self.settings = self.settings.sanitized();
        sanitize_scores(&mut self.scores);
        self
    }

    /// Best score row for one difficulty (highest score; oldest wins ties).
    /// `None` when no valid row exists for that difficulty.
    pub fn best(&self, difficulty: &str) -> Option<&ScoreRow> {
        self.scores
            .iter()
            .filter(|r| r.difficulty == difficulty && r.is_valid())
            .max_by(|a, b| {
                a.score
                    .cmp(&b.score)
                    .then(b.timestamp_ms.cmp(&a.timestamp_ms))
            })
    }

    /// Would a run with `score` on `difficulty` be a new per-difficulty
    /// best? `false` for `score <= 0`, unknown difficulties, or scores not
    /// strictly above the current best.
    pub fn is_new_best(&self, difficulty: &str, score: i32) -> bool {
        if score <= 0 || !is_known_difficulty(difficulty) {
            return false;
        }
        match self.best(difficulty) {
            None => true,
            Some(b) => score > b.score,
        }
    }

    /// Insert a finished run into the per-difficulty top-10 (each difficulty
    /// keeps its own ten rows). Returns `(rank_in_table, is_new_best)`:
    /// `rank_in_table` is `None` when the run fell outside its difficulty's
    /// top 10 (or the row is invalid); `is_new_best` is
    /// [`SaveData::is_new_best`] evaluated before insertion.
    pub fn submit(&mut self, entry: HighscoreEntry) -> (Option<usize>, bool) {
        let difficulty = entry.difficulty.clone();
        let score = entry.score;
        let is_new_best = self.is_new_best(&difficulty, score);

        // Validate the incoming row with the same rules as loaded rows.
        let row = ScoreRow::from_entry(&entry);
        if !row.is_valid() {
            return (None, false);
        }
        self.scores.push(row);
        sanitize_scores(&mut self.scores);
        let rank = self.scores.iter().position(|r| {
            r.difficulty == difficulty && r.score == score && r.timestamp_ms == entry.timestamp_ms
        });
        // Rank inside the table; outside top-10 per difficulty -> None.
        let rank = rank.filter(|&pos| {
            self.scores[pos].difficulty == difficulty
                && rank_in_difficulty(&self.scores, pos) < MAX_HIGHSCORES_PER_DIFFICULTY
        });
        (rank, is_new_best)
    }

    /// Trim every difficulty group to its top [`MAX_HIGHSCORES_PER_DIFFICULTY`]
    /// rows and re-validate; safe to call after any mutation or load.
    pub fn trim_per_difficulty(&mut self) {
        sanitize_scores(&mut self.scores);
    }
}

/// Position of `scores[pos]` within its own difficulty group (0-based),
/// counting rows before it. Assumes `scores` is sorted.
fn rank_in_difficulty(scores: &[ScoreRow], pos: usize) -> usize {
    scores[..pos]
        .iter()
        .filter(|r| r.difficulty == scores[pos].difficulty)
        .count()
}

/// Validate + sort + trim per difficulty + cap total. Drop invalid rows.
fn sanitize_scores(scores: &mut Vec<ScoreRow>) {
    scores.retain(ScoreRow::is_valid);
    sort_scores(scores);
    trim_per_difficulty_sorted(scores);
    if scores.len() > MAX_SCORES_TOTAL {
        scores.truncate(MAX_SCORES_TOTAL);
    }
}

/// Score desc, then oldest first.
fn sort_scores(scores: &mut [ScoreRow]) {
    scores.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(a.timestamp_ms.cmp(&b.timestamp_ms))
    });
}

/// Keep only the first [`MAX_HIGHSCORES_PER_DIFFICULTY`] rows per difficulty.
/// `scores` must already be sorted.
fn trim_per_difficulty_sorted(scores: &mut Vec<ScoreRow>) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut kept: Vec<ScoreRow> = Vec::with_capacity(scores.len());
    for row in scores.drain(..) {
        let count = counts.entry(row.difficulty.clone()).or_insert(0);
        if *count < MAX_HIGHSCORES_PER_DIFFICULTY {
            *count += 1;
            kept.push(row);
        }
    }
    *scores = kept;
}

/// File names inside the data dir.
pub const SAVE_FILENAME: &str = "save.json";
pub const SAVE_TMP_FILENAME: &str = "save.json.tmp";
pub const SAVE_BAK_FILENAME: &str = "save.json.bak";
/// Prefix for quarantined corrupt files (`<name>.corrupt-<timestamp>`).
pub const SAVE_CORRUPT_PREFIX: &str = "save.json.corrupt-";

/// Milliseconds since the Unix epoch (0 if the clock is before it).
pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn now_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Load `save.json`, then `save.json.bak`; quarantine corrupt files.
pub fn load_in_dir(dir: &Path) -> SaveData {
    let main = dir.join(SAVE_FILENAME);
    let bak = dir.join(SAVE_BAK_FILENAME);

    if let Some(data) = load_file(&main) {
        return data;
    }
    if let Some(data) = load_file(&bak) {
        return data;
    }

    // Both failed. Rename any existing-but-bad file(s) out of the way, then
    // start from defaults. A missing file is not "bad"; nothing to rename.
    let ts = now_nanos();
    quarantine_corrupt(&main, ts);
    quarantine_corrupt(&bak, ts.wrapping_add(1));
    SaveData::default()
}

fn load_file(path: &Path) -> Option<SaveData> {
    let bytes = std::fs::read(path).ok()?;
    let data: SaveData = serde_json::from_slice(&bytes).ok()?;
    Some(data.sanitized())
}

fn quarantine_corrupt(path: &Path, timestamp: u128) {
    if !path.exists() {
        return;
    }
    // save.json -> save.json.corrupt-<ts>; save.json.bak ->
    // save.json.corrupt-<ts> as well (distinct timestamp), never clobber.
    let _ = std::fs::rename(
        path,
        path.with_file_name(format!("{SAVE_CORRUPT_PREFIX}{timestamp}")),
    );
}

/// Atomic write: `save.json.tmp` + rename, with a previous-good `.bak`.
pub fn save_in_dir(data: &SaveData, dir: &Path) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let clean = data.clone().sanitized();
    let Ok(json) = serde_json::to_vec(&clean) else {
        return;
    };
    let main = dir.join(SAVE_FILENAME);
    let tmp = dir.join(SAVE_TMP_FILENAME);
    let bak = dir.join(SAVE_BAK_FILENAME);

    // Back up the current good document before replacing it.
    if main.exists() {
        let _ = std::fs::copy(&main, &bak);
    }
    if std::fs::write(&tmp, &json).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    if rename_atomic(&tmp, &main).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Rename `tmp` over `dst`; on platforms where rename refuses to replace an
/// existing destination, remove first. Mirrors `probe.rs`'s atomic writer.
fn rename_atomic(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    match std::fs::rename(tmp, dst) {
        Ok(()) => Ok(()),
        Err(first_error) => {
            // Windows refuses to replace an existing file with rename(2).
            match std::fs::remove_file(dst) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    let _ = std::fs::remove_file(tmp);
                    return Err(first_error);
                }
            }
            let result = std::fs::rename(tmp, dst);
            if result.is_err() {
                let _ = std::fs::remove_file(tmp);
            }
            result
        }
    }
}

fn is_writable_dir(dir: &PathBuf) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".write_probe");
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Resolve the persistence directory (see module docs).
pub fn data_dir() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("LOYAL_DEFENDER_DATA") {
        let d = PathBuf::from(p);
        if is_writable_dir(&d) {
            return Some(d);
        }
    }
    #[cfg(target_os = "android")]
    for head in ["/data/data", "/data/user/0"] {
        let d = PathBuf::from(format!("{head}/{ANDROID_PACKAGE_NAME}/files"));
        if is_writable_dir(&d) {
            return Some(d);
        }
    }
    for key in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(key) {
            let d = PathBuf::from(home).join(".loyal-defender");
            if is_writable_dir(&d) {
                return Some(d);
            }
        }
    }
    let d = PathBuf::from(".loyal-defender-save");
    if is_writable_dir(&d) {
        return Some(d);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, score: i32, difficulty: &str, ts: i64) -> HighscoreEntry {
        HighscoreEntry {
            name: name.to_owned(),
            score: score,
            difficulty: difficulty.to_owned(),
            timestamp_ms: ts,
        }
    }

    fn unique_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "loyal-defender-persist-{}-{}-{}",
            tag,
            std::process::id(),
            now_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn android_package_name_matches_cargo_manifest() {
        // The [package.metadata.android] section of game/Cargo.toml drives the
        // packaged applicationId and therefore the on-device data directory.
        // Keep ANDROID_PACKAGE_NAME in lockstep with it (release.yml also
        // greps this invariant so drift fails the release, not just tests).
        let manifest = include_str!("../Cargo.toml");
        let want = format!("package_name = \"{ANDROID_PACKAGE_NAME}\"");
        assert!(
            manifest.contains(&want),
            "game/Cargo.toml [package.metadata.android] package_name drifted \
             from persist.rs ANDROID_PACKAGE_NAME (expected line `{want}`)"
        );
    }

    // ---- schema / settings ------------------------------------------------

    #[test]
    fn schema_version_is_two_and_defaults_fill_in() {
        let data: SaveData = serde_json::from_str("{}").unwrap();
        assert_eq!(data.schema, SAVE_SCHEMA_VERSION);
        assert_eq!(data.schema, 2);
        assert_eq!(data.settings.master, 85);
        assert_eq!(data.settings.last_difficulty, "Easy");
        assert_eq!(data.settings.tap_ms, 300);
        assert_eq!(data.settings.particle_level, 2);
        assert!(data.settings.particles);
    }

    #[test]
    fn settings_fields_have_serde_defaults() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        let d = Settings::default();
        assert_eq!(s.master, d.master);
        assert_eq!(s.tap_ms, TAP_MS_DEFAULT);
        assert_eq!(s.particle_level, PARTICLE_LEVEL_DEFAULT);
        assert_eq!(s.last_difficulty, DEFAULT_DIFFICULTY);
    }

    #[test]
    fn tap_ms_is_clamped_150_to_700() {
        let s: Settings = serde_json::from_str(r#"{"tap_ms": 5}"#).unwrap();
        assert_eq!(s.tap_ms, TAP_MS_MIN);
        let s: Settings = serde_json::from_str(r#"{"tap_ms": 99999}"#).unwrap();
        assert_eq!(s.tap_ms, TAP_MS_MAX);
        let s: Settings = serde_json::from_str(r#"{"tap_ms": 250}"#).unwrap();
        assert_eq!(s.tap_ms, 250);
        let mut s = Settings::default();
        s.set_tap_ms(10_000);
        assert_eq!(s.tap_ms, TAP_MS_MAX);
        s.set_tap_ms(0);
        assert_eq!(s.tap_ms, TAP_MS_MIN);
    }

    #[test]
    fn particle_level_is_clamped_0_to_4_and_syncs_bool() {
        let s: Settings = serde_json::from_str(r#"{"particle_level": 99}"#).unwrap();
        assert_eq!(s.particle_level, PARTICLE_LEVEL_MAX);
        assert!(s.particles_enabled());
        let s: Settings = serde_json::from_str(r#"{"particle_level": 0}"#).unwrap();
        assert_eq!(s.particle_level, 0);
        assert!(!s.particles_enabled());
        assert!(!s.particles);
    }

    #[test]
    fn v1_particles_bool_migrates_to_particle_level() {
        // v1 `particles: true` -> 2, `false` -> 0, absent -> default 2.
        let s: Settings = serde_json::from_str(r#"{"particles": true}"#).unwrap();
        assert_eq!(s.particle_level, 2);
        assert!(s.particles_enabled());
        let s: Settings = serde_json::from_str(r#"{"particles": false}"#).unwrap();
        assert_eq!(s.particle_level, 0);
        assert!(!s.particles_enabled());
        assert!(!s.particles);
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.particle_level, 2);
    }

    // ---- highscore validation ---------------------------------------------

    #[test]
    fn invalid_loaded_rows_are_dropped() {
        let json = r#"{
            "schema": 2,
            "scores": [
                {"name":"ok","score":3,"difficulty":"Easy","timestamp_ms":1},
                {"name":"","score":3,"difficulty":"Easy","timestamp_ms":2},
                {"name":"   ","score":3,"difficulty":"Easy","timestamp_ms":3},
                {"name":"neg","score":-2,"difficulty":"Easy","timestamp_ms":4},
                {"name":"zero","score":0,"difficulty":"Easy","timestamp_ms":5},
                {"name":"weird","score":3,"difficulty":"Nightmare","timestamp_ms":6},
                {"name":"lower","score":3,"difficulty":"easy","timestamp_ms":7}
            ]
        }"#;
        let data = serde_json::from_str::<SaveData>(json).unwrap().sanitized();
        assert_eq!(data.scores.len(), 1);
        assert_eq!(data.scores[0].name, "ok");
    }

    #[test]
    fn total_score_table_is_capped_at_sixty() {
        let mut save = SaveData::default();
        for diff in KNOWN_DIFFICULTIES {
            for i in 0..10 {
                save.scores.push(ScoreRow {
                    name: format!("p{i}"),
                    score: i + 1,
                    difficulty: diff.to_owned(),
                    timestamp_ms: i as i64,
                });
            }
        }
        save.trim_per_difficulty();
        assert!(save.scores.len() <= MAX_SCORES_TOTAL);
        assert_eq!(save.scores.len(), 30);
    }

    // ---- per-difficulty highscores ---------------------------------------

    #[test]
    fn submit_ranks_and_tracks_new_best() {
        let mut save = SaveData::default();
        let (rank, best) = save.submit(entry("a", 5, "Hard", 1));
        assert_eq!(rank, Some(0));
        assert!(best);
        let (rank, best) = save.submit(entry("b", 3, "Hard", 2));
        assert_eq!(rank, Some(1), "second run sits below the first");
        assert!(!best);
        let (rank, best) = save.submit(entry("c", 9, "Hard", 3));
        assert_eq!(rank, Some(0));
        assert!(best);
        assert_eq!(save.best("Hard").unwrap().name, "c");
        assert!(save.best("Easy").is_none(), "no rows on Easy");
    }

    #[test]
    fn per_difficulty_top_ten_trim_on_submit() {
        let mut save = SaveData::default();
        // 14 Easy + 12 Hard + 11 Classic: each group trims to its own 10.
        for i in 0..14 {
            save.submit(entry("e", i + 1, "Easy", i as i64));
        }
        for i in 0..12 {
            save.submit(entry("h", i + 1, "Hard", 100 + i as i64));
        }
        for i in 0..11 {
            save.submit(entry("c", i + 1, "Classic", 200 + i as i64));
        }
        let easy = save
            .scores
            .iter()
            .filter(|r| r.difficulty == "Easy")
            .count();
        let hard = save
            .scores
            .iter()
            .filter(|r| r.difficulty == "Hard")
            .count();
        let classic = save
            .scores
            .iter()
            .filter(|r| r.difficulty == "Classic")
            .count();
        assert_eq!(easy, 10, "Easy trimmed to top 10");
        assert_eq!(hard, 10, "Hard trimmed to top 10, not evicted by Easy");
        assert_eq!(classic, 10, "Classic trimmed to top 10");
        assert_eq!(save.scores.len(), 30);
        // Best per difficulty survives.
        assert_eq!(save.best("Easy").unwrap().score, 14);
        assert_eq!(save.best("Hard").unwrap().score, 12);
        assert_eq!(save.best("Classic").unwrap().score, 11);
    }

    #[test]
    fn per_difficulty_trim_keeps_best_per_difficulty_on_load() {
        // A global top-10 file used to evict per-difficulty rows; v2 keeps
        // up to ten per difficulty when loading.
        let mut scores = Vec::new();
        for i in 0..20 {
            scores.push(ScoreRow {
                name: format!("e{i}"),
                score: 100 + i, // all Easy outrank everything
                difficulty: "Easy".into(),
                timestamp_ms: i as i64,
            });
        }
        scores.push(ScoreRow {
            name: "hardster".into(),
            score: 1,
            difficulty: "Hard".into(),
            timestamp_ms: 999,
        });
        let json = serde_json::json!({ "schema": 2, "scores": scores });
        let data = serde_json::from_value::<SaveData>(json)
            .unwrap()
            .sanitized();
        assert_eq!(data.best("Hard").unwrap().name, "hardster", "not evicted");
        assert_eq!(
            data.scores
                .iter()
                .filter(|r| r.difficulty == "Easy")
                .count(),
            10
        );
    }

    #[test]
    fn best_filters_per_difficulty_and_can_be_none() {
        let mut save = SaveData::default();
        save.submit(entry("a", 5, "Easy", 1));
        save.submit(entry("b", 9, "Hard", 2));
        assert_eq!(save.best("Easy").unwrap().score, 5);
        assert_eq!(save.best("Hard").unwrap().score, 9);
        assert!(save.best("Classic").is_none());
        assert!(SaveData::default().best("Easy").is_none());
    }

    #[test]
    fn is_new_best_rejects_nonpositive_score() {
        let mut save = SaveData::default();
        save.submit(entry("a", 5, "Easy", 1));
        assert!(!save.is_new_best("Easy", 0));
        assert!(!save.is_new_best("Easy", -3));
        assert!(!save.is_new_best("Easy", 5), "not strictly above best");
        assert!(save.is_new_best("Easy", 6));
        assert!(!save.is_new_best("Unknown", 99));
        // Fresh difficulty, positive score.
        assert!(save.is_new_best("Classic", 1));
    }

    #[test]
    fn zero_and_negative_scores_are_not_recorded() {
        let mut save = SaveData::default();
        let (rank, best) = save.submit(entry("p", 0, "Classic", 7));
        assert_eq!(rank, None, "zero score is not recorded");
        assert!(!best);
        assert!(save.scores.is_empty());
        let (rank, best) = save.submit(entry("p", -4, "Classic", 8));
        assert_eq!(rank, None);
        assert!(!best);
        assert!(save.scores.is_empty());
        // Unknown difficulty is not recorded.
        let (rank, _) = save.submit(entry("p", 5, "Nightmare", 9));
        assert_eq!(rank, None);
        assert!(save.scores.is_empty());
        // Empty name is not recorded.
        let (rank, _) = save.submit(entry("   ", 5, "Easy", 10));
        assert_eq!(rank, None);
        assert!(save.scores.is_empty());
    }

    // ---- persistence round trip ------------------------------------------

    #[test]
    fn round_trip_through_disk() {
        let dir = unique_dir("roundtrip");
        let mut save = SaveData::default();
        save.schema = 999; // forced back to SAVE_SCHEMA_VERSION on write
        save.name = "ACE".into();
        save.settings.master = 42;
        save.settings.last_difficulty = "Hard".into();
        save.settings.tap_ms = 450;
        save.settings.set_particle_level(3);
        save.submit(entry("ACE", 7, "Hard", 1234));
        save.submit(entry("BEE", 4, "Easy", 99));
        save.save_in_dir(&dir);

        assert!(dir.join(SAVE_FILENAME).exists());
        assert!(!dir.join(SAVE_TMP_FILENAME).exists(), "tmp renamed away");

        let loaded = SaveData::load_in_dir(&dir);
        assert_eq!(loaded.schema, SAVE_SCHEMA_VERSION);
        assert_eq!(loaded.name, "ACE");
        assert_eq!(loaded.settings.master, 42);
        assert_eq!(loaded.settings.last_difficulty, "Hard");
        assert_eq!(loaded.settings.tap_ms, 450);
        assert_eq!(loaded.settings.particle_level, 3);
        assert!(loaded.settings.particles_enabled());
        assert_eq!(loaded.scores.len(), 2);
        assert_eq!(loaded.best("Hard").unwrap().score, 7);
        assert_eq!(loaded.best("Easy").unwrap().name, "BEE");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_is_atomic_and_keeps_previous_good_bak() {
        let dir = unique_dir("bak");
        let mut save = SaveData::default();
        save.name = "first".into();
        save.save_in_dir(&dir);
        assert!(dir.join(SAVE_FILENAME).exists());
        save.name = "second".into();
        save.save_in_dir(&dir);
        // Previous good document was copied to save.json.bak.
        let bak = std::fs::read_to_string(dir.join(SAVE_BAK_FILENAME)).unwrap();
        assert!(bak.contains("first"), "bak holds previous good save: {bak}");
        assert!(!bak.contains("second"));
        // No temp file left behind.
        assert!(!dir.join(SAVE_TMP_FILENAME).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_main_falls_back_to_bak() {
        let dir = unique_dir("corrupt-bak");
        // Write a good document first so a .bak exists, then corrupt main.
        let mut save = SaveData::default();
        save.name = "GOOD".into();
        save.submit(entry("ACE", 5, "Easy", 1));
        save.save_in_dir(&dir);
        save.name = "SECOND".into();
        save.save_in_dir(&dir); // .bak now holds the GOOD document
        std::fs::write(dir.join(SAVE_FILENAME), b"{not json!!!").unwrap();

        let loaded = SaveData::load_in_dir(&dir);
        assert_eq!(loaded.name, "GOOD", "falls back to save.json.bak");
        assert_eq!(loaded.best("Easy").unwrap().name, "ACE");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_main_and_bak_quarantine_and_default() {
        let dir = unique_dir("corrupt-both");
        std::fs::write(dir.join(SAVE_FILENAME), b"garbage").unwrap();
        std::fs::write(dir.join(SAVE_BAK_FILENAME), b"also garbage").unwrap();

        let loaded = SaveData::load_in_dir(&dir);
        assert_eq!(loaded.schema, SAVE_SCHEMA_VERSION);
        assert!(loaded.scores.is_empty());
        assert_eq!(loaded.settings, Settings::default());

        // Bad files renamed to save.json.corrupt-<timestamp>, not left in place.
        assert!(!dir.join(SAVE_FILENAME).exists());
        assert!(!dir.join(SAVE_BAK_FILENAME).exists());
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        let corrupt = names
            .iter()
            .filter(|n| n.starts_with(SAVE_CORRUPT_PREFIX))
            .count();
        assert!(corrupt >= 1, "corrupt file quarantined: {names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_files_are_defaults_without_renames() {
        let dir = unique_dir("empty");
        let loaded = SaveData::load_in_dir(&dir);
        assert_eq!(loaded.schema, SAVE_SCHEMA_VERSION);
        assert!(loaded.scores.is_empty());
        assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- v1 migration -----------------------------------------------------

    #[test]
    fn v1_save_migrates_without_loss() {
        // Schema v1: no `schema`, legacy `particles` bool, no per-difficulty
        // fields, global top-10 scores.
        let v1 = r#"{
            "settings": {"master": 50, "music": 60, "sfx": 70, "particles": false},
            "name": "LEGACY",
            "scores": [
                {"name":"A","score":3,"difficulty":"Easy","timestamp_ms":1},
                {"name":"B","score":8,"difficulty":"Hard","timestamp_ms":2},
                {"name":"C","score":5,"difficulty":"Classic","timestamp_ms":3},
                {"name":"D","score":2,"difficulty":"Easy","timestamp_ms":4}
            ]
        }"#;
        let data = serde_json::from_str::<SaveData>(v1).unwrap().sanitized();
        assert_eq!(data.schema, SAVE_SCHEMA_VERSION, "upgraded to v2");
        // Settings preserved + new fields defaulted + particle migration.
        assert_eq!(data.settings.master, 50);
        assert_eq!(data.settings.music, 60);
        assert_eq!(data.settings.sfx, 70);
        assert_eq!(data.settings.particle_level, 0, "v1 particles=false -> 0");
        assert!(!data.settings.particles_enabled());
        assert_eq!(data.settings.tap_ms, TAP_MS_DEFAULT);
        assert_eq!(data.settings.last_difficulty, DEFAULT_DIFFICULTY);
        // No score lost.
        assert_eq!(data.name, "LEGACY");
        assert_eq!(data.scores.len(), 4);
        assert_eq!(data.best("Easy").unwrap().name, "A");
        assert_eq!(data.best("Hard").unwrap().score, 8);
        assert_eq!(data.best("Classic").unwrap().score, 5);
    }

    #[test]
    fn v1_particles_true_migrates_to_default_level() {
        let v1 = r#"{"settings": {"particles": true}, "scores": []}"#;
        let data = serde_json::from_str::<SaveData>(v1).unwrap().sanitized();
        assert_eq!(data.settings.particle_level, PARTICLE_LEVEL_DEFAULT);
        assert!(data.settings.particles);
        assert!(data.settings.particles_enabled());
    }

    #[test]
    fn v1_file_on_disk_loads_through_bak_paths() {
        let dir = unique_dir("v1-disk");
        let v1 = r#"{
            "settings": {"master": 11, "music": 22, "sfx": 33, "particles": true},
            "name": "OLD",
            "scores": [{"name":"Z","score":9,"difficulty":"Hard","timestamp_ms":1}]
        }"#;
        std::fs::write(dir.join(SAVE_FILENAME), v1).unwrap();
        let loaded = SaveData::load_in_dir(&dir);
        assert_eq!(loaded.schema, SAVE_SCHEMA_VERSION);
        assert_eq!(loaded.settings.master, 11);
        assert_eq!(loaded.settings.particle_level, 2);
        assert_eq!(loaded.best("Hard").unwrap().score, 9);
        assert_eq!(loaded.name, "OLD");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
