# Step 8: NPC walking, shared clock pump, replay log

[[apokruphos-documents-hub]]

Roadmap step 8. Depends on steps 5 and 7.

## Spec

- **Replay log.** `varif_core::Replay { start: World, entries: Vec<ReplayEntry> }`,
  where an entry is `Command(Command)` or `Advance { minutes, kind }`.
  - `Replay::apply` and `Replay::advance` change the world and record the
    entry. A refused command and an advance that moved nothing are not
    recorded, because they changed nothing.
  - `Replay::replay()` plays the entries on a copy of `start` and returns the
    world. A recorded command refused on replay is a `ReplayError` naming the
    entry, because the log no longer fits its start.
  - `to_ron` and `from_ron`, so a run can be saved and played back.
- **Clock pump.** `apply_elapsed_frame`, `is_running` and `until_next_minute`
  move from `varif-gui/src/clock.rs` into `varif_core::pump`, unchanged
  except that the frame's advance goes through the replay log. The egui
  host records every command and frame in `App::replay`, and starts a new
  log when it loads a save. The Bevy host can use the same functions later.
- **NPCs walk.** When the clock reaches a new hour and an NPC's schedule
  moves them from one site to another in the same place, and that place has
  a grid, the NPC walks from where they stand to the new site's cell along
  `TownGrid::path`, at the party's pace (40 cells a game minute). Every
  other change (a new place, a road leg, a place with no grid) has no walk:
  they are simply there, as before.
  - `World::npc_walks: BTreeMap<PersonId, TownWalk>` holds the walks under
    way. It defaults for old saves.
  - `World::npc_pos(id)` and `World::npc_cell(id)` give the position: along
    the walk, or else the cell of the site their schedule puts them at.
  - The interaction range reads `npc_cell`, so someone still walking over
    is not near the market until they get there.
  - `World::advance` splits its minutes at each hour, so walks start on the
    hour even inside a long wait. This adds no pause checks and no random
    rolls, so the road encounters stay the same.
  - Joining the party or a new schedule ends the person's walk.
  - No events for NPC walks yet. A view reads the positions.

## Done when

A replayed log reproduces positions exactly, and `varif-gui` still works.

## Plan (TDD)

1. Failing tests in `crates/varif-core/tests/replay.rs`, `tests/pump.rs` and
   `tests/npc_walking.rs`.
2. `replay.rs` and `pump.rs` in the core. Move the gui's pump tests to the
   core, and wire `App` to the log.
3. NPC walks in `advance`, `npc_pos`, `npc_cell`, and the range rule.
4. `cargo test --workspace --locked`, a warning-free build, `check-data`, PR.
