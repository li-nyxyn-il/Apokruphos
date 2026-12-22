# Ecumene becomes Yhlgori

Track R, step R1 of the 21 Dec 2026 implementation plan. Casimir ruled on
22 Dec that the Ecumene tongue forms after the events of the game, so it is
not a language in it, and that every reference becomes Yhlgori.

**Done when:** no tongue called Ecumene can be chosen, listed or shown, and
saves and replays from before still load.

## What changes

- `Tongue::Ecumene` is gone, from the editor, character creation and
  `gen-npcs` with it.
- A save or replay that names Ecumene reads it as Yhlgori. Someone who had
  both has Yhlgori once.
- Jonnoj and the 42 clergy in `data/people` who spoke Ecumene speak Yhlgori.
  Eleven of them already did, so their list is one shorter.

## Readings

- The Ecumenci, the church, keeps its name.
- The lore notes in `varif-master` keep Ecumene: they cover the manuscript's
  time, when the tongue exists.

## Tests

`crates/varif-core/tests/creation.rs` loads an old save and plays an old
replay. `tests/people_files.rs` checks that no data file names
Ecumene; loading already refuses a tongue listed twice.
