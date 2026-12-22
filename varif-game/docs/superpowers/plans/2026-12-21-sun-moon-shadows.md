# Sun, moon, night sky and shadows

Track A, step A3 of the 21 Dec 2026 implementation plan. Step A2 lit the view
with fixed numbers for four times of day and no cast shadows. Now the lighting
file drives it, the moon lights the night, and the one main light casts shadows.

**Done when:** one directional light casts shadows, the light changes only at a
whole game minute, a moonless night has no directional light, a star is never
brighter than its colour, and neighbouring keys meet without a jump.

## What changes

- `view3d/lighting.rs`: `LightingState`, worked out once a game minute from
  `data/render/lighting/default.ron`, `sun_at` and `moon_at`. Three shadow
  cascades reach 1 km.
- `view3d/sky_light.rs`: the moon, and the direction of the main light.
- `view3d/effects*`: the sky, the air, the stars and the moon take the file's
  colours. The palette sky ramps and the effect hue check go (D19 as revised).
- `view3d/far`: far terrain casts no shadow maps. Its own are baked.
- `default.ron`: ambient light and exposure raised to the values A2 settled on.

## Readings (ASSUMPTION)

- Night and day hold across their bands. Dawn, dusk and golden hour peak at the
  middle of theirs, and the keys blend between those points.
- In twilight the sun lights from 2 degrees up, so it catches peaks and west
  faces. The moon takes over in the 2 degrees after twilight.
- Moonlight is less by the dark share of the moon's face, and a quarter under
  cloud.
- Cloud is a change to the key (dimmer, greyer), as the file has no overcast.
- `fog_density` isn't used. Haze still follows the weather's visibility, since
  0.0004 a metre would hide everything past a few kilometres.
- The far terrain's baked shadows still step every 10 game minutes.
- Bevy already moves cascades by whole shadow texels. A test holds it to that.

## Tests

In `lighting.rs`, `sky_light.rs` and `effects/tests.rs`, all under
`crates/varif-bevy/src/render/view3d/`.
