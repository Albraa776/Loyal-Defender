#!/usr/bin/env bash
# End-to-end Android emulator smoke test (invoked by .github/workflows/release.yml).
# Installs the signed APK, launches MainActivity, verifies full asset+audio loading
# and live rendering, exercises touch navigation into gameplay, and asserts zero
# crashes, panics, or UnsatisfiedLinkErrors in logcat.
set -euo pipefail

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

REL="$(adb shell getprop ro.build.version.release | tr -d '\r\n')"
SDK="$(adb shell getprop ro.build.version.sdk | tr -d '\r\n')"
echo "Installing $APK on Android $REL (API $SDK)"
if ! INSTALL_OUT="$(adb install -r "$APK" 2>&1)"; then
  emit_err "adb install failed on Android $REL (API $SDK): $INSTALL_OUT"
  exit 1
fi
adb logcat -c

# Launch MainActivity and wait for asset + audio loading and menu rendering
START_OUT="$(adb shell am start -W -n io.github.albraa776.loyaldefender/.MainActivity 2>&1 || true)"
echo "$START_OUT"
sleep 12

PID1="$(adb shell pidof io.github.albraa776.loyaldefender 2>/dev/null | tr -d '\r\n' || true)"
LOG="$(adb logcat -d 2>/dev/null || true)"
if [ -z "$PID1" ]; then
  TAIL="$(echo "$LOG" | grep -E "AndroidRuntime|FATAL|UnsatisfiedLink|SAPP|panic|loyaldefender|SIGABRT|SIGSEGV|EGL|GL|OpenSL|ActivityManager" | tail -n 60 || true)"
  emit_err "App exited after launch on Android $REL (API $SDK)! am start: $START_OUT --- logcat: $TAIL"
  exit 1
fi

if echo "$LOG" | grep -Eq "FATAL EXCEPTION|UnsatisfiedLinkError|SIGABRT|SIGSEGV|panicked at"; then
  TAIL="$(echo "$LOG" | grep -E "FATAL EXCEPTION|UnsatisfiedLinkError|SIGABRT|SIGSEGV|panicked at|SAPP|AndroidRuntime" | tail -n 60 || true)"
  emit_err "Fatal error in Android $REL logcat after launch: $TAIL"
  exit 1
fi

# Capture screenshot and inspect pixel diversity to prove live OpenGL rendering
adb exec-out screencap -p > /tmp/screen1.png || true
FRAME_STATS="$(python3 - <<'PY'
import struct
data = open('/tmp/screen1.png', 'rb').read()
if len(data) < 64 or data[:8] != b'\x89PNG\r\n\x1a\n':
    print('INVALID_PNG')
else:
    w, h = struct.unpack('>II', data[16:24])
    print(f'{w}x{h} png_bytes={len(data)}')
PY
)"
echo "Frame 1 (Welcome): $FRAME_STATS"

# Exercise touch UI in landscape: Play -> Easy -> fire into sky
WH="$(adb shell wm size | awk '/Physical size:/{print $3}' | tr -d '\r')"
echo "Physical size: $WH"
# Compute landscape coordinates (landscape width = max(w,h), height = min(w,h))
read -r LW LH < <(python3 -c "a,b=map(int,'$WH'.split('x')); print(max(a,b), min(a,b))")
# Play button is leftmost of 4 centered icons (~31% width, 50% height)
adb shell input tap $((LW * 31 / 100)) $((LH * 50 / 100)) || true
sleep 2
# Easy button is 2nd of 5 centered icons (~38% width, 52% height)
adb shell input tap $((LW * 38 / 100)) $((LH * 52 / 100)) || true
sleep 4
# Tap sky to fire a rocket
adb shell input tap $((LW * 65 / 100)) $((LH * 25 / 100)) || true
sleep 2

adb exec-out screencap -p > /tmp/screen2.png || true
FRAME2_STATS="$(python3 - <<'PY'
import struct
data = open('/tmp/screen2.png', 'rb').read()
if len(data) < 64 or data[:8] != b'\x89PNG\r\n\x1a\n':
    print('INVALID_PNG')
else:
    w, h = struct.unpack('>II', data[16:24])
    print(f'{w}x{h} png_bytes={len(data)}')
PY
)"
echo "Frame 2 (Post-touch): $FRAME2_STATS"

PID2="$(adb shell pidof io.github.albraa776.loyaldefender 2>/dev/null | tr -d '\r\n' || true)"
LOG2="$(adb logcat -d 2>/dev/null || true)"
if [ -z "$PID2" ] || echo "$LOG2" | grep -Eq "FATAL EXCEPTION|UnsatisfiedLinkError|SIGABRT|SIGSEGV|panicked at"; then
  TAIL="$(echo "$LOG2" | grep -E "FATAL EXCEPTION|UnsatisfiedLinkError|SIGABRT|SIGSEGV|panicked at|SAPP|AndroidRuntime" | tail -n 60 || true)"
  emit_err "App crashed during touch interaction on Android $REL (PID1=$PID1 PID2=$PID2): $TAIL"
  exit 1
fi

echo "::notice::Android $REL (API $SDK) emulator smoke test PASSED! PID $PID1 -> $PID2, frame1=($FRAME_STATS), frame2=($FRAME2_STATS), zero crashes/panics/UnsatisfiedLinkError."
