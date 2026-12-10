# Step 6: town grids

[[apokruphos-documents-hub]]

Roadmap step 6 of "Implementation roadmap" in the Notion page "Apokruphos: Playable World Space in Bevy (Design)", section 10. Section 7, "Inside a place": each place with sites gets a `TownGrid`, the rule layers of its local map plus a world-space origin; art layers stay in view data.

## Spec

- `TownGrid { place, origin, height, walkable, ramp, sites }`. Each layer is rows of characters, one per cell, so files diff well: height `0`-`7` (steps of about a metre, the stamp range), walkable `.`/`#`, ramp `r`/`.`. `sites` maps each site key to its cell `(column, row)`. `origin` places cell (0, 0) in the one world frame.
- Two next-door cells (sharing an edge) join when both are walkable and differ by at most one step, or when either is a ramp. A larger step is a cliff. `TownGrid::connects` and `reachable_from` implement it; step 7's pathfinding uses the same rule.
- `data/world/towns.ron` is the seventh joined part of the world folder; `world_text!` takes seven arguments. `WorldFile.towns` defaults to empty.
- Loading checks each grid and puts it on its place (`Place.grid`, saved with the world, written only when set). Errors: a grid for an unknown place, two grids for one place, a grid for a place with no sites, layers that are not one rectangle, an unknown character, a site with no cell, a cell for a site the place lacks, a site off the grid, a site on a blocked cell, and a site no walk from a gate reaches.
- Placeholder grids for Sthepenhall (18 x 10) and Yhlgrym (20 x 12), marked PLACEHOLDER and ASSUMPTION in the file: made-up layouts with a slope, a terrace, a cliff with stairs and a block of houses, so the rules have something to bite on. Origins are the map position times about 745 cells a pixel.

## Not in this step

Moving anyone on a grid (step 7). A place with sites and no grid is allowed (Atzhaim and the others); a warning for it can come with the painter (step 24). A grid written inline on a place in `places.ron` is not checked; grids belong in `towns.ron`.

## Tests (`crates/varif-core/tests/towns.rs`, 13)

The placeholders load onto their places with every site on a walkable cell; the step-of-one, cliff and ramp rule; a blocked cell joins nothing; and one refusal for each error above, including a cliff around a site that a ramp then opens.

## Done when

`cargo test --workspace --locked` passes, `cargo build --workspace` has no warnings, and `check-data` reports no errors.
