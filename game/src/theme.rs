//! Shared palette — cohesive with the enhanced steel/olive/gold art.

use macroquad::prelude::Color;

/// Warm brass/gold used for titles, score glints and wave banners.
pub const GOLD: Color = Color::new(0.93, 0.76, 0.29, 1.0);
/// Soft parchment gold for body text on dark panels.
pub const GOLD_SOFT: Color = Color::new(0.97, 0.88, 0.62, 1.0);
/// Steel blue-gray for secondary UI glyphs (matches tinted button art).
pub const STEEL: Color = Color::new(0.58, 0.66, 0.72, 1.0);
/// Olive drab for military accents (HP bar base, hints).
pub const OLIVE: Color = Color::new(0.45, 0.50, 0.24, 1.0);
/// Olive bright (alive/regen).
pub const OLIVE_BRIGHT: Color = Color::new(0.62, 0.74, 0.28, 1.0);
/// Alert red (damage, bonus-warning banner).
pub const ALERT: Color = Color::new(0.86, 0.23, 0.16, 1.0);
/// Toxic green for gas FX.
pub const GAS_GREEN: Color = Color::new(0.42, 0.78, 0.30, 1.0);
/// Fire orange for explosions/flames.
pub const FIRE: Color = Color::new(1.0, 0.55, 0.12, 1.0);
/// Fire yellow-hot core.
pub const FIRE_HOT: Color = Color::new(1.0, 0.87, 0.35, 1.0);
/// Semi-transparent dim overlay behind menus (matches the original's 62%).
pub const DIM: Color = Color::new(0.0, 0.0, 0.0, 0.62);
/// Panel background (dark steel, slight blue).
pub const PANEL: Color = Color::new(0.07, 0.09, 0.12, 0.92);
/// Panel border.
pub const PANEL_EDGE: Color = Color::new(0.55, 0.52, 0.34, 0.9);
/// Fullscreen white flash base color.
pub const FLASH_WHITE: Color = Color::new(1.0, 0.98, 0.9, 1.0);

/// Star glint color per supply crate kind (gold/green/blue family).
pub fn crate_glint(kind: &loyal_defender_core::CrateKind) -> Color {
    use loyal_defender_core::CrateKind::*;
    match kind {
        Emp => Color::new(0.35, 0.75, 1.0, 1.0),             // blue
        ExtraRocket => GOLD,                                 // gold
        ArmorPiercing => Color::new(0.95, 0.42, 0.25, 1.0),  // hot copper
        MultiJumpBoots => Color::new(0.45, 0.95, 0.35, 1.0), // green
    }
}

/// Human-readable label for a crate kind (spec §8.5 names).
pub fn crate_label(kind: &loyal_defender_core::CrateKind) -> &'static str {
    use loyal_defender_core::CrateKind::*;
    match kind {
        Emp => "EMP Explosion",
        ExtraRocket => "Extra Rocket",
        ArmorPiercing => "Armor Piercing Rockets",
        MultiJumpBoots => "Multi-Jump Boots",
    }
}
