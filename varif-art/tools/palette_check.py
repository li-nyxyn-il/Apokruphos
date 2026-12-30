#!/usr/bin/env python3
"""Palette checker for Varif / Apokruphos art (Layer 3 of the asset pipeline).

Rule (Asset Design Pipeline, Layer 3): every non-clear pixel must be an exact
colour from the locked palette. No tolerance: indexed colour, dither none.
Fully clear pixels (alpha 0) are ignored; semi-transparent pixels are checked
on their RGB.

PNG needs only the standard library (Python 3.9+). JPEG input needs Pillow
(pip install pillow). JPEG is lossy, so a fixed JPEG is always written as PNG.

Usage
    python palette_check.py check PATH [PATH ...]      # files or folders
    python palette_check.py check --json PATH ...       # machine-readable report
    python palette_check.py export palette-v2.2.hex     # write palette-v2.2.json
    python palette_check.py fix --out fixed/ PATH ...   # snap off-palette colours to the nearest swatch
    python palette_check.py fix --in-place PATH ...     # same, overwriting the files

By default the palette is the newest palette-v*.json (or .hex) in
varif-art/style, so dropping in palette-v2.2 needs no code change.
Exit code: 0 all pass, 1 any file fails, 2 usage or read error.
"""
from __future__ import annotations

import argparse
import json
import math
import re
import struct
import sys
import zlib
from pathlib import Path

STYLE_DIR = Path(__file__).resolve().parent.parent / "style"

# naming-convention.md categories, plus mob (Fauna) and flora (Flora).
CATEGORIES = {"char", "tile", "token", "banner", "sky", "prop", "ui", "item", "mob", "flora"}
MODE_TOKENS = {"day", "night", "golden", "overcast", "core"}
# Palette modes each filename mode may draw on (sprite-tile-spec.md palette table).
# A file with no mode token is expected to use core only.
ALLOWED_MODES = {
    None: {"core"},
    "core": {"core"},
    "day": {"core", "day"},
    "night": {"core", "night", "day"},  # night floors may use darker daylight steps
    "golden": {"core", "day"},
    "overcast": {"core", "day"},
}
MAX_SAMPLES = 5


# ----------------------------------------------------------------- palette --

def _version_key(path: Path):
    m = re.search(r"palette-v(\d+)\.(\d+)", path.name)
    return (int(m.group(1)), int(m.group(2))) if m else (-1, -1)


def default_palette_path() -> Path:
    found = [p for p in STYLE_DIR.glob("palette-v*.*") if p.suffix in (".json", ".hex")
             and not p.name.startswith("palette-spec")]
    if not found:
        raise FileNotFoundError(f"no palette-v*.json or .hex in {STYLE_DIR}")
    # Newest version first; at equal version prefer the compact JSON.
    return max(found, key=lambda p: (_version_key(p), p.suffix == ".json"))


def resolve_palette_path(palette_path: Path | None = None, version: str | None = None) -> Path:
    """Resolve a palette path from an explicit file, a version string (e.g. '2.2' or 'v2.2'),
    or the default newest palette in varif-art/style (currently v2.6).
    """
    if palette_path is not None:
        return Path(palette_path)
    if version is not None:
        ver = version.strip().lstrip("vV")
        for ext in (".json", ".hex"):
            candidate = STYLE_DIR / f"palette-v{ver}{ext}"
            if candidate.is_file():
                return candidate
        raise FileNotFoundError(f"no palette-v{ver}.json or .hex in {STYLE_DIR}")
    return default_palette_path()


def parse_hex_file(path: Path) -> dict:
    """Read a palette .hex file: '#RRGGBB  Name words  M|A  mode  Ramp words'."""
    text = path.read_text(encoding="utf-8")
    colours, title = [], ""
    for line in text.splitlines():
        s = line.strip()
        if not s:
            continue
        if not re.match(r"^#[0-9A-Fa-f]{6}\b", s):
            if not title and s.startswith("#"):
                title = s.lstrip("# ").strip()
            continue
        parts = s.split()
        hexcode = parts[0].upper()
        try:
            k = next(i for i, t in enumerate(parts) if i > 0 and t in ("M", "A"))
        except StopIteration:
            raise ValueError(f"{path.name}: no M/A origin flag on line: {line!r}")
        colours.append({
            "index": len(colours),
            "hex": hexcode,
            "name": " ".join(parts[1:k]),
            "origin": parts[k],
            "mode": parts[k + 1] if k + 1 < len(parts) else "core",
            "ramp": " ".join(parts[k + 2:]),
        })
    m = re.search(r"palette-v(\d+\.\d+)", path.name)
    return {
        "schema": "varif-palette/1",
        "name": "Varif locked palette",
        "version": m.group(1) if m else "",
        "title": title,
        "count": len(colours),
        "colours": colours,
    }


def load_palette(path: Path) -> dict:
    if path.suffix == ".json":
        data = json.loads(path.read_text(encoding="utf-8"))
        if "colours" not in data:
            if "colors" in data:
                data["colours"] = data["colors"]
            else:
                raise ValueError(f"{path.name} has no 'colours' (or 'colors') list (is it palette-spec?)")
        for i, c in enumerate(data["colours"]):
            c.setdefault("index", i)
        data.setdefault("count", len(data["colours"]))
    elif path.suffix == ".hex":
        data = parse_hex_file(path)
    else:
        raise ValueError(f"unsupported palette file: {path.name} (use .json or .hex)")
    hexes = [c["hex"].upper() for c in data["colours"]]
    if len(set(hexes)) != len(hexes):
        dupes = sorted({h for h in hexes if hexes.count(h) > 1})
        raise ValueError(f"{path.name}: duplicate colours {dupes}")
    data["source"] = path.name
    return data


# -------------------------------------------------------------- colour math --

def _lin(c: int) -> float:
    c /= 255.0
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def oklab(rgb):
    r, g, b = (_lin(v) for v in rgb)
    l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b
    m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b
    s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b
    l, m, s = (math.copysign(abs(v) ** (1 / 3), v) for v in (l, m, s))
    return (0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s)


def hex_to_rgb(h: str):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))


# --------------------------------------------------------------------- PNG --

class PNGError(Exception):
    pass


def _paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def read_png(path: Path):
    """Decode a PNG to (width, height, rows) where rows are lists of RGBA tuples.

    Supports every colour type and bit depth in the PNG spec, plus tRNS.
    Interlaced (Adam7) files are rejected: export without interlacing.
    """
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise PNGError("not a PNG file")
    pos, idat, plte, trns, ihdr = 8, [], None, None, None
    while pos < len(data):
        if pos + 8 > len(data):
            raise PNGError("truncated chunk header")
        length, ctype = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            ihdr = struct.unpack(">IIBBBBB", body)
        elif ctype == b"PLTE":
            plte = [tuple(body[i:i + 3]) for i in range(0, len(body), 3)]
        elif ctype == b"tRNS":
            trns = body
        elif ctype == b"IDAT":
            idat.append(body)
        elif ctype == b"IEND":
            break
    if ihdr is None:
        raise PNGError("missing IHDR")
    w, h, depth, ctype, _comp, _filt, interlace = ihdr
    if interlace:
        raise PNGError("interlaced PNG; re-export with interlacing off")
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}.get(ctype)
    if channels is None:
        raise PNGError(f"unknown colour type {ctype}")
    if ctype == 3 and plte is None:
        raise PNGError("indexed PNG without PLTE")
    try:
        raw = zlib.decompress(b"".join(idat))
    except zlib.error as e:
        raise PNGError(f"bad image data: {e}")

    bits_pp = channels * depth
    bpp = max(1, bits_pp // 8)
    stride = (w * bits_pp + 7) // 8
    if len(raw) < h * (stride + 1):
        raise PNGError("image data shorter than its header says")
    prev = bytearray(stride)
    scan = []
    p = 0
    for _y in range(h):
        f = raw[p]
        line = bytearray(raw[p + 1:p + 1 + stride])
        p += stride + 1
        if f == 1:
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 0xFF
        elif f == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif f == 3:
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif f == 4:
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                ul = prev[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + _paeth(left, prev[i], ul)) & 0xFF
        elif f != 0:
            raise PNGError(f"bad filter type {f}")
        scan.append(bytes(line))
        prev = line

    def samples(line):
        if depth == 8:
            return list(line)
        if depth == 16:
            return [line[i] for i in range(0, len(line), 2)]  # high byte
        per, mask, out = 8 // depth, (1 << depth) - 1, []
        for byte in line:
            for k in range(per):
                out.append((byte >> (8 - depth * (k + 1))) & mask)
        return out

    def scale(v):  # sub-8-bit greyscale up to 0..255
        return v * 255 // ((1 << depth) - 1) if depth < 8 else v

    trans_key = None
    if trns is not None and ctype == 0:
        trans_key = struct.unpack(">H", trns[:2])[0]
    if trns is not None and ctype == 2:
        trans_key = struct.unpack(">HHH", trns[:6])

    rows = []
    for y, line in enumerate(scan):
        s = samples(line)
        row = []
        if ctype == 3:
            for x in range(w):
                i = s[x]
                if i >= len(plte):
                    raise PNGError(f"palette index {i} out of range at ({x},{y})")
                a = trns[i] if trns is not None and i < len(trns) else 255
                row.append(plte[i] + (a,))
        elif ctype == 0:
            for x in range(w):
                v = s[x]
                g = scale(v)
                row.append((g, g, g, 0 if trans_key is not None and v == trans_key else 255))
        elif ctype == 4:
            for x in range(w):
                g = s[2 * x]
                row.append((g, g, g, s[2 * x + 1]))
        elif ctype == 2:
            for x in range(w):
                r, g, b = s[3 * x:3 * x + 3]
                a = 255
                if trans_key is not None:
                    # compare in file depth; for 16-bit the key is 16-bit
                    key = tuple(k >> 8 for k in trans_key) if depth == 16 else trans_key
                    if (r, g, b) == key:
                        a = 0
                row.append((r, g, b, a))
        else:  # 6
            for x in range(w):
                row.append(tuple(s[4 * x:4 * x + 4]))
        rows.append(row)
    return w, h, rows


JPEG_SUFFIXES = {".jpg", ".jpeg"}
IMAGE_SUFFIXES = {".png"} | JPEG_SUFFIXES


def is_jpeg(path: Path) -> bool:
    try:
        with open(path, "rb") as fh:
            return fh.read(3) == b"\xff\xd8\xff"
    except OSError:
        return False


def read_jpeg(path: Path):
    """Decode a JPEG to (width, height, RGBA rows) with Pillow, upright per its EXIF tag."""
    try:
        from PIL import Image, ImageOps
    except ImportError:
        raise PNGError("JPEG needs Pillow: run  pip install pillow")
    try:
        with Image.open(path) as im:
            im = ImageOps.exif_transpose(im).convert("RGBA")
            w, h = im.size
            raw = im.tobytes()
    except Exception as e:  # Pillow raises many types for bad files
        raise PNGError(f"cannot read JPEG: {e}")
    stride = 4 * w
    return w, h, [[tuple(raw[y * stride + 4 * x:y * stride + 4 * x + 4]) for x in range(w)]
                  for y in range(h)]


def read_image(path: Path):
    """Read a PNG or JPEG (decided by the file's bytes, not its name)."""
    return read_jpeg(path) if is_jpeg(path) else read_png(path)


# ------------------------------------------------------------------- check --

def mode_token(filename: str):
    stem = Path(filename).stem
    tokens = stem.split("_")
    if len(tokens) >= 2 and re.fullmatch(r"t[1-4]", tokens[-1]):
        return tokens[-2] if tokens[-2] in MODE_TOKENS else None
    for tok in reversed(tokens[1:]):
        if tok in MODE_TOKENS:
            return tok
    return None


class Checker:
    def __init__(self, palette: dict):
        self.palette = palette
        self.by_hex = {c["hex"].upper(): c for c in palette["colours"]}
        self.lab = {h: oklab(hex_to_rgb(h)) for h in self.by_hex}

    def nearest(self, rgb, modes=None):
        """Nearest palette colour by OKLab distance, optionally only from some palette modes."""
        key = (tuple(rgb), frozenset(modes) if modes else None)
        cache = self.__dict__.setdefault("_near", {})
        if key in cache:
            return cache[key]
        cands = [h for h in self.lab if not modes or self.by_hex[h]["mode"] in modes]
        if not cands:
            raise ValueError(f"no palette colours in modes {sorted(modes)}")
        lab = oklab(rgb)
        best = min(cands, key=lambda h: sum((a - b) ** 2 for a, b in zip(lab, self.lab[h])))
        dist = math.sqrt(sum((a - b) ** 2 for a, b in zip(lab, self.lab[best])))
        c = self.by_hex[best]
        cache[key] = {"hex": best, "name": c["name"], "index": c["index"], "mode": c["mode"],
                      "delta_oklab": round(dist, 4)}
        return cache[key]

    def check_file(self, path: Path) -> dict:
        result = {"file": str(path), "status": "pass", "offenders": [], "warnings": []}
        try:
            w, h, rows = read_image(path)
        except (PNGError, OSError) as e:
            result.update(status="error", error=str(e))
            return result
        result["size"] = [w, h]
        if is_jpeg(path):
            result["warnings"].append({
                "kind": "jpeg",
                "message": "JPEG is lossy: compression shifts colours, so it will almost never "
                           "pass. Run fix to get an on-palette PNG.",
            })
        off, used, opaque = {}, {}, 0
        for y, row in enumerate(rows):
            for x, (r, g, b, a) in enumerate(row):
                if a == 0:
                    continue
                opaque += 1
                hx = "#%02X%02X%02X" % (r, g, b)
                if hx in self.by_hex:
                    used[hx] = used.get(hx, 0) + 1
                else:
                    o = off.setdefault(hx, {"found": hx, "count": 0, "samples": []})
                    o["count"] += 1
                    if len(o["samples"]) < MAX_SAMPLES:
                        o["samples"].append([x, y])
        result["visible_pixels"] = opaque
        result["colours_used"] = len(used)
        if off:
            result["status"] = "fail"
            for o in sorted(off.values(), key=lambda o: -o["count"]):
                o["nearest"] = self.nearest(hex_to_rgb(o["found"]))
                result["offenders"].append(o)
            result["off_palette_pixels"] = sum(o["count"] for o in off.values())

        mt = mode_token(path.name)
        allowed = ALLOWED_MODES.get(mt, {"core"})
        stray = sorted({self.by_hex[hx]["mode"] for hx in used} - allowed)
        if stray:
            names = sorted(f'{hx} {self.by_hex[hx]["name"]} ({self.by_hex[hx]["mode"]})'
                           for hx in used if self.by_hex[hx]["mode"] in stray)
            label = f"mode token '{mt}'" if mt else "no mode token (core only)"
            shown = "; ".join(names[:6]) + (f"; +{len(names) - 6} more" if len(names) > 6 else "")
            result["warnings"].append({
                "kind": "mode",
                "message": f"{label} but uses {', '.join(stray)} colours: {shown}",
                "colours": names,
            })
        return result


def collect(paths, include_all: bool):
    """Files are always checked. Folders yield named assets only (category_*.png),
    and none from a preview/ folder, which the naming convention exempts."""
    out, missing = [], []
    for p in map(Path, paths):
        if p.is_file():
            out.append(p)
        elif p.is_dir():
            for f in sorted(p.rglob("*")):
                if not f.is_file() or f.suffix.lower() not in IMAGE_SUFFIXES:
                    continue
                named = f.name.split("_", 1)[0] in CATEGORIES
                if include_all or (named and "preview" not in f.relative_to(p).parts[:-1]):
                    out.append(f)
        else:
            missing.append(str(p))
    return out, missing


def format_text(results, palette, strict_mode, max_colours=10) -> str:
    lines = [f"Palette: {palette['source']} ({palette['count']} colours)"]
    for r in results:
        status = r["status"]
        if status == "pass" and r["warnings"] and strict_mode:
            status = "fail"
        tag = {"pass": "PASS", "fail": "FAIL", "error": "ERROR"}[status]
        extra = ""
        if r["status"] == "fail":
            extra = f"  {r['off_palette_pixels']} px in {len(r['offenders'])} off-palette colour(s)"
        lines.append(f"{tag:5} {r['file']}{extra}")
        if r["status"] == "error":
            lines.append(f"      {r['error']}")
        for o in r["offenders"][:max_colours]:
            n = o["nearest"]
            at = " ".join(f"({x},{y})" for x, y in o["samples"])
            more = " ..." if o["count"] > len(o["samples"]) else ""
            lines.append(f"      {o['found']} x{o['count']} at {at}{more}"
                         f" -> nearest {n['hex']} {n['name']} (dE {n['delta_oklab']})")
        if len(r["offenders"]) > max_colours:
            lines.append(f"      ... {len(r['offenders']) - max_colours} more colour(s); "
                         f"use --max-colours or --json for all")
        for wmsg in r["warnings"]:
            lines.append(f"      warn: {wmsg['message']}")
    n_fail = sum(1 for r in results if r["status"] == "fail"
                 or (strict_mode and r["status"] == "pass" and r["warnings"]))
    n_err = sum(1 for r in results if r["status"] == "error")
    n_warn = sum(1 for r in results if r["warnings"])
    lines.append(f"{len(results)} checked: {len(results) - n_fail - n_err} pass, "
                 f"{n_fail} fail, {n_err} error, {n_warn} with warnings")
    return "\n".join(lines)


# ------------------------------------------------------------------- write --

def _chunk(kind: bytes, body: bytes) -> bytes:
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


def write_png(path: Path, w: int, h: int, rows) -> str:
    """Write RGBA rows as a PNG. Returns the format written.

    Indexed colour with a tRNS alpha table (the delivery format) when the image has
    at most 256 distinct colour+alpha pairs; otherwise 8-bit RGBA. All fully clear
    pixels share one transparent entry. No colour-profile chunks are written, so
    viewers show the exact palette values.
    """
    pairs = {}
    for row in rows:
        for r, g, b, a in row:
            px = (0, 0, 0, 0) if a == 0 else (r, g, b, a)
            if px not in pairs:
                pairs[px] = None
    header = lambda ctype: _chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, ctype, 0, 0, 0))
    sig = b"\x89PNG\r\n\x1a\n"
    if len(pairs) <= 256:
        # Clear first, then opaque-last ordering keeps tRNS short.
        order = sorted(pairs, key=lambda p: (p[3] == 255, p))
        index = {p: i for i, p in enumerate(order)}
        raw = bytearray()
        for row in rows:
            raw.append(0)
            raw.extend(index[(0, 0, 0, 0) if a == 0 else (r, g, b, a)] for r, g, b, a in row)
        plte = b"".join(bytes(p[:3]) for p in order)
        alphas = [p[3] for p in order]
        n_trns = max((i + 1 for i, a in enumerate(alphas) if a != 255), default=0)
        body = sig + header(3) + _chunk(b"PLTE", plte)
        if n_trns:
            body += _chunk(b"tRNS", bytes(alphas[:n_trns]))
        fmt = "indexed"
    else:
        raw = bytearray()
        for row in rows:
            raw.append(0)
            for px in row:
                raw.extend(px)
        body = sig + header(6)
        fmt = "rgba"
    body += _chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + _chunk(b"IEND", b"")
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_bytes(body)
    tmp.replace(path)  # atomic on the same drive: a crash never leaves half a file
    return fmt


# --------------------------------------------------------------------- fix --

def fix_file(checker: "Checker", src: Path, dest, *, max_delta=None, respect_mode=False,
             dry_run=False) -> dict:
    """Swap each off-palette colour for its nearest palette colour (OKLab), keeping alpha.

    dest is the path to write, or None to only report. Colours farther than
    max_delta are left alone and reported as unfixed. With respect_mode the match
    is restricted to the palette modes the filename's mode token allows.
    """
    result = {"file": str(src), "status": "clean", "swaps": [], "unfixed": [], "written": None}
    jpeg = is_jpeg(src)
    if jpeg and dest is not None:
        # JPEG is lossy: re-encoding would put off-palette colours straight back.
        dest = Path(dest).with_suffix(".png")
        if dest.exists() and not dry_run:
            result.update(status="error",
                          error=f"would overwrite existing {dest.name}; move it or use --out")
            return result
    try:
        w, h, rows = read_image(src)
    except (PNGError, OSError) as e:
        result.update(status="error", error=str(e))
        return result
    modes = ALLOWED_MODES.get(mode_token(src.name), {"core"}) if respect_mode else None
    swap, counts = {}, {}
    for row in rows:
        for r, g, b, a in row:
            if a == 0:
                continue
            hx = "#%02X%02X%02X" % (r, g, b)
            if hx in checker.by_hex:
                continue
            counts[hx] = counts.get(hx, 0) + 1
            if hx not in swap:
                swap[hx] = checker.nearest((r, g, b), modes)
    result["pixels_changed"] = 0
    if not counts and not (jpeg and dest is not None):
        return result
    for hx in sorted(counts, key=lambda k: -counts[k]):
        n = swap[hx]
        entry = {"found": hx, "count": counts[hx], "to": n["hex"], "name": n["name"],
                 "delta_oklab": n["delta_oklab"]}
        if max_delta is not None and n["delta_oklab"] > max_delta:
            result["unfixed"].append(entry)
            del swap[hx]
        else:
            result["swaps"].append(entry)
    if counts:
        result["status"] = "unfixed" if result["unfixed"] else "fixed"
    result["pixels_changed"] = sum(e["count"] for e in result["swaps"])
    if dest is None or dry_run or not (result["swaps"] or jpeg):
        return result
    rgb_swap = {hx: hex_to_rgb(n["hex"]) for hx, n in swap.items()}
    new_rows = []
    for row in rows:
        out = []
        for r, g, b, a in row:
            if a:
                t = rgb_swap.get("#%02X%02X%02X" % (r, g, b))
                if t:
                    r, g, b = t
            out.append((r, g, b, a))
        new_rows.append(out)
    result["format"] = write_png(Path(dest), w, h, new_rows)
    result["written"] = str(dest)
    return result


def format_fix_text(results, palette, dry_run, max_colours=10) -> str:
    lines = [f"Palette: {palette['source']} ({palette['count']} colours)"
             + ("  [dry run: nothing written]" if dry_run else "")]
    for r in results:
        tag = {"clean": "CLEAN", "fixed": "FIXED", "unfixed": "PART", "error": "ERROR"}[r["status"]]
        if r["status"] == "error":
            lines.append(f"{tag:5} {r['file']}\n      {r['error']}")
            continue
        extra = ""
        if r["swaps"]:
            extra = f"  {r['pixels_changed']} px, {len(r['swaps'])} colour(s) swapped"
        if r["written"]:
            extra += f" -> {r['written']} ({r['format']} PNG)"
        lines.append(f"{tag:5} {r['file']}{extra}")
        for e in r["swaps"][:max_colours]:
            big = "  <- large shift, eyeball it" if e["delta_oklab"] > 0.05 else ""
            lines.append(f"      {e['found']} x{e['count']} -> {e['to']} {e['name']}"
                         f" (dE {e['delta_oklab']}){big}")
        if len(r["swaps"]) > max_colours:
            lines.append(f"      ... {len(r['swaps']) - max_colours} more swap(s); use --json for all")
        for e in r["unfixed"][:max_colours]:
            lines.append(f"      kept {e['found']} x{e['count']}: nearest {e['to']} {e['name']}"
                         f" is dE {e['delta_oklab']}, over --max-delta")
    counts = {k: sum(1 for r in results if r["status"] == k) for k in ("clean", "fixed", "unfixed", "error")}
    lines.append(f"{len(results)} files: {counts['fixed']} fixed, {counts['unfixed']} partly fixed, "
                 f"{counts['clean']} already clean, {counts['error']} error")
    return "\n".join(lines)


# --------------------------------------------------------------------- CLI --

def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description="Check Varif sprites against the locked palette.")
    sub = ap.add_subparsers(dest="cmd", required=True)

    c = sub.add_parser("check", help="check PNG files or folders")
    c.add_argument("paths", nargs="+")
    c.add_argument("--palette", type=Path, help="palette .json or .hex (default: newest in varif-art/style, v2.6)")
    c.add_argument("--palette-version", help="palette version from varif-art/style (e.g. 2.5 or 2.6)")
    c.add_argument("--all", action="store_true", help="in folders, check every PNG, not only named assets")
    c.add_argument("--strict-mode", action="store_true", help="fail files that use colours outside their mode token")
    c.add_argument("--json", action="store_true", help="print a JSON report")
    c.add_argument("--max-colours", type=int, default=10, help="off-palette colours listed per file in text output")

    e = sub.add_parser("export", help="write the compact palette JSON from a .hex file")
    e.add_argument("hexfile", type=Path)
    e.add_argument("-o", "--out", type=Path, help="default: same name with .json")

    fx = sub.add_parser("fix", help="swap off-palette colours for their nearest palette colour")
    fx.add_argument("paths", nargs="+")
    where = fx.add_mutually_exclusive_group(required=True)
    where.add_argument("--out", type=Path, help="write fixed copies under this folder (keeps subfolders)")
    where.add_argument("--in-place", action="store_true", help="overwrite the original files")
    where.add_argument("--dry-run", action="store_true", help="only report what would change")
    fx.add_argument("--palette", type=Path, help="palette .json or .hex (default: newest in varif-art/style, v2.6)")
    fx.add_argument("--palette-version", help="palette version from varif-art/style (e.g. 2.5 or 2.6)")
    fx.add_argument("--all", action="store_true", help="in folders, fix every PNG, not only named assets")
    fx.add_argument("--max-delta", type=float, help="leave colours farther than this OKLab distance (e.g. 0.05)")
    fx.add_argument("--respect-mode", action="store_true",
                    help="only match to colours the filename's mode token allows")
    fx.add_argument("--json", action="store_true", help="print a JSON report")
    fx.add_argument("--max-colours", type=int, default=10, help="swaps listed per file in text output")

    args = ap.parse_args(argv)

    if args.cmd == "export":
        try:
            data = parse_hex_file(args.hexfile)
        except (OSError, ValueError) as err:
            print(f"error: {err}", file=sys.stderr)
            return 2
        out = args.out or args.hexfile.with_suffix(".json")
        out.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"wrote {out} ({data['count']} colours)")
        return 0

    try:
        palette = load_palette(resolve_palette_path(args.palette, args.palette_version))
    except (OSError, ValueError) as err:
        print(f"error: {err}", file=sys.stderr)
        return 2
    files, missing = collect(args.paths, args.all)
    if missing:
        print(f"error: not found: {', '.join(missing)}", file=sys.stderr)
        return 2
    checker = Checker(palette)

    if args.cmd == "fix":
        results = []
        for f in files:
            if args.in_place:
                dest = f
            elif args.out:
                base = next((Path(p) for p in args.paths if Path(p).is_dir() and Path(p) in f.parents), None)
                dest = args.out / (f.relative_to(base) if base else f.name)
            else:
                dest = None
            results.append(fix_file(checker, f, dest, max_delta=args.max_delta,
                                    respect_mode=args.respect_mode, dry_run=args.dry_run))
        if args.json:
            print(json.dumps({"palette": palette["source"], "dry_run": args.dry_run,
                              "results": results}, indent=2))
        else:
            print(format_fix_text(results, palette, args.dry_run, args.max_colours))
        if any(r["status"] == "error" for r in results):
            return 2
        return 1 if any(r["status"] == "unfixed" for r in results) else 0

    results = [checker.check_file(f) for f in files]

    if args.json:
        print(json.dumps({"palette": palette["source"], "count": palette["count"],
                          "strict_mode": args.strict_mode, "results": results}, indent=2))
    else:
        print(format_text(results, palette, args.strict_mode, args.max_colours))

    if any(r["status"] == "error" for r in results):
        return 2
    failed = any(r["status"] == "fail" or (args.strict_mode and r["warnings"]) for r in results)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
