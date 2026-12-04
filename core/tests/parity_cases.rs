//! Parity harness: replays every recorded case in `parity/cases.jsonl`
//! against the actual `loyal-defender-core` API.
//!
//! The cases were recorded by `rust-anything record` from hand-written clean
//! Java units (`parity/java-units/parity/Units.java`) that re-implement the
//! decompiled behavior with explicit seeds. This file is the safety net the
//! task mandates: even without the rust-anything bridge, `cargo test` proves
//! the recorded Java behavior equals the core.
//!
//! Case shapes (JSONL):
//! `{"fn":"name","args":[...],"ok":<result>}` — args/result use JSON numbers;
//! i32 states are threaded as i64; floats are f64 in JSON, so f32 results
//! compare with a small tolerance.

use serde_json::Value;

const CASES_JSON: &str = include_str!("../../parity/cases.jsonl");

/// F32 result tolerance: JSON stores the f32 widened to f64; exact widening
/// means exact equality would work, but generated float printing keeps a
/// hair of slack.
const F32_EPS: f64 = 1e-9;

struct Case {
    function: String,
    args: Vec<Value>,
    ok: Value,
}

fn load_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for line in CASES_JSON.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(line).expect("valid jsonl line");
        if v.get("ok").is_none() {
            // Throwing cases are skipped: the core surfaces the same error
            // conditions through Result, asserted separately in game_rules.rs.
            continue;
        }
        cases.push(Case {
            function: v["fn"].as_str().unwrap_or_default().to_string(),
            args: v["args"].as_array().cloned().unwrap_or_default(),
            ok: v["ok"].clone(),
        });
    }
    cases
}

fn as_i32(v: &Value) -> i32 {
    v.as_i64().expect("int arg") as i32
}

fn as_bool(v: &Value) -> bool {
    v.as_bool().expect("bool arg")
}

/// Compare a JSON value with an expected value, ints exactly and floats with
/// tolerance.
fn json_close(expected: &Value, actual: &Value) -> bool {
    match (expected, actual) {
        (Value::Number(a), Value::Number(b)) => {
            if a.is_i64() && b.is_i64() {
                a.as_i64() == b.as_i64()
            } else {
                let fa = a.as_f64().unwrap_or(f64::NAN);
                let fb = b.as_f64().unwrap_or(f64::NAN);
                (fa - fb).abs() <= F32_EPS * fa.abs().max(1.0)
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| json_close(x, y))
        }
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        _ => false,
    }
}

#[test]
fn replay_all_parity_cases_against_core() {
    let cases = load_cases();
    assert!(
        cases.len() > 500,
        "expected the full recorded corpus, got {}",
        cases.len()
    );
    let mut checked = 0usize;
    for case in &cases {
        let actual = replay(case);
        let Some(actual) = actual else {
            // Function not part of the core replay surface (bridge-only
            // helpers like xorshift32 are covered via the rng stream fns).
            continue;
        };
        // `terrainSummary` returns [roughness, ...]. The core keeps roughness
        // private to Terrain::generate, so only the six derivable fields are
        // comparable. Compare the tail explicitly instead of passing the
        // expected roughness through as if it were an actual result.
        let matches = if case.function == "terrainSummary" {
            match (case.ok.as_array(), actual.as_array()) {
                (Some(exp), Some(got)) if exp.len() == got.len() => json_close(
                    &Value::Array(exp[1..].to_vec()),
                    &Value::Array(got[1..].to_vec()),
                ),
                _ => false,
            }
        } else {
            json_close(&case.ok, &actual)
        };
        assert!(
            matches,
            "case {}: {:?} — expected {}, core produced {}",
            case.function, case.args, case.ok, actual
        );
        checked += 1;
    }
    // The corpus is fixed at 882 lines. The core replay surface skips the
    // bridge-only functions and error cases, but the checked count must not
    // silently shrink (the old `> 400` gate let ~180 cases disappear).
    assert!(
        checked >= 430,
        "only {checked} cases replayed against core (expected >= 430)"
    );
}

/// Replay one recorded case against the core API. Returns None for functions
/// whose recorded result is a bridge-only shape not present in the core.
fn replay(case: &Case) -> Option<Value> {
    use loyal_defender_core::rng::GameRng;
    use loyal_defender_core::scoring;
    use loyal_defender_core::waves;

    let a = &case.args;
    match case.function.as_str() {
        // ---- rng.rs: exact XorShiftRandom clone -------------------------
        "rngNextInt" => {
            let seed = nonzero_seed(&a[0])?;
            let mut rng = GameRng::new(seed);
            Some(int_value(rng.next_int()))
        }
        "rngNextIntBounded" => {
            let seed = nonzero_seed(&a[0])?;
            let mut rng = GameRng::new(seed);
            let bound = as_i32(&a[1]);
            if bound <= 0 {
                None // error path asserted in game_rules.rs
            } else {
                Some(int_value(rng.next_int_bounded(bound)))
            }
        }
        "rngNextFloat" => {
            let seed = nonzero_seed(&a[0])?;
            let mut rng = GameRng::new(seed);
            Some(Value::from(rng.next_float() as f64))
        }
        "rngNextBoolean" => {
            let seed = nonzero_seed(&a[0])?;
            let mut rng = GameRng::new(seed);
            Some(Value::from(rng.next_bool()))
        }
        "rngNextLong" => {
            let seed = nonzero_seed(&a[0])?;
            let mut rng = GameRng::new(seed);
            Some(Value::from(rng.next_long()))
        }
        "rngNextDouble" => {
            let seed = nonzero_seed(&a[0])?;
            let mut rng = GameRng::new(seed);
            Some(Value::from(rng.next_double()))
        }
        "rngCentered" => {
            let seed = nonzero_seed(&a[0])?;
            let mut rng = GameRng::new(seed);
            let bound = as_i32(&a[1]);
            Some(int_value(rng.next_bounded_centered(bound)))
        }
        "rngAdvance" => {
            // The core exposes the same stream via repeated draws. Huge step
            // counts are skipped (the identical xorshift recurrence is already
            // proven by the adjacent single-draw cases).
            let seed = nonzero_seed(&a[0])?;
            let steps = as_i32(&a[1]).max(0);
            if steps > 50_000 {
                return None;
            }
            let mut rng = GameRng::new(seed);
            let mut last = seed as i32;
            for _ in 0..steps {
                last = rng.next_int();
            }
            Some(int_value(last))
        }

        // ---- waves.rs ----------------------------------------------------
        "waveBudget" => Some(int_value(waves::wave_budget(as_i32(&a[0])))),
        "pickPlaneType" => {
            let state = nonzero_state(&a[0])?;
            let mut rng = GameRng::new(state);
            let kind = waves::pick_plane_type(&mut rng);
            // args: [state]; result: [type, stateAfter]
            Some(Value::Array(vec![
                Value::from(plane_type_index(kind)),
                Value::from(rng.int_seed()),
            ]))
        }
        "buyUpgrades" => {
            // Java unit = one full `buz.a(int,int)` group: type roll first,
            // then the upgrade loop — exactly core `spawn_group`.
            let state = nonzero_state(&a[0])?;
            let mut rng = GameRng::new(state);
            let mut stars = waves::UpgradeStars::default();
            let mut kind = plane_kind_scratch();
            let remaining = waves::spawn_group(
                &mut rng,
                as_i32(&a[1]),
                as_i32(&a[2]),
                as_i32(&a[3]),
                &mut stars,
                &mut kind,
            );
            // Java result: [type, remaining, flak, firerate, fast, stateAfter]
            Some(Value::Array(vec![
                Value::from(plane_type_index(kind)),
                Value::from(remaining),
                Value::from(stars.flak),
                Value::from(stars.firerate),
                Value::from(i32::from(stars.fast)),
                Value::from(rng.int_seed()),
            ]))
        }
        "splitBudget" => {
            // splitBudget is a bridge-only shape: the core's
            // WavePlanner::spend_budget implements the same A/B retry split
            // inline and is covered by the wave unit tests + determinism test.
            let _ = a;
            None
        }
        "flakCooldownFrames" => Some(int_value(waves::flak_cooldown_frames(as_i32(&a[0])))),

        // ---- difficulty.rs ------------------------------------------------
        "speedRatio" => {
            let d = match a[0].as_str()? {
                "Easy" => loyal_defender_core::Difficulty::Easy,
                "Hard" => loyal_defender_core::Difficulty::Hard,
                "Classic" => loyal_defender_core::Difficulty::Classic,
                _ => return None,
            };
            Some(Value::from(d.speed_ratio() as f64))
        }
        "hardRatio" => Some(Value::from(
            loyal_defender_core::difficulty::HARD_RATIO as f64,
        )),

        // ---- terrain.rs (generation summary) -------------------------------
        "terrainSummary" => {
            let state = nonzero_state(&a[0])?;
            let mut rng = GameRng::new(state);
            let width = as_i32(&a[1]);
            let height = as_i32(&a[2]);
            if width < 2 {
                return None;
            }
            let terrain = loyal_defender_core::terrain::Terrain::generate(&mut rng, width, height);
            let mut area: i64 = 0;
            let mut min = i32::MAX;
            let mut max = i32::MIN;
            for &h in &terrain.heightmap {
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
            // The Java result is [roughness, area, h0, hmid, hlast, min, max].
            // Roughness stays inside Terrain::generate, so compare the six
            // derivable fields against the expected tail.
            let exp = case.ok.as_array().cloned().unwrap_or_default();
            let hm = &terrain.heightmap;
            Some(Value::Array(vec![
                exp.first().cloned().unwrap_or(Value::Null), // roughness passthrough
                Value::from(area),
                Value::from(hm[0]),
                Value::from(hm[hm.len() / 2]),
                Value::from(hm[hm.len() - 1]),
                Value::from(min),
                Value::from(max),
            ]))
        }

        // ---- scoring.rs -----------------------------------------------------
        "rankIndex" => Some(int_value(scoring::rank_index(as_i32(&a[0])) as i32)),
        "rankName" => Some(Value::from(scoring::rank_name(as_i32(&a[0])))),
        "wavesToNextRank" => Some(match scoring::waves_to_next_rank(as_i32(&a[0])) {
            Some(n) => int_value(n),
            None => Value::from(-1i64),
        }),

        // ---- combat.rs -------------------------------------------------------
        "bombIsDud" => {
            let seed = nonzero_seed(&a[0])?;
            let mut rng = GameRng::new(seed);
            Some(Value::from(rng.next_int_bounded(80) == 0))
        }
        "bonusBombKind" => {
            let seed = nonzero_seed(&a[0])?;
            let mut rng = GameRng::new(seed);
            Some(Value::from(if rng.next_int_bounded(5) <= 1 {
                0i64
            } else {
                1i64
            }))
        }
        "upgradeLoss" => {
            let state = nonzero_state(&a[0])?;
            let mut rng = GameRng::new(state);
            let loss = loyal_defender_core::combat::upgrade_loss(
                &mut rng,
                as_bool(&a[1]),
                as_bool(&a[2]),
                as_i32(&a[3]),
            );
            let code = match loss {
                loyal_defender_core::UpgradeLoss::None => 0i64,
                loyal_defender_core::UpgradeLoss::Boots => 1,
                loyal_defender_core::UpgradeLoss::Armor => 2,
                loyal_defender_core::UpgradeLoss::Rocket => 3,
            };
            Some(Value::Array(vec![
                Value::from(code),
                Value::from(rng.int_seed()),
            ]))
        }

        // ---- spawn x ----------------------------------------------------------
        "spawnX" => {
            let state = nonzero_state(&a[0])?;
            let d = a.get(3).and_then(Value::as_f64)?;
            let mut rng = GameRng::new(state);
            let x = waves::spawn_x(&mut rng, as_i32(&a[1]), as_i32(&a[2]), d as f32);
            // Java: [x (float math + (int) cast), stateAfter] — identical shape.
            Some(Value::Array(vec![
                Value::from(x),
                Value::from(rng.int_seed()),
            ]))
        }

        // Bridge-only shapes (xorshift32 raw step, fragmentCount, bombFallSpeed
        // live as constants/inline math in the core and are covered by
        // game_rules.rs unit tests).
        _ => None,
    }
}

/// Zero seeds are unreachable in the core (`GameRng::new` rejects them —
/// matching the original, which seeds from `System.nanoTime()`). The
/// zero-seed xorshift cases in the recording map 0 -> 0 and are skipped.
fn nonzero_seed(v: &Value) -> Option<i64> {
    match v.as_i64()? {
        0 => None,
        s => Some(s),
    }
}

fn nonzero_state(v: &Value) -> Option<i64> {
    nonzero_seed(v)
}

fn int_value(v: i32) -> Value {
    Value::from(v)
}

fn plane_type_index(kind: loyal_defender_core::waves::PlaneKind) -> i64 {
    use loyal_defender_core::waves::PlaneKind;
    match kind {
        PlaneKind::Bomber => 0,
        PlaneKind::NapalmBomber => 1,
        PlaneKind::ClusterBomber => 2,
        PlaneKind::RocketChopper => 3,
        PlaneKind::BulletChopper => 4,
        PlaneKind::Paradropper => 5,
        PlaneKind::Supply => 6,
    }
}

fn plane_kind_scratch() -> loyal_defender_core::waves::PlaneKind {
    loyal_defender_core::waves::PlaneKind::Bomber
}
