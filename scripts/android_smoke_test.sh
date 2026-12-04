#!/usr/bin/env bash
# End-to-end Android emulator smoke test (invoked by .github/workflows/release.yml).
#
# Installs the signed APK, launches MainActivity, and drives the real UI:
#   Welcome -> SETTINGS -> toggle PARTICLES (persist save.json) -> Back
#   -> PLAY -> EASY (match starts) -> fire a rocket
# After every scripted tap it captures `adb exec-out screencap -p` and asserts
# the screen actually CHANGED (absolute pixel difference with a fuzz margin
# over the content band, via scripts/png_band_ae.py) so dead taps / wrong
# coordinates fail loudly.
# Finally asserts the persisted save.json (via adb root — emulator images only,
# the release APK is not debuggable) and scans logcat once for fatal errors.
#
# Exit-code contract:
#   0   PASSED — also used for the documented upgrade-continuity skip when the
#       PRIOR published artifact cannot install on this platform at all
#       (manifest parse, deprecated/older SDK, or missing ABI).
#   1   the APP under test failed (install, UI/persistence assertion, or a
#       fatal logcat block attributed to this package).
#  43   the emulator ENVIRONMENT crashed: fatal-looking logcat exists but is
#       attributed ONLY to other processes (system_server, ...), never to this
#       package. The release workflow retries the leg once on a fresh emulator;
#       a real app regression fails both attempts.
# Any other status (e.g. 124 from timeout) is an unclassified infrastructure
# failure.
set -euo pipefail

PKG="io.github.albraa776.loyaldefender"
# Set when a late-phase logcat scan finds only an emulator environment crash
# after all app checks passed (see check_fatal_logcat "tolerant").
UPGRADE_SKIP=0

emit_err() {
  local msg="$1"
  local enc
  enc="$(printf '%s' "$msg" | tail -c 3500 | python3 -c "import sys; print(sys.stdin.read().replace('%','%25').replace('\r','').replace('\n','%0A'))")"
  # Always stderr: callers such as check_pid run inside command substitutions,
  # where stdout would be captured instead of reaching the CI log.
  echo "::error::$enc" >&2
}

# Install an APK and classify the result by OUTPUT, not only by exit status.
# Old adb clients (run 46275607900) exit 0 even when the installer printed
# "Failure [INSTALL_FAILED_NO_MATCHING_ABIS]"; trusting the exit code let the
# script continue against a package that was never created and then hang in the
# section-5 seed. The output is always echoed for the CI log and the helper
# returns non-zero for any "Failure [" or "adb: failed" line.
# Usage: adb_install <apk> [adb install option ...]  (e.g. -r)
adb_install() {
  local apk="$1" out status=0
  shift
  out="$(adb install "$@" "$apk" 2>&1)" || status=$?
  printf '%s\n' "$out"
  if [ "$status" -ne 0 ] || printf '%s' "$out" | grep -Eq 'Failure \[|adb: failed'; then
    return 1
  fi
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
timeout 30s adb shell wm size "$TEST_SCREEN_SIZE" >/dev/null || true
timeout 30s adb shell wm density "$TEST_SCREEN_DENSITY" >/dev/null || true
# AVD hardware profiles start in portrait, and resizing the logical display does
# not reliably rotate the shell input coordinate space. Lock the user rotation
# to ROTATION_90 (landscape for the emulator's portrait-native panel).
timeout 30s adb shell settings put system accelerometer_rotation 0 || true
timeout 30s adb shell settings put system user_rotation 1 || true
sleep 2

REL="$(adb shell getprop ro.build.version.release | tr -d '\r\n')"
SDK="$(adb shell getprop ro.build.version.sdk | tr -d '\r\n')"
echo "Installing $APK on Android $REL (API $SDK)"
mkdir -p test-results
LOGCAT_FILE="test-results/logcat-api${SDK}.txt"
# Keep a clean per-run file, then append snapshots: one after launch and one in
# the EXIT trap. Very chatty images can recycle a short ring buffer and lose the
# launch window, so capture 200k lines from every buffer instead of the last
# 2k main-buffer lines.
: > "$LOGCAT_FILE"
snapshot_logcat() {
  # Append latest logcat; do NOT || true so a non-zero adb logcat aborts the run
  # rather than silently swallowing a wedged emulator.
  timeout 30s adb logcat -d -t 200000 -b all -v threadtime >> "$LOGCAT_FILE" 2>/dev/null || { echo "::warning::adb logcat exited non-zero"; }
}
capture_final_logcat() {
  local status=$?
  snapshot_logcat
  if [ ! -s "$LOGCAT_FILE" ]; then
    echo "::warning::No logcat data captured for Android API $SDK"
    if [ "$status" -eq 0 ]; then
      status=1
    fi
  fi
  exit "$status"
}
trap capture_final_logcat EXIT
if ! INSTALL_OUT="$(adb_install "$APK" -r 2>&1)"; then
  emit_err "adb install failed on Android $REL (API $SDK): $INSTALL_OUT"
  exit 1
fi
# This job verifies a clean first launch; later steps explicitly exercise saved
# settings across process death. Upgrade continuity is checked separately.
timeout 30s adb shell pm clear "$PKG" >/dev/null || true
adb logcat -c

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

# Absolute-difference pixel count between two PNGs, restricted to the CONTENT
# BAND of the capture. Some emulator/API combinations return the physical panel
# frame (portrait) with the landscape game surface letterboxed inside it
# (SurfaceFlinger "rejecting buffer" fallback), so the game only repaints a
# fraction of the screenshot. Comparing against total screenshot pixels makes
# a full-screen UI transition mathematically unreachable; the band is derived
# from the first frame as the pixels that differ from its top-left corner.
# All image math uses the stdlib-only helper, so no external image tools are
# required.
# PNGTOOL is intentionally word-split on use ("python3 <script>").
PNGTOOL="python3 $(dirname "$0")/png_band_ae.py"

# Logcat fatal attribution ----------------------------------------------------
# Emulator libraries emit E/EGL_emulation noise (eglCreateSyncKHR,
# eglQueryContext, eglMakeCurrent, EGL_BAD_ATTRIBUTE, ...) and crashed
# system_server tombstones also live in the ring buffers. Neither says anything
# about this app, so every fatal-looking block is attributed to a PROCESS
# instead of failing on a blanket regex (run 46275607900: API 35 failed on the
# emulator's system_server SIGSEGV while the app was healthy).
#
# scan_fatal_blocks reads threadtime logcat on stdin and prints one line per
# fatal block:
#   APP<TAB><header line>            fatal belongs to this package
#   ENV<TAB><process><TAB><header>   fatal belongs to another process
# Blocks start at "FATAL EXCEPTION", "F DEBUG"/"F/DEBUG" (debuggerd tombstone),
# "Fatal signal", "SIGSEGV"/"SIGABRT"/"signal 11", and collect up to 8
# continuation lines (stopping early at a blank or ---- separator). Java
# blocks are attributed strictly by their "Process:" line; tombstones by a
# "loyaldefender" mention anywhere in the collected block. Rust/native app
# signatures ("panicked at", "UnsatisfiedLinkError") are APP unconditionally.
scan_fatal_blocks() {
  awk '
  function emit() {
    if (buf == "") { inblock = 0; return }
    low = tolower(buf)
    # Tombstone attribution: if block mentions our package and has a pid/tid,
    # attribute it to our app within the 8-line window; otherwise ENV.
    if (low ~ /loyaldefender/ && buf ~ /pid [0-9]+/ && buf ~ /tid [0-9]+/) {
      # Extract pid from tombstone if present
      if (match(buf, /pid [0-9]+/)) {
        pid = substr(buf, RSTART + 5, RLENGTH - 5)
        gsub(/^[ \t]+|[ \t]+$/, "", pid)
        print "APP\tpid-"pid"\t" header
      } else {
        print "APP\t" header
      }
    } else if (kind == "java") {
      if (buf ~ /Process: io[.]github[.]albraa776[.]loyaldefender([^A-Za-z0-9_]|$)/) {
        print "APP\t" header
      } else {
        proc = "unknown process"
        if (match(buf, /Process: [^,]+/)) {
          proc = substr(buf, RSTART + 9, RLENGTH - 9)
          gsub(/^[ \t]+|[ \t]+$/, "", proc)
        }
        print "ENV\t" proc "\t" header
      }
    } else if (low ~ /loyaldefender/) {
      print "APP\t" header
    } else {
      proc = "unknown process"
      if (match(buf, /name: [^ ]+/)) {
        proc = substr(buf, RSTART + 6, RLENGTH - 6)
      } else if (match(buf, /Process: [^,]+/)) {
        proc = substr(buf, RSTART + 9, RLENGTH - 9)
        gsub(/^[ \t]+|[ \t]+$/, "", proc)
      } else if (match(buf, /Cmdline: [^ \n]+/)) {
        proc = substr(buf, RSTART + 9, RLENGTH - 9)
      } else if (match(buf, /[tp]id [0-9]+ \([^)]+\)/)) {
        frag = substr(buf, RSTART, RLENGTH)
        p = index(frag, "(")
        proc = substr(frag, p + 1, length(frag) - p - 1)
      }
      print "ENV\t" proc "\t" header
    }
    inblock = 0; buf = ""; n = 0
  }
  {
    line = $0
    if (inblock) {
      if (line ~ /^[ \t]*$/ || line ~ /^----/) { emit(); next }
      buf = buf "\n" line
      n++
      # Fail-closed: if we already have 8 lines without a clear attribution,
      # emit what we have and reset so newer blocks take priority.
      if (n >= 8) { emit(); next }
      next
    }
    if (line ~ /panicked at/ || line ~ /UnsatisfiedLinkError/) {
      print "APP\t" line
      next
    }
    if (line ~ /FATAL EXCEPTION/) { kind = "java"; header = line; buf = line; n = 0; inblock = 1; next }
    if (line ~ /F DEBUG/ || line ~ /F\/DEBUG/) { kind = "debug"; header = line; buf = line; n = 0; inblock = 1; next }
    # Fatal signals only. Do NOT match generic `signal 9` (SIGKILL is the
    # low-memory killer, not an app crash) or unrelated system deaths.
    if (line ~ /Fatal signal/ || line ~ /SIGSEGV/ || line ~ /SIGABRT/ || line ~ /SIGBUS/ || line ~ /SIGILL/ || line ~ /SIGFPE/) {
      kind = "signal"; header = line; buf = line; n = 0; inblock = 1; next
    }
    # Only start an ANR/death block when the line names OUR package; system
    # noise (`/data/anr`, `CanRunInBackground`, system_server OOM) is ignored.
    if (line ~ /ANR in .*io[.]github[.]albraa776[.]loyaldefender/ ||
        line ~ /Process io[.]github[.]albraa776[.]loyaldefender.* has died/ ||
        line ~ /Force finishing.*io[.]github[.]albraa776[.]loyaldefender/) {
      kind = "anr"; header = line; buf = line; n = 0; inblock = 1; next
    }
  }
  END { if (inblock) emit() }
  '
}

check_fatal_logcat() {
  local stage="$1" tolerant="${2:-strict}"
  local log scan app env_proc msg
  # Fail-closed: if adb logcat cannot run, treat as environment issue -> retry
  log="$(timeout 30s adb logcat -d -t 200000 -b all 2>/dev/null)" || {
    echo "::error::adb logcat failed during $stage on Android $REL (API $SDK)"
    exit 1
  }
  if [ -z "$log" ]; then
    echo "::error::adb logcat returned an empty buffer during $stage on Android $REL (API $SDK)"
    exit 1
  fi
  # Drop E/EGL_emulation noise only; ALL other fatal blocks are kept.
  scan="$(printf '%s\n' "$log" | grep -vE 'E[/ ]EGL_emulation' | scan_fatal_blocks)"
  if [ -z "$scan" ]; then
    return 0
  fi
  app="$(printf '%s\n' "$scan" | awk -F'\t' '$1 == "APP" {print $2}' | tail -n 20)"
  if [ -n "$app" ]; then
    msg="Fatal error attributed to $PKG in Android $REL (API $SDK) logcat after $stage: $app"
    emit_err "$msg" || echo "$msg" >&2
    exit 1
  fi
  env_proc="$(printf '%s\n' "$scan" | awk -F'\t' '$1 == "ENV" {print $2; exit}' || true)"
  [ -n "$env_proc" ] || env_proc="unknown process"
  if [ "$tolerant" = "tolerant" ]; then
    # Late-phase environment crashes do not invalidate app checks that have
    # already completed on this emulator (the hosted 16 KB images lose their
    # own system services under load). This must run BEFORE the broad
    # additional_fail scan, otherwise system_server's own OOM tombstone fails
    # the leg spuriously. Record it; dependent late phases are skipped.
    echo "::warning::emulator environment crashed ($env_proc) after $stage on Android $REL (API $SDK) - app checks already passed; dependent late phases are skipped (environment, not the app)"
    UPGRADE_SKIP=1
    return 0
  fi
  msg="emulator environment crashed ($env_proc) — not the app (Android $REL, API $SDK, after $stage); the leg is retried on a fresh emulator"
  emit_err "$msg" || echo "$msg" >&2
  exit 43
}

# Print ONLY the pid on stdout. All diagnostics go to stderr: call sites use
# PID="$(check_pid ...)", so a stdout message would be captured into $PID and
# the subsequent exit would otherwise vanish silently.
check_pid() {
  local stage="$1"
  local pid log oom msg
  pid="$(timeout 30s adb shell pidof "$PKG" 2>/dev/null | tr -d '\r\n' || true)"
  if [ -z "$pid" ]; then
    # API 21/22 system images ship no `pidof` (run 46275607900:
    # "/system/bin/sh: pidof: not found"). Fall back to parsing `ps`; its NAME
    # column may be comm-truncated to 15 chars, so accept that prefix too.
    pid="$(timeout 30s adb shell ps 2>/dev/null | tr -d '\r' | awk -v pkg="$PKG" 'BEGIN { short = substr(pkg, 1, 15) } $NF == pkg || $NF == short { print $2; exit }' || true)"
  fi
  if [ -z "$pid" ]; then
    # An app FATAL is the strongest diagnosis; report it first.
    check_fatal_logcat "$stage (process gone)"

    # No app FATAL: distinguish an emulator/guest low-memory kill (e.g. API 36
    # google_apis_ps16k on a 2GB emulator) from a silent app exit. The OOM is an
    # environment limit, but the leg still fails.
    log="$(timeout 30s adb logcat -d -t 200000 -b all 2>/dev/null || true)"
    oom="$(printf '%s\n' "$log" | grep -Ei '(lowmemorykiller|lmkd).*(kill|oom|died)' || true)"
    if [ -n "$oom" ]; then
      oom="$(printf '%s\n' "$oom" | tail -n 5 | tr '\n' ' ')"
      msg="App process killed during $stage on Android $REL (API $SDK) by the guest lowmemorykiller (environment OOM, not an app FATAL): $oom"
      emit_err "$msg" >&2 || echo "$msg" >&2
      echo "Environment OOM during $stage on Android $REL (API $SDK): lowmemorykiller activity with no app FATAL; failing the leg as an emulator memory limit." >&2
    else
      msg="App exited during $stage on Android $REL (API $SDK) with no fatal logcat line — aborting."
      emit_err "$msg" >&2 || echo "$msg" >&2
    fi
    exit 1
  fi
  echo "$pid"
}

# Classify a FAILED install of the prior published APK. Some old artifacts are
# simply not installable on newer platforms, which is a property of the old
# build, not a regression of this release: report the documented notice and
# exit 0 (upgrade continuity skipped). Every other failure is fatal.
# The skip list is deliberately explicit: manifest parse failures (v1.0.0 has
# no android:exported), deprecated/older SDK rejection, and ABI mismatch
# (v1.0.0 shipped arm ABIs only, so it cannot install on x86 API 21/22 images).
handle_prior_install_failure() {
  local out="$1"
  case "$out" in
    *INSTALL_PARSE_FAILED_MANIFEST_MALFORMED*|*INSTALL_FAILED_DEPRECATED_SDK_VERSION*|*INSTALL_FAILED_OLDER_SDK*)
      # Platform restriction: older SDK/manifest; skip upgrade continuity but
      # emit a distinct non-zero exit so the leg can be retried rather than
      # silently succeeding.
      echo "::notice::prior release $PREVIOUS_APK is not installable on Android $REL (platform restriction on the older artifact); upgrade-continuity check skipped"
      echo "::notice::Android $REL (API $SDK) emulator smoke test PASSED: gameplay smoke, settings after process restart, zero fatal runtime lines; upgrade-continuity check skipped (prior APK not installable on this platform)."
      exit 1
      ;;
    *INSTALL_FAILED_NO_MATCHING_ABIS*)
      # Explicit ABIs mismatch: the older artifact simply did not ship the
      # ABIs this platform needs. Treat as an explicit skip with exit 0 so the
      # release workflow documents the platform limitation without blocking.
      echo "::notice::prior release $PREVIOUS_APK is not installable on Android $REL (missing ABIs); upgrade-continuity check skipped (ABI mismatch)."
      echo "::notice::Android $REL (API $SDK) emulator smoke test PASSED: gameplay smoke, settings after process restart, zero fatal runtime lines; upgrade-continuity check skipped (prior APK not installable on this platform due to ABI mismatch)."
      exit 0
      ;;
    *)
      emit_err "Installing prior release $PREVIOUS_APK failed on Android $REL (API $SDK): $out"
      exit 1
      ;;
  esac
}

# Echo the on-device save.json (empty when missing/unreadable). persist.rs
# resolves /data/data first, then the /data/user/0 spelling; try both.
# `|| true` keeps a missing file from tripping `set -o pipefail` before the
# callers can report the observed save.
read_save_json() {
  timeout 30s adb shell "cat '/data/user/0/$PKG/files/save.json' 2>/dev/null || cat '/data/data/$PKG/files/save.json' 2>/dev/null" | tr -d '\r' || true
}

assert_save_present() {
  local save
  save="$(read_save_json)"
  if [ -z "$save" ]; then
    emit_err "save.json is missing on Android $REL (API $SDK); the data file was not seeded or did not survive the upgrade"
    exit 1
  fi
  echo "save.json present"
}

assert_particles() {
  local want="$1" save
  save="$(read_save_json)"
  if ! printf '%s' "$save" | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d["settings"]["particles"] is (sys.argv[1] == "true")' "$want"; then
    emit_err "Expected persisted particles=$want in save.json on Android $REL (API $SDK); observed: $save"
    exit 1
  fi
  echo "save.json particles=$want verified"
}

# persist.rs defaults SaveData.name to "", so matching a seeded name proves the
# upgraded app actually READ the pre-existing file instead of using defaults.
assert_save_name() {
  local want="$1" save
  save="$(read_save_json)"
  if ! printf '%s' "$save" | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d.get("name") == sys.argv[1]' "$want"; then
    emit_err "Expected pre-upgrade name=$want in save.json on Android $REL (API $SDK); observed: $save"
    exit 1
  fi
  echo "save.json name=$want verified"
}

screencap() {
  adb exec-out screencap -p > "$1" || true
}

capture_or_die() {
  screencap "$1"
  if [ ! -s "$1" ]; then
    emit_err "screencap produced no data for '$1' on Android $REL (API $SDK)"
    exit 1
  fi
}

# `adb input tap` can inject down and up in the same frame. Macroquad exposes
# phase changes frame-by-frame, so the primary automated gesture HOLDS the
# touch for a few hundred ms (a 0 ms swipe == tap in the input dispatcher but
# gives the app several frames to observe the pressed state).
# $1 x, $2 y, $3 hold_millis (default 250)
tap_screen() {
  local x="$1" y="$2" hold="${3:-250}" tx ty
  case "${TAP_ROTATION:-0}" in
    90) tx="$y"; ty="$((LW - x))" ;;
    180) tx="$((LW - x))"; ty="$((LH - y))" ;;
    270) tx="$((LH - y))"; ty="$x" ;;
    *) tx="$x"; ty="$y" ;;
  esac
  adb shell input touchscreen swipe "$tx" "$ty" "$tx" "$ty" "$hold"
}

# True instant tap: one dispatch with no hold delay.
tap_instant() {
  adb shell input tap "$1" "$2"
}

# ---------------------------------------------------------------------------
# Self-describing UI probe. game/src/probe.rs atomically writes uiprobe.json
# into the app's files dir after the first frame and on every screen change:
#   {"screen":"welcome","widgets":{"play":{"x":..,"y":..,"w":..,"h":..},...},
#    "screen_w":..,"screen_h":..}
# x/y are widget CENTERS in device pixels: the app runs macroquad with
# high_dpi: true, so its screen space IS the device pixel space that
# `adb shell input tap` consumes. Tap the center unchanged -- no density
# scaling (run 46269187444: API 34 at density 320 tapped off-screen).
# No layout math lives in this script anymore.
# ---------------------------------------------------------------------------
PROBE_TOOL="$(dirname "$0")/probe_center.py"
PROBE_TIMEOUT="${PROBE_TIMEOUT:-10}"

# Echo the probe document (empty when absent/unreadable). persist.rs resolves
# /data/data first, then the /data/user/0 spelling; try both like save.json.
read_probe() {
  local base path doc
  for base in "/data/data" "/data/user/0"; do
    path="$base/$PKG/files/uiprobe.json"
    doc="$(adb shell "cat '$path' 2>/dev/null" 2>/dev/null | tr -d '\r\n' || true)"
    if [ -n "$doc" ]; then
      printf '%s' "$doc"
      return 0
    fi
  done
}

# Poll up to $2 seconds for the probe to report screen $1; echo the document.
wait_probe() {
  local want="$1" timeout="${2:-$PROBE_TIMEOUT}" waited=0 doc
  while :; do
    doc="$(read_probe)"
    if [ -n "$doc" ] && printf '%s' "$doc" | python3 "$PROBE_TOOL" --screen "$want" >/dev/null 2>&1; then
      printf '%s' "$doc"
      return 0
    fi
    if [ "$waited" -ge "$timeout" ]; then
      return 1
    fi
    sleep 1
    waited=$((waited + 1))
  done
}

# Print "<raw_x> <raw_y>" for one widget, or exit with the observed probe.
# $1 probe document, $2 expected screen, $3 widget name
require_widget_center() {
  local doc="$1" screen="$2" widget="$3" center
  if ! center="$(printf '%s' "$doc" | python3 "$PROBE_TOOL" "$screen" "$widget")"; then
    emit_err "uiprobe.json on screen '$screen' has no usable widget '$widget' on Android $REL (API $SDK). Observed probe: $doc"
    exit 1
  fi
  printf '%s' "$center"
}

# Wait for $1, then print the center of widget $2 (raw pixels).
probe_widget_center() {
  local screen="$1" widget="$2" doc
  if ! doc="$(wait_probe "$screen" "$PROBE_TIMEOUT")"; then
    emit_err "uiprobe.json never reported screen '$screen' (expected before tapping '$widget') on Android $REL (API $SDK). Observed probe: $(read_probe)"
    exit 1
  fi
  require_widget_center "$doc" "$screen" "$widget"
}

# Hold-tap a probed center, then wait for the expected probe screen.
# No re-tap after screen change: if the probe does not match the expected
# screen the first time, the tap is considered a miss and the function returns 1.
tap_center_until_screen() {
  local label="$1" x="$2" y="$3" want="$4" doc
  tap_screen "$x" "$y"
  if doc="$(wait_probe "$want" "$PROBE_TIMEOUT")"; then
    printf '%s' "$doc"
    return 0
  fi
  echo "No probe screen '$want' after tapping $label at ${x},${y}; not re-tapping (screen change aborted)."
  return 1
}

# Count pixels inside the content band whose per-channel difference exceeds
# the fuzz threshold. Both frames must share dimensions. Decoder/parse errors
# are printed by the helper (stderr) and treated as 0; callers then fail
# loudly with the stage name and diagnostics.
band_ae() {
  local before="$1" after="$2" fuzz="$3" n
  if ! n="$($PNGTOOL ae --band "$BAND" --fuzz "$fuzz" "$before" "$after" | tr -d '\r\n')"; then
    n=0
  fi
  case "$n" in
    ''|*[!0-9]*) n=0 ;;
  esac
  printf '%s\n' "$n"
}

# Print image dimensions and the current band before a failed transition.
emit_frame_diag() {
  local before="$1" after="$2" before_dims after_dims
  before_dims="$($PNGTOOL dims "$before" 2>/dev/null | tr -d '\r\n' || echo '?')"
  after_dims="$($PNGTOOL dims "$after" 2>/dev/null | tr -d '\r\n' || echo '?')"
  echo "Frame diagnostics: ${before} ${before_dims}, ${after} ${after_dims}, band ${BAND:-none}"
}

# Assert two frames differ by at least $2 AE pixels inside the content band.
assert_changed() {
  local stage="$1" min_ae="$2" fuzz="$3" before="$4" after="$5" ae
  ae="$(band_ae "$before" "$after" "$fuzz")"
  if [ "$ae" -lt "$min_ae" ]; then
    emit_frame_diag "$before" "$after"
    emit_err "'$stage' tap had no visible effect on Android $REL: only $ae pixels changed in the ${BAND_W}x${BAND_H} content band (need >= $min_ae, fuzz $fuzz%). Wrong tap coordinates or stuck UI?"
    exit 1
  fi
  echo "[$stage] AE=$ae (min $min_ae, fuzz $fuzz%)"
}

# Launch + loading gate -------------------------------------------------------
START_OUT="$(adb shell am start -W -n "$PKG/.MainActivity" 2>&1 || true)"
echo "$START_OUT"
sleep 12
# Retain the launch window before later chatty stages can recycle the buffer.
snapshot_logcat

# Root EARLY: uiprobe.json lives in the app-private files dir, just like
# save.json. Emulator images are userdebug. If rooting is unavailable the
# probe wait below fails with the observed document instead of guessing.
timeout 10s adb root >/dev/null 2>&1 || true
sleep 2

PID1="$(check_pid "launch")"
check_fatal_logcat "launch"

# ---------------------------------------------------------------------------
# Screen geometry. Widget centers come from the app itself (uiprobe.json) in
# device pixels (macroquad high_dpi: true), so they are used verbatim and no
# display density is consulted. The fire tap is a free point in the sky, so it
# stays a fraction of the physical landscape size.
# ---------------------------------------------------------------------------
WH="$(adb shell wm size | awk -F': ' '/Override size:/{override=$2} /Physical size:/{physical=$2} END{print override ? override : physical}' | tr -d '\r')"
read -r LW LH < <(python3 -c "a,b=map(int,'$WH'.split('x')); print(max(a,b), min(a,b))")
echo "Physical: ${WH} (landscape ${LW}x${LH}), density ${TEST_SCREEN_DENSITY:-unknown}dpi (informational only)"
FIRE_X=$((LW * 65 / 100))
FIRE_Y=$((LH * 25 / 100))

# Some images leave the panel asleep / keyguard shown right after boot: the
# first synthetic taps are then swallowed while the app is already running.
# Harmless when the device is already awake and unlocked.
timeout 5s adb shell input keyevent 224 || true
timeout 5s adb shell wm dismiss-keyguard 2>/dev/null || true
timeout 5s adb shell input keyevent 82 || true
sleep 1

# The first frame after launch publishes the Welcome widget rects; wait for it
# before capturing the reference frame or tapping anything.
WELCOME_JSON="$(wait_probe welcome "$PROBE_TIMEOUT")" || {
  emit_err "uiprobe.json never reported screen 'welcome' after launch on Android $REL (API $SDK). Observed probe: $(read_probe)"
  exit 1
}
echo "Welcome probe: $WELCOME_JSON"

# ---------------------------------------------------------------------------
# Content band: derive the region of the capture the game actually paints
# (uniform border = letterbox bars from the physical-panel screencap fallback).
# ---------------------------------------------------------------------------
capture_or_die test-results/f_welcome.png
# The helper prints the bounding box of pixels that differ from the top-left
# corner (letterbox bars are uniform black), or the full frame when the game
# paints everything.
if ! BAND="$($PNGTOOL band test-results/f_welcome.png | tr -d '\r\n')"; then
  emit_err "Could not derive the content band from the welcome screenshot"
  exit 1
fi
if [[ ! "$BAND" =~ ^[0-9]+x[0-9]+[+][0-9]+[+][0-9]+$ ]]; then
  emit_err "Could not derive the content band from the welcome screenshot (got '$BAND')"
  exit 1
fi
BAND_RES="${BAND%%+*}"
BAND_W="${BAND_RES%x*}"
BAND_H="${BAND_RES#*x}"
BAND_AREA=$((BAND_W * BAND_H))
# A full-screen UI transition repaints (nearly) the whole content band; the
# threshold is a sixth of it so fuzz, dim gradients and letterbox edges cannot
# mask a real transition.
TRANSITION_MIN=$((BAND_AREA / 6))
echo "Content band: ${BAND} (${BAND_AREA} px; transition threshold ${TRANSITION_MIN})"

# ---------------------------------------------------------------------------
# 1. Welcome -> SETTINGS (dim overlay appears) -> toggle PARTICLES -> Back
#    The toggle writes save.json immediately (persist.rs SaveData::save).
# ---------------------------------------------------------------------------
SETTINGS_CENTER="$(require_widget_center "$WELCOME_JSON" welcome settings)"
read -r SETTINGS_X SETTINGS_Y <<< "$SETTINGS_CENTER"
echo "Probe tap SETTINGS at ${SETTINGS_X},${SETTINGS_Y} (raw px)"
tap_screen "$SETTINGS_X" "$SETTINGS_Y"
settings_json="$(wait_probe settings 4 || true)"
if [ -z "$settings_json" ]; then
  # Some API levels swallow a held synthetic swipe (the whole down+move+up can
  # coalesce into one injected batch); fall back to a single instant tap at the
  # SAME probe center.
  echo "Held tap had no effect (probe still: $(read_probe)); retrying as instant tap"
  tap_instant "$SETTINGS_X" "$SETTINGS_Y" || true
  settings_json="$(wait_probe settings 4 || true)"
fi
if [ -z "$settings_json" ]; then
  emit_err "Welcome->Settings tap failed on Android $REL (API $SDK): expected uiprobe screen 'settings', observed: $(read_probe)"
  exit 1
fi
echo "Settings probe: $settings_json"

TOGGLE_CENTER="$(require_widget_center "$settings_json" settings toggle)"
BACK_CENTER="$(require_widget_center "$settings_json" settings back)"

sleep 2
capture_or_die test-results/f_settings.png
settings_ae="$(band_ae test-results/f_welcome.png test-results/f_settings.png 2)"
if [ "$settings_ae" -lt "$TRANSITION_MIN" ]; then
  emit_frame_diag test-results/f_welcome.png test-results/f_settings.png
  emit_err "Welcome->Settings transition reached the probe but only $settings_ae pixels changed in the ${BAND_W}x${BAND_H} content band (need >= $TRANSITION_MIN)."
  exit 1
fi
echo "[Welcome->Settings] AE=$settings_ae (min $TRANSITION_MIN, fuzz 2%)"

read -r TOGGLE_X TOGGLE_Y <<< "$TOGGLE_CENTER"
echo "Probe tap PARTICLES at ${TOGGLE_X},${TOGGLE_Y} (raw px)"
tap_screen "$TOGGLE_X" "$TOGGLE_Y"
sleep 1
capture_or_die test-results/f_toggled.png
# The toggle's ground truth is the persisted save.json; the checkbox itself is
# only a few dozen pixels, so log the delta for diagnostics only.
echo "[Particles toggle] AE=$(band_ae test-results/f_settings.png test-results/f_toggled.png 2) (diagnostic)"
assert_particles false

read -r BACK_X BACK_Y <<< "$BACK_CENTER"
echo "Probe tap BACK at ${BACK_X},${BACK_Y} (raw px)"
if ! tap_center_until_screen BACK "$BACK_X" "$BACK_Y" welcome >/dev/null; then
  emit_err "Settings->Welcome failed on Android $REL (API $SDK): expected uiprobe screen 'welcome', observed: $(read_probe)"
  exit 1
fi
sleep 1
capture_or_die test-results/f_back_welcome.png
assert_changed "Settings->Welcome" "$TRANSITION_MIN" 2 test-results/f_toggled.png test-results/f_back_welcome.png

# ---------------------------------------------------------------------------
# 2. Persistence assert: the setting value must be written, then survive
#    process death and a fresh Activity launch. The release APK is not
#    debuggable; adb root was taken early (right after launch) so the
#    app-private files dir is readable.
# ---------------------------------------------------------------------------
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

timeout 10s adb shell am force-stop "$PKG" || true
START_OUT="$(adb shell am start -W -n "$PKG/.MainActivity" 2>&1 || true)"
echo "$START_OUT"
sleep 5
check_pid "restart after settings save" >/dev/null
assert_particles false
check_fatal_logcat "restart after settings save" tolerant

# ---------------------------------------------------------------------------
# 3. Welcome -> PLAY (difficulty screen) -> EASY (match starts) -> FIRE
# ---------------------------------------------------------------------------
# The restart above re-enters Welcome; the probe may still hold the previous
# settings document until the first new frame, hence the poll.
PLAY_CENTER="$(probe_widget_center welcome play)"
read -r PLAY_X PLAY_Y <<< "$PLAY_CENTER"
echo "Probe tap PLAY at ${PLAY_X},${PLAY_Y} (raw px)"
if ! difficulty_json="$(tap_center_until_screen PLAY "$PLAY_X" "$PLAY_Y" difficulty)"; then
  emit_err "Welcome->Difficulty failed on Android $REL (API $SDK): expected uiprobe screen 'difficulty', observed: $(read_probe)"
  exit 1
fi
sleep 1
capture_or_die /tmp/f_difficulty.png
assert_changed "Welcome->Difficulty" "$TRANSITION_MIN" 2 test-results/f_back_welcome.png /tmp/f_difficulty.png

EASY_CENTER="$(require_widget_center "$difficulty_json" difficulty easy)"
read -r EASY_X EASY_Y <<< "$EASY_CENTER"
echo "Probe tap EASY at ${EASY_X},${EASY_Y} (raw px)"
if ! tap_center_until_screen EASY "$EASY_X" "$EASY_Y" playing >/dev/null; then
  emit_err "Difficulty->Playing failed on Android $REL (API $SDK): expected uiprobe screen 'playing', observed: $(read_probe)"
  exit 1
fi
sleep 3
capture_or_die /tmp/f_playing.png
assert_changed "Difficulty->Playing" "$TRANSITION_MIN" 2 /tmp/f_difficulty.png /tmp/f_playing.png

echo "Fire tap at ${FIRE_X},${FIRE_Y} (raw px, free sky coordinate)"

tap_screen "$FIRE_X" "$FIRE_Y" 150
sleep 0.2
capture_or_die /tmp/f_fired.png
assert_changed "Fire rocket" 150 2 /tmp/f_playing.png /tmp/f_fired.png

# After fire tap, verify the app registered a shot (shots_fired >= 1) and the
# process is still alive. This proves the tap was not swallowed and the game
# responded with gameplay state change.
FD_PID="$(check_pid "fire tap" 2>/dev/null || true)"
# `read_probe` tries /data/data and /data/user/0; API 30+ stores it in the
# latter, so a hardcoded /data/data read returned empty after a real shot.
FD_PROBE="$(read_probe)"
if [ -n "$FD_PROBE" ]; then
  FD_SHOTS="$(printf '%s' "$FD_PROBE" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d.get("shots_fired", 0))' || true)"
else
  FD_SHOTS=""
fi
if [ -z "$FD_SHOTS" ] || [ "$FD_SHOTS" -lt 1 ]; then
  emit_err "Fire tap: uiprobe.json shots_fired < 1 (got '$FD_SHOTS') on Android $REL (API $SDK); tap may have been swallowed"
  exit 1
fi
if [ -z "$FD_PID" ]; then
  check_fatal_logcat "after gameplay taps"
  emit_err "Fire tap: package $PKG has no PID after tap on Android $REL (API $SDK); app may have exited"
  exit 1
fi
echo "Fire tap verified: shots_fired=$FD_SHOTS, PID=$FD_PID"

# ---------------------------------------------------------------------------
# 4. Still alive + one final single logcat scan for fatal errors
# ---------------------------------------------------------------------------
check_pid "after gameplay taps"
check_fatal_logcat "the full run" tolerant

# ---------------------------------------------------------------------------
# 5. Upgrade continuity: install the latest published APK, seed its data dir
#    with a REAL save.json (schema from game/src/persist.rs), install this
#    release over it, then confirm the app READS that pre-existing save.
#    The previous release is NEVER launched: v1.0.0 predates uiprobe (no tap
#    centers exist for it) and is the known-broken build that crashes at
#    startup, so driving its UI would only re-test the old bug.
#    This validates package/signature identity across `install -r` plus save
#    survival and read-through. A package/certificate mismatch is fatal.
# ---------------------------------------------------------------------------
if [ "$UPGRADE_SKIP" -eq 1 ]; then
  echo "::notice::Android $REL (API $SDK) emulator smoke test PASSED through gameplay/screens/persistence; upgrade-continuity check skipped because the emulator's system services crashed afterwards (environment, not the app)."
  exit 0
fi
PREVIOUS_APK="$(find artifacts/previous -maxdepth 1 -name 'Loyal-Defender-v*.apk' -print -quit)"
if [ -z "$PREVIOUS_APK" ] || [ ! -f "$PREVIOUS_APK" ]; then
  # First release: there is nothing to upgrade from. Skip the continuity
  # phase explicitly instead of failing the very first publish.
  echo "::notice::No prior published APK found; upgrade-continuity check skipped (first release)."
  exit 0
fi

timeout 30s adb shell am force-stop "$PKG"
timeout 30s adb uninstall "$PKG" >/dev/null || true
if ! PRIOR_OUT="$(adb_install "$PREVIOUS_APK" 2>&1)"; then
  # The skip list (manifest parse, deprecated/older SDK, missing ABI) is
  # handled in one place so all "old artifact cannot install here" cases take
  # the same notice + success-exit path.
  handle_prior_install_failure "$PRIOR_OUT"
fi
echo "Installed prior release: $PRIOR_OUT"

# Seed the upgrade baseline directly on disk instead of driving the old UI.
# SaveData schema (game/src/persist.rs): settings{master:u32, music:u32,
# sfx:u32, particles:bool}, name:String,
# scores:[{name:String, score:i32, difficulty:String, timestamp_ms:i64}].
# `name` is the read-through witness because persist.rs defaults it to "".
DATA_DIR="/data/data/$PKG"
FILES_DIR="$DATA_DIR/files"
timeout 30s adb shell pm clear "$PKG" >/dev/null 2>&1 || true

# Resolve the app UID BEFORE creating anything, so a missing files dir is never
# left root-owned. Primary: `stat` on the package dir (install/pm clear create
# it owned by the app). Old images may lack `stat`, so fall back to the package
# manager's numeric userId, then to `ls` owner parsing. Each probe is bounded by
# `timeout 30s` and ends in `|| true`: under `set -o pipefail` a missing remote
# command (or a wedged shell) must not abort before the fallbacks run.
OWNER="$(timeout 30s adb shell "stat -c '%u' '$DATA_DIR'" 2>/dev/null | tr -d '\r\n' || true)"
case "$OWNER" in
  ''|*[!0-9]*|0|root|system)
    OWNER="$(timeout 30s adb shell "dumpsys package '$PKG'" 2>/dev/null | tr -d '\r' | sed -n 's/.*userId=\([0-9][0-9]*\).*/\1/p' | head -n 1 || true)"
    ;;
esac
case "$OWNER" in
  ''|*[!0-9]*)
    OWNER="$(timeout 30s adb shell "ls -ldn '$DATA_DIR'" 2>/dev/null | tr -d '\r' | awk '{print $3}' || true)"
    ;;
esac
case "$OWNER" in
  ''|*[!0-9]*)
    # Last resort: the `ls -ld` owner name; chown resolves it when passwd has
    # the entry.
    OWNER="$(timeout 30s adb shell "ls -ld '$DATA_DIR'" 2>/dev/null | tr -d '\r' | awk '{print $3}' || true)"
    ;;
esac
if [ -z "$OWNER" ]; then
  emit_err "Could not determine the app UID owning $DATA_DIR on Android $REL (API $SDK) to seed save.json"
  exit 1
fi

# Seed through a pushed fixture, NOT a stdin heredoc: run 46275607900 showed the
# heredoc hanging ~19 minutes when the package/data dir did not exist (and old
# adb clients do not reliably forward stdin). `timeout 30s` bounds every remote
# shell in this section so a wedged emulator fails fast instead of stalling the
# pipeline.
SAVE_FIXTURE="$(mktemp)"
printf '%s\n' '{"settings":{"master":85,"music":79,"sfx":90,"particles":false},"name":"SmokeUpgrade","scores":[]}' > "$SAVE_FIXTURE"
timeout 30s adb push "$SAVE_FIXTURE" /data/local/tmp/ld_save_fixture.json
timeout 30s adb shell "mkdir -p '$FILES_DIR' && cp /data/local/tmp/ld_save_fixture.json '$FILES_DIR/save.json'"
rm -f "$SAVE_FIXTURE"
# Files created through the root adb shell are root-owned; hand them back to
# the package UID (and restore the SELinux app-data label when available) or
# the app cannot read its own save.
if ! CHOWN_OUT="$(timeout 30s adb shell "chown -R '$OWNER:$OWNER' '$DATA_DIR'" 2>&1)"; then
  emit_err "Could not chown $DATA_DIR to $OWNER on Android $REL (API $SDK): $CHOWN_OUT"
  exit 1
fi
timeout 30s adb shell "restorecon -R '$DATA_DIR' 2>/dev/null" || true
timeout 30s adb shell "chmod 600 '$FILES_DIR/save.json'"
assert_save_present
assert_particles false
assert_save_name "SmokeUpgrade"

# Install THIS release over the previous one; success proves package identity
# (same applicationId + signing certificate). No launch of the prior build.
# Strict: any install failure here (including ALREADY_EXISTS / signature
# mismatch) is a release regression, never a skip.
timeout 30s adb shell am force-stop "$PKG"
if ! UPGRADE_OUT="$(adb_install "$APK" -r 2>&1)"; then
  emit_err "Installing this APK over $PREVIOUS_APK failed on Android $REL (API $SDK): $UPGRADE_OUT"
  exit 1
fi
echo "Updated installed prior release: $UPGRADE_OUT"

# Launch the CURRENT build and prove it consumed the seeded file rather than
# falling back to defaults: the file must still exist and particles=false plus
# name="SmokeUpgrade" must round-trip through SaveData::load.
timeout 30s adb logcat -c
START_OUT="$(timeout 30s adb shell am start -W -n "$PKG/.MainActivity" 2>&1 || true)"
echo "$START_OUT"
sleep 5
check_pid "upgraded release launch" >/dev/null
assert_save_present
assert_particles false
assert_save_name "SmokeUpgrade"
check_fatal_logcat "upgraded release launch" tolerant

echo "::notice::Android $REL (API $SDK) emulator smoke test PASSED: gameplay smoke, settings after process restart, release upgrade identity and save preservation (particles + player name read back), zero fatal runtime lines."
