//! World rendering: the diggable terrain as a live-updating texture,
//! background/clouds/decals, and every entity drawn from its sprite.
//!
//! Terrain: core [`Terrain::pixels`] is the collision authority (never
//! touched). The app keeps an RGBA copy in a macroquad `Image`; when digging
//! happens the app marks a dirty rect (from events/dig inputs) and re-encodes
//! just that region from the core pixels, uploading via
//! `Texture2D::update_part`. Baked decoration rectangles in the pixel array
//! are re-skinned with the real sprites through alpha masks (presentation
//! only — collision stays on the core rectangles).
//!
//! Coordinate convention: the core world is **y-down**, exactly like the
//! original `SurfaceView`/`Canvas` engine. `terrain.pixels` row 0 is the top
//! of the sky, the heightmap/surface rows are large y near the screen bottom,
//! planes spawn at small (or negative) y, and gravity is +y. The world camera
//! built by [`world_view`] must therefore map world y to screen y in the same
//! direction as [`WorldView::to_screen`] / [`WorldView::to_world`].

use macroquad::prelude::*;

use loyal_defender_core::entities::{sizes, Body, ProjectileKind};
use loyal_defender_core::{BombKind, Effect, GameState, PlaneKind, Terrain, UnitKind};

use crate::assets::Assets;
use crate::fx::Fx;
use crate::theme;

// ---------------------------------------------------------------------------
// Camera / view

/// Screen-space mapping of the world (letterboxed scale-to-fit).
#[derive(Clone, Copy)]
pub struct WorldView {
    /// Screen pixels per world pixel.
    pub scale: f32,
    /// Screen position of world origin (0, 0).
    pub ox: f32,
    pub oy: f32,
}

/// Build the letterboxed world camera + view for the current screen.
/// `shake` shifts the display rect.
pub fn world_view(world_w: f32, world_h: f32, shake: Vec2) -> (Camera2D, WorldView) {
    world_view_for(world_w, world_h, screen_width(), screen_height(), shake)
}

/// Pure [`world_view`] for an explicit screen size (unit-testable without a
/// window or GPU).
fn world_view_for(
    world_w: f32,
    world_h: f32,
    sw: f32,
    sh: f32,
    shake: Vec2,
) -> (Camera2D, WorldView) {
    let scale = (sw / world_w).min(sh / world_h).max(0.05);
    let vw = sw / scale;
    let vh = sh / scale;
    let x0 = world_w / 2.0 - vw / 2.0 + shake.x;
    let y0 = world_h / 2.0 - vh / 2.0 + shake.y;
    // Macroquad 0.4's `Camera2D::from_display_rect` gives a positive-height
    // rect y-UP world space for screen passes (it negates the y zoom
    // internally), mirroring every world draw — terrain at the top, sky at
    // the bottom, sprites upside down. Passing a negative-height rect makes
    // world y increase downward, matching the core world and
    // `WorldView::to_screen`/`to_world`. The rect's y is its bottom edge; the
    // height extends upward to `y0`, so the visible world rect is unchanged.
    let cam = Camera2D::from_display_rect(Rect::new(x0, y0 + vh, vw, -vh));
    let view = WorldView {
        scale,
        ox: -x0 * scale,
        oy: -y0 * scale,
    };
    (cam, view)
}

impl WorldView {
    /// World-space rect currently visible (including letterbox margins).
    pub fn visible_rect(&self) -> Rect {
        self.visible_rect_for(screen_width(), screen_height())
    }

    /// Pure [`visible_rect`](Self::visible_rect) for an explicit screen size.
    fn visible_rect_for(&self, sw: f32, sh: f32) -> Rect {
        Rect::new(
            -self.ox / self.scale,
            -self.oy / self.scale,
            sw / self.scale,
            sh / self.scale,
        )
    }

    /// World point → screen point.
    pub fn to_screen(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(x * self.scale + self.ox, y * self.scale + self.oy)
    }

    /// Logical screen point → world point.
    pub fn to_world(&self, p: Vec2) -> Vec2 {
        Vec2::new((p.x - self.ox) / self.scale, (p.y - self.oy) / self.scale)
    }
}

// ---------------------------------------------------------------------------
// Terrain renderer

const DECO_NAMES: [&str; 8] = [
    "tree1.png",
    "tree2.png",
    "tree3.png",
    "stump1.png",
    "stump2.png",
    "stump3.png",
    "bush1.png",
    "bush2.png",
];

/// Alpha-scaled copy of a decoration sprite at its placed (baked) size.
struct DecoMask {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rgba: Vec<u8>,
}

struct RectI {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

pub struct TerrainRenderer {
    texture: Texture2D,
    /// Per-pixel brightness modulation in percent (100 = keep color).
    mod_pct: Vec<u8>,
    deco_masks: Vec<DecoMask>,
    /// Decorative grass tuft anchors (x, last surface y).
    tufts: Vec<(i32, i32)>,
    dirty: Option<RectI>,
}

fn encode_pixel(px: u32, mod_pct: u8) -> [u8; 4] {
    if px == 0 {
        return [0, 0, 0, 0];
    }
    let r = ((px >> 16) & 0xFF) as f32;
    let g = ((px >> 8) & 0xFF) as f32;
    let b = (px & 0xFF) as f32;
    let f = mod_pct as f32 / 100.0;
    [
        (r * f).clamp(0.0, 255.0) as u8,
        (g * f).clamp(0.0, 255.0) as u8,
        (b * f).clamp(0.0, 255.0) as u8,
        255,
    ]
}

impl TerrainRenderer {
    pub fn new(terrain: &Terrain, assets: &Assets) -> Self {
        let w = terrain.width as usize;
        let h = terrain.height as usize;

        // Ground texture luminance (tint detail) + depth shading.
        let ground = assets.terrain_image("groundtexture.png");
        let gw = ground.map_or(1, |i| i.width as usize).max(1);
        let gh = ground.map_or(1, |i| i.height as usize).max(1);
        let mut mod_pct = vec![100u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let lum = match ground {
                    Some(img) => {
                        let u = (x * gw / w).min(gw - 1);
                        let v = (y * gh / h).min(gh - 1);
                        let i = (v * gw + u) * 4;
                        let (r, g, b) = (
                            img.bytes[i] as u32,
                            img.bytes[i + 1] as u32,
                            img.bytes[i + 2] as u32,
                        );
                        ((r * 299 + g * 587 + b * 114) / 1000) as f32
                    }
                    None => 128.0,
                };
                let base = 76.0 + (lum / 255.0) * 50.0; // 76..126 %
                let depth = (y as i32 - terrain.heightmap[x.min(w - 1)]).max(0) as f32;
                let dfac = 100.0 - (depth / (h as f32 * 0.9)).min(1.0) * 20.0;
                mod_pct[y * w + x] = ((base * dfac / 100.0) as u8).clamp(55, 160);
            }
        }

        // Decoration masks: sprite scaled to its placed (baked) rect.
        let mut deco_masks = Vec::new();
        for deco in &terrain.decorations {
            let (name, dx, dy, dw, dh) = match deco {
                loyal_defender_core::terrain::Decoration::House { x, y, w, h, .. } => {
                    ("house.png", *x, *y, *w, *h)
                }
                loyal_defender_core::terrain::Decoration::Tree { kind, x, y, w, h } => (
                    DECO_NAMES
                        .get(*kind as usize)
                        .copied()
                        .unwrap_or("bush1.png"),
                    *x,
                    *y,
                    *w,
                    *h,
                ),
            };
            if dw <= 0 || dh <= 0 {
                continue;
            }
            if let Some(src) = assets.terrain_image(name) {
                let sw = src.width as usize;
                let sh = src.height as usize;
                let mut rgba = vec![0u8; (dw as usize) * (dh as usize) * 4];
                for yy in 0..dh as usize {
                    for xx in 0..dw as usize {
                        let u = (xx * sw / dw as usize).min(sw - 1);
                        let v = (yy * sh / dh as usize).min(sh - 1);
                        let si = (v * sw + u) * 4;
                        let di = (yy * dw as usize + xx) * 4;
                        rgba[di..di + 4].copy_from_slice(&src.bytes[si..si + 4]);
                    }
                }
                deco_masks.push(DecoMask {
                    x: dx,
                    y: dy,
                    w: dw,
                    h: dh,
                    rgba,
                });
            }
        }

        // Grass tuft anchors on the generated surface.
        let mut tufts = Vec::new();
        let mut seed = 0x5EED_BEEF_u32;
        let count = (w / 24).clamp(6, 60);
        for _ in 0..count {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let x = (seed % w as u32) as i32;
            let y = terrain.heightmap[(x as usize).min(w - 1)].max(1);
            tufts.push((x, y));
        }

        let mut image = Image {
            bytes: vec![0u8; w * h * 4],
            width: w as u16,
            height: h as u16,
        };
        encode_region(
            terrain,
            &mod_pct,
            &deco_masks,
            &RectI {
                x0: 0,
                y0: 0,
                x1: w as i32,
                y1: h as i32,
            },
            &mut image.bytes,
            w,
        );
        let texture = Texture2D::from_image(&image);
        texture.set_filter(FilterMode::Nearest);
        Self {
            texture,
            mod_pct,
            deco_masks,
            tufts,
            dirty: None,
        }
    }

    /// Mark a circular region as dirty (explosion/dig site).
    pub fn mark(&mut self, cx: f32, cy: f32, r: f32) {
        let ri = (r + 3.0) as i32;
        let rect = RectI {
            x0: cx as i32 - ri,
            y0: cy as i32 - ri,
            x1: cx as i32 + ri + 1,
            y1: cy as i32 + ri + 1,
        };
        self.dirty = Some(match self.dirty.take() {
            None => rect,
            Some(d) => RectI {
                x0: d.x0.min(rect.x0),
                y0: d.y0.min(rect.y0),
                x1: d.x1.max(rect.x1),
                y1: d.y1.max(rect.y1),
            },
        });
    }

    /// Re-encode + upload the dirty region. Call right before drawing.
    pub fn flush(&mut self, terrain: &Terrain) {
        let Some(rect) = self.dirty.take() else {
            return;
        };
        let w = terrain.width as usize;
        let h = terrain.height as usize;
        let x0 = rect.x0.clamp(0, w as i32);
        let x1 = rect.x1.clamp(0, w as i32);
        let y0 = rect.y0.clamp(0, h as i32);
        let y1 = rect.y1.clamp(0, h as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let rw = (x1 - x0) as usize;
        let rh = (y1 - y0) as usize;
        let mut buf = vec![0u8; rw * rh * 4];
        encode_region(
            terrain,
            &self.mod_pct,
            &self.deco_masks,
            &RectI { x0, y0, x1, y1 },
            &mut buf,
            rw,
        );
        let img = Image {
            bytes: buf,
            width: rw as u16,
            height: rh as u16,
        };
        self.texture
            .clone()
            .update_part(&img, x0, y0, rw as i32, rh as i32);
    }

    pub fn texture(&self) -> Texture2D {
        self.texture.clone()
    }

    /// Decorative grass tufts, re-snapped to the (possibly dug) surface.
    pub fn draw_tufts(&self, assets: &Assets, terrain: &Terrain, scale: f32) {
        let tex = assets.t("fx_grass_tuft.png");
        for (x, y) in &self.tufts {
            let y = terrain.ground_below(*x, *y);
            if y <= 0 || y >= terrain.height {
                continue;
            }
            let w = 16.0 * scale;
            let h = 12.0 * scale;
            draw_texture_ex(
                &tex,
                *x as f32 - w / 2.0,
                y as f32 - h,
                Color::new(1.0, 1.0, 1.0, 0.85),
                DrawTextureParams {
                    dest_size: Some(vec2(w, h)),
                    ..Default::default()
                },
            );
        }
    }
}

/// Encode core pixels (+ modulation + decoration skins) for `rect` into
/// `buf`; `stride` is the region width in pixels.
fn encode_region(
    terrain: &Terrain,
    mod_pct: &[u8],
    deco_masks: &[DecoMask],
    rect: &RectI,
    buf: &mut [u8],
    stride: usize,
) {
    let w = terrain.width as usize;
    let h = terrain.height as usize;
    let x0 = rect.x0.max(0) as usize;
    let y0 = rect.y0.max(0) as usize;
    let x1 = (rect.x1 as usize).min(w);
    let y1 = (rect.y1 as usize).min(h);
    for y in y0..y1 {
        for x in x0..x1 {
            let px = terrain.pixels[y * w + x];
            let color = encode_pixel(px, mod_pct[y * w + x]);
            let bi = ((y - y0) * stride + (x - x0)) * 4;
            buf[bi..bi + 4].copy_from_slice(&color);
        }
    }
    // Decoration skins (sprite pixels replace the baked rectangles while
    // respecting craters carved into `terrain.pixels`).
    for mask in deco_masks {
        let mx0 = mask.x.max(x0 as i32) as usize;
        let my0 = mask.y.max(y0 as i32) as usize;
        let mx1 = ((mask.x + mask.w).min(x1 as i32)).max(0) as usize;
        let my1 = ((mask.y + mask.h).min(y1 as i32)).max(0) as usize;
        if mx1 <= mx0 || my1 <= my0 {
            continue;
        }
        for y in my0..my1 {
            for x in mx0..mx1 {
                // Carved/destroyed pixels remain air.
                if terrain.pixels[y * w + x] == 0 {
                    continue;
                }
                let lx = (x as i32 - mask.x) as usize;
                let ly = (y as i32 - mask.y) as usize;
                let si = (ly * mask.w as usize + lx) * 4;
                let di = ((y - y0) * stride + (x - x0)) * 4;
                if mask.rgba[si + 3] > 128 {
                    buf[di..di + 4].copy_from_slice(&mask.rgba[si..si + 4]);
                } else if (y as i32) < terrain.heightmap[x] {
                    // Above natural ground surface, transparent sprite corners
                    // stay clear sky instead of showing a rectangular collision block.
                    buf[di..di + 4].copy_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Interpolation snapshots

fn body_pos(body: &Body) -> (f32, f32) {
    body.center()
}

/// UI-sprite source sizes (macroquad-agnostic; art comes from the enhanced
/// set which keeps original dims).
mod ui_sizes {
    pub const LAUNCHER: (i32, i32) = (14, 38); // rocketlauncher.png
    pub const CURSOR: (i32, i32) = (32, 32); // cursor.png
    pub const SHOVEL: (i32, i32) = (16, 16); // shovel.png
    pub const PARAGUN: (i32, i32) = (8, 16); // paragun.png
}

/// Start-of-tick positions used to interpolate rendering between 25 Hz ticks.
/// Fallout kill radii are snapshotted so scorch growth (core phases 3/4, which
/// emit no events) can drive terrain-texture dirty rects.
#[derive(Default, Clone)]
pub struct Snapshot {
    pub gun: Option<(f32, f32)>,
    pub planes: Vec<(f32, f32)>,
    pub bombs: Vec<(f32, f32)>,
    pub units: Vec<(f32, f32)>,
    pub parachutes: Vec<Option<(f32, f32)>>,
    pub projectiles: Vec<(f32, f32)>,
    pub crates: Vec<(f32, f32)>,
    pub effects: Vec<(f32, f32)>,
    pub fallout_radii: Vec<i32>,
}

impl Snapshot {
    pub fn of(state: &GameState) -> Self {
        Self {
            gun: state.gun().map(|g| body_pos(&g.body)),
            planes: state.planes().iter().map(|p| body_pos(&p.body)).collect(),
            bombs: state.bombs().iter().map(|b| body_pos(&b.body)).collect(),
            units: state.units().iter().map(|u| body_pos(&u.body)).collect(),
            parachutes: state
                .units()
                .iter()
                .map(|u| u.parachute.as_ref().map(|p| body_pos(&p.body)))
                .collect(),
            projectiles: state
                .projectiles()
                .iter()
                .map(|p| body_pos(&p.body))
                .collect(),
            crates: state.crates().iter().map(|c| body_pos(&c.body)).collect(),
            effects: state
                .effects()
                .iter()
                .map(|e| match e {
                    Effect::FirePatch { body, .. }
                    | Effect::GasCloud { body, .. }
                    | Effect::Fragment { body, .. }
                    | Effect::Grenade { body, .. } => body_pos(body),
                })
                .collect(),
            fallout_radii: state.fallout().iter().map(|f| f.kill_radius).collect(),
        }
    }
}

/// Interpolated position for entity `i`: `prev` → `cur` by `a`; falls back to
/// `cur` when the lists desynced (spawn/despawn between ticks).
fn ipos(prev: &[(f32, f32)], i: usize, cur: (f32, f32), a: f32) -> (f32, f32) {
    match prev.get(i) {
        Some(p) => (p.0 + (cur.0 - p.0) * a, p.1 + (cur.1 - p.1) * a),
        None => cur,
    }
}

// ---------------------------------------------------------------------------
// Sprite helpers

#[allow(clippy::too_many_arguments)] // position + size + facing + rotation + tint
fn sprite(
    assets: &Assets,
    name: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    facing: bool,
    rotation: f32,
    tint: Color,
) {
    let tex = assets.t(name);
    draw_texture_ex(
        &tex,
        x,
        y,
        tint,
        DrawTextureParams {
            dest_size: Some(vec2(w, h)),
            flip_x: facing,
            rotation,
            ..Default::default()
        },
    );
}

fn glow(assets: &Assets, x: f32, y: f32, size: f32, color: Color) {
    let tex = assets.t("fx_glow.png");
    draw_texture_ex(
        &tex,
        x - size / 2.0,
        y - size / 2.0,
        color,
        DrawTextureParams {
            dest_size: Some(vec2(size, size)),
            ..Default::default()
        },
    );
}

fn plane_sprite(kind: PlaneKind, anim_frame: usize) -> &'static str {
    match kind {
        PlaneKind::Bomber => "bomberplane.png",
        PlaneKind::NapalmBomber => "napalmbomber.png",
        PlaneKind::ClusterBomber => "clusterbomber.png",
        PlaneKind::Paradropper => "paradropper.png",
        PlaneKind::RocketChopper => match anim_frame % 4 {
            0 => "rocketchopper1.png",
            1 => "rocketchopper2.png",
            2 => "rocketchopper3.png",
            _ => "rocketchopper4.png",
        },
        PlaneKind::BulletChopper => match anim_frame % 4 {
            0 => "bulletchopper1.png",
            1 => "bulletchopper2.png",
            2 => "bulletchopper3.png",
            _ => "bulletchopper4.png",
        },
        PlaneKind::Supply => "supplyplane.png",
    }
}

fn unit_sprite(kind: UnitKind, anim_frame: usize) -> (&'static str, Option<&'static str>) {
    // (body sprite, attached launcher sprite)
    match kind {
        UnitKind::Pilot => (
            if anim_frame.is_multiple_of(2) {
                "enemypilot_injured1.png"
            } else {
                "enemypilot_injured2.png"
            },
            None,
        ),
        UnitKind::GasCarrier => (
            if anim_frame.is_multiple_of(2) {
                "paratrooper1.png"
            } else {
                "paratrooper2.png"
            },
            None,
        ),
        UnitKind::DudCarrier => (
            if anim_frame.is_multiple_of(2) {
                "paragunner1.png"
            } else {
                "paragunner2.png"
            },
            Some("paragun.png"),
        ),
    }
}

fn bomb_sprite(bomb: &loyal_defender_core::Bomb) -> &'static str {
    match bomb.kind {
        BombKind::Regular => "bomb.png",
        BombKind::Napalm => "napalmbomb.png",
        BombKind::Cluster => "clusterbomb.png",
        BombKind::Gas => "gasbomb.png",
        BombKind::Nuke => {
            if bomb.disarmed {
                "nuke_dud.png"
            } else {
                "nuke.png"
            }
        }
    }
}

// ---------------------------------------------------------------------------
// World draw

/// Draw the whole world (call inside the world camera). `alpha` interpolates
/// between `prev` and `state`; `time` drives visual animations only.
#[allow(clippy::too_many_arguments)]
pub fn draw_world(
    state: &GameState,
    terrain: &mut TerrainRenderer,
    assets: &Assets,
    fx: &mut Fx,
    prev: &Snapshot,
    alpha: f32,
    time: f64,
    view: &WorldView,
) {
    let scale = state.scale;
    let a = alpha.clamp(0.0, 1.0);

    // Background cover-cropped over the visible rect (covers letterbox without
    // stretching when the aspect ratio differs).
    let rect = view.visible_rect();
    let bg = assets.t("background.png");
    let bw = bg.width() as f32;
    let bh = bg.height() as f32;
    let cover = (rect.w / bw).max(rect.h / bh);
    let dw = bw * cover;
    let dh = bh * cover;
    draw_texture_ex(
        &bg,
        rect.x + (rect.w - dw) / 2.0,
        rect.y + (rect.h - dh) / 2.0,
        WHITE,
        DrawTextureParams {
            dest_size: Some(vec2(dw, dh)),
            ..Default::default()
        },
    );

    fx.draw_clouds(assets);
    terrain.flush(&state.terrain);
    draw_texture_ex(
        &terrain.texture(),
        0.0,
        0.0,
        WHITE,
        DrawTextureParams {
            dest_size: Some(vec2(state.width as f32, state.height as f32)),
            ..Default::default()
        },
    );
    terrain.draw_tufts(assets, &state.terrain, scale);
    fx.draw_decals(assets);

    draw_crates(state, assets, prev, a, time, scale);
    draw_fallout(state, assets, fx);
    draw_units(state, assets, prev, a, time, scale);
    draw_planes(state, assets, fx, prev, a, time, scale);
    fx.draw_wreck_parts(assets);
    draw_helpers(state, assets, time, scale);
    draw_bombs(state, assets, prev, a, scale, time);
    draw_projectiles(state, assets, prev, a, scale);
    draw_effects(state, assets, fx, prev, a, scale, time);
    draw_gun(state, assets, prev, a, scale, time);
    draw_aura(state, assets, prev, a, time, scale);
    fx.draw_particles(assets);
    fx.draw_labels(assets, scale);
    draw_texts(state, assets, scale);
}

fn draw_crates(state: &GameState, assets: &Assets, prev: &Snapshot, a: f32, time: f64, scale: f32) {
    for (i, crate_) in state.crates().iter().enumerate() {
        let (cx, cy) = ipos(&prev.crates, i, body_pos(&crate_.body), a);
        // Pulsing tinted glow under the crate.
        let pulse = 0.28 + 0.20 * ((time * 4.0).sin() as f32 * 0.5 + 0.5);
        glow(
            assets,
            cx,
            cy,
            46.0 * scale,
            Color::new(
                theme::crate_glint(&crate_.kind).r,
                theme::crate_glint(&crate_.kind).g,
                theme::crate_glint(&crate_.kind).b,
                pulse,
            ),
        );
        let w = crate_.body.w as f32;
        let h = crate_.body.h as f32;
        sprite(
            assets,
            "supplycrate.png",
            crate_.body.x,
            crate_.body.y,
            w,
            h,
            false,
            0.0,
            WHITE,
        );
        // Landed gift: show its name so the player knows what is inside.
        if crate_.landed {
            crate::ui::draw_text_outlined_centered(
                assets,
                theme::crate_label(&crate_.kind),
                cx,
                cy - 8.0 * scale,
                (11.0 * scale).max(8.0) as u16,
                theme::crate_glint(&crate_.kind),
            );
        }
    }
}

/// Friendly helper bots: parachute, then a green-tinted gunner.
fn draw_helpers(state: &GameState, assets: &Assets, time: f64, _scale: f32) {
    let frame = ((time * 4.0) as usize) % 2;
    for bot in state.helpers() {
        if let Some(p) = &bot.parachute {
            let w = p.body.w as f32;
            let h = p.body.h as f32;
            sprite(
                assets,
                "parachute.png",
                p.body.x,
                p.body.y,
                w,
                h,
                false,
                0.0,
                Color::new(0.7, 1.0, 0.85, 0.95),
            );
        }
        let w = bot.body.w as f32;
        let h = bot.body.h as f32;
        let tint = Color::new(0.62, 1.0, 0.78, 1.0);
        sprite(
            assets,
            if frame == 0 {
                "soldier11.png"
            } else {
                "soldier12.png"
            },
            bot.body.x,
            bot.body.y,
            w,
            h,
            false,
            0.0,
            tint,
        );
        glow(
            assets,
            bot.body.x + w / 2.0,
            bot.body.y + h / 2.0,
            w * 1.7,
            Color::new(0.35, 1.0, 0.55, 0.18),
        );
    }
}

/// Protection-aura bubble around the gun while the 30 s gift is active.
fn draw_aura(state: &GameState, assets: &Assets, prev: &Snapshot, a: f32, time: f64, _scale: f32) {
    let Some(gun) = state.gun() else {
        return;
    };
    if gun.aura_ticks <= 0 || gun.dying || gun.drowning {
        return;
    }
    // Interpolate the gun center between ticks so the aura doesn't jitter.
    let (gx, gy) = match prev.gun {
        Some(g) => {
            let c = gun.body.center();
            (g.0 + (c.0 - g.0) * a, g.1 + (c.1 - g.1) * a)
        }
        None => gun.body.center(),
    };
    let pulse = 0.75 + 0.25 * ((time * 6.0).sin() as f32 * 0.5 + 0.5);
    let r = gun.body.h as f32 * 1.1;
    glow(
        assets,
        gx,
        gy,
        r * 2.2,
        Color::new(0.35, 0.80, 1.0, 0.22 * pulse),
    );
    sprite(
        assets,
        "fx_shockwave.png",
        gx - r,
        gy - r,
        r * 2.0,
        r * 2.0,
        false,
        0.0,
        Color::new(0.45, 0.85, 1.0, 0.35 * pulse),
    );
}

fn draw_fallout(state: &GameState, assets: &Assets, fx: &mut Fx) {
    for f in state.fallout() {
        let progress = (f.frame as f32 / 180.0).clamp(0.0, 1.0);
        let r = f.crater_radius as f32 * (0.4 + progress * 1.1);
        let alpha = (1.0 - progress).max(0.15);
        let tex = assets.t("fx_shockwave.png");
        draw_texture_ex(
            &tex,
            f.x as f32 - r,
            f.y as f32 - r,
            Color::new(1.0, 0.5, 0.15, alpha * 0.8),
            DrawTextureParams {
                dest_size: Some(vec2(r * 2.0, r * 2.0)),
                ..Default::default()
            },
        );
        glow(
            assets,
            f.x as f32,
            f.y as f32,
            r * 2.4,
            Color::new(1.0, 0.45, 0.1, alpha * 0.5),
        );
        fx.shake(0.6);
    }
}

fn draw_units(state: &GameState, assets: &Assets, prev: &Snapshot, a: f32, time: f64, scale: f32) {
    let frame = (time * 3.0) as usize;
    for (i, unit) in state.units().iter().enumerate() {
        let blink_skip = unit.dying && state.ticks.is_multiple_of(2);
        if blink_skip {
            continue;
        }
        // Parachute first (behind the rider).
        if let Some(p) = &unit.parachute {
            let cur = body_pos(&p.body);
            let (pcx, pcy) = match prev.parachutes.get(i).and_then(|o| *o) {
                Some(pp) => (pp.0 + (cur.0 - pp.0) * a, pp.1 + (cur.1 - pp.1) * a),
                None => cur,
            };
            let w = p.body.w as f32;
            let h = p.body.h as f32;
            sprite(
                assets,
                "parachute.png",
                pcx - w / 2.0,
                pcy - h / 2.0,
                w,
                h,
                false,
                0.0,
                WHITE,
            );
        }
        let (cx, cy) = ipos(&prev.units, i, body_pos(&unit.body), a);
        let (name, launcher) = unit_sprite(unit.kind, frame);
        let w = unit.body.w as f32;
        let h = unit.body.h as f32;
        sprite(
            assets,
            name,
            cx - w / 2.0,
            cy - h / 2.0,
            w,
            h,
            unit.body.facing,
            0.0,
            WHITE,
        );
        if let Some(la) = launcher {
            sprite(
                assets,
                la,
                cx + w * 0.30,
                cy - h * 0.10,
                ui_sizes::PARAGUN.0 as f32 * scale,
                ui_sizes::PARAGUN.1 as f32 * scale,
                unit.body.facing,
                0.0,
                WHITE,
            );
        }
        // Poisoned tint hint.
        if unit.poisoned {
            glow(
                assets,
                cx,
                cy,
                w * 2.0,
                Color::new(
                    theme::GAS_GREEN.r,
                    theme::GAS_GREEN.g,
                    theme::GAS_GREEN.b,
                    0.25,
                ),
            );
        }
    }
}

fn draw_planes(
    state: &GameState,
    assets: &Assets,
    fx: &mut Fx,
    prev: &Snapshot,
    a: f32,
    time: f64,
    scale: f32,
) {
    let is_chopper =
        |kind: PlaneKind| matches!(kind, PlaneKind::RocketChopper | PlaneKind::BulletChopper);
    for (i, plane) in state.planes().iter().enumerate() {
        let frame = ((time * 40.0) as usize) % 4; // 25 ms per rotor frame
        let (cx, cy) = ipos(&prev.planes, i, body_pos(&plane.body), a);
        let w = plane.body.w as f32;
        let h = plane.body.h as f32;
        // Per-plane visual phase so bob/bank are not in lockstep across aircraft.
        let phase = (i as f32) * 2.1;
        // Banking from travel direction + phase (clamped), layered on crash rotation.
        let bank = ((time as f32 + phase) * 2.0).sin() * 0.06 * plane.dir;
        let bank = bank.clamp(-0.06, 0.06);
        let rot = if plane.crashing {
            plane.crash_spin
        } else {
            0.0
        } + bank;
        // Vertical bob (draw-only, never the hitbox).
        let bob_amp = if is_chopper(plane.kind) { 2.5 } else { 1.2 } * scale;
        let bob = (time as f32 + phase).sin() * bob_amp;
        let cy_bob = cy + bob;
        let tint = if plane.hit_flash > 0 {
            Color::new(1.0, 1.0, 1.0, 1.0)
        } else {
            WHITE
        };
        sprite(
            assets,
            plane_sprite(plane.kind, frame),
            cx - w / 2.0,
            cy_bob - h / 2.0,
            w,
            h,
            plane.body.facing,
            rot,
            tint,
        );
        // White hit-flash overlay while the hull is flashing.
        if plane.hit_flash > 0 {
            glow(
                assets,
                cx,
                cy_bob,
                w.max(h) * 1.6,
                Color::new(1.0, 1.0, 1.0, 0.45),
            );
        }
        // Rotor blades above helicopters, plus a faint disc.
        if is_chopper(plane.kind) {
            let ry = cy_bob - h * 0.5 - 8.0 * scale;
            glow(assets, cx, ry, w * 1.0, Color::new(1.0, 1.0, 1.0, 0.10));
            let blade = time as f32 * 7.0;
            let len = w * 0.5;
            for b in 0..3 {
                let ang = blade + (b as f32) * 2.094;
                draw_line(
                    cx,
                    ry,
                    cx + ang.cos() * len,
                    ry - ang.sin() * len,
                    1.5 * scale,
                    Color::new(0.9, 0.92, 1.0, 0.4),
                );
            }
        }
        // Propeller blur at the nose of fixed-wing aircraft.
        if !is_chopper(plane.kind) {
            let nose_x = cx
                + if plane.body.facing {
                    w * 0.55
                } else {
                    -w * 0.55
                };
            let pblur = 0.20 + 0.12 * ((time * 14.0).sin() as f32 * 0.5 + 0.5);
            glow(
                assets,
                nose_x,
                cy_bob,
                w * 0.55,
                Color::new(1.0, 1.0, 1.0, pblur),
            );
        }
        // Engine exhaust at the nose, drifting behind the travel direction.
        if !plane.crashing {
            let nose_x = cx + if plane.body.facing { w * 0.5 } else { -w * 0.5 };
            fx.engine_puff(nose_x, cy_bob, scale, plane.dir);
        }
        // Burning trail.
        if plane.on_fire {
            fx.fire_trail(cx, cy_bob, scale);
        }
        // Wounded hull leaks smoke; severity = missing hit points.
        let damaged = plane.max_hit_points - plane.hit_points;
        if damaged > 0 {
            fx.damage_smoke(cx, cy_bob, scale, damaged.clamp(1, 2));
        }
        // Upgrade stars above the plane (scaled like the original's 0.4 icons).
        let star = 25.0 * 0.4 * scale;
        let total = plane.stars.flak + plane.stars.firerate + i32::from(plane.stars.fast);
        let mut sx = cx - (total as f32 - 1.0).max(0.0) * star * 0.6;
        let sy = cy_bob - star * 0.7;
        for _ in 0..plane.stars.flak {
            sprite(
                assets,
                "blackstar.png",
                sx - star / 2.0,
                sy,
                star,
                star,
                false,
                0.0,
                WHITE,
            );
            sx += star * 1.2;
        }
        for _ in 0..plane.stars.firerate {
            sprite(
                assets,
                "redstar.png",
                sx - star / 2.0,
                sy,
                star,
                star,
                false,
                0.0,
                WHITE,
            );
            sx += star * 1.2;
        }
        if plane.stars.fast {
            sprite(
                assets,
                "bluestar.png",
                sx - star / 2.0,
                sy,
                star,
                star,
                false,
                0.0,
                WHITE,
            );
        }
        // Supply planes no longer show the crate while flying: the gift stays
        // hidden until the plane is destroyed.
    }
}

fn draw_bombs(state: &GameState, assets: &Assets, prev: &Snapshot, a: f32, scale: f32, _time: f64) {
    for (i, bomb) in state.bombs().iter().enumerate() {
        let (cx, cy) = ipos(&prev.bombs, i, body_pos(&bomb.body), a);
        let w = bomb.body.w as f32;
        let h = bomb.body.h as f32;
        sprite(
            assets,
            bomb_sprite(bomb),
            cx - w / 2.0,
            cy - h / 2.0,
            w,
            h,
            false,
            bomb.body.rotation,
            WHITE,
        );
        // Disarmed warhead: soft blue beacon while it waits.
        if bomb.disarmed {
            let pulse = 0.25 + 0.20 * ((_time * 5.0).sin() as f32 * 0.5 + 0.5);
            glow(
                assets,
                cx,
                cy,
                40.0 * scale,
                Color::new(0.4, 0.75, 1.0, pulse),
            );
        }
        // Dud fuse countdown.
        if bomb.fuse_started && bomb.fuse_ticks > 0 {
            let secs = (bomb.fuse_ticks + 24) / 25;
            crate::ui::draw_text_outlined_centered(
                assets,
                &secs.to_string(),
                cx,
                cy - h * 0.9,
                (12.0 * scale) as u16,
                theme::ALERT,
            );
            glow(
                assets,
                cx,
                cy,
                30.0 * scale,
                Color::new(
                    1.0,
                    0.3,
                    0.1,
                    0.25 + 0.2 * ((_time * 8.0).sin() as f32 * 0.5 + 0.5),
                ),
            );
        }
    }
}

fn draw_projectiles(state: &GameState, assets: &Assets, prev: &Snapshot, a: f32, scale: f32) {
    for (i, p) in state.projectiles().iter().enumerate() {
        let (cx, cy) = ipos(&prev.projectiles, i, body_pos(&p.body), a);
        let (name, base_rot) = match p.kind {
            ProjectileKind::PlayerRocket { .. } | ProjectileKind::ChopperRocket => {
                ("rocket.png", 0.0)
            }
            ProjectileKind::PlayerBullet => ("bullet.png", 0.0),
            ProjectileKind::ChopperBullet => ("bullet.png", 0.0),
        };
        let rot = base_rot + p.vy.atan2(p.vx);
        // Rocket sprite is 18x5 (horizontal); bullets are smaller.
        let bullet_like = matches!(
            p.kind,
            ProjectileKind::ChopperBullet | ProjectileKind::PlayerBullet
        );
        let sw = if bullet_like {
            sizes::ROCKET.0 as f32 * scale * 0.6
        } else {
            sizes::ROCKET.0 as f32 * scale
        };
        let sh = if bullet_like {
            sizes::ROCKET.1 as f32 * scale * 0.6
        } else {
            sizes::ROCKET.1 as f32 * scale
        };
        let tint = if p.kind == ProjectileKind::PlayerBullet {
            Color::new(1.0, 0.88, 0.45, 1.0)
        } else {
            WHITE
        };
        sprite(
            assets,
            name,
            cx - sw / 2.0,
            cy - sh / 2.0,
            sw,
            sh,
            false,
            rot,
            tint,
        );
        // Thin exhaust trail glow for rockets.
        if !bullet_like {
            glow(
                assets,
                cx - rot.cos() * sw * 0.6,
                cy - rot.sin() * sw * 0.6,
                sw * 0.9,
                Color::new(1.0, 0.6, 0.2, 0.20),
            );
        }
    }
}

fn draw_effects(
    state: &GameState,
    assets: &Assets,
    fx: &mut Fx,
    prev: &Snapshot,
    a: f32,
    scale: f32,
    time: f64,
) {
    for (i, effect) in state.effects().iter().enumerate() {
        let (body, pos) = match effect {
            Effect::FirePatch { body, .. } => (body, ipos(&prev.effects, i, body_pos(body), a)),
            Effect::GasCloud { body, .. } => (body, ipos(&prev.effects, i, body_pos(body), a)),
            Effect::Fragment { body, .. } => (body, ipos(&prev.effects, i, body_pos(body), a)),
            Effect::Grenade { body, .. } => (body, ipos(&prev.effects, i, body_pos(body), a)),
        };
        let (cx, cy) = pos;
        let w = body.w as f32;
        let h = body.h as f32;
        match effect {
            Effect::FirePatch { .. } => {
                // Fire patches are particle-rendered (spec §8.2 `bwc`).
                fx.flame_puff(cx, cy, scale);
                glow(
                    assets,
                    cx,
                    cy,
                    w * 1.8,
                    Color::new(
                        1.0,
                        0.5,
                        0.12,
                        0.30 + 0.12 * ((time * 9.0).sin() as f32 * 0.5 + 0.5),
                    ),
                );
            }
            Effect::GasCloud { .. } => {
                fx.gas_puff(cx, cy, scale);
                glow(
                    assets,
                    cx,
                    cy,
                    w * 2.2,
                    Color::new(
                        theme::GAS_GREEN.r,
                        theme::GAS_GREEN.g,
                        theme::GAS_GREEN.b,
                        0.16,
                    ),
                );
            }
            Effect::Fragment { .. } => {
                let sw = w.max(3.0 * scale);
                let sh = h.max(3.0 * scale);
                sprite(
                    assets,
                    "fragment.png",
                    cx - sw / 2.0,
                    cy - sh / 2.0,
                    sw,
                    sh,
                    false,
                    body.rotation,
                    WHITE,
                );
            }
            Effect::Grenade { .. } => {
                let sw = sizes::GRENADE.0 as f32 * scale;
                let sh = sizes::GRENADE.1 as f32 * scale;
                sprite(
                    assets,
                    "grenade.png",
                    cx - sw / 2.0,
                    cy - sh / 2.0,
                    sw,
                    sh,
                    false,
                    0.0,
                    WHITE,
                );
            }
        }
    }
}

fn draw_gun(state: &GameState, assets: &Assets, prev: &Snapshot, a: f32, scale: f32, time: f64) {
    let Some(gun) = state.gun() else {
        return;
    };
    if gun.drowning {
        return; // sinking silently below the waves
    }
    // Damaged guns blink odd ticks out (bwt death/blink behavior).
    if gun.blink > 0 && state.ticks % 2 == 1 {
        return;
    }
    let (cx, cy) = match prev.gun {
        Some(g) => (
            g.0 + (body_pos(&gun.body).0 - g.0) * a,
            g.1 + (body_pos(&gun.body).1 - g.1) * a,
        ),
        None => body_pos(&gun.body),
    };
    let w = gun.body.w as f32;
    let h = gun.body.h as f32;
    let walking = gun.walk_vel != 0.0;
    let frame = if walking {
        ((gun.body.x / (8.0 * scale)).abs() as usize) % 2
    } else {
        0
    };
    let name = if frame == 0 {
        "soldier11.png"
    } else {
        "soldier12.png"
    };
    sprite(
        assets,
        name,
        cx - w / 2.0,
        cy - h / 2.0,
        w,
        h,
        gun.body.facing,
        0.0,
        WHITE,
    );

    // Rocket launcher at the gun's top-center (rocket spawn point), offset
    // toward the facing shoulder and interpolated between ticks.
    let lw = ui_sizes::LAUNCHER.0 as f32 * scale;
    let lh = ui_sizes::LAUNCHER.1 as f32 * scale;
    let launch_off = if gun.body.facing {
        lw * 0.28
    } else {
        -lw * 0.28
    };
    let lx = cx + launch_off;
    let ly = cy - h * 0.43 + 4.0 * scale;
    sprite(
        assets,
        "rocketlauncher.png",
        lx - lw / 2.0,
        ly - lh * 0.35,
        lw,
        lh,
        gun.body.facing,
        0.0,
        WHITE,
    );

    // Dig mode visuals: cursor + shovel + dashed radius circle.
    if let Some((dx, dy)) = gun.dig_cursor {
        let cursor = ui_sizes::CURSOR.0 as f32 * scale;
        sprite(
            assets,
            "cursor.png",
            dx - cursor / 2.0,
            dy - cursor / 2.0,
            cursor,
            cursor,
            false,
            0.0,
            WHITE,
        );
        let shovel = ui_sizes::SHOVEL.0 as f32 * scale;
        sprite(
            assets,
            "shovel.png",
            cx - shovel / 2.0,
            gun.body.y - shovel * 1.2,
            shovel,
            shovel,
            false,
            ((time * 2.0).sin() as f32) * 0.3,
            WHITE,
        );
        // Dashed circle of radius 110*d around the gun (spec §6).
        let r = 110.0 * scale;
        let segs = 24;
        for s in 0..segs {
            if s % 2 == 1 {
                continue;
            }
            let a0 = s as f32 / segs as f32 * std::f32::consts::TAU;
            let a1 = (s + 1) as f32 / segs as f32 * std::f32::consts::TAU;
            draw_line(
                cx + a0.cos() * r,
                cy + a0.sin() * r,
                cx + a1.cos() * r,
                cy + a1.sin() * r,
                1.5 * scale,
                Color::new(theme::GOLD.r, theme::GOLD.g, theme::GOLD.b, 0.6),
            );
        }
    }

    // HP bar (only when damaged).
    if gun.hp < loyal_defender_core::combat::HP {
        let bw = 30.0 * scale;
        let bh = 4.0 * scale;
        let bx = cx - bw / 2.0;
        let by = cy - h * 0.5 - 8.0 * scale;
        draw_rectangle(
            bx - 1.0,
            by - 1.0,
            bw + 2.0,
            bh + 2.0,
            Color::new(0.0, 0.0, 0.0, 0.65),
        );
        let frac = (gun.hp as f32 / loyal_defender_core::combat::HP as f32).clamp(0.0, 1.0);
        let col = if frac > 0.5 {
            theme::OLIVE_BRIGHT
        } else if frac > 0.25 {
            Color::new(0.95, 0.75, 0.15, 1.0)
        } else {
            theme::ALERT
        };
        draw_rectangle(bx, by, bw * frac, bh, col);
    }
}

/// Small world texts (the >=24 pt banners are handled by the banner system).
fn draw_texts(state: &GameState, assets: &Assets, scale: f32) {
    for t in state.texts() {
        if t.size >= 24 {
            continue; // banner territory
        }
        let alpha = ((t.ticks as f32) / 25.0).clamp(0.0, 1.0);
        let font_size = ((t.size as f32 * scale).max(8.0)) as u16;
        let col = Color::new(
            theme::GOLD_SOFT.r,
            theme::GOLD_SOFT.g,
            theme::GOLD_SOFT.b,
            alpha,
        );
        crate::ui::draw_text_outlined_centered(assets, &t.text, t.x, t.y, font_size, col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Project a world point through the world camera to logical screen
    /// coordinates (y down, origin top-left), mirroring what the GPU does.
    fn project(cam: &Camera2D, x: f32, y: f32, sw: f32, sh: f32) -> Vec2 {
        let clip = cam.matrix() * Vec4::new(x, y, 0.0, 1.0);
        let ndc = Vec2::new(clip.x / clip.w, clip.y / clip.w);
        Vec2::new((ndc.x * 0.5 + 0.5) * sw, (0.5 - ndc.y * 0.5) * sh)
    }

    fn assert_close(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "expected {b}, got {a}");
    }

    #[test]
    fn world_view_screen_world_roundtrip() {
        let view = WorldView {
            scale: 1.5,
            ox: 40.0,
            oy: 12.0,
        };
        let world = Vec2::new(235.5, 118.25);
        let screen = view.to_screen(world.x, world.y);
        let back = view.to_world(screen);
        assert!((back.x - world.x).abs() < 1e-4);
        assert!((back.y - world.y).abs() < 1e-4);
    }

    /// The core world is y-down: ground/surface rows are large y (screen
    /// bottom) and planes fly at small y (screen top). The camera must render
    /// it the same way `to_screen` maps it, or the world appears upside down
    /// (the original defect: terrain hills at the top, sky/clouds below).
    #[test]
    fn camera_maps_ground_low_and_planes_high() {
        let (sw, sh) = (320.0, 180.0);
        let (cam, view) = world_view_for(sw, sh, sw, sh, Vec2::ZERO);

        // Ground surface near the bottom of the world, per core generation
        // (top of ground 4/5..19/20 of world height).
        let ground = Vec2::new(160.0, 153.0);
        let plane = Vec2::new(160.0, 20.0);
        let ground_screen = project(&cam, ground.x, ground.y, sw, sh);
        let plane_screen = project(&cam, plane.x, plane.y, sw, sh);

        assert!(ground_screen.y > sh * 0.5, "ground must be in lower half");
        assert!(plane_screen.y < sh * 0.5, "plane must be in upper half");
        assert!(
            plane_screen.y < ground_screen.y,
            "small world y (sky) must be above large world y (ground)"
        );

        // Camera projection and touch mapping agree: a tap where the player
        // sees the ground lands on the ground in world space.
        for p in [ground, plane, Vec2::new(0.0, 0.0), Vec2::new(sw, sh)] {
            let cam_screen = project(&cam, p.x, p.y, sw, sh);
            let view_screen = view.to_screen(p.x, p.y);
            assert_close(cam_screen.x, view_screen.x);
            assert_close(cam_screen.y, view_screen.y);
            let back = view.to_world(cam_screen);
            assert_close(back.x, p.x);
            assert_close(back.y, p.y);
        }
    }

    /// Letterboxed viewports must keep the same orientation and place the
    /// visible world rect exactly on the screen (background and terrain are
    /// drawn in that rect with positive height; nothing is vertically
    /// flipped).
    #[test]
    fn letterboxed_camera_keeps_background_upright() {
        let (sw, sh) = (800.0, 480.0);
        let (world_w, world_h) = (480.0, 320.0);
        let (cam, view) = world_view_for(world_w, world_h, sw, sh, Vec2::ZERO);

        let rect = view.visible_rect_for(sw, sh);
        let top_left = project(&cam, rect.x, rect.y, sw, sh);
        let bottom_right = project(&cam, rect.x + rect.w, rect.y + rect.h, sw, sh);
        assert_close(top_left.x, 0.0);
        assert_close(top_left.y, 0.0);
        assert_close(bottom_right.x, sw);
        assert_close(bottom_right.y, sh);

        // A point higher in the world (smaller y) is drawn higher on screen:
        // the background's sky row stays at the top, its water row at the
        // bottom.
        let sky = project(&cam, rect.x + rect.w / 2.0, rect.y + 4.0, sw, sh);
        let water = project(&cam, rect.x + rect.w / 2.0, rect.y + rect.h - 4.0, sw, sh);
        assert!(sky.y < water.y);
    }

    #[test]
    fn encode_region_handles_negative_decoration_origin_without_panic() {
        let mut rng = loyal_defender_core::GameRng::new(42);
        let mut terrain = Terrain::generate(&mut rng, 120, 80);
        // Carve a pixel to ensure carved pixels stay transparent even under a mask.
        terrain.pixels[10 * 120 + 10] = 0;
        let mod_pct = vec![100u8; 120 * 80];
        let mask = DecoMask {
            x: -5,
            y: -4,
            w: 20,
            h: 20,
            rgba: vec![255u8; 20 * 20 * 4],
        };
        let mut buf = vec![0u8; 120 * 80 * 4];
        encode_region(
            &terrain,
            &mod_pct,
            &[mask],
            &RectI {
                x0: 0,
                y0: 0,
                x1: 120,
                y1: 80,
            },
            &mut buf,
            120,
        );
        // Carved air pixel must stay alpha 0.
        assert_eq!(buf[(10 * 120 + 10) * 4 + 3], 0);
    }
}
