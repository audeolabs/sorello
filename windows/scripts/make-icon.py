#!/usr/bin/env python3
"""Makes windows/resources/sorello.ico from the Mac app's icon, Resources/AppIcon.icns (ruling U4: no new artwork).

Run on a Mac, from anywhere: python3 windows/scripts/make-icon.py. It uses only what macOS has (iconutil, sips,
Python's standard library) and writes the same bytes every time for the same input.

What it does to the picture: the Mac icon is the field (a rounded square 824 units wide) in the middle of a
1024-unit canvas, with the rest transparent, because macOS sets icons on a grid with that margin. Windows draws an
icon to its edges, so the 1024-pixel image is cropped to the field plus a 28-pixel margin on each side (880 pixels),
then scaled to each size Windows asks for: 16, 20, 24, 32, 40, 48 and 64 pixels, stored as 32-bit bitmaps with
alpha, and 256 pixels, stored as PNG, the conventional encodings. Nothing is drawn: every pixel comes from the
Mac's icon.
"""
import os
import struct
import subprocess
import sys
import tempfile
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
REPOSITORY = os.path.dirname(os.path.dirname(HERE))
SOURCE = os.path.join(REPOSITORY, "Resources", "AppIcon.icns")
OUTPUT = os.path.join(REPOSITORY, "windows", "resources", "sorello.ico")
CROP = 880
SIZES = (16, 20, 24, 32, 40, 48, 64, 256)


def read_png_rgba(path):
    """(width, height, rows of RGBA bytes) from an 8-bit RGBA, non-interlaced PNG, which is what sips writes."""
    with open(path, "rb") as handle:
        data = handle.read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise SystemExit("%s is not a PNG" % path)
    offset, idat, header = 8, b"", None
    while offset < len(data):
        length, kind = struct.unpack(">I4s", data[offset:offset + 8])
        body = data[offset + 8:offset + 8 + length]
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
        offset += 12 + length
    width, height, depth, colour, _, _, interlace = header
    if (depth, colour, interlace) != (8, 6, 0):
        raise SystemExit("%s: expected 8-bit RGBA without interlacing, got depth %d colour %d interlace %d"
                         % (path, depth, colour, interlace))
    raw, stride, rows, previous = zlib.decompress(idat), width * 4, [], bytearray(width * 4)
    for y in range(height):
        start = y * (stride + 1)
        kind, line = raw[start], bytearray(raw[start + 1:start + 1 + stride])
        for x in range(stride):
            left = line[x - 4] if x >= 4 else 0
            up = previous[x]
            corner = previous[x - 4] if x >= 4 else 0
            if kind == 1:
                line[x] = (line[x] + left) & 0xFF
            elif kind == 2:
                line[x] = (line[x] + up) & 0xFF
            elif kind == 3:
                line[x] = (line[x] + (left + up) // 2) & 0xFF
            elif kind == 4:
                guess = left + up - corner
                distances = (abs(guess - left), abs(guess - up), abs(guess - corner))
                nearest = left if distances[0] <= distances[1] and distances[0] <= distances[2] else (
                    up if distances[1] <= distances[2] else corner)
                line[x] = (line[x] + nearest) & 0xFF
            elif kind != 0:
                raise SystemExit("%s: unknown PNG filter %d" % (path, kind))
        rows.append(bytes(line))
        previous = line
    return width, height, rows


def bitmap_entry(width, height, rows):
    """An icon image as a 32-bit DIB: the header, the colours bottom-up as BGRA, then the 1-bit mask (set where the
    pixel is fully transparent), each row padded to four bytes."""
    header = struct.pack("<IiiHHIIiiII", 40, width, height * 2, 1, 32, 0, width * height * 4, 0, 0, 0, 0)
    colours, mask = bytearray(), bytearray()
    mask_stride = ((width + 31) // 32) * 4
    for row in reversed(rows):
        bits = bytearray(mask_stride)
        for x in range(width):
            r, g, b, a = row[4 * x:4 * x + 4]
            colours += bytes((b, g, r, a))
            if a == 0:
                bits[x // 8] |= 0x80 >> (x % 8)
        mask += bits
    return header + bytes(colours) + bytes(mask)


def main():
    with tempfile.TemporaryDirectory() as work:
        iconset = os.path.join(work, "AppIcon.iconset")
        subprocess.run(["iconutil", "-c", "iconset", SOURCE, "-o", iconset], check=True)
        full = os.path.join(iconset, "icon_512x512@2x.png")
        cropped = os.path.join(work, "cropped.png")
        subprocess.run(["sips", "-c", str(CROP), str(CROP), full, "--out", cropped], check=True,
                       stdout=subprocess.DEVNULL)
        images = []
        for size in SIZES:
            scaled = os.path.join(work, "icon-%d.png" % size)
            subprocess.run(["sips", "-z", str(size), str(size), cropped, "--out", scaled], check=True,
                           stdout=subprocess.DEVNULL)
            width, height, rows = read_png_rgba(scaled)
            if (width, height) != (size, size):
                raise SystemExit("sips made %dx%d for %d" % (width, height, size))
            if size == 256:
                with open(scaled, "rb") as handle:
                    images.append((size, handle.read()))
            else:
                images.append((size, bitmap_entry(width, height, rows)))
    directory = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    body = b""
    for size, data in images:
        side = 0 if size == 256 else size
        directory += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(data), offset + len(body))
        body += data
    with open(OUTPUT, "wb") as handle:
        handle.write(directory + body)
    print("wrote %s (%d bytes, sizes %s)" % (os.path.relpath(OUTPUT, REPOSITORY), len(directory) + len(body),
                                              ", ".join(str(size) for size in SIZES)))


if __name__ == "__main__":
    sys.exit(main())
