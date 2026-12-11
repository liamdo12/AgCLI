#!/usr/bin/env python3
"""Draws the placeholder app icon (1024x1024 PNG) without image libraries:
a dark rounded square with a vertical sidebar of coloured tab pills and a prompt.

    python3 scripts/make-icon.py packaging/icon-1024.png
"""
import struct
import sys
import zlib

SIZE = 1024


def hex_rgb(h):
    return ((h >> 16) & 0xFF, (h >> 8) & 0xFF, h & 0xFF)


BG = hex_rgb(0x0E1013)
SIDEBAR = hex_rgb(0x15171B)
BORDER = hex_rgb(0x2E323A)
PILLS = [hex_rgb(0x5B9BFF), hex_rgb(0x4CC38A), hex_rgb(0xB48CFF), hex_rgb(0xF5A524)]
PROMPT = hex_rgb(0x4CC38A)
TEXT = hex_rgb(0xE6E8EB)


def inside_rounded(x, y, x0, y0, x1, y1, r):
    if x < x0 or x >= x1 or y < y0 or y >= y1:
        return False
    cx = min(max(x, x0 + r), x1 - r - 1)
    cy = min(max(y, y0 + r), y1 - r - 1)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r


def pixel(x, y):
    margin, radius = 100, 180
    if not inside_rounded(x, y, margin, margin, SIZE - margin, SIZE - margin, radius):
        return (0, 0, 0, 0)
    if not inside_rounded(x, y, margin + 8, margin + 8, SIZE - margin - 8, SIZE - margin - 8, radius - 8):
        return BORDER + (255,)
    # Sidebar with tab pills.
    if x < 370:
        for i, colour in enumerate(PILLS):
            top = 230 + i * 130
            if inside_rounded(x, y, 170, top, 320, top + 70, 30):
                return colour + (255,)
        return SIDEBAR + (255,)
    if 370 <= x < 380:
        return BORDER + (255,)
    # Prompt: a chevron ">" and a block cursor.
    px, py = x - 470, y - 420
    if 0 <= px < 140 and 0 <= py < 180:
        on_upper = abs(py - px * 90 / 140) < 26 and py <= 90
        on_lower = abs((180 - py) - px * 90 / 140) < 26 and py >= 90
        if on_upper or on_lower:
            return TEXT + (255,)
    if 660 <= x < 760 and 560 <= y < 600:
        return PROMPT + (255,)
    return BG + (255,)


def png(path):
    rows = []
    for y in range(SIZE):
        row = bytearray([0])
        for x in range(SIZE):
            row.extend(pixel(x, y))
        rows.append(bytes(row))
    raw = zlib.compress(b"".join(rows), 9)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    header = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", raw) + chunk(b"IEND", b""))


if __name__ == "__main__":
    png(sys.argv[1] if len(sys.argv) > 1 else "packaging/icon-1024.png")
