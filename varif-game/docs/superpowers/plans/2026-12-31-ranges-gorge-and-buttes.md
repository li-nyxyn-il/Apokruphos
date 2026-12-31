# Three ranges, a narrow pass and buttes

Casimir, 31 Dec 2026 (Notion, "Casimir's Biome and World Notes"):

- The mountains northeast of Yhlgrym should be "the violent eruption of peak
  after peak", three ranges each taller than the last. They were "only a gently
  sloping ridge".
- The low road's pass is "suppose to be a narrow and winding path along the
  river with sharp cliff and moutain faces to either side pretty much the whole
  way". It was "wide enough to fit an entire sprawling city in".
- Southern Shentzlia: "make the terrain less flat, adding buttes and whatnot".
- On who shapes it: "give it your own crack at it first". Casimir refines it in
  Blender afterwards.

## Why two layers

A pixel of the height map is 372 m, so the narrowest valley it can hold is
about a kilometre across. The ranges go in the height map. The gorge and the
buttes go in `data/world/maps/landforms.ron`, laid over the painted ground as
each cell is made (`varif_core::landforms`). A new export from Blender keeps
them.

- A gorge only cuts: scree, a cliff of about 120 m, a ledge, a cliff of about
  190 m, a ledge, then steep mountainside, until it meets the land.
- A butte only raises: a level top, a cliff, and a skirt that can be climbed.
- Order: painted height, macro relief, landforms, local relief, terrain edits,
  water, roads. In a gorge a river's banks reach 6 cells and not 48, or they
  would lay the cliffs back.
- Whole numbers only, so that every machine makes the same ground.
- The far terrain shows a gorge to level 8 and buttes to level 7.

## What is where

- First range: crest about 2,700 to 3,500 m. Second: 4,600 to 6,000 m. Third:
  8,200 m to the summit, 12,192 m. From Yhlgrym they stand at about 3, 4 and
  5 degrees over the horizon.
- The gorge: 267 km along its course, its floor mostly 130 to 180 m wide, with
  11 wider places to camp. The road keeps to the river's left bank going up from
  Yhlgrym, as on the drawn map, so it needs no bridge.
- The high road has no road data yet. A line that can be climbed over a peak of
  each range is in the shape (`HIGH_ROAD` in `ranges_pass.py`).

## PLACEHOLDER

Crest lines and heights, the gorge's course and walls, and every butte.
