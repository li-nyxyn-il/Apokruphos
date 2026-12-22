# Tharra's Seal and Mother Wenna's Reading

Track J, step J2 of the 21 Dec 2026 implementation plan. Casimir approved
the hooks on 21 Dec.

**Done when:** both can be played to every ending from a new game, no stage
is a dead end, and no Sthepenhall quest blocks another.

## What changes

- `Action::Pay { copper }`: a dialogue choice charges the party through
  `World::party_pays`, so any coins do and change comes back. A choice the
  party cannot pay for is not offered, as with `TakeItem`. It tells the
  player through a new event, `CoinsPaid`.
- `Condition::CanPay { copper }`: the party's coins are worth that much.
- `Condition::AkstadaUp(sign)`: the sign is one of tonight's four.
- All three are in the editor's builders.
- `data/quests/sthepenhall-tharra-seal.ron`: Tharra asks two things of
  Donold. The player promises both, or finds a better offer in Pell's guest
  book, or refuses. Winning her sets `jhoryll-backs-donold`. Promising her
  terms also sets `jhoryll-promised-terms`. Nothing reads either flag yet.
- `data/quests/sthepenhall-first-augury.ron`: two copper for the four signs
  in the sky, each read the priests' way and hers.

## Readings (PLACEHOLDER)

- Every line and ending in both files is invented, and so are all 21 pairs
  of sign readings. The notes give no meanings for the Akstada.
- Attitude moves by 5 at most per answer.
- One reading per game. The signs are those of the moment they are asked
  about, so a player who pays and comes back after noon hears new ones.
- The coins paid leave the game, as at an inn.

## Tests

`crates/varif-core/tests/sthepenhall_quests.rs` plays both, and its checks
over every quest file now cover four. `tests/dialogue.rs` covers the new
action and conditions.
