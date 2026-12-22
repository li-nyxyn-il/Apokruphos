# Surface finishes, tight bloom and the light's readout

Track A, step A5 of the 21 Dec 2026 implementation plan, and the last of the
track. Until now every surface took the light the same way, and a fire's halo
veiled half the view.

**Done when:** F3 shows how the scene is lit, each kind of surface has its own
roughness, metallic and reflectance, and the six screenshots match the spec's
section A6.

## What changes

- `data/render/materials.ron` (new), read by `varif-core/src/materials.rs`: a
  finish for each of eleven kinds of surface. `check-data` refuses a missing or
  unknown surface, a roughness under 0.35, and land as smooth as the water.
- `view3d/surface.rs` and `surface.wesl`: the finishes go to the shader in the
  uniform, and each vertex's surface ID picks its row.
- Characters, animals and fighters carry an object ID in their vertices, not
  the ground's, so they have a finish of their own.
- `view3d/lighting.rs`: bloom leaves out its widest halos.
- `render/fps.rs`: F3 adds the light's settings, read off the lights and the
  camera. It moves down a little, clear of the DEV button.
- Dev menu, World > Lighting > Surfaces: try other finishes. Nothing is saved.

## Readings (ASSUMPTION)

- "About a third of the light's radius" is the halo's reach from the fire at the
  7 m view. Bloom is as wide on the screen at any distance, so one light at one
  distance sets it: the campfire, 2 m.
- One finish for each kind of surface, not for each biome or building material.
- Metallic is 0 everywhere: nothing drawn yet is metal.

## Tests

`varif-core/tests/materials.rs`, `check.rs`, and in `surface.rs`, `lighting.rs`
and `fps.rs`.
