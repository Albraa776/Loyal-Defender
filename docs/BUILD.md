# Building Loyal Defender

All formatting, lint, tests, Android packaging, and emulator validation run in
GitHub Actions. Do not build or execute the game locally for release evidence.

**Building the APK locally is not supported.** All APK packaging happens in
GitHub Actions (`.github/workflows/release.yml`), on `ubuntu-latest`. This keeps
the build environment consistent and avoids requiring contributors to install a
matching NDK/SDK. It does **not** imply bit-for-bit reproducible APK output.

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
   keystore (`branding/loyal-defender.keystore`), and runs an automated APK
   integrity check (manifest, `exported=true`, `extractNativeLibs=true`, all 4
   ABIs `libloyaldefender.so`, 16 KB ELF LOAD alignment, DEX 035, the expected
   PNG/OGG asset set, and the Java/dex `loyaldefender` + `loadLibrary` strings).
   The check fails closed: a missing or mismatched artifact stops the release.

6. **Emulator smoke-test matrix** — the signed APK boots on seven emulator legs:
   six blocking legs plus one advisory leg
   (reactivecircus/android-emulator-runner@v2, KVM udev rule for hardware
   acceleration, `fail-fast: false` so every leg always runs):

   | API | Image                     | Display          | Purpose                                  |
   | --- | ------------------------- | ---------------- | ---------------------------------------- |
   | 21  | default, x86              | 640×360 @ 160 dpi | declared minSdk and legacy verifier     |
   | 22  | default, x86              | 640×360 @ 160 dpi | previous low-API baseline                |
   | 28  | default, x86_64           | 640×360 @ 160 dpi | Android 9 compatibility                  |
   | 30  | google_apis, x86_64       | 640×360 @ 160 dpi | Android 11 platform transition           |
   | 34  | google_apis, x86_64       | 1280×720 @ 320 dpi | Android 14 and high-density rendering    |
   | 35  | google_apis_ps16k, x86_64 | 640×360 @ 160 dpi | Android 15 with 16 KB system pages      |
   | 36  | google_apis_ps16k, x86_64 | 640×360 @ 160 dpi | Android 16 with 16 KB system pages      |

   `scripts/android_smoke_test.sh` drives the real UI on each leg: Welcome →
   SETTINGS → toggle PARTICLES → Back → PLAY → EASY → fire a rocket. After
   every scripted tap it screenshots the device and asserts the screen actually
   changed. Comparison runs inside the **content band** the game actually
   paints (derived once from the first frame; some emulator/API combinations
   return the physical panel frame with the landscape surface letterboxed
   inside it) using pure-stdlib `scripts/png_band_ae.py` — no ImageMagick on
   the emulator jobs. It configures explicit landscape emulated displays,
   re-derives tap coordinates from the app's own layout math (a held synthetic
   swipe with an instant-tap fallback, because some API levels coalesce
   injected down+up), asserts the persisted particle setting before and after
   a process restart via `adb root` (emulator images only — the release APK is
   not debuggable), then installs the latest published APK, creates real save
   data, updates it in place to the candidate, and confirms that save data
   still loads. It scans logcat for
   `FATAL EXCEPTION | UnsatisfiedLinkError | SIGSEGV | SIGABRT | panicked at | EGL_BAD`
   and classifies a gone-process run with `lowmemorykiller` activity but no app
   fatal line as an explicit environment-OOM failure.
   Per-API logcat diagnostics are uploaded for every emulator leg. APK and
   source workflow artifacts are unapproved build outputs until all required
   checks pass; publishing on `v*` tags requires all six blocking legs (API
   21/22/28/30/34/35) green. The API 36 leg still runs and reports, but an
   environment OOM in its `google_apis_ps16k` guest on hosted runners
   (`lowmemorykiller` storm; the same 16 KB loader path as API 35, which stays
   blocking) does not block publishing.

7. **Outputs** —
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

### Java glue injection (Back button, notch padding)

`game/quad.toml` registers `game/android/main_activity_inject.java`, which
cargo-quad-apk splices into miniquad's `MainActivity.java` before javac
(mechanism + slot names verified from the pinned commit's
`src/ops/build/preprocessor.rs` and `src/ops/build/util.rs`; see
[APP_PACKAGING_NOTES.md](APP_PACKAGING_NOTES.md)). Two behaviors come from it:

- **Back button stays inside the game.** miniquad's default `onBackPressed`
  calls `super.onBackPressed()`, which finishes the activity mid-match. The
  injected `dispatchKeyEvent` override intercepts `KEYCODE_BACK`, forwards it
  to the game surface (miniquad maps it to `KeyCode::Back`), and consumes it;
  Rust pauses/navigates on Back exactly like the pause key. On the Welcome
  screen a second Back within 2.5 s exits (first press arms with a hint) —
  Android builds have no on-screen Exit button.
- **Display-cutout padding.** miniquad's ResizingLayout pads only system-bar
  insets; the injection also pads `WindowInsets.Type.displayCutout()` (API 30+)
  / `getDisplayCutout()` (API 28–29) so the HUD/title never sit under the
  notch on 19.5:9 phones.

### Device caveats

- **Split-screen**: entering split-screen resizes the window without
  restarting the activity (the packager hardcodes
  `android:configChanges="orientation|keyboardHidden|screenSize"`); the world
  re-adapts to the viewport drift in place - menus rebuild, and an active match
  keeps running at the settled size (v1.1.0 no longer restarts it).
  `smallestScreenSize` cannot be added to the activity
  attributes (duplicate `configChanges` attribute = aapt2 error).
- **Menus are pointer-only**: no D-pad/keyboard focus traversal yet; Android
  TV remote navigation is future work. The Back key works everywhere.

## Version single source of truth

`version.properties` (repo root) holds `VERSION_NAME` and `VERSION_CODE`.
The current release is **1.1.0** (version code **4**). CI reads the file to name
the APK/ZIP and to cross-check the versions declared in `game/Cargo.toml`
(`[package] version` and `[package.metadata.android]` `version_name` /
`version_code`). A version mismatch fails the build (fail-closed). When bumping
the version, update all of them in one commit (see
[CONTRIBUTING.md](../CONTRIBUTING.md)).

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
  108dp-scale `ic_launcher_foreground.png` in `mipmap-*` and a solid-color
  `ic_launcher_background.png` per density). The background is a **bitmap**, not
  a `res/values/colors.xml` entry: cargo-quad-apk overlays the user resource
  directory with `aapt2 link -R`, and an overlay may add new file resources but
  cannot define a new value resource. ImageMagick (`magick`/`convert`) does the
  scaling; `game/res/` is git-ignored — it is a build product.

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
- Until then the **authoritative behavior gate is `cargo test --workspace`** in
  `validate.yml`, which includes the replayed core parity subset. The harness has
  882 recorded cases, ~612 with results; not all are replayed. No CI claim here
  says otherwise.
