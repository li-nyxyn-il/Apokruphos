#!/usr/bin/env python3
"""AI image generation CLI for the Apokruphos / Varif art pipeline.

Reads a TOML prompt sheet, calls xAI's Grok Imagine image generation API
(POST https://api.x.ai/v1/images/generations), saves raw outputs and
reproducibility sidecar JSONs under a gitignored folder, then post-processes
each image (chroma key + magenta despill, opaque-bbox content fit with
bottom anchoring, alpha-weighted area-average downscale, binary alpha
quantisation, optional 2:1 diamond mask, OKLab palette snap to v2.2) and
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
DEFAULT_CHROMA_KEY_TOLERANCE = 60.0
DEFAULT_MARGIN = (1, 1, 0, 1)  # (top, right, bottom, left)
EXPLICIT_MODE_TOKENS = {"day", "night", "golden", "overcast"}
VARIATION_META_KEYS = {"styles", "palette_mode", "negatives"}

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
    """Turn a variation value into a short, filesystem-safe lowercase token."""
    cleaned = _clean_text(value)
    if not cleaned:
        return "empty"
    first = cleaned.split()[0]
    # Preserve leading frame/code tokens like "00", "01", "se", "day".
    if re.fullmatch(r"[A-Za-z0-9_-]+", first) and (first.isdigit() or len(cleaned.split()) == 1):
        token = first
    else:
        token = cleaned
    slug = re.sub(r"[^a-z0-9]+", "-", token.lower()).strip("-")
    return (slug[:24].rstrip("-")) or "var"


def variation_slug(variation: dict[str, str]) -> str:
    if not variation:
        return ""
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
        if "chroma_key_tolerance" in defaults:
            tol = defaults["chroma_key_tolerance"]
            if isinstance(tol, bool) or not isinstance(tol, (int, float)) or tol < 0:
                raise ArtGenError(f"{path}: [defaults] chroma_key_tolerance must be >= 0")
        if "margin" in defaults:
            parse_margin(defaults["margin"])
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
        if "chroma_key_tolerance" in shot:
            tol = shot["chroma_key_tolerance"]
            if isinstance(tol, bool) or not isinstance(tol, (int, float)) or tol < 0:
                raise ArtGenError(f"{path}: [shots.{sl_id}] chroma_key_tolerance must be >= 0")
        if "margin" in shot:
            parse_margin(shot["margin"])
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

        variations = expand_variations(shot)
        for raw_variation in variations:
            var_styles_raw = raw_variation.get("styles")
            var_palette_mode = raw_variation.get("palette_mode")
            var_negatives = list(raw_variation.get("negatives", [])) if isinstance(raw_variation.get("negatives"), list) else []
            variation = {
                k: str(v) for k, v in raw_variation.items() if k not in VARIATION_META_KEYS
            }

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

            vslug = variation_slug(variation)
            prompt, prompt_parts = assemble_prompt(
                style_block, shot["subject"], variation, combined_negatives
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
                "chroma_key_tolerance": chroma_key_tol,
                "chroma_key_despill": chroma_key_despill,
                "margin": list(margin),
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
) -> list[dict]:
    """Request `job['variants']` images from xAI (chunked to <=10 per request)."""
    remaining = job["variants"]
    items = []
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
        for entry in response["data"]:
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
                "usage": response.get("usage"),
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


def chroma_key_rows(
    rows,
    key_rgb: tuple[int, int, int] | None,
    *,
    tolerance: float = DEFAULT_CHROMA_KEY_TOLERANCE,
    despill: bool = True,
) -> tuple[list, dict]:
    """Key pixels within RGB Euclidean distance `tolerance` of `key_rgb` to transparent,
    and optionally despill key-colour fringes on near-key / edge pixels.
    """
    h = len(rows)
    w = len(rows[0]) if h else 0
    if key_rgb is None or w == 0 or h == 0:
        return [list(row) for row in rows], {
            "enabled": False,
            "key": format_hex_rgb(key_rgb),
            "tolerance": tolerance,
            "pixels_keyed": 0,
            "pixels_despilled": 0,
        }

    kr, kg, kb = key_rgb
    tol_sq = tolerance * tolerance
    fringe_sq = (tolerance * 2.5) ** 2
    keyed = bytearray(w * h)
    pixels_keyed = 0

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

    pixels_despilled = 0
    if despill:
        is_magenta = kr > kg and kb > kg
        is_green = kg > kr and kg > kb
        is_blue = kb > kr and kb > kg

        if is_magenta or is_green or is_blue:
            for y in range(h):
                out_row = out[y]
                y_lo = max(0, y - 2)
                y_hi = min(h - 1, y + 2)
                for x in range(w):
                    r, g, b, a = out_row[x]
                    if a == 0:
                        continue
                    if is_magenta:
                        spill = min(r, b) - g
                    elif is_green:
                        spill = g - max(r, b)
                    else:
                        spill = b - max(r, g)
                    if spill <= 0:
                        continue

                    dr = r - kr
                    dg = g - kg
                    db = b - kb
                    is_fringe = (dr * dr + dg * dg + db * db) <= fringe_sq
                    if not is_fringe and pixels_keyed > 0:
                        x_lo = max(0, x - 2)
                        x_hi = min(w - 1, x + 2)
                        for ny in range(y_lo, y_hi + 1):
                            noff = ny * w
                            for nx in range(x_lo, x_hi + 1):
                                if keyed[noff + nx]:
                                    is_fringe = True
                                    break
                            if is_fringe:
                                break

                    if is_fringe:
                        if is_magenta:
                            out_row[x] = (max(0, r - spill), g, max(0, b - spill), a)
                        elif is_green:
                            out_row[x] = (r, max(0, g - spill), b, a)
                        else:
                            out_row[x] = (r, g, max(0, b - spill), a)
                        pixels_despilled += 1

    return out, {
        "enabled": True,
        "key": format_hex_rgb(key_rgb),
        "tolerance": tolerance,
        "despill": despill,
        "pixels_keyed": pixels_keyed,
        "pixels_despilled": pixels_despilled,
    }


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


def fit_content_to_canvas(
    rows,
    target_w: int,
    target_h: int,
    *,
    diamond_mask: bool = False,
    margin: tuple[int, int, int, int] = DEFAULT_MARGIN,
) -> tuple[list, dict]:
    """Crop to opaque bounding box and fit into (target_w, target_h).

    For floor tiles (`diamond_mask=True`), fills the full tile canvas before masking.
    For character/object shots (`diamond_mask=False`), preserves aspect ratio inside
    the configured margin (top, right, bottom, left), bottom-anchored and horizontally
    centred.
    """
    bbox = opaque_bbox(rows)
    if bbox is None:
        empty = [[(0, 0, 0, 0) for _ in range(target_w)] for _ in range(target_h)]
        return empty, {"bbox": None, "fitted_size": [0, 0], "offset": [0, 0]}

    min_x, min_y, max_x, max_y = bbox
    cropped = [row[min_x:max_x + 1] for row in rows[min_y:max_y + 1]]
    crop_w = max_x - min_x + 1
    crop_h = max_y - min_y + 1

    if diamond_mask:
        fitted = downscale_area(crop_w, crop_h, cropped, target_w, target_h)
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

    fitted = downscale_area(crop_w, crop_h, cropped, fit_w, fit_h)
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
            in_palette = hx in checker.by_hex and (
                modes is None or checker.by_hex[hx]["mode"] in modes
            )
            if in_palette:
                out_row.append((r, g, b, a))
                continue
            rgb = (r, g, b)
            if rgb not in swap_cache:
                nearest = checker.nearest(rgb, modes)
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
    chroma_key_tolerance: float = DEFAULT_CHROMA_KEY_TOLERANCE,
    chroma_key_despill: bool = True,
    content_fit: bool = True,
    margin: tuple[int, int, int, int] = DEFAULT_MARGIN,
) -> dict:
    """Chroma-key, content-fit, area-downscale, quantise alpha, palette-snap, and check."""
    entry: dict = {
        "stem": stem,
        "raw_file": str(raw_path),
        "review_file": None,
        "target_canvas": list(canvas),
        "palette_mode": palette_mode,
        "status": "fail",
        "reasons": [],
    }
    try:
        src_w, src_h, rows = decode_image_file(raw_path)
    except (pc.PNGError, OSError) as exc:
        entry["status"] = "error"
        entry["reasons"].append(str(exc))
        return entry

    entry["source_size"] = [src_w, src_h]
    target_w, target_h = canvas

    key_rgb = parse_chroma_key(chroma_key)
    rows, key_stats = chroma_key_rows(
        rows,
        key_rgb,
        tolerance=chroma_key_tolerance,
        despill=chroma_key_despill,
    )
    entry["chroma_key"] = key_stats

    if content_fit:
        rows, fit_stats = fit_content_to_canvas(
            rows,
            target_w,
            target_h,
            diamond_mask=diamond_mask,
            margin=parse_margin(margin),
        )
        entry["content_fit"] = fit_stats
    else:
        rows = downscale_area(src_w, src_h, rows, target_w, target_h)

    rows = quantise_alpha(rows, threshold=alpha_threshold)
    if diamond_mask:
        rows = apply_diamond_mask(rows)
    rows, snap_stats = snap_rows_to_palette(
        checker,
        rows,
        palette_mode=palette_mode,
        respect_mode=respect_mode,
        max_delta=max_delta,
    )
    entry["snap"] = snap_stats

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


# ------------------------------------------------------------------ report --

def write_reports(
    review_dir: Path,
    entries: list[dict],
    palette: dict,
    *,
    timestamp_slug: str | None = None,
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
        },
        "results": entries,
    }
    json_path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")

    lines = [
        f"# Art generation review report ({timestamp_slug})",
        "",
        f"- Palette: `{palette['source']}` ({palette['count']} colours)",
        f"- Summary: **{n_pass} pass**, **{n_fail} fail**, **{n_err} error** ({len(entries)} total)",
        "",
        "| Status | Candidate | Canvas | Mode | Colours | Notes |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for e in entries:
        tag = e["status"].upper()
        name = Path(e["review_file"]).name if e.get("review_file") else e["stem"]
        w, h = e["target_canvas"]
        mode = e.get("palette_mode") or "core"
        colours = e.get("palette_check", {}).get("colours_used", "-")
        notes = "; ".join(e.get("reasons", [])) or "ok"
        lines.append(f"| {tag} | `{name}` | {w}×{h} | {mode} | {colours} | {notes} |")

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

    sidecar = {
        "schema": "varif-art-gen-sidecar/1",
        "timestamp_utc": timestamp_iso,
        "sl_id": job["sl_id"],
        "shot_name": job["shot_name"],
        "styles": job.get("styles"),
        "variation": job["variation"],
        "variation_slug": job["variation_slug"],
        "variant_index": variant_index,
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
        "chroma_key_tolerance": job.get("chroma_key_tolerance"),
        "margin": job.get("margin"),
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
        print(
            f"[{i}/{len(jobs)}] {job['sl_id']} {vlabel}  "
            f"canvas={w}x{h} mode={job['palette_mode'] or 'core'} "
            f"styles={styles_label or 'default'} "
            f"aspect={job['aspect_ratio'] or 'auto'} n={job['variants']}"
        )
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

    ts_slug, ts_iso = utc_timestamp(now)

    if args.dry_run:
        plan = []
        for job in jobs:
            payload = build_request_payload(job, n=min(MAX_BATCH_N, job["variants"]))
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
                "endpoint": args.endpoint,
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
            print(f"[dry-run] {len(plan)} request group(s) -> {args.endpoint} (no API calls made)")
            for item in plan:
                print(
                    f"  {item['sl_id']} ({item['variation_slug'] or 'base'}) "
                    f"n={item['total_variants']} canvas={item['target_canvas'][0]}x{item['target_canvas'][1]} "
                    f"mode={item['palette_mode'] or 'core'}"
                )
                print(f"    payload: {json.dumps(item['payload'], ensure_ascii=False)}")
                print(f"    stems:   {', '.join(item['planned_stems'])}")
        return 0

    api_key = os.environ.get("XAI_API_KEY", "").strip()
    if not api_key:
        print(
            "error: XAI_API_KEY is not set. Export XAI_API_KEY in your shell or pass --dry-run.",
            file=sys.stderr,
        )
        return 2

    palette = pc.load_palette(args.palette or pc.default_palette_path())
    checker = pc.Checker(palette)

    report_entries = []
    for job in jobs:
        images = fetch_job_images(
            job,
            api_key=api_key,
            endpoint=args.endpoint,
            timeout=args.timeout,
            max_retries=args.max_retries,
            base_delay=args.retry_delay,
            opener=opener,
            sleep_fn=sleep_fn,
        )
        chroma_key = args.chroma_key if args.chroma_key is not None else job["chroma_key"]
        chroma_tol = (
            args.chroma_key_tolerance
            if args.chroma_key_tolerance is not None
            else job["chroma_key_tolerance"]
        )
        despill = False if args.no_despill else job["chroma_key_despill"]
        margin = args.margin if args.margin is not None else tuple(job["margin"])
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
                chroma_key_tolerance=chroma_tol,
                chroma_key_despill=despill,
                content_fit=not args.no_content_fit,
                margin=margin,
            )
            entry["sl_id"] = job["sl_id"]
            entry["variation_slug"] = job["variation_slug"]
            entry["sidecar_file"] = str(sidecar_path)
            report_entries.append(entry)

    json_report, md_report = write_reports(
        args.review_dir, report_entries, palette, timestamp_slug=ts_slug
    )

    if args.json:
        print(json.dumps({
            "palette": palette["source"],
            "report_json": str(json_report),
            "report_md": str(md_report),
            "results": report_entries,
        }, indent=2))
    else:
        for e in report_entries:
            tag = e["status"].upper()
            target = e["review_file"] or e["raw_file"]
            note = f"  ({'; '.join(e['reasons'])})" if e["reasons"] else ""
            print(f"{tag:5} {target}{note}")
        n_pass = sum(1 for e in report_entries if e["status"] == "pass")
        n_fail = sum(1 for e in report_entries if e["status"] != "pass")
        print(f"{len(report_entries)} processed: {n_pass} pass, {n_fail} fail/error")
        print(f"Report: {md_report}")

    if any(e["status"] == "error" for e in report_entries):
        return 2
    return 1 if any(e["status"] == "fail" for e in report_entries) else 0


def cmd_postprocess(args, *, now=None) -> int:
    palette = pc.load_palette(args.palette or pc.default_palette_path())
    checker = pc.Checker(palette)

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
        stem = src.stem
        if args.palette_mode in EXPLICIT_MODE_TOKENS and args.palette_mode not in stem.split("_"):
            stem = f"{stem}_{args.palette_mode}"
        entry = postprocess_image(
            src,
            args.review_dir,
            stem,
            checker,
            canvas=args.canvas,
            palette_mode=args.palette_mode,
            alpha_threshold=args.alpha_threshold,
            diamond_mask=args.diamond_mask,
            respect_mode=not args.no_respect_mode,
            max_delta=args.max_delta,
            strict_mode=args.strict_mode,
            chroma_key=args.chroma_key,
            chroma_key_tolerance=args.chroma_key_tolerance,
            chroma_key_despill=not args.no_despill,
            content_fit=not args.no_content_fit,
            margin=args.margin,
        )
        entries.append(entry)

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
            note = f"  ({'; '.join(e['reasons'])})" if e["reasons"] else ""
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
    gen.add_argument("--palette", type=Path, help="palette .json or .hex (default: newest in varif-art/style)")
    gen.add_argument("--chroma-key", help="override chroma-key hex colour (e.g. #FF00FF) or 'none' to disable")
    gen.add_argument("--chroma-key-tolerance", type=float, help="override RGB distance tolerance for chroma key")
    gen.add_argument("--no-despill", action="store_true", help="disable chroma-key fringe despilling")
    gen.add_argument("--margin", type=_parse_margin_arg, help="override content-fit margin TOP,RIGHT,BOTTOM,LEFT (default: 1,1,0,1)")
    gen.add_argument("--no-content-fit", action="store_true", help="skip opaque-bbox cropping and scale the full frame")
    gen.add_argument("--alpha-threshold", type=int, default=128, help="binary alpha threshold 0..255 (default: 128)")
    gen.add_argument("--max-delta", type=float, help="leave off-palette colours farther than this OKLab delta (causes fail)")
    gen.add_argument("--no-respect-mode", action="store_true", help="snap against all v2.2 colours, ignoring shot palette_mode")
    gen.add_argument("--strict-mode", action="store_true", help="fail candidates that use colours outside their palette_mode")
    gen.add_argument("--timeout", type=float, default=120.0, help="HTTP timeout in seconds (default: 120)")
    gen.add_argument("--max-retries", type=int, default=3, help="retries on 429/5xx/network errors (default: 3)")
    gen.add_argument("--retry-delay", type=float, default=1.0, help="initial backoff delay in seconds (default: 1.0)")
    gen.add_argument("--dry-run", action="store_true", help="print API requests without calling xAI")
    gen.add_argument("--json", action="store_true", help="print machine-readable JSON output")

    pp = sub.add_parser("postprocess", help="post-process existing raw images without calling the API")
    pp.add_argument("paths", nargs="+", type=Path, help="image file(s) or folder(s)")
    pp.add_argument("--canvas", required=True, type=_parse_canvas, help="target WxH canvas (e.g. 32x32 or 32x16)")
    pp.add_argument("--palette-mode", choices=sorted(pc.MODE_TOKENS), help="palette mode subset (e.g. core, day, night)")
    pp.add_argument("--diamond-mask", action="store_true", help="mask corners outside 2:1 isometric diamond to transparent")
    pp.add_argument("--review-dir", type=Path, default=DEFAULT_REVIEW_DIR, help="folder for accepted candidates + report")
    pp.add_argument("--palette", type=Path, help="palette .json or .hex (default: newest in varif-art/style)")
    pp.add_argument("--chroma-key", default=DEFAULT_CHROMA_KEY, help="chroma-key hex colour (default: #FF00FF, or 'none' to disable)")
    pp.add_argument("--chroma-key-tolerance", type=float, default=DEFAULT_CHROMA_KEY_TOLERANCE, help="RGB distance tolerance for chroma key (default: 60)")
    pp.add_argument("--no-despill", action="store_true", help="disable chroma-key fringe despilling")
    pp.add_argument("--margin", type=_parse_margin_arg, default=DEFAULT_MARGIN, help="content-fit margin TOP,RIGHT,BOTTOM,LEFT (default: 1,1,0,1)")
    pp.add_argument("--no-content-fit", action="store_true", help="skip opaque-bbox cropping and scale the full frame")
    pp.add_argument("--alpha-threshold", type=int, default=128, help="binary alpha threshold 0..255 (default: 128)")
    pp.add_argument("--max-delta", type=float, help="leave off-palette colours farther than this OKLab delta")
    pp.add_argument("--no-respect-mode", action="store_true", help="snap against all v2.2 colours")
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
