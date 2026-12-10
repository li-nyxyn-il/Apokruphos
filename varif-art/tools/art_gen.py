#!/usr/bin/env python3
"""AI image generation CLI for the Apokruphos / Varif art pipeline.

Reads a TOML prompt sheet, calls xAI's Grok Imagine image generation API
(POST https://api.x.ai/v1/images/generations), saves raw outputs and
reproducibility sidecar JSONs under a gitignored folder, then post-processes
each image (chroma key + magenta despill, opaque-bbox content fit with
bottom anchoring, alpha-weighted area-average downscale, binary alpha
quantisation, optional 2:1 diamond mask, OKLab palette snap to v2.3) and
validates it with palette_check.py before writing accepted candidates and a
timestamped pass/fail report to a review folder.

Never writes into the game's assets/sprites/ directory; humans promote keepers.

Requires Python 3.11+ (uses stdlib tomllib and urllib). PNG post-processing
needs only the standard library; decoding JPEG/WebP outputs from the API
needs Pillow (`pip install pillow`).

Usage
    python varif-art/tools/art_gen.py list varif-art/tools/prompts.example.toml
    python varif-art/tools/art_gen.py generate varif-art/tools/prompts.example.toml --dry-run
    python varif-art/tools/art_gen.py generate varif-art/tools/prompts.example.toml --sl SL-001 --variants 2
    python varif-art/tools/art_gen.py postprocess raw_image.png --canvas 32x32 --palette-mode core
"""
from __future__ import annotations

import argparse
import base64
from collections import deque
import datetime as dt
import itertools
import json
import math
import os
import re
import sys
import time
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import palette_check as pc  # noqa: E402

XAI_IMAGES_ENDPOINT = "https://api.x.ai/v1/images/generations"
DEFAULT_MODEL = "grok-imagine-image-2.0"
SEED_SUPPORTED = False  # xAI /v1/images/generations does not accept a seed param.

DEFAULT_CHROMA_KEY = "#FF00FF"
DEFAULT_CHROMA_KEY_MODE = "corners"
SUPPORTED_CHROMA_KEY_MODES = {"corners", "exact"}
DEFAULT_CHROMA_KEY_TOLERANCE = 60.0
MIN_SPRITE_KEYED_RATIO = 0.05
MIN_TILE_KEYED_RATIO = 0.20
DEFAULT_MIN_TILE_COLOURS = 3
DEFAULT_MAX_SINGLE_COLOUR_SHARE = 0.85
DEFAULT_OFF_RAMP_WARN_SHARE = 0.10
SUPPORTED_DOWNSCALE_MODES = {"dominant", "area"}
DEFAULT_CONTRAST_BOOST = 0.35
SUPPORTED_OUTLINE_MODES = {"off", "full", "selective"}
DEFAULT_OUTLINE_THRESHOLD = 0.35
SUPPORTED_TILE_TEXTURES = {"dither", "flat"}
MIRROR_WARNING = (
    "mirror flips key light (style guide: upper-left) and handedness; regenerate for keepers."
)
BAYER_4X4 = (
    (0, 8, 2, 10),
    (12, 4, 14, 6),
    (3, 11, 1, 9),
    (15, 7, 13, 5),
)
DEFAULT_MARGIN = (1, 1, 0, 1)  # (top, right, bottom, left)
DEFAULT_CHARACTER_REFERENCE_SIZES = ((128, 128), (64, 64))
EXPLICIT_MODE_TOKENS = {"day", "night", "golden", "overcast"}
VARIATION_META_KEYS = {"styles", "palette_mode", "negatives", "slug", "subject", "mirror_of", "ramp"}
RAMP_ALIASES: dict[str, tuple[str, ...]] = {
    "basin_green": ("Basin greens (river-basin grass)",),
    "basin_greens": ("Basin greens (river-basin grass)",),
    "golden_grass": ("Dry grass / straw", "Meadow and grass"),
    "dry_grass": ("Dry grass / straw",),
    "straw": ("Dry grass / straw",),
    "meadow_grass": ("Meadow and grass",),
    "meadow_and_grass": ("Meadow and grass",),
    "meadow": ("Meadow and grass",),
    "conifer": ("Conifer greens",),
    "conifer_greens": ("Conifer greens",),
    "needle": ("Conifer greens",),
    "night_greens": ("Conifer greens", "Meadow and grass"),
    "night_olives": ("Conifer greens", "Meadow and grass"),
    "void": ("Night black / void",),
    "core_darks": ("Night black / void",),
}

SUPPORTED_ASPECT_RATIOS = {
    "1:1", "3:4", "4:3", "9:16", "16:9", "2:3", "3:2",
    "9:19.5", "19.5:9", "9:20", "20:9", "1:2", "2:1",
    "21:9", "5:2", "auto",
}
MODEL_2_0_ONLY_RATIOS = {"21:9", "5:2"}
SUPPORTED_RESOLUTIONS = {"1k", "1.5k", "2k"}
SUPPORTED_QUALITIES = {"low", "medium", "auto"}
SUPPORTED_RESPONSE_FORMATS = {"b64_json", "url"}
MAX_BATCH_N = 10

RETRYABLE_HTTP_CODES = {429, 500, 502, 503, 504}

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
DEFAULT_RAW_DIR = REPO_ROOT / "varif-art" / "generated" / "raw"
DEFAULT_REVIEW_DIR = REPO_ROOT / "varif-art" / "generated" / "review"


class ArtGenError(Exception):
    """Base error for CLI/validation failures."""


class ApiError(ArtGenError):
    """Error returned by or encountered while calling the xAI API."""

    def __init__(self, message: str, status_code: int | None = None):
        super().__init__(message)
        self.status_code = status_code


# ------------------------------------------------------------ prompt sheet --

def _clean_text(text: str) -> str:
    return " ".join(text.split())


def _slug_token(value: str) -> str:
    """Turn a variation value into a short, filesystem-safe lowercase token (first token)."""
    cleaned = _clean_text(value)
    if not cleaned:
        return "empty"
    first = cleaned.split()[0]
    slug = re.sub(r"[^a-z0-9]+", "-", first.lower()).strip("-")
    return (slug[:24].rstrip("-")) or "var"


def _sanitize_explicit_slug(value: str) -> str:
    slug = re.sub(r"[^a-z0-9_-]+", "-", _clean_text(value).lower()).strip("-_")
    return slug or "var"


def variation_slug(variation: dict[str, str], *, explicit_slug: str | None = None) -> str:
    if explicit_slug is not None and str(explicit_slug).strip():
        return _sanitize_explicit_slug(str(explicit_slug))
    if not variation:
        return ""
    if "slug" in variation and str(variation["slug"]).strip():
        return _sanitize_explicit_slug(str(variation["slug"]))
    parts = []
    for key, value in variation.items():
        if key in VARIATION_META_KEYS:
            continue
        kslug = re.sub(r"[^a-z0-9]+", "-", key.lower()).strip("-") or "axis"
        vslug = _slug_token(str(value))
        if kslug == "variant":
            parts.append(vslug)
        elif kslug == "mode" and vslug in pc.MODE_TOKENS:
            # Bare mode token (e.g. "day", "night") so palette_check.py infers mode.
            parts.append(vslug)
        else:
            parts.append(f"{kslug}-{vslug}")
    return "_".join(parts)


def parse_chroma_key(value) -> tuple[int, int, int] | None:
    """Parse chroma_key config into an (r, g, b) tuple or None if disabled."""
    if value is None or value is False:
        return None
    if isinstance(value, str):
        s = value.strip()
        if not s or s.lower() in {"none", "off", "false"}:
            return None
        m = re.fullmatch(r"#?([0-9A-Fa-f]{6})", s)
        if not m:
            raise ArtGenError(f"chroma_key must be a 6-digit hex colour like '#FF00FF' or 'none', got {value!r}")
        h = m.group(1)
        return (int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16))
    if isinstance(value, (list, tuple)) and len(value) == 3 and all(
        isinstance(v, int) and not isinstance(v, bool) and 0 <= v <= 255 for v in value
    ):
        return (int(value[0]), int(value[1]), int(value[2]))
    raise ArtGenError(f"invalid chroma_key value: {value!r}")


def format_hex_rgb(rgb: tuple[int, int, int] | None) -> str | None:
    if rgb is None:
        return None
    return "#%02X%02X%02X" % rgb


def default_outline_for_canvas(canvas: tuple[int, int], *, diamond_mask: bool = False) -> str:
    """Default outline mode: 'off' for floor tiles, 'selective' for <=32px sprites, 'full' otherwise."""
    if diamond_mask:
        return "off"
    if min(canvas) <= 32:
        return "selective"
    return "full"


def parse_ramp_list(value) -> list[str] | None:
    """Parse ramp config (string, comma-separated string, or list of strings) into a list or None."""
    if value is None or value is False:
        return None
    if isinstance(value, str):
        parts = [p.strip() for p in value.split(",") if p.strip()]
        return parts or None
    if isinstance(value, (list, tuple)):
        out = []
        for item in value:
            if not isinstance(item, str) or not item.strip():
                raise ArtGenError(f"ramp entries must be non-empty strings, got {item!r}")
            for part in item.split(","):
                p = part.strip()
                if p:
                    out.append(p)
        return out or None
    raise ArtGenError(f"ramp must be a string or list of strings, got {value!r}")


def parse_reference_sizes(value) -> list[tuple[int, int]] | None:
    """Parse reference_sizes config into list of (w, h) tuples, [] to disable, or None for default."""
    if value is None:
        return None
    if value is False:
        return []
    if isinstance(value, str):
        s = value.strip().lower()
        if not s or s in {"none", "off", "false"}:
            return []
        return [_parse_canvas(tok) for tok in s.split(",") if tok.strip()]
    if isinstance(value, (list, tuple)):
        out = []
        for item in value:
            if isinstance(item, str):
                out.append(_parse_canvas(item))
            elif isinstance(item, (list, tuple)) and len(item) == 2 and all(
                isinstance(v, int) and not isinstance(v, bool) and v > 0 for v in item
            ):
                out.append((int(item[0]), int(item[1])))
            else:
                raise ArtGenError(f"invalid reference_sizes entry: {item!r}")
        return out
    raise ArtGenError(f"invalid reference_sizes value: {value!r}")


def _norm_ramp_key(name: str) -> str:
    return re.sub(r"[^a-z0-9]+", "_", name.lower()).strip("_")


def resolve_ramp_hexes(
    checker: pc.Checker,
    ramp_names: list[str] | None,
    *,
    palette_mode: str | None = None,
    respect_mode: bool = True,
) -> tuple[set[str] | None, list[str]]:
    """Resolve declared ramp names (+ core darks) into allowed hexes and canonical ramp names.

    Returns (None, []) when `ramp_names` is None/empty.
    """
    if not ramp_names:
        return None, []

    modes = (
        pc.ALLOWED_MODES.get(palette_mode, {"core"})
        if (respect_mode and palette_mode is not None)
        else None
    )
    all_ramps = sorted({c.get("ramp", "") for c in checker.by_hex.values() if c.get("ramp")})
    norm_to_ramps = {r: _norm_ramp_key(r) for r in all_ramps}

    matched_ramps: list[str] = []
    for raw_name in ramp_names:
        key = _norm_ramp_key(raw_name)
        found: list[str] = []
        if key in RAMP_ALIASES:
            for target in RAMP_ALIASES[key]:
                if target in norm_to_ramps:
                    found.append(target)
        if not found:
            # Exact normalized match, substring match, or singularized token match.
            tokens = [t.rstrip("s") for t in key.split("_") if t]
            for rname, rnorm in norm_to_ramps.items():
                if rnorm == key or key in rnorm or (
                    tokens and all(tok in rnorm for tok in tokens)
                ):
                    found.append(rname)
        if not found:
            raise ArtGenError(
                f"unknown palette ramp {raw_name!r} (available: {', '.join(all_ramps)})"
            )
        for rname in found:
            if rname not in matched_ramps:
                matched_ramps.append(rname)

    allowed_hexes: set[str] = set()
    for hx, info in checker.by_hex.items():
        if modes is not None and info.get("mode") not in modes:
            continue
        rname = info.get("ramp", "")
        is_core_dark = info.get("mode") == "core" and (
            rname == "Night black / void" or checker.lab[hx][0] <= 0.25
        )
        if rname in matched_ramps or is_core_dark:
            allowed_hexes.add(hx)

    if not allowed_hexes:
        raise ArtGenError(
            f"ramp constraint {ramp_names!r} matched no colours in palette_mode={palette_mode!r}"
        )
    return allowed_hexes, matched_ramps


def parse_outline_mode(value, *, default: str = "full") -> str:
    """Parse outline config into 'off', 'full', or 'selective'."""
    if value is None:
        return default
    if isinstance(value, bool):
        return "full" if value else "off"
    if isinstance(value, str):
        s = value.strip().lower()
        if s in {"none", "false", "off"}:
            return "off"
        if s in {"true", "on", "full"}:
            return "full"
        if s == "selective":
            return "selective"
    raise ArtGenError(
        f"outline must be one of {sorted(SUPPORTED_OUTLINE_MODES)} or bool, got {value!r}"
    )


def parse_contrast_boost(value, *, default: float = DEFAULT_CONTRAST_BOOST) -> float:
    """Parse contrast_boost config into a non-negative float strength."""
    if value is None:
        return default
    if isinstance(value, bool):
        return DEFAULT_CONTRAST_BOOST if value else 0.0
    if isinstance(value, (int, float)) and value >= 0:
        return float(value)
    raise ArtGenError(f"contrast_boost must be a non-negative number or bool, got {value!r}")


def parse_margin(value) -> tuple[int, int, int, int]:
    """Parse margin config into (top, right, bottom, left) non-negative ints."""
    if value is None:
        return DEFAULT_MARGIN
    if isinstance(value, bool):
        raise ArtGenError(f"invalid margin value: {value!r}")
    if isinstance(value, int):
        if value < 0:
            raise ArtGenError(f"margin values must be >= 0, got {value}")
        return (value, value, value, value)
    if isinstance(value, str):
        parts = [p.strip() for p in value.split(",") if p.strip()]
        try:
            nums = [int(p) for p in parts]
        except ValueError as exc:
            raise ArtGenError(f"margin must be int or TOP,RIGHT,BOTTOM,LEFT ints, got {value!r}") from exc
        if len(nums) == 1:
            return parse_margin(nums[0])
        if len(nums) == 4:
            return parse_margin(nums)
        raise ArtGenError(f"margin must have 1 or 4 integers, got {value!r}")
    if isinstance(value, (list, tuple)) and len(value) == 4 and all(
        isinstance(v, int) and not isinstance(v, bool) and v >= 0 for v in value
    ):
        return (int(value[0]), int(value[1]), int(value[2]), int(value[3]))
    if isinstance(value, dict):
        sides = value.get("sides")
        if sides is not None and (not isinstance(sides, int) or isinstance(sides, bool) or sides < 0):
            raise ArtGenError(f"margin.sides must be a non-negative integer, got {sides!r}")
        top = value.get("top", DEFAULT_MARGIN[0])
        bottom = value.get("bottom", DEFAULT_MARGIN[2])
        right = value.get("right", sides if sides is not None else DEFAULT_MARGIN[1])
        left = value.get("left", sides if sides is not None else DEFAULT_MARGIN[3])
        vals = (top, right, bottom, left)
        if not all(isinstance(v, int) and not isinstance(v, bool) and v >= 0 for v in vals):
            raise ArtGenError(f"margin entries must be non-negative integers, got {value!r}")
        return (int(top), int(right), int(bottom), int(left))
    raise ArtGenError(f"invalid margin value: {value!r}")


def _normalize_style_list(value, context: str) -> list[str]:
    if isinstance(value, str):
        s = value.strip()
        if not s:
            raise ArtGenError(f"{context}: style name must be non-empty")
        return [s]
    if isinstance(value, list) and value and all(isinstance(s, str) and s.strip() for s in value):
        return [s.strip() for s in value]
    raise ArtGenError(f"{context}: 'styles' must be a non-empty list of style names")


def compose_styles(sheet: dict, style_names: list[str] | None = None) -> tuple[str, list[str], list[str]]:
    """Compose one or more named [styles.<name>] blocks (or legacy [style]).

    Returns (combined_block_text, combined_negatives, resolved_style_names).
    """
    named_styles = sheet.get("styles")
    legacy_style = sheet.get("style")

    if style_names is not None:
        if not isinstance(named_styles, dict) or not named_styles:
            raise ArtGenError(
                f"shot/variation requests styles {style_names!r}, but no [styles.<name>] tables are defined"
            )
        blocks: list[str] = []
        negatives: list[str] = []
        for name in style_names:
            if name not in named_styles:
                raise ArtGenError(
                    f"unknown style block {name!r} (available: {', '.join(named_styles)})"
                )
            entry = named_styles[name]
            blk = _clean_text(entry["block"])
            if blk:
                if blk[-1] not in ".!?":
                    blk += "."
                blocks.append(blk)
            negatives.extend(entry.get("negatives", []))
        return " ".join(blocks), negatives, list(style_names)

    if isinstance(legacy_style, dict) and isinstance(legacy_style.get("block"), str) and legacy_style["block"].strip():
        return _clean_text(legacy_style["block"]), list(legacy_style.get("negatives", [])), ["default"]

    if isinstance(named_styles, dict) and "core" in named_styles:
        return compose_styles(sheet, ["core"])

    raise ArtGenError("no style block resolved: define [styles.<name>] or [style]")


def load_prompt_sheet(path: Path) -> dict:
    """Load and validate a TOML prompt sheet."""
    try:
        raw = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise ArtGenError(f"cannot read prompt sheet {path}: {exc}") from exc
    try:
        data = tomllib.loads(raw)
    except tomllib.TOMLDecodeError as exc:
        raise ArtGenError(f"invalid TOML in {path}: {exc}") from exc

    legacy_style = data.get("style")
    named_styles = data.get("styles")
    has_legacy = False
    has_named = False

    if legacy_style is not None:
        if (
            not isinstance(legacy_style, dict)
            or not isinstance(legacy_style.get("block"), str)
            or not legacy_style["block"].strip()
        ):
            raise ArtGenError(f"{path}: [style] must define a non-empty 'block' string")
        has_legacy = True

    if named_styles is not None:
        if not isinstance(named_styles, dict) or not named_styles:
            raise ArtGenError(f"{path}: [styles] must define at least one [styles.<name>] table")
        for sname, sblock in named_styles.items():
            if (
                not isinstance(sblock, dict)
                or not isinstance(sblock.get("block"), str)
                or not sblock["block"].strip()
            ):
                raise ArtGenError(f"{path}: [styles.{sname}] must define a non-empty 'block' string")
        has_named = True

    if not has_legacy and not has_named:
        raise ArtGenError(f"{path}: must define [style] or at least one [styles.<name>] table")

    defaults = data.get("defaults", {})
    if isinstance(defaults, dict):
        if "chroma_key" in defaults:
            parse_chroma_key(defaults["chroma_key"])
        if "chroma_key_mode" in defaults:
            if defaults["chroma_key_mode"] not in SUPPORTED_CHROMA_KEY_MODES:
                raise ArtGenError(
                    f"{path}: [defaults] chroma_key_mode must be one of {sorted(SUPPORTED_CHROMA_KEY_MODES)}"
                )
        if "chroma_key_tolerance" in defaults:
            tol = defaults["chroma_key_tolerance"]
            if isinstance(tol, bool) or not isinstance(tol, (int, float)) or tol < 0:
                raise ArtGenError(f"{path}: [defaults] chroma_key_tolerance must be >= 0")
        if "margin" in defaults:
            parse_margin(defaults["margin"])
        if "downscale_mode" in defaults and defaults["downscale_mode"] not in SUPPORTED_DOWNSCALE_MODES:
            raise ArtGenError(
                f"{path}: [defaults] downscale_mode must be one of {sorted(SUPPORTED_DOWNSCALE_MODES)}"
            )
        if "contrast_boost" in defaults:
            parse_contrast_boost(defaults["contrast_boost"])
        if "outline" in defaults:
            parse_outline_mode(defaults["outline"])
        if "tile_texture" in defaults and defaults["tile_texture"] not in SUPPORTED_TILE_TEXTURES:
            raise ArtGenError(
                f"{path}: [defaults] tile_texture must be one of {sorted(SUPPORTED_TILE_TEXTURES)}"
            )
        if "styles" in defaults:
            snames = _normalize_style_list(defaults["styles"], f"{path}: [defaults]")
            if not has_named or any(n not in named_styles for n in snames):
                raise ArtGenError(f"{path}: [defaults] references unknown style(s): {snames!r}")

    shots = data.get("shots")
    if not isinstance(shots, dict) or not shots:
        raise ArtGenError(f"{path}: must define at least one [shots.<SL-ID>] entry")

    for sl_id, shot in shots.items():
        if not isinstance(shot, dict):
            raise ArtGenError(f"{path}: [shots.{sl_id}] must be a table")
        if not isinstance(shot.get("subject"), str) or not shot["subject"].strip():
            raise ArtGenError(f"{path}: [shots.{sl_id}] must define a non-empty 'subject'")
        canvas = shot.get("canvas")
        if (
            not isinstance(canvas, list)
            or len(canvas) != 2
            or not all(isinstance(v, int) and v > 0 for v in canvas)
        ):
            raise ArtGenError(f"{path}: [shots.{sl_id}] 'canvas' must be [width, height] positive integers")
        if "chroma_key" in shot:
            parse_chroma_key(shot["chroma_key"])
        if "chroma_key_mode" in shot:
            if shot["chroma_key_mode"] not in SUPPORTED_CHROMA_KEY_MODES:
                raise ArtGenError(
                    f"{path}: [shots.{sl_id}] chroma_key_mode must be one of {sorted(SUPPORTED_CHROMA_KEY_MODES)}"
                )
        if "chroma_key_tolerance" in shot:
            tol = shot["chroma_key_tolerance"]
            if isinstance(tol, bool) or not isinstance(tol, (int, float)) or tol < 0:
                raise ArtGenError(f"{path}: [shots.{sl_id}] chroma_key_tolerance must be >= 0")
        if "margin" in shot:
            parse_margin(shot["margin"])
        if "downscale_mode" in shot and shot["downscale_mode"] not in SUPPORTED_DOWNSCALE_MODES:
            raise ArtGenError(
                f"{path}: [shots.{sl_id}] downscale_mode must be one of {sorted(SUPPORTED_DOWNSCALE_MODES)}"
            )
        if "contrast_boost" in shot:
            parse_contrast_boost(shot["contrast_boost"])
        if "outline" in shot:
            parse_outline_mode(shot["outline"])
        if "tile_texture" in shot and shot["tile_texture"] not in SUPPORTED_TILE_TEXTURES:
            raise ArtGenError(
                f"{path}: [shots.{sl_id}] tile_texture must be one of {sorted(SUPPORTED_TILE_TEXTURES)}"
            )
        if "styles" in shot:
            snames = _normalize_style_list(shot["styles"], f"{path}: [shots.{sl_id}]")
            if not has_named or any(n not in named_styles for n in snames):
                raise ArtGenError(f"{path}: [shots.{sl_id}] references unknown style(s): {snames!r}")
    return data


def expand_variations(shot: dict) -> list[dict]:
    """Expand a shot's variation grid (dict of axes), list of variation tables, or list of strings."""
    variations = shot.get("variations")
    if not variations:
        return [{}]
    if isinstance(variations, list):
        out = []
        for item in variations:
            if isinstance(item, dict):
                out.append(dict(item))
            else:
                out.append({"variant": str(item)})
        return out
    if isinstance(variations, dict):
        axes = list(variations.keys())
        value_lists = []
        for axis in axes:
            vals = variations[axis]
            if not isinstance(vals, list) or not vals:
                raise ArtGenError(f"variation axis '{axis}' must be a non-empty list")
            if axis == "styles":
                value_lists.append(vals)
            else:
                value_lists.append([str(v) for v in vals])
        return [dict(zip(axes, combo)) for combo in itertools.product(*value_lists)]
    raise ArtGenError("'variations' must be a list of strings/tables or a table of axis lists")


def assemble_prompt(
    style_block: str,
    subject: str,
    variation: dict[str, str] | None = None,
    negatives: list[str] | None = None,
) -> tuple[str, dict]:
    """Assemble final prompt text from style block + subject + variation + negatives."""
    style_clean = _clean_text(style_block)
    subject_clean = _clean_text(subject)

    var_text = ""
    if variation:
        content_items = {k: str(v) for k, v in variation.items() if k not in VARIATION_META_KEYS}
        if list(content_items.keys()) == ["variant"]:
            var_text = _clean_text(content_items["variant"])
        elif content_items:
            var_text = ", ".join(f"{k}: {_clean_text(v)}" for k, v in content_items.items())

    dedup_negatives: list[str] = []
    seen: set[str] = set()
    for item in negatives or []:
        c = _clean_text(str(item))
        key = c.lower()
        if c and key not in seen:
            seen.add(key)
            dedup_negatives.append(c)

    segments = [style_clean, subject_clean]
    if var_text:
        segments.append(var_text)

    parts = []
    for seg in segments:
        if not seg:
            continue
        if seg[-1] not in ".!?":
            seg = seg + "."
        parts.append(seg)
    if dedup_negatives:
        parts.append("Avoid: " + ", ".join(dedup_negatives) + ".")

    final_prompt = " ".join(parts)
    breakdown = {
        "style_block": style_clean,
        "subject": subject_clean,
        "variation_text": var_text,
        "negatives": dedup_negatives,
    }
    return final_prompt, breakdown


def _validate_api_params(
    *,
    model: str,
    aspect_ratio: str | None,
    resolution: str | None,
    quality: str | None,
    response_format: str,
    variants: int,
) -> None:
    if variants < 1:
        raise ArtGenError(f"variants must be >= 1, got {variants}")
    if aspect_ratio is not None:
        if aspect_ratio not in SUPPORTED_ASPECT_RATIOS:
            raise ArtGenError(
                f"unsupported aspect_ratio {aspect_ratio!r}; "
                f"choose from {sorted(SUPPORTED_ASPECT_RATIOS)}"
            )
        if aspect_ratio in MODEL_2_0_ONLY_RATIOS and model != "grok-imagine-image-2.0":
            raise ArtGenError(
                f"aspect_ratio {aspect_ratio!r} is only supported on 'grok-imagine-image-2.0'"
            )
    if resolution is not None and resolution not in SUPPORTED_RESOLUTIONS:
        raise ArtGenError(
            f"unsupported resolution {resolution!r}; choose from {sorted(SUPPORTED_RESOLUTIONS)}"
        )
    if quality is not None:
        if quality not in SUPPORTED_QUALITIES:
            raise ArtGenError(
                f"unsupported quality {quality!r}; choose from {sorted(SUPPORTED_QUALITIES)}"
            )
        if model != "grok-imagine-image-2.0":
            raise ArtGenError(
                f"'quality' parameter is only supported on 'grok-imagine-image-2.0', not {model!r}"
            )
    if response_format not in SUPPORTED_RESPONSE_FORMATS:
        raise ArtGenError(
            f"unsupported response_format {response_format!r}; "
            f"choose from {sorted(SUPPORTED_RESPONSE_FORMATS)}"
        )


def resolve_jobs(
    sheet: dict,
    *,
    sl_ids: list[str] | None = None,
    variants_override: int | None = None,
    variation_filter: str | None = None,
    model_override: str | None = None,
    resolution_override: str | None = None,
    quality_override: str | None = None,
    response_format_override: str | None = None,
) -> list[dict]:
    """Expand a prompt sheet into concrete generation jobs."""
    defaults = sheet.get("defaults", {})
    shots = sheet["shots"]

    if sl_ids:
        selected_ids = []
        for item in sl_ids:
            for token in item.split(","):
                t = token.strip()
                if t:
                    selected_ids.append(t)
        unknown = [s for s in selected_ids if s not in shots]
        if unknown:
            raise ArtGenError(
                f"unknown SL id(s): {', '.join(unknown)} (available: {', '.join(shots)})"
            )
    else:
        selected_ids = list(shots.keys())

    jobs = []
    for sl_id in selected_ids:
        shot = shots[sl_id]
        model = model_override or shot.get("model") or defaults.get("model") or DEFAULT_MODEL
        resolution = resolution_override or shot.get("resolution") or defaults.get("resolution")
        quality = quality_override or shot.get("quality") or defaults.get("quality")
        if model != "grok-imagine-image-2.0" and quality_override is None and "quality" not in shot:
            # Don't leak the 2.0 default quality onto non-2.0 models.
            quality = None
        response_format = (
            response_format_override
            or shot.get("response_format")
            or defaults.get("response_format")
            or "b64_json"
        )
        aspect_ratio = shot.get("aspect_ratio") or defaults.get("aspect_ratio")
        variants = (
            variants_override
            if variants_override is not None
            else int(shot.get("variants", defaults.get("variants", 1)))
        )

        _validate_api_params(
            model=model,
            aspect_ratio=aspect_ratio,
            resolution=resolution,
            quality=quality,
            response_format=response_format,
            variants=variants,
        )

        raw_chroma = (
            shot["chroma_key"]
            if "chroma_key" in shot
            else defaults.get("chroma_key", DEFAULT_CHROMA_KEY)
        )
        chroma_key_rgb = parse_chroma_key(raw_chroma)
        chroma_key_mode = (
            shot["chroma_key_mode"]
            if "chroma_key_mode" in shot
            else defaults.get("chroma_key_mode", DEFAULT_CHROMA_KEY_MODE)
        )
        if chroma_key_mode not in SUPPORTED_CHROMA_KEY_MODES:
            raise ArtGenError(
                f"[shots.{sl_id}] unsupported chroma_key_mode {chroma_key_mode!r}; "
                f"choose from {sorted(SUPPORTED_CHROMA_KEY_MODES)}"
            )
        chroma_key_tol = float(
            shot["chroma_key_tolerance"]
            if "chroma_key_tolerance" in shot
            else defaults.get("chroma_key_tolerance", DEFAULT_CHROMA_KEY_TOLERANCE)
        )
        chroma_key_despill = bool(
            shot["chroma_key_despill"]
            if "chroma_key_despill" in shot
            else defaults.get("chroma_key_despill", True)
        )
        margin = parse_margin(
            shot["margin"] if "margin" in shot else defaults.get("margin", DEFAULT_MARGIN)
        )
        is_tile = bool(shot.get("diamond_mask", False))
        downscale_explicit = ("downscale_mode" in shot) or ("downscale_mode" in defaults)
        downscale_mode = (
            shot["downscale_mode"]
            if "downscale_mode" in shot
            else defaults.get("downscale_mode", "dominant")
        )
        if downscale_mode not in SUPPORTED_DOWNSCALE_MODES:
            raise ArtGenError(
                f"[shots.{sl_id}] unsupported downscale_mode {downscale_mode!r}; "
                f"choose from {sorted(SUPPORTED_DOWNSCALE_MODES)}"
            )
        raw_contrast = (
            shot["contrast_boost"]
            if "contrast_boost" in shot
            else defaults.get("contrast_boost", 0.0 if is_tile else DEFAULT_CONTRAST_BOOST)
        )
        contrast_boost = parse_contrast_boost(raw_contrast, default=0.0 if is_tile else DEFAULT_CONTRAST_BOOST)
        raw_outline = (
            shot["outline"]
            if "outline" in shot
            else defaults.get("outline")
        )
        outline_default = default_outline_for_canvas(tuple(shot["canvas"]), diamond_mask=is_tile)
        outline_mode = parse_outline_mode(raw_outline, default=outline_default)
        outline_threshold = float(
            shot["outline_threshold"]
            if "outline_threshold" in shot
            else defaults.get("outline_threshold", DEFAULT_OUTLINE_THRESHOLD)
        )
        tile_texture = (
            shot["tile_texture"]
            if "tile_texture" in shot
            else defaults.get("tile_texture", "flat")
        )
        if tile_texture not in SUPPORTED_TILE_TEXTURES:
            raise ArtGenError(
                f"[shots.{sl_id}] unsupported tile_texture {tile_texture!r}; "
                f"choose from {sorted(SUPPORTED_TILE_TEXTURES)}"
            )
        shot_ramp = parse_ramp_list(shot["ramp"] if "ramp" in shot else defaults.get("ramp"))
        min_tile_colours = int(
            shot["min_tile_colours"]
            if "min_tile_colours" in shot
            else defaults.get("min_tile_colours", DEFAULT_MIN_TILE_COLOURS)
        )
        off_ramp_warn_share = float(
            shot["off_ramp_warn_share"]
            if "off_ramp_warn_share" in shot
            else defaults.get("off_ramp_warn_share", DEFAULT_OFF_RAMP_WARN_SHARE)
        )
        shot_explicit_refs = "reference_sizes" in shot
        if shot_explicit_refs:
            ref_sizes = parse_reference_sizes(shot["reference_sizes"]) or []
        elif shot.get("category") == "char" and not is_tile:
            default_refs = parse_reference_sizes(defaults.get("reference_sizes"))
            ref_sizes = (
                default_refs
                if default_refs is not None
                else list(DEFAULT_CHARACTER_REFERENCE_SIZES)
            )
        else:
            ref_sizes = []

        shot_styles = (
            _normalize_style_list(shot["styles"], f"[shots.{sl_id}]")
            if "styles" in shot
            else (
                _normalize_style_list(defaults["styles"], "[defaults]")
                if "styles" in defaults
                else None
            )
        )
        mode_styles = shot.get("mode_styles") if isinstance(shot.get("mode_styles"), dict) else {}
        mirror_facings = (
            {str(k).lower(): str(v) for k, v in shot["mirror_facings"].items()}
            if isinstance(shot.get("mirror_facings"), dict)
            else {}
        )
        shot_mirror_of = shot.get("mirror_of")

        variations = expand_variations(shot)
        for raw_variation in variations:
            var_styles_raw = raw_variation.get("styles")
            var_palette_mode = raw_variation.get("palette_mode")
            var_negatives = list(raw_variation.get("negatives", [])) if isinstance(raw_variation.get("negatives"), list) else []
            var_slug_override = raw_variation.get("slug")
            var_subject = raw_variation.get("subject")
            var_mirror_of = raw_variation.get("mirror_of")
            var_ramp = parse_ramp_list(raw_variation.get("ramp")) if "ramp" in raw_variation else shot_ramp
            variation = {
                k: str(v) for k, v in raw_variation.items() if k not in VARIATION_META_KEYS
            }

            if var_mirror_of is None:
                facing_val = variation.get("facing")
                if facing_val is not None:
                    facing_tok = _slug_token(facing_val)
                    if facing_tok in mirror_facings:
                        var_mirror_of = mirror_facings[facing_tok]
                if var_mirror_of is None and isinstance(shot_mirror_of, str) and shot_mirror_of.strip():
                    var_mirror_of = shot_mirror_of.strip()

            if var_styles_raw is not None:
                style_names = _normalize_style_list(var_styles_raw, f"[shots.{sl_id}].variations")
            elif variation.get("mode") in mode_styles:
                style_names = _normalize_style_list(
                    mode_styles[variation["mode"]],
                    f"[shots.{sl_id}].mode_styles.{variation['mode']}",
                )
            else:
                style_names = shot_styles

            style_block, style_negatives, resolved_styles = compose_styles(sheet, style_names)
            combined_negatives = style_negatives + list(shot.get("negatives", [])) + var_negatives

            effective_subject = (
                var_subject
                if isinstance(var_subject, str) and var_subject.strip()
                else shot["subject"]
            )
            vslug = variation_slug(variation, explicit_slug=var_slug_override)
            prompt, prompt_parts = assemble_prompt(
                style_block, effective_subject, variation, combined_negatives
            )
            prompt_parts["styles"] = resolved_styles
            if variation_filter:
                needle = variation_filter.lower()
                haystack = f"{vslug} {prompt_parts['variation_text']}".lower()
                if needle not in haystack:
                    continue

            palette_mode = var_palette_mode or shot.get("palette_mode")
            if variation.get("mode") in pc.MODE_TOKENS:
                palette_mode = variation["mode"]

            jobs.append({
                "sl_id": sl_id,
                "shot_name": shot.get("name", sl_id),
                "category": shot.get("category"),
                "canvas": tuple(shot["canvas"]),
                "palette_mode": palette_mode,
                "diamond_mask": bool(shot.get("diamond_mask", False)),
                "styles": resolved_styles,
                "chroma_key": format_hex_rgb(chroma_key_rgb),
                "chroma_key_mode": chroma_key_mode,
                "chroma_key_tolerance": chroma_key_tol,
                "chroma_key_despill": chroma_key_despill,
                "margin": list(margin),
                "downscale_mode": downscale_mode,
                "downscale_explicit": downscale_explicit,
                "contrast_boost": contrast_boost,
                "outline": outline_mode,
                "outline_threshold": outline_threshold,
                "tile_texture": tile_texture,
                "ramp": var_ramp,
                "min_tile_colours": min_tile_colours,
                "off_ramp_warn_share": off_ramp_warn_share,
                "reference_sizes": [list(s) for s in ref_sizes],
                "explicit_reference_sizes": shot_explicit_refs,
                "mirror_of": str(var_mirror_of).strip() if var_mirror_of is not None and str(var_mirror_of).strip() else None,
                "variation": variation,
                "variation_slug": vslug,
                "prompt": prompt,
                "prompt_parts": prompt_parts,
                "model": model,
                "aspect_ratio": aspect_ratio,
                "resolution": resolution,
                "quality": quality,
                "response_format": response_format,
                "variants": variants,
            })

    return jobs


# --------------------------------------------------------------- naming io --

def utc_timestamp(now: dt.datetime | None = None) -> tuple[str, str]:
    """Return (compact_slug, iso_utc) timestamps."""
    current = (now or dt.datetime.now(dt.timezone.utc)).astimezone(dt.timezone.utc)
    return current.strftime("%Y%m%dT%H%M%SZ"), current.strftime("%Y-%m-%dT%H:%M:%SZ")


def build_artifact_stem(
    sl_id: str,
    var_slug: str,
    variant_index: int,
    timestamp_slug: str,
    *,
    palette_mode: str | None = None,
) -> str:
    safe_sl = re.sub(r"[^A-Za-z0-9_-]+", "-", sl_id).strip("-")
    tokens = [safe_sl]
    if var_slug:
        tokens.append(var_slug)
    if palette_mode in EXPLICIT_MODE_TOKENS:
        existing = var_slug.split("_") if var_slug else []
        if palette_mode not in existing:
            tokens.append(palette_mode)
    tokens.append(f"v{variant_index:02d}")
    tokens.append(timestamp_slug)
    return "_".join(tokens)


def detect_image_format(data: bytes, mime_type: str | None = None) -> tuple[str, str]:
    """Return (extension, mime_type) inspected from raw image bytes."""
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        return ".png", "image/png"
    if data[:3] == b"\xff\xd8\xff":
        return ".jpg", "image/jpeg"
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        return ".webp", "image/webp"
    if mime_type:
        low = mime_type.lower()
        if "png" in low:
            return ".png", "image/png"
        if "jpeg" in low or "jpg" in low:
            return ".jpg", "image/jpeg"
        if "webp" in low:
            return ".webp", "image/webp"
    return ".bin", mime_type or "application/octet-stream"


# -------------------------------------------------------------- xAI client --

def build_request_payload(job: dict, n: int) -> dict:
    """Build the JSON request body for POST /v1/images/generations."""
    payload: dict = {
        "model": job["model"],
        "prompt": job["prompt"],
        "n": n,
        "response_format": job["response_format"],
    }
    if job.get("aspect_ratio"):
        payload["aspect_ratio"] = job["aspect_ratio"]
    if job.get("resolution"):
        payload["resolution"] = job["resolution"]
    if job.get("quality") and job["model"] == "grok-imagine-image-2.0":
        payload["quality"] = job["quality"]
    return payload


def _parse_error_body(raw_bytes: bytes) -> str:
    if not raw_bytes:
        return ""
    text = raw_bytes.decode("utf-8", errors="replace").strip()
    try:
        parsed = json.loads(text)
    except json.JSONDecodeError:
        return text[:300]
    if isinstance(parsed, dict):
        err = parsed.get("error")
        if isinstance(err, dict):
            return str(err.get("message") or err.get("code") or parsed)
        if isinstance(err, str):
            return err
        if "message" in parsed:
            return str(parsed["message"])
    return text[:300]


def _retry_delay(attempt: int, base_delay: float, retry_after: str | None) -> float:
    if retry_after:
        try:
            val = float(retry_after)
            if val >= 0:
                return val
        except ValueError:
            pass
    return base_delay * (2 ** attempt)


def call_xai_images(
    payload: dict,
    *,
    api_key: str,
    endpoint: str = XAI_IMAGES_ENDPOINT,
    timeout: float = 120.0,
    max_retries: int = 3,
    base_delay: float = 1.0,
    opener=None,
    sleep_fn=time.sleep,
) -> dict:
    """POST a generation request to xAI's image endpoint with retries on 429/5xx."""
    if not api_key:
        raise ApiError("XAI_API_KEY is not set; export XAI_API_KEY in your environment")

    open_url = opener or urllib.request.urlopen
    body = json.dumps(payload).encode("utf-8")
    headers = {
        "Authorization": f"Bearer {api_key}",
        "Content-Type": "application/json",
        "Accept": "application/json",
    }

    for attempt in range(max_retries + 1):
        req = urllib.request.Request(endpoint, data=body, headers=headers, method="POST")
        try:
            with open_url(req, timeout=timeout) as resp:
                raw = resp.read()
            try:
                parsed = json.loads(raw.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError) as exc:
                raise ApiError(f"invalid JSON response from {endpoint}: {exc}") from exc
            if not isinstance(parsed, dict) or not isinstance(parsed.get("data"), list):
                raise ApiError(f"unexpected response shape from {endpoint}: missing 'data' list")
            return parsed
        except urllib.error.HTTPError as exc:
            code = exc.code
            err_body = exc.read() if exc.fp is not None else b""
            detail = _parse_error_body(err_body)
            retry_after = exc.headers.get("Retry-After") if exc.headers else None
            if code in RETRYABLE_HTTP_CODES and attempt < max_retries:
                delay = _retry_delay(attempt, base_delay, retry_after)
                sleep_fn(delay)
                continue
            if code == 401:
                raise ApiError(
                    "xAI API authentication failed (HTTP 401): check that XAI_API_KEY is valid",
                    status_code=code,
                ) from exc
            if code == 429:
                raise ApiError(
                    f"xAI API rate limit exceeded (HTTP 429) after {max_retries + 1} attempts"
                    + (f": {detail}" if detail else ""),
                    status_code=code,
                ) from exc
            raise ApiError(
                f"xAI API returned HTTP {code}" + (f": {detail}" if detail else ""),
                status_code=code,
            ) from exc
        except (urllib.error.URLError, TimeoutError, OSError) as exc:
            if attempt < max_retries:
                sleep_fn(_retry_delay(attempt, base_delay, None))
                continue
            raise ApiError(f"network error calling {endpoint}: {exc}") from exc

    raise ApiError(f"exhausted retries calling {endpoint}")


def download_image_url(
    url: str,
    *,
    timeout: float = 60.0,
    max_retries: int = 3,
    base_delay: float = 1.0,
    opener=None,
    sleep_fn=time.sleep,
) -> tuple[bytes, str | None]:
    """Download an image returned as a temporary URL."""
    open_url = opener or urllib.request.urlopen
    for attempt in range(max_retries + 1):
        req = urllib.request.Request(url, method="GET")
        try:
            with open_url(req, timeout=timeout) as resp:
                ctype = resp.headers.get("Content-Type") if resp.headers else None
                return resp.read(), ctype
        except urllib.error.HTTPError as exc:
            if exc.code in RETRYABLE_HTTP_CODES and attempt < max_retries:
                retry_after = exc.headers.get("Retry-After") if exc.headers else None
                sleep_fn(_retry_delay(attempt, base_delay, retry_after))
                continue
            raise ApiError(f"failed to download generated image (HTTP {exc.code})", status_code=exc.code) from exc
        except (urllib.error.URLError, TimeoutError, OSError) as exc:
            if attempt < max_retries:
                sleep_fn(_retry_delay(attempt, base_delay, None))
                continue
            raise ApiError(f"network error downloading generated image: {exc}") from exc
    raise ApiError("exhausted retries downloading generated image")


def extract_request_cost(usage: dict | None) -> float | None:
    """Extract USD cost from an xAI API usage object if present."""
    if not isinstance(usage, dict):
        return None
    for key in ("cost_usd", "cost", "total_cost"):
        val = usage.get(key)
        if isinstance(val, (int, float)) and not isinstance(val, bool):
            return round(float(val), 6)
    ticks = usage.get("cost_in_usd_ticks")
    if isinstance(ticks, (int, float)) and not isinstance(ticks, bool):
        return round(float(ticks) / 1e10, 6)
    cents = usage.get("cost_in_cents")
    if isinstance(cents, (int, float)) and not isinstance(cents, bool):
        return round(float(cents) / 100.0, 6)
    return None


def fetch_job_images(
    job: dict,
    *,
    api_key: str,
    endpoint: str = XAI_IMAGES_ENDPOINT,
    timeout: float = 120.0,
    max_retries: int = 3,
    base_delay: float = 1.0,
    opener=None,
    sleep_fn=time.sleep,
    request_records: list[dict] | None = None,
    request_counter: list[int] | None = None,
) -> list[dict]:
    """Request `job['variants']` images from xAI (chunked to <=10 per request)."""
    remaining = job["variants"]
    items = []
    counter = request_counter if request_counter is not None else [0]
    while remaining > 0:
        batch_n = min(MAX_BATCH_N, remaining)
        payload = build_request_payload(job, n=batch_n)
        response = call_xai_images(
            payload,
            api_key=api_key,
            endpoint=endpoint,
            timeout=timeout,
            max_retries=max_retries,
            base_delay=base_delay,
            opener=opener,
            sleep_fn=sleep_fn,
        )
        counter[0] += 1
        request_id = f"req-{counter[0]:04d}"
        usage = response.get("usage")
        req_cost = extract_request_cost(usage)
        batch_data = response["data"]
        batch_len = len(batch_data)
        cost_share = (
            round(req_cost / batch_len, 6)
            if (req_cost is not None and batch_len > 0)
            else None
        )
        if request_records is not None:
            request_records.append({
                "request_id": request_id,
                "sl_id": job["sl_id"],
                "variation_slug": job["variation_slug"],
                "model": job["model"],
                "n_requested": batch_n,
                "n_returned": batch_len,
                "usage": usage,
                "cost_usd": req_cost,
            })

        for entry in batch_data:
            mime_type = entry.get("mime_type")
            if entry.get("b64_json"):
                try:
                    raw_bytes = base64.b64decode(entry["b64_json"])
                except Exception as exc:
                    raise ApiError(f"failed to decode b64_json image: {exc}") from exc
            elif entry.get("url"):
                raw_bytes, dl_mime = download_image_url(
                    entry["url"],
                    timeout=timeout,
                    max_retries=max_retries,
                    base_delay=base_delay,
                    opener=opener,
                    sleep_fn=sleep_fn,
                )
                mime_type = mime_type or dl_mime
            else:
                raise ApiError("API image entry contained neither 'b64_json' nor 'url'")

            ext, detected_mime = detect_image_format(raw_bytes, mime_type)
            items.append({
                "bytes": raw_bytes,
                "ext": ext,
                "mime_type": detected_mime,
                "revised_prompt": entry.get("revised_prompt"),
                "request_payload": payload,
                "request_id": request_id,
                "batch_size": batch_len,
                "request_cost": req_cost,
                "cost_share_usd": cost_share,
                "usage": usage,
            })
        remaining -= batch_n
    return items


# --------------------------------------------------------- post-processing --

def decode_image_file(path: Path):
    """Decode PNG, JPEG, or WebP to (width, height, RGBA rows)."""
    head = path.read_bytes()[:12]
    if head[:8] == b"\x89PNG\r\n\x1a\n":
        return pc.read_png(path)
    if head[:3] == b"\xff\xd8\xff":
        return pc.read_jpeg(path)
    if head[:4] == b"RIFF" and head[8:12] == b"WEBP":
        try:
            from PIL import Image, ImageOps
        except ImportError as exc:
            raise pc.PNGError("WebP needs Pillow: run  pip install pillow") from exc
        try:
            with Image.open(path) as im:
                im = ImageOps.exif_transpose(im).convert("RGBA")
                w, h = im.size
                raw = im.tobytes()
        except Exception as exc:
            raise pc.PNGError(f"cannot read WebP: {exc}") from exc
        stride = 4 * w
        rows = [
            [tuple(raw[y * stride + 4 * x:y * stride + 4 * x + 4]) for x in range(w)]
            for y in range(h)
        ]
        return w, h, rows
    return pc.read_image(path)


def _is_magenta_hsv(r: int, g: int, b: int) -> bool:
    """Return True if RGB falls in the magenta/pink HSV band (H 290..345, S >= 0.5, V >= 0.3)."""
    mx = r if r >= g and r >= b else (g if g >= b else b)
    if mx < 77:  # V < 0.3 (76.5 / 255)
        return False
    mn = r if r <= g and r <= b else (g if g <= b else b)
    diff = mx - mn
    if diff == 0 or diff * 2 < mx:  # S < 0.5
        return False
    if mx == r:
        if b < g:
            return False
        hue = 360.0 + 60.0 * (g - b) / diff
    elif mx == b:
        if r < g:
            return False
        hue = 240.0 + 60.0 * (r - g) / diff
    else:
        return False
    return 290.0 <= hue <= 345.0


def _sample_border_median(rows, w: int, h: int) -> tuple[int, int, int] | None:
    """Sample the four corner patches and four edge strips and return median opaque RGB."""
    corner = max(1, min(8, w // 16, h // 16))
    rs: list[int] = []
    gs: list[int] = []
    bs: list[int] = []
    seen: set[tuple[int, int]] = set()

    def add_pt(x: int, y: int) -> None:
        if (x, y) in seen:
            return
        seen.add((x, y))
        r, g, b, a = rows[y][x]
        if a > 0:
            rs.append(r)
            gs.append(g)
            bs.append(b)

    # Edge strips (top, bottom, left, right)
    for x in range(w):
        add_pt(x, 0)
        add_pt(x, h - 1)
    for y in range(h):
        add_pt(0, y)
        add_pt(w - 1, y)

    # Corner patches
    for cy in range(corner):
        for cx in range(corner):
            add_pt(cx, cy)
            add_pt(w - 1 - cx, cy)
            add_pt(cx, h - 1 - cy)
            add_pt(w - 1 - cx, h - 1 - cy)

    if not rs:
        return None
    rs.sort()
    gs.sort()
    bs.sort()
    mid = len(rs) // 2
    return (rs[mid], gs[mid], bs[mid])


def chroma_key_rows(
    rows,
    key_rgb: tuple[int, int, int] | None,
    *,
    tolerance: float = DEFAULT_CHROMA_KEY_TOLERANCE,
    despill: bool = True,
    mode: str = DEFAULT_CHROMA_KEY_MODE,
) -> tuple[list, dict]:
    """Key background pixels to transparent and despill 1-2 px fringes touching keyed pixels.

    Modes:
    - `corners` (default): sample border/corner pixels for dominant median colour,
      accept pixels near that colour or in the magenta HSV band (H 290-345, S>=0.5,
      V>=0.3), and flood-fill from image borders so interior pinks stay intact.
    - `exact`: globally key pixels within `tolerance` RGB distance of `key_rgb`.
    """
    if mode not in SUPPORTED_CHROMA_KEY_MODES:
        raise ArtGenError(
            f"unsupported chroma_key_mode {mode!r}; choose from {sorted(SUPPORTED_CHROMA_KEY_MODES)}"
        )
    h = len(rows)
    w = len(rows[0]) if h else 0
    if key_rgb is None or w == 0 or h == 0:
        return [list(row) for row in rows], {
            "enabled": False,
            "mode": mode,
            "key": format_hex_rgb(key_rgb),
            "sampled_key": None,
            "tolerance": tolerance,
            "pixels_keyed": 0,
            "pixels_despilled": 0,
            "keyed_ratio": 0.0,
        }

    kr, kg, kb = key_rgb
    tol_sq = tolerance * tolerance
    keyed = bytearray(w * h)
    pixels_keyed = 0
    sampled_rgb: tuple[int, int, int] | None = None

    is_magenta_key = kr > kg and kb > kg
    is_green_key = kg > kr and kg > kb
    is_blue_key = kb > kr and kb > kg

    if mode == "exact":
        out = []
        for y, row in enumerate(rows):
            row_off = y * w
            out_row = []
            for x, (r, g, b, a) in enumerate(row):
                if a == 0:
                    out_row.append((0, 0, 0, 0))
                    continue
                dr = r - kr
                dg = g - kg
                db = b - kb
                if dr * dr + dg * dg + db * db <= tol_sq:
                    keyed[row_off + x] = 1
                    pixels_keyed += 1
                    out_row.append((0, 0, 0, 0))
                else:
                    out_row.append((r, g, b, a))
            out.append(out_row)
    else:
        # `corners` mode: sample borders, accept near sampled colour + magenta HSV band,
        # and flood-fill from image borders so interior subject pink is preserved.
        sampled_rgb = _sample_border_median(rows, w, h)
        use_sampled = False
        sr, sg, sb = kr, kg, kb
        if sampled_rgb is not None:
            sr, sg, sb = sampled_rgb
            s_dr = sr - kr
            s_dg = sg - kg
            s_db = sb - kb
            s_dist_sq = s_dr * s_dr + s_dg * s_dg + s_db * s_db
            if is_magenta_key:
                use_sampled = _is_magenta_hsv(sr, sg, sb) or s_dist_sq <= tol_sq
            else:
                wide_tol = max(tolerance * 2.5, 160.0)
                use_sampled = s_dist_sq <= wide_tol * wide_tol

        match_cache: dict[tuple[int, int, int], bool] = {}

        def matches_bg(r: int, g: int, b: int) -> bool:
            rgb = (r, g, b)
            cached = match_cache.get(rgb)
            if cached is not None:
                return cached
            dr = r - kr
            dg = g - kg
            db = b - kb
            hit = (dr * dr + dg * dg + db * db) <= tol_sq
            if not hit and use_sampled:
                sdr = r - sr
                sdg = g - sg
                sdb = b - sb
                hit = (sdr * sdr + sdg * sdg + sdb * sdb) <= tol_sq
            if not hit and is_magenta_key:
                hit = _is_magenta_hsv(r, g, b)
            match_cache[rgb] = hit
            return hit

        visited = bytearray(w * h)
        queue: deque[int] = deque()

        def try_seed(x: int, y: int) -> None:
            idx = y * w + x
            if visited[idx]:
                return
            r, g, b, a = rows[y][x]
            if a == 0 or matches_bg(r, g, b):
                visited[idx] = 1
                queue.append(idx)

        for x in range(w):
            try_seed(x, 0)
            if h > 1:
                try_seed(x, h - 1)
        for y in range(1, h - 1):
            try_seed(0, y)
            if w > 1:
                try_seed(w - 1, y)

        while queue:
            idx = queue.popleft()
            y = idx // w
            x = idx - y * w
            r, g, b, a = rows[y][x]
            if a > 0:
                keyed[idx] = 1
                pixels_keyed += 1
            if x > 0:
                nidx = idx - 1
                if not visited[nidx]:
                    nr, ng, nb, na = rows[y][x - 1]
                    if na == 0 or matches_bg(nr, ng, nb):
                        visited[nidx] = 1
                        queue.append(nidx)
            if x + 1 < w:
                nidx = idx + 1
                if not visited[nidx]:
                    nr, ng, nb, na = rows[y][x + 1]
                    if na == 0 or matches_bg(nr, ng, nb):
                        visited[nidx] = 1
                        queue.append(nidx)
            if y > 0:
                nidx = idx - w
                if not visited[nidx]:
                    nr, ng, nb, na = rows[y - 1][x]
                    if na == 0 or matches_bg(nr, ng, nb):
                        visited[nidx] = 1
                        queue.append(nidx)
            if y + 1 < h:
                nidx = idx + w
                if not visited[nidx]:
                    nr, ng, nb, na = rows[y + 1][x]
                    if na == 0 or matches_bg(nr, ng, nb):
                        visited[nidx] = 1
                        queue.append(nidx)

        out = []
        for y, row in enumerate(rows):
            row_off = y * w
            out.append([
                (0, 0, 0, 0) if (px[3] == 0 or keyed[row_off + x]) else px
                for x, px in enumerate(row)
            ])

    # Despill ONLY pixels within 1-2 px of a keyed pixel; never touch unkeyed images.
    pixels_despilled = 0
    if despill and pixels_keyed > 0 and (is_magenta_key or is_green_key or is_blue_key):
        for y in range(h):
            out_row = out[y]
            y_lo = max(0, y - 2)
            y_hi = min(h - 1, y + 2)
            for x in range(w):
                r, g, b, a = out_row[x]
                if a == 0:
                    continue
                if is_magenta_key:
                    spill = min(r, b) - g
                elif is_green_key:
                    spill = g - max(r, b)
                else:
                    spill = b - max(r, g)
                if spill <= 0:
                    continue

                touches_keyed = False
                x_lo = max(0, x - 2)
                x_hi = min(w - 1, x + 2)
                for ny in range(y_lo, y_hi + 1):
                    noff = ny * w
                    for nx in range(x_lo, x_hi + 1):
                        if keyed[noff + nx]:
                            touches_keyed = True
                            break
                    if touches_keyed:
                        break

                if touches_keyed:
                    if is_magenta_key:
                        out_row[x] = (max(0, r - spill), g, max(0, b - spill), a)
                    elif is_green_key:
                        out_row[x] = (r, max(0, g - spill), b, a)
                    else:
                        out_row[x] = (r, g, max(0, b - spill), a)
                    pixels_despilled += 1

    return out, {
        "enabled": True,
        "mode": mode,
        "key": format_hex_rgb(key_rgb),
        "sampled_key": format_hex_rgb(sampled_rgb),
        "tolerance": tolerance,
        "despill": despill,
        "pixels_keyed": pixels_keyed,
        "pixels_despilled": pixels_despilled,
        "keyed_ratio": round(pixels_keyed / (w * h), 4),
    }


def flip_rows_horizontal(rows):
    """Horizontally mirror RGBA rows."""
    return [list(reversed(row)) for row in rows]


def opaque_bbox(rows) -> tuple[int, int, int, int] | None:
    """Return inclusive (min_x, min_y, max_x, max_y) of pixels with alpha > 0, or None."""
    h = len(rows)
    w = len(rows[0]) if h else 0
    min_x, min_y = w, h
    max_x, max_y = -1, -1
    for y, row in enumerate(rows):
        for x, px in enumerate(row):
            if px[3] > 0:
                if x < min_x:
                    min_x = x
                if x > max_x:
                    max_x = x
                if y < min_y:
                    min_y = y
                if y > max_y:
                    max_y = y
    if max_x < min_x:
        return None
    return (min_x, min_y, max_x, max_y)


def downscale_nearest(w: int, h: int, rows, target_w: int, target_h: int):
    """Resample RGBA rows to (target_w, target_h) with nearest-neighbour sampling."""
    if w == target_w and h == target_h:
        return [list(row) for row in rows]
    out = []
    for ty in range(target_h):
        sy = min(h - 1, int((ty + 0.5) * h / target_h))
        src_row = rows[sy]
        out.append([
            src_row[min(w - 1, int((tx + 0.5) * w / target_w))]
            for tx in range(target_w)
        ])
    return out


def _axis_spans(src_len: int, dst_len: int) -> list[list[tuple[int, float]]]:
    spans = []
    scale = src_len / dst_len
    for di in range(dst_len):
        s0 = di * scale
        s1 = (di + 1) * scale
        start = max(0, int(math.floor(s0)))
        end = min(src_len - 1, int(math.ceil(s1)) - 1)
        if end < start:
            end = min(src_len - 1, start)
        span = []
        for si in range(start, end + 1):
            ov = min(s1, float(si + 1)) - max(s0, float(si))
            if ov > 1e-12:
                span.append((si, ov))
        if not span:
            span.append((min(src_len - 1, start), 1.0))
        spans.append(span)
    return spans


def downscale_area(w: int, h: int, rows, target_w: int, target_h: int):
    """Resample RGBA rows to (target_w, target_h) using alpha-weighted area averaging.

    Transparent pixels (alpha == 0) reduce output alpha coverage without bleeding
    their RGB values into neighbouring opaque pixels.
    """
    if w == target_w and h == target_h:
        return [list(row) for row in rows]

    x_spans = _axis_spans(w, target_w)
    y_spans = _axis_spans(h, target_h)

    out = []
    for ty in range(target_h):
        ys = y_spans[ty]
        out_row = []
        for tx in range(target_w):
            xs = x_spans[tx]
            total_area = 0.0
            alpha_sum = 0.0
            rgb_weight = 0.0
            r_sum = 0.0
            g_sum = 0.0
            b_sum = 0.0
            for sy, wy in ys:
                src_row = rows[sy]
                for sx, wx in xs:
                    area = wx * wy
                    r, g, b, a = src_row[sx]
                    total_area += area
                    alpha_sum += area * a
                    if a > 0:
                        wa = area * a
                        rgb_weight += wa
                        r_sum += wa * r
                        g_sum += wa * g
                        b_sum += wa * b
            out_a = max(0, min(255, int(round(alpha_sum / total_area)))) if total_area > 0.0 else 0
            if rgb_weight > 0.0 and out_a > 0:
                out_row.append((
                    max(0, min(255, int(round(r_sum / rgb_weight)))),
                    max(0, min(255, int(round(g_sum / rgb_weight)))),
                    max(0, min(255, int(round(b_sum / rgb_weight)))),
                    out_a,
                ))
            else:
                out_row.append((0, 0, 0, 0))
        out.append(out_row)
    return out


def contrast_boost_rows(rows, strength: float = DEFAULT_CONTRAST_BOOST):
    """Apply a mild 3x3 unsharp / local-contrast lift over opaque pixels only."""
    if strength <= 0.0:
        return [list(row) for row in rows]
    h = len(rows)
    w = len(rows[0]) if h else 0
    if w == 0 or h == 0:
        return [list(row) for row in rows]

    out = []
    for y in range(h):
        y0 = max(0, y - 1)
        y1 = min(h - 1, y + 1)
        src_row = rows[y]
        out_row = []
        for x in range(w):
            r, g, b, a = src_row[x]
            if a == 0:
                out_row.append((0, 0, 0, 0))
                continue
            x0 = max(0, x - 1)
            x1 = min(w - 1, x + 1)
            sr = sg = sb = cnt = 0
            for ny in range(y0, y1 + 1):
                nrow = rows[ny]
                for nx in range(x0, x1 + 1):
                    nr, ng, nb, na = nrow[nx]
                    if na > 0:
                        sr += nr
                        sg += ng
                        sb += nb
                        cnt += 1
            if cnt <= 1:
                out_row.append((r, g, b, a))
                continue
            mr = sr / cnt
            mg = sg / cnt
            mb = sb / cnt
            out_row.append((
                max(0, min(255, int(round(r + strength * (r - mr))))),
                max(0, min(255, int(round(g + strength * (g - mg))))),
                max(0, min(255, int(round(b + strength * (b - mb))))),
                a,
            ))
        out.append(out_row)
    return out


def _nearest_in_hexes(checker: pc.Checker, rgb: tuple[int, int, int], allowed_hexes: set[str]) -> dict:
    """Nearest palette colour by OKLab distance restricted to `allowed_hexes`."""
    lab = pc.oklab(rgb)
    best = min(
        allowed_hexes,
        key=lambda h: sum((a - b) ** 2 for a, b in zip(lab, checker.lab[h])),
    )
    dist = math.sqrt(sum((a - b) ** 2 for a, b in zip(lab, checker.lab[best])))
    c = checker.by_hex[best]
    return {
        "hex": best,
        "name": c["name"],
        "index": c["index"],
        "mode": c["mode"],
        "delta_oklab": round(dist, 4),
    }


def downscale_dominant(
    w: int,
    h: int,
    rows,
    target_w: int,
    target_h: int,
    checker: pc.Checker,
    *,
    palette_mode: str | None = None,
    respect_mode: bool = True,
    max_delta: float | None = None,
    allowed_hexes: set[str] | None = None,
):
    """Resample RGBA rows by palette-snapping opaque source pixels first, then picking
    the most frequent palette colour per cell, tie-breaking toward higher local contrast
    against neighbouring cells so bright highlights and dark accents survive.
    """
    modes = (
        pc.ALLOWED_MODES.get(palette_mode, {"core"})
        if (respect_mode and palette_mode is not None)
        else None
    )
    snap_cache: dict[tuple[int, int, int], tuple[int, int, int]] = {}

    def snap_rgb(r: int, g: int, b: int) -> tuple[int, int, int]:
        rgb = (r, g, b)
        cached = snap_cache.get(rgb)
        if cached is not None:
            return cached
        hx = "#%02X%02X%02X" % rgb
        if allowed_hexes is not None:
            if hx in allowed_hexes:
                snap_cache[rgb] = rgb
                return rgb
            nearest = _nearest_in_hexes(checker, rgb, allowed_hexes)
        else:
            if hx in checker.by_hex and (modes is None or checker.by_hex[hx]["mode"] in modes):
                snap_cache[rgb] = rgb
                return rgb
            nearest = checker.nearest(rgb, modes)
        if max_delta is not None and nearest["delta_oklab"] > max_delta:
            snap_cache[rgb] = rgb
        else:
            snap_cache[rgb] = pc.hex_to_rgb(nearest["hex"])
        return snap_cache[rgb]

    x_spans = _axis_spans(w, target_w)
    y_spans = _axis_spans(h, target_h)

    # Pass 1: per-cell weighted palette histogram + alpha coverage.
    cell_alpha = [[0] * target_w for _ in range(target_h)]
    cell_primary: list[list[tuple[int, int, int] | None]] = [[None] * target_w for _ in range(target_h)]
    cell_ties: list[list[list[tuple[tuple[int, int, int], float]]]] = [[[] for _ in range(target_w)] for _ in range(target_h)]

    for ty in range(target_h):
        ys = y_spans[ty]
        for tx in range(target_w):
            xs = x_spans[tx]
            total_area = 0.0
            alpha_sum = 0.0
            counts: dict[tuple[int, int, int], float] = {}
            for sy, wy in ys:
                src_row = rows[sy]
                for sx, wx in xs:
                    area = wx * wy
                    r, g, b, a = src_row[sx]
                    total_area += area
                    alpha_sum += area * a
                    if a > 0:
                        srgb = snap_rgb(r, g, b)
                        counts[srgb] = counts.get(srgb, 0.0) + area * a
            out_a = max(0, min(255, int(round(alpha_sum / total_area)))) if total_area > 0.0 else 0
            if not counts or out_a == 0:
                continue
            cell_alpha[ty][tx] = out_a
            top_w = max(counts.values())
            # Exact or near-tie (within 5% of top weight) eligible for contrast tie-break.
            tied = [(rgb, wt) for rgb, wt in counts.items() if wt >= top_w * 0.95 - 1e-9]
            tied.sort(key=lambda item: (-item[1], item[0]))
            cell_primary[ty][tx] = tied[0][0]
            cell_ties[ty][tx] = tied

    # Pass 2: tie-break toward higher local OKLab lightness contrast vs neighbouring cells.
    light_cache: dict[tuple[int, int, int], float] = {}

    def oklab_l(rgb: tuple[int, int, int]) -> float:
        val = light_cache.get(rgb)
        if val is None:
            val = pc.oklab(rgb)[0]
            light_cache[rgb] = val
        return val

    out = []
    for ty in range(target_h):
        out_row = []
        for tx in range(target_w):
            out_a = cell_alpha[ty][tx]
            if out_a == 0:
                out_row.append((0, 0, 0, 0))
                continue
            tied = cell_ties[ty][tx]
            if len(tied) == 1:
                rgb = tied[0][0]
            else:
                nbr_ls = []
                for ny in range(max(0, ty - 1), min(target_h, ty + 2)):
                    for nx in range(max(0, tx - 1), min(target_w, tx + 2)):
                        if nx == tx and ny == ty:
                            continue
                        nrgb = cell_primary[ny][nx]
                        if nrgb is not None:
                            nbr_ls.append(oklab_l(nrgb))
                mean_l = sum(nbr_ls) / len(nbr_ls) if nbr_ls else 0.5
                rgb = max(
                    tied,
                    key=lambda item: (
                        round(abs(oklab_l(item[0]) - mean_l), 6),
                        item[1],
                        abs(oklab_l(item[0]) - 0.5),
                        item[0],
                    ),
                )[0]
            out_row.append((rgb[0], rgb[1], rgb[2], out_a))
        out.append(out_row)
    return out


def fit_content_to_canvas(
    rows,
    target_w: int,
    target_h: int,
    *,
    diamond_mask: bool = False,
    margin: tuple[int, int, int, int] = DEFAULT_MARGIN,
    downscale_fn=None,
) -> tuple[list, dict]:
    """Crop to opaque bounding box and fit into (target_w, target_h).

    For floor tiles (`diamond_mask=True`), fills the full tile canvas before masking.
    For character/object shots (`diamond_mask=False`), preserves aspect ratio inside
    the configured margin (top, right, bottom, left), bottom-anchored and horizontally
    centred.
    """
    resample = downscale_fn or downscale_area
    bbox = opaque_bbox(rows)
    if bbox is None:
        empty = [[(0, 0, 0, 0) for _ in range(target_w)] for _ in range(target_h)]
        return empty, {"bbox": None, "fitted_size": [0, 0], "offset": [0, 0]}

    min_x, min_y, max_x, max_y = bbox
    cropped = [row[min_x:max_x + 1] for row in rows[min_y:max_y + 1]]
    crop_w = max_x - min_x + 1
    crop_h = max_y - min_y + 1

    if diamond_mask:
        fitted = resample(crop_w, crop_h, cropped, target_w, target_h)
        return fitted, {
            "bbox": [min_x, min_y, max_x, max_y],
            "fitted_size": [target_w, target_h],
            "offset": [0, 0],
        }

    top, right, bottom, left = margin
    if left + right >= target_w:
        left = right = 0
    if top + bottom >= target_h:
        top = bottom = 0
    avail_w = target_w - left - right
    avail_h = target_h - top - bottom

    scale = min(avail_w / crop_w, avail_h / crop_h)
    fit_w = max(1, min(avail_w, int(round(crop_w * scale))))
    fit_h = max(1, min(avail_h, int(round(crop_h * scale))))

    fitted = resample(crop_w, crop_h, cropped, fit_w, fit_h)
    offset_x = left + (avail_w - fit_w) // 2
    offset_y = target_h - bottom - fit_h

    canvas = [[(0, 0, 0, 0) for _ in range(target_w)] for _ in range(target_h)]
    for y in range(fit_h):
        dst_row = canvas[offset_y + y]
        src_row = fitted[y]
        dst_row[offset_x:offset_x + fit_w] = src_row

    return canvas, {
        "bbox": [min_x, min_y, max_x, max_y],
        "fitted_size": [fit_w, fit_h],
        "offset": [offset_x, offset_y],
        "margin": [top, right, bottom, left],
    }


def quantise_alpha(rows, threshold: int = 128):
    """Drop semi-transparent alpha to binary 0 / 255 (no anti-aliased edges)."""
    out = []
    for row in rows:
        out.append([
            (0, 0, 0, 0) if a < threshold else (r, g, b, 255)
            for (r, g, b, a) in row
        ])
    return out


def apply_diamond_mask(rows):
    """Clip pixels outside the standard 2:1 isometric floor diamond to transparent.

    Uses exact pixel-centre containment `|2x + 1 - w|*h + |2y + 1 - h|*w <= w*h`.
    For a 32x16 tile this yields 2 px north/south tips (x=15..16 on rows 0 and 15),
    growing by 4 px per row (widths 2, 6, 10, 14, 18, 22, 26, 30) and matching
    Bevy's `render::town::block_image` so adjacent tiles mesh seamlessly.
    """
    h = len(rows)
    w = len(rows[0]) if h else 0
    if w == 0 or h == 0:
        return rows
    limit = w * h
    out = []
    for y, row in enumerate(rows):
        y_term = abs(2 * y + 1 - h) * w
        new_row = []
        for x, px in enumerate(row):
            if abs(2 * x + 1 - w) * h + y_term <= limit:
                new_row.append(px)
            else:
                new_row.append((0, 0, 0, 0))
        out.append(new_row)
    return out


def snap_rows_to_palette(
    checker: pc.Checker,
    rows,
    *,
    palette_mode: str | None = None,
    respect_mode: bool = True,
    max_delta: float | None = None,
    allowed_hexes: set[str] | None = None,
) -> tuple[list, dict]:
    """Snap every opaque pixel to its nearest OKLab palette colour."""
    modes = pc.ALLOWED_MODES.get(palette_mode, {"core"}) if (respect_mode and palette_mode is not None) else None
    swap_cache: dict[tuple[int, int, int], tuple[int, int, int]] = {}
    pixels_changed = 0
    unfixed_pixels = 0
    max_delta_seen = 0.0

    new_rows = []
    for row in rows:
        out_row = []
        for r, g, b, a in row:
            if a == 0:
                out_row.append((0, 0, 0, 0))
                continue
            hx = "#%02X%02X%02X" % (r, g, b)
            if allowed_hexes is not None:
                in_palette = hx in allowed_hexes
            else:
                in_palette = hx in checker.by_hex and (
                    modes is None or checker.by_hex[hx]["mode"] in modes
                )
            if in_palette:
                out_row.append((r, g, b, a))
                continue
            rgb = (r, g, b)
            if rgb not in swap_cache:
                nearest = (
                    _nearest_in_hexes(checker, rgb, allowed_hexes)
                    if allowed_hexes is not None
                    else checker.nearest(rgb, modes)
                )
                if nearest["delta_oklab"] > max_delta_seen:
                    max_delta_seen = nearest["delta_oklab"]
                if max_delta is not None and nearest["delta_oklab"] > max_delta:
                    swap_cache[rgb] = rgb
                else:
                    swap_cache[rgb] = pc.hex_to_rgb(nearest["hex"])
            snapped = swap_cache[rgb]
            if snapped == rgb:
                unfixed_pixels += 1
            else:
                pixels_changed += 1
            out_row.append((snapped[0], snapped[1], snapped[2], a))
        new_rows.append(out_row)

    stats = {
        "pixels_changed": pixels_changed,
        "unfixed_pixels": unfixed_pixels,
        "max_delta_oklab": round(max_delta_seen, 4),
    }
    return new_rows, stats


def darkest_core_rgb(checker: pc.Checker) -> tuple[int, int, int]:
    """Return the RGB of the darkest core palette swatch (lowest OKLab lightness)."""
    core_hexes = [h for h, c in checker.by_hex.items() if c.get("mode") == "core"]
    pool = core_hexes or list(checker.by_hex.keys())
    darkest_hex = min(pool, key=lambda h: (checker.lab[h][0], h))
    return pc.hex_to_rgb(darkest_hex)


def apply_outline(
    rows,
    checker: pc.Checker,
    *,
    mode: str = "full",
    lightness_threshold: float = DEFAULT_OUTLINE_THRESHOLD,
) -> tuple[list, dict]:
    """Draw a 1 px outline in the darkest core palette colour on transparent pixels
    4-adjacent to the opaque silhouette, strictly inside the canvas.

    In `selective` mode, only outlines transparent pixels touching an opaque edge pixel
    whose OKLab lightness is >= `lightness_threshold`.
    """
    mode = parse_outline_mode(mode, default="off")
    h = len(rows)
    w = len(rows[0]) if h else 0
    if mode == "off" or w == 0 or h == 0:
        return [list(row) for row in rows], {"mode": mode, "pixels_added": 0}

    outline_rgb = darkest_core_rgb(checker)
    outline_px = (outline_rgb[0], outline_rgb[1], outline_rgb[2], 255)
    light_cache: dict[tuple[int, int, int], float] = {}

    def oklab_l(rgb: tuple[int, int, int]) -> float:
        val = light_cache.get(rgb)
        if val is None:
            val = pc.oklab(rgb)[0]
            light_cache[rgb] = val
        return val

    out = [list(row) for row in rows]
    added = 0
    for y in range(h):
        for x in range(w):
            if rows[y][x][3] > 0:
                continue
            nbrs = []
            if x > 0 and rows[y][x - 1][3] > 0:
                nbrs.append(rows[y][x - 1][:3])
            if x + 1 < w and rows[y][x + 1][3] > 0:
                nbrs.append(rows[y][x + 1][:3])
            if y > 0 and rows[y - 1][x][3] > 0:
                nbrs.append(rows[y - 1][x][:3])
            if y + 1 < h and rows[y + 1][x][3] > 0:
                nbrs.append(rows[y + 1][x][:3])
            if not nbrs:
                continue
            if mode == "selective" and not any(oklab_l(rgb) >= lightness_threshold for rgb in nbrs):
                continue
            out[y][x] = outline_px
            added += 1

    return out, {
        "mode": mode,
        "colour": format_hex_rgb(outline_rgb),
        "threshold": lightness_threshold if mode == "selective" else None,
        "pixels_added": added,
    }


def snap_rows_dithered(
    checker: pc.Checker,
    rows,
    *,
    palette_mode: str | None = None,
    respect_mode: bool = True,
    max_delta: float | None = None,
    allowed_hexes: set[str] | None = None,
) -> tuple[list, dict]:
    """Snap opaque pixels using Bayer 4x4 ordered dithering restricted to the 2-4
    nearest palette colours of the tile's dominant hue ramp.
    """
    modes = (
        pc.ALLOWED_MODES.get(palette_mode, {"core"})
        if (respect_mode and palette_mode is not None)
        else None
    )
    if allowed_hexes is not None:
        pool_hexes = sorted(allowed_hexes)
    else:
        pool_hexes = [
            h for h in checker.by_hex
            if modes is None or checker.by_hex[h]["mode"] in modes
        ]
    if not pool_hexes:
        return snap_rows_to_palette(
            checker,
            rows,
            palette_mode=palette_mode,
            respect_mode=respect_mode,
            max_delta=max_delta,
            allowed_hexes=allowed_hexes,
        )

    opaque_rgbs = [px[:3] for row in rows for px in row if px[3] > 0]
    if not opaque_rgbs:
        return [list(row) for row in rows], {
            "mode": "dither",
            "ramp": None,
            "subset": [],
            "pixels_changed": 0,
            "unfixed_pixels": 0,
            "max_delta_oklab": 0.0,
        }

    # Find dominant ramp and mean OKLab across opaque pixels.
    ramp_counts: dict[str, int] = {}
    sum_l = sum_a = sum_b = 0.0
    pool_set = set(pool_hexes)
    for rgb in opaque_rgbs:
        nearest = (
            _nearest_in_hexes(checker, rgb, pool_set)
            if allowed_hexes is not None
            else checker.nearest(rgb, modes)
        )
        ramp_name = checker.by_hex[nearest["hex"]].get("ramp", "")
        ramp_counts[ramp_name] = ramp_counts.get(ramp_name, 0) + 1
        lab = pc.oklab(rgb)
        sum_l += lab[0]
        sum_a += lab[1]
        sum_b += lab[2]

    n_op = len(opaque_rgbs)
    mean_lab = (sum_l / n_op, sum_a / n_op, sum_b / n_op)
    dom_ramp = max(ramp_counts.items(), key=lambda kv: (kv[1], kv[0]))[0]

    def lab_dist_sq(l1, l2) -> float:
        return (l1[0] - l2[0]) ** 2 + (l1[1] - l2[1]) ** 2 + (l1[2] - l2[2]) ** 2

    ramp_hexes = [h for h in pool_hexes if checker.by_hex[h].get("ramp", "") == dom_ramp]
    ramp_hexes.sort(key=lambda h: lab_dist_sq(checker.lab[h], mean_lab))
    subset = ramp_hexes[:4]
    if len(subset) < 2:
        extras = [h for h in pool_hexes if h not in subset]
        extras.sort(key=lambda h: lab_dist_sq(checker.lab[h], mean_lab))
        subset.extend(extras[: max(0, 2 - len(subset))])
    subset.sort(key=lambda h: checker.lab[h][0])

    subset_labs = [(h, checker.lab[h], pc.hex_to_rgb(h)) for h in subset]
    l_span = subset_labs[-1][1][0] - subset_labs[0][1][0] if len(subset_labs) > 1 else 0.08
    step_l = max(0.04, min(0.14, l_span / max(1, len(subset_labs) - 1)))

    pixels_changed = 0
    unfixed_pixels = 0
    max_delta_seen = 0.0
    new_rows = []
    for y, row in enumerate(rows):
        bayer_row = BAYER_4X4[y & 3]
        out_row = []
        for x, (r, g, b, a) in enumerate(row):
            if a == 0:
                out_row.append((0, 0, 0, 0))
                continue
            lab = pc.oklab((r, g, b))
            t = (bayer_row[x & 3] + 0.5) / 16.0 - 0.5
            target_lab = (lab[0] + t * step_l, lab[1], lab[2])
            best_h, best_lab, best_rgb = min(
                subset_labs, key=lambda item: lab_dist_sq(target_lab, item[1])
            )
            true_delta = math.sqrt(lab_dist_sq(lab, best_lab))
            if true_delta > max_delta_seen:
                max_delta_seen = true_delta
            if max_delta is not None and true_delta > max_delta:
                unfixed_pixels += 1
                out_row.append((r, g, b, a))
            else:
                if best_rgb != (r, g, b):
                    pixels_changed += 1
                out_row.append((best_rgb[0], best_rgb[1], best_rgb[2], a))
        new_rows.append(out_row)

    return new_rows, {
        "mode": "dither",
        "ramp": dom_ramp,
        "subset": subset,
        "pixels_changed": pixels_changed,
        "unfixed_pixels": unfixed_pixels,
        "max_delta_oklab": round(max_delta_seen, 4),
    }


def has_semi_transparent_pixels(rows) -> bool:
    return any(0 < px[3] < 255 for row in rows for px in row)


def postprocess_image(
    raw_path: Path,
    review_dir: Path,
    stem: str,
    checker: pc.Checker,
    *,
    canvas: tuple[int, int],
    palette_mode: str | None = None,
    alpha_threshold: int = 128,
    diamond_mask: bool = False,
    respect_mode: bool = True,
    max_delta: float | None = None,
    strict_mode: bool = False,
    chroma_key=DEFAULT_CHROMA_KEY,
    chroma_key_mode: str = DEFAULT_CHROMA_KEY_MODE,
    chroma_key_tolerance: float = DEFAULT_CHROMA_KEY_TOLERANCE,
    chroma_key_despill: bool = True,
    content_fit: bool = True,
    margin: tuple[int, int, int, int] = DEFAULT_MARGIN,
    downscale_mode: str | None = None,
    contrast_boost: float | bool | None = None,
    outline: str | bool | None = None,
    outline_threshold: float = DEFAULT_OUTLINE_THRESHOLD,
    tile_texture: str | None = None,
    ramp=None,
    category: str | None = None,
    reference_sizes=None,
    allow_non_char_refs: bool = False,
    min_tile_colours: int = DEFAULT_MIN_TILE_COLOURS,
    off_ramp_warn_share: float = DEFAULT_OFF_RAMP_WARN_SHARE,
) -> dict:
    """Chroma-key, contrast-boost, content-fit, downscale, quantise alpha, outline, palette-snap, and check."""
    is_char_preview = (category == "char" and not diamond_mask and max(canvas) <= 32)
    entry: dict = {
        "stem": stem,
        "category": category,
        "raw_file": str(raw_path),
        "review_file": None,
        "reference_files": [],
        "target_canvas": list(canvas),
        "palette_mode": palette_mode,
        "role": "preview" if is_char_preview else "candidate",
        "preview": is_char_preview,
        "status": "fail",
        "reasons": [],
        "warnings": [],
    }
    try:
        src_w, src_h, rows = decode_image_file(raw_path)
    except (pc.PNGError, OSError) as exc:
        entry["status"] = "error"
        entry["reasons"].append(str(exc))
        return entry

    entry["source_size"] = [src_w, src_h]
    target_w, target_h = canvas

    eff_downscale = downscale_mode or "dominant"
    if eff_downscale not in SUPPORTED_DOWNSCALE_MODES:
        raise ArtGenError(
            f"unsupported downscale_mode {eff_downscale!r}; choose from {sorted(SUPPORTED_DOWNSCALE_MODES)}"
        )
    eff_contrast = parse_contrast_boost(
        contrast_boost, default=0.0 if diamond_mask else DEFAULT_CONTRAST_BOOST
    )
    outline_default = default_outline_for_canvas(canvas, diamond_mask=diamond_mask)
    eff_outline = parse_outline_mode(outline, default=outline_default)
    eff_tile_texture = tile_texture or "flat"
    if eff_tile_texture not in SUPPORTED_TILE_TEXTURES:
        raise ArtGenError(
            f"unsupported tile_texture {eff_tile_texture!r}; choose from {sorted(SUPPORTED_TILE_TEXTURES)}"
        )
    ramp_list = parse_ramp_list(ramp)
    allowed_hexes, matched_ramps = resolve_ramp_hexes(
        checker,
        ramp_list,
        palette_mode=palette_mode,
        respect_mode=respect_mode,
    )
    if ramp_list:
        entry["ramp"] = matched_ramps

    is_char_shot = (category == "char" and not diamond_mask)
    parsed_refs = parse_reference_sizes(reference_sizes)
    if is_char_shot:
        eff_ref_sizes = (
            parsed_refs if parsed_refs is not None else list(DEFAULT_CHARACTER_REFERENCE_SIZES)
        )
    elif allow_non_char_refs and parsed_refs:
        eff_ref_sizes = parsed_refs
    else:
        eff_ref_sizes = []

    key_rgb = parse_chroma_key(chroma_key)
    rows, key_stats = chroma_key_rows(
        rows,
        key_rgb,
        tolerance=chroma_key_tolerance,
        despill=chroma_key_despill,
        mode=chroma_key_mode,
    )
    entry["chroma_key"] = key_stats
    if key_stats["enabled"]:
        min_ratio = MIN_TILE_KEYED_RATIO if diamond_mask else MIN_SPRITE_KEYED_RATIO
        if key_stats["keyed_ratio"] < min_ratio:
            pct = key_stats["keyed_ratio"] * 100.0
            thresh_pct = int(round(min_ratio * 100))
            kind = "floor tile" if diamond_mask else "sprite"
            entry["warnings"].append(
                f"chroma key removed only {pct:.1f}% of pixels (< {thresh_pct}% for {kind}); "
                "background may not have been keyed"
            )

    if eff_contrast > 0.0:
        rows = contrast_boost_rows(rows, strength=eff_contrast)
    entry["contrast_boost"] = eff_contrast
    entry["downscale_mode"] = eff_downscale

    # Keep keyed (and contrast-boosted) source rows for optional reference outputs.
    keyed_source_rows = rows
    parsed_margin = parse_margin(margin)

    if eff_downscale == "dominant":
        def resample_fn(sw, sh, srows, tw, th):
            return downscale_dominant(
                sw,
                sh,
                srows,
                tw,
                th,
                checker,
                palette_mode=palette_mode,
                respect_mode=respect_mode,
                max_delta=max_delta,
                allowed_hexes=allowed_hexes,
            )
    else:
        resample_fn = downscale_area

    if content_fit:
        rows, fit_stats = fit_content_to_canvas(
            rows,
            target_w,
            target_h,
            diamond_mask=diamond_mask,
            margin=parsed_margin,
            downscale_fn=resample_fn,
        )
        entry["content_fit"] = fit_stats
    else:
        rows = resample_fn(src_w, src_h, rows, target_w, target_h)

    rows = quantise_alpha(rows, threshold=alpha_threshold)
    if diamond_mask:
        rows = apply_diamond_mask(rows)

    # Off-ramp share check on pre-snap pixels: measure share of opaque pixels whose
    # unconstrained nearest colour falls outside declared ramp(s) + core darks.
    if allowed_hexes is not None and matched_ramps:
        if eff_downscale == "dominant":
            if content_fit:
                probe_rows, _ = fit_content_to_canvas(
                    keyed_source_rows,
                    target_w,
                    target_h,
                    diamond_mask=diamond_mask,
                    margin=parsed_margin,
                    downscale_fn=downscale_area,
                )
            else:
                probe_rows = downscale_area(src_w, src_h, keyed_source_rows, target_w, target_h)
            probe_rows = quantise_alpha(probe_rows, threshold=alpha_threshold)
            if diamond_mask:
                probe_rows = apply_diamond_mask(probe_rows)
        else:
            probe_rows = rows

        unconstrained_modes = (
            pc.ALLOWED_MODES.get(palette_mode, {"core"})
            if (respect_mode and palette_mode is not None)
            else None
        )
        off_counts: dict[str, int] = {}
        total_op = 0
        for row in probe_rows:
            for r, g, b, a in row:
                if a == 0:
                    continue
                total_op += 1
                nearest = checker.nearest((r, g, b), unconstrained_modes)
                nhx = nearest["hex"]
                if nhx not in allowed_hexes:
                    off_counts[nhx] = off_counts.get(nhx, 0) + 1
        off_total = sum(off_counts.values())
        off_share = (off_total / total_op) if total_op > 0 else 0.0
        sorted_off = sorted(off_counts.items(), key=lambda kv: (-kv[1], kv[0]))
        entry["off_ramp"] = {
            "share": round(off_share, 4),
            "off_pixels": off_total,
            "total_pixels": total_op,
            "colours": [
                {
                    "hex": hx,
                    "name": checker.by_hex[hx].get("name", ""),
                    "ramp": checker.by_hex[hx].get("ramp", ""),
                    "count": cnt,
                }
                for hx, cnt in sorted_off
            ],
        }
        if total_op > 0 and off_share > off_ramp_warn_share:
            listed = ", ".join(
                f"{hx} {checker.by_hex[hx].get('name', '')} ({checker.by_hex[hx].get('ramp', '')}) x{cnt}"
                for hx, cnt in sorted_off[:6]
            )
            if len(sorted_off) > 6:
                listed += f", +{len(sorted_off) - 6} more"
            entry["warnings"].append(
                f"{off_share * 100:.1f}% of opaque pixels ({off_total}/{total_op}, "
                f"> {off_ramp_warn_share * 100:.0f}%) fell outside declared ramp(s) "
                f"{', '.join(matched_ramps)}: {listed}; constrained to declared ramp"
            )

    if diamond_mask and eff_tile_texture == "dither":
        rows, snap_stats = snap_rows_dithered(
            checker,
            rows,
            palette_mode=palette_mode,
            respect_mode=respect_mode,
            max_delta=max_delta,
            allowed_hexes=allowed_hexes,
        )
    else:
        rows, snap_stats = snap_rows_to_palette(
            checker,
            rows,
            palette_mode=palette_mode,
            respect_mode=respect_mode,
            max_delta=max_delta,
            allowed_hexes=allowed_hexes,
        )
    entry["snap"] = snap_stats

    # Guard dominant downscale on floor tiles: if it reduces to < min_tile_colours,
    # fall back to area downscale and note it in the report (keeping low-colour warnings).
    if diamond_mask and eff_downscale == "dominant" and min_tile_colours > 0:
        dom_distinct = len({px[:3] for row in rows for px in row if px[3] > 0})
        if dom_distinct < min_tile_colours:
            if content_fit:
                area_rows, _ = fit_content_to_canvas(
                    keyed_source_rows,
                    target_w,
                    target_h,
                    diamond_mask=diamond_mask,
                    margin=parsed_margin,
                    downscale_fn=downscale_area,
                )
            else:
                area_rows = downscale_area(src_w, src_h, keyed_source_rows, target_w, target_h)
            area_rows = quantise_alpha(area_rows, threshold=alpha_threshold)
            area_rows = apply_diamond_mask(area_rows)
            if eff_tile_texture == "dither":
                area_rows, snap_stats = snap_rows_dithered(
                    checker,
                    area_rows,
                    palette_mode=palette_mode,
                    respect_mode=respect_mode,
                    max_delta=max_delta,
                    allowed_hexes=allowed_hexes,
                )
            else:
                area_rows, snap_stats = snap_rows_to_palette(
                    checker,
                    area_rows,
                    palette_mode=palette_mode,
                    respect_mode=respect_mode,
                    max_delta=max_delta,
                    allowed_hexes=allowed_hexes,
                )
            area_distinct = len({px[:3] for row in area_rows for px in row if px[3] > 0})
            rows = area_rows
            entry["snap"] = snap_stats
            entry["downscale_mode"] = "area"
            entry["downscale_fallback"] = "area"
            entry["warnings"].append(
                f"dominant downscale produced {dom_distinct} distinct colour(s) (< {min_tile_colours}); "
                f"fell back to area ({area_distinct} distinct colour(s))"
            )

    # Low-colour and single-colour dominance warnings for floor tiles.
    if diamond_mask:
        tile_counts: dict[str, int] = {}
        for row in rows:
            for r, g, b, a in row:
                if a > 0:
                    hx = "#%02X%02X%02X" % (r, g, b)
                    tile_counts[hx] = tile_counts.get(hx, 0) + 1
        distinct = len(tile_counts)
        total_tile_px = sum(tile_counts.values())
        if min_tile_colours > 0 and distinct < min_tile_colours:
            entry["warnings"].append(
                f"floor tile uses only {distinct} distinct colour(s) (< {min_tile_colours}); "
                "texture may look flat"
            )
        if total_tile_px > 0:
            top_hx, top_cnt = max(tile_counts.items(), key=lambda kv: (kv[1], kv[0]))
            top_share = top_cnt / total_tile_px
            if top_share > DEFAULT_MAX_SINGLE_COLOUR_SHARE:
                entry["warnings"].append(
                    f"floor tile is {top_share * 100:.0f}% one colour ({top_hx}, > 85%); "
                    "texture may look flat"
                )

    if not diamond_mask and eff_outline != "off":
        rows, outline_stats = apply_outline(
            rows,
            checker,
            mode=eff_outline,
            lightness_threshold=outline_threshold,
        )
        entry["outline"] = outline_stats
    else:
        entry["outline"] = {"mode": eff_outline, "pixels_added": 0}

    # Produce intermediate-size keyed, content-fit, palette-snapped reference PNGs for characters.
    if eff_ref_sizes:
        review_dir.mkdir(parents=True, exist_ok=True)
        for rw, rh in eff_ref_sizes:
            if (rw, rh) == (target_w, target_h):
                continue
            def ref_resample(sw, sh, srows, tw, th):
                return downscale_dominant(
                    sw,
                    sh,
                    srows,
                    tw,
                    th,
                    checker,
                    palette_mode=palette_mode,
                    respect_mode=respect_mode,
                    max_delta=max_delta,
                    allowed_hexes=allowed_hexes,
                )
            ref_rows, _ = fit_content_to_canvas(
                keyed_source_rows,
                rw,
                rh,
                diamond_mask=False,
                margin=parsed_margin,
                downscale_fn=ref_resample,
            )
            ref_rows = quantise_alpha(ref_rows, threshold=alpha_threshold)
            ref_rows, _ = snap_rows_to_palette(
                checker,
                ref_rows,
                palette_mode=palette_mode,
                respect_mode=respect_mode,
                max_delta=max_delta,
                allowed_hexes=allowed_hexes,
            )
            ref_dest = review_dir / f"{stem}_ref_{rw}x{rh}.png"
            ref_staging = review_dir / f".{stem}_ref_{rw}x{rh}.staging.png"
            pc.write_png(ref_staging, rw, rh, ref_rows)
            if checker.check_file(ref_staging)["status"] == "pass":
                ref_staging.replace(ref_dest)
                entry["reference_files"].append(str(ref_dest))
            else:
                ref_staging.unlink(missing_ok=True)

    review_dir.mkdir(parents=True, exist_ok=True)
    staging = review_dir / f".{stem}.staging.png"
    dest = review_dir / f"{stem}.png"
    fmt = pc.write_png(staging, target_w, target_h, rows)
    entry["png_format"] = fmt

    check_res = checker.check_file(staging)
    entry["palette_check"] = check_res

    passed = True
    if check_res["status"] != "pass":
        passed = False
        if check_res.get("error"):
            entry["reasons"].append(check_res["error"])
        else:
            entry["reasons"].append(
                f"{check_res.get('off_palette_pixels', 0)} off-palette pixel(s)"
            )
    if check_res.get("size") != [target_w, target_h]:
        passed = False
        entry["reasons"].append(
            f"canvas mismatch: got {check_res.get('size')}, expected {[target_w, target_h]}"
        )
    if has_semi_transparent_pixels(rows):
        passed = False
        entry["reasons"].append("semi-transparent pixels remain")

    # Mode check: honour the shot's declared palette_mode if strict_mode is enabled.
    if strict_mode and palette_mode is not None:
        allowed = pc.ALLOWED_MODES.get(palette_mode, {"core"})
        used_modes = {
            checker.by_hex["#%02X%02X%02X" % px[:3]]["mode"]
            for row in rows
            for px in row
            if px[3] > 0 and ("#%02X%02X%02X" % px[:3]) in checker.by_hex
        }
        stray = sorted(used_modes - allowed)
        if stray:
            passed = False
            entry["reasons"].append(
                f"mode '{palette_mode}' forbids palette mode(s): {', '.join(stray)}"
            )

    if passed:
        staging.replace(dest)
        entry["status"] = "pass"
        entry["review_file"] = str(dest)
    else:
        staging.unlink(missing_ok=True)
        entry["status"] = "fail"
    return entry


def find_mirror_source_job(mirror_job: dict, jobs: list[dict]) -> dict:
    """Locate the non-mirrored source job in `jobs` referenced by `mirror_job['mirror_of']`."""
    target = mirror_job["mirror_of"]
    sl_id = mirror_job["sl_id"]
    var = mirror_job["variation"]
    has_facing = "facing" in var
    other_axes = {k: v for k, v in var.items() if k != "facing"}
    target_tok = _slug_token(target)
    target_slug = _sanitize_explicit_slug(target)

    for cand in jobs:
        if cand["sl_id"] != sl_id or cand.get("mirror_of"):
            continue
        if has_facing:
            cand_facing = cand["variation"].get("facing", "")
            cand_other = {k: v for k, v in cand["variation"].items() if k != "facing"}
            if _slug_token(cand_facing) == target_tok and cand_other == other_axes:
                return cand
        else:
            if cand["variation_slug"] in (target, target_slug):
                return cand
    raise ArtGenError(
        f"mirror_of={target!r} on {sl_id} ({mirror_job['variation_slug']}) has no matching "
        f"non-mirrored source job in the selected run"
    )


def mirror_processed_image(
    source_review_path: Path | None,
    source_stem: str,
    raw_dir: Path,
    review_dir: Path,
    stem: str,
    checker: pc.Checker,
    job: dict,
    variant_index: int,
    timestamp_iso: str,
) -> tuple[dict, Path]:
    """Produce a horizontally flipped candidate and sidecar from a processed source image."""
    raw_dir.mkdir(parents=True, exist_ok=True)
    sidecar = {
        "schema": "varif-art-gen-sidecar/1",
        "timestamp_utc": timestamp_iso,
        "sl_id": job["sl_id"],
        "shot_name": job["shot_name"],
        "category": job.get("category"),
        "styles": job.get("styles"),
        "variation": job["variation"],
        "variation_slug": job["variation_slug"],
        "variant_index": variant_index,
        "api_call": False,
        "mirrored": True,
        "review_only": True,
        "mirror_of": job["mirror_of"],
        "mirror_source_stem": source_stem,
        "mirror_source_file": source_review_path.name if source_review_path else None,
        "warnings": [MIRROR_WARNING],
        "request_id": None,
        "request_cost": 0.0,
        "cost_share_usd": 0.0,
        "target_canvas": list(job["canvas"]),
        "palette_mode": job["palette_mode"],
        "diamond_mask": job["diamond_mask"],
    }
    sidecar_path = raw_dir / f"{stem}.json"
    sidecar_path.write_text(json.dumps(sidecar, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    entry: dict = {
        "stem": stem,
        "sl_id": job["sl_id"],
        "category": job.get("category"),
        "variation_slug": job["variation_slug"],
        "raw_file": None,
        "review_file": None,
        "sidecar_file": str(sidecar_path),
        "target_canvas": list(job["canvas"]),
        "palette_mode": job["palette_mode"],
        "mirrored": True,
        "review_only": True,
        "mirror_of": job["mirror_of"],
        "mirror_source_stem": source_stem,
        "status": "fail",
        "reasons": [],
        "warnings": [MIRROR_WARNING],
    }
    if source_review_path is None or not source_review_path.is_file():
        entry["reasons"].append(f"mirror source '{source_stem}' did not produce a review image")
        return entry, sidecar_path

    w, h, rows = pc.read_png(source_review_path)
    flipped = flip_rows_horizontal(rows)
    review_dir.mkdir(parents=True, exist_ok=True)
    staging = review_dir / f".{stem}.staging.png"
    dest = review_dir / f"{stem}.png"
    fmt = pc.write_png(staging, w, h, flipped)
    entry["png_format"] = fmt
    check_res = checker.check_file(staging)
    entry["palette_check"] = check_res
    if check_res["status"] == "pass" and check_res.get("size") == list(job["canvas"]):
        staging.replace(dest)
        entry["status"] = "pass"
        entry["review_file"] = str(dest)
    else:
        staging.unlink(missing_ok=True)
        entry["reasons"].append(check_res.get("error") or "mirrored image failed palette check")
    return entry, sidecar_path


# ------------------------------------------------------------------ report --

def write_reports(
    review_dir: Path,
    entries: list[dict],
    palette: dict,
    *,
    timestamp_slug: str | None = None,
    requests: list[dict] | None = None,
) -> tuple[Path, Path]:
    """Write timestamped report-<ts>.json and report-<ts>.md into review_dir."""
    review_dir.mkdir(parents=True, exist_ok=True)
    if timestamp_slug is None:
        timestamp_slug, _ = utc_timestamp()

    base_name = f"report-{timestamp_slug}"
    json_path = review_dir / f"{base_name}.json"
    md_path = review_dir / f"{base_name}.md"
    suffix = 2
    while json_path.exists() or md_path.exists():
        json_path = review_dir / f"{base_name}-{suffix}.json"
        md_path = review_dir / f"{base_name}-{suffix}.md"
        suffix += 1

    n_pass = sum(1 for e in entries if e["status"] == "pass")
    n_fail = sum(1 for e in entries if e["status"] == "fail")
    n_err = sum(1 for e in entries if e["status"] == "error")
    req_list = list(requests or [])
    known_costs = [r["cost_usd"] for r in req_list if r.get("cost_usd") is not None]
    total_cost_usd = round(sum(known_costs), 6)

    summary = {
        "schema": "varif-art-gen-report/1",
        "run_id": timestamp_slug,
        "palette": palette["source"],
        "palette_count": palette["count"],
        "seed_supported": SEED_SUPPORTED,
        "totals": {
            "total": len(entries),
            "pass": n_pass,
            "fail": n_fail,
            "error": n_err,
            "api_requests": len(req_list),
            "total_cost_usd": total_cost_usd,
        },
        "requests": req_list,
        "results": entries,
    }
    json_path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")

    lines = [
        f"# Art generation review report ({timestamp_slug})",
        "",
        f"- Palette: `{palette['source']}` ({palette['count']} colours)",
        f"- Summary: **{n_pass} pass**, **{n_fail} fail**, **{n_err} error** ({len(entries)} total)",
    ]
    if req_list:
        lines.append(
            f"- API requests: **{len(req_list)}** (total cost: **${total_cost_usd:.4f}**)"
        )
    lines.extend([
        "",
        "| Status | Candidate | Canvas | Mode | Colours | Notes |",
        "| --- | --- | --- | --- | --- | --- |",
    ])
    for e in entries:
        tag = e["status"].upper()
        name = Path(e["review_file"]).name if e.get("review_file") else e["stem"]
        w, h = e["target_canvas"]
        mode = e.get("palette_mode") or "core"
        colours = e.get("palette_check", {}).get("colours_used", "-")
        note_parts = list(e.get("reasons", []))
        if e.get("preview"):
            note_parts.append("preview")
        if e.get("reference_files"):
            note_parts.append(f"refs: {len(e['reference_files'])}")
        if e.get("mirrored"):
            note_parts.append(f"mirrored from {e.get('mirror_of')}")
        for warn in e.get("warnings", []):
            note_parts.append(f"warn: {warn}")
        notes = "; ".join(note_parts) or "ok"
        lines.append(f"| {tag} | `{name}` | {w}×{h} | {mode} | {colours} | {notes} |")

    if req_list:
        lines.extend([
            "",
            "## API requests",
            "",
            "| Request | Shot | Variation | Model | Images | Cost (USD) |",
            "| --- | --- | --- | --- | --- | --- |",
        ])
        for r in req_list:
            cost_str = f"${r['cost_usd']:.4f}" if r.get("cost_usd") is not None else "-"
            lines.append(
                f"| `{r['request_id']}` | {r['sl_id']} | `{r['variation_slug'] or 'base'}` "
                f"| `{r['model']}` | {r['n_returned']} | {cost_str} |"
            )

    md_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return json_path, md_path


def save_raw_and_sidecar(
    raw_dir: Path,
    stem: str,
    image_item: dict,
    job: dict,
    variant_index: int,
    timestamp_iso: str,
    endpoint: str,
) -> tuple[Path, Path]:
    """Write raw image bytes and reproducibility sidecar JSON."""
    raw_dir.mkdir(parents=True, exist_ok=True)
    raw_path = raw_dir / f"{stem}{image_item['ext']}"
    raw_path.write_bytes(image_item["bytes"])

    is_char_preview = (job.get("category") == "char" and max(job["canvas"]) <= 32)
    sidecar = {
        "schema": "varif-art-gen-sidecar/1",
        "timestamp_utc": timestamp_iso,
        "sl_id": job["sl_id"],
        "shot_name": job["shot_name"],
        "category": job.get("category"),
        "role": "preview" if is_char_preview else "candidate",
        "preview": is_char_preview,
        "styles": job.get("styles"),
        "variation": job["variation"],
        "variation_slug": job["variation_slug"],
        "variant_index": variant_index,
        "api_call": True,
        "mirrored": False,
        "request_id": image_item.get("request_id"),
        "batch_size": image_item.get("batch_size"),
        "request_cost": image_item.get("request_cost"),
        "cost_share_usd": image_item.get("cost_share_usd"),
        "endpoint": endpoint,
        "model": job["model"],
        "seed": None,
        "seed_supported": SEED_SUPPORTED,
        "prompt": job["prompt"],
        "prompt_parts": job["prompt_parts"],
        "revised_prompt": image_item.get("revised_prompt"),
        "params": {k: v for k, v in image_item["request_payload"].items() if k != "prompt"},
        "target_canvas": list(job["canvas"]),
        "palette_mode": job["palette_mode"],
        "diamond_mask": job["diamond_mask"],
        "chroma_key": job.get("chroma_key"),
        "chroma_key_mode": job.get("chroma_key_mode"),
        "chroma_key_tolerance": job.get("chroma_key_tolerance"),
        "margin": job.get("margin"),
        "downscale_mode": job.get("downscale_mode"),
        "downscale_explicit": bool(job.get("downscale_explicit", False)),
        "contrast_boost": job.get("contrast_boost"),
        "outline": job.get("outline"),
        "outline_threshold": job.get("outline_threshold"),
        "tile_texture": job.get("tile_texture"),
        "ramp": job.get("ramp"),
        "reference_sizes": job.get("reference_sizes"),
        "raw_file": raw_path.name,
        "mime_type": image_item["mime_type"],
    }
    if image_item.get("usage") is not None:
        sidecar["usage"] = image_item["usage"]

    sidecar_path = raw_dir / f"{stem}.json"
    sidecar_path.write_text(json.dumps(sidecar, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return raw_path, sidecar_path


# --------------------------------------------------------------------- CLI --

def _parse_canvas(text: str) -> tuple[int, int]:
    m = re.fullmatch(r"(\d+)[xX×](\d+)", text.strip())
    if not m or int(m.group(1)) <= 0 or int(m.group(2)) <= 0:
        raise argparse.ArgumentTypeError(f"canvas must be WxH positive integers (e.g. 32x32), got {text!r}")
    return int(m.group(1)), int(m.group(2))


def _parse_margin_arg(text: str) -> tuple[int, int, int, int]:
    try:
        return parse_margin(text)
    except ArtGenError as exc:
        raise argparse.ArgumentTypeError(str(exc)) from exc


def cmd_list(args) -> int:
    sheet = load_prompt_sheet(args.sheet)
    jobs = resolve_jobs(
        sheet,
        sl_ids=args.sl,
        variants_override=args.variants,
        variation_filter=args.variation,
    )
    if args.json:
        print(json.dumps(jobs, indent=2))
        return 0
    for i, job in enumerate(jobs, 1):
        w, h = job["canvas"]
        vlabel = job["variation_slug"] or "(base)"
        styles_label = "+".join(job.get("styles") or [])
        mirror_note = f" mirror_of={job['mirror_of']}" if job.get("mirror_of") else ""
        print(
            f"[{i}/{len(jobs)}] {job['sl_id']} {vlabel}  "
            f"canvas={w}x{h} mode={job['palette_mode'] or 'core'} "
            f"styles={styles_label or 'default'} "
            f"aspect={job['aspect_ratio'] or 'auto'} n={job['variants']}{mirror_note}"
        )
        if not job.get("mirror_of"):
            print(f"    {job['prompt']}")
    return 0


def cmd_generate(args, *, opener=None, sleep_fn=time.sleep, now=None) -> int:
    sheet = load_prompt_sheet(args.sheet)
    jobs = resolve_jobs(
        sheet,
        sl_ids=args.sl,
        variants_override=args.variants,
        variation_filter=args.variation,
        model_override=args.model,
        resolution_override=args.resolution,
        quality_override=args.quality,
        response_format_override=args.response_format,
    )
    if not jobs:
        print("No matching jobs found.", file=sys.stderr)
        return 2

    # Validate mirror dependencies up front before making any API calls.
    mirror_source_map: dict[int, int] = {}
    for idx, job in enumerate(jobs):
        if job.get("mirror_of"):
            src_job = find_mirror_source_job(job, jobs)
            mirror_source_map[idx] = jobs.index(src_job)

    ts_slug, ts_iso = utc_timestamp(now)

    if args.dry_run:
        plan = []
        for idx, job in enumerate(jobs):
            is_mirror = bool(job.get("mirror_of"))
            payload = None if is_mirror else build_request_payload(job, n=min(MAX_BATCH_N, job["variants"]))
            planned_stems = [
                build_artifact_stem(
                    job["sl_id"],
                    job["variation_slug"],
                    v,
                    ts_slug,
                    palette_mode=job["palette_mode"],
                )
                for v in range(1, job["variants"] + 1)
            ]
            plan.append({
                "sl_id": job["sl_id"],
                "variation_slug": job["variation_slug"],
                "styles": job.get("styles"),
                "api_call": not is_mirror,
                "mirror_of": job.get("mirror_of"),
                "endpoint": None if is_mirror else args.endpoint,
                "payload": payload,
                "total_variants": job["variants"],
                "seed_supported": SEED_SUPPORTED,
                "raw_dir": str(args.raw_dir),
                "review_dir": str(args.review_dir),
                "planned_stems": planned_stems,
                "target_canvas": list(job["canvas"]),
                "palette_mode": job["palette_mode"],
            })
        if args.json:
            print(json.dumps({"dry_run": True, "requests": plan}, indent=2))
        else:
            api_count = sum(1 for item in plan if item["api_call"])
            mirror_count = len(plan) - api_count
            print(
                f"[dry-run] {api_count} API request group(s), {mirror_count} mirrored group(s) "
                f"-> {args.endpoint} (no API calls made)"
            )
            for item in plan:
                if item["api_call"]:
                    print(
                        f"  {item['sl_id']} ({item['variation_slug'] or 'base'}) "
                        f"n={item['total_variants']} canvas={item['target_canvas'][0]}x{item['target_canvas'][1]} "
                        f"mode={item['palette_mode'] or 'core'}"
                    )
                    print(f"    payload: {json.dumps(item['payload'], ensure_ascii=False)}")
                else:
                    print(
                        f"  {item['sl_id']} ({item['variation_slug'] or 'base'}) "
                        f"[mirror_of={item['mirror_of']}, no API call] n={item['total_variants']}"
                    )
                print(f"    stems:   {', '.join(item['planned_stems'])}")
        return 0

    api_key = os.environ.get("XAI_API_KEY", "").strip()
    if not api_key:
        print(
            "error: XAI_API_KEY is not set. Export XAI_API_KEY in your shell or pass --dry-run.",
            file=sys.stderr,
        )
        return 2

    defaults = sheet.get("defaults", {}) if isinstance(sheet.get("defaults"), dict) else {}
    palette_arg = args.palette or (Path(defaults["palette"]) if defaults.get("palette") else None)
    palette_ver = args.palette_version or defaults.get("palette_version")
    palette = pc.load_palette(pc.resolve_palette_path(palette_arg, palette_ver))
    checker = pc.Checker(palette)

    report_entries: list[dict] = []
    request_records: list[dict] = []
    request_counter = [0]
    # Track processed source outputs by job index -> list of (stem, review_path | None)
    job_outputs: dict[int, list[tuple[str, Path | None]]] = {}

    # Run all non-mirrored jobs first, then mirrored jobs.
    non_mirror_indices = [i for i, j in enumerate(jobs) if not j.get("mirror_of")]
    mirror_indices = [i for i, j in enumerate(jobs) if j.get("mirror_of")]

    for job_idx in non_mirror_indices:
        job = jobs[job_idx]
        images = fetch_job_images(
            job,
            api_key=api_key,
            endpoint=args.endpoint,
            timeout=args.timeout,
            max_retries=args.max_retries,
            base_delay=args.retry_delay,
            opener=opener,
            sleep_fn=sleep_fn,
            request_records=request_records,
            request_counter=request_counter,
        )
        chroma_key = args.chroma_key if args.chroma_key is not None else job["chroma_key"]
        chroma_mode = (
            args.chroma_key_mode
            if args.chroma_key_mode is not None
            else job["chroma_key_mode"]
        )
        chroma_tol = (
            args.chroma_key_tolerance
            if args.chroma_key_tolerance is not None
            else job["chroma_key_tolerance"]
        )
        despill = False if args.no_despill else job["chroma_key_despill"]
        margin = args.margin if args.margin is not None else tuple(job["margin"])
        downscale_mode = (
            args.downscale_mode if args.downscale_mode is not None else job["downscale_mode"]
        )
        if args.downscale_mode is not None:
            job = dict(job, downscale_mode=downscale_mode, downscale_explicit=True)
        contrast_boost = (
            0.0
            if args.no_contrast_boost
            else (
                args.contrast_boost
                if args.contrast_boost is not None
                else job["contrast_boost"]
            )
        )
        outline_mode = args.outline if args.outline is not None else job["outline"]
        outline_threshold = (
            args.outline_threshold
            if args.outline_threshold is not None
            else job["outline_threshold"]
        )
        tile_texture = (
            args.tile_texture if args.tile_texture is not None else job["tile_texture"]
        )
        ramp = parse_ramp_list(args.ramp) if args.ramp is not None else job.get("ramp")
        min_tile_colours = (
            args.min_tile_colours
            if args.min_tile_colours is not None
            else job.get("min_tile_colours", DEFAULT_MIN_TILE_COLOURS)
        )
        off_ramp_warn_share = (
            args.off_ramp_warn_share
            if args.off_ramp_warn_share is not None
            else job.get("off_ramp_warn_share", DEFAULT_OFF_RAMP_WARN_SHARE)
        )
        is_char_job = (job.get("category") == "char" and not job["diamond_mask"])
        explicit_refs = bool(job.get("explicit_reference_sizes", False))
        if args.no_references:
            ref_sizes = []
        elif args.reference_sizes is not None:
            ref_sizes = parse_reference_sizes(args.reference_sizes) if is_char_job else []
        else:
            ref_sizes = job.get("reference_sizes")
        outputs_for_job: list[tuple[str, Path | None]] = []
        for idx, image_item in enumerate(images, 1):
            stem = build_artifact_stem(
                job["sl_id"],
                job["variation_slug"],
                idx,
                ts_slug,
                palette_mode=job["palette_mode"],
            )
            raw_path, sidecar_path = save_raw_and_sidecar(
                args.raw_dir,
                stem,
                image_item,
                job,
                idx,
                ts_iso,
                args.endpoint,
            )
            entry = postprocess_image(
                raw_path,
                args.review_dir,
                stem,
                checker,
                canvas=job["canvas"],
                palette_mode=job["palette_mode"],
                alpha_threshold=args.alpha_threshold,
                diamond_mask=job["diamond_mask"],
                respect_mode=not args.no_respect_mode,
                max_delta=args.max_delta,
                strict_mode=args.strict_mode,
                chroma_key=chroma_key,
                chroma_key_mode=chroma_mode,
                chroma_key_tolerance=chroma_tol,
                chroma_key_despill=despill,
                content_fit=not args.no_content_fit,
                margin=margin,
                downscale_mode=downscale_mode,
                contrast_boost=contrast_boost,
                outline=outline_mode,
                outline_threshold=outline_threshold,
                tile_texture=tile_texture,
                ramp=ramp,
                category=job.get("category"),
                reference_sizes=ref_sizes,
                allow_non_char_refs=explicit_refs,
                min_tile_colours=min_tile_colours,
                off_ramp_warn_share=off_ramp_warn_share,
            )
            entry["sl_id"] = job["sl_id"]
            entry["variation_slug"] = job["variation_slug"]
            entry["sidecar_file"] = str(sidecar_path)
            entry["request_id"] = image_item.get("request_id")
            report_entries.append(entry)
            outputs_for_job.append(
                (stem, Path(entry["review_file"]) if entry.get("review_file") else None)
            )
        job_outputs[job_idx] = outputs_for_job

    for job_idx in mirror_indices:
        job = jobs[job_idx]
        src_idx = mirror_source_map[job_idx]
        src_outputs = job_outputs.get(src_idx, [])
        for idx, (src_stem, src_review_path) in enumerate(src_outputs, 1):
            stem = build_artifact_stem(
                job["sl_id"],
                job["variation_slug"],
                idx,
                ts_slug,
                palette_mode=job["palette_mode"],
            )
            entry, _ = mirror_processed_image(
                src_review_path,
                src_stem,
                args.raw_dir,
                args.review_dir,
                stem,
                checker,
                job,
                idx,
                ts_iso,
            )
            report_entries.append(entry)

    json_report, md_report = write_reports(
        args.review_dir,
        report_entries,
        palette,
        timestamp_slug=ts_slug,
        requests=request_records,
    )

    if args.json:
        print(json.dumps({
            "palette": palette["source"],
            "report_json": str(json_report),
            "report_md": str(md_report),
            "requests": request_records,
            "results": report_entries,
        }, indent=2))
    else:
        for e in report_entries:
            tag = e["status"].upper()
            target = e["review_file"] or e["raw_file"] or e["stem"]
            note_parts = list(e.get("reasons", [])) + [f"warn: {w}" for w in e.get("warnings", [])]
            note = f"  ({'; '.join(note_parts)})" if note_parts else ""
            print(f"{tag:5} {target}{note}")
        n_pass = sum(1 for e in report_entries if e["status"] == "pass")
        n_fail = sum(1 for e in report_entries if e["status"] != "pass")
        print(f"{len(report_entries)} processed: {n_pass} pass, {n_fail} fail/error")
        print(f"Report: {md_report}")

    if any(e["status"] == "error" for e in report_entries):
        return 2
    return 1 if any(e["status"] == "fail" for e in report_entries) else 0


def _load_sidecar_for_raw(raw_path: Path) -> dict:
    """Load sidecar JSON adjacent to `raw_path` if present, else return {}."""
    sidecar_path = raw_path.with_suffix(".json")
    if not sidecar_path.is_file():
        return {}
    try:
        data = json.loads(sidecar_path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except (OSError, json.JSONDecodeError):
        return {}


def infer_category_from_sidecar(
    sc: dict,
    *,
    canvas: tuple[int, int],
    diamond_mask: bool,
    sheet: dict | None = None,
) -> str | None:
    """Infer asset category for legacy sidecars missing 'category'.

    Checks sidecar 'category', then optional prompt sheet lookup by 'sl_id',
    then falls back to 'tile' for diamond tiles and 'char' for 32x32 non-diamond canvases.
    """
    if sc.get("category"):
        return str(sc["category"])
    if sheet is not None and sc.get("sl_id"):
        shot = sheet.get("shots", {}).get(sc["sl_id"])
        if isinstance(shot, dict) and shot.get("category"):
            return str(shot["category"])
    if diamond_mask:
        return "tile"
    if tuple(canvas) == (32, 32):
        return "char"
    return None


def cmd_postprocess(args, *, now=None) -> int:
    palette = pc.load_palette(pc.resolve_palette_path(args.palette, args.palette_version))
    checker = pc.Checker(palette)
    sheet = load_prompt_sheet(args.sheet) if args.sheet else None

    inputs: list[Path] = []
    for p in args.paths:
        if p.is_file():
            inputs.append(p)
        elif p.is_dir():
            for f in sorted(p.iterdir()):
                if f.is_file() and f.suffix.lower() in {".png", ".jpg", ".jpeg", ".webp"}:
                    inputs.append(f)
        else:
            print(f"error: not found: {p}", file=sys.stderr)
            return 2

    if not inputs:
        print("error: no image files found to post-process", file=sys.stderr)
        return 2

    ts_slug, _ = utc_timestamp(now)
    entries = []
    for src in inputs:
        sc = _load_sidecar_for_raw(src)
        canvas = args.canvas
        if canvas is None:
            sc_canvas = sc.get("target_canvas")
            if isinstance(sc_canvas, list) and len(sc_canvas) == 2:
                canvas = (int(sc_canvas[0]), int(sc_canvas[1]))
            else:
                raise ArtGenError(
                    f"no --canvas specified and no sidecar target_canvas found for {src}"
                )
        palette_mode = args.palette_mode if args.palette_mode is not None else sc.get("palette_mode")
        diamond_mask = (
            args.diamond_mask
            if args.diamond_mask is not None
            else bool(sc.get("diamond_mask", False))
        )
        category = infer_category_from_sidecar(
            sc, canvas=canvas, diamond_mask=diamond_mask, sheet=sheet
        )
        chroma_key = (
            args.chroma_key
            if args.chroma_key is not None
            else sc.get("chroma_key", DEFAULT_CHROMA_KEY)
        )
        chroma_key_mode = (
            args.chroma_key_mode
            if args.chroma_key_mode is not None
            else sc.get("chroma_key_mode", DEFAULT_CHROMA_KEY_MODE)
        )
        chroma_key_tolerance = (
            args.chroma_key_tolerance
            if args.chroma_key_tolerance is not None
            else float(sc.get("chroma_key_tolerance", DEFAULT_CHROMA_KEY_TOLERANCE))
        )
        margin = (
            args.margin
            if args.margin is not None
            else parse_margin(sc.get("margin", DEFAULT_MARGIN))
        )
        downscale_mode = (
            args.downscale_mode
            if args.downscale_mode is not None
            else (sc.get("downscale_mode") if sc.get("downscale_explicit") else None)
        )
        contrast_boost = (
            0.0
            if args.no_contrast_boost
            else (
                args.contrast_boost
                if args.contrast_boost is not None
                else sc.get("contrast_boost")
            )
        )
        outline = args.outline if args.outline is not None else sc.get("outline")
        outline_threshold = (
            args.outline_threshold
            if args.outline_threshold is not None
            else float(sc.get("outline_threshold", DEFAULT_OUTLINE_THRESHOLD))
        )
        tile_texture = (
            args.tile_texture
            if args.tile_texture is not None
            else sc.get("tile_texture")
        )
        ramp = (
            parse_ramp_list(args.ramp)
            if args.ramp is not None
            else sc.get("ramp")
        )
        min_tile_colours = (
            args.min_tile_colours
            if args.min_tile_colours is not None
            else int(sc.get("min_tile_colours", DEFAULT_MIN_TILE_COLOURS))
        )
        off_ramp_warn_share = (
            args.off_ramp_warn_share
            if args.off_ramp_warn_share is not None
            else float(sc.get("off_ramp_warn_share", DEFAULT_OFF_RAMP_WARN_SHARE))
        )
        is_char_shot = (category == "char" and not diamond_mask)
        if args.no_references:
            ref_sizes = []
        elif args.reference_sizes is not None:
            ref_sizes = parse_reference_sizes(args.reference_sizes) if is_char_shot else []
        else:
            ref_sizes = sc.get("reference_sizes") if is_char_shot else []

        stem = src.stem
        if palette_mode in EXPLICIT_MODE_TOKENS and palette_mode not in stem.split("_"):
            stem = f"{stem}_{palette_mode}"
        entry = postprocess_image(
            src,
            args.review_dir,
            stem,
            checker,
            canvas=canvas,
            palette_mode=palette_mode,
            alpha_threshold=args.alpha_threshold,
            diamond_mask=diamond_mask,
            respect_mode=not args.no_respect_mode,
            max_delta=args.max_delta,
            strict_mode=args.strict_mode,
            chroma_key=chroma_key,
            chroma_key_mode=chroma_key_mode,
            chroma_key_tolerance=chroma_key_tolerance,
            chroma_key_despill=not args.no_despill,
            content_fit=not args.no_content_fit,
            margin=margin,
            downscale_mode=downscale_mode,
            contrast_boost=contrast_boost,
            outline=outline,
            outline_threshold=outline_threshold,
            tile_texture=tile_texture,
            ramp=ramp,
            category=category,
            reference_sizes=ref_sizes,
            min_tile_colours=min_tile_colours,
            off_ramp_warn_share=off_ramp_warn_share,
        )
        if sc.get("sl_id"):
            entry["sl_id"] = sc["sl_id"]
        if sc.get("variation_slug") is not None:
            entry["variation_slug"] = sc["variation_slug"]
        entries.append(entry)

    # One aggregated report pair per postprocess invocation.
    json_report, md_report = write_reports(
        args.review_dir, entries, palette, timestamp_slug=ts_slug
    )
    if args.json:
        print(json.dumps({
            "palette": palette["source"],
            "report_json": str(json_report),
            "report_md": str(md_report),
            "results": entries,
        }, indent=2))
    else:
        for e in entries:
            tag = e["status"].upper()
            target = e["review_file"] or e["raw_file"]
            note_parts = list(e.get("reasons", [])) + [f"warn: {w}" for w in e.get("warnings", [])]
            note = f"  ({'; '.join(note_parts)})" if note_parts else ""
            print(f"{tag:5} {target}{note}")
        print(f"Report: {md_report}")

    if any(e["status"] == "error" for e in entries):
        return 2
    return 1 if any(e["status"] == "fail" for e in entries) else 0


def build_parser() -> argparse.ArgumentParser:
    ap = argparse.ArgumentParser(
        description="Drive xAI Grok Imagine image generation for the Apokruphos art pipeline."
    )
    sub = ap.add_subparsers(dest="cmd", required=True)

    ls = sub.add_parser("list", help="list expanded shots, variations, and assembled prompts")
    ls.add_argument("sheet", type=Path, help="path to TOML prompt sheet")
    ls.add_argument("--sl", action="append", help="filter by SL id (repeatable or comma-separated)")
    ls.add_argument("--variation", help="filter variations by substring match")
    ls.add_argument("--variants", type=int, help="override variant count per variation")
    ls.add_argument("--json", action="store_true", help="output JSON")

    gen = sub.add_parser("generate", help="generate images via xAI API and post-process for review")
    gen.add_argument("sheet", type=Path, help="path to TOML prompt sheet")
    gen.add_argument("--sl", action="append", help="select SL id(s) (repeatable or comma-separated)")
    gen.add_argument("--variation", help="filter variations by substring match (e.g. 'se' or 'day')")
    gen.add_argument("--variants", type=int, help="number of variants per prompt/variation (overrides sheet)")
    gen.add_argument("--model", help=f"override model (default from sheet or {DEFAULT_MODEL})")
    gen.add_argument("--resolution", choices=sorted(SUPPORTED_RESOLUTIONS), help="override resolution")
    gen.add_argument("--quality", choices=sorted(SUPPORTED_QUALITIES), help="override quality (2.0 only)")
    gen.add_argument("--response-format", choices=sorted(SUPPORTED_RESPONSE_FORMATS), help="b64_json or url")
    gen.add_argument("--endpoint", default=XAI_IMAGES_ENDPOINT, help="xAI image generation endpoint URL")
    gen.add_argument("--raw-dir", type=Path, default=DEFAULT_RAW_DIR, help="gitignored folder for raw outputs + sidecars")
    gen.add_argument("--review-dir", type=Path, default=DEFAULT_REVIEW_DIR, help="folder for accepted candidates + report")
    gen.add_argument("--palette", type=Path, help="palette .json or .hex (default: newest in varif-art/style, v2.3)")
    gen.add_argument("--palette-version", help="palette version from varif-art/style (e.g. 2.2 or 2.3)")
    gen.add_argument("--chroma-key", help="override chroma-key hex colour (e.g. #FF00FF) or 'none' to disable")
    gen.add_argument("--chroma-key-mode", choices=sorted(SUPPORTED_CHROMA_KEY_MODES), help="override chroma-key mode: corners (default) or exact")
    gen.add_argument("--chroma-key-tolerance", type=float, help="override RGB distance tolerance for chroma key")
    gen.add_argument("--no-despill", action="store_true", help="disable chroma-key fringe despilling")
    gen.add_argument("--margin", type=_parse_margin_arg, help="override content-fit margin TOP,RIGHT,BOTTOM,LEFT (default: 1,1,0,1)")
    gen.add_argument("--no-content-fit", action="store_true", help="skip opaque-bbox cropping and scale the full frame")
    gen.add_argument("--downscale", "--downscale-mode", dest="downscale_mode", choices=sorted(SUPPORTED_DOWNSCALE_MODES), help="downscale mode: dominant (default) or area")
    gen.add_argument("--contrast-boost", type=float, help=f"local contrast pre-pass strength (default: {DEFAULT_CONTRAST_BOOST} for sprites, 0 for tiles)")
    gen.add_argument("--no-contrast-boost", action="store_true", help="disable local contrast pre-pass")
    gen.add_argument("--outline", choices=sorted(SUPPORTED_OUTLINE_MODES), help="1px darkest-core silhouette outline: selective (default for <=32px sprites), full, or off")
    gen.add_argument("--outline-threshold", type=float, help=f"OKLab lightness threshold for selective outline (default: {DEFAULT_OUTLINE_THRESHOLD})")
    gen.add_argument("--tile-texture", choices=sorted(SUPPORTED_TILE_TEXTURES), help="floor tile snap mode: flat (default) or dither")
    gen.add_argument("--ramp", help="restrict palette snapping to named ramp(s) (comma-separated) plus core darks")
    gen.add_argument("--min-tile-colours", type=int, help=f"warn if a floor tile uses fewer than N distinct colours (default: {DEFAULT_MIN_TILE_COLOURS})")
    gen.add_argument("--off-ramp-warn-share", type=float, help=f"warn if > fraction of opaque pixels fall outside declared ramp(s) (default: {DEFAULT_OFF_RAMP_WARN_SHARE})")
    gen.add_argument("--reference-sizes", help="comma-separated WxH reference sizes for character shots (default: 128x128,64x64)")
    gen.add_argument("--no-references", action="store_true", help="skip intermediate reference outputs for character shots")
    gen.add_argument("--alpha-threshold", type=int, default=128, help="binary alpha threshold 0..255 (default: 128)")
    gen.add_argument("--max-delta", type=float, help="leave off-palette colours farther than this OKLab delta (causes fail)")
    gen.add_argument("--no-respect-mode", action="store_true", help="snap against all palette colours, ignoring shot palette_mode")
    gen.add_argument("--strict-mode", action="store_true", help="fail candidates that use colours outside their palette_mode")
    gen.add_argument("--timeout", type=float, default=120.0, help="HTTP timeout in seconds (default: 120)")
    gen.add_argument("--max-retries", type=int, default=3, help="retries on 429/5xx/network errors (default: 3)")
    gen.add_argument("--retry-delay", type=float, default=1.0, help="initial backoff delay in seconds (default: 1.0)")
    gen.add_argument("--dry-run", action="store_true", help="print API requests without calling xAI")
    gen.add_argument("--json", action="store_true", help="print machine-readable JSON output")

    pp = sub.add_parser("postprocess", help="post-process existing raw images without calling the API (reads sidecar JSONs when present)")
    pp.add_argument("paths", nargs="+", type=Path, help="image file(s) or folder(s)")
    pp.add_argument("--sheet", type=Path, help="optional prompt sheet for shot-id category lookup on legacy sidecars")
    pp.add_argument("--canvas", type=_parse_canvas, help="target WxH canvas override (reads sidecar target_canvas when omitted)")
    pp.add_argument("--palette-mode", choices=sorted(pc.MODE_TOKENS), help="palette mode subset override (e.g. core, day, night)")
    pp.add_argument("--diamond-mask", action="store_true", default=None, help="mask corners outside 2:1 isometric diamond to transparent")
    pp.add_argument("--review-dir", type=Path, default=DEFAULT_REVIEW_DIR, help="folder for accepted candidates + report")
    pp.add_argument("--palette", type=Path, help="palette .json or .hex (default: newest in varif-art/style, v2.3)")
    pp.add_argument("--palette-version", help="palette version from varif-art/style (e.g. 2.2 or 2.3)")
    pp.add_argument("--chroma-key", default=None, help="chroma-key hex colour override (default from sidecar or #FF00FF, or 'none')")
    pp.add_argument("--chroma-key-mode", choices=sorted(SUPPORTED_CHROMA_KEY_MODES), default=None, help="chroma-key mode override: corners or exact")
    pp.add_argument("--chroma-key-tolerance", type=float, default=None, help="RGB distance tolerance override for chroma key")
    pp.add_argument("--no-despill", action="store_true", help="disable chroma-key fringe despilling")
    pp.add_argument("--margin", type=_parse_margin_arg, default=None, help="content-fit margin override TOP,RIGHT,BOTTOM,LEFT")
    pp.add_argument("--no-content-fit", action="store_true", help="skip opaque-bbox cropping and scale the full frame")
    pp.add_argument("--downscale", "--downscale-mode", dest="downscale_mode", choices=sorted(SUPPORTED_DOWNSCALE_MODES), help="downscale mode override: dominant or area")
    pp.add_argument("--contrast-boost", type=float, help=f"local contrast pre-pass strength override (default: {DEFAULT_CONTRAST_BOOST} for sprites, 0 for tiles)")
    pp.add_argument("--no-contrast-boost", action="store_true", help="disable local contrast pre-pass")
    pp.add_argument("--outline", choices=sorted(SUPPORTED_OUTLINE_MODES), help="1px darkest-core silhouette outline override: selective, full, or off")
    pp.add_argument("--outline-threshold", type=float, default=None, help=f"OKLab lightness threshold override for selective outline (default: {DEFAULT_OUTLINE_THRESHOLD})")
    pp.add_argument("--tile-texture", choices=sorted(SUPPORTED_TILE_TEXTURES), help="floor tile snap mode override: flat or dither")
    pp.add_argument("--ramp", action="append", help="restrict palette snapping to named ramp(s) (repeatable or comma-separated, e.g. basin_green,golden_grass or night_greens) plus core darks")
    pp.add_argument("--min-tile-colours", type=int, help=f"warn if a floor tile uses fewer than N distinct colours (default: {DEFAULT_MIN_TILE_COLOURS})")
    pp.add_argument("--off-ramp-warn-share", type=float, help=f"warn if > fraction of opaque pixels fall outside declared ramp(s) (default: {DEFAULT_OFF_RAMP_WARN_SHARE})")
    pp.add_argument("--reference-sizes", help="comma-separated WxH reference sizes override for character shots (e.g. 128x128,64x64)")
    pp.add_argument("--no-references", action="store_true", help="skip intermediate reference outputs for character shots")
    pp.add_argument("--alpha-threshold", type=int, default=128, help="binary alpha threshold 0..255 (default: 128)")
    pp.add_argument("--max-delta", type=float, help="leave off-palette colours farther than this OKLab delta")
    pp.add_argument("--no-respect-mode", action="store_true", help="snap against all palette colours")
    pp.add_argument("--strict-mode", action="store_true", help="fail candidates outside palette_mode")
    pp.add_argument("--json", action="store_true", help="print machine-readable JSON output")

    return ap


def main(argv=None) -> int:
    ap = build_parser()
    args = ap.parse_args(argv)
    try:
        if args.cmd == "list":
            return cmd_list(args)
        if args.cmd == "generate":
            return cmd_generate(args)
        if args.cmd == "postprocess":
            return cmd_postprocess(args)
    except (ArtGenError, OSError, ValueError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    return 2


if __name__ == "__main__":
    sys.exit(main())
