"""Checks an exported .glb against the game's rules. Exit code 1 if it fails.

    blender --background --factory-startup --python check_glb.py -- FILE.glb [--tris 1500] [--tpm 80]

It reads the exported file, not the .blend, because the .glb is what ships.
"""
import argparse, json, math, re, struct, sys
from pathlib import Path

import bpy
import numpy as np

MIN_ROUGHNESS = 0.35  # varif-game/data/render/materials.ron: smoother sparkles at 640 x 360
ROOT = Path(__file__).resolve().parents[4]


def newest_palette():
    key = lambda p: tuple(int(n) for n in re.findall(r"\d+", p.stem))
    return max((ROOT / "varif-art/style").glob("palette-v*.json"), key=key)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("glb")
    ap.add_argument("--tris", type=int, default=1500, help="most triangles allowed")
    ap.add_argument("--tpm", type=float, default=80, help="texels per metre")
    a = ap.parse_args(sys.argv[sys.argv.index("--") + 1:])
    fails, notes = [], []

    raw = Path(a.glb).read_bytes()
    doc = json.loads(raw[20:20 + struct.unpack("<I", raw[12:16])[0]])
    for node in doc["nodes"]:
        moved = {k for k in ("translation", "rotation", "scale", "matrix") if k in node}
        if moved:
            fails.append(f"node {node.get('name')} has a leftover {sorted(moved)}: apply it before export")
    if doc.get("cameras") or "KHR_lights_punctual" in doc.get("extensionsUsed", []):
        fails.append("cameras or lights were exported")
    if any(s.get("magFilter") != 9728 for s in doc.get("samplers", [{}])):
        fails.append("a texture is not nearest-filtered (Closest)")

    palette_file = newest_palette()
    palette = {c["hex"].upper() for c in json.loads(palette_file.read_text(encoding="utf8"))["colors"]}

    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(Path(a.glb).resolve()))
    meshes = [o for o in bpy.data.objects if o.type == "MESH"]

    def image_of(slot, role):
        """The image a glTF material uses for `role`, as rows of RGBA from the top."""
        ref = slot.get(role)
        if ref is None:
            return None
        src = doc["images"][doc["textures"][ref["index"]]["source"]]
        im = next(i for i in bpy.data.images if i.name.split(".")[0] == src["name"].split(".")[0])
        w, h = im.size
        return np.array(im.pixels[:]).reshape(h, w, 4)

    size = None
    for mat in doc.get("materials", []):
        pbr = mat.get("pbrMetallicRoughness", {})
        base = image_of(pbr, "baseColorTexture")
        if base is None:
            fails.append(f"{mat['name']}: no base colour texture")
            continue
        size = base.shape[1], base.shape[0]
        used = {"#%02X%02X%02X" % tuple(int(round(v * 255)) for v in p[:3]) for p in base.reshape(-1, 4)}
        if used - palette:
            fails.append(f"{mat['name']}: colours not in {palette_file.name}: {sorted(used - palette)}")
        mr = image_of(pbr, "metallicRoughnessTexture")
        if mr is None:
            rough, metal = np.array([pbr.get("roughnessFactor", 1)]), np.array([pbr.get("metallicFactor", 1)])
        else:
            rough, metal = mr[..., 1], mr[..., 2]
        if rough.min() < MIN_ROUGHNESS - 0.003:
            fails.append(f"{mat['name']}: roughness {rough.min():.2f} is under {MIN_ROUGHNESS}: it will sparkle")
        if ((metal > 0.01) & (metal < 0.99)).any():
            fails.append(f"{mat['name']}: metallic must be 0 or 1, not in between")
        notes.append(f"{mat['name']}: {len(used)} colours, roughness {rough.min():.2f} to {rough.max():.2f}, "
                     f"{100 * (metal > 0.5).mean():.0f}% of the sheet is metal")

    tris, dens, area, lo, hi = 0, [], [], [math.inf] * 3, [-math.inf] * 3
    for ob in meshes:
        me = ob.data
        me.calc_loop_triangles()
        tris += len(me.loop_triangles)
        for v in me.vertices:
            p = ob.matrix_world @ v.co
            lo, hi = [min(x, y) for x, y in zip(lo, p)], [max(x, y) for x, y in zip(hi, p)]
        if size is None or not me.uv_layers:
            continue
        uv = me.uv_layers[0].data
        for t in me.loop_triangles:
            p, q = [me.vertices[i].co for i in t.vertices], [uv[i].uv for i in t.loops]
            world = (p[1] - p[0]).cross(p[2] - p[0]).length / 2
            if world < 1e-10:
                fails.append("a triangle has no area")
                continue
            u, v = q[1] - q[0], q[2] - q[0]
            dens.append(math.sqrt(abs(u.x * v.y - v.x * u.y) / 2 * size[0] * size[1] / world))
            area.append(world)
    if tris > a.tris:
        fails.append(f"{tris} triangles, over the {a.tris} asked for")
    if dens:
        order = np.argsort(dens)
        median = float(np.array(dens)[order][np.searchsorted(np.cumsum(np.array(area)[order]) / sum(area), 0.5)])
        notes.append(f"{median:.0f} texels a metre (median by area)")
        if abs(median - a.tpm) > a.tpm * 0.2:
            fails.append(f"{median:.0f} texels a metre, not about {a.tpm:.0f}")
    if not all(l - 0.01 <= 0 <= h + 0.01 for l, h in zip(lo, hi)):
        fails.append("the origin is outside the model")

    size3 = " x ".join(f"{h - l:.3f}" for l, h in zip(lo, hi))
    print(f"CHECK {Path(a.glb).name}: {tris} triangles, {size3} m (Blender x, y, z), against {palette_file.name}")
    for n in notes:
        print("CHECK   ", n)
    for f in dict.fromkeys(fails):
        print("CHECK FAIL", f)
    print("CHECK", "FAILED" if fails else "PASSED")
    return 1 if fails else 0


try:
    code = main()
except Exception:
    import traceback
    traceback.print_exc()
    code = 2
sys.stdout.flush()
sys.exit(code)
