# Step 4: new validation rules and `varif check-data`

[[apokruphos-documents-hub]]

Roadmap step 4 of "Implementation roadmap" in the Notion page "Apokruphos: Playable World Space in Bevy (Design)", section 10. The rules are the "New" rows of the Validation rules table in section 9.

## Spec

**Errors** (the loader refuses the data), each a new `DataError`:
- A road of 0 leagues (`NoLeagues`), or an encounter chance over 100 (`BadEncounterChance`).
- Place and site keys use lower-case letters, digits and `-` (`BadPlaceKey`, `BadSiteKey`).
- A travel span walks a road that exists (`NoRoadForLeg`), and its place is the road's destination (`LegNotToPlace`).

**Warnings** (`DataWarning`; the game still loads), from `world_warnings(&World)` and `map_layout_warnings(&World, layout, width, height)`:
- A place no chain of roads reaches from the start (`Unreachable`), unless the place is marked `unconnected: true` (the waiver, a field on `Place`, written only when set).
- A gate that faces a place no road joins to it (`GateFacesNoRoad`).
- A person whose stored post is not where their schedule puts them at the start hour (`PostDiffersFromSchedule`).
- A place the map layout leaves out (`NoMapPosition`) or puts off the map (`OffTheMap`). An unreadable layout is the error `LayoutParse`.

**`varif check-data [--strict] [data folder]`** loads `world/`, `factions.ron`, `people/` and `map_layout.ron` the way the game does, prints errors, warnings and a count, and exits 1 on any error (and on any warning with `--strict`). CI runs it, not strict, after the tests.

## Not in this step

The rule that every site has a placement on its local map with a walkable path from a gate waits for town grids (roadmap step 6).

## Tests

`crates/varif-core/tests/checks.rs` (13): every new error has a case that fails it; each warning has a case that raises it; the waiver silences its warning; the real map layout has every place. `crates/varif-cli/src/check.rs` (5): the real data has no errors; exit codes for plain and strict; a missing world is an error; the report's layout.

## Done when

`cargo test --workspace --locked` passes, `cargo build --workspace` has no warnings, and `check-data` reports no errors on the real data.

## The real data today

0 errors, 5 warnings: Ulugrozt, Vhimyst, Trystzor and Vinniv'pti are not reached by any road from the start (the map's Triadyk coast road joins nothing else), and Atzhaim's south gate faces Falls, which no road joins to Atzhaim. Both are for Casimir to decide.
