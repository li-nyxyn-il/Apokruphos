# Step 21: place, site, road and region forms, with the live problem list

This is roadmap step 21, in phase F. It depends on step 20.

**Done when:** Casimir adds a place and a road and sees them in the game
without hand-editing RON.

**Checkpoint if it runs long:** the forms done, the problem list next.

## Decision: comments become notes (Casimir, 3 Dec 2026)

`places.ron`, `roads.ron` and `regions.ron` are full of hand-written
comments, and the RON writer drops comments. Casimir chose this: a one-time
migration moves each comment into a `notes` field on the entry, and the
forms show and edit those notes. Saving then rewrites whole files.

What is kept, and what goes:

- **Kept: each file's opening comment block**, the lines before the data.
  Saving keeps those lines exactly. They describe the file, such as the
  league measurement and the `ASSUMPTION`s at the top of `roads.ron`, and
  sit outside any entry.
- **Kept: comments before or inside an entry.** These move into that
  entry's `notes`, in order, one line each.
- **Dropped: section banners.** These are lines that only say
  `---- Something ----`. The rest of a section header's prose goes to the
  next entry's notes.
- **Not touched:** `start.ron`, `cast.ron`, `dialogue.ron` and `towns.ron`.
  Saving writes only the files whose data changed, and this step edits
  only places, sites, roads and regions.

New fields: `Place::notes` and `RoadData::notes`, both strings. Each is
read as empty when left out, and written only when set. `Region::notes`
already exists.

## Plan

1. **Core: `notes` on places and roads**, with tests that they read and
   write back.
2. **Core: a writer for the split world files.**
   - `world_part_texts(&WorldFile)` gives the text of each of the seven
     files.
   - `save_world_dir(dir, before, after)` writes only the parts that
     changed. Each written file keeps the opening comments of the file it
     replaces.
   - Tests: written parts join back to an equal `WorldFile`; the header is
     kept; unchanged parts are not touched.
3. **Migration.** I run a one-off script that moves the comments into
   notes, then save through the new writer, so the files are in the form
   the editor writes. Then I check:
   - the world loads equal to before, apart from the notes;
   - `check-data` is unchanged;
   - every comment line is accounted for.
4. **World mode logic** (`editor/world_doc.rs`). It holds an
   `AuthoringDoc`, the `History`, the selection and the problems.
   - **Adding.**
     - New place: a fresh key, with no sites.
     - New site: the first site of a place is always a gate, so `NoGate`
       cannot appear.
     - New road: between two places, with an encounter chance of 15 (the
       core's `NEW_ROAD_ENCOUNTER_CHANCE`).
     - New region.
   - **Changing:** a row's fields through `ListOp::Set`.
   - **Deleting** is refused while anything names the row.
     - A place: roads, gates, the start, people and their schedules, and
       town grids.
     - A region: places.
     - A site: people, schedules, and the last gate.
   - **Renaming a key**, in this step, is allowed only while nothing names
     it. A rename that fixes up references in other files comes later.
   - **Problems:** `check_world_file` gives the first error and the data
     checks give the warnings, run after each change. An error blocks
     saving.
   - **Undo and redo** come from the step 20 `History`.
5. **World mode UI** (`editor/world_mode.rs`). It is a third mode beside
   People and Factions.
   - **The left side:** tabs for Places, Roads and Regions, each with a
     list, New and Delete; Undo, Redo and Save; and the problem list.
   - **The right side:** the selected row's form.
     - A place: key, name, kind, region, unconnected, temple fields,
       notes, and its sites (key, name, kind, the places a gate faces, add
       and remove).
     - A road: from, to, leagues, encounter chance and notes.
     - A region: key, name and notes.
   - **When an edit is recorded.** Text fields edit a draft, which is
     recorded as one edit when the field loses focus. Picks and ticks are
     recorded at once.

## Tests

- **Core:**
  - notes round-trip;
  - the split writer round-trips and keeps headers;
  - only changed parts are written.
- **World doc:**
  - add, change and delete each kind of row;
  - deletes of named rows are refused;
  - the first site is a gate;
  - problems appear and clear;
  - undo and redo.
- **Done when, headless:** add a place and a road to a copy of the data,
  save, then load it the way the game does. The place and the road are in
  the world, and the road is travelable.

## Verification

- `cargo test --workspace --locked` passes with no warnings.
- Clippy reports nothing new.
- `check-data` gives 0 errors.
- A native run of `cargo bevy -- --edit`, to check World mode by eye.
