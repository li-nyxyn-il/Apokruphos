# Step 27: placeholder maps of the slice route

[[apokruphos-documents-hub]]

C2 roadmap step 27 (Bevy world page, section 10, Phase G). It depends on step 26. Casimir, 7 Dec 2026: generator first, on rough placeholder height and biome maps of the slice route only.

**Done when:** the files pass step 26's checks, Atzhaim's map cell stands well above the canyon floor, and the command gives the same bytes on every run.

## Plan

1. **`varif placeholder-maps [maps folder]`** (`crates/varif-cli/src/placeholder.rs`) writes `height.png`, `height.ron`, `biome.png` and `biome.ron` into `data/world/maps` (default), reading the biome table already there.
2. **Area and scale.** The strategic-map rectangle from (1060, 1000), 380 x 360 pixels, around Sthepenhall, the falls, Yhlgrym and Atzhaim. 2x (372 cells a pixel), not the sculpt's 4x: at 4x the height map is 2.3 MB, at 2x about 0.5 MB, and rough shapes need no more. The loader takes any scale that divides 744.
3. **Shapes** (all `PLACEHOLDER`, metres above sea level, white at 8,000 m):
   - land rising from 420 m by Sthepenhall to 1,900 m toward Atzhaim;
   - Sthepenhall's plain at 380 m, Atzhaim's valley basin at 1,450 m;
   - an open river valley from Sthepenhall to the foot of the falls (380 to 560 m);
   - the canyon of the Yhl from the top of the falls (640 m) past Yhlgrym (760 m) to the valley's edge (1,430 m), walls rising 120 m a strategic pixel;
   - Atzhaim's butte, 170 m over its valley floor (1,620 m).
4. **Biomes:** Maphlia piedmont around Sthepenhall and on the Sthepenhall side of the route; the Yhl'vyn gorge along the river and canyon; Shentzlia around Atzhaim and on its side.
5. **Same bytes every run:** whole-number geometry only (integer square roots, 1,024ths along a line), and step 26's writer (fdeflate, fixed filter).
6. **`check-data`** now loads `data/world/maps` when it is there, and a map it cannot read is an error.

## Tests

In `placeholder.rs`: the committed files load; the command's bytes equal the committed files and are the same twice; Atzhaim is at least 500 m above Yhlgrym's canyon floor and 150 m over its own valley floor, and Yhlgrym is 300 m below the rim beside it; Sthepenhall, the falls, Yhlgrym and Atzhaim are in their biomes; the canyon floor never drops on the way up. In `check.rs`: a broken height map fails `check-data`.

## Measured (2x files)

Sthepenhall 380 m, the falls 559 m, Yhlgrym 759 m, the rim beside Yhlgrym 1,136 m, Atzhaim 1,620 m, its valley floor 1,450 m.
