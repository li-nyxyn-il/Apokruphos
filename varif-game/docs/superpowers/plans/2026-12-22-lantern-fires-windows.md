# Lantern, fires, torches and windows

Track A, step A4 of the 21 Dec 2026 implementation plan. Step A3 left moonless
nights near black, with drawn flames that lit nothing. Now they light the
ground.

**Done when:** at most 64 local lights burn and the party's own are never
dropped, the lantern is out at noon, a flicker repeats for the same seed and
tick, and making camp moves the one local shadow to the campfire.

## What changes

- `view3d/local_lights.rs` (new): which lights are lit, where, how they flicker
  and which one casts shadows, as Bevy point lights.
- `view3d/effects`: flames are drawn at the lights. The placeholder campfire and
  the torches floating over town sites go. The placeholder fog bank stays.
- The camp is seen on the ground. Until now camping always switched to the map,
  so its fire would never have been seen. A camp stays in the view it was
  pitched from, M or the Map button switches, and packing up on the ground
  leaves the party there.

## Readings (ASSUMPTION)

- Dusk to dawn is the sun under 3 degrees, as for the torches before.
- The campfire burns at any hour while the party is camped, wood or no wood.
- Any town site but a market or a landmark is a house. Its window is on the
  nearest wall, and is lit all night while a schedule has someone there.
- Each town site has a torch, beside its window. A site with no wall within 8
  cells has neither.
- In a fight the first of the party still standing has the lantern.
- In first person the lantern is out of sight and only its light shows.

## Tests

In `local_lights.rs`, and the camp's in `strategy/tests.rs`, both under
`crates/varif-bevy/src/render/view3d/`.
