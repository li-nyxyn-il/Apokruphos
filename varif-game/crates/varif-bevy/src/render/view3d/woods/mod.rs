//! The woods past the near ground: real trees out to a couple of kilometres,
//! and what the far terrain needs to paint the rest (Casimir, 30 Dec 2026:
//! mountains full of trees, without drawing billions of them).
//!
//! - **Far trees.** Out to [`crate::settings::Graphics::far_trees`] tiles,
//!   every tree the simulation has stands where it stands
//!   ([`varif_core::WorldGen::props_between`]), with the turn and size it has
//!   close by ([`super::plants`]) and fewer faces the farther off it is
//!   ([`Detail`]). A tile is [`WOODS_TILE`] chunks a side, one mesh of all its
//!   trees, built on a background task.
//! - **No tree twice.** The tiles the near ground reaches into are cut by
//!   chunk, and a chunk's far trees hide while the chunk itself is drawn.
//! - **On the ground that is drawn.** The far terrain leaves out what is finer
//!   than its grid, so a far tree stands on the lower of the levels that may
//!   lie under it, and is sunk a little.
//! - **Painted woods.** Farther still a tree is smaller than a pixel and would
//!   only flicker. There [`Stands`] says how much of the view the trees of a
//!   place cover, from the same rules that plant them, and `surface.wesl`
//!   paints that much of the ground with leaves and the shadows between them.
//!
//! PLACEHOLDER: every distance and shape here, until the plant models.

use std::collections::BTreeMap;
use std::f32::consts::PI;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use varif_core::{
    biome_of, ground_height_coarse, ChunkCoord, ScatterRule, ScatterTable, WorldCell, WorldGen,
    CHUNK_SIZE, STEP_METRES, SUB_STEPS,
};

use super::far::level_reach;
use super::ground::{chunk_position, to_bevy_mesh, Ground, GroundOrigin, TerrainStream, ViewFocus};
use super::plants::{hem, look_of, Bloom, Draws, Look, PropMeshes, Shows, Solid};
use super::stream::mesh_radius;
use super::surface::SURFACE_ID_GROUND;
use super::terrain::{TerrainMesh, CELL_METRES};
use super::time_lapse::TimeLapse;
use crate::render::palette::Palette;
use crate::settings::Settings;

/// The side of a tile of far trees, in chunks: 256 m.
pub const WOODS_TILE: i32 = 4;

/// The side of a tile, in metres.
pub const WOODS_TILE_METRES: f32 = (WOODS_TILE * CHUNK_SIZE) as f32 * CELL_METRES;

/// The farthest far trees are drawn, in tiles: 2 km. There a grown koniphyr is
/// two canvas pixels wide. PLACEHOLDER.
pub const WOODS_REACH: i32 = 8;

/// Tiles being built at once.
const IN_FLIGHT: usize = 4;

/// How much farther into the ground a far tree is sunk for each level of the
/// far terrain it may stand on, in metres, for the relief that leaves out.
const SUNK_PER_LEVEL: f32 = 1.5;

/// How a tile's trees are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detail {
    /// A trunk and a crown, a mesh for each chunk.
    Split,
    /// A trunk and a crown.
    Whole,
    /// A crown down to the ground, whose trunk would be thinner than a pixel.
    Crown,
}

/// What a tile is built for. Rings of tiles share one, so that few are built
/// again as the view moves on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    detail: Detail,
    /// The finest and coarsest levels of the far terrain that may lie under it.
    levels: [u32; 2],
}

/// The levels that may lie under a tile `away` tiles off.
fn levels_under(away: i32) -> [u32; 2] {
    [away - 1, away + 1].map(|tiles| {
        let metres = tiles.max(0) as f32 * WOODS_TILE_METRES;
        (1..)
            .find(|&level| level_reach(level) >= metres)
            .unwrap_or(1)
    })
}

/// Marks a drawn tile of far trees, by its place in tiles.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WoodsTile(pub i32, pub i32);

impl WoodsTile {
    /// The tile chunk `coord` is in.
    fn of(coord: ChunkCoord) -> WoodsTile {
        WoodsTile(
            coord.x.div_euclid(WOODS_TILE),
            coord.y.div_euclid(WOODS_TILE),
        )
    }

    /// Its north-west chunk.
    pub fn corner(self) -> ChunkCoord {
        ChunkCoord::new(self.0 * WOODS_TILE, self.1 * WOODS_TILE)
    }

    /// How many tiles off `other` is, the larger of the two ways.
    fn away(self, other: WoodsTile) -> i32 {
        (self.0 - other.0).abs().max((self.1 - other.1).abs())
    }
}

/// The far trees of one chunk of a tile that is cut by chunk.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WoodsChunk(ChunkCoord);

/// A tile's meshes: all its trees together, or a chunk's.
type TileMeshes = Vec<(Option<ChunkCoord>, Vec<(Shows, Mesh)>)>;

/// The tiles of far trees: what is drawn and what is being built.
#[derive(Resource, Default)]
pub struct WoodsStream {
    drawn: BTreeMap<(i32, i32), (Key, Entity)>,
    building: Vec<((i32, i32), Key, Task<TileMeshes>)>,
    /// Nothing was wanted that is not there.
    settled: bool,
}

impl WoodsStream {
    /// Whether every tile wanted is drawn.
    pub fn is_settled(&self) -> bool {
        self.settled
    }
}

/// The tiles wanted for a view on chunk `centre`, whose near ground reaches
/// `near_radius` chunks, with trees out to `reach` tiles, nearest first.
fn wanted(centre: ChunkCoord, near_radius: i32, reach: i32) -> Vec<(WoodsTile, Key)> {
    let here = WoodsTile::of(centre);
    // The near ground is drawn, and kept, a ring past what is asked for.
    let near = mesh_radius(near_radius) + 1;
    let last = reach - 1;
    let mut tiles: Vec<(WoodsTile, Key)> = (-last..=last)
        .flat_map(|dy| (-last..=last).map(move |dx| WoodsTile(here.0 + dx, here.1 + dy)))
        .map(|tile| {
            let away = tile.away(here);
            let corner = tile.corner();
            let meets = |low: i32, at: i32| low <= at + near && at - near < low + WOODS_TILE;
            let detail = if meets(corner.x, centre.x) && meets(corner.y, centre.y) {
                Detail::Split
            } else if away <= 2 {
                Detail::Whole
            } else {
                Detail::Crown
            };
            let levels = levels_under(away);
            (tile, Key { detail, levels })
        })
        .collect();
    tiles.sort_by_key(|(tile, _)| (tile.away(here), tile.0, tile.1));
    tiles
}

/// How far the far trees of `settings` reach over the land that is drawn, in
/// tiles.
fn trees_reach(settings: &Settings) -> i32 {
    let graphics = settings.graphics();
    let land = (level_reach(graphics.far_levels) / WOODS_TILE_METRES) as i32;
    graphics.far_trees.min(land)
}

/// How far off the painted woods begin to show and are all there, in metres:
/// over the last of the trees that are drawn, or everywhere when none are.
pub(crate) fn painted_from(settings: &Settings, over: bool) -> (f32, f32) {
    if over {
        return (0.0, 1.0);
    }
    // The view's own tile may lie to one side of it, so the farthest tile is
    // only sure to reach one tile less.
    let trees = (trees_reach(settings) - 1).max(0) as f32 * WOODS_TILE_METRES;
    let ground = settings.graphics().near_radius as f32 * CHUNK_SIZE as f32 * CELL_METRES;
    let whole = trees.max(ground);
    (whole * 0.6, whole)
}

/// Whether `prop` of `table` is a tree.
fn is_tree(table: &ScatterTable, prop: usize) -> bool {
    matches!(
        look_of(&table.props[prop].key),
        Some(Look::Conifer { .. } | Look::Broadleaf { .. })
    )
}

/// Builds the trees of `tile`, positions from its north-west corner.
fn build_tile(gen: &WorldGen, palette: &Palette, tile: WoodsTile, key: Key) -> TileMeshes {
    let Some(table) = &gen.scatter else {
        return Vec::new();
    };
    let lo = tile.corner().origin();
    let side = WOODS_TILE * CHUNK_SIZE;
    let trees = gen.props_between(lo, lo.offset(side, side), |prop| is_tree(table, prop));
    let mut parts: BTreeMap<Option<ChunkCoord>, PropMeshes> = BTreeMap::new();
    for (cell, prop, _) in trees {
        let Some(look) = look_of(&table.props[prop].key) else {
            continue;
        };
        let ground = (key.levels.iter())
            .map(|&level| ground_height_coarse(gen.seed, &gen.maps, cell, level))
            .min()
            .unwrap_or(0);
        let foot = Vec3::new(
            ((cell.x - lo.x) as f32 + 0.5) * CELL_METRES,
            ground as f32 / SUB_STEPS as f32 * STEP_METRES as f32,
            ((cell.y - lo.y) as f32 + 0.5) * CELL_METRES,
        );
        let chunk = (key.detail == Detail::Split).then(|| cell.chunk());
        let sunk = 0.5 + key.levels[1] as f32 * SUNK_PER_LEVEL;
        let whole = key.detail != Detail::Crown;
        let bloom = bloom_of(gen, biome_of(gen.seed, cell, &gen.maps));
        draw_far(
            look,
            foot,
            sunk,
            whole,
            (cell, bloom),
            palette,
            parts.entry(chunk).or_default(),
        );
    }
    parts
        .into_iter()
        .map(|(chunk, props)| {
            let meshes = props
                .parts()
                .map(|(shows, mesh)| (shows, to_bevy_mesh(mesh, palette)));
            (chunk, meshes.collect())
        })
        .collect()
}

/// The calendar the plants of `biome` bloom by.
fn bloom_of(gen: &WorldGen, biome: Option<usize>) -> Bloom {
    Bloom::of(biome.map(|biome| gen.maps.table.biomes[biome].key.as_str()))
}

/// Adds a far tree standing on `foot`: the one [`super::plants`] draws on
/// `cell`, blooming by its calendar, with fewer faces.
fn draw_far(
    look: Look,
    foot: Vec3,
    sunk: f32,
    whole: bool,
    (cell, bloom): (WorldCell, Bloom),
    palette: &Palette,
    out: &mut PropMeshes,
) {
    let mut draws = Draws::at(cell);
    // An outline round a tree a few pixels wide would be all there is of it.
    // The draw is the one that gives the near tree its ID.
    draws.below(512);
    let id = SURFACE_ID_GROUND;
    let (turn, size) = draws.turn_and_size();
    let solid = |colour: &str| Solid {
        foot,
        turn,
        colour: palette.swatch(colour),
        id,
    };
    let blooming = &mut out.blooms[bloom as usize];
    let trunk = |height: f32, bare: f32, mesh: &mut TerrainMesh| {
        let thick = 0.12 + height * 0.022;
        let rings = [(-sunk, thick * 1.2), (bare + 0.5, thick * 0.8)];
        solid("Antique Bronze").stack(mesh, 4, &rings);
    };
    match look {
        Look::Conifer {
            height,
            bare,
            radius,
            colour,
            blossom,
        } => {
            let (height, bare, radius) = (height * size, bare * size, radius * size);
            // The blossom of a cone of the crown.
            let mut bloom = |sides: usize, [(low, wide), (top, _)]: [(f32, f32); 2]| {
                if let Some(blossom) = blossom {
                    let rings = hem(low, wide, top - low);
                    solid(blossom).stack(&mut blooming.blossom, sides, &rings);
                }
            };
            if whole {
                trunk(height, bare, &mut out.always);
                let middle = bare + (height - bare) * 0.4;
                let lower = [(bare, radius), (bare + (height - bare) * 0.7, 0.0)];
                let upper = [(middle, radius * 0.65), (height, 0.0)];
                solid(colour).stack(&mut out.always, 5, &lower);
                solid(colour).stack(&mut out.always, 5, &upper);
                bloom(5, lower);
                bloom(5, upper);
            } else {
                let rings = [(-sunk, radius), (height, 0.0)];
                solid(colour).stack(&mut out.always, 4, &rings);
                bloom(4, [(bare, radius * (1.0 - bare / height)), (height, 0.0)]);
            }
        }
        Look::Broadleaf {
            height,
            bare,
            radius,
            leaf,
            blossom,
        } => {
            let (height, bare, radius) = (height * size, bare * size, radius * size);
            let crown = height - bare;
            let low = if whole { bare } else { -sunk };
            let rings = [
                (low, radius * 0.5),
                (bare + crown * 0.5, radius),
                (height, 0.0),
            ];
            if whole {
                trunk(height, bare, &mut out.always);
            }
            let sides = if whole { 5 } else { 4 };
            match blossom {
                None => solid(leaf).stack(&mut out.always, sides, &rings),
                Some(blossom) => {
                    solid(leaf).stack(&mut blooming.leaf, sides, &rings);
                    solid(blossom).stack(&mut blooming.blossom, sides, &rings);
                }
            }
        }
        _ => {}
    }
}

/// Collects finished tiles, starts the ones wanted nearest first, and drops
/// the ones left behind. A tile stays until its next is there.
pub(crate) fn stream_woods(
    mut commands: Commands,
    ground: Option<Res<Ground>>,
    (focus, settings, lapse): (
        Option<Res<ViewFocus>>,
        Res<Settings>,
        Option<Res<TimeLapse>>,
    ),
    origin: Option<Res<GroundOrigin>>,
    stream: Option<ResMut<WoodsStream>>,
    material: Option<Res<super::ground::TerrainMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let (Some(ground), Some(focus), Some(origin), Some(mut stream), Some(material)) =
        (ground, focus, origin, stream, material)
    else {
        return;
    };
    // While the way goes by, the trees wanted are the ones at its end.
    let round = lapse.and_then(|lapse| lapse.ground_cell());
    let centre = round.unwrap_or(focus.cell).chunk();
    let near_radius = settings.graphics().near_radius;
    let nearest_first = wanted(centre, near_radius, trees_reach(&settings));
    let tiles: BTreeMap<(i32, i32), Key> = (nearest_first.iter())
        .map(|(tile, key)| ((tile.0, tile.1), *key))
        .collect();
    let stream = &mut *stream;
    let mut i = 0;
    while i < stream.building.len() {
        let (at, key, task) = &mut stream.building[i];
        let (at, key) = (*at, *key);
        if tiles.get(&at) != Some(&key) {
            drop(stream.building.swap_remove(i));
            continue;
        }
        let Some(built) = check_ready(task) else {
            i += 1;
            continue;
        };
        drop(stream.building.swap_remove(i));
        let tile = WoodsTile(at.0, at.1);
        let entity = commands
            .spawn((
                Transform::from_translation(chunk_position(tile.corner(), *origin)),
                Visibility::Inherited,
                tile,
            ))
            .with_children(|tile| {
                for (chunk, parts) in built {
                    let mut part = tile.spawn((Transform::default(), Visibility::Inherited));
                    if let Some(chunk) = chunk {
                        part.insert(WoodsChunk(chunk));
                    }
                    part.with_children(|part| {
                        for (shows, mesh) in parts {
                            part.spawn((
                                Mesh3d(meshes.add(mesh)),
                                MeshMaterial3d(material.0.clone()),
                                Transform::default(),
                                shows,
                                NotShadowCaster,
                            ));
                        }
                    });
                }
            })
            .id();
        if let Some((_, old)) = stream.drawn.insert(at, (key, entity)) {
            commands.entity(old).despawn();
        }
    }
    stream.drawn.retain(|at, (_, entity)| {
        let keep = tiles.contains_key(at);
        if !keep {
            commands.entity(*entity).despawn();
        }
        keep
    });
    let mut missing: Vec<((i32, i32), Key)> = (nearest_first.into_iter())
        .map(|(tile, key)| ((tile.0, tile.1), key))
        .filter(|(at, key)| stream.drawn.get(at).is_none_or(|(drawn, _)| drawn != key))
        .collect();
    stream.settled = missing.is_empty();
    missing.retain(|(at, _)| stream.building.iter().all(|(b, ..)| b != at));
    let free = IN_FLIGHT.saturating_sub(stream.building.len());
    for (at, key) in missing.into_iter().take(free) {
        let (gen, palette) = (ground.gen.clone(), ground.palette.clone());
        let task = AsyncComputeTaskPool::get()
            .spawn(async move { build_tile(&gen, &palette, WoodsTile(at.0, at.1), key) });
        stream.building.push((at, key, task));
    }
}

/// Hides a chunk's far trees while the chunk is drawn with its own.
pub(crate) fn hide_the_near_woods(
    stream: Option<Res<TerrainStream>>,
    mut chunks: Query<(&WoodsChunk, &mut Visibility)>,
) {
    let Some(stream) = stream else {
        return;
    };
    for (chunk, mut visibility) in &mut chunks {
        visibility.set_if_neq(if stream.is_drawn(chunk.0) {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
}

/// The palette colours of a tree's leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leaf {
    /// Out of bloom.
    pub usual: u8,
    /// In bloom: its blossom's, if it has any.
    pub blossom: u8,
    /// When that is.
    pub bloom: Bloom,
}

impl Leaf {
    /// Its colour with the calendars of `blooming` on.
    pub fn colour(self, blooming: Blooming) -> u8 {
        if blooming[self.bloom as usize] {
            self.blossom
        } else {
            self.usual
        }
    }
}

/// Which calendars of blooms are on, in the order of [`Bloom::ALL`].
pub type Blooming = [bool; 2];

/// The calendars that are on, `day` days into the year.
pub fn blooming(day: u32) -> Blooming {
    Bloom::ALL.map(|bloom| bloom.is_on(day))
}

/// How much the trees of a place cover, in square metres a square metre of
/// level ground, were none behind another.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stand {
    /// Seen level, from the side.
    pub side: f32,
    /// Seen from above.
    pub top: f32,
    /// The leaves of the tree that covers most.
    pub leaf: Option<Leaf>,
}

/// One tree rule's share of a [`Stand`], and the ground it holds on.
#[derive(Clone, Copy, Debug)]
struct Tree {
    rule: ScatterRule,
    side: f32,
    top: f32,
    leaf: Leaf,
}

/// How thickly trees stand in each biome and overlay, from the rules that
/// plant them ([`ScatterTable`]).
#[derive(Clone, Debug, Default)]
pub struct Stands {
    biomes: usize,
    /// By overlay, none first, then by biome, none last.
    trees: Vec<Vec<Tree>>,
}

impl Stands {
    pub fn new(gen: &WorldGen, palette: &Palette) -> Stands {
        let Some(table) = &gen.scatter else {
            return Stands::default();
        };
        let (biomes, overlays) = (table.rules.len(), gen.maps.table.overlays.len());
        let trees = (0..=overlays)
            .flat_map(|overlay| (0..=biomes).map(move |biome| (overlay, biome)))
            .map(|(overlay, biome)| {
                let biome = (biome < biomes).then_some(biome);
                let (rules, share) = match overlay.checked_sub(1) {
                    None => (biome.map_or(&[][..], |b| &table.rules[b]), 1.0),
                    Some(overlay) => match table.overlay_rules(overlay, biome) {
                        // Each field grows one of the rules.
                        Some(of) if of.field_cells > 0 => {
                            (&of.rules[..], 1.0 / of.rules.len().max(1) as f32)
                        }
                        Some(of) => (&of.rules[..], 1.0),
                        None => (&[][..], 1.0),
                    },
                };
                let bloom = bloom_of(gen, biome);
                (rules.iter())
                    .filter_map(|rule| Tree::of(rule, table, share, bloom, palette))
                    .collect()
            })
            .collect();
        Stands { biomes, trees }
    }

    /// The trees of `biome` under `overlay`, `metres` above the sea.
    pub fn at(&self, biome: Option<usize>, overlay: Option<usize>, metres: i32) -> Stand {
        let row = overlay.map_or(0, |overlay| overlay + 1) * (self.biomes + 1);
        let mut stand = Stand::default();
        let mut most = 0.0;
        for tree in self
            .trees
            .get(row + biome.unwrap_or(self.biomes))
            .into_iter()
            .flatten()
            .filter(|tree| tree.rule.grows_at(metres))
        {
            stand.side += tree.side;
            stand.top += tree.top;
            // Far trees are seen from the side.
            if tree.side > most {
                most = tree.side;
                stand.leaf = Some(tree.leaf);
            }
        }
        stand
    }
}

impl Tree {
    /// What `rule` of `table` adds where it holds on `share` of the ground, if
    /// it plants trees. They bloom by `bloom`.
    fn of(
        rule: &ScatterRule,
        table: &ScatterTable,
        share: f32,
        bloom: Bloom,
        palette: &Palette,
    ) -> Option<Tree> {
        let (height, radius, usual, blossom) = match look_of(&table.props[rule.prop].key)? {
            Look::Conifer {
                height,
                bare,
                radius,
                colour,
                blossom,
            } => (height - bare, radius, colour, blossom.unwrap_or(colour)),
            Look::Broadleaf {
                height,
                bare,
                radius,
                leaf,
                blossom,
            } => (height - bare, radius, leaf, blossom.unwrap_or(leaf)),
            _ => return None,
        };
        let cells = (rule.spacing * rule.spacing) as f32;
        // From this far off, groves and the ground between them are one tone.
        let share = share * rule.share() as f32 / 10_000.0;
        let per_metre = rule.keep as f32 / 1000.0 / cells / (CELL_METRES * CELL_METRES) * share;
        Some(Tree {
            rule: *rule,
            // A crown fills about six tenths of the square round it.
            side: per_metre * height * 2.0 * radius * 0.6,
            top: per_metre * PI * radius * radius,
            leaf: Leaf {
                usual: palette.swatch(usual),
                blossom: palette.swatch(blossom),
                bloom,
            },
        })
    }
}

#[cfg(test)]
mod tests;
