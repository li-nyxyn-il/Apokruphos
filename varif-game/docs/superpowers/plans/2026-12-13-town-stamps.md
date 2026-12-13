# Step 31: town stamps on the ground

[[apokruphos-documents-hub]]

C2 roadmap step 31 (Bevy world page, section 10, Phase H). It depends on steps 29 (chunk ground) and 30 (road cells). It follows 5b, *Generating one chunk*, step 4, and the 7 Dec answers on town height: drop the 0 to 7 cap; a stamp is terraced (the default) or draped; rerun the gate check on the generated ground.

**Done when:** Sthepenhall and Yhlgrym stamp into the generated world with every site reaching a gate and a gate reaching the road. A draped test stamp on a slope keeps its relative heights.

## Plan

1. **No cap: `varif_core::town`.** `TownGrid::height_at` gives an `i16`. A height row of digits reads as before, one digit a cell (now 0 to 9); a row with spaces reads one whole number a cell, any `i16` (`"0 12 -3"`). `write_height_row` writes digits when every height is 0 to 9. Today's `towns.ron` loads unchanged. `MAX_TOWN_HEIGHT` stays only as the editor brush's top (step 39 widens it). The town view clamps to 0 to 255 until step 37 draws the generated world.
2. **Modes.** `TownGrid.stamp` is `Terraced` (default, not written) or `Draped`.
3. **Stamps: `varif_core::stamp`.** `Stamps::of(seed, file, maps)` places every grid. Terraced: a flat base at the median generated height under the footprint; each cell stands its height above it. An apron `APRON` = 8 cells wide grades back: a cell `d` out stands at most `APRON + 1 - d` steps from the ground, so it falls a step a cell; a drop the apron cannot take is a retaining wall (a cliff) at the footprint's edge. Draped: each cell stands its height above the ground under it; the apron is the ground.
4. **Chunks.** `generate_chunk_stamped` builds the ground with the stamped heights (ramps and cliffs follow them), marks footprint cells `STAMP`, blocked ones `BLOCKED`, ramp cells `STAIRS`, and dry; then lays the roads, leaving out footprints. Away from stamps a chunk is byte-identical to step 30's.
5. **Roads leave gates straight.** `RoadLine::of` adds a point `GATE_EXIT` = 9 cells straight out from the gate (away from the grid side it stands on), so a road never cuts back across its town. The falls road used to run in through Yhlgrym's west wall to its North Gate.
6. **Gate check on the ground.** `stamp_problems(seed, file, maps)`: every site reached from a gate inside the footprint and apron, each road gate reaching a road cell outside the town, and no road line through a town except at its own gate. `check-data` runs it on seeds 0, 1 and 192.
7. **Pinning.** Two road chunks' digests move (the ones holding the gates, from the exit leg); the canyon chunk does not. Four stamped chunks are pinned. `stamps` joins the wasm32 CI job.

## Guesses (`ASSUMPTION`)

- Base = median ground height under the footprint.
- Apron 8 cells; exit leg 9 cells.
- Height rows with spaces for heights outside 0 to 9.
- Check seeds 0, 1 and 192.

## Tests

`crates/varif-core/tests/stamps.rs` (13) and `towns.rs` (new height forms, the stamp setting round trip), plus `chunk_golden.rs`.
