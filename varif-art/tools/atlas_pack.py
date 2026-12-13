#!/usr/bin/env python3
"""Sprite and tile atlas packer for the Apokruphos / Varif art pipeline.

Packs approved PNG sprites and tiles into deterministic power-of-two atlas
pages with configurable padding and optional 1 px edge extrusion, writes atlas
metadata JSON matching varif-art/style/sprite-tile-spec.md plus Bevy 0.20.1
TextureAtlasLayout URects, verifies no new colours were introduced (and runs
palette_check.py), and prints a page/fill/per-asset footprint report.

No external dependencies required for PNGs (uses stdlib + palette_check.py).

Usage
    python varif-art/tools/atlas_pack.py path/to/sprites --out dist/ --name varif_char_t1
    python varif-art/tools/atlas_pack.py tile_a.png tile_b.png --out dist/ --name varif_tile_t1 --extrude 1 --report
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import palette_check as pc  # noqa: E402

DEFAULT_MAX_SIZE = 1024
DEFAULT_PADDING = 1
DEFAULT_EXTRUDE = 0
DEFAULT_PPU = 1
DEFAULT_TILE_SIZE = (32, 16)
DEFAULT_IDLE_DURATION_MS = 200

FACING_TOKENS = {"se", "sw", "ne", "nw", "n", "s", "e", "w"}
ACTION_TOKENS = {
    "idle", "walk", "run", "attack", "cast", "hit", "hurt", "die", "death",
    "talk", "work", "sit", "sleep", "jump", "block", "shoot", "fly", "swim",
    "trot", "gallop", "move", "dissolve",
}
GROUNDED_CATEGORIES = {"char", "mob", "prop", "flora"}
CENTRED_CATEGORIES = {"item", "token", "banner", "ui", "sky"}
FOOTPRINT_KINDS = {"mount", "vehicle", "wagon", "caravan"}


class AtlasPackError(Exception):
    """Error raised for invalid inputs or packing failures."""


# ---------------------------------------------------------- naming & meta --

def footprint_aabb_px(footprint: tuple[int, int] | list[int]) -> tuple[int, int]:
    """Screen-space AABB for a W×H map-cell footprint on the 32×16 iso grid.

    width = 16*(W+H), height = 8*(W+H). Matches sprite-tile-spec.md.
    """
    if len(footprint) != 2:
        raise AtlasPackError(f"footprint must be [W, H] cells, got {footprint!r}")
    w_tiles, h_tiles = int(footprint[0]), int(footprint[1])
    if w_tiles < 1 or h_tiles < 1:
        raise AtlasPackError(f"footprint cells must be >= 1, got {footprint!r}")
    return (16 * (w_tiles + h_tiles), 8 * (w_tiles + h_tiles))


def _next_pow2(n: int, *, minimum: int = 16) -> int:
    v = max(minimum, n)
    p = 1
    while p < v:
        p <<= 1
    return p


def _is_pow2(n: int) -> bool:
    return n > 0 and (n & (n - 1)) == 0


def _palette_label(mode: str | None) -> str:
    if mode in (None, "core"):
        return "core"
    if mode == "day":
        return "core+daylight"
    if mode == "night":
        return "core+night"
    return f"core+{mode}"


def parse_size_token(tok: str) -> int | None:
    """Parse optional size token `s<px>` (e.g. s32, s48, s64). Returns pixel size or None."""
    if len(tok) >= 2 and tok[0] == "s" and tok[1:].isdigit() and not tok[1:].startswith("0"):
        return int(tok[1:])
    return None


def load_sidecar(png_path: Path) -> dict:
    """Load adjacent art_gen sidecar JSON if present, else return {}."""
    sc_path = png_path.with_suffix(".json")
    if not sc_path.is_file():
        return {}
    try:
        data = json.loads(sc_path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except (OSError, json.JSONDecodeError):
        return {}


def parse_asset_name(png_path: Path, sidecar: dict | None = None) -> dict:
    """Parse naming-convention tokens from a PNG filename, merged with optional sidecar metadata.

    Pattern (varif-art/style/naming-convention.md):
        {category}_{subject}[_{variant}][_{action}][_{dir}][_{frame}][_{mode}][_{size}]_{tier}.png
    """
    sc = sidecar or {}
    stem = png_path.stem
    tokens = stem.split("_")

    category: str | None = None
    subject: str | None = None
    variant: str | None = None
    action: str | None = None
    direction: str | None = None
    frame: int | None = None
    mode: str | None = None
    size: int | None = None
    tier: int | None = None

    if tokens and tokens[0] in pc.CATEGORIES:
        category = tokens[0]
        rest = tokens[1:]

        # Parse from the right end per naming-convention.md.
        if rest and len(rest[-1]) == 2 and rest[-1][0] == "t" and rest[-1][1] in "1234":
            tier = int(rest.pop()[1])
        if rest:
            size_px = parse_size_token(rest[-1])
            if size_px is not None:
                size = size_px
                rest.pop()
        if rest and rest[-1] in pc.MODE_TOKENS:
            mode = rest.pop()
        if rest and rest[-1].isdigit():
            frame = int(rest.pop())
        if rest and rest[-1] in FACING_TOKENS:
            direction = rest.pop()
        if rest and rest[-1] in ACTION_TOKENS:
            action = rest.pop()

        if rest:
            subject = rest[0]
            if len(rest) > 1:
                variant = "_".join(rest[1:])
    else:
        # Fallback for non-canonical names (e.g. SL-001 review candidates with sidecars).
        subject = stem

    # Merge sidecar fields when missing from filename.
    if category is None and sc.get("category"):
        category = str(sc["category"])
    if mode is None and sc.get("palette_mode") in pc.MODE_TOKENS:
        mode = str(sc["palette_mode"])
    var = sc.get("variation") if isinstance(sc.get("variation"), dict) else {}
    if direction is None:
        raw_dir = sc.get("dir") or var.get("facing") or var.get("dir")
        if isinstance(raw_dir, str) and raw_dir.strip():
            first_tok = raw_dir.strip().split()[0].lower()
            if first_tok in FACING_TOKENS:
                direction = first_tok
    if action is None and isinstance(sc.get("action"), str):
        action = sc["action"].strip().lower()
    if frame is None:
        raw_frame = sc.get("frame") if "frame" in sc else var.get("frame")
        if isinstance(raw_frame, int):
            frame = raw_frame
        elif isinstance(raw_frame, str) and raw_frame.strip():
            tok = raw_frame.strip().split()[0]
            if tok.isdigit():
                frame = int(tok)
    if size is None and sc.get("size") is not None:
        try:
            size = int(sc["size"])
        except (TypeError, ValueError):
            pass

    asset_parts = [p for p in (category, subject, variant) if p]
    asset_key = "_".join(asset_parts) if asset_parts else stem

    return {
        "id": stem,
        "asset": asset_key,
        "category": category,
        "subject": subject,
        "variant": variant,
        "action": action,
        "dir": direction,
        "frame": frame,
        "mode": mode,
        "size": size,
        "tier": tier,
    }


def compute_pivot_and_kind(
    meta: dict,
    w: int,
    h: int,
    sidecar: dict | None = None,
) -> dict:
    """Compute Y-up normalized pivot, pixel pivot, and tile kind/height_steps per sprite-tile-spec.md."""
    sc = sidecar or {}
    category = meta.get("category")
    out: dict = {}

    footprint = sc.get("footprint")
    kind_tok = str(sc.get("kind") or "").lower()
    use_footprint_pivot = (
        isinstance(footprint, (list, tuple))
        and len(footprint) == 2
        and (kind_tok in FOOTPRINT_KINDS or category in {"mob", "prop"})
    )

    if use_footprint_pivot:
        aabb_w, aabb_h = footprint_aabb_px(footprint)
        if w < aabb_w or h < aabb_h:
            raise AtlasPackError(
                f"canvas {w}x{h} is smaller than footprint AABB {aabb_w}x{aabb_h} "
                f"for footprint {list(footprint)}"
            )
        # Footprint AABB flush to canvas bottom; pivot at its centre on the ground plane.
        pivot_px = [w // 2, aabb_h // 2]
        pivot = [round(pivot_px[0] / w, 4), round(pivot_px[1] / h, 4)]
        out["kind"] = kind_tok if kind_tok in FOOTPRINT_KINDS else "vehicle"
        out["footprint"] = [int(footprint[0]), int(footprint[1])]
        out["footprint_aabb"] = [aabb_w, aabb_h]
    elif category == "tile" or sc.get("diamond_mask"):
        is_block = (
            sc.get("kind") == "block"
            or (w == 32 and h > 16 and (h - 16) % 16 == 0 and sc.get("kind") != "floor")
        )
        if is_block:
            height_steps = int(sc.get("height_steps", max(1, (h - 16) // 16)))
            pivot_px = [w // 2, 8]
            pivot = [round(pivot_px[0] / w, 4), round(pivot_px[1] / h, 4)]
            out["kind"] = "block"
            out["height_steps"] = height_steps
        else:
            pivot_px = [w // 2, h // 2]
            pivot = [0.5, 0.5]
            out["kind"] = "floor"
            out["height_steps"] = 0
    elif category in GROUNDED_CATEGORIES:
        pivot_px = [w // 2, 0]
        pivot = [0.5, 0.0]
    else:
        pivot_px = [w // 2, h // 2]
        pivot = [0.5, 0.5]

    if isinstance(sc.get("pivot"), list) and len(sc["pivot"]) == 2:
        pivot = [float(sc["pivot"][0]), float(sc["pivot"][1])]
        pivot_px = [int(round(pivot[0] * w)), int(round(pivot[1] * h))]
    if isinstance(sc.get("pivot_px"), list) and len(sc["pivot_px"]) == 2:
        pivot_px = [int(sc["pivot_px"][0]), int(sc["pivot_px"][1])]
        if not (isinstance(sc.get("pivot"), list) and len(sc["pivot"]) == 2):
            pivot = [round(pivot_px[0] / w, 4), round(pivot_px[1] / h, 4)]

    out["pivot"] = pivot
    out["pivot_px"] = pivot_px
    return out


# --------------------------------------------------------- input loading --

def collect_png_inputs(paths: list[Path]) -> list[Path]:
    """Collect PNG files from files/folders, skipping hidden files and preview/ folders."""
    found: list[Path] = []
    seen: set[Path] = set()
    for p in paths:
        if not p.exists():
            raise AtlasPackError(f"input path not found: {p}")
        if p.is_file():
            if p.suffix.lower() != ".png":
                raise AtlasPackError(f"expected PNG file, got {p}")
            rp = p.resolve()
            if rp not in seen:
                seen.add(rp)
                found.append(p)
        elif p.is_dir():
            for f in sorted(p.rglob("*.png")):
                if not f.is_file():
                    continue
                if any(part.startswith(".") or part == "preview" for part in f.relative_to(p).parts):
                    continue
                rp = f.resolve()
                if rp not in seen:
                    seen.add(rp)
                    found.append(f)
    if not found:
        raise AtlasPackError("no PNG files found to pack")
    return found


def load_sprites(
    paths: list[Path],
    *,
    default_duration_ms: int = DEFAULT_IDLE_DURATION_MS,
) -> list[dict]:
    """Read PNGs and optional sidecars into sprite records ready for packing."""
    png_files = collect_png_inputs(paths)
    sprites: list[dict] = []
    seen_ids: set[str] = set()

    for p in png_files:
        try:
            w, h, rows = pc.read_png(p)
        except (pc.PNGError, OSError) as exc:
            raise AtlasPackError(f"cannot read PNG {p}: {exc}") from exc
        sc = load_sidecar(p)
        meta = parse_asset_name(p, sc)
        if meta["id"] in seen_ids:
            raise AtlasPackError(f"duplicate sprite id {meta['id']!r} from {p}")
        seen_ids.add(meta["id"])

        piv = compute_pivot_and_kind(meta, w, h, sc)
        rec = {
            **meta,
            **piv,
            "source_path": str(p),
            "width": w,
            "height": h,
            "rows": rows,
            "palette": _palette_label(meta.get("mode")),
        }
        # Optional animation timing and lore metadata from sidecar or spec default.
        if sc.get("duration_ms") is not None:
            rec["duration_ms"] = int(sc["duration_ms"])
        elif meta.get("action") is not None:
            rec["duration_ms"] = int(default_duration_ms)
        if sc.get("line"):
            rec["line"] = str(sc["line"])
        if sc.get("caste"):
            rec["caste"] = str(sc["caste"])
        sprites.append(rec)

    return sprites


# -------------------------------------------------------- shelf packing --

def _extrude_for_sprite(sprite: dict, extrude: int, extrude_all: bool) -> int:
    if extrude <= 0:
        return 0
    if extrude_all or sprite.get("category") == "tile":
        return extrude
    return 0


def _sort_key(sprite: dict):
    return (
        -sprite["height"],
        -sprite["width"],
        sprite.get("asset") or "",
        sprite.get("action") or "",
        sprite.get("dir") or "",
        sprite["frame"] if sprite.get("frame") is not None else -1,
        sprite["id"],
    )


def pack_sprites(
    sprites: list[dict],
    *,
    max_size: int = DEFAULT_MAX_SIZE,
    padding: int = DEFAULT_PADDING,
    extrude: int = DEFAULT_EXTRUDE,
    extrude_all: bool = False,
) -> list[dict]:
    """Deterministically shelf-pack sprites into power-of-two pages <= max_size x max_size.

    Returns a list of page dicts, each containing:
      index, width, height, placements (list of (sprite, x, y_down, extrude_px)), rows.
    """
    if not _is_pow2(max_size) or max_size < 16:
        raise AtlasPackError(f"max_size must be a power of two >= 16, got {max_size}")
    if padding < 0:
        raise AtlasPackError(f"padding must be >= 0, got {padding}")
    if extrude < 0:
        raise AtlasPackError(f"extrude must be >= 0, got {extrude}")

    ordered = sorted(sprites, key=_sort_key)

    pages_state: list[dict] = []

    def new_page() -> dict:
        return {
            "index": len(pages_state),
            "shelves": [],  # each: {"y": int, "height": int, "cursor_x": int}
            "used_w": 0,
            "used_h": padding,
            "placements": [],
        }

    for sp in ordered:
        ext = _extrude_for_sprite(sp, extrude, extrude_all)
        slot_w = sp["width"] + 2 * ext
        slot_h = sp["height"] + 2 * ext
        if slot_w + 2 * padding > max_size or slot_h + 2 * padding > max_size:
            raise AtlasPackError(
                f"sprite '{sp['id']}' ({sp['width']}x{sp['height']} + extrude {ext}, padding {padding}) "
                f"exceeds max_size {max_size}"
            )

        placed = False
        for pg in pages_state:
            # Try existing shelves first (first-fit where height accommodates slot_h).
            for shelf in pg["shelves"]:
                if slot_h <= shelf["height"] and shelf["cursor_x"] + slot_w + padding <= max_size:
                    slot_x = shelf["cursor_x"]
                    slot_y = shelf["y"]
                    shelf["cursor_x"] += slot_w + padding
                    pg["used_w"] = max(pg["used_w"], shelf["cursor_x"])
                    pg["placements"].append((sp, slot_x + ext, slot_y + ext, ext))
                    placed = True
                    break
            if placed:
                break
            # Try opening a new shelf on this page.
            if pg["used_h"] + slot_h + padding <= max_size:
                shelf_y = pg["used_h"]
                shelf = {"y": shelf_y, "height": slot_h, "cursor_x": padding + slot_w + padding}
                pg["shelves"].append(shelf)
                pg["used_h"] = shelf_y + slot_h + padding
                pg["used_w"] = max(pg["used_w"], shelf["cursor_x"])
                pg["placements"].append((sp, padding + ext, shelf_y + ext, ext))
                placed = True
                break

        if not placed:
            pg = new_page()
            pages_state.append(pg)
            shelf_y = pg["used_h"]
            shelf = {"y": shelf_y, "height": slot_h, "cursor_x": padding + slot_w + padding}
            pg["shelves"].append(shelf)
            pg["used_h"] = shelf_y + slot_h + padding
            pg["used_w"] = max(pg["used_w"], shelf["cursor_x"])
            pg["placements"].append((sp, padding + ext, shelf_y + ext, ext))

    # Materialize POT RGBA canvases with exact pixel blitting + optional edge extrude.
    pages_out: list[dict] = []
    for pg in pages_state:
        page_w = min(max_size, _next_pow2(pg["used_w"]))
        page_h = min(max_size, _next_pow2(pg["used_h"]))
        canvas = [[(0, 0, 0, 0) for _ in range(page_w)] for _ in range(page_h)]

        for sp, x0, y0, ext in pg["placements"]:
            sw, sh, srows = sp["width"], sp["height"], sp["rows"]
            # Copy exact interior sprite pixels.
            for sy in range(sh):
                canvas[y0 + sy][x0:x0 + sw] = srows[sy]
            # Optional edge extrusion (clamped copies of border pixels into the extrude ring).
            if ext > 0:
                for e in range(1, ext + 1):
                    # Top & bottom strips
                    canvas[y0 - e][x0:x0 + sw] = srows[0]
                    canvas[y0 + sh - 1 + e][x0:x0 + sw] = srows[sh - 1]
                    # Left & right strips
                    for sy in range(sh):
                        canvas[y0 + sy][x0 - e] = srows[sy][0]
                        canvas[y0 + sy][x0 + sw - 1 + e] = srows[sy][sw - 1]
                # Four corners
                tl, tr = srows[0][0], srows[0][sw - 1]
                bl, br = srows[sh - 1][0], srows[sh - 1][sw - 1]
                for ey in range(1, ext + 1):
                    for ex in range(1, ext + 1):
                        canvas[y0 - ey][x0 - ex] = tl
                        canvas[y0 - ey][x0 + sw - 1 + ex] = tr
                        canvas[y0 + sh - 1 + ey][x0 - ex] = bl
                        canvas[y0 + sh - 1 + ey][x0 + sw - 1 + ex] = br

        used_sprite_px = sum(sp["width"] * sp["height"] for sp, _, _, _ in pg["placements"])
        fill_ratio = round(used_sprite_px / (page_w * page_h), 4)
        pages_out.append({
            "index": pg["index"],
            "width": page_w,
            "height": page_h,
            "placements": pg["placements"],
            "rows": canvas,
            "sprite_pixels": used_sprite_px,
            "fill_ratio": fill_ratio,
        })

    return pages_out


# ------------------------------------------------ metadata & verification --

def page_filename(name: str, page_index: int, total_pages: int) -> str:
    if total_pages == 1:
        return f"{name}.png"
    return f"{name}_p{page_index:02d}.png"


def build_atlas_metadata(
    name: str,
    pages: list[dict],
    *,
    ppu: int = DEFAULT_PPU,
    tile_size: tuple[int, int] = DEFAULT_TILE_SIZE,
    padding: int = DEFAULT_PADDING,
    extrude: int = DEFAULT_EXTRUDE,
) -> dict:
    """Build atlas JSON matching sprite-tile-spec.md + Bevy TextureAtlasLayout URects."""
    total_pages = len(pages)
    page_entries: list[dict] = []
    sprite_entries: list[dict] = []
    bevy_layouts: list[dict] = []
    anim_groups: dict[str, list[tuple[int, dict, int]]] = {}

    for pg in pages:
        pidx = pg["index"]
        pw, ph = pg["width"], pg["height"]
        tex_name = page_filename(name, pidx, total_pages)
        page_entries.append({
            "index": pidx,
            "texture": tex_name,
            "size": [pw, ph],
            "sprite_count": len(pg["placements"]),
            "sprite_pixels": pg["sprite_pixels"],
            "fill_ratio": pg["fill_ratio"],
        })

        textures_bevy: list[dict] = []
        for local_idx, (sp, x, y_down, _ext) in enumerate(pg["placements"]):
            w, h = sp["width"], sp["height"]
            y_up = ph - y_down - h
            entry: dict = {
                "id": sp["id"],
                "page": pidx,
                "atlas_index": local_idx,
                "rect": [x, y_up, w, h],
                "rect_y_down": [x, y_down, w, h],
                "pivot": sp["pivot"],
                "pivot_px": sp["pivot_px"],
            }
            if sp.get("tier") is not None:
                entry["tier"] = sp["tier"]
            if sp.get("category") is not None:
                entry["category"] = sp["category"]
            if sp.get("subject") is not None:
                entry["subject"] = sp["subject"]
            if sp.get("variant") is not None:
                entry["variant"] = sp["variant"]
            if sp.get("action") is not None:
                entry["action"] = sp["action"]
            if sp.get("dir") is not None:
                entry["dir"] = sp["dir"]
            if sp.get("frame") is not None:
                entry["frame"] = sp["frame"]
            if sp.get("duration_ms") is not None:
                entry["duration_ms"] = sp["duration_ms"]
            if sp.get("mode") is not None:
                entry["mode"] = sp["mode"]
            if sp.get("size") is not None:
                entry["size"] = sp["size"]
            if sp.get("kind") is not None:
                entry["kind"] = sp["kind"]
            if sp.get("height_steps") is not None:
                entry["height_steps"] = sp["height_steps"]
            if sp.get("footprint") is not None:
                entry["footprint"] = sp["footprint"]
            if sp.get("footprint_aabb") is not None:
                entry["footprint_aabb"] = sp["footprint_aabb"]
            if sp.get("line") is not None:
                entry["line"] = sp["line"]
            if sp.get("caste") is not None:
                entry["caste"] = sp["caste"]
            entry["palette"] = sp["palette"]
            sprite_entries.append(entry)

            textures_bevy.append({
                "id": sp["id"],
                "min": [x, y_down],
                "max": [x + w, y_down + h],
            })

            if sp.get("action") is not None:
                akey_parts = [
                    sp.get("asset") or sp["id"],
                    sp["action"],
                    sp.get("dir"),
                    sp.get("mode"),
                    f"t{sp['tier']}" if sp.get("tier") is not None else None,
                ]
                anim_key = "_".join(p for p in akey_parts if p)
                anim_groups.setdefault(anim_key, []).append((
                    sp["frame"] if sp.get("frame") is not None else local_idx,
                    entry,
                    pidx,
                ))

        bevy_layouts.append({
            "page": pidx,
            "texture": tex_name,
            "size": [pw, ph],
            "textures": textures_bevy,
        })

    # Order animation frames deterministically by frame index then id.
    animations: dict[str, dict] = {}
    for anim_key in sorted(anim_groups):
        frames_raw = sorted(anim_groups[anim_key], key=lambda item: (item[0], item[1]["id"]))
        first_entry = frames_raw[0][1]
        animations[anim_key] = {
            "asset": "_".join(
                p for p in (first_entry.get("category"), first_entry.get("subject"), first_entry.get("variant")) if p
            ) or first_entry["id"],
            "action": first_entry["action"],
            "dir": first_entry.get("dir"),
            "tier": first_entry.get("tier"),
            "loop": True,
            "frames": [
                {
                    "id": ent["id"],
                    "page": pidx,
                    "atlas_index": ent["atlas_index"],
                    "frame": ent.get("frame"),
                    "duration_ms": ent.get("duration_ms", DEFAULT_IDLE_DURATION_MS),
                }
                for _, ent, pidx in frames_raw
            ],
        }

    # Per-asset footprint summary (for biome sheet sizing).
    total_atlas_px = sum(pg["width"] * pg["height"] for pg in pages)
    asset_stats: dict[str, dict] = {}
    for pg in pages:
        for sp, _, _, _ in pg["placements"]:
            ak = sp["asset"]
            st = asset_stats.setdefault(ak, {
                "asset": ak,
                "category": sp.get("category"),
                "frames": 0,
                "pixels": 0,
                "pages": set(),
            })
            st["frames"] += 1
            st["pixels"] += sp["width"] * sp["height"]
            st["pages"].add(pg["index"])
    assets_list = [
        {
            "asset": st["asset"],
            "category": st["category"],
            "frames": st["frames"],
            "pixels": st["pixels"],
            "share_of_atlas": round(st["pixels"] / total_atlas_px, 4) if total_atlas_px else 0.0,
            "pages": sorted(st["pages"]),
        }
        for _, st in sorted(asset_stats.items(), key=lambda kv: (-kv[1]["pixels"], kv[0]))
    ]

    first_tex = page_entries[0]["texture"] if page_entries else f"{name}.png"
    first_size = page_entries[0]["size"] if page_entries else [0, 0]
    return {
        "schema": "varif-atlas/1",
        "name": name,
        "texture": first_tex,
        "size": first_size,
        "filter": "nearest",
        "origin": "y_up",
        "tile_size": list(tile_size),
        "ppu": ppu,
        "padding": padding,
        "extrude": extrude,
        "pages": page_entries,
        "sprites": sprite_entries,
        "animations": animations,
        "bevy_layouts": bevy_layouts,
        "assets": assets_list,
    }


def verify_no_new_colours(sprites: list[dict], pages: list[dict]) -> set[tuple[int, int, int]]:
    """Return any opaque RGB colours present in packed pages that were not in the source sprites."""
    src_colours: set[tuple[int, int, int]] = set()
    for sp in sprites:
        for row in sp["rows"]:
            for r, g, b, a in row:
                if a > 0:
                    src_colours.add((r, g, b))
    new_colours: set[tuple[int, int, int]] = set()
    for pg in pages:
        for row in pg["rows"]:
            for r, g, b, a in row:
                if a > 0 and (r, g, b) not in src_colours:
                    new_colours.add((r, g, b))
    return new_colours


def pack_to_directory(
    input_paths: list[Path],
    out_dir: Path,
    name: str,
    *,
    max_size: int = DEFAULT_MAX_SIZE,
    padding: int = DEFAULT_PADDING,
    extrude: int = DEFAULT_EXTRUDE,
    extrude_all: bool = False,
    ppu: int = DEFAULT_PPU,
    default_duration_ms: int = DEFAULT_IDLE_DURATION_MS,
    run_palette_check: bool = True,
    palette_path: Path | None = None,
    palette_version: str | None = None,
) -> dict:
    """End-to-end pack: load sprites, pack pages, write PNGs + JSON, verify colours & palette."""
    sprites = load_sprites(input_paths, default_duration_ms=default_duration_ms)
    pages = pack_sprites(
        sprites,
        max_size=max_size,
        padding=padding,
        extrude=extrude,
        extrude_all=extrude_all,
    )
    new_colours = verify_no_new_colours(sprites, pages)
    if new_colours:
        raise AtlasPackError(f"packer introduced {len(new_colours)} unexpected colour(s)")

    metadata = build_atlas_metadata(
        name,
        pages,
        ppu=ppu,
        padding=padding,
        extrude=extrude,
    )

    out_dir.mkdir(parents=True, exist_ok=True)
    written_pages: list[Path] = []
    for pg, pg_meta in zip(pages, metadata["pages"]):
        dest = out_dir / pg_meta["texture"]
        pc.write_png(dest, pg["width"], pg["height"], pg["rows"])
        written_pages.append(dest)

    json_path = out_dir / f"{name}.json"
    json_path.write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")

    palette_results: list[dict] = []
    if run_palette_check:
        palette = pc.load_palette(pc.resolve_palette_path(palette_path, palette_version))
        checker = pc.Checker(palette)
        for pfile in written_pages:
            palette_results.append(checker.check_file(pfile))

    return {
        "metadata": metadata,
        "json_path": str(json_path),
        "page_paths": [str(p) for p in written_pages],
        "new_colours_introduced": len(new_colours),
        "palette_check": palette_results,
    }


def format_report(result: dict) -> str:
    meta = result["metadata"]
    pages = meta["pages"]
    lines = [
        f"Atlas: {meta['name']}  ({len(pages)} page(s), {len(meta['sprites'])} sprite(s), ppu={meta['ppu']})",
        f"JSON:  {result['json_path']}",
        "",
        "Pages:",
    ]
    for pg in pages:
        w, h = pg["size"]
        lines.append(
            f"  [{pg['index']}] {pg['texture']}  {w}x{h}  "
            f"sprites={pg['sprite_count']}  fill={pg['fill_ratio'] * 100:.1f}%"
        )
    lines.append("")
    lines.append("Per-asset footprint:")
    for a in meta["assets"]:
        lines.append(
            f"  {a['asset']:<32}  frames={a['frames']:>3}  "
            f"pixels={a['pixels']:>7}  share={a['share_of_atlas'] * 100:5.1f}%  pages={a['pages']}"
        )
    if result["palette_check"]:
        lines.append("")
        lines.append("Palette check:")
        for chk in result["palette_check"]:
            off = chk.get("off_palette_pixels", 0)
            lines.append(
                f"  {chk['status'].upper():5} {Path(chk['file']).name}  "
                f"colours={chk.get('colours_used', 0)}  off_palette={off}"
            )
    return "\n".join(lines)


# --------------------------------------------------------------------- CLI --

def build_parser() -> argparse.ArgumentParser:
    ap = argparse.ArgumentParser(
        description="Pack Varif PNG sprites and tiles into power-of-two atlas pages + Bevy metadata JSON."
    )
    ap.add_argument("inputs", nargs="+", type=Path, help="input PNG file(s) or folder(s)")
    ap.add_argument("--out", required=True, type=Path, help="output directory for packed PNG page(s) and JSON")
    ap.add_argument("--name", required=True, help="atlas stem name (e.g. varif_char_t1 or varif_tile_t1)")
    ap.add_argument("--max-size", type=int, default=DEFAULT_MAX_SIZE, help=f"max power-of-two page size (default: {DEFAULT_MAX_SIZE})")
    ap.add_argument("--padding", type=int, default=DEFAULT_PADDING, help=f"transparent padding px between sprites (default: {DEFAULT_PADDING})")
    ap.add_argument("--extrude", type=int, default=DEFAULT_EXTRUDE, help="edge extrude px for tiles to prevent UV bleeding (default: 0; e.g. 1)")
    ap.add_argument("--extrude-all", action="store_true", help="apply --extrude to all categories, not only tiles")
    ap.add_argument("--ppu", type=int, default=DEFAULT_PPU, help=f"pixels per world unit (default: {DEFAULT_PPU})")
    ap.add_argument("--default-duration-ms", type=int, default=DEFAULT_IDLE_DURATION_MS, help=f"default animation frame duration in ms (default: {DEFAULT_IDLE_DURATION_MS})")
    ap.add_argument("--palette", type=Path, help="palette .json or .hex for verification (default: newest in varif-art/style)")
    ap.add_argument("--palette-version", help="palette version from varif-art/style (e.g. 2.2 or 2.3)")
    ap.add_argument("--no-palette-check", action="store_true", help="skip palette_check verification (still verifies no new colours introduced)")
    ap.add_argument("--report", action="store_true", help="print page/fill/footprint report (enabled by default in text mode)")
    ap.add_argument("--json", action="store_true", help="print machine-readable JSON summary")
    return ap


def main(argv=None) -> int:
    ap = build_parser()
    args = ap.parse_args(argv)
    try:
        result = pack_to_directory(
            args.inputs,
            args.out,
            args.name,
            max_size=args.max_size,
            padding=args.padding,
            extrude=args.extrude,
            extrude_all=args.extrude_all,
            ppu=args.ppu,
            default_duration_ms=args.default_duration_ms,
            run_palette_check=not args.no_palette_check,
            palette_path=args.palette,
            palette_version=args.palette_version,
        )
    except (AtlasPackError, OSError, ValueError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    if args.json:
        print(json.dumps(result, indent=2))
    else:
        print(format_report(result))

    if any(r["status"] != "pass" for r in result["palette_check"]):
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
