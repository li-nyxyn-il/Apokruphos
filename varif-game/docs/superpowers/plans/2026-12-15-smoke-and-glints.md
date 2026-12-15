# Step 61: chimney smoke and water glints

Pixel Vista 3D roadmap step 61, "Wind and small life", limited by Casimir's
code-only order (15 Dec 2026) to **chimney smoke and water glints**. Foliage
and cloth sway wait on the CC0 assets (steps 49, 62, 63).

Spec: §4.2 ("Water: the Water ramp (3 colours), texel-snapped glints, and
sky-band reflection at grazing angles"), §6 ("Chimney smoke at meal hours";
wind "stepped at 12 fps"; "Purely visual things may also use the frame-time
fraction. Nothing in the view writes back"), D19 (ramp-bound effects).

Done when: drop in and pull out still change nothing.

## Water (surface pass)

- Water stays a surface, so it stays 100% in palette: glints and reflection
  only move along the "Water" ramp (Water Deep, River Teal, Lake).
- **Sky-band reflection.** Where the eye meets the water at a grazing angle
  (the view ray within `GRAZING_SIN` of the surface), the water takes one
  step lighter, toward the pale "Lake" step. The camera position comes from
  Bevy's view binding, so it never lags a frame.
- **Glints.** World-anchored water texels (the terrain's 4 texels a metre,
  floating-origin safe) light to the ramp's top step on a hash of the texel
  and a 12 fps step. Each texel's chance is `glint_chance` in 256, many times
  more on the sun's glitter path (the view ray reflected within
  `GLITTER_COS` of the sun). Only within `GLINT_REACH` metres, where a texel
  is still a pixel or more.
- `glint_chance` comes from the light and the weather: none at night or under
  cloud; otherwise more with a stronger wind. PLACEHOLDER numbers.
- The CPU mirror `shade_water` matches `surface.wesl` for the tests.

## Chimney smoke (effects pass)

- Up to `MAX_SMOKES` (3) plumes, each a bent, widening column marched along
  the pixel's ray like the fires, cut at the surface depth.
- Puffs: 3D hashed cells that rise with a 12 fps step, so the smoke moves
  upward in jumps like the fire flicker.
- Bent downwind by the visual weather's wind: lean per metre of rise grows
  with the Beaufort force (PLACEHOLDER), straight up in a calm.
- Colour: the haze ramp, tinted toward the region's sun colour as fog is
  (D19). Not HDR, so it never blooms. New `source::SMOKE` bit for the hue
  check.
- **Where:** PLACEHOLDER until the town kit (step 63) has roofs: a chimney
  4 m up at each hearth site (inn, residence, palace) of the towns within
  600 m of the view's start, the nearest three.
- **When:** meal hours, PLACEHOLDER 6:00 to 8:00, 11:00 to 13:00 and 17:00
  to 20:00, each chimney lighting up to 30 minutes late by a hash of its
  cell, so they do not all start at once.

## Code

- New `view3d/small_life.rs`: chimneys, meal hours, smoke lean, glint chance,
  and the `update_small_life` system that sets `WaterGlints`.
- `surface.rs` / `surface.wesl`: `SurfaceUniform.glint`, `shade_water`.
- `effects.rs` / `effects.wesl`: `EffectsScene.chimneys`, `EffectsFrame`
  smokes and lean, uniform fields, `smoke_over` on both sides.

## Tests

- Glints: only on water, only along the Water ramp, world-anchored across
  origin rebases, none at night or under cloud, denser on the glitter path,
  none beyond the reach. Grazing reflection lightens one step.
- Smoke: rises from the chimney, bends downwind, nothing in a calm leans;
  only at meal hours; hue check passes with smoke on screen; smoke does not
  bloom; chimneys stand at the nearest hearth sites.
- Done-when: with smoke and glints on, running the 3D view leaves the world
  unchanged, and dropping in and pulling out of the world after the view ran
  gives the same world as without the view.
- Shaders still compile (WESL cache tests).
