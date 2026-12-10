# Step 10: player knowledge as world state

[[apokruphos-documents-hub]]

Roadmap step 10. Depends on nothing. Step 12 (crossing data) and the
planner (steps 11 and 17) read what this step stores.

## Spec

From the design ("Player knowledge", Casimir, 1 Dec 2026): the player's
planner runs on what the player *believes*. Crossings the player has not
discovered do not exist for the planner. Knowledge is core world state: a
set of known crossings and explored cells, changed only by a reveal that
any source can raise (exploring, a map item, NPC dialogue, a quest).

- **What can be known** is a `Knowledge` value, in a new module
  `varif_core::knowledge`:
  - `Knowledge::Crossing(String)`: one crossing, by its key. Crossings
    become data in step 12. Until then any key that is not blank is
    accepted. ASSUMPTION: step 12 adds a check that the key names a crossing.
  - `Knowledge::Area { from: MapCell, to: MapCell }`: every macro cell in
    the rectangle between two corners, ends included. A macro cell is one
    pixel of the strategic map (design, "Macro cell = one map pixel"). The
    corners may be given in either order.
- **Where it is kept.** `World::known: PlayerKnowledge`, saved with the
  world and empty for old saves.
  - `crossings: BTreeSet<String>`.
  - `explored: Explored`, stored as runs of cells per map row (sorted,
    disjoint, non-touching), so a reveal of a whole region costs one run per
    row, not one entry per cell.
  - Queries: `knows_crossing(key)`, `is_explored(cell)`, `knows(&Knowledge)`
    (an area is known when every cell of it is explored).
- **Raising a reveal.** Three sources, all going through one
  `World::learn(knowledge, source)`:
  - `Command::Reveal { knowledge }` for anything the host raises: exploring,
    a quest, a test. Allowed on the road, not in a conversation.
  - `Action::Reveal(Knowledge)` in dialogue. The event names the NPC.
  - `EffectPayload::Reveal(Knowledge)` on an item. It fires when the item is
    used (`Command::Use`) or consumed. As an equipment or carried effect it
    does nothing. `Effect` and `EffectPayload` stop being `Copy`, because the
    crossing key is a string.
- **Events.** Raised only when something new is learned, so a repeated
  reveal returns no knowledge event:
  - `Event::CrossingRevealed { crossing, source }`
  - `Event::AreaRevealed { from, to, cells, source }`, where `cells` counts
    the newly explored cells.
  - `RevealSource` is `Direct` (a `Reveal` command), `Item { item }` or
    `Dialogue { person }`.
- **Refusals** leave the world unchanged:
  - `CommandError::BlankCrossing` for a crossing key that is blank.
  - `CommandError::AreaTooLarge` for an area wider or taller than
    `MAX_AREA_SIDE` (4,096 cells). ASSUMPTION: larger than the whole map,
    so it only stops a typo from walking billions of rows.
  - An item whose use would be refused fires none of its effects.
- **Condition.** `Condition::Knows(Knowledge)` lets a tree open a branch
  only for a player who knows a crossing or has seen an area.
- **Front ends.**
  - CLI: event text, and `reveal crossing <key>` and
    `reveal area <x> <y> <x> <y>`.
  - GUI: event text.
  - Bevy editor: "Reveal" in the action picker, "Knows" in the condition
    picker and "Reveal" in the item effect picker, all using one shared
    knowledge editor.

## Not in this step

- Exploring by moving: the party does not reveal cells as it travels until
  there are map coordinates to travel through (steps 16 and 17).
- Starting knowledge in the world data (the home region already known).
- The belief cost field itself (step 11 onwards).

## Done when

A crossing is unknown until revealed. Reveal by item and by dialogue both
work in tests.

## Plan (TDD)

1. Failing tests in `crates/varif-core/tests/knowledge.rs`, plus unit tests
   for the explored runs in `knowledge.rs`.
2. The module, the world field, `learn`, the command, events and errors.
3. The dialogue action and condition, and the item effect.
4. Editor pickers, CLI and GUI text, the CLI command.
5. `cargo test --workspace --locked`, a warning-free build, `check-data`, PR.
