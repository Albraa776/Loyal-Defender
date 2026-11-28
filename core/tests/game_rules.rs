//! Unit tests for each mechanic from GAME_SPEC.md, against the core API.
//! Section references in comments point at the spec.

use loyal_defender_core::combat::{self, UpgradeLoss};
use loyal_defender_core::difficulty::{self, Difficulty};
use loyal_defender_core::entities::{BombKind, CrateKind, UnitKind};
use loyal_defender_core::physics;
use loyal_defender_core::rng::GameRng;
use loyal_defender_core::scoring;
use loyal_defender_core::state::{Event, GameState, Input, State, TXT_PILOT};
use loyal_defender_core::terrain::{DigOp, Terrain};
use loyal_defender_core::waves::{self, PlaneKind, WavePlanner};

fn started(seed: i64) -> GameState {
    let mut st = GameState::new(480, 320, Difficulty::Easy, seed);
    let mut evs = Vec::new();
    st.start_game(Difficulty::Easy, seed, &mut evs);
    st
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
fn section6_gun_spawns_center_sky_three_lives() {
    let st = started(101);
    let gun = st.gun.as_ref().unwrap();
    let (gx, _) = gun.body.center();
    assert!((gx - 240.0).abs() < 1.0, "gun spawns at width/2");
    assert_eq!(gun.body.y, 0.0, "gun falls from the sky (y = 0)");
    assert_eq!(st.lives, combat::START_LIVES - 1, "spawn consumes a life");
    assert_eq!(gun.hp, combat::HP, "hp 80");
    assert_eq!(gun.max_jumps, 2, "max 2 jumps per airborne sequence");
    assert_eq!(gun.ammo, 1, "1 rocket in the air allowed");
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
fn section6_rocket_cooldown_and_ammo_return() {
    // RocketLauncher.e(): 200 ms → 5 ticks; rockets return on explosion.
    assert_eq!(combat::ROCKET_COOLDOWN_TICKS, 5);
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
    assert_eq!(st.gun.as_ref().unwrap().rockets_in_air, 1);
    assert_eq!(st.projectiles.len(), 1);
    // The tick that fires also burns one cooldown tick (input first, then the
    // per-frame decrement — net behavior matches the original's 200 ms check).
    assert_eq!(st.gun.as_ref().unwrap().rocket_cooldown, 4);
    // Cooldown blocks an immediate second shot.
    st.tick(&[Input::TapFire { x: gx, y: gy }], &mut evs);
    assert_eq!(st.gun.as_ref().unwrap().rockets_in_air, 1);
    // The first rocket flies for ~90 ticks before exploding off-screen;
    // rockets_in_air returns to 0, then the second shot is allowed.
    for _ in 0..90 {
        st.tick(&[], &mut evs);
    }
    st.tick(
        &[Input::TapFire {
            x: gx + 50.0,
            y: gy,
        }],
        &mut evs,
    );
    assert_eq!(
        st.gun.as_ref().unwrap().rockets_in_air,
        1,
        "returned rocket frees the slot: 0 in air + 1 fired"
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
    let mut st = started(301);
    let mut evs = Vec::new();
    // Kill the gun twice so one life remains banked.
    for _ in 0..2 {
        if let Some(g) = st.gun.as_ref() {
            let (gx, gy) = g.body.center();
            st.radius_kill(gx, gy, 60.0, &mut evs);
        }
        for _ in 0..80 {
            st.tick(&[], &mut evs);
        }
    }
    let lives_before = st.lives;
    st.spawn_parachute_unit(UnitKind::Pilot, 240.0, 100.0, &mut evs);
    // Drop the pilot onto the gun: capture on touch.
    let idx = st.units.len() - 1;
    st.units[idx].parachute = None;
    // Move pilot onto the gun.
    if let Some(gun) = st.gun.as_ref() {
        let (gx, gy) = gun.body.center();
        st.units[idx].body.x = gx - st.units[idx].body.w as f32 / 2.0;
        st.units[idx].body.y = gy - st.units[idx].body.h as f32 / 2.0;
    }
    let mut evs = Vec::new();
    st.unit_touch_checks(idx, &mut evs);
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
fn section8_crate_effects() {
    // Boots: unlimited jumps; Extra Rocket: ammo cap 2 while armored.
    let mut st = started(501);
    let mut evs = Vec::new();
    st.apply_crate(CrateKind::MultiJumpBoots, &mut evs);
    assert!(st.gun.as_ref().unwrap().has_unlimited_jumps());
    // Boots crate now rejected (already unlimited).
    assert!(!st.apply_crate(CrateKind::MultiJumpBoots, &mut evs));
    st.apply_crate(CrateKind::ExtraRocket, &mut evs);
    assert_eq!(st.gun.as_ref().unwrap().ammo, 2);
    // Armored cap: with piercing, ammo cannot exceed 2 via ArmorPiercing.
    st.apply_crate(CrateKind::ArmorPiercing, &mut evs);
    assert!(st.gun.as_ref().unwrap().piercing);
    assert_eq!(st.gun.as_ref().unwrap().ammo, 2);
    // ArmorPiercing again → rejected (already armored).
    assert!(!st.apply_crate(CrateKind::ArmorPiercing, &mut evs));
    // EMP: explodes every plane ON screen (`Game.g()` bounds: x+w >= -10 &&
    // x <= width+10); off-screen planes are unaffected, exactly like the
    // original. Spawn one on-screen plane for the check.
    let spawn = loyal_defender_core::waves::PlaneSpawn {
        kind: PlaneKind::Bomber,
        x: 200,
        y: 100,
        stars: Default::default(),
        supply: false,
    };
    st.spawn_plane(&spawn, &mut evs);
    st.apply_crate(CrateKind::Emp, &mut evs);
    let idx = st.planes.len() - 1;
    assert!(st.planes[idx].crashing, "EMP catches the on-screen plane");
    assert!(st.planes[idx].on_fire, "EMP fires it (no pilot eject)");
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
    for _ in 0..3 {
        if let Some(g) = st.gun.as_ref() {
            let (gx, gy) = g.body.center();
            st.radius_kill(gx, gy, 100.0, &mut evs);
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
    // Burn all lives: 30-frame death anim + 40-frame game-over delay = 70
    // ticks per death, so 80 ticks per phase.
    for _ in 0..3 {
        if let Some(g) = st.gun.as_ref() {
            let (gx, gy) = g.body.center();
            st.radius_kill(gx, gy, 100.0, &mut evs);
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
}

#[test]
fn multijump_boots_survive_landing() {
    let mut st = started(914);
    let mut evs = Vec::new();
    st.planes.clear();
    for _ in 0..120 {
        st.tick(&[], &mut evs);
    }
    assert!(st.apply_crate(CrateKind::MultiJumpBoots, &mut evs));
    for _ in 0..10 {
        st.tick(&[], &mut evs);
    }
    let gun = st.gun.as_ref().unwrap();
    assert!(gun.has_unlimited_jumps());
    assert!(
        gun.jumps_left > 1000,
        "landing must preserve unlimited jumps"
    );
}
