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
        self.assertEqual(sl1_jobs[0]["chroma_key_tolerance"], 60.0)
        self.assertEqual(sl1_jobs[0]["margin"], [1, 1, 0, 1])

        sl2_jobs = ag.resolve_jobs(sheet, sl_ids=["SL-002"])
        self.assertEqual(len(sl2_jobs), 2)  # day and night
        self.assertEqual(sl2_jobs[0]["canvas"], (32, 16))
        self.assertEqual([j["palette_mode"] for j in sl2_jobs], ["day", "night"])
        self.assertEqual([j["styles"] for j in sl2_jobs], [["core", "day"], ["core", "night"]])
        self.assertEqual(sl2_jobs[0]["aspect_ratio"], "2:1")
        self.assertTrue(sl2_jobs[0]["diamond_mask"])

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

        keyed, stats = ag.chroma_key_rows(rows, (255, 0, 255), tolerance=60.0, despill=True)
        self.assertTrue(stats["enabled"])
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

        # Custom key colour and tight tolerance are respected.
        green_rows = [[(0, 250, 5, 255), (0, 200, 40, 255), STAR_GOLD + (255,)]]
        g_keyed, _ = ag.chroma_key_rows(green_rows, (0, 255, 0), tolerance=20.0, despill=False)
        self.assertEqual(g_keyed[0][0][3], 0)
        self.assertEqual(g_keyed[0][1][3], 255)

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
        self.assertEqual(rep["totals"], {"total": 2, "pass": 2, "fail": 0, "error": 0})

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


if __name__ == "__main__":
    unittest.main()
