# Shadows drawn right on DirectX 12

Casimir ran the trials (23 Dec 2026, Intel Iris Plus, DirectX 12).

**Done when:** nothing near the camera is wrongly in shadow of itself on that
machine.

## What the trials showed

| Trial | Shadows | Orbit's worst flicker | Unexplained | Shadow maps |
| --- | --- | --- | --- | --- |
| as played | broken | 12.40 % | 16.50 % | 6.2 ms |
| depth clamped in a shader | right | 2.10 % | 0.53 % | 6.2 ms |
| Vulkan | crashed | | | |
| wide bias | broken | 5.94 % | 8.23 % | 6.1 ms |
| least settings | broken | 10.78 % | 14.21 % | 3.0 ms |

Software drawing gives 2.11 % and 0.50 %, so the second trial leaves nothing
of the fault.

## What changes

- `indirect_dx12.rs`: Windows goes without `DEPTH_CLIP_CONTROL`, so Bevy clamps
  the shadow maps' depth in a fragment shader.
- `trial.rs`: the shader trial is now how the game draws, so its place is taken
  by one that draws the old way.

## Left open

- The main pass, which colours the pixels, takes 107 of the 127 ms on that
  machine, at the least settings too, so it is the pixels and not the
  triangles. Its first frames took 72 and 36 ms before one of 284 ms, and the
  first capture went from 25 to 98 ms partway. A card held back by heat or
  power fits that, and has not been shown.
- Flicker of 2.1 % is still over the spec's PLACEHOLDER limit of 1 %.
