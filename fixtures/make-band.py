#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
"""Write band.mid: a guitar, a bass and drums for 96 bars, long enough to
scroll on any phone and to play while something else is tried."""

from pathlib import Path

BARS, QUARTER = 96, 480
EIGHTH = QUARTER // 2


def number(n):
    """A length as MIDI files write it: seven bits a byte, the last one's top bit clear."""
    out = [n & 0x7F]
    while n := n >> 7:
        out.insert(0, 0x80 | n & 0x7F)
    return bytes(out)


def track(name, channel, program, notes):
    """`notes`: (start, length, key), in ticks."""
    events = [(0, 0, bytes([0xFF, 3, len(name)]) + name.encode()), (0, 0, bytes([0xC0 | channel, program]))]
    for start, length, key in notes:
        events += [(start, 2, bytes([0x90 | channel, key, 90])), (start + length, 1, bytes([0x80 | channel, key, 0]))]
    events.sort(key=lambda e: e[:2])
    body, now = b"", 0
    for at, _, event in events:
        body += number(at - now) + event
        now = at
    body += b"\x00\xff\x2f\x00"
    return b"MTrk" + len(body).to_bytes(4, "big") + body


def main():
    roots = [40, 43, 45, 38]  # E, G, A, D
    guitar, bass, drums = [], [], []
    for bar in range(BARS):
        start, root = bar * 4 * QUARTER, roots[bar % 4]
        for i, step in enumerate((12, 19, 24, 19, 28, 24, 19, 24 if bar % 2 else 26)):
            guitar.append((start + i * EIGHTH, EIGHTH, root + step))
        for i, step in enumerate((0, 0, 7, 12)):
            bass.append((start + i * QUARTER, QUARTER, root + step - (12 if root + step > 50 else 0)))
        for i in range(8):
            drums.append((start + i * EIGHTH, EIGHTH, 42))
        for i, key in enumerate((36, 38, 36, 38)):
            drums.append((start + i * QUARTER, EIGHTH, key))
    tempo = b"\x00\xff\x51\x03" + (500_000).to_bytes(3, "big") + b"\x00\xff\x2f\x00"
    parts = [
        b"MThd" + (6).to_bytes(4, "big") + b"\x00\x01\x00\x04" + QUARTER.to_bytes(2, "big"),
        b"MTrk" + len(tempo).to_bytes(4, "big") + tempo,
        track("Guitar", 0, 25, guitar),
        track("Bass", 1, 33, bass),
        track("Drums", 9, 0, drums),
    ]
    (Path(__file__).parent / "band.mid").write_bytes(b"".join(parts))


if __name__ == "__main__":
    main()
