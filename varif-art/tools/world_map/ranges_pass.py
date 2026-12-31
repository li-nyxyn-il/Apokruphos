"""Three ranges between Yhlgrym and Atzhaim, and broken ground in southern Shentzlia.

  python3 landforms.py <data folder> <new folder>       (first: the course of the gorge is read from what it writes)
  python3 ranges_pass.py <data folder> <new folder>

Lays its work over world/maps/height.png and writes the result to the new folder; the original is
never touched. It goes on after finer_pass.py, once: a second time on top of itself is wrong. Points
are in strategic-map pixels (1.488 km), heights in metres above the sea.

What is smaller than a pixel of the map (372 m) is not here: the gorge of the low road and the buttes
are in world/maps/landforms.ron, which the game lays over whatever the height map holds.
"""
import re, sys
import numpy as np
from numba import njit
from PIL import Image
from scipy import ndimage as nd
from scipy.interpolate import PchipInterpolator
Image.MAX_IMAGE_PIXELS = None
S, KM, WHITE = 4, 1.488, 31216
X0, Y0, X1, Y1 = 1180, 1000, 1460, 1240          # the window worked on

# ---------------------------------------------------------------- the numbers
PEAK_AT, PEAK = (1317.4, 1113.6), 12192.         # the world's highest point, where Casimir's sculpt has it
# Each range: its crest (x, y, height) and how far it takes to come down, in km. From Yhlgrym (1226, 1161)
# each stands higher in the sky than the one before it: "A range struck the sky where she gazed, and beyond
# that range, one taller still struck the clouds, and beyond that a third".
RANGES = [
    ([(1234, 1120, 3300), (1243, 1124, 3000), (1251, 1127, 2700), (1257, 1132, 3000), (1257, 1138, 3500), (1255, 1146, 3200),
      (1256, 1154, 3500), (1259, 1163, 3300), (1264, 1174, 3500), (1270, 1186, 3300)], 8.5),
    ([(1246, 1092, 4600), (1257, 1101, 5100), (1265, 1111, 5200), (1269, 1122, 4700), (1270, 1132, 5600), (1269, 1142, 6000),
      (1271, 1153, 5900), (1276, 1166, 5700), (1283, 1181, 5100)], 11.),
    ([(1306, 1097, 8200), (1311, 1106, 10300), (1317.4, 1113.6, PEAK), (1310, 1120, 10900), (1303.5, 1126, 9900), (1298, 1131, 10400),
      (1291, 1138, 11300), (1289, 1148, 10900), (1292, 1160, 10400), (1298, 1173, 8800)], 17.),
]
TROUGHS = 2100.                                  # the ground between the ranges
# The high road's line: out of the valley where the gorge begins, over a peak of each range and down to the lake.
# There is no road on it yet; it is here so that one can climb it.
HIGH_ROAD = [(1251.3, 1131.5, 940), (1253.5, 1134.5, 1900), (1257, 1138, 3500), (1262.5, 1137.5, 2500), (1266, 1135, 3900), (1270, 1133.5, 5700),
             (1276, 1136, 4600), (1282, 1138.5, 7000), (1287, 1139, 9300), (1291.5, 1137.5, 10700), (1298, 1131, 9900), (1303.5, 1126, 9600), (1310, 1120, 10700), (*PEAK_AT, PEAK),
             (1322, 1108, 9900), (1326, 1103, 8000), (1330, 1098, 6600), (1334, 1093, 5100)]
GORGE_FLOOR = 912.
PLAIN = 1010.                                    # below this the Great Valley's floor counts as flat

data, out = sys.argv[1:3]
grey = np.array(Image.open(data + '/world/maps/height.png'))
win = np.s_[Y0 * S:Y1 * S, X0 * S:X1 * S]
h0 = grey[win].astype(np.float64) * WHITE / 65535
H, W = h0.shape
yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
px, py = (xx + .5) / S + X0 - .5, (yy + .5) / S + Y0 - .5

def smax(a, b, k): return np.logaddexp(a / k, b / k) * k
def smin(a, b, k): return -smax(-a, -b, k)
def step(x, a, b):
    t = np.clip((x - a) / (b - a), 0, 1); return t * t * (3 - 2 * t)

def line_field(pts):
    """Distance in km to a line, and how far along it the nearest point is, in km."""
    pts = np.array(pts, float); s = np.r_[0, np.cumsum(np.hypot(*np.diff(pts, axis=0).T))]
    t = np.linspace(0, s[-1], int(s[-1] * S * 3))
    ix = np.rint((np.interp(t, s, pts[:, 0]) + .5 - X0) * S - .5).astype(int)
    iy = np.rint((np.interp(t, s, pts[:, 1]) + .5 - Y0) * S - .5).astype(int)
    ok = (ix >= 0) & (ix < W) & (iy >= 0) & (iy < H)
    mark = np.ones((H, W), bool); at = np.zeros((H, W), np.float32)
    mark[iy[ok], ix[ok]] = False; at[iy[ok], ix[ok]] = t[ok]
    d, (jy, jx) = nd.distance_transform_edt(mark, return_indices=True)
    return d / S * KM, at[jy, jx] * KM, s * KM

def noise(seed, cells, octaves, ridged=False):
    rng = np.random.default_rng(seed); tot = np.zeros((H, W)); amp = 1.; norm = 0.
    for o in range(octaves):
        c = cells / 2 ** o; g = rng.uniform(-1, 1, (int(H / c) + 5, int(W / c) + 5))
        v = nd.map_coordinates(g, [yy / c + 1, xx / c + 1], order=3, mode='nearest')
        tot += amp * ((1 - 2 * np.abs(v)) if ridged else v); norm += amp; amp *= .5
    return tot / norm

def road(a, b):
    k = re.search(r'from: "%s",\s*to: "%s",.*?shape: \[(.*?)\]' % (a, b), open(data + '/world/roads.ron').read(), re.S)
    return [(int(x), int(y)) for x, y in re.findall(r'\((\d+),\s*(\d+)\)', k[1])]

low_road = road('yhlgrym', 'atzhaim')
head = low_road.index((1251, 1127))
# the gorge itself winds more than the drawn road does; landforms.py has laid its course
course = re.search(r'course: \[(.*?)\]', open(out + '/landforms.ron').read(), re.S)[1]
gorge = [(int(x) / 744 - .5, int(y) / 744 - .5) for x, y in re.findall(r'\((\d+), (\d+), \d+, \d+\)', course)]
d_gorge = nd.gaussian_filter(line_field(gorge)[0], 1)
def laid(text):
    """A course as the data keeps it (steps from point to point, in cells), as map points."""
    return np.cumsum([list(map(int, p.split(',')))[:2] for p in text.split()], axis=0) / 744 - .5
def outside_gorge(points):
    from scipy.spatial import cKDTree
    s = np.r_[0, np.cumsum(np.hypot(*np.diff(points, axis=0).T))]; t = np.arange(0, s[-1], .12)
    points = np.c_[np.interp(t, s, points[:, 0]), np.interp(t, s, points[:, 1])]
    d, _ = cKDTree(np.array(gorge)).query(points)
    d = np.where((points[:, 0] < X0 + 1) | (points[:, 0] > X1 - 1) | (points[:, 1] < Y0 + 1) | (points[:, 1] > Y1 - 1), 0, d)
    mark = np.ones((H, W), bool); p = points[d * KM > .4]
    mark[((p[:, 1] + .5 - Y0) * S).astype(int), ((p[:, 0] + .5 - X0) * S).astype(int)] = False
    return nd.distance_transform_edt(mark) / S * KM
yhl = laid(re.search(r'key: "yhlvyn".*?course: "(.*?)"', open(out + '/water.ron').read(), re.S)[1])
way = laid(re.search(r'from: "yhlgrym",\s*to: "atzhaim".*?line: "(.*?)"', open(out + '/roads.ron').read(), re.S)[1])
d_open = np.minimum(outside_gorge(yhl), outside_gorge(way))
d_low, _, _ = line_field(road('falls', 'yhlgrym')[1:] + low_road[1:])
d_valley, _, _ = line_field(road('falls', 'yhlgrym')[1:] + low_road[1:head])
h = h0.copy()

# ---- 1. close the wide canyon of the finer pass: its floor goes, and the land either side meets over it
shut = d_gorge < 4.2
near = nd.binary_dilation(shut, iterations=3)
fill = np.where(near, 0, h); weight = (~near).astype(float); level = h.copy()
for sigma in (4, 8, 16, 30):
    w = nd.gaussian_filter(weight, sigma); level = np.where(near & (w > .02) & (level == h), nd.gaussian_filter(fill, sigma) / np.maximum(w, 1e-6), level)
level = nd.gaussian_filter(level, 3)
h += step(-d_gorge, -5., -3.4) * (np.maximum(level, 1500) - h)

# ---- 2. the ranges
bend = 1.5 * noise(61, 34, 3), 1.5 * noise(62, 34, 3)         # so that no crest runs ruled
def crest(points, fall, seed):
    d, at, s = line_field([p[:2] for p in points])
    line = PchipInterpolator(s, [p[2] for p in points])(at)
    # peak after peak: every few km the crest drops to a notch and climbs again
    rng = np.random.default_rng(seed); marks = np.cumsum(rng.uniform(1.6, 4.2, 200)); drop = rng.uniform(0, .07, 200); drop[1::2] = rng.uniform(.14, .34, 100)
    line = TROUGHS + (line - TROUGHS) * 1.05 - (line - min(TROUGHS, line.min() * .45)) * np.interp(at, marks, drop)
    d = np.maximum(d + bend[0] * step(d, 1, 6), 0)
    return TROUGHS + (line - TROUGHS) * np.exp(-((d / fall) ** 1.15) * 1.25), d
sides = [crest(*r, 101 + i) for i, r in enumerate(RANGES)]
made = sides[0][0]
for side, _ in sides[1:]: made = smax(made, side, 160)
# the sculpt's own massifs, west of the valley and east of the summit, are only built on, never cut away
ours = step(px, 1238, 1252) * (1 - step(px - .6 * (py - 1113), 1314, 1326))
made = ours * made + (1 - ours) * smax(h, made, 160)
reach = np.maximum.reduce([1 - step(d, f * 1.3, f * 2.3) for (_, d), (_, f) in zip(sides, RANGES)])
# nothing of it on the valley of Yhlgrym, on the Great Valley, or on the sculpt's own country to the south and north
keep = step(d_valley, 6.5, 12)
great = nd.gaussian_filter(((h0 < 1100) & (px > 1300)).astype(float), 10)
keep *= (1 - step(great, .05, .5)) * (1 - step(py, 1176, 1200)) * step(py, 1086, 1100)
keep = keep * reach
h += keep * (made - h)

# ---- 3. peaks, spurs and gullies: water cuts the ranges
rough = step(h, 1500, 2600) * np.maximum(keep, step(-d_gorge, -14, -7) * step(d_valley, 6.5, 12) * (1 - step(great, .05, .5)))
grand = step(h, 2000, 7000)
seedland = h + rough * ((420 + 900 * grand) * noise(71, 26, 4, True) + (200 + 260 * grand) * noise(73, 9, 3))

@njit(cache=True)
def carve(z, hold, steps, k, m):
    np.random.seed(17)
    hh, ww = z.shape; n = hh * ww; f = z.ravel().copy(); fix = hold.ravel()
    dy = (-1, -1, -1, 0, 0, 1, 1, 1); dx = (-1, 0, 1, -1, 1, -1, 0, 1)
    for _ in range(steps):
        order = np.argsort(-f); rec = np.arange(n); dist = np.ones(n); area = np.ones(n)
        for i in range(n):
            y, x = i // ww, i % ww; best = 0.
            for q in range(8):
                a, b = y + dy[q], x + dx[q]
                if 0 <= a < hh and 0 <= b < ww:
                    L = 1.4142 if dy[q] and dx[q] else 1.; g = (f[i] - f[a * ww + b]) / L * (.45 + 1.1 * np.random.random())
                    if g > best: best = g; rec[i] = a * ww + b; dist[i] = L
        for i in order:
            if rec[i] != i: area[rec[i]] += area[i]
        for j in range(n - 1, -1, -1):
            i = order[j]; r = rec[i]
            if r != i and not fix[i]:
                c = k * min(area[i], 4000.) ** m / dist[i]; f[i] = (f[i] + c * f[r]) / (1 + c)
    return f.reshape(hh, ww)

z = seedland.copy(); hold = rough < .02
for _ in range(3):
    z = carve(z, hold, 7, .045, .5); z = z + np.where(hold, 0, .5) * (nd.gaussian_filter(z, 1.) - z)
def low(a): return nd.gaussian_filter(a, 15, mode='nearest')
detail = (z - low(z)) - (h - low(h))
h += np.clip(detail, -1500, 1300) * rough

# ---- 4. the high road's line, and the summit
hd, hs, s = line_field([p[:2] for p in HIGH_ROAD])
track = PchipInterpolator(s, [p[2] for p in HIGH_ROAD])(hs)
off = np.maximum(hd - .35, 0)
bound = np.clip(h, track - 900 * off, track + 900 * off)
h = np.where(hd < 7, h + (1 - step(hd, 3, 7)) * (bound - h), h)
top = np.hypot(px - PEAK_AT[0], py - PEAK_AT[1]) * KM
h = np.where(top < 9, np.maximum(h, PEAK - 620 * top ** .95), h)
h = np.minimum(h, PEAK - 45 * np.minimum(top, 20))

# ---- 5. the gorge's own sides: a deep V, whose foot landforms.ron cuts down to the river
sides_of = GORGE_FLOOR + 560 + 620 * np.maximum(d_gorge - .3, 0) ** 1.15 + 110 * noise(81, 7, 3)
ends = step(np.hypot(px - 1251, py - 1131) * KM, 2, 9) * step(np.hypot(px - 1313, py - 1071) * KM, 2, 12)
sides_of = GORGE_FLOOR + 25 + (sides_of - GORGE_FLOOR - 25) * (.12 + .88 * ends)
h = np.where(d_gorge < 9, smin(h, sides_of, 60), h)
h = np.where(d_gorge < 2.2, np.maximum(h, GORGE_FLOOR + 25 + (430 + 160 * noise(82, 9, 2)) * ends), h)

# ---- 6. southern Shentzlia: benches of clay and long swells where the floor lay flat
art = np.array(Image.open(data + '/umbara_roads_only.png').convert('RGB')).astype(int)
wet, _ = nd.label(nd.binary_opening(np.abs(art - art[1000, 1420]).max(2) < 25, iterations=2))
lake = nd.zoom((wet == wet[1000, 1420])[Y0:Y1, X0:X1].astype(np.float32), S, order=0) > .5
d_lake = nd.distance_transform_edt(~lake) / S * KM
d_town = np.minimum(np.hypot(px - 1386, py - 1054), np.hypot(px - 1354, py - 1121)) * KM
plain = nd.gaussian_filter(((h0 < PLAIN) & (px > 1300)).astype(float), 3)
flat = step(plain, .5, 1) * step(d_lake, 4, 14) * step(d_town, 3, 9) * step(py, 1030, 1056)
flat *= step(np.minimum.reduce([X1 - px, Y1 - py]), 1, 14)      # and fades before the window ends
swell = 26 * noise(91, 34, 3) + 9 * noise(92, 9, 2)
shelf = noise(93, 26, 4)
bench = 38 * step(shelf, .02, .09) + 46 * step(shelf, .2, .27) + 60 * step(shelf, .38, .44)
road_ease = step(np.minimum(d_low, d_gorge), .8, 3)
h += flat * road_ease * (np.maximum(swell, -14) + 12 + bench)

# ---- 7. outside the gorge the ground by the road and the river stays as it is
h = h0 + (h - h0) * step(d_open, .6, 3)

# ---- hand back everything that did not change, exactly
h = np.where(h0 <= 0, h0, np.clip(h, 1, PEAK))
new = np.clip(np.rint(h * 65535 / WHITE), 1, grey.max()).astype(np.uint16)
new = np.where((np.abs(h - h0) < .3) | (h0 <= 0), grey[win], new)
rim = np.minimum.reduce([xx, yy, W - 1 - xx, H - 1 - yy]) < 2
assert (new == grey[win])[rim].all(), 'the work runs over the edge of the window'
res = grey.copy(); res[win] = new
assert res.max() == grey.max() and ((res == 0) == (grey == 0)).all(), 'the peak or the coast has moved'
Image.fromarray(res).save(out + '/height.png', compress_level=6)
c = res != grey; ys, xs = np.nonzero(c)
print('changed %.2f%% of the map, x %d-%d y %d-%d' % (100 * c.mean(), xs.min() // S, xs.max() // S, ys.min() // S, ys.max() // S))
