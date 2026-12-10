# Step 5: NPCs are where their schedule says

[[apokruphos-documents-hub]]

Roadmap step 5 of "Implementation roadmap" in the Notion page "Apokruphos: Playable World Space in Bevy (Design)", section 10. Decided by Casimir, 1 Dec 2026: NPCs are found where their schedule says (the "code gap" in section 3).

## Spec

- `World::current_site(id)` and `World::current_site_of(&Person)`: where a person is now, as a place and an optional site. A non-empty schedule decides (`Schedule::at` at the current absolute hour); an empty one falls back to the stored post (`at`, `site`). Party members are with the party. A travel span gives `None`: the person is between places.
- `nearby_npcs`, `recruit_offers`, `residents` and the `Recruit` command read it, so `Interact` (which checks `nearby_npcs`) does too. The command line's `look` lists people by it.
- `Schedule::at_with_progress(hour)` returns a `SpanProgress`: the whereabouts, the whole hours already spent in the span, and the span's length, so a view can put a courier partway along a road. `Schedule::at` is built on it.
- The stored post is unchanged: it is the fallback and what the editor edits. Moving people around inside a town, in game time, is step 8.

## Tests

`crates/varif-core/tests/whereabouts.rs` (7): Bren is at the market at hour 18 and can be talked to there, and is not found at his stored post (the farms) then; `current_site` reads the schedule; someone with no schedule is at their post; someone on a road leg is in no place, not nearby and not recruitable; a recruit is offered where their schedule puts them; progress into a span. `tests/npc.rs`: one expectation updated, because Bren is now (correctly) at the market when the party stands there.

## Done when

`cargo test --workspace --locked` passes, `cargo build --workspace` has no warnings, and `check-data` is unchanged.
