//! Combat rules: gun damage/lives, flak, upgrade losses on respawn, pilot
//! capture, EMP, armor piercing, gas poison.

use crate::rng::GameRng;

pub use crate::waves::flak_cooldown_frames as flak_cooldown;

/// Gun/ground-unit hit points (`bwt.i = 80`) and regen (`+1 hp/frame`).
pub const HP: i32 = 80;
/// Enhanced aircraft durability: every aircraft survives two hits and falls on
/// the third (explicit v1.1 request). Flak deflection still blocks a hit.
pub const PLANE_HIT_POINTS: i32 = 3;
/// White hit-flash duration in simulation ticks (~160 ms at 25 Hz).
pub const PLANE_HIT_FLASH_TICKS: i32 = 4;
/// Starting gun lives. The original shipped 3; Loyal Defender starts with 5
/// (explicit design request) so a run is fairer on phones.
pub const START_LIVES: i32 = 5;
/// Player hit points: it takes three enemy bullet hits to destroy the gun.
/// (Legacy `ROCKET_COOLDOWN_TICKS` is kept for the rocket-launcher internals
/// but no longer gates firing — every press fires.)
pub const PLAYER_HIT_POINTS: i32 = 3;
/// Protection-aura gift duration: 30 s at 25 Hz.
pub const AURA_TICKS: i32 = 30 * 25;
/// Helper-bot gift: reachable service time (60 s) and rocket interval (90 t).
pub const HELPER_LIFETIME_TICKS: i32 = 60 * 25;
pub const HELPER_FIRE_INTERVAL: i32 = 90;
/// Helper bot walk speed (× scale per tick), a bit slower than the gun.
pub const HELPER_SPEED: f32 = 1.8;
/// Player-rocket cooldown ms (`RocketLauncher.e()`: `c + 200 < now`) → 5 ticks.
pub const ROCKET_COOLDOWN_TICKS: i32 = 5;
/// Unrestricted firing: every press launches one rocket immediately, then the
/// rest of the wave-scaled volley follows two ticks apart.
pub const VOLLEY_GAP_TICKS: i32 = 2;
/// Safety cap for stacked volleys (rapid tapping).
pub const VOLLEY_MAX_PENDING: i32 = 24;
/// Auto-flak: the gun automatically fires tracer bullets at paratroopers —
/// airborne or already landed. 10 ticks ≈ 400 ms per shot.
pub const AUTO_FIRE_INTERVAL: i32 = 10;
/// Auto-flak bullet speed (px/frame before scale).
pub const AUTO_BULLET_SPEED: f32 = 14.0;
/// Auto-flak bullet explosion radius.
pub const AUTO_BULLET_RADIUS: f32 = 3.0;
/// Auto-flak damage per bullet (units have 80 hp; three hits kill).
pub const AUTO_BULLET_DAMAGE: i32 = 34;
/// Dud bomb fuse → 75 ticks (3 s) at 25 Hz. Ground truth `bvm.e()`
/// (d/bvm.java:97-109): the countdown value is `2 - elapsed_seconds` and the
/// bomb explodes when it reaches **−1**, i.e. 3 s after the fuse starts
/// (displayed digits 2, 1, 0 — the spec's "2 s fuse" misread the display).
pub const DUD_FUSE_TICKS: i32 = 75;
/// Grenade fuse (`bvy`: 5000 ms wall-clock) → 125 ticks at 25 Hz.
pub const GRENADE_FUSE_TICKS: i32 = 125;
/// Parachute freefall death threshold (`bvu.d()` case 0: counter > 9.5).
pub const FREEFALL_DEATH_FRAMES: f32 = 9.5;
/// Drowning sink frames (`bwt.L()`): 60.
pub const DROWN_FRAMES: i32 = 60;
/// Death animation frames (`bwt.M()`): 30.
pub const DEATH_ANIM_FRAMES: i32 = 30;
/// Wave-complete / game-over delay (`GameStateController.w()`): 40 frames.
pub const STATE_DELAY_FRAMES: i32 = 40;
/// Bomb crater/kill radius: `bvm.a = (int)(d() * 25)`.
pub const BOMB_RADIUS: f32 = 25.0;
/// Player-rocket explosion radius: `bwq.c() = (int)(d() * 10)`.
pub const PLAYER_ROCKET_RADIUS: f32 = 10.0;
/// Grenade blast radius: `bvy.g = (int)(d() * 45)`.
pub const GRENADE_RADIUS: f32 = 45.0;
/// Nuke crater radius: `bwg.l = (int)(d() * 75)`.
pub const NUKE_RADIUS: f32 = 75.0;
/// Fire patch size: `bwc` 21·d() × 21·d().
pub const FIRE_PATCH_SIZE: f32 = 21.0;
/// Gas cloud size: `bvx` 27·d() × 41·d().
pub const GAS_CLOUD_SIZE: (f32, f32) = (27.0, 41.0);
/// Fragment (cluster) explosion radius: `bvv.e = (int)(d() * 20)`.
pub const FRAGMENT_RADIUS: f32 = 20.0;
/// Gun dig radius (`bwm.o = (int)(d() * 5)`), path step `4·d()`.
pub const DIG_RADIUS: f32 = 5.0;
pub const DIG_PATH_STEP: f32 = 4.0;
/// Surface-search depth for walking = house sprite height / 2 (`bwh.a`).
pub const SURFACE_SEARCH_DEPTH: i32 = crate::terrain::HOUSE_H / 2;
/// Walk speed multiplier. The original used ±1.2; the enhanced profile uses
/// ±2.6 (≈2.2× faster) with smooth acceleration so the gun can dodge
/// paratroopers instead of being caught flat-footed.
pub const WALK_SPEED: f32 = 3.0;
/// Walk acceleration / braking per tick (smooth start and stop).
pub const WALK_ACCEL: f32 = 0.55;
/// Horizontal air control while jumping (fraction of walk speed).
pub const AIR_CONTROL: f32 = 0.55;
/// Jump gravity. The original used 0.2/0.1 (very floaty); v1.1 raises it so
/// take-off and landing feel immediate instead of balloon-like.
pub const JUMP_GRAVITY_FREE: f32 = 0.34;
pub const JUMP_GRAVITY_BLOCKED: f32 = 0.22;
/// Max fall speed (original capped at 2).
pub const MAX_FALL_SPEED: f32 = 3.2;
/// v1.1 impulse boost applied to the original `bwm.a()` jump vector. Higher
/// take-off speed + stronger gravity = a snappier, more responsive jump with
/// roughly the same clearable height.
pub const JUMP_IMPULSE_MULT: f32 = 1.30;
/// Crashing planes dive instead of flipping: the nose tilts toward the ground
/// up to this angle (radians ≈ 32°) while the descent accelerates smoothly.
pub const CRASH_TILT_MAX: f32 = 0.56;
pub const CRASH_TILT_STEP: f32 = 0.035;
pub const CRASH_FALL_START: f32 = 0.45;
pub const CRASH_FALL_ACCEL: f32 = 0.055;
pub const CRASH_FALL_MAX: f32 = 3.4;
/// Paradropper carrier split (`bwi.m()`: `rnd(4) == 0` → gas carrier).
pub const GAS_CARRIER_DIVISOR: i32 = 4;
/// Gas-carrier 1/80 blood-particle chance per frame (`bwb.h()`).
pub const GAS_CARRIER_BLOOD_DIVISOR: i32 = 80;
/// Paragunner fire chance per frame (`bwk.c()`: `rnd(200) == 0`).
pub const PARAGUNNER_FIRE_DIVISOR: i32 = 200;
/// Pilot drift re-roll interval (`bvu.a()`: `rnd(150) == 0`).
pub const DRIFT_REROLL_DIVISOR: i32 = 150;

/// Which upgrade the gun lost on respawn (`bwm.P()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpgradeLoss {
    /// No upgrade lost (nothing to lose).
    None,
    /// Multi-Jump Boots lost (`c = 2`).
    Boots,
    /// Armor Piercing Rockets lost (`f = false`).
    Armor,
    /// One extra rocket lost (`b--`).
    Rocket,
}

/// `bwm.P()` — exact respawn-loss roll. At most ONE upgrade is lost:
/// per iteration: 1/3 lose boots (if owned), else 1/2 lose armor (if owned),
/// else lose 1 rocket (if more than one); loops up to 100 times when nothing
/// can be lost (consuming RNG, like the original).
pub fn upgrade_loss(rng: &mut GameRng, has_boots: bool, armored: bool, ammo: i32) -> UpgradeLoss {
    for _ in 0..100 {
        if rng.next_int_bounded(3) == 0 && has_boots {
            return UpgradeLoss::Boots;
        }
        if rng.next_int_bounded(2) == 0 && armored {
            return UpgradeLoss::Armor;
        }
        if ammo > 1 {
            return UpgradeLoss::Rocket;
        }
    }
    UpgradeLoss::None
}

/// Pilot capture / gas-carrier touch resolution (`bvu.a(bwt)` overrides).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitTouch {
    /// Pilot captured: `game.h()` → +1 life, respawn gun if dead.
    Capture,
    /// Gas carrier: gun dies instantly (`bwb.a(bwt)` → `bwtVar.g()`).
    KillGun,
    /// Dud carrier: harmless (`bwk.a(bwt)` empty).
    Harmless,
}

pub fn unit_touch(kind: crate::entities::UnitKind) -> UnitTouch {
    match kind {
        crate::entities::UnitKind::Pilot => UnitTouch::Capture,
        crate::entities::UnitKind::GasCarrier => UnitTouch::KillGun,
        crate::entities::UnitKind::DudCarrier => UnitTouch::Harmless,
    }
}

/// Radius kill check — `Game.a(x, y, radius)`: ground units whose *center* is
/// within `radius` of `(x, y)` die (`(dx² + dy²) < radius²`).
pub fn within_radius(cx: f32, cy: f32, x: f32, y: f32, radius: f32) -> bool {
    let dx = cx - x;
    let dy = cy - y;
    dx * dx + dy * dy < radius * radius
}

/// Paradropper payload roll (`bwi.m()`): 1/4 gas carrier, else dud carrier.
pub fn paradropper_payload(rng: &mut GameRng) -> crate::entities::UnitKind {
    if rng.next_int_bounded(GAS_CARRIER_DIVISOR) == 0 {
        crate::entities::UnitKind::GasCarrier
    } else {
        crate::entities::UnitKind::DudCarrier
    }
}

/// Paragunner action (`bwk.c()`, d/bwk.java:29-41): 1/200 per frame, then
/// 1/2 grenade else rocket (`bvh.a(2) == 0` → grenade). The original has **no
/// distance gate**: `Game.b(bwh)` (Game.java:278-292) returns the nearest gun
/// by |Δx| alone, so the spec's "when the gun is near" is a misnomer. Note the
/// original checks the gun *between* the two rolls (a missing gun returns
/// before the grenade roll); `GameState::paragunner_fire` preserves that
/// ordering, this helper is the combined decision for direct callers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParagunnerAction {
    None,
    Grenade,
    Rocket,
}

pub fn paragunner_action(rng: &mut GameRng) -> ParagunnerAction {
    if rng.next_int_bounded(PARAGUNNER_FIRE_DIVISOR) != 0 {
        return ParagunnerAction::None;
    }
    if rng.next_int_bounded(2) == 0 {
        ParagunnerAction::Grenade
    } else {
        ParagunnerAction::Rocket
    }
}

/// Rockets launched per trigger press for `wave`:
/// waves 1–5 → 1, 6–10 → 2, 11–15 → 3, then +1 every 10 waves
/// (16–25 → 4, 26–35 → 5, …).
pub fn volley_count(wave: i32) -> i32 {
    if wave <= 0 {
        return 1;
    }
    if wave <= 15 {
        (wave + 4) / 5
    } else {
        3 + (wave - 15 + 9) / 10
    }
}

/// Supply crate type roll — Loyal Defender gift set:
/// 50 % Protection Aura, 50 % Helper Bot.
pub fn roll_crate_kind(rng: &mut GameRng) -> crate::entities::CrateKind {
    if rng.next_int_bounded(2) == 0 {
        crate::entities::CrateKind::ProtectionAura
    } else {
        crate::entities::CrateKind::HelperBot
    }
}

/// Nuke air-burst resolution (`bwf.a()`, d/bwf.java:30-40): `bvh.a(1) == 0`
/// is *always* true (`nextInt(1)`), so a shot-down nuke ALWAYS disarms
/// ("Disarmed! Get the warhead!") — the spec's 50% guess was wrong; recorded
/// as a resolved [VERIFY] gap against the decompiled ground truth.
pub const NUKE_ALWAYS_DISARMS: bool = true;

/// `bvk.a(bwq)` — bullet hit resolution for a non-crashing plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulletHit {
    /// Flak plane deflected the bullet (`m != 0 && h == 0`): bullet explodes on
    /// the hull, flak cooldown restarts.
    Deflect,
    /// `rnd(crashOnHitProbability) == 0` → catch fire and crash (`c()`).
    CatchFire,
    /// Otherwise immediate fireball (`c_()`).
    Fireball,
}

pub fn bullet_hit(rng: &mut GameRng, flak_level: i32, flak_cooldown_left: i32) -> BulletHit {
    if flak_level != 0 && flak_cooldown_left == 0 {
        BulletHit::Deflect
    } else if rng.next_int_bounded(8) == 0 {
        BulletHit::CatchFire
    } else {
        BulletHit::Fireball
    }
}

/// Crash ending (`bvk.g()`): `rnd(3) == 0` → mid-air fireball, else terrain
/// crater + crashland.
pub fn crash_ends_in_fireball(rng: &mut GameRng) -> bool {
    rng.next_int_bounded(3) == 0
}

/// `bvk.c()` — crash start parameters: drift roll (`rnd(5)` → case 0 −0.01,
/// case 1 +0.01, else 0), spin growth `(rnd(3)+1)/10 + 1` → 1.1..1.3.
pub fn roll_crash_params(rng: &mut GameRng) -> (f32, f32) {
    let drift = match rng.next_int_bounded(5) {
        0 => -0.01,
        1 => 0.01,
        _ => 0.0,
    };
    let grow = ((rng.next_int_bounded(3) + 1) as f32 / 10.0) + 1.0;
    (drift, grow)
}

/// Pilot eject roll (`bvk.c()`: `bvh.a(pilotEjectProbability) == 0 && !on_fire`).
/// Planes set on fire by bullets (`a()`) never eject pilots.
pub fn pilot_ejects(rng: &mut GameRng, on_fire: bool) -> bool {
    !on_fire && rng.next_int_bounded(4) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::UnitKind;

    #[test]
    fn upgrade_loss_priority() {
        let _rng = GameRng::new(2024);
        // With everything owned, exactly one loss happens; all three outcomes
        // are reachable across seeds.
        let mut saw = std::collections::HashSet::new();
        for seed in 1..200 {
            let mut r = GameRng::new(seed * 7919);
            let loss = upgrade_loss(&mut r, true, true, 2);
            saw.insert(loss);
        }
        assert!(saw.contains(&UpgradeLoss::Boots));
        assert!(saw.contains(&UpgradeLoss::Armor));
        assert!(saw.contains(&UpgradeLoss::Rocket));
        // Nothing owned → no loss.
        let mut r = GameRng::new(5);
        assert_eq!(upgrade_loss(&mut r, false, false, 1), UpgradeLoss::None);
    }

    #[test]
    fn touch_semantics() {
        assert_eq!(unit_touch(UnitKind::Pilot), UnitTouch::Capture);
        assert_eq!(unit_touch(UnitKind::GasCarrier), UnitTouch::KillGun);
        assert_eq!(unit_touch(UnitKind::DudCarrier), UnitTouch::Harmless);
    }

    #[test]
    fn radius_kill_matches_game_a() {
        assert!(within_radius(10.0, 10.0, 10.0, 10.0, 25.0));
        assert!(within_radius(10.0, 10.0, 30.0, 10.0, 25.0));
        assert!(!within_radius(10.0, 10.0, 40.0, 10.0, 25.0));
    }

    #[test]
    fn flak_reexport() {
        assert_eq!(flak_cooldown(2), 75);
    }

    #[test]
    fn bullet_hit_flak_deflects_first() {
        let mut rng = GameRng::new(1);
        assert_eq!(bullet_hit(&mut rng, 1, 0), BulletHit::Deflect);
        // Cooldown running → normal roll.
        let hit = bullet_hit(&mut rng, 1, 10);
        assert_ne!(hit, BulletHit::Deflect);
    }
}
