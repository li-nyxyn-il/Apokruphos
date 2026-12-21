# Combat balance (track D2)

From the 21 Dec 2026 implementation plan, track D, after D1 (fights that
end).

**Target (PLACEHOLDER):** over 1,000 `sim-fights`, three party brawlers win
40% to 75% against three Brawlers, Raiders, Guards, Beasts, Pack hunters or
Anchors with the same swords. Skittish and Avoider animals still run.

## A bias found first

Brawlers against brawlers should be even, but the side starting on the
left won about two in three, whichever side was the party. When the planner
predicts how an opponent steps back, many cells tie (a diagonal counts as
one cell), and the tie went to the lowest x: everyone was expected to step
back to the left. Data cannot fix that, so `scenarios` in
`combat/tactics.rs` now takes the shortest step among the ties (straight
back), then a keyed draw (`D_RETREAT_BASE`). Brawlers are now even from
either end.

## The numbers (`data/ai/archetypes.ron`, all PLACEHOLDER)

| Archetype | Change |
| --- | --- |
| Raider | `morale_shift` -10 to 0, `break_at` 40 to 30, `flee_below_health` 30 to 20, risk 100 to 70, morale 150 to 100, aggression 60 to 80 |
| Beast | `break_at` 30 to 20 (it still breaks at half health) |
| Pack hunter | `morale_shift` 0 to 10, `break_at` 30 to 20, risk 70 to 80 |
| Anchor | leash 1 to 2 cells, risk 30 to 20 |

A Raider still breaks sooner than a Brawler (30 against 25). An Anchor with
a leash of 1 could not help the one beside it, so the party beat them one
at a time.

## Tests

`tests/combat_sim.rs`: 200 fights against each of the six stay between 30%
and 85% with under 10% unfinished; animals that run still run; an even
fight is won from the left 40% to 60% of the time over 300 fights.
