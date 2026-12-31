//! Sculpting (Pixel Vista roadmap step 68): brushes, undo, and the Blender
//! round trip of edit, bake, re-export and clear.

use varif_core::{
    bake, clear, clear_preview, generate_chunk, BiomeMap, BiomeTable, Brush, ChunkCoord, ClearMode,
    Dab, HeightMap, MapGrid, Sculptor, TerrainEdits, WorldCell, WorldMaps,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");
const SEED: u64 = 4;

/// 4 x 4 pixels at scale 24 (31 cells a pixel, 124 cells across), on a
/// gentle slope.
fn maps() -> WorldMaps {
    let grid = MapGrid::new("test", Some(24), (0, 0), 4, 4).unwrap();
    let grey = (0..16)
        .map(|i| HeightMap::grey_for(0, 8000, 100 + 5 * (i % 4) + 3 * (i / 4)))
        .collect();
    WorldMaps {
        height: HeightMap::new(grid, 0, 8000, grey),
        biome: BiomeMap::new(grid, &[Some(0); 16]),
        table: BiomeTable::from_text(TABLE).unwrap(),
        overlay: None,
        edits: TerrainEdits::new(),
        water: Default::default(),
        streams: Default::default(),
        landforms: Default::default(),
    }
}

fn dab(brush: Brush, centre: (i32, i32), radius: u32) -> Dab {
    Dab {
        brush,
        centre: WorldCell::new(centre.0, centre.1),
        radius,
        hardness: 256,
    }
}

const FREE: &dyn Fn(WorldCell) -> bool = &|_| false;

/// A brush, the dabs before it, the cell read, and the expected change.
type Case = (Brush, Vec<Dab>, (i32, i32), i16);

#[test]
fn each_brush_moves_cells_one_whole_step() {
    // (brush, setup dabs, cell to read, change from the plain ground)
    let flatten_start = (40, 40);
    let cases: [Case; 4] = [
        (Brush::Raise, vec![], (50, 50), 1),
        (Brush::Lower, vec![], (50, 50), -1),
        // A spike 3 steps up is smoothed one step back down.
        (
            Brush::Smooth,
            vec![dab(Brush::Raise, (50, 50), 0); 3],
            (50, 50),
            2,
        ),
        // A pit 2 steps down is flattened one step toward the height under
        // the stroke's first dab (worked out below).
        (
            Brush::Flatten,
            vec![dab(Brush::Lower, (50, 50), 0); 2],
            (50, 50),
            0,
        ),
    ];
    for (brush, setup, (x, y), mut change) in cases {
        let mut s = Sculptor::new(SEED, maps(), None);
        let plain = s.height(WorldCell::new(x, y));
        if brush == Brush::Flatten {
            // One step from the pit toward the height under the first dab.
            let target = s.height(WorldCell::new(flatten_start.0, flatten_start.1));
            change = -2 + (target - (plain - 2)).signum();
        }
        for d in setup {
            s.dab(d, FREE);
        }
        s.end_stroke();
        // Flatten's first dab, away from the pit, sets the height it
        // flattens toward.
        if brush == Brush::Flatten {
            s.dab(dab(brush, flatten_start, 0), FREE);
        }
        s.dab(dab(brush, (x, y), 0), FREE);
        assert_eq!(s.height(WorldCell::new(x, y)) - plain, change, "{brush:?}");
    }
}

#[test]
fn a_dab_touches_its_disc_and_a_soft_edge_dithers_the_rim() {
    let mut s = Sculptor::new(SEED, maps(), None);
    let before: Vec<i16> = (0..21)
        .map(|x| s.height(WorldCell::new(50 + x - 10, 50)))
        .collect();
    s.dab(dab(Brush::Raise, (50, 50), 4), FREE);
    let row: Vec<i16> = (0..21)
        .map(|x| s.height(WorldCell::new(50 + x - 10, 50)))
        .collect();
    let raised: Vec<i32> = (0..21)
        .filter(|&i| row[i] != before[i])
        .map(|i| i as i32 - 10)
        .collect();
    assert_eq!(raised, (-4..=4).collect::<Vec<_>>());
    let soft = |hardness| {
        let mut s = Sculptor::new(SEED, maps(), None);
        s.dab(
            Dab {
                hardness,
                ..dab(Brush::Raise, (50, 50), 8)
            },
            FREE,
        );
        s.edits()
            .chunks()
            .map(|(_, e)| e.cells.len())
            .sum::<usize>()
    };
    assert!(soft(0) < soft(256));
    assert_eq!(soft(0), soft(0));
    assert!(soft(0) > 0);
}

#[test]
fn protected_cells_are_never_touched() {
    let mut s = Sculptor::new(SEED, maps(), None);
    s.dab(dab(Brush::Raise, (50, 50), 3), &|c: WorldCell| c.x == 50);
    assert_eq!(s.edits().height_delta(WorldCell::new(50, 50)), 0);
    assert_eq!(s.edits().height_delta(WorldCell::new(49, 50)), 1);
}

#[test]
fn a_stroke_undoes_and_redoes_as_one() {
    let mut s = Sculptor::new(SEED, maps(), Some("sha256:ab".to_string()));
    s.begin_stroke();
    for x in [30, 31, 32, 33] {
        s.dab(dab(Brush::Raise, (x, 20), 1), FREE);
    }
    s.dab(dab(Brush::PaintBiome(2), (31, 20), 0), FREE);
    s.end_stroke();
    let after = s.edits().clone();
    assert_eq!(after.biome(WorldCell::new(31, 20)), Some(2));
    // The stroke crosses chunks 0 and 1; each records the base.
    assert!(after
        .chunks()
        .all(|(_, e)| e.base.as_deref() == Some("sha256:ab")));
    assert_eq!(after.chunks().count(), 2);
    assert_eq!(s.undo().len(), 2);
    assert!(s.edits().is_empty());
    s.redo();
    assert_eq!(*s.edits(), after);
}

#[test]
fn edit_bake_reexport_and_clear_give_identical_chunks() {
    // Raise the whole map 5 steps, bake it, and use the bake as the new
    // height map, as if it had been sculpted into the Blender master.
    let mut s = Sculptor::new(SEED, maps(), None);
    for _ in 0..5 {
        s.dab(dab(Brush::Raise, (62, 62), 95), FREE);
    }
    let edited = s.maps().clone();
    let mut fresh = maps();
    fresh.height = bake(&edited);
    // The region takes in the dab's whole disc, off the maps too.
    let (lo, hi) = (ChunkCoord::new(-5, -5), ChunkCoord::new(8, 8));
    let left = clear_preview(SEED, &edited, &fresh, lo, hi);
    assert!(!left.is_empty());
    assert!(left.iter().all(|l| l.steps == 0));
    let fresh = fresh.with_edits(clear(&edited.edits, &left, ClearMode::WithinOneStep));
    assert!(fresh.edits.is_empty());
    for cy in 0..4 {
        for cx in 0..4 {
            let c = ChunkCoord::new(cx, cy);
            assert_eq!(
                generate_chunk(SEED, c, &fresh),
                generate_chunk(SEED, c, &edited)
            );
        }
    }
}

#[test]
fn rebasing_keeps_edited_cells_exactly_where_a_bake_cannot() {
    // A small mound averages to almost nothing over a 31-cell pixel, so the
    // re-export barely moves; rebasing keeps the mound exact.
    let mut s = Sculptor::new(SEED, maps(), None);
    for _ in 0..6 {
        s.dab(dab(Brush::Raise, (45, 45), 2), FREE);
    }
    let edited = s.maps().clone();
    let mut fresh = maps();
    fresh.height = bake(&edited);
    let (lo, hi) = (ChunkCoord::new(0, 0), ChunkCoord::new(3, 3));
    let left = clear_preview(SEED, &edited, &fresh, lo, hi);
    assert!(left.iter().any(|l| l.steps.abs() > 1));
    let rebased = fresh.with_edits(clear(&edited.edits, &left, ClearMode::Rebase));
    for l in &left {
        assert_eq!(
            varif_core::ground_height(SEED, l.cell, &rebased),
            varif_core::ground_height(SEED, l.cell, &edited)
        );
    }
    assert!(clear(&edited.edits, &left, ClearMode::All).is_empty());
}

#[test]
fn bake_keeps_unedited_pixels_exact() {
    let mut s = Sculptor::new(SEED, maps(), None);
    s.dab(dab(Brush::Raise, (10, 10), 3), FREE);
    let plain = maps();
    let baked = bake(s.maps());
    for y in 0..4 {
        for x in 0..4 {
            assert_eq!(baked.grey(x, y), plain.height.grey(x, y), "({x}, {y})");
        }
    }
}
