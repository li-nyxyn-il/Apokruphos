# Step 65: Strategy view

Pixel Vista 3D roadmap step 65: **Strategy view** — the generated world under an
orthographic top-down camera at 3 fixed zoom tiers, with road, place and token
overlays, and the painted parchment map (`strategic.rs`) as a toggle. Replaces
`view2d/strategic_view.rs` in `--view 3d` (while leaving `view2d` intact until
step 72).

Spec: §5.1 ("Strategy: Orthographic top-down at 3 fixed zoom tiers"), §5.7
("pixel-stable, because ortho is fixed; overlays: roads (`road_raster`), places
(`map_layout.ron`) and tokens as small meshes; the painted map (`strategic.rs`)
stays as a toggle"), D11 (rendering only reads the world; never applies a
command directly).

Done when: You can pan the Neck and pick a place, as today.

## Zoom tiers and orthographic camera

- Three fixed orthographic zoom tiers (`StrategyZoom`, PLACEHOLDER ratios):
  - `Close`: `0.5` map pixels per canvas pixel (`744 m/px`, showing `320 × 180`
    map px = `476 × 268 km`, valley / slice-road scale).
  - `Regional` (default): `1.0` map pixel per canvas pixel (`1,488 m/px`,
    showing `640 × 360` map px = `952 × 536 km`, matching 2D `MapZoom::Map`).
  - `Overview`: `3.0` map pixels per canvas pixel (`4,464 m/px`, showing
    `1,920 × 1,080` map px = `2,857 × 1,607 km`, the whole Neck, matching 2D
    `MapZoom::Overview`).
- The 3D `WorldCamera` looks straight down (`-Y`, north `-Z` up) using
  `Projection::Orthographic` fixed to `guard.image_size(canvas.0)` so each art
  pixel covers one exact `zoom.metres_per_pixel()` square.
- Camera centre is kept in map coordinates (`[0..2770, 0..2316]`) and snapped
  to whole canvas pixels (`(centre / map_scale).round() * map_scale`) with
  `CanvasSubPixel(Vec2::ZERO)`. A still strategy camera writes nothing and is
  pixel-stable across all three tiers.
- When strategy view is active, `rig::steer_rig`, `ground::walk_the_road` and
  `rig::place_camera` pause; leaving strategy view restores the perspective rig
  and near/far explore meshes cleanly.

## Terrain and overlays

- **Strategy terrain (`StrategyTerrain`).** Built once per `WorldGeneration` on
  `AsyncComputeTaskPool` from the active `Ground` (`WorldGen::maps` +
  `ground_height_coarse` + `biome_of`) across the full `2770 × 2316` strategic
  map at `STRATEGY_TERRAIN_STEP = 12` map cells (PLACEHOLDER, flat without
  planet-curvature drop so ortho depth stays tight), drawn with
  `SurfaceMaterial` (palette-indexed biome colours and sun-banded relief). Near
  and far explore meshes hide while strategy view is active.
- **Roads (`StrategyRoadMesh`).** One merged 3D ribbon mesh using
  `SurfaceMaterial` (`SURFACE_ID_ROAD`), taking the shaped polyline from
  `road_raster::RoadNet` (`gen.roads.line(...)`) wherever a road has a shape
  and falling back to a straight segment between its `map_layout.ron` endpoints
  otherwise. Rebuilt on zoom/layout/world change so road width stays constant in
  canvas pixels across all 3 tiers.
- **Place tokens (`StrategyPlaceToken(PlaceId)`).** Small faceted 3D stone-pin
  meshes at each place's `map_layout.ron` position, scaled by
  `zoom.metres_per_pixel()` to keep a constant canvas-pixel size. Distinct
  `SurfaceObjectId` per place gives crisp 1 px ID outlines; the selected place
  switches to the `"Star Gold"` mesh.
- **Party token (`StrategyPartyToken`).** Small taller 3D crimson obelisk mesh
  (`"Cloak Bright"`) following `PlaybackQueue`'s shown spot (or `GameWorld`'s
  party/journey position, tracing `RoadLine` when on a shaped road).
- **Post-process and effects.** `post.rs` detects orthographic views
  (`clip_from_view.w_axis.w ≈ 1`) so token/road ID outlines stay crisp without
  slope depth noise or 5 km fadeout; `effects.rs` clears distance haze and
  ground-level volumetric effects (fog, fires, smoke) while strategy view is
  active.

## Painted parchment map toggle

- `StrategyView.parchment` toggles between the 3D orthographic world (default)
  and the painted map (`strategic.rs`: 9 `MapPiece` tiles + 1 `OverviewPiece`
  plus place/party marks) via `P` or the top-right `"Parchment"` / `"3D map"`
  button.
- Drawn on a dedicated `PARCHMENT_LAYER` by `ParchmentCamera` (`Camera2d`,
  active only when `strategy.active && strategy.parchment`, rendering into
  `PixelCanvas` while `WorldCamera.is_active` is `false`), so the painted art
  bypasses the 3D surface LUT and sky composite and draws 1:1 on the pixel
  canvas while sharing the exact same `StrategyView` centre, 3 zoom tiers,
  panning, place picking and HUD.

## Shared layout and controls

- `GameLayout`, `LayoutFile` and `watch_layout_file` move from
  `render::view2d::strategic_view` to `render::strategic` (re-exported in
  `view2d::strategic_view` so 2D view and `main.rs` are unaffected).
- Controls in strategy view: drag (or WASD / Arrow keys) to pan across the Neck,
  scroll / pinch (or `+`/`-`) to step between the 3 fixed zoom tiers about the
  pointer, tap a place to update `SelectedPlace` (within `HIT_RADIUS`), `P` or
  the toggle button for parchment, and `M` or the HUD `"Map"` button to toggle
  strategy view from a town.

## Tests

- 3 fixed zoom tiers (`Close`, `Regional`, `Overview`), zoom-about-pointer, and
  whole-canvas-pixel camera snapping (still strategy camera writes nothing).
- Panning across the Neck (drag and clamping) and picking a place / clearing
  selection / ignoring taps on HUD panels or encounter cards.
- Road overlay uses `road_raster::RoadLine` waypoints for shaped roads and
  layout endpoints for unshaped roads, and stays constant width across tiers.
- Place tokens and party token track `GameLayout` / live `LayoutFile` edits and
  `PlaybackQueue` / `GameWorld` journeys.
- Painted parchment toggle switches `WorldCamera` / `ParchmentCamera` cleanly,
  swaps `MapPiece` / `OverviewPiece`, and preserves centre, zoom and selection.
- Explore <-> strategy round-trip restores perspective projection and explore
  terrain visibility, and leaves `GameWorld` untouched (D11).
