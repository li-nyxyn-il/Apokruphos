# Step 35: walking the road

[[apokruphos-documents-hub]]

C2 roadmap step 35 (Bevy world page, section 10, Phase I). It depends on step 34 (dropping in and pulling out). It follows the 10 Dec answers: fatigue and encounter rolls use today's numbers and today's daily road roll, and `Travel` starts only from a gate or a road cell, walking the party to the right gate first. The slice is on foot only (7 Dec).

**Done when:** walking Yhlgrym → Atzhaim cell by cell and fast-travelling it give the same hours, fatigue and encounter rolls for the same seed (the C2 test).

## Plan

1. **`Command::WalkRoad { to, walked }`.** Walk the road toward `to` until the party has walked `walked` of it. It shares everything with `Travel` (setting out, fatigue by the minute, the daily encounter roll, arriving): `Travel` now runs on the same helpers (`journey_toward`, `set_out`, `go_along`), unchanged in what it does. The time is the road time for the distance covered, so many short walks add up to exactly the minutes of one fast-travel order. Toward the place the journey set out from, it turns the party around. Reaching the road's length arrives. Refused off foot (`NotOnFoot`) and for a `walked` behind the party or past the end (`NotAlongRoad`).
2. **The gate rule.** Setting out from a town with a grid, by `Travel` or `WalkRoad`, first walks the party in game time to the gate that faces the road (`Walked` comes before `Departed`). The walk is on top of the travel order's time (`ASSUMPTION`).
3. **`Bubble::step(world, gen, cell)`.** One step to a next-door cell the town height rule allows: a road cell or the gate at either end. The step's place on the road's line is turned into a walk-minute (as step 34's pull-out does); a step that reaches a new walk-minute sends `WalkRoad`, a step back turns around, and a step onto the far gate arrives, putting the party in the town by that gate, as fast travel does. Most steps stay within a walk-minute (40 cells) and send nothing. If the world refuses, the party does not move.
4. **Setting out in the bubble.** From a town, a step from the gate onto its road sets out on that road. Where two roads leave by the same gate along the same cells (Yhlgrym's one gate serves both the falls and Atzhaim), the step is refused with `WhichRoad`, and `Bubble::set_out(world, gen, toward)` sets out on the chosen road, walking to its gate first. Inside a town the party walks the grid with `MoveTo`, as now (`InTown`).
5. **The bubble follows.** When the party steps into another chunk, that chunk becomes the middle; chunks still in reach are kept and the new ones generated, so every chunk equals the ground's own. The people are placed again whenever the clock or the bubble moves.
6. **Fast travel from any road cell** is the existing `Travel`, from the `walked` the walk has reached.

## Guesses (`ASSUMPTION`)

- The walk to the gate before setting out is on top of the travel order's time, not taken from it.
- Time is spent a walk-minute at a time, on the step that reaches it; steps inside a walk-minute are free. A party pacing back and forth inside one walk-minute spends nothing.
- Turning around at the very start of the road and stepping back through the gate costs no time.
- Walking the road in the bubble is on foot only; on horseback or by caravan the party fast-travels.

## Tests

`crates/varif-core/tests/road_walk.rs` (7): the C2 test (two parties on the same seed, one walking Yhlgrym → Atzhaim cell by cell along the whole road, the other fast-travelling, both camping after every 8 hours and settling fights the same way, arrive at the same minute with the same fatigue and the same encounters); walking Yhlgrym → the falls spends exactly the road's minutes and the bubble keeps the party in its middle chunk with the ground's own chunks; turning back to the gate returns to Yhlgrym by the same gate, spending the way back; fast travel from a road cell goes on from where the walk stopped; `Travel` from Yhlgrym's market walks to the gate first; refused steps (two cells away, off the road, on horseback) change nothing; inside a town only a gate leads onto the road.
