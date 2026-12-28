"""Builds the starting land mesh of Varif from the hand-drawn Umbara map.

    blender -b --factory-startup --python-exit-code 1 \\
        --python varif-art/tools/world_map/build_world_mesh.py -- [output.blend]

It refuses to replace a .blend that is already there, since that one may hold
sculpting. The heights are only a base to sculpt over: PLACEHOLDER numbers,
not decisions about the world.
"""

import os
import sys
import tempfile

import bpy
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.dont_write_bytecode = True

import map_layers as ml  # noqa: E402
import world_heightmap as wh  # noqa: E402

REPO = os.path.normpath(os.path.join(HERE, "..", "..", ".."))
MAP_IMAGE = os.path.join(REPO, "varif-game", "data", "umbara_roads_only.png")
ROADS = os.path.join(REPO, "varif-game", "data", "world", "roads.ron")
TERRAIN = os.path.join(REPO, "varif-art", "terrain")

SPACING = 2  # map pixels between mesh points: about 3 km

# PLACEHOLDER heights, in metres.
INLAND = 130.0  # how far flat land climbs above the shore
MOUNTAINS = 2800.0  # how high the thickest hash lines stand
CLIFF = 300.0  # the Maphyk plateau's edge over the Koloudian desert
CLIFF_REACH = 160.0  # map pixels until the plateau has eased back down

# The thin line just north of the road from Sthepenhall to Ayn-Daiun, then on
# through the inlet, so the plateau's south coast stands high as well.
CLIFF_LINE = [
    (1210.5, 1308), (1227.5, 1316.8), (1243.8, 1317), (1251.3, 1321.3), (1272.5, 1326.3),
    (1292.5, 1330.8), (1312.5, 1337), (1335, 1346.3), (1350, 1356.3), (1365, 1366.3),
    (1390, 1372.5), (1417.5, 1377), (1433.8, 1378.3), (1446.3, 1388.8), (1465, 1391.8),
    (1475, 1396.3), (1493.8, 1396.3), (1512.5, 1384.3), (1523.8, 1379.5), (1550, 1378.3),
    (1585, 1381), (1649, 1388), (1715, 1396), (1781, 1408), (1860, 1425),
]  # fmt: skip
CLIFF_LAND_END = 1550.0  # east of this the line is over water

LAND, LAKE, WALL = 1, 2, 3  # face sets


def smooth(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def near_cliff(x, y):
    """For each point: nearest point on the cliff line, and the distance to
    it (positive on the plateau's side)."""
    best = np.full(x.shape, np.inf, np.float32)
    nx, ny, side = (np.zeros(x.shape, np.float32) for _ in range(3))
    for (x0, y0), (x1, y1) in zip(CLIFF_LINE, CLIFF_LINE[1:]):
        dx, dy = x1 - x0, y1 - y0
        length = float(np.hypot(dx, dy))
        t = np.clip(((x - x0) * dx + (y - y0) * dy) / length**2, 0, 1)
        qx, qy = x0 + t * dx, y0 + t * dy
        d = np.hypot(x - qx, y - qy)
        hit = d < best
        best = np.where(hit, d, best)
        nx, ny = np.where(hit, qx, nx), np.where(hit, qy, ny)
        # On the map y runs down, so the plateau (north) is where this is < 0.
        side = np.where(hit, dx * (y - y0) - dy * (x - x0), side)
    return nx, ny, np.where(side <= 0, best, -best)


def cliff_lift(signed, x):
    ends = smooth(CLIFF_LINE[0][0], 1290, x) * (1 - smooth(1770, CLIFF_LINE[-1][0], x))
    return CLIFF * ends * (1 - smooth(0, CLIFF_REACH, signed)) * (signed >= -1e-3)


def no_corner_touches(solid):
    """Two cells must not meet at a corner only; fill one of the gaps."""
    solid = solid.copy()
    while True:
        a, b, c, d = solid[:-1, :-1], solid[:-1, 1:], solid[1:, :-1], solid[1:, 1:]
        one, two = a & d & ~b & ~c, b & c & ~a & ~d
        if not (one.any() or two.any()):
            return solid
        solid[:-1, 1:] |= one
        solid[:-1, :-1] |= two


def corners_touching(cells):
    """Grid corners that touch at least one of the given cells."""
    p = np.pad(cells, 1)
    return p[:-1, :-1] | p[:-1, 1:] | p[1:, :-1] | p[1:, 1:]


def slide_to_edge(field, x, y, limit):
    """Move points onto the 0.5 line of a soft mask, by at most `limit`."""
    x, y = x.astype(np.float32), y.astype(np.float32)
    px, py = x.copy(), y.copy()
    for _ in range(8):
        v = ml.sample(field, px, py) - 0.5
        gx = ml.sample(field, px + 0.5, py) - ml.sample(field, px - 0.5, py)
        gy = ml.sample(field, px, py + 0.5) - ml.sample(field, px, py - 0.5)
        k = v / np.maximum(gx * gx + gy * gy, 0.01)
        dx, dy = px - np.clip(k * gx, -0.7, 0.7) - x, py - np.clip(k * gy, -0.7, 0.7) - y
        scale = np.minimum(1, limit / np.maximum(np.hypot(dx, dy), 1e-6))
        px, py = x + dx * scale, y + dy * scale
    return px, py


def quad_area(x, y, quads):
    """Twice the area of the smaller half of each quad, however it is split;
    negative when the quad is folded."""
    qx, qy = x[quads], y[quads]
    out = np.full(len(quads), np.inf, np.float32)
    for i, j, k in ((0, 1, 2), (0, 2, 3)):
        a = (qx[:, j] - qx[:, i]) * (qy[:, k] - qy[:, i]) - (qx[:, k] - qx[:, i]) * (
            qy[:, j] - qy[:, i]
        )
        out = np.minimum(out, a)
    return out


def build_shape():
    layers = ml.read_layers(MAP_IMAGE, ROADS)
    sea, lake = layers["sea"], layers["lake"]
    dry = ml.blur(~sea, 0.7)
    wet = ml.blur(lake, 0.7)

    def cell_mean(a):
        s = SPACING
        return a.reshape(wh.MAP_H // s, s, wh.MAP_W // s, s).mean((1, 3))

    solid = no_corner_touches(cell_mean(dry) >= 0.5)
    lakes = solid & (cell_mean(wet) >= 0.5)
    rows, cols = solid.shape

    # Heights over the whole map.
    inland = np.clip((ml.soft_blur(~sea, 15.0) - 0.5) / 0.5, 0, 1)
    base = wh.SHORE_METRES + INLAND * inland
    base += MOUNTAINS * layers["mountains"] * smooth(0, 0.5, inland)
    lake_ids, lake_sizes = ml.label(ml.grow(lake, 3))
    levels = []
    for i in range(1, len(lake_sizes)):
        ring = (lake_ids == i) & ~lake
        level = float(np.percentile(base[ring], 25))
        levels.append(level)
        pool = ml.soft_blur(lake_ids == i, 10.0)
        # Ease the banks down to the water.
        base = base + (level - base) * smooth(0.02, 0.45, pool)
        base = np.where((lake_ids == i) & lake, level, base)

    # Mesh points.
    use = corners_touching(solid)
    index = np.full(use.shape, -1, np.int32)
    index[use] = np.arange(use.sum())
    gy, gx = np.nonzero(use)
    x, y = (gx * SPACING).astype(np.float32), (gy * SPACING).astype(np.float32)
    cy, cx = np.nonzero(solid)
    # Counter-clockwise seen from above (map y runs down).
    quads = np.stack(
        [index[cy, cx], index[cy + 1, cx], index[cy + 1, cx + 1], index[cy, cx + 1]], 1
    )

    outside = np.pad(~solid, 1)  # past the map's edge is not sea
    sea_corner = outside[:-1, :-1] | outside[:-1, 1:] | outside[1:, :-1] | outside[1:, 1:]
    coast = sea_corner[gy, gx]
    lake_edge = (corners_touching(lakes) & corners_touching(solid & ~lakes))[gy, gx] & ~coast

    mid_x, mid_y = (cx + 0.5) * SPACING, (cy + 0.5) * SPACING
    _, _, signed = near_cliff(mid_x, mid_y)
    plateau = np.zeros(solid.shape, bool)
    plateau[cy, cx] = signed >= 0
    near = (gx * SPACING > CLIFF_LINE[0][0]) & (gx * SPACING < CLIFF_LAND_END)
    edge = (corners_touching(plateau) & corners_touching(solid & ~plateau))[gy, gx]
    lx, ly, signed = near_cliff(x, y)
    edge &= near & (np.abs(signed) < 2 * SPACING) & ~coast & ~lake_edge

    # Pull the stair-stepped edges onto the drawn lines, then relax the points
    # beside them so the quads stay even.
    tx, ty = x.copy(), y.copy()
    limit = 0.95 * SPACING
    tx[coast], ty[coast] = slide_to_edge(dry, x[coast], y[coast], limit)
    tx[lake_edge], ty[lake_edge] = slide_to_edge(wet, x[lake_edge], y[lake_edge], limit)
    far = np.minimum(1, limit / np.maximum(np.hypot(lx - x, ly - y), 1e-6))
    tx[edge], ty[edge] = (x + (lx - x) * far)[edge], (y + (ly - y) * far)[edge]
    fixed = coast | lake_edge | edge
    for on_rim, value in ((gx == 0, 0), (gx == cols, wh.MAP_W)):
        tx[on_rim] = value
    for on_rim, value in ((gy == 0, 0), (gy == rows, wh.MAP_H)):
        ty[on_rim] = value
    rim = (gx == 0) | (gx == cols) | (gy == 0) | (gy == rows)
    loose = np.zeros(len(x), bool)
    grid = np.zeros(use.shape, bool)
    grid[gy[fixed], gx[fixed]] = True
    loose[:] = ml.grow(grid, 3)[gy, gx]
    loose &= ~fixed & ~rim
    who = np.nonzero(loose)[0]
    around = np.stack(
        [index[gy[who] + dy, gx[who] + dx] for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0))]
    )
    assert (around >= 0).all()

    def relax(rounds):
        for _ in range(rounds):
            tx[who] = tx[around].mean(0)
            ty[who] = ty[around].mean(0)

    relax(12)
    # Any quad that folded or nearly closed gives some of its pull back.
    for _ in range(30):
        bad = quad_area(tx, -ty, quads) < 0.1 * SPACING**2
        if not bad.any():
            break
        v = np.unique(quads[bad])
        v = v[fixed[v]]
        tx[v] += (x[v] - tx[v]) * 0.3
        ty[v] += (y[v] - ty[v]) * 0.3
        relax(3)
    print("quads still nearly flat:", int(bad.sum()))

    metres = ml.sample(base, tx, ty)
    _, _, signed = near_cliff(tx, ty)
    signed = np.where(edge, np.maximum(signed, 0), signed)
    lift = cliff_lift(signed, tx)
    metres = metres + lift
    is_lake = np.zeros(len(x), bool)
    is_lake[np.unique(quads[lakes[cy, cx]])] = True
    ids = lake_ids[
        np.clip(ty.astype(int), 0, wh.MAP_H - 1), np.clip(tx.astype(int), 0, wh.MAP_W - 1)
    ]
    for i, level in enumerate(levels, 1):
        metres[is_lake & (ids == i)] = level
    metres[coast] = wh.SHORE_METRES
    metres = np.maximum(metres, wh.SHORE_METRES)

    return dict(
        layers=layers, dry=dry, x=tx, y=ty, metres=metres, quads=quads, coast=coast,
        lake=lakes[cy, cx], is_lake=is_lake, cliff=edge & (lift > 30), rim=rim, levels=levels,
    )  # fmt: skip


def edge_keys(a, b):
    lo, hi = np.minimum(a, b).astype(np.int64), np.maximum(a, b).astype(np.int64)
    return (lo << 32) | hi


def make_mesh(s):
    quads, n = s["quads"], len(s["x"])
    wx, wy = wh.px_to_world(s["x"], s["y"])
    co = np.stack([wx, wy, wh.metres_to_z(s["metres"])], 1).astype(np.float32)

    # Edges with a face on one side only are the coast, or the map's own edge.
    a, b = quads.ravel(), np.roll(quads, -1, axis=1).ravel()
    keys = edge_keys(a, b)
    _, first, count = np.unique(keys, return_index=True, return_counts=True)
    single = first[count == 1]
    ea, eb = a[single], b[single]
    on_rim = s["rim"][ea] & s["rim"][eb]
    straight = (s["x"][ea] == s["x"][eb]) | (s["y"][ea] == s["y"][eb])
    coastal = ~(on_rim & straight)
    ea, eb = ea[coastal], eb[coastal]

    # A wall under the coast, down through the water.
    top = np.unique(np.concatenate([ea, eb]))
    below = np.full(n, -1, np.int32)
    below[top] = n + np.arange(len(top))
    foot = co[top].copy()
    foot[:, 2] = wh.metres_to_z(-60)
    co = np.concatenate([co, foot])
    walls = np.stack([eb, ea, below[ea], below[eb]], 1)
    faces = np.concatenate([quads, walls]).astype(np.int32)
    sets = np.concatenate([np.where(s["lake"], LAKE, LAND), np.full(len(walls), WALL)])

    mesh = bpy.data.meshes.new("VARIF_Land")
    mesh.vertices.add(len(co))
    mesh.vertices.foreach_set("co", co.ravel())
    mesh.loops.add(faces.size)
    mesh.loops.foreach_set("vertex_index", faces.ravel())
    mesh.polygons.add(len(faces))
    mesh.polygons.foreach_set("loop_start", np.arange(0, faces.size, 4, dtype=np.int32))
    mesh.update(calc_edges=True)
    assert not mesh.validate(), "the mesh had faults"
    mesh.shade_smooth()

    lock = np.zeros(len(co), bool)
    lock[: n][s["coast"]] = True
    lock[n:] = True
    held = lock.copy()
    held[: n] |= s["is_lake"]

    def put(name, kind, domain, field, values):
        mesh.attributes.new(name, kind, domain).data.foreach_set(field, values)

    put(wh.LOCK, "BOOLEAN", "POINT", "value", lock)
    put(wh.HOME, "FLOAT_VECTOR", "POINT", "vector", co.ravel())
    put(".sculpt_mask", "FLOAT", "POINT", "value", held.astype(np.float32))
    put(".sculpt_face_set", "INT", "FACE", "value", sets.astype(np.int32))

    # Hard edges: the lip of the coast, and the top of the cliff.
    ev = np.empty(len(mesh.edges) * 2, np.int32)
    mesh.edges.foreach_get("vertices", ev)
    ev = ev.reshape(-1, 2)
    hard = np.isin(edge_keys(ev[:, 0], ev[:, 1]), edge_keys(ea, eb))
    cliff = np.append(s["cliff"], np.zeros(len(top), bool))
    ridge = cliff[ev[:, 0]] & cliff[ev[:, 1]]
    put("sharp_edge", "BOOLEAN", "EDGE", "value", hard | ridge)
    put("crease_edge", "FLOAT", "EDGE", "value", (hard | ridge).astype(np.float32))

    # The drawn map, laid flat over the land.
    uv = np.stack(
        [co[:, 0] / wh.KM_PER_PIXEL / wh.MAP_W + 0.5, co[:, 1] / wh.KM_PER_PIXEL / wh.MAP_H + 0.5], 1
    )
    mesh.uv_layers.new(name="Map").data.foreach_set("uv", uv[faces.ravel()].ravel())
    print(
        f"land mesh: {len(co)} points, {len(faces)} faces, {int(hard.sum())} coast edges,",
        f"{int(ridge.sum())} cliff edges, highest {s['metres'].max():.0f} m,",
        "lakes at", [round(v) for v in s["levels"]], "m",
    )  # fmt: skip
    return mesh


def map_material(name, image, tint):
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    nodes, links = material.node_tree.nodes, material.node_tree.links
    shader = next(n for n in nodes if n.type == "BSDF_PRINCIPLED")
    shader.inputs["Roughness"].default_value = 1.0
    texture = nodes.new("ShaderNodeTexImage")
    texture.image = image
    texture.location = (-400, 200)
    links.new(texture.outputs["Color"], shader.inputs["Base Color"])
    nodes.active = texture  # what the solid view's Texture colour shows
    material.diffuse_color = tint
    return material


def make_scene(mesh):
    scene = bpy.context.scene
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj)
    scene.unit_settings.system = "NONE"
    image = bpy.data.images.load(MAP_IMAGE)
    image.name = "Umbara map"
    image.pack()

    def collection(name):
        c = bpy.data.collections.new(name)
        scene.collection.children.link(c)
        return c

    world, reference = collection("World"), collection("Reference")
    land = bpy.data.objects.new("VARIF_Land", mesh)
    land[wh.LAND_KEY] = True
    land.lock_location = land.lock_rotation = land.lock_scale = (True, True, True)
    mesh.materials.append(map_material("Land (drawn map)", image, (0.58, 0.52, 0.18, 1)))
    mesh.use_mirror_x = mesh.use_mirror_y = mesh.use_mirror_z = False
    world.objects.link(land)

    w, h = wh.MAP_W * wh.KM_PER_PIXEL, wh.MAP_H * wh.KM_PER_PIXEL
    flat = bpy.data.meshes.new("VARIF_Sea")
    corners = [(-w / 2, -h / 2, 0), (w / 2, -h / 2, 0), (w / 2, h / 2, 0), (-w / 2, h / 2, 0)]
    flat.from_pydata(corners, [], [(0, 1, 2, 3)])
    uv = flat.uv_layers.new(name="Map")
    uv.data.foreach_set("uv", [0, 0, 1, 0, 1, 1, 0, 1])
    flat.materials.append(map_material("Sea (drawn map)", image, (0.12, 0.17, 0.18, 1)))
    sea = bpy.data.objects.new("VARIF_Sea", flat)
    sea.hide_select = True
    world.objects.link(sea)

    picture = bpy.data.objects.new("Umbara map (hidden, for tracing)", None)
    picture.empty_display_type = "IMAGE"
    picture.data = image
    picture.empty_display_size = w
    picture.location = (0, 0, wh.metres_to_z(wh.WHITE_METRES))
    picture.color[3] = 0.5
    picture.use_empty_image_alpha = True
    picture.hide_select = True
    reference.objects.link(picture)
    picture.hide_viewport = True

    sun = bpy.data.objects.new("Low sun", bpy.data.lights.new("Low sun", "SUN"))
    sun.data.energy = 3
    sun.rotation_euler = (1.05, 0, 0.7)
    world.objects.link(sun)
    camera = bpy.data.objects.new("From above", bpy.data.cameras.new("From above"))
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = w
    camera.data.clip_end = 10000
    camera.location = (0, 0, 3000)
    world.objects.link(camera)
    scene.camera = camera
    scene.render.resolution_x, scene.render.resolution_y = wh.MAP_W, wh.MAP_H

    bpy.context.view_layer.objects.active = land
    land.select_set(True)

    # Brushes push up and down only, so the coast cannot slide sideways, and
    # keep off the seam between the land and its coast or lakes.
    bpy.ops.object.mode_set(mode="SCULPT")
    sculpt = scene.tool_settings.sculpt
    sculpt.lock_x = sculpt.lock_y = True
    sculpt.use_symmetry_x = sculpt.use_symmetry_y = sculpt.use_symmetry_z = False
    sculpt.mesh_automasking_settings.use_automasking_boundary_face_sets = True
    bpy.ops.object.mode_set(mode="OBJECT")

    for screen in bpy.data.screens:
        for area in screen.areas:
            for space in area.spaces:
                if space.type != "VIEW_3D":
                    continue
                space.clip_start, space.clip_end = 1.0, 20000.0
                space.shading.type = "SOLID"
                space.shading.color_type = "TEXTURE"
                space.shading.show_cavity = False
                space.overlay.show_floor = space.overlay.show_axis_x = False
                space.overlay.show_axis_y = False
                space.overlay.show_sculpt_face_sets = False
                space.show_region_ui = True
                if space.region_3d:
                    space.region_3d.view_distance = 3600
                    space.region_3d.view_location = (300, 300, 0)

    text = bpy.data.texts.load(os.path.join(HERE, "world_heightmap.py"), internal=True)
    text.name = "world_heightmap.py"
    start = bpy.data.texts.new("start_varif_panel.py")
    start.write(
        "# Adds the Varif tab to the 3D view's sidebar (N). Blender runs this when it\n"
        "# opens a file it trusts; otherwise press Run Script here.\n"
        'import bpy\n\nbpy.data.texts["world_heightmap.py"].as_module().register()\n'
    )
    start.use_module = True


def main():
    args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    out = os.path.abspath(args[0]) if args else os.path.join(TERRAIN, "varif_world.blend")
    if os.path.exists(out):
        raise SystemExit(f"{out} is already there and may hold sculpting; name another file")
    os.makedirs(os.path.dirname(out), exist_ok=True)
    s = build_shape()

    def mask_rows(k=wh.FULL_SCALE):
        across = (np.arange(wh.MAP_W * k) + 0.5) / k
        for y0 in range(0, wh.MAP_H * k, 1024):
            down = (np.arange(y0, min(y0 + 1024, wh.MAP_H * k)) + 0.5) / k
            yy, xx = np.meshgrid(down, across, indexing="ij")
            yield ml.sample(s["dry"], xx, yy) >= 0.5

    make_scene(make_mesh(s))
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, "coast.png")
        k = wh.FULL_SCALE
        wh.write_png(path, wh.MAP_W * k, wh.MAP_H * k, mask_rows(), bits=1)
        mask = bpy.data.images.load(path)
        mask.name = wh.MASK_IMAGE
        mask.pack()
        mask.use_fake_user = True
    bpy.ops.wm.save_as_mainfile(filepath=out, compress=True)
    print("saved", out)


if __name__ == "__main__":
    main()
