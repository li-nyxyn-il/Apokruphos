# Star drawing (U2)

Spec: Notion, "Night Sky, Constellations & Stargaze Mode Spec (Draft)". Plan:
Notion, "Night Sky and Stargazing: Implementation Plan (Track U)".

## Steps

1. `view3d/star_pass.rs` and `star_pass.wesl`: each star is drawn once, as
   whole pixels, into a STARS target of the canvas's size. A main star's
   body is a plus of five pixels, and every other star's is one. Each has a
   near-white body in a red halo, to look like a bright red light (Casimir,
   25 Dec).
2. The composite in `effects.wesl` reads one texel of it, after the sky and
   before the moon and the clouds. Its loop over 36 stars is gone.
3. `sky_light.rs`: stars are kept on the celestial sphere and turned as one,
   with three brightnesses. `background_stars` makes the field.
4. The lighting file's star colours, for each brightness.
5. The capture tool pans the night sky (path N1).

## Rules

- `StarsUniform::draw` is the pass on the CPU, and changes with the shader.
- The stars go to the graphics card again only when they change.
- When there are too many, the field gives way to the constellations.
- Only secondary stars twinkle, a tenth of them.
- The shares of the field's three colours and the twinkle's length are
  PLACEHOLDERs.

## Not done

Iyve's figures: the constellations keep their stand-in points until U3, which
also mends the latitude the sky is drawn for.
