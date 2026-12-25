# The Star Chart's lines, names and panel (U5)

Spec: Notion, "Night Sky, Constellations & Stargaze Mode Spec (Draft)".
Plan: Notion, "Night Sky and Stargazing: Implementation Plan (Track U)".

## Steps

1. `star_pass.rs` and `star_pass.wesl` draw the chart's lines into the STARS
   target: one pixel in three, three pixels clear of each star, in the
   lighting file's `chart_line` and, for the constellation looked at,
   `chart_aimed`. They fade in over half a second once the view is up.
2. `view3d/star_chart.rs` works out what is looked at (`StarChart`): the
   pointer while it shows, or the middle of the view. The nearest middle wins,
   within the constellation's own reach.
3. A click or a tap picks it. An Akstada sends `StargazeSelectAkstada`, the way
   in for whatever the Akstada come to offer.
4. `render/stargaze_page.rs` has the bronze frame, the names, and the panel:
   the title, the nights running, and what the stars are drawn as.
5. "Let an hour pass" (T) sends `Command::Wait { hours: 1 }`, and the stars and
   the moon glide to the new hour (`SkyGlide`).
6. Mother Wenna gives a Star Chart at the end of her reading, whichever
   reading the player keeps. Five market traders stock one each.

## Rules

- `StarsUniform::draw_lines` is the lines on the CPU, and changes with the
  shader.
- The panel claims no meanings. Notes on omens in Iyve's file are left out.
- A click on a constellation does not take the pointer for mouse look. One on
  the empty sky does, and closes the panel.
- The gaps, the fade, the glide, the frame and the stock are PLACEHOLDERs. Mother
  Wenna's words about the chart are invented, as the rest of hers are.

## Not done

The moon (U6): Ilys larger and in Iyve's colours, and its Blood and Dead forms.
