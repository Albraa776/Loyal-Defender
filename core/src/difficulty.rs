//! Difficulty presets — exact speed ratios from `Game.n()/o()/p()`
//! (`d/Game.java`) and the water rules from `GameStateController.m()/n()/o()`.

/// The three in-game difficulties (`Game.Difficulty`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Difficulty {
    /// "Easy Game" — `Game.n()`.
    Easy,
    /// "Hard Game" — `Game.o()`.
    Hard,
    /// "Classic Game" / BottomLess — `Game.p()`; everything below the screen is
    /// solid (no water), so nothing drowns.
    Classic,
}

impl Difficulty {
    /// `game.e()` — the global entity speed ratio (d/Game.java).
    pub fn speed_ratio(self) -> f32 {
        match self {
            Difficulty::Easy => 0.133_333_34,
            Difficulty::Hard => 0.177_777_78,
            Difficulty::Classic => 0.151_111_11,
        }
    }
}

/// `Game.f()` — a *constant* hard ratio (0.17777778) used for the player gun's
/// walk speed and the player rocket speed, regardless of difficulty.
pub const HARD_RATIO: f32 = 0.177_777_78;

/// Water rules (`Game.a(boolean)` → `GameStateController.m()/n()/o()`):
/// Easy/Hard keep water (falling past the screen bottom drowns ground units),
/// Classic/BottomLess fills below-screen space with solid terrain.
pub fn has_water(difficulty: Difficulty) -> bool {
    difficulty != Difficulty::Classic
}

/// Base ground fraction of the screen area (`Game` constructor: 0.16).
pub const GROUND_FRACTION: f64 = 0.16;

/// Fixed simulation rate: the original targets 40 ms frames (25 FPS) while
/// playing and 100 ms (10 FPS) in menus. The core always simulates at 25 Hz.
pub const TICK_MS: u32 = 40;
pub const TICK_RATE_HZ: u32 = 25;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratios_match_decompiled_constants() {
        assert_eq!(Difficulty::Easy.speed_ratio(), 0.133_333_34);
        assert_eq!(Difficulty::Hard.speed_ratio(), 0.177_777_78);
        assert_eq!(Difficulty::Classic.speed_ratio(), 0.151_111_11);
        assert_eq!(HARD_RATIO, 0.177_777_78);
    }

    #[test]
    fn water_rules() {
        assert!(has_water(Difficulty::Easy));
        assert!(has_water(Difficulty::Hard));
        assert!(!has_water(Difficulty::Classic));
    }
}
