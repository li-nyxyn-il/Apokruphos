"""Turns the sculpted Varif land mesh into the game's greyscale height map.

It works three ways:
- in Blender: the "Varif" tab of the 3D view's sidebar (press N);
- from a terminal, with Blender closed or open:
      blender -b varif-art/terrain/varif_world.blend \\
          --python varif-art/tools/world_map/world_heightmap.py -- full
  where `full` can also be `slice` or `preview`, and a folder to save to can
  follow it;
- imported by the script that builds the mesh, for the shared numbers.

The height map is 16-bit grey, linear, black at sea level and white at
8,000 m, looked at from straight above. The coastline always comes from the
traced coast mask and not from the mesh, so no sculpting can move it.
Nothing here writes to the game's own `data/world/maps`.
"""

import os
import re
import struct
import sys
import tempfile
import zlib
from concurrent.futures import ThreadPoolExecutor

import bpy
import numpy as np

MAP_W, MAP_H = 2770, 2316  # the strategic map, in pixels
KM_PER_PIXEL = 1.488  # 744 world cells of 2 m
EXAGGERATION = 20.0  # the mesh is this much taller than life, to be sculptable
WHITE_METRES = 8000
SHORE_METRES = 20.0
FULL_SCALE = 4
LAND_KEY = "varif_land"
HOME, LOCK = "coast_home", "coast_lock"
MASK_IMAGE = "Coast mask 4x"  # packed in the .blend
MIN_LAND_METRES = 1.0  # land is never pure black, which would mean sea


def px_to_world(x, y):
    return (x - MAP_W / 2) * KM_PER_PIXEL, (MAP_H / 2 - y) * KM_PER_PIXEL


def metres_to_z(m):
    return m * EXAGGERATION / 1000.0


# ---------------------------------------------------------------- the mesh


def land_object():
    found = [o for o in bpy.context.scene.objects if o.get(LAND_KEY)]
    if len(found) != 1:
        raise RuntimeError(f"expected one land mesh in the scene, found {len(found)}")
    return found[0]


def triangles(obj):
    """The mesh as drawn, modifiers and multires included: corner positions in
    map pixels and metres, and the triangles that index them."""
    evaluated = obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    mesh = evaluated.to_mesh()
    try:
        co = np.empty(len(mesh.vertices) * 3, np.float32)
        mesh.vertices.foreach_get("co", co)
        co = co.reshape(-1, 3)
        world = np.array(evaluated.matrix_world, np.float64)
        co = (co @ world[:3, :3].T.astype(np.float32)) + world[:3, 3].astype(np.float32)
        tri = np.empty(len(mesh.loop_triangles) * 3, np.int32)
        mesh.loop_triangles.foreach_get("vertices", tri)
    finally:
        evaluated.to_mesh_clear()
    x = co[:, 0] / KM_PER_PIXEL + MAP_W / 2
    y = MAP_H / 2 - co[:, 1] / KM_PER_PIXEL
    return x, y, co[:, 2] * (1000.0 / EXAGGERATION), tri.reshape(-1, 3)


def rasterize(x, y, z, tri, width, height):
    """Highest surface under each pixel centre, or -inf where there is none.
    `x` and `y` are in pixels of the output, from its top-left corner."""
    out = np.full(width * height, -np.inf, np.float32)
    tx, ty = x[tri], y[tri]
    x0 = np.ceil(tx.min(1) - 0.5).astype(np.int32).clip(0)
    x1 = np.floor(tx.max(1) - 0.5).astype(np.int32).clip(None, width - 1)
    y0 = np.ceil(ty.min(1) - 0.5).astype(np.int32).clip(0)
    y1 = np.floor(ty.max(1) - 0.5).astype(np.int32).clip(None, height - 1)
    area = (tx[:, 1] - tx[:, 0]) * (ty[:, 2] - ty[:, 0]) - (tx[:, 2] - tx[:, 0]) * (
        ty[:, 1] - ty[:, 0]
    )
    keep = np.nonzero((x1 >= x0) & (y1 >= y0) & (np.abs(area) > 1e-6))[0]
    size = (x1[keep] - x0[keep] + 1).astype(np.int64) * 65536 + (y1[keep] - y0[keep] + 1)
    order = np.argsort(size, kind="stable")
    keep, size = keep[order], size[order]
    starts = np.nonzero(np.diff(size, prepend=-1))[0]
    for start, end in zip(starts, np.append(starts[1:], len(keep))):
        w, h = int(size[start] >> 16), int(size[start] & 65535)
        ox, oy = np.meshgrid(np.arange(w), np.arange(h))
        ox, oy = ox.ravel(), oy.ravel()
        step = max(1, 1_500_000 // (w * h))
        for i in range(start, end, step):
            t = keep[i : min(i + step, end)]
            px, py = x0[t, None] + ox, y0[t, None] + oy
            ax, ay, inv = tx[t, 0, None], ty[t, 0, None], 1.0 / area[t, None]
            dx, dy = px + 0.5 - ax, py + 0.5 - ay
            v = (dx * (ty[t, 2, None] - ay) - (tx[t, 2, None] - ax) * dy) * inv
            u = ((tx[t, 1, None] - ax) * dy - dx * (ty[t, 1, None] - ay)) * inv
            hit = (v >= -1e-4) & (u >= -1e-4) & (u + v <= 1.0001)
            za, zb, zc = (z[tri[t, k]][:, None] for k in range(3))
            depth = za + v * (zb - za) + u * (zc - za)
            np.maximum.at(out, (py * width + px)[hit], depth[hit].astype(np.float32))
    return out.reshape(height, width)


def fill_from_neighbours(a, wanted, rounds=24):
    """Spread known heights into wanted pixels the mesh does not reach."""
    for _ in range(rounds):
        gap = wanted & np.isneginf(a)
        ys, xs = np.nonzero(gap)
        if not len(ys):
            break
        best = np.full(len(ys), -np.inf, np.float32)
        for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0)):
            ny, nx = (ys + dy).clip(0, a.shape[0] - 1), (xs + dx).clip(0, a.shape[1] - 1)
            best = np.maximum(best, a[ny, nx])
        a[ys, xs] = best
    return a


# ------------------------------------------------------------------- files


def _chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def write_png(path, width, height, strips, bits=16):
    """Write a greyscale PNG from strips of rows, compressing on several
    threads. No gamma or colour profile is written: the values are linear."""

    def pack(rows, last):
        if bits == 1:
            raw = np.packbits(rows, axis=1)
            filtered = np.zeros((len(raw), raw.shape[1] + 1), np.uint8)
            filtered[:, 1:] = raw
        else:
            raw = rows.astype(">u2").view(np.uint8).reshape(len(rows), -1)
            filtered = np.empty((len(raw), raw.shape[1] + 1), np.uint8)
            filtered[:, 0] = 1  # each byte less the same byte of the pixel before
            filtered[:, 1:3] = raw[:, :2]
            filtered[:, 3:] = raw[:, 2:] - raw[:, :-2]
        data = filtered.tobytes()
        press = zlib.compressobj(6, zlib.DEFLATED, -15)
        body = press.compress(data) + press.flush(zlib.Z_FINISH if last else zlib.Z_SYNC_FLUSH)
        return body, data

    part = str(path) + ".part"
    adler, done = 1, 0
    with open(part, "wb") as f, ThreadPoolExecutor(4) as pool:
        f.write(b"\x89PNG\r\n\x1a\n")
        f.write(_chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, bits, 0, 0, 0, 0)))
        f.write(_chunk(b"IDAT", b"\x78\x9c"))
        waiting = []

        def drain(limit):
            nonlocal adler
            while len(waiting) > limit:
                body, data = waiting.pop(0).result()
                adler = zlib.adler32(data, adler)
                f.write(_chunk(b"IDAT", body))

        for rows in strips:
            for i in range(0, len(rows), 256):
                piece = rows[i : i + 256]
                done += len(piece)
                waiting.append(pool.submit(pack, piece, done == height))
                drain(4)
        drain(0)
        if done != height:
            raise RuntimeError(f"{path}: wrote {done} rows of {height}")
        f.write(_chunk(b"IDAT", struct.pack(">I", adler)))
        f.write(_chunk(b"IEND", b""))
    os.replace(part, path)


def read_coast_mask():
    """True where there is land or lake, at 4 pixels to a map pixel. It is an
    image packed in the .blend, so the two cannot be parted."""
    import OpenImageIO as oiio

    packed = bpy.data.images.get(MASK_IMAGE)
    if packed is None or packed.packed_file is None:
        raise RuntimeError(f"this .blend has lost its \"{MASK_IMAGE}\" image")
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, "coast.png")
        with open(path, "wb") as f:
            f.write(packed.packed_file.data)
        return _read_mask_file(oiio.ImageInput.open(path))


def _read_mask_file(image):
    if image is None:
        raise RuntimeError("the coast mask is not a readable PNG")
    spec = image.spec()
    if (spec.width, spec.height) != (MAP_W * FULL_SCALE, MAP_H * FULL_SCALE):
        image.close()
        raise RuntimeError(
            f"the coast mask is {spec.width} x {spec.height}, not the whole map at 4x"
        )
    out = np.empty((spec.height, spec.width), bool)
    for y in range(0, spec.height, 1024):
        end = min(y + 1024, spec.height)
        out[y:end] = np.asarray(image.read_scanlines(0, 0, y, end, 0, 0, 1, "uint8")).reshape(
            end - y, spec.width
        ) > 127
    image.close()
    return out


def game_grid(maps_folder):
    """The rectangle the game's biome map covers: scale, offset and size. The
    height map has to cover the same one."""
    ron = re.sub(r"//.*", "", open(os.path.join(maps_folder, "biome.ron"), encoding="utf-8").read())
    with open(os.path.join(maps_folder, "biome.png"), "rb") as f:
        width, height = struct.unpack(">II", f.read(24)[16:24])
    scale = re.search(r"scale:\s*Some\((\d+)\)", ron)
    offset = re.search(r"offset:\s*\((\d+),\s*(\d+)\)", ron)
    return (
        int(scale.group(1)) if scale else width // MAP_W,
        (int(offset.group(1)), int(offset.group(2))) if offset else (0, 0),
        (width, height),
    )


def export(kind, out_folder, maps_folder):
    """Write one height map. Returns a line saying what was written."""
    if kind == "full":
        scale, offset, size = FULL_SCALE, (0, 0), (MAP_W * FULL_SCALE, MAP_H * FULL_SCALE)
        name = "height_full"
    elif kind == "slice":
        scale, offset, size = game_grid(maps_folder)
        name = "height_slice"
    elif kind == "preview":
        scale, offset, size = 1, (0, 0), (MAP_W, MAP_H)
        name = "height_preview"
    else:
        raise ValueError(f"unknown export {kind!r}: use full, slice or preview")
    if scale > FULL_SCALE or FULL_SCALE % scale:
        raise RuntimeError(f"cannot export at {scale}x from a {FULL_SCALE}x coast mask")

    obj = land_object()
    mode = obj.mode
    if mode != "OBJECT":  # brings the latest strokes into the mesh
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.mode_set(mode="OBJECT")
    try:
        x, y, z, tri = triangles(obj)
    finally:
        if mode != "OBJECT":
            bpy.ops.object.mode_set(mode=mode)
    x, y = x * scale - offset[0], y * scale - offset[1]
    coast = read_coast_mask()
    step = FULL_SCALE // scale
    coast = coast[step // 2 :: step, step // 2 :: step]
    coast = coast[offset[1] : offset[1] + size[1], offset[0] : offset[0] + size[0]]
    top, low = y[tri].min(1), y[tri].max(1)
    peak = [0.0]
    grey_per_metre = 65535 / WHITE_METRES
    if kind == "preview":
        grey_per_metre = 65535 / max(1.0, float(z.max()))

    def strips(rows=1024, margin=32):
        for y0 in range(0, size[1], rows):
            y1 = min(y0 + rows, size[1])
            a, b = max(0, y0 - margin), min(size[1], y1 + margin)
            near = tri[(low >= a) & (top <= b)]
            metres = rasterize(x, y - a, z, near, size[0], b - a)
            land = coast[a:b]
            metres = fill_from_neighbours(metres, land)
            metres[np.isneginf(metres)] = SHORE_METRES
            peak[0] = max(peak[0], float(metres[land].max(initial=0)))
            grey = np.rint(np.maximum(metres, MIN_LAND_METRES) * grey_per_metre)
            grey = np.where(land, grey.clip(1, 65535), 0).astype(np.uint16)
            yield grey[y0 - a : y1 - a]

    os.makedirs(out_folder, exist_ok=True)
    path = os.path.join(out_folder, name + ".png")
    write_png(path, size[0], size[1], strips())
    if kind != "preview":
        with open(os.path.join(out_folder, name + ".ron"), "w", encoding="utf-8", newline="\n") as f:
            f.write(
                "// The height map from the Blender sculpt (varif-art/terrain): 16-bit grey,\n"
                f"// black at sea level, white at {WHITE_METRES} m.\n"
                f"(\n    scale: Some({scale}),\n    offset: ({offset[0]}, {offset[1]}),\n"
                f"    sea_level: 0,\n    white_metres: {WHITE_METRES},\n)\n"
            )
    line = f"{path}: {size[0]} x {size[1]}, highest point {peak[0]:.0f} m"
    if peak[0] > WHITE_METRES:
        line += f" (WARNING: everything over {WHITE_METRES} m came out flat white)"
    return line


def protect_coast(obj):
    """Put the coastline back where it was traced and mask it again."""
    mesh = obj.data
    if HOME not in mesh.attributes or LOCK not in mesh.attributes:
        raise RuntimeError("this mesh has lost its coast data (was it remeshed?)")
    n = len(mesh.vertices)
    lock = np.empty(n, bool)
    mesh.attributes[LOCK].data.foreach_get("value", lock)
    home, co = np.empty(n * 3, np.float32), np.empty(n * 3, np.float32)
    mesh.attributes[HOME].data.foreach_get("vector", home)
    mesh.vertices.foreach_get("co", co)
    home, co = home.reshape(-1, 3), co.reshape(-1, 3)
    moved = int((np.abs(co - home).max(1) > 1e-3)[lock].sum())
    co[lock] = home[lock]
    mesh.vertices.foreach_set("co", co.ravel())
    mask = mesh.attributes.get(".sculpt_mask") or mesh.attributes.new(
        ".sculpt_mask", "FLOAT", "POINT"
    )
    values = np.empty(n, np.float32)
    mask.data.foreach_get("value", values)
    values[lock] = 1.0
    mask.data.foreach_set("value", values)
    mesh.update()
    return moved


# ------------------------------------------------------------ the side panel


class VARIF_OT_export(bpy.types.Operator):
    bl_idname = "varif.export_height"
    bl_label = "Export height map"
    bl_description = "Bake the land mesh to a 16-bit greyscale PNG. Blender waits while it runs"
    kind: bpy.props.StringProperty(default="full")

    def execute(self, context):
        s = context.scene
        try:
            line = export(
                self.kind,
                bpy.path.abspath(s.varif_export_folder),
                bpy.path.abspath(s.varif_maps_folder),
            )
        except Exception as error:
            self.report({"ERROR"}, str(error))
            return {"CANCELLED"}
        self.report({"INFO"}, line)
        return {"FINISHED"}


class VARIF_OT_protect(bpy.types.Operator):
    bl_idname = "varif.protect_coast"
    bl_label = "Restore and protect coastline"
    bl_description = "Put the coastline back where the map has it and mask it from sculpting"
    bl_options = {"REGISTER", "UNDO"}

    def execute(self, context):
        try:
            obj = land_object()
            mode = obj.mode
            if mode != "OBJECT":
                bpy.ops.object.mode_set(mode="OBJECT")
            moved = protect_coast(obj)
            if mode != "OBJECT":
                bpy.ops.object.mode_set(mode=mode)
        except Exception as error:
            self.report({"ERROR"}, str(error))
            return {"CANCELLED"}
        self.report({"INFO"}, f"Coastline protected; {moved} points moved back")
        return {"FINISHED"}


class VARIF_PT_panel(bpy.types.Panel):
    bl_label = "Varif world map"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Varif"

    def draw(self, context):
        col = self.layout.column(align=True)
        col.operator("varif.protect_coast", icon="LOCKED")
        col.separator()
        col.label(text="Greyscale height map:")
        for kind, text in (
            ("preview", "Quick preview"),
            ("slice", "Area the game uses now"),
            ("full", "Whole world, full size"),
        ):
            col.operator("varif.export_height", text=text, icon="IMAGE_DATA").kind = kind
        col.separator()
        col.prop(context.scene, "varif_export_folder", text="Save to")


CLASSES = (VARIF_OT_export, VARIF_OT_protect, VARIF_PT_panel)
FOLDERS = {
    "varif_export_folder": "//../../varif-game/exports/",
    "varif_maps_folder": "//../../varif-game/data/world/maps/",
}


def register():
    for name, default in FOLDERS.items():
        setattr(
            bpy.types.Scene, name, bpy.props.StringProperty(subtype="DIR_PATH", default=default)
        )
    for cls in CLASSES:
        old = getattr(bpy.types, cls.__name__, None)
        if old:
            bpy.utils.unregister_class(old)
        bpy.utils.register_class(cls)


def unregister():
    for cls in reversed(CLASSES):
        bpy.utils.unregister_class(cls)
    for name in FOLDERS:
        delattr(bpy.types.Scene, name)


def main(args):
    folders = [bpy.path.abspath(FOLDERS[k]) for k in FOLDERS]
    if len(args) > 1:
        folders[0] = args[1]
    print(export(args[0], *folders))


if __name__ == "__main__":
    if bpy.app.background and "--" in sys.argv:
        try:
            main(sys.argv[sys.argv.index("--") + 1 :])
        except Exception as error:
            print(f"error: {error}", file=sys.stderr)
            sys.exit(1)
    else:
        register()
