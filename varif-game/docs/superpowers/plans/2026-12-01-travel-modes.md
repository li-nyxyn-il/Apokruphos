# Step 9: travel modes and fatigue by the minute

[[apokruphos-documents-hub]]

Roadmap step 9 (Casimir, 1 Dec 2026). Depends on step 8a.

## Spec

- **Travel modes.** `TravelMode { OnFoot, Horse, Caravan }` and
  `Terrain { Road, Open, Rough }`, in `units.rs`.
  - `TravelMode::pace(terrain)` gives walk-minutes per game minute, as a
    fraction:
    - On foot, as confirmed: road 1 league an hour, open ground 2/3, rough
      ground 1/2.
    - ASSUMPTION, the proposed paces: horse 2, 1.5 and 2/3; caravan 1.25,
      1/2 and 1/4.
  - `distance_in` rounds down and `time_for` rounds up, so an order sized
    by `time_for` always reaches the end of the road.
- **The party's mode.** `World::travel_mode` is saved and defaults to on foot.
  - `Command::SetTravelMode { mode }` works on the road too, and emits
    `Event::TravelModeChanged`.
  - ASSUMPTION: every mode is open to the party; mounts and wagons are not
    items yet.
  - A travel order covers what the mode covers in its time.
  - Routes and itineraries give their time in the party's mode.
- **Fatigue by the minute** (`fatigue.rs`). It accrues inside
  `World::advance`, each minute, from the party's activity:
  - `Activity::Idle` (waiting, standing, camping) costs nothing.
  - `Activity::Travel { mode, terrain }` costs the mode's rate times the
    terrain factor.
  - Walking across a town grid is on foot on a road.
  - ASSUMPTION numbers: on foot half a point an hour, horse or caravan a
    quarter; terrain factor road 100%, open 150%, rough 200%.
  - Points are whole numbers. `Character::fatigue_carry` keeps the part of a
    point not yet spent, in 1/60,000ths, so runs are deterministic.
  - It doesn't depend on distance or on how the time was ordered, so one
    long order and many short ones cost the same. Walking a road by hand
    (step C2) will cost the same as fast travel too, since both pass the
    same minutes.
- **Rest recovery** is now a rate per minute: camp 5 points over the 8-hour
  night, an inn or residence 15. The road rest ceiling of 50 and the inn
  lifting it are unchanged.
- **Refusal.** A travel order whose minutes would cost more whole points
  than a member has is refused (`TooTired`). An encounter that stops an
  order early costs only the minutes travelled.
- **The old rule is gone.** `travel_fatigue`, `UNTIRED_HOURS` and the
  `n(n+1)/2` cost are removed.
- **Front ends.** The CLI has `travel <foot|horse|caravan>`. The GUI has a
  travel-mode row by the roads. Both describe the new event.

## Done when

Walking a road and fast-travelling it cost the same fatigue, and the old
`n(n+1)/2` rule is gone.

## Plan (TDD)

1. Failing tests in `crates/varif-core/tests/travel_modes.rs`.
2. `TravelMode` and `Terrain`; `fatigue.rs`; accrual in `advance`; the travel
   order by mode; the command and event; rest as rates.
3. Rewrite the tests of the old rule (`clock.rs`, `fatigue.rs`,
   `first_leg.rs`) to the new one.
4. CLI and GUI.
5. `cargo test --workspace --locked`, a warning-free build, `check-data`, PR.
