//! The 3D strategy view (Pixel Vista roadmap step 65, spec §5.1 and §5.7):
//! the generated world under an orthographic top-down camera at 3 fixed zoom
//! tiers, with road (`road_raster`), place (`map_layout.ron`) and party token
//! meshes, plus the painted parchment map (`strategic.rs`) as a toggle.
//!
//! - **Three fixed zoom tiers ([`StrategyZoom`]).** `Close` (0.5 map px per
//!   canvas px, 744 m/px), `Regional` (1.0, 1,488 m/px, default — matching 2D
//!   `MapZoom::Map`) and `Overview` (3.0, 4,464 m/px, the whole Neck —
//!   matching 2D `MapZoom::Overview`). The camera snaps to whole canvas pixels
//!   with zero sub-pixel slide, so a still strategy view is pixel-stable.
//! - **Overlays.** Roads come from [`varif_core::RoadNet`] (`road_raster`)
//!   wherever a road has a shape, falling back to straight lines between
//!   `map_layout.ron` places otherwise. Places and the party are small 3D
//!   faceted meshes using [`SurfaceMaterial`] and distinct
//!   [`SurfaceObjectId`]s so the ID pass outlines them cleanly in palette.
//! - **Painted map toggle.** Pressing `P` or tapping the `"Parchment"` button
//!   swaps to the painted map pieces of [`crate::render::strategic`] on a
//!   dedicated render layer ([`PARCHMENT_LAYER`]) drawn directly into the
//!   pixel canvas so the painted art bypasses the 3D surface LUT and sky
//!   composite while sharing the exact same pan, 3 zoom tiers, picking and HUD.
//! - **Read-only (D11).** Rendering only reads `GameWorld`; place picking only
//!   updates `SelectedPlace`, and travel commands stay in `TravelPlugin`.

use std::f32::consts::FRAC_PI_2;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{
    CameraProjection, ClearColorConfig, OrthographicProjection, Projection, RenderTarget,
    ScalingMode,
};
use bevy::ecs::system::SystemParam;
use bevy::mesh::Indices;
use bevy::prelude::*;
use bevy::render::render_resource::PrimitiveTopology;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use bevy::window::PrimaryWindow;
use varif_core::{
    biome_of, ground_height_coarse, PlaceId, RoadLine, RoadNet, World as VarifWorld, WorldCell,
    WorldGen, CELLS_PER_MAP_CELL, MAP_HEIGHT, MAP_WIDTH, STEP_METRES, SUB_STEPS,
};

use super::far::FarLevel;
use super::ground::{to_bevy_mesh, Ground, GroundOrigin, TerrainChunk, TerrainMaterial};
use super::surface::{
    pack_surface_vertex, SurfaceObjectId, SURFACE_ID_GROUND, SURFACE_ID_ROAD, SURFACE_ID_WATER,
};
use super::terrain::{TerrainColours, TerrainMesh, CELL_METRES};
use crate::game::playback::{PlaybackQueue, Shown, Spot};
use crate::game::travel::{HudNote, MapOpen, SelectedPlace};
use crate::game::{GameWorld, Mode, WorldGeneration};
use crate::input::PointerGesture;
use crate::render::camera::{
    fit_projection, projection_matches, CanvasFit, CanvasGuard, CanvasSize, CanvasSubPixel,
    PixelCanvas, WorldCamera,
};
use crate::render::hud::{on_panel, BlocksTaps, BUTTON, INK, PANEL};
use crate::render::palette::Palette;
use crate::render::strategic::{
    cut_into_pieces, decode_picture, map_to_world, nearest_within, rect_centre, segment,
    shrink_nearest, zoom_about, GameLayout, MAP_PICTURE, MAP_SIZE, OVERVIEW_SHRINK, PIECE_SIDE,
};

/// Render layer for the painted parchment map toggle, kept separate from
/// `WORLD_LAYER` (0) and `SCREEN_LAYER` (1).
pub const PARCHMENT_LAYER: usize = 2;

/// World metres along one side of a single map pixel (`744 * 2.0 = 1,488 m`).
pub const MAP_CELL_METRES: f32 = CELLS_PER_MAP_CELL as f32 * CELL_METRES;

/// Centre of the strategic map in map pixels, used as the local mesh anchor
/// for whole-map meshes so vertex positions stay symmetric around zero.
pub const MAP_CENTRE: Vec2 = Vec2::new(MAP_WIDTH as f32 / 2.0, MAP_HEIGHT as f32 / 2.0);

/// Map pixels between vertices of the coarse strategy terrain mesh.
/// PLACEHOLDER: 12 map px (~17.8 km per quad, 232 × 194 vertices across the
/// full continent, built once in background per world generation).
pub const STRATEGY_TERRAIN_STEP: u32 = 12;

/// Coarse height-sampling level for the strategy terrain mesh (matching the
/// coarsest far-vista level so macro relief is consistent).
pub const STRATEGY_HEIGHT_LEVEL: u32 = 11;

/// Horizontal slope exaggeration for strategy terrain normals so ridges read
/// clearly in sun-banded top-down lighting. PLACEHOLDER.
pub const STRATEGY_RELIEF_NORMAL_SCALE: f32 = 3.0;

/// Orthographic camera altitude above sea level, in metres: safely above the
/// 8,000 m peak height and all strategy overlays.
pub const STRATEGY_CAMERA_Y: f32 = 10_000.0;

/// Orthographic camera far clip distance, in metres.
pub const STRATEGY_CAMERA_FAR: f32 = 20_000.0;

/// Layer elevations for 3D overlays under the top-down orthographic camera
/// (no perspective parallax, guaranteed draw order above 8,000 m terrain).
pub const STRATEGY_ROAD_Y: f32 = 8_200.0;
pub const STRATEGY_PLACE_Y: f32 = 8_400.0;
pub const STRATEGY_PARTY_Y: f32 = 8_600.0;

/// Road ribbon width in art canvas pixels across all 3 zoom tiers. PLACEHOLDER.
pub const STRATEGY_ROAD_WIDTH_PX: f32 = 2.0;

/// Place token footprint radius in art canvas pixels across all 3 zoom tiers.
/// PLACEHOLDER.
pub const PLACE_TOKEN_RADIUS_PX: f32 = 3.0;

/// Party token footprint radius in art canvas pixels across all 3 zoom tiers.
/// PLACEHOLDER.
pub const PARTY_TOKEN_RADIUS_PX: f32 = 4.5;

/// Vertical scale of the 3D token meshes, in metres (fits cleanly between
/// overlay planes without z-fighting).
const TOKEN_HEIGHT_METRES: f32 = 40.0;

/// Surface object ID for the party token (`SURFACE_ID_OBJECT_BASE = 256`).
pub const SURFACE_ID_STRATEGY_PARTY: u16 = 511;

/// First surface object ID for place tokens (`base + place.index()`).
pub const SURFACE_ID_STRATEGY_PLACE_BASE: u16 = 512;

/// How close to a place a tap must land, in logical screen pixels: about a
/// fingertip, matching `view2d::strategic_view::HIT_RADIUS`.
pub const HIT_RADIUS: f32 = 22.0;

/// Keyboard pan speed in canvas pixels per second while holding WASD / arrows
/// in strategy view. PLACEHOLDER.
pub const KEY_PAN_CANVAS_PX_PER_SEC: f32 = 240.0;

/// The three fixed orthographic zoom tiers of the strategy view (spec §5.1,
/// §5.7). Every tier locks world metres per canvas pixel so still frames and
/// pans on whole canvas pixels stay pixel-stable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StrategyZoom {
    /// Closest tier: 0.5 map px / canvas px (744 m/px, ~476 × 268 km).
    /// PLACEHOLDER.
    Close,
    /// Middle tier (default): 1.0 map px / canvas px (1,488 m/px, ~952 × 536 km),
    /// matching 2D `MapZoom::Map` 1:1. PLACEHOLDER.
    #[default]
    Regional,
    /// Furthest tier: 3.0 map px / canvas px (4,464 m/px, ~2,857 × 1,607 km),
    /// the whole Neck, matching 2D `MapZoom::Overview` 1:1. PLACEHOLDER.
    Overview,
}

impl StrategyZoom {
    /// All three fixed zoom tiers, closest to furthest.
    pub const ALL: [StrategyZoom; 3] = [
        StrategyZoom::Close,
        StrategyZoom::Regional,
        StrategyZoom::Overview,
    ];

    /// Map pixels (strategic-map cells) covered by one canvas art pixel.
    pub const fn map_scale(self) -> f32 {
        match self {
            StrategyZoom::Close => 0.5,
            StrategyZoom::Regional => 1.0,
            StrategyZoom::Overview => OVERVIEW_SHRINK as f32,
        }
    }

    /// World metres covered by one canvas art pixel.
    pub const fn metres_per_pixel(self) -> f32 {
        self.map_scale() * MAP_CELL_METRES
    }

    /// One tier closer, clamped at [`StrategyZoom::Close`].
    pub const fn closer(self) -> Self {
        match self {
            StrategyZoom::Close | StrategyZoom::Regional => StrategyZoom::Close,
            StrategyZoom::Overview => StrategyZoom::Regional,
        }
    }

    /// One tier further out, clamped at [`StrategyZoom::Overview`].
    pub const fn further(self) -> Self {
        match self {
            StrategyZoom::Close => StrategyZoom::Regional,
            StrategyZoom::Regional | StrategyZoom::Overview => StrategyZoom::Overview,
        }
    }
}

/// State of the 3D strategy view: whether it is active, where it looks on the
/// Neck (in map pixel coordinates, `+x` east, `+y` south), its fixed zoom
/// tier, and whether the painted parchment map toggle is on.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct StrategyView {
    /// True while the orthographic strategy view controls the camera.
    pub active: bool,
    /// Camera centre in map pixels (`[0..2770, 0..2316]`), before snapping.
    pub centre: Vec2,
    /// Active fixed orthographic zoom tier.
    pub zoom: StrategyZoom,
    /// True when showing the painted parchment map (`strategic.rs`) in place
    /// of the 3D orthographic world.
    pub parchment: bool,
    /// Manual open flag for standalone 3D sessions without `State<Mode>` or
    /// when toggled via `M` outside a town.
    pub manual_open: bool,
}

impl Default for StrategyView {
    fn default() -> Self {
        Self {
            active: false,
            centre: MAP_CENTRE,
            zoom: StrategyZoom::default(),
            parchment: false,
            manual_open: false,
        }
    }
}

/// Each place's map pixel position (`+x` east, `+y` south), by `PlaceId` index.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct StrategySpots(pub Vec<Vec2>);

impl StrategySpots {
    /// The map pixel position of `place`.
    pub fn of(&self, place: PlaceId) -> Vec2 {
        self.0[place.index()]
    }
}

/// Marker for the whole-Neck coarse 3D strategy terrain mesh.
#[derive(Component)]
pub struct StrategyTerrain;

/// Marker for the merged 3D road ribbon mesh (`road_raster` + layout fallback).
#[derive(Component)]
pub struct StrategyRoadMesh;

/// Marker for a place's 3D token mesh.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StrategyPlaceToken(pub PlaceId);

/// Marker for the party's 3D token mesh.
#[derive(Component)]
pub struct StrategyPartyToken;

/// Marker for the 2D camera drawing the painted parchment map toggle into the
/// pixel canvas when `StrategyView.parchment` is on.
#[derive(Component)]
pub struct ParchmentCamera;

/// Marker for a full-resolution painted parchment tile (`PARCHMENT_LAYER`).
#[derive(Component)]
pub struct ParchmentMapPiece;

/// Marker for the shrunk painted parchment overview (`PARCHMENT_LAYER`).
#[derive(Component)]
pub struct ParchmentOverviewPiece;

/// Marker for a place dot drawn on the painted parchment layer.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParchmentPlaceDot(pub PlaceId);

/// Marker for a road line drawn on the painted parchment layer.
#[derive(Component)]
pub struct ParchmentRoadLine;

/// Marker for the party dot drawn on the painted parchment layer.
#[derive(Component)]
pub struct ParchmentPartyMarker;

/// Marker for a parchment mark that keeps its size in canvas pixels at every
/// zoom tier.
#[derive(Component)]
pub struct ParchmentKeepsSize;

/// Marker for a parchment road line that keeps its width in canvas pixels at
/// every zoom tier.
#[derive(Component)]
pub struct ParchmentKeepsWidth;

/// Top-left status text in the 3D view.
#[derive(Component)]
pub struct StrategyHud;

/// Top-right button that toggles the painted parchment map in strategy view.
#[derive(Component)]
pub struct ParchmentToggleButton;

/// Label text inside [`ParchmentToggleButton`].
#[derive(Component)]
pub struct ParchmentToggleLabel;

/// Shared 3D meshes for place and party tokens.
#[derive(Resource, Clone)]
pub(crate) struct StrategyTokenMeshes {
    place_normal: Handle<Mesh>,
    place_selected: Handle<Mesh>,
    party: Handle<Mesh>,
}

/// Tracks the background build and spawned entity of [`StrategyTerrain`].
#[derive(Resource, Default)]
pub struct StrategyTerrainState {
    built_for: Option<u32>,
    building: Option<(u32, Task<TerrainMesh>)>,
    entity: Option<Entity>,
}

/// Tracks what `StrategySpots`, roads, tokens and parchment assets were built for.
#[derive(Resource, Default)]
pub(crate) struct StrategyOverlayState {
    built_generation: Option<u32>,
    road_zoom: Option<StrategyZoom>,
    parchment_spawned: bool,
    parchment_marks_generation: Option<u32>,
    hud_spawned: bool,
    cleared_title_gestures: bool,
}

// --- Pure coordinate and projection helpers ----------------------------------

/// Clamps a map pixel coordinate onto the strategic map `[0..MAP_WIDTH, 0..MAP_HEIGHT]`.
pub fn clamp_map(map: Vec2) -> Vec2 {
    map.clamp(Vec2::ZERO, Vec2::new(MAP_WIDTH as f32, MAP_HEIGHT as f32))
}

/// Camera centre in map pixels, snapped to whole canvas pixels for `zoom`.
pub fn snapped_map_centre(view: &StrategyView) -> Vec2 {
    let scale = view.zoom.map_scale();
    (view.centre / scale).round() * scale
}

/// Converts a shown-canvas pixel `(x, y)` (top-left origin, `+x` right, `+y`
/// down) into map pixel coordinates for a strategy camera at `camera_map` and
/// `map_scale` map pixels per canvas pixel.
pub fn canvas_to_map(canvas_at: Vec2, canvas: UVec2, camera_map: Vec2, map_scale: f32) -> Vec2 {
    let from_centre = canvas_at - canvas.as_vec2() / 2.0;
    camera_map + from_centre * map_scale
}

/// Converts a [`WorldCell`] into continuous map pixel coordinates (`+x` east,
/// `+y` south), inverting [`varif_core::map_cell_centre`].
pub fn world_cell_to_map(cell: WorldCell) -> Vec2 {
    Vec2::new(
        ((cell.x as f64 - f64::from(CELLS_PER_MAP_CELL) * 0.5) / f64::from(CELLS_PER_MAP_CELL))
            as f32,
        ((cell.y as f64 - f64::from(CELLS_PER_MAP_CELL) * 0.5) / f64::from(CELLS_PER_MAP_CELL))
            as f32,
    )
}

/// Converts map pixel coordinates `(mx, my)` into floating-origin 3D world
/// metres `(x, y, z)` relative to `origin` (`f64` subtraction keeps precision
/// across the 4,122 km map).
pub fn map_to_world_pos(map: Vec2, y: f32, origin: GroundOrigin) -> Vec3 {
    let corner = origin.0.origin();
    let cell_m = f64::from(CELL_METRES);
    let map_m = f64::from(MAP_CELL_METRES);
    let half_cell = f64::from(CELLS_PER_MAP_CELL) * 0.5 + 0.5;
    let abs_x = f64::from(map.x) * map_m + half_cell * cell_m;
    let abs_z = f64::from(map.y) * map_m + half_cell * cell_m;
    let origin_x = f64::from(corner.x) * cell_m;
    let origin_z = f64::from(corner.y) * cell_m;
    Vec3::new((abs_x - origin_x) as f32, y, (abs_z - origin_z) as f32)
}

/// The top-down orthographic projection for the 3D world camera on a canvas
/// of `shown` pixels with `guard`, at `zoom`.
pub fn strategy_projection(
    shown: UVec2,
    guard: CanvasGuard,
    zoom: StrategyZoom,
) -> OrthographicProjection {
    let image = guard.image_size(shown).as_vec2();
    let mut ortho = OrthographicProjection {
        scaling_mode: ScalingMode::Fixed {
            width: image.x,
            height: image.y,
        },
        scale: zoom.metres_per_pixel(),
        near: 0.0,
        far: STRATEGY_CAMERA_FAR,
        ..OrthographicProjection::default_3d()
    };
    CameraProjection::update(&mut ortho, image.x, image.y);
    ortho
}

/// Camera rotation looking straight down (`-Y`) with north (`-Z`) up and
/// east (`+X`) right.
pub fn top_down_rotation() -> Quat {
    Quat::from_rotation_x(-FRAC_PI_2)
}

/// Interpolates a point along a polyline by normalized distance `fraction` in
/// `0.0..=1.0`.
pub fn point_along_polyline(points: &[Vec2], fraction: f32) -> Vec2 {
    if points.is_empty() {
        return Vec2::ZERO;
    }
    if points.len() == 1 {
        return points[0];
    }
    let fraction = fraction.clamp(0.0, 1.0);
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    if total <= f32::EPSILON {
        return points[0];
    }
    let target = total * fraction;
    let mut covered = 0.0;
    for pair in points.windows(2) {
        let len = pair[0].distance(pair[1]);
        if covered + len >= target && len > f32::EPSILON {
            let t = ((target - covered) / len).clamp(0.0, 1.0);
            return pair[0].lerp(pair[1], t);
        }
        covered += len;
    }
    *points.last().unwrap()
}

/// Map pixel coordinates of a [`RoadLine`] from `road_raster`, oriented from
/// `from_key` to `to_key`.
pub fn road_line_map_points(line: &RoadLine, from_key: &str) -> Vec<Vec2> {
    let mut pts: Vec<Vec2> = line.points.iter().copied().map(world_cell_to_map).collect();
    if line.from != from_key {
        pts.reverse();
    }
    pts
}

/// Every road of `world` as `(is_shaped, map_points)`: uses `road_raster`
/// (`RoadNet`) when shaped, falling back to a straight line between `spots`.
pub fn road_polylines(
    world: &VarifWorld,
    spots: &StrategySpots,
    roads: Option<&RoadNet>,
) -> Vec<(bool, Vec<Vec2>)> {
    world
        .roads
        .iter()
        .map(|road| {
            let shaped = roads.and_then(|net| {
                let a = world.place(road.a)?;
                let b = world.place(road.b)?;
                let line = net.line(&a.key, &b.key)?;
                let pts = road_line_map_points(line, &a.key);
                (pts.len() >= 2).then_some(pts)
            });
            match shaped {
                Some(pts) => (true, pts),
                None => (false, vec![spots.of(road.a), spots.of(road.b)]),
            }
        })
        .collect()
}

/// Map pixel position of a [`Spot`]: on a place dot, or along the road's
/// `RoadLine` (when shaped) or straight line (when unshaped).
pub fn spot_map_point(
    spot: Spot,
    world: &VarifWorld,
    spots: &StrategySpots,
    roads: Option<&RoadNet>,
) -> Vec2 {
    match spot {
        Spot::Place(place) => spots.of(place),
        Spot::Road { from, to, fraction } => {
            if let Some(pts) = roads.and_then(|net| {
                let a = world.place(from)?;
                let b = world.place(to)?;
                let line = net.line(&a.key, &b.key)?;
                let pts = road_line_map_points(line, &a.key);
                (pts.len() >= 2).then_some(pts)
            }) {
                point_along_polyline(&pts, fraction)
            } else {
                spots.of(from).lerp(spots.of(to), fraction.clamp(0.0, 1.0))
            }
        }
    }
}

/// Map pixel position of the party directly from `world`.
pub fn party_map_point(world: &VarifWorld, spots: &StrategySpots, roads: Option<&RoadNet>) -> Vec2 {
    let spot = match world.journey {
        Some(journey) => {
            let length = journey.length.leagues();
            let fraction = if length > 0.0 {
                (journey.walked.leagues() / length) as f32
            } else {
                0.0
            };
            Spot::Road {
                from: journey.from,
                to: journey.to,
                fraction: fraction.clamp(0.0, 1.0),
            }
        }
        None => Spot::Place(world.party_at),
    };
    spot_map_point(spot, world, spots, roads)
}

/// Whether the 3D view should show the strategy map given the game mode,
/// playback busy state, `MapOpen` toggle, and standalone `manual_open`.
pub fn strategy_should_be_active(
    mode: Option<Mode>,
    world: Option<&VarifWorld>,
    busy: bool,
    map_open: bool,
    manual_open: bool,
) -> bool {
    match mode {
        Some(Mode::Title | Mode::Editor) => false,
        Some(Mode::Strategic | Mode::Camp) => true,
        Some(Mode::Place) => {
            let has_grid = world.is_some_and(|w| {
                w.place(w.party_at)
                    .is_some_and(|place| place.grid.is_some())
            });
            busy || map_open || !has_grid
        }
        None => manual_open || map_open,
    }
}

/// Status HUD text for the 3D view.
pub fn strategy_hud_text(
    world: &VarifWorld,
    shown: &Shown,
    selected: Option<PlaceId>,
    note: Option<&str>,
    strategy_active: bool,
    parchment: bool,
) -> String {
    let name = |place: PlaceId| world.place(place).map_or("?", |p| p.name.as_str());
    let site = |place: PlaceId| {
        let site = world
            .party_site
            .filter(|_| !strategy_active && place == world.party_at)?;
        let site = world.place(place)?.site(site)?;
        Some(format!(", {}", site.name))
    };
    let moment = shown.moment;
    let mut lines = vec![
        match shown.spot {
            Spot::Road { from, to, .. } => {
                format!("On the road from {} to {}", name(from), name(to))
            }
            Spot::Place(place) => {
                format!("At {}{}", name(place), site(place).unwrap_or_default())
            }
        },
        format!("{}, {:02}:{:02}", moment.date, moment.hour, moment.minute),
    ];
    if let Some(place) = selected.and_then(|id| world.place(id)) {
        let region = place
            .region
            .as_ref()
            .and_then(|key| world.region(key))
            .map(|region| format!(", {}", region.name))
            .unwrap_or_default();
        lines.push(format!("Selected: {}{region}", place.name));
    }
    lines.extend(note.map(str::to_string));
    let hint = if strategy_active {
        if parchment {
            "Drag to pan. Scroll or pinch to zoom. Tap a place. P for 3D map."
        } else {
            "Drag to pan. Scroll or pinch to zoom. Tap a place. P for parchment."
        }
    } else {
        "W/S to walk. Click to look round, Esc for the cursor. V for view. M for map."
    };
    lines.push(hint.to_string());
    lines.join("\n")
}

// --- Mesh builders (SurfaceMaterial, palette-indexed) ------------------------

/// Builds the whole-continent coarse strategy terrain mesh from `gen`,
/// flat (no planet-curvature drop) and centred on [`MAP_CENTRE`].
pub fn mesh_strategy_terrain(gen: &WorldGen, colours: &TerrainColours) -> TerrainMesh {
    let step = STRATEGY_TERRAIN_STEP;
    let cols = MAP_WIDTH.div_ceil(step) as usize;
    let rows = MAP_HEIGHT.div_ceil(step) as usize;
    let nx = cols + 1;
    let ny = rows + 1;

    let mut xs = Vec::with_capacity(nx);
    for i in 0..nx {
        xs.push(((i as u32) * step).min(MAP_WIDTH));
    }
    let mut ys = Vec::with_capacity(ny);
    for j in 0..ny {
        ys.push(((j as u32) * step).min(MAP_HEIGHT));
    }

    let metres = |sub: i32| (sub as f32 / SUB_STEPS as f32 * STEP_METRES as f32).max(0.0);
    let mut heights = Vec::with_capacity(nx * ny);
    for &my in &ys {
        for &mx in &xs {
            let cell = WorldCell::new(
                mx as i32 * CELLS_PER_MAP_CELL,
                my as i32 * CELLS_PER_MAP_CELL,
            );
            let sub = ground_height_coarse(gen.seed, &gen.maps, cell, STRATEGY_HEIGHT_LEVEL);
            heights.push(metres(sub));
        }
    }

    let pos = |i: usize, j: usize| -> [f32; 3] {
        [
            (xs[i] as f32 - MAP_CENTRE.x) * MAP_CELL_METRES,
            heights[j * nx + i],
            (ys[j] as f32 - MAP_CENTRE.y) * MAP_CELL_METRES,
        ]
    };

    let mut mesh = TerrainMesh::default();
    let quad_count = cols * rows;
    mesh.positions.reserve(quad_count * 4);
    mesh.normals.reserve(quad_count * 4);
    mesh.colours.reserve(quad_count * 4);
    mesh.surface_ids.reserve(quad_count * 4);
    mesh.flags.reserve(quad_count * 4);
    mesh.indices.reserve(quad_count * 6);

    for j in 0..rows {
        for i in 0..cols {
            let c = [pos(i, j), pos(i + 1, j), pos(i + 1, j + 1), pos(i, j + 1)];
            let normal = exaggerated_quad_normal(&c, STRATEGY_RELIEF_NORMAL_SCALE);
            let mid_x = (xs[i] + xs[i + 1]) as i32 / 2;
            let mid_y = (ys[j] + ys[j + 1]) as i32 / 2;
            let mid_cell = WorldCell::new(mid_x * CELLS_PER_MAP_CELL, mid_y * CELLS_PER_MAP_CELL);
            let (colour, surface_id) = if ground_height_coarse(
                gen.seed,
                &gen.maps,
                mid_cell,
                STRATEGY_HEIGHT_LEVEL,
            ) <= 0
            {
                (colours.water, SURFACE_ID_WATER)
            } else {
                let colour = biome_of(gen.seed, mid_cell, &gen.maps)
                    .and_then(|biome| colours.biomes.get(biome).copied())
                    .unwrap_or(colours.unpainted);
                (colour, SURFACE_ID_GROUND)
            };
            let base = mesh.positions.len() as u32;
            for corner in c {
                mesh.positions.push(corner);
                mesh.normals.push(normal);
                mesh.colours.push(colour);
                mesh.surface_ids.push(surface_id);
                mesh.flags.push(0);
            }
            mesh.indices
                .extend([base, base + 3, base + 2, base, base + 2, base + 1]);
        }
    }
    mesh
}

fn exaggerated_quad_normal(c: &[[f32; 3]; 4], relief_scale: f32) -> [f32; 3] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let a = cross(sub(c[3], c[0]), sub(c[2], c[0]));
    let b = cross(sub(c[2], c[0]), sub(c[1], c[0]));
    let v = [
        (a[0] + b[0]) * relief_scale,
        a[1] + b[1],
        (a[2] + b[2]) * relief_scale,
    ];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= f32::EPSILON {
        [0.0, 1.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

/// Builds one merged 3D horizontal ribbon mesh for every road polyline,
/// centred on [`MAP_CENTRE`], at `width_metres` width.
pub fn build_road_ribbon_mesh(
    polylines: &[(bool, Vec<Vec2>)],
    width_metres: f32,
    shaped_colour: u8,
    fallback_colour: u8,
) -> TerrainMesh {
    let half = width_metres * 0.5;
    let mut mesh = TerrainMesh::default();
    let to_xz = |p: Vec2| (p - MAP_CENTRE) * MAP_CELL_METRES;

    let mut push_quad = |corners: [[f32; 3]; 4], colour: u8| {
        let base = mesh.positions.len() as u32;
        for corner in corners {
            mesh.positions.push(corner);
            mesh.normals.push([0.0, 1.0, 0.0]);
            mesh.colours.push(colour);
            mesh.surface_ids.push(SURFACE_ID_ROAD);
            mesh.flags.push(0);
        }
        mesh.indices
            .extend([base, base + 3, base + 2, base, base + 2, base + 1]);
    };

    for (shaped, points) in polylines {
        let colour = if *shaped {
            shaped_colour
        } else {
            fallback_colour
        };
        for pair in points.windows(2) {
            let a = to_xz(pair[0]);
            let b = to_xz(pair[1]);
            let d = b - a;
            let len = d.length();
            if len <= f32::EPSILON {
                continue;
            }
            // Perpendicular in XZ so winding faces +Y.
            let n = Vec2::new(-d.y, d.x) / len * half;
            let c0 = a - n;
            let c1 = b - n;
            let c2 = b + n;
            let c3 = a + n;
            push_quad(
                [
                    [c0.x, 0.0, c0.y],
                    [c1.x, 0.0, c1.y],
                    [c2.x, 0.0, c2.y],
                    [c3.x, 0.0, c3.y],
                ],
                colour,
            );
        }
        // Small joint caps so curved `road_raster` polylines leave no wedge gaps.
        for &pt in points.iter().skip(1).take(points.len().saturating_sub(2)) {
            let c = to_xz(pt);
            push_quad(
                [
                    [c.x - half, 0.0, c.y - half],
                    [c.x + half, 0.0, c.y - half],
                    [c.x + half, 0.0, c.y + half],
                    [c.x - half, 0.0, c.y + half],
                ],
                colour,
            );
        }
    }
    mesh
}

/// Builds a small faceted 4-sided diamond pyramid mesh for a place or party
/// token, in `SurfaceMaterial` packed vertex format.
pub fn build_token_mesh(palette: &Palette, colour: u8, radius: f32, height: f32) -> Mesh {
    let apex = [0.0, height, 0.0];
    let ring = [
        [0.0, 0.0, -radius], // N
        [radius, 0.0, 0.0],  // E
        [0.0, 0.0, radius],  // S
        [-radius, 0.0, 0.0], // W
    ];
    let packed = pack_surface_vertex(palette, colour, SURFACE_ID_GROUND, 0);
    let mut positions = Vec::with_capacity(12);
    let mut normals = Vec::with_capacity(12);
    let mut colours = Vec::with_capacity(12);
    let mut indices = Vec::with_capacity(12);
    for side in 0..4 {
        let a = ring[side];
        let b = ring[(side + 1) % 4];
        let va = Vec3::from_array(a);
        let vb = Vec3::from_array(b);
        let vt = Vec3::from_array(apex);
        // Outward-facing normal (CCW seen from above).
        let n = (vb - vt).cross(va - vt).normalize_or(Vec3::Y).to_array();
        let base = positions.len() as u32;
        positions.extend([apex, b, a]);
        normals.extend([n, n, n]);
        colours.extend([packed, packed, packed]);
        indices.extend([base, base + 1, base + 2]);
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colours)
    .with_inserted_indices(Indices::U32(indices))
}

// --- Systems -----------------------------------------------------------------

/// Updates [`StrategyView::active`] from [`ActiveBubble`] (when [`LevelPlugin`]
/// is present) or `Mode`, `MapOpen`, `PlaybackQueue` and `M` in standalone
/// harnesses.
pub(crate) fn sync_strategy_active(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mode: Option<Res<State<Mode>>>,
    world: Option<Res<GameWorld>>,
    queue: Option<Res<PlaybackQueue>>,
    bubble: Option<Res<crate::game::level::ActiveBubble>>,
    mut map_open: Option<ResMut<MapOpen>>,
    mut strategy: ResMut<StrategyView>,
) {
    let mode_val = mode.as_deref().map(|m| *m.get());
    let talking = world
        .as_deref()
        .is_some_and(|w| w.0.conversation.is_some() || w.0.fight.is_some());
    let card_open = queue.as_deref().is_some_and(|q| q.0.card().is_some());
    let busy = queue.as_deref().is_some_and(|q| q.0.busy());

    if let Some(bubble) = bubble.as_deref() {
        let active = match mode_val {
            Some(Mode::Title | Mode::Editor) => false,
            Some(_) => !bubble.is_dropped_in(),
            None => !bubble.is_dropped_in() && strategy.manual_open,
        };
        if strategy.active != active {
            strategy.active = active;
        }
        return;
    }

    if mode_val.is_some_and(|m| m != Mode::Place) {
        if let Some(open) = map_open.as_mut() {
            open.set_if_neq(MapOpen(false));
        }
    }

    if keys.is_some_and(|k| k.just_pressed(KeyCode::KeyM))
        && !talking
        && !card_open
        && !busy
        && !matches!(mode_val, Some(Mode::Title | Mode::Editor))
    {
        if mode_val == Some(Mode::Place) {
            if let Some(open) = map_open.as_mut() {
                open.0 = !open.0;
            } else {
                strategy.manual_open = !strategy.manual_open;
            }
        } else if mode_val.is_none() {
            strategy.manual_open = !strategy.manual_open;
        }
    }

    let open = map_open.as_deref().is_some_and(|o| o.0);
    let active = strategy_should_be_active(
        mode_val,
        world.as_deref().map(|w| &w.0),
        busy,
        open,
        strategy.manual_open,
    );
    if strategy.active != active {
        strategy.active = active;
    }
}

/// What the strategy overlays are built from: the world, the ground with its
/// origin and material, the map layout, and which world it is.
#[derive(SystemParam)]
pub(crate) struct OverlaySource<'w> {
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    origin: Option<Res<'w, GroundOrigin>>,
    material: Option<Res<'w, TerrainMaterial>>,
    layout: Res<'w, GameLayout>,
    generation: Res<'w, WorldGeneration>,
}

/// What [`build_strategy_overlays`] keeps up to date: the view, the picked
/// place, the coarse terrain's build and what the overlays were built for.
#[derive(SystemParam)]
pub(crate) struct OverlayState<'w> {
    strategy: ResMut<'w, StrategyView>,
    selected: ResMut<'w, SelectedPlace>,
    terrain_state: ResMut<'w, StrategyTerrainState>,
    overlay_state: ResMut<'w, StrategyOverlayState>,
}

/// The overlay entities already spawned: road ribbons, place tokens and the
/// party token.
#[derive(SystemParam)]
pub(crate) struct OldOverlays<'w, 's> {
    roads: Query<'w, 's, Entity, With<StrategyRoadMesh>>,
    places: Query<'w, 's, Entity, With<StrategyPlaceToken>>,
    party: Query<'w, 's, Entity, With<StrategyPartyToken>>,
}

/// Builds or updates `StrategySpots`, the coarse `StrategyTerrain` background
/// task, 3D road ribbons, place tokens and party token whenever the world
/// generation, layout or zoom changes.
pub(crate) fn build_strategy_overlays(
    mut commands: Commands,
    source: OverlaySource,
    state: OverlayState,
    token_meshes: Option<Res<StrategyTokenMeshes>>,
    mut meshes: ResMut<Assets<Mesh>>,
    old: OldOverlays,
) {
    let OverlaySource {
        game,
        ground,
        origin,
        material,
        layout,
        generation,
    } = source;
    let OverlayState {
        mut strategy,
        mut selected,
        mut terrain_state,
        mut overlay_state,
    } = state;
    let Some(game) = game else {
        return;
    };
    let world = &game.0;
    let current_gen = generation.0;
    let new_world = overlay_state.built_generation != Some(current_gen);

    // Update StrategySpots on new world or live layout edit (even before
    // terrain meshes are ready, so picking and layout hot-reload always work).
    let spots_changed = new_world || layout.is_changed();
    let spots = strategy_spots(&layout, world);
    if spots_changed {
        if new_world {
            let roads = ground.as_deref().map(|g| &g.gen.roads);
            strategy.centre = clamp_map(party_map_point(world, &spots, roads));
            selected.set_if_neq(SelectedPlace(None));
        }
        commands.insert_resource(spots.clone());
    }

    let (ground, origin, material) = (ground.as_deref(), origin.as_deref(), material.as_deref());
    poll_strategy_terrain(
        &mut commands,
        &mut terrain_state,
        current_gen,
        (ground, origin, material),
        overlay_visibility(&strategy),
        &mut meshes,
    );
    // Start background strategy terrain build only when strategy view is active.
    if strategy.active
        && terrain_state.built_for != Some(current_gen)
        && terrain_state.building.is_none()
    {
        if let Some(ground) = ground {
            let gen = ground.gen.clone();
            let colours = ground.colours.clone();
            let task = AsyncComputeTaskPool::get()
                .spawn(async move { mesh_strategy_terrain(&gen, &colours) });
            terrain_state.building = Some((current_gen, task));
        }
    }

    let (Some(ground), Some(origin), Some(material)) = (ground, origin, material) else {
        return;
    };
    let tokens = match token_meshes {
        Some(existing) => existing.clone(),
        None => {
            let created = token_meshes_for(ground, &mut meshes);
            commands.insert_resource(created.clone());
            created
        }
    };
    let vis = overlay_visibility(&strategy);
    let drawn = Drawn {
        ground,
        origin: *origin,
        material,
        vis,
    };

    // Rebuild road ribbon mesh on new world, layout change, or zoom tier change.
    if spots_changed || overlay_state.road_zoom != Some(strategy.zoom) {
        for entity in &old.roads {
            commands.entity(entity).despawn();
        }
        spawn_road_ribbon(
            &mut commands,
            &mut meshes,
            &drawn,
            world,
            &spots,
            strategy.zoom,
        );
        overlay_state.road_zoom = Some(strategy.zoom);
    }

    // Rebuild place & party 3D tokens on new world or layout change.
    if spots_changed || old.places.is_empty() {
        for entity in old.places.iter().chain(&old.party) {
            commands.entity(entity).despawn();
        }
        let scale_xz = strategy.zoom.metres_per_pixel();
        spawn_tokens(
            &mut commands,
            &drawn,
            &tokens,
            world,
            &spots,
            selected.0,
            Vec3::new(scale_xz, TOKEN_HEIGHT_METRES, scale_xz),
        );
        overlay_state.built_generation = Some(current_gen);
    }
}

/// Where each place sits on the strategy map, by the layout.
fn strategy_spots(layout: &GameLayout, world: &VarifWorld) -> StrategySpots {
    StrategySpots(
        layout
            .0
            .positions(world)
            .into_iter()
            .map(|(x, y)| Vec2::new(x, y))
            .collect(),
    )
}

/// Shown while the 3D strategy map is up, hidden behind the parchment.
fn overlay_visibility(strategy: &StrategyView) -> Visibility {
    if strategy.active && !strategy.parchment {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    }
}

/// Swaps in the coarse strategy terrain once its background build is done,
/// if it was built for `current_gen` and the ground is ready.
fn poll_strategy_terrain(
    commands: &mut Commands,
    terrain_state: &mut StrategyTerrainState,
    current_gen: u32,
    (ground, origin, material): (
        Option<&Ground>,
        Option<&GroundOrigin>,
        Option<&TerrainMaterial>,
    ),
    vis: Visibility,
    meshes: &mut Assets<Mesh>,
) {
    let Some((gen_id, mut task)) = terrain_state.building.take() else {
        return;
    };
    let Some(mesh) = check_ready(&mut task) else {
        terrain_state.building = Some((gen_id, task));
        return;
    };
    if gen_id != current_gen {
        return;
    }
    let (Some(ground), Some(origin), Some(material)) = (ground, origin, material) else {
        return;
    };
    if let Some(old) = terrain_state.entity.take() {
        commands.entity(old).despawn();
    }
    let entity = commands
        .spawn((
            Mesh3d(meshes.add(to_bevy_mesh(&mesh, &ground.palette))),
            MeshMaterial3d(material.0.clone()),
            Transform::from_translation(map_to_world_pos(MAP_CENTRE, 0.0, *origin)),
            vis,
            StrategyTerrain,
        ))
        .id();
    terrain_state.entity = Some(entity);
    terrain_state.built_for = Some(gen_id);
}

/// The shared 3D token meshes, painted from the ground's palette.
fn token_meshes_for(ground: &Ground, meshes: &mut Assets<Mesh>) -> StrategyTokenMeshes {
    let palette = &ground.palette;
    let token = |swatch: &str, radius: f32, height: f32| {
        build_token_mesh(palette, palette.swatch(swatch), radius, height)
    };
    StrategyTokenMeshes {
        place_normal: meshes.add(token("Sun Stone", PLACE_TOKEN_RADIUS_PX, 1.0)),
        place_selected: meshes.add(token("Star Gold", PLACE_TOKEN_RADIUS_PX * 1.25, 1.2)),
        party: meshes.add(token("Cloak Bright", PARTY_TOKEN_RADIUS_PX, 1.5)),
    }
}

/// What the overlays are drawn on and with, and whether they show.
struct Drawn<'a> {
    ground: &'a Ground,
    origin: GroundOrigin,
    material: &'a TerrainMaterial,
    vis: Visibility,
}

/// Spawns the road ribbons, as wide on screen at every `zoom`.
fn spawn_road_ribbon(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    drawn: &Drawn,
    world: &VarifWorld,
    spots: &StrategySpots,
    zoom: StrategyZoom,
) {
    let ground = drawn.ground;
    let polylines = road_polylines(world, spots, Some(&ground.gen.roads));
    let ribbon = build_road_ribbon_mesh(
        &polylines,
        STRATEGY_ROAD_WIDTH_PX * zoom.metres_per_pixel(),
        ground.colours.road,
        ground.palette.swatch("Canyon Shade"),
    );
    commands.spawn((
        Mesh3d(meshes.add(to_bevy_mesh(&ribbon, &ground.palette))),
        MeshMaterial3d(drawn.material.0.clone()),
        Transform::from_translation(map_to_world_pos(MAP_CENTRE, STRATEGY_ROAD_Y, drawn.origin)),
        drawn.vis,
        StrategyRoadMesh,
    ));
}

/// Spawns a token on each place, the `selected` one larger, and the party's.
fn spawn_tokens(
    commands: &mut Commands,
    drawn: &Drawn,
    tokens: &StrategyTokenMeshes,
    world: &VarifWorld,
    spots: &StrategySpots,
    selected: Option<PlaceId>,
    token_scale: Vec3,
) {
    let material = &drawn.material.0;
    for (index, &spot) in spots.0.iter().enumerate() {
        let place_id = PlaceId(index as u32);
        let mesh_handle = if selected == Some(place_id) {
            tokens.place_selected.clone()
        } else {
            tokens.place_normal.clone()
        };
        commands.spawn((
            Mesh3d(mesh_handle),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(map_to_world_pos(spot, STRATEGY_PLACE_Y, drawn.origin))
                .with_scale(token_scale),
            SurfaceObjectId(SURFACE_ID_STRATEGY_PLACE_BASE.saturating_add(index as u16)),
            drawn.vis,
            StrategyPlaceToken(place_id),
        ));
    }
    let party_spot = party_map_point(world, spots, Some(&drawn.ground.gen.roads));
    commands.spawn((
        Mesh3d(tokens.party.clone()),
        MeshMaterial3d(material.clone()),
        Transform::from_translation(map_to_world_pos(party_spot, STRATEGY_PARTY_Y, drawn.origin))
            .with_scale(token_scale),
        SurfaceObjectId(SURFACE_ID_STRATEGY_PARTY),
        drawn.vis,
        StrategyPartyToken,
    ));
}

/// What the parchment layer is drawn from: the view, the world, the ground,
/// the spots and layout, which world it is, and the canvas it draws to.
#[derive(SystemParam)]
pub(crate) struct ParchmentSource<'w> {
    strategy: Res<'w, StrategyView>,
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    spots: Option<Res<'w, StrategySpots>>,
    layout: Res<'w, GameLayout>,
    generation: Res<'w, WorldGeneration>,
    canvas: Res<'w, PixelCanvas>,
}

/// The parchment's marks already spawned.
#[derive(SystemParam)]
pub(crate) struct OldParchmentMarks<'w, 's> {
    old_roads: Query<'w, 's, Entity, With<ParchmentRoadLine>>,
    old_dots: Query<'w, 's, Entity, With<ParchmentPlaceDot>>,
    old_party: Query<'w, 's, Entity, With<ParchmentPartyMarker>>,
}

/// Lazily spawns the painted parchment map (`strategic.rs`) pieces, camera and
/// marks on [`PARCHMENT_LAYER`] the first time `StrategyView.parchment` is on,
/// and rebuilds its marks when the world or layout changes.
pub(crate) fn sync_parchment_layer(
    mut commands: Commands,
    parchment_source: ParchmentSource,
    mut images: ResMut<Assets<Image>>,
    mut state: ResMut<StrategyOverlayState>,
    old_parchment_marks: OldParchmentMarks,
) {
    let OldParchmentMarks {
        old_roads,
        old_dots,
        old_party,
    } = old_parchment_marks;
    let ParchmentSource {
        strategy,
        game,
        ground,
        spots,
        layout,
        generation,
        canvas,
    } = parchment_source;
    if !strategy.parchment && !state.parchment_spawned {
        return;
    }
    if !state.parchment_spawned {
        commands.spawn((
            Camera2d,
            Camera {
                order: -2,
                is_active: false,
                clear_color: ClearColorConfig::Custom(Color::srgb(0.02, 0.02, 0.06)),
                ..default()
            },
            RenderTarget::from(canvas.0.clone()),
            Msaa::Off,
            RenderLayers::layer(PARCHMENT_LAYER),
            ParchmentCamera,
        ));
        match decode_picture(MAP_PICTURE) {
            Ok(picture) => {
                for piece in cut_into_pieces(&picture, PIECE_SIDE) {
                    let centre = rect_centre(piece.origin, piece.image.size());
                    commands.spawn((
                        Sprite::from_image(images.add(piece.image)),
                        Transform::from_translation(centre.extend(0.0)),
                        Visibility::Visible,
                        RenderLayers::layer(PARCHMENT_LAYER),
                        ParchmentMapPiece,
                    ));
                }
                let overview = shrink_nearest(&picture, OVERVIEW_SHRINK);
                let covers = overview.size() * OVERVIEW_SHRINK;
                commands.spawn((
                    Sprite {
                        image: images.add(overview),
                        custom_size: Some(covers.as_vec2()),
                        ..default()
                    },
                    Transform::from_translation(rect_centre(UVec2::ZERO, covers).extend(0.0)),
                    Visibility::Hidden,
                    RenderLayers::layer(PARCHMENT_LAYER),
                    ParchmentOverviewPiece,
                ));
            }
            Err(error) => error!("{error}"),
        }
        state.parchment_spawned = true;
    }

    let (Some(game), Some(spots)) = (game, spots) else {
        return;
    };
    let current = generation.0;
    let needs_marks = state.parchment_marks_generation != Some(current) || layout.is_changed();
    if !needs_marks {
        return;
    }
    for entity in old_roads.iter().chain(&old_dots).chain(&old_party) {
        commands.entity(entity).despawn();
    }
    let world = &game.0;
    let scale = strategy.zoom.map_scale();
    let layer = RenderLayers::layer(PARCHMENT_LAYER);
    let roads = ground.as_deref().map(|g| &g.gen.roads);

    // Draw road lines on the parchment layer (using shaped segments when available).
    for (_, pts) in road_polylines(world, &spots, roads) {
        for pair in pts.windows(2) {
            let line = segment(map_to_world(pair[0]), map_to_world(pair[1]));
            commands.spawn((
                Sprite::from_color(Color::srgb(0.35, 0.24, 0.14), Vec2::new(line.length, 1.0)),
                Transform::from_translation(line.centre.extend(1.0))
                    .with_rotation(Quat::from_rotation_z(line.angle))
                    .with_scale(Vec3::new(1.0, scale, 1.0)),
                layer.clone(),
                ParchmentRoadLine,
                ParchmentKeepsWidth,
            ));
        }
    }
    for (index, &spot) in spots.0.iter().enumerate() {
        let pos = map_to_world(spot);
        commands
            .spawn((
                Sprite::from_color(Color::srgb(0.93, 0.87, 0.7), Vec2::splat(3.0)),
                Transform::from_translation(pos.extend(2.0))
                    .with_scale(Vec3::new(scale, scale, 1.0)),
                layer.clone(),
                ParchmentPlaceDot(PlaceId(index as u32)),
                ParchmentKeepsSize,
            ))
            .with_child((
                Sprite::from_color(Color::srgb(0.08, 0.06, 0.05), Vec2::splat(5.0)),
                Transform::from_xyz(0.0, 0.0, -0.1),
                layer.clone(),
            ));
    }
    let party_pos = map_to_world(party_map_point(world, &spots, roads));
    commands
        .spawn((
            Sprite::from_color(Color::srgb(0.85, 0.18, 0.15), Vec2::splat(5.0)),
            Transform::from_translation(party_pos.extend(3.0))
                .with_scale(Vec3::new(scale, scale, 1.0)),
            layer.clone(),
            ParchmentPartyMarker,
            ParchmentKeepsSize,
        ))
        .with_child((
            Sprite::from_color(Color::srgb(0.08, 0.06, 0.05), Vec2::splat(7.0)),
            Transform::from_xyz(0.0, 0.0, -0.1),
            layer,
        ));
    state.parchment_marks_generation = Some(current);
}

/// Spawns the top-left HUD and top-right parchment toggle button once the
/// title screen is left (or immediately when running without `State<Mode>`).
pub(crate) fn spawn_strategy_hud(
    mut commands: Commands,
    game: Option<Res<GameWorld>>,
    mode: Option<Res<State<Mode>>>,
    strategy: Res<StrategyView>,
    mut state: ResMut<StrategyOverlayState>,
    mut gestures: Option<ResMut<Messages<PointerGesture>>>,
) {
    if mode.as_deref().is_some_and(|m| *m.get() == Mode::Title) {
        return;
    }
    if !state.cleared_title_gestures {
        if let Some(gestures) = gestures.as_mut() {
            gestures.clear();
        }
        state.cleared_title_gestures = true;
    }
    if state.hud_spawned {
        return;
    }
    let Some(game) = game else {
        return;
    };
    let initial = strategy_hud_text(
        &game.0,
        &Shown::of(&game.0),
        None,
        None,
        strategy.active,
        strategy.parchment,
    );
    commands.spawn((
        Text::new(initial),
        TextFont::from_font_size(16.0),
        TextColor(INK),
        BackgroundColor(PANEL),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(8.0),
            top: Val::Px(8.0),
            padding: UiRect::all(Val::Px(6.0)),
            ..default()
        },
        StrategyHud,
        BlocksTaps,
    ));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(8.0),
            top: Val::Px(8.0),
            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
            display: if strategy.active {
                Display::Flex
            } else {
                Display::None
            },
            ..default()
        },
        BackgroundColor(BUTTON),
        ParchmentToggleButton,
        BlocksTaps,
        children![(
            Text::new("Parchment"),
            TextFont::from_font_size(16.0),
            TextColor(INK),
            ParchmentToggleLabel,
        )],
    ));
    state.hud_spawned = true;
}

/// Where a tap lands on the strategy map: the window, the canvas, and the
/// buttons and panels that keep it off the map.
#[derive(SystemParam)]
pub(crate) struct StrategyTapScreen<'w, 's> {
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    fit: Res<'w, CanvasFit>,
    canvas: Res<'w, CanvasSize>,
    toggle_buttons: Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static InheritedVisibility,
        ),
        With<ParchmentToggleButton>,
    >,
    panels: Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static InheritedVisibility,
        ),
        With<BlocksTaps>,
    >,
}

/// The places' spots, the world and the playback, which decide what a tap
/// may do.
#[derive(SystemParam)]
pub(crate) struct StrategyMapState<'w> {
    spots: Option<Res<'w, StrategySpots>>,
    game: Option<Res<'w, GameWorld>>,
    queue: Option<Res<'w, PlaybackQueue>>,
}

/// Handles panning, 3-tier zooming, place picking, and the parchment toggle
/// while strategy view is active.
pub(crate) fn use_strategy_gestures(
    mut gestures: MessageReader<PointerGesture>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Res<Time>,
    strategy_tap_screen: StrategyTapScreen,
    strategy_map_state: StrategyMapState,
    mut strategy: ResMut<StrategyView>,
    mut selected: ResMut<SelectedPlace>,
) {
    let StrategyMapState { spots, game, queue } = strategy_map_state;
    let StrategyTapScreen {
        windows,
        fit,
        canvas,
        toggle_buttons,
        panels,
    } = strategy_tap_screen;
    let card_open = queue.as_deref().is_some_and(|q| q.0.card().is_some());
    let talking = game
        .as_deref()
        .is_some_and(|w| w.0.conversation.is_some() || w.0.fight.is_some());
    let Some(window) = windows
        .single()
        .ok()
        .filter(|_| strategy.active && !card_open && !talking)
    else {
        gestures.clear();
        return;
    };

    // Keyboard controls while in strategy view: P for parchment, +/- for zoom,
    // WASD / arrows to pan across the Neck.
    if let Some(keys) = keys.as_deref() {
        if keys.just_pressed(KeyCode::KeyP) {
            strategy.parchment = !strategy.parchment;
        }
        if keys.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]) {
            let next = strategy.zoom.closer();
            if next != strategy.zoom {
                strategy.zoom = next;
            }
        }
        if keys.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]) {
            let next = strategy.zoom.further();
            if next != strategy.zoom {
                strategy.zoom = next;
            }
        }
        let dx = i8::from(keys.any_pressed([KeyCode::KeyD, KeyCode::ArrowRight]))
            - i8::from(keys.any_pressed([KeyCode::KeyA, KeyCode::ArrowLeft]));
        let dy = i8::from(keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowDown]))
            - i8::from(keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowUp]));
        if dx != 0 || dy != 0 {
            let delta = Vec2::new(f32::from(dx), f32::from(dy)).normalize()
                * KEY_PAN_CANVAS_PX_PER_SEC
                * strategy.zoom.map_scale()
                * time.delta_secs();
            strategy.centre = clamp_map(strategy.centre + delta);
        }
    }

    let to_canvas = window.scale_factor() / fit.scale as f32;
    for gesture in gestures.read() {
        if let PointerGesture::Tap { at } = gesture {
            let phys = *at * window.scale_factor();
            let hit_parchment = toggle_buttons
                .iter()
                .any(|(node, tf, vis)| vis.get() && node.contains_point(*tf, phys));
            if hit_parchment {
                strategy.parchment = !strategy.parchment;
                continue;
            }
            if on_panel(&panels, phys) {
                continue;
            }
        }
        let scale = strategy.zoom.map_scale();
        let map_at = |at: Vec2| {
            fit.window_to_canvas(at * window.scale_factor(), canvas.0)
                .map(|on_canvas| {
                    canvas_to_map(on_canvas, canvas.0, snapped_map_centre(&strategy), scale)
                })
        };
        match *gesture {
            PointerGesture::Tap { at } => {
                if let (Some(spots), Some(point)) = (spots.as_deref(), map_at(at)) {
                    let radius = HIT_RADIUS * to_canvas * scale;
                    let hit = nearest_within(&spots.0, point, radius);
                    selected.set_if_neq(SelectedPlace(hit.map(|index| PlaceId(index as u32))));
                }
            }
            PointerGesture::Drag { by } => {
                // The map follows the finger, so the camera centre moves the opposite way.
                let moved = -by * to_canvas * scale;
                strategy.centre = clamp_map(strategy.centre + moved);
            }
            PointerGesture::Zoom { closer, at } => {
                let next = if closer {
                    strategy.zoom.closer()
                } else {
                    strategy.zoom.further()
                };
                if next != strategy.zoom {
                    let fixed = map_at(at).unwrap_or(strategy.centre);
                    strategy.centre =
                        clamp_map(zoom_about(strategy.centre, fixed, scale, next.map_scale()));
                    strategy.zoom = next;
                }
            }
        }
    }
}

/// The ground's origin and the canvas the strategy camera draws to.
#[derive(SystemParam)]
pub(crate) struct StrategyCanvas<'w> {
    origin: Option<Res<'w, GroundOrigin>>,
    size: Res<'w, CanvasSize>,
    guard: Res<'w, CanvasGuard>,
    canvas: Res<'w, PixelCanvas>,
}

/// Which entities `world_cameras` reads.
type WorldCamerasFilter = (With<WorldCamera>, Without<ParchmentCamera>);

/// What `parchment_cameras` reads of each entity.
type ParchmentCamerasData = (
    &'static mut Camera,
    &'static mut Transform,
    &'static mut Projection,
    &'static mut RenderTarget,
);

/// Which entities `parchment_cameras` reads.
type ParchmentCamerasFilter = (With<ParchmentCamera>, Without<WorldCamera>);

/// The world camera and the parchment camera.
#[derive(SystemParam)]
pub(crate) struct StrategyCameras<'w, 's> {
    world_cameras: Query<
        'w,
        's,
        (
            &'static mut Camera,
            &'static mut Transform,
            &'static mut Projection,
        ),
        WorldCamerasFilter,
    >,
    parchment_cameras: Query<'w, 's, ParchmentCamerasData, ParchmentCamerasFilter>,
}

/// Which entities `explore_meshes` reads.
type ExploreMeshesFilter = (
    Or<(With<TerrainChunk>, With<FarLevel>)>,
    Without<StrategyTerrain>,
    Without<StrategyRoadMesh>,
    Without<StrategyPlaceToken>,
    Without<StrategyPartyToken>,
);

/// Which entities `strategy_meshes` reads.
type StrategyMeshesFilter = (
    Or<(
        With<StrategyTerrain>,
        With<StrategyRoadMesh>,
        With<StrategyPlaceToken>,
        With<StrategyPartyToken>,
    )>,
    Without<TerrainChunk>,
    Without<FarLevel>,
);

/// The walked ground's meshes and the strategy map's, one shown at a time.
#[derive(SystemParam)]
pub(crate) struct ViewMeshVisibility<'w, 's> {
    explore_meshes: Query<'w, 's, &'static mut Visibility, ExploreMeshesFilter>,
    strategy_meshes: Query<'w, 's, &'static mut Visibility, StrategyMeshesFilter>,
}

/// Places the 3D orthographic `WorldCamera` (or 2D `ParchmentCamera` when the
/// parchment toggle is on), snaps it to whole canvas pixels with zero canvas
/// slide, and keeps explore/strategy visibility mutually exclusive.
pub(crate) fn place_strategy_camera(
    strategy: Res<StrategyView>,
    strategy_canvas: StrategyCanvas,
    mut shift: ResMut<CanvasSubPixel>,
    strategy_cameras: StrategyCameras,
    view_mesh_visibility: ViewMeshVisibility,
) {
    let ViewMeshVisibility {
        mut explore_meshes,
        mut strategy_meshes,
    } = view_mesh_visibility;
    let StrategyCameras {
        mut world_cameras,
        mut parchment_cameras,
    } = strategy_cameras;
    let StrategyCanvas {
        origin,
        size,
        guard,
        canvas,
    } = strategy_canvas;
    let show_explore = !strategy.active;
    let show_3d_strategy = strategy.active && !strategy.parchment;
    let show_parchment = strategy.active && strategy.parchment;

    let explore_vis = if show_explore {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut vis in &mut explore_meshes {
        vis.set_if_neq(explore_vis);
    }

    let strat_vis = if show_3d_strategy {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut vis in &mut strategy_meshes {
        vis.set_if_neq(strat_vis);
    }

    for (mut camera, mut transform, mut projection, mut target) in &mut parchment_cameras {
        if camera.is_active != show_parchment {
            camera.is_active = show_parchment;
        }
        if !matches!(&*target, RenderTarget::Image(img) if img.handle == canvas.0) {
            *target = RenderTarget::from(canvas.0.clone());
        }
        if show_parchment {
            let at = map_to_world(snapped_map_centre(&strategy));
            if transform.translation.truncate() != at {
                transform.translation = at.extend(transform.translation.z);
            }
            let image_size = guard.image_size(size.0);
            let scale = strategy.zoom.map_scale();
            if !projection_matches(&projection, image_size, scale) {
                fit_projection(&mut projection, image_size, scale);
            }
        }
    }

    if !strategy.active {
        for (mut camera, ..) in &mut world_cameras {
            if !camera.is_active {
                camera.is_active = true;
            }
        }
        return;
    }

    // Strategy view is active: snap on whole canvas pixels, zero guard slide.
    shift.set_if_neq(CanvasSubPixel(Vec2::ZERO));

    let origin = origin
        .map(|o| *o)
        .unwrap_or(GroundOrigin(varif_core::ChunkCoord::new(0, 0)));
    let snapped = snapped_map_centre(&strategy);
    let wanted_transform = Transform {
        translation: map_to_world_pos(snapped, STRATEGY_CAMERA_Y, origin),
        rotation: top_down_rotation(),
        ..default()
    };
    let wanted_ortho = strategy_projection(size.0, *guard, strategy.zoom);

    for (mut camera, mut transform, mut projection) in &mut world_cameras {
        if camera.is_active != show_3d_strategy {
            camera.is_active = show_3d_strategy;
        }
        if *transform != wanted_transform {
            *transform = wanted_transform;
        }
        let image_size = guard.image_size(size.0).as_vec2();
        let same = matches!(
            &*projection,
            Projection::Orthographic(current)
                if current.scale == wanted_ortho.scale
                    && matches!(
                        current.scaling_mode,
                        ScalingMode::Fixed { width, height }
                            if width == image_size.x && height == image_size.y
                    )
                    && current.near == wanted_ortho.near
                    && current.far == wanted_ortho.far
        );
        if !same {
            *projection = Projection::Orthographic(wanted_ortho.clone());
        }
    }
}

/// What the 3D strategy marks follow: the world, the ground, the spots, the
/// picked place, the playback and the token meshes.
#[derive(SystemParam)]
pub(crate) struct StrategyVisualState<'w> {
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    origin: Option<Res<'w, GroundOrigin>>,
    spots: Option<Res<'w, StrategySpots>>,
    selected: Res<'w, SelectedPlace>,
    queue: Option<Res<'w, PlaybackQueue>>,
    token_meshes: Option<Res<'w, StrategyTokenMeshes>>,
}

/// Which entities `terrain_tf` reads.
type TerrainTfFilter = (
    With<StrategyTerrain>,
    Without<StrategyRoadMesh>,
    Without<StrategyPlaceToken>,
    Without<StrategyPartyToken>,
);

/// Which entities `road_tf` reads.
type RoadTfFilter = (
    With<StrategyRoadMesh>,
    Without<StrategyTerrain>,
    Without<StrategyPlaceToken>,
    Without<StrategyPartyToken>,
);

/// Which entities `place_tokens` reads.
type PlaceTokensFilter = (
    Without<StrategyTerrain>,
    Without<StrategyRoadMesh>,
    Without<StrategyPartyToken>,
);

/// Which entities `party_tokens` reads.
type PartyTokensFilter = (
    With<StrategyPartyToken>,
    Without<StrategyTerrain>,
    Without<StrategyRoadMesh>,
    Without<StrategyPlaceToken>,
);

/// The 3D strategy map's terrain, roads and tokens.
#[derive(SystemParam)]
pub(crate) struct StrategyMarks<'w, 's> {
    terrain_tf: Query<'w, 's, &'static mut Transform, TerrainTfFilter>,
    road_tf: Query<'w, 's, &'static mut Transform, RoadTfFilter>,
    place_tokens: Query<
        'w,
        's,
        (
            &'static StrategyPlaceToken,
            &'static mut Transform,
            &'static mut Mesh3d,
        ),
        PlaceTokensFilter,
    >,
    party_tokens: Query<'w, 's, &'static mut Transform, PartyTokensFilter>,
}

/// Keeps strategy 3D meshes anchored to `GroundOrigin`, scales tokens for the
/// active zoom tier, highlights the selected place, and follows the party.
pub(crate) fn update_strategy_3d_visuals(
    strategy: Res<StrategyView>,
    strategy_visual_state: StrategyVisualState,
    strategy_marks: StrategyMarks,
) {
    let StrategyMarks {
        mut terrain_tf,
        mut road_tf,
        mut place_tokens,
        mut party_tokens,
    } = strategy_marks;
    let StrategyVisualState {
        game,
        ground,
        origin,
        spots,
        selected,
        queue,
        token_meshes,
    } = strategy_visual_state;
    let Some(origin) = origin.map(|o| *o) else {
        return;
    };
    let roads = ground.as_deref().map(|g| &g.gen.roads);

    let terrain_pos = map_to_world_pos(MAP_CENTRE, 0.0, origin);
    for mut tf in &mut terrain_tf {
        if tf.translation != terrain_pos {
            tf.translation = terrain_pos;
        }
    }
    let road_pos = map_to_world_pos(MAP_CENTRE, STRATEGY_ROAD_Y, origin);
    for mut tf in &mut road_tf {
        if tf.translation != road_pos {
            tf.translation = road_pos;
        }
    }

    let scale_xz = strategy.zoom.metres_per_pixel();
    let wanted_scale = Vec3::new(scale_xz, TOKEN_HEIGHT_METRES, scale_xz);
    if let Some(spots) = spots.as_deref() {
        for (token, mut tf, mut mesh) in &mut place_tokens {
            let wanted_pos = map_to_world_pos(spots.of(token.0), STRATEGY_PLACE_Y, origin);
            if tf.translation != wanted_pos {
                tf.translation = wanted_pos;
            }
            if tf.scale != wanted_scale {
                tf.scale = wanted_scale;
            }
            if let Some(token_meshes) = token_meshes.as_deref() {
                let wanted_mesh = if selected.0 == Some(token.0) {
                    &token_meshes.place_selected
                } else {
                    &token_meshes.place_normal
                };
                if mesh.0 != *wanted_mesh {
                    mesh.0 = wanted_mesh.clone();
                }
            }
        }
    }

    if let (Some(game), Some(spots)) = (game.as_deref(), spots.as_deref()) {
        let party_map = match queue.as_deref() {
            Some(queue) => spot_map_point(queue.0.shown.spot, &game.0, spots, roads),
            None => party_map_point(&game.0, spots, roads),
        };
        let wanted_party = map_to_world_pos(party_map, STRATEGY_PARTY_Y, origin);
        for mut tf in &mut party_tokens {
            if tf.translation != wanted_party {
                tf.translation = wanted_party;
            }
            if tf.scale != wanted_scale {
                tf.scale = wanted_scale;
            }
        }
    }
}

/// What the parchment and the strategy HUD show: the world, the ground, the
/// spots, the picked place, the playback and the HUD's note.
#[derive(SystemParam)]
pub(crate) struct ParchmentHudState<'w> {
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    spots: Option<Res<'w, StrategySpots>>,
    selected: Res<'w, SelectedPlace>,
    queue: Option<Res<'w, PlaybackQueue>>,
    note: Option<Res<'w, HudNote>>,
}

/// Which entities `parchment_pieces` reads.
type ParchmentPiecesFilter = (With<ParchmentMapPiece>, Without<ParchmentOverviewPiece>);

/// Which entities `parchment_overview` reads.
type ParchmentOverviewFilter = (With<ParchmentOverviewPiece>, Without<ParchmentMapPiece>);

/// Which entities `parchment_marks` reads.
type ParchmentMarksFilter = (
    With<ParchmentKeepsSize>,
    Without<ParchmentKeepsWidth>,
    Without<ParchmentPartyMarker>,
);

/// Which entities `parchment_lines` reads.
type ParchmentLinesFilter = (
    With<ParchmentKeepsWidth>,
    Without<ParchmentKeepsSize>,
    Without<ParchmentPartyMarker>,
);

/// Which entities `parchment_party` reads.
type ParchmentPartyFilter = (With<ParchmentPartyMarker>, Without<ParchmentKeepsWidth>);

/// The parchment's pieces and marks.
#[derive(SystemParam)]
pub(crate) struct ParchmentNodes<'w, 's> {
    parchment_pieces: Query<'w, 's, &'static mut Visibility, ParchmentPiecesFilter>,
    parchment_overview: Query<'w, 's, &'static mut Visibility, ParchmentOverviewFilter>,
    parchment_dots: Query<'w, 's, (&'static ParchmentPlaceDot, &'static mut Sprite)>,
    parchment_marks: Query<'w, 's, &'static mut Transform, ParchmentMarksFilter>,
    parchment_lines: Query<'w, 's, &'static mut Transform, ParchmentLinesFilter>,
    parchment_party: Query<'w, 's, &'static mut Transform, ParchmentPartyFilter>,
}

/// The strategy HUD's text and the parchment toggle.
#[derive(SystemParam)]
pub(crate) struct StrategyHudNodes<'w, 's> {
    huds: Query<'w, 's, &'static mut Text, (With<StrategyHud>, Without<ParchmentToggleLabel>)>,
    toggle_nodes: Query<'w, 's, &'static mut Node, With<ParchmentToggleButton>>,
    toggle_labels:
        Query<'w, 's, &'static mut Text, (With<ParchmentToggleLabel>, Without<StrategyHud>)>,
}

/// Updates parchment tile/overview visibility, parchment mark scales/colours,
/// party marker on parchment, and the top-left HUD + parchment toggle button.
pub(crate) fn update_strategy_parchment_and_hud(
    strategy: Res<StrategyView>,
    parchment_hud_state: ParchmentHudState,
    parchment_nodes: ParchmentNodes,
    strategy_hud_nodes: StrategyHudNodes,
) {
    let StrategyHudNodes {
        mut huds,
        mut toggle_nodes,
        mut toggle_labels,
    } = strategy_hud_nodes;
    let ParchmentNodes {
        mut parchment_pieces,
        mut parchment_overview,
        mut parchment_dots,
        mut parchment_marks,
        mut parchment_lines,
        mut parchment_party,
    } = parchment_nodes;
    let ParchmentHudState {
        game,
        ground,
        spots,
        selected,
        queue,
        note,
    } = parchment_hud_state;
    let roads = ground.as_deref().map(|g| &g.gen.roads);

    let (full_vis, overview_vis) = match strategy.zoom {
        StrategyZoom::Close | StrategyZoom::Regional => (Visibility::Visible, Visibility::Hidden),
        StrategyZoom::Overview => (Visibility::Hidden, Visibility::Visible),
    };
    for mut vis in &mut parchment_pieces {
        vis.set_if_neq(full_vis);
    }
    for mut vis in &mut parchment_overview {
        vis.set_if_neq(overview_vis);
    }
    let p_scale = strategy.zoom.map_scale();
    for mut tf in &mut parchment_marks {
        let wanted = Vec3::new(p_scale, p_scale, 1.0);
        if tf.scale != wanted {
            tf.scale = wanted;
        }
    }
    for mut tf in &mut parchment_lines {
        let wanted = Vec3::new(1.0, p_scale, 1.0);
        if tf.scale != wanted {
            tf.scale = wanted;
        }
    }
    for (dot, mut sprite) in &mut parchment_dots {
        let wanted = if selected.0 == Some(dot.0) {
            Color::srgb(1.0, 0.82, 0.2)
        } else {
            Color::srgb(0.93, 0.87, 0.7)
        };
        if sprite.color != wanted {
            sprite.color = wanted;
        }
    }
    if let (Some(game), Some(spots)) = (game.as_deref(), spots.as_deref()) {
        let party_map = match queue.as_deref() {
            Some(queue) => spot_map_point(queue.0.shown.spot, &game.0, spots, roads),
            None => party_map_point(&game.0, spots, roads),
        };
        let party_2d = map_to_world(party_map);
        let wanted_party_scale = Vec3::new(p_scale, p_scale, 1.0);
        for mut tf in &mut parchment_party {
            if tf.translation.truncate() != party_2d {
                tf.translation = party_2d.extend(tf.translation.z);
            }
            if tf.scale != wanted_party_scale {
                tf.scale = wanted_party_scale;
            }
        }
    }

    let toggle_display = if strategy.active {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut toggle_nodes {
        if node.display != toggle_display {
            node.display = toggle_display;
        }
    }
    let label = if strategy.parchment {
        "3D map"
    } else {
        "Parchment"
    };
    for mut text in &mut toggle_labels {
        if text.0 != label {
            text.0 = label.to_string();
        }
    }

    if let Some(game) = game.as_deref() {
        let shown = queue
            .as_deref()
            .map_or_else(|| Shown::of(&game.0), |q| q.0.shown);
        let note_str = note.as_deref().and_then(|n| n.0.as_deref());
        let text = strategy_hud_text(
            &game.0,
            &shown,
            selected.0,
            note_str,
            strategy.active,
            strategy.parchment,
        );
        for mut hud in &mut huds {
            if hud.0 != text {
                hud.0 = text.clone();
            }
        }
    }
}

/// Checks if the strategy view's `MAP_SIZE` matches `MAP_WIDTH × MAP_HEIGHT`.
pub const fn map_dimensions_match() -> bool {
    MAP_SIZE.x == MAP_WIDTH && MAP_SIZE.y == MAP_HEIGHT
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::playback::{Beat, Playback, PlaybackQueue};
    use crate::game::testing::first_leg;
    use crate::game::travel::HudAction;
    use crate::game::{InsertWorld, LoadWorld};
    use crate::render::camera::CanvasSprite;
    use crate::{VarifGamePlugins, View};
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::WindowResolution;
    use std::time::Duration;
    use varif_core::layout::MapLayout;
    use varif_core::{map_cell_centre, Command, GameMinutes, MapCell};

    /// Full 3D game headless on a `width × height` window, past the title screen.
    fn strategy_app(width: u32, height: u32) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            VarifGamePlugins { view: View::ThreeD },
        ));
        app.init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<bevy::input::mouse::MouseWheel>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                100,
            )))
            .insert_world(first_leg());
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(width, height).with_scale_factor_override(1.0),
                ..default()
            },
            PrimaryWindow,
        ));
        app.update();
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        for _ in 0..4 {
            app.update();
        }
        app
    }

    /// Opens the strategy view from Sthepenhall via `HudAction::ToggleMap` and
    /// waits until the background `StrategyTerrain` mesh is ready.
    fn open_strategy(app: &mut App) {
        app.world_mut().write_message(HudAction::ToggleMap);
        for _ in 0..500 {
            app.update();
            let ready = app
                .world_mut()
                .query_filtered::<Entity, With<StrategyTerrain>>()
                .iter(app.world())
                .count()
                > 0;
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        app.update();
    }

    /// Logical window position of a map pixel on a 1920 × 1080 window
    /// (640 × 360 canvas at ×3 scale, no bars).
    fn window_at(app: &App, map_point: Vec2) -> Vec2 {
        let view = app.world().resource::<StrategyView>();
        let cam = snapped_map_centre(view);
        let scale = view.zoom.map_scale();
        let canvas = Vec2::new(320.0, 180.0) + (map_point - cam) / scale;
        canvas * 3.0
    }

    fn count<C: Component>(app: &mut App) -> usize {
        let world = app.world_mut();
        world.query_filtered::<(), With<C>>().iter(world).count()
    }

    fn hud_string(app: &mut App) -> String {
        let world = app.world_mut();
        world
            .query_filtered::<&Text, With<StrategyHud>>()
            .single(world)
            .expect("one strategy hud")
            .0
            .clone()
    }

    fn moved_layout(key: &str, to: (i32, i32)) -> MapLayout {
        let mut entries = MapLayout::from_text(crate::render::strategic::MAP_LAYOUT)
            .unwrap()
            .entries()
            .clone();
        entries.insert(key.to_string(), to);
        MapLayout::new(entries)
    }

    #[test]
    fn three_fixed_zoom_tiers_step_cleanly_and_cover_neck() {
        assert!(map_dimensions_match());
        assert_eq!(StrategyZoom::ALL.len(), 3);
        assert_eq!(StrategyZoom::Close.map_scale(), 0.5);
        assert_eq!(StrategyZoom::Regional.map_scale(), 1.0);
        assert_eq!(StrategyZoom::Overview.map_scale(), 3.0);
        assert_eq!(StrategyZoom::Close.metres_per_pixel(), 744.0);
        assert_eq!(StrategyZoom::Regional.metres_per_pixel(), 1_488.0);
        assert_eq!(StrategyZoom::Overview.metres_per_pixel(), 4_464.0);

        assert_eq!(StrategyZoom::Close.closer(), StrategyZoom::Close);
        assert_eq!(StrategyZoom::Close.further(), StrategyZoom::Regional);
        assert_eq!(StrategyZoom::Regional.closer(), StrategyZoom::Close);
        assert_eq!(StrategyZoom::Regional.further(), StrategyZoom::Overview);
        assert_eq!(StrategyZoom::Overview.closer(), StrategyZoom::Regional);
        assert_eq!(StrategyZoom::Overview.further(), StrategyZoom::Overview);
    }

    #[test]
    fn coordinates_and_snapping_align_world_cells_and_whole_pixels() {
        let cell = map_cell_centre(MapCell::new(1117, 1303));
        let back = world_cell_to_map(cell);
        assert!((back.x - 1117.0).abs() < 1e-4);
        assert!((back.y - 1303.0).abs() < 1e-4);

        let origin = GroundOrigin(cell.chunk());
        let from_cell = super::super::ground::cell_position(cell, 0.0, origin);
        let from_map = map_to_world_pos(Vec2::new(1117.0, 1303.0), 0.0, origin);
        assert!(
            from_cell.distance(from_map) < 1e-2,
            "cell {from_cell:?} vs map {from_map:?}"
        );

        let mut view = StrategyView {
            centre: Vec2::new(1000.4, 800.6),
            zoom: StrategyZoom::Close,
            ..default()
        };
        assert_eq!(snapped_map_centre(&view), Vec2::new(1000.5, 800.5));
        view.zoom = StrategyZoom::Regional;
        assert_eq!(snapped_map_centre(&view), Vec2::new(1000.0, 801.0));
        view.zoom = StrategyZoom::Overview;
        assert_eq!(snapped_map_centre(&view), Vec2::new(999.0, 801.0));

        assert_eq!(clamp_map(Vec2::new(-10.0, -5.0)), Vec2::ZERO);
        assert_eq!(
            clamp_map(Vec2::new(4000.0, 4000.0)),
            Vec2::new(MAP_WIDTH as f32, MAP_HEIGHT as f32)
        );
    }

    #[test]
    fn road_overlays_use_road_raster_for_shaped_roads_and_layout_fallback_elsewhere() {
        let world = first_leg();
        let gen = super::super::ground::tests::slice_ground();
        let spots = StrategySpots(
            GameLayout::default()
                .0
                .positions(&world)
                .into_iter()
                .map(|(x, y)| Vec2::new(x, y))
                .collect(),
        );
        let polylines = road_polylines(&world, &spots, Some(&gen.roads));
        assert_eq!(polylines.len(), world.roads.len());
        let shaped_count = polylines
            .iter()
            .filter(|(shaped, pts)| *shaped && pts.len() > 2)
            .count();
        assert_eq!(
            shaped_count,
            gen.roads.lines.len(),
            "every shaped road in road_raster contributes its traced polyline"
        );
        let fallback_count = polylines
            .iter()
            .filter(|(shaped, pts)| !*shaped && pts.len() == 2)
            .count();
        assert_eq!(shaped_count + fallback_count, world.roads.len());

        let palette = Palette::bundled();
        let ribbon = build_road_ribbon_mesh(
            &polylines,
            STRATEGY_ROAD_WIDTH_PX * StrategyZoom::Regional.metres_per_pixel(),
            palette.swatch("Sandstone"),
            palette.swatch("Canyon Shade"),
        );
        assert!(!ribbon.positions.is_empty());
        assert_eq!(ribbon.positions.len(), ribbon.normals.len());
        assert!(ribbon.surface_ids.iter().all(|&id| id == SURFACE_ID_ROAD));
        assert!(ribbon.normals.iter().all(|&n| n == [0.0, 1.0, 0.0]));
    }

    #[test]
    fn strategy_terrain_mesh_covers_whole_map_in_palette() {
        let gen = super::super::ground::tests::slice_ground();
        let palette = Palette::bundled();
        let colours = TerrainColours::new(&palette, &gen.maps.table);
        let mesh = mesh_strategy_terrain(&gen, &colours);
        assert!(!mesh.positions.is_empty());
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_z = f32::INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for &[x, _, z] in &mesh.positions {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_z = min_z.min(z);
            max_z = max_z.max(z);
        }
        let expected_w = MAP_WIDTH as f32 * MAP_CELL_METRES;
        let expected_h = MAP_HEIGHT as f32 * MAP_CELL_METRES;
        assert!((max_x - min_x - expected_w).abs() < 1.0);
        assert!((max_z - min_z - expected_h).abs() < 1.0);
        assert!(mesh.surface_ids.contains(&SURFACE_ID_GROUND));
        assert!(mesh
            .surface_ids
            .iter()
            .all(|&id| id == SURFACE_ID_GROUND || id == SURFACE_ID_WATER));
        let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
        for &[_, y, _] in &mesh.positions {
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        assert!(max_y > min_y, "strategy terrain carries real relief");
        assert!(
            mesh.flags.iter().all(|&f| f == 0),
            "strategy terrain omits fine ground noise to prevent shimmer"
        );
        assert!(mesh
            .colours
            .iter()
            .all(|&c| usize::from(c) < palette.swatches.len()));
    }

    #[test]
    fn strategy_camera_is_orthographic_top_down_and_still_frames_write_nothing() {
        let mut app = strategy_app(1920, 1080);
        open_strategy(&mut app);

        for zoom in StrategyZoom::ALL {
            app.world_mut().resource_mut::<StrategyView>().zoom = zoom;
            for _ in 0..3 {
                app.update();
            }

            let snapshot = |app: &mut App| {
                let world = app.world_mut();
                let (tf, proj) = world
                    .query_filtered::<(Ref<Transform>, Ref<Projection>), With<WorldCamera>>()
                    .single(world)
                    .expect("one world camera");
                let (t, p, t_tick, p_tick) =
                    (*tf, (*proj).clone(), tf.last_changed(), proj.last_changed());
                let sprite = world
                    .query_filtered::<Ref<CanvasSprite>, With<CanvasSprite>>()
                    .single(world)
                    .expect("one canvas sprite");
                let _ = sprite;
                let s = world
                    .query_filtered::<Ref<Sprite>, With<CanvasSprite>>()
                    .single(world)
                    .expect("one canvas sprite");
                (t, p, s.rect, [t_tick, p_tick, s.last_changed()])
            };

            let before = snapshot(&mut app);
            let Projection::Orthographic(ortho) = &before.1 else {
                panic!("{zoom:?}: strategy camera must be orthographic");
            };
            assert_eq!(ortho.scale, zoom.metres_per_pixel());
            assert!(matches!(
                ortho.scaling_mode,
                ScalingMode::Fixed {
                    width: 644.0,
                    height: 364.0
                }
            ));
            let forward = before.0.rotation * Vec3::NEG_Z;
            let up = before.0.rotation * Vec3::Y;
            assert!(forward.distance(Vec3::NEG_Y) < 1e-5, "{forward:?}");
            assert!(up.distance(Vec3::NEG_Z) < 1e-5, "{up:?}");
            assert_eq!(
                *app.world().resource::<CanvasSubPixel>(),
                CanvasSubPixel(Vec2::ZERO)
            );

            for _ in 0..30 {
                app.update();
            }
            let after = snapshot(&mut app);
            assert_eq!(before.0, after.0, "{zoom:?}: still camera moves nothing");
            assert_eq!(before.2, after.2, "{zoom:?}: still canvas rect unchanged");
            assert_eq!(
                before.3, after.3,
                "{zoom:?}: still strategy camera performs zero rewrites"
            );
        }
    }

    /// Done when (Pixel Vista roadmap step 65): You can pan the Neck and pick
    /// a place, as today.
    #[test]
    fn done_when_you_can_pan_the_neck_and_pick_a_place_as_today() {
        let mut app = strategy_app(1920, 1080);
        let untouched = app.world().resource::<GameWorld>().0.clone();
        open_strategy(&mut app);

        let place_count = untouched.places.len();
        assert_eq!(count::<StrategyPlaceToken>(&mut app), place_count);
        assert_eq!(count::<StrategyRoadMesh>(&mut app), 1);
        assert_eq!(count::<StrategyPartyToken>(&mut app), 1);
        assert_eq!(count::<StrategyTerrain>(&mut app), 1);

        // Starts centred on Sthepenhall (1117, 1303).
        assert_eq!(
            app.world().resource::<StrategyView>().centre,
            Vec2::new(1117.0, 1303.0)
        );

        // Dragging pans across the Neck with the finger (30 logical px = 10 canvas px at ×3).
        let before = app.world().resource::<StrategyView>().centre;
        app.world_mut().write_message(PointerGesture::Drag {
            by: Vec2::new(30.0, 15.0),
        });
        app.update();
        assert_eq!(
            app.world().resource::<StrategyView>().centre,
            before + Vec2::new(-10.0, -5.0)
        );

        // Zoom out to Overview and back in through Regional to Close about Yhlgrym.
        let yhlgrym = untouched.find_place("yhlgrym").unwrap();
        let yhlgrym_spot = app.world().resource::<StrategySpots>().of(yhlgrym);
        let at = window_at(&app, yhlgrym_spot);
        app.world_mut()
            .write_message(PointerGesture::Zoom { closer: false, at });
        app.update();
        assert_eq!(
            app.world().resource::<StrategyView>().zoom,
            StrategyZoom::Overview
        );
        let still = window_at(&app, yhlgrym_spot);
        assert!(still.distance(at) < 12.0, "{still} drifted from {at}");

        app.world_mut()
            .write_message(PointerGesture::Zoom { closer: true, at });
        app.update();
        assert_eq!(
            app.world().resource::<StrategyView>().zoom,
            StrategyZoom::Regional
        );
        app.world_mut()
            .write_message(PointerGesture::Zoom { closer: true, at });
        app.update();
        assert_eq!(
            app.world().resource::<StrategyView>().zoom,
            StrategyZoom::Close
        );

        // Tapping near Yhlgrym selects it, highlights its 3D token, and updates the HUD.
        let tap_at = window_at(&app, yhlgrym_spot) + Vec2::new(10.0, -8.0);
        app.world_mut()
            .write_message(PointerGesture::Tap { at: tap_at });
        app.update();
        assert_eq!(app.world().resource::<SelectedPlace>().0, Some(yhlgrym));
        assert!(hud_string(&mut app).contains("Selected: Yhlgrym"));

        let selected_handle = app
            .world()
            .resource::<StrategyTokenMeshes>()
            .place_selected
            .clone();
        let yhlgrym_mesh = {
            let world = app.world_mut();
            world
                .query::<(&StrategyPlaceToken, &Mesh3d)>()
                .iter(world)
                .find(|(tok, _)| tok.0 == yhlgrym)
                .map(|(_, mesh)| mesh.0.clone())
                .unwrap()
        };
        assert_eq!(yhlgrym_mesh, selected_handle);

        // Tapping empty map clears selection.
        app.world_mut().write_message(PointerGesture::Tap {
            at: Vec2::new(50.0, 50.0),
        });
        app.update();
        assert_eq!(app.world().resource::<SelectedPlace>().0, None);

        // Gestures are ignored while an encounter card is open.
        let playback = Playback::new(&app.world().resource::<GameWorld>().0);
        app.insert_resource(PlaybackQueue(playback));
        let here = untouched.party_at;
        app.world_mut()
            .resource_mut::<PlaybackQueue>()
            .0
            .push([Beat::Encounter {
                from: here,
                to: here,
            }]);
        let locked_centre = app.world().resource::<StrategyView>().centre;
        app.world_mut().write_message(PointerGesture::Drag {
            by: Vec2::new(90.0, 0.0),
        });
        app.update();
        assert_eq!(app.world().resource::<StrategyView>().centre, locked_centre);

        // Standing rule D11: rendering and strategy view never mutate GameWorld.
        assert_eq!(app.world().resource::<GameWorld>().0, untouched);
    }

    #[test]
    fn painted_parchment_map_toggle_swaps_cameras_and_tiles_preserving_state() {
        let mut app = strategy_app(1920, 1080);
        open_strategy(&mut app);

        let yhlgrym = app
            .world()
            .resource::<GameWorld>()
            .0
            .find_place("yhlgrym")
            .unwrap();
        app.world_mut().resource_mut::<SelectedPlace>().0 = Some(yhlgrym);
        app.world_mut().resource_mut::<StrategyView>().centre = Vec2::new(1226.0, 1161.0);
        app.update();

        // Initially 3D orthographic world is active, parchment is not spawned yet.
        assert!(!app.world().resource::<StrategyView>().parchment);
        assert_eq!(count::<ParchmentCamera>(&mut app), 0);
        let world_active = |app: &mut App| {
            let world = app.world_mut();
            world
                .query_filtered::<&Camera, With<WorldCamera>>()
                .single(world)
                .unwrap()
                .is_active
        };
        let parchment_active = |app: &mut App| {
            let world = app.world_mut();
            world
                .query_filtered::<&Camera, With<ParchmentCamera>>()
                .single(world)
                .unwrap()
                .is_active
        };
        assert!(world_active(&mut app));

        // Press P to toggle painted parchment map on.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyP);
        app.update();
        {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.release(KeyCode::KeyP);
            keys.clear();
        }
        app.update();

        assert!(app.world().resource::<StrategyView>().parchment);
        assert_eq!(count::<ParchmentCamera>(&mut app), 1);
        assert_eq!(count::<ParchmentMapPiece>(&mut app), 9);
        assert_eq!(count::<ParchmentOverviewPiece>(&mut app), 1);
        assert!(!world_active(&mut app));
        assert!(parchment_active(&mut app));
        assert_eq!(app.world().resource::<SelectedPlace>().0, Some(yhlgrym));

        // At Regional zoom: full pieces shown, overview hidden.
        let piece_vis = |app: &mut App| {
            let world = app.world_mut();
            world
                .query_filtered::<&Visibility, With<ParchmentMapPiece>>()
                .iter(world)
                .all(|v| *v != Visibility::Hidden)
        };
        let overview_vis = |app: &mut App| {
            let world = app.world_mut();
            world
                .query_filtered::<&Visibility, With<ParchmentOverviewPiece>>()
                .iter(world)
                .all(|v| *v != Visibility::Hidden)
        };
        assert!(piece_vis(&mut app));
        assert!(!overview_vis(&mut app));

        // Zoom out to Overview: overview shown, pieces hidden, markers scaled ×3.
        app.world_mut().resource_mut::<StrategyView>().zoom = StrategyZoom::Overview;
        app.update();
        assert!(!piece_vis(&mut app));
        assert!(overview_vis(&mut app));
        let party_scale = {
            let world = app.world_mut();
            world
                .query_filtered::<&Transform, With<ParchmentPartyMarker>>()
                .single(world)
                .unwrap()
                .scale
        };
        assert_eq!(party_scale, Vec3::new(3.0, 3.0, 1.0));

        // Press P again: back to 3D orthographic world with state preserved.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyP);
        app.update();
        {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.release(KeyCode::KeyP);
            keys.clear();
        }
        app.update();
        assert!(!app.world().resource::<StrategyView>().parchment);
        assert!(world_active(&mut app));
        assert!(!parchment_active(&mut app));
        assert_eq!(
            app.world().resource::<StrategyView>().zoom,
            StrategyZoom::Overview
        );
        assert_eq!(
            app.world().resource::<StrategyView>().centre,
            Vec2::new(1226.0, 1161.0)
        );
    }

    #[test]
    fn explore_and_strategy_modes_round_trip_cleanly() {
        let mut app = strategy_app(1920, 1080);

        // Starts in Sthepenhall (Mode::Place, MapOpen = false) -> 3D explore perspective.
        assert!(!app.world().resource::<StrategyView>().active);
        let is_perspective = |app: &mut App| {
            let world = app.world_mut();
            matches!(
                world
                    .query_filtered::<&Projection, With<WorldCamera>>()
                    .single(world)
                    .unwrap(),
                Projection::Perspective(_)
            )
        };
        assert!(is_perspective(&mut app));

        // Open strategy map: switches to orthographic and suppresses ground effects/haze.
        open_strategy(&mut app);
        assert!(app.world().resource::<StrategyView>().active);
        assert!(!is_perspective(&mut app));
        let fx = app
            .world()
            .resource::<super::super::effects::EffectsFrame>();
        assert!(fx.fires.is_empty());
        assert!(fx.smokes.is_empty());
        assert!(fx.fog.is_none());
        assert!(fx.haze_bands.iter().all(|&b| b >= 1e8));

        // Close strategy map via ToggleMap: returns cleanly to perspective explore.
        app.world_mut().write_message(HudAction::ToggleMap);
        app.update();
        app.update();
        assert!(!app.world().resource::<StrategyView>().active);
        assert!(is_perspective(&mut app));
    }

    #[test]
    fn a_new_layout_and_live_file_move_3d_place_tokens_without_moving_view() {
        let mut app = strategy_app(1920, 1080);
        open_strategy(&mut app);
        let falls = first_leg().find_place("falls").unwrap();
        let before_centre = app.world().resource::<StrategyView>().centre;
        let token_pos = |app: &mut App, place: PlaceId| {
            let world = app.world_mut();
            world
                .query::<(&StrategyPlaceToken, &Transform)>()
                .iter(world)
                .find(|(tok, _)| tok.0 == place)
                .map(|(_, tf)| tf.translation)
                .unwrap()
        };
        let before_pos = token_pos(&mut app, falls);

        app.world_mut().resource_mut::<GameLayout>().0 = moved_layout("falls", (1000, 1000));
        app.update();

        let origin = *app.world().resource::<GroundOrigin>();
        let expected = map_to_world_pos(Vec2::new(1000.0, 1000.0), STRATEGY_PLACE_Y, origin);
        assert_ne!(before_pos, expected);
        assert_eq!(token_pos(&mut app, falls), expected);
        assert_eq!(app.world().resource::<StrategyView>().centre, before_centre);
    }

    #[test]
    fn party_token_follows_road_journey_and_new_world_load() {
        let mut world = first_leg();
        let gen = super::super::ground::tests::slice_ground();
        let spots = StrategySpots(
            GameLayout::default()
                .0
                .positions(&world)
                .into_iter()
                .map(|(x, y)| Vec2::new(x, y))
                .collect(),
        );
        let falls = world.find_place("falls").unwrap();
        let start = party_map_point(&world, &spots, Some(&gen.roads));
        assert_eq!(start, spots.of(world.party_at));

        world
            .apply(Command::Travel {
                to: falls,
                time: GameMinutes::from_hours(1),
            })
            .unwrap();
        let mid = party_map_point(&world, &spots, Some(&gen.roads));
        assert_ne!(mid, start);
        assert_ne!(mid, spots.of(falls));

        // Loading a new world with the party at Yhlgrym recentres the strategy view and moves the party token.
        let mut app = strategy_app(1920, 1080);
        open_strategy(&mut app);
        let mut other = first_leg();
        let yhlgrym = other.find_place("yhlgrym").unwrap();
        other.party_at = yhlgrym;
        other.party_site = None;
        other.party_pos = None;
        app.world_mut().write_message(LoadWorld(Box::new(other)));
        app.update();
        app.update();

        let expected_map = app.world().resource::<StrategySpots>().of(yhlgrym);
        assert_eq!(app.world().resource::<StrategyView>().centre, expected_map);
        let origin = *app.world().resource::<GroundOrigin>();
        let party_tf = {
            let w = app.world_mut();
            *w.query_filtered::<&Transform, With<StrategyPartyToken>>()
                .single(w)
                .unwrap()
        };
        assert_eq!(
            party_tf.translation,
            map_to_world_pos(expected_map, STRATEGY_PARTY_Y, origin)
        );
    }
}
