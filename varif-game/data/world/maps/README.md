# Height and biome maps

The ground is generated from the files in this folder. The Blender source
stays in Casimir's synced Google Drive folders, which are the master. Only
exported maps go into GitHub. Do not commit `.blend` files.

## What is here now

| File | What it is |
|---|---|
| `height.png` / `height.ron` | Casimir's 1 Jan 2027 sculpt of the whole world, with the full height-map delta of the Yhlgrym finer pass (29 Dec 2026) and three ranges (31 Dec 2026) added unfiltered: 16-bit grey, 11,080 x 9,264, scale 4, offset `(0, 0)`, black at sea level. Provenance: Casimir 1 Jan 2027 sculpt + full finer-pass/ranges delta. |
| `biome.png` / `biome.ron` | **Temporary.** Iyve's full-world biome map v2 (30 Dec 2026) on the same grid, with all 12 regional biomes, and the Yhlgrym valley laid over it. Casimir's painted biome map replaces it. |
| `biome_table.ron` | The 13 biomes and their map colours. |
| `scatter.ron` | What grows on each biome, and in what groves and drifts. |
| `landforms.ron` | Gorges and buttes, too fine for a height map whose pixel is 372 m. The game lays them over whatever `height.png` holds (`varif_core::landforms`). Optional. |
| `streams.bin` | Where rain runs off the ground above: streams, side rivers and ponds. Made by `survey-water`, never by hand. Optional: without it the world has only the rivers and lakes of `water.ron`. |

The slice export (760 x 720, scale 2, offset `(2120, 2000)`) is a regional
cut of the same sculpt. The game uses the full map.

## Import notes: 1 Jan 2027 sculpt with full finer-pass/ranges delta

The 1 Jan 2027 map is Casimir's Blender re-sculpt plus the full
height-map delta of the 29 Dec finer pass and the 31 Dec ranges
(repo `height.png` minus the 27 Dec export), added unfiltered so those
changes sit on his new heights. The sea mask is unchanged. No land
pixel is at or below sea level.

The highest point is height pixel `(6568, 2799)` (strategic map px
`(1642, 700)`), grey 33,902. `white_metres` 23,568 puts it at 12,192 m
(40,000 ft).

Do not run `finer_pass.py` or `ranges_pass.py` on this file: the full
delta is already in it. After import, run `survey-water`,
`valley_biome.py` and `check-data --strict` as below. Do not run
`placeholder-maps`.

Lake and river levels were raised to fit 1 Jan 2027 sculpt (Casimir).
Atzch Lake stands at 2,343 m and the lake below the falls at 534 m.
Each keeps its drawn shore. A basin is carved under each footprint:
Atzch Lake has a 4 m shelf and is 48 m deep in the middle; the lake
below the falls has a 3 m shelf and is 14 m deep in the middle. The
Yhl'vyn falls from 2,342 m to 928 m at the lip, then to 534 m in the
lake below the falls. The low road's gorge floor was re-derived to that
river, from 1,907 m at the Atzhaim end to 1,091 m at the Yhlgrym end.

## Vertical scale: 40,000 feet

Casimir asked that the highest point of the map stand at 40,000 feet.
With real-world units that is 12,192 m (`40,000 * 0.3048`). Sea level
stays 0. Horizontal scale is unchanged.

`white_metres` in `height.ron` is the height of **white** (grey 65,535),
not the height of the highest painted pixel. The loader converts a grey
value `g` with sea level 0 as

```
metres = round(g * white_metres / 65535)
```

The 1 Jan 2027 map does not use the full 16-bit range. The highest pixel
is 33,902. Setting `white_metres` to 12,192 would put that peak at about
6,307 m. The sidecar therefore uses

```
white_metres = 23,568
```

which is the integer nearest `12192 * 65535 / 33902` that still rounds
grey 33,902 to 12,192 m.

A later export will have its own highest pixel. Keep 40,000 feet like
this:

1. Export a 16-bit greyscale PNG, black at sea level, covering the whole
   world at 4x (11,080 x 9,264) or another scale that divides 744.
2. Measure the highest grey value `peak` in that PNG. Do not trust a
   sidecar that still says `white_metres: 8000`.
3. Choose the integer `white_metres` nearest `12192 * 65535 / peak` for
   which `round(peak * white_metres / 65535) == 12192`.
4. Copy the PNG to `height.png` and write `height.ron` with `sea_level: 0`
   and that `white_metres`. For a whole-world map, `scale` may be left
   out (it is then read from the size) or given as `Some(4)` with offset
   `(0, 0)`.
   Nothing else needs changing: the web build packs its own smaller copy
   from this PNG, and stops if a single height differs.
5. Run `cargo run --release -- survey-water` from `varif-game/`, so the
   streams and ponds follow the new ground (see below).
6. Run `cargo run -- check-data --strict data`.
7. Confirm the peak: load the maps and read `HeightMap::metres` at the
   peak pixel. Then generate the ground there: local relief is at most
   4 m, and mountain macro relief can raise a crest by about 173 m or
   carve about 87 m. Chunk heights are `i16` steps (1 m), so 12,192 m
   plus that relief still fits. The strategy camera and its overlays
   must stay above the generated peaks.

If a later sculpt uses the full range and the peak really is white,
`white_metres` becomes 12,192.

Hand-made corrections live in `data/world/edits/heights/` as offsets on
top of whatever `height.png` generates. Replacing the height map does
not wipe those edits. An edit's optional `base` hash is only a warning
when it no longer matches.

## Streams, side rivers and ponds

`cargo run --release -- survey-water` works out where rain runs over the
whole height map and writes `streams.bin`. It takes about two and a half
minutes. Run it again after any change to `height.png`, `landforms.ron`,
the biome map, the rivers and lakes of `water.ron`, or where towns stand.
`check-data` warns when the ground has changed since the last survey. It
does not notice the other changes.

- Water follows the lowest way down to a river, a lake or the sea. The
  rivers in `water.ron` are kept, and streams run into them.
- A hollow more than 40 m deep with no way out holds a lake. A shallower one
  is filled or cut through.
- How much runs off each biome is `runoff` in `biome_table.ron`. Lower it
  for fewer streams. The values are placeholders.

## The finer pass from the falls to Atzhaim

Made on 29 Dec 2026 over the 27 Dec export. It changes 1.8% of the map:
the drop at the falls (305 m), the canyons and valley floors the drawn road
runs through, a climbable line over the tallest mountain between Yhlgrym and
Atzhaim, and the floor of the Great Valley, raised from 585 m to about 930 m
so that the drawn river runs downhill. The highest pixel and `white_metres`
did not change.

**The Blender master does not have it.** The 1 Jan 2027 import adds the
full height-map delta of that pass back onto the new sculpt. Do not run
`finer_pass.py` on the current `height.png`.

## The three ranges, the low road's gorge and the buttes

Made on 31 Dec 2026 from Casimir's playtest notes, as a first crack for them
to refine in Blender. Two parts:

- **In `height.png`:** three ranges northeast of Yhlgrym, each taller than the
  one before it, and low swells and benches in southern Shentzlia. The 1 Jan
  2027 import adds that full delta back onto the new sculpt.
- **In `landforms.ron`:** the low road's gorge from the head of the Yhlgrym
  valley to the Great Valley, and about 2,950 buttes. `roads.ron` has the
  road's line through the gorge and `water.ron` the Yhl'vyn beside it.

**The Blender master has neither.** A new export replaces the first part and
keeps the second. To lay the ranges over a new export, run the scripts in
`varif-art/tools/world_map/` in the order its README gives. To drop a gorge or
a butte, delete it from `landforms.ron`. Do not run `ranges_pass.py` on the
current `height.png`: the ranges delta is already in it.

## Temporary biome map

Until Casimir paints the real biome map, `biome.png` is Iyve's temporary
full-world map v2 (30 Dec 2026), built on the 27 Dec height map. Every
colour is already in `biome_table.ron`. Upper Shentz is the northern half
of the Atzhaim basin and Lower Shentz (Shentzlia) the southern half;
height is a band inside a biome, not a biome of its own.

The v2 map still has placeholder straight edges around Yhlmahn, Koloudian,
Vin and Vonelhyl and the Ptormyk valley, and the Aphlora/Maphlia line is
approximate. When the painted map arrives, copy it to `biome.png`, keep
`biome.ron` on the same grid as the height map, and drop the TEMPORARY
note.

The Yhlgrym valley (31 Dec 2026) is a thirteenth biome of its own, a small green
oasis between two deserts. `varif-art/tools/world_map/valley_biome.py` paints it
into `biome.png` from the height map: the low ground joined to Yhlgrym. Run it
again after a new `height.png` or biome map. It leaves the mountain belt's
pixels alone, because that biome also shapes the ground.

## Placeholder command

`cargo run -- placeholder-maps` still writes the old slice-route shapes,
for tests of that generator. Do not run it on this folder: it would
overwrite the sculpt.
