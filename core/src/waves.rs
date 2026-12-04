//! Wave system — exact port of `d/buz.java` (with its `XorShiftRandom` stream).
//!
//! The wave budget algorithm (the heart of difficulty progression):
//! budget = `(int)pow(wave, 1.12)`; the budget is split into groups
//! (`A = rnd(budget)+1` planes of `B = rnd(budget)+1` each, retried while
//! `A*B > budget`), every group picks one plane type and spends leftover
//! budget on upgrade stars, and the remainder recurses until zero.

use crate::rng::GameRng;

/// Plane archetypes — the budget roll table (`bvn,bwe,bvs,bws,bvp,bwi`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlaneKind {
    /// roll 0 — `bomberplane.png`, drops plain bombs (`bvn`).
    Bomber,
    /// roll 1 — `napalmbomber.png`, drops napalm bombs (`bwe`).
    NapalmBomber,
    /// roll 2 — `clusterbomber.png`, drops cluster bombs (`bvs`).
    ClusterBomber,
    /// roll 3 — `rocketchopper1-4.png`, hovers and fires rockets (`bws`).
    RocketChopper,
    /// roll 4 — `bulletchopper1-4.png`, hovers and fires bullets (`bvp`).
    BulletChopper,
    /// roll 5 — `paradropper.png`, drops bomb-carrier paratroopers (`bwi`).
    Paradropper,
    /// supply plane (`bxa`) — spawned outside the roll table, every 4th wave.
    Supply,
}

impl PlaneKind {
    /// Sprite height in unscaled source pixels (used for the spawn band):
    /// bombers/napalm/cluster share `bomberplane.png` (112x29) via `bxi.c()`,
    /// which is the bitmap the band height actually reads.
    pub fn band_bitmap_height() -> i32 {
        29
    }
}

/// Per-plane upgrade stars bought from the wave budget (`bvk.a/b/a(boolean)`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UpgradeStars {
    /// flak 0..2: deflects bullets for `215 - 2^flak*35` frames.
    pub flak: i32,
    /// firerate 0..3: drop/fire interval `base / 2^level`.
    pub firerate: i32,
    /// fast: speed x1.6, bought once.
    pub fast: bool,
}

/// One spawn decision the simulation executes (app maps sprites/sounds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaneSpawn {
    pub kind: PlaneKind,
    pub x: i32,
    pub y: i32,
    pub stars: UpgradeStars,
    /// `true` when this is a supply plane carrying a crate.
    pub supply: bool,
}

/// Wave plan result: what `buz.b()` produced for one wave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WavePlan {
    pub wave: i32,
    pub budget: i32,
    pub planes: Vec<PlaneSpawn>,
    /// Bonus-wave bombs (`bwf` nuke / `bvw` gas) spawned from y = -25.
    pub bonus_bombs: Vec<(i32, i32, bool)>, // (x, y, is_nuke)
    pub bonus_text: bool,
    pub next_bonus_target: Option<i32>,
    /// Bonus announcement is still on screen: the caller must not treat this
    /// empty plan as a normal wave start (v1.1 fix for repeated "Wave N").
    pub waiting: bool,
}

/// `(int)pow(wave, 1.12)` — `buz.d()`: `a((int) Math.pow(this.e.a(), 1.12d))`.
pub fn wave_budget(wave: i32) -> i32 {
    (wave as f64).powf(1.12) as i32
}

/// Base drop interval per kind in frames (`bwl.c(160)` etc.):
/// transports 160, cluster x1.3 = 208, paradropper x2.35 = 376,
/// choppers: rocket 16, bullet 8 (halved per firerate star).
pub fn base_drop_interval(kind: PlaneKind) -> i32 {
    match kind {
        PlaneKind::Bomber | PlaneKind::NapalmBomber | PlaneKind::Supply => 160,
        PlaneKind::ClusterBomber => 208,
        PlaneKind::Paradropper => 376,
        PlaneKind::RocketChopper => 16,
        PlaneKind::BulletChopper => 8,
    }
}

/// Base speed multiplier per kind in ratio units (`buz` spawn + classes):
/// transport `e()*(rnd(15)+20)`, cluster/napalm same transport speed,
/// rocket chopper `e()*(rnd(12)+25)`, bullet chopper `e()*(rnd(10)+33)`,
/// paradropper transport speed, supply `e()*14`.
/// The `rnd()` part is rolled at spawn by the caller; this returns (min, max+1).
pub fn speed_roll_range(kind: PlaneKind) -> (i32, i32) {
    match kind {
        PlaneKind::RocketChopper => (25, 37), // rnd(12)+25
        PlaneKind::BulletChopper => (33, 43), // rnd(10)+33
        PlaneKind::Supply => (14, 15),        // 14 fixed
        _ => (20, 35),                        // rnd(15)+20
    }
}

/// Plane type roll — `buz.a(int,int)`: `rnd(7)`, roll 6 becomes 50% bomber
/// (roll 0) or a re-roll of `rnd(6)`.
pub fn pick_plane_type(rng: &mut GameRng) -> PlaneKind {
    let roll = rng.next_int_bounded(7);
    let t = if roll != 6 {
        roll
    } else if rng.next_bool() {
        0
    } else {
        rng.next_int_bounded(6)
    };
    match t {
        0 => PlaneKind::Bomber,
        1 => PlaneKind::NapalmBomber,
        2 => PlaneKind::ClusterBomber,
        3 => PlaneKind::RocketChopper,
        4 => PlaneKind::BulletChopper,
        5 => PlaneKind::Paradropper,
        _ => unreachable!("rnd(6) re-roll is always 0..5"),
    }
}

/// `buz.a(int,int)` — spawn one group of `group_size` planes of one type and
/// buy upgrade stars from the remaining budget. Returns the remaining budget.
///
/// Upgrade loop (exact): while `remaining >= group_size` and `rnd(10) < wave`:
/// break after 10 rolls or when `rnd(10)+1 < rollCount`; then `rnd(5)`:
/// `<=1 && flak<2` → flak++, `<=3 && firerate<3` → firerate++, `==4 && !fast`
/// → fast; each purchase costs `group_size`, and a combined 4 or 6 stars costs
/// one extra `group_size`.
pub fn spawn_group(
    rng: &mut GameRng,
    remaining: i32,
    group_size: i32,
    wave: i32,
    stars: &mut UpgradeStars,
    kind: &mut PlaneKind,
) -> i32 {
    let mut remaining = remaining;
    *kind = pick_plane_type(rng);

    let mut rolls = 0;
    while remaining >= group_size && rng.next_int_bounded(10) < wave {
        let roll_count = rolls + 1;
        if rolls >= 10 || rng.next_int_bounded(10) + 1 < roll_count {
            break;
        }
        let r = rng.next_int_bounded(5);
        if r <= 1 && stars.flak < 2 {
            stars.flak += 1;
            remaining = remaining.wrapping_sub(group_size);
        } else if r <= 3 && stars.firerate < 3 {
            stars.firerate += 1;
            remaining = remaining.wrapping_sub(group_size);
        } else if r == 4 && !stars.fast {
            remaining = remaining.wrapping_sub(group_size);
            stars.fast = true;
        }
        let total = stars.flak + stars.firerate + i32::from(stars.fast);
        if total == 4 || total == 6 {
            remaining = remaining.wrapping_sub(group_size);
        }
        rolls += 1;
    }
    remaining
}

/// Flak bullet-deflect cooldown in frames — `bvk.m()`:
/// `(int)(215.0 - (Math.pow(2.0, flak) * 35.0))` → 145 at flak 1, 75 at flak 2.
pub fn flak_cooldown_frames(flak_level: i32) -> i32 {
    (215.0 - 2f64.powi(flak_level) * 35.0) as i32
}

/// Drop interval for a plane with a firerate star level:
/// `bvz.b(int)` halves the base interval per level (`c(l()/2)` each time);
/// `bvk.b(int)` sets `base / 2^level` — equivalent for these values.
pub fn drop_interval(base: i32, firerate: i32) -> i32 {
    let mut interval = base;
    for _ in 0..firerate {
        interval /= 2;
    }
    interval
}

/// Off-screen spawn x — `buz.g()`: `wave*50+600` beyond the edge plus
/// `100*d()` margin, random side. Java semantics: int arithmetic wraps
/// (`width - rnd` wraps before the float promotion) and the `(int)` cast
/// clamps; real waves (<= ~30) never wrap the span.
pub fn spawn_x(rng: &mut GameRng, wave: i32, width: i32, scale: f32) -> i32 {
    let span = wave.wrapping_mul(50).wrapping_add(600);
    let margin = scale * 100.0;
    if rng.next_bool() {
        // Java: (int)((rnd - (fD * 100.0f)) - span) — int promotes to float.
        (rng.next_int_bounded(span) as f32 - margin - span as f32) as i32
    } else {
        // Java: (int)(((width - rnd) + (fD * 100.0f)) + span) — the int
        // subtraction wraps before the float promotion.
        (width.wrapping_sub(rng.next_int_bounded(span)) as f32 + margin + span as f32) as i32
    }
}

/// Spawn y band — `buz.a(int,int,int,boolean)`:
/// `band = max(screen_h/2 - planeH, terrain_top - 2*planeH) - ad_banner`,
/// clamped to >= 3, where `planeH = 29*d()` (bomberplane bitmap height).
/// Returns `(transport_y, chopper_y, paradropper_y)`.
pub fn spawn_ys(
    rng: &mut GameRng,
    screen_height: i32,
    terrain_top: i32,
    ad_banner: i32,
    scale: f32,
) -> (i32, i32, i32) {
    let plane_h = (PlaneKind::band_bitmap_height() as f32 * scale) as i32;
    let band = {
        let top = (screen_height / 2 - plane_h).max(terrain_top - plane_h * 2);
        (top - ad_banner).max(3)
    };
    let transport_y = rng.next_int_bounded(band) + ad_banner;
    let half = band / 2;
    let chopper_y = rng.next_int_bounded(half) + half + ad_banner;
    let para_y = rng.next_int_bounded(band / 3) + ad_banner;
    (transport_y, chopper_y, para_y)
}

/// Wave planner — one instance lives in `GameState` and mirrors `buz`.
#[derive(Debug)]
pub struct WavePlanner {
    /// Obfuscated counter `bzy` — plain integer in the rebuild (the original
    /// stores it as `(b-d)/c` against memory scans; behavior is identical).
    pub wave: i32,
    /// Next bonus wave (`buz.g`, starts at 6).
    pub bonus_target: i32,
    /// Bonus bombs per bonus wave (`buz.f`, starts at 1; Easy caps at 3).
    pub bonus_bomb_count: i32,
    /// Bonus text is showing (`buz.i`).
    pub bonus_text_alive_ticks: i32,
    pub bonus_active: bool,
    /// Planes spawned/destroyed counters (`Game.D/E`) for wave completion.
    pub planes_spawned: i64,
    pub planes_destroyed: i64,
}

impl WavePlanner {
    pub fn new() -> Self {
        Self {
            wave: 0,
            bonus_target: 6,
            bonus_bomb_count: 1,
            bonus_text_alive_ticks: 0,
            bonus_active: false,
            planes_spawned: 0,
            planes_destroyed: 0,
        }
    }

    /// `buz.c()` wave completion precondition — all aircraft resolved.
    pub fn planes_resolved(&self) -> bool {
        self.planes_spawned - self.planes_destroyed == 0
    }

    /// `buz.b()` — advance to the next wave (or run the bonus wave stages).
    /// `screen` is (width, height); `terrain_top` = highest solid row.
    #[allow(clippy::too_many_arguments)]
    pub fn next(
        &mut self,
        wave_rng: &mut GameRng,
        world_rng: &mut GameRng,
        width: i32,
        height: i32,
        terrain_top: i32,
        scale: f32,
        easy: bool,
    ) -> WavePlan {
        let mut plan = WavePlan {
            wave: self.wave,
            ..Default::default()
        };
        if self.wave == self.bonus_target {
            if !self.bonus_active {
                // First call on a bonus wave: show the 100-frame announcement.
                self.bonus_active = true;
                self.bonus_text_alive_ticks = 100;
                plan.bonus_text = true;
                return plan;
            }
            if self.bonus_text_alive_ticks > 0 {
                // Announcement still on screen (bwa lifetime): wait without
                // re-emitting a WaveStart for the same wave.
                plan.waiting = true;
                return plan;
            }
            // Text expired: drop the bonus bombs, schedule the next bonus wave.
            let n = self.bonus_bomb_count;
            for i in 0..n {
                let x = world_rng.next_int_bounded(width);
                let y = if i == 0 {
                    -25
                } else {
                    -world_rng.next_int_bounded(300)
                };
                // `bvh.a(5) <= 1` → 40% nuke (`bwf`), 60% gas (`bvw`).
                let is_nuke = world_rng.next_int_bounded(5) <= 1;
                plan.bonus_bombs.push((x, y, is_nuke));
            }
            self.bonus_target += wave_rng.next_int_bounded(4) + 3;
            self.bonus_bomb_count = if easy {
                (self.bonus_bomb_count + 1).min(3)
            } else {
                self.bonus_bomb_count + 1
            };
            self.bonus_active = false;
            plan.next_bonus_target = Some(self.bonus_target);
            return plan;
        }

        // Normal wave: bump the counter and spend the budget.
        self.wave += 1;
        plan.wave = self.wave;
        let budget = wave_budget(self.wave);
        plan.budget = budget;
        self.spend_budget(
            wave_rng,
            world_rng,
            budget,
            self.wave,
            width,
            height,
            terrain_top,
            scale,
            &mut plan,
        );
        plan
    }

    /// `buz.a(int)` — recursive budget spending.
    #[allow(clippy::too_many_arguments)]
    fn spend_budget(
        &mut self,
        wave_rng: &mut GameRng,
        world_rng: &mut GameRng,
        budget: i32,
        wave: i32,
        width: i32,
        height: i32,
        terrain_top: i32,
        scale: f32,
        plan: &mut WavePlan,
    ) {
        if budget <= 0 {
            return;
        }
        // Group loop with the original's 1e6-retry safeguard.
        let mut retries = 0;
        let (group_count, group_size) = loop {
            let a = wave_rng.next_int_bounded(budget) + 1;
            let mut b = wave_rng.next_int_bounded(budget) + 1;
            retries += 1;
            if retries == 1_000_000 {
                b = budget / a;
            }
            if a * b <= budget {
                break (a, b);
            }
        };
        let mut remaining = budget - group_count * group_size;
        for _ in 0..group_count {
            let mut stars = UpgradeStars::default();
            let mut kind = PlaneKind::Bomber;
            remaining = spawn_group(wave_rng, remaining, group_size, wave, &mut stars, &mut kind);
            self.spawn_planes(
                world_rng,
                kind,
                group_size,
                stars,
                wave,
                width,
                height,
                terrain_top,
                scale,
                plan,
            );
        }
        self.spend_budget(
            wave_rng,
            world_rng,
            remaining,
            wave,
            width,
            height,
            terrain_top,
            scale,
            plan,
        );
    }

    /// `buz.a(int,int,int,boolean)` + `buz.g()` — place one batch of planes.
    #[allow(clippy::too_many_arguments)]
    fn spawn_planes(
        &mut self,
        rng: &mut GameRng,
        kind: PlaneKind,
        count: i32,
        stars: UpgradeStars,
        wave: i32,
        width: i32,
        height: i32,
        terrain_top: i32,
        scale: f32,
        plan: &mut WavePlan,
    ) {
        let (transport_y, chopper_y, para_y) = spawn_ys(rng, height, terrain_top, 0, scale);
        for _ in 0..count {
            let x = spawn_x(rng, wave, width, scale);
            let y = match kind {
                PlaneKind::RocketChopper | PlaneKind::BulletChopper => chopper_y,
                PlaneKind::Paradropper => para_y,
                _ => transport_y,
            };
            plan.planes.push(PlaneSpawn {
                kind,
                x,
                y,
                stars,
                supply: false,
            });
            self.planes_spawned += 1;
        }
    }

    /// `buz.h()` — the every-4th-wave supply plane at the very top.
    pub fn spawn_supply_plane(
        &mut self,
        rng: &mut GameRng,
        wave: i32,
        width: i32,
        height: i32,
        terrain_top: i32,
        scale: f32,
    ) -> PlaneSpawn {
        let _ = spawn_ys(rng, height, terrain_top, 0, scale);
        let x = spawn_x(rng, wave, width, scale);
        self.planes_spawned += 1;
        PlaneSpawn {
            kind: PlaneKind::Supply,
            x,
            // `buz.h()`: y = ad height + 1 (ads removed → 1).
            y: 1,
            stars: UpgradeStars::default(),
            supply: true,
        }
    }

    /// Every `buz.b()` that lands on a normal wave also spawns a supply plane
    /// when `wave % 4 == 0` (`buv.a` debug flag is always false).
    pub fn wants_supply_plane(&self) -> bool {
        self.wave % 4 == 0
    }
}

impl Default for WavePlanner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_formula() {
        assert_eq!(wave_budget(1), 1);
        assert_eq!(wave_budget(2), 2);
        // 5^1.12 = e^(1.12*ln 5) = 6.068 -> 6
        assert_eq!(wave_budget(5), 6);
        assert_eq!(wave_budget(10), 13); // 10^1.12 = 13.18
        assert_eq!(wave_budget(0), 0);
    }

    #[test]
    fn flak_cooldown() {
        assert_eq!(flak_cooldown_frames(0), 180);
        assert_eq!(flak_cooldown_frames(1), 145);
        assert_eq!(flak_cooldown_frames(2), 75);
    }

    #[test]
    fn spawn_x_offscreen() {
        let mut rng = GameRng::new(42);
        for _ in 0..100 {
            let x = spawn_x(&mut rng, 3, 800, 1.0);
            assert!(!(0..=800).contains(&x), "x={x} must be off-screen");
        }
    }

    #[test]
    fn group_spawning_consumes_budget() {
        let mut wave_rng = GameRng::new(31337);
        let mut world_rng = GameRng::new(777);
        let mut planner = WavePlanner::new();
        let plan = planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
        assert_eq!(plan.wave, 1);
        assert_eq!(plan.budget, 1);
        assert_eq!(plan.planes.len(), 1); // budget 1: one group of one plane
                                          // Wave 2: budget (int)2^1.12 = 2
        let plan = planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
        assert_eq!(plan.wave, 2);
        assert_eq!(plan.budget, 2);
        assert!(!plan.planes.is_empty());
    }

    #[test]
    fn bonus_wave_schedule() {
        let mut wave_rng = GameRng::new(11);
        let mut world_rng = GameRng::new(12);
        let mut planner = WavePlanner::new();
        // Advance to wave 6.
        for _ in 0..6 {
            planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
        }
        assert_eq!(planner.wave, 6);
        assert_eq!(planner.bonus_target, 6);
        // First next() on bonus wave: announcement only.
        let plan = planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
        assert!(plan.bonus_text);
        assert!(plan.bonus_bombs.is_empty());
        assert_eq!(planner.wave, 6);
        // Announcement alive: no bombs yet.
        let plan = planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
        assert!(plan.bonus_bombs.is_empty());
        // Text expired: bombs spawn (bonus count starts at 1).
        planner.bonus_text_alive_ticks = 0;
        let plan = planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
        assert_eq!(plan.bonus_bombs.len(), 1);
        let (x, y, _) = plan.bonus_bombs[0];
        assert_eq!(y, -25);
        assert!((0..480).contains(&x));
        assert!(planner.bonus_target > 6);
        assert_eq!(planner.bonus_bomb_count, 2); // grew by one
                                                 // Next call advances to wave 7 normally.
        let plan = planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
        assert_eq!(plan.wave, 7);
    }

    #[test]
    fn easy_caps_bonus_bombs_at_three() {
        let mut planner = WavePlanner::new();
        planner.bonus_bomb_count = 3;
        planner.bonus_target = 99;
        planner.wave = 98;
        let mut wave_rng = GameRng::new(1);
        let mut world_rng = GameRng::new(2);
        planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, true);
        assert_eq!(planner.bonus_bomb_count, 3, "Easy caps at 3");
    }

    #[test]
    fn supply_plane_every_fourth_wave() {
        let mut planner = WavePlanner::new();
        planner.wave = 4;
        assert!(planner.wants_supply_plane());
        planner.wave = 5;
        assert!(!planner.wants_supply_plane());
    }
}
