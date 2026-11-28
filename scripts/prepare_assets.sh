#!/usr/bin/env bash
# prepare_assets.sh — CI-only asset staging for the Android APK build.
#
# Run from the repository root BEFORE `cargo quad-apk build`:
#   ./scripts/prepare_assets.sh
#
# What it does:
#   1. Audio: converts every committed WAV master in game/assets/sfx/*.wav to
#      OGG Vorbis (quality 5) with ffmpeg, placing game/assets/sfx/<name>.ogg
#      next to it, then REMOVES the .wav files from the working copy so the
#      APK ships only the compressed OGG files. The committed WAV masters in
#      git are untouched (this only mutates the CI working copy; the source
#      ZIP is produced with `git archive HEAD` and never sees them).
#   2. Icons: expands branding/icon.png into the Android resource set the
#      packager reads via `res = "res/"` in game/Cargo.toml:
#        - legacy launcher mipmaps: res/mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher.png
#        - adaptive icon (Android 8.0+): res/mipmap-anydpi-v26/ic_launcher.xml
#          with a 108dp foreground layer in res/mipmap-* and a solid-color
#          background declared in res/values/ic_launcher_background.xml
#      game/res/ is a generated build product and is git-ignored.
#
# Requirements: ffmpeg, ImageMagick (magick or convert), xmllint not needed.
# Fails loudly if branding/icon.png is missing.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ICON_SRC="$REPO_ROOT/branding/icon.png"
SFX_DIR="$REPO_ROOT/game/assets/sfx"
RES_DIR="$REPO_ROOT/game/res"

log() { printf '[prepare_assets] %s\n' "$*"; }
fail() { printf '[prepare_assets] ERROR: %s\n' "$*" >&2; exit 1; }

# ---------------------------------------------------------------------------
# Tool detection
# ---------------------------------------------------------------------------
if command -v ffmpeg >/dev/null 2>&1; then
  FFMPEG=ffmpeg
else
  fail "ffmpeg not found in PATH"
fi

if command -v magick >/dev/null 2>&1; then
  IMAGEMAGICK=magick
elif command -v convert >/dev/null 2>&1; then
  IMAGEMAGICK=convert
else
  fail "ImageMagick (magick or convert) not found in PATH"
fi

[ -f "$ICON_SRC" ] || fail "branding/icon.png not found at $ICON_SRC"

# ---------------------------------------------------------------------------
# 1. Audio: WAV masters -> OGG (Vorbis q5)
# ---------------------------------------------------------------------------
shopt -s nullglob
wav_count=0
for wav in "$SFX_DIR"/*.wav; do
  base="$(basename "$wav" .wav)"
  ogg="$SFX_DIR/$base.ogg"
  log "converting $wav -> $ogg"
  # -vn: no cover art; -q:a 5: Vorbis quality 5 (~160 kbps)
  "$FFMPEG" -hide_banner -loglevel error -y -i "$wav" -vn -c:a libvorbis -q:a 5 "$ogg"
  rm -f "$wav"
  wav_count=$((wav_count + 1))
done
shopt -u nullglob

if [ "$wav_count" -eq 0 ]; then
  log "note: no WAV masters found in $SFX_DIR (nothing to convert)"
else
  log "converted $wav_count sound effect(s) to OGG"
fi

# ---------------------------------------------------------------------------
# 2. Icons: branding/icon.png -> game/res resource set
# ---------------------------------------------------------------------------
# Legacy launcher icon sizes (48dp base):
#   mdpi 48, hdpi 72, xhdpi 96, xxhdpi 144, xxxhdpi 192
# Adaptive icon layers canvas (108dp):
#   mdpi 108, hdpi 162, xhdpi 216, xxhdpi 324, xxxhdpi 432
# The app artwork must sit inside the adaptive-icon "safe zone": the inner
# ~66dp (61%) circle. We scale the source to 61% of the foreground canvas and
# center it on a transparent background.
# NOTE on the adaptive-icon background: cargo-quad-apk links the user res dir
# with `aapt2 link -R` (overlay semantics). Overlay resource tables may only
# OVERRIDE existing value resources, so defining a new <color> value resource
# here makes aapt2 fail with "does not override an existing resource". File
# resources (bitmaps) are allowed to be new in overlays, hence the background
# is shipped as a solid-color PNG per density (mipmap-*/ic_launcher_background.png).
DENSITIES=(mdpi hdpi xhdpi xxhdpi xxxhdpi)
declare -A LEGACY_SIZE=( [mdpi]=48  [hdpi]=72  [xhdpi]=96  [xxhdpi]=144  [xxxhdpi]=192 )
declare -A FOREGROUND_SIZE=( [mdpi]=108 [hdpi]=162 [xhdpi]=216 [xxhdpi]=324 [xxxhdpi]=432 )

rm -rf "$RES_DIR"
mkdir -p "$RES_DIR/mipmap-anydpi-v26"

for d in "${DENSITIES[@]}"; do
  mkdir -p "$RES_DIR/mipmap-$d"

  # Legacy icon (used below Android 8.0 and in some launchers/settings)
  "$IMAGEMAGICK" "$ICON_SRC" -resize "${LEGACY_SIZE[$d]}x${LEGACY_SIZE[$d]}!" \
    "$RES_DIR/mipmap-$d/ic_launcher.png"

  # Adaptive icon foreground: source scaled into the 61% safe zone,
  # centered on a fully transparent canvas.
  fg_canvas="${FOREGROUND_SIZE[$d]}"
  fg_inner=$(( fg_canvas * 61 / 100 ))
  "$IMAGEMAGICK" "$ICON_SRC" -resize "${fg_inner}x${fg_inner}" \
    -background none -gravity center -extent "${fg_canvas}x${fg_canvas}" \
    "$RES_DIR/mipmap-$d/ic_launcher_foreground.png"

  # Adaptive icon background: flat dark blue matching the icon artwork,
  # shipped as a solid-color bitmap (see NOTE above re: aapt2 overlays).
  "$IMAGEMAGICK" -size "${fg_canvas}x${fg_canvas}" canvas:'#122050' \
    "$RES_DIR/mipmap-$d/ic_launcher_background.png"

  log "generated mipmaps for $d"
done

# Adaptive icon descriptor (Android 8.0+ picks this automatically).
cat > "$RES_DIR/mipmap-anydpi-v26/ic_launcher.xml" <<'XML'
<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@mipmap/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
</adaptive-icon>
XML

log "icon resources written to $RES_DIR"
log "done"
