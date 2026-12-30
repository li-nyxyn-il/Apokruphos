//! Portraits of a model: `cargo bevy -- --portrait <model> <folder>` puts one
//! model made in Blender beside the party, under a clear sky, and keeps a
//! picture of it at each of [`HOURS`], then closes. The pictures are what the
//! game draws, enlarged as it enlarges them.

use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use image::imageops::FilterType;

use super::*;
use crate::render::view3d::lighting::LightingState;
use crate::render::view3d::models::{ModelList, ModelReady, ModelShown};

/// The hours the pictures are taken at, on the first day of the year.
const HOURS: [(&str, u32); 3] = [("day", 12), ("golden", 16), ("night", 0)];

/// How many times larger each picture is than the canvas.
const ENLARGED: u32 = 3;

/// How far the camera stands from the party, in metres.
const DISTANCE: f32 = 2.4;

/// How far the camera looks to the side of straight away from the light, in
/// degrees, so that the model has a lit side and a dark one.
const ASIDE: f32 = 40.0;

/// How long the model and the ground are waited for.
const AT_MOST: Duration = Duration::from_secs(180);

/// Takes the pictures of one model and closes the game.
pub struct PortraitPlugin {
    model: String,
    folder: PathBuf,
}

impl PortraitPlugin {
    /// Makes `folder`, or says why it cannot be written to, or that there is
    /// no such model.
    pub fn new(model: &str, folder: impl Into<PathBuf>) -> Result<PortraitPlugin, String> {
        let folder = folder.into();
        if ModelList::default().0.get(model).is_none() {
            return Err(format!("There is no model {model:?} in models.ron."));
        }
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Could not make {}: {error}", folder.display()))?;
        let model = model.to_string();
        Ok(PortraitPlugin { model, folder })
    }
}

impl Plugin for PortraitPlugin {
    fn build(&self, app: &mut App) {
        let shaders = ShadersToBuild::default();
        app.insert_resource(Sitting {
            model: self.model.clone(),
            folder: self.folder.clone(),
            hour: 0,
            still: 0,
            asked: false,
            began: Instant::now(),
        })
        .insert_resource(crate::game::clock::ClockHeld)
        .insert_resource(shaders.clone())
        .insert_resource(SettingsPath(self.folder.join("settings.ron")))
        .insert_resource(WinitSettings::continuous())
        .add_systems(PreUpdate, let_go_of_the_controls.after(InputSystems))
        .add_systems(
            Update,
            (enter_the_world, sit)
                .chain()
                .in_set(GameSet::Presentation)
                .after(super::super::rig::steer_rig)
                .after(super::super::ground::walk_the_road)
                .before(super::super::ground::keep_origin_near)
                .run_if(resource_exists::<GameWorld>),
        );
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(shaders);
            render_app.add_systems(Render, count_the_shaders.in_set(RenderSystems::Cleanup));
        }
    }
}

/// How far the pictures have got.
#[derive(Resource)]
struct Sitting {
    model: String,
    folder: PathBuf,
    /// The place in [`HOURS`] of the picture being taken.
    hour: usize,
    /// How many frames everything has been there for.
    still: u32,
    /// Whether the picture has been asked for.
    asked: bool,
    began: Instant,
}

/// What the picture is of.
#[derive(SystemParam)]
struct Scene<'w, 's> {
    canvas: Res<'w, PixelCanvas>,
    guard: Res<'w, CanvasGuard>,
    light: Res<'w, LightingState>,
    ready: Query<'w, 's, &'static ModelReady>,
}

/// Puts the party, the camera and the model in place for the next picture,
/// and takes it once all is there and still.
fn sit(
    mut commands: Commands,
    mut sitting: ResMut<Sitting>,
    (mut game, mut shown): (ResMut<GameWorld>, ResMut<ModelShown>),
    (played_on, scene): (PlayedOn, Scene),
    (focus, mut rig): (Option<ResMut<ViewFocus>>, ResMut<CameraRig>),
    mut road: Local<Option<Stand>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(&(name, hour)) = HOURS.get(sitting.hour) else {
        exit.write(AppExit::Success);
        return;
    };
    if sitting.began.elapsed() > AT_MOST {
        error!("The model or the ground did not load, so not every picture was taken.");
        exit.write(AppExit::error());
        return;
    }
    let (Some(ground), Some(mut focus)) = (played_on.ground.as_ref(), focus) else {
        return;
    };
    let road = *road.get_or_insert_with(|| {
        stand(&ground.gen, Spot::Road).expect("the ground has a road to stand on")
    });
    if game.0.hour != hour {
        game.0.hour = hour;
    }
    if focus.cell != road.cell || focus.offset != Vec2::ZERO {
        focus.cell = road.cell;
        focus.offset = Vec2::ZERO;
    }
    let away = -scene.light.toward;
    let looking = CameraRig {
        yaw: (away.x.atan2(-away.z).to_degrees() + ASIDE).rem_euclid(360.0),
        pitch: 8.0,
        distance: DISTANCE,
        ..default()
    };
    // Put away for a moment between pictures, so that it comes back at the
    // camera's right.
    let key = (sitting.still > 0).then(|| sitting.model.clone());
    shown.set_if_neq(ModelShown {
        key,
        // Its front to the camera.
        turn: -looking.yaw,
        turning: false,
    });
    let is_coming = rig.set_if_neq(looking) || !played_on.is_finished(road.cell);
    let is_drawn = played_on.shaders.0.load(Ordering::Relaxed) == 0;
    sitting.still = match (is_coming, sitting.still) {
        (true, _) => 0,
        // The model comes only once it is chosen.
        (_, 0) => 1,
        (_, still) if is_drawn && !scene.ready.is_empty() => still + 1,
        (_, still) => still.min(2),
    };
    if sitting.still < SETTLED || sitting.asked {
        return;
    }
    sitting.asked = true;
    let file = sitting.folder.join(format!("{}-{name}.png", sitting.model));
    let guard = scene.guard.0;
    commands
        .spawn(Screenshot::image(scene.canvas.0.clone()))
        .observe(
            move |taken: On<ScreenshotCaptured>, mut sitting: ResMut<Sitting>| {
                match enlarge(&taken.image, guard, &file) {
                    Ok(()) => info!("Wrote {}.", file.display()),
                    Err(error) => error!("Could not write {}: {error}", file.display()),
                }
                sitting.hour += 1;
                sitting.still = 0;
                sitting.asked = false;
            },
        );
}

/// Writes the shown part of `canvas`, enlarged, as a PNG.
fn enlarge(canvas: &Image, guard: u32, file: &FilePath) -> Result<(), String> {
    let picture = (canvas.clone().try_into_dynamic()).map_err(|error| error.to_string())?;
    let (width, height) = (picture.width() - 2 * guard, picture.height() - 2 * guard);
    picture
        .crop_imm(guard, guard, width, height)
        .resize_exact(width * ENLARGED, height * ENLARGED, FilterType::Nearest)
        .to_rgb8()
        .save(file)
        .map_err(|error| error.to_string())
}
