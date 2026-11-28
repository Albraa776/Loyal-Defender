# Contributing to Loyal Defender

Thanks for helping with this fan remake. A few ground rules keep the project
healthy.

## Where things live

- `core/` — pure game logic (Rust, no I/O, no macroquad). Gameplay math,
  entities, collisions, waves, scoring live here and must be unit-testable on
  any host.
- `game/` — the macroquad application crate. Rendering, input, audio, the
  Android entry point and the `assets/` folder.
- `docs/GAME_SPEC.md` — the behavioral spec. **When gameplay behavior changes,
  update the spec in the same PR.**

## Parity harness

`core/` is developed against a parity harness: deterministic test cases pin the
behavior of the ported game logic (enemy waves, collision outcomes, scoring).
`cargo test --workspace` runs the parity suite in CI on every push and PR and
is the authoritative behavior gate. If you change behavior intentionally:

1. Update the spec (`docs/GAME_SPEC.md`).
2. Update the parity expectations with a note explaining the gameplay reason.
3. Keep `core/` free of platform dependencies so the suite stays host-only.

## CI-only builds

- `cargo fmt`, `cargo clippy`, `cargo check`, `cargo test` are welcome locally.
- **APK builds happen only on GitHub Actions** (`.github/workflows/release.yml`).
  Do not attempt local Android/NDK builds and do not commit build outputs
  (`target/`, `game/assets/sfx/*.ogg`, `game/res/`, generated APKs). The CI
  pipeline generates all of these from committed sources + `branding/icon.png`.

## Version bumps

The app version lives in `version.properties` at the repo root. When bumping,
update `game/Cargo.toml` (`[package] version` and the
`[package.metadata.android]` `version_name` / `version_code`) to match — CI
fails if they drift. See [docs/BUILD.md](docs/BUILD.md).

## Style

- `cargo fmt` must pass; clippy runs with `-D warnings`.
- Keep `core/` deterministic (seeded RNG only); the parity tests depend on it.
