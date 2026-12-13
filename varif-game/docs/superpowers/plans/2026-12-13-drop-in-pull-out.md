# Step 34: dropping in and pulling out

[[apokruphos-documents-hub]]

C2 roadmap step 34 (Bevy world page, section 10, Phase I). It depends on steps 30 (roads in chunks) and 31 (town stamps). It follows 5b, *Shifting the frame of reference*: the macro state stays the truth, and the micro level is built from it on demand. The 10 Dec answer for steps 34 and 35 holds: fatigue and encounter rolls use today's numbers and today's daily road roll.

**Done when:** at random moments on Yhlgrym → Atzhaim, dropping in and pulling out never changes `walked`, the time or the encounter rolls. Dropping in twice at the same moment gives the same scene.

## Plan

1. **The generated world: `varif_core::bubble::WorldGen`.** One seed's maps, road lines and town stamps (and props, with a scatter table), built from the world file. `WorldGen::chunk` builds any chunk the way steps 30 to 33 lay it. For a game, the seed is the world's `game_seed`; dropping in with ground of another seed is refused.
2. **Tracks.** `RoadTrack` measures a road's line along its length, in half cells (as the road raster counts), integers only: each piece is as long as the whole-number square root of its squared length. `cell_at(s)` is the cell holding the point `s` along the line; the point lies on the line, so the cell is always one of the road's cells. `along_of(cell, near)` is how far along the line the point nearest the cell's centre is, searching only within `TRACK_WINDOW` (the bubble's width) of `near`, so a far bend of the same road that passes close is never taken.
3. **Dropping in: `Bubble::drop_in(&World, &WorldGen)`.**
   - On a road, the party stands `walked / length` of the way along the line from the end it set out from (the journey may run against the line's direction).
   - In a town with a grid, on its own cell of the grid, at the grid's origin.
   - At a place with no grid, at the end of the first shaped road that meets it.
   - The bubble is the 3 × 3 chunks around the party's chunk, and the people standing in them: on a shaped road where `npc_position_at` puts them, in a town on their grid cell (`npc_cell`).
   - The world is not changed.
4. **Pulling out: `Bubble::pull_out(&mut World, &WorldGen)`.** On a road, the party's cell maps back to `walked` by its nearest point on the line: that share of the line times the road's length, rounded to the nearest walk-minute and held short of the road's end. Nothing else changes: the clock, fatigue and the day of the last encounter roll carry over as they are. If the party has left the road it dropped in on, pulling out is refused (`Stale`) and changes nothing.
5. **No command yet.** Dropping in reads the world and pulling out only sets `walked`, so neither is a `Command` or goes in the replay log. Step 35 adds walking in the bubble, which spends time through the core.
6. **wasm.** `bubble` joins the wasm32 CI job.

## Guesses (`ASSUMPTION`)

- The bubble is 3 × 3 chunks (96 × 96 cells) around the party.
- A place with no town grid stands at the end of its first shaped road. Such places have no ground of their own until they get a grid.
- People in a town are placed only when the town has a grid; people at a place with none, and on roads with no shape, are left out of the bubble.
- Pulling out holds `walked` at least one walk-minute short of the road's end, so it never arrives by itself; arriving is step 35's.

## Why the round trip is exact

A walk-minute is 40 cells of road (2,400 cells a league), about 80 half cells along the line. Dropping in puts the party on the cell holding the exact point; that cell's centre is less than a cell from the point, so its nearest point on the line is within about 1.5 half cells of where it started. Rounding back to the nearest walk-minute gives the same `walked` as long as the line is more than a few half cells a walk-minute, which `check-data`'s 25% length check already keeps for every shaped road.

## Tests

`crates/varif-core/tests/bubble.rs` (9): 300 random moments on the five directions of the three slice roads drop in and pull out with the world exactly as it was; on Yhlgrym → Atzhaim the party stands on a road cell in the middle chunk of a 3 × 3 bubble; one walk-minute from either end is near that end's gate, and halfway is the same cell either way; dropping in twice (props included) gives equal bubbles; in Yhlgrym the party stands on its grid cell; two parties walk Yhlgrym → Atzhaim with the same orders, one dropping in and pulling out before every order, and get the same results, encounters and end state; an NPC scheduled on the road stands on the party's cell when the party is at the same distance; a road with no shape and ground of another seed are refused; pulling out after leaving the road is refused and changes nothing.
