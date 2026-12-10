# Step 20: AuthoringDoc, EditOp, undo and redo

[[apokruphos-documents-hub]]

This is roadmap step 20, the first step of phase F (editor tools). It
depends on step 4. The design sections it follows are in section 9: "Editor
command layer", "Undo and redo as a command stack", and "Deterministic and
testable".

**Done when:** applying a long random sequence of edits and then undoing
them all gives back the original document.

**Checkpoint if it runs long:** the ops are done, and undo is next.

## Where it lives: `varif-core`, not the Bevy editor

The design sketch puts `doc.rs`, `ops.rs` and `undo.rs` under
`varif-bevy/src/editor/world/`. I am putting them in the core instead, as
`varif_core::authoring`. There are three reasons:

- **No engine is needed.** The document is plain data: the `WorldFile`, the
  people files, the factions file and the map layout. The edits are
  plain data too.
- **The file-first goal.** The design says anything the editor can do, an
  agent can do from the command line. With the document and its edits in
  the core, `varif-cli` can use the same ops later.
- **The tests the design asks for** live in the core's `tests/*.rs` and need
  no Bevy. They also build in seconds rather than minutes.

The Bevy editor (steps 21 to 24) will hold an `AuthoringDoc` and a
`History` and draw them. This is easy to move later if you would rather
have it in the editor crate.

## The document

```rs
pub struct AuthoringDoc {
    pub world: WorldFile,                        // start, regions, places (with sites), roads, cast, dialogue, towns
    pub people: BTreeMap<String, PersonFile>,    // data/people/<key>.ron, by key
    pub factions: Option<FactionsFile>,          // data/factions.ron
    pub layout: BTreeMap<String, (i32, i32)>,    // data/map_layout.ron
}
```

`AuthoringDoc::from_texts` reads the four from their texts, with the same
parsers the game uses. It does not check them. Checking is step 21's live
problem list, through `check_world_file` and the other check functions.

Saving back to the split `data/world` files, and keeping their comments, is
not in this step either. The design's overlay and comment decisions apply
when step 21 adds saving.

## The edits

```rs
pub enum ListOp<T> {                 // one edit to an ordered table
    Insert { index: usize, item: T },
    Remove { index: usize, item: T },
    Set { index: usize, before: T, after: T },
}

pub enum EditOp {
    Places(ListOp<Place>),
    Sites { place: usize, op: ListOp<Site> },
    Roads(ListOp<RoadData>),
    Regions(ListOp<Region>),
    Towns(ListOp<TownGrid>),
    Start { before: StartData, after: StartData },
    Layout { place: String, before: Option<(i32, i32)>, after: Option<(i32, i32)> },
    Person { key: String, before: Option<PersonFile>, after: Option<PersonFile> },
    Factions { before: Option<FactionsFile>, after: Option<FactionsFile> },
    Group(Vec<EditOp>),              // one undo step: a drag, a paste, a rename with its fix-ups
}
```

This differs from the design sketch, which has one variant per table and
action. Here, one `ListOp` covers every ordered table. The places, sites,
roads, regions and town grids all need the same three edits, so this is
less code and one set of tests.

- **Each op carries what it expects to find.** That is the item it removes,
  or the value it replaces. So `inverse()` is exact:
  - `Insert` and `Remove` swap;
  - `Set` swaps `before` and `after`;
  - `Option` edits swap;
  - a `Group` inverts each child, in reverse order.
- **`AuthoringDoc::apply` refuses a stale op.** If the document does not
  hold what the op expects, or an index is out of range, the op is refused
  and nothing changes. This mirrors `World::apply`. A group is all or
  nothing: when one child is refused, the children already applied are
  undone by their inverses.
- **Ops are structural.** An op does not check that a road's ends exist or
  that a key is unique. That is what the data checks are for, and step 21
  shows them live. A rename that fixes up every reference is a `Group` that
  the form builds.
- **Ordered containers and indexes keep everything deterministic.** Table
  order is identity in the game (`PlaceId` is the index), so ops say where
  a row goes rather than appending.

## Undo and redo

```rs
pub struct History { done: Vec<EditOp>, undone: Vec<EditOp>, open: Option<Vec<EditOp>> }
```

- `History::apply(doc, op)` applies the op. If it is accepted, the op is
  recorded and the redo stack is cleared.
- `undo` applies the inverse of the last step, and `redo` applies the step
  again.
- **Groups.**
  - `open_group()` starts collecting, so a drag's many moves are applied
    live.
  - `close_group()` records what was collected as one `Group` step. An
    empty group records nothing.
  - Undo or redo closes an open group first.

## Tests (`crates/varif-core/tests/authoring.rs`)

- The real data reads into a document, and every table, the people, the
  factions and the layout are there.
- Each kind of op applies and its inverse restores the document. An op's
  inverse inverted is the op itself.
- **Refused ops.**
  - A stale op is refused and changes nothing. This covers each kind: a
    wrong `before`, a wrong item to remove, an index out of range, and a
    person whose key does not match.
  - A group with a refused child changes nothing.
- **History.**
  - Undo and redo walk the states exactly.
  - A new edit clears redo.
  - An open group becomes one undo step, and an empty group records
    nothing.
- **The property test (done when).** It runs on the real data, with no new
  dependency: a seeded loop on the core's own `Rng`.
  - 20 seeds × 400 random ops, of every kind, at random places in the
    tables.
  - It includes groups and random undos and redos along the way.
  - After every step, the document equals the state the test expects.
  - At the end, undoing everything gives the original document, and redoing
    everything gives the final one.

## Verification

- `cargo test --workspace --locked` passes with no warnings.
- Clippy reports nothing new.
- `check-data` gives 0 errors.
- A mutation check: break one inverse and see the property test fail.

## Outcome (3 Dec 2026)

Built as planned, in two commits. The first, the checkpoint, has the
document and the edits. The second has the history and the property test.

- **Property test.** 20 seeds × 400 steps on the real data:
  - every kind of edit, at random places in the tables;
  - groups made one edit after another, and drags in open groups;
  - random undos and redos along the way.
  - After every undo and redo, the document equals the state the test
    expected. Undoing everything gives the original, and redoing
    everything gives the furthest state.
  - It runs in about 1 second.
- **Mutation checks.** I broke the code twice:
  - A group's inverse applied in forward order: the property test and
    three others failed.
  - A removed row put back at index 0: the property test failed, and so
    did the hand test's `inverse().inverse() == op` check.
- **A test of mine was wrong, not the code.** "Redo everything" goes past
  where a run stopped, to the furthest step not since replaced, so the
  expected end state is the first state on the redo stack.
- **The edit type is large.** Clippy flags `large_enum_variant` on
  `EditOp`, because people files and places are big. I allowed it with a
  note: a history holds hand-made edits, hundreds at most, and plain
  values keep edits simple to build.

**Next (step 21):** the place, site, road and region forms, and the live
problem list. They will:
- run `check_world_file` after each edit;
- save to the split `data/world` files, which needs the comment-keeping
  decision;
- turn a key rename into a `Group` with its fix-ups.
