# Sthepenhall's residents

Track J, step J1 of the 21 Dec 2026 implementation plan. The design page
"Sthepenhall: townsfolk, sites and layout" (Notion), approved by Casimir on
21 Dec, gives the opening town five people with a week and lines of their own.

**Done when:** all five are in `data/people`, every line on the page is in the
data, nobody is at the market on Seldyn, and `check-data --strict` is clean.

## What changes

- `data/people/`: new `pell`, `haskel`, `ishvael` and `mother-wenna`.
  `tharra-jhoryll` gains lines, a week, and the page's attitude of 45.
- `corin-hall` spends Seldyn at the forum and `nadira-kharvyn` at the dock.
  Both stood at the market all week, and Seldyn is a rest day (canon).
- `data/factions.ron`: the Line of Jhoryll gains a Retainer role, held by
  Haskel. Without it a member with no role reads as a Nivaer, which means
  born to the Line. Haskel is also a guard of Sthepenhall County, for the
  garrison's watch.

## Readings (ASSUMPTION)

- The game has no residence in Sthepenhall. Tharra and Pell sleep at the
  palace, Haskel and Mother Wenna at the gate. The Feast Hall is the palace,
  and Ishvael's barge is the dock.
- On Seldyn Haskel keeps the gate and Mother Wenna stays there too.
- Everyone needs a primary faction. The three the page gives none are
  citizens of Sthepenhall County.
- The page's high line opens on high attitude, not high friendliness.
  Friendliness is held down by how a faction feels, and at the starting 50
  even an attitude of 100 only reaches 70, which is still average.
- Ages, levels and the player's side of each line are invented.

## Tests

`crates/varif-core/tests/sthepenhall.rs`.
