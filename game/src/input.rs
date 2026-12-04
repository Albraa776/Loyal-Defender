//! Input: touch/mouse gestures (tap=fire, hold=walk, swipe=jump, hold on gun
//! =dig; spec §7 thresholds) plus desktop keyboard, distilled into core
//! [`Input`] commands each simulation tick.
//!
//! Gesture thresholds mirror `AirAttackActivity.r()` / `bzi.a(density)`:
//! - tap window 300 ms (configurable via [`InputManager::set_tap_window_ms`]),
//!   walk-start delay 300 ms, jump window 420 ms
//! - swipe threshold (30·d)² px², dig-start radius (40·d + 12·d) px with the
//!   start latched on the gun
//!
//! All touch coordinates are DPI-scaled via [`ui::touch_screen_pos`] and
//! mapped into world space via [`WorldView::to_world`] so aiming, walking and
//! digging stay accurate across every Android screen density and aspect ratio.

use macroquad::prelude::*;

use loyal_defender_core::Input;

use crate::render::WorldView;
use crate::ui;

const DEFAULT_TAP_WINDOW: f64 = 0.30;
const WALK_DELAY: f64 = 0.30;
const JUMP_WINDOW: f64 = 0.42;
const JUMP_SPEED: f32 = 150.0;
const JUMP_BUFFER_TICKS: u8 = 4;
const SWIPE_DIST: f32 = 30.0;
const DIG_HOLD: f64 = 0.30;
const DIG_RADIUS: f32 = 40.0;
const GUN_TOLERANCE: f32 = 12.0;
const DIG_CANCEL: f32 = 110.0;

/// Active pointer gesture (in world coordinates).
struct Pointer {
    /// Touch ID on touchscreens, or `None` when driven by a desktop mouse.
    touch_id: Option<u64>,
    start: Vec2,
    pos: Vec2,
    t0: f64,
    jumped: bool,
    dig: bool,
    /// Where the current dig began; the core cancels the dig beyond DIG_CANCEL.
    dig_origin: Vec2,
    last_dig_pos: Option<Vec2>,
    /// Gesture began on the gun, so it may only become a dig, never a jump.
    start_on_gun: bool,
}

/// A secondary touch can fire only after it completes as a short, low-motion tap.
struct SecondaryTap {
    touch_id: u64,
    start: Vec2,
    pos: Vec2,
    t0: f64,
}

fn is_clean_tap(held: f64, moved: Vec2, scale: f32, window: f64) -> bool {
    held < window && moved.length() < 60.0 * scale
}

fn gun_radius2(scale: f32) -> f32 {
    ((DIG_RADIUS + GUN_TOLERANCE) * scale).powi(2)
}

fn new_pointer(touch_id: Option<u64>, wp: Vec2, gun_center: Option<Vec2>, scale: f32) -> Pointer {
    let start_on_gun = gun_center.is_some_and(|g| (wp - g).length_squared() <= gun_radius2(scale));
    Pointer {
        touch_id,
        start: wp,
        pos: wp,
        t0: get_time(),
        jumped: false,
        dig: false,
        dig_origin: wp,
        last_dig_pos: None,
        start_on_gun,
    }
}

pub struct InputManager {
    pointer: Option<Pointer>,
    secondary_taps: Vec<SecondaryTap>,
    /// Pointer-driven walk direction active (toward finger).
    pointer_walk: Option<i8>,
    /// Keyboard walk direction of the last tick (for WalkStop edges).
    key_walk: Option<i8>,
    /// Keyboard dig started and not yet ended (S / Down edge latch).
    key_dig_latched: bool,
    /// Keyboard jump requested for the current press (reset on release).
    key_jump_latched: bool,
    /// One pending Jump (dx, dy) and the ticks it remains offered.
    jump_buffer: Option<(Vec2, u8)>,
    /// Tap window in seconds.
    tap_window: f64,
    /// One-shot intents queued between ticks.
    intents: Vec<Input>,
}

impl Default for InputManager {
    fn default() -> Self {
        Self {
            pointer: None,
            secondary_taps: Vec::new(),
            pointer_walk: None,
            key_walk: None,
            key_dig_latched: false,
            key_jump_latched: false,
            jump_buffer: None,
            tap_window: DEFAULT_TAP_WINDOW,
            intents: Vec::new(),
        }
    }
}

fn key_walk_dir() -> Option<i8> {
    if is_key_down(KeyCode::A) || is_key_down(KeyCode::Left) {
        Some(-1)
    } else if is_key_down(KeyCode::D) || is_key_down(KeyCode::Right) {
        Some(1)
    } else {
        None
    }
}

fn key_jump_down() -> bool {
    is_key_down(KeyCode::W) || is_key_down(KeyCode::Up) || is_key_down(KeyCode::Space)
}

fn key_jump_pressed() -> bool {
    is_key_pressed(KeyCode::W) || is_key_pressed(KeyCode::Up) || is_key_pressed(KeyCode::Space)
}

fn key_dig_held() -> bool {
    is_key_down(KeyCode::S) || is_key_down(KeyCode::Down)
}

impl InputManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the maximum press duration, in milliseconds, that counts as a tap.
    pub fn set_tap_window_ms(&mut self, ms: u32) {
        self.tap_window = ms as f64 / 1000.0;
    }

    /// Frame-level pointer bookkeeping. `gun_center` is in world coords;
    /// `view` maps logical screen coords → world coords; `ignore_rect` (logical
    /// screen space) suppresses touches that begin on HUD buttons such as Pause.
    pub fn update_pointer(
        &mut self,
        gun_center: Option<Vec2>,
        scale: f32,
        view: &WorldView,
        ignore_rect: Option<Rect>,
    ) {
        let ts = ui::frame_touches();
        let using_touch = !ts.is_empty();
        let tap_window = self.tap_window;

        // Multi-touch quality-of-life: while a primary touch is holding to walk,
        // a short secondary tap fires. Defer the decision until release so a
        // second finger used to hold or drag cannot fire accidentally.
        let active_id = self.pointer.as_ref().and_then(|p| p.touch_id);
        if using_touch {
            for t in &ts {
                if active_id.is_some()
                    && Some(t.id) != active_id
                    && t.phase == TouchPhase::Started
                    && !self.secondary_taps.iter().any(|p| p.touch_id == t.id)
                {
                    let sp = ui::touch_screen_pos(t.position);
                    if !ignore_rect.is_some_and(|r| r.contains(sp)) {
                        let wp = view.to_world(sp);
                        self.secondary_taps.push(SecondaryTap {
                            touch_id: t.id,
                            start: wp,
                            pos: wp,
                            t0: get_time(),
                        });
                    }
                }
            }
            let mut completed = Vec::new();
            self.secondary_taps.retain_mut(|p| {
                let Some(t) = ts.iter().find(|t| t.id == p.touch_id) else {
                    return false;
                };
                p.pos = view.to_world(ui::touch_screen_pos(t.position));
                if matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    if t.phase == TouchPhase::Ended
                        && is_clean_tap(get_time() - p.t0, p.pos - p.start, scale, tap_window)
                    {
                        completed.push(p.pos);
                    }
                    false
                } else {
                    true
                }
            });
            self.intents.extend(
                completed
                    .into_iter()
                    .map(|p| Input::TapFire { x: p.x, y: p.y }),
            );
        }

        // Start a new pointer gesture when none is active.
        if self.pointer.is_none() {
            if using_touch {
                let mut primary_id = None;
                for t in &ts {
                    if t.phase == TouchPhase::Started {
                        let sp = ui::touch_screen_pos(t.position);
                        if ignore_rect.is_some_and(|r| r.contains(sp)) {
                            continue;
                        }
                        let wp = view.to_world(sp);
                        self.pointer = Some(new_pointer(Some(t.id), wp, gun_center, scale));
                        primary_id = Some(t.id);
                        break;
                    }
                }
                // If several fingers start in the same frame, retain all
                // non-HUD touches as secondary candidates too.
                if let Some(primary_id) = primary_id {
                    for t in &ts {
                        if t.id != primary_id && t.phase == TouchPhase::Started {
                            let sp = ui::touch_screen_pos(t.position);
                            if !ignore_rect.is_some_and(|r| r.contains(sp)) {
                                let wp = view.to_world(sp);
                                self.secondary_taps.push(SecondaryTap {
                                    touch_id: t.id,
                                    start: wp,
                                    pos: wp,
                                    t0: get_time(),
                                });
                            }
                        }
                    }
                }
            } else if is_mouse_button_pressed(MouseButton::Left) {
                let sp: Vec2 = mouse_position().into();
                if !ignore_rect.is_some_and(|r| r.contains(sp)) {
                    let wp = view.to_world(sp);
                    self.pointer = Some(new_pointer(None, wp, gun_center, scale));
                }
            }
            return;
        }

        // Track the active pointer (by touch id or mouse).
        let (down, pos) = {
            let active = self.pointer.as_ref().unwrap();
            match active.touch_id {
                Some(id) => match ts.iter().find(|t| t.id == id) {
                    Some(t) => {
                        let wp = view.to_world(ui::touch_screen_pos(t.position));
                        let still_down =
                            !matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled);
                        (still_down, wp)
                    }
                    None => (false, active.pos),
                },
                None => {
                    let wp = view.to_world(mouse_position().into());
                    (is_mouse_button_down(MouseButton::Left), wp)
                }
            }
        };

        let Some(pointer) = self.pointer.as_mut() else {
            return;
        };
        pointer.pos = pos;
        if !down {
            // Release: quick clean tap → fire at the release point.
            let held = get_time() - pointer.t0;
            let moved = pointer.pos - pointer.start;
            if !pointer.jumped && !pointer.dig && is_clean_tap(held, moved, scale, tap_window) {
                self.intents.push(Input::TapFire {
                    x: pointer.pos.x,
                    y: pointer.pos.y,
                });
            }
            if pointer.dig {
                self.intents.push(Input::DigEnd);
            }
            if self.pointer_walk.is_some() {
                self.intents.push(Input::WalkStop);
            }
            self.pointer = None;
            self.pointer_walk = None;
            return;
        }

        let held = get_time() - pointer.t0;
        let moved = pos - pointer.start;
        let moved2 = moved.length_squared();
        let swipe2 = (SWIPE_DIST * scale).powi(2);
        let on_gun_now =
            gun_center.is_some_and(|g| (pos - g).length_squared() <= gun_radius2(scale));
        let dig_candidate = pointer.start_on_gun || on_gun_now;
        let speed = moved.length() / held.max(1e-3) as f32;

        if pointer.jumped {
            return;
        }

        if pointer.dig {
            // Core cancels the dig beyond DIG_CANCEL: stop sending moves and re-arm.
            if (pos - pointer.dig_origin).length() > DIG_CANCEL * scale {
                pointer.dig = false;
                pointer.last_dig_pos = None;
                pointer.start_on_gun = false;
                return;
            }
            // Drag digs; queue a move when the finger advanced.
            let send = pointer
                .last_dig_pos
                .map(|l| (pos - l).length_squared() > 4.0)
                .unwrap_or(true);
            if send {
                pointer.last_dig_pos = Some(pos);
                self.intents.push(Input::DigMove { x: pos.x, y: pos.y });
            }
            return;
        }

        // Near-gun gesture: hold or drag before the hold threshold digs, never jumps.
        if dig_candidate && (held > DIG_HOLD || moved2 > swipe2) {
            pointer.dig = true;
            pointer.dig_origin = pos;
            pointer.last_dig_pos = Some(pos);
            self.pointer_walk = None;
            self.intents.push(Input::DigStart { x: pos.x, y: pos.y });
            return;
        }

        // Swipe → jump. A fast swipe counts even past the jump window, so a
        // frame hitch does not turn it into a walk.
        let fast = speed > JUMP_SPEED * scale;
        if !dig_candidate
            && self.pointer_walk.is_none()
            && moved2 > swipe2
            && (held < JUMP_WINDOW || fast)
        {
            pointer.jumped = true;
            self.jump_buffer = Some((moved, JUMP_BUFFER_TICKS));
            return;
        }

        // Hold → walk toward the finger (direction resolved per tick).
        if !dig_candidate && held > WALK_DELAY {
            self.pointer_walk = Some(0);
        }
    }

    /// Build the input batch for one simulation tick. Requires gun info for
    /// relative gestures (pointer walk direction, keyboard dig cursor).
    pub fn take_inputs(
        &mut self,
        gun_center: Option<Vec2>,
        gun_facing_left: bool,
        scale: f32,
    ) -> Vec<Input> {
        let mut out = Vec::new();

        // Keyboard walk (takes precedence over pointer hold).
        let kdir = key_walk_dir();
        match (kdir, self.key_walk) {
            (Some(d), _) => out.push(Input::Walk { dir: d }),
            (None, Some(_)) => out.push(Input::WalkStop),
            (None, None) => {}
        }
        self.key_walk = kdir;

        // Keyboard jump (W / Up / Space): one request per physical press.
        if key_jump_down() || key_jump_pressed() {
            if !self.key_jump_latched {
                self.key_jump_latched = true;
                // Slight forward bias in the facing direction.
                let dx = if gun_facing_left { -0.35 } else { 0.35 };
                self.jump_buffer = Some((Vec2::new(dx, -1.0), JUMP_BUFFER_TICKS));
            }
        } else {
            self.key_jump_latched = false;
        }

        // Emit the pending jump exactly once. Re-offering it for several ticks
        // made one swipe consume the double jump (the first jump left the
        // ground, the buffered re-send immediately spent the second).
        if let Some((dir, _ticks)) = self.jump_buffer.take() {
            out.push(Input::Jump {
                dx: dir.x,
                dy: dir.y,
            });
        }

        // Keyboard dig (S / Down): carve under the gun, following walk dir.
        match gun_center.filter(|_| key_dig_held()) {
            Some(g) => {
                let dir = kdir.unwrap_or(0);
                let pos = Vec2::new(g.x + dir as f32 * 20.0 * scale, g.y + 26.0 * scale);
                if self.key_dig_latched {
                    self.intents.push(Input::DigMove { x: pos.x, y: pos.y });
                } else {
                    self.key_dig_latched = true;
                    self.intents.push(Input::DigStart { x: pos.x, y: pos.y });
                }
            }
            None => {
                if self.key_dig_latched {
                    self.key_dig_latched = false;
                    self.intents.push(Input::DigEnd);
                }
            }
        }

        // Pointer hold-walk (only when not digging and not keyboard-walking).
        if self.pointer_walk.is_some() && kdir.is_none() {
            if let Some(pointer) = self.pointer.as_ref() {
                if !pointer.dig && !pointer.jumped {
                    if let Some(g) = gun_center {
                        let dx = pointer.pos.x - g.x;
                        if dx.abs() > 8.0 * scale {
                            out.push(Input::Walk {
                                dir: if dx < 0.0 { -1 } else { 1 },
                            });
                        } else {
                            out.push(Input::WalkStop);
                        }
                    }
                }
            }
        }

        out.append(&mut self.intents);
        out
    }

    /// Reset transient input state (pause/menu/new-game transitions). Ends any
    /// active dig and walk in the core and drops queued intents and gestures.
    pub fn reset(&mut self) {
        let dig_active = self.key_dig_latched || self.pointer.as_ref().is_some_and(|p| p.dig);
        let walking = self.key_walk.is_some() || self.pointer_walk.is_some();

        self.intents.clear();
        self.secondary_taps.clear();
        if dig_active {
            self.intents.push(Input::DigEnd);
        }
        if walking {
            self.intents.push(Input::WalkStop);
        }
        self.pointer = None;
        self.pointer_walk = None;
        self.key_walk = None;
        self.key_dig_latched = false;
        self.key_jump_latched = false;
        self.jump_buffer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::is_clean_tap;
    use macroquad::prelude::Vec2;

    #[test]
    fn clean_tap_requires_short_hold_and_small_motion() {
        assert!(is_clean_tap(0.1, Vec2::new(4.0, 3.0), 1.0, 0.30));
        assert!(!is_clean_tap(0.3, Vec2::ZERO, 1.0, 0.30));
        assert!(!is_clean_tap(0.1, Vec2::new(61.0, 0.0), 1.0, 0.30));
        assert!(is_clean_tap(0.1, Vec2::new(61.0, 0.0), 1.1, 0.30));
    }

    #[test]
    fn clean_tap_honours_configured_window() {
        assert!(is_clean_tap(0.2, Vec2::ZERO, 1.0, 0.25));
        assert!(!is_clean_tap(0.2, Vec2::ZERO, 1.0, 0.15));
    }
}
