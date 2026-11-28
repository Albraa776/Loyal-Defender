# Building Loyal Defender

There are two kinds of builds in this project, and they have different rules.

## Local development (host-only, no Android toolchain)

Allowed and encouraged on your machine:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace
cargo test --workspace      # includes the core parity suite
```

Nothing here needs the Android SDK/NDK. `core/` is pure logic;
`game/` compiles for the host so you can `cargo run` it for desktop debugging
if you like (not shipped anywhere).

## APK builds: CI only

**Building the APK locally is not supported.** All APK packaging happens in
GitHub Actions (`.github/workflows/release.yml`), on `ubuntu-latest`. This
keeps every release reproducible and avoids requiring contributors to install
a matching NDK/SDK.

### Pipeline overview

`release.yml` runs on every push to `main`, on `v*` tags, and via
`workflow_dispatch`:

1. **Checkout + toolchain**
   - JDK 21 (Temurin), Rust stable + all 4 Android targets
     `aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`,
     `i686-linux-android`
   - 64-bit Android targets pass `-C link-arg=-z -C link-arg=max-page-size=16384`
     for Android 15/16 16 KB page-size compatibility.
   - `libasound2-dev` + `pkg-config` are installed on Ubuntu for desktop audio
     compilation (`macroquad` `audio` feature).
   - Android SDK + NDK come **preinstalled** on `ubuntu-latest` runners.
   - `cargo install --git https://github.com/not-fl3/cargo-quad-apk` (pinned
     commit) with [Swatinem/rust-cache@v2](https://github.com/Swatinem/rust-cache)
     caching; the installed binary is additionally cached via `actions/cache`.

2. **Compile sanity** — `cargo check --workspace` fails fast before packaging.

3. **Asset preparation** (`scripts/prepare_assets.sh`, see below) — WAV→OGG
   conversion and icon mipmaps into the staging locations the packager reads.

4. **Packaging** — `cargo quad-apk build --package loyaldefender --release --nosign`
   produces a single universal APK containing all four ABIs with
   `libloyaldefender.so`, configured via `[package.metadata.android]` in
   `game/Cargo.toml` (see [APP_PACKAGING_NOTES.md](APP_PACKAGING_NOTES.md)).

5. **Re-dex, align, sign & verify** — CI re-dexes the compiled Java glue with
   `d8 --no-desugaring --min-api 21` (producing DEX 035 compatible with Android
   5.0–16 instead of cargo-quad-apk's hardcoded API 26), re-runs `zipalign`,
   signs with `apksigner sign --min-sdk-version 21` using the committed public
   keystore (`branding/loyal-defender.keystore`), runs an automated APK
   integrity check (manifest, `exported=true`, `extractNativeLibs=true`, all 4
   ABIs `libloyaldefender.so`, 16 KB ELF LOAD alignment, DEX 035, 82 PNGs / 32
   OGGs), and boots the APK on an Android 9 (API 28) emulator smoke test.

6. **Outputs** —
   `Loyal-Defender-v{VERSION_NAME}.apk` and
   `Loyal-Defender-source-v{VERSION_NAME}.zip` (a `git archive` of HEAD —
   tracked files only, so CI-generated `.ogg` files, mipmaps and build
   outputs are never included). Both upload as workflow artifacts
   (`actions/upload-artifact@v4`); on `v*` tags they are also attached to a
   GitHub Release.

### Why cargo-quad-apk

We evaluated, in order:

1. **xbuild** (rust-mobile) — clean UX, but the repository itself is marked
   *unmaintained*. Rejected.
2. **cargo-apk 0.9.7** (rust-mobile, ex android-ndk-rs) — well maintained, but
   it packages `android.app.NativeActivity` and cannot inject the Java glue
   miniquad/macroquad needs (miniquad's Android backend requires the generated
   `quad.native.QuadNative` Java class + `classes.dex` and an injected
   `quad_main` export — cargo-apk has no dex/java step at all). Rejected for
   this project.
3. **cargo-quad-apk** (not-fl3/cargo-quad-apk) — macroquad's own packaging
   tool ("glue between Rust and Android"). Purpose-built for miniquad: it
   generates and compiles the Java glue, dexes it, assembles the universal APK
   (aapt2 + d8 + zipalign), and is actively maintained (2025–2026 commits
   modernized it to aapt2, API 36, JDK 17 and NDK 29). **Chosen**, installed
   from a pinned git commit (`d411c8fe1c08339e46d7dc6b40ac04ea5e3a01b6`).
4. Manual cargo-ndk + aapt2/d8 assembly — unnecessary while cargo-quad-apk
   works; kept here as the documented fallback if it ever breaks.

The tool signs only with an auto-generated *debug* keystore, so CI builds with
`--nosign` and signs the aligned APK afterwards with `apksigner` using the
committed public release keystore (next section).

## Version single source of truth

`version.properties` (repo root) holds `VERSION_NAME` and `VERSION_CODE`.
CI reads it to name the APK/ZIP and to cross-check the versions declared in
`game/Cargo.toml` (`[package] version` and
`[package.metadata.android] version_name` / `version_code`). A version
mismatch fails the build. When bumping the version, update all of them in one
commit (see [CONTRIBUTING.md](../CONTRIBUTING.md)).

## Assets pipeline (CI)

- **Audio**: WAV masters are committed under `game/assets/sfx/*.wav` and are
  the only audio files in git. Before packaging, `scripts/prepare_assets.sh`
  converts each to OGG Vorbis (quality 5) with ffmpeg **in the CI working
  copy** and removes the WAVs from that copy, so the APK ships only
  `sfx/*.ogg`. The generated `.ogg` files are git-ignored; the committed WAV
  masters are untouched and the source ZIP (from `git archive HEAD`) never
  contains them. Game code must load sounds as `sfx/<name>.ogg` (see
  [APP_PACKAGING_NOTES.md](APP_PACKAGING_NOTES.md)).

- **Icons**: `scripts/prepare_assets.sh` (run in CI) expands the single
  committed `branding/icon.png` into Android resources under `game/res/`:
  legacy launcher mipmaps (`mipmap-mdpi` … `mipmap-xxxhdpi`) plus an adaptive
  icon for Android 8.0+ (`mipmap-anydpi-v26/ic_launcher.xml` with a
  108dp-scale foreground layer in `mipmap-*` and a solid-color background in
  `res/values/colors.xml`). ImageMagick (`magick`/`convert`) does the scaling;
  `game/res/` is git-ignored — it is a build product.

- **Keystore**: committed, intentionally public (see
  [branding/keystore.properties](../branding/keystore.properties) and the
  README). No GitHub secrets are required for signing.

## rust-anything gate (validate.yml)

`validate.yml` includes an optional job that runs the
[`erkamyaman/rust-anything`](https://github.com/erkamyaman/rust-anything)
composite action (`crates: core`, blocking). It only runs when the repo
contains the file `core/.rust-anything-gate-enabled`, because the
rust-anything *gate* checks against artifacts produced by its
`record`/`go` workflow (recorded original-program cases + bridge units).
Those artifacts are produced interactively by the porting agent and may not
be committed to this repository.

- If the `core/` porting agent commits the bridge/recorded artifacts, add the
  marker file `core/.rust-anything-gate-enabled` and the gate becomes a
  blocking CI check.
- Until then the **authoritative behavior gate is the parity suite**:
  `cargo test --workspace` in `validate.yml`.
