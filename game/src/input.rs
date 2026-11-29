//! Input: touch/mouse gestures (tap=fire, hold=walk, swipe=jump, hold on gun
//! =dig; spec §7 thresholds) plus desktop keyboard, distilled into core
//! [`Input`] commands each simulation tick.
//!
//! Gesture thresholds mirror `AirAttackActivity.r()` / `bzi.a(density)`:
//! - tap window 300 ms, walk-start delay 200 ms
//! - swipe threshold (50·d)² px², dig-start radius (40·d)² px²
//!
//! All touch coordinates are DPI-scaled via [`ui::touch_screen_pos`] and
//! mapped into world space via [`WorldView::to_world`] so aiming, walking and
//! digging stay accurate across every Android screen density and aspect ratio.

use macroquad::prelude::*;

use loyal_defender_core::Input;

use crate::render::WorldView;
use crate::ui;

const TAP_WINDOW: f64 = 0.30;
const WALK_DELAY: f64 = 0.20;
const DIG_HOLD: f64 = 0.30;

/// Active pointer gesture (in world coordinates).
struct Pointer {
    /// Touch ID on touchscreens, or `None` when driven by a desktop mouse.
    touch_id: Option<u64>,
    start: Vec2,
    pos: Vec2,
    t0: f64,
    jumped: bool,
    dig: bool,
    last_dig_pos: Option<Vec2>,
}

/// A secondary touch can fire only after it completes as a short, low-motion tap.
struct SecondaryTap {
    touch_id: u64,
    start: Vec2,
    pos: Vec2,
    t0: f64,
}

fn is_clean_tap(held: f64, moved: Vec2, scale: f32) -> bool {
    held < TAP_WINDOW && moved.length() < 60.0 * scale
}

#[derive(Default)]
pub struct InputManager {
    pointer: Option<Pointer>,
    secondary_taps: Vec<SecondaryTap>,
    /// Pointer-driven walk direction active (toward finger).
    pointer_walk: Option<i8>,
    /// Keyboard walk direction of the last tick (for WalkStop edges).
    key_walk: Option<i8>,
    /// Keyboard dig active (S / Down).
    key_dig: bool,
    /// One-shot intents queued between ticks.
    intents: Vec<Input>,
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

fn key_dig_held() -> bool {
    is_key_down(KeyCode::S) || is_key_down(KeyCode::Down)
}

impl InputManager {
    pub fn new() -> Self {
        Self::default()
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
                        && is_clean_tap(get_time() - p.t0, p.pos - p.start, scale)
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
                        self.pointer = Some(Pointer {
                            touch_id: Some(t.id),
                            start: wp,
                            pos: wp,
                            t0: get_time(),
                            jumped: false,
                            dig: false,
                            last_dig_pos: None,
                        });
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
                    self.pointer = Some(Pointer {
                        touch_id: None,
                        start: wp,
                        pos: wp,
                        t0: get_time(),
                        jumped: false,
                        dig: false,
                        last_dig_pos: None,
                    });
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
            if !pointer.jumped && !pointer.dig && is_clean_tap(held, moved, scale) {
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
        let swipe2 = (50.0 * scale).powi(2);
        let dig_r2 = (40.0 * scale).powi(2);

        // Swipe → jump (only before dig or walk has locked in).
        if !pointer.jumped
            && !pointer.dig
            && self.pointer_walk.is_none()
            && moved.length_squared() > swipe2
            && held < 0.65
        {
            pointer.jumped = true;
            self.intents.push(Input::Jump {
                dx: moved.x,
                dy: moved.y,
            });
            return;
        }
        if pointer.jumped {
            return;
        }

        // Hold on the gun → dig mode.
        let on_gun = gun_center
            .map(|g| (pos - g).length_squared() <= dig_r2)
            .unwrap_or(false);
        if pointer.dig {
            // Drag digs; queue a move when the finger advanced.
            let send = pointer
                .last_dig_pos
                .map(|l| (pos - l).length_squared() > 4.0)
                .unwrap_or(true);
            if send {
                pointer.last_dig_pos = Some(pos);
                self.intents.push(Input::DigMove { x: pos.x, y: pos.y });
            }
        } else if on_gun && held > DIG_HOLD {
            pointer.dig = true;
            pointer.last_dig_pos = Some(pos);
            self.pointer_walk = None;
            self.intents.push(Input::DigStart { x: pos.x, y: pos.y });
        } else if !on_gun && held > WALK_DELAY {
            // Hold → walk toward the finger (direction resolved per tick).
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

        // Keyboard jump (W / Up / Space).
        if is_key_pressed(KeyCode::W)
            || is_key_pressed(KeyCode::Up)
            || is_key_pressed(KeyCode::Space)
        {
            // Slight forward bias in the facing direction.
            let dx = if gun_facing_left { -0.35 } else { 0.35 };
            out.push(Input::Jump { dx, dy: -1.0 });
        }

        // Keyboard dig (S / Down): carve under the gun, following walk dir.
        let dig_now = key_dig_held();
        match (dig_now, self.key_dig) {
            (true, false) => {
                if let Some(g) = gun_center {
                    let dir = kdir.unwrap_or(0);
                    let pos = Vec2::new(g.x + dir as f32 * 20.0 * scale, g.y + 26.0 * scale);
                    self.intents.push(Input::DigStart { x: pos.x, y: pos.y });
                }
            }
            (true, true) => {
                if let Some(g) = gun_center {
                    let dir = kdir.unwrap_or(0);
                    let pos = Vec2::new(g.x + dir as f32 * 20.0 * scale, g.y + 26.0 * scale);
                    self.intents.push(Input::DigMove { x: pos.x, y: pos.y });
                }
            }
            (false, true) => {
                self.intents.push(Input::DigEnd);
            }
            (false, false) => {}
        }
        self.key_dig = dig_now;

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

    /// Reset transient pointer state (pause/menu/new-game transitions).
    pub fn reset(&mut self) {
        if let Some(p) = &self.pointer {
            if p.dig {
                self.intents.push(Input::DigEnd);
            }
        }
        if self.pointer_walk.is_some() {
            self.intents.push(Input::WalkStop);
        }
        self.pointer = None;
        self.pointer_walk = None;
        self.key_dig = false;
    }
}

#[cfg(test)]
mod tests {
    use super::is_clean_tap;
    use macroquad::prelude::Vec2;

    #[test]
    fn clean_tap_requires_short_hold_and_small_motion() {
        assert!(is_clean_tap(0.1, Vec2::new(4.0, 3.0), 1.0));
        assert!(!is_clean_tap(0.3, Vec2::ZERO, 1.0));
        assert!(!is_clean_tap(0.1, Vec2::new(61.0, 0.0), 1.0));
        assert!(is_clean_tap(0.1, Vec2::new(61.0, 0.0), 1.1));
    }
}
