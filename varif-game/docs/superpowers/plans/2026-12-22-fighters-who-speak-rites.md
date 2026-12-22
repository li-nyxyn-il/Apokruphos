# Fighters who speak rites

Track P, step P4 of the 21 Dec 2026 implementation plan. The design is "Rites
and Wards (Design)" in Notion, approved by Casimir on 21 Dec.

**Done when:** a fighter the planner plays, who knows the litany, speaks it at
good odds and finishes what they began. The player's companions still do only
what the player orders.

## What changes

- `plan_rite` in `combat/planner/plan.rs` runs before stalking and scoring. A
  broken fighter still runs, and a bound spirit still turns on its speaker.
- It picks the spirit this fighter holds, whatever the odds are now. Otherwise
  the nearest spirit that would answer, at `RITE_ODDS_TO_TRY` or better, that no
  one else on the side has chosen this round.
- Both halves go in the plan, after a move into reach if one is needed.
- A leashed fighter speaks only from where they stand.
- `ReasonTag::Rite` marks the plan.

A rule rather than a scored candidate: the scores are in expected damage, and a
rite does none.

## Numbers (PLACEHOLDER)

`RITE_ODDS_TO_TRY` is 80, from the design.

## Tests

`crates/varif-core/tests/rites.rs`, under "choosing a rite".
