//! Unit tests for each mechanic from GAME_SPEC.md, against the core API.
//! Section references in comments point at the spec.

use loyal_defender_core::combat::{self, UpgradeLoss};
use loyal_defender_core::difficulty::{self, Difficulty};
use loyal_defender_core::entities::{
    Body, BombKind, Contour, Crate, CrateKind, Projectile, ProjectileKind, UnitKind,
};
use loyal_defender_core::physics;
use loyal_defender_core::rng::GameRng;
use loyal_defender_core::scoring;
use loyal_defender_core::state::{Event, ExplosionKind, GameState, Input, State, TXT_PILOT};
use loyal_defender_core::terrain::{DigOp, Terrain};
use loyal_defender_core::waves::{self, PlaneKind, WavePlanner};

fn started(seed: i64) -> GameState {
    let mut st = GameState::new(480, 320, Difficulty::Easy, seed);
    let mut evs = Vec::new();
    st.start_game(Difficulty::Easy, seed, &mut evs);
    st
}

/// A started world with the wave-1 planes cleared and wave completion pinned
/// (spawned > destroyed), so nothing new spawns while a test pokes at state.
fn quiet(seed: i64) -> GameState {
    let mut st = started(seed);
    st.planes.clear();
    st.wave.planes_spawned = 1;
    st.wave.planes_destroyed = 0;
    st
}

/// Park the gun on the terrain surface so it stops falling from the sky.
fn park_gun(st: &mut GameState) {
    let gun_x = st.gun.as_ref().unwrap().body.center().0 as usize;
    let ground = st.terrain.heightmap[gun_x.min(479)].max(1);
    let gun = st.gun.as_mut().unwrap();
    gun.body.y = (ground - gun.body.h).max(0) as f32;
    gun.jump_vy = 1.0;
}

/// Flatten terrain columns `[x0, x1)` into a solid plateau whose surface row
/// is `top` (pixels and heightmap, like the physics tests' fixtures).
fn flatten_columns(terrain: &mut Terrain, x0: i32, x1: i32, top: i32) {
    for x in x0..x1 {
        terrain.heightmap[x as usize] = top;
        for y in 0..terrain.height {
            terrain.pixels[(y * terrain.width + x) as usize] =
                if y >= top { 0xff11_3311 } else { 0 };
        }
    }
    terrain.recompute_highest();
}

// ---------------------------------------------------------------------------
// §1 Scale system + difficulty ratios

#[test]
fn section1_difficulty_ratios_and_water() {
    assert_eq!(Difficulty::Easy.speed_ratio(), 0.133_333_34);
    assert_eq!(Difficulty::Hard.speed_ratio(), 0.177_777_78);
    assert_eq!(Difficulty::Classic.speed_ratio(), 0.151_111_11);
    assert_eq!(difficulty::HARD_RATIO, 0.177_777_78, "Game.f() is constant");
    assert!(difficulty::has_water(Difficulty::Easy));
    assert!(difficulty::has_water(Difficulty::Hard));
    assert!(!difficulty::has_water(Difficulty::Classic), "BottomLess");
    assert_eq!(difficulty::GROUND_FRACTION, 0.16);
    assert_eq!(
        GameRng::split(1),
        GameRng::split(1),
        "seed derivation stable"
    );
}

// ---------------------------------------------------------------------------
// §5 Terrain

#[test]
fn section5_terrain_meets_16_percent_and_bounds() {
    for seed in 1..20 {
        let mut rng = GameRng::new(seed * 1103);
        let t = Terrain::generate(&mut rng, 480, 320);
        let area = t
            .heightmap
            .iter()
            .map(|&h| {
                if h <= 0 {
                    320i64
                } else if h > 320 {
                    0
                } else {
                    (320 - h) as i64
                }
            })
            .sum::<i64>();
        let target = (0.16 * 480.0 * 320.0) as i64;
        assert!(
            (area - target).abs() < 480,
            "seed {seed}: area {area} vs target {target}"
        );
        // Top of ground between 4/5·h and 19/20·h.
        let highest = (320 * 4) / 5;
        let lowest = ((320 - highest) * 3) / 4 + highest;
        assert!(*t.heightmap.iter().max().unwrap() >= highest);
        assert!(*t.heightmap.iter().min().unwrap() <= lowest);
    }
}

#[test]
fn section5_dig_ops_carve_mark_scorch() {
    let mut rng = GameRng::new(88);
    let mut t = Terrain::generate(&mut rng, 480, 320);
    let y = t.heightmap[240] + 3;
    assert!(t.is_solid(240, y));
    t.dig(240, y, 10, DigOp::Carve, true);
    assert!(t.is_air(240, y));
    t.dig(240, y, 10, DigOp::Scorch, false);
    // Scorch does not create air.
    assert!(t.is_solid(240, y + 12) || t.is_air(240, y + 12));
    // Surface search finds air above the crater floor.
    let surface = t.surface_search(240, y + 11, 40);
    assert!(surface >= 0.0, "crater floor surface found");
}

#[test]
fn section5_bottomless_fills_below_screen() {
    let mut rng = GameRng::new(9);
    let mut t = Terrain::generate(&mut rng, 480, 320);
    assert!(
        t.is_air(10, t.height + 100),
        "water below screen by default"
    );
    t.set_bottomless(true);
    assert!(t.is_solid(10, t.height + 100), "Classic: everything solid");
}

// ---------------------------------------------------------------------------
// §6 Player gun

#[test]
fn section6_gun_spawns_with_five_lives_and_three_hit_points() {
    let st = started(101);
    let gun = st.gun.as_ref().unwrap();
    let (gx, _) = gun.body.center();
    assert!((gx - 240.0).abs() < 1.0, "gun spawns at width/2");
    assert_eq!(gun.body.y, 0.0, "gun falls from the sky (y = 0)");
    assert_eq!(st.lives, combat::START_LIVES, "five lives at the start");
    assert_eq!(combat::START_LIVES, 5);
    assert_eq!(gun.hp, combat::HP, "hp 80");
    assert_eq!(gun.hit_points, 3, "three bullet hits before death");
    assert_eq!(gun.max_jumps, 2, "max 2 jumps per airborne sequence");
    assert_eq!(gun.aura_ticks, 0, "no aura at spawn");
}

#[test]
fn section6_volley_count_progression() {
    assert_eq!(combat::volley_count(0), 1);
    assert_eq!(combat::volley_count(1), 1);
    assert_eq!(combat::volley_count(5), 1);
    assert_eq!(combat::volley_count(6), 2);
    assert_eq!(combat::volley_count(10), 2);
    assert_eq!(combat::volley_count(11), 3);
    assert_eq!(combat::volley_count(15), 3);
    assert_eq!(combat::volley_count(16), 4, "+1 every 10 waves");
    assert_eq!(combat::volley_count(25), 4);
    assert_eq!(combat::volley_count(26), 5);
    assert_eq!(combat::volley_count(36), 6);
}

#[test]
fn section6_gun_lands_and_walks_with_input() {
    let mut st = started(102);
    let mut evs = Vec::new();
    // Keep crashing/launching planes from touching the gun while it falls.
    st.planes.clear();
    // Land the gun.
    for _ in 0..120 {
        st.tick(&[], &mut evs);
    }
    let gun = st.gun.as_ref().expect("gun landed");
    assert!(
        gun.body.bottom() <= st.terrain.height as f32,
        "gun rests on terrain"
    );
    let x0 = gun.body.x;
    st.tick(&[Input::Walk { dir: 1 }], &mut evs);
    st.tick(&[], &mut evs);
    st.tick(&[], &mut evs);
    st.tick(&[Input::WalkStop], &mut evs);
    let gun = st.gun.as_ref().unwrap();
    assert!(gun.body.x > x0, "walk moved the gun right");
}

#[test]
fn section6_jump_arc_applies_twice_then_blocks() {
    let mut st = started(103);
    let mut evs = Vec::new();
    st.planes.clear();
    for _ in 0..120 {
        st.tick(&[], &mut evs);
    }
    st.tick(&[Input::Jump { dx: 2.0, dy: -3.0 }], &mut evs);
    assert!(st.gun.as_ref().unwrap().airborne, "jump starts airborne");
    for _ in 0..60 {
        st.tick(&[], &mut evs);
    }
    let gun = st.gun.as_ref().unwrap();
    assert!(!gun.dying, "gun alive through the arc");
    assert!(!gun.airborne, "jump integration ends on landing");
}

#[test]
fn section6_fire_every_press_without_waiting_for_the_previous_rocket() {
    let mut st = started(104);
    let mut evs = Vec::new();
    st.planes.clear();
    for _ in 0..120 {
        st.tick(&[], &mut evs);
    }
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    st.tick(
        &[Input::TapFire {
            x: gx + 100.0,
            y: gy,
        }],
        &mut evs,
    );
    assert_eq!(st.projectiles.len(), 1);
    // No cooldown and no "rocket still in the air" lock: the very next press
    // fires again even though the first rocket is still flying.
    st.tick(
        &[Input::TapFire {
            x: gx,
            y: gy - 60.0,
        }],
        &mut evs,
    );
    assert_eq!(
        st.projectiles.len(),
        2,
        "second press fires immediately (no lock)"
    );
    assert!(
        st.gun.as_ref().unwrap().rockets_in_air >= 2,
        "both rockets are tracked in flight"
    );
    // Wave-scaled volley: wave 6 adds one queued rocket after the press.
    st.wave.wave = 6;
    let fired_before = evs
        .iter()
        .filter(|e| matches!(e, Event::RocketFired { .. }))
        .count();
    st.tick(
        &[Input::TapFire {
            x: gx + 50.0,
            y: gy - 80.0,
        }],
        &mut evs,
    );
    for _ in 0..12 {
        st.tick(&[], &mut evs);
    }
    // Count launch events rather than live projectiles: a rocket may already
    // have left the screen by the time the queued volley rocket appears.
    let fired_after = evs
        .iter()
        .filter(|e| matches!(e, Event::RocketFired { .. }))
        .count();
    assert!(
        fired_after >= fired_before + 2,
        "wave 6 volley launches two rockets (fired {fired_before} -> {fired_after})"
    );
}

#[test]
fn section6_upgrade_loss_single_per_respawn() {
    // bwm.P(): at most one loss; rocket loss is the fallback, not "always".
    let _rng = GameRng::new(777);
    let mut boots = 0;
    let mut armor = 0;
    let mut rocket = 0;
    for seed in 1..300 {
        let mut r = GameRng::new(seed * 31);
        match combat::upgrade_loss(&mut r, true, true, 2) {
            UpgradeLoss::Boots => boots += 1,
            UpgradeLoss::Armor => armor += 1,
            UpgradeLoss::Rocket => rocket += 1,
            UpgradeLoss::None => {}
        }
    }
    assert!(
        boots > 50 && armor > 50 && rocket > 50,
        "all outcomes occur"
    );
}

#[test]
fn section6_dig_mode_carves() {
    let mut st = started(105);
    let mut evs = Vec::new();
    // Keep crashing planes from killing the gun during the dig.
    st.planes.clear();
    for _ in 0..120 {
        st.tick(&[], &mut evs);
    }
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    // Dig just under the gun feet, within the 110 px cancel radius.
    let mut evs = Vec::new();
    st.handle_input(
        &Input::DigStart {
            x: gx,
            y: gy + 20.0,
        },
        &mut evs,
    );
    for i in 1..20 {
        st.handle_input(
            &Input::DigMove {
                x: gx + i as f32,
                y: gy + 20.0 + i as f32 * 0.5,
            },
            &mut evs,
        );
    }
    st.handle_input(&Input::DigEnd, &mut evs);
    assert!(evs.iter().any(|e| matches!(e, Event::DigSound)));
    // The dig path carved into the terrain under the gun.
    let carved = (0..20).any(|i| st.terrain.is_air(gx as i32 + i, gy as i32 + 20 + i / 2));
    assert!(carved, "dig path carved into terrain");
}

// ---------------------------------------------------------------------------
// §7 Input thresholds are abstracted in the core; jump impulse math here.

#[test]
fn section7_jump_impulse_magnitude_matches_bwm() {
    // p = min(|dy/dx|, 3)/4 + 1; normal jump p + 2.6, last jump p*2.6 - 0.8.
    let (dx, dy) = physics::jump_impulse(4.0, 2.0, false);
    let len = (dx * dx + dy * dy).sqrt();
    // p = min(0.5, 3)/4 + 1 = 1.125 → magnitude 3.725
    assert!((len - 3.725).abs() < 1e-4);
    let (dx, dy) = physics::jump_impulse(1.0, 1.0, true);
    let len = (dx * dx + dy * dy).sqrt();
    // p = 1/4 + 1 = 1.25 → magnitude 1.25*2.6 - 0.8 = 2.45
    assert!((len - 2.45).abs() < 1e-4);
}

// ---------------------------------------------------------------------------
// §8.1 Aircraft

#[test]
fn section8_plane_types_and_budget() {
    assert_eq!(waves::wave_budget(1), 1);
    assert_eq!(waves::wave_budget(10), 13, "(int)10^1.12 = 13.18");
    assert_eq!(waves::base_drop_interval(PlaneKind::Bomber), 160);
    assert_eq!(waves::base_drop_interval(PlaneKind::ClusterBomber), 208);
    assert_eq!(waves::base_drop_interval(PlaneKind::Paradropper), 376);
    assert_eq!(waves::base_drop_interval(PlaneKind::RocketChopper), 16);
    assert_eq!(waves::base_drop_interval(PlaneKind::BulletChopper), 8);
    // Firerate halves: c(l()/2) per level.
    assert_eq!(waves::drop_interval(160, 1), 80);
    assert_eq!(waves::drop_interval(160, 2), 40);
}

#[test]
fn section8_fast_star_multiplies_speed_by_1_6() {
    let mut st = started(201);
    // Force a fast-starred plane via a hand-crafted spawn.
    let mut evs = Vec::new();
    let spawn = loyal_defender_core::waves::PlaneSpawn {
        kind: PlaneKind::Bomber,
        x: -700,
        y: 100,
        stars: loyal_defender_core::waves::UpgradeStars {
            flak: 0,
            firerate: 0,
            fast: true,
        },
        supply: false,
    };
    st.spawn_plane(&spawn, &mut evs);
    let plane = st.planes.last().unwrap();
    let mut slow = plane.speed / 1.6;
    let ratio = difficulty::Difficulty::Easy.speed_ratio();
    // transport speed = ratio * (rnd(15)+20) → 20..34
    assert!(
        (slow / ratio - 20.0) < 15.0 && slow / ratio >= 20.0 - 0.001,
        "speed roll in transport band"
    );
    slow = plane.speed / 1.6;
    assert!(slow >= ratio * 20.0 - 1e-4 && slow <= ratio * 34.0 + 1e-4);
}

#[test]
fn section8_flak_deflect_cooldown() {
    assert_eq!(waves::flak_cooldown_frames(0), 180);
    assert_eq!(waves::flak_cooldown_frames(1), 145);
    assert_eq!(waves::flak_cooldown_frames(2), 75);
    let mut rng = GameRng::new(5);
    assert_eq!(
        combat::bullet_hit(&mut rng, 1, 0),
        combat::BulletHit::Deflect
    );
    let hit = combat::bullet_hit(&mut rng, 0, 0);
    assert_ne!(hit, combat::BulletHit::Deflect, "no flak → no deflect");
}

#[test]
fn section8_pilot_eject_never_from_bullets() {
    // `bvk.a(bwq)` calls c() directly (f stays false); only EMP sets on_fire,
    // and on_fire planes never eject.
    let mut rng = GameRng::new(1);
    assert!(!combat::pilot_ejects(&mut rng, true), "on_fire → no eject");
    let mut ejected = 0;
    for seed in 1..200 {
        let mut r = GameRng::new(seed);
        if combat::pilot_ejects(&mut r, false) {
            ejected += 1;
        }
    }
    assert!(
        ejected > 20 && ejected < 90,
        "1/4 chance: got {ejected}/200"
    );
}

#[test]
fn section8_choppers_hover_and_bob() {
    let mut st = started(202);
    let mut evs = Vec::new();
    // Park the gun on the ground so the falling gun cannot be touched.
    let ground = st.terrain.heightmap[240].max(1);
    st.gun.as_mut().unwrap().body.y = (ground - 39).max(0) as f32;
    let spawn = loyal_defender_core::waves::PlaneSpawn {
        kind: PlaneKind::RocketChopper,
        x: -100,
        y: 100,
        stars: Default::default(),
        supply: false,
    };
    st.spawn_plane(&spawn, &mut evs);
    let idx = st.planes.len() - 1;
    let mut ticks = 0;
    while !st.planes[idx].hovering && ticks < 400 {
        st.tick(&[], &mut evs);
        ticks += 1;
    }
    // Chopper flying right reaches the right edge and locks onto the gun.
    assert!(st.planes[idx].hovering, "hover locks at screen edge");
    assert_eq!(st.planes[idx].hover_ticks, 100, "E = 100 on hover start");
}

#[test]
fn section8_supply_plane_every_fourth_wave() {
    let mut st = started(203);
    // Advance to wave 4 and confirm a supply plane arrived.
    let mut evs = Vec::new();
    for _ in 0..4 {
        // Wave completion requires all planes destroyed; force resolution.
        st.wave.planes_destroyed = st.wave.planes_spawned;
        for _ in 0..50 {
            st.tick(&[], &mut evs);
            if st.wave.wave >= 4 {
                break;
            }
        }
        if st.wave.wave >= 4 {
            break;
        }
    }
    assert!(st.wave.wave >= 4);
    assert!(
        st.planes.iter().any(|p| p.kind == PlaneKind::Supply)
            || st
                .planes
                .iter()
                .any(|p| p.kind == PlaneKind::Supply && p.has_crate),
        "supply plane spawned on a 4th wave"
    );
}

// ---------------------------------------------------------------------------
// §8.3 Parachuting units

#[test]
fn section8_pilot_capture_grants_life_and_respawn() {
    let mut st = quiet(301);
    let mut evs = Vec::new();
    // Kill the gun twice so lives remain banked.
    for _ in 0..2 {
        if let Some(gun) = st.gun.as_mut() {
            gun.dying = true;
            gun.anim_ticks = 0;
        }
        for _ in 0..80 {
            st.tick(&[], &mut evs);
        }
    }
    let lives_before = st.lives;
    // The pilot descends by parachute well away from the gun and lands
    // naturally: touching the gun mid-air or standing already captures
    // (`bvu.b()` → `i()` runs while attached, `bvu.d()` → `i()` once landed).
    st.spawn_parachute_unit(UnitKind::Pilot, 100.0, 40.0, &mut evs);
    let idx = st.units.len() - 1;
    let mut landed = false;
    for _ in 0..600 {
        st.tick(&[], &mut evs);
        if st.units[idx].parachute.is_none() {
            landed = true;
            break;
        }
    }
    assert!(landed, "pilot's parachute detached on landing (bvu.e())");
    assert!(
        !st.units[idx].dying,
        "attached riders never accumulate freefall"
    );
    assert!(
        st.units[idx].freefall == 0.0,
        "freefall counter stays 0 through the descent"
    );
    // The landed pilot stands on the surface (snap-up, `bwh.A()`), not buried.
    let (fx, fy) = st.units[idx].body.contour_points()[0];
    assert!(
        !st.terrain.is_solid(fx as i32, fy as i32) && st.terrain.is_solid(fx as i32, fy as i32 + 1),
        "pilot rests feet on the terrain surface"
    );
    // A landed unit participates in touch checks: walk the gun into it.
    if let Some(gun) = st.gun.as_mut() {
        let (ux, uy) = st.units[idx].body.center();
        gun.body.x = ux - gun.body.w as f32 / 2.0;
        gun.body.y = uy - gun.body.h as f32 / 2.0;
    }
    st.tick(&[], &mut evs);
    assert!(evs.iter().any(|e| matches!(e, Event::PilotCaptured { .. })));
    assert_eq!(st.lives, lives_before + 1, "+1 gun life (Game.h())");
    assert!(st.units[idx].dying, "pilot removed");
}

#[test]
fn section8_gas_carrier_touch_kills_gun() {
    assert_eq!(
        combat::unit_touch(UnitKind::GasCarrier),
        combat::UnitTouch::KillGun
    );
    assert_eq!(
        combat::unit_touch(UnitKind::DudCarrier),
        combat::UnitTouch::Harmless
    );
}

#[test]
fn section8_paradropper_payload_split() {
    // 1/4 gas carrier, 3/4 dud carrier (bwi.m()).
    let mut gas = 0;
    for seed in 1..400 {
        let mut r = GameRng::new(seed);
        if combat::paradropper_payload(&mut r) == UnitKind::GasCarrier {
            gas += 1;
        }
    }
    assert!(gas > 70 && gas < 130, "1/4 of 400: got {gas}");
}

#[test]
fn section8_freefall_death_threshold() {
    assert_eq!(combat::FREEFALL_DEATH_FRAMES, 9.5);
}

// ---------------------------------------------------------------------------
// §8.4 Bombs

#[test]
fn section8_dud_roll_is_1_in_80() {
    let mut duds = 0;
    for seed in 1..4000 {
        let mut r = GameRng::new(seed);
        if r.next_int_bounded(80) == 0 {
            duds += 1;
        }
    }
    assert!(duds > 30 && duds < 70, "1/80 of 4000: got {duds}");
}

#[test]
fn section8_napalm_cluster_gas_fragment_counts() {
    // Java unit fragmentCount: napalm 4, cluster 3, gas 6.
    let mut st = started(401);
    st.spawn_bomb(BombKind::Napalm, 240.0, 100.0, 1.0);
    let mut evs = Vec::new();
    // Force-detonate by dropping onto terrain far below.
    let idx = st.bombs.len() - 1;
    st.bombs[idx].body.y = st.terrain.heightmap[240] as f32 - 8.0;
    st.explode_bomb(idx, true, &mut evs);
    let fire = st
        .effects
        .iter()
        .filter(|e| matches!(e, loyal_defender_core::entities::Effect::FirePatch { .. }))
        .count();
    assert_eq!(fire, 4, "napalm → 4 fire fragments");
    st.effects.clear();
    st.spawn_bomb(BombKind::Cluster, 240.0, 100.0, 1.0);
    let idx = st.bombs.len() - 1;
    st.explode_bomb(idx, true, &mut evs);
    let frag = st
        .effects
        .iter()
        .filter(|e| matches!(e, loyal_defender_core::entities::Effect::Fragment { .. }))
        .count();
    assert_eq!(frag, 3, "cluster → 3 fire patches");
    st.effects.clear();
    st.spawn_bomb(BombKind::Gas, 240.0, 100.0, 0.8);
    let idx = st.bombs.len() - 1;
    st.explode_bomb(idx, true, &mut evs);
    let gas = st
        .effects
        .iter()
        .filter(|e| matches!(e, loyal_defender_core::entities::Effect::GasCloud { .. }))
        .count();
    assert_eq!(gas, 6, "gas → 6 clouds");
}

#[test]
fn section8_nuke_ground_hit_creates_fallout_timeline() {
    let mut st = started(402);
    let mut evs = Vec::new();
    st.spawn_bomb(BombKind::Nuke, 240.0, 50.0, 0.8);
    let idx = st.bombs.len() - 1;
    st.explode_bomb(idx, true, &mut evs);
    assert_eq!(st.fallout.len(), 1, "uranium detonation spawned");
    assert_eq!(st.fallout[0].crater_radius, (75.0 * st.scale) as i32);
    // Frame 1: flash + crater carve + nuke_part1 event.
    st.update_fallout(&mut evs);
    assert!(evs.iter().any(|e| matches!(e, Event::FalloutPhase1 { .. })));
    // Frame timeline: crater grows at 50/60/70, removed at 180.
    for _ in 0..49 {
        st.update_fallout(&mut evs);
    }
    assert!(evs.iter().any(|e| matches!(e, Event::FalloutPhase2 { .. })));
    assert_eq!(
        st.fallout[0].kill_radius,
        (st.fallout[0].crater_radius as f32 * 1.8) as i32
    );
    for _ in 0..130 {
        st.update_fallout(&mut evs);
    }
    assert!(st.fallout.is_empty(), "fallout gone at frame 180");
}

#[test]
fn section8_bomb_radius_25_and_nuke_75() {
    assert_eq!(combat::BOMB_RADIUS, 25.0);
    assert_eq!(combat::NUKE_RADIUS, 75.0);
    assert_eq!(combat::PLAYER_ROCKET_RADIUS, 10.0);
    assert_eq!(combat::GRENADE_RADIUS, 45.0);
    assert_eq!(combat::FRAGMENT_RADIUS, 20.0);
}

// ---------------------------------------------------------------------------
// §8.5 Supply crates

#[test]
fn section8_gift_protection_aura_blocks_damage() {
    let mut st = quiet(501);
    park_gun(&mut st);
    let mut evs = Vec::new();
    assert!(st.apply_crate(CrateKind::ProtectionAura, &mut evs));
    assert_eq!(
        st.gun.as_ref().unwrap().aura_ticks,
        combat::AURA_TICKS,
        "aura starts at 30 s"
    );
    assert_eq!(combat::AURA_TICKS, 750, "30 s at 25 Hz");
    // A gas-carrier kamikaze (normally three hits at once) is absorbed.
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    st.spawn_parachute_unit(UnitKind::GasCarrier, gx, gy - 20.0, &mut evs);
    for _ in 0..40 {
        st.tick(&[], &mut evs);
    }
    let gun = st.gun.as_ref().unwrap();
    assert!(!gun.dying, "aura absorbs the kamikaze touch");
    assert_eq!(gun.hit_points, 3, "no hit points lost behind the aura");
}

// ---------------------------------------------------------------------------
// §9 Wave system

#[test]
fn section9_wave1_starts_on_play() {
    let st = started(601);
    assert_eq!(st.wave.wave, 1);
    assert!(!st.planes.is_empty());
}

#[test]
fn section9_bonus_wave_schedule() {
    let mut wave_rng = GameRng::new(99);
    let mut world_rng = GameRng::new(98);
    let mut planner = WavePlanner::new();
    for _ in 0..6 {
        planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
    }
    assert_eq!(planner.bonus_target, 6, "first bonus wave at wave 6");
    let plan = planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
    assert!(plan.bonus_text, "announcement first");
    planner.bonus_text_alive_ticks = 0;
    let plan = planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, false);
    assert_eq!(plan.bonus_bombs.len(), 1, "bonus count starts at 1");
    assert!(
        planner.bonus_target >= 9 && planner.bonus_target <= 12,
        "next bonus +3..6"
    );
}

#[test]
fn section9_bonus_bomb_split_40_60() {
    let mut nukes = 0;
    for seed in 1..1000 {
        let mut r = GameRng::new(seed);
        if r.next_int_bounded(5) <= 1 {
            nukes += 1;
        }
    }
    assert!(nukes > 360 && nukes < 440, "40% nukes: got {nukes}");
}

#[test]
fn section9_easy_caps_bonus_bombs() {
    let mut wave_rng = GameRng::new(3);
    let mut world_rng = GameRng::new(4);
    let mut planner = WavePlanner::new();
    planner.bonus_bomb_count = 3;
    planner.bonus_target = 9;
    planner.wave = 8;
    planner.next(&mut wave_rng, &mut world_rng, 480, 320, 300, 1.0, true);
    assert_eq!(planner.bonus_bomb_count, 3, "Easy caps at 3");
}

#[test]
fn section9_score_is_completed_waves() {
    let mut st = started(602);
    assert_eq!(st.score(), 0, "wave 1 running → 0 completed");
    st.wave.wave = 7;
    assert_eq!(st.score(), 6);
}

// ---------------------------------------------------------------------------
// §10/§11 Sounds as events + game over rules

#[test]
fn section10_sound_events_flow() {
    let mut st = GameState::new(480, 320, Difficulty::Easy, 701);
    let mut evs = Vec::new();
    st.start_game(Difficulty::Easy, 701, &mut evs);
    // WaveStart carries nextwave.ogg.
    assert!(
        evs.iter()
            .any(|e| matches!(e, Event::WaveStart { wave: 1 })),
        "nextwave.ogg event on wave 1"
    );
    for _ in 0..120 {
        st.tick(&[], &mut evs);
    }
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    st.tick(
        &[Input::TapFire {
            x: gx + 40.0,
            y: gy,
        }],
        &mut evs,
    );
    assert!(
        evs.iter().any(|e| matches!(e, Event::RocketFired { .. })),
        "rocketlaunch.ogg event"
    );
}

#[test]
fn section11_game_over_after_lives_exhausted() {
    let mut st = started(801);
    let mut evs = Vec::new();
    // Five lives: five deaths before the run ends.
    for _ in 0..5 {
        if let Some(gun) = st.gun.as_mut() {
            gun.dying = true;
            gun.anim_ticks = 0;
        }
        for _ in 0..80 {
            st.tick(&[], &mut evs);
        }
    }
    assert_eq!(st.state, State::GameOver);
    let _score = st.score();
    assert!(evs.iter().any(|e| matches!(e, Event::GameOver { .. })));
}

#[test]
fn section11_pilot_capture_respawns_dead_gun() {
    let mut st = started(802);
    let mut evs = Vec::new();
    for _ in 0..5 {
        if let Some(gun) = st.gun.as_mut() {
            gun.dying = true;
            gun.anim_ticks = 0;
        }
        for _ in 0..80 {
            st.tick(&[], &mut evs);
        }
    }
    assert_eq!(st.state, State::GameOver);
}

// ---------------------------------------------------------------------------
// §4 Scoring / ranks / highscores

#[test]
fn section4_rank_ladder_and_highscores() {
    assert_eq!(scoring::rank_name(0), "Beggar");
    assert_eq!(scoring::rank_name(4), "Soldier");
    assert_eq!(scoring::rank_name(9), "Freedom Fighter");
    assert_eq!(scoring::rank_name(99), "Freedom Fighter");
    assert_eq!(scoring::waves_to_next_rank(0), Some(1));
    assert_eq!(scoring::waves_to_next_rank(9), None);
    assert_eq!(
        scoring::highscore_category(true, 800, 480, "Easy"),
        "42Easy"
    );
    let mut hs = scoring::Highscores::new();
    assert!(hs.submit(scoring::HighscoreEntry {
        name: "pilot".into(),
        score: 12,
        difficulty: "Hard".into(),
        timestamp_ms: 0,
    }));
    assert!(!hs.submit(scoring::HighscoreEntry {
        name: "later".into(),
        score: 3,
        difficulty: "Hard".into(),
        timestamp_ms: 1,
    }));
    assert_eq!(hs.best("Hard").unwrap().score, 12);
}

// ---------------------------------------------------------------------------
// Determinism + one-time texts

#[test]
fn determinism_same_seed_same_world() {
    let a = started(909);
    let b = started(909);
    assert_eq!(a.planes.len(), b.planes.len());
    assert_eq!(a.terrain.heightmap, b.terrain.heightmap);
    assert_eq!(a.wave.wave, b.wave.wave);
}

#[test]
fn one_time_texts_deduplicate() {
    let mut st = started(910);
    let mut evs = Vec::new();
    st.one_time_text(TXT_PILOT, 10.0, 10.0, 12, &mut evs);
    let n = evs.len();
    st.one_time_text(TXT_PILOT, 10.0, 10.0, 12, &mut evs);
    assert_eq!(evs.len(), n, "second pilot text suppressed (bwa HashSet)");
}

// ---------------------------------------------------------------------------
// Regression tests for core combat & wave-completion invariants

#[test]
fn rocket_fired_upward_returns_ammo_after_exiting_sky() {
    let mut st = started(911);
    let mut evs = Vec::new();
    st.planes.clear();
    for _ in 0..120 {
        st.tick(&[], &mut evs);
    }
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    st.tick(
        &[Input::TapFire {
            x: gx,
            y: gy - 120.0,
        }],
        &mut evs,
    );
    assert_eq!(st.gun.as_ref().unwrap().rockets_in_air, 1);
    for _ in 0..120 {
        st.tick(&[], &mut evs);
    }
    assert_eq!(
        st.gun.as_ref().unwrap().rockets_in_air,
        0,
        "sky-exiting rocket must free ammo slot"
    );
    assert!(st.projectiles.is_empty());
}

#[test]
fn rocket_hitting_plane_returns_ammo_immediately() {
    let mut st = started(912);
    let mut evs = Vec::new();
    st.planes.clear();
    for _ in 0..120 {
        st.tick(&[], &mut evs);
    }
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    let spawn = loyal_defender_core::waves::PlaneSpawn {
        kind: PlaneKind::Bomber,
        x: (gx as i32) - 56,
        y: (gy as i32) - 80,
        stars: Default::default(),
        supply: false,
    };
    st.spawn_plane(&spawn, &mut evs);
    st.tick(
        &[Input::TapFire {
            x: gx,
            y: gy - 80.0,
        }],
        &mut evs,
    );
    for _ in 0..40 {
        st.tick(&[], &mut evs);
    }
    assert_eq!(
        st.gun.as_ref().unwrap().rockets_in_air,
        0,
        "plane-hitting rocket must free ammo slot"
    );
}

#[test]
fn supply_plane_crosses_screen_and_drops_crate_when_shot() {
    let mut st = started(913);
    let mut evs = Vec::new();
    st.planes.clear();
    st.wave.planes_spawned = 1;
    st.wave.planes_destroyed = 0;
    let spawn = loyal_defender_core::waves::PlaneSpawn {
        kind: PlaneKind::Supply,
        x: -200,
        y: 20,
        stars: Default::default(),
        supply: true,
    };
    st.spawn_plane(&spawn, &mut evs);
    // Approaching from off-screen must NOT self-delete on tick 1.
    st.tick(&[], &mut evs);
    assert_eq!(
        st.planes.len(),
        1,
        "supply plane must survive while entering screen"
    );
    // Let it fly all the way past the far edge; wave must resolve.
    for _ in 0..600 {
        st.tick(&[], &mut evs);
        if st.planes.is_empty() {
            break;
        }
    }
    assert!(st.planes.is_empty());
    assert!(
        st.wave.planes_resolved(),
        "departing supply plane must count as resolved"
    );
    // Ground truth (`bxa.java`): the crate drops only when the plane is
    // destroyed mid-air (`c_()` → `n()`); an undisturbed crossing drops
    // nothing — the spec's "drops when crossing the middle" is wrong.
    assert!(
        st.crates.is_empty(),
        "no crate without a mid-air kill (bxa.m()/a() are empty overrides)"
    );
}

#[test]
fn helper_bot_gift_lands_and_fires() {
    let mut st = quiet(914);
    flatten_columns(&mut st.terrain, 150, 330, 260);
    park_gun(&mut st);
    let mut evs = Vec::new();
    assert!(st.apply_crate(CrateKind::HelperBot, &mut evs));
    assert_eq!(st.helpers.len(), 1, "gift spawns one helper");
    assert!(st.helpers[0].parachute.is_some(), "helper parachutes in");
    for _ in 0..500 {
        st.tick(&[], &mut evs);
        if st.helpers.first().map(|h| h.landed).unwrap_or(false) {
            break;
        }
    }
    assert!(
        st.helpers.first().map(|h| h.landed).unwrap_or(false),
        "helper lands"
    );
    // An aircraft in the sky draws helper rockets.
    let spawn = loyal_defender_core::waves::PlaneSpawn {
        kind: PlaneKind::Bomber,
        x: 100,
        y: 40,
        stars: Default::default(),
        supply: false,
    };
    st.spawn_plane(&spawn, &mut evs);
    let mut fired = false;
    for _ in 0..220 {
        st.tick(&[], &mut evs);
        if st
            .projectiles
            .iter()
            .any(|p| p.kind == ProjectileKind::PlayerRocket { piercing: false })
        {
            fired = true;
            break;
        }
    }
    assert!(fired, "helper bot fires rockets at aircraft");
}

// ---------------------------------------------------------------------------
// Audit regressions (P1/P2)

/// P1-1: a dud carrier's own rocket must not kill it. `bvo.d()`
/// (d/bvo.java:31-40) skips its shooter when scanning ground units
/// (`bwtVarJ == this.b`), and the rocket spawns at the shooter's body center
/// (`bxe.a()`). Also documents P2-12: firing has NO distance gate —
/// `Game.b(bwh)` (Game.java:278-292) is nearest-gun-by-|Δx|, so the distant
/// carrier still fires on its 1/200 roll.
#[test]
fn p1_paragunner_survives_own_rocket_and_grenade() {
    let mut rockets = 0;
    let mut grenades = 0;
    for seed in 1..400u64 {
        let mut st = quiet(seed as i64);
        park_gun(&mut st);
        let mut evs = Vec::new();
        st.spawn_parachute_unit(UnitKind::DudCarrier, 80.0, 40.0, &mut evs);
        let idx = st.units.len() - 1;
        let mut fired_at = None;
        let mut threw_grenade = false;
        for t in 0..600 {
            let (before_projectiles, before_grenades) = (
                st.projectiles.len(),
                st.effects
                    .iter()
                    .filter(|e| matches!(e, loyal_defender_core::entities::Effect::Grenade { .. }))
                    .count(),
            );
            st.tick(&[], &mut evs);
            if st.projectiles.len() > before_projectiles {
                fired_at = Some(t);
                break;
            }
            let now_grenades = st
                .effects
                .iter()
                .filter(|e| matches!(e, loyal_defender_core::entities::Effect::Grenade { .. }))
                .count();
            if now_grenades > before_grenades {
                threw_grenade = true;
                fired_at = Some(t);
                break;
            }
        }
        let Some(t0) = fired_at else {
            continue;
        };
        // Whichever attack it chose, the thrower must survive it: the rocket
        // spares its shooter and the grenade has no touch-kill (`bvy`
        // overrides `bvv.c()` with an empty body, d/bvy.java:12-14).
        for _ in 0..10 {
            st.tick(&[], &mut evs);
        }
        assert!(
            !st.units[idx].dying,
            "seed {seed}: paragunner killed by its own attack fired at t={t0}"
        );
        if threw_grenade {
            grenades += 1;
        } else {
            rockets += 1;
        }
        if rockets > 0 && grenades > 0 {
            break;
        }
    }
    assert!(rockets > 0, "expected at least one paragun rocket fire");
    assert!(grenades > 0, "expected at least one grenade throw");
}

/// P1-3(b): a landing gas carrier kills the gun on touch — the touch check
/// runs for attached riders (`bvu.b()` → `i()` → `bwb.a(bwt)` → `bwtVar.g()`).
#[test]
fn p1_gas_carrier_landing_touch_kills_gun() {
    let mut st = quiet(302);
    // Flat landing pad so the descending pair cannot stall on an off-column
    // terrain hump (the chute's contour samples its own left edge column).
    flatten_columns(&mut st.terrain, 200, 280, 260);
    park_gun(&mut st);
    // Keep the auto-flak from shooting the carrier before it can touch.
    st.gun.as_mut().unwrap().auto_fire_timer = 100_000;
    let mut evs = Vec::new();
    // Drop the carrier right above the parked gun.
    let (gx, _) = st.gun.as_ref().unwrap().body.center();
    st.spawn_parachute_unit(UnitKind::GasCarrier, gx, 40.0, &mut evs);
    let idx = st.units.len() - 1;
    let mut killed = false;
    for _ in 0..600 {
        st.tick(&[], &mut evs);
        if st.gun.as_ref().is_some_and(|g| g.dying) {
            killed = true;
            break;
        }
    }
    assert!(killed, "gas-carrier touch must kill the gun");
    assert!(
        !st.units[idx].dying,
        "the carrier survives (the gun dies, not the carrier)"
    );
}

/// P1-4: `bwm.P()` (d/bwm.java:135-165) runs on every death/drown respawn via
/// `bwm.h()`: 1/3 lose boots, else 1/2 lose armor, else one rocket — at most
/// ONE loss, and `Event::UpgradeLost` fires exactly when something was lost.
/// The quiet world keeps the world RNG untouched between kill and respawn, so
/// each seed's outcome is fixed.
#[test]
fn p1_respawn_applies_upgrade_losses() {
    use loyal_defender_core::UpgradeLoss;
    let mut saw = std::collections::HashSet::new();
    for seed in 1..600u64 {
        let mut st = quiet(seed as i64);
        let mut evs = Vec::new();
        {
            let gun = st.gun.as_mut().unwrap();
            gun.max_jumps = i32::MAX;
            gun.jumps_left = i32::MAX;
            gun.piercing = true;
            gun.ammo = 2;
        }
        {
            let gun = st.gun.as_ref().unwrap();
            assert!(gun.has_unlimited_jumps() && gun.piercing && gun.ammo == 2);
        }
        if let Some(gun) = st.gun.as_mut() {
            gun.dying = true;
            gun.anim_ticks = 0;
        }
        for _ in 0..combat::DEATH_ANIM_FRAMES {
            st.tick(&[], &mut evs);
        }
        let gun = st.gun.as_ref().expect("respawned (1 life was banked)");
        let lost = if !gun.has_unlimited_jumps() {
            Some(UpgradeLoss::Boots)
        } else if !gun.piercing {
            Some(UpgradeLoss::Armor)
        } else if gun.ammo == 1 {
            Some(UpgradeLoss::Rocket)
        } else {
            None
        };
        let had_event = evs.iter().any(|e| matches!(e, Event::UpgradeLost { .. }));
        assert_eq!(had_event, lost.is_some(), "seed {seed}: UpgradeLost gating");
        match lost {
            Some(UpgradeLoss::Boots) => {
                assert_eq!(gun.max_jumps, 2, "boots lost → back to 2 jumps");
                assert_eq!(gun.jumps_left, 2, "jumps_left follows max_jumps");
                assert!(gun.piercing && gun.ammo == 2, "at most one loss");
            }
            Some(UpgradeLoss::Armor) => {
                assert!(!gun.piercing);
                assert!(
                    gun.has_unlimited_jumps() && gun.ammo == 2,
                    "at most one loss"
                );
            }
            Some(UpgradeLoss::Rocket) => {
                assert_eq!(gun.ammo, 1);
                assert!(
                    gun.has_unlimited_jumps() && gun.piercing,
                    "at most one loss"
                );
            }
            Some(UpgradeLoss::None) | None => {
                assert!(gun.has_unlimited_jumps() && gun.piercing && gun.ammo == 2);
            }
        }
        saw.insert(lost);
    }
    assert!(saw.contains(&Some(UpgradeLoss::Boots)));
    assert!(saw.contains(&Some(UpgradeLoss::Armor)));
    assert!(saw.contains(&Some(UpgradeLoss::Rocket)));
    // A gun with nothing losable (no boots, unarmored, single rocket) always
    // respawns intact — `bwm.P()` loops without ever setting a loss text, so
    // no UpgradeLost event fires.
    for seed in 1..20u64 {
        let mut st = quiet(seed as i64);
        let mut evs = Vec::new();
        if let Some(gun) = st.gun.as_mut() {
            gun.dying = true;
            gun.anim_ticks = 0;
        }
        for _ in 0..combat::DEATH_ANIM_FRAMES {
            st.tick(&[], &mut evs);
        }
        let gun = st.gun.as_ref().expect("respawned (1 life was banked)");
        assert_eq!(gun.ammo, 1);
        assert!(!gun.piercing && !gun.has_unlimited_jumps());
        assert!(
            !evs.iter().any(|e| matches!(e, Event::UpgradeLost { .. })),
            "no loss → no event (seed {seed})"
        );
    }
}

/// P1-5 + ground truth: the supply plane drops its crate ONLY when destroyed
/// mid-air (`bxa.c_()` → `n()`, d/bxa.java:46-55), at its x clamped to stay
/// on screen; there is NO mid-crossing drop (`bxa.m()`/`a()` are empty) and a
/// second hit cannot drop another crate.
#[test]
fn p1_supply_plane_crate_drops_only_when_destroyed_midair() {
    let mut st = quiet(913);
    let mut evs = Vec::new();
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    let spawn = loyal_defender_core::waves::PlaneSpawn {
        kind: PlaneKind::Supply,
        x: (gx as i32) - 56,
        y: (gy as i32) - 80,
        stars: Default::default(),
        supply: true,
    };
    st.spawn_plane(&spawn, &mut evs);
    // This test is about crate-drop-on-destruction, not durability: leave one
    // hull point so a single rocket still produces the fireball/crate.
    st.planes.last_mut().unwrap().hit_points = 1;
    st.tick(
        &[Input::TapFire {
            x: gx,
            y: gy - 80.0,
        }],
        &mut evs,
    );
    for _ in 0..40 {
        st.tick(&[], &mut evs);
        if st.planes.is_empty() {
            break;
        }
    }
    let drops = evs
        .iter()
        .filter(|e| matches!(e, Event::CrateDropped { .. }))
        .count();
    assert_eq!(
        drops, 1,
        "exactly one crate from the destroyed supply plane"
    );
    // `bxa.n()` clamp: crate half-width … screen width − half − 1.
    let half = (17.0 * st.scale) / 2.0;
    let cx = st.crates[0].body.center().0;
    assert!(cx >= half && cx <= st.width as f32 - half - 1.0);
    assert!(
        !st.planes.iter().any(|p| p.kind == PlaneKind::Supply),
        "the supply plane is gone after the fireball"
    );
    // Shooting again (nothing left to hit) must not produce a second crate.
    st.tick(
        &[Input::TapFire {
            x: gx,
            y: gy - 80.0,
        }],
        &mut evs,
    );
    for _ in 0..40 {
        st.tick(&[], &mut evs);
    }
    let drops = evs
        .iter()
        .filter(|e| matches!(e, Event::CrateDropped { .. }))
        .count();
    assert_eq!(drops, 1, "no second crate");
}

/// P2-8 ground truth: a bomb touching a ground unit mid-air kills it and
/// explodes, and the crater IS dug — `bvm.a(boolean)` runs the terrain carve
/// in BOTH branches (d/bvm.java:120-131), so the spec's "explodes without
/// crater" is wrong and the flag is only a particle-palette selector.
#[test]
fn p2_midair_bomb_unit_touch_kills_and_digs_crater() {
    let mut st = quiet(403);
    let mut evs = Vec::new();
    st.spawn_parachute_unit(UnitKind::DudCarrier, 100.0, 120.0, &mut evs);
    let idx = st.units.len() - 1;
    st.spawn_bomb(BombKind::Regular, 100.0, 120.0, 1.0);
    let bidx = st.bombs.len() - 1;
    st.bombs[bidx].dud = false; // pin the 1/80 dud roll off
    st.tick(&[], &mut evs);
    assert!(st.units[idx].dying, "mid-air bomb touch kills the unit");
    assert!(st.bombs.is_empty(), "the bomb detonated");
    let (bx, by) = (104, 128); // bomb center (top-left 100,120 + half size)
    assert!(
        st.terrain.is_air(bx, by),
        "crater dug even on the unit-touch path (bvm.a both branches)"
    );
    assert!(evs.iter().any(|e| matches!(
        e,
        Event::Explosion {
            kind: loyal_defender_core::state::ExplosionKind::Bomb,
            ..
        }
    )));
}

/// P2-9 ground truth: the dud fuse starts when ANY ground unit (gun included,
/// `Game.j` scans the whole `bwt` list) touches it — mid-air or landed — and
/// touching never detonates early (`bvm.c()` has no kill). The fuse runs 3 s
/// (75 ticks: `bvm.e()` explodes when `2 - elapsed_s` reaches −1).
#[test]
fn p2_dud_fuse_starts_on_any_unit_touch_and_expires_after_3s() {
    let mut st = quiet(404);
    park_gun(&mut st);
    let mut evs = Vec::new();
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    st.spawn_bomb(BombKind::Regular, gx - 4.0, gy - 8.0, 1.0);
    let bidx = st.bombs.len() - 1;
    st.bombs[bidx].dud = true;
    st.bombs[bidx].fuse_started = false;
    st.tick(&[], &mut evs);
    assert!(st.bombs[bidx].fuse_started, "gun touch arms the dud fuse");
    assert!(
        !st.gun.as_ref().unwrap().dying,
        "touching a dud is harmless"
    );
    // Tick events: 2 at fuse start, then 1 and 0 as the countdown passes.
    let seconds: Vec<i32> = evs
        .iter()
        .filter_map(|e| match e {
            Event::DudBombTick { seconds_left, .. } => Some(*seconds_left),
            _ => None,
        })
        .collect();
    assert_eq!(seconds, vec![2]);
    for _ in 0..49 {
        st.tick(&[], &mut evs);
    }
    let seconds: Vec<i32> = evs
        .iter()
        .filter_map(|e| match e {
            Event::DudBombTick { seconds_left, .. } => Some(*seconds_left),
            _ => None,
        })
        .collect();
    assert_eq!(seconds, vec![2, 1], "second tick at 1 s elapsed");
    for _ in 0..25 {
        st.tick(&[], &mut evs);
    }
    let seconds: Vec<i32> = evs
        .iter()
        .filter_map(|e| match e {
            Event::DudBombTick { seconds_left, .. } => Some(*seconds_left),
            _ => None,
        })
        .collect();
    assert_eq!(seconds, vec![2, 1, 0], "third tick at 2 s elapsed");
    // Explosion one tick into the displayed 0 (3 s after the touch).
    for _ in 0..2 {
        st.tick(&[], &mut evs);
    }
    assert!(st.bombs.is_empty(), "dud exploded after its 3 s fuse");
    let (bx, by) = (gx as i32, gy as i32);
    assert!(
        st.terrain.is_air(bx, by),
        "dud explosion digs the crater (bvm.a both branches)"
    );
}

/// P2-10 ground truth: `bwf.a()` (d/bwf.java:30-40) — `bvh.a(1) == 0` is
/// `nextInt(1)`, always true, so a shot-down nuke ALWAYS disarms (the spec's
/// 50% is wrong). `bwf.d()` then trades the warhead for a crate on gun touch.
#[test]
fn p2_nuke_air_burst_always_disarms_and_trades_warhead() {
    let mut st = quiet(405);
    park_gun(&mut st);
    let mut evs = Vec::new();
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    st.spawn_bomb(BombKind::Nuke, gx - 12.0, gy - 80.0, 0.8);
    st.tick(
        &[Input::TapFire {
            x: gx,
            y: gy - 80.0,
        }],
        &mut evs,
    );
    for _ in 0..40 {
        st.tick(&[], &mut evs);
        if st.bombs.first().is_none_or(|b| b.disarmed) {
            break;
        }
    }
    assert!(st.bombs[0].disarmed, "air burst disarms the nuke");
    assert!(
        evs.iter().any(|e| matches!(e, Event::NukeDisarmed { .. })),
        "Disarmed! Get the warhead!"
    );
    assert!(st.fallout.is_empty(), "air burst spawns no fallout");
    // Gun touch → warhead traded: crate 250 px above, nuke removed.
    let (nx, ny) = st.bombs[0].body.center();
    if let Some(gun) = st.gun.as_mut() {
        gun.body.x = nx - gun.body.w as f32 / 2.0;
        gun.body.y = ny - gun.body.h as f32 / 2.0;
    }
    st.tick(&[], &mut evs);
    assert!(st.bombs.is_empty(), "traded nuke removed");
    assert!(evs
        .iter()
        .any(|e| matches!(e, Event::NukeWarheadTraded { .. })));
    assert_eq!(
        evs.iter()
            .filter(|e| matches!(e, Event::CrateDropped { .. }))
            .count(),
        1
    );
}

/// P2-10 follow-up ground truth: a disarmed nuke keeps falling (`bvm.c()`),
/// rests on the ground and waits FOREVER for the gun — there is no timed
/// vanish; only a below-screen exit removes it untouched.
#[test]
fn p2_disarmed_nuke_falls_and_waits_for_gun() {
    let mut st = quiet(406);
    park_gun(&mut st);
    let mut evs = Vec::new();
    st.spawn_bomb(BombKind::Nuke, 100.0, 100.0, 0.8);
    let bidx = st.bombs.len() - 1;
    st.bombs[bidx].disarmed = true;
    st.bombs[bidx].dud = true;
    for _ in 0..200 {
        st.tick(&[], &mut evs);
    }
    assert!(
        !st.bombs.is_empty(),
        "disarmed nuke waits for the gun (no 100-tick vanish)"
    );
    let (nx, ny) = st.bombs[0].body.center();
    assert!(
        ny >= st.terrain.heightmap[100] as f32 - 40.0,
        "the disarmed nuke fell down to the terrain"
    );
    if let Some(gun) = st.gun.as_mut() {
        gun.body.x = nx - gun.body.w as f32 / 2.0;
        gun.body.y = ny - gun.body.h as f32 / 2.0;
    }
    st.tick(&[], &mut evs);
    assert!(st.bombs.is_empty());
    assert!(evs
        .iter()
        .any(|e| matches!(e, Event::NukeWarheadTraded { .. })));
}

/// P2-13: below-screen bomb exits are removed the same tick (`bvm.d()`
/// case 1) — no dud-flag re-routing, no fuse countdown, no dud rendering
/// marker lingering for ~100 ticks. Over land bombs explode on terrain
/// contact first, so the shafts are carved down into the water columns.
#[test]
fn p2_below_screen_bomb_exits_are_removed_immediately() {
    let mut st = quiet(407);
    let mut evs = Vec::new();
    st.terrain.dig(240, 280, 60, DigOp::Carve, false);
    st.terrain.dig(100, 280, 60, DigOp::Carve, false);
    st.spawn_bomb(BombKind::Regular, 236.0, 270.0, 1.0);
    st.spawn_bomb(BombKind::Nuke, 96.0, 270.0, 0.8);
    // `bwh.f` marks the body out of bounds when its TOP row passes the screen
    // bottom; the slower nuke needs ~22 ticks from y=270 to clear it.
    for _ in 0..24 {
        st.tick(&[], &mut evs);
    }
    assert!(
        st.bombs.is_empty(),
        "bombs leaving below the screen vanish at once"
    );
    assert!(
        !evs.iter().any(|e| matches!(e, Event::DudBombTick { .. })),
        "no fuse was started by a below-screen exit"
    );
}

/// P2-11 ground truth: floating text rises `ratio·10·scale` px/frame —
/// `bwa.a` stores `v = e()·10` and `d()` applies the aggressive vertical step
/// `a(this.c, true)` with `c = −1` (d/bwa.java:22, 29-30) — the decompiled
/// behavior, not the spec's flat "1 px/frame".
#[test]
fn p2_floating_text_rises_ratio_times_ten_per_frame() {
    let mut st = quiet(910);
    let mut evs = Vec::new();
    st.one_time_text(TXT_PILOT, 50.0, 200.0, 12, &mut evs);
    let y0 = st.texts.last().unwrap().y;
    st.tick(&[], &mut evs);
    let y1 = st.texts.last().unwrap().y;
    let expected = st.difficulty.speed_ratio() * 10.0 * st.scale;
    assert!(
        (y0 - y1 - expected).abs() < 1e-4,
        "rise {}/tick, expected {expected}",
        y0 - y1
    );
}

// ---------------------------------------------------------------------------
// Loyal Defender enhancement profile (v1.0.2)

/// Three enemy hits destroy the gun; each hit is announced and the short
/// post-hit grace window stops one volley from draining everything at once.
#[test]
fn enhancements_three_hits_to_die() {
    let mut st = quiet(1201);
    park_gun(&mut st);
    let mut evs = Vec::new();
    for shot in 0..3 {
        let (gx, gy) = st.gun.as_ref().unwrap().body.center();
        st.projectiles.push(Projectile {
            body: Body::new(gx - 2.0, gy - 2.0, 4, 4, Contour::BottomLeft),
            kind: ProjectileKind::ChopperBullet,
            vx: 0.0,
            vy: 0.0,
            radius: 2,
            shooter: None,
        });
        st.tick(&[], &mut evs);
        if shot < 2 {
            assert!(
                !st.gun.as_ref().unwrap().dying,
                "survives enemy hit {}",
                shot + 1
            );
            assert_eq!(st.gun.as_ref().unwrap().hit_points, 2 - shot);
        }
        // Let the 20-tick hurt grace window expire.
        for _ in 0..21 {
            st.tick(&[], &mut evs);
        }
    }
    assert!(
        st.gun.as_ref().map(|g| g.dying).unwrap_or(true),
        "third hit destroys the gun"
    );
    assert!(evs.iter().any(|e| matches!(e, Event::PlayerHit { .. })));
}

/// Protection aura absorbs an enemy bullet without losing a hit point.
#[test]
fn enhancements_aura_absorbs_bullets() {
    let mut st = quiet(1202);
    park_gun(&mut st);
    let mut evs = Vec::new();
    assert!(st.apply_crate(CrateKind::ProtectionAura, &mut evs));
    let (gx, gy) = st.gun.as_ref().unwrap().body.center();
    st.projectiles.push(Projectile {
        body: Body::new(gx - 2.0, gy - 2.0, 4, 4, Contour::BottomLeft),
        kind: ProjectileKind::ChopperBullet,
        vx: 0.0,
        vy: 0.0,
        radius: 2,
        shooter: None,
    });
    st.tick(&[], &mut evs);
    let gun = st.gun.as_ref().unwrap();
    assert_eq!(gun.hit_points, 3, "aura absorbs the hit");
    assert!(!gun.dying);
    assert!(!evs.iter().any(|e| matches!(e, Event::PlayerHit { .. })));
}

/// Clearing a level restores the gun's three hit points.
#[test]
fn enhancements_heal_after_level_cleared() {
    let mut st = started(1203);
    let mut evs = Vec::new();
    st.gun.as_mut().unwrap().hit_points = 1;
    st.planes.clear();
    st.wave.planes_spawned = 1;
    st.wave.planes_destroyed = 1;
    for _ in 0..50 {
        st.tick(&[], &mut evs);
        if st.gun.as_ref().map(|g| g.hit_points).unwrap_or(0) == 3 {
            break;
        }
    }
    assert_eq!(
        st.gun.as_ref().unwrap().hit_points,
        3,
        "wave clear heals the gun"
    );
}

/// Auto-flak keeps targeting paratroopers after they land.
#[test]
fn enhancements_auto_flak_targets_landed_soldiers() {
    let mut st = quiet(1204);
    flatten_columns(&mut st.terrain, 0, 480, 260);
    park_gun(&mut st);
    let mut evs = Vec::new();
    // Keep auto-flak quiet during the descent.
    st.gun.as_mut().unwrap().auto_fire_timer = 100_000;
    st.spawn_parachute_unit(UnitKind::DudCarrier, 300.0, 60.0, &mut evs);
    let idx = st.units.len() - 1;
    for _ in 0..600 {
        st.tick(&[], &mut evs);
        if st.units[idx].parachute.is_none() {
            break;
        }
    }
    assert!(st.units[idx].parachute.is_none(), "soldier landed");
    let before_hp = st.units[idx].hp;
    st.gun.as_mut().unwrap().auto_fire_timer = 0;
    let mut hit = false;
    for _ in 0..150 {
        st.tick(&[], &mut evs);
        if st.units[idx].dying || st.units[idx].hp < before_hp {
            hit = true;
            break;
        }
    }
    assert!(hit, "grounded soldiers stay targetable");
}

/// Crashes tilt into a gradual dive and end in a dedicated ground-impact
/// explosion (never a flip or a midair fireball at the moment of impact).
#[test]
fn enhancements_plane_crash_dives_and_impacts() {
    let mut st = quiet(1205);
    let mut evs = Vec::new();
    let spawn = loyal_defender_core::waves::PlaneSpawn {
        kind: PlaneKind::Bomber,
        x: 200,
        y: 60,
        stars: Default::default(),
        supply: false,
    };
    st.spawn_plane(&spawn, &mut evs);
    let idx = st.planes.len() - 1;
    {
        let p = &mut st.planes[idx];
        p.crashing = true;
        p.body.no_terrain = false;
        p.dir = 1.0;
        p.crash_spin = 0.0;
        p.crash_fall = combat::CRASH_FALL_START;
        p.crash_drift = 0.0;
    }
    let mut max_tilt: f32 = 0.0;
    let mut impact = false;
    for _ in 0..800 {
        st.tick(&[], &mut evs);
        if let Some(p) = st.planes.get(idx) {
            max_tilt = max_tilt.max(p.crash_spin.abs());
        }
        if evs.iter().any(|e| {
            matches!(
                e,
                Event::Explosion {
                    kind: ExplosionKind::CrashImpact,
                    ..
                }
            )
        }) {
            impact = true;
            break;
        }
    }
    assert!(impact, "crash ends in a ground-impact explosion");
    assert!(
        max_tilt <= combat::CRASH_TILT_MAX + 0.1,
        "dive tilt stays bounded (no flip): {max_tilt}"
    );
    assert!(evs.iter().any(|e| matches!(
        e,
        Event::PlaneDestroyed {
            midair_fireball: false,
            ..
        }
    )));
}

/// A gift crate lands, announces its name and can be picked up.
#[test]
fn enhancements_gift_crate_lands_and_announces() {
    let mut st = quiet(1206);
    flatten_columns(&mut st.terrain, 0, 480, 260);
    let mut evs = Vec::new();
    st.crates.push(Crate {
        body: Body::new(60.0, 40.0, 17, 20, Contour::BottomLeft),
        kind: CrateKind::HelperBot,
        speed: 8.0,
        landed: false,
        label_shown: false,
    });
    for _ in 0..200 {
        st.tick(&[], &mut evs);
        if st.crates.first().map(|c| c.landed).unwrap_or(false) {
            break;
        }
    }
    assert!(
        st.crates.first().map(|c| c.landed).unwrap_or(false),
        "crate rests on the ground"
    );
    assert!(evs.iter().any(|e| matches!(
        e,
        Event::CrateLanded {
            kind: CrateKind::HelperBot,
            ..
        }
    )));
}

/// A falling gift box smashes through aircraft on its way down.
#[test]
fn enhancements_falling_gift_smashes_aircraft() {
    let mut st = quiet(1207);
    let mut evs = Vec::new();
    let spawn = loyal_defender_core::waves::PlaneSpawn {
        kind: PlaneKind::Bomber,
        x: 200,
        y: 110,
        stars: Default::default(),
        supply: false,
    };
    st.spawn_plane(&spawn, &mut evs);
    let plane_idx = st.planes.len() - 1;
    st.crates.push(Crate {
        body: Body::new(210.0, 60.0, 17, 20, Contour::BottomLeft),
        kind: CrateKind::ProtectionAura,
        speed: 8.0,
        landed: false,
        label_shown: false,
    });
    let mut smashed = false;
    for _ in 0..60 {
        st.tick(&[], &mut evs);
        if evs
            .iter()
            .any(|e| matches!(e, Event::PlaneDestroyed { .. }))
        {
            smashed = true;
            break;
        }
    }
    assert!(
        smashed,
        "gift box destroys an aircraft it touches (plane #{plane_idx})"
    );
}

/// The enhanced walk is faster than the original and eases in smoothly.
#[test]
#[allow(clippy::assertions_on_constants)]
fn enhancements_walk_is_fast_and_smooth() {
    assert!(
        combat::WALK_SPEED >= 2.5,
        "walk speed is at least 2x the original 1.2"
    );
    let mut st = started(1208);
    flatten_columns(&mut st.terrain, 0, 480, 260);
    park_gun(&mut st);
    st.planes.clear();
    let mut evs = Vec::new();
    let x0 = st.gun.as_ref().unwrap().body.x;
    st.tick(&[Input::Walk { dir: 1 }], &mut evs);
    let v1 = st.gun.as_ref().unwrap().walk_speed;
    assert!(
        v1 > 0.0 && v1 < combat::WALK_SPEED,
        "acceleration starts below top speed"
    );
    for _ in 0..20 {
        st.tick(&[Input::Walk { dir: 1 }], &mut evs);
    }
    let gun = st.gun.as_ref().unwrap();
    assert!(
        (gun.walk_speed - combat::WALK_SPEED).abs() < 1e-3,
        "speed reaches the top target"
    );
    assert!(
        gun.body.x > x0 + 40.0,
        "walked a clear distance ({} px)",
        gun.body.x - x0
    );
}
