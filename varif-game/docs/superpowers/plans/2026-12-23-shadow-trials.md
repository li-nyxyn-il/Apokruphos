# Finding what one graphics card draws wrong

Casimir's second capture (23 Dec 2026, Intel Iris Plus, DirectX 12) shows the
orbit's flicker: the ground, trees, rocks and walls near the camera are in
shadow of themselves, lit only in strips along their triangles' edges, and the
pattern jumps as the view turns. The same frames drawn in software are clean.

**Done when:** one command, run on that machine, tells which way of drawing the
shadows it gets right, and where a frame's time goes.

## What is known

- Bevy issues 3315 and 5493 describe much the same picture on Intel Iris chips
  (on Metal, one for point lights). Neither found the cause.
- The shadow maps are drawn with no fragment shader and with the card's own
  depth clamp (`DEPTH_CLIP_CONTROL`). Where a card has none, Bevy clamps in a
  fragment shader. Whether either is at fault is a guess until tried.
- The first capture averaged 48 ms a frame with the least settings and this one
  118 ms with the most, so the two are not to be compared.

## What changes

- `capture/trial.rs` (new): five trials: as played, the depth clamped in a
  shader, Vulkan, a wide bias, and the least settings.
- `main.rs`: `--trials <folder>` runs the program once for each, because the
  card's features and the backend are chosen as it starts. One that fails does
  not stop the rest.
- `capture/`: a trial plays both still views and two seconds of the orbit. Every
  report also lists what each part of a frame takes on the card.

## Readings (ASSUMPTION)

- PLACEHOLDER: the wide bias and the length of the trials' paths.

## Left open

- The fix itself, which waits on the trials.
