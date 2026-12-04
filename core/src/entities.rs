//! Entity data structures. All positions use the original's convention:
//! `(x, y)` is the *top-left* corner, sizes are in scaled screen pixels
//! (`sprite_size * d()`), and `facing` mirrors the sprite horizontally.

use crate::waves::PlaneKind;

/// Which contour points an entity uses for per-pixel terrain collision
/// (`bwh.B()` tests every contour point against the terrain bitmap).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contour {
    /// Single bottom-left corner (`bwh` generic: `(0, h-1)`); gun, parachute
    /// units, crates.
    BottomLeft,
    /// 4-point inner rectangle (planes `bvk`: corners of the box inset ~15% x,
    /// ~15..30% y).
    PlaneInner,
    /// Left edge top+bottom (bombs `bvm`).
    VerticalEdge,
    /// Nose point right-middle (rockets `bwo`).
    Nose,
    /// Bottom two corners (fire patches / gas clouds `bvq`).
    BottomEdge,
}

/// Position/size/facing/rotation shared by every entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub x: f32,
    pub y: f32,
    pub w: i32,
    pub h: i32,
    pub facing: bool,
    pub rotation: f32,
    pub contour: Contour,
    /// Bounding-box insets for entity-vs-entity hits (`bwh.a(int,int,f3,f4)`).
    pub inset_x: i32,
    pub inset_y: i32,
    /// Terrain collisions disabled while flying (`bwh.D`).
    pub no_terrain: bool,
}

impl Body {
    pub fn new(x: f32, y: f32, w: i32, h: i32, contour: Contour) -> Self {
        Self {
            x,
            y,
            w,
            h,
            facing: false,
            rotation: 0.0,
            contour,
            // Default `bwh.a(..., 10, 0.9, 0.9)` insets (10%).
            inset_x: (w as f32 * 0.1).round() as i32,
            inset_y: (h as f32 * 0.1).round() as i32,
            no_terrain: false,
        }
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w as f32 / 2.0, self.y + self.h as f32 / 2.0)
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h as f32
    }

    /// Bounding-box overlap with insets (`bwh.a(bwh)` → `Rect.intersects(C())`).
    pub fn intersects(&self, other: &Body) -> bool {
        let (ax0, ay0, ax1, ay1) = self.hit_rect();
        let (bx0, by0, bx1, by1) = other.hit_rect();
        ax0 < bx1 && ax1 > bx0 && ay0 < by1 && ay1 > by0
    }

    fn hit_rect(&self) -> (f32, f32, f32, f32) {
        (
            self.x + self.inset_x as f32,
            self.y + self.inset_y as f32,
            self.x + (self.w - self.inset_x) as f32,
            self.y + (self.h - self.inset_y) as f32,
        )
    }

    /// Rotated contour points in world space (`bwh.t()`).
    pub fn contour_points(&self) -> Vec<(f32, f32)> {
        let cx = self.w as f32 / 2.0;
        let cy = self.h as f32 / 2.0;
        let raw: Vec<(f32, f32)> = match self.contour {
            Contour::BottomLeft => vec![(0.0, self.h as f32 - 1.0)],
            Contour::PlaneInner => {
                let ix = (self.w as f32 * 0.3).round() as i32;
                let iy = (self.h as f32 * 0.3).round() as i32;
                let lx = (ix / 2) as f32;
                let ty = (iy / 2) as f32;
                let rx = (self.w - ix) as f32;
                let by = (self.h - iy) as f32;
                vec![(lx, ty), (lx, by), (rx, ty), (rx, by)]
            }
            Contour::VerticalEdge => vec![(0.0, self.h as f32), (0.0, 0.0)],
            Contour::Nose => vec![(self.w as f32, cy)],
            Contour::BottomEdge => {
                vec![
                    (0.0, self.h as f32 - 1.0),
                    (self.w as f32, self.h as f32 - 1.0),
                ]
            }
        };
        let (px, py) = (self.x, self.y);
        if self.rotation == 0.0 {
            return raw.into_iter().map(|(a, b)| (a + px, b + py)).collect();
        }
        let (sin, cos) = self.rotation.sin_cos();
        raw.into_iter()
            .map(|(a, b)| {
                let (ra, rb) = (a - cx, b - cy);
                (ra * cos - rb * sin + cx + px, ra * sin + rb * cos + cy + py)
            })
            .collect()
    }
}

/// Aircraft (`bvk` hierarchy). One struct covers transports/bombers, choppers,
/// the paradropper and the supply plane.
#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    pub body: Body,
    pub kind: PlaneKind,
    pub stars: crate::waves::UpgradeStars,
    /// `l` direction: +1 right, -1 left.
    pub dir: f32,
    /// Speed multiplier (already includes the difficulty ratio and fast x1.6).
    pub speed: f32,
    /// Frames until next drop/fire (`bvk.k()` countdown).
    pub fire_timer: i32,
    /// Base drop/fire interval in frames (already firerate-halved).
    pub interval: i32,
    /// Crashing (`bvk.a` / `bvk.c()`).
    pub crashing: bool,
    pub on_fire: bool,
    /// Current dive angle (radians, positive = nose down toward `dir`);
    /// replaces the original's unbounded crash spin.
    pub crash_spin: f32,
    /// Unused legacy growth factor (kept so the crash roll stays unchanged).
    pub crash_grow: f32,
    /// Crash horizontal drift `d` (±0.01).
    pub crash_drift: f32,
    /// Current descent speed (`px/frame` before scale); accelerates smoothly.
    pub crash_fall: f32,
    /// Flak deflect cooldown `h`.
    pub flak_cooldown: i32,
    // Chopper hover state (`bvz`).
    pub hovering: bool,
    pub hover_ticks: i32,
    pub bob_vel: f32,
    pub bob_timer: i32,
    /// Aim jitter half-range (rocket chopper 25 → ±12, bullet chopper 80 → ±40).
    pub aim_jitter: i32,
    /// Supply plane: crate still aboard.
    pub has_crate: bool,
    /// Enhanced durability (v1.1): hits remaining before the aircraft is
    /// downed. Every plane takes three player hits; each non-fatal hit emits
    /// `PlaneHit` so the presentation layer can flash/smoke the hull.
    pub hit_points: i32,
    pub max_hit_points: i32,
    /// Ticks of white hit-flash, decremented by the sim.
    pub hit_flash: i32,
}

/// Bomb kinds (`bvm` subclasses).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BombKind {
    /// `bwp` plain bomb.
    Regular,
    /// `bwd` napalm → 4 fire patches.
    Napalm,
    /// `bvr` cluster → 3 fragments.
    Cluster,
    /// `bvw` gas → 6 clouds (never duds).
    Gas,
    /// `bwf` nuke → uranium fallout; disarms into a crate pickup when shot.
    Nuke,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bomb {
    pub body: Body,
    pub kind: BombKind,
    /// `bvm.b` — dud: touched by a ground unit it starts a 3 s fuse instead of
    /// exploding on impact (`bvm.c()`).
    pub dud: bool,
    /// Ticking fuse active (`bvm.c`).
    pub fuse_started: bool,
    /// Ticks left on the fuse (75 = 3 s at 25 Hz; original used wall-clock).
    pub fuse_ticks: i32,
    /// Spin (`bvm.b(0.1f)` per frame).
    pub spin: f32,
    /// Falling speed multiplier (already ratio·30·scale).
    pub speed: f32,
    /// Nuke disarmed waiting for pickup (`bwf.f666d`).
    pub disarmed: bool,
    /// Removal marker for below-screen exits (`bvm.d()`/`bvm.c()` case 1 →
    /// `b(true)`): the bomb leaves the simulation at once with no dud fuse.
    pub removed: bool,
}

/// Parachuting ground units (`bvu` + subclasses).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitKind {
    /// `bvu` wounded pilot — capture gives +1 life.
    Pilot,
    /// `bwb` gas-bomb carrier — touching the gun kills it.
    GasCarrier,
    /// `bwk` dud-bomb carrier — fires rockets/grenades at the gun.
    DudCarrier,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub body: Body,
    pub kind: UnitKind,
    /// hp 80 with +1/frame regen (`bwt.i`).
    pub hp: i32,
    /// Poisoned (`bwt.j` → hp drain).
    pub poisoned: bool,
    /// Attached parachute (`bwj`).
    pub parachute: Option<Parachute>,
    /// Horizontal drift (`bvu.b`), re-rolled 1/150 per frame while freefalling
    /// or standing (`bvu.a()`, called from `bvu.d()` only).
    pub drift: f32,
    /// Freefall frames (`bvu.f660d`); > 9.5 on landing = death.
    pub freefall: f32,
    /// Death animation frames (`bwt.m` 100 blink, 30 anim, 60 drown).
    pub dead_anim: i32,
    pub dying: bool,
    pub drowning: bool,
    /// Gas-carrier drift speed (`bwb.f665d`).
    pub chase_speed: f32,
    /// Death anim frame counter.
    pub anim_ticks: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parachute {
    pub body: Body,
    /// Horizontal drift (`bwj.a`), re-rolled every 10 frames.
    pub drift: f32,
}

/// Supply crate gifts (Loyal Defender's enhanced set).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrateKind {
    /// 30 seconds of invulnerability with a visible energy bubble.
    ProtectionAura,
    /// A friendly paratrooper bot that lands and fires rockets at aircraft.
    HelperBot,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Crate {
    pub body: Body,
    pub kind: CrateKind,
    /// Falling speed multiplier (`bwu` = ratio·25).
    pub speed: f32,
    /// Rested on the terrain; its name label is shown and pickup is possible.
    pub landed: bool,
    /// Label already announced (so it is emitted once).
    pub label_shown: bool,
}

/// Friendly helper bot delivered by the Helper Bot gift. It parachutes down,
/// lands, then follows the gun and fires rockets at the nearest aircraft.
#[derive(Debug, Clone, PartialEq)]
pub struct HelperBot {
    pub body: Body,
    pub parachute: Option<Parachute>,
    pub landed: bool,
    /// Ticks until the next rocket.
    pub fire_timer: i32,
    /// Remaining service ticks (the bot leaves when it reaches 0).
    pub life_ticks: i32,
    /// Removal marker.
    pub removed: bool,
}

/// Ground effects.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// `bwc` napalm fire patch: kills on touch, shrinks, dies at height <= 3.
    FirePatch {
        body: Body,
        pursuit: i32,
        fire_timer: i32,
    },
    /// `bvx` gas cloud: poisons ground units on touch.
    GasCloud {
        body: Body,
        lifetime: i32,
        pursuit: i32,
        gas_timer: i32,
    },
    /// `bvv` cluster fragment: bounces, dissipates on terrain.
    Fragment {
        body: Body,
        vx: f32,
        vy: f32,
        bounces: i32,
        restitution: f32,
        first_contact: bool,
    },
    /// `bvy` grenade (dud-carrier): 125-tick fuse, 45‰ blast.
    Grenade {
        body: Body,
        vx: f32,
        vy: f32,
        fuse: i32,
        restitution: f32,
    },
}

impl Effect {
    /// Removal marker helper (`body.h == 0` marks dead).
    pub fn set_removed(&mut self) {
        let body = match self {
            Effect::FirePatch { body, .. }
            | Effect::GasCloud { body, .. }
            | Effect::Fragment { body, .. }
            | Effect::Grenade { body, .. } => body,
        };
        body.h = 0;
    }

    pub fn is_removed(&self) -> bool {
        match self {
            Effect::FirePatch { body, .. }
            | Effect::GasCloud { body, .. }
            | Effect::Fragment { body, .. }
            | Effect::Grenade { body, .. } => body.h <= 0,
        }
    }

    /// The body to run touch checks against, if the effect is alive.
    pub fn touch_body(&self) -> Option<Body> {
        match self {
            Effect::FirePatch { body, .. }
            | Effect::GasCloud { body, .. }
            | Effect::Fragment { body, .. }
            | Effect::Grenade { body, .. } => {
                if body.h > 0 {
                    Some(body.clone())
                } else {
                    None
                }
            }
        }
    }
}

/// Chopper/paragun projectiles (`bwr` rockets, `bvo` bullets) and the player
/// rocket (`bwq`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectileKind {
    /// Player rocket — chain-detonates dud bombs, armor-piercing variant.
    PlayerRocket { piercing: bool },
    /// Player auto-flak tracer: targets paratroopers on the way down and after
    /// they land, three hits kill.
    PlayerBullet,
    /// `bwr` rocket chopper bullet: radius 10·d(), kills any ground unit.
    ChopperRocket,
    /// `bvo` bullet chopper / paragun rocket: radius 2·d(), spares shooter.
    ChopperBullet,
}

/// Who fired a projectile. Plane-fired chopper rockets/bullets carry no unit
/// owner (`bvp.m()`/`bws.m()` pass none — they kill every ground unit); only
/// the paragun's rocket records its `bwk` shooter (`bxe.a()`), which
/// `bvo.d()` skips when scanning ground units (`bwtVarJ == this.b`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectileShooter {
    /// Fired by the plane at this index — no unit is ever spared.
    Plane(usize),
    /// Fired by the parachuting unit at this index — `bvo.d()` spares it.
    Unit(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Projectile {
    pub body: Body,
    pub kind: ProjectileKind,
    /// Per-frame velocity (already includes ratio + speed scaling).
    pub vx: f32,
    pub vy: f32,
    /// Explosion radius in pixels.
    pub radius: i32,
    /// Shooter identity (`bvo.b`): [`ProjectileShooter::Unit`] owners are
    /// spared by their own projectiles.
    pub shooter: Option<ProjectileShooter>,
}

/// Uranium fallout / rising cloud (`bwg`): timeline phases on a 180-frame life.
#[derive(Debug, Clone, PartialEq)]
pub struct Fallout {
    /// Impact x, y (screen coords).
    pub x: i32,
    pub y: i32,
    pub frame: i32,
    /// Current kill radius `J` (grows 75‰ → 150‰ equivalent: 75d → 150d).
    pub kill_radius: i32,
    /// Crater radius used at frame 1.
    pub crater_radius: i32,
    pub rising: bool,
    pub rise_y: f32,
}

/// Floating text (`bwa`): 100-frame lifetime, rises 1 px/frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FloatText {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub size: i32,
    pub ticks: i32,
}

/// The player gun (`bwm` + attached `RocketLauncher`).
#[derive(Debug, Clone, PartialEq)]
pub struct Gun {
    pub body: Body,
    pub hp: i32,
    /// Damaged-blink frames (`bwt.m`, 100 on spawn).
    pub blink: i32,
    /// Jumps left this airborne sequence (`bwm.b`), max `max_jumps` (`c`).
    pub jumps_left: i32,
    pub max_jumps: i32,
    /// Jump velocity (`bwm.M/N`).
    pub jump_vx: f32,
    pub jump_vy: f32,
    /// Airborne (`bwm.L`).
    pub airborne: bool,
    /// Walk velocity ±1.2 (`bwm.O`).
    pub walk_vel: f32,
    /// Smoothed walk speed actually applied (accelerates toward `walk_vel`).
    pub walk_speed: f32,
    /// Timed walk steps (`bwm.P/Q`, 15 frames).
    pub walk_steps: i32,
    pub walking_timed: bool,
    /// Remaining bullet hits before the gun is destroyed (3).
    pub hit_points: i32,
    /// Post-hit grace ticks so one volley cannot drain every hit point at once.
    pub hurt_cooldown: i32,
    /// Protection-aura ticks remaining (30 s gift); 0 = no aura.
    pub aura_ticks: i32,
    /// Rockets still queued from the current volley.
    pub volley_pending: i32,
    /// Ticks until the next queued volley rocket.
    pub volley_timer: i32,
    /// Ticks until the next auto-flak tracer.
    pub auto_fire_timer: i32,
    /// Rocket launcher state.
    pub ammo: i32,
    pub rockets_in_air: i32,
    pub piercing: bool,
    /// Rocket cooldown ticks (200 ms → 5 ticks).
    pub rocket_cooldown: i32,
    /// Last aim target (`RocketLauncher.g/h`).
    pub aim: (f32, f32),
    /// Dig mode cursor (`bxd`), screen coords.
    pub dig_cursor: Option<(f32, f32)>,
    /// Death animation.
    pub dying: bool,
    pub drowning: bool,
    pub anim_ticks: i32,
}

impl Gun {
    pub fn has_unlimited_jumps(&self) -> bool {
        self.max_jumps == i32::MAX
    }

    /// `RocketLauncher.k()`: can take another rocket (`!piercing || ammo < 2`).
    pub fn can_take_rocket(&self) -> bool {
        !self.piercing || self.ammo < 2
    }
}

/// Default sprite sizes in source pixels, scaled by `d()` at spawn time.
pub mod sizes {
    pub const GUN: (i32, i32) = (18, 39);
    pub const PLANE: (i32, i32) = (112, 29);
    pub const PARADROPPER: (i32, i32) = (122, 29);
    pub const CHOPPER_ROCKET: (i32, i32) = (97, 40);
    pub const CHOPPER_BULLET: (i32, i32) = (97, 42);
    pub const SUPPLY_PLANE: (i32, i32) = (105, 29);
    pub const BOMB: (i32, i32) = (8, 16);
    pub const BIG_BOMB: (i32, i32) = (24, 33); // gas / nuke
    pub const ROCKET: (i32, i32) = (18, 5);
    pub const FRAGMENT: (i32, i32) = (6, 6);
    pub const GRENADE: (i32, i32) = (8, 8);
    pub const CRATE: (i32, i32) = (17, 20);
    pub const PARACHUTE: (i32, i32) = (52, 41);
    pub const FIRE_PATCH: (i32, i32) = (21, 21);
    pub const GAS_CLOUD: (i32, i32) = (27, 41);
}
