"""Tests for palette_check.py. Standard library only.

Run from the repo root:  python -m unittest discover varif-art/tools
"""
import json
import struct
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import palette_check as pc  # noqa: E402

STYLE = Path(__file__).resolve().parent.parent / "style"
ITEMS = Path(__file__).resolve().parent.parent / "items" / "mythic"

VOID_INK = (0x07, 0x08, 0x0E)     # core
STAR_GOLD = (0xD6, 0xAA, 0x5C)    # core
OFF = (0x12, 0x34, 0x56)          # not in any palette


def _chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


def write_png(path, w, h, ctype, depth, rows_bytes, plte=None, trns=None):
    raw = b"".join(b"\x00" + r for r in rows_bytes)
    out = b"\x89PNG\r\n\x1a\n" + _chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, depth, ctype, 0, 0, 0))
    if plte:
        out += _chunk(b"PLTE", b"".join(bytes(c) for c in plte))
    if trns is not None:
        out += _chunk(b"tRNS", trns)
    out += _chunk(b"IDAT", zlib.compress(raw)) + _chunk(b"IEND", b"")
    Path(path).write_bytes(out)


def rgba_png(path, pixels):
    rows = [b"".join(bytes(p) for p in row) for row in pixels]
    write_png(path, len(pixels[0]), len(pixels), 6, 8, rows)


class PaletteTests(unittest.TestCase):
    def test_default_palette_is_newest(self):
        p = pc.default_palette_path()
        self.assertEqual(p.name, "palette-v2.6.json")
        pal = pc.load_palette(p)
        self.assertEqual(pal["count"], 108)
        self.assertEqual(pal.get("cap"), 108)
        modes = {}
        for c in pal["colours"]:
            modes[c["mode"]] = modes.get(c["mode"], 0) + 1
        self.assertEqual(modes, {"core": 50, "day": 53, "night": 5})

    def test_resolve_palette_version_can_pick_v2_2(self):
        p22 = pc.resolve_palette_path(version="2.2")
        self.assertEqual(p22.name, "palette-v2.2.json")
        pal22 = pc.load_palette(p22)
        self.assertEqual(pal22["count"], 95)
        p23 = pc.resolve_palette_path(version="2.3")
        self.assertEqual(p23.name, "palette-v2.3.json")
        # v2.3 adds exactly the 4 day-only Basin Green swatches on top of v2.2.
        pal23 = pc.load_palette(p23)
        self.assertEqual(
            [c["hex"] for c in pal23["colours"][:95]],
            [c["hex"] for c in pal22["colours"]],
        )
        self.assertEqual(
            [(c["hex"], c["mode"]) for c in pal23["colours"][95:]],
            [
                ("#2D4C19", "day"),
                ("#4F681E", "day"),
                ("#74852C", "day"),
                ("#929B2E", "day"),
            ],
        )
        # v2.4 adds Alpine Scree (#83888E, day) under Cut stone.
        p24 = pc.resolve_palette_path(version="2.4")
        self.assertEqual(p24.name, "palette-v2.4.json")
        pal24 = pc.load_palette(p24)
        self.assertEqual(pal24["count"], 100)
        scree = [c for c in pal24["colours"] if c["name"] == "Alpine Scree"]
        self.assertEqual(
            [(c["hex"], c["mode"], c["ramp"]) for c in scree],
            [("#83888E", "day", "Cut stone")],
        )
        # v2.5 adds the two core white golds, dark to light, before Pearl White.
        p25 = pc.resolve_palette_path(version="2.5")
        self.assertEqual(p25.name, "palette-v2.5.json")
        pal25 = pc.load_palette(p25)
        old = {c["hex"] for c in pal24["colours"]}
        self.assertEqual(
            [c["hex"] for c in pal25["colours"] if c["hex"] in old],
            [c["hex"] for c in pal24["colours"]],
        )
        ramp = "Niaviopti white gold, pearl, glow"
        self.assertEqual(
            [(c["hex"], c["name"], c["mode"]) for c in pal25["colours"] if c["ramp"] == ramp],
            [
                ("#C3BB91", "White Gold", "core"),
                ("#FFF6CF", "White Gold Lit", "core"),
                ("#FEFEFD", "Pearl White", "core"),
            ],
        )
        # v2.6 adds six core Red-blood skin steps; all v2.5 colours stay.
        p26 = pc.resolve_palette_path()
        self.assertEqual(p26.name, "palette-v2.6.json")
        pal26 = pc.load_palette(p26)
        self.assertEqual(pal26["count"], 108)
        old25 = {c["hex"] for c in pal25["colours"]}
        self.assertEqual(
            [c["hex"] for c in pal26["colours"] if c["hex"] in old25],
            [c["hex"] for c in pal25["colours"]],
        )
        skin = [
            (c["hex"], c["name"], c["mode"])
            for c in pal26["colours"]
            if c["name"]
            in {
                "Skin Deep",
                "Skin Umber",
                "Skin Tan",
                "Skin Warm Mid",
                "Skin Lit",
                "Skin Gold",
            }
        ]
        self.assertEqual(
            skin,
            [
                ("#512A17", "Skin Deep", "core"),
                ("#764428", "Skin Umber", "core"),
                ("#885030", "Skin Tan", "core"),
                ("#9C603A", "Skin Warm Mid", "core"),
                ("#AE7047", "Skin Lit", "core"),
                ("#D9996A", "Skin Gold", "core"),
            ],
        )

    def test_hex_and_json_agree(self):
        hexfile = max(STYLE.glob("palette-v*.hex"), key=pc._version_key)
        a = pc.load_palette(hexfile)
        with tempfile.TemporaryDirectory() as d:
            out = Path(d) / hexfile.with_suffix(".json").name
            self.assertEqual(pc.main(["export", str(hexfile), "-o", str(out)]), 0)
            b = pc.load_palette(out)
        self.assertEqual([c["hex"] for c in a["colours"]], [c["hex"] for c in b["colours"]])
        self.assertEqual(a["count"], len(a["colours"]))
        # the header line states the count; the parsed list must match it
        m = __import__("re").search(r"(\d+) colours", a["title"])
        if m:
            self.assertEqual(int(m.group(1)), a["count"])
        self.assertTrue({c["mode"] for c in a["colours"]} <= {"core", "day", "night"})

    def test_oklab_white_and_black(self):
        L, a, b = pc.oklab((255, 255, 255))
        self.assertAlmostEqual(L, 1.0, places=3)
        self.assertAlmostEqual(a, 0.0, places=3)
        self.assertAlmostEqual(pc.oklab((0, 0, 0))[0], 0.0, places=6)

    def test_load_palette_accepts_american_spelling_and_defaults_index(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "palette-v9.9.json"
            p.write_text(json.dumps({
                "version": "9.9",
                "colors": [
                    {"hex": "#07080E", "name": "Void Ink", "mode": "core", "ramp": "Night"},
                ],
            }), encoding="utf-8")
            loaded = pc.load_palette(p)
            self.assertEqual(loaded["count"], 1)
            self.assertEqual(loaded["colours"][0]["index"], 0)
            checker = pc.Checker(loaded)
            self.assertEqual(checker.nearest((0, 0, 0))["index"], 0)


class CheckTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.checker = pc.Checker(pc.load_palette(pc.default_palette_path()))

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_clean_rgba_passes(self):
        f = self.d / "item_test_t1.png"
        rgba_png(f, [[VOID_INK + (255,), STAR_GOLD + (255,)], [(0, 0, 0, 0), STAR_GOLD + (128,)]])
        r = self.checker.check_file(f)
        self.assertEqual(r["status"], "pass", r)
        self.assertEqual(r["visible_pixels"], 3)

    def test_clear_pixels_ignored_whatever_rgb(self):
        f = self.d / "item_test_t1.png"
        rgba_png(f, [[OFF + (0,), VOID_INK + (255,)]])
        self.assertEqual(self.checker.check_file(f)["status"], "pass")

    def test_off_palette_reported_with_coords_and_nearest(self):
        f = self.d / "item_test_t1.png"
        near_gold = (0xD6, 0xAA, 0x5D)  # one step off Star Gold
        rgba_png(f, [[VOID_INK + (255,), near_gold + (255,)], [near_gold + (255,), OFF + (64,)]])
        r = self.checker.check_file(f)
        self.assertEqual(r["status"], "fail")
        self.assertEqual(r["off_palette_pixels"], 3)
        top = r["offenders"][0]
        self.assertEqual(top["found"], "#D6AA5D")
        self.assertEqual(top["count"], 2)
        self.assertEqual(top["samples"], [[1, 0], [0, 1]])
        self.assertEqual(top["nearest"]["hex"], "#D6AA5C")
        self.assertLess(top["nearest"]["delta_oklab"], 0.01)

    def test_semi_transparent_pixel_still_checked(self):
        f = self.d / "item_test_t1.png"
        rgba_png(f, [[OFF + (64,)]])
        self.assertEqual(self.checker.check_file(f)["status"], "fail")

    def test_indexed_with_trns(self):
        f = self.d / "char_test_idle_se_00_t1.png"
        # 2-bit indexed: 0 clear (off-palette RGB, must be ignored), 1 Void Ink, 2 Star Gold
        plte = [OFF, VOID_INK, STAR_GOLD]
        row = bytes([0b00011000])  # indices 0,1,2,0
        write_png(f, 4, 1, 3, 2, [row], plte=plte, trns=bytes([0, 255, 255]))
        r = self.checker.check_file(f)
        self.assertEqual(r["status"], "pass", r)
        self.assertEqual(r["visible_pixels"], 2)

    def test_greyscale_off_palette(self):
        f = self.d / "tile_test_00_day_t1.png"
        write_png(f, 2, 1, 0, 8, [bytes([10, 200])])
        self.assertEqual(self.checker.check_file(f)["status"], "fail")

    def test_mode_warning(self):
        day_only = next(c for c in self.checker.palette["colours"] if c["mode"] == "day")
        rgb = pc.hex_to_rgb(day_only["hex"])
        core_file = self.d / "char_test_idle_se_00_t1.png"
        day_file = self.d / "tile_test_00_day_t1.png"
        rgba_png(core_file, [[rgb + (255,)]])
        rgba_png(day_file, [[rgb + (255,)]])
        r1 = self.checker.check_file(core_file)
        self.assertEqual(r1["status"], "pass")
        self.assertEqual(r1["warnings"][0]["kind"], "mode")
        self.assertEqual(self.checker.check_file(day_file)["warnings"], [])

    def test_strict_mode_turns_warning_into_failure(self):
        day_only = next(c for c in self.checker.palette["colours"] if c["mode"] == "day")
        f = self.d / "char_test_idle_se_00_t1.png"
        rgba_png(f, [[pc.hex_to_rgb(day_only["hex"]) + (255,)]])
        self.assertEqual(pc.main(["check", str(f)]), 0)
        self.assertEqual(pc.main(["check", "--strict-mode", str(f)]), 1)

    def test_bad_file_is_error_not_crash(self):
        f = self.d / "item_bad_t1.png"
        f.write_bytes(b"not a png")
        self.assertEqual(self.checker.check_file(f)["status"], "error")
        self.assertEqual(pc.main(["check", str(f)]), 2)

    def test_folder_scan_skips_unnamed_files(self):
        rgba_png(self.d / "item_ok_t1.png", [[VOID_INK + (255,)]])
        rgba_png(self.d / "preview_sheet.png", [[OFF + (255,)]])
        files, _ = pc.collect([self.d], include_all=False)
        self.assertEqual([f.name for f in files], ["item_ok_t1.png"])
        files, _ = pc.collect([self.d], include_all=True)
        self.assertEqual(len(files), 2)

    def test_folder_scan_skips_preview_folders(self):
        (self.d / "preview").mkdir()
        rgba_png(self.d / "item_ok_t1.png", [[VOID_INK + (255,)]])
        shown = self.d / "preview" / "item_ok_front.png"
        rgba_png(shown, [[OFF + (255,)]])
        files, _ = pc.collect([self.d], include_all=False)
        self.assertEqual([f.name for f in files], ["item_ok_t1.png"])
        files, _ = pc.collect([shown], include_all=False)
        self.assertEqual(files, [shown], "a file named outright is checked")

    def test_mode_token_parse(self):
        self.assertEqual(pc.mode_token("tile_grass_meadow_00_day_t1.png"), "day")
        self.assertEqual(pc.mode_token("char_kaenyn_audsen_idle_se_00_t1.png"), None)
        self.assertEqual(pc.mode_token("sky_starfield_void_00_night_t2.png"), "night")

    def test_json_report_shape(self):
        f = self.d / "item_test_t1.png"
        rgba_png(f, [[OFF + (255,)]])
        import io
        from contextlib import redirect_stdout
        buf = io.StringIO()
        with redirect_stdout(buf):
            code = pc.main(["check", "--json", str(f)])
        self.assertEqual(code, 1)
        rep = json.loads(buf.getvalue())
        self.assertEqual(rep["results"][0]["offenders"][0]["found"], "#123456")


class FixTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.checker = pc.Checker(pc.load_palette(pc.default_palette_path()))

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def pixels(self, f):
        return pc.read_png(f)[2]

    def test_fix_snaps_to_nearest_and_keeps_alpha(self):
        src = self.d / "item_test_t1.png"
        near_gold = (0xD6, 0xAA, 0x5D)
        rgba_png(src, [[VOID_INK + (255,), near_gold + (255,)], [near_gold + (128,), OFF + (0,)]])
        dest = self.d / "out" / src.name
        r = pc.fix_file(self.checker, src, dest)
        self.assertEqual(r["status"], "fixed")
        self.assertEqual(r["pixels_changed"], 2)
        self.assertEqual(r["format"], "indexed")
        rows = self.pixels(dest)
        self.assertEqual(rows[0][0], VOID_INK + (255,))          # on-palette pixel unchanged
        self.assertEqual(rows[0][1], STAR_GOLD + (255,))         # snapped
        self.assertEqual(rows[1][0], STAR_GOLD + (128,))         # snapped, alpha kept
        self.assertEqual(rows[1][1][3], 0)                       # still clear
        self.assertEqual(self.checker.check_file(dest)["status"], "pass")
        self.assertEqual(self.pixels(src)[0][1], near_gold + (255,))  # original untouched

    def test_clean_file_is_not_rewritten(self):
        src = self.d / "item_test_t1.png"
        rgba_png(src, [[VOID_INK + (255,)]])
        before = src.read_bytes()
        r = pc.fix_file(self.checker, src, src)
        self.assertEqual(r["status"], "clean")
        self.assertIsNone(r["written"])
        self.assertEqual(src.read_bytes(), before)

    def test_max_delta_leaves_far_colours(self):
        src = self.d / "item_test_t1.png"
        near_gold = (0xD6, 0xAA, 0x5D)
        hot_pink = (0xFF, 0x00, 0xFF)
        rgba_png(src, [[near_gold + (255,), hot_pink + (255,)]])
        dest = self.d / "fixed.png"
        r = pc.fix_file(self.checker, src, dest, max_delta=0.05)
        self.assertEqual(r["status"], "unfixed")
        self.assertEqual([e["found"] for e in r["unfixed"]], ["#FF00FF"])
        rows = self.pixels(dest)
        self.assertEqual(rows[0][0][:3], STAR_GOLD)
        self.assertEqual(rows[0][1][:3], hot_pink)

    def test_respect_mode_matches_core_only(self):
        day = next(c for c in self.checker.palette["colours"] if c["mode"] == "day")
        r, g, b = pc.hex_to_rgb(day["hex"])
        almost_day = (r, g, b ^ 1)
        src = self.d / "char_test_idle_se_00_t1.png"   # no mode token: core only
        rgba_png(src, [[almost_day + (255,)]])
        free = pc.fix_file(self.checker, src, None)
        held = pc.fix_file(self.checker, src, None, respect_mode=True)
        self.assertEqual(free["swaps"][0]["to"], day["hex"])
        to = held["swaps"][0]["to"]
        self.assertEqual(self.checker.by_hex[to]["mode"], "core")

    def test_dry_run_writes_nothing(self):
        src = self.d / "item_test_t1.png"
        rgba_png(src, [[OFF + (255,)]])
        before = src.read_bytes()
        self.assertEqual(pc.main(["fix", "--dry-run", str(src)]), 0)
        self.assertEqual(src.read_bytes(), before)

    def test_in_place_cli(self):
        src = self.d / "item_test_t1.png"
        rgba_png(src, [[OFF + (255,)]])
        self.assertEqual(pc.main(["fix", "--in-place", str(src)]), 0)
        self.assertEqual(self.checker.check_file(src)["status"], "pass")
        self.assertFalse(list(self.d.glob("*.tmp")))

    def test_out_folder_keeps_subfolders(self):
        (self.d / "src" / "mobs").mkdir(parents=True)
        rgba_png(self.d / "src" / "mobs" / "mob_wolf_t1.png", [[OFF + (255,)]])
        out = self.d / "fixed"
        self.assertEqual(pc.main(["fix", "--out", str(out), str(self.d / "src")]), 0)
        self.assertTrue((out / "mobs" / "mob_wolf_t1.png").is_file())

    def test_more_than_256_colours_falls_back_to_rgba(self):
        src = self.d / "item_big_t1.png"
        palette = [pc.hex_to_rgb(c["hex"]) for c in self.checker.palette["colours"]]
        # 91 palette colours x 4 alpha levels = 364 distinct pairs
        row = [palette[i % len(palette)] + (64 * (1 + i // len(palette)) - 1,) for i in range(len(palette) * 4)]
        row[0] = OFF + (255,)
        rgba_png(src, [row])
        dest = self.d / "big_fixed.png"
        r = pc.fix_file(self.checker, src, dest)
        self.assertEqual(r["format"], "rgba")
        self.assertEqual(self.checker.check_file(dest)["status"], "pass")

    def test_written_png_roundtrips_exactly(self):
        rows = [[(1, 2, 3, 255), (4, 5, 6, 0), (7, 8, 9, 77)], [(1, 2, 3, 255), (10, 11, 12, 255), (7, 8, 9, 77)]]
        f = self.d / "rt.png"
        pc.write_png(f, 3, 2, rows)
        got = self.pixels(f)
        self.assertEqual(got[0][0], (1, 2, 3, 255))
        self.assertEqual(got[0][1][3], 0)
        self.assertEqual(got[0][2], (7, 8, 9, 77))
        self.assertEqual(got[1], [(1, 2, 3, 255), (10, 11, 12, 255), (7, 8, 9, 77)])


try:
    from PIL import Image as _PILImage
except ImportError:
    _PILImage = None


@unittest.skipIf(_PILImage is None, "Pillow not installed")
class JpegTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.checker = pc.Checker(pc.load_palette(pc.default_palette_path()))

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def jpeg(self, name, colour=STAR_GOLD, size=(16, 8)):
        f = self.d / name
        im = _PILImage.new("RGB", size, colour)
        for x in range(size[0] // 2):
            for y in range(size[1]):
                im.putpixel((x, y), VOID_INK)
        im.save(f, quality=70)
        return f

    def test_check_reads_jpeg_and_warns(self):
        f = self.jpeg("item_test_t1.jpg")
        r = self.checker.check_file(f)
        self.assertNotEqual(r["status"], "error", r)
        self.assertEqual(r["size"], [16, 8])
        self.assertIn("jpeg", [w["kind"] for w in r["warnings"]])

    def test_fix_jpeg_writes_png_that_passes(self):
        f = self.jpeg("item_test_t1.jpg")
        out = self.d / "out"
        self.assertIn(pc.main(["fix", "--out", str(out), str(f)]), (0,))
        png = out / "item_test_t1.png"
        self.assertTrue(png.is_file())
        self.assertFalse((out / "item_test_t1.jpg").exists())
        self.assertEqual(png.read_bytes()[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(self.checker.check_file(png)["status"], "pass")

    def test_in_place_jpeg_keeps_original_and_adds_png(self):
        f = self.jpeg("item_test_t1.jpeg")
        before = f.read_bytes()
        self.assertEqual(pc.main(["fix", "--in-place", str(f)]), 0)
        self.assertEqual(f.read_bytes(), before)
        self.assertTrue((self.d / "item_test_t1.png").is_file())

    def test_in_place_refuses_to_clobber_existing_png(self):
        f = self.jpeg("item_test_t1.jpg")
        existing = self.d / "item_test_t1.png"
        rgba_png(existing, [[VOID_INK + (255,)]])
        before = existing.read_bytes()
        r = pc.fix_file(self.checker, f, f)
        self.assertEqual(r["status"], "error")
        self.assertEqual(existing.read_bytes(), before)

    def test_uppercase_extension_found_in_folder(self):
        self.jpeg("item_test_t1.JPG")
        files, _ = pc.collect([self.d], include_all=False)
        self.assertEqual([f.name for f in files], ["item_test_t1.JPG"])

    def test_jpeg_detected_by_content_not_name(self):
        f = self.jpeg("item_test_t1.jpg")
        renamed = f.rename(self.d / "item_mislabelled_t1.png")
        self.assertTrue(pc.is_jpeg(renamed))
        self.assertNotEqual(self.checker.check_file(renamed)["status"], "error")


class JpegWithoutPillowTests(unittest.TestCase):
    def test_clear_error_when_pillow_missing(self):
        import builtins
        real_import = builtins.__import__

        def no_pil(name, *a, **k):
            if name == "PIL" or name.startswith("PIL."):
                raise ImportError(name)
            return real_import(name, *a, **k)

        with tempfile.TemporaryDirectory() as d:
            f = Path(d) / "item_x_t1.jpg"
            f.write_bytes(b"\xff\xd8\xff\xe0" + b"\x00" * 20)
            builtins.__import__ = no_pil
            try:
                with self.assertRaises(pc.PNGError) as cm:
                    pc.read_image(f)
            finally:
                builtins.__import__ = real_import
        self.assertIn("pip install pillow", str(cm.exception))


@unittest.skipUnless(ITEMS.is_dir(), "item sprites not present")
class CommittedArtTests(unittest.TestCase):
    """The committed Niaviopti sprites are on-palette (and exercise real PNG filters)."""

    def test_niaviopti_items_pass(self):
        checker = pc.Checker(pc.load_palette(pc.default_palette_path()))
        files = sorted(ITEMS.glob("item_*.png"))
        self.assertTrue(files)
        for f in files:
            r = checker.check_file(f)
            self.assertEqual(r["status"], "pass", f"{f.name}: {r.get('offenders') or r.get('error')}")


if __name__ == "__main__":
    unittest.main()
