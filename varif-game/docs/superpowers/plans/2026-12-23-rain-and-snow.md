# Rain and snow

Track H, step H2 of the 21 Dec 2026 implementation plan, and the last of the
track. A rainy hour had a rain sky and rain light, and nothing fell.

**Done when:** rain and snow fall near the camera with the wind, storms rain
harder, no more than a set number of drops is drawn, and nothing about it
touches the rules. Clear skies, the map and the title show none.

## What changes

- `view3d/rainfall.rs` and `rainfall.wesl` (new): what falls from each sky, how
  it moves and what lights it, and a pass that draws it into the EFFECTS
  target after the fog and flames, tested against the surface depth.
- `effects/passes.rs`: names its two passes, so that one can go between them.

## Readings (ASSUMPTION)

- Drops fall by real time, like the flames, not by the game clock: rain does
  not hang in the air while turn-based time waits.
- Each drop's place comes from its number, so nothing is simulated or kept.
- The sky's light and the four nearest lamps light them, so a lantern shows
  the snow at night.
- Nothing settles or splashes, and roofs and trees do not keep it off.

## Tests

`rainfall.rs`.
