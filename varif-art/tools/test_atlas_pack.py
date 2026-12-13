"""Tests for atlas_pack.py. Standard library only (no Pillow required).

Run from the repo root:  python -m unittest discover varif-art/tools -v
"""
from __future__ import annotations

import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import atlas_pack as ap  # noqa: E402
import palette_check as pc  # noqa: E402

VOID_INK = (0x07, 0x08, 0x0E)
STAR_GOLD = (0xD6, 0xAA, 0x5C)
GRASS_LIT = (0x74, 0x85, 0x2C)
HOT_PINK = (0xFF, 0x00, 0xFF)


def solid_rows(w: int, h: int, colour: tuple[int, int, int], *, alpha: int = 255):
    return [[colour + (alpha,) for _ in range(w)] for _ in range(h)]


def write_png(path: Path, w: int, h: int, colour: tuple[int, int, int], *, alpha: int = 255):
    pc.write_png(path, w, h, solid_rows(w, h, colour, alpha=alpha))


def write_checker(path: Path, w: int, h: int, a: tuple[int, int, int], b: tuple[int, int, int]):
    rows = []
    for y in range(h):
        row = []
        for x in range(w):
            colour = a if (x + y) % 2 == 0 else b
            row.append(colour + (255,))
        rows.append(row)
    pc.write_png(path, w, h, rows)


class NamingAndPivotTests(unittest.TestCase):
    def test_parse_canonical_char_and_tile_names(self):
        char = ap.parse_asset_name(Path("char_kaenyn_audsen_idle_se_00_t1.png"))
        self.assertEqual(char["id"], "char_kaenyn_audsen_idle_se_00_t1")
        self.assertEqual(char["category"], "char")
        self.assertEqual(char["subject"], "kaenyn")
        self.assertEqual(char["variant"], "audsen")
        self.assertEqual(char["action"], "idle")
        self.assertEqual(char["dir"], "se")
        self.assertEqual(char["frame"], 0)
        self.assertIsNone(char["mode"])
        self.assertEqual(char["tier"], 1)
        self.assertEqual(char["asset"], "char_kaenyn_audsen")

        tile = ap.parse_asset_name(Path("tile_grass_meadow_00_day_t1.png"))
        self.assertEqual(tile["category"], "tile")
        self.assertEqual(tile["subject"], "grass")
        self.assertEqual(tile["variant"], "meadow")
        self.assertIsNone(tile["action"])
        self.assertIsNone(tile["dir"])
        self.assertEqual(tile["frame"], 0)
        self.assertEqual(tile["mode"], "day")
        self.assertEqual(tile["tier"], 1)

    def test_sidecar_fills_missing_tokens_on_noncanonical_name(self):
        meta = ap.parse_asset_name(
            Path("SL-001_facing-se_frame-00_v01.png"),
            {
                "category": "char",
                "palette_mode": "core",
                "variation": {"facing": "se three-quarter", "frame": "00 rest"},
                "action": "idle",
            },
        )
        self.assertEqual(meta["category"], "char")
        self.assertEqual(meta["dir"], "se")
        self.assertEqual(meta["frame"], 0)
        self.assertEqual(meta["action"], "idle")
        self.assertEqual(meta["mode"], "core")

    def test_pivots_match_sprite_tile_spec(self):
        char = ap.compute_pivot_and_kind({"category": "char"}, 32, 32)
        self.assertEqual(char["pivot"], [0.5, 0.0])
        self.assertEqual(char["pivot_px"], [16, 0])

        tile = ap.compute_pivot_and_kind({"category": "tile"}, 32, 16, {"diamond_mask": True})
        self.assertEqual(tile["kind"], "floor")
        self.assertEqual(tile["pivot"], [0.5, 0.5])
        self.assertEqual(tile["pivot_px"], [16, 8])

        block = ap.compute_pivot_and_kind({"category": "tile"}, 32, 32, {"kind": "block"})
        self.assertEqual(block["kind"], "block")
        self.assertEqual(block["height_steps"], 1)
        self.assertEqual(block["pivot"], [0.5, 0.25])
        self.assertEqual(block["pivot_px"], [16, 8])

    def test_footprint_aabb_and_mount_vehicle_pivots(self):
        self.assertEqual(ap.footprint_aabb_px([1, 1]), (32, 16))
        self.assertEqual(ap.footprint_aabb_px([2, 1]), (48, 24))
        self.assertEqual(ap.footprint_aabb_px([1, 2]), (48, 24))
        self.assertEqual(ap.footprint_aabb_px([3, 1]), (64, 32))

        horse = ap.parse_asset_name(Path("mob_horse_ridden_trot_se_00_t1.png"))
        self.assertEqual(horse["category"], "mob")
        self.assertEqual(horse["subject"], "horse")
        self.assertEqual(horse["variant"], "ridden")
        self.assertEqual(horse["action"], "trot")
        self.assertEqual(horse["dir"], "se")
        self.assertEqual(horse["frame"], 0)

        caravan = ap.parse_asset_name(Path("prop_caravan_team_move_se_00_t1.png"))
        self.assertEqual(caravan["category"], "prop")
        self.assertEqual(caravan["action"], "move")

        mount = ap.compute_pivot_and_kind(
            {"category": "mob"},
            48,
            48,
            {"footprint": [2, 1], "kind": "mount"},
        )
        self.assertEqual(mount["kind"], "mount")
        self.assertEqual(mount["footprint"], [2, 1])
        self.assertEqual(mount["footprint_aabb"], [48, 24])
        self.assertEqual(mount["pivot"], [0.5, 0.25])
        self.assertEqual(mount["pivot_px"], [24, 12])

        vehicle = ap.compute_pivot_and_kind(
            {"category": "prop"},
            64,
            64,
            {"footprint": [3, 1], "kind": "vehicle"},
        )
        self.assertEqual(vehicle["pivot"], [0.5, 0.25])
        self.assertEqual(vehicle["pivot_px"], [32, 16])
        self.assertEqual(vehicle["footprint_aabb"], [64, 32])

    def test_dissolve_action_and_optional_size_token(self):
        self.assertIn("dissolve", ap.ACTION_TOKENS)
        wraith = ap.parse_asset_name(Path("mob_mahni_dissolve_se_07_t1.png"))
        self.assertEqual(wraith["category"], "mob")
        self.assertEqual(wraith["subject"], "mahni")
        self.assertIsNone(wraith["variant"])
        self.assertEqual(wraith["action"], "dissolve")
        self.assertEqual(wraith["dir"], "se")
        self.assertEqual(wraith["frame"], 7)
        self.assertIsNone(wraith["size"])
        self.assertEqual(wraith["tier"], 1)

        icon = ap.parse_asset_name(Path("item_niaviopti_s64_t1.png"))
        self.assertEqual(icon["category"], "item")
        self.assertEqual(icon["subject"], "niaviopti")
        self.assertIsNone(icon["variant"])
        self.assertIsNone(icon["action"])
        self.assertEqual(icon["size"], 64)
        self.assertEqual(icon["tier"], 1)

        sized_day = ap.parse_asset_name(Path("item_niaviopti_day_s48_t1.png"))
        self.assertEqual(sized_day["mode"], "day")
        self.assertEqual(sized_day["size"], 48)
        self.assertEqual(ap.parse_size_token("s32"), 32)
        self.assertIsNone(ap.parse_size_token("s0"))
        self.assertIsNone(ap.parse_size_token("t1"))


class PackerTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def _sprite(self, name: str, w: int, h: int, colour: tuple[int, int, int], **extra) -> dict:
        path = self.d / f"{name}.png"
        write_png(path, w, h, colour)
        sc = extra.pop("sidecar", {})
        if sc:
            path.with_suffix(".json").write_text(json.dumps(sc), encoding="utf-8")
        meta = ap.parse_asset_name(path, sc)
        piv = ap.compute_pivot_and_kind(meta, w, h, sc)
        _, _, rows = pc.read_png(path)
        rec = {
            **meta,
            **piv,
            "source_path": str(path),
            "width": w,
            "height": h,
            "rows": rows,
            "palette": ap._palette_label(meta.get("mode")),
            **extra,
        }
        if sc.get("duration_ms") is not None:
            rec["duration_ms"] = int(sc["duration_ms"])
        elif meta.get("action") is not None:
            rec["duration_ms"] = ap.DEFAULT_IDLE_DURATION_MS
        if sc.get("line"):
            rec["line"] = str(sc["line"])
        if sc.get("caste"):
            rec["caste"] = str(sc["caste"])
        return rec

    def test_deterministic_and_no_overlaps_with_padding(self):
        sprites = [
            self._sprite("char_a_idle_se_00_t1", 32, 32, STAR_GOLD),
            self._sprite("char_a_idle_se_01_t1", 32, 32, VOID_INK),
            self._sprite("char_b_idle_sw_00_t1", 32, 32, STAR_GOLD),
            self._sprite("tile_grass_meadow_00_day_t1", 32, 16, GRASS_LIT),
        ]
        pages_a = ap.pack_sprites(sprites, max_size=128, padding=1, extrude=0)
        pages_b = ap.pack_sprites(list(reversed(sprites)), max_size=128, padding=1, extrude=0)
        # Same sprite order after internal sort regardless of input order.
        self.assertEqual(
            [(sp["id"], x, y) for sp, x, y, _ in pages_a[0]["placements"]],
            [(sp["id"], x, y) for sp, x, y, _ in pages_b[0]["placements"]],
        )
        # Sprite interiors never overlap; adjacent rects keep at least `padding` gap
        # (padding is shared spacing between sprites, not an exclusive halo).
        padding = 1
        placements = pages_a[0]["placements"]
        occupied = [[False] * pages_a[0]["width"] for _ in range(pages_a[0]["height"])]
        for sp, x, y, _ext in placements:
            for yy in range(y, y + sp["height"]):
                for xx in range(x, x + sp["width"]):
                    self.assertFalse(occupied[yy][xx], f"interior overlap at {(xx, yy)}")
                    occupied[yy][xx] = True
        for i, (sp_a, xa, ya, _) in enumerate(placements):
            ra = (xa, ya, xa + sp_a["width"], ya + sp_a["height"])
            for sp_b, xb, yb, _ in placements[i + 1:]:
                rb = (xb, yb, xb + sp_b["width"], yb + sp_b["height"])
                gap_x = max(0, max(ra[0] - rb[2], rb[0] - ra[2]))
                gap_y = max(0, max(ra[1] - rb[3], rb[1] - ra[3]))
                # Axis-aligned boxes: if they share a row/col band, gap on the
                # separating axis must be >= padding; if fully diagonal, either ok.
                share_y = not (ra[3] <= rb[1] or rb[3] <= ra[1])
                share_x = not (ra[2] <= rb[0] or rb[2] <= ra[0])
                if share_y:
                    self.assertGreaterEqual(gap_x, padding, f"x-gap {gap_x} < {padding} between {sp_a['id']} and {sp_b['id']}")
                if share_x:
                    self.assertGreaterEqual(gap_y, padding, f"y-gap {gap_y} < {padding} between {sp_a['id']} and {sp_b['id']}")

    def test_pixel_exact_roundtrip_after_pack(self):
        src = self.d / "char_kaenyn_audsen_idle_se_00_t1.png"
        write_checker(src, 32, 32, STAR_GOLD, VOID_INK)
        sprites = ap.load_sprites([src])
        pages = ap.pack_sprites(sprites, max_size=64, padding=1)
        self.assertEqual(len(pages), 1)
        sp, x, y, _ = pages[0]["placements"][0]
        cropped = [row[x:x + 32] for row in pages[0]["rows"][y:y + 32]]
        self.assertEqual(cropped, sprites[0]["rows"])

    def test_multi_page_overflow_and_extrude_for_tiles(self):
        # Four 32x32 sprites into max_size=64 with padding=1 -> needs multiple pages
        # (each shelf fits one 32px-tall sprite with 1px pad; second shelf would need 66).
        sprites = [
            self._sprite(f"char_a_idle_se_{i:02d}_t1", 32, 32, STAR_GOLD)
            for i in range(4)
        ]
        pages = ap.pack_sprites(sprites, max_size=64, padding=1)
        self.assertGreaterEqual(len(pages), 2)
        total_placed = sum(len(pg["placements"]) for pg in pages)
        self.assertEqual(total_placed, 4)

        # Extrude=1 expands tile slot so exact blitted interior still matches source.
        tile = self._sprite("tile_grass_meadow_00_day_t1", 32, 16, GRASS_LIT)
        pages_ext = ap.pack_sprites([tile], max_size=64, padding=1, extrude=1)
        sp, x, y, ext = pages_ext[0]["placements"][0]
        self.assertEqual(ext, 1)
        cropped = [row[x:x + 32] for row in pages_ext[0]["rows"][y:y + 16]]
        self.assertEqual(cropped, tile["rows"])
        # Extruded ring copies the border colour.
        self.assertEqual(pages_ext[0]["rows"][y - 1][x], GRASS_LIT + (255,))
        self.assertEqual(pages_ext[0]["rows"][y][x - 1], GRASS_LIT + (255,))

    def test_json_schema_fields_and_bevy_layout(self):
        sprites = [
            self._sprite(
                "char_kaenyn_audsen_idle_se_00_t1",
                32,
                32,
                STAR_GOLD,
                sidecar={"duration_ms": 200, "line": "Audsen", "caste": "red-blood"},
            ),
            self._sprite(
                "char_kaenyn_audsen_idle_se_01_t1",
                32,
                32,
                VOID_INK,
                sidecar={"duration_ms": 200, "line": "Audsen", "caste": "red-blood"},
            ),
            self._sprite(
                "tile_grass_meadow_00_day_t1",
                32,
                16,
                GRASS_LIT,
                sidecar={"diamond_mask": True},
            ),
        ]
        pages = ap.pack_sprites(sprites, max_size=128, padding=1)
        meta = ap.build_atlas_metadata("varif_test_t1", pages)
        self.assertEqual(meta["schema"], "varif-atlas/1")
        self.assertEqual(meta["filter"], "nearest")
        self.assertEqual(meta["origin"], "y_up")
        self.assertEqual(meta["ppu"], 1)
        self.assertEqual(meta["tile_size"], [32, 16])
        self.assertEqual(meta["padding"], 1)
        ids = {s["id"] for s in meta["sprites"]}
        self.assertEqual(
            ids,
            {
                "char_kaenyn_audsen_idle_se_00_t1",
                "char_kaenyn_audsen_idle_se_01_t1",
                "tile_grass_meadow_00_day_t1",
            },
        )
        char0 = next(s for s in meta["sprites"] if s["id"].endswith("_00_t1") and s["category"] == "char")
        self.assertEqual(char0["pivot"], [0.5, 0.0])
        self.assertEqual(char0["duration_ms"], 200)
        tile = next(s for s in meta["sprites"] if s["category"] == "tile")
        self.assertEqual(tile["kind"], "floor")
        self.assertEqual(tile["mode"], "day")
        self.assertEqual(tile["palette"], "core+daylight")

        # Y-up rect vs Y-down rect consistency: y_up = page_h - y_down - h
        page_h = pages[0]["height"]
        for s in meta["sprites"]:
            x, y_up, w, h = s["rect"]
            xd, yd, wd, hd = s["rect_y_down"]
            self.assertEqual((x, w, h), (xd, wd, hd))
            self.assertEqual(y_up, page_h - yd - h)

        # Bevy TextureAtlasLayout textures use Y-down min/max.
        layout = meta["bevy_layouts"][0]
        self.assertEqual(layout["size"], [pages[0]["width"], pages[0]["height"]])
        self.assertEqual(len(layout["textures"]), 3)
        for tex in layout["textures"]:
            self.assertIn("min", tex)
            self.assertIn("max", tex)
            self.assertEqual(len(tex["min"]), 2)
            self.assertEqual(len(tex["max"]), 2)

        # Animation grouping for the two idle frames.
        anim_keys = list(meta["animations"])
        self.assertTrue(any("idle_se" in k for k in anim_keys))
        idle = next(v for k, v in meta["animations"].items() if "idle_se" in k)
        self.assertEqual(len(idle["frames"]), 2)
        self.assertEqual([f["frame"] for f in idle["frames"]], [0, 1])

    def test_end_to_end_cli_writes_png_json_and_passes_palette_check(self):
        src_dir = self.d / "src"
        src_dir.mkdir()
        write_png(src_dir / "char_kaenyn_audsen_idle_se_00_t1.png", 32, 32, STAR_GOLD)
        write_png(src_dir / "tile_grass_meadow_00_day_t1.png", 32, 16, GRASS_LIT)
        out_dir = self.d / "out"
        buf = io.StringIO()
        with redirect_stdout(buf):
            code = ap.main([
                str(src_dir),
                "--out", str(out_dir),
                "--name", "varif_mix_t1",
                "--max-size", "128",
                "--padding", "1",
                "--extrude", "1",
                "--report",
            ])
        self.assertEqual(code, 0, buf.getvalue())
        self.assertTrue((out_dir / "varif_mix_t1.png").is_file())
        meta = json.loads((out_dir / "varif_mix_t1.json").read_text(encoding="utf-8"))
        self.assertEqual(meta["name"], "varif_mix_t1")
        self.assertEqual(len(meta["sprites"]), 2)
        self.assertIn("fill=", buf.getvalue())
        # Packed page is on-palette.
        checker = pc.Checker(pc.load_palette(pc.default_palette_path()))
        self.assertEqual(checker.check_file(out_dir / "varif_mix_t1.png")["status"], "pass")

    def test_no_new_colours_and_oversized_sprite_errors(self):
        sprites = [self._sprite("char_a_idle_se_00_t1", 32, 32, STAR_GOLD)]
        pages = ap.pack_sprites(sprites, max_size=64, padding=1)
        self.assertEqual(ap.verify_no_new_colours(sprites, pages), set())
        # Inject a rogue colour into the packed page and confirm detection.
        pages[0]["rows"][0][0] = HOT_PINK + (255,)
        self.assertEqual(ap.verify_no_new_colours(sprites, pages), {HOT_PINK})

        # 61x61 + padding 2 on each side = 65 > max_size 64.
        huge = self._sprite("char_huge_idle_se_00_t1", 61, 61, STAR_GOLD)
        with self.assertRaises(ap.AtlasPackError):
            ap.pack_sprites([huge], max_size=64, padding=2)


if __name__ == "__main__":
    unittest.main()
