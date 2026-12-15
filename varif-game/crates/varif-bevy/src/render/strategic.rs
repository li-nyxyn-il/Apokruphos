//! The strategic view: the map of the Neck at Tier 4, with a dot for each
//! place and a line for each road (design, "Zoom tiers mapped to strategic,
//! road and in-town scales").
//!
//! One map pixel is one world unit and one art pixel. Map pixel (x, y) is
//! world (x, −y), so the map's top-left corner is the world's origin.
//! ASSUMPTION: this scale stands until the backdrop-to-cell scale is set
//! with Xuako (the design's Yhlgrym **Verify**).

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use varif_core::layout::MapLayout;

/// The map picture: "The Umbara, roads only", built into the program so the
/// web build needs no file.
pub const MAP_PICTURE: &[u8] = include_bytes!("../../../../data/umbara_roads_only.png");

/// Where each place sits on the picture, built in for the same reason.
pub const MAP_LAYOUT: &str = include_str!("../../../../data/map_layout.ron");

/// The positions of the places, from `map_layout.ron` unless the app is
/// given another. Shared between the 2D and 3D views and the launcher.
#[derive(Resource, Clone, Debug)]
pub struct GameLayout(pub MapLayout);

impl Default for GameLayout {
    fn default() -> Self {
        Self(MapLayout::from_text(MAP_LAYOUT).expect("the built-in map layout reads"))
    }
}

/// The layout file a native build read its layout from. It is watched, so
/// a layout saved from the editor moves the places in a running game.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Resource, Clone, Debug)]
pub struct LayoutFile {
    pub path: std::path::PathBuf,
    /// When the file was last changed, as last read.
    seen: Option<std::time::SystemTime>,
}

#[cfg(not(target_arch = "wasm32"))]
impl LayoutFile {
    /// Watches `path`, as it stands now: only a later change is read.
    pub fn new(path: std::path::PathBuf) -> LayoutFile {
        let seen = changed_at(&path);
        LayoutFile { path, seen }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn changed_at(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// Reads the layout file again when it has changed. A file that does not
/// read (half written, say) is tried again next frame.
#[cfg(not(target_arch = "wasm32"))]
pub fn watch_layout_file(mut file: ResMut<LayoutFile>, mut layout: ResMut<GameLayout>) {
    let changed = changed_at(&file.path);
    if changed == file.seen {
        return;
    }
    match MapLayout::read(&file.path) {
        Ok(read) => {
            layout.0 = read;
            file.seen = changed;
        }
        Err(error) => warn!("Could not read {}: {error}", file.path.display()),
    }
}

/// The picture's size, in map pixels.
pub const MAP_SIZE: UVec2 = UVec2::new(2770, 2316);

/// The largest side of any piece of the picture sent to the GPU: WebGL2
/// guarantees only 2048, and the design asks for 1024.
pub const PIECE_SIDE: u32 = 1024;

/// How many map pixels each art pixel of the overview covers, along each
/// axis.
pub const OVERVIEW_SHRINK: u32 = 3;

/// The two zoom levels of the map. Both draw one texel per canvas pixel.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapZoom {
    /// The picture at full size.
    #[default]
    Map,
    /// The picture shrunk to a third, for the whole Neck.
    Overview,
}

impl MapZoom {
    /// World units per canvas pixel: the world camera's scale.
    pub fn scale(self) -> f32 {
        match self {
            MapZoom::Map => 1.0,
            MapZoom::Overview => OVERVIEW_SHRINK as f32,
        }
    }

    /// One level closer, or the same at the closest.
    pub fn closer(self) -> Self {
        MapZoom::Map
    }

    /// One level further out, or the same at the furthest.
    pub fn further(self) -> Self {
        MapZoom::Overview
    }
}

/// The Tier 4 canvas, in a landscape window.
pub const TIER_4_CANVAS: UVec2 = UVec2::new(640, 360);

/// The Tier 4 canvas for a window of this shape: 640 × 360, or the same
/// turned upright for a portrait window such as a phone held upright.
///
/// ASSUMPTION: turning the canvas keeps the tier's field of view on a phone
/// held upright; the design leaves phone sizing to **Verify**.
pub fn canvas_for_window(window: UVec2) -> UVec2 {
    if window.y > window.x {
        UVec2::new(TIER_4_CANVAS.y, TIER_4_CANVAS.x)
    } else {
        TIER_4_CANVAS
    }
}

/// Decodes the map picture into RGBA pixels.
pub fn decode_picture(bytes: &[u8]) -> Result<Image, String> {
    Image::from_buffer(
        bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::nearest(),
        RenderAssetUsages::RENDER_WORLD,
    )
    .map_err(|error| format!("Could not decode the map picture: {error}"))
}

/// A piece of the picture, and where its top-left corner sits on it.
pub struct Piece {
    pub origin: UVec2,
    pub image: Image,
}

/// Cuts an RGBA picture into pieces no larger than `side` on either axis,
/// row by row from the top-left. The last row and column may be smaller.
pub fn cut_into_pieces(picture: &Image, side: u32) -> Vec<Piece> {
    let size = picture.size();
    let data = picture.data.as_deref().unwrap_or_default();
    let row_bytes = (size.x * 4) as usize;
    let mut pieces = Vec::new();
    for top in (0..size.y).step_by(side as usize) {
        for left in (0..size.x).step_by(side as usize) {
            let piece = UVec2::new(side.min(size.x - left), side.min(size.y - top));
            let mut bytes = Vec::with_capacity((piece.x * piece.y * 4) as usize);
            for y in top..top + piece.y {
                let start = y as usize * row_bytes + left as usize * 4;
                bytes.extend_from_slice(&data[start..start + piece.x as usize * 4]);
            }
            pieces.push(Piece {
                origin: UVec2::new(left, top),
                image: rgba(piece, bytes),
            });
        }
    }
    pieces
}

/// The picture shrunk by `by` along each axis, taking the middle pixel of
/// each block, as the approved overview stand-in was made.
pub fn shrink_nearest(picture: &Image, by: u32) -> Image {
    let size = picture.size();
    let data = picture.data.as_deref().unwrap_or_default();
    let shrunk = size / by;
    let mut bytes = Vec::with_capacity((shrunk.x * shrunk.y * 4) as usize);
    for y in 0..shrunk.y {
        for x in 0..shrunk.x {
            let (sx, sy) = (x * by + by / 2, y * by + by / 2);
            let at = ((sy * size.x + sx) * 4) as usize;
            bytes.extend_from_slice(&data[at..at + 4]);
        }
    }
    rgba(shrunk, bytes)
}

/// The world point of a map pixel position.
pub fn map_to_world(map: Vec2) -> Vec2 {
    Vec2::new(map.x, -map.y)
}

/// The world centre of a rectangle of the picture.
pub fn rect_centre(origin: UVec2, size: UVec2) -> Vec2 {
    map_to_world(origin.as_vec2() + size.as_vec2() / 2.0)
}

/// A straight road line: its middle, length and angle in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub centre: Vec2,
    pub length: f32,
    pub angle: f32,
}

/// The line from `a` to `b`, both world points.
pub fn segment(a: Vec2, b: Vec2) -> Segment {
    let along = b - a;
    Segment {
        centre: (a + b) / 2.0,
        length: along.length(),
        angle: along.y.atan2(along.x),
    }
}

/// Where the camera goes when the scale changes from `from` to `to` so that
/// the world point `fixed` stays at the same place on the canvas.
pub fn zoom_about(camera: Vec2, fixed: Vec2, from: f32, to: f32) -> Vec2 {
    fixed + (camera - fixed) * (to / from)
}

/// The index of the spot nearest `point` within `radius`, if any. A tie
/// goes to the lower index, so the answer never depends on float order.
pub fn nearest_within(spots: &[Vec2], point: Vec2, radius: f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (index, spot) in spots.iter().enumerate() {
        let distance = spot.distance(point);
        if distance <= radius && best.is_none_or(|(_, nearest)| distance < nearest) {
            best = Some((index, distance));
        }
    }
    best.map(|(index, _)| index)
}

/// The camera kept over the map.
pub fn clamp_to_map(camera: Vec2) -> Vec2 {
    camera.clamp(
        Vec2::new(0.0, -(MAP_SIZE.y as f32)),
        Vec2::new(MAP_SIZE.x as f32, 0.0),
    )
}

/// An RGBA picture whose pixel (x, y) is `(x, y, 7, 255)`, for tests.
#[cfg(test)]
fn numbered(width: u32, height: u32) -> Image {
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            data.extend_from_slice(&[x as u8, y as u8, 7, 255]);
        }
    }
    rgba(UVec2::new(width, height), data)
}

/// An sRGB RGBA image of `size` from its bytes, row by row.
fn rgba(size: UVec2, data: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
        let data = image.data.as_ref().unwrap();
        let at = ((y * image.width() + x) * 4) as usize;
        data[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn a_picture_is_cut_into_pieces_no_larger_than_the_side() {
        let pieces = cut_into_pieces(&numbered(5, 3), 2);
        let layout: Vec<(UVec2, UVec2)> = pieces
            .iter()
            .map(|piece| (piece.origin, piece.image.size()))
            .collect();
        assert_eq!(
            layout,
            vec![
                (UVec2::new(0, 0), UVec2::new(2, 2)),
                (UVec2::new(2, 0), UVec2::new(2, 2)),
                (UVec2::new(4, 0), UVec2::new(1, 2)),
                (UVec2::new(0, 2), UVec2::new(2, 1)),
                (UVec2::new(2, 2), UVec2::new(2, 1)),
                (UVec2::new(4, 2), UVec2::new(1, 1)),
            ]
        );
    }

    #[test]
    fn each_piece_holds_the_pixels_under_it() {
        for piece in cut_into_pieces(&numbered(5, 3), 2) {
            let size = piece.image.size();
            for y in 0..size.y {
                for x in 0..size.x {
                    let (px, py) = (piece.origin.x + x, piece.origin.y + y);
                    assert_eq!(pixel(&piece.image, x, y), [px as u8, py as u8, 7, 255]);
                }
            }
            assert_eq!(
                piece.image.texture_descriptor.format,
                TextureFormat::Rgba8UnormSrgb
            );
        }
    }

    #[test]
    fn the_overview_takes_the_middle_pixel_of_each_block() {
        let shrunk = shrink_nearest(&numbered(7, 6), 3);
        assert_eq!(shrunk.size(), UVec2::new(2, 2));
        assert_eq!(pixel(&shrunk, 0, 0), [1, 1, 7, 255]);
        assert_eq!(pixel(&shrunk, 1, 0), [4, 1, 7, 255]);
        assert_eq!(pixel(&shrunk, 1, 1), [4, 4, 7, 255]);
    }

    #[test]
    fn the_real_map_cuts_into_nine_pieces_of_at_most_1024() {
        let picture = decode_picture(MAP_PICTURE).unwrap();
        assert_eq!(picture.size(), MAP_SIZE);
        assert_eq!(
            picture.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb
        );

        let pieces = cut_into_pieces(&picture, PIECE_SIDE);
        assert_eq!(pieces.len(), 9);
        assert!(pieces
            .iter()
            .all(|piece| piece.image.width() <= 1024 && piece.image.height() <= 1024));
        let corner = pieces.last().unwrap();
        assert_eq!(corner.origin, UVec2::new(2048, 2048));
        assert_eq!(corner.image.size(), UVec2::new(722, 268));

        let overview = shrink_nearest(&picture, OVERVIEW_SHRINK);
        assert_eq!(overview.size(), UVec2::new(923, 772));
    }

    #[test]
    fn map_pixels_are_world_points_with_y_turned_up() {
        assert_eq!(
            map_to_world(Vec2::new(1226.0, 1161.0)),
            Vec2::new(1226.0, -1161.0)
        );
        assert_eq!(
            rect_centre(UVec2::new(2048, 0), UVec2::new(722, 1024)),
            Vec2::new(2409.0, -512.0)
        );
    }

    #[test]
    fn a_road_line_runs_between_its_ends() {
        let line = segment(Vec2::new(0.0, 0.0), Vec2::new(30.0, -40.0));
        assert_eq!(line.centre, Vec2::new(15.0, -20.0));
        assert_eq!(line.length, 50.0);
        assert!((line.angle - (-40.0f32).atan2(30.0)).abs() < 1e-6);
    }

    #[test]
    fn zoom_levels_step_between_full_size_and_a_third() {
        assert_eq!(MapZoom::Map.scale(), 1.0);
        assert_eq!(MapZoom::Overview.scale(), 3.0);
        assert_eq!(MapZoom::Map.further(), MapZoom::Overview);
        assert_eq!(MapZoom::Overview.further(), MapZoom::Overview);
        assert_eq!(MapZoom::Overview.closer(), MapZoom::Map);
        assert_eq!(MapZoom::Map.closer(), MapZoom::Map);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer_still() {
        let camera = Vec2::new(100.0, -100.0);
        let fixed = Vec2::new(130.0, -90.0);
        let after = zoom_about(camera, fixed, 1.0, 3.0);
        // The point was 30 and 10 canvas pixels from the centre at scale 1;
        // at scale 3 those are 90 and 30 world units.
        assert_eq!(after, Vec2::new(40.0, -120.0));
        assert_eq!(zoom_about(after, fixed, 3.0, 1.0), camera);
    }

    #[test]
    fn a_tap_picks_the_nearest_spot_within_reach() {
        let spots = [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(20.0, 0.0),
        ];
        assert_eq!(nearest_within(&spots, Vec2::new(8.0, 1.0), 5.0), Some(1));
        assert_eq!(nearest_within(&spots, Vec2::new(5.0, 0.0), 5.0), Some(0));
        assert_eq!(nearest_within(&spots, Vec2::new(10.0, 6.0), 5.0), None);
        assert_eq!(nearest_within(&[], Vec2::ZERO, 5.0), None);
    }

    #[test]
    fn the_camera_stays_over_the_map() {
        assert_eq!(clamp_to_map(Vec2::new(-5.0, 10.0)), Vec2::new(0.0, 0.0));
        assert_eq!(
            clamp_to_map(Vec2::new(3000.0, -2500.0)),
            Vec2::new(2770.0, -2316.0)
        );
        assert_eq!(clamp_to_map(Vec2::new(5.0, -6.0)), Vec2::new(5.0, -6.0));
    }

    #[test]
    fn a_portrait_window_turns_the_canvas_upright() {
        assert_eq!(
            canvas_for_window(UVec2::new(1920, 1080)),
            UVec2::new(640, 360)
        );
        assert_eq!(
            canvas_for_window(UVec2::new(1080, 2340)),
            UVec2::new(360, 640)
        );
        assert_eq!(
            canvas_for_window(UVec2::new(800, 800)),
            UVec2::new(640, 360)
        );
    }
}
