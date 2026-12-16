# Step 70: save and load in Bevy

Pixel Vista 3D roadmap step 70 (milestone S). "Seed, macro state, the
bubble's micro state and edits."

**Done when:** a save reloads to an identical state.

## Design

- **Core (`varif-core/src/save.rs`).** `GameSave { format, world, ground,
  edits }`:
  - `world` is the whole `World`: the macro state, the game seed included.
  - `ground` is the bubble's own state when the party has dropped in: the
    minute it was made at, its middle chunk, the party's cell, where on the
    road the party is, and where the people in it stand. The chunks are not
    saved; `Bubble::restore` generates them again from the seed and the
    ground, which gives the same bytes.
  - `edits` is the fingerprint of the terrain edits the ground stood on
    (`TerrainEdits::digest`), never the edits themselves: spec §10.4 keeps
    edits out of saves. A load on edited ground says so in a note.
  - `GameSave::from_ron` also reads a bare world, as `varif-cli save` and the
    egui window write, with no bubble.
  - `restore` refuses ground built for another seed.
- **Bevy (`varif-bevy/src/game/save.rs`).** F5 writes `save.ron` (in the
  folder the game runs in; git ignores it), F9 reads it back, outside the
  title screen and the editor. A load sends the world as a `LoadWorld` (a new
  world generation), and once the loaded world's ground is built, the level
  system puts the saved bubble back, so the party stands where it stood.
  The HUD note says what happened. The web build has no files, so both keys
  report that they could not.

## Tests (lean)

- Core: drop in on the Yhlgrym to Atzhaim road, walk a few cells, save,
  load: the world and the bubble are identical; a bare world still loads
  (`tests/bubble.rs`).
- Bevy: in the 3D view, save while dropped in, pull out, load: the world and
  the bubble are back (`game/level.rs`).
