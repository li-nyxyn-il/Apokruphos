//! How much a picture shimmers (Pixel Vista spec §11.1).
//!
//! Every frame is compared with the ones before it, pixel by pixel, by
//! distance in OKLab. Pixels that move by themselves (water, creatures and
//! the party) are left out by their surface ID.
//!
//! - **Changed:** the colour is not the last frame's.
//! - **Flicker:** the colour changed and is back within three frames.
//! - **Unexplained:** the colour is not the one that spot in the world had in
//!   the last frame, found again through the depth and the two cameras. Spots
//!   that were hidden or out of the picture are not counted.
//! - **Sparkles:** flickers that were a lone bright pixel.

use std::ops::Range;
use std::sync::LazyLock;

use bevy::math::{DMat4, DVec3, DVec4, UVec2};

use super::super::surface::{SURFACE_ID_BUILDING_BASE, SURFACE_ID_OBJECT_BASE, SURFACE_ID_WATER};

/// How far apart in OKLab two colours count as different. PLACEHOLDER.
pub const DIFFERENT: f32 = 0.02;

/// How much lighter than what is round it a sparkle is, in OKLab lightness.
/// PLACEHOLDER.
pub const SPARKLE: f32 = 0.1;

/// How much nearer than a spot, as a share of its distance, what the last
/// frame drew there must be to have hidden it. PLACEHOLDER.
pub const HIDDEN_BY: f64 = 0.02;

/// How many frames back a flicker is looked for.
pub const BACK: usize = 3;

/// One frame of the canvas, guard band and all.
#[derive(Clone, Debug)]
pub struct Picture {
    pub size: UVec2,
    /// The guard band round the shown part.
    pub guard: u32,
    pub rgb: Vec<[u8; 3]>,
    /// The colours in OKLab.
    lab: Vec<[f32; 3]>,
    pub ids: Vec<u16>,
    /// Reverse-Z depths; 0 is the sky.
    depth: Vec<f32>,
    /// The camera, from the world to the clip volume.
    clip_from_world: DMat4,
}

impl Picture {
    pub fn new(
        (size, guard): (UVec2, u32),
        rgb: Vec<[u8; 3]>,
        ids: Vec<u16>,
        depth: Vec<f32>,
        clip_from_world: DMat4,
    ) -> Picture {
        Picture {
            size,
            guard,
            lab: rgb.iter().map(|&rgb| oklab(rgb)).collect(),
            rgb,
            ids,
            depth,
            clip_from_world,
        }
    }

    /// A picture of how often each pixel flickered: black never, white for 32
    /// times or more.
    pub fn heated(&self, heat: &[u8]) -> Picture {
        Picture {
            rgb: heat
                .iter()
                .map(|&n| [n.min(31) * 8 + n.min(7); 3])
                .collect(),
            ..self.clone()
        }
    }

    fn shown(&self) -> (Range<u32>, Range<u32>) {
        (
            self.guard..self.size.x - self.guard,
            self.guard..self.size.y - self.guard,
        )
    }

    /// The shown pixels, by their place in the picture.
    pub fn shown_pixels(&self) -> impl Iterator<Item = usize> {
        let (across, down) = self.shown();
        let width = self.size.x;
        down.flat_map(move |y| across.clone().map(move |x| (y * width + x) as usize))
    }

    /// Whether what is drawn at `i` keeps still by itself.
    fn is_still(&self, i: usize) -> bool {
        let id = self.ids[i];
        id != SURFACE_ID_WATER && !(SURFACE_ID_OBJECT_BASE..SURFACE_ID_BUILDING_BASE).contains(&id)
    }

    /// The share of the shown surfaces whose colour `is_known`, for the
    /// albedo view, in percent.
    pub fn known_colours(&self, is_known: impl Fn([u8; 3]) -> bool) -> f64 {
        let (mut surfaces, mut known) = (0, 0);
        for i in self.shown_pixels().filter(|&i| self.ids[i] != 0) {
            surfaces += 1;
            known += usize::from(is_known(self.rgb[i]));
        }
        percent(known, surfaces)
    }
}

/// `part` of `whole` in percent; none of nothing.
fn percent(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        0.0
    } else {
        100.0 * part as f64 / whole as f64
    }
}

/// One frame's shimmer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shimmer {
    /// Percentages of the pixels compared.
    pub changed: f64,
    pub flicker: f64,
    pub unexplained: f64,
    /// How many.
    pub sparkles: usize,
}

/// The shimmer of `now` after the frames `before` it, oldest first: up to
/// [`BACK`] of them. `None` with none.
///
/// `flickered` is told each pixel that did.
pub fn shimmer(
    before: &[&Picture],
    now: &Picture,
    mut flickered: impl FnMut(usize),
) -> Option<Shimmer> {
    let last = *before.last()?;
    let same = |a: &Picture, b: &Picture, i: usize| !differ(a.lab[i], b.lab[i]);
    let reprojection = last.clip_from_world * now.clip_from_world.inverse();
    let (mut compared, mut changed, mut flicker, mut sparkles) = (0, 0, 0, 0);
    let (mut found, mut unexplained) = (0, 0);
    for i in now.shown_pixels().filter(|&i| now.is_still(i)) {
        if let Some(explained) = explained(last, now, &reprojection, i) {
            found += 1;
            unexplained += usize::from(!explained);
        }
        if !before.iter().all(|picture| picture.is_still(i)) {
            continue;
        }
        compared += 1;
        if same(last, now, i) {
            continue;
        }
        changed += 1;
        // Back to a colour from before the last frame, when all since then
        // were other colours.
        let back = before[..before.len() - 1]
            .iter()
            .rposition(|earlier| same(earlier, now, i));
        let Some(back) = back else {
            continue;
        };
        flicker += 1;
        flickered(i);
        let was_bright = before[back + 1..]
            .iter()
            .any(|between| is_lone_bright(between, i) && between.lab[i][0] > now.lab[i][0]);
        sparkles += usize::from(was_bright);
    }
    Some(Shimmer {
        changed: percent(changed, compared),
        flicker: percent(flicker, compared),
        unexplained: percent(unexplained, found),
        sparkles,
    })
}

/// Whether the colour of pixel `i` of `now` is one that its spot in the world
/// had in `last`: any of the four pixels the spot falls between. `None` when
/// the spot was not in that picture, or was hidden, or was something that
/// moves.
fn explained(last: &Picture, now: &Picture, reprojection: &DMat4, i: usize) -> Option<bool> {
    let (width, height) = (now.size.x as usize, now.size.y as usize);
    let size = DVec3::new(width as f64, height as f64, 1.0);
    let (x, y) = ((i % width) as f64 + 0.5, (i / width) as f64 + 0.5);
    let clip = DVec4::new(
        2.0 * x / size.x - 1.0,
        1.0 - 2.0 * y / size.y,
        f64::from(now.depth[i]),
        1.0,
    );
    let was = *reprojection * clip;
    if was.w <= 0.0 {
        return None;
    }
    let was = was.truncate() / was.w;
    // The top left of the four pixels whose middles are round it.
    let left = ((was.x + 1.0) / 2.0 * size.x - 0.5).floor();
    let top = ((1.0 - was.y) / 2.0 * size.y - 0.5).floor();
    if left < 0.0 || top < 0.0 || left + 1.0 >= size.x || top + 1.0 >= size.y {
        return None;
    }
    let corner = top as usize * width + left as usize;
    let mut seen = false;
    for j in [corner, corner + 1, corner + width, corner + width + 1] {
        if !last.is_still(j) {
            return None;
        }
        if !differ(last.lab[j], now.lab[i]) {
            return Some(true);
        }
        // A depth is one over the distance.
        seen |= f64::from(last.depth[j]) <= was.z * (1.0 + HIDDEN_BY);
    }
    seen.then_some(false)
}

/// Whether pixel `i` is lighter by [`SPARKLE`] than each of the four next to
/// it.
fn is_lone_bright(picture: &Picture, i: usize) -> bool {
    let width = picture.size.x as usize;
    let light = picture.lab[i][0];
    [
        i.checked_sub(1),
        Some(i + 1),
        i.checked_sub(width),
        Some(i + width),
    ]
    .into_iter()
    .flatten()
    .filter_map(|j| picture.lab.get(j))
    .all(|lab| light > lab[0] + SPARKLE)
}

fn differ(a: [f32; 3], b: [f32; 3]) -> bool {
    let square: f32 = a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum();
    square > DIFFERENT * DIFFERENT
}

/// An sRGB colour in OKLab: [`crate::render::palette::oklab`] in single
/// precision, for a whole picture every frame.
pub(super) fn oklab(rgb: [u8; 3]) -> [f32; 3] {
    static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
        std::array::from_fn(|value| {
            let c = value as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let [r, g, b] = rgb.map(|value| LINEAR[usize::from(value)]);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}
