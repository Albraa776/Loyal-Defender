#!/usr/bin/env python3
"""
Print the raw tap coordinate of a Loyal Defender `uiprobe.json` widget.

The game runs macroquad with `high_dpi: true` (game/src/app.rs), so widget
`x`/`y` values in uiprobe.json are already DEVICE PIXELS. The `adb shell input
tap` command consumes device pixels directly, so the probe center is the exact
tap target — no density scaling or conversion is applied.

Evidence: CI run 46269187444, API 34 leg (1280x720 panel with density 320).
The old code multiplied coordinates by the display density (2.0x) and sent
the tap to (1653.8, 720), which was outside the 1280-wide display, causing
Welcome->Settings failures. All legs (API 21/22/28/30/35/36) run at density 160
(factor 1.0), which hid this bug.

The raw tap target is the probe center itself -- there is NO density conversion.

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
