# Step 26: height and biome map loaders

[[apokruphos-documents-hub]]

C2 roadmap step 26 (Bevy world page, section 10, Phase G). It depends on step 25.

**Done when:** a 2x test image loads at the right scale, and a wrong size or an unknown biome colour is refused with a clear error.

## Plan

1. **Core: `varif_core::maps`.** Reads and writes PNGs with the `png` crate (pure Rust, already in the lock file through Bevy).
2. **Height map** (`height.png` and its sidecar `height.ron`): 16-bit greyscale only. The sidecar gives `white_metres` (the height of white above sea level), `sea_level` (its grey value, 0 for black) and, for a map of part of the world, `scale` and `offset`. `metres()` rounds to the nearest whole metre; `steps()` uses `STEP_METRES` = 1 (decided 1 Dec).
3. **Biome map** (`biome.png` and `biome.ron`): indexed colour only, at 1, 2, 4 or 8 bits. Each pixel's biome is found by its palette colour in the table, not by its raw index (an image editor may reorder the palette). A colour no pixel uses is ignored; a used colour the table lacks is refused with the pixel's place.
4. **Biome table** (`data/world/maps/biome_table.ron`): the 12 biomes of Biomes (Design) and their v0.1 colours (signed off 7 Dec), and `#07080E` for sea and unpainted land.
5. **Grids.** With no `scale`, a map must be the whole world at a whole multiple of 2770 x 2316, and the scale comes from its size. A scale must divide 744 (so each pixel is whole cells: 1, 2, 3, 4, 6, 8, 12, 24). A rectangle must stay inside the world. The two maps must share one grid.
6. **Writing.** `to_png` writes the same bytes on every run, with fdeflate (not flate2, whose output can follow a backend another crate turns on) and a fixed Paeth filter. Step 27 uses it.
7. `WorldMaps::read(dir)` reads the five files; `biome_at` and `metres_at` look up a world cell (no blending; that is step 29).

## Tests

`crates/varif-core/tests/maps.rs`: a 2x rectangle at the right scale and cells; whole-world scale from size; wrong size, bad scale and off-the-world rectangles refused; 8-bit grey and RGB refused; heights from sea level and white; biomes by colour with a reordered palette; 4-bit packing; an unknown colour refused with its place; bad tables; grids that differ; write and read back.
