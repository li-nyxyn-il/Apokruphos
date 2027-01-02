//! The near terrain in the 3D view (Pixel Vista roadmap step 44, spec §2):
//! the generated world built from the game's own data, streamed in chunks
//! around a focus on background tasks, meshed ([`super::terrain`]) and
//! drawn.
//!
//! - **The ground.** [`Ground`] is the world the core generates for the
//!   game's seed ([`varif_core::WorldGen`]): the maps, roads, town stamps
//!   and scatter of `data/world`, built into the program. It is rebuilt
//!   when a new world is loaded. `ASSUMPTION`: a game started from another
//!   data file still stands on the built-in maps and roads, until the 3D
//!   view loads ground from files (with the strategy view, step 65).
//! - **The focus.** [`ViewFocus`] starts on the party's cell, worked out as
//!   the core's dropping in does ([`party_focus`]). Rendering only reads
//!   the world (D11), so moving the focus moves the view, never the party.
//! - **Walking the road.** PLACEHOLDER until switching levels (step 66): W or Up walks the view along a shaped road
//!   at running pace (6 m/s), S or Down walks back, Shift runs four times
//!   as fast, and Tab moves to the next shaped road. This is the road walk
//!   the step's check is made on.
//! - **Floating origin.** Positions on the GPU are `f32`, and the world is
//!   millions of metres across, so chunks are placed from [`GroundOrigin`],
//!   a chunk near the focus, and everything is moved when the focus gets
//!   far from it.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::mesh::Indices;
use bevy::prelude::*;
use bevy::render::render_resource::PrimitiveTopology;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use varif_core::{
    parse_world_file, Chunk, ChunkCoord, HeightMap, MapError, RoadTrack, ScatterTable,
    TerrainEdits, World as VarifWorld, WorldCell, WorldGen, WorldMaps, CHUNK_SIZE,
};

use super::far::FarLevel;
use super::plants::{mesh_props, PropMeshes, Shows, SmallRange};
use super::stream::{Job, Streamer};
use super::surface::{
    pack_leaf, pack_surface_vertex_textured, surface_material, with_under, PixelBase,
    PixelBaseUniform, SurfaceFinishes, SurfaceLighting, SurfaceMaterial, SurfacePaletteGpu,
};
use super::terrain::{
    mesh_chunk, mesh_water, Setting, TerrainColours, TerrainMesh, CELL_METRES, STEP_HEIGHT,
};
use super::terrain_textures::SurfaceTexturesGpu;
use super::woods::{Stands, WoodsStream, WoodsTile};
use crate::game::{GameWorld, WorldGeneration};
use crate::render::palette::Palette;
use crate::settings::Settings;

#[cfg(not(target_arch = "wasm32"))]
const HEIGHT_PNG: &[u8] = include_bytes!("../../../../../data/world/maps/height.png");
const HEIGHT_RON: &str = include_str!("../../../../../data/world/maps/height.ron");
const BIOME_PNG: &[u8] = include_bytes!("../../../../../data/world/maps/biome.png");
const BIOME_RON: &str = include_str!("../../../../../data/world/maps/biome.ron");
const BIOME_TABLE: &str = include_str!("../../../../../data/world/maps/biome_table.ron");
const STREAMS: &[u8] = include_bytes!("../../../../../data/world/maps/streams.bin");
const SCATTER: &str = include_str!("../../../../../data/world/maps/scatter.ron");

/// The built-in height map. The web build carries it packed small, for its
/// download; the heights are the same.
fn built_in_height() -> Result<HeightMap, MapError> {
    #[cfg(not(target_arch = "wasm32"))]
    return HeightMap::from_png(HEIGHT_PNG, HEIGHT_RON);
    #[cfg(target_arch = "wasm32")]
    HeightMap::from_packed(varif_core::bundled::PACKED_HEIGHT, HEIGHT_RON)
}

/// The generated world of `data/world` for `seed`, with props and the
/// terrain edits of `data/world/edits/heights` (step 67).
pub fn built_in_ground(seed: u64) -> WorldGen {
    let maps = built_in_height()
        .and_then(|height| WorldMaps::with_height(height, BIOME_PNG, BIOME_RON, BIOME_TABLE))
        .and_then(|maps| maps.with_overlay(varif_core::bundled::OVERLAY))
        .and_then(|maps| maps.with_streams(Some(STREAMS)))
        .and_then(|maps| maps.with_landforms(varif_core::bundled::LANDFORMS))
        .expect("the built-in maps read");
    let edits = TerrainEdits::from_files(&varif_core::bundled::edits(), &maps.table)
        .expect("the built-in terrain edits read");
    let maps = maps.with_edits(edits);
    let scatter = ScatterTable::from_text(SCATTER, &maps.table).expect("the scatter table reads");
    // The view's own tests play in the same small towns as the rules' tests.
    #[cfg(test)]
    use crate::game::testing::FIRST_LEG as WORLD;
    #[cfg(not(test))]
    use crate::BUILT_IN_WORLD as WORLD;
    let file = parse_world_file(WORLD).expect("the built-in world reads");
    WorldGen::new(seed, &file, maps).with_scatter(scatter)
}

/// The ground the 3D view stands on, and how it is coloured.
#[derive(Resource, Clone)]
pub struct Ground {
    pub gen: Arc<WorldGen>,
    pub palette: Arc<Palette>,
    pub colours: Arc<TerrainColours>,
    /// How thickly trees stand, for the far terrain to paint.
    pub stands: Arc<Stands>,
    /// The [`WorldGeneration`] it was built for.
    pub generation: u32,
}

/// Where the view is centred.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ViewFocus {
    pub cell: WorldCell,
    /// Where in the cell, from its centre, in cells (x east, y south): the
    /// party's place inside its cell when walking freely
    /// ([`crate::game::level::FreeWalk`]).
    pub offset: Vec2,
    /// The road the view walks along, when it is on one.
    pub walk: Option<RoadWalk>,
}

/// The view's place on a shaped road.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadWalk {
    /// The road's line, by its place in the road net.
    pub line: usize,
    /// How far along the line from its start, in half cells.
    pub along: f32,
}

/// The chunk positions on the GPU are measured from.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroundOrigin(pub ChunkCoord);

/// How far the focus may get from [`GroundOrigin`], in chunks, before the
/// origin moves (about 4 km).
pub const ORIGIN_REACH: i32 = 64;

/// The view's running pace along a road (spec §2.3: about 6 m/s), in half
/// cells a second.
pub const RUN_HALF_CELLS: f32 = 6.0 / CELL_METRES * 2.0;

/// How much faster Shift runs.
pub const SPRINT: f32 = 4.0;

/// Marks a drawn chunk of the near terrain.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainChunk(pub ChunkCoord);

/// A chunk's ground, its water, what stands on it, and the tiles of small
/// things.
type ChunkMeshes = (
    TerrainMesh,
    TerrainMesh,
    PropMeshes,
    Vec<(Shows, SmallRange, TerrainMesh)>,
);

/// The near terrain's chunks and the jobs building them.
#[derive(Resource, Default)]
pub struct TerrainStream {
    pub streamer: Streamer,
    /// The radius the far terrain leaves to the near: the player's
    /// ([`crate::settings::Graphics::near_radius`]), but when that has grown
    /// only once the wider ring is built, so no gap opens round the old one.
    /// `None` before the first frame.
    pub near_radius: Option<i32>,
    generating: Vec<Task<Chunk>>,
    meshing: Vec<(ChunkCoord, Task<ChunkMeshes>)>,
    entities: BTreeMap<ChunkCoord, Entity>,
}

impl TerrainStream {
    /// Whether chunk `coord` is drawn.
    pub fn is_drawn(&self, coord: ChunkCoord) -> bool {
        self.entities.contains_key(&coord)
    }

    /// The entity that draws chunk `coord`, if it is drawn.
    pub fn entity(&self, coord: ChunkCoord) -> Option<Entity> {
        self.entities.get(&coord).copied()
    }
}

/// The surface material every terrain chunk and far level is drawn with:
/// index-space banded lighting and world-anchored texels (`surface.wesl`,
/// step 46).
#[derive(Resource, Clone)]
pub struct TerrainMaterial(pub Handle<SurfaceMaterial>);

/// The party's cell in the generated world, as the core's dropping in
/// finds it ([`varif_core::Bubble::drop_in`]): off the road its own cell;
/// on a road the cell of the road's line it has walked to; in a town its
/// cell of the town's grid; at a place with no grid the end of the first
/// shaped road that meets it. `None` where there is no such cell.
pub fn party_focus(world: &VarifWorld, gen: &WorldGen) -> Option<WorldCell> {
    if let Some(off) = world.off_road {
        return Some(off.cell);
    }
    if let Some(journey) = world.journey {
        let key = |id| world.place(id).map(|p| p.key.as_str()).unwrap_or("");
        let track = gen.track(key(journey.from), key(journey.to))?;
        let reversed = track.from != key(journey.from);
        let line_length = track.length();
        let share = i128::from(line_length) * i128::from(journey.walked.walk_minutes())
            / i128::from(journey.length.walk_minutes().max(1));
        let from_start = (share as i64).clamp(0, line_length);
        let on_line = if reversed {
            line_length - from_start
        } else {
            from_start
        };
        return Some(track.cell_at(on_line));
    }
    let place = world.place(world.party_at)?;
    if let Some(grid) = &place.grid {
        return Some(grid.world_cell(world.party_cell()?));
    }
    gen.roads.lines.iter().find_map(|line| {
        if line.from == place.key {
            Some(line.start())
        } else if line.to == place.key {
            Some(line.end())
        } else {
            None
        }
    })
}

/// The focus for `world`: the party's cell, on the road the party is on or
/// the first shaped road from its place. Falls back to the start of the
/// first shaped road.
pub fn starting_focus(world: &VarifWorld, gen: &WorldGen) -> Option<ViewFocus> {
    let here = world
        .journey
        .map(|journey| journey.from)
        .unwrap_or(world.party_at);
    let key = world.place(here).map(|p| p.key.clone()).unwrap_or_default();
    let line = gen
        .roads
        .lines
        .iter()
        .position(|line| line.from == key || line.to == key)
        .or((!gen.roads.lines.is_empty()).then_some(0));
    let cell = party_focus(world, gen).or_else(|| line.map(|i| gen.roads.lines[i].start()))?;
    let walk = line.map(|line| RoadWalk {
        line,
        along: RoadTrack::of(&gen.roads.lines[line]).nearest(cell) as f32,
    });
    Some(ViewFocus {
        cell,
        offset: Vec2::ZERO,
        walk,
    })
}

/// The position of `cell`'s centre at `height` steps, from `origin`.
pub fn cell_position(cell: WorldCell, height: f32, origin: GroundOrigin) -> Vec3 {
    let corner = origin.0.origin();
    Vec3::new(
        ((i64::from(cell.x) - i64::from(corner.x)) as f32 + 0.5) * CELL_METRES,
        height * STEP_HEIGHT,
        ((i64::from(cell.y) - i64::from(corner.y)) as f32 + 0.5) * CELL_METRES,
    )
}

/// Where chunk `coord` is placed: its top-left corner, from `origin`.
pub fn chunk_position(coord: ChunkCoord, origin: GroundOrigin) -> Vec3 {
    let side = CHUNK_SIZE as f32 * CELL_METRES;
    Vec3::new(
        (coord.x - origin.0.x) as f32 * side,
        0.0,
        (coord.y - origin.0.y) as f32 * side,
    )
}

/// The entities that draw terrain: near chunks, far levels and far trees.
type DrawnTerrain = Or<(With<TerrainChunk>, With<FarLevel>, With<WoodsTile>)>;

/// The world [`build_ground`] builds the ground of: the game, which world
/// it is, and the ground the level code generated for it, if any.
#[derive(SystemParam)]
pub(crate) struct GroundSource<'w> {
    world: Option<Res<'w, GameWorld>>,
    generation: Res<'w, WorldGeneration>,
    shared_ground: Option<Res<'w, crate::game::level::WorldGround>>,
}

/// What the ground is painted with: the surface materials, the terrain's
/// own, the palette on the GPU and the light.
#[derive(SystemParam)]
pub(crate) struct SurfaceArt<'w> {
    materials: ResMut<'w, Assets<SurfaceMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    material: Option<Res<'w, TerrainMaterial>>,
    palette_gpu: Option<Res<'w, SurfacePaletteGpu>>,
    textures_gpu: Option<Res<'w, SurfaceTexturesGpu>>,
    lighting: Res<'w, SurfaceLighting>,
    finishes: Res<'w, SurfaceFinishes>,
}

/// Builds the ground for the loaded world, and starts the view on the
/// party, when there is no ground yet or a new world was loaded.
pub(crate) fn build_ground(
    mut commands: Commands,
    source: GroundSource,
    ground: Option<Res<Ground>>,
    stream: Option<ResMut<TerrainStream>>,
    chunks: Query<Entity, DrawnTerrain>,
    art: SurfaceArt,
) {
    let GroundSource {
        world,
        generation,
        shared_ground,
    } = source;
    let SurfaceArt {
        mut materials,
        mut images,
        material,
        palette_gpu,
        textures_gpu,
        lighting,
        finishes,
    } = art;
    let Some(world) = world else {
        return;
    };
    if ground.is_some_and(|ground| ground.generation == generation.0) {
        return;
    }
    let Some(palette_gpu) = palette_gpu else {
        return;
    };
    let gen = shared_ground
        .filter(|g| g.generation == generation.0)
        .map(|g| g.gen.clone())
        .unwrap_or_else(|| Arc::new(built_in_ground(world.0.game_seed())));
    let palette = Palette::bundled();
    let colours = TerrainColours::new(&palette, &gen.maps.table);
    let stands = Stands::new(&gen, &palette);
    let initial_origin = starting_focus(&world.0, &gen).map(|focus| {
        let origin = focus.cell.chunk();
        commands.insert_resource(GroundOrigin(origin));
        commands.insert_resource(focus);
        origin
    });
    for entity in &chunks {
        commands.entity(entity).despawn();
    }
    if let Some(mut stream) = stream {
        *stream = TerrainStream::default();
    } else {
        commands.insert_resource(TerrainStream::default());
    }
    commands.insert_resource(super::far::FarTerrain::default());
    commands.insert_resource(WoodsStream::default());
    if material.is_none() {
        let origin = initial_origin.unwrap_or(ChunkCoord::new(0, 0));
        let fallback_textures;
        let textures = match textures_gpu.as_deref() {
            Some(gpu) => gpu,
            None => {
                fallback_textures = SurfaceTexturesGpu::fallback(&mut images);
                &fallback_textures
            }
        };
        let handle = materials.add(surface_material(PixelBase::new(
            PixelBaseUniform::from_lighting(&lighting, origin, &finishes),
            palette_gpu.ramps.clone(),
            textures,
        )));
        commands.insert_resource(TerrainMaterial(handle));
    }
    commands.insert_resource(Ground {
        gen,
        palette: Arc::new(palette),
        colours: Arc::new(colours),
        stands: Arc::new(stands),
        generation: generation.0,
    });
}

/// Keeps [`ViewFocus`] on the active bubble's party cell when dropped in
/// (step 66), at the party's place inside it ([`crate::game::level::FreeWalk`]), or falls back to the placeholder road walk in standalone 3D
/// harnesses without [`ActiveBubble`].
pub(crate) fn walk_the_road(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Res<Time>,
    ground: Option<Res<Ground>>,
    strategy: Option<Res<super::strategy::StrategyView>>,
    bubble: Option<Res<crate::game::level::ActiveBubble>>,
    free: Option<Res<crate::game::level::FreeWalk>>,
    focus: Option<ResMut<ViewFocus>>,
) {
    if let Some(bubble) = bubble.as_deref() {
        if let (Some(cell), Some(mut focus)) = (bubble.party_cell(), focus) {
            let offset = free.map_or(Vec2::ZERO, |free| party_offset(&free, cell));
            if focus.cell != cell || focus.offset != offset {
                focus.cell = cell;
                focus.offset = offset;
            }
        }
        return;
    }
    if strategy.is_some_and(|s| s.active) {
        return;
    }
    let (Some(keys), Some(ground), Some(mut focus)) = (keys, ground, focus) else {
        return;
    };
    let lines = &ground.gen.roads.lines;
    if lines.is_empty() {
        return;
    }
    if keys.just_pressed(KeyCode::Tab) {
        let line = focus
            .walk
            .as_ref()
            .map_or(0, |walk| (walk.line + 1) % lines.len());
        let along = RoadTrack::of(&lines[line]).nearest(focus.cell) as f32;
        focus.walk = Some(RoadWalk { line, along });
    }
    let forward = keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowUp]);
    let back = keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowDown]);
    let way = f32::from(i8::from(forward) - i8::from(back));
    let sprint = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let Some(walk) = focus.walk.clone() else {
        return;
    };
    let track = RoadTrack::of(&lines[walk.line]);
    let speed = RUN_HALF_CELLS * if sprint { SPRINT } else { 1.0 };
    let along = (walk.along + way * speed * time.delta_secs()).clamp(0.0, track.length() as f32);
    let cell = track.cell_at(along as i64);
    let next = ViewFocus {
        cell,
        offset: Vec2::ZERO,
        walk: Some(RoadWalk {
            line: walk.line,
            along,
        }),
    };
    focus.set_if_neq(next);
}

/// Where the free walk stands, from the centre of the party's `cell`, in
/// cells. On the frame the core takes a step the walk still measures from
/// the cell it left (it catches up on the next frame), so its place is
/// where the step leads. The new cell's centre made the view jump at every
/// cell crossed (playtest of 16 Dec), and the edge the walk is held at until
/// then moved it one axis at a time (playtest of 23 Dec).
pub fn party_offset(free: &crate::game::level::FreeWalk, cell: WorldCell) -> Vec2 {
    if let Some(offset) = free.stepping_to(cell) {
        return offset;
    }
    match free.cell {
        Some(here) if here.x.abs_diff(cell.x) <= 1 && here.y.abs_diff(cell.y) <= 1 => {
            free.offset + Vec2::new((here.x - cell.x) as f32, (here.y - cell.y) as f32)
        }
        _ => Vec2::ZERO,
    }
}

type NeitherChunkNorLevel = (Without<TerrainChunk>, Without<FarLevel>);

/// Moves [`GroundOrigin`] to the focus when it has got far from it, and
/// every chunk, far level and tile of far trees with it.
pub(crate) fn keep_origin_near(
    focus: Option<Res<ViewFocus>>,
    origin: Option<ResMut<GroundOrigin>>,
    mut chunks: Query<(&TerrainChunk, &mut Transform), Without<FarLevel>>,
    mut levels: Query<(&FarLevel, &mut Transform), Without<TerrainChunk>>,
    mut woods: Query<(&WoodsTile, &mut Transform), NeitherChunkNorLevel>,
) {
    let (Some(focus), Some(mut origin)) = (focus, origin) else {
        return;
    };
    let here = focus.cell.chunk();
    if super::stream::reach(here, origin.0) <= ORIGIN_REACH {
        return;
    }
    origin.0 = here;
    for (chunk, mut transform) in &mut chunks {
        transform.translation = chunk_position(chunk.0, *origin);
    }
    for (level, mut transform) in &mut levels {
        transform.translation = super::far::level_position(&level.0, *origin);
    }
    for (tile, mut transform) in &mut woods {
        transform.translation = chunk_position(tile.corner(), *origin);
    }
}

/// Collects finished jobs, starts new ones around the focus, and spawns
/// and drops the drawn chunks.
pub(crate) fn stream_terrain(
    mut commands: Commands,
    ground: Option<Res<Ground>>,
    // Where the view is, and how far it is drawn.
    (focus, settings, lapse): (
        Option<Res<ViewFocus>>,
        Res<Settings>,
        Option<Res<super::time_lapse::TimeLapse>>,
    ),
    origin: Option<Res<GroundOrigin>>,
    stream: Option<ResMut<TerrainStream>>,
    material: Option<Res<TerrainMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let (Some(ground), Some(focus), Some(origin), Some(mut stream), Some(material)) =
        (ground, focus, origin, stream, material)
    else {
        return;
    };
    let stream = &mut *stream;

    let mut i = 0;
    while i < stream.generating.len() {
        if let Some(chunk) = check_ready(&mut stream.generating[i]) {
            drop(stream.generating.swap_remove(i));
            stream.streamer.generated(Arc::new(chunk));
        } else {
            i += 1;
        }
    }
    let mut i = 0;
    while i < stream.meshing.len() {
        let coord = stream.meshing[i].0;
        if let Some((mesh, water, props, small)) = check_ready(&mut stream.meshing[i].1) {
            drop(stream.meshing.swap_remove(i));
            if stream.streamer.meshed(coord) {
                let entity = commands
                    .spawn((
                        Mesh3d(meshes.add(to_bevy_mesh(&mesh, &ground.palette))),
                        MeshMaterial3d(material.0.clone()),
                        Transform::from_translation(chunk_position(coord, *origin)),
                        TerrainChunk(coord),
                    ))
                    .with_children(|chunk| {
                        if !water.indices.is_empty() {
                            chunk.spawn((
                                Mesh3d(meshes.add(to_bevy_mesh(&water, &ground.palette))),
                                MeshMaterial3d(material.0.clone()),
                                Transform::default(),
                                NotShadowCaster,
                            ));
                        }
                        for (shows, mesh) in props.parts() {
                            chunk.spawn((
                                Mesh3d(meshes.add(to_bevy_mesh(mesh, &ground.palette))),
                                MeshMaterial3d(material.0.clone()),
                                Transform::default(),
                                shows,
                            ));
                        }
                        for (shows, range, mesh) in small {
                            chunk.spawn((
                                Mesh3d(meshes.add(to_bevy_mesh(&mesh, &ground.palette))),
                                MeshMaterial3d(material.0.clone()),
                                Transform::default(),
                                shows,
                                range.visibility(),
                                NotShadowCaster,
                            ));
                        }
                    })
                    .id();
                stream.entities.insert(coord, entity);
            }
        } else {
            i += 1;
        }
    }

    // While the way goes by, it is not the ground under the view that is
    // wanted but the ground at its end.
    let round = lapse.and_then(|lapse| lapse.ground_cell());
    let centre = round.unwrap_or(focus.cell).chunk();
    let radius = settings.graphics().near_radius;
    let plan = stream.streamer.plan(centre, radius);
    if stream.near_radius != Some(radius)
        && (stream.near_radius.is_none_or(|was| was > radius)
            || stream.streamer.is_ringed(centre, radius))
    {
        stream.near_radius = Some(radius);
    }
    for coord in plan.unmesh {
        if let Some(entity) = stream.entities.remove(&coord) {
            commands.entity(entity).despawn();
        }
    }
    let pool = AsyncComputeTaskPool::get();
    for job in plan.jobs {
        match job {
            Job::Generate(coord) => {
                let gen = ground.gen.clone();
                stream
                    .generating
                    .push(pool.spawn(async move { gen.chunk(coord) }));
            }
            Job::Mesh(coord) => {
                let Some(neighbourhood) = stream.streamer.neighbourhood(coord) else {
                    continue;
                };
                let (palette, colours) = (ground.palette.clone(), ground.colours.clone());
                let gen = ground.gen.clone();
                stream.meshing.push((
                    coord,
                    pool.spawn(async move {
                        let setting = Setting::of(&neighbourhood, gen.seed, &gen.maps);
                        let mut mesh = mesh_chunk(
                            &neighbourhood,
                            &colours,
                            &super::road_band::RoadBand::near(&gen.roads, coord),
                            &setting,
                        );
                        let water = mesh_water(&neighbourhood, &colours, &setting);
                        super::town_kit::add_town_blocks(
                            &gen,
                            coord,
                            &neighbourhood,
                            &palette,
                            &mut mesh,
                        );
                        let props =
                            gen.scatter
                                .as_ref()
                                .map_or_else(PropMeshes::default, |table| {
                                    mesh_props(
                                        table,
                                        &gen.maps.table,
                                        coord,
                                        &neighbourhood,
                                        &palette,
                                    )
                                });
                        let small = props.small_parts();
                        (mesh, water, props, small)
                    }),
                ));
            }
        }
    }
}

/// A terrain mesh as a Bevy mesh: each vertex carries its packed `(ramp,
/// base_step, surface_id, flags)` in `Mesh::ATTRIBUTE_COLOR` for
/// `surface.wesl` and `surface_id.wesl`, and one of the far terrain its trees'
/// cover and its sun's clearance in the two UVs.
pub fn to_bevy_mesh(mesh: &TerrainMesh, palette: &Palette) -> Mesh {
    let packed: Vec<[f32; 4]> = mesh
        .colours
        .iter()
        .zip(&mesh.surface_ids)
        .zip(&mesh.flags)
        .enumerate()
        .map(|(i, ((&index, &surface_id), &flags))| {
            let tex_layer = mesh.tex_layers.get(i).copied().unwrap_or(0);
            let packed = pack_surface_vertex_textured(palette, index, surface_id, flags, tex_layer);
            match mesh.unders.get(i).copied().flatten() {
                Some(under) => with_under(packed, palette, under),
                None => packed,
            }
        })
        .collect();
    let mut drawn = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh.positions.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, mesh.normals.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, packed)
    .with_inserted_indices(Indices::U32(mesh.indices.clone()));
    if !mesh.far.is_empty() {
        let cover: Vec<[f32; 2]> = mesh.far.iter().map(|far| [far.side, far.top]).collect();
        let sun_and_leaf: Vec<[f32; 2]> = mesh
            .far
            .iter()
            .map(|far| {
                let leaf = far.leaf.map_or(0.0, |leaf| pack_leaf(palette, leaf));
                [far.clearance, leaf]
            })
            .collect();
        drawn.insert_attribute(Mesh::ATTRIBUTE_UV_0, cover);
        drawn.insert_attribute(Mesh::ATTRIBUTE_UV_1, sun_and_leaf);
    }
    drawn
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use varif_core::{Bubble, Distance, Journey};

    /// The ground of the first leg's seed.
    pub(crate) fn slice_ground() -> WorldGen {
        built_in_ground(first_leg().game_seed())
    }

    /// Puts the party `walked` along the road from `from` to `to`.
    fn on_the_road(world: &mut VarifWorld, from: &str, to: &str, walked: Distance) {
        let (a, b) = (
            world.find_place(from).unwrap(),
            world.find_place(to).unwrap(),
        );
        let road = *world.road_between(a, b).unwrap();
        world.party_at = a;
        world.party_site = None;
        world.party_pos = None;
        world.town_walk = None;
        world.journey = Some(Journey {
            from: a,
            to: b,
            length: road.length,
            walked,
            encounter_chance: road.encounter_chance,
            last_encounter_roll: None,
        });
    }

    /// The view starts where the core drops the party in: at its place,
    /// and anywhere along a road, either way along its line.
    #[test]
    fn the_focus_is_the_cell_the_party_drops_in_on() {
        let world = first_leg();
        let gen = slice_ground();
        let dropped = Bubble::drop_in(&world, &gen).unwrap().party;
        assert_eq!(party_focus(&world, &gen), Some(dropped));
        for line in &gen.roads.lines {
            for (from, to) in [(&line.from, &line.to), (&line.to, &line.from)] {
                let mut world = first_leg();
                let length = {
                    let (a, b) = (
                        world.find_place(from).unwrap(),
                        world.find_place(to).unwrap(),
                    );
                    world.road_between(a, b).unwrap().length
                };
                for share in [0, 1, 3, 7, 9] {
                    let walked = Distance::from_walk_minutes(length.walk_minutes() * share / 10);
                    on_the_road(&mut world, from, to, walked);
                    let dropped = Bubble::drop_in(&world, &gen).unwrap().party;
                    assert_eq!(party_focus(&world, &gen), Some(dropped), "{from} to {to}");
                }
            }
        }
    }

    #[test]
    fn the_view_starts_on_a_road_from_the_partys_place() {
        let world = first_leg();
        let gen = slice_ground();
        let focus = starting_focus(&world, &gen).unwrap();
        let walk = focus.walk.unwrap();
        let line = &gen.roads.lines[walk.line];
        let here = &world.place(world.party_at).unwrap().key;
        assert!(&line.from == here || &line.to == here);
    }

    /// The view keeps the walker's place across the frame a step is taken
    /// and the walk has not caught up: no jump to the new cell's centre.
    #[test]
    fn the_walkers_place_carries_over_a_step_just_taken() {
        let mut free = crate::game::level::FreeWalk::default();
        let here = WorldCell::new(10, 10);
        free.settle(here);
        free.offset = Vec2::new(0.5, -0.2);
        assert_eq!(party_offset(&free, here), Vec2::new(0.5, -0.2));
        assert_eq!(
            party_offset(&free, here.offset(1, 0)),
            Vec2::new(-0.5, -0.2)
        );
        assert_eq!(party_offset(&free, WorldCell::new(40, 40)), Vec2::ZERO);
        // Walked over the edge at a slant, it goes the whole way at once.
        free.offset = Vec2::new(0.4, -0.2);
        let (to, _) = free.advance(Vec2::new(0.3, -0.1), |_| None).unwrap();
        let place = party_offset(&free, to);
        assert!((place - Vec2::new(-0.3, -0.3)).length() < 1e-5, "{place}");
    }

    #[test]
    fn chunks_and_cells_are_placed_from_the_origin() {
        let origin = GroundOrigin(ChunkCoord::new(10, 20));
        assert_eq!(
            chunk_position(ChunkCoord::new(12, 19), origin),
            Vec3::new(128.0, 0.0, -64.0)
        );
        assert_eq!(
            cell_position(WorldCell::new(320, 641), 7.0, origin),
            Vec3::new(1.0, 7.0, 3.0)
        );
    }
}
