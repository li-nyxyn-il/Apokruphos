//! The tactical camera and picking (Pixel Vista roadmap step 52, part 2),
//! with stand-in shapes as Casimir asked (16 Dec): a fight on the generated
//! ground ([`varif_core::World::lay_fight_on_ground`]) is planned by
//! clicking its cells on the ground itself.
//!
//! - **Camera.** When a fight on the ground begins, the camera eases from
//!   the rig's orbit to a view over the middle of the field, looking down
//!   at [`TACTICAL_PITCH`] from one of four headings 90° apart, and eases
//!   back when it ends. Q and E turn it a quarter; the wheel steps through
//!   three distances ([`TACTICAL_DISTANCES`]). Snapping is the rig's
//!   (§3.2), so a still fight camera draws the same pixels every frame.
//! - **Picking.** A tap on the ground, not on a panel, while planning casts
//!   a ray from the camera through the canvas pixel under it and takes the
//!   first cell whose ground it meets ([`pick_cell`]). That cell goes to
//!   the plan book exactly as a tap on the 2D field does.
//! - **Stand-ins.** Each fighter is a capsule in its side's colour, blue
//!   for the party and red for the foes, that pales as a blow lands. It
//!   lies down once out of the fight, and moves along the same beats the
//!   2D field plays. [`super::fight_tags`] hangs its name and health over
//!   it. G shows or hides a grid of flat tiles over the field's walkable
//!   cells, coloured as the 2D field colours them ([`CellLook`]).
//!   PLACEHOLDER: the CC0 humanoid (step 49) replaces the capsules and
//!   playback on the models is step 53.
//!
//! Everything here only reads the world, except the plan book's taps.

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::combat::{Cell, Side, Standing};
use varif_core::{Material, WorldCell};

use super::ground::{cell_position, GroundOrigin, TerrainStream};
use super::params::GroundView;
use super::rig::{CameraRig, RigPose, PIXELS_PER_LINE};
use super::surface::{pack_surface_vertex, with_material, SurfaceObjectId, SURFACE_ID_OBJECT_BASE};
use super::terrain::{CELL_METRES, STEP_HEIGHT};
use super::townsfolk::CREATURE_IDS;
use crate::game::GameWorld;
use crate::input::PointerGesture;
use crate::render::camera::{
    CanvasFit, CanvasSize, CanvasSubPixel, WorldCamera, PERSPECTIVE_FOV_DEGREES,
};
use crate::render::fight::{
    cell_look, planning_marks, token_at, Board, CellLook, FightScreen, Moment, PlanBook,
};
use crate::render::hud::{on_panel, BlocksTaps};
use crate::render::palette::Palette;

/// How far the fight camera looks down, in degrees. PLACEHOLDER.
pub const TACTICAL_PITCH: f32 = 55.0;

/// The fight camera's three distances from the field's middle, in metres,
/// nearest first. PLACEHOLDER.
pub const TACTICAL_DISTANCES: [f32; 3] = [14.0, 20.0, 28.0];

/// The distance a fight starts at: the middle one.
pub const START_TIER: usize = 1;

/// Seconds the camera takes to ease to or from the fight view.
/// PLACEHOLDER.
pub const EASE_SECONDS: f32 = 0.6;

/// How far a picking ray is followed, in metres.
pub const PICK_REACH: f32 = 150.0;

/// The step a picking ray is followed in, in metres: a quarter of a cell.
pub const PICK_STEP: f32 = CELL_METRES / 4.0;

/// A capsule fighter's radius and full height, in metres. PLACEHOLDER
/// until the humanoid (step 49).
pub const CAPSULE_RADIUS: f32 = 0.35;
pub const CAPSULE_HEIGHT: f32 = 1.8;

/// How long a struck fighter stays pale, in seconds. PLACEHOLDER.
pub const STRUCK_SECONDS: f32 = 0.18;

/// How far above the ground the grid's tiles float, in metres, and how
/// much of a cell each covers.
pub const GRID_LIFT: f32 = 0.06;
pub const GRID_TILE: f32 = 0.86;

/// The fight camera's state, set by the player and the fight.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct TacticalView {
    /// Which of the four headings: 0 looks north-west from the south-east
    /// corner, each step a quarter turn clockwise.
    pub quarter: u8,
    /// Which of [`TACTICAL_DISTANCES`].
    pub tier: usize,
    /// Whether the grid overlay shows. PLACEHOLDER default: shown, until
    /// the ruling after M1.
    pub grid: bool,
    /// How far eased into the fight view, 0 to 1.
    pub blend: f32,
    /// The middle of the field on the ground, from the floating origin,
    /// while a fight on the ground is open.
    pub centre: Option<Vec3>,
}

impl Default for TacticalView {
    fn default() -> Self {
        Self {
            quarter: 0,
            tier: START_TIER,
            grid: true,
            blend: 0.0,
            centre: None,
        }
    }
}

impl TacticalView {
    /// The heading looked along, clockwise from north.
    pub fn yaw(&self) -> f32 {
        (315.0 + 90.0 * f32::from(self.quarter % 4)).rem_euclid(360.0)
    }

    /// Whether the fight camera has the view, even in part.
    pub fn engaged(&self) -> bool {
        self.blend > 0.0 && self.centre.is_some()
    }
}

/// Where the fight camera stands for `view`, looking at `centre`.
pub fn tactical_pose(view: &TacticalView, centre: Vec3) -> RigPose {
    let rig = CameraRig {
        yaw: view.yaw(),
        pitch: TACTICAL_PITCH,
        ..default()
    };
    let rotation = rig.rotation();
    let distance = TACTICAL_DISTANCES[view.tier.min(TACTICAL_DISTANCES.len() - 1)];
    RigPose {
        translation: centre + rotation * Vec3::Z * distance,
        rotation,
        focus: distance,
    }
}

/// `from` eased `t` of the way to `to` (0 to 1), smoothly at both ends.
pub fn blend_pose(from: RigPose, to: RigPose, t: f32) -> RigPose {
    let t = t.clamp(0.0, 1.0);
    let t = t * t * (3.0 - 2.0 * t);
    RigPose {
        translation: from.translation.lerp(to.translation, t),
        rotation: from.rotation.slerp(to.rotation, t),
        focus: from.focus + (to.focus - from.focus) * t,
    }
}

/// The ray through `canvas_at` (a shown-canvas pixel, from its top-left)
/// for a camera at `camera`, with the canvas `shown` pixels across its
/// field of view of `fov_across` degrees, slid by `slide` (§3.3).
pub fn canvas_ray(
    canvas_at: Vec2,
    shown: UVec2,
    slide: Vec2,
    fov_across: f32,
    camera: &Transform,
) -> Ray3d {
    let per_pixel = (fov_across.to_radians() / 2.0).tan() / (shown.x as f32 / 2.0);
    // The canvas shown is the image slid by `slide`; from the image's
    // middle, the point is this many pixels across and down.
    let from_middle = canvas_at + slide - shown.as_vec2() / 2.0;
    let local = Vec3::new(from_middle.x * per_pixel, -from_middle.y * per_pixel, -1.0);
    Ray3d::new(
        camera.translation,
        Dir3::new(camera.rotation * local).unwrap_or(Dir3::NEG_Z),
    )
}

/// Where `point`, ahead of the camera, shows on the canvas: the inverse of
/// [`canvas_ray`].
pub(crate) fn canvas_point(
    point: Vec3,
    shown: UVec2,
    slide: Vec2,
    fov_across: f32,
    camera: &Transform,
) -> Vec2 {
    let per_pixel = (fov_across.to_radians() / 2.0).tan() / (shown.x as f32 / 2.0);
    let local = camera.rotation.inverse() * (point - camera.translation);
    let depth = -local.z;
    let from_middle = Vec2::new(local.x / depth, -local.y / depth) / per_pixel;
    from_middle + shown.as_vec2() / 2.0 - slide
}

/// The first cell whose ground `ray` meets, following it [`PICK_STEP`] at a
/// time up to [`PICK_REACH`]; `height_of` gives a cell's height in steps,
/// or `None` where no ground is loaded.
pub fn pick_cell(
    ray: Ray3d,
    origin: GroundOrigin,
    height_of: impl Fn(WorldCell) -> Option<i16>,
) -> Option<WorldCell> {
    let corner = origin.0.origin();
    let steps = (PICK_REACH / PICK_STEP) as u32;
    for i in 1..=steps {
        let at = ray.origin + *ray.direction * (i as f32 * PICK_STEP);
        let x = i64::from(corner.x) + (at.x / CELL_METRES).floor() as i64;
        let y = i64::from(corner.y) + (at.z / CELL_METRES).floor() as i64;
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            return None;
        };
        let cell = WorldCell::new(x, y);
        let Some(height) = height_of(cell) else {
            continue;
        };
        if at.y <= f32::from(height) * STEP_HEIGHT {
            return Some(cell);
        }
    }
    None
}

/// The fight cell under `cell`, on a field `board` laid on the ground.
pub fn fight_cell(board: &Board, cell: WorldCell) -> Option<Cell> {
    let origin = board.origin?;
    let at = Cell::new(cell.x - origin.x, cell.y - origin.y);
    let inside =
        (0..board.width as i32).contains(&at.x) && (0..board.height as i32).contains(&at.y);
    inside.then_some(at)
}

fn chunk_height(stream: &TerrainStream, cell: WorldCell) -> Option<i16> {
    let chunk = stream.streamer.chunk(cell.chunk())?;
    let (x, y) = cell.in_chunk();
    Some(chunk.height(x, y))
}

/// Eases the camera to and from the fight view and reads its keys: Q and
/// E turn a quarter, the wheel steps the distance, G shows the grid.
pub(crate) fn steer_tactical(
    time: Res<Time>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    scroll: Option<Res<AccumulatedMouseScroll>>,
    screen: Option<Res<FightScreen>>,
    origin: Option<Res<GroundOrigin>>,
    stream: Option<Res<TerrainStream>>,
    mut view: ResMut<TacticalView>,
) {
    let board = screen.as_deref().and_then(|s| s.board.as_ref());
    let centre = match (board, origin.as_deref()) {
        (Some(board), Some(origin)) => board.origin.map(|corner| {
            let middle = WorldCell::new(
                corner.x + board.width as i32 / 2,
                corner.y + board.height as i32 / 2,
            );
            let height = stream
                .as_deref()
                .and_then(|s| chunk_height(s, middle))
                .unwrap_or(0);
            let odd = Vec3::new(
                if board.width % 2 == 0 { -0.5 } else { 0.0 },
                0.0,
                if board.height % 2 == 0 { -0.5 } else { 0.0 },
            ) * CELL_METRES;
            cell_position(middle, f32::from(height), *origin) + odd
        }),
        _ => None,
    };
    let mut next = *view;
    let step = time.delta_secs() / EASE_SECONDS;
    if centre.is_some() {
        if next.centre.is_none() {
            // A new fight starts from the same view.
            next.quarter = 0;
            next.tier = START_TIER;
        }
        next.centre = centre;
        next.blend = (next.blend + step).min(1.0);
        if let Some(keys) = keys {
            if keys.just_pressed(KeyCode::KeyQ) {
                next.quarter = (next.quarter + 3) % 4;
            }
            if keys.just_pressed(KeyCode::KeyE) {
                next.quarter = (next.quarter + 1) % 4;
            }
            if keys.just_pressed(KeyCode::KeyG) {
                next.grid = !next.grid;
            }
        }
        if let Some(scroll) = scroll {
            let lines = match scroll.unit {
                MouseScrollUnit::Line => scroll.delta.y,
                MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_LINE,
            };
            if lines > 0.0 {
                next.tier = next.tier.saturating_sub(1);
            } else if lines < 0.0 {
                next.tier = (next.tier + 1).min(TACTICAL_DISTANCES.len() - 1);
            }
        }
    } else {
        next.blend = (next.blend - step).max(0.0);
        if next.blend == 0.0 {
            next.centre = None;
        }
    }
    view.set_if_neq(next);
}

/// A tap on the ground while planning plans on the cell under it.
pub(crate) fn pick_on_ground(
    mut gestures: MessageReader<PointerGesture>,
    plan: FightPlan,
    taps: TapScreen,
    cameras: Query<&Transform, With<WorldCamera>>,
    canvas: (Res<CanvasFit>, Res<CanvasSize>, Res<CanvasSubPixel>),
    ground: GroundView,
) {
    let FightPlan {
        game,
        screen,
        mut book,
        view,
    } = plan;
    let TapScreen { windows, panels } = taps;
    let (fit, size, slide) = canvas;
    let (Some(origin), Some(stream)) = (ground.origin.as_deref(), ground.stream.as_deref()) else {
        gestures.clear();
        return;
    };
    let (Ok(window), Ok(camera), Some(board)) =
        (windows.single(), cameras.single(), screen.board.as_ref())
    else {
        gestures.clear();
        return;
    };
    let Some(fight) = game.0.fight.as_ref().map(|a| &a.fight) else {
        gestures.clear();
        return;
    };
    if board.origin.is_none() || view.blend < 1.0 {
        gestures.clear();
        return;
    }
    for gesture in gestures.read() {
        let PointerGesture::Tap { at } = gesture else {
            continue;
        };
        if Moment::of(&game.0, &screen) != Moment::Planning {
            continue;
        }
        let physical = *at * window.scale_factor();
        if on_panel(&panels, physical) {
            continue;
        }
        let Some(canvas_at) = fit.window_to_canvas(physical, size.0) else {
            continue;
        };
        let ray = canvas_ray(canvas_at, size.0, slide.0, PERSPECTIVE_FOV_DEGREES, camera);
        let picked = pick_cell(ray, *origin, |cell| chunk_height(stream, cell))
            .and_then(|cell| fight_cell(board, cell));
        if let Some(cell) = picked {
            book.tap(fight, cell);
        }
    }
}

/// The fight [`pick_on_ground`] plans: the world, the fight screen, the
/// plans so far and the fight camera.
#[derive(SystemParam)]
pub(crate) struct FightPlan<'w> {
    game: Res<'w, GameWorld>,
    screen: Res<'w, FightScreen>,
    book: ResMut<'w, PlanBook>,
    view: Res<'w, TacticalView>,
}

/// The window and the panels that keep a tap off the ground.
#[derive(SystemParam)]
pub(crate) struct TapScreen<'w, 's> {
    pub windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    pub panels: Query<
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

/// A capsule fighter on the ground.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FighterShape(pub varif_core::combat::ActorKey);

/// A tile of the grid overlay, over one fight cell.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridTile(pub Cell);

/// The stand-in meshes, made once the palette is ready.
#[derive(Resource, Clone)]
pub(crate) struct StandInMeshes {
    party: Handle<Mesh>,
    foe: Handle<Mesh>,
    /// Anyone, for the moment a blow lands on them.
    struck: Handle<Mesh>,
    tiles: Vec<(CellLook, Handle<Mesh>)>,
}

impl StandInMeshes {
    fn body(&self, side: Side) -> Handle<Mesh> {
        if side == Side::PARTY {
            self.party.clone()
        } else {
            self.foe.clone()
        }
    }

    fn tile(&self, look: CellLook) -> Option<Handle<Mesh>> {
        self.tiles
            .iter()
            .find(|(l, _)| *l == look)
            .map(|(_, h)| h.clone())
    }
}

/// The swatch a grid tile takes for `look`; walls get no tile.
pub fn tile_swatch(look: CellLook) -> Option<&'static str> {
    Some(match look {
        CellLook::Wall => return None,
        CellLook::ChosenPath => "Sky Light",
        CellLook::Path => "Distance Blue",
        CellLook::Engaged => "Sunset Orange",
        CellLook::Exit => "Cliff Teal",
        CellLook::Near => "Straw Sun",
        CellLook::Far => "Straw Lit",
        CellLook::Ground => "Granite Lit",
    })
}

/// Paints every vertex of `mesh` one palette colour for the surface pass.
pub(crate) fn painted(mut mesh: Mesh, palette: &Palette, colour: u8) -> Mesh {
    let count = mesh.count_vertices();
    let packed = pack_surface_vertex(palette, colour, SURFACE_ID_OBJECT_BASE, 0);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![packed; count]);
    mesh
}

/// Paints every vertex of `mesh` one palette colour, and gives it the finish
/// of `material` in place of its kind of surface's.
pub(crate) fn painted_as(
    mut mesh: Mesh,
    palette: &Palette,
    colour: u8,
    material: Material,
) -> Mesh {
    let count = mesh.count_vertices();
    let plain = pack_surface_vertex(palette, colour, SURFACE_ID_OBJECT_BASE, 0);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_COLOR,
        vec![with_material(plain, material); count],
    );
    mesh
}

/// A flat square tile `side` metres across, centred on the origin.
fn tile_mesh(side: f32) -> Mesh {
    let h = side / 2.0;
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[-h, 0.0, -h], [h, 0.0, -h], [h, 0.0, h], [-h, 0.0, h]],
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 4])
    .with_inserted_indices(Indices::U32(vec![0, 2, 1, 0, 3, 2]))
}

const LOOKS: [CellLook; 7] = [
    CellLook::ChosenPath,
    CellLook::Path,
    CellLook::Engaged,
    CellLook::Exit,
    CellLook::Near,
    CellLook::Far,
    CellLook::Ground,
];

/// The fight [`draw_stand_ins`] draws, and the fight camera.
type FightParts<'w> = (
    Option<Res<'w, GameWorld>>,
    Option<Res<'w, FightScreen>>,
    Option<Res<'w, PlanBook>>,
    Res<'w, TacticalView>,
);

/// The capsules and grid tiles [`draw_stand_ins`] has spawned.
#[derive(SystemParam)]
pub(crate) struct StandInEntities<'w, 's> {
    shapes: Query<
        'w,
        's,
        (
            Entity,
            &'static FighterShape,
            &'static mut Transform,
            &'static mut Mesh3d,
        ),
        Without<GridTile>,
    >,
    tiles: Query<
        'w,
        's,
        (
            Entity,
            &'static GridTile,
            &'static mut Transform,
            &'static mut Mesh3d,
            &'static mut Visibility,
        ),
    >,
}

/// Spawns, moves and removes the capsule fighters and the grid tiles to
/// match the fight on the ground.
pub(crate) fn draw_stand_ins(
    mut commands: Commands,
    fight: FightParts,
    ground: GroundView,
    stand_ins: Option<Res<StandInMeshes>>,
    mut meshes: ResMut<Assets<Mesh>>,
    entities: StandInEntities,
    mut built: Local<Option<(u32, Option<WorldCell>)>>,
) {
    let StandInEntities {
        mut shapes,
        mut tiles,
    } = entities;
    let (Some(game), Some(screen), Some(book)) = (fight.0, fight.1, fight.2) else {
        return;
    };
    let view = fight.3;
    let (Some(ground_res), Some(origin), Some(stream), Some(material)) = (
        ground.ground.as_deref(),
        ground.origin.as_deref(),
        ground.stream.as_deref(),
        ground.material.as_deref(),
    ) else {
        return;
    };
    let board = screen.board.as_ref().filter(|b| b.origin.is_some());
    let shape = board.map(|b| (b.fight, b.origin));
    if *built != shape {
        for (entity, ..) in &shapes {
            commands.entity(entity).despawn();
        }
        for (entity, ..) in &tiles {
            commands.entity(entity).despawn();
        }
        *built = shape;
        let Some(board) = board else {
            return;
        };
        let stand_ins = match stand_ins {
            Some(existing) => existing.clone(),
            None => {
                let palette = &ground_res.palette;
                let mut capsule = |name: &str| {
                    let body =
                        Capsule3d::new(CAPSULE_RADIUS, CAPSULE_HEIGHT - 2.0 * CAPSULE_RADIUS);
                    meshes.add(painted_as(
                        body.mesh().build(),
                        palette,
                        palette.swatch(name),
                        Material::Cloth,
                    ))
                };
                // Not the party's own cloak red, which a foe's red is too
                // close to.
                let (party, foe) = (capsule("Zenith Blue"), capsule("Signal Red"));
                let struck = capsule("Ivory");
                let tiles = LOOKS
                    .iter()
                    .filter_map(|&look| {
                        let name = tile_swatch(look)?;
                        let mesh = painted(
                            tile_mesh(GRID_TILE * CELL_METRES),
                            palette,
                            palette.swatch(name),
                        );
                        Some((look, meshes.add(mesh)))
                    })
                    .collect();
                let made = StandInMeshes {
                    party,
                    foe,
                    struck,
                    tiles,
                };
                commands.insert_resource(made.clone());
                made
            }
        };
        for (n, token) in board.tokens.values().enumerate() {
            commands.spawn((
                Mesh3d(stand_ins.body(token.side)),
                MeshMaterial3d(material.0.clone()),
                Transform::default(),
                // One each, in the creatures' IDs, so each is outlined and
                // none takes a light's or the party's.
                SurfaceObjectId(SURFACE_ID_OBJECT_BASE + (n as u16 % CREATURE_IDS)),
                FighterShape(token.key),
                Name::new("Stand-in fighter"),
            ));
        }
        let Some(corner) = board.origin else {
            return;
        };
        for y in 0..board.height as i32 {
            for x in 0..board.width as i32 {
                let cell = Cell::new(x, y);
                if board.blocked.contains(&cell) {
                    continue;
                }
                let world = WorldCell::new(corner.x + x, corner.y + y);
                let height = chunk_height(stream, world).unwrap_or(0);
                let Some(mesh) = stand_ins.tile(CellLook::Ground) else {
                    continue;
                };
                commands.spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material.0.clone()),
                    Transform::from_translation(
                        cell_position(world, f32::from(height), *origin) + Vec3::Y * GRID_LIFT,
                    ),
                    Visibility::default(),
                    GridTile(cell),
                    Name::new("Fight grid tile"),
                ));
            }
        }
        return;
    }
    let (Some(board), Some(stand_ins)) = (board, stand_ins) else {
        return;
    };
    let Some(corner) = board.origin else {
        return;
    };
    for (_, FighterShape(key), mut transform, mut mesh) in &mut shapes {
        let Some(token) = board.tokens.get(key) else {
            continue;
        };
        let at = token_at(&screen, token);
        let cell = WorldCell::new(
            corner.x + at.x.round() as i32,
            corner.y + at.y.round() as i32,
        );
        let height = chunk_height(stream, cell).unwrap_or(0);
        let base = cell_position(
            WorldCell::new(corner.x, corner.y),
            f32::from(height),
            *origin,
        ) + Vec3::new(at.x, 0.0, at.y) * CELL_METRES;
        let wanted = match token.standing {
            Standing::Fled => Transform::from_translation(base - Vec3::Y * CAPSULE_HEIGHT * 4.0),
            Standing::Up => Transform::from_translation(base + Vec3::Y * CAPSULE_HEIGHT / 2.0),
            _ => Transform::from_translation(base + Vec3::Y * CAPSULE_RADIUS)
                .with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)),
        };
        if *transform != wanted {
            *transform = wanted;
        }
        let reeling = screen
            .marks
            .iter()
            .any(|m| m.target == *key && m.blow.harms() && m.age < STRUCK_SECONDS);
        let body = if reeling {
            stand_ins.struck.clone()
        } else {
            stand_ins.body(token.side)
        };
        if mesh.0 != body {
            mesh.0 = body;
        }
    }
    let (paths, chosen) = planning_marks(&game.0, &screen, &book);
    let shown = if view.grid {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for (_, GridTile(cell), _, mut mesh, mut visibility) in &mut tiles {
        if *visibility != shown {
            *visibility = shown;
        }
        let look = cell_look(board, *cell, chosen, &paths);
        if let Some(wanted) = stand_ins.tile(look) {
            if mesh.0 != wanted {
                mesh.0 = wanted;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use varif_core::ChunkCoord;

    #[test]
    fn the_fight_camera_turns_in_quarters_and_eases_from_the_rig() {
        let mut view = TacticalView::default();
        let centre = Vec3::new(10.0, 3.0, -4.0);
        let mut seen = Vec::new();
        for quarter in 0..4 {
            view.quarter = quarter;
            let pose = tactical_pose(&view, centre);
            let distance = TACTICAL_DISTANCES[START_TIER];
            assert!((pose.translation.distance(centre) - distance).abs() < 1e-3);
            // It looks at the middle of the field.
            let ahead = pose.rotation * Vec3::NEG_Z;
            assert!((pose.translation + ahead * distance).distance(centre) < 1e-3);
            seen.push(view.yaw());
        }
        assert_eq!(seen, vec![315.0, 45.0, 135.0, 225.0]);

        let rig = RigPose {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            focus: 4.0,
        };
        let fight = tactical_pose(&view, centre);
        assert_eq!(blend_pose(rig, fight, 0.0), rig);
        assert!(
            blend_pose(rig, fight, 1.0)
                .translation
                .distance(fight.translation)
                < 1e-4
        );
    }

    #[test]
    fn a_ray_through_the_canvas_meets_the_cell_under_it() {
        let origin = GroundOrigin(ChunkCoord::new(0, 0));
        let shown = UVec2::new(640, 360);
        // A camera 20 m up over cell (5, 5)'s middle, looking straight down.
        let above = Transform::from_xyz(11.0, 20.0, 11.0)
            .looking_at(Vec3::new(11.0, 0.0, 11.0), Vec3::NEG_Z);
        let flat = |_| Some(0);
        let middle = canvas_ray(shown.as_vec2() / 2.0, shown, Vec2::ZERO, 60.0, &above);
        assert_eq!(pick_cell(middle, origin, flat), Some(WorldCell::new(5, 5)));
        // Further right on the canvas is further east on the ground.
        let right = canvas_ray(Vec2::new(500.0, 180.0), shown, Vec2::ZERO, 60.0, &above);
        assert!(pick_cell(right, origin, flat).unwrap().x > 5);
        // A raised cell is met before the ground behind it.
        let raised = |cell: WorldCell| Some(if cell == WorldCell::new(5, 5) { 4 } else { 0 });
        assert_eq!(
            pick_cell(middle, origin, raised),
            Some(WorldCell::new(5, 5))
        );
        // No ground loaded, no cell.
        assert_eq!(pick_cell(middle, origin, |_| None), None);
    }
}
