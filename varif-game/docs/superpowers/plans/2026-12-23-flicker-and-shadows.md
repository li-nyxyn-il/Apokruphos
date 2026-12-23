# Flicker, shadows and frame time

Casimir ran the capture on 23 Dec 2026 and ruled: the flicker is not
acceptable, the shadows are "often blocky and patchy", and performance should
keep improving in general, not for one machine.

**Done when:** the still views score 0 changed however slowly the shaders
build, the ground and its shadows are smooth, thin things past a pixel's width
no longer flicker, and what is out of view is not drawn.

## What was found

- **The still view changing 84 %.** DirectX builds shaders slowly, and Bevy
  does not draw what a shader is missing for. The capture waited for the
  ground and not for the shaders. Holding the ground's shader back here gives
  83.95 % changed, 0 flicker and 83.90 % unexplained; Casimir's report had
  84.37, 0 and 84.31.
- **Patches.** Each two-metre cell had one normal, so gentle slopes were a
  patchwork of lit and dark squares.
- **Blocks.** Three shadow maps were stretched over 1 km, though nothing past
  the near terrain casts into them, and the filter was two texels wide.
- **Shimmer.** Grass and pebbles were drawn, with shadows, far past where they
  are narrower than a pixel.

## What changes

- `terrain.rs`, `far/mod.rs`: a normal at each corner. Flat cells (roads,
  stairs, towns) and steps keep their own.
- `lighting.rs`: shadows reach the near terrain's corners (320 m), a softer
  filter, and a third map for `Near`.
- `plants.rs`, `ground.rs`: grass, pebbles and flowers are drawn to 56 m and
  cast no shadow.
- `far/mod.rs`: each level is cut into tiles, so those out of view are culled.
- `indirect_dx12.rs` (new): a guard against a Bevy fault on DirectX 12.
- `capture/`: waits for the shaders, takes no notice of the keys and mouse,
  times all paths before scoring, times the first one twice, and shows where
  and on what each path flickers.

## Measured here

In software rendering, so only the differences mean anything, and on short
plays.

- Frame time at the full settings: still view 422 to 329 ms, vista 467 to
  378 ms, about a fifth less. At one far level, one near chunk and `Near`
  shadows it is unchanged: the third shadow map costs what the culling saves.
- Flicker in the worst frame at the full settings: strafe 0.84 to 0.51 %,
  vista 0.33 to 0.29 %, orbit 1.59 to 1.53 %, slow look round 0.57 to 0.55 %.

## Readings (ASSUMPTION)

- PLACEHOLDER: every reach, tile size and the two-minute wait.

## Left open

- On Casimir's machine frames went from 25 to 98 ms partway through, and the
  orbit flickered 17.74 % in its worst frame. Neither shows here. The timing
  order and the flicker pictures are there to tell from their next run.

## Tests

`terrain.rs`, `plants.rs`, `lighting.rs`, `indirect_dx12.rs` and
`capture/tests.rs`. The GPU half is checked by running the capture.
