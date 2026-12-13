# Step 29: chunk height and biome

[[apokruphos-documents-hub]]

C2 roadmap step 29 (Bevy world page, section 10, Phase H). It depends on step 27 (the placeholder maps). It follows 5b, *Generating one chunk*, steps 1 and 2.

**Done when:** the same inputs give byte-identical chunks on every run and on `wasm32` (a CI test), and neighbouring chunks agree along their shared edges.

## Plan

1. **Core: `varif_core::chunk`.** `generate_chunk(seed, ChunkCoord, &WorldMaps) -> Chunk`, with three layers per cell: an absolute height step (`i16`), a biome (its place in the biome table, or none) and the flags `RAMP` and `CLIFF`. Integers only; it never touches `World.rng` (its draws come from `rng::derive` in the new `DOMAIN_GROUND`).
2. **Height.** The height map is blended between the centres of its pixels (bilinear, in sixteenths of a step), then seeded value noise adds local relief, and the sum rounds to the nearest step. ASSUMPTION: up to 3 steps on a 64-cell lattice and 1 step on a 16-cell lattice; their slopes stay under a step a cell, so noise alone never makes a cliff. Off the maps, the height is the nearest edge's.
3. **Ramps and cliffs.** A cell one step from a next-door cell is a `RAMP` (a walkable slope, drawn as a ramp); more than one step is a `CLIFF`, and `ground_joins` refuses the step. This is the town height rule without the town's stairs (a town `r` cell joins any step; a generated ramp does not). Each chunk is built with a one-cell apron, so its edge cells see the cells across the border.
4. **Biome.** Each cell reads the biome map at a point moved by a smooth seeded warp (ASSUMPTION: up to 24 cells, 32-cell lattice) and a per-cell seeded jitter (ASSUMPTION: up to 4 cells), kept on the maps. Borders wander and dither instead of following pixel edges. Off the maps and on unpainted land there is no biome.
5. **Pinning.** `Chunk::to_bytes` and `Chunk::digest` (FNV-1a). A new CI job, *chunks on wasm32*, runs the chunk tests on `wasm32-wasip1` in wasmtime.

## Tests

`crates/varif-core/tests/chunks.rs`: the same inputs give the same chunk; another seed changes only the relief; heights are absolute steps (Atzhaim above 1,000, Sthepenhall below 500); every cell of a 3 × 3 block matches the cell function, with edge flags that see across borders; build order does not matter; gentle ground has ramps and no cliffs; steep ground has cliffs that do not join; heights blend between pixel centres and hold at the edge off the maps; biomes follow the map away from borders and dither along them; no biome off the maps or on unpainted land. `crates/varif-core/tests/chunk_golden.rs`: seven pinned chunk digests on the placeholder maps, the same natively and on `wasm32`.
