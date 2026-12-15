//! The pixel canvas: Iyve's option A (design, "Pixel-perfect camera and
//! scaling").
//!
//! The world camera renders the world into a small image, the canvas. The
//! screen camera shows that image scaled by a whole number, centred, with
//! bars around it where the window is not an exact multiple. Every art pixel
//! is then a square of whole screen pixels, and the field of view is the
//! same on every screen. Text on the screen camera stays sharp.
//!
//! The 2D view draws with a flat camera into a 480 × 270 canvas. The 3D
//! view (Pixel Vista roadmap step 43, spec §1.2 and §1.3) asks for a
//! perspective camera ([`WorldCameraKind::Perspective`]) into a 640 × 360
//! canvas with a 2 px guard band ([`CanvasGuard`]) on every side. The
//! guard is drawn but never shown: it is the room the camera's sub-pixel
//! offset (spec §3.3, step 47, [`CanvasSubPixel`]) slides the shown canvas
//! into.

use bevy::asset::AssetEvent;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{
    CameraProjection, ClearColorConfig, PerspectiveProjection, Projection, RenderTarget,
    ScalingMode,
};
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::{DebandDither, Msaa, Tonemapping};
use bevy::window::PrimaryWindow;

/// The canvas size the game starts with, in art pixels: Tier 1's. A view
/// asks for its own tier's size through [`CanvasSize`].
pub const CANVAS_SIZE: UVec2 = UVec2::new(480, 270);

/// The world's render layer, which the world camera draws into the canvas.
/// Anything spawned without a layer is on it.
pub const WORLD_LAYER: usize = 0;

/// The screen camera's render layer: the canvas itself, and text and
/// panels drawn at the screen's own resolution.
pub const SCREEN_LAYER: usize = 1;

/// The colour of the world where nothing is drawn.
const CANVAS_CLEAR: Color = Color::srgb(0.02, 0.02, 0.06);

/// The kind of camera that draws the world into the canvas, chosen by the
/// view before the canvas is made.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorldCameraKind {
    /// A 2D camera with an orthographic projection: the 2D view's.
    #[default]
    Flat,
    /// A 3D camera with a perspective projection, MSAA and tonemapping off
    /// (Pixel Vista spec §1.2): the 3D view's.
    Perspective,
}

/// Art pixels drawn beyond each edge of the canvas and never shown, so
/// the shown canvas can slide by part of a pixel without an empty edge
/// (Pixel Vista spec §3.3). The canvas image is [`CanvasSize`] plus twice
/// this on each axis. Canvas pixel positions ([`CanvasFit::window_to_canvas`])
/// are measured from the shown canvas's corner, inside the guard.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CanvasGuard(pub u32);

impl CanvasGuard {
    /// The size of the canvas image for a shown canvas of `shown`.
    pub fn image_size(self, shown: UVec2) -> UVec2 {
        shown + UVec2::splat(2 * self.0)
    }

    /// The part of the canvas image that is shown, in image pixels, or
    /// `None` when there is no guard and the whole image is shown.
    pub fn shown_rect(self, shown: UVec2) -> Option<Rect> {
        (self.0 > 0).then(|| {
            let corner = Vec2::splat(self.0 as f32);
            Rect::from_corners(corner, corner + shown.as_vec2())
        })
    }
}

/// How far the shown canvas slides inside its guard band, in art pixels
/// (Pixel Vista spec §3.3, step 47): the part of a pixel the 3D camera's
/// snapped position is off from where it should be. Positive x shows the
/// canvas from further right (the picture moves left on the screen);
/// positive y from further down (the picture moves up). Always a whole
/// number of screen pixels, and never more than the guard. Zero in the 2D
/// view.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct CanvasSubPixel(pub Vec2);

impl CanvasGuard {
    /// [`CanvasGuard::shown_rect`] slid by `shift` art pixels, held inside
    /// the guard.
    pub fn shifted_rect(self, shown: UVec2, shift: Vec2) -> Option<Rect> {
        let limit = Vec2::splat(self.0 as f32);
        let shift = shift.clamp(-limit, limit);
        self.shown_rect(shown).map(|rect| Rect {
            min: rect.min + shift,
            max: rect.max + shift,
        })
    }
}

/// The 3D view's horizontal field of view across the shown canvas
/// (Pixel Vista spec D18: the third-person camera is locked at 60°).
pub const PERSPECTIVE_FOV_DEGREES: f32 = 60.0;

/// How far the 3D view's camera sees, in metres: past the corners of the
/// far terrain's level 11 (about 524 km either way, so about 741 km to a
/// corner; Pixel Vista roadmap step 57).
pub const PERSPECTIVE_FAR_METRES: f32 = 760_000.0;

/// The perspective projection for a shown canvas of `shown` with `guard`.
///
/// The field of view is [`PERSPECTIVE_FOV_DEGREES`] across the shown
/// width, so the guard widens the drawn view by its own pixels rather than
/// squeezing the shown ones: every canvas pixel covers the same angle,
/// guard or not. Bevy's projection takes the vertical angle, over the
/// whole image, and sets the aspect from the image.
pub fn perspective_projection(shown: UVec2, guard: CanvasGuard) -> PerspectiveProjection {
    perspective_projection_across(shown, guard, PERSPECTIVE_FOV_DEGREES)
}

/// [`perspective_projection`] with `across_degrees` across the shown width
/// in place of the third-person 60°: the first-person camera's own field of
/// view (Pixel Vista spec §5.1, step 47).
pub fn perspective_projection_across(
    shown: UVec2,
    guard: CanvasGuard,
    across_degrees: f32,
) -> PerspectiveProjection {
    let image = guard.image_size(shown).as_vec2();
    // tan of half the angle, per canvas pixel from the centre.
    let per_pixel = (across_degrees.to_radians() / 2.0).tan() / (shown.x as f32 / 2.0);
    PerspectiveProjection {
        fov: 2.0 * (per_pixel * image.y / 2.0).atan(),
        aspect_ratio: image.x / image.y,
        far: PERSPECTIVE_FAR_METRES,
        ..default()
    }
}

/// How the canvas sits in the window, in physical pixels.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanvasFit {
    /// Screen pixels per art pixel, along each axis.
    pub scale: u32,
    /// From the window's top-left corner to the canvas's. Negative when the
    /// window is smaller than the canvas.
    pub offset: IVec2,
}

impl Default for CanvasFit {
    fn default() -> Self {
        Self {
            scale: 1,
            offset: IVec2::ZERO,
        }
    }
}

/// The largest whole scale at which `canvas` fits in `window` (never below
/// 1), centred on a whole physical pixel.
pub fn fit_canvas(window: UVec2, canvas: UVec2) -> CanvasFit {
    let scale = (window / canvas.max(UVec2::ONE)).min_element().max(1);
    let spare = window.as_ivec2() - (canvas * scale).as_ivec2();
    CanvasFit {
        scale,
        offset: spare.div_euclid(IVec2::splat(2)),
    }
}

impl CanvasFit {
    /// The canvas pixel under a window position in physical pixels, with
    /// both measured from the top-left, or `None` in the bars.
    pub fn window_to_canvas(&self, physical: Vec2, canvas: UVec2) -> Option<Vec2> {
        let at = (physical - self.offset.as_vec2()) / self.scale as f32;
        let inside = at.cmpge(Vec2::ZERO).all() && at.cmplt(canvas.as_vec2()).all();
        inside.then_some(at)
    }

    /// The canvas's centre, measured from the window's centre in physical
    /// pixels with Y up. Half a pixel when the bars cannot be even.
    pub fn centre_offset(&self, window: UVec2, canvas: UVec2) -> Vec2 {
        let centre = self.offset.as_vec2() + (canvas * self.scale).as_vec2() / 2.0;
        let from_centre = centre - window.as_vec2() / 2.0;
        Vec2::new(from_centre.x, -from_centre.y)
    }
}

/// The world point under a canvas pixel position (measured from the
/// canvas's top-left), for a world camera at `camera` with `scale` world
/// units per canvas pixel.
pub fn canvas_to_world(canvas_at: Vec2, canvas: UVec2, camera: Vec2, scale: f32) -> Vec2 {
    let from_centre = canvas_at - canvas.as_vec2() / 2.0;
    camera + Vec2::new(from_centre.x, -from_centre.y) * scale
}

/// True when `projection` already matches `canvas` at `scale`, so callers
/// can avoid mutably dereferencing `Mut<Projection>` and spuriously marking
/// it changed every frame.
pub fn projection_matches(projection: &Projection, canvas: UVec2, scale: f32) -> bool {
    let (width, height) = (canvas.x as f32, canvas.y as f32);
    match projection {
        Projection::Orthographic(ortho) => {
            ortho.scale == scale
                && matches!(
                    ortho.scaling_mode,
                    ScalingMode::Fixed {
                        width: fixed_width,
                        height: fixed_height,
                    } if fixed_width == width && fixed_height == height
                )
        }
        _ => true,
    }
}

/// Fixes the world camera's projection to the canvas's own shape at
/// `scale` world units per canvas pixel.
///
/// A portrait window would otherwise keep the 480 × 270 projection the
/// canvas was created with, and the world would be stretched into the
/// upright picture.
pub fn fit_projection(projection: &mut Projection, canvas: UVec2, scale: f32) {
    if projection_matches(projection, canvas, scale) {
        return;
    }
    let (width, height) = (canvas.x as f32, canvas.y as f32);
    if let Projection::Orthographic(ortho) = projection {
        ortho.scale = scale;
        ortho.scaling_mode = ScalingMode::Fixed { width, height };
        CameraProjection::update(ortho, width, height);
    }
}

/// The canvas image.
#[derive(Resource, Clone, Debug)]
pub struct PixelCanvas(pub Handle<Image>);

/// The canvas size wanted now, in art pixels. Views set it for their zoom
/// tier, and the canvas image is resized to match.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanvasSize(pub UVec2);

impl Default for CanvasSize {
    fn default() -> Self {
        Self(CANVAS_SIZE)
    }
}

/// The camera that draws the world into the canvas.
#[derive(Component)]
pub struct WorldCamera;

/// The camera that draws the canvas, and screen text, into the window.
#[derive(Component)]
pub struct ScreenCamera;

/// The sprite that shows the canvas on the screen.
#[derive(Component)]
pub struct CanvasSprite;

/// The pixel canvas, its two cameras, and the fit to the window.
pub struct PixelCanvasPlugin;

impl Plugin for PixelCanvasPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CanvasFit>()
            .init_resource::<CanvasSize>()
            .init_resource::<CanvasGuard>()
            .init_resource::<WorldCameraKind>()
            .init_resource::<CanvasSubPixel>()
            .add_message::<AssetEvent<Image>>()
            .add_systems(Startup, spawn_canvas)
            .add_systems(Update, (resize_canvas, fit_to_window, shift_canvas).chain());
    }
}

/// Gives the canvas image the size in [`CanvasSize`].
///
/// The image is replaced, not resized. Bevy takes a render target's bytes
/// on the first upload and will not allocate another GPU texture for it, so
/// resizing leaves the old picture in place and the sprite stretches it into
/// the new shape. The camera reads asset events before the asset plugin
/// flushes them, so the new image is announced here, in this frame.
pub(crate) fn resize_canvas(
    size: Res<CanvasSize>,
    guard: Res<CanvasGuard>,
    mut canvas: ResMut<PixelCanvas>,
    mut images: ResMut<Assets<Image>>,
    mut cameras: Query<&mut RenderTarget, With<WorldCamera>>,
    mut sprites: Query<&mut Sprite, With<CanvasSprite>>,
    mut added: MessageWriter<AssetEvent<Image>>,
) {
    let wanted = guard.image_size(size.0);
    let current = images.get(&canvas.0).map(|image| image.size());
    if current.is_some_and(|current| current == wanted) {
        return;
    }
    let handle = images.add(canvas_image(wanted));
    added.write(AssetEvent::Added { id: handle.id() });
    for mut target in &mut cameras {
        *target = RenderTarget::from(handle.clone());
    }
    for mut sprite in &mut sprites {
        sprite.image = handle.clone();
        sprite.rect = guard.shown_rect(size.0);
    }
    canvas.0 = handle;
}

/// A canvas image of `size`, sampled nearest so that art pixels stay
/// square blocks when the canvas is scaled up.
fn canvas_image(size: UVec2) -> Image {
    let mut image = Image::new_target_texture(size.x, size.y, TextureFormat::Rgba8UnormSrgb, None);
    image.sampler = ImageSampler::nearest();
    image
}

/// Behind the text on the screen layer.
const CANVAS_Z: f32 = -10.0;

pub(crate) fn spawn_canvas(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    size: Res<CanvasSize>,
    guard: Res<CanvasGuard>,
    kind: Res<WorldCameraKind>,
) {
    let canvas = images.add(canvas_image(guard.image_size(size.0)));
    commands.insert_resource(PixelCanvas(canvas.clone()));

    let camera = Camera {
        order: -2,
        clear_color: ClearColorConfig::Custom(CANVAS_CLEAR),
        ..default()
    };
    let shared = (
        RenderTarget::from(canvas.clone()),
        Msaa::Off,
        RenderLayers::layer(WORLD_LAYER),
        WorldCamera,
    );
    match *kind {
        WorldCameraKind::Flat => {
            commands.spawn((Camera2d, camera, shared));
        }
        WorldCameraKind::Perspective => {
            commands.spawn((
                Camera3d::default(),
                camera,
                Projection::Perspective(perspective_projection(size.0, *guard)),
                // The surface buffer stays as drawn (spec §1.2): no tone
                // curve and no dither between the palette colours and the
                // canvas. DepthPrepass gives the outline pass a readable
                // depth buffer (step 46).
                Tonemapping::None,
                DebandDither::Disabled,
                DepthPrepass,
                shared,
            ));
        }
    }
    commands.spawn((
        Camera2d,
        Msaa::Off,
        RenderLayers::layer(SCREEN_LAYER),
        // The HUD and other panels are drawn by this camera too.
        IsDefaultUiCamera,
        ScreenCamera,
    ));
    commands.spawn((
        Sprite {
            image: canvas,
            custom_size: Some(size.0.as_vec2()),
            rect: guard.shown_rect(size.0),
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, CANVAS_Z),
        RenderLayers::layer(SCREEN_LAYER),
        CanvasSprite,
    ));
}

/// Scales and centres the canvas for the primary window. The screen camera
/// works in logical pixels, so physical sizes are divided by the window's
/// scale factor.
fn fit_to_window(
    windows: Query<&Window, With<PrimaryWindow>>,
    canvas: Res<CanvasSize>,
    mut fit: ResMut<CanvasFit>,
    mut sprites: Query<(&mut Sprite, &mut Transform), With<CanvasSprite>>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let canvas = canvas.0;
    let size = window.physical_size();
    let new_fit = fit_canvas(size, canvas);
    fit.set_if_neq(new_fit);

    let factor = window.scale_factor();
    let shown = (canvas * new_fit.scale).as_vec2() / factor;
    let at = (new_fit.centre_offset(size, canvas) / factor).extend(CANVAS_Z);
    for (mut sprite, mut transform) in &mut sprites {
        if sprite.custom_size != Some(shown) {
            sprite.custom_size = Some(shown);
        }
        if transform.translation != at {
            transform.translation = at;
        }
    }
}

/// Slides the shown canvas inside its guard by [`CanvasSubPixel`]. Runs
/// after the canvas is resized, which shows it unslid.
pub(crate) fn shift_canvas(
    size: Res<CanvasSize>,
    guard: Res<CanvasGuard>,
    shift: Res<CanvasSubPixel>,
    mut sprites: Query<&mut Sprite, With<CanvasSprite>>,
) {
    let wanted = guard.shifted_rect(size.0, shift.0);
    for mut sprite in &mut sprites {
        if sprite.rect != wanted {
            sprite.rect = wanted;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shown_canvas_slides_inside_its_guard_and_no_further() {
        let guard = CanvasGuard(2);
        let shown = UVec2::new(640, 360);
        assert_eq!(
            guard.shifted_rect(shown, Vec2::new(0.25, -0.5)),
            Some(Rect::new(2.25, 1.5, 642.25, 361.5))
        );
        assert_eq!(
            guard.shifted_rect(shown, Vec2::new(5.0, -5.0)),
            Some(Rect::new(4.0, 0.0, 644.0, 360.0))
        );
        assert_eq!(CanvasGuard(0).shifted_rect(shown, Vec2::ONE), None);
    }

    #[test]
    fn a_1080p_screen_shows_the_canvas_four_times_over_with_no_bars() {
        let fit = fit_canvas(UVec2::new(1920, 1080), CANVAS_SIZE);
        assert_eq!(
            fit,
            CanvasFit {
                scale: 4,
                offset: IVec2::ZERO
            }
        );
    }

    #[test]
    fn a_1440p_screen_fits_five_times_with_thin_bars() {
        let fit = fit_canvas(UVec2::new(2560, 1440), CANVAS_SIZE);
        assert_eq!(
            fit,
            CanvasFit {
                scale: 5,
                offset: IVec2::new(80, 45)
            }
        );
    }

    #[test]
    fn a_phone_held_upright_fits_twice_across() {
        // 360 × 780 logical pixels at a pixel ratio of 3.
        let fit = fit_canvas(UVec2::new(1080, 2340), CANVAS_SIZE);
        assert_eq!(
            fit,
            CanvasFit {
                scale: 2,
                offset: IVec2::new(60, 900)
            }
        );
    }

    #[test]
    fn a_window_smaller_than_the_canvas_shows_it_once_cropped() {
        let fit = fit_canvas(UVec2::new(400, 200), CANVAS_SIZE);
        assert_eq!(
            fit,
            CanvasFit {
                scale: 1,
                offset: IVec2::new(-40, -35)
            }
        );
    }

    #[test]
    fn uneven_bars_put_the_extra_pixel_after_the_canvas() {
        let fit = fit_canvas(UVec2::new(1921, 1083), CANVAS_SIZE);
        assert_eq!(
            fit,
            CanvasFit {
                scale: 4,
                offset: IVec2::new(0, 1)
            }
        );
    }

    #[test]
    fn window_positions_map_into_canvas_pixels() {
        let fit = fit_canvas(UVec2::new(2560, 1440), CANVAS_SIZE);
        let to_canvas = |x: f32, y: f32| fit.window_to_canvas(Vec2::new(x, y), CANVAS_SIZE);
        assert_eq!(to_canvas(80.0, 45.0), Some(Vec2::ZERO));
        assert_eq!(to_canvas(1280.0, 720.0), Some(Vec2::new(240.0, 135.0)));
        assert_eq!(to_canvas(85.0, 55.0), Some(Vec2::new(1.0, 2.0)));
        assert_eq!(to_canvas(2479.5, 1394.5), Some(Vec2::new(479.9, 269.9)));
    }

    #[test]
    fn the_bars_are_outside_the_canvas() {
        let fit = fit_canvas(UVec2::new(2560, 1440), CANVAS_SIZE);
        for (x, y) in [
            (79.0, 500.0),
            (2480.0, 500.0),
            (900.0, 44.0),
            (900.0, 1395.0),
        ] {
            assert_eq!(
                fit.window_to_canvas(Vec2::new(x, y), CANVAS_SIZE),
                None,
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn canvas_pixels_map_to_world_points_around_the_camera() {
        let canvas = UVec2::new(640, 360);
        let camera = Vec2::new(1000.0, -500.0);
        assert_eq!(
            canvas_to_world(Vec2::new(320.0, 180.0), canvas, camera, 1.0),
            camera
        );
        // Right and down on the canvas is right and down in the world.
        assert_eq!(
            canvas_to_world(Vec2::new(330.0, 200.0), canvas, camera, 1.0),
            Vec2::new(1010.0, -520.0)
        );
        assert_eq!(
            canvas_to_world(Vec2::new(330.0, 200.0), canvas, camera, 3.0),
            Vec2::new(1030.0, -560.0)
        );
    }

    #[test]
    fn the_canvas_centre_sits_on_whole_pixels() {
        let even = UVec2::new(2560, 1440);
        assert_eq!(
            fit_canvas(even, CANVAS_SIZE).centre_offset(even, CANVAS_SIZE),
            Vec2::ZERO
        );
        // One spare pixel across and three down: the canvas sits half a
        // pixel left of the window's centre and half a pixel above it.
        let odd = UVec2::new(1921, 1083);
        assert_eq!(
            fit_canvas(odd, CANVAS_SIZE).centre_offset(odd, CANVAS_SIZE),
            Vec2::new(-0.5, 0.5)
        );
    }
}

#[cfg(test)]
mod plugin_tests {
    use super::*;
    use bevy::image::ImageFilterMode;
    use bevy::window::WindowResolution;

    fn window(width: u32, height: u32, scale_factor: f32) -> Window {
        Window {
            resolution: WindowResolution::new(width, height)
                .with_scale_factor_override(scale_factor),
            ..default()
        }
    }

    fn canvas_app(primary: Window) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), PixelCanvasPlugin))
            .init_asset::<Image>();
        app.world_mut().spawn((primary, PrimaryWindow));
        app.update();
        app
    }

    fn canvas(app: &App) -> Handle<Image> {
        app.world().resource::<PixelCanvas>().0.clone()
    }

    /// Component `T` of the one entity marked `C`.
    fn one<C: Component, T: Component + Clone>(app: &mut App) -> T {
        let world = app.world_mut();
        world
            .query_filtered::<&T, With<C>>()
            .single(world)
            .expect("exactly one")
            .clone()
    }

    #[test]
    fn the_canvas_is_a_480_by_270_image_sampled_nearest() {
        let app = canvas_app(window(1280, 720, 1.0));
        let images = app.world().resource::<Assets<Image>>();
        let image = images.get(&canvas(&app)).unwrap();
        assert_eq!(image.size(), CANVAS_SIZE);
        let ImageSampler::Descriptor(sampler) = &image.sampler else {
            panic!("the canvas sets its own sampler");
        };
        assert_eq!(sampler.mag_filter, ImageFilterMode::Nearest);
        assert_eq!(sampler.min_filter, ImageFilterMode::Nearest);
    }

    #[test]
    fn the_world_camera_draws_the_world_layer_into_the_canvas() {
        let mut app = canvas_app(window(1280, 720, 1.0));
        let canvas = canvas(&app);
        let target = one::<WorldCamera, RenderTarget>(&mut app);
        assert!(matches!(target, RenderTarget::Image(image) if image.handle == canvas));
        assert_eq!(
            one::<WorldCamera, RenderLayers>(&mut app),
            RenderLayers::layer(WORLD_LAYER)
        );
        assert_eq!(one::<WorldCamera, Msaa>(&mut app), Msaa::Off);

        let target = one::<ScreenCamera, RenderTarget>(&mut app);
        assert!(matches!(target, RenderTarget::Window(_)));
        assert_eq!(
            one::<ScreenCamera, RenderLayers>(&mut app),
            RenderLayers::layer(SCREEN_LAYER)
        );
        assert_eq!(one::<ScreenCamera, Msaa>(&mut app), Msaa::Off);
        assert!(
            one::<WorldCamera, Camera>(&mut app).order
                < one::<ScreenCamera, Camera>(&mut app).order,
            "the canvas is drawn before it is shown"
        );

        assert_eq!(one::<CanvasSprite, Sprite>(&mut app).image, canvas);
        assert_eq!(
            one::<CanvasSprite, RenderLayers>(&mut app),
            RenderLayers::layer(SCREEN_LAYER)
        );
    }

    /// The canvas sprite's shown size and position, in logical pixels.
    fn shown(app: &mut App) -> (Vec2, Vec2) {
        let size = one::<CanvasSprite, Sprite>(app).custom_size.unwrap();
        let at = one::<CanvasSprite, Transform>(app).translation.truncate();
        (size, at)
    }

    fn resize(app: &mut App, width: u32, height: u32, scale_factor: f32) {
        let world = app.world_mut();
        let mut window = world
            .query_filtered::<&mut Window, With<PrimaryWindow>>()
            .single_mut(world)
            .unwrap();
        window.resolution.set_physical_resolution(width, height);
        window
            .resolution
            .set_scale_factor_override(Some(scale_factor));
        app.update();
    }

    #[test]
    fn the_canvas_is_shown_at_a_whole_scale_that_follows_the_window() {
        let mut app = canvas_app(window(1280, 720, 1.0));
        assert_eq!(app.world().resource::<CanvasFit>().scale, 2);
        assert_eq!(shown(&mut app), (Vec2::new(960.0, 540.0), Vec2::ZERO));

        // A 1440p screen at a pixel ratio of 2: five screen pixels per art
        // pixel, which is two and a half logical pixels.
        resize(&mut app, 2560, 1440, 2.0);
        assert_eq!(
            *app.world().resource::<CanvasFit>(),
            fit_canvas(UVec2::new(2560, 1440), CANVAS_SIZE)
        );
        assert_eq!(shown(&mut app), (Vec2::new(1200.0, 675.0), Vec2::ZERO));

        resize(&mut app, 1921, 1083, 1.0);
        assert_eq!(
            shown(&mut app),
            (Vec2::new(1920.0, 1080.0), Vec2::new(-0.5, 0.5))
        );
    }

    #[test]
    fn a_new_canvas_size_resizes_the_image_and_its_fit() {
        let mut app = canvas_app(window(1280, 720, 1.0));
        let first = canvas(&app);
        app.world_mut().resource_mut::<CanvasSize>().0 = UVec2::new(360, 640);
        app.update();

        // The old image stays at 480 × 270 on the GPU, so the canvas is a
        // new image. Its bytes are still there for that first upload.
        let next = canvas(&app);
        assert_ne!(first, next);
        let images = app.world().resource::<Assets<Image>>();
        let image = images.get(&next).unwrap();
        assert_eq!(image.size(), UVec2::new(360, 640));
        assert!(image.data.is_some());
        let target = one::<WorldCamera, RenderTarget>(&mut app);
        assert!(matches!(target, RenderTarget::Image(image) if image.handle == next));
        assert_eq!(one::<CanvasSprite, Sprite>(&mut app).image, next);
        // 720 / 640 rounds down to one screen pixel per art pixel.
        assert_eq!(app.world().resource::<CanvasFit>().scale, 1);
        assert_eq!(shown(&mut app).0, Vec2::new(360.0, 640.0));
    }
}
