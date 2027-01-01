# The world map in Blender

`varif-art/terrain/varif_world.blend` is the sculpting master: a land mesh traced from `varif-game/data/umbara_roads_only.png`. The .blend is not in git (it is large and every save changes all of it), so back it up yourself.

## Sculpting

- Sculpt `VARIF_Land` in Sculpt mode. The drawn map lies on the mesh as a guide.
- **The coast is protected.** Coast and lake points are masked, and brushes move the ground up and down only. If the coast is ever damaged, press **Restore and protect coastline** in the sidebar (N, Varif tab).
- The exported coastline comes from a traced mask packed in the .blend, never from the mesh.
- To sculpt a lake, clear its mask first (Alt M clears the whole mask; the button puts the coast's back).
- Leave out Remesh and Dyntopo: they rebuild the mesh and lose the coast data. For finer detail add a **Multires** modifier. The coast's hard edges are creased for it.
- 1 unit across is 1 km. Heights are 20 times taller than life, so 1,000 m is 20 units and white (8,000 m) is 160. The export undoes this.

If the Varif tab is missing, choose **Allow Execution** when Blender asks, or run the text `start_varif_panel.py` in the Scripting tab.

## Exporting the height map

From the Varif tab, or from the repository's root:

```
blender -b varif-art/terrain/varif_world.blend --python varif-art/tools/world_map/world_heightmap.py -- full
```

| Export | File in `varif-game/exports/` | What it is |
| --- | --- | --- |
| `preview` | `height_preview.png` | 2,770 x 2,316, stretched so the highest point is white. For looking at only |
| `slice` | `height_slice.png`, `.ron` | The rectangle `biome.png` covers today |
| `full` | `height_full.png`, `.ron` | The whole world, 11,080 x 9,264 |

Both game files are 16-bit grey, linear, black at sea level and white at 8,000 m. Nothing is put into the game for you: copy the PNG and its `.ron` over `height.png` and `height.ron` in `varif-game/data/world/maps/`. The game needs the height and biome maps to cover the same rectangle, so use `slice` until there is a biome map of the whole world.

## The finer pass from the falls to Atzhaim

`finer_pass.py` lays finer detail (canyons, the falls, valley floors, gullies and a climbable line over the tallest peak) over an exported height map, and paints the temporary biome map to match. It needs numpy, scipy, pillow and numba, and about a minute.

```
python3 varif-art/tools/world_map/finer_pass.py <data folder> varif-art/tools/world_map/finer_pass_river.json <new folder>
```

Give it a data folder whose `height.png` has **not** had the pass yet: a second pass on top of the first is wrong. It writes `height.png` and `biome.png` to the new folder and never touches the originals. Copy both into `varif-game/data/world/maps/`. The map before the pass is in git, in the commit before the one that added this file.

`finer_pass_river.json` is the Yhl'vyn traced from the drawn map, from Atzh Lake to Sthepenhall. The numbers that shape the ground stand together near the top of the script.

`valley_biome.py` paints the Yhlgrym valley's own biome into the biome map: the low ground joined to Yhlgrym. Run it after `finer_pass.py`, or after any new height map or biome map.

## The three ranges, the gorge and the buttes

These go on after the finer pass. They need numpy, scipy, pillow and numba, and about a minute.

```
python3 varif-art/tools/world_map/landforms.py <data folder> <new folder>
python3 varif-art/tools/world_map/ranges_pass.py <data folder> <new folder>
```

1. `landforms.py` draws the low road's gorge, the road's line and the Yhl'vyn through it, and the buttes. It writes `landforms.ron`, `roads.ron` and `water.ron`.
2. `ranges_pass.py` reads the gorge's course from there and writes `height.png` with the three ranges round it. Give it a map that has **not** had this pass yet. It stops if the coast or the highest point would move.
3. Copy `height.png` and `landforms.ron` into `varif-game/data/world/maps/`, and `roads.ron` and `water.ron` into `varif-game/data/world/`. Then run `landforms.py` once more on that data and copy its files again, because where a butte may stand depends on the new heights.

After a sculpt in Blender that keeps these mountains, only `landforms.py` is needed. Both write to the new folder and never touch the originals. Each range's crest is a list of points and heights near the top of `ranges_pass.py`; the gorge's width, bends and camping places are near the top of `landforms.py`.

## Starting again

```
blender -b --factory-startup --python-exit-code 1 --python varif-art/tools/world_map/build_world_mesh.py -- new.blend
```

It never replaces an existing file. The starting heights are PLACEHOLDER numbers at the top of `build_world_mesh.py`.
