# Step 28: road shapes

[[apokruphos-documents-hub]]

C2 roadmap step 28 (Bevy world page, section 10, Phase G). It depends on steps 11 (the planner) and 27 (the placeholder maps). Casimir, 12 Dec 2026: for the slice roads, map the points onto the road shape drawn on the placeholder strategic map.

**Done when:** the three slice roads have polylines from place to place, and `check-data` warns when a polyline's length and its `leagues` differ by more than a set share (ASSUMPTION: 25%).

## Plan

1. **Data.** `RoadData::shape`, an optional list of map cells `(x, y)` (pixels of the 2770 x 2316 strategic map), from the road's `from` to its `to`, each standing for its map cell's centre. `leagues` stays the rule length; the shape is only where the road runs. The loader refuses a shape with one point or a point off the map (`DataError::BadRoadShape`). The world forms write a shaped road with each point on its own line.
2. **Core: `varif_core::road_shape`.**
   - `StrategicImage` reads the map image as brightness. A pixel darker than 95 is a drawn road or a town's dot (ASSUMPTION, measured: roads about 40 to 90, hill strokes and rivers about 110 to 120, land about 185).
   - `trace_drawn_road` runs the planner (`nav::astar`) where a road pixel costs 1, a pixel touching one 3 and any other 40, and counts the cells that neither are nor touch a road.
   - `draft_on_terrain` runs the planner on terrain cost alone (no road bonus, 5b) over the height and biome maps: open ground on foot (28 minutes a map cell) plus a minute for every 5 m climbed or descended between cells (ASSUMPTION); cells the maps do not cover, sea and unpainted land are closed.
   - `simplify`: Douglas–Peucker in integers, 1 map cell of tolerance.
   - `shape_cells`, `shape_distance` and `shape_strays` measure a shape in world cells (744 a map cell, 40 a walk-minute) against its `leagues`.
3. **Checks.** `road_shape_warnings` gives `ShapeLengthDiffers` (more than 25% apart) and `ShapeEndOffItsPlace` (a first or last point not on the place's position in `map_layout.ron`). `check-data` prints them.
4. **Command.** `varif road-shapes [trace|draft] [--dry-run] [--data <folder>] [<from> <to>]...`, the slice's three roads by default, writes the shapes into `data/world/roads.ron` through `save_world_dir`, keeping its comments and every other road as it is. A trace more than 10% off the drawn roads is not written (ASSUMPTION): the map most likely does not draw that road, and `draft` is the way.

## Tests

`crates/varif-core/tests/road_shapes.rs`: the slice roads have shapes that start and end on their places; a shape writes a point a line and reads back; one point or a point off the map is refused; lengths between map cell centres; the 25% share either way; both warnings and their text; simplifying a straight run, a corner and a staircase; tracing round a bend, along a slanting road a pixel wide, and across a gap; the real map image reads and traces the same twice; the terrain draft keeps the falls road in the gorge and finds nothing off the maps. In `road_shapes.rs` (CLI): the committed slice shapes are exactly what the trace gives, each trace keeps within 5% of the drawn road, a road named backwards still runs from its `from`, and a road that is not there is reported.

## Measured (traced from `umbara_roads_only.png`)

| Road | Points | Along the shape | `leagues` | Apart |
|---|---|---|---|---|
| The falls to Sthepenhall | 29 | 45.2 leagues | 27 | +67% (warns) |
| The falls to Yhlgrym | 13 | 18.6 leagues | 15 | +24% |
| Yhlgrym to Atzhaim | 40 | 86.4 leagues | 60 | +44% (warns) |

Even the straight lines are 38.3 and 59.7 leagues for the two that warn, so the drawn roads and the `leagues` disagree at today's 744 cells a map pixel; which to trust is Casimir's call. The terrain draft on the placeholder maps gives 46.2, 19.8 and 71.6 leagues.
