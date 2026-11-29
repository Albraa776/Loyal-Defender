#!/usr/bin/env python3
"""Print the raw tap coordinate of a Loyal Defender `uiprobe.json` widget.

game/src/probe.rs writes the probe document into the app's private files dir
after the first frame and on every screen change. The widget `x`/`y` values are
already DEVICE PIXELS: the game runs macroquad with `high_dpi: true`
(game/src/app.rs), so `screen_width()`/`screen_height()` and therefore every
widget center live in the same coordinate space that `adb shell input tap`
consumes. The raw tap target is the probe center itself -- there is NO density
conversion.

Evidence: CI run 46269187444, API 34 leg (1280x720 panel with a density of
320). The probe reported
`{"screen":"welcome","widgets":{"settings":{"x":826.9,...,"w":93.0},...},
"screen_w":1280.0,"screen_h":720.0}`, but the old code multiplied each
coordinate by the display density (2.0x on the 320-density panel) and sent
the tap to (1653.8, 720) -- outside the 1280-wide display -- so
Welcome->Settings failed. The API 21/22/28/30/35/36 legs run at a density of
160 (factor 1.0) and were unaffected, which hid the bug.

Usage:
  probe_center.py SCREEN WIDGET  < uiprobe.json   # print "x y" (device px)
  probe_center.py --screen SCREEN < uiprobe.json  # exit 0 when it matches

The center is rounded half-up to whole device pixels, matching the game's
f32::round of widget rectangles. Standard library only; exits 2 with a
diagnostic on any screen/widget mismatch or malformed document, so the smoke
script fails with the observed probe.
"""

import json
import sys

USAGE = (
    "usage: probe_center.py SCREEN WIDGET < uiprobe.json\n"
    "       probe_center.py --screen SCREEN < uiprobe.json"
)


def fail(message):
    print(message, file=sys.stderr)
    sys.exit(2)


def load_probe(stream):
    try:
        doc = json.load(stream)
    except ValueError as exc:
        fail(f"cannot parse uiprobe.json: {exc}")
    if not isinstance(doc, dict):
        fail("uiprobe.json is not a JSON object")
    return doc


def main(argv):
    if len(argv) == 3 and argv[1] == "--screen":
        doc = load_probe(sys.stdin)
        want = argv[2]
        if doc.get("screen") != want:
            fail(f"probe screen {doc.get('screen')!r} != expected {want!r}")
        return

    if len(argv) != 3:
        fail(USAGE)

    want_screen, widget = argv[1], argv[2]
    doc = load_probe(sys.stdin)
    if doc.get("screen") != want_screen:
        fail(f"probe screen {doc.get('screen')!r} != expected {want_screen!r}")

    widgets = doc.get("widgets") or {}
    rect = widgets.get(widget) if isinstance(widgets, dict) else None
    if not isinstance(rect, dict):
        have = ", ".join(sorted(widgets)) if isinstance(widgets, dict) else "none"
        fail(f"probe has no widget {widget!r} on screen {want_screen!r} (have: {have})")

    try:
        # Already device pixels (high_dpi). Centers are non-negative, so +0.5
        # gives round-half-up rather than Python's banker's rounding.
        x = int(float(rect["x"]) + 0.5)
        y = int(float(rect["y"]) + 0.5)
    except (KeyError, TypeError, ValueError) as exc:
        fail(f"probe widget {widget!r} is malformed: {exc}")

    print(f"{x} {y}")


if __name__ == "__main__":
    main(sys.argv)
