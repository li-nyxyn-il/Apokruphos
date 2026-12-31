"""The low road's gorge, the Yhl'vyn in it, and the buttes of southern Shentzlia.

  python3 landforms.py <data folder> <new folder>

Reads world/maps/height.png, world/roads.ron and world/water.ron, and writes to the new folder:

  landforms.ron   the gorge and the buttes, for world/maps/ (the game lays them over the height map)
  roads.ron       with the line of the road from Yhlgrym to Atzhaim wound through the gorge
  water.ron       with the Yhl'vyn beside it, from Atzh Lake to the lip of the falls

Run it before ranges_pass.py, which shapes the mountains round the gorge it draws, and again after any
change to the heights near the river. The same maps give the same files. Points are in strategic-map
pixels (744 cells, 1.488 km) or world cells (2 m).
"""
import json, os, re, sys
import numpy as np
from PIL import Image
from scipy import ndimage as nd
Image.MAX_IMAGE_PIXELS = None
PER, KM, WHITE = 744, 1.488, 31216

# ---------------------------------------------------------------- the numbers
HEAD, MOUTH = (1251, 1133), (1315, 1069)         # where the road enters the gorge, and where it comes out
FLOOR = (909, 918)                               # the gorge's floor at each, in metres
HALF = (32, 46)                                  # half its floor's width, in cells: narrow, and at its widest
ROOMS = 11                                       # how many times it opens out enough to camp in
ROOM_HALF = 85
BENDS = ((1900., 300.), (720., 95.), (290., 26.))   # the winding: each wave's length and how far it swings, in cells
ROAD_AT, RIVER_AT = -17, 13                      # from the middle of the floor, to the right on the way up from Yhlgrym
RIVER_WIDE, RIVER_WIDE_OPEN = 13, 22             # in cells, in the gorge and in the open valleys
RIVER_UNDER = 5                                  # how far the water stands under the floor, in metres
BUTTE_TRIES = 60000

data, out = sys.argv[1:3]
grey = np.array(Image.open(data + '/world/maps/height.png'))
roads_text = open(data + '/world/roads.ron').read()
up = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'finer_pass_river.json')))['up'][::-1]
rng = np.random.default_rng(192)

def shape(a, b):
    k = re.search(r'from: "%s",\s*to: "%s",.*?shape: \[(.*?)\]' % (a, b), roads_text, re.S)
    return [(int(x), int(y)) for x, y in re.findall(r'\((\d+),\s*(\d+)\)', k[1])]

def cells(points): return (np.array(points, float) + .5) * PER

def walk(line, every):
    """The line as points `every` cells apart, and how far along each is."""
    s = np.r_[0, np.cumsum(np.hypot(*np.diff(line, axis=0).T))]
    t = np.linspace(0, s[-1], max(2, int(round(s[-1] / every)) + 1))
    return np.c_[np.interp(t, s, line[:, 0]), np.interp(t, s, line[:, 1])], t

def smooth(line, sigma):
    """Rounds a line's corners; its two ends stay."""
    n = len(line); pad = int(sigma * 4)
    ends = np.r_[2 * line[0] - line[np.minimum(np.arange(pad, 0, -1), n - 1)], line, 2 * line[-1] - line[np.maximum(n - 2 - np.arange(pad), 0)]]
    return nd.gaussian_filter1d(ends, sigma, axis=0)[pad:pad + n]

def rights(line):
    """To the right of the way at each point, on a map whose y runs south."""
    way = np.gradient(line, axis=0); way /= np.maximum(np.hypot(*way.T), 1e-9)[:, None]
    return np.c_[-way[:, 1], way[:, 0]]

def wave(t, length):
    """A swing between -1 and 1 that is never quite the same twice."""
    n = int(t[-1] / length * 2) + 4; knots = np.arange(n) * length / 2 + rng.uniform(-.17, .17, n) * length
    high = np.where(np.arange(n) % 2, 1, -1) * rng.uniform(.45, 1, n)
    from scipy.interpolate import PchipInterpolator
    return PchipInterpolator(knots, high)(np.clip(t, knots[0], knots[-1]))

def metres(line):
    """The painted height at cells, blended between the pixels as the game does it."""
    p = np.asarray(line) / 186 - .5
    return nd.map_coordinates(grey, [p[:, 1], p[:, 0]], order=1, output=np.float64) * WHITE / 65535

# ---- the gorge
low_road = shape('yhlgrym', 'atzhaim')
a, b = low_road.index(HEAD), low_road.index(MOUTH)
line, t = walk(cells(low_road[a:b + 1]), 20)
line = smooth(line, 45)
line, t = walk(line, 20)
ends = np.clip(np.minimum(t, t[-1] - t) / 1500, 0, 1)
for length, swing in BENDS:
    line = line + rights(line) * (wave(t, length) * swing * ends)[:, None]
    line, t = walk(smooth(line, 1.5), 20); ends = np.clip(np.minimum(t, t[-1] - t) / 1500, 0, 1)
gorge = smooth(line, 2.5); gorge, t = walk(gorge, 20)
half = HALF[0] + (HALF[1] - HALF[0]) * (.5 + .5 * wave(t, 900))
for at in np.linspace(0, t[-1], ROOMS + 2)[1:-1] + rng.uniform(-2500, 2500, ROOMS):
    half = np.maximum(half, ROOM_HALF * np.exp(-((t - at) / rng.uniform(90, 170)) ** 2))
half = np.maximum(half, 260 * np.exp(-(np.minimum(t, t[-1] - t) / 260) ** 1.2))          # it opens to the valleys at its ends
floor = np.interp(t, [0, t[-1]], FLOOR)
side = rights(gorge)
print('the gorge: %.0f km, its floor %.0f to %.0f m wide' % (t[-1] * .002, 4 * half.min(), 4 * half.max()))

# ---- the road's line: as it was in the valleys, and along the gorge's left side between
road_in = smooth(gorge + side * (ROAD_AT + 2.5 * wave(t, 170))[:, None], 1)
before, after = cells(low_road[:a]), cells(low_road[b + 1:])
road_line = np.rint(np.r_[before, road_in[::2], after]).astype(int)
nodes = [tuple(p) for p in np.r_[before[1:], road_in[::2][5:-5:200], after[:-1]].round().astype(int)]

# ---- the river, from the lake down
def near(point): return int(np.argmin([np.hypot(x - point[0], y - point[1]) for x, y in up]))
lake_side = [p for p in up[near((1320, 1066)):]][::-1]
valley = [p for p in up[:near((1254, 1131))]][::-1]
# The drawn river passes the town a few km off; here it runs below its eastern wall.
valley = [p for p in valley if not (1155 < p[1] < 1169 and p[0] > 1224)]
turn = next(i for i, p in enumerate(valley) if p[1] >= 1169)
valley[turn:turn] = [(1231, 1157.2), (1228.4, 1158.6), (1227.2, 1160.6), (1227.0, 1163), (1226.6, 1166)]
# Below the valley the drawn river strays from the canyon the road runs in, and the canyon is where the low ground is.
valley = [p for p in valley if p[1] < 1177] + [(x + .35, y + .35) for x, y in shape('falls', 'yhlgrym')[::-1] if 1177 < y < 1204] + [(1195.5, 1205.4), (1196, 1207), (1195, 1208.6)]
road_way, _ = walk(np.r_[cells(shape('falls', 'yhlgrym')[1:]), cells(low_road[1:])], 20)
road_side = rights(smooth(road_way, 8))
def open_river(points, keep=130):
    line, t = walk(cells(points), 20); line = smooth(line, 14); line, t = walk(line, 20)
    for length, swing in ((900., 120.), (330., 45.)):
        line = line + rights(line) * (wave(t, length) * swing)[:, None]; line, t = walk(smooth(line, 2), 20)
    from scipy.spatial import cKDTree
    d, i = cKDTree(road_way).query(line)
    right = ((line - road_way[i]) * road_side[i]).sum(1)
    move = np.where((d < 900) & (right < keep), keep - right, 0)
    move = nd.maximum_filter1d(move, 25); move = nd.gaussian_filter1d(move, 9)
    return smooth(line + road_side[i] * move[:, None], 6)
river_in = smooth(gorge + side * (RIVER_AT + 4 * wave(t, 210))[:, None], 1)[::-1]
first, last = open_river(lake_side), open_river(valley)
river = np.r_[first[:-25], river_in, last[25:]]
river, along = walk(river, 14)
for _ in range(2):                                                         # joins without a kink
    for join in (first[-25], last[25]):
        n = np.hypot(*(river - join).T); w = np.exp(-(n / 260) ** 4)[:, None]
        river = river * (1 - w) + smooth(river, 12) * w
from scipy.spatial import cKDTree
tree = cKDTree(gorge); off, i = tree.query(river); inside = (off < 40) & (i > 12) & (i < len(gorge) - 12)
bed = np.where(inside, floor[i] - RIVER_UNDER, metres(river) - 6)
low = nd.minimum_filter1d(bed, 9)
level = np.minimum.accumulate(np.floor(low)).astype(int)
wide = np.where(inside, RIVER_WIDE, RIVER_WIDE_OPEN).astype(float)
wide = np.maximum(nd.gaussian_filter1d(wide, 10), RIVER_WIDE).round().astype(int)
cut = np.where(inside, floor[i], metres(river)) - level
shape_km = np.hypot(*np.diff(cells(low_road), axis=0).T).sum() * .002
print('the road: %.0f km as drawn on the map, %.0f km on the ground' % (shape_km, np.hypot(*np.diff(road_line, axis=0).T).sum() * .002))
print("the Yhl'vyn: %.0f km, from %d m to %d m, cut at most %.0f m into the ground, at %s" % (along[-1] * .002, level[0], level[-1], cut.max(), river[cut.argmax()] / PER - .5))
keep = np.r_[np.arange(0, len(river) - 1, 2), len(river) - 1]
course = np.c_[river.round().astype(int), level, wide][keep]
def steps(rows): return ' '.join(','.join(map(str, r)) for r in np.diff(np.r_[np.zeros((1, rows.shape[1]), int), rows], axis=0))

# ---- the buttes
art = np.array(Image.open(data + '/umbara_roads_only.png').convert('RGB')).astype(int)
wet, _ = nd.label(nd.binary_opening(np.abs(art - art[1000, 1420]).max(2) < 25, iterations=2))
lake = nd.distance_transform_edt(wet != wet[1000, 1420])
ways = [walk(cells([(int(x), int(y)) for x, y in re.findall(r'\((\d+),\s*(\d+)\)', k)]), 60)[0]
        for k in re.findall(r'shape: \[(.*?)\]', roads_text, re.S)]
ways = cKDTree(np.concatenate(ways + [road_line]))
waters = cKDTree(river)
towns = cKDTree(cells([(1386, 1054), (1354, 1121)]))
thick = nd.zoom(rng.uniform(0, 1, (26, 26)), 10, order=3)                  # where they stand together, over the window below
X0, Y0, X1, Y1 = 1302, 1036, 1452, 1204
spots = np.c_[rng.uniform(X0, X1, BUTTE_TRIES), rng.uniform(Y0, Y1, BUTTE_TRIES)]
stand = cells(spots); far = ways.query(stand)[0]
chance = np.clip((thick[((spots[:, 1] - Y0) * 1.4).astype(int), ((spots[:, 0] - X0) * 1.4).astype(int)] - .42) * 2.6, .02, 1)
chance *= np.clip(1.25 - far / 9000, .12, 1)                               # most of them where the roads go
ok = (rng.uniform(0, 1, BUTTE_TRIES) < chance) & (waters.query(stand)[0] > 420) & (towns.query(stand)[0] > 2600)
ok &= (lake[spots[:, 1].round().astype(int), spots[:, 0].round().astype(int)] > 3) & (metres(stand) > 924) & (metres(stand) < 1090)
kind = rng.choice(3, BUTTE_TRIES, p=(.5, .34, .16))                        # a stack, a butte, a mesa
wide_ = np.choose(kind, [rng.uniform(10, 26, BUTTE_TRIES), rng.uniform(32, 85, BUTTE_TRIES), rng.uniform(110, 260, BUTTE_TRIES)])
tall = np.choose(kind, [rng.uniform(18, 60, BUTTE_TRIES), rng.uniform(50, 135, BUTTE_TRIES), rng.uniform(60, 150, BUTTE_TRIES)])
ok &= far > wide_ * 1.3 + tall + 70
buttes, grid = [], {}
for n in np.flatnonzero(ok):
    (x, y), r, h = stand[n], wide_[n], tall[n]
    box = int(x // 700), int(y // 700)
    others = [o for dx in (-1, 0, 1) for dy in (-1, 0, 1) for o in grid.get((box[0] + dx, box[1] + dy), [])]
    if any(np.hypot(x - o[0], y - o[1]) < (r + o[2]) * 1.1 + 40 for o in others): continue
    grid.setdefault(box, []).append((x, y, r)); buttes.append((round(x), round(y), round(r), round(h)))
buttes.sort()
print(len(buttes), 'buttes')

# ---- write
g = np.c_[gorge.round().astype(int), floor.round().astype(int), half.round().astype(int)][::4]
def rows(items, per): return ''.join('            ' + ' '.join('(%s),' % ', '.join(map(str, i)) for i in items[n:n + per]) + '\n' for n in range(0, len(items), per))
open(out + '/landforms.ron', 'w').write('''// Landforms too fine for height.png, whose pixel is 372 m across: gorges cut into the ground and
// buttes raised on it (varif_core::landforms). The game lays them over whatever the height map holds,
// so a new height map from Blender keeps them. Take one out and its ground is the height map's again.
//
// A gorge is its course: each point's cell (x, y), the height of the floor there in metres, and half
// the floor's width in cells of 2 m. It only ever cuts. A butte is the cell (x, y) of its middle, the
// radius of its top in cells, and its height over the ground round it in metres.
//
// Drawn by varif-art/tools/world_map/landforms.py, which also draws the road and the river through the
// gorge. PLACEHOLDER: every butte's place and size.
(
    gorges: [
        (
            key: "low_road",
            notes: "The low road's pass, from the head of the Yhlgrym valley to the Great Valley: a narrow winding way along the Yhl'vyn between sheer cliffs (Casimir, 31 Dec 2026).",
            course: [
''' + rows(g.tolist(), 6).replace('            (', '                (') + '''            ],
        ),
    ],
    buttes: [
''' + rows(buttes, 6).replace('            (', '        (') + '''    ],
)
''')
k = re.search(r'(from: "yhlgrym",\s*to: "atzhaim",.*?shape: \[.*?\],\n)(        nodes: \[.*?\],\n)?(        line: "[^"]*",\n)?', roads_text, re.S)
new = k[1] + '        nodes: [\n' + ''.join('            (%d, %d),\n' % n for n in nodes) + '        ],\n        line: "%s",\n' % steps(road_line)
open(out + '/roads.ron', 'w').write(roads_text[:k.start()] + new + roads_text[k.end():])
water = open(data + '/world/water.ron').read()
yhl = '''    (
        key: "yhlvyn",
        name: "The Yhl'vyn",
        notes: "From Atzh Lake through the low road's gorge and past Yhlgrym to the lip of the falls. Drawn by varif-art/tools/world_map/landforms.py.",
        nodes: [%s],
        course: "%s",
    ),
''' % (', '.join('(%d, %d, %d)' % (r[0], r[1], r[3]) for r in np.r_[course[:-1:250], course[-1:]]), steps(course))
water = re.sub(r'    \(\n        key: "yhlvyn",.*?\n    \),\n', '', water, flags=re.S)
water = re.sub(r'rivers: \[\n?', lambda m: 'rivers: [\n' + yhl, water, count=1)
open(out + '/water.ron', 'w').write(water.replace(' There are none yet.', ''))
np.savez(out + '/lines.npz', gorge=gorge, road=road_line, river=river, level=level, half=half, buttes=np.array(buttes))
