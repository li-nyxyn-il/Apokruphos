# Resilience from rest

Track P, step P1 of the 21 Dec 2026 implementation plan. The design is "Rites
and Wards (Design)" in Notion, approved by Casimir on 21 Dec (question 8:
"Rest restores resilience").

**Done when:** a night restores what a spirit drained, up to the most the
person can have, and a replay of the night matches.

## What changes

- `command/camp.rs`: a night in camp with a fire restores 5 resilience to each
  party member with a sheet. A night in a bed, at an inn or a residence,
  restores 15. A camp without wood still costs 5 and restores nothing.
- The limit is `Character::max_resilience`, which a haunt lowers.
- `Event::ResilienceRestored` lists those who gained, and `text.rs` words it.
  It is left out when nobody gained, so an ordinary night reads as before.

## Numbers (PLACEHOLDER)

`CAMP_FIRE_RESILIENCE` is 5 and `BED_RESILIENCE` is 15, matching fatigue.

## Tests

`crates/varif-core/tests/resilience_rest.rs`, and
`rest_stops_at_the_maximum_a_haunt_leaves` in `tests/haunting.rs`.
