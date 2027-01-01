use super::*;
use crate::render::view3d::ground::tests::slice_ground;
use crate::render::view3d::stream::{reach, VIEW_RADIUS};
use std::collections::BTreeSet;

/// The tiles leave no gap out to their reach, only those the near ground may
/// come into are cut by chunk, and few change as the view crosses into the
/// next.
#[test]
fn tiles_ring_the_view_and_few_change_as_it_moves() {
    for x in -5..5 {
        let centre = ChunkCoord::new(x, 100);
        let tiles = wanted(centre, VIEW_RADIUS, WOODS_REACH);
        assert_eq!(tiles.len() as i32, (2 * WOODS_REACH - 1).pow(2));
        for (tile, key) in &tiles {
            let corner = tile.corner();
            let near = (0..WOODS_TILE)
                .flat_map(|dy| (0..WOODS_TILE).map(move |dx| (dx, dy)))
                .any(|(dx, dy)| {
                    let chunk = ChunkCoord::new(corner.x + dx, corner.y + dy);
                    reach(chunk, centre) <= mesh_radius(VIEW_RADIUS) + 1
                });
            assert_eq!(key.detail == Detail::Split, near, "{tile:?} from {x}");
        }
        assert!(wanted(centre, VIEW_RADIUS, 0).is_empty());
    }
    let keys = |x| -> BTreeMap<(i32, i32), Key> {
        let tiles = wanted(ChunkCoord::new(x, 0), VIEW_RADIUS, WOODS_REACH);
        tiles.into_iter().map(|(t, k)| ((t.0, t.1), k)).collect()
    };
    let (here, next) = (keys(3), keys(4));
    let built = next.iter().filter(|(at, key)| here.get(at) != Some(key));
    let built = built.count();
    assert!(built < next.len() / 2, "{built} of {} built", next.len());
}

/// A tile holds the trees the near ground would draw there, each once, on
/// its own cell, whatever its detail.
#[test]
fn far_trees_stand_where_the_near_ones_do() {
    let gen = slice_ground();
    let table = gen.scatter.as_ref().unwrap();
    let palette = Palette::bundled();
    let mut trees = 0;
    for line in &gen.roads.lines {
        let tile = WoodsTile::of(line.start().chunk());
        let lo = tile.corner();
        let mut stand = BTreeSet::new();
        for cy in 0..WOODS_TILE {
            for cx in 0..WOODS_TILE {
                let coord = ChunkCoord::new(lo.x + cx, lo.y + cy);
                let chunk = gen.chunk(coord);
                for y in 0..CHUNK_SIZE as u32 {
                    for x in 0..CHUNK_SIZE as u32 {
                        if chunk.prop(x, y).is_some_and(|prop| is_tree(table, prop)) {
                            stand.insert(coord.origin().offset(x as i32, y as i32));
                        }
                    }
                }
            }
        }
        let side = WOODS_TILE * CHUNK_SIZE;
        let origin = lo.origin();
        let far: BTreeSet<WorldCell> = gen
            .props_between(origin, origin.offset(side, side), |prop| {
                is_tree(table, prop)
            })
            .into_iter()
            .map(|(cell, ..)| cell)
            .collect();
        assert_eq!(far, stand, "at {}", line.from);
        trees += far.len();
        for detail in [Detail::Split, Detail::Whole, Detail::Crown] {
            let key = Key {
                detail,
                levels: [1, 2],
            };
            let built = build_tile(&gen, &palette, tile, key);
            assert_eq!(built.is_empty(), far.is_empty());
            assert!(built
                .iter()
                .all(|(chunk, _)| chunk.is_some() == (detail == Detail::Split)));
        }
    }
    assert!(trees > 50, "only {trees} trees");
}

/// The trees painted at a place are the ones that grow there: as thick as the
/// scatter plants them, none where none do, and in blossom in spring alone.
#[test]
fn stands_follow_the_scatter_rules() {
    let gen = slice_ground();
    let table = gen.scatter.as_ref().unwrap();
    let palette = Palette::bundled();
    let stands = Stands::new(&gen, &palette);
    let biome = |key: &str| gen.maps.table.find(key);
    let greenwood = stands.at(biome("greenwood"), None, 300);
    // Count them on the ground itself.
    let (side, mut top) = (400, 0.0);
    for y in 0..side {
        for x in 0..side {
            let cell = WorldCell::new(x, y);
            let prop = table.prop_at(gen.seed, cell, biome("greenwood"), None, 300);
            top += match prop.and_then(|prop| look_of(&table.props[prop].key)) {
                Some(Look::Conifer { radius, .. } | Look::Broadleaf { radius, .. }) => {
                    PI * radius * radius
                }
                _ => 0.0,
            };
        }
    }
    let counted = top / (side as f32 * CELL_METRES).powi(2);
    let off = (greenwood.top - counted).abs() / counted;
    assert!(off < 0.1, "{} painted, {counted} grown", greenwood.top);

    for bare in ["koloudian_desert", "yhlmahn", "kamlor"] {
        assert_eq!(stands.at(biome(bare), None, 300), Stand::default());
    }
    assert_eq!(stands.at(None, None, 300), Stand::default());
    // The foot of Shentzlia's mountains has more trees than its valley floor.
    let shentzlia = |metres| stands.at(biome("shentzlia"), None, metres).top;
    assert!(shentzlia(1400) > 2.0 * shentzlia(900));

    let gorge = stands.at(biome("yhlvyn_gorge"), None, 300).leaf.unwrap();
    assert_ne!(gorge.usual, gorge.blossom, "the merrywood blossoms");
    let pines = stands.at(biome("vin_vonelhyl"), None, 300);
    let pine = pines.leaf.unwrap();
    assert_eq!(pine.usual, pine.blossom);
    // Tall and narrow: more to see from the side than from above.
    assert!(pines.side > pines.top);
}

/// The painted woods are all there by the time the drawn trees end, and
/// everywhere under a fast view, which has none.
#[test]
fn painted_woods_take_over_where_the_trees_end() {
    use crate::settings::GraphicsChoice;
    let mut settings = Settings::default();
    let (from, whole) = painted_from(&settings, false);
    assert!(0.0 < from && from < whole);
    // From the corner of its own tile the view sees one tile less one way.
    assert!(whole <= (WOODS_REACH - 1) as f32 * WOODS_TILE_METRES);
    settings.choose(GraphicsChoice::FarTrees(0));
    let near = settings.graphics().near_radius as f32 * 64.0;
    assert_eq!(painted_from(&settings, false).1, near);
    assert!(painted_from(&settings, true).1 <= 1.0);
    // Trees do not stand past the end of the land.
    settings.choose(GraphicsChoice::FarTrees(WOODS_REACH));
    settings.choose(GraphicsChoice::FarLevels(1));
    assert_eq!(trees_reach(&settings), 2);
}
