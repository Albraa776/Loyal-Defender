//! Scoring, ranks and the local highscore model.
//!
//! Score = completed waves: `GameStateController.t()` passes `buz.a() - 1`
//! (`Game.l()`), and the score dialog prints "Your score: N (waves)".
//!
//! The original fetched rank thresholds from a dead server (`getRanks.php`);
//! the rebuild keeps the local 10-name ladder and advances one rank per
//! completed wave (documented in `parity/README.md`).

/// The `ranks` string array (`res/values/arrays.xml`).
pub const RANKS: [&str; 10] = [
    "Beggar",
    "Farmer",
    "Recruit",
    "Private",
    "Soldier",
    "Aspiring Rebel",
    "Rebel",
    "Rebel Leader",
    "Revolutionary",
    "Freedom Fighter",
];

/// One rank step per completed wave, capped at the last rank.
pub fn rank_index(score: i32) -> usize {
    if score < 0 {
        0
    } else {
        (score as usize).min(RANKS.len() - 1)
    }
}

/// Rank name for a score ("You achieved the rank of X").
pub fn rank_name(score: i32) -> &'static str {
    RANKS[rank_index(score)]
}

/// Waves still needed to reach the next rank; `None` at the top rank
/// ("You have reached the highest possible rank!"). Uses Java int-wrapping
/// arithmetic for the extreme generated scores.
pub fn waves_to_next_rank(score: i32) -> Option<i32> {
    let idx = rank_index(score);
    if idx + 1 >= RANKS.len() {
        None
    } else {
        Some((idx as i32 + 1).wrapping_sub(score))
    }
}

/// Highscore category key (`d/bzx.java`): TV → `"42"+difficulty`;
/// screen height ≥ 480 → `difficulty`; else `"<w><h><difficulty>"`.
pub fn highscore_category(is_tv: bool, width: i32, height: i32, difficulty: &str) -> String {
    if is_tv {
        format!("42{difficulty}")
    } else if height >= 480 {
        difficulty.to_string()
    } else {
        format!("{width}{height}{difficulty}")
    }
}

/// A single local highscore entry (per category best + player name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighscoreEntry {
    pub name: String,
    pub score: i32,
    pub difficulty: String,
    /// Unix millis when achieved (UI metadata, not gameplay).
    pub timestamp_ms: i64,
}

/// Local highscore table: keeps the best entry per difficulty category.
#[derive(Debug, Clone, Default)]
pub struct Highscores {
    entries: Vec<HighscoreEntry>,
}

impl Highscores {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a finished run; returns `true` when it became the new best for
    /// its difficulty. Mirrors `HighscorePreferenceManager.a(score, category)`.
    pub fn submit(&mut self, entry: HighscoreEntry) -> bool {
        match self
            .entries
            .iter_mut()
            .find(|e| e.difficulty == entry.difficulty)
        {
            Some(best) => {
                if entry.score > best.score {
                    *best = entry;
                    true
                } else {
                    false
                }
            }
            None => {
                self.entries.push(entry);
                true
            }
        }
    }

    pub fn best(&self, difficulty: &str) -> Option<&HighscoreEntry> {
        self.entries.iter().find(|e| e.difficulty == difficulty)
    }

    pub fn entries(&self) -> &[HighscoreEntry] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_ladder() {
        assert_eq!(rank_name(0), "Beggar");
        assert_eq!(rank_name(1), "Farmer");
        assert_eq!(rank_name(9), "Freedom Fighter");
        assert_eq!(rank_name(50), "Freedom Fighter");
        assert_eq!(waves_to_next_rank(3), Some(1));
        assert_eq!(waves_to_next_rank(9), None);
    }

    #[test]
    fn categories() {
        assert_eq!(highscore_category(true, 800, 480, "Hard"), "42Hard");
        assert_eq!(highscore_category(false, 800, 480, "Hard"), "Hard");
        assert_eq!(highscore_category(false, 320, 240, "Easy"), "320240Easy");
    }

    #[test]
    fn highscore_table_keeps_best_per_difficulty() {
        let mut hs = Highscores::new();
        assert!(hs.submit(HighscoreEntry {
            name: "a".into(),
            score: 5,
            difficulty: "Hard".into(),
            timestamp_ms: 1
        }));
        assert!(!hs.submit(HighscoreEntry {
            name: "b".into(),
            score: 3,
            difficulty: "Hard".into(),
            timestamp_ms: 2
        }));
        assert!(hs.submit(HighscoreEntry {
            name: "c".into(),
            score: 9,
            difficulty: "Hard".into(),
            timestamp_ms: 3
        }));
        assert_eq!(hs.best("Hard").unwrap().score, 9);
        assert_eq!(hs.best("Hard").unwrap().name, "c");
    }
}
