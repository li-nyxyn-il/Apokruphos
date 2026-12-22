# Real lights in the 3D view

Track A, step A2 of the 21 Dec 2026 implementation plan. The 3D view was lit
in palette steps: each surface moved up or down its ramp, and the lit frame was
matched back to the palette. Now surfaces keep their palette colour, and real
lights, bloom and a tone curve do the rest.

**Done when:** the albedo view shows palette colours only, terrain has no
outline, every shader passes naga, and the strategy map still draws.

## What changes

- `view3d/surface.*`: `SurfaceMaterial` is Bevy's standard material with the
  `PixelBase` extension. The ramp lookup, world-anchored noise and water glints
  stay. The palette colour becomes the base colour.
- `view3d/lighting.rs` (new): one key light, the ambient, exposure, bloom and
  air for each light mode, and the `ToneCurve` and `LightingDebug` switches.
- `view3d/surface_post.wesl`, `post.rs`: outlines one pixel wide that darken
  the lit pixel. Only objects (ids from 256) get one, never terrain.
- `view3d/effects*`: the hand-made bloom is gone. Frame order is lit scene,
  outlines, effects, bloom, tone curve.
- `dev_menu/lighting.rs` (new): the tone curve and albedo switches.

## Readings (ASSUMPTION)

- Bevy only applies a material's own shadow factor to a light that casts
  shadows. The key light therefore has shadows on, with one tiny cascade, so
  the far terrain's baked shadow can remove it. Step A3 makes real cascades.
- The strategy map is always lit as a clear day, as a map should read at night.
- Fog, haze and smoke are not lit by the scene, so an `air` factor dims them.
- Every brightness, exposure and bloom number is a PLACEHOLDER.
- The view no longer uses `PaletteLut`. It stays until the look is approved.

## Tests

In `lighting.rs`, `surface.rs`, `post.rs` and `effects/tests.rs`, all under
`crates/varif-bevy/src/render/view3d/`.
