//! UI toolkit: joystix text with outlines, bitmap buttons, sliders, toggles
//! and small layout helpers. Screens themselves live in `app.rs` (they need
//! full `App` access); this module is the reusable widget layer.

use macroquad::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use crate::assets::Assets;
use crate::theme;

struct TouchFrameState {
    frame_time: f64,
    active_ids: HashSet<u64>,
    touches: Vec<Touch>,
}

thread_local! {
    static TOUCH_FRAME_STATE: RefCell<TouchFrameState> = RefCell::new(TouchFrameState {
        frame_time: f64::NAN,
        active_ids: HashSet::new(),
        touches: Vec::new(),
    });
    /// Logical position where the current pointer press began. Captured lazily
    /// on the first frame the app observes the press, because held synthetic
    /// swipes may never deliver a distinct `Started` edge.
    static PRESS_ORIGIN: Cell<Option<Vec2>> = const { Cell::new(None) };
    /// Set by the first widget that activated for the current press, so the
    /// release (or an overlapping neighbour) cannot fire a second action.
    static PRESS_CLAIMED: Cell<bool> = const { Cell::new(false) };
}

/// Clear the per-press latch once no touch/mouse button remains down.
fn reset_press_latch() {
    PRESS_ORIGIN.with(|origin| origin.set(None));
    PRESS_CLAIMED.with(|claimed| claimed.set(false));
}

fn normalize_new_touch_moves(snapshot: &mut [Touch], active_ids: &HashSet<u64>) {
    for touch in snapshot {
        if touch.phase == TouchPhase::Moved && !active_ids.contains(&touch.id) {
            touch.phase = TouchPhase::Started;
        }
    }
}

/// Return a stable touch snapshot for the current rendered frame.
///
/// Android can deliver a new contact and its first move before Macroquad's
/// frame loop polls input. In that case the map contains `Moved` for a touch
/// ID the app has never seen. Promote just that first event to `Started` so
/// controls still receive the press edge; subsequent movement keeps its phase.
pub fn frame_touches() -> Vec<Touch> {
    let frame_time = get_time();
    TOUCH_FRAME_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.frame_time != frame_time {
            let mut snapshot = touches();
            normalize_new_touch_moves(&mut snapshot, &state.active_ids);
            state.active_ids = snapshot
                .iter()
                .filter(|touch| !matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled))
                .map(|touch| touch.id)
                .collect();
            state.touches = snapshot;
            state.frame_time = frame_time;
            if state.active_ids.is_empty() && !is_mouse_button_down(MouseButton::Left) {
                reset_press_latch();
            }
        }
        state.touches.clone()
    })
}

/// Pure UI scale for explicit logical screen dimensions: fits cleanly down to
/// compact 320dp phones and scales up on tablets/desktops.
pub fn ui_scale_for(sw: f32, sh: f32) -> f32 {
    let s = (sw / 800.0).min(sh / 480.0);
    s.clamp(0.55, 2.0)
}

/// Global UI scale for the current window (see [`ui_scale_for`]).
pub fn ui_scale() -> f32 {
    ui_scale_for(screen_width(), screen_height())
}

/// Convert a raw `macroquad::input::touches()` coordinate into logical screen
/// coordinates matching `screen_width()`, `screen_height()` and
/// `mouse_position()`.
///
/// Macroquad 0.4 divides `screen_width()`/`screen_height()`/`mouse_position()`
/// by `screen_dpi_scale()` (Android `DisplayMetrics.density`, typically 2–3.5),
/// whereas `touches()` returns raw physical surface pixels. Dividing by the DPI
/// scale aligns touch coordinates with the entire UI and world camera.
pub fn touch_screen_pos(raw: Vec2) -> Vec2 {
    let dpi = screen_dpi_scale().max(1.0);
    vec2(raw.x / dpi, raw.y / dpi)
}

/// Draw joystix text with a dark outline for readability on any background.
/// `(x, y)` is the left edge / baseline, exactly like `draw_text`.
pub fn draw_text_outlined(
    assets: &Assets,
    text: &str,
    x: f32,
    y: f32,
    font_size: u16,
    color: Color,
) {
    let off = (font_size as f32 * 0.07).clamp(1.0, 4.0);
    let shadow = Color::new(0.0, 0.0, 0.0, 0.85 * color.a);
    for (dx, dy) in [(-off, 0.0), (off, 0.0), (0.0, -off), (0.0, off), (off, off)] {
        draw_text_ex(
            text,
            x + dx,
            y + dy,
            TextParams {
                font: Some(&assets.font),
                font_size,
                color: shadow,
                ..Default::default()
            },
        );
    }
    draw_text_ex(
        text,
        x,
        y,
        TextParams {
            font: Some(&assets.font),
            font_size,
            color,
            ..Default::default()
        },
    );
}

/// Centered variant: `(cx, y)` centers the text horizontally at baseline `y`.
pub fn draw_text_outlined_centered(
    assets: &Assets,
    text: &str,
    cx: f32,
    y: f32,
    font_size: u16,
    color: Color,
) {
    let dims = measure_text(text, Some(&assets.font), font_size, 1.0);
    let off = (font_size as f32 * 0.07).clamp(1.0, 4.0);
    let shadow = Color::new(0.0, 0.0, 0.0, 0.85 * color.a);
    let x = cx - dims.width / 2.0;
    for (dx, dy) in [(-off, 0.0), (off, 0.0), (0.0, -off), (0.0, off), (off, off)] {
        draw_text_ex(
            text,
            x + dx,
            y + dy,
            TextParams {
                font: Some(&assets.font),
                font_size,
                color: shadow,
                ..Default::default()
            },
        );
    }
    draw_text_ex(
        text,
        x,
        y,
        TextParams {
            font: Some(&assets.font),
            font_size,
            color,
            ..Default::default()
        },
    );
}

/// Simple un-outlined text (panel labels).
pub fn text_plain(assets: &Assets, text: &str, x: f32, y: f32, font_size: u16, color: Color) {
    draw_text_ex(
        text,
        x,
        y,
        TextParams {
            font: Some(&assets.font),
            font_size,
            color,
            ..Default::default()
        },
    );
}

pub fn text_plain_centered(
    assets: &Assets,
    text: &str,
    cx: f32,
    y: f32,
    font_size: u16,
    color: Color,
) {
    let dims = measure_text(text, Some(&assets.font), font_size, 1.0);
    text_plain(assets, text, cx - dims.width / 2.0, y, font_size, color);
}

// ---------------------------------------------------------------------------
// Pointer helpers (mouse + DPI-scaled touch unified)

/// Current primary pointer position in logical screen coordinates.
pub fn pointer_pos() -> Vec2 {
    let ts = frame_touches();
    if let Some(t) = ts.iter().find(|t| t.phase == TouchPhase::Started) {
        return touch_screen_pos(t.position);
    }
    if let Some(t) = ts
        .iter()
        .rev()
        .find(|t| !matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled))
    {
        return touch_screen_pos(t.position);
    }
    if let Some(t) = ts.last() {
        return touch_screen_pos(t.position);
    }
    mouse_position().into()
}

/// Logical screen position where a press began this frame, if any.
pub fn pointer_pressed_pos() -> Option<Vec2> {
    let ts = frame_touches();
    if !ts.is_empty() {
        return ts
            .iter()
            .find(|t| t.phase == TouchPhase::Started)
            .map(|t| touch_screen_pos(t.position));
    }
    if is_mouse_button_pressed(MouseButton::Left) {
        Some(mouse_position().into())
    } else {
        None
    }
}

/// True when the pointer just went down (touch Started / mouse Pressed).
pub fn pointer_pressed() -> bool {
    pointer_pressed_pos().is_some()
}

/// True while the pointer is held down.
pub fn pointer_down() -> bool {
    let ts = frame_touches();
    if !ts.is_empty() {
        return ts
            .iter()
            .any(|t| !matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled));
    }
    is_mouse_button_down(MouseButton::Left)
}

/// True when there are no touches (i.e. mouse hover can exist).
pub fn hover_available() -> bool {
    frame_touches().is_empty()
}

/// Logical position where the current press began, captured on the first frame
/// the app observes the press. Unlike a strict `Started` edge this also covers
/// held synthetic swipes that only surface `Moved` (or a Down shared across a
/// coalesced event batch).
fn press_origin() -> Option<Vec2> {
    PRESS_ORIGIN.with(|origin| {
        if let Some(p) = origin.get() {
            return Some(p);
        }
        // A Started touch (including a promoted first Moved) or a fresh mouse
        // press is an explicit press edge, even if the release arrived in the
        // same poll.
        if let Some(p) = pointer_pressed_pos() {
            origin.set(Some(p));
            return Some(p);
        }
        if !pointer_down() {
            return None;
        }
        let p = pointer_pos();
        origin.set(Some(p));
        Some(p)
    })
}

/// Claim the current press at most once. `inside` is whether the press origin
/// landed in this widget's rect.
fn claim_press_once(inside: bool) -> bool {
    if !inside {
        return false;
    }
    PRESS_CLAIMED.with(|claimed| {
        if claimed.get() {
            false
        } else {
            claimed.set(true);
            true
        }
    })
}

/// Press-based activation shared by every menu widget: the first widget whose
/// rect contains the press origin fires immediately, and neither the release
/// nor an overlapping neighbour can fire again for the same press.
fn clicked_simple(rect: Rect) -> bool {
    let inside = press_origin().is_some_and(|p| rect.contains(p));
    claim_press_once(inside)
}

// ---------------------------------------------------------------------------
// Bitmap button (62x62 art)

pub struct Button {
    /// Texture file name in `assets/art/`.
    pub name: &'static str,
    /// Center position (screen px).
    pub cx: f32,
    pub cy: f32,
    /// Drawn size (width = height).
    pub size: f32,
}

impl Button {
    pub fn new(name: &'static str, cx: f32, cy: f32, size: f32) -> Self {
        Self { name, cx, cy, size }
    }

    /// Generous hit rect (small screens get extra padding). The padding stays
    /// below half of `layout::button_row`'s 0.34*size gap, so neighbouring
    /// buttons never share tappable area at any supported size.
    pub fn rect(&self) -> Rect {
        let pad = (self.size * 0.16).max(5.0);
        Rect::new(
            self.cx - self.size / 2.0 - pad,
            self.cy - self.size / 2.0 - pad,
            self.size + pad * 2.0,
            self.size + pad * 2.0,
        )
    }

    pub fn hovered(&self) -> bool {
        hover_available() && self.rect().contains(pointer_pos())
    }

    pub fn clicked(&self) -> bool {
        clicked_simple(self.rect())
    }

    /// Draw with hover glow + press squash. Returns `true` when clicked/tapped.
    pub fn draw(&self, assets: &Assets) -> bool {
        let hover = self.hovered();
        let pressed = pointer_down() && self.rect().contains(pointer_pos());
        let scale = if pressed { 0.90 } else { 1.0 };
        if hover || pressed {
            let glow = assets.t("fx_glow.png");
            let gs = self.size * 1.5;
            draw_texture_ex(
                &glow,
                self.cx - gs / 2.0,
                self.cy - gs / 2.0,
                Color::new(theme::GOLD.r, theme::GOLD.g, theme::GOLD.b, 0.30),
                DrawTextureParams {
                    dest_size: Some(vec2(gs, gs)),
                    ..Default::default()
                },
            );
        }
        let tex = assets.t(self.name);
        let size = self.size * scale;
        draw_texture_ex(
            &tex,
            self.cx - size / 2.0,
            self.cy - size / 2.0,
            if hover && !pressed {
                Color::new(1.08, 1.08, 1.0, 1.0)
            } else {
                WHITE
            },
            DrawTextureParams {
                dest_size: Some(vec2(size, size)),
                ..Default::default()
            },
        );
        clicked_simple(self.rect())
    }
}

// ---------------------------------------------------------------------------
// Text buttons with panel

pub struct TextButton {
    pub label: String,
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    pub font_size: u16,
}

impl TextButton {
    pub fn new(label: impl Into<String>, cx: f32, cy: f32, w: f32, h: f32, font_size: u16) -> Self {
        Self {
            label: label.into(),
            cx,
            cy,
            w,
            h,
            font_size,
        }
    }

    pub fn rect(&self) -> Rect {
        Rect::new(
            self.cx - self.w / 2.0,
            self.cy - self.h / 2.0,
            self.w,
            self.h,
        )
    }

    pub fn hovered(&self) -> bool {
        hover_available() && self.rect().contains(pointer_pos())
    }

    /// Draw panel + label. Returns `true` when clicked/tapped.
    pub fn draw(&self, assets: &Assets) -> bool {
        let hover = self.hovered();
        let pressed = pointer_down() && self.rect().contains(pointer_pos());
        let highlight = hover || pressed;
        let rect = self.rect();
        let edge = if highlight {
            theme::GOLD
        } else {
            theme::PANEL_EDGE
        };
        draw_rect_rec(rect, theme::PANEL);
        draw_rectangle_lines(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            2.0,
            Color::new(edge.r, edge.g, edge.b, 0.9),
        );
        if highlight {
            draw_rect_rec(
                rect,
                Color::new(theme::GOLD.r, theme::GOLD.g, theme::GOLD.b, 0.14),
            );
        }
        text_plain_centered(
            assets,
            &self.label,
            self.cx,
            self.cy + self.font_size as f32 * 0.34,
            self.font_size,
            if highlight {
                theme::GOLD_SOFT
            } else {
                theme::STEEL
            },
        );
        clicked_simple(self.rect())
    }
}

// ---------------------------------------------------------------------------
// Disabled button + ranged slider + stepper

impl Button {
    /// Draw dimmed, non-interactive (e.g. Help prev/next at the ends).
    /// Never fires; reserved rect/geometry is unchanged.
    pub fn draw_disabled(&self, assets: &Assets) -> bool {
        let tex = assets.t(self.name);
        let size = self.size;
        // Dim the art so the disabled state reads clearly; never fires.
        draw_texture_ex(
            &tex,
            self.cx - size / 2.0,
            self.cy - size / 2.0,
            Color::new(1.0, 1.0, 1.0, 0.30),
            DrawTextureParams {
                dest_size: Some(vec2(size, size)),
                ..Default::default()
            },
        );
        false
    }
}

/// Draw a labeled slider with an explicit `min..=max` range. Same geometry
/// contract as [`slider_at`]; returns the new value while the pointer drags
/// inside `hit`. `value_label` is shown right-aligned instead of `N%`.
#[allow(clippy::too_many_arguments)]
pub fn slider_at_range(
    assets: &Assets,
    label: &str,
    label_y: f32,
    track: Rect,
    hit: Rect,
    value: u32,
    min: u32,
    max: u32,
    value_label: &str,
    font_size: u16,
) -> Option<u32> {
    let u = ui_scale();
    let value = value.clamp(min, max.max(min));
    let span = (max.saturating_sub(min)).max(1) as f32;
    text_plain(
        assets,
        label,
        track.x,
        label_y + font_size as f32,
        font_size,
        theme::STEEL,
    );
    let vdims = measure_text(value_label, Some(&assets.font), font_size, 1.0);
    text_plain(
        assets,
        value_label,
        track.x + track.w - vdims.width,
        label_y + font_size as f32,
        font_size,
        theme::GOLD_SOFT,
    );
    // Track.
    draw_rect_rec(
        Rect::new(track.x - 2.0, track.y - 2.0, track.w + 4.0, track.h + 4.0),
        Color::new(0.0, 0.0, 0.0, 0.5),
    );
    draw_rect_rec(track, Color::new(0.25, 0.28, 0.30, 1.0));
    let frac = (value - min) as f32 / span;
    draw_rect_rec(
        Rect::new(track.x, track.y, track.w * frac, track.h),
        theme::OLIVE_BRIGHT,
    );
    draw_rectangle_lines(
        track.x - 2.0,
        track.y - 2.0,
        track.w + 4.0,
        track.h + 4.0,
        1.5,
        theme::PANEL_EDGE,
    );
    // Handle.
    let hx = track.x + track.w * frac;
    let hy = track.y + track.h / 2.0;
    let handle_r = (11.0 * u).clamp(7.0, 14.0);
    let active = hit.contains(pointer_pos()) && pointer_down();
    draw_circle(
        hx,
        hy,
        handle_r,
        if active {
            theme::GOLD
        } else {
            theme::GOLD_SOFT
        },
    );
    draw_circle_lines(hx, hy, handle_r, 1.5, Color::new(0.0, 0.0, 0.0, 0.7));
    // Interaction: drag anywhere in the row's hit band while held.
    if pointer_down() {
        let p = pointer_pos();
        if hit.contains(p) {
            let v = ((p.x - track.x) / track.w * span + min as f32)
                .round()
                .clamp(min as f32, max.max(min) as f32) as u32;
            return Some(v);
        }
    }
    None
}

/// Direction returned by [`stepper_at`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepperChange {
    /// `-` pressed: decrease value.
    Decrease,
    /// `+` pressed: increase value.
    Increase,
}

/// Draw a discrete stepper row: label, `-` / `+` buttons and current value.
/// `value` is clamped to `min..=max` for display; the `-` button is drawn
/// disabled at `min` and `+` at `max`. Returns the requested change; the
/// caller clamps and persists.
#[allow(clippy::too_many_arguments)]
pub fn stepper_at(
    assets: &Assets,
    label: &str,
    label_x: f32,
    label_y: f32,
    minus: Rect,
    plus: Rect,
    value_center: (f32, f32),
    value: u8,
    min: u8,
    max: u8,
    font_size: u16,
) -> Option<StepperChange> {
    let value = value.clamp(min, max.max(min));
    text_plain(
        assets,
        label,
        label_x,
        label_y + font_size as f32,
        font_size,
        theme::STEEL,
    );

    let dec_ok = value > min;
    let inc_ok = value < max;
    let dim = Color::new(0.45, 0.45, 0.45, 0.6);

    let draw_btn = |rect: Rect, glyph: &str, enabled: bool| {
        draw_rect_rec(rect, Color::new(0.0, 0.0, 0.0, 0.5));
        draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0, theme::PANEL_EDGE);
        let c = rect.center();
        text_plain_centered(
            assets,
            glyph,
            c.x,
            c.y + font_size as f32 * 0.34,
            font_size,
            if enabled { theme::GOLD_SOFT } else { dim },
        );
    };
    draw_btn(minus, "-", dec_ok);
    draw_btn(plus, "+", inc_ok);

    text_plain_centered(
        assets,
        &value.to_string(),
        value_center.0,
        value_center.1 + font_size as f32 * 0.34,
        font_size,
        theme::GOLD_SOFT,
    );

    let dec_clicked = clicked_simple(minus) && dec_ok;
    let inc_clicked = clicked_simple(plus) && inc_ok;
    if dec_clicked {
        Some(StepperChange::Decrease)
    } else if inc_clicked {
        Some(StepperChange::Increase)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Slider (0..=100)

/// Draw a labeled slider using geometry produced by `layout.rs`. `label_y` is
/// the top of the label cell, `track` the drawn rail and `hit` the full drag
/// area. Returns the new value while the pointer drags inside `hit`.
pub fn slider_at(
    assets: &Assets,
    label: &str,
    label_y: f32,
    track: Rect,
    hit: Rect,
    value: u32,
    font_size: u16,
) -> Option<u32> {
    let u = ui_scale();
    text_plain(
        assets,
        label,
        track.x,
        label_y + font_size as f32,
        font_size,
        theme::STEEL,
    );
    let val_str = format!("{value}%");
    let vdims = measure_text(&val_str, Some(&assets.font), font_size, 1.0);
    text_plain(
        assets,
        &val_str,
        track.x + track.w - vdims.width,
        label_y + font_size as f32,
        font_size,
        theme::GOLD_SOFT,
    );
    // Track.
    draw_rect_rec(
        Rect::new(track.x - 2.0, track.y - 2.0, track.w + 4.0, track.h + 4.0),
        Color::new(0.0, 0.0, 0.0, 0.5),
    );
    draw_rect_rec(track, Color::new(0.25, 0.28, 0.30, 1.0));
    draw_rect_rec(
        Rect::new(track.x, track.y, track.w * value as f32 / 100.0, track.h),
        theme::OLIVE_BRIGHT,
    );
    draw_rectangle_lines(
        track.x - 2.0,
        track.y - 2.0,
        track.w + 4.0,
        track.h + 4.0,
        1.5,
        theme::PANEL_EDGE,
    );
    // Handle.
    let hx = track.x + track.w * value as f32 / 100.0;
    let hy = track.y + track.h / 2.0;
    let handle_r = (11.0 * u).clamp(7.0, 14.0);
    let active = hit.contains(pointer_pos()) && pointer_down();
    draw_circle(
        hx,
        hy,
        handle_r,
        if active {
            theme::GOLD
        } else {
            theme::GOLD_SOFT
        },
    );
    draw_circle_lines(hx, hy, handle_r, 1.5, Color::new(0.0, 0.0, 0.0, 0.7));
    // Interaction: drag anywhere in the row's hit band while held.
    if pointer_down() {
        let p = pointer_pos();
        if hit.contains(p) {
            let v = ((p.x - track.x) / track.w * 100.0)
                .round()
                .clamp(0.0, 100.0) as u32;
            return Some(v);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Toggle

/// Visual side length of the checkbox box for a toggle label font size.
pub fn toggle_box_size(font_size: u16) -> f32 {
    (font_size as f32 * 1.25).max(16.0)
}

/// Draw a toggle row using geometry produced by `layout.rs`; `box_rect` is the
/// visible checkbox and `hit` its tap area. Returns `Some(new_state)` when
/// clicked/tapped this frame.
pub fn toggle_at(
    assets: &Assets,
    label: &str,
    box_rect: Rect,
    hit: Rect,
    value: bool,
    font_size: u16,
) -> Option<bool> {
    draw_rect_rec(box_rect, Color::new(0.0, 0.0, 0.0, 0.5));
    draw_rectangle_lines(
        box_rect.x,
        box_rect.y,
        box_rect.w,
        box_rect.h,
        2.0,
        theme::PANEL_EDGE,
    );
    if value {
        draw_rect_rec(
            Rect::new(
                box_rect.x + 3.5,
                box_rect.y + 3.5,
                box_rect.w - 7.0,
                box_rect.h - 7.0,
            ),
            theme::OLIVE_BRIGHT,
        );
    }
    let clicked = clicked_simple(hit);
    text_plain(
        assets,
        label,
        box_rect.x + box_rect.w + 10.0,
        box_rect.y + box_rect.h * 0.80,
        font_size,
        theme::STEEL,
    );
    if clicked {
        Some(!value)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Panels / dim

/// Filled rectangle from a [`Rect`] (macroquad 0.4 has no `draw_rectangle_rec`).
pub fn draw_rect_rec(rect: Rect, color: Color) {
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, color);
}

pub fn draw_dim() {
    draw_rectangle(0.0, 0.0, screen_width(), screen_height(), theme::DIM);
}

pub fn draw_panel(rect: Rect) {
    draw_rect_rec(rect, theme::PANEL);
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0, theme::PANEL_EDGE);
}

/// Hit rect for the HUD pause button (shared with gameplay input so tapping
/// pause does not also fire a rocket).
pub fn pause_button_rect(cx: f32, cy: f32, size: f32) -> Rect {
    let pad = (size * 0.25).max(8.0);
    Rect::new(
        cx - size / 2.0 - pad,
        cy - size / 2.0 - pad,
        size + pad * 2.0,
        size + pad * 2.0,
    )
}

/// HUD-safe pause glyph button (small square panel with "II").
pub fn pause_button(assets: &Assets, cx: f32, cy: f32, size: f32) -> bool {
    let rect = Rect::new(cx - size / 2.0, cy - size / 2.0, size, size);
    let hit = pause_button_rect(cx, cy, size);
    draw_rect_rec(rect, Color::new(0.0, 0.0, 0.0, 0.45));
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 1.5, theme::PANEL_EDGE);
    text_plain_centered(
        assets,
        "II",
        cx,
        cy + size * 0.18,
        (size * 0.5) as u16,
        theme::STEEL,
    );
    clicked_simple(hit)
}

#[cfg(test)]
mod tests {
    use super::{claim_press_once, normalize_new_touch_moves, reset_press_latch};
    use macroquad::input::{Touch, TouchPhase};
    use macroquad::math::vec2;
    use std::collections::HashSet;

    #[test]
    fn first_moved_frame_for_new_id_becomes_press() {
        let mut snapshot = vec![Touch {
            id: 7,
            phase: TouchPhase::Moved,
            position: vec2(10.0, 20.0),
        }];

        normalize_new_touch_moves(&mut snapshot, &HashSet::new());

        assert_eq!(snapshot[0].phase, TouchPhase::Started);
    }

    #[test]
    fn existing_touch_movement_does_not_repeat_press() {
        let mut snapshot = vec![Touch {
            id: 7,
            phase: TouchPhase::Moved,
            position: vec2(10.0, 20.0),
        }];
        let active = HashSet::from([7]);

        normalize_new_touch_moves(&mut snapshot, &active);

        assert_eq!(snapshot[0].phase, TouchPhase::Moved);
    }

    #[test]
    fn press_activates_once_and_release_cannot_repeat() {
        reset_press_latch();
        assert!(!claim_press_once(false), "a press outside never activates");
        assert!(claim_press_once(true), "the first inside frame activates");
        assert!(
            !claim_press_once(true),
            "held frames and the release cannot fire twice"
        );
        reset_press_latch();
        assert!(claim_press_once(true), "the next press activates again");
        reset_press_latch();
    }
}
