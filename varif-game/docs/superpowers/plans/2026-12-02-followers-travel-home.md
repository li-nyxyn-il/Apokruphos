# Step 12a: dismissed followers travel home

[[apokruphos-documents-hub]]

Roadmap step 12a. Depends on steps 8b (dismissal) and 12 (trips that
replan).

## Spec

From the roadmap: on dismissal the NPC plans a route from where they were
dismissed to where their schedule puts them, and travels it in game time
(on foot unless their data says otherwise). Then they pick the schedule up
again, so nobody jumps across the map. Re-recruiting goes through step 8b's
re-recruit dialogue.

- **Where home is.**
  - With a schedule: where it puts them at the minute of dismissal (the
    place and site of a stay, or the end a travel span walks toward).
  - With none: their stored post, which dismissal has just given back.
  - A follower from the start has nothing set aside, so their post is
    where they were dismissed and they go nowhere (as in 8b).
- **The trip.**
  - `Person::homeward` records it: where they were dismissed (place and
    site), home (place and site), and the minute.
  - The route is the shortest open way by road at that minute, travelled
    in the person's mode. It replans from crossing changes exactly as
    step 12's trips do.
  - At the minute of dismissal they are still where they were dismissed,
    so the re-recruit dialogue can open at once.
  - On the road they are not at any site, so they are not nearby.
  - `Event::Dismissed` gains `home`.
- **Picking the schedule up.**
  - On arrival, if the span they are in puts them at home, the schedule
    decides from then on.
  - Otherwise they wait at home until a span begins that is a stay there
    or a travel span setting out from there. That way the schedule never
    moves them somewhere they did not walk to.
  - ASSUMPTION: if no such span comes within one cycle, the schedule
    decides after one cycle.
- **Travel mode.** `Person::travel_mode`, written `travel_mode` in person
  data, is on foot by default. Homeward trips and step 12's replanned
  trips both use it, at that mode's pace on roads, and crossings are
  checked for it. Step 12's `NPC_MODE` constant goes.
- **Old saves.** Step 8b's `stay` is still read and honoured. New
  dismissals no longer set it.

## Done when

A follower dismissed in Atzhaim while their schedule says Yhlgrym is found
on the road between, then in Yhlgrym, with the same history on every
replay.

## Plan (TDD)

1. Failing tests in `crates/varif-core/tests/homeward.rs`:
   - Bren dismissed in Atzhaim walks home, and every replay agrees.
   - A rider gets home sooner.
   - A bridge closed on the way sends him the long way.
   - Someone with no schedule goes to their post.
   - On arrival he waits for his schedule to come back to Yhlgrym.
   - The travel mode reads from data.
   - Update step 8b's "stays until their schedule next moves them" test
     to the new rule.
2. `Person::homeward` and `travel_mode`, dismissal, and the position rules
   in `trip.rs`.
3. CLI and GUI event text.
4. `cargo test --workspace --locked`, a warning-free build, `check-data`, PR.
