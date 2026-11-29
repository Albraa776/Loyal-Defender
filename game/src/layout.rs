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

/// Full settings-screen geometry: panel, three slider rows, PARTICLES toggle
/// and the bottom-right Back button.
///
/// Every value is derived from the panel interior below the title and above
/// the bottom-anchored toggle row, so the rows compress/grow with the screen
/// instead of drifting into each other on short viewports. The toggle is
/// bottom-anchored and its clickable rect is symmetric around the drawn box,
/// keeping a clear gap from the last slider's drag band at every height.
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
    /// PARTICLES tap/drag-free click rect. Symmetric around `toggle_box`, so
    /// its center equals the box center, and disjoint from every slider `hit`.
    pub toggle_hit: Rect,
    pub toggle_font: u16,
    pub back: ui::Button,
}

/// Pure settings layout for the given logical screen size.
pub fn settings_layout(sw: f32, sh: f32) -> SettingsLayout {
    let u = ui::ui_scale_for(sw, sh);
    let panel_w = (500.0 * u).min(sw * 0.84);
    let panel_h = (290.0 * u).min(sh * 0.84);
    let su = (panel_h / 290.0).min(panel_w / 500.0);
    let panel = Rect::new((sw - panel_w) / 2.0, (sh - panel_h) / 2.0, panel_w, panel_h);
    let row_x = panel.x + 34.0 * su;
    let slider_w = panel_w - 68.0 * su;
    let label_font = (13.0 * su).max(9.0) as u16;
    let toggle_font = label_font;
    let track_h = (10.0 * u).max(6.0);

    // Toggle row is anchored to the panel bottom. Its clickable rect is
    // symmetric around the box (same center) and spans the label's first
    // characters horizontally, so the label stays easy to tap without the
    // huge fixed 260*scale hit box that used to reach into the sliders.
    let toggle_side = ui::toggle_box_size(toggle_font);
    let toggle_pad_x = (26.0 * su).max(12.0);
    let toggle_pad_y = (16.0 * su).max(8.0);
    let toggle_hit_w = toggle_side + toggle_pad_x * 2.0;
    let toggle_hit_h = toggle_side + toggle_pad_y * 2.0;
    let bottom_margin = (8.0 * su).max(4.0);
    let toggle_cx = row_x + toggle_side / 2.0;
    let toggle_cy = panel.y + panel_h - bottom_margin - toggle_hit_h / 2.0;
    let toggle_box = Rect::new(
        toggle_cx - toggle_side / 2.0,
        toggle_cy - toggle_side / 2.0,
        toggle_side,
        toggle_side,
    );
    let toggle_hit = Rect::new(
        toggle_cx - toggle_hit_w / 2.0,
        toggle_cy - toggle_hit_h / 2.0,
        toggle_hit_w,
        toggle_hit_h,
    );

    // Slider rows fill the space between the title and the toggle row. The
    // pitch comes from the actual panel interior, so it can never be smaller
    // than the drag bands it has to separate; the per-row vertical padding is
    // then capped so adjacent hit rects keep a real gap.
    let sliders_top = panel.y + 52.0 * su;
    let gap_above_toggle = (12.0 * su).max(6.0);
    let sliders_bottom = toggle_hit.y - gap_above_toggle;
    let pitch = ((sliders_bottom - sliders_top) / 3.0).max(0.0);
    let row_gap = (6.0 * su).max(3.0);
    let hit_pad_y = ((pitch - track_h - row_gap) / 2.0).clamp(0.0, 20.0);
    let sliders = std::array::from_fn(|i| {
        let label_y = sliders_top + pitch * i as f32;
        let track_y = label_y + label_font as f32 + 8.0 * u;
        SettingsSlider {
            label_y,
            track: Rect::new(row_x, track_y, slider_w, track_h),
            hit: Rect::new(
                row_x - 14.0,
                track_y - hit_pad_y,
                slider_w + 28.0,
                track_h + hit_pad_y * 2.0,
            ),
            font: label_font,
        }
    });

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
        sliders,
        toggle_box,
        toggle_hit,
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
        // Probe publishes the clickable rect; its center must be the drawn box
        // center so a probe tap always lands on the visible control.
        let tb = l.toggle_box.center();
        let th = l.toggle_hit.center();
        assert!(
            (tb.x - th.x).abs() < 0.01 && (tb.y - th.y).abs() < 0.01,
            "toggle probe center {th:?} != drawn box center {tb:?} at {sw}x{sh}"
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
        // Toggle box sits inside the panel, above the panel's bottom edge.
        assert!(l.toggle_box.y + l.toggle_box.h <= l.panel.y + l.panel.h);
        assert!((l.toggle_box.center().x - 166.0).abs() < 0.01);
        assert!((l.toggle_box.center().y - 262.75).abs() < 0.01);
        assert!((l.back.cx - 609.76).abs() < 0.01);
        assert!((l.back.cy - 329.76).abs() < 0.01);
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
