# A farewell for every generated person

The second half of step K3 of the 21 Dec 2026 implementation plan (NPC-08,
decided by Casimir on 21 Dec 2026). It uses `Bucket::Farewell` from step K1.

**Done when:** everyone the generator makes has a farewell of their own.

## What changes

- `varif-gen`: a `Farewell` line kind. Each person gets one, from the farewells
  that suit them. Its draw comes after all the others, so a seed still gives
  the same people, names, greetings, topics and sites as before.
- `data/gen/npcs.ron`: three farewells, all PLACEHOLDER: one for everyone, one
  for Line members and one for commoners.
- `check-data` reports a data file in which someone could go without one: no
  farewell for everyone, a blank reply, or the kind and bucket not matching.

## Tests

- Everyone in a batch of 30 from each region has exactly one farewell, even
  with no topics.
- Each way the data file can break it is reported.
