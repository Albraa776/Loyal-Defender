# Rendering invariants (game crate)

These rules keep the world visually correct and the UI readable. They are
enforced by unit tests in `game/src/render.rs`.

## Coordinate conventions

- **Core simulation is y-down.** `core::Terrain::pixels` row 0 is the top of
  the world (sky); ground occupies the lower ~16 % of the world; `highest_row()`
  returns the smallest y. Planes spawn at small/negative y, gravity is +y.
  This matches the original SurfaceView/Canvas engine.
- **`WorldView` (`to_screen` / `to_world`) is y-down screen space.** Touch,
  tap-to-fire, walk and dig mapping all go through it. It is the same mapping
  the HUD/UI code uses, so what you tap is what you see.
- **The world camera is y-down too**, so world draws use core coordinates
  directly:

  ```rust
  // render.rs — world_view_for()
  // Negative height flips macroquad's y-up display-rect convention back to
  // y-down. A positive-height rect here mirrors every world draw vertically
  // (ground at the top, sky at the bottom).
  Camera2D::from_display_rect(Rect::new(x0, y0 + vh, vw, -vh))
  ```

  Everything inside `draw_world` — background, parallax clouds, terrain
  texture, sprites, particles, scorch decals, world text — inherits this
  mapping. Do not apply per-item `flip_y`; only horizontal `flip_x` facing is
  legitimate.
- **UI is screen space** (`set_default_camera`): menus, HUD, banners, pause
  overlay, game-over. Text must never be mirrored.

## Aircraft animation and damage effects (v1.1.0)

The animated-aircraft and crash work must stay inside the existing camera
contract:

- **Banking** and **vertical bobbing** should be presentation-layer transforms
  on the plane sprite (rotation/offset), leaving the simulation position and the
  world camera untouched.
- **Rotors, props and exhaust** are drawn in world space under the same camera.
- **Hit flash, sparks, smoke and wreck parts** are world-space effects; only the
  horizontal facing flip (`flip_x`) is legitimate, never a per-item `flip_y`.
- These effects do not require a render-target/post-processing pass, so the
  y-down camera invariant above still applies.

## Macroquad specifics (0.4.16)

`Camera2D::from_display_rect` builds a y-up rect: `zoom.y = -2/h`, then
`invert_y = -1` is applied when rendering without a render target, leaving a
net y-up mapping. Passing a negative height cancels it. If the renderer ever
draws the world into a `RenderTarget` (post-processing), revisit this: the
`invert_y` term behaves differently for render-target passes, and the camera
invariant must be re-verified with the projection tests.

## Regression tests

- `camera_maps_ground_low_and_planes_high` — real `Camera2D::matrix()` output:
  a ground point maps to the lower half, a plane point to the upper half;
  camera output agrees with `WorldView::to_screen`; `to_screen(to_world(p))`
  round-trips.
- `letterboxed_camera_keeps_background_upright` — visible-rect corners map to
  screen corners; sky rows map above water rows (background/terrain quad is
  not flipped).
