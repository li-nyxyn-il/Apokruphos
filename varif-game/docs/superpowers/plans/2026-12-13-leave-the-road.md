# Step 36: leaving the road

[[apokruphos-documents-hub]]

C2 roadmap step 36 (Bevy world page, section 10, Phase I). It depends on step 35 (walking the road) and step 11 (`nav`, A\* and HPA\*). It follows 5b, *Off-road travel* (decided 1 Dec: off-road travel is allowed at every level; on foot the road is 1 league an hour, open ground 2/3, forest, hills and marsh 1/2), the 1 Dec decision that a macro cell is one map pixel, and the 10 Dec answers: the macro planner uses `Sparse` entrances, and off-road encounters use a placeholder chance of 15 until Fauna's Mob1 tables. Casimir chose this step before step 37 on 13 Dec.

**Done when:** walking off the road and back costs the same time in the bubble as the macro route for the same path. An off-road fast-travel route is the same on every run.

## Plan

1. **One cost model: `varif_core::offroad`.** Costs are quarter-seconds (240 to a game minute), so one cell's step is a whole number on foot: 6 on a road (40 cells a minute, as in towns), 9 on open ground, 12 on rough.
2. **The macro field: `MacroField`.** One entry per map cell the maps cover. A map cell a road's line runs through is road. Otherwise it takes its biome's terrain (`biome_terrain`), made rough where the height map climbs half a step a cell or more to a neighbouring map cell, and blocked where it climbs a whole step a cell or more, or where there is no biome (sea, unpainted). A map cell costs crossing it straight: 744 steps at its pace. The field feeds `nav`'s grid and an HPA\* hierarchy with `Sparse` entrances. `WorldGen::field()` builds it the first time it is asked for.
3. **Steps off the road in the bubble.** A step costs the pace of the cell it enters: the road's on a road cell, otherwise its map cell's from the field. So a path in the bubble costs what the field charges for it, and a straight walk across a map cell costs exactly its macro cost. The ground's ramps and cliffs decide only where a person can step.
4. **The party off the road: `World::off_road`.** `Command::StepOffRoad { cell, quarters, terrain }` moves the party to a world cell and spends the time as the quarters add up to whole minutes (fatigue by the minute at that terrain, the daily encounter roll at the off-road chance). From a road, the journey waits in `OffRoad::left`. `Command::ReturnToRoad { walked }` takes it up again, anywhere along that road. Saves keep `off_road`; old saves load with none.
5. **In the bubble.** On a road, a step onto a cell that is neither road nor town steps off. Off the road, a step onto a cell of the road the party left goes back to it, at the walk-minute of that cell's nearest point on the line. Towns are entered only by their gates, and other roads not from open country yet. Dropping in off the road puts the party on its world cell.
6. **Fast travel to any world point.** `MacroField::route(from, to)` plans over the field by HPA\*. `travel_route` walks it a map cell at a time with `StepOffRoad`, to each map cell's centre and the last to the target itself, until the order's time is up or an encounter stops it.

## Guesses (`ASSUMPTION`)

- Which biomes are open ground: Shentzlia, Maphlia piedmont, Ptormyk valley, Koloudian desert and Aphlora lowlands. All the others are rough.
- The slope rule: rough where the ground climbs at least half a step a cell between map cells, blocked from a whole step a cell. In the bubble, slope only limits where a person can step.
- A map cell the road runs through costs road pace all the way across.
- Off the road, the daily encounter roll uses a chance of 15 and is reported as an encounter on the road the party left, until Fauna's biome tables. It is the same one roll a day as on the road.
- Off the road, camping, waiting, `Travel` and `WalkRoad` are refused until the party is back on the road.
- Under a minute of walking left over when the party rejoins the road is dropped.
- From open country the party can rejoin only the road it left, and cannot enter a town except by its gate.

## Tests

`crates/varif-core/tests/offroad.rs` (7): every map cell of the field costs a straight crossing at its pace, roads are road, and the paces are 6, 9 and 12; an off-road route is the same from two separately built fields, joins its ends cell by cell, and costs the sum of its cells; walking 40 cells off the road and back in the bubble spends exactly the field's charge for that path, and the journey comes back with the same `walked`; off the road the party drops in on its cell and a save keeps it; off the road `Travel`, camping and waiting are refused and stepping on horseback is refused; a month off the road rolls at most one encounter a day, the same on every run; fast travel follows a planned route to the target in its time, and a one-hour order stops within one map cell of its hour.
