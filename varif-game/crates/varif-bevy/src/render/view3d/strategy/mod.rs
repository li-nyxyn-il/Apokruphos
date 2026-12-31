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
//! - **The held map.** Unless `P` or the `"3D map"` button says otherwise, the
//!   map is a sheet of parchment the player holds ([`HeldMap`]): the painted
//!   map pieces of [`crate::render::strategic`] on a dedicated render layer
//!   ([`PARCHMENT_LAYER`]), drawn into an image of their own so the painted
//!   art bypasses the 3D lighting and sky composite while sharing the exact
//!   same pan, 3 zoom tiers, picking and HUD. The way to the picked place is
//!   inked on it ([`MapRoute`]).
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
    biome_of, far_water, ground_height_coarse, overlay_of, PlaceId, RoadLine, RoadNet,
    World as VarifWorld, WorldCell, WorldGen, CELLS_PER_MAP_CELL, MAP_HEIGHT, MAP_WIDTH,
    STEP_METRES, SUB_STEPS,
};

use super::far::FarLevel;
use super::ground::{to_bevy_mesh, Ground, GroundOrigin, TerrainChunk, TerrainMaterial};
use super::surface::{
    pack_surface_vertex, SurfaceObjectId, SURFACE_ID_GROUND, SURFACE_ID_ROAD, SURFACE_ID_WATER,
};
use super::terrain::{TerrainColours, TerrainMesh, CELL_METRES};
use crate::game::camp_trip::CampTrip;
use crate::game::playback::{PlaybackQueue, Shown, Spot};
use crate::game::travel::{HudNote, MapOpen, SelectedPlace};
use crate::game::{GameWorld, Mode, WorldGeneration};
use crate::input::PointerGesture;
use crate::render::camera::{
    fit_projection, projection_matches, CanvasFit, CanvasGuard, CanvasSize, CanvasSubPixel,
    WorldCamera,
};
use crate::render::hud::{on_panel, BlocksTaps, BUTTON, INK, PANEL};
use crate::render::palette::Palette;
use crate::render::strategic::{
    cut_into_pieces, decode_picture, map_to_world, nearest_within, rect_centre, segment,
    shrink_nearest, zoom_about, GameLayout, Piece, MAP_PICTURE, MAP_SIZE, OVERVIEW_SHRINK,
    PIECE_SIDE,
};

mod camera;
mod camp_mark;
mod gestures;
mod held;
mod hud;
mod marks;
mod meshes;
mod overlays;
mod parchment;
mod pins;
mod route;
pub(crate) use camera::*;
pub(crate) use camp_mark::*;
pub(crate) use gestures::*;
pub(crate) use held::*;
pub(crate) use hud::*;
pub(crate) use marks::*;
pub use meshes::*;
pub(crate) use overlays::*;
pub(crate) use parchment::*;
pub(crate) use pins::*;
pub(crate) use route::*;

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
/// 12,192 m (40,000 ft) map peak, the macro relief that can raise a crest
/// about 173 m further, and all strategy overlays.
pub const STRATEGY_CAMERA_Y: f32 = 16_000.0;

/// Orthographic camera far clip distance, in metres. From
/// [`STRATEGY_CAMERA_Y`] this still reaches well below sea level.
pub const STRATEGY_CAMERA_FAR: f32 = 32_000.0;

/// Layer elevations for 3D overlays under the top-down orthographic camera
/// (no perspective parallax, guaranteed draw order above 12,192 m terrain
/// and the macro relief on its peaks).
pub const STRATEGY_ROAD_Y: f32 = 13_200.0;
pub const STRATEGY_PLACE_Y: f32 = 13_400.0;
pub const STRATEGY_CAMP_Y: f32 = 13_500.0;
pub const STRATEGY_PARTY_Y: f32 = 13_600.0;

/// Road ribbon width in art canvas pixels across all 3 zoom tiers. PLACEHOLDER.
pub const STRATEGY_ROAD_WIDTH_PX: f32 = 2.0;

/// Place token footprint radius in art canvas pixels across all 3 zoom tiers.
/// PLACEHOLDER.
pub const PLACE_TOKEN_RADIUS_PX: f32 = 3.0;

/// Party token footprint radius in art canvas pixels across all 3 zoom tiers.
/// PLACEHOLDER.
pub const PARTY_TOKEN_RADIUS_PX: f32 = 4.5;

/// The standing camp's token footprint radius in art canvas pixels.
/// PLACEHOLDER.
pub const CAMP_TOKEN_RADIUS_PX: f32 = 4.0;

/// Vertical scale of the 3D token meshes, in metres (fits cleanly between
/// overlay planes without z-fighting).
const TOKEN_HEIGHT_METRES: f32 = 40.0;

/// Surface object ID for the party token (`SURFACE_ID_OBJECT_BASE = 256`).
pub const SURFACE_ID_STRATEGY_PARTY: u16 = 511;

/// Surface object ID for the standing camp's token.
pub const SURFACE_ID_STRATEGY_CAMP: u16 = 508;

/// Surface object ID for the marks on the map.
pub const SURFACE_ID_STRATEGY_MARK: u16 = 507;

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
/// tier, and whether it is the painted parchment or the 3D relief.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct StrategyView {
    /// True while the map has the whole screen and the walked ground is not
    /// drawn: while the party travels, or stands where there is no ground to
    /// drop into, or while the player looks at the 3D relief.
    pub active: bool,
    /// True while the player holds the map up, standing on the ground, with
    /// the world still drawn round it. Never with [`StrategyView::active`].
    pub held: bool,
    /// Camera centre in map pixels (`[0..2770, 0..2316]`), before snapping.
    pub centre: Vec2,
    /// Active fixed orthographic zoom tier.
    pub zoom: StrategyZoom,
    /// True when showing the painted parchment map (`strategic.rs`), the one
    /// the player holds, in place of the 3D orthographic world.
    pub parchment: bool,
    /// Manual open flag for standalone 3D sessions without `State<Mode>` or
    /// when toggled via `M` outside a town.
    pub manual_open: bool,
}

impl Default for StrategyView {
    fn default() -> Self {
        Self {
            active: false,
            held: false,
            centre: MAP_CENTRE,
            zoom: StrategyZoom::default(),
            parchment: true,
            manual_open: false,
        }
    }
}

impl StrategyView {
    /// Whether the map is up, in the hands or over the whole screen: it has
    /// the pointer and the keys, and the party stands still.
    pub fn open(&self) -> bool {
        self.active || self.held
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

/// Marker for the 2D camera drawing the painted parchment map into the sheet's
/// own image ([`SheetImage`]) while the sheet shows.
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
    camp: Handle<Mesh>,
    mark: Handle<Mesh>,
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
    painting: Option<Task<Result<PaintedMap, String>>>,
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

/// The rivers and the shores of the lakes as map points, a map cell or more
/// apart: narrower than the map can show, they are drawn as lines.
pub fn water_polylines(gen: &WorldGen) -> Vec<Vec<Vec2>> {
    let Some(water) = gen.maps.water.data() else {
        return Vec::new();
    };
    let rivers = water
        .rivers
        .iter()
        .map(|river| river.course.iter().map(|point| point.cell).collect());
    let lakes = water.lakes.iter().map(|lake| {
        let shore = lake.shore.iter().chain(lake.shore.first());
        shore.map(|&(x, y)| WorldCell::new(x, y)).collect()
    });
    rivers
        .chain(lakes)
        .map(|cells: Vec<WorldCell>| {
            let mut points: Vec<Vec2> = Vec::new();
            for (i, &cell) in cells.iter().enumerate() {
                let point = world_cell_to_map(cell);
                let far = points.last().is_none_or(|last| last.distance(point) >= 1.0);
                if far || i + 1 == cells.len() {
                    points.push(point);
                }
            }
            points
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
        Spot::Field(cell) => world_cell_to_map(cell),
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
    spot_map_point(Shown::of(world).spot, world, spots, roads)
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

/// What is picked on the map, for the HUD.
#[derive(Clone, Debug, Default)]
pub struct PickedWords {
    pub place: Option<PlaceId>,
    /// The name of the pin or mark picked in place of one.
    pub pin: Option<String>,
    /// The party is on its way to its own camp.
    pub to_camp: bool,
    /// The way there, in words.
    pub way: Option<String>,
}

/// What the player does in the world, for the HUD's hint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    #[default]
    Walking,
    /// Looking up at the stars.
    Gazing,
    /// Watching the way go by ([`crate::render::view3d::time_lapse`]).
    Watching,
    /// Looking for a point to mark ([`crate::render::view3d::sighting`]).
    Sighting,
}

/// Status HUD text for the 3D view.
pub fn strategy_hud_text(
    world: &VarifWorld,
    shown: &Shown,
    picked: PickedWords,
    note: Option<&str>,
    strategy: &StrategyView,
    doing: Doing,
) -> String {
    let PickedWords {
        place: selected,
        pin,
        to_camp,
        way,
    } = picked;
    let strategy_active = strategy.open();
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
            // Roads out of a town may share their first stretch: walking one,
            // the party is only on the road out, or the road in.
            Spot::Road { from, fraction, .. } if !strategy_active && fraction < 0.5 => {
                format!("On the road out of {}", name(from))
            }
            Spot::Road { to, .. } if !strategy_active => format!("On the road to {}", name(to)),
            Spot::Field(_) => "In open country".to_string(),
            Spot::Road { from, to, .. } => {
                format!("On the road from {} to {}", name(from), name(to))
            }
            Spot::Place(place) => {
                format!("At {}{}", name(place), site(place).unwrap_or_default())
            }
        },
        format!("{}, {:02}:{:02}", moment.date, moment.hour, moment.minute),
    ];
    let way_there = way.clone();
    if let Some(place) = selected.and_then(|id| world.place(id)) {
        let region = place
            .region
            .as_ref()
            .and_then(|key| world.region(key))
            .map(|region| format!(", {}", region.name))
            .unwrap_or_default();
        let way = way
            .filter(|_| strategy_active)
            .map(|way| format!(": {way}"))
            .unwrap_or_default();
        lines.push(format!("Selected: {}{region}{way}", place.name));
    }
    let chosen = selected.is_some() || pin.is_some();
    if let Some(name) = pin {
        let way = way_there.unwrap_or("no way there on foot".to_string());
        lines.push(if strategy_active {
            format!("Selected: {name}: {way}")
        } else {
            format!("Selected: {name}")
        });
    }
    let camp = world.standing_camp.as_ref().filter(|_| strategy_active);
    lines.extend(camp.map(|camp| camp_line(world, camp, to_camp)));
    lines.extend(note.map(str::to_string));
    let hint = if strategy.held && chosen {
        // Short, to keep off the sheet.
        "Travel to set out. M to put the map away. P for 3D map."
    } else if strategy.held {
        "Drag to pan. Scroll or pinch to zoom. Tap any point, then Travel.\nM to put the map away. P for 3D map."
    } else if strategy_active {
        if strategy.parchment {
            "Drag to pan. Scroll or pinch to zoom. Tap any point. P for 3D map."
        } else {
            "Drag to pan. Scroll or pinch to zoom. Tap any point. P for parchment."
        }
    } else if doing == Doing::Watching {
        "Space to be there at once. M to see it on the map."
    } else if doing == Doing::Sighting {
        "Click a point in the distance to mark it on your map. Right-drag to look round.\nX or Esc to leave it."
    } else if doing == Doing::Gazing {
        "Click a constellation to pick it, or the sky to look round. T lets an hour pass. N to look down."
    } else if world.fights_live() && crate::render::fight::anyone_to_tell(world) {
        "Click to strike, hold right to guard, E to grab, Shift to sprint. Tab to lock onto a foe.\nF sends your people at a foe, and G chooses whom you tell.\nZ for another weapon. I for your packs. Space to pause. V for view."
    } else if world.fights_live() {
        "Click to strike, hold right to guard, E to grab, Shift to sprint. Tab to lock onto a foe.\nZ for another weapon. I for your packs. Space to pause. V for view."
    } else if world.fight.is_some() {
        "Q/E to turn. Scroll to come nearer. G for the grid."
    } else if world.camped {
        "At camp. Click to look round, Esc for the cursor. V for view. M for map."
    } else {
        "W/S to walk, Shift to hurry. Click to look round, Esc for the cursor. H to hunt. V for view. M for map.\nX to mark a place you can see."
    };
    lines.push(hint.to_string());
    lines.extend(breath_hint(world).map(str::to_string));
    lines.extend(riding_hint(world).map(str::to_string));
    lines.extend(words_hint(world));
    lines.join("\n")
}

/// Why Shift does less than it did, once nothing is left to sprint with.
fn breath_hint(world: &VarifWorld) -> Option<&'static str> {
    let active = world.fight.as_ref()?;
    let live = active.live.as_ref()?;
    if !live.is_spent(&active.fight) {
        return None;
    }
    let me = active.fight.fighter(live.player?)?;
    Some(match me.ridden() {
        Some(_) => "Your horse is spent. Shift makes it go only a little faster.",
        None => "You are spent. Shift makes you go only a little faster.",
    })
}

/// What the player can do on horseback in a fight in real time.
fn riding_hint(world: &VarifWorld) -> Option<&'static str> {
    let active = world.fight.as_ref()?;
    let me = active.fight.fighter(active.live.as_ref()?.player?)?;
    me.ridden()?;
    Some("H gets everyone down from their horses. You can't grab from the saddle.")
}

/// What the player can say against the spirits of a fight in real time.
fn words_hint(world: &VarifWorld) -> Option<String> {
    let active = world.fight.as_ref()?;
    let live = active.live.as_ref()?;
    let fighters = &active.fight.fighters;
    fighters.values().find(|f| f.spirit.is_some())?;
    let mut keys = vec!["Q raises a ward."];
    keys.push(if fighters.get(&live.player?)?.rites.litany {
        "R speaks the rite at the spirit you look at."
    } else {
        "You don't know the litany, so you can't speak a rite."
    });
    if crate::render::fight::anyone_to_tell(world) {
        keys.push("X calls a friend's name to ward them.");
    }
    Some(keys.join(" "))
}

/// Checks if the strategy view's `MAP_SIZE` matches `MAP_WIDTH × MAP_HEIGHT`.
pub const fn map_dimensions_match() -> bool {
    MAP_SIZE.x == MAP_WIDTH && MAP_SIZE.y == MAP_HEIGHT
}

#[cfg(test)]
mod tests;
