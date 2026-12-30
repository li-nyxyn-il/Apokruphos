"""Finer pass of the Sthepenhall to Atzhaim stretch over Casimir's whole-world sculpt.

  python3 finer_pass.py <data folder> <river.json> <out folder>

Reads world/maps/height.png and biome.png, never writes to them. Distances are in
strategic-map pixels (1.488 km) unless a name says km. Heights are metres above sea level.
"""
import json, re, sys
import numpy as np
from numba import njit
from PIL import Image
from scipy import ndimage as nd
Image.MAX_IMAGE_PIXELS = None
data, river_file, out = sys.argv[1:4]
S, KM, WHITE = 4, 1.488, 31216
X0, Y0, X1, Y1 = 1030, 680, 1670, 1380          # the window worked on
grey = np.array(Image.open(data + '/world/maps/height.png'))
full = grey.astype(np.float64) * WHITE / 65535
win = np.s_[Y0 * S:Y1 * S, X0 * S:X1 * S]
h0 = full[win].copy()
H, W = h0.shape
yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
px, py = (xx + .5) / S + X0 - .5, (yy + .5) / S + Y0 - .5   # map-pixel coordinates (a pixel's centre is whole)

def smax(a, b, k): return np.logaddexp(a / k, b / k) * k
def smin(a, b, k): return -smax(-a, -b, k)
def step(x, a, b):
    t = np.clip((x - a) / (b - a), 0, 1); return t * t * (3 - 2 * t)

def line_field(pts):
    """Distance in km to a line, and the index (float) along it of the nearest point."""
    pts = np.array(pts, float); seg = np.hypot(*np.diff(pts, axis=0).T); s = np.r_[0, np.cumsum(seg)]
    n = int(s[-1] * S * 2); t = np.linspace(0, s[-1], n)
    lx, ly = np.interp(t, s, pts[:, 0]), np.interp(t, s, pts[:, 1])
    ix, iy = np.rint((lx + .5 - X0) * S - .5).astype(int), np.rint((ly + .5 - Y0) * S - .5).astype(int)
    ok = (ix >= 0) & (ix < W) & (iy >= 0) & (iy < H)
    mark = np.ones((H, W), bool); at = np.zeros((H, W), np.float32)
    mark[iy[ok], ix[ok]] = False; at[iy[ok], ix[ok]] = t[ok]
    d, (jy, jx) = nd.distance_transform_edt(mark, return_indices=True)
    return d / S * KM, at[jy, jx] * KM, s[-1] * KM

def road(a, b):
    t = open(data + '/world/roads.ron').read()
    k = re.search(r'from: "%s",\s*to: "%s",.*?shape: \[(.*?)\]' % (a, b), t, re.S)
    return [(int(x), int(y)) for x, y in re.findall(r'\((\d+),\s*(\d+)\)', k[1])]

def noise(seed, cells, octaves, ridged=False):
    rng = np.random.default_rng(seed); tot = np.zeros((H, W)); amp = 1.; norm = 0.
    for o in range(octaves):
        c = cells / 2 ** o; g = rng.uniform(-1, 1, (int(H / c) + 4, int(W / c) + 4))
        v = nd.map_coordinates(g, [yy / c + 1, xx / c + 1], order=3, mode='nearest')
        tot += amp * ((1 - 2 * np.abs(v)) if ridged else v); norm += amp; amp *= .5
    return tot / norm

# ---------------------------------------------------------------- the numbers
FLATS, SOUTH_LAKE, FALL = 585., 592., 305.       # FALL is the height of the cliff
LIP = SOUTH_LAKE + FALL
ATZH_LAKE = 922.                                 # the river runs down from this lake to the lip
VALLEY = 930.                                    # floor of the Great Valley, rising a little from the lake
CLIFF_Y = 1206.4                                 # south edge of the town's shelf, between the town dot and the lake

river = json.load(open(river_file))
up = river['up'][::-1]                           # from the lip up to Atzh Lake
dr, sr, Lr = line_field(up)
d_road, _, _ = line_field(road('falls', 'yhlgrym')[1:] + road('yhlgrym', 'atzhaim')[1:])
# The road keeps to the canyon floors. The drawn river strays up to 10 km from the
# drawn road, so each canyon follows the road, which the game walks; the open valleys cover both lines.
YHL_KM = 98
arc = np.r_[0, np.cumsum(np.hypot(*np.diff(np.array(up, float), axis=0).T))] * KM
dr1, _, _ = line_field([p for p, a in zip(up, arc) if 56 < a < YHL_KM + 66]); dr2, _, _ = line_field([(1189, 1205.2), (1196.4, 1205.2)])   # the town's south edge
dr3, _, _ = line_field([p for p, a in zip(up, arc) if a > 446])
d = np.minimum(np.minimum(np.minimum(dr1, dr2), dr3), d_road)
d = np.maximum(d + (2.2 * noise(51, 40, 4) + .7 * noise(52, 9, 2)) * step(d, .8, 7), 0)     # no ruled edges
YHL = float(np.min(sr[(np.abs(px - 1229) < 1) & (np.abs(py - 1159) < 1)]))
print('river km', round(Lr), 'Yhlgrym at', round(YHL))
# how wide the ground beside the river is, by km up the river from the lip
KS = [0, 4, 10, 42, 54, 64, YHL + 48, YHL + 66, YHL + 77, 412, 419, 430, 442, 460, Lr]
KW = [2.4, 2.0, 1.0, .95, 4.0, 8.0, 8.0, 3.5, 1.1, 1.1, .75, .75, 3, 7, 7]
half = np.interp(sr, KS, KW)
bed = np.interp(sr, [0, 9, 60, YHL, YHL + 77, 430, Lr], [LIP, LIP + 2, LIP + 7, LIP + 10, LIP + 14, LIP + 22, ATZH_LAKE])

cliff = CLIFF_Y + .5 * noise(3, 12, 2)
shelf = (py < cliff).astype(float)                         # 1 north of the falls cliff
front = 1 - step(py, cliff - 2 + 2.5 * noise(4, 16, 3), cliff + 4 + 2.5 * noise(4, 16, 3))          # the same edge for the mountains, which slope down to it
front = np.where(d < half + .4, shelf, front)
h = h0.copy()

# ---- 1. the Great Valley's floor: raise the flat bottom of the closed basin
lab, _ = nd.label(h0 < 1100); basin = lab == lab[(1040 - Y0) * S, (1380 - X0) * S]
assert not basin[0].any() and not basin[-1].any() and not basin[:, 0].any() and not basin[:, -1].any(), 'the basin is open'
art = np.array(Image.open(data + '/umbara_roads_only.png').convert('RGB')).astype(int)
wet, _ = nd.label(nd.binary_opening(np.abs(art - art[1000, 1420]).max(2) < 25, iterations=2))   # lakes, without the rivers
def lake(x, y, r):
    cy, cx = np.nonzero(wet[y - r:y + r, x - r:x + r]); ids = wet[y - r:y + r, x - r:x + r][cy, cx]
    m = (wet == np.bincount(ids).argmax()).astype(np.float32)
    m = m[Y0:Y1, X0:X1]
    return nd.gaussian_filter(nd.zoom(m, S, order=0), 2.2) > .5
great, small = lake(1420, 1000, 6), lake(1191, 1214, 5)
dl = nd.distance_transform_edt(~great) / S * KM
near = nd.gaussian_filter(nd.binary_dilation(basin, iterations=60).astype(np.float32), 12)
floor = VALLEY + 22 * (1 - np.exp(-dl / 35)) + 9 * noise(5, 60, 4) * step(dl, 1, 8)
h += near * (smax(h, floor, 45) - h)
# low knolls and clay buttes on the valley floor (at random places)
rng = np.random.default_rng(11); knoll = np.zeros((H, W))
for _ in range(900):
    x, y = rng.integers(0, W), rng.integers(0, H)
    if not basin[y, x] or dl[y, x] < 5 or d[y, x] < 2: continue
    r, a = rng.uniform(1.2, 3.2), rng.uniform(14, 40); s_ = np.s_[max(0, y - 14):y + 15, max(0, x - 14):x + 15]
    q = np.hypot(yy[s_] - y, (xx[s_] - x) * rng.uniform(.7, 1.4)) / r
    knoll[s_] = np.maximum(knoll[s_], a / (1 + np.exp((q - 1) * 5)))
h += knoll * (h < 1000)

# ---- 2. the shelf above the falls: the pocket's floor up to the river's level, its walls close in
pocket = np.exp(-(np.maximum(d - 9, 0) / 14) ** 2) * front * step(sr, 0, .5) * (1 - step(sr, YHL + 70, YHL + 100))
pocket = np.where(sr <= .5, np.exp(-(np.maximum(d - 9, 0) / 14) ** 2) * front, pocket)
h += pocket * (smax(h, bed + 1.5 * np.maximum(d - half, 0) ** 1.2, 35) - h)
tall = nd.gaussian_filter(np.interp(sr, [0, 26, 44, 60, YHL + 58, YHL + 84, 418, 440], [2300, 2300, 1000, 0, 0, 1900, 1900, 0]), 9)   # canyon walls sink to low ground, then rise again
wall = bed + tall * (1 - np.exp(-np.maximum(d - half, 0) / 3.0)) * (1 + .3 * noise(7, 30, 4))
south = (1 - step(d, 12, 34)) * front
h += south * (smax(h, wall, 60) - h)
over = np.maximum(d - half, 0)
grade = np.interp(sr, KS, [900, 800, 700, 650, 260, 170, 170, 420, 650, 700, 1100, 1100, 300, 150, 150])
reach = (1 - step(d, 16, 34)) * front
def river_cut(h, loose): return h + reach * (smin(h, bed + 2. * np.minimum(d, half) + 30 * step(d, .5 * half, half) * step(half, 2, 6) + loose * grade * over + 55 * over ** 1.6, 14) - h)
h = river_cut(h, .8)

# ---- 3. a climbable line over the tallest mountain between Yhlgrym and Atzhaim, whose summit keeps its height in
# the sculpt (Casimir, 29 Dec 2026)
SUMMIT = (1317.4, 1113.6); PEAK = float(h0[int((1113.6 + .5 - Y0) * S) - 6:, int((1317.4 + .5 - X0) * S) - 6:][:13, :13].max())
RIDGE = [(1256.5, 1117.5, 925), (1260, 1121.5, 1250), (1266, 1128, 2200), (1271, 1134, 3400), (1276, 1139, 4600), (1281, 1140, 4250),
        (1286, 1138, 3900), (1291, 1136, 5300), (1296, 1133, 6600), (1300, 1130, 6400), (1304, 1125, 7500), (1308, 1120, 8600),
        (1312, 1116.5, 9600), (*SUMMIT, PEAK), (1322, 1108, 9300), (1326, 1103, 8000), (1330, 1098, 6600), (1334, 1093, 5100),
        (1339, 1090, 3900), (1345, 1090, 3200), (1353, 1095, 2750), (1362, 1097, 2350), (1372, 1097, 1950), (1380, 1094, 1700),
        (1388, 1088, 1450), (1394, 1080, 1250), (1399, 1072, 1050), (1402, 1064.5, 960)]
hd, hs, HL = line_field([p[:2] for p in RIDGE])
cum = np.r_[0, np.cumsum(np.hypot(*np.diff(np.array(RIDGE)[:, :2], axis=0).T))] * KM
from scipy.interpolate import PchipInterpolator
track = PchipInterpolator(cum, [p[2] for p in RIDGE])(hs)
off = np.maximum(hd - .4, 0)
hi = np.exp(-(off / 7.5) ** 2) * step(d, 1.5, 6)     # leaves the river's own ground alone
cut = smin(h, track + 330 * off, 60); ridge = smax(cut, track - 300 * off * (1 + .7 * noise(41, 18, 3)), 60)
h += hi * (ridge - h)

# ---- 4. finer detail: water cuts ridges and gullies into the mountains
focus = 1 - step(np.minimum(d, hd), 26, 66)
focus *= 1 - step(py, 1235, 1290)
rough = step(h, 1050, 2300) * focus
seedland = h + rough * (650 * noise(21, 30, 4, True) + 260 * noise(23, 12, 3) + 60 * noise(22, 5, 2))

@njit(cache=True)
def carve(z, hold, steps, k, m):
    np.random.seed(9)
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

sub = np.s_[(1010 - Y0) * S:(1300 - Y0) * S, (1110 - X0) * S:(1470 - X0) * S]
z = seedland[sub].copy(); hold = (rough[sub] < .02)
for _ in range(3):
    z = carve(z, hold, 7, .05, .5); z = z + np.where(hold, 0, .6) * (nd.gaussian_filter(z, 1.1) - z)
def low(a): return nd.gaussian_filter(a, 13, mode='nearest')
z = nd.gaussian_filter(z, .55); detail = np.zeros((H, W)); detail[sub] = (z - low(z)) - (h[sub] - low(h[sub]))
detail *= step(focus, 0, 1) * step(h, 1000, 1700)
h += np.clip(detail, -900, 750)
h = np.where(hd < 6, h + np.exp(-(hd / .9) ** 2) * step(d, 1.5, 6) * (track - h), h)   # the line itself stays climbable
top = np.hypot(px - SUMMIT[0], py - SUMMIT[1]) * KM
h = np.where(top < 14, np.minimum(h, PEAK - 40 * top), h)              # nothing near the summit stands above it

# ---- 5. the river's ground, cut last so nothing blocks it
h = river_cut(h, 1.7)
lie = front * shelf * (1 - step(d, half * .35, half * .9)); h += lie * (bed + 2. * d + 3 * noise(31, 14, 3) * step(d, .6, 2) - h)
# ---- 6. below the falls
ds = nd.distance_transform_edt(~small) / S * KM
d_sth, _, _ = line_field(road('falls', 'sthepenhall')[1:])
d_foot = np.minimum(np.minimum(ds, d_sth), np.minimum(line_field(river['down'])[0], line_field([(1188.6, 1208.6), (1198, 1208.6)])[0]))
below = 1 - shelf; foot = below * np.exp(-(np.maximum(d_foot - 9, 0) / 5) ** 2)
shore = np.maximum(FLATS + (SOUTH_LAKE + 1 - FLATS) * np.exp(-(ds / 9) ** 2) + 1.5 * np.minimum(d_foot, 5), 0)
h += foot * (smin(h, shore + 16 + 230 * np.maximum(d_foot - 3.5, 0) ** 1.15, 4) - h)
h += below * np.exp(-(ds / 6) ** 2) * np.maximum(shore - h, 0)
h = np.where(small, SOUTH_LAKE, h); h = np.where(great, ATZH_LAKE, h)
# ---- 7. a low rise under Yhlgrym and a butte beside Atzhaim
r = np.hypot(px - 1226, py - 1161) * KM; h += 38 * np.exp(-(r / .8) ** 2)
r = np.hypot(px - 1391.2, py - 1054.5) * KM; h = np.where(r < 3, np.maximum(h, ATZH_LAKE + 74 / (1 + np.exp((np.minimum(r, 3) - .75) * 9))), h)

# ---- hand back everything outside the work, exactly
touched = np.maximum.reduce([near, pocket, south, hi, focus * (h0 > 640), reach, foot])
h = np.where(touched < 1e-3, h0, h)
h = np.minimum(h, full.max())
new = np.clip(np.rint(h * 65535 / WHITE), 1, grey.max()).astype(np.uint16)
new = np.where((np.abs(h - h0) < .3) | (h0 <= 0), grey[win], new)
res = grey.copy(); res[win] = new
py0, px0 = np.unravel_index(grey.argmax(), grey.shape); res[py0, px0] = grey.max()
assert res.max() == grey.max()
Image.fromarray(res).save(out + '/height.png', compress_level=6)

# the temporary biome map is painted by height alone: repaint only what changed band
bio = Image.open(data + '/world/maps/biome.png'); b = np.array(bio); m = res.astype(np.float64) * WHITE / 65535
band = np.where(m <= 0, 0, np.where(m < 1828.85, 1, np.where(m < 6705.45, 2, 3))).astype(np.uint8)
assert (np.where(full <= 0, 0, np.where(full < 1828.85, 1, np.where(full < 6705.45, 2, 3))) == b).all()
nb = Image.fromarray(band, 'P'); nb.putpalette(bio.getpalette()); nb.save(out + '/biome.png', bits=2, optimize=True)
c = res != grey; ys, xs = np.nonzero(c)
print('changed %.2f%% of the map, x %d-%d y %d-%d' % (100 * c.mean(), xs.min() // S, xs.max() // S, ys.min() // S, ys.max() // S), 'biome px', (band != b).sum())
np.savez_compressed(out + '/lines.npz', ridge=np.array(RIDGE), river=np.array(up))
