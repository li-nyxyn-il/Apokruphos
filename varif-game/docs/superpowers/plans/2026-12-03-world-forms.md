# Step 21: place, site, road and region forms, with the live problem list

[[apokruphos-documents-hub]]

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

## Outcome

- **Notes.** `Place` and `RoadData` have `notes`, written only when not
  empty. Empty optional fields of places, sites, temples and regions are
  now left out when written too.
- **The writer.** `world_part_texts` and `save_world_dir` are in
  `varif_core::world_dir`.
  - `save_world_dir` writes only the regions, places and roads that
    changed, and keeps each file's opening comments and line endings.
  - It refuses a change to the start, cast, dialogue or towns.
  - The layout matches the hand-written files: a place a field to a
    line and a site to a line; a road on one line unless it has notes or
    crossings.
  - RON escapes every `'`; the writer takes those escapes out.
- **The migration.** It moved 96 comment lines into notes: 21 places
  and 14 roads.
  - Seven banner lines were dropped: one in `places.ron` and six in
    `roads.ron`.
  - A site's comment is kept in its place's notes, as
    `<site key>: <comment>`.
  - Section prose went to the entry after it. For example, the
    Aphlora paragraph is in Bahour-Ilos's notes.
  - Checked: every comment line is in some notes; the world equals the
    old one apart from notes; `check-data` is unchanged (0 errors,
    5 warnings).
  - Each of the three headers gained a line saying the editor writes
    the file below it.
  - The one-off scripts were not committed.
  - A test holds the three files to exactly what the writer writes.
- **Tests that edited road text.** `crossings`, `homeward` and
  `distance` found a road by its one-line text. They now find it by its
  ends (`common::after_road`).
- **World mode.** The logic is in `editor/world_doc.rs` and the forms in
  `editor/world_mode.rs`.
  - **Changed from the plan.** A text field does not edit a draft. Each
    keystroke applies at once, inside a `History` group that opens when
    the field takes the focus and closes when it loses it. A drag on a
    number works the same way. So the problem list is live while you
    type, and the whole of the typing is still one undo step.
  - The exception is a list field (nedia, the places a gate faces). It
    keeps the typed text as a draft while it has the focus, so a
    trailing comma is not tidied away.
  - Ctrl+Z, and Ctrl+Y or Ctrl+Shift+Z, undo and redo while no field
    has the focus.
  - A key that something names is shown as plain text, with what names
    it on hover. The same rule refuses deleting such a row. What counts
    as naming a place:
    - roads and gates' faces;
    - the start;
    - town grids;
    - people's `at` and schedule.

    What counts as naming a site: town grids, people's `at`/`site` and
    schedule, and `PartyAtSite` in dialogue.
  - A new place goes at the end, so existing place numbers in saves
    keep their meaning. Deleting a place in the middle renumbers those
    after it.
  - Saving reads the world back. The other modes and their checks then
    use the saved world, and the Location tab's place list is rebuilt.
  - The editor opened on a single world file cannot save in World mode.
- **Done when.** `a_place_and_road_added_in_the_forms_load_in_the_game`:
  1. adds a place and a road to a copy of the data and saves;
  2. loads the copy with `load_game_world`;
  3. sets the party out on the new road.
