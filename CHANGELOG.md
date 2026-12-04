# Changelog

All notable changes to Loyal Defender are recorded here. The canonical
description of the current build is [docs/SHIPPED_PROFILE.md](docs/SHIPPED_PROFILE.md).

## [1.1.0] — 2026-12-05

Version code 4. Updates in place over every earlier build.

### Added

- Dedicated `plane_hit` and `plane_debris` sound cues.
- New menu theme (24 s) and game theme (32 s).
- Save format v2: per-difficulty high scores, `tap_ms`, particle-density setting
  and `last_difficulty`, with a `.bak` fallback.
- Physical wreck parts that shed from crashing aircraft.

### Changed

- Aircraft now take **three hits** before they go down, with hit flash, sparks
  and trailing smoke to show damage.
- Aircraft are fully animated: banking, vertical bobbing, spinning rotors and
  props, and exhaust trails.
- Jump is snappier: higher impulse, stronger gravity, faster swipe recognition
  and a short input buffer.
- All 30 existing sound effects were replaced with remastered versions, plus
  `plane_hit`/`plane_debris` (32 SFX); the APK ships 34 OGGs including the two
  music loops.

### Fixed

- Viewport/inset drift no longer restarts an active match.
- Saves are written atomically and versioned, so a torn write cannot wipe
  progress.
- Music survives pause and restores correctly after ducking.
- Vendored `quad-snd` patch: the OpenSL ES thread now exits cleanly when the
  audio context is dropped instead of panicking during app shutdown/restart.
- Predictive Back is disabled so the injected Back handling stays reliable on
  Android 13+.
- CI fails closed on version drift, missing artifacts, or a failed blocking
  check.
- Corrected the documentation's claims about the game profile, version,
  emulator gating, adaptive-icon generation and parity coverage.

### Release-validation fix

- API 34's upgrade-launch panic and API 36's native SIGSEGV were both the same
  `quad-snd` shutdown race (`recv().unwrap()` after the audio context dropped).
  The vendored `quad-snd` patch breaks the audio thread out of its loop instead
  of panicking. With it, **all seven emulator legs pass, including Android 16**.

## [1.0.2] — 2026-11-30

Fixed the Android 9 launch crash (correct native library name) and shipped the
enhanced gameplay profile.

## [1.0.1] — 2026-11-29

Settings layout no longer overlaps at short window heights; more tolerant
restart scan.

## [1.0.0] — 2026-11-28

First public release: a Rust rebuild of Air Attack packaged as a universal
signed APK with the baseline gameplay profile.
