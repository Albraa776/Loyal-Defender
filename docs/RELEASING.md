# Releasing Loyal Defender

Releases are fully automated. There is no manual build or manual signing.

## What triggers a release

`.github/workflows/release.yml` runs on:

| Trigger                       | Artifacts | GitHub Release |
| ----------------------------- | --------- | -------------- |
| push to `main`                | yes       | no             |
| `workflow_dispatch` (manual)  | yes       | no             |
| push of tag `v*`              | yes       | **yes**        |

Every run uploads:

- `Loyal-Defender-v{VERSION_NAME}.apk` — signed universal APK
  (arm64-v8a + armeabi-v7a + x86_64 + x86)
- `Loyal-Defender-source-v{VERSION_NAME}.zip` — source archive (`git archive`
  of HEAD; tracked files only)

Tag runs additionally publish a GitHub Release with both files attached.

## Cut a release

1. Make sure `main` is green on the latest `validate.yml` run.
2. Bump the version (if needed) in **one commit**:
   - `version.properties` → `VERSION_NAME` / `VERSION_CODE`
   - `game/Cargo.toml` → `[package] version` and
     `[package.metadata.android]` `version_name` / `version_code`
   (CI fails the release if these disagree.)
3. Tag and push:

   ```sh
   git tag v1.1.0        # must match VERSION_NAME after the leading "v"
   git push origin v1.1.0
   ```

4. Wait for `release.yml` to finish; the release appears under
   <https://github.com/Albraa776/Loyal-Defender/releases> with the APK and
   source ZIP attached. Tag builds additionally gate on the emulator smoke-test
   matrix (see [BUILD.md](BUILD.md)): the **six blocking legs**
   (API 21 / 22 / 28 / 30 / 34 / 35) must pass before the GitHub Release is
   published. The API 36 leg still runs and reports, but an environment OOM in
   its hosted-runner guest does not block publishing.
5. Smoke-test: install the APK over the previous version on a real device
   (must update in place — that is what the public keystore guarantees, plus a
   strictly increasing `VERSION_CODE`: **1.1.0/code 4** updates over any earlier
   build) and start a game. If it installs and boots, the release is good.

## Tag/version convention

- Tags are `v` + `VERSION_NAME`, e.g. `v1.1.0`. The workflow verifies the tag
  matches `version.properties` on tag builds.
- `VERSION_CODE` must strictly increase with every release; `VERSION_NAME`
  follows semver-ish `MAJOR.MINOR.PATCH`. The current release is **1.1.0**,
  version code **4**.

## Signing notes

- APK signing uses the committed public keystore
  (`branding/loyal-defender.keystore`, alias `loyaldefender`), so anyone can
  verify a build's signature and produce an installable update. This is **not**
  a claim that an independently built APK is byte-for-byte identical; toolchain
  and packaging differences can change the output.
- Never rotate the keystore casually: rotating breaks "update over previous
  install" for every existing user. The current key is valid for 30 years.
