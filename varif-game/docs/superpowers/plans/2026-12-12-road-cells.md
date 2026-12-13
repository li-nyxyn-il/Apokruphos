# Step 30: roads in chunks

[[apokruphos-documents-hub]]

C2 roadmap step 30 (Bevy world page, section 10, Phase H). It depends on steps 28 (road shapes) and 29 (chunk height and biome). It follows 5b, *Generating one chunk*, step 3, and the 10 Dec answers: Atzhaim's South Gate is the gate on the Yhlgrym road, and a road that meets water gets a crossing, a bridge by default (`ASSUMPTION`).

**Done when:** along the whole slice route, every road cell joins the next across chunk borders: a path test from Sthepenhall's gate to Atzhaim's gate stays on road cells.

## Plan

1. **Lines: `varif_core::road_raster`.** `RoadLine::of` turns a shaped road into world cells (each point its map cell's centre). An end at a place with a town grid moves onto the gate the road comes in by (`Place::gate_for`, `gate_cell`). `RoadNet::of` holds every shaped road.
2. **Raster.** A road is one cell wide (the style guide's one-tile road): a cell is a road cell when the line touches its square, edges and corners included (supercover), worked in half cells so every test is exact. Such a line always joins road cells edge to edge, across chunk borders and from one segment into the next. `RoadNet::is_road` and `RoadLine::cells` use the same column rule, so they always agree.
3. **Chunks.** `generate_chunk_with_roads` lays the roads on a step 29 chunk: `ROAD` cells are always walkable; road cells more than a step from a road cell beside them (in the chunk or across its border) are `STAIRS`, which join whatever the step, as a town's ramp cell does; road cells on water are `BRIDGE`.
4. **Water.** There is no river or lake layer yet (5b, water crossings). Until there is, step 29 now marks `WATER` where the painted height, blended between pixels, is at or below sea level; water is not walkable unless a road crosses it. `water_crossings` lists each run of a road's cells on water, a bridge by default. The slice route has none on the placeholder maps.
5. **Pinning.** Three road chunks join the pinned digests, and the road-cell tests join the *chunks on wasm32* CI job.

## Tests

`crates/varif-core/tests/road_cells.rs`: lines of every slant, a diagonal through corners and a bent line are edge-connected and list exactly the cells they touch; a shallow slant is one cell wide; chunks mark exactly the cells the lines touch, all walkable; a road over the sea is a bridge while the sea beside it is not walkable, with one crossing found; a road up a steep pitch gets stairs and stays walkable; the slice roads start at Sthepenhall's and Yhlgrym's gates and meet at the falls; a walk from Sthepenhall's gate over road cells reaches Atzhaim and every road cell of the route; sampled chunks along the route agree with the lines and keep the ground's heights; the route crosses no water on the placeholder maps.

## Measured (placeholder maps, seed 192)

| Road | Points | Road cells | One-step pairs | Steeper pairs |
|---|---|---|---|---|
| The falls to Yhlgrym | 13 | 67,715 | 4,604 | 0 |
| Yhlgrym to Atzhaim | 40 | 263,367 | 15,634 | 0 |
| The falls to Sthepenhall | 29 | 146,574 | 8,043 | 0 |

So the slice route needs no stairs and no bridges on today's placeholder maps; both appear in tests on made-up maps.
