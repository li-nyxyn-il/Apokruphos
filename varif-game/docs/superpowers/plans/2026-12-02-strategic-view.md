# Step 16: the strategic view

[[apokruphos-documents-hub]]

Roadmap step 16. Depends on step 15.

## Spec

From the design: "Zoom tiers", "Answer to Xuako's question 4", "Map data"
and "One pointer for mouse and touch".

- **The map picture.**
  - `umbara_roads_only.png` (2770 × 2316) is built into the program, so
    the web build needs no file.
  - It is decoded when the title screen is left and cut into 1024 px
    pieces (3 × 3, with partial edge pieces). No texture is over 1024 px,
    which covers the WebGL2 limit.
  - One map pixel is one world unit and one art pixel. Map pixel (x, y) is
    world (x, −y), so the map's top-left corner is the world origin.
    - ASSUMPTION: this stays the scale until the backdrop-to-cell scale is
      set with Xuako (the design's Yhlgrym **Verify**).
- **Zoom: two levels, both 1:1 in art pixels.**
  - **Map**: the pieces at full size.
  - **Overview**: a nearest-neighbour shrink of the picture to a third
    (923 × 772), the approved stand-in.
  - The world camera's scale is 1 or 3, so every texel is one canvas
    pixel at both levels and nothing is magnified or crawls.
  - Zooming keeps the world point under the pointer still.
- **Canvas shape.** The strategic view uses the Tier 4 canvas, 640 × 360,
  in a landscape window. ASSUMPTION: a portrait window, such as a phone
  held upright, uses 360 × 640, the same area turned on its side, so the
  map fills the screen. The canvas image is resized in place when the
  shape changes.
- **Places and roads.**
  - Each place is a dot at its `map_layout.ron` position. A place with no
    entry is put beside a neighbour, as varif-gui does.
  - `MapLayout` moves from varif-gui into varif-core (`varif_core::layout`)
    so both front ends share it. The rules still never read it.
  - Each road is a straight 1 px line between its places.
  - The party's place has its own colour. On the road, a marker sits at the
    fraction walked.
  - Dots and lines keep their size in canvas pixels at both zoom levels.
- **One pointer for mouse and touch** (`input.rs`).
  - The `Pointer` resource holds the window position and whether it is
    pressed.
  - A pure `GestureTracker`, fed each frame's contacts (the mouse button
    or the touches), gives `Tap`, `Drag` and pinch `Zoom` gestures, sent as
    `PointerGesture` messages. The mouse wheel gives `Zoom` too.
  - A tap is a press and release within 8 logical pixels and half a
    second (ASSUMPTION, both numbers).
  - A window position maps to the canvas through step 15's `CanvasFit`,
    then to the world through the world camera's position and scale.
- **Strategic view** (`render/strategic.rs`). It shows outside the title
  and the editor. Step 18 will zoom into the town at `Place`.
  - A drag pans, clamped to the map.
  - The wheel or a pinch zooms.
  - A tap on a dot selects that place. The hit radius is 22 logical
    pixels, so a finger can hit it. A tap elsewhere clears the selection.
- **Placeholder HUD** (bevy_ui, on the screen camera): where the party is,
  the selected place and its region, and a line on how to pan and zoom.
- **Leaving the title.** The title says "Tap to begin". A tap, a click,
  Enter or Space leaves it. The mode then follows the core, and the start
  is `Place`.

## Not in this step

- Travel on screen and the date (step 17).
- The town view (step 18).
- The true-terrain bake.
- Streaming the pieces in and out. All nine pieces are resident, about
  25 MB of texture.

## Done when

You can pan the Neck and click a place, on desktop and on a phone.

Checkpoint: the map and dots are done, and input comes next.

## Plan

1. `varif_core::layout` (moved from varif-gui, with tests); varif-gui uses
   it.
2. `CanvasSize` in `render/camera.rs`: a resizable canvas, with tests.
3. `render/strategic.rs`, pure parts first:
   - cutting into pieces;
   - the third-size shrink;
   - map ↔ world;
   - road segments;
   - zoom about a point;
   - the camera clamp.
4. The map in the app: the pieces, the overview, dots, roads and the
   party, centred on the party. Checkpoint.
5. `input.rs`: `GestureTracker` tests, then the Bevy systems.
6. Pan, zoom, select and the HUD; leaving the title.
7. The workspace tests, `check-data`, a web build in the browser pane, and a
   PR.

## Found

- **The map's real scale is about 2.6 map pixels per league, not 3.2.**
  The design's 3.2 came from three hand-measured roads. `MapLayout`
  measures across every road with both ends placed and gets about 2.6.
  - A place left out of the layout is put that far from a neighbour.
  - The layout test measures the scale the same way, so it doesn't depend
    on either number.
- **The start is a place with sites,** so leaving the title goes to
  `Place`, not `Strategic`. The strategic view therefore shows in every
  mode after the title, until step 18 gives `Place` its own close zoom.
- **The tap that leaves the title** would also land on the map the next
  frame, because messages last two frames. Laying out the map clears the
  waiting gestures first.
- **Picking cannot use `Camera::viewport_to_world_2d` in a headless test,**
  because the camera's viewport is only computed by the render plugins. The
  conversion is therefore done by hand:
  - `CanvasFit` takes the window position to the canvas;
  - `canvas_to_world` takes the canvas position to the world, with the
    camera's rounded position and its scale.

  This is the same orthographic maths, and it is tested.
- **`MapLayout` moved into varif-core** (`git mv`, so its history
  follows). varif-gui imports it from there and is otherwise unchanged.
  The rules still never read it.
- **A click can press and release between two frames.** A browser's quick
  click does this, and so can a quick tap. Bevy then shows the button as
  just pressed but no longer pressed, so the tap was lost. A press now
  counts for the frame it began in, whether it is a mouse button or a
  touch. There is a test for it.
- **A phone stretches the map, and drag and pinch do nothing.** The
  canvas image is created at 480 × 270. Turning it upright with
  `Image::resize` changes the sprite's shape, but Bevy has already taken
  the image's bytes, so the GPU texture stays 480 × 270 and the portrait
  sprite stretches it. The camera also reads the asset event a stage too
  early to adopt the new size. Replacing the image, and fixing the
  projection to the canvas, shows 360 × 640 world units on an upright
  phone.
  - `touch-action` is not inherited. It was set on the page, not on the
    canvas, so the browser kept the drag and the pinch. A tap still got
    through, which is why the title could be left. It is now on the canvas.
  - The web build was Bevy's full default, 3D and audio included. The
    copy on GitHub Pages is 46 MB. Without 3D and audio it is 38 MB,
    about 12 MB gzipped. A phone still compiles that before the first
    frame, so the wait gets shorter and does not go away. Bevy's 2D
    feature still links gizmos, post-processing and the asset stack.
  - A portrait browser window of this build shows a 5 × 5 marker, and a
    touch drag and a pinch both move the map.
- **The web build in the browser pane** draws the map, the dots, the lines,
  the party's marker and the HUD after a click on the title. Pan, zoom and
  select could not be checked there, though.
  - The pane was hidden, so the page ran as a background page.
    `requestAnimationFrame` fired once in several seconds, so Bevy only
    stepped when an input event arrived.
  - The headless tests cover tap, drag, zoom and selection end to end from
    `PointerGesture`. The phone check after merging is the real test.
