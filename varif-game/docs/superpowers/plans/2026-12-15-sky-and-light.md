# Step 59: sky and light

Pixel Vista 3D roadmap step 59 ("Sky and light"), spec §4.1, §4.2, §6 (day
and night) and D19.

**Done when:** Casimir signs off a golden-hour vista. That is his to judge
on screen; this step builds it and tests what can be tested headless.

## Design

- New `varif-bevy/src/render/view3d/sky_light.rs`. Each frame,
  `update_sky_light` reads the world and builds a `SkyLight` resource:
  - **The sun**, from the core's `sun_at` at the party's region's latitude
    (`World::party_region`, new). The disc, glow and haze follow the whole
    game minute. The direction that lights surfaces steps every 10 game
    minutes (spec §2.4), so the far terrain's baked shadows rebuild only
    then.
  - **The palette mode**, from the sun's height: day; golden below 8°;
    night below −6°. The region the party is in owns the mode, and the mode
    changes only at a whole game minute. Overcast waits for the weather
    (step 60).
  - **The sun colour**: the new `Region::sun_colour` (a palette colour by
    name, serde default, written only when set). It defaults to
    "Highlight Gold", the disc's colour before this step. The view finds
    its ramp and step. The sun disc and the haze and fog tint use it
    (D19). A name the palette lacks keeps the default.
  - **Stars**, at night only, from `world.sky` (the night's four Akstada
    and ten minors). Each constellation is a small cluster of points (four
    for an Akstada, two for a minor) on the celestial sphere. They turn
    with sidereal time at the region's latitude: once a day and once more a
    year. In the composite each star fills one dome cell, so it is
    dome-anchored like the dither (D13). Akstada stars are "Star Gold",
    minor stars "Ornament Gold".
  - **Torches** light below 3°, so from golden dusk to dawn.
- `SurfaceLighting.mode` and `sun_dir` are now set from `SkyLight`, so the
  surface LUT changes mode with the clock. At night the surfaces are lit
  from opposite the sun (a moon PLACEHOLDER), so the night palette keeps
  its bands.
- Effects: `EffectRows` gains the sun colour's row and step, and the
  uniform gains `sun_row`, `sun_pos`, `star_count` and 36 star slots.
  `source::STAR` is a new hue-check source. `FireSpot` gains `lift`, and
  `EffectsScene` gains `torches`, set by `town_torches`.

## Placeholders

- Mode thresholds: golden below 8°, night below −6°. Torches below 3°.
- The sun steps every 10 game minutes (the spec's PLACEHOLDER).
- Star positions are hashed from each constellation's number until there
  is a star chart.
- Torches: one 2 m up at each town site, the 3 nearest within 600 m of the
  view's start (the fire slots left by the campfire), until the town kit
  (step 63) has doors and windows.
- The night light comes from opposite the sun until there is a moon.
- Golden mode still uses the day LUT. The spec's Alpenglow and Autumn
  steps for lit surfaces at dusk are left for the sign-off.
- No region sets `sun_colour` yet, and the editor shows neither the
  latitude nor the sun colour.

## Tests

- `sky_light`:
  - `the_sun_rises_east_and_stands_south_at_noon`
  - `the_mode_goes_day_golden_night_and_the_light_steps`
  - `torches_light_at_dusk_and_the_night_has_a_light`
  - `the_nights_stars_turn_with_the_sky`
  - `the_clock_sets_the_surface_light` (an app test)
  - `region_sun_colours_are_palette_colours`
- `effects`:
  - `a_golden_hour_with_stars_keeps_the_hue_check`
  - `the_shader_holds_every_star`
  - `torches_stand_at_the_nearest_town_sites`
- Core `tests/regions.rs`: `a_regions_sun_colour_round_trips_and_defaults`.
