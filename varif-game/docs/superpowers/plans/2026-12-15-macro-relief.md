# Step 56: macro relief

Pixel Vista 3D roadmap step 56 ("Core: macro relief", decision D2), spec
§2.1 and §2.4. The one PR that updates the chunk goldens.

**Done when:** the golden update is reviewed on its own; near and far
terrain agree.

## Design

- **Noise.** Five octaves of ridged value noise on lattices of 1,024, 512,
  256, 128 and 64 cells (tag `TAG_MACRO` in `DOMAIN_GROUND`). Each octave is
  `(A - |n|)² / A - A / 3`: the noise's zero line folds into a crest, and the
  `A / 3` (about its mean) keeps the painted height the ground's average.
  PLACEHOLDER amplitudes: 160, 64, 24, 8 and 3 steps (up to about 260 m).
- **Mask** (0 to 256), per map pixel, blended between pixel centres like
  the painted height so it never makes a seam:
  - elevation: none at 1,500 m, full at 3,000 m (PLACEHOLDER);
  - painted slope across the pixel: none at a 20% grade, full at 40%
    (PLACEHOLDER);
  - a biome marked `mountain: true` in `biome_table.ron`: full.
  The strongest of the three wins.
- **Near.** `ground_height` = painted + macro (every octave) + local relief,
  rounded to a step.
- **Far.** `ground_height_coarse(seed, maps, cell, lod)` = painted + the
  macro octaves whose lattice is at least `2^(lod+1)` cells. Level 0 keeps
  every octave, so near and far agree up to the local relief; from level 10
  on, none is left.
- **Far mesh (varif-bevy).** A level's outer edge is the next level's too,
  and the two levels now keep different octaves, so the outer edge takes
  the next level's heights. Without this, levels 5 to 9 crack on mountains
  (shown by the new test failing at 0.5 m).

## Biome table

`Biome` gains `mountain: bool` (serde default false, skipped when false).
PLACEHOLDER, for Casimir: `shentz_ptormia_belt` and `vin_vonelhyl` are
marked.

## Golden change

On the placeholder maps only the Atzhaim chunk moves (the highland there
is about 1,900 m, so the mask is about a quarter on). Sthepenhall, the
falls, Yhlgrym, the canyon, the piedmont and the off-map chunk are
unchanged, as are the road, stamp, scatter and bubble goldens. The coarse
height pin in `tests/coarse.rs` moves for the same reason.

## Tests

- `tests/coarse.rs`: painted-blend tests moved to scale-1 test maps (a
  whole map cell a pixel, as on the real maps); low gentle ground has no
  relief; high ground has relief everywhere with crests, the seed moves it,
  and near ground matches coarse level 0 up to the local relief; a mountain
  biome takes it on flat low ground; it fades in across a pixel edge with no
  step; far levels drop the fine ridges and level 10 is painted only.
- `tests/chunks.rs`: the painted-blend test moved to scale-1 maps.
- `far.rs`: each pair of far levels meets with no crack on mountain maps.
