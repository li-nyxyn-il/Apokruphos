# Step 18 fixes: walking the town

[[apokruphos-documents-hub]]

Casimir found three problems with step 18 (PR #51) in Sthepenhall.

## 1. Stepping up onto higher ground

**Seen:** walking up onto the upper town, the figure does not rise; it
disappears beneath the level.

There were two causes, one in the depth key and one in Bevy.

**Cause A: the depth key.** The figure sorted by the fractional cell under
its feet. Two cases went wrong:
- Stepping from (11, y) up onto (12, y), that key is below the key of
  block (12, y), so the block it climbs covered its lower half.
- Walking on level raised ground away from the camera, the key fell
  below the block it had just left, which then covered it.

**Fix A.** `Stroll::sort_cell` picks the cell the figure sorts on:
- On level ground, it is the nearer of the two cells, the one with the
  larger `x + y`.
- Across a step, it is the cell the figure is on: the one it left until
  halfway, the one it is entering after.

The figure draws just above that cell's block (`FIGURE_LIFT`). Pixel tests
check that nothing on raised ground covers it.

**Cause B: Bevy 0.20 never re-sorts a moved sprite.** This is why the
figure still vanished in the browser with Fix A in. Bevy 0.20 draws every
`Sprite` as a 2D mesh (`bevy_sprite_render`'s `sprite_mesh`). The
transparent 2D phase is *retained*, and its sort key is the z the mesh had
when it was queued. `Transparent2d::recalculate_sort_keys` is a no-op
("sort keys are precalculated for 2D phase items"). A mesh is queued again
only when its `Mesh2d`, material or visibility changes, not when its
transform does. So the figure kept the z it had when the town was built,
standing on the gate at (0, 5), the lowest key in town. Every block queued
above that key was drawn over it, wherever it walked. Raising the figure's
z far above every block, which I tried while looking for the cause, also
raised it at spawn, which is why that alone made it visible.

**Fix B.** `requeue_moved_sprites`, in `PostUpdate` after transform
propagation, marks the `Mesh2d` of every sprite whose `GlobalTransform`
changed. Bevy then queues it again at its z now. This covers the figure,
its rim, and any sprite that moves later. A headless test checks that a
moved sprite, and only that one, has its mesh marked.

**Expected, not a bug.** The low cells directly behind a step, such as
column 11 behind Sthepenhall's upper town, are hidden by the step. In this
projection a 1-step rise covers the cell behind it. A figure standing
there is partly hidden, as it would be behind a waist-high wall. A test
now checks that any cell with no higher cell in front of it is never
covered.

**Not this bug.** My first browser repro was misleading. In the hidden
browser pane, a click lands at the last hover position, not where the
click was, so that tap went somewhere else. Logging showed it.

## 2. Real time restarts from A

**Seen:** move A → B, then order C, and the figure jumps back to A and
walks A → C.

**Cause.** The core moved the party in whole game minutes only. At 1×
that is a real minute, which is 40 cells of walking, more than the whole
placeholder town. The figure reached B on screen within seconds, but in
the core the party was still at A until the minute ticked. A new order
starts from the core's position, so it started from A.

**Fix (Casimir chose "core counts seconds").**
- `World::second` counts seconds, and real time advances in game seconds
  through `World::advance_seconds`.
  - Each second moves every town walk, the party's and the NPCs',
    640/60 sixteenths of a cell. The fraction carries in
    `TownWalk::carry`, so a split run of seconds walks exactly as far as
    the same seconds in one call.
  - When 60 seconds have passed, the minute ends as before: the clock,
    fatigue, and NPCs setting off on the hour. The party is charged a
    minute of walking if it walked during that minute
    (`walked_this_minute`), the same as a turn-based walk is charged.
- The pump turns real milliseconds into game seconds (`game_seconds`).
- The replay logs `ReplayEntry::Seconds`. Consecutive seconds merge into
  one entry, which replays identically.
- `until_next_minute` takes the world, so the egui window wakes when the
  minute will actually change.
- The CLI keeps its own minute clock. Turn-based commands and
  `World::advance` are unchanged.
- In the view, the figure smooths over the part of a second not yet
  passed.

## 3. Back into town at the centre

**Seen:** after leaving the city and coming back, the figure starts in
the centre, not at the gate.

**Cause.** The core does put the party on the gate when it arrives by
road. But the view only hid the town when the party left, keeping the
figure where it had stood, at the market in the centre. Coming back
showed the old figure again, and it walked itself from there to the gate.

**Fix.** The town is cleared away once the party has left the place. It
is only hidden while the map is open from inside the town. Coming back
draws it afresh, with the figure on the gate.

## Verification

- New core tests in `tests/seconds.rs`:
  - a walk moves every second;
  - a new order starts where the clock has walked the party;
  - a walk arrives on its second;
  - 60 seconds roll the minute;
  - turn-based ignores seconds;
  - split and whole seconds make the same world;
  - a real-time walk tires the party the same as a turn-based one;
  - the replay merges seconds.
- New town tests:
  - a sprite that moves is queued again at its new depth;
  - walking on raised ground never sinks into it;
  - nothing covers a figure with no higher ground in front;
  - a figure climbing is not covered by the step it climbs;
  - a tap on raised ground walks up onto it;
  - real time keeps the figure with the core second by second;
  - a new order mid-walk goes on from the figure;
  - coming back puts the figure on the gate.
- In the browser (web build, hidden pane):
  - the figure walks up onto Sthepenhall's raised block and along it to
    the front edge, standing on top and fully drawn;
  - a new real-time order mid-walk goes on from the figure with no jump
    back. The hidden pane throttles frames, so this check was slow and
    the headless tests are the real proof.
  - Leaving and coming back by road was checked by the headless test
    only.
