//! The town view: a place's `TownGrid` drawn as placeholder blocks, with
//! the party's figure walking it (design, "Depth sorting and layering" and
//! the C1 "View side").
//!
//! The core owns where the party stands. The view keeps a [`Stroll`], a
//! path and how far along it the figure is, and moves it toward what the
//! core says each frame: smoothly between the real-time clock's whole
//! minutes, and along the grid's own path when a turn-based walk arrives at
//! once.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::Projection;
use bevy::image::ImageSampler;
use bevy::math::IVec2;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::sprite::Anchor;
use bevy::sprite_render::{check_entities_needing_specialization, SpriteMeshMaterial};
use bevy::window::PrimaryWindow;
use varif_core::pump::is_running;
use varif_core::town::{TownGrid, TownWalk, SUBCELLS_PER_CELL, WALK_CELLS_PER_MINUTE};
use varif_core::{Command, PlaceId, TownCell, World as VarifWorld};

use super::iso::{
    cell_at, cell_to_world, depth_z, Heights, GROUND_BAND, OBJECTS_BAND, STEP_PX, TILE_H, TILE_W,
};
use super::people::{npc_under, PendingTalk, Talk, TownNpc};
use crate::game::clock::ClockCarry;
use crate::game::playback::PlaybackQueue;
use crate::game::travel::MapOpen;
use crate::game::{GameCommand, GameSet, GameWorld, Mode, PersonRef, WorldGeneration};
use crate::input::PointerGesture;
use crate::render::camera::{
    canvas_to_world, fit_projection, projection_matches, CanvasFit, CanvasSize, WorldCamera,
};
use crate::render::hud::{on_panel, BlocksTaps};

/// How fast the figure may walk on screen, in cells a real second, when it
/// is catching up or showing a turn-based walk. ASSUMPTION.
pub const STROLL_CELLS_PER_SECOND: f32 = 6.0;

/// A town height as the town view draws it: 0 to 255 steps above the
/// town's base. The rules take any `i16` (C2 step 31); the town view clamps
/// until the generated world is drawn (step 37).
pub fn view_height(height: i16) -> u8 {
    height.clamp(0, i16::from(u8::MAX)) as u8
}

/// A grid's heights, as `cell_at` reads them.
pub struct GridHeights<'a>(pub &'a TownGrid);

impl Heights for GridHeights<'_> {
    fn max_height(&self) -> u8 {
        let grid = self.0;
        (0..grid.depth())
            .flat_map(|y| (0..grid.width()).map(move |x| (x, y)))
            .filter_map(|(x, y)| grid.height_at(x, y))
            .map(view_height)
            .max()
            .unwrap_or(0)
    }

    fn height_at(&self, cell: IVec2) -> Option<u8> {
        let x = u32::try_from(cell.x).ok()?;
        let y = u32::try_from(cell.y).ok()?;
        self.0.height_at(x, y).map(view_height)
    }
}

/// What a cell looks like in the placeholder art.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CellLook {
    Open,
    Country,
    Water,
    Blocked,
    Ramp,
    Site,
}

/// The look of `cell` on `grid`.
pub fn cell_look(grid: &TownGrid, (x, y): (u32, u32)) -> CellLook {
    let cell = grid.cell(x, y);
    if cell == Some(TownCell::Water) {
        CellLook::Water
    } else if !grid.walkable(x, y) {
        CellLook::Blocked
    } else if grid.ramp(x, y) {
        CellLook::Ramp
    } else if grid.sites.values().any(|cell| *cell == (x, y)) {
        CellLook::Site
    } else if cell == Some(TownCell::Paved) {
        CellLook::Open
    } else {
        CellLook::Country
    }
}

/// The top colour of each look. Placeholders until Iyve's tiles.
fn top_colour(look: CellLook) -> Color {
    match look {
        CellLook::Open => Color::srgb(0.55, 0.5, 0.36),
        CellLook::Country => Color::srgb(0.42, 0.47, 0.27),
        CellLook::Water => Color::srgb(0.18, 0.4, 0.44),
        CellLook::Blocked => Color::srgb(0.24, 0.21, 0.19),
        CellLook::Ramp => Color::srgb(0.64, 0.46, 0.3),
        CellLook::Site => Color::srgb(0.8, 0.68, 0.4),
    }
}

/// A colour darkened by `shade` (1 keeps it), as RGBA bytes.
fn shaded(colour: Color, shade: f32) -> [u8; 4] {
    let srgba = colour.to_srgba();
    let byte = |v: f32| (v * shade * 255.0).round().clamp(0.0, 255.0) as u8;
    [byte(srgba.red), byte(srgba.green), byte(srgba.blue), 255]
}

/// A placeholder block for a cell `h` steps up: its floor diamond on top
/// and its two side faces below, 32 × (16 + 16h) pixels, transparent
/// outside the shape.
pub fn block_image(h: u8, look: CellLook) -> Image {
    let (width, tile_h) = (TILE_W as u32, TILE_H as u32);
    let rise = u32::from(h) * STEP_PX as u32;
    let height = tile_h + rise;
    let colour = top_colour(look);
    let (top, rim) = (shaded(colour, 1.0), shaded(colour, 0.85));
    let (left, right) = (shaded(colour, 0.7), shaded(colour, 0.5));
    let (half_w, half_h) = (TILE_W / 2.0, TILE_H / 2.0);

    let mut data = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            // Pixel centres, measured from the picture's top-left.
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            let across = (cx - half_w).abs();
            let inside = across / half_w + (cy - half_h).abs() / half_h;
            // The top diamond's lower edge, under this column.
            let lower = TILE_H - across / 2.0;
            let pixel = if inside <= 1.0 {
                Some(if inside > 0.8 { rim } else { top })
            } else if cy > lower && cy <= lower + rise as f32 {
                Some(if cx < half_w { left } else { right })
            } else {
                None
            };
            if let Some(pixel) = pixel {
                let at = ((y * width + x) * 4) as usize;
                data[at..at + 4].copy_from_slice(&pixel);
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// Where a block's sprite centre goes, relative to the town's root, so its
/// top diamond sits on `cell_to_world`.
pub fn tile_point(x: u32, y: u32, h: u8) -> Vec2 {
    let top = cell_to_world(x as f32, y as f32, f32::from(h));
    // The picture's centre is half the faces' height below the top's.
    top - Vec2::new(0.0, f32::from(h) * STEP_PX / 2.0)
}

/// A block's draw order: floor at the ground in the ground band, anything
/// raised in the objects band where it can hide a figure behind it.
pub fn tile_z(x: u32, y: u32, h: u8) -> f32 {
    let band = if h == 0 { GROUND_BAND } else { OBJECTS_BAND };
    depth_z(band, x as f32, y as f32, f32::from(h))
}

/// What the core says about the party on the grid now.
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    /// Walking `path`, `along` cells from its start.
    Walking { path: Vec<(u32, u32)>, along: f32 },
    /// Standing on a cell.
    Standing((u32, u32)),
}

/// The party's goal on its place's grid, or `None` off any grid. In real
/// time the core walks the party second by second; a walk also counts the
/// real time not yet a game second, `carry_ms` at the world's time scale,
/// so the figure moves smoothly between the clock's seconds and meets the
/// core at each one.
pub fn goal_of(world: &VarifWorld, carry_ms: u128) -> Option<Goal> {
    if world.away() {
        return None;
    }
    let place = world.place(world.party_at)?;
    place.grid.as_ref()?;
    if let Some(walk) = &world.town_walk {
        return Some(Goal::Walking {
            path: walk.path.clone(),
            along: walk_along(world, walk, carry_ms),
        });
    }
    // A party that has not moved since it came in stands at its gate.
    let cell = world
        .party_cell()
        .or_else(|| place.gate_for(None).and_then(|gate| place.site_cell(gate)))?;
    Some(Goal::Standing(cell))
}

/// How far along `walk` the walker is, in cells. In real time the core
/// walks second by second, so this also counts the real time not yet a game
/// second, `carry_ms` at the world's time scale: a figure then moves
/// smoothly between the clock's seconds and meets the core at each one.
pub fn walk_along(world: &VarifWorld, walk: &TownWalk, carry_ms: u128) -> f32 {
    let mut along = walk.walked as f32 / SUBCELLS_PER_CELL as f32;
    if is_running(world) {
        let second = (carry_ms as f32 * world.time_scale as f32 / MS_PER_SECOND).min(1.0);
        along += second * WALK_CELLS_PER_MINUTE as f32 / 60.0;
    }
    along.min(walk.steps() as f32)
}

/// Real milliseconds in a game second at 1×.
const MS_PER_SECOND: f32 = 1_000.0;

/// How far the figure may go this frame, in cells, for `seconds` of real
/// time: [`STROLL_CELLS_PER_SECOND`], or faster when the real-time clock
/// walks faster than that.
pub fn stroll_step(world: &VarifWorld, seconds: f32) -> f32 {
    let clock = if is_running(world) {
        let per_second = WALK_CELLS_PER_MINUTE as f32 * world.time_scale as f32 / 60.0;
        per_second * 1.5
    } else {
        0.0
    };
    STROLL_CELLS_PER_SECOND.max(clock) * seconds
}

/// The figure's walk on screen: a path and how far along it, in cells.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Stroll {
    path: Vec<(u32, u32)>,
    along: f32,
}

impl Stroll {
    /// Standing on a cell.
    pub fn at(cell: (u32, u32)) -> Stroll {
        Stroll {
            path: vec![cell],
            along: 0.0,
        }
    }

    /// Already where `goal` says: partway along a walk, or on a cell.
    pub fn on(goal: &Goal) -> Stroll {
        match goal {
            Goal::Walking { path, along } => Stroll {
                path: path.clone(),
                along: *along,
            },
            Goal::Standing(cell) => Stroll::at(*cell),
        }
    }

    /// Steps from the path's first cell to its last.
    fn steps(&self) -> f32 {
        self.path.len().saturating_sub(1) as f32
    }

    /// The cells the figure is between, and how far it is from the first.
    fn between(&self) -> ((u32, u32), (u32, u32), f32) {
        let index = (self.along.floor().max(0.0) as usize).min(self.path.len() - 1);
        let here = self.path[index];
        let next = self.path.get(index + 1).copied().unwrap_or(here);
        (here, next, self.along - index as f32)
    }

    /// The fractional cell under the figure's feet.
    pub fn point(&self) -> Vec2 {
        let (here, next, part) = self.between();
        let here = Vec2::new(here.0 as f32, here.1 as f32);
        let next = Vec2::new(next.0 as f32, next.1 as f32);
        here + (next - here) * part
    }

    /// The surface height under the figure, eased across a step.
    pub fn height(&self, grid: &TownGrid) -> f32 {
        let (here, next, part) = self.between();
        let height = |(x, y): (u32, u32)| f32::from(grid.height_at(x, y).unwrap_or(0));
        height(here) + (height(next) - height(here)) * part
    }

    /// The cell the figure sorts on among the blocks, and its height.
    ///
    /// A raised block covers its whole cell, so a key from the fractional
    /// point under the feet sinks the figure into the block it stands on
    /// whenever it walks away from the camera. Instead it sorts on a cell
    /// it stands on top of:
    /// - across level ground, the nearer of the two cells, since it is on
    ///   top of both;
    /// - up or down a step, the cell it is leaving until halfway, then the
    ///   cell it is entering. Below a step nearer the camera, its feet are
    ///   behind that step until it is up.
    pub fn sort_cell(&self, grid: &TownGrid) -> ((u32, u32), f32) {
        let (here, next, part) = self.between();
        let height = |(x, y): (u32, u32)| f32::from(grid.height_at(x, y).unwrap_or(0));
        let cell = if height(here) == height(next) {
            if next.0 + next.1 > here.0 + here.1 {
                next
            } else {
                here
            }
        } else if part < 0.5 {
            here
        } else {
            next
        };
        (cell, height(cell))
    }

    /// True while the figure has not reached the end of its path.
    pub fn moving(&self) -> bool {
        self.along < self.steps()
    }

    /// Whether the figure can go on along `path` from where it is: it is on
    /// that path already, or has finished one that ends where it begins.
    pub fn joins(&self, path: &[(u32, u32)]) -> bool {
        self.path == path || (!self.moving() && path.first() == Some(&self.end()))
    }

    /// The last cell of the path.
    fn end(&self) -> (u32, u32) {
        *self.path.last().expect("a stroll has at least one cell")
    }

    /// Moves toward `goal` by at most `step` cells.
    ///
    /// A new walk in the core is taken up from its first cell, where the
    /// core has the party. A cell reached at once, as a turn-based walk is,
    /// is walked on screen along the grid's own path from the figure's
    /// nearest cell; with no path there, the figure is put on it.
    pub fn follow(&mut self, grid: &TownGrid, goal: &Goal, step: f32) {
        let target = match goal {
            Goal::Walking { path, along } => {
                if self.path != *path {
                    *self = Stroll {
                        path: path.clone(),
                        along: 0.0,
                    };
                }
                along.min(self.steps())
            }
            Goal::Standing(cell) => {
                if self.end() != *cell {
                    let (here, next, part) = self.between();
                    let nearest = if part < 0.5 { here } else { next };
                    *self = match grid.path(nearest, *cell) {
                        Some(path) => Stroll { path, along: 0.0 },
                        None => Stroll::at(*cell),
                    };
                }
                self.steps()
            }
        };
        self.along = if target >= self.along {
            (self.along + step).min(target)
        } else {
            (self.along - step).max(target)
        };
    }

    /// Moves toward the party's current core goal without cloning the walk
    /// path when the path has not changed.
    fn follow_world(&mut self, world: &VarifWorld, grid: &TownGrid, carry_ms: u128, step: f32) {
        if world.away() {
            return;
        }
        let target = if let Some(walk) = &world.town_walk {
            if self.path.as_slice() != walk.path.as_slice() {
                *self = Stroll {
                    path: walk.path.clone(),
                    along: 0.0,
                };
            }
            walk_along(world, walk, carry_ms)
        } else {
            let Some(place) = world.place(world.party_at) else {
                return;
            };
            let Some(cell) = world
                .party_cell()
                .or_else(|| place.gate_for(None).and_then(|gate| place.site_cell(gate)))
            else {
                return;
            };
            if self.end() != cell {
                let (here, next, part) = self.between();
                let nearest = if part < 0.5 { here } else { next };
                *self = match grid.path(nearest, cell) {
                    Some(path) => Stroll { path, along: 0.0 },
                    None => Stroll::at(cell),
                };
            }
            self.steps()
        };
        self.along = if target >= self.along {
            (self.along + step).min(target)
        } else {
            (self.along - step).max(target)
        };
    }
}

/// Which view is drawn now.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShownView {
    /// The strategic map.
    #[default]
    Map,
    /// The town the party stands in.
    Town,
}

/// True when the strategic map is drawn. An app with no town view always
/// draws the map.
pub fn map_shown(view: Option<Res<ShownView>>) -> bool {
    view.is_none_or(|view| *view == ShownView::Map)
}

/// True when the party stands in a place with a town grid to draw.
pub fn in_a_town(world: &VarifWorld) -> bool {
    !world.away()
        && world
            .place(world.party_at)
            .is_some_and(|place| place.grid.is_some())
}

/// Whether the town view shows: in a place the core shows as a place, with
/// a grid to draw, once playback has caught up, unless the map is open.
pub fn town_shown(mode: Mode, has_grid: bool, busy: bool, map_open: bool) -> bool {
    mode == Mode::Place && has_grid && !busy && !map_open
}

/// Where a town is drawn in the world. ASSUMPTION: well clear of the
/// strategic map, until towns are placed in the one world frame (C2).
pub const TOWN_ORIGIN: Vec2 = Vec2::new(0.0, 20_000.0);

/// The Tier 1 canvas, in a landscape window (design, "Mapping to Xuako's
/// modes and scales": in town, 480 × 270).
pub const TIER_1_CANVAS: UVec2 = UVec2::new(480, 270);

/// The Tier 1 canvas for a window of this shape, turned upright for a
/// portrait window, as the map's is.
pub fn town_canvas_for_window(window: UVec2) -> UVec2 {
    if window.y > window.x {
        UVec2::new(TIER_1_CANVAS.y, TIER_1_CANVAS.x)
    } else {
        TIER_1_CANVAS
    }
}

/// The drawn town, by place.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TownRoot(pub PlaceId);

/// A cell's block.
#[derive(Component)]
pub struct TownTile;

/// The side of the squares a town's blocks are drawn in, in cells.
const SQUARE: u32 = 16;

/// How many squares are drawn each way round the figure's own: more than the
/// canvas shows, up or down a hill too.
const SQUARES_ROUND: u32 = 3;

/// The squares of a town drawn now. A true-scale town has hundreds of
/// thousands of cells, so only those round the figure have blocks.
#[derive(Component, Default)]
struct DrawnSquares(HashMap<(u32, u32), Entity>);

/// The party's figure in town.
#[derive(Component)]
pub struct TownFigure;

/// The placeholder figure: a standing shape, feet on its cell.
pub(crate) const FIGURE_SIZE: Vec2 = Vec2::new(10.0, 22.0);
const FIGURE_COLOUR: Color = Color::srgb(0.85, 0.18, 0.15);
const RIM_COLOUR: Color = Color::srgb(0.08, 0.06, 0.05);

/// Lifts the party's figure above its own cell's block, below the next
/// cell's.
pub(crate) const FIGURE_LIFT: f32 = 0.001 / 16.0;

/// How far a figure's rim sits under the figure: a quarter of the party's
/// lift, so on one cell an NPC and their rim, lifted
/// [`crate::render::view2d::people::NPC_LIFT`], both stay under the party's rim.
const RIM_DROP: f32 = FIGURE_LIFT / 4.0;

/// Cached placeholder block textures, keyed by `(height, look)`, so
/// re-entering a town does not re-rasterize every tile on the CPU.
#[derive(Resource, Default)]
pub(crate) struct TownBlockCache(HashMap<(u8, CellLook), Handle<Image>>);

/// System set that builds the town and flushes its spawned entities before
/// the camera, figure walk and NPC spawning read them on the same frame.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct TownBuilt;

/// The town view: choosing it, drawing the town, walking the figure, and
/// taps that walk the party.
pub struct TownViewPlugin;

impl Plugin for TownViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(super::people::PeoplePlugin)
            .init_resource::<ShownView>()
            .init_resource::<TownBlockCache>()
            .add_message::<PointerGesture>()
            .add_systems(
                Update,
                tap_cells
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                choose_view
                    .in_set(GameSet::Sync)
                    .after(crate::game::playback::queue_events)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (build_town, ApplyDeferred, draw_squares, ApplyDeferred)
                    .chain()
                    .in_set(TownBuilt)
                    .in_set(GameSet::Presentation)
                    .after(crate::game::playback::play)
                    .run_if(resource_exists::<GameWorld>)
                    .before(crate::render::camera::resize_canvas),
            )
            .add_systems(
                Update,
                (
                    walk_figure,
                    place_town_camera.run_if(|view: Res<ShownView>| *view == ShownView::Town),
                )
                    .chain()
                    .in_set(GameSet::Presentation)
                    .after(TownBuilt)
                    .run_if(resource_exists::<GameWorld>)
                    .before(crate::render::camera::resize_canvas),
            )
            .add_systems(
                PostUpdate,
                requeue_moved_sprites
                    .after(TransformSystems::Propagate)
                    .before(check_entities_needing_specialization::<SpriteMeshMaterial>),
            );
    }
}

/// Picks the view from the mode, the queue and the Map button. The map
/// closes by itself once the party has left the place.
fn choose_view(
    game: Res<GameWorld>,
    mode: Res<State<Mode>>,
    queue: Option<Res<PlaybackQueue>>,
    mut map_open: Option<ResMut<MapOpen>>,
    mut view: ResMut<ShownView>,
) {
    let mode = *mode.get();
    if mode != Mode::Place {
        if let Some(open) = map_open.as_mut() {
            open.set_if_neq(MapOpen(false));
        }
    }
    let busy = queue.is_some_and(|queue| queue.0.busy());
    let open = map_open.is_some_and(|open| open.0);
    let wanted = if town_shown(mode, in_a_town(&game.0), busy, open) {
        ShownView::Town
    } else {
        ShownView::Map
    };
    view.set_if_neq(wanted);
}

/// Draws the party's town when the town view shows, and hides it while the
/// map is looked at from inside it. Once the party has left the place, or a
/// new world is loaded, the town is cleared away so coming back draws it
/// afresh with the figure where the core puts the party.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_town(
    mut commands: Commands,
    game: Res<GameWorld>,
    generation: Res<WorldGeneration>,
    mut built_for: Local<Option<u32>>,
    view: Res<ShownView>,
    mut roots: Query<(Entity, &TownRoot, &mut Visibility)>,
) {
    let world = &game.0;
    let reloaded = *built_for != Some(generation.0);
    *built_for = Some(generation.0);
    let here = in_a_town(world).then_some(world.party_at);
    let wanted = here.filter(|_| *view == ShownView::Town);
    let mut drawn = false;
    for (entity, root, mut visibility) in &mut roots {
        if reloaded || Some(root.0) != here {
            commands.entity(entity).despawn();
        } else if wanted.is_some() {
            visibility.set_if_neq(Visibility::Inherited);
            drawn = true;
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
    let Some(place_id) = wanted.filter(|_| !drawn) else {
        return;
    };
    let Some(grid) = world.place(place_id).and_then(|place| place.grid.as_ref()) else {
        return;
    };

    let start = match goal_of(world, 0) {
        Some(Goal::Walking { path, .. }) => path[0],
        Some(Goal::Standing(cell)) => cell,
        None => (0, 0),
    };
    commands
        .spawn((
            TownRoot(place_id),
            DrawnSquares::default(),
            Transform::from_translation(TOWN_ORIGIN.extend(0.0)),
            Visibility::Inherited,
        ))
        .with_children(|root| {
            root.spawn((
                standing_figure(FIGURE_COLOUR, Stroll::at(start), grid, FIGURE_LIFT),
                TownFigure,
            ));
        });
}

/// Draws the blocks of the squares round the figure, and clears those it has
/// left behind.
fn draw_squares(
    mut commands: Commands,
    game: Res<GameWorld>,
    mut roots: Query<(Entity, &TownRoot, &mut DrawnSquares)>,
    figures: Query<(&ChildOf, &Stroll), With<TownFigure>>,
    mut cache: ResMut<TownBlockCache>,
    mut images: ResMut<Assets<Image>>,
) {
    for (parent, stroll) in &figures {
        let Ok((root, place, mut drawn)) = roots.get_mut(parent.parent()) else {
            continue;
        };
        let place = game.0.place(place.0);
        let Some(grid) = place.and_then(|place| place.grid.as_ref()) else {
            continue;
        };
        let at = stroll.point().as_uvec2() / SQUARE;
        let near = |(x, y): (u32, u32)| {
            x.abs_diff(at.x) <= SQUARES_ROUND && y.abs_diff(at.y) <= SQUARES_ROUND
        };
        // One more square each way is kept, so that walking to and fro over
        // an edge draws nothing afresh.
        drawn.0.retain(|&(x, y), square| {
            let keep = x.abs_diff(at.x).max(y.abs_diff(at.y)) <= SQUARES_ROUND + 1;
            if !keep {
                commands.entity(*square).despawn();
            }
            keep
        });
        let (across, deep) = (grid.width().div_ceil(SQUARE), grid.depth().div_ceil(SQUARE));
        let squares = (0..deep).flat_map(|y| (0..across).map(move |x| (x, y)));
        for square in squares.filter(|&square| near(square)) {
            if drawn.0.contains_key(&square) {
                continue;
            }
            let mut tile = |x: u32, y: u32| {
                let h = view_height(grid.height_at(x, y).unwrap_or(0));
                let look = cell_look(grid, (x, y));
                let image = cache
                    .0
                    .entry((h, look))
                    .or_insert_with(|| images.add(block_image(h, look)))
                    .clone();
                (
                    Sprite::from_image(image),
                    Transform::from_translation(tile_point(x, y, h).extend(tile_z(x, y, h))),
                    TownTile,
                )
            };
            let (left, top) = (square.0 * SQUARE, square.1 * SQUARE);
            let entity = commands
                .spawn((Transform::default(), Visibility::Inherited, ChildOf(root)))
                .with_children(|parent| {
                    for y in top..(top + SQUARE).min(grid.depth()) {
                        for x in left..(left + SQUARE).min(grid.width()) {
                            parent.spawn(tile(x, y));
                        }
                    }
                })
                .id();
            drawn.0.insert(square, entity);
        }
    }
}

/// A placeholder standing figure in `colour`, with a dark rim, where
/// `stroll` puts it on `grid`, lifted `lift` above its cell's block.
pub(crate) fn standing_figure(
    colour: Color,
    stroll: Stroll,
    grid: &TownGrid,
    lift: f32,
) -> impl Bundle {
    (
        Sprite::from_color(colour, FIGURE_SIZE),
        Anchor::BOTTOM_CENTER,
        figure_transform(&stroll, grid, lift),
        stroll,
        children![(
            Sprite::from_color(RIM_COLOUR, FIGURE_SIZE + Vec2::splat(2.0)),
            Anchor::BOTTOM_CENTER,
            Transform::from_xyz(0.0, -1.0, -RIM_DROP),
        )],
    )
}

/// Where a figure stands, relative to the town's root, and its draw order
/// among the blocks: `lift` above the block of the cell it sorts on.
pub(crate) fn figure_transform(stroll: &Stroll, grid: &TownGrid, lift: f32) -> Transform {
    let at = stroll.point();
    let h = stroll.height(grid);
    let (cell, cell_h) = stroll.sort_cell(grid);
    let z = depth_z(OBJECTS_BAND, cell.0 as f32, cell.1 as f32, cell_h) + lift;
    Transform::from_translation(cell_to_world(at.x, at.y, h).extend(z))
}

/// Walks the figure toward where the core has the party.
fn walk_figure(
    game: Res<GameWorld>,
    time: Res<Time>,
    carry: Option<Res<ClockCarry>>,
    roots: Query<&TownRoot>,
    mut figures: Query<(&ChildOf, &mut Stroll, &mut Transform), With<TownFigure>>,
) {
    let world = &game.0;
    let carry = carry.map_or(0, |carry| carry.0);
    for (parent, mut stroll, mut transform) in &mut figures {
        let Ok(root) = roots.get(parent.parent()) else {
            continue;
        };
        if root.0 != world.party_at {
            continue;
        }
        let Some(grid) = world.place(root.0).and_then(|place| place.grid.as_ref()) else {
            continue;
        };
        stroll.follow_world(world, grid, carry, stroll_step(world, time.delta_secs()));
        let wanted = figure_transform(&stroll, grid, FIGURE_LIFT);
        if *transform != wanted {
            *transform = wanted;
        }
    }
}

/// Draws a sprite whose depth changed in the order of where it now is.
///
/// Bevy 0.20 draws a sprite as a 2D mesh in a retained, sorted phase, and
/// the sort key is the z the sprite had when it was queued
/// (`bevy_sprite_render`, `queue_material2d_meshes`; `Transparent2d` never
/// recalculates it). A sprite is queued again only when its mesh, material
/// or visibility changes, so a figure that only moves keeps the z it was
/// drawn with when the town was built and is drawn under every block queued
/// above that. Marking its mesh changed when its z changes queues it again
/// at its z now without requeuing sprites that only moved in X/Y.
#[allow(clippy::type_complexity)]
fn requeue_moved_sprites(
    mut last_z: Local<HashMap<Entity, f32>>,
    mut removed: RemovedComponents<Sprite>,
    mut sprites: Query<
        (Entity, &GlobalTransform, &mut Mesh2d),
        (With<Sprite>, Changed<GlobalTransform>),
    >,
) {
    for entity in removed.read() {
        last_z.remove(&entity);
    }
    for (entity, global, mut mesh) in &mut sprites {
        let z = global.translation().z;
        if last_z.insert(entity, z) != Some(z) {
            mesh.set_changed();
        }
    }
}

/// The Tier 1 canvas, and the camera on the figure on whole pixels.
fn place_town_camera(
    windows: Query<&Window, With<PrimaryWindow>>,
    mut canvas: ResMut<CanvasSize>,
    figures: Query<&Transform, (With<TownFigure>, Without<WorldCamera>)>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<WorldCamera>>,
) {
    if let Ok(window) = windows.single() {
        canvas.set_if_neq(CanvasSize(town_canvas_for_window(window.physical_size())));
    }
    let Ok(figure) = figures.single() else {
        return;
    };
    // The middle of the figure, not its feet, in the middle of the canvas.
    let at = (TOWN_ORIGIN + figure.translation.truncate() + Vec2::Y * FIGURE_SIZE.y / 2.0).round();
    for (mut transform, mut projection) in &mut cameras {
        if transform.translation.truncate() != at {
            transform.translation = at.extend(transform.translation.z);
        }
        if !projection_matches(&projection, canvas.0, 1.0) {
            fit_projection(&mut projection, canvas.0, 1.0);
        }
    }
}

/// A tap on the town walks the party to the cell under it: the highest
/// surface there, as the player sees it. A tap on someone goes to talk to
/// them instead ([`PendingTalk`]). Taps on the HUD are the HUD's, and the
/// town takes none while a conversation is open.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn tap_cells(
    mut gestures: MessageReader<PointerGesture>,
    view: Res<ShownView>,
    game: Res<GameWorld>,
    windows: Query<&Window, With<PrimaryWindow>>,
    fit: Option<Res<CanvasFit>>,
    canvas: Option<Res<CanvasSize>>,
    cameras: Query<&Transform, With<WorldCamera>>,
    panels: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>,
    npcs: Query<(&PersonRef, &Transform), (With<TownNpc>, Without<WorldCamera>)>,
    mut pending: ResMut<PendingTalk>,
    mut commands: MessageWriter<GameCommand>,
) {
    let world = &game.0;
    let grid = world
        .place(world.party_at)
        .and_then(|place| place.grid.as_ref());
    let (Some(grid), Some(fit), Some(canvas), Ok(window), Ok(camera)) =
        (grid, fit, canvas, windows.single(), cameras.single())
    else {
        gestures.clear();
        return;
    };
    if *view != ShownView::Town || world.conversation.is_some() || world.fight.is_some() {
        gestures.clear();
        return;
    }
    let camera = camera.translation.truncate();
    for gesture in gestures.read() {
        let PointerGesture::Tap { at } = gesture else {
            continue;
        };
        let physical = *at * window.scale_factor();
        if on_panel(&panels, physical) {
            continue;
        }
        let Some(on_canvas) = fit.window_to_canvas(physical, canvas.0) else {
            continue;
        };
        let point = canvas_to_world(on_canvas, canvas.0, camera, 1.0) - TOWN_ORIGIN;
        let cell =
            cell_at(point, &GridHeights(grid)).map(|(cell, _)| (cell.x as u32, cell.y as u32));
        let figures = npcs
            .iter()
            .map(|(person, transform)| (person.0, transform.translation));
        if let Some(person) = npc_under(world, point, cell, figures) {
            pending.0 = Some(Talk { person, tries: 0 });
        } else if let Some(cell) = cell {
            pending.0 = None;
            commands.write(GameCommand(Command::MoveTo { cell }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use varif_core::{Command, TimeMode};

    fn sthepenhall() -> TownGrid {
        let world = first_leg();
        let place = world
            .place(world.find_place("sthepenhall").unwrap())
            .unwrap();
        place.grid.clone().unwrap()
    }

    /// The sprites whose mesh changed this frame: those Bevy queues again
    /// into the sorted 2D phase, at the z they have now.
    #[derive(Resource, Default)]
    struct Requeued(Vec<Entity>);

    fn record_requeued(mut requeued: ResMut<Requeued>, meshes: Query<Entity, Changed<Mesh2d>>) {
        requeued.0 = meshes.iter().collect();
    }

    #[test]
    fn a_sprite_that_moves_is_queued_again_at_its_new_depth() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::transform::TransformPlugin))
            .init_resource::<Requeued>()
            .add_systems(
                PostUpdate,
                (requeue_moved_sprites, record_requeued)
                    .chain()
                    .after(TransformSystems::Propagate),
            );
        let still = app
            .world_mut()
            .spawn((Sprite::default(), Mesh2d::default(), Transform::default()))
            .id();
        let moving = app
            .world_mut()
            .spawn((Sprite::default(), Mesh2d::default(), Transform::default()))
            .id();
        app.update();
        app.update();
        assert!(app.world().resource::<Requeued>().0.is_empty());

        app.world_mut()
            .get_mut::<Transform>(moving)
            .unwrap()
            .translation
            .z = 2.5;
        app.update();
        assert_eq!(app.world().resource::<Requeued>().0, vec![moving]);
        assert_ne!(moving, still);
    }

    fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
        let width = image.width();
        let at = ((y * width + x) * 4) as usize;
        let data = image.data.as_ref().unwrap();
        [data[at], data[at + 1], data[at + 2], data[at + 3]]
    }

    #[test]
    fn cells_look_like_what_the_rules_say() {
        let grid = sthepenhall();
        assert_eq!(cell_look(&grid, (0, 0)), CellLook::Blocked);
        assert_eq!(cell_look(&grid, (2, 2)), CellLook::Open);
        // The market stands on (8, 4).
        assert_eq!(cell_look(&grid, (8, 4)), CellLook::Site);
        let yhlgrym = {
            let world = first_leg();
            let place = world.place(world.find_place("yhlgrym").unwrap()).unwrap();
            place.grid.clone().unwrap()
        };
        assert_eq!(cell_look(&yhlgrym, (4, 2)), CellLook::Ramp);
    }

    /// A floor block is one diamond; a raised block has two faces under
    /// its top, down to the block's bottom point.
    #[test]
    fn a_block_is_a_diamond_with_faces_under_it_when_raised() {
        let image = block_image(0, CellLook::Open);
        assert_eq!(image.size(), UVec2::new(32, 16));
        let middle = pixel(&image, 16, 8);
        assert_eq!(middle[3], 255);
        // The corners of the box are outside the diamond.
        assert_eq!(pixel(&image, 0, 0)[3], 0);
        assert_eq!(pixel(&image, 31, 15)[3], 0);

        let image = block_image(1, CellLook::Open);
        assert_eq!(image.size(), UVec2::new(32, 32));
        let top = pixel(&image, 16, 8);
        let left = pixel(&image, 2, 16);
        let right = pixel(&image, 30, 16);
        assert!(left[3] == 255 && right[3] == 255);
        assert_ne!(left, top);
        assert_ne!(right, top);
        assert_ne!(left, right);
        // The bottom point of the block, and nothing beside it.
        assert_eq!(pixel(&image, 16, 31)[3], 255);
        assert_eq!(pixel(&image, 0, 31)[3], 0);
    }

    #[test]
    fn a_block_s_top_sits_on_its_cell() {
        assert_eq!(tile_point(5, 2, 0), cell_to_world(5.0, 2.0, 0.0));
        // Two steps up: the top's centre is 8 rows below the picture's top,
        // and the picture is 48 rows tall.
        assert_eq!(tile_point(5, 2, 2), Vec2::new(48.0, -40.0));
        assert_eq!(tile_z(5, 2, 0), depth_z(GROUND_BAND, 5.0, 2.0, 0.0));
        assert_eq!(tile_z(5, 2, 2), depth_z(OBJECTS_BAND, 5.0, 2.0, 2.0));
    }

    #[test]
    fn a_turn_based_walk_is_walked_on_screen_along_the_grid() {
        let grid = sthepenhall();
        let mut stroll = Stroll::at((0, 5));
        let market = Goal::Standing((8, 4));
        stroll.follow(&grid, &market, 1.0);
        assert!(stroll.moving());
        assert_eq!(stroll.point(), Vec2::new(1.0, 5.0));
        // The same path the core walks.
        let path = grid.path((0, 5), (8, 4)).unwrap();
        stroll.follow(&grid, &market, 2.5);
        let between = path[3].0 as f32 + 0.5 * (path[4].0 as f32 - path[3].0 as f32);
        assert_eq!(stroll.point().x, between);
        stroll.follow(&grid, &market, 100.0);
        assert!(!stroll.moving());
        assert_eq!(stroll.point(), Vec2::new(8.0, 4.0));

        // From a cell no walk reaches, the figure jumps to the goal.
        let mut stroll = Stroll::at((0, 0));
        stroll.follow(&grid, &market, 1.0);
        assert_eq!(stroll.point(), Vec2::new(8.0, 4.0));
        assert!(!stroll.moving());
    }

    #[test]
    fn a_real_time_walk_is_followed_to_its_target() {
        let grid = sthepenhall();
        let path = grid.path((0, 5), (8, 4)).unwrap();
        let mut stroll = Stroll::at((0, 5));
        let goal = Goal::Walking {
            path: path.clone(),
            along: 2.0,
        };
        stroll.follow(&grid, &goal, 0.5);
        assert_eq!(stroll.point(), Vec2::new(0.5, 5.0));
        stroll.follow(&grid, &goal, 10.0);
        // Two cells along: the path turns north at column 1.
        assert_eq!(path[2], (1, 4));
        assert_eq!(stroll.point(), Vec2::new(1.0, 4.0));
        // The target only moves on; the figure never overshoots it.
        assert!(stroll.moving());
    }

    #[test]
    fn height_eases_across_a_step() {
        let grid = sthepenhall();
        // Row 2: column 11 is on the ground, column 12 one step up.
        assert_eq!(grid.height_at(11, 2), Some(0));
        assert_eq!(grid.height_at(12, 2), Some(1));
        let mut stroll = Stroll::at((11, 2));
        stroll.follow(&grid, &Goal::Standing((12, 2)), 0.5);
        assert_eq!(stroll.height(&grid), 0.5);
        stroll.follow(&grid, &Goal::Standing((12, 2)), 1.0);
        assert_eq!(stroll.height(&grid), 1.0);
    }

    #[test]
    fn in_real_time_the_goal_runs_on_between_seconds() {
        let mut world = first_leg();
        world
            .apply(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            })
            .unwrap();
        world.apply(Command::MoveTo { cell: (8, 4) }).unwrap();
        let Some(Goal::Walking { path, along }) = goal_of(&world, 0) else {
            panic!("the party is walking");
        };
        assert_eq!(path.first(), Some(&(0, 5)));
        assert_eq!(along, 0.0);
        // Half a second at 1×: half a second's walk.
        let Some(Goal::Walking { along, .. }) = goal_of(&world, 500) else {
            panic!("the party is walking");
        };
        let per_second = WALK_CELLS_PER_MINUTE as f32 / 60.0;
        assert!((along - per_second / 2.0).abs() < 1e-6, "{along}");
        // Two seconds in the core and a half not yet a second.
        world.advance_seconds(2);
        let Some(Goal::Walking { along, .. }) = goal_of(&world, 500) else {
            panic!("the party is walking");
        };
        let walked = world.town_walk.as_ref().unwrap().walked as f32 / 16.0;
        assert!(
            (along - (walked + per_second / 2.0)).abs() < 1e-6,
            "{along}"
        );
    }

    #[test]
    fn the_step_is_the_stroll_pace_or_the_clock_s_if_faster() {
        let mut world = first_leg();
        assert_eq!(stroll_step(&world, 0.5), STROLL_CELLS_PER_SECOND * 0.5);
        world
            .apply(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            })
            .unwrap();
        world.apply(Command::SetTimeScale { scale: 60 }).unwrap();
        // 40 cells a game minute, a game minute a real second, half again.
        assert_eq!(stroll_step(&world, 1.0), 60.0);
    }

    /// The cells whose blocks draw over the figure where `stroll` has it,
    /// with the number of the figure's pixels each one covers.
    fn covering(grid: &TownGrid, stroll: &Stroll) -> Vec<((u32, u32), usize)> {
        let figure = figure_transform(stroll, grid, FIGURE_LIFT).translation;
        // The figure and its rim, feet at `figure`.
        let half = FIGURE_SIZE.x / 2.0 + 1.0;
        let (low, high) = (figure.y - 1.0, figure.y + FIGURE_SIZE.y + 1.0);
        let mut found = Vec::new();
        for ty in 0..grid.depth() {
            for tx in 0..grid.width() {
                let th = view_height(grid.height_at(tx, ty).unwrap_or(0));
                if tile_z(tx, ty, th) <= figure.z {
                    continue;
                }
                let image = block_image(th, cell_look(grid, (tx, ty)));
                let centre = tile_point(tx, ty, th);
                let size = image.size();
                let data = image.data.as_ref().unwrap();
                let mut covered = 0;
                for py in 0..size.y {
                    for px in 0..size.x {
                        if data[((py * size.x + px) * 4 + 3) as usize] == 0 {
                            continue;
                        }
                        let at = centre
                            + Vec2::new(
                                px as f32 + 0.5 - size.x as f32 / 2.0,
                                size.y as f32 / 2.0 - (py as f32 + 0.5),
                            );
                        let inside = (at.x - figure.x).abs() < half && at.y > low && at.y < high;
                        covered += usize::from(inside);
                    }
                }
                if covered > 0 {
                    found.push(((tx, ty), covered));
                }
            }
        }
        found
    }

    /// True when a cell nearer the camera than `(x, y)` stands higher: it
    /// hides the lower part of someone there, as a wall in front would.
    fn behind_higher_ground(grid: &TownGrid, (x, y): (u32, u32)) -> bool {
        let here = grid.height_at(x, y).unwrap_or(0);
        [(x + 1, y), (x, y + 1), (x + 1, y + 1)]
            .iter()
            .any(|&(fx, fy)| grid.height_at(fx, fy).is_some_and(|h| h > here))
    }

    #[test]
    fn nothing_is_drawn_over_a_figure_with_no_higher_ground_in_front() {
        let world = first_leg();
        for key in ["sthepenhall", "yhlgrym"] {
            let place = world.place(world.find_place(key).unwrap()).unwrap();
            let grid = place.grid.as_ref().unwrap();
            for y in 0..grid.depth() {
                for x in 0..grid.width() {
                    if grid.walkable(x, y) && !behind_higher_ground(grid, (x, y)) {
                        let over = covering(grid, &Stroll::at((x, y)));
                        assert!(over.is_empty(), "{key} ({x}, {y}): {over:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_figure_stepping_up_is_on_top_of_the_step_once_past_its_edge() {
        let grid = sthepenhall();
        // Row 4: column 11 is on the ground, column 12 one step up, nearer
        // the camera. Before the edge the figure is behind the step, which
        // hides its feet; past it, it stands on the step.
        for along in [0.75, 1.0] {
            let mut stroll = Stroll::at((11, 4));
            stroll.follow(&grid, &Goal::Standing((12, 4)), along);
            let over = covering(&grid, &stroll);
            assert!(
                over.iter().all(|(cell, _)| *cell != (12, 4)),
                "{along} of the step: {over:?}"
            );
        }
    }

    #[test]
    fn walking_on_raised_ground_never_sinks_into_it() {
        let world = first_leg();
        for key in ["sthepenhall", "yhlgrym"] {
            let place = world.place(world.find_place(key).unwrap()).unwrap();
            let grid = place.grid.as_ref().unwrap();
            for y in 0..grid.depth() {
                for x in 0..grid.width() {
                    let h = grid.height_at(x, y).unwrap_or(0);
                    if h == 0 || !grid.walkable(x, y) {
                        continue;
                    }
                    // Each level step from here, in all four directions.
                    let next = [
                        x.checked_sub(1).map(|nx| (nx, y)),
                        Some((x + 1, y)),
                        y.checked_sub(1).map(|ny| (x, ny)),
                        Some((x, y + 1)),
                    ];
                    for to in next.into_iter().flatten() {
                        if !grid.connects((x, y), to) || grid.height_at(to.0, to.1) != Some(h) {
                            continue;
                        }
                        for along in [0.25, 0.5, 0.75] {
                            let mut stroll = Stroll::at((x, y));
                            stroll.follow(grid, &Goal::Standing(to), along);
                            let over = covering(grid, &stroll);
                            assert!(
                                over.iter().all(|(cell, _)| *cell != (x, y) && *cell != to),
                                "{key} ({x}, {y}) to {to:?} at {along}: {over:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn grid_heights_read_the_rule_layer() {
        let grid = sthepenhall();
        let heights = GridHeights(&grid);
        assert_eq!(heights.max_height(), 1);
        assert_eq!(heights.height_at(IVec2::new(13, 3)), Some(1));
        assert_eq!(heights.height_at(IVec2::new(-1, 3)), None);
        // So a tap finds a raised cell's top.
        let top = cell_to_world(13.0, 3.0, 1.0);
        assert_eq!(
            super::super::iso::cell_at(top, &heights),
            Some((IVec2::new(13, 3), 1))
        );
    }
}

/// The town view in a headless app: drawing, taps and walking.
#[cfg(test)]
pub(crate) mod view {
    use super::*;
    use crate::game::clock::ClockPlugin;
    use crate::game::playback::PlaybackPlugin;
    use crate::game::testing::first_leg;
    use crate::game::title::TitlePlugin;
    use crate::game::travel::{HudAction, TravelPlugin};
    use crate::game::{GameCommand, GamePlugin, InsertWorld};
    use crate::render::camera::{CanvasSize, PixelCanvas, PixelCanvasPlugin, WorldCamera};
    use crate::render::creation::{CreationPlugin, Press};
    use crate::render::hud::{HudButton, HudPlugin};
    use crate::render::strategic::TIER_4_CANVAS;
    use crate::render::view2d::strategic_view::StrategicViewPlugin;
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::{PrimaryWindow, WindowResolution};
    use std::time::Duration;
    use varif_core::{Command, TimeMode};

    /// A headless game on a 1920 × 1080 window, out of the title screen,
    /// with each frame a quarter of a real second.
    pub(crate) fn town_app() -> App {
        town_app_with(|_| {})
    }

    /// [`town_app`], with `add` putting more plugins in before it starts.
    pub(crate) fn town_app_with(add: impl FnOnce(&mut App)) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            GamePlugin,
            PlaybackPlugin,
            TravelPlugin,
            ClockPlugin,
            PixelCanvasPlugin,
            StrategicViewPlugin,
            TownViewPlugin,
        ));
        add(&mut app);
        app.init_asset::<Image>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                250,
            )))
            .insert_world(first_leg());
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(1920, 1080),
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

    pub(crate) fn count<C: Component>(app: &mut App) -> usize {
        let world = app.world_mut();
        world.query_filtered::<(), With<C>>().iter(world).count()
    }

    pub(crate) fn view(app: &App) -> ShownView {
        *app.world().resource::<ShownView>()
    }

    /// Where the figure's feet are, in world units.
    pub(crate) fn figure(app: &mut App) -> Vec2 {
        let world = app.world_mut();
        let transform = world
            .query_filtered::<&Transform, With<TownFigure>>()
            .single(world)
            .unwrap();
        TOWN_ORIGIN + transform.translation.truncate()
    }

    /// The party's figure's fractional cell.
    pub(crate) fn figure_cell(app: &mut App) -> Vec2 {
        let world = app.world_mut();
        world
            .query_filtered::<&Stroll, With<TownFigure>>()
            .single(world)
            .unwrap()
            .point()
    }

    pub(crate) fn camera(app: &mut App) -> Vec2 {
        let world = app.world_mut();
        world
            .query_filtered::<&Transform, With<WorldCamera>>()
            .single(world)
            .unwrap()
            .translation
            .truncate()
    }

    /// The logical window position of a town cell's top: the canvas is
    /// 480 × 270 at four screen pixels each, with no bars.
    pub(crate) fn window_at_cell(app: &mut App, cell: (u32, u32), h: f32) -> Vec2 {
        window_at_point(app, cell_to_world(cell.0 as f32, cell.1 as f32, h))
    }

    /// The logical window position of a point relative to the town's root.
    pub(crate) fn window_at_point(app: &mut App, point: Vec2) -> Vec2 {
        let point = TOWN_ORIGIN + point;
        let camera = camera(app);
        let canvas = Vec2::new(240.0, 135.0) + Vec2::new(point.x - camera.x, camera.y - point.y);
        canvas * 4.0
    }

    pub(crate) fn run(app: &mut App, frames: usize) {
        for _ in 0..frames {
            app.update();
        }
    }

    pub(crate) fn core(app: &App) -> &VarifWorld {
        &app.world().resource::<GameWorld>().0
    }

    #[test]
    fn leaving_the_title_in_sthepenhall_shows_the_town() {
        let mut app = town_app();
        assert_eq!(view(&app), ShownView::Town);
        // Every cell of the 18 × 10 placeholder grid, and the figure.
        assert_eq!(count::<TownTile>(&mut app), 180);
        assert_eq!(count::<TownFigure>(&mut app), 1);
        assert_eq!(figure(&mut app), TOWN_ORIGIN + cell_to_world(0.0, 5.0, 0.0));
        assert_eq!(app.world().resource::<CanvasSize>().0, TIER_1_CANVAS);
        // The camera is on the figure, on whole pixels.
        let off = camera(&mut app) - figure(&mut app);
        assert!(off.length() < 16.0, "{off}");
        assert_eq!(camera(&mut app), camera(&mut app).round());
    }

    /// A true-scale town draws only the blocks round the figure, wherever in
    /// it the figure is.
    #[test]
    fn a_true_scale_town_draws_only_what_is_near_the_figure() {
        let mut app = town_app();
        let mut world = first_leg();
        world.take_towns_of(&crate::load_built_in_world().unwrap());
        let place = world.place(world.party_at).unwrap();
        let grid = place.grid.clone().unwrap();
        let sites = ["gate", "forum"].map(|key| place.find_site(key).unwrap());
        for site in sites {
            let cell = place.site_cell(site).unwrap();
            let mut there = world.clone();
            there.party_site = Some(site);
            there.party_pos = Some(varif_core::CellPos::at_cell(cell));
            app.world_mut()
                .write_message(crate::game::LoadWorld(Box::new(there)));
            run(&mut app, 3);
            let h = f32::from(grid.height_at(cell.0, cell.1).unwrap());
            let under = cell_to_world(cell.0 as f32, cell.1 as f32, h);
            assert_eq!(figure(&mut app), TOWN_ORIGIN + under);
            let blocks = count::<TownTile>(&mut app);
            let most = ((2 * SQUARES_ROUND + 1) * SQUARE).pow(2) as usize;
            assert!((most / 4..=most).contains(&blocks), "{blocks}");
        }
    }

    #[test]
    fn a_tap_on_a_cell_walks_the_party_there_and_the_figure_follows() {
        let mut app = town_app();
        let at = window_at_cell(&mut app, (8, 4), 0.0);
        app.world_mut().write_message(PointerGesture::Tap { at });
        app.update();
        // Turn-based, the core is there at once.
        let world = core(&app);
        let place = world.place(world.party_at).unwrap();
        assert_eq!(world.party_site, place.site_at_cell((8, 4)));
        // The figure walks the way on screen: a quarter second is a step
        // and a half at six cells a second.
        let walked = figure_cell(&mut app);
        assert!(walked != Vec2::new(0.0, 5.0) && walked != Vec2::new(8.0, 4.0));
        run(&mut app, 8);
        assert_eq!(figure_cell(&mut app), Vec2::new(8.0, 4.0));
    }

    #[test]
    fn a_tap_on_raised_ground_walks_up_onto_it() {
        let mut app = town_app();
        // The raised top of (12, 6) is drawn where the floor of (11, 5)
        // would be: the tap is on the upper town.
        assert_eq!(cell_to_world(12.0, 6.0, 1.0), cell_to_world(11.0, 5.0, 0.0));
        let at = window_at_cell(&mut app, (12, 6), 1.0);
        app.world_mut().write_message(PointerGesture::Tap { at });
        run(&mut app, 12);
        assert_eq!(core(&app).party_cell(), Some((12, 6)));
        assert_eq!(
            figure(&mut app),
            TOWN_ORIGIN + cell_to_world(12.0, 6.0, 1.0)
        );
    }

    #[test]
    fn in_real_time_the_figure_walks_between_the_clock_s_minutes() {
        let mut app = town_app();
        app.world_mut()
            .write_message(GameCommand(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            }));
        app.update();
        app.world_mut()
            .write_message(GameCommand(Command::MoveTo { cell: (8, 4) }));
        app.update();
        let start = core(&app).party_pos;

        // Two real seconds at 1×: the core has walked the party on second
        // by second, long before the minute, and the figure is with it.
        run(&mut app, 8);
        assert_ne!(core(&app).party_pos, start);
        assert_eq!(core(&app).minute, 0);
        let at = core(&app).party_pos.unwrap();
        let core_cell = Vec2::new(at.x as f32, at.y as f32) / SUBCELLS_PER_CELL as f32;
        let partway = figure_cell(&mut app);
        assert!(
            partway.distance(core_cell) < 0.75,
            "the figure at {partway}, the core at {core_cell}"
        );

        // The walk is 9 cells, under 14 seconds at 40 cells a minute.
        run(&mut app, 56);
        let world = core(&app);
        let place = world.place(world.party_at).unwrap();
        assert_eq!(world.party_site, place.site_at_cell((8, 4)));
        assert!(world.town_walk.is_none());
        assert_eq!(world.minute, 0);
        assert_eq!(figure_cell(&mut app), Vec2::new(8.0, 4.0));
    }

    #[test]
    fn a_new_order_mid_walk_goes_on_from_where_the_figure_is() {
        let mut app = town_app();
        app.world_mut()
            .write_message(GameCommand(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            }));
        app.update();
        app.world_mut()
            .write_message(GameCommand(Command::MoveTo { cell: (8, 4) }));
        // Three seconds is two cells along.
        run(&mut app, 13);
        let before = figure_cell(&mut app);
        assert!(before.distance(Vec2::new(0.0, 5.0)) > 1.5, "{before}");

        app.world_mut()
            .write_message(GameCommand(Command::MoveTo { cell: (4, 3) }));
        app.update();
        let after = figure_cell(&mut app);
        let walk = core(&app).town_walk.clone().unwrap();
        let first = Vec2::new(walk.path[0].0 as f32, walk.path[0].1 as f32);
        assert!(first.distance(before) <= 1.0, "{first} from {before}");
        assert!(after.distance(before) <= 1.0, "{after} from {before}");
    }

    #[test]
    fn coming_back_into_a_town_puts_the_figure_at_the_gate() {
        let mut app = town_app();
        app.world_mut()
            .write_message(GameCommand(Command::MoveTo { cell: (8, 4) }));
        run(&mut app, 10);
        assert_eq!(figure_cell(&mut app), Vec2::new(8.0, 4.0));

        // Away to a place with no town to draw, and back in by the gate, as
        // arriving by road puts the party.
        let home = core(&app).party_at;
        let pheo = core(&app).find_place("pheo").unwrap();
        {
            let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
            world.party_at = pheo;
            world.party_site = None;
            world.party_pos = None;
        }
        run(&mut app, 3);
        assert_eq!(view(&app), ShownView::Map);
        {
            let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
            world.party_at = home;
            let place = world.place(home).unwrap();
            let gate = place.gate_for(None).unwrap();
            let cell = place.site_cell(gate).unwrap();
            world.party_site = Some(gate);
            world.party_pos = Some(varif_core::CellPos::at_cell(cell));
        }
        run(&mut app, 2);
        assert_eq!(view(&app), ShownView::Town);
        assert_eq!(figure_cell(&mut app), Vec2::new(0.0, 5.0));
    }

    #[test]
    fn the_map_button_shows_the_map_and_the_town_button_goes_back() {
        let mut app = town_app();
        app.world_mut().write_message(HudAction::ToggleMap);
        run(&mut app, 2);
        assert_eq!(view(&app), ShownView::Map);
        assert_eq!(app.world().resource::<CanvasSize>().0, TIER_4_CANVAS);
        // A tap now is the map's, and walks no one.
        let before = core(&app).party_pos;
        let at = Vec2::new(960.0, 540.0);
        app.world_mut().write_message(PointerGesture::Tap { at });
        app.update();
        assert_eq!(core(&app).party_pos, before);
        assert!(core(&app).town_walk.is_none());

        app.world_mut().write_message(HudAction::ToggleMap);
        run(&mut app, 2);
        assert_eq!(view(&app), ShownView::Town);
        assert_eq!(app.world().resource::<CanvasSize>().0, TIER_1_CANVAS);
    }

    #[test]
    fn loading_a_new_world_in_the_same_town_rebuilds_the_figure() {
        let mut app = town_app();
        app.world_mut()
            .write_message(GameCommand(Command::MoveTo { cell: (8, 4) }));
        run(&mut app, 10);
        assert_eq!(figure_cell(&mut app), Vec2::new(8.0, 4.0));

        // Load a fresh world still starting in Sthepenhall at the gate.
        app.world_mut()
            .write_message(crate::game::LoadWorld(Box::new(first_leg())));
        run(&mut app, 2);
        assert_eq!(count::<TownRoot>(&mut app), 1);
        assert_eq!(figure_cell(&mut app), Vec2::new(0.0, 5.0));
    }

    #[test]
    fn a_sprite_moving_only_in_xy_is_not_requeued() {
        let mut app = App::new();
        app.add_systems(Update, requeue_moved_sprites);
        let entity = app
            .world_mut()
            .spawn((
                Sprite::default(),
                Mesh2d::default(),
                GlobalTransform::from_xyz(0.0, 0.0, 5.0),
            ))
            .id();
        app.update();
        let first_tick = app
            .world()
            .entity(entity)
            .get_ref::<Mesh2d>()
            .unwrap()
            .last_changed();

        // Moving only in X/Y keeps Z unchanged and must not mark Mesh2d changed.
        *app.world_mut()
            .entity_mut(entity)
            .get_mut::<GlobalTransform>()
            .unwrap() = GlobalTransform::from_xyz(12.0, -4.0, 5.0);
        app.update();
        let after_xy = app
            .world()
            .entity(entity)
            .get_ref::<Mesh2d>()
            .unwrap()
            .last_changed();
        assert_eq!(after_xy, first_tick);

        // Moving in Z does mark Mesh2d changed.
        *app.world_mut()
            .entity_mut(entity)
            .get_mut::<GlobalTransform>()
            .unwrap() = GlobalTransform::from_xyz(12.0, -4.0, 6.0);
        app.update();
        let after_z = app
            .world()
            .entity(entity)
            .get_ref::<Mesh2d>()
            .unwrap()
            .last_changed();
        assert!(after_z.is_newer_than(first_tick, app.world().read_change_tick()));
    }

    fn skip_shown(app: &mut App) -> bool {
        let world = app.world_mut();
        world
            .query::<(&HudButton, &Node)>()
            .iter(world)
            .any(|(button, node)| button.0 == HudAction::Skip && node.display != Display::None)
    }

    #[test]
    fn leaving_title_and_walking_in_town_never_pop_to_map_or_resize_canvas() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            GamePlugin,
            PlaybackPlugin,
            TravelPlugin,
            ClockPlugin,
            PixelCanvasPlugin,
            StrategicViewPlugin,
            TownViewPlugin,
            HudPlugin,
            TitlePlugin,
            CreationPlugin,
        ))
        .init_asset::<Image>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            250,
        )))
        .insert_world(first_leg());
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(1920, 1080),
                ..default()
            },
            PrimaryWindow,
        ));
        app.update();
        let initial_canvas = app.world().resource::<PixelCanvas>().0.clone();

        // Set out from character creation: the very next frame must go straight
        // into Sthepenhall with the town built, the camera on the figure, and no
        // intermediate Strategic Map flash or canvas resize.
        app.world_mut().write_message(PointerGesture::Tap {
            at: Vec2::new(400.0, 300.0),
        });
        app.update();
        app.update();
        app.world_mut().write_message(Press::Begin);
        app.update();
        app.update();
        assert_eq!(*app.world().resource::<State<Mode>>().get(), Mode::Place);
        assert_eq!(view(&app), ShownView::Town);
        assert_eq!(app.world().resource::<CanvasSize>().0, TIER_1_CANVAS);
        assert_eq!(app.world().resource::<PixelCanvas>().0, initial_canvas);
        assert_eq!(count::<TownRoot>(&mut app), 1);
        assert!(
            camera(&mut app).y >= TOWN_ORIGIN.y - 500.0,
            "camera must be on the town on the very first frame, not at {:?}",
            camera(&mut app)
        );
        assert!(!skip_shown(&mut app));

        // Turn-based MoveTo in town must never pop to Map, resize the canvas,
        // hide TownRoot, move the camera off the town, or flash Skip.
        app.world_mut()
            .write_message(GameCommand(Command::MoveTo { cell: (8, 4) }));
        for frame in 0..10 {
            app.update();
            assert_eq!(view(&app), ShownView::Town, "frame {frame} popped to Map");
            assert_eq!(
                app.world().resource::<CanvasSize>().0,
                TIER_1_CANVAS,
                "frame {frame} resized canvas"
            );
            assert_eq!(
                app.world().resource::<PixelCanvas>().0,
                initial_canvas,
                "frame {frame} reallocated canvas"
            );
            assert!(
                camera(&mut app).y >= TOWN_ORIGIN.y - 500.0,
                "frame {frame} jumped camera off town: {:?}",
                camera(&mut app)
            );
            assert!(!skip_shown(&mut app), "frame {frame} flashed Skip button");
        }

        // Real-time mode in town + MoveTo must likewise never pop or flash.
        app.world_mut()
            .write_message(GameCommand(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            }));
        app.update();
        assert_eq!(view(&app), ShownView::Town);
        assert!(!skip_shown(&mut app));

        app.world_mut()
            .write_message(GameCommand(Command::MoveTo { cell: (2, 5) }));
        for frame in 0..20 {
            app.update();
            assert_eq!(
                view(&app),
                ShownView::Town,
                "real-time frame {frame} popped to Map"
            );
            assert_eq!(app.world().resource::<CanvasSize>().0, TIER_1_CANVAS);
            assert_eq!(app.world().resource::<PixelCanvas>().0, initial_canvas);
            assert!(!skip_shown(&mut app));
        }

        // Switching to the Strategic Map and toggling the clock must not flash Skip.
        app.world_mut().write_message(HudAction::ToggleMap);
        app.update();
        assert_eq!(view(&app), ShownView::Map);
        assert_eq!(app.world().resource::<CanvasSize>().0, TIER_4_CANVAS);
        app.world_mut()
            .write_message(GameCommand(Command::SetTimeMode {
                mode: TimeMode::TurnBased,
            }));
        app.update();
        assert_eq!(view(&app), ShownView::Map);
        assert!(!skip_shown(&mut app));
    }

    #[test]
    fn arriving_in_a_town_places_camera_and_npcs_on_the_first_frame() {
        let mut app = town_app();
        // Open the map first so the camera is at the strategic map.
        app.world_mut().write_message(HudAction::ToggleMap);
        run(&mut app, 1);
        assert_eq!(view(&app), ShownView::Map);
        assert!(camera(&mut app).y < 1_000.0);

        // Move the party to Yhlgrym and switch back to Town in one frame.
        let yhlgrym = core(&app).find_place("yhlgrym").unwrap();
        {
            let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
            world.party_at = yhlgrym;
            world.party_site = None;
            world.party_pos = None;
        }
        app.world_mut().write_message(HudAction::ToggleMap);
        app.update();

        assert_eq!(view(&app), ShownView::Town);
        assert_eq!(app.world().resource::<CanvasSize>().0, TIER_1_CANVAS);
        assert!(
            camera(&mut app).y >= TOWN_ORIGIN.y - 500.0,
            "camera was still on the strategic map on the first town frame: {:?}",
            camera(&mut app)
        );
        assert!(
            count::<TownNpc>(&mut app) > 0,
            "NPCs must spawn on the first town frame without a 1-frame pop-in"
        );

        // That town is drawn: Yhlgrym's grid is 20 × 12, and the figure is
        // at its gate.
        run(&mut app, 2);
        assert_eq!(count::<TownRoot>(&mut app), 1);
        assert_eq!(count::<TownTile>(&mut app), 240);
        assert_eq!(figure_cell(&mut app), Vec2::new(10.0, 0.0));
    }

    #[test]
    fn idle_frames_do_not_spuriously_mark_projection_world_or_playback_changed() {
        let mut app = town_app();
        run(&mut app, 2);

        let check_idle = |app: &mut App, label: &str| {
            let before_world = app.world().resource_ref::<GameWorld>().last_changed();
            let before_queue = app.world().resource_ref::<PlaybackQueue>().last_changed();
            let before_proj = {
                let world = app.world_mut();
                world
                    .query_filtered::<Ref<Projection>, With<WorldCamera>>()
                    .single(world)
                    .unwrap()
                    .last_changed()
            };
            app.update();
            assert_eq!(
                app.world().resource_ref::<GameWorld>().last_changed(),
                before_world,
                "{label}: GameWorld spuriously marked changed on idle frame"
            );
            assert_eq!(
                app.world().resource_ref::<PlaybackQueue>().last_changed(),
                before_queue,
                "{label}: PlaybackQueue spuriously marked changed on idle frame"
            );
            let after_proj = {
                let world = app.world_mut();
                world
                    .query_filtered::<Ref<Projection>, With<WorldCamera>>()
                    .single(world)
                    .unwrap()
                    .last_changed()
            };
            assert_eq!(
                after_proj, before_proj,
                "{label}: WorldCamera Projection spuriously marked changed on idle frame"
            );
        };

        check_idle(&mut app, "town view");

        // Switch to Strategic Map, settle one frame, then verify idle frames there too.
        app.world_mut().write_message(HudAction::ToggleMap);
        run(&mut app, 2);
        assert_eq!(view(&app), ShownView::Map);
        check_idle(&mut app, "strategic map view");
    }
}
