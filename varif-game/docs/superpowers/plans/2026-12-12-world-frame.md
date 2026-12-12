# Step 25: one world frame

[[apokruphos-documents-hub]]

C2 roadmap step 25 (Bevy world page, section 10, C2 roadmap, Phase G). It depends on nothing.

**Done when:** conversions round-trip in tests, and a new check says each town's origin falls in its place's map cell in `map_layout.ron`.

## Plan

1. **Core: `varif_core::space`.**
   - `WorldCell` (`i32` x, y): one cell of the one world frame. `chunk()`, `in_chunk()`, `map_cell()`, `in_map_cell()`, `offset()`.
   - `ChunkCoord` (`i32` x, y) for 32 x 32 chunks (`CHUNK_SIZE`): `origin()`, `cell(x, y)`.
   - `CELLS_PER_MAP_CELL` = 744 (Casimir, 10 Dec 2026: 186 cells to a pixel of a 4x map). The macro cell is the existing `MapCell` (one strategic-map pixel). `map_cell_origin`, `map_cell_centre`, `on_the_map`.
   - `MAP_WIDTH` and `MAP_HEIGHT` (2770 x 2316) move here from `varif-cli`'s check.
   - Every conversion floors (`div_euclid`), so negative cells land in the right chunk and map cell.
2. **Towns.** `TownGrid::origin_cell()` and `TownGrid::world_cell((x, y))` put a grid's cells in the world frame by its existing `origin`.
3. **The check.** `map_layout_warnings` adds `DataWarning::TownOffItsMapCell` when a town grid's origin is not in the map cell that `map_layout.ron` gives its place. `varif check-data` prints it.
4. **Editor.** The town painter's `CELLS_PER_MAP_PIXEL` now reads the core's number, so there is one 744.

## Tests

`crates/varif-core/tests/space.rs`: round trips through chunks and map cells for cells spread over the world and below zero; chunk and map-cell borders; the whole world in `i32`; the real data's towns stand in their map cells; moving Yhlgrym's dot one map cell gives the new warning.
