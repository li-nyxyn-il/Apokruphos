"""Tests for import_model.py, without Blender."""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from import_model import ImportFailed, import_model  # noqa: E402

LISTING = '(\n    format: 1,\n    models: {\n        "item_old": (kind: HeldItem),\n    },\n)\n'


class ImportModel(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.listing = self.root / "varif-game/data/render/models.ron"
        self.listing.parent.mkdir(parents=True)
        self.listing.write_bytes(LISTING.encode())
        for key in ("item_old", "prop_well"):
            glb = self.root / f"varif-art/models/some/{key}.glb"
            glb.parent.mkdir(parents=True, exist_ok=True)
            glb.write_bytes(b"new")

    def shipped(self, key):
        return self.root / f"varif-game/assets/models/{key}.glb"

    def test_a_model_that_passes_is_copied_and_a_listed_one_keeps_its_line(self):
        import_model(self.root, "item_old", None, lambda glb: True)
        self.assertEqual(self.shipped("item_old").read_bytes(), b"new")
        self.assertEqual(self.listing.read_text(), LISTING)

    def test_a_new_model_is_listed(self):
        for ending in ("\n", "\r\n"):
            self.listing.write_bytes(LISTING.replace("\n", ending).encode())
            import_model(self.root, "prop_well", "Prop", lambda glb: True)
            wanted = LISTING.replace("    },\n)", '        "prop_well": (kind: Prop),\n    },\n)')
            self.assertEqual(self.listing.read_bytes().decode(), wanted.replace("\n", ending))

    def test_a_model_that_fails_changes_nothing(self):
        self.shipped("item_old").parent.mkdir(parents=True)
        self.shipped("item_old").write_bytes(b"old")
        for key, kind in (("item_old", None), ("prop_well", "Prop")):
            with self.assertRaises(ImportFailed) as failed:
                import_model(self.root, key, kind, lambda glb: False)
            self.assertEqual(failed.exception.code, 1)
        self.assertEqual(self.shipped("item_old").read_bytes(), b"old")
        self.assertFalse(self.shipped("prop_well").exists())
        self.assertEqual(self.listing.read_text(), LISTING)

    def test_a_new_model_needs_a_kind_and_a_missing_one_is_told_of(self):
        never = lambda glb: self.fail("checked a model that cannot be imported")
        for key, says in (("prop_well", "--kind"), ("item_none", "Found: none"), ("../x", "small letters")):
            with self.assertRaisesRegex(ImportFailed, says):
                import_model(self.root, key, None, never)


if __name__ == "__main__":
    unittest.main()
