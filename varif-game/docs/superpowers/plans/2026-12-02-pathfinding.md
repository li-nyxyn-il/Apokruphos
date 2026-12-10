# Step 11: pathfinding library

[[apokruphos-documents-hub]]

Roadmap step 11. Depends on nothing. A library in `varif-core`, tested on
synthetic grids. Nothing in the game calls it yet: step 12 adds crossing
data, and the strategic view (steps 16 and 17) gives it real maps.

## Spec

From the design ("Macro pathfinding and water crossings"): cost is travel
time per mode in whole game minutes, integers only. Barriers sit on cell
edges, not in cells, and a crossing opens its edge with extra time. The
planner is HPA\* over blocks of about 32 × 32 cells, with a fixed
tie-break (the lowest cell index) and never floats.

- **Grid.** `NavGrid` is one travel mode's view of a rectangle of map
  cells (`MapCell`, from step 10; one cell is one map pixel):
  - `cost` per cell: the minutes to enter it. `BLOCKED` means impassable.
  - An extra cost per edge between two side-by-side cells. 0 is open,
    `BLOCKED` is a barrier, and anything else is a crossing's extra
    minutes.
  - A step's cost is the cost of the cell entered plus the edge's extra
    cost. Costs can differ by direction.
  - ASSUMPTION: moves are 4-connected (no diagonals), so barriers on edges
    stay simple. Diagonals can come later if routes look too blocky.
- **Per mode.** `mode_grid(base, mode, barriers, crossings)` closes each
  `Barrier` edge for the modes it blocks, then reopens each `CrossingEdge`
  for the modes it allows, with its extra minutes. A ford can be open on
  foot and closed to a caravan.
- **A\*.** `astar(grid, from, to) -> Option<NavPath>`:
  - `NavPath` is the ordered cells plus the total minutes (`u64`).
  - The heuristic is Manhattan distance × the grid's lowest cell cost,
    which is admissible, so the path is optimal.
  - Ties go to the lowest cell index, so the same grid gives the same path
    on every run.
- **HPA\*.** `Hierarchy::new(grid, block, entrances)`:
  - Cuts the grid into blocks. The last row and column of blocks may be
    smaller.
  - Finds entrances on the block borders and stores the cost between each
    pair of entrances inside a block.
  - `path(from, to)` connects the start and goal to their blocks'
    entrances, searches the small graph, then refines each part into
    cells.
  - `Entrances::EveryCell`: every border cell with an open edge into the
    next block is an entrance. Its cost equals plain A\*'s.
  - `Entrances::Sparse`: classic HPA\*. Each run of open border edges gets
    one entrance (two when the run is 6 or longer). Never cheaper than
    A\*, it reaches the same places, and it needs far less memory.
  - ASSUMPTION (`Estimate`): `EveryCell` on the full 2770 × 2316 map needs
    roughly 16 stored costs per cell (about 200 MB), too much for a phone
    browser. Which rule the full map uses is decided when the real maps
    exist.
- `NAV_BLOCK = 32`, from the design.

## Not in this step

Crossing data and state (step 12), belief cost fields from player knowledge,
route preferences, waypoints, caching, the build command and rebuilding one
block when a crossing changes.

## Done when

HPA\* and plain A\* give the same cost on random test grids, and routes are
identical across runs.

## Plan (TDD)

1. Failing tests in `crates/varif-core/tests/nav.rs`: hand-built grids for
   A\*, barriers and crossings, per-mode grids, random grids comparing A\*
   with both HPA\* rules, and repeat runs.
2. `nav.rs`: the grid, the per-mode builder and A\*. Checkpoint: A\* done.
3. `nav/hpa.rs`: blocks, entrances, the abstract search and refinement.
4. `cargo test --workspace --locked`, a warning-free build, `check-data`, PR.
