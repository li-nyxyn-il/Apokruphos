"""Builds Niaviopti, the white gold saber. The worked example for metal weapons.

    D:/Blender/blender.exe --background --factory-startup --python varif-art/models/mythic/item_niaviopti.py

Origin: the middle of the grip. Blade up +z, its flat towards -y, its tip leaning +x.
Look: varif-art/full-detail-art/niaviopti.png and the mythic icons.
"""
import math, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / ".claude/skills/modeling-game-assets/scripts"))
from varif_asset import TPM, Asset, Vector, ellipse, tube

GOLD, SHADE, EDGE = "White Gold Lit", "White Gold", "Silver Highlight"
a = Asset("item_niaviopti", HERE, sheet=(64, 32), overwrite_hand_edits="--overwrite" in sys.argv)
a.material("metal", rough=0.38, metal=True)
a.material("leather", rough=0.75)
a.material("pearl", rough=0.35)
a.material("seat", rough=0.6)
a.fill(SHADE, "metal")

# ---- the sheet
BLADE = 0.765                      # the blade's length along its curve
N = round(BLADE * TPM)
for x in range(64):                # rows 0 to 3: spine, inlaid band, fuller, cutting edge; 4: the back
    a.px(x, 0, GOLD, "metal")
    a.px(x, 1, SHADE if x < N - 6 else GOLD, "metal")
    a.px(x, 2, "Silver Mid" if x > 7 else "Silver Shade", "metal")
    a.px(x, 3, EDGE, "metal")
    if x >= N - 2:
        for y in range(4):
            a.px(x, y, EDGE, "metal")
    a.px(x, 4, GOLD, "metal")
for x in range(11):                # grip: black leather, a spiral of gold wire
    for y in range(9):
        q = (y % 8 + 2 * x) % 8
        if q in (0, 1):
            a.px(x, 6 + y, SHADE, "metal")
        else:
            a.px(x, 6 + y, "Silver Shade" if q == 3 else "Lace Black", "leather")
for x in range(13):                # guard arms
    for y, c in ((6, GOLD), (7, GOLD if x < 9 else SHADE), (8, SHADE)):
        a.px(14 + x, y, c, "metal")
for y, row in enumerate(("..w..", "..w..", ".www.", ".www.", "swwws", "swwws", "sswss")):
    for x, ch in enumerate(row):   # the guard's middle
        a.px(29 + x, 6 + y, GOLD if ch == "w" else SHADE, "metal")
for x in range(12):                # pommel cup, then the seat the pearl glows on
    for y, c in ((6, GOLD), (7, SHADE), (8, GOLD), (9, GOLD)):
        a.px(36 + x, y, c, "metal")
    a.px(36 + x, 10, "Sunset Mid", "seat", glow="Sunset Mid", strength=0.45)
for x in range(16):                # pearl, from the cup to its crown
    a.px(48 + x, 16, "Sunset Mid", "pearl", glow="Sunset Mid", strength=0.8)
    a.px(48 + x, 17, "Lime Lit", "pearl", glow="Sunset Mid", strength=0.5)
    a.px(48 + x, 18, "Lime Lit", "pearl", glow="Flame Mid", strength=0.55)
    for y in (19, 20, 21, 22, 23):
        a.px(48 + x, y, "Silver Highlight", "pearl")
a.px(51, 20, "Pearl White", "pearl")   # one glint on each flat side
a.px(58, 20, "Pearl White", "pearl")

# ---- blade: four lines a side, bent along a curve
GUARD = 0.072                      # the guard's height above the middle of the grip
BEND, EASE = math.radians(40), 1.25
WIDTHS = [(0, .049), (.3, .047), (.55, .047), (.7, .043), (.82, .034), (.91, .022), (.97, .010), (1, 0)]


def width(s):
    for (s0, w0), (s1, w1) in zip(WIDTHS, WIDTHS[1:]):
        if s <= s1:
            return w0 + (w1 - w0) * (s - s0) / (s1 - s0)


def spine(s, steps=400):
    """The back of the blade at share `s` of its length, and the way to the cutting edge."""
    x, z = .0245, GUARD
    for i in range(round(s * steps)):
        t = BEND * ((i + .5) / steps) ** EASE
        x, z = x + math.sin(t) * BLADE / steps, z + math.cos(t) * BLADE / steps
    t = BEND * s ** EASE
    return Vector((x, 0, z)), Vector((-math.cos(t), 0, math.sin(t)))


ACROSS, THICK = (0, .5, .75, 1), (.0024, .0036, .0030, 0)
CUTS = [0, .1, .2, .3, .4, .5, .6, .69, .77, .84, .90, .95, 1]
start, rows = len(a.bm.faces), []
for s in CUTS[:-1]:
    c, n = spine(s)
    w = width(s)
    thin = min(1, w / .034)
    front = [a.vert(c + n * w * f + Vector((0, -t * thin, 0))) for f, t in zip(ACROSS, THICK)]
    back = [a.vert(c + n * w * f + Vector((0, t * thin, 0))) for f, t in zip(ACROSS[:3], THICK)]
    rows.append((front, back + [front[3]]))
tip, line = a.vert(spine(1)[0]), [f * 4 for f in ACROSS]
for (r0, r1), s0, s1 in zip(zip(rows, rows[1:]), CUTS, CUTS[1:]):
    u0, u1 = s0 * N, s1 * N
    for p, q in zip(r0, r1):
        for j in range(3):
            a.face([p[j], p[j + 1], q[j + 1], q[j]], [(u0, line[j]), (u0, line[j + 1]), (u1, line[j + 1]), (u1, line[j])])
    a.face([r0[0][0], r0[1][0], r1[1][0], r1[0][0]], [(u0, 4.1), (u0, 4.9), (u1, 4.9), (u1, 4.1)])
f, b = rows[-1]
u0, u1 = CUTS[-2] * N, N
for side in (f, b):
    for j in range(3):
        a.face([side[j], side[j + 1], tip], [(u0, line[j]), (u0, line[j + 1]), (u1, (line[j] + line[j + 1]) / 2)])
a.face([f[0], b[0], tip], [(u0, 4.1), (u0, 4.9), (u1, 4.5)])
f, b = rows[0]
a.face(f + [b[2], b[1], b[0]], a.on_texel((0, 1), 7))
a.outward(start)

# ---- grip and its two collars
Z = [-.060, -.02, .02, .060]
R = [(.0155, .0125), (.0178, .0145), (.0172, .0140), (.0155, .0125)]
a.loft([ellipse(rx, ry, z) for (rx, ry), z in zip(R, Z)], lambda i, j: ((Z[i] + .06) * TPM, 6 + j), ((1, 8), (1, 8)))
for z0, z1 in ((-.068, -.058), (.054, .063)):
    a.loft([ellipse(.0195, .0162, z) for z in (z0, z1)], lambda i, j: (36 + j * 1.25, 6 + i), ((37, 6), (37, 6)))


def scroll(points, radii):
    rings, along = tube(points, radii)
    a.loft(rings, lambda i, j: (14 + along[i], 6 + min(j, 6 - j)), ((16, 7), (24, 6)))


# ---- guard: an S, curling to the blade on the spine side and to the pommel on the other
ARM = [(.010, 0, .0095), (.034, -.006, .0078), (.058, -.0065, .0068), (.076, .001, .0064), (.083, .0145, .0062),
       (.077, .0265, .0072), (.066, .0280, .0092), (.0585, .0235, .0088), (.0545, .0195, .0045)]
for way in (1, -1):
    scroll([(way * x, 0, GUARD + way * z) for x, z, _ in ARM], [r for *_, r in ARM])

half = [(0, .066), (.0075, .034), (.0165, .019), (.0275, .012), (.0235, -.002), (.0195, -.013)]
outline = half + [(-x, z) for x, z in half[:0:-1]]
deep = [.0052 if z > .05 else .0066 if z > .03 else .0090 if z > -.01 else .0140 for _, z in outline]
sheet = lambda x, z: (31.5 + x * TPM, 6 + (.066 - z) * TPM * .98)
start, m = len(a.bm.faces), len(outline)
faces = [[a.vert((x, side * y, GUARD + z)) for (x, z), y in zip(outline, deep)] for side in (-1, 1)]
for ring, side in zip(faces, (-1, 1)):
    peak = a.vert((0, side * .0165, GUARD + .004))
    for j in range(m):
        k = (j + 1) % m
        a.face([ring[j], ring[k], peak], [sheet(*outline[j]), sheet(*outline[k]), sheet(0, .004)])
for j in range(m):
    k = (j + 1) % m
    a.face([faces[0][j], faces[0][k], faces[1][k], faces[1][j]], a.on_texel((30, 10), 4))
a.outward(start)

# ---- pommel: cup, glowing seat, two scrolled lobes, one great pearl
CUP = [(.0160, .0140, -.066), (.0150, .0135, -.073), (.0225, .0205, -.084), (.0285, .0280, -.100)]
a.loft([ellipse(*c) for c in CUP], lambda i, j: (36 + j * 1.375, (6.05, 7, 8, 9.95)[i]), ((37, 6), (38, 9)))
a.loft([ellipse(.0284, .0279, -.0995), ellipse(.0258, .0258, -.1035)], lambda i, j: (40.1 + .1 * j, 10.1 + .8 * i),
       ((38, 10), (38, 10)))
LOBE = [(.014, -.080, .0062), (.026, -.0815, .0078), (.0365, -.087, .0085), (.0400, -.0965, .0078),
        (.0355, -.1035, .0060), (.0310, -.1035, .0030)]
for way in (1, -1):
    scroll([(way * x, 0, z) for x, z, _ in LOBE], [r for *_, r in LOBE])

RADIUS, MIDDLE, ROUND, BANDS = .030, -.119, 12, 7
start = len(a.bm.faces)
top, bottom = a.vert((0, 0, MIDDLE + RADIUS)), a.vert((0, 0, MIDDLE - RADIUS))
rings = [[a.vert(p) for p in ellipse(RADIUS * math.sin(math.pi * i / BANDS), RADIUS * math.sin(math.pi * i / BANDS),
                                     MIDDLE + RADIUS * math.cos(math.pi * i / BANDS), ROUND)] for i in range(1, BANDS)]
on = lambda i, j: (48 + j * 14 / ROUND, 16 + i)
for j in range(ROUND):
    k = (j + 1) % ROUND
    a.face([top, rings[0][j], rings[0][k]], [on(0, j + .5), on(1, j), on(1, j + 1)], True)
    a.face([bottom, rings[-1][k], rings[-1][j]], [on(BANDS, j + .5), on(BANDS - 1, j + 1), on(BANDS - 1, j)], True)
    for i in range(BANDS - 2):
        a.face([rings[i][j], rings[i + 1][j], rings[i + 1][k], rings[i][k]],
               [on(i + 1, j), on(i + 2, j), on(i + 2, j + 1), on(i + 1, j + 1)], True)
a.outward(start)

a.finish(views=[("Pommel", (-.17, -.33, -.20), (0, 0, -.095), .16), ("Hilt", (0, -1, 0), (0, 0, 0), .34)])
