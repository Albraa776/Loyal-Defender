//! Pure screen-layout geometry shared by rendering and the UI probe.
//!
//! Every helper is a pure function of the logical screen size (plus, for
//! menus, the platform-specific item list). The screens in `app.rs` draw and
//! hit-test from these exact values, and `probe.rs` publishes the same rects,
//! so the CI smoke test taps real widget centers instead of re-deriving
//! layout math from source constants.

use macroquad::prelude::Rect;

use crate::ui;

/// One laid-out menu button: bitmap name, visible label and geometry.
pub struct MenuButton {
    pub texture: &'static str,
    pub label: &'static str,
    pub button: ui::Button,
}

/// Index of PLAY in [`welcome_layout`] (stable on desktop and Android).
pub const WELCOME_PLAY: usize = 0;
/// Index of SETTINGS in [`welcome_layout`] (EXIT, when present, follows it).
pub const WELCOME_SETTINGS: usize = 3;
/// Index of EASY in [`difficulty_layout`].
pub const DIFFICULTY_EASY: usize = 1;

const WELCOME_ITEMS: [(&str, &str); 5] = [
    ("button_play.png", "PLAY"),
    ("button_highscores.png", "SCORES"),
    ("button_controls.png", "CONTROLS"),
    ("button_settings.png", "SETTINGS"),
    ("button_exit.png", "EXIT"),
];

const DIFFICULTY_ITEMS: [(&str, &str); 5] = [
    ("button_bottomless.png", "CLASSIC"),
    ("button_easy.png", "EASY"),
    ("button_hard.png", "HARD"),
    ("button_terrain.png", "TERRAIN"),
    ("button_prev.png", "BACK"),
];

/// Centered horizontal row of square bitmap buttons (62x62 art). Matches the
/// original `app::button_row` math exactly, but is a pure function so tests can
/// exercise arbitrary screen sizes without a window.
fn button_row(
    items: &[(&'static str, &'static str)],
    cy: f32,
    sw: f32,
    sh: f32,
) -> Vec<MenuButton> {
    let u = ui::ui_scale_for(sw, sh);
    let n = items.len() as f32;
    let max_size = (sw * 0.88) / (n + (n - 1.0) * 0.34);
    let size = (62.0 * u).min(max_size);
    let gap = size * 0.34;
    let total = n * size + (n - 1.0) * gap;
    let mut cx = sw / 2.0 - total / 2.0 + size / 2.0;
    let mut out = Vec::with_capacity(items.len());
    for &(texture, label) in items {
        out.push(MenuButton {
            texture,
            label,
            button: ui::Button::new(texture, cx, cy, size),
        });
        cx += size + gap;
    }
    out
}

/// Welcome menu row. `with_exit` adds the desktop-only EXIT button; Android
/// has four buttons, so SETTINGS stays at [`WELCOME_SETTINGS`] either way.
pub fn welcome_layout(sw: f32, sh: f32, with_exit: bool) -> Vec<MenuButton> {
    let count = if with_exit { 5 } else { 4 };
    button_row(&WELCOME_ITEMS[..count], sh * 0.50, sw, sh)
}

/// Difficulty menu row (CLASSIC, EASY, HARD, TERRAIN, BACK).
pub fn difficulty_layout(sw: f32, sh: f32) -> Vec<MenuButton> {
    button_row(&DIFFICULTY_ITEMS, sh * 0.52, sw, sh)
}

/// Full settings-screen geometry: panel, three slider rows, PARTICLES toggle
/// and the bottom-right Back button.
pub struct SettingsLayout {
    pub panel: Rect,
    /// Panel-local scale factor (`su`) used by labels.
    pub su: f32,
    pub row_x: f32,
    pub slider_w: f32,
    pub slider_y: f32,
    pub slider_font: u16,
    /// PARTICLES checkbox box (top-left based, before the toggle's padded hit
    /// area is added by `ui::toggle`).
    pub toggle: Rect,
    pub toggle_font: u16,
    pub back: ui::Button,
}

/// Pure settings layout for the given logical screen size.
pub fn settings_layout(sw: f32, sh: f32) -> SettingsLayout {
    let u = ui::ui_scale_for(sw, sh);
    let panel_w = (500.0 * u).min(sw * 0.84);
    let panel_h = (290.0 * u).min(sh * 0.84);
    let su = (panel_h / 290.0).min(panel_w / 500.0);
    let panel = Rect::new(
        sw / 2.0 - panel_w / 2.0,
        sh / 2.0 - panel_h / 2.0,
        panel_w,
        panel_h,
    );
    let row_x = panel.x + 34.0 * su;
    let slider_w = panel_w - 68.0 * su;
    let slider_y = panel.y + 52.0 * su;
    let slider_font = (13.0 * su).max(9.0) as u16;
    let toggle_font = (13.0 * su).max(9.0) as u16;
    let toggle_y = panel.y + 232.0 * su + 4.0 * su;
    let toggle_side = ui::toggle_box_size(toggle_font);
    let toggle = Rect::new(row_x, toggle_y, toggle_side, toggle_side);
    let btn_s = (56.0 * u).min(sh * 0.16);
    let back = ui::Button::new(
        "button_prev.png",
        sw - btn_s * 0.72,
        sh - btn_s * 0.72,
        btn_s,
    );
    SettingsLayout {
        panel,
        su,
        row_x,
        slider_w,
        slider_y,
        slider_font,
        toggle,
        toggle_font,
        back,
    }
}

/// HUD pause glyph geometry `(cx, cy, size)` in the bottom-right corner.
pub fn pause_button_layout(sw: f32, sh: f32) -> (f32, f32, f32) {
    let u = ui::ui_scale_for(sw, sh);
    let size = (38.0 * u).max(30.0);
    let margin = (10.0 * u).max(8.0);
    (sw - size / 2.0 - margin, sh - size / 2.0 - margin, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visual_rect(button: &ui::Button) -> Rect {
        Rect::new(
            button.cx - button.size / 2.0,
            button.cy - button.size / 2.0,
            button.size,
            button.size,
        )
    }

    fn assert_inside(rect: Rect, sw: f32, sh: f32) {
        assert!(
            rect.x >= 0.0 && rect.y >= 0.0 && rect.x + rect.w <= sw && rect.y + rect.h <= sh,
            "rect {rect:?} escapes {sw}x{sh}"
        );
    }

    fn assert_row_inside_and_disjoint(buttons: &[MenuButton], sw: f32, sh: f32) {
        for item in buttons {
            // The visual box and the padded hit box are both on-screen.
            assert_inside(visual_rect(&item.button), sw, sh);
            assert_inside(item.button.rect(), sw, sh);
        }
        for pair in buttons.windows(2) {
            let left = visual_rect(&pair[0].button);
            let right = visual_rect(&pair[1].button);
            assert!(
                left.x + left.w <= right.x,
                "visual button boxes overlap: {left:?} vs {right:?}"
            );
        }
    }

    #[test]
    fn welcome_layout_640x360_has_stable_centers() {
        let buttons = welcome_layout(640.0, 360.0, false);
        assert_eq!(buttons.len(), 4, "Android welcome row has no EXIT");
        assert_row_inside_and_disjoint(&buttons, 640.0, 360.0);

        let play = &buttons[WELCOME_PLAY].button;
        let settings = &buttons[WELCOME_SETTINGS].button;
        assert!((play.cx - 226.535).abs() < 0.01, "play cx {}", play.cx);
        assert!((play.cy - 180.0).abs() < 0.01, "play cy {}", play.cy);
        assert!((play.size - 46.5).abs() < 0.01, "play size {}", play.size);
        assert!(
            (settings.cx - 413.465).abs() < 0.01,
            "settings cx {}",
            settings.cx
        );
        assert!((settings.cy - 180.0).abs() < 0.01);
    }

    #[test]
    fn welcome_layout_desktop_adds_exit_after_settings() {
        let buttons = welcome_layout(640.0, 360.0, true);
        assert_eq!(buttons.len(), 5);
        assert_eq!(buttons[WELCOME_PLAY].label, "PLAY");
        assert_eq!(buttons[WELCOME_SETTINGS].label, "SETTINGS");
        assert_eq!(buttons[4].label, "EXIT");
        assert_row_inside_and_disjoint(&buttons, 640.0, 360.0);
    }

    #[test]
    fn difficulty_layout_640x360_easy_center() {
        let buttons = difficulty_layout(640.0, 360.0);
        assert_eq!(buttons.len(), 5);
        assert_eq!(buttons[DIFFICULTY_EASY].label, "EASY");
        assert_row_inside_and_disjoint(&buttons, 640.0, 360.0);
        let easy = &buttons[DIFFICULTY_EASY].button;
        assert!((easy.cx - 257.69).abs() < 0.01, "easy cx {}", easy.cx);
        assert!((easy.cy - 187.2).abs() < 0.01, "easy cy {}", easy.cy);
    }

    #[test]
    fn settings_layout_640x360_widgets_are_inside_the_screen() {
        let l = settings_layout(640.0, 360.0);
        assert_inside(l.panel, 640.0, 360.0);
        assert_inside(l.toggle, 640.0, 360.0);
        assert_inside(l.back.rect(), 640.0, 360.0);
        // Toggle box sits inside the panel, above the panel's bottom edge.
        assert!(l.toggle.y + l.toggle.h <= l.panel.y + l.panel.h);
        assert!((l.toggle.center().x - 166.0).abs() < 0.01);
        assert!((l.toggle.center().y - 256.25).abs() < 0.01);
        assert!((l.back.cx - 609.76).abs() < 0.01);
        assert!((l.back.cy - 329.76).abs() < 0.01);
    }

    #[test]
    fn portrait_letterboxed_layout_stays_inside_320x640() {
        let welcome = welcome_layout(320.0, 640.0, false);
        assert_row_inside_and_disjoint(&welcome, 320.0, 640.0);

        let difficulty = difficulty_layout(320.0, 640.0);
        assert_row_inside_and_disjoint(&difficulty, 320.0, 640.0);

        let settings = settings_layout(320.0, 640.0);
        assert_inside(settings.panel, 320.0, 640.0);
        assert_inside(settings.toggle, 320.0, 640.0);
        assert_inside(settings.back.rect(), 320.0, 640.0);

        let (pcx, pcy, size) = pause_button_layout(320.0, 640.0);
        assert_inside(
            Rect::new(pcx - size / 2.0, pcy - size / 2.0, size, size),
            320.0,
            640.0,
        );
    }

    #[test]
    fn pause_button_layout_640x360_matches_hud_math() {
        let (cx, cy, size) = pause_button_layout(640.0, 360.0);
        assert!((cx - 617.0).abs() < 0.01, "pause cx {cx}");
        assert!((cy - 337.0).abs() < 0.01, "pause cy {cy}");
        assert!((size - 30.0).abs() < 0.01, "pause size {size}");
    }
}
