//! The game's mouse cursor: a quill, in place of the system's arrow, over
//! the whole window and in both views.
//!
//! It is given to the system as a cursor image rather than drawn by the
//! game, so it moves with the mouse however slow a frame is, and sits over
//! everything, the dev menu included. The 3D view hides it while the mouse
//! turns the camera (`view3d::look`). The editor keeps the system's cursor.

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

/// Gives the game's window its quill.
pub struct CursorPlugin;

impl Plugin for CursorPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, set_quill);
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

/// The quill as an image, `scale` pixels to each of its own, in the
/// palette's core colours.
pub fn quill_image(palette: &Palette, scale: u32) -> Image {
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
    for row in QUILL {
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

/// Sets the quill on the game's window, and again when the window has grown
/// or shrunk enough to change its size.
fn set_quill(
    mut commands: Commands,
    windows: Query<(Entity, &Window), With<PrimaryWindow>>,
    images: Option<ResMut<Assets<Image>>>,
    mut shown: Local<Option<(Entity, u32)>>,
) {
    let (Ok((entity, window)), Some(mut images)) = (windows.single(), images) else {
        return;
    };
    let scale = quill_scale(window);
    if *shown == Some((entity, scale)) {
        return;
    }
    *shown = Some((entity, scale));
    let quill = CustomCursorImage {
        handle: images.add(quill_image(&Palette::bundled(), scale)),
        hotspot: hotspot(scale),
        ..default()
    };
    commands
        .entity(entity)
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
            let image = quill_image(&palette, scale);
            assert!(image.width().max(image.height()) <= 128);
            let (x, y) = hotspot(scale);
            let at = (u32::from(y) * image.width() + u32::from(x)) as usize * 4;
            let data = image.data.expect("the quill has pixels");
            assert_eq!(data[at + 3], 255, "clear hot spot at scale {scale}");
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
}
