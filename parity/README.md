# Parity harness — Loyal Defender core vs the original Air Attack

Methodology chain, end to end:

```
decompiled sources (d/*.java)
   → resolved spec (docs/GAME_SPEC.md, [VERIFY] gaps closed)
   → hand-written clean Java units (java-units/parity/Units.java)
   → rust-anything record → parity/cases.jsonl  (882 recorded behavior cases)
   → rust-anything diff  → Java units == Rust port   (882/882 match)
   → rust-anything gate  → PASS (behavior/api/panics/size/…)
   → core/tests/parity_cases.rs → recorded cases replayed against
     loyal-defender-core itself (cargo test safety net)
```

## 1. Evidence → spec → units

Each Java unit is a **clean re-implementation** written from the spec constants
and decompiled class references (never decompiled code pasted). Citations in
the comments point at the spec section and decompiled class:

| Java unit (in `parity/Units.java`) | Spec section | Decompiled source |
|---|---|---|
| `xorshift32/rngNext*` | §9, §14 | `dk/logisoft/airattack/game/XorShiftRandom.java`, `d/bvh.java` |
| `waveBudget` | §9 | `d/buz.java` (`(int)pow(wave, 1.12)`) |
| `pickPlaneType` | §9 | `buz.a(int,int)` type roll (`rnd(7)`, 6 → 50% bomber else re-roll) |
| `buyUpgrades` (full group) | §9 | `buz.a(int,int)` type roll + upgrade-star purchase loop |
| `splitBudget` | §9 | `buz.a(int)` A/B group split with retry |
| `flakCooldownFrames` | §8.1 | `bvk.m()`: `(int)(215 - 2^flak*35)` → 180/145/75 |
| `speedRatio`/`hardRatio` | §1 | `Game.n()/o()/p()`, `Game.f()` |
| `terrainSummary` | §5 | `bve.e()/i()/j()` midpoint displacement + 16% area |
| `rankIndex/rankName/wavesToNextRank` | §4, §9 | `ranks` array, score = wave − 1 |
| `bombFallSpeed/bombIsDud/bonusBombKind/fragmentCount` | §8.4, §9 | `bvm`, `buz.e()` (40% nuke / 60% gas) |
| `upgradeLoss` | §6 | `bwm.P()` respawn upgrade-loss loop |
| `spawnX` | §8.1 | `buz.g()` off-screen spawn x (Java float math + `(int)` cast) |

All randomness-consuming units thread an explicit seed through the exact
`XorShiftRandom` algorithm, so every case is reproducible. Draw discipline
matters: the original's short-circuits are reproduced faithfully (e.g. the
upgrade loop's `i4 >= 10 || rnd(10)+1 < rollCount` skips the continuation draw
at 10 rolls; terrain generation consumes a discarded `rnd(3)` tree-spacing draw
that `bvg.c = 50` later overrides).

## 2. Recording

```
javac -d out parity/Units.java                  # JDK 21 (Adoptium)
rust-anything analyze parity/java-units          # 1 unit, JNI bridge
rust-anything bridge parity/java-units "parity/"
rust-anything record rust/parity-rs --count 60   # 882 cases → cases.jsonl
```

`record` runs the *original* Java on generated edge cases (0, MIN/MAX, ±1,
overflow boundaries, float edges) plus per-parameter traps, and saves
`cases.jsonl` in the port crate. The committed `parity/cases.jsonl` is a copy
of the crate's `cases.jsonl` at the final record.

## 3. Diff

`src/port.rs` in the bridge crate re-implements every unit in Rust (i32
wrapping semantics, Java float promotions, `(int)` clamping casts). Where a
unit maps 1:1 onto the core (wave budget, flak cooldown, difficulty ratios,
scoring), the same formulas are verified against `loyal-defender-core` by the
`parity_cases.rs` harness below — the port crate itself stays dependency-free
so the rust-anything toolchain can build it standalone.

```
rust-anything build rust/parity-rs
rust-anything diff  rust/parity-rs     # → 882/882 cases match
rust-anything gate  rust/parity-rs     # → PASS (all checks)
```

Bugs the harness caught during development (fixed everywhere, re-recorded):

1. **Logical vs arithmetic shift** — Java `s >>> 7` / `>>> 35` are *logical*;
   the first Rust draft used `>>` (sign-propagating), which diverged for
   negative seeds. Fixed in core `rng.rs` and the port.
2. **`nextDouble` mask** — Java masks with `2^53 − 1`
   (`9007199254740991`); the draft used a 52-bit mask.
3. **Exception types** — the port's error surface must match the recorded
   `RuntimeException`s (bound <= 0, invalid difficulty/kind strings).
4. **`buz.a(int,int)` order** — the plane-type roll precedes the upgrade loop
   on one continuous stream; the first unit split them.
5. **Short-circuit draws** — the 10-roll continuation check skips a draw.
6. **`buz.g()` float math** — `width - rnd` is an *int* subtraction (wrapping)
   before the float promotion, and the result truncates via `(int)`.

## 4. Safety net: `core/tests/parity_cases.rs`

`cargo test -p loyal-defender-core --test parity_cases` replays every
recorded `ok` case against the actual core API (`GameRng`, `waves::spawn_group`,
`waves::spawn_x`, `waves::wave_budget`, `waves::flak_cooldown_frames`,
`Difficulty::speed_ratio`, `scoring::*`, `combat::upgrade_loss`,
`Terrain::generate` heightmap summary). Zero-seed cases are skipped (the core
rejects zero seeds exactly like the original's `nanoTime` seeding), and
bridge-only shapes (`splitBudget`, `xorshift32` raw, `fragmentCount`,
`bombFallSpeed`) are covered by `game_rules.rs` unit tests.

## 5. Layout

```
parity/
├── cases.jsonl               # 882 recorded cases (committed)
├── java-units/
│   ├── parity/Units.java     # the clean Java units (source of truth for record)
│   ├── out/                  # javac output (local build artifact)
│   └── rust/parity-rs/       # rust-anything bridge crate (port.rs + wire + cases)
```

Note: `rust/parity-rs/java/parity/Units.java` is regenerated by
`rust-anything refresh/bridge`; the authoritative unit source is
`java-units/parity/Units.java`. The crate is excluded from the workspace
(`loyal-defender/Cargo.toml` → `workspace.exclude`) so its toolchain builds
standalone. `gate` passes as of this commit (behavior 882/882).

## 6. Rebuilding the harness

```sh
# from parity/java-units/
javac -d out parity/Units.java
rust-anything record rust/parity-rs --count 60
rust-anything build   rust/parity-rs
rust-anything diff    rust/parity-rs      # expect: 882/882 cases match
rust-anything gate    rust/parity-rs      # expect: Gate passed
cp rust/parity-rs/cases.jsonl ../cases.jsonl
```
