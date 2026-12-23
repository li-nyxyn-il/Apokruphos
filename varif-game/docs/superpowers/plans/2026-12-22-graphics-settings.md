# Graphics settings

Casimir, 22 Dec 2026: "can we get some graphics settings in game, I want to be
able to set the render distance while in game so my laptop can run smoothly at
lower settings".

**Done when:** the player can change the render distance while playing, it
takes hold with no restart, and it is kept between sessions. With nothing set
the game draws as it did.

## What costs the most

The canvas is 640 × 360 whatever the window, so pixels are cheap and triangles
are not. Each is drawn in the depth prepass, the main pass and the ID pass, and
the near ones again in each shadow map.

On the road from the falls to Sthepenhall at noon, in first person. The times
are a software renderer's on a cloud machine with no graphics card, so only the
differences between them mean anything:

| Render distance | Trees and plants | Shadows | Triangles a pass | Frame |
|---|---|---|---|---|
| 524 km (as before) | 224 m | Full | 1,173,000 | 445 ms |
| 524 km | 224 m | Off | 1,173,000 | 361 ms |
| 524 km | 96 m | Full | 1,145,000 | 382 ms |
| 4 km | 224 m | Full | 477,000 | 330 ms |
| 1 km | 224 m | Full | 279,000 | 294 ms |
| 512 m | 224 m | Full | 179,000 | 269 ms |
| 4 km | 160 m | Near | 464,000 | 201 ms |
| 512 m | 96 m | Off | 152,000 | 113 ms |

Each level of far terrain is about 99,000 triangles, whatever its distance, and
on flat ground the levels past the first few lie under the horizon. The far
levels also rebuild every 10 game minutes with the sun, so fewer of them are
less work for the processor too.

## What changes

`varif-bevy/src/settings.rs`: `Graphics` in `Settings`, so in `settings.ron`.
A file from before has none and gets the defaults, and each value is held to
what the view can draw.

- `far_levels`, 1 to 11: the far terrain's levels, so the render distance.
  Level 1 reaches 512 m and each after it twice as far.
- `near_radius`, 1 to 3: chunks of near terrain, with its plants, round the
  party's own: 96, 160 or 224 m.
- `shadows`: `Full` as before, `Near` (two maps of 1024 to 60 m, for three of
  2048 to 1 km), or `Off`, which the lantern's and the campfire's follow.

New `render/settings_page.rs`: a page over the left of the screen, opened with
O or the HUD's Settings button, in the 3D view only. It holds the input as the
journal and the packs do, and only one of the three is open at a time.

`view3d/far`, `view3d/stream.rs`, `view3d/ground.rs`: the levels and the rings
are read from the settings each frame. Set shorter, what is past the new
distance goes at once. Set longer, the hole in level 1 opens only once the wider
near ring is built, so no gap shows round the party.

`view3d/effects`: `haze_to` draws the four haze bands in when fewer than all the
levels are drawn, and the last hides the ground wholly in the colour of the sky
at the horizon, so the cut edge does not show. The weather's own bands stand
where they are nearer.

`render/fps.rs`: the F3 readout tells the shadow maps as they are, not as the
constants say.

## Not done

- The 2D view, and so the browser build, has nothing to set.
- No presets, frame cap or canvas size: the first two are easy to add if
  wanted, and the canvas is already small.

## Placeholders

The haze's shares and amounts, the near shadows' reach and maps, the page's
look, and O for its key.

## Tests

The settings are held to their ranges and kept. A tap on the page sets a choice
and lights it, and every button fits a small window. The far levels and outer
chunks go at once and are built back while the game runs. The haze ends the
ground in the sky's colour at every distance. The shadow maps follow the
setting.
