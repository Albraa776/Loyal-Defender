//! The Rust port of `parity/`.
//!
//! RNG-chain units (xorshift streams threaded through multi-draw decisions)
//! re-implement the draw-advance discipline inline with `i32` wrapping
//! semantics so they match the Java units bit-for-bit, including the seed-0
//! case (the game core's `GameRng::new` rejects zero seeds, which the original
//! only ever avoids by construction with `System.nanoTime()`).
//!
//! Parity methodology (parity/README.md): `rust-anything diff` proves
//! Java units == this port (same formulas, same draw order); the separate
//! `core/tests/parity_cases.rs` harness proves the same recorded behavior
//! against the actual `loyal-defender-core` crate API.

#![forbid(unsafe_code)]

/// Port of `xorshift32` (`parity/Units.java:27`).
pub fn xorshift32(s: i64) -> Result<i64, String> {
    Ok(x32(s as i32) as i64)
}

/// One xorshift32 step (i32 wrapping semantics, `XorShiftRandom.next`).
fn x32(s: i32) -> i32 {
    let mut s = s;
    s ^= s << 13;
    s ^= ((s as u32) >> 7) as i32;
    s ^= s << 17;
    s
}

fn x64(s: i64) -> i64 {
    let mut s = s;
    s ^= s << 21;
    s ^= ((s as u64) >> 35) as i64;
    s ^= s << 4;
    s
}

/// Port of `rngNextInt` (`parity/Units.java:42`).
pub fn rng_next_int(seed: i64) -> Result<i64, String> {
    Ok(x32(seed as i32) as i64)
}

/// Port of `rngNextIntBounded` (`parity/Units.java:51`).
pub fn rng_next_int_bounded(seed: i64, bound: i64) -> Result<i64, String> {
    if bound <= 0 || bound > i32::MAX as i64 {
        return Err("n must be positive".to_string());
    }
    let bound = bound as i32;
    Ok(bounded(seed as i32, bound) as i64)
}

/// Error-carrying variant: Java throws when bound <= 0.
fn try_bounded(state: i32, bound: i32) -> Result<i32, String> {
    if bound <= 0 {
        return Err("n must be positive".to_string());
    }
    Ok(bounded(state, bound))
}

/// `nextInt(bound)` against a pre-draw state (exact decompiled algorithm).
fn bounded(state: i32, bound: i32) -> i32 {
    let word = x32(state);
    // `isolate_lowest_one() != 0` is true for every positive bound, which made
    // the power-of-two fold unreachable. The Java loop tests whether the bound
    // is NOT a power of two: `(bound & (bound - 1)) != 0`.
    if bound & (bound - 1) != 0 {
        // not a power of two
        return (word & 0x7FFF_FFFF) % bound;
    }
    if bound == 1 {
        return 0;
    }
    fold_power_of_two(word, bound)
}

/// The original's XOR-folding path for power-of-two bounds.
fn fold_power_of_two(word: i32, bound: i32) -> i32 {
    let mut step: u32 = 0;
    if bound & 0xFFFF_0000u32 as i32 != 0 {
        step += 16;
    }
    if bound & 0xFF00_FF00u32 as i32 != 0 {
        step += 8;
    }
    if bound & 0xF0F0_F0F0u32 as i32 != 0 {
        step += 4;
    }
    if bound & 0xCCCC_CCCCu32 as i32 != 0 {
        step += 2;
    }
    if bound & 0xAAAA_AAAAu32 as i32 != 0 {
        step += 1;
    }
    let mask = bound - 1;
    let mut folded: i32 = 0;
    let mut shifted = word;
    let mut bits_left: i32 = 32;
    while bits_left >= step as i32 {
        folded ^= shifted & mask;
        shifted = ((shifted as u32) >> step) as i32;
        bits_left -= step as i32;
    }
    folded
}

/// Port of `rngNextFloat` (`parity/Units.java:91`).
pub fn rng_next_float(seed: i64) -> Result<f64, String> {
    let word = x32(seed as i32);
    let f = (word & 0x00FF_FFFF) as f32 / 16_777_216.0f32;
    Ok(f as f64)
}

/// Port of `rngNextBoolean` (`parity/Units.java:97`).
pub fn rng_next_boolean(seed: i64) -> Result<bool, String> {
    Ok((x32(seed as i32) & 1) != 0)
}

/// Port of `rngNextLong` (`parity/Units.java:102`).
pub fn rng_next_long(seed: i64) -> Result<i64, String> {
    Ok(x64(seed))
}

/// Port of `rngNextDouble` (`parity/Units.java:107`).
pub fn rng_next_double(seed: i64) -> Result<f64, String> {
    let word = x64(seed);
    Ok((word & 0x001F_FFFF_FFFF_FFFF) as f64 / 9_007_199_254_740_992.0)
}

/// Port of `rngCentered` (`parity/Units.java:113`).
pub fn rng_centered(seed: i64, bound: i64) -> Result<i64, String> {
    let bounded = rng_next_int_bounded(seed, bound)?;
    Ok(bounded - (bound / 2))
}

/// Port of `rngAdvance` (`parity/Units.java:118`).
pub fn rng_advance(seed: i64, steps: i64) -> Result<i64, String> {
    let mut s = seed as i32;
    for _ in 0..steps.max(0) {
        s = x32(s);
    }
    Ok(s as i64)
}

/// Port of `waveBudget` (`parity/Units.java:131`).
pub fn wave_budget(wave: i64) -> Result<i64, String> {
    Ok((wave as f64).powf(1.12) as i64)
}

/// Port of `pickPlaneType` (`parity/Units.java:140`).
pub fn pick_plane_type(state: i64) -> Result<Vec<i64>, String> {
    let roll = bounded(state as i32, 7);
    let mut s = x32(state as i32);
    if roll != 6 {
        return Ok(vec![roll as i64, s as i64]);
    }
    let coin = (x32(s) & 1) != 0;
    s = x32(s);
    if coin {
        return Ok(vec![0, s as i64]);
    }
    let reroll = bounded(s, 6);
    s = x32(s);
    Ok(vec![reroll as i64, s as i64])
}

/// Port of `buyUpgrades` (`parity/Units.java`) — one full `buz.a(int,int)`
/// spawn group: plane-type roll first, then the upgrade purchase loop,
/// on one continuous xorshift stream. Returns
/// [type, remaining, flak, firerate, fast, stateAfter].
pub fn buy_upgrades(
    state: i64,
    remaining: i64,
    group_size: i64,
    wave: i64,
) -> Result<Vec<i64>, String> {
    let (kind, mut s) = {
        let roll = bounded(state as i32, 7);
        let mut s = x32(state as i32);
        let kind = if roll != 6 {
            roll
        } else {
            let coin = (x32(s) & 1) != 0;
            s = x32(s);
            if coin {
                0
            } else {
                let r = bounded(s, 6);
                s = x32(s);
                r
            }
        };
        (kind, s)
    };
    let mut remaining = remaining as i32;
    let group_size = group_size as i32;
    let wave = wave as i32;
    let mut flak = 0i32;
    let mut firerate = 0i32;
    let mut fast = 0i32;
    let mut rolls = 0i32;
    while remaining >= group_size {
        let gate = bounded(s, 10);
        s = x32(s);
        if gate >= wave {
            break;
        }
        let roll_count = rolls + 1;
        // The original short-circuits `i4 >= 10 || rnd(10)+1 < rollCount`:
        // at 10 rolls the continuation draw is skipped.
        if rolls >= 10 {
            break;
        }
        let cont = bounded(s, 10);
        s = x32(s);
        if cont + 1 < roll_count {
            break;
        }
        let r = bounded(s, 5);
        s = x32(s);
        if r <= 1 && flak < 2 {
            flak += 1;
            remaining -= group_size;
        } else if r <= 3 && firerate < 3 {
            firerate += 1;
            remaining -= group_size;
        } else if r == 4 && fast == 0 {
            remaining -= group_size;
            fast = 1;
        }
        let total = flak + firerate + fast;
        if total == 4 || total == 6 {
            remaining -= group_size;
        }
        rolls += 1;
    }
    Ok(vec![
        kind as i64,
        remaining as i64,
        flak as i64,
        firerate as i64,
        fast as i64,
        s as i64,
    ])
}

/// Port of `splitBudget` (`parity/Units.java:209`).
pub fn split_budget(state: i64, budget: i64) -> Result<Vec<i64>, String> {
    let mut s = state as i32;
    let budget = budget as i32;
    let mut a;
    let mut b;
    let mut retries = 0i64;
    loop {
        a = bounded(s, budget) + 1;
        s = x32(s);
        b = bounded(s, budget) + 1;
        s = x32(s);
        retries += 1;
        if retries == 1_000_000 {
            b = budget / a;
        }
        if i64::from(a) * i64::from(b) <= i64::from(budget) {
            break;
        }
    }
    Ok(vec![a as i64, b as i64, (budget - a * b) as i64, s as i64])
}

/// Port of `flakCooldownFrames` (`parity/Units.java:232`).
pub fn flak_cooldown_frames(flak_level: i64) -> Result<i64, String> {
    Ok((215.0 - 2f64.powi(flak_level as i32) * 35.0) as i64)
}

/// Port of `speedRatio` (`parity/Units.java:241`).
pub fn speed_ratio(difficulty: String) -> Result<f64, String> {
    let d = match difficulty.as_str() {
        "Easy" => 0.133_333_34f32,
        "Hard" => 0.177_777_78f32,
        "Classic" => 0.151_111_11f32,
        _ => return Err(difficulty),
    };
    Ok(d as f64)
}

/// Port of `hardRatio` (`parity/Units.java:255`).
pub fn hard_ratio() -> Result<f64, String> {
    Ok(0.177_777_78f32 as f64)
}

/// Port of `terrainSummary` (`parity/Units.java:270`).
pub fn terrain_summary(state: i64, width: i64, height: i64) -> Result<Vec<i64>, String> {
    let width = width as i32;
    let height = height as i32;
    let mut s = state as i32;
    let highest = (height * 4) / 5;
    let lowest = ((height - highest) * 3) / 4 + highest;
    let pick = bounded(s, 6);
    s = x32(s);
    // `bve.a()` consumes a second rnd(3) draw (tree spacing) that is then
    // overridden to 50 — the discarded draw still advances the stream.
    let _tree_spacing_draw = bounded(s, 3);
    s = x32(s);
    let roughness = match pick {
        0 => 1,
        1 => 2,
        2 => 4,
        3 => 6,
        4 => 8,
        _ => 25,
    };
    let mut hm = vec![0i32; width.max(2) as usize];
    hm[0] = bounded(s, lowest - highest) + highest;
    s = x32(s);
    let last = hm.len() - 1;
    hm[last] = bounded(s, lowest - highest) + highest;
    s = x32(s);
    midpoint(&mut hm, 0, width - 1, roughness, &mut s);
    lift_lower(&mut hm, height);
    let mut area: i64 = 0;
    let mut min = i32::MAX;
    let mut max = i32::MIN;
    for &h in &hm {
        area += if h <= 0 {
            height as i64
        } else if h > height {
            0
        } else {
            (height - h) as i64
        };
        min = min.min(h);
        max = max.max(h);
    }
    Ok(vec![
        roughness as i64,
        area,
        hm[0] as i64,
        hm[hm.len() / 2] as i64,
        hm[hm.len() - 1] as i64,
        min as i64,
        max as i64,
    ])
}

fn midpoint(hm: &mut [i32], l: i32, r: i32, roughness: i32, s: &mut i32) {
    if l + 1 >= r {
        return;
    }
    let mid = (l + r) / 2;
    let span = r - l;
    let displacement = (bounded(*s, span) - span / 2) / roughness;
    *s = x32(*s);
    hm[mid as usize] = (hm[l as usize] + hm[r as usize]) / 2 + displacement;
    midpoint(hm, l, mid, roughness, s);
    midpoint(hm, mid, r, roughness, s);
}

fn ground_area(hm: &[i32], height: i32) -> i64 {
    hm.iter()
        .map(|&h| {
            if h <= 0 {
                height as i64
            } else if h > height {
                0
            } else {
                (height - h) as i64
            }
        })
        .sum()
}

fn lift_lower(hm: &mut [i32], height: i32) {
    let target = (0.16 * hm.len() as f64 * height as f64) as i64;
    if ground_area(hm, height) < target {
        while ground_area(hm, height) < target {
            for h in hm.iter_mut() {
                *h -= 1;
            }
        }
        return;
    }
    while ground_area(hm, height) > target {
        for h in hm.iter_mut() {
            *h += 1;
        }
    }
}

/// Port of `rankIndex` (`parity/Units.java:363`).
pub fn rank_index(score: i64) -> Result<i64, String> {
    Ok(score.clamp(0, 9))
}

/// Port of `rankName` (`parity/Units.java:367`).
pub fn rank_name(score: i64) -> Result<String, String> {
    const RANKS: [&str; 10] = [
        "Beggar",
        "Farmer",
        "Recruit",
        "Private",
        "Soldier",
        "Aspiring Rebel",
        "Rebel",
        "Rebel Leader",
        "Revolutionary",
        "Freedom Fighter",
    ];
    let idx = score.clamp(0, 9) as usize;
    Ok(RANKS[idx].to_string())
}

/// Port of `wavesToNextRank` (`parity/Units.java:376`).
pub fn waves_to_next_rank(score: i64) -> Result<i64, String> {
    let idx = score.clamp(0, 9);
    Ok(if idx + 1 >= 10 { -1 } else { idx + 1 - score })
}

/// Port of `bombFallSpeed` (`parity/Units.java:386`).
pub fn bomb_fall_speed(ratio: f64, d: f64, bomb_scale: f64) -> Result<f64, String> {
    Ok(ratio * 30.0 * bomb_scale * d)
}

/// Port of `bombIsDud` (`parity/Units.java:391`).
pub fn bomb_is_dud(seed: i64) -> Result<bool, String> {
    Ok(bounded(seed as i32, 80) == 0)
}

/// Port of `bonusBombKind` (`parity/Units.java:396`).
pub fn bonus_bomb_kind(seed: i64) -> Result<i64, String> {
    Ok(if bounded(seed as i32, 5) <= 1 { 0 } else { 1 })
}

/// Port of `fragmentCount` (`parity/Units.java:401`).
pub fn fragment_count(kind: String) -> Result<i64, String> {
    match kind.as_str() {
        "napalm" => Ok(4),
        "cluster" => Ok(3),
        "gas" => Ok(6),
        _ => Err(kind),
    }
}

/// Port of `upgradeLoss` (`parity/Units.java:425`).
pub fn upgrade_loss(
    state: i64,
    has_boots: bool,
    armored: bool,
    ammo: i64,
) -> Result<Vec<i64>, String> {
    let mut s = state as i32;
    let ammo = ammo as i32;
    for _ in 0..100 {
        let r3 = bounded(s, 3);
        s = x32(s);
        if r3 == 0 && has_boots {
            return Ok(vec![1, s as i64]);
        }
        let r2 = bounded(s, 2);
        s = x32(s);
        if r2 == 0 && armored {
            return Ok(vec![2, s as i64]);
        }
        if ammo > 1 {
            return Ok(vec![3, s as i64]);
        }
    }
    Ok(vec![0, s as i64])
}

/// Port of `spawnX` (`parity/Units.java`) — `buz.g()` in Java float math
/// with the (int) truncation cast.
pub fn spawn_x(state: i64, wave: i64, width: i64, d: f64) -> Result<Vec<i64>, String> {
    let mut s = state as i32;
    let span = (wave as i32).wrapping_mul(50).wrapping_add(600);
    let left = (x32(s) & 1) != 0;
    s = x32(s);
    let f_d = d as f32;
    if left {
        let x = ((try_bounded(s, span)? as f32 - (f_d * 100.0f32)) - span as f32) as i32;
        s = x32(s);
        return Ok(vec![x as i64, s as i64]);
    }
    let x = (((width as i32).wrapping_sub(try_bounded(s, span)?) as f32 + (f_d * 100.0f32))
        + span as f32) as i32;
    s = x32(s);
    Ok(vec![x as i64, s as i64])
}
