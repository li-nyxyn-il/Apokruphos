# Step 60: visual weather

Pixel Vista 3D roadmap step 60 ("Core: visual weather"), spec §4.2, §6 and
D4.

**Done when:** the same seed and time give the same weather (a core test).

## Design

- New `varif-core/src/weather.rs`. It is a pure function of the seed, a
  place key (the region's), its climate and the absolute game hour.
  - It uses its own domain, `DOMAIN_WEATHER`, through `rng::derive`, and
    never touches `World.rng`. No sim system reads it (D4).
  - **States:** `SkyState` is one of Clear, Haze, Overcast, Rain, Storm,
    Snow and Fog. Each state gives a `Visibility` band (Clear, Hazy,
    Reduced, Poor, Fog) and a wind-force range on the Beaufort scale.
  - **A Markov chain per climate**, by season. Seasons are 100 days each,
    and the year opens on winter.
  - **Epochs:** the chain restarts every 4 days (96 hours). It is warmed up
    for 24 hours from Clear, then steps hour by hour to the hour asked for.
    Every step's draw is derived from (seed, place, epoch, step), so no
    answer depends on what was asked before or in what order. At most 120
    steps a query. The cost is that the weather can change suddenly once an
    epoch, at midnight.
  - **Wind:** each epoch swings up to ±45° about the climate's prevailing
    wind, and each hour turns it up to ±15° more.
- `World::party_weather(&Climates)`: the weather of the party's region at
  the clock's hour.
- `Region` gains `climate: Option<String>` (serde default, written only
  when set). With none it takes "temperate".
- New `data/world/weather.ron`: one climate, "temperate", with a winter
  table (snow, no rain) and a table for the other three seasons (rain and
  storms, no snow). Prevailing wind from the west.
- `check-data` checks `weather.ron`:
  - every season has exactly one table;
  - every state a table reaches has one row, and Clear always does;
  - no row weighs nothing;
  - keys are unique;
  - every region's climate is in the file.
- 3D view (`sky_light.rs`):
  - Under cloud (anything but Clear or Haze), day and golden light become
    the Overcast palette mode, and the night's stars are hidden.
  - The weather's visibility sets the 4 haze bands, from the spec's clear
    8/25/80/200 km down to fog 0.3/1/3/8 km.
  - The view bundles `weather.ron` with `include_str!`.

## Placeholders

- The single "temperate" climate and all its weights. Casimir sets the
  Neck's climates.
- The 4-day epoch, the 24-hour warm-up and the wind ranges.
- The haze bands for Hazy, Reduced and Poor visibility. The spec gives only
  clear and fog.

## Not in this step

- Drawing clouds, rain and snow, and cloud shadows (spec §4.2 and §6). The
  view reads the weather but draws only the overcast light and the haze.

## Tests

- Core `tests/weather.rs` (also in the CI wasm32 determinism job):
  - `the_same_seed_and_time_give_the_same_weather` (the done-when)
  - `the_weather_keeps_to_its_seasons_and_lingers`
  - `asking_the_weather_changes_nothing_in_the_world`
  - `broken_climate_files_are_refused`
  - `the_real_file_loads_and_every_region_has_its_climate`
  - `the_weather_is_pinned`, on a climate of its own so editing
    `weather.ron` never moves the pin
- `varif-cli`: `a_broken_weather_file_is_an_error`.
- `varif-bevy`: `the_weather_sets_overcast_and_the_haze`.
