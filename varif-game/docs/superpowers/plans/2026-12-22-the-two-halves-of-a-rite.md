# The two halves of a rite

Track P, step P3 of the 21 Dec 2026 implementation plan. The design is "Rites
and Wards (Design)" in Notion, approved by Casimir on 21 Dec.

**Done when:** a rite no longer takes health. The naming binds a spirit, the
reversal by the same speaker banishes it, and a daemon answers only to a Kraiark
once its body is failing.

## What changes

- `Combatant.bound` says who holds a spirit and for how many rounds, this one
  included. Fights saved before it load with nobody held.
- `RITE_DAMAGE` is gone. `strike` works out which half was spoken: the reversal
  if this speaker already holds the spirit, else the naming. The results land
  with the blows of the same sub-step (`land_rites`).
- The binding ends with the next round, or when the speaker is no longer on
  their feet: down, fled or yielded.
- A bound spirit drops an order to run, does not leave if it reaches an exit,
  and turns its strikes on the speaker. The planner plans it that way.
- `Combatant::rite_unmoved` says why the right words would do nothing: a daemon
  needs a Kraiark, or its body is too strong, or another speaker holds the
  spirit. The odds are still rolled, so a mistake there still haunts.
- Events: `RiteResolved` has `half` in place of `damage`; `Bound`, `Unbound`
  and `RiteUnmoved` are new.
- The fight log speaks the words, and the fight screen says which half a tap
  adds and shows a held spirit in violet.

## Numbers (PLACEHOLDER)

`SHOCK_RITE` is -25, the -20 and -5 a correct rite took off a spirit's morale
before. `BOUND_ROUNDS` (2) and the quarter are the design's.

## Tests

`crates/varif-core/tests/rites.rs`, with changes to `spirits_and_mounts.rs`,
`haunting.rs` and the fight screen's `tests.rs`.
