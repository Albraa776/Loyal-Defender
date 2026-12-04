# Contributing to Loyal Defender

Thanks for helping with this fan remake. A few ground rules keep the project
healthy.

## Where things live

- `core/` — pure game logic (Rust, no I/O, no macroquad). Gameplay math,
  entities, collisions, waves, scoring live here and must be unit-testable on
  any host.
- `game/` — the macroquad application crate. Rendering, input, audio, the
  Android entry point and the `assets/` folder.
- `docs/GAME_SPEC.md` — the behavioral spec for the **original** Air Attack.
  **When gameplay behavior changes, update the spec in the same PR.**
- `docs/ENHANCEMENTS.md` — deliberate deltas from the original.
- `docs/SHIPPED_PROFILE.md` — the canonical description of the current build.

## Parity harness

`core/` is developed against a parity harness: deterministic cases record the
behavior of the ported game logic (enemy waves, collision outcomes, scoring).
`parity/cases.jsonl` holds 882 recorded cases, around 612 with results;
`core/tests/parity_cases.rs` replays a **core subset** in
`cargo test --workspace`. The optional rust-anything gate is **not active** (it
requires the `core/.rust-anything-gate-enabled` marker, which is not committed).
`cargo test --workspace` in CI is the authoritative automated behavior gate.

If you change behavior intentionally:

1. Update the spec (`docs/GAME_SPEC.md`) and the shipped profile if the
   user-visible profile changes.
2. Update the parity expectations with a note explaining the gameplay reason.
3. Keep `core/` free of platform dependencies so the suite stays host-only.

## CI-only builds

- All formatting, lint, tests, Android packaging and emulator validation run in
  GitHub Actions. CI is the authoritative gate; **do not use a local build or
  local game run as release evidence.**
- **APK builds happen only on GitHub Actions** (`.github/workflows/release.yml`).
  Do not attempt local Android/NDK/APK builds.
- Do not commit build outputs (`target/`, `game/assets/sfx/*.ogg`, `game/res/`,
  generated APKs). The CI pipeline generates all of these from committed sources
  plus `branding/icon.png`.

## Version bumps

The app version lives in `version.properties` at the repo root. When bumping,
update `game/Cargo.toml` (`[package] version` and the
`[package.metadata.android]` `version_name` / `version_code`) to match — CI
fails if they drift. See [docs/BUILD.md](docs/BUILD.md).

## Style

- `cargo fmt` must pass; clippy runs with `-D warnings`.
- Keep `core/` deterministic (seeded RNG only); the parity tests depend on it.
