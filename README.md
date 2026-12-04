# Loyal Defender

An open-source Rust rebuild of the classic Android vertical shooter **Air Attack**
(dk.logisoft.airattackfull) by LogiSoft / FourPixels, written with
[macroquad](https://macroquad.rs) and packaged as a single universal signed APK
for Android 5.0+.

> This is a **fan remake** made for fun and for learning. It is not affiliated
> with, endorsed by, or distributed on behalf of LogiSoft / FourPixels.

## Features

- Classic anti-air defense gameplay (see [docs/GAME_SPEC.md](docs/GAME_SPEC.md))
- v1.1.0 modern profile: faster smooth movement, wave-scaled rocket volleys,
  three-hit aircraft with clear hit flash, sparks and smoke, fully animated
  aircraft (banking, vertical bobbing, spinning rotors and props, exhaust
  trails), crashes that shed physical wreck parts, a snappier jump (higher
  impulse, stronger gravity, faster swipe recognition and a short input
  buffer), remastered sound effects and new menu/game themes, plus the
  Protection Aura / Helper Bot gifts (see
  [docs/ENHANCEMENTS.md](docs/ENHANCEMENTS.md) and the canonical
  [docs/SHIPPED_PROFILE.md](docs/SHIPPED_PROFILE.md))
- Pure-logic game core (`core/`) with parity tests, separate from the
  macroquad presentation layer (`game/`)
- Landscape orientation, touch + keyboard controls; menus are pointer-only
- One **universal APK**: `arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86` in a single file
- minSdk 21 (Android 5.0), targetSdk 35
- Signed APKs build in GitHub Actions — no local Android toolchain needed
- Sound effects shipped as OGG Vorbis (converted at build time from committed
  WAV masters)

## Getting the game

1. Open the [Releases](https://github.com/Albraa776/Loyal-Defender/releases) page
   (or the latest CI run's artifacts).
2. Download `Loyal-Defender-v<version>.apk`.
3. On your Android device, allow *Install unknown apps* for your file manager
   or browser, then tap the APK to install.
4. Works on Android 5.0+ (arm64 / armv7 devices, and x86/x86_64 emulators).

> **Updating from v1.0.0?** That build packaged the native library under the
> wrong name and crashes on launch (Android 9 logcat: `couldn't find
> "libloyaldefender.so"`). Install v1.0.1 or newer over it; the version code is
> higher, so it replaces the broken install normally. v1.1.0 is version code 4
> and updates over any earlier build in place. See [CHANGELOG.md](CHANGELOG.md)
> for the release history and [docs/ENHANCEMENTS.md](docs/ENHANCEMENTS.md) for
> details.

## Controls

| Action            | Touch                                   | Desktop (mouse / keyboard) |
| ----------------- | --------------------------------------- | -------------------------- |
| Fire rockets      | short tap anywhere                      | left mouse click           |
| Walk              | hold away from the gun                  | arrows / A D               |
| Jump              | swipe                                   | W / Up / Space             |
| Dig tunnel        | hold on the gun, then drag              | S / Down (hold)            |
| Pause             | on-screen button / Back key             | Esc / P                    |

Notes:

- **There is no desktop fire key.** Rockets fire from a pointer tap/click;
  **Space is the jump** key (alongside `W` / `Up`).
- **Menus are pointer-only.** There is no D-pad/keyboard focus traversal yet,
  so entering a match from the menu needs touch or a mouse.
- A second finger's short tap fires while another finger holds to walk.

(Bindings are implemented in `game/src/input.rs`; the original game's controls
are described in [docs/GAME_SPEC.md](docs/GAME_SPEC.md).)

## Building

**Do not build the APK locally.** All APK builds run on GitHub Actions:

- Push to `main` or open a PR → `.github/workflows/validate.yml` runs
  formatting, clippy (warnings denied), and the full workspace test suite.
- Push to `main`, push a `v*` tag, or trigger manually →
  `.github/workflows/release.yml` builds the signed universal APK and a source
  ZIP, uploads both as artifacts, and attaches them to a GitHub Release on tags.

Details, including the asset pipeline and the one-time keystore story, are in
[docs/BUILD.md](docs/BUILD.md). Release/tag conventions are in
[docs/RELEASING.md](docs/RELEASING.md).

All formatting, lint, tests, Android builds, and emulator validation for this
release are run in GitHub Actions; see [docs/BUILD.md](docs/BUILD.md).

## Signing (intentionally public keystore)

The repo contains `branding/loyal-defender.keystore` and
`branding/keystore.properties` **on purpose**. The APK is distributed by
sideloading, not via an app store. Android requires that updates be signed
with the same key as the installed build, so the project uses a stable,
self-signed, **publicly committed** keystore:

- alias: `loyaldefender`
- password: `loyal-defender-public-keystore`
- validity: 30 years, RSA 2048 (PKCS12)

This is not a secret and must never be treated as one. It exists so that:

1. Anyone can verify an APK's signature and produce a build the platform will
   accept, and
2. Installing a newer APK updates an existing installation instead of
   conflicting with it.

The CI build is the release artifact; the committed key makes its signature
checkable by anyone, but it is not a claim of bit-for-bit reproducible output.

## Credits

- Original game: **Air Attack** by LogiSoft / FourPixels
  (`dk.logisoft.airattackfull`) — this project is a fan remake; the original
  game and its art remain the property of their authors.
- **Code**: MIT licensed (see [LICENSE](LICENSE)). Written from scratch in Rust.
- **Enhanced art**: where assets are derived or enhanced from the original APK,
  they are used in a non-commercial fan-remake context; all trademarks and
  original artwork rights remain with LogiSoft / FourPixels. If you are a
  rights holder and want assets removed, please open an issue.
- Built with [macroquad](https://macroquad.rs) / [miniquad](https://github.com/not-fl3/miniquad),
  packaged with [cargo-quad-apk](https://github.com/not-fl3/cargo-quad-apk)
  (macroquad's own Android packaging tool).

## Repository layout

```
loyal-defender/
├── core/            # pure game logic crate (no I/O), parity-tested
├── game/            # macroquad app crate; Android entry point + assets
├── branding/        # icon.png (app icon), keystore + signing properties
├── docs/            # game spec, shipped profile, build/release notes
├── scripts/         # CI helper scripts (asset prep, icon mipmaps)
├── version.properties   # single source of truth for app version
├── CHANGELOG.md     # release history
├── ASSETS.md        # asset sources and licensing
└── .github/workflows/   # validate.yml (PR gate), release.yml (APK + ZIP)
```

## Documentation

- [CHANGELOG.md](CHANGELOG.md) — what changed in each release.
- [docs/SHIPPED_PROFILE.md](docs/SHIPPED_PROFILE.md) — the canonical description
  of what v1.1.0 actually ships.
- [docs/GAME_SPEC.md](docs/GAME_SPEC.md) — the original Air Attack behavior
  specification.
- [docs/ENHANCEMENTS.md](docs/ENHANCEMENTS.md) — deliberate deltas from the
  original.
- [ASSETS.md](ASSETS.md) — asset provenance and licensing.
