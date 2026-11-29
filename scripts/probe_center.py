#!/usr/bin/env python3
"""Convert a Loyal Defender `uiprobe.json` widget center into raw device pixels.

The game (game/src/probe.rs) writes the probe document into its app-private
files dir on every screen change. Coordinates in it are LOGICAL screen pixels
(macroquad `screen_width()`/`screen_height()`, physical pixels divided by the
display density), with `x`/`y` at the widget center.

Usage:
  probe_center.py SCREEN WIDGET DPI_UNITS  < uiprobe.json   # print "x y"
  probe_center.py --screen SCREEN          < uiprobe.json   # exit 0 if match

`DPI_UNITS` is the value from `adb shell wm density` (e.g. 160, 320, 213).
The printed coordinates are `round(logical * dpi_units / 160)` and are ready
for `adb shell input tap` / `input touchscreen swipe`.

Standard library only; exits non-zero with a diagnostic on any mismatch or
malformed document so the smoke script fails with the observed probe.
"""

import json
import sys


def load_probe(stream):
    try:
        doc = json.load(stream)
    except ValueError as exc:
        sys.exit(f"cannot parse uiprobe.json: {exc}")
    if not isinstance(doc, dict):
        sys.exit("uiprobe.json is not a JSON object")
    return doc


def main(argv):
    if len(argv) == 3 and argv[1] == "--screen":
        doc = load_probe(sys.stdin)
        want = argv[2]
        if doc.get("screen") != want:
            sys.exit(f"probe screen {doc.get('screen')!r} != expected {want!r}")
        return

    if len(argv) != 4:
        sys.exit("usage: probe_center.py SCREEN WIDGET DPI_UNITS < uiprobe.json")

    want_screen, widget, dpi_units = argv[1], argv[2], float(argv[3])
    doc = load_probe(sys.stdin)
    if doc.get("screen") != want_screen:
        sys.exit(f"probe screen {doc.get('screen')!r} != expected {want_screen!r}")

    widgets = doc.get("widgets") or {}
    rect = widgets.get(widget) if isinstance(widgets, dict) else None
    if not isinstance(rect, dict):
        have = ", ".join(sorted(widgets)) if isinstance(widgets, dict) else "none"
        sys.exit(
            f"probe has no widget {widget!r} on screen {want_screen!r} (have: {have})"
        )

    try:
        scale = dpi_units / 160.0
        # Logical coordinates are non-negative; +0.5 gives round-half-up,
        # matching the game's f32::round instead of Python's banker's rounding.
        x = int(float(rect["x"]) * scale + 0.5)
        y = int(float(rect["y"]) * scale + 0.5)
    except (KeyError, TypeError, ValueError) as exc:
        sys.exit(f"probe widget {widget!r} is malformed: {exc}")

    print(f"{x} {y}")


if __name__ == "__main__":
    main(sys.argv)
