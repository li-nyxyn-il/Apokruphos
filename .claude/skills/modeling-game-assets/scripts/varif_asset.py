"""Helpers for building low-poly game assets from a script, in background Blender.

A build script (see varif-art/models/mythic/item_niaviopti.py) does:

    a = Asset("item_name", out_dir)        # opens or creates out_dir/item_name.blend
    a.material("steel", rough=0.38, metal=True)
    a.px(x, y, "White Gold Lit", "steel")  # paint the sheet, by palette name
    a.loft(rings, uv)                      # or a.face(verts, uvs)
    a.finish(views=[...])                  # checks, previews, .glb, .blend

Units are metres, z is up in Blender (y in the .glb). Sheet positions are in
texels from the top left.
"""
import hashlib, json, math, re
from pathlib import Path

import bmesh, bpy
import numpy as np
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[4]
TPM = 80.0            # texels per metre for things people hold and wear
MIN_ROUGHNESS = 0.35  # varif-game/data/render/materials.ron


def newest_palette():
    key = lambda p: tuple(int(n) for n in re.findall(r"\d+", p.stem))
    path = max((ROOT / "varif-art/style").glob("palette-v*.json"), key=key)
    colours = json.loads(path.read_text(encoding="utf8"))["colors"]
    return {c["name"]: tuple(int(c["hex"][i:i + 2], 16) / 255 for i in (1, 3, 5)) for c in colours}


def ellipse(rx, ry, z, sides=8):
    """A level ring for `loft`, with a corner on the +x axis."""
    return [Vector((rx * math.cos(2 * math.pi * j / sides), ry * math.sin(2 * math.pi * j / sides), z))
            for j in range(sides)]


def tube(points, radii, sides=6):
    """Rings along a path in the x-z plane, and how far along (in texels) each one is."""
    pts, rings, along = [Vector(p) for p in points], [], [0.0]
    for i, p in enumerate(pts):
        t = (pts[min(i + 1, len(pts) - 1)] - pts[max(i - 1, 0)]).normalized()
        n = Vector((-t.z, 0, t.x))
        rings.append([p + n * radii[i] * math.cos(2 * math.pi * j / sides)
                      + Vector((0, radii[i] * math.sin(2 * math.pi * j / sides), 0)) for j in range(sides)])
        if i:
            along.append(along[-1] + (p - pts[i - 1]).length * TPM)
    return rings, along


def fingerprint(ob):
    """A hash of the mesh, so a rebuild can tell when somebody has edited it by hand."""
    me = ob.data
    co = np.empty(len(me.vertices) * 3, np.float32)
    me.vertices.foreach_get("co", co)
    return hashlib.sha1(np.round(co, 5).tobytes() + repr(tuple(ob.scale) + tuple(ob.location)).encode()).hexdigest()


class Asset:
    def __init__(self, name, out_dir, sheet=(64, 32), overwrite_hand_edits=False):
        assert bpy.app.background, "run this with blender --background, never in the window the user has open"
        self.name, self.out = name, Path(out_dir)
        self.blend = self.out / f"{name}.blend"
        (self.out / "preview").mkdir(parents=True, exist_ok=True)
        if self.blend.exists():
            bpy.ops.wm.open_mainfile(filepath=str(self.blend))
            built = bpy.context.scene.get("varif_build")
            model = [o for o in bpy.data.objects if o.name == name and o.type == "MESH"]
            if not overwrite_hand_edits and (built is None or not model or fingerprint(model[0]) != built):
                raise SystemExit(f"STOP: {self.blend.name} was edited by hand or not built by this script. "
                                 "Ask before replacing it, then pass overwrite_hand_edits=True.")
        bpy.ops.wm.read_factory_settings(use_empty=True)
        self.palette = newest_palette()
        self.w, self.h = sheet
        self.base, self.glow, self.mr = (np.zeros((self.h, self.w, 4)) for _ in range(3))
        for a in (self.base, self.glow, self.mr):
            a[..., 3] = 1
        self.materials = {}
        self.bm = bmesh.new()
        self.uvl = self.bm.loops.layers.uv.new("UVMap")

    # ---- the sheet
    def material(self, name, rough, metal=False):
        """A finish, painted with the colour. Metal is all or nothing, as on real things."""
        assert rough >= MIN_ROUGHNESS, f"{name}: under {MIN_ROUGHNESS} sparkles in the game"
        self.materials[name] = (rough, 1.0 if metal else 0.0)

    def fill(self, colour, material):
        self.base[..., :3] = self.palette[colour]
        self.mr[..., 1:3] = self.materials[material]

    def px(self, x, y, colour, material, glow=None, strength=1.0):
        """Paints one texel. `glow` is a palette name; keep `strength` to about 0.5 for a faint glow."""
        if 0 <= x < self.w and 0 <= y < self.h:
            self.base[y, x, :3] = self.palette[colour]
            self.mr[y, x, 1:3] = self.materials[material]
            self.glow[y, x, :3] = [v * strength for v in self.palette[glow]] if glow else 0

    # ---- the mesh
    def vert(self, p):
        return self.bm.verts.new(p)

    def face(self, verts, uvs, smooth=False):
        f = self.bm.faces.new(verts)
        f.smooth = smooth
        cx, cy = (sum(c) / len(uvs) for c in zip(*uvs))
        for loop, (u, v) in zip(f.loops, uvs):  # nudged inwards, so no texel bleeds over an edge
            loop[self.uvl].uv = ((u + (cx - u) * 0.02) / self.w, 1 - (v + (cy - v) * 0.02) / self.h)
        return f

    def loft(self, rings, uv, caps=(None, None), smooth=False):
        """Joins rings of points. `uv(i, j)` gives ring i, corner j's sheet position; `caps` are the end texels."""
        start = len(self.bm.faces)
        V, m = [[self.vert(p) for p in r] for r in rings], len(rings[0])
        for i in range(len(V) - 1):
            for j in range(m):
                k = (j + 1) % m
                self.face([V[i][j], V[i][k], V[i + 1][k], V[i + 1][j]],
                          [uv(i, j), uv(i, j + 1), uv(i + 1, j + 1), uv(i + 1, j)], smooth)
        for ring, texel in ((V[0], caps[0]), (V[-1], caps[1])):
            if texel:
                self.face(ring, self.on_texel(texel, m), smooth)
        self.outward(start)

    @staticmethod
    def on_texel(texel, n):
        """n sheet positions that all fall in one texel."""
        return [(texel[0] + 0.5 + 0.3 * math.cos(2 * math.pi * j / n), texel[1] + 0.5 + 0.3 * math.sin(2 * math.pi * j / n))
                for j in range(n)]

    def outward(self, start):
        """Turns the faces made since `start` (a closed part) outwards."""
        self.bm.faces.ensure_lookup_table()
        bmesh.ops.recalc_face_normals(self.bm, faces=self.bm.faces[start:])

    # ---- the end
    def _image(self, suffix, data, space):
        im = bpy.data.images.new(f"{self.name}_{suffix}", self.w, self.h, alpha=False)
        im.colorspace_settings.name = space
        im.pixels = data[::-1].ravel().tolist()
        im.pack()
        return im

    def _shader(self):
        mat = bpy.data.materials.new(self.name)
        mat.use_nodes = True
        mat.use_backface_culling = True
        nt = mat.node_tree
        bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED") if nt.nodes else nt.nodes.new("ShaderNodeBsdfPrincipled")
        def tex(suffix, data, space, y):
            t = nt.nodes.new("ShaderNodeTexImage")
            t.image, t.interpolation, t.location = self._image(suffix, data, space), "Closest", (-700, y)
            return t.outputs["Color"]
        nt.links.new(tex("basecolor", self.base, "sRGB", 300), bsdf.inputs["Base Color"])
        if self.glow[..., :3].any():
            nt.links.new(tex("emissive", self.glow, "sRGB", -300), bsdf.inputs["Emission Color"])
            bsdf.inputs["Emission Strength"].default_value = 1
        split = nt.nodes.new("ShaderNodeSeparateColor")  # glTF: roughness in green, metallic in blue
        split.location = (-400, 0)
        nt.links.new(tex("metalrough", self.mr, "Non-Color", 0), split.inputs[0])
        nt.links.new(split.outputs["Green"], bsdf.inputs["Roughness"])
        nt.links.new(split.outputs["Blue"], bsdf.inputs["Metallic"])
        return mat

    def finish(self, views=()):
        """Checks the mesh, renders previews, exports the .glb and saves the .blend.

        Front, side and a one-pixel-per-texel view are always made. `views` adds
        close-ups: (name, camera position, look-at point, width of the view in metres).
        """
        bm = self.bm
        bmesh.ops.triangulate(bm, faces=[f for f in bm.faces if len(f.verts) > 4])
        loose = sum(len(e.link_faces) != 2 for e in bm.edges)
        assert loose == 0, f"{loose} open edges: every part must be a closed shape"
        me = bpy.data.meshes.new(self.name)
        bm.to_mesh(me)
        me.materials.append(self._shader())
        ob = bpy.data.objects.new(self.name, me)
        sc = bpy.context.scene
        sc.unit_settings.system = "METRIC"
        model, stage = bpy.data.collections.new("Model"), bpy.data.collections.new("Preview (not exported)")
        sc.collection.children.link(model)
        sc.collection.children.link(stage)
        model.objects.link(ob)
        self._previews(ob, stage, views)

        for o in bpy.data.objects:
            o.select_set(o == ob)
        bpy.context.view_layer.objects.active = ob
        bpy.ops.export_scene.gltf(filepath=str(self.out / f"{self.name}.glb"), export_format="GLB",
                                  use_selection=True, export_yup=True, export_apply=True)
        sc["varif_build"] = fingerprint(ob)
        bpy.context.preferences.filepaths.save_version = 0
        bpy.ops.wm.save_as_mainfile(filepath=str(self.blend))
        me.calc_loop_triangles()
        print(f"BUILT {self.blend} ({len(me.loop_triangles)} triangles)")

    def _previews(self, ob, stage, views):
        sc = bpy.context.scene
        sc.render.engine = "BLENDER_EEVEE"
        sc.render.image_settings.file_format = "PNG"
        sc.view_settings.view_transform = "Standard"  # AgX would shift the palette colours

        def place(o, at, to):
            o.location = at
            o.rotation_euler = (Vector(to) - Vector(at)).to_track_quat("-Z", "Y").to_euler()
            stage.objects.link(o)
            return o
        for nm, at, energy in (("Key", (-2, -3, 2), 1.5), ("Fill", (3, -1.5, 0.5), 0.7),
                               ("Back", (1, 3, 1), 1.4), ("Under", (-0.5, -1, -2), 0.7)):
            light = bpy.data.lights.new(nm, "SUN")
            light.energy, light.angle = energy, 0.1
            place(bpy.data.objects.new(nm, light), at, (0, 0, 0))

        # Metal shows what is around it: give it a sky and a ground, but show the camera plain grey.
        world = bpy.data.worlds.new("Preview")
        sc.world = world
        world.use_nodes = True
        nt = world.node_tree
        nt.nodes.clear()
        new, link = nt.nodes.new, nt.links.new
        co, xyz, up = new("ShaderNodeTexCoord"), new("ShaderNodeSeparateXYZ"), new("ShaderNodeMapRange")
        up.inputs[1].default_value = -1
        ramp = new("ShaderNodeValToRGB")
        el = ramp.color_ramp.elements
        el[0].color, el[1].color = (.10, .085, .07, 1), (.75, .82, .95, 1)
        for at, c in ((.47, (.62, .60, .57, 1)), (.55, (1, .98, .94, 1))):
            el.new(at).color = c
        sky, grey = new("ShaderNodeBackground"), new("ShaderNodeBackground")
        grey.inputs[0].default_value = (.10, .10, .11, 1)
        ray, mix, out = new("ShaderNodeLightPath"), new("ShaderNodeMixShader"), new("ShaderNodeOutputWorld")
        link(co.outputs["Generated"], xyz.inputs[0]); link(xyz.outputs["Z"], up.inputs[0])
        link(up.outputs[0], ramp.inputs[0]); link(ramp.outputs[0], sky.inputs[0])
        link(ray.outputs["Is Camera Ray"], mix.inputs[0])
        link(sky.outputs[0], mix.inputs[1]); link(grey.outputs[0], mix.inputs[2]); link(mix.outputs[0], out.inputs[0])

        lo = Vector([min(v.co[i] for v in ob.data.vertices) for i in range(3)])
        hi = Vector([max(v.co[i] for v in ob.data.vertices) for i in range(3)])
        mid, span = (lo + hi) / 2, hi - lo
        far = 3 * max(span)

        def shoot(nm, at, to, wide, high, px_per_m, tiny=False):
            cam = bpy.data.cameras.new(nm)
            cam.type, cam.clip_start, cam.clip_end = "ORTHO", 0.001, far * 4
            cam.ortho_scale = max(wide, high)
            sc.camera = place(bpy.data.objects.new(nm, cam), at, to)
            sc.render.resolution_x, sc.render.resolution_y = (max(8, round(s * px_per_m)) for s in (wide, high))
            sc.render.filter_size = 0.01 if tiny else 1.5
            path = self.out / "preview" / f"{self.name}_{nm.lower()}.png"
            sc.render.filepath = str(path)
            bpy.ops.render.render(write_still=True)
            return path
        big = 1600 / (max(span) * 1.1)
        margin = max(span) * 0.1
        front = (mid.x, mid.y - far, mid.z)
        shoot("Side", (mid.x - far, mid.y, mid.z), mid, max(span.y + margin, max(span) * .4), span.z + margin, big)
        for nm, at, to, wide in views:
            shoot(nm, at, to, wide, wide, 1200 / wide)
        path = shoot("Texels", front, mid, span.x + margin, span.z + margin, TPM, tiny=True)
        im = bpy.data.images.load(str(path))
        w, h = im.size
        zoom = max(1, 900 // max(w, h))
        data = np.array(im.pixels[:]).reshape(h, w, 4).repeat(zoom, 0).repeat(zoom, 1)
        im.scale(w * zoom, h * zoom)
        im.pixels = data.ravel().tolist()
        im.save()
        bpy.data.images.remove(im)
        shoot("Front", front, mid, max(span.x + margin, max(span) * .4), span.z + margin, big)
