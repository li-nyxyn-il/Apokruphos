//! The capture: `cargo bevy -- --capture <folder>` plays fixed camera paths
//! through the 3D view and measures them (Pixel Vista roadmap step 50, spec
//! §11.1).
//!
//! Every path ([`path::PATHS`]) is played twice, on the world the data
//! starts with, under a clear sky at the path's hour. The game's time moves
//! by the same step each frame, so both plays, and every machine, draw the
//! same frames.
//!
//! - The first play is timed, drawing as fast as the machine can.
//! - The second reads every frame back and scores how much it shimmers
//!   ([`score`]), keeps a picture twice a second, and ends with one of the
//!   surfaces' own colours to check against the palette.
//!
//! The folder then holds `report.md`, `frames.csv` and the pictures
//! ([`report`]). The graphics settings are the defaults, unless the folder
//! has a `settings.ron` of its own; the player's settings and saves are
//! never touched.

pub mod path;
pub mod report;
pub mod score;

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path as FilePath, PathBuf};
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::camera::Projection;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::ecs::system::SystemParam;
use bevy::math::DMat4;
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::gpu_readback::{Readback, ReadbackComplete, ReadbackOnce};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    BufferUsages, Extent3d, Origin3d, TexelCopyBufferInfo, TexelCopyBufferLayout,
    TexelCopyTextureInfo, TextureAspect, TextureDimension, TextureFormat, TextureUsages,
};
use bevy::render::renderer::{RenderAdapterInfo, RenderContext, RenderDevice, ViewQuery};
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::render::view::ViewDepthStencilTexture;
use bevy::render::RenderApp;
use bevy::time::TimeUpdateStrategy;
use bevy::window::{PresentMode, PrimaryWindow};
use bevy::winit::WinitSettings;
use varif_core::{SkyState, TimeMode, World as VarifWorld, WorldCell};

use self::path::{stand, Path, Spot, Stand, PATHS};
use self::report::{frames_csv, report, Measured};
use self::score::{shimmer, Picture, BACK};
use super::far::FarTerrain;
use super::ground::{Ground, TerrainStream, ViewFocus};
use super::id_pass::PixelVistaSurfacePass;
use super::lighting::LightingDebug;
use super::rig::CameraRig;
use super::targets::PixelVistaTargets;
use crate::game::level::{ActiveBubble, LevelAction};
use crate::game::mode::wanted_mode;
use crate::game::{GameSet, GameWorld, Mode};
use crate::render::camera::{CanvasGuard, CanvasSize, PixelCanvas, WorldCamera};
use crate::render::palette::Palette;
use crate::settings::{Settings, SettingsPath};

/// How many frames of a path make a second of the game.
pub const FRAMES_PER_SECOND: u32 = 60;

/// How many frames in a row the ground must be finished before a path is
/// played, so that the shaders are built and nothing is still coming in.
/// PLACEHOLDER.
const SETTLED: u32 = 30;

/// How many frames apart the kept pictures are. PLACEHOLDER.
const PICTURE_EVERY: u32 = 30;

/// How many frames the albedo view is given to be drawn.
const ALBEDO_FRAMES: u32 = 4;

/// Plays and measures the paths, writes them to the folder, and closes the
/// game.
pub struct CapturePlugin {
    folder: PathBuf,
}

impl CapturePlugin {
    /// Makes `folder`, or says why it cannot be written to.
    pub fn new(folder: impl Into<PathBuf>) -> Result<CapturePlugin, String> {
        let folder = folder.into();
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Could not make {}: {error}", folder.display()))?;
        Ok(CapturePlugin { folder })
    }
}

/// Makes `world` keep still and clear while it is captured.
pub fn hold_still(world: &mut VarifWorld) {
    world.time_mode = TimeMode::TurnBased;
    world.weather_override = Some(SkyState::Clear);
    world.minute = 0;
}

impl Plugin for CapturePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Capture::new(self.folder.clone()))
            .insert_resource(SettingsPath(self.folder.join("settings.ron")))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
                1.0 / f64::from(FRAMES_PER_SECOND),
            )))
            // A window behind another is otherwise drawn at a slower rate.
            .insert_resource(WinitSettings::continuous())
            .add_plugins(ExtractResourcePlugin::<DepthCopy>::default())
            .add_systems(PostStartup, open_the_targets)
            .add_systems(
                Update,
                (enter_the_world, play)
                    .chain()
                    .in_set(GameSet::Presentation)
                    .after(super::rig::steer_rig)
                    .after(super::ground::stand_at_camp)
                    .before(super::ground::keep_origin_near)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(Last, (read_the_frame, finish).chain())
            .add_observer(take_reading);
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(
                Core3d,
                copy_depth
                    .after(Core3dSystems::MainPass)
                    .before(Core3dSystems::PostProcess),
            );
        }
    }
}

/// What the capture is doing with the path it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Waiting for the ground, for so many frames in a row so far, before
    /// the timed play or the scored one.
    Settle { still: u32, scored: bool },
    /// The timed play, on this frame.
    Time(u32),
    /// The scored play, on this frame.
    Score(u32),
    /// The albedo view, up for so many frames.
    Albedo(u32),
}

const START: Stage = Stage::Settle {
    still: 0,
    scored: false,
};

/// How far the capture has got.
#[derive(Resource)]
struct Capture {
    folder: PathBuf,
    /// The path being played, by its place in [`PATHS`]; past the last when
    /// all are done.
    path: usize,
    stage: Stage,
    /// When the last frame of a timed play began.
    began: Option<Instant>,
    /// The frame to read back once it is drawn.
    wanted: Option<FrameKey>,
    /// Frames being read back.
    coming: BTreeMap<FrameKey, Coming>,
    /// The frames before the next to be scored, oldest first.
    before: VecDeque<(FrameKey, Picture)>,
    measured: Vec<Measured>,
    /// The first file that could not be written, and why.
    failed: Option<String>,
}

/// A frame of a path: the path, then the frame, with the albedo view as the
/// frame after the last.
type FrameKey = (usize, u32);

/// A frame being read back.
#[derive(Default)]
struct Coming {
    clip_from_world: DMat4,
    canvas: Option<Vec<u8>>,
    ids: Option<Vec<u8>>,
    depth: Option<Vec<u8>>,
}

impl Capture {
    fn new(folder: PathBuf) -> Capture {
        Capture {
            folder,
            path: 0,
            stage: START,
            began: None,
            wanted: None,
            coming: BTreeMap::new(),
            before: VecDeque::new(),
            measured: vec![Measured::default(); PATHS.len()],
            failed: None,
        }
    }

    fn write(&mut self, name: &str, write: impl FnOnce(&FilePath) -> Result<(), String>) {
        let file = self.folder.join(name);
        if let Err(error) = write(&file) {
            self.failed
                .get_or_insert(format!("Could not write {}: {error}", file.display()));
        }
    }

    /// Scores the frames that have come back, in order.
    fn score(&mut self, shape: (UVec2, u32), palette: &Palette) {
        while let Some(entry) = self.coming.first_entry() {
            let coming = entry.get();
            if coming.canvas.is_none() || coming.ids.is_none() || coming.depth.is_none() {
                return;
            }
            let (key, coming) = entry.remove_entry();
            let Some(picture) = coming.picture(shape) else {
                return;
            };
            self.take(key, picture, palette);
        }
    }

    fn take(&mut self, key: FrameKey, picture: Picture, palette: &Palette) {
        let (index, frame) = key;
        let path = PATHS[index];
        if frame == path.frames() {
            let known = |rgb| palette.swatches.iter().any(|swatch| swatch.rgb == rgb);
            self.measured[index].in_palette = Some(picture.known_colours(known));
            self.write(&format!("{}-albedo.png", path.id), |file| {
                save(&picture, file)
            });
            return;
        }
        if frame.is_multiple_of(PICTURE_EVERY) {
            self.write(&format!("{}-{frame:04}.png", path.id), |file| {
                save(&picture, file)
            });
        }
        self.before.retain(|((before, _), _)| *before == index);
        let before: Vec<&Picture> = self.before.iter().map(|(_, picture)| picture).collect();
        if let Some(found) = shimmer(&before, &picture) {
            self.measured[index].shimmer.push(found);
        }
        self.before.push_back((key, picture));
        if self.before.len() > BACK {
            self.before.pop_front();
        }
    }
}

impl Coming {
    /// The picture, once all of it has come back.
    fn picture(self, (size, guard): (UVec2, u32)) -> Option<Picture> {
        let rgb = pixels(&self.canvas?, size, |[r, g, b, _]: [u8; 4]| [r, g, b]);
        let ids = pixels(&self.ids?, size, u16::from_le_bytes);
        let depth = pixels(&self.depth?, size, f32::from_le_bytes);
        Some(Picture::new(
            (size, guard),
            rgb,
            ids,
            depth,
            self.clip_from_world,
        ))
    }
}

/// The pixels of a picture of `size` read back from the GPU, whose rows are
/// padded.
fn pixels<const N: usize, T>(data: &[u8], size: UVec2, of: impl Fn([u8; N]) -> T) -> Vec<T> {
    let row = data.len() / size.y as usize;
    data.chunks_exact(row)
        .flat_map(|row| row.as_chunks::<N>().0.iter().take(size.x as usize))
        .map(|pixel| of(*pixel))
        .collect()
}

/// Writes the shown part of `picture` as a PNG.
fn save(picture: &Picture, file: &FilePath) -> Result<(), String> {
    let shown = picture.size - UVec2::splat(2 * picture.guard);
    let data = picture
        .shown_pixels()
        .flat_map(|i| {
            let [r, g, b] = picture.rgb[i];
            [r, g, b, 255]
        })
        .collect();
    let image = Image::new(
        Extent3d {
            width: shown.x,
            height: shown.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::MAIN_WORLD,
    );
    let image = image
        .try_into_dynamic()
        .map_err(|error| error.to_string())?;
    image.save(file).map_err(|error| error.to_string())
}

/// Where the depth is copied to be read back.
#[derive(Resource, ExtractResource, Clone)]
#[extract_app(RenderApp)]
struct DepthCopy(Handle<ShaderBuffer>);

/// Lets the canvas, the IDs and the depth be read back, and takes the
/// screen's own rate off the window.
fn open_the_targets(
    mut commands: Commands,
    canvas: Res<PixelCanvas>,
    targets: Res<PixelVistaTargets>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut cameras: Query<&mut Camera3d, With<WorldCamera>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    let mut size = UVec2::ONE;
    for handle in [&canvas.0, &targets.id] {
        if let Some(mut image) = images.get_mut(handle) {
            image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
            size = image.size();
        }
    }
    for mut camera in &mut cameras {
        let usages = TextureUsages::from(camera.depth_texture_usages);
        camera.depth_texture_usages = (usages | TextureUsages::COPY_SRC).into();
    }
    let bytes = u64::from(depth_row(size.x)) * u64::from(size.y);
    let mut buffer = ShaderBuffer::with_size(bytes, RenderAssetUsages::RENDER_WORLD);
    buffer.buffer_usage |= BufferUsages::COPY_DST | BufferUsages::COPY_SRC;
    commands.insert_resource(DepthCopy(buffers.add(buffer)));
    for mut window in &mut windows {
        window.present_mode = PresentMode::AutoNoVsync;
    }
}

/// The bytes in a row of the copied depth, `width` pixels wide.
fn depth_row(width: u32) -> u32 {
    RenderDevice::align_copy_bytes_per_row(width as usize * size_of::<f32>()) as u32
}

/// Copies the depth the scene was drawn with.
fn copy_depth(
    view: ViewQuery<&ViewDepthStencilTexture, With<PixelVistaSurfacePass>>,
    copy: Option<Res<DepthCopy>>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    mut context: RenderContext,
) {
    let Some(buffer) = copy.and_then(|copy| buffers.get(&copy.0)) else {
        return;
    };
    let depth = view.into_inner().texture();
    context.command_encoder().copy_texture_to_buffer(
        TexelCopyTextureInfo {
            texture: depth,
            mip_level: 0,
            origin: Origin3d::ZERO,
            aspect: TextureAspect::DepthOnly,
        },
        TexelCopyBufferInfo {
            buffer: &buffer.buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(depth_row(depth.width())),
                rows_per_image: None,
            },
        },
        depth.size(),
    );
}

/// Leaves the title and drops in, as the player would.
fn enter_the_world(
    game: Res<GameWorld>,
    mode: Res<State<Mode>>,
    bubble: Res<ActiveBubble>,
    mut next: ResMut<NextState<Mode>>,
    mut actions: MessageWriter<LevelAction>,
) {
    if *mode.get() == Mode::Title {
        next.set(wanted_mode(&game.0));
    } else if !bubble.is_dropped_in() {
        actions.write(LevelAction::DropIn);
    }
}

/// The ground the paths are played on.
#[derive(SystemParam)]
struct PlayedOn<'w> {
    ground: Option<Res<'w, Ground>>,
    stream: Option<Res<'w, TerrainStream>>,
    far: Option<Res<'w, FarTerrain>>,
    bubble: Res<'w, ActiveBubble>,
    settings: Res<'w, Settings>,
}

impl PlayedOn<'_> {
    /// Whether all of the ground round `cell` is drawn.
    fn is_finished(&self, cell: WorldCell) -> bool {
        let radius = self.settings.graphics().near_radius;
        self.bubble.is_dropped_in()
            && self.stream.as_ref().is_some_and(|stream| {
                stream.streamer.is_ringed(cell.chunk(), radius) && stream.streamer.in_flight() == 0
            })
            && self.far.as_ref().is_some_and(|far| far.is_settled())
    }
}

/// Puts the party and the camera where the path has them this frame, and
/// goes on to the next.
fn play(
    mut capture: ResMut<Capture>,
    mut game: ResMut<GameWorld>,
    played_on: PlayedOn,
    focus: Option<ResMut<ViewFocus>>,
    mut rig: ResMut<CameraRig>,
    mut debug: ResMut<LightingDebug>,
    // Where the road and the wall are, and the path last begun.
    (mut stands, mut started): (Local<Option<[Stand; 2]>>, Local<Option<usize>>),
) {
    capture.wanted = None;
    let Some(path) = PATHS.get(capture.path).copied() else {
        return;
    };
    let (Some(ground), Some(mut focus)) = (played_on.ground.as_ref(), focus) else {
        return;
    };
    let [road, wall] = *stands.get_or_insert_with(|| {
        [Spot::Road, Spot::Wall].map(|spot| {
            stand(&ground.gen, spot).unwrap_or_else(|| panic!("the ground has no {spot:?} to play"))
        })
    });
    let at = match path.spot {
        Spot::Road => road,
        Spot::Wall => wall,
    };
    if game.0.hour != path.hour {
        game.0.hour = path.hour;
    }

    let now = Instant::now();
    let last = capture.began.take();
    let index = capture.path;
    let (frame, next) = match capture.stage {
        Stage::Settle { still, scored } => {
            let still = if played_on.is_finished(at.cell) {
                still + 1
            } else {
                0
            };
            let next = match (still > SETTLED, scored) {
                (true, false) => Stage::Time(0),
                (true, true) => Stage::Score(0),
                (false, _) => Stage::Settle { still, scored },
            };
            (0, next)
        }
        Stage::Time(frame) => {
            if let Some(last) = last {
                let ms = (now - last).as_secs_f64() * 1000.0;
                capture.measured[index].times.push(ms);
            }
            // One more frame, to time the last.
            if frame < path.frames() {
                capture.began = Some(now);
                (frame, Stage::Time(frame + 1))
            } else {
                let settle = Stage::Settle {
                    still: 0,
                    scored: true,
                };
                (0, settle)
            }
        }
        Stage::Score(frame) => {
            capture.wanted = Some((index, frame));
            let next = if frame + 1 < path.frames() {
                Stage::Score(frame + 1)
            } else {
                Stage::Albedo(0)
            };
            (frame, next)
        }
        Stage::Albedo(up) => {
            debug.set_if_neq(LightingDebug::Albedo);
            let next = if up < ALBEDO_FRAMES {
                Stage::Albedo(up + 1)
            } else {
                capture.wanted = Some((index, path.frames()));
                capture.path += 1;
                START
            };
            (path.frames() - 1, next)
        }
    };
    if !matches!(capture.stage, Stage::Albedo(_)) {
        debug.set_if_neq(LightingDebug::Lit);
    }
    if started.replace(index) != Some(index) {
        info!("Capturing {}: {}.", path.id, path.what);
    }
    capture.stage = next;

    let (cell, offset, looking) = path.at(at, frame);
    if focus.cell != cell || focus.offset != offset {
        focus.cell = cell;
        focus.offset = offset;
    }
    rig.set_if_neq(looking);
}

/// A part of a frame being read back.
#[derive(Component, Clone, Copy)]
struct Reading {
    frame: FrameKey,
    part: Part,
}

#[derive(Clone, Copy)]
enum Part {
    Canvas,
    Ids,
    Depth,
}

/// Asks for the frame about to be drawn, with the camera it is drawn from.
fn read_the_frame(
    mut commands: Commands,
    mut capture: ResMut<Capture>,
    canvas: Res<PixelCanvas>,
    targets: Res<PixelVistaTargets>,
    depth: Option<Res<DepthCopy>>,
    cameras: Query<(&GlobalTransform, &Projection), With<WorldCamera>>,
) {
    let (Some(frame), Some(depth), Ok((at, projection))) =
        (capture.wanted.take(), depth, cameras.single())
    else {
        return;
    };
    let clip_from_view = projection.get_clip_from_view().as_dmat4();
    let coming = Coming {
        clip_from_world: clip_from_view * at.to_matrix().as_dmat4().inverse(),
        ..default()
    };
    capture.coming.insert(frame, coming);
    for (part, readback) in [
        (Part::Canvas, Readback::texture(canvas.0.clone())),
        (Part::Ids, Readback::texture(targets.id.clone())),
        (Part::Depth, Readback::buffer(depth.0.clone())),
    ] {
        commands.spawn((Reading { frame, part }, readback, ReadbackOnce));
    }
}

/// Takes a part that has come back, and scores the frames that are whole.
fn take_reading(
    read: On<ReadbackComplete>,
    mut commands: Commands,
    mut capture: ResMut<Capture>,
    readings: Query<&Reading>,
    (size, guard): (Res<CanvasSize>, Res<CanvasGuard>),
    mut palette: Local<Option<Palette>>,
) {
    let Ok(&Reading { frame, part }) = readings.get(read.entity) else {
        return;
    };
    commands.entity(read.entity).despawn();
    let Some(coming) = capture.coming.get_mut(&frame) else {
        return;
    };
    let slot = match part {
        Part::Canvas => &mut coming.canvas,
        Part::Ids => &mut coming.ids,
        Part::Depth => &mut coming.depth,
    };
    *slot = Some(read.data.clone());
    let palette = palette.get_or_insert_with(Palette::bundled);
    capture.score((guard.image_size(size.0), guard.0), palette);
}

/// Writes the report once every path is played and scored, and closes the
/// game.
fn finish(
    mut capture: ResMut<Capture>,
    adapter: Option<Res<RenderAdapterInfo>>,
    settings: Res<Settings>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
    mut done: Local<bool>,
) {
    if *done || capture.path < PATHS.len() || !capture.coming.is_empty() || capture.wanted.is_some()
    {
        return;
    }
    *done = true;
    let card = adapter.map_or("unknown".to_string(), |card| {
        format!("{} ({:?}, {})", card.name, card.backend, card.driver_info)
    });
    let window = windows
        .single()
        .map_or(UVec2::ZERO, |window| window.physical_size());
    let graphics = settings.graphics();
    let mut about = format!(
        "- Graphics card: {card}\n- Window: {} x {}\n- Drawn: {} far levels, {} near chunks each way, {:?} shadows",
        window.x, window.y, graphics.far_levels, graphics.near_radius, graphics.shadows
    );
    if cfg!(debug_assertions) {
        about.push_str(
            "\n- This is a debug build, so the frame times are not the game's. \
             Run `cargo run --release -p varif-bevy -- --capture <folder>`.",
        );
    }
    let measured = std::mem::take(&mut capture.measured);
    let paths: Vec<(Path, Measured)> = PATHS.into_iter().zip(measured).collect();
    let text = report(&about, &paths);
    println!("{text}");
    let write = |text: String| {
        move |file: &FilePath| std::fs::write(file, text).map_err(|error| error.to_string())
    };
    capture.write("report.md", write(text));
    capture.write("frames.csv", write(frames_csv(&paths)));
    exit.write(match &capture.failed {
        Some(error) => {
            error!("{error}");
            AppExit::error()
        }
        None => {
            info!("The capture is in {}.", capture.folder.display());
            AppExit::Success
        }
    });
}

#[cfg(test)]
mod tests;
