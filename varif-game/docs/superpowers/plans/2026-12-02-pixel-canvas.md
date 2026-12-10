# Step 15: the pixel canvas and isometric coordinates

[[apokruphos-documents-hub]]

Roadmap step 15. Depends on step 13.

## Spec

From the design ("Projection and 32×16 isometric coordinates" and
"Pixel-perfect camera and scaling", Iyve). The phone check of step 14
showed render-to-texture works in a phone browser, so option A stands.

- **`render/iso.rs`: one module converts between the three spaces.**
  - Constants: a cell diamond is 32 × 16 px, and one height step is 16 px.
  - `cell_to_world(tx, ty, h)` gives `x = 16(tx − ty)` and
    `y = −8(tx + ty) + 16h`. World Y points up, and one world unit is one
    art pixel. Map +X is `se` and +Y is `sw`.
  - `world_to_cell(p, h)` is its inverse at height `h`.
  - `cell_at(cursor, map)` picks the cell under a point. It tries the
    highest surface first and returns the first height that matches the
    map's own height at that cell.
    - The local map does not exist yet, so `cell_at` reads a small trait,
      `Heights` (`max_height`, `height_at`). The local map will implement
      it later.
  - The tilemap boundary: bevy_ecs_tilemap's diamond +Y runs `ne`, and ours
    runs `sw`.
    - `tilemap_pos(cell, map_height)` gives `(tx, map_height − 1 − ty)`.
    - `tilemap_origin(map_height)` is the translation that puts the
      tilemap's tile centres on `cell_to_world`.
- **`render/camera.rs`: the pixel canvas (option A).**
  - The canvas is a 480 × 270 image with nearest sampling.
  - The world camera renders render layer 0 into the canvas. Anything
    spawned without a layer is part of the world.
  - The screen camera sees only `SCREEN_LAYER`, which holds the canvas
    sprite and screen text. Both cameras have MSAA off.
  - `fit_canvas(window, canvas)` takes the window size in physical pixels.
    - The scale is the largest whole number that fits, and never below 1.
    - The canvas is centred, and its top-left corner falls on a whole
      physical pixel, so every art pixel covers exactly scale × scale
      screen pixels.
  - `CanvasFit::window_to_canvas` maps a physical window position into
    canvas pixels, or gives `None` in the letterbox. Step 16's `Pointer`
    uses it.
  - A system keeps the canvas sprite's size and position, and the
    `CanvasFit` resource, matched to the primary window.
  - The game's default image sampling becomes nearest
    (`ImagePlugin::default_nearest()`).
- **The title and the display check move to `SCREEN_LAYER`,** so they stay
  crisp and are drawn by the screen camera. The title's own camera goes
  away. The probe's card content moves to layer 2.
- **The 4 × 4 tilemap axis test.**
  - It uses bevy_ecs_tilemap 0.20 as a dev-dependency only. The game does
    not draw a tilemap yet, so the web build does not carry the crate.
  - On a 4 × 4 diamond map, every cell's tile centre plus
    `tilemap_origin` equals `cell_to_world`, starting with cell (3, 0).
  - `TilePos::from_world_pos` finds `tilemap_pos` back.
- ASSUMPTION: one canvas size, 480 × 270, until the zoom tiers come. The
  other two sizes are preallocated when a tier change needs them.

## Not in this step

Drawing the world into the canvas (step 16, the strategic view), the
`Pointer` resource and touch input (step 16), zoom tiers and depth sorting.

## Done when

The worked examples in Projection pass as tests, and the tilemap axis check
passes.

Checkpoint: the canvas is done and iso.rs comes next.

## Plan

1. `render/iso.rs`, test first:
   - the worked examples (5, 2) and (50, −60);
   - cell (5, 2) at height 2, and a tap at (48, −24);
   - round trips;
   - the axis directions.
2. The tilemap axis test with bevy_ecs_tilemap as a dev-dependency, then
   `tilemap_pos` and `tilemap_origin`.
3. `render/camera.rs`, test first: `fit_canvas` and `window_to_canvas`
   (phone, 1080p, 1440p, a window smaller than the canvas), then the
   plugin in a headless app.
4. Move the title and the probe to `SCREEN_LAYER`, with a test that they are
   there. Remove the title's camera.
5. `cargo test --workspace --locked`, with no warnings, and `check-data`.
   Then a native run to look at the title, and a PR.

## Found

- **The design's tilemap note holds.** bevy_ecs_tilemap 0.20.0's diamond
  centre is `((x + y)·16, (y − x)·8)`, so its +X is our `se` and its +Y is
  `ne`. With `tilemap_y = (map_height − 1) − ty` and the tilemap placed at
  `cell_to_world(0, map_height − 1, 0)`, every cell of the 4 × 4 map lands
  on its tile, and `TilePos::from_world_pos` finds the tile back.
  - A mutation check confirms the test can fail. Dropping the row flip
    puts cell (3, 0) on tile (3, 0) instead of (3, 3), and the test fails.
- **One more example.** The worked example's tap at (48, −24) is also the
  floor centre of cell (3, 0). With (5, 2) raised two steps, the raised top
  wins. On a flat map the tap finds (3, 0). Both cases are tests.
- **Half-pixel placement.** When the bars cannot be even (an odd number of
  spare pixels), centring the canvas exactly would put it half a pixel off
  the screen's grid. A nearest-sampled image there gives uneven art pixels.
  The fit rounds the top-left corner down to a whole pixel, and the sprite
  is moved by the half pixel that makes this true.
- **`ImagePlugin::default_nearest()` also reaches the editor.** It is set
  in `default_plugins`, which `--edit` shares. Its sprite previews are
  pixel art too, so this is wanted.
- **The title looks the same.** The canvas clears to the window's own
  colour, and the title text is drawn at the screen's resolution as before.
  The canvas shows nothing until step 16 draws the world into it.
