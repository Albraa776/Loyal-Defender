//! Input: touch/mouse gestures (tap=fire, hold=walk, swipe=jump, hold on gun
//! =dig; spec §7 thresholds) plus desktop keyboard, distilled into core
//! [`Input`] commands each simulation tick.
//!
//! Gesture thresholds mirror `AirAttackActivity.r()` / `bzi.a(density)`:
//! - tap window 300 ms, walk-start delay 200 ms
//! - swipe threshold (50·d)² px², dig-start radius (40·d)² px²
//!
//! where `d` is the core's scale (`max(1, height/480)`).

use macroquad::prelude::*;

use loyal_defender_core::Input;

use crate::ui;

const TAP_WINDOW: f64 = 0.30;
const WALK_DELAY: f64 = 0.20;
const DIG_HOLD: f64 = 0.30;

/// Active pointer gesture.
struct Pointer {
    start: Vec2,
    pos: Vec2,
    t0: f64,
    jumped: bool,
    dig: bool,
    last_dig_pos: Option<Vec2>,
}

#[derive(Default)]
pub struct InputManager {
    pointer: Option<Pointer>,
    /// Pointer-driven walk direction recomputed per tick (toward finger).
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

    /// Frame-level pointer bookkeeping. `gun_center` is the live gun position
    /// (screen/world px); `scale` is the core scale `d()`.
    pub fn update_pointer(&mut self, gun_center: Option<Vec2>, scale: f32) {
        let press = ui::pointer_pressed();
        let down = ui::pointer_down();
        let pos = ui::pointer_pos();

        if press && self.pointer.is_none() {
            self.pointer = Some(Pointer {
                start: pos,
                pos,
                t0: get_time(),
                jumped: false,
                dig: false,
                last_dig_pos: None,
            });
            return;
        }
        let Some(pointer) = self.pointer.as_mut() else {
            return;
        };
        pointer.pos = pos;
        if !down {
            // Release: quick clean tap → fire at the release point.
            let held = get_time() - pointer.t0;
            let moved = pointer.pos - pointer.start;
            if !pointer.jumped && !pointer.dig && held < TAP_WINDOW && moved.length() < 60.0 * scale
            {
                self.intents.push(Input::TapFire {
                    x: pointer.pos.x,
                    y: pointer.pos.y,
                });
            }
            if pointer.dig {
                self.intents.push(Input::DigEnd);
            }
            self.pointer = None;
            self.pointer_walk = None;
            return;
        }
        let held = get_time() - pointer.t0;
        let moved = pos - pointer.start;
        let swipe2 = (50.0 * scale).powi(2);
        let dig_r2 = (40.0 * scale).powi(2);

        // Swipe → jump (takes precedence; cancels walk/dig for this gesture).
        if !pointer.jumped && moved.length_squared() > swipe2 && held < 1.0 {
            pointer.jumped = true;
            pointer.dig = false;
            self.pointer_walk = None;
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
            self.pointer_walk = Some(0); // marker; direction set in take_inputs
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
            let dig_active = self.pointer.as_ref().is_some_and(|p| p.dig);
            let jumped = self.pointer.as_ref().is_some_and(|p| p.jumped);
            if !dig_active && !jumped {
                if let Some(g) = gun_center {
                    let pos = ui::pointer_pos();
                    let dx = pos.x - g.x;
                    if dx.abs() > 8.0 * scale {
                        out.push(Input::Walk {
                            dir: if dx < 0.0 { -1 } else { 1 },
                        });
                    }
                }
            }
        }

        out.append(&mut self.intents);
        out
    }

    /// Reset transient pointer state (pause/menu transitions).
    pub fn reset(&mut self) {
        if let Some(p) = &self.pointer {
            if p.dig {
                self.intents.push(Input::DigEnd);
            }
        }
        self.pointer = None;
        self.pointer_walk = None;
        self.key_dig = false;
    }
}
