# Step 17: travel on screen

[[apokruphos-documents-hub]]

Roadmap step 17. Depends on steps 16 and 9.

## Spec

From the design: "The sync layer", "The hour clock and NPC schedules",
"Road travel" and "Zoom tiers".

- **The playback queue** (`game/playback.rs`).
  - A Travel order resolves at once. The world is at the end state, and
    its events come back together.
  - The view turns each frame's events into beats and plays them in
    presentation time. Meanwhile it shows `Shown`, not the world: where
    the party is (at a place, or a fraction along a road), and the date
    and time.
  - **Beats:**
    - `Traveled` becomes a move. Its start is
      `(length − left − distance) / length` and its end is
      `(length − left) / length`.
    - During a move the clock runs from the shown moment to the event's
      moment, so the date flips as it goes, at the right point.
    - The move lasts a quarter second per game hour, from 0.3 s to 3 s.
      ASSUMPTION.
    - A `RoadEncounter` stops the marker where the core stopped. A
      placeholder card stays until the player continues. The card comes
      after the move, because the order ended at the encounter.
    - `Arrived` and `EnteredBy` put the marker at the place.
    - Each batch ends by syncing to the world.
  - **Skip** plays everything at once, up to an encounter card.
  - **While the queue plays,** commands are locked. Pan and zoom still
    work.
- **The real-time clock** (`game/clock.rs`).
  - In real-time mode, one system hands each frame's seconds to
    `varif_core::pump::apply_elapsed_frame` through the `GameLog`, so the
    run replays exactly. Its events join the same `CoreEvent` stream.
  - It waits while the queue plays, so the world never runs ahead of what
    is shown.
  - Turn-based mode is the data's default. The HUD has a button to switch
    modes (`SetTimeMode`).
- **The HUD** (`render/hud.rs`, bevy_ui on the screen camera).
  - **Text:** where the party is and the date and time, both from
    `Shown`; the selected place; and the last refusal (for example, too
    tired).
  - **Buttons**, shown by state:
    - Travel, Make camp (on the road or in a place, when not camped);
    - Rest and Pack up (camped);
    - Skip (while the queue plays);
    - Real time or Turn-based;
    - Continue (on the encounter card).
  - **Taps:** a button is hit-tested on taps from the pointer
    (`ComputedNode::contains_point`), so touch and mouse share one path.
    The map ignores a tap that lands on a panel.
- **Travel** (`game/travel.rs`).
  - Travel goes toward the selected place. With no road straight there,
    it takes the first of `World::routes_between`, the shortest.
  - It goes leg by leg, kept in `TravelPlan`.
  - Each press sends `Travel { to: next stop, time: min(8 h, time left on
    foot) }`, as the core's first-leg test walks.
  - A bound journey always continues toward its own destination.
  - A refused order (too tired, camped) shows its reason. The player makes
    camp and rests.

## Not in this step

- Walking roads at Tier 2.
- A finished UI (still a placeholder).
- Lighting.
- The encounter's dialogue (the card is the hook).
- Time-scale controls.

## Done when

Sthepenhall → Yhlgrym → Atzhaim plays on screen and matches the CLI for
the same seed.

- **The test:** an app walks the route from the HUD's actions:
  - Travel;
  - Make camp, Rest and Pack up when the party is too tired;
  - Skip and Continue.
- **Matching the CLI:** applying its `GameLog` commands to a fresh world,
  as the CLI does, gives the same events in the same order and the same
  final world.
- **On screen:** Casimir walks it on the phone.

Checkpoint: the queue is done, and the clock comes next.

## Plan

1. `Shown`, `Moment` and the beats from events (pure, tested).
2. `Playback`: tick, card, skip (pure, tested).
3. The playback plugin: events into the queue; the marker and HUD read
   `Shown`.
4. The travel planner (pure, tested), and the actions from the HUD.
5. The HUD buttons, the card and the tap hit test.
6. The clock pump, with tests.
7. The end-to-end route test against direct apply.
8. The workspace tests, `check-data`, a web build, and a PR.

## Found

- **No Bevy picking on the web build.** The HUD buttons use their own tap
  hit test (`ComputedNode::contains_point` against the tap in physical
  pixels). Taps that land on a panel marked `BlocksTaps` don't select places
  on the map.
- **`SelectedPlace` moved into `game::travel`.** `strategic_view`
  re-exports it, so existing code still compiles.
- **The CLI match is proven in a test.** `sthepenhall_to_atzhaim_by_yhlgrym_matches_the_core`
  plays the whole route through HUD actions, then applies the `GameLog`
  commands straight to a fresh world and checks that the events and the
  world are identical.
- **Seed 192 meets an encounter in the first hour** on the road to
  Hylvynhani Falls, so the beat tests allow one.
- **`Time<Virtual>` caps a frame at 0.25 s.** The clock tests raise the cap
  with `set_max_delta`.
- **A hidden browser pane barely draws frames.** For the browser check,
  hovering over the page forced frames. On the page, the HUD, the clock
  interpolation, Skip, the encounter card and Continue all worked.
