#!/usr/bin/env python3
"""Writes the sample set that varif-bevy's palette test checks against.

Pixel Vista roadmap step 42: the Rust palette (varif-bevy, render/palette.rs)
must pick the same nearest colour as palette_check.py for a fixed set of
colours. This script asks palette_check.py's own Checker.nearest for each
sample and writes one line per colour:

    RRGGBB day night all

each a palette index (the colour's position in palette-v2.3.json). "day" is
core + day (the day, golden and overcast modes), "night" is core + night +
day, and "all" is every colour. The samples are an 8-step grid of the RGB
cube, every palette colour, and 256 colours from a fixed generator.

Run from the repo root after any palette change:

    python varif-art/tools/palette_fixture.py
"""
from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import palette_check as pc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
PALETTE = ROOT / "varif-art" / "style" / "palette-v2.3.json"
OUT = ROOT / "varif-game" / "crates" / "varif-bevy" / "tests" / "data" / "palette-v2.3-nearest.txt"

GRID = [0, 37, 73, 110, 146, 183, 219, 255]
SETS = {"day": {"core", "day"}, "night": {"core", "night", "day"}, "all": None}


def samples(palette):
    seen = []
    for r in GRID:
        for g in GRID:
            for b in GRID:
                seen.append((r, g, b))
    seen += [pc.hex_to_rgb(c["hex"]) for c in palette["colours"]]
    state = 0x2545F491  # a fixed 32-bit linear congruential generator
    for _ in range(256):
        rgb = []
        for _ in range(3):
            state = (state * 1664525 + 1013904223) & 0xFFFFFFFF
            rgb.append(state >> 24)
        seen.append(tuple(rgb))
    return seen


def main() -> int:
    palette = pc.load_palette(PALETTE)
    checker = pc.Checker(palette)
    lines = [f"# Written by varif-art/tools/palette_fixture.py from {PALETTE.name}."]
    lines.append("# RRGGBB day night all (palette indices, nearest by OKLab as palette_check.py picks)")
    for rgb in samples(palette):
        picks = [checker.nearest(rgb, modes)["index"] for modes in SETS.values()]
        lines.append("%02X%02X%02X %d %d %d" % (*rgb, *picks))
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"wrote {len(lines) - 2} samples to {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
