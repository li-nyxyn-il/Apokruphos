# Step 45, part 1: the core's coarse ground height

[[apokruphos-documents-hub]]

Pixel Vista roadmap step 45 (far terrain), phase P0, from "Apokruphos Roadmap: Pixel Vista 3D Engine" (approved by Casimir, 14 Dec). Casimir said yes to step 45 on 14 Dec, after step 44 (PR 135) merged. The roadmap's refactor rules put each core addition in its own PR, so step 45 comes as two: this core PR, then the far terrain rings in `varif-bevy`, based on main once this one merges.

Spec §2.1: the mid and far terrain come from "new pure core fn `ground_height_coarse(seed, &maps, x, y, lod)`: painted height + macro relief (D2), minus the ≤3 m local relief". The roadmap: "Core `ground_height_coarse` (no macro relief yet)". **Done when** (for the whole step): far rings meet the near mesh with no seams; no golden test changes.

## Plan

1. **`ground_height_coarse(seed, maps, cell, lod)`** in `chunk.rs`: the painted height at the cell's centre, blended between pixel centres with the very blend `ground_height` starts from (`painted_sub_steps`), in sixteenths of a step (`SUB_STEPS`), not rounded and without the seeded local relief. Whole numbers only.
2. **`seed` and `lod` are taken but unused** until the macro relief (step 56), which is seeded and leaves out detail finer than a level's spacing (level `lod` samples 2^`lod` cells apart). Taking them now means the far terrain's code need not change then.
3. **No golden changes.** Nothing that builds chunks calls it.
4. **Determinism.** A pinned digest of coarse heights round the three slice places, and the wasm32 job runs the new test file too.

## Guesses (`ASSUMPTION`)

- Sixteenths of a step rather than whole steps, so distant slopes are smooth rather than terraced; the far mesh can round if step 46's banding wants whole steps.
- The coarse height is sampled at a cell's centre, as `ground_height` is.

## Tests

`crates/varif-core/tests/coarse.rs` (5): at a pixel centre it is the painted height; between pixel centres it climbs smoothly; on the placeholder maps round the slice places it is never more than the local relief (4 steps) plus rounding from the generated ground, and differs from it somewhere; the seed and the level change nothing yet; and a pinned digest of 3 × 64 × 64 coarse heights, which the wasm32 determinism job also runs. Every existing core test, the chunk goldens included, passes unchanged.
