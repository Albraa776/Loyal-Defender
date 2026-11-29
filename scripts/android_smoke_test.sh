#!/usr/bin/env bash
# End-to-end Android emulator smoke test (invoked by .github/workflows/release.yml).
#
# Installs the signed APK, launches MainActivity, and drives the real UI:
#   Welcome -> SETTINGS -> toggle PARTICLES (persist save.json) -> Back
#   -> PLAY -> EASY (match starts) -> fire a rocket
# After every scripted tap it captures `adb exec-out screencap -p` and asserts
# the screen actually CHANGED (ImageMagick `compare -metric AE` with a fuzz
# margin, vs the previous frame) so dead taps / wrong coordinates fail loudly.
# Finally asserts the persisted save.json (via adb root — emulator images only,
# the release APK is not debuggable) and scans logcat once for fatal errors.
set -euo pipefail

PKG="io.github.albraa776.loyaldefender"

emit_err() {
  local msg="$1"
  local enc
  enc="$(printf '%s' "$msg" | tail -c 3500 | python3 -c "import sys; print(sys.stdin.read().replace('%','%25').replace('\r','').replace('\n','%0A'))")"
  echo "::error::$enc"
}

APK="$(ls artifacts/Loyal-Defender-v*.apk | head -1)"
if [ ! -f "$APK" ]; then
  emit_err "No APK found in artifacts/"
  exit 1
fi

# Emulator images expose a portrait-native panel. Override the display before
# launch so automated input uses an explicit landscape coordinate space.
TEST_SCREEN_SIZE="${TEST_SCREEN_SIZE:-640x360}"
TEST_SCREEN_DENSITY="${TEST_SCREEN_DENSITY:-160}"
adb shell wm size "$TEST_SCREEN_SIZE" >/dev/null
adb shell wm density "$TEST_SCREEN_DENSITY" >/dev/null
# AVD hardware profiles start in portrait, and resizing the logical display does
# not reliably rotate the shell input coordinate space. Lock the user rotation
# to ROTATION_90 (landscape for the emulator's portrait-native panel).
adb shell settings put system accelerometer_rotation 0
adb shell settings put system user_rotation 1
sleep 2

REL="$(adb shell getprop ro.build.version.release | tr -d '\r\n')"
SDK="$(adb shell getprop ro.build.version.sdk | tr -d '\r\n')"
echo "Installing $APK on Android $REL (API $SDK)"
mkdir -p test-results
LOGCAT_FILE="test-results/logcat-api${SDK}.txt"
capture_final_logcat() {
  local status=$?
  timeout 15s adb logcat -d -t 2000 -v threadtime > "$LOGCAT_FILE" 2>/dev/null || true
  if [ ! -s "$LOGCAT_FILE" ]; then
    echo "::warning::No logcat data captured for Android API $SDK"
    if [ "$status" -eq 0 ]; then
      status=1
    fi
  fi
  exit "$status"
}
trap capture_final_logcat EXIT
if ! INSTALL_OUT="$(adb install -r "$APK" 2>&1)"; then
  emit_err "adb install failed on Android $REL (API $SDK): $INSTALL_OUT"
  exit 1
fi
# This job verifies a clean first launch; later steps explicitly exercise saved
# settings across process death. Upgrade continuity is checked separately.
adb shell pm clear "$PKG" >/dev/null
adb logcat -c

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

# Absolute-difference pixel count between two PNGs (ImageMagick compare AE).
# $1 = fuzz percent, $2 $3 = files. Works with IM7 (magick) and IM6 (compare).
# UNQUOTED on use: "magick compare" must word-split into two commands.
AE_COUNT="$(command -v magick >/dev/null 2>&1 && echo 'magick compare' || echo 'compare')"
FATAL_RE="FATAL EXCEPTION|UnsatisfiedLinkError|SIGSEGV|SIGABRT|panicked at|EGL_BAD"
# Android 5.0's x86 emulator emits this recoverable renderer diagnostic while
# creating its initial EGL sync object. Exclude only that platform-generated
# EGL_BAD_ATTRIBUTE line; EGL errors from the app and all other fatal patterns
# remain failures.
IGNORED_EGL_RE="E/EGL_emulation.*eglCreateSyncKHR.*EGL_BAD_ATTRIBUTE"

check_fatal_logcat() {
  local stage="$1"
  local log
  local fatal
  log="$(adb logcat -d 2>/dev/null || true)"
  fatal="$(echo "$log" | grep -E "$FATAL_RE" | grep -Ev "$IGNORED_EGL_RE" || true)"
  if [ -n "$fatal" ]; then
    local tail
    tail="$(echo "$fatal" | tail -n 60 || true)"
    emit_err "Fatal error in Android $REL logcat after $stage: $tail"
    exit 1
  fi
}

check_pid() {
  local stage="$1"
  local pid
  pid="$(adb shell pidof "$PKG" 2>/dev/null | tr -d '\r\n' || true)"
  if [ -z "$pid" ]; then
    check_fatal_logcat "$stage (process gone)"
    emit_err "App exited during $stage on Android $REL (API $SDK) with no fatal logcat line — aborting."
    exit 1
  fi
  echo "$pid"
}

assert_particles() {
  local want="$1"
  local save
  save="$(adb shell "cat '/data/user/0/$PKG/files/save.json' 2>/dev/null || cat '/data/data/$PKG/files/save.json' 2>/dev/null" | tr -d '\r')"
  if ! printf '%s' "$save" | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d["settings"]["particles"] is (sys.argv[1] == "true")' "$want"; then
    emit_err "Expected persisted particles=$want in save.json on Android $REL (API $SDK); observed: $save"
    exit 1
  fi
  echo "save.json particles=$want verified"
}

screencap() {
  adb exec-out screencap -p > "$1" || true
}

# `adb input tap` can inject down and up in the same frame. Macroquad exposes
# phase changes frame-by-frame, so hold each automated tap long enough for the
# app to observe the pressed state before release.
tap_screen() {
  local x="$1" y="$2" tx ty
  case "${TAP_ROTATION:-0}" in
    90) tx="$y"; ty="$((LW - x))" ;;
    180) tx="$((LW - x))"; ty="$((LH - y))" ;;
    270) tx="$((LH - y))"; ty="$x" ;;
    *) tx="$x"; ty="$y" ;;
  esac
  case "${INPUT_MODE:-touchscreen-swipe}" in
    mouse) adb shell input mouse tap "$tx" "$ty" ;;
    tap) adb shell input tap "$tx" "$ty" ;;
    *) adb shell input touchscreen swipe "$tx" "$ty" "$tx" "$ty" 160 ;;
  esac
}

# Assert two frames differ by at least $2 AE pixels (fuzz $3%); "$1" names the
# transition. Menu transitions (dim overlays appear/disappear) change nearly
# every pixel; the fire step asserts a small absolute count (rocket + flash).
assert_changed() {
  local stage="$1" min_ae="$2" fuzz="$3" before="$4" after="$5"
  local ae_raw ae
  ae_raw="$($AE_COUNT -metric AE -fuzz "$fuzz" "$before" "$after" null: 2>&1 | tail -n 1 || true)"
  ae="$(echo "$ae_raw" | grep -Eo '[0-9]+' | head -n 1 || true)"
  if [ -z "$ae" ]; then
    emit_err "Screen capture for '$stage' is not a comparable PNG (compare output: '$ae_raw')"
    exit 1
  fi
  if [ "$ae" -lt "$min_ae" ]; then
    emit_err "'$stage' tap had no visible effect on Android $REL: only $ae pixels changed (need >= $min_ae, fuzz $fuzz%). Wrong tap coordinates or stuck UI?"
    exit 1
  fi
  echo "[$stage] AE=$ae (min $min_ae, fuzz $fuzz%)"
}

# Launch + loading gate -------------------------------------------------------
START_OUT="$(adb shell am start -W -n "$PKG/.MainActivity" 2>&1 || true)"
echo "$START_OUT"
sleep 12

PID1="$(check_pid "launch")"
check_fatal_logcat "launch"

# ---------------------------------------------------------------------------
# Tap geometry, re-derived from game/src/app.rs button_row() + ui.rs ui_scale()
# (this mirrors the code, so the test breaks loudly if the layout changes).
# Logical screen = physical/density; fractions are preserved so we compute in
# logical pixels and multiply by density for `input tap`.
# ---------------------------------------------------------------------------
WH="$(adb shell wm size | awk -F': ' '/Override size:/{override=$2} /Physical size:/{physical=$2} END{print override ? override : physical}' | tr -d '\r')"
DPI_UNITS="$(adb shell wm density | awk -F': ' '/density/{d=$2} END{print d}' | tr -d '\r')"
[ -n "$DPI_UNITS" ] || DPI_UNITS="$(adb shell getprop ro.sf.lcd_density | tr -d '\r')"
read -r LW LH < <(python3 -c "a,b=map(int,'$WH'.split('x')); print(max(a,b), min(a,b))")
echo "Physical: ${WH} (landscape ${LW}x${LH}), density ${DPI_UNITS}dpi"

TAPS="$(python3 - "$LW" "$LH" "$DPI_UNITS" <<'PY'
import sys

lw, lh, dpi_units = (float(a) for a in sys.argv[1:4])
# DisplayMetrics.density is dpi/160 (160 = mdpi baseline); the app's logical
# screen is physical pixels divided by that scale (ui.rs touch_screen_pos).
dpi = dpi_units / 160.0
sw, sh = lw / dpi, lh / dpi
u = max(0.55, min(2.0, min(sw / 800.0, sh / 480.0)))

def tap_raw(lx, ly):
    return str(int(round(lx * dpi))), str(int(round(ly * dpi)))

# Welcome row (app.rs:4 buttons incl. PLAY..SETTINGS, cy = sh*0.50).
s4 = min(62.0 * u, sw * 0.88 / 5.02)
play_x, play_y = tap_raw(sw / 2.0 - 2.01 * s4, sh * 0.50)
settings_x, settings_y = tap_raw(sw / 2.0 - 2.01 * s4 + 3 * 1.34 * s4, sh * 0.50)

# Difficulty row (5 buttons, Easy = index 1, cy = sh*0.52).
s5 = min(62.0 * u, sw * 0.88 / 6.36)
easy_x, easy_y = tap_raw(sw / 2.0 - 1.34 * s5, sh * 0.52)

# Settings panel (app.rs screen_settings): PARTICLES toggle sits at
# row_x = rect.x + 34*su, y = rect.y + 232*su + 4*su; Back at bottom-right.
pw = min(500.0 * u, sw * 0.84)
ph = min(290.0 * u, sh * 0.84)
su = min(ph / 290.0, pw / 500.0)
rx, ry = sw / 2.0 - pw / 2.0, sh / 2.0 - ph / 2.0
box_s = max(13.0 * su * 1.25, 16.0)
toggle_x, toggle_y = tap_raw(rx + 34.0 * su + box_s * 0.4, ry + 236.0 * su + box_s * 0.4)
btn_s = min(56.0 * u, sh * 0.16)
back_x, back_y = tap_raw(sw - btn_s * 0.72, sh - btn_s * 0.72)

# Fire into the sky (65% width, 25% height — raw fractions are preserved).
fire_x, fire_y = tap_raw(sw * 0.65, sh * 0.25)

for name, (x, y) in [
    ("PLAY", (play_x, play_y)),
    ("SETTINGS", (settings_x, settings_y)),
    ("TOGGLE", (toggle_x, toggle_y)),
    ("SETTINGS_BACK", (back_x, back_y)),
    ("EASY", (easy_x, easy_y)),
    ("FIRE", (fire_x, fire_y)),
]:
    print(f"{name}_X={x}")
    print(f"{name}_Y={y}")
PY
)"
eval "$TAPS"
echo "Tap plan: $(echo "$TAPS" | tr '\n' ' ')"

TOTAL_PX=$((LW * LH))
TRANSITION_MIN=$((TOTAL_PX / 4)) # dim overlay appears/disappears: ~all pixels

# ---------------------------------------------------------------------------
# 1. Welcome -> SETTINGS (dim overlay appears) -> toggle PARTICLES -> Back
#    The toggle writes save.json immediately (persist.rs SaveData::save).
# ---------------------------------------------------------------------------
screencap test-results/f_welcome.png
[ -s test-results/f_welcome.png ] || { emit_err "screencap produced no data"; exit 1; }

TAP_ROTATION=0
INPUT_MODE=touchscreen-swipe
adb shell input touchscreen swipe "$SETTINGS_X" "$SETTINGS_Y" "$SETTINGS_X" "$SETTINGS_Y" 800 &
FIRST_TAP_PID=$!
sleep 0.2
screencap test-results/f_touch_held.png
wait "$FIRST_TAP_PID" || true
sleep 2
screencap test-results/f_settings.png
settings_ae="$($AE_COUNT -metric AE -fuzz 12 test-results/f_welcome.png test-results/f_settings.png null: 2>&1 | tail -n 1 | grep -Eo '[0-9]+' | head -n 1 || true)"
if [ -n "$settings_ae" ] && [ "$settings_ae" -ge "$TRANSITION_MIN" ]; then
  echo "Welcome->Settings succeeded with touchscreen swipe (AE=$settings_ae)"
else
  settings_ae=""
  for mode in touchscreen-swipe tap mouse; do
    for rotation in 0 90 180 270; do
      INPUT_MODE="$mode"
      TAP_ROTATION="$rotation"
      tap_screen "$SETTINGS_X" "$SETTINGS_Y" || true
      sleep 1
      screencap test-results/f_settings.png
      settings_ae="$($AE_COUNT -metric AE -fuzz 12 test-results/f_welcome.png test-results/f_settings.png null: 2>&1 | tail -n 1 | grep -Eo '[0-9]+' | head -n 1 || true)"
      if [ -n "$settings_ae" ] && [ "$settings_ae" -ge "$TRANSITION_MIN" ]; then
        echo "Welcome->Settings succeeded with $mode and ${rotation}-degree input rotation (AE=$settings_ae)"
        break 2
      fi
    done
  done
fi
if [ -z "$settings_ae" ] || [ "$settings_ae" -lt "$TRANSITION_MIN" ]; then
  emit_err "Welcome->Settings tap failed in all four display orientations on Android $REL: only ${settings_ae:-0} pixels changed (need >= $TRANSITION_MIN)."
  exit 1
fi
echo "[Welcome->Settings] AE=$settings_ae (min $TRANSITION_MIN, fuzz 12%)"

tap_screen "$TOGGLE_X" "$TOGGLE_Y" || true
sleep 1
screencap test-results/f_toggled.png
assert_changed "Particles toggle" 500 0 test-results/f_settings.png test-results/f_toggled.png

tap_screen "$SETTINGS_BACK_X" "$SETTINGS_BACK_Y" || true
sleep 2
screencap test-results/f_back_welcome.png
assert_changed "Settings->Welcome" "$TRANSITION_MIN" 12 test-results/f_toggled.png test-results/f_back_welcome.png

# ---------------------------------------------------------------------------
# 2. Persistence assert: the setting value must be written, then survive
#    process death and a fresh Activity launch. The release APK is not
#    debuggable, so use adb root (supported by the emulator images).
# ---------------------------------------------------------------------------
adb root >/dev/null 2>&1 || true
sleep 2
# `test` result via stdout: old adb shells do not propagate remote exit codes.
saved="$(adb shell "test -f '/data/data/$PKG/files/save.json' && echo present" 2>/dev/null | tr -d '\r\n')"
if [ "$saved" != "present" ]; then
  saved="$(adb shell "test -f '/data/user/0/$PKG/files/save.json' && echo present" 2>/dev/null | tr -d '\r\n')"
fi
if [ "$saved" != "present" ]; then
  emit_err "save.json was not persisted after the settings save (Android $REL). persist.rs data_dir() or the Android files dir resolution is broken."
  exit 1
fi
assert_particles false

adb shell am force-stop "$PKG"
START_OUT="$(adb shell am start -W -n "$PKG/.MainActivity" 2>&1 || true)"
echo "$START_OUT"
sleep 5
check_pid "restart after settings save" >/dev/null
assert_particles false
check_fatal_logcat "restart after settings save"

# ---------------------------------------------------------------------------
# 3. Welcome -> PLAY (difficulty screen) -> EASY (match starts) -> FIRE
# ---------------------------------------------------------------------------
tap_screen "$PLAY_X" "$PLAY_Y" || true
sleep 2
screencap /tmp/f_difficulty.png
assert_changed "Welcome->Difficulty" "$TRANSITION_MIN" 12 /tmp/f_back_welcome.png /tmp/f_difficulty.png

tap_screen "$EASY_X" "$EASY_Y" || true
sleep 4
screencap /tmp/f_playing.png
assert_changed "Difficulty->Playing" "$TRANSITION_MIN" 12 /tmp/f_difficulty.png /tmp/f_playing.png

tap_screen "$FIRE_X" "$FIRE_Y" || true
sleep 2
screencap /tmp/f_fired.png
assert_changed "Fire rocket" 2000 8 /tmp/f_playing.png /tmp/f_fired.png

# ---------------------------------------------------------------------------
# 4. Still alive + one final single logcat scan for fatal errors
# ---------------------------------------------------------------------------
check_pid "after gameplay taps"
check_fatal_logcat "the full run"

# ---------------------------------------------------------------------------
# 5. Upgrade check: create real save data in the latest published APK, install
#    this release over it, and confirm the setting survives both installation
#    and process restart. A package/certificate mismatch or downgrade is fatal.
# ---------------------------------------------------------------------------
PREVIOUS_APK="$(find artifacts/previous -maxdepth 1 -name 'Loyal-Defender-v*.apk' -print -quit)"
if [ -z "$PREVIOUS_APK" ] || [ ! -f "$PREVIOUS_APK" ]; then
  emit_err "No prior published APK found for upgrade verification"
  exit 1
fi

adb shell am force-stop "$PKG"
adb uninstall "$PKG" >/dev/null
adb install "$PREVIOUS_APK"
adb shell pm clear "$PKG" >/dev/null
adb logcat -c
START_OUT="$(adb shell am start -W -n "$PKG/.MainActivity" 2>&1 || true)"
echo "$START_OUT"
sleep 12
check_pid "previous release first launch" >/dev/null
check_fatal_logcat "previous release first launch"
tap_screen "$SETTINGS_X" "$SETTINGS_Y"
sleep 2
tap_screen "$TOGGLE_X" "$TOGGLE_Y"
sleep 1
adb root >/dev/null 2>&1 || true
sleep 2
assert_particles false

adb shell am force-stop "$PKG"
if ! UPGRADE_OUT="$(adb install -r "$APK" 2>&1)"; then
  emit_err "Installing this APK over $PREVIOUS_APK failed on Android $REL (API $SDK): $UPGRADE_OUT"
  exit 1
fi
echo "Updated installed prior release: $UPGRADE_OUT"
START_OUT="$(adb shell am start -W -n "$PKG/.MainActivity" 2>&1 || true)"
echo "$START_OUT"
sleep 5
check_pid "upgraded release launch" >/dev/null
assert_particles false
check_fatal_logcat "upgraded release launch"

echo "::notice::Android $REL (API $SDK) emulator smoke test PASSED: gameplay smoke, settings after process restart, release upgrade identity and save preservation, zero fatal runtime lines."
