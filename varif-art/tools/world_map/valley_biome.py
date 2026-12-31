"""Paints the Yhlgrym valley's own biome on the game's biome map.

  python3 valley_biome.py <maps folder>

The folder is varif-game/data/world/maps. Reads height.png, biome_table.ron and
biome.png, and writes biome.png. Run it again after a new biome map comes in.

The valley is the ground below LOW metres that joins Yhlgrym, between the falls
canyon and the mouth of the pass, and what is left of Yhlmahn's rock round it.
Pixels of a mountain biome keep theirs: the generator lays ridges over a
mountain biome, so painting over one would change the shape of the land.
"""

import re
import sys
from collections import deque
from pathlib import Path

import numpy as np
from PIL import Image

Image.MAX_IMAGE_PIXELS = None
KEY = "yhlgrym_valley"
YHLGRYM = (4904, 4644)
# The window looked at, in map pixels: its north edge is the mouth of the pass
# and its south edge the head of the falls canyon.
X0, Y0, X1, Y1 = 4760, 4516, 5060, 4746
LOW = 1500
ROCK = "yhlmahn"
ROCK_SOUTH = 4710


def main() -> None:
    folder = Path(sys.argv[1])
    table = (folder / "biome_table.ron").read_text()
    entries = re.findall(r'\(key: "(\w+)", name: "[^"]*", colour: "#(\w{6})"([^)]*)', table)
    colour = {key: tuple(bytes.fromhex(code)) for key, code, _ in entries}
    mountains = [colour[key] for key, _, rest in entries if "mountain: true" in rest]
    white = int(re.search(r"white_metres: *(\d+)", (folder / "height.ron").read_text())[1])
    window = (X0, Y0, X1, Y1)
    grey = np.asarray(Image.open(folder / "height.png").crop(window), float)
    low = grey * white / 65535 < LOW

    image = Image.open(folder / "biome.png")
    flat = image.getpalette()
    palette = [tuple(flat[i : i + 3]) for i in range(0, len(flat), 3)]
    painted = np.asarray(image).copy()
    here = painted[Y0:Y1, X0:X1]
    if colour[KEY] in palette:
        new = palette.index(colour[KEY])
    else:
        new = int(painted.max()) + 1
        flat[new * 3 : new * 3 + 3] = colour[KEY]

    joined = np.zeros(low.shape, bool)
    start = (YHLGRYM[1] - Y0, YHLGRYM[0] - X0)
    joined[start] = True
    queue = deque([start])
    while queue:
        y, x = queue.popleft()
        for at in ((y, x + 1), (y, x - 1), (y + 1, x), (y - 1, x)):
            inside = 0 <= at[0] < low.shape[0] and 0 <= at[1] < low.shape[1]
            if inside and low[at] and not joined[at]:
                joined[at] = True
                queue.append(at)
    rock = here == palette.index(colour[ROCK])
    rock[ROCK_SOUTH - Y0 :] = False
    keep = np.isin(here, [palette.index(c) for c in mountains])
    here[(joined | rock) & ~keep] = new

    out = Image.fromarray(painted, "P")
    out.putpalette(flat)
    out.save(folder / "biome.png", optimize=True)
    print(f"{int((painted == new).sum())} pixels are {KEY}")


if __name__ == "__main__":
    main()
