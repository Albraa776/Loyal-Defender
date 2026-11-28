//! UI toolkit: joystix text with outlines, bitmap buttons, sliders, toggles
//! and small layout helpers. Screens themselves live in `app.rs` (they need
//! full `App` access); this module is the reusable widget layer.

use macroquad::prelude::*;

use crate::assets::Assets;
use crate::theme;

/// Global UI scale: generous on small screens, bigger on large ones.
pub fn ui_scale() -> f32 {
    let s = (screen_width() / 800.0).min(screen_height() / 480.0);
    s.clamp(0.7, 2.0)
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
// Pointer helpers (mouse + touch unified)

/// Current primary pointer position (touch preferred, mouse fallback).
pub fn pointer_pos() -> Vec2 {
    let touches = touches();
    if let Some(t) = touches.last() {
        return t.position;
    }
    mouse_position().into()
}

/// True when the pointer just went down (touch Started / mouse Pressed).
pub fn pointer_pressed() -> bool {
    let touches = touches();
    for t in &touches {
        if t.phase == TouchPhase::Started {
            return true;
        }
    }
    is_mouse_button_pressed(MouseButton::Left)
}

/// True while the pointer is held down.
pub fn pointer_down() -> bool {
    !touches().is_empty() || is_mouse_button_down(MouseButton::Left)
}

/// True when there are no touches (i.e. mouse hover can exist).
pub fn hover_available() -> bool {
    touches().is_empty()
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

    /// Generous hit rect (small screens get extra padding).
    pub fn rect(&self) -> Rect {
        let pad = self.size * 0.18;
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
        pointer_pressed() && self.rect().contains(pointer_pos())
    }

    /// Draw with hover glow + press squash. Returns `clicked` for chaining.
    pub fn draw(&self, assets: &Assets) -> bool {
        let hover = self.hovered();
        let pressed = hover && pointer_down() && self.rect().contains(pointer_pos());
        let scale = if pressed { 0.90 } else { 1.0 };
        if hover {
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
        hover && clicked_simple(self.rect())
    }
}

fn clicked_simple(rect: Rect) -> bool {
    pointer_pressed() && rect.contains(pointer_pos())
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

    /// Draw panel + label. Returns `true` when clicked.
    pub fn draw(&self, assets: &Assets) -> bool {
        let hover = self.hovered();
        let rect = self.rect();
        let edge = if hover {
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
        if hover {
            draw_rect_rec(
                rect,
                Color::new(theme::GOLD.r, theme::GOLD.g, theme::GOLD.b, 0.10),
            );
        }
        text_plain_centered(
            assets,
            &self.label,
            self.cx,
            self.cy + self.font_size as f32 * 0.34,
            self.font_size,
            if hover {
                theme::GOLD_SOFT
            } else {
                theme::STEEL
            },
        );
        pointer_pressed() && self.rect().contains(pointer_pos())
    }
}

// ---------------------------------------------------------------------------
// Slider (0..=100)

/// Draw a labeled slider. Returns the new value while the pointer drags it.
#[allow(clippy::too_many_arguments)]
pub fn slider(
    assets: &Assets,
    label: &str,
    x: f32,
    y: f32,
    w: f32,
    value: u32,
    font_size: u16,
) -> Option<u32> {
    let track_h = 10.0;
    let track_y = y + font_size as f32 + 10.0;
    text_plain(
        assets,
        label,
        x,
        y + font_size as f32,
        font_size,
        theme::STEEL,
    );
    text_plain(
        assets,
        &format!("{value}"),
        x + w - 30.0,
        y + font_size as f32,
        font_size,
        theme::GOLD_SOFT,
    );
    // Track.
    let trect = Rect::new(x, track_y, w, track_h);
    draw_rect_rec(
        Rect::new(x - 2.0, track_y - 2.0, w + 4.0, track_h + 4.0),
        Color::new(0.0, 0.0, 0.0, 0.5),
    );
    draw_rect_rec(trect, Color::new(0.25, 0.28, 0.30, 1.0));
    draw_rect_rec(
        Rect::new(x, track_y, w * value as f32 / 100.0, track_h),
        theme::OLIVE_BRIGHT,
    );
    draw_rectangle_lines(
        x - 2.0,
        track_y - 2.0,
        w + 4.0,
        track_h + 4.0,
        1.5,
        theme::PANEL_EDGE,
    );
    // Handle.
    let hx = x + w * value as f32 / 100.0;
    let hy = track_y + track_h / 2.0;
    let grab = Rect::new(hx - 22.0, track_y - 18.0, 44.0, track_h + 36.0);
    let active = grab.contains(pointer_pos()) && pointer_down();
    draw_circle(
        hx,
        hy,
        11.0,
        if active {
            theme::GOLD
        } else {
            theme::GOLD_SOFT
        },
    );
    draw_circle_lines(hx, hy, 11.0, 1.5, Color::new(0.0, 0.0, 0.0, 0.7));
    // Interaction: drag anywhere on the track while held.
    if pointer_down() {
        let p = pointer_pos();
        let wide = Rect::new(x - 10.0, track_y - 20.0, w + 20.0, track_h + 40.0);
        if wide.contains(p) {
            let v = ((p.x - x) / w * 100.0).round().clamp(0.0, 100.0) as u32;
            return Some(v);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Toggle

/// Draw a toggle row; returns `Some(new_state)` when clicked this frame.
pub fn toggle(
    assets: &Assets,
    label: &str,
    x: f32,
    y: f32,
    value: bool,
    font_size: u16,
) -> Option<bool> {
    let box_s = font_size as f32 * 1.1;
    let rect = Rect::new(x, y, box_s, box_s);
    draw_rect_rec(rect, Color::new(0.0, 0.0, 0.0, 0.5));
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0, theme::PANEL_EDGE);
    if value {
        draw_rect_rec(
            Rect::new(rect.x + 4.0, rect.y + 4.0, rect.w - 8.0, rect.h - 8.0),
            theme::OLIVE_BRIGHT,
        );
    }
    let label_rect = Rect::new(x, y - 6.0, box_s + 300.0, box_s + 12.0);
    let clicked =
        pointer_pressed() && (rect.contains(pointer_pos()) || label_rect.contains(pointer_pos()));
    text_plain(
        assets,
        label,
        x + box_s + 10.0,
        y + box_s * 0.85,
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

/// HUD-safe pause glyph button (small square panel with "II").
pub fn pause_button(assets: &Assets, cx: f32, cy: f32, size: f32) -> bool {
    let rect = Rect::new(cx - size / 2.0, cy - size / 2.0, size, size);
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
    pointer_pressed() && rect.contains(pointer_pos())
}
