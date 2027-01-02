//! Which ground a triangle is drawn in. It holds two, and how much of the
//! second shows at each corner; the surface shader picks one of them for each
//! texel of the world ([`super::super::surface::pack_ground`]). So a beach runs
//! into grass, one biome into the next, and grass into the rock of a slope,
//! with no edge along the triangles.

use varif_core::{WaterKind, PTORMYK_LAKE, PTORMYK_VALLEY};

use super::shore::Shore;
use super::{hex_rgb, TerrainColours};
use crate::render::palette::{Palette, SwatchMode};
use crate::render::view3d::surface::{
    SURFACE_FLAG_GROUND_NOISE, SURFACE_FLAG_STRATA, SURFACE_FLAG_TINT, SURFACE_FLAG_TINT_UNDER,
};
use crate::render::view3d::terrain_textures::TerrainTextureLookup;
use crate::wading::bundled_transitions;

/// Ground this steep or less, as the up part of its normal, is all ground, and
/// this steep or more all rock: about 26 and 46 degrees. Between, the rock
/// breaks through it (art spec, section 1).
pub(crate) const GROUND_NORMAL_Y: f32 = 0.90;
pub(crate) const ROCK_NORMAL_Y: f32 = 0.70;

/// One ground: its palette colour, its 1-based texture layer (0 for none), and
/// whether the texture is turned to the colour and keeps only its own light
/// and dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Paint {
    pub colour: u8,
    pub layer: u8,
    pub tint: bool,
}

/// What a piece of ground with `N` corners is drawn in: a ground, and another
/// that takes its place by `share`, from 0 to 1 at each corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grounds<const N: usize> {
    pub over: Paint,
    pub under: Option<Paint>,
    pub share: [f32; N],
    /// The surface flags, [`Grounds::tints`] among them.
    pub flags: u8,
}

impl<const N: usize> Grounds<N> {
    /// One ground all over.
    pub fn plain(paint: Paint, flags: u8) -> Self {
        Grounds {
            over: paint,
            under: None,
            share: [0.0; N],
            flags: flags | Self::tints(paint, None),
        }
    }

    /// `over` running into `under`.
    pub fn mixed(over: Paint, under: Paint, share: [f32; N], flags: u8) -> Self {
        // What is all one ground is drawn as one.
        if over == under || share.iter().all(|share| *share <= 0.0) {
            return Self::plain(over, flags);
        }
        if share.iter().all(|share| *share >= 1.0) {
            return Self::plain(under, flags);
        }
        Grounds {
            over,
            under: Some(under),
            share,
            flags: flags | Self::tints(over, Some(under)),
        }
    }

    fn tints(over: Paint, under: Option<Paint>) -> u8 {
        let flag = |paint: Paint, flag: u8| if paint.tint { flag } else { 0 };
        flag(over, SURFACE_FLAG_TINT)
            | under.map_or(0, |under| flag(under, SURFACE_FLAG_TINT_UNDER))
    }
}

/// The grounds round one kind of water, in the order of [`WaterKind::ALL`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShorePaints {
    /// By the water, and its bed.
    pub wet: Paint,
    pub dry: Paint,
}

/// The colours of [`TerrainColours`] that `transitions.ron` names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transitional {
    /// Each biome's rock and the accent of its strata, by its place in the
    /// biome table, and then those of ground with no biome.
    pub rocks: Vec<[Paint; 2]>,
    pub shores: [ShorePaints; 3],
    /// Shallow and deep water of each kind, and of Ptormyk's lakes.
    pub waters: [[u8; 2]; 4],
    /// Ptormyk valley's place in the biome table.
    ptormyk: Option<usize>,
}

impl Transitional {
    pub fn new(
        palette: &Palette,
        table: &varif_core::BiomeTable,
        mapping: &varif_core::TerrainTextures,
        textures: &TerrainTextureLookup,
        unpainted: u8,
    ) -> Transitional {
        let read = bundled_transitions();
        let all = [SwatchMode::Core, SwatchMode::Day, SwatchMode::Night];
        let swatch = |colour: &String| palette.nearest(hex_rgb(colour), &all);
        let layer = |slug: &String| mapping.layer_of(slug).map_or(0, |layer| layer as u8 + 1);
        let rock = |biome: Option<usize>, colour: u8| Paint {
            colour,
            layer: textures.rock(biome),
            tint: true,
        };
        let band = |band: &varif_core::transitions::ShoreBand| Paint {
            colour: swatch(&band.colour),
            layer: layer(&band.texture),
            tint: true,
        };
        let water = |key: &str| {
            let (shallow, deep) = &read.water_colours[key];
            [swatch(shallow), swatch(deep)]
        };
        let [river, lake, sea] = WaterKind::ALL.map(|kind| water(kind.key()));
        Transitional {
            rocks: (table.biomes.iter().enumerate())
                .map(|(i, biome)| match read.rocks.get(&biome.key) {
                    Some((base, accent)) => [base, accent].map(|c| rock(Some(i), swatch(c))),
                    None => [rock(Some(i), unpainted); 2],
                })
                .chain([[rock(None, unpainted); 2]])
                .collect(),
            shores: WaterKind::ALL.map(|kind| {
                let shore = &read.water_bands[kind.key()];
                ShorePaints {
                    wet: band(&shore.wet),
                    dry: band(&shore.dry),
                }
            }),
            waters: [river, lake, sea, water(PTORMYK_LAKE)],
            ptormyk: table.find(PTORMYK_VALLEY),
        }
    }
}

/// A step from 0 to 1, smooth at both ends.
fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of a piece of ground is rock, by the up part of its normal.
pub(crate) fn rock_share(normal_y: f32) -> f32 {
    ((GROUND_NORMAL_Y - normal_y) / (GROUND_NORMAL_Y - ROCK_NORMAL_Y)).clamp(0.0, 1.0)
}

/// How much of a shore is wet ground, and how much the biome's own. The rest
/// is the dry shore.
fn bands(shore: Shore) -> (f32, f32) {
    let read = &bundled_transitions().water_bands[shore.kind.key()];
    let used = |reach: varif_core::Reach| reach.used(shore.out, shore.up);
    let wet = 1.0 - smoothstep(0.6, 1.3, used(read.wet.reach()));
    let (dry, fade) = (used(read.dry.reach()), used(read.fade));
    let own = if dry <= 1.0 {
        0.0
    } else if fade >= 1.0 {
        1.0
    } else {
        (dry - 1.0) / ((dry - 1.0) + (1.0 - fade))
    };
    (wet, own)
}

/// A piece of open ground with `N` corners: what it is, and what each corner
/// is like.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece<const N: usize> {
    pub biome: Option<usize>,
    pub overlay: Option<usize>,
    /// The two biomes that mix there, and the second's part
    /// ([`super::shore::Borders::mix`]).
    pub border: Option<([usize; 2], [f32; N])>,
    pub shores: [Option<Shore>; N],
    pub normals_y: [f32; N],
}

impl TerrainColours {
    fn own(&self, biome: Option<usize>, overlay: Option<usize>) -> Paint {
        Paint {
            colour: self.ground(biome, overlay),
            layer: self.textures.ground(biome, overlay),
            tint: false,
        }
    }

    /// The rock of a biome and the accent of its strata.
    pub(crate) fn rock_of(&self, biome: Option<usize>) -> [Paint; 2] {
        let rocks = &self.transitional.rocks;
        let none = rocks.len() - 1;
        rocks[biome.unwrap_or(none).min(none)]
    }

    /// A face of bare rock.
    pub(crate) fn strata<const N: usize>(&self, biome: Option<usize>) -> Grounds<N> {
        let [base, accent] = self.rock_of(biome);
        // How much of it is accent goes by the height alone, in the shader.
        Grounds::mixed(base, accent, [0.5; N], SURFACE_FLAG_STRATA)
    }

    /// The shallow and deep colour of a kind of water in `biome`.
    pub(crate) fn water_of(&self, kind: WaterKind, biome: Option<usize>) -> [u8; 2] {
        let waters = &self.transitional.waters;
        let ptormyk = biome.is_some() && biome == self.transitional.ptormyk;
        match kind {
            WaterKind::River => waters[0],
            WaterKind::Lake if ptormyk => waters[3],
            WaterKind::Lake => waters[1],
            WaterKind::Sea => waters[2],
        }
    }

    /// The bed of a kind of water.
    pub(crate) fn bed<const N: usize>(&self, kind: WaterKind) -> Grounds<N> {
        let place = WaterKind::ALL.iter().position(|&k| k == kind).unwrap_or(0);
        Grounds::plain(
            self.transitional.shores[place].wet,
            SURFACE_FLAG_GROUND_NOISE,
        )
    }

    /// What a piece of open ground is drawn in. It can hold two grounds, so
    /// what matters most goes first: rock where it is steep, then the shore,
    /// then the border of two biomes.
    pub(crate) fn open_ground<const N: usize>(&self, piece: &Piece<N>) -> Grounds<N> {
        let mean = |of: &[f32; N]| of.iter().sum::<f32>() / N as f32;
        let rock = piece.normals_y.map(rock_share);
        // The biome there is most of: what the cells themselves say has hard,
        // ragged borders.
        let (biome, border) = match piece.border {
            Some((pair, part)) => (
                Some(pair[usize::from(mean(&part) > 0.5)]),
                Some((pair, part)),
            ),
            None => (piece.biome, None),
        };
        if rock.iter().all(|share| *share >= 1.0) {
            return self.strata(biome);
        }
        let own = self.own(biome, piece.overlay);
        let noise = SURFACE_FLAG_GROUND_NOISE;
        let near = (piece.shores.iter().flatten()).min_by(|a, b| a.out.total_cmp(&b.out));
        let shore = near.map(|near| {
            let place = WaterKind::ALL.iter().position(|&kind| kind == near.kind);
            let parts = piece.shores.map(|shore| match shore {
                Some(shore) => bands(Shore {
                    kind: near.kind,
                    ..shore
                }),
                None => (0.0, 1.0),
            });
            (self.transitional.shores[place.unwrap_or(0)], parts)
        });
        let shore = shore.filter(|(_, parts)| parts.iter().any(|part| part.1 < 1.0));
        if mean(&rock) > 0.25 || shore.is_none() && mean(&rock) > 0.0 && border.is_none() {
            let ground = match shore {
                Some((paints, parts)) if mean(&parts.map(|part| part.1)) < 0.5 => paints.dry,
                _ => own,
            };
            return Grounds::mixed(ground, self.rock_of(biome)[0], rock, noise);
        }
        if let Some((paints, parts)) = shore {
            let (wet, owned) = (parts.map(|part| part.0), parts.map(|part| part.1));
            return match mean(&wet) > mean(&owned) {
                true => Grounds::mixed(paints.dry, paints.wet, wet, noise),
                false => Grounds::mixed(paints.dry, own, owned, noise),
            };
        }
        match border.filter(|_| piece.overlay.is_none()) {
            Some(([a, b], part)) => Grounds::mixed(
                self.own(Some(a), None),
                self.own(Some(b), None),
                part,
                noise,
            ),
            None => Grounds::plain(own, noise),
        }
    }
}
