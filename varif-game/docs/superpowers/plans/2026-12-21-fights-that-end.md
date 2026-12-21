# Fights that end (track D1)

From the 21 Dec 2026 implementation plan, track D: in `sim-fights`, about a
third of fights against Guards and Anchors were still going at the
200-round cap.

**Done when:** under 5% unfinished for every archetype over 1,000 fights,
without lowering the cap.

## Why they stalled

Replaying unfinished seeds (Guard 2 and 7, Anchor 3) showed the attackers
at fault, not the guards:

1. **Close, back off, repeat.** The aggression term paid for ground gained
   on a target and charged nothing for ground given up. A fighter walked up
   to a guard (paid), found itself in reach, and backed off (free) before
   striking. That loop earned points for ever.
2. **Nobody presses.** A lone attacker facing two who will not leave their
   posts is right not to go in, and they are right not to come out. Nothing
   in the fight ever changed, so neither did the plans.

## What changes

- `combat/tactics.rs`: a break-off pays the aggression weight for each cell
  it gives up to the nearest opponent, scaled by its own health band, so a
  badly hurt fighter still backs off freely.
- `combat/planner.rs`: `AiMemory.quiet` counts rounds in a row with nobody
  hurt (saved, 0 when missing). Past `QUIET_ROUNDS` (5, PLACEHOLDER) every
  fighter without a leash loses `SHOCK_QUIET` (-5, PLACEHOLDER) morale a
  round, until it breaks and leaves. Fighters holding a post lose nothing.

Together these bound a fight: either somebody is hurt, or somebody free to
leave loses heart. In a real fight this also means that foes the party
hides from give up in time.

## Tests

- `tactics.rs`: a fresh fighter beside a guard does not back off; the
  existing test that a hurt one does still holds.
- `planner.rs`: the quiet count costs the attacker and not the guard, and a
  hit resets it.
- `combat_sim.rs`: at most 2 of 40 fights against Guards and Anchors are
  unfinished.
