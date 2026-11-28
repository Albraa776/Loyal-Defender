//! Diggable per-pixel terrain — port of `d/bve.java` + `d/bzf.java` +
//! `d/bzh.java` (heightmap, midpoint-displacement hills, grass, houses, trees,
//! dig ops, surface queries, highest-terrain tracking).
//!
//! Pixel model: one `i32` per pixel; `0` = air (dug/transparent), non-zero =
//! solid ground color. `is_solid(x, y)` mirrors `bzf.a(x, y)` (out-of-bounds x
//! counts solid; below the bitmap it returns the "bottomless" flag).

use crate::difficulty::GROUND_FRACTION;
use crate::rng::GameRng;

/// `grassColors` array (res/values/arrays.xml, 9 greens).
pub const GRASS_COLORS: [u32; 9] = [
    0xff33_6600,
    0xff66_9933,
    0xff99_cc66,
    0xff33_3300,
    0xff66_6600,
    0xff66_6633,
    0xffcc_ff66,
    0xff99_cc33,
    0xff66_9900,
];

/// `houseFoundationColors` (3 dark grays) — strip under houses.
pub const HOUSE_FOUNDATION_COLORS: [u32; 3] = [0xff33_3333, 0xff66_6666, 0xff11_1111];

/// Dig operation codes (kept from `bzf.a(x, y, radius, op, removeLoose)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigOp {
    /// op 1 — carve circle to air, optionally removing loose patches.
    Carve,
    /// op 2 — mark pixels `-22016` (vestigial pre-dug-hole marker).
    Mark,
    /// op 0 — darken solid pixels to 70% (scorch marks).
    Scorch,
}

/// Decorative (and solid) baked decoration, kept as a record for rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decoration {
    /// `house.png` footprint (x, y, w, h, floors).
    House {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        floors: i32,
    },
    /// tree/stump/bush footprint (x, y, w, h, kind 0..8).
    Tree {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        kind: i32,
    },
}

/// Unscaled source bitmap sizes for the decoration table
/// (`bxi.f()` = rnd(8) → [tree1, tree2, tree3, stump1, stump2, stump3, bush1, bush2]).
pub const TREE_KINDS: [(i32, i32); 8] = [
    (229, 304), // tree1
    (229, 304), // tree2
    (229, 304), // tree3
    (166, 63),  // stump1
    (86, 68),   // stump2
    (83, 35),   // stump3
    (69, 58),   // bush1
    (106, 106), // bush2
];

/// `house.png` source size (66x46) — also the walking surface-search depth
/// (`bwh.a = bxi.a().M().getHeight() / 2`).
pub const HOUSE_W: i32 = 66;
pub const HOUSE_H: i32 = 46;

/// Terrain: pixel array + heightmap + decorations.
#[derive(Debug, Clone)]
pub struct Terrain {
    pub width: i32,
    pub height: i32,
    /// `width * height` colors, row-major; 0 = air.
    pub pixels: Vec<u32>,
    /// Heightmap at generation time (may drift out of sync after digging —
    /// collision always uses `pixels`).
    pub heightmap: Vec<i32>,
    /// Highest row containing any solid pixel (`bzh.c()`), recomputed lazily.
    highest_row: i32,
    /// Below-screen solidity: false = water (fall off), true = bottomless.
    bottomless: bool,
    pub decorations: Vec<Decoration>,
}

impl Terrain {
    /// Generate a fresh world (`bve` constructor + `bve.a(lowest, highest, params)`).
    pub fn generate(rng: &mut GameRng, width: i32, height: i32) -> Self {
        // `bve.g()`: top of ground between 4/5·h and 19/20·h.
        let highest = (height * 4) / 5;
        let lowest = ((height - highest) * 3) / 4 + highest;

        // Roughness params `bve.a()`: rnd pick of {1,2,4,6,8,25}; house spacing
        // from {50,300,500} (+100 when roughness == 1); tree spacing drawn
        // then overridden to 50 (`bvgVar.c = 50` twice) — the discarded draw
        // still consumes RNG, exactly like the original.
        let roughness = match rng.next_int_bounded(6) {
            0 => 1,
            1 => 2,
            2 => 4,
            3 => 6,
            4 => 8,
            _ => 25,
        };
        let mut house_spacing = match rng.next_int_bounded(3) {
            0 => 50,
            1 => 300,
            _ => 500,
        };
        let _tree_spacing_draw = rng.next_int_bounded(3);
        let tree_spacing = 50;
        if roughness == 1 {
            house_spacing += 100;
        }

        let mut hm = vec![0i32; width as usize];
        hm[0] = rng.next_int_bounded(lowest - highest) + highest;
        hm[width as usize - 1] = rng.next_int_bounded(lowest - highest) + highest;
        midpoint_displace(rng, &mut hm, 0, width - 1, roughness);
        lift_lower_to_fraction(&mut hm, height, GROUND_FRACTION);

        let mut terrain = Self {
            width,
            height,
            pixels: vec![0u32; (width * height) as usize],
            heightmap: hm,
            highest_row: height,
            bottomless: false,
            decorations: Vec::new(),
        };
        terrain.rasterize_heightmap();
        terrain.paint_grass(rng);
        terrain.place_houses_and_trees(rng, house_spacing, tree_spacing);
        terrain.recompute_highest();
        terrain
    }

    /// `bzf.a(int[])` — fill rows above the heightmap with air; below stays
    /// the "earth" base color.
    fn rasterize_heightmap(&mut self) {
        let base = 0xff55_3311u32; // earth color (background bitmap base)
        for x in 0..self.width as usize {
            let top = self.heightmap[x].clamp(0, self.height);
            for y in 0..self.height as usize {
                let idx = y * self.width as usize + x;
                self.pixels[idx] = if (y as i32) < top { 0 } else { base };
            }
        }
    }

    /// `bve.k()` — the top 6 rows under the surface get random grass colors.
    fn paint_grass(&mut self, rng: &mut GameRng) {
        for x in 0..self.width as usize {
            for row in 1..7 {
                let y = self.heightmap[x] - row;
                if (0..self.height).contains(&y) {
                    let c = GRASS_COLORS[rng.next_int_bounded(GRASS_COLORS.len() as i32) as usize];
                    self.set_pixel(x as i32, y, c);
                }
            }
        }
    }

    /// `bve.c(treeSpacing, houseSpacing)` — interleaved houses/trees walk.
    fn place_houses_and_trees(&mut self, rng: &mut GameRng, house_spacing: i32, tree_spacing: i32) {
        let limit = self.width - 100;
        let mut hx = rng.next_int_bounded(house_spacing) + 100;
        let mut tx = rng.next_int_bounded(tree_spacing) + 100;
        while hx < limit && tx < limit {
            if hx < tx {
                let floors = rng.next_int_bounded(3);
                let w = self.place_house(rng, hx, floors);
                tx += w;
                hx += w + rng.next_int_bounded(house_spacing);
            } else {
                let kind = rng.next_int_bounded(8);
                let w = self.place_tree(rng, tx, kind);
                tx += rng.next_int_bounded(tree_spacing) + w;
                hx += w;
            }
        }
    }

    /// `bve.d(x, floors)` — house at a local minimum: foundation strip + 1..3
    /// stacked floors (floors reduced so the top stays below h/3).
    /// Returns the house width in scaled pixels (66·d()).
    fn place_house(&mut self, rng: &mut GameRng, x: i32, floors: i32) -> i32 {
        let scale = crate::rng::scale_for_height(self.height as f32);
        let w = (HOUSE_W as f32 * scale).round() as i32;
        let h = (HOUSE_H as f32 * scale).round() as i32;
        if x <= 0 || x + w >= self.width {
            return 0;
        }
        // Local minimum of the heightmap across the house footprint.
        let mut min_x = x;
        for i in x..(x + w).min(self.width) {
            if self.heightmap[i as usize] < self.heightmap[min_x as usize] {
                min_x = i;
            }
        }
        let y_min = ((self.heightmap[min_x as usize] - 6 - 1).min(self.height - 2)).max(0);
        // Foundation strip from y_min down to the bottom (air pixels only).
        for y in y_min..self.height {
            for px in x..(x + w).min(self.width) {
                if self.pixel(px, y) == 0 {
                    let c = HOUSE_FOUNDATION_COLORS[rng.next_int_bounded(3) as usize];
                    self.set_pixel(px, y, c);
                }
            }
        }
        // Stack floors upward, keeping the top below h/3 (exact loop).
        let mut top = y_min - h;
        let mut floors_left = floors;
        while floors_left > 1
            && ((top as f32) - (floors_left as f32 * h as f32)) < self.height as f32 * 0.333_333_34
        {
            floors_left -= 1;
        }
        for _ in 0..floors_left {
            self.bake_rect(x, top, w, h);
            top -= h;
        }
        self.decorations.push(Decoration::House {
            x,
            y: y_min - h,
            w,
            h,
            floors: floors_left + 1,
        });
        w
    }

    /// `bve.a(x, bitmap)` — tree/stump/bush at scale `0.5 - rnd()*0.1`.
    /// Returns the scaled width.
    fn place_tree(&mut self, rng: &mut GameRng, x: i32, kind: i32) -> i32 {
        let scale = 0.5 - rng.next_float() * 0.1;
        let (bw, bh) = TREE_KINDS[kind as usize];
        let w = (bw as f32 * scale) as i32;
        let h = (bh as f32 * scale) as i32;
        let cx = x + w / 2;
        let half = (90.0f32 * scale) as i32 / 2;
        let x1 = cx - half;
        let x2 = cx + half;
        if x2 < self.width && x1 >= 0 {
            // Highest (southernmost) ground across the crown span.
            let mut max_h = self.heightmap[x1 as usize];
            for i in x1..x2.min(self.width) {
                if self.heightmap[i as usize] > max_h {
                    max_h = self.heightmap[i as usize];
                }
            }
            let y = (((max_h - 6) as f32 - (bh as f32 * scale) + (20.0 * scale)) as i32)
                .min(self.height);
            self.bake_rect(x, y, w, h);
            self.decorations.push(Decoration::Tree { x, y, w, h, kind });
        }
        w
    }

    /// Bake a solid rectangle (approximates bitmap-alpha baking of the
    /// original; the app layer can replace this with sprite-mask baking via
    /// `set_pixel`).
    fn bake_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for py in y.max(0)..(y + h).min(self.height) {
            for px in x.max(0)..(x + w).min(self.width) {
                self.set_pixel(px, py, 0xff33_2211);
            }
        }
    }

    // ------------------------------------------------------------------
    // Pixel queries (`bzf.a/b/c`)

    /// `bzf.a(x, y)` — true when the pixel is AIR (or out of bounds; below the
    /// bitmap it answers with the bottomless flag).
    pub fn is_air(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x >= self.width {
            return true;
        }
        if y >= self.height {
            return !self.bottomless;
        }
        self.pixels[(y * self.width + x) as usize] == 0
    }

    /// Inverse of [`is_air`] at the collision call sites.
    pub fn is_solid(&self, x: i32, y: i32) -> bool {
        !self.is_air(x, y)
    }

    /// `bzf.c(x, y)` — raw pixel color (0 = air, -1 outside).
    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return u32::MAX;
        }
        self.pixels[(y * self.width + x) as usize]
    }

    /// `bzf.b(x, y)` — first solid row scanning down from `y` (returns `y`
    /// when already solid; `height-1` when none). Outside returns `y`.
    pub fn ground_below(&self, x: i32, y: i32) -> i32 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return y;
        }
        if self.pixels[(y * self.width + x) as usize] != 0 {
            return y;
        }
        let mut yy = y;
        while yy < self.height {
            if self.pixels[(yy * self.width + x) as usize] != 0 {
                return yy - 1;
            }
            yy += 1;
        }
        self.height - 1
    }

    /// `bzf.a(x, y, depth)` — surface search: the row of the nearest air pixel
    /// above/below `(x, y)` within `depth` steps (alternating), or `-1.0` when
    /// the point is buried deeper than `depth`.
    pub fn surface_search(&self, x: i32, y: i32, depth: i32) -> f32 {
        if x < 0 || x >= self.width || y < 0 || y >= self.height {
            return -1.0;
        }
        if self.pixels[(y * self.width + x) as usize] == 0 {
            return y as f32;
        }
        let mut up = y - 1;
        for down in (y + 1..).take(depth as usize) {
            if down < self.height && self.pixels[(down * self.width + x) as usize] == 0 {
                return down as f32;
            }
            if up >= 0 && self.pixels[(up * self.width + x) as usize] == 0 {
                return up as f32;
            }
            up -= 1;
        }
        -1.0
    }

    // ------------------------------------------------------------------
    // Digging (`bzf.a(x, y, radius, op, removeLoose)`)

    /// Apply a dig operation. `remove_loose` only applies to carve ops with
    /// `radius <= 20*d()` (the original skips the flood pass for larger
    /// bomb craters, `bzf.a(): if (i3 > h()) return 0`).
    pub fn dig(&mut self, cx: i32, cy: i32, radius: i32, op: DigOp, remove_loose: bool) {
        let scale = crate::rng::scale_for_height(self.height as f32);
        let r2 = radius * radius;
        let x0 = (cx - radius).max(0);
        let x1 = (cx + radius).min(self.width);
        let y0 = (cy - radius).max(0);
        let y1 = (cy + radius).min(self.height);
        for y in y0..y1 {
            let dy = y - cy;
            for x in x0..x1 {
                let dx = x - cx;
                if dx * dx + dy * dy > r2 {
                    continue;
                }
                let idx = (y * self.width + x) as usize;
                let p = self.pixels[idx];
                match op {
                    DigOp::Carve => self.pixels[idx] = 0,
                    DigOp::Mark => {
                        if p != 0 {
                            self.pixels[idx] = 0xFFFF_AA00; // -22016
                        }
                    }
                    DigOp::Scorch => {
                        if p != 0 {
                            let r = (((p >> 16) & 0xFF) as f64 * 0.7) as u32;
                            let g = (((p >> 8) & 0xFF) as f64 * 0.7) as u32;
                            let b = ((p & 0xFF) as f64 * 0.7) as u32;
                            self.pixels[idx] = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                        }
                    }
                }
            }
        }
        if op == DigOp::Carve && remove_loose && radius <= (20.0 * scale) as i32 {
            self.remove_loose_patches(cx, cy, radius + (15.0 * scale) as i32);
        }
        self.recompute_highest();
    }

    /// Loose-patch cleanup: inside the box `(cx±span, cy±span)` every solid
    /// patch *not* connected (4-neighbour) to the box border is removed —
    /// the semantic of the original's flood fill (`bzf.a(int[]...)`).
    fn remove_loose_patches(&mut self, cx: i32, cy: i32, span: i32) {
        let x0 = (cx - span).max(0);
        let x1 = (cx + span).min(self.width);
        let y0 = (cy - span).max(0);
        let y1 = (cy + span).min(self.height);
        let w = (x1 - x0) as usize;
        let h = (y1 - y0) as usize;
        if w == 0 || h == 0 {
            return;
        }
        // keep[x][y] = connected to border through solid pixels.
        let mut keep = vec![false; w * h];
        let solid = |kx: usize, ky: usize| -> bool {
            self.pixels[((y0 as usize + ky) * self.width as usize) + x0 as usize + kx] != 0
        };
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for kx in 0..w {
            for ky in [0usize, h - 1] {
                if solid(kx, ky) && !keep[ky * w + kx] {
                    keep[ky * w + kx] = true;
                    stack.push((kx, ky));
                }
            }
        }
        for ky in 0..h {
            for kx in [0usize, w - 1] {
                if solid(kx, ky) && !keep[ky * w + kx] {
                    keep[ky * w + kx] = true;
                    stack.push((kx, ky));
                }
            }
        }
        while let Some((kx, ky)) = stack.pop() {
            for (nx, ny) in [
                (kx.wrapping_sub(1), ky),
                (kx + 1, ky),
                (kx, ky.wrapping_sub(1)),
                (kx, ky + 1),
            ] {
                if nx < w && ny < h && !keep[ny * w + nx] && solid(nx, ny) {
                    keep[ny * w + nx] = true;
                    stack.push((nx, ny));
                }
            }
        }
        for ky in 0..h {
            for kx in 0..w {
                if !keep[ky * w + kx] {
                    let idx = ((y0 as usize + ky) * self.width as usize) + x0 as usize + kx;
                    self.pixels[idx] = 0;
                }
            }
        }
    }

    /// Gun dig-path carving — `GameStateController.b(x, y)`:
    /// `bve.a(x, y, 4*d(), false)` → carve radius `4*d()` without loose removal.
    pub fn dig_path_step(&mut self, x: i32, y: i32) {
        let scale = crate::rng::scale_for_height(self.height as f32);
        self.dig(x, y, (4.0 * scale) as i32, DigOp::Carve, false);
    }

    // ------------------------------------------------------------------
    // Highest terrain (`bzh`)

    /// Highest row containing a solid pixel (screen `y` of the terrain top).
    pub fn highest_row(&self) -> i32 {
        self.highest_row
    }

    pub fn recompute_highest(&mut self) {
        self.highest_row = self.height;
        for y in 0..self.height {
            let row = y * self.width;
            if self.pixels[row as usize..(row + self.width) as usize]
                .iter()
                .any(|&p| p != 0)
            {
                self.highest_row = y;
                return;
            }
        }
    }

    /// `bzf.a(boolean)` — bottomless mode (Classic): below-screen is solid.
    pub fn set_bottomless(&mut self, bottomless: bool) {
        self.bottomless = bottomless;
    }

    pub fn bottomless(&self) -> bool {
        self.bottomless
    }

    fn set_pixel(&mut self, x: i32, y: i32, color: u32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        self.pixels[(y * self.width + x) as usize] = color;
    }
}

/// `bve.e(l, r)` — recursive midpoint displacement with
/// `h[mid] = (h[l]+h[r])/2 + (rnd(span) - span/2) / roughness`
/// (Java integer division truncates toward zero).
fn midpoint_displace(rng: &mut GameRng, hm: &mut [i32], l: i32, r: i32, roughness: i32) {
    if l + 1 >= r {
        return;
    }
    let mid = (l + r) / 2;
    let span = r - l;
    let displacement = (rng.next_int_bounded(span) - span / 2) / roughness;
    hm[mid as usize] = (hm[l as usize] + hm[r as usize]) / 2 + displacement;
    midpoint_displace(rng, hm, l, mid, roughness);
    midpoint_displace(rng, hm, mid, r, roughness);
}

/// `bve.i()`/`j()` — lift or lower the whole heightmap until the ground area
/// equals `fraction * width * height` (`bve.j()`: columns above the screen
/// count full height, below zero count nothing).
pub fn ground_area(hm: &[i32], height: i32) -> i64 {
    hm.iter()
        .map(|&h| {
            if h <= 0 {
                height as i64
            } else if h > height {
                0
            } else {
                (height - h) as i64
            }
        })
        .sum()
}

fn lift_lower_to_fraction(hm: &mut [i32], height: i32, fraction: f64) {
    let target = (fraction * hm.len() as f64 * height as f64) as i64;
    if ground_area(hm, height) < target {
        while ground_area(hm, height) < target {
            for h in hm.iter_mut() {
                *h -= 1;
            }
        }
    } else {
        while ground_area(hm, height) > target {
            for h in hm.iter_mut() {
                *h += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heightmap_area_hits_target() {
        let mut rng = GameRng::new(4242);
        let t = Terrain::generate(&mut rng, 480, 320);
        let area = ground_area(&t.heightmap, t.height);
        let target = (GROUND_FRACTION * 480.0 * 320.0) as i64;
        assert!(
            (area - target).abs() < 480,
            "16% ground area within one column-width (original overshoots)"
        );
        let top = *t.heightmap.iter().min().unwrap();
        let bottom = *t.heightmap.iter().max().unwrap();
        assert!(bottom >= (320 * 4) / 5, "ground lower bound 4/5*h");
        assert!(top <= ((320 - (320 * 4 / 5)) * 3) / 4 + (320 * 4) / 5);
    }

    #[test]
    fn dig_carves_and_surface_follows() {
        let mut rng = GameRng::new(7);
        let mut t = Terrain::generate(&mut rng, 480, 320);
        let cy = t.heightmap[100];
        assert!(t.is_solid(100, cy));
        t.dig(100, cy, 12, DigOp::Carve, true);
        assert!(t.is_air(100, cy));
        // Surface search finds air within depth.
        let s = t.surface_search(100, cy + 12, 30);
        assert!(s >= 0.0);
    }

    #[test]
    fn scorch_darkens() {
        let mut rng = GameRng::new(8);
        let mut t = Terrain::generate(&mut rng, 480, 320);
        let x = 50;
        let y = t.heightmap[50] + 4;
        let before = t.pixel(x, y);
        assert_ne!(before, 0);
        t.dig(x, y, 3, DigOp::Scorch, false);
        let after = t.pixel(x, y);
        let r0 = (before >> 16) & 0xFF;
        let r1 = (after >> 16) & 0xFF;
        assert!(r1 < r0);
    }

    #[test]
    fn bottomless_mode() {
        let mut rng = GameRng::new(9);
        let mut t = Terrain::generate(&mut rng, 480, 320);
        assert!(!t.is_solid(10, t.height + 5));
        t.set_bottomless(true);
        assert!(t.is_solid(10, t.height + 5));
    }

    #[test]
    fn highest_row_tracks_digging() {
        let mut rng = GameRng::new(10);
        let mut t = Terrain::generate(&mut rng, 480, 320);
        let before = t.highest_row();
        assert!(before < t.height);
        // Dig away the very top of the highest column.
        let mut min_x = 0;
        for x in 0..t.width {
            if t.heightmap[x as usize] < t.heightmap[min_x as usize] {
                min_x = x;
            }
        }
        let y = t.heightmap[min_x as usize];
        t.dig(min_x, y, 8, DigOp::Carve, false);
        t.recompute_highest();
        assert!(t.highest_row() >= before);
    }
}
