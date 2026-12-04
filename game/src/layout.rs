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

/// One settings slider row. `label_y` is the top of the label cell (the text
/// baseline is `label_y + font_size`); `track` is the drawn rail/bar and `hit`
/// is the full drag/tap area, which is wider and taller than the rail.
pub struct SettingsSlider {
    pub label_y: f32,
    pub track: Rect,
    pub hit: Rect,
    pub font: u16,
}

/// Full settings-screen geometry.
///
/// Six uniform slots stack inside the panel below the title:
/// 1. MASTER VOLUME slider
/// 2. MUSIC VOLUME slider
/// 3. SFX VOLUME slider
/// 4. PARTICLES toggle (hit rect spans the whole label)
/// 5. TAP TIME slider (150..=700 ms; see [`TAP_TIME_MIN`]/[`TAP_TIME_MAX`])
/// 6. PARTICLE DENSITY stepper (0..=4; see [`PARTICLE_DENSITY_MIN`]/[`PARTICLE_DENSITY_MAX`])
///
/// then the bottom-right Back button. Every value is derived from the panel
/// interior, so rows compress/grow with the screen and never overlap or drift
/// off-screen at 320x240, 480x320, 640x336 or any larger viewport. Existing
/// widgets keep their fields/names; the two new rows are purely additive.
pub struct SettingsLayout {
    pub panel: Rect,
    /// Panel-local scale factor (`su`) used by labels.
    pub su: f32,
    pub row_x: f32,
    pub slider_w: f32,
    /// Three rows, top to bottom: master, music, sfx volume.
    pub sliders: [SettingsSlider; 3],
    /// PARTICLES checkbox box as drawn.
    pub toggle_box: Rect,
    /// PARTICLES clickable rect: disjoint from sliders and spans the drawn
    /// checkbox plus the whole label to its right. Centered vertically with
    /// the checkbox; `toggle_box` is unchanged.
    pub toggle_hit: Rect,
    pub toggle_font: u16,
    /// TAP TIME slider row (150..=700 ms), directly below PARTICLES.
    pub tap_slider: SettingsSlider,
    /// PARTICLE DENSITY stepper row (0..=4), directly below TAP TIME.
    pub particle_stepper: ParticleStepper,
    pub back: ui::Button,
}

/// One discrete stepper row: a label plus `-` / `+` buttons around a value.
/// Geometry produced by [`settings_layout`]; drawn by `ui::stepper_at`.
pub struct ParticleStepper {
    /// Top of the label cell (text baseline is `label_y + font`).
    pub label_y: f32,
    /// Left edge of the label.
    pub label_x: f32,
    pub font: u16,
    /// Inclusive lower bound (0).
    pub min: u8,
    /// Inclusive upper bound (4).
    pub max: u8,
    /// `-` (decrease) button rect.
    pub minus: Rect,
    /// `+` (increase) button rect.
    pub plus: Rect,
    /// Center point for the current-value text between the buttons.
    pub value_center: (f32, f32),
}

/// TAP TIME slider minimum (ms).
pub const TAP_TIME_MIN: u32 = 150;
/// TAP TIME slider maximum (ms).
pub const TAP_TIME_MAX: u32 = 700;
/// PARTICLE DENSITY stepper minimum.
pub const PARTICLE_DENSITY_MIN: u8 = 0;
/// PARTICLE DENSITY stepper maximum.
pub const PARTICLE_DENSITY_MAX: u8 = 4;
/// Settings slot count (3 volume + toggle + tap + density).
const SETTINGS_SLOTS: usize = 6;
/// Slot index of the PARTICLES toggle.
const SLOT_PARTICLES_TOGGLE: usize = 3;
/// Slot index of the TAP TIME slider.
const SLOT_TAP_TIME: usize = 4;
/// Slot index of the PARTICLE DENSITY stepper.
const SLOT_PARTICLE_DENSITY: usize = 5;
/// Base panel height the `su` scale is computed against.
const SETTINGS_PANEL_BASE_H: f32 = 424.0;

/// Pure settings layout for the given logical screen size.
pub fn settings_layout(sw: f32, sh: f32) -> SettingsLayout {
    let u = ui::ui_scale_for(sw, sh);
    let btn_s = (56.0 * u).min(sh * 0.16);
    let back_pad = btn_s * 0.72;
    let back_cx = sw - back_pad;
    let back_cy = sh - back_pad;

    // Back button (bottom-right), with the same padding `Button::rect` uses,
    // so we can keep the panel clear of its clickable area.
    let back_btn_pad = (btn_s * 0.16).max(5.0);
    let margin = (8.0 * u).max(6.0);

    // Panel: scaled, never wider than 84% of the screen, always clear of the
    // Back button's padded hit rect, always inside the viewport.
    let panel_w = (500.0 * u)
        .min(sw * 0.84)
        .min(sw - 2.44 * btn_s - 2.0 * back_btn_pad - 4.0)
        .max(80.0);
    let panel_h = (SETTINGS_PANEL_BASE_H * u)
        .min(sh * 0.92)
        .min(sh - 2.0 * margin)
        .max(80.0);
    let panel_x = ((sw - panel_w) / 2.0).clamp(margin, (sw - margin - panel_w).max(margin));
    let panel_y = ((sh - panel_h) / 2.0).clamp(margin, (sh - margin - panel_h).max(margin));
    let panel = Rect::new(panel_x, panel_y, panel_w, panel_h);

    let su = (panel_w / 500.0).min(panel_h / SETTINGS_PANEL_BASE_H);
    let row_x = panel.x + 34.0 * su;
    let slider_w = panel_w - 68.0 * su;
    let label_font = (13.0 * su).max(9.0) as u16;
    let toggle_font = label_font;
    let track_h = (10.0 * u).max(5.0);

    // Uniform slot pitch inside the panel below the title.
    let content_top = panel.y + 50.0 * su;
    let content_bottom = panel.y + panel_h - 10.0 * su;
    let pitch = ((content_bottom - content_top) / SETTINGS_SLOTS as f32).max(0.0);

    let slot_top = |i: usize| content_top + pitch * i as f32;

    let slider_slot = |i: usize| {
        let label_y = slot_top(i);
        let track_y = label_y + label_font as f32 + 5.0 * u;
        SettingsSlider {
            label_y,
            track: Rect::new(row_x, track_y, slider_w, track_h),
            hit: Rect::new(row_x - 14.0, track_y - 4.0, slider_w + 28.0, track_h + 8.0),
            font: label_font,
        }
    };

    let sliders = [slider_slot(0), slider_slot(1), slider_slot(2)];

    // Slot 3: PARTICLES toggle. Box at left; clickable rect spans the whole
    // label ("PARTICLES") to its right plus padding, clamped inside the panel.
    let toggle_side = ui::toggle_box_size(toggle_font);
    let toggle_cy = slot_top(SLOT_PARTICLES_TOGGLE) + pitch / 2.0;
    let toggle_cx = row_x + toggle_side / 2.0;
    let toggle_box = Rect::new(
        toggle_cx - toggle_side / 2.0,
        toggle_cy - toggle_side / 2.0,
        toggle_side,
        toggle_side,
    );
    let label_x = toggle_box.x + toggle_box.w + 10.0;
    let label_w = approx_text_width("PARTICLES", toggle_font);
    let hit_pad_x = (8.0 * su).max(8.0);
    let hit_pad_y = (8.0 * su).max(8.0);
    let hit_right = (label_x + label_w)
        .max(toggle_box.x + toggle_box.w)
        .min(panel.x + panel.w - 4.0);
    let toggle_hit = Rect::new(
        toggle_box.x - hit_pad_x,
        toggle_cy - (toggle_side + 2.0 * hit_pad_y) / 2.0,
        hit_right - (toggle_box.x - hit_pad_x),
        toggle_side + 2.0 * hit_pad_y,
    );

    // Slot 4: TAP TIME slider.
    let tap_slider = slider_slot(SLOT_TAP_TIME);

    // Slot 5: PARTICLE DENSITY stepper, right-aligned block of `- value +`.
    let stepper_font = label_font;
    let step_btn = (toggle_side.max(18.0)).min(pitch * 0.55);
    let value_w = (stepper_font as f32 * 3.0).max(28.0);
    let step_gap = 4.0;
    let block_w = step_btn * 2.0 + value_w + step_gap * 2.0;
    let block_right = panel.x + panel_w - 34.0 * su;
    let block_left = (block_right - block_w).max(row_x);
    let stepper_cy = slot_top(SLOT_PARTICLE_DENSITY) + pitch / 2.0;
    let particle_stepper = ParticleStepper {
        label_y: slot_top(SLOT_PARTICLE_DENSITY),
        label_x: row_x,
        font: stepper_font,
        min: PARTICLE_DENSITY_MIN,
        max: PARTICLE_DENSITY_MAX,
        minus: Rect::new(block_left, stepper_cy - step_btn / 2.0, step_btn, step_btn),
        plus: Rect::new(
            block_left + step_btn + value_w + step_gap * 2.0,
            stepper_cy - step_btn / 2.0,
            step_btn,
            step_btn,
        ),
        value_center: (block_left + step_btn + step_gap + value_w / 2.0, stepper_cy),
    };

    let back = ui::Button::new("button_prev.png", back_cx, back_cy, btn_s);
    SettingsLayout {
        panel,
        su,
        row_x,
        slider_w,
        sliders,
        toggle_box,
        toggle_hit,
        toggle_font,
        tap_slider,
        particle_stepper,
        back,
    }
}

/// Conservative rendered-width estimate for layout-only label sizing
/// (layout has no font handle; hit rects are generous, never tight).
fn approx_text_width(text: &str, font_size: u16) -> f32 {
    text.chars().count() as f32 * font_size as f32 * 0.7
}

/// Maximum rows drawn on the highscores screen; extra rows are clipped.
pub const HIGHSCORES_MAX_ROWS: usize = 10;

/// Highscores screen geometry: title band, a clipped list of at most
/// [`HIGHSCORES_MAX_ROWS`] rows that never overdraws the bottom-right Back
/// button, and the Back button itself.
pub struct HighscoresLayout {
    pub panel: Rect,
    pub title_y: f32,
    pub title_font: u16,
    /// First row baseline.
    pub list_top: f32,
    /// Vertical advance per row.
    pub row_step: f32,
    /// Rows below this baseline are clipped; never overlap `back`.
    pub list_bottom: f32,
    /// Maximum number of rows to draw (10).
    pub max_rows: usize,
    pub font: u16,
    pub back: ui::Button,
}

/// Pure highscores layout for the given logical screen size.
pub fn highscores_layout(sw: f32, sh: f32) -> HighscoresLayout {
    let u = ui::ui_scale_for(sw, sh);
    let margin = (16.0 * u).max(8.0);
    let btn_s = (56.0 * u).min(sh * 0.16);
    let back = ui::Button::new(
        "button_prev.png",
        sw - btn_s * 0.72,
        sh - btn_s * 0.72,
        btn_s,
    );
    let title_font = (24.0 * u).max(14.0) as u16;
    let font = (12.0 * u).max(9.0) as u16;
    let title_y = sh * 0.12;
    let list_top = sh * 0.22;
    // Bottom edge clears the Back button's padded hit rect.
    let back_top = back.cy - back.size / 2.0 - (back.size * 0.16).max(5.0);
    let list_bottom = (back_top - margin).max(list_top);
    let panel = Rect::new(
        margin,
        title_y,
        sw - 2.0 * margin,
        (list_bottom - title_y).max(0.0),
    );
    // Ten rows always fit between list_top and list_bottom; never overdraw Back.
    let row_step = (((list_bottom - list_top) / HIGHSCORES_MAX_ROWS as f32).max(1.0)).min(26.0 * u);
    HighscoresLayout {
        panel,
        title_y,
        title_font,
        list_top,
        row_step,
        list_bottom,
        max_rows: HIGHSCORES_MAX_ROWS,
        font,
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

    /// Strict overlap: shared edges are fine, shared area is not.
    fn intersects(a: Rect, b: Rect) -> bool {
        let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        w > 1e-4 && h > 1e-4
    }

    fn assert_disjoint(a: Rect, b: Rect, what: &str) {
        assert!(!intersects(a, b), "{what} overlap: {a:?} vs {b:?}");
    }

    /// Every settings widget must be on-screen, inside the panel, and its
    /// interactive rect must not overlap another interactive rect.
    fn assert_settings_layout_ok(sw: f32, sh: f32) {
        let l = settings_layout(sw, sh);
        assert_inside(l.panel, sw, sh);
        assert!(
            l.panel.x >= 0.0 && l.panel.y >= 0.0,
            "panel must be clamped into the safe area at {sw}x{sh}"
        );
        assert!(
            l.row_x >= l.panel.x && l.row_x + l.slider_w <= l.panel.x + l.panel.w,
            "slider row x-range escapes the panel at {sw}x{sh}: row_x={} w={} panel={:?}",
            l.row_x,
            l.slider_w,
            l.panel
        );

        for (i, row) in l.sliders.iter().enumerate() {
            assert_inside(row.track, sw, sh);
            assert_inside(row.hit, sw, sh);
            // Track, label cell and drag band stay inside the panel.
            assert!(
                row.track.x >= l.panel.x
                    && row.track.x + row.track.w <= l.panel.x + l.panel.w
                    && row.track.y >= l.panel.y
                    && row.track.y + row.track.h <= l.panel.y + l.panel.h,
                "slider {i} track escapes the panel at {sw}x{sh}: {:?}",
                row.track
            );
            assert!(
                row.hit.x >= l.panel.x
                    && row.hit.x + row.hit.w <= l.panel.x + l.panel.w
                    && row.hit.y >= l.panel.y
                    && row.hit.y + row.hit.h <= l.panel.y + l.panel.h,
                "slider {i} hit band escapes the panel at {sw}x{sh}: {:?}",
                row.hit
            );
            assert!(
                row.label_y >= l.panel.y
                    && row.label_y + row.font as f32 <= row.track.y
                    && row.label_y + row.font as f32 <= l.panel.y + l.panel.h,
                "slider {i} label cell escapes the panel at {sw}x{sh}: label_y={} font={}",
                row.label_y,
                row.font
            );
            assert!(
                row.hit.h >= row.track.h,
                "slider {i} drag band must cover the track height"
            );
            assert!(
                row.hit.w >= row.track.w,
                "slider {i} drag band must cover the track width"
            );
        }

        for (i, a) in l.sliders.iter().enumerate() {
            for (j, b) in l.sliders.iter().enumerate().skip(i + 1) {
                assert_disjoint(a.hit, b.hit, &format!("sliders {i}/{j} drag bands"));
                assert_disjoint(a.track, b.track, &format!("sliders {i}/{j} tracks"));
                assert_disjoint(
                    a.hit,
                    b.track,
                    &format!("slider {i} drag band vs slider {j} track"),
                );
            }
        }

        assert_inside(l.toggle_box, sw, sh);
        assert_inside(l.toggle_hit, sw, sh);
        assert!(
            l.toggle_box.x >= l.panel.x
                && l.toggle_box.x + l.toggle_box.w <= l.panel.x + l.panel.w
                && l.toggle_box.y >= l.panel.y
                && l.toggle_box.y + l.toggle_box.h <= l.panel.y + l.panel.h,
            "toggle box escapes the panel at {sw}x{sh}: {:?}",
            l.toggle_box
        );
        assert!(
            l.toggle_hit.x >= l.panel.x
                && l.toggle_hit.x + l.toggle_hit.w <= l.panel.x + l.panel.w
                && l.toggle_hit.y >= l.panel.y
                && l.toggle_hit.y + l.toggle_hit.h <= l.panel.y + l.panel.h,
            "toggle hit rect escapes the panel at {sw}x{sh}: {:?}",
            l.toggle_hit
        );
        // The clickable toggle is vertically centered on the drawn box, and
        // (v1.1 hardening) spans the whole label: it is at least as wide as
        // box + label offset, so tapping the label text toggles.
        let tb = l.toggle_box.center();
        let th = l.toggle_hit.center();
        assert!(
            (tb.y - th.y).abs() < 0.01,
            "toggle hit not vertically centered on box at {sw}x{sh}"
        );
        assert!(
            l.toggle_hit.x <= l.toggle_box.x
                && l.toggle_hit.x + l.toggle_hit.w >= l.toggle_box.x + l.toggle_box.w,
            "toggle hit must cover the drawn box at {sw}x{sh}"
        );
        assert!(
            l.toggle_hit.w > l.toggle_box.w,
            "toggle hit rect must be widened past the box to cover the label at {sw}x{sh}"
        );
        assert!(
            l.toggle_hit.contains(tb),
            "toggle hit must contain the drawn box center at {sw}x{sh}"
        );
        // The clickable toggle must stay clear of every slider drag band.
        for (i, row) in l.sliders.iter().enumerate() {
            assert_disjoint(
                l.toggle_hit,
                row.hit,
                &format!("toggle vs slider {i} drag band"),
            );
            assert_disjoint(
                l.toggle_box,
                row.track,
                &format!("toggle box vs slider {i} track"),
            );
        }

        // --- v1.1 additive rows: TAP TIME slider + PARTICLE DENSITY stepper.
        let tap = &l.tap_slider;
        assert_inside(tap.track, sw, sh);
        assert_inside(tap.hit, sw, sh);
        assert!(
            tap.track.x >= l.panel.x
                && tap.track.x + tap.track.w <= l.panel.x + l.panel.w
                && tap.track.y >= l.panel.y
                && tap.track.y + tap.track.h <= l.panel.y + l.panel.h,
            "tap slider track escapes the panel at {sw}x{sh}: {:?}",
            tap.track
        );
        assert!(tap.hit.h >= tap.track.h && tap.hit.w >= tap.track.w);
        assert!(tap.label_y + tap.font as f32 <= tap.track.y);
        // TAP TIME sits below PARTICLES.
        assert_disjoint(tap.hit, l.toggle_hit, "tap slider vs toggle");
        for (i, row) in l.sliders.iter().enumerate() {
            assert_disjoint(tap.hit, row.hit, &format!("tap slider vs slider {i}"));
        }

        let st = &l.particle_stepper;
        assert_eq!(st.min, PARTICLE_DENSITY_MIN);
        assert_eq!(st.max, PARTICLE_DENSITY_MAX);
        assert_inside(st.minus, sw, sh);
        assert_inside(st.plus, sw, sh);
        assert!(
            st.minus.x >= l.panel.x
                && st.plus.x + st.plus.w <= l.panel.x + l.panel.w
                && st.minus.y >= l.panel.y
                && st.minus.y + st.minus.h <= l.panel.y + l.panel.h
                && st.plus.y >= l.panel.y
                && st.plus.y + st.plus.h <= l.panel.y + l.panel.h,
            "stepper escapes the panel at {sw}x{sh}"
        );
        assert_disjoint(st.minus, st.plus, "stepper - vs +");
        assert_disjoint(st.minus, tap.hit, "stepper - vs tap slider");
        assert_disjoint(st.plus, tap.hit, "stepper + vs tap slider");
        assert_disjoint(st.minus, l.toggle_hit, "stepper - vs toggle");
        assert_disjoint(st.plus, l.toggle_hit, "stepper + vs toggle");
        for (i, row) in l.sliders.iter().enumerate() {
            assert_disjoint(st.minus, row.hit, &format!("stepper - vs slider {i}"));
            assert_disjoint(st.plus, row.hit, &format!("stepper + vs slider {i}"));
        }

        // Back button: visual and padded hit rect on-screen, clear of the panel
        // and every settings widget.
        let back = visual_rect(&l.back);
        assert_inside(back, sw, sh);
        assert_inside(l.back.rect(), sw, sh);
        assert_disjoint(back, l.panel, "back button vs panel");
        assert_disjoint(l.back.rect(), l.panel, "back hit vs panel");
        for (i, row) in l.sliders.iter().enumerate() {
            assert_disjoint(l.back.rect(), row.hit, &format!("back vs slider {i}"));
        }
        assert_disjoint(l.back.rect(), l.toggle_hit, "back vs toggle");
        assert_disjoint(l.back.rect(), tap.hit, "back vs tap slider");
        assert_disjoint(l.back.rect(), st.minus, "back vs stepper -");
        assert_disjoint(l.back.rect(), st.plus, "back vs stepper +");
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
            assert!(
                !intersects(pair[0].button.rect(), pair[1].button.rect()),
                "padded button hit boxes overlap: {:?} vs {:?}",
                pair[0].button.rect(),
                pair[1].button.rect()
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

    /// Widths/heights required by the responsive-layout contract, plus the
    /// 640x336 probe surface that exposed the overlap and a portrait fallback.
    const LAYOUT_SIZES: &[(f32, f32)] = &[
        (320.0, 240.0),
        (480.0, 320.0),
        (640.0, 336.0),
        (480.0, 300.0),
        (480.0, 336.0),
        (480.0, 360.0),
        (480.0, 400.0),
        (480.0, 480.0),
        (640.0, 300.0),
        (640.0, 336.0),
        (640.0, 360.0),
        (640.0, 400.0),
        (640.0, 480.0),
        (854.0, 300.0),
        (854.0, 336.0),
        (854.0, 360.0),
        (854.0, 400.0),
        (854.0, 480.0),
        (1280.0, 300.0),
        (1280.0, 336.0),
        (1280.0, 360.0),
        (1280.0, 400.0),
        (1280.0, 480.0),
        (320.0, 640.0),
        (1280.0, 720.0),
    ];

    #[test]
    fn settings_layout_640x360_widgets_are_inside_the_screen() {
        let l = settings_layout(640.0, 360.0);
        assert_settings_layout_ok(640.0, 360.0);
        // Toggle box sits inside the panel.
        assert!(l.toggle_box.y + l.toggle_box.h <= l.panel.y + l.panel.h);
        // Back stays anchored to the bottom-right corner (probe-stable).
        let btn = (56.0 * ui::ui_scale_for(640.0, 360.0)).min(360.0 * 0.16);
        assert!((l.back.cx - (640.0 - btn * 0.72)).abs() < 0.01);
        assert!((l.back.cy - (360.0 - btn * 0.72)).abs() < 0.01);
        assert!((l.back.size - btn).abs() < 0.01);
    }

    #[test]
    fn settings_layout_has_no_overlaps_or_offscreen_widgets() {
        for &(sw, sh) in LAYOUT_SIZES {
            assert_settings_layout_ok(sw, sh);
        }
    }

    #[test]
    fn settings_640x336_toggle_center_is_outside_the_sfx_slider() {
        let l = settings_layout(640.0, 336.0);
        let sfx = &l.sliders[2];
        let toggle_center = l.toggle_box.center();
        assert!(
            !sfx.hit.contains(toggle_center),
            "toggle center {toggle_center:?} is inside the sfx drag band {:?}",
            sfx.hit
        );
        assert!(
            !sfx.track.contains(toggle_center),
            "toggle center {toggle_center:?} is inside the sfx track {:?}",
            sfx.track
        );
        let gap = l.toggle_hit.y - (sfx.hit.y + sfx.hit.h);
        assert!(
            gap >= 6.0,
            "toggle clickable rect must stay clear of the sfx drag band (gap {gap})"
        );
    }

    /// Insets/jank can settle one frame after the probe is written. A center
    /// produced at 640x336 and consumed at 640x360 (or vice versa) must still
    /// land on the toggle and clear of every slider band.
    #[test]
    fn settings_toggle_center_survives_a_336_to_360_viewport_step() {
        let short = settings_layout(640.0, 336.0);
        let full = settings_layout(640.0, 360.0);

        for (from, to) in [(&short, &full), (&full, &short)] {
            let center = from.toggle_box.center();
            assert!(
                to.toggle_hit.contains(center),
                "toggle center {center:?} missed the neighbouring layout's clickable rect {:?}",
                to.toggle_hit
            );
            for (i, row) in to.sliders.iter().enumerate() {
                assert!(
                    !row.hit.contains(center),
                    "toggle center {center:?} landed in slider {i} drag band {:?}",
                    row.hit
                );
            }
        }
    }

    #[test]
    fn menu_and_hud_layouts_fit_short_viewports() {
        for &(sw, sh) in LAYOUT_SIZES {
            assert_row_inside_and_disjoint(&welcome_layout(sw, sh, false), sw, sh);
            assert_row_inside_and_disjoint(&welcome_layout(sw, sh, true), sw, sh);
            assert_row_inside_and_disjoint(&difficulty_layout(sw, sh), sw, sh);

            let (cx, cy, size) = pause_button_layout(sw, sh);
            assert_inside(
                Rect::new(cx - size / 2.0, cy - size / 2.0, size, size),
                sw,
                sh,
            );
            assert_inside(ui::pause_button_rect(cx, cy, size), sw, sh);
        }
    }

    #[test]
    fn portrait_letterboxed_layout_stays_inside_320x640() {
        let welcome = welcome_layout(320.0, 640.0, false);
        assert_row_inside_and_disjoint(&welcome, 320.0, 640.0);

        let difficulty = difficulty_layout(320.0, 640.0);
        assert_row_inside_and_disjoint(&difficulty, 320.0, 640.0);

        assert_settings_layout_ok(320.0, 640.0);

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
