# Step 51: fights on real ground

Pixel Vista 3D roadmap step 51 ("Core: fights on real ground"), spec §5.6.

**Done when:** every combat golden passes unchanged, and a ledge test refuses
a step across a wall.

## What changes

`varif-core/src/combat/grid.rs`:

- `FightGrid` gains two fields:
  - `walls: BTreeSet<(Cell, Cell)>`: edges between next-door cells that
    cannot be stepped across, each pair keyed lower cell first (`wall_key`).
  - `origin: Option<WorldCell>`: the world cell under grid cell `(0, 0)`.
  Both are `serde(default)` and skipped when empty, so saved fights and
  goldens read and write exactly as before. `open()` leaves them empty.
- `FightGrid::from_ground(origin, width, height, &[Chunk])` reads the
  generated chunks:
  - a cell nobody can stand on (`!cell_walkable`: blocked, or water that is
    not a road or bridge) is blocked;
  - two orthogonal walkable neighbours that do not join (`!cells_join`: more
    than a step apart and neither is stairs) get a wall;
  - every walkable cell on the rectangle's edge is an exit;
  - a cell whose chunk is missing is blocked (assumption: callers pass every
    chunk the rectangle touches).
- `walled(a, b)` and `world_cell(cell)` helpers.
- `steps_from` refuses an orthogonal step across a wall, and a diagonal
  whose corner has any of its four edges walled (the same rule as a blocked
  corner). With no walls this is the old code path exactly.

`varif-core/src/chunk.rs`: a test-only `Chunk::from_layers` to build exact
ground.

## Tests

- Unit (grid.rs): ledge refuses a crossing; a one-step rise and stairs are
  no wall; diagonals don't cut a walled corner (each of the four edges);
  water and blocked cells are blocked, a bridge is not; a fight across four
  chunks from a negative origin; missing chunk is blocked; exits are the
  walkable edge; an open field's RON has no new fields, old RON still reads,
  and a ground fight round-trips.
- Integration (`tests/fight_ground.rs`): fights at the three slice-route
  towns and on a steep test slope, checked cell by cell against the chunks
  (walls exactly where cells don't join), and every path from one cell
  checked to cross no wall; the same ground gives the same fight.
- All existing combat goldens pass unchanged.

## Not in this step

Nothing starts a fight on real ground yet: the world's fights still use
`open_field()`. Wiring an encounter to `from_ground`, and the 3D fight view
on it, come with later steps (52 onward).
