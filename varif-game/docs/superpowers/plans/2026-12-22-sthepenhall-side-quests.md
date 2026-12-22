# Sthepenhall's first two quests

Track J, step J3 of the 21 Dec 2026 implementation plan. Casimir approved
the hooks on 21 Dec: River Market Manifests and Salt from the Mouth. They are
the first quests the game ships.

**Done when:** both can be played to every ending from a new game, no stage is
a dead end, and neither blocks the other.

## What changes

- `data/quests/sthepenhall-barge-manifests.ron`: Haskel's page lists eleven
  men and no seller's seal. The player has him hold the barge, goes to
  Tharra, says nothing, or waits too long.
- `data/quests/sthepenhall-salt-suspicion.ron`: the town blames Ishvael's
  salt for black bread. Pell or Mother Wenna can answer the talk; the player
  can also feed it, or leave it alone.
- Both run unseen from the start, as `docs/quests/example-gate-word.ron`
  does, and show in the journal once taken up.
- Someone with only flat lines now offers quest topics after any answer.
  Before, asking one ordinary question hid them until the talk was reopened.
  Coming back from a quest's lines leads to the blank start, so the last
  ordinary answer is not said twice.

## Readings (PLACEHOLDER)

- Every line and ending in both files is invented.
- Attitude moves by 5 at most per answer.
- The barge leaves 5 days after the player notices the page. Someone who
  should hear news of a choice hears it for 10 days, then the quest closes.
- An action can only move the attitude of the person being talked to, so
  Haskel and Ishvael react at the next talk, not at once.

## Tests

`crates/varif-core/tests/sthepenhall_quests.rs` tries every answer from a new
game. The checks run over every file in `data/quests`.
