# Step 12: crossings, their state, and NPC trips that replan

[[apokruphos-documents-hub]]

Roadmap step 12. Depends on steps 10 (knowledge) and 11 (pathfinding).

## Spec

From the design ("Water and other barriers", "NPC travel"): a crossing has a
kind, the modes it allows, extra time, a controller, an optional toll and a
state from intact to destroyed. Its state is core world state, changed only
by commands and events. A route records the crossings it uses. When a
crossing changes, nothing is recomputed at once: the next time an NPC's
position is needed, the core replans from where the NPC was at the moment of
the change. That moment is known exactly, so the result is deterministic.

The world has no world-scale grid yet (steps 16 and 17), and NPC trips are
schedule road legs. So, for now:

- **Crossings sit on roads.** Roads in `roads.ron` may list `crossings`.
  Each crossing has:
  - `key` and `name`, and `kind`: bridge, ford, ferry, rope bridge,
    stepping stones, tunnel, pass or gate.
  - `at`: leagues along the road from its `from` end.
  - `modes`: by default from the kind (a ford is on foot and on horseback;
    a rope bridge and stepping stones are on foot only; the rest take
    every mode).
  - `extra_minutes`, `toll` (copper), `controller` (a faction), `state`
    (intact by default).
  - An optional `edge`: the two map cells it joins, for the grid
    pathfinder.
- **Which states are open.** Intact: its modes. Damaged: on foot only, if
  it takes walkers (ASSUMPTION). Destroyed and closed: nothing.
- **Changing state.** `Command::SetCrossingState { crossing, state }`
  raises `Event::CrossingStateChanged`. Every change goes into
  `World::crossing_log` with its absolute minute and the states before and
  after. Setting the state it already has changes nothing.
- **The party.** Setting out along a road with a crossing closed to the
  party's mode is refused (`CrossingClosed`). ASSUMPTION: a crossing that
  closes while the party is already on the road does not stop it yet.
  Tolls and extra minutes are stored but not yet charged.
- **Knowledge.** Revealing a crossing the world does not have is refused
  (`UnknownCrossing`). The step 10 promise is kept this way, and
  `check-data` warns about dialogue and items that name an unknown
  crossing.
- **Grid.** `World::crossing_edges()` gives a `CrossingEdge` for each
  crossing with an `edge`, open to the modes its state allows now.
- **NPC trips replan lazily.** `World::npc_position(id)` and
  `npc_position_at(id, minute)` return `At { place, site }` or
  `OnRoad { from, to, along }`. NPCs travel on foot (ASSUMPTION).
  - With nothing in the crossing log that touches a trip, the schedule
    decides, as before.
  - A travel span is planned when it starts. If a crossing on the leg is
    closed then, the NPC takes the shortest other way by road from the
    start. Ties go to the lowest place id.
  - A crossing closing ahead of the NPC mid-trip replans from where the
    schedule had them at that minute: back or on to the nearer open end of
    the road, then the shortest open way by road, walked on foot.
  - With no open way, the NPC waits where they are (ASSUMPTION) until a
    change opens one.
  - A crossing that opens again does not change a trip that is under way.
  - A replanned trip runs past its span until it arrives. Travel spans
    that start before then are skipped, and the NPC waits where they
    arrived until the span they are in ends. After that the schedule
    decides again.
  - Positions are a pure function of the schedule, the crossing log and
    the minute, so the past does not change and every replay agrees.
  - `current_site` uses the same rule, so an NPC who turned back is found
    where they really are.

## Not in this step

Hydro data (rivers, lakes, barriers) and crossings away from roads; charging
tolls and adding extra minutes to travel; stopping a party already on the
road; NPC travel modes from data; dismissed followers travelling home
(step 12a); the editor's crossing tool.

## Done when

A crossing closing mid-trip changes an NPC's position only from that
moment, the same way on every replay.

## Plan (TDD)

1. Failing tests in `crates/varif-core/tests/crossings.rs`: data,
   defaults and load errors, state changes, the party, knowledge, edges,
   and Iorvyn's trip on the Yhlgrym-Atzhaim road (turning back, a crossing
   already behind him, a closure before he sets out, waiting and going on,
   running past the span, and a replay).
2. `crossing.rs`: the data, state, command, checks and edges. Checkpoint:
   crossing data done.
3. `trip.rs`: lazy replanning of NPC trips.
4. `cargo test --workspace --locked`, a warning-free build, `check-data`, PR.
