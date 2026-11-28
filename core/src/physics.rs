//! Movement primitives — ports of `bwh.d(float)` (walking surface-snap),
//! `bwh.e(float)` (pixel-stepped horizontal), `bwh.f(float)` (pixel-stepped
//! vertical), `bwh.a(float, boolean)` (aggressive vertical, used by bombs) and
//! `bwh.A()` (snap up onto the surface).
//!
//! Return codes match the original: 0 = blocked by terrain, 1 = moved out of
//! bounds, 2 = moved freely.

use crate::entities::Body;
use crate::terrain::Terrain;

/// `bwh.B()` — returns **true when the body is clear to move**: flying bodies
/// (`no_terrain`, the `D` shortcut) are always clear; otherwise every contour
/// point must sit on an air pixel. (The original's extra in-screen-x clause is
/// gated behind `C = true` for every entity, so it never fires.)
pub fn contours_clear(terrain: &Terrain, body: &Body) -> bool {
    if body.no_terrain {
        return true;
    }
    for (px, py) in body.contour_points() {
        if terrain.is_solid(px as i32, py as i32) {
            return false;
        }
    }
    true
}

/// `bwh.d(float)` — walking move: shift x by `delta` (already in pixels),
/// surface-snap the front contour point within `depth`, revert when the
/// front point would bury deeper than `depth`.
pub fn move_walking(terrain: &Terrain, body: &mut Body, delta: f32, depth: i32) -> i32 {
    let old_x = body.x;
    body.x += delta;
    // Clamp to the screen like the original.
    if body.x < 0.0 {
        body.x = 0.0;
    } else if body.x + body.w as f32 >= terrain.width as f32 {
        body.x = (terrain.width - body.w) as f32;
    }
    // Surface-snap the front contour point (index 0, like the original).
    let (fx, fy) = body.contour_points()[0];
    let surface = terrain.surface_search(fx as i32, fy as i32, depth);
    if surface >= 0.0 {
        body.y += surface - fy;
        return 2;
    }
    // Revert; blocked.
    body.x = old_x;
    let (fx, fy) = body.contour_points()[0];
    if fx < 0.0 || fx >= terrain.width as f32 || fy < 0.0 || fy >= terrain.height as f32 {
        return 0;
    }
    1
}

/// `bwh.e(float)` — pixel-stepped horizontal move; reverts on terrain contact.
pub fn move_horizontal(terrain: &Terrain, body: &mut Body, delta: f32) -> i32 {
    let target = body.x + delta;
    if body.no_terrain {
        body.x = target;
    } else {
        let step = if delta > 0.0 { 1.0 } else { -1.0 };
        let mut moved = 0.0f32;
        while moved.abs() < delta.abs() {
            let trial = body.x + step;
            body.x = trial;
            moved += step;
            if !contours_clear(terrain, body) {
                body.x -= step;
                return 0;
            }
        }
        body.x = target;
    }
    let bottom = body.y;
    if bottom >= terrain.height as f32
        || (body.x + body.w as f32) < 0.0
        || body.x >= terrain.width as f32
        || (body.y + body.h as f32) < 0.0
    {
        return 1;
    }
    2
}

/// `bwh.f(float)` — pixel-stepped vertical move; reverts on terrain contact.
pub fn move_vertical(terrain: &Terrain, body: &mut Body, delta: f32) -> i32 {
    let target = body.y + delta;
    if body.no_terrain {
        body.y = target;
    } else {
        let step = if delta > 0.0 { 1.0 } else { -1.0 };
        let mut moved = 0.0f32;
        while moved.abs() < delta.abs() {
            let trial = body.y + step;
            body.y = trial;
            moved += step;
            if !contours_clear(terrain, body) {
                body.y -= step;
                return 0;
            }
        }
        body.y = target;
    }
    let bottom = body.y;
    if bottom >= terrain.height as f32
        || (body.x + body.w as f32) < 0.0
        || body.x >= terrain.width as f32
        || (body.y + body.h as f32) < 0.0
    {
        return 1;
    }
    2
}

/// `bwh.a(float, boolean)` — aggressive vertical move used by falling bombs:
/// jump the whole distance; on terrain contact fall back to the pixel-stepped
/// move so the bomb stops exactly on the surface (when `fallback`).
pub fn move_vertical_aggressive(
    terrain: &Terrain,
    body: &mut Body,
    delta: f32,
    fallback: bool,
) -> i32 {
    let old_y = body.y;
    body.y += delta;
    if !body.no_terrain && !contours_clear(terrain, body) {
        body.y = old_y;
        if fallback {
            return move_vertical(terrain, body, delta);
        }
        return 0;
    }
    let bottom = body.y;
    if bottom >= terrain.height as f32
        || (body.x + body.w as f32) < 0.0
        || body.x >= terrain.width as f32
        || (body.y + body.h as f32) < 0.0
    {
        return 1;
    }
    2
}

/// `bwh.A()` — snap up until the contour touches terrain (units detaching from
/// parachutes pop out of the ground one pixel at a time).
pub fn snap_up(terrain: &Terrain, body: &mut Body) {
    let mut guard = 0;
    while !contours_clear(terrain, body) && guard < terrain.height {
        body.y -= 1.0;
        guard += 1;
    }
}

/// Quadratic jump decay helper — `bwm.O()`: `v -= v*|v|*0.05` per frame
/// (implemented as `M -= M²·0.05` toward zero).
pub fn decay_axis(v: f32) -> f32 {
    let f = v * v * 0.05;
    if v < 0.0 {
        v + f
    } else {
        v - f
    }
}

/// `bwm.a(float dx, float dy)` impulse magnitude:
/// `p = min(|dy/dx|, 3)/4 + 1` (dx == 0 → 3/4 + 1);
/// normal jump `p + 2.6`, last jump `p*2.6 - 0.8`; `(M, N)` normalized to it.
pub fn jump_impulse(dx: f32, dy: f32, last_jump: bool) -> (f32, f32) {
    let p = if dx != 0.0 {
        (dy / dx).abs().min(3.0) / 4.0 + 1.0
    } else {
        3.0 / 4.0 + 1.0
    };
    let magnitude = if last_jump { p * 2.6 - 0.8 } else { p + 2.6 };
    let len = (dx * dx + dy * dy).sqrt();
    if len == 0.0 {
        return (0.0, 0.0);
    }
    let scale = magnitude / len;
    (dx * scale, dy * scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::Contour;
    use crate::rng::GameRng;

    fn flat_terrain() -> Terrain {
        let mut rng = GameRng::new(5);
        let mut t = Terrain::generate(&mut rng, 480, 320);
        // Flatten to a clean walkable floor for predictable tests.
        for x in 0..t.width as usize {
            t.heightmap[x] = 280;
        }
        t.pixels = vec![0u32; (480 * 320) as usize];
        for y in 280..320 {
            for x in 0..480 {
                t.pixels[y * 480 + x] = 0xff55_3311;
            }
        }
        t.recompute_highest();
        t
    }

    #[test]
    fn walking_snaps_to_surface() {
        let t = flat_terrain();
        let mut body = Body::new(100.0, 279.0 - 38.0, 18, 39, Contour::BottomLeft);
        let r = move_walking(&t, &mut body, 1.2, 23);
        assert_eq!(r, 2, "walk snaps to terrain");
        // Bottom-left corner sits on the surface row.
        assert!((body.y + 38.0 - 280.0).abs() <= 1.0);
    }

    #[test]
    fn walking_blocked_at_walls() {
        let mut t = flat_terrain();
        for y in 200..320 {
            for x in 200..210 {
                t.pixels[y * 480 + x] = 0xff00_ff00;
            }
        }
        t.recompute_highest();
        // The gun's contour is the bottom-left corner (`bwh.o[0]`), so the
        // left corner must enter the wall for the surface search to fail.
        let mut body = Body::new(180.0, 279.0 - 38.0, 18, 39, Contour::BottomLeft);
        let r = move_walking(&t, &mut body, 25.0, 23);
        assert_eq!(r, 1, "wall blocks (surface search fails inside the wall)");
        assert!(body.x < 200.0);
    }

    #[test]
    fn falling_stops_on_ground() {
        let t = flat_terrain();
        // Realistic per-frame fall step (~3-5 px): the aggressive move checks
        // the final position, so the contour must land inside the ground.
        let mut body = Body::new(50.0, 240.0, 18, 39, Contour::BottomLeft);
        let r = move_vertical_aggressive(&t, &mut body, 30.0, true);
        assert_eq!(r, 0, "bomb stops at surface");
        assert!((body.y + 39.0 - 280.0).abs() <= 1.0);
    }

    #[test]
    fn jump_impulse_shape() {
        let (dx, dy) = jump_impulse(3.0, 4.0, false);
        let len = (dx * dx + dy * dy).sqrt();
        // p = min(4/3,3)/4+1 = 4/3; magnitude = 4/3 + 2.6
        assert!((len - (4.0f32 / 3.0 + 2.6)).abs() < 1e-4);
    }
}
