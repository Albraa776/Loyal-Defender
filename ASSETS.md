# Assets and licensing

Loyal Defender is an open-source **fan remake** of Air Attack. The code is
MIT-licensed; the art, audio and font have their own provenance, described
below. The project is not affiliated with, endorsed by, or distributed on
behalf of LogiSoft / FourPixels.

## Code

All Rust source in `core/` and `game/`, plus the CI scripts, is released under
the MIT license in [LICENSE](LICENSE).

## Art — `game/assets/art/`, `branding/icon.png`

- `game/assets/art/` holds the PNG art set: terrain and background, aircraft,
  ground units, bombs and projectiles, UI buttons, and FX sprites.
- Many sprites are derived from or redrawn to match the original Air Attack
  artwork. The modern FX sprites and the scene-emblem icon
  (`branding/icon.png`) were authored for this remake.
- **Original Air Attack artwork and trademarks remain the property of LogiSoft /
  FourPixels.** They are used here in a non-commercial fan-remake context. If you
  are a rights holder and want an asset removed, please open an issue.
- All runtime art **must be PNG** (macroquad's image build enables only the PNG
  decoder; JPEGs panic on decode). CI fails if a JPEG reaches the APK.

## Audio — `game/assets/sfx/`

- The committed audio masters are **WAV** files under `game/assets/sfx/`. CI
  converts them to OGG Vorbis and removes the WAVs from the packaging copy, so
  the APK ships only `sfx/*.ogg`. Never commit the generated `.ogg` files.
- v1.1.0 replaces all 30 existing sound effects with remastered versions and adds
  `plane_hit` and `plane_debris` (32 SFX), plus the two lazy theme loops
  (`menu_theme_loop`, `game_theme_loop`). All 34 ship as `.ogg` in the APK.
  dedicated `plane_hit` and `plane_debris` cues.
- The menu and game themes are 24 s and 32 s loops, loaded lazily to limit memory
  use on low-RAM devices.
- The audio was remastered/re-created for this fan remake. Original Air Attack
  sounds remain the property of their authors; the same non-commercial
  fan-remake context and removal policy apply.

## Font — `game/assets/font/joystix.otf`

The UI uses the Joystix arcade-style font by Raymond Larabie (Typodermic Fonts),
included as distributed by its original author. Joystix is free for personal and
commercial use; keep the font's own distribution terms/credit with any reuse.
The font file is not relicensed by this project's MIT license.
outside this project.

## Icon

`branding/icon.png` (512×512 RGBA) is the single committed icon source. CI
(`scripts/prepare_assets.sh`) expands it into legacy launcher mipmaps and
adaptive-icon foreground/background **PNG** layers under `game/res/`.
`game/res/` is a generated build product and is git-ignored; do not commit it.

## Generated files (not committed)

- `target/` build output
- `game/res/` icon resources
- `game/assets/sfx/*.ogg`
- packaged APKs and source ZIPs

## Reporting an asset concern

Open an issue in the repository with the asset path and the concern. Rights
holders can request removal and the asset will be replaced or removed.
