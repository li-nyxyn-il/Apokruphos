# Step 44: the near terrain

[[apokruphos-documents-hub]]

Pixel Vista roadmap step 44, phase P0 (truth test), from "Apokruphos Roadmap: Pixel Vista 3D Engine" (approved by Casimir, 14 Dec). It depends on step 43 (3D canvas, PR 134, merged 14 Dec). Casimir said to start it on 14 Dec. Spec §2.1 to §2.3: a per-chunk mesh at 2 m a cell from `generate_world_chunk`, 7 × 7 chunks (±224 m); smooth ground with corners the mean of the cells round them; cliff faces in the rock ramp where cells do not join (D7); flat tops on road, stairs and stamp cells; the view ring generated read-only through `WorldGen::chunk` on `AsyncComputeTaskPool`, up to 8 chunks in flight.

**Done when:** walking the slice road shows no holes or pops at chunk edges (old step 37's test).

## Plan

1. **The ground.** `view3d::ground::built_in_ground(seed)` builds the core's `WorldGen` from `data/world` (maps, roads, stamps, scatter), built into the program, for the game's seed. It is rebuilt when a new world is loaded (`WorldGeneration`).
2. **The mesh** (`view3d::terrain`). Each cell has four corner heights. Round a corner, the cells that join smoothly (ground within a step, or a flat top and ground at the same height) share one value: the mean of their heights, or the flat top's height. Road, stairs and stamp cells are flat at their own height. Wherever two next-door cells do not share their corners, a face closes the gap: rock where they are more than a step apart, the lower cell's colour in shade otherwise. A corner's value depends only on the world cells round it, and each chunk closes the east and south edges of its cells (its far borders too), so chunks built apart meet with no holes.
3. **Colours.** Each biome's map colour (already a palette colour) moved along its ramp in three bands by a fixed sun; roads, stairs, stamps, walls and water have their own palette colours. PLACEHOLDER: step 46's index-space lighting replaces the bands. The mesh carries palette indices; they become vertex colours on an unlit, two-sided material.
4. **Streaming** (`view3d::stream`). Around the focus chunk: 7 × 7 drawn, one ring more meshed ahead, one more generated for the meshes' edges. At most 8 jobs at once, nearest first; chunks are let go one ring past where they are needed.
5. **The focus.** It starts on the party's cell as the core's dropping in finds it (`party_focus`, checked against `Bubble::drop_in`). Rendering only reads the world, so a keyboard road walk moves the view, never the party: W or Up along the road at running pace (6 m/s), S or Down back, Shift four times faster, Tab to the next shaped road. PLACEHOLDER until the camera rig (step 47) and switching levels (step 66). The camera stands 14 m behind and 9 m above the focus, looking north.
6. **Floating origin.** Chunks are placed from `GroundOrigin`, a chunk near the focus, and everything moves when the focus gets 64 chunks from it, so `f32` positions stay sharp.
7. **The test scene goes.** Step 43's placeholder scene is removed.

## Guesses (`ASSUMPTION`)

- Meshing one ring ahead of the drawn 7 × 7 (9 × 9 meshes, 11 × 11 chunks generated) is what makes "no pops" hold: the spec's 7 × 7 is the least drawn, and drawing more costs little.
- A game started from another data file still stands on the built-in maps and roads, until the 3D view loads ground from files.
- Props (scatter) are generated but not drawn yet; buildings stand on stamps from step 63.
- The HUD's Travel still plays journeys on the macro level; the 3D view stays on its focus. Following the party in 3D is step 66.
- On screen, only Casimir's machine can show it: CI builds and tests it headless.

## Tests

`view3d/terrain.rs` (3): blocks of 2 × 2 chunks along every shaped road, each meshed on its own, are watertight (lines of sight from above to below the ground, slanted and bunched on the chunk borders, cross the surface an odd number of times; through a hole it would be even); flat tops are flat and smooth ground shares its corners; every biome is drawn in its own palette colour. `view3d/stream.rs` (2): the ring runs nearest first; running at four times running pace with each job taking a frame, every chunk of the drawn 7 × 7 is built on every frame. `view3d/ground.rs` (3): the focus is the cell the core drops the party in on, at its place and along every road both ways; the view starts on a road from the party's place; chunks and cells are placed from the origin. `view3d/mod.rs` (1): with a world loaded, the 7 × 7 streams in around the party from background tasks and the camera follows the focus. Step 43's test-scene tests go with the scene.
