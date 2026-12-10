# Step 7: town movement

[[apokruphos-documents-hub]]

Roadmap step 7. The party walks across a town's grid, cell by cell, and the
walk spends game time.

## Spec

- **Position.** `World::party_pos: Option<CellPos>`, in sixteenths of a cell.
  A cell `(x, y)` has its centre at `(x * 16, y * 16)`. Set in a place that has
  a grid; `None` on the road and in places without one.
- **Pathfinding.** `TownGrid::path(from, to) -> Option<Vec<(u32, u32)>>`:
  A* over next-door cells that `connects` joins, uniform cost, Manhattan
  heuristic, and a fixed tie-break (lowest f, then h, then row, then column),
  so the same grid always gives the same path. The path holds both ends.
- **Pace.** `WALK_CELLS_PER_MINUTE = 40` (ASSUMPTION: road pace, a league an
  hour, which is 2,400 cells per 60 minutes). A walk of `n` steps takes
  `ceil(n / 40)` minutes.
- **Commands.**
  - `Command::MoveTo { cell }` walks to any reachable cell of the grid.
    Refused with `NoTownGrid`, `OffGrid`, `NotWalkable`, `Unreachable` or
    `AlreadyThere`, changing nothing.
  - `Command::Walk { to }` is a shortcut to the site's cell in a place with a
    grid. In a place without one it stays instant.
- **Time.** Turn-based: the command spends exactly the walk's minutes through
  `World::advance` and the party arrives in the same call. Real time: the
  command returns `Event::WalkStarted` and each `advance(Elapsed)` moves the
  party 40 cells per game minute until it arrives. Waiting, sleeping and other
  spent time move it too.
- **Arrival.** Standing on a site's cell sets `party_site` and emits the
  existing `Event::Walked`. Any other cell emits `Event::ReachedCell`. While
  walking, `party_site` is `None`.
- **Interaction range.** In a place with a grid, an NPC is nearby when the
  cell of the site they stand at is within 2 cells of the party's cell
  (Chebyshev). Followers are always nearby. Places without grids keep the
  same-site rule.
- **Lifecycle.** The position is set at the starting site when the world is
  built, at the gate on arrival, and cleared (with any walk) on departure.
  New `World` fields default for old saves; a save with no position uses the
  party's site cell.

## Done when

The same seed and commands give the same positions, and walking spends game
time.

## Plan (TDD)

1. Failing tests in `crates/varif-core/tests/movement.rs`.
2. `CellPos`, `TownWalk`, the pace constant and `TownGrid::path` in `town.rs`.
3. World fields, `MoveTo`, the new `Walk`, movement in `advance`, the new
   events and errors in `command.rs`; position set in `data.rs`, `sandbox.rs`
   and on arrival and departure.
4. Range-based `nearby_npcs`.
5. Fix front-end matches and any existing tests whose walks now take a minute.
6. `cargo test --workspace --locked`, a warning-free build, `check-data`, PR.
