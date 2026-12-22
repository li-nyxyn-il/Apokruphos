# Loading in the CLI, and small data fixes

Track K, step K2 of the 21 Dec 2026 implementation plan, from Casimir's
answers 16, 29 and 36 of 21 Dec, and his answer on the city-temple rites.

**Done when:** `load <file>` brings back what `save <file>` wrote, a forced
encounter in a town names the town once, and the data matches the rulings.

## What changes

- `varif-cli`: `load <file>`. The maps are read again from the data, since no
  save carries them. A missing or broken file changes nothing. It also reads
  a save from the 3D game, without the ground the party stood on.
- The encounter card in the 3D game (`render/hud.rs`, where the words are, not
  `playback.rs`) and the shared event text say "in Atzhaim" when both ends of
  the road are Atzhaim.
- `data/world/places.ron`: Atzhaim has no rite. The rite of consummation isn't
  a separate rite in this period, and the city is burned in Act I. Games saved
  before this keep the old line.
- Vault: Idra is off the towns of Maphlia. It belongs to Veryll, as its own
  note and the game data already say.

## Tests

`varif-cli/src/main.rs`, `varif-core/tests/text.rs` and `render/hud.rs`.
