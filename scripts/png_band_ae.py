#!/usr/bin/env python3
"""Dependency-free PNG helper for the Android smoke test.

Commands:
  dims <png>
      Print "WxH".

  band <png> [--tolerance N]
      Print "WxH+X+Y", the bounding box of pixels whose per-channel value
      differs from the image's top-left corner pixel by more than N
      (default 6).  If every pixel matches the corner, print the full frame.
      Rows are unfiltered and scanned one at a time; no full pixel buffer is
      kept.

  ae --band WxH+X+Y|full --fuzz PCT <a.png> <b.png>
      Print the number of pixels inside the band whose maximum per-channel
      difference exceeds PCT percent of 255.  Images must have equal
      dimensions.

Only 8-bit, non-interlaced grayscale / RGB / grayscale+alpha / RGBA PNGs are
decoded.  Anything else exits 2 with an "unsupported PNG format" message.
"""

import argparse
import math
import re
import struct
import sys
import zlib

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

# color type -> samples per pixel (all 8-bit)
CHANNELS = {
    0: 1,  # grayscale
    2: 3,  # RGB
    4: 2,  # grayscale + alpha
    6: 4,  # RGBA
}

BAND_RE = re.compile(r"^([0-9]+)x([0-9]+)\+([0-9]+)\+([0-9]+)$")


class PngError(Exception):
    """Any input/decoder error that should exit with status 2."""


def _read_png(path):
    """Parse the PNG container.

    Returns (width, height, bit_depth, color_type, compression_method,
    filter_method, interlace_method, idat_parts).  Only container structure
    is validated here; pixel-format support is checked by _decompress().
    """
    try:
        with open(path, "rb") as handle:
            data = handle.read()
    except OSError as exc:
        raise PngError("cannot read %s: %s" % (path, exc))

    if len(data) < 8 or data[:8] != PNG_SIGNATURE:
        raise PngError("not a PNG file: %s" % path)

    offset = 8
    saw_ihdr = False
    saw_iend = False
    idat_parts = []
    width = height = None
    bit_depth = color_type = None
    compression = filter_method = interlace = None

    while offset + 12 <= len(data):
        length = struct.unpack(">I", data[offset:offset + 4])[0]
        chunk_type = data[offset + 4:offset + 8]
        payload_start = offset + 8
        payload_end = payload_start + length
        if payload_end + 4 > len(data):
            raise PngError("truncated PNG chunk %r in %s" % (
                chunk_type.decode("latin-1", "replace"), path))
        payload = data[payload_start:payload_end]

        if not saw_ihdr:
            if chunk_type != b"IHDR":
                raise PngError("invalid PNG: first chunk is not IHDR in %s" % path)
            if length != 13:
                raise PngError("invalid PNG: IHDR length is %d, expected 13 in %s" % (
                    length, path))
            (width, height, bit_depth, color_type,
             compression, filter_method, interlace) = struct.unpack(">IIBBBBB", payload)
            if width == 0 or height == 0:
                raise PngError("invalid PNG: zero image dimension %dx%d in %s" % (
                    width, height, path))
            saw_ihdr = True
        elif chunk_type == b"IHDR":
            raise PngError("invalid PNG: duplicate IHDR in %s" % path)
        elif chunk_type == b"IDAT":
            idat_parts.append(payload)
        elif chunk_type == b"IEND":
            saw_iend = True
            break
        # Ancillary chunks (and unknown critical chunks) are skipped; only the
        # pixels are needed here.

        offset = payload_end + 4

    if not saw_ihdr:
        raise PngError("invalid PNG: missing IHDR in %s" % path)
    if not saw_iend:
        raise PngError("truncated PNG: missing IEND in %s" % path)

    return (width, height, bit_depth, color_type,
            compression, filter_method, interlace, idat_parts)


def _require_supported(path, bit_depth, color_type, compression,
                       filter_method, interlace):
    """Reject PNG variants this decoder does not implement."""
    if bit_depth != 8:
        raise PngError("unsupported PNG format: bit depth %d in %s "
                       "(only 8-bit samples are supported)" % (bit_depth, path))
    if color_type not in CHANNELS:
        raise PngError("unsupported PNG format: color type %d in %s "
                       "(palette and unknown color types are not supported)" % (
                           color_type, path))
    if compression != 0 or filter_method != 0:
        raise PngError("unsupported PNG format: compression method %d / "
                       "filter method %d in %s" % (
                           compression, filter_method, path))
    if interlace != 0:
        raise PngError("unsupported PNG format: interlaced PNGs are not "
                       "supported in %s" % path)


def _decompress(path, width, height, bit_depth, color_type, compression,
                filter_method, interlace, idat_parts):
    """Validate the pixel format and return the decompressed filtered data."""
    _require_supported(path, bit_depth, color_type, compression,
                       filter_method, interlace)
    if not idat_parts:
        raise PngError("invalid PNG: missing IDAT in %s" % path)
    try:
        raw = zlib.decompress(b"".join(idat_parts))
    except zlib.error as exc:
        raise PngError("invalid PNG: corrupt compressed data in %s (%s)" % (
            path, exc))

    channels = CHANNELS[color_type]
    expected = height * (1 + width * channels)
    if len(raw) != expected:
        raise PngError("invalid PNG: image data size mismatch in %s "
                       "(expected %d bytes, got %d)" % (
                           path, expected, len(raw)))
    return raw


def _unfilter_sub(line, prev, bpp):
    row = bytearray(line)
    for i in range(bpp, len(row)):
        row[i] = (row[i] + row[i - bpp]) & 0xFF
    return row


def _unfilter_up(line, prev, bpp):
    row = bytearray(line)
    for i in range(len(row)):
        row[i] = (row[i] + prev[i]) & 0xFF
    return row


def _unfilter_average(line, prev, bpp):
    row = bytearray(line)
    for i in range(len(row)):
        left = row[i - bpp] if i >= bpp else 0
        row[i] = (row[i] + ((left + prev[i]) >> 1)) & 0xFF
    return row


def _unfilter_paeth(line, prev, bpp):
    row = bytearray(line)
    for i in range(len(row)):
        if i >= bpp:
            left = row[i - bpp]
            upper_left = prev[i - bpp]
        else:
            left = 0
            upper_left = 0
        above = prev[i]
        pa = abs(above - upper_left)
        pb = abs(left - upper_left)
        pc = abs(left + above - 2 * upper_left)
        if pa <= pb and pa <= pc:
            predictor = left
        elif pb <= pc:
            predictor = above
        else:
            predictor = upper_left
        row[i] = (row[i] + predictor) & 0xFF
    return row


def _iter_rows(width, height, color_type, raw):
    """Yield (y, reconstructed_row) one scanline at a time."""
    channels = CHANNELS[color_type]
    stride = width * channels
    previous = bytearray(stride)
    pos = 0
    for y in range(height):
        filter_type = raw[pos]
        pos += 1
        line = raw[pos:pos + stride]
        pos += stride

        if filter_type == 0:
            row = line
        elif filter_type == 1:
            row = _unfilter_sub(line, previous, channels)
        elif filter_type == 2:
            row = _unfilter_up(line, previous, channels)
        elif filter_type == 3:
            row = _unfilter_average(line, previous, channels)
        elif filter_type == 4:
            row = _unfilter_paeth(line, previous, channels)
        else:
            raise PngError("unsupported PNG filter type %d at row %d" % (
                filter_type, y))

        yield y, row
        previous = row


def _read_supported_png(path):
    """Read and decompress one supported PNG; return (w, h, ct, raw)."""
    (width, height, bit_depth, color_type, compression,
     filter_method, interlace, idat_parts) = _read_png(path)
    raw = _decompress(path, width, height, bit_depth, color_type,
                      compression, filter_method, interlace, idat_parts)
    return width, height, color_type, raw


def _band_geometry(path, tolerance):
    width, height, color_type, raw = _read_supported_png(path)
    channels = CHANNELS[color_type]

    corner = None
    corner_bytes = None
    uniform_row = None
    min_x = width
    min_y = height
    max_x = -1
    max_y = -1

    for y, row in _iter_rows(width, height, color_type, raw):
        if corner is None:
            corner_bytes = bytes(row[:channels])
            corner = tuple(corner_bytes)
            uniform_row = corner_bytes * width

        # Fast path for exact letterbox rows (bytes comparison is C-speed).
        if row == uniform_row:
            continue

        first = -1
        last = -1
        offset = 0
        for x in range(width):
            difference = 0
            for channel in range(channels):
                delta = row[offset + channel] - corner[channel]
                if delta < 0:
                    delta = -delta
                if delta > difference:
                    difference = delta
                    if difference > tolerance:
                        break
            if difference > tolerance:
                if first < 0:
                    first = x
                last = x
            offset += channels

        if first >= 0:
            if first < min_x:
                min_x = first
            if last > max_x:
                max_x = last
            if y < min_y:
                min_y = y
            if y > max_y:
                max_y = y

    if max_x < 0:
        return width, height, 0, 0
    return max_x - min_x + 1, max_y - min_y + 1, min_x, min_y


def _decode_rgba(path):
    width, height, color_type, raw = _read_supported_png(path)
    channels = CHANNELS[color_type]
    pixels = bytearray(width * height * 4)

    for y, row in _iter_rows(width, height, color_type, raw):
        base = y * width * 4
        if channels == 4:
            pixels[base:base + width * 4] = row
        elif channels == 3:
            out = base
            src = 0
            for _ in range(width):
                pixels[out] = row[src]
                pixels[out + 1] = row[src + 1]
                pixels[out + 2] = row[src + 2]
                pixels[out + 3] = 255
                out += 4
                src += 3
        elif channels == 2:
            out = base
            src = 0
            for _ in range(width):
                gray = row[src]
                pixels[out] = gray
                pixels[out + 1] = gray
                pixels[out + 2] = gray
                pixels[out + 3] = row[src + 1]
                out += 4
                src += 2
        else:  # channels == 1
            out = base
            for x in range(width):
                gray = row[x]
                pixels[out] = gray
                pixels[out + 1] = gray
                pixels[out + 2] = gray
                pixels[out + 3] = 255
                out += 4

    return width, height, pixels


def _parse_band(spec, width, height):
    if spec == "full":
        return 0, 0, width, height

    match = BAND_RE.match(spec)
    if not match:
        raise PngError("invalid band geometry %r (expected WxH+X+Y or full)" % spec)
    band_width, band_height, band_x, band_y = (
        int(part) for part in match.groups())
    if band_width <= 0 or band_height <= 0:
        raise PngError("invalid band geometry %r: width and height must be "
                       "positive" % spec)
    if band_x + band_width > width or band_y + band_height > height:
        raise PngError("band %s lies outside image %dx%d" % (spec, width, height))
    return band_x, band_y, band_width, band_height


def _count_ae(pixels_a, pixels_b, width, band_x, band_y, band_width,
              band_height, threshold):
    if threshold >= 255.0:
        return 0

    count = 0
    row_bytes = band_width * 4
    for y in range(band_y, band_y + band_height):
        start = (y * width + band_x) * 4
        end = start + row_bytes
        row_a = pixels_a[start:end]
        row_b = pixels_b[start:end]
        if row_a == row_b:
            continue

        for offset in range(0, row_bytes, 4):
            delta = row_a[offset] - row_b[offset]
            if delta < 0:
                delta = -delta
            if delta > threshold:
                count += 1
                continue

            delta = row_a[offset + 1] - row_b[offset + 1]
            if delta < 0:
                delta = -delta
            if delta > threshold:
                count += 1
                continue

            delta = row_a[offset + 2] - row_b[offset + 2]
            if delta < 0:
                delta = -delta
            if delta > threshold:
                count += 1
                continue

            delta = row_a[offset + 3] - row_b[offset + 3]
            if delta < 0:
                delta = -delta
            if delta > threshold:
                count += 1

    return count


def _cmd_dims(args):
    width, height = _read_png(args.png)[0:2]
    print("%dx%d" % (width, height))


def _cmd_band(args):
    if args.tolerance < 0:
        raise PngError("tolerance must be non-negative")
    band_width, band_height, band_x, band_y = _band_geometry(
        args.png, args.tolerance)
    print("%dx%d+%d+%d" % (band_width, band_height, band_x, band_y))


def _cmd_ae(args):
    if not math.isfinite(args.fuzz) or args.fuzz < 0:
        raise PngError("fuzz percent must be a finite non-negative number")

    width_a, height_a, pixels_a = _decode_rgba(args.a)
    width_b, height_b, pixels_b = _decode_rgba(args.b)
    if (width_a, height_a) != (width_b, height_b):
        raise PngError("image dimensions differ: %s is %dx%d, %s is %dx%d" % (
            args.a, width_a, height_a, args.b, width_b, height_b))

    band_x, band_y, band_width, band_height = _parse_band(
        args.band, width_a, height_a)
    threshold = args.fuzz * 255.0 / 100.0
    count = _count_ae(pixels_a, pixels_b, width_a, band_x, band_y,
                      band_width, band_height, threshold)
    print(count)


def _build_parser():
    parser = argparse.ArgumentParser(
        prog="png_band_ae.py",
        description="Dependency-free PNG dimensions, content-band and "
                    "pixel-difference helper for the Android smoke test.")
    subparsers = parser.add_subparsers(dest="command")

    dims = subparsers.add_parser("dims", help="print WxH")
    dims.add_argument("png", help="PNG file")
    dims.set_defaults(func=_cmd_dims)

    band = subparsers.add_parser(
        "band", help="print the WxH+X+Y content band")
    band.add_argument("png", help="PNG file")
    band.add_argument("--tolerance", type=int, default=6,
                      help="per-channel difference from the top-left corner "
                           "that is still treated as background (default: 6)")
    band.set_defaults(func=_cmd_band)

    ae = subparsers.add_parser(
        "ae", help="count changed pixels inside a band")
    ae.add_argument("--band", required=True,
                    help="WxH+X+Y geometry or 'full'")
    ae.add_argument("--fuzz", required=True, type=float,
                    help="per-channel difference threshold as percent of 255")
    ae.add_argument("a", help="first PNG")
    ae.add_argument("b", help="second PNG")
    ae.set_defaults(func=_cmd_ae)

    return parser


def main(argv=None):
    parser = _build_parser()
    args = parser.parse_args(argv)
    if not getattr(args, "command", None):
        parser.error("a command is required (dims, band, or ae)")
    try:
        args.func(args)
    except PngError as exc:
        print("error: %s" % exc, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
