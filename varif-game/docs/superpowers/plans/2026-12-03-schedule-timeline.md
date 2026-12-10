# Step 23: schedule timeline, scrubber, and "set post from schedule"

[[apokruphos-documents-hub]]

Roadmap step 23. It depends on step 20 (the authoring document) and step 5 (NPCs found where their schedule says).

**Done when:** scrubbing a day shows NPCs moving between sites.

## Design notes followed

From "NPC schedule and post editing":
- The Location tab gets a **timeline**: one bar for the round, with each span a block (hours, and a place and site or a road leg).
- A **scrubber** reads the schedule at an absolute hour. It is a pure function, as `Schedule::at` is, so scrubbing runs no simulation.
- A **"Set post from schedule"** button fixes the post-versus-schedule warning.
- **Road legs are chosen from existing roads**, so a bad leg cannot be typed. A travel span's `place` is where its road ends.

## Plan

1. **`editor/schedule.rs`: logic, no egui.**
   - `span_at`, `where_at`, `everyone_at`, `post_from_schedule`, `road_legs`, `set_road_leg`, `scrub_hours`, and day helpers.
   - These work on people files as the editor holds them, by key, with the rule of `Schedule::at`. A test checks the two agree, hour by hour, for Bren and Iorvyn on the real data.
2. **The editor's context** gets `start_hour`, the absolute hour a new game starts, and the roads by their two ends. It is built in one place, `EditorContext::from_world`, which a World mode save also uses.
3. **The scrubber.** `EditorState.scrub` holds hours from the start of the day a new game starts on. It is shared by everyone, so moving it shows the whole cast at that hour.
4. **The Location tab** (`location.rs`):
   - The timeline bar: span blocks coloured by place, a cursor at the scrubbed hour, and the span's details on hover.
   - The scrubber slider, which covers a day, or the whole round when it is longer.
   - "Everyone at day N, hh:00": the cast grouped by place and site, then roads, then the party. The selected person is in bold, and clicking a name opens that person.
   - "Set post from schedule", which sets the post to where the schedule puts them when a new game starts. It is greyed out, with the reason shown, when there is nothing to take or the post already matches.
   - A span's "Road from" and "Road to" become one Road dropdown of the existing roads, in both directions.
5. **Tests:**
   - the logic, against the core;
   - **done when:** scrubbing the first day moves Bren from the farms to the inn to the market;
   - a headless draw of the Location tab that changes nothing;
   - the post button's logic.

## Not in this step

- Dragging span edges on the timeline. The hours stay in the span list's number fields.
- Showing the scrubbed hour on the strategic map.

## Outcome

The step was built as planned.

- **The logic** (`editor/schedule.rs`) reads people files by key, with the rule of `Schedule::at`.
  - A test compares it with the core, hour by hour over two rounds, for Bren (a day) and Iorvyn (a courier's long round).
  - Shifting the hour by one fails that test and the bar test.
- **The context.**
  - `EditorContext::from_world` builds the whole context. A World mode save now rebuilds all of it, the new roads included, not just the places.
  - `start_hour` is the world's `absolute_hour()` at load.
- **The scrubber.**
  - It starts at the hour a new game starts and is shared by everyone.
  - Its reach is a day, or the person's round when that is longer.
  - It is clamped to that reach, so a long round followed by a one-day round cannot leave it past the end.
- **The bar** is built from runs of hours over the scrubbed range (`runs`), not from the span list. So a round that does not start at hour 0 of the day, such as a 120-hour round, is drawn in the right phase.
- **Everyone at the hour.**
  - The list is built from the other people (cloned only while the Location tab is shown) plus the person being edited. So unsaved edits show at once.
  - A name click opens that person, as the faction Members list does.
- **Set post from schedule**
  - uses the hour a new game starts, the same hour the `PostDiffersFromSchedule` check reads;
  - is greyed out, with the reason shown, when there is no round or the round has them on the road.
- **Road legs.**
  - The old Road from and Road to dropdowns, which offered any place, are now one Road dropdown of the world's roads, each way.
  - Picking a road sets the span's place to where that road ends. Picking a different place also clears the site.
- **Tests:**
  - the logic, against the core;
  - **done when:** Bren is at the farms at 02:00, the inn at 12:00 and the market at 20:00 of the first day, and back at the farms at 02:00 the next day;
  - a headless draw of every person's Location tab, which changes nothing;
  - the scrubber's clamp;
  - the bar's runs;
  - labels.
- **Not checked by eye** in a native run.
