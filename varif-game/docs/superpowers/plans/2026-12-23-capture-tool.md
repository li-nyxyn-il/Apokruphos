# Capture tool

Track I of the 21 Dec 2026 implementation plan, and the code half of Pixel
Vista roadmap step 50 (spec §11.1). Nobody could say how fast the 3D view runs
or how much it shimmers except by watching it.

**Done when:** `cargo bevy -- --capture <folder>` plays fixed camera paths with
a fixed seed and hour, and writes frame times (average, 99th percentile and
worst), pictures and a shimmer score. Running it on real hardware is Casimir's.

## What changes

- `view3d/capture/` (new): `path.rs` is the spec's paths S0 to V1, `score.rs`
  scores one frame against those before it, `report.rs` writes the tables, and
  `mod.rs` plays the paths and reads the frames back from the GPU.
- `main.rs`: `--capture <folder>`, which always takes the 3D view.
- `far/mod.rs`: says when the far terrain is finished.

## Readings (ASSUMPTION)

- Each path is played twice: once timed with nothing read back, once scored.
- Game time moves a 60th of a second a frame, however long the frame took, so
  every machine draws the same frames.
- The score is the spec's four counts: changed, flicker, unexplained and
  sparkles, each in the path's worst frame. The palette is checked on the
  albedo view.
- The spec's second run "with the optional techniques" waits until there are
  any. Shadow crawl has no count of its own; it shows as unexplained change.
- Graphics are the defaults, or a `settings.ron` put in the folder. The
  player's settings and saves are not touched.

## Tests

`capture/tests.rs`. The GPU half is checked by running it.
