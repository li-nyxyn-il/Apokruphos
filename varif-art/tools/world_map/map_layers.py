"""Reads the hand-drawn Umbara map and splits it into layers.

Runs inside Blender's own Python (numpy and OpenImageIO, nothing to install).
Roads, town dots and river lines are recognised and thrown away, so they never
become terrain or cut the land. What is left is:

    sea        open water joined to the edge of the map
    lake       water shut in by land
    mountains  how thickly the mountain hash lines are drawn, 0 to 1
"""

import re

import numpy as np

SEA_RGB = np.array([97, 115, 117], np.float32)
LAND_RGB = np.array([200, 191, 119], np.float32)


# Loose outlines round every range drawn on the map, in map pixels.
RANGES = [
    # The Neck, with both sides of Shentzlia's great valley.
    [(910, 554), (1372, 640), (1543, 508), (1583, 383), (1675, 310), (1820, 237),
     (2058, 198), (2163, 119), (2506, 0), (2770, 0), (2770, 145), (2612, 237),
     (2546, 369), (2427, 330), (2242, 435), (2058, 554), (2018, 686), (1754, 686),
     (1728, 923), (1675, 1121), (1610, 1187), (1570, 1247), (1320, 1300),
     (1207, 1300), (1174, 1187), (1095, 1174), (996, 844), (970, 633)],
    # The ridge between the two western lakes, and on to the north-west coast.
    [(317, 712), (435, 790), (633, 950), (554, 1003), (633, 1358), (567, 1320),
     (488, 950), (317, 805)],
    # The northern continent.
    [(686, 0), (870, 53), (923, 277), (792, 284), (739, 132)],
    # The north-eastern islands and the headland beside them.
    [(2427, 369), (2704, 369), (2704, 805), (2322, 805), (2374, 633)],
    [(2190, 950), (2414, 950), (2414, 1187), (2190, 1187)],
    # The island in the southern gulf.
    [(858, 1715), (1003, 1715), (1003, 1900), (844, 1794)],
    # The south-east desert coast.
    [(1583, 1702), (1781, 1649), (1781, 1794), (1583, 1794)],
]

# Two roads through the ranges that the game has not traced yet.
UNTRACED_ROADS = [
    [(1478, 930), (1557, 938), (1622, 937)],
    [(1261, 947), (1290, 915), (1309, 893), (1340, 886), (1372, 893), (1395, 900),
     (1415, 925), (1426, 948)],
]


def inside(outlines, shape):
    """The pixels inside any of the outlines."""
    y, x = np.mgrid[0 : shape[0], 0 : shape[1]].astype(np.float32)
    out = np.zeros(shape, bool)
    for pts in outlines:
        one = np.zeros(shape, bool)
        for (x0, y0), (x1, y1) in zip(pts, pts[1:] + pts[:1]):
            if y0 != y1:
                one ^= ((y0 > y) != (y1 > y)) & (x < (x1 - x0) * (y - y0) / (y1 - y0) + x0)
        out |= one
    return out


def read_rgb(path):
    import OpenImageIO as oiio

    image = oiio.ImageInput.open(str(path))
    if image is None:
        raise RuntimeError(f"cannot read {path}: {oiio.geterror()}")
    spec = image.spec()
    pixels = image.read_image(0, 0, 0, 3, "uint8").reshape(spec.height, spec.width, 3)
    image.close()
    return pixels


def blur(a, sigma):
    """Gaussian blur with the edge pixels repeated outward."""
    radius = max(1, int(3 * sigma + 0.5))
    k = np.exp(-0.5 * (np.arange(-radius, radius + 1) / sigma) ** 2).astype(np.float32)
    k /= k.sum()
    out = np.asarray(a, np.float32)
    for axis in (0, 1):
        n = out.shape[axis]
        pad = [(0, 0), (0, 0)]
        pad[axis] = (radius, radius)
        p = np.pad(out, pad, mode="edge")
        acc = np.zeros_like(out)
        for i, w in enumerate(k):
            acc += w * (p[i : i + n] if axis == 0 else p[:, i : i + n])
        out = acc
    return out


def soft_blur(a, sigma, step=4):
    """A wide blur, worked out on a coarser grid because it is much faster."""
    h, w = a.shape
    H, W = -(-h // step), -(-w // step)
    p = np.pad(np.asarray(a, np.float32), ((0, H * step - h), (0, W * step - w)), mode="edge")
    small = blur(p.reshape(H, step, W, step).mean((1, 3)), sigma / step)
    y, x = np.mgrid[0:h, 0:w].astype(np.float32)
    return sample(small, (x + 0.5) / step, (y + 0.5) / step)


def sample(a, x, y):
    """Bilinear read of `a` at pixel-edge coordinates (0,0 is the top-left
    corner of the first pixel, whose centre is at 0.5,0.5)."""
    h, w = a.shape
    fx = np.clip(np.asarray(x, np.float32) - 0.5, 0, w - 1)
    fy = np.clip(np.asarray(y, np.float32) - 0.5, 0, h - 1)
    x0 = np.minimum(fx.astype(np.int32), w - 2)
    y0 = np.minimum(fy.astype(np.int32), h - 2)
    tx, ty = fx - x0, fy - y0
    top = a[y0, x0] * (1 - tx) + a[y0, x0 + 1] * tx
    low = a[y0 + 1, x0] * (1 - tx) + a[y0 + 1, x0 + 1] * tx
    return top * (1 - ty) + low * ty


def label(mask, diagonal=False):
    """Connected regions of `mask`: an int32 image (0 is outside) and the size
    of each region (sizes[0] is 0)."""
    h, w = mask.shape
    edge = np.diff(np.pad(mask.astype(np.int8), ((0, 0), (1, 1))), axis=1)
    row, start = np.nonzero(edge == 1)
    _, end = np.nonzero(edge == -1)
    n = len(row)
    parent = list(range(n))

    def find(i):
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    first = np.searchsorted(row, np.arange(h + 1)).tolist()
    s, e = start.tolist(), end.tolist()
    reach = 1 if diagonal else 0
    for y in range(1, h):
        i, i_end, j, j_end = first[y - 1], first[y], first[y], first[y + 1]
        while i < i_end and j < j_end:
            if s[i] < e[j] + reach and s[j] < e[i] + reach:
                a, b = find(i), find(j)
                if a != b:
                    parent[max(a, b)] = min(a, b)
            if e[i] < e[j]:
                i += 1
            else:
                j += 1
    roots = np.array([find(i) for i in range(n)], np.int64)
    _, ids = np.unique(roots, return_inverse=True)
    ids = ids + 1
    delta = np.zeros((h, w + 1), np.int32)
    np.add.at(delta, (row, start), ids)
    np.add.at(delta, (row, end), -ids)
    out = np.cumsum(delta, axis=1, dtype=np.int32)[:, :w]
    sizes = np.bincount(ids, weights=end - start, minlength=n and ids.max() + 1).astype(np.int64)
    return out, sizes


def grow(mask, radius):
    """Dilate by a square of the given radius."""
    out = mask
    for axis in (0, 1):
        src = out.copy()
        out = src.copy()
        for r in range(1, radius + 1):
            if axis == 0:
                out[r:] |= src[:-r]
                out[:-r] |= src[r:]
            else:
                out[:, r:] |= src[:, :-r]
                out[:, :-r] |= src[:, r:]
    return out


def shrink(mask, radius):
    return ~grow(~mask, radius)


def road_pixels(roads_ron, shape):
    """The game's traced roads (`roads.ron`) and the two above, as pixels."""
    mask = np.zeros(shape, bool)
    text = open(roads_ron, encoding="utf-8").read()
    lines = [
        [(int(x), int(y)) for x, y in re.findall(r"\((\d+),\s*(\d+)\)", block)]
        for block in re.findall(r"shape:\s*\[(.*?)\]", text, re.S)
    ]
    for pts in lines + UNTRACED_ROADS:
        for (x0, y0), (x1, y1) in zip(pts, pts[1:]):
            n = max(abs(x1 - x0), abs(y1 - y0)) + 1
            xs = np.linspace(x0, x1, n).round().astype(int).clip(0, shape[1] - 1)
            ys = np.linspace(y0, y1, n).round().astype(int).clip(0, shape[0] - 1)
            mask[ys, xs] = True
    return mask


def long_strokes(mask, span):
    """Connected strokes reaching at least `span` pixels one way."""
    ids, sizes = label(mask, diagonal=True)
    n = len(sizes)
    ys, xs = np.nonzero(ids)
    at = ids[ys, xs]
    lo_x, lo_y = np.full(n, 1 << 30), np.full(n, 1 << 30)
    hi_x, hi_y = np.full(n, -1), np.full(n, -1)
    np.minimum.at(lo_x, at, xs), np.maximum.at(hi_x, at, xs)
    np.minimum.at(lo_y, at, ys), np.maximum.at(hi_y, at, ys)
    is_long = np.maximum(hi_x - lo_x, hi_y - lo_y) >= span
    is_long[0] = False
    return is_long[ids]


def read_layers(path, roads_ron):
    rgb = read_rgb(path).astype(np.float32)
    to_sea = np.sqrt(((rgb - SEA_RGB) ** 2).sum(2))
    to_land = np.sqrt(((rgb - LAND_RGB) ** 2).sum(2))
    watery = (to_sea < to_land) & (to_sea < 60)

    # River lines are 2 to 3 pixels wide. Opening the water by 2 pixels each
    # way removes them; growing back inside the water restores the coves.
    core = shrink(watery, 2)
    body = grow(core, 2) & watery
    for _ in range(2):
        body = grow(body, 1) & watery & grow(core, 4)
    ids, sizes = label(body)
    rim = np.unique(np.concatenate([ids[0], ids[-1], ids[:, 0], ids[:, -1]]))
    sea = np.isin(ids, rim[rim > 0])
    keep = sizes >= 1000  # smaller shut-in specks are river mouths and ink
    keep[0] = False
    lake = keep[ids] & ~sea

    # Dry specks of a few pixels in open water are ink as well.
    land_ids, land_sizes = label(~(sea | lake), diagonal=True)
    specks = land_sizes < 12
    specks[0] = False
    sea |= specks[land_ids]

    # Every dark stroke on land, then sort roads and rivers out of them.
    land = ~(sea | lake)
    inner = shrink(land, 3)
    r, g, b = rgb[..., 0], rgb[..., 1], rgb[..., 2]
    dark = inner & (to_land > 45)
    river = dark & (b >= r - 2)
    stroke = dark & ~grow(river, 1)
    black = stroke & (rgb.max(2) < 75)
    # A road is long; a black hash mark (the islands have some) is short.
    # Roads the game has traced are taken from its data, and what is left of
    # the faint ones shows up as a very long stroke on its own.
    # Roads the game has traced are taken from its data as well. A few faint
    # roads are left, so only the drawn ranges below can count as mountains.
    road = grow(long_strokes(grow(black, 1), 70), 2)
    road |= grow(road_pixels(roads_ron, land.shape), 5)
    hashes = stroke & ~road & inside(RANGES, land.shape)
    share = np.maximum(soft_blur(land, 13.0), 0.35)
    # One stray line alone blurs to about 0.07; the thickest hashes to 0.3.
    mountains = np.clip((soft_blur(hashes, 13.0) / share - 0.03) / 0.23, 0, 1)
    return {
        "sea": sea,
        "lake": lake,
        "river": river,
        "road": road & land,
        "hashes": hashes,
        "mountains": mountains.astype(np.float32),
    }
