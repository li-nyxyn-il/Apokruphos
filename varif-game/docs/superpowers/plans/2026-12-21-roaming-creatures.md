# Roaming creatures in the bubble

Track B, PR B1 of the implementation plan of 21 Dec 2026 (Notion). Spec:
Fauna design page, 6.4 to 6.6 and 8.2, milestone Mob3.

**Done when:** animals of the ground's biome stand and wander in the bubble
around the party, the same ones for the same seed and day, and a save puts
each back where it stood. Nothing notices the party yet (B2) and nothing
draws them yet (B3).

## What changes

New `varif-core/src/roam.rs`:

- `MobInstance { uid, def, cell, home, state }` and `MobState`.
- `spawn_chunk(seed, day, chunk, table, hour)`: a chunk's group for the day,
  or none, from its own domain `DOMAIN_ROAM`. Species by the biome's
  `EncounterTable`, size by the species' `group`. Members stand on joined-up
  clear ground, off the road; a chunk with town ground holds none.
- `Bubble::advance_mobs(quarters)`: time in steps of one road cell's walk
  (1.5 s). Resting, feeding, wandering, and turning home when they stray.

`bubble.rs`: the bubble holds `mobs` and their clock. Dropping in and
walking into new chunks fills them; creatures leave with their chunk; each
step of the party gives them its time. A jump of more than an hour draws
them afresh.

`save.rs`: `GroundSave.mobs` and `mob_quarters`, both empty in old saves.

## Differences from the plan

- `advance_mobs` takes only the time: the bubble already holds its chunks
  and seed, and wandering doesn't depend on the hour.
- `Bubble::restore` takes the `GroundSave`, since its list of arguments grew.
- The clearance and cap apply to whole groups, so a herd is never cut.

## Placeholders

16 creatures at most and 30 cells of clearance (the plan's numbers), a 5%
chance of a group per chunk, group spacing, how often a creature decides, its
shares of rest, feeding and wandering, its home range, and the hour of
catch-up.

## Tests

`tests/roam.rs`, also run on wasm32: the same seed and day give the same
creatures (pinned); none stands on water, a cliff, a blocked cell or town
ground; clearance and cap hold; time cut any way ends the same; creatures
come and go with chunks and leave the world as it would be without them; a
save keeps each in place, and an older save loads with none.
