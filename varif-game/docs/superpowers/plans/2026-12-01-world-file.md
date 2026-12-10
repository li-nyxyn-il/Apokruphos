# Step 1: a public WorldFile

[[apokruphos-documents-hub]]

Roadmap step 1 of "Implementation roadmap" in the Notion page "Apokruphos: Playable World Space in Bevy (Design)", section 10.

## Goal

The world data file (`first_leg.ron`) gets the same public shape the people and factions files already have, so the editor (and the split of `first_leg.ron` in step 2) can read, check and write it with the loader's own rules.

## Spec

- `WorldFile` is public: `start`, `places`, `roads`, `people`, `dialogue`. `StartData` and `RoadData` become public too.
- `parse_world_file(text) -> Result<WorldFile, DataError>`: reads the text without checking what it says. A bad file is `DataError::Parse`.
- `world_file_text(&WorldFile) -> String`: pretty RON that `parse_world_file` reads back to an equal value. Writing twice gives identical bytes.
- `check_world_file(&WorldFile, factions, people) -> Result<(), DataError>`: every check the loader applies, through the same code path. A file that passes always loads.
- `load_world_with` parses with `parse_world_file` and builds through the same code `check_world_file` runs, so the loader and the editor cannot disagree.
- No change to the data file, to what it loads to, or to any existing public function.

## Out of scope

Comments: the writer does not keep them (RON does not), which is why step 2 migrates `first_leg.ron` deliberately. New validation rules are step 4.

## Tests (`crates/varif-core/tests/world_file.rs`), written first

1. `first_leg.ron` parses, writes and parses back to an equal `WorldFile`.
2. Writing a written file again gives identical bytes.
3. The written text loads to a world equal to the one the original loads to.
4. `check_world_file` passes `first_leg.ron` with the real factions and people files.
5. `check_world_file` refuses a broken file with the same error the loader gives (a road to itself; an unknown start place).
6. `parse_world_file` reports unreadable text as `DataError::Parse`.

## Done when

The new tests pass, and `cargo test --workspace` passes.
