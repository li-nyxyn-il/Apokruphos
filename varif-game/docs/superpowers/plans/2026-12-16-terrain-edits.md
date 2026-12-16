# Step 67: terrain edits

Pixel Vista 3D roadmap step 67 ("Core: terrain edits"), spec §10.2 to
§10.4 and decision D10. Code-only (Casimir's code-only order, 15 Dec).

**Done when:** the goldens gain an edits fixture, and with no edits every
chunk is unchanged.

## Design

- **Files.** One file per edited chunk at
  `data/world/edits/heights/<cx>_<cy>.ron`, in the spec's format:
  `(format: 1, chunk: (cx, cy), base: "sha256:…", cells: [(x, y, dh)],
  biome: [(x, y, biome)])`. `base` is optional and informational. Both lists
  are sparse and sorted by `(y, x)`, one entry a cell; `dh` is never 0; a
  biome is named by its key in `biome_table.ron`, never by index. A file
  with no edits is refused (delete it instead), and the file name must be
  the chunk it names.
- **Core (`edits.rs`).** `TerrainEdits` (a `BTreeMap` of chunk to
  `ChunkEdits`), read from `(stem, text)` pairs or a folder, with lookups
  by world cell. `ChunkEdits::to_text` writes a file the reader takes back,
  for sculpt mode (step 68). `height_base` is `sha256:` and the hex digest
  of the height PNG, with a small whole-number SHA-256 so the core takes no
  new dependency.
- **Generation.** `WorldMaps` gains `edits` (empty by default;
  `WorldMaps::with_edits`). The order is the spec's: painted height + macro
  relief + local relief + the cell's `dh`, then rounded. Ramps and cliffs
  are worked out after, so they follow the edits, in the edited chunk and
  in the cells of the chunk next door that face it. `is_water` adds the
  edit too, so an edit can raise a shore or sink a cell. A painted biome
  replaces the generated one. `ground_height_coarse` adds the edit at every
  level, so near and far ground still agree.
- **Stamps and roads** stand on the edited ground as they do on the
  generated ground; a stamp still replaces the ground under its footprint.
- **Loading.** `check-data` reads `world/edits/heights`, reports a bad file
  as an error and a `base` that is not today's `height.png` as a warning,
  and runs the stamp gate check on the edited ground. The Bevy game builds
  the folder in through the core's `bundled` feature (`bundled::EDITS`), so
  the 3D view and the walking bubble stand on the same edited ground.
- **Never in a save.** Edits are world data, like the maps.

## Tests

- `tests/edits.rs`: no edits change nothing; an edit moves only its own
  cell by whole steps; flags follow (a raised cell is a cliff all round); an
  edit on a chunk edge gives the next chunk a cliff but keeps its heights;
  an edit moves the shore; a painted biome wins; far ground carries the
  edit; a file reads back from its own text; bad files are refused with the
  reason (wrong name, empty, outside the chunk, dh 0, unsorted, repeated,
  unknown biome, unknown field, wrong format); a chunk cannot be edited
  twice; clearing a chunk removes it; SHA-256 test vectors; negative chunks.
- `tests/chunk_golden.rs`: the edits fixture
  (`tests/fixtures/edits/25981_30306.ron`, Sthepenhall's chunk) pins the
  edited chunk and its west neighbour; the existing pins are unchanged, and
  chunks past the edits are unchanged. `tests/edits.rs` joins the wasm32
  determinism run.

## Left for later

- Sculpt mode (step 68) writes these files, with bake and clear region.
- No edits are in `data/world` yet, so the game is unchanged.
