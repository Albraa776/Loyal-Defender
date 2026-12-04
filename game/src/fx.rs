//! FX & juice: particles, shockwaves, scorch decals, screen shake, flashes,
//! wave banners, parallax clouds and a tiny xorshift RNG for cosmetics only.
//!
//! Nothing here touches gameplay: the simulation never reads this module.

use std::collections::VecDeque;

use macroquad::prelude::*;

use loyal_defender_core::{ExplosionKind, PlaneKind};

use crate::assets::Assets;
use crate::theme;

/// Cosmetic xorshift (fx only — the core owns all gameplay randomness).
struct FxRng(u64);

impl FxRng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    fn next_u32(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }
    fn f32(&mut self) -> f32 {
        (self.next_u32() & 0x00FF_FFFF) as f32 / 16_777_216.0
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + self.f32() * (hi - lo)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum PKind {
    Glow,
    Smoke,
    Spark,
    Ring,
    Flash,
    Muzzle,
}

struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    gravity: f32,
    drag: f32,
    life: f32,
    max_life: f32,
    size0: f32,
    size1: f32,
    rot: f32,
    spin: f32,
    col0: Color,
    col1: Color,
    kind: PKind,
}

impl PKind {
    fn tex(self) -> &'static str {
        match self {
            PKind::Glow => "fx_glow.png",
            PKind::Smoke => "fx_smoke.png",
            PKind::Spark => "fx_spark.png",
            PKind::Ring => "fx_shockwave.png",
            PKind::Flash => "fx_flash.png",
            PKind::Muzzle => "fx_muzzle.png",
        }
    }
}

/// A ground scorch decal stamped where explosions hit terrain.
struct Decal {
    x: f32,
    y: f32,
    scale: f32,
    rot: f32,
    age: f32,
}

/// One falling chunk of a downed aircraft, cut from its sprite.
pub struct WreckPart {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub rot: f32,
    pub spin: f32,
    pub life: f32,
    pub max_life: f32,
    /// Source sprite file.
    pub sprite: &'static str,
    /// Source rect as fractions (0..1) of the sprite texture.
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    /// Dest size in world pixels.
    pub dw: f32,
    pub dh: f32,
}

/// PlaneKind -> representative sprite used for wreckage cuts.
fn plane_wreck_sprite(kind: PlaneKind) -> &'static str {
    match kind {
        PlaneKind::Bomber => "bomberplane.png",
        PlaneKind::NapalmBomber => "napalmbomber.png",
        PlaneKind::ClusterBomber => "clusterbomber.png",
        PlaneKind::Paradropper => "paradropper.png",
        PlaneKind::RocketChopper => "rocketchopper1.png",
        PlaneKind::BulletChopper => "bulletchopper1.png",
        PlaneKind::Supply => "supplyplane.png",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BannerStyle {
    /// "Wave N" — big gold, slides in.
    Wave,
    /// "High Altitude Bomber Detected" — alert red.
    Bonus,
}

pub struct Banner {
    pub text: String,
    pub style: BannerStyle,
    pub t: f32,
}

struct FalloutEmitter {
    x: f32,
    y: f32,
    t: f32,
    scale: f32,
}

struct Cloud {
    x: f32,
    y: f32,
    layer: usize,
    speed: f32,
    scale: f32,
    alpha: f32,
}

const CLOUD_TEX: [&str; 3] = ["cloud1.png", "cloud2.png", "cloud3.png"];
const CLOUD_SPEED: [f32; 3] = [10.0, 16.0, 24.0];

/// Total particle budget (the original capped at 2500; we keep 1000).
const MAX_PARTICLES: usize = 1000;
const MAX_DECALS: usize = 64;

pub struct Fx {
    particles: VecDeque<Particle>,
    decals: VecDeque<Decal>,
    pub banners: Vec<Banner>,
    /// App-side floating labels (crate pickups etc.): text, x, y, age.
    labels: Vec<(String, f32, f32, f32)>,
    fallout: Vec<FalloutEmitter>,
    clouds: Vec<Cloud>,
    /// Falling wreckage from downed aircraft (cap 80).
    wrecks: Vec<WreckPart>,
    shake_amp: f32,
    shake_phase: f32,
    pub flash: f32,
    pub red_flash: f32,
    rng: FxRng,
    pub enabled: bool,
    world_w: f32,
    world_h: f32,
}

impl Fx {
    pub fn new(world_w: f32, world_h: f32, seed: u64, enabled: bool) -> Self {
        let mut rng = FxRng::new(seed);
        let mut clouds = Vec::new();
        for (layer, base_speed) in CLOUD_SPEED.iter().enumerate() {
            for _ in 0..3 {
                clouds.push(Cloud {
                    x: rng.range(-100.0, world_w + 200.0),
                    y: rng.range(10.0, world_h * 0.45),
                    layer,
                    speed: base_speed * rng.range(0.7, 1.4),
                    scale: rng.range(0.7, 1.3),
                    alpha: rng.range(0.30, 0.55),
                });
            }
        }
        Self {
            particles: VecDeque::new(),
            decals: VecDeque::new(),
            banners: Vec::new(),
            labels: Vec::new(),
            fallout: Vec::new(),
            clouds,
            wrecks: Vec::new(),
            shake_amp: 0.0,
            shake_phase: 0.0,
            flash: 0.0,
            red_flash: 0.0,
            rng,
            enabled,
            world_w,
            world_h,
        }
    }

    /// App-side floating label rising from `(x, y)` (world space, 1.6 s).
    pub fn float_label(&mut self, text: impl Into<String>, x: f32, y: f32) {
        self.labels.push((text.into(), x, y, 0.0));
    }

    // ------------------------------------------------------------------
    // Spawners

    pub fn explosion(&mut self, x: f32, y: f32, radius: f32, kind: ExplosionKind) {
        if !self.enabled {
            return;
        }
        match kind {
            ExplosionKind::Gas => {
                self.puff(x, y, radius * 1.2, theme::GAS_GREEN, 10);
            }
            ExplosionKind::NukeAir => {
                self.explosion_core(x, y, radius * 1.5, 1.4);
            }
            ExplosionKind::Napalm => {
                self.explosion_core(x, y, radius, 1.0);
                for _ in 0..14 {
                    self.flame_bit(x, y, radius);
                }
            }
            ExplosionKind::Cluster | ExplosionKind::Fragment | ExplosionKind::Grenade => {
                self.explosion_core(x, y, radius * 0.9, 0.8);
            }
            ExplosionKind::BulletGround => {
                self.explosion_core(x, y, radius * 0.7, 0.45);
            }
            ExplosionKind::Rocket | ExplosionKind::Bomb => {
                self.explosion_core(x, y, radius, 1.0);
            }
            ExplosionKind::CrashImpact => {
                // Ground wreck: fireball plus a low dust wave and dirt chunks
                // thrown up by the impact (distinct from the midair fireball).
                self.explosion_core(x, y, radius * 0.85, 1.2);
                self.ground_debris(x, y, radius);
            }
        }
    }

    /// Dirt/dust thrown up by a crashing aircraft hitting the terrain.
    fn ground_debris(&mut self, x: f32, y: f32, radius: f32) {
        let r = radius.max(8.0);
        // Dust wall hugging the ground.
        for _ in 0..14 {
            let dir = if self.rng.f32() < 0.5 { -1.0 } else { 1.0 };
            Self::push(
                &mut self.particles,
                Particle {
                    x: x + self.rng.range(-r * 0.6, r * 0.6),
                    y: y + self.rng.range(-r * 0.1, r * 0.35),
                    vx: dir * self.rng.range(20.0, 90.0),
                    vy: self.rng.range(-30.0, -6.0),
                    gravity: -4.0,
                    drag: 1.6,
                    life: self.rng.range(0.9, 1.8),
                    max_life: 1.8,
                    size0: r * self.rng.range(0.5, 0.9),
                    size1: r * self.rng.range(1.4, 2.2),
                    rot: self.rng.f32() * std::f32::consts::TAU,
                    spin: self.rng.range(-0.6, 0.6),
                    col0: Color::new(0.42, 0.33, 0.22, 0.55),
                    col1: Color::new(0.20, 0.16, 0.12, 0.0),
                    kind: PKind::Smoke,
                },
            );
        }
        // Heavy dirt chunks on ballistic arcs.
        for _ in 0..18 {
            let a = self.rng.f32() * std::f32::consts::PI;
            let speed = self.rng.range(90.0, 260.0);
            Self::push(
                &mut self.particles,
                Particle {
                    x: x + self.rng.range(-r * 0.4, r * 0.4),
                    y: y + self.rng.range(-6.0, 6.0),
                    vx: a.cos() * speed,
                    vy: -a.sin() * speed * 0.9,
                    gravity: 420.0,
                    drag: 0.2,
                    life: self.rng.range(0.5, 1.1),
                    max_life: 1.1,
                    size0: self.rng.range(4.0, 11.0),
                    size1: self.rng.range(2.0, 5.0),
                    rot: self.rng.f32() * std::f32::consts::TAU,
                    spin: self.rng.range(-9.0, 9.0),
                    col0: Color::new(0.45, 0.33, 0.20, 0.95),
                    col1: Color::new(0.25, 0.18, 0.11, 0.0),
                    kind: PKind::Spark,
                },
            );
        }
        self.shake(9.0);
    }

    /// Fireball + flash + ring + sparks + smoke (the full package).
    fn explosion_core(&mut self, x: f32, y: f32, radius: f32, intensity: f32) {
        let r = radius.max(6.0);
        // White-hot core flash.
        Self::push(
            &mut self.particles,
            Particle {
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                gravity: 0.0,
                drag: 0.0,
                life: 0.14,
                max_life: 0.14,
                size0: r * 1.6,
                size1: r * 2.4,
                rot: 0.0,
                spin: 0.0,
                col0: Color::new(1.0, 0.97, 0.86, 0.95),
                col1: Color::new(1.0, 0.75, 0.30, 0.0),
                kind: PKind::Flash,
            },
        );
        // Fireball body.
        Self::push(
            &mut self.particles,
            Particle {
                x,
                y,
                vx: 0.0,
                vy: -8.0,
                gravity: 0.0,
                drag: 1.5,
                life: 0.30,
                max_life: 0.30,
                size0: r * 1.4,
                size1: r * 2.6,
                rot: 0.0,
                spin: 0.0,
                col0: theme::FIRE_HOT,
                col1: Color::new(0.85, 0.25, 0.08, 0.0),
                kind: PKind::Glow,
            },
        );
        // Expanding shockwave ring.
        Self::push(
            &mut self.particles,
            Particle {
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                gravity: 0.0,
                drag: 0.0,
                life: 0.42,
                max_life: 0.42,
                size0: r * 0.6,
                size1: r * 3.4 * intensity,
                rot: 0.0,
                spin: 0.0,
                col0: Color::new(1.0, 0.85, 0.55, 0.85),
                col1: Color::new(1.0, 0.55, 0.15, 0.0),
                kind: PKind::Ring,
            },
        );
        // Sparks.
        let sparks = ((r * 0.8).clamp(6.0, 20.0)) as usize;
        for _ in 0..sparks {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let speed = self.rng.range(50.0, 240.0) * intensity.max(0.5);
            Self::push(
                &mut self.particles,
                Particle {
                    x,
                    y,
                    vx: a.cos() * speed,
                    vy: a.sin() * speed,
                    gravity: 140.0,
                    drag: 1.6,
                    life: self.rng.range(0.22, 0.55),
                    max_life: 0.55,
                    size0: self.rng.range(4.0, 9.0),
                    size1: 1.5,
                    rot: 0.0,
                    spin: 0.0,
                    col0: theme::FIRE_HOT,
                    col1: Color::new(0.9, 0.3, 0.05, 0.0),
                    kind: PKind::Spark,
                },
            );
        }
        // Smoke plume — short-lived and softly faded so nothing lingers.
        let smoke = ((r * 0.45).clamp(4.0, 12.0)) as usize;
        for _ in 0..smoke {
            Self::push(
                &mut self.particles,
                Particle {
                    x: x + self.rng.range(-r * 0.4, r * 0.4),
                    y: y + self.rng.range(-r * 0.3, r * 0.2),
                    vx: self.rng.range(-14.0, 14.0),
                    vy: self.rng.range(-70.0, -24.0),
                    gravity: -12.0,
                    drag: 1.1,
                    life: self.rng.range(0.6, 1.3),
                    max_life: 1.3,
                    size0: r * self.rng.range(0.4, 0.8),
                    size1: r * self.rng.range(1.2, 1.8),
                    rot: self.rng.f32() * std::f32::consts::TAU,
                    spin: self.rng.range(-1.0, 1.0),
                    col0: Color::new(0.30, 0.29, 0.27, 0.58),
                    col1: Color::new(0.12, 0.12, 0.13, 0.0),
                    kind: PKind::Smoke,
                },
            );
        }
        // Scattered metal chunks (the "debris" look).
        for _ in 0..((r * 0.5).clamp(5.0, 12.0)) as usize {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let speed = self.rng.range(70.0, 220.0) * intensity.max(0.6);
            Self::push(
                &mut self.particles,
                Particle {
                    x,
                    y,
                    vx: a.cos() * speed,
                    vy: a.sin() * speed - self.rng.range(10.0, 50.0),
                    gravity: 360.0,
                    drag: 0.5,
                    life: self.rng.range(0.4, 0.9),
                    max_life: 0.9,
                    size0: self.rng.range(5.0, 11.0),
                    size1: self.rng.range(2.0, 4.0),
                    rot: self.rng.f32() * std::f32::consts::TAU,
                    spin: self.rng.range(-10.0, 10.0),
                    col0: Color::new(0.32, 0.31, 0.30, 0.95),
                    col1: Color::new(0.12, 0.12, 0.13, 0.0),
                    kind: PKind::Spark,
                },
            );
        }
        self.shake((r * 0.10).clamp(1.0, 9.0));
        self.decal(x, y, r * 0.09);
    }

    /// Lingering fire bits for napalm bursts.
    fn flame_bit(&mut self, x: f32, y: f32, radius: f32) {
        let a = self.rng.f32() * std::f32::consts::TAU;
        let d = self.rng.range(0.0, radius);
        Self::push(
            &mut self.particles,
            Particle {
                x: x + a.cos() * d,
                y: y + a.sin() * d * 0.6,
                vx: self.rng.range(-20.0, 20.0),
                vy: self.rng.range(-90.0, -30.0),
                gravity: -30.0,
                drag: 1.4,
                life: self.rng.range(0.5, 1.2),
                max_life: 1.2,
                size0: radius * self.rng.range(0.3, 0.55),
                size1: radius * 0.12,
                rot: 0.0,
                spin: 0.0,
                col0: theme::FIRE_HOT,
                col1: Color::new(0.75, 0.16, 0.05, 0.0),
                kind: PKind::Glow,
            },
        );
    }

    /// Soft colored puff (gas clouds).
    fn puff(&mut self, x: f32, y: f32, radius: f32, color: Color, count: usize) {
        for _ in 0..count {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let speed = self.rng.range(8.0, 46.0);
            Self::push(
                &mut self.particles,
                Particle {
                    x: x + self.rng.range(-radius * 0.3, radius * 0.3),
                    y: y + self.rng.range(-radius * 0.3, radius * 0.3),
                    vx: a.cos() * speed,
                    vy: a.sin() * speed * 0.5 - self.rng.range(0.0, 20.0),
                    gravity: -6.0,
                    drag: 1.0,
                    life: self.rng.range(0.8, 1.7),
                    max_life: 1.7,
                    size0: radius * self.rng.range(0.5, 0.9),
                    size1: radius * self.rng.range(1.5, 2.2),
                    rot: self.rng.f32() * std::f32::consts::TAU,
                    spin: self.rng.range(-0.8, 0.8),
                    col0: Color::new(color.r, color.g, color.b, 0.55),
                    col1: Color::new(color.r * 0.5, color.g * 0.6, color.b * 0.4, 0.0),
                    kind: PKind::Smoke,
                },
            );
        }
    }

    /// Small flame emitted by ground fire patches (called per frame).
    pub fn flame_puff(&mut self, x: f32, y: f32, scale: f32) {
        if !self.enabled || self.particles.len() > MAX_PARTICLES - 40 {
            return;
        }

        Self::push(
            &mut self.particles,
            Particle {
                x: x + self.rng.range(-8.0, 8.0) * scale,
                y: y + self.rng.range(-4.0, 4.0) * scale,
                vx: self.rng.range(-8.0, 8.0),
                vy: self.rng.range(-52.0, -22.0),
                gravity: -20.0,
                drag: 1.2,
                life: self.rng.range(0.35, 0.7),
                max_life: 0.7,
                size0: self.rng.range(9.0, 16.0) * scale,
                size1: 2.0 * scale,
                rot: 0.0,
                spin: 0.0,
                col0: theme::FIRE_HOT,
                col1: Color::new(0.80, 0.22, 0.06, 0.0),
                kind: PKind::Glow,
            },
        );
    }

    /// Toxic wisps emitted by gas clouds (called per frame).
    pub fn gas_puff(&mut self, x: f32, y: f32, scale: f32) {
        if !self.enabled || self.particles.len() > MAX_PARTICLES - 40 {
            return;
        }

        Self::push(
            &mut self.particles,
            Particle {
                x: x + self.rng.range(-9.0, 9.0) * scale,
                y: y + self.rng.range(-14.0, 14.0) * scale,
                vx: self.rng.range(-10.0, 10.0),
                vy: self.rng.range(-14.0, 2.0),
                gravity: -4.0,
                drag: 0.9,
                life: self.rng.range(0.5, 1.0),
                max_life: 1.0,
                size0: self.rng.range(12.0, 20.0) * scale,
                size1: self.rng.range(22.0, 30.0) * scale,
                rot: self.rng.f32() * std::f32::consts::TAU,
                spin: self.rng.range(-0.6, 0.6),
                col0: Color::new(
                    theme::GAS_GREEN.r,
                    theme::GAS_GREEN.g,
                    theme::GAS_GREEN.b,
                    0.34,
                ),
                col1: Color::new(0.1, 0.35, 0.1, 0.0),
                kind: PKind::Smoke,
            },
        );
    }

    /// Smoke/flame trail behind a burning plane (called per frame).
    pub fn fire_trail(&mut self, x: f32, y: f32, scale: f32) {
        if !self.enabled || self.particles.len() > MAX_PARTICLES - 40 {
            return;
        }

        Self::push(
            &mut self.particles,
            Particle {
                x: x + self.rng.range(-6.0, 6.0),
                y: y + self.rng.range(-4.0, 4.0),
                vx: self.rng.range(-14.0, 14.0),
                vy: self.rng.range(-30.0, 6.0),
                gravity: -16.0,
                drag: 1.1,
                life: self.rng.range(0.5, 1.1),
                max_life: 1.1,
                size0: self.rng.range(10.0, 18.0) * scale,
                size1: self.rng.range(22.0, 34.0) * scale,
                rot: self.rng.f32() * std::f32::consts::TAU,
                spin: self.rng.range(-1.0, 1.0),
                col0: Color::new(0.18, 0.17, 0.16, 0.55),
                col1: Color::new(0.06, 0.06, 0.07, 0.0),
                kind: PKind::Smoke,
            },
        );
        if self.rng.f32() < 0.6 {
            Self::push(
                &mut self.particles,
                Particle {
                    x: x + self.rng.range(-5.0, 5.0),
                    y: y + self.rng.range(-3.0, 3.0),
                    vx: self.rng.range(-10.0, 10.0),
                    vy: self.rng.range(-40.0, -10.0),
                    gravity: -14.0,
                    drag: 1.3,
                    life: self.rng.range(0.2, 0.45),
                    max_life: 0.45,
                    size0: self.rng.range(7.0, 12.0) * scale,
                    size1: 2.0,
                    rot: 0.0,
                    spin: 0.0,
                    col0: theme::FIRE_HOT,
                    col1: Color::new(0.8, 0.25, 0.06, 0.0),
                    kind: PKind::Glow,
                },
            );
        }
    }

    /// Muzzle flash at the rocket launcher mouth, rotated to `angle` (radians,
    /// pointing right = 0).
    pub fn muzzle(&mut self, x: f32, y: f32, angle: f32, scale: f32) {
        if !self.enabled {
            return;
        }

        Self::push(
            &mut self.particles,
            Particle {
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                gravity: 0.0,
                drag: 0.0,
                life: 0.09,
                max_life: 0.09,
                size0: 34.0 * scale,
                size1: 26.0 * scale,
                rot: angle,
                spin: 0.0,
                col0: Color::new(1.0, 0.95, 0.7, 0.95),
                col1: Color::new(1.0, 0.6, 0.15, 0.0),
                kind: PKind::Muzzle,
            },
        );
        for _ in 0..3 {
            let spread = self.rng.range(-0.35, 0.35);
            let speed = self.rng.range(80.0, 170.0) * scale;
            Self::push(
                &mut self.particles,
                Particle {
                    x,
                    y,
                    vx: (angle + spread).cos() * speed,
                    vy: (angle + spread).sin() * speed,
                    gravity: 0.0,
                    drag: 2.4,
                    life: self.rng.range(0.1, 0.22),
                    max_life: 0.22,
                    size0: 5.0 * scale,
                    size1: 1.0,
                    rot: 0.0,
                    spin: 0.0,
                    col0: theme::FIRE_HOT,
                    col1: Color::new(1.0, 0.5, 0.1, 0.0),
                    kind: PKind::Spark,
                },
            );
        }
    }

    /// Star glint on crate pickup / pilot capture (`color` picks gold/green/blue).
    pub fn glint(&mut self, x: f32, y: f32, color: Color) {
        if !self.enabled {
            return;
        }

        Self::push(
            &mut self.particles,
            Particle {
                x,
                y,
                vx: 0.0,
                vy: -20.0,
                gravity: 0.0,
                drag: 0.0,
                life: 0.5,
                max_life: 0.5,
                size0: 16.0,
                size1: 44.0,
                rot: 0.0,
                spin: 0.8,
                col0: Color::new(color.r, color.g, color.b, 0.95),
                col1: Color::new(color.r, color.g, color.b, 0.0),
                kind: PKind::Flash,
            },
        );
        Self::push(
            &mut self.particles,
            Particle {
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                gravity: 0.0,
                drag: 0.0,
                life: 0.45,
                max_life: 0.45,
                size0: 6.0,
                size1: 30.0,
                rot: 0.0,
                spin: 0.0,
                col0: Color::new(color.r, color.g, color.b, 0.8),
                col1: Color::new(color.r, color.g, color.b, 0.0),
                kind: PKind::Ring,
            },
        );
        for _ in 0..12 {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let speed = self.rng.range(40.0, 150.0);
            Self::push(
                &mut self.particles,
                Particle {
                    x,
                    y,
                    vx: a.cos() * speed,
                    vy: a.sin() * speed - 40.0,
                    gravity: 120.0,
                    drag: 1.8,
                    life: self.rng.range(0.25, 0.55),
                    max_life: 0.55,
                    size0: self.rng.range(3.0, 6.0),
                    size1: 1.0,
                    rot: 0.0,
                    spin: 0.0,
                    col0: Color::new(color.r, color.g, color.b, 1.0),
                    col1: Color::new(color.r, color.g, color.b, 0.0),
                    kind: PKind::Spark,
                },
            );
        }
    }

    /// Water splash when something drowns.
    pub fn splash(&mut self, x: f32, water_y: f32, scale: f32) {
        if !self.enabled {
            return;
        }

        for _ in 0..16 {
            let speed = self.rng.range(60.0, 220.0) * scale;
            let a = -self.rng.range(0.5, 2.6);
            Self::push(
                &mut self.particles,
                Particle {
                    x: x + self.rng.range(-10.0, 10.0) * scale,
                    y: water_y,
                    vx: a.cos() * speed,
                    vy: a.sin() * speed,
                    gravity: 420.0,
                    drag: 0.4,
                    life: self.rng.range(0.4, 0.8),
                    max_life: 0.8,
                    size0: self.rng.range(3.0, 6.0) * scale,
                    size1: 1.0,
                    rot: 0.0,
                    spin: 0.0,
                    col0: Color::new(0.72, 0.85, 0.95, 0.9),
                    col1: Color::new(0.45, 0.65, 0.85, 0.0),
                    kind: PKind::Spark,
                },
            );
        }
        self.puff(
            x,
            water_y,
            26.0 * scale,
            Color::new(0.75, 0.85, 0.95, 1.0),
            5,
        );
    }

    /// Hit spark/flash/metal puff for a non-fatal aircraft hit.
    pub fn plane_hit(&mut self, x: f32, y: f32, scale: f32) {
        if !self.enabled {
            return;
        }
        // White-hot flash.
        Self::push(
            &mut self.particles,
            Particle {
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                gravity: 0.0,
                drag: 0.0,
                life: 0.12,
                max_life: 0.12,
                size0: 14.0 * scale,
                size1: 34.0 * scale,
                rot: 0.0,
                spin: 0.0,
                col0: Color::new(1.0, 1.0, 1.0, 0.95),
                col1: Color::new(1.0, 1.0, 0.75, 0.0),
                kind: PKind::Flash,
            },
        );
        // Metal sparks.
        for _ in 0..8 {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let speed = self.rng.range(60.0, 180.0) * scale;
            Self::push(
                &mut self.particles,
                Particle {
                    x,
                    y,
                    vx: a.cos() * speed,
                    vy: a.sin() * speed,
                    gravity: 260.0,
                    drag: 0.5,
                    life: self.rng.range(0.25, 0.55),
                    max_life: 0.55,
                    size0: self.rng.range(4.0, 8.0) * scale,
                    size1: 1.5,
                    rot: 0.0,
                    spin: self.rng.range(-8.0, 8.0),
                    col0: Color::new(0.88, 0.82, 0.72, 0.95),
                    col1: Color::new(0.42, 0.38, 0.34, 0.0),
                    kind: PKind::Spark,
                },
            );
        }
        // Thin damage smoke from the hull.
        self.damage_smoke(x, y, scale, 1);
    }

    /// Damage smoke trailing a wounded hull; severity 1 = thin, 2 = heavy + flame.
    pub fn damage_smoke(&mut self, x: f32, y: f32, scale: f32, severity: i32) {
        if !self.enabled || self.particles.len() > MAX_PARTICLES - 60 {
            return;
        }
        let count = if severity >= 2 { 6 } else { 2 };
        for _ in 0..count {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let speed = self.rng.range(8.0, 34.0) * scale;
            let life = self.rng.range(0.8, 1.8);
            Self::push(
                &mut self.particles,
                Particle {
                    x: x + self.rng.range(-6.0, 6.0) * scale,
                    y: y + self.rng.range(-4.0, 4.0) * scale,
                    vx: a.cos() * speed,
                    vy: self.rng.range(-26.0, -8.0),
                    gravity: -14.0,
                    drag: 1.0,
                    life,
                    max_life: life,
                    size0: self.rng.range(10.0, 18.0) * scale,
                    size1: self.rng.range(26.0, 42.0) * scale,
                    rot: self.rng.f32() * std::f32::consts::TAU,
                    spin: self.rng.range(-0.8, 0.8),
                    col0: Color::new(theme::SMOKE.r, theme::SMOKE.g, theme::SMOKE.b, 0.5),
                    col1: Color::new(
                        theme::SMOKE.r * 0.5,
                        theme::SMOKE.g * 0.5,
                        theme::SMOKE.b * 0.5,
                        0.0,
                    ),
                    kind: PKind::Smoke,
                },
            );
        }
        if severity >= 2 {
            for _ in 0..3 {
                Self::push(
                    &mut self.particles,
                    Particle {
                        x: x + self.rng.range(-5.0, 5.0) * scale,
                        y: y + self.rng.range(-3.0, 3.0) * scale,
                        vx: self.rng.range(-12.0, 12.0),
                        vy: self.rng.range(-38.0, -12.0),
                        gravity: -22.0,
                        drag: 1.2,
                        life: self.rng.range(0.3, 0.6),
                        max_life: 0.6,
                        size0: self.rng.range(8.0, 14.0) * scale,
                        size1: 2.0,
                        rot: 0.0,
                        spin: 0.0,
                        col0: theme::FIRE_HOT,
                        col1: Color::new(0.8, 0.25, 0.06, 0.0),
                        kind: PKind::Glow,
                    },
                );
            }
        }
    }

    /// Engine exhaust puff at a propeller/nose, drifting behind `dir`
    /// (+1 right, -1 left).
    pub fn engine_puff(&mut self, x: f32, y: f32, scale: f32, dir: f32) {
        if !self.enabled || self.particles.len() > MAX_PARTICLES - 60 {
            return;
        }
        let back = -dir;
        Self::push(
            &mut self.particles,
            Particle {
                x: x + self.rng.range(-3.0, 3.0) * scale,
                y: y + self.rng.range(-4.0, 4.0) * scale,
                vx: back * self.rng.range(6.0, 16.0) * scale,
                vy: self.rng.range(-6.0, 2.0),
                gravity: -8.0,
                drag: 1.0,
                life: self.rng.range(0.35, 0.7),
                max_life: 0.7,
                size0: self.rng.range(8.0, 14.0) * scale,
                size1: self.rng.range(16.0, 26.0) * scale,
                rot: 0.0,
                spin: self.rng.range(-0.4, 0.4),
                col0: Color::new(
                    theme::ENGINE_EXHAUST.r,
                    theme::ENGINE_EXHAUST.g,
                    theme::ENGINE_EXHAUST.b,
                    0.45,
                ),
                col1: Color::new(
                    theme::ENGINE_EXHAUST.r,
                    theme::ENGINE_EXHAUST.g,
                    theme::ENGINE_EXHAUST.b,
                    0.0,
                ),
                kind: PKind::Smoke,
            },
        );
    }

    /// Spawn 5-8 wreckage chunks cut from the plane's sprite thirds.
    /// `midair` crashes throw bigger, longer-lived fragments.
    pub fn plane_wreck(
        &mut self,
        kind: PlaneKind,
        x: f32,
        y: f32,
        facing: bool,
        scale: f32,
        midair: bool,
    ) {
        if !self.enabled {
            return;
        }
        let sprite = plane_wreck_sprite(kind);
        // Approximate sprite boxes per family; source cuts use the real texture
        // at draw time, these only set the displayed chunk size.
        let (base_w, base_h) = match kind {
            PlaneKind::Supply => (72.0, 48.0),
            PlaneKind::RocketChopper | PlaneKind::BulletChopper => (80.0, 48.0),
            PlaneKind::Paradropper => (72.0, 40.0),
            _ => (96.0, 34.0),
        };
        let drift = if facing { 34.0 } else { -34.0 };
        let life_lo = if midair { 1.6 } else { 1.0 };
        let life_hi = if midair { 2.8 } else { 1.9 };
        // Sprite thirds plus two extra center shards used by midair wrecks.
        let thirds: [(f32, f32, f32, f32); 8] = [
            (0.0, 1.0 / 3.0, 0.0, 1.0),       // left third
            (1.0 / 3.0, 2.0 / 3.0, 0.0, 0.5), // center top
            (1.0 / 3.0, 2.0 / 3.0, 0.5, 1.0), // center bottom
            (2.0 / 3.0, 1.0, 0.0, 1.0),       // right third
            (0.0, 0.10, 0.0, 1.0),            // nose sliver
            (0.90, 1.0, 0.0, 1.0),            // tail sliver
            (0.44, 0.56, 0.15, 0.85),         // center shard (midair)
            (0.47, 0.53, 0.0, 0.30),          // cockpit shard (midair)
        ];
        let count = if midair { 8 } else { 6 };
        for third in thirds.iter().take(count) {
            let (u0, u1, v0, v1) = *third;
            let cx_rel = (u0 + u1) / 2.0;
            let cy_rel = (v0 + v1) / 2.0;
            let dx = cx_rel - 0.5;
            let dy = cy_rel - 0.5;
            let len = (dx * dx + dy * dy).sqrt().max(0.1);
            let outward = 44.0 + self.rng.range(0.0, 70.0);
            let life = self.rng.range(life_lo, life_hi);
            Self::push_wreck(
                &mut self.wrecks,
                WreckPart {
                    x,
                    y,
                    vx: dx / len * outward + drift + self.rng.range(-16.0, 16.0),
                    vy: dy / len * outward - self.rng.range(8.0, 36.0)
                        + self.rng.range(-10.0, 10.0),
                    rot: self.rng.f32() * std::f32::consts::TAU,
                    spin: self.rng.range(-7.0, 7.0),
                    life,
                    max_life: life,
                    sprite,
                    u0,
                    v0,
                    u1,
                    v1,
                    dw: (u1 - u0) * base_w * scale,
                    dh: (v1 - v0) * base_h * scale,
                },
            );
        }
    }

    fn push_wreck(wrecks: &mut Vec<WreckPart>, p: WreckPart) {
        if wrecks.len() >= 80 {
            wrecks.remove(0);
        }
        wrecks.push(p);
    }

    /// Nuke detonation: white flash + expanding rings + mushroom smoke column
    /// (the column then emits via the fallout emitter over ~2.5 s).
    pub fn nuke_detonation(&mut self, x: f32, y: f32, radius: f32, phase2: bool) {
        self.flash = self.flash.max(if phase2 { 0.45 } else { 0.85 });
        self.shake(if phase2 { 14.0 } else { 22.0 });
        if !self.enabled {
            return;
        }

        let ring = |fx: &mut Self, life: f32, grow: f32, col0: Color, col1: Color| {
            Fx::push(
                &mut fx.particles,
                Particle {
                    x,
                    y,
                    vx: 0.0,
                    vy: 0.0,
                    gravity: 0.0,
                    drag: 0.0,
                    life,
                    max_life: life,
                    size0: radius * 0.4,
                    size1: radius * grow,
                    rot: 0.0,
                    spin: 0.0,
                    col0,
                    col1,
                    kind: PKind::Ring,
                },
            );
        };
        if phase2 {
            ring(
                self,
                0.6,
                4.0,
                Color::new(1.0, 0.6, 0.2, 0.9),
                Color::new(1.0, 0.3, 0.1, 0.0),
            );
            self.fallout.push(FalloutEmitter {
                x,
                y,
                t: 2.4,
                scale: radius / 75.0,
            });
        } else {
            Self::push(
                &mut self.particles,
                Particle {
                    x,
                    y,
                    vx: 0.0,
                    vy: 0.0,
                    gravity: 0.0,
                    drag: 0.0,
                    life: 0.30,
                    max_life: 0.30,
                    size0: radius * 1.2,
                    size1: radius * 2.6,
                    rot: 0.0,
                    spin: 0.0,
                    col0: Color::new(1.0, 0.99, 0.94, 1.0),
                    col1: Color::new(1.0, 0.9, 0.6, 0.0),
                    kind: PKind::Flash,
                },
            );
            ring(
                self,
                0.8,
                5.0,
                Color::new(1.0, 0.97, 0.9, 0.95),
                Color::new(1.0, 0.8, 0.4, 0.0),
            );
            for _ in 0..26 {
                let a = self.rng.f32() * std::f32::consts::TAU;
                let speed = self.rng.range(60.0, 300.0);
                Self::push(
                    &mut self.particles,
                    Particle {
                        x,
                        y,
                        vx: a.cos() * speed,
                        vy: a.sin() * speed,
                        gravity: 90.0,
                        drag: 1.4,
                        life: self.rng.range(0.4, 1.0),
                        max_life: 1.0,
                        size0: self.rng.range(4.0, 10.0),
                        size1: 2.0,
                        rot: 0.0,
                        spin: 0.0,
                        col0: theme::FIRE_HOT,
                        col1: Color::new(0.7, 0.2, 0.05, 0.0),
                        kind: PKind::Spark,
                    },
                );
            }
            self.fallout.push(FalloutEmitter {
                x,
                y,
                t: 3.0,
                scale: radius / 75.0,
            });
        }
    }

    /// Mushroom smoke column particles for an active fallout site.
    fn fallout_particles(rng: &mut FxRng, e: &FalloutEmitter) -> Vec<Particle> {
        let age = 3.0 - e.t;
        let risen = age * 42.0 * e.scale;
        let mut out = Vec::new();
        for _ in 0..2 {
            out.push(Particle {
                x: e.x + rng.range(-18.0, 18.0) * e.scale,
                y: e.y - risen + rng.range(-10.0, 10.0),
                vx: rng.range(-16.0, 16.0),
                vy: rng.range(-90.0, -40.0),
                gravity: -18.0,
                drag: 0.8,
                life: rng.range(1.0, 2.0),
                max_life: 2.0,
                size0: rng.range(16.0, 26.0) * e.scale,
                size1: rng.range(40.0, 64.0) * e.scale,
                rot: rng.f32() * std::f32::consts::TAU,
                spin: rng.range(-0.5, 0.5),
                col0: Color::new(0.35, 0.33, 0.30, 0.66),
                col1: Color::new(0.14, 0.14, 0.15, 0.0),
                kind: PKind::Smoke,
            });
        }
        if rng.f32() < 0.5 {
            out.push(Particle {
                x: e.x + rng.range(-14.0, 14.0) * e.scale,
                y: e.y - risen,
                vx: rng.range(-10.0, 10.0),
                vy: rng.range(-60.0, -20.0),
                gravity: -10.0,
                drag: 1.0,
                life: 0.5,
                max_life: 0.5,
                size0: rng.range(10.0, 18.0) * e.scale,
                size1: 3.0,
                rot: 0.0,
                spin: 0.0,
                col0: theme::FIRE,
                col1: Color::new(0.5, 0.1, 0.03, 0.0),
                kind: PKind::Glow,
            });
        }
        out
    }

    // ------------------------------------------------------------------
    // Banners, shake, flashes, decals

    pub fn banner(&mut self, text: impl Into<String>, style: BannerStyle) {
        self.banners.push(Banner {
            text: text.into(),
            style,
            t: 0.0,
        });
    }

    pub fn shake(&mut self, amp: f32) {
        self.shake_amp = self.shake_amp.max(amp);
    }

    /// Current shake offset for the camera.
    pub fn shake_offset(&mut self, dt: f32) -> Vec2 {
        self.shake_amp -= self.shake_amp * 5.2 * dt;
        if self.shake_amp < 0.05 {
            self.shake_amp = 0.0;
            return Vec2::ZERO;
        }
        self.shake_phase += dt * 46.0;
        Vec2::new(
            self.shake_phase.sin() * self.shake_amp,
            (self.shake_phase * 1.7).cos() * self.shake_amp * 0.7,
        )
    }

    pub fn flash_white(&mut self, a: f32) {
        self.flash = self.flash.max(a);
    }

    pub fn hit_flash(&mut self, a: f32) {
        self.red_flash = self.red_flash.max(a);
    }

    fn decal(&mut self, x: f32, y: f32, scale: f32) {
        // No scorch on sky/air: only stamp decals in the bottom ~55% (terrain).
        if y < self.world_h * 0.45 {
            return;
        }
        self.decals.push_back(Decal {
            x,
            y,
            scale: scale.max(2.5),
            rot: self.rng.f32() * std::f32::consts::TAU,
            age: 0.0,
        });
        if self.decals.len() > MAX_DECALS {
            self.decals.pop_front();
        }
    }

    // ------------------------------------------------------------------
    // Update + draw

    pub fn update(&mut self, dt: f32) {
        for p in &mut self.particles {
            p.life -= dt;
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.vy += p.gravity * dt;
            p.rot += p.spin * dt;
            let damp = (1.0 - p.drag * dt).max(0.0);
            p.vx *= damp;
            p.vy *= damp;
        }
        self.particles.retain(|p| p.life > 0.0);
        for d in &mut self.decals {
            d.age += dt;
        }
        self.decals.retain(|d| d.age < 40.0);
        for l in &mut self.labels {
            l.3 += dt;
            l.2 -= 22.0 * dt;
        }
        self.labels.retain(|l| l.3 < 1.6);
        for b in &mut self.banners {
            b.t += dt;
        }
        self.banners.retain(|b| b.t < 2.6);
        for f in &mut self.fallout {
            f.t -= dt;
            if f.t > 0.0 {
                for p in Self::fallout_particles(&mut self.rng, f) {
                    Self::push(&mut self.particles, p);
                }
            }
        }
        self.fallout.retain(|f| f.t > 0.0);
        for c in &mut self.clouds {
            c.x += c.speed * dt;
            if c.x > self.world_w + 140.0 * c.scale {
                c.x = -140.0 * c.scale;
                c.y = self.rng.range(10.0, self.world_h * 0.45);
            }
        }
        // Falling wreckage: physics, fade, remove.
        for p in &mut self.wrecks {
            p.life -= dt;
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.vy += 420.0 * dt;
            let damp = (1.0 - 0.45 * dt).max(0.0);
            p.vx *= damp;
            p.vy *= damp;
            p.rot += p.spin * dt;
        }
        self.wrecks.retain(|p| p.life > 0.0);
        self.flash -= self.flash * 3.4 * dt + 0.01 * dt;
        if self.flash < 0.005 {
            self.flash = 0.0;
        }
        self.red_flash -= self.red_flash * 5.5 * dt + 0.02 * dt;
        if self.red_flash < 0.005 {
            self.red_flash = 0.0;
        }
    }

    fn push(particles: &mut VecDeque<Particle>, p: Particle) {
        if particles.len() >= MAX_PARTICLES {
            // Drop the oldest particle (O(1) on VecDeque).
            particles.pop_front();
        }
        particles.push_back(p);
    }

    /// Parallax clouds — draw behind aircraft, after the background.
    pub fn draw_clouds(&self, assets: &Assets) {
        for c in &self.clouds {
            let tex = assets.t(CLOUD_TEX[c.layer]);
            let w = tex.width() * c.scale;
            let h = tex.height() * c.scale;
            draw_texture_ex(
                &tex,
                c.x,
                c.y,
                Color::new(1.0, 1.0, 1.0, c.alpha),
                DrawTextureParams {
                    dest_size: Some(vec2(w, h)),
                    ..Default::default()
                },
            );
        }
    }

    /// Scorch decals — above terrain, below entities.
    pub fn draw_decals(&self, assets: &Assets) {
        let tex = assets.t("fx_ground_scorch.png");
        for d in &self.decals {
            let fade = ((40.0 - d.age) / 6.0).clamp(0.0, 1.0);
            let w = 56.0 * d.scale;
            let h = 28.0 * d.scale;
            draw_texture_ex(
                &tex,
                d.x - w / 2.0,
                d.y - h / 2.0,
                Color::new(1.0, 1.0, 1.0, 0.85 * fade),
                DrawTextureParams {
                    dest_size: Some(vec2(w, h)),
                    rotation: d.rot,
                    ..Default::default()
                },
            );
        }
    }

    /// Particles — above entities, below HUD.
    /// Drawn in 6 passes (one per PKind) so the texture is fetched once per
    /// pass instead of once per particle.
    pub fn draw_particles(&self, assets: &Assets) {
        const KINDS: [PKind; 6] = [
            PKind::Glow,
            PKind::Smoke,
            PKind::Spark,
            PKind::Ring,
            PKind::Flash,
            PKind::Muzzle,
        ];
        for kind in KINDS {
            let tex = assets.t(kind.tex());
            for p in &self.particles {
                if p.kind != kind {
                    continue;
                }
                let t = 1.0 - (p.life / p.max_life).clamp(0.0, 1.0);
                let size = p.size0 + (p.size1 - p.size0) * t;
                // Smoke fades on an eased curve so it thins out smoothly instead of
                // hanging around as a translucent wall (hard ceiling: 2 s life).
                let fade = if matches!(p.kind, PKind::Smoke) {
                    (1.0 - t).powf(1.7)
                } else {
                    1.0
                };
                let col = Color::new(
                    p.col0.r + (p.col1.r - p.col0.r) * t,
                    p.col0.g + (p.col1.g - p.col0.g) * t,
                    p.col0.b + (p.col1.b - p.col0.b) * t,
                    (p.col0.a + (p.col1.a - p.col0.a) * t) * fade,
                );
                if col.a <= 0.003 || size <= 0.2 {
                    continue;
                }
                draw_texture_ex(
                    &tex,
                    p.x - size / 2.0,
                    p.y - size / 2.0,
                    col,
                    DrawTextureParams {
                        dest_size: Some(vec2(size, size)),
                        rotation: p.rot,
                        ..Default::default()
                    },
                );
            }
        }
    }

    /// Falling wreckage — drawn at the entity layer, above terrain/decals and
    /// below particles. Call from within the world camera.
    pub fn draw_wreck_parts(&self, assets: &Assets) {
        for p in &self.wrecks {
            let alpha = (p.life / p.max_life).clamp(0.0, 1.0);
            if alpha <= 0.005 {
                continue;
            }
            let tex = assets.t(p.sprite);
            let tw = tex.width();
            let th = tex.height();
            draw_texture_ex(
                &tex,
                p.x - p.dw / 2.0,
                p.y - p.dh / 2.0,
                Color::new(1.0, 1.0, 1.0, alpha),
                DrawTextureParams {
                    dest_size: Some(vec2(p.dw, p.dh)),
                    rotation: p.rot,
                    source: Some(Rect::new(
                        p.u0 * tw,
                        p.v0 * th,
                        (p.u1 - p.u0) * tw,
                        (p.v1 - p.v0) * th,
                    )),
                    ..Default::default()
                },
            );
        }
    }

    /// Wave/bonus banners (screen space; call without the world camera).
    pub fn draw_banners(&self, assets: &Assets, screen_w: f32, screen_h: f32, ui_scale: f32) {
        for banner in &self.banners {
            let (font_size, color) = match banner.style {
                BannerStyle::Wave => ((48.0 * ui_scale) as u16, theme::GOLD),
                BannerStyle::Bonus => ((24.0 * ui_scale) as u16, theme::ALERT),
            };
            let t = banner.t;
            // Slide in 0.35 s, hold 1.5 s, slide out 0.35 s.
            let (dx, alpha) = if t < 0.35 {
                let k = 1.0 - (1.0 - t / 0.35).powi(3);
                (-screen_w * 0.6 * (1.0 - k), k)
            } else if t < 1.85 {
                (0.0, 1.0)
            } else {
                let k = ((t - 1.85) / 0.35).clamp(0.0, 1.0);
                let e = k * k;
                (screen_w * 0.7 * e, 1.0 - e)
            };
            let text = &banner.text;
            let dims = measure_text(text, Some(&assets.font), font_size, 1.0);
            let x = screen_w / 2.0 - dims.width / 2.0 + dx;
            let y = screen_h * 0.42;
            // Gold glow behind the wave banner.
            if let BannerStyle::Wave = banner.style {
                let glow = assets.t("fx_glow.png");
                let gs = dims.width * 1.35;
                draw_texture_ex(
                    &glow,
                    screen_w / 2.0 - gs / 2.0 + dx,
                    y - font_size as f32 * 0.8 - gs / 2.0,
                    Color::new(theme::GOLD.r, theme::GOLD.g, theme::GOLD.b, 0.5 * alpha),
                    DrawTextureParams {
                        dest_size: Some(vec2(gs, gs)),
                        ..Default::default()
                    },
                );
                let bar_w = dims.width * 1.15;
                draw_rectangle(
                    screen_w / 2.0 - bar_w / 2.0 + dx,
                    y + 10.0 * ui_scale,
                    bar_w,
                    3.0 * ui_scale,
                    Color::new(theme::GOLD.r, theme::GOLD.g, theme::GOLD.b, 0.75 * alpha),
                );
            }
            crate::ui::draw_text_outlined(
                assets,
                text,
                x,
                y,
                font_size,
                Color::new(color.r, color.g, color.b, alpha),
            );
        }
    }

    /// Fullscreen overlays (screen space): white flash, damage vignette,
    /// letterbox gradient.
    pub fn draw_overlays(&self) {
        if self.red_flash > 0.01 {
            // Damage vignette: red edges.
            let w = screen_width();
            let h = screen_height();
            let a = self.red_flash * 0.55;
            draw_rectangle(0.0, 0.0, w, h * 0.16, Color::new(0.8, 0.05, 0.03, a));
            draw_rectangle(0.0, h * 0.84, w, h * 0.16, Color::new(0.8, 0.05, 0.03, a));
        }
        if self.flash > 0.01 {
            let a = self.flash.min(1.0);
            draw_rectangle(
                0.0,
                0.0,
                screen_width(),
                screen_height(),
                Color::new(1.0, 0.98, 0.9, a),
            );
        }
    }

    /// App-side floating labels — drawn in world space above the core texts.
    pub fn draw_labels(&self, assets: &Assets, scale: f32) {
        for (text, x, y, age) in &self.labels {
            let alpha = ((1.6 - age) / 0.5).clamp(0.0, 1.0);
            let col = Color::new(
                theme::GOLD_SOFT.r,
                theme::GOLD_SOFT.g,
                theme::GOLD_SOFT.b,
                alpha,
            );
            let font_size = ((11.0 * scale).max(8.0)) as u16;
            crate::ui::draw_text_outlined_centered(assets, text, *x, *y, font_size, col);
        }
    }
}
