# Ground and road textures that do not flicker

Casimir, 23 Dec 2026: flicker in the 3D view is not acceptable as a style. The
ground began to flicker again when it got its textures.

## The cause

Measured on the road by Yhlgrym with no grass, as the share of the picture that
flickers in each path's worst frame:

| | Walk | Run | Orbit | Look round |
| --- | --- | --- | --- | --- |
| As it was | 5.44 | 19.11 | 12.25 | 7.81 |
| Flat normals | 5.61 | 19.23 | 12.80 | 7.48 |
| No textures at all | 2.49 | 8.09 | 6.24 | 3.25 |

So it was the colour textures. They had one size only, and were read at the
nearest texel. Past a few metres a canvas pixel covers many texels, and which one
it picked changed with every step.

## The fix (`terrain_textures.rs`, `surface.wesl`)

- Every ground texture now comes with its smaller sizes, each the average of the
  one before. Colours are averaged as light.
- The shader reads the size that fits how much ground a canvas pixel covers, and
  takes up to eight samples along the view for ground seen edge on.
- Close up, `sharp_texels` keeps each texel one colour with an edge about a pixel
  wide, so that the ground still looks like pixel art.
- `TEXTURE_SOFTNESS` (1.5, PLACEHOLDER) is how many pixels are averaged over.
  Walking by Yhlgrym flickers 2.34 at 1, 1.50 at 1.5 and 0.90 at 2; higher is
  blurrier.

## Measured after

`--trial as-played --capture`, software renderer, no grass, before and after, in
percent:

| | Walk | Run | Orbit | Look round |
| --- | --- | --- | --- | --- |
| Yhlgrym, flicker | 5.44, 1.50 | 19.11, 11.77 | 12.25, 4.83 | 7.81, 3.01 |
| Yhlgrym, unexplained | 2.17, 0.31 | 3.19, 0.39 | 5.40, 4.92 | 2.08, 0.36 |
| Sthepenhall, flicker | 12.67, 2.97 | 16.18, 8.69 | 15.12, 6.21 | 12.71, 4.73 |
| Sthepenhall, unexplained | 13.27, 2.99 | 14.37, 2.81 | 15.73, 2.92 | 11.67, 2.11 |

"Unexplained" is a spot on the ground changing colour with no reason to.

## What is left

- The flicker limit of 1 % is still not met. Nearly all that is left is the
  texture close to the camera going by, which the score counts too.
- The orbit by Yhlgrym has as much unexplained change without any textures (5.21),
  so that comes from something else. Not looked into.
- Averages are not palette colours. Pixels in the palette fell from about 95 % to
  47 to 60 % by Yhlgrym, and from about 71 to 79 % to 12 to 21 % at Sthepenhall.
  The distance blend already broke that rule.
- Not measured on a real graphics card.
