# What roaming creatures make of the party

Track B, PR B2 of the implementation plan of 21 Dec 2026 (Notion). Spec:
Fauna design page, 6.5 and 6.6.

**Done when:** creatures notice the party and answer by their temperament;
one that reaches the party opens one fight with its whole group; the party
can hunt a group it sees; a beaten group stays gone for `CLEARED_DAYS`.

## What changes

- `roam.rs`: `NOTICE_DAY` 30 cells, `NOTICE_NIGHT` 15. Skittish and passive
  creatures watch, then run from two thirds of that. Hunting ones stalk to 8
  cells and attack. Territorial ones attack while the party is within 24
  cells of the middle of their home chunk, and otherwise watch. Bound ones
  stay put. Hunters and territorial beasts run from a camp. Nothing minds a
  party standing on town ground.
- Attackers follow the shortest way over ground a creature can walk, worked
  out once from the party's cell, so cliffs and water stop them.
- `advance_mobs` returns a `MobContact` when an attacker stands next to the
  party. `Bubble::step` and the new `Bubble::pass_time` turn it into
  `MeetMobs`. A step on which the road's own encounter stopped the party
  gives the creatures no time, so both can't fire at once.
- `Bubble::hunt(world, uid)` sends `Hunt`, which gains an optional `count`
  so the fight has the group that was seen.
- `ActiveFight.roamed_from` remembers the group's chunk. If the party wins,
  `World.cleared` records the day, and the chunk holds nothing until
  `CLEARED_DAYS` later. Both are absent in old saves.
- Bevy: the seconds the real-time clock moves reach the creatures.

## Differences from the plan

- A lost fight clears nothing: the group leaves the bubble for now.
- No species is `Bound` yet, so that branch has no test of its own.
- Bears keep away from a camp too. Fauna only says a bear "may not".

## Placeholders

`CLEARED_DAYS` is settled at 100 (FAU-03). Still open: both notice distances, two
thirds to flee, 8 cells to strike, 24 cells of territory, 30 cells of hunting
sight, and running speeds from `combat_speed` (1.5, 2 or 2.5 cells a step).

## Tests

Unit tests in `roam.rs` for each temperament in use, camp, town, night and
cliffs. `tests/roam.rs`: one fight per attack, clearing and refilling, no
road encounter and attack on one step, hunting, and attacks while the party
stands still.
