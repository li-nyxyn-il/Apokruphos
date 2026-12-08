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
        words = ag._clean_text(sheet["style"]["block"]).split()
        self.assertGreaterEqual(len(words), 40)
        self.assertLessEqual(len(words), 60)

        sl1_jobs = ag.resolve_jobs(sheet, sl_ids=["SL-001"])
        self.assertEqual(len(sl1_jobs), 16)  # 4 facings x 4 frames
        self.assertEqual(sl1_jobs[0]["canvas"], (32, 32))
        self.assertEqual(sl1_jobs[0]["palette_mode"], "core")
        self.assertEqual(sl1_jobs[0]["aspect_ratio"], "1:1")

        sl2_jobs = ag.resolve_jobs(sheet, sl_ids=["SL-002"])
        self.assertEqual(len(sl2_jobs), 2)  # day and night
        self.assertEqual(sl2_jobs[0]["canvas"], (32, 16))
        self.assertEqual([j["palette_mode"] for j in sl2_jobs], ["day", "night"])
        self.assertEqual(sl2_jobs[0]["aspect_ratio"], "2:1")
        self.assertTrue(sl2_jobs[0]["diamond_mask"])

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

    def test_diamond_mask_clips_32x16_corners(self):
        rows = [[STAR_GOLD + (255,) for _ in range(32)] for _ in range(16)]
        raw = self.d / "tile.png"
        raw.write_bytes(make_rgba_png_bytes(rows))
        review_dir = self.d / "review"

        res = ag.postprocess_image(
            raw,
            review_dir,
            "SL-002_mode-day_v01_20261208T000000Z",
            self.checker,
            canvas=(32, 16),
            palette_mode="day",
            diamond_mask=True,
        )
        self.assertEqual(res["status"], "pass", res)
        _, _, out_rows = pc.read_png(Path(res["review_file"]))
        # Four corners transparent, diamond centre and east/west tips opaque.
        self.assertEqual(out_rows[0][0][3], 0)
        self.assertEqual(out_rows[0][31][3], 0)
        self.assertEqual(out_rows[15][0][3], 0)
        self.assertEqual(out_rows[15][31][3], 0)
        self.assertEqual(out_rows[7][0][3], 255)
        self.assertEqual(out_rows[7][31][3], 255)
        self.assertEqual(out_rows[8][16][3], 255)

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

        # Check raw + sidecar files.
        stem1 = "SL-002_mode-day_v01_20261208T143022Z"
        stem2 = "SL-002_mode-day_v02_20261208T143022Z"
        self.assertTrue((raw_dir / f"{stem1}.png").is_file())
        self.assertTrue((raw_dir / f"{stem2}.png").is_file())
        sidecar_text = (raw_dir / f"{stem1}.json").read_text(encoding="utf-8")
        self.assertNotIn(secret, sidecar_text)
        sidecar = json.loads(sidecar_text)
        self.assertEqual(sidecar["sl_id"], "SL-002")
        self.assertEqual(sidecar["model"], ag.DEFAULT_MODEL)
        self.assertIsNone(sidecar["seed"])
        self.assertFalse(sidecar["seed_supported"])
        self.assertEqual(sidecar["revised_prompt"], "revised test")

        # Check review candidates + reports.
        self.assertTrue((review_dir / f"{stem1}.png").is_file())
        self.assertTrue((review_dir / f"{stem2}.png").is_file())
        self.assertTrue((review_dir / "report.json").is_file())
        self.assertTrue((review_dir / "report.md").is_file())
        rep = json.loads((review_dir / "report.json").read_text(encoding="utf-8"))
        self.assertEqual(rep["totals"], {"total": 2, "pass": 2, "fail": 0, "error": 0})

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
