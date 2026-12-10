# Step 2: split first_leg.ron into data/world; delete Bluestone

[[apokruphos-documents-hub]]

Roadmap step 2 of "Implementation roadmap" in the Notion page "Apokruphos: Playable World Space in Bevy (Design)", section 10. Decided by Casimir, 1 Dec 2026: migrate `first_leg.ron` once into split files (no permanent overlays), and delete Bluestone.

## Spec

- `data/world/` holds five files, each one value of the world file, with the old file's comments carried across verbatim: `start.ron`, `places.ron`, `roads.ron`, `cast.ron` (the people) and `dialogue.ron`.
- `read_world_dir(dir)` joins them at run time into the text of one world file; `world_text!` joins them at compile time for builds with no files (the web build, the tests). Both give the same text. The joined file enables `implicit_some`, as `first_leg.ron` did.
- `read_world_text(path)` joins a folder and reads any other file as it is, so a single world file still works (tests, older data).
- Every reader (CLI, window and its web build, Bevy game, editor) defaults to `data/world`. People, factions and the map layout are still found beside it in `data/`.
- Order is kept: places and people stay in one file each, in the old order, so every `PlaceId` and `PersonId` is unchanged by the split.
- Bluestone is removed from `places.ron` and `map_layout.ron` in a separate commit.

## Tests

- `tests/world_dir.rs`: run-time and compile-time joins give the same text; the joined world passes `check_world_file`; comments survive; a folder is joined and a file read as it is; a missing part names the file.
- Before `first_leg.ron` was removed, a test showed the joined files parse to exactly the `WorldFile` the old file parsed to (commit d5a323f).
- `tests/first_leg.rs`: 44 places, no Bluestone, and the cut-off list without it.

## Done when

`cargo test --workspace --locked` passes with no warnings.

## Follow-up

The editor will write these files (roadmap steps 20 to 22). RON writing drops comments, so before the editor rewrites `places.ron` or `roads.ron`, decide whether comments become `notes` fields in the data.
