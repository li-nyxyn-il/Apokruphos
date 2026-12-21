# Mountain wraiths

Track B, PR B4 of the implementation plan of 21 Dec 2026 (Notion). Spec:
Fauna design page, 6.8 (milestone Mob4).

**Done when:** the mahni come to the ground around the party only at night,
only in fog and only from ground at or above `MOUNTAIN_ELEVATION`; they come
down a limited way and are gone at dawn; a thousand simulated days never
break that; no kryptid ever comes this way.

## Ruling

Casimir, 21 Dec 2026: no separate mist draw. Wraiths walk only when the core
weather at the spot and hour is `SkyState::Fog`. This is the one exception to
D4 (weather is visual only).

## What changes

- `weather.rs`: `climates()`, the built-in `weather.ron`, for the rule.
- `world.rs`: `World::wraiths_abroad`, night and fog where the party is.
- `roam.rs`: `spawn_wraiths` draws a chunk's group for an hour.
  `Bubble::call_wraiths` runs for new chunks and on each new hour, and sends
  every wraith away when they may no longer walk. Wraiths move at half a
  person's pace, drift downhill up to `DESCENT` cells from the chunk they
  came from, and are not kept off by a camp.
- Beaten wraiths clear their chunk for `CLEARED_DAYS`, as animals do.

## Readings

- They go when the fog lifts, not only at dawn.
- The height binds where they appear. Coming down may take them below it.
- Weather is a region's, so the fog is the same all over a region.

## Placeholders

`WRAITH_CHANCE` 5% per chunk and hour, `DESCENT` 48 cells. The fog itself is
from the placeholder climate in `weather.ron`.

## Tests

`tests/roam.rs`: a thousand days hour by hour where the road passes the
height; low ground gives none; they go at dawn and when the fog lifts; one
that reaches the party opens a fight. Unit test for the descent, the pace and
the camp.
