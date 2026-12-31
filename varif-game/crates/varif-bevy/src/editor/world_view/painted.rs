//! The painted map, laid over the ground so that its rivers and roads can be
//! traced.

use std::sync::OnceLock;

use bevy::prelude::Color;
use varif_core::{WorldCell, CELLS_PER_MAP_CELL};

use crate::render::strategic::{decode_picture, MAP_PICTURE};

struct Picture {
    wide: i32,
    tall: i32,
    rgba: Vec<u8>,
}

/// The picture, read the first time it is asked for. That takes a moment, so
/// ask from a tile's task and not from a frame.
fn picture() -> Option<&'static Picture> {
    static PICTURE: OnceLock<Option<Picture>> = OnceLock::new();
    let read = || {
        let image = decode_picture(MAP_PICTURE).ok()?;
        let size = image.size();
        Some(Picture {
            wide: size.x as i32,
            tall: size.y as i32,
            rgba: image.data?,
        })
    };
    PICTURE.get_or_init(read).as_ref()
}

/// The map's colour at a cell, for a point of ground every `spacing` cells:
/// blended between its pixels close to, and the mean of all it stands for
/// from afar.
pub fn painted(cell: WorldCell, spacing: i32) -> Option<[f32; 3]> {
    let picture = picture()?;
    let pixel = CELLS_PER_MAP_CELL;
    let inside = |c: WorldCell| {
        c.x >= 0 && c.y >= 0 && c.x / pixel < picture.wide && c.y / pixel < picture.tall
    };
    if !inside(cell) {
        return None;
    }
    let at = |x: i32, y: i32| {
        let (x, y) = (x.clamp(0, picture.wide - 1), y.clamp(0, picture.tall - 1));
        let at = ((y * picture.wide + x) * 4) as usize;
        let colour = Color::srgb_u8(picture.rgba[at], picture.rgba[at + 1], picture.rgba[at + 2]);
        let linear = colour.to_linear();
        [linear.red, linear.green, linear.blue]
    };
    let mut sum = [0.0; 3];
    let mut add = |colour: [f32; 3], share: f32| {
        for (sum, c) in sum.iter_mut().zip(colour) {
            *sum += c * share;
        }
    };
    let many = spacing / pixel;
    if many > 1 {
        let corner = (cell.x / pixel - many / 2, cell.y / pixel - many / 2);
        for n in 0..many * many {
            let colour = at(corner.0 + n % many, corner.1 + n / many);
            add(colour, 1.0 / (many * many) as f32);
        }
    } else {
        // From pixel middle to pixel middle.
        let (x, y) = (cell.x - pixel / 2, cell.y - pixel / 2);
        let (left, top) = (x.div_euclid(pixel), y.div_euclid(pixel));
        let part = |v: i32| v.rem_euclid(pixel) as f32 / pixel as f32;
        let (east, south) = (part(x), part(y));
        add(at(left, top), (1.0 - east) * (1.0 - south));
        add(at(left + 1, top), east * (1.0 - south));
        add(at(left, top + 1), (1.0 - east) * south);
        add(at(left + 1, top + 1), east * south);
    }
    Some(sum)
}
