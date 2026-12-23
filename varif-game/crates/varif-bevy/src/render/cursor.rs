//! The game's mouse cursor: a quill, in place of the system's arrow, over
//! the whole window and in both views.
//!
//! It is given to the system as a cursor image rather than drawn by the
//! game, so it moves with the mouse however slow a frame is, and sits over
//! everything, the dev menu included. The 3D view hides it while the mouse
//! turns the camera (`view3d::look`). The editor keeps the system's cursor.
//!
//! A left click presses the quill down on its nib: the point stays where it
//! is, and the feather sinks towards it and rises again on release.

use bevy::input::mouse::MouseButtonInput;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::{CursorIcon, CustomCursor, CustomCursorImage, PrimaryWindow};

use super::camera::fit_canvas;
use super::palette::{Palette, SwatchMode};

/// The quill, one character per pixel. The colours are in [`ink`].
pub const QUILL: [&str; 19] = [
    "..............##",
    "............##o#",
    "..........##oo=#",
    ".........#ooos=#",
    ".......##ooos=#.",
    "......#oooos==#.",
    "......#ooos==#..",
    "......#oos===#..",
    ".....#ooos=##...",
    "....#ooos==#....",
    "....#oos=##.....",
    "....#os==##.....",
    "....#s###.......",
    "...#s#..........",
    "..#s#...........",
    ".#g#............",
    "#gg#............",
    "#g#.............",
    "##..............",
];

/// The point of the nib, bottom left: the pixel that points.
pub const NIB: (u16, u16) = (0, QUILL.len() as u16 - 1);

/// The quill grows a whole step each time the window has room for this
/// many more pixels, so it takes up about as much of any screen: 3 times
/// over at 1080p, the 3D view's own pixel size there.
const SIZED_FOR: UVec2 = UVec2::new(640, 360);

/// Browsers ignore a cursor image over 128 pixels either way.
const LARGEST_SCALE: u32 = 128 / QUILL.len() as u32;

/// The bare shaft's rows, from the top. A press takes them out one by one,
/// and the feather over them comes a pixel down and to the left for each.
const SHAFT: std::ops::Range<usize> = 13..15;

/// How many pixels a full press sinks the feather.
const PRESSED: usize = SHAFT.end - SHAFT.start;

/// Seconds for each pixel of the press, down or up.
const PRESS_STEP: f32 = 0.035;

/// Gives the game's window its quill.
pub struct CursorPlugin;

impl Plugin for CursorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<QuillPress>()
            .add_message::<MouseButtonInput>()
            // Before the dev menu takes the clicks that land on it.
            .add_systems(
                First,
                press_quill.after(bevy::ecs::message::MessageUpdateSystems),
            )
            .add_systems(Update, set_quill);
    }
}

/// The colour a character of [`QUILL`] asks for, or `None` for clear.
fn ink(pixel: char) -> Option<[u8; 3]> {
    match pixel {
        '#' => Some([0x07, 0x08, 0x0E]), // Void Ink, the outline
        'o' => Some([0xEB, 0xEA, 0xDC]), // Ivory, the lit side of the vane
        '=' => Some([0xA7, 0xA3, 0x91]), // Warm Silver, its shaded side
        's' => Some([0x64, 0x43, 0x29]), // Antique Bronze, the shaft
        'g' => Some([0xD6, 0xAA, 0x5C]), // Star Gold, the nib
        _ => None,
    }
}

/// How far down the quill is pressed.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
struct QuillPress {
    /// Pixels the feather has sunk, up to [`PRESSED`].
    depth: usize,
    /// The left button is down.
    held: bool,
    /// On the way down. A quick click still goes all the way.
    sinking: bool,
    /// Seconds since the last step.
    since: f32,
}

impl QuillPress {
    /// Moves the press on by `seconds`, at most one step a call, so that
    /// a slow frame does not skip it.
    fn step(&mut self, seconds: f32) {
        let goal = if self.held || self.sinking {
            PRESSED
        } else {
            0
        };
        if self.depth == goal {
            self.sinking = false;
            self.since = 0.0;
            return;
        }
        self.since += seconds;
        if self.since >= PRESS_STEP {
            self.since = 0.0;
            if self.depth < goal {
                self.depth += 1;
            } else {
                self.depth -= 1;
            }
        }
    }
}

/// Follows the left button.
fn press_quill(
    time: Res<Time<Real>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut clicks: MessageReader<MouseButtonInput>,
    mut press: ResMut<QuillPress>,
) {
    let mut next = *press;
    for click in clicks.read() {
        if click.button == MouseButton::Left {
            next.held = click.state.is_pressed();
            next.sinking |= next.held;
        }
    }
    // A release outside the window may never arrive.
    if windows.single().is_ok_and(|window| !window.focused) {
        next.held = false;
    }
    next.step(time.delta_secs());
    press.set_if_neq(next);
}

/// The quill's rows with the feather sunk by `depth` pixels.
fn pressed_quill(depth: usize) -> Vec<String> {
    let width = QUILL[0].len();
    let clear = ".".repeat(width);
    let sunk = QUILL[..SHAFT.end - depth]
        .iter()
        .map(|row| format!("{}{}", &row[depth..], &clear[..depth]));
    std::iter::repeat_n(clear.clone(), depth)
        .chain(sunk)
        .chain(QUILL[SHAFT.end..].iter().map(|row| row.to_string()))
        .collect()
}

/// The quill as an image, `scale` pixels to each of its own, in the
/// palette's core colours, with the feather sunk by `depth` of its pixels.
pub fn quill_image(palette: &Palette, scale: u32, depth: usize) -> Image {
    let colour = |pixel| match ink(pixel) {
        Some(rgb) => {
            let index = usize::from(palette.nearest(rgb, &[SwatchMode::Core]));
            let [red, green, blue] = palette.swatches[index].rgb;
            [red, green, blue, 255]
        }
        None => [0; 4],
    };
    let times = scale as usize;
    let mut data = Vec::new();
    for row in pressed_quill(depth) {
        let row: Vec<u8> = row
            .chars()
            .flat_map(|pixel| colour(pixel).repeat(times))
            .collect();
        data.extend(row.repeat(times));
    }
    Image::new(
        Extent3d {
            width: QUILL[0].len() as u32 * scale,
            height: QUILL.len() as u32 * scale,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        Default::default(),
    )
}

/// The pixel of the image that points, at `scale`: the outer corner of the
/// nib's point.
fn hotspot(scale: u32) -> (u16, u16) {
    let scale = scale as u16;
    (NIB.0 * scale, (NIB.1 + 1) * scale - 1)
}

/// How many times over the quill is drawn in this window.
fn quill_scale(window: &Window) -> u32 {
    // A browser and macOS measure a cursor image in logical pixels, and
    // enlarge it themselves on a dense screen.
    let size = if cfg!(any(target_arch = "wasm32", target_os = "macos")) {
        window.size().as_uvec2()
    } else {
        window.physical_size()
    };
    fit_canvas(size, SIZED_FOR).scale.min(LARGEST_SCALE)
}

/// The quill's images for one window, at every depth of a press. They are
/// kept, so the system makes each cursor once.
struct Quills {
    window: Entity,
    scale: u32,
    images: Vec<Handle<Image>>,
}

/// Sets the quill on the game's window: again at each step of a press, and
/// when the window has grown or shrunk enough to change its size.
fn set_quill(
    mut commands: Commands,
    windows: Query<(Entity, &Window), With<PrimaryWindow>>,
    images: Option<ResMut<Assets<Image>>>,
    press: Res<QuillPress>,
    mut quills: Local<Option<Quills>>,
    mut shown: Local<usize>,
) {
    let (Ok((window, size)), Some(mut images)) = (windows.single(), images) else {
        return;
    };
    let scale = quill_scale(size);
    let ready = quills
        .as_ref()
        .is_some_and(|quills| quills.window == window && quills.scale == scale);
    if ready && *shown == press.depth {
        return;
    }
    if !ready {
        let palette = Palette::bundled();
        *quills = Some(Quills {
            window,
            scale,
            images: (0..=PRESSED)
                .map(|depth| images.add(quill_image(&palette, scale, depth)))
                .collect(),
        });
    }
    let Some(quills) = quills.as_ref() else {
        return;
    };
    *shown = press.depth;
    let quill = CustomCursorImage {
        handle: quills.images[press.depth].clone(),
        hotspot: hotspot(scale),
        ..default()
    };
    commands
        .entity(window)
        .insert(CursorIcon::Custom(CustomCursor::Image(quill)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::window::WindowResolution;

    /// Every colour the quill asks for is in the locked palette, and the
    /// pixel that points is part of the nib at every size.
    #[test]
    fn the_quill_is_in_palette_colours_and_points_with_its_nib() {
        let palette = Palette::bundled();
        for row in QUILL {
            assert_eq!(row.len(), QUILL[0].len());
            for pixel in row.chars().filter(|&pixel| pixel != '.') {
                let rgb = ink(pixel).expect("a known character");
                assert!(palette.swatches.iter().any(|swatch| swatch.rgb == rgb));
            }
        }
        for scale in 1..=LARGEST_SCALE {
            for depth in 0..=PRESSED {
                let image = quill_image(&palette, scale, depth);
                assert!(image.width().max(image.height()) <= 128);
                let (x, y) = hotspot(scale);
                let at = (u32::from(y) * image.width() + u32::from(x)) as usize * 4;
                let data = image.data.expect("the quill has pixels");
                assert_eq!(data[at + 3], 255, "clear hot spot at scale {scale}");
            }
        }
    }

    /// The window gets the quill, and a new size of it on a larger screen.
    #[test]
    fn the_window_shows_the_quill_at_a_size_to_match() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), CursorPlugin))
            .init_asset::<Image>();
        let window = app
            .world_mut()
            .spawn((
                Window {
                    resolution: WindowResolution::new(1920, 1080),
                    ..default()
                },
                PrimaryWindow,
            ))
            .id();
        let width = |app: &mut App| {
            app.update();
            let Some(CursorIcon::Custom(CustomCursor::Image(quill))) =
                app.world().get::<CursorIcon>(window)
            else {
                panic!("the window has no quill");
            };
            let images = app.world().resource::<Assets<Image>>();
            images.get(&quill.handle).expect("its image").width()
        };
        assert_eq!(width(&mut app), 16 * 3);
        app.world_mut()
            .get_mut::<Window>(window)
            .unwrap()
            .resolution
            .set_physical_resolution(3840, 2160);
        assert_eq!(width(&mut app), 16 * 6);
    }

    /// A press sinks the feather and leaves the nib where it points.
    #[test]
    fn a_press_moves_the_feather_and_not_the_nib() {
        assert_eq!(pressed_quill(0), QUILL);
        for depth in 1..=PRESSED {
            let quill = pressed_quill(depth);
            assert_eq!(quill.len(), QUILL.len());
            assert!(quill.iter().all(|row| row.len() == QUILL[0].len()));
            assert_eq!(quill[SHAFT.end..], QUILL[SHAFT.end..]);
            // Nothing is cut off the feather on the left.
            let lost = QUILL[..SHAFT.end - depth]
                .iter()
                .any(|row| row[..depth].contains(|pixel| pixel != '.'));
            assert!(!lost, "depth {depth}");
        }
    }

    /// The quill goes down one step at a time, stays while the button is
    /// held, and comes back; a click quicker than a frame still shows.
    #[test]
    fn the_quill_goes_down_with_the_button_and_up_after_it() {
        let depths = |press: &mut QuillPress, steps: usize| -> Vec<usize> {
            (0..steps)
                .map(|_| {
                    press.step(PRESS_STEP);
                    press.depth
                })
                .collect()
        };
        let mut press = QuillPress {
            held: true,
            sinking: true,
            ..default()
        };
        assert_eq!(depths(&mut press, 4), [1, 2, 2, 2]);
        press.held = false;
        assert_eq!(depths(&mut press, 3), [1, 0, 0]);
        // Down and up again before the first step.
        press.sinking = true;
        assert_eq!(depths(&mut press, 6), [1, 2, 2, 1, 0, 0]);
    }
}
