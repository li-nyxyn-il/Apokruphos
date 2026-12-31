//! Plants and other scattered props in the 3D view (implementation plan, step
//! N1): a placeholder shape on every cell the core's scatter
//! ([`varif_core::scatter`]) puts a prop on.
//!
//! - **What grows where** is the core's: `scatter.ron` gives each biome its
//!   canon plants, and a tree's cell is blocked. This file only draws the
//!   chunk's props, from the same chunk the simulation walks on.
//! - **Shapes.** [`look_of`] gives each prop key a [`Look`]: a needle-leaved
//!   tree is stacked cones on a trunk, a broad-leaved one a faceted crown, and
//!   low things are blades, mounds and small blooms. Size, turn and place in
//!   the cell vary by a hash of the world cell, so they never change.
//! - **Seasons.** Flowers show only in bloom, and the merrywood and skhok
//!   turn from green to blossom (Flora page §2). Each chunk's props are built
//!   as meshes ([`PropMeshes`]) of what is always there, what is there in bloom
//!   and what is there the rest of the year. [`show_the_season`] picks by the
//!   world's date, so a clock that jumps a season lands right with nothing
//!   rebuilt. No rule reads the bloom.
//! - **Two calendars.** Most of the world blooms in spring. The Yhlgrym valley
//!   is sheltered and watered, and is in flower from Zeiphe on ([`Bloom`]).
//! - **Outlines.** What stands up (trees, bushes, boulders) has an object ID
//!   from [`SURFACE_ID_PROP_BASE`] and is outlined. Grass, pebbles and flowers
//!   count as ground, or they would be all outline.
//!
//! The meshes are children of the chunk they stand on, so they stream, move
//! with the floating origin and hide with it.
//!
//! Grass, pebbles and flowers are drawn only near the camera
//! ([`SMALL_REACH`], and fewer and wider ones to [`FAR_SMALL_REACH`]) and cast
//! no shadow: farther off, both are thinner than a pixel and flicker as the
//! camera moves. Trees go on past the near ground ([`super::woods`]).
//!
//! PLACEHOLDER: every shape, size and colour here, until the plant models.

use std::f32::consts::TAU;

use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;
use varif_core::{
    BiomeTable, ChunkCoord, ScatterTable, Season, WorldCell, CHUNK_SIZE, DAYS_PER_YEAR,
};

use super::surface::{hash_u32, SURFACE_ID_GROUND, SURFACE_ID_PROP_BASE};
use super::terrain::{surface_height, Neighbourhood, TerrainMesh, CELL_METRES, STEP_HEIGHT};
use crate::game::GameWorld;
use crate::render::palette::Palette;

/// The sides of a trunk, a crown and a boulder.
const SIDES: usize = 6;

/// How far a standing prop is sunk into the ground, in metres, so that no
/// gap shows under it on a slope.
const SUNK: f32 = 0.5;

/// What a prop is drawn as. Sizes are in metres and colours are palette
/// names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// A few upright blades.
    Blades { height: f32, colour: &'static str },
    /// Small blooms on stalks, in spring only.
    Flowers { petal: &'static str },
    /// Stalks with a white boll at the top, all year.
    Cotton,
    /// A low mound: a bush, or a boulder.
    Mound {
        height: f32,
        radius: f32,
        colour: &'static str,
    },
    /// Two or three pebbles.
    Pebbles,
    /// A cut trunk.
    Stump,
    /// Stones piled up.
    Cairn,
    /// A pool ringed with stones, with reeds at its edge.
    Spring,
    /// A needle-leaved tree: cones stacked from `bare` metres up, hemmed with
    /// its spring blossom if it has one.
    Conifer {
        height: f32,
        bare: f32,
        radius: f32,
        colour: &'static str,
        blossom: Option<&'static str>,
    },
    /// A broad-leaved tree, with its spring blossom if it has one.
    Broadleaf {
        height: f32,
        bare: f32,
        radius: f32,
        leaf: &'static str,
        blossom: Option<&'static str>,
    },
}

/// What the prop called `key` in `scatter.ron` is drawn as.
///
/// From canon (Flora page §1): the koniphyr towers and has needles, the
/// laezyryn has needles, the koniphyr's bloom is crimson, the merrywood blossoms yellow and the skhok yellow
/// or pink, the niaphyr is orange, the zeiphyr royal blue and the koniphyr
/// flower crimson as the tree, in the swatches of Flora §4.2. The rest is PLACEHOLDER.
pub fn look_of(key: &str) -> Option<Look> {
    let blades = |height, colour| Look::Blades { height, colour };
    let mound = |height, radius, colour| Look::Mound {
        height,
        radius,
        colour,
    };
    let conifer = |height, bare, radius, colour| Look::Conifer {
        height,
        bare,
        radius,
        colour,
        blossom: None,
    };
    let broadleaf = |height, bare, radius, leaf, blossom| Look::Broadleaf {
        height,
        bare,
        radius,
        leaf,
        blossom,
    };
    Some(match key {
        "tufts" => blades(0.4, "Grass Mid"),
        "dry_grass" => blades(0.5, "Straw Mid"),
        "yellow_grass" => blades(0.6, "Ptormyk Grass Sun"),
        "redweed" => blades(0.6, "Cloak Mid"),
        "niaphyr" => Look::Flowers {
            petal: "Sunset Orange",
        },
        "zeiphyr" => Look::Flowers {
            petal: "Zenith Blue",
        },
        "koniphyr_flower" => Look::Flowers {
            petal: "Cloak Bright",
        },
        "small_bush" => mound(0.6, 0.5, "Needle Lit"),
        "dense_bush" => mound(1.5, 1.0, "Needle Mid"),
        "saltbush" => mound(0.7, 0.6, "River Teal"),
        "sage" => mound(0.6, 0.6, "Warm Silver"),
        "bleja" => mound(0.9, 0.7, "Basin Green Mid"),
        "boulder" => mound(1.3, 1.0, "Granite Mid"),
        "small_stones" => Look::Pebbles,
        "stump" => Look::Stump,
        "cairn" => Look::Cairn,
        "spring" => Look::Spring,
        "koniphyr" => Look::Conifer {
            height: 36.0,
            bare: 9.0,
            radius: 3.8,
            colour: "Needle Mid",
            blossom: Some("Cloak Bright"),
        },
        "willow_branch_pine" => conifer(16.0, 2.5, 3.0, "Needle Lit"),
        "southern_pine" => conifer(16.0, 8.0, 2.4, "Needle Lit"),
        "laezyryn" => conifer(13.0, 1.5, 2.2, "Forest Shade"),
        "pine" => conifer(14.0, 3.0, 2.2, "Needle Dark"),
        "bahklia" => broadleaf(7.0, 2.0, 2.8, "Grass Mid", None),
        "ebynwood" => broadleaf(8.0, 2.5, 2.6, "Forest Shade", None),
        "oak" => broadleaf(11.0, 3.0, 3.4, "Basin Green Shade", None),
        "corn" => blades(2.2, "Basin Green Lit"),
        "cotton" => Look::Cotton,
        "vine" => mound(1.4, 0.5, "Basin Green Shade"),
        "orchard_tree" => broadleaf(4.0, 1.4, 1.6, "Basin Green Mid", None),
        "maple" => broadleaf(10.0, 3.0, 2.8, "Basin Green Lit", None),
        "merrywood" => broadleaf(7.0, 2.4, 2.4, "Basin Green Mid", Some("Star Gold")),
        "skhok" => broadleaf(5.5, 2.0, 2.0, "Basin Green Lit", Some("Fireweed")),
        _ => return None,
    })
}

/// A chunk's props, by when they show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropMeshes {
    pub always: TerrainMesh,
    /// Grass and pebbles, drawn only near the camera.
    pub grass: TerrainMesh,
    /// The same for a way farther off: fewer of them, and wider.
    pub far_grass: TerrainMesh,
    /// What changes with the bloom, by its calendar.
    pub blooms: [BloomMeshes; 2],
}

/// The props of a chunk that change with one calendar of blooms.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BloomMeshes {
    /// Flowers, in bloom, drawn only near the camera.
    pub flowers: TerrainMesh,
    /// The same for a way farther off: fewer of them, and wider.
    pub far_flowers: TerrainMesh,
    /// Trees' blossom.
    pub blossom: TerrainMesh,
    /// The crowns that turn to blossom, in leaf.
    pub leaf: TerrainMesh,
}

/// When what grows in a place is in bloom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bloom {
    /// All spring.
    Spring,
    /// From the last month of winter on, and all spring: the Yhlgrym valley,
    /// a small oasis between two deserts. PLACEHOLDER until Casimir confirms.
    Early,
}

/// The first day of the year of the early bloom: 1 Zeiphe.
const EARLY_BLOOM: u32 = 50;

/// The biomes that bloom early.
const EARLY_BIOMES: [&str; 1] = ["yhlgrym_valley"];

impl Bloom {
    pub const ALL: [Bloom; 2] = [Bloom::Spring, Bloom::Early];

    /// The calendar the biome called `key` keeps.
    pub fn of(key: Option<&str>) -> Bloom {
        match key {
            Some(key) if EARLY_BIOMES.contains(&key) => Bloom::Early,
            _ => Bloom::Spring,
        }
    }

    /// Whether it is on, `day` days into the year.
    pub fn is_on(self, day: u32) -> bool {
        match (self, Season::of_day(day)) {
            (_, Season::Spring) => true,
            (Bloom::Early, Season::Winter) => day % DAYS_PER_YEAR >= EARLY_BLOOM,
            _ => false,
        }
    }
}

impl PropMeshes {
    /// Each mesh of what is seen from afar with something in it, and when it
    /// shows.
    pub fn parts(&self) -> impl Iterator<Item = (Shows, &TerrainMesh)> {
        let blooms = Bloom::ALL.into_iter().flat_map(|bloom| {
            let of = &self.blooms[bloom as usize];
            [
                (Shows::InBloom(bloom), &of.blossom),
                (Shows::OutOfBloom(bloom), &of.leaf),
            ]
        });
        std::iter::once((Shows::Always, &self.always))
            .chain(blooms)
            .filter(|(_, mesh)| !mesh.indices.is_empty())
    }

    /// The small things' meshes, cut into tiles so that they come and go a
    /// few at a time.
    pub fn small_parts(&self) -> Vec<(Shows, SmallRange, TerrainMesh)> {
        let flowers = Bloom::ALL.into_iter().flat_map(|bloom| {
            let of = &self.blooms[bloom as usize];
            [
                (Shows::InBloom(bloom), SmallRange::Near, &of.flowers),
                (Shows::InBloom(bloom), SmallRange::Far, &of.far_flowers),
            ]
        });
        [
            (Shows::Always, SmallRange::Near, &self.grass),
            (Shows::Always, SmallRange::Far, &self.far_grass),
        ]
        .into_iter()
        .chain(flowers)
        .flat_map(|(shows, range, mesh)| {
            let tiles = mesh.tiles(SMALL_TILE).into_iter();
            tiles.map(move |tile| (shows, range, tile))
        })
        .collect()
    }
}

/// How far off the small things are drawn as they are, in metres. Past it a
/// blade is narrower than a pixel, so it would only flicker. PLACEHOLDER.
pub const SMALL_REACH: f32 = 56.0;

/// How far off they are drawn at all: from [`SMALL_REACH`] on fewer of them,
/// and [`FAR_SMALL_WIDTH`] times as wide, so that they are still as wide as a
/// pixel here. PLACEHOLDER.
pub const FAR_SMALL_REACH: f32 = 112.0;

/// How much wider the small things farther off are.
const FAR_SMALL_WIDTH: f32 = 2.0;

/// The side of a tile of small things, in metres. PLACEHOLDER.
const SMALL_TILE: f32 = 16.0;

/// How far off a tile of small things is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmallRange {
    /// Out to [`SMALL_REACH`].
    Near,
    /// From there out to [`FAR_SMALL_REACH`].
    Far,
}

impl SmallRange {
    pub fn visibility(self) -> VisibilityRange {
        let (from, to) = match self {
            SmallRange::Near => (0.0, SMALL_REACH),
            SmallRange::Far => (SMALL_REACH, FAR_SMALL_REACH),
        };
        VisibilityRange {
            use_aabb: true,
            ..VisibilityRange::abrupt(from, to)
        }
    }
}

/// When one of a chunk's prop meshes shows.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    Always,
    InBloom(Bloom),
    OutOfBloom(Bloom),
}

impl Shows {
    /// Whether it shows `day` days into the year.
    pub fn on(self, day: u32) -> bool {
        match self {
            Shows::Always => true,
            Shows::InBloom(bloom) => bloom.is_on(day),
            Shows::OutOfBloom(bloom) => !bloom.is_on(day),
        }
    }
}

/// Shows the props of the world's season and hides the rest.
pub(crate) fn show_the_season(
    world: Option<Res<GameWorld>>,
    mut props: Query<(&Shows, &mut Visibility)>,
) {
    let Some(world) = world else {
        return;
    };
    let day = world.0.date.day_of_year;
    for (shows, mut visibility) in &mut props {
        visibility.set_if_neq(if shows.on(day) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// Builds the props standing in chunk `coord`, with `n` the chunks round it
/// and `biomes` the world's.
pub fn mesh_props(
    table: &ScatterTable,
    biomes: &BiomeTable,
    coord: ChunkCoord,
    n: &Neighbourhood,
    palette: &Palette,
) -> PropMeshes {
    let mut out = PropMeshes::default();
    for y in 0..CHUNK_SIZE {
        for x in 0..CHUNK_SIZE {
            let Some(look) = n
                .centre()
                .prop(x as u32, y as u32)
                .and_then(|prop| look_of(&table.props[prop].key))
            else {
                continue;
            };
            let mut draws = Draws::at(coord.origin().offset(x, y));
            // What blocks stands in the middle of its cell; the low things
            // anywhere in it.
            let low = matches!(
                look,
                Look::Blades { .. } | Look::Flowers { .. } | Look::Cotton | Look::Pebbles
            );
            let (fx, fy) = if low {
                (draws.between(0.25, 0.75), draws.between(0.25, 0.75))
            } else {
                (0.5, 0.5)
            };
            let foot = Vec3::new(
                (x as f32 + fx) * CELL_METRES,
                surface_height(n, x, y, fx, fy) * STEP_HEIGHT,
                (y as f32 + fy) * CELL_METRES,
            );
            let id = if low {
                SURFACE_ID_GROUND
            } else {
                SURFACE_ID_PROP_BASE + draws.below(512) as u16
            };
            let biome = n.centre().biome(x as u32, y as u32);
            let bloom = Bloom::of(biome.map(|b| biomes.biomes[b].key.as_str()));
            draw(look, foot, id, bloom, &mut draws, palette, &mut out);
        }
    }
    out
}

/// Adds one prop standing on `foot`.
fn draw(
    look: Look,
    foot: Vec3,
    id: u16,
    bloom: Bloom,
    draws: &mut Draws,
    palette: &Palette,
    out: &mut PropMeshes,
) {
    let (turn, size) = draws.turn_and_size();
    let blooming = &mut out.blooms[bloom as usize];
    let solid = |colour: &str| Solid {
        foot,
        turn,
        colour: palette.swatch(colour),
        id,
    };
    match look {
        Look::Blades { height, colour } => {
            // Crops stand tall enough to be seen from afar.
            let mesh = if height > 1.0 {
                &mut out.always
            } else {
                &mut out.grass
            };
            for i in 0..3 {
                let at = foot + around(turn + TAU * i as f32 / 3.0) * 0.2;
                blade(
                    mesh,
                    at,
                    turn + i as f32,
                    height * size,
                    BLADE,
                    palette.swatch(colour),
                );
            }
            if height <= 1.0 {
                let wide = BLADE * FAR_SMALL_WIDTH;
                let colour = palette.swatch(colour);
                blade(&mut out.far_grass, foot, turn, height * size, wide, colour);
            }
        }
        Look::Flowers { petal } => {
            for i in 0..4 {
                let reach = draws.between(0.15, 0.6);
                let at = foot + around(turn + TAU * i as f32 / 4.0) * reach;
                let height = draws.between(0.25, 0.4);
                blade(
                    &mut blooming.flowers,
                    at,
                    turn + i as f32,
                    height,
                    BLADE,
                    palette.swatch("Grass Mid"),
                );
                let head = Solid {
                    foot: at,
                    turn,
                    colour: palette.swatch(petal),
                    id,
                };
                head.stack(
                    &mut blooming.flowers,
                    3,
                    &[(height - 0.05, 0.16), (height + 0.1, 0.0)],
                );
                if i % 2 == 0 {
                    let wide = 0.16 * FAR_SMALL_WIDTH;
                    let rings = [(height - 0.1, wide), (height + 0.15, 0.0)];
                    head.stack(&mut blooming.far_flowers, 3, &rings);
                }
            }
        }
        Look::Cotton => {
            for i in 0..4 {
                let at = foot + around(turn + TAU * i as f32 / 4.0) * draws.between(0.2, 0.6);
                let height = draws.between(0.6, 0.9);
                let leaf = palette.swatch("Grass Mid");
                blade(&mut out.always, at, turn + i as f32, height, BLADE, leaf);
                let boll = Solid {
                    foot: at,
                    ..solid("Ivory")
                };
                // Few faces: a field has a plant on every cell.
                boll.stack(
                    &mut out.always,
                    3,
                    &[(height - 0.08, 0.16), (height + 0.12, 0.0)],
                );
            }
        }
        Look::Mound {
            height,
            radius,
            colour,
        } => solid(colour).stack(
            &mut out.always,
            SIDES,
            &[
                (-SUNK, radius * size * 0.8),
                (height * size * 0.45, radius * size),
                (height * size * 0.85, radius * size * 0.6),
                (height * size, 0.0),
            ],
        ),
        Look::Pebbles => {
            for i in 0..3 {
                let radius = draws.between(0.08, 0.2);
                let pebble = Solid {
                    foot: foot + around(turn + TAU * i as f32 / 3.0) * 0.35,
                    ..solid("Granite Lit")
                };
                pebble.stack(&mut out.grass, 4, &[(-0.1, radius), (radius, 0.0)]);
            }
        }
        Look::Stump => {
            solid("Antique Bronze").stack(
                &mut out.always,
                SIDES,
                &[(-SUNK, 0.45), (0.5 * size, 0.38)],
            );
        }
        Look::Cairn => {
            for (bottom, radius) in [(-SUNK, 0.6), (0.4, 0.45), (0.75, 0.3)] {
                solid("Granite Lit").stack(
                    &mut out.always,
                    SIDES,
                    &[(bottom, radius), (bottom.max(0.0) + 0.38, radius * 0.8)],
                );
            }
        }
        Look::Spring => {
            solid("Lake").stack(&mut out.always, 9, &[(-SUNK, 0.8), (0.06, 0.8)]);
            for i in 0..7 {
                let radius = draws.between(0.18, 0.32);
                let stone = Solid {
                    foot: foot + around(turn + TAU * i as f32 / 7.0) * 0.9,
                    ..solid("Granite Mid")
                };
                let rings = [(-SUNK, radius), (radius * 0.7, radius * 0.7)];
                stone.stack(&mut out.always, 6, &rings);
            }
            // Tall enough to be made out from a way off.
            for i in 0..9 {
                let at = foot + around(turn + 0.2 * i as f32) * draws.between(0.9, 1.2);
                let height = draws.between(1.4, 2.4);
                let leaf = palette.swatch("Basin Green Lit");
                blade(&mut out.always, at, turn + i as f32, height, BLADE, leaf);
            }
        }
        Look::Conifer {
            height,
            bare,
            radius,
            colour,
            blossom,
        } => {
            let (height, bare) = (height * size, bare * size);
            trunk(&solid("Antique Bronze"), height, bare, &mut out.always);
            let crown = height - bare;
            for (from, to, wide) in [(0.0, 0.5, 1.0), (0.3, 0.75, 0.75), (0.6, 1.0, 0.5)] {
                let (low, wide) = (bare + crown * from, radius * size * wide);
                let rings = [(low, wide), (bare + crown * to, 0.0)];
                solid(colour).stack(&mut out.always, SIDES, &rings);
                if let Some(blossom) = blossom {
                    let rings = hem(low, wide, crown * (to - from));
                    solid(blossom).stack(&mut blooming.blossom, SIDES, &rings);
                }
            }
        }
        Look::Broadleaf {
            height,
            bare,
            radius,
            leaf,
            blossom,
        } => {
            let (height, bare) = (height * size, bare * size);
            trunk(&solid("Antique Bronze"), height, bare, &mut out.always);
            let crown = height - bare;
            let levels = [
                (bare, radius * size * 0.5),
                (bare + crown * 0.35, radius * size),
                (bare + crown * 0.75, radius * size * 0.7),
                (height, 0.0),
            ];
            match blossom {
                None => solid(leaf).stack(&mut out.always, SIDES, &levels),
                Some(blossom) => {
                    solid(leaf).stack(&mut blooming.leaf, SIDES, &levels);
                    solid(blossom).stack(&mut blooming.blossom, SIDES, &levels);
                }
            }
        }
    }
}

/// A trunk up into the crown that starts at `bare`, thicker on a taller tree.
fn trunk(solid: &Solid, height: f32, bare: f32, mesh: &mut TerrainMesh) {
    let thick = 0.12 + height * 0.022;
    solid.stack(
        mesh,
        SIDES,
        &[(-SUNK, thick * 1.2), (bare + 0.5, thick * 0.8)],
    );
}

/// How much of a cone's height its blossom hangs on.
const HEM: f32 = 0.42;

/// The rings of the blossom on a cone `high` from its foot to its tip, which
/// starts at `low` with a radius of `wide`: just outside its lower part.
pub(super) fn hem(low: f32, wide: f32, high: f32) -> [(f32, f32); 2] {
    let out = wide * 1.06;
    [(low - 0.1, out), (low + high * HEM, out * (1.0 - HEM))]
}

/// The way `angle` points along the ground.
fn around(angle: f32) -> Vec3 {
    Vec3::new(angle.cos(), 0.0, angle.sin())
}

/// A solid stood on `foot`, turned by `turn`.
#[derive(Clone, Copy)]
pub(super) struct Solid {
    pub foot: Vec3,
    pub turn: f32,
    pub colour: u8,
    pub id: u16,
}

impl Solid {
    /// Walls between rings of `sides` corners, each ring a height over the
    /// foot and a radius, closed at the bottom and at the top.
    pub(super) fn stack(&self, mesh: &mut TerrainMesh, sides: usize, rings: &[(f32, f32)]) {
        let corner = |(height, radius): (f32, f32), i: usize| {
            self.foot
                + Vec3::Y * height
                + around(self.turn + TAU * (i % sides) as f32 / sides as f32) * radius
        };
        for pair in rings.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            for i in 0..sides {
                let (a, b) = (corner(low, i), corner(low, i + 1));
                let (c, d) = (corner(high, i + 1), corner(high, i));
                let out = around(self.turn + TAU * (i as f32 + 0.5) / sides as f32);
                let across = b - a;
                let up = (c + d - a - b) / 2.0;
                let normal = across.cross(up).normalize_or(out);
                let normal = if normal.dot(out) < 0.0 {
                    -normal
                } else {
                    normal
                };
                self.face(mesh, [a, b, c], normal);
                if high.1 > 0.0 {
                    self.face(mesh, [a, c, d], normal);
                }
            }
        }
        let ends = [(rings[0], Vec3::NEG_Y), (rings[rings.len() - 1], Vec3::Y)];
        for (ring, normal) in ends {
            // Nothing sees the bottom of what stands in the ground.
            if ring.1 <= 0.0 || (ring.0 < 0.0 && normal == Vec3::NEG_Y) {
                continue;
            }
            for i in 1..sides - 1 {
                self.face(
                    mesh,
                    [corner(ring, 0), corner(ring, i), corner(ring, i + 1)],
                    normal,
                );
            }
        }
    }

    fn face(&self, mesh: &mut TerrainMesh, corners: [Vec3; 3], normal: Vec3) {
        mesh.triangle(
            corners.map(|c| c.to_array()),
            normal.to_array(),
            self.colour,
            self.id,
            0,
        );
    }
}

/// Half a blade's width, in metres.
const BLADE: f32 = 0.12;

/// One upright blade, `half` its width to each side. It is lit as the ground under it is, so grass does not
/// flicker light and dark as the sun turns.
fn blade(mesh: &mut TerrainMesh, foot: Vec3, turn: f32, height: f32, half: f32, colour: u8) {
    let half = around(turn) * half;
    let corners = [
        foot - half - Vec3::Y * 0.1,
        foot + half - Vec3::Y * 0.1,
        foot + Vec3::Y * height,
    ];
    mesh.triangle(
        corners.map(|c| c.to_array()),
        Vec3::Y.to_array(),
        colour,
        SURFACE_ID_GROUND,
        0,
    );
}

/// The draws that shape one prop, from its world cell alone. Only looks hang
/// on them, so they are the view's own and not the core's.
pub(super) struct Draws(u32);

impl Draws {
    pub(super) fn at(cell: WorldCell) -> Draws {
        Draws(hash_u32(
            (cell.x as u32).wrapping_mul(0x9e37_79b1) ^ (cell.y as u32).wrapping_mul(0x85eb_ca77),
        ))
    }

    pub(super) fn below(&mut self, below: u32) -> u32 {
        self.0 = hash_u32(self.0.wrapping_add(0x9e37_79b9));
        self.0 % below
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.below(1000) as f32 / 999.0
    }

    /// Which way a prop is turned, and how big it is beside its kind.
    pub(super) fn turn_and_size(&mut self) -> (f32, f32) {
        (self.between(0.0, TAU), self.between(0.7, 1.3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use std::collections::BTreeSet;
    use std::sync::Arc;

    /// Chunks beside each shaped road, a few hundred cells apart.
    fn sample_chunks() -> Vec<(ChunkCoord, Neighbourhood)> {
        let gen = slice_ground();
        let mut coords = BTreeSet::new();
        for line in &gen.roads.lines {
            for cell in line.cells().into_iter().step_by(6000) {
                coords.insert(cell.chunk());
            }
        }
        coords
            .into_iter()
            .map(|c| {
                let n = Neighbourhood::gather(c, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
                (c, n)
            })
            .collect()
    }

    /// Every prop of the shipped table has a look, in colours the palette
    /// has: none is a wall nobody can see.
    #[test]
    fn every_prop_has_a_look_and_blooms_only_if_it_flowers() {
        let gen = slice_ground();
        let palette = Palette::bundled();
        for prop in &gen.scatter.as_ref().unwrap().props {
            let look = look_of(&prop.key).unwrap_or_else(|| panic!("{} has no look", prop.key));
            let mut out = PropMeshes::default();
            let mut draws = Draws::at(WorldCell::new(3, 4));
            draw(
                look,
                Vec3::ZERO,
                1,
                Bloom::Spring,
                &mut draws,
                &palette,
                &mut out,
            );
            let small = out.small_parts();
            let shows: Vec<Shows> = (out.parts().map(|(shows, _)| shows))
                .chain(small.iter().map(|(shows, ..)| *shows))
                .collect();
            assert!(!shows.is_empty(), "{} is drawn", prop.key);
            let flower = matches!(look, Look::Flowers { .. });
            assert_eq!(flower, !shows.contains(&Shows::Always), "{}", prop.key);
            assert!(
                small.is_empty() || !prop.blocks,
                "{} is in the way, and seen from afar",
                prop.key
            );
            assert!(!(flower && prop.blocks), "{} is in the way", prop.key);
            if matches!(look, Look::Conifer { .. } | Look::Broadleaf { .. }) {
                assert!(prop.blocks, "{} blocks", prop.key);
            }
        }
        assert_eq!(look_of("nothing_of_the_kind"), None);
    }

    /// The meshes hold exactly the chunk's props, near their own cells, and
    /// the same chunk always gives the same meshes.
    #[test]
    fn a_chunk_is_drawn_with_its_own_props_the_same_every_time() {
        let gen = slice_ground();
        let table = gen.scatter.as_ref().unwrap();
        let palette = Palette::bundled();
        let mut drawn = 0;
        for (coord, n) in sample_chunks() {
            let props = mesh_props(table, &gen.maps.table, coord, &n, &palette);
            assert_eq!(
                props,
                mesh_props(table, &gen.maps.table, coord, &n, &palette)
            );
            let mut cells = BTreeSet::new();
            for y in 0..CHUNK_SIZE as u32 {
                for x in 0..CHUNK_SIZE as u32 {
                    if n.centre().prop(x, y).is_some() {
                        cells.insert((x as i32, y as i32));
                    }
                }
            }
            let small = props.small_parts();
            let meshes: Vec<&TerrainMesh> = (props.parts().map(|(_, mesh)| mesh))
                .chain(small.iter().map(|(.., mesh)| mesh))
                .collect();
            assert_eq!(cells.is_empty(), meshes.is_empty());
            for mesh in meshes {
                for t in mesh.triangles() {
                    let mid = (Vec3::from(t[0]) + Vec3::from(t[1]) + Vec3::from(t[2])) / 3.0;
                    let near = cells.iter().any(|&(x, y)| {
                        let (cx, cz) = ((x as f32 + 0.5) * 2.0, (y as f32 + 0.5) * 2.0);
                        (mid.x - cx).hypot(mid.z - cz) < 5.0
                    });
                    assert!(near, "a face at {mid} belongs to a prop");
                }
                for normal in &mesh.normals {
                    assert!((Vec3::from(*normal).length() - 1.0).abs() < 1e-3);
                }
            }
            drawn += cells.len();
        }
        assert!(drawn > 200, "only {drawn} props");
    }

    /// The clock moving into spring by any road, a jump included, brings the
    /// blooms out, and moving on puts them away. The Yhlgrym valley's are out a
    /// month before the rest.
    #[test]
    fn the_blooms_follow_the_worlds_date() {
        let mut app = App::new();
        app.add_systems(Update, show_the_season);
        app.insert_resource(GameWorld(crate::game::testing::first_leg()));
        let mut spawn = |shows| app.world_mut().spawn((shows, Visibility::Inherited)).id();
        let steppe = Bloom::of(Some("shentzlia"));
        let valley = Bloom::of(Some("yhlgrym_valley"));
        let blooms = [steppe, valley].map(|bloom| {
            let kinds = [Shows::InBloom(bloom), Shows::OutOfBloom(bloom)];
            kinds.map(&mut spawn)
        });
        for (day, shown) in [
            (49, [false, false]),
            (50, [false, true]),
            (100, [true, true]),
            (199, [true, true]),
            (200, [false, false]),
            (150, [true, true]),
        ] {
            app.world_mut()
                .resource_mut::<GameWorld>()
                .0
                .date
                .day_of_year = day;
            app.update();
            let seen = |of| *app.world().get::<Visibility>(of).unwrap() == Visibility::Inherited;
            for ([bloom, leaf], shown) in blooms.into_iter().zip(shown) {
                assert_eq!((seen(bloom), seen(leaf)), (shown, !shown), "day {day}");
            }
        }
    }

    /// Only what stands up is outlined, under IDs no building has.
    #[test]
    fn grass_and_flowers_are_ground_and_the_rest_are_objects() {
        let gen = slice_ground();
        let table = gen.scatter.as_ref().unwrap();
        let palette = Palette::bundled();
        let mut ids = BTreeSet::new();
        for (coord, n) in sample_chunks() {
            let props = mesh_props(table, &gen.maps.table, coord, &n, &palette);
            ids.extend(props.always.surface_ids);
            ids.extend(props.grass.surface_ids);
            for of in props.blooms {
                ids.extend(of.flowers.surface_ids);
                ids.extend(of.blossom.surface_ids);
            }
        }
        assert!(ids.contains(&SURFACE_ID_GROUND));
        assert!(ids.iter().any(|&id| id >= SURFACE_ID_PROP_BASE));
        assert!(ids
            .iter()
            .all(|&id| id == SURFACE_ID_GROUND || id >= SURFACE_ID_PROP_BASE));
    }
}
