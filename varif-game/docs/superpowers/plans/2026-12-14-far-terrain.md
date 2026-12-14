# Step 45, part 2: the far terrain

[[apokruphos-documents-hub]]

Pixel Vista roadmap step 45, phase P0, from "Apokruphos Roadmap: Pixel Vista 3D Engine" (approved by Casimir, 14 Dec). Part 1 (PR 136) added the core's `ground_height_coarse`; this part draws with it. Spec §2.1: "Geometry clipmap of 256×256 vertices per level; level k spacing is 2^(k+1) m"; "Geomorph over 2 rings, plus skirts. The far rings converge on the near mesh because both use the same integer functions." The roadmap takes the clipmap "out to level 6" for now.

**Done when:** far rings meet the near mesh with no seams; no golden test changes.

## Plan

1. **Levels** (`view3d::far`). Level k (1 to 6) is a 256 × 256 quad grid 2^k cells apart, centred on the focus snapped to twice its spacing, with a hole exactly the square inside it: the near terrain's 7 × 7 chunks inside level 1, level k − 1 inside level k. So every hole lies on its level's grid, and every level's corners on the next one's.
2. **Heights.** `ground_height_coarse` at each vertex. On a level's outer edge, every other vertex is set on the straight edge of the coarser level's quad (the next ring in half way), so levels meet with no crack or step.
3. **Skirts.** Each level hangs a curtain down from its hole's edge: 16 m for level 1 (more than the near terrain's local relief and rounding), twice the spacing beyond that. From inside, looking out, it fills any gap between the near terrain's edge and level 1's.
4. **Colours.** Each quad's biome colour (water where the coarse height is at or below sea level) in the same placeholder sun bands as the near terrain, until step 46.
5. **Streaming.** A level is rebuilt on a background task when its square moves, one new build a frame; the old one is drawn until the new one is ready. Levels move with the floating origin, and are rebuilt when a new world loads.
6. **The camera sees far enough:** its far plane goes to 40 km.

## Guesses (`ASSUMPTION`)

- Each level is rebuilt whole when it moves, not updated a strip at a time as the spec's toroidal clipmap does; at 256² that is cheap enough on a background task, and the strip update can come with the vista (step 57).
- The skirt depths are placeholders, checked by the test against the slice's ground.
- Level 1's edge is not bent to the near terrain's heights, so it can stand a little above or below it; the skirt hides the gap, and the macro relief (step 56) is where near and far are made to agree.

## Tests

`view3d/far.rs` (4): the levels nest on each other's grids round foci along every road and far away; each level's outer edge lies on the next level's edges to a millimetre (no cracks); level 1's skirt hangs below the near terrain's edge at every cell corner round the start of every shaped road (no gap); a level's mesh leaves its hole open and hangs one skirt quad per hole edge. `view3d/mod.rs`: the streaming test now also waits for the six levels. Golden tests untouched.
