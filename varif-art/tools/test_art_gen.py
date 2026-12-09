"""Tests for art_gen.py. Standard library only, no network or XAI_API_KEY required.

Run from the repo root:  python -m unittest discover varif-art/tools -v
"""
from __future__ import annotations

import base64
import datetime as dt
import io
import json
import os
import struct
import sys
import tempfile
import unittest
import urllib.error
import zlib
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import art_gen as ag  # noqa: E402
import palette_check as pc  # noqa: E402

TOOLS_DIR = Path(__file__).resolve().parent
EXAMPLE_SHEET = TOOLS_DIR / "prompts.example.toml"

VOID_INK = (0x07, 0x08, 0x0E)
STAR_GOLD = (0xD6, 0xAA, 0x5C)
OFF_COLOUR = (0x12, 0x34, 0x56)
HOT_PINK = (0xFF, 0x00, 0xFF)


def _chunk(kind: bytes, body: bytes) -> bytes:
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


def make_rgba_png_bytes(rows: list[list[tuple[int, int, int, int]]]) -> bytes:
    h = len(rows)
    w = len(rows[0])
    raw = b"".join(b"\x00" + b"".join(bytes(px) for px in row) for row in rows)
    return (
        b"\x89PNG\r\n\x1a\n"
        + _chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
        + _chunk(b"IDAT", zlib.compress(raw))
        + _chunk(b"IEND", b"")
    )


class _FakeHTTPResponse:
    def __init__(self, payload: bytes, headers: dict[str, str] | None = None):
        self._payload = payload
        self.headers = headers or {}

    def read(self) -> bytes:
        return self._payload

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


class PromptSheetTests(unittest.TestCase):
    def test_example_sheet_loads_and_matches_spec(self):
        sheet = ag.load_prompt_sheet(EXAMPLE_SHEET)
        words = ag._clean_text(sheet["styles"]["core"]["block"]).split()
        self.assertGreaterEqual(len(words), 40)
        self.assertLessEqual(len(words), 60)

        sl1_jobs = ag.resolve_jobs(sheet, sl_ids=["SL-001"])
        self.assertEqual(len(sl1_jobs), 16)  # 4 facings x 4 frames
        self.assertEqual(sl1_jobs[0]["canvas"], (32, 32))
        self.assertEqual(sl1_jobs[0]["palette_mode"], "core")
        self.assertEqual(sl1_jobs[0]["styles"], ["core"])
        self.assertEqual(sl1_jobs[0]["aspect_ratio"], "1:1")
        self.assertEqual(sl1_jobs[0]["chroma_key"], "#FF00FF")
        self.assertEqual(sl1_jobs[0]["chroma_key_mode"], "corners")
        self.assertEqual(sl1_jobs[0]["chroma_key_tolerance"], 60.0)
        self.assertEqual(sl1_jobs[0]["margin"], [1, 1, 0, 1])
        self.assertEqual(sl1_jobs[0]["downscale_mode"], "dominant")
        self.assertEqual(sl1_jobs[0]["outline"], "selective")
        self.assertEqual(sl1_jobs[0]["reference_sizes"], [[128, 128], [64, 64]])
        self.assertGreater(sl1_jobs[0]["contrast_boost"], 0.0)
        # SL-001 generates all four facings by default (mirror_facings is commented out).
        self.assertTrue(all(j["mirror_of"] is None for j in sl1_jobs))
        se_job = next(j for j in sl1_jobs if j["variation_slug"] == "facing-se_frame-00")
        nw_job = next(j for j in sl1_jobs if j["variation_slug"] == "facing-nw_frame-00")
        self.assertIn("RIGHT side of the image", se_job["prompt"])
        self.assertIn("seen from behind", nw_job["prompt"])
        self.assertIn("full-length cloak visible from behind", nw_job["prompt"])
        self.assertIn("LEFT side of the image", nw_job["prompt"])

        sl2_jobs = ag.resolve_jobs(sheet, sl_ids=["SL-002"])
        self.assertEqual(len(sl2_jobs), 2)  # day and night
        self.assertEqual(sl2_jobs[0]["canvas"], (32, 16))
        self.assertEqual([j["palette_mode"] for j in sl2_jobs], ["day", "night"])
        self.assertEqual([j["styles"] for j in sl2_jobs], [["core", "day"], ["core", "night"]])
        self.assertEqual(sl2_jobs[0]["aspect_ratio"], "2:1")
        self.assertTrue(sl2_jobs[0]["diamond_mask"])
        self.assertEqual(sl2_jobs[0]["tile_texture"], "flat")
        self.assertEqual(sl2_jobs[0]["downscale_mode"], "dominant")
        self.assertEqual(sl2_jobs[0]["contrast_boost"], 0.0)
        self.assertEqual(sl2_jobs[0]["reference_sizes"], [])
        self.assertEqual(sl2_jobs[0]["ramp"], ["basin_green", "golden_grass"])
        self.assertEqual(sl2_jobs[1]["ramp"], ["night_greens"])

    def test_per_variation_style_composition_and_legacy_compat(self):
        with tempfile.TemporaryDirectory() as tmp:
            # Named style blocks with per-shot and per-variation composition.
            named_path = Path(tmp) / "named.toml"
            named_path.write_text(
                """
[styles.core]
block = "Core pixel art rules"
negatives = ["blur", "text"]

[styles.day]
block = "Bright daylight sun"
negatives = ["night sky", "blur"]

[styles.night]
block = "Cool nocturnal shadows"
negatives = ["daylight sky"]

[shots.SL-002]
canvas = [32, 16]
subject = "Meadow grass tile"
negatives = ["characters"]

[[shots.SL-002.variations]]
mode = "day"
styles = ["core", "day"]

[[shots.SL-002.variations]]
mode = "night"
styles = ["core", "night"]
""",
                encoding="utf-8",
            )
            sheet = ag.load_prompt_sheet(named_path)
            jobs = ag.resolve_jobs(sheet)
            self.assertEqual(len(jobs), 2)
            self.assertEqual(jobs[0]["styles"], ["core", "day"])
            self.assertIn("Core pixel art rules.", jobs[0]["prompt"])
            self.assertIn("Bright daylight sun.", jobs[0]["prompt"])
            self.assertNotIn("Cool nocturnal shadows", jobs[0]["prompt"])
            self.assertEqual(jobs[0]["prompt_parts"]["negatives"], ["blur", "text", "night sky", "characters"])

            self.assertEqual(jobs[1]["styles"], ["core", "night"])
            self.assertIn("Core pixel art rules.", jobs[1]["prompt"])
            self.assertIn("Cool nocturnal shadows.", jobs[1]["prompt"])
            self.assertNotIn("Bright daylight sun", jobs[1]["prompt"])
            self.assertEqual(jobs[1]["prompt_parts"]["negatives"], ["blur", "text", "daylight sky", "characters"])

            # Legacy single [style] block continues to work.
            legacy_path = Path(tmp) / "legacy.toml"
            legacy_path.write_text(
                """
[style]
block = "Legacy single style block"
negatives = ["blur"]

[shots.SL-001]
canvas = [32, 32]
subject = "Kaenyn idle"
""",
                encoding="utf-8",
            )
            legacy_sheet = ag.load_prompt_sheet(legacy_path)
            legacy_jobs = ag.resolve_jobs(legacy_sheet)
            self.assertEqual(len(legacy_jobs), 1)
            self.assertEqual(legacy_jobs[0]["styles"], ["default"])
            self.assertIn("Legacy single style block.", legacy_jobs[0]["prompt"])

            # Unknown style block raises ArtGenError.
            bad_path = Path(tmp) / "bad.toml"
            bad_path.write_text(
                """
[styles.core]
block = "Core only"

[shots.SL-001]
canvas = [32, 32]
styles = ["core", "missing"]
subject = "Kaenyn idle"
""",
                encoding="utf-8",
            )
            with self.assertRaises(ag.ArtGenError):
                ag.load_prompt_sheet(bad_path)

    def test_prompt_assembly_and_dedup_negatives(self):
        prompt, parts = ag.assemble_prompt(
            "  Crisp isometric pixel art  ",
            "Kaenyn Audsen standing idle",
            {"facing": "se", "frame": "00 rest pose"},
            ["blurry edges", "anti-aliasing", "Blurry edges", "text"],
        )
        self.assertEqual(
            prompt,
            "Crisp isometric pixel art. Kaenyn Audsen standing idle. "
            "facing: se, frame: 00 rest pose. Avoid: blurry edges, anti-aliasing, text.",
        )
        self.assertEqual(parts["negatives"], ["blurry edges", "anti-aliasing", "text"])

    def test_sl_and_variation_selection_and_variant_override(self):
        sheet = ag.load_prompt_sheet(EXAMPLE_SHEET)
        jobs = ag.resolve_jobs(
            sheet,
            sl_ids=["SL-001,SL-002"],
            variation_filter="facing-se_frame-00",
            variants_override=3,
        )
        self.assertEqual(len(jobs), 1)
        self.assertEqual(jobs[0]["sl_id"], "SL-001")
        self.assertEqual(jobs[0]["variants"], 3)

    def test_unknown_sl_raises(self):
        sheet = ag.load_prompt_sheet(EXAMPLE_SHEET)
        with self.assertRaises(ag.ArtGenError):
            ag.resolve_jobs(sheet, sl_ids=["SL-999"])

    def test_model_param_validation(self):
        sheet = ag.load_prompt_sheet(EXAMPLE_SHEET)
        with self.assertRaises(ag.ArtGenError):
            ag.resolve_jobs(sheet, sl_ids=["SL-001"], model_override="grok-imagine-image", quality_override="medium")
        with self.assertRaises(ag.ArtGenError):
            ag.resolve_jobs(sheet, sl_ids=["SL-001"], variants_override=0)


class FileNamingTests(unittest.TestCase):
    def test_artifact_stem_with_and_without_variation(self):
        slug = ag.variation_slug({"facing": "se", "frame": "00 rest pose"})
        self.assertEqual(slug, "facing-se_frame-00")
        self.assertEqual(
            ag.build_artifact_stem("SL-001", slug, 2, "20261208T143022Z"),
            "SL-001_facing-se_frame-00_v02_20261208T143022Z",
        )
        self.assertEqual(
            ag.build_artifact_stem("SL-002", "", 1, "20261208T143022Z"),
            "SL-002_v01_20261208T143022Z",
        )

    def test_mode_token_in_filename_and_palette_check_inference(self):
        day_slug = ag.variation_slug({"mode": "day"})
        night_slug = ag.variation_slug({"mode": "night"})
        self.assertEqual(day_slug, "day")
        self.assertEqual(night_slug, "night")

        day_stem = ag.build_artifact_stem(
            "SL-002", day_slug, 1, "20261208T143022Z", palette_mode="day"
        )
        night_stem = ag.build_artifact_stem(
            "SL-002", night_slug, 1, "20261208T143022Z", palette_mode="night"
        )
        self.assertEqual(day_stem, "SL-002_day_v01_20261208T143022Z")
        self.assertEqual(night_stem, "SL-002_night_v01_20261208T143022Z")
        self.assertNotEqual(day_stem, night_stem)

        # palette_check.py infers day/night mode from candidate filenames.
        self.assertEqual(pc.mode_token(f"{day_stem}.png"), "day")
        self.assertEqual(pc.mode_token(f"{night_stem}.png"), "night")
        self.assertIsNone(pc.mode_token("SL-001_facing-se_frame-00_v01_20261208T143022Z.png"))

        # Even when var_slug is empty, an explicit day/night palette_mode is injected.
        self.assertEqual(
            ag.build_artifact_stem("SL-002", "", 1, "20261208T143022Z", palette_mode="day"),
            "SL-002_day_v01_20261208T143022Z",
        )

    def test_short_slugs_and_subject_override(self):
        # Fallback uses the first token of long axis values, not a 24-char cut.
        slug = ag.variation_slug({
            "facing": "se facing down-right three-quarter view",
            "frame": "01 anticipation 1px cloak sway",
        })
        self.assertEqual(slug, "facing-se_frame-01")

        # Explicit slug key overrides axis-derived slug and is excluded from prompt text.
        with tempfile.TemporaryDirectory() as tmp:
            sheet_path = Path(tmp) / "slug_subject.toml"
            sheet_path.write_text(
                """
[styles.core]
block = "Core pixel art"

[shots.SL-010]
canvas = [32, 32]
subject = "Default shot subject"

[[shots.SL-010.variations]]
facing = "se facing down-right"
slug = "hero_se_00"
subject = "Custom variation subject replacing default"

[[shots.SL-010.variations]]
facing = "nw facing up-left back view"
""",
                encoding="utf-8",
            )
            sheet = ag.load_prompt_sheet(sheet_path)
            jobs = ag.resolve_jobs(sheet)
            self.assertEqual(len(jobs), 2)

            # First variation: explicit slug + subject override.
            self.assertEqual(jobs[0]["variation_slug"], "hero_se_00")
            self.assertIn("Custom variation subject replacing default.", jobs[0]["prompt"])
            self.assertNotIn("Default shot subject", jobs[0]["prompt"])
            self.assertNotIn("hero_se_00", jobs[0]["prompt"])
            self.assertEqual(
                ag.build_artifact_stem("SL-010", jobs[0]["variation_slug"], 1, "20261208T143022Z"),
                "SL-010_hero_se_00_v01_20261208T143022Z",
            )

            # Second variation: first-token fallback slug + default shot subject.
            self.assertEqual(jobs[1]["variation_slug"], "facing-nw")
            self.assertIn("Default shot subject.", jobs[1]["prompt"])

    def test_detect_image_format(self):
        self.assertEqual(ag.detect_image_format(b"\x89PNG\r\n\x1a\nrest"), (".png", "image/png"))
        self.assertEqual(ag.detect_image_format(b"\xff\xd8\xff\xe0rest"), (".jpg", "image/jpeg"))
        self.assertEqual(ag.detect_image_format(b"RIFF1234WEBPdata"), (".webp", "image/webp"))


class PostProcessTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.palette = pc.load_palette(pc.default_palette_path())
        cls.checker = pc.Checker(cls.palette)

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_downscale_quantise_snap_and_check(self):
        # 8x8 fixture with off-palette colours and semi-transparent pixels -> 4x4 target.
        rows = []
        for y in range(8):
            row = []
            for x in range(8):
                if x < 2 and y < 2:
                    row.append(OFF_COLOUR + (50,))   # semi-transparent < 128 -> dropped to clear
                elif x < 4:
                    row.append(OFF_COLOUR + (200,))  # semi-transparent >= 128 -> opaque + snapped
                else:
                    row.append(STAR_GOLD + (255,))   # already on-palette
            rows.append(row)

        raw = self.d / "fixture.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-001_test_v01_20261208T000000Z",
            self.checker,
            canvas=(4, 4),
            palette_mode="core",
            margin=(0, 0, 0, 0),
            downscale_mode="area",
            contrast_boost=0.0,
            outline="off",
        )
        self.assertEqual(res["status"], "pass", res)
        out_path = Path(res["review_file"])
        self.assertTrue(out_path.is_file())

        w, h, out_rows = pc.read_png(out_path)
        self.assertEqual((w, h), (4, 4))
        self.assertEqual(out_rows[0][0][3], 0)      # dropped semi-transparent alpha
        self.assertEqual(out_rows[0][1][3], 255)    # quantised to fully opaque
        self.assertFalse(ag.has_semi_transparent_pixels(out_rows))
        self.assertEqual(self.checker.check_file(out_path)["status"], "pass")

    def test_chroma_key_on_noisy_magenta_jpeg_like_image_with_despill(self):
        # Synthetic 16x16 opaque (alpha=255, JPEG-like) image:
        # - noisy magenta background (within RGB distance 60 of #FF00FF)
        # - 1 px magenta-spilled dark-grey fringe around a 6x6 subject
        # - real interior red cloak pixel and gold pixel
        noisy_bg = [
            (255, 0, 255, 255),
            (242, 18, 246, 255),   # dist ~24
            (225, 32, 228, 255),   # dist ~51 <= 60
        ]
        fringe = (104, 28, 108, 255)    # 30% magenta blended with dark grey (40,40,45)
        cloak_red = (160, 30, 35, 255)  # real red cloak, minimal magenta spill
        rows = []
        for y in range(16):
            row = []
            for x in range(16):
                if 5 <= x <= 10 and 5 <= y <= 10:
                    if x in (5, 10) or y in (5, 10):
                        row.append(fringe)
                    elif x == 7 and y == 7:
                        row.append(cloak_red)
                    else:
                        row.append(STAR_GOLD + (255,))
                else:
                    row.append(noisy_bg[(x + y) % len(noisy_bg)])
            rows.append(row)

        keyed, stats = ag.chroma_key_rows(
            rows, (255, 0, 255), tolerance=60.0, despill=True, mode="exact"
        )
        self.assertTrue(stats["enabled"])
        self.assertEqual(stats["mode"], "exact")
        self.assertEqual(stats["pixels_keyed"], 16 * 16 - 36)
        self.assertGreater(stats["pixels_despilled"], 0)

        # Background is fully transparent.
        self.assertEqual(keyed[0][0][3], 0)
        self.assertEqual(keyed[4][4][3], 0)

        # Fringe pixel was despilled: R and B pulled down to ~G (neutral dark, not rose/red).
        fr, fg, fb, fa = keyed[5][5]
        self.assertEqual(fa, 255)
        self.assertEqual((fr, fg, fb), (28, 28, 32))

        # Interior red cloak and gold pixels are untouched.
        self.assertEqual(keyed[7][7], cloak_red)
        self.assertEqual(keyed[8][8], STAR_GOLD + (255,))

        # Custom key colour and tight tolerance are respected in exact mode.
        green_rows = [[(0, 250, 5, 255), (0, 200, 40, 255), STAR_GOLD + (255,)]]
        g_keyed, _ = ag.chroma_key_rows(
            green_rows, (0, 255, 0), tolerance=20.0, despill=False, mode="exact"
        )
        self.assertEqual(g_keyed[0][0][3], 0)
        self.assertEqual(g_keyed[0][1][3], 255)

    def test_corners_keying_off_magenta_with_flood_fill_and_low_key_warning(self):
        # Noisy off-magenta backgrounds far from #FF00FF (83..161 RGB away):
        # #AE0174 (174, 1, 116), #D31B9D (211, 27, 157), #FC02AC, #EB0379.
        off_magentas = [
            (0xAE, 0x01, 0x74, 255),
            (0xD3, 0x1B, 0x9D, 255),
            (0xFC, 0x02, 0xAC, 255),
            (0xEB, 0x03, 0x79, 255),
        ]
        # 16x16 sprite: off-magenta exterior, 1px muted-magenta fringe (90,48,92),
        # opaque gold armour ring, and interior pink jewel (#FF00FF / #D31B9D) inside the armour.
        fringe = (90, 48, 92, 255)
        interior_pink = (0xD3, 0x1B, 0x9D, 255)
        rows = []
        for y in range(16):
            row = []
            for x in range(16):
                if 7 <= x <= 8 and 7 <= y <= 8:
                    row.append(interior_pink)  # enclosed interior pink must survive flood-fill
                elif 5 <= x <= 10 and 5 <= y <= 10:
                    row.append(STAR_GOLD + (255,))
                elif 4 <= x <= 11 and 4 <= y <= 11:
                    row.append(fringe)  # touches keyed border -> gets despilled
                else:
                    row.append(off_magentas[(x + y) % len(off_magentas)])
            rows.append(row)

        keyed, stats = ag.chroma_key_rows(rows, (255, 0, 255), tolerance=60.0, despill=True, mode="corners")
        self.assertEqual(stats["mode"], "corners")
        self.assertEqual(stats["pixels_keyed"], 16 * 16 - 64)  # all exterior off-magenta keyed
        self.assertEqual(keyed[0][0][3], 0)
        self.assertEqual(keyed[3][3][3], 0)
        # Interior pink enclosed by the subject is preserved by border flood-fill!
        self.assertEqual(keyed[7][7], interior_pink)
        self.assertEqual(keyed[8][8], interior_pink)
        # Fringe touching keyed pixels was despilled (R, B reduced to G=48).
        self.assertEqual(keyed[4][4], (48, 48, 50, 255))

        # Sprite shot with <5% keyed pixels emits a warning in postprocess_image & report.
        solid_rows = [[STAR_GOLD + (255,) for _ in range(16)] for _ in range(16)]
        raw = self.d / "unkeyed_sprite.png"
        raw.write_bytes(make_rgba_png_bytes(solid_rows))
        review_dir = self.d / "review"
        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-001_unkeyed_v01_20261208T000000Z",
            self.checker,
            canvas=(16, 16),
            palette_mode="core",
            diamond_mask=False,
        )
        self.assertEqual(res["status"], "pass")
        self.assertEqual(res["chroma_key"]["pixels_keyed"], 0)
        self.assertEqual(res["chroma_key"]["pixels_despilled"], 0)
        self.assertTrue(any("< 5%" in w for w in res["warnings"]), res["warnings"])

    def test_despill_never_touches_unkeyed_images_or_far_interior(self):
        # Image with zero keyable pixels but lots of purplish/pinkish tones -> 0 keyed, 0 despilled.
        purple = (130, 75, 135, 255)  # S=0.44 (not in magenta HSV band), dist > 60 from #FF00FF
        rows = [[purple for _ in range(12)] for _ in range(12)]
        out, stats = ag.chroma_key_rows(rows, (255, 0, 255), tolerance=60.0, despill=True, mode="corners")
        self.assertEqual(stats["pixels_keyed"], 0)
        self.assertEqual(stats["pixels_despilled"], 0)
        self.assertEqual(out, rows)

        # Also verify in exact mode: 0 keyed -> 0 despilled even for near-key fringe colours.
        near_pink = (180, 50, 180, 255)  # dist ~117 > 60
        rows2 = [[near_pink for _ in range(8)] for _ in range(8)]
        out2, stats2 = ag.chroma_key_rows(rows2, (255, 0, 255), tolerance=60.0, despill=True, mode="exact")
        self.assertEqual(stats2["pixels_keyed"], 0)
        self.assertEqual(stats2["pixels_despilled"], 0)
        self.assertEqual(out2, rows2)

        # When border IS keyed, interior purple >2 px away from keyed pixels is NOT despilled.
        rows3 = [[(255, 0, 255, 255) for _ in range(12)] for _ in range(12)]
        for y in range(2, 10):
            for x in range(2, 10):
                rows3[y][x] = purple
        out3, stats3 = ag.chroma_key_rows(rows3, (255, 0, 255), tolerance=60.0, despill=True, mode="corners")
        self.assertGreater(stats3["pixels_keyed"], 0)
        self.assertGreater(stats3["pixels_despilled"], 0)
        # Pixel (2, 2) touches keyed border -> despilled; pixel (5, 5) is 3 px inside -> untouched!
        self.assertNotEqual(out3[2][2], purple)
        self.assertEqual(out3[5][5], purple)

    def test_area_average_downscale_ignores_transparent_rgb(self):
        # 4x4 block -> 2x2 target:
        # Top-left 2x2 block: 3 opaque white (200, 100, 50) + 1 transparent black (0, 0, 0, 0).
        # Opaque-only RGB average must stay (200, 100, 50), alpha average = round(3*255/4) = 191.
        # Top-right 2x2 block: 1 opaque (200, 100, 50) + 3 transparent -> alpha = round(255/4) = 64.
        # Bottom-left 2x2 block: 2 of (100, 0, 0, 255) + 2 of (0, 200, 0, 255) -> (50, 100, 0, 255).
        # Bottom-right 2x2 block: all transparent -> (0, 0, 0, 0).
        c = (200, 100, 50, 255)
        t = (0, 0, 0, 0)
        r_px = (100, 0, 0, 255)
        g_px = (0, 200, 0, 255)
        rows = [
            [c, c, c, t],
            [c, t, t, t],
            [r_px, g_px, t, t],
            [r_px, g_px, t, t],
        ]
        out = ag.downscale_area(4, 4, rows, 2, 2)
        self.assertEqual(out[0][0], (200, 100, 50, 191))
        self.assertEqual(out[0][1], (200, 100, 50, 64))
        self.assertEqual(out[1][0], (50, 100, 0, 255))
        self.assertEqual(out[1][1], (0, 0, 0, 0))

        # After binary alpha quantisation (threshold 128), top-left stays opaque, top-right drops.
        q = ag.quantise_alpha(out, threshold=128)
        self.assertEqual(q[0][0], (200, 100, 50, 255))
        self.assertEqual(q[0][1], (0, 0, 0, 0))

    def test_dominant_downscale_keeps_thin_bright_accent_and_contrast_boost(self):
        # 8x8 dark VOID_INK block with a 1-px-wide bright STAR_GOLD stripe at x=2
        # (half of target column tx=1 when downscaling 8x8 -> 4x4).
        # Area averaging averages VOID_INK + STAR_GOLD into muddy mid-brown (losing STAR_GOLD),
        # while dominant downscale snaps first and tie-breaks toward higher contrast vs VOID_INK.
        rows = [[VOID_INK + (255,) for _ in range(8)] for _ in range(8)]
        for y in range(8):
            rows[y][2] = STAR_GOLD + (255,)

        area_out = ag.downscale_area(8, 8, rows, 4, 4)
        area_snapped, _ = ag.snap_rows_to_palette(self.checker, area_out, palette_mode="core")
        area_colours = {px[:3] for row in area_snapped for px in row if px[3] > 0}
        self.assertNotIn(STAR_GOLD, area_colours)

        dom_out = ag.downscale_dominant(8, 8, rows, 4, 4, self.checker, palette_mode="core")
        dom_colours = {px[:3] for row in dom_out for px in row if px[3] > 0}
        self.assertIn(STAR_GOLD, dom_colours)
        self.assertEqual(dom_out[0][1][:3], STAR_GOLD)

        # Contrast boost leaves flat regions unchanged and lifts local highlight contrast.
        boosted = ag.contrast_boost_rows(rows, strength=0.35)
        self.assertEqual(boosted[0][6], VOID_INK + (255,))   # flat dark region unchanged
        self.assertGreater(boosted[3][2][0], STAR_GOLD[0])   # bright stripe lifted

    def test_outline_full_and_selective_variants(self):
        # 5x5 canvas with 2 opaque pixels in the centre:
        # (2, 1) is bright STAR_GOLD (L ~0.76 >= 0.35)
        # (2, 3) is dark VOID_INK (L ~0.13 < 0.35)
        rows = [[(0, 0, 0, 0) for _ in range(5)] for _ in range(5)]
        rows[1][2] = STAR_GOLD + (255,)
        rows[3][2] = VOID_INK + (255,)

        darkest = ag.darkest_core_rgb(self.checker)
        self.assertEqual(darkest, VOID_INK)

        # Full outline adds 1px darkest-core pixels on all 4-adjacent transparent pixels only.
        full_rows, full_stats = ag.apply_outline(rows, self.checker, mode="full")
        self.assertEqual(full_stats["mode"], "full")
        self.assertEqual(full_rows[0][2], darkest + (255,))  # north of (2,1)
        self.assertEqual(full_rows[1][1], darkest + (255,))  # west of (2,1)
        self.assertEqual(full_rows[1][3], darkest + (255,))  # east of (2,1)
        self.assertEqual(full_rows[2][2], darkest + (255,))  # between (2,1) and (2,3)
        self.assertEqual(full_rows[4][2], darkest + (255,))  # south of (2,3)
        self.assertEqual(full_rows[0][0][3], 0)              # diagonal corner stays clear
        self.assertEqual(full_rows[0][1][3], 0)              # diagonal of (2,1) stays clear

        # Selective outline outlines around bright STAR_GOLD (2,1) but NOT dark VOID_INK (2,3).
        sel_rows, sel_stats = ag.apply_outline(
            rows, self.checker, mode="selective", lightness_threshold=0.35
        )
        self.assertEqual(sel_stats["mode"], "selective")
        self.assertEqual(sel_rows[0][2], darkest + (255,))   # touches bright (2,1)
        self.assertEqual(sel_rows[1][1], darkest + (255,))   # touches bright (2,1)
        self.assertEqual(sel_rows[2][2], darkest + (255,))   # touches bright (2,1)
        self.assertEqual(sel_rows[3][1][3], 0)               # only touches dark (2,3) -> clear
        self.assertEqual(sel_rows[3][3][3], 0)               # only touches dark (2,3) -> clear
        self.assertEqual(sel_rows[4][2][3], 0)               # only touches dark (2,3) -> clear

    def test_tile_dither_preserves_multi_colour_texture_and_low_key_tile_warning(self):
        # Synthetic 32x16 textured grass tile with subtle variation inside one swatch's
        # Voronoi cell (around (82, 86, 58) -> Grass Mid #56593B): flat snapping collapses
        # to 1 colour, while Bayer 4x4 dithering across the dominant ramp produces >= 2.
        rows = []
        for y in range(16):
            row = []
            for x in range(32):
                delta = ((x * 3 + y * 5) % 5) - 2
                row.append((82 + delta, 86 + delta, 58 + delta, 255))
            rows.append(row)

        raw = self.d / "textured_tile.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        flat_res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-002_day_flat_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
            tile_texture="flat",
        )
        self.assertEqual(flat_res["status"], "pass")
        self.assertEqual(flat_res["palette_check"]["colours_used"], 1)

        dither_res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-002_day_dither_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
            tile_texture="dither",
        )
        self.assertEqual(dither_res["status"], "pass")
        self.assertGreaterEqual(dither_res["palette_check"]["colours_used"], 2)
        self.assertEqual(dither_res["snap"]["mode"], "dither")
        # Solid tile had 0% keyed -> floor tile < 20% keying warning must fire.
        self.assertTrue(any("< 20%" in w for w in dither_res["warnings"]), dither_res["warnings"])

        # A tile with magenta outside the diamond (~50% keyed >= 20%) produces NO keying warning.
        masked_rows = [
            [(255, 0, 255, 255) if (abs(2 * x + 1 - 32) * 16 + abs(2 * y + 1 - 16) * 32 > 512) else rows[y][x]
             for x in range(32)]
            for y in range(16)
        ]
        raw_keyed = self.d / "keyed_tile.png"
        raw_keyed.write_bytes(make_rgba_png_bytes(masked_rows))
        keyed_res = ag.postprocess_image(
            raw_keyed,
            review_dir,
            "SL-002_day_keyed_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
            tile_texture="dither",
        )
        self.assertEqual(keyed_res["status"], "pass")
        self.assertFalse(any("< 20%" in w for w in keyed_res["warnings"]), keyed_res["warnings"])

    def test_selective_outline_default_and_character_reference_outputs(self):
        self.assertEqual(ag.default_outline_for_canvas((32, 32), diamond_mask=False), "selective")
        self.assertEqual(ag.default_outline_for_canvas((64, 64), diamond_mask=False), "full")
        self.assertEqual(ag.default_outline_for_canvas((32, 16), diamond_mask=True), "off")

        # 64x64 synthetic character on #FF00FF background -> 32x32 preview + 128x128 & 64x64 refs.
        rows = [[(255, 0, 255, 255) for _ in range(64)] for _ in range(64)]
        for y in range(10, 58):
            for x in range(20, 44):
                rows[y][x] = STAR_GOLD + (255,)
        raw = self.d / "char_raw.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-001_facing-se_frame-00_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 32),
            palette_mode="core",
            category="char",
        )
        self.assertEqual(res["status"], "pass", res)
        self.assertTrue(res["preview"])
        self.assertEqual(res["role"], "preview")
        self.assertEqual(res["outline"]["mode"], "selective")
        self.assertEqual(len(res["reference_files"]), 2)
        ref_sizes = sorted(pc.read_png(Path(p))[:2] for p in res["reference_files"])
        self.assertEqual(ref_sizes, [(64, 64), (128, 128)])
        for ref_path in res["reference_files"]:
            self.assertEqual(self.checker.check_file(Path(ref_path))["status"], "pass")

    def test_ramp_constraint_and_off_ramp_dominant_warning(self):
        # Grey-blue Cut stone pixels (#404C53 Cold Ashlar) inside a night grass tile
        # declaring ramp=["night_greens"]: unconstrained dominant ramp is Cut stone -> warns,
        # and output is strictly constrained to Conifer greens / Meadow and grass + core darks.
        cold_ashlar = (0x40, 0x4C, 0x53, 255)
        rows = [
            [(255, 0, 255, 255) if (abs(2 * x + 1 - 32) * 16 + abs(2 * y + 1 - 16) * 32 > 512) else cold_ashlar
             for x in range(32)]
            for y in range(16)
        ]
        raw = self.d / "stone_night_tile.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-002_night_v02_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="night",
            diamond_mask=True,
            ramp=["night_greens"],
        )
        self.assertEqual(res["status"], "pass", res)
        self.assertTrue(
            any("Cut stone" in w and "outside declared ramp" in w for w in res["warnings"]),
            res["warnings"],
        )
        allowed_hexes, _ = ag.resolve_ramp_hexes(
            self.checker, ["night_greens"], palette_mode="night", respect_mode=True
        )
        _, _, out_rows = pc.read_png(Path(res["review_file"]))
        used_hexes = {
            "#%02X%02X%02X" % px[:3]
            for row in out_rows
            for px in row
            if px[3] > 0
        }
        self.assertTrue(used_hexes and used_hexes <= allowed_hexes, (used_hexes, allowed_hexes))

    def test_content_fit_bottom_anchored_and_centred_with_margin(self):
        # 64x64 image with a 16x32 opaque sprite floating near the top-left on transparent bg.
        # Target 32x32 with default margin (top=1, right=1, bottom=0, left=1) -> avail 30x31.
        # Aspect ratio 1:2 -> scaled to 16x31 (round(16 * 31/32) = 16, height = 31).
        # Bottom-anchored (y=1..31 so feet touch row 31) and horizontally centred (x=8..23).
        rows = [[(0, 0, 0, 0) for _ in range(64)] for _ in range(64)]
        for y in range(4, 36):
            for x in range(6, 22):
                rows[y][x] = STAR_GOLD + (255,)

        fitted, info = ag.fit_content_to_canvas(rows, 32, 32, diamond_mask=False, margin=(1, 1, 0, 1))
        self.assertEqual(info["bbox"], [6, 4, 21, 35])
        fit_w, fit_h = info["fitted_size"]
        self.assertEqual(fit_h, 31)
        self.assertEqual(fit_w, 16)
        self.assertEqual(info["offset"], [8, 1])

        # Top margin row 0 is completely transparent.
        self.assertTrue(all(px[3] == 0 for px in fitted[0]))
        # Feet touch bottom row (row 31), centred at x=8..23.
        self.assertEqual(fitted[31][7][3], 0)
        self.assertEqual(fitted[31][8][3], 255)
        self.assertEqual(fitted[31][23][3], 255)
        self.assertEqual(fitted[31][24][3], 0)

        # Floor tile fit fills the full 32x16 canvas before masking.
        tile_rows = [[(0, 0, 0, 0) for _ in range(64)] for _ in range(32)]
        for y in range(8, 24):
            for x in range(16, 48):
                tile_rows[y][x] = STAR_GOLD + (255,)
        tile_fitted, tile_info = ag.fit_content_to_canvas(tile_rows, 32, 16, diamond_mask=True)
        self.assertEqual(tile_info["fitted_size"], [32, 16])
        self.assertEqual(tile_info["offset"], [0, 0])
        self.assertTrue(all(px[3] == 255 for row in tile_fitted for px in row))

    def test_diamond_mask_clips_32x16_corners(self):
        rows = [[STAR_GOLD + (255,) for _ in range(32)] for _ in range(16)]
        raw = self.d / "tile.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-002_day_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
        )
        self.assertEqual(res["status"], "pass", res)
        _, _, out_rows = pc.read_png(Path(res["review_file"]))

        # Art director's 2:1 diamond: 2 px north/south tips (x=15..16),
        # width grows by 4 px per row (2, 6, 10, 14, 18, 22, 26, 30) and mirrors.
        expected_widths = [2, 6, 10, 14, 18, 22, 26, 30, 30, 26, 22, 18, 14, 10, 6, 2]
        actual_widths = [sum(1 for px in row if px[3] == 255) for row in out_rows]
        self.assertEqual(actual_widths, expected_widths)
        self.assertEqual(sum(actual_widths), 256)

        # Row 0 and row 15 cover x=15..16 only.
        self.assertEqual([x for x, px in enumerate(out_rows[0]) if px[3] == 255], [15, 16])
        self.assertEqual([x for x, px in enumerate(out_rows[15]) if px[3] == 255], [15, 16])
        # Rows 7 and 8 cover x=1..30.
        self.assertEqual([x for x, px in enumerate(out_rows[7]) if px[3] == 255], list(range(1, 31)))
        self.assertEqual([x for x, px in enumerate(out_rows[8]) if px[3] == 255], list(range(1, 31)))

    def test_failed_candidate_not_kept_in_review_dir(self):
        rows = [[HOT_PINK + (255,), VOID_INK + (255,)]]
        raw = self.d / "bad.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-001_bad",
            self.checker,
            canvas=(2, 1),
            palette_mode="core",
            chroma_key=None,
            max_delta=0.001,  # refuses to snap hot pink, so palette_check must fail
        )
        self.assertEqual(res["status"], "fail")
        self.assertIsNone(res["review_file"])
        self.assertFalse((review_dir / "SL-001_bad.png").exists())

    def test_tile_default_dominant_keeps_multi_colour_grass_and_low_colour_warning(self):
        # 64x32 noisy green tile with 3 Basin Green tones mixed in small 2x2 clumps:
        # Shade (#2D4C19), Mid (#4F681E), Lit (#74852C), Highlight (#929B2E).
        # Area averaging averages each 2x2 block toward Mid/Lit, flattening colours,
        # whereas default dominant downscale preserves >= 3 distinct Basin Green swatches.
        bg_shade = (0x2D, 0x4C, 0x19, 255)
        bg_mid = (0x4F, 0x68, 0x1E, 255)
        bg_lit = (0x74, 0x85, 0x2C, 255)
        bg_hi = (0x92, 0x9B, 0x2E, 255)
        rows = []
        for y in range(32):
            row = []
            for x in range(64):
                # Inside 64x32 diamond -> noisy grass clumps; outside -> #FF00FF.
                if abs(2 * x + 1 - 64) * 32 + abs(2 * y + 1 - 32) * 64 > 64 * 32:
                    row.append((255, 0, 255, 255))
                else:
                    bx, by = x // 2, y // 2
                    cell_kind = (bx + by) % 4
                    if cell_kind == 0:
                        # 3 shade + 1 hi -> dominant picks shade, area blends toward mid
                        row.append(bg_hi if (x % 2 == 1 and y % 2 == 1) else bg_shade)
                    elif cell_kind == 1:
                        # 3 mid + 1 lit -> dominant picks mid
                        row.append(bg_lit if (x % 2 == 1 and y % 2 == 1) else bg_mid)
                    elif cell_kind == 2:
                        # 3 lit + 1 shade -> dominant picks lit, area blends toward mid
                        row.append(bg_shade if (x % 2 == 1 and y % 2 == 1) else bg_lit)
                    else:
                        # 3 hi + 1 shade -> dominant picks hi, area blends toward lit
                        row.append(bg_shade if (x % 2 == 1 and y % 2 == 1) else bg_hi)
            rows.append(row)

        raw = self.d / "noisy_grass_tile.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-002_day_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
            ramp=["basin_green"],
        )
        self.assertEqual(res["status"], "pass", res)
        self.assertEqual(res["downscale_mode"], "dominant")
        self.assertEqual(res["contrast_boost"], 0.0)
        self.assertGreaterEqual(res["palette_check"]["colours_used"], 3)
        self.assertFalse(any("distinct colour" in w for w in res["warnings"]), res["warnings"])

        # A flat 1-colour tile triggers both low-colour (<3) and >85% single-colour warnings.
        flat_rows = [
            [(255, 0, 255, 255) if (abs(2 * x + 1 - 32) * 16 + abs(2 * y + 1 - 16) * 32 > 512) else bg_lit
             for x in range(32)]
            for y in range(16)
        ]
        flat_raw = self.d / "flat_grass_tile.png"
        flat_raw.write_bytes(make_rgba_png_bytes(flat_rows))
        flat_res = ag.postprocess_image(
            flat_raw,
            review_dir,
            "SL-002_day_flat_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
            ramp=["basin_green"],
        )
        self.assertEqual(flat_res["status"], "pass")
        self.assertTrue(any("< 3" in w for w in flat_res["warnings"]), flat_res["warnings"])
        self.assertTrue(any("> 85%" in w for w in flat_res["warnings"]), flat_res["warnings"])

    def test_off_ramp_share_warning_lists_colours_above_threshold(self):
        # 32x16 diamond tile: ~75% Basin Green Lit (#74852C) + ~25% Cut stone Cold Ashlar (#404C53).
        # Even though Basin Green is dominant, >10% is off-ramp -> must warn and list Cold Ashlar.
        bg_lit = (0x74, 0x85, 0x2C, 255)
        cold_ashlar = (0x40, 0x4C, 0x53, 255)
        rows = []
        for y in range(16):
            row = []
            for x in range(32):
                if abs(2 * x + 1 - 32) * 16 + abs(2 * y + 1 - 16) * 32 > 512:
                    row.append((255, 0, 255, 255))
                elif y < 6:
                    row.append(cold_ashlar)
                else:
                    row.append(bg_lit)
            rows.append(row)

        raw = self.d / "partial_off_ramp.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-002_day_offramp_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
            ramp=["basin_green"],
            off_ramp_warn_share=0.10,
        )
        self.assertEqual(res["status"], "pass", res)
        self.assertGreater(res["off_ramp"]["share"], 0.10)
        self.assertTrue(
            any("Cold Ashlar" in w and "Cut stone" in w and "x" in w for w in res["warnings"]),
            res["warnings"],
        )

    def test_references_skipped_for_tiles_and_non_char_shots(self):
        bg_lit = (0x74, 0x85, 0x2C, 255)
        rows = [
            [(255, 0, 255, 255) if (abs(2 * x + 1 - 32) * 16 + abs(2 * y + 1 - 16) * 32 > 512) else bg_lit
             for x in range(32)]
            for y in range(16)
        ]
        raw = self.d / "tile_no_refs.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        # Passing reference_sizes on a tile or non-char shot without allow_non_char_refs skips refs.
        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-002_day_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
            category="tile",
            reference_sizes=[(128, 128), (64, 64)],
        )
        self.assertEqual(res["status"], "pass")
        self.assertEqual(res["reference_files"], [])
        self.assertEqual(list(review_dir.glob("*_ref_*.png")), [])

    def test_legacy_sidecar_infers_character_for_32x32_and_sheet_lookup(self):
        raw_dir = self.d / "raw"
        raw_dir.mkdir()
        review_dir = self.d / "review"

        # Legacy 32x32 non-diamond sidecar with NO category and NO reference_sizes.
        char_rows = [[(255, 0, 255, 255) for _ in range(32)] for _ in range(32)]
        for y in range(6, 30):
            for x in range(10, 22):
                char_rows[y][x] = STAR_GOLD + (255,)
        char_raw = raw_dir / "SL-001_legacy_v01_20261208T180000Z.png"
        char_raw.write_bytes(make_rgba_png_bytes(char_rows))
        char_raw.with_suffix(".json").write_text(
            json.dumps({
                "sl_id": "SL-001",
                "target_canvas": [32, 32],
                "palette_mode": "core",
                "diamond_mask": False,
            }),
            encoding="utf-8",
        )

        # Legacy tile sidecar (32x16 diamond, no category) must NOT get references.
        tile_rows = [
            [(255, 0, 255, 255) if (abs(2 * x + 1 - 32) * 16 + abs(2 * y + 1 - 16) * 32 > 512) else (0x74, 0x85, 0x2C, 255)
             for x in range(32)]
            for y in range(16)
        ]
        tile_raw = raw_dir / "SL-002_legacy_day_v01_20261208T180000Z.png"
        tile_raw.write_bytes(make_rgba_png_bytes(tile_rows))
        tile_raw.with_suffix(".json").write_text(
            json.dumps({
                "sl_id": "SL-002",
                "target_canvas": [32, 16],
                "palette_mode": "day",
                "diamond_mask": True,
            }),
            encoding="utf-8",
        )

        buf = io.StringIO()
        with redirect_stdout(buf):
            code = ag.main([
                "postprocess",
                str(raw_dir),
                "--review-dir", str(review_dir),
                "--reference-sizes", "128x128,64x64",
                "--json",
            ])
        self.assertEqual(code, 0)
        out = json.loads(buf.getvalue())
        by_sl = {r["sl_id"]: r for r in out["results"]}
        self.assertTrue(by_sl["SL-001"]["preview"])
        self.assertEqual(len(by_sl["SL-001"]["reference_files"]), 2)
        self.assertFalse(by_sl["SL-002"]["preview"])
        self.assertEqual(by_sl["SL-002"]["reference_files"], [])

        # Sheet lookup helper infers 'char' even for non-32x32 canvases.
        sheet = ag.load_prompt_sheet(EXAMPLE_SHEET)
        self.assertEqual(
            ag.infer_category_from_sidecar({"sl_id": "SL-001"}, canvas=(48, 48), diamond_mask=False, sheet=sheet),
            "char",
        )
        # Legacy diamond tile infers 'tile' category even without sidecar category.
        self.assertEqual(
            ag.infer_category_from_sidecar({}, canvas=(32, 16), diamond_mask=True),
            "tile",
        )
        self.assertEqual(by_sl["SL-001"]["category"], "char")
        self.assertEqual(by_sl["SL-002"]["category"], "tile")

    def test_legacy_sidecar_downscale_explicit_flag_and_cli_override_and_ramp(self):
        raw_dir = self.d / "raw"
        raw_dir.mkdir()
        review_dir = self.d / "review"

        # 64x32 noisy green tile with 3 Basin Green clumps + 25% Cut stone strip (off-ramp).
        bg_shade = (0x2D, 0x4C, 0x19, 255)
        bg_mid = (0x4F, 0x68, 0x1E, 255)
        bg_lit = (0x74, 0x85, 0x2C, 255)
        bg_hi = (0x92, 0x9B, 0x2E, 255)
        cold_ashlar = (0x40, 0x4C, 0x53, 255)
        rows = []
        for y in range(32):
            row = []
            for x in range(64):
                if abs(2 * x + 1 - 64) * 32 + abs(2 * y + 1 - 32) * 64 > 64 * 32:
                    row.append((255, 0, 255, 255))
                elif y < 11:
                    row.append(cold_ashlar)
                else:
                    bx, by = x // 2, y // 2
                    cell_kind = (bx + by) % 4
                    if cell_kind == 0:
                        row.append(bg_hi if (x % 2 == 1 and y % 2 == 1) else bg_shade)
                    elif cell_kind == 1:
                        row.append(bg_lit if (x % 2 == 1 and y % 2 == 1) else bg_mid)
                    elif cell_kind == 2:
                        row.append(bg_shade if (x % 2 == 1 and y % 2 == 1) else bg_lit)
                    else:
                        row.append(bg_shade if (x % 2 == 1 and y % 2 == 1) else bg_hi)
            rows.append(row)

        # Legacy tile sidecar from before #81: stores downscale_mode="area" WITHOUT downscale_explicit,
        # and has no category or ramp.
        legacy_raw = raw_dir / "SL-002_day_legacy_v01_20261208T190000Z.png"
        legacy_raw.write_bytes(make_rgba_png_bytes(rows))
        legacy_raw.with_suffix(".json").write_text(
            json.dumps({
                "sl_id": "SL-002",
                "target_canvas": [32, 16],
                "palette_mode": "day",
                "diamond_mask": True,
                "downscale_mode": "area",
            }),
            encoding="utf-8",
        )

        # Explicit sidecar with downscale_explicit=True should honour "area".
        explicit_raw = raw_dir / "SL-002_day_explicit_v01_20261208T190000Z.png"
        explicit_raw.write_bytes(make_rgba_png_bytes(rows))
        explicit_raw.with_suffix(".json").write_text(
            json.dumps({
                "sl_id": "SL-002",
                "category": "tile",
                "target_canvas": [32, 16],
                "palette_mode": "day",
                "diamond_mask": True,
                "downscale_mode": "area",
                "downscale_explicit": True,
            }),
            encoding="utf-8",
        )

        # Run postprocess with --ramp basin_green,golden_grass: legacy sidecar gets dominant,
        # explicit sidecar stays area, both get category="tile" and off-ramp warning for Cold Ashlar.
        buf = io.StringIO()
        with redirect_stdout(buf):
            code = ag.main([
                "postprocess",
                str(raw_dir),
                "--review-dir", str(review_dir),
                "--ramp", "basin_green,golden_grass",
                "--json",
            ])
        self.assertEqual(code, 0)
        out = json.loads(buf.getvalue())
        by_stem = {r["stem"]: r for r in out["results"]}
        leg = by_stem["SL-002_day_legacy_v01_20261208T190000Z"]
        exp = by_stem["SL-002_day_explicit_v01_20261208T190000Z"]

        self.assertEqual(leg["downscale_mode"], "dominant")
        self.assertEqual(leg["category"], "tile")
        self.assertTrue(any("Cold Ashlar" in w for w in leg["warnings"]), leg["warnings"])

        self.assertEqual(exp["downscale_mode"], "area")
        self.assertEqual(exp["category"], "tile")

        # --downscale area overrides legacy sidecar to area.
        review_dir2 = self.d / "review2"
        buf2 = io.StringIO()
        with redirect_stdout(buf2):
            code2 = ag.main([
                "postprocess",
                str(legacy_raw),
                "--review-dir", str(review_dir2),
                "--downscale", "area",
                "--ramp", "basin_green",
                "--json",
            ])
        self.assertEqual(code2, 0)
        out2 = json.loads(buf2.getvalue())
        self.assertEqual(out2["results"][0]["downscale_mode"], "area")

    def test_dominant_downscale_falls_back_to_area_below_min_tile_colours(self):
        # 64x32 tile where every 2x2 block has 3 pixels of Basin Green Mid and 1 pixel of
        # either Shade, Lit, or Highlight (so dominant always picks Mid -> 1 colour < 3,
        # triggering fallback to area downscale and noting it in the report).
        bg_shade = (0x2D, 0x4C, 0x19, 255)
        bg_mid = (0x4F, 0x68, 0x1E, 255)
        bg_hi = (0x92, 0x9B, 0x2E, 255)
        rows = []
        for y in range(32):
            row = []
            for x in range(64):
                if abs(2 * x + 1 - 64) * 32 + abs(2 * y + 1 - 32) * 64 > 64 * 32:
                    row.append((255, 0, 255, 255))
                elif x % 2 == 1 and y % 2 == 1:
                    row.append(bg_hi if ((x // 2) % 2 == 0) else bg_shade)
                else:
                    row.append(bg_mid)
            rows.append(row)

        raw = self.d / "dominant_collapse_tile.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-002_day_fallback_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
            ramp=["basin_green"],
            min_tile_colours=3,
        )
        self.assertEqual(res["status"], "pass", res)
        self.assertEqual(res["downscale_fallback"], "area")
        self.assertEqual(res["downscale_mode"], "area")
        self.assertTrue(any("fell back to area" in w for w in res["warnings"]), res["warnings"])
        self.assertTrue(any("< 3" in w for w in res["warnings"]), res["warnings"])


class MockedApiAndCliTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_dry_run_needs_no_key_and_writes_nothing(self):
        raw_dir = self.d / "raw"
        review_dir = self.d / "review"
        buf = io.StringIO()
        with mock.patch.dict(os.environ, {}, clear=True):
            with redirect_stdout(buf):
                code = ag.main([
                    "generate",
                    str(EXAMPLE_SHEET),
                    "--sl", "SL-002",
                    "--variants", "2",
                    "--raw-dir", str(raw_dir),
                    "--review-dir", str(review_dir),
                    "--dry-run",
                    "--json",
                ])
        self.assertEqual(code, 0)
        report = json.loads(buf.getvalue())
        self.assertTrue(report["dry_run"])
        self.assertEqual(len(report["requests"]), 2)
        self.assertEqual(report["requests"][0]["endpoint"], ag.XAI_IMAGES_ENDPOINT)
        self.assertEqual(report["requests"][0]["payload"]["model"], ag.DEFAULT_MODEL)
        self.assertEqual(report["requests"][0]["payload"]["n"], 2)
        self.assertFalse(report["requests"][0]["seed_supported"])
        self.assertFalse(raw_dir.exists())
        self.assertFalse(review_dir.exists())

    def test_missing_api_key_fails_clearly(self):
        err = io.StringIO()
        with mock.patch.dict(os.environ, {}, clear=True):
            with redirect_stderr(err):
                code = ag.main(["generate", str(EXAMPLE_SHEET), "--sl", "SL-002"])
        self.assertEqual(code, 2)
        self.assertIn("XAI_API_KEY", err.getvalue())

    def test_generate_end_to_end_with_mocked_b64_api(self):
        fixture_png = make_rgba_png_bytes([
            [OFF_COLOUR + (255,), STAR_GOLD + (255,), OFF_COLOUR + (40,), VOID_INK + (255,)],
            [STAR_GOLD + (255,), OFF_COLOUR + (200,), VOID_INK + (255,), STAR_GOLD + (255,)],
        ])
        b64_png = base64.b64encode(fixture_png).decode("ascii")
        captured_requests = []

        def fake_opener(req, timeout=None):
            captured_requests.append((req.full_url, dict(req.header_items()), json.loads(req.data.decode("utf-8"))))
            resp_body = json.dumps({
                "data": [
                    {"b64_json": b64_png, "mime_type": "image/png", "revised_prompt": "revised test"},
                    {"b64_json": b64_png, "mime_type": "image/png"},
                ],
                "usage": {"total_tokens": 42},
            }).encode("utf-8")
            return _FakeHTTPResponse(resp_body)

        raw_dir = self.d / "raw"
        review_dir = self.d / "review"
        fixed_now = dt.datetime(2026, 12, 8, 14, 30, 22, tzinfo=dt.timezone.utc)
        ap = ag.build_parser()
        args = ap.parse_args([
            "generate",
            str(EXAMPLE_SHEET),
            "--sl", "SL-002",
            "--variation", "day",
            "--variants", "2",
            "--raw-dir", str(raw_dir),
            "--review-dir", str(review_dir),
            "--json",
        ])

        secret = "xai-test-secret-never-log"
        buf = io.StringIO()
        with mock.patch.dict(os.environ, {"XAI_API_KEY": secret}):
            with redirect_stdout(buf):
                code = ag.cmd_generate(args, opener=fake_opener, sleep_fn=lambda _: None, now=fixed_now)

        self.assertEqual(code, 0)
        self.assertNotIn(secret, buf.getvalue())
        self.assertEqual(len(captured_requests), 1)
        url, headers, body = captured_requests[0]
        self.assertEqual(url, ag.XAI_IMAGES_ENDPOINT)
        self.assertEqual(headers.get("Authorization"), f"Bearer {secret}")
        self.assertEqual(body["model"], ag.DEFAULT_MODEL)
        self.assertEqual(body["n"], 2)
        self.assertEqual(body["aspect_ratio"], "2:1")
        self.assertEqual(body["response_format"], "b64_json")

        # Check raw + sidecar files with bare mode token.
        stem1 = "SL-002_day_v01_20261208T143022Z"
        stem2 = "SL-002_day_v02_20261208T143022Z"
        self.assertTrue((raw_dir / f"{stem1}.png").is_file())
        self.assertTrue((raw_dir / f"{stem2}.png").is_file())
        sidecar_text = (raw_dir / f"{stem1}.json").read_text(encoding="utf-8")
        self.assertNotIn(secret, sidecar_text)
        sidecar = json.loads(sidecar_text)
        self.assertEqual(sidecar["sl_id"], "SL-002")
        self.assertEqual(sidecar["styles"], ["core", "day"])
        self.assertEqual(sidecar["model"], ag.DEFAULT_MODEL)
        self.assertIsNone(sidecar["seed"])
        self.assertFalse(sidecar["seed_supported"])
        self.assertEqual(sidecar["revised_prompt"], "revised test")

        # Check review candidates + timestamped reports.
        self.assertTrue((review_dir / f"{stem1}.png").is_file())
        self.assertTrue((review_dir / f"{stem2}.png").is_file())
        rep_json = review_dir / "report-20261208T143022Z.json"
        rep_md = review_dir / "report-20261208T143022Z.md"
        self.assertTrue(rep_json.is_file())
        self.assertTrue(rep_md.is_file())
        rep = json.loads(rep_json.read_text(encoding="utf-8"))
        self.assertEqual(
            rep["totals"],
            {"total": 2, "pass": 2, "fail": 0, "error": 0, "api_requests": 1, "total_cost_usd": 0},
        )

        # A second run with a later timestamp writes a distinct report without overwriting.
        later_now = dt.datetime(2026, 12, 8, 14, 35, 0, tzinfo=dt.timezone.utc)
        buf2 = io.StringIO()
        with mock.patch.dict(os.environ, {"XAI_API_KEY": secret}):
            with redirect_stdout(buf2):
                code2 = ag.cmd_generate(args, opener=fake_opener, sleep_fn=lambda _: None, now=later_now)
        self.assertEqual(code2, 0)
        self.assertTrue(rep_json.is_file())
        self.assertTrue((review_dir / "report-20261208T143500Z.json").is_file())
        self.assertTrue((review_dir / "report-20261208T143500Z.md").is_file())

    def test_mirrored_facings_skip_api_and_flip_horizontally(self):
        # Asymmetric 8x8 sprite on #FF00FF background (left half gold, right half void ink)
        # so horizontal flip is unambiguously verifiable.
        rows = [[(255, 0, 255, 255) for _ in range(8)] for _ in range(8)]
        for y in range(2, 6):
            rows[y][2] = STAR_GOLD + (255,)
            rows[y][3] = STAR_GOLD + (255,)
            rows[y][4] = VOID_INK + (255,)
            rows[y][5] = VOID_INK + (255,)
        b64_png = base64.b64encode(make_rgba_png_bytes(rows)).decode("ascii")

        sheet_path = self.d / "mirror.toml"
        sheet_path.write_text(
            """
[styles.core]
block = "Core pixel art"

[shots.SL-001]
canvas = [8, 8]
palette_mode = "core"
margin = [0, 0, 0, 0]
subject = "Asymmetric knight"
mirror_facings = { sw = "se", ne = "nw" }

[shots.SL-001.variations]
facing = ["se", "sw", "ne", "nw"]
frame = ["00 rest"]
""",
            encoding="utf-8",
        )

        api_calls = []

        def fake_opener(req, timeout=None):
            body = json.loads(req.data.decode("utf-8"))
            api_calls.append(body)
            resp_body = json.dumps({
                "data": [{"b64_json": b64_png, "mime_type": "image/png"}],
                "usage": {"cost_usd": 0.05},
            }).encode("utf-8")
            return _FakeHTTPResponse(resp_body)

        raw_dir = self.d / "raw"
        review_dir = self.d / "review"
        fixed_now = dt.datetime(2026, 12, 8, 15, 0, 0, tzinfo=dt.timezone.utc)
        ap = ag.build_parser()
        args = ap.parse_args([
            "generate",
            str(sheet_path),
            "--raw-dir", str(raw_dir),
            "--review-dir", str(review_dir),
            "--json",
        ])

        buf = io.StringIO()
        with mock.patch.dict(os.environ, {"XAI_API_KEY": "test-key"}):
            with redirect_stdout(buf):
                code = ag.cmd_generate(args, opener=fake_opener, sleep_fn=lambda _: None, now=fixed_now)
        self.assertEqual(code, 0)

        # Only 2 API calls (se and nw), NOT 4!
        self.assertEqual(len(api_calls), 2)

        se_path = review_dir / "SL-001_facing-se_frame-00_v01_20261208T150000Z.png"
        sw_path = review_dir / "SL-001_facing-sw_frame-00_v01_20261208T150000Z.png"
        self.assertTrue(se_path.is_file())
        self.assertTrue(sw_path.is_file())
        _, _, se_rows = pc.read_png(se_path)
        _, _, sw_rows = pc.read_png(sw_path)
        self.assertEqual(sw_rows, ag.flip_rows_horizontal(se_rows))
        self.assertNotEqual(sw_rows, se_rows)

        sw_sidecar = json.loads((raw_dir / "SL-001_facing-sw_frame-00_v01_20261208T150000Z.json").read_text(encoding="utf-8"))
        self.assertTrue(sw_sidecar["mirrored"])
        self.assertTrue(sw_sidecar["review_only"])
        self.assertEqual(sw_sidecar["mirror_of"], "se")
        self.assertIn(ag.MIRROR_WARNING, sw_sidecar["warnings"])
        self.assertFalse(sw_sidecar["api_call"])
        self.assertEqual(sw_sidecar["request_cost"], 0.0)
        self.assertEqual(sw_sidecar["cost_share_usd"], 0.0)

        rep = json.loads((review_dir / "report-20261208T150000Z.json").read_text(encoding="utf-8"))
        self.assertEqual(rep["totals"]["api_requests"], 2)
        self.assertAlmostEqual(rep["totals"]["total_cost_usd"], 0.10, places=6)
        sw_entry = next(e for e in rep["results"] if e["variation_slug"] == "facing-sw_frame-00")
        self.assertTrue(sw_entry["review_only"])
        self.assertIn(ag.MIRROR_WARNING, sw_entry["warnings"])
        rep_md = (review_dir / "report-20261208T150000Z.md").read_text(encoding="utf-8")
        self.assertIn(ag.MIRROR_WARNING, rep_md)

    def test_cost_accounting_per_request_without_double_counting(self):
        fixture_png = make_rgba_png_bytes([
            [STAR_GOLD + (255,), VOID_INK + (255,)],
            [VOID_INK + (255,), STAR_GOLD + (255,)],
        ])
        b64_png = base64.b64encode(fixture_png).decode("ascii")

        # Two variations: day (n=2, cost_in_usd_ticks=800_000_000 -> $0.08) and
        # night (n=2, cost_usd=0.06 -> $0.06). Total across 2 API requests = $0.14.
        usages = [
            {"cost_in_usd_ticks": 800_000_000, "total_tokens": 100},
            {"cost_usd": 0.06, "total_tokens": 90},
        ]
        call_idx = 0

        def fake_opener(req, timeout=None):
            nonlocal call_idx
            u = usages[call_idx]
            call_idx += 1
            resp_body = json.dumps({
                "data": [
                    {"b64_json": b64_png, "mime_type": "image/png"},
                    {"b64_json": b64_png, "mime_type": "image/png"},
                ],
                "usage": u,
            }).encode("utf-8")
            return _FakeHTTPResponse(resp_body)

        raw_dir = self.d / "raw"
        review_dir = self.d / "review"
        fixed_now = dt.datetime(2026, 12, 8, 16, 0, 0, tzinfo=dt.timezone.utc)
        ap = ag.build_parser()
        args = ap.parse_args([
            "generate",
            str(EXAMPLE_SHEET),
            "--sl", "SL-002",
            "--variants", "2",
            "--raw-dir", str(raw_dir),
            "--review-dir", str(review_dir),
            "--json",
        ])

        buf = io.StringIO()
        with mock.patch.dict(os.environ, {"XAI_API_KEY": "test-key"}):
            with redirect_stdout(buf):
                code = ag.cmd_generate(args, opener=fake_opener, sleep_fn=lambda _: None, now=fixed_now)
        self.assertEqual(code, 0)

        rep = json.loads((review_dir / "report-20261208T160000Z.json").read_text(encoding="utf-8"))
        self.assertEqual(len(rep["requests"]), 2)
        self.assertEqual(rep["requests"][0]["request_id"], "req-0001")
        self.assertAlmostEqual(rep["requests"][0]["cost_usd"], 0.08, places=6)
        self.assertEqual(rep["requests"][1]["request_id"], "req-0002")
        self.assertAlmostEqual(rep["requests"][1]["cost_usd"], 0.06, places=6)
        self.assertEqual(rep["totals"]["api_requests"], 2)
        self.assertAlmostEqual(rep["totals"]["total_cost_usd"], 0.14, places=6)

        # Summing cost_share_usd across all 4 sidecars equals $0.14 (no double-counting).
        sidecars = [json.loads(p.read_text(encoding="utf-8")) for p in sorted(raw_dir.glob("*.json"))]
        self.assertEqual(len(sidecars), 4)
        self.assertAlmostEqual(sum(s["cost_share_usd"] for s in sidecars), 0.14, places=6)
        # Each sidecar also carries its request_id and request_cost.
        self.assertEqual({s["request_id"] for s in sidecars}, {"req-0001", "req-0002"})
        req1_sidecars = [s for s in sidecars if s["request_id"] == "req-0001"]
        self.assertEqual(len(req1_sidecars), 2)
        self.assertTrue(all(s["request_cost"] == 0.08 and s["cost_share_usd"] == 0.04 for s in req1_sidecars))

    def test_retry_on_429_respects_retry_after(self):
        attempts = 0
        sleeps = []

        def fake_opener(req, timeout=None):
            nonlocal attempts
            attempts += 1
            if attempts == 1:
                raise urllib.error.HTTPError(
                    req.full_url,
                    429,
                    "Too Many Requests",
                    hdrs={"Retry-After": "2.5"},
                    fp=io.BytesIO(b'{"error":{"message":"rate limited"}}'),
                )
            return _FakeHTTPResponse(json.dumps({"data": [{"b64_json": "AAAA"}]}).encode("utf-8"))

        res = ag.call_xai_images(
            {"model": ag.DEFAULT_MODEL, "prompt": "test", "n": 1},
            api_key="test-key",
            max_retries=2,
            base_delay=0.1,
            opener=fake_opener,
            sleep_fn=sleeps.append,
        )
        self.assertEqual(attempts, 2)
        self.assertEqual(sleeps, [2.5])
        self.assertEqual(len(res["data"]), 1)

    def test_401_does_not_retry_and_hides_key(self):
        attempts = 0
        secret = "xai-super-secret-token"

        def fake_opener(req, timeout=None):
            nonlocal attempts
            attempts += 1
            raise urllib.error.HTTPError(
                req.full_url,
                401,
                "Unauthorized",
                hdrs={},
                fp=io.BytesIO(b'{"error":{"message":"invalid key"}}'),
            )

        with self.assertRaises(ag.ApiError) as cm:
            ag.call_xai_images(
                {"model": ag.DEFAULT_MODEL, "prompt": "test", "n": 1},
                api_key=secret,
                max_retries=3,
                opener=fake_opener,
                sleep_fn=lambda _: None,
            )
        self.assertEqual(attempts, 1)
        self.assertEqual(cm.exception.status_code, 401)
        self.assertNotIn(secret, str(cm.exception))

    def test_postprocess_cli_subcommand(self):
        raw = self.d / "raw_sprite.png"
        raw.write_bytes(make_rgba_png_bytes([[OFF_COLOUR + (255,), STAR_GOLD + (255,)]]))
        review_dir = self.d / "review"
        buf = io.StringIO()
        with redirect_stdout(buf):
            code = ag.main([
                "postprocess",
                str(raw),
                "--canvas", "2x1",
                "--palette-mode", "core",
                "--review-dir", str(review_dir),
                "--json",
            ])
        self.assertEqual(code, 0)
        out = json.loads(buf.getvalue())
        self.assertEqual(out["results"][0]["status"], "pass")
        self.assertTrue((review_dir / "raw_sprite.png").is_file())

    def test_postprocess_sidecar_driven_mixed_batch_and_single_report(self):
        raw_dir = self.d / "raw"
        raw_dir.mkdir()
        review_dir = self.d / "review"

        # 1) Raw character sprite + sidecar JSON (32x32 char -> selective outline + 128/64 refs).
        char_rows = [[(255, 0, 255, 255) for _ in range(32)] for _ in range(32)]
        for y in range(6, 30):
            for x in range(10, 22):
                char_rows[y][x] = STAR_GOLD + (255,)
        char_raw = raw_dir / "SL-001_facing-se_frame-00_v01_20261208T170000Z.png"
        char_raw.write_bytes(make_rgba_png_bytes(char_rows))
        char_raw.with_suffix(".json").write_text(
            json.dumps({
                "sl_id": "SL-001",
                "category": "char",
                "target_canvas": [32, 32],
                "palette_mode": "core",
                "diamond_mask": False,
            }),
            encoding="utf-8",
        )

        # 2) Raw day floor tile + sidecar JSON (32x16 diamond tile + basin_green ramp).
        tile_rows = [
            [(255, 0, 255, 255) if (abs(2 * x + 1 - 32) * 16 + abs(2 * y + 1 - 16) * 32 > 512) else (0x74, 0x85, 0x2C, 255)
             for x in range(32)]
            for y in range(16)
        ]
        tile_raw = raw_dir / "SL-002_day_v01_20261208T170000Z.png"
        tile_raw.write_bytes(make_rgba_png_bytes(tile_rows))
        tile_raw.with_suffix(".json").write_text(
            json.dumps({
                "sl_id": "SL-002",
                "category": "tile",
                "target_canvas": [32, 16],
                "palette_mode": "day",
                "diamond_mask": True,
                "ramp": ["basin_green"],
            }),
            encoding="utf-8",
        )

        # Invoke postprocess with NO --canvas, --diamond-mask, or --palette-mode flags!
        buf = io.StringIO()
        with redirect_stdout(buf):
            code = ag.main([
                "postprocess",
                str(raw_dir),
                "--review-dir", str(review_dir),
                "--json",
            ])
        self.assertEqual(code, 0)
        out = json.loads(buf.getvalue())
        self.assertEqual(len(out["results"]), 2)

        by_sl = {r["sl_id"]: r for r in out["results"]}
        self.assertEqual(by_sl["SL-001"]["target_canvas"], [32, 32])
        self.assertTrue(by_sl["SL-001"]["preview"])
        self.assertEqual(by_sl["SL-001"]["outline"]["mode"], "selective")
        self.assertEqual(len(by_sl["SL-001"]["reference_files"]), 2)

        self.assertEqual(by_sl["SL-002"]["target_canvas"], [32, 16])
        self.assertEqual(by_sl["SL-002"]["palette_mode"], "day")
        self.assertFalse(by_sl["SL-002"]["preview"])

        # Exactly ONE report pair (.json + .md) produced for the entire mixed invocation.
        self.assertEqual(len(list(review_dir.glob("report-*.json"))), 1)
        self.assertEqual(len(list(review_dir.glob("report-*.md"))), 1)

        # CLI flags override sidecar values (e.g. --outline off).
        review_dir2 = self.d / "review2"
        buf2 = io.StringIO()
        with redirect_stdout(buf2):
            code2 = ag.main([
                "postprocess",
                str(char_raw),
                "--review-dir", str(review_dir2),
                "--outline", "off",
                "--no-references",
                "--json",
            ])
        self.assertEqual(code2, 0)
        out2 = json.loads(buf2.getvalue())
        self.assertEqual(out2["results"][0]["outline"]["mode"], "off")
        self.assertEqual(out2["results"][0]["reference_files"], [])


if __name__ == "__main__":
    unittest.main()
