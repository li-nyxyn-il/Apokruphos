#!/usr/bin/env python3
"""Puts a finished model into the game: checks the .glb, copies it, lists it.

    python varif-art/tools/import_model.py item_niaviopti
    python varif-art/tools/import_model.py prop_well --kind Prop --tris 800

It finds <key>.glb under varif-art/models/ and checks it with check_glb.py,
in Blender. Only a model that passes is copied, to varif-game/assets/models/.
A model that is new to the game is added to varif-game/data/render/models.ron,
which needs --kind: HeldItem, Prop or Building.

Blender is found in the BLENDER environment variable, on the PATH, or in its
usual places. Exit code: 0 imported, 1 the model failed its check, 2 usage error.
"""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CHECKER = ROOT / ".claude/skills/modeling-game-assets/scripts/check_glb.py"
KINDS = ("HeldItem", "Prop", "Building")
END = "    },\n)"


class ImportFailed(Exception):
    """Why a model was not imported, and the exit code."""

    def __init__(self, why: str, code: int = 2):
        super().__init__(why)
        self.code = code


def find_blender() -> str:
    usual = [Path("D:/Blender/blender.exe"), Path("/Applications/Blender.app/Contents/MacOS/Blender")]
    usual += sorted(Path("C:/Program Files/Blender Foundation").glob("*/blender.exe"), reverse=True)
    for found in (os.environ.get("BLENDER"), shutil.which("blender"), *usual):
        if found and Path(found).is_file():
            return str(found)
    raise ImportFailed("Blender was not found. Put the path of its program in BLENDER.")


def check(glb: Path, limits: list[str]) -> bool:
    """Runs check_glb.py on `glb`, prints what it found, and says if it passed."""
    run = subprocess.run(
        [find_blender(), "--background", "--factory-startup", "--python", str(CHECKER), "--", str(glb), *limits],
        capture_output=True, text=True, encoding="utf8", errors="replace",
    )
    said = [line for line in run.stdout.splitlines() if line.startswith("CHECK")]
    print("\n".join(said) or run.stdout + run.stderr)
    # Blender can end with 0 without having run the script, so its word counts too.
    return run.returncode == 0 and "CHECK PASSED" in said


def find_model(root: Path, key: str) -> Path:
    found = sorted((root / "varif-art/models").rglob(f"{key}.glb"))
    if len(found) != 1:
        where = ", ".join(str(p) for p in found) or "none"
        raise ImportFailed(f"There must be one {key}.glb under varif-art/models. Found: {where}.")
    return found[0]


def listed(text: str, key: str) -> bool:
    return re.search(rf'^\s*"{re.escape(key)}"\s*:', text, re.M) is not None


def import_model(root: Path, key: str, kind: str | None, passes) -> str:
    """Imports `key` if `passes(glb)`, and says what was done."""
    if not re.fullmatch(r"[a-z0-9_]+", key):
        raise ImportFailed(f"{key!r} must be small letters, numbers and underscores.")
    glb = find_model(root, key)
    listing = root / "varif-game/data/render/models.ron"
    raw = listing.read_bytes().decode("utf8")
    text = raw.replace("\r\n", "\n")
    is_new = not listed(text, key)
    if is_new and kind is None:
        raise ImportFailed(f"{key} is new to the game. Say what it is: --kind {', '.join(KINDS)}.")
    if is_new and text.count(END) != 1:
        raise ImportFailed(f"{listing} does not end as expected. Add {key} to it by hand first.")
    if not passes(glb):
        raise ImportFailed(f"{key} was not imported: it failed its check.", 1)
    to = root / f"varif-game/assets/models/{key}.glb"
    to.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(glb, to)
    if is_new:
        text = text.replace(END, f'        "{key}": (kind: {kind}),\n{END}')
        listing.write_bytes((text.replace("\n", "\r\n") if "\r\n" in raw else text).encode("utf8"))
    done = f"Imported {key} ({to.stat().st_size / 1024:.0f} KB)"
    return f"{done} and listed it as a {kind}." if is_new else f"{done}."


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("key", help="the model's file name, without .glb")
    ap.add_argument("--kind", choices=KINDS, help="what it is, for a model new to the game")
    ap.add_argument("--tris", type=int, help="most triangles allowed")
    ap.add_argument("--tpm", type=float, help="texels per metre")
    a = ap.parse_args(argv)
    limits = [part for name in ("tris", "tpm") if (value := getattr(a, name)) is not None
              for part in (f"--{name}", str(value))]
    try:
        print(import_model(ROOT, a.key, a.kind, lambda glb: check(glb, limits)))
    except ImportFailed as failed:
        print(failed, file=sys.stderr)
        return failed.code
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
