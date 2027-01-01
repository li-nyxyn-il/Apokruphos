"""Makes the ground textures that are ours, not a download: meadow, steppe,
sage flats, piedmont and mossy pebbles.

Each is laid out by the height map of a texture the game already has, with a
slower tiling noise under it so that the grass stands in clumps, and coloured
by rank: so many per cent of the texels in each palette colour, darkest in the
hollows. Every colour is a palette colour and every texture tiles. The normal
and roughness maps are the source texture's own.

Run from anywhere:  python3 varif-art/tools/ground_textures.py
Needs Pillow and numpy.
"""

import json
import shutil
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
TEXTURES = ROOT / "varif-game/assets/textures"
PALETTE = ROOT / "varif-art/style/palette-v2.5.json"
SIDE = 128

# slug: (source, seed, how much of the layout is clumps, clumps a side,
#        [(per cent of the texels, colour)], low ground first)
RECIPES = {
    # The Yhlgrym valley: "grass never so green".
    "valley_meadow": ("grass_meadow_004", 11, 0.35, 8, [
        (9, "Basin Green Shade"), (4, "Needle Lit"), (50, "Basin Green Mid"),
        (33, "Basin Green Lit"), (4, "Basin Green Highlight")]),
    # Shentzlia: dry grass over pale ground, greening where it stands thick.
    "steppe_grass": ("grass_meadow_004", 23, 0.4, 7, [
        (6, "Straw Mid"), (14, "Sun Stone"), (30, "Ornament Gold"),
        (20, "Straw Lit"), (25, "Grass Lit"), (5, "Grass Sun")]),
    # The sage flats of Upper Shentz.
    "sage_flats": ("rocky_trail_02", 37, 0.4, 7, [
        (8, "Sandstone"), (24, "Sun Stone"), (30, "Granite Lit"),
        (20, "Warm Silver"), (12, "River Teal"), (6, "Grass Mid")]),
    # The foot of the mountains in Maphlia.
    "piedmont_meadow": ("grass_meadow_004", 41, 0.35, 7, [
        (8, "Straw Shade"), (30, "Straw Mid"), (12, "Sandstone"),
        (28, "Grass Mid"), (14, "Needle Lit"), (8, "Grass Lit")]),
    # The gorge: river pebbles with moss and grass between them.
    "mossy_pebbles": ("ganges_river_pebbles", 53, 0.3, 5, [
        (14, "Grass Shade"), (18, "Needle Lit"), (14, "Basin Green Mid"),
        (16, "Granite Mid"), (18, "Sandstone"), (14, "Granite Lit"),
        (6, "Warm Silver")]),
}


def ranks(values: np.ndarray) -> np.ndarray:
    """Each value's place among them all, 0 to 1."""
    order = np.argsort(values, axis=None, kind="stable")
    out = np.empty(values.size)
    out[order] = np.arange(values.size) / values.size
    return out.reshape(values.shape)


def clumps(seed: int, across: int) -> np.ndarray:
    """Smooth noise that tiles, `across` clumps to a side, frayed."""
    draw = np.random.default_rng(seed)
    total = np.zeros((SIDE, SIDE))
    for octave, weight in ((across, 1.0), (across * 2, 0.5), (across * 4, 0.3)):
        corners = draw.random((octave, octave))
        at = np.arange(SIDE) * octave / SIDE
        low = at.astype(int)
        part = at - low
        ease = part * part * (3 - 2 * part)
        high = (low + 1) % octave
        rows = (corners[low] * (1 - ease)[:, None] + corners[high] * ease[:, None])
        total += weight * (rows[:, low] * (1 - ease) + rows[:, high] * ease)
    return total


def main() -> None:
    colours = {c["name"]: c for c in json.loads(PALETTE.read_text())["colors"]}
    manifest_path = TEXTURES / "manifest.json"
    manifest = json.loads(manifest_path.read_text())
    made = []
    for slug, (source, seed, share, across, bands) in RECIPES.items():
        assert sum(per_cent for per_cent, _ in bands) == 100, slug
        maps = {
            kind: TEXTURES / source / f"{source}_{kind}_128.png"
            for kind in ("disp", "normal_gl", "roughness")
        }
        height = ranks(np.asarray(Image.open(maps["disp"]).convert("L"), float))
        layout = ranks(height * (1 - share) + ranks(clumps(seed, across)) * share)
        edges = np.cumsum([per_cent for per_cent, _ in bands])[:-1] / 100
        band = np.digitize(layout, edges)
        swatches = [colours[name]["hex"] for _, name in bands]
        rgb = np.array([[int(s[i : i + 2], 16) for i in (1, 3, 5)] for s in swatches], "uint8")
        folder = TEXTURES / slug
        folder.mkdir(exist_ok=True)
        Image.fromarray(rgb[band]).save(folder / f"{slug}_albedo_128.png", optimize=True)
        for kind, path in maps.items():
            shutil.copyfile(path, folder / f"{slug}_{kind}_128.png")
        made.append({
            "slug": slug,
            "source_provider": "varif-art/tools/ground_textures.py",
            "source_asset_id": source,
            "palette_version": "2.5",
            "recipe": "coloured by rank over the source's height and tiling clumps, 128x128",
            "palette_compliant": True,
            "colours": [
                {"hex": colours[name]["hex"], "name": name, "ramp": colours[name]["ramp"],
                 "pixels": int((band == i).sum())}
                for i, (_, name) in enumerate(bands)
            ],
            "files": {
                kind: f"{slug}/{slug}_{kind}_128.png"
                for kind in ("albedo", "normal_gl", "roughness")
            } | {"displacement": f"{slug}/{slug}_disp_128.png"},
        })
    kept = [t for t in manifest["textures"] if t["slug"] not in RECIPES]
    manifest["textures"] = kept + made
    manifest["count"] = len(manifest["textures"])
    manifest_path.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
