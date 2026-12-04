# Shipped profile — Loyal Defender v1.1.0

This is the canonical description of what the v1.1.0 build actually contains.
Use it when the original spec and the rebuild diverge:

- [GAME_SPEC.md](GAME_SPEC.md) describes the **original Air Attack** behavior.
- [ENHANCEMENTS.md](ENHANCEMENTS.md) lists the deliberate deltas and their code
  locations.
- This page is the single summary of the **shipped result**.

## Identity

| Property | Value |
| --- | --- |
| App name | Loyal Defender |
| Version | 1.1.0 (version code 4) |
| applicationId | `io.github.albraa776.loyaldefender` |
| Orientation | landscape |
| minSdk / targetSdk | 21 (Android 5.0) / 35 |
| ABIs | `arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86` in one universal APK |
| Signing | committed public keystore, alias `loyaldefender` |

The version of record is [`version.properties`](../version.properties); the
build is produced by GitHub Actions, not locally.

## Gameplay

- **Classic anti-air defense**: enemy aircraft cross a destructible terrain,
  drop bombs and paratroopers, and the player walks, jumps, digs and fires
  rockets from a ground gun.
- **Five lives** (`START_LIVES = 5`); the gun takes **three enemy hits**
  (`PLAYER_HIT_POINTS = 3`) with a short grace window between them.
- **Wave-scaled rocket volleys**: one rocket per press early, growing to five
  and beyond as waves advance; there is no firing lock between presses.
- **Aircraft take three hits** and show damage through a hit flash, sparks and
  trailing smoke before they are destroyed.
- **Auto-flak** targets the nearest enemy ground unit (airborne or landed);
  three tracer hits kill a paratrooper. Wounded pilots are never targeted.
- **Crashes are physical**: aircraft dive, impact the terrain, and shed wreck
  parts that fall and settle instead of vanishing.
- **Gifts**: the supply plane drops a crate that reveals either a 30 s
  Protection Aura or a 60 s Helper Bot.
- **No fire key.** Rockets fire from a pointer tap/click; `W` / `Up` / `Space`
  jump; arrows / `A` `D` walk; `S` / `Down` digs; `Esc` / `P` pauses. Menus are
  pointer-only.

## Presentation

- Aircraft **bank** into their heading and **bob** vertically.
- Choppers animate **rotors**; propeller planes animate **props**.
- Powered aircraft emit short **exhaust** trails.
- Explosions combine fire, a shockwave, sparks, smoke and metal/dirt debris.
- The jump is **snappier**: higher impulse, stronger gravity, faster swipe
  recognition and a short input buffer.

## Audio

- All 30 existing sound effects were replaced with remastered versions.
- Dedicated `plane_hit` and `plane_debris` cues cover aircraft damage and wreck
  impacts (32 SFX total).
- New **24 s menu theme** and **32 s game theme** replace the old loops; the
  APK ships 34 OGG files (32 SFX + 2 music loops).
- The two theme loops load lazily and at most one stays resident, to protect
  memory on low-RAM devices.

## Persistence

Save data is **format v2**, versioned and written atomically (temporary file +
rename with a `.bak` fallback). It stores:

- per-difficulty high scores,
- the `tap_ms` setting,
- the particle-density setting,
- `last_difficulty`.

Older saves are migrated instead of discarded. Implementation:
`game/src/persist.rs`.

## Platform and reliability fixes

- **Viewport drift no longer restarts a match.** Android inset/window changes
  re-fit the running world in place.
- **Atomic, versioned saves** with a `.bak` prevent a torn write from wiping
  progress.
- **Music survives pause and ducking** correctly, restoring the previous level
  on resume.
- **Predictive Back is disabled** so the injected legacy Back handling keeps
  working on Android 13+.
- **CI fails closed**: version drift, a missing artifact, or a failed blocking
  check stops the release.

## Parity status (honest scope)

`parity/cases.jsonl` holds **882 recorded cases**; around **612** carry recorded
results. `core/tests/parity_cases.rs` replays a **core subset** in
`cargo test --workspace`. The optional rust-anything gate is **not active**
because `core/.rust-anything-gate-enabled` is not committed. Nothing here claims
all 882 cases are executed and enforced.

## Not shipped

The rebuild intentionally excludes ads, analytics/Crashlytics, Google Play Games,
online highscore/rank servers, and the original multiplayer/controller join
path. See GAME_SPEC §12.

## UI probe (diagnostic)

`files/uiprobe.json` is written atomically by the app for CI and on-device
debugging. It contains the current `screen`, its interactive `widgets` with
center/size in **device pixels**, the logical `screen_w`/`screen_h`, and the
top-level gameplay fields `shots_fired`, `score`, `wave`, `planes`,
`projectiles`, `tick`, `paused`. The emulator smoke test taps the published
widget centers and asserts
`shots_fired` advances after its fire tap; it is not a gameplay network
service.

## Building and signing

All APKs, emulator runs and release artifacts are produced in GitHub Actions
(see [BUILD.md](BUILD.md) and [RELEASING.md](RELEASING.md)). The committed
keystore makes signatures verifiable and updates installable; it is not a claim
of byte-for-byte reproducible output.
