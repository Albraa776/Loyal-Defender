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

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use loyal_defender_core::scoring::HighscoreEntry;

/// The Android application id. MUST stay in sync with
/// `[package.metadata.android] package_name` in `game/Cargo.toml` (the
/// `android_package_name_matches_cargo_manifest` test below fails on drift,
/// and release.yml greps the same invariant). Single constant used for both
/// `/data/data/<pkg>/files` and `/data/user/0/<pkg>/files` spellings.
pub const ANDROID_PACKAGE_NAME: &str = "io.github.albraa776.loyaldefender";

/// Player preferences (all persisted).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Master volume 0..=100.
    pub master: u32,
    /// Music volume 0..=100.
    pub music: u32,
    /// SFX volume 0..=100.
    pub sfx: u32,
    /// Particle density toggle (juice on/off).
    pub particles: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            master: 85,
            music: 75,
            sfx: 90,
            particles: true,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeChannel {
    Master,
    Music,
    Sfx,
}

/// One row of the top-10 table (`HighscoreEntry` in a persistable shape).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScoreRow {
    pub name: String,
    pub score: i32,
    pub difficulty: String,
    pub timestamp_ms: i64,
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
}

/// Everything written to disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveData {
    pub settings: Settings,
    /// Last player name (pre-fills the highscore entry).
    pub name: String,
    /// Top-10 table across difficulties, kept sorted by score desc.
    pub scores: Vec<ScoreRow>,
}

impl SaveData {
    /// The file `save.json` inside the resolved data dir.
    pub fn load() -> SaveData {
        let Some(dir) = data_dir() else {
            return SaveData::default();
        };
        let path = dir.join("save.json");
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => SaveData::default(),
        }
    }

    /// Write through; failures are silent (memory-only mode).
    pub fn save(&self) {
        let Some(dir) = data_dir() else { return };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        if let Ok(json) = serde_json::to_vec(self) {
            let _ = std::fs::write(dir.join("save.json"), json);
        }
    }

    /// Best score for one difficulty category.
    pub fn best(&self, difficulty: &str) -> Option<&ScoreRow> {
        self.scores.iter().find(|r| r.difficulty == difficulty)
    }

    /// Insert a finished run into the global top-10 (runs of all difficulties
    /// compete for the ten rows). Returns `(rank_in_table, is_new_best)`:
    /// `rank_in_table` is `None` when the run fell outside the top 10.
    pub fn submit(&mut self, entry: HighscoreEntry) -> (Option<usize>, bool) {
        let prev_best = self.best(&entry.difficulty).map(|r| r.score);
        let is_new_best = match prev_best {
            None => entry.score > 0,
            Some(b) => entry.score > b,
        };
        self.scores.push(ScoreRow::from_entry(&entry));
        // Sort desc by score, then oldest first.
        self.scores.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then(a.timestamp_ms.cmp(&b.timestamp_ms))
        });
        // Locate this run by its (score, timestamp, difficulty) signature.
        let mut rank = self.scores.iter().position(|r| {
            r.difficulty == entry.difficulty
                && r.score == entry.score
                && r.timestamp_ms == entry.timestamp_ms
        });
        self.scores.truncate(10);
        if rank.is_some_and(|r| r >= 10) {
            rank = None;
        }
        (rank, is_new_best)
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

    fn entry(name: &str, score: i32, difficulty: &str, ts: i64) -> HighscoreEntry {
        HighscoreEntry {
            name: name.to_owned(),
            score,
            difficulty: difficulty.to_owned(),
            timestamp_ms: ts,
        }
    }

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
    }

    #[test]
    fn table_truncates_to_ten() {
        let mut save = SaveData::default();
        for i in 0..14 {
            save.submit(entry("p", i, "Easy", i as i64));
        }
        assert_eq!(save.scores.len(), 10);
        assert_eq!(save.scores[0].score, 13);
        assert_eq!(save.scores[9].score, 4);
    }

    #[test]
    fn zero_score_still_records_first_run() {
        let mut save = SaveData::default();
        let (rank, best) = save.submit(entry("p", 0, "Classic", 7));
        assert_eq!(rank, Some(0));
        assert!(!best, "a zero-score first run is not celebrated");
    }
}
